//! Who a bot counts as friend or foe, and whom it sees.
use super::*;

/// Rays one open-spot candidate may cast: the floor, the sky, and room
/// and sky each way round.
const OPEN_RAYS: usize = 18;

/// Only explicit opposing teams allow competition where damage is disabled.
/// Unassigned players still need the ordinary gameplay permission check.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Relation {
    Ally,
    Opponent,
    Unassigned,
}

impl Session {
    /// Whether `bot` treats `other` as an enemy: anyone it may hurt, except
    /// bots of the same builder, who are on its side. A rules bot plays
    /// as a member, so its game alone says who is on its side (Slayer's
    /// `checkHoleBotTeams`).
    pub(super) fn bot_enemy(&self, bot: OwnerId, kind: &BotKind, other: OwnerId) -> bool {
        if other == bot || !self.peers.get(&other).is_some_and(|p| p.combat.alive) {
            return false;
        }
        let relation = self.bot_relation(bot, other);
        if relation == Relation::Ally {
            return false;
        }
        if relation == Relation::Unassigned
            && !kind.fights_bots
            && kind.side.is_none()
            && self.bots.is_brick_bot(bot)
            && self.bots.is_brick_bot(other)
            && self
                .bots
                .brains
                .get(&other)
                .is_some_and(|b| b.kind.side.is_none())
        {
            return false;
        }
        // Anyone it may hurt; and in a game, an opponent it can shove even
        // where nobody can be hurt (a broom moves them off the ball).
        self.can_damage_player(bot, other, false)
            || relation == Relation::Opponent && self.bot_can_shove(bot)
    }
    /// Hang smoke at `at` for `seconds` (`obscure`): bots see through none of it.
    pub(in crate::session) fn bot_cloud(&self, at: Vec3, radius: f32, seconds: f32) {
        let until =
            self.simulation.state().tick + (seconds * bri_world::TICKS_PER_SECOND as f32) as u64;
        self.bots
            .sightlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add_cloud(at, radius, until);
    }
    /// Dazzle `bot` for `seconds` (`daze_bot`): it sees nothing until then.
    pub(in crate::session) fn bot_daze(&self, bot: OwnerId, seconds: f32) {
        let until =
            self.simulation.state().tick + (seconds * bri_world::TICKS_PER_SECOND as f32) as u64;
        self.bots
            .sightlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .daze(bot, until);
    }
    /// It holds an attack that pushes a player (`Capability::push`).
    fn bot_can_shove(&self, bot: OwnerId) -> bool {
        let scale = self.peers.get(&bot).map_or(1.0, |p| p.player.state().scale);
        self.weapons.actor(ActorId(bot)).is_some_and(|a| {
            a.inventory
                .iter()
                .flatten()
                .any(|item| hand_combat::item_pushes(self, item, scale))
        })
    }
    pub(super) fn bot_allies(&self, bot: OwnerId, other: OwnerId) -> bool {
        self.bot_relation(bot, other) == Relation::Ally
    }

    fn bot_relation(&self, bot: OwnerId, other: OwnerId) -> Relation {
        use std::sync::atomic::Ordering::Relaxed;
        self.bots.relation_asks.fetch_add(1, Relaxed);
        // Both explicit alliances and the builder/species fallback are
        // symmetric. Damage permission remains directional and uncached.
        let pair = (bot.min(other), bot.max(other));
        let mut cache = self.bots.relations.lock().unwrap();
        *cache.entry(pair).or_insert_with(|| {
            self.bots.relation_answers.fetch_add(1, Relaxed);
            self.bot_relation_now(bot, other)
        })
    }
    /// Authored teams take precedence over a brick bot's builder or side.
    fn bot_relation_now(&self, bot: OwnerId, other: OwnerId) -> Relation {
        let player = |o: OwnerId| {
            let peer = self.peers.get(&o)?;
            self.minigames.player(peer.combat.player).ok()
        };
        let (a, b) = (player(bot), player(other));
        if let (Some(a), Some(b)) = (a, b)
            && let (Some(game), Some(ta), Some(tb)) = (a.game, a.team, b.team)
            && b.game == Some(game)
            && let Ok(game) = self.minigames.game(game)
        {
            return if game.teams.allied(ta, tb) {
                Relation::Ally
            } else {
                Relation::Opponent
            };
        }
        if !self.bots.is_brick_bot(bot)
            || !self.bots.is_brick_bot(other)
            || a.and_then(|a| a.game) != b.and_then(|b| b.game)
        {
            return Relation::Unassigned;
        }
        let side = |o: OwnerId| {
            self.bots
                .brains
                .get(&o)
                .and_then(|b| b.kind.side.as_deref())
        };
        let together = match (side(bot), side(other)) {
            (None, None) => self.bot_brick_owner(other) == self.bot_brick_owner(bot),
            (mine, theirs) => mine == theirs,
        };
        if together {
            Relation::Ally
        } else {
            Relation::Unassigned
        }
    }
    /// How far `kind`'s eye reaches now: its own sight, cut to where the
    /// server's fog is complete (the environment's visible distance), so
    /// bots lose a player in fog where the player loses them. A map's own
    /// fog is scene data the host does not load, so only a server-set
    /// distance caps it.
    pub(super) fn bot_sight_reach(&self, kind: &BotKind) -> f32 {
        self.environment
            .visible_distance
            .map_or(kind.sight, |fog| kind.sight.min(fog))
    }
    pub(super) fn bot_sight(&self, bot: OwnerId, brain: &Brain, eye: Vec3) -> Sight {
        let kind = &brain.kind;
        let reach = self.bot_sight_reach(kind);
        let visible = |owner: OwnerId, urgency: SightUrgency| -> Result<Option<Seen>, ()> {
            if !self.bot_enemy(bot, kind, owner) {
                return Ok(None);
            }
            let Some(way) = self.scan_player(bot, owner, eye, reach, urgency)? else {
                return Ok(None);
            };
            let p = &self.peers[&owner];
            let real = Vec3::from(p.player.state().feet);
            Ok(Some(Seen {
                owner,
                eye: way.aim,
                feet: way.seen(real),
                aim: sightlines::aim_point(way.aim, p.player.state().scale),
                real,
                way,
            }))
        };
        // Real injury takes priority over a previously visible bystander.
        // Resolve only through the same authoritative visibility test; when
        // the attacker is unseen during a retained objective, ordinary dated
        // hurt/search evidence must guide pursuit instead of a fresh passive
        // target. Never renew that evidence from an unseen live position.
        let tick = self.simulation.state().tick;
        let valid_threat = |k: &Knowledge| tick < k.expires && self.bot_enemy(bot, kind, k.subject);
        let threat = self
            .bots
            .hurt
            .get(&bot)
            .copied()
            .filter(valid_threat)
            .or(brain.objective_threat.filter(valid_threat));
        if let Some(threat) = threat {
            let target = visible(threat.subject, SightUrgency::Target).ok().flatten();
            if target.is_some() || brain.objective.detail().is_some() {
                return Sight {
                    target,
                    resume: None,
                };
            }
        }
        // Keep tracking between ordinary reassessment turns. Visibility alone
        // must not lock a distant target forever while closer enemies pass.
        let retained = brain
            .target
            .and_then(|t| visible(t, SightUrgency::Target).ok().flatten());
        if retained.is_some() && !cadence::beat(bot, cadence::salt::TARGET_REVIEW, tick, 12) {
            return Sight {
                target: retained,
                resume: brain.resume_scan,
            };
        }
        // Through an opening, anyone may be in sight wherever they stand.
        let portals = !self.simulation.passages().list.is_empty();
        // Each enemy in view is its own option: the nearest, but each ally
        // already after one makes it farther (`team` overlap).
        let overlap = kind.team.overlap();
        let crowds = if overlap == 0.0 {
            Default::default()
        } else {
            self.team_crowds(bot, tick)
        };
        let mut candidates: Vec<(f32, OwnerId)> = self
            .peers
            .iter()
            .filter(|(owner, p)| **owner != bot && p.combat.alive)
            .map(|(owner, p)| (p.player.eye().distance(eye), *owner))
            .filter(|(d, _)| portals || *d < reach)
            .map(|(d, owner)| {
                (
                    d * (1.0 + overlap * crowds.get(&owner).copied().unwrap_or(0) as f32)
                        / if retained.is_some_and(|s| s.owner == owner) {
                            1.0 + crate::bot_kind::HOLD_MARGIN
                        } else {
                            1.0
                        },
                    owner,
                )
            })
            .collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        // A row of hidden opponents can consume the whole share. Continue
        // at the first untested candidate on our next turn, rechecking rank,
        // reach, allegiance and sight against the current world.
        // Only challengers ranked ahead of the retained target can win.
        if let Some(seen) = retained
            && let Some(rank) = candidates.iter().position(|(_, o)| *o == seen.owner)
        {
            candidates.truncate(rank);
        }
        if let Some(resume) = brain.resume_scan
            && let Some(start) = candidates.iter().position(|(_, o)| *o == resume)
        {
            candidates.rotate_left(start);
        }
        for (_, owner) in candidates {
            match visible(owner, SightUrgency::Ordinary) {
                Ok(Some(seen)) => {
                    return Sight {
                        target: Some(seen),
                        resume: None,
                    };
                }
                Ok(None) => {}
                Err(()) => {
                    return Sight {
                        target: retained,
                        resume: Some(owner),
                    };
                }
            }
        }
        Sight {
            target: retained,
            resume: None,
        }
    }
    /// Whether a body standing at `feet` has open sky above and room all
    /// round, to fling something: at most `OPEN_RAYS` rays with the floor
    /// looked for.
    pub(super) fn open_at(&self, feet: Vec3) -> bool {
        let clear = |from: Vec3, d: Vec3, length: f32| {
            matches!(self.simulation.target(from, d, length), Ok(None))
        };
        let chest = feet + Vec3::Y * 1.5;
        // Sky over it and over where its catch swings round it.
        clear(chest, Vec3::Y, OPEN_SKY)
            && (0..8).all(|i| {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let out = Vec3::new(a.sin(), 0.0, a.cos());
                clear(chest, out, OPEN_ROOM) && clear(chest + out * OPEN_SWING, Vec3::Y, OPEN_SKY)
            })
    }
    /// The nearest open place around `feet` to throw from, looked for from
    /// candidate `from` on (here first, then rings round it), each paid for
    /// from the shared ray budget: still looking where the budget ran out;
    /// found `None` when it is open here, or nowhere near.
    pub(super) fn bot_open_spot(&self, bot: OwnerId, feet: Vec3, from: usize) -> super::Spot {
        const RINGS: [f32; 4] = [6.0, 12.0, 18.0, 24.0];
        const AROUND: usize = 12;
        for at in from..1 + RINGS.len() * AROUND {
            if !self.bot_spend_rays(bot, OPEN_RAYS) {
                return super::Spot::Looking(at);
            }
            if at == 0 {
                if self.open_at(feet) {
                    return super::Spot::Found(None);
                }
                continue;
            }
            let (ring, i) = (RINGS[(at - 1) / AROUND], (at - 1) % AROUND);
            let a = i as f32 * std::f32::consts::TAU / AROUND as f32;
            let p = feet + Vec3::new(a.sin(), 0.0, a.cos()) * ring;
            // The floor there, looked for from waist height so a roof
            // overhead is not taken for it.
            let stand = match self.simulation.target(p + Vec3::Y * 2.0, -Vec3::Y, 8.0) {
                Ok(Some(hit)) if hit.normal.y > 0.7 => hit.position + Vec3::Y * 0.05,
                Ok(Some(_)) => continue,
                _ => p,
            };
            if self.open_at(stand) {
                return super::Spot::Found(Some(stand));
            }
        }
        super::Spot::Found(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retained_target_yields_to_a_closer_visible_enemy_but_not_one_behind_a_wall() {
        use rapier3d::prelude::*;
        for hidden in [false, true] {
            let mut colliders = vec![
                ColliderBuilder::cuboid(40.0, 0.5, 40.0).translation(Vec3::new(0.0, -0.5, 0.0)),
            ];
            if hidden {
                colliders.push(
                    ColliderBuilder::cuboid(0.2, 3.0, 2.0).translation(Vec3::new(1.5, 3.0, 0.0)),
                );
            }
            let sim = crate::simulation::Simulation::new(
                bri_world::World::new("Reassessment".into(), "test/map".into(), vec![[1.0; 4]]),
                crate::testing::definitions(),
                colliders,
            )
            .unwrap();
            let mut s = Session::new(sim);
            s.set_spawn_points(vec![
                Vec3::new(0.0, 0.05, -25.0),
                Vec3::new(0.0, 0.05, 5.0),
                Vec3::new(3.0, 0.05, 5.0),
            ])
            .unwrap();
            let far = s
                .join("Distant opponent".into(), Vec3::new(0.0, 0.05, -25.0), true)
                .unwrap();
            s.minigame_request(
                far,
                super::super::super::MiniGameRequest::Create {
                    color: 0,
                    settings: bri_minigames::Settings {
                        spawn_protection_ms: 0,
                        ..Default::default()
                    },
                },
            )
            .unwrap();
            let game = s.minigame_views()[0].id;
            let bot = s
                .join("Observer".into(), Vec3::new(0.0, 0.05, 5.0), false)
                .unwrap();
            let near = s
                .join("Passing opponent".into(), Vec3::new(3.0, 0.05, 5.0), false)
                .unwrap();
            for owner in [bot, near] {
                s.minigame_request(owner, super::super::super::MiniGameRequest::Join { game })
                    .unwrap();
            }
            for (owner, at) in [
                (far, Vec3::new(0.0, 0.05, -25.0)),
                (bot, Vec3::Y * 0.05),
                (near, Vec3::new(3.0, 0.05, 0.0)),
            ] {
                s.peers
                    .get_mut(&owner)
                    .unwrap()
                    .player
                    .teleport(&mut s.simulation.physics, at, 0.0)
                    .unwrap();
            }
            let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
            brain.target = Some(far);
            let mut noticed = false;
            let mut deferred = false;
            for _ in 0..60 {
                s.step().unwrap();
                let tick = s.simulation.state().tick;
                let review = cadence::beat(bot, cadence::salt::TARGET_REVIEW, tick, 12);
                if review && !deferred {
                    assert!(s.bot_spend_rays(bot, sightlines::ORDINARY_RAYS));
                }
                let sight = s.bot_sight(bot, &brain, s.peers[&bot].player.eye());
                if !deferred && review || !review && brain.resume_scan.is_some() {
                    assert_eq!(sight.resume, Some(near));
                    assert_eq!(sight.target.map(|t| t.owner), Some(far));
                    deferred = true;
                }
                brain.resume_scan = sight.resume;
                noticed |= sight.target.is_some_and(|seen| seen.owner == near);
                if hidden {
                    assert!(sight.target.is_some_and(|seen| seen.owner == far));
                }
            }
            assert!(deferred && brain.resume_scan.is_none());
            assert_eq!(
                noticed, !hidden,
                "retention cannot replace the shared visibility test"
            );
        }
    }

    #[test]
    fn fog_caps_how_far_a_bot_sees() {
        let world = bri_world::World::new("Fog".into(), "test/map".into(), vec![[1.0; 4]]);
        let sim = crate::simulation::Simulation::new(world, crate::testing::definitions(), vec![])
            .unwrap();
        let mut session = Session::new(sim);
        let kind = BotKind::default();
        assert_eq!(session.bot_sight_reach(&kind), kind.sight, "no fog set");
        let fog = kind.sight * 0.5;
        session
            .set_environment(bri_content::atmosphere::Settings {
                visible_distance: Some(fog),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            session.bot_sight_reach(&kind),
            fog,
            "fog closer than its eye"
        );
        session
            .set_environment(bri_content::atmosphere::Settings {
                visible_distance: Some(kind.sight * 2.0),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            session.bot_sight_reach(&kind),
            kind.sight,
            "fog past its eye"
        );
    }
}
