//! One sight-ray budget for every bot query in a tick (`perception`).
//!
//! Combat sight, watcher polls, arming checks, and the team and surprise
//! lanes' sightlines all ask [`Session::bot_sees`] (or
//! [`Session::bot_sees_player`]) instead of casting rays themselves. The
//! tick's rays are capped at [`SIGHT_RAYS`]: ordinary queries share
//! [`ORDINARY_RAYS`], and each bot has [`TARGET_RAYS`] of its own for
//! checking its current target or attacker, so those always run. An
//! ordinary miss can be reused briefly at the same range while both ends
//! stay nearby. A positive observation requires exact endpoints in this
//! tick. Budget refusal never turns yesterday's position into a sighting.
//!
//! Two things the rules can put in the way of that eye (`obscure`,
//! `daze_bot`): a cloud nothing is seen through while the line to it passes
//! inside, and a dazed viewer who sees nothing until the daze ends. Both are
//! answered here, before any ray is spent, so every lane that asks sees them.
//!
//! A player is seen at the eye or, failing that, at the chest (a head
//! behind a pole still shows a body). Vehicles with seats occlude too,
//! except the ones the viewer or the subject sit in and the body the viewer
//! is pushing; seatless bodies (balls, crates) do not.
use super::*;
use bri_content::passage::Way;
use rapier3d::prelude::*;

/// Rays one tick may cast for ordinary sight queries, all bots together:
/// scans for enemies, watcher polls, arming and the team and surprise
/// checks.
pub(super) const ORDINARY_RAYS: usize = 128;
/// Rays each bot may cast a tick checking its current target or attacker
/// (eye and chest, each with the vehicle test); beyond them its target
/// queries count as ordinary.
pub(super) const TARGET_RAYS: usize = 4;
/// Bots the target share is sized for: the most any server runs.
const MOST_BOTS: usize = super::MAX_BOTS;
/// Every ray a tick may cast: the ordinary share and the target reserve.
pub(super) const SIGHT_RAYS: usize = ORDINARY_RAYS + TARGET_RAYS * MOST_BOTS;
/// An ordinary answer serves this many ticks...
const CACHE_TICKS: u64 = 6;
/// ...while neither end moves more than this.
const CACHE_SLACK: f32 = 0.5;
/// Where the chest is, from the feet toward the eye (a share of the body,
/// so it follows the body's scale).
const CHEST: f32 = 0.55;
/// How far below the eye a shot aims at a body of scale 1: the upper chest.
const AIM_DROP: f32 = 0.5;

/// Most clouds that hang at once; a new one beyond them replaces the oldest.
pub(super) const MOST_CLOUDS: usize = 64;

/// A volume nothing is seen through (smoke) until `until`.
#[derive(Clone, Copy, Debug)]
struct Cloud {
    at: Vec3,
    radius: f32,
    until: u64,
}
impl Cloud {
    /// Whether the straight line from `from` to `to` passes inside it.
    fn blocks(&self, from: Vec3, to: Vec3) -> bool {
        let line = to - from;
        let length_squared = line.length_squared();
        let along = if length_squared > 0.0 {
            ((self.at - from).dot(line) / length_squared).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (from + line * along).distance(self.at) < self.radius
    }
}

/// What is looked at, for the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::session) enum Subject {
    /// A player's eye.
    Eye(OwnerId),
    /// A player's chest.
    Chest(OwnerId),
    /// A vehicle (it does not hide itself).
    Vehicle(u64),
    /// An item brick.
    Brick(u64),
    /// A dropped item.
    Drop(u64),
    /// A place a bot weighs standing on (`spots`): the bot and the option.
    Spot(OwnerId, u32),
    /// The next opening on a bot's route (`spots::bot_exposure`).
    Route(OwnerId),
}
/// Whether a query may dip into the target reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::session) enum Urgency {
    /// The bot's current target or attacker.
    Target,
    Ordinary,
}
#[derive(Clone, Copy, Debug)]
struct Cached {
    tick: u64,
    from: Vec3,
    to: Vec3,
    reach: f32,
    way: Option<Way>,
}
/// The tick's ray ledger and the answer cache.
#[derive(Debug, Default)]
pub(in crate::session) struct Sightlines {
    tick: u64,
    /// Ordinary rays cast so far this tick.
    ordinary: usize,
    /// Each viewer's target rays this tick.
    targeted: BTreeMap<OwnerId, usize>,
    cache: BTreeMap<(OwnerId, Subject), Cached>,
    /// Both ordinary brick edits (including paint) and moving collision.
    geometry: (u64, u64),
    /// The last tick each viewer was refused rays because the share was
    /// spent: a bot that sees nothing may be seeing nothing for that.
    refused: BTreeMap<OwnerId, u64>,
    clouds: Vec<Cloud>,
    /// Each dazed viewer's last tick of seeing nothing.
    dazed: BTreeMap<OwnerId, u64>,
}
impl Sightlines {
    /// Hang a cloud at `at` until tick `until`.
    pub(super) fn add_cloud(&mut self, at: Vec3, radius: f32, until: u64) {
        if self.clouds.len() >= MOST_CLOUDS {
            self.clouds.remove(0);
        }
        self.clouds.push(Cloud { at, radius, until });
    }
    /// Daze `viewer` until tick `until`, never shortening a longer daze.
    pub(super) fn daze(&mut self, viewer: OwnerId, until: u64) {
        let ends = self.dazed.entry(viewer).or_default();
        *ends = (*ends).max(until);
    }
    /// Whether nothing can be seen by `viewer` along `from` to `to` now.
    fn blinded(&self, viewer: OwnerId, from: Vec3, to: Vec3) -> bool {
        self.dazed
            .get(&viewer)
            .is_some_and(|until| self.tick < *until)
            || self
                .clouds
                .iter()
                .any(|c| self.tick < c.until && c.blocks(from, to))
    }
    /// Whether `viewer` was refused rays within `ticks` before `tick`.
    pub(super) fn starved(&self, viewer: OwnerId, tick: u64, ticks: u64) -> bool {
        self.refused
            .get(&viewer)
            .is_some_and(|at| tick.saturating_sub(*at) <= ticks)
    }
    fn begin(&mut self, tick: u64) {
        if tick != self.tick {
            self.tick = tick;
            self.ordinary = 0;
            self.targeted.clear();
            self.cache
                .retain(|_, c| c.way.is_none() && tick < c.tick.saturating_add(CACHE_TICKS));
            self.refused
                .retain(|_, at| tick.saturating_sub(*at) <= bri_world::TICKS_PER_SECOND);
            self.clouds.retain(|c| tick < c.until);
            self.dazed.retain(|_, until| tick < *until);
        }
    }
    fn cached(
        &self,
        key: (OwnerId, Subject),
        from: Vec3,
        to: Vec3,
        reach: f32,
    ) -> Option<Option<Way>> {
        self.cache
            .get(&key)
            .filter(|c| {
                c.reach == reach
                    && if c.way.is_some() {
                        self.tick == c.tick && c.from == from && c.to == to
                    } else {
                        self.tick < c.tick.saturating_add(CACHE_TICKS)
                            && c.from.distance_squared(from) <= CACHE_SLACK * CACHE_SLACK
                            && c.to.distance_squared(to) <= CACHE_SLACK * CACHE_SLACK
                    }
            })
            .map(|c| c.way)
    }
    /// Take `rays` from the tick's budget for `viewer`, if `urgency` may:
    /// a target query from its own share while that lasts, anything else
    /// from the ordinary share.
    fn spend(&mut self, viewer: OwnerId, urgency: Urgency, rays: usize) -> bool {
        if urgency == Urgency::Target
            && (self.targeted.len() < MOST_BOTS || self.targeted.contains_key(&viewer))
        {
            let used = self.targeted.entry(viewer).or_default();
            if *used + rays <= TARGET_RAYS {
                *used += rays;
                return true;
            }
        }
        let ok = self.ordinary + rays <= ORDINARY_RAYS;
        if ok {
            self.ordinary += rays;
        } else {
            self.refused.insert(viewer, self.tick);
        }
        debug_assert!(self.cast() <= SIGHT_RAYS);
        ok
    }
    /// Rays cast so far this tick.
    fn cast(&self) -> usize {
        self.ordinary + self.targeted.values().sum::<usize>()
    }
    fn store(
        &mut self,
        key: (OwnerId, Subject),
        from: Vec3,
        to: Vec3,
        reach: f32,
        way: Option<Way>,
    ) {
        self.cache.insert(
            key,
            Cached {
                tick: self.tick,
                from,
                to,
                reach,
                way,
            },
        );
    }
}

/// Where a shot at a body with its eye at `eye` aims: the upper chest,
/// lower on a giant and higher on a tiny one, so the aim error (an angle)
/// misses a small body more and a big one less.
pub(super) fn aim_point(eye: Vec3, scale: f32) -> Vec3 {
    eye - Vec3::Y * AIM_DROP * scale
}

/// A player is seen at the eye, or else at the chest.
pub(super) fn eye_or_chest(
    mut sees: impl FnMut(Subject, Vec3) -> Option<Way>,
    owner: OwnerId,
    feet: Vec3,
    eye: Vec3,
) -> Option<Way> {
    sees(Subject::Eye(owner), eye).or_else(|| sees(Subject::Chest(owner), feet.lerp(eye, CHEST)))
}

impl Session {
    /// Take `rays` from the tick's ordinary share for a scan of `viewer`'s
    /// own (a look round for a place to go, open sky): false when the share
    /// is spent, and the scan waits for a later tick.
    pub(in crate::session) fn bot_spend_rays(&self, viewer: OwnerId, rays: usize) -> bool {
        let tick = self.simulation.state().tick;
        let mut lines = self
            .bots
            .sightlines
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        lines.begin(tick);
        lines.spend(viewer, Urgency::Ordinary, rays)
    }
    /// Whether `viewer` at `from` sees `to` within `reach`, through the
    /// shared budget (module doc). `subject` names it for the cache; `None`
    /// is never cached. The other lanes' sight checks call this.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::session) fn bot_sees(
        &self,
        viewer: OwnerId,
        subject: Option<Subject>,
        from: Vec3,
        to: Vec3,
        reach: f32,
        urgency: Urgency,
    ) -> Option<Way> {
        self.sight_query(viewer, subject, from, to, reach, urgency)
            .ok()
            .flatten()
    }

    /// A refused query is different from a completed, occluded one.
    pub(super) fn sight_query(
        &self,
        viewer: OwnerId,
        subject: Option<Subject>,
        from: Vec3,
        to: Vec3,
        reach: f32,
        urgency: Urgency,
    ) -> Result<Option<Way>, ()> {
        let tick = self.simulation.state().tick;
        let mut lines = self
            .bots
            .sightlines
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        lines.begin(tick);
        if lines.blinded(viewer, from, to) {
            return Ok(None);
        }
        let geometry = (
            self.simulation.state().revision,
            self.simulation.support_epoch(),
        );
        if geometry != lines.geometry {
            lines.cache.clear();
            lines.geometry = geometry;
        }
        let key = subject.map(|s| (viewer, s));
        if urgency == Urgency::Ordinary
            && let Some(answer) = key.and_then(|k| lines.cached(k, from, to, reach))
        {
            return Ok(answer);
        }
        // The world ray, and the vehicle ray on a straight way.
        if !lines.spend(viewer, urgency, 2) {
            return Err(());
        }
        let way = self
            .simulation
            .eyes_see(from, to, reach)
            .filter(|way| way.carry.is_some() || !self.vehicle_between(viewer, subject, from, to));
        if let Some(k) = key {
            lines.store(k, from, to, reach, way);
        }
        Ok(way)
    }
    /// Whether `viewer` at `from` sees player `owner` within `reach`: at
    /// the eye, or else at the chest.
    pub(in crate::session) fn bot_sees_player(
        &self,
        viewer: OwnerId,
        owner: OwnerId,
        from: Vec3,
        reach: f32,
        urgency: Urgency,
    ) -> Option<Way> {
        self.scan_player(viewer, owner, from, reach, urgency)
            .ok()
            .flatten()
    }

    pub(super) fn scan_player(
        &self,
        viewer: OwnerId,
        owner: OwnerId,
        from: Vec3,
        reach: f32,
        urgency: Urgency,
    ) -> Result<Option<Way>, ()> {
        let Some(peer) = self.peers.get(&owner) else {
            return Ok(None);
        };
        let feet = Vec3::from(peer.player.state().feet);
        let mut deferred = false;
        let way = eye_or_chest(
            |subject, to| match self.sight_query(viewer, Some(subject), from, to, reach, urgency) {
                Ok(answer) => answer,
                Err(()) => {
                    deferred = true;
                    None
                }
            },
            owner,
            feet,
            peer.player.eye(),
        );
        if deferred && way.is_none() {
            Err(())
        } else {
            Ok(way)
        }
    }
    /// A vehicle stands between `from` and `to`, other than the viewer's
    /// own or the subject's mount, or the body the viewer is pushing.
    fn vehicle_between(
        &self,
        viewer: OwnerId,
        subject: Option<Subject>,
        from: Vec3,
        to: Vec3,
    ) -> bool {
        if self.bots.objects.is_empty() {
            return false;
        }
        let tag = |v: u64| super::super::vehicles::VEHICLE_TAG | u128::from(v);
        let own = |o: OwnerId| self.mounted(o).map(|(v, _)| tag(v));
        // The body it is pushing it looks round, as a player would.
        let handled = self
            .bots
            .claims
            .owner_claim(viewer, self.simulation.state().tick)
            .and_then(|c| match c.resource {
                super::claims::Resource::Body { vehicle } => Some(tag(vehicle)),
                _ => None,
            });
        let skip = [
            own(viewer),
            handled,
            match subject {
                Some(Subject::Eye(o) | Subject::Chest(o)) => own(o),
                Some(Subject::Vehicle(v)) => Some(tag(v)),
                _ => None,
            },
        ];
        let to_far = to - from;
        let length = to_far.length() - 0.5;
        if length <= 0.0 {
            return false;
        }
        // Only a vehicle with seats hides what is behind it; a seatless
        // body (a ball, a crate) is looked past, as a player looks over or
        // round one.
        let seated = |data: u128| {
            self.bots
                .objects
                .iter()
                .any(|v| tag(v.id.0) == data && !v.destroyed && !v.seats.is_empty())
        };
        let predicate = |_: ColliderHandle, c: &Collider| {
            c.user_data >> 64 == super::super::vehicles::VEHICLE_TAG >> 64
                && !skip.contains(&Some(c.user_data))
                && seated(c.user_data)
        };
        let direction = to_far.normalize();
        let ray = Ray::new(
            Vector::from_array(from.to_array()),
            Vector::from_array(direction.to_array()),
        );
        self.simulation
            .physics
            .query_pipeline_with_filter(
                QueryFilter::default()
                    .exclude_sensors()
                    .predicate(&predicate),
            )
            .cast_ray(&ray, length, true)
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rays_stay_under_budget_at_capacity_and_targets_are_always_checked() {
        let mut lines = Sightlines::default();
        for tick in 1..50u64 {
            lines.begin(tick);
            for bot in 0..MOST_BOTS as u64 {
                // Every bot scans for others, as many as it likes...
                for _ in 0..40 {
                    lines.spend(bot, Urgency::Ordinary, 2);
                }
                // ...checks its target at eye and chest, whatever the
                // others spent...
                assert!(
                    lines.spend(bot, Urgency::Target, 2),
                    "tick {tick}, bot {bot}"
                );
                assert!(
                    lines.spend(bot, Urgency::Target, 2),
                    "tick {tick}, bot {bot}"
                );
                // ...and asks about a second subject as if urgent.
                lines.spend(bot, Urgency::Target, 2);
            }
            assert!(lines.ordinary <= ORDINARY_RAYS);
            assert!(lines.cast() <= SIGHT_RAYS, "{}", lines.cast());
        }
    }

    #[test]
    fn a_shot_aims_lower_on_a_giant_and_higher_on_a_tiny_body() {
        let eye = Vec3::new(0.0, 10.0, 0.0);
        let drop = |scale: f32| eye.y - aim_point(eye, scale).y;
        assert_eq!(drop(1.0), AIM_DROP);
        assert_eq!(drop(2.0), 2.0 * AIM_DROP);
        assert_eq!(drop(0.5), 0.5 * AIM_DROP);
    }

    #[test]
    fn a_cached_answer_serves_while_both_ends_stay_put() {
        let mut lines = Sightlines::default();
        lines.begin(10);
        let way = Some(Way {
            aim: Vec3::X,
            carry: None,
            length: 1.0,
        });
        let key = (1, Subject::Eye(2));
        lines.store(key, Vec3::ZERO, Vec3::X, 2., way);
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X, 2.), Some(way));
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X * 3., 2.), None);
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X * 1.01, 2.), None);
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X, 0.5), None);
        lines.begin(11);
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X, 2.), None);
        lines.store(key, Vec3::ZERO, Vec3::X, 2., None);
        lines.begin(12);
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X, 2.), Some(None));
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X, 12.), None);
        lines.begin(11 + CACHE_TICKS);
        assert_eq!(lines.cached(key, Vec3::ZERO, Vec3::X, 2.), None);
    }

    #[test]
    fn a_changed_gate_invalidates_both_answers_even_for_stationary_observers() {
        let world = bri_world::World::new("Sight".into(), "test/map".into(), vec![[1.; 4]]);
        let mut s = Session::new(
            crate::simulation::Simulation::new(
                world,
                crate::testing::definitions(),
                vec![ColliderBuilder::cuboid(2., 3., 0.1)],
            )
            .unwrap(),
        );
        let (a, b) = (Vec3::Z * -4., Vec3::Z * 4.);
        let check =
            |s: &Session| s.bot_sees(1, Some(Subject::Eye(2)), a, b, 10., Urgency::Ordinary);
        assert!(check(&s).is_none());
        s.simulation.set_map_colliders(0..1, false).unwrap();
        assert!(check(&s).is_some());
        s.simulation.set_map_colliders(0..1, true).unwrap();
        assert!(s.bot_spend_rays(1, ORDINARY_RAYS - 4));
        assert!(check(&s).is_none());
        assert!(
            s.bot_sees(1, Some(Subject::Eye(2)), a, b * 5., 10., Urgency::Ordinary)
                .is_none()
        );
        s.step().unwrap();
        assert!(check(&s).is_none());
    }

    #[test]
    fn a_head_behind_a_pole_with_the_chest_in_view_is_seen() {
        let floor = rapier3d::prelude::ColliderBuilder::cuboid(50.0, 0.5, 50.0)
            .translation(Vector::new(0.0, -0.5, 0.0));
        // A thin bar across the line between the eyes, at eye height.
        let bar = rapier3d::prelude::ColliderBuilder::cuboid(0.6, 0.15, 0.15)
            .translation(Vector::new(0.0, 2.2, 0.0));
        let world = bri_world::World::new("Sight".into(), "test/map".into(), vec![[1.0; 4]]);
        let sim = crate::simulation::Simulation::new(
            world,
            crate::testing::definitions(),
            vec![floor.clone(), bar],
        )
        .unwrap();
        let from = Vec3::new(0.0, 2.2, -6.0);
        let (feet, eye) = (Vec3::new(0.0, 0.0, 6.0), Vec3::new(0.0, 2.2, 6.0));
        assert!(
            sim.sight(from, eye, 50.0).is_none(),
            "the bar hides the head"
        );
        let seen = eye_or_chest(|_, to| sim.sight(from, to, 50.0), 2, feet, eye);
        assert!(seen.is_some(), "the chest shows below the bar");
        // A full wall hides both.
        let wall = rapier3d::prelude::ColliderBuilder::cuboid(3.0, 3.0, 0.15)
            .translation(Vector::new(0.0, 3.0, 0.0));
        let world = bri_world::World::new("Sight".into(), "test/map".into(), vec![[1.0; 4]]);
        let walled = crate::simulation::Simulation::new(
            world,
            crate::testing::definitions(),
            vec![floor, wall],
        )
        .unwrap();
        assert!(eye_or_chest(|_, to| walled.sight(from, to, 50.0), 2, feet, eye).is_none());
    }
}
