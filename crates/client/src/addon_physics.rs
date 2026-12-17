//! Add-On bodies (`physics.local`): rigid bodies and joints an Add-On's
//! client code asks for, simulated on this player's PC only.
//!
//! Each running Add-On gets its own world, so Add-Ons never see or touch
//! each other's bodies. Bodies collide with the map, bricks and terrain as
//! this client has them, and the players, vehicles and shots it draws push
//! them one way ([`crate::local_physics`]), exactly like brick debris:
//! they are cosmetic, never push back on gameplay, and nothing about them
//! goes over the network.
//!
//! Requests arrive from the Add-On's last frame and are applied before the
//! next step; what the step leaves is what the Add-On reads next frame.
use crate::building::Building;
use crate::foley;
use crate::local_physics::{
    MAX_STEPS, PUSHER_REACH, Pusher, Pushers, STEP, Shot, Shots, Surroundings,
};
use anyhow::{Result, ensure};
use bri_client_sandbox::bodies::{BodySpec, BodyState, JointSpec, PhysicsCommand, Shape};
use bri_console::Clamp;
use glam::{Quat, Vec3};
use rapier3d::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

/// Momentum a projectile gives each body it passes, per unit of speed (as
/// for debris).
const PROJECTILE_MASS: f32 = 0.2;
/// Fastest a shot or a push leaves a body.
const MAX_SPEED: f32 = 40.0;
/// The hardest push a body takes whole: a push at least this fast (a
/// blast's, a throw's) makes every joint on the body it lands on give way,
/// and what they held flies free. A death's gentle shove stays under it.
const GIB_PUSH_SPEED: f32 = 15.0;
/// The hardest motion a jointed body may have when something strikes it:
/// a body moving at least this fast when a contact finds it — a very hard
/// slam — comes apart where it was struck. At this world's gravity that
/// takes a fall of better than twenty units, so an ordinary tumble, or a
/// fall off any roof, stays joined and is only heard.
const GIB_CONTACT_SPEED: f32 = 30.0;
/// How fast a jointed body must spin (radians per second) for the air it
/// cuts to be heard: the woosh foley, per body at the policy's cooldown,
/// for as long as it keeps turning that fast. A gib's own tumble runs up
/// to about four and a half, so a hard pop wooshes on its swiftest limbs,
/// and a body bouncing or sliding at speed is heard spinning too.
const WOOSH_SPIN: f32 = 4.0;
/// How many contacts one frame's steps collect off jointed bodies, across
/// all its fixed steps (the foley's own cap for debris).
const MAX_CONTACTS: usize = 64;

struct Body {
    handle: RigidBodyHandle,
    /// Radius of a sphere round its shape, from the body's origin.
    extent: f32,
    shared: bool,
    group: u32,
    /// Pushes and hits waiting for the next step. They wait here, on the
    /// body, so they go when it goes: one kept apart by its simulation
    /// handle outlived a body removed before the step, and the step's
    /// lookup crashed the host (v0.2.8 soccer with bots).
    kicks: Vec<Kick>,
    /// Holds for this frame's steps.
    holds: Vec<Hold>,
    /// The fastest it may move and spin after each step (units/s,
    /// radians/s): a ragdoll's own limits.
    limits: Option<(f32, f32)>,
    /// Part of a ragdoll: its contacts are heard, and while its joints
    /// hold, very hard ones take it apart. It stays set after the joints
    /// give way: what came free is still heard where it lands.
    ragdoll: bool,
}

/// One shape of a [`BoneSpec`], placed in the bone's frame.
pub struct BoneShape {
    pub shape: Shape,
    pub offset: Vec3,
    pub rotation: Quat,
}
impl BoneShape {
    fn volume(&self) -> f32 {
        use std::f32::consts::PI;
        match self.shape {
            Shape::Box([x, y, z]) => 8.0 * x * y * z,
            Shape::Ball(r) => 4.0 / 3.0 * PI * r.powi(3),
            Shape::Capsule(r, h) => PI * r * r * 2.0 * h + 4.0 / 3.0 * PI * r.powi(3),
        }
    }
}
/// A ragdoll's bone (see [`AddOnPhysics::create_bone`]): shapes sharing one
/// mass, in the bone's world pose.
pub struct BoneSpec {
    pub shapes: Vec<BoneShape>,
    pub mass: f32,
    pub position: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub spin: Vec3,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub friction: f32,
    pub bounce: f32,
    /// Bones of one group never touch each other.
    pub group: u32,
    pub max_speed: f32,
    pub max_spin: f32,
}

/// A hold for this frame's steps ([`PhysicsCommand::Hold`]).
struct Hold {
    point: Vec3,
    target: Vec3,
    velocity: Vec3,
    max_accel: f32,
}
/// A push not yet given: an impulse, at a point or through the centre,
/// given as a force over the next step.
struct Kick {
    impulse: Vec3,
    point: Option<Vec3>,
}
/// How far ahead (units) soft CCD looks for contacts: one step at the
/// fastest a body may go (`MAX_SPEED`), so nothing passes through a plate.
const SOFT_CCD: f32 = bri_client_sandbox::bodies::MAX_SPEED * STEP;
/// Joint solver passes per step. A ragdoll's joints are impulse joints
/// (a multibody, solved exactly, cost 1 ms a frame per tumbling Blockhead
/// on Max's PC, so a few deaths at once put the Ragdoll over its physics
/// budget and the game stopped it). Four passes keep a thrown Blockhead's
/// joints within 0.004 of each other, against 0.027 with one.
const JOINT_PASSES: usize = 4;
/// How a hold pulls: a spring of this frequency (radians/s), critically
/// damped, so a held body swings to the target without ringing.
const HOLD_FREQUENCY: f32 = 18.0;

/// What an Add-On body's collider keeps in its user data: its group in the
/// low bits, then these flags. Colliders of anything else (the map, bricks)
/// have neither flag.
const BODY: u128 = 1 << 64;
const GHOST: u128 = 1 << 65;
const GROUP_MASK: u128 = u32::MAX as u128;
fn is_body(data: u128) -> bool {
    data >> 66 == 0 && data & BODY != 0
}

/// Bodies of the same nonzero group (kept in each collider's user data)
/// never touch, and a ghost body touches no other body.
struct Groups;
impl PhysicsHooks for Groups {
    fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
        let data = |c: ColliderHandle| context.colliders.get(c).map_or(0, |c| c.user_data);
        let (da, db) = (data(context.collider1), data(context.collider2));
        let (a, b) = (da & GROUP_MASK, db & GROUP_MASK);
        let ghost = |d: u128| is_body(d) && d & GHOST != 0;
        let apart = (ghost(da) && is_body(db)) || (ghost(db) && is_body(da));
        if apart || (is_body(da) && is_body(db) && a != 0 && a == b) {
            None
        } else {
            Some(SolverFlags::COMPUTE_RIGID_IMPULSES)
        }
    }
}

fn vector(v: Vec3) -> Vector {
    Vector::from_array(v.to_array())
}
fn vec3(v: Vector) -> Vec3 {
    Vec3::from_array(v.to_array())
}
fn quat(r: Rotation) -> Quat {
    Quat::from_array(r.to_array())
}
fn rotation(q: Quat) -> Rotation {
    Rotation::from_array(q.to_array())
}

/// A ball joint's cone as a soft limit (Karma's skeletal joint): a spring
/// and damper that act only on the angle past the cone, none inside it.
/// `stiffness` is torque per radian past the limit and `damping` torque per
/// radian per second, as Karma has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftCone {
    pub stiffness: f32,
    pub damping: f32,
}

/// A joint whose swing limits are soft (see [`SoftCone`]), driven each step.
struct SoftJoint {
    joint: ImpulseJointHandle,
    first: RigidBodyHandle,
    second: RigidBodyHandle,
    /// The joint's frame in each body.
    frames: [Pose; 2],
    /// Half angles of the cone about the joint's y and z axes.
    limits: [f32; 2],
    cone: SoftCone,
}

/// One frame's contacts on the ragdoll bodies: what comes apart and what
/// the foley hears, decided after the step. Capped across all the frame's
/// fixed steps, as the debris foley's are.
struct RagdollContacts {
    min_speed: f32,
    /// Each ragdoll body's speed as its step began — the honest measure of
    /// how hard a contact found it. The force event's own speed carries
    /// the solver's penetration correction too, far more than the fall,
    /// so only the speed before the step decides what comes apart.
    pre: Mutex<HashMap<RigidBodyHandle, f32>>,
    hits: Mutex<Vec<(RigidBodyHandle, Vec3, f32, bool)>>,
}
impl RagdollContacts {
    fn take(self) -> Vec<(RigidBodyHandle, Vec3, f32, bool)> {
        self.hits.into_inner().unwrap_or_default()
    }
}
impl EventHandler for RagdollContacts {
    fn handle_collision_event(
        &self,
        _: &RigidBodySet,
        _: &ColliderSet,
        _: CollisionEvent,
        _: Option<&ContactPair>,
    ) {
    }
    fn handle_soft_body_tear_event(&self, _: &SoftBodySet, _: &SoftBodyTearEvent) {}
    fn handle_contact_force_event(
        &self,
        dt: Real,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        pair: &ContactPair,
        force: Real,
    ) {
        let Ok(mut hits) = self.hits.lock() else {
            return;
        };
        if hits.len() >= MAX_CONTACTS {
            return;
        }
        let Some((h, point, speed)) =
            foley::contact_hit(dt, force, self.min_speed, bodies, colliders, pair)
        else {
            return;
        };
        let hard = self
            .pre
            .lock()
            .is_ok_and(|pre| pre.get(&h).is_some_and(|v| *v >= GIB_CONTACT_SPEED));
        hits.push((h, point, speed, hard));
    }
}

pub struct AddOnPhysics {
    world: PhysicsWorld,
    soft: Vec<SoftJoint>,
    bodies: BTreeMap<u32, Body>,
    surroundings: Surroundings,
    pushers: Pushers,
    shots: Shots,
    accumulator: f32,
    snapshot: Arc<BTreeMap<u32, BodyState>>,
    /// What the jointed bodies' contacts sound like (the pack's
    /// brick-destruction audio, as for debris) — and what comes apart.
    foley: foley::Foley,
    /// The host's gibbing toggle (the Ragdoll Add-On's server setting,
    /// replicated per frame): off, hard hits and blasts still shove
    /// jointed bodies around, but their joints never give way — no
    /// Add-On ragdoll comes apart.
    gibbing: bool,
}

impl Default for AddOnPhysics {
    fn default() -> Self {
        Self {
            world: {
                // No swept CCD, whose position clamping tears a ragdoll's
                // limbs apart on landing; bodies use soft CCD instead.
                let mut world = crate::local_physics::new_world();
                world.integration_parameters.max_ccd_substeps = 0;
                world.integration_parameters.num_internal_pgs_iterations = JOINT_PASSES;
                world
            },
            soft: Vec::new(),
            bodies: BTreeMap::new(),
            surroundings: Surroundings::default(),
            pushers: Pushers::default(),
            shots: Shots::default(),
            accumulator: 0.0,
            snapshot: Arc::default(),
            foley: foley::Foley::default(),
            // On until the host says otherwise: the toggle rides every
            // frame's world view, and this stands in for the first frame.
            gibbing: true,
        }
    }
}

impl AddOnPhysics {
    pub fn len(&self) -> usize {
        self.bodies.len()
    }
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }
    /// The Add-On's bodies as last simulated, for its next frame.
    pub fn snapshot(&self) -> Arc<BTreeMap<u32, BodyState>> {
        self.snapshot.clone()
    }
    /// The foley policy the jointed bodies speak with (the pack's
    /// brick-destruction audio, as for debris): their contacts are heard,
    /// and the hardest of them come apart. Without one they still come
    /// apart — silently.
    pub fn set_audio_policy(&mut self, policy: Option<&bri_weapons::brick_audio::Policy>) {
        self.foley.set_policy(policy);
        let jointed: Vec<u32> = self
            .bodies
            .iter()
            .filter(|(_, b)| b.ragdoll)
            .map(|(id, _)| *id)
            .collect();
        for id in jointed {
            self.arm_contacts(id);
        }
    }
    /// Where its foley is heard from: the listener's ears.
    pub fn set_audio_listener(&mut self, position: Vec3) {
        self.foley.ear = position;
    }
    /// The host's gibbing toggle, as the frame's world says: off, hard
    /// hits and blasts still shove jointed bodies, but nothing comes
    /// apart. Set every frame — the host changes it while playing.
    pub fn set_gibbing(&mut self, gibbing: bool) {
        self.gibbing = gibbing;
    }
    /// What its foley heard this frame, to play.
    pub fn take_audio(&mut self) -> Vec<foley::Playback> {
        self.foley.take()
    }

    /// Whether `body` is here and its Add-On shares it.
    pub fn shares(&self, body: u32) -> bool {
        self.bodies.get(&body).is_some_and(|b| b.shared)
    }
    /// Apply one frame's requests, in the order the Add-On made them. The
    /// sandbox already checked them; a handle this world does not know
    /// (a body created and removed in one frame) is skipped. Requests from
    /// other Add-Ons (pushes and holds) reach only shared bodies.
    pub fn apply(&mut self, commands: &[PhysicsCommand]) {
        for command in commands {
            match *command {
                PhysicsCommand::Create { body, spec } => self.create(body, &spec),
                PhysicsCommand::Joint { a, b, spec } => self.join(a, b, &spec),
                PhysicsCommand::Remove { body } => self.remove(body),
                PhysicsCommand::Push { body, velocity } => {
                    if let Some(handle) = self.bodies.get(&body).map(|b| b.handle) {
                        let mass = self.world.bodies[handle].mass();
                        let change = Vec3::from(velocity)
                            .clamp_length_max(bri_client_sandbox::bodies::MAX_SPEED);
                        if let Some(b) = self.bodies.get_mut(&body) {
                            b.kicks.push(Kick {
                                impulse: change * mass,
                                point: None,
                            });
                        }
                        // A blast's push: the body's joints give way under
                        // it and what they held flies free.
                        if change.length() >= GIB_PUSH_SPEED {
                            let speed = (self.world.bodies[handle].linvel() + change).length();
                            self.give_way(body, speed);
                        }
                    }
                }
                PhysicsCommand::PushAt {
                    body,
                    velocity,
                    point,
                } => {
                    if let Some(handle) = self.bodies.get(&body).map(|b| b.handle) {
                        let mass = self.world.bodies[handle].mass();
                        let change = Vec3::from(velocity)
                            .clamp_length_max(bri_client_sandbox::bodies::MAX_SPEED);
                        if let Some(b) = self.bodies.get_mut(&body) {
                            b.kicks.push(Kick {
                                impulse: change * mass,
                                point: Some(Vec3::from(point)),
                            });
                        }
                        if change.length() >= GIB_PUSH_SPEED {
                            let speed = (self.world.bodies[handle].linvel() + change).length();
                            self.give_way(body, speed);
                        }
                    }
                }
                PhysicsCommand::Freeze { body } => self.freeze(body),
                PhysicsCommand::Hold {
                    body,
                    point,
                    target,
                    velocity,
                    max_accel,
                } => {
                    if let Some(b) = self.bodies.get_mut(&body) {
                        self.world.wake_up(b.handle, true);
                        b.holds.push(Hold {
                            point: Vec3::from(point),
                            target: Vec3::from(target),
                            velocity: Vec3::from(velocity),
                            max_accel,
                        });
                    }
                }
            }
        }
    }
    /// Hold `id` and everything jointed to it where it lies: fixed, so
    /// nothing moves it and it costs no simulation.
    fn freeze(&mut self, id: u32) {
        let Some(handle) = self.bodies.get(&id).map(|b| b.handle) else {
            return;
        };
        for h in Self::jointed(&self.world, handle) {
            let rb = &mut self.world.bodies[h];
            rb.set_linvel(vector(Vec3::ZERO), false);
            rb.set_angvel(vector(Vec3::ZERO), false);
            rb.set_body_type(RigidBodyType::Fixed, true);
        }
    }
    /// Set each soft joint's spring and damper for the coming step: on, aimed
    /// at the limit, for a swing past the cone, and off inside it.
    fn drive_soft_joints(&mut self) {
        let world = &mut self.world;
        self.soft
            .retain(|j| world.impulse_joints.get(j.joint).is_some());
        for j in &self.soft {
            let pose = |h: RigidBodyHandle, frame: &Pose| world.bodies[h].position() * *frame;
            let (p1, p2) = (pose(j.first, &j.frames[0]), pose(j.second, &j.frames[1]));
            // The second body's frame as seen from the first's, and the
            // angle the solver itself reads about each axis of it: twice
            // the arcsine of that axis's part of the turn (the sign of the
            // quaternion made so the real part is not negative).
            let mut relative = quat(p1.rotation).inverse() * quat(p2.rotation);
            if relative.w < 0.0 {
                relative = -relative;
            }
            let about = |part: f32| 2.0 * part.clamped(-1.0, 1.0).asin();
            let (pitch, yaw) = (about(relative.y), about(relative.z));
            let Some(joint) = world.impulse_joints.get_mut(j.joint, false) else {
                continue;
            };
            for (axis, angle, limit) in [
                (JointAxis::AngY, pitch, j.limits[0]),
                (JointAxis::AngZ, yaw, j.limits[1]),
            ] {
                let past = angle.abs() > limit;
                let target = limit.copysign(angle);
                let (k, c) = if past {
                    (j.cone.stiffness, j.cone.damping)
                } else {
                    (0.0, 0.0)
                };
                joint.data.set_motor_position(axis, target, k, c);
            }
        }
    }
    /// Take body `id` out of the world, with its joints and everything
    /// still asked of it. Every removal goes through here.
    fn remove(&mut self, id: u32) {
        if let Some(b) = self.bodies.remove(&id) {
            self.world.remove_body_with_colliders(b.handle, true);
        }
    }
    /// A very hard hit on a ragdoll: every joint on it gives way and what
    /// they held flies free. The foley hears the snap where it came apart,
    /// at `speed` — what the hit gave the body. A body without joints
    /// left (already given way) passes; it is still heard where it lands.
    /// The host's gibbing toggle off: the joint holds however hard the
    /// hit, and no snap is heard — every way-in (a blast's push, a hard
    /// contact) passes through here.
    fn give_way(&mut self, id: u32, speed: f32) {
        if !self.gibbing {
            return;
        }
        let Some(handle) = self.bodies.get(&id).filter(|b| b.ragdoll).map(|b| b.handle) else {
            return;
        };
        let removed: Vec<_> = self
            .world
            .impulse_joints
            .attached_joints(handle)
            .map(|(_, _, joint, _)| joint)
            .collect();
        if removed.is_empty() {
            return;
        }
        for joint in removed {
            // One at a time: each `remove` invalidates the solver's cached
            // joint assembly, and the bulk removal does not.
            self.world.impulse_joints.remove(joint, true);
        }
        let rb = &self.world.bodies[handle];
        self.foley.report(foley::Hit {
            source: foley::Source::Body(foley::body_key(handle)),
            kind: foley::Kind::Snap,
            point: rb.translation(),
            speed,
        });
    }
    /// Let a jointed body's colliders report their contacts: the foley
    /// hears everything over the softer of its two thresholds, and a
    /// contact over [`GIB_CONTACT_SPEED`] comes apart.
    fn arm_contacts(&mut self, id: u32) {
        let Some(handle) = self.bodies.get(&id).map(|b| b.handle) else {
            return;
        };
        let mass = self.world.bodies[handle].mass();
        let min = self
            .foley
            .policy
            .as_ref()
            .map_or(GIB_CONTACT_SPEED, |p| p.min_speed.min(GIB_CONTACT_SPEED));
        let colliders = self.world.bodies[handle].colliders().to_vec();
        for h in colliders {
            let c = &mut self.world.colliders[h];
            let mut events = c.active_events();
            events.set(ActiveEvents::CONTACT_FORCE_EVENTS, true);
            c.set_active_events(events);
            c.set_contact_force_event_threshold(mass * min / STEP);
        }
    }
    /// This frame's contact collector, when a jointed body has something
    /// to hear or feel.
    fn ragdoll_contacts(&self) -> Option<RagdollContacts> {
        if !self.bodies.values().any(|b| b.ragdoll) {
            return None;
        }
        let min_speed = self
            .foley
            .policy
            .as_ref()
            .map_or(GIB_CONTACT_SPEED, |p| p.min_speed.min(GIB_CONTACT_SPEED));
        Some(RagdollContacts {
            min_speed,
            pre: Mutex::new(HashMap::new()),
            hits: Mutex::new(Vec::new()),
        })
    }
    /// `handle` and every body jointed to it, directly or through others
    /// (a whole ragdoll from one limb).
    fn jointed(
        world: &PhysicsWorld,
        handle: RigidBodyHandle,
    ) -> std::collections::HashSet<RigidBodyHandle> {
        let joints = &world.impulse_joints;
        let mut seen = std::collections::HashSet::from([handle]);
        let mut next = vec![handle];
        while let Some(body) = next.pop() {
            for (a, b, _, _) in joints.attached_joints(body) {
                for other in [a, b] {
                    if seen.insert(other) {
                        next.push(other);
                    }
                }
            }
        }
        seen
    }
    /// The mass a force on `handle` moves: every body jointed to it (a
    /// ragdoll held by one hand), itself included.
    fn carried_mass(world: &PhysicsWorld, handle: RigidBodyHandle) -> f32 {
        Self::jointed(world, handle)
            .iter()
            .map(|h| world.bodies[*h].mass())
            .sum()
    }
    /// Whether any body of `group` lies on the world (the map, a brick,
    /// terrain): touching, within the solver's own allowed error, a fixed
    /// surface flat enough to be a floor by the player's own rule
    /// ([`bri_sim::player::FLOOR_DOT`]). A wall it leans on holds nothing up.
    fn lies_on_world(&self, group: &std::collections::HashSet<RigidBodyHandle>) -> bool {
        let touching = self.world.integration_parameters.allowed_linear_error();
        let fixed = |c: ColliderHandle| {
            self.world
                .colliders
                .get(c)
                .is_some_and(|c| c.parent().is_none())
        };
        group.iter().any(|h| {
            self.world.bodies[*h].colliders().iter().any(|c| {
                self.world.narrow_phase.contact_pairs_with(*c).any(|pair| {
                    // The normal points from the first collider to the
                    // second; turned here to point from the surface into
                    // the body it touches.
                    let (other, up) = if pair.collider1 == *c {
                        (pair.collider2, -1.0)
                    } else {
                        (pair.collider1, 1.0)
                    };
                    fixed(other)
                        && pair
                            .find_deepest_contact()
                            .is_some_and(|(manifold, point)| {
                                point.dist <= touching
                                    && manifold.data.normal.y * up > bri_sim::player::FLOOR_DOT
                            })
                })
            })
        })
    }
    /// Lay the oldest moving body that lies on the world still, with
    /// everything jointed to it (the oldest ragdoll down on the floor), so
    /// the next frames cost less: the game calls this when simulating the
    /// Add-On's bodies took longer than its budget, and old bodies come to
    /// rest while new ones keep moving. Bodies in the air are never stopped
    /// there. A settled body moves again when something hits or holds it.
    /// Only groups whose vertical and angular movement has slowed are
    /// eligible: first contact by a foot does not mean the body has fallen.
    /// Horizontal sliding can still be stopped under pressure. Returns
    /// whether a group was settled.
    pub fn settle_oldest(&mut self) -> bool {
        let mut seen = std::collections::HashSet::new();
        for handle in self.bodies.values().map(|b| b.handle) {
            if seen.contains(&handle) || self.world.bodies[handle].is_sleeping() {
                continue;
            }
            let group = Self::jointed(&self.world, handle);
            seen.extend(group.iter().copied());
            let nearly_settled = group.iter().all(|handle| {
                let body = &self.world.bodies[*handle];
                body.linvel().y.abs() < 0.3 && body.angvel().length() < 1.0
            });
            if nearly_settled && self.lies_on_world(&group) {
                for handle in group {
                    self.world.bodies[handle].sleep();
                }
                return true;
            }
        }
        false
    }
    /// This step's forces: the pushes waiting (`kicks`, all at once) and
    /// each hold pulling its point toward its target. Returns the bodies
    /// to clear after the step.
    fn forces(&mut self, dt: f32) -> Vec<RigidBodyHandle> {
        let mut touched = Vec::new();
        for body in self.bodies.values_mut() {
            if body.kicks.is_empty() && body.holds.is_empty() {
                continue;
            }
            for kick in body.kicks.drain(..) {
                let rb = &mut self.world.bodies[body.handle];
                let force = vector(kick.impulse / dt);
                match kick.point {
                    Some(point) => rb.add_force_at_point(force, vector(point), true),
                    None => rb.add_force(force, true),
                }
            }
            for hold in &body.holds {
                let mass = Self::carried_mass(&self.world, body.handle);
                let rb = &mut self.world.bodies[body.handle];
                let point = vec3(rb.position().transform_point(vector(hold.point)));
                let at = vec3(rb.velocity_at_point(vector(point)));
                let w = HOLD_FREQUENCY;
                let accel = ((hold.target - point) * (w * w) + (hold.velocity - at) * (2.0 * w))
                    .clamp_length_max(hold.max_accel);
                // Cancel gravity too, so a held body hangs where it is held.
                let accel = accel + Vec3::Y * crate::local_physics::GRAVITY;
                rb.add_force_at_point(vector(accel * mass), vector(point), true);
            }
            touched.push(body.handle);
        }
        touched
    }

    fn create(&mut self, id: u32, spec: &BodySpec) {
        let (shape, extent) = match spec.shape {
            Shape::Box([x, y, z]) => (
                ColliderBuilder::cuboid(x, y, z),
                Vec3::new(x, y, z).length(),
            ),
            Shape::Ball(r) => (ColliderBuilder::ball(r), r),
            Shape::Capsule(r, h) => (ColliderBuilder::capsule_y(h, r), r + h),
        };
        let offset = Vec3::from(spec.offset);
        let mut collider = shape
            .translation(vector(offset))
            .density(spec.density)
            .friction(spec.friction)
            .restitution(spec.bounce)
            .user_data(u128::from(spec.group) | BODY | if spec.ghost { GHOST } else { 0 });
        if spec.group != 0 || spec.ghost {
            collider = collider.active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
        }
        let body = RigidBodyBuilder::dynamic()
            .pose(Pose::from_parts(
                vector(Vec3::from(spec.position)),
                rotation(Quat::from_array(spec.rotation)),
            ))
            .linvel(vector(Vec3::from(spec.velocity)))
            .angvel(vector(Vec3::from(spec.spin)))
            .linear_damping(spec.linear_damping)
            .angular_damping(spec.angular_damping)
            // Predictive (soft) CCD: it adds contacts ahead of a fast body
            // instead of moving it back along its sweep, which would pull
            // one limb away from the rest.
            .soft_ccd_prediction(SOFT_CCD);
        // A body made under a handle it had replaces it, and nothing asked
        // of the old one moves the new.
        self.remove(id);
        let (handle, _) = self.world.insert(body, collider);
        self.bodies.insert(
            id,
            Body {
                handle,
                extent: extent + offset.length(),
                shared: spec.shared,
                group: spec.group,
                kicks: Vec::new(),
                holds: Vec::new(),
                limits: None,
                ragdoll: false,
            },
        );
    }

    /// Make body `id` out of `bone`'s shapes, replacing one it had. Several
    /// shapes share the bone's mass by volume.
    pub fn create_bone(&mut self, id: u32, bone: &BoneSpec) {
        let volume: f32 = bone.shapes.iter().map(|s| s.volume()).sum();
        let density = bone.mass / volume.max(f32::MIN_POSITIVE);
        let body = RigidBodyBuilder::dynamic()
            .pose(Pose::from_parts(
                vector(bone.position),
                rotation(bone.rotation),
            ))
            .linvel(vector(bone.velocity))
            .angvel(vector(bone.spin))
            .linear_damping(bone.linear_damping)
            .angular_damping(bone.angular_damping)
            .soft_ccd_prediction(SOFT_CCD);
        self.remove(id);
        let handle = self.world.insert_body(body);
        let mut extent = 0.0_f32;
        for part in &bone.shapes {
            let (builder, reach) = match part.shape {
                Shape::Box([x, y, z]) => (
                    ColliderBuilder::cuboid(x, y, z),
                    Vec3::new(x, y, z).length(),
                ),
                Shape::Ball(r) => (ColliderBuilder::ball(r), r),
                Shape::Capsule(r, h) => (ColliderBuilder::capsule_y(h, r), r + h),
            };
            extent = extent.max(reach + part.offset.length());
            let collider = builder
                .position(Pose::from_parts(
                    vector(part.offset),
                    rotation(part.rotation),
                ))
                .density(density)
                .friction(bone.friction)
                .restitution(bone.bounce)
                .user_data(u128::from(bone.group) | BODY)
                .active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
            self.world.insert_collider(collider, Some(handle));
        }
        self.bodies.insert(
            id,
            Body {
                handle,
                extent,
                shared: false,
                group: bone.group,
                kicks: Vec::new(),
                holds: Vec::new(),
                limits: Some((bone.max_speed, bone.max_spin)),
                ragdoll: false,
            },
        );
        self.foley.born(handle, 0.12);
    }

    /// A ball joint pinned at the spec's world anchor, its twist axis along
    /// the spec's axis, limited round where the bodies are now.
    fn join(&mut self, a: u32, b: u32, spec: &JointSpec) {
        let frame = Quat::from_rotation_arc(Vec3::X, Vec3::from(spec.axis));
        self.join_framed(
            a,
            b,
            Vec3::from(spec.anchor),
            frame,
            spec,
            spec.friction,
            None,
        );
    }

    /// [`Self::join`] with the joint's whole frame given (its x axis the
    /// twist axis, `spec.axis` unused) and the resistance to twisting
    /// apart from `spec.friction`, which resists swinging: a ragdoll joins
    /// in the bone's own.
    ///
    /// With a `soft` cone the swing about the joint's y and z axes has no
    /// stop; the spring and damper pull it back past the limit instead, as
    /// Karma's skeletal joints do.
    #[allow(clippy::too_many_arguments)]
    pub fn join_framed(
        &mut self,
        a: u32,
        b: u32,
        anchor: Vec3,
        frame: Quat,
        spec: &JointSpec,
        twist_friction: f32,
        soft: Option<SoftCone>,
    ) {
        let (Some(first), Some(second)) = (self.bodies.get(&a), self.bodies.get(&b)) else {
            return;
        };
        let frame = Pose::from_parts(vector(anchor), rotation(frame));
        let local = |h: RigidBodyHandle| self.world.bodies[h].position().inv_mul(&frame);
        let (frame1, frame2) = (local(first.handle), local(second.handle));
        // A hinge turns about the axis alone, between its low and high
        // limits; a ball also swings, by one half angle across and another
        // along (the cone of a shoulder).
        let (twist, swing, swing_second) = if spec.hinge {
            ([spec.hinge_low, spec.twist], 0.0, 0.0)
        } else {
            ([-spec.twist, spec.twist], spec.swing, spec.swing_second)
        };
        let soft = soft.filter(|_| !spec.hinge);
        let mut joint = SphericalJointBuilder::new()
            .local_frame1(frame1)
            .local_frame2(frame2)
            .contacts_enabled(false)
            .limits(JointAxis::AngX, twist)
            .motor_velocity(JointAxis::AngX, 0.0, twist_friction);
        if soft.is_none() {
            joint = joint
                .limits(JointAxis::AngY, [-swing, swing])
                .limits(JointAxis::AngZ, [-swing_second, swing_second])
                .motor_velocity(JointAxis::AngY, 0.0, spec.friction)
                .motor_velocity(JointAxis::AngZ, 0.0, spec.friction);
        } else {
            // Torque per radian, not per unit of inertia.
            joint = joint
                .motor_model(JointAxis::AngY, MotorModel::ForceBased)
                .motor_model(JointAxis::AngZ, MotorModel::ForceBased);
        }
        let (first, second) = (first.handle, second.handle);
        let handle = self.world.insert_impulse_joint(first, second, joint);
        if let Some(cone) = soft {
            self.soft.push(SoftJoint {
                joint: handle,
                first,
                second,
                frames: [frame1, frame2],
                limits: [swing, swing_second],
                cone,
            });
        }
        // Ragdoll now: its bones feel the world's hard contacts (and the
        // foley hears them), and very hard ones come apart.
        for id in [a, b] {
            if let Some(b) = self.bodies.get_mut(&id) {
                b.ragdoll = true;
            }
            self.arm_contacts(id);
        }
    }

    /// Advance by `dt` seconds with this frame's pushers and shots.
    pub fn advance(
        &mut self,
        dt: f32,
        building: &Building,
        pushers: &[Pusher],
        shots: &[Shot],
    ) -> Result<()> {
        ensure!(
            dt.is_finite() && dt >= 0.0,
            "Invalid Add-On physics frame time"
        );
        if self.bodies.is_empty() {
            self.accumulator = 0.0;
            self.surroundings.clear(&mut self.world);
            self.pushers.clear(&mut self.world);
            if !self.snapshot.is_empty() {
                self.snapshot = Arc::default();
            }
            return Ok(());
        }
        self.foley.begin(dt);
        let centers: Vec<(Vec3, f32)> = self
            .bodies
            .values()
            .map(|b| (vec3(self.world.bodies[b.handle].translation()), b.extent))
            .collect();
        self.pushers.update(&mut self.world, pushers, |p| {
            let reach = PUSHER_REACH + p.half.max_element();
            centers
                .iter()
                .any(|(c, extent)| c.distance(p.center) < reach + extent)
        });
        let owners: HashMap<RigidBodyHandle, u64> = self
            .bodies
            .iter()
            .map(|(id, b)| (b.handle, u64::from(*id)))
            .collect();
        for strike in self.shots.strike(&self.world, shots, &owners) {
            let Some(body) = u32::try_from(strike.body)
                .ok()
                .and_then(|id| self.bodies.get_mut(&id))
            else {
                continue;
            };
            // No faster than a hit can make it, however light the body.
            let mass = self.world.bodies[body.handle].mass();
            let impulse = (strike.direction * PROJECTILE_MASS * strike.speed)
                .clamp_length_max(MAX_SPEED * mass);
            body.kicks.push(Kick {
                impulse,
                point: Some(strike.point),
            });
        }
        let rebuilt = self.surroundings.sync(&mut self.world, building);
        if rebuilt {
            // Prepare new solids near sleepers. Surroundings owns local
            // wake-up on insertion; a new nearby non-touching brick must not
            // restart this body's sleep timer.
            for body in self.bodies.values() {
                let rb = &self.world.bodies[body.handle];
                if !rb.is_sleeping() {
                    continue;
                }
                let around =
                    Surroundings::reach(vec3(rb.translation()), Vec3::ZERO, body.extent, 0.0);
                self.surroundings
                    .load(&mut self.world, building, &[around], |_| false)?;
            }
        }
        self.accumulator += dt;
        let mut steps = (self.accumulator / STEP) as u32;
        if steps > MAX_STEPS {
            self.accumulator = 0.0;
            steps = MAX_STEPS;
        } else {
            self.accumulator -= steps as f32 * STEP;
        }
        if steps > 0 {
            let seconds = steps as f32 * STEP;
            let boxes: Vec<_> = self
                .bodies
                .values()
                .filter(|b| !self.world.bodies[b.handle].is_sleeping())
                .map(|b| {
                    let rb = &self.world.bodies[b.handle];
                    Surroundings::reach(
                        vec3(rb.translation()),
                        vec3(rb.linvel()),
                        b.extent,
                        seconds,
                    )
                })
                .collect();
            self.surroundings
                .load(&mut self.world, building, &boxes, |_| false)?;
            let contacts = self.ragdoll_contacts();
            for step in 1..=steps {
                self.pushers
                    .drive(&mut self.world, step as f32 / steps as f32);
                let touched = self.forces(STEP);
                self.drive_soft_joints();
                match &contacts {
                    Some(c) => {
                        if let Ok(mut pre) = c.pre.lock() {
                            pre.clear();
                            for b in self.bodies.values().filter(|b| b.ragdoll) {
                                let speed = self.world.bodies[b.handle].linvel().length();
                                pre.insert(b.handle, speed);
                            }
                        }
                        self.world.step_with_events(&Groups, c)
                    }
                    None => self.world.step_with_events(&Groups, &()),
                }
                for body in self.bodies.values() {
                    let Some((speed, spin)) = body.limits else {
                        continue;
                    };
                    let rb = &mut self.world.bodies[body.handle];
                    let (v, w) = (vec3(rb.linvel()), vec3(rb.angvel()));
                    if v.length() > speed {
                        rb.set_linvel(vector(v.clamp_length_max(speed)), false);
                    }
                    if w.length() > spin {
                        rb.set_angvel(vector(w.clamp_length_max(spin)), false);
                    }
                }
                for handle in touched {
                    if let Some(rb) = self.world.bodies.get_mut(handle) {
                        rb.reset_forces(false);
                    }
                }
            }
            self.pushers.settle();
            // What the ragdoll bodies' hard contacts were: the hardest
            // come apart, the rest the foley hears.
            if let Some(c) = contacts {
                for (handle, point, speed, hard) in c.take() {
                    let Some(id) = self
                        .bodies
                        .iter()
                        .find(|(_, b)| b.handle == handle)
                        .map(|(id, _)| *id)
                    else {
                        continue;
                    };
                    if hard {
                        self.give_way(id, speed);
                    }
                    self.foley.report(foley::Hit {
                        source: foley::Source::Body(foley::body_key(handle)),
                        kind: foley::Kind::Impact,
                        point,
                        speed,
                    });
                }
            }
            // A jointed body spinning fast enough to cut the air: the
            // foley hears the woosh of it, however it came by the spin.
            if self
                .foley
                .policy
                .as_ref()
                .is_some_and(|p| p.woosh.is_some())
            {
                for b in self.bodies.values().filter(|b| b.ragdoll) {
                    let rb = &self.world.bodies[b.handle];
                    let spin = vec3(rb.angvel()).length();
                    if spin > WOOSH_SPIN {
                        self.foley.report(foley::Hit {
                            source: foley::Source::Body(foley::body_key(b.handle)),
                            kind: foley::Kind::Woosh,
                            point: vec3(rb.translation()),
                            speed: spin,
                        });
                    }
                }
            }
        }
        // Holds last one frame: an Add-On holding sends them every frame.
        for body in self.bodies.values_mut() {
            body.holds.clear();
        }
        // A body the solver threw to infinity is gone.
        let lost: Vec<u32> = self
            .bodies
            .iter()
            .filter(|(_, b)| !self.world.bodies[b.handle].position().is_finite())
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.remove(id);
        }
        self.snapshot = Arc::new(
            self.bodies
                .iter()
                .map(|(id, b)| {
                    let rb = &self.world.bodies[b.handle];
                    (
                        *id,
                        BodyState {
                            position: vec3(rb.translation()).to_array(),
                            rotation: quat(*rb.rotation()).to_array(),
                            velocity: vec3(rb.linvel()).to_array(),
                            spin: vec3(rb.angvel()).to_array(),
                            resting: rb.is_sleeping(),
                            shared: b.shared,
                            group: b.group,
                            mass: rb.mass(),
                            radius: b.extent,
                        },
                    )
                })
                .collect(),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bri_client_sandbox::bodies::body_spec;

    fn floor() -> Building {
        crate::brick_debris::tests::building(&[]).0
    }

    fn spec(position: Vec3, group: u32) -> BodySpec {
        let mut r = [0.0; bri_client_sandbox::bodies::BODY_RECORD];
        r[..4].copy_from_slice(&[0.0, 0.25, 0.25, 0.25]);
        r[7..10].copy_from_slice(&position.to_array());
        r[13] = 1.0;
        r[20] = 1.0;
        r[21] = 0.8;
        r[23] = group as f32;
        r[25] = 0.5;
        body_spec(&r).unwrap()
    }

    fn run(physics: &mut AddOnPhysics, building: &Building, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            physics.advance(1.0 / 60.0, building, &[], &[]).unwrap();
        }
    }

    #[test]
    fn bodies_fall_land_and_are_reported_the_frame_after_they_are_made() {
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, 5.0, 0.0), 0),
        }]);
        assert!(physics.snapshot().is_empty(), "not simulated yet");
        run(&mut physics, &building, 3.0);
        let state = physics.snapshot()[&1];
        assert!(
            (0.1..0.5).contains(&state.position[1]),
            "rests on the ground: {state:?}"
        );
        physics.apply(&[PhysicsCommand::Push {
            body: 1,
            velocity: [0.0, 10.0, 0.0],
        }]);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        assert!(physics.snapshot()[&1].velocity[1] > 5.0, "pushed up");
        physics.apply(&[PhysicsCommand::Remove { body: 1 }]);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        assert!(physics.snapshot().is_empty() && physics.is_empty());
    }

    /// The world simulates exactly the bodies listed, each by a live
    /// handle: nothing outlives its body.
    fn assert_consistent(physics: &AddOnPhysics, case: &str) {
        assert_eq!(
            physics.world.bodies.len(),
            physics.bodies.len(),
            "{case}: every simulated body is listed"
        );
        for (id, body) in &physics.bodies {
            assert!(
                physics.world.bodies.get(body.handle).is_some(),
                "{case}: body {id} is simulated"
            );
        }
    }

    fn create(body: u32, position: Vec3) -> PhysicsCommand {
        PhysicsCommand::Create {
            body,
            spec: spec(position, 0),
        }
    }

    #[test]
    fn a_push_or_hold_on_a_body_removed_before_the_step_is_dropped_with_it() {
        // Max, v0.2.8 soccer with bots: the host crashed ("No element at
        // index", addon_physics.rs:281) and took the server with it. A push
        // waits for the next step holding the body's simulation handle; the
        // Add-On removed the body first (in the same frame, or on the next
        // one when its frame was too short for a step, as most are at
        // 165 fps against a 120 Hz step), and the step looked it up.
        let building = floor();
        let push = PhysicsCommand::Push {
            body: 1,
            velocity: [0.0, 10.0, 0.0],
        };
        let hold = PhysicsCommand::Hold {
            body: 1,
            point: [0.0; 3],
            target: [0.0, 5.0, 0.0],
            velocity: [0.0; 3],
            max_accel: 400.0,
        };
        let remove = PhysicsCommand::Remove { body: 1 };
        // Frames: the requests, then how long the frame was. One too short
        // for a step leaves what was asked waiting for one.
        let (step, none) = (1.0 / 60.0, 0.0);
        for (case, frames) in [
            ("push then remove", vec![(vec![push, remove], step)]),
            ("hold then remove", vec![(vec![hold, remove], step)]),
            (
                "push, a frame with no step, remove",
                vec![(vec![push], none), (vec![remove], step)],
            ),
            (
                "hold, a frame with no step, remove",
                vec![(vec![hold], none), (vec![remove], step)],
            ),
        ] {
            let mut physics = AddOnPhysics::default();
            physics.apply(&[
                create(1, Vec3::new(0.0, 0.3, 0.0)),
                create(2, Vec3::new(3.0, 0.3, 0.0)),
            ]);
            run(&mut physics, &building, 1.0);
            for (commands, dt) in frames {
                physics.apply(&commands);
                physics.advance(dt, &building, &[], &[]).unwrap();
            }
            let bodies = physics.snapshot();
            assert!(!bodies.contains_key(&1), "{case}: removed");
            assert!(
                bodies[&2].velocity[1].abs() < 0.5,
                "{case}: the other body is left alone: {:?}",
                bodies[&2]
            );
            assert_consistent(&physics, case);
        }
    }

    #[test]
    fn a_shot_through_a_body_removed_before_the_step_is_dropped_with_it() {
        // A projectile's hit, like a push, waits for the next step. Another
        // body stays, so the world is not simply emptied.
        let building = floor();
        for removed in [false, true] {
            let mut physics = AddOnPhysics::default();
            physics.apply(&[
                create(1, Vec3::new(0.0, 0.3, 0.0)),
                create(2, Vec3::new(0.0, 0.3, 3.0)),
            ]);
            run(&mut physics, &building, 1.0);
            let shot = |x: f32| Shot {
                id: 7,
                position: Vec3::new(x, 0.3, 0.0),
                velocity: Vec3::new(100.0, 0.0, 0.0),
            };
            physics.advance(0.0, &building, &[], &[shot(-2.0)]).unwrap();
            // Through the body, in a frame with no step.
            physics.advance(0.0, &building, &[], &[shot(2.0)]).unwrap();
            if removed {
                physics.apply(&[PhysicsCommand::Remove { body: 1 }]);
            }
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            if removed {
                assert!(!physics.snapshot().contains_key(&1), "removed");
            } else {
                let hit = physics.snapshot()[&1];
                assert!(hit.velocity[0] > 1.0, "the shot hit it: {hit:?}");
            }
            assert_consistent(&physics, "shot");
        }
    }

    #[test]
    fn a_push_for_a_removed_body_never_moves_the_body_made_in_its_place() {
        // The simulation reuses a removed body's slot for the next body
        // made, and an Add-On may make a body under a handle it had: what
        // was asked of the old body must not land on the new one.
        let building = floor();
        for (case, replace, new) in [
            (
                "removed, then another made",
                vec![
                    PhysicsCommand::Remove { body: 1 },
                    create(2, Vec3::new(0.0, 0.3, 0.0)),
                ],
                2,
            ),
            (
                "made again under its handle",
                vec![create(1, Vec3::new(0.0, 0.3, 0.0))],
                1,
            ),
        ] {
            let mut physics = AddOnPhysics::default();
            physics.apply(&[create(1, Vec3::new(0.0, 0.3, 0.0))]);
            run(&mut physics, &building, 1.0);
            physics.apply(&[PhysicsCommand::Push {
                body: 1,
                velocity: [0.0, 20.0, 0.0],
            }]);
            physics.advance(0.0, &building, &[], &[]).unwrap();
            physics.apply(&replace);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            let made = physics.snapshot()[&new];
            assert!(made.velocity[1] < 2.0, "{case}: not pushed: {made:?}");
            assert_consistent(&physics, case);
        }
    }

    #[test]
    fn a_body_at_top_speed_stops_on_a_thin_brick() {
        // Soft CCD (no swept clamping, which tore ragdoll joints apart)
        // must still stop the fastest body on one brick high in the air.
        let (building, _) = crate::brick_debris::tests::building(&[(7, [0.0, 5.1, 0.0])]);
        let mut physics = AddOnPhysics::default();
        let mut body = spec(Vec3::new(0.0, 9.0, 0.0), 0);
        body.velocity = [0.0, -bri_client_sandbox::bodies::MAX_SPEED, 0.0];
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: body,
        }]);
        // A 1x1 brick: it lands, bounces and tumbles off the edge later.
        let mut lowest = f32::MAX;
        for _ in 0..15 {
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            lowest = lowest.min(physics.snapshot()[&1].position[1]);
        }
        assert!(lowest > 5.3, "stopped on the brick's top: {lowest}");
    }

    #[test]
    fn a_ghost_body_falls_through_other_bodies_but_not_the_world() {
        let building = floor();
        let ghosted = |ghost: bool| {
            let mut physics = AddOnPhysics::default();
            let mut low = spec(Vec3::new(0.0, 0.6, 0.0), 0);
            low.ghost = ghost;
            // Drops onto the lower box from just above it.
            let high = spec(Vec3::new(0.0, 3.0, 0.0), 0);
            physics.apply(&[
                PhysicsCommand::Create { body: 1, spec: low },
                PhysicsCommand::Create {
                    body: 2,
                    spec: high,
                },
            ]);
            run(&mut physics, &building, 2.0);
            physics.snapshot()
        };
        let solid = ghosted(false);
        assert!(solid[&2].position[1] > 0.6, "rests on the other body");
        let ghost = ghosted(true);
        assert!(
            ghost[&2].position[1] < 0.5 && ghost[&1].position[1] < 0.5,
            "both reach the world: {ghost:?}"
        );
    }

    #[test]
    fn a_frozen_ragdoll_stays_where_it_lies_and_is_not_moved() {
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.apply(&[
            PhysicsCommand::Create {
                body: 1,
                spec: spec(Vec3::new(0.0, 4.0, 0.0), 3),
            },
            PhysicsCommand::Create {
                body: 2,
                spec: spec(Vec3::new(0.0, 4.6, 0.0), 3),
            },
            PhysicsCommand::Joint {
                a: 1,
                b: 2,
                spec: JointSpec {
                    anchor: [0.0, 4.3, 0.0],
                    axis: [0.0, 1.0, 0.0],
                    swing: 0.5,
                    twist: 0.2,
                    swing_second: 0.5,
                    hinge: false,
                    hinge_low: 0.0,
                    friction: 0.0,
                },
            },
        ]);
        run(&mut physics, &building, 0.3);
        physics.apply(&[PhysicsCommand::Freeze { body: 1 }]);
        run(&mut physics, &building, 0.1);
        let frozen = physics.snapshot();
        physics.apply(&[PhysicsCommand::Push {
            body: 2,
            velocity: [5.0, 5.0, 0.0],
        }]);
        run(&mut physics, &building, 2.0);
        let later = physics.snapshot();
        for body in [1, 2] {
            assert_eq!(
                frozen[&body].position, later[&body].position,
                "body {body} stays put"
            );
        }
        assert!(frozen[&1].position[1] < 4.0, "it had begun to fall");
    }

    #[test]
    fn a_push_at_a_point_off_the_centre_spins_the_body() {
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, 6.0, 0.0), 0),
        }]);
        physics.apply(&[PhysicsCommand::PushAt {
            body: 1,
            velocity: [4.0, 0.0, 0.0],
            point: [0.0, 6.2, 0.0],
        }]);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        let state = physics.snapshot()[&1];
        assert!(state.velocity[0] > 1.0, "moved: {state:?}");
        assert!(
            Vec3::from(state.spin).length() > 0.5,
            "and turned: {state:?}"
        );
    }

    #[test]
    fn a_joint_holds_two_bodies_together_and_a_group_lets_them_overlap() {
        let building = floor();
        let mut physics = AddOnPhysics::default();
        // Two boxes overlapping by half, jointed at the top one's base.
        physics.apply(&[
            PhysicsCommand::Create {
                body: 1,
                spec: spec(Vec3::new(0.0, 4.0, 0.0), 3),
            },
            PhysicsCommand::Create {
                body: 2,
                spec: spec(Vec3::new(0.25, 4.0, 0.0), 3),
            },
            PhysicsCommand::Joint {
                a: 1,
                b: 2,
                spec: JointSpec {
                    anchor: [0.125, 4.0, 0.0],
                    axis: [1.0, 0.0, 0.0],
                    swing: 0.5,
                    twist: 0.2,
                    swing_second: 0.5,
                    hinge: false,
                    hinge_low: 0.0,
                    friction: 0.0,
                },
            },
        ]);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        let start = physics.snapshot();
        let gap = |s: &BTreeMap<u32, BodyState>| {
            Vec3::from(s[&1].position).distance(Vec3::from(s[&2].position))
        };
        assert!(
            (gap(&start) - 0.25).abs() < 0.02,
            "same group: not pushed apart"
        );
        run(&mut physics, &building, 2.0);
        let end = physics.snapshot();
        assert!(end[&1].position[1] < 1.5, "fell together: {end:?}");
        assert!(gap(&end) < 0.6, "held by the joint: {}", gap(&end));
    }

    #[test]
    fn a_build_change_elsewhere_leaves_resting_bodies_alone() {
        // Max, v0.2.5: ragdolls stopped working in busy minigames. Any brick
        // changing anywhere (a door, a blinking light) dropped every brick
        // round every body and woke them all, so ragdolls never rested and
        // their physics outran the Add-On's budget, which stops it.
        let (mut building, mut world) =
            crate::brick_debris::tests::building(&[(7, [0.0, 5.1, 0.0])]);
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, 6.0, 0.0), 0),
        }]);
        run(&mut physics, &building, 3.0);
        assert!(physics.snapshot()[&1].resting, "settled on the brick");
        let solid = physics.surroundings.len();
        // A brick far away comes and goes.
        for _ in 0..4 {
            if world.bricks.remove(&8).is_none() {
                world.bricks.insert(
                    8,
                    bri_world::Brick::new(
                        bri_world::ContentRef::Resolved("brick".into()),
                        [40.0, 0.3, 40.0],
                        1,
                    ),
                );
            }
            assert!(building.sync_world(&world).unwrap(), "the build changed");
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            assert!(physics.snapshot()[&1].resting, "left resting");
            assert_eq!(physics.surroundings.len(), solid, "nothing rebuilt");
        }
        // The brick it lies on goes: it falls to the ground.
        world.bricks.remove(&7);
        building.sync_world(&world).unwrap();
        run(&mut physics, &building, 2.0);
        let y = physics.snapshot()[&1].position[1];
        assert!(y < 1.0, "fell when its brick went: {y}");
    }

    #[test]
    fn a_brick_built_into_a_resting_body_wakes_it() {
        let (mut building, mut world) = crate::brick_debris::tests::building(&[]);
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.6, 1.0, 0.0), 0),
        }]);
        run(&mut physics, &building, 3.0);
        assert!(physics.snapshot()[&1].resting, "settled on the ground");
        world.bricks.insert(
            7,
            bri_world::Brick::new(
                bri_world::ContentRef::Resolved("brick".into()),
                [1.0, 0.3, 0.0],
                1,
            ),
        );
        building.sync_world(&world).unwrap();
        let before = physics.snapshot()[&1].position;
        run(&mut physics, &building, 2.0);
        let after = physics.snapshot()[&1].position;
        assert!(
            after != before,
            "the brick built into it moved it: {after:?}"
        );
    }

    /// Three bodies in a jointed row from `first`, `y` up, group `group`.
    fn chain(first: u32, y: f32, group: u32) -> Vec<PhysicsCommand> {
        let mut commands = Vec::new();
        for (n, x) in [0.0, 0.5, 1.0].into_iter().enumerate() {
            commands.push(PhysicsCommand::Create {
                body: first + n as u32,
                spec: spec(Vec3::new(x, y, group as f32 * 3.0), group),
            });
        }
        for (a, x) in [(first, 0.25), (first + 1, 0.75)] {
            commands.push(PhysicsCommand::Joint {
                a,
                b: a + 1,
                spec: JointSpec {
                    anchor: [x, y, group as f32 * 3.0],
                    axis: [1.0, 0.0, 0.0],
                    swing: 1.0,
                    twist: 1.0,
                    swing_second: 1.0,
                    hinge: false,
                    hinge_low: 0.0,
                    friction: 0.0,
                },
            });
        }
        commands
    }

    #[test]
    fn settling_never_sticks_a_body_to_a_wall() {
        // A corpse blasted against a wall touches the world but nothing holds
        // it up: it slides down the wall, never frozen to it.
        let wall = ColliderBuilder::cuboid(0.5, 20.0, 20.0).translation(Vector::new(2.0, 0.0, 0.0));
        let definitions = bri_sim::definitions::Definitions {
            entries: Default::default(),
        };
        let building = Building::new(definitions, vec![wall]).unwrap();
        let mut physics = AddOnPhysics::default();
        physics.apply(&chain(1, 10.0, 1));
        let mut touched = false;
        for _ in 0..30 {
            // Pressed against it, as a blast holds a body to a wall.
            for body in 1..=3 {
                physics.apply(&[PhysicsCommand::Push {
                    body,
                    velocity: [1.0, 0.0, 0.0],
                }]);
            }
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            touched |= physics.snapshot()[&3].position[0] > 1.2;
            assert!(!physics.settle_oldest(), "never frozen to the wall");
        }
        assert!(touched, "it reached the wall");
        let y = physics.snapshot()[&1].position[1];
        assert!(y < 9.0, "slid down the wall: {y}");
    }

    #[test]
    fn settling_lays_the_oldest_ragdoll_on_the_floor_still_never_one_in_the_air() {
        // Max, v0.2.5 bot match: "Ragdoll stopped: its physics were too
        // heavy". Over budget, the oldest ragdoll lying on the floor comes to
        // rest instead; one thrown into the air flies on.
        let building = floor();
        let mut physics = AddOnPhysics::default();
        // The oldest, high in the air; a newer one sliding along the floor.
        physics.apply(&chain(1, 8.0, 1));
        physics.apply(&chain(4, 0.3, 2));
        for body in 4..=6 {
            physics.apply(&[PhysicsCommand::Push {
                body,
                velocity: [4.0, 0.0, 0.0],
            }]);
        }
        run(&mut physics, &building, 0.1);
        assert!(physics.settle_oldest(), "the one on the floor settles");
        let settled = physics.snapshot();
        run(&mut physics, &building, 0.1);
        let now = physics.snapshot();
        for body in 4..=6 {
            assert_eq!(
                now[&body].position, settled[&body].position,
                "{body}, on the floor, lies still"
            );
        }
        for body in 1..=3 {
            assert!(
                now[&body].position[1] < settled[&body].position[1] - 0.2,
                "{body} keeps falling"
            );
        }
        // Only the one in the air is moving: nothing settles in mid-air.
        assert!(!physics.settle_oldest(), "never stopped in the air");
        let airborne = physics.snapshot();
        run(&mut physics, &building, 0.1);
        assert!(physics.snapshot()[&1].position[1] < airborne[&1].position[1]);
        // Down on the floor and still tumbling, it settles too.
        run(&mut physics, &building, 0.8);
        assert!(physics.settle_oldest(), "landed");
    }

    #[test]
    fn a_hold_lifts_everything_jointed_to_the_body_it_holds() {
        // The Gravity Gun holding a ragdoll by one hand carries the whole
        // Blockhead, not just the hand's own weight.
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let mut commands = Vec::new();
        for (n, x) in [0.0, 0.5, 1.0].into_iter().enumerate() {
            commands.push(PhysicsCommand::Create {
                body: n as u32 + 1,
                spec: spec(Vec3::new(x, 0.3, 0.0), 3),
            });
        }
        for (a, x) in [(1, 0.25), (2, 0.75)] {
            commands.push(PhysicsCommand::Joint {
                a,
                b: a + 1,
                spec: JointSpec {
                    anchor: [x, 0.3, 0.0],
                    axis: [1.0, 0.0, 0.0],
                    swing: 1.0,
                    twist: 1.0,
                    swing_second: 1.0,
                    hinge: false,
                    hinge_low: 0.0,
                    friction: 0.0,
                },
            });
        }
        physics.apply(&commands);
        let target = Vec3::new(0.0, 3.0, 0.0);
        for _ in 0..120 {
            physics.apply(&[PhysicsCommand::Hold {
                body: 1,
                point: [0.0; 3],
                target: target.to_array(),
                velocity: [0.0; 3],
                max_accel: 400.0,
            }]);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        }
        let held = physics.snapshot()[&1];
        assert!(
            Vec3::from(held.position).distance(target) < 0.5,
            "held up with the rest hanging from it: {held:?}"
        );
    }

    #[test]
    fn a_hold_carries_a_body_to_its_target_and_it_keeps_its_momentum_after() {
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, 0.3, 0.0), 0),
        }]);
        run(&mut physics, &building, 0.5);
        let target = Vec3::new(2.0, 3.0, 0.0);
        for _ in 0..90 {
            physics.apply(&[PhysicsCommand::Hold {
                body: 1,
                point: [0.25, 0.0, 0.0],
                target: target.to_array(),
                velocity: [0.0; 3],
                max_accel: 400.0,
            }]);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        }
        let held = physics.snapshot()[&1];
        assert!(
            Vec3::from(held.position).distance(target) < 0.5,
            "held up at the target: {held:?}"
        );
        // Thrown: the push flies on once the hold stops.
        physics.apply(&[PhysicsCommand::Push {
            body: 1,
            velocity: [20.0, 0.0, 0.0],
        }]);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        assert!(physics.snapshot()[&1].velocity[0] > 15.0);
    }

    #[test]
    fn a_player_walking_through_bodies_shoves_them() {
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, 0.3, 0.0), 0),
        }]);
        run(&mut physics, &building, 1.0);
        for i in 0..60 {
            let x = -2.0 + i as f32 * 0.05;
            let pusher = Pusher {
                id: 9,
                center: Vec3::new(x, 1.2, 0.0),
                rotation: Quat::IDENTITY,
                half: Vec3::new(0.6, 1.2, 0.6),
                shape: None,
            };
            physics
                .advance(1.0 / 60.0, &building, &[pusher], &[])
                .unwrap();
        }
        assert!(physics.snapshot()[&1].position[0] > 0.5, "shoved along +x");
    }

    mod blockhead {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../client-sandbox/tests/support/blockhead.rs"
        ));
    }

    /// The Ragdoll showcase Add-On (`packages/showcase/ragdoll/content`) driving
    /// this world as the game does: a player dies at a run, the body flops
    /// to the ground and settles in one piece.
    #[test]
    fn the_ragdoll_add_on_falls_in_one_piece_and_settles() {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let world = Arc::new(World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                velocity: [4.0, 0.0, 0.0],
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead(feet))].into(),
            ..Default::default()
        });
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let mut posed = 0;
        // Eight seconds, not four: a jointed ragdoll trades energy through
        // its joints for a few seconds after it first looks settled, and
        // this Add-On's code hash seeds its randomness — so every edit of
        // its WAT reshuffles which limb wobbles longest. The window has
        // room for the wobble to die, whatever the seed deals.
        for _ in 0..480 {
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world: world.clone(),
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            posed = out.poses.first().map_or(0, |p| p.nodes.len());
            physics.apply(&out.physics);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        }
        let bodies = physics.snapshot();
        assert_eq!((bodies.len(), posed), (9, 9));
        let torso = Vec3::from(bodies.values().next().unwrap().position);
        for (id, body) in bodies.iter() {
            let at = Vec3::from(body.position);
            assert!(at.is_finite(), "{id}: {body:?}");
            assert!(
                (-0.1..1.5).contains(&at.y),
                "{id} lies on the ground: {body:?}"
            );
            assert!(at.distance(torso) < 2.0, "{id} stays joined: {body:?}");
            assert!(
                Vec3::from(body.velocity).length() < 1.0,
                "{id} settles: {body:?}"
            );
        }
        assert!(torso.x > 0.3, "carried on as it fell: {torso}");
    }

    #[test]
    fn the_ragdoll_add_on_blasted_then_respawned_at_165_fps_lets_its_bodies_go() {
        // The v0.2.8 soccer crash as the real Ragdoll plays it, with bots
        // dying round the pitch: a corpse blasted (every limb pushed), then
        // its player respawning (every limb removed) on the next frame,
        // while another corpse still lies there, at Max's 6.1 ms frames,
        // where about one frame in four holds no 120 Hz step. Each start
        // frame lands the blast on a different step phase.
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let building = floor();
        let dt = 0.0061;
        let feet = [0.0, 0.0, 0.0];
        let other = [6.0, 0.0, 0.0];
        let player = |alive: bool, life: u64, velocity: [f32; 3]| {
            Arc::new(World {
                local: 1,
                players: vec![
                    bri_client_sandbox::world::Player {
                        id: 7,
                        alive,
                        feet,
                        velocity,
                        life,
                        ..Default::default()
                    },
                    bri_client_sandbox::world::Player {
                        id: 8,
                        alive: false,
                        feet: other,
                        life: 1,
                        ..Default::default()
                    },
                ],
                skeletons: [
                    (7, blockhead::blockhead(feet)),
                    (8, blockhead::blockhead(other)),
                ]
                .into(),
                ..Default::default()
            })
        };
        let mut pushed_without_a_step = 0;
        for start in 40..48 {
            let mut addon = Sandbox::new()
                .unwrap()
                .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
                .unwrap();
            let mut physics = AddOnPhysics::default();
            let mut frame = |physics: &mut AddOnPhysics, world: Arc<World>| {
                let out = addon
                    .frame(FrameInput {
                        dt,
                        world,
                        bodies: physics.snapshot(),
                        ..Default::default()
                    })
                    .unwrap()
                    .clone();
                physics.apply(&out.physics);
                let before = physics.accumulator;
                physics.advance(dt, &building, &[], &[]).unwrap();
                let stepped = before + dt >= STEP;
                let pushes = out
                    .physics
                    .iter()
                    .filter(|c| matches!(c, PhysicsCommand::Push { .. }))
                    .count();
                (pushes, stepped)
            };
            for _ in 0..start {
                frame(&mut physics, player(false, 1, [0.0; 3]));
            }
            assert_eq!(physics.len(), 18, "start {start}: both ragdolls are up");
            let (pushes, stepped) = frame(&mut physics, player(false, 1, [0.0, 25.0, 15.0]));
            assert_eq!(pushes, 9, "start {start}: the blast pushed every limb");
            if !stepped {
                pushed_without_a_step += 1;
            }
            frame(&mut physics, player(true, 2, [0.0; 3]));
            assert_eq!(physics.len(), 9, "start {start}: the respawn removed one");
            assert_consistent(&physics, "ragdoll");
        }
        assert!(
            pushed_without_a_step > 0,
            "some blast landed on a frame with no step"
        );
    }

    /// A lethal explosion as the game plays it: the player walks along at a
    /// stroll, then one frame the blast kills them and the corpse is already
    /// moving at blast speed. The ragdoll is born moving — there is no later
    /// frame for a spike to be noticed on — so the build frame itself has to
    /// push every limb, and the pushes' strength has to leave every joint
    /// give way: nine bones, none of them still held.
    #[test]
    fn a_lethal_blast_gibs_the_ragdoll_it_builds_at_blast_speed() {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let world = |alive: bool, velocity: [f32; 3]| {
            Arc::new(World {
                local: 1,
                players: vec![bri_client_sandbox::world::Player {
                    id: 7,
                    alive,
                    feet,
                    velocity,
                    gibbing: true,
                    ..Default::default()
                }],
                skeletons: [(7, blockhead::blockhead(feet))].into(),
                ..Default::default()
            })
        };
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let mut frame = |physics: &mut AddOnPhysics, world: Arc<World>| {
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world,
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            let pushes = out
                .physics
                .iter()
                .filter(|c| matches!(c, PhysicsCommand::Push { .. }))
                .count();
            physics.apply(&out.physics);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            pushes
        };
        // A stroll along: the speed the script's memory keeps for them.
        for _ in 0..30 {
            frame(&mut physics, world(true, [2.0, 0.0, 0.0]));
        }
        assert_eq!(physics.len(), 0, "a living player has no ragdoll yet");
        // The blast: one frame the player is dead at blast speed.
        let pushes = frame(&mut physics, world(false, [0.0, 25.0, 15.0]));
        assert_eq!(pushes, 9, "the build frame pushed every limb");
        assert_eq!(
            physics.world.impulse_joints.len(),
            0,
            "the blast's push left joints holding"
        );
        assert_eq!(physics.snapshot().len(), 9, "gibbing kept every bone");
    }

    /// A killing blow of at least twice their max health (`Vitals::gib`,
    /// record flag 8) takes the body apart where it lies: no blast to
    /// measure, the ragdoll is born with the corpse's nil motion, and
    /// every limb is pushed up and away hard enough that its joint gives
    /// way as it is born.
    #[test]
    fn a_killing_blow_of_twice_the_max_health_takes_the_ragdoll_apart_where_it_lies() {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let world = Arc::new(World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                gib: true,
                gibbing: true,
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead(feet))].into(),
            ..Default::default()
        });
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let out = addon
            .frame(FrameInput {
                dt: 1.0 / 60.0,
                world,
                bodies: physics.snapshot(),
                ..Default::default()
            })
            .unwrap();
        let pushes = out
            .physics
            .iter()
            .filter(|c| matches!(c, PhysicsCommand::Push { .. }))
            .count();
        physics.apply(&out.physics);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        assert_eq!(pushes, 9, "the killing blow pushed every limb free");
        assert_eq!(
            physics.world.impulse_joints.len(),
            0,
            "the blow left joints holding"
        );
        assert_eq!(physics.snapshot().len(), 9, "gibbing kept every bone");
        // Up and away: every limb flies.
        let slowest = physics
            .snapshot()
            .values()
            .map(|b| b.velocity[1])
            .fold(f32::INFINITY, f32::min);
        assert!(slowest > 10.0, "the blow threw every limb up: {slowest}");
    }

    /// A hatted player killed by a blow of twice their max health, as the
    /// game plays it: the ragdoll is born apart and the hat flies with
    /// the limbs — a body of its own that soars with them, lands on the
    /// floor and keeps being posed while everything settles.
    #[test]
    fn a_gibbed_player_loses_their_hat_to_the_air_with_it() {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let world = Arc::new(World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                gib: true,
                gibbing: true,
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead_hatted(feet))].into(),
            ..Default::default()
        });
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let mut posed = 0;
        // The hat: the one body born above the standing head (at y 3.2).
        let mut hat = None;
        let mut hat_highest = f32::MIN;
        // Until every body lies calm on the ground for half a second — the
        // Add-On's code hash seeds its randomness, so the wobble a jointed
        // ragdoll trades energy through lasts a different number of frames
        // with every edit of its WAT, and the pop's apex must not pass
        // for a landing.
        let mut settled = None;
        let mut calm = 0;
        for frame in 0..600 {
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world: world.clone(),
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            posed = out.poses.first().map_or(0, |p| p.nodes.len());
            physics.apply(&out.physics);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            let bodies = physics.snapshot();
            hat = hat.or_else(|| {
                bodies
                    .iter()
                    .find(|(_, b)| b.position[1] > 3.0)
                    .map(|(id, _)| *id)
            });
            if let Some(hat) = hat {
                hat_highest = hat_highest.max(Vec3::from(bodies[&hat].position).y);
            }
            let quiet = bodies
                .values()
                .all(|b| Vec3::from(b.velocity).length() < 1.0 && Vec3::from(b.position).y < 1.5);
            calm = if quiet { calm + 1 } else { 0 };
            if calm >= 30 {
                settled = Some(frame);
                break;
            }
        }
        let bodies = physics.snapshot();
        // Nine limbs and the hat: ten bodies, all ten posed every frame.
        assert_eq!((bodies.len(), posed), (10, 10));
        let hat = hat.expect("the hat is a body");
        // Thrown with the limbs, far above where it stood on the head.
        assert!(hat_highest > 5.0, "the hat flew: {hat_highest}");
        assert!(
            bodies.contains_key(&hat),
            "the hat's body outlives the fall"
        );
        assert!(
            settled.is_some(),
            "the gibbed ragdoll settles on the ground within ten seconds"
        );
        // And everything, the hat included, lies on the ground and settles.
        for (id, body) in bodies.iter() {
            let at = Vec3::from(body.position);
            assert!(at.is_finite(), "{id}: {body:?}");
            assert!(
                (-0.1..1.5).contains(&at.y),
                "{id} lies on the ground: {body:?}"
            );
            assert!(
                Vec3::from(body.velocity).length() < 1.0,
                "{id} settles: {body:?}"
            );
        }
    }

    /// How far apart each joint's two halves are now, for the Ragdoll's
    /// joints as made (`joints`: first body, second body, anchor), given
    /// where the bodies were made (`made`).
    /// A map floor as interiors are: one layer of triangles, facing up or
    /// (authored the other way round) down.
    fn map_floor(up: bool, y: f32) -> Building {
        let s = 100.0;
        let points = vec![
            Vector::new(-s, y, -s),
            Vector::new(s, y, -s),
            Vector::new(s, y, s),
            Vector::new(-s, y, s),
        ];
        let indices = if up {
            vec![[0, 3, 2], [0, 2, 1]]
        } else {
            vec![[0, 2, 3], [0, 1, 2]]
        };
        let floor = ColliderBuilder::trimesh_with_flags(
            points,
            indices,
            rapier3d::prelude::TriMeshFlags::FIX_INTERNAL_EDGES,
        )
        .unwrap();
        let definitions = bri_sim::definitions::Definitions {
            entries: Default::default(),
        };
        Building::new(definitions, vec![floor]).unwrap()
    }

    /// The Ragdoll Add-On's corpse of a Blockhead standing at `feet`,
    /// thrown by `kick` at frame 20; the lowest any body got in 5 s.
    fn ragdoll_lowest(building: &Building, feet: [f32; 3], kick: [f32; 3]) -> f32 {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let mut world = World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead(feet))].into(),
            ..Default::default()
        };
        let mut physics = AddOnPhysics::default();
        let mut lowest = f32::MAX;
        for frame in 0..300 {
            world.players[0].velocity = if frame == 20 { kick } else { [0.0; 3] };
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world: Arc::new(world.clone()),
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            physics.apply(&out.physics);
            physics.advance(1.0 / 60.0, building, &[], &[]).unwrap();
            for body in physics.snapshot().values() {
                lowest = lowest.min(body.position[1]);
            }
        }
        lowest
    }

    #[test]
    fn a_ragdoll_lies_on_a_map_floor_whichever_way_it_faces() {
        // Max, v0.1.8: "my ragdoll sometimes fall through the bedroom
        // floor". A floor whose triangles face down dropped every contact
        // (lowest -11 standing, -25 blasted down) before map triangles were
        // made solid on both sides. The hard kicks now take the ragdoll
        // apart — a very hard hit gibbs it — and a freed limb can sink a
        // few centimetres into the floor for a moment at 40 u/s; what must
        // never happen is falling through.
        for up in [true, false] {
            let building = map_floor(up, 0.0);
            for kick in [[0.0; 3], [5.0, -40.0, 0.0], [8.0, 25.0, 15.0]] {
                let lowest = ragdoll_lowest(&building, [0.0; 3], kick);
                assert!(
                    lowest > -0.1,
                    "floor facing {}, thrown {kick:?}: fell to {lowest}",
                    if up { "up" } else { "down" }
                );
            }
        }
    }

    #[test]
    fn bodies_stand_on_the_map_they_are_in_now() {
        // The same body on a map with its floor at 0, then on another map
        // whose floor is 2 lower: the old floor goes.
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, 4.0, 0.0), 0),
        }]);
        run(&mut physics, &map_floor(true, 0.0), 2.0);
        let y = physics.snapshot()[&1].position[1];
        assert!((0.0..1.0).contains(&y), "rests on the first map: {y}");
        run(&mut physics, &map_floor(true, -2.0), 2.0);
        let y = physics.snapshot()[&1].position[1];
        assert!((-2.0..-1.0).contains(&y), "rests on the new map: {y}");
    }

    /// Flat terrain `height` up, over x and z -16..16.
    fn flat_terrain(height: f32) -> Arc<bri_content::terrain_field::TerrainField> {
        use bri_content::terrain_field::*;
        use bri_content::{Terrain, TerrainLayer};
        let side = 16u32;
        let count = (side * side) as usize;
        let terrain = Terrain {
            schema_version: 1,
            id: "flat".into(),
            side,
            elevations: vec![height; count],
            primary_layers: vec![0; count],
            layers: vec![TerrainLayer {
                slot: 0,
                material: "t".into(),
                weights: vec![u8::MAX; count],
            }],
        };
        let instance = TerrainInstance {
            schema_version: TERRAIN_INSTANCE_SCHEMA,
            node: 0,
            terrain: "flat".into(),
            square_size: 2.0,
            origin: [-16.0, 0.0, 16.0],
            repeat: false,
            repeat_source: RepeatSource::Authored,
            empty_runs: vec![],
            detail: None,
            bump: TerrainBump {
                texture: None,
                scale: 1.0,
                offset: 0.0,
                zero_scale: 8,
            },
            diagnostics: vec![],
        };
        Arc::new(TerrainField::new(terrain, &instance).unwrap())
    }

    #[test]
    fn after_a_map_change_bodies_feel_only_the_new_maps_bricks_and_terrain() {
        // A body resting on one map's terrain and brick, then on another map
        // with neither: it falls to the new map's floor, and nothing of the
        // old map stays solid.
        let (mut old, _) = crate::brick_debris::tests::building(&[(7, [4.0, 3.3, 0.0])]);
        let ground = 3.0;
        old.attach_terrain(vec![flat_terrain(ground)]);
        let mut physics = AddOnPhysics::default();
        physics.apply(&[PhysicsCommand::Create {
            body: 1,
            spec: spec(Vec3::new(0.0, ground + 2.0, 0.0), 0),
        }]);
        run(&mut physics, &old, 2.0);
        let y = physics.snapshot()[&1].position[1];
        assert!(
            (ground..ground + 1.0).contains(&y),
            "rests on the old map's terrain: {y}"
        );
        assert!(physics.surroundings.len() > 1, "its terrain and brick");
        let (new, _) = crate::brick_debris::tests::building(&[]);
        run(&mut physics, &new, 2.0);
        let y = physics.snapshot()[&1].position[1];
        assert!((0.0..1.0).contains(&y), "fell to the new map's floor: {y}");
        assert!(physics.surroundings.is_empty(), "nothing of the old map");
    }

    #[test]
    fn a_ragdoll_slides_down_a_ramp_and_stays_down() {
        // Max, v0.1.8: on some ramps the ragdoll "goes down and then
        // magically climbs back up": it was pulled back towards its corpse,
        // which stays where the player died.
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        // A 50 degree roof falling towards +x, through the feet: steeper
        // than the limbs' friction holds.
        let slope = 1.2;
        let points = vec![
            Vector::new(-20.0, 20.0 * slope, -20.0),
            Vector::new(20.0, -20.0 * slope, -20.0),
            Vector::new(20.0, -20.0 * slope, 20.0),
            Vector::new(-20.0, 20.0 * slope, 20.0),
        ];
        let ramp = ColliderBuilder::trimesh_with_flags(
            points,
            vec![[0, 3, 2], [0, 2, 1]],
            rapier3d::prelude::TriMeshFlags::FIX_INTERNAL_EDGES,
        )
        .unwrap();
        let definitions = bri_sim::definitions::Definitions {
            entries: Default::default(),
        };
        // Level ground where the roof ends.
        let ground = ColliderBuilder::cuboid(40.0, 1.0, 40.0).translation(Vector::new(
            0.0,
            -20.0 * slope - 1.0,
            0.0,
        ));
        let building = Building::new(definitions, vec![ramp, ground]).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let world = Arc::new(World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead(feet))].into(),
            ..Default::default()
        });
        let mut physics = AddOnPhysics::default();
        let (mut lowest, mut climbed) = (f32::MAX, 0.0f32);
        for _ in 0..300 {
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world: world.clone(),
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            physics.apply(&out.physics);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            // On the roof, before it tumbles onto the ground at its foot.
            if let Some(body) = physics.snapshot().values().next()
                && body.position[0] < 15.0
            {
                lowest = lowest.min(body.position[1]);
                climbed = climbed.max(body.position[1] - lowest);
            }
        }
        let body = *physics.snapshot().values().next().unwrap();
        assert!(body.position[0] > 15.0, "slid down the roof: {body:?}");
        assert!(climbed < 0.3, "climbed {climbed} back up the ramp");
    }

    #[test]
    fn jointed_bodies_keep_the_motion_they_were_made_with() {
        // A ragdoll keeps its corpse's motion and its pop once joined.
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let mut commands = Vec::new();
        for (n, x) in [0.0, 0.5, 1.0].into_iter().enumerate() {
            let mut body = spec(Vec3::new(x, 4.0, 0.0), 3);
            body.velocity = [4.0, 2.0, 0.0];
            commands.push(PhysicsCommand::Create {
                body: n as u32 + 1,
                spec: body,
            });
        }
        for (a, x) in [(1, 0.25), (2, 0.75)] {
            commands.push(PhysicsCommand::Joint {
                a,
                b: a + 1,
                spec: JointSpec {
                    anchor: [x, 4.0, 0.0],
                    axis: [1.0, 0.0, 0.0],
                    swing: 1.0,
                    twist: 1.0,
                    swing_second: 1.0,
                    hinge: false,
                    hinge_low: 0.0,
                    friction: 0.0,
                },
            });
        }
        physics.apply(&commands);
        physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
        for (id, body) in physics.snapshot().iter() {
            let v = Vec3::from(body.velocity);
            assert!(
                v.distance(Vec3::new(4.0, 2.0 - 20.0 / 60.0, 0.0)) < 0.05,
                "{id} kept its motion: {v}"
            );
        }
    }

    pub(crate) fn joint_stretch(
        joints: &[(u32, u32, Vec3)],
        made: &BTreeMap<u32, (Vec3, Quat)>,
        now: &BTreeMap<u32, BodyState>,
    ) -> f32 {
        let at = |body: u32, anchor: Vec3| {
            let (p0, r0) = made[&body];
            let local = r0.inverse() * (anchor - p0);
            let state = now[&body];
            Vec3::from(state.position) + Quat::from_array(state.rotation) * local
        };
        joints
            .iter()
            .filter(|(a, b, _)| now.contains_key(a) && now.contains_key(b))
            .map(|(a, b, anchor)| at(*a, *anchor).distance(at(*b, *anchor)))
            .fold(0.0, f32::max)
    }

    /// The Ragdoll's joints hold under a fall and a moderate blast: the
    /// limbs never come apart where they meet. A rocket-sized one is a
    /// different matter (`a_very_hard_blast_takes_the_ragdoll_apart`).
    #[test]
    fn the_ragdoll_stays_joined_through_a_moderate_blast() {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let mut world = World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead(feet))].into(),
            ..Default::default()
        };
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let (mut made, mut joints) = (BTreeMap::new(), Vec::new());
        let mut worst: f32 = 0.0;
        for frame in 0..240 {
            // A moderate throw once the corpse has settled: every limb
            // gets the shove, but gently enough that the joints hold it.
            world.players[0].velocity = if frame == 120 {
                [4.0, 12.0, 2.0]
            } else {
                [0.0; 3]
            };
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world: Arc::new(world.clone()),
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            for command in &out.physics {
                match command {
                    PhysicsCommand::Create { body, spec } => {
                        made.insert(
                            *body,
                            (Vec3::from(spec.position), Quat::from_array(spec.rotation)),
                        );
                    }
                    PhysicsCommand::Joint { a, b, spec } => {
                        joints.push((*a, *b, Vec3::from(spec.anchor)))
                    }
                    _ => {}
                }
            }
            physics.apply(&out.physics);
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            if frame == 121 {
                // Thrown: every limb flies up.
                let slowest = physics
                    .snapshot()
                    .values()
                    .map(|b| b.velocity[1])
                    .fold(f32::INFINITY, f32::min);
                assert!(slowest > 10.0, "the blast threw every limb: {slowest}");
            }
            let stretch = joint_stretch(&joints, &made, &physics.snapshot());
            if stretch > worst {
                println!("frame {frame}: joints {stretch:.3} apart");
            }
            worst = worst.max(stretch);
        }
        assert_eq!(joints.len(), 8);
        assert!(worst < 0.05, "joints came {worst} apart");
        // Landed from the throw on the floor, not through it.
        for (id, body) in physics.snapshot().iter() {
            assert!(body.position[1] > -0.1, "{id} fell through: {body:?}");
        }
    }

    /// A rocket-sized blast takes the ragdoll apart: every limb is shoved
    /// hard enough that its joints give way and what they held flies free
    /// — while every bone remains (gibbing never breaks the model into
    /// smaller pieces).
    #[test]
    fn a_very_hard_blast_takes_the_ragdoll_apart() {
        use bri_client_sandbox::{AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/showcase/ragdoll/content");
        let code = AddOnCode::load(&dir).unwrap().unwrap();
        let mut addon = Sandbox::new()
            .unwrap()
            .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 0)
            .unwrap();
        let feet = [0.0, 0.0, 0.0];
        let mut world = World {
            local: 1,
            players: vec![bri_client_sandbox::world::Player {
                id: 7,
                alive: false,
                feet,
                ..Default::default()
            }],
            skeletons: [(7, blockhead::blockhead(feet))].into(),
            ..Default::default()
        };
        let building = floor();
        let mut physics = AddOnPhysics::default();
        let mut bones = 0;
        for frame in 0..240 {
            // A rocket throws the corpse a little after it fell.
            world.players[0].velocity = if frame == 40 {
                [8.0, 25.0, 15.0]
            } else {
                [0.0; 3]
            };
            let out = addon
                .frame(FrameInput {
                    dt: 1.0 / 60.0,
                    world: Arc::new(world.clone()),
                    bodies: physics.snapshot(),
                    ..Default::default()
                })
                .unwrap();
            physics.apply(&out.physics);
            if frame == 40 {
                // The push is rocket-hard: every joint on every limb has
                // given way already, and every bone remains.
                assert_eq!(
                    physics.world.impulse_joints.len(),
                    0,
                    "the blast's push left joints holding"
                );
                bones = physics.snapshot().len();
                assert!(bones > 1, "the ragdoll has bodies: {bones}");
            }
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            if frame == 41 {
                // Thrown: every limb flies up.
                let slowest = physics
                    .snapshot()
                    .values()
                    .map(|b| b.velocity[1])
                    .fold(f32::INFINITY, f32::min);
                assert!(slowest > 10.0, "the blast threw every limb: {slowest}");
            }
        }
        assert_eq!(physics.snapshot().len(), bones, "gibbing kept every bone");
        // Landed from the throw on the floor, not through it.
        for (id, body) in physics.snapshot().iter() {
            assert!(body.position[1] > -0.1, "{id} fell through: {body:?}");
        }
    }

    /// The pack's brick-destruction audio policy, as the client's foley
    /// speaks with.
    fn ragdoll_test_policy() -> bri_weapons::brick_audio::Policy {
        bri_weapons::Pack::from_json(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packages/brick-destruction-audio/assets/weapons.json"
        )))
        .unwrap()
        .effects
        .brick_debris_audio
        .unwrap()
    }

    #[test]
    fn a_gentle_fall_leaves_a_ragdoll_joined_and_heard() {
        // Ragdoll foley: a fall from a couple of units is heard (the
        // pack's clicks, as debris speaks with) and never comes apart.
        let policy = ragdoll_test_policy();
        let impact_profile = policy.impact.clone().unwrap().profile;
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.set_audio_policy(Some(&policy));
        physics.set_audio_listener(Vec3::ZERO);
        physics.apply(&chain(1, 2.0, 1));
        let mut profiles = Vec::new();
        for _ in 0..180 {
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            for sound in physics.take_audio() {
                profiles.push(sound.profile);
            }
        }
        assert_eq!(
            physics.world.impulse_joints.len(),
            2,
            "a gentle fall stays joined"
        );
        assert!(!profiles.is_empty(), "the landing was not heard at all");
        assert!(
            profiles.iter().all(|p| *p == impact_profile),
            "a gentle fall only clicks: {profiles:?}"
        );
    }

    #[test]
    fn a_fall_from_a_roof_stays_joined_and_is_heard() {
        // Five stories, a twenty-four-unit-per-second landing: hard, but
        // an ordinary fall. The joints hold, and the landing is heard as
        // the pack's clicks — nothing snaps. (This is the fall the first
        // tuning gibbed: the threshold now waits for a far harder slam.)
        let policy = ragdoll_test_policy();
        let snap_profile = policy.snap.clone().unwrap().profile;
        let impact_profile = policy.impact.clone().unwrap().profile;
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.set_audio_policy(Some(&policy));
        physics.set_audio_listener(Vec3::ZERO);
        physics.apply(&chain(3, 15.0, 3));
        let mut snaps = 0;
        let mut clicks = 0;
        for _ in 0..240 {
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            for sound in physics.take_audio() {
                if sound.profile == snap_profile {
                    snaps += 1;
                } else if sound.profile == impact_profile {
                    clicks += 1;
                }
            }
        }
        assert_eq!(
            physics.world.impulse_joints.len(),
            2,
            "a five-story fall stays joined"
        );
        assert_eq!(snaps, 0, "an ordinary fall snapped: {snaps}");
        assert!(clicks > 0, "the landing was not heard at all");
    }

    #[test]
    fn a_very_hard_landing_comes_apart_and_is_heard() {
        // A slam from very high (a fall of better than ten stories, into
        // the ground at forty units a second) breaks the joints where the
        // limbs meet: the snap is heard, every bone remains, and what
        // came free lands on the floor.
        let policy = ragdoll_test_policy();
        let snap_profile = policy.snap.clone().unwrap().profile;
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.set_audio_policy(Some(&policy));
        physics.set_audio_listener(Vec3::ZERO);
        physics.apply(&chain(2, 40.0, 2));
        let mut snaps = 0;
        for _ in 0..300 {
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            for sound in physics.take_audio() {
                if sound.profile == snap_profile {
                    snaps += 1;
                }
            }
        }
        assert!(
            physics.world.impulse_joints.len() < 2,
            "the slam left the ragdoll joined"
        );
        assert!(snaps > 0, "the slam was not heard coming apart");
        assert_eq!(physics.snapshot().len(), 3, "gibbing kept every bone");
        for (id, body) in physics.snapshot().iter() {
            assert!(body.position[1] > -0.1, "{id} fell through: {body:?}");
        }
    }

    #[test]
    fn gibbing_off_a_very_hard_landing_stays_joined_but_is_still_heard() {
        // The host's gibbing toggle off: the same forty-unit slam the
        // joints would not survive holds — every joint stays, and no
        // snap is heard — while the landing itself is still clicked.
        let policy = ragdoll_test_policy();
        let snap_profile = policy.snap.clone().unwrap().profile;
        let impact_profile = policy.impact.clone().unwrap().profile;
        let building = floor();
        let mut physics = AddOnPhysics::default();
        physics.set_audio_policy(Some(&policy));
        physics.set_audio_listener(Vec3::ZERO);
        physics.set_gibbing(false);
        physics.apply(&chain(2, 40.0, 2));
        let mut snaps = 0;
        let mut clicks = 0;
        for _ in 0..300 {
            physics.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            for sound in physics.take_audio() {
                if sound.profile == snap_profile {
                    snaps += 1;
                } else if sound.profile == impact_profile {
                    clicks += 1;
                }
            }
        }
        assert_eq!(
            physics.world.impulse_joints.len(),
            2,
            "the toggle held every joint through the slam"
        );
        assert_eq!(snaps, 0, "the toggle-off slam snapped: {snaps}");
        assert!(clicks > 0, "the landing was not heard at all");
        assert_eq!(physics.snapshot().len(), 3, "gibbing kept every bone");
    }

    #[test]
    fn a_body_spinning_fast_enough_is_heard_as_a_woosh() {
        // The woosh foley: a jointed body turning fast enough to cut the
        // air is heard while it turns, at the policy's cooldown; the same
        // gentle fall without the spin is only clicked.
        let mut policy = ragdoll_test_policy();
        policy.woosh = Some(bri_weapons::brick_audio::Response {
            profile: "test:woosh".into(),
            radius: 15.,
        });
        let building = floor();
        let mut spun = AddOnPhysics::default();
        spun.set_audio_policy(Some(&policy));
        spun.set_audio_listener(Vec3::ZERO);
        spun.apply(&chain(1, 2.0, 1));
        let mut wooshes = 0;
        for _ in 0..30 {
            // Turn the whole chain together, so the joints feel no
            // relative twist and the spin only meets the air.
            for body in 1..=3 {
                let handle = spun.bodies[&body].handle;
                spun.world.bodies[handle].set_angvel(vector(Vec3::new(0.0, 12.0, 0.0)), false);
            }
            spun.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            wooshes += spun
                .take_audio()
                .iter()
                .filter(|sound| sound.profile == "test:woosh")
                .count();
        }
        assert!(wooshes >= 2, "the fast spin was not heard: {wooshes}");
        let mut quiet = AddOnPhysics::default();
        quiet.set_audio_policy(Some(&policy));
        quiet.set_audio_listener(Vec3::ZERO);
        quiet.apply(&chain(1, 2.0, 1));
        let mut wooshes = 0;
        for _ in 0..30 {
            quiet.advance(1.0 / 60.0, &building, &[], &[]).unwrap();
            wooshes += quiet
                .take_audio()
                .iter()
                .filter(|sound| sound.profile == "test:woosh")
                .count();
        }
        assert_eq!(wooshes, 0, "a gentle fall wooshed: {wooshes}");
    }
}
