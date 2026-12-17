//! Client-side movement prediction. The client runs the same player motor as the
//! server, one input per 120 Hz tick, against a local mirror of the collision
//! world. Authoritative poses acknowledge the last input the server consumed;
//! the predictor restores that state and replays the inputs still in flight.
use crate::{
    archetype::Archetypes,
    definitions::{Definitions, brick_water},
    player::{MotionEvents, MoveInput, Player, PlayerState},
    simulation::{MAP_TAG, brick_collider},
};
use anyhow::{Result, ensure};
use bri_content::water::Water;
use bri_world::{Brick, BrickId, ContentRef};
use glam::Vec3;
use rapier3d::prelude::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Two seconds of unacknowledged input at 120 Hz. Older inputs are discarded;
/// the next authoritative pose simply replays whatever history remains.
pub const INPUT_HISTORY: usize = 240;
/// Position difference (native units) treated as float noise, not error.
const NOISE: f32 = 1e-3;

/// Client copies of map collision drop the colliders of smashed shapes
/// (`Session::broken_shapes`) so they stop blocking movement and building.
#[derive(Default)]
pub struct BrokenShapes {
    handles: Vec<ColliderHandle>,
    /// Scene node and its range of map colliders.
    shapes: Vec<(u32, std::ops::Range<usize>)>,
    applied: BTreeSet<u32>,
}
impl BrokenShapes {
    /// `handles` are the map colliders in `NativeMap::colliders` order.
    pub fn new(handles: Vec<ColliderHandle>, shapes: &[crate::map::Breakable]) -> Self {
        Self {
            handles,
            shapes: shapes
                .iter()
                .map(|s| (s.node, s.colliders.clone()))
                .collect(),
            applied: BTreeSet::new(),
        }
    }
    /// Replace the breakable shapes. Call before any `apply`.
    pub fn set_shapes(&mut self, shapes: &[crate::map::Breakable]) {
        self.shapes = shapes
            .iter()
            .map(|s| (s.node, s.colliders.clone()))
            .collect();
        self.applied.clear();
    }
    /// Match `physics` to the replicated broken set. Returns whether any
    /// collider changed.
    pub fn apply(&mut self, physics: &mut PhysicsWorld, broken: &BTreeSet<u32>) -> Result<bool> {
        if &self.applied == broken {
            return Ok(false);
        }
        let mut changed = false;
        for (node, colliders) in &self.shapes {
            let solid = !broken.contains(node);
            if solid == self.applied.contains(node) && !colliders.is_empty() {
                crate::simulation::set_enabled(physics, &self.handles, colliders.clone(), solid)?;
                changed = true;
            }
        }
        self.applied = broken.clone();
        Ok(changed)
    }
}

/// Client copies of map movers (doors) follow the host's replicated
/// states, so the predicted player meets a door where the host does.
#[derive(Default)]
pub struct MoverMirror {
    handles: Vec<ColliderHandle>,
    movers: Vec<crate::map::MapMover>,
    placed: Vec<Option<glam::Mat4>>,
    /// Whether each mover's colliders are hidden (off) here.
    hidden: Vec<bool>,
}
impl MoverMirror {
    /// `handles` are the map colliders in `NativeMap::colliders` order.
    fn new(handles: Vec<ColliderHandle>) -> Self {
        Self {
            handles,
            ..Default::default()
        }
    }
    fn set(&mut self, movers: &[crate::map::MapMover]) {
        self.movers = movers.to_vec();
        self.hidden = vec![false; movers.len()];
        self.placed = movers
            .iter()
            .map(|m| Some(m.transform(&bri_content::mover::MoverState::default(), 0)))
            .collect();
    }
    /// Put every mover's colliders where `states` have them at `tick`.
    /// Returns whether any moved.
    fn apply(
        &mut self,
        physics: &mut PhysicsWorld,
        states: &[bri_content::mover::MoverState],
        tick: u64,
    ) -> bool {
        let mut moved = false;
        for (index, mover) in self.movers.iter().enumerate() {
            let state = states.get(index).copied().unwrap_or_default();
            if self.hidden.get(index).copied().unwrap_or(false) != state.hidden {
                for handle in self
                    .handles
                    .get(mover.colliders.clone())
                    .unwrap_or_default()
                {
                    if let Some(collider) = physics.colliders.get_mut(*handle) {
                        collider.set_enabled(!state.hidden);
                        moved = true;
                    }
                }
                if let Some(h) = self.hidden.get_mut(index) {
                    *h = state.hidden;
                }
            }
            let target = mover.transform(&state, tick);
            if self.placed.get(index).copied().flatten() == Some(target) {
                continue;
            }
            let (_, rotation, translation) = target.to_scale_rotation_translation();
            let pose = Pose::from_parts(
                Vector::from_array(translation.to_array()),
                Rotation::from_array(rotation.to_array()),
            );
            for handle in self
                .handles
                .get(mover.colliders.clone())
                .unwrap_or_default()
            {
                if let Some(collider) = physics.colliders.get_mut(*handle) {
                    collider.set_position(pose);
                    moved = true;
                }
            }
            self.placed[index] = Some(target);
        }
        if moved {
            bri_physics::detect_collisions(physics);
        }
        moved
    }
}

#[derive(PartialEq)]
struct Geometry {
    definition: ContentRef,
    position: [f32; 3],
    quarter_turns: u8,
    colliding: bool,
}
impl Geometry {
    fn of(brick: &Brick) -> Self {
        Self {
            definition: brick.definition.clone(),
            position: brick.position,
            quarter_turns: brick.quarter_turns,
            colliding: brick.colliding,
        }
    }
}

/// Map and brick collision built exactly like the server's `Simulation`.
pub struct CollisionMirror {
    physics: PhysicsWorld,
    definitions: Definitions,
    map_waters: Vec<Water>,
    /// Map liquids followed by water bricks, as the server's motor sees them.
    waters: Vec<Water>,
    brick_waters: BTreeMap<BrickId, Water>,
    /// Changes whenever the liquids change; unique across mirrors, so a
    /// cache keyed by it never matches another map's liquids.
    water_generation: u64,
    /// Each mirrored brick: its own collider (sensors), or None for a solid
    /// brick, which is a part of its chunk's collider, as on the server.
    bricks: BTreeMap<BrickId, (Option<ColliderHandle>, Geometry)>,
    chunks: crate::chunks::Chunks,
    terrain: Option<crate::map::TerrainStream>,
    /// Map colliders in `NativeMap::colliders` order, rebuilt exactly as
    /// the host keeps them: what a wheel ray's hit resolves to a surface
    /// kind on (`crate::map::WheelSurfaces`).
    map_handles: Vec<ColliderHandle>,
    /// What the map's colliders are made of (`NativeMap::surfaces`), for
    /// the same resolver.
    surfaces: crate::map::MapSurfaces,
    broken: BrokenShapes,
    movers: MoverMirror,
    /// Removed bricks' colliders (see `parking`).
    parked: crate::parking::Parking,
    /// Linked bricks, as the host sees them.
    links: crate::links::Links,
}
fn next_water_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
impl CollisionMirror {
    pub fn new(definitions: Definitions, map: Vec<ColliderBuilder>, waters: Vec<Water>) -> Self {
        let mut physics = bri_physics::new_world();
        let handles: Vec<ColliderHandle> = map
            .into_iter()
            .map(|collider| {
                // A ladder's sensor keeps its own tag (`bri_motor::climb`).
                let tag = if bri_motor::climb::is_climb(collider.user_data) {
                    collider.user_data
                } else {
                    MAP_TAG
                };
                physics.insert_collider(collider.user_data(tag), None)
            })
            .collect();
        bri_physics::detect_collisions(&mut physics);
        Self {
            physics,
            definitions,
            map_waters: waters.clone(),
            waters,
            brick_waters: BTreeMap::new(),
            water_generation: next_water_generation(),
            bricks: BTreeMap::new(),
            terrain: None,
            map_handles: handles.clone(),
            surfaces: Default::default(),
            movers: MoverMirror::new(handles.clone()),
            broken: BrokenShapes::new(handles, &[]),
            chunks: Default::default(),
            parked: Default::default(),
            links: Default::default(),
        }
    }
    /// The map's breakable shapes (`NativeMap::breakables`).
    pub fn set_breakables(&mut self, shapes: &[crate::map::Breakable]) {
        self.broken.set_shapes(shapes);
    }
    /// Drop the collision of smashed shapes (`Session::broken_shapes`).
    pub fn set_broken_shapes(&mut self, broken: &BTreeSet<u32>) -> Result<bool> {
        self.broken.apply(&mut self.physics, broken)
    }
    /// The map's movers (`NativeMap::movers`), all at rest.
    pub fn set_movers(&mut self, movers: &[crate::map::MapMover]) {
        self.movers.set(movers);
    }
    /// Move the map's doors to where the host's states put them at `tick`
    /// (`Session::map_mover_states`). Returns whether any moved.
    pub fn set_map_movers(&mut self, states: &[bri_content::mover::MoverState], tick: u64) -> bool {
        self.movers.apply(&mut self.physics, states, tick)
    }
    /// What the map's colliders are made of (`NativeMap::surfaces`), for
    /// wheel rays resolving a surface kind under a vehicle
    /// (`crate::map::WheelSurfaces`).
    pub fn set_map_surfaces(&mut self, surfaces: crate::map::MapSurfaces) {
        self.surfaces = surfaces;
    }
    /// Incrementally mirror replicated brick collision. Returns whether any
    /// collider changed. Unknown definitions reject the update atomically.
    pub fn sync(&mut self, bricks: &bri_world::Bricks) -> Result<bool> {
        let removed = self
            .bricks
            .keys()
            .filter(|id| !bricks.contains_key(*id))
            .copied();
        let candidates: Vec<_> = bricks.keys().copied().chain(removed).collect();
        self.sync_changes(bricks, candidates)
    }
    /// Mirror only `candidates`, the bricks a replica change log says were
    /// added, edited or removed; others are assumed unchanged. Same result as
    /// `sync` when the log is complete, without walking the whole world.
    pub fn sync_changes(
        &mut self,
        bricks: &bri_world::Bricks,
        candidates: impl IntoIterator<Item = BrickId>,
    ) -> Result<bool> {
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for id in candidates {
            if self.links.may_link(id, bricks.get(&id), &self.definitions) {
                self.links.touch(id);
            }
            let Some(brick) = bricks.get(&id) else {
                if self.bricks.contains_key(&id) {
                    removed.push(id);
                }
                continue;
            };
            let geometry = Geometry::of(brick);
            if self.bricks.get(&id).is_none_or(|(_, old)| *old != geometry) {
                changed.push((id, geometry));
            }
        }
        let relinked = self.links.flush(bricks, &self.definitions);
        if changed.is_empty() && removed.is_empty() {
            return Ok(relinked);
        }
        // Take away the old collision (a chunk part, waking bodies resting
        // on it, or an own collider for parking), then give the new.
        let mut gone = Vec::new();
        for id in removed.iter().chain(changed.iter().map(|(id, _)| id)) {
            let Some((handle, old)) = self.bricks.remove(id) else {
                continue;
            };
            match handle {
                Some(handle) => gone.push(handle),
                None => {
                    self.chunks.remove(*id, old.position);
                    if let ContentRef::Resolved(name) = &old.definition
                        && let Some(definition) = self.definitions.entries.get(name)
                    {
                        let aabb = definition.shape.compute_aabb(&crate::simulation::grid_pose(
                            old.position,
                            old.quarter_turns,
                        ));
                        crate::parking::wake_resting(&mut self.physics, aabb);
                    }
                }
            }
        }
        for id in removed {
            self.brick_waters.remove(&id);
        }
        self.parked.remove(&mut self.physics, &gone);
        for (id, geometry) in changed {
            let brick = &bricks[&id];
            let definition = self.definitions.get(brick)?;
            let handle = if crate::simulation::solid(brick, definition) {
                self.chunks.insert(id, brick.position);
                None
            } else {
                Some(
                    self.physics
                        .insert_collider(brick_collider(brick, definition, id), None),
                )
            };
            self.bricks.insert(id, (handle, geometry));
            match brick_water(brick, definition) {
                Some(water) => self.brick_waters.insert(id, water),
                None => self.brick_waters.remove(&id),
            };
        }
        let definitions = &self.definitions;
        self.chunks
            .flush(&mut self.physics, &mut self.parked, |id| {
                let brick = bricks.get(&id)?;
                let definition = definitions.get(brick).ok()?;
                Some(crate::simulation::brick_shape(brick, definition))
            });
        self.waters = self
            .map_waters
            .iter()
            .chain(self.brick_waters.values())
            .cloned()
            .collect();
        self.water_generation = next_water_generation();
        bri_physics::detect_collisions(&mut self.physics);
        Ok(true)
    }
    /// Replace the map's own liquids (the Environment window laid a sea
    /// over a flat map, or took it away), keeping the water bricks.
    pub fn set_map_waters(&mut self, waters: Vec<Water>) {
        self.map_waters = waters;
        self.waters = self
            .map_waters
            .iter()
            .chain(self.brick_waters.values())
            .cloned()
            .collect();
        self.water_generation = next_water_generation();
    }
    /// Changes when `tinted_waters` may give different liquids (before paint).
    pub fn water_generation(&self) -> u64 {
        self.water_generation
    }
    /// Every liquid with its v20 `waterColor`: each water brick in the colour
    /// it is painted in `palette`, then map water.
    pub fn tinted_waters(
        &self,
        bricks: &bri_world::Bricks,
        palette: &[[f32; 4]],
    ) -> Vec<crate::water::TintedWater> {
        let bricks = self.brick_waters.iter().map(|(id, w)| {
            let paint = bricks
                .get(id)
                .and_then(|b| palette.get(usize::from(b.color)))
                .copied()
                .unwrap_or([1.0; 4]);
            crate::water::TintedWater {
                water: w.clone(),
                color: crate::water::brick_water_color(paint),
                brick: true,
            }
        });
        let map = self.map_waters.iter().map(|w| crate::water::TintedWater {
            water: w.clone(),
            color: w.tint.unwrap_or(crate::water::MAP_WATER_COLOR),
            brick: false,
        });
        bricks.chain(map).collect()
    }
    /// Linked bricks and their openings.
    pub fn links(&self) -> &crate::links::Links {
        &self.links
    }
    pub fn physics(&self) -> &PhysicsWorld {
        &self.physics
    }
    /// Camera volume in the same open/closed portal geometry as the walking
    /// motor. In particular, a wall behind a live opening is cut away, while
    /// the frame and the destination room still stop the camera.
    pub fn portal_camera_position(&self, eye: Vec3, forward: Vec3, distance: f32) -> Result<Vec3> {
        ensure!(
            distance.is_finite() && (0.0..=40.0).contains(&distance),
            "Invalid portal camera distance"
        );
        let hit = self.portal_camera_hit(eye, forward, distance)?;
        let travel = hit.map_or(distance, |(travel, _)| (travel - 0.02).max(0.0));
        Ok(eye - forward.normalize() * travel)
    }
    /// First camera-volume hit in one portal-clipped space. The returned
    /// surface normal lets vehicle cameras keep their authored wall back-off.
    /// Their ray extends past the eye and can exceed the player boom's 40 units.
    pub fn portal_camera_hit(
        &self,
        eye: Vec3,
        forward: Vec3,
        distance: f32,
    ) -> Result<Option<(f32, Vec3)>> {
        use bri_motor::torque::{Box3, Soup};
        use rapier3d::parry::query::{ShapeCastOptions, cast_shapes};
        ensure!(
            eye.is_finite()
                && forward.is_finite()
                && forward.length_squared() > 0.1
                && distance.is_finite()
                && (0.0..=2000.0).contains(&distance),
            "Invalid portal camera sweep"
        );
        let backward = -forward.normalize();
        let end = eye + backward * distance;
        let radius = 0.15;
        let region = Box3 {
            min: eye.min(end) - Vec3::splat(radius),
            max: eye.max(end) + Vec3::splat(radius),
        };
        let query = self
            .physics
            .query_pipeline_with_filter(QueryFilter::default().exclude_sensors());
        let mut soup = Soup::gather(&query, &self.physics.bodies, region, eye, &self.chunks);
        // A doorway has two faces on one plane. The body's overlap margin
        // admits both very close to it; a camera point occupies one side,
        // so only that side may replace the backing geometry.
        let mut passages = self.links.passages().clone();
        passages.list.retain(|p| p.side(eye) >= 0.0);
        soup.open_passages(
            &query,
            &self.physics.bodies,
            &passages,
            eye,
            region,
            &self.chunks,
        );
        let shape = Ball::new(radius);
        let options = ShapeCastOptions {
            max_time_of_impact: distance,
            ..Default::default()
        };
        let velocity = Vector::from_array(backward.to_array());
        let mut nearest = None;
        // Soup vertices are relative to the camera, preserving precision far
        // from the origin. Fan triangles retain the clipped polygon's edges.
        for poly in &soup.polys {
            let points = soup.verts(poly);
            for i in 1..points.len().saturating_sub(1) {
                let triangle = Triangle::new(
                    Vector::from_array(points[0].to_array()),
                    Vector::from_array(points[i].to_array()),
                    Vector::from_array(points[i + 1].to_array()),
                );
                if let Some(hit) = cast_shapes(
                    &Pose::IDENTITY,
                    velocity,
                    &shape,
                    &Pose::IDENTITY,
                    Vector::ZERO,
                    &triangle,
                    options,
                )
                .map_err(|_| anyhow::anyhow!("Unsupported portal camera polygon"))?
                    && hit.time_of_impact < distance
                    && nearest.is_none_or(|(travel, _)| hit.time_of_impact < travel)
                {
                    nearest = Some((hit.time_of_impact, Vec3::from_array(hit.normal2.to_array())));
                }
            }
        }
        Ok(nearest)
    }
    /// Stream the map's terrain collision around the predicted body, exactly
    /// like the server's `Simulation`.
    pub fn attach_terrain(
        &mut self,
        fields: Vec<std::sync::Arc<bri_content::terrain_field::TerrainField>>,
    ) -> Result<()> {
        let mut stream = crate::map::TerrainStream::new(fields, MAP_TAG, Vec::new())?;
        stream.update(&mut self.physics);
        self.terrain = Some(stream);
        Ok(())
    }
    fn stream_terrain(&mut self) {
        if let Some(terrain) = &mut self.terrain {
            terrain.update(&mut self.physics);
        }
    }
}

/// What the walking motor gets from an input. A tool in hand that takes
/// the jet button for its own action (an image with a `jet` command) keeps
/// the press from jetting: the server still sees the press as the tool's
/// trigger. Host and prediction both use this, so neither jets.
pub fn motor_input(input: MoveInput, tool_takes_jet: bool) -> MoveInput {
    MoveInput {
        jet: input.jet && !tool_takes_jet,
        ..input
    }
}

/// The vehicle a client drives, as it predicts it.
pub struct DriveSpawn {
    /// The vehicle's identity, definition and scale; its transform is
    /// replaced by the first replicated motion.
    pub spawn: bri_vehicles::Spawn,
    pub seat: usize,
    /// The driver's steering prefs: strafe steering off, auto-return off.
    pub prefs: (bool, bool),
    /// Its engine is switched off: the predicted moves take no throttle or
    /// strafe from it, as the host's do not.
    pub powered_off: bool,
}
/// The driven vehicle's copy in the collision mirror. Torque predicts the
/// object a client controls by running its moves on the client
/// (`GameConnection` moves, `Vehicle::processTick` on the ghost) and
/// corrects it from the server's state; this does the same with the host's
/// own vehicle code and one input per 120 Hz tick.
/// One newly simulated trip of the driven body. The entry is observed
/// from its authoritative motor/physics middle, independent of the model root.
#[derive(Clone, Copy)]
pub struct DriveCrossing {
    pub carry: glam::Affine3A,
    pub entry: Option<bri_content::passage::Passage>,
}
struct Drive {
    world: bri_vehicles::VehiclesWorld,
    id: bri_vehicles::VehicleId,
    occupant: bri_vehicles::Occupant,
    prefs: (bool, bool),
    /// Its engine is switched off (`setVehiclePowered`).
    powered_off: bool,
    /// A player-type mount the rider controls (`Some(horse)`): its move maps
    /// to the mount's controls, not a driver's.
    actor: Option<bool>,
    /// Inputs the host has not yet shown in a pose, oldest first.
    pending: VecDeque<(u64, MoveInput)>,
    /// The newest input a pose included: the mouse turn of the first
    /// pending input is measured from it, as the host measures it.
    base: Option<MoveInput>,
    restored_tick: Option<u64>,
    acknowledged: u64,
    frame: bri_content::passage::PassageFrame,
    vehicle_origin: bri_content::passage::PassageFrame,
    rider_origin: bri_content::passage::PassageFrame,
    /// The predicted body before and after the newest step.
    previous: bri_vehicles::Transform,
    current: bri_vehicles::Transform,
    previous_centre: Vec3,
    current_centre: Vec3,
    /// The steering wheel before and after the newest step: the wheel the
    /// client draws turns with the prediction's own ticks, not in the
    /// replicated poses' steps.
    previous_steer: f32,
    current_steer: f32,
}
impl Drive {
    fn step(
        &mut self,
        mirror: &mut CollisionMirror,
        input: &MoveInput,
        last: Option<&MoveInput>,
        vehicles: &mut BTreeMap<u64, MirroredVehicle>,
        now: Option<u64>,
    ) -> Result<Option<DriveCrossing>> {
        // Carry each mirrored kart forward from its newest pose to the tick
        // this step predicts: the pose is a round trip old, and a surface
        // left where the kart then was meets the predicted kart early — the
        // correction that follows is the lurch the player feels. A pose too
        // old to trust (a lost burst of datagrams) stays where it is. The
        // yields the host's own pushes have earned meanwhile carry it on.
        if let Some(now) = now {
            for kart in vehicles.values() {
                let age = now
                    .saturating_sub(kart.pose_tick)
                    .min(MAX_EXTRAPOLATION_TICKS) as f32
                    / TICKS_PER_SECOND;
                kart.place(
                    &mut mirror.physics,
                    (
                        kart.pose.0 + kart.velocity * age + kart.yielded,
                        kart.pose.1,
                    ),
                );
            }
        }
        let from = self.world.centre(&mirror.physics, self.id);
        let last = last.map_or((input.yaw, input.pitch), |l| (l.yaw, l.pitch));
        let controls = match self.actor {
            Some(horse) => crate::session::actor_controls(input, false, horse),
            None => {
                crate::session::driver_controls(input, last, false, self.prefs, self.powered_off)
            }
        };
        self.world
            .set_controls(self.occupant.owner, self.occupant.id, controls)?;
        let actor_passed = self
            .world
            .pre_step_through(
                &mut mirror.physics,
                &mirror.waters,
                &mirror.chunks,
                mirror.links.passages(),
                // The same wheel-surface resolver the host uses, built
                // from disjoint fields of the mirror: host and prediction
                // weigh a tyre's grip by the same surface kind.
                Some(&crate::map::WheelSurfaces {
                    map_handles: &mirror.map_handles,
                    map_surfaces: &mirror.surfaces,
                    terrain: mirror.terrain.as_ref(),
                }),
            )?
            .into_iter()
            .find_map(|(id, carry)| (id == self.id).then_some(carry));
        let before = self.world.centre(&mirror.physics, self.id);
        mirror
            .physics
            .step_with_events(self.world.portal_contacts(), &());
        // The solver holds a mirrored kart still, so the predicted kart
        // running into one would stop dead or bounce back as off a wall —
        // what `share_contacts` exists to undo on the host. Share the hit
        // with each mirrored kart as the host shares one with a standing
        // player, with the kart's own mass, before the impacts are judged.
        // The kick the mirrored kart would take as a free body is not
        // thrown away: the host's kart-vs-kart hits push both karts, and
        // the surface carries the push on meanwhile, or a kart pushing
        // another sticks to its old pose until the next pose arrives.
        // The kart's own share stays with its pose, which is authoritative.
        let dt = 1.0 / TICKS_PER_SECOND;
        for kart in vehicles.values_mut() {
            let kick = self
                .world
                .share_contacts(&mut mirror.physics, kart.collider, kart.mass);
            if kick == Vec3::ZERO {
                // No hit this tick: the guess at the kart's push decays,
                // as its own drag would, rather than carrying it on forever.
                kart.yield_velocity *= 0.5;
            } else {
                kart.yield_velocity += kick;
            }
            kart.yielded += kart.yield_velocity * dt;
        }
        self.world.post_step(&mut mirror.physics)?;
        self.world.drain_intents();
        self.previous = self.current.clone();
        self.previous_steer = self.current_steer;
        self.previous_centre = self.current_centre;
        // Through an opening of a linked brick, as the host carries it; the
        // step it was drawn from is carried too, so it never slides across.
        let after = self.world.centre(&mirror.physics, self.id);
        let passed = match actor_passed {
            Some(carry) => Some(carry),
            None => match (before, after) {
                (Some(before), Some(after)) => {
                    let (_, carry) = mirror.links.passages().travel(before, after);
                    if let Some(carry) = &carry {
                        self.world.carry(&mut mirror.physics, self.id, carry)?;
                    }
                    carry
                }
                _ => None,
            },
        };
        if let Some(carry) = passed {
            self.frame.advance(&carry);
            self.previous_centre = carry.transform_point3(self.previous_centre);
            let (_, turn, _) = carry.to_scale_rotation_translation();
            let previous = glam::Vec3::from(self.previous.position);
            let at = if self.actor.is_some() {
                let snapshot = self
                    .world
                    .vehicle_snapshot(&mirror.physics, self.id)
                    .ok_or_else(|| anyhow::anyhow!("Predicted vehicle is gone"))?;
                let middle = self
                    .world
                    .centre(&mirror.physics, self.id)
                    .ok_or_else(|| anyhow::anyhow!("Predicted vehicle is gone"))?
                    .y
                    - snapshot.transform.position[1];
                bri_motor::player::carry_feet(&carry, previous, middle)
            } else {
                carry.transform_point3(previous)
            };
            let rotation = glam::Quat::from_array(self.previous.rotation);
            let rotation = if self.actor.is_some() {
                let forward = rotation * Vec3::NEG_Z;
                let yaw = forward.x.atan2(-forward.z);
                glam::Quat::from_rotation_y(-bri_content::passage::carried_yaw(&carry, yaw))
            } else {
                turn * rotation
            };
            self.previous = bri_vehicles::Transform {
                position: at.to_array(),
                rotation: rotation.normalize().to_array(),
            };
        }
        let (transform, steer) = self.body(mirror)?;
        self.current = transform;
        self.current_steer = steer;
        self.current_centre = self
            .world
            .shown_centre(&mirror.physics, self.id)
            .ok_or_else(|| anyhow::anyhow!("Predicted vehicle is gone"))?;
        Ok(passed.map(|carry| {
            let entry = from
                .zip(self.world.centre(&mirror.physics, self.id))
                .and_then(|(from, to)| {
                    mirror
                        .links
                        .passages()
                        .first(from, carry.inverse().transform_point3(to))
                })
                .map(|(entry, _)| *entry);
            DriveCrossing { carry, entry }
        }))
    }
    /// The predicted body's shown transform and its steering wheel.
    fn body(&self, mirror: &CollisionMirror) -> Result<(bri_vehicles::Transform, f32)> {
        let v = self
            .world
            .vehicle_snapshot(&mirror.physics, self.id)
            .ok_or_else(|| anyhow::anyhow!("Predicted vehicle is gone"))?;
        Ok((v.shown_transform(), v.steering))
    }
}
/// Prediction ticks per second: poses age in ticks, and their velocity
/// carries a mirrored surface forward in seconds by this.
const TICKS_PER_SECOND: f32 = 120.0;
/// Ticks a mirrored kart's surface is carried past its newest pose: a pose
/// older than this (a lost burst of datagrams) is too stale to say where
/// the kart is, so the surface stays where the host last saw it.
const MAX_EXTRAPOLATION_TICKS: u64 = 24;
/// A remote vehicle mirrored into the collision world: a solid at its
/// replicated pose. The host collides every live vehicle with every other,
/// so a client's predicted body must too — without these copies the kart a
/// client drives passes through the karts around it. Like the mirrored
/// players, the body is kinematic and placed, never simulated: the host's
/// poses are authoritative, and a second dynamic copy of a remote kart
/// would only disagree with it.
struct MirroredVehicle {
    body: RigidBodyHandle,
    collider: ColliderHandle,
    /// The pose the body was placed at, and the spawn's scale its collider
    /// was built from: a moved pose repositions the body, a changed scale
    /// reshapes it.
    pose: (Vec3, glam::Quat),
    scale: f32,
    /// The definition's mass: what a hit on this kart is shared with, as
    /// [`VehiclesWorld::share_contacts`] shares one with a standing player.
    mass: f32,
    /// The host tick the newest pose was taken at, and the velocity it
    /// carried: the pose reaches the client a round trip old, so
    /// [`Drive::step`] carries the surface forward to the tick it predicts
    /// with these, or a kart met at speed meets where the host's kart was,
    /// not where it is.
    pose_tick: u64,
    velocity: Vec3,
    /// The surface's own guess of the push the host's kart has earned since
    /// that pose — the shares it has taken — carried on as a velocity and
    /// the displacement it has moved: the host's kart-vs-kart hits push both
    /// karts, and a surface that never gives way sticks the pushing kart to
    /// its old pose until the next pose arrives. Each new pose resets them,
    /// carrying the push the host actually gave. A hit's share feeds the
    /// guessed velocity, which decays between hits as the kart's own drag
    /// would — carried on unchanged, a stale guess would let the surface
    /// run out of reach of the kart it pretends to be.
    yielded: Vec3,
    yield_velocity: Vec3,
}
impl MirroredVehicle {
    fn attach(
        physics: &mut PhysicsWorld,
        d: &bri_vehicles::Definition,
        id: u64,
        scale: f32,
        pose: (Vec3, glam::Quat),
        pose_tick: u64,
        velocity: Vec3,
    ) -> Result<Self> {
        // The hull the host's own collider carries, at the spawn's scale.
        let (shape, offset) = bri_vehicles::body_shape(d, scale)?;
        let (body, collider) = physics.insert(
            RigidBodyBuilder::kinematic_position_based()
                .pose(Pose::from_parts(pose.0, pose.1))
                .can_sleep(false),
            ColliderBuilder::new(shape)
                .position(offset)
                .friction(d.friction)
                .restitution(d.restitution)
                // Tagged as the host tags its vehicle colliders.
                .user_data(crate::session::VEHICLE_TAG | u128::from(id)),
        );
        Ok(Self {
            body,
            collider,
            pose,
            scale,
            mass: d.mass,
            pose_tick,
            velocity,
            yielded: Vec3::ZERO,
            yield_velocity: Vec3::ZERO,
        })
    }
    /// Put the body at its new pose at once, waking it, as the mirror's
    /// players are placed: queried, not stepped here.
    fn place(&self, physics: &mut PhysicsWorld, pose: (Vec3, glam::Quat)) {
        physics.bodies[self.body].set_position(Pose::from_parts(pose.0, pose.1), true);
    }
}
pub struct Predictor {
    world: CollisionMirror,
    player: Player,
    /// The vehicle this client drives, predicted like the body is.
    drive: Option<Drive>,
    /// Newly predicted trips only; correcting/replaying an old pose does
    /// not announce a trip again to the camera or input frame.
    drive_passed: Option<DriveCrossing>,
    /// The host's archetype table, from its checkpoint.
    archetypes: Archetypes,
    pending: VecDeque<(u64, MoveInput)>,
    /// What the motor ran for each pending input ([`motor_input`]), so a
    /// replay runs exactly what was predicted.
    motor: VecDeque<MoveInput>,
    /// The tool in hand takes the jet button.
    tool_jet: bool,
    sequence: u64,
    acknowledged: u64,
    frame: bri_content::passage::PassageFrame,
    server_tick: Option<u64>,
    /// Other players' bodies at their latest poses: the motor bumps into
    /// and pushes off them as it does on the host.
    others: BTreeMap<u64, Player>,
    /// How many [`Self::set_others`] calls refreshed the collision world
    /// because a body was added, removed or moved.
    others_refreshes: u64,
    /// Remote vehicles mirrored as solids at their replicated poses, keyed
    /// by vehicle id: the predicted body collides with the karts around it
    /// as the host's does.
    vehicles: BTreeMap<u64, MirroredVehicle>,
    /// How many [`Self::set_vehicles`] calls refreshed the collision world
    /// because a body was added, removed, moved or reshaped.
    vehicles_refreshes: u64,
}
impl Predictor {
    /// Begin predicting from an authoritative state (normally the join pose).
    pub fn new(
        mut world: CollisionMirror,
        state: PlayerState,
        archetypes: Archetypes,
    ) -> Result<Self> {
        let tuning = archetypes.tuning(state.archetype, state.scale);
        let player = Player::attach(&mut world.physics, state, tuning)?;
        world.stream_terrain();
        Ok(Self {
            world,
            player,
            drive: None,
            drive_passed: None,
            archetypes,
            pending: VecDeque::new(),
            motor: VecDeque::new(),
            tool_jet: false,
            sequence: 0,
            acknowledged: 0,
            frame: Default::default(),
            server_tick: None,
            others: BTreeMap::new(),
            others_refreshes: 0,
            vehicles: BTreeMap::new(),
            vehicles_refreshes: 0,
        })
    }
    pub fn passage_frame(&self, driving: bool) -> bri_content::passage::PassageFrame {
        if driving {
            self.drive.as_ref().map_or(self.frame, |d| d.frame)
        } else {
            self.frame
        }
    }
    pub fn set_passage_frame(&mut self, frame: bri_content::passage::PassageFrame) -> Result<()> {
        ensure!(frame.valid(), "Invalid passage frame");
        self.frame = frame;
        Ok(())
    }
    pub fn state(&self) -> &PlayerState {
        self.player.state()
    }
    /// Where the predicted body's middle is above its feet.
    pub fn player_middle(&self) -> f32 {
        self.player.middle()
    }
    /// The predicted body's motor constants (its archetype at its scale).
    pub fn tuning(&self) -> &crate::player::PlayerTuning {
        self.player.tuning()
    }
    /// Whether the tool in hand takes the jet button ([`motor_input`]).
    /// The host's archetype table changed (a body tuned live): later ticks
    /// run the new numbers.
    /// The predicted body takes its new numbers now, as the host's does.
    pub fn set_archetypes(&mut self, archetypes: Archetypes) -> Result<()> {
        self.archetypes = archetypes;
        let state = self.player.state().clone();
        let tuning = self.archetypes.tuning(state.archetype, state.scale);
        if &tuning != self.player.tuning() {
            self.player
                .restore(&mut self.world.physics, state, tuning)?;
        }
        Ok(())
    }
    pub fn set_tool_jet(&mut self, takes: bool) {
        self.tool_jet = takes;
    }
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    /// Keep numbering inputs after an earlier predictor's last one (a new
    /// map): the server ignores sequences it has already seen.
    pub fn continue_after(&mut self, sequence: u64) {
        if self.pending.is_empty() {
            self.sequence = self.sequence.max(sequence);
            self.acknowledged = self.acknowledged.max(sequence);
        }
    }
    pub fn world(&self) -> &CollisionMirror {
        &self.world
    }
    /// See [`CollisionMirror::set_map_waters`].
    pub fn set_map_waters(&mut self, waters: Vec<Water>) {
        self.world.set_map_waters(waters);
    }
    pub fn sync_world(&mut self, bricks: &bri_world::Bricks) -> Result<bool> {
        self.world.sync(bricks)
    }
    pub fn set_broken_shapes(&mut self, broken: &BTreeSet<u32>) -> Result<bool> {
        self.world.set_broken_shapes(broken)
    }
    /// See [`CollisionMirror::set_map_movers`].
    pub fn set_map_movers(&mut self, states: &[bri_content::mover::MoverState], tick: u64) -> bool {
        self.world.set_map_movers(states, tick)
    }
    /// `sync_world` restricted to the bricks a replica change log names.
    pub fn sync_world_changes(
        &mut self,
        bricks: &bri_world::Bricks,
        candidates: impl IntoIterator<Item = BrickId>,
    ) -> Result<bool> {
        self.world.sync_changes(bricks, candidates)
    }
    /// Mirror the other players the host collides with (alive and on foot)
    /// at these states; anyone left out stops colliding.
    ///
    /// The client calls this every frame with the newest poses it holds,
    /// which change at most at the pose rate (and never with nobody else
    /// there), so a body already at its state is left alone and the
    /// collision world is refreshed only when a body was added, removed or
    /// moved. The refresh is a short physics step over the whole mirror
    /// ([`bri_physics::detect_collisions`]), which on a large build costs
    /// more than the rest of the call put together.
    pub fn set_others<'a>(
        &mut self,
        states: impl IntoIterator<Item = &'a PlayerState>,
    ) -> Result<()> {
        let own = self.player.state().owner;
        let mut seen = BTreeSet::new();
        let mut changed = false;
        for state in states {
            // A body no player state may hold (a host fault) is left out:
            // the copy stops colliding with it rather than failing.
            if state.owner == own || state.check_bounds().is_err() || !seen.insert(state.owner) {
                continue;
            }
            let tuning = self.archetypes.tuning(state.archetype, state.scale);
            let physics = &mut self.world.physics;
            // The body's pose is its feet, crouch and (for a mount) yaw at
            // its tuning; the rest of the state (its Torque tick phase,
            // velocity, energy) moves nothing here.
            let same_pose = |other: &Player| {
                let held = other.state();
                held.feet == state.feet
                    && held.crouched == state.crouched
                    && held.yaw == state.yaw
                    && held.pass_group == state.pass_group
                    && *other.tuning() == tuning
            };
            match self.others.get_mut(&state.owner) {
                Some(other) if same_pose(other) => continue,
                Some(other) => other.restore(physics, state.clone(), tuning)?,
                None => {
                    let other = Player::attach(physics, state.clone(), tuning)?;
                    self.others.insert(state.owner, other);
                }
            }
            self.others[&state.owner].place_now(&mut self.world.physics);
            changed = true;
        }
        let gone: Vec<_> = self
            .others
            .keys()
            .filter(|owner| !seen.contains(*owner))
            .copied()
            .collect();
        for owner in gone {
            if let Some(other) = self.others.remove(&owner) {
                other.despawn(&mut self.world.physics);
                changed = true;
            }
        }
        if changed {
            self.others_refreshes += 1;
            bri_physics::detect_collisions(&mut self.world.physics);
        }
        Ok(())
    }
    /// How many [`Self::set_others`] calls so far refreshed the collision
    /// world (a work count for tests and the frame trace).
    pub fn others_refreshes(&self) -> u64 {
        self.others_refreshes
    }
    /// Mirror the vehicles this client does not drive: solids at their
    /// replicated poses, so the predicted body collides with the karts
    /// around it as the host's does. The host's poses are authoritative, so
    /// the copies are kinematic and placed, like [`Self::set_others`]'
    /// players; a simulated copy of a remote kart would only disagree with
    /// the host's.
    ///
    /// Refreshed like [`set_others`]: the client calls this every frame, and
    /// the collision world refreshes only when a body was added, removed,
    /// moved or reshaped. A pose the mirror cannot take (not finite, or a
    /// definition the pack does not have) is left out: the copy stops
    /// colliding rather than failing prediction. The kart this client drives
    /// is left alone — its simulated body is already in the mirror.
    pub fn set_vehicles(
        &mut self,
        pack: &bri_vehicles::Pack,
        infos: &BTreeMap<u64, crate::session::VehicleInfo>,
        poses: &BTreeMap<u64, crate::session::VehiclePose>,
    ) -> Result<()> {
        let driven = self.drive.as_ref().map(|drive| drive.id.0);
        let mut seen = BTreeSet::new();
        let mut changed = false;
        for (id, pose) in poses {
            if Some(*id) == driven {
                continue;
            }
            let Some(info) = infos.get(id) else {
                continue;
            };
            let Some(definition) = pack.definitions.iter().find(|d| d.id == info.definition) else {
                continue;
            };
            let at = (
                Vec3::from(pose.position),
                glam::Quat::from_array(pose.rotation),
            );
            if !at.0.is_finite() || !at.1.is_finite() {
                continue;
            }
            if !seen.insert(*id) {
                continue;
            }
            // First sight, or a pose, scale or carried velocity the copy
            // does not hold: the tick and velocity are what carries the
            // surface forward between poses, so they must be the newest's.
            let at_pose = self.vehicles.get(id).is_some_and(|mirror| {
                mirror.pose == at
                    && mirror.scale == info.scale
                    && mirror.pose_tick == pose.tick
                    && mirror.velocity == Vec3::from(pose.velocity)
            });
            if at_pose {
                continue;
            }
            if self
                .vehicles
                .get(id)
                .is_some_and(|mirror| mirror.scale == info.scale)
            {
                // The same hull at a new pose: reposition the copy. The
                // next predicted step carries it forward from here, and the
                // pose carries the push the surface had been guessing.
                let mirror = self.vehicles.get_mut(id).expect("held above");
                mirror.place(&mut self.world.physics, at);
                mirror.pose = at;
                mirror.pose_tick = pose.tick;
                mirror.velocity = Vec3::from(pose.velocity);
                mirror.yielded = Vec3::ZERO;
                mirror.yield_velocity = Vec3::ZERO;
            } else {
                // First sight, or a new scale: a fresh body with the new hull.
                if let Some(old) = self.vehicles.remove(id) {
                    self.world.physics.remove_body(old.body);
                }
                let mirror = MirroredVehicle::attach(
                    &mut self.world.physics,
                    definition,
                    *id,
                    info.scale,
                    at,
                    pose.tick,
                    Vec3::from(pose.velocity),
                )?;
                self.vehicles.insert(*id, mirror);
            }
            changed = true;
        }
        // Vehicles the host no longer sends stop colliding.
        let gone: Vec<_> = self
            .vehicles
            .keys()
            .filter(|id| !seen.contains(*id))
            .copied()
            .collect();
        for id in gone {
            if let Some(mirror) = self.vehicles.remove(&id) {
                self.world.physics.remove_body(mirror.body);
                changed = true;
            }
        }
        if changed {
            self.vehicles_refreshes += 1;
            bri_physics::detect_collisions(&mut self.world.physics);
        }
        Ok(())
    }
    /// How many [`Self::set_vehicles`] calls so far refreshed the collision
    /// world (a work count for tests and the frame trace).
    pub fn vehicles_refreshes(&self) -> u64 {
        self.vehicles_refreshes
    }
    /// Advance one fixed tick. Returns the input's sequence number, which the
    /// caller sends on the movement channel, and the local motion events.
    pub fn step(&mut self, input: MoveInput) -> Result<(u64, MotionEvents)> {
        input.validate()?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Input sequence exhausted"))?;
        self.world.stream_terrain();
        let motor = motor_input(input, self.tool_jet);
        let events = self.player.step_through(
            &mut self.world.physics,
            motor,
            &self.world.waters,
            &self.world.chunks,
            self.world.links.passages(),
        )?;
        if self.pending.len() == INPUT_HISTORY {
            self.pending.pop_front();
            self.motor.pop_front();
        }
        if let Some(carry) = events.passed {
            self.frame.advance(&carry);
        }
        self.pending.push_back((sequence, input));
        self.motor.push_back(motor);
        self.sequence = sequence;
        Ok((sequence, events))
    }
    /// Record an input without running the walking motor (the player is
    /// seated in a vehicle; the server turns inputs into vehicle controls).
    /// A vehicle this client drives takes the input here, as on the host.
    pub fn record(&mut self, input: MoveInput) -> Result<u64> {
        input.validate()?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Input sequence exhausted"))?;
        if self.pending.len() == INPUT_HISTORY {
            self.pending.pop_front();
            self.motor.pop_front();
        }
        self.pending.push_back((sequence, input));
        self.motor.push_back(input);
        self.sequence = sequence;
        if let Some(drive) = &mut self.drive {
            let last = drive.pending.back().map(|(_, i)| *i).or(drive.base);
            if drive.pending.len() == INPUT_HISTORY {
                drive.base = drive.pending.pop_front().map(|(_, i)| i);
            }
            drive.pending.push_back((sequence, input));
            self.world.stream_terrain();
            // The host tick this input predicts: the newest authoritative
            // pose is at `restored_tick` with `acknowledged` inputs in it,
            // and one tick has passed per input recorded since.
            let now = drive
                .restored_tick
                .map(|tick| tick + sequence.saturating_sub(drive.acknowledged));
            match drive.step(
                &mut self.world,
                &input,
                last.as_ref(),
                &mut self.vehicles,
                now,
            ) {
                Ok(Some(crossing)) => {
                    self.drive_passed = Some(match self.drive_passed {
                        Some(old) => DriveCrossing {
                            carry: crossing.carry * old.carry,
                            entry: old.entry,
                        },
                        None => crossing,
                    });
                }
                Ok(None) => {}
                Err(error) => self.stop_drive(Some(&error)),
            }
        }
        Ok(sequence)
    }
    /// Stop predicting the driven vehicle: its copy leaves the mirror and
    /// the rider is solid again. Never fails; a copy that is already gone
    /// has nothing left to remove. `why` is logged when prediction failed,
    /// and the vehicle is then shown at the host's poses.
    /// Consume trips made by newly recorded driving inputs, in order.
    /// Authoritative correction replays do not publish old trips again.
    pub fn take_drive_passed(&mut self) -> Option<DriveCrossing> {
        self.drive_passed.take()
    }
    fn stop_drive(&mut self, why: Option<&anyhow::Error>) {
        self.drive_passed = None;
        let Some(mut old) = self.drive.take() else {
            return;
        };
        if let Some(why) = why {
            eprintln!("Vehicle prediction stopped: {why:#} (showing the host's poses)");
        }
        let _ = old.world.remove(&mut self.world.physics, old.id);
        old.world.drain_intents();
        self.player.set_solid(&mut self.world.physics, true);
        bri_physics::detect_collisions(&mut self.world.physics);
    }
    /// Whether a driven vehicle is being predicted.
    pub fn driving(&self) -> bool {
        self.drive.is_some()
    }
    /// Start predicting the vehicle this client drives from its replicated
    /// motion, or stop (`None`). A player-type mount runs on its own motor.
    pub fn drive(
        &mut self,
        vehicle: Option<(bri_vehicles::Pack, DriveSpawn, bri_vehicles::Motion)>,
    ) -> Result<()> {
        self.stop_drive(None);
        let Some((pack, setup, motion)) = vehicle else {
            return Ok(());
        };
        ensure!(motion.passage_frame.valid(), "Invalid driven passage frame");
        let mut world = bri_vehicles::VehiclesWorld::new(pack)?;
        world.set_prediction(true);
        let mut spawn = setup.spawn;
        spawn.transform = motion.transform.clone();
        spawn.spawn_id = None;
        spawn.respawn_ticks = None;
        let id = spawn.id;
        let actor = world
            .definition(&spawn.definition)
            .map(|d| {
                d.is_actor()
                    .then_some(d.family == bri_vehicles::Family::Horse)
            })
            .ok_or_else(|| anyhow::anyhow!("Unknown vehicle {}", spawn.definition))?;
        world.spawn(&mut self.world.physics, spawn)?;
        // The predicted body rides, sized as the host sizes it.
        let occupant = crate::session::rider(self.player.state().owner, self.player.tuning());
        let seated = (|| -> Result<()> {
            bri_physics::detect_collisions(&mut self.world.physics);
            let seat = world
                .seat_position(&self.world.physics, id, setup.seat)
                .ok_or_else(|| anyhow::anyhow!("No such seat"))?;
            world.mount(&self.world.physics, id, setup.seat, occupant, seat)?;
            world.restore_motion(&mut self.world.physics, id, &motion)
        })();
        if let Err(error) = seated {
            let _ = world.remove(&mut self.world.physics, id);
            bri_physics::detect_collisions(&mut self.world.physics);
            return Err(error);
        }
        world.drain_intents();
        // The host's seated riders are sensors, so its vehicle never hits them.
        self.player.set_solid(&mut self.world.physics, false);
        let centre = world
            .shown_centre(&self.world.physics, id)
            .ok_or_else(|| anyhow::anyhow!("Predicted vehicle is gone"))?;
        let steer = world
            .vehicle_snapshot(&self.world.physics, id)
            .map_or(0., |v| v.steering);
        // The mirrored copy of this kart, if one stood in the mirror while
        // the client was on foot, makes way for the simulated body.
        if let Some(mirror) = self.vehicles.remove(&id.0) {
            self.world.physics.remove_body(mirror.body);
        }
        self.drive = Some(Drive {
            world,
            id,
            occupant,
            prefs: setup.prefs,
            powered_off: setup.powered_off,
            actor,
            pending: VecDeque::new(),
            base: None,
            restored_tick: None,
            acknowledged: 0,
            frame: self.frame,
            vehicle_origin: motion.passage_frame,
            rider_origin: self.frame,
            previous: motion.transform.clone(),
            current: motion.transform,
            previous_centre: centre,
            current_centre: centre,
            previous_steer: steer,
            current_steer: steer,
        });
        Ok(())
    }
    /// Anchor a driven body's independent history to the same-tick rider pose.
    pub fn anchor_drive_frame(
        &mut self,
        vehicle: bri_content::passage::PassageFrame,
        rider: bri_content::passage::PassageFrame,
        current: bri_content::passage::PassageFrame,
    ) -> Result<()> {
        let frame = current
            .rebased(&vehicle, &rider)
            .ok_or_else(|| anyhow::anyhow!("Invalid driven frame anchor"))?;
        if let Some(drive) = &mut self.drive {
            drive.vehicle_origin = vehicle;
            drive.rider_origin = rider;
            drive.frame = frame;
        }
        Ok(())
    }
    /// The driven vehicle's steering prefs changed.
    pub fn set_drive_prefs(&mut self, prefs: (bool, bool)) {
        if let Some(drive) = &mut self.drive {
            drive.prefs = prefs;
        }
    }
    /// The driven vehicle's engine was switched off or on.
    pub fn set_drive_power(&mut self, powered_off: bool) {
        if let Some(drive) = &mut self.drive {
            drive.powered_off = powered_off;
        }
    }
    /// Correct the driven vehicle from the host's pose at `tick`, which
    /// includes this client's inputs up to `driver_input`: restore it and
    /// replay the inputs since. Returns the predicted body before the
    /// correction, for the renderer to blend from, or `None` when the pose
    /// is not newer than one already applied.
    pub fn drive_pose(
        &mut self,
        tick: u64,
        driver_input: u64,
        motion: &bri_vehicles::Motion,
    ) -> Result<Option<bri_vehicles::Transform>> {
        if self
            .drive
            .as_ref()
            .is_some_and(|d| d.restored_tick.is_some_and(|old| old >= tick))
        {
            return Ok(None);
        }
        if self.drive.is_some() && driver_input > self.sequence {
            let error = anyhow::anyhow!("Invalid future vehicle movement acknowledgement");
            self.stop_drive(Some(&error));
            return Ok(None);
        }
        let Some(drive) = &mut self.drive else {
            return Ok(None);
        };
        if drive.restored_tick.is_some_and(|old| old >= tick) {
            return Ok(None);
        }
        if driver_input < drive.acknowledged {
            return Ok(None);
        }
        ensure!(motion.passage_frame.valid(), "Invalid driven passage frame");
        drive.restored_tick = Some(tick);
        drive.acknowledged = driver_input;
        while drive
            .pending
            .front()
            .is_some_and(|(sequence, _)| *sequence <= driver_input)
        {
            drive.base = drive.pending.pop_front().map(|(_, i)| i);
        }
        let before = drive.current.clone();
        let replayed = (|| -> Result<()> {
            drive
                .world
                .restore_motion(&mut self.world.physics, drive.id, motion)?;
            drive.frame = motion
                .passage_frame
                .rebased(&drive.vehicle_origin, &drive.rider_origin)
                .ok_or_else(|| anyhow::anyhow!("Invalid driven frame anchor"))?;
            drive.current = motion.transform.clone();
            drive.previous = motion.transform.clone();
            drive.current_centre = drive
                .world
                .shown_centre(&self.world.physics, drive.id)
                .ok_or_else(|| anyhow::anyhow!("Predicted vehicle is gone"))?;
            drive.previous_centre = drive.current_centre;
            let steer = drive
                .world
                .vehicle_snapshot(&self.world.physics, drive.id)
                .map_or(0., |v| v.steering);
            drive.current_steer = steer;
            drive.previous_steer = steer;
            let inputs: Vec<(u64, MoveInput)> = drive.pending.iter().copied().collect();
            let mut last = drive.base;
            for (sequence, input) in &inputs {
                // The host tick this input predicts, as above: the pose at
                // `tick` carries `driver_input` in it.
                let now = tick.checked_add(sequence.saturating_sub(driver_input));
                drive.step(
                    &mut self.world,
                    input,
                    last.as_ref(),
                    &mut self.vehicles,
                    now,
                )?;
                last = Some(*input);
            }
            Ok(())
        })();
        if let Err(error) = replayed {
            self.stop_drive(Some(&error));
            return Ok(None);
        }
        Ok(Some(before))
    }
    /// The driven vehicle before and after its newest predicted step.
    pub fn driven(&self) -> Option<(u64, &bri_vehicles::Transform, &bri_vehicles::Transform)> {
        self.drive
            .as_ref()
            .map(|d| (d.id.0, &d.previous, &d.current))
    }
    /// The driven vehicle's steering wheel before and after its newest
    /// predicted step: the wheel the client draws turns with the
    /// prediction's own ticks, not in the replicated poses' steps.
    pub fn driven_steer(&self) -> Option<(f32, f32)> {
        self.drive
            .as_ref()
            .map(|d| (d.previous_steer, d.current_steer))
    }
    /// Travel middles at the two shown poses; rendering interpolates these
    /// to decide when the mounted view has reached a pending crossing.
    pub fn driven_centres(&self) -> Option<(Vec3, Vec3)> {
        self.drive
            .as_ref()
            .map(|d| (d.previous_centre, d.current_centre))
    }
    /// Player-type mounts remain upright and travel by their motor middle.
    pub fn drive_actor_middle(&self) -> Option<f32> {
        let d = self.drive.as_ref()?;
        d.actor.map(|_| d.current_centre.y - d.current.position[1])
    }
    /// The most recent inputs, oldest first, for redundant datagrams.
    pub fn recent(&self, count: usize) -> impl Iterator<Item = &(u64, MoveInput)> {
        self.pending
            .iter()
            .skip(self.pending.len().saturating_sub(count))
    }
    /// Read-only admission shared with presentation, which must reject a stale
    /// body/ack before changing spawn identity or pending passage state.
    pub fn admits_pose(&self, tick: u64, ack: u64, owner: bri_world::OwnerId) -> Result<bool> {
        if self.server_tick.is_some_and(|old| old >= tick) {
            return Ok(false);
        }
        ensure!(
            ack <= self.sequence && owner == self.player.state().owner,
            "Invalid movement acknowledgement"
        );
        Ok(ack >= self.acknowledged)
    }
    /// Apply an authoritative pose. Returns the visual discontinuity
    /// (old predicted feet minus corrected feet) so the renderer can blend it
    /// out, or `None` when the pose is older than one already applied.
    pub fn reconcile(
        &mut self,
        tick: u64,
        ack: u64,
        state: PlayerState,
        frame: bri_content::passage::PassageFrame,
    ) -> Result<Option<Vec3>> {
        if !self.admits_pose(tick, ack, state.owner)? {
            return Ok(None);
        }
        ensure!(frame.valid(), "Invalid passage frame");
        let predicted = self.player.state().clone();
        self.frame = frame;
        let tuning = self.archetypes.tuning(state.archetype, state.scale);
        self.player
            .restore(&mut self.world.physics, state, tuning)?;
        self.world.stream_terrain();
        while self
            .pending
            .front()
            .is_some_and(|(sequence, _)| *sequence <= ack)
        {
            self.pending.pop_front();
            self.motor.pop_front();
        }
        for input in &self.motor {
            let events = self.player.step_through(
                &mut self.world.physics,
                *input,
                &self.world.waters,
                &self.world.chunks,
                self.world.links.passages(),
            )?;
            if let Some(carry) = events.passed {
                self.frame.advance(&carry);
            }
        }
        self.server_tick = Some(tick);
        self.acknowledged = ack;
        let corrected = self.player.state();
        // The mirror is not bit-identical to the server world (collider order,
        // other bodies), so replays can differ by float noise. Keep the local
        // prediction's motion through sub-millimeter differences rather than
        // jittering; everything else the host decided (a rope tied to the
        // player, say) is taken as it is.
        if Vec3::from(predicted.feet).distance(Vec3::from(corrected.feet)) < NOISE
            && Vec3::from(predicted.velocity).distance(Vec3::from(corrected.velocity))
                < NOISE * 10.0
            && predicted.grounded == corrected.grounded
            && predicted.crouched == corrected.crouched
            // A new archetype or scale always takes the authoritative body.
            && predicted.archetype == corrected.archetype
            && predicted.scale == corrected.scale
        {
            let mut kept = corrected.clone();
            kept.feet = predicted.feet;
            kept.velocity = predicted.velocity;
            let tuning = self.player.tuning().clone();
            self.player.restore(&mut self.world.physics, kept, tuning)?;
            return Ok(Some(Vec3::ZERO));
        }
        Ok(Some(
            Vec3::from(predicted.feet) - Vec3::from(corrected.feet),
        ))
    }
    /// Server-initiated relocation (respawn, teleport): discard in-flight inputs.
    pub fn teleport(&mut self, tick: u64, ack: u64, state: PlayerState) -> Result<()> {
        let tuning = self.archetypes.tuning(state.archetype, state.scale);
        self.player
            .restore(&mut self.world.physics, state, tuning)?;
        self.world.stream_terrain();
        self.pending.clear();
        self.motor.clear();
        self.server_tick = Some(tick);
        self.acknowledged = ack.min(self.sequence);
        Ok(())
    }
}
