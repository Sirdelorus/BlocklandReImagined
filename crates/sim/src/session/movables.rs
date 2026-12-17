//! Moving things by hand, for Add-Ons with the `physics` capability:
//! pushing, holding and throwing players, vehicles (every loose physics
//! body) and package entities, spawning an Add-On's own vehicles, and the
//! credit a thrown object carries for what it hits.
//!
//! The engine owns the mechanism and the rules; a package owns the policy
//! (a gravity gun, a tractor beam, a wrecking ball). Who may move what
//! follows the minigame rules, and the trust list outside minigames, the
//! same way whoever throws a rocket or rides a vehicle is judged:
//!
//! - a player may move another player when their minigame lets them hurt
//!   that player, or, outside minigames, when that player trusts them to
//!   build;
//! - a vehicle when its minigame lets them damage it, or, outside
//!   minigames, when they could ride it (its owner trusts them);
//! - a package entity always;
//! - outside minigames, an administrator anything (they may already fetch
//!   and teleport players).
//!
//! What a moved object then hits is credited to whoever moved it for a few
//! seconds, so a thrown tank that lands on someone is the thrower's kill.
use bri_package_runtime::ops;

mod perform;
use super::*;
use bri_package_runtime::ops::{MAX_HOLD_DISTANCE, ObjectRef, PLAYER_MASS};
use bri_package_runtime::script::{HoldView, ObjectView, TetherView};
use bri_vehicles::{self as veh, VehicleId};
use glam::{Affine3A, Quat};
use rapier3d::parry::query::ShapeCastOptions;
use rapier3d::prelude::*;

/// How long a push or throw keeps crediting the mover.
const CREDIT_TICKS: u64 = 5 * 120;
/// Vehicles one package may have spawned at once.
pub(super) const MAX_PACKAGE_VEHICLES: usize = 64;
/// A held object this far from where it should be is let go at once.
const HOLD_BREAK: f32 = MAX_HOLD_DISTANCE + 8.0;
/// Fastest a hold closes on its point, units per second, on top of the
/// point's own motion.
const HOLD_SPEED: f32 = 60.0;
/// Fastest a held object is carried at all (a flick of the view flings
/// it about this fast).
const HOLD_CARRY: f32 = 90.0;
/// A held player let go slower than this, units per second, was set down,
/// not thrown. About what a Blockhead reaches on their own running and
/// jumping, which never tumbles them either.
const SET_DOWN_SPEED: f32 = 10.0;
/// A thrown player whose velocity changes this much in one tick hit
/// something hard (a wall, the ground from a height) and tumbles.
const IMPACT_SPEED: f32 = 12.0;
/// How long after a throw a hard impact still tumbles them: 3 s.
const THROWN_TICKS: u64 = 360;
/// How quickly a hold closes the gap, per second: the gap shrinks by this
/// fraction of itself every second, so it settles without overshooting.
const HOLD_GAIN: f32 = 18.0;
/// Most acceleration a hold gives anything, units per second squared.
const MAX_HOLD_ACCEL: f32 = 450.0;
/// The pull `hold` uses unless told otherwise, mass x acceleration: a
/// player-weight body answers at the ceiling above, a jeep (300) at 120,
/// a steel ball (900) at 40, and anything past about 1,800 cannot lift
/// against gravity and is only dragged.
const HOLD_FORCE: f32 = 36_000.0;
/// How quickly a held object turns back to its grip, per second.
const TURN_GAIN: f32 = 14.0;
/// Fastest a hold spins anything, radians per second.
const TURN_SPEED: f32 = 20.0;
/// Gravity on players, vehicles and entities alike, units per second
/// squared; a hold carries the object's weight.
const GRAVITY: f32 = 20.0;
/// A pull that has not brought its object closer for this long gives up.
const PULL_STALL_TICKS: u32 = 120;
/// A caught object kept this far off its point (units past its own
/// size) for `SNAG_TICKS` has snagged on something and is let go.
const SNAG_DISTANCE: f32 = 3.0;
const SNAG_TICKS: u32 = 60;
/// How often a hold is checked against the rules again.
const HOLD_RECHECK: u64 = 12;
/// A player's body centre above their feet.
const PLAYER_CENTRE: f32 = 1.3;
/// Half the width of a player's body, for keeping held things out of it.
const PLAYER_HALF_WIDTH: f32 = 0.7;
const DT: f32 = 1.0 / 120.0;

#[derive(Debug, Clone, Copy)]
struct Hold {
    target: ObjectRef,
    distance: f32,
    /// Most the hold may pull, mass x acceleration.
    force: f32,
    /// The point held by, in the object's own frame (from its body's
    /// centre of mass), for a physics body held off-centre.
    anchor: Vec3,
    /// The object's turn relative to the holder's heading, kept while it
    /// is held (`turn`).
    grip: Option<Quat>,
    /// Where the hold point was, and how fast it moves.
    last_point: Option<Vec3>,
    lead: Vec3,
    /// The holder's heading last tick, and how fast it turns.
    last_yaw: Option<f32>,
    turning: f32,
    /// Reached its point at least once.
    caught: bool,
    /// Nearest it has come while being pulled in.
    closest: f32,
    /// Ticks without headway (pulling) or kept off its point (caught).
    stuck: u32,
    /// For a player: whether they were alive when caught. Dying or
    /// respawning ends the hold (a corpse held is a corpse let go).
    alive: bool,
    /// Takes a point where the holder is to where the object is: the
    /// carries of the openings between them along the holder's sight,
    /// composed (identity with none). The hold point, out along the
    /// holder's look, lands through them, so a thing held through a portal
    /// stays on its side, and one carried through stays held.
    through: Affine3A,
    /// The last crossing (`Session::crossings`) already in place when the
    /// hold began.
    since: u64,
}

/// What a player's sight meets ([`Session::sight`]).
#[derive(Debug, Default)]
pub(super) struct Sight {
    pub hit: Option<crate::simulation::Hit>,
    /// The nearest movable object before the hit: it, where the sight met
    /// it and how far along.
    pub object: Option<(ObjectRef, Vec3, f32)>,
}

/// A player reaching for something to hold (`Op::Reach`).
#[derive(Debug, Clone, Copy)]
struct Reach {
    distance: f32,
    near: f32,
    force: Option<f32>,
    turn: bool,
}

#[derive(Default)]
pub(super) struct Movables {
    holds: BTreeMap<OwnerId, Hold>,
    reaching: BTreeMap<OwnerId, Reach>,
    /// Who moved an object last, and until which tick it counts.
    credits: BTreeMap<ObjectRef, (OwnerId, u64)>,
    /// Vehicles packages spawned, by package.
    pub(super) spawned: BTreeMap<u64, String>,
    /// Players thrown by a hold: their velocity last tick, and the tick
    /// after which an impact no longer tumbles them.
    thrown: BTreeMap<OwnerId, (Vec3, u64)>,
    /// Players on a rope (`tether`), and what it is tied to.
    tethers: BTreeMap<OwnerId, Tie>,
    /// A smashing vehicle's energy left after what it broke this tick, so
    /// several contacts in one tick share one hit's energy.
    smash_energy: BTreeMap<u64, (u64, f32)>,
    /// The last trip through a portal (`Session::crossings`) the holds
    /// took account of.
    crossed: u64,
}

/// What a rope is tied to, beyond its point in the world.
#[derive(Clone, Copy, Debug, Default)]
struct Tie {
    /// A brick: the rope breaks when it goes.
    brick: Option<BrickId>,
    /// A player, vehicle or entity, and where on it: in its body's own
    /// frame (`in_body`, a vehicle's physics body, so the spot turns with
    /// it), else as an offset from its middle. The anchor follows it.
    object: Option<(ObjectRef, Vec3, bool)>,
}

/// How fast a rope reels unless told otherwise, units a second.
const TETHER_REEL: f32 = 24.0;
/// How hard the movement keys push a player swinging on a rope unless told
/// otherwise, units a second squared: a player hanging still pumps a
/// swing up level with the anchor in a few passes, as on a playground
/// swing; a running start or a jump gets there sooner.
const TETHER_SWING: f32 = 7.0;
/// Farthest a rope may be tied from where the player's grip is now: its
/// length and a little slack for the tick it takes to arrive.
const TETHER_REACH: f32 = 4.0;
const _: () = {
    use crate::player as motor;
    use bri_package_runtime::ops as limits;
    assert!(limits::MAX_TETHER_LENGTH == motor::MAX_TETHER_LENGTH);
    assert!(limits::MIN_TETHER_LENGTH == motor::MIN_TETHER_LENGTH);
    assert!(limits::MAX_TETHER_REEL == motor::MAX_TETHER_REEL);
    assert!(limits::MAX_TETHER_SWING == motor::MAX_TETHER_SWING);
};

impl Session {
    /// Vehicles, and bots, as package scripts see them. A bot is a player
    /// without a connection: not one of the script's `players()`, but a
    /// thing in the world like any other, so a gun or a tractor beam finds
    /// it (`object`) and moves it as it moves players.
    pub(super) fn movable_views(&self) -> Vec<ObjectView> {
        let mut views = self.vehicle_views();
        for (owner, peer) in self.peers.iter().filter(|(o, _)| self.bots.is_bot(**o)) {
            let state = peer.player.state();
            views.push(ObjectView {
                object: ObjectRef::Player(*owner),
                definition: self
                    .bots
                    .spawn_brick(*owner)
                    .and_then(|b| self.simulation.state().bricks.get(&b)?.vehicle.clone())
                    .and_then(|v| match v.vehicle {
                        bri_world::ContentRef::Resolved(id) => Some(id),
                        _ => None,
                    })
                    .unwrap_or_default(),
                position: state.feet,
                velocity: state.velocity,
                mass: PLAYER_MASS,
                radius: PLAYER_CENTRE,
                owner: self.bot_brick_owner(*owner),
                package: String::new(),
                liquid: peer.liquid,
            });
        }
        views
    }
    fn vehicle_views(&self) -> Vec<ObjectView> {
        let Some(world) = &self.vehicles.world else {
            return Vec::new();
        };
        // One liquids pass per snapshot: how deep each body sits in water or
        // brick water, for scripts that notice it (a race's lake kills).
        let liquids = self.simulation.liquids();
        world
            .snapshot(&self.simulation.physics)
            .vehicles
            .into_iter()
            .filter(|v| !v.destroyed)
            .filter_map(|v| {
                let d = world.definition(&v.definition)?;
                let size = (Vec3::from(d.bounds_max) - Vec3::from(d.bounds_min)) * v.scale;
                let centre = self
                    .object_centre(ObjectRef::Vehicle(v.id.0))
                    .unwrap_or(Vec3::from(v.transform.position));
                Some(ObjectView {
                    object: ObjectRef::Vehicle(v.id.0),
                    definition: v.definition.clone(),
                    position: centre.to_array(),
                    velocity: v.velocity,
                    mass: d.mass,
                    radius: size.length() * 0.5,
                    owner: (v.owner.0 != 0).then_some(v.owner.0),
                    package: self
                        .movables
                        .spawned
                        .get(&v.id.0)
                        .cloned()
                        .unwrap_or_default(),
                    liquid: bri_content::water::submersion(
                        &liquids,
                        [centre.x, centre.y - size.y * 0.5, centre.z],
                        size.y,
                    )
                    .map_or(0.0, |(_, c)| c),
                })
            })
            .collect()
    }
    /// Every vehicle's box as it sits in the world (its definition's box,
    /// scaled and turned, then boxed again along the axes), for zones that
    /// notice objects.
    pub(super) fn object_boxes(&self) -> Vec<(ObjectRef, Vec3, Vec3)> {
        let Some(world) = &self.vehicles.world else {
            return Vec::new();
        };
        world
            .snapshot(&self.simulation.physics)
            .vehicles
            .into_iter()
            .filter(|v| !v.destroyed)
            .filter_map(|v| {
                let d = world.definition(&v.definition)?;
                let lo = Vec3::from(d.bounds_min) * v.scale;
                let hi = Vec3::from(d.bounds_max) * v.scale;
                let turn = glam::Mat3::from_quat(glam::Quat::from_array(v.transform.rotation));
                let centre = Vec3::from(v.transform.position) + turn * ((lo + hi) * 0.5);
                let half = (hi - lo) * 0.5;
                let reach = Vec3::new(
                    turn.row(0).abs().dot(half),
                    turn.row(1).abs().dot(half),
                    turn.row(2).abs().dot(half),
                );
                Some((ObjectRef::Vehicle(v.id.0), centre - reach, centre + reach))
            })
            .collect()
    }
    pub(super) fn hold_views(&self) -> Vec<HoldView> {
        self.movables
            .holds
            .iter()
            .map(|(player, h)| HoldView {
                player: *player,
                object: h.target,
                distance: h.distance,
            })
            .collect()
    }
    pub(super) fn tether_views(&self) -> Vec<TetherView> {
        self.movables
            .tethers
            .iter()
            .filter_map(|(player, tie)| {
                let t = self.peers.get(player)?.player.state().tether?;
                Some(TetherView {
                    player: *player,
                    anchor: t.anchor,
                    length: t.length,
                    target: t.target,
                    brick: tie.brick,
                    object: tie.object.map(|(o, _, _)| o),
                })
            })
            .collect()
    }
    /// `player`'s rope: where it is tied, and its length now.
    pub fn tether_of(&self, player: OwnerId) -> Option<crate::player::Tether> {
        self.peers.get(&player)?.player.state().tether
    }
    /// Cut `player`'s rope, if they have one.
    fn untether(&mut self, player: OwnerId) {
        self.movables.tethers.remove(&player);
        if let Some(peer) = self.peers.get_mut(&player) {
            let _ = peer.player.set_tether(None);
        }
    }
    /// Where the spot `at` on `target` is now and how fast it moves, as
    /// a rope tied there sees it (`Tie::object`).
    fn tie_point(&self, target: ObjectRef, at: Vec3, in_body: bool) -> Option<(Vec3, Vec3)> {
        if in_body {
            let b = self
                .simulation
                .physics
                .bodies
                .get(self.held_body(target)?)?;
            let arm = b.position().rotation * at;
            return Some((b.center_of_mass() + arm, b.linvel() + b.angvel().cross(arm)));
        }
        Some((
            self.object_centre(target)? + at,
            self.object_velocity(target).unwrap_or_default(),
        ))
    }
    /// Ropes whose player died, sat down, tumbled or left, whose brick
    /// or object went, or that the motor broke, are gone; ropes tied to
    /// something moving follow it.
    fn step_tethers(&mut self) {
        let tethered: Vec<(OwnerId, Tie)> = self
            .movables
            .tethers
            .iter()
            .map(|(p, t)| (*p, *t))
            .collect();
        for (player, tie) in tethered {
            let brick = tie.brick;
            let moved = match tie.object {
                None => Some(None),
                Some((target, at, in_body)) => (self.target_alive(target)
                    && target != ObjectRef::Player(player))
                .then(|| self.tie_point(target, at, in_body))
                .flatten()
                .filter(|(point, velocity)| {
                    point.is_finite() && velocity.length() <= crate::player::MAX_TETHER_DRIFT
                })
                .map(Some),
            };
            let keep = self.peers.get(&player).is_some_and(|peer| {
                peer.combat.alive
                    && peer.control == super::control::ControlObject::Player
                    && peer.player.state().tether.is_some()
            }) && !self.seated(player)
                && self.ridden(player).is_none()
                && brick.is_none_or(|b| self.simulation.state().bricks.contains_key(&b))
                && moved.is_some();
            if !keep {
                self.untether(player);
            } else if let Some(Some((point, velocity))) = moved
                && let Some(peer) = self.peers.get_mut(&player)
                && let Some(mut tether) = peer.player.state().tether
            {
                tether.anchor = point.into();
                tether.drift = velocity.into();
                let _ = peer.player.set_tether(Some(tether));
            }
        }
    }
    /// Whether `player` is reaching for something to hold (`reach`).
    pub(super) fn is_reaching(&self, player: OwnerId) -> bool {
        self.movables.reaching.contains_key(&player)
    }
    /// What `player` holds.
    pub fn held_by(&self, player: OwnerId) -> Option<ObjectRef> {
        self.movables.holds.get(&player).map(|h| h.target)
    }
    /// Derived native grip geometry for bot controls. Portal-transformed holds
    /// require an executor that understands that transform and are excluded.
    pub(in crate::session) fn bot_hold_geometry(
        &self,
        player: OwnerId,
    ) -> Option<(ObjectRef, f32, Vec3, f32)> {
        let hold = self.movables.holds.get(&player)?;
        if !hold.through.abs_diff_eq(Affine3A::IDENTITY, 1e-5) {
            return None;
        }
        Some((
            hold.target,
            hold.distance,
            self.hold_point_of(hold.target, hold.anchor)?,
            self.object_radius(hold.target),
        ))
    }
    /// How low and how high what `player` holds reaches now: its body's
    /// bounds, or a standing player's height.
    pub(in crate::session) fn held_extent(&self, player: OwnerId) -> Option<(f32, f32)> {
        let target = self.movables.holds.get(&player)?.target;
        if let Some(body) = self.held_body(target) {
            let b = self.simulation.physics.bodies.get(body)?;
            return b
                .colliders()
                .iter()
                .filter_map(|c| self.simulation.physics.colliders.get(*c))
                .map(|c| {
                    let a = c.compute_aabb();
                    (a.mins.y, a.maxs.y)
                })
                .reduce(|(lo, hi), (l, h)| (lo.min(l), hi.max(h)));
        }
        let centre = self.object_centre(target)?;
        let radius = self.object_radius(target);
        Some((centre.y - radius, centre.y + radius))
    }
    /// Capability feasibility from the native hold's force/acceleration limits.
    /// A provider can reject an impossible lift without its own integrator.
    pub(in crate::session) fn bot_hold_can_lift(&self, target: ObjectRef, force: f32) -> bool {
        force.is_finite()
            && force > 0.0
            && self.target_alive(target)
            && (force / self.object_mass(target).max(1.0)).min(MAX_HOLD_ACCEL) > GRAVITY
    }
    pub(super) fn object_held(&self, target: ObjectRef) -> bool {
        self.movables.holds.values().any(|h| h.target == target)
    }
    /// Who a push or throw credits for what `target` hits now.
    pub(super) fn mover_credit(&self, target: ObjectRef) -> Option<OwnerId> {
        let tick = self.simulation.state().tick;
        self.movables
            .credits
            .get(&target)
            .filter(|(owner, until)| tick <= *until && self.peers.contains_key(owner))
            .map(|(owner, _)| *owner)
    }
    pub(super) fn credit(&mut self, target: ObjectRef, by: OwnerId) {
        let until = self.simulation.state().tick + CREDIT_TICKS;
        self.movables.credits.insert(target, (by, until));
    }
    /// All walking actors exchange the momentum their motor stopped with
    /// loose vehicle bodies. Attribution follows a real, permitted transfer.
    pub(super) fn push_contacts(
        &mut self,
        contacts: Vec<(OwnerId, bri_motor::torque::SweepContact)>,
    ) {
        for (owner, contact) in contacts {
            let Some(collider) = self.simulation.physics.colliders.get(contact.collider) else {
                continue;
            };
            if collider.user_data >> 64 != super::vehicles::VEHICLE_TAG >> 64 {
                continue;
            }
            let vehicle = collider.user_data as u64;
            if contact.removed_speed > super::vehicles::LANDING_SPEED {
                let tick = self.simulation.state().tick;
                self.vehicles
                    .struck
                    .insert((owner, VehicleId(vehicle)), tick);
            }
            let target = ObjectRef::Vehicle(vehicle);
            if !self.may_move(owner, target) || self.object_held(target) {
                continue;
            }
            let transferred = self.vehicles.world.as_mut().map_or(0.0, |w| {
                w.push_contact(
                    &mut self.simulation.physics,
                    VehicleId(vehicle),
                    &contact,
                    combat::PLAYER_MASS,
                )
            });
            if transferred > 0.0 {
                self.credit(target, owner);
                let tick = self.simulation.state().tick;
                self.bot_push_progress(owner, vehicle, tick);
            }
        }
    }

    /// The vehicle a player's body is part of: their seat, or their tumble.
    fn ridden(&self, player: OwnerId) -> Option<VehicleId> {
        self.vehicles
            .world
            .as_ref()?
            .occupant(veh::OccupantId(player))
            .map(|(v, _)| v)
    }
    /// Where an object's middle is now.
    pub(super) fn object_centre(&self, target: ObjectRef) -> Option<Vec3> {
        match target {
            ObjectRef::Player(p) => {
                if let Some(v) = self.ridden(p) {
                    return self.object_centre(ObjectRef::Vehicle(v.0));
                }
                let peer = self.peers.get(&p)?;
                Some(Vec3::from(peer.player.state().feet) + Vec3::Y * PLAYER_CENTRE)
            }
            ObjectRef::Vehicle(v) => {
                let world = self.vehicles.world.as_ref()?;
                if !world.is_alive(VehicleId(v)) {
                    return None;
                }
                match world.body_of(VehicleId(v)) {
                    Some(body) => Some(self.simulation.physics.bodies.get(body)?.center_of_mass()),
                    None => world
                        .snapshot(&self.simulation.physics)
                        .vehicles
                        .into_iter()
                        .find(|s| s.id.0 == v)
                        .map(|s| Vec3::from(s.transform.position) + Vec3::Y),
                }
            }
            ObjectRef::Entity(e) => {
                let entity = self.packages.as_ref()?.entities.get(&e)?;
                Some(Vec3::from(entity.body.state().feet) + Vec3::Y * PLAYER_CENTRE)
            }
        }
    }
    pub(super) fn object_velocity(&self, target: ObjectRef) -> Option<Vec3> {
        match target {
            ObjectRef::Player(p) => {
                if let Some(v) = self.ridden(p) {
                    return self.object_velocity(ObjectRef::Vehicle(v.0));
                }
                Some(Vec3::from(self.peers.get(&p)?.player.state().velocity))
            }
            ObjectRef::Vehicle(v) => {
                let world = self.vehicles.world.as_ref()?;
                match world.body_of(VehicleId(v)) {
                    Some(body) => Some(self.simulation.physics.bodies.get(body)?.linvel()),
                    None => world
                        .snapshot(&self.simulation.physics)
                        .vehicles
                        .into_iter()
                        .find(|s| s.id.0 == v)
                        .map(|s| Vec3::from(s.velocity)),
                }
            }
            ObjectRef::Entity(e) => Some(Vec3::from(
                self.packages
                    .as_ref()?
                    .entities
                    .get(&e)?
                    .body
                    .state()
                    .velocity,
            )),
        }
    }
    fn object_mass(&self, target: ObjectRef) -> f32 {
        match target {
            ObjectRef::Vehicle(v) => self
                .vehicles
                .world
                .as_ref()
                .and_then(|w| w.definition_of(VehicleId(v)))
                .map_or(PLAYER_MASS, |d| d.mass),
            ObjectRef::Player(p) => match self.ridden(p) {
                Some(v) => self.object_mass(ObjectRef::Vehicle(v.0)),
                None => PLAYER_MASS,
            },
            ObjectRef::Entity(_) => PLAYER_MASS,
        }
    }

    /// Whether `mover` may push, hold or throw `target` (see the module
    /// documentation for the rules).
    pub fn may_move(&self, mover: OwnerId, target: ObjectRef) -> bool {
        let Some(peer) = self.peers.get(&mover) else {
            return false;
        };
        if !peer.combat.alive
            || self.teleport_lockout(mover, super::admin_players::TELEPORT_WEAPON_LOCK_MS, false)
        {
            return false;
        }
        // Outside minigames an administrator may move anyone and anything,
        // as they may already fetch and teleport players; inside one, its
        // rules decide for them as for everyone.
        let trusted = |owner: OwnerId| {
            peer.actor.administrator
                || peer
                    .actor
                    .trusted(owner, bri_world::authority::trust::BUILD)
        };
        // A bot trusts no one itself: outside minigames it is its spawn
        // brick owner's, like the vehicles such a brick spawns.
        let trusted_for = |p: OwnerId| {
            if self.bots.is_bot(p) {
                match self.bot_brick_owner(p) {
                    Some(owner) => owner == mover || trusted(owner),
                    None => peer.actor.administrator,
                }
            } else {
                trusted(p)
            }
        };
        match target {
            ObjectRef::Player(p) => {
                let Some(victim) = self.peers.get(&p) else {
                    return false;
                };
                if p == mover {
                    return false;
                }
                // A bot from the mover's own spawn brick is theirs to move,
                // as v20's throw mod let its brick owner carry it.
                if self.bots.is_bot(p) && self.bot_brick_owner(p) == Some(mover) {
                    return victim.combat.alive || self.game_of(mover) == self.game_of(p);
                }
                // A corpse can no longer be hurt: it may be moved by
                // players of its minigame, or outside minigames by those
                // it trusted, as it could have been alive.
                if !victim.combat.alive {
                    return match (self.game_of(mover), self.game_of(p)) {
                        (Some(a), Some(b)) => a == b,
                        (None, None) => trusted_for(p),
                        _ => false,
                    };
                }
                let (Ok(source), Ok(t)) = (
                    self.minigames.projectile_source(peer.combat.player),
                    self.minigames.target_for_player(victim.combat.player),
                ) else {
                    return false;
                };
                match self.minigames.can_damage(source, t) {
                    bri_minigames::Decision::Allow => true,
                    bri_minigames::Decision::OutsideMinigames => trusted_for(p),
                    _ => false,
                }
            }
            ObjectRef::Vehicle(v) => {
                let Some(world) = &self.vehicles.world else {
                    return false;
                };
                if !world.is_alive(VehicleId(v)) || self.ridden(mover) == Some(VehicleId(v)) {
                    return false;
                }
                let Some((owner, _)) = self.vehicle_owner_and_mass(v) else {
                    return false;
                };
                match self.vehicle_damage_decision(mover, v) {
                    Some(allowed) => allowed,
                    None => owner == 0 || owner == mover || trusted(owner),
                }
            }
            ObjectRef::Entity(e) => self
                .packages
                .as_ref()
                .is_some_and(|h| h.entities.contains_key(&e)),
        }
    }

    /// The nearest movable object along `direction` from `eye` within
    /// `reach`, and how far: other players, vehicles (not the one the
    /// aimer rides) and package entities. A thin sphere is swept so a
    /// player-sized target is easy to point at.
    pub(super) fn aim_object(
        &self,
        aimer: OwnerId,
        eye: Vec3,
        direction: Vec3,
        reach: f32,
    ) -> Option<(ObjectRef, Vec3, f32)> {
        let direction = direction.try_normalize()?;
        if !(eye.is_finite() && reach.is_finite() && reach > 0.0) {
            return None;
        }
        let own_body = (1_u128 << 64) | u128::from(aimer);
        let ridden = self
            .ridden(aimer)
            .map(|v| super::vehicles::VEHICLE_TAG | u128::from(v.0));
        let predicate = |_: ColliderHandle, c: &Collider| {
            let tag = c.user_data >> 64;
            (1..=3).contains(&tag) && c.user_data != own_body && Some(c.user_data) != ridden
        };
        let shape = Ball::new(0.35);
        let (handle, hit) = self
            .simulation
            .physics
            .query_pipeline_with_filter(QueryFilter::default().predicate(&predicate))
            .cast_shape(
                &Pose::from_translation(eye),
                direction * reach,
                &shape,
                ShapeCastOptions {
                    max_time_of_impact: 1.0,
                    stop_at_penetration: true,
                    ..Default::default()
                },
            )?;
        let tag = self.simulation.physics.colliders[handle].user_data;
        let id = tag as u64;
        let object = match tag >> 64 {
            1 => match self.ridden(id) {
                Some(v) => ObjectRef::Vehicle(v.0),
                None => ObjectRef::Player(id),
            },
            2 => {
                // A tumbling player's body is their tumble vehicle; aiming
                // at it aims at the player.
                let rider = self.vehicles.world.as_ref().and_then(|w| {
                    let v = w
                        .snapshot(&self.simulation.physics)
                        .vehicles
                        .into_iter()
                        .find(|s| s.id.0 == id)?;
                    let d = w.definition(&v.definition)?;
                    (d.family == veh::Family::Tumble)
                        .then(|| v.seats.first()?.occupant.map(|o| o.owner.0))
                        .flatten()
                });
                match rider {
                    Some(player) => ObjectRef::Player(player),
                    None => ObjectRef::Vehicle(id),
                }
            }
            _ => ObjectRef::Entity(id),
        };
        let distance = hit.time_of_impact * reach;
        Some((object, eye + direction * distance, distance))
    }
    /// What `aimer` sees from `eye` along `direction` within `reach`: the
    /// first brick or map surface, and the nearest movable object before
    /// it ([`Self::aim_object`]). The sight goes on through the openings
    /// of linked bricks (portals) as shots and views do: positions are
    /// where things are, distances run along the sight.
    pub(super) fn sight(
        &self,
        aimer: OwnerId,
        eye: Vec3,
        direction: Vec3,
        reach: f32,
    ) -> Result<Sight> {
        let direction = direction.normalize_or_zero();
        let sight = self
            .simulation
            .passages()
            .cast(eye, direction, reach, |leg| -> Result<_> {
                let mut hit = if leg.length > 0.0 {
                    self.simulation
                        .target(leg.from, leg.direction, leg.length)?
                } else {
                    None
                };
                let object = self
                    .aim_object(
                        aimer,
                        leg.from,
                        leg.direction,
                        hit.as_ref().map_or(leg.length, |h| h.distance),
                    )
                    .filter(|(_, _, d)| hit.as_ref().is_none_or(|h| *d < h.distance))
                    .map(|(object, at, d)| (object, at, leg.start + d));
                if let Some(hit) = &mut hit {
                    hit.distance += leg.start;
                }
                Ok((hit.is_some() || object.is_some()).then_some(Sight { hit, object }))
            })?;
        Ok(sight.map(|(sight, _)| sight).unwrap_or_default())
    }
    /// How a point out along `player`'s sight is carried to where `point`
    /// is: the openings the sight goes through before it passes nearest
    /// `point`, composed (identity when it passes none).
    fn carried_to(&self, player: OwnerId, point: Vec3) -> Affine3A {
        let Some((eye, look)) = self
            .peers
            .get(&player)
            .map(|p| (p.player.eye(), p.player.state().forward()))
        else {
            return Affine3A::IDENTITY;
        };
        self.simulation
            .passages()
            .sight(
                eye,
                look.normalize_or_zero(),
                MAX_HOLD_DISTANCE + HOLD_BREAK,
            )
            .into_iter()
            .min_by(|a, b| a.off(point).total_cmp(&b.off(point)))
            .map_or(Affine3A::IDENTITY, |leg| leg.carry)
    }
    /// Turn every hold's `through` with the openings its holder and its
    /// object went through since it last looked: holds of something, and
    /// holds by someone, follow them through.
    fn follow_crossings(&mut self) {
        let seen = std::mem::replace(&mut self.movables.crossed, self.crossings.count());
        let crossings: Vec<_> = self.crossings.since(seen).copied().collect();
        if crossings.is_empty() {
            return;
        }
        // A held player's tumble is a vehicle; its crossing is theirs.
        let bodies: BTreeMap<OwnerId, Option<VehicleId>> = self
            .movables
            .holds
            .iter()
            .map(|(p, h)| (*p, self.held_vehicle(h.target)))
            .collect();
        for (player, hold) in self.movables.holds.iter_mut() {
            for crossings::Crossing {
                number,
                object,
                carry,
                ..
            } in &crossings
            {
                if *number <= hold.since {
                    continue;
                }
                if *object == ObjectRef::Player(*player) {
                    hold.through *= carry.inverse();
                    // Its look turned with it: no lurch in the hold's lead
                    // or spin.
                    hold.last_point = hold.last_point.map(|p| carry.transform_point3(p));
                    hold.last_yaw = hold
                        .last_yaw
                        .map(|y| bri_content::passage::carried_yaw(carry, y));
                }
                let body = bodies[player].map(|v| ObjectRef::Vehicle(v.0));
                if *object == hold.target || Some(*object) == body {
                    hold.through = *carry * hold.through;
                }
            }
        }
    }

    /// Apply one of the `physics` operations. `caller` is the player whose
    /// command asked, who must be allowed to move what they move.
    /// For a `physics` operation: the player whose command asked
    /// (`caller`), or else the player it acts for (`by`), must be allowed
    /// to move `target`.
    pub(super) fn ensure_may_move(
        &self,
        caller: Option<OwnerId>,
        target: ObjectRef,
        by: Option<OwnerId>,
    ) -> Result<()> {
        if let Some(mover) = caller.or(by) {
            ensure!(
                self.may_move(mover, target),
                "Player {mover} may not move {target} under the minigame and trust rules"
            );
        }
        Ok(())
    }
    /// Whether `definition` is `package`'s own or an Add-On's it depends on.
    fn owns_kind(&self, package: &str, definition: &str) -> bool {
        let namespace = definition.split(':').next().unwrap_or_default();
        self.packages
            .as_ref()
            .is_some_and(|host| host.catalog.uses(package, namespace))
    }

    /// `player` holds `target` `distance` from their eye (`Op::Hold`).
    fn start_hold(
        &mut self,
        player: OwnerId,
        target: ObjectRef,
        distance: f32,
        at: Option<[f32; 3]>,
        force: Option<f32>,
        turn: bool,
    ) -> Result<()> {
        let peer = self.peers.get(&player).context("No such player")?;
        ensure!(peer.combat.alive, "Only living players hold things");
        let (eye, look, yaw) = (
            peer.player.eye(),
            peer.player.state().forward(),
            peer.player.state().yaw,
        );
        ensure!(
            target != ObjectRef::Player(player),
            "A player cannot hold themselves"
        );
        ensure!(
            self.may_move(player, target),
            "Player {player} may not move {target} under the minigame and trust rules"
        );
        // A living player is held as their tumble: a body the
        // server moves alone, which nobody's prediction fights.
        if let ObjectRef::Player(p) = target
            && self.peers.get(&p).is_some_and(|v| v.combat.alive)
            && self.ridden(p).is_none()
        {
            let velocity = self.object_velocity(target).unwrap_or_default();
            self.tumble_player(p, velocity)?;
        }
        // One holder at a time: taking it from someone else ends
        // their hold.
        self.movables.holds.retain(|_, h| h.target != target);
        let centre = self.object_centre(target).unwrap_or_default();
        // Held through the openings the holder sees it through.
        let through = self.carried_to(player, at.map_or(centre, Vec3::from));
        let (anchor, grip) = match self.held_body(target) {
            Some(body) => {
                let b = &self.simulation.physics.bodies[body];
                let pose = *b.position();
                let anchor = at.map_or(Vec3::ZERO, |at| {
                    pose.rotation.inverse() * (Vec3::from(at) - b.center_of_mass())
                });
                let heading = turn_of(&through) * Quat::from_rotation_y(-yaw);
                (
                    anchor,
                    turn.then(|| (heading.inverse() * pose.rotation).normalize()),
                )
            }
            None => (Vec3::ZERO, None),
        };
        let closest = self
            .hold_point_of(target, anchor)
            .unwrap_or(centre)
            .distance(through.transform_point3(eye + look * distance));
        self.movables.holds.insert(
            player,
            Hold {
                target,
                distance,
                force: force.unwrap_or(HOLD_FORCE),
                anchor,
                grip,
                last_point: None,
                lead: Vec3::ZERO,
                last_yaw: None,
                turning: 0.0,
                caught: false,
                closest,
                stuck: 0,
                alive: self.target_alive(target),
                through,
                since: self.crossings.count(),
            },
        );
        self.credit(target, player);
        Ok(())
    }

    /// Players reaching for something (`Op::Reach`) hold the first thing
    /// they may move that is where they look now, before any brick, as
    /// their grab would have.
    fn step_reaching(&mut self) {
        let reaching: Vec<(OwnerId, Reach)> = self
            .movables
            .reaching
            .iter()
            .map(|(p, r)| (*p, *r))
            .collect();
        for (player, reach) in reaching {
            let Some((eye, look)) = self
                .peers
                .get(&player)
                .filter(|p| p.combat.alive)
                .map(|p| (p.player.eye(), p.player.state().forward()))
            else {
                self.movables.reaching.remove(&player);
                continue;
            };
            if self.movables.holds.contains_key(&player) || self.seated(player) {
                continue;
            }
            let Some((target, at, met)) = self
                .sight(player, eye, look, reach.distance)
                .ok()
                .and_then(|sight| sight.object)
            else {
                continue;
            };
            if !self.may_move(player, target) {
                continue;
            }
            let distance = met.clamp(reach.near, reach.distance);
            if self
                .start_hold(
                    player,
                    target,
                    distance,
                    Some(at.to_array()),
                    reach.force,
                    reach.turn,
                )
                .is_ok()
            {
                self.movables.reaching.remove(&player);
            }
        }
    }

    /// Change an object's velocity by `delta`.
    pub(super) fn push_object(&mut self, target: ObjectRef, delta: Vec3) -> Result<()> {
        ensure!(delta.is_finite(), "Invalid push");
        match target {
            ObjectRef::Player(p) => {
                if let Some(v) = self.ridden(p) {
                    // A seated player moves with their seat; a tumbling one
                    // is their tumble.
                    if self.vehicles.mounted_family(p) == Some(veh::Family::Tumble) {
                        return self.push_object(ObjectRef::Vehicle(v.0), delta);
                    }
                    anyhow::bail!("A seated player cannot be pushed");
                }
                let peer = self.peers.get_mut(&p).context("No such player")?;
                peer.player.push(delta);
                Ok(())
            }
            ObjectRef::Vehicle(v) => {
                let current = self.object_velocity(target).context("No such vehicle")?;
                let world = self.vehicles.world.as_mut().context("No vehicles")?;
                world.set_velocity(
                    &mut self.simulation.physics,
                    VehicleId(v),
                    (current + delta).clamp_length_max(200.0).to_array(),
                )
            }
            ObjectRef::Entity(e) => {
                let entity = self
                    .packages
                    .as_mut()
                    .and_then(|h| h.entities.get_mut(&e))
                    .context("No such entity")?;
                entity.body.push(delta);
                Ok(())
            }
        }
    }

    /// The rigid body a held object moves as: a vehicle's, or the tumble
    /// of a knocked-down player. Players on their feet, corpses and
    /// entities are character bodies moved by velocity alone.
    fn held_body(&self, target: ObjectRef) -> Option<RigidBodyHandle> {
        let world = self.vehicles.world.as_ref()?;
        let vehicle = match target {
            ObjectRef::Vehicle(v) => VehicleId(v),
            ObjectRef::Player(p)
                if self.vehicles.mounted_family(p) == Some(veh::Family::Tumble) =>
            {
                self.ridden(p)?
            }
            _ => return None,
        };
        world.body_of(vehicle)
    }
    /// Whether a player target is alive (anything else counts as alive).
    fn target_alive(&self, target: ObjectRef) -> bool {
        match target {
            ObjectRef::Player(p) => self.peers.get(&p).is_some_and(|v| v.combat.alive),
            _ => true,
        }
    }
    /// The vehicle carrying a held object, whose tumble must not settle.
    fn held_vehicle(&self, target: ObjectRef) -> Option<VehicleId> {
        match target {
            ObjectRef::Vehicle(v) => Some(VehicleId(v)),
            ObjectRef::Player(p) => self.ridden(p),
            ObjectRef::Entity(_) => None,
        }
    }
    /// Where the point a hold grips is now.
    fn hold_point_of(&self, target: ObjectRef, anchor: Vec3) -> Option<Vec3> {
        match self.held_body(target) {
            Some(body) => {
                let b = self.simulation.physics.bodies.get(body)?;
                Some(b.center_of_mass() + b.position().rotation * anchor)
            }
            None => self.object_centre(target),
        }
    }
    /// The collider tag a held object's body carries.
    fn object_tag(&self, target: ObjectRef) -> Option<u128> {
        match target {
            ObjectRef::Entity(e) => Some((3_u128 << 64) | u128::from(e)),
            _ => self
                .held_vehicle(target)
                .map(|v| super::vehicles::VEHICLE_TAG | u128::from(v.0))
                .or(match target {
                    ObjectRef::Player(p) => Some((1_u128 << 64) | u128::from(p)),
                    _ => None,
                }),
        }
    }
    /// Whether `player` stands on `target`: then holding it would lift
    /// them with it, so the hold lets go.
    fn standing_on(&self, player: OwnerId, target: ObjectRef) -> bool {
        let (Some(peer), Some(tag)) = (self.peers.get(&player), self.object_tag(target)) else {
            return false;
        };
        let feet = Vec3::from(peer.player.state().feet);
        let predicate = |_: ColliderHandle, c: &Collider| c.user_data == tag;
        let shape = Ball::new(0.3);
        self.simulation
            .physics
            .query_pipeline_with_filter(QueryFilter::default().predicate(&predicate))
            .cast_shape(
                &Pose::from_translation(feet + Vec3::Y * 0.4),
                -Vec3::Y * 0.35,
                &shape,
                ShapeCastOptions {
                    max_time_of_impact: 1.0,
                    stop_at_penetration: true,
                    ..Default::default()
                },
            )
            .is_some()
    }

    /// A living player let go gets their body back at once, on their feet
    /// with the speed they had. One thrown (let go at `SET_DOWN_SPEED` or
    /// faster) tumbles if they then hit something hard; one set down
    /// gently never does (Max, v0.1.9: "they shouldn't always tumble if i
    /// move them gently", "maybe if i toss them and they fly and hit a
    /// wall").
    fn set_down(&mut self, target: ObjectRef) {
        let ObjectRef::Player(p) = target else {
            return;
        };
        if !self.peers.get(&p).is_some_and(|v| v.combat.alive)
            || self.vehicles.mounted_family(p) != Some(bri_vehicles::Family::Tumble)
        {
            return;
        }
        let velocity = self.object_velocity(target).unwrap_or_default();
        let tumble = self.mounted(p).map(|(id, _)| VehicleId(id));
        self.eject(p);
        // Its body goes now, not after the next step: they would land on
        // it and stop dead.
        if let Some(id) = tumble {
            let _ = self.remove_vehicle(id);
        }
        if velocity.length() >= SET_DOWN_SPEED {
            let until = self.simulation.state().tick + THROWN_TICKS;
            self.movables.thrown.insert(p, (velocity, until));
        }
    }
    /// A thrown player who stops hard tumbles; one who lands and slows, or
    /// is caught again, or whose time is up, is no longer thrown.
    fn step_thrown(&mut self) {
        let tick = self.simulation.state().tick;
        let thrown: Vec<_> = self.movables.thrown.iter().map(|(p, t)| (*p, *t)).collect();
        for (p, (last, until)) in thrown {
            let flying = self
                .peers
                .get(&p)
                .filter(|v| v.combat.alive)
                .map(|v| v.player.state());
            let (Some(state), true, false) = (
                flying,
                tick <= until,
                self.mounted(p).is_some() || self.held_by_anyone(p),
            ) else {
                self.movables.thrown.remove(&p);
                continue;
            };
            let velocity = Vec3::from(state.velocity);
            // A wall met head on or glancing, or the ground from a height:
            // the velocity turned or stopped at once. Gravity, air and
            // ground friction change it far less in a tick.
            if (velocity - last).length() >= IMPACT_SPEED {
                self.movables.thrown.remove(&p);
                let _ = self.tumble_player(p, velocity);
            } else if state.grounded && velocity.length() < SET_DOWN_SPEED {
                self.movables.thrown.remove(&p);
            } else {
                self.movables.thrown.insert(p, (velocity, until));
            }
        }
    }
    fn held_by_anyone(&self, p: OwnerId) -> bool {
        self.movables
            .holds
            .values()
            .any(|h| h.target == ObjectRef::Player(p))
    }
    /// Carry every held object to where its holder looks. Runs after the
    /// players move and before the physics step.
    ///
    /// Each tick the hold sets the velocity that takes its point to the
    /// hold point: the point's own motion (so it keeps up with turning and
    /// running) plus a closing speed that shrinks the gap by a fixed
    /// fraction a second, never faster than it could stop from, so it
    /// settles without wobbling. It carries the object's weight, and the
    /// change is limited by its force over the object's mass: light things
    /// snap into place and heavy ones swing in slowly, but none overshoot.
    /// A held body keeps its turn relative to the holder's heading.
    pub(super) fn step_holds(&mut self) {
        self.step_tethers();
        self.step_thrown();
        self.follow_crossings();
        self.step_reaching();
        let tick = self.simulation.state().tick;
        self.movables.credits.retain(|_, (_, until)| *until >= tick);
        let recheck = tick.is_multiple_of(HOLD_RECHECK);
        let holds: Vec<(OwnerId, Hold)> =
            self.movables.holds.iter().map(|(p, h)| (*p, *h)).collect();
        for (player, mut hold) in holds {
            let holder = self.peers.get(&player).filter(|p| p.combat.alive).map(|p| {
                let state = p.player.state();
                (
                    p.player.eye(),
                    state.forward(),
                    Vec3::from(state.feet),
                    state.yaw,
                )
            });
            // A player the hold carries whose tumble ended goes limp again.
            if let ObjectRef::Player(p) = hold.target
                && hold.alive
                && self.peers.get(&p).is_some_and(|v| v.combat.alive)
                && self.ridden(p).is_none()
            {
                let velocity = self.object_velocity(hold.target).unwrap_or_default();
                let _ = self.tumble_player(p, velocity);
            }
            let keep = holder.is_some()
                && self.target_alive(hold.target) == hold.alive
                && !self.seated(player)
                && (!recheck || self.may_move(player, hold.target))
                && !self.standing_on(player, hold.target);
            let at = self.hold_point_of(hold.target, hold.anchor);
            let (Some((eye, look, feet, yaw)), Some(at), true) = (holder, at, keep) else {
                self.movables.holds.remove(&player);
                continue;
            };
            let radius = self.object_radius(hold.target);
            let point = hold_point(eye, look, feet, hold.distance, radius);
            // How fast the point moves: turning, walking, looking about.
            if let Some(last) = hold.last_point {
                let moved = (point - last) / DT;
                let moved = if moved.length() > HOLD_CARRY * 2.0 {
                    Vec3::ZERO
                } else {
                    moved
                };
                hold.lead = hold.lead.lerp(moved, 0.5);
            }
            hold.last_point = Some(point);
            if let Some(last) = hold.last_yaw {
                let turned = (yaw - last + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                hold.turning = hold.turning * 0.5 + turned / DT * 0.5;
            }
            hold.last_yaw = Some(yaw);
            // Aim for where the point will be when this tick's step ends,
            // through the openings between the holder and the object.
            let offset = hold.through.transform_point3(point + hold.lead * DT) - at;
            let lead = hold.through.transform_vector3(hold.lead);
            let gap = offset.length();
            if gap > HOLD_BREAK {
                self.movables.holds.remove(&player);
                continue;
            }
            // Pulled in, it must keep coming; caught, it must stay close.
            if !hold.caught {
                if gap < hold.closest - 0.05 {
                    hold.closest = gap;
                    hold.stuck = 0;
                } else {
                    hold.stuck += 1;
                }
                if gap < (0.25 * radius).max(0.75) {
                    hold.caught = true;
                    hold.stuck = 0;
                }
                if hold.stuck > PULL_STALL_TICKS {
                    self.movables.holds.remove(&player);
                    continue;
                }
            } else {
                hold.stuck = if gap > SNAG_DISTANCE + 0.5 * radius {
                    hold.stuck + 1
                } else {
                    0
                };
                if hold.stuck > SNAG_TICKS {
                    self.movables.holds.remove(&player);
                    continue;
                }
            }
            let mass = self.object_mass(hold.target).max(1.0);
            let accel = (hold.force / mass).min(MAX_HOLD_ACCEL);
            let closing = (gap * HOLD_GAIN)
                .min((1.6 * accel * gap).sqrt())
                .min(HOLD_SPEED);
            let wanted = (lead + offset.normalize_or_zero() * closing).clamp_length_max(HOLD_CARRY);
            let current = self.object_velocity(hold.target).unwrap_or_default();
            let change = (wanted - current + Vec3::Y * GRAVITY * DT).clamp_length_max(accel * DT);
            let _ = self.push_object(hold.target, change);
            if let Some(body) = self.held_body(hold.target) {
                let turn = turn_of(&hold.through);
                let heading = turn * Quat::from_rotation_y(-yaw);
                let spin_accel = accel / radius.max(0.5);
                if let Some(b) = self.simulation.physics.bodies.get_mut(body) {
                    let spin = b.angvel();
                    let wanted = match hold.grip {
                        Some(grip) => {
                            let mut error = (heading * grip) * b.position().rotation.inverse();
                            if error.w < 0.0 {
                                error = -error;
                            }
                            let (axis, angle) = error.normalize().to_axis_angle();
                            // Turning with the holder, and back to its grip.
                            (turn * Vec3::NEG_Y * hold.turning + axis * angle * TURN_GAIN)
                                .clamp_length_max(TURN_SPEED)
                        }
                        // Held things steady instead of spinning.
                        None => spin * 0.9,
                    };
                    b.set_angvel(
                        spin + (wanted - spin).clamp_length_max(spin_accel * DT),
                        true,
                    );
                }
            }
            self.credit(hold.target, player);
            if let Some(h) = self.movables.holds.get_mut(&player) {
                *h = hold;
            }
        }
        let held: Vec<VehicleId> = self
            .movables
            .holds
            .values()
            .filter_map(|h| self.held_vehicle(h.target))
            .collect();
        if let Some(world) = &mut self.vehicles.world {
            world.set_held(held);
        }
        let alive: Vec<u64> = self.movables.spawned.keys().copied().collect();
        for id in alive {
            if !self
                .vehicles
                .world
                .as_ref()
                .is_some_and(|w| w.is_alive(VehicleId(id)))
            {
                self.movables.spawned.remove(&id);
            }
        }
    }
    /// How far an object reaches from its middle, for keeping it clear of
    /// its holder: a vehicle's box, a body's width.
    fn object_radius(&self, target: ObjectRef) -> f32 {
        let vehicle = match target {
            ObjectRef::Vehicle(v) => Some(VehicleId(v)),
            ObjectRef::Player(p) => self.ridden(p),
            ObjectRef::Entity(_) => None,
        };
        vehicle
            .and_then(|v| {
                let world = self.vehicles.world.as_ref()?;
                let d = world.definition_of(v)?;
                let size = Vec3::from(d.bounds_max) - Vec3::from(d.bounds_min);
                Some(size.length() * 0.5)
            })
            .unwrap_or(PLAYER_CENTRE)
    }

    /// A smashing vehicle struck something: bricks break under the same
    /// rules a rocket's hit follows, and vehicles take damage where the
    /// minigame lets its thrower damage them. Credited as a run-over is: to
    /// its driver, else whoever threw, held or last pushed it, else its
    /// owner.
    pub(super) fn vehicle_struck(&mut self, strike: Strike) -> Result<()> {
        let Strike {
            vehicle,
            owner,
            other,
            point,
            speed,
            velocity,
        } = strike;
        let Some((smash, mass, gentle)) = self
            .vehicles
            .world
            .as_ref()
            .and_then(|w| w.definition_of(VehicleId(vehicle)))
            .and_then(|d| Some((d.smash?, d.mass, d.harms_only_in_minigames)))
        else {
            return Ok(());
        };
        let source = self
            .vehicle_driver(VehicleId(vehicle))
            .or_else(|| self.mover_credit(ObjectRef::Vehicle(vehicle)))
            .unwrap_or(owner);
        if !self.peers.contains_key(&source) || (gentle && self.game_of(source).is_none()) {
            return Ok(());
        }
        if other >> 64 == super::vehicles::VEHICLE_TAG >> 64 {
            let target = other as u64;
            if target == vehicle || smash.wreck_speed.is_none() {
                return Ok(());
            }
            return self.smash_vehicle(source, target, smash.wreck_share(speed), point);
        }
        if other >> 64 != 0 {
            return Ok(());
        }
        let brick = other as BrickId;
        if !self.simulation.state().bricks.contains_key(&brick) {
            return Ok(());
        }
        if let Some(cost) = smash.energy_per_volume {
            return self.punch_through(vehicle, source, brick, point, velocity, mass, cost, &smash);
        }
        let direct = bri_weapons::BrickImpact {
            radius: 0.0,
            direct: true,
            force: smash.force,
            max_volume: smash.max_volume,
            max_floating_volume: smash.max_volume,
        };
        self.blow_up_bricks(source, Some(brick), point, &direct)?;
        if smash.radius > 0.0 {
            let around = bri_weapons::BrickImpact {
                radius: smash.radius,
                direct: false,
                ..direct
            };
            self.blow_up_bricks(source, None, point, &around)?;
        }
        Ok(())
    }

    /// Who sits in `vehicle`'s driving seat, if they are still here.
    pub(in crate::session) fn vehicle_driver(&self, vehicle: VehicleId) -> Option<OwnerId> {
        let world = self.vehicles.world.as_ref()?;
        let seat = world.definition_of(vehicle)?.control_seat()?;
        let driver = world
            .vehicle_snapshot(&self.simulation.physics, vehicle)?
            .seats
            .get(seat)?
            .occupant
            .as_ref()?
            .owner
            .0;
        self.peers.contains_key(&driver).then_some(driver)
    }

    /// A momentum smash: the brick struck, then the bricks within the
    /// smash's radius nearest first, each costing its volume in energy
    /// while the hit's energy lasts. The vehicle carries on through what it
    /// broke with the energy left, as if those bricks had not stopped it.
    #[allow(clippy::too_many_arguments)]
    fn punch_through(
        &mut self,
        vehicle: u64,
        source: OwnerId,
        brick: BrickId,
        point: Vec3,
        velocity: Vec3,
        mass: f32,
        cost: f32,
        smash: &veh::schema::Smash,
    ) -> Result<()> {
        let tick = self.simulation.state().tick;
        let energy = match self.movables.smash_energy.get(&vehicle) {
            Some((at, left)) if *at == tick => *left,
            _ => 0.5 * mass * velocity.length_squared(),
        };
        let mut near: Vec<(f32, BrickId)> = Vec::new();
        if smash.radius > 0.0 {
            let reach = Vec3::splat(smash.radius);
            for id in self.simulation.bricks_in_box(point - reach, point + reach) {
                if id == brick {
                    continue;
                }
                if let Some((min, max)) = self.simulation.brick_box(id) {
                    let distance = point.clamp(min, max).distance(point);
                    if distance <= smash.radius {
                        near.push((distance, id));
                    }
                }
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let order: Vec<BrickId> = std::iter::once(brick)
            .chain(near.into_iter().map(|(_, id)| id))
            .collect();
        let breakable = self.breakable_bricks(source, &order, smash.max_volume, None);
        // The brick it struck must break first, or the hit only bumps.
        if breakable.first().is_none_or(|(id, _)| *id != brick) {
            return Ok(());
        }
        let heading = velocity.normalize_or_zero();
        // Debris flies on the way the vehicle was going.
        let blast = super::debris::BrickBlast {
            origin: point - heading * 1.5,
            force: smash.force,
            radius: smash.radius.max(1.0) + 1.5,
            struck: false,
        };
        let mut left = energy;
        let mut kills = Vec::new();
        for (id, volume) in breakable {
            let price = volume * cost;
            if price > left {
                if kills.is_empty() {
                    return Ok(());
                }
                continue;
            }
            left -= price;
            kills.push((
                id,
                super::debris::BrickBlast {
                    struck: id == brick,
                    ..blast
                },
            ));
        }
        self.knock_out_bricks(source, &kills)?;
        self.movables.smash_energy.retain(|_, (at, _)| *at == tick);
        self.movables.smash_energy.insert(vehicle, (tick, left));
        let carry_on = heading * (2.0 * left / mass).max(0.0).sqrt();
        if let Some(world) = &mut self.vehicles.world {
            let _ = world.set_velocity(
                &mut self.simulation.physics,
                VehicleId(vehicle),
                carry_on.to_array(),
            );
        }
        Ok(())
    }

    /// A smashing vehicle struck another: it takes `share` of its health
    /// where the minigame lets `source` damage it. Outside minigames it is
    /// only pushed.
    fn smash_vehicle(
        &mut self,
        source: OwnerId,
        target: u64,
        share: f32,
        point: Vec3,
    ) -> Result<()> {
        if share <= 0.0 || self.vehicle_damage_decision(source, target) != Some(true) {
            return Ok(());
        }
        let Some(health) = self
            .vehicles
            .world
            .as_ref()
            .and_then(|w| w.definition_of(VehicleId(target)))
            .map(|d| d.max_damage)
        else {
            return Ok(());
        };
        self.damage_vehicle(
            target,
            health * share,
            source,
            "Smash",
            point,
            super::vehicles::VehicleHarm::Smash,
        )
    }

    /// A rider about to be seated (`mountObject`): no one holds them in a
    /// physics grip any more, and they let go of what they held.
    pub(super) fn release_holds_on(&mut self, rider: OwnerId) {
        self.movables.holds.remove(&rider);
        self.movables
            .holds
            .retain(|_, h| h.target != ObjectRef::Player(rider));
    }
    /// A player left: they hold nothing, and nothing they threw counts as
    /// theirs any more.
    pub(super) fn forget_mover(&mut self, owner: OwnerId) {
        self.movables.holds.remove(&owner);
        self.movables.tethers.remove(&owner);
        self.movables.reaching.remove(&owner);
        self.movables
            .holds
            .retain(|_, h| h.target != ObjectRef::Player(owner));
        self.movables.credits.retain(|_, (by, _)| *by != owner);
    }
    /// Put a loose vehicle in the world with no spawn brick (host tooling,
    /// tests): `owner`'s, or the world's with 0. Returns its id.
    pub fn spawn_vehicle_at(
        &mut self,
        owner: OwnerId,
        definition: &str,
        position: Vec3,
        yaw: f32,
        velocity: Vec3,
    ) -> Result<u64> {
        ensure!(
            position.is_finite() && yaw.is_finite() && velocity.is_finite(),
            "Invalid vehicle spawn"
        );
        let transform = veh::Transform {
            position: position.to_array(),
            rotation: glam::Quat::from_rotation_y(-yaw).to_array(),
        };
        let id = self
            .spawn_transient(owner, definition, transform, velocity, 1.0)
            .with_context(|| format!("`{definition}` could not spawn there"))?;
        Ok(id.0)
    }
}

/// Where a hold floats its object: `distance` along the holder's look,
/// but never inside the holder, so looking down sets it before their feet
/// instead of pulling it into them.
/// The turn a carry (a rigid move) makes.
fn turn_of(carry: &Affine3A) -> Quat {
    Quat::from_mat3a(&carry.matrix3).normalize()
}

fn hold_point(eye: Vec3, look: Vec3, feet: Vec3, distance: f32, radius: f32) -> Vec3 {
    let mut point = eye + look * distance;
    let clear = PLAYER_HALF_WIDTH + 0.7 * radius;
    let flat = Vec3::new(point.x - feet.x, 0.0, point.z - feet.z);
    let below_head = point.y < eye.y + 0.5 + 0.7 * radius;
    if below_head && flat.length() < clear {
        let ahead = Vec3::new(look.x, 0.0, look.z)
            .try_normalize()
            .or_else(|| flat.try_normalize())
            .unwrap_or(Vec3::NEG_Z);
        point.x = feet.x + ahead.x * clear;
        point.z = feet.z + ahead.z * clear;
    }
    point
}

/// One hit a smashing vehicle made this tick.
pub(super) struct Strike {
    pub vehicle: u64,
    pub owner: OwnerId,
    /// What it struck: a brick, or another vehicle (`VEHICLE_TAG`).
    pub other: u128,
    pub point: Vec3,
    /// How fast it moved into the surface.
    pub speed: f32,
    /// Its velocity before the step that struck.
    pub velocity: Vec3,
}
