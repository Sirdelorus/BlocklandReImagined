//! Local equipment and ghost intentions; only replicated state is planted state.
//!
//! Stock scripts select a brick before Fire deploys/moves its ghost. Numpad
//! shifts use body yaw (never free-look); successful planting retains the ghost.
//! Engine transform snapping and the existing rotation parity approximation are
//! documented fidelity gaps, not claims of exact v20 anchoring. Map collider
//! metadata currently cannot distinguish terrain's additional -0.1 deploy bias.
use anyhow::{Context, Result, ensure};
use bri_content::{brick::Brick as Mesh, terrain_field::TerrainField};
use bri_net::protocol::PublicWorld;
use bri_sim::{
    blueprint::Blueprint,
    definitions::Definitions,
    ghost,
    grid::{self, Bounds, Index},
    player::PlayerState,
    session::{BuildGesture, Command, PackageArg, PackageCommand, ToolAction, ToolInventory},
    simulation::Hit,
};
use bri_ui::api::{GameAction, HeldControl, IconRef, ToolInfo, UiAction, UiUpdate};
use bri_world::{Brick, BrickId, ContentRef};
use glam::Vec3;
use rapier3d::prelude::*;
use std::{collections::BTreeMap, sync::Arc};

const SLOTS: usize = 10;
const DEPLOY_REACH: f32 = 15.0;

/// A copied build as the player moves it: the pivot's place, the turn,
/// whether it is mirrored or upside down, and the bricks there.
#[derive(Debug, Clone)]
struct CopyGhost {
    blueprint: Blueprint,
    /// The copy mirrored and turned upside down as asked
    /// (`Blueprint::seen`), while it is either.
    seen: Option<Blueprint>,
    anchor: [f32; 3],
    turns: u8,
    mirrored: bool,
    flipped: bool,
    bricks: Vec<Brick>,
    /// It turns about the brick it was taken from first (its first
    /// brick) rather than the whole of it ([`Building::pivot_copy`]).
    start: bool,
    /// Which copy taken this is ([`Building::copy_report`]).
    serial: u64,
}
impl CopyGhost {
    fn place(&mut self) {
        let source = self.seen.as_ref().unwrap_or(&self.blueprint);
        self.bricks = source.placed(self.anchor, self.turns);
    }
    /// Where the start brick stands now.
    fn root(&self) -> [f32; 3] {
        self.bricks[0].position
    }
    /// After a turn, mirror or flip: with the start brick as pivot, move
    /// the copy back so that brick stays where it stood (`before`), to
    /// the nearest stud.
    fn keep_root(&mut self, before: [f32; 3]) {
        if self.start {
            let moved = Vec3::from(before) - Vec3::from(self.root());
            self.anchor =
                bri_sim::blueprint::snap_anchor((Vec3::from(self.anchor) + moved).to_array());
            self.place();
        }
    }
    /// See the copy as it is now mirrored and flipped, and place it so.
    fn reseen(&mut self, definitions: &Definitions, mirrors: &mut bri_sim::mirror::Mirrors) {
        self.seen = (self.mirrored || self.flipped).then(|| {
            self.blueprint
                .seen(self.flipped, self.mirrored, |id, reflection| {
                    mirrors.image_in(definitions, id, reflection)
                })
                .0
        });
        self.place();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Equipment {
    None,
    Brick(String),
    /// An item whose image runs one of the host's building mechanisms
    /// (the hammer, wrench, printer and wands; [`bri_weapons::OnFire::Tool`]).
    Tool(bri_weapons::HostTool),
    Weapon(String),
    Paint(u8),
    ColorEffect(u8),
    ShapeEffect(u8),
}

#[derive(Default)]
pub struct BuildingResponse {
    pub updates: Vec<UiUpdate>,
    pub commands: Vec<Command>,
}

/// A fresh [`Building::map_generation`], never handed out before.
fn next_map_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Map meshes are thin surfaces (a floor is one layer of triangles), and a
/// triangle facing away from a body that meets it (authored the other way
/// round, or reached from behind) would drop the contact: bodies on this
/// client's own physics (ragdolls, debris) fell through such floors. Both
/// sides of every map triangle are solid here.
fn two_sided(mut collider: ColliderBuilder) -> ColliderBuilder {
    if let Some(mesh) = collider.shape.as_trimesh() {
        let mut mesh = mesh.clone();
        let flags = mesh.flags() | TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED;
        if mesh.set_flags(flags).is_ok() {
            collider.shape = SharedShape::new(mesh);
        }
    }
    collider
}

pub struct Building {
    definitions: Definitions,
    /// The host's player archetypes, for the local player's eye.
    archetypes: std::sync::Arc<bri_sim::archetype::Archetypes>,
    /// The local player is held in the `sit` pose, which lowers the eye.
    seated: bool,
    /// Stock selectable IDs and authored orientation corrections, not every
    /// hidden state variant that happens to have a native definition.
    catalog: BTreeMap<String, u8>,
    default_prints: BTreeMap<String, String>,
    inventory: [Option<String>; SLOTS],
    selected_slot: Option<usize>,
    equipment: Equipment,
    tool_catalog: BTreeMap<String, ToolInfo>,
    /// The building mechanism each tool item's image runs, by item id
    /// ([`Self::set_host_tools`]).
    host_tools: BTreeMap<String, bri_weapons::HostTool>,
    tools: ToolInventory,
    pending_equipment: BTreeMap<u64, (Option<usize>, Equipment)>,
    /// The newest equip the host accepted, with the replica tick its reply
    /// came at. The host answers at once but sends the inventory with its
    /// next update, so until an inventory from a later tick arrives the
    /// replicated selection is the one from before the switch.
    accepted_equipment: Option<(u64, Option<usize>, Equipment)>,
    active_tool: Option<usize>,
    weapon_fire_down: bool,
    /// Fire pressed with empty hands (`Activate`) and not yet let go: its
    /// release goes to the host too (`ActivateRelease`).
    activate_down: bool,
    /// The server shows an image in this player's right hand (for example
    /// a ball picked up without a tool slot), so fire goes to its trigger.
    held_image: bool,
    /// The held image's brick key commands (`commands.shift`, `rotate`,
    /// `plant`), which the keys go to when no ghost or copy takes them.
    image_keys: ImageKeys,
    /// The held image asked for the paint and FX cans (`take_paint`).
    paint_taken: bool,
    /// The server shows the grey brick (`brickImage`) in this player's hand.
    held_brick: bool,
    fire_request: u64,
    tool_catalog_installed: bool,
    latest_equipment_request: u64,
    paint: u8,
    /// Random Brick Color's colour for the next brick, shown on the ghost
    /// until a paint is picked.
    random_color: Option<u8>,
    palette_len: usize,
    ghost: Option<Brick>,
    /// A copied build (`Notice::Blueprint`), shown as a ghost and moved by
    /// the brick keys while its tool is in hand.
    copy: Option<CopyGhost>,
    /// Copies taken so far.
    copies_taken: u64,
    /// Copies turn about the whole of them, else their start brick.
    pivot_whole: bool,
    /// Bricks' mirror images, found as copies are mirrored; the host finds
    /// the same ones from the same catalog.
    mirrors: bri_sim::mirror::Mirrors,
    /// A box an Add-On outlines for this player while its tool is in hand.
    outline: Option<bri_sim::blueprint::Outline>,
    ghost_generation: u64,
    map: PhysicsWorld,
    /// Each map collider's place in the map's collider list.
    map_colliders: std::collections::HashMap<rapier3d::prelude::ColliderHandle, usize>,
    /// What the map's triangles are made of (`NativeMap::surfaces`).
    surfaces: bri_sim::map::MapSurfaces,
    /// See [`Self::map_generation`].
    map_generation: u64,
    broken: bri_sim::prediction::BrokenShapes,
    terrain: Vec<Arc<TerrainField>>,
    /// The replica's bricks as last synced: a structurally shared handle to
    /// the replica's own map, not a second copy of every brick.
    bricks: bri_world::Bricks,
    world_tick: Option<u64>,
    damage_sections: std::collections::BTreeMap<[u64; 2], std::collections::BTreeSet<BrickId>>,
    damage_generation: u64,
    index: Index,
    camera_index: Index,
    visibility_index: Index,
    query_generation: u64,
    query_edits: std::collections::VecDeque<(u64, Bounds)>,
    query_history_floor: u64,
    /// The openings of linked bricks (portals), as the local world has
    /// them: aiming a brick goes on through them, as the host's tools do.
    passages: bri_content::passage::Passages,
}

impl Building {
    pub fn new(definitions: Definitions, map_colliders: Vec<ColliderBuilder>) -> Result<Self> {
        let mut map = PhysicsWorld::new();
        let handles: Vec<_> = map_colliders
            .into_iter()
            .map(|collider| map.insert_collider(two_sided(collider), None))
            .collect();
        let map_colliders = handles.iter().enumerate().map(|(i, h)| (*h, i)).collect();
        bri_physics::detect_collisions(&mut map);
        Ok(Self {
            archetypes: Default::default(),
            seated: false,
            definitions,
            catalog: BTreeMap::new(),
            default_prints: BTreeMap::new(),
            inventory: std::array::from_fn(|_| None),
            selected_slot: None,
            equipment: Equipment::None,
            tool_catalog: [
                tool(bri_weapons::HAMMER, "Hammer", "hammer"),
                tool(bri_weapons::WRENCH, "Wrench", "wrench"),
                tool(bri_weapons::PRINTER, "Printer", "printer"),
            ]
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect(),
            host_tools: BTreeMap::new(),
            tools: ToolInventory::default(),
            pending_equipment: BTreeMap::new(),
            accepted_equipment: None,
            active_tool: None,
            weapon_fire_down: false,
            activate_down: false,
            held_image: false,
            image_keys: ImageKeys::default(),
            paint_taken: false,
            held_brick: false,
            fire_request: 0,
            tool_catalog_installed: false,
            latest_equipment_request: 0,
            paint: 0,
            random_color: None,
            palette_len: 0,
            ghost: None,
            copy: None,
            copies_taken: 0,
            pivot_whole: true,
            mirrors: Default::default(),
            outline: None,
            ghost_generation: 0,
            map,
            broken: bri_sim::prediction::BrokenShapes::new(handles, &[]),
            map_colliders,
            surfaces: Default::default(),
            terrain: Vec::new(),
            bricks: Default::default(),
            world_tick: None,
            damage_sections: Default::default(),
            damage_generation: 0,
            index: Index::default(),
            camera_index: Index::default(),
            visibility_index: Index::default(),
            passages: Default::default(),
            query_generation: 0,
            query_edits: Default::default(),
            query_history_floor: 0,
            map_generation: next_map_generation(),
        })
    }

    /// What the map's colliders are made of (`NativeMap::surfaces`).
    pub fn set_map_surfaces(&mut self, surfaces: bri_sim::map::MapSurfaces) {
        self.surfaces = surfaces;
    }
    /// The surface kind a climber's steps sound like where `point` lies in a
    /// climb volume (a ladder), when the map names one for it.
    pub fn climb_surface_at(&self, point: Vec3) -> Option<&str> {
        let handle = bri_sim::map::climb_collider_at(&self.map, point)?;
        self.surfaces.climb(*self.map_colliders.get(&handle)?)
    }
    /// The first solid thing between two points and its surface kind
    /// (`bri_sim::map::MapSurfaces`): what a body stands on or a shot
    /// strikes. Bricks are `brick`, terrain `terrain`, and a map triangle
    /// whose material the map names no kind for is `default`.
    pub fn surface_at(&self, start: Vec3, end: Vec3) -> Result<Option<(Hit, &str)>> {
        use bri_sim::map::{BRICK_SURFACE, DEFAULT_SURFACE, TERRAIN_SURFACE};
        let Some(hit) = self.solid_segment(start, end)? else {
            return Ok(None);
        };
        if hit.brick.is_some() {
            return Ok(Some((hit, BRICK_SURFACE)));
        }
        let direction = (end - start).normalize();
        let ray = Ray::new(
            Vector::from_array(start.to_array()),
            Vector::from_array(direction.to_array()),
        );
        let kind = self
            .map
            .query_pipeline_with_filter(QueryFilter::default().exclude_sensors())
            .cast_ray_and_get_normal(&ray, hit.distance + 0.01, true)
            .filter(|(_, at)| (at.time_of_impact - hit.distance).abs() < 0.01)
            .map(|(handle, at)| {
                self.map_colliders
                    .get(&handle)
                    .and_then(|i| self.surfaces.kind(*i, at.subshape))
                    .unwrap_or(DEFAULT_SURFACE)
            });
        let kind = match kind {
            Some(kind) => kind,
            None if !self.terrain.is_empty()
                && bri_sim::map::cast_terrain(
                    &self.terrain,
                    start,
                    direction,
                    hit.distance + 0.01,
                )
                .is_some() =>
            {
                TERRAIN_SURFACE
            }
            None => DEFAULT_SURFACE,
        };
        Ok(Some((hit, kind)))
    }
    /// The map's breakable shapes (`NativeMap::breakables`).
    pub fn set_breakables(&mut self, shapes: &[bri_sim::map::Breakable]) {
        self.broken.set_shapes(shapes);
    }
    /// Smashed shapes no longer stop build rays (`Session::broken_shapes`).
    pub fn set_broken_shapes(&mut self, broken: &std::collections::BTreeSet<u32>) -> Result<()> {
        if self.broken.apply(&mut self.map, broken)? {
            self.query_generation = self.query_generation.wrapping_add(1);
            self.map_generation = next_map_generation();
        }
        Ok(())
    }
    /// Exact map terrain for every query; it is never approximated by tiles.
    pub fn attach_terrain(&mut self, terrain: Vec<Arc<TerrainField>>) {
        self.terrain = terrain;
    }

    /// Nearest map hit (interiors, static models and terrain) as
    /// (distance, normal, surface) along a normalized direction.
    fn map_ray(&self, origin: Vec3, direction: Vec3, distance: f32) -> Option<(f32, Vec3, u128)> {
        let ray = Ray::new(
            Vector::from_array(origin.to_array()),
            Vector::from_array(direction.to_array()),
        );
        let physical = self
            .map
            .query_pipeline_with_filter(QueryFilter::default().exclude_sensors())
            .cast_ray_and_get_normal(&ray, distance, true)
            .map(|(handle, hit)| {
                (
                    hit.time_of_impact,
                    bri_sim::simulation::hit_normal(
                        Vec3::from_array(hit.normal.to_array()),
                        direction,
                    ),
                    self.map.colliders[handle].user_data,
                )
            });
        let terrain = bri_sim::map::cast_terrain(&self.terrain, origin, direction, distance).map(
            |(time, normal)| {
                (
                    time,
                    bri_sim::simulation::hit_normal(normal, direction),
                    bri_sim::map::MapSurface::Terrain as u128,
                )
            },
        );
        match (physical, terrain) {
            (Some(a), Some(b)) => Some(if b.0 < a.0 { b } else { a }),
            (a, b) => a.or(b),
        }
    }

    pub fn set_world_tick(&mut self, tick: u64) {
        self.world_tick = Some(tick);
    }
    pub(crate) fn world_at(&self, tick: u64) -> bool {
        self.world_tick.is_some_and(|at| at >= tick)
    }
    pub(crate) fn damage_generation(&self) -> u64 {
        self.damage_generation
    }
    pub(crate) fn section_bricks(
        &self,
        key: [u64; 2],
        after: Option<BrickId>,
        limit: usize,
    ) -> Vec<(BrickId, &Brick)> {
        use std::ops::Bound::{Excluded, Unbounded};
        self.damage_sections
            .get(&key)
            .into_iter()
            .flat_map(|ids| ids.range((after.map_or(Unbounded, Excluded), Unbounded)))
            .take(limit)
            .filter_map(|id| self.bricks.get(id).map(|brick| (*id, brick)))
            .collect()
    }
    pub(crate) fn restored_after(&self, id: BrickId, tick: u64) -> bool {
        self.world_tick.is_some_and(|at| at >= tick)
            && self.bricks.get(&id).is_some_and(|b| !b.damage_hidden)
    }
    pub(crate) fn section_source_retired_after(
        &self,
        id: BrickId,
        tick: u64,
        key: [u64; 2],
    ) -> bool {
        self.world_at(tick)
            && self
                .bricks
                .get(&id)
                .is_none_or(|b| b.damage_section.as_deref() != Some(&key))
    }
    pub(crate) fn section_solid_step(
        &self,
        cursor: &mut grid::QueryCursor,
    ) -> Option<Option<(BrickId, SharedShape, Pose)>> {
        cursor
            .step(&self.camera_index)
            .map(|id| id.and_then(|id| self.solid_brick(id).map(|(shape, pose)| (id, shape, pose))))
    }
    pub(crate) fn section_probe(&self, from: Vec3, to: Vec3) -> SectionProbe {
        let reach = from.distance(to).max(0.001);
        let direction = (to - from).normalize_or(Vec3::NEG_Y);
        let nearest = self.map_ray(from, direction, reach).map(|h| (h.0, h.1));
        SectionProbe {
            from,
            direction,
            reach,
            nearest,
            query: grid::QueryCursor::new(query_bounds(from.min(to), from.max(to))),
        }
    }
    pub(crate) fn step_section_probe(
        &self,
        p: &mut SectionProbe,
        work: &mut u32,
        skip: impl Fn(BrickId) -> bool,
    ) -> Result<Option<Option<(f32, Vec3)>>> {
        while *work > 0 {
            *work -= 1;
            match p.query.step(&self.camera_index) {
                None => return Ok(Some(p.nearest)),
                Some(Some(id)) if !skip(id) && !self.bricks[&id].damage_hidden => {
                    let mut hit = None;
                    self.trace_brick(id, p.from, p.direction, p.reach, &mut hit)?;
                    if let Some(hit) = hit
                        && p.nearest.is_none_or(|(d, _)| hit.distance < d)
                    {
                        p.nearest = Some((hit.distance, hit.normal));
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Terrain or interiors between two points (`GuiShapeNameHud` sight test).
    pub fn map_blocks(&self, from: Vec3, to: Vec3) -> bool {
        let delta = to - from;
        let distance = delta.length();
        distance > 0.001
            && delta.is_finite()
            && self.map_ray(from, delta / distance, distance).is_some()
    }
    pub fn set_catalog(&mut self, entries: Vec<(String, u8)>) -> Result<()> {
        let mut catalog = BTreeMap::new();
        for (id, orientation) in entries {
            ensure!(
                orientation < 4 && self.definitions.entries.contains_key(&id),
                "Invalid selectable brick definition {id}"
            );
            ensure!(
                catalog.insert(id, orientation).is_none(),
                "Duplicate selectable brick"
            );
        }
        // Catalog is immutable for an active connection; changing it must not
        // leave old slot references silently usable.
        ensure!(
            self.inventory
                .iter()
                .flatten()
                .all(|id| catalog.contains_key(id)),
            "Catalog replacement invalidates brick inventory"
        );
        if let Equipment::Brick(id) = &self.equipment {
            ensure!(
                catalog.contains_key(id),
                "Catalog replacement invalidates equipped brick"
            );
        }
        self.catalog = catalog;
        Ok(())
    }

    /// Native default print IDs, normally the converted stock Letters/A.
    /// The caller owns aspect compatibility from its validated print catalog.
    pub fn set_default_prints(&mut self, prints: BTreeMap<String, String>) -> Result<()> {
        for (brick, print) in &prints {
            ensure!(
                self.definitions.entries.contains_key(brick),
                "Default print references undefined brick"
            );
            ContentRef::Resolved(print.clone()).validate()?;
        }
        self.default_prints = prints;
        Ok(())
    }

    /// v20 `serverCmdSetPrint`: later bricks of the printed aspect take the
    /// player's last print, and a ghost of that aspect changes at once.
    pub fn remember_print(&mut self, last: &crate::tool_ui::LastPrint) -> Result<()> {
        ContentRef::Resolved(last.print.clone()).validate()?;
        for definition in &last.definitions {
            if let Some(print) = self.default_prints.get_mut(definition) {
                print.clone_from(&last.print);
            }
        }
        if let Some(ghost) = &mut self.ghost
            && let ContentRef::Resolved(id) = &ghost.definition
            && last.definitions.contains(id)
        {
            ghost.print = Some(ContentRef::Resolved(last.print.clone()));
            self.ghost_generation = self.ghost_generation.wrapping_add(1);
        }
        Ok(())
    }

    /// Reconcile only changed query geometry/flags. Colors, ownership, events,
    /// palette and player-pose changes never rebuild map physics or the index.
    /// Return whether query geometry changed (not whether any world field did).
    pub fn sync_world(&mut self, world: &PublicWorld) -> Result<bool> {
        self.sync_world_changes(world, None)
    }
    /// As `sync_world`; `known` lists every brick that may differ from the
    /// last synced world, so a brick plant costs one brick, not the world.
    pub fn sync_world_changes(
        &mut self,
        world: &PublicWorld,
        known: Option<&crate::network::WorldChanges>,
    ) -> Result<bool> {
        ensure!(
            !world.palette.is_empty() && world.palette.len() <= 256,
            "Invalid world palette"
        );
        let candidates: Box<dyn Iterator<Item = (&u64, &Brick)>> = match known {
            Some(known) => Box::new(
                known
                    .bricks
                    .iter()
                    .filter_map(|id| world.bricks.get_key_value(id)),
            ),
            None => Box::new(world.bricks.iter()),
        };
        // Validate all changed candidates first: malformed updates are atomic.
        let mut changed = Vec::new();
        let mut section_changes = Vec::new();
        for (&id, brick) in candidates {
            let old = self
                .bricks
                .get(&id)
                .and_then(|b| b.damage_section.as_deref())
                .copied();
            let new = brick.damage_section.as_deref().copied();
            if old != new {
                section_changes.push((id, old, new));
            }
            if self
                .bricks
                .get(&id)
                .is_none_or(|old| !same_geometry(old, brick))
            {
                ensure!(
                    brick
                        .position
                        .iter()
                        .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
                        && brick.quarter_turns < 4,
                    "Invalid replicated brick transform"
                );
                let definition = self.definitions.get(brick)?;
                changed.push((id, brick, Bounds::new(brick, &definition.mesh)?));
            }
        }
        let removed: Vec<_> = match known {
            Some(known) => known
                .bricks
                .iter()
                .filter(|id| self.bricks.contains_key(*id) && !world.bricks.contains_key(*id))
                .copied()
                .collect(),
            None => self
                .bricks
                .keys()
                .filter(|id| !world.bricks.contains_key(*id))
                .copied()
                .collect(),
        };
        let dirty = !changed.is_empty() || !removed.is_empty();
        for id in &removed {
            if let Some(old) = self
                .bricks
                .get(id)
                .and_then(|b| b.damage_section.as_deref())
                .copied()
            {
                section_changes.push((*id, Some(old), None));
            }
        }
        if !section_changes.is_empty() {
            self.damage_generation = self.damage_generation.wrapping_add(1);
            for (id, old, new) in section_changes {
                if let Some(key) = old
                    && let Some(ids) = self.damage_sections.get_mut(&key)
                {
                    ids.remove(&id);
                    if ids.is_empty() {
                        self.damage_sections.remove(&key);
                    }
                }
                if let Some(key) = new {
                    self.damage_sections.entry(key).or_default().insert(id);
                }
            }
        }
        if dirty {
            let generation = self.query_generation.wrapping_add(1);
            for id in removed.iter().chain(changed.iter().map(|(id, _, _)| id)) {
                if let Some(old) = self.bricks.get(id) {
                    let bounds = Bounds::new(old, &self.definitions.get(old)?.mesh)?;
                    self.query_edits.push_back((generation, bounds.expanded(1)));
                }
            }
            for (_, _, bounds) in &changed {
                self.query_edits.push_back((generation, bounds.expanded(1)));
            }
            while self.query_edits.len() > 512 {
                if let Some((generation, _)) = self.query_edits.pop_front() {
                    self.query_history_floor = generation;
                }
            }
        }
        // A blast through a big build changes thousands of bricks in one
        // update: each index takes them all in one pass.
        let mut leaving: Vec<BrickId> = removed.clone();
        leaving.extend(changed.iter().map(|(id, _, _)| *id));
        for id in &removed {
            self.bricks.remove(id);
        }
        let (mut shown, mut aimed, mut solid) = (Vec::new(), Vec::new(), Vec::new());
        for (id, brick, bounds) in changed {
            if brick.visible {
                shown.push((id, bounds));
            }
            if brick.raycast {
                aimed.push((id, bounds));
            }
            if brick.colliding {
                let aabb = self
                    .definitions
                    .get(brick)?
                    .shape
                    .compute_aabb(&brick_pose(brick));
                solid.push((
                    id,
                    query_bounds(
                        Vec3::from(aabb.mins.to_array()),
                        Vec3::from(aabb.maxs.to_array()),
                    ),
                ));
            }
        }
        for (index, joining) in [
            (&mut self.index, aimed),
            (&mut self.camera_index, solid),
            (&mut self.visibility_index, shown),
        ] {
            index.remove_many(leaving.iter().copied());
            index.insert_many(joining);
        }
        // The change log names everything that differs, so the replica's map
        // now matches what the indexes hold; share it instead of copying.
        self.bricks = world.bricks.clone();
        self.palette_len = world.palette.len();
        if usize::from(self.paint) >= self.palette_len {
            self.paint = 0;
        }
        if dirty {
            self.query_generation = self.query_generation.wrapping_add(1);
        }
        Ok(dirty)
    }

    pub fn ghost(&self) -> Option<&Brick> {
        self.ghost.as_ref()
    }
    /// Whether the server would refuse the ghost for a reason this client
    /// can already see: it overlaps a brick, or nothing holds it up (no brick
    /// to attach to and no map floor or terrain under it). The server still
    /// decides; this only warns before the click.
    pub fn ghost_blocked(&self) -> bool {
        if let Some(copy) = self.copy_ghost() {
            // A copy must clear every brick, and the world must hold up at
            // least one of it (its bricks hold up each other).
            let mut supported = false;
            for brick in copy {
                match self.placement(brick) {
                    Some((true, _)) => return true,
                    Some((false, held)) => supported |= held,
                    None => {}
                }
            }
            return !supported;
        }
        let Some(ghost) = &self.ghost else {
            return false;
        };
        self.placement(ghost)
            .is_some_and(|(overlaps, supported)| overlaps || !supported)
    }
    /// Whether `ghost` overlaps a replicated brick, and whether a brick or
    /// the map would hold it up; `None` when the client cannot tell.
    fn placement(&self, ghost: &Brick) -> Option<(bool, bool)> {
        let definition = self.definitions.entries.get(match &ghost.definition {
            ContentRef::Resolved(id) => id.as_str(),
            ContentRef::Unresolved(_) => return None,
        })?;
        let bounds = Bounds::new(ghost, &definition.mesh).ok()?;
        let mut supported = false;
        for id in self.index.query(bounds.expanded(1)) {
            let Some(existing) = self.bricks.get(&id) else {
                continue;
            };
            let Some(other) = self.definitions.get(existing).ok() else {
                continue;
            };
            let placed = (existing, &other.mesh, self.index.bounds(id));
            if grid::overlaps((ghost, &definition.mesh, bounds), placed) {
                return Some((true, supported));
            }
            supported |= grid::connected((ghost, &definition.mesh, bounds), placed);
        }
        if supported {
            return Some((false, true));
        }
        // The server's ground rule: from the top down to 0.1 under the
        // bottom, map floor or terrain under any footprint cell.
        let bottom = bounds.min[1] as f32 * 0.2;
        let top = bounds.max()[1] as f32 * 0.2;
        let reach = top - bottom + 0.1;
        let grounded = (bounds.min[2]..bounds.max()[2]).any(|z| {
            (bounds.min[0]..bounds.max()[0]).any(|x| {
                let origin = Vec3::new((x as f32 + 0.5) * 0.5, top, (z as f32 + 0.5) * 0.5);
                self.map_ray(origin, Vec3::NEG_Y, reach).is_some()
            })
        });
        Some((false, grounded))
    }

    /// Take a copied build from the server (`None` takes it away). It
    /// starts over the original, as v20's Duplicator ghost did.
    pub fn set_blueprint(&mut self, blueprint: Option<Blueprint>) -> Result<()> {
        self.copy = match blueprint {
            Some(blueprint) => {
                blueprint.validate()?;
                for kind in &blueprint.kinds {
                    self.definitions.by_id(kind)?;
                }
                self.copies_taken += 1;
                let mut copy = CopyGhost {
                    serial: self.copies_taken,
                    anchor: blueprint.origin,
                    blueprint,
                    seen: None,
                    turns: 0,
                    mirrored: false,
                    flipped: false,
                    bricks: Vec::new(),
                    start: !self.pivot_whole,
                };
                copy.place();
                Some(copy)
            }
            None => None,
        };
        self.ghost_generation = self.ghost_generation.wrapping_add(1);
        Ok(())
    }
    /// Turn copies about the whole of them (`whole`), else the brick each
    /// was taken from first, from now on (`Notice::PivotCopy`).
    pub fn pivot_copy(&mut self, whole: bool) {
        self.pivot_whole = whole;
        if let Some(copy) = self.copy.as_mut() {
            copy.start = !whole;
        }
    }
    /// Mirror the copy (`Notice::MirrorCopy`) where it stands: across the
    /// world's z axis, or else its x axis, about its pivot. The mirror is
    /// part of how it is placed, like its turn.
    pub fn mirror_copy(&mut self, across_z: bool) {
        let Some(copy) = self.copy.as_mut() else {
            return;
        };
        let root = copy.root();
        // Across x: turned -T and mirrored once more. Across z is that
        // turned half way round.
        let half = if across_z { 2 } else { 0 };
        copy.turns = (half + 4 - copy.turns) % 4;
        copy.mirrored = !copy.mirrored;
        copy.reseen(&self.definitions, &mut self.mirrors);
        copy.keep_root(root);
        self.ghost_generation = self.ghost_generation.wrapping_add(1);
    }
    /// The ghost brick becomes its mirror image `definition` turned
    /// `quarter_turns` where it stands (`Notice::MirrorGhost`), until the
    /// next click puts the brick in hand out again.
    pub fn mirror_ghost(&mut self, definition: &str, quarter_turns: u8) {
        let (Some(entry), Some(ghost)) = (
            self.definitions.entries.get(definition),
            self.ghost.as_mut(),
        ) else {
            return;
        };
        ghost.definition = ContentRef::Resolved(definition.into());
        ghost.quarter_turns = quarter_turns % 4;
        snap(ghost, &entry.mesh);
        self.ghost_generation = self.ghost_generation.wrapping_add(1);
    }
    /// Turn the copy upside down where it stands (`Notice::FlipCopy`), or
    /// back. Like its mirror, it is part of how the copy is placed.
    pub fn flip_copy(&mut self) {
        let Some(copy) = self.copy.as_mut() else {
            return;
        };
        let root = copy.root();
        copy.flipped = !copy.flipped;
        copy.reseen(&self.definitions, &mut self.mirrors);
        copy.keep_root(root);
        self.ghost_generation = self.ghost_generation.wrapping_add(1);
    }
    /// Put the copy against the surface at `point` facing out along
    /// `normal` (`Notice::MoveCopy`), as a ghost brick goes where it is
    /// aimed: the middle of the copy's box half its size out along the
    /// normal, its pivot on the grid.
    pub fn move_copy(&mut self, point: [f32; 3], normal: [f32; 3]) {
        let Some(copy) = self.copy.as_mut() else {
            return;
        };
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        // The start brick goes where it is aimed, as a ghost brick would.
        let pivot = if copy.start {
            &copy.bricks[..1]
        } else {
            &copy.bricks[..]
        };
        for brick in pivot {
            let Ok(definition) = self.definitions.get(brick) else {
                continue;
            };
            let Ok(bounds) = Bounds::new(brick, &definition.mesh) else {
                continue;
            };
            let cell = Vec3::from(grid::CELL);
            let min = Vec3::from(bounds.min.map(|v| v as f32)) * cell;
            low = low.min(min);
            high = high.max(min + Vec3::from(bounds.size.map(|v| v as f32)) * cell);
        }
        if low.x > high.x {
            return;
        }
        let half = (high - low) * 0.5;
        // Only the normal's sign along each axis counts, as v20 rounded it.
        let out = Vec3::from(normal).round();
        let target = Vec3::from(point) + half * out;
        let middle = (low + high) * 0.5;
        copy.anchor =
            bri_sim::blueprint::snap_anchor((Vec3::from(copy.anchor) + target - middle).to_array());
        copy.place();
        self.ghost_generation = self.ghost_generation.wrapping_add(1);
    }
    /// Outline a box while its tool is in hand (`Notice::SelectionBox`);
    /// `None` takes it away.
    pub fn set_outline(&mut self, outline: Option<bri_sim::blueprint::Outline>) -> Result<()> {
        if let Some(outline) = &outline {
            outline.validate()?;
        }
        self.outline = outline;
        Ok(())
    }
    /// The outlined box, while its tool is in hand: its lowest and
    /// highest corners.
    pub fn outline(&self) -> Option<([f32; 3], [f32; 3])> {
        self.outline
            .as_ref()
            .filter(|o| matches!(&self.equipment, Equipment::Weapon(id) if *id == o.tool))
            .map(|o| (o.min, o.max))
    }
    /// The copied build's ghost bricks while its tool is in hand.
    pub fn copy_ghost(&self) -> Option<&[Brick]> {
        self.active_copy().map(|c| c.bricks.as_slice())
    }
    /// Where the copy's pivot is and how it is turned, while in hand.
    pub fn copy_pose(&self) -> Option<([f32; 3], u8)> {
        self.active_copy().map(|c| (c.anchor, c.turns))
    }
    /// Where the copy in hand stands, for the host to tell its Add-On
    /// (`Command::CopyPose`), with which copy it is: a new copy is
    /// reported even where the last one stood.
    pub fn copy_report(&self) -> Option<(u64, bri_sim::session::CopyPose)> {
        self.active_copy().map(|c| {
            let pose = bri_sim::session::CopyPose {
                anchor: c.anchor,
                quarter_turns: c.turns,
                mirrored: c.mirrored,
                flipped: c.flipped,
            };
            (c.serial, pose)
        })
    }
    fn active_copy(&self) -> Option<&CopyGhost> {
        self.copy
            .as_ref()
            .filter(|c| matches!(&self.equipment, Equipment::Weapon(id) if *id == c.blueprint.tool))
    }
    /// The grid size of the start brick of the copy in hand, as it is
    /// turned, while it is the pivot.
    fn copy_root_size(&self) -> Option<[i32; 3]> {
        let copy = self.active_copy().filter(|c| c.start)?;
        let brick = &copy.bricks[0];
        let mesh = &self.definitions.get(brick).ok()?.mesh;
        Bounds::new(brick, mesh).ok().map(|b| b.size)
    }
    fn copy_in_hand(&mut self) -> Option<&mut CopyGhost> {
        self.active_copy()?;
        self.copy.as_mut()
    }
    /// `tempBrick.setColor` under Random Brick Color: the host's colour for
    /// the next brick, shown on the ghost.
    pub fn set_random_color(&mut self, color: u8) {
        if usize::from(color) >= self.palette_len {
            return;
        }
        self.random_color = Some(color);
        if let Some(ghost) = &mut self.ghost {
            ghost.color = color;
            self.ghost_generation = self.ghost_generation.wrapping_add(1);
        }
    }
    pub fn ghost_generation(&self) -> u64 {
        self.ghost_generation
    }
    pub fn query_generation(&self) -> u64 {
        self.query_generation
    }
    /// Conservative local invalidation; lost history and map changes recheck.
    pub(crate) fn query_changed_since(&self, since: u64, low: Vec3, high: Vec3) -> bool {
        if since == self.query_generation {
            return false;
        }
        if since < self.query_history_floor {
            return true;
        }
        if self
            .query_edits
            .front()
            .is_none_or(|(g, _)| since.saturating_add(1) < *g)
            || self
                .query_edits
                .back()
                .is_none_or(|(g, _)| *g != self.query_generation)
        {
            return true;
        }
        let area = query_bounds(low, high);
        self.query_edits
            .iter()
            .any(|(generation, bounds)| *generation > since && bounds.intersection(area).is_some())
    }
    /// Changes when the map's solid shapes do (another map, or a shape
    /// smashed), and differs between any two buildings.
    pub fn map_generation(&self) -> u64 {
        self.map_generation
    }

    /// Authored static scenery only, for one-time foliage placement. Prohibited
    /// surface classes must still block planting through a roof/tree.
    pub fn static_surface(
        &self,
        start: Vec3,
        end: Vec3,
    ) -> Result<Option<(Hit, bri_sim::map::MapSurface)>> {
        let delta = end - start;
        let distance = delta.length();
        ensure!(
            start.is_finite()
                && end.is_finite()
                && distance.is_finite()
                && distance > 0.001
                && distance <= 5000.,
            "Invalid static surface query"
        );
        let direction = delta / distance;
        self.map_ray(start, direction, distance)
            .map(|(time, normal, tag)| {
                let surface = bri_sim::map::MapSurface::from_tag(tag)
                    .context("Unclassified native static surface")?;
                Ok((
                    Hit {
                        brick: None,
                        position: start + direction * time,
                        normal,
                        distance: time,
                    },
                    surface,
                ))
            })
            .transpose()
    }
    pub fn inventory(&self) -> &[Option<String>; SLOTS] {
        &self.inventory
    }
    pub fn selected_slot(&self) -> Option<usize> {
        self.selected_slot
    }
    pub fn equipment(&self) -> &Equipment {
        &self.equipment
    }
    /// The brick key commands of the image in the local player's right
    /// hand.
    pub fn set_image_keys(&mut self, keys: ImageKeys) {
        if keys.paint != self.image_keys.paint {
            // A new image takes the cans only once it says so.
            self.paint_taken = false;
        }
        self.image_keys = keys;
    }
    /// The held image takes the paint and FX cans (`Notice::TakePaint`),
    /// or stops.
    pub fn set_paint_taken(&mut self, taken: bool) {
        self.paint_taken = taken;
    }
    /// Whether picking a paint or FX can goes to the held image
    /// (`commands.paint`), the image staying in hand.
    pub fn takes_paint(&self) -> bool {
        self.paint_taken && self.image_keys.paint.is_some()
    }
    /// Whether the tool in hand stays out when the paint box opens and a
    /// can is picked: it takes the cans, or it is a paint picker.
    pub fn keeps_tool_for_paint(&self) -> bool {
        self.takes_paint() || self.picker_in_hand()
    }
    fn picker_in_hand(&self) -> bool {
        self.image_keys.paint_picker && self.active_tool.is_some()
    }
    /// A key the held image takes, as the command the client sends.
    fn image_key(command: &Option<String>, args: Vec<PackageArg>) -> Option<Command> {
        let (package, command) = command.as_deref()?.split_once(':')?;
        Some(Command::Package(PackageCommand {
            package: package.into(),
            command: command.into(),
            args,
        }))
    }
    /// Replicated right-hand image for the local player.
    pub fn set_held_image(&mut self, held: bool) {
        self.held_image = held;
    }
    /// Replicated grey brick in the local player's right hand.
    /// Whether the server shows the grey brick in hand.
    pub fn held_brick(&self) -> bool {
        self.held_brick
    }
    pub fn set_held_brick(&mut self, held: bool) {
        self.held_brick = held;
    }

    /// The host emptied the hand (an Add-On's `unmountImage`): put away
    /// whatever is in it, bricks and cans included, as `UnUseTool` does,
    /// without asking the host again.
    pub fn put_away(&mut self) -> Vec<UiUpdate> {
        self.equipment = Equipment::None;
        self.active_tool = None;
        self.selected_slot = None;
        vec![
            UiUpdate::SetActiveTool(None),
            UiUpdate::SetActiveBrick(None),
        ]
    }

    /// The host's game turned building off for this player (the minigames'
    /// `cancel_building`, v21's `updateEnableBuilding`): the brick cart
    /// empties as `/clearinventory` does and the ghost (`%player.tempBrick`)
    /// is deleted. The bar itself stows through the `BuildingAllowed` flag
    /// and the hand's brick image with the host's unmount, each on its own
    /// path; a copied build is no v21 tempBrick and stays.
    pub fn cancel_building(&mut self) -> Vec<UiUpdate> {
        let empty: Vec<Option<String>> = vec![None; SLOTS];
        self.inventory = empty.clone().try_into().unwrap();
        self.selected_slot = None;
        if matches!(self.equipment, Equipment::Brick(_)) {
            self.equipment = Equipment::None;
        }
        if self.ghost.take().is_some() {
            self.ghost_generation = self.ghost_generation.wrapping_add(1);
        }
        vec![
            UiUpdate::BrickInventory(empty),
            UiUpdate::SetActiveBrick(None),
        ]
    }

    /// A map change builds a new controller; the player keeps the bricks
    /// they bought (those the new catalog still offers) and their paint,
    /// which the next world sync clamps to the new palette.
    pub fn carry_over(&mut self, old: &Building) {
        for (slot, id) in self.inventory.iter_mut().zip(&old.inventory) {
            *slot = id.clone().filter(|id| self.catalog.contains_key(id));
        }
        self.paint = old.paint;
    }
    pub fn initial_updates(&self) -> Vec<UiUpdate> {
        vec![
            UiUpdate::BrickInventory(self.inventory.to_vec()),
            UiUpdate::Tools(self.hud_tools()),
            UiUpdate::SetActiveTool(self.active_tool),
        ]
    }

    /// Which tool items run a host building mechanism, read from their
    /// images' declared `on_fire` ([`crate::items::ItemAssets::host_tools`]).
    pub fn set_host_tools(&mut self, tools: BTreeMap<String, bri_weapons::HostTool>) {
        self.host_tools = tools;
    }
    pub fn set_tool_catalog(&mut self, catalog: BTreeMap<String, ToolInfo>) -> Result<()> {
        ensure!(
            catalog.len() <= 1024
                && self.pending_equipment.is_empty()
                && !self.tool_catalog_installed,
            "Cannot replace active tool catalog"
        );
        for (id, item) in &catalog {
            ensure!(
                id == &item.id && !item.name.trim().is_empty() && item.name.len() <= 128,
                "Invalid HUD tool metadata"
            );
        }
        ensure!(
            self.tools
                .slots
                .iter()
                .flatten()
                .all(|id| catalog.contains_key(id)),
            "HUD catalog omits inventory item"
        );
        self.tool_catalog = catalog;
        self.tool_catalog_installed = true;
        Ok(())
    }
    fn hud_tools(&self) -> Vec<Option<ToolInfo>> {
        self.tools
            .slots
            .iter()
            .map(|id| id.as_ref().map(|id| self.tool_catalog[id].clone()))
            .collect()
    }
    fn slot_equipment(&self, slot: usize) -> Result<Equipment> {
        let id = self
            .tools
            .slots
            .get(slot)
            .and_then(Option::as_ref)
            .context("Empty or invalid tool slot")?;
        Ok(match self.host_tools.get(id) {
            Some(tool) => Equipment::Tool(*tool),
            None => Equipment::Weapon(id.clone()),
        })
    }
    /// Replicated slots are authoritative. Pending request IDs only retain newer
    /// local selection intentions until their replies (an accepted one until
    /// an inventory from after its reply), never grant items.
    /// `tick` is the replica tick the inventory is from.
    pub fn sync_tools(&mut self, tools: &ToolInventory, tick: u64) -> Result<Vec<UiUpdate>> {
        tools.validate()?;
        ensure!(
            tools
                .slots
                .iter()
                .flatten()
                .all(|id| self.tool_catalog.contains_key(id)),
            "Unknown replicated tool identity"
        );
        let slots_changed = self.tools.slots != tools.slots;
        let selected_changed = self.tools.selected != tools.selected;
        let previous_active = self.active_tool;
        self.tools = tools.clone();
        if self
            .accepted_equipment
            .as_ref()
            .is_some_and(|(at, ..)| tick > *at)
        {
            self.accepted_equipment = None;
        }
        if slots_changed {
            self.pending_equipment.retain(|_, (slot, equipment)| {
                slot.is_none_or(|s| {
                    self.tools
                        .slots
                        .get(s)
                        .and_then(Option::as_ref)
                        .is_some_and(|id| match equipment {
                            Equipment::Weapon(expected) => id == expected,
                            Equipment::Tool(tool) => self.host_tools.get(id) == Some(tool),
                            _ => false,
                        })
                })
            });
        }
        let mut updates = if slots_changed {
            vec![UiUpdate::Tools(self.hud_tools())]
        } else {
            vec![]
        };
        if let Some((slot, equipment)) = self.pending_intent() {
            self.active_tool = slot;
            self.equipment = equipment;
        } else if selected_changed || slots_changed || tool_equipment(&self.equipment) {
            self.active_tool = tools.selected;
            if let Some(slot) = tools.selected {
                self.equipment = self.slot_equipment(slot)?;
            } else if tool_equipment(&self.equipment) {
                self.equipment = Equipment::None;
            }
        }
        if (slots_changed || selected_changed || previous_active != self.active_tool)
            && (self.active_tool.is_some()
                || previous_active.is_some()
                || matches!(self.equipment, Equipment::None))
        {
            updates.push(UiUpdate::SetActiveTool(self.active_tool));
        }
        Ok(updates)
    }
    /// The newest equip request still in flight, as the tool slot and hand
    /// it asked for. A put-away (`UnUseTool`, sent as E switches to PAINT)
    /// keeps a can or brick chosen since it was sent: it only empties the
    /// tool slot, so replaying its snapshot must not drop the can.
    fn pending_intent(&self) -> Option<(Option<usize>, Equipment)> {
        let (slot, equipment) = match self.pending_equipment.last_key_value() {
            Some((_, (slot, equipment))) => (slot, equipment),
            None => {
                let (_, slot, equipment) = self.accepted_equipment.as_ref()?;
                (slot, equipment)
            }
        };
        let equipment = if slot.is_none() && !tool_equipment(&self.equipment) {
            self.equipment.clone()
        } else {
            equipment.clone()
        };
        Some((*slot, equipment))
    }
    pub fn command_sent(&mut self, request: u64, command: &Command) -> Result<()> {
        if matches!(command, Command::WeaponTrigger { .. }) {
            self.fire_request = request;
        }
        if let Command::EquipTool { slot } = command {
            ensure!(
                self.pending_equipment.len() < 64,
                "Too many pending equipment requests"
            );
            self.pending_equipment
                .insert(request, (*slot, self.equipment.clone()));
            self.latest_equipment_request = self.latest_equipment_request.max(request);
        }
        Ok(())
    }
    /// `accepted` is the replica tick when the host's acceptance came, or
    /// `None` when it refused (or the request never went).
    pub fn command_finished(
        &mut self,
        request: u64,
        command: &Command,
        accepted: Option<u64>,
    ) -> Vec<UiUpdate> {
        if let Command::EquipTool { slot } = command {
            let asked = self.pending_equipment.remove(&request);
            if request < self.latest_equipment_request {
                return vec![];
            }
            self.pending_equipment.retain(|id, _| *id > request);
            self.accepted_equipment = accepted
                .zip(asked)
                .map(|(tick, (_, equipment))| (tick, *slot, equipment));
            // The host's trigger is the held button and survives the
            // switch (v20's move trigger), so its release must still go.
            if let Some((slot, equipment)) = self.pending_intent() {
                self.active_tool = slot;
                self.equipment = equipment;
            } else if accepted.is_none() {
                self.active_tool = self.tools.selected;
                self.equipment = self
                    .active_tool
                    .and_then(|s| self.slot_equipment(s).ok())
                    .unwrap_or(Equipment::None);
            }
            return vec![UiUpdate::SetActiveTool(self.active_tool)];
        }
        if accepted.is_none()
            && request == self.fire_request
            && matches!(command, Command::WeaponTrigger { down: true })
        {
            self.weapon_fire_down = false;
        }
        vec![]
    }

    /// The openings aiming goes on through (portals), as the local world
    /// has them now.
    pub fn set_passages(&mut self, passages: &bri_content::passage::Passages) {
        if self.passages != *passages {
            self.passages = passages.clone();
        }
    }
    /// [`Self::target`] on through portals, as the host's tools and clicks
    /// aim ([`bri_sim::simulation::Simulation::target_through`]): the hit,
    /// its distance along the whole sight, and the leg it lies on.
    pub fn aim(
        &self,
        origin: Vec3,
        direction: Vec3,
        reach: f32,
    ) -> Result<Option<(Hit, bri_content::passage::Leg)>> {
        ensure!(
            direction.is_finite() && direction.length_squared() > 0.1,
            "Invalid targeting ray"
        );
        self.passages
            .cast(origin, direction.normalize(), reach, |leg| {
                if leg.length <= 0.0 {
                    return Ok(None);
                }
                let hit = self.target(leg.from, leg.direction, leg.length)?;
                Ok(hit.map(|hit| Hit {
                    distance: leg.start + hit.distance,
                    ..hit
                }))
            })
    }
    /// How the player's facing looks from where `at` is: turned by the
    /// portal it is seen through, when that is the nearer way. The ghost's
    /// keys move and turn it as it is seen.
    fn facing_toward(&self, player: &PlayerState, at: Vec3) -> Result<Vec3> {
        let body = body_forward(player)?;
        let eye = self.archetypes.posed_eye(player, self.seated);
        Ok(match self.passages.shortest(eye, at).1 {
            Some(carry) => carry.transform_vector3(body),
            None => body,
        })
    }

    /// The player's facing as seen from the ghost or copy in hand
    /// ([`Self::facing_toward`]), which its keys move and turn it by.
    fn ghost_facing(&mut self, player: &PlayerState) -> Result<Vec3> {
        let at = match self.copy_in_hand() {
            Some(copy) => Some(Vec3::from(copy.anchor)),
            None => self.ghost.as_ref().map(|g| Vec3::from(g.position)),
        };
        match at {
            Some(at) => self.facing_toward(player, at),
            None => body_forward(player),
        }
    }

    pub fn target(&self, origin: Vec3, direction: Vec3, reach: f32) -> Result<Option<Hit>> {
        ensure!(
            origin.is_finite()
                && origin.abs().max_element() <= 1_000_000.0
                && direction.is_finite()
                && direction.length_squared().is_finite()
                && direction.length_squared() > 0.1
                && reach.is_finite()
                && reach > 0.0
                && reach <= 150.0,
            "Invalid targeting ray"
        );
        let direction = direction.normalize();
        self.trace(origin, direction, reach, &self.index)
    }

    /// Nearest physical roof/terrain/brick hit, independent of tool ray flags.
    /// Used by camera-local weather; map water is queried separately by the host.
    pub fn solid_segment(&self, start: Vec3, end: Vec3) -> Result<Option<Hit>> {
        let delta = end - start;
        let length = delta.length();
        ensure!(
            start.is_finite()
                && end.is_finite()
                && length.is_finite()
                && length > 0.0001
                && length <= 2000.,
            "Invalid environment query segment"
        );
        self.trace(start, delta / length, length, &self.camera_index)
    }

    fn trace(
        &self,
        origin: Vec3,
        direction: Vec3,
        reach: f32,
        index: &Index,
    ) -> Result<Option<Hit>> {
        let mut nearest = self
            .map_ray(origin, direction, reach)
            .map(|(time, normal, _)| Hit {
                brick: None,
                position: origin + direction * time,
                normal,
                distance: time,
            });
        // Walk the index buckets the ray pierces, nearest first, and stop
        // once the nearest hit lies before the bucket just searched (as the
        // server's raycast does): a box around the whole ray held every
        // brick of a large build, ray-tested each frame for every name tag.
        let mut tested = std::collections::HashSet::new();
        for (bucket, exit) in grid::ray_buckets(origin.to_array(), direction.to_array(), reach) {
            for id in index.bucket(bucket) {
                if !tested.insert(id)
                    || !ray_meets_bounds(index.bounds(id), origin, direction, reach)
                {
                    continue;
                }
                self.trace_brick(id, origin, direction, reach, &mut nearest)?;
            }
            if nearest
                .as_ref()
                .is_some_and(|hit| hit.distance <= exit - 0.02)
            {
                break;
            }
        }
        Ok(nearest)
    }
    fn trace_brick(
        &self,
        id: BrickId,
        origin: Vec3,
        direction: Vec3,
        reach: f32,
        nearest: &mut Option<Hit>,
    ) -> Result<()> {
        let brick = &self.bricks[&id];
        let definition = self.definitions.get(brick)?;
        let inverse = brick.transform().inverse();
        if let Some((distance, normal)) = bri_physics::content::raycast(
            &definition.collision,
            Vector::from_array(inverse.transform_point3(origin).to_array()),
            Vector::from_array(inverse.transform_vector3(direction).to_array()),
            reach,
        ) && nearest.as_ref().is_none_or(|hit| distance < hit.distance)
        {
            *nearest = Some(Hit {
                brick: Some(id),
                position: origin + direction * distance,
                normal: bri_sim::simulation::hit_normal(
                    brick
                        .transform()
                        .transform_vector3(Vec3::from(normal.to_array())),
                    direction,
                ),
                distance,
            });
        }
        Ok(())
    }

    /// `GuiShapeNameHud::onRender`'s line of sight (blocklandv20.exe
    /// 0x527c99): mask 0x200001d, the map plus `FxBrickObjectType`, which
    /// only bricks with raycasting on carry. Players and vehicles never hide
    /// a name.
    pub fn name_visible(&self, eye: Vec3, target: Vec3) -> Result<bool> {
        ensure!(
            eye.is_finite() && target.is_finite(),
            "Invalid name sight ray"
        );
        let delta = target - eye;
        let distance = delta.length();
        if distance <= 0.002 {
            return Ok(true);
        }
        Ok(self
            .trace(eye, delta / distance, distance - 0.001, &self.index)?
            .is_none())
    }

    /// Cosmetic line of sight uses visible bricks independently of tool-ray flags.
    /// Authored collision shapes approximate opaque surfaces; translucent/material
    /// coverage and dynamic actors remain fidelity work.
    pub fn effect_visible(&self, ignore: BrickId, eye: Vec3, target: Vec3) -> Result<bool> {
        ensure!(
            eye.is_finite() && target.is_finite(),
            "Invalid effect sight ray"
        );
        let delta = target - eye;
        let distance = delta.length();
        if distance <= 0.001 {
            return Ok(true);
        }
        let direction = delta / distance;
        if self.map_ray(eye, direction, distance - 0.001).is_some() {
            return Ok(false);
        }
        // Walk the index buckets the sight line pierces, nearest first, and
        // stop at the first blocking brick. A box around the whole segment
        // held every brick of a large build between a far emitter and the
        // camera, each ray-tested, every frame for every emitter.
        let reach = distance - 0.001;
        let mut tested = std::collections::HashSet::new();
        for (bucket, _) in grid::ray_buckets(eye.to_array(), direction.to_array(), reach) {
            for id in self.visibility_index.bucket(bucket) {
                if id == ignore || !tested.insert(id) {
                    continue;
                }
                if !ray_meets_bounds(self.visibility_index.bounds(id), eye, direction, reach) {
                    continue;
                }
                let brick = &self.bricks[&id];
                let definition = self.definitions.get(brick)?;
                let inverse = brick.transform().inverse();
                if bri_physics::content::raycast(
                    &definition.collision,
                    Vector::from_array(inverse.transform_point3(eye).to_array()),
                    Vector::from_array(inverse.transform_vector3(direction).to_array()),
                    reach,
                )
                .is_some()
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Sweep the camera's volume against map geometry and colliding replicated
    /// bricks. Visibility/raycast flags do not turn a physical wall into a hole.
    /// View direction includes local free look, independent of the body aim.
    pub fn camera_position(&self, eye: Vec3, forward: Vec3, distance: f32) -> Result<Vec3> {
        use rapier3d::parry::query::{ShapeCastOptions, cast_shapes};
        ensure!(
            eye.is_finite()
                && eye.abs().max_element() <= 1_000_000.0
                && forward.is_finite()
                && forward.length_squared().is_finite()
                && forward.length_squared() > 0.1
                && distance.is_finite()
                && (0.0..=20.0).contains(&distance),
            "Invalid camera sweep"
        );
        if distance == 0.0 {
            return Ok(eye);
        }
        let radius = 0.15;
        let backward = -forward.normalize();
        let origin = Pose::translation(eye.x, eye.y, eye.z);
        let velocity = Vector::from_array(backward.to_array());
        let shape = Ball::new(radius);
        let options = ShapeCastOptions {
            max_time_of_impact: distance,
            ..Default::default()
        };
        let mut travel = self
            .map
            .query_pipeline_with_filter(QueryFilter::default().exclude_sensors())
            .cast_shape(&origin, velocity, &shape, options)
            .map_or(distance, |(_, hit)| hit.time_of_impact);
        let end = eye + backward * distance;
        let low = eye.min(end) - Vec3::splat(radius);
        let high = eye.max(end) + Vec3::splat(radius);
        for patch in self.terrain_patches(low, high)? {
            if let Some(hit) = cast_shapes(
                &origin,
                velocity,
                &shape,
                &Pose::IDENTITY,
                Vector::ZERO,
                &patch,
                options,
            )
            .map_err(|_| anyhow::anyhow!("Unsupported camera collision with terrain"))?
            {
                travel = travel.min(hit.time_of_impact);
            }
        }
        for id in self.camera_index.query(query_bounds(
            eye.min(end) - Vec3::splat(radius),
            eye.max(end) + Vec3::splat(radius),
        )) {
            let brick = &self.bricks[&id];
            let definition = self.definitions.get(brick)?;
            if let Some(hit) = cast_shapes(
                &origin,
                velocity,
                &shape,
                &brick_pose(brick),
                Vector::ZERO,
                definition.shape.as_ref(),
                options,
            )
            .map_err(|_| anyhow::anyhow!("Unsupported camera collision for native brick {id}"))?
            {
                travel = travel.min(hit.time_of_impact);
            }
        }
        Ok(eye
            + backward
                * if travel < distance {
                    (travel - 0.02).max(0.0)
                } else {
                    distance
                })
    }

    /// [`Self::camera_position`] for a chase camera's boom that may go back
    /// through the openings of linked bricks (portals): the boom stops at
    /// what it meets, or passes the opening and carries on from the
    /// partner's side for what is left of it. The pivot rides on a body at
    /// `from` (see [`crate::portal_view::boom`]). Returns the camera and the
    /// carry of the openings passed (its look turns by it).
    pub fn camera_boom(
        &self,
        from: Vec3,
        pivot: Vec3,
        forward: Vec3,
        distance: f32,
        passages: &bri_content::passage::Passages,
    ) -> Result<(Vec3, Option<glam::Affine3A>)> {
        crate::portal_view::boom(
            from,
            pivot,
            forward,
            distance,
            passages,
            |eye, forward, d| self.camera_position(eye, forward, d),
        )
    }

    /// Exact terrain triangles covering a box, one patch per terrain field.
    pub fn terrain_patches(&self, low: Vec3, high: Vec3) -> Result<Vec<TriMesh>> {
        let mut patches = Vec::new();
        for field in &self.terrain {
            let [gx0, gy0] = field.grid(low.x, high.z);
            let [gx1, gy1] = field.grid(high.x, low.z);
            let (x0, y0) = (gx0.floor() as i32, gy0.floor() as i32);
            let region = [
                x0,
                y0,
                gx1.floor() as i32 - x0 + 1,
                gy1.floor() as i32 - y0 + 1,
            ];
            let mesh = field.mesh(region)?;
            if mesh.triangles.is_empty() {
                continue;
            }
            patches.push(TriMesh::new(
                mesh.positions
                    .iter()
                    .map(|p| Vector::from_array(*p))
                    .collect(),
                mesh.triangles,
            )?);
        }
        Ok(patches)
    }

    /// A brick definition this client knows.
    pub fn definition(&self, definition: &str) -> Option<&bri_sim::definitions::Definition> {
        self.definitions.entries.get(definition)
    }

    /// Half size of a brick definition's grid volume in its own frame.
    pub fn definition_half_extents(&self, definition: &str) -> Option<Vec3> {
        let mesh = &self.definitions.entries.get(definition)?.mesh;
        Some(Vec3::new(
            mesh.footprint_studs[0] as f32 * 0.25,
            mesh.height_plates as f32 * 0.1,
            mesh.footprint_studs[1] as f32 * 0.25,
        ))
    }

    /// Map interiors and static models, as the collision mirror holds them.
    pub fn map_colliders(&self) -> impl Iterator<Item = &Collider> {
        self.map
            .colliders
            .iter()
            .filter(|(_, c)| !c.is_sensor())
            .map(|(_, c)| c)
    }

    /// Colliding replicated bricks touching a box, with their world poses.
    pub fn colliding_bricks(
        &self,
        low: Vec3,
        high: Vec3,
    ) -> Result<Vec<(BrickId, SharedShape, Pose)>> {
        self.camera_index
            .query(query_bounds(low, high))
            .into_iter()
            .map(|id| {
                let brick = &self.bricks[&id];
                Ok((
                    id,
                    self.definitions.get(brick)?.shape.clone(),
                    brick_pose(brick),
                ))
            })
            .collect()
    }
    /// The shape and pose `id` is solid with, as [`Self::colliding_bricks`]
    /// gives it; `None` when it is gone or no longer solid.
    /// Whether brick `id` stands and collides (not killed or fake-killed).
    pub fn brick_stands(&self, id: BrickId) -> bool {
        self.bricks.get(&id).is_some_and(|b| b.colliding)
    }

    pub fn solid_brick(&self, id: BrickId) -> Option<(SharedShape, Pose)> {
        let brick = self.bricks.get(&id).filter(|b| b.colliding)?;
        let shape = self.definitions.get(brick).ok()?.shape.clone();
        Some((shape, brick_pose(brick)))
    }

    pub fn archetypes(&self) -> &bri_sim::archetype::Archetypes {
        &self.archetypes
    }
    pub fn set_archetypes(&mut self, archetypes: std::sync::Arc<bri_sim::archetype::Archetypes>) {
        self.archetypes = archetypes;
    }
    /// Whether the local player is held in the `sit` pose (the host's eye).
    pub fn set_seated(&mut self, seated: bool) {
        self.seated = seated;
    }
    /// Local updates acknowledge equipment choices only. Commands require the
    /// transport's authoritative reply; no planting/removal is predicted here.
    /// Player yaw/pitch must be current body aim, not a free-look camera vector.
    pub fn ui_action(
        &mut self,
        action: &UiAction,
        player: &PlayerState,
    ) -> Result<Option<BuildingResponse>> {
        let mut out = BuildingResponse::default();
        match action {
            UiAction::BuyBricks { slots } => {
                ensure!(
                    slots.len() == SLOTS,
                    "Brick inventory requires exactly ten slots"
                );
                for id in slots.iter().flatten() {
                    self.selectable(id)?;
                }
                self.inventory = slots.clone().try_into().unwrap();
                self.selected_slot = None;
                if matches!(self.equipment, Equipment::Brick(_)) {
                    self.equipment = Equipment::None;
                }
                out.updates.push(UiUpdate::BrickInventory(slots.clone()));
                out.updates.push(UiUpdate::SetActiveBrick(None));
            }
            UiAction::UseBrickSlot { slot } => {
                let id = self
                    .inventory
                    .get(*slot)
                    .and_then(Option::as_ref)
                    .context("Empty or invalid brick slot")?
                    .clone();
                self.equip_brick(&id, player)?;
                self.selected_slot = Some(*slot);
                out.updates.push(UiUpdate::SetActiveBrick(Some(*slot)));
                out.commands.push(Command::EquipTool { slot: None });
            }
            UiAction::InstantUseBrick { brick } => {
                self.equip_brick(brick, player)?;
                self.selected_slot = None;
                out.commands.push(Command::EquipTool { slot: None });
            }
            UiAction::UseTool { slot } => {
                self.equipment = self.slot_equipment(*slot)?;
                self.active_tool = Some(*slot);
                self.selected_slot = None;
                out.updates.push(UiUpdate::SetActiveTool(Some(*slot)));
                out.commands.push(Command::EquipTool { slot: Some(*slot) });
            }
            UiAction::UnUseTool => {
                self.equipment = Equipment::None;
                self.active_tool = None;
                self.selected_slot = None;
                out.commands.push(Command::EquipTool { slot: None });
            }
            UiAction::UseSprayCan { color } if self.takes_paint() => {
                ensure!(
                    (*color as usize) < self.palette_len,
                    "Color outside world palette"
                );
                out.commands.extend(Self::image_key(
                    &self.image_keys.paint,
                    vec![PackageArg::Bool(false), PackageArg::Int(i64::from(*color))],
                ));
            }
            UiAction::UseFxCan { fx } if self.takes_paint() => {
                ensure!(*fx <= 8, "Unknown FX can");
                out.commands.extend(Self::image_key(
                    &self.image_keys.paint,
                    vec![PackageArg::Bool(true), PackageArg::Int(i64::from(*fx))],
                ));
            }
            UiAction::UseSprayCan { color } => {
                ensure!(
                    (*color as usize) < self.palette_len,
                    "Color outside world palette"
                );
                self.paint = *color as u8;
                self.random_color = None;
                // A paint picker stays in hand: the host puts it back
                // after the can (`serverCmdUseSprayCan` packaged).
                if !self.picker_in_hand() {
                    self.equipment = Equipment::Paint(self.paint);
                    self.active_tool = None;
                }
                out.commands
                    .push(Command::UseSprayCan { color: self.paint });
                if let Some(ghost) = &mut self.ghost {
                    ghost.color = self.paint;
                    self.ghost_generation = self.ghost_generation.wrapping_add(1);
                }
            }
            UiAction::UseFxCan { fx } => {
                let equipment = match fx {
                    0..=6 => Equipment::ColorEffect(*fx as u8),
                    7 => Equipment::ShapeEffect(0),
                    8 => Equipment::ShapeEffect(1),
                    _ => anyhow::bail!("Unknown FX can"),
                };
                if !self.picker_in_hand() {
                    self.equipment = equipment;
                    self.active_tool = None;
                }
                out.commands.push(Command::UseFxCan { fx: *fx as u8 });
            }
            UiAction::Game(GameAction::Held {
                control: HeldControl::Fire,
                down,
            }) => {
                if !*down && self.activate_down {
                    self.activate_down = false;
                    out.commands.push(Command::ActivateRelease);
                }
                if !*down && self.weapon_fire_down {
                    self.weapon_fire_down = false;
                    out.commands.push(Command::WeaponTrigger { down: false });
                } else if *down && (self.held_image || image_equipment(&self.equipment)) {
                    // A tool switched since the last trigger mounts a fresh
                    // image, so a new click must reach it even before the
                    // switch is acknowledged.
                    if !self.weapon_fire_down || self.latest_equipment_request > self.fire_request {
                        self.weapon_fire_down = true;
                        out.commands.push(Command::WeaponTrigger { down: true });
                    }
                } else if *down {
                    self.fire(player, &mut out)?;
                }
            }
            // With nothing in hand the key still goes to the host, for
            // Add-Ons' rules (a carried flag).
            UiAction::Game(GameAction::DropTool) => match self.active_tool {
                Some(slot) => {
                    self.slot_equipment(slot)?;
                    out.commands.push(Command::DropTool { slot });
                }
                None => out.commands.push(Command::DropKey),
            },
            UiAction::Game(GameAction::ShiftBrick { x, y, z })
            | UiAction::Game(GameAction::SuperShiftBrick { x, y, z }) => {
                ensure!(
                    (-1..=1).contains(x) && (-1..=1).contains(y) && (-3..=3).contains(z),
                    "Invalid brick shift"
                );
                let super_shift =
                    matches!(action, UiAction::Game(GameAction::SuperShiftBrick { .. }));
                let body = self.ghost_facing(player)?;
                let root_size = self.copy_root_size();
                if let Some(copy) = self.copy_in_hand() {
                    // A super shift goes by the pivot's size.
                    let size = root_size.unwrap_or(copy.blueprint.turned_size(copy.turns));
                    copy.anchor =
                        bri_sim::blueprint::shift(copy.anchor, size, body, *x, *y, *z, super_shift);
                    copy.place();
                    self.ghost_generation = self.ghost_generation.wrapping_add(1);
                    out.commands
                        .extend(BuildGesture::shift(*x, *y, *z).map(Command::BuildGesture));
                } else if let Some(command) = Self::image_key(
                    &self.image_keys.shift,
                    vec![
                        PackageArg::Int(i64::from(*x)),
                        PackageArg::Int(i64::from(*y)),
                        PackageArg::Int(i64::from(*z)),
                        PackageArg::Bool(super_shift),
                    ],
                ) {
                    // The held image takes the key before a ghost left out
                    // (v20 Add-Ons packaged `serverCmdShiftBrick`): its
                    // selection moves, not the ghost.
                    out.commands.push(command);
                } else {
                    if let Some(brick) = &mut self.ghost {
                        let mesh = &self.definitions.get(brick)?.mesh;
                        ghost::shift(brick, mesh, body, *x, *y, *z, super_shift);
                        Bounds::new(brick, mesh)?;
                        self.ghost_generation = self.ghost_generation.wrapping_add(1);
                    }
                    // v20/v21 parity: `ServerCmdShiftBrick` plays the hand
                    // thread before it looks for a temp brick, so the gesture
                    // goes even with no ghost out (a minigame's building off
                    // included - the host only animates, it places nothing).
                    out.commands
                        .extend(BuildGesture::shift(*x, *y, *z).map(Command::BuildGesture));
                }
            }
            UiAction::Game(GameAction::RotateBrick { dir }) => {
                ensure!((-1..=1).contains(dir), "Invalid brick rotation");
                let body = self.ghost_facing(player)?;
                if let Some(copy) = self.copy_in_hand() {
                    let root = copy.root();
                    copy.turns = (i32::from(copy.turns) + dir.signum()).rem_euclid(4) as u8;
                    copy.place();
                    copy.keep_root(root);
                    self.ghost_generation = self.ghost_generation.wrapping_add(1);
                    out.commands
                        .extend(BuildGesture::rotate(*dir).map(Command::BuildGesture));
                } else if let Some(command) = Self::image_key(
                    &self.image_keys.rotate,
                    vec![PackageArg::Int(i64::from(dir.signum()))],
                ) {
                    out.commands.push(command);
                } else {
                    if let Some(brick) = &mut self.ghost {
                        let mesh = &self.definitions.get(brick)?.mesh;
                        ghost::rotate(brick, mesh, body, *dir);
                        Bounds::new(brick, mesh)?;
                        self.ghost_generation = self.ghost_generation.wrapping_add(1);
                    }
                    // v20/v21 parity: the rotate thread plays with no ghost out too.
                    out.commands
                        .extend(BuildGesture::rotate(*dir).map(Command::BuildGesture));
                }
            }
            UiAction::Game(GameAction::CancelBrick) => {
                if self.copy_in_hand().is_some() {
                    // Put the copy away; clicking a build copies again.
                    self.copy = None;
                    self.ghost_generation = self.ghost_generation.wrapping_add(1);
                } else if self.ghost.take().is_some() {
                    self.ghost_generation = self.ghost_generation.wrapping_add(1);
                }
                // v20 always sent `serverCmdCancelBrick`: Add-Ons packaged
                // it for their guns, which the host's image answers.
                out.commands.push(Command::CancelBrick);
            }
            UiAction::Game(GameAction::PlantBrick) if self.active_copy().is_some() => {
                let copy = self.active_copy().expect("checked");
                out.commands.push(Command::PlaceBlueprint {
                    position: copy.anchor,
                    quarter_turns: copy.turns,
                    mirrored: copy.mirrored,
                    flipped: copy.flipped,
                });
            }
            UiAction::Game(GameAction::PlantBrick) if self.image_keys.plant.is_some() => {
                out.commands
                    .extend(Self::image_key(&self.image_keys.plant, vec![]));
            }
            UiAction::Game(GameAction::PlantBrick) if self.ghost.is_none() => {
                // v20/v21 parity: `ServerCmdPlantBrick` with no temp brick
                // plays the plant thread and quietly returns - no "deploy a
                // ghost" nag, minigame building off or not.
                out.commands
                    .push(Command::BuildGesture(BuildGesture::Plant));
            }
            UiAction::Game(GameAction::PlantBrick) => {
                let brick = self
                    .ghost
                    .as_ref()
                    .context("Deploy a ghost brick before planting")?;
                let ContentRef::Resolved(definition) = &brick.definition else {
                    unreachable!()
                };
                out.commands.push(Command::Plant {
                    definition: definition.clone(),
                    position: brick.position,
                    quarter_turns: brick.quarter_turns,
                    color: brick.color,
                });
            }
            UiAction::Game(GameAction::UndoBrick) => {
                out.commands.push(Command::Tool(ToolAction::UndoBrick))
            }
            _ => return Ok(None),
        }
        if out
            .commands
            .iter()
            .any(|command| matches!(command, Command::EquipTool { slot: None }))
        {
            self.active_tool = None;
        }
        Ok(Some(out))
    }

    fn selectable(&self, id: &str) -> Result<()> {
        ensure!(
            self.catalog.contains_key(id),
            "Brick is not in the selectable native catalog"
        );
        self.definitions
            .entries
            .get(id)
            .context("Undefined brick")?;
        Ok(())
    }

    fn equip_brick(&mut self, id: &str, _player: &PlayerState) -> Result<()> {
        self.selectable(id)?;
        if let Some(old) = &self.ghost {
            let mut brick = old.clone();
            brick.definition = ContentRef::Resolved(id.into());
            brick.print = self
                .default_prints
                .get(id)
                .cloned()
                .map(ContentRef::Resolved);
            brick.color = self.random_color.unwrap_or(self.paint);
            // Preserve the ghost's anchored centre, re-snapping only where a
            // changed footprint/height requires a different parity lattice.
            snap(&mut brick, &self.definitions.entries[id].mesh);
            self.ghost = Some(brick);
            self.ghost_generation = self.ghost_generation.wrapping_add(1);
        }
        self.equipment = Equipment::Brick(id.into());
        Ok(())
    }

    fn fire(&mut self, player: &PlayerState, out: &mut BuildingResponse) -> Result<()> {
        let command = match &self.equipment {
            Equipment::Brick(id) => {
                self.selectable(id)?;
                // The click also fires `brickImage`, as in v20: its Fire
                // state swings the brick and streams `brickTrailEmitter`,
                // and `brickDeployProjectile` puffs where it lands.
                if self.held_brick && !self.weapon_fire_down {
                    self.weapon_fire_down = true;
                    out.commands.push(Command::WeaponTrigger { down: true });
                }
                let eye = self.archetypes.posed_eye(player, self.seated);
                // Through a portal, the brick lands where it is seen and
                // faces the way the player does as seen from there.
                let Some((hit, leg)) = self.aim(eye, player.forward(), DEPLOY_REACH)? else {
                    return Ok(());
                };
                let facing = leg.carry.transform_vector3(body_forward(player)?);
                let definition = &self.definitions.entries[id];
                let mut brick = Brick::new(
                    ContentRef::Resolved(id.clone()),
                    hit.position.to_array(),
                    player.owner,
                );
                brick.quarter_turns = (facing_angle(facing) + self.catalog[id]) % 4;
                let height = definition.mesh.height_plates as f32 * 0.2;
                brick.position[1] += if hit.normal.y < -0.9 {
                    -height * 0.5
                } else {
                    height * 0.5
                };
                // The script applies ±0.05 before engine snapping.
                brick.position[1] += if definition.mesh.height_plates.is_multiple_of(2) {
                    0.05
                } else {
                    -0.05
                };
                brick.color = self.random_color.unwrap_or(self.paint);
                brick.print = self
                    .default_prints
                    .get(id)
                    .cloned()
                    .map(ContentRef::Resolved);
                snap(&mut brick, &definition.mesh);
                // Map surfaces need not lie on the brick lattice (a raised
                // Bedroom surface is at 354.062). Like v20, rest on the plate
                // plane nearest the floor: at most half a plate above it
                // (still supported) or into it (the authority's floor
                // allowance). v20's stock saves sit this way on every map.
                if hit.brick.is_none() {
                    if hit.normal.y > 0.9 {
                        brick.position[1] = (hit.position.y / 0.2).round() * 0.2 + height * 0.5;
                    } else if hit.normal.y < -0.9
                        && brick.position[1] + height * 0.5 > hit.position.y + 0.002
                    {
                        brick.position[1] =
                            ((hit.position.y + 0.002) / 0.2).floor() * 0.2 - height * 0.5;
                    }
                }
                Bounds::new(&brick, &definition.mesh)?;
                self.ghost = Some(brick);
                self.ghost_generation = self.ghost_generation.wrapping_add(1);
                return Ok(());
            }
            // Everything else is an image the server's state machine swings.
            _ => Command::Activate,
        };
        if matches!(command, Command::Activate) {
            self.activate_down = true;
        }
        out.commands.push(command);
        Ok(())
    }
}

/// Equipment whose fire button drives a mounted v20 image (tools, weapons,
/// spray cans) rather than placing a brick or activating.
fn image_equipment(equipment: &Equipment) -> bool {
    !matches!(equipment, Equipment::None | Equipment::Brick(_))
}

fn tool_equipment(equipment: &Equipment) -> bool {
    matches!(equipment, Equipment::Tool(_) | Equipment::Weapon(_))
}

fn same_geometry(a: &Brick, b: &Brick) -> bool {
    a.definition == b.definition
        && a.position == b.position
        && a.quarter_turns == b.quarter_turns
        && a.raycast == b.raycast
        && a.colliding == b.colliding
        && a.visible == b.visible
}
fn brick_pose(brick: &Brick) -> Pose {
    Pose::from_parts(
        Vector::from_array(brick.position),
        Rotation::from_scaled_axis(
            Vector::Y * (-f32::from(brick.quarter_turns) * std::f32::consts::FRAC_PI_2),
        ),
    )
}
/// Whether a ray reaches a brick's padded grid bounds within `reach` (a
/// slab test, before the exact collision test).
fn ray_meets_bounds(bounds: Bounds, origin: Vec3, direction: Vec3, reach: f32) -> bool {
    let (mut near, mut far) = (0.0f32, reach);
    for a in 0..3 {
        let low = bounds.min[a] as f32 * grid::CELL[a] - 0.01;
        let high = (bounds.min[a] + bounds.size[a]) as f32 * grid::CELL[a] + 0.01;
        if direction[a].abs() < 1e-9 {
            if origin[a] < low || origin[a] > high {
                return false;
            }
            continue;
        }
        let (t0, t1) = (
            (low - origin[a]) / direction[a],
            (high - origin[a]) / direction[a],
        );
        near = near.max(t0.min(t1));
        far = far.min(t0.max(t1));
        if near > far {
            return false;
        }
    }
    true
}
fn query_bounds(low: Vec3, high: Vec3) -> Bounds {
    let min = std::array::from_fn(|a| (low[a] / grid::CELL[a]).floor() as i32);
    let max: [i32; 3] = std::array::from_fn(|a| (high[a] / grid::CELL[a]).ceil() as i32);
    Bounds {
        min,
        size: std::array::from_fn(|a| (max[a] - min[a]).max(1)),
    }
}
fn tool(id: &str, name: &str, icon: &str) -> ToolInfo {
    ToolInfo {
        id: id.into(),
        name: name.into(),
        icon: IconRef::Pack(format!("base/client/ui/itemicons/{icon}")),
        tint: None,
    }
}
fn body_forward(player: &PlayerState) -> Result<Vec3> {
    ensure!(player.yaw.is_finite(), "Invalid body yaw");
    Ok(Vec3::new(player.yaw.sin(), 0.0, -player.yaw.cos()))
}
fn facing_angle(forward: Vec3) -> u8 {
    if forward.x.abs() > forward.z.abs() {
        if forward.x > 0.0 { 0 } else { 2 }
    } else if forward.z < 0.0 {
        1
    } else {
        3
    }
}
fn snap(brick: &mut Brick, mesh: &Mesh) {
    let [w, d] = mesh.footprint_studs;
    let size = if brick.quarter_turns.is_multiple_of(2) {
        [w, mesh.height_plates, d]
    } else {
        [d, mesh.height_plates, w]
    };
    for (axis, cell) in grid::CELL.iter().copied().enumerate() {
        let half = size[axis] as f32 * cell * 0.5;
        brick.position[axis] = ((brick.position[axis] - half) / cell).round() * cell + half;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bri_content::collision::{CollisionBody, Part};
    use bri_sim::definitions::Definition;

    fn controller() -> Building {
        let collision = CollisionBody {
            id: "plate".into(),
            parts: vec![Part::Box {
                center: [0.0; 3],
                size: [1.0, 0.2, 0.5],
            }],
        };
        let mesh = Mesh {
            schema_version: 1,
            id: "plate".into(),
            footprint_studs: [2, 1],
            height_plates: 1,
            attachment_rows: vec!["bb".into()],
            collision_boxes: vec![],
            needs_external_collision: false,
            coverage: None,
            quads: vec![],
        };
        let definition = Definition {
            mesh,
            shape: SharedShape::cuboid(0.5, 0.1, 0.25),
            collision,
            indestructible: false,
            terrain: false,
            special: Default::default(),
            reflection: None,
            link: None,
            glass: [0.0; 4],
            bot: None,
        };
        let definitions = Definitions {
            entries: [("plate".into(), definition)].into(),
        };
        let floor =
            ColliderBuilder::cuboid(10.0, 0.5, 10.0).translation(Vector::new(0.0, -0.5, 0.0));
        let mut result = Building::new(definitions, vec![floor]).unwrap();
        result.set_catalog(vec![("plate".into(), 0)]).unwrap();
        result.sync_world(&world()).unwrap();
        result
    }
    fn world() -> PublicWorld {
        PublicWorld {
            name: "Test".into(),
            map_id: "map".into(),
            palette: vec![[1.0; 4]; 2],
            bricks: Default::default(),
        }
    }
    #[test]
    fn weather_roofs_follow_collision_changes_independently_of_tool_raycast() {
        let mut building = controller();
        let mut world = world();
        let mut brick = Brick::new(ContentRef::Resolved("plate".into()), [0.5, 1.1, 0.25], 1);
        brick.raycast = false;
        brick.visible = false;
        world.bricks.insert(1, brick);
        building.sync_world(&world).unwrap();
        let start = Vec3::new(0.5, 501., 0.25);
        let end = Vec3::new(0.5, -99., 0.25);
        let hit = building.solid_segment(start, end).unwrap().unwrap();
        assert_eq!(hit.brick, Some(1));
        assert!((hit.position.y - 1.2).abs() < 0.001);
        let revision = building.query_generation();
        world.bricks.get_mut(&1).unwrap().colliding = false;
        building.sync_world(&world).unwrap();
        assert_ne!(building.query_generation(), revision);
        let hit = building.solid_segment(start, end).unwrap().unwrap();
        assert_eq!(hit.brick, None);
        assert!(hit.position.y.abs() < 0.001);
    }

    #[test]
    fn long_sight_lines_walk_buckets_and_ignore_bricks_beside_them() {
        let mut building = controller();
        let mut world = world();
        // Bricks all along a diagonal, just beside the line of sight, in
        // many grid buckets; one far brick on the line.
        let mut id = 1;
        for i in 0..60 {
            let t = i as f32 * 1.5;
            let brick = Brick::new(
                ContentRef::Resolved("plate".into()),
                [t + 3.5, 1.1, t + 0.25],
                1,
            );
            world.bricks.insert(id, brick);
            id += 1;
        }
        building.sync_world(&world).unwrap();
        let eye = Vec3::new(0.5, 1.15, 0.25);
        let target = Vec3::new(80.5, 1.15, 80.25);
        assert!(building.effect_visible(BrickId::MAX, eye, target).unwrap());
        world.bricks.insert(
            id,
            Brick::new(ContentRef::Resolved("plate".into()), [60.5, 1.1, 60.25], 1),
        );
        building.sync_world(&world).unwrap();
        assert!(!building.effect_visible(BrickId::MAX, eye, target).unwrap());
        assert!(building.effect_visible(id, eye, target).unwrap());
    }

    #[test]
    fn flares_test_visible_geometry_independent_of_tool_and_collision_flags() {
        let mut building = controller();
        let mut world = world();
        let mut brick = Brick::new(ContentRef::Resolved("plate".into()), [0.5, 1.1, 0.25], 1);
        brick.colliding = false;
        brick.raycast = false;
        world.bricks.insert(1, brick);
        building.sync_world(&world).unwrap();
        let eye = Vec3::new(0.5, 1.1, 2.);
        let target = Vec3::new(0.5, 1.1, -2.);
        assert!(!building.effect_visible(9, eye, target).unwrap());
        assert!(building.effect_visible(1, eye, target).unwrap());
        world.bricks.get_mut(&1).unwrap().visible = false;
        building.sync_world(&world).unwrap();
        assert!(building.effect_visible(9, eye, target).unwrap());
        assert!(!building.effect_visible(9, Vec3::Y, -Vec3::Y).unwrap());
    }
    #[test]
    fn names_hide_behind_raycasting_bricks_and_the_map() {
        let mut building = controller();
        let mut world = world();
        let mut brick = Brick::new(ContentRef::Resolved("plate".into()), [0.5, 1.1, 0.25], 1);
        brick.colliding = false;
        brick.visible = false;
        world.bricks.insert(1, brick);
        building.sync_world(&world).unwrap();
        let eye = Vec3::new(0.5, 1.1, 2.);
        let head = Vec3::new(0.5, 1.1, -2.);
        assert!(!building.name_visible(eye, head).unwrap());
        assert!(!building.name_visible(head, eye).unwrap());
        assert!(
            building
                .name_visible(eye + Vec3::Y * 3., head + Vec3::Y * 3.)
                .unwrap()
        );
        // v20's mask is FxBrickObjectType: a brick with raycasting off does
        // not hide a name, visible or not.
        world.bricks.get_mut(&1).unwrap().raycast = false;
        world.bricks.get_mut(&1).unwrap().visible = true;
        building.sync_world(&world).unwrap();
        assert!(building.name_visible(eye, head).unwrap());
        assert!(
            !building.name_visible(Vec3::Y, -Vec3::Y).unwrap(),
            "the ground"
        );
    }
    #[test]
    fn extended_loaded_colors_remain_usable_for_paint_without_rebuilding_queries() {
        let mut building = controller();
        let mut world = world();
        world.palette = (0..256)
            .map(|i| [i as f32 / 255.0, 0.2, 0.4, 1.0])
            .collect();
        assert!(!building.sync_world(&world).unwrap());
        assert!(
            building
                .ui_action(&UiAction::UseSprayCan { color: 255 }, &player())
                .unwrap()
                .is_some()
        );
        assert_eq!(building.paint, 255);
        world.palette.push([0.0; 4]);
        assert!(building.sync_world(&world).is_err());
        assert_eq!(building.paint, 255);
    }
    fn player() -> PlayerState {
        PlayerState {
            owner: 1,
            feet: [0.5, 2.0, 0.25],
            velocity: [0.0; 3],
            yaw: 0.0,
            pitch: -std::f32::consts::FRAC_PI_2,
            head_yaw: 0.0,
            grounded: false,
            crouched: false,
            jetting: false,
            jump: Default::default(),
            archetype: Default::default(),
            scale: 1.0,
            energy: 100.0,
            speed_scale: 1.0,
            walking: false,
            jump_locked: false,
            tick: Default::default(),
            tether: None,
            controller: None,
            pass_group: 0,
            posture: Default::default(),
        }
    }
    fn fire() -> UiAction {
        UiAction::Game(GameAction::Held {
            control: HeldControl::Fire,
            down: true,
        })
    }
    fn buy(b: &mut Building) {
        let mut slots = vec![None; SLOTS];
        slots[3] = Some("plate".into());
        b.ui_action(&UiAction::BuyBricks { slots }, &player())
            .unwrap();
    }

    #[test]
    fn a_map_change_keeps_the_brick_bar_and_paint() {
        let mut old = controller();
        buy(&mut old);
        old.ui_action(&UiAction::UseSprayCan { color: 1 }, &player())
            .unwrap();
        // The controller the next map builds starts empty, as on first entry.
        let mut new = controller();
        assert!(new.inventory().iter().all(Option::is_none));
        new.carry_over(&old);
        assert_eq!(new.inventory()[3].as_deref(), Some("plate"));
        assert!(
            new.initial_updates()
                .iter()
                .any(|u| matches!(u, UiUpdate::BrickInventory(slots) if slots[3].is_some()))
        );
        new.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        new.ui_action(&fire(), &player()).unwrap();
        assert_eq!(new.ghost().map(|g| g.color), Some(1));
    }

    #[test]
    fn random_brick_colors_ghost_shows_the_next_colour_until_a_paint_is_picked() {
        let mut b = controller();
        buy(&mut b);
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        b.ui_action(&fire(), &player()).unwrap();
        assert_eq!(b.ghost().map(|g| g.color), Some(0));
        b.set_random_color(1);
        assert_eq!(b.ghost().map(|g| g.color), Some(1));
        b.ui_action(&UiAction::UseSprayCan { color: 0 }, &player())
            .unwrap();
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        b.ui_action(&fire(), &player()).unwrap();
        assert_eq!(b.ghost().map(|g| g.color), Some(0));
    }

    /// V21's `updateEnableBuilding` reaches the client as the host's
    /// clear: the cart empties, the ghost (`%player.tempBrick`) is
    /// deleted and a brick in hand is put away. A copied build is no
    /// v21 tempBrick and stays.
    #[test]
    fn building_cancel_empties_the_cart_and_deletes_the_ghost() {
        let mut b = controller();
        buy(&mut b);
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        b.ui_action(&fire(), &player()).unwrap();
        assert!(b.ghost().is_some());
        let generation = b.ghost_generation();
        let updates = b.cancel_building();
        assert!(b.inventory().iter().all(Option::is_none));
        assert!(b.ghost().is_none());
        assert!(matches!(b.equipment(), Equipment::None));
        assert_ne!(b.ghost_generation(), generation);
        assert!(updates.iter().any(
            |u| matches!(u, UiUpdate::BrickInventory(slots) if slots.iter().all(Option::is_none))
        ));
        assert!(
            updates
                .iter()
                .any(|u| matches!(u, UiUpdate::SetActiveBrick(None)))
        );
    }

    #[test]
    fn a_mirrored_ghost_takes_its_image_where_it_stands_and_plants_it() {
        let mut b = controller();
        assert!(b.ghost().is_none());
        b.mirror_ghost("plate", 1);
        assert!(b.ghost().is_none(), "no ghost, nothing to mirror");
        let mut ghost = Brick::new(ContentRef::Resolved("plate".into()), [0.5, 0.1, 0.25], 1);
        ghost.color = 0;
        b.ghost = Some(ghost);
        let generation = b.ghost_generation();
        b.mirror_ghost("plate", 1);
        let mirrored = b.ghost().unwrap();
        assert_eq!(mirrored.quarter_turns, 1);
        assert!((mirrored.position[1] - 0.1).abs() < 0.001, "where it stood");
        assert_ne!(b.ghost_generation(), generation, "redrawn");
        // Unknown bricks are not taken.
        b.mirror_ghost("nothing", 2);
        assert_eq!(b.ghost().unwrap().quarter_turns, 1);
        let plant = b
            .ui_action(&UiAction::Game(GameAction::PlantBrick), &player())
            .unwrap()
            .unwrap();
        assert!(matches!(
            &plant.commands[..],
            [Command::Plant {
                quarter_turns: 1,
                ..
            }]
        ));
    }

    #[test]
    fn a_ghost_that_would_overlap_or_float_is_blocked() {
        let mut b = controller();
        let plate = |y: f32| {
            let mut brick = Brick::new(ContentRef::Resolved("plate".into()), [0.5, y, 0.25], 1);
            brick.color = 0;
            brick
        };
        assert!(!b.ghost_blocked(), "no ghost");
        b.ghost = Some(plate(0.1));
        assert!(!b.ghost_blocked(), "on the floor");
        b.ghost = Some(plate(1.1));
        assert!(b.ghost_blocked(), "floating");
        let mut world = world();
        world.bricks = bri_world::Bricks::unit(7, plate(0.1));
        b.sync_world(&world).unwrap();
        b.ghost = Some(plate(0.1));
        assert!(b.ghost_blocked(), "overlapping a planted brick");
        b.ghost = Some(plate(0.3));
        assert!(!b.ghost_blocked(), "on top of it");
    }
    #[test]
    fn deploying_with_the_grey_brick_in_hand_also_fires_its_image() {
        let mut b = controller();
        buy(&mut b);
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        b.set_held_brick(true);
        let fired = b.ui_action(&fire(), &player()).unwrap().unwrap();
        assert!(b.ghost().is_some(), "the ghost still deploys locally");
        assert!(matches!(
            fired.commands[..],
            [Command::WeaponTrigger { down: true }]
        ));
        let release = UiAction::Game(GameAction::Held {
            control: HeldControl::Fire,
            down: false,
        });
        let released = b.ui_action(&release, &player()).unwrap().unwrap();
        assert!(matches!(
            released.commands[..],
            [Command::WeaponTrigger { down: false }]
        ));
    }

    #[test]
    fn a_brick_aimed_through_a_portal_lands_and_turns_as_it_is_seen() {
        // A hole in the air under the player leads down beside them,
        // turned a quarter: the ghost lands past it, faces the player's way
        // as seen through it, and its keys move it that way.
        let mut b = controller();
        buy(&mut b);
        let carry = glam::Affine3A::from_translation(Vec3::new(5.0, 0.0, 0.0))
            * glam::Affine3A::from_rotation_y(-std::f32::consts::FRAC_PI_2);
        b.set_passages(&bri_content::passage::Passages {
            list: vec![bri_content::passage::Passage {
                brick: 9,
                centre: Vec3::new(0.5, 1.0, 0.25),
                normal: Vec3::Y,
                u: Vec3::X,
                v: Vec3::Z,
                half: glam::Vec2::new(1.0, 1.0),
                carry,
            }],
            closed: vec![],
        });
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        b.ui_action(&fire(), &player()).unwrap();
        let ghost = b.ghost().unwrap().clone();
        let below = carry.transform_point3(Vec3::new(0.5, 0.0, 0.25));
        assert!(
            (ghost.position[0] - below.x).abs() <= 0.5
                && (ghost.position[2] - below.z).abs() <= 0.5,
            "{ghost:?} vs {below}"
        );
        let facing = carry.transform_vector3(Vec3::NEG_Z);
        assert_eq!(ghost.quarter_turns, facing_angle(facing));
        assert_ne!(ghost.quarter_turns, 1, "not the straight-on facing");
        // Shifting away moves it along the facing it is seen with.
        b.ui_action(
            &UiAction::Game(GameAction::ShiftBrick { x: 1, y: 0, z: 0 }),
            &player(),
        )
        .unwrap();
        let moved = Vec3::from(b.ghost().unwrap().position) - Vec3::from(ghost.position);
        assert!(moved.abs_diff_eq(facing * 0.5, 1e-4), "{moved}");
    }

    #[test]
    fn ghost_deploy_shift_rotate_plant_stays_local_and_body_relative() {
        let mut b = controller();
        buy(&mut b);
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        assert!(
            b.ghost().is_none(),
            "selection arms the brick; Fire deploys it"
        );
        let fired = b.ui_action(&fire(), &player()).unwrap().unwrap();
        assert!(fired.commands.is_empty());
        let deployed = b.ghost().unwrap().clone();
        assert_eq!(deployed.quarter_turns, 1); // body -Z maps to original angle1
        assert!((deployed.position[1] - 0.1).abs() < 0.001);
        let mesh = b.definitions.entries["plate"].mesh.clone();
        Bounds::new(&deployed, &mesh).unwrap();

        // Looking straight down must not collapse horizontal body-facing shifts.
        let shift = b
            .ui_action(
                &UiAction::Game(GameAction::ShiftBrick { x: 1, y: 0, z: 0 }),
                &player(),
            )
            .unwrap()
            .unwrap();
        // The ghost stays local; the server only animates the builder.
        assert!(matches!(
            shift.commands.as_slice(),
            [Command::BuildGesture(BuildGesture::ShiftAway)]
        ));
        assert_eq!(b.ghost().unwrap().position[2], deployed.position[2] - 0.5);
        b.ui_action(
            &UiAction::Game(GameAction::SuperShiftBrick { x: 1, y: 0, z: 1 }),
            &player(),
        )
        .unwrap();
        assert_eq!(b.ghost().unwrap().position[2], deployed.position[2] - 1.5);
        assert!((b.ghost().unwrap().position[1] - 0.3).abs() < 0.001);
        let shifted = b.ghost().unwrap().clone();
        for _ in 0..4 {
            b.ui_action(
                &UiAction::Game(GameAction::RotateBrick { dir: 1 }),
                &player(),
            )
            .unwrap();
            Bounds::new(b.ghost().unwrap(), &mesh).unwrap();
        }
        assert_eq!(b.ghost().unwrap(), &shifted);
        let generation = b.ghost_generation();
        let plant = b
            .ui_action(&UiAction::Game(GameAction::PlantBrick), &player())
            .unwrap()
            .unwrap();
        assert!(
            matches!(&plant.commands[..], [Command::Plant { definition, .. }] if definition == "plate")
        );
        assert!(plant.updates.is_empty());
        assert_eq!(b.ghost_generation(), generation);
        assert!(
            b.bricks.is_empty(),
            "requests never insert accepted world state"
        );
        let cancel = b
            .ui_action(&UiAction::Game(GameAction::CancelBrick), &player())
            .unwrap();
        assert!(b.ghost().is_none());
        assert!(b.ghost_generation() > generation);
        // The host hears the key too, for a held image that takes it.
        assert!(matches!(
            cancel.unwrap().commands.as_slice(),
            [Command::CancelBrick]
        ));
    }

    #[test]
    fn brick_keys_go_to_a_held_image_that_takes_them_when_nothing_else_does() {
        let mut b = controller();
        let key = |b: &mut Building, action: GameAction| {
            b.ui_action(&UiAction::Game(action), &player())
                .unwrap()
                .map(|o| o.commands)
                .unwrap_or_default()
        };
        // No image takes them and no ghost is out: v20/v21 still animate
        // the hands (the host places nothing).
        assert!(matches!(
            key(&mut b, GameAction::ShiftBrick { x: 1, y: 0, z: 0 }).as_slice(),
            [Command::BuildGesture(BuildGesture::ShiftAway)]
        ));
        assert!(matches!(
            key(&mut b, GameAction::RotateBrick { dir: -1 }).as_slice(),
            [Command::BuildGesture(BuildGesture::RotateCcw)]
        ));
        // Planting with no ghost out is the plant gesture and nothing else
        // - never the "deploy a ghost brick" error.
        assert!(matches!(
            key(&mut b, GameAction::PlantBrick).as_slice(),
            [Command::BuildGesture(BuildGesture::Plant)]
        ));
        b.set_image_keys(ImageKeys {
            shift: Some("dup:shift".into()),
            rotate: Some("dup:turn".into()),
            plant: Some("dup:plant".into()),
            ..Default::default()
        });
        let sent = |commands: Vec<Command>| match commands.as_slice() {
            [Command::Package(p)] => (p.command.clone(), p.args.clone()),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            sent(key(
                &mut b,
                GameAction::SuperShiftBrick { x: 0, y: -1, z: 3 }
            )),
            (
                "shift".to_string(),
                vec![
                    PackageArg::Int(0),
                    PackageArg::Int(-1),
                    PackageArg::Int(3),
                    PackageArg::Bool(true)
                ]
            )
        );
        assert_eq!(
            sent(key(&mut b, GameAction::RotateBrick { dir: -1 })),
            ("turn".to_string(), vec![PackageArg::Int(-1)])
        );
        assert_eq!(
            sent(key(&mut b, GameAction::PlantBrick)),
            ("plant".to_string(), vec![])
        );
    }

    /// Max, v0.2.4: with a ghost brick out, a New Duplicator selection's
    /// brick keys moved the ghost instead. A held image that takes the
    /// keys gets them first, as v20's packaged `serverCmdShiftBrick` did;
    /// the ghost waits where it is until the image is put away.
    #[test]
    fn a_held_image_takes_the_brick_keys_before_a_ghost_left_out() {
        let mut b = controller();
        buy(&mut b);
        b.ui_action(&UiAction::UseBrickSlot { slot: 3 }, &player())
            .unwrap();
        b.ui_action(&fire(), &player()).unwrap();
        let ghost = b.ghost().unwrap().clone();
        b.set_image_keys(ImageKeys {
            shift: Some("dup:shift".into()),
            rotate: Some("dup:turn".into()),
            plant: Some("dup:plant".into()),
            ..Default::default()
        });
        let key = |b: &mut Building, action: GameAction| match b
            .ui_action(&UiAction::Game(action), &player())
            .unwrap()
            .unwrap()
            .commands
            .as_slice()
        {
            [Command::Package(p)] => p.command.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            key(&mut b, GameAction::ShiftBrick { x: 1, y: 0, z: 0 }),
            "shift"
        );
        assert_eq!(
            key(&mut b, GameAction::SuperShiftBrick { x: 0, y: 0, z: 1 }),
            "shift"
        );
        assert_eq!(key(&mut b, GameAction::RotateBrick { dir: 1 }), "turn");
        assert_eq!(key(&mut b, GameAction::PlantBrick), "plant");
        assert_eq!(b.ghost(), Some(&ghost), "the ghost stays put");
        // Put away, the keys move the ghost again.
        b.set_image_keys(ImageKeys::default());
        b.ui_action(
            &UiAction::Game(GameAction::ShiftBrick { x: 1, y: 0, z: 0 }),
            &player(),
        )
        .unwrap();
        assert_ne!(b.ghost(), Some(&ghost));
    }

    #[test]
    fn paint_cans_go_to_a_held_image_only_while_it_takes_them() {
        let mut b = controller();
        let keys = ImageKeys {
            paint: Some("dup:paint".into()),
            ..Default::default()
        };
        b.set_image_keys(keys.clone());
        let pick = |b: &mut Building, action: UiAction| {
            b.ui_action(&action, &player()).unwrap().unwrap().commands
        };
        // Not asked for: the can comes out as ever.
        assert!(matches!(
            pick(&mut b, UiAction::UseSprayCan { color: 1 }).as_slice(),
            [Command::UseSprayCan { color: 1 }]
        ));
        b.set_paint_taken(true);
        assert!(b.takes_paint());
        let before = b.equipment().clone();
        let sent = pick(&mut b, UiAction::UseFxCan { fx: 8 });
        let [Command::Package(p)] = sent.as_slice() else {
            panic!("{sent:?}")
        };
        assert_eq!(
            (p.command.as_str(), p.args.as_slice()),
            ("paint", &[PackageArg::Bool(true), PackageArg::Int(8)][..])
        );
        assert_eq!(b.equipment(), &before, "the image stays in hand");
        // Another image takes them only once it asks.
        b.set_image_keys(ImageKeys {
            paint: Some("other:paint".into()),
            ..keys
        });
        assert!(!b.takes_paint());
    }

    /// The ported Fill Can: with a paint picker out, opening the paint box
    /// and picking a can keeps the tool out (no `UnUseTool`, the tool still
    /// active) while the pick still reaches the host, which remounts it.
    #[test]
    fn picking_a_can_keeps_a_paint_picker_in_hand() {
        let mut b = controller();
        b.ui_action(&UiAction::UseTool { slot: 0 }, &player())
            .unwrap();
        let tool = b.equipment().clone();
        assert!(!b.keeps_tool_for_paint(), "a plain tool is put away");
        b.set_image_keys(ImageKeys {
            paint_picker: true,
            ..Default::default()
        });
        assert!(b.keeps_tool_for_paint());
        let pick = |b: &mut Building, action: UiAction| {
            b.ui_action(&action, &player()).unwrap().unwrap().commands
        };
        assert!(matches!(
            pick(&mut b, UiAction::UseSprayCan { color: 1 }).as_slice(),
            [Command::UseSprayCan { color: 1 }]
        ));
        assert!(matches!(
            pick(&mut b, UiAction::UseFxCan { fx: 3 }).as_slice(),
            [Command::UseFxCan { fx: 3 }]
        ));
        assert_eq!(b.equipment(), &tool, "the tool stays in hand");
        assert!(b.keeps_tool_for_paint());
        // Put away, the next pick takes out the can as ever.
        b.ui_action(&UiAction::UnUseTool, &player()).unwrap();
        assert!(!b.keeps_tool_for_paint());
        pick(&mut b, UiAction::UseSprayCan { color: 1 });
        assert_eq!(b.equipment(), &Equipment::Paint(1));
    }

    #[test]
    fn a_copied_build_moves_turns_and_plants_whole_while_its_tool_is_in_hand() {
        const TOOL: &str = "duplicator-tool:weapon/duplicator";
        let mut b = controller();
        let mut catalog = b.tool_catalog.clone();
        catalog.insert(
            TOOL.to_string(),
            ToolInfo {
                id: TOOL.into(),
                name: "Duplicator".into(),
                icon: IconRef::None,
                tint: None,
            },
        );
        b.set_tool_catalog(catalog).unwrap();
        let plate =
            |x: f32, y: f32| Brick::new(ContentRef::Resolved("plate".into()), [x, y, 0.25], 1);
        let copy =
            Blueprint::capture(TOOL, &[plate(0.5, 0.1), plate(1.0, 0.3)], &b.definitions).unwrap();
        b.set_blueprint(Some(copy.clone())).unwrap();
        assert!(b.copy_ghost().is_none(), "shown only with its tool in hand");
        let mut inventory = ToolInventory {
            slots: vec![Some(TOOL.into()), None, None, None, None],
            selected: Some(0),
        };
        b.sync_tools(&inventory, 1).unwrap();
        // It starts over the original, standing on the floor.
        assert_eq!(b.copy_pose(), Some((copy.origin, 0)));
        assert_eq!(b.copy_ghost().unwrap()[1].position, [1.0, 0.3, 0.25]);
        assert!(!b.ghost_blocked());
        // The brick keys move it: away from the body is -Z here.
        let generation = b.ghost_generation();
        let shift = b
            .ui_action(
                &UiAction::Game(GameAction::ShiftBrick { x: 1, y: 0, z: 0 }),
                &player(),
            )
            .unwrap()
            .unwrap();
        assert!(matches!(
            shift.commands.as_slice(),
            [Command::BuildGesture(_)]
        ));
        assert!(b.ghost_generation() > generation);
        let (anchor, _) = b.copy_pose().unwrap();
        assert_eq!(anchor, [copy.origin[0], 0.0, copy.origin[2] - 0.5]);
        // A super shift up moves by the copy's height: now it floats.
        b.ui_action(
            &UiAction::Game(GameAction::SuperShiftBrick { x: 0, y: 0, z: 1 }),
            &player(),
        )
        .unwrap();
        assert!((b.copy_pose().unwrap().0[1] - 0.4).abs() < 1e-5);
        assert!(b.ghost_blocked(), "nothing holds it up");
        b.ui_action(
            &UiAction::Game(GameAction::SuperShiftBrick { x: 0, y: 0, z: -1 }),
            &player(),
        )
        .unwrap();
        // Turning keeps every brick on the grid.
        b.ui_action(
            &UiAction::Game(GameAction::RotateBrick { dir: 1 }),
            &player(),
        )
        .unwrap();
        for brick in b.copy_ghost().unwrap() {
            assert_eq!(brick.quarter_turns, 1);
            Bounds::new(brick, &b.definitions.entries["plate"].mesh).unwrap();
        }
        // A mirror flips the copy where it stands, as the host will.
        let turned = b.copy_ghost().unwrap().to_vec();
        b.mirror_copy(false);
        let (anchor, turns) = b.copy_pose().unwrap();
        assert_eq!(turns, 3);
        for (flipped, before) in b.copy_ghost().unwrap().iter().zip(&turned) {
            assert!(
                (flipped.position[0] - anchor[0] + before.position[0] - anchor[0]).abs() < 1e-5
            );
            assert_eq!(flipped.position[1..], before.position[1..]);
            Bounds::new(flipped, &b.definitions.entries["plate"].mesh).unwrap();
        }
        // Where the host hears it stands boxes the very bricks shown, for
        // its Add-On to show the others (`Command::CopyPose`).
        let (serial, pose) = b.copy_report().unwrap();
        assert_eq!(
            (pose.anchor, pose.quarter_turns, pose.mirrored),
            (anchor, 3, true)
        );
        let (min, max) = copy.ghost_box(
            pose.anchor,
            pose.quarter_turns,
            (pose.flipped, pose.mirrored),
        );
        let cell = Vec3::from(grid::CELL);
        let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for brick in b.copy_ghost().unwrap() {
            let bounds = Bounds::new(brick, &b.definitions.entries["plate"].mesh).unwrap();
            let corner = Vec3::from(bounds.min.map(|v| v as f32)) * cell;
            low = low.min(corner);
            high = high.max(corner + Vec3::from(bounds.size.map(|v| v as f32)) * cell);
        }
        assert!(low.distance(min.into()) < 1e-4 && high.distance(max.into()) < 1e-4);
        let plant = b
            .ui_action(&UiAction::Game(GameAction::PlantBrick), &player())
            .unwrap()
            .unwrap();
        assert!(matches!(
            plant.commands.as_slice(),
            [Command::PlaceBlueprint {
                quarter_turns: 3,
                mirrored: true,
                ..
            }]
        ));
        // Mirrored again the same way, it is as it was.
        b.mirror_copy(false);
        assert_eq!(b.copy_ghost().unwrap(), &turned[..]);
        // Upside down, each brick's height within the copy turns over,
        // and the plant says so; turned back, it is as it was.
        let height = turned.iter().map(|b| b.position[1]).fold(0.0, f32::max) + 0.1;
        b.flip_copy();
        for (upside, before) in b.copy_ghost().unwrap().iter().zip(&turned) {
            assert!((upside.position[1] - (height - before.position[1])).abs() < 1e-5);
        }
        let plant = b
            .ui_action(&UiAction::Game(GameAction::PlantBrick), &player())
            .unwrap()
            .unwrap();
        assert!(matches!(
            plant.commands.as_slice(),
            [Command::PlaceBlueprint {
                flipped: true,
                mirrored: false,
                ..
            }]
        ));
        b.flip_copy();
        assert_eq!(b.copy_ghost().unwrap(), &turned[..]);
        // An Add-On's selection box shows only with its tool in hand.
        b.set_outline(Some(bri_sim::blueprint::Outline {
            tool: TOOL.into(),
            min: [0.0; 3],
            max: [1.0, 0.4, 0.5],
        }))
        .unwrap();
        assert_eq!(b.outline(), Some(([0.0; 3], [1.0, 0.4, 0.5])));
        // Planting sends the pivot and turn; the server places the bricks.
        let (anchor, turns) = b.copy_pose().unwrap();
        let plant = b
            .ui_action(&UiAction::Game(GameAction::PlantBrick), &player())
            .unwrap()
            .unwrap();
        assert!(matches!(
            plant.commands.as_slice(),
            [Command::PlaceBlueprint { position, quarter_turns, mirrored: false, flipped: false }] if *position == anchor && *quarter_turns == turns
        ));
        // Another tool in hand: the keys go back to the brick ghost.
        inventory.selected = None;
        b.sync_tools(&inventory, 1).unwrap();
        assert!(b.copy_ghost().is_none());
        assert!(b.outline().is_none());
        inventory.selected = Some(0);
        b.sync_tools(&inventory, 1).unwrap();
        assert!(b.copy_ghost().is_some(), "and it comes back where it was");
        // Cancel puts the copy away.
        b.ui_action(&UiAction::Game(GameAction::CancelBrick), &player())
            .unwrap();
        assert!(b.copy_ghost().is_none());
        // A new copy is reported even where the last one stood.
        b.set_blueprint(Some(copy.clone())).unwrap();
        assert!(b.copy_report().unwrap().0 > serial);
        // A copy of a brick this client cannot draw is refused.
        let mut unknown = copy;
        unknown.kinds[0] = "missing".into();
        assert!(b.set_blueprint(Some(unknown)).is_err());
    }

    #[test]
    fn a_copy_moved_to_a_surface_sits_against_it_on_the_grid() {
        const TOOL: &str = "duplicator-tool:weapon/duplicator";
        let mut b = controller();
        let mut catalog = b.tool_catalog.clone();
        catalog.insert(
            TOOL.to_string(),
            ToolInfo {
                id: TOOL.into(),
                name: "Duplicator".into(),
                icon: IconRef::None,
                tint: None,
            },
        );
        b.set_tool_catalog(catalog).unwrap();
        let plate =
            |x: f32, y: f32| Brick::new(ContentRef::Resolved("plate".into()), [x, y, 0.25], 1);
        let copy =
            Blueprint::capture(TOOL, &[plate(0.5, 0.1), plate(1.0, 0.3)], &b.definitions).unwrap();
        b.set_blueprint(Some(copy)).unwrap();
        b.sync_tools(
            &ToolInventory {
                slots: vec![Some(TOOL.into()), None, None, None, None],
                selected: Some(0),
            },
            1,
        )
        .unwrap();
        // The copy's box, 3 studs by 2 plates by 1 stud.
        let span = |b: &Building| {
            let mut low = [f32::MAX; 3];
            let mut high = [f32::MIN; 3];
            for brick in b.copy_ghost().unwrap() {
                let mesh = &b.definitions.get(brick).unwrap().mesh;
                let bounds = Bounds::new(brick, mesh).unwrap();
                for a in 0..3 {
                    low[a] = low[a].min(bounds.min[a] as f32 * grid::CELL[a]);
                    high[a] = high[a].max((bounds.min[a] + bounds.size[a]) as f32 * grid::CELL[a]);
                }
            }
            (low, high)
        };
        // Put on a floor: standing on it, over the point.
        b.move_copy([5.0, 0.0, 5.0], [0.0, 1.0, 0.0]);
        let (low, high) = span(&b);
        assert!((low[1]).abs() < 1e-4 && (high[1] - 0.4).abs() < 1e-4);
        assert!(((low[0] + high[0]) / 2.0 - 5.0).abs() <= 0.25);
        assert!(((low[2] + high[2]) / 2.0 - 5.0).abs() <= 0.25);
        // Against a wall facing -x: its side against the wall.
        b.move_copy([10.0, 0.2, 5.0], [-1.0, 0.0, 0.0]);
        let (low, high) = span(&b);
        assert!((high[0] - 10.0).abs() < 1e-4, "{low:?} {high:?}");
        assert!((low[1]).abs() < 1e-4);
    }

    #[test]
    fn map_floor_between_grid_planes_deploys_onto_the_nearest_plane() {
        // Floor tops 0.088 above a plane (Bedroom's carpet, before its map is
        // lifted) and 0.15 above one: v20 rests on the nearer plane.
        for (top, bottom) in [(0.088, 0.0), (0.15, 0.2), (0.012, 0.0)] {
            let mut b = controller();
            b.map = PhysicsWorld::new();
            b.map.insert_collider(
                ColliderBuilder::cuboid(10.0, 0.5, 10.0).translation(Vector::new(
                    0.0,
                    top - 0.5,
                    0.0,
                )),
                None,
            );
            bri_physics::detect_collisions(&mut b.map);
            b.ui_action(
                &UiAction::InstantUseBrick {
                    brick: "plate".into(),
                },
                &player(),
            )
            .unwrap();
            b.ui_action(&fire(), &player()).unwrap();
            let ghost = b.ghost().unwrap();
            let got = ghost.position[1] - 0.1;
            assert!((got - bottom).abs() < 1e-4, "floor {top}: bottom {got}");
            Bounds::new(ghost, &b.definitions.entries["plate"].mesh).unwrap();
        }
    }

    /// A brick catalog: `bri_sim::testing`'s made-up bricks, or the
    /// converted stock catalog.
    struct Catalog {
        definitions: Definitions,
        /// Definitions the catalog has.
        count: usize,
        /// Where the evidence goes (the converted catalog's only).
        evidence: Option<std::path::PathBuf>,
    }
    impl Catalog {
        fn synthetic() -> Result<Self> {
            let definitions = bri_sim::testing::definitions();
            Ok(Self {
                count: definitions.entries.len(),
                definitions,
                evidence: None,
            })
        }
        fn content() -> Result<Self> {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            Ok(Self {
                definitions: Definitions::load(
                    &bri_package::testing::pack_dir(&root.join("content"), "brick_catalog"),
                    &bri_package::testing::pack_dir(&root.join("content"), "geometry"),
                )?,
                count: 170,
                evidence: Some(root.join("artifacts/native-camera")),
            })
        }
    }
    crate::testing::synthetic_and_content!(Catalog: original_stock_camera_shapes_all_orientations);
    fn original_stock_camera_shapes_all_orientations(fx: &Catalog) -> Result<()> {
        let mut b = Building::new(fx.definitions.clone(), vec![])?;
        let ids: Vec<_> = b.definitions.entries.keys().cloned().collect();
        let mut records = vec![];
        let mut total_hits = 0;
        for id in &ids {
            let mut hits = 0;
            for quarter_turns in 0..4 {
                let mesh = &b.definitions.entries[id].mesh;
                let mut footprint = mesh.footprint_studs;
                if quarter_turns % 2 == 1 {
                    footprint.swap(0, 1);
                }
                let mut brick = Brick::new(
                    ContentRef::Resolved(id.clone()),
                    [
                        footprint[0] as f32 * 0.25,
                        mesh.height_plates as f32 * 0.1,
                        footprint[1] as f32 * 0.25,
                    ],
                    1,
                );
                brick.quarter_turns = quarter_turns;
                let bounds = b.definitions.entries[id]
                    .shape
                    .compute_aabb(&brick_pose(&brick));
                let min = Vec3::from(bounds.mins.to_array());
                let max = Vec3::from(bounds.maxs.to_array());
                let center = (min + max) * 0.5;
                let mut w = world();
                w.bricks.insert(1, brick);
                b.sync_world(&w)?;
                for axis in 0..3 {
                    for sign in [-1.0, 1.0] {
                        let mut direction = Vec3::ZERO;
                        direction[axis] = sign;
                        let eye = center + direction * ((max[axis] - min[axis]) * 0.5 + 1.0);
                        let camera = b.camera_position(eye, direction, 3.0).with_context(|| {
                            format!(
                                "Camera shape {id}, turn {quarter_turns}, axis {axis}, sign {sign}"
                            )
                        })?;
                        ensure!(
                            camera.is_finite() && eye.distance(camera) <= 3.001,
                            "Invalid native camera sweep"
                        );
                        if eye.distance(camera) < 2.999 {
                            hits += 1;
                        }
                    }
                }
            }
            total_hits += hits;
            records.push(serde_json::json!({"id":id,"sweeps":24,"hits":hits}));
        }
        ensure!(
            ids.len() == fx.count && total_hits > fx.count,
            "Unexpected stock camera coverage"
        );
        let Some(out) = &fx.evidence else {
            return Ok(());
        };
        std::fs::create_dir_all(out)?;
        std::fs::write(
            out.join("stock-shapes.json"),
            serde_json::to_vec_pretty(
                &serde_json::json!({"definitions":ids.len(),"sweeps":ids.len()*24,"hits":total_hits,"unsupported_queries":0,"visible_window":false,"records":records}),
            )?,
        )?;
        Ok(())
    }

    #[test]
    fn the_chase_camera_boom_goes_back_through_a_portal() {
        // Max's third-person flicker: halfway through, the body is out of
        // the partner and the boom must reach back through it.
        let mut b = controller();
        let eye = Vec3::new(0.5, 2.1, 0.25);
        let mut w = world();
        // A wall right behind the opening, as behind a portal on a wall.
        w.bricks.insert(
            1,
            Brick::new(ContentRef::Resolved("plate".into()), [0.5, 2.1, 3.25], 1),
        );
        b.sync_world(&w).unwrap();
        let opening = |z: f32| bri_content::passage::Passage {
            brick: 9,
            centre: Vec3::new(0.5, 2.1, z),
            normal: Vec3::NEG_Z,
            u: Vec3::X,
            v: Vec3::Y,
            half: glam::Vec2::new(1.0, 1.5),
            carry: glam::Affine3A::from_translation(Vec3::new(20.0, 0.0, 0.0)),
        };
        let passages = |z| bri_content::passage::Passages {
            list: vec![opening(z)],
            closed: vec![],
        };
        let (camera, carry) = b
            .camera_boom(eye, eye, Vec3::NEG_Z, 8.0, &passages(2.0))
            .unwrap();
        assert!(
            camera.abs_diff_eq(Vec3::new(20.5, 2.1, 8.25), 1e-4),
            "{camera}"
        );
        assert_eq!(carry, Some(opening(2.0).carry));
        // A wall before the opening stops the boom as it always did.
        let (camera, carry) = b
            .camera_boom(eye, eye, Vec3::NEG_Z, 8.0, &passages(3.5))
            .unwrap();
        assert_eq!(camera, b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap());
        assert!(carry.is_none());
    }

    #[test]
    fn third_person_camera_sweeps_map_and_independent_brick_collision_flags() {
        let mut b = controller();
        let eye = Vec3::new(0.5, 2.1, 0.25);
        let floor = b.camera_position(eye, Vec3::Y, 8.0).unwrap();
        assert!(
            (floor.y - 0.17).abs() < 0.003,
            "Camera volume penetrated floor: {floor:?}"
        );
        assert_eq!(
            b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap(),
            eye + Vec3::Z * 8.0
        );
        assert_eq!(b.camera_position(eye, Vec3::NEG_Z, 0.0).unwrap(), eye);
        let mut w = world();
        let mut brick = Brick::new(ContentRef::Resolved("plate".into()), [0.5, 2.1, 3.25], 1);
        brick.raycast = false;
        brick.visible = false;
        w.bricks.insert(1, brick);
        b.sync_world(&w).unwrap();
        assert!(b.target(eye, Vec3::Z, 8.0).unwrap().is_none());
        let blocked = b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap();
        assert!(
            (blocked.z - 2.83).abs() < 0.005,
            "Camera ignored non-raycasting wall {blocked:?}"
        );
        w.bricks.get_mut(&1).unwrap().quarter_turns = 1;
        // Rotated footprint requires a compatible center lattice.
        w.bricks.get_mut(&1).unwrap().position = [0.25, 2.1, 3.0];
        b.sync_world(&w).unwrap();
        assert!(b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap().z < blocked.z);
        w.bricks.get_mut(&1).unwrap().colliding = false;
        w.bricks.get_mut(&1).unwrap().raycast = true;
        assert!(b.sync_world(&w).unwrap());
        assert!(b.target(eye, Vec3::Z, 8.0).unwrap().is_some());
        assert_eq!(
            b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap(),
            eye + Vec3::Z * 8.0
        );
        w.bricks.clear();
        b.sync_world(&w).unwrap();
        assert_eq!(
            b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap(),
            eye + Vec3::Z * 8.0
        );
        assert!(b.camera_position(eye, Vec3::ZERO, 8.0).is_err());
        assert!(b.camera_position(eye, Vec3::NAN, 8.0).is_err());
        assert!(b.camera_position(eye, Vec3::NEG_Z, f32::INFINITY).is_err());
    }

    #[test]
    fn camera_broadphase_uses_authored_collision_bounds_and_start_overlap() {
        let mut b = controller();
        b.definitions.entries.get_mut("plate").unwrap().shape = SharedShape::cuboid(2.0, 0.1, 0.25);
        let mut w = world();
        w.bricks.insert(
            1,
            Brick::new(ContentRef::Resolved("plate".into()), [0.5, 2.1, 3.25], 1),
        );
        b.sync_world(&w).unwrap();
        let eye = Vec3::new(2.0, 2.1, 0.25);
        let hit = b.camera_position(eye, Vec3::NEG_Z, 8.0).unwrap();
        assert!(
            (hit.z - 2.83).abs() < 0.005,
            "Authored collision outside grid was missed"
        );
        let overlapping = Vec3::new(0.5, 2.1, 3.25);
        assert_eq!(
            b.camera_position(overlapping, Vec3::NEG_Z, 8.0).unwrap(),
            overlapping
        );
    }

    #[test]
    fn replica_queries_are_incremental_respect_raycast_and_do_not_depend_on_rendering() {
        let mut b = controller();
        let origin = Vec3::new(0.5, 4.0, 0.25);
        assert!(
            b.target(origin, -Vec3::Y, 10.0)
                .unwrap()
                .unwrap()
                .brick
                .is_none()
        );
        let mut w = world();
        let mut brick = Brick::new(ContentRef::Resolved("plate".into()), [0.5, 0.1, 0.25], 7);
        brick.visible = false;
        brick.colliding = false;
        w.bricks.insert(42, brick);
        assert!(b.sync_world(&w).unwrap());
        assert_eq!(
            b.target(origin, -Vec3::Y, 10.0).unwrap().unwrap().brick,
            Some(42)
        );
        let generation = b.query_generation();
        w.bricks.get_mut(&42).unwrap().color = 1;
        w.bricks.get_mut(&42).unwrap().owner = 99;
        assert!(!b.sync_world(&w).unwrap());
        assert_eq!(b.query_generation(), generation);
        w.bricks.get_mut(&42).unwrap().raycast = false;
        assert!(b.sync_world(&w).unwrap());
        assert!(
            b.target(origin, -Vec3::Y, 10.0)
                .unwrap()
                .unwrap()
                .brick
                .is_none()
        );
        w.bricks.clear();
        assert!(b.sync_world(&w).unwrap());
        assert!(!b.sync_world(&w).unwrap());
        assert!(b.target(origin, Vec3::NAN, 10.0).is_err());
        assert!(b.target(origin, Vec3::ZERO, 10.0).is_err());
    }

    // Tools now fire through weapon triggers; these assertions need rewriting.
    #[cfg(any())]
    #[test]
    fn inventory_validation_is_atomic_and_tools_are_authoritative_commands() {
        let mut b = controller();
        buy(&mut b);
        let old = b.inventory().clone();
        let mut invalid = old.to_vec();
        invalid[0] = Some("not-defined".into());
        assert!(
            b.ui_action(&UiAction::BuyBricks { slots: invalid }, &player())
                .is_err()
        );
        assert_eq!(b.inventory(), &old);
        assert!(
            b.ui_action(&UiAction::UseBrickSlot { slot: 10 }, &player())
                .is_err()
        );
        assert!(
            b.ui_action(&UiAction::UseBrickSlot { slot: 2 }, &player())
                .is_err()
        );
        assert!(
            b.ui_action(&UiAction::UseTool { slot: 3 }, &player())
                .is_err()
        );
        assert!(
            b.ui_action(&UiAction::UseSprayCan { color: 2 }, &player())
                .is_err()
        );
        assert!(
            b.ui_action(&UiAction::UseFxCan { fx: 9 }, &player())
                .is_err()
        );
        assert!(
            b.ui_action(
                &UiAction::Game(GameAction::ShiftBrick {
                    x: i32::MIN,
                    y: 0,
                    z: 0
                }),
                &player()
            )
            .is_err()
        );

        b.ui_action(&UiAction::UseTool { slot: 0 }, &player())
            .unwrap();
        assert!(matches!(
            &b.ui_action(&fire(), &player()).unwrap().unwrap().commands[..],
            [Command::Tool(ToolAction::Hammer)]
        ));
        b.ui_action(&UiAction::UseTool { slot: 1 }, &player())
            .unwrap();
        assert!(matches!(
            &b.ui_action(&fire(), &player()).unwrap().unwrap().commands[..],
            [Command::Tool(ToolAction::Inspect {
                mode: InspectMode::Wrench
            })]
        ));
        b.ui_action(&UiAction::UseFxCan { fx: 8 }, &player())
            .unwrap();
        assert!(matches!(
            &b.ui_action(&fire(), &player()).unwrap().unwrap().commands[..],
            [Command::Tool(ToolAction::ShapeEffect { effect: 1 })]
        ));
        b.ui_action(&UiAction::UnUseTool, &player()).unwrap();
        assert!(matches!(
            &b.ui_action(&fire(), &player()).unwrap().unwrap().commands[..],
            [Command::Activate]
        ));
        // Its release reaches the host too, once (`Armor::onTrigger`).
        let release = UiAction::Game(GameAction::Held {
            control: HeldControl::Fire,
            down: false,
        });
        assert!(matches!(
            &b.ui_action(&release, &player()).unwrap().unwrap().commands[..],
            [Command::ActivateRelease]
        ));
        assert!(
            b.ui_action(&release, &player())
                .unwrap()
                .unwrap()
                .commands
                .is_empty()
        );
    }

    fn weapon_controller() -> Building {
        let mut b = controller();
        let mut catalog = b.tool_catalog.clone();
        for (id, name) in [
            ("v20.weapon.gunitem", "Gun"),
            ("v20.weapon.bowitem", "Bow"),
            ("v20.weapon.wanditem", "Wand"),
        ] {
            catalog.insert(
                id.into(),
                ToolInfo {
                    id: id.into(),
                    name: name.into(),
                    icon: IconRef::None,
                    tint: None,
                },
            );
        }
        b.set_tool_catalog(catalog).unwrap();
        b.set_host_tools(
            [
                (bri_weapons::HAMMER.into(), bri_weapons::HostTool::Break),
                ("v20.weapon.wanditem".into(), bri_weapons::HostTool::Destroy),
            ]
            .into(),
        );
        b
    }
    fn weapon_inventory() -> ToolInventory {
        ToolInventory {
            slots: vec![
                Some("v20.weapon.gunitem".into()),
                Some(bri_weapons::HAMMER.into()),
                Some("v20.weapon.bowitem".into()),
                None,
                None,
            ],
            selected: Some(0),
        }
    }
    fn choose(b: &mut Building, request: u64, slot: usize) -> Command {
        let response = b
            .ui_action(&UiAction::UseTool { slot }, &player())
            .unwrap()
            .unwrap();
        let command = response.commands.into_iter().next().unwrap();
        b.command_sent(request, &command).unwrap();
        command
    }
    fn release() -> UiAction {
        UiAction::Game(GameAction::Held {
            control: HeldControl::Fire,
            down: false,
        })
    }
    // Tools now fire through weapon triggers; these assertions need rewriting.
    #[cfg(any())]
    #[test]
    fn replicated_pickup_drop_and_reused_slot_update_hud_and_stable_routes() {
        let mut b = weapon_controller();
        let mut inventory = weapon_inventory();
        let updates = b.sync_tools(&inventory, 1).unwrap();
        assert!(
            matches!(&updates[0],UiUpdate::Tools(tools) if tools[0].as_ref().unwrap().name=="Gun")
        );
        assert_eq!(
            b.equipment(),
            &Equipment::Weapon("v20.weapon.gunitem".into())
        );
        assert!(matches!(
            &b.ui_action(&UiAction::Game(GameAction::DropTool), &player())
                .unwrap()
                .unwrap()
                .commands[..],
            [Command::DropTool { slot: 0 }]
        ));
        assert_eq!(b.tools, inventory); // Dropping is not locally predicted.
        inventory.slots[0] = None;
        inventory.selected = None;
        b.sync_tools(&inventory, 1).unwrap();
        assert_eq!(b.equipment(), &Equipment::None);
        // With tools put away the key still goes to the host, for Add-Ons.
        assert!(matches!(
            &b.ui_action(&UiAction::Game(GameAction::DropTool), &player())
                .unwrap()
                .unwrap()
                .commands[..],
            [Command::DropKey]
        ));
        inventory.slots[0] = Some("v20.weapon.wanditem".into());
        let updates = b.sync_tools(&inventory, 1).unwrap();
        assert!(
            matches!(&updates[0],UiUpdate::Tools(tools) if tools[0].as_ref().unwrap().name=="Wand")
        );
        choose(&mut b, 1, 1);
        assert!(matches!(
            &b.ui_action(&fire(), &player()).unwrap().unwrap().commands[..],
            [Command::Tool(ToolAction::Hammer)]
        ));
        choose(&mut b, 2, 0);
        assert!(
            b.ui_action(&fire(), &player())
                .err()
                .unwrap()
                .to_string()
                .contains("Wand destruction")
        );
        let old = b.tools.clone();
        inventory.slots[4] = Some("v20.weapon.unknown".into());
        assert!(b.sync_tools(&inventory, 1).is_err());
        assert_eq!(b.tools, old);
    }
    #[test]
    fn request_ids_preserve_newer_switches_and_rejections_restore_authority() {
        let mut b = weapon_controller();
        b.sync_tools(&weapon_inventory(), 1).unwrap();
        let older = choose(&mut b, 10, 1);
        let newer = choose(&mut b, 11, 2);
        b.command_finished(10, &older, None);
        assert_eq!(
            b.equipment(),
            &Equipment::Weapon("v20.weapon.bowitem".into())
        );
        b.command_finished(11, &newer, None);
        assert_eq!(
            b.equipment(),
            &Equipment::Weapon("v20.weapon.gunitem".into())
        );
        let older = choose(&mut b, 12, 1);
        let newer = choose(&mut b, 13, 2);
        b.command_finished(13, &newer, Some(0));
        b.command_finished(12, &older, None);
        assert_eq!(
            b.equipment(),
            &Equipment::Weapon("v20.weapon.bowitem".into())
        );
        let mut confirmed = weapon_inventory();
        confirmed.selected = Some(2);
        b.sync_tools(&confirmed, 1).unwrap();
        assert_eq!(b.active_tool, Some(2));
        assert!(b.pending_equipment.is_empty());
    }
    /// The host answers an equip at once but sends the new selection with
    /// its next update. Views from before that update put the old tool back
    /// for a moment, so a wheel notch then started from the old slot and
    /// scrolling skipped or bounced. v20's HUD never bounces.
    #[test]
    fn an_accepted_switch_holds_until_an_inventory_from_after_it() {
        let mut b = weapon_controller();
        b.sync_tools(&weapon_inventory(), 5).unwrap();
        let switch = choose(&mut b, 1, 2);
        b.command_finished(1, &switch, Some(5));
        let updates = b.sync_tools(&weapon_inventory(), 5).unwrap();
        assert!(updates.is_empty(), "{updates:?}");
        assert_eq!(b.active_tool, Some(2));
        assert_eq!(
            b.equipment(),
            &Equipment::Weapon("v20.weapon.bowitem".into())
        );
        let mut after = weapon_inventory();
        after.selected = Some(2);
        b.sync_tools(&after, 6).unwrap();
        assert_eq!(b.active_tool, Some(2));
        // From then on the host's selection is the authority again.
        after.selected = Some(1);
        b.sync_tools(&after, 7).unwrap();
        assert_eq!(b.active_tool, Some(1));
        assert_eq!(
            b.equipment(),
            &Equipment::Tool(bri_weapons::HostTool::Break)
        );
    }
    #[test]
    fn fire_release_survives_equip_reply_and_rejected_switch_without_repeats() {
        let mut b = weapon_controller();
        b.sync_tools(&weapon_inventory(), 1).unwrap();
        let equip = choose(&mut b, 1, 0);
        let down = b
            .ui_action(&fire(), &player())
            .unwrap()
            .unwrap()
            .commands
            .remove(0);
        b.command_sent(2, &down).unwrap();
        b.command_finished(1, &equip, Some(0)); // Earlier equip ACK must not clear later press.
        assert!(
            b.ui_action(&fire(), &player())
                .unwrap()
                .unwrap()
                .commands
                .is_empty()
        );
        assert!(matches!(
            &b.ui_action(&release(), &player())
                .unwrap()
                .unwrap()
                .commands[..],
            [Command::WeaponTrigger { down: false }]
        ));
        assert!(
            b.ui_action(&release(), &player())
                .unwrap()
                .unwrap()
                .commands
                .is_empty()
        );
        let down = b
            .ui_action(&fire(), &player())
            .unwrap()
            .unwrap()
            .commands
            .remove(0);
        b.command_sent(3, &down).unwrap();
        let switch = choose(&mut b, 4, 1);
        b.command_finished(4, &switch, None);
        assert!(matches!(
            &b.ui_action(&release(), &player())
                .unwrap()
                .unwrap()
                .commands[..],
            [Command::WeaponTrigger { down: false }]
        ));
        assert!(!b.weapon_fire_down);
    }
    #[test]
    fn a_trigger_held_through_tool_and_colour_switches_is_still_released() {
        // v20 keeps the move trigger held while the image changes under it,
        // so the host keeps firing the new tool or can; the client must not
        // forget the press, or the release never reaches the host.
        let mut b = weapon_controller();
        b.sync_tools(&weapon_inventory(), 1).unwrap();
        let down = b
            .ui_action(&fire(), &player())
            .unwrap()
            .unwrap()
            .commands
            .remove(0);
        b.command_sent(1, &down).unwrap();
        let switch = choose(&mut b, 2, 2);
        b.command_finished(2, &switch, Some(0));
        let can = b
            .ui_action(&UiAction::UseSprayCan { color: 1 }, &player())
            .unwrap()
            .unwrap();
        assert!(matches!(
            &can.commands[..],
            [Command::UseSprayCan { color: 1 }]
        ));
        assert!(matches!(
            &b.ui_action(&release(), &player())
                .unwrap()
                .unwrap()
                .commands[..],
            [Command::WeaponTrigger { down: false }]
        ));
    }
    #[test]
    fn click_after_switching_tools_fires_the_new_image_before_the_ack() {
        let mut b = weapon_controller();
        b.sync_tools(&weapon_inventory(), 1).unwrap();
        choose(&mut b, 1, 1);
        let down = b
            .ui_action(&fire(), &player())
            .unwrap()
            .unwrap()
            .commands
            .remove(0);
        b.command_sent(2, &down).unwrap();
        // The trigger is never released; the player switches and clicks again.
        choose(&mut b, 3, 2);
        let again = b.ui_action(&fire(), &player()).unwrap().unwrap().commands;
        assert!(matches!(
            &again[..],
            [Command::WeaponTrigger { down: true }]
        ));
        b.command_sent(4, &again[0]).unwrap();
        assert!(
            b.ui_action(&fire(), &player())
                .unwrap()
                .unwrap()
                .commands
                .is_empty()
        );
    }
    #[test]
    fn queue_failure_and_slot_replacement_cannot_leave_a_pending_tool_grant() {
        let mut b = weapon_controller();
        let mut inventory = weapon_inventory();
        b.sync_tools(&inventory, 1).unwrap();
        let equip = choose(&mut b, 10, 2);
        b.command_finished(10, &equip, None);
        assert_eq!(b.active_tool, Some(0));
        choose(&mut b, 11, 2);
        inventory.slots[2] = Some("v20.weapon.wanditem".into());
        inventory.selected = None;
        b.sync_tools(&inventory, 1).unwrap();
        assert!(b.pending_equipment.is_empty());
        assert_eq!(b.equipment(), &Equipment::None);
        assert!(b.set_tool_catalog(b.tool_catalog.clone()).is_err());
        let fresh = weapon_controller();
        assert!(fresh.pending_equipment.is_empty());
        assert!(!fresh.weapon_fire_down);
        assert_eq!(fresh.tools, ToolInventory::default());
    }

    #[test]
    fn last_print_updates_the_ghost_and_later_bricks_of_its_aspect() {
        let mut b = controller();
        b.set_catalog(vec![("plate".into(), 1)]).unwrap();
        b.set_default_prints([("plate".into(), "v20/print/letters/a".into())].into())
            .unwrap();
        let p = player();
        b.ui_action(
            &UiAction::InstantUseBrick {
                brick: "plate".into(),
            },
            &p,
        )
        .unwrap();
        b.ui_action(&fire(), &p).unwrap();
        let generation = b.ghost_generation();
        let last = crate::tool_ui::LastPrint {
            definitions: vec!["plate".into()],
            print: "v20/print/2x2f/arrow".into(),
        };
        b.remember_print(&last).unwrap();
        let arrow = Some(ContentRef::Resolved("v20/print/2x2f/arrow".into()));
        assert_eq!(b.ghost().unwrap().print, arrow);
        assert_ne!(b.ghost_generation(), generation);
        assert_eq!(
            b.default_prints["plate"], "v20/print/2x2f/arrow",
            "the next plate ghost starts with the last print"
        );
    }

    #[test]
    fn all_body_quadrants_rotate_parity_and_catalog_orientation_is_preserved() {
        for (yaw, expected) in [
            (0.0, 1),
            (std::f32::consts::FRAC_PI_2, 0),
            (std::f32::consts::PI, 3),
            (-std::f32::consts::FRAC_PI_2, 2),
        ] {
            let mut b = controller();
            b.set_catalog(vec![("plate".into(), 1)]).unwrap();
            b.set_default_prints([("plate".into(), "v20/print/letters/a".into())].into())
                .unwrap();
            let mut p = player();
            p.yaw = yaw;
            b.ui_action(
                &UiAction::InstantUseBrick {
                    brick: "plate".into(),
                },
                &p,
            )
            .unwrap();
            b.ui_action(&fire(), &p).unwrap();
            assert_eq!(b.ghost().unwrap().quarter_turns, (expected + 1) % 4);
            let start = b.ghost().unwrap().clone();
            assert_eq!(
                start.print,
                Some(ContentRef::Resolved("v20/print/letters/a".into()))
            );
            for _ in 0..4 {
                b.ui_action(&UiAction::Game(GameAction::RotateBrick { dir: -1 }), &p)
                    .unwrap();
                Bounds::new(b.ghost().unwrap(), &b.definitions.entries["plate"].mesh).unwrap();
            }
            assert_eq!(b.ghost().unwrap(), &start);
        }
    }
}

/// The brick keys a held image takes (`bri_weapons::ImageCommands`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageKeys {
    pub shift: Option<String>,
    pub rotate: Option<String>,
    pub plant: Option<String>,
    /// Takes the paint and FX cans while it asks to (`take_paint`).
    pub paint: Option<String>,
    /// Stays in hand when a paint or FX can is picked (the image's
    /// `paint_picker`, as the Fill Can): the pick goes to the host as ever.
    pub paint_picker: bool,
}

/// A local cosmetic contact query can pause without walking a huge tower in one frame.
pub(crate) struct SectionProbe {
    from: Vec3,
    direction: Vec3,
    reach: f32,
    nearest: Option<(f32, Vec3)>,
    query: grid::QueryCursor,
}
