//! Where a player body can walk, and paths across it, for bots.
//!
//! The ground is sampled on demand on a half-unit grid (one brick stud),
//! only where a bot's search reaches, from the world's fixed collision:
//! bricks' chunk colliders, the map and terrain. Moving bodies (players,
//! vehicles, items) are left out; a bot that walks into one is stuck for a
//! moment and plans again. Each sample remembers the floor it found. When
//! bricks change, `Nav::invalidate` forgets only the samples their boxes
//! touch, so a busy build server keeps almost all of its grid.
//!
//! A search runs a bounded number of new samples per call and resumes on
//! the next, so a long path never stalls a tick: bots spend at most
//! [`SAMPLES_PER_TICK`] new samples and [`EXPANSIONS_PER_TICK`] node
//! expansions between them each tick.
//!
//! A gap a body only fits crouched (a crawlspace) is walkable too: its
//! waypoints say to crouch, and its cells cost more, so a path crawls only
//! where walking upright is the long way round.
//!
//! The openings of linked bricks (portals) are links in the grid: a step
//! whose body middle goes in through one, as the motor carries a body, leads
//! to the cell it comes out at by the partner, so paths lead through portals
//! wherever walking through one is the way.
//!
//! The grid is the bot route planner's graph (`docs/architecture/bots.md`,
//! Routes): besides walking, a floor under water deep enough to float the
//! body is a swim cell, and a body with jets ([`crate::route::Jets`]) may
//! fly from any cell with open sky to the goal's floor. Each waypoint says
//! which of those legs it belongs to ([`Mode`]); [`crate::route`] costs them
//! from the body's tuning and turns each leg into controls.

use crate::route::Costs;
use bri_content::passage::Passages;
use bri_content::water::Water;
use glam::Vec3;
use rapier3d::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap};
use std::ops::RangeInclusive;

/// Grid spacing, in world units: one brick stud.
pub const CELL: f32 = 0.5;
/// A seeded search's most a stretch of way seems slower than it is
/// ([`Search::veer`]), and the size (in cells) of a patch that seems alike.
const VEER: f32 = 0.6;
const VEER_CELLS: i32 = 12;
/// Maximum live failed moves across all directed edges and floors of a grid.
const MAX_AVOIDED: usize = 4096;
/// Farthest (cells) a jet leg's landing moves off a goal someone stands on.
const LANDING_RING: i32 = 4;
/// Horizontal distance within which a grid node completes its search.
pub(crate) const ARRIVAL_RADIUS: f32 = CELL * 1.5;
/// A standing goal can be authored above or below its walkable floor.
pub(crate) const ARRIVAL_HEIGHT: f32 = 2.0;
/// New ground samples all bots together may take in one tick.
pub const SAMPLES_PER_TICK: u32 = 96;
/// Bots the per-tick budgets below serve; more bots bring a budget each
/// group of this many ([`Nav::begin_tick_for`]).
pub const BOTS_PER_BUDGET: usize = 16;
/// Nodes all searches together expand in one tick, remembered ground or not.
pub const EXPANSIONS_PER_TICK: u32 = 384;
/// New leap arcs all searches together sweep in one tick, each a handful
/// of shape casts ([`Ground::sweep_arc`]).
pub const ARCS_PER_TICK: u32 = 24;
/// Nodes one search expands before it settles for the closest it reached.
pub const MAX_EXPANSIONS: u32 = 6000;
/// Remembered samples before the whole cache starts over.
const MAX_SAMPLES: usize = 1 << 18;
/// How far over a body's step a rise still counts as a step: a floor found
/// by a ray can sit a hair above the brick top it stands for.
const STEP_SLACK: f32 = 0.05;
/// How far under the crouched step measured in open air a crawlspace floor
/// must be to be walked up: the measure has no roof over the lip, and at the
/// limit the motor under one does not climb it (a bot pressed against it
/// until its stall judge hopped). Higher floors are jumped onto.
const CRAWL_MARGIN: f32 = 0.1;
/// Height quantum of a sample's source hint.
pub(crate) const HINT_BAND: f32 = 0.25;

/// What the grid is sampled for: a standing player body and what its motor
/// can climb, jump and drop.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub width: f32,
    pub height: f32,
    /// Height crouched: what fits through a crawlspace.
    pub crouch_height: f32,
    /// Highest ledge it walks up without jumping.
    pub step: f32,
    /// Highest ledge a jump lands it on.
    pub jump: f32,
    /// Highest crawlspace floor a jump then a crouch in the air gets it into.
    pub crawl_jump: f32,
    /// Highest crawlspace floor it walks up into crouched, without a jump.
    pub crawl_step: f32,
    /// Deepest drop it walks off.
    pub drop: f32,
    /// Cosine of the steepest floor it stands on.
    pub floor_cos: f32,
    /// Full footprint for a chassis; pedestrians retain grid alignment slack.
    pub conservative: bool,
    /// Lower hull clearance above the support plane (wheels are not walls).
    pub bottom: f32,
    /// Floats and swims in deep water (a player body); a chassis does not.
    pub swims: bool,
    /// Takes hold of ladders (climb volumes) and climbs them.
    pub climbs: bool,
    /// How long its moves take: every move costs the seconds its own
    /// speeds, jump and gravity take ([`Search`]).
    pub motion: crate::route::Motion,
    /// Its jumps across open air, as its motor was measured to make them.
    pub leaps: std::sync::Arc<crate::reach::Leaps>,
}
impl Body {
    pub fn of(tuning: &bri_motor::player::PlayerTuning, scale: f32) -> Self {
        let reach = if scale == 1.0 {
            crate::reach::Reach::of(tuning)
        } else {
            crate::reach::Reach::of(&tuning.clone().scaled(scale))
        };
        Self {
            width: tuning.width * scale,
            height: tuning.stand_height * scale,
            crouch_height: tuning.crouch_height * scale,
            step: tuning.step_height,
            // As high as its own motor was measured to jump on.
            jump: reach.ledge.max(tuning.step_height),
            crawl_jump: reach.crawl_ledge.max(tuning.step_height),
            crawl_step: reach.crawl_step,
            // The deepest drop it lands from unhurt, when its body has a fall
            // law (the landing speed of the fall stays under the harm
            // threshold); one that takes no harm walks off four.
            drop: tuning.fall.map_or(4.0, |fall| {
                let safe = (fall.threshold * scale).powi(2) / (2.0 * tuning.gravity.max(1.0));
                (safe * 0.95).max(4.0)
            }),
            floor_cos: tuning.slope_degrees.to_radians().cos(),
            conservative: false,
            bottom: 0.0,
            swims: true,
            climbs: tuning.climb.is_some(),
            motion: crate::route::Motion::of(tuning),
            leaps: reach.leaps.clone(),
        }
    }
    /// Seconds a body walking `across` on a floor it stands on (crouched:
    /// `crawl`) takes.
    fn walk_seconds(&self, across: f32, crawl: bool) -> f32 {
        let speed = if crawl {
            self.motion.crouch_forward
        } else {
            self.motion.forward
        };
        across / speed.max(f32::EPSILON)
    }
    /// Seconds of walking a distance is: what the search counts in.
    fn seconds(&self, distance: f32) -> f32 {
        self.walk_seconds(distance, false)
    }
    /// The motor-width box above the bottom half step, which the motor steps
    /// over. Grid alignment is handled by `Ground::place` moving the sampled
    /// position within its cell; it cannot shrink the body through a wall.
    fn clearance(&self, crouched: bool) -> (f32, f32, f32) {
        let height = if crouched {
            self.crouch_height
        } else {
            self.height
        };
        let half_width = self.width * 0.5;
        // A chassis spans both sides while its wheels cross a low step.
        // Sampling the lower floor must not treat the old support top as a
        // wall through the back half of its footprint. Admit the same step
        // height as `edge`; posed driving sweeps still check the real hull.
        // Pedestrians keep their existing clearance and crawl semantics.
        let lift = (if self.conservative {
            self.step + STEP_SLACK
        } else {
            self.step * 0.5
        })
        .min(height * 0.3)
        .max(self.bottom)
        .min(height - 0.01);
        (half_width, lift, height - lift)
    }
}

/// The fixed world the grid is sampled from.
pub struct Ground<'a> {
    pub physics: &'a PhysicsWorld,
    /// Exact terrain ray (origin, normalized direction, reach) giving the
    /// distance and normal, when the map has terrain.
    pub terrain: &'a dyn Fn(Vec3, Vec3, f32) -> Option<(f32, Vec3)>,
    /// The openings bodies pass through.
    pub passages: &'a Passages,
    /// Liquid volumes (map water and water bricks): deep water is swum.
    pub waters: &'a [Water],
    /// Boxes (min, max) of the moving bodies about (players): the grid
    /// leaves them out, but nobody takes off into one, and a pulled
    /// straight walk ([`pull`]) does not cut past one where the grid's own
    /// route keeps its lane.
    pub bodies: &'a [(Vec3, Vec3)],
    /// Each body's velocity, in `bodies`' order (none: all standing): a
    /// pulled walk also keeps clear of where one is going ([`MOTION_AHEAD`]).
    pub motions: &'a [Vec3],
    /// Whether a fixed collider is solid to the route search: one that is
    /// not (a door a body opens as it comes to it) is walked through, and
    /// a body that finds it shut opens it ([`all_solid`] where none is
    /// such).
    pub solid: &'a dyn Fn(ColliderHandle, &Collider) -> bool,
}
/// Every fixed collider is solid.
pub fn all_solid(_: ColliderHandle, _: &Collider) -> bool {
    true
}
/// How far ahead (seconds) a moving body's path counts as taken for a
/// pulled walk ([`Ground::crowds`]): two walkers heading into each other
/// keep their grid lanes instead of both cutting onto one line.
pub const MOTION_AHEAD: f32 = 1.0;
/// Share of a standing body under water from which it floats: the walk
/// grid's floor there is out of reach of its feet, and it swims.
const FLOATS: f32 = 0.6;
impl<'a> Ground<'a> {
    fn filter(&self) -> QueryFilter<'a> {
        QueryFilter {
            predicate: Some(self.solid),
            ..QueryFilter::only_fixed().exclude_sensors()
        }
    }
    /// The surface of water that floats a body standing at `feet`, if any.
    pub fn floats(&self, body: &Body, feet: Vec3) -> Option<f32> {
        self.waters
            .iter()
            .filter(|w| w.coverage(feet.to_array(), body.height) >= FLOATS)
            .map(|w| w.max[1])
            .reduce(f32::max)
    }
    /// Whether a body at `feet` is in any water at all.
    fn wet(&self, body: &Body, feet: Vec3) -> bool {
        self.waters
            .iter()
            .any(|w| w.coverage(feet.to_array(), body.height) > 0.0)
    }
    /// Whether the standing body sweeps from `from` to `to` (feet) touching
    /// no fixed collision: a flight's climb, crossing or descent.
    pub fn sweep(&self, body: &Body, from: Vec3, to: Vec3) -> bool {
        let (half_width, _, _) = body.clearance(false);
        self.sweep_box(half_width, body.height, from, to)
    }
    /// Whether the standing body jumping from `from` comes down at `to`
    /// touching no fixed collision on the way: up at its jump speed and
    /// back down under gravity; across from a standstill, speeding up
    /// evenly over the first half of the flight and slowing evenly to a
    /// stop over the second, as it steers ([`crate::route::leap`]). Swept
    /// as straight legs that stray from the arc by no more than
    /// [`ARC_SAG`].
    pub fn sweep_arc(&self, body: &Body, from: Vec3, to: Vec3) -> bool {
        // The motor scales the vertical jump impulse by its actual support
        // normal. Flat-floor reach must not promise a full-height ramp jump.
        let normal = self
            .support_contact(body, from, false, body.step + STEP_SLACK)
            .map(|(_, normal)| normal)
            .or_else(|| {
                self.ray(
                    from + Vec3::Y * (body.step + STEP_SLACK),
                    Vec3::NEG_Y,
                    2.0 * body.step + STEP_SLACK,
                )
                .map(|(_, normal)| normal)
            });
        let Some(normal) = normal else {
            return false;
        };
        let motion = crate::route::Motion {
            jump_speed: body.motion.jump_speed * normal.y,
            ..body.motion
        };
        if to.y - from.y > motion.apex() + body.step {
            return false;
        }
        let flight = motion.hop(0.0, to.y - from.y);
        let pieces = (flight * (motion.gravity / (8.0 * ARC_SAG)).sqrt())
            .ceil()
            .max(1.0) as usize;
        let at = |i: usize| {
            if i == pieces {
                return to;
            }
            let t = flight * i as f32 / pieces as f32;
            let y = from.y + motion.jump_speed * t - 0.5 * motion.gravity * t * t;
            let u = t / flight;
            let along = if u < 0.5 {
                2.0 * u * u
            } else {
                1.0 - 2.0 * (1.0 - u) * (1.0 - u)
            };
            (from + (to - from) * along).with_y(y)
        };
        (0..pieces).all(|i| self.sweep(body, at(i), at(i + 1)))
    }
    /// [`Ground::sweep`] for a box `half_width` across and `height` tall.
    pub fn sweep_box(&self, half_width: f32, height: f32, from: Vec3, to: Vec3) -> bool {
        let half = Vector::new(half_width, height * 0.5, half_width);
        let shape = Cuboid::new(half);
        let start = from + Vec3::Y * (height * 0.5 + 0.1);
        let pose = Pose::translation(start.x, start.y, start.z);
        let query = self.physics.query_pipeline_with_filter(self.filter());
        if query.intersect_shape(pose, &shape).next().is_some() {
            return false;
        }
        query
            .cast_shape(
                &pose,
                Vector::from_array((to - from).to_array()),
                &shape,
                rapier3d::parry::query::ShapeCastOptions {
                    max_time_of_impact: 1.0,
                    stop_at_penetration: true,
                    ..Default::default()
                },
            )
            .is_none()
    }
    /// Whether the full-width standing body walks straight from `from` to
    /// `to` (feet): its box sweeps clear of fixed collision a step up, and
    /// all the way along a floor it can stand on lies within a step of the
    /// line, with no water deep enough to float it. What the grid's own
    /// steps check cell by cell, along one line.
    pub fn walkable(&self, body: &Body, from: Vec3, to: Vec3) -> bool {
        let rise = to.y - from.y;
        let across = Vec3::new(to.x - from.x, 0.0, to.z - from.z).length();
        if rise.abs() > body.step || across < 1e-3 {
            return across < 1e-3 && rise.abs() <= body.step;
        }
        let (_, lift, tall) = body.clearance(false);
        let half = Vector::new(body.width * 0.5, tall * 0.5, body.width * 0.5);
        let shape = Cuboid::new(half);
        let start = from + Vec3::Y * (lift + tall * 0.5);
        let pose = Pose::translation(start.x, start.y, start.z);
        // Loose bodies (a ball, a parked vehicle) count too: the grid
        // leaves them out, so a straight line must not cut through one.
        // Only players, who move out of the way, are left out.
        let query = self.physics.query_pipeline_with_filter(QueryFilter {
            predicate: Some(self.solid),
            ..QueryFilter::exclude_kinematic().exclude_sensors()
        });
        if query.intersect_shape(pose, &shape).next().is_some()
            || query
                .cast_shape(
                    &pose,
                    Vector::from_array((to - from).to_array()),
                    &shape,
                    rapier3d::parry::query::ShapeCastOptions {
                        max_time_of_impact: 1.0,
                        stop_at_penetration: true,
                        ..Default::default()
                    },
                )
                .is_some()
        {
            return false;
        }
        let samples = (across / (CELL * 0.5)).ceil() as usize;
        (1..samples).all(|i| {
            let at = from.lerp(to, i as f32 / samples as f32);
            self.stands(body, at) && self.floats(body, at).is_none()
        })
    }
    /// Whether a floor the body can stand on lies within a step of `at`.
    fn stands(&self, body: &Body, at: Vec3) -> bool {
        let top = at + Vec3::Y * (body.step + STEP_SLACK);
        self.ray(top, Vec3::NEG_Y, body.step * 2.0 + 0.1)
            .is_some_and(|(distance, normal)| {
                (top.y - distance - at.y).abs() <= body.step && normal.y >= body.floor_cos
            })
    }
    /// A preference, not a walkability restriction: narrow ledges remain
    /// usable when they are the only route. Look beyond the body's footprint
    /// for a nearby floor within its ordinary step range.
    fn exposed(&self, body: &Body, at: Vec3) -> u8 {
        let margin = body.width * 0.5 + CELL;
        [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
            .into_iter()
            .enumerate()
            .fold(0, |mask, (i, direction)| {
                mask | if self.stands(body, at + direction * margin) {
                    0
                } else {
                    1 << i
                }
            })
    }
    fn supported_shortcut(&self, body: &Body, from: Vec3, to: Vec3) -> bool {
        let samples =
            (Vec3::new(to.x - from.x, 0.0, to.z - from.z).length() / CELL).ceil() as usize;
        (1..samples).all(|i| {
            lateral_exposure(
                self.exposed(body, from.lerp(to, i as f32 / samples as f32)),
                to - from,
            ) < f32::EPSILON
        })
    }
    /// Where the full-width body stands at a grid node's `feet`: there, or
    /// pushed sideways out of what it overlaps by no more than the half
    /// cell around its sampled position,
    /// onto a floor it stands on. `None` when it fits nowhere in that slack.
    /// So a route through a gap only just wider than the body crosses where
    /// the whole body fits, not on the cell line beside it.
    pub fn settle(&self, body: &Body, feet: Vec3, crouched: bool) -> Option<Vec3> {
        let (_, lift, tall) = body.clearance(crouched);
        self.settle_box(body, body.width * 0.5, lift, tall, feet)
    }
    /// [`Ground::settle`] for a box `half_width` across, `tall` high from
    /// `lift` over the feet.
    fn settle_box(
        &self,
        body: &Body,
        half_width: f32,
        lift: f32,
        tall: f32,
        feet: Vec3,
    ) -> Option<Vec3> {
        let shape = SharedShape::cuboid(half_width, tall * 0.5, half_width);
        let query = self.physics.query_pipeline_with_filter(self.filter());
        // Each push spends some of the half cell on each axis; when that
        // runs out, it fits nowhere near enough. Every push is at least
        // `SETTLE_GAP`, so this ends.
        let (mut at, mut spent) = (feet, Vec3::ZERO);
        loop {
            let pose = Pose::translation(at.x, at.y + lift + tall * 0.5, at.z);
            // The deepest overlap, as the way out and how far.
            let deepest = query
                .intersect_shape(pose, shape.as_ref())
                .filter_map(|(_, other)| {
                    rapier3d::parry::query::contact(
                        &pose,
                        shape.as_ref(),
                        other.position(),
                        other.shape(),
                        0.0,
                    )
                    .ok()
                    .flatten()
                })
                .map(|c| (-Vec3::from(c.normal1.to_array()), -c.dist))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((out, depth)) = deepest else {
                return self.stands(body, at).then_some(at);
            };
            let sideways = Vec3::new(out.x, 0.0, out.z);
            if sideways.length() < f32::EPSILON {
                return None;
            }
            let push = sideways.normalize() * (depth.max(0.0) / sideways.length() + SETTLE_GAP);
            spent += push.abs();
            if spent.max_element() > CELL * 0.5 {
                return None;
            }
            at += push;
        }
    }
    /// Whether a straight walk from `from` to `to` passes within reach of a
    /// moving body about (`bodies`), or of where it is going over the next
    /// [`MOTION_AHEAD`] seconds (`motions`): the body's half width plus the
    /// other's. Its own grid route is left to keep its lane there.
    pub fn crowds(&self, body: &Body, from: Vec3, to: Vec3) -> bool {
        let (_, _, tall) = body.clearance(false);
        self.bodies.iter().enumerate().any(|(i, (min, max))| {
            let centre = (*min + *max) * 0.5;
            if max.y < from.y.min(to.y) || min.y > from.y.max(to.y) + tall {
                return false;
            }
            let motion = self.motions.get(i).copied().unwrap_or(Vec3::ZERO);
            let going = centre + Vec3::new(motion.x, 0.0, motion.z) * MOTION_AHEAD;
            let reach = body.width * 0.5 + (max.x - min.x).max(max.z - min.z) * 0.5;
            segment_gap(from, to, centre, going) < reach
        })
    }
    /// How far above `origin` the underside over it is, within `reach`:
    /// `None` when there is none, or when `origin` is inside something (a
    /// wall the column rises through), which is no roof over it.
    fn ceiling(&self, origin: Vec3, reach: f32) -> Option<f32> {
        let ray = Ray::new(Vector::from_array(origin.to_array()), Vector::Y);
        let hit = self
            .physics
            .query_pipeline_with_filter(self.filter())
            .cast_ray(&ray, reach, true)
            .map(|(_, distance)| distance);
        if hit.is_some_and(|d| d <= 0.0) {
            return None;
        }
        let terrain = (self.terrain)(origin, Vec3::Y, reach).map(|(d, _)| d);
        match (hit, terrain) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
    /// Whether `at` is inside fixed collision.
    fn inside(&self, at: Vec3) -> bool {
        self.physics
            .query_pipeline_with_filter(self.filter())
            .intersect_point(Vector::from_array(at.to_array()))
            .next()
            .is_some()
    }
    /// The nearest surface along a ray and its normal.
    pub(crate) fn ray(&self, origin: Vec3, direction: Vec3, reach: f32) -> Option<(f32, Vec3)> {
        let ray = Ray::new(
            Vector::from_array(origin.to_array()),
            Vector::from_array(direction.to_array()),
        );
        let mut best = self
            .physics
            .query_pipeline_with_filter(self.filter())
            .cast_ray_and_get_normal(&ray, reach, false)
            .map(|(_, hit)| (hit.time_of_impact, Vec3::from(hit.normal.to_array())));
        if let Some((distance, normal)) = (self.terrain)(origin, direction, reach)
            && best.is_none_or(|(d, _)| distance < d)
        {
            best = Some((distance, normal));
        }
        best
    }
    /// Where in the cell centred at `centre` a body stands (or crouches)
    /// clear of fixed collision on the floor there: the centre, or else
    /// pushed out of what it overlaps by no more than half a cell each way
    /// (bounded as [`Ground::settle`] is), still over a floor it stands on.
    fn place(&self, body: &Body, centre: Vec3, crouched: bool) -> Option<Vec3> {
        if self.clear(body, centre, crouched) {
            return Some(centre);
        }
        let (half_width, lift, tall) = body.clearance(crouched);
        self.settle_box(body, half_width, lift, tall, centre)
            .filter(|at| self.clear(body, *at, crouched) && (at.y - centre.y).abs() < f32::EPSILON)
            .or_else(|| self.step_onto(body, centre, crouched))
    }
    /// An overlapping stair tread may support the front of the real body
    /// above the centre ray's floor. Find that support with a full-body down
    /// cast within the motor's measured step, rather than shrinking its width
    /// to pretend it can stand through the next riser.
    fn step_onto(&self, body: &Body, feet: Vec3, crouched: bool) -> Option<Vec3> {
        let step = if crouched { body.crawl_step } else { body.step };
        self.support_below(body, feet, crouched, step)
    }
    /// Support under any part of the motor footprint, including the last
    /// portion of a ledge after the centre ray has crossed its edge.
    fn support_below(&self, body: &Body, feet: Vec3, crouched: bool, down: f32) -> Option<Vec3> {
        self.support_contact(body, feet, crouched, down)
            .map(|(feet, _)| feet)
    }
    fn support_contact(
        &self,
        body: &Body,
        feet: Vec3,
        crouched: bool,
        down: f32,
    ) -> Option<(Vec3, Vec3)> {
        if body.conservative {
            return None;
        }
        let step = if crouched { body.crawl_step } else { body.step };
        let height = if crouched {
            body.crouch_height
        } else {
            body.height
        };
        let shape = Cuboid::new(Vector::new(
            body.width * 0.5,
            height * 0.5,
            body.width * 0.5,
        ));
        let raised = feet + Vec3::Y * step;
        let pose = Pose::translation(raised.x, raised.y + height * 0.5, raised.z);
        let query = self.physics.query_pipeline_with_filter(self.filter());
        if query.intersect_shape(pose, &shape).next().is_some() {
            return None;
        }
        let (_, hit) = query.cast_shape(
            &pose,
            -Vector::Y,
            &shape,
            rapier3d::parry::query::ShapeCastOptions {
                max_time_of_impact: down,
                stop_at_penetration: true,
                ..Default::default()
            },
        )?;
        (hit.normal1.y >= body.floor_cos).then_some((
            raised - Vec3::Y * hit.time_of_impact + Vec3::Y * SETTLE_GAP,
            Vec3::from_array(hit.normal1.to_array()),
        ))
    }
    /// Whether a body stands (or crouches) at `feet` without touching
    /// fixed collision at this exact position.
    fn clear(&self, body: &Body, feet: Vec3, crouched: bool) -> bool {
        let (half_width, lift, tall) = body.clearance(crouched);
        self.empty(feet, half_width, lift, tall)
    }
    /// Whether the full-width body stands (or crouches) at `feet` touching
    /// nothing.
    pub fn fits(&self, body: &Body, feet: Vec3, crouched: bool) -> bool {
        let (_, lift, tall) = body.clearance(crouched);
        self.empty(feet, body.width * 0.5, lift, tall)
    }
    fn empty(&self, feet: Vec3, half_width: f32, lift: f32, tall: f32) -> bool {
        let shape = SharedShape::cuboid(half_width, tall * 0.5, half_width);
        let pose = Pose::translation(feet.x, feet.y + lift + tall * 0.5, feet.z);
        self.physics
            .query_pipeline_with_filter(self.filter())
            .intersect_shape(pose, shape.as_ref())
            .next()
            .is_none()
    }
}

/// Penalize exposed sides across travel, rather than step risers directly
/// ahead or behind. Diagonal travel weighs both axes.
fn lateral_exposure(mask: u8, direction: Vec3) -> f32 {
    let d = Vec3::new(direction.x, 0.0, direction.z).normalize_or_zero();
    let x = (mask & 0b0011).count_ones() as f32;
    let z = (mask & 0b1100).count_ones() as f32;
    x * d.z.abs() + z * d.x.abs()
}

/// A grid node: a cell, the height of its floor, in tenths, and where in
/// the cell the body stands on it, in hundredths off the cell's centre.
/// A cell is a bucket, not a point: where only part of it holds the body
/// (overlapping stair treads, a ledge beside a wall), its node stands the
/// body there, and every edge, cost and waypoint uses that spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Node {
    pub x: i32,
    pub z: i32,
    pub y: i32,
    ox: i8,
    oz: i8,
}
/// The unit of a node's spot off its cell's centre.
const SPOT_UNIT: f32 = 0.01;
impl Node {
    fn at(x: i32, z: i32, feet: f32) -> Self {
        Self {
            x,
            z,
            y: (feet * 10.0).round() as i32,
            ox: 0,
            oz: 0,
        }
    }
    /// The node of `floor` in cell `x, z`, standing where the floor's body
    /// fits.
    fn on(x: i32, z: i32, floor: &Floor) -> Self {
        Self {
            ox: floor.spot.0,
            oz: floor.spot.1,
            ..Self::at(x, z, floor.y)
        }
    }
    pub fn feet(self) -> Vec3 {
        Vec3::new(
            self.x as f32 * CELL + f32::from(self.ox) * SPOT_UNIT,
            self.y as f32 * 0.1,
            self.z as f32 * CELL + f32::from(self.oz) * SPOT_UNIT,
        )
    }
}
pub fn cell_of(p: Vec3) -> (i32, i32) {
    ((p.x / CELL).round() as i32, (p.z / CELL).round() as i32)
}

/// One step of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    pub feet: Vec3,
    /// Reaching it takes a jump.
    pub jump: bool,
    /// Reaching it takes going in through an opening: walk toward this
    /// point, past the opening on the near side, until carried to `feet`.
    pub through: Option<Vec3>,
    /// Only a crouched body fits there.
    pub crouch: bool,
    /// The leg of the route it belongs to: how the body gets there.
    pub mode: Mode,
}
impl Waypoint {
    /// A plain walk to `feet`.
    pub fn walk(feet: Vec3) -> Self {
        Self {
            feet,
            jump: false,
            through: None,
            crouch: false,
            mode: Mode::Walk,
        }
    }
}

/// How a body gets to a waypoint: the leg of the route it belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// On foot: walking, stepping, jumping, crawling, through an opening.
    #[default]
    Walk,
    /// Swimming: its floor lies under water that floats the body.
    Swim,
    /// Jetting from the waypoint before (`from`, where it lifts off): up to
    /// `apex`, over at that height and down onto this one, measured to take
    /// `seconds`.
    Jet { from: Vec3, apex: f32, seconds: f32 },
    /// Leaping from the waypoint before (`from`, its takeoff) across open
    /// air onto this one, from a standstill, measured to take `seconds`
    /// ([`crate::reach::Leaps`]).
    Leap { from: Vec3, seconds: f32 },
    /// Climbing a ladder from the waypoint before (`from`, its foot) up to
    /// this one, facing `yaw` (the way the volume faces), in about
    /// `seconds`.
    Climb { from: Vec3, yaw: f32, seconds: f32 },
}

/// A ladder of the fixed world: where a body steps on at its foot, where it
/// steps off at its top, and how fast it climbs ([`Nav::ladders`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ladder {
    /// Where the body takes hold: on the floor at the volume's foot.
    pub foot: Vec3,
    /// The floor it steps off onto, past the volume's top.
    pub top: Vec3,
    /// The way a climber faces, as a player's yaw.
    pub yaw: f32,
    /// Units a second along the rungs.
    pub speed: f32,
}
/// How far past a volume's wall face a body steps off at the top.
const LADDER_STEP_OFF: f32 = 0.7;
/// How far from a ladder's foot a node still counts as standing at it, in
/// cells' worth of units.
const LADDER_FOOT_NEAR: f32 = 1.0;
/// How far from the floor at a ladder's top a node still counts as standing
/// there: a body backs off the edge onto the rungs along a line.
const LADDER_TOP_NEAR: f32 = 0.6;
/// Highest a floor found at a ladder's ends may sit off the volume's end.
const LADDER_END_SLACK: f32 = 1.5;

/// The detour, in units walked, a route takes to keep the whole body off
/// what it would brush against (`Floor::snug`).
const SNUG: f32 = 0.6;
/// Most grid steps a pulled straight walk passes over at once.
const PULL_REACH: usize = 16;
/// How far past touching [`Ground::settle`] pushes a body out of what it
/// overlapped, so the standing box it then tests no longer touches it.
const SETTLE_GAP: f32 = 0.01;

/// A walk route off the grid with its corners pulled straight: from
/// `from`, each plain walking waypoint (no jump, crawl, opening or other
/// leg) heads for the farthest of the plain walk that follows which the
/// body walks straight to ([`Ground::walkable`]), so a diagonal is one line,
/// not a zig-zag of the grid's eight directions. Every waypoint of another
/// kind, the one before it (where that step starts) and the route's end
/// are kept; nothing is cut that the body would catch on. A chassis's
/// route is left as it is: its drive leg steers by pursuit, not by corners.
/// The least flat (x, z) distance between segments `a0`-`a1` and `b0`-`b1`.
fn segment_gap(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> f32 {
    let flat = |v: Vec3| glam::Vec2::new(v.x, v.z);
    let (a0, a1, b0, b1) = (flat(a0), flat(a1), flat(b0), flat(b1));
    let to_segment = |p: glam::Vec2, s0: glam::Vec2, s1: glam::Vec2| {
        let d = s1 - s0;
        let t = ((p - s0).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
        (p - (s0 + d * t)).length()
    };
    let (da, db) = (a1 - a0, b1 - b0);
    let cross = |u: glam::Vec2, v: glam::Vec2| u.x * v.y - u.y * v.x;
    let denom = cross(da, db);
    if denom.abs() > 1e-9 {
        let t = cross(b0 - a0, db) / denom;
        let u = cross(b0 - a0, da) / denom;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            return 0.0;
        }
    }
    to_segment(a0, b0, b1)
        .min(to_segment(a1, b0, b1))
        .min(to_segment(b0, a0, a1))
        .min(to_segment(b1, a0, a1))
}

pub fn pull(
    ground: &Ground,
    nav: &Nav,
    body: &Body,
    from: Vec3,
    path: Vec<Waypoint>,
) -> Vec<Waypoint> {
    if body.conservative {
        return path;
    }
    let plain = |w: &Waypoint| w.mode == Mode::Walk && !w.jump && !w.crouch && w.through.is_none();
    let mut pulled = Vec::with_capacity(path.len());
    let (mut anchor, mut i) = (from, 0);
    while i < path.len() {
        let mut keep = i;
        if plain(&path[i]) {
            let mut k = i + 1;
            while k < path.len()
                && k - i <= PULL_REACH
                && plain(&path[k])
                && ground.walkable(body, anchor, path[k].feet)
                && ground.supported_shortcut(body, anchor, path[k].feet)
                && !ground.crowds(body, anchor, path[k].feet)
                && !nav.line_avoided(anchor, path[k].feet, body)
            {
                keep = k;
                // Where the next kind of step starts is kept.
                if path.get(k + 1).is_some_and(|w| !plain(w)) {
                    break;
                }
                k += 1;
            }
        }
        pulled.push(path[keep]);
        anchor = path[keep].feet;
        i = keep + 1;
    }
    pulled
}

/// A move of the grid: from one cell to another.
type Move = ((i32, i32), (i32, i32));

/// A move a body failed: from the floor at height `from`, onto the floor
/// at `to` (`None`: any, a way it got nowhere walking), avoided until.
#[derive(Clone, Copy, Debug)]
struct Failed {
    from: f32,
    to: Option<f32>,
    until: u64,
}

/// Earliest expiry first. Height bits identify the exact observation,
/// leaving the body's floor tolerance to the query.
type Expiry = (u64, Move, u32, Option<u32>);
impl Failed {
    fn key(self, edge: Move) -> Expiry {
        (
            self.until,
            edge,
            self.from.to_bits(),
            self.to.map(f32::to_bits),
        )
    }
}

/// The eight cells round a cell.
const NEIGHBOURS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
];

/// A step of the grid: the node it reaches, whether that takes a jump, the
/// floor there, and the point it walks toward through an opening when the
/// step goes through one.
type Step = (Node, bool, Floor, Option<Vec3>);

/// The remembered ground samples.
#[derive(Default)]
pub struct Nav {
    /// The floors of a cell's column a body at a height hint reaches,
    /// highest first.
    floors: FxHashMap<(i32, i32, i32), Floors>,
    /// New samples left this tick.
    budget: u32,
    /// Node expansions left this tick.
    expansions: u32,
    /// Samples taken so far, for tests and probes.
    pub sampled: u64,
    /// Floor samples forgotten so far (`Nav::invalidate_all`), for tests
    /// and probes.
    pub forgotten: u64,
    /// Whether the arc of a leap from one node onto another is clear, as
    /// swept ([`Ground::sweep_arc`]), and how many more it sweeps this
    /// tick.
    arcs: FxHashMap<(Node, Node), bool>,
    /// Whether the way off one node onto the next, down a drop or up a
    /// jump, is clear ([`Nav::edge`]).
    edges: FxHashMap<(Node, Node), bool>,
    /// The leaps off each node ([`Nav::leaps`]), once searched.
    leapt: FxHashMap<Node, Leapt>,
    /// Support rays of all climb volumes, including incomplete ladders.
    ladder_probes: Vec<Vec3>,
    /// Ladders whose foot and landing still have support.
    ladders: Option<std::sync::Arc<Vec<Ladder>>>,
    arc_budget: u32,
    /// Arcs swept so far, for tests and probes.
    pub swept: u64,
    /// Drop and jump edges swept so far ([`Nav::edge`]), for tests and
    /// probes.
    pub edged: u64,
    /// Floors found only off their cell's centre (settled), for probes.
    pub settled: u64,
    /// Moves, from one cell to another, a body was seen to fail (get
    /// nowhere walking, miss a leap), each from (and onto) which floor of
    /// those cells, with the tick until which the search takes no such
    /// move (`Nav::avoid`): what the samples miss (a rail between cell
    /// centres, a lip the motor catches on, a leap that clips), the grid
    /// learns from what really happened, for that move alone.
    avoid: FxHashMap<Move, Vec<Failed>>,
    expiries: BTreeSet<Expiry>,
    /// The tick, for what it avoids.
    now: u64,
}
impl Nav {
    /// No budget on samples, expansions or arcs, for tools that plan
    /// offline.
    pub fn unmetered(&mut self) {
        self.budget = u32::MAX;
        self.expansions = u32::MAX;
        self.arc_budget = u32::MAX;
    }
    /// Start a tick's sampling budget.
    pub fn begin_tick(&mut self) {
        self.begin_tick_for(1);
    }
    /// Start a tick's budget for `bots` searching together: the budget is
    /// for [`BOTS_PER_BUDGET`] of them, and each further group of that many
    /// brings another. One shared budget over a crowd leaves most of its
    /// searches waiting tens of seconds, their bots standing at their
    /// spawns (32 bots on a map of walls: a fifth of all bot time stuck
    /// with no route yet; with the budget grown by the crowd, under 1%).
    /// It is a ceiling, spent only on demand.
    pub fn begin_tick_for(&mut self, bots: usize) {
        let groups = bots.div_ceil(BOTS_PER_BUDGET).max(1) as u32;
        self.budget = SAMPLES_PER_TICK * groups;
        self.expansions = EXPANSIONS_PER_TICK * groups;
        self.arc_budget = ARCS_PER_TICK * groups;
    }
    /// The tick it is: what it avoids lapses by it.
    pub fn set_now(&mut self, tick: u64) {
        self.now = tick;
        while self.expiries.first().is_some_and(|e| e.0 <= tick) {
            self.forget_first();
        }
    }
    fn forget_first(&mut self) {
        let key @ (_, edge, ..) = self.expiries.pop_first().unwrap();
        let failed = self.avoid.get_mut(&edge).unwrap();
        failed.swap_remove(failed.iter().position(|f| f.key(edge) == key).unwrap());
        if failed.is_empty() {
            self.avoid.remove(&edge);
        }
    }
    fn remember(&mut self, edge: Move, failure: Failed) {
        if failure.until <= self.now {
            return;
        }
        let failed = self.avoid.entry(edge).or_default();
        if let Some(old) = failed
            .iter_mut()
            .find(|f| f.from == failure.from && f.to == failure.to)
        {
            if old.until >= failure.until {
                return;
            }
            self.expiries.remove(&old.key(edge));
            *old = failure;
        } else {
            failed.push(failure);
        }
        self.expiries.insert(failure.key(edge));
        if self.expiries.len() > MAX_AVOIDED {
            self.forget_first();
        }
    }
    /// A body failed the move from `from` to `to` (a leap that missed):
    /// the search takes no such move until `until`, so routes find another
    /// way, or none.
    pub fn avoid(&mut self, from: Vec3, to: Vec3, until: u64) {
        self.remember(
            (cell_of(from), cell_of(to)),
            Failed {
                from: from.y,
                to: Some(to.y),
                until,
            },
        );
    }
    /// A body standing at `feet` got nowhere walking toward `toward`: the
    /// steps that way (within half a turn of the eight either side) out of
    /// every cell its body spans across that way (`half`: half its width)
    /// are avoided until `until`. One cell alone would be stepped round a
    /// cell aside, which the same body meets the same block from.
    pub fn avoid_walk(&mut self, feet: Vec3, toward: Vec3, half: f32, until: u64) {
        let heading = Vec3::new(toward.x - feet.x, 0.0, toward.z - feet.z).normalize_or_zero();
        if heading == Vec3::ZERO {
            return;
        }
        let across = Vec3::new(-heading.z, 0.0, heading.x);
        let n = (half / CELL).floor() as i32;
        let mut cells: Vec<(i32, i32)> = (-n..=n)
            .map(|i| cell_of(feet + across * (i as f32 * CELL)))
            .collect();
        cells.dedup();
        for from in cells {
            for (dx, dz) in NEIGHBOURS {
                let step = Vec3::new(dx as f32, 0.0, dz as f32).normalize();
                if step.dot(heading) >= std::f32::consts::FRAC_1_SQRT_2 - 1e-3 {
                    self.remember(
                        (from, (from.0 + dx, from.1 + dz)),
                        Failed {
                            from: feet.y,
                            to: None,
                            until,
                        },
                    );
                }
            }
        }
    }
    /// Whether a straight walk from `from` to `to` crosses a step of the
    /// grid avoided now: `pull` does not draw a line back through a way a
    /// body got nowhere.
    pub fn line_avoided(&self, from: Vec3, to: Vec3, body: &Body) -> bool {
        if self.avoid.is_empty() {
            return false;
        }
        let d = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
        let n = (d.length() / (CELL * 0.5)).ceil().max(1.0) as usize;
        let same = |a: f32, b: f32| (a - b).abs() < body.crouch_height * 0.5;
        let mut last = cell_of(from);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let at = from + (to - from) * t;
            let cell = cell_of(at);
            if cell != last {
                let y = from.y + (to.y - from.y) * t;
                if self.avoid.get(&(last, cell)).is_some_and(|failed| {
                    failed.iter().any(|f| self.now < f.until && same(f.from, y))
                }) {
                    return true;
                }
                last = cell;
            }
        }
        false
    }
    /// Whether the move from `from` onto the floor at `to` of cell `x, z`
    /// is avoided. Floors of one column are a crouched body's height apart
    /// at least: one within half that is the same floor.
    fn avoided(&self, from: Node, x: i32, z: i32, to: f32, body: &Body) -> bool {
        let same = |a: f32, b: f32| (a - b).abs() < body.crouch_height * 0.5;
        self.avoid
            .get(&((from.x, from.z), (x, z)))
            .is_some_and(|failed| {
                failed.iter().any(|f| {
                    self.now < f.until
                        && same(f.from, from.feet().y)
                        && f.to.is_none_or(|y| same(y, to))
                })
            })
    }
    pub fn clear(&mut self) {
        self.floors.clear();
        self.arcs.clear();
        self.edges.clear();
        self.leapt.clear();
        self.ladders = None;
        self.ladder_probes.clear();
        self.avoid.clear();
        self.expiries.clear();
    }
    pub fn len(&self) -> usize {
        self.floors.len()
    }
    pub fn is_empty(&self) -> bool {
        self.floors.is_empty()
    }
    /// Forget samples a change inside `min..max` could alter.
    pub fn invalidate(&mut self, min: Vec3, max: Vec3, body: &Body) {
        self.invalidate_all(&[(min, max)], body);
    }
    /// Forget samples any of the `changes` (boxes) could alter. A rocket
    /// knocks out a crowd of neighbouring bricks in one tick: boxes within
    /// a body's reach of each other are taken as their union first, and
    /// each cache is walked once for them all, not once a brick.
    pub fn invalidate_all(&mut self, changes: &[(Vec3, Vec3)], body: &Body) {
        self.refresh(changes, body, true);
    }
    /// A stall can prompt a second look at the samples without changing
    /// the world. Only real edits invalidate learned movement failures.
    pub(crate) fn resample(&mut self, min: Vec3, max: Vec3, body: &Body) {
        self.refresh(&[(min, max)], body, false);
    }
    fn refresh(&mut self, changes: &[(Vec3, Vec3)], body: &Body, edited: bool) {
        if changes.is_empty() {
            return;
        }
        let reach = body.width + CELL;
        let mut boxes: Vec<(Vec3, Vec3)> = Vec::with_capacity(changes.len());
        for &(min, max) in changes {
            let (mut min, mut max) = (min, max);
            // Absorb every kept box it touches, then any the grown box
            // touches in turn.
            loop {
                let before = boxes.len();
                boxes.retain(|&(lo, hi)| {
                    let touches = (lo - Vec3::splat(reach)).cmple(max).all()
                        && (hi + Vec3::splat(reach)).cmpge(min).all();
                    if touches {
                        min = min.min(lo);
                        max = max.max(hi);
                    }
                    !touches
                });
                if boxes.len() == before {
                    break;
                }
            }
            boxes.push((min, max));
        }
        // A sample looks no farther across than the body it places, pushed
        // at most half a cell off its column's centre (`sample`, `place`):
        // only columns whose centre lies within that of a box are forgotten.
        // A rocket's crater on a dense build forgot four times the columns
        // it could change, and the bots sampled them all again.
        let across = sample_reach(body);
        // A sample's ray starts up to a jump plus a body above its hint.
        let cells: Vec<_> = boxes
            .iter()
            .map(|&(min, max)| {
                let first = |v: f32| ((v - across) / CELL).ceil() as i32;
                let last = |v: f32| ((v + across) / CELL).floor() as i32;
                let (x0, z0) = (first(min.x), first(min.z));
                let (x1, z1) = (last(max.x), last(max.z));
                let low = min.y - body.height - body.jump - HINT_BAND * 2.0;
                let high = max.y + body.drop + HINT_BAND * 2.0;
                (x0..=x1, z0..=z1, low, high)
            })
            .collect();
        // A brick's box names a few dozen keys; a walk over the cache (up
        // to hundreds of thousands of columns) is for the big changes.
        let keys = |(xs, zs, low, high): &(RangeInclusive<i32>, RangeInclusive<i32>, f32, f32)| {
            let bands = (low / HINT_BAND).ceil() as i64..=(high / HINT_BAND).floor() as i64;
            let count =
                |r: &RangeInclusive<i32>| (i64::from(*r.end()) - i64::from(*r.start()) + 1).max(0);
            (
                count(xs) * count(zs) * (bands.end() - bands.start() + 1).max(0),
                bands,
            )
        };
        let named: i64 = cells.iter().map(|c| keys(c).0).sum();
        let before = self.floors.len();
        if named < before as i64 {
            for cell in &cells {
                let bands = keys(cell).1;
                for x in cell.0.clone() {
                    for z in cell.1.clone() {
                        for band in bands.clone() {
                            self.floors.remove(&(x, z, band as i32));
                        }
                    }
                }
            }
        } else {
            self.floors.retain(|(x, z, band), _| {
                let hint = *band as f32 * HINT_BAND;
                !cells.iter().any(|(xs, zs, low, high)| {
                    xs.contains(x) && zs.contains(z) && hint >= *low && hint <= *high
                })
            });
        }
        self.forgotten += (before - self.floors.len()) as u64;
        // An arc's box: from its takeoff to its landing, a body wide, up to
        // the top of its jump and a body over.
        let grown: Vec<_> = boxes
            .iter()
            .map(|&(min, max)| (min - Vec3::splat(reach), max + Vec3::splat(reach)))
            .collect();
        let above = body.motion.apex().max(body.jump) + body.height;
        // A node's leaps reach as far as its farthest leap.
        let far = Vec3::new(body.leaps.farthest(), above, body.leaps.farthest());
        self.leapt.retain(|node, _| {
            let at = node.feet();
            !grown
                .iter()
                .any(|(min, max)| (at + far).cmpge(*min).all() && (at - far).cmple(*max).all())
        });
        let touched = |(a, b): &(Node, Node)| {
            let (a, b) = (a.feet(), b.feet());
            let (low, high) = (a.min(b), a.max(b) + Vec3::Y * above);
            grown
                .iter()
                .any(|(min, max)| low.cmple(*max).all() && high.cmpge(*min).all())
        };
        self.arcs.retain(|pair, _| !touched(pair));
        // An edge's box: from the node it leaves to the one it lands on, a
        // body wide, up to the top of its jump and a body over.
        self.edges.retain(|pair, _| !touched(pair));
        if edited {
            // An unrelated moving door must not trigger a scan of all map
            // colliders. Revisit only if a ladder's support ray was touched.
            if self.ladder_probes.iter().any(|&at| {
                let delta = Vec3::Y * LADDER_END_SLACK;
                boxes
                    .iter()
                    .any(|&(a, b)| (at - delta).cmple(b).all() && (at + delta).cmpge(a).all())
            }) {
                self.ladders = None;
                self.ladder_probes.clear();
            }
            self.avoid.retain(|&edge @ ((x, z), (tx, tz)), failures| {
                failures.retain(|f| {
                    let a = Vec3::new(x as f32 * CELL, f.from, z as f32 * CELL);
                    let b = Vec3::new(tx as f32 * CELL, f.to.unwrap_or(f.from), tz as f32 * CELL);
                    let top = if f.to.is_some() {
                        above
                    } else {
                        body.height + body.step
                    };
                    let margin = Vec3::new(across, 0.05, across);
                    let low = a.min(b) - margin;
                    let high = a.max(b) + Vec3::Y * top + margin;
                    if boxes
                        .iter()
                        .any(|(min, max)| low.cmple(*max).all() && high.cmpge(*min).all())
                    {
                        self.expiries.remove(&f.key(edge));
                        false
                    } else {
                        true
                    }
                });
                !failures.is_empty()
            });
        }
    }
    /// Leaps from `node` ([`crate::reach::Leaps`]) off an edge: along each
    /// of [`LEAP_HEADINGS`] headings where the cell beside it is open air
    /// or a drop, onto the first support below and, past that, onto the
    /// far side (level, higher or lower). Onto each floor there it is
    /// measured to land on, where the whole arc is clear
    /// ([`Ground::sweep_arc`]). Each with the seconds it takes. `None`
    /// when the tick's samples or arcs ran out.
    fn leaps(&mut self, ground: &Ground, body: &Body, node: Node) -> Option<Leapt> {
        if let Some(found) = self.leapt.get(&node) {
            return Some(found.clone());
        }
        let mut out = Vec::new();
        let from = node.feet();
        let farthest = body.leaps.farthest();
        if farthest <= 0.0 {
            return Some(Leapt::from(out));
        }
        let level =
            |f: &Floor| !f.overhang && !f.low && (f.y - from.y).abs() <= body.step + STEP_SLACK;
        // No edge round it (every cell beside it walked onto, or a wall):
        // nothing to leap off.
        let mut edge = false;
        for (dx, dz) in NEIGHBOURS {
            let floors = self.floor(ground, body, node.x + dx, node.z + dz, from.y)?;
            edge |= !floors.iter().any(level)
                && floors
                    .iter()
                    .find(|f| !f.overhang)
                    .is_none_or(|f| f.y <= from.y + body.step);
        }
        if !edge {
            return Some(Leapt::from(out));
        }
        for k in 0..LEAP_HEADINGS {
            let angle = k as f32 * std::f32::consts::TAU / LEAP_HEADINGS as f32;
            let heading = Vec3::new(angle.cos(), 0.0, angle.sin());
            // Over open air (off the edge beside it): the first support
            // below, once found.
            let (mut gap, mut support) = (false, None::<f32>);
            let mut blocked_ledge = false;
            let mut last = (node.x, node.z);
            let mut across = CELL;
            while across <= farthest + CELL * 0.5 {
                let (x, z) = cell_of(from + heading * across);
                across += CELL;
                if (x, z) == last {
                    continue;
                }
                let beside = last == (node.x, node.z);
                last = (x, z);
                let floors = self.floor(ground, body, x, z, from.y)?;
                // Footprint-only supports do not end the gap scan: keep
                // looking for a centred landing beyond their edge.
                let highest = floors.iter().find(|f| !f.overhang).map(|f| f.y);
                let take = if blocked_ledge {
                    !floors.is_empty()
                } else if !gap {
                    // Only off an edge: floor at its own level beside it is
                    // walked on, and a ledge or a wall there jumped onto
                    // from here or not at all.
                    if !beside
                        || floors.iter().any(level)
                        || highest.is_some_and(|h| h > from.y + body.step)
                    {
                        break;
                    }
                    gap = true;
                    !floors.is_empty()
                } else {
                    match (highest, support) {
                        (None, _) => !floors.is_empty(),
                        (Some(_), None) => true,
                        // The far side rising out of what the first
                        // support is the bottom of.
                        (Some(h), Some(s)) => h > s + body.step,
                    }
                };
                if !take {
                    continue;
                }
                let before = out.len();
                for f in floors.iter().filter(|f| !f.wet && !f.low) {
                    let to = Node::on(x, z, f);
                    let feet = to.feet();
                    let d = feet - from;
                    let Some(seconds) = body.leaps.seconds(d.y, Vec3::new(d.x, 0.0, d.z).length())
                    else {
                        continue;
                    };
                    if self.arc(ground, body, node, to)? {
                        // Prefer a centred landing when available; a footprint-only
                        // contact is useful under an overhang but less stable.
                        out.push((to, seconds, f.overhang));
                    }
                }
                // Onto a ledge, the far side, or past the bottom of the
                // gap: nothing farther is leapt to.
                let h = highest.unwrap_or(f32::NEG_INFINITY);
                // A narrow raised obstruction may be too close to land on,
                // while a full jump can clear it and land safely beyond it.
                // Keep scanning only for that case, testing every landing
                // against the same measured reach and swept body arc.
                if out.len() == before && (blocked_ledge || h > from.y + body.step) {
                    blocked_ledge = true;
                    continue;
                }
                if blocked_ledge || support.is_some() || h >= from.y - body.step {
                    break;
                }
                support = Some(h);
            }
        }
        let found = Leapt::from(out);
        if self.leapt.len() >= MAX_SAMPLES {
            self.leapt.clear();
        }
        self.leapt.insert(node, found.clone());
        Some(found)
    }
    /// Whether the arc of a leap from `from` onto `to` is clear
    /// ([`Ground::sweep_arc`]), remembered; `None` when this tick's arcs
    /// are spent.
    fn arc(&mut self, ground: &Ground, body: &Body, from: Node, to: Node) -> Option<bool> {
        if let Some(clear) = self.arcs.get(&(from, to)) {
            return Some(*clear);
        }
        if self.arc_budget == 0 {
            return None;
        }
        self.arc_budget -= 1;
        self.swept += 1;
        if self.arcs.len() >= MAX_SAMPLES {
            self.arcs.clear();
        }
        let clear = ground.sweep_arc(body, from.feet(), to.feet());
        self.arcs.insert((from, to), clear);
        Some(clear)
    }
    /// Whether the way off `from` onto `to`, down a drop or up a jump, is
    /// clear, as `sweep` finds it ([`Ground::sweep_box`]), remembered: the
    /// swept volume depends only on the two nodes, the collision and the
    /// body, so the next search through the same edge, by this bot or
    /// another, sweeps nothing.
    fn edge(&mut self, from: Node, to: Node, sweep: impl FnOnce() -> bool) -> bool {
        if let Some(clear) = self.edges.get(&(from, to)) {
            return *clear;
        }
        self.edged += 1;
        if self.edges.len() >= MAX_SAMPLES {
            self.edges.clear();
        }
        let clear = sweep();
        self.edges.insert((from, to), clear);
        clear
    }
    /// The floors of cell `x, z` a body standing at height `from` next to
    /// it could reach, highest first: none for a wall, a hole or a drop too
    /// deep. The ceiling over `from` limits how high it looks.
    fn floor(&mut self, ground: &Ground, body: &Body, x: i32, z: i32, from: f32) -> Option<Floors> {
        let band = (from / HINT_BAND).floor() as i32;
        if let Some(found) = self.floors.get(&(x, z, band)) {
            return Some(found.clone());
        }
        if self.budget == 0 {
            return None;
        }
        self.budget -= 1;
        self.sampled += 1;
        if self.floors.len() >= MAX_SAMPLES {
            self.floors.clear();
        }
        let found = sample(ground, body, x, z, band as f32 * HINT_BAND);
        self.settled += found.iter().filter(|f| f.spot != (0, 0)).count() as u64;
        self.floors.insert((x, z, band), found.clone());
        Some(found)
    }
    /// The ladders of the fixed world: each climb volume with the floor at
    /// its foot and the floor past its top, found once. A volume with no
    /// floor at either end is no ladder for a route.
    pub fn ladders(&mut self, ground: &Ground) -> std::sync::Arc<Vec<Ladder>> {
        if let Some(found) = &self.ladders {
            return found.clone();
        }
        let floor_near = |at: Vec3| -> Option<f32> {
            let end = at.y;
            let from = end + LADDER_END_SLACK;
            let (distance, _) = ground.ray(
                Vec3::new(at.x, from, at.z),
                Vec3::NEG_Y,
                2.0 * LADDER_END_SLACK,
            )?;
            let y = from - distance;
            ((y - end).abs() <= LADDER_END_SLACK).then_some(y)
        };
        let found: Vec<Ladder> = bri_motor::climb::all(ground.physics)
            .into_iter()
            .filter_map(|volume| {
                let low = volume.center - Vec3::Y * volume.half.y;
                let off = volume.center + volume.facing() * (volume.depth + LADDER_STEP_OFF);
                let high = off + Vec3::Y * volume.half.y;
                self.ladder_probes.extend([low, high]);
                let foot = floor_near(low)?;
                let top = floor_near(high)?;
                Some(Ladder {
                    foot: Vec3::new(volume.center.x, foot, volume.center.z),
                    top: Vec3::new(off.x, top, off.z),
                    yaw: volume.yaw,
                    speed: volume.speed,
                })
            })
            .collect();
        let found = std::sync::Arc::new(found);
        self.ladders = Some(found.clone());
        found
    }
    /// The node a body standing at `feet` occupies, if the ground there is
    /// walkable (`None` inside `Some` when it is not; `None` when out of
    /// budget).
    pub fn node_at(&mut self, ground: &Ground, body: &Body, feet: Vec3) -> Option<Option<Node>> {
        let (x, z) = cell_of(feet);
        let found = self.floor(ground, body, x, z, feet.y + body.step * 0.5)?;
        Some(nearest(&found, feet.y, body).map(|f| Node::on(x, z, &f)))
    }
    /// Walkable (or, when it `swims`, swimmable) neighbours of `node` and
    /// whether each takes a jump. `None` when the budget ran out before all
    /// eight were known.
    /// Why a body at `feet` finds each of its eight neighbouring cells
    /// closed, for a log line: per direction, the floors sampled there, how
    /// many of them the body can step to, and whether the grid avoids them.
    pub fn closed_in(&mut self, ground: &Ground, body: &Body, feet: Vec3) -> String {
        let Some(Some(node)) = self.node_at(ground, body, feet) else {
            return "no start node".into();
        };
        let from = node.feet().y;
        let mut out = Vec::new();
        for (dx, dz) in NEIGHBOURS {
            let (x, z) = (node.x + dx, node.z + dz);
            let Some(floors) = self.floor(ground, body, x, z, from) else {
                out.push(format!("({dx},{dz}) unsampled"));
                continue;
            };
            let steps: Vec<Floor> = entered(&floors, from, None, body)
                .filter(|f| link(body, false, from, None, *f).is_some())
                .collect();
            let avoided = steps
                .iter()
                .filter(|f| self.avoided(node, x, z, f.y, body))
                .count();
            out.push(format!(
                "({dx},{dz}) {} floors, {} steppable, {avoided} avoided",
                floors.len(),
                steps.len()
            ));
        }
        out.join("; ")
    }
    fn neighbours(
        &mut self,
        ground: &Ground,
        body: &Body,
        node: Node,
        swims: bool,
    ) -> Option<Vec<Step>> {
        let from = node.feet().y;
        // Afloat in deep water, the body rides high: it reaches the floors
        // of the same water whatever their depth, and climbs out onto a
        // bank from the surface.
        let afloat = ground
            .floats(body, node.feet())
            .filter(|_| swims)
            .map(|surface| (surface - body.height * 0.5).max(from));
        let mut straight = [None; 4];
        let mut out = Vec::with_capacity(8);
        const AXES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        let middle = Vec3::Y * (body.height * 0.5);
        let goes_in = |dx: i32, dz: i32| {
            if body.conservative || ground.passages.list.is_empty() {
                return None;
            }
            let a = node.feet() + middle;
            let b = a + Vec3::new(dx as f32, 0.0, dz as f32) * CELL;
            ground
                .passages
                .first(a, b)
                .map(|(p, _)| (p.carry, b - middle))
        };
        for (i, (dx, dz)) in AXES.into_iter().enumerate() {
            if let Some((carry, past)) = goes_in(dx, dz) {
                // In through an opening: out by the partner, a little past
                // its plane so the cell is one in front of it.
                // The first cell it can stand in, within a body's width.
                let ahead = carry.transform_vector3(Vec3::new(dx as f32, 0.0, dz as f32));
                let out_at = carry.transform_point3(past + middle) - middle + ahead * 0.2;
                for k in 0..3 {
                    let at = out_at + ahead * (CELL * k as f32);
                    let (x, z) = cell_of(at);
                    let floors = self.floor(ground, body, x, z, at.y + body.step * 0.5)?;
                    if let Some(f) = nearest(&floors, at.y, body) {
                        let walk =
                            node.feet() + Vec3::new(dx as f32, 0.0, dz as f32) * (CELL * 3.0);
                        out.push((Node::on(x, z, &f), false, f, Some(walk)));
                        break;
                    }
                }
                continue;
            }
            let (x, z) = (node.x + dx, node.z + dz);
            let floors = self.floor(ground, body, x, z, from)?;
            let mut steps: Vec<(Floor, bool)> = entered(&floors, from, afloat, body)
                .filter_map(|f| Some((f, link(body, swims, from, afloat, f)?)))
                .collect();
            // Afloat, a bank too high to be found from the bottom is looked
            // for from the surface.
            if steps.is_empty()
                && let Some(level) = afloat.filter(|level| *level > from + body.step)
            {
                let floors = self.floor(ground, body, x, z, level)?;
                steps = floors
                    .iter()
                    .filter_map(|f| Some((*f, link(body, swims, from, afloat, *f)?)))
                    .collect();
            }
            let opened = out.len();
            for (mut f, jump) in steps {
                if self.avoided(node, x, z, f.y, body) {
                    continue;
                }
                let next = Node::on(x, z, &f);
                // A drop is stepped off only where the body clears the way
                // out over the edge at the height it stands at (crouched,
                // out of a crawlspace): a rail or a lip between the two
                // spots, which neither cell's own sample sees, holds it back.
                let crouched_drop =
                    f.y < from - body.step && (f.low || !ground.clear(body, node.feet(), false));
                if f.y < from - body.step
                    && !self.edge(node, next, || {
                        let crouched = crouched_drop;
                        let (half_width, _, _) = body.clearance(crouched);
                        let height = if crouched {
                            body.crouch_height
                        } else {
                            body.height
                        };
                        ground.sweep_box(half_width, height, node.feet(), next.feet().with_y(from))
                    })
                {
                    continue;
                }
                // The edge was validated in this stance; retain it until
                // the landing even when that floor itself permits standing.
                f.low |= crouched_drop;
                // A jump is taken only where the body rises clear where it
                // stands to the height it lands at, then over onto it
                // (crouched, into a crawlspace): a roof over the takeoff, or
                // an overhang it would come up under, holds it back.
                if jump
                    && afloat.is_none()
                    && !self.edge(node, next, || {
                        let (half_width, _, _) = body.clearance(f.low);
                        let height = if f.low {
                            body.crouch_height
                        } else {
                            body.height
                        };
                        let up = node.feet().with_y(f.y);
                        ground.sweep_box(half_width, height, node.feet(), up)
                            && ground.sweep_box(half_width, height, up, next.feet())
                    })
                {
                    continue;
                }
                // The way on level ground, for the diagonals beside it.
                if !jump && straight[i].is_none() {
                    straight[i] = Some((next, jump, f));
                }
                out.push((next, jump, f, None));
            }
            // Provisional floor links can all fail their actual sweeps (a
            // jump onto the header above a low window). Only then try the
            // supported walkoff, retaining a low departure stance. Testing
            // raw candidates before validation incorrectly hid this exit.
            if out.len() == opened
                && afloat.is_none()
                && !body.conservative
                && let Some((next, floor)) = self.walkoff(ground, body, node, dx, dz)?
            {
                out.push((next, false, floor, None));
            }
        }
        // Diagonals only where both sides are open at walking height, so a
        // body never cuts a corner it would catch on.
        for (a, b) in [(0, 2), (0, 3), (1, 2), (1, 3)] {
            let (Some((na, false, fa)), Some((nb, false, fb))) = (straight[a], straight[b]) else {
                continue;
            };
            let (dx, dz) = (AXES[a].0, AXES[b].1);
            // Corners are never cut through an opening.
            if goes_in(dx, dz).is_some() {
                continue;
            }
            let floors = self.floor(ground, body, node.x + dx, node.z + dz, from)?;
            for f in entered(&floors, from, afloat, body) {
                if link(body, swims, from, afloat, f) == Some(false)
                    && !self.avoided(node, node.x + dx, node.z + dz, f.y, body)
                    && (f.wet && fa.wet && fb.wet
                        || (f.y - na.feet().y).abs() <= body.step
                            && (f.y - nb.feet().y).abs() <= body.step)
                {
                    out.push((Node::on(node.x + dx, node.z + dz, &f), false, f, None));
                }
            }
        }
        Some(out)
    }

    fn walkoff(
        &mut self,
        ground: &Ground,
        body: &Body,
        from: Node,
        dx: i32,
        dz: i32,
    ) -> Option<Option<(Node, Floor)>> {
        let crouched = !ground.clear(body, from.feet(), false);
        if !ground.clear(body, from.feet(), crouched) {
            return Some(None);
        }
        // At most one footprint beyond an adjacent cell, capped at eight
        // cells of sampling work. Larger gaps need the measured leap graph.
        let extent = ((body.width / CELL).ceil() as i32 + 1).min(8);
        for stride in 2..=extent {
            let (x, z) = (from.x + dx * stride, from.z + dz * stride);
            let floors = self.floor(ground, body, x, z, from.feet().y)?;
            if floors.iter().any(|f| f.y >= from.feet().y - body.step) {
                break;
            }
            for f in entered(&floors, from.feet().y, None, body)
                .filter(|f| !f.low && !f.wet && f.y >= from.feet().y - body.drop)
            {
                let centre = Node::on(x, z, &f).feet();
                // Keep the departure's lateral lane while leaving a narrow
                // opening. Steering back to the grid centre before the body
                // clears the jamb can invalidate an otherwise legal drop.
                let aligned = if dx != 0 {
                    centre.with_z(from.feet().z)
                } else {
                    centre.with_x(from.feet().x)
                };
                let aligned_floor = (aligned.distance_squared(centre) > f32::EPSILON)
                    .then(|| ground.place(body, aligned + Vec3::Y * SETTLE_GAP, false))
                    .flatten()
                    .filter(|at| {
                        (at.x - x as f32 * CELL).abs() <= CELL * 0.5
                            && (at.z - z as f32 * CELL).abs() <= CELL * 0.5
                            && ground.floats(body, *at).is_none()
                    })
                    .map(|at| Floor {
                        y: at.y - SETTLE_GAP,
                        spot: (
                            ((at.x - x as f32 * CELL) / SPOT_UNIT).round() as i8,
                            ((at.z - z as f32 * CELL) / SPOT_UNIT).round() as i8,
                        ),
                        overhang: !ground.stands(body, at),
                        exposed: ground.exposed(body, at),
                        ..f
                    })
                    .filter(|f| {
                        f.y < from.feet().y - body.step && f.y >= from.feet().y - body.drop
                    });
                for f in [Some(f), aligned_floor].into_iter().flatten() {
                    let to = Node::on(x, z, &f);
                    if self.line_avoided(from.feet(), to.feet(), body) {
                        continue;
                    }
                    if self.edge(from, to, || {
                        let (half, lift, tall) = body.clearance(crouched);
                        let high = to.feet().with_y(from.feet().y);
                        let samples = (from.feet().distance(high) / (CELL * 0.5)).ceil() as usize;
                        // This bridges missing *standing* samples beside a prop,
                        // not open air between platforms: a safe floor must lie
                        // beneath every part of the crossing.
                        let supported = (1..=samples).all(|i| {
                            let top = from.feet().lerp(high, i as f32 / samples as f32)
                                + Vec3::Y * STEP_SLACK;
                            ground
                                .ray(top, Vec3::NEG_Y, body.drop + STEP_SLACK)
                                .is_some_and(|(_, normal)| normal.y >= body.floor_cos)
                        });
                        supported
                            && ground.settle(body, to.feet(), false).is_some()
                            && ground.sweep_box(
                                half,
                                tall,
                                from.feet() + Vec3::Y * lift,
                                high + Vec3::Y * lift,
                            )
                            && ground.sweep_box(
                                half,
                                if crouched {
                                    body.crouch_height
                                } else {
                                    body.height
                                },
                                high,
                                to.feet(),
                            )
                    }) {
                        // Keep the low departure stance through the crossing,
                        // even when the landing itself has room to stand. This
                        // is edge metadata; the cached landing floor stays exact.
                        return Some(Some((
                            to,
                            Floor {
                                low: crouched || f.low,
                                ..f
                            },
                        )));
                    }
                }
            }
        }
        Some(None)
    }
}

/// Whether a body standing at height `from` (afloat at `afloat`) gets to a
/// neighbouring floor `to`: `Some(false)` walking or swimming, `Some(true)`
/// with a jump. A chassis never goes into deep water; a body that does not
/// take swim legs (`swims`) walks the bottom as if it were dry.
fn link(body: &Body, swims: bool, from: f32, afloat: Option<f32>, to: Floor) -> Option<bool> {
    if to.wet && !body.swims {
        return None;
    }
    if !swims {
        return edge(body, from, to);
    }
    if let Some(level) = afloat {
        // Within the same water it swims; out of it onto a bank level with
        // the bottom it swims out, onto a higher one it climbs from the
        // surface.
        return if to.wet || to.y - from <= body.step + STEP_SLACK {
            Some(false)
        } else {
            (to.y - level <= body.jump).then_some(true)
        };
    }
    match edge(body, from, to) {
        // Deep water breaks a drop of any height.
        None if to.wet && to.y < from => Some(false),
        found => found,
    }
}

/// Whether a body at height `from` gets to a neighbouring floor at `to`:
/// `Some(false)` walking, `Some(true)` with a jump.
fn edge(body: &Body, from: f32, to: Floor) -> Option<bool> {
    let rise = to.y - from;
    // Into a crawlspace it steps up crouched, and a jump crouches in the
    // air, each as high as it was measured to.
    let (step, jump) = if to.low {
        ((body.crawl_step - CRAWL_MARGIN).max(0.0), body.crawl_jump)
    } else {
        (body.step, body.jump)
    };
    if rise < -body.drop {
        None
    } else if rise <= step + STEP_SLACK {
        Some(false)
    } else if rise <= jump {
        Some(true)
    } else {
        None
    }
}

/// The floors of one column a body reaches, highest first.
/// Shared: a remembered column is handed out without copying it.
type Floors = std::sync::Arc<[Floor]>;
/// The leaps off a node: where each lands and the seconds it takes.
type Leapt = std::sync::Arc<[(Node, f32, bool)]>;

/// The floors of a column a body coming in at height `from` gets onto:
/// the one it walks or drops onto (the highest no more than a step above
/// its feet) and any higher, jumped onto. One under that is under a floor
/// it would come down on first. Afloat (`afloat`), it reaches them all.
fn entered<'a>(
    floors: &'a [Floor],
    from: f32,
    afloat: Option<f32>,
    body: &Body,
) -> impl Iterator<Item = Floor> + 'a {
    let reach = from + body.step + STEP_SLACK;
    let onto = floors
        .iter()
        .map(|f| f.y)
        .filter(|y| *y <= reach)
        .fold(f32::NEG_INFINITY, f32::max);
    floors
        .iter()
        .copied()
        .filter(move |f| afloat.is_some() || f.y >= onto)
}

/// The floor among `floors` a body standing at height `feet` is on: the
/// nearest within a step (and a little: the hint it was sampled from).
fn nearest(floors: &[Floor], feet: f32, body: &Body) -> Option<Floor> {
    floors
        .iter()
        .filter(|f| (f.y - feet).abs() <= body.step + 0.5)
        .min_by(|a, b| (a.y - feet).abs().total_cmp(&(b.y - feet).abs()))
        .copied()
}

/// A walkable floor.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Floor {
    y: f32,
    /// Only the edge of the footprint is supported; the centre is over air.
    /// A legal departure/landing, less stable than centred support.
    overhang: bool,
    /// Where in its cell the body stands on it, in [`SPOT_UNIT`]s off the
    /// cell's centre: the centre unless only part of the cell holds it.
    spot: (i8, i8),
    /// The full body fits but is within half a cell of fixed collision:
    /// passable, with a preference for the middle of doors and corridors.
    snug: bool,
    /// Bit mask of unsupported directions beyond the body's footprint.
    exposed: u8,
    /// Crouched stance is required at this sample or while entering it.
    low: bool,
    /// Under water that floats the body: swum, not walked.
    wet: bool,
}

/// Every floor of cell `x, z` a body coming from height `from` reaches,
/// highest first, each where in the cell the body stands on it: upright
/// where it fits, else crouched (a crawlspace, walked in or jumped in to
/// crouching in the air, as high as it was measured to:
/// `Body::crawl_jump`). A column can hold several: a stair tread over the
/// floor beneath it, a roof over the crawlspace under it.
fn sample(ground: &Ground, body: &Body, x: i32, z: i32, from: f32) -> Floors {
    let (px, pz) = (x as f32 * CELL, z as f32 * CELL);
    // Nothing is reached above a jump, or above the ceiling over the cell
    // a body stands under at `from` (the roof of the room it is in): an
    // underside, facing down. A ray that starts inside a wall leaves it
    // through its top, which is no ceiling.
    let above = from + body.height;
    let ceiling = ground
        .ceiling(Vec3::new(px, above - 0.1, pz), body.jump + 0.2)
        .map_or(above + body.jump, |d| above - 0.1 + d);
    let reach = body.jump.max(body.crawl_jump);
    let mut top = (from + reach).min(ceiling - body.crouch_height) + 0.05;
    let bottom = from - body.drop - 0.1;
    let mut floors = Vec::new();
    // Past a walked drop, a body only falls, and lands on the first floor
    // below it: the floors beneath that one are out of its reach. A deep
    // drop (jets) looked through every storey of a stacked build.
    let shallow = from - body.drop.min(SHALLOW_DROP);
    for _ in 0..MAX_LAYERS {
        if top <= bottom || floors.last().is_some_and(|f: &Floor| f.y < shallow) {
            break;
        }
        let origin = Vec3::new(px, top, pz);
        let Some((distance, normal)) = ground.ray(origin, Vec3::NEG_Y, top - bottom) else {
            break;
        };
        let hit = top - distance;
        // A floor faces up and is not too steep; anything else (a steep
        // face) is passed, and so is where a ray that started inside
        // something (the plate it just stood on) leaves it underneath. A
        // ray that starts right on a floor's top (a chassis's short reach
        // from its hint) is not inside it: that floor is found.
        if normal.y >= body.floor_cos && !ground.inside(origin + Vec3::Y * SETTLE_GAP) {
            let centre = Vec3::new(px, hit + 0.01, pz);
            // Upright, or else crouched; at the centre, or else wherever in
            // the cell the body fits.
            let placed = [false, true].into_iter().find_map(|crouched| {
                ground
                    .place(body, centre, crouched)
                    .map(|feet| (feet, crouched))
            });
            if let Some((feet, low)) = placed {
                let offset = |v: f32| (v / SPOT_UNIT).round() as i8;
                floors.push(Floor {
                    y: feet.y - 0.01,
                    overhang: false,
                    exposed: if body.conservative {
                        0
                    } else {
                        ground.exposed(body, feet)
                    },
                    spot: (offset(feet.x - px), offset(feet.z - pz)),
                    // Prefer turning room for drivers as well as walkers.
                    // A tight fit is still a valid route through a doorway.
                    snug: {
                        let (half, lift, tall) = body.clearance(low);
                        !ground.empty(feet, half + CELL * 0.5, lift, tall)
                    },
                    low,
                    wet: ground.floats(body, feet).is_some(),
                });
            }
        }
        top = hit - 0.02;
    }
    if !body.conservative {
        // A body can still stand with its centre just past a ledge. Such a
        // takeoff matters under an overhang: jumping before the full body
        // clears the roof clips it. The full footprint finds that supported
        // departure without inventing a midair node or narrowing the body.
        for low in [false, true] {
            if let Some(feet) = ground.support_below(
                body,
                Vec3::new(px, from + 0.01, pz),
                low,
                body.step + body.drop,
            ) {
                let (half, lift, tall) = body.clearance(low);
                let floor = Floor {
                    y: feet.y - SETTLE_GAP,
                    overhang: !ground.stands(body, feet),
                    exposed: ground.exposed(body, feet),
                    spot: (0, 0),
                    low,
                    snug: !ground.empty(feet, half + CELL * 0.5, lift, tall),
                    wet: ground.floats(body, feet).is_some(),
                };
                if !floors
                    .iter()
                    .any(|f| (f.y - floor.y).abs() < 0.02 && f.spot == floor.spot)
                {
                    floors.push(floor);
                }
                break;
            }
        }
        floors.sort_by(|a, b| b.y.total_cmp(&a.y));
    }
    floors.into()
}

/// How far across from its column's centre a [`sample`] looks: the full
/// body's half width, the floor-support margin, off a centre pushed by up
/// to half a cell (`Ground::place`), past touching and a margin.
fn sample_reach(body: &Body) -> f32 {
    CELL * 1.5 + body.width * 0.5 + SETTLE_GAP + 0.05
}

/// Surfaces one column's sample looks through, top to bottom.
const MAX_LAYERS: usize = 8;
/// How far below its hint a sample lists every floor (a walking body's
/// `Body::drop`); deeper, only the first.
const SHALLOW_DROP: f32 = 4.0;

#[derive(Clone, Copy, PartialEq)]
struct Open {
    rise: f32,
    f: f32,
    cost: f32,
    node: Node,
}
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .total_cmp(&self.f)
            .then_with(|| other.rise.total_cmp(&self.rise))
            .then_with(|| other.node.cmp(&self.node))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// How a search ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// A path to the goal.
    Path(Vec<Waypoint>),
    /// A path to the closest node reached so far. This can be a soft search
    /// limit, not proof of disconnection; [`Search::resume`] retains a frontier.
    Partial(Vec<Waypoint>),
    /// Not even the start is walkable.
    Nowhere,
}

/// How the search reached a node: from where, by which edge, at what cost.
#[derive(Clone, Copy, Debug)]
struct Came {
    parent: Node,
    jump: bool,
    cost: f32,
    through: Option<Vec3>,
    crouch: bool,
    mode: Mode,
}

/// Most a leap's arc strays from the straight legs it is swept as: half a
/// cell, the grid's own resolution.
const ARC_SAG: f32 = CELL * 0.5;
/// Headings a body leaps along off an edge: the grid's eight and the ones
/// halfway between.
const LEAP_HEADINGS: u32 = 16;

/// Jet edges a search tests against the world (the shape sweeps) at most:
/// a cheap ray up rules out roofed cells first.
const MAX_JET_TESTS: u32 = 24;

/// An A* search from a body's feet to a goal, resumable across ticks: the
/// route planner's one search over every leg the body can take now
/// ([`Costs`]).
pub struct Search {
    pub goal: Vec3,
    start: Option<Node>,
    started: Vec3,
    /// Bounds of the retained frontier and parent links. A change elsewhere
    /// must not discard a search which has taken many ticks to get here.
    examined: (Vec3, Vec3),
    open: BinaryHeap<Open>,
    came: FxHashMap<Node, Came>,
    best: Option<(Node, f32)>,
    expanded: u32,
    /// Nodes it expands before it settles for the closest it reached
    /// ([`MAX_EXPANSIONS`] unless [`Search::limited`]).
    limit: u32,
    continuation: u32,
    /// Nodes farther than this from the start (or from where an opening
    /// lets out), across, are not visited.
    bound: f32,
    /// The openings when the search began: where each is and where it
    /// lets out, with the estimate from there to the goal.
    links: Vec<(Vec3, Vec3, f32)>,
    /// The node being expanded when the budget ran out.
    pending: Option<Node>,
    costs: Costs,
    /// The floor at the goal a jet leg lands on, once sampled.
    landing: Option<Option<Node>>,
    /// A failed launch below a roof says nothing about the floor above.
    launches: FxHashSet<Node>,
    jet_tests: u32,
    /// The body's walking speed, once known: the estimate's unit.
    walk_speed: f32,
    prefer_goal_floor: bool,
}
impl Search {
    /// A search on foot and swimming, with no jets.
    pub fn new(from: Vec3, goal: Vec3, bound: f32) -> Self {
        Self::with(from, goal, bound, Costs::default())
    }
    /// A search over every leg `costs` allows.
    pub fn with(from: Vec3, goal: Vec3, bound: f32, costs: Costs) -> Self {
        Self {
            goal,
            start: None,
            started: from,
            examined: (from, from),
            open: BinaryHeap::new(),
            came: FxHashMap::default(),
            best: None,
            expanded: 0,
            limit: MAX_EXPANSIONS,
            continuation: MAX_EXPANSIONS,
            bound,
            links: Vec::new(),
            pending: None,
            costs,
            landing: None,
            launches: FxHashSet::default(),
            jet_tests: 0,
            walk_speed: 1.0,
            prefer_goal_floor: false,
        }
    }
    /// Prefer the goal's floor when discovery cost estimates tie. Partial
    /// endpoints retain geometric progress, including beneath an unreachable
    /// floor; traversal costs and available footing remain authoritative.
    pub fn prefer_goal_floor(mut self) -> Self {
        self.prefer_goal_floor = true;
        self
    }
    /// This search with no limit on its expansions, for tools that plan
    /// offline (a bot's own search settles for the closest it reached).
    pub fn unlimited(mut self) -> Self {
        self.limit = u32::MAX;
        self
    }
    /// This search settling for the closest it reached after `limit`
    /// expansions instead of [`MAX_EXPANSIONS`]. Each resumption permits
    /// another window of that size, without restarting the frontier.
    pub fn limited(mut self, limit: u32) -> Self {
        self.limit = limit.min(MAX_EXPANSIONS);
        self.continuation = limit.clamp(1, MAX_EXPANSIONS);
        self
    }
    /// Continue a budget-limited search from its retained frontier.
    /// Keep its frontier rather than rediscovering the same dead end. Ordinary
    /// per-tick work limits still apply, with the navigation cache's existing
    /// node bound as a hard ceiling for this exceptional detour investigation.
    pub fn resume(&mut self) -> bool {
        if !self.can_resume() {
            return false;
        }
        self.limit = self
            .limit
            .saturating_add(self.continuation)
            .min(MAX_SAMPLES as u32);
        true
    }
    /// A retained frontier is unfinished work, not proof of disconnection.
    pub fn can_resume(&self) -> bool {
        self.pending.is_some() && self.came.len() < MAX_SAMPLES && self.limit < MAX_SAMPLES as u32
    }
    /// No unexamined frontier remains and the retained-node ceiling was not
    /// reached. A resource ceiling is not evidence of disconnection.
    pub fn exhausted(&self) -> bool {
        self.pending.is_none() && self.open.is_empty() && self.came.len() < MAX_SAMPLES
    }
    /// Region where an edit can change a parent link, a sampled landing,
    /// or the choices at an explored edge, including a new leap.
    pub(crate) fn region(&self, body: &Body) -> (Vec3, Vec3) {
        let reach = sample_reach(body) + body.leaps.farthest().max(CELL);
        let (mut lo, mut hi) = self.examined;
        if self.landing.is_some() {
            lo = lo.min(self.goal);
            hi = hi.max(self.goal);
        }
        (
            lo - Vec3::new(reach, body.drop + HINT_BAND * 2.0, reach),
            hi + Vec3::new(
                reach,
                body.height + body.motion.apex().max(body.jump) + HINT_BAND * 2.0,
                reach,
            ),
        )
    }
    /// Whether this search takes swim legs for `body`.
    fn swims(&self, body: &Body) -> bool {
        body.swims && self.costs.swim.is_some()
    }
    /// A lower bound on the distance from `a` to `b` a body covers.
    fn estimate(a: Vec3, b: Vec3) -> f32 {
        let d = a - b;
        Vec3::new(d.x, 0.0, d.z).length() + d.y.abs() * 0.5
    }
    /// The estimate to the goal, in seconds of walking: straight there, or
    /// to an opening and on from where it lets out, whichever is shorter.
    fn h(&self, node: Node) -> f32 {
        let feet = node.feet();
        self.links
            .iter()
            .map(|(entry, _, rest)| Self::estimate(feet, *entry) + rest)
            .fold(Self::estimate(feet, self.goal), f32::min)
            / self.walk_speed
    }
    /// How much slower than it is the way through `node` seems to this
    /// search ([`crate::route::Costs::veer`]): a seeded 1 to 1 + [`VEER`],
    /// alike across a patch of [`VEER_CELLS`] cells, so a whole lane or
    /// street seems slower or not and different seeds take different ones.
    fn veer(&self, node: Node) -> f32 {
        let seed = self.costs.veer;
        if seed == 0 {
            return 1.0;
        }
        let (x, z) = (node.x.div_euclid(VEER_CELLS), node.z.div_euclid(VEER_CELLS));
        let mut h = seed ^ ((x as u32 as u64) << 32) ^ (z as u32 as u64);
        // SplitMix64's finaliser.
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^= h >> 31;
        1.0 + VEER * (h >> 40) as f32 / (1u64 << 24) as f32
    }
    fn arrived(&self, node: Node) -> bool {
        let d = node.feet() - self.goal;
        let swum = self.came.get(&node).is_some_and(|c| c.mode == Mode::Swim);
        Vec3::new(d.x, 0.0, d.z).length() <= ARRIVAL_RADIUS
            // Over a swum floor the goal may be anywhere up the water.
            && (d.y.abs() <= ARRIVAL_HEIGHT || swum && d.y < 0.0)
            // Beside someone standing on the goal is as near as it gets.
            || self.landing == Some(Some(node))
    }
    /// Reach `to` the way `came` says, if that is cheaper than before.
    fn relax(&mut self, to: Node, came: Came) {
        if self.came.get(&to).is_some_and(|old| old.cost <= came.cost) {
            return;
        }
        if self.limit != u32::MAX && self.came.len() >= MAX_SAMPLES && !self.came.contains_key(&to)
        {
            return;
        }
        self.came.insert(to, came);
        let feet = to.feet();
        self.examined.0 = self.examined.0.min(feet);
        self.examined.1 = self.examined.1.max(feet);
        if let Mode::Jet { apex, .. } = came.mode {
            self.examined.1.y = self.examined.1.y.max(apex);
        }
        let h = self.h(to);
        // A partial endpoint must make geometric progress even when the
        // target's floor is unreachable. Height-first ranking can strand a
        // body on a spawn plate a fraction higher than the useful walkable
        // floor. Floor preference guides discovery, not the partial endpoint.
        if self.best.is_none_or(|(_, best)| h < best) {
            self.best = Some((to, h));
        }
        self.open.push(Open {
            rise: if self.prefer_goal_floor {
                (to.feet().y - self.goal.y).abs()
            } else {
                0.0
            },
            // Height can guide discovery without erasing traversal costs:
            // clearance, stable footing and takeoff time still matter.
            f: came.cost + h,
            cost: came.cost,
            node: to,
        });
    }
    /// The node a body standing (or floating) at its start begins from:
    /// `None` inside when there is none, `None` when out of budget.
    fn first_node(&self, nav: &mut Nav, ground: &Ground, body: &Body) -> Option<Option<Node>> {
        if let Some(node) = nav.node_at(ground, body, self.started)? {
            return Some(Some(node));
        }
        // Afloat: its floor is under the water, out of reach of its feet.
        if self.swims(body) && ground.wet(body, self.started) {
            let top = self.started + Vec3::Y * 0.1;
            if let Some((distance, _)) = ground.ray(top, Vec3::NEG_Y, 64.0) {
                let bottom = Vec3::new(self.started.x, top.y - distance, self.started.z);
                if let Some(node) = nav.node_at(ground, body, bottom)? {
                    return Some(Some(node));
                }
            }
        }
        // Standing on an edge or a moving thing: try the cells around the
        // feet.
        let (x, z) = cell_of(self.started);
        for (dx, dz) in NEIGHBOURS {
            let floor = nav.floor(
                ground,
                body,
                x + dx,
                z + dz,
                self.started.y + body.step * 0.5,
            )?;
            if let Some(f) = nearest(&floor, self.started.y, body) {
                return Some(Some(Node::on(x + dx, z + dz, &f)));
            }
        }
        // Standing on something the grid leaves out (a vehicle's roof,
        // another body): the floor beneath, when it can drop down to it.
        let top = self.started + Vec3::Y * 0.1;
        if let Some((distance, _)) = ground.ray(top, Vec3::NEG_Y, body.drop + 0.1) {
            let bottom = Vec3::new(self.started.x, top.y - distance, self.started.z);
            if distance > body.step
                && let Some(node) = nav.node_at(ground, body, bottom)?
            {
                return Some(Some(node));
            }
        }
        Some(None)
    }
    /// A jet leg from `node` to the goal's floor, if the body's jets reach
    /// it and the air is clear: straight up where it stands, across at the
    /// crossing height, down onto the landing.
    fn jet_edge(&mut self, ground: &Ground, body: &Body, node: Node) -> Option<(Node, Came)> {
        let jets = self.costs.jets.as_ref()?;
        let landing = self.landing.flatten()?;
        let here = *self.came.get(&node)?;
        if self.jet_tests >= MAX_JET_TESTS || landing == node || here.mode == Mode::Swim {
            return None;
        }
        let (from, to) = (node.feet(), landing.feet());
        if to.y - from.y <= body.step + STEP_SLACK {
            return None;
        }
        let apex = to.y + crate::route::JET_CLEARANCE;
        let seconds = jets.flight(from, to)?;
        if !self.launches.insert(node) {
            return None;
        }
        // Straight up, the whole body rises where it lifts off, give or take
        // how near it stands to it. Open sky over its head and its corners
        // up to the crossing height: cheap rays rule out a roofed cell, or
        // one under an edge, before the sweeps.
        let half_width = body.width * 0.5 + crate::route::TAKEOFF_TOLERANCE;
        let head = from + Vec3::Y * body.height;
        let roofed = [
            (0.0, 0.0),
            (-1.0, -1.0),
            (-1.0, 1.0),
            (1.0, -1.0),
            (1.0, 1.0),
        ]
        .into_iter()
        .any(|(x, z)| {
            let at = head + Vec3::new(x, 0.0, z) * half_width;
            ground.ray(at, Vec3::Y, apex - from.y).is_some()
        });
        if roofed {
            return None;
        }
        // Nor into someone standing over it.
        let (low, high) = (
            from + Vec3::new(-half_width, 0.1, -half_width),
            Vec3::new(from.x + half_width, apex + body.height, from.z + half_width),
        );
        if ground
            .bodies
            .iter()
            .any(|(min, max)| min.cmplt(high).all() && max.cmpgt(low).all())
        {
            return None;
        }
        self.jet_tests += 1;
        let top = Vec3::new(from.x, apex, from.z);
        let over = Vec3::new(to.x, apex, to.z);
        let clear = ground.sweep_box(half_width, body.height, from, top)
            && ground.sweep(body, top, over)
            && ground.sweep(body, over, to);
        clear.then(|| {
            (
                landing,
                Came {
                    parent: node,
                    jump: false,
                    cost: here.cost + jets.cost(seconds, from, to),
                    through: None,
                    crouch: false,
                    mode: Mode::Jet {
                        from,
                        apex,
                        seconds,
                    },
                },
            )
        })
    }
    /// The ladders `node` stands at the foot of, with the node each one
    /// steps off onto and the seconds the climb takes; none for a swimmer
    /// or a body that does not climb. `None` when the tick's samples ran
    /// out.
    fn climbs(
        &self,
        nav: &mut Nav,
        ground: &Ground,
        body: &Body,
        node: Node,
    ) -> Option<Vec<(Node, f32, Ladder)>> {
        let swum = self.came.get(&node).is_none_or(|c| c.mode == Mode::Swim);
        if !body.climbs || swum {
            return Some(Vec::new());
        }
        let feet = node.feet();
        let mut out = Vec::new();
        for ladder in nav.ladders(ground).iter() {
            let rise = ladder.top.y - ladder.foot.y;
            if rise <= body.step {
                continue;
            }
            // Up from its foot, or down from the floor at its top.
            let near = |at: Vec3, tolerance: f32| {
                Vec3::new(at.x - feet.x, 0.0, at.z - feet.z).length() <= tolerance
                    && (at.y - feet.y).abs() <= body.step + 0.3
            };
            let to = if near(ladder.foot, LADDER_FOOT_NEAR) {
                ladder.top
            } else if near(ladder.top, LADDER_TOP_NEAR) {
                ladder.foot
            } else {
                continue;
            };
            let Some(arrival) = nav.node_at(ground, body, to)? else {
                continue;
            };
            if nav.avoided(node, arrival.x, arrival.z, arrival.feet().y, body) {
                continue;
            }
            out.push((arrival, rise / ladder.speed.max(0.1) + 1.0, *ladder));
        }
        Some(out)
    }
    /// The leaps from `node` ([`Nav::leaps`]) but those avoided; none
    /// for a swimmer. `None` when the tick's samples or arcs ran out.
    fn leaps(
        &self,
        nav: &mut Nav,
        ground: &Ground,
        body: &Body,
        node: Node,
    ) -> Option<Vec<(Node, f32, bool)>> {
        let swum = self.came.get(&node).is_none_or(|c| c.mode == Mode::Swim);
        if swum || ground.floats(body, node.feet()).is_some() {
            return Some(Vec::new());
        }
        let all = nav.leaps(ground, body, node)?;
        Some(
            all.iter()
                .copied()
                .filter(|(to, _, _)| !nav.avoided(node, to.x, to.z, to.feet().y, body))
                .collect(),
        )
    }
    /// How many grid nodes the search reached, the start included.
    pub fn explored(&self) -> usize {
        self.came.len()
    }
    /// A fully exhausted frontier stayed within `radius` of its start.
    /// A time-slice or expansion limit is never evidence of confinement.
    pub fn confined(&self, radius: f32) -> bool {
        radius.is_finite()
            && radius > 0.0
            && self.bound > radius
            && self.start.is_some()
            && self.pending.is_none()
            && self.open.is_empty()
            && self
                .came
                .keys()
                .all(|node| node.feet().distance(self.started) <= radius)
    }
    /// Search on until done or the tick's sampling budget is spent.
    pub fn step(&mut self, nav: &mut Nav, ground: &Ground, body: &Body) -> Option<Found> {
        // Where a jet leg would land: the goal's own floor, or, where
        // someone stands on it (a chased enemy), the nearest floor beside
        // them at that height, so it does not come down on their head. A
        // cell's leeway keeps the braking drift of the touchdown off them.
        if self.costs.jets.is_some() && self.landing.is_none() {
            let (x, z) = cell_of(self.goal);
            let (half_width, _, _) = body.clearance(false);
            let half_width = half_width + CELL;
            let taken = |feet: Vec3| {
                let (low, high) = (
                    feet + Vec3::new(-half_width, 0.1, -half_width),
                    feet + Vec3::new(half_width, body.height, half_width),
                );
                ground
                    .bodies
                    .iter()
                    .any(|(min, max)| min.cmplt(high).all() && max.cmpgt(low).all())
            };
            let mut landing = None;
            'rings: for ring in 0..=LANDING_RING {
                let mut best: Option<(f32, Node)> = None;
                for dx in -ring..=ring {
                    for dz in -ring..=ring {
                        if dx.abs().max(dz.abs()) != ring {
                            continue;
                        }
                        let floor =
                            nav.floor(ground, body, x + dx, z + dz, self.goal.y + body.step * 0.5)?;
                        let Some(f) = nearest(&floor, self.goal.y, body).filter(|f| !f.wet) else {
                            continue;
                        };
                        let node = Node::on(x + dx, z + dz, &f);
                        let off = (dx * dx + dz * dz) as f32;
                        if !taken(node.feet()) && best.is_none_or(|(b, _)| off < b) {
                            best = Some((off, node));
                        }
                    }
                }
                if let Some((_, node)) = best {
                    landing = Some(node);
                    break 'rings;
                }
                if ring == 0 && !taken(self.goal) {
                    // The goal's own cell has no floor: no landing.
                    break;
                }
            }
            self.landing = Some(landing);
        }
        let start = match self.start {
            Some(start) => start,
            None => {
                self.walk_speed = body.motion.forward.max(f32::EPSILON);
                let Some(node) = self.first_node(nav, ground, body)? else {
                    return Some(Found::Nowhere);
                };
                self.start = Some(node);
                self.links = ground
                    .passages
                    .list
                    .iter()
                    .map(|p| {
                        let exit = p.carry.transform_point3(p.centre);
                        (p.centre, exit, Self::estimate(exit, self.goal))
                    })
                    .collect();
                let swum = self.swims(body) && ground.floats(body, node.feet()).is_some();
                self.came.insert(
                    node,
                    Came {
                        parent: node,
                        jump: false,
                        cost: 0.0,
                        through: None,
                        crouch: false,
                        mode: if swum { Mode::Swim } else { Mode::Walk },
                    },
                );
                self.open.push(Open {
                    rise: if self.prefer_goal_floor {
                        (node.feet().y - self.goal.y).abs()
                    } else {
                        0.0
                    },
                    f: self.h(node),
                    cost: 0.0,
                    node,
                });
                self.best = Some((node, self.h(node)));
                node
            }
        };
        loop {
            let node = match self.pending.take() {
                Some(node) => node,
                None => {
                    let Some(open) = self.open.pop() else {
                        return Some(self.finish(ground, body, false));
                    };
                    let g = self.came[&open.node].cost;
                    // A stale heap entry for a node since reached cheaper.
                    if open.cost > g + 1e-4 {
                        continue;
                    }
                    open.node
                }
            };
            if self.arrived(node) {
                self.best = Some((node, 0.0));
                return Some(self.finish(ground, body, true));
            }
            if self.expanded >= self.limit {
                // This node has not been expanded. A continuing consumer may
                // resume from exactly here on its next bounded planning turn.
                self.pending = Some(node);
                return Some(self.finish(ground, body, false));
            }
            if nav.expansions == 0 {
                self.pending = Some(node);
                return None;
            }
            let swims = self.swims(body);
            let Some(next) = nav.neighbours(ground, body, node, swims) else {
                self.pending = Some(node);
                return None;
            };
            let Some(leaps) = self.leaps(nav, ground, body, node) else {
                self.pending = Some(node);
                return None;
            };
            let Some(climbs) = self.climbs(nav, ground, body, node) else {
                self.pending = Some(node);
                return None;
            };
            nav.expansions -= 1;
            self.expanded += 1;
            let here = self.came[&node];
            for (to, jump, floor, through) in next {
                let within = |from: Vec3| {
                    let offset = to.feet() - from;
                    Vec3::new(offset.x, 0.0, offset.z).length() <= self.bound
                };
                if !within(start.feet()) && !self.links.iter().any(|(_, exit, _)| within(*exit)) {
                    continue;
                }
                let d = to.feet() - node.feet();
                let swim = floor.wet && swims;
                let flat_d = Vec3::new(d.x, 0.0, d.z).length();
                // Every move costs the seconds it takes the body. Through
                // an opening it is one step, wherever it lets out; a swim
                // goes at the swimmer's speed; a walk at the walk's, or the
                // crouched walk's into a crawlspace; a jump is in the air as
                // long as its hop; walking off a drop adds the fall.
                let seconds = match through {
                    Some(_) => body.seconds(CELL),
                    None if swim => {
                        let rate = self.costs.swim.unwrap_or_default();
                        body.seconds(
                            flat_d * rate.per_unit
                                + if here.mode == Mode::Swim {
                                    0.0
                                } else {
                                    rate.entry
                                },
                        )
                    }
                    None if jump => body
                        .motion
                        .hop(0.0, d.y)
                        .max(body.walk_seconds(flat_d, floor.low)),
                    None => {
                        body.walk_seconds(flat_d, floor.low) + body.motion.fall(-d.y - body.step)
                    }
                };
                let cost = here.cost
                    + seconds * self.veer(to)
                    // Keeps paths off walls, through the middle of doors.
                    + if floor.snug { body.seconds(SNUG) } else { 0.0 }
                    + if swim { 0.0 } else { body.seconds(SNUG * lateral_exposure(floor.exposed, d)) };
                self.relax(
                    to,
                    Came {
                        parent: node,
                        jump,
                        cost,
                        through,
                        crouch: floor.low,
                        mode: if swim { Mode::Swim } else { Mode::Walk },
                    },
                );
            }
            for (to, seconds, overhang) in leaps {
                let offset = to.feet() - start.feet();
                if Vec3::new(offset.x, 0.0, offset.z).length() > self.bound {
                    continue;
                }
                let d = to.feet() - node.feet();
                let flat_d = Vec3::new(d.x, 0.0, d.z).length();
                self.relax(
                    to,
                    Came {
                        parent: node,
                        jump: false,
                        // Stopping still to take off, then the leap; no
                        // quicker than walking there, so the estimate stays
                        // a lower bound.
                        cost: here.cost
                            + (body.motion.stop() + seconds).max(body.seconds(flat_d))
                            // A footprint-only landing is possible but much
                            // less stable than landing with its centre over
                            // the destination. Keep it available for ledges.
                            + if overhang { body.seconds(SNUG * 4.0) } else { 0.0 },
                        through: None,
                        crouch: false,
                        mode: Mode::Leap {
                            from: node.feet(),
                            seconds,
                        },
                    },
                );
            }
            for (to, seconds, ladder) in climbs {
                let offset = to.feet() - start.feet();
                if Vec3::new(offset.x, 0.0, offset.z).length() > self.bound {
                    continue;
                }
                self.relax(
                    to,
                    Came {
                        parent: node,
                        jump: false,
                        cost: here.cost + seconds,
                        through: None,
                        crouch: false,
                        mode: Mode::Climb {
                            from: node.feet(),
                            yaw: ladder.yaw,
                            seconds,
                        },
                    },
                );
            }
            if let Some((landing, came)) = self.jet_edge(ground, body, node) {
                self.relax(landing, came);
            }
        }
    }
    fn finish(&self, ground: &Ground, body: &Body, arrived: bool) -> Found {
        let Some((mut node, _)) = self.best else {
            return Found::Nowhere;
        };
        let mut steps = Vec::new();
        loop {
            let came = self.came[&node];
            // A walk node stands the whole body where it fits.
            let walks = came.mode == Mode::Walk && !came.jump && came.through.is_none();
            let feet = node.feet();
            steps.push(Waypoint {
                feet: walks
                    .then(|| ground.settle(body, feet, came.crouch))
                    .flatten()
                    .unwrap_or(feet),
                jump: came.jump,
                through: came.through,
                crouch: came.crouch,
                mode: came.mode,
            });
            if came.parent == node {
                break;
            }
            node = came.parent;
        }
        steps.reverse();
        // A leap takes off, and a climb starts, from where the waypoint
        // before stands.
        for i in 1..steps.len() {
            if let Mode::Leap { seconds, .. } = steps[i].mode {
                steps[i].mode = Mode::Leap {
                    from: steps[i - 1].feet,
                    seconds,
                };
            }
            if let Mode::Climb { yaw, seconds, .. } = steps[i].mode {
                steps[i].mode = Mode::Climb {
                    from: steps[i - 1].feet,
                    yaw,
                    seconds,
                };
            }
        }
        let path = simplify(steps);
        if arrived {
            Found::Path(path)
        } else {
            Found::Partial(path)
        }
    }
}

/// Drop waypoints in the middle of straight, level, jump-free runs of one
/// leg that go through no opening.
fn simplify(steps: Vec<Waypoint>) -> Vec<Waypoint> {
    let mut out: Vec<Waypoint> = Vec::with_capacity(steps.len());
    for (i, step) in steps.iter().enumerate() {
        let special = |w: &Waypoint| {
            w.jump
                || w.through.is_some()
                || w.crouch
                || matches!(
                    w.mode,
                    Mode::Jet { .. } | Mode::Leap { .. } | Mode::Climb { .. }
                )
        };
        let keep = i == 0 || i + 1 == steps.len() || special(step) || special(&steps[i + 1]) || {
            let a = step.feet - steps[i - 1].feet;
            let b = steps[i + 1].feet - step.feet;
            step.mode != steps[i - 1].mode
                || step.mode != steps[i + 1].mode
                || (a.x - b.x).abs() > 1e-3
                || (a.z - b.z).abs() > 1e-3
                || (a.y - b.y).abs() > 0.05
        };
        if keep {
            out.push(*step);
        }
    }
    // The first waypoint is where the body already stands.
    if out.len() > 1 {
        out.remove(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Body {
        Body::of(&bri_motor::player::PlayerTuning::default(), 1.0)
    }
    fn world(boxes: &[(Vec3, Vec3)]) -> PhysicsWorld {
        let mut physics = bri_physics::new_world();
        for (min, max) in boxes {
            let half = (*max - *min) * 0.5;
            let centre = (*min + *max) * 0.5;
            physics.insert_collider(
                ColliderBuilder::cuboid(half.x, half.y, half.z)
                    .translation(Vector::new(centre.x, centre.y, centre.z)),
                None,
            );
        }
        bri_physics::detect_collisions(&mut physics);
        physics
    }
    fn no_terrain(_: Vec3, _: Vec3, _: f32) -> Option<(f32, Vec3)> {
        None
    }
    static NO_PASSAGES: Passages = Passages {
        list: Vec::new(),
        closed: Vec::new(),
    };
    fn search(physics: &PhysicsWorld, from: Vec3, to: Vec3) -> (Found, Nav) {
        let ground = Ground {
            physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        let mut nav = Nav::default();
        let mut search = Search::new(from, to, 60.0);
        for _ in 0..10_000 {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &body) {
                return (found, nav);
            }
        }
        panic!("search never finished");
    }
    fn floor() -> (Vec3, Vec3) {
        (Vec3::new(-40.0, -1.0, -40.0), Vec3::new(40.0, 0.0, 40.0))
    }
    fn path(found: Found) -> Vec<Waypoint> {
        match found {
            Found::Path(p) => p,
            other => panic!("no path: {other:?}"),
        }
    }

    #[test]
    fn an_exhausted_graph_does_not_resume_as_if_it_only_ran_out_of_work() {
        let physics = world(&[
            (Vec3::new(-4.0, -1.0, -4.0), Vec3::new(4.0, 0.0, 4.0)),
            (Vec3::new(-0.2, 0.0, -4.0), Vec3::new(0.2, 10.0, 4.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        let mut nav = Nav::default();
        let mut search = Search::new(Vec3::new(-1.0, 0.0, 0.0), Vec3::X, 12.0).limited(1);
        let mut continued = false;
        loop {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &body) {
                assert!(
                    matches!(found, Found::Partial(_)),
                    "the solid partition cannot be crossed"
                );
                if search.resume() {
                    continued = true;
                    assert!(
                        !search.confined(1.0),
                        "a retained frontier is not confinement"
                    );
                } else {
                    break;
                }
            }
        }
        assert!(continued, "the first limit allowed only one expansion");
        assert!(search.came.len() <= MAX_SAMPLES);
        assert!(
            !search.confined(1.0),
            "reachable space outside the radius is not confined"
        );
        assert!(
            !search.resume(),
            "an exhausted graph remains a bounded failure"
        );
    }

    #[test]
    fn bounded_segments_can_retreat_from_a_dead_end_to_take_a_detour() {
        // The goal is just across a wall. Getting there requires walking
        // farther away first; the closest explored cell is a dead end.
        for mirrored in [false, true] {
            let sign = if mirrored { -1.0 } else { 1.0 };
            let physics = world(&[
                (Vec3::new(-6.0, -1.0, -10.0), Vec3::new(6.0, 0.0, 10.0)),
                (Vec3::new(-0.2, 0.0, -8.0), Vec3::new(0.2, 10.0, 8.0)),
            ]);
            let ground = Ground {
                physics: &physics,
                terrain: &no_terrain,
                passages: &NO_PASSAGES,
                waters: &[],
                bodies: &[],
                motions: &[],
                solid: &all_solid,
            };
            let body = body();
            let mut nav = Nav::default();
            let mut at = Vec3::new(-2.0 * sign, 0.0, 0.0);
            let to = Vec3::new(2.0 * sign, 0.0, 0.0);
            let mut arrived = false;
            for _ in 0..12 {
                let mut search = Search::new(at, to, 24.0).limited(256);
                let found = loop {
                    nav.begin_tick();
                    if let Some(found) = search.step(&mut nav, &ground, &body) {
                        if matches!(&found, Found::Partial(route)
                            if route.last().is_none_or(|end| at.distance(end.feet) <= CELL))
                            && search.resume()
                        {
                            continue;
                        }
                        break found;
                    }
                };
                let route = match found {
                    Found::Path(route) => {
                        arrived = true;
                        route
                    }
                    Found::Partial(route) => route,
                    Found::Nowhere => panic!("a supported floor must remain searchable"),
                };
                let end = route.last().expect("a reachable segment").feet;
                assert!(ground.clear(&body, end, false), "every endpoint fits");
                assert!(
                    arrived || at.distance(end) > 0.5,
                    "a bounded segment must not repeatedly return the same dead end: {at:?} -> {end:?}"
                );
                at = end;
                if arrived {
                    break;
                }
            }
            assert!(
                arrived && at.distance(to) < 1.0,
                "bounded detour ended at {at:?}"
            );
        }
    }

    #[test]
    fn a_pedestrian_cannot_route_through_a_gap_narrower_than_its_body() {
        let body = body();
        let half_gap = body.width * 0.5 - 0.05;
        let physics = world(&[
            floor(),
            (Vec3::new(-4.0, 0.0, -2.0), Vec3::new(-half_gap, 4.0, 2.0)),
            (Vec3::new(half_gap, 0.0, -2.0), Vec3::new(4.0, 4.0, 2.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        assert!(!ground.fits(&body, Vec3::ZERO, false));
        let mut nav = Nav::default();
        nav.begin_tick();
        assert!(
            nav.node_at(&ground, &body, Vec3::ZERO).unwrap().is_none(),
            "grid alignment cannot make the authoritative body narrower"
        );
    }

    #[test]
    fn a_chassis_uses_full_width_and_cannot_inherit_a_pedestrian_gap() {
        let physics = world(&[
            floor(),
            (Vec3::new(-4.0, 0.0, -2.0), Vec3::new(-1.4, 4.0, 2.0)),
            (Vec3::new(1.4, 0.0, -2.0), Vec3::new(4.0, 4.0, 2.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let mut nav = Nav::default();
        nav.begin_tick();
        assert!(nav.node_at(&ground, &body(), Vec3::ZERO).unwrap().is_some());
        let mut chassis = body();
        chassis.width = 3.0;
        chassis.conservative = true;
        chassis.bottom = 0.7;
        nav.clear();
        assert!(
            nav.node_at(&ground, &chassis, Vec3::ZERO)
                .unwrap()
                .is_none()
        );
    }

    /// The v0.2.6 driving regression, as the mechanism it broke: a
    /// chassis's wheels sink into their suspension, so its feet sit under
    /// the ground's top, and its short reach (0.2) from that height's hint
    /// band (-0.25) starts the floor ray exactly on the ground's top. That
    /// floor is its own cell's: every drive search starts from it.
    #[test]
    fn a_chassis_sunk_into_its_suspension_stands_on_the_ground_under_it() {
        let physics = world(&[floor()]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let mut chassis = body();
        chassis.width = 3.0;
        chassis.height = 2.0;
        chassis.crouch_height = 2.0;
        chassis.step = 0.2;
        chassis.jump = 0.2;
        chassis.crawl_jump = 0.2;
        chassis.conservative = true;
        chassis.bottom = 0.7;
        let feet = Vec3::new(0.0, -0.2, 0.0);
        let hint = feet.y + chassis.step * 0.5;
        let from = (hint / HINT_BAND).floor() * HINT_BAND;
        let reach = chassis.jump.max(chassis.crawl_jump);
        assert!(
            (from + reach + 0.05).abs() < 1e-4,
            "the ray starts on the ground's top"
        );
        let mut nav = Nav::default();
        nav.begin_tick();
        let node = nav.node_at(&ground, &chassis, feet).unwrap();
        assert!(node.is_some(), "the chassis's own cell has its floor");
        let mut search = Search::new(feet, Vec3::new(0.0, 0.0, -12.0), 24.0);
        for _ in 0..200 {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &chassis) {
                assert!(matches!(found, Found::Path(_)), "a drive route: {found:?}");
                return;
            }
        }
        panic!("search never finished");
    }

    #[test]
    fn a_low_spawn_plate_under_the_hull_does_not_imprison_a_chassis() {
        let physics = world(&[
            floor(),
            (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 0.2, 0.5)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let mut chassis = body();
        chassis.width = 4.0;
        chassis.height = 2.0;
        chassis.crouch_height = 2.0;
        chassis.step = 0.2;
        chassis.jump = 0.2;
        chassis.conservative = true;
        chassis.bottom = 0.8;
        let mut nav = Nav::default();
        let mut search = Search::new(Vec3::ZERO, Vec3::new(0.0, 0.0, -8.0), 16.0);
        for _ in 0..100 {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &chassis) {
                let p = path(found);
                assert!(!p.is_empty(), "the chassis must actually leave the plate");
                assert!(
                    p.last().unwrap().feet.distance(Vec3::new(0.0, 0.0, -8.0)) < 1.0,
                    "the simplified route reaches its goal: {p:?}"
                );
                assert!(
                    p.iter()
                        .all(|p| !p.jump && !p.crouch && p.through.is_none())
                );
                // Hull clearance admits a low plate, never a real wall.
                let tall = world(&[
                    floor(),
                    (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.5, 0.5)),
                ]);
                let blocked = Ground {
                    physics: &tall,
                    terrain: &no_terrain,
                    passages: &NO_PASSAGES,
                    waters: &[],
                    bodies: &[],
                    motions: &[],
                    solid: &all_solid,
                };
                nav.clear();
                nav.begin_tick();
                assert!(
                    nav.node_at(&blocked, &chassis, Vec3::ZERO)
                        .unwrap()
                        .is_none()
                );
                return;
            }
        }
        panic!("chassis route never completed");
    }

    #[test]
    fn a_low_clearance_chassis_can_leave_its_step_height_support_plate() {
        let physics = world(&[
            floor(),
            (Vec3::new(-2.0, 0.0, -2.0), Vec3::new(2.0, 0.2, 2.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let mut chassis = body();
        chassis.width = 4.8;
        chassis.height = 3.3;
        chassis.crouch_height = 3.3;
        chassis.step = 0.2;
        chassis.jump = 0.2;
        chassis.crawl_jump = 0.2;
        chassis.drop = 0.4;
        chassis.conservative = true;
        chassis.bottom = 0.04;
        for (from, to) in [
            (Vec3::Y * 0.2, Vec3::NEG_Z * 10.0),
            (Vec3::NEG_Z * 10.0, Vec3::Y * 0.2),
        ] {
            let mut nav = Nav::default();
            nav.unmetered();
            let mut search = Search::new(from, to, 24.0).unlimited();
            let found = loop {
                if let Some(found) = search.step(&mut nav, &ground, &chassis) {
                    break found;
                }
            };
            let route = path(found);
            assert!(!route.is_empty());
            assert!(
                route.last().unwrap().feet.distance(to) < 1.0,
                "the wheel-supported transition connects both floors: {route:?}"
            );
            assert!(
                route
                    .iter()
                    .all(|p| !p.jump && !p.crouch && p.through.is_none())
            );
        }
        let tall = world(&[
            floor(),
            (Vec3::new(-2.0, 0.0, -2.0), Vec3::new(2.0, 1.0, 2.0)),
        ]);
        let blocked = Ground {
            physics: &tall,
            ..ground
        };
        assert!(
            !blocked.fits(&chassis, Vec3::ZERO, false),
            "real walls still block the full footprint"
        );
    }

    #[test]
    fn open_ground_is_a_straight_line() {
        let physics = world(&[floor()]);
        let (found, _) = search(
            &physics,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
        );
        let p = path(found);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!((p[0].feet - Vec3::new(10.0, 0.0, 0.0)).length() < 0.8);
    }

    #[test]
    fn walls_are_walked_around_through_the_door() {
        // A wall along x = 5 from z = -20 to 20, with a 2-unit door at z = 10.
        let physics = world(&[
            floor(),
            (Vec3::new(5.0, 0.0, -20.0), Vec3::new(5.5, 4.0, 9.0)),
            (Vec3::new(5.0, 0.0, 11.0), Vec3::new(5.5, 4.0, 20.0)),
        ]);
        let (found, _) = search(&physics, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        let p = path(found);
        // Where the path crosses the wall's line, it is in the door's middle.
        let mut at = Vec3::ZERO;
        let crossing = std::iter::once(at)
            .chain(p.iter().map(|w| w.feet))
            .collect::<Vec<_>>()
            .windows(2)
            .find_map(|s| {
                let (a, b) = (s[0], s[1]);
                (a.x < 5.25 && b.x >= 5.25).then(|| a.z + (b.z - a.z) * (5.25 - a.x) / (b.x - a.x))
            })
            .expect("crosses the wall");
        at.z = crossing;
        assert!(
            (at.z - 10.0).abs() <= 0.3,
            "through the door's middle: {crossing} {p:?}"
        );
        assert!(p.iter().all(|w| !w.jump));
    }

    #[test]
    fn a_low_ledge_is_stepped_and_a_tall_one_jumped() {
        let physics = world(&[
            floor(),
            (Vec3::new(3.0, 0.0, -2.0), Vec3::new(6.0, 0.6, 2.0)),
            (Vec3::new(6.0, 0.0, -2.0), Vec3::new(9.0, 2.6, 2.0)),
        ]);
        let (found, _) = search(&physics, Vec3::ZERO, Vec3::new(7.5, 2.6, 0.0));
        let p = path(found);
        let last = p.last().unwrap();
        assert!((last.feet.y - 2.6).abs() < 0.11, "{p:?}");
        assert_eq!(
            p.iter().filter(|w| w.jump).count(),
            1,
            "one jump, onto the tall block: {p:?}"
        );
    }

    #[test]
    fn a_body_walks_off_a_small_support_without_a_fictitious_jump() {
        let tuning = bri_motor::player::PlayerTuning {
            width: 1.76,
            stand_height: 4.0,
            crouch_height: 2.56,
            step_height: 1.28,
            jump_speed: 0.0,
            gravity: 60.0,
            ..Default::default()
        };
        let body = Body::of(&tuning, 1.0);
        let support = (Vec3::new(-0.4, 0.0, -0.4), Vec3::new(0.4, 1.6, 0.4));
        for rail in [false, true] {
            let mut boxes = vec![floor(), support];
            if rail {
                // Above the motor's step, all the way round the support.
                boxes.extend([
                    (Vec3::new(1.0, 0.0, -2.0), Vec3::new(1.2, 4.0, 2.0)),
                    (Vec3::new(-1.2, 0.0, -2.0), Vec3::new(-1.0, 4.0, 2.0)),
                    (Vec3::new(-2.0, 0.0, 1.0), Vec3::new(2.0, 4.0, 1.2)),
                    (Vec3::new(-2.0, 0.0, -1.2), Vec3::new(2.0, 4.0, -1.0)),
                ]);
            }
            let mut physics = world(&boxes);
            let ground = Ground {
                physics: &physics,
                terrain: &no_terrain,
                passages: &NO_PASSAGES,
                waters: &[],
                bodies: &[],
                motions: &[],
                solid: &all_solid,
            };
            let mut nav = Nav::default();
            nav.unmetered();
            let mut search = Search::new(Vec3::new(0.0, 1.6, 0.0), Vec3::new(8.0, 0.0, 0.0), 16.0);
            let found = search
                .step(&mut nav, &ground, &body)
                .expect("unmetered search");
            if rail {
                assert!(
                    !matches!(found, Found::Path(_)),
                    "walked through a rail: {found:?}"
                );
            } else {
                let route = path(found);
                assert!(route.iter().all(|w| !w.jump), "{route:?}");
                assert!(
                    route
                        .last()
                        .unwrap()
                        .feet
                        .distance(Vec3::new(8.0, 0.0, 0.0))
                        < 1.0
                );
                let mut player = bri_motor::player::Player::spawn(
                    &mut physics,
                    1,
                    Vec3::new(0.0, 1.7, 0.0),
                    tuning.clone(),
                )
                .unwrap();
                for _ in 0..240 {
                    player
                        .step(
                            &mut physics,
                            bri_motor::player::MoveInput {
                                forward: 1.0,
                                yaw: std::f32::consts::FRAC_PI_2,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    physics.step();
                }
                let feet = Vec3::from(player.state().feet);
                assert!(
                    feet.x > 4.0 && feet.y.abs() < 0.1,
                    "ordinary walking must actually leave the support: {feet}"
                );
            }
        }
    }

    #[test]
    fn a_wall_too_tall_to_jump_with_no_way_round_gives_a_partial_path() {
        let physics = world(&[
            floor(),
            (Vec3::new(5.0, 0.0, -40.0), Vec3::new(5.5, 8.0, 40.0)),
        ]);
        let (found, _) = search(&physics, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        match found {
            Found::Partial(p) => {
                let end = p.last().unwrap().feet;
                assert!(end.x < 5.0 && end.x > 3.5, "stops at the wall: {end:?}");
            }
            other => panic!("expected a partial path, got {other:?}"),
        }
    }

    #[test]
    fn a_low_ceiling_blocks_and_changes_are_forgotten_locally() {
        // A slab at knee height over a corridor: no way under it, even
        // crouched.
        let slab = (Vec3::new(4.0, 0.8, -40.0), Vec3::new(6.0, 4.0, 40.0));
        let physics = world(&[floor(), slab]);
        let (found, mut nav) = search(&physics, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert!(matches!(found, Found::Partial(_)), "{found:?}");
        let before = nav.len();
        // Removing the slab invalidates only samples near it.
        let physics = world(&[floor()]);
        nav.invalidate(slab.0, slab.1, &body());
        let kept = nav.len();
        assert!(kept < before && kept > 0, "{kept} of {before} kept");
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let mut search = Search::new(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), 60.0);
        let found = loop {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &body()) {
                break found;
            }
        };
        assert!(matches!(found, Found::Path(_)), "{found:?}");
    }

    /// One brick's box forgets the columns over it, whatever the cache
    /// holds: the keys it names are removed one by one rather than by a
    /// walk over every column (v0.2.10 performance waste audit, finding
    /// 10).
    #[test]
    fn a_small_change_forgets_only_its_own_columns() {
        let mut nav = Nav::default();
        for x in -150..150 {
            for z in -150..150 {
                nav.floors.insert((x, z, 0), Floors::from([]));
            }
        }
        let before = nav.len();
        nav.invalidate(
            Vec3::new(20.0, -1.0, 20.0),
            Vec3::new(21.0, 0.0, 21.0),
            &body(),
        );
        let body = body();
        let across = sample_reach(&body);
        let (x0, x1) = (
            ((20.0 - across) / CELL).ceil() as i32,
            ((21.0 + across) / CELL).floor() as i32,
        );
        let columns = ((x1 - x0 + 1) * (x1 - x0 + 1)) as u64;
        assert_eq!(
            nav.forgotten, columns,
            "forgot {} of {before}",
            nav.forgotten
        );
        assert_eq!(nav.len() as u64, before as u64 - columns);
        // A change over everything still empties the cache.
        nav.invalidate(Vec3::splat(-100.0), Vec3::splat(100.0), &body);
        assert!(nav.is_empty());
    }

    /// Every column whose sample a brick changes is one its box forgets:
    /// the narrow reach leaves out only columns that sample the same with
    /// the brick or without it, wherever it sits against the cells.
    #[test]
    fn a_change_forgets_every_column_it_alters() {
        let body = body();
        let base = world(&[floor()]);
        for (i, offset) in [0.0, 0.1, 0.13, 0.25, 0.37].into_iter().enumerate() {
            for size in [
                Vec3::new(0.5, 0.2, 0.5),
                Vec3::new(1.0, 1.2, 0.25),
                Vec3::new(0.25, 3.0, 2.0),
            ] {
                let min = Vec3::new(2.0 + offset, 0.0, -1.0 + offset * 0.5);
                let brick = (min, min + size);
                let built = world(&[floor(), brick]);
                let mut nav = Nav::default();
                for x in -4..16 {
                    for z in -10..10 {
                        nav.floors.insert((x, z, 0), Floors::from([]));
                    }
                }
                nav.invalidate(brick.0, brick.1, &body);
                let ground = |physics| Ground {
                    physics,
                    terrain: &no_terrain,
                    passages: &NO_PASSAGES,
                    waters: &[],
                    bodies: &[],
                    motions: &[],
                    solid: &all_solid,
                };
                for x in -4..16 {
                    for z in -10..10 {
                        let before = sample(&ground(&base), &body, x, z, 0.0);
                        let after = sample(&ground(&built), &body, x, z, 0.0);
                        assert!(
                            before == after || !nav.floors.contains_key(&(x, z, 0)),
                            "case {i} {size:?}: column {x},{z} changed but was kept: \
                             {before:?} -> {after:?}"
                        );
                    }
                }
            }
        }
    }

    /// A wall with a window up it too low to stand in: the only way on is
    /// a jump that crouches in the air, as high as the body was measured to
    /// get into one; set higher than that, there is no way.
    #[test]
    fn a_window_up_a_wall_is_jumped_into_crouching() {
        let wall = |sill: f32| {
            let top = sill + body().crouch_height + 0.3;
            world(&[
                floor(),
                (Vec3::new(4.0, 0.0, -40.0), Vec3::new(6.0, sill, 40.0)),
                (Vec3::new(4.0, top, -40.0), Vec3::new(6.0, 8.0, 40.0)),
            ])
        };
        let sill = body().crawl_jump - 0.3;
        assert!(sill > body().step + 0.5, "{sill}");

        let p = path(search(&wall(sill), Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)).0);
        assert!(
            p.iter()
                .any(|w| w.jump && w.crouch && (w.feet.y - sill).abs() < 0.1),
            "jumped into the window crouching: {p:?}"
        );
        let (found, _) = search(
            &wall(body().crawl_jump + 0.5),
            Vec3::ZERO,
            Vec3::new(10.0, 0.0, 0.0),
        );
        assert!(matches!(found, Found::Partial(_)), "{found:?}");
    }

    /// Under a slab at head height a body fits only crouched: the path
    /// crawls under it, its waypoints there saying to crouch; with a door
    /// close by, it walks round upright instead.
    #[test]
    fn a_crawlspace_is_crawled_unless_a_door_is_near() {
        let slab = (Vec3::new(4.0, 1.6, -40.0), Vec3::new(6.0, 4.0, 40.0));
        let physics = world(&[floor(), slab]);
        let p = path(search(&physics, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)).0);
        let under = |w: &Waypoint| (4.0..=6.0).contains(&w.feet.x);
        assert!(p.iter().any(under), "under the slab: {p:?}");
        assert!(
            p.iter().filter(|w| under(w)).all(|w| w.crouch),
            "crouched under it: {p:?}"
        );
        assert!(
            p.iter().filter(|w| w.feet.x > 6.5).all(|w| !w.crouch),
            "upright again past it: {p:?}"
        );
        // A gap in the slab a step aside: walked through upright.
        let physics = world(&[
            floor(),
            (slab.0, Vec3::new(6.0, 4.0, 0.5)),
            (Vec3::new(4.0, 1.6, 2.5), slab.1),
        ]);
        let p = path(search(&physics, Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)).0);
        assert!(p.iter().all(|w| !w.crouch), "walked the gap: {p:?}");
    }

    /// A crawlspace floor as high as the crouched step was measured to
    /// climb in open air is not trusted to be walked up under a roof: it is
    /// jumped onto (crouching in the air), while a low one is still walked.
    #[test]
    fn a_crawlspace_floor_at_the_step_limit_is_jumped_not_walked() {
        let onto = |rise: f32| {
            // A block `rise` high from x = 4 to 12, a roof 2 over it.
            let physics = world(&[
                floor(),
                (Vec3::new(4.0, -1.0, -40.0), Vec3::new(12.0, rise, 40.0)),
                (
                    Vec3::new(4.0, rise + 2.0, -40.0),
                    Vec3::new(12.0, rise + 6.0, 40.0),
                ),
            ]);
            let p = path(search(&physics, Vec3::ZERO, Vec3::new(8.0, rise, 0.0)).0);
            p.into_iter()
                .find(|w| w.crouch)
                .unwrap_or_else(|| panic!("no crawl onto a {rise} high block"))
        };
        let limit = body().step;
        assert!(onto(limit).jump, "a block {limit} high is jumped onto");
        assert!(!onto(0.4).jump, "a low block is walked up");
    }

    /// The sweeps that clear a drop or a jump edge are made once per edge
    /// per grid, not once per search: a second search over the same
    /// ground, by this bot or another sharing the grid, takes the same
    /// path with no new sweep, and a change on the edge forgets it.
    #[test]
    fn drop_and_jump_edges_are_swept_once_per_grid() {
        // A block 1.5 high from x = 4 to 12: down off it is a drop, up
        // onto it a jump.
        let physics = world(&[
            floor(),
            (Vec3::new(4.0, -1.0, -40.0), Vec3::new(12.0, 1.5, 40.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        let mut nav = Nav::default();
        let route = |nav: &mut Nav, from: Vec3, to: Vec3| {
            let mut search = Search::new(from, to, 60.0);
            loop {
                nav.begin_tick();
                if let Some(found) = search.step(nav, &ground, &body) {
                    return path(found);
                }
            }
        };
        let (top, bottom) = (Vec3::new(8.0, 1.5, 0.0), Vec3::new(-8.0, 0.0, 0.0));
        let down = route(&mut nav, top, bottom);
        assert!(down.len() > 1, "{down:?}");
        let swept = nav.edged;
        assert!(swept > 0, "a drop off the block is swept");
        assert_eq!(route(&mut nav, top, bottom), down);
        assert_eq!(nav.edged, swept, "the same route sweeps no edge again");
        let up = route(&mut nav, bottom, top);
        assert!(up.iter().any(|w| w.jump), "{up:?}");
        let swept = nav.edged;
        assert!(swept > 0);
        assert_eq!(route(&mut nav, bottom, top), up);
        assert_eq!(nav.edged, swept, "the same climb sweeps no edge again");
        // A brick laid on the block's edge forgets the edges over it.
        nav.invalidate(Vec3::new(3.0, 1.5, -1.0), Vec3::new(5.0, 2.0, 1.0), &body);
        route(&mut nav, top, bottom);
        assert!(nav.edged > swept, "a change on the edge is swept again");
        // A brick far from the route forgets none.
        let swept = nav.edged;
        nav.invalidate(
            Vec3::new(30.0, 0.0, 30.0),
            Vec3::new(32.0, 2.0, 32.0),
            &body,
        );
        route(&mut nav, top, bottom);
        assert_eq!(nav.edged, swept, "a change elsewhere forgets no edge");
    }

    /// How much the edge cache saves over rubble: a floor strewn with
    /// blocks of every height a body steps, jumps and drops between, and
    /// a crowd of searches across it sharing one grid, as bots share
    /// theirs. Prints the edges swept and the time with the cache against
    /// a grid that forgets its edges before every search (every other
    /// cache kept), which is what every search did before.
    /// `cargo test --release -p bri-sim --lib rubble_edge_sweeps -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, printed"]
    fn rubble_edge_sweeps_are_shared_between_searches() {
        // A fixed scatter of blocks: 0.5 to 2.5 high, 1 to 3 across, over
        // a 60 x 60 floor, from a small linear congruential sequence so
        // every run sees the same rubble.
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as f32 / (1u64 << 31) as f32
        };
        let mut boxes = vec![(Vec3::new(-40.0, -1.0, -40.0), Vec3::new(40.0, 0.0, 40.0))];
        for _ in 0..220 {
            let at = Vec3::new(next() * 60.0 - 30.0, 0.0, next() * 60.0 - 30.0);
            let size = Vec3::new(1.0 + next() * 2.0, 0.5 + next() * 2.0, 1.0 + next() * 2.0);
            boxes.push((
                at - Vec3::new(size.x, 1.0, size.z) * 0.5,
                at + Vec3::new(size.x, size.y, size.z) * 0.5,
            ));
        }
        let physics = world(&boxes);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        // Searches between corners and across the middle, as a crowd
        // would route: 32 of them, each pair both ways.
        let spots: Vec<Vec3> = (0..8)
            .map(|k| {
                let a = k as f32 / 8.0 * std::f32::consts::TAU;
                Vec3::new(a.cos() * 27.0, 0.0, a.sin() * 27.0)
            })
            .collect();
        let routes: Vec<(Vec3, Vec3)> = (0..32)
            .map(|k| (spots[k % 8], spots[(k * 3 + 4) % 8]))
            .collect();
        let run = |forget: bool| {
            let mut nav = Nav::default();
            let started = std::time::Instant::now();
            let mut found = 0;
            let mut ticks = 0u64;
            for &(from, to) in &routes {
                if forget {
                    nav.edges.clear();
                }
                let mut search = Search::new(from, to, 60.0);
                loop {
                    nav.begin_tick_for(32);
                    ticks += 1;
                    if let Some(f) = search.step(&mut nav, &ground, &body) {
                        found += usize::from(matches!(f, Found::Path(_)));
                        break;
                    }
                }
            }
            (
                started.elapsed().as_secs_f64() * 1e3,
                nav.edged,
                nav.sampled,
                nav.swept,
                found,
                ticks,
            )
        };
        // Warm the physics once.
        run(false);
        for round in 0..3 {
            let cached = run(false);
            let forgot = run(true);
            eprintln!(
                "round {round}: cached ms={:.1} edge_sweeps={} floor_samples={} arc_sweeps={} paths={}/{} ticks={}; forgetting ms={:.1} edge_sweeps={} floor_samples={} arc_sweeps={} paths={}/{} ticks={}",
                cached.0,
                cached.1,
                cached.2,
                cached.3,
                cached.4,
                routes.len(),
                cached.5,
                forgot.0,
                forgot.1,
                forgot.2,
                forgot.3,
                forgot.4,
                routes.len(),
                forgot.5,
            );
        }
    }

    /// The search with a body of its own.
    fn search_as(physics: &PhysicsWorld, body: &Body, from: Vec3, to: Vec3) -> Found {
        let ground = Ground {
            physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let mut nav = Nav::default();
        let mut search = Search::new(from, to, 60.0);
        loop {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, body) {
                return found;
            }
        }
    }

    /// Off a roof higher than it walks off, a body is stuck up there; one
    /// whose jets break the fall (a deep `drop`) walks off its edge.
    #[test]
    fn a_body_with_a_deep_drop_walks_off_a_high_roof() {
        let physics = world(&[
            floor(),
            (Vec3::new(-6.0, 0.0, -6.0), Vec3::new(6.0, 20.0, 6.0)),
        ]);
        let (from, to) = (Vec3::new(0.0, 20.0, 0.0), Vec3::new(14.0, 0.0, 0.0));
        assert!(
            !matches!(search_as(&physics, &body(), from, to), Found::Path(_)),
            "a walker cannot get down"
        );
        let jetter = Body {
            drop: 32.0,
            ..body()
        };
        let end = path(search_as(&physics, &jetter, from, to))
            .last()
            .unwrap()
            .feet;
        assert!(end.distance(to) < 1.0, "down by the drop: {end:?}");
    }

    /// A deep drop lists the first floor below a walked drop, not every
    /// storey beneath it: a body falling off an edge lands on that one.
    #[test]
    fn a_deep_drop_samples_only_the_first_storey_below() {
        let mut boxes = vec![floor()];
        for storey in 1..=8 {
            let y = storey as f32 * 3.0;
            boxes.push((Vec3::new(-6.0, y - 0.4, -6.0), Vec3::new(6.0, y, 6.0)));
        }
        let physics = world(&boxes);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let jetter = Body {
            drop: 32.0,
            ..body()
        };
        let floors = sample(&ground, &jetter, 0, 0, 24.0);
        let ys: Vec<f32> = floors.iter().map(|f| f.y).collect();
        assert_eq!(
            ys.len(),
            3,
            "the roof, one storey within the walked drop, one below: {ys:?}"
        );
    }

    /// Two equal ways round a wall: a seeded search ([`Costs::veer`]) takes
    /// one or the other by its seed, the same each time for one seed.
    #[test]
    fn seeded_searches_spread_over_equal_ways() {
        let physics = world(&[
            floor(),
            (Vec3::new(-0.5, 0.0, -6.0), Vec3::new(0.5, 4.0, 6.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let side = |veer: u64| {
            let costs = crate::route::Costs {
                veer,
                ..Default::default()
            };
            let mut nav = Nav::default();
            let mut search = Search::with(
                Vec3::new(-10.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                60.0,
                costs,
            );
            let found = loop {
                nav.begin_tick();
                if let Some(found) = search.step(&mut nav, &ground, &body()) {
                    break found;
                }
            };
            let z: f32 = path(found).iter().map(|w| w.feet.z).sum();
            z > 0.0
        };
        let sides: Vec<bool> = (1..=24u64)
            .map(|seed| side((seed * 0x9e37_79b9) | 1))
            .collect();
        assert!(
            sides.iter().any(|s| *s) && sides.iter().any(|s| !*s),
            "{sides:?}"
        );
        assert_eq!(side(7), side(7));
    }

    /// Every move costs the seconds it takes the body: crawling under a
    /// slab or walking round through a gap in it is chosen by the body's
    /// own crouched and upright speeds, with no rate set for crawling.
    #[test]
    fn a_crawl_or_a_walk_round_is_chosen_by_the_time_each_takes() {
        // A slab 2 across, low enough to crawl under, with a door 6 aside.
        let door = 6.0;
        let physics = world(&[
            floor(),
            (Vec3::new(4.0, 1.6, -40.0), Vec3::new(6.0, 4.0, door - 1.0)),
            (Vec3::new(4.0, 1.6, door + 1.0), Vec3::new(6.0, 4.0, 40.0)),
        ]);
        let crawls = |crouch_forward: f32| {
            let mut body = body();
            body.motion.crouch_forward = crouch_forward;
            let p = path(search_as(
                &physics,
                &body,
                Vec3::ZERO,
                Vec3::new(10.0, 0.0, 0.0),
            ));
            p.iter().any(|w| w.crouch)
        };
        let walk = body().motion.forward;
        // Crawling as fast as walking: straight under, never round.
        assert!(crawls(walk));
        // Crawling at a tenth of a walk: round through the door.
        assert!(!crawls(walk / 10.0));
        // The stock body: crawling 2 across at its crouched speed takes
        // less than the 12 more it walks to the door and back.
        assert!(crawls(body().motion.crouch_forward));
    }

    /// Floating plate treads with open risers, each overlapping the next:
    /// the spot a body fits on a tread, behind the overhang of the one
    /// above, is narrower than a cell and off its centre. The route stands
    /// the body there, and every waypoint is a place it fits.
    #[test]
    fn overlapping_open_treads_are_climbed_where_the_body_fits_on_each() {
        for (rise, run) in [
            (0.6, 0.5),
            (0.6, 0.75),
            (0.8, 0.5),
            (0.8, 0.75),
            (1.0, 0.75),
        ] {
            let depth = 1.0;
            let mut boxes = vec![floor()];
            for i in 0..6 {
                let y = rise * (i as f32 + 1.0);
                let x = 2.0 + run * i as f32;
                boxes.push((Vec3::new(x, y - 0.2, 0.0), Vec3::new(x + depth, y, 2.0)));
            }
            let top = rise * 7.0;
            let x = 2.0 + run * 6.0;
            boxes.push((Vec3::new(x, top - 0.2, 0.0), Vec3::new(x + 4.0, top, 2.0)));
            let physics = world(&boxes);
            let goal = Vec3::new(x + 2.0, top, 1.0);
            let p = path(search(&physics, Vec3::new(-1.0, 0.0, 1.0), goal).0);
            let ground = Ground {
                physics: &physics,
                terrain: &no_terrain,
                passages: &NO_PASSAGES,
                waters: &[],
                bodies: &[],
                motions: &[],
                solid: &all_solid,
            };
            for w in &p {
                assert!(
                    ground.clear(&body(), w.feet + Vec3::Y * 0.01, w.crouch),
                    "rise {rise} run {run}: {w:?} stands in a tread"
                );
            }
        }
    }

    /// A body crouched under a roof too low to stand under, on whatever it
    /// stands on, always has a start: the floor under its feet, not the
    /// roof's top above it.
    #[test]
    fn a_body_under_a_low_roof_starts_from_where_it_crouches() {
        let body = body();
        for roof in [body.crouch_height + 0.3, body.height - 0.2] {
            let physics = world(&[
                floor(),
                (Vec3::new(-2.0, roof, -2.0), Vec3::new(2.0, roof + 0.2, 2.0)),
            ]);
            let p = path(search(&physics, Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)).0);
            assert!(
                p.iter().all(|w| w.feet.y < roof),
                "roof {roof}: out from under it, not over it: {p:?}"
            );
        }
    }

    /// A column holds every floor a body reaches in it: a thin roof over a
    /// crawlspace is two floors, the crawlspace (crouched) and the roof's
    /// top, as sampled from beside them.
    #[test]
    fn a_column_holds_every_floor_a_body_reaches() {
        let body = body();
        let roof = body.crouch_height + 0.3;
        let physics = world(&[
            floor(),
            (Vec3::new(2.0, roof, -2.0), Vec3::new(4.0, roof + 0.2, 2.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let (x, z) = cell_of(Vec3::new(3.0, 0.0, 0.0));
        let floors = sample(&ground, &body, x, z, 0.0);
        assert_eq!(floors.len(), 2, "{floors:?}");
        assert!(!floors[0].low && (floors[0].y - (roof + 0.2)).abs() < 0.01);
        assert!(floors[1].low && floors[1].y.abs() < 0.01);
    }

    #[test]
    fn the_tick_budget_grows_with_the_crowd_in_groups() {
        let mut nav = Nav::default();
        for (bots, groups) in [(0, 1), (1, 1), (16, 1), (17, 2), (32, 2), (64, 4)] {
            nav.begin_tick_for(bots);
            assert_eq!(nav.budget, SAMPLES_PER_TICK * groups, "{bots} bots");
            assert_eq!(nav.expansions, EXPANSIONS_PER_TICK * groups, "{bots} bots");
            assert_eq!(nav.arc_budget, ARCS_PER_TICK * groups, "{bots} bots");
        }
    }

    #[test]
    fn searches_spend_at_most_the_tick_budget() {
        let physics = world(&[floor()]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        let mut nav = Nav::default();
        let mut search = Search::new(Vec3::ZERO, Vec3::new(30.0, 0.0, 20.0), 60.0);
        let mut ticks = 0;
        loop {
            nav.begin_tick();
            let before = nav.sampled;
            let done = search.step(&mut nav, &ground, &body);
            assert!(nav.sampled - before <= u64::from(SAMPLES_PER_TICK));
            ticks += 1;
            if done.is_some() {
                break;
            }
        }
        assert!(ticks > 1, "a long path takes several ticks");
    }

    #[test]
    fn stairs_are_climbed_and_the_same_search_is_deterministic() {
        // Five 0.6-high steps, 1 unit deep, up to a landing.
        let mut boxes = vec![floor()];
        for i in 0..5 {
            let x = 3.0 + i as f32;
            boxes.push((
                Vec3::new(x, 0.0, -3.0),
                Vec3::new(x + 1.0, 0.6 * (i + 1) as f32, 3.0),
            ));
        }
        boxes.push((Vec3::new(8.0, 0.0, -3.0), Vec3::new(14.0, 3.0, 3.0)));
        let physics = world(&boxes);
        let a = path(search(&physics, Vec3::ZERO, Vec3::new(12.0, 3.0, 0.0)).0);
        let b = path(search(&physics, Vec3::ZERO, Vec3::new(12.0, 3.0, 0.0)).0);
        assert_eq!(a, b);
        assert!(a.iter().all(|w| !w.jump), "stairs need no jump: {a:?}");
        assert!((a.last().unwrap().feet.y - 3.0).abs() < 0.11);
    }

    #[test]
    fn elevation_order_keeps_directed_stairs_budgets_and_unreachable_floor_evidence() {
        let mut boxes = vec![floor()];
        for i in 0..8 {
            let x = 3.0 + i as f32;
            boxes.push((
                Vec3::new(x, 0.0, -3.0),
                Vec3::new(x + 1.0, 0.6 * (i + 1) as f32, 3.0),
            ));
        }
        boxes.push((Vec3::new(11.0, 0.0, -3.0), Vec3::new(17.0, 4.8, 3.0)));
        let stairs = world(&boxes);
        let isolated = world(&[(Vec3::new(-4.0, -1.0, -4.0), Vec3::new(4.0, 0.0, 4.0))]);
        let body = body();
        for (physics, from, to, reachable) in [
            (&stairs, Vec3::ZERO, Vec3::new(14.0, 4.8, 0.0), true),
            (&stairs, Vec3::new(14.0, 4.8, 0.0), Vec3::ZERO, true),
            (&isolated, Vec3::ZERO, Vec3::Y * 10.0, false),
        ] {
            let ground = Ground {
                physics,
                terrain: &no_terrain,
                passages: &NO_PASSAGES,
                waters: &[],
                bodies: &[],
                motions: &[],
                solid: &all_solid,
            };
            let mut nav = Nav::default();
            let mut search = Search::new(from, to, 40.0)
                .prefer_goal_floor()
                .limited(EXPANSIONS_PER_TICK);
            let mut result = None;
            for _ in 0..10_000 {
                nav.begin_tick();
                let samples = nav.sampled;
                let arcs = nav.swept;
                let found = search.step(&mut nav, &ground, &body);
                assert!(nav.sampled - samples <= u64::from(SAMPLES_PER_TICK));
                assert!(nav.swept - arcs <= u64::from(ARCS_PER_TICK));
                if let Some(found) = found {
                    if matches!(found, Found::Partial(_)) && search.resume() {
                        continue;
                    }
                    result = Some(found);
                    break;
                }
            }
            let result = result.expect("a bounded graph must terminate");
            assert_eq!(
                matches!(result, Found::Path(_)),
                reachable,
                "{from:?} -> {to:?}: {result:?}"
            );
            if !reachable {
                assert!(
                    search.exhausted(),
                    "a search window is not an unreachable floor proof"
                );
                assert!(!search.can_resume());
            }
        }
    }

    #[test]
    fn slope_takeoffs_do_not_inherit_flat_floor_jump_height() {
        let body = body();
        let flat = world(&[floor()]);
        let goal = Vec3::new(0., 3., -2.);
        assert!(
            body.leaps.seconds(3., 2.).is_some(),
            "the flat-floor measurement admits this leap"
        );
        assert!(open_ground(&flat).sweep_arc(&body, Vec3::ZERO, goal));
        let angle = std::f32::consts::FRAC_PI_4;
        let mut slope = bri_physics::new_world();
        slope.insert_collider(
            ColliderBuilder::cuboid(8., 0.2, 8.)
                .rotation(Vector::new(0., 0., angle))
                .translation(Vector::new(0., -0.2 / angle.cos(), 0.)),
            None,
        );
        bri_physics::detect_collisions(&mut slope);
        let ground = open_ground(&slope);
        let (from, normal) = ground
            .support_contact(&body, Vec3::ZERO, false, body.step + STEP_SLACK)
            .unwrap();
        assert!((normal.y - angle.cos()).abs() < 1e-4);
        assert!(
            !ground.sweep_arc(&body, from, from + goal),
            "the same motor cannot supply flat-floor height from this slope"
        );
    }

    #[test]
    fn a_wide_stair_route_prefers_a_supported_middle_over_an_exposed_edge() {
        let mut boxes = vec![floor()];
        for i in 0..8 {
            let x = 3.0 + i as f32;
            boxes.push((
                Vec3::new(x, 0.0, -3.0),
                Vec3::new(x + 1.0, 0.6 * (i + 1) as f32, 3.0),
            ));
        }
        boxes.push((Vec3::new(11.0, 0.0, -3.0), Vec3::new(17.0, 4.8, 3.0)));
        let physics = world(&boxes);
        let start = Vec3::new(0.0, 0.0, 2.3);
        let goal = Vec3::new(15.0, 4.8, 2.3);
        for floor_hint in [false, true] {
            let mut nav = Nav::default();
            let mut search = Search::new(start, goal, 60.0);
            if floor_hint {
                search = search.prefer_goal_floor();
            }
            let route = path(loop {
                nav.begin_tick();
                if let Some(found) = search.step(&mut nav, &open_ground(&physics), &body()) {
                    break found;
                }
            });
            let middle: Vec<_> = route
                .iter()
                .filter(|w| w.feet.x >= 5.0 && w.feet.x <= 9.0)
                .collect();
            assert!(
                !middle.is_empty(),
                "route should climb the steps: {route:?}"
            );
            assert!(
                middle.iter().all(|w| w.feet.z.abs() <= 1.8),
                "a wide stair has a safer middle than its exposed edge: {route:?}"
            );
            let pulled = pull(
                &open_ground(&physics),
                &Nav::default(),
                &body(),
                start,
                route,
            );
            let crossing = std::iter::once(start)
                .chain(pulled.iter().map(|w| w.feet))
                .collect::<Vec<_>>()
                .windows(2)
                .find_map(|p| {
                    (p[0].x <= 7.0 && p[1].x >= 7.0 && p[1].x > p[0].x)
                        .then(|| p[0].lerp(p[1], (7.0 - p[0].x) / (p[1].x - p[0].x)))
                })
                .expect("pulled route crosses the stairs");
            assert!(
                crossing.z.abs() <= 1.8,
                "pull must retain the safer lane: {pulled:?}"
            );
        }
    }

    #[test]
    fn a_jet_leg_lands_beside_someone_standing_on_its_goal() {
        // A 6-high platform with nothing to climb, and someone on it, in a
        // yard small enough for the search to spend its budget there.
        let physics = world(&[
            (Vec3::new(0.0, -1.0, -6.0), Vec3::new(20.0, 0.0, 6.0)),
            (Vec3::new(10.0, 0.0, -3.0), Vec3::new(15.0, 6.0, 3.0)),
        ]);
        let goal = Vec3::new(12.25, 6.0, 0.25);
        let t = bri_motor::player::PlayerTuning::default();
        let half = t.width * 0.5;
        let bodies = [(
            goal - Vec3::new(half, 0.0, half),
            goal + Vec3::new(half, t.stand_height, half),
        )];
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &bodies,
            motions: &[],
            solid: &all_solid,
        };
        let costs = crate::route::Costs {
            jets: crate::route::Jets::of(&t, t.max_energy, 1.0),
            ..Default::default()
        };
        let mut nav = Nav::default();
        let mut search = Search::with(Vec3::new(4.0, 0.0, 0.25), goal, 60.0, costs);
        let found = loop {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &body()) {
                break found;
            }
        };
        let p = path(found);
        let landing = p
            .iter()
            .find(|w| matches!(w.mode, Mode::Jet { .. }))
            .expect("it jets up onto the platform");
        let (min, max) = bodies[0];
        let (width, _, _) = body().clearance(false);
        let clear = landing.feet.x + width <= min.x
            || landing.feet.x - width >= max.x
            || landing.feet.z + width <= min.z
            || landing.feet.z - width >= max.z;
        assert!(clear, "landed on their head: {landing:?} {p:?}");
        assert!((landing.feet.y - 6.0).abs() < 0.2, "{landing:?}");
        assert!(landing.feet.distance(goal) < 2.5, "{landing:?}");
    }

    #[test]
    fn a_portal_is_a_way_through_a_wall_with_no_way_round() {
        // A wall too tall to jump across the whole floor. An opening stands
        // in the open on the near side, facing the start, and lets out ten
        // units east, beyond the wall.
        let physics = world(&[
            floor(),
            (Vec3::new(5.0, 0.0, -40.0), Vec3::new(5.5, 8.0, 40.0)),
        ]);
        let carry = glam::Affine3A::from_translation(Vec3::new(10.0, 0.0, 0.0));
        let passages = Passages {
            list: vec![bri_content::passage::Passage {
                brick: 1,
                centre: Vec3::new(2.25, 1.5, 0.0),
                normal: Vec3::NEG_X,
                u: Vec3::Z,
                v: Vec3::Y,
                half: glam::Vec2::new(1.0, 1.5),
                carry,
            }],
            closed: vec![],
        };
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &passages,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let goal = Vec3::new(16.0, 0.0, 3.0);
        let mut nav = Nav::default();
        let mut search = Search::new(Vec3::ZERO, goal, 60.0);
        let found = loop {
            nav.begin_tick();
            if let Some(found) = search.step(&mut nav, &ground, &body()) {
                break found;
            }
        };
        let p = path(found);
        let at = p
            .iter()
            .position(|w| w.through.is_some())
            .expect("the path goes through the opening");
        let through = p[at];
        // It walks into the opening from the near side and comes out by
        // the partner, past the wall.
        let walk = through.through.unwrap();
        assert!(walk.x > 2.25 && walk.x < 4.0 && walk.z.abs() < 1.0, "{p:?}");
        assert!(through.feet.x > 12.25 && through.feet.x < 13.5, "{p:?}");
        assert!(p[..at].iter().all(|w| w.feet.x < 2.25), "{p:?}");
        assert!((p.last().unwrap().feet - goal).length() < 1.0, "{p:?}");
    }

    fn open_ground(physics: &PhysicsWorld) -> Ground<'_> {
        Ground {
            physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        }
    }
    fn walked(from: Vec3, p: &[Waypoint]) -> f32 {
        std::iter::once(from)
            .chain(p.iter().map(|w| w.feet))
            .collect::<Vec<_>>()
            .windows(2)
            .map(|s| s[0].distance(s[1]))
            .sum()
    }
    /// Every leg of a pulled route is one the body walks straight.
    fn every_leg_walkable(ground: &Ground, from: Vec3, p: &[Waypoint]) {
        let mut at = from;
        for w in p {
            assert!(
                w.jump || ground.walkable(&body(), at, w.feet),
                "{at} -> {} is cut through something: {p:?}",
                w.feet
            );
            at = w.feet;
        }
    }

    #[test]
    fn a_pulled_diagonal_across_open_floor_is_about_a_straight_line() {
        let physics = world(&[floor()]);
        let ground = open_ground(&physics);
        for (from, goal) in [
            (Vec3::ZERO, Vec3::new(12.0, 0.0, 5.0)),
            (Vec3::new(-3.0, 0.0, 9.0), Vec3::new(14.0, 0.0, -2.0)),
        ] {
            let (found, _) = search(&physics, from, goal);
            let raw = path(found);
            let end = raw.last().unwrap().feet;
            assert!(end.distance(goal) < 1.0, "{raw:?}");
            let straight = from.distance(end);
            // The grid's eight directions zig-zag a diagonal.
            assert!(walked(from, &raw) > straight * 1.05, "{raw:?}");
            let pulled = pull(&ground, &Nav::default(), &body(), from, raw);
            assert!(
                walked(from, &pulled) <= straight * 1.05,
                "{} of {straight}: {pulled:?}",
                walked(from, &pulled)
            );
            every_leg_walkable(&ground, from, &pulled);
        }
    }

    #[test]
    fn a_pulled_route_still_takes_the_door_and_cuts_no_corner() {
        let physics = world(&[
            floor(),
            (Vec3::new(5.0, 0.0, -20.0), Vec3::new(5.5, 4.0, 9.0)),
            (Vec3::new(5.0, 0.0, 11.0), Vec3::new(5.5, 4.0, 20.0)),
            // A block whose corner a diagonal past it would clip.
            (Vec3::new(-6.0, 0.0, 3.0), Vec3::new(-2.0, 4.0, 7.0)),
        ]);
        let ground = open_ground(&physics);
        for (from, goal) in [
            (Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)),
            (Vec3::new(-8.0, 0.0, 1.0), Vec3::new(10.0, 0.0, 12.0)),
            (Vec3::new(-4.0, 0.0, 0.0), Vec3::new(-4.0, 0.0, 10.0)),
        ] {
            let (found, _) = search(&physics, from, goal);
            let raw = path(found);
            let pulled = pull(&ground, &Nav::default(), &body(), from, raw.clone());
            assert!(pulled.len() <= raw.len());
            assert!((pulled.last().unwrap().feet - raw.last().unwrap().feet).length() < 1e-4);
            every_leg_walkable(&ground, from, &pulled);
            if goal.x > 5.25 {
                let crossing = std::iter::once(from)
                    .chain(pulled.iter().map(|w| w.feet))
                    .collect::<Vec<_>>()
                    .windows(2)
                    .find_map(|s| {
                        let (a, b) = (s[0], s[1]);
                        (a.x < 5.25 && b.x >= 5.25)
                            .then(|| a.z + (b.z - a.z) * (5.25 - a.x) / (b.x - a.x))
                    })
                    .expect("crosses the wall");
                // The whole body passes through the 2-unit door.
                assert!(
                    (crossing - 10.0).abs() <= 1.0 - body().width * 0.5,
                    "{crossing}: {pulled:?}"
                );
            }
        }
    }

    /// A doorway only a little wider than the body, off the cell grid: the
    /// route crosses where the whole body fits between the jambs.
    #[test]
    fn a_route_through_a_tight_doorway_keeps_the_whole_body_clear() {
        let tall = body().jump + body().height;
        let physics = world(&[
            floor(),
            (Vec3::new(8.0, 0.0, 22.0), Vec3::new(8.5, tall, 29.5)),
            (Vec3::new(8.0, 0.0, 31.0), Vec3::new(8.5, tall, 38.5)),
        ]);
        let ground = open_ground(&physics);
        let (from, goal) = (Vec3::new(16.0, 0.0, 30.0), Vec3::new(0.5, 0.0, 30.0));
        let (found, _) = search(&physics, from, goal);
        let raw = path(found);
        let pulled = pull(&ground, &Nav::default(), &body(), from, raw);
        every_leg_walkable(&ground, from, &pulled);
        let crossing = std::iter::once(from)
            .chain(pulled.iter().map(|w| w.feet))
            .collect::<Vec<_>>()
            .windows(2)
            .find_map(|s| {
                let (a, b) = (s[0], s[1]);
                (a.x > 8.25 && b.x <= 8.25).then(|| a.z + (b.z - a.z) * (8.25 - a.x) / (b.x - a.x))
            })
            .expect("crosses the wall");
        assert!(
            (crossing - 30.25).abs() <= 0.75 - body().width * 0.5,
            "{crossing}: {pulled:?}"
        );
    }

    #[test]
    fn pulling_keeps_every_jump_and_where_it_starts() {
        let physics = world(&[
            floor(),
            (Vec3::new(3.0, 0.0, -2.0), Vec3::new(6.0, 0.6, 2.0)),
            (Vec3::new(6.0, 0.0, -2.0), Vec3::new(9.0, 2.6, 2.0)),
        ]);
        let ground = open_ground(&physics);
        let from = Vec3::new(0.0, 0.0, -6.0);
        let (found, _) = search(&physics, from, Vec3::new(7.5, 2.6, 0.0));
        let raw = path(found);
        let pulled = pull(&ground, &Nav::default(), &body(), from, raw.clone());
        let jumps = |p: &[Waypoint]| {
            p.iter()
                .filter(|w| w.jump)
                .map(|w| w.feet)
                .collect::<Vec<_>>()
        };
        assert!(!jumps(&raw).is_empty(), "{raw:?}");
        assert_eq!(jumps(&raw), jumps(&pulled));
        for (i, w) in pulled.iter().enumerate().filter(|(_, w)| w.jump) {
            let before = raw.iter().position(|r| r.feet == w.feet).unwrap();
            if before > 0 {
                assert!(
                    i > 0 && pulled[i - 1].feet == raw[before - 1].feet,
                    "{pulled:?}"
                );
            }
        }
    }

    /// A column (min, max) `top` high over the void, `x0..x1` by `z0..z1`.
    fn column(x0: f32, x1: f32, z0: f32, z1: f32, top: f32) -> (Vec3, Vec3) {
        (Vec3::new(x0, -30.0, z0), Vec3::new(x1, top, z1))
    }
    fn leaps(p: &[Waypoint]) -> Vec<(Vec3, Vec3)> {
        p.iter()
            .filter_map(|w| match w.mode {
                Mode::Leap { from, .. } => Some((from, w.feet)),
                _ => None,
            })
            .collect()
    }

    /// Two roofs a gap apart over a fall no body walks off: level, a step
    /// down and a storey down. The route leaps it from the edge it walks
    /// to, onto the far roof; one wider than any leap lands is no route.
    #[test]
    fn a_gap_over_a_fall_is_leapt_from_the_edge() {
        let far = body().leaps.farthest();
        for rise in [0.0, -1.0, -2.5] {
            let gap = 2.0;
            let physics = world(&[
                column(-8.0, 0.0, -3.0, 3.0, 0.0),
                column(gap, gap + 8.0, -3.0, 3.0, rise),
            ]);
            let to = Vec3::new(gap + 3.0, rise, 0.0);
            let p = path(search(&physics, Vec3::new(-3.0, 0.0, 0.0), to).0);
            let leapt = leaps(&p);
            assert_eq!(leapt.len(), 1, "rise {rise}: {p:?}");
            let (from, onto) = leapt[0];
            assert!(
                from.x <= body().width * 0.5 && onto.x >= gap,
                "departure must remain supported by its full footprint, rise {rise}: {from} {onto}"
            );
            assert!((onto.y - rise).abs() < 0.1, "rise {rise}: {onto}");
            // Too wide to land across.
            let wide = far + 2.0;
            let physics = world(&[
                column(-8.0, 0.0, -3.0, 3.0, 0.0),
                column(wide, wide + 8.0, -3.0, 3.0, rise),
            ]);
            let found = search(&physics, Vec3::new(-3.0, 0.0, 0.0), to + Vec3::X * wide).0;
            assert!(matches!(found, Found::Partial(_)), "rise {rise}: {found:?}");
        }
    }

    /// Brick pegs up a shaft over a fall, each higher than a jump onto the
    /// one after next and a gap from the last, up to a landing: climbed
    /// peg by peg, a leap each.
    #[test]
    fn pegs_over_a_fall_are_leapt_up_one_by_one() {
        let mut boxes = vec![column(-8.0, 0.0, -3.0, 3.0, 0.0)];
        let mut x = 0.0;
        for k in 1..=2 {
            x += 1.5;
            boxes.push(column(x, x + 0.5, -0.25, 0.25, k as f32 * 2.0));
            x += 0.5;
        }
        let landing = x + 1.5;
        boxes.push(column(landing, landing + 6.0, -3.0, 3.0, 6.0));
        let physics = world(&boxes);
        let to = Vec3::new(landing + 3.0, 6.0, 0.0);
        let p = path(search(&physics, Vec3::new(-3.0, 0.0, 0.0), to).0);
        assert_eq!(leaps(&p).len(), 3, "{p:?}");
    }

    /// A leap whose arc a roof cuts short is not taken.
    #[test]
    fn a_gap_under_a_low_roof_is_not_leapt() {
        let physics = world(&[
            column(-8.0, 0.0, -3.0, 3.0, 0.0),
            column(2.0, 10.0, -3.0, 3.0, 0.0),
            (Vec3::new(-8.0, 3.0, -3.0), Vec3::new(10.0, 4.0, 3.0)),
        ]);
        let found = search(
            &physics,
            Vec3::new(-3.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.0),
        )
        .0;
        assert!(matches!(found, Found::Partial(_)), "{found:?}");
    }

    /// A corridor with a ledge on alternate walls, each a storey above the
    /// last, up to a deck (Close Quarters' ledge shafts): climbed ledge by
    /// ledge, and come back down the same way.
    #[test]
    fn a_ledge_shaft_is_climbed_and_come_back_down() {
        let rise = 2.4;
        let levels = 3;
        let top = rise * (levels as f32 + 1.0);
        let mut boxes = vec![
            floor(),
            (Vec3::new(-2.0, 0.0, -0.5), Vec3::new(5.0, top + 3.0, 0.0)),
            (Vec3::new(-2.0, 0.0, 3.0), Vec3::new(5.0, top + 3.0, 3.5)),
        ];
        for k in 0..levels {
            let y = rise * (k as f32 + 1.0);
            // Each a little farther out than the one two below, so a
            // jump off that one's edge clears it.
            let (x0, x1) = if k % 2 == 0 {
                (2.5 + k as f32 * 0.25, 3.5 + k as f32 * 0.25)
            } else {
                (-1.0, 0.0)
            };
            boxes.push((Vec3::new(x0, y - 0.2, 0.0), Vec3::new(x1, y, 3.0)));
        }
        boxes.push((Vec3::new(-2.0, top - 0.2, 0.0), Vec3::new(-0.5, top, 3.0)));
        let physics = world(&boxes);
        let (bottom, deck) = (Vec3::new(1.0, 0.0, 1.5), Vec3::new(-1.5, top, 1.5));
        let up = path(search(&physics, bottom, deck).0);
        assert!(leaps(&up).len() >= levels, "{up:?}");
        let down = path(search(&physics, deck, bottom).0);
        assert!(leaps(&down).len() >= levels - 1, "{down:?}");
    }

    /// The motor, not just the graph, supports an edge departure and a
    /// footprint-only landing under an upper ledge. Neither narrows its body.
    #[test]
    fn footprint_edge_leaps_are_executable_by_the_full_motor() {
        use bri_motor::player::{MoveInput, Player, PlayerTuning};
        let fixtures = [
            (
                vec![
                    column(-8.0, 0.0, -3.0, 3.0, 0.0),
                    column(2.0, 10.0, -3.0, 3.0, 0.0),
                ],
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ),
            (
                vec![
                    floor(),
                    (Vec3::new(-1.0, 4.6, 0.0), Vec3::new(0.0, 4.8, 3.0)),
                    (Vec3::new(2.5, 2.2, 0.0), Vec3::new(3.5, 2.4, 3.0)),
                    (Vec3::new(3.0, 7.0, 0.0), Vec3::new(4.0, 7.2, 3.0)),
                ],
                Vec3::new(0.5, 4.8, 1.5),
                Vec3::new(2.0, 2.4, 1.5),
            ),
        ];
        for (boxes, from, to) in fixtures {
            let tuning = PlayerTuning::default();
            let mut physics = world(&boxes);
            let mut player =
                Player::spawn(&mut physics, 1, from + Vec3::Y * 0.05, tuning.clone()).unwrap();
            for _ in 0..120 {
                player.step(&mut physics, MoveInput::default()).unwrap();
                physics.step();
                if player.state().grounded {
                    break;
                }
            }
            assert!(
                player.state().grounded,
                "departure {from:?}: {:?}",
                player.state()
            );
            let feet = Vec3::from(player.state().feet);
            let mut leg = crate::route::LeapLeg::start(to, feet, feet, &tuning, 0);
            let mut landed = false;
            for tick in 0..360 {
                let state = player.state();
                let feet = Vec3::from(state.feet);
                if leg.flown && state.grounded {
                    assert!(
                        (feet.y - to.y).abs() < 0.1 && (feet - to).with_y(0.0).length() < CELL,
                        "{from:?} -> {to:?} landed at {feet:?}"
                    );
                    landed = true;
                    break;
                }
                let control = crate::route::leap(
                    &mut leg,
                    feet,
                    Vec3::from(state.velocity),
                    state.grounded,
                    &tuning,
                    tick,
                );
                assert!(!control.jet);
                player
                    .step(
                        &mut physics,
                        MoveInput {
                            forward: -control.direction.z,
                            right: control.direction.x,
                            jump: control.jump,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                physics.step();
            }
            assert!(landed, "{from:?} -> {to:?}: {:?}", player.state());
        }
    }

    /// A low window exit must stay crouched until its full footprint clears
    /// the lintel, then drop to a normal standing floor with ordinary controls.
    #[test]
    fn a_crouched_window_exit_keeps_its_stance_until_clear_of_the_lintel() {
        use bri_motor::player::{MoveInput, Player, PlayerTuning};
        let boxes = [
            floor(),
            (Vec3::new(-4.0, 0.0, -4.0), Vec3::new(-3.0, 6.0, 4.0)),
            (Vec3::new(-4.0, 0.0, -4.0), Vec3::new(1.0, 6.0, -3.0)),
            (Vec3::new(-4.0, 0.0, 3.0), Vec3::new(1.0, 6.0, 4.0)),
            (Vec3::new(0.0, 0.0, -4.0), Vec3::new(1.0, 1.4, 4.0)),
            (Vec3::new(0.0, 2.6, -4.0), Vec3::new(1.0, 3.8, 4.0)),
            (Vec3::new(0.0, 1.4, -4.0), Vec3::new(1.0, 2.6, 0.0)),
            (Vec3::new(0.0, 1.4, 1.5), Vec3::new(1.0, 2.6, 4.0)),
        ];
        let from = Vec3::new(0.5, 1.41, 0.8166);
        let to = Vec3::new(4.0, 0.01, 0.8493);
        let mut physics = world(&boxes);
        let route = path(search(&physics, from, to).0);
        assert!(
            route.iter().any(|w| w.crouch && w.feet.x > 1.0),
            "{route:?}"
        );
        assert!(route.iter().all(|w| !w.jump && w.mode == Mode::Walk));
        let tuning = PlayerTuning::default();
        let mut player = Player::spawn_overlapping(&mut physics, 1, from, tuning).unwrap();
        let mut next = 0;
        let mut arrived = false;
        for _ in 0..600 {
            let feet = Vec3::from(player.state().feet);
            while next < route.len()
                && (route[next].feet - feet).with_y(0.0).length() < 0.3
                && (route[next].feet.y - feet.y).abs() < 0.3
            {
                next += 1;
            }
            if next == route.len() {
                let landing = route.last().unwrap().feet;
                arrived = player.state().grounded
                    && (feet - landing).with_y(0.0).length() < 0.3
                    && (feet.y - landing.y).abs() < 0.1
                    && feet.x - player.tuning().width * 0.5 > 1.0;
                break;
            }
            let way = (route[next].feet - feet).with_y(0.0).normalize_or_zero();
            player
                .step(
                    &mut physics,
                    MoveInput {
                        forward: -way.z,
                        right: way.x,
                        crouch: route[next].crouch,
                        ..Default::default()
                    },
                )
                .unwrap();
            physics.step();
        }
        assert!(arrived, "route {route:?}, final {:?}", player.state());
        for _ in 0..10 {
            player.step(&mut physics, MoveInput::default()).unwrap();
            physics.step();
        }
        assert!(
            !player.state().crouched,
            "stands normally after clearing the window"
        );
    }

    /// A leap a body missed is avoided alone: the route leaps the gap
    /// another way.
    #[test]
    fn a_missed_leap_is_avoided_and_nothing_else() {
        let physics = world(&[
            column(-8.0, 0.0, -3.0, 3.0, 0.0),
            column(2.0, 10.0, -3.0, 3.0, 0.0),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let (from, to) = (Vec3::new(-3.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0));
        let mut nav = Nav::default();
        let route = |nav: &mut Nav| {
            let mut search = Search::new(from, to, 60.0);
            loop {
                nav.begin_tick();
                if let Some(found) = search.step(nav, &ground, &body()) {
                    return path(found);
                }
            }
        };
        let first = leaps(&route(&mut nav))[0];
        nav.avoid(first.0, first.1, u64::MAX);
        let again = route(&mut nav);
        let second = leaps(&again)[0];
        assert!(
            cell_of(second.0) != cell_of(first.0) || cell_of(second.1) != cell_of(first.1),
            "{first:?} {second:?}"
        );
    }

    /// Standing on a roof over a room, a route into the room goes off the
    /// roof's edge and in under it, never down through the roof.
    #[test]
    fn a_floor_under_the_one_it_stands_on_is_reached_round_it() {
        let physics = world(&[
            floor(),
            (Vec3::new(0.0, 2.8, -4.0), Vec3::new(10.0, 3.0, 4.0)),
        ]);
        let p = path(search(&physics, Vec3::new(5.0, 3.0, 0.0), Vec3::new(5.0, 0.0, 0.0)).0);
        let mut at = Vec3::new(5.0, 3.0, 0.0);
        for w in &p {
            // Every way down is off the roof, outside it.
            if at.y > 2.0 && w.feet.y < 1.0 {
                let outside = |v: Vec3| v.x < 0.0 || v.x > 10.0 || v.z.abs() > 4.0;
                assert!(
                    outside(w.feet),
                    "down through the roof: {at} -> {}: {p:?}",
                    w.feet
                );
            }
            at = w.feet;
        }
    }

    /// A ledge over a lip it would come up under: no jump onto it from
    /// beneath the lip, only from where it rises clear.
    #[test]
    fn a_ledge_is_not_jumped_onto_from_under_its_lip() {
        // A block 3 high from x 2; its top overhangs back to x 0.5 as a
        // plate 2.8..3 over the floor before it (room to stand under),
        // from z -4 to 1.
        let physics = world(&[
            floor(),
            (Vec3::new(2.0, 0.0, -4.0), Vec3::new(8.0, 3.0, 4.0)),
            (Vec3::new(0.5, 2.8, -4.0), Vec3::new(2.0, 3.0, 1.0)),
        ]);
        let p = path(
            search(
                &physics,
                Vec3::new(-3.0, 0.0, -2.0),
                Vec3::new(5.0, 3.0, -2.0),
            )
            .0,
        );
        for (i, w) in p.iter().enumerate() {
            if w.jump {
                let before = if i == 0 {
                    Vec3::new(-3.0, 0.0, -2.0)
                } else {
                    p[i - 1].feet
                };
                assert!(
                    !(before.x > 0.5 && before.z > -4.0 && before.z < 1.0),
                    "jumped from under the lip at {before}: {p:?}"
                );
            }
        }
    }

    #[test]
    fn cached_ladders_follow_removed_and_rebuilt_landings() {
        let mut nav = Nav::default();
        let body = body();
        let low = Vec3::new(-1.0, 4.5, -2.0);
        let high = Vec3::new(1.0, 5.0, -0.5);
        for present in [true, false, true] {
            let mut boxes = vec![floor()];
            if present {
                boxes.push((low, high));
            }
            let mut physics = world(&boxes);
            physics.insert_collider(
                bri_motor::climb::collider(
                    Vec3::Y * 2.5,
                    Vec3::new(0.5, 2.5, 0.25),
                    0.0,
                    4.0,
                    false,
                ),
                None,
            );
            let ground = Ground {
                physics: &physics,
                terrain: &no_terrain,
                passages: &NO_PASSAGES,
                waters: &[],
                bodies: &[],
                motions: &[],
                solid: &all_solid,
            };
            nav.invalidate_all(&[(low, high)], &body);
            let ladders = nav.ladders(&ground);
            assert_eq!(ladders.len(), usize::from(present));
            nav.invalidate_all(&[(Vec3::splat(100.), Vec3::splat(101.))], &body);
            assert!(std::sync::Arc::ptr_eq(&ladders, &nav.ladders(&ground)));
        }
    }

    #[test]
    fn failed_moves_expire_even_in_a_small_grid_and_reopen_on_edits() {
        let mut nav = Nav::default();
        let body = body();
        let up = Vec3::Y * 8.0;
        for until in [10, 100, 20] {
            nav.avoid(Vec3::ZERO, Vec3::X, until);
        }
        nav.avoid(up, up + Vec3::X, 50);
        nav.set_now(20);
        assert_eq!(nav.expiries.len(), 2);
        nav.resample(up, up + Vec3::ONE, &body);
        assert_eq!(nav.expiries.len(), 2, "a stall must not erase the lesson");
        nav.invalidate_all(&[(up, up + Vec3::ONE)], &body);
        assert_eq!(nav.expiries.len(), 1);
        nav.set_now(99);
        assert_eq!(
            nav.avoid.len(),
            1,
            "longest deadline on the lower floor survives"
        );
        nav.set_now(100);
        assert!(nav.avoid.is_empty() && nav.expiries.is_empty());

        for i in 0..=MAX_AVOIDED {
            let from = Vec3::X * i as f32;
            nav.avoid(from, from + Vec3::X, 101 + i as u64);
        }
        assert_eq!(nav.avoid.len(), MAX_AVOIDED);
        assert_eq!(nav.expiries.first().unwrap().0, 102);
        nav.clear();
        assert!(nav.avoid.is_empty() && nav.expiries.is_empty());
    }

    /// A failed move off a roof avoids that move from the roof alone: the
    /// same step from the floor under the roof stays open.
    #[test]
    fn a_failed_move_upstairs_leaves_the_one_below_open() {
        let physics = world(&[
            floor(),
            (Vec3::new(-4.0, 2.8, -4.0), Vec3::new(4.0, 3.0, 4.0)),
        ]);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        let mut nav = Nav::default();
        let (up, down) = (Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.0, 0.0, 0.0));
        // Got nowhere walking +x on the roof.
        nav.avoid_walk(up, up + Vec3::X, 0.0, u64::MAX);
        let steps = |nav: &mut Nav, feet: Vec3| {
            nav.begin_tick();
            let node = nav.node_at(&ground, &body, feet).unwrap().unwrap();
            nav.neighbours(&ground, &body, node, true).unwrap()
        };
        let east = |steps: Vec<Step>| steps.iter().any(|(n, ..)| n.x == 1 && n.z == 0);
        assert!(!east(steps(&mut nav, up)));
        assert!(east(steps(&mut nav, down)));
    }

    /// Leap arcs are swept within the tick's budget: a search over pegs
    /// spends no more each tick, and still finds the way.
    #[test]
    fn leap_arcs_spend_at_most_the_tick_budget() {
        let mut boxes = vec![column(-8.0, 0.0, -3.0, 3.0, 0.0)];
        for k in 1..=4 {
            let x = k as f32 * 2.0;
            boxes.push(column(x - 0.5, x, -0.25, 0.25, 0.0));
        }
        boxes.push(column(10.5, 16.0, -3.0, 3.0, 0.0));
        let physics = world(&boxes);
        let ground = Ground {
            physics: &physics,
            terrain: &no_terrain,
            passages: &NO_PASSAGES,
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &all_solid,
        };
        let body = body();
        let mut nav = Nav::default();
        let mut search = Search::new(Vec3::new(-3.0, 0.0, 0.0), Vec3::new(13.0, 0.0, 0.0), 60.0);
        let found = loop {
            nav.begin_tick();
            let before = nav.swept;
            let done = search.step(&mut nav, &ground, &body);
            assert!(nav.swept - before <= u64::from(ARCS_PER_TICK));
            if let Some(found) = done {
                break found;
            }
        };
        assert!(!leaps(&path(found)).is_empty());
        assert!(nav.swept > 0);
    }
}
