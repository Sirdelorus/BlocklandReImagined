//! Package-defined gameplay inside the session.
//!
//! The session knows nothing about what a package's game is. It offers the
//! seams in `bri-package-runtime` and applies what package scripts ask for:
//!
//! - **commands** clients send by name, checked against the declaring
//!   package's behaviour (arguments, cooldown, administrator-only);
//! - **state** per durable player and per server, committed only when a
//!   script call succeeds, replicated when public and saved by the host;
//! - **entities** with character bodies, driven by the package's think
//!   function, drawn by clients from a package model id;
//! - a **chunked world** whose chunks the package generates around players;
//!   the engine inserts, streams and saves the edits (removed voxels);
//! - **operations**, each passing `ops::authorize` (the one capability gate)
//!   and then an ownership check here, carried out by their `Perform` impls
//!   (`perform/`, one file per capability module).
use super::*;
use bri_package_runtime::ops;
use bri_package_runtime::{
    Catalog, Diagnostic, Dynamic, PlayerKey, Store,
    content::{ArgType, ChunkWorld, Visible},
    ops::{ObjectRef, Op, authorize},
    script::{self, Budget, Call, EntityView, PlayerView, Runtime, Snapshot},
    state::{self, Namespace},
};
use bri_world::MAX_BRICKS;
use std::sync::Arc;

mod addon_events;
pub(in crate::session) mod bot_objectives;
mod brick_events;
mod brick_fields;
mod brick_hooks;
mod chat_hooks;
mod contacts;
pub(in crate::session) use brick_events::Follower;
pub(in crate::session) use chat_hooks::{ChatAnswer, DeathLine};
mod game_hooks;
mod host_data;
pub(super) mod perform;
pub(in crate::session) use game_hooks::Answer;
pub use host_data::{AddOnData, MemoryAddOnData};
mod climb_hooks;
pub(super) mod copy_hooks;
mod item_hooks;
mod object_hooks;
mod panels;
mod vehicle_hooks;
mod volume_hooks;
pub use panels::{PanelCommand, PanelShown};
mod reports;
mod saved_games;
mod settings;
mod state_defaults;
pub(in crate::session) use settings::Editor;
pub use settings::{AddOnSetting, MAX_ADDON_SETTINGS, SettingEdit, TeamEdit};

pub(super) use item_hooks::Pickup;

/// Collider tag kind for package entities (players are 1, vehicles 2).
pub const ENTITY_TAG: u128 = 3 << 64;
/// Chunks generated per tick while players explore.
const CHUNKS_PER_TICK: usize = 1;
/// Package diagnostics kept for `package_diagnostics`.
const MAX_DIAGNOSTICS: usize = 256;
/// Most bricks one explosion destroys.
const MAX_BLAST_BRICKS: usize = 256;
/// Entities below this height fell out of the world.
const KILL_Y: f32 = -64.0;

/// A client's request to run a package command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageCommand {
    /// The package whose command this is. Empty for a command typed in chat,
    /// which the host resolves to the one package declaring it.
    pub package: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<PackageArg>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PackageArg {
    Int(i64),
    Float(f64),
    String(String),
    Bool(bool),
}
impl PackageArg {
    fn matches(&self, expected: ArgType) -> bool {
        matches!(
            (self, expected),
            (Self::Int(_), ArgType::Int)
                | (Self::Float(_), ArgType::Float)
                | (Self::String(_), ArgType::String)
                | (Self::Bool(_), ArgType::Bool)
        )
    }
    fn dynamic(&self) -> Dynamic {
        match self {
            Self::Int(v) => Dynamic::from_int(*v),
            Self::Float(v) => Dynamic::from_float(*v),
            Self::String(v) => v.clone().into(),
            Self::Bool(v) => (*v).into(),
        }
    }
}

/// A package entity as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityInfo {
    pub id: u64,
    pub kind: String,
    /// Model id the client draws (`namespace:model/name`).
    pub model: String,
    pub position: [f32; 3],
    pub yaw: f32,
    /// Size relative to a player: its kind's `scale`, which clients apply
    /// to the model too.
    pub scale: f32,
    pub label: String,
}
impl EntityInfo {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.kind.len() <= 128
                && self.model.len() <= 128
                && self.label.len() <= 32
                && self.position.iter().all(|v| v.is_finite())
                && self.yaw.is_finite()
                && self.scale.is_finite()
                && (0.2..=4.0).contains(&self.scale),
            "Invalid package entity"
        );
        Ok(())
    }
}
/// Public package state as clients see it: per package, server-wide keys
/// and per connected player keys.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackageStateView {
    pub packages: BTreeMap<String, NamespaceView>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NamespaceView {
    pub global: BTreeMap<String, serde_json::Value>,
    pub players: BTreeMap<OwnerId, BTreeMap<String, serde_json::Value>>,
}
impl PackageStateView {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.packages.len() <= 256, "Too many package namespaces");
        for ns in self.packages.values() {
            ensure!(
                ns.players.len() <= MAX_PARTICIPANTS && ns.global.len() <= 256,
                "Oversized package state"
            );
            for v in ns
                .global
                .values()
                .chain(ns.players.values().flat_map(|m| m.values()))
            {
                bri_package_runtime::state::check_value(v)?;
            }
        }
        Ok(())
    }
    /// A bound value: `package:player/key` for `viewer`, or `package:global/key`.
    pub fn get(
        &self,
        binding: &bri_package_runtime::content::Binding,
        viewer: OwnerId,
    ) -> Option<&serde_json::Value> {
        use bri_package_runtime::content::Scope;
        let ns = self.packages.get(&binding.package)?;
        match binding.scope {
            Scope::Player => ns.players.get(&viewer)?.get(&binding.key),
            Scope::Global => ns.global.get(&binding.key),
            Scope::Players => None,
        }
    }
    /// Every player's value of a `package:players/key` binding, by player.
    pub fn rows(
        &self,
        binding: &bri_package_runtime::content::Binding,
    ) -> Vec<(OwnerId, &serde_json::Value)> {
        self.packages
            .get(&binding.package)
            .map(|ns| {
                ns.players
                    .iter()
                    .filter_map(|(owner, values)| Some((*owner, values.get(&binding.key)?)))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// What a host saves to resume a package world: durable package state and
/// the generated world's seed and edits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackageSave {
    pub schema_version: u32,
    pub store: Store,
    pub world: Option<WorldSave>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSave {
    pub provider: String,
    pub seed: i64,
    /// Voxels removed from their generated chunks.
    pub removed: BTreeSet<[i64; 3]>,
    /// Voxels placed since (`place_voxel`), by material id.
    #[serde(default)]
    pub added: BTreeMap<String, Vec<[i64; 3]>>,
}
pub const PACKAGE_SAVE_SCHEMA: u32 = 1;
impl PackageSave {
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= 256 * 1024 * 1024,
            "Package save is too large"
        );
        let save: Self = serde_json::from_slice(bytes).context("Package save is damaged")?;
        ensure!(
            save.schema_version == PACKAGE_SAVE_SCHEMA,
            "Unsupported package save schema"
        );
        ensure!(
            save.world.as_ref().is_none_or(|w| {
                w.removed.len() <= MAX_BRICKS * 4
                    && w.added.values().map(Vec::len).sum::<usize>() <= MAX_BRICKS
            }),
            "Oversized world edits"
        );
        // Saved values meet the same limits as values a script can commit.
        for ns in save.store.namespaces.values() {
            for value in ns
                .global
                .values()
                .chain(ns.players.values().flat_map(|m| m.values()))
            {
                bri_package_runtime::state::check_value(value)
                    .map_err(|e| anyhow::anyhow!("Package save is damaged: {e}"))?;
            }
        }
        Ok(save)
    }
}

pub(super) struct Entity {
    kind: String,
    package: String,
    model: String,
    pub(super) body: Player,
    /// The kind's `scale`, for clients to draw its model at.
    scale: f32,
    health: f32,
    label: String,
    steer: (Vec3, bool),
    vars: BTreeMap<String, serde_json::Value>,
    think: String,
    interval: u64,
    speed: f32,
    next_think: u64,
    /// The latest move of the player driving this entity (`control`), in
    /// place of its think's steering until released.
    drive: Option<MoveInput>,
}

struct Voxel {
    position: [i64; 3],
    material: usize,
}
struct GeneratedWorld {
    provider: String,
    package: String,
    def: ChunkWorld,
    seed: i64,
    chunks: BTreeSet<(i64, i64)>,
    voxels: BTreeMap<BrickId, Voxel>,
    removed: BTreeSet<[i64; 3]>,
    /// Voxels placed by operations, with their material: generated with
    /// their chunk after the generator's own.
    added: BTreeMap<[i64; 3], usize>,
    /// Palette index of each material.
    colors: Vec<u8>,
}
impl GeneratedWorld {
    fn chunk_of(&self, position: Vec3) -> (i64, i64) {
        let size = self.def.chunk_size();
        (
            (position.x / size).floor() as i64,
            (position.z / size).floor() as i64,
        )
    }
    fn in_bounds(&self, chunk: (i64, i64)) -> bool {
        let r = i64::from(self.def.radius_chunks);
        chunk.0.abs() < r && chunk.1.abs() < r
    }
    fn center(&self, v: [i64; 3]) -> [f32; 3] {
        let s = self.def.voxel_size;
        v.map(|c| c as f32 * s + s * 0.5)
    }
    /// The world-owned brick drawing voxel `position` of `material`.
    fn brick(&self, position: [i64; 3], material: usize) -> Brick {
        let mut brick = Brick::new(
            ContentRef::Resolved(self.def.voxel_brick.clone()),
            self.center(position),
            0,
        );
        brick.color = self.colors[material];
        brick.look = self.def.materials[material].block.clone().map(|block| {
            Box::new(bri_world::BlockLook {
                block,
                state: String::new(),
            })
        });
        brick
    }
    fn chunk_of_voxel(&self, [x, _, z]: [i64; 3]) -> (i64, i64) {
        let n = i64::from(self.def.chunk_voxels);
        (x.div_euclid(n), z.div_euclid(n))
    }
    fn material(&self, id: &str) -> Option<usize> {
        self.def.materials.iter().position(|m| m.id == id)
    }
}

pub(super) struct PackageHost {
    pub(super) catalog: Arc<Catalog>,
    runtime: Runtime,
    pub(super) store: Store,
    world: Option<GeneratedWorld>,
    pub(super) entities: BTreeMap<u64, Entity>,
    next_entity: u64,
    /// Keyed by the durable player, so reconnecting does not reset a
    /// cooldown (stress campaign W3).
    cooldowns: BTreeMap<(PlayerKey, String, String), u64>,
    diagnostics: VecDeque<Diagnostic>,
    /// Problems noted since they were last told
    /// ([`Session::tell_package_problems`]), and since the host last took
    /// them ([`Session::take_package_problems`]).
    unheard: VecDeque<Diagnostic>,
    /// Operations a package asked for that the engine refused, as printed
    /// to the console: each distinct refusal once, so a rule that fails
    /// every tick does not fill the log.
    refusals_printed: std::collections::BTreeSet<String>,
    untaken: VecDeque<Diagnostic>,
    /// When each Add-On's problem (by package and code) was last told, by
    /// tick: a failing hook is told once a minute, not every tick.
    told: BTreeMap<(String, String), u64>,
    /// Deaths since the last tick, for `on_death` hooks: victim, killer.
    deaths: VecDeque<(OwnerId, Option<OwnerId>)>,
    /// Players whose items were set afresh since the last tick, for
    /// `on_loadout` hooks.
    loadouts: VecDeque<OwnerId>,
    /// Players who came to life since the last tick, for `on_spawn` hooks.
    spawns: VecDeque<OwnerId>,
    /// An `on_damage` hook is running: damage it causes is not filtered
    /// again, so a hook can never recurse.
    in_damage_hook: bool,
    /// Pending `on_projectile_hit` calls and what dropped items carry.
    item_hooks: item_hooks::ItemHooks,
    /// Pending `on_minigame` events and who stands in each zone.
    game_hooks: game_hooks::GameHooks,
    /// Which bodies touch, for `on_contact`.
    contacts: contacts::Contacts,
    /// Events Add-Ons sent each other (`emit`), for the next tick.
    addon_events: addon_events::AddOnEvents,
    /// What stood in the world last tick, for `on_object`.
    object_watch: object_hooks::ObjectWatch,
    /// Who stood in which map volume last tick, for `on_volume`.
    volume_watch: volume_hooks::VolumeWatch,
    /// The panel each player has open, and the Add-On that showed it.
    panels: BTreeMap<OwnerId, PanelShown>,
    /// What each Add-On keeps on the host ([`AddOnData`]), by package.
    host_data: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// Values rules keep on bricks (`set_brick_field`).
    brick_fields: brick_fields::BrickFields,
    brick_watch: brick_hooks::BrickWatch,
    /// Score reports to send and the columns games changed.
    reports: reports::Reports,
    /// Worn images a package keeps (`mount_image(..., #{ keep: true })`),
    /// by player and slot: the package that put each on.
    kept_worn: BTreeMap<(OwnerId, u8), String>,
    /// Every running Add-On's settings.
    pub(in crate::session) settings: settings::Registry,
    copy_hooks: copy_hooks::CopyHooks,
    /// Per-origin shares of the server's package capacity (stress campaign
    /// W1): no one package, or one player's commands, can take a pool
    /// every player needs.
    shares: Shares,
    /// Package state as [`state::stored_size`] counts it, kept within
    /// [`state::MAX_STATE_BYTES`] so any admitted state can be saved (W7).
    state_bytes: usize,
    /// `on_tick` hooks that are due but wait for their package's share.
    hooks_due: BTreeSet<String>,
    /// Hooks paused after failing, until the given tick.
    hooks_paused: BTreeMap<String, u64>,
    /// While the engine runs a tick's package work, every call shares one
    /// view of the world taken at its start, so a call costs what it does,
    /// not the size of the world (stress campaign W12).
    pub(super) view: Option<TickView>,
    /// Wall-clock time each package's script calls took since the host last
    /// took them (the performance overlay's per-Add-On script time).
    script_time: BTreeMap<String, std::time::Duration>,
}

pub(super) struct TickView {
    snapshot: Arc<Snapshot>,
    pub(super) vars: BTreeMap<String, Arc<script::EntityVars>>,
}

/// Script operations per tick the server gives package work it runs itself
/// (thinks, `on_tick`, generation), split evenly between packages with
/// scripts. About 8 ms of script time on a desktop (one 120 Hz tick); a
/// slow machine takes two or three times that, still under the six-tick
/// stall bound. A single call may run past it (a `Tick` or `Generate` call
/// has 400k operations); the package then repays the debt over later ticks.
const SERVER_WORK_PER_TICK: i64 = 200_000;
/// Most script operations one player's commands may use in a burst (one
/// full command), and what refills every second.
const PLAYER_COMMAND_BURST: i64 = 200_000;
const PLAYER_COMMAND_WORK: i64 = 400_000;
/// Bricks one package may place or destroy in a burst; refills every second.
const PACKAGE_WORLD_EDITS: i64 = 2048;
/// Chat lines (broadcasts and tells) per package and calling player in a
/// second, like player chat.
const PACKAGE_CHAT_LINES: i64 = 8;
/// The burst behind [`PACKAGE_CHAT_LINES`]: one action may say more at
/// once (a mini-game edit announces each changed setting), as long as the
/// lines a second stay within it.
const PACKAGE_CHAT_BURST: i64 = 32;
/// Chat lines a package tells the player whose own command it answers
/// (a help page, a list of saves), per package and player in a burst;
/// refills every second. Only that player reads them, and their command
/// rate bounds them.
const PACKAGE_REPLY_LINES: i64 = 64;
/// Prints and sounds per package in a burst; refills every second. A print
/// to everyone counts once.
const PACKAGE_CUES: i64 = 64;
/// Log lines and warnings per package in a burst (`log`, `warn`); refills
/// every second.
const PACKAGE_LOG_LINES: i64 = 64;
/// Projectiles per package in a burst (`fire`); refills every second.
const PACKAGE_SHOTS: i64 = 240;
/// Environment changes per package in a burst (`set_environment`); refills
/// every second. Each is sent to every player; a moving sun is a day cycle,
/// which costs nothing to keep turning.
const PACKAGE_ENVIRONMENT_CHANGES: i64 = 8;
/// The shooter a package's own `fire` names: nobody's shot, which hurts
/// any living player and credits no one.
pub(super) const PACKAGE_SHOOTER: u64 = u64::MAX;
/// Package entities on the server.
const MAX_ENTITIES: usize = 1024;
/// Entity slots kept free for every other package that declares entities.
const ENTITY_RESERVE: usize = 64;
/// A failing `on_tick` hook pauses this long, as a failing think does.
const FAILURE_PAUSE: u64 = 120;
const SECOND: u64 = 120;

/// A refilling allowance per origin. Levels are held scaled by `window` so
/// slow refills (8 lines per 120 ticks) are exact. A level may go into debt
/// by what one call actually used; the origin then waits until it is repaid.
struct Allowance<K: Ord> {
    capacity: i64,
    refill: i64,
    window: u64,
    levels: BTreeMap<K, (i64, u64)>,
}
impl<K: Ord + Clone> Allowance<K> {
    fn new(capacity: i64, refill: i64, window: u64) -> Self {
        Self {
            capacity,
            refill,
            window,
            levels: BTreeMap::new(),
        }
    }
    fn available(&mut self, key: &K, tick: u64) -> i64 {
        let window = self.window as i64;
        let full = self.capacity * window;
        let Some((level, at)) = self.levels.get_mut(key) else {
            return self.capacity;
        };
        let elapsed = tick.saturating_sub(*at).min(self.window * 1024) as i64;
        *level = level
            .saturating_add(self.refill.saturating_mul(elapsed))
            .min(full);
        *at = tick;
        level.div_euclid(window)
    }
    /// [`Self::available`] without recording the refill: for a check that
    /// must change nothing.
    fn peek(&self, key: &K, tick: u64) -> i64 {
        let window = self.window as i64;
        let Some((level, at)) = self.levels.get(key) else {
            return self.capacity;
        };
        let elapsed = tick.saturating_sub(*at).min(self.window * 1024) as i64;
        level
            .saturating_add(self.refill.saturating_mul(elapsed))
            .min(self.capacity * window)
            .div_euclid(window)
    }
    fn spend(&mut self, key: &K, tick: u64, amount: i64) {
        self.available(key, tick);
        let window = self.window as i64;
        let full = self.capacity * window;
        let entry = self.levels.entry(key.clone()).or_insert((full, tick));
        entry.0 = entry.0.saturating_sub(amount.saturating_mul(window));
        if self.levels.len() > 4096 {
            // Origins back at full carry no information.
            let (refill, window) = (self.refill, self.window as i64);
            self.levels.retain(|_, (level, at)| {
                *level + refill * (tick.saturating_sub(*at) as i64).min(window * 1024) < full
            });
        }
    }
}

struct Shares {
    work: Allowance<String>,
    commands: Allowance<PlayerKey>,
    edits: Allowance<String>,
    chat: Allowance<(String, Option<PlayerKey>)>,
    /// Lines told to the player whose command asked ([`PACKAGE_REPLY_LINES`]).
    replies: Allowance<(String, PlayerKey)>,
    /// Prints and sounds, per package.
    cues: Allowance<String>,
    /// Targeted presentation traffic has an independent share per recipient.
    presentation: Allowance<(String, OwnerId)>,
    /// Log lines and warnings, per package.
    logs: Allowance<String>,
    /// Projectiles, per package.
    shots: Allowance<String>,
    /// Environment changes, per package.
    environment: Allowance<String>,
}
impl Shares {
    fn new(script_packages: usize) -> Self {
        let share = SERVER_WORK_PER_TICK / script_packages.max(1) as i64;
        Self {
            work: Allowance::new(Budget::Tick.operations() as i64, share, 1),
            commands: Allowance::new(PLAYER_COMMAND_BURST, PLAYER_COMMAND_WORK, SECOND),
            edits: Allowance::new(PACKAGE_WORLD_EDITS, PACKAGE_WORLD_EDITS, SECOND),
            chat: Allowance::new(PACKAGE_CHAT_BURST, PACKAGE_CHAT_LINES, SECOND),
            replies: Allowance::new(PACKAGE_REPLY_LINES, PACKAGE_REPLY_LINES, SECOND),
            cues: Allowance::new(PACKAGE_CUES, PACKAGE_CUES, SECOND),
            presentation: Allowance::new(PACKAGE_CUES, PACKAGE_CUES, SECOND),
            logs: Allowance::new(PACKAGE_LOG_LINES, PACKAGE_LOG_LINES, SECOND),
            shots: Allowance::new(PACKAGE_SHOTS, PACKAGE_SHOTS, SECOND),
            environment: Allowance::new(
                PACKAGE_ENVIRONMENT_CHANGES,
                PACKAGE_ENVIRONMENT_CHANGES,
                SECOND,
            ),
        }
    }
}

/// Deaths held for `on_death` between ticks; more in one tick are dropped
/// with a diagnostic rather than growing without bound.
const MAX_PENDING_DEATHS: usize = 1024;
/// Cooldown entries kept before expired ones are swept.
const MAX_COOLDOWNS: usize = 4096;

/// Problems held to be told or taken; past this many the oldest go.
const MAX_UNHEARD: usize = 64;
/// Ticks before the same Add-On problem (package and code) is told again.
const TELL_EVERY: u64 = 60 * 120;

/// Keep a package problem: in the recent list, and to be told to the
/// host's admins and log and taken by the host
/// ([`Session::tell_package_problems`]), so no failure stays in memory
/// only.
pub(in crate::session) fn note(host: &mut PackageHost, diagnostic: Diagnostic) {
    if host.diagnostics.len() == MAX_DIAGNOSTICS {
        host.diagnostics.pop_front();
    }
    if host.unheard.len() == MAX_UNHEARD {
        host.unheard.pop_front();
    }
    host.unheard.push_back(diagnostic.clone());
    host.diagnostics.push_back(diagnostic);
}
fn diagnostics_error(problems: Vec<Diagnostic>) -> anyhow::Error {
    anyhow::Error::new(bri_package::diag::Rejected(bri_package::diag::Diagnostics(
        problems,
    )))
}

/// A package archetype: its base with the declared overrides. Movement
/// constants merge by name, so a package names only what it changes and the
/// motor's own check decides what is valid.
pub(super) fn archetype(
    table: &crate::archetype::Archetypes,
    id: &str,
    def: &bri_package_runtime::content::ArchetypeDef,
    catalog: &Catalog,
) -> Result<crate::archetype::Archetype> {
    let base = match def.adjusts.as_ref().or(def.base.as_ref()) {
        Some(base) => table
            .find(base)
            .with_context(|| format!("base {base} is not a known archetype"))?,
        None => Default::default(),
    };
    let mut archetype = table.resolve(base).clone();
    let mut movement = serde_json::to_value(&archetype.movement)?;
    let fields = movement
        .as_object_mut()
        .context("motor constants are an object")?;
    for (name, value) in &def.movement {
        ensure!(
            fields.contains_key(name),
            "movement has no constant `{name}`"
        );
        fields.insert(name.clone(), value.clone());
    }
    archetype.movement = serde_json::from_value(movement).context("movement")?;
    if let Some(sockets) = &def.sockets {
        archetype.sockets = sockets.clone();
        body_eyes(&mut archetype.movement, sockets, &def.movement);
    }
    if let Some(animations) = &def.animations {
        archetype.look.animations = animations.clone();
    }
    if let Some(policy) = def.crouch_composition {
        archetype.look.crouch_composition = policy;
    }
    archetype.id = id.into();
    archetype.name = def.name.clone();
    if let Some(v) = def.max_health {
        archetype.max_health = v;
    }
    if let Some(v) = def.energy_bar {
        archetype.energy_bar = v;
    }
    if let Some(v) = def.rideable {
        archetype.rideable = v;
    }
    if let Some(v) = def.can_ride {
        archetype.can_ride = v;
    }
    if let Some(points) = &def.mount_points {
        archetype.mount_points = points
            .iter()
            .map(|m| crate::archetype::MountPoint {
                node: m.node.clone(),
                position: m.position,
                pose: m.pose.clone(),
            })
            .collect();
    }
    if let Some(bones) = &def.hit_bones {
        archetype.hit_bones = bones.clone();
    }
    if let Some(bones) = &def.hit_bones_crouched {
        archetype.hit_bones_crouched = bones.clone();
    }
    if let Some(bones) = &def.hit_bones_prone {
        archetype.hit_bones_prone = bones.clone();
    }
    if let Some(v) = def.crouch_damage {
        archetype.crouch_damage = crate::archetype::CrouchDamage {
            direct: v.direct,
            indirect: v.indirect,
        };
    }
    if let Some(v) = &def.model {
        archetype.look.model = v.clone();
    }
    if let Some(v) = def.first_person_only {
        archetype.look.first_person_only = v;
    }
    if let Some(v) = def.camera_distance {
        archetype.look.camera_distance = v;
    }
    if let Some(v) = def.third_person_only {
        archetype.look.third_person_only = v;
    }
    if let Some(camera) = &def.camera {
        archetype.look.camera = camera.clone();
    }
    if let Some(v) = &def.intent_clips {
        archetype.look.intent_clips = v.clone();
    }
    if let Some(v) = &def.intent_sounds {
        archetype.look.intent_sounds = v.clone();
    }
    if let Some(v) = &def.ground_speeds {
        archetype.look.ground_speeds = v.clone();
    }
    if let Some(v) = &def.deaths {
        archetype.look.deaths = v.clone();
    }
    if let Some(v) = &def.ragdoll {
        archetype.look.ragdoll = Some(v.clone());
    }
    if let Some(v) = def.max_time_scale {
        archetype.look.max_time_scale = v;
    }
    if let Some(v) = def.action_blend {
        archetype.look.action_blend = v;
    }
    if let Some(v) = def.locomotion_pick {
        archetype.look.locomotion_pick = v;
    }
    if let Some(v) = def.corpse_seconds {
        archetype.look.corpse_seconds = v;
    }
    if let Some(v) = def.corpse_stays {
        archetype.look.corpse_stays = v;
    }
    if let Some(v) = def.corpse_fade {
        archetype.look.corpse_fade = v;
    }
    if let Some(v) = def.uses_items {
        archetype.uses_items = v;
    }
    if let Some(controller) = &def.controller {
        let module = catalog.controller(controller).with_context(|| {
            format!("controller {controller} is not provided by an Add-On that is on")
        })?;
        archetype.controller = Some(crate::archetype::ControllerSource {
            id: controller.clone(),
            module: module.to_vec(),
        });
    }
    apply_sounds(&mut archetype.sounds, &def.sounds);
    archetype.validate()?;
    Ok(archetype)
}

/// Lay an archetype definition's sounds over the base's: what it names
/// replaces, what it leaves out stays.
fn apply_sounds(
    sounds: &mut crate::archetype::Sounds,
    from: &bri_package_runtime::content::ArchetypeSounds,
) {
    for (to, from) in [
        (&mut sounds.jump, &from.jump),
        (&mut sounds.pain, &from.pain),
        (&mut sounds.death, &from.death),
        (&mut sounds.land, &from.land),
        (&mut sounds.jet, &from.jet),
    ] {
        if from.is_some() {
            to.clone_from(from);
        }
    }
    if from.land_on_surface {
        sounds.land_on_surface = true;
    }
    if !from.footsteps.is_empty() {
        sounds.footsteps.clone_from(&from.footsteps);
    }
    if !from.surfaces.is_empty() {
        sounds.surfaces.clone_from(&from.surfaces);
    }
    if from.stride.is_some() {
        sounds.stride = from.stride;
    }
    if !from.clips.is_empty() {
        sounds.clips = from
            .clips
            .iter()
            .map(|(clip, c)| {
                (
                    clip.to_ascii_lowercase(),
                    crate::archetype::ClipSound {
                        sound: c.sound.clone(),
                        seconds: c.seconds,
                    },
                )
            })
            .collect();
    }
    if !from.steps.is_empty() {
        sounds.steps = from
            .steps
            .iter()
            .map(|(clip, events)| {
                (
                    clip.to_ascii_lowercase(),
                    events
                        .iter()
                        .map(|e| crate::archetype::StepEvent {
                            seconds: e.seconds,
                            frame: e.frame,
                            foot: e.foot.clone(),
                            sound: e.sound.clone(),
                            volume: e.volume,
                            radius: e.radius,
                            noise: e.noise,
                        })
                        .collect(),
                )
            })
            .collect();
    }
    if from.fps.is_some() {
        sounds.fps = from.fps;
    }
    if from.step_noise.is_some() {
        sounds.step_noise = from.step_noise;
    }
    if let Some(l) = &from.land_noise {
        sounds.land_noise = Some(crate::archetype::LandNoise {
            factor: l.factor,
            jump_floor: l.jump_floor,
        });
    }
    if !from.postures.is_empty() {
        sounds.postures.clone_from(&from.postures);
    }
    if from.takeoff_on_surface {
        sounds.takeoff_on_surface = true;
    }
    if !from.posture_steps.is_empty() {
        sounds.posture_steps = from
            .posture_steps
            .iter()
            .map(|(posture, p)| {
                (
                    posture.clone(),
                    crate::archetype::PostureSteps {
                        footsteps: p.footsteps.clone(),
                        surfaces: p.surfaces.clone(),
                    },
                )
            })
            .collect();
    }
    if !from.contacts.is_empty() {
        sounds.contacts = from
            .contacts
            .iter()
            .map(|(kind, c)| {
                (
                    kind.clone(),
                    crate::archetype::FootContact {
                        effect: c.effect.clone(),
                        decal: c.decal.as_ref().map(|d| crate::archetype::FootDecal {
                            texture: d.texture.clone(),
                            size: d.size,
                            seconds: d.seconds,
                            color: d.color,
                        }),
                    },
                )
            })
            .collect();
    }
}

/// Eye heights from the body: an archetype whose `eye` socket is an offset
/// from the feet sees from there, and crouches and sits by the Blockhead's
/// proportions, unless its `movement` sets those heights itself.
fn body_eyes(
    movement: &mut crate::player::PlayerTuning,
    sockets: &bri_content::body::Sockets,
    set: &serde_json::Map<String, serde_json::Value>,
) {
    let Some(eye) = sockets.eye.as_ref().filter(|e| e.node.is_none()) else {
        return;
    };
    let blockhead = crate::player::PlayerTuning::default();
    let [_, up, forward] = eye.offset;
    if up <= 0.0 {
        return;
    }
    let ratio = up / blockhead.stand_eye;
    let put = |name: &str, field: &mut f32, value: f32| {
        if !set.contains_key(name) {
            *field = value;
        }
    };
    put("stand_eye", &mut movement.stand_eye, up);
    put("eye_forward", &mut movement.eye_forward, -forward);
    put(
        "crouch_eye",
        &mut movement.crouch_eye,
        blockhead.crouch_eye * ratio,
    );
    put("sit_eye", &mut movement.sit_eye, blockhead.sit_eye * ratio);
    put(
        "sit_eye_forward",
        &mut movement.sit_eye_forward,
        blockhead.sit_eye_forward * ratio,
    );
}

impl Session {
    /// Enable a set of mod packages before any player joins: compile their
    /// scripts, set up defaults, restore a save, and generate the world
    /// around the origin. Returns spawn points on the generated ground when
    /// a package provides the world.
    pub fn install_packages(
        &mut self,
        catalog: Arc<Catalog>,
        save: Option<PackageSave>,
    ) -> Result<Vec<Vec3>> {
        ensure!(
            self.peers.is_empty() && self.departed.is_empty() && self.packages.is_none(),
            "Packages are enabled before players join"
        );
        let runtime = Runtime::compile(&catalog).map_err(diagnostics_error)?;
        // A call to a function that exists nowhere fails only when its line
        // runs, mid-game; told to the host's admins and log at load instead.
        let unknown_calls = runtime.unknown_calls();
        let mut archetypes = crate::archetype::Archetypes::default();
        // Adjustments to v20's player types first, so archetypes built on
        // one start from it as adjusted. Two Add-Ons setting one constant:
        // the later id wins, as the later `exec` did in v20.
        for (id, def) in catalog.archetypes().filter(|(_, d)| d.adjusts.is_some()) {
            let stock = def.adjusts.as_deref().expect("filtered");
            let index = archetypes
                .find(stock)
                .with_context(|| format!("Archetype {id}: {stock} is not a v20 player type"))?;
            let mut adjusted = archetype(&archetypes, id, def, &catalog)
                .with_context(|| format!("Archetype {id}"))?;
            let original = archetypes.resolve(index);
            adjusted.id = original.id.clone();
            adjusted.name = original.name.clone();
            archetypes.replace(index, adjusted)?;
        }
        for (id, def) in catalog.archetypes().filter(|(_, d)| d.adjusts.is_none()) {
            let archetype = archetype(&archetypes, id, def, &catalog)
                .with_context(|| format!("Archetype {id}"))?;
            archetypes.add(archetype)?;
        }
        // A controller that does not load refuses the Add-On now, with its
        // reason, rather than leaving a body that moves unlike its Add-On.
        if let Some((id, why)) = crate::archetype::bind_controllers(&mut archetypes)
            .into_iter()
            .next()
        {
            return Err(why.context(format!("Archetype {id}: its controller")));
        }
        self.archetypes = archetypes;
        self.fill_body_mount_points()?;
        self.check_bot_bodies()?;
        let mut mg_catalog = self.minigames.catalog().clone();
        for (id, behaviour) in catalog.behaviours() {
            if let Some(def) = &behaviour.minigame_settings {
                combat::apply_minigame_settings(&mut mg_catalog, def)
                    .with_context(|| format!("{id}: minigame_settings"))?;
            }
        }
        self.minigames = combat::new_world(mg_catalog, &self.archetypes);
        if let Some((id, mode)) = catalog.running_mode()
            && let Some(minigame) = &mode.minigame
        {
            let settings = combat::mode_settings(&mode.name, minigame);
            self.minigames
                .host_create(0, settings)
                .map_err(|e| anyhow::anyhow!("Game mode {id}: its mini-game settings: {e}"))?;
        }
        let save = save.unwrap_or_default();
        let mut store = save.store;
        let mut default_state_bytes = store.stored_size();
        for (id, behaviour) in catalog.behaviours() {
            state_defaults::initialize_global(
                &mut store,
                &mut default_state_bytes,
                id,
                &behaviour.state.global,
            )
            .map_err(|diagnostic| anyhow::anyhow!("{id}: {}", diagnostic.message))?;
        }
        let world = match catalog.world() {
            Some((package, provider, def)) => {
                let seed = match &save.world {
                    Some(w) if &w.provider == provider => w.seed,
                    _ => def.seed,
                };
                let (removed, added) = save
                    .world
                    .filter(|w| &w.provider == provider)
                    .map(|w| (w.removed, w.added))
                    .unwrap_or_default();
                let mut world = self.prepare_world(package.id(), provider, def, seed, removed)?;
                for (material, positions) in added {
                    // A material the world no longer has is dropped with
                    // its voxels.
                    if let Some(m) = world.material(&material) {
                        world.added.extend(positions.into_iter().map(|p| (p, m)));
                    }
                }
                Some(world)
            }
            None => None,
        };
        let scripts = catalog
            .behaviours()
            .filter(|(id, _)| runtime.has_script(id))
            .count();
        let state_bytes = store.stored_size();
        let settings = settings::Registry::build(&catalog)?;
        self.package_revision += 1;
        self.packages = Some(Box::new(PackageHost {
            catalog,
            runtime,
            store,
            world,
            entities: BTreeMap::new(),
            next_entity: 1,
            cooldowns: BTreeMap::new(),
            diagnostics: VecDeque::new(),
            unheard: VecDeque::new(),
            refusals_printed: Default::default(),
            untaken: VecDeque::new(),
            told: BTreeMap::new(),
            deaths: VecDeque::new(),
            loadouts: VecDeque::new(),
            spawns: VecDeque::new(),
            in_damage_hook: false,
            item_hooks: Default::default(),
            game_hooks: Default::default(),
            contacts: Default::default(),
            addon_events: Default::default(),
            object_watch: Default::default(),
            volume_watch: Default::default(),
            panels: BTreeMap::new(),
            host_data: BTreeMap::new(),
            brick_fields: Default::default(),
            brick_watch: Default::default(),
            reports: Default::default(),
            kept_worn: BTreeMap::new(),
            settings,
            copy_hooks: Default::default(),
            shares: Shares::new(scripts),
            script_time: BTreeMap::new(),
            state_bytes,
            hooks_due: BTreeSet::new(),
            hooks_paused: BTreeMap::new(),
            view: None,
        }));
        if let Some(host) = self.packages.as_deref_mut() {
            for diagnostic in unknown_calls {
                note(host, diagnostic);
            }
        }
        // The game mode's mini-game started above, before any Add-On rules
        // could see it; give them the same `created` event a player-started
        // game gets, so a mode's rules can set up at once.
        if let Some(game) = self.minigames.server_game() {
            self.restore_per_minigame(game, Default::default());
            self.queue_game_event("created", game.0);
        }
        self.load_host_data();
        // Their wrench event inputs join the host's catalog.
        if let Err(error) = self.refresh_event_bindings() {
            self.packages = None;
            self.refresh_event_bindings()?;
            return Err(error);
        }
        // Their server settings decide the weapons' bound fields.
        self.start_weapon_settings();
        let Some(view) = self
            .packages
            .as_ref()
            .and_then(|h| h.world.as_ref())
            .map(|w| w.def.view_chunks as i64)
        else {
            return Ok(Vec::new());
        };
        for cx in -view..=view {
            for cz in -view..=view {
                self.generate_chunk((cx, cz))?;
            }
        }
        Ok(self.generated_spawns())
    }
    fn prepare_world(
        &mut self,
        package: &str,
        provider: &str,
        def: &ChunkWorld,
        seed: i64,
        removed: BTreeSet<[i64; 3]>,
    ) -> Result<GeneratedWorld> {
        let brick = Brick::new(ContentRef::Resolved(def.voxel_brick.clone()), [0.0; 3], 0);
        let definition = self.simulation.definitions.get(&brick).with_context(|| {
            format!(
                "World provider {provider} draws voxels with `{}`, which is not a known brick",
                def.voxel_brick
            )
        })?;
        let (min, max) = crate::definitions::brick_box(&brick, &definition.mesh);
        let size = max - min;
        ensure!(
            (size - Vec3::splat(def.voxel_size)).abs().max_element() < 1e-3,
            "World provider {provider}: `{}` is {size} units, not a {} unit cube",
            def.voxel_brick,
            def.voxel_size
        );
        let mut palette = self.simulation.state().palette.clone();
        let mut colors = Vec::new();
        for material in &def.materials {
            let index = match palette.iter().position(|c| *c == material.color) {
                Some(i) => i,
                None => {
                    ensure!(
                        palette.len() < 256,
                        "World provider materials overflow the 256-colour palette"
                    );
                    palette.push(material.color);
                    palette.len() - 1
                }
            };
            colors.push(u8::try_from(index)?);
        }
        if palette != self.simulation.state().palette {
            let plan = bri_world::build::LoadPlan::batch(
                self.simulation.state(),
                &palette,
                Vec::new(),
                self.next_owner,
            )?;
            self.simulation.load_build(
                &Actor {
                    owner: 0,
                    administrator: true,
                    ..Default::default()
                },
                plan,
            )?;
        }
        Ok(GeneratedWorld {
            provider: provider.into(),
            package: package.into(),
            def: def.clone(),
            seed,
            chunks: BTreeSet::new(),
            voxels: BTreeMap::new(),
            removed,
            added: BTreeMap::new(),
            colors,
        })
    }
    /// Spawn points on top of the generated ground near the origin.
    fn generated_spawns(&self) -> Vec<Vec3> {
        let Some(world) = self.packages.as_ref().and_then(|h| h.world.as_ref()) else {
            return Vec::new();
        };
        let mut tops: BTreeMap<(i64, i64), i64> = BTreeMap::new();
        for v in world.voxels.values() {
            let [x, y, z] = v.position;
            if x.abs() <= 3 && z.abs() <= 3 {
                let top = tops.entry((x, z)).or_insert(y);
                *top = (*top).max(y);
            }
        }
        tops.into_iter()
            .map(|((x, z), y)| {
                let c = world.center([x, y, z]);
                Vec3::new(c[0], c[1] + world.def.voxel_size * 0.5 + 0.05, c[2])
            })
            .collect()
    }
    /// Generate one chunk through the package's script and add its voxels as
    /// world-owned bricks.
    fn generate_chunk(&mut self, chunk: (i64, i64)) -> Result<()> {
        let Some(mut host) = self.packages.take() else {
            return Ok(());
        };
        let result = (|| -> Result<()> {
            let world = host.world.as_mut().context("No world provider")?;
            if !world.chunks.insert(chunk) || !world.in_bounds(chunk) {
                return Ok(());
            }
            let n = i64::from(world.def.chunk_voxels);
            let limit = (n * n) as usize * 128;
            let call = Call {
                function: &world.def.generate.clone(),
                args: vec![chunk.0.into(), chunk.1.into()],
                budget: Budget::Generate,
                snapshot: Arc::new(Snapshot {
                    seed: world.seed,
                    tick: self.simulation.state().tick,
                    ..Default::default()
                }),
                caller: None,
                aim: None,
                entity: None,
                state: Namespace::default(),
                entity_vars: Default::default(),
                world: None,
            };
            let package = world.package.clone();
            let outcome = host
                .runtime
                .call(&package, call)
                .map_err(|d| diagnostics_error(vec![d]))?;
            let world = host.world.as_mut().expect("checked above");
            let voxels = script::voxels(&outcome.returned, world.def.materials.len(), limit)
                .map_err(|m| {
                    diagnostics_error(vec![
                        Diagnostic::error("world.voxels", m).at(package.clone()),
                    ])
                })?;
            let mut bricks = Vec::new();
            let mut placed = Vec::new();
            let mut seen = BTreeSet::new();
            // Placed voxels go in after the generator's own, which never
            // stand where one was placed (it was dug out first).
            let added = world
                .added
                .iter()
                .filter(|(p, _)| world.chunk_of_voxel(**p) == chunk)
                .map(|(p, m)| [p[0], p[1], p[2], *m as i64]);
            for [x, y, z, m] in voxels.into_iter().chain(added.collect::<Vec<_>>()) {
                let position = [x, y, z];
                let generated = !world.added.contains_key(&position);
                // Voxels belong to the chunk that generated them.
                if (x.div_euclid(n), z.div_euclid(n)) != chunk
                    || (generated && world.removed.contains(&position))
                    || !seen.insert(position)
                {
                    continue;
                }
                bricks.push(world.brick(position, m as usize));
                placed.push(Voxel {
                    position,
                    material: m as usize,
                });
            }
            ensure!(
                self.simulation.state().bricks.len() + bricks.len() <= MAX_BRICKS,
                "The generated world reached the brick limit"
            );
            if bricks.is_empty() {
                return Ok(());
            }
            let palette = self.simulation.state().palette.clone();
            let plan = bri_world::build::LoadPlan::batch(
                self.simulation.state(),
                &palette,
                bricks,
                self.next_owner,
            )?;
            let ids = self.simulation.load_build(
                &Actor {
                    owner: 0,
                    administrator: true,
                    ..Default::default()
                },
                plan,
            )?;
            for (id, voxel) in ids.into_iter().zip(placed) {
                self.dirty.insert(id);
                world.voxels.insert(id, voxel);
            }
            Ok(())
        })();
        if let Err(error) = &result {
            let diagnostic = error
                .downcast_ref::<bri_package::diag::Rejected>()
                .and_then(|r| r.0.0.first().cloned())
                .unwrap_or_else(|| Diagnostic::error("world.generate", format!("{error:#}")));
            note(&mut host, diagnostic);
        }
        self.packages = Some(host);
        result
    }

    /// The durable key a player's package state lives under.
    /// A bot's per-player package state goes with it: no one comes back
    /// as that bot, so its keys would only pile up.
    pub(super) fn forget_player_state(&mut self, bot: OwnerId) {
        let key = PlayerKey::session(bot);
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let mut freed = 0;
        for ns in host.store.namespaces.values_mut() {
            freed += ns
                .players
                .remove(&key)
                .map_or(0, |v| state::stored_size(&v));
        }
        if freed > 0 {
            host.state_bytes = host.state_bytes.saturating_sub(freed);
            self.package_revision += 1;
        }
    }
    /// A value a package keeps for `owner` (`state.player` of its behaviour),
    /// for readers that act on what its rules keep, as a bot reads the
    /// ammunition of a gun they fire. None until the package has stored one.
    pub(super) fn package_player_value(
        &self,
        owner: OwnerId,
        package: &str,
        key: &str,
    ) -> Option<&serde_json::Value> {
        self.packages
            .as_ref()?
            .store
            .player(package, &self.player_key(owner), key)
    }
    fn player_key(&self, owner: OwnerId) -> PlayerKey {
        match self.peers.get(&owner).and_then(|p| p.principal) {
            Some(principal) => PlayerKey::principal(&principal.0),
            None => PlayerKey::session(owner),
        }
    }
    /// Explicitly exported per-player state of other Add-Ons, indexed by
    /// package, player and key. Client visibility never grants export access.
    fn peer_state_view(
        &self,
        host: Option<&PackageHost>,
    ) -> BTreeMap<String, BTreeMap<u64, BTreeMap<String, serde_json::Value>>> {
        let mut out = BTreeMap::new();
        let Some(host) = host else { return out };
        for (id, behaviour) in host.catalog.behaviours() {
            let exported_keys: Vec<&String> = behaviour
                .state
                .player
                .iter()
                .filter(|(_, k)| k.exported)
                .map(|(k, _)| k)
                .collect();
            if exported_keys.is_empty() {
                continue;
            }
            for (owner, _) in self.peers.iter() {
                let key = self.player_key(*owner);
                let Some(values) = host.store.namespace(id).and_then(|ns| ns.players.get(&key))
                else {
                    continue;
                };
                let mut entry = BTreeMap::new();
                for k in &exported_keys {
                    if let Some(v) = values.get(k.as_str()) {
                        entry.insert((*k).clone(), v.clone());
                    }
                }
                if !entry.is_empty() {
                    out.entry(id.clone()).or_default().insert(*owner, entry);
                }
            }
        }
        out
    }
    pub(super) fn package_vars(&self, package: &str) -> script::EntityVars {
        self.packages
            .as_ref()
            .map(|h| {
                h.entities
                    .iter()
                    .filter(|(_, e)| e.package == package)
                    .map(|(id, e)| (*id, e.vars.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn tick_view(&self) -> TickView {
        let mut vars: BTreeMap<String, script::EntityVars> = BTreeMap::new();
        if let Some(h) = self.packages.as_ref() {
            for (id, e) in &h.entities {
                vars.entry(e.package.clone())
                    .or_default()
                    .insert(*id, e.vars.clone());
            }
        }
        TickView {
            snapshot: Arc::new(self.package_snapshot()),
            vars: vars.into_iter().map(|(k, v)| (k, Arc::new(v))).collect(),
        }
    }
    /// What scripts read of a player or bot.
    fn player_view(&self, owner: OwnerId, p: &Peer) -> PlayerView {
        let bot_spawn = self.bot_spawn_properties(owner);
        let actor = self.weapons.actor(bri_weapons::ActorId(owner));
        let item = actor
            .and_then(|a| a.inventory.get(a.selected?)?.clone())
            .unwrap_or_default();
        let (image, image_state) = self
            .weapons
            .image_state(bri_weapons::ActorId(owner), 0)
            .map(|(image, state)| (image.id.clone(), state.name.clone()))
            .unwrap_or_default();
        let state = p.player.state();
        let camera = self.control_view(p);
        let tuning = p.player.tuning();
        let height = if state.crouched {
            tuning.crouch_height
        } else {
            tuning.stand_height
        };
        PlayerView {
            id: owner,
            bot_kind: self.bot_kind_id(owner).unwrap_or_default().to_owned(),
            key: self.player_key(owner),
            name: p.name.clone(),
            position: p.player.state().feet,
            alive: p.combat.alive,
            admin: p.actor.administrator,
            super_admin: self.admin.rank(owner).0,
            host: self.admin.rank(owner).1,
            invite: self
                .minigames
                .player(p.combat.player)
                .ok()
                .and_then(|m| m.invite)
                .map(|g| g.0),
            eye: p.player.eye().to_array(),
            look: p.player.state().forward().to_array(),
            true_look: p.player.state().forward_view().to_array(),
            camera: camera.eye,
            camera_yaw: camera.yaw,
            camera_pitch: camera.pitch,
            velocity: p.player.state().velocity,
            item,
            minigame: self
                .minigames
                .player(p.combat.player)
                .ok()
                .and_then(|m| m.game)
                .map(|g| g.0),
            health: p.combat.health,
            max_health: self
                .archetypes
                .resolve(p.player.state().archetype)
                .max_health,
            archetype: self
                .archetypes
                .resolve(p.player.state().archetype)
                .id
                .clone(),
            crouched: state.crouched,
            jet_held: p.input.jet,
            grounded: state.grounded,
            prone: state.posture.prone,
            hanging: state.posture.hang.is_some(),
            liquid: p.liquid,
            mounted: self.seated(owner),
            mount: self.riding_seat(owner).map(|(mount, _)| mount),
            model: self.archetypes.resolve(state.archetype).look.model.clone(),
            scale: state.scale,
            center: [state.feet[0], state.feet[1] + height * 0.5, state.feet[2]],
            slot: actor.and_then(|a| a.selected).map(|s| s as u64),
            muzzle: actor
                .filter(|_| !image.is_empty())
                .map_or(p.player.eye(), |a| a.frame.muzzle[0])
                .to_array(),
            tools: actor.map_or_else(Vec::new, |a| {
                a.inventory
                    .iter()
                    .map(|t| t.clone().unwrap_or_default())
                    .collect()
            }),
            image,
            image_state,
            paint: p.current_color,
            fx_can: p.fx_can,
            may_paint: !matches!(
                self.minigames
                    .can_build(p.combat.player, bri_minigames::BuildAction::Paint),
                Ok(bri_minigames::Decision::Deny(_))
            ),
            bot: self.bots.is_bot(owner),
            bot_owner: self.bot_brick_owner(owner),
            bot_brick: bot_spawn.map(|(id, _)| id),
            bot_spawn_team: bot_spawn.and_then(|(_, team)| team).map(u64::from),
            spawner: self.bots.rules_package(owner).map(str::to_owned),
            voice_muted: p.voice_muted,
            riding: self.riding_seat(owner),
            magazine: self.weapons.ammo(bri_weapons::ActorId(owner)).map(|m| {
                bri_package_runtime::script::MagazineView {
                    item: m.item,
                    rounds: m.rounds,
                    size: m.size,
                    ammo: m.ammo,
                    reserve: match m.reserve {
                        bri_weapons::Reserve::Rounds(n) => Some(n),
                        bri_weapons::Reserve::Endless => None,
                    },
                    reloading: m.reloading,
                }
            }),
            reserves: self
                .weapons
                .reserves(bri_weapons::ActorId(owner))
                .into_iter()
                .flatten()
                .map(|(ammo, r)| {
                    let r = match r {
                        bri_weapons::Reserve::Rounds(n) => Some(*n),
                        bri_weapons::Reserve::Endless => None,
                    };
                    (ammo.clone(), r)
                })
                .collect(),
            emote: self
                .weapons
                .emote_state(bri_weapons::ActorId(owner))
                .map(|(image, _)| image.to_owned())
                .unwrap_or_default(),
            team: self
                .minigames
                .team_of(p.combat.player)
                .map(|t| u64::from(t.0)),
            score: self
                .minigames
                .player(p.combat.player)
                .map_or(0, |m| m.score),
            copy_working: self.copy_working(owner),
            ghost: self.ghost_brick(owner).is_some(),
            copy: self.copies.get(&owner).map(|c| {
                let bricks = self.blueprints.get(&owner).map_or(0, |b| b.len());
                (c.package.clone(), bricks as u64)
            }),
        }
    }
    fn package_snapshot(&self) -> Snapshot {
        self.package_snapshots
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let host = self.packages.as_ref();
        Snapshot {
            tick: self.simulation.state().tick,
            game_version: self.game_version.clone(),
            map_id: self.map_id.clone(),
            environment: self.environment.clone(),
            seed: host.and_then(|h| h.world.as_ref()).map_or(0, |w| w.seed),
            players: self
                .peers
                .iter()
                .filter(|(o, _)| !self.bots.is_bot(**o))
                .map(|(owner, p)| self.player_view(*owner, p))
                .collect(),
            bots: self
                .peers
                .iter()
                .filter(|(o, _)| self.bots.is_bot(**o))
                .map(|(owner, p)| self.player_view(*owner, p))
                .collect(),
            bot_kinds: self.bot_kind_views(),
            bot_limit: script::BotLimit(self.bot_limit()),
            entities: host
                .map(|h| {
                    h.entities
                        .iter()
                        .map(|(id, e)| {
                            let v = e.body.state().velocity;
                            EntityView {
                                id: *id,
                                kind: e.kind.clone(),
                                position: e.body.state().feet,
                                yaw: e.body.state().yaw,
                                label: e.label.clone(),
                                health: e.health,
                                speed: (v[0] * v[0] + v[2] * v[2]).sqrt(),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default(),
            objects: self.movable_views(),
            holds: self.hold_views(),
            minigames: self.script_minigames(),
            tethers: self.tether_views(),
            package_ids: host
                .map(|h| h.catalog.packages.keys().cloned().collect())
                .unwrap_or_default(),
            peer_state: self.peer_state_view(host.map(|v| &**v)),
            build_load: self.build_load_view().map(|(label, created, total)| {
                script::BuildLoadView {
                    label,
                    created,
                    total,
                }
            }),
        }
    }
    /// Initialize declared per-player state for an actual participant without
    /// running connection hooks or replacing authored/persisted values.
    pub(in crate::session) fn ensure_package_player_defaults(&mut self, owner: OwnerId) {
        if self.packages.is_none() || !self.peers.contains_key(&owner) {
            return;
        }
        let key = self.player_key(owner);
        let host = self.packages.as_mut().expect("checked");
        let catalog = host.catalog.clone();
        let mut changed = false;
        for (id, behaviour) in catalog.behaviours() {
            match state_defaults::initialize(
                &mut host.store,
                &mut host.state_bytes,
                id,
                &key,
                &behaviour.state.player,
            ) {
                Ok(initialized) => changed |= initialized,
                Err(diagnostic) => note(host, diagnostic),
            }
        }
        if changed {
            self.package_revision += 1;
        }
    }

    /// Give a joining player every package's player defaults and run
    /// `on_join` hooks. State saved under the player's durable key is kept.
    pub(super) fn packages_joined(&mut self, owner: OwnerId) {
        if self.packages.is_none() || self.bots.is_bot(owner) {
            return;
        }
        self.package_revision += 1;
        self.ensure_package_player_defaults(owner);
        let hooks: Vec<String> = self
            .packages
            .as_ref()
            .expect("checked")
            .catalog
            .behaviours()
            .filter(|(_, behaviour)| behaviour.on_join)
            .map(|(id, _)| id.clone())
            .collect();
        for package in hooks {
            let _ = self.run_package(
                &package,
                "on_join",
                vec![Dynamic::from_int(owner as i64)],
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
        }
    }
    /// Run one package function against the live session without
    /// committing anything: its state, ops and output come back for the
    /// caller to apply or only to read. Also how long the script ran, and
    /// the package's state the call started from.
    #[allow(clippy::too_many_arguments)]
    fn call_package(
        &self,
        package: &str,
        function: &str,
        args: Vec<Dynamic>,
        budget: Budget,
        caller: Option<OwnerId>,
        aim: Option<script::Aim>,
        entity: Option<u64>,
    ) -> std::result::Result<
        (
            std::result::Result<script::Outcome, Diagnostic>,
            std::time::Duration,
            Namespace,
        ),
        Diagnostic,
    > {
        let shared = self
            .packages
            .as_ref()
            .and_then(|h| h.view.as_ref())
            .map(|v| {
                (
                    v.snapshot.clone(),
                    v.vars.get(package).cloned().unwrap_or_default(),
                )
            });
        let (snapshot, entity_vars) = match shared {
            Some(shared) => shared,
            None => (
                Arc::new(self.package_snapshot()),
                Arc::new(self.package_vars(package)),
            ),
        };
        let Some(host) = self.packages.as_ref() else {
            return Err(Diagnostic::error("package.none", "No packages are enabled"));
        };
        let state = host.store.namespace(package).cloned().unwrap_or_default();
        let input = state.clone();
        // Scripts ask the live world mid-call (`raycast`, `can_damage`), so
        // the session is only read while the script runs.
        let world = super::script_world::ScriptWorld::new(self, package);
        let call = Call {
            function,
            args,
            budget,
            snapshot,
            caller,
            aim,
            entity,
            state,
            entity_vars,
            world: Some(&world),
        };
        let started = std::time::Instant::now();
        let result = host.runtime.call(package, call);
        Ok((result, started.elapsed(), input))
    }
    /// Run one package function, then commit its state and apply its
    /// operations. A failed call changes nothing and is reported.
    #[allow(clippy::too_many_arguments)]
    fn run_package(
        &mut self,
        package: &str,
        function: &str,
        args: Vec<Dynamic>,
        budget: Budget,
        caller: Option<OwnerId>,
        aim: Option<script::Aim>,
        entity: Option<u64>,
    ) -> std::result::Result<Dynamic, Diagnostic> {
        let (result, took, input) =
            self.call_package(package, function, args, budget, caller, aim, entity)?;
        let host = self.packages.as_mut().expect("checked above");
        match host.script_time.get_mut(package) {
            Some(total) => *total += took,
            None => {
                host.script_time.insert(package.to_string(), took);
            }
        }
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(diagnostic) => {
                note(host, diagnostic.clone());
                return Err(diagnostic);
            }
        };
        // The call's own part and each Add-On whose exports it called
        // (`call_addon`): every part is checked as its own package's, and
        // the call is kept only if all of them pass.
        let script::Outcome {
            returned,
            ops,
            required,
            state,
            entity_vars,
            output,
            events,
            nested,
        } = outcome;
        let mut parts: Vec<Part> = nested
            .into_iter()
            .map(|n| Part {
                package: n.package,
                input: n.input,
                state: n.state,
                ops: n.ops,
                required: n.required,
                entity_vars: n.entity_vars,
                output: n.output,
                events: n.events,
            })
            .collect();
        parts.push(Part {
            package: package.to_owned(),
            input,
            state,
            ops,
            required,
            entity_vars,
            output,
            events,
        });
        // A script's `print` lines go to the host's console and log, as
        // TorqueScript's `echo` did, so a modder sees them in the game's
        // console and in `bri-addon-run`.
        for part in &parts {
            for line in &part.output {
                bri_console::echo(format!("{}: {line}", part.package));
            }
        }
        let mut growth = 0_isize;
        for part in &parts {
            match vet_part(host, part, function) {
                Ok(grew) => growth += grew,
                Err(d) => {
                    note(host, d.clone());
                    return Err(d);
                }
            }
        }
        let total = host.state_bytes.saturating_add_signed(growth);
        if growth > 0 && total > state::MAX_STATE_BYTES {
            let d = Diagnostic::error(
                "state.budget",
                format!(
                    "{function} would grow package state past the server's {} bytes",
                    state::MAX_STATE_BYTES
                ),
            )
            .at(package.to_string())
            .hint("keep per-player state small; store counts, not logs");
            note(host, d.clone());
            return Err(d);
        }
        // Operations the script marked `require` are checked before the
        // call takes effect: a shop that charges for an item it cannot hand
        // out charges nobody. What a check cannot see is caught below.
        let tick = self.simulation.state().tick;
        for part in &parts {
            let cx = perform::OpCall {
                package: &part.package,
                caller,
                tick,
            };
            for (index, op) in part.ops.iter().enumerate() {
                if part.required.contains(&index)
                    && let Err(error) = perform::check(self, op, cx)
                {
                    let d = required_failed(&part.package, function, op, &error);
                    note(self.packages.as_mut().expect("installed"), d.clone());
                    return Err(d);
                }
            }
        }
        let host = self.packages.as_mut().expect("installed");
        let bytes_before = host.state_bytes;
        host.state_bytes = total;
        let mut changed = Vec::new();
        for part in &mut parts {
            let namespace = host.store.namespace_mut(&part.package);
            if *namespace != part.state {
                *namespace = part.state.clone();
                changed.push(part.package.clone());
            }
            for (id, vars) in std::mem::take(&mut part.entity_vars) {
                if let Some(e) = host.entities.get_mut(&id)
                    && e.package == part.package
                {
                    e.vars = vars;
                }
            }
            for event in std::mem::take(&mut part.events) {
                let name = event.name.clone();
                if !host.addon_events.send(&part.package, event) {
                    note(
                        host,
                        Diagnostic::warning(
                            "event.dropped",
                            format!("event `{name}` was dropped: too many events are waiting"),
                        )
                        .at(part.package.clone()),
                    );
                }
            }
        }
        if !changed.is_empty() {
            self.package_revision += 1;
        }
        let mut refused = None;
        for part in &mut parts {
            let cx = perform::OpCall {
                package: &part.package,
                caller,
                tick,
            };
            for (index, op) in std::mem::take(&mut part.ops).into_iter().enumerate() {
                let name = bri_package_runtime::ops::op_name(&op);
                if let Err(error) = perform::perform(self, op, cx) {
                    let host = self.packages.as_mut().expect("installed");
                    if part.required.contains(&index) && refused.is_none() {
                        refused = Some((part.package.clone(), name, format!("{error:#}")));
                    } else {
                        let line = format!("{}: {name} refused: {error:#}", part.package);
                        if host.refusals_printed.len() < 256
                            && host.refusals_printed.insert(line.clone())
                        {
                            eprintln!("{line}");
                        }
                        note(
                            host,
                            Diagnostic::warning("op.failed", format!("{error:#}"))
                                .at(part.package.clone()),
                        );
                    }
                }
            }
        }
        let Some((owner, name, error)) = refused else {
            return Ok(returned);
        };
        // A required operation failed where its check could not see it
        // coming: the state the call wrote goes back to what it was, as
        // long as nothing else wrote it meanwhile (an output the operations
        // fired may have run this package again).
        let host = self.packages.as_mut().expect("installed");
        let untouched = parts
            .iter()
            .filter(|p| changed.contains(&p.package))
            .all(|p| host.store.namespace(&p.package) == Some(&p.state));
        let rolled_back = !changed.is_empty() && untouched;
        if rolled_back {
            for part in parts.iter().filter(|p| changed.contains(&p.package)) {
                *host.store.namespace_mut(&part.package) = part.input.clone();
            }
            host.state_bytes = bytes_before;
            self.package_revision += 1;
        }
        let d = Diagnostic::error(
            "op.required",
            format!(
                "{function}: required {name} failed ({error}); {}",
                if rolled_back || changed.is_empty() {
                    "the state it wrote was not kept"
                } else {
                    "its state was written again meanwhile and is kept"
                }
            ),
        )
        .at(owner)
        .hint(
            "check player(p).tools or the brick before charging, or require earlier operations too",
        );
        note(self.packages.as_mut().expect("installed"), d.clone());
        Err(d)
    }
    /// `%obj.damage` from a script, with the same scaling and hooks as a
    /// weapon's hit of that damage type.
    /// The damage type `package` means by `name`: when two Add-Ons
    /// declared that name differently, the merged pack keeps the later as
    /// `<package>:<name>` ([`bri_weapons::Pack::merge_with`]), and a
    /// package's rules mean the one of their own package or one it depends
    /// on. Any other name is as given.
    fn package_damage_type(&self, package: &str, name: &str) -> String {
        let trimmed = name.trim();
        let (prefix, bare) = match trimmed.get(..13) {
            Some(p) if p.eq_ignore_ascii_case("$damagetype::") => (&trimmed[..13], &trimmed[13..]),
            _ => ("", trimmed),
        };
        let Some(host) = self.packages.as_ref() else {
            return name.to_owned();
        };
        let suffix = format!(":{}", bare.to_ascii_lowercase());
        self.weapons
            .pack
            .damage_types
            .iter()
            .filter(|(key, _)| key.ends_with(&suffix))
            .find(|(key, _)| host.catalog.uses(package, &key[..key.len() - suffix.len()]))
            .map_or_else(|| name.to_owned(), |(_, t)| format!("{prefix}{}", t.name))
    }

    /// Whether `damage` could be dealt now ([`perform::Perform::check`]):
    /// the damage type exists and the target is still there.
    fn package_check_damage(
        &self,
        package: &str,
        target: &ObjectRef,
        damage_type: Option<&str>,
    ) -> Result<()> {
        if let Some(name) = damage_type {
            let name = self.package_damage_type(package, name);
            ensure!(
                self.weapons.pack.damage_type(&name).is_some(),
                "No damage type `{name}`"
            );
        }
        match *target {
            ObjectRef::Player(player) => {
                ensure!(self.peers.contains_key(&player), "No such player");
            }
            ObjectRef::Vehicle(vehicle) => {
                self.vehicles
                    .world
                    .as_ref()
                    .and_then(|world| {
                        world.vehicle_snapshot(
                            &self.simulation.physics,
                            bri_vehicles::VehicleId(vehicle),
                        )
                    })
                    .filter(|v| !v.destroyed)
                    .context("No such vehicle")?;
            }
            ObjectRef::Entity(entity) => {
                ensure!(
                    self.packages
                        .as_ref()
                        .is_some_and(|h| h.entities.contains_key(&entity)),
                    "No such entity"
                );
            }
        }
        Ok(())
    }
    fn package_damage_op(
        &mut self,
        package: &str,
        target: ObjectRef,
        amount: f32,
        by: Option<OwnerId>,
        damage_type: Option<String>,
    ) -> Result<()> {
        let by = by.filter(|by| self.peers.contains_key(by));
        let damage_type = damage_type.map(|name| self.package_damage_type(package, &name));
        if let Some(name) = &damage_type {
            ensure!(
                self.weapons.pack.damage_type(name).is_some(),
                "No damage type `{name}`"
            );
        }
        match target {
            ObjectRef::Player(player) => {
                ensure!(self.peers.contains_key(&player), "No such player");
                let kind = match damage_type {
                    Some(name) => {
                        let direct = self
                            .weapons
                            .pack
                            .damage_type(&name)
                            .is_some_and(|t| t.direct);
                        combat::DamageKind::weapon(name, direct)
                    }
                    None => combat::DamageKind::Package {
                        name: package.into(),
                    },
                };
                self.damage_player(player, amount, kind, by)
            }
            ObjectRef::Vehicle(vehicle) => {
                let world = self.vehicles.world.as_ref().context("No such vehicle")?;
                let centre = world
                    .vehicle_snapshot(&self.simulation.physics, bri_vehicles::VehicleId(vehicle))
                    .filter(|v| !v.destroyed)
                    .context("No such vehicle")?
                    .transform
                    .position;
                self.damage_vehicle(
                    vehicle,
                    amount,
                    by.unwrap_or(PACKAGE_SHOOTER),
                    damage_type.as_deref().unwrap_or(package),
                    Vec3::from(centre),
                    super::vehicles::VehicleHarm::Package,
                )
            }
            ObjectRef::Entity(entity) => {
                let (kind, name) = match &damage_type {
                    Some(name) => ("weapon", name.as_str()),
                    None => ("package", package),
                };
                self.damage_entity(entity, amount, by, kind, name);
                Ok(())
            }
        }
    }
    /// One print or sound from `package`, within its share.
    fn take_cue(&mut self, package: &str) -> Result<()> {
        let tick = self.simulation.state().tick;
        let host = self.packages.as_mut().context("No packages are enabled")?;
        let origin = package.to_string();
        ensure!(
            host.shares.cues.available(&origin, tick) >= 1,
            "Dropped: more than {PACKAGE_CUES} prints and sounds a second"
        );
        host.shares.cues.spend(&origin, tick, 1);
        Ok(())
    }
    /// Targeted screen/camera/audio controls cannot consume another player's
    /// share, and cannot flood their reliable queue without a bound.
    fn take_presentation(&mut self, package: &str, player: OwnerId) -> Result<()> {
        ensure!(self.peers.contains_key(&player), "No such player");
        let tick = self.simulation.state().tick;
        let host = self.packages.as_mut().context("No packages are enabled")?;
        let origin = (package.to_owned(), player);
        ensure!(
            host.shares.presentation.available(&origin, tick) >= 1,
            "Dropped: more than {PACKAGE_CUES} presentation controls per player a second"
        );
        host.shares.presentation.spend(&origin, tick, 1);
        Ok(())
    }
    /// One log line or warning from `package`, within its share.
    fn take_log_line(&mut self, package: &str) -> Result<()> {
        let tick = self.simulation.state().tick;
        let host = self.packages.as_mut().context("No packages are enabled")?;
        let origin = package.to_string();
        ensure!(
            host.shares.logs.available(&origin, tick) >= 1,
            "Dropped: more than {PACKAGE_LOG_LINES} log lines a second"
        );
        host.shares.logs.spend(&origin, tick, 1);
        Ok(())
    }
    /// One chat line from `package` on behalf of `caller`, within their share.
    fn take_chat_line(&mut self, package: &str, caller: Option<OwnerId>) -> Result<()> {
        let tick = self.simulation.state().tick;
        let payer = caller.or_else(|| self.packages.as_ref()?.game_hooks.chat_payer);
        let origin = (package.to_string(), payer.map(|c| self.player_key(c)));
        let host = self.packages.as_mut().context("No packages are enabled")?;
        ensure!(
            host.shares.chat.available(&origin, tick) >= 1,
            "Chat line dropped: more than {PACKAGE_CHAT_LINES} lines a second"
        );
        host.shares.chat.spend(&origin, tick, 1);
        Ok(())
    }
    /// One line `package` tells `player` in answer to their own command,
    /// within their share.
    fn take_reply_line(&mut self, package: &str, player: OwnerId) -> Result<()> {
        let tick = self.simulation.state().tick;
        let origin = (package.to_string(), self.player_key(player));
        let host = self.packages.as_mut().context("No packages are enabled")?;
        ensure!(
            host.shares.replies.available(&origin, tick) >= 1,
            "Chat line dropped: more than {PACKAGE_REPLY_LINES} lines a second to one player"
        );
        host.shares.replies.spend(&origin, tick, 1);
        Ok(())
    }
    /// Whether `package` still has a world edit to spend this tick.
    pub(super) fn package_check_edit_share(&self, package: &str, what: &str) -> Result<()> {
        let tick = self.simulation.state().tick;
        let host = self.packages.as_ref().context("No packages are enabled")?;
        ensure!(
            host.shares.edits.peek(&package.to_string(), tick) >= 1,
            "`{package}` {what} its share of world edits for now"
        );
        Ok(())
    }
    /// Whether `place_brick` could add a world brick of `shape` there now:
    /// the package has an edit to spend, the shape is defined and it fits.
    pub(super) fn package_check_place_brick(
        &self,
        package: &str,
        shape: &str,
        position: [f32; 3],
    ) -> Result<()> {
        self.package_check_edit_share(package, "used")?;
        let brick = Brick::new(ContentRef::Resolved(shape.into()), position, 0);
        let brick = self
            .simulation
            .definitions
            .get(&brick)
            .map(|_| brick)
            .with_context(|| format!("No brick `{shape}` is loaded"))?;
        ensure!(
            self.simulation.fits_grid(&brick),
            "`{shape}` is off the stud and plate grid there"
        );
        ensure!(self.simulation.fits(&brick), "No room for `{shape}` there");
        Ok(())
    }
    /// Whether `plant_brick` would place the brick: the colour exists, the
    /// caller may edit the build, the kind is loaded, the package has an
    /// edit to spend and the brick fits. Without `require`, a brick that
    /// does not fit is skipped without a report ([`Self::package_plant_brick`]);
    /// a script that charges for it asks to hear.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn package_check_plant_brick(
        &self,
        package: &str,
        kind: &str,
        position: [f32; 3],
        turns: u8,
        color: u8,
        owner: OwnerId,
        caller: Option<OwnerId>,
    ) -> Result<()> {
        ensure!(
            usize::from(color) < self.simulation.state().palette.len(),
            "Colour {color} is not in the world's palette"
        );
        ensure!(
            self.rule_may_edit(caller, owner),
            "Build {owner} is not one the caller has trust on"
        );
        let brick = self
            .planted_brick(kind, position, turns, color, owner)
            .with_context(|| format!("No brick `{kind}` is loaded"))?;
        self.package_check_edit_share(package, "used")?;
        ensure!(self.simulation.fits(&brick), "No room for `{kind}` there");
        Ok(())
    }
    /// Add a world-owned brick through the same load path as a build, so
    /// the grid, overlap and storage checks all apply.
    fn package_place_brick(
        &mut self,
        package: &str,
        shape: &str,
        position: [f32; 3],
        color: [f32; 4],
    ) -> Result<()> {
        let tick = self.simulation.state().tick;
        let origin = package.to_string();
        let host = self.packages.as_mut().context("No packages are enabled")?;
        ensure!(
            host.shares.edits.available(&origin, tick) >= 1,
            "`{package}` used its share of world edits for now"
        );
        let state = self.simulation.state();
        let distance =
            |c: &[f32; 4]| -> f32 { c.iter().zip(color).map(|(a, b)| (a - b).powi(2)).sum() };
        let index = state
            .palette
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
            .map(|(i, _)| i)
            .context("The world has no palette")?;
        let mut brick = Brick::new(ContentRef::Resolved(shape.into()), position, 0);
        brick.color = u8::try_from(index)?;
        let palette = state.palette.clone();
        let plan =
            bri_world::build::LoadPlan::batch(state, &palette, vec![brick], self.next_owner)?;
        let ids = self.simulation.load_build(
            &Actor {
                owner: 0,
                administrator: true,
                ..Default::default()
            },
            plan,
        )?;
        self.dirty.extend(ids);
        let host = self.packages.as_mut().expect("checked");
        host.shares.edits.spend(&origin, tick, 1);
        Ok(())
    }
    /// A brick of `kind` centred as near `position` as the stud and plate
    /// grid allows, or `None` for a kind the world has no definition of.
    pub(super) fn planted_brick(
        &self,
        kind: &str,
        position: [f32; 3],
        turns: u8,
        color: u8,
        owner: OwnerId,
    ) -> Option<Brick> {
        let mut brick = Brick::new(ContentRef::Resolved(kind.into()), position, owner);
        brick.quarter_turns = turns % 4;
        brick.color = color;
        let mesh = &self.simulation.definitions.get(&brick).ok()?.mesh;
        let [w, d] = mesh.footprint_studs.map(|v| v as f32);
        let size = if turns.is_multiple_of(2) {
            [w, mesh.height_plates as f32, d]
        } else {
            [d, mesh.height_plates as f32, w]
        };
        for axis in 0..3 {
            let cell = crate::grid::CELL[axis];
            let half = size[axis] * cell * 0.5;
            brick.position[axis] = ((position[axis] - half) / cell).round() * cell + half;
        }
        Some(brick)
    }
    /// Whether a rule acting for `caller` may change bricks of build
    /// `owner`: the caller's own full trust, or, inside a minigame, a build
    /// that minigame plays with (its owner's bricks, or everyone's with Use
    /// All Players' Bricks), as its weapons may break them. Without a
    /// caller, only the world's own bricks.
    pub(super) fn rule_may_edit(&self, caller: Option<OwnerId>, owner: OwnerId) -> bool {
        if owner == 0 {
            return true;
        }
        let Some(caller) = caller else {
            return false;
        };
        if self
            .peers
            .get(&caller)
            .is_some_and(|p| p.actor.trusted(owner, bri_world::authority::trust::FULL))
        {
            return true;
        }
        let Some(game) = self.game_of(caller) else {
            return false;
        };
        let Ok(g) = self.minigames.game(game) else {
            return false;
        };
        g.settings.use_all_players_bricks
            || self.brick_group_owner_for(owner, Some(game)) == g.owner.0
    }
    /// Plant a brick into build `owner`. A brick that does
    /// not fit is skipped without a report, as v20's `plant()` errors were
    /// checked by the script that asked.
    #[allow(clippy::too_many_arguments)]
    fn package_plant_brick(
        &mut self,
        package: &str,
        kind: &str,
        position: [f32; 3],
        turns: u8,
        color: u8,
        owner: OwnerId,
        caller: Option<OwnerId>,
    ) -> Result<()> {
        let state = self.simulation.state();
        ensure!(
            usize::from(color) < state.palette.len(),
            "Colour {color} is not in the world's palette"
        );
        ensure!(
            self.rule_may_edit(caller, owner),
            "Build {owner} is not one the caller has trust on"
        );
        let brick = self
            .planted_brick(kind, position, turns, color, owner)
            .with_context(|| format!("No brick `{kind}` is loaded"))?;
        let tick = self.simulation.state().tick;
        let origin = package.to_string();
        let host = self.packages.as_mut().context("No packages are enabled")?;
        ensure!(
            host.shares.edits.available(&origin, tick) >= 1,
            "`{package}` used its share of world edits for now"
        );
        if !self.simulation.fits(&brick) {
            return Ok(());
        }
        let state = self.simulation.state();
        let palette = state.palette.clone();
        let plan =
            bri_world::build::LoadPlan::batch(state, &palette, vec![brick], self.next_owner)?;
        let ids = self.simulation.load_build(
            &Actor {
                owner: 0,
                administrator: true,
                ..Default::default()
            },
            plan,
        )?;
        self.dirty.extend(ids);
        let host = self.packages.as_mut().expect("checked");
        host.shares.edits.spend(&origin, tick, 1);
        Ok(())
    }
    /// Whether `package_place_voxel` can put a voxel of `material` at
    /// `position`: a generated world with that material and that spot in
    /// it, an edit share left, and nothing in the way.
    pub(super) fn package_check_place_voxel(
        &self,
        package: &str,
        position: [i64; 3],
        material: &str,
    ) -> Result<()> {
        let host = self.packages.as_ref().context("No packages are enabled")?;
        let world = host
            .world
            .as_ref()
            .context("No generated world is running")?;
        let m = world
            .material(material)
            .with_context(|| format!("The world has no material `{material}`"))?;
        let chunk = world.chunk_of_voxel(position);
        ensure!(
            world.in_bounds(chunk) && world.chunks.contains(&chunk),
            "Voxel {position:?} is outside the generated world"
        );
        self.package_check_edit_share(package, "used")?;
        ensure!(
            self.simulation.state().bricks.len() < bri_world::MAX_BRICKS,
            "Brick limit reached"
        );
        ensure!(
            self.simulation.fits(&world.brick(position, m)),
            "Voxel {position:?} is not free"
        );
        Ok(())
    }
    /// Put a voxel into the generated world: a world-owned brick of the
    /// material, recorded as a world edit and saved with the world.
    fn package_place_voxel(
        &mut self,
        package: &str,
        position: [i64; 3],
        material: &str,
    ) -> Result<()> {
        let tick = self.simulation.state().tick;
        let origin = package.to_string();
        let host = self.packages.as_mut().context("No packages are enabled")?;
        let world = host
            .world
            .as_ref()
            .context("No generated world is running")?;
        let m = world
            .material(material)
            .with_context(|| format!("The world has no material `{material}`"))?;
        let chunk = world.chunk_of_voxel(position);
        ensure!(
            world.in_bounds(chunk) && world.chunks.contains(&chunk),
            "Voxel {position:?} is outside the generated world"
        );
        ensure!(
            host.shares.edits.available(&origin, tick) >= 1,
            "`{package}` used its share of world edits for now"
        );
        let brick = world.brick(position, m);
        let ids = self
            .simulation
            .restore_group(vec![brick])
            .with_context(|| format!("Voxel {position:?} is not free"))?;
        self.dirty.extend(ids.iter().copied());
        let host = self.packages.as_mut().expect("checked");
        host.shares.edits.spend(&origin, tick, 1);
        let world = host.world.as_mut().expect("checked");
        world.added.insert(position, m);
        for id in ids {
            world.voxels.insert(
                id,
                Voxel {
                    position,
                    material: m,
                },
            );
        }
        Ok(())
    }
    /// Whether a voxel could go at `position` now (`can_place_voxel`).
    pub(super) fn voxel_fits(&self, position: [i64; 3]) -> bool {
        let Some(world) = self.packages.as_ref().and_then(|h| h.world.as_ref()) else {
            return false;
        };
        let chunk = world.chunk_of_voxel(position);
        world.in_bounds(chunk)
            && world.chunks.contains(&chunk)
            && self
                .simulation
                .fits_clear_of_bodies(&world.brick(position, 0))
    }
    /// Remove a brick for good, recording generated voxels as world edits.
    /// A blast breaks it as `killBrick` does; `remove_brick` deletes it
    /// silently, as `%brick.delete()` did, so a rule that splits or merges
    /// bricks (Trench Digging's dirt) swaps them without breaking any.
    /// Whether `remove_brick` would be allowed: the brick is there, the
    /// caller may edit its build and nothing marks it indestructible.
    pub(super) fn package_may_remove_brick(
        &self,
        brick: BrickId,
        caller: Option<OwnerId>,
    ) -> Result<()> {
        let b = self
            .simulation
            .state()
            .bricks
            .get(&brick)
            .context("No such brick")?;
        let trusted = self.rule_may_edit(caller, b.owner);
        ensure!(
            trusted,
            "Brick {brick} belongs to a build the caller has no trust on"
        );
        let definition = self.simulation.definitions.get(b)?;
        ensure!(
            !definition.indestructible && !b.base_plate,
            "Brick {brick} is indestructible"
        );
        if let Some(world) = self.packages.as_ref().and_then(|h| h.world.as_ref())
            && let Some(voxel) = world.voxels.get(&brick)
        {
            ensure!(
                !world.def.materials[voxel.material].indestructible,
                "{} cannot be removed",
                world.def.materials[voxel.material].name
            );
        }
        Ok(())
    }
    fn package_remove_brick(
        &mut self,
        package: &str,
        brick: BrickId,
        blast: Option<super::debris::BrickBlast>,
        caller: Option<OwnerId>,
    ) -> Result<()> {
        self.package_may_remove_brick(brick, caller)?;
        // Destruction draws on the package's share, so one call cannot
        // level a world (W1).
        let tick = self.simulation.state().tick;
        let origin = package.to_string();
        let host = self.packages.as_mut().context("No packages are enabled")?;
        ensure!(
            host.shares.edits.available(&origin, tick) >= 1,
            "`{package}` destroyed its share of bricks for now"
        );
        host.shares.edits.spend(&origin, tick, 1);
        let admin = Actor {
            owner: 0,
            administrator: true,
            ..Default::default()
        };
        match blast {
            Some(blast) => self.kill_one_brick(&admin, brick, Some(blast))?,
            None => self.delete_one_brick(&admin, brick)?,
        }
        self.forget_voxel(brick);
        Ok(())
    }
    /// "Copied 1 brick", "Cut 40 bricks": what a copy operation did, at
    /// the bottom of the player's screen.
    pub(super) fn bottom_count(&mut self, player: OwnerId, verb: &str, count: usize) {
        let text = match count {
            1 => format!("{verb} 1 brick"),
            n => format!("{verb} {n} bricks"),
        };
        self.notify(
            player,
            Notice::Bottom {
                text,
                seconds: 2.0,
                hide_bar: false,
            },
        );
    }
    fn forget_voxel(&mut self, brick: BrickId) {
        if let Some(world) = self.packages.as_mut().and_then(|h| h.world.as_mut())
            && let Some(voxel) = world.voxels.remove(&brick)
        {
            world.added.remove(&voxel.position);
            world.removed.insert(voxel.position);
        }
    }
    /// Where `%player.spawnExplosion` sets off an explosion: a unit above
    /// their feet.
    pub(super) fn explosion_point(&self, player: OwnerId) -> Result<Vec3> {
        let peer = self.peers.get(&player).context("No such player")?;
        Ok(Vec3::from(peer.player.state().feet) + Vec3::Y)
    }
    /// The one explosion operation: damage players within `radius` (full at
    /// the centre, none at the edge) whom the caller may hurt, damage package
    /// entities the same way, and destroy bricks within `brick_radius`. It
    /// looks and sounds like `look`, an explosion of the weapons pack (an
    /// imported Add-On's own), as a projectile's blast does; without one,
    /// like the rocket's.
    #[allow(clippy::too_many_arguments)]
    pub fn explode(
        &mut self,
        center: Vec3,
        radius: f32,
        damage: f32,
        brick_radius: f32,
        look: Option<&str>,
        kill_radius: f32,
        cone: Option<(Vec3, f32)>,
        source: &str,
        caller: Option<OwnerId>,
    ) -> Result<()> {
        ensure!(
            center.is_finite()
                && radius.is_finite()
                && damage.is_finite()
                && brick_radius.is_finite()
                && kill_radius.is_finite(),
            "Invalid explosion"
        );
        let look = match look {
            Some(name) => {
                let key = name.to_ascii_lowercase();
                let info = self
                    .weapons
                    .pack
                    .explosions
                    .get(&key)
                    .with_context(|| format!("Unknown explosion `{name}`"))?;
                Some((key, info.sound.clone()))
            }
            None => None,
        };
        // Whether a body at `at` lies in the blast's cone, if it has one.
        let in_cone = |at: Vec3| {
            cone.is_none_or(|(direction, cos)| {
                (at - center).normalize_or_zero().dot(direction) >= cos
            })
        };
        let victims: Vec<(OwnerId, f32)> = self
            .peers
            .iter()
            .filter_map(|(owner, p)| {
                let at = Vec3::from(p.player.state().feet) + Vec3::Y;
                let d = at.distance(center);
                (d < radius.max(kill_radius) && in_cone(at))
                    .then(|| (*owner, blast_damage(d, radius, damage, kill_radius)))
            })
            // A player's blast obeys the minigame's radius damage rule, as
            // their weapons' blasts do.
            .filter(|(owner, _)| caller.is_none_or(|c| self.can_damage_player(c, *owner, true)))
            .collect();
        for (owner, amount) in victims {
            self.damage_player(
                owner,
                amount,
                combat::DamageKind::Package {
                    name: source.into(),
                },
                None,
            )?;
            if let Some(p) = self.peers.get_mut(&owner) {
                let away = (Vec3::from(p.player.state().feet) - center).normalize_or_zero();
                p.player.push((away + Vec3::Y * 0.5) * amount * 0.2);
            }
        }
        let hit_entities: Vec<(u64, f32)> = self
            .packages
            .as_ref()
            .map(|h| {
                h.entities
                    .iter()
                    .filter_map(|(id, e)| {
                        let at = Vec3::from(e.body.state().feet);
                        let d = at.distance(center);
                        (d < radius.max(kill_radius) && in_cone(at))
                            .then(|| (*id, blast_damage(d, radius, damage, kill_radius)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (id, amount) in hit_entities {
            self.damage_entity(id, amount, None, "package", source);
        }
        let (origin, tick) = (source.to_string(), self.simulation.state().tick);
        let can_destroy = self
            .packages
            .as_mut()
            .is_some_and(|h| h.shares.edits.available(&origin, tick) >= 1);
        if brick_radius > 0.0 && can_destroy {
            let reach = Vec3::splat(brick_radius);
            let mut hit: Vec<(f32, BrickId)> = self
                .simulation
                .bricks_in_box(center - reach, center + reach)
                .into_iter()
                .filter_map(|id| {
                    let (min, max) = self.simulation.brick_box(id)?;
                    let d = center.clamp(min, max).distance(center);
                    (d <= brick_radius).then_some((d, id))
                })
                .collect();
            hit.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let blast = super::debris::BrickBlast {
                origin: center,
                force: 20.0,
                radius: brick_radius,
                struck: false,
            };
            for (_, brick) in hit.into_iter().take(MAX_BLAST_BRICKS) {
                let spent = self
                    .packages
                    .as_mut()
                    .is_none_or(|h| h.shares.edits.available(&origin, tick) < 1);
                if spent {
                    break;
                }
                // Indestructible bricks and materials simply survive.
                let _ = self.package_remove_brick(source, brick, Some(blast), caller);
            }
        }
        let tick = self.simulation.state().tick;
        match look {
            // The same cues a projectile's blast sends: its particles, light
            // and camera shake, and its sound.
            Some((definition, sound)) => {
                if !sound.is_empty() {
                    self.cues.emit(
                        tick,
                        crate::presentation::CueKind::WeaponSound { profile: sound },
                        center.to_array(),
                    );
                }
                self.cues.emit(
                    tick,
                    crate::presentation::CueKind::WeaponEffect {
                        source: bri_weapons::TargetId::Map(0),
                        definition,
                        node: String::new(),
                        seconds: 0.0,
                        image: None,
                        hand: None,
                        direction: None,
                        contact: None,
                        scale: 1.0,
                    },
                    center.to_array(),
                );
            }
            None => self.cues.emit(
                tick,
                crate::presentation::CueKind::Explosion {
                    radius,
                    source: source.into(),
                },
                center.to_array(),
            ),
        }
        Ok(())
    }
    /// Spawn a package entity with a character body, lifting it until it
    /// fits. Returns its id.
    /// Whether an entity of `kind` could be spawned now as far as the
    /// server's limits go (the room for its body is only known at spawn).
    pub(super) fn check_spawn_entity(&self, kind: &str) -> Result<()> {
        let host = self.packages.as_ref().context("No packages are enabled")?;
        let (package, def) = host
            .catalog
            .entity(kind)
            .with_context(|| format!("Unknown entity kind `{kind}`"))?;
        let alive = host.entities.values().filter(|e| e.kind == kind).count();
        ensure!(
            alive < def.max_alive as usize,
            "{} already has {alive} of at most {} alive",
            def.name,
            def.max_alive
        );
        ensure!(
            host.entities.len() < MAX_ENTITIES,
            "Too many package entities"
        );
        // One package may not take every slot: each other package that
        // declares entities keeps a reserve (W1).
        let others = host
            .catalog
            .packages
            .values()
            .filter(|p| p.id() != package.id() && !p.entities.is_empty())
            .count();
        let mine = host
            .entities
            .values()
            .filter(|e| e.package == package.id())
            .count();
        ensure!(
            mine < MAX_ENTITIES - ENTITY_RESERVE * others,
            "`{}` has {mine} entities, its share of the server's {MAX_ENTITIES}",
            package.id()
        );
        Ok(())
    }
    pub fn spawn_package_entity(&mut self, kind: &str, position: Vec3) -> Result<u64> {
        self.check_spawn_entity(kind)?;
        let host = self.packages.as_ref().context("No packages are enabled")?;
        let (package, def) = host
            .catalog
            .entity(kind)
            .with_context(|| format!("Unknown entity kind `{kind}`"))?;
        let id = host.next_entity;
        let (package, def) = (package.id().to_string(), def.clone());
        let tuning = match &def.archetype {
            Some(archetype) => {
                let archetype = self
                    .archetypes
                    .find(archetype)
                    .with_context(|| format!("{}: no archetype {archetype}", def.name))?;
                self.archetypes.tuning(archetype, def.scale)
            }
            None => PlayerTuning::default().scaled(def.scale),
        };
        let mut body = None;
        // Lift the spawn out of the ground: packages rarely know its height.
        for lift in 0..32 {
            let feet = position + Vec3::Y * (lift as f32);
            if let Ok(b) = Player::spawn_tagged(
                &mut self.simulation.physics,
                id,
                ENTITY_TAG | u128::from(id),
                feet,
                tuning.clone(),
            ) {
                body = Some(b);
                break;
            }
        }
        let body = body.with_context(|| format!("No room to spawn {} there", def.name))?;
        let tick = self.simulation.state().tick;
        let host = self.packages.as_mut().expect("checked");
        host.next_entity += 1;
        host.entities.insert(
            id,
            Entity {
                kind: kind.into(),
                package,
                model: def.model.clone(),
                body,
                scale: def.scale,
                health: def.health,
                label: String::new(),
                steer: (Vec3::ZERO, false),
                vars: BTreeMap::new(),
                think: def.think.clone(),
                interval: u64::from(def.think_interval),
                speed: def.speed.min(1.0),
                next_think: tick,
                drive: None,
            },
        );
        Ok(id)
    }
    fn remove_package_entity(&mut self, id: u64) {
        if let Some(e) = self.packages.as_mut().and_then(|h| h.entities.remove(&id)) {
            e.body.despawn(&mut self.simulation.physics);
        }
        self.release_entity(id);
    }
    /// Players driving a gone entity return to their own bodies.
    fn release_entity(&mut self, id: u64) {
        let drivers: Vec<OwnerId> = self
            .peers
            .iter()
            .filter(|(_, p)| p.control == ControlObject::Entity(id))
            .map(|(owner, _)| *owner)
            .collect();
        for owner in drivers {
            let _ = self.return_to_body(owner);
        }
    }
    /// This tick's moves of players driving package entities. An entity no
    /// player drives any more (its driver died, left or was handed back
    /// their body) returns to its think's steering.
    pub(super) fn drive_package_entities(&mut self, moves: Vec<(u64, MoveInput)>) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let driven: BTreeSet<u64> = self
            .peers
            .values()
            .filter_map(|p| match p.control {
                ControlObject::Entity(id) => Some(id),
                _ => None,
            })
            .collect();
        for (id, e) in host.entities.iter_mut() {
            if !driven.contains(id) {
                e.drive = None;
            }
        }
        for (id, input) in moves {
            if let Some(e) = host.entities.get_mut(&id)
                && driven.contains(&id)
            {
                e.drive = Some(input);
            }
        }
    }

    /// Images' `unmount` and `mount` commands for every right hand whose
    /// image changed since the last tick (v20 `onUnMount`, `onMount`).
    fn deliver_image_mounts(&mut self) {
        if self.packages.is_none() {
            return;
        }
        let owners: Vec<OwnerId> = self.peers.keys().copied().collect();
        self.held_images.retain(|owner, _| owners.contains(owner));
        for owner in owners {
            let now = self
                .weapons
                .image_id(bri_weapons::ActorId(owner), 0)
                .map(str::to_string);
            if now.as_ref() == self.held_images.get(&owner) {
                continue;
            }
            let before = match &now {
                Some(image) => self.held_images.insert(owner, image.clone()),
                None => self.held_images.remove(&owner),
            };
            let command = |image: &Option<String>, unmount: bool| {
                let image = self.weapons.pack.images.get(image.as_ref()?)?;
                if unmount {
                    image.commands.unmount.clone()
                } else {
                    image.commands.mount.clone()
                }
            };
            let (left, came) = (command(&before, true), command(&now, false));
            if let Some(command) = left {
                self.addon_tool_command(owner, &command, Vec::new());
            }
            if let Some(command) = came {
                self.addon_tool_command(owner, &command, Vec::new());
            }
        }
    }

    /// A client asked to run a package command.
    /// A command typed in chat (`/sell stone`) names no package, like any
    /// other slash command: the host finds the package that declares it
    /// and reads each word as that command's argument type, a final string
    /// taking the rest of the line. HUD keys name their package already.
    pub(in crate::session) fn resolve_typed_command(
        &self,
        request: PackageCommand,
    ) -> Result<PackageCommand> {
        if !request.package.is_empty() {
            return Ok(request);
        }
        let unknown = || anyhow::anyhow!("Unknown command: /{}", request.command);
        let host = self.packages.as_ref().ok_or_else(unknown)?;
        let mut declaring = host.catalog.packages.iter().filter_map(|(id, p)| {
            let def = p
                .behaviour
                .as_ref()?
                .commands
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(&request.command))?;
            Some((id, def))
        });
        // When several Add-Ons declare it, the last by name answers, as in
        // v20, which ran Add-Ons in name order so the last one's packaged
        // `serverCmd` won (two duplicators' `/dup`).
        let (package, def) = declaring.next_back().ok_or_else(unknown)?;
        let words: Vec<&str> = request
            .args
            .iter()
            .map(|a| match a {
                PackageArg::String(word) => Ok(word.as_str()),
                _ => Err(anyhow::anyhow!("Typed commands carry words")),
            })
            .collect::<Result<_>>()?;
        let mut args = Vec::with_capacity(def.args.len());
        for (i, kind) in def.args.iter().enumerate() {
            let last = i + 1 == def.args.len();
            let Some(word) = words.get(i) else {
                // A final `string` takes the rest of the line, which may be
                // nothing (`/teams` alone, as v20's `serverCmdTeams`).
                if last && *kind == ArgType::String {
                    args.push(PackageArg::String(String::new()));
                }
                break;
            };
            args.push(match kind {
                ArgType::String if last => PackageArg::String(words[i..].join(" ")),
                ArgType::Int => word
                    .parse()
                    .map_or_else(|_| PackageArg::String((*word).into()), PackageArg::Int),
                ArgType::Float => word
                    .parse()
                    .map_or_else(|_| PackageArg::String((*word).into()), PackageArg::Float),
                ArgType::Bool => match word.to_ascii_lowercase().as_str() {
                    "true" | "yes" | "on" | "1" => PackageArg::Bool(true),
                    "false" | "no" | "off" | "0" => PackageArg::Bool(false),
                    _ => PackageArg::String((*word).into()),
                },
                ArgType::String => PackageArg::String((*word).into()),
            });
        }
        // A string left out is empty, as v20 handed a `serverCmd` "" for
        // each argument not typed (`/AllDups` lists every save).
        if def.args[args.len()..].iter().all(|k| *k == ArgType::String) {
            args.resize_with(def.args.len(), || PackageArg::String(String::new()));
        }
        // Extra words make the count differ, which the command check refuses.
        if words.len() > def.args.len() && def.args.last() != Some(&ArgType::String) {
            args.extend(
                words[def.args.len()..]
                    .iter()
                    .map(|w| PackageArg::String((*w).into())),
            );
        }
        Ok(PackageCommand {
            package: package.clone(),
            command: def.name.clone(),
            args,
        })
    }

    pub(super) fn package_command(
        &mut self,
        owner: OwnerId,
        request: PackageCommand,
        direction: Vec3,
    ) -> Result<Reply> {
        self.run_command(owner, request, direction, false)
    }

    /// A command, typed or sent by a HUD or client (`from_image` false), or
    /// run by the held image (a state, jet, light or cancel command).
    pub(super) fn run_command(
        &mut self,
        owner: OwnerId,
        request: PackageCommand,
        direction: Vec3,
        from_image: bool,
    ) -> Result<Reply> {
        if request.package.is_empty() && !from_image {
            if self.bot_tuning_command(owner, &request.command, &request.args) {
                return Ok(Reply::Accepted);
            }
            if request.command.eq_ignore_ascii_case("reloadrules") {
                let lines = self.reload_rules_command(owner);
                for line in lines {
                    self.private_chat(owner, line);
                }
                return Ok(Reply::Accepted);
            }
            if request.command.eq_ignore_ascii_case("rulelab") {
                let mode = match request.args.first() {
                    Some(PackageArg::String(s)) => s.as_str(),
                    _ => "help",
                };
                if mode == "help" {
                    self.private_chat(owner,"Rule Workshop: /rulelab switch | teamdoor | puzzle | race | hill | slayer | soccer | sandbox | addon. Create on clear ground in Slate. Wrench the example bricks and edit Events. /ruleexplain <brick number>. /ruleexplain off stops tracing.".into());
                } else {
                    self.create_rule_lab(owner, mode)?;
                }
                return Ok(Reply::Accepted);
            }
            if request.command.eq_ignore_ascii_case("ruleexplain") {
                if matches!(request.args.first(),Some(PackageArg::String(s)) if s=="off") {
                    self.stop_rule_tracing(owner);
                    self.private_chat(owner, "Rule tracing stopped.".into());
                    return Ok(Reply::Accepted);
                }
                let arg = request
                    .args
                    .first()
                    .context("Use /ruleexplain <brick number>")?;
                let brick = match arg {
                    PackageArg::Int(n) => u64::try_from(*n)?,
                    PackageArg::String(s) => s.parse()?,
                    _ => anyhow::bail!("Use a brick number"),
                };
                self.explain_rules(owner, brick)?;
                return Ok(Reply::Accepted);
            }
        }
        // `serverCmdBrickCount`: anyone may ask how many bricks the server
        // has, unless an Add-On declares its own /brickCount.
        let typed_brick_count =
            request.package.is_empty() && request.command.eq_ignore_ascii_case("brickcount");
        // `ServerCmdClearBricks`: likewise anyone may clear their own bricks.
        let typed_clear_bricks =
            request.package.is_empty() && request.command.eq_ignore_ascii_case("clearbricks");
        // `serverCmdCancelEvents`: a player stops their own events.
        let typed_cancel_events =
            request.package.is_empty() && request.command.eq_ignore_ascii_case("cancelevents");
        // `serverCmdTripOut`: an administrator's joke.
        let typed_trip_out =
            request.package.is_empty() && request.command.eq_ignore_ascii_case("tripout");
        // `/tune`: the host changes an Add-On body's numbers.
        let typed_tune = request.package.is_empty() && request.command.eq_ignore_ascii_case("tune");
        // `/body`: become another body this game lets one pick.
        let typed_body = request.package.is_empty() && request.command.eq_ignore_ascii_case("body");
        let body_words = (typed_body || typed_tune).then(|| {
            request
                .args
                .iter()
                .map(|a| match a {
                    PackageArg::String(word) => word.clone(),
                    PackageArg::Int(n) => n.to_string(),
                    PackageArg::Float(n) => n.to_string(),
                    PackageArg::Bool(b) => b.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        });
        let request = match self.resolve_typed_command(request) {
            Ok(request) => request,
            Err(_) if typed_brick_count => {
                self.brick_count(owner);
                return Ok(Reply::Accepted);
            }
            Err(_) if typed_clear_bricks => {
                self.clear_own_bricks(owner)?;
                return Ok(Reply::Accepted);
            }
            Err(_) if typed_cancel_events => {
                self.cancel_own_events(owner)?;
                return Ok(Reply::Accepted);
            }
            Err(_) if typed_trip_out => {
                self.trip_out(owner)?;
                return Ok(Reply::Accepted);
            }
            Err(_) if typed_tune => {
                let words: Vec<String> = body_words
                    .as_deref()
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                self.tune_command(owner, &words);
                return Ok(Reply::Accepted);
            }
            Err(_) if typed_body => {
                self.body_command(owner, body_words.as_deref().unwrap_or_default())?;
                return Ok(Reply::Accepted);
            }
            Err(error) => return Err(error),
        };
        let host = self
            .packages
            .as_ref()
            .context("This server runs no packages")?;
        let peer = self.peers.get(&owner).context("Unknown connection")?;
        let reject = |code: &str, message: String| {
            diagnostics_error(vec![
                Diagnostic::error(code, message).at(request.package.clone()),
            ])
        };
        let behaviour = host
            .catalog
            .packages
            .get(&request.package)
            .and_then(|p| p.behaviour.as_ref())
            .ok_or_else(|| {
                reject(
                    "command.package",
                    format!("The server does not run package `{}`", request.package),
                )
            })?;
        let def = behaviour
            .commands
            .iter()
            .find(|c| c.name == request.command)
            .ok_or_else(|| {
                reject(
                    "command.unknown",
                    format!(
                        "`{}` declares no command `{}`",
                        request.package, request.command
                    ),
                )
            })?;
        // A tool's command runs from its image. The mouse wheel's and the
        // brick keys' commands come from the client as commands like any
        // other, so the held image's are let through too.
        let full = format!("{}:{}", request.package, request.command);
        if def.tool_only
            && !from_image
            && !self
                .weapons
                .image_state(bri_weapons::ActorId(owner), 0)
                .is_some_and(|(image, _)| image.commands.sent_by_client(&full))
        {
            return Err(reject(
                "command.tool_only",
                format!("`{}` is run by its tool, not typed", request.command),
            ));
        }
        if def.admin && !peer.actor.administrator {
            return Err(reject(
                "command.admin",
                format!("`{}` is for administrators", request.command),
            ));
        }
        if !def.while_dead && !peer.combat.alive {
            return Err(reject(
                "command.dead",
                format!("Dead players cannot use `{}`", request.command),
            ));
        }
        if request.args.len() != def.args.len()
            || !request
                .args
                .iter()
                .zip(&def.args)
                .all(|(a, t)| a.matches(*t))
        {
            return Err(reject(
                "command.args",
                format!("`{}` takes ({:?})", request.command, def.args),
            ));
        }
        if request.args.iter().any(|a| {
            matches!(a, PackageArg::String(s) if s.len() > 256 || s.chars().any(char::is_control))
                || matches!(a, PackageArg::Float(f) if !f.is_finite())
        }) {
            return Err(reject("command.args", "Invalid command argument".into()));
        }
        let tick = self.simulation.state().tick;
        let key = (
            self.player_key(owner),
            request.package.clone(),
            request.command.clone(),
        );
        // The package's shared limit over all its commands (Slayer's
        // `isSpamming`): `*` is never a command's name.
        let shared_key = (key.0.clone(), key.1.clone(), "*".to_owned());
        let shared = host
            .catalog
            .behaviours()
            .find(|(id, _)| **id == request.package)
            .map_or(0, |(_, b)| u64::from(b.command_cooldown_ticks));
        if host.cooldowns.get(&key).is_some_and(|until| tick < *until)
            || host
                .cooldowns
                .get(&shared_key)
                .is_some_and(|until| tick < *until)
        {
            return Err(reject(
                "command.cooldown",
                format!("`{}` is cooling down", request.command),
            ));
        }
        let aim = match def.aim_reach {
            Some(reach) => {
                // Where the player looks, through portals as they see
                // through them, and the nearest movable object before the
                // brick, reported beside it: a script aiming at bricks sees
                // what it did.
                let sight = self.sight(owner, peer.player.eye(), direction, reach)?;
                let hit = sight.hit;
                let object = sight
                    .object
                    .map(|(object, at, distance)| script::AimObject {
                        object,
                        position: at.to_array(),
                        distance,
                        movable: self.may_move(owner, object),
                    });
                match hit {
                    Some(hit) => Some(script::Aim {
                        look: hit
                            .brick
                            .and_then(|b| self.simulation.state().bricks.get(&b)?.look.clone())
                            .map(|l| (l.block, l.state)),
                        tag: hit.brick.and_then(|b| {
                            let world = host.world.as_ref()?;
                            world
                                .voxels
                                .get(&b)
                                .map(|v| world.def.materials[v.material].id.clone())
                        }),
                        brick: hit.brick,
                        position: hit.position.to_array(),
                        normal: hit.normal.to_array(),
                        distance: hit.distance,
                        object,
                    }),
                    None => object.map(|o| script::Aim {
                        brick: None,
                        tag: None,
                        look: None,
                        position: o.position,
                        normal: [0.0; 3],
                        distance: o.distance,
                        object: Some(o),
                    }),
                }
            }
            None => None,
        };
        let player = key.0.clone();
        let cooldown = u64::from(def.cooldown_ticks);
        let mut args = vec![Dynamic::from_int(owner as i64)];
        args.extend(request.args.iter().map(PackageArg::dynamic));
        let function = format!("cmd_{}", request.command);
        // Each player's commands draw on their own share of script work.
        if let Some(host) = self.packages.as_mut()
            && host.shares.commands.available(&player, tick) <= 0
        {
            return Err(reject(
                "command.busy",
                format!(
                    "Your commands used their share of server time; `{}` is refused for now",
                    request.command
                ),
            ));
        }
        if let Some(host) = self.packages.as_mut() {
            if (cooldown > 0 || shared > 0) && host.cooldowns.len() >= MAX_COOLDOWNS {
                host.cooldowns.retain(|_, until| *until > tick);
            }
            if cooldown > 0 {
                host.cooldowns.insert(key, tick + cooldown);
            }
            if shared > 0 {
                host.cooldowns.insert(shared_key, tick + shared);
            }
        }
        let result = self.run_package(
            &request.package,
            &function,
            args,
            Budget::Command,
            Some(owner),
            aim,
            None,
        );
        if let Some(host) = self.packages.as_mut() {
            let used = host.runtime.last_operations() as i64;
            host.shares.commands.spend(&player, tick, used);
        }
        let _ = result.map_err(|d| diagnostics_error(vec![d]))?;
        Ok(Reply::Accepted)
    }

    /// Package work for one tick: entity thinking and movement, world
    /// streaming around players, and `on_tick` hooks.
    /// `on_path_node(player, knot)` for each knot a rule's camera path
    /// reached (`PathCameraData::onNode`).
    fn step_paths(&mut self) {
        for (package, owner, knot) in self.knots_reached() {
            let listens = self.packages.as_ref().is_some_and(|host| {
                host.catalog
                    .behaviours()
                    .any(|(id, b)| *id == package && b.on_path_node)
            });
            if !listens {
                continue;
            }
            let _ = self.run_package(
                &package,
                "on_path_node",
                vec![
                    Dynamic::from_int(owner as i64),
                    Dynamic::from_int(knot as i64),
                ],
                Budget::Command,
                None,
                None,
                None,
            );
            self.charge_work(&package);
        }
    }
    pub(super) fn step_packages(&mut self) -> Result<()> {
        self.deliver_image_mounts();
        self.deliver_deaths();
        self.deliver_loadouts();
        self.deliver_spawns();
        self.deliver_hits();
        self.deliver_blasts();
        self.deliver_minigame_events();
        self.deliver_addon_events();
        self.deliver_object_changes();
        self.deliver_volume_changes();
        self.deliver_climb_ends();
        self.step_zones();
        self.step_paths();
        self.step_object_cameras();
        self.step_saved_copies();
        self.deliver_copy_reports();
        let changed = self.dirty.read(super::dirty::Reader::Packages);
        self.deliver_brick_changes(&changed);
        let Some(host) = self.packages.as_ref() else {
            return Ok(());
        };
        let tick = self.simulation.state().tick;
        // Bricks removed by other means (hammer, wand) are world edits too.
        let gone: Vec<BrickId> = changed
            .iter()
            .filter(|id| {
                host.world
                    .as_ref()
                    .is_some_and(|w| w.voxels.contains_key(*id))
                    && !self.simulation.state().bricks.contains_key(*id)
            })
            .copied()
            .collect();
        for id in gone {
            self.forget_voxel(id);
        }
        let host = self.packages.as_mut().expect("checked");
        for id in &changed {
            if !self.simulation.state().bricks.contains_key(id) {
                host.brick_fields.forget(*id);
            }
        }
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| {
                b.tick_interval
                    .is_some_and(|i| tick > 0 && tick.is_multiple_of(u64::from(i)))
            })
            .map(|(id, _)| id.clone())
            .collect();
        host.hooks_due.extend(hooks);
        // Longest-waiting first, so thinks a package's share could not fit
        // this tick go first next tick and no entity starves.
        let mut due: Vec<(u64, u64, String, String)> = host
            .entities
            .iter()
            .filter(|(_, e)| tick >= e.next_think)
            .map(|(id, e)| (e.next_think, *id, e.package.clone(), e.think.clone()))
            .collect();
        due.sort_unstable_by_key(|d| (d.0, d.1));
        // The tick view (a snapshot of every player, bot and entity, plus
        // each package's entity variables) is built only when a think will
        // read it; most ticks have none due, and a game with no package
        // entities never does.
        let snapshot = if due.is_empty() {
            None
        } else {
            let view = self.tick_view();
            let snapshot = view.snapshot.clone();
            self.packages.as_mut().expect("checked").view = Some(view);
            Some(snapshot)
        };
        for (_, id, package, think) in due {
            let snapshot = snapshot.as_ref().expect("a due think has the tick view");
            // Past its share this tick, a package's thinks wait (and yield to
            // its due hook); they are not dropped.
            let host = self.packages.as_mut().expect("checked");
            if host.hooks_due.contains(&package) || host.shares.work.available(&package, tick) <= 0
            {
                continue;
            }
            let Ok(at) = snapshot.entities.binary_search_by_key(&id, |e| e.id) else {
                continue;
            };
            let view = &snapshot.entities[at];
            if let Some(e) = self.packages.as_mut().and_then(|h| h.entities.get_mut(&id)) {
                e.next_think = tick + e.interval;
            }
            let result = self.run_package(
                &package,
                &think,
                vec![script::entity_map(view)],
                Budget::Think,
                None,
                None,
                Some(id),
            );
            self.charge_work(&package);
            if result.is_err() {
                // A broken think stops the entity rather than spamming errors.
                if let Some(e) = self.packages.as_mut().and_then(|h| h.entities.get_mut(&id)) {
                    e.steer = (Vec3::ZERO, false);
                    e.next_think = tick + 120;
                }
            }
        }
        self.packages.as_mut().expect("checked").view = None;
        let liquids = self.simulation.liquids();
        let mut fallen = Vec::new();
        let mut crossed = Vec::new();
        if let Some(host) = self.packages.as_mut() {
            for (id, e) in host.entities.iter_mut() {
                if let Some(input) = e.drive {
                    if let Ok(motion) = self.simulation.step_body(&mut e.body, input, &liquids)
                        && let Some(carry) = motion.passed
                    {
                        crossed.push((*id, carry));
                    }
                    if e.body.state().feet[1] < KILL_Y {
                        fallen.push(*id);
                    }
                    continue;
                }
                let (direction, jump) = e.steer;
                let flat = Vec3::new(direction.x, 0.0, direction.z);
                let moving = flat.length_squared() > 1e-6;
                let yaw = if moving {
                    flat.x.atan2(-flat.z)
                } else {
                    e.body.state().yaw
                };
                let input = MoveInput {
                    forward: if moving { e.speed } else { 0.0 },
                    yaw: (yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                        - std::f32::consts::PI,
                    jump,
                    ..Default::default()
                };
                if let Ok(motion) = self.simulation.step_body(&mut e.body, input, &liquids)
                    && let Some(carry) = motion.passed
                {
                    crossed.push((*id, carry));
                }
                if e.body.state().feet[1] < KILL_Y {
                    fallen.push(*id);
                }
            }
        }
        for (id, carry) in crossed {
            self.crossed(ObjectRef::Entity(id), carry);
        }
        for id in fallen {
            self.remove_package_entity(id);
        }
        // Stream chunks in around players, nearest first.
        let wanted: Vec<(i64, i64)> = {
            let host = self.packages.as_ref().expect("checked");
            match &host.world {
                Some(world) => {
                    let view = i64::from(world.def.view_chunks);
                    let mut wanted = Vec::new();
                    for p in self.peers.values() {
                        let (cx, cz) = world.chunk_of(Vec3::from(p.player.state().feet));
                        for dx in -view..=view {
                            for dz in -view..=view {
                                let c = (cx + dx, cz + dz);
                                if world.in_bounds(c) && !world.chunks.contains(&c) {
                                    wanted.push((dx.abs().max(dz.abs()), c));
                                }
                            }
                        }
                    }
                    wanted.sort();
                    wanted.dedup();
                    wanted
                        .into_iter()
                        .map(|(_, c)| c)
                        .take(CHUNKS_PER_TICK)
                        .collect()
                }
                None => Vec::new(),
            }
        };
        for chunk in wanted {
            // A failing generator is reported; the chunk stays empty.
            let _ = self.generate_chunk(chunk);
        }
        // Due hooks wait for their package's share of script work; a hook
        // that failed stays paused, as a failing think does.
        let pending: Vec<String> = self
            .packages
            .as_ref()
            .expect("checked")
            .hooks_due
            .iter()
            .cloned()
            .collect();
        for package in pending {
            let host = self.packages.as_mut().expect("checked");
            if host
                .hooks_paused
                .get(&package)
                .is_some_and(|until| tick < *until)
            {
                host.hooks_due.remove(&package);
            } else if host.shares.work.available(&package, tick) > 0 {
                host.hooks_due.remove(&package);
                let result = self.run_package(
                    &package,
                    "on_tick",
                    Vec::new(),
                    Budget::Tick,
                    None,
                    None,
                    None,
                );
                self.charge_work(&package);
                let host = self.packages.as_mut().expect("checked");
                if result.is_err() {
                    host.hooks_paused.insert(package, tick + FAILURE_PAUSE);
                } else {
                    host.hooks_paused.remove(&package);
                }
            }
        }
        self.flush_reports();
        Ok(())
    }

    /// Ask every package that declares `policy` whether `owner` may go
    /// ahead: the engine owns the mechanism, packages the rule. A package
    /// whose policy call fails is reported and does not block the game.
    pub(super) fn package_policy(&mut self, policy: &str, owner: OwnerId) -> Result<()> {
        let Some(host) = self.packages.as_ref() else {
            return Ok(());
        };
        let asked: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.policies.iter().any(|p| p == policy))
            .map(|(id, _)| id.clone())
            .collect();
        let function = format!("allow_{policy}");
        for package in asked {
            let answer = self.run_package(
                &package,
                &function,
                vec![Dynamic::from_int(owner as i64)],
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
            let Ok(answer) = answer else {
                continue;
            };
            if let Some(allowed) = answer.clone().try_cast::<bool>() {
                ensure!(allowed, "`{package}` does not allow that now");
            } else if let Some(reason) = answer
                .clone()
                .try_cast::<bri_package_runtime::rhai::ImmutableString>()
            {
                // A reason is what the player is told; an empty one is a
                // silent refusal - v20 and v21's rules simply did nothing.
                anyhow::bail!("{reason}");
            } else {
                let host = self.packages.as_mut().expect("checked");
                note(
                    host,
                    Diagnostic::warning(
                        "policy.answer",
                        format!(
                            "{function} must return true, false or a reason, not {}",
                            answer.type_name()
                        ),
                    )
                    .at(package.clone()),
                );
            }
        }
        Ok(())
    }
    /// Charge the last script call to its package's share of server work.
    fn charge_work(&mut self, package: &str) {
        let tick = self.simulation.state().tick;
        if let Some(host) = self.packages.as_mut() {
            let used = host.runtime.last_operations() as i64;
            host.shares.work.spend(&package.to_string(), tick, used);
        }
    }
    /// Note a death for packages' `on_death` hooks.
    pub(super) fn package_death(&mut self, victim: OwnerId, killer: Option<OwnerId>) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        if host.deaths.len() == MAX_PENDING_DEATHS {
            note(
                host,
                Diagnostic::warning("hook.dropped", "Too many deaths in one tick for on_death"),
            );
            return;
        }
        host.deaths.push_back((victim, killer));
    }
    /// MiniGame membership gives spawned bots the same package hooks as
    /// other participants. Free-build creatures retain their authored loadout.
    pub(in crate::session) fn package_participant(&self, owner: OwnerId) -> bool {
        !self.bots.is_brick_bot(owner) || self.game_of(owner).is_some()
    }

    /// A player's items were set afresh: `on_loadout` hooks hear of it next
    /// tick.
    pub(super) fn package_loadout(&mut self, owner: OwnerId) {
        if self.package_participant(owner)
            && let Some(host) = self.packages.as_mut()
            && host.loadouts.len() < 1024
            && !host.loadouts.contains(&owner)
        {
            host.loadouts.push_back(owner);
        }
    }
    fn deliver_loadouts(&mut self) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let owners = std::mem::take(&mut host.loadouts);
        self.deliver_player_hook(owners, |b| b.on_loadout, "on_loadout");
    }
    /// A player came to life (joined, respawned): `on_spawn` hooks hear of
    /// it next tick, after `on_loadout`.
    pub(super) fn package_spawn(&mut self, owner: OwnerId) {
        if self.package_participant(owner)
            && let Some(host) = self.packages.as_mut()
            && host.spawns.len() < 1024
            && !host.spawns.contains(&owner)
        {
            host.spawns.push_back(owner);
        }
    }
    fn deliver_spawns(&mut self) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let owners = std::mem::take(&mut host.spawns);
        self.deliver_player_hook(owners, |b| b.on_spawn, "on_spawn");
    }
    /// `on_activate(player)` of every package that declares it, in load
    /// order, until one takes the click (returns `true`).
    pub(super) fn package_activate(&mut self, owner: OwnerId) -> bool {
        self.package_take(
            owner,
            |b| b.on_activate,
            "on_activate",
            vec![Dynamic::from_int(owner as i64)],
        )
    }
    /// `on_trigger(player, trigger, down)` of every package that declares
    /// it, in load order, until one takes the press (returns `true`).
    pub(super) fn package_trigger(&mut self, owner: OwnerId, trigger: u8, down: bool) -> bool {
        self.package_take(
            owner,
            |b| b.on_trigger,
            "on_trigger",
            vec![
                Dynamic::from_int(owner as i64),
                Dynamic::from_int(i64::from(trigger)),
                Dynamic::from_bool(down),
            ],
        )
    }
    /// `on_double_tap(player, direction)` of every package that sets
    /// `double_tap_seconds`.
    pub(super) fn package_double_tap(&mut self, owner: OwnerId, direction: &'static str) {
        self.package_take(
            owner,
            |b| b.double_tap_seconds.is_some(),
            "on_double_tap",
            vec![Dynamic::from_int(owner as i64), direction.into()],
        );
    }
    /// The longest window any package gives a double tap, in ticks; none
    /// when no package sets one.
    pub(super) fn double_tap_ticks(&self) -> Option<u64> {
        let host = self.packages.as_ref()?;
        host.catalog
            .behaviours()
            .filter_map(|(_, b)| b.double_tap_seconds)
            .reduce(f32::max)
            .map(|s| (f64::from(s) * bri_world::TICKS_PER_SECOND as f64).ceil() as u64)
    }
    /// `on_drop_key(player)` of every package that declares it, in load
    /// order, until one takes the key (returns `true`).
    pub(super) fn package_drop_key(&mut self, owner: OwnerId) -> bool {
        self.package_take(
            owner,
            |b| b.on_drop_key,
            "on_drop_key",
            vec![Dynamic::from_int(owner as i64)],
        )
    }
    /// `on_light(player)` of every package that declares it, in load
    /// order, until one takes the light key (returns `true`). Bots have no
    /// light key to take.
    pub(super) fn package_light(&mut self, owner: OwnerId) -> bool {
        self.package_take(
            owner,
            |b| b.on_light,
            "on_light",
            vec![Dynamic::from_int(owner as i64)],
        )
    }
    /// Ask a player's input hook of each declaring package, in load order,
    /// until one answers `true`. Bots have no input to take.
    pub(super) fn package_take(
        &mut self,
        owner: OwnerId,
        declared: fn(&bri_package_runtime::content::Behaviour) -> bool,
        function: &str,
        args: Vec<Dynamic>,
    ) -> bool {
        let Some(host) = self.packages.as_ref() else {
            return false;
        };
        if self.bots.is_bot(owner) {
            return false;
        }
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| declared(b))
            .map(|(id, _)| id.clone())
            .collect();
        for package in hooks {
            let reply = self.run_package(
                &package,
                function,
                args.clone(),
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
            if matches!(reply, Ok(v) if v.as_bool() == Ok(true)) {
                return true;
            }
        }
        false
    }
    /// Finishing a taken Use notifies every declaring package, regardless of
    /// their return values: one callback cannot consume another's cleanup.
    pub(super) fn package_use_released(
        &mut self,
        owner: OwnerId,
        target: bri_package_runtime::rhai::Map,
    ) {
        let Some(host) = self.packages.as_ref() else {
            return;
        };
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.on_use_release)
            .map(|(id, _)| id.clone())
            .collect();
        let args = vec![Dynamic::from_int(owner as i64), Dynamic::from_map(target)];
        // Release finishes an already taken action. A callback's return value
        // cannot consume it and strand another package's cleanup.
        for package in hooks {
            let _ = self.run_package(
                &package,
                "on_use_release",
                args.clone(),
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
        }
    }
    /// `on_observer(player, button)` of every package that declares it, in
    /// load order, until one takes the key (returns `true`).
    pub(super) fn package_observer(&mut self, owner: OwnerId, button: super::ObserverButton) {
        let Some(host) = self.packages.as_ref() else {
            return;
        };
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.on_observer)
            .map(|(id, _)| id.clone())
            .collect();
        for package in hooks {
            let reply = self.run_package(
                &package,
                "on_observer",
                vec![Dynamic::from_int(owner as i64), button.name().into()],
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
            if matches!(reply, Ok(v) if v.as_bool() == Ok(true)) {
                return;
            }
        }
    }
    /// `on_leave(player)` as `owner` leaves, while they are still readable.
    pub(super) fn package_leave(&mut self, owner: OwnerId) {
        if self.package_participant(owner) {
            self.deliver_player_hook([owner].into(), |b| b.on_leave, "on_leave");
        }
        if let Some(host) = &mut self.packages {
            host.kept_worn.retain(|(player, _), _| *player != owner);
            host.shares
                .presentation
                .levels
                .retain(|(_, player), _| *player != owner);
        }
    }
    /// `on_damage(victim, attacker, amount, info)` from every package that
    /// declares it, in order, each seeing the amount the one before
    /// returned. A failed call leaves the amount as it was. Also the damage
    /// type a hook renamed it to, if one did.
    pub(super) fn package_damage(
        &mut self,
        victim: OwnerId,
        attacker: Option<OwnerId>,
        amount: f32,
        kind: &combat::DamageKind,
        hit: Option<(Vec3, &'static str)>,
    ) -> (f32, Option<String>) {
        let Some(host) = self.packages.as_mut() else {
            return (amount, None);
        };
        if host.in_damage_hook {
            return (amount, None);
        }
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.on_damage)
            .map(|(id, _)| id.clone())
            .collect();
        if hooks.is_empty() {
            return (amount, None);
        }
        host.in_damage_hook = true;
        let mut info = bri_package_runtime::rhai::Map::new();
        info.insert("kind".into(), kind.hook_kind().into());
        info.insert("type".into(), kind.hook_type().to_string().into());
        info.insert("direct".into(), kind.direct().into());
        // The projectile that did it, so rules can tell shots apart when
        // their damage types are shared.
        if let Some(projectile) = kind.projectile() {
            info.insert("projectile".into(), projectile.into());
        }
        // Where a weapon hit (a shot's contact point, a blast's centre) and
        // the part of the body that is.
        if let Some((point, region)) = hit {
            info.insert("region".into(), region.into());
            for (key, value) in ["x", "y", "z"].into_iter().zip(point.to_array()) {
                info.insert(key.into(), Dynamic::from_float(f64::from(value)));
            }
        }
        // How many times a ricocheting shot had turned before it struck.
        if let combat::DamageKind::Weapon { bounces, .. } = kind {
            info.insert("bounces".into(), Dynamic::from_int(i64::from(*bounces)));
        }
        // Which way a shot was travelling, for shields that block by facing.
        if let Some(direction) = kind.direction() {
            for (key, value) in ["dx", "dy", "dz"].into_iter().zip(direction.to_array()) {
                info.insert(key.into(), Dynamic::from_float(f64::from(value)));
            }
        }
        self.damage_hooks(hooks, "on_damage", victim as i64, attacker, amount, info)
    }
    /// `on_vehicle_damage(vehicle, attacker, amount, info)` from every
    /// package that declares it, as `on_damage`. `info` names the part
    /// struck and the damage that destroys it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn package_vehicle_damage(
        &mut self,
        vehicle: u64,
        attacker: Option<OwnerId>,
        amount: f32,
        kind: &str,
        name: &str,
        projectile: Option<&str>,
        part: bri_vehicles::VehiclePart,
        max_health: f32,
        point: Vec3,
    ) -> f32 {
        let Some(host) = self.packages.as_mut() else {
            return amount;
        };
        if host.in_damage_hook {
            return amount;
        }
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.on_vehicle_damage)
            .map(|(id, _)| id.clone())
            .collect();
        if hooks.is_empty() {
            return amount;
        }
        host.in_damage_hook = true;
        let mut info = bri_package_runtime::rhai::Map::new();
        info.insert("kind".into(), kind.into());
        info.insert("type".into(), name.into());
        if let Some(projectile) = projectile {
            info.insert("projectile".into(), projectile.into());
        }
        let part = match part {
            bri_vehicles::VehiclePart::Chassis => "chassis",
            bri_vehicles::VehiclePart::Turret => "turret",
        };
        info.insert("part".into(), part.into());
        info.insert(
            "max_health".into(),
            Dynamic::from_float(f64::from(max_health)),
        );
        for (key, value) in ["x", "y", "z"].into_iter().zip(point.to_array()) {
            info.insert(key.into(), Dynamic::from_float(f64::from(value)));
        }
        let id = i64::try_from(vehicle).unwrap_or(i64::MAX);
        self.damage_hooks(hooks, "on_vehicle_damage", id, attacker, amount, info)
            .0
    }
    /// Run a damage hook in each of `packages` in order, each seeing the
    /// amount the one before returned, with `in_damage_hook` set; a failed
    /// call leaves the amount as it was.
    fn damage_hooks(
        &mut self,
        packages: Vec<String>,
        hook: &str,
        target: i64,
        attacker: Option<OwnerId>,
        amount: f32,
        info: bri_package_runtime::rhai::Map,
    ) -> (f32, Option<String>) {
        let mut amount = amount;
        let mut renamed = None;
        for package in packages {
            let answer = self.run_package(
                &package,
                hook,
                vec![
                    Dynamic::from_int(target),
                    attacker.map_or(Dynamic::UNIT, |a| Dynamic::from_int(a as i64)),
                    Dynamic::from_float(f64::from(amount)),
                    Dynamic::from_map(info.clone()),
                ],
                Budget::Command,
                None,
                None,
                None,
            );
            self.charge_work(&package);
            if let Ok(answer) = answer {
                let (a, t) = self.hook_answer(&package, hook, &answer, amount);
                amount = a;
                renamed = t.or(renamed);
            }
        }
        if let Some(host) = self.packages.as_mut() {
            host.in_damage_hook = false;
        }
        (amount, renamed)
    }
    /// A damage hook's answer: a number replaces `amount` (clamped to 0 to
    /// 100000), `()` keeps it, and a map `#{ amount, type }` may do either
    /// and rename the damage type (`$DamageType::<name>` of the weapons
    /// pack: the kill message a death shows). Anything else keeps it with
    /// a warning.
    fn hook_answer(
        &mut self,
        package: &str,
        hook: &str,
        answer: &Dynamic,
        amount: f32,
    ) -> (f32, Option<String>) {
        let number = |d: &Dynamic| {
            d.as_float()
                .ok()
                .or_else(|| d.as_int().ok().map(|i| i as f64))
        };
        let clamped = |n: f64| {
            if n.is_finite() {
                (n as f32).clamp(0.0, 100_000.0)
            } else {
                amount
            }
        };
        let warn = |session: &mut Self, message: String| {
            if let Some(host) = session.packages.as_mut() {
                note(
                    host,
                    Diagnostic::warning("hook.answer", message).at(package.to_string()),
                );
            }
        };
        if let Some(n) = number(answer) {
            return (clamped(n), None);
        }
        if answer.is_unit() {
            return (amount, None);
        }
        let Some(map) = answer.read_lock::<bri_package_runtime::rhai::Map>() else {
            warn(
                self,
                format!(
                    "{hook} must return a number, #{{ amount, type }} or (), not {}",
                    answer.type_name()
                ),
            );
            return (amount, None);
        };
        let new_amount = map.get("amount").and_then(number).map_or(amount, clamped);
        let named = map
            .get("type")
            .filter(|t| !t.is_unit())
            .map(|t| t.clone().into_string().unwrap_or_default());
        drop(map);
        let named = named.map(|t| self.package_damage_type(package, &t));
        let renamed = match named {
            Some(t) if self.weapons.pack.has_damage_type(&t) => Some(t),
            Some(t) => {
                warn(
                    self,
                    format!("{hook}: no damage type `{t}` in the weapons pack"),
                );
                None
            }
            None => None,
        };
        (new_amount, renamed)
    }
    /// Hurt a package entity: a shot, a blast or a package's `explode`.
    /// Its own package decides first (`on_entity_damage`), and hears of its
    /// death (`on_entity_death`) while it can still be read, before it goes.
    /// `kind` is the hook's `info.kind` (`weapon` or `package`) and `name`
    /// the damage type or the package responsible.
    pub(super) fn damage_entity(
        &mut self,
        id: u64,
        amount: f32,
        attacker: Option<OwnerId>,
        kind: &str,
        name: &str,
    ) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let Some(entity) = host.entities.get(&id) else {
            return;
        };
        if !(amount.is_finite() && amount > 0.0) {
            return;
        }
        let package = entity.package.clone();
        let behaviour = host
            .catalog
            .behaviours()
            .find(|(p, _)| **p == package)
            .map(|(_, b)| (b.on_entity_damage, b.on_entity_death));
        let (asks, hears) = behaviour.unwrap_or((false, false));
        let nested = host.in_damage_hook;
        let mut info = bri_package_runtime::rhai::Map::new();
        info.insert("kind".into(), kind.into());
        info.insert("type".into(), name.into());
        let attacker_arg = || attacker.map_or(Dynamic::UNIT, |a| Dynamic::from_int(a as i64));
        let mut amount = amount.min(100_000.0);
        // Damage the hook's own operations cause is not asked about again.
        if asks && !nested {
            self.packages.as_mut().expect("checked").in_damage_hook = true;
            let answer = self.run_package(
                &package,
                "on_entity_damage",
                vec![
                    Dynamic::from_int(id as i64),
                    attacker_arg(),
                    Dynamic::from_float(f64::from(amount)),
                    Dynamic::from_map(info.clone()),
                ],
                Budget::Command,
                None,
                None,
                Some(id),
            );
            self.charge_work(&package);
            if let Ok(answer) = answer {
                amount = self
                    .hook_answer(&package, "on_entity_damage", &answer, amount)
                    .0;
            }
            if let Some(host) = self.packages.as_mut() {
                host.in_damage_hook = false;
            }
        }
        let Some(entity) = self.packages.as_mut().and_then(|h| h.entities.get_mut(&id)) else {
            return; // the hook removed it
        };
        if amount <= 0.0 {
            return;
        }
        entity.health -= amount;
        if entity.health > 0.0 {
            return;
        }
        if hears {
            let _ = self.run_package(
                &package,
                "on_entity_death",
                vec![
                    Dynamic::from_int(id as i64),
                    attacker_arg(),
                    Dynamic::from_map(info),
                ],
                Budget::Command,
                None,
                None,
                Some(id),
            );
            self.charge_work(&package);
        }
        self.remove_package_entity(id);
    }
    /// A shot's or blast's push on a package entity, as on a player.
    pub(super) fn push_entity(&mut self, id: u64, impulse: Vec3) {
        if let Some(e) = self.packages.as_mut().and_then(|h| h.entities.get_mut(&id))
            && impulse.is_finite()
        {
            e.body.push(impulse / combat::PLAYER_MASS);
        }
    }
    /// Run a one-player hook (`on_loadout`, `on_spawn`, `on_leave`) of every
    /// package whose behaviour `declares` it, for each of `owners`.
    fn deliver_player_hook(
        &mut self,
        owners: VecDeque<OwnerId>,
        declares: fn(&bri_package_runtime::content::Behaviour) -> bool,
        function: &str,
    ) {
        let Some(host) = self.packages.as_ref() else {
            return;
        };
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| declares(b))
            .map(|(id, _)| id.clone())
            .collect();
        if hooks.is_empty() {
            return;
        }
        for owner in owners {
            // All actual MiniGame participants share the policy hooks. Outside
            // games, anchored creatures keep their source-defined equipment.
            if !self.peers.contains_key(&owner) || !self.package_participant(owner) {
                continue;
            }
            for package in &hooks {
                let _ = self.run_package(
                    package,
                    function,
                    vec![Dynamic::from_int(owner as i64)],
                    Budget::Command,
                    None,
                    None,
                    None,
                );
                self.charge_work(package);
            }
        }
    }
    /// `on_bot_ability(bot, kind, ability, target)` of every package that
    /// declares it, in load order: `bot` has wound up its kind's ability
    /// (`BotKind::ability`) and the Add-On says what it does. Whether any
    /// package heard it.
    pub(super) fn package_bot_ability(
        &mut self,
        bot: OwnerId,
        kind: &str,
        ability: &str,
        target: Option<OwnerId>,
    ) -> bool {
        let Some(host) = self.packages.as_ref() else {
            return false;
        };
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.on_bot_ability)
            .map(|(id, _)| id.clone())
            .collect();
        for package in &hooks {
            let _ = self.run_package(
                package,
                "on_bot_ability",
                vec![
                    Dynamic::from_int(bot as i64),
                    Dynamic::from(kind.to_owned()),
                    Dynamic::from(ability.to_owned()),
                    target.map_or(Dynamic::UNIT, |t| Dynamic::from_int(t as i64)),
                ],
                Budget::Command,
                None,
                None,
                None,
            );
            self.charge_work(package);
        }
        !hooks.is_empty()
    }
    /// What a bot noticed (`bots::Report`), told to the hook of every package
    /// that declares it, in load order: `(bot, other)`, or `(bot)` for
    /// running out of ammo, objective outcomes or stalled movement.
    pub(super) fn package_bot_report(&mut self, report: super::bots::Report) {
        let Some(host) = self.packages.as_ref() else {
            return;
        };
        let (hook, other) = report.hook();
        let hears = |b: &bri_package_runtime::content::Behaviour| match hook {
            "on_bot_spotted" => b.on_bot_spotted,
            "on_bot_heard_gunfire" => b.on_bot_heard_gunfire,
            "on_bot_under_fire" => b.on_bot_under_fire,
            "on_bot_sees_grenade" => b.on_bot_sees_grenade,
            "on_bot_friend_died" => b.on_bot_friend_died,
            "on_bot_lost_enemy" => b.on_bot_lost_enemy,
            "on_bot_out_of_ammo" => b.on_bot_out_of_ammo,
            "on_bot_objective_acquired" => b.on_bot_objective_acquired,
            "on_bot_objective_completed" => b.on_bot_objective_completed,
            "on_bot_stalled" => b.on_bot_stalled,
            _ => false,
        };
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| hears(b))
            .map(|(id, _)| id.clone())
            .collect();
        let mut args = vec![Dynamic::from_int(report.bot() as i64)];
        args.extend(other.map(|o| Dynamic::from_int(o as i64)));
        for package in &hooks {
            let _ = self.run_package(
                package,
                hook,
                args.clone(),
                Budget::Command,
                None,
                None,
                None,
            );
            self.charge_work(package);
        }
    }
    fn deliver_deaths(&mut self) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let deaths = std::mem::take(&mut host.deaths);
        let hooks: Vec<String> = host
            .catalog
            .behaviours()
            .filter(|(_, b)| b.on_death)
            .map(|(id, _)| id.clone())
            .collect();
        for (victim, killer) in deaths {
            for package in &hooks {
                let _ = self.run_package(
                    package,
                    "on_death",
                    vec![
                        Dynamic::from_int(victim as i64),
                        killer.map_or(Dynamic::UNIT, |k| Dynamic::from_int(k as i64)),
                    ],
                    Budget::Command,
                    None,
                    None,
                    None,
                );
                self.charge_work(package);
            }
        }
    }

    /// Each package entity's variables (tests, tools).
    pub fn package_entity_vars(&self) -> Vec<(u64, BTreeMap<String, serde_json::Value>)> {
        self.packages
            .as_ref()
            .map(|h| {
                h.entities
                    .iter()
                    .map(|(id, e)| (*id, e.vars.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn package_entities(&self) -> Vec<EntityInfo> {
        self.packages
            .as_ref()
            .map(|h| {
                h.entities
                    .iter()
                    .map(|(id, e)| EntityInfo {
                        id: *id,
                        kind: e.kind.clone(),
                        model: e.model.clone(),
                        position: e.body.state().feet,
                        yaw: e.body.state().yaw,
                        scale: e.scale,
                        label: e.label.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    /// Every value the Add-Ons keep, hidden ones included (a match
    /// recording's digest).
    pub fn package_store(&self) -> Option<&Store> {
        self.packages.as_ref().map(|h| &h.store)
    }
    /// Package state every client receives: keys visible to everyone.
    pub fn package_state(&self) -> PackageStateView {
        self.package_view(None)
    }
    /// Package state one client receives: keys visible to everyone, plus
    /// that player's own keys visible to their owner.
    /// Changes whenever any client's `package_state_for` may have changed,
    /// apart from players joining or leaving, so a host can skip rebuilding
    /// and comparing every view when nothing did.
    pub fn package_state_revision(&self) -> u64 {
        self.package_revision
    }
    pub fn package_state_for(&self, viewer: OwnerId) -> PackageStateView {
        self.package_view(Some(viewer))
    }
    fn package_view(&self, viewer: Option<OwnerId>) -> PackageStateView {
        let Some(host) = self.packages.as_ref() else {
            return PackageStateView::default();
        };
        let mut view = PackageStateView::default();
        for (id, behaviour) in host.catalog.behaviours() {
            // Every running package has a namespace, even before it stores
            // anything: clients read the keys as "this server runs it" and
            // show an Add-On's HUD only then.
            let Some(ns) = host.store.namespace(id) else {
                view.packages.insert(id.clone(), NamespaceView::default());
                continue;
            };
            let public_global: BTreeMap<_, _> = ns
                .global
                .iter()
                .filter(|(k, _)| {
                    behaviour
                        .state
                        .global
                        .get(*k)
                        .is_some_and(|d| d.visible == Visible::Everyone)
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            // Bots are players: what an Add-On shows of a player (the
            // Gravity Gun's beam) shows of a bot as well.
            let mut players = BTreeMap::new();
            for owner in self.peers.keys() {
                if let Some(values) = ns.players.get(&self.player_key(*owner)) {
                    let public: BTreeMap<_, _> = values
                        .iter()
                        .filter(|(k, _)| {
                            behaviour.state.player.get(*k).is_some_and(|d| {
                                d.visible == Visible::Everyone
                                    || (d.visible == Visible::Owner && viewer == Some(*owner))
                            })
                        })
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    if !public.is_empty() {
                        players.insert(*owner, public);
                    }
                }
            }
            view.packages.insert(
                id.clone(),
                NamespaceView {
                    global: public_global,
                    players,
                },
            );
        }
        view
    }
    /// The server-side value of a player's package state (tests, tools).
    pub fn package_value(
        &self,
        package: &str,
        owner: OwnerId,
        key: &str,
    ) -> Option<serde_json::Value> {
        self.package_player_value(owner, package, key).cloned()
    }
    /// Everything a host saves to resume this package world.
    pub fn package_save(&self) -> Option<PackageSave> {
        let host = self.packages.as_ref()?;
        Some(PackageSave {
            schema_version: PACKAGE_SAVE_SCHEMA,
            store: host.store.persistent(&host.catalog),
            world: host.world.as_ref().map(|w| WorldSave {
                provider: w.provider.clone(),
                seed: w.seed,
                removed: w.removed.clone(),
                added: w.added.iter().fold(BTreeMap::new(), |mut out, (p, m)| {
                    out.entry(w.def.materials[*m].id.clone())
                        .or_insert_with(Vec::new)
                        .push(*p);
                    out
                }),
            }),
        })
    }
    /// Read every running Add-On's rules script from its folder again and
    /// swap in the ones that changed, without hosting again. State, host
    /// data, settings, creatures and cooldowns carry on as they are: only
    /// the functions change, and the next hook runs the new ones. The
    /// scripts are checked together first; any problem keeps every old
    /// script and is returned. `behaviour.json` and other files are not
    /// read again. Returns the Add-Ons whose rules changed.
    pub fn reload_rules(&mut self) -> Result<Vec<String>, Vec<Diagnostic>> {
        let Some(host) = self.packages.as_mut() else {
            return Ok(Vec::new());
        };
        let mut catalog = (*host.catalog).clone();
        let mut changed = Vec::new();
        let mut problems = Vec::new();
        for (id, package) in &mut catalog.packages {
            match package.reread_scripts() {
                Ok(files) if files.is_empty() => {}
                Ok(files) => {
                    for (file, source) in files {
                        package.set_script(&file, source);
                    }
                    changed.push(id.clone());
                }
                Err(problem) => {
                    problems.push(Diagnostic::error("script.reload", problem).at(id.clone()));
                }
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        if changed.is_empty() {
            return Ok(changed);
        }
        let runtime = Runtime::compile(&catalog)?;
        for diagnostic in runtime.unknown_calls() {
            note(host, diagnostic);
        }
        host.runtime = runtime;
        host.catalog = Arc::new(catalog);
        Ok(changed)
    }

    /// `/reloadrules`, typed by `owner`: only the host, whose computer
    /// holds the Add-Ons' files.
    fn reload_rules_command(&mut self, owner: OwnerId) -> Vec<String> {
        if !self.admin.rank(owner).1 {
            return vec![
                "Only the host reloads rules: the Add-Ons' files are on the host's computer."
                    .into(),
            ];
        }
        match self.reload_rules() {
            Ok(changed) if changed.is_empty() => vec!["No rules changed.".into()],
            Ok(changed) => vec![format!(
                "Reloaded the rules of {}. State carries on as it was.",
                changed.join(", ")
            )],
            Err(problems) => std::iter::once("Rules not reloaded; the old ones still run:".into())
                .chain(problems.iter().map(ToString::to_string))
                .collect(),
        }
    }

    /// Package problems since the last call, oldest first (at most the
    /// last [`MAX_UNHEARD`]): what the host records as Add-On health.
    pub fn take_package_problems(&mut self) -> Vec<Diagnostic> {
        self.packages
            .as_mut()
            .map(|h| h.untaken.drain(..).collect())
            .unwrap_or_default()
    }
    /// Tell what went wrong in Add-Ons' scripts since the last tick (a
    /// script error, a refused or failed operation such as a bot that could
    /// not join): to the log, and in chat to each admin, once a minute per
    /// Add-On and kind of problem. Each is also kept for
    /// [`Self::take_package_problems`].
    pub(super) fn tell_package_problems(&mut self) {
        let tick = self.simulation.state().tick;
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        if host.unheard.is_empty() {
            return;
        }
        let mut lines = Vec::new();
        for d in std::mem::take(&mut host.unheard) {
            let package = d
                .location
                .as_deref()
                .and_then(|l| l.split('/').next())
                .unwrap_or("?")
                .to_owned();
            let key = (package.clone(), d.code.clone());
            let due = host
                .told
                .get(&key)
                .is_none_or(|at| tick >= at.saturating_add(TELL_EVERY));
            if due {
                if host.told.len() >= MAX_DIAGNOSTICS {
                    host.told
                        .retain(|_, at| tick < at.saturating_add(TELL_EVERY));
                }
                host.told.insert(key, tick);
                lines.push(format!("Add-On {package}: {}", d.message));
            }
            if host.untaken.len() == MAX_UNHEARD {
                host.untaken.pop_front();
            }
            host.untaken.push_back(d);
        }
        if lines.is_empty() {
            return;
        }
        let admins: Vec<OwnerId> = self
            .peers
            .iter()
            .filter(|(owner, p)| {
                !self.bots.is_bot(**owner)
                    && (self.admin.rank(**owner).0
                        || self
                            .minigames
                            .player(p.combat.player)
                            .is_ok_and(|m| m.admin))
            })
            .map(|(owner, _)| *owner)
            .collect();
        for line in lines {
            bri_console::warn(&line);
            for admin in &admins {
                self.notify(
                    *admin,
                    Notice::Chat(format!("{}{line}", combat::color_code(0))),
                );
            }
        }
    }
    /// Recent package problems, newest last.
    pub fn package_diagnostics(&self) -> Vec<Diagnostic> {
        self.packages
            .as_ref()
            .map(|h| h.diagnostics.iter().cloned().collect())
            .unwrap_or_default()
    }
    /// Counts for tools and soak reports.
    pub fn package_stats(&self) -> PackageStats {
        let Some(host) = self.packages.as_ref() else {
            return PackageStats::default();
        };
        PackageStats {
            entities: host.entities.len(),
            chunks: host.world.as_ref().map_or(0, |w| w.chunks.len()),
            voxels: host.world.as_ref().map_or(0, |w| w.voxels.len()),
            removed_voxels: host.world.as_ref().map_or(0, |w| w.removed.len()),
            diagnostics: host.diagnostics.len(),
        }
    }
    /// How many script snapshots (the tick view or a hook's own) the
    /// session has built so far: a work count for tests.
    pub fn package_snapshots(&self) -> u64 {
        self.package_snapshots
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Script time per package since the last call, then start again. Only
    /// packages whose scripts ran appear.
    pub fn take_package_script_time(&mut self) -> BTreeMap<String, std::time::Duration> {
        self.packages
            .as_mut()
            .map(|h| std::mem::take(&mut h.script_time))
            .unwrap_or_default()
    }
    /// The generated voxel a brick draws, as (voxel, material id).
    pub fn package_voxel(&self, brick: BrickId) -> Option<([i64; 3], String)> {
        let world = self.packages.as_ref()?.world.as_ref()?;
        let v = world.voxels.get(&brick)?;
        Some((v.position, world.def.materials[v.material].id.clone()))
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageStats {
    pub entities: usize,
    pub chunks: usize,
    pub voxels: usize,
    pub removed_voxels: usize,
    pub diagnostics: usize,
}

/// The diagnostic for a `require`d operation the engine will not carry out
/// before the call takes effect: nothing of the call is kept.
/// One package's share of a script call: the calling package's own, or
/// that of an Add-On whose exports it called.
struct Part {
    package: String,
    input: Namespace,
    state: Namespace,
    ops: Vec<bri_package_runtime::Op>,
    required: BTreeSet<usize>,
    entity_vars: script::EntityVars,
    output: Vec<String>,
    events: Vec<script::Emitted>,
}

/// Check one part of a call as its own package's: only declared keys
/// written, within the state budgets, every operation allowed by that
/// package's capabilities and on entities it owns. Returns how many bytes
/// its state grew by.
fn vet_part(host: &PackageHost, part: &Part, function: &str) -> Result<isize, Diagnostic> {
    let package = part.package.as_str();
    let (input, outcome) = (&part.input, &part.state);
    // A call may only write declared keys. Keys it left as they were (a
    // save from an older version of the package, say) are kept, not
    // blamed on this call.
    let schema = host
        .catalog
        .packages
        .get(package)
        .and_then(|p| p.behaviour.as_ref())
        .map(|b| b.state.clone())
        .unwrap_or_default();
    let undeclared = outcome
        .global
        .iter()
        .find(|(k, v)| !schema.global.contains_key(*k) && input.global.get(*k) != Some(v))
        .map(|(k, _)| k)
        .or_else(|| {
            outcome.players.iter().find_map(|(player, m)| {
                let before = input.players.get(player);
                m.iter()
                    .find(|(k, v)| {
                        !schema.player.contains_key(*k) && before.and_then(|b| b.get(*k)) != Some(v)
                    })
                    .map(|(k, _)| k)
            })
        });
    if let Some(key) = undeclared {
        return Err(Diagnostic::error(
            "state.undeclared",
            format!("{function} wrote {package}'s state key `{key}`, which its behaviour does not declare"),
        )
        .at(package.to_string())
        .hint("declare every state key under behaviour.json `state`"));
    }
    // State is budgeted per player, per package and in total, and only
    // growth is refused, so a call can always shrink state (W7).
    let mut growth = 0_isize;
    let mut over = None;
    if outcome.global != input.global {
        let (before, after) = (
            state::stored_size(&input.global),
            state::stored_size(&outcome.global),
        );
        growth += after as isize - before as isize;
        if after > before && after > state::MAX_GLOBAL_STATE_BYTES {
            over = Some(format!(
                "{function} would grow {package}'s server-wide state to {after} bytes; the limit is {}",
                state::MAX_GLOBAL_STATE_BYTES
            ));
        }
    }
    let empty = BTreeMap::new();
    for (player, values) in &outcome.players {
        let old = input.players.get(player).unwrap_or(&empty);
        if old == values {
            continue;
        }
        let (before, after) = (state::stored_size(old), state::stored_size(values));
        growth += after as isize - before as isize;
        if after > before && after > state::MAX_PLAYER_STATE_BYTES {
            over = Some(format!(
                "{function} would grow a player's {package} state to {after} bytes; the limit is {}",
                state::MAX_PLAYER_STATE_BYTES
            ));
        }
    }
    for (player, values) in &input.players {
        if !outcome.players.contains_key(player) {
            growth -= state::stored_size(values) as isize;
        }
    }
    if let Some(message) = over {
        return Err(Diagnostic::error("state.budget", message)
            .at(package.to_string())
            .hint("keep per-player state small; store counts, not logs"));
    }
    let capabilities = host
        .catalog
        .packages
        .get(package)
        .map(|p| p.manifest.capabilities.clone())
        .unwrap_or_default();
    for op in &part.ops {
        let owned = perform::entity(op).is_none_or(|entity| {
            host.entities
                .get(&entity)
                .is_some_and(|e| e.package == package)
        });
        authorize(package, &capabilities, op)?;
        if !owned {
            return Err(Diagnostic::error(
                "op.not_owner",
                format!(
                    "{} targets an entity this package does not own",
                    bri_package_runtime::ops::op_name(op)
                ),
            )
            .at(package.to_string()));
        }
    }
    Ok(growth)
}

fn required_failed(
    package: &str,
    function: &str,
    op: &bri_package_runtime::Op,
    error: &anyhow::Error,
) -> Diagnostic {
    Diagnostic::error(
        "op.required",
        format!(
            "{function}: required {} cannot be done ({error:#}); nothing of this call was kept",
            bri_package_runtime::ops::op_name(op)
        ),
    )
    .at(package.to_string())
    .hint("check player(p).tools or the brick before charging, or tell the player why not")
}

/// The most a blast's kill radius deals: more than any health.
const LETHAL: f32 = 10_000.0;
/// What a blast `d` from its centre deals: `damage` falling off to nothing
/// at `radius`, and a lethal hit within `kill_radius`.
fn blast_damage(d: f32, radius: f32, damage: f32, kill_radius: f32) -> f32 {
    if d < kill_radius {
        LETHAL
    } else if radius > 0.0 {
        (damage * (1.0 - d / radius)).max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod allowance_tests {
    use super::Allowance;

    /// A check peeks at a share without recording the refill, and must see
    /// what the spend that follows it will.
    #[test]
    fn peeking_agrees_with_asking_and_changes_nothing() {
        let mut a = Allowance::<String>::new(4, 4, 10);
        let key = "kit".to_string();
        assert_eq!(a.peek(&key, 0), 4);
        for tick in [0, 3, 40] {
            a.spend(&key, tick, 3);
            for later in [tick, tick + 1, tick + 7, tick + 500] {
                let peeked = a.peek(&key, later);
                let before = a.levels.clone();
                assert_eq!(a.peek(&key, later), peeked);
                assert_eq!(a.levels, before, "peeking recorded something");
                let mut copy = Allowance::<String> {
                    levels: before,
                    ..Allowance::new(4, 4, 10)
                };
                assert_eq!(copy.available(&key, later), peeked, "tick {later}");
            }
        }
    }
}

#[cfg(test)]
mod archetype_tests {
    /// An Add-On's archetype JSON sets how its body looks while it moves:
    /// the clip and sound for each controller intent and the speed its
    /// locomotion clips play at.
    #[test]
    fn an_archetype_names_its_intent_clips_sounds_and_clip_speeds() -> anyhow::Result<()> {
        let def: bri_package_runtime::content::ArchetypeDef =
            serde_json::from_value(serde_json::json!({
                "schema_version": 1, "name": "Plumber",
                "intent_clips": { "11": "triple" },
                "intent_sounds": { "11": "plumber:sound/yahoo" },
                "ground_speeds": { "run": 9.0 },
                "crouch_composition": "locomotion",
                "max_time_scale": 2.0
            }))?;
        def.validate()?;
        let a = super::archetype(
            &crate::archetype::Archetypes::default(),
            "plumber:archetype/plumber",
            &def,
            &Default::default(),
        )?;
        assert_eq!(a.look.intent_clips[&11], "triple");
        assert_eq!(a.look.intent_sounds[&11], "plumber:sound/yahoo");
        assert_eq!(a.look.ground_speeds["run"], 9.0);
        assert_eq!(a.look.max_time_scale, 2.0);
        assert_eq!(
            a.look.crouch_composition,
            bri_content::body::CrouchComposition::Locomotion
        );
        let roundtrip: crate::archetype::Archetype =
            serde_json::from_value(serde_json::to_value(&a)?)?;
        assert_eq!(roundtrip.look.crouch_composition, a.look.crouch_composition);
        assert_eq!(
            crate::archetype::Archetypes::default()
                .resolve(Default::default())
                .look
                .crouch_composition,
            bri_content::body::CrouchComposition::Overlay
        );
        let bad: bri_package_runtime::content::ArchetypeDef =
            serde_json::from_value(serde_json::json!({
                "schema_version": 1, "ground_speeds": { "jump": 9.0 }
            }))?;
        assert!(bad.validate().is_err());
        Ok(())
    }

    #[test]
    fn a_blast_kills_within_its_kill_radius_and_falls_off_beyond_it() {
        assert_eq!(super::blast_damage(1.0, 10.0, 150.0, 2.0), super::LETHAL);
        assert_eq!(super::blast_damage(5.0, 10.0, 150.0, 2.0), 75.0);
        assert_eq!(super::blast_damage(12.0, 10.0, 150.0, 2.0), 0.0);
        assert_eq!(super::blast_damage(1.0, 0.0, 150.0, 2.0), super::LETHAL);
    }
}

#[cfg(test)]
mod sound_tests {
    use super::*;

    #[test]
    fn an_archetypes_footfall_marks_reach_its_sounds() {
        let from: bri_package_runtime::content::ArchetypeSounds =
            serde_json::from_value(serde_json::json!({
                "footsteps": ["a:step"], "fps": 30.0, "takeoff_on_surface": true, "postures": { "crouch": "a:down" },
                "step_noise": 0.1, "land_noise": { "factor": 0.5, "jump_floor": 150.0 },
                "contacts": { "*": { "effect": "a:dust", "decal": { "texture": "a:foot", "size": 0.4, "seconds": 20 } } },
                "steps": { "Run_F": [ { "frame": 4, "foot": "foot_l", "sound": "a:climb", "volume": 0.9, "radius": 150 }, { "seconds": 0.5 } ] }
            }))
            .unwrap();
        let mut sounds = crate::archetype::Sounds::default();
        apply_sounds(&mut sounds, &from);
        assert_eq!(sounds.fps, Some(30.0));
        let marks = &sounds.steps["run_f"];
        assert_eq!(marks.len(), 2);
        assert_eq!(sounds.step_time(&marks[0]), Some(4.0 / 30.0));
        assert_eq!(marks[0].foot.as_deref(), Some("foot_l"));
        assert!(sounds.takeoff_on_surface);
        assert_eq!(sounds.postures["crouch"], "a:down");
        assert_eq!(sounds.step_noise, Some(0.1));
        // Falling at the jump speed is the factor; the floor keeps slow jumpers honest.
        assert_eq!(sounds.land_noise_for(300.0, 300.0), 0.5);
        assert_eq!(sounds.land_noise_for(150.0, 10.0), 0.5);
        assert_eq!(sounds.land_noise_for(900.0, 300.0), 1.0);
        assert_eq!(marks[0].sound.as_deref(), Some("a:climb"));
        assert_eq!((marks[0].volume, marks[0].radius), (Some(0.9), Some(150.0)));
        let contact = sounds.contact_on("sand").expect("any other surface");
        assert_eq!(contact.effect.as_deref(), Some("a:dust"));
        assert_eq!(contact.decal.as_ref().map(|d| d.color), Some([1.0; 4]));
    }
}

mod voice;
