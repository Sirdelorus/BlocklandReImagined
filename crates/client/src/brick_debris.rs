//! Brick debris: how v20's client draws a dying brick.
//!
//! A blasted brick (`fakeKillBrick`, weapon blasts: v20's "brick
//! explosion") becomes a short-lived Rapier rigid body. It is thrown away
//! from the blast origin, tumbles against the map, terrain, nearby bricks
//! and other debris, then fades out like a ghost. A killed brick (hammer,
//! wands, undo, chain kills: `killBrick`) never collides: it hops up, spins
//! and falls straight through the world, fading after half a second, as
//! `blocklandv20.exe` draws it. Debris is purely cosmetic, like particles:
//! the server already hid or removed the brick, nothing about it is sent
//! over the network, and nothing in gameplay can see it. Each throw is
//! seeded from its cue id, so every client sees the same throw.
//!
//! Players and vehicles as this client draws them (see [`Pusher`]),
//! projectiles and later blasts push the bodies, one way only: pushers are
//! kinematic, so debris can never slow, block or move them.
//!
//! Like v20's `$pref::Physics::MaxBricks`, only a bounded number of bodies
//! are alive at once; the oldest make way for new ones. The player picks the
//! bound with Options' Physics Quality; nothing else thins the debris (Max,
//! 2026-10-04: a little lag over less destruction).
//!
//! Bricks behave as plastic ([`PLASTIC_BOUNCE`], [`PLASTIC_FRICTION`]), with
//! v20's throws. Where this departs from real plastic, it is on purpose:
//! outcomes real plastic rarely shows come up often enough to be seen,
//! never bigger than real (Max, 2026-10-27). The departures, all here:
//! - A quarter of eligible direct hits crack into shards
//!   ([`crate::brick_shards`]); real plastic usually survives a blow. The
//!   bricks around it, the common case, pop off whole as plastic does.
use crate::brick_shards::{Crack, Shard, cracks, shard_scene, shards};
use crate::building::Building;
pub(crate) use crate::foley;
use crate::local_physics::{MAX_STEPS, PUSHER_REACH, Pushers, STEP, Shots, Surroundings};
pub use crate::local_physics::{Pusher, Shot};
use crate::world_chunks::BrickPalette;
use anyhow::{Context, Result, ensure};
use bri_console::Clamp;
use bri_net::protocol::PublicWorld;
use bri_render::scene::{GpuInstances, GpuScene, SceneData, SceneRenderer, SceneTransform};
use bri_sim::presentation::{BrickDeath, Cue, CueKind};
use bri_world::{BrickId, ContentRef};
use glam::{Mat4, Quat, Vec3};
use rapier3d::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f32::consts::FRAC_PI_2;
mod sections;
pub use sections::{ChunkSnapshot, SectionSnapshot};
use sections::{Section, SectionPiece};

/// The limit a player who never chose gets: v20's default Physics Quality,
/// High (see [`bri_ui::screens::options::debris_limit`]).
pub const DEFAULT_LIMIT: usize = bri_ui::screens::options::PHYSICS_LIMITS[1] as usize;
/// The highest limit `$pref::Physics::MaxBricks` may ask for.
pub const MAX_LIMIT: usize = bri_ui::screens::options::MAX_BRICKS_RANGE.1 as usize;
/// Seconds a body removed early (over the limit) takes to
/// fade out. It stops colliding and drifts on, so it costs nothing and
/// never pops out of sight.
const GHOST_SECONDS: f32 = 0.35;
/// Seconds a body stays solid before it starts to fade: long enough to
/// kick it around.
const SOLID_SECONDS: f32 = 10.0;
/// Seconds of fading to fully transparent, after which the body is removed.
const FADE_SECONDS: f32 = 3.0;
/// Converts v20 blast force into launch speed (units/s).
const FORCE_TO_SPEED: f32 = 0.5;
const MAX_SPEED: f32 = 40.0;
/// Cosmetic explosion cues waiting for the next debris frame.
const MAX_BLASTS: usize = 64;
/// Uncommon cracks change variety, never the weapon's radius or force.
const SHARD_CHANCE: f32 = 0.25;
fn cracks_on_hit(cue: u64) -> bool {
    Seeded::new(!cue).unit() < SHARD_CHANCE
}
/// Bodies are a hair smaller than the brick so neighbours killed together
/// don't start out interpenetrating.
const BODY_SHRINK: f32 = 0.96;
/// Momentum a projectile gives each body it passes, per unit of speed.
const PROJECTILE_MASS: f32 = 0.2;
/// How much of its speed a plastic brick keeps bouncing off something
/// hard: plastic on steel keeps 0.45 to 0.55
/// (<https://www.samaterials.com/content/coefficient-of-restitution.html>).
/// The map, bricks and terrain carry no bounce of their own, so the
/// debris' own is the one that counts (`CoefficientCombineRule::Max`).
const PLASTIC_BOUNCE: f32 = 0.5;
/// Plastic sliding on plastic: polystyrene on polystyrene grips at 0.5
/// (<https://blog.misumiusa.com/coefficient-of-friction/>); LEGO's ABS is a
/// styrene plastic.
const PLASTIC_FRICTION: f32 = 0.5;
/// Mass per cubic unit of debris: a 2x4 brick weighs 6.
const DENSITY: f32 = 5.0;
/// Debris is a visual response, not a gameplay stack or joint mechanism.
/// Two constraint iterations retain contact/CCD at 120 Hz while reducing the
/// cost of dense piles and four-step catch-up frames. Server physics keeps its
/// own defaults; Physics Quality still controls body count, not visibility.
const COSMETIC_SOLVER_ITERATIONS: usize = 2;
/// Distinct brick looks kept on the GPU.
const MAX_LOOKS: usize = 64;
/// Most instances one look draws: bodies and ghosts within the limit, plus
/// falling bricks.
const MAX_INSTANCES: usize = sections::MAX_VISIBLE + 3 * MAX_LIMIT;

// A killed brick, from `blocklandv20.exe`: the fxDTSBrick death update
// (0x5399a8-0x539c0a) throws it; its advance (0x53cfa9-0x53d11c) moves it
// with no collision; the colour update (0x53d29d-0x53d2ca, 0x53d553) fades
// it toward alpha 0 (set at 0x539965).
/// Launch speed: a random direction, mostly up, times 8.
const KILL_SPEED: f32 = 8.0;
/// Falls 16 t^2: gravity 32 units/s^2.
const KILL_GRAVITY: f32 = 32.0;
/// Opaque this long after it dies...
const KILL_SOLID_SECONDS: f32 = 0.5;
/// ...then its alpha closes on 0 at this rate per second.
const KILL_FADE_RATE: f32 = 3.0;
/// Fainter than this, a falling brick is gone.
const KILL_GONE: f32 = 1.0 / 255.0;
/// Most killed bricks falling at once (a huge chain kill). They cost no
/// physics, only drawing.
const MAX_FALLING: usize = MAX_LIMIT;

/// What a dead brick looks like; bodies with the same look share one model.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub definition: String,
    pub color: u8,
    pub color_effect: u8,
    pub shape_effect: u8,
    pub print: Option<ContentRef>,
    /// One shard of a cracked brick: its own model, worn by one body.
    pub shard: Option<ShardLook>,
}
/// Which shard of which cracked brick a look draws.
#[derive(Clone, Debug, PartialEq)]
pub struct ShardLook {
    /// The cue that cracked it: no other brick shares its cracks.
    pub cue: u64,
    pub index: u8,
    pub cracks: Vec<Crack>,
}
type LookKey<'a> = (&'a str, u8, u8, u8, Option<String>, Option<(u64, u8)>);
impl Look {
    fn key(&self) -> LookKey<'_> {
        (
            &self.definition,
            self.color,
            self.color_effect,
            self.shape_effect,
            self.print.as_ref().map(|p| format!("{p:?}")),
            self.shard.as_ref().map(|s| (s.cue, s.index)),
        )
    }
}
impl Eq for Look {}
impl PartialOrd for Look {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Look {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

struct Body {
    handle: RigidBodyHandle,
    brick: BrickId,
    /// One shard carries the original brick's attachments. Its inverse birth
    /// pose preserves authored offsets instead of snapping to the shard centre.
    attachment: Option<Mat4>,
    look: Look,
    age: f32,
    collision: crate::local_physics::CollisionWindow,
}
impl Body {
    /// How opaque the body is at its age.
    fn fade(&self) -> f32 {
        1.0 - ((self.age - SOLID_SECONDS) / FADE_SECONDS).clamped(0.0, 1.0)
    }
}

/// A killed brick as v20 draws it: no physics, just a hop, a spin and a
/// fall straight through everything while it fades. It moves in closed
/// form, so every frame rate draws the same path.
struct Falling {
    brick: BrickId,
    cue: u64,
    look: Look,
    start: Vec3,
    rotation: Quat,
    velocity: Vec3,
    axis: Vec3,
    /// Radians per second about `axis`.
    spin: f32,
    age: f32,
}

/// A visual parent's delta from its birth pose, stamped with the death cue.
/// Used only for cosmetic sources; never moves replicated gameplay objects.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AttachmentFrame {
    pub cue: u64,
    pub delta: Mat4,
}
/// Resolve one authored cosmetic source through the same restoration/carrier
/// rules for visual effects and audio. Missing historical debris stays silent.
pub(crate) fn attachment_delta(
    source: BrickId,
    parent: BrickId,
    bricks: &bri_world::Bricks,
    frames: &BTreeMap<BrickId, AttachmentFrame>,
    original_cue: Option<u64>,
    dead: impl Fn(BrickId) -> bool,
) -> Option<Mat4> {
    let brick = bricks.get(&source);
    if brick.is_some_and(|b| !b.damage_hidden && !dead(source)) {
        return Some(Mat4::IDENTITY);
    }
    if let Some(frame) = frames.get(&source).filter(|f| Some(f.cue) == original_cue) {
        return Some(frame.delta);
    }
    brick?;
    if parent != source
        && bricks
            .get(&parent)
            .is_some_and(|p| !p.damage_hidden && !dead(parent))
    {
        return Some(Mat4::IDENTITY);
    }
    frames.get(&parent).map(|f| f.delta)
}
impl Falling {
    fn position(&self) -> Vec3 {
        self.start + self.velocity * self.age - Vec3::Y * (0.5 * KILL_GRAVITY * self.age * self.age)
    }
    fn rotation(&self) -> Quat {
        Quat::from_axis_angle(self.axis, self.spin * self.age) * self.rotation
    }
    fn fade(&self) -> f32 {
        (-KILL_FADE_RATE * (self.age - KILL_SOLID_SECONDS).max(0.0)).exp()
    }
}

/// A body removed early, fading out where it was heading.
struct Ghost {
    look: Look,
    position: Vec3,
    rotation: Quat,
    velocity: Vec3,
    spin: Vec3,
    /// Opacity when it was removed.
    fade: f32,
    left: f32,
}

#[derive(Clone, Copy)]
struct CosmeticBlast {
    tick: u64,
    origin: Vec3,
    normal: Option<Vec3>,
    force: f32,
    radius: f32,
}

#[derive(Clone, Debug, Default)]
pub struct BrickDebrisDiagnostics {
    pub section_preparation_work: u64,
    pub section_motion_work: u64,
    pub section_fallback_steps: u64,
    pub accepted: u64,
    pub duplicates: u64,
    /// Cues for bricks this client has no definition for.
    pub unknown: u64,
    /// Oldest bodies removed early to stay within the limit.
    pub evicted: u64,
    /// Blasts that left no debris (Physics Quality Off), and kills beyond
    /// the falling bricks drawn at once.
    pub skipped: u64,
    pub dropped_steps: u64,
    pub projectile_hits: u64,
}

/// Debris physics work at one moment (see [`BrickDebris::work`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebrisWork {
    pub bodies: usize,
    /// Bodies still moving; sleeping ones cost almost nothing.
    pub awake: usize,
    /// Map bricks and terrain patches made solid around moving bodies.
    pub statics: usize,
    /// Collider pairs in contact, which the solver works through each step.
    pub touching: usize,
}

pub struct BrickDebris {
    world: PhysicsWorld,
    /// Keyed by cue id and piece (a cracked brick's shards), so iteration
    /// runs oldest first.
    bodies: BTreeMap<(u64, u8), Body>,
    sections: BTreeMap<(u64, u64), Section>,
    section_barriers: BTreeMap<(u64, u64), (usize, u64)>,
    retired_sections: BTreeSet<(u64, u64)>,
    section_shots: sections::shots::Queries,
    section_turn: usize,
    section_collision_turn: usize,
    body_turn: usize,
    surroundings: Surroundings,
    collision_query_revision: u64,
    foley: foley::Foley,
    /// Bricks this client saw die that have not come back yet.
    dead: BTreeSet<BrickId>,
    cursor: u64,
    explosion_cursor: u64,
    pending_blasts: Vec<CosmeticBlast>,
    recent_blasts: std::collections::VecDeque<CosmeticBlast>,
    accumulator: f32,
    pushers: Pushers,
    section_pushers: Vec<(Pusher, Vec3)>,
    shots: Shots,
    /// The player's limit (Physics Quality or `$pref::Physics::MaxBricks`).
    limit: usize,
    ghosts: Vec<Ghost>,
    falling: Vec<Falling>,
    /// The openings of linked bricks (portals) bodies fly through.
    passages: bri_content::passage::Passages,
    pub diagnostics: BrickDebrisDiagnostics,
}

impl Default for BrickDebris {
    fn default() -> Self {
        Self::new()
    }
}

impl BrickDebris {
    pub fn new() -> Self {
        let mut world = crate::local_physics::new_world();
        world.integration_parameters.num_solver_iterations = COSMETIC_SOLVER_ITERATIONS;
        Self {
            world,
            bodies: BTreeMap::new(),
            sections: BTreeMap::new(),
            section_barriers: BTreeMap::new(),
            retired_sections: BTreeSet::new(),
            section_shots: Default::default(),
            section_turn: 0,
            section_collision_turn: 0,
            body_turn: 0,
            surroundings: Surroundings::default(),
            collision_query_revision: 0,
            foley: Default::default(),
            dead: BTreeSet::new(),
            cursor: 0,
            explosion_cursor: 0,
            pending_blasts: Vec::new(),
            recent_blasts: std::collections::VecDeque::new(),
            accumulator: 0.0,
            pushers: Pushers::default(),
            section_pushers: Vec::new(),
            shots: Shots::default(),
            limit: DEFAULT_LIMIT,
            ghosts: Vec::new(),
            falling: Vec::new(),
            passages: Default::default(),
            diagnostics: Default::default(),
        }
    }
    /// The openings of linked bricks: a body knocked into one flies on out
    /// of its partner, as everything else that moves does.
    pub fn set_passages(&mut self, passages: &bri_content::passage::Passages) {
        if self.passages.list != passages.list {
            self.passages = passages.clone();
        }
    }
    /// Forget everything (disconnect, new server). The limit stays.
    pub fn clear(&mut self) {
        let limit = self.limit;
        let policy = self.foley.policy.clone();
        *self = Self::new();
        self.set_limit(limit);
        self.set_audio_policy(policy.as_deref());
    }
    pub fn set_audio_policy(&mut self, policy: Option<&bri_weapons::brick_audio::Policy>) {
        self.foley.set_policy(policy);
        let handles: Vec<_> = self
            .bodies
            .values()
            .map(|b| b.handle)
            .chain(self.chunk_handles())
            .collect();
        for h in handles {
            foley::configure(&mut self.world, h, policy);
            self.foley.born(h, 0.12);
        }
    }
    pub fn set_audio_listener(&mut self, position: Vec3) {
        self.foley.ear = position;
    }
    pub fn take_audio(&mut self) -> Vec<foley::Playback> {
        self.foley.take()
    }
    /// Keep at most `limit` bodies (clamped to [`MAX_LIMIT`]); extra bodies
    /// go now, oldest first.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.min(MAX_LIMIT);
        self.diagnostics.evicted += self.freeze_chunks(self.limit);
        let available = self.limit.saturating_sub(self.chunk_handles().count());
        self.diagnostics.evicted += self.evict_loose_to(available);
    }
    pub fn limit(&self) -> usize {
        self.limit
    }
    /// CPU-only tests have no renderer. The live adapter gates a newly sealed
    /// section until its bounded render uploads have caught up.
    pub fn prepare_models(&mut self, models: &DebrisModels) {
        for section in self.sections.values_mut() {
            if section.age > 0. {
                continue;
            }
            // Recovery can still add missing looks until the section seals.
            // Retired material never reaches the renderer's upload queue.
            section.gpu_ready = section.sealed
                && section
                    .pieces
                    .iter()
                    .filter(|p| p.active)
                    .all(|p| models.models.contains_key(&p.look));
        }
    }
    /// Remove the oldest bodies until at most `keep` remain; returns how
    /// many went. Bodies already seen fade out as ghosts; ones killed and
    /// removed before a frame drew them just go.
    fn evict_loose_to(&mut self, keep: usize) -> u64 {
        let mut gone = 0;
        while self.bodies.len() > keep {
            let (_, oldest) = self.bodies.pop_first().expect("bodies over the limit");
            let rb = &self.world.bodies[oldest.handle];
            if oldest.age > 0.0 && self.ghosts.len() < self.limit {
                self.ghosts.push(Ghost {
                    position: Vec3::from_array(rb.translation().to_array()),
                    rotation: Quat::from_array(rb.rotation().to_array()),
                    velocity: Vec3::from_array(rb.linvel().to_array()),
                    spin: Vec3::from_array(rb.angvel().to_array()),
                    fade: oldest.fade(),
                    left: GHOST_SECONDS,
                    look: oldest.look,
                });
            }
            self.world.remove_body_with_colliders(oldest.handle, true);
            gone += 1;
        }
        gone
    }
    /// Bodies fading out after being removed early.
    pub fn ghosts(&self) -> usize {
        self.ghosts.len()
    }
    /// Killed bricks falling through the world. They are not bodies.
    pub fn falling(&self) -> usize {
        self.falling.len()
    }
    pub fn len(&self) -> usize {
        self.bodies.len() + self.chunk_handles().count()
    }
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty() && self.section_piece_count() == 0
    }
    /// Whether `brick` died (or was fake-killed) and hasn't come back. Such
    /// bricks are not "hidden" bricks the building tools reveal.
    pub fn is_dead(&self, brick: BrickId) -> bool {
        self.dead.contains(&brick)
    }
    /// A real explosion can move existing debris even when no new brick dies.
    /// The native projectile's brick force supplies cosmetic launch strength;
    /// its impulse radius supplies reach. Unrecognized effects supply neither.
    pub fn explosion_cue(&mut self, cue: &Cue, pack: &bri_weapons::Pack) {
        if cue.id <= self.explosion_cursor {
            return;
        }
        self.explosion_cursor = cue.id;
        let CueKind::WeaponEffect {
            definition,
            direction,
            scale,
            node,
            image: None,
            ..
        } = &cue.kind
        else {
            return;
        };
        if !node.is_empty() || cue.validate().is_err() || self.pending_blasts.len() >= MAX_BLASTS {
            return;
        }
        let (force, radius) = pack
            .projectiles
            .values()
            .filter(|p| p.explosion.effect.eq_ignore_ascii_case(definition))
            .fold((0.0_f32, 0.0_f32), |(force, radius), p| {
                (
                    force.max(p.brick.force),
                    radius.max(p.brick.radius.max(p.explosion.impulse_radius)),
                )
            });
        if force <= 0.0 || radius <= 0.0 {
            return;
        }
        self.pending_blasts.push(CosmeticBlast {
            tick: cue.tick,
            origin: Vec3::from(cue.position),
            normal: direction
                .map(Vec3::from)
                .filter(|n| n.length_squared() > 1e-6)
                .map(Vec3::normalize),
            force: (force * scale).min(bri_sim::presentation::MAX_BRICK_FORCE),
            radius: (radius * scale).min(bri_sim::presentation::MAX_BRICK_FORCE),
        });
    }
    /// Turn new `BrickKill` cues into debris and return how many there were:
    /// falling bricks for kills, bodies for blasts. Other cues are ignored.
    pub fn cues<'a>(
        &mut self,
        cues: impl IntoIterator<Item = &'a Cue>,
        building: &Building,
    ) -> Result<usize> {
        let mut spawned = 0;
        let mut sections: BTreeMap<(u64, u64), Vec<SectionPiece>> = BTreeMap::new();
        let explosions = std::mem::take(&mut self.pending_blasts);
        for blast in &explosions {
            self.blast(blast.origin, blast.force, blast.radius, blast.normal);
        }
        // Removal work can complete in a later packet/tick than its explosion.
        // Keep that bounded presentation context without replaying its impulse.
        self.recent_blasts.extend(explosions.iter().copied());
        while self.recent_blasts.len() > MAX_BLASTS {
            self.recent_blasts.pop_front();
        }
        // One blast kills many bricks, one cue each: it shoves the debris
        // already flying once, not once per brick it killed.
        let mut last_blast = None;
        // Only retirement can change the resident section count during
        // admission. New groups get bodies in the next simulation step.
        let mut loose_capacity = None;
        for cue in cues {
            if let CueKind::BrickSectionRetired { started, group } = cue.kind {
                cue.validate()?;
                let key = (started, group);
                self.retired_sections.insert(key);
                while self.retired_sections.len() > 1024 {
                    self.retired_sections.pop_first();
                }
                self.retire_section(key);
                loose_capacity = None;
                self.section_barriers.remove(&key);
                continue;
            }
            if let CueKind::BrickSectionReady {
                started,
                group,
                members,
            } = cue.kind
            {
                cue.validate()?;
                let key = (started, group);
                if self.retired_sections.contains(&key) {
                    continue;
                }
                self.section_barriers
                    .insert(key, (members as usize, cue.tick));
                if let Some(section) = self.sections.get_mut(&key) {
                    section.ready(members as usize, cue.tick);
                }
                continue;
            }
            let CueKind::BrickKill {
                brick,
                death,
                definition,
                quarter_turns,
                color,
                color_effect,
                shape_effect,
                print,
                origin,
                force,
                radius,
            } = &cue.kind
            else {
                continue;
            };
            if cue.id <= self.cursor {
                self.diagnostics.duplicates += 1;
                continue;
            }
            cue.validate()?;
            self.cursor = cue.id;
            let ContentRef::Resolved(definition) = definition else {
                unreachable!("validated brick kill definition");
            };
            let Some(half) = building.definition_half_extents(definition) else {
                self.diagnostics.unknown += 1;
                continue;
            };
            if !building.restored_after(*brick, cue.tick) {
                self.dead.insert(*brick);
            }
            if *death == BrickDeath::Partition {
                self.surroundings.forget_brick(&mut self.world, *brick);
                spawned += 1;
                continue;
            }
            let look = Look {
                definition: definition.clone(),
                color: *color,
                color_effect: *color_effect,
                shape_effect: *shape_effect,
                print: print.clone(),
                shard: None,
            };
            if let BrickDeath::Section {
                group,
                started,
                members,
                half: section_half,
                pivot,
                impulse,
            } = death
            {
                self.surroundings.forget_brick(&mut self.world, *brick);
                sections
                    .entry((*started, *group))
                    .or_default()
                    .push(SectionPiece {
                        impulse: *impulse,
                        brick: *brick,
                        cue: cue.id,
                        look,
                        offset: Vec3::from(cue.position),
                        turn: Quat::from_rotation_y(-f32::from(*quarter_turns) * FRAC_PI_2),
                        half,
                        origin: Vec3::from(*origin),
                        tick: cue.tick,
                        active: !building.section_source_retired_after(
                            *brick,
                            cue.tick,
                            [*started, *group],
                        ),
                        members: *members as usize,
                        section_half: Vec3::from(*section_half),
                        pivot: Vec3::from(*pivot),
                    });
                spawned += 1;
                continue;
            }
            if *death == BrickDeath::Kill {
                if self.falling.len() >= MAX_FALLING {
                    self.diagnostics.skipped += 1;
                    continue;
                }
                self.fall(
                    cue.id,
                    *brick,
                    look,
                    Vec3::from(cue.position),
                    *quarter_turns,
                    half,
                );
                self.diagnostics.accepted += 1;
                spawned += 1;
                continue;
            }
            // A big blast also shoves the debris already flying around it.
            let blast = (*origin, *force, *radius);
            let explosion = self
                .recent_blasts
                .iter()
                .rev()
                .find(|b| {
                    b.tick <= cue.tick
                        && cue.tick - b.tick
                            <= (SOLID_SECONDS * bri_world::TICKS_PER_SECOND as f32) as u64
                        && b.origin == Vec3::from(*origin)
                })
                .copied();
            if *radius > 0.5 && last_blast != Some(blast) && explosion.is_none() {
                self.blast(Vec3::from(*origin), *force, *radius, None);
            }
            last_blast = Some(blast);
            // The dead brick must never hold up its own debris.
            self.surroundings.forget_brick(&mut self.world, *brick);
            if self.limit == 0 {
                self.diagnostics.skipped += 1;
                continue;
            }
            // A plain brick struck directly cracks, when the limit has
            // room for its shards.
            let center = Vec3::from(cue.position);
            let turn = Quat::from_rotation_y(-f32::from(*quarter_turns) * FRAC_PI_2);
            let available = *loose_capacity
                .get_or_insert_with(|| self.limit.saturating_sub(self.chunk_handles().count()));
            if available == 0 {
                self.diagnostics.skipped += 1;
                continue;
            }
            let cracked = match building.definition(definition) {
                Some(d)
                    if *death == BrickDeath::Hit && cracks_on_hit(cue.id) && d.is_plain_box() =>
                {
                    let mut rng = Seeded::new(!cue.id);
                    rng.next(); // The selection draw must not bias crack geometry.
                    let impact = turn.inverse() * (Vec3::from(*origin) - center);
                    let cracks = cracks(&d.mesh, impact, || rng.signed());
                    let pieces = shards(half, &cracks);
                    if pieces.len() > 1 && pieces.len() <= available {
                        Some((cracks, pieces))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let pieces: Vec<(Look, Option<Shard>)> = match cracked {
                None => vec![(look, None)],
                Some((cracks, pieces)) => pieces
                    .into_iter()
                    .map(|shard| {
                        let look = Look {
                            shard: Some(ShardLook {
                                cue: cue.id,
                                index: shard.index,
                                cracks: cracks.clone(),
                            }),
                            ..look.clone()
                        };
                        (look, Some(shard))
                    })
                    .collect(),
            };
            self.diagnostics.evicted += self.evict_loose_to(available - pieces.len());
            // The authored source is at the original brick centre. Select the
            // shard containing that point from the actual crack half-spaces,
            // not the nearest centroid (which can be a different fragment).
            // On a cut plane choose its positive side deterministically.
            let parent = pieces.iter().position(|(look, _)| {
                look.shard.as_ref().is_none_or(|s| {
                    let at_origin = s
                        .cracks
                        .iter()
                        .enumerate()
                        .fold(0u8, |bits, (i, c)| bits | (u8::from(c.offset > 0.0) << i));
                    s.index == at_origin
                })
            });
            for (piece, (look, shard)) in pieces.into_iter().enumerate() {
                self.spawn(
                    (cue.id, piece as u8),
                    *brick,
                    look,
                    center,
                    turn,
                    half,
                    shard,
                    parent == Some(piece),
                    Vec3::from(*origin),
                    *force,
                    *radius,
                    explosion.filter(|_| *radius > 1.0).and_then(|b| b.normal),
                );
            }
            self.diagnostics.accepted += 1;
            spawned += 1;
        }
        for (key, pieces) in sections {
            self.add_section(key, pieces, building)?;
        }
        Ok(spawned)
    }
    /// v20's `killBrick` throw: straight up plus up to a quarter sideways,
    /// at 8 units/s, spinning about a random axis. Small bricks spin faster:
    /// up to `8 / length` radians per second (integer studs), kept within
    /// 3..=8.
    fn fall(
        &mut self,
        id: u64,
        brick: BrickId,
        look: Look,
        center: Vec3,
        quarter_turns: u8,
        half: Vec3,
    ) {
        let mut rng = Seeded::new(id);
        // v20 (Z up): x and y in [-0.5, 0.5), z in [1, 5).
        let sideways = Vec3::new(rng.unit() - 0.5, 0.0, rng.unit() - 0.5);
        let up = 1.0 + 4.0 * rng.unit();
        let velocity = (sideways + Vec3::Y * up).normalize() * KILL_SPEED;
        let axis =
            Vec3::new(rng.unit() - 0.5, rng.unit() - 0.5, rng.unit() - 0.5).normalize_or(Vec3::Y);
        // `brickSizeY`, which the brick's footprint stores second.
        let studs = ((half.z * 4.0).round() as i32).max(1);
        let spin = rng.unit() * (8 / studs).clamp(3, 8) as f32;
        self.falling.push(Falling {
            brick,
            cue: id,
            look,
            start: center,
            rotation: Quat::from_rotation_y(
                -f32::from(quarter_turns) * std::f32::consts::FRAC_PI_2,
            ),
            velocity,
            axis,
            spin,
            age: 0.0,
        });
    }
    /// Throw one piece of a blasted brick: the whole brick, or one `shard`
    /// of it. The caller has made room within the limit. The whole brick's
    /// throw (piece 0) is seeded by its cue alone, as v20 debris always was.
    #[allow(clippy::too_many_arguments)] // one cue's fields
    fn spawn(
        &mut self,
        (id, piece): (u64, u8),
        brick: BrickId,
        look: Look,
        brick_center: Vec3,
        turn: Quat,
        half: Vec3,
        shard: Option<Shard>,
        carries_attachment: bool,
        origin: Vec3,
        force: f32,
        radius: f32,
        normal: Option<Vec3>,
    ) {
        let mut rng = Seeded::new(id ^ u64::from(piece) << 56);
        let center = brick_center + turn * shard.as_ref().map_or(Vec3::ZERO, |s| s.center);
        let offset = center - origin;
        let distance = offset.length();
        let direction = if distance > 1e-4 {
            offset / distance
        } else {
            Vec3::Y
        };
        // Small blasts (direct hits, events, hammer pops) throw at full force;
        // radius blasts weaken towards their edge.
        let falloff = if radius > 0.5 {
            (1.0 - distance / radius).clamped(0.25, 1.0)
        } else {
            1.0
        };
        let falloff = if normal.is_some() {
            falloff.max(0.4)
        } else {
            falloff
        };
        let wobble = Vec3::new(rng.signed(), rng.signed(), rng.signed()) * 0.25;
        // A wall impact's center-to-origin vector points into the wall.
        // Its observed surface normal sends the broken pieces out of that
        // face instead of wedging them against surviving backing bricks.
        let direction =
            (direction + normal.unwrap_or(Vec3::ZERO) * 2.0 + wobble).normalize_or(Vec3::Y);
        let speed = (force * FORCE_TO_SPEED * falloff * (0.85 + 0.3 * rng.unit())).min(MAX_SPEED);
        let mut velocity = direction * speed;
        if normal.is_some() && speed > 0.0 {
            // A modest lift separates pieces from the floor/shelves before
            // friction can put them back to sleep. Authored event throws,
            // which have no explosion surface cue, retain their direction.
            velocity.y = velocity.y.max((speed * 0.45).min(8.0));
        }
        velocity = velocity.clamp_length_max(MAX_SPEED);
        let spin = Vec3::new(rng.signed(), rng.signed(), rng.signed()).normalize_or(Vec3::X)
            * (2.0 + 6.0 * rng.unit());
        let rotation = Rotation::from_array(turn.to_array());
        let body = RigidBodyBuilder::dynamic()
            .pose(Pose::from_parts(
                Vector::from_array(center.to_array()),
                rotation,
            ))
            .linvel(Vector::from_array(velocity.to_array()))
            .angvel(Vector::from_array(spin.to_array()))
            .linear_damping(0.1)
            .angular_damping(0.4)
            .ccd_enabled(true);
        let h = half * BODY_SHRINK;
        let hull = shard.and_then(|s| {
            let points: Vec<Vector> = s
                .hull
                .iter()
                .map(|p| Vector::from_array((*p * BODY_SHRINK).to_array()))
                .collect();
            ColliderBuilder::convex_hull(&points)
        });
        let collider = hull
            .unwrap_or_else(|| ColliderBuilder::cuboid(h.x.max(0.01), h.y.max(0.01), h.z.max(0.01)))
            .density(DENSITY)
            .friction(PLASTIC_FRICTION)
            .restitution(PLASTIC_BOUNCE)
            .restitution_combine_rule(CoefficientCombineRule::Max);
        let (handle, _) = self.world.insert(body, collider);
        foley::configure(&mut self.world, handle, self.foley.policy.as_deref());
        self.foley.born(handle, 0.);
        self.world.bodies[handle].set_enabled(false);
        self.bodies.insert(
            (id, piece),
            Body {
                handle,
                brick,
                attachment: carries_attachment
                    .then(|| Mat4::from_rotation_translation(turn, center).inverse()),
                look,
                age: 0.0,
                collision: Default::default(),
            },
        );
    }
    /// Advance debris by `dt` seconds against the current surroundings.
    pub fn advance(&mut self, dt: f32, building: &Building) -> Result<()> {
        ensure!(dt.is_finite() && dt >= 0.0, "Invalid debris frame time");
        let started = std::time::Instant::now();
        self.foley.begin(dt);
        for falling in &mut self.falling {
            falling.age += dt;
        }
        self.falling.retain(|f| f.fade() > KILL_GONE);
        for ghost in &mut self.ghosts {
            ghost.position += ghost.velocity * dt;
            ghost.rotation = (Quat::from_scaled_axis(ghost.spin * dt) * ghost.rotation).normalize();
            ghost.left -= dt;
        }
        self.ghosts.retain(|g| g.left > 0.0);
        // Lifetimes run on frame time, not simulated steps: a slow frame
        // drops steps, and debris must not outlive its time because of it.
        self.age(dt);
        let surroundings_span = crate::frame_trace::span("debris surroundings");
        // Collider removal wakes its actual contacts in Rapier. Waking every
        // body here kept unrelated settled piles active throughout a battle.
        self.surroundings.sync(&mut self.world, building);
        drop(surroundings_span);
        if self.surroundings.full()
            && self
                .bodies
                .values()
                .map(|b| b.handle)
                .chain(self.chunk_handles())
                .all(|h| !self.world.bodies[h].is_enabled())
        {
            self.surroundings.clear(&mut self.world);
            for b in self.bodies.values_mut() {
                b.collision.reset();
            }
            self.reset_section_collision();
        }
        let sections_span = crate::frame_trace::span("debris assemblies");
        self.advance_sections(dt, building)?;
        drop(sections_span);
        if self.bodies.is_empty() && self.section_piece_count() == 0 {
            self.accumulator = 0.0;
            self.surroundings.clear(&mut self.world);
            self.pushers.clear(&mut self.world);
            return Ok(());
        }
        self.accumulator += dt;
        let mut steps = (self.accumulator / STEP) as u32;
        if steps > MAX_STEPS {
            self.diagnostics.dropped_steps += u64::from(steps - MAX_STEPS);
            self.accumulator = 0.0;
            steps = MAX_STEPS;
        } else {
            self.accumulator -= steps as f32 * STEP;
        }
        if steps == 0 {
            return Ok(());
        }
        let contacts = self.foley.collector();
        for step in 1..=steps {
            let collision_span = crate::frame_trace::span("debris collision preparation");
            self.load_surroundings(building, STEP)?;
            drop(collision_span);
            self.pushers
                .drive(&mut self.world, step as f32 / steps as f32);
            let before = match self.passages.list.is_empty() {
                true => Vec::new(),
                false => crate::local_physics::middles(
                    &self.world,
                    self.bodies
                        .values()
                        .map(|b| b.handle)
                        .chain(self.chunk_handles()),
                ),
            };
            let simulation_span = crate::frame_trace::span("debris simulation");
            if let Some(contacts) = &contacts {
                self.world.step_with_events(&(), contacts);
            } else {
                self.world.step();
            }
            drop(simulation_span);
            crate::local_physics::carry_through_openings(&mut self.world, &self.passages, &before);
        }
        if let Some(contacts) = contacts {
            for hit in contacts.take() {
                self.foley.report(hit);
            }
        }
        self.pushers.settle();
        if started.elapsed() >= std::time::Duration::from_millis(8) {
            let (awake, waiting) = self
                .bodies
                .values()
                .map(|b| b.handle)
                .chain(self.chunk_handles())
                .fold((0, 0), |(awake, waiting), h| {
                    let b = &self.world.bodies[h];
                    (
                        awake + usize::from(b.is_enabled() && !b.is_sleeping()),
                        waiting + usize::from(!b.is_enabled()),
                    )
                });
            let staging = self
                .sections
                .values()
                .filter(|s| !s.sealed || !s.gpu_ready)
                .count();
            crate::frame_trace::note(format!(
                "debris: {} loose bodies, {} chunk bodies, {} section members, {awake} awake, {waiting} waiting for collision, {staging} staged sections, {} static colliders, {steps} fixed steps",
                self.bodies.len(),
                self.chunk_handles().count(),
                self.section_piece_count(),
                self.surroundings.len(),
            ));
        }
        Ok(())
    }
    /// Where players and vehicles are this frame. Call before `advance`.
    /// Only those near debris take part; they are kinematic, so debris
    /// moves out of their way and never moves them.
    pub fn push(&mut self, pushers: &[Pusher]) {
        let mut bounds: Vec<_> = self
            .bodies
            .values()
            .map(|b| b.handle)
            .chain(self.chunk_handles())
            .filter_map(|h| {
                self.world.bodies[h]
                    .colliders()
                    .first()
                    .map(|c| self.world.colliders[*c].compute_aabb())
            })
            .collect();
        bounds.extend(self.fallback_bounds());
        let distance = |p: &Pusher| {
            bounds
                .iter()
                .map(|b| {
                    let lo = Vec3::from_array(b.mins.to_array());
                    let hi = Vec3::from_array(b.maxs.to_array());
                    p.center.distance(p.center.clamp(lo, hi))
                })
                .min_by(f32::total_cmp)
                .unwrap_or(f32::INFINITY)
        };
        let mut actors: Vec<_> = pushers
            .iter()
            .filter(|p| {
                p.center.is_finite()
                    && p.rotation.is_finite()
                    && p.half.is_finite()
                    && p.half.cmpgt(Vec3::ZERO).all()
            })
            .map(|p| (distance(p), p))
            .filter(|(d, p)| *d < PUSHER_REACH + p.half.max_element())
            .collect();
        // Cache the spatial measurement once per actor, not once per sort
        // comparison over every chunk in a large collapse.
        actors.sort_by(|(ad, a), (bd, b)| ad.total_cmp(bd).then(a.id.cmp(&b.id)));
        let mut seen = BTreeSet::new();
        actors.retain(|(_, p)| seen.insert(p.id));
        self.section_pushers = actors
            .into_iter()
            .take(crate::local_physics::MAX_PUSHERS)
            .map(|(_, p)| {
                let movement = self
                    .section_pushers
                    .iter()
                    .find(|(old, _)| old.id == p.id)
                    .map_or(Vec3::ZERO, |(old, _)| p.center - old.center);
                (
                    p.clone(),
                    if movement.length() <= 5. {
                        movement
                    } else {
                        Vec3::ZERO
                    },
                )
            })
            .collect();
        let selected: Vec<_> = self
            .section_pushers
            .iter()
            .map(|(p, _)| p.clone())
            .collect();
        self.pushers.update(&mut self.world, &selected, |_| true);
    }
    /// Projectiles as drawn this frame. Each pushes every body it passes
    /// through once, and flies on as if the debris were not there.
    pub fn shots(&mut self, shots: &[Shot]) {
        let chunks: Vec<_> = self.chunk_handles().collect();
        let owners: HashMap<RigidBodyHandle, u64> = self
            .bodies
            .values()
            .map(|b| b.handle)
            .chain(self.chunk_handles())
            .map(|handle| {
                let (index, generation) = handle.0.into_raw_parts();
                (handle, u64::from(generation) << 32 | u64::from(index))
            })
            .collect();
        for strike in self.shots.strike(&self.world, shots, &owners) {
            let rb = &mut self.world.bodies[strike.handle];
            // Grouping must not make a hit disappear into a huge proxy mass.
            // A restrained minimum jolt is cosmetic; the server shot continues.
            let impulse_size =
                (PROJECTILE_MASS * strike.speed).max(if chunks.contains(&strike.handle) {
                    rb.mass() * 3.
                } else {
                    0.
                });
            let impulse = strike.direction * impulse_size;
            rb.apply_impulse_at_point(
                Vector::from_array(impulse.to_array()),
                Vector::from_array(strike.point.to_array()),
                true,
            );
            let v = Vec3::from_array(rb.linvel().to_array()).clamp_length_max(MAX_SPEED);
            if !rb.is_enabled() {
                rb.set_translation(
                    rb.translation() + Vector::from_array((strike.direction * 0.15).to_array()),
                    true,
                );
            }
            rb.set_linvel(Vector::from_array(v.to_array()), true);
            self.diagnostics.projectile_hits += 1;
        }
        self.section_shots
            .enqueue(&self.sections, &self.world, &self.shots);
        self.section_shots.step(
            &mut self.sections,
            &self.world,
            &mut self.diagnostics.projectile_hits,
        );
    }
    /// Shove every body within `radius` of `origin` away from it.
    fn blast(&mut self, origin: Vec3, force: f32, radius: f32, normal: Option<Vec3>) {
        if !origin.is_finite()
            || !force.is_finite()
            || force <= 0.0
            || !radius.is_finite()
            || radius <= 0.0
        {
            return;
        }
        self.blast_fallback(origin, force, radius, normal);
        let handles: Vec<_> = self
            .bodies
            .values()
            .map(|b| b.handle)
            .chain(self.chunk_handles())
            .collect();
        for handle in handles {
            let rb = &mut self.world.bodies[handle];
            let at = Vec3::from_array(rb.translation().to_array());
            let offset = at - origin;
            let distance = offset.length();
            if distance > radius {
                continue;
            }
            let direction = (offset.normalize_or(Vec3::Y) + normal.unwrap_or(Vec3::ZERO) * 2.0)
                .normalize_or(Vec3::Y);
            let falloff = (1.0 - distance / radius).clamped(0.25, 1.0);
            let speed = (force * FORCE_TO_SPEED * falloff).min(MAX_SPEED);
            let mut kick = direction * speed;
            if normal.is_some() {
                kick.y = kick.y.max((speed * 0.45).min(8.0));
            }
            let v = (Vec3::from_array(rb.linvel().to_array()) + kick).clamp_length_max(MAX_SPEED);
            rb.set_linvel(Vector::from_array(v.to_array()), true);
        }
    }
    fn age(&mut self, dt: f32) {
        let mut expired = Vec::new();
        for (id, body) in &mut self.bodies {
            body.age += dt;
            if body.age >= SOLID_SECONDS + FADE_SECONDS {
                expired.push(*id);
            }
        }
        for id in expired {
            if let Some(body) = self.bodies.remove(&id) {
                self.world.remove_body_with_colliders(body.handle, true);
            }
        }
    }
    /// Make bricks and terrain around every awake body solid for the next
    /// `seconds` of motion.
    fn load_surroundings(&mut self, building: &Building, _seconds: f32) -> Result<()> {
        let mut work = 128 * crate::local_physics::COLLISION_QUERY_COST;
        let dead = &self.dead;
        let mut keys: Vec<_> = self.bodies.keys().copied().collect();
        let count = keys.len();
        let start = self.body_turn % count.max(1);
        keys.rotate_left(start);
        for (order, key) in keys.into_iter().enumerate() {
            let body = self.bodies.get_mut(&key).unwrap();
            let rb = &self.world.bodies[body.handle];
            if rb.is_enabled() && rb.is_sleeping() && body.collision.unchanged(building) {
                continue;
            }
            let collider = &self.world.colliders[rb.colliders()[0]];
            let aabb = collider.compute_aabb();
            let motion = crate::local_physics::CollisionMotion {
                center: Vec3::from_array(rb.translation().to_array()),
                half: Vec3::from_array(aabb.half_extents().to_array()),
                velocity: Vec3::from_array(rb.linvel().to_array()),
                angular: rb.angvel().length(),
            };
            let before = work;
            let ready = body.collision.prepare(
                &mut self.surroundings,
                &mut self.world,
                building,
                motion,
                &mut work,
                |id| dead.contains(&id),
            )?;
            if work < before {
                self.body_turn = (start + order + 1) % count;
            }
            let rb = &mut self.world.bodies[body.handle];
            if rb.is_enabled() != ready {
                rb.set_enabled(ready);
            }
        }
        Ok(())
    }
    /// Forget deaths the world has since undone (respawned bricks) or made
    /// permanent (removed bricks).
    pub fn sync_world(&mut self, world: &PublicWorld) {
        self.dead
            .retain(|id| world.bricks.get(id).is_some_and(|b| b.damage_hidden));
    }
    /// World transform and fade of every body and falling brick, by look.
    pub fn instances(&self) -> impl Iterator<Item = (&Look, SceneTransform)> {
        let bodies = self.bodies.values().map(|body| {
            let rb = &self.world.bodies[body.handle];
            let rotation = Quat::from_array(rb.rotation().to_array());
            let translation = Vec3::from_array(rb.translation().to_array());
            (
                &body.look,
                SceneTransform {
                    transform: Mat4::from_rotation_translation(rotation, translation),
                    tint: [1.0, 1.0, 1.0, body.fade()],
                },
            )
        });
        let ghosts = self.ghosts.iter().map(|g| {
            (
                &g.look,
                SceneTransform {
                    transform: Mat4::from_rotation_translation(g.rotation, g.position),
                    tint: [
                        1.0,
                        1.0,
                        1.0,
                        g.fade * (g.left / GHOST_SECONDS).clamped(0.0, 1.0),
                    ],
                },
            )
        });
        let falling = self.falling.iter().map(|f| {
            (
                &f.look,
                SceneTransform {
                    transform: Mat4::from_rotation_translation(f.rotation(), f.position()),
                    tint: [1.0, 1.0, 1.0, f.fade()],
                },
            )
        });
        bodies
            .chain(ghosts)
            .chain(falling)
            .chain(self.section_instances())
    }
    /// Only requested sources allocate entries. Work is bounded by the existing
    /// debris/member limits; there are no extra collision queries. Ghosts made
    /// by capacity culling intentionally carry no active source.
    pub(crate) fn attachment_frames(
        &self,
        wanted: impl Fn(BrickId) -> bool,
    ) -> BTreeMap<BrickId, AttachmentFrame> {
        let mut frames = BTreeMap::new();
        let mut keep = |brick, frame: AttachmentFrame| {
            let old = frames.entry(brick).or_insert(frame);
            if frame.cue > old.cue {
                *old = frame;
            }
        };
        for (&(cue, _), body) in &self.bodies {
            if wanted(body.brick)
                && let Some(initial) = body.attachment
            {
                let rb = &self.world.bodies[body.handle];
                let pose = Mat4::from_rotation_translation(
                    Quat::from_array(rb.rotation().to_array()),
                    Vec3::from_array(rb.translation().to_array()),
                );
                keep(
                    body.brick,
                    AttachmentFrame {
                        cue,
                        delta: pose * initial,
                    },
                );
            }
        }
        for f in &self.falling {
            if wanted(f.brick) {
                keep(
                    f.brick,
                    AttachmentFrame {
                        cue: f.cue,
                        delta: Mat4::from_rotation_translation(f.rotation(), f.position())
                            * Mat4::from_rotation_translation(f.rotation, f.start).inverse(),
                    },
                );
            }
        }
        for s in self
            .sections
            .values()
            .filter(|s| s.age < SOLID_SECONDS + FADE_SECONDS)
        {
            s.append_attachment_frames(&self.world, &wanted, &mut keep);
        }
        frames
    }
    /// What the physics has to chew on right now, for probes.
    pub fn work(&self) -> DebrisWork {
        DebrisWork {
            bodies: self.bodies.len() + self.chunk_handles().count(),
            awake: self
                .bodies
                .values()
                .filter(|b| !self.world.bodies[b.handle].is_sleeping())
                .count()
                + self
                    .chunk_handles()
                    .filter(|&h| !self.world.bodies[h].is_sleeping())
                    .count(),
            statics: self.surroundings.len(),
            touching: self
                .world
                .contact_pairs()
                .filter(|p| p.has_any_active_contact())
                .count(),
        }
    }
    /// Body centers, for tests and diagnostics.
    pub fn positions(&self) -> Vec<Vec3> {
        self.bodies
            .values()
            .map(|b| Vec3::from_array(self.world.bodies[b.handle].translation().to_array()))
            .collect()
    }
}

/// GPU models for debris, one shared mesh per look. Looks index the shared
/// brick material palette, so a new look uploads only its geometry: brick
/// textures and bind groups are never uploaded again for debris.
#[derive(Default)]
pub struct DebrisModels {
    models: BTreeMap<Look, Model>,
    frame: u64,
    pub diagnostics: DebrisModelDiagnostics,
}
#[derive(Clone, Debug, Default)]
pub struct DebrisModelDiagnostics {
    /// Look meshes built and uploaded.
    pub looks_built: u64,
    /// Texture images those uploads carried; the palette holds them all.
    pub images_uploaded: u64,
}
struct Model {
    gpu: Option<GpuScene>,
    instances: Option<GpuInstances>,
    transforms: Vec<SceneTransform>,
    used: u64,
}
impl DebrisModels {
    pub fn clear(&mut self) {
        self.models.clear();
    }
    /// Build missing looks against `gpu_palette` (the uploaded `palette`)
    /// and upload this frame's transforms.
    #[allow(clippy::too_many_arguments)] // GPU context plus the brick catalogs
    pub fn upload(
        &mut self,
        debris: &BrickDebris,
        renderer: &SceneRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: &BTreeMap<String, bri_content::brick::Brick>,
        palette: &BrickPalette,
        gpu_palette: &GpuScene,
        materials: &crate::materials::BrickMaterials,
        colors: &[[f32; 4]],
    ) -> Result<()> {
        let (mut built, mut images) = (0, 0);
        let framed = self.frame_models(debris.instances(), colors.len(), 4, |look| {
            let data = look_scene(look, meshes, palette, materials, colors)
                .with_context(|| format!("Debris model for {}", look.definition))?;
            data.map(|data| {
                built += 1;
                images += data.images.len() as u64;
                renderer.upload_palette_model(device, &data, gpu_palette)
            })
            .transpose()
        });
        self.diagnostics.looks_built += built;
        self.diagnostics.images_uploaded += images;
        framed?;
        for model in self.models.values_mut() {
            if model.gpu.is_none() {
                continue;
            }
            // Room for this look's bodies, grown in steps as the limit allows.
            let wanted = model.transforms.len();
            if wanted > 0
                && model
                    .instances
                    .as_ref()
                    .is_none_or(|i| i.capacity() < wanted)
            {
                let capacity = wanted.next_power_of_two().clamp(64, MAX_INSTANCES);
                model.instances = Some(GpuInstances::new(device, capacity)?);
            }
            if let Some(instances) = &mut model.instances {
                instances.update(queue, &model.transforms)?;
            }
        }
        Ok(())
    }
    /// Give this frame's bodies to their looks' models, building (`build`)
    /// the looks not kept yet. Every kept look this frame wears is marked
    /// first, so making room for a new look ([`MAX_LOOKS`]) evicts only
    /// looks no body wears now, never one the frame has not reached yet
    /// (which would be built again further down the same frame). More
    /// looks worn at once than the bound keeps them all for that frame.
    fn frame_models<'a>(
        &mut self,
        instances: impl Iterator<Item = (&'a Look, SceneTransform)>,
        colors: usize,
        mut builds: usize,
        mut build: impl FnMut(&Look) -> Result<Option<GpuScene>>,
    ) -> Result<()> {
        self.frame += 1;
        for model in self.models.values_mut() {
            model.transforms.clear();
        }
        let mut missing = Vec::new();
        for (look, transform) in instances {
            if transform.tint[3] <= 0.0 {
                continue;
            }
            match self.models.get_mut(look) {
                Some(model) => {
                    model.transforms.push(transform);
                    model.used = self.frame;
                }
                None if usize::from(look.color) < colors => missing.push((look, transform)),
                None => {}
            }
        }
        // Loose pieces come first and staged sections last. Start alternate
        // frames at the far end so a stream of new shards cannot hold a
        // section in the air. Append transforms in their original order.
        for i in 0..missing.len() {
            if builds == 0 {
                break;
            }
            let index = if self.frame.is_multiple_of(2) {
                missing.len() - 1 - i
            } else {
                i
            };
            let look = missing[index].0;
            if !self.models.contains_key(look) {
                builds -= 1;
                if self.models.len() >= MAX_LOOKS {
                    self.evict();
                }
                let gpu = build(look)?;
                self.models.insert(
                    look.clone(),
                    Model {
                        gpu,
                        instances: None,
                        transforms: Vec::new(),
                        used: self.frame,
                    },
                );
            }
        }
        for (look, transform) in missing {
            if let Some(model) = self.models.get_mut(look) {
                model.transforms.push(transform);
            }
        }
        Ok(())
    }
    /// Drop the least recently used look that has no bodies this frame.
    fn evict(&mut self) {
        if let Some(look) = self
            .models
            .iter()
            .filter(|(_, m)| m.used != self.frame)
            .min_by_key(|(_, m)| m.used)
            .map(|(look, _)| look.clone())
        {
            self.models.remove(&look);
        }
    }
    pub fn draws(&self) -> Vec<(&GpuScene, &GpuInstances)> {
        self.models
            .values()
            .filter(|m| !m.transforms.is_empty())
            .filter_map(|m| Some((m.gpu.as_ref()?, m.instances.as_ref()?)))
            .collect()
    }
}

/// One brick at the origin in its own frame, drawn like a planted brick
/// with the planted bricks' materials.
fn look_scene(
    look: &Look,
    meshes: &BTreeMap<String, bri_content::brick::Brick>,
    palette: &BrickPalette,
    materials: &crate::materials::BrickMaterials,
    colors: &[[f32; 4]],
) -> Result<Option<SceneData>> {
    let mut brick =
        bri_world::Brick::new(ContentRef::Resolved(look.definition.clone()), [0.0; 3], 0);
    brick.color = look.color;
    brick.color_effect = look.color_effect;
    brick.shape_effect = look.shape_effect;
    brick.print = look.print.clone();
    let mut data =
        crate::world_chunks::build_brick(&brick, colors, meshes, palette, Some(materials))?;
    if let Some(cut) = &look.shard {
        let half = meshes
            .get(&look.definition)
            .context("Unknown cracked brick")?
            .half_size();
        let shard = shards(half, &cut.cracks)
            .into_iter()
            .find(|s| s.index == cut.index)
            .context("Shard outside its brick")?;
        data = shard_scene(&data, half, &cut.cracks, &shard);
    }
    Ok((!data.indices.is_empty()).then_some(data))
}

/// SplitMix64: the same throw from the same cue on every client.
struct Seeded(u64);
impl Seeded {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x6a09_e667_f3bc_c909)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f32 {
        ((self.next() >> 40) as f32) / (1u32 << 24) as f32
    }
    fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use bri_content::collision::{CollisionBody, Part};
    use bri_sim::definitions::{Definition, Definitions};

    /// A full look cache meeting a frame of new looks and kept ones evicts
    /// only looks no body of this frame wears: a kept look the frame has not
    /// reached yet is never thrown out and built again the same frame.
    #[test]
    fn a_full_look_cache_evicts_only_looks_nobody_wears() -> Result<()> {
        let look = |i: usize| Look {
            definition: format!("brick{i}"),
            color: (i % 4) as u8,
            color_effect: 0,
            shape_effect: 0,
            print: None,
            shard: None,
        };
        let body = SceneTransform {
            transform: Mat4::IDENTITY,
            tint: [1.0; 4],
        };
        let mut models = DebrisModels::default();
        let builds = std::cell::Cell::new(0);
        let frame = |models: &mut DebrisModels, looks: &[Look]| {
            models.frame_models(looks.iter().map(|l| (l, body)), 4, usize::MAX, |_| {
                builds.set(builds.get() + 1);
                Ok(None)
            })
        };
        let first: Vec<Look> = (0..MAX_LOOKS).map(look).collect();
        frame(&mut models, &first)?;
        // Half new looks first, then half the kept ones, as debris of a new
        // blast lands beside the old.
        let second: Vec<Look> = (MAX_LOOKS..MAX_LOOKS + MAX_LOOKS / 2)
            .chain(MAX_LOOKS / 2..MAX_LOOKS)
            .map(look)
            .collect();
        frame(&mut models, &second)?;
        assert_eq!(
            builds.get(),
            MAX_LOOKS + MAX_LOOKS / 2,
            "only the new looks build"
        );
        assert_eq!(models.models.len(), MAX_LOOKS);
        for l in &second {
            assert_eq!(models.models[l].transforms.len(), 1, "{l:?} drawn");
        }
        Ok(())
    }

    /// A flat floor at y 0 and 1x0.6x1 bricks at `bricks`.
    pub(crate) fn building(bricks: &[(BrickId, [f32; 3])]) -> (Building, PublicWorld) {
        let definition = Definition {
            mesh: bri_content::brick::Brick {
                schema_version: 1,
                id: "brick".into(),
                footprint_studs: [2, 2],
                height_plates: 3,
                attachment_rows: vec!["bb".into(); 6],
                collision_boxes: vec![],
                needs_external_collision: false,
                coverage: None,
                quads: vec![],
            },
            shape: SharedShape::cuboid(0.5, 0.3, 0.5),
            collision: CollisionBody {
                id: "brick".into(),
                parts: vec![Part::Box {
                    center: [0.0; 3],
                    size: [1.0, 0.6, 1.0],
                }],
            },
            indestructible: false,
            terrain: false,
            special: Default::default(),
            reflection: None,
            link: None,
            glass: [0.0; 4],
            bot: None,
        };
        let floor =
            ColliderBuilder::cuboid(50.0, 0.5, 50.0).translation(Vector::new(0.0, -0.5, 0.0));
        let mut building = Building::new(
            Definitions {
                entries: [("brick".into(), definition)].into(),
            },
            vec![floor],
        )
        .unwrap();
        let world = PublicWorld {
            name: "Debris".into(),
            map_id: "map".into(),
            palette: vec![[1.0; 4]; 2],
            bricks: bricks
                .iter()
                .map(|(id, p)| {
                    (
                        *id,
                        bri_world::Brick::new(ContentRef::Resolved("brick".into()), *p, 1),
                    )
                })
                .collect(),
        };
        building.sync_world(&world).unwrap();
        (building, world)
    }
    pub(crate) fn kill(
        id: u64,
        brick: BrickId,
        at: [f32; 3],
        origin: [f32; 3],
        force: f32,
        radius: f32,
    ) -> Cue {
        Cue {
            id,
            tick: 1,
            position: at,
            kind: CueKind::BrickKill {
                brick,
                death: BrickDeath::Blast,
                definition: ContentRef::Resolved("brick".into()),
                quarter_turns: 1,
                color: 1,
                color_effect: 0,
                shape_effect: 0,
                print: None,
                origin,
                force,
                radius,
            },
        }
    }
    /// A hammer, wand or undo kill: v20 `killBrick`.
    pub(crate) fn tool_kill(id: u64, brick: BrickId, at: [f32; 3]) -> Cue {
        let mut cue = kill(id, brick, at, [at[0], at[1] - 1.0, at[2]], 12.0, 0.0);
        if let CueKind::BrickKill { death, .. } = &mut cue.kind {
            *death = BrickDeath::Kill;
        }
        cue
    }
    fn run(debris: &mut BrickDebris, building: &Building, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            debris.advance(1.0 / 60.0, building).unwrap();
        }
    }

    #[test]
    fn a_tool_kill_hops_spins_and_falls_through_everything_as_it_fades() {
        // Brick 7 sits on brick 8 on the floor; brick 9 is a wall beside it.
        let (building, world) = building(&[
            (7, [0.0, 0.9, 0.0]),
            (8, [0.0, 0.3, 0.0]),
            (9, [1.0, 0.9, 0.0]),
        ]);
        let mut debris = BrickDebris::new();
        // The cue arrives before the world update that removes the brick.
        debris
            .cues(&[tool_kill(1, 7, [0.0, 0.9, 0.0])], &building)
            .unwrap();
        assert!(debris.is_dead(7));
        // No physics body: nothing to collide with, push or budget.
        assert_eq!((debris.len(), debris.falling()), (0, 1));
        assert!(debris.is_empty());
        debris.sync_world(&world);
        assert!(
            !debris.is_dead(7),
            "authoritative restoration wins over old debris"
        );
        let at = |d: &BrickDebris| d.instances().next().map(|(_, t)| t);
        let start = at(&debris).unwrap();
        assert_eq!(start.tint[3], 1.0);
        let mut peak = 0.0f32;
        let mut spun = false;
        for _ in 0..15 {
            debris.advance(1.0 / 60.0, &building).unwrap();
            let t = at(&debris).unwrap();
            peak = peak.max(t.transform.w_axis.y);
            spun |= t.transform.x_axis != start.transform.x_axis;
        }
        // 8 units/s mostly up against 32 units/s^2: a hop of at most one.
        assert!(peak > 0.9 + 0.3 && peak < 0.9 + 1.05, "hopped to {peak}");
        assert!(spun || debris.falling[0].spin < 0.1);
        // Opaque for half a second...
        run(&mut debris, &building, 0.2);
        assert_eq!(at(&debris).unwrap().tint[3], 1.0);
        // ...by when it is falling straight through brick 8 and the floor.
        run(&mut debris, &building, 0.3);
        let t = at(&debris).unwrap();
        assert!(
            t.transform.w_axis.y < -0.5,
            "held up at {}",
            t.transform.w_axis
        );
        assert!(t.tint[3] < 1.0);
        // Faint by 1.5 s, gone by 2.4 s.
        run(&mut debris, &building, 0.75);
        let t = at(&debris).unwrap();
        assert!(t.tint[3] < 0.06 && t.tint[3] > 0.0, "{}", t.tint[3]);
        run(&mut debris, &building, 0.9);
        assert_eq!(debris.falling(), 0);
        assert_eq!(debris.instances().count(), 0);
    }

    #[test]
    fn tool_kills_fall_the_same_on_every_client_and_frame_rate_whatever_the_limit() {
        let (building, _) = building(&[]);
        let cues: Vec<_> = (0..40u64)
            .map(|i| tool_kill(i + 1, i + 1, [i as f32, 0.3, 0.0]))
            .collect();
        let mut a = BrickDebris::new();
        let mut b = BrickDebris::new();
        // Physics Quality Off: v20 draws `killBrick` without physics.
        b.set_limit(0);
        a.cues(&cues, &building).unwrap();
        b.cues(&cues, &building).unwrap();
        for _ in 0..24 {
            a.advance(1.0 / 30.0, &building).unwrap();
        }
        for _ in 0..144 {
            b.advance(1.0 / 180.0, &building).unwrap();
        }
        let poses =
            |d: &BrickDebris| -> Vec<Mat4> { d.instances().map(|(_, t)| t.transform).collect() };
        let (pa, pb) = (poses(&a), poses(&b));
        assert_eq!(pa.len(), 40);
        for (x, y) in pa.iter().zip(&pb) {
            assert!(x.abs_diff_eq(*y, 1e-4), "{x} vs {y}");
        }
        // Each hops its own way, mostly up.
        let mut sideways = BTreeSet::new();
        for f in &a.falling {
            assert!(f.velocity.y > 0.7 * KILL_SPEED, "{}", f.velocity);
            assert!((f.velocity.length() - KILL_SPEED).abs() < 1e-3);
            sideways.insert((f.velocity.x * 100.0) as i32);
        }
        assert!(sideways.len() > 20);
        // Blasts on top keep their bodies and limit.
        a.set_limit(10);
        a.cues(&blast(20, 1000, 8.0), &building).unwrap();
        assert_eq!((a.len(), a.falling()), (10, 40));
    }

    #[test]
    fn a_blast_pop_rises_tumbles_lands_fades_and_is_removed() {
        let (building, _) = building(&[(7, [0.0, 0.3, 0.0])]);
        let mut debris = BrickDebris::new();
        // Cue arrives before the world update that removes the brick.
        debris
            .cues(
                &[kill(1, 7, [0.0, 0.3, 0.0], [0.0, -0.7, 0.0], 12.0, 0.0)],
                &building,
            )
            .unwrap();
        assert!(debris.is_dead(7));
        let mut peak = 0.0f32;
        for _ in 0..30 {
            debris.advance(1.0 / 60.0, &building).unwrap();
            peak = peak.max(debris.positions()[0].y);
        }
        assert!(peak > 0.9, "popped only to {peak}");
        run(&mut debris, &building, 1.0);
        let rest = debris.positions()[0];
        assert!(
            rest.y > 0.05 && rest.y < 0.7,
            "fell through or floated: {rest}"
        );
        let (_, t) = debris.instances().next().unwrap();
        assert_eq!(t.tint[3], 1.0);
        // A rocket's debris is still fully visible after the old five-second
        // total lifetime, so creators can enjoy the settled destruction.
        run(&mut debris, &building, 4.0);
        assert_eq!(debris.instances().next().unwrap().1.tint[3], 1.0);
        run(&mut debris, &building, SOLID_SECONDS - 4.0);
        let (_, t) = debris.instances().next().unwrap();
        assert!(
            t.tint[3] > 0.0 && t.tint[3] < 1.0,
            "not fading: {}",
            t.tint[3]
        );
        run(&mut debris, &building, FADE_SECONDS);
        assert!(debris.is_empty());
    }

    #[test]
    fn debris_lands_on_neighbouring_bricks_but_not_its_own_spot() {
        // Brick 1 sits on brick 2. Killing brick 2 drops nothing onto its own
        // (still colliding) collider; killing brick 1 lands it on brick 2.
        let (building, _) = building(&[(1, [0.0, 0.9, 0.0]), (2, [0.0, 0.3, 0.0])]);
        let mut debris = BrickDebris::new();
        debris
            .cues(
                &[kill(1, 1, [0.0, 0.9, 0.0], [0.0, 0.9, 0.0], 0.0, 0.0)],
                &building,
            )
            .unwrap();
        run(&mut debris, &building, 1.0);
        let y = debris.positions()[0].y;
        assert!((y - 0.9).abs() < 0.15, "should rest on brick 2: {y}");
        let mut debris = BrickDebris::new();
        debris
            .cues(
                &[kill(1, 2, [0.0, 0.3, 0.0], [0.0, 0.3, 0.0], 0.0, 0.0)],
                &building,
            )
            .unwrap();
        run(&mut debris, &building, 1.0);
        let y = debris.positions()[0].y;
        assert!(y < 0.45, "held up by its own dead brick: {y}");
    }

    #[test]
    fn every_client_throws_the_same_way_and_blasts_push_outward() {
        let (building, _) = building(&[]);
        let cues: Vec<_> = (0..6)
            .map(|i| {
                let x = i as f32 - 2.5;
                kill(10 + i, 100 + i, [x, 0.3, -4.0], [0.0, 0.3, -4.0], 30.0, 3.0)
            })
            .collect();
        let mut a = BrickDebris::new();
        let mut b = BrickDebris::new();
        a.cues(&cues, &building).unwrap();
        b.cues(&cues, &building).unwrap();
        // Different frame pacing on each client.
        for _ in 0..30 {
            a.advance(1.0 / 30.0, &building).unwrap();
        }
        for _ in 0..60 {
            b.advance(1.0 / 60.0, &building).unwrap();
        }
        assert_eq!(a.positions(), b.positions());
        for (cue, p) in cues.iter().zip(a.positions()) {
            let x = cue.position[0];
            assert!(p.x * x.signum() > x.abs(), "{x} not thrown outward: {p}");
        }
        // Duplicates (resent checkpoints) are ignored.
        a.cues(&cues, &building).unwrap();
        assert_eq!(a.len(), 6);
        assert_eq!(a.diagnostics.duplicates, 6);
    }

    fn cosmetic_blast_pack() -> bri_weapons::Pack {
        let mut pack = bri_weapons::testing::pack();
        let projectile = pack
            .projectiles
            .get_mut(bri_weapons::testing::ROCKET_PROJECTILE)
            .unwrap();
        // An arbitrary provider effect, not a weapon-name special case.
        projectile.explosion.effect = "fixtureSurfaceBlast".into();
        projectile.explosion.impulse_radius = 6.0;
        projectile.brick.force = 30.0;
        projectile.brick.radius = 3.0;
        pack
    }

    fn cosmetic_blast(id: u64, at: Vec3, normal: Option<Vec3>) -> Cue {
        Cue {
            id,
            tick: 1,
            position: at.to_array(),
            kind: CueKind::WeaponEffect {
                source: bri_weapons::TargetId::Map(0),
                definition: "fixtureSurfaceBlast".into(),
                node: String::new(),
                seconds: 0.0,
                image: None,
                hand: None,
                direction: normal.map(|n| n.to_array()),
                contact: None,
                scale: 1.0,
            },
        }
    }

    #[test]
    fn a_surface_blast_ejects_broken_wall_bricks_away_from_surviving_backing() {
        let bricks: Vec<_> = (0..3)
            .flat_map(|i| {
                let y = 0.3 + i as f32 * 0.6;
                [(i + 1, [0.0, y, 0.0]), (i + 11, [0.0, y, 1.0])]
            })
            .collect();
        let (building, _) = building(&bricks);
        let origin = Vec3::new(0.0, 0.9, -0.5);
        let pack = cosmetic_blast_pack();
        let kills: Vec<_> = (0..3)
            .map(|i| {
                kill(
                    i + 2,
                    i + 1,
                    [0.0, 0.3 + i as f32 * 0.6, 0.0],
                    origin.to_array(),
                    30.0,
                    3.0,
                )
            })
            .collect();
        let mut debris = BrickDebris::new();
        debris.explosion_cue(&cosmetic_blast(1, origin, Some(Vec3::NEG_Z)), &pack);
        debris.cues(&kills, &building).unwrap();
        for body in debris.bodies.values() {
            let velocity = debris.world.bodies[body.handle].linvel();
            assert!(velocity.z < -4.0 && velocity.y > 0.0, "{velocity:?}");
        }
        run(&mut debris, &building, 0.5);
        for position in debris.positions() {
            assert!(position.z < -0.75, "still inside the wall: {position}");
        }
        assert_eq!(debris.len(), 3);
        assert!(
            !debris.is_dead(11),
            "surviving backing remains a world brick"
        );
    }

    #[test]
    fn an_explosion_without_new_kills_wakes_and_moves_existing_debris_once() {
        let (building, _) = building(&[]);
        let pack = cosmetic_blast_pack();
        let mut debris = BrickDebris::new();
        debris
            .cues(&[lying(1, [-1.0, 0.3, 0.0])], &building)
            .unwrap();
        run(&mut debris, &building, 0.5);
        let handle = debris.bodies[&(1, 0)].handle;
        debris.world.bodies[handle].sleep();
        let cue = cosmetic_blast(2, Vec3::new(0.0, 0.3, 0.0), None);
        debris.explosion_cue(&cue, &pack);
        assert_eq!(debris.cues(&[], &building).unwrap(), 0);
        let velocity = debris.world.bodies[handle].linvel();
        assert!(velocity.x < -10.0 && !debris.world.bodies[handle].is_sleeping());
        // No new body, no repeated kick when a checkpoint resends the cue.
        debris.explosion_cue(&cue, &pack);
        debris.cues(&[], &building).unwrap();
        assert_eq!(debris.world.bodies[handle].linvel(), velocity);
        assert_eq!(debris.len(), 1);
        run(&mut debris, &building, 0.25);
        assert!(debris.positions()[0].x < -2.0, "{:?}", debris.positions());
    }

    #[test]
    fn delayed_blast_members_keep_the_observed_wall_exit_direction() {
        let (building, _) = building(&[(1, [0., 0.9, 0.]), (11, [0., 0.9, 1.])]);
        let origin = Vec3::new(0., 0.9, -0.5);
        let pack = cosmetic_blast_pack();
        for scale in [0.5, 1., 2.] {
            let mut debris = BrickDebris::new();
            let mut effect = cosmetic_blast(1, origin, Some(Vec3::NEG_Z));
            if let CueKind::WeaponEffect { scale: s, .. } = &mut effect.kind {
                *s = scale;
            }
            debris.explosion_cue(&effect, &pack);
            debris.cues(&[], &building).unwrap();
            run(&mut debris, &building, 0.1);
            let mut killed = kill(2, 1, [0., 0.9, 0.], origin.to_array(), 30., 3.);
            killed.tick = 13;
            debris.cues(&[killed], &building).unwrap();
            let body = debris.bodies[&(2, 0)].handle;
            let velocity = debris.world.bodies[body].linvel();
            assert!(
                velocity.z < -4.,
                "late member sent into surviving wall: {velocity:?}"
            );
            run(&mut debris, &building, 0.5);
            assert!(debris.positions()[0].z < -0.75);
        }
    }

    #[test]
    fn delayed_blast_context_expires_and_does_not_survive_session_reset() {
        let (building, _) = building(&[]);
        let pack = cosmetic_blast_pack();
        let origin = Vec3::new(0., 0.9, -0.5);
        for reset in [false, true] {
            let mut d = BrickDebris::new();
            d.explosion_cue(&cosmetic_blast(1, origin, Some(Vec3::NEG_Z)), &pack);
            d.cues(&[], &building).unwrap();
            assert_eq!(d.recent_blasts.len(), 1);
            if reset {
                d.clear();
            }
            let mut killed = kill(2, 1, [0., 0.9, 0.], origin.to_array(), 30., 3.);
            killed.tick = if reset {
                13
            } else {
                2 + (SOLID_SECONDS * bri_world::TICKS_PER_SECOND as f32) as u64
            };
            d.cues(&[killed], &building).unwrap();
            let body = d.bodies[&(2, 0)].handle;
            assert!(
                d.world.bodies[body].linvel().z > 0.,
                "stale surface direction reused"
            );
        }
    }

    #[test]
    fn prepared_collision_tiles_notice_new_solids_outside_the_current_body_box() {
        let (mut building, mut public) = building(&[]);
        let mut surroundings = Surroundings::default();
        let mut physics = crate::local_physics::new_world();
        let mut window = crate::local_physics::CollisionWindow::default();
        let mut prepare = |building: &Building| {
            surroundings.sync(&mut physics, building);
            let mut work = 8192;
            assert!(
                window
                    .prepare(
                        &mut surroundings,
                        &mut physics,
                        building,
                        crate::local_physics::CollisionMotion {
                            center: Vec3::new(0., 0.3, 0.),
                            half: Vec3::new(0.5, 0.3, 0.5),
                            velocity: Vec3::ZERO,
                            angular: 0.
                        },
                        &mut work,
                        |_| false
                    )
                    .unwrap()
            );
            surroundings.len()
        };
        assert_eq!(prepare(&building), 0);
        // Inside the prepared tile but outside this body's short lookahead.
        public.bricks.insert(
            99,
            bri_world::Brick::new(ContentRef::Resolved("brick".into()), [5., 0.3, 0.], 1),
        );
        building.sync_world(&public).unwrap();
        assert_eq!(prepare(&building), 1);
        public.bricks.remove(&99);
        building.sync_world(&public).unwrap();
        assert_eq!(prepare(&building), 0);
    }

    #[test]
    fn explosion_queue_is_bounded_and_does_not_double_kick_or_change_authored_throws() {
        let (building, _) = building(&[]);
        let pack = cosmetic_blast_pack();
        let origin = Vec3::new(0.0, 0.3, 0.0);
        let cue = cosmetic_blast(2, origin, Some(Vec3::NEG_Z));
        let mut debris = BrickDebris::new();
        debris
            .cues(&[lying(1, [1.0, 0.3, 0.0])], &building)
            .unwrap();
        debris.explosion_cue(&cue, &pack);
        debris.cues(&[], &building).unwrap();
        let handle = debris.bodies[&(1, 0)].handle;
        let once = debris.world.bodies[handle].linvel();
        let mut with_kills = BrickDebris::new();
        with_kills
            .cues(&[lying(1, [1.0, 0.3, 0.0])], &building)
            .unwrap();
        with_kills.explosion_cue(&cue, &pack);
        with_kills
            .cues(
                &[kill(3, 3, [2.0, 0.3, 0.0], origin.to_array(), 30.0, 3.0)],
                &building,
            )
            .unwrap();
        let handle = with_kills.bodies[&(1, 0)].handle;
        assert_eq!(with_kills.world.bodies[handle].linvel(), once);

        // Small authored fakeKill/direct throws retain their exact launch,
        // even if an explosion surface cue happens to share their origin.
        for radius in [0.02, 1.0] {
            let kill = kill(3, 3, [0.0, 0.3, 1.0], origin.to_array(), 20.0, radius);
            let mut authored = BrickDebris::new();
            authored
                .cues(std::slice::from_ref(&kill), &building)
                .unwrap();
            let mut accompanied = BrickDebris::new();
            accompanied.explosion_cue(&cue, &pack);
            accompanied.cues(&[kill], &building).unwrap();
            let a = authored.bodies[&(3, 0)].handle;
            let b = accompanied.bodies[&(3, 0)].handle;
            assert_eq!(
                authored.world.bodies[a].linvel(),
                accompanied.world.bodies[b].linvel()
            );
        }
        for id in 10..10 + MAX_BLASTS as u64 + 10 {
            debris.explosion_cue(&cosmetic_blast(id, origin, None), &pack);
        }
        assert_eq!(debris.pending_blasts.len(), MAX_BLASTS);
        debris.cues(&[], &building).unwrap();
        let rb = &debris.world.bodies[debris.bodies[&(1, 0)].handle];
        assert!(Vec3::from_array(rb.linvel().to_array()).length() <= MAX_SPEED + 1e-4);
        let mut unknown = cosmetic_blast(1000, origin, None);
        if let CueKind::WeaponEffect { definition, .. } = &mut unknown.kind {
            *definition = "unknownVisualEffect".into();
        }
        debris.explosion_cue(&unknown, &pack);
        assert!(debris.pending_blasts.is_empty());
    }

    fn player_at(id: u64, feet: Vec3) -> Pusher {
        Pusher {
            id,
            center: feet + Vec3::Y * 1.2,
            rotation: Quat::IDENTITY,
            half: Vec3::new(0.5, 1.2, 0.5),
            shape: None,
        }
    }
    /// A brick left lying (no throw) at `at`.
    fn lying(id: u64, at: [f32; 3]) -> Cue {
        kill(id, id, at, at, 0.0, 0.0)
    }
    fn pusher_center(debris: &BrickDebris, id: u64) -> Vec3 {
        Vec3::from_array(
            debris.world.bodies[debris.pushers.handle(id).unwrap()]
                .translation()
                .to_array(),
        )
    }

    #[test]
    fn a_player_walking_into_debris_shoves_it_and_is_never_moved_by_it() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris
            .cues(&[lying(1, [0.0, 0.3, -3.0])], &building)
            .unwrap();
        run(&mut debris, &building, 0.5);
        let rest = debris.positions()[0];
        // v20's run speed, 7 units/s, straight through the brick's spot.
        for frame in 1..=60 {
            let feet = Vec3::new(0.0, 0.0, -7.0 * frame as f32 / 60.0);
            debris.push(&[player_at(9, feet)]);
            debris.advance(1.0 / 60.0, &building).unwrap();
            // One way: the player is exactly where the game put it.
            let center = pusher_center(&debris, 9);
            assert!(
                center.distance(feet + Vec3::Y * 1.2) < 1e-4,
                "debris moved the player to {center}"
            );
        }
        let shoved = debris.positions()[0];
        assert!(
            shoved.z < rest.z - 1.0 && shoved.y > 0.0,
            "not shoved ahead: {rest} -> {shoved}"
        );
    }

    /// Max's video: a giant Steel Ball smashes a wall and rolls on through
    /// the bricks it knocked loose. They are shoved aside by a ball its
    /// size, as the host's ball collides, never left inside it (shoved by
    /// an unscaled box) nor flung by a spinning box's corners.
    #[test]
    fn a_giant_steel_ball_rolls_debris_aside_as_a_ball_its_size() {
        let pack = bri_vehicles::Pack::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packages/showcase/steel-ball/content/assets/vehicles.json"
        ))
        .unwrap();
        let d = pack
            .definitions
            .iter()
            .find(|d| d.family == bri_vehicles::Family::Ball)
            .unwrap()
            .clone();
        let scale = 3.0;
        let radius = (d.bounds_max[0] - d.bounds_min[0]) * 0.5 * scale;
        let info = bri_sim::session::VehicleInfo {
            id: 1,
            definition: d.id.clone(),
            color: None,
            occupants: vec![],
            destroyed: false,
            turret_broken: false,
            scale,
            lights: false,
            powered_off: false,
            stereo: None,
        };
        let infos = BTreeMap::from([(1, info.clone())]);
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        let mut cues = Vec::new();
        for layer in 0..2 {
            for x in -2..=2 {
                let id = cues.len() as u64 + 1;
                cues.push(lying(id, [x as f32 * 1.05, 0.3 + layer as f32 * 0.6, -8.0]));
            }
        }
        debris.cues(&cues, &building).unwrap();
        run(&mut debris, &building, 1.0);
        let mut vehicles = crate::vehicles::ClientVehicles::default();
        let speed = 12.0;
        let (mut deepest, mut fastest) = (f32::INFINITY, 0.0f32);
        for frame in 0..120u64 {
            let z = 4.0 - speed * frame as f32 / 60.0;
            let mut pose = crate::vehicles::tests::pose(frame + 1, 0.0);
            pose.position = [0.0, radius, z];
            // Rolling: spinning about x as fast as it goes.
            pose.rotation = Quat::from_rotation_x(-(z - 4.0) / radius).to_array();
            pose.velocity = [0.0, 0.0, -speed];
            vehicles.update(
                &infos,
                &BTreeMap::from([(1, pose)]),
                None,
                None,
                &Default::default(),
            );
            let pusher = vehicles.pusher(&info, &d).unwrap();
            debris.push(&[pusher]);
            debris.advance(1.0 / 60.0, &building).unwrap();
            let centre = Vec3::new(0.0, radius, z);
            for p in debris.positions() {
                deepest = deepest.min(p.distance(centre));
            }
            for b in debris.bodies.values() {
                let v = debris.world.bodies[b.handle].linvel();
                fastest = fastest.max(Vec3::from_array(v.to_array()).length());
            }
        }
        // A brick's middle stays about half its size outside the ball.
        assert!(
            deepest > radius - 0.15,
            "a brick {deepest} into a {radius} ball"
        );
        assert!(
            fastest < 2.0 * speed,
            "flung at {fastest} by a ball at {speed}"
        );
    }

    /// A brick knocked into a doorway portal flies on out of its partner,
    /// turned with it, instead of tumbling out of the doorway's back.
    #[test]
    fn debris_knocked_into_a_portal_flies_out_of_its_partner() {
        let (passages, carry) = crate::portal_view::doorways::pair();
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris.set_passages(&passages);
        debris
            .cues(&[lying(1, [0.2, 0.3, 3.0])], &building)
            .unwrap();
        run(&mut debris, &building, 0.5);
        let handle = debris.bodies.values().next().unwrap().handle;
        let thrown = Vec3::new(0.0, 3.0, -12.0);
        debris.world.bodies[handle].set_linvel(thrown, true);
        let mut out = None;
        for _ in 0..60 {
            debris.advance(1.0 / 60.0, &building).unwrap();
            let rb = &debris.world.bodies[handle];
            let at = Vec3::from_array(rb.translation().to_array());
            if out.is_none() && at.x > 20.0 {
                out = Some((at, Vec3::from_array(rb.linvel().to_array())));
            }
        }
        let (at, velocity) = out.expect("never came out of the partner");
        // Out of B's -z face, going on the way B's -z faces.
        let back = carry.inverse();
        assert!(back.transform_point3(at).z < 0.0, "at {at}");
        let along = back.transform_vector3(velocity);
        assert!(along.z < -8.0, "going {velocity} ({along} as A sees it)");
    }

    #[test]
    fn a_vehicle_ramming_a_pile_scatters_it() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        let mut cues = Vec::new();
        for layer in 0..3 {
            for x in -1..=1 {
                let id = cues.len() as u64 + 1;
                cues.push(lying(id, [x as f32 * 1.05, 0.3 + layer as f32 * 0.6, -6.0]));
            }
        }
        debris.cues(&cues, &building).unwrap();
        run(&mut debris, &building, 1.0);
        let before = debris.positions();
        let turned = Quat::from_rotation_y(0.2);
        for frame in 0..60 {
            let z = -15.0 * frame as f32 / 60.0;
            debris.push(&[Pusher {
                id: 1 << 63 | 4,
                center: Vec3::new(0.0, 0.8, z),
                rotation: turned,
                half: Vec3::new(1.2, 0.6, 2.0),
                shape: None,
            }]);
            debris.advance(1.0 / 60.0, &building).unwrap();
        }
        let moved = debris
            .positions()
            .iter()
            .zip(&before)
            .filter(|(a, b)| a.distance(**b) > 1.0)
            .count();
        assert!(moved >= 7, "only {moved} of 9 scattered");
    }

    #[test]
    fn a_resting_pile_stays_put_with_nobody_near() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        let mut cues = Vec::new();
        for layer in 0..4 {
            for x in 0..3 {
                for z in 0..2 {
                    let id = cues.len() as u64 + 1;
                    cues.push(lying(
                        id,
                        [x as f32 * 1.02, 0.3 + layer as f32 * 0.6, z as f32 * 1.02],
                    ));
                }
            }
        }
        debris.cues(&cues, &building).unwrap();
        run(&mut debris, &building, 0.5);
        let settled = debris.positions();
        // A player far away takes no part.
        debris.push(&[player_at(9, Vec3::new(30.0, 0.0, 0.0))]);
        assert!(debris.pushers.is_empty());
        run(&mut debris, &building, 2.0);
        for (now, then) in debris.positions().iter().zip(&settled) {
            assert!(now.distance(*then) < 0.05, "crept from {then} to {now}");
        }
    }

    #[test]
    fn nearby_edits_leave_unaffected_rubble_asleep_but_removed_support_drops_it() {
        let (mut building, mut world) = building(&[(100, [0., 2.3, 0.]), (101, [6., 0.3, 0.])]);
        let mut debris = BrickDebris::new();
        debris
            .cues(
                &[lying(1, [0., 2.9, 0.]), lying(2, [6., 0.9, 0.])],
                &building,
            )
            .unwrap();
        run(&mut debris, &building, 1.);
        let handles: Vec<_> = debris.bodies.values().map(|b| b.handle).collect();
        let before = debris.positions();
        for h in &handles {
            debris.world.bodies[*h].sleep();
        }
        // Both supports are inside the loaded surroundings. A paint update
        // changes the query generation without changing either collider.
        world.bricks.get_mut(&100).unwrap().color ^= 1;
        building.sync_world(&world).unwrap();
        debris.advance(1. / 60., &building).unwrap();
        assert!(
            handles
                .iter()
                .all(|h| debris.world.bodies[*h].is_sleeping()),
            "paint must not wake a settled pile"
        );
        assert_eq!(before, debris.positions());

        world.bricks.remove(&100);
        building.sync_world(&world).unwrap();
        run(&mut debris, &building, 0.4);
        assert!(
            debris.positions()[0].y < before[0].y - 0.5,
            "removing the actual support must wake and drop its rubble"
        );
        assert!(
            debris.world.bodies[handles[1]].is_sleeping(),
            "removing a separate support must not wake unrelated rubble"
        );
        assert_eq!(before[1], debris.positions()[1]);

        // Inserting a new brick overlapping a sleeper must still displace it.
        world.bricks.insert(
            102,
            bri_world::Brick::new(ContentRef::Resolved("brick".into()), [6., 0.9, 0.], 1),
        );
        building.sync_world(&world).unwrap();
        run(&mut debris, &building, 0.25);
        assert!(
            debris.positions()[1].distance(before[1]) > 0.05,
            "new solid geometry must reach sleeping rubble too"
        );
    }

    #[test]
    fn shots_and_blasts_push_debris_and_fly_on() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris
            .cues(
                &[lying(1, [0.0, 0.3, -5.0]), lying(2, [4.0, 0.3, 0.0])],
                &building,
            )
            .unwrap();
        run(&mut debris, &building, 0.5);
        let velocity = Vec3::new(0.0, 0.0, -100.0);
        for frame in 0..10 {
            let shot = Shot {
                id: 7,
                position: Vec3::new(0.0, 0.3, -1.0) + velocity * (frame as f32 / 60.0),
                velocity,
            };
            debris.shots(&[shot]);
            debris.advance(1.0 / 60.0, &building).unwrap();
        }
        assert_eq!(debris.diagnostics.projectile_hits, 1, "once per brick");
        run(&mut debris, &building, 0.5);
        assert!(debris.positions()[0].z < -5.2, "{}", debris.positions()[0]);
        // A later blast shoves debris already lying around it.
        debris
            .cues(
                &[kill(3, 3, [3.0, 0.3, 0.0], [3.0, 0.3, 0.0], 30.0, 4.0)],
                &building,
            )
            .unwrap();
        run(&mut debris, &building, 0.5);
        assert!(debris.positions()[1].x > 5.0, "{}", debris.positions()[1]);
    }

    #[test]
    fn mass_kills_stay_bounded_and_cheap() {
        let (building, _) = building(&[]);
        let cues: Vec<_> = (0..500u64)
            .map(|i| {
                let p = [
                    (i % 20) as f32,
                    0.3 + (i / 100) as f32 * 0.6,
                    -(((i / 20) % 5) as f32),
                ];
                kill(i + 1, i + 1, p, [10.0, 0.0, -2.0], 50.0, 5.0)
            })
            .collect();
        let mut debris = BrickDebris::new();
        debris.set_limit(128);
        debris.cues(&cues, &building).unwrap();
        assert_eq!(debris.len(), 128);
        assert_eq!(debris.diagnostics.evicted, 500 - 128);
        run(&mut debris, &building, 1.0);
        // A crowd around the blast: only the nearest few dozen push.
        let crowd: Vec<_> = (0..64)
            .map(|i| {
                player_at(
                    i + 1,
                    Vec3::new((i % 8) as f32 * 2.0, 0.0, -((i / 8) as f32)),
                )
            })
            .collect();
        for _ in 0..60 {
            debris.push(&crowd);
            debris.advance(1.0 / 60.0, &building).unwrap();
            assert!(debris.pushers.len() <= crate::local_physics::MAX_PUSHERS);
        }
        // A long hitch drops debris time instead of spiralling.
        debris.advance(5.0, &building).unwrap();
        assert!(debris.diagnostics.dropped_steps > 0);
        assert!(debris.positions().iter().all(|p| p.is_finite()));
    }

    /// A rocket landing on the brick itself: `kill` with the blow on it.
    fn hit(id: u64, brick: BrickId, at: [f32; 3], origin: [f32; 3]) -> Cue {
        let mut cue = kill(id, brick, at, origin, 30.0, 0.02);
        if let CueKind::BrickKill { death, .. } = &mut cue.kind {
            *death = BrickDeath::Hit;
        }
        cue
    }

    fn mass(debris: &BrickDebris) -> f32 {
        debris
            .bodies
            .values()
            .map(|b| debris.world.bodies[b.handle].mass())
            .sum()
    }

    #[test]
    fn a_struck_brick_cracks_into_shards_that_weigh_what_it_did() {
        let (building, _) = building(&[]);
        let mut whole = BrickDebris::new();
        whole
            .cues(
                &[kill(1, 1, [0.0, 0.3, 0.0], [0.2, 0.6, 0.1], 30.0, 0.02)],
                &building,
            )
            .unwrap();
        let mut cracked = BrickDebris::new();
        cracked
            .cues(&[hit(4, 1, [0.0, 0.3, 0.0], [0.2, 0.6, 0.1])], &building)
            .unwrap();
        assert_eq!(whole.len(), 1, "a blast beside it throws it whole");
        // A 2x2 brick cracks once each way.
        assert_eq!(cracked.len(), 4);
        assert_eq!(
            cracked
                .bodies
                .values()
                .filter(|b| b.attachment.is_some())
                .count(),
            1,
            "one shard carries the original attachments"
        );
        assert_eq!(cracked.attachment_frames(|_| true).len(), 1);
        let carrier = cracked
            .bodies
            .values()
            .find(|b| b.attachment.is_some())
            .unwrap();
        let cut = carrier.look.shard.as_ref().unwrap();
        let geometry = shards(
            building.definition_half_extents("brick").unwrap(),
            &cut.cracks,
        )
        .into_iter()
        .find(|s| s.index == cut.index)
        .unwrap();
        let points = geometry
            .hull
            .iter()
            .map(|p| Vector::from_array(p.to_array()))
            .collect::<Vec<_>>();
        let shape = SharedShape::convex_hull(&points).unwrap();
        let anchor = carrier
            .attachment
            .unwrap()
            .transform_point3(Vec3::new(0.0, 0.3, 0.0));
        assert!(
            shape.contains_point(&Pose::IDENTITY, Vector::from_array(anchor.to_array())),
            "the chosen carrier must actually contain the original source point"
        );
        assert!(
            cracked.attachment_frames(|_| true)[&1]
                .delta
                .abs_diff_eq(Mat4::IDENTITY, 1e-5)
        );
        assert!((mass(&cracked) - mass(&whole)).abs() < mass(&whole) * 0.01);
        let looks: BTreeSet<_> = cracked
            .bodies
            .values()
            .map(|b| b.look.shard.as_ref().map(|s| s.index))
            .collect();
        assert_eq!(looks.len(), 4, "each shard wears its own model");
        // They fly apart from where it was struck, and every client sees
        // the same pieces go the same way.
        let mut again = BrickDebris::new();
        again
            .cues(&[hit(4, 1, [0.0, 0.3, 0.0], [0.2, 0.6, 0.1])], &building)
            .unwrap();
        run(&mut cracked, &building, 0.5);
        let parent = cracked
            .bodies
            .values()
            .find(|b| b.attachment.is_some())
            .unwrap();
        let center = Vec3::from_array(cracked.world.bodies[parent.handle].translation().to_array());
        let source = cracked.attachment_frames(|_| true)[&1]
            .delta
            .transform_point3(Vec3::new(0.0, 0.3, 0.0));
        assert!(
            source.distance(center) > 0.1,
            "retain the original source offset; do not snap to a shard centre"
        );
        run(&mut again, &building, 0.5);
        assert_eq!(cracked.positions(), again.positions());
        let spread = cracked.positions();
        for (i, a) in spread.iter().enumerate() {
            for b in &spread[i + 1..] {
                assert!(a.distance(*b) > 0.3, "shards stuck together: {a} {b}");
            }
        }
    }

    #[test]
    fn shards_live_within_the_physics_quality_limit() {
        let (building, _) = building(&[]);
        // No room for its shards: it flies whole, as before.
        let mut debris = BrickDebris::new();
        debris.set_limit(3);
        debris
            .cues(&[hit(4, 1, [0.0, 0.3, 0.0], [0.0, 0.6, 0.0])], &building)
            .unwrap();
        assert_eq!(debris.len(), 1);
        // Room for one cracked brick: the next one's shards replace it.
        let mut debris = BrickDebris::new();
        debris.set_limit(4);
        let hits = [
            hit(4, 1, [0.0, 0.3, 0.0], [0.0, 0.6, 0.0]),
            hit(6, 2, [3.0, 0.3, 0.0], [3.0, 0.6, 0.0]),
        ];
        debris.cues(&hits, &building).unwrap();
        assert_eq!(debris.len(), 4);
        assert_eq!(debris.diagnostics.evicted, 4);
        assert!(debris.bodies.keys().all(|(cue, _)| *cue == 6));
        // Physics Quality Off: nothing at all.
        let mut debris = BrickDebris::new();
        debris.set_limit(0);
        debris
            .cues(&[hit(1, 1, [0.0, 0.3, 0.0], [0.0, 0.6, 0.0])], &building)
            .unwrap();
        assert!(debris.is_empty());
    }

    #[test]
    fn a_shard_look_builds_its_own_piece_of_the_brick() {
        let mesh = crate::brick_shards::tests::box_mesh("mesh/box", 2, 4, 3);
        let meshes = BTreeMap::from([("definition/box".to_owned(), mesh.clone())]);
        let materials = crate::materials::BrickMaterials::in_memory();
        let palette = BrickPalette::new(&materials).unwrap();
        let colors = [[0.9, 0.2, 0.1, 1.0]];
        let whole = Look {
            definition: "definition/box".into(),
            color: 0,
            color_effect: 0,
            shape_effect: 0,
            print: None,
            shard: None,
        };
        let full = look_scene(&whole, &meshes, &palette, &materials, &colors)
            .unwrap()
            .unwrap();
        let mut rng = Seeded::new(7);
        let found = cracks(&mesh, Vec3::new(0.1, 0.0, 0.2), || rng.signed());
        let pieces = shards(mesh.half_size(), &found);
        assert_eq!(pieces.len(), 4);
        for shard in &pieces {
            let look = Look {
                shard: Some(ShardLook {
                    cue: 9,
                    index: shard.index,
                    cracks: found.clone(),
                }),
                ..whole.clone()
            };
            let piece = look_scene(&look, &meshes, &palette, &materials, &colors)
                .unwrap()
                .unwrap();
            assert!(piece.images.is_empty(), "shards share the brick palette");
            assert_eq!(piece.materials, full.materials);
            let reach = piece
                .vertices
                .iter()
                .map(|v| Vec3::from(v.position).length())
                .fold(0.0, f32::max);
            assert!(
                reach < mesh.half_size().length(),
                "a shard bigger than its brick"
            );
        }
    }

    #[test]
    fn debris_expires_on_frame_time_even_when_slow_frames_drop_steps() {
        let (building, _) = building(&[]);
        let cues = blast(24, 1, 4.0);
        let mut debris = BrickDebris::new();
        debris.cues(&cues, &building).unwrap();
        assert!(!debris.is_empty());
        // A slow machine: 5 frames a second, each over the step budget.
        let frame = 0.2;
        let mut elapsed = 0.0;
        while elapsed < SOLID_SECONDS + FADE_SECONDS + frame {
            debris.advance(frame, &building).unwrap();
            elapsed += frame;
        }
        assert!(debris.diagnostics.dropped_steps > 0);
        assert_eq!(debris.len(), 0, "debris outlived its {elapsed} s");
    }

    fn blast(n: u64, first: u64, radius: f32) -> Vec<Cue> {
        (0..n)
            .map(|i| {
                let p = [
                    (i % 10) as f32 * 1.05,
                    0.3 + (i / 100) as f32 * 0.6,
                    -((i / 10 % 10) as f32),
                ];
                kill(first + i, first + i, p, [4.5, 0.0, -4.5], 40.0, radius)
            })
            .collect()
    }

    #[test]
    fn the_player_picks_the_limit_and_off_leaves_no_debris() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        assert_eq!(debris.limit(), DEFAULT_LIMIT);
        debris.cues(&blast(300, 1, 8.0), &building).unwrap();
        assert_eq!(debris.len(), 300);
        // Lowering the limit mid-blast removes the oldest bodies now.
        debris.set_limit(100);
        assert_eq!(debris.len(), 100);
        assert_eq!(debris.diagnostics.evicted, 200);
        // Off: bricks still die (and stay hidden), with nothing thrown.
        debris.set_limit(0);
        assert!(debris.is_empty());
        let kills = blast(50, 1000, 8.0);
        assert_eq!(debris.cues(&kills, &building).unwrap(), 0);
        assert!(debris.is_empty() && debris.is_dead(1000));
        assert_eq!(debris.diagnostics.skipped, 50);
        // The limit survives a disconnect.
        debris.clear();
        assert_eq!(debris.limit(), 0);
        debris.set_limit(usize::MAX);
        assert_eq!(debris.limit(), MAX_LIMIT);
    }

    /// Physics Quality alone decides how many bricks fly: a Mini-Nuke's
    /// worth at Best all tumble, however long the frames get, and only the
    /// limit makes the oldest go (Max, 2026-10-04: a little lag over less
    /// destruction).
    #[test]
    fn the_physics_quality_limit_alone_decides_how_many_bricks_fly() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris.set_limit(2048);
        debris.cues(&blast(1500, 1, 8.0), &building).unwrap();
        assert_eq!(debris.len(), 1500);
        for _ in 0..30 {
            debris.advance(1.0 / 60.0, &building).unwrap();
        }
        assert_eq!(debris.len(), 1500);
        debris.cues(&blast(1000, 5000, 8.0), &building).unwrap();
        assert_eq!(debris.len(), 2048);
        assert_eq!(debris.diagnostics.evicted, 452);
        // The newest blast's bricks are all there; the oldest made way.
        assert!(debris.bodies.contains_key(&(5999, 0)) && !debris.bodies.contains_key(&(1, 0)));
    }

    #[test]
    fn an_ordinary_blast_starts_moving_its_material_promptly() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris.set_limit(2048);
        debris.cues(&blast(64, 1, 8.0), &building).unwrap();
        let initial: BTreeMap<_, _> = debris
            .bodies
            .iter()
            .map(|(key, body)| (*key, debris.world.bodies[body.handle].translation()))
            .collect();
        for _ in 0..6 {
            debris.advance(1. / 60., &building).unwrap();
        }
        let moved = debris
            .bodies
            .iter()
            .filter(|(key, body)| {
                (debris.world.bodies[body.handle].translation() - initial[key]).length() > 0.05
            })
            .count();
        eprintln!(
            "blast members moving after 100ms: {moved}/{}",
            initial.len()
        );
        assert!(
            moved >= 56,
            "blast material stayed frozen: {moved}/{} moved after 100ms",
            initial.len()
        );
    }

    #[test]
    fn blast_response_scales_with_shared_surroundings_instead_of_freezing_material() {
        let mut failures = Vec::new();
        for (count, dense) in [(64, true), (512, false), (2048, false)] {
            let mut nearby = Vec::new();
            if dense {
                for x in 0..8 {
                    for y in 0..10 {
                        for z in 2..8 {
                            nearby.push((
                                10000 + nearby.len() as u64,
                                [x as f32, 0.3 + y as f32 * 0.6, z as f32],
                            ));
                        }
                    }
                }
            }
            let (building, _) = building(&nearby);
            let mut debris = BrickDebris::new();
            debris.set_limit(2048);
            debris.cues(&blast(count, 1, 8.), &building).unwrap();
            let initial: Vec<_> = debris
                .bodies
                .values()
                .map(|body| (body.handle, debris.world.bodies[body.handle].translation()))
                .collect();
            let mut early = 0;
            let mut response_ms = None;
            let mut previous: Vec<_> = initial.iter().map(|(_, p)| *p).collect();
            let mut path = 0.;
            let mut max_paused = 0;
            for frame in 1..=30 {
                debris.advance(1. / 60., &building).unwrap();
                for (i, (h, _)) in initial.iter().enumerate() {
                    let at = debris.world.bodies[*h].translation();
                    path += at.distance(previous[i]);
                    previous[i] = at;
                }
                let paused = initial
                    .iter()
                    .filter(|(h, _)| !debris.world.bodies[*h].is_enabled())
                    .count();
                if frame >= 6 {
                    max_paused = max_paused.max(paused);
                }
                let moving = initial
                    .iter()
                    .filter(|(h, p)| (debris.world.bodies[*h].translation() - *p).length() > 0.05)
                    .count();
                if response_ms.is_none() && moving * 10 >= initial.len() * 9 {
                    response_ms = Some(frame * 1000 / 60);
                }
                if frame == 6 {
                    early = moving;
                }
                if [6, 15, 30].contains(&frame) {
                    eprintln!(
                        "blast {count}, dense={dense}, {}ms: {moving} displaced, {paused} waiting for collision",
                        frame * 1000 / 60
                    );
                }
            }
            eprintln!("blast {count}: 90% response {response_ms:?}ms");
            eprintln!(
                "blast {count}: mean path over500ms {:.3} units, peak paused after100ms {max_paused}",
                path / count as f32
            );
            assert!(
                path / count as f32 > 0.5,
                "only a weak roll, not a blast throw"
            );
            assert!(
                max_paused * 10 <= count as usize,
                "physics kept stalling after starting"
            );
            if early * 10 < initial.len() * 9 {
                failures.push((count, early));
            }
        }
        assert!(
            failures.is_empty(),
            "material frozen after100ms: {failures:?}"
        );
    }

    #[test]
    fn stress_continuous_world_edits_with_best_quality_rubble() {
        use std::time::{Duration, Instant};
        for (iterations, dt) in [(4, 1. / 60.), (2, 1. / 60.), (4, 1. / 30.), (2, 1. / 30.)] {
            let dt: f32 = dt;
            let frames = (6. / dt).round() as usize;
            let (mut building, mut world) = building(&[(100000, [4., 0.3, 4.])]);
            let mut debris = BrickDebris::new();
            debris.world.integration_parameters.num_solver_iterations = iterations;
            debris.set_limit(2048);
            debris.cues(&blast(2048, 1, 8.), &building).unwrap();
            let mut totals = BTreeMap::<&str, Duration>::new();
            let mut simulation_frames = Vec::with_capacity(frames);
            let mut worst = Duration::ZERO;
            let mut awake = 0;
            for frame in 0..frames {
                if frame % (0.1 / dt).round() as usize == 0 {
                    world.bricks.get_mut(&100000).unwrap().color ^= 1;
                    building
                        .sync_world_changes(
                            &world,
                            Some(&crate::network::WorldChanges {
                                bricks: [100000].into(),
                                palette: false,
                            }),
                        )
                        .unwrap();
                }
                let start = Instant::now();
                debris.advance(dt, &building).unwrap();
                let elapsed = start.elapsed();
                worst = worst.max(elapsed);
                let trace = crate::frame_trace::finish(elapsed, false);
                for span in trace.spans {
                    if span.name == "debris simulation" {
                        simulation_frames.push(span.time);
                    }
                    *totals.entry(span.name).or_default() += span.time;
                }
                if frame >= frames * 2 / 3 {
                    awake += debris.work().awake;
                }
                assert_eq!(
                    debris.len(),
                    2048,
                    "no material may disappear to reduce cost"
                );
            }
            eprintln!(
                "continuous rubble: iterations={iterations}, dt={dt:.4}, worst={:.3}ms, average late awake={:.1}",
                worst.as_secs_f64() * 1000.,
                awake as f64 / (frames - frames * 2 / 3) as f64
            );
            for (phase, elapsed) in totals {
                eprintln!(
                    "{phase}: {:.3}ms/frame",
                    elapsed.as_secs_f64() * 1000. / frames as f64
                );
            }
            simulation_frames.sort_unstable();
            eprintln!(
                "simulation percentiles: p50={:.3}ms p95={:.3}ms p99={:.3}ms",
                simulation_frames[simulation_frames.len() / 2].as_secs_f64() * 1000.,
                simulation_frames[simulation_frames.len() * 95 / 100].as_secs_f64() * 1000.,
                simulation_frames[simulation_frames.len() * 99 / 100].as_secs_f64() * 1000.,
            );
            for at in debris.positions() {
                assert!(at.is_finite(), "unstable debris pose");
                if at.x.abs() < 49. && at.z.abs() < 49. {
                    assert!(at.y >= -0.05, "debris fell through the floor: {at}");
                }
            }
        }
    }

    #[test]
    fn bodies_removed_early_fade_out_instead_of_popping() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris.set_limit(100);
        debris.cues(&blast(100, 1, 8.0), &building).unwrap();
        // Killed and pushed out in the same batch: never drawn, just gone.
        debris.cues(&blast(20, 1000, 8.0), &building).unwrap();
        assert_eq!((debris.len(), debris.ghosts()), (100, 0));
        run(&mut debris, &building, 0.1);
        // Seen bodies over the limit fade where they were heading.
        debris.cues(&blast(30, 2000, 8.0), &building).unwrap();
        assert_eq!((debris.len(), debris.ghosts()), (100, 30));
        assert_eq!(debris.instances().count(), 130);
        debris.advance(GHOST_SECONDS / 2.0, &building).unwrap();
        let ghost = debris.instances().last().unwrap().1.tint[3];
        assert!(ghost > 0.3 && ghost < 0.7, "half faded: {ghost}");
        debris.advance(GHOST_SECONDS, &building).unwrap();
        assert_eq!(debris.ghosts(), 0);
    }

    #[test]
    fn one_blast_shoves_older_debris_once_not_once_per_brick() {
        let (building, _) = building(&[]);
        let mut debris = BrickDebris::new();
        debris
            .cues(&[lying(1, [3.0, 0.3, 0.0])], &building)
            .unwrap();
        run(&mut debris, &building, 0.5);
        // 40 bricks killed by one weak blast next to the lying brick.
        let cues: Vec<_> = (0..40)
            .map(|i| {
                kill(
                    10 + i,
                    10 + i,
                    [-(i as f32), 0.3, 5.0],
                    [2.0, 0.3, 0.0],
                    4.0,
                    4.0,
                )
            })
            .collect();
        debris.cues(&cues, &building).unwrap();
        let rb = &debris.world.bodies[debris.bodies[&(1, 0)].handle];
        let speed = Vec3::from_array(rb.linvel().to_array()).length();
        // 4 force * 0.5 * falloff 0.75: one shove, not forty.
        assert!(speed < 2.0, "shoved {speed} units/s");
        assert!(speed > 1.0, "not shoved: {speed}");
    }

    #[test]
    fn debris_looks_upload_geometry_only_against_the_brick_palette() {
        // Each new look once built its own scene with every brick texture,
        // mipmapped on the CPU and uploaded on the frame the bricks died: a
        // dozen bricks hitched ~50 ms, a full 128 ~300 ms. Looks now index
        // the shared palette the chunks use, so none carries an image.
        let meshes = crate::world_chunks::tests::meshes();
        let materials = crate::materials::BrickMaterials::in_memory();
        let palette = BrickPalette::new(&materials).unwrap();
        let colors = [[0.9, 0.2, 0.1, 1.0], [0.2, 0.4, 0.8, 0.5]];
        let plain = Look {
            definition: "definition/a".into(),
            color: 0,
            color_effect: 0,
            shape_effect: 0,
            print: None,
            shard: None,
        };
        let looks = [
            plain.clone(),
            Look {
                color: 1,
                ..plain.clone()
            },
            Look {
                print: Some(ContentRef::Resolved("print/print_letters_default/a".into())),
                ..plain.clone()
            },
            Look {
                color_effect: 1,
                shape_effect: 1,
                ..plain.clone()
            },
        ];
        for look in &looks {
            let data = look_scene(look, &meshes, &palette, &materials, &colors)
                .unwrap()
                .unwrap();
            assert!(data.images.is_empty(), "{look:?} uploads textures");
            assert_eq!(data.materials, palette.scene.materials);
            // The same geometry the standalone scene drew.
            let mut brick =
                bri_world::Brick::new(ContentRef::Resolved(look.definition.clone()), [0.0; 3], 0);
            brick.color = look.color;
            brick.color_effect = look.color_effect;
            brick.shape_effect = look.shape_effect;
            brick.print = look.print.clone();
            let standalone = crate::world_scene::build_world_scene_materials(
                &PublicWorld {
                    name: "Look".into(),
                    map_id: "look".into(),
                    palette: colors.to_vec(),
                    bricks: bri_world::Bricks::unit(0, brick),
                },
                &meshes,
                1000,
                Some(&materials),
            )
            .unwrap();
            assert!(!standalone.images.is_empty());
            assert_eq!(
                format!("{:?}", data.vertices),
                format!("{:?}", standalone.vertices)
            );
            assert_eq!(data.indices, standalone.indices);
        }
    }
}
