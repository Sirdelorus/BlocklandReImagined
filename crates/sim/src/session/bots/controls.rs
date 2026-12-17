//! Native builder controls operate on the bot belonging to the event target
//! brick. Event dispatch checks editing authority before reaching this seam.
use super::*;
use bri_events::bots::BotOp;

impl Session {
    pub(in crate::session) fn fire_bot_spawn(&mut self, bot: OwnerId) {
        if let Some(brick) = self.bots.spawn_brick(bot) {
            self.fire_package_input(
                brick,
                "onBotSpawn",
                None,
                super::super::events::InputExtra {
                    bot: Some(self.player_entity(bot)),
                    ..Default::default()
                },
            );
        }
    }

    /// V21's `Player::ActivateStuff` bot arm: a Use click that reaches a hole
    /// bot within range, while the player looks at it, fires its brick's
    /// `onBotActivated` rows (the bot gestures, turns to you, chats).
    pub(in crate::session) fn activate_hole_bots(
        &mut self,
        owner: OwnerId,
        eye: Vec3,
        direction: Vec3,
        reach: f32,
    ) {
        let dir = direction.normalize_or_zero();
        if dir == Vec3::ZERO {
            return;
        }
        // Gather the bots a Use click reaches first, so the firing below does
        // not borrow `self` while it still walks the map.
        let mut reached = Vec::new();
        for (brick, bot) in &self.bots.by_brick {
            let Some(peer) = self.peers.get(bot) else {
                continue;
            };
            if !peer.combat.alive {
                continue;
            }
            let to_bot = Vec3::from(peer.player.state().feet) - eye;
            let dist = to_bot.length();
            // In reach and in front of where the player looks (the Use ray).
            if dist <= 0.0 || dist > reach || dir.dot(to_bot / dist) < 0.5 {
                continue;
            }
            reached.push((*brick, *bot));
        }
        for (brick, bot) in reached {
            self.fire_package_input(
                brick,
                "onBotActivated",
                Some(owner),
                super::super::events::InputExtra {
                    bot: Some(self.player_entity(bot)),
                    ..Default::default()
                },
            );
        }
    }
    pub(in crate::session) fn control_brick_bot(
        &mut self,
        brick: BrickId,
        op: &BotOp,
    ) -> Result<()> {
        if matches!(op, BotOp::Respawn) {
            if let Some(bot) = self.bots.by_brick.get(&brick)
                && let Some(born) = self.spawn_tick(*bot)
            {
                // The supplied framework also rate-limits event respawns to
                // 200 ms. In particular a zero-delay onBotSpawn loop must
                // not repeatedly rebuild a physics body in one host tick.
                ensure!(
                    self.simulation.state().tick.saturating_sub(born) >= ticks(0.2),
                    "Bot respawn cooldown is 0.2 seconds"
                );
            }
            let kind = self
                .simulation
                .state()
                .bricks
                .get(&brick)
                .and_then(|b| self.brick_spawn_kind(b))
                .filter(|kind| self.is_bot_kind(kind))
                .context("This brick has no bot kind")?;
            return self.respawn_brick_bot(brick, &kind);
        }
        let bot = *self
            .bots
            .by_brick
            .get(&brick)
            .context("This brick has no bot")?;
        if let BotOp::Powered(on) = op {
            return self.set_bot_resting(bot, !on);
        }
        if let BotOp::Name(name) = op {
            let name = name.trim();
            let override_name = (!name.is_empty()).then(|| clean_player_name(name));
            self.bots
                .brains
                .get_mut(&bot)
                .context("This bot is gone")?
                .name_override = override_name;
            let brain = &self.bots.brains[&bot];
            let derived =
                self.brick_bot_name(brain.born.as_ref().unwrap_or(&brain.kind), brick, Some(bot));
            return self.rename_brick_bot(bot, derived);
        }
        let home = Vec3::from(
            self.simulation
                .state()
                .bricks
                .get(&brick)
                .context("Bot's brick is gone")?
                .position,
        ) + Vec3::Y * 0.3;
        let template = self
            .bots
            .brains
            .get(&bot)
            .and_then(|b| self.bots.kind(&b.kind.id))
            .and_then(|k| k.melee.clone());
        let brain = self.bots.brains.get_mut(&bot).context("This bot is gone")?;
        let kind = std::sync::Arc::make_mut(&mut brain.kind);
        match *op {
            BotOp::SightRadius(radius) => {
                ensure!(
                    radius.is_finite() && (0.0..=400.0).contains(&radius),
                    "Bot sight radius must be 0–400 world units"
                );
                kind.sight = radius;
                brain.target = None;
                brain.memory = None;
                brain.evidence_search.clear();
                brain.set_goal(None);
                self.bots.hurt.remove(&bot);
            }
            BotOp::WanderRadius(radius) => {
                ensure!(
                    radius.is_finite() && (0.0..=64.0).contains(&radius),
                    "Bot wander radius must be 0–64 world units"
                );
                kind.wander_radius = radius;
                if matches!(brain.behaviour, Behaviour::Wander | Behaviour::Return) {
                    brain.set_goal(None);
                    brain.next_wander = 0;
                }
            }
            BotOp::ReturnHome(enabled) => {
                brain.return_home = enabled;
                if enabled {
                    brain.home = home;
                    brain.leash = home;
                }
                if matches!(brain.behaviour, Behaviour::Wander | Behaviour::Return) {
                    brain.set_goal(None);
                    brain.next_wander = 0;
                }
            }
            BotOp::AutoRespawn(enabled) => {
                brain.auto_respawn = enabled;
            }
            BotOp::SeekPlayersWhenIdle(enabled) => {
                brain.seek_players_when_idle = enabled;
                if !enabled && std::mem::take(&mut brain.idle_seek_active) {
                    brain.set_goal(None);
                }
            }
            BotOp::MeleeDamage(damage) => {
                ensure!(
                    damage.is_finite() && (0.0..=1000.0).contains(&damage),
                    "Bot melee damage must be 0–1000"
                );
                if damage == 0.0 {
                    kind.melee = None;
                } else {
                    let melee = kind.melee.get_or_insert_with(|| {
                        template.unwrap_or_else(|| crate::bot_kind::BotMelee::with_damage(damage))
                    });
                    melee.damage = damage;
                }
            }
            BotOp::Powered(_) | BotOp::Respawn | BotOp::Name(_) => unreachable!(),
        }
        Ok(())
    }
}
