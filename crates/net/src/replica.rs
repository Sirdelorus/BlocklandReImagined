use crate::protocol::*;
use anyhow::{Result, ensure};
use bri_console::Clamp;
use bri_sim::session::MAX_PARTICIPANTS;
use bri_world::OwnerId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
/// Poses kept per player: over six seconds at the slowest remote rate.
pub const POSE_HISTORY: usize = 32;
/// Keep terminal controls and a geometry seed; tagged world state recovers
/// any section members a bounded presentation backlog cannot retain.
pub fn bound_presentation(cues: &mut Vec<bri_sim::presentation::Cue>) -> usize {
    let before = cues.len();
    let limit = bri_sim::presentation::MAX_CUES;
    let mut excess = before.saturating_sub(limit);
    if excess == 0 {
        return 0;
    }
    cues.retain(|cue| {
        if excess > 0 && cue.kind.section_generation().is_none() {
            excess -= 1;
            false
        } else {
            true
        }
    });
    if excess > 0 {
        let mut seeds = BTreeSet::new();
        cues.retain(|cue| {
            if cue.kind.is_section_member()
                && let Some(key) = cue.kind.section_generation()
                && !seeds.insert(key)
                && excess > 0
            {
                excess -= 1;
                false
            } else {
                true
            }
        });
    }
    if cues.len() > limit {
        cues.drain(..cues.len() - limit);
    }
    before - cues.len()
}
pub struct Replica {
    pub weapons: bri_sim::session::WeaponView,
    pub tools: BTreeMap<OwnerId, bri_sim::session::ToolInventory>,
    pub cue_cursor: u64,
    pub dropped_cues: u64,
    pub local_dropped_cues: u64,
    cues: Vec<bri_sim::presentation::Cue>,
    pub cursor: u64,
    pub tick: u64,
    pub world: PublicWorld,
    pub names: BTreeMap<OwnerId, String>,
    /// Players still loading ([`Checkpoint::loading`]).
    pub loading: BTreeMap<OwnerId, String>,
    pub avatars: BTreeMap<OwnerId, bri_content::avatar::Appearance>,
    pub chat: VecDeque<bri_sim::session::ChatLine>,
    pub poses: BTreeMap<OwnerId, Pose>,
    /// Each player's recent poses, oldest first. Persistent vectors: a copy
    /// for the UI costs a reference count, not the poses.
    history: BTreeMap<OwnerId, imbl::Vector<Pose>>,
    pub vitals: BTreeMap<OwnerId, bri_sim::session::Vitals>,
    pub minigames: Vec<bri_sim::session::MiniGameView>,
    pub vehicles: BTreeMap<u64, bri_sim::session::VehicleInfo>,
    pub vehicle_poses: BTreeMap<u64, bri_sim::session::VehiclePose>,
    /// Vehicles whose newest pose came as a [`crate::protocol::VehicleView`]:
    /// without the crew's prediction state, so not to predict from.
    pub viewed_vehicles: BTreeSet<u64>,
    /// Admin free cameras by owner, while their orbs stream.
    pub orbs: BTreeMap<OwnerId, Orb>,
    pub time_scale: f32,
    /// Scene nodes of smashed map shapes.
    pub broken_shapes: BTreeSet<u32>,
    /// The Tutorial's targets on the range.
    pub targets: Vec<bri_sim::tutorial::TargetView>,
    /// Add-On map light rules, oldest first.
    pub map_lights: Vec<bri_sim::session::MapLightRule>,
    /// Where each map mover (door) is in its motion, in map order.
    pub map_movers: Vec<bri_content::mover::MoverState>,
    /// The live environment over the map's own.
    pub environment: bri_content::atmosphere::Settings,
    /// The server settings the weapons pack's bindings read
    /// ([`bri_weapons::Pack::with_settings`]).
    pub weapon_settings: BTreeMap<String, String>,
    /// The host's player archetypes; poses name them by index.
    pub archetypes: std::sync::Arc<bri_sim::archetype::Archetypes>,
    /// The running Add-Ons' settings (fixed for the session).
    pub addon_settings: std::sync::Arc<Vec<bri_sim::session::AddOnSetting>>,
    pub addon_teams_shown_when: Option<bri_package::setting::ShownWhen>,
    /// The running Add-Ons' wrench event inputs, targets and outputs
    /// (fixed for the session).
    pub brick_events: std::sync::Arc<bri_events::Extension>,
    pub entities: BTreeMap<u64, bri_sim::session::EntityInfo>,
    pub package_state: bri_sim::session::PackageStateView,
    /// Whether the host runs voice chat (fixed for the session).
    pub voice_chat: bool,
    /// The players an admin has muted, by owner id; empty when the host does
    /// not run voice chat.
    pub voice_muted: BTreeSet<OwnerId>,
    /// Per-tick drop of falling projectiles, by definition.
    projectile_falls: BTreeMap<String, f32>,
    /// Add-On world shapes by key; an unchanged set keeps its pointer.
    pub world_shapes: BTreeMap<String, std::sync::Arc<Vec<bri_package_runtime::ops::WorldShape>>>,
}
/// `current` without players who left, with `changed` entries replaced.
fn merged<V: Clone>(
    current: &BTreeMap<OwnerId, V>,
    changed: &BTreeMap<OwnerId, V>,
    names: &BTreeMap<OwnerId, String>,
) -> BTreeMap<OwnerId, V> {
    let mut out: BTreeMap<_, _> = current
        .iter()
        .filter(|(id, _)| names.contains_key(id))
        .map(|(id, v)| (*id, v.clone()))
        .collect();
    out.extend(changed.iter().map(|(id, v)| (*id, v.clone())));
    out
}
fn validate_entities(entities: &[bri_sim::session::EntityInfo]) -> Result<()> {
    ensure!(entities.len() <= 1024, "Too many package entities");
    for e in entities {
        e.validate()?;
    }
    Ok(())
}
fn validate_map_movers(states: &[bri_content::mover::MoverState]) -> Result<()> {
    ensure!(
        states.len() <= bri_content::mover::MAX_MOVERS,
        "Too many map mover states"
    );
    ensure!(
        states.iter().all(|s| s.alpha.is_finite()
            && (0.0..=1.0).contains(&s.alpha)
            && s.rate.is_finite()
            && (0.0..=bri_content::mover::MAX_RATE).contains(&s.rate)
            && usize::from(s.from) < bri_content::mover::MAX_KEYS
            && usize::from(s.to) < bri_content::mover::MAX_KEYS),
        "Invalid map mover state"
    );
    Ok(())
}
fn validate_map_lights(rules: &[bri_sim::session::MapLightRule]) -> Result<()> {
    ensure!(
        rules.len() <= bri_sim::session::MAX_MAP_LIGHT_RULES,
        "Too many map light rules"
    );
    for rule in rules {
        rule.validate()?;
    }
    Ok(())
}
fn validate_world_shapes(
    sets: &BTreeMap<String, Vec<bri_package_runtime::ops::WorldShape>>,
) -> Result<()> {
    ensure!(
        sets.len() <= bri_sim::session::MAX_SHAPE_SETS,
        "Too many world shape sets"
    );
    for (key, shapes) in sets {
        bri_sim::session::check_world_shapes(key, shapes)?;
    }
    Ok(())
}
fn validate_broken_shapes(shapes: &BTreeSet<u32>) -> Result<()> {
    ensure!(shapes.len() <= 4096, "Invalid broken map shapes");
    Ok(())
}
/// The range holds a handful of targets; the schedule launches at most one
/// per 10 ms and each crosses in seconds.
fn validate_targets(targets: &[bri_sim::tutorial::TargetView]) -> Result<()> {
    ensure!(targets.len() <= 256, "Too many tutorial targets");
    let mut ids = BTreeSet::new();
    for target in targets {
        target.validate()?;
        ensure!(ids.insert(target.id), "Duplicate tutorial target");
    }
    Ok(())
}
fn validate_time_scale(scale: f32) -> Result<()> {
    ensure!((0.2..=2.0).contains(&scale), "Invalid time scale");
    Ok(())
}
fn validate_vehicles(vehicles: &[bri_sim::session::VehicleInfo]) -> Result<()> {
    ensure!(
        vehicles.len() <= 1024
            && vehicles.iter().all(|v| v.id > 0
                && !v.definition.is_empty()
                && v.definition.len() <= 128
                && v.occupants.len() <= 16
                && (0.2..=5.0).contains(&v.scale)),
        "Invalid vehicle listing"
    );
    Ok(())
}
fn validate_vehicle_pose(pose: &bri_sim::session::VehiclePose) -> Result<()> {
    ensure!(
        pose.id > 0
            && pose.passage_frame.valid()
            && pose
                .position
                .iter()
                .chain(&pose.rotation)
                .chain(&pose.velocity)
                .chain(&pose.turret_aim)
                .chain(&pose.wheel_suspension)
                .chain(&pose.wheel_rotation)
                .chain(&pose.angular_velocity)
                .chain(&pose.mouse_steering)
                .all(|v| v.is_finite())
            && pose.steering.is_finite()
            && pose.wheel_suspension.len() <= 16
            && pose.wheel_rotation.len() <= 16
            && pose.wheel_tire.len() <= 16
            && pose.wheel_tire.iter().all(|t| t.is_finite())
            && pose.actor.as_ref().is_none_or(|a| {
                a.feet.iter().chain(&a.velocity).all(|v| v.is_finite())
                    && a.yaw.is_finite()
                    && a.pitch.is_finite()
            }),
        "Invalid vehicle pose"
    );
    Ok(())
}
fn validate_roster(
    names: &BTreeMap<OwnerId, String>,
    loading: &BTreeMap<OwnerId, String>,
) -> Result<()> {
    ensure!(
        names.len() + loading.len() <= MAX_PARTICIPANTS
            && loading.keys().all(|id| !names.contains_key(id)),
        "Invalid participant roster"
    );
    Ok(())
}
fn validate_vitals(
    vitals: &BTreeMap<OwnerId, bri_sim::session::Vitals>,
    names: &BTreeMap<OwnerId, String>,
    archetypes: &bri_sim::archetype::Archetypes,
) -> Result<()> {
    ensure!(
        vitals.len() <= MAX_PARTICIPANTS
            && vitals.keys().all(|id| names.contains_key(id))
            && vitals.values().all(|v| v.health.is_finite()
                && (0.0..=archetypes.highest_max_health()).contains(&v.health)),
        "Invalid player vitals"
    );
    for ghost in vitals.values().filter_map(|v| v.ghost.as_ref()) {
        ghost.validate()?;
    }
    for path in vitals.values().filter_map(|v| v.camera_path.as_ref()) {
        path.validate()?;
    }
    for point in vitals.values().filter_map(|v| v.camera_point.as_ref()) {
        point.validate()?;
    }
    Ok(())
}
fn validate_minigames(games: &[bri_sim::session::MiniGameView]) -> Result<()> {
    ensure!(
        games.len() <= 64 && games.iter().all(|g| g.is_valid()),
        "Invalid minigame listing"
    );
    Ok(())
}
fn validate_weapon_settings(values: &BTreeMap<String, String>) -> Result<()> {
    ensure!(
        values.len() <= bri_sim::session::MAX_ADDON_SETTINGS
            && values.iter().all(|(k, v)| k.len() <= 128 && v.len() <= 256),
        "Invalid weapon settings"
    );
    Ok(())
}

fn validate_addon_settings(list: &[bri_sim::session::AddOnSetting]) -> Result<()> {
    ensure!(
        list.len() <= bri_sim::session::MAX_ADDON_SETTINGS,
        "Too many Add-On settings"
    );
    for s in list {
        s.validate().map_err(anyhow::Error::msg)?;
    }
    Ok(())
}
impl Replica {
    /// The vehicle and seat `owner` sits in, as last replicated.
    pub fn seat_of(&self, owner: OwnerId) -> Option<(u64, u8)> {
        self.vehicles.values().find_map(|v| {
            let seat = v.occupants.iter().position(|o| *o == Some(owner))?;
            Some((v.id, u8::try_from(seat).ok()?))
        })
    }
    pub fn new(checkpoint: Checkpoint) -> Result<Self> {
        ensure!(
            checkpoint.world.bricks.len() <= bri_world::MAX_BRICKS
                && !checkpoint.world.palette.is_empty()
                && checkpoint.world.palette.len() <= 256
                && checkpoint.names.len() <= MAX_PARTICIPANTS
                && checkpoint.loading.len() <= MAX_PARTICIPANTS
                && checkpoint.chat.len() <= 100,
            "Invalid checkpoint bounds"
        );
        for (id, b) in &checkpoint.world.bricks {
            ensure!(*id > 0, "Invalid brick identity");
            b.validate(checkpoint.world.palette.len())?;
        }
        validate_roster(&checkpoint.names, &checkpoint.loading)?;
        validate_avatars(&checkpoint.avatars, &checkpoint.names)?;
        validate_tools(&checkpoint.tools, &checkpoint.names)?;
        checkpoint.archetypes.validate()?;
        validate_vitals(
            &checkpoint.vitals,
            &checkpoint.names,
            &checkpoint.archetypes,
        )?;
        validate_minigames(&checkpoint.minigames)?;
        validate_addon_settings(&checkpoint.addon_settings)?;
        ensure!(
            checkpoint
                .addon_teams_shown_when
                .as_ref()
                .is_none_or(|w| { w.validate().is_ok() }),
            "Invalid Add-On team list rule"
        );
        // The wrench checks each input fully when it adds them.
        ensure!(
            checkpoint.brick_events.inputs.len() <= 128
                && checkpoint.brick_events.targets.len() <= 32
                && checkpoint.brick_events.outputs.len() <= 128,
            "Too many Add-On events"
        );
        validate_vehicles(&checkpoint.vehicles)?;
        validate_time_scale(checkpoint.time_scale)?;
        validate_broken_shapes(&checkpoint.broken_shapes)?;
        validate_targets(&checkpoint.targets)?;
        validate_map_lights(&checkpoint.map_lights)?;
        validate_map_movers(&checkpoint.map_movers)?;
        validate_world_shapes(&checkpoint.world_shapes)?;
        checkpoint.environment.validate()?;
        validate_weapon_settings(&checkpoint.weapon_settings)?;
        validate_entities(&checkpoint.entities)?;
        checkpoint.package_state.validate()?;
        for pose in &checkpoint.vehicle_poses {
            validate_vehicle_pose(pose)?;
        }
        checkpoint.weapons.validate(&checkpoint.names)?;
        ensure!(
            checkpoint.projectile_falls.len() <= 4096
                && checkpoint.projectile_falls.values().all(|f| f.is_finite()),
            "Invalid projectile falls"
        );
        // The host's movement controllers, compiled to predict with. One
        // that does not compile here leaves that body to the host's
        // corrections: playable, only less smooth.
        let mut archetypes = checkpoint.archetypes;
        for (id, why) in bri_sim::archetype::bind_controllers(&mut archetypes) {
            eprintln!("Not predicting {id}'s movement controller: {why:#}");
        }
        let mut out = Self {
            weapons: checkpoint.weapons,
            tools: checkpoint.tools,
            cue_cursor: checkpoint.cue_cursor,
            dropped_cues: checkpoint.dropped_cues,
            local_dropped_cues: 0,
            cues: Vec::new(),
            cursor: checkpoint.cursor,
            tick: checkpoint.tick,
            world: checkpoint.world,
            names: checkpoint.names,
            loading: checkpoint.loading,
            avatars: checkpoint.avatars,
            chat: checkpoint.chat.into(),
            poses: BTreeMap::new(),
            history: BTreeMap::new(),
            vitals: checkpoint.vitals,
            minigames: checkpoint.minigames,
            vehicles: checkpoint.vehicles.into_iter().map(|v| (v.id, v)).collect(),
            vehicle_poses: checkpoint
                .vehicle_poses
                .into_iter()
                .map(|p| (p.id, p))
                .collect(),
            viewed_vehicles: BTreeSet::new(),
            orbs: BTreeMap::new(),
            time_scale: checkpoint.time_scale,
            broken_shapes: checkpoint.broken_shapes,
            targets: checkpoint.targets,
            map_lights: checkpoint.map_lights,
            map_movers: checkpoint.map_movers,
            environment: checkpoint.environment,
            weapon_settings: checkpoint.weapon_settings,
            archetypes: archetypes.into(),
            addon_settings: checkpoint.addon_settings.into(),
            addon_teams_shown_when: checkpoint.addon_teams_shown_when,
            brick_events: checkpoint.brick_events.into(),
            entities: checkpoint.entities.into_iter().map(|e| (e.id, e)).collect(),
            package_state: checkpoint.package_state,
            voice_chat: checkpoint.voice_chat,
            voice_muted: checkpoint.voice_muted.iter().copied().collect(),
            projectile_falls: checkpoint.projectile_falls,
            world_shapes: checkpoint
                .world_shapes
                .into_iter()
                .map(|(k, s)| (k, std::sync::Arc::new(s)))
                .collect(),
        };
        for pose in checkpoint.poses {
            out.pose(pose)?;
        }
        Ok(out)
    }
    pub fn update(&mut self, delta: Delta) -> Result<()> {
        ensure!(
            delta.base == self.cursor
                && delta.cursor == self.cursor.checked_add(1).unwrap_or(0)
                && delta.tick >= self.tick,
            "Replication gap or reversed tick"
        );
        ensure!(
            delta.bricks.len() <= bri_world::MAX_BRICKS
                && delta.cues.len() <= bri_sim::presentation::MAX_CUES
                && delta.dropped_cues >= self.dropped_cues
                && delta
                    .names
                    .as_ref()
                    .is_none_or(|n| n.len() <= MAX_PARTICIPANTS)
                && delta
                    .loading
                    .as_ref()
                    .is_none_or(|n| n.len() <= MAX_PARTICIPANTS)
                && delta.chat.len() <= 100,
            "Invalid delta bounds"
        );
        let mut previous = 0;
        let mut expected = self.cue_cursor;
        let mut missing = 0u64;
        for cue in &delta.cues {
            cue.validate()?;
            ensure!(
                cue.id > previous && cue.tick <= delta.tick,
                "Reordered/future presentation cues"
            );
            previous = cue.id;
            if cue.id > expected {
                missing = missing.saturating_add(cue.id - expected - 1);
                expected = cue.id;
            }
        }
        ensure!(
            missing <= delta.dropped_cues - self.dropped_cues,
            "Unreported presentation gap"
        );
        for (id, b) in &delta.bricks {
            ensure!(*id > 0, "Invalid brick identity");
            if let Some(b) = b {
                b.validate(delta.palette.as_ref().unwrap_or(&self.world.palette).len())?;
            }
        }
        let names = delta.names.as_ref().unwrap_or(&self.names);
        validate_roster(names, delta.loading.as_ref().unwrap_or(&self.loading))?;
        let avatars = merged(&self.avatars, &delta.avatars, names);
        validate_avatars(&avatars, names)?;
        let tools = merged(&self.tools, &delta.tools, names);
        validate_tools(&tools, names)?;
        let vitals = merged(&self.vitals, &delta.vitals, names);
        validate_vitals(&vitals, names, &self.archetypes)?;
        // Projectiles fly to this update's tick, then take its corrections.
        let weapons = if delta.weapons.is_some() || !self.weapons.projectiles.is_empty() {
            let mut weapons = self.weapons.clone();
            weapons.images.retain(|id, _| names.contains_key(id));
            coast_projectiles(&mut weapons, &self.projectile_falls, delta.tick - self.tick);
            if let Some(changes) = &delta.weapons {
                changes.apply(&mut weapons)?;
            }
            weapons.validate(names)?;
            Some(weapons)
        } else {
            None
        };
        if let Some(games) = &delta.minigames {
            validate_minigames(games)?;
        }
        if let Some(vehicles) = &delta.vehicles {
            validate_vehicles(vehicles)?;
        }
        if let Some(scale) = delta.time_scale {
            validate_time_scale(scale)?;
        }
        if let Some(shapes) = &delta.broken_shapes {
            validate_broken_shapes(shapes)?;
        }
        if let Some(targets) = &delta.targets {
            validate_targets(targets)?;
        }
        if let Some(states) = &delta.map_movers {
            validate_map_movers(states)?;
        }
        if let Some(rules) = &delta.map_lights {
            validate_map_lights(rules)?;
        }
        validate_world_shapes(&delta.world_shapes)?;
        if let Some(environment) = &delta.environment {
            environment.validate()?;
        }
        if let Some(settings) = &delta.weapon_settings {
            validate_weapon_settings(settings)?;
        }
        // The host's tuned bodies, into a copy of the table: kept only if
        // every one fits.
        let archetypes = match &delta.archetypes {
            Some(tuned) => {
                let mut table = (*self.archetypes).clone();
                bri_sim::session::apply_tuned(&mut table, tuned.clone())?;
                table.validate()?;
                Some(std::sync::Arc::new(table))
            }
            None => None,
        };
        let entities = match &delta.entities {
            Some(changes) => {
                let mut entities = self.entities.clone();
                changes.apply(&mut entities)?;
                Some(entities)
            }
            None => None,
        };
        if let Some(palette) = &delta.palette {
            ensure!(
                palette.len() <= 256
                    && palette.starts_with(&self.world.palette)
                    && palette
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "Invalid append-only palette update"
            );
        }
        let removed = delta
            .bricks
            .iter()
            .filter(|(id, b)| b.is_none() && self.world.bricks.contains_key(*id))
            .count();
        let added = delta
            .bricks
            .iter()
            .filter(|(id, b)| b.is_some() && !self.world.bricks.contains_key(*id))
            .count();
        ensure!(
            self.world.bricks.len() - removed + added <= bri_world::MAX_BRICKS,
            "Replica brick budget exceeded"
        );
        if let Some(palette) = delta.palette {
            self.world.palette = palette;
        }
        for (id, b) in delta.bricks {
            if let Some(b) = b {
                self.world.bricks.insert(id, b);
            } else {
                self.world.bricks.remove(&id);
            }
        }
        if let Some(loading) = delta.loading {
            self.loading = loading;
        }
        if let Some(names) = delta.names {
            self.names = names;
            self.poses.retain(|id, _| self.names.contains_key(id));
            self.history.retain(|id, _| self.names.contains_key(id));
        }
        self.avatars = avatars;
        self.tools = tools;
        if let Some(weapons) = weapons {
            self.weapons = weapons;
        }
        self.vitals = vitals;
        if let Some(games) = delta.minigames {
            self.minigames = games;
        }
        if let Some(scale) = delta.time_scale {
            self.time_scale = scale;
        }
        if let Some(muted) = delta.voice_muted {
            self.voice_muted = muted;
        }
        if let Some(shapes) = delta.broken_shapes {
            self.broken_shapes = shapes;
        }
        if let Some(targets) = delta.targets {
            self.targets = targets;
        }
        if let Some(states) = delta.map_movers {
            self.map_movers = states;
        }
        if let Some(rules) = delta.map_lights {
            self.map_lights = rules;
        }
        if !delta.world_shapes.is_empty() {
            for (key, shapes) in delta.world_shapes {
                if shapes.is_empty() {
                    self.world_shapes.remove(&key);
                } else {
                    self.world_shapes.insert(key, std::sync::Arc::new(shapes));
                }
            }
            ensure!(
                self.world_shapes.len() <= bri_sim::session::MAX_SHAPE_SETS,
                "Too many world shape sets"
            );
        }
        if let Some(environment) = delta.environment {
            self.environment = environment;
        }
        if let Some(settings) = delta.weapon_settings {
            self.weapon_settings = settings;
        }
        if let Some(archetypes) = archetypes {
            self.archetypes = archetypes;
        }
        if let Some(entities) = entities {
            self.entities = entities;
        }
        if let Some(vehicles) = delta.vehicles {
            self.vehicles = vehicles.into_iter().map(|v| (v.id, v)).collect();
            self.vehicle_poses
                .retain(|id, _| self.vehicles.contains_key(id));
            self.viewed_vehicles
                .retain(|id| self.vehicles.contains_key(id));
        }
        self.vitals.retain(|id, _| self.names.contains_key(id));
        self.avatars.retain(|id, _| self.names.contains_key(id));
        for line in delta.chat {
            if self.chat.back().is_none_or(|p| p.id < line.id) {
                self.chat.push_back(line);
            }
        }
        while self.chat.len() > 100 {
            self.chat.pop_front();
        }
        self.cursor = delta.cursor;
        for cue in delta.cues {
            if cue.id > self.cue_cursor {
                self.cue_cursor = cue.id;
                self.cues.push(cue);
            }
        }
        self.local_dropped_cues = self
            .local_dropped_cues
            .saturating_add(bound_presentation(&mut self.cues) as u64);
        self.dropped_cues = delta.dropped_cues;
        self.tick = delta.tick;
        Ok(())
    }
    /// This client's view of package state, replacing the last one.
    pub fn package_state(&mut self, view: bri_sim::session::PackageStateView) -> Result<()> {
        view.validate()?;
        self.package_state = view;
        Ok(())
    }
    /// Newest-tick vehicle motion; older or unknown datagrams are ignored.
    pub fn vehicle_pose(&mut self, pose: bri_sim::session::VehiclePose) -> Result<()> {
        self.vehicle(pose, false)
    }
    /// A vehicle's pose as seen by a player not riding it.
    pub fn vehicle_view(&mut self, view: crate::protocol::VehicleView) -> Result<()> {
        self.vehicle(view.into_pose(), true)
    }
    fn vehicle(&mut self, pose: bri_sim::session::VehiclePose, viewed: bool) -> Result<()> {
        validate_vehicle_pose(&pose)?;
        if self
            .vehicle_poses
            .get(&pose.id)
            .is_none_or(|old| old.tick < pose.tick)
        {
            if viewed {
                self.viewed_vehicles.insert(pose.id);
            } else {
                self.viewed_vehicles.remove(&pose.id);
            }
            self.vehicle_poses.insert(pose.id, pose);
        }
        Ok(())
    }
    pub fn orb(&mut self, orb: Orb) -> Result<()> {
        ensure!(orb.eye.iter().all(|n| n.is_finite()), "Invalid camera orb");
        if self.names.contains_key(&orb.owner)
            && self
                .orbs
                .get(&orb.owner)
                .is_none_or(|old| old.tick < orb.tick)
        {
            self.orbs.insert(orb.owner, orb);
        }
        Ok(())
    }
    pub fn take_cues(&mut self) -> Vec<bri_sim::presentation::Cue> {
        std::mem::take(&mut self.cues)
    }
    pub fn pose(&mut self, pose: Pose) -> Result<()> {
        ensure!(
            pose.passage_frame.valid()
                && pose
                    .passage_vehicle
                    .is_none_or(|(id, frame)| id > 0 && frame.valid()),
            "Invalid passage frame"
        );
        let p = &pose.player;
        ensure!(
            p.owner > 0
                && p.feet
                    .iter()
                    .chain(p.velocity.iter())
                    .all(|n| n.is_finite())
                && p.yaw.is_finite()
                && p.pitch.is_finite()
                && p.head_yaw.is_finite()
                && p.jump.normal.iter().all(|n| n.is_finite())
                && p.scale.is_finite()
                && p.scale > 0.0
                && p.energy.is_finite()
                && self.archetypes.get(p.archetype).is_some(),
            "Invalid player pose"
        );
        if !self.names.contains_key(&p.owner)
            || self
                .poses
                .get(&p.owner)
                .is_some_and(|old| old.tick >= pose.tick)
        {
            return Ok(());
        }
        let history = self.history.entry(p.owner).or_default();
        history.push_back(pose.clone());
        while history.len() > POSE_HISTORY {
            history.pop_front();
        }
        self.poses.insert(p.owner, pose);
        Ok(())
    }
    /// Every player's recent poses, oldest first, including a resting pose
    /// sent just before the move that ended it: what remote players are
    /// interpolated from.
    pub fn pose_history(&self) -> &BTreeMap<OwnerId, imbl::Vector<Pose>> {
        &self.history
    }
    /// Render remote players behind the latest server tick; never extrapolate
    /// unbounded motion during a network stall. Local prediction is separate.
    pub fn interpolated(&self, owner: OwnerId, tick: f64) -> Option<bri_sim::player::PlayerState> {
        let history = self.history.get(&owner)?;
        let last = history.back()?;
        let first = history.front()?;
        if tick <= first.tick as f64 {
            return Some(first.player.clone());
        }
        for (a, b) in history.iter().zip(history.iter().skip(1)) {
            if tick <= b.tick as f64 {
                let blend =
                    ((tick - a.tick as f64) / (b.tick - a.tick) as f64).clamped(0.0, 1.0) as f32;
                let mut out = b.player.clone();
                for i in 0..3 {
                    out.feet[i] = a.player.feet[i] + (b.player.feet[i] - a.player.feet[i]) * blend;
                }
                let yaw = (b.player.yaw - a.player.yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                out.yaw = a.player.yaw + yaw * blend;
                out.pitch = a.player.pitch + (b.player.pitch - a.player.pitch) * blend;
                return Some(out);
            }
        }
        Some(last.player.clone())
    }
}

fn validate_avatars(
    avatars: &BTreeMap<OwnerId, bri_content::avatar::Appearance>,
    names: &BTreeMap<OwnerId, String>,
) -> Result<()> {
    ensure!(
        avatars.len() <= MAX_PARTICIPANTS && avatars.keys().all(|id| names.contains_key(id)),
        "Invalid replicated avatar owners"
    );
    for appearance in avatars.values() {
        appearance.validate_bounds()?;
    }
    Ok(())
}

fn validate_tools(
    tools: &BTreeMap<OwnerId, bri_sim::session::ToolInventory>,
    names: &BTreeMap<OwnerId, String>,
) -> Result<()> {
    ensure!(
        tools.len() <= MAX_PARTICIPANTS && tools.keys().eq(names.keys()),
        "Invalid replicated inventory owners"
    );
    for inventory in tools.values() {
        inventory.validate()?;
    }
    Ok(())
}
