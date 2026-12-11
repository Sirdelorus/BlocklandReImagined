//! The sandboxed server script runtime (a Rhai prototype, not a commitment).
//!
//! A script is a set of functions. The engine calls them with a read-only
//! snapshot of the game; a script reads that snapshot, edits its own
//! package's state and entity variables, and asks for operations. Nothing a
//! script does touches the game directly: the engine commits the state and
//! applies the operations afterwards, through [`crate::ops::authorize`].
//!
//! Sandbox: no file, network, clock, module or `eval` access; a fixed
//! operation budget per call; bounded strings, arrays, maps, call depth and
//! operation count. A failing or over-budget call changes nothing.
use crate::manifest::location;
use crate::ops;
use crate::ops::{FillPaint, ObjectRef, Op, SoundAt, TempLook, VehiclePaint, WorldShape};
use crate::state::{Namespace, PlayerKey, check_value};
use bri_console::Clamp;
use bri_package::diag::Diagnostic;
use rhai::{AST, Array, Dynamic, Engine, EvalAltResult, INT, Map};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod bots;
mod games;
pub mod interop;
mod ledges;
mod lint;
mod math;
mod movers;
mod physics;
pub mod view;
mod volumes;
pub use bots::BotKindView;
pub use games::{BrickView, DropView, MAX_BRICKS_LISTED, MinigameView, TeamView, brick_map};
pub use interop::{Emitted, Nested};
pub use ledges::{Ledge, LedgeProbe};
pub use movers::MoverInfo;
use view::{Of, view_in};
pub use volumes::{RegionInfo, VolumeInfo};

/// Operation budgets per kind of call.
#[derive(Debug, Clone, Copy)]
pub enum Budget {
    Command,
    Think,
    Tick,
    Generate,
    Objective,
}
impl Budget {
    pub fn operations(self) -> u64 {
        match self {
            Self::Command => 200_000,
            Self::Think => 100_000,
            Self::Tick => 400_000,
            // One chunk is generated per tick, so its budget fits a tick.
            Self::Generate => 400_000,
            Self::Objective => 20_000,
        }
    }
}
const MAX_OPS_PER_CALL: usize = 1024;
const MAX_OUTPUT_LINES: usize = 32;
/// Most bytes of text one script value holds: Rhai counts all the strings
/// inside an array or map together, not each string, so a list or map of
/// text is held to this as a whole: what the host hands a script must not
/// grow with the content or the Add-Ons running (a map's keys are not
/// counted, so keyed sets travel as maps).
pub const MAX_SCRIPT_TEXT: usize = 4096;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerView {
    pub id: u64,
    pub key: PlayerKey,
    pub name: String,
    pub position: [f32; 3],
    pub alive: bool,
    pub admin: bool,
    /// A super admin (`isSuperAdmin`).
    #[serde(default)]
    pub super_admin: bool,
    /// The server's host (`isHost`): the player on a listen server's own
    /// computer.
    #[serde(default)]
    pub host: bool,
    /// The mini-game inviting them, if any (`minigameInvitePending`).
    #[serde(default)]
    pub invite: Option<u64>,
    /// Where the player sees from, and the unit direction they look.
    #[serde(default)]
    pub eye: [f32; 3],
    #[serde(default)]
    pub look: [f32; 3],
    /// The unit direction they actually see through their view: body heading
    /// plus any free-look head turn (holding freelook swings this up to ~172
    /// deg off `look`; it springs back when released). Equals `look`
    /// otherwise.
    #[serde(default)]
    pub true_look: [f32; 3],
    /// Their control object's transform (`getControlObject().getTransform()`):
    /// a free or path camera's eye and heading while one has control, else
    /// the body's eye and heading. Yaw and pitch in radians.
    #[serde(default)]
    pub camera: [f32; 3],
    #[serde(default)]
    pub camera_yaw: f32,
    #[serde(default)]
    pub camera_pitch: f32,
    #[serde(default)]
    pub velocity: [f32; 3],
    /// The item in their hand (`namespace:weapon/name`), or empty.
    #[serde(default)]
    pub item: String,
    /// The minigame they play in, if any.
    #[serde(default)]
    pub minigame: Option<u64>,
    #[serde(default)]
    pub health: f32,
    #[serde(default)]
    pub max_health: f32,
    /// What they are: an archetype id (`package:archetype/name`, or
    /// `v20.player.<datablock>`).
    #[serde(default)]
    pub archetype: String,
    #[serde(default)]
    pub crouched: bool,
    /// Whether the jet button is held, whatever the body or the tool in hand
    /// makes of it (an aim-down-sights gun takes it as its aim).
    #[serde(default)]
    pub jet_held: bool,
    /// Standing on something (not falling or jumping).
    #[serde(default)]
    pub grounded: bool,
    /// Lying prone (`set_prone`); a prone body is also `crouched`.
    #[serde(default)]
    pub prone: bool,
    /// Holding a ledge's edge in a hang (`start_hang`): gravity is off,
    /// the move keys run the wall, and `on_climb_end` comes with its end.
    #[serde(default)]
    pub hanging: bool,
    /// How much of the body sits in water or other liquid (0 to 1): the
    /// deepest coverage over all liquids this tick, map waters and brick
    /// waters alike; riders report dry.
    #[serde(default)]
    pub liquid: f32,
    /// Seated on a vehicle or riding another player.
    #[serde(default)]
    pub mounted: bool,
    /// A player/bot mount, independently of whether the actor sits in a vehicle.
    #[serde(default)]
    pub mount: Option<u64>,
    /// The current body's model identity, for package-authored physical policy.
    #[serde(default)]
    pub model: String,
    /// The brain's authored kind, independently of its current body. Empty for humans.
    #[serde(default)]
    pub bot_kind: String,
    /// Body scale (1 for a normal body).
    #[serde(default)]
    pub scale: f32,
    /// The middle of their body (`getWorldBoxCenter`).
    #[serde(default)]
    pub center: [f32; 3],
    /// Their selected tool slot (`currTool`), from 0.
    #[serde(default)]
    pub slot: Option<u64>,
    /// The image in their hand (`getMountedImage(0)`) and the name of the
    /// state it is in (`getImageState(0)`), or empty.
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub image_state: String,
    /// The palette index of the colour their spray can last picked.
    #[serde(default)]
    pub paint: u8,
    /// The FX can they last picked (`serverCmdUseFXCan`'s index, from 0),
    /// or `None` when it was a colour can.
    #[serde(default)]
    pub fx_can: Option<u8>,
    /// Whether they may paint now: their minigame's painting rule
    /// (`enablePainting`), or true outside minigames.
    #[serde(default)]
    pub may_paint: bool,
    /// Where the image in their hand fires from (`getMuzzlePoint(0)`), or
    /// the eye when they hold nothing.
    #[serde(default)]
    pub muzzle: [f32; 3],
    /// Each tool slot's item id, empty for an empty slot (`%obj.tool[%i]`).
    #[serde(default)]
    pub tools: Vec<String>,
    /// The magazine of the gun in their hand, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magazine: Option<MagazineView>,
    /// Rounds in reserve of each ammo they have had, by ammo name; `None`
    /// never runs out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reserves: BTreeMap<String, Option<u32>>,
    /// The team of their mini-game they play for, if it has teams.
    #[serde(default)]
    pub team: Option<u64>,
    /// Their mini-game score (0 outside mini-games).
    #[serde(default)]
    pub score: i64,
    /// A bot (an `AIPlayer`), not a connected player.
    #[serde(default)]
    pub bot: bool,
    /// A bot's spawn brick's owner (`%bot.spawnBrick.client`), if any.
    #[serde(default)]
    pub bot_owner: Option<u64>,
    /// The brick that spawned this bot, if any.
    #[serde(default)]
    pub bot_brick: Option<u64>,
    /// The explicit Team choice on that spawn brick, if set.
    #[serde(default)]
    pub bot_spawn_team: Option<u64>,
    /// The package whose rules added this bot (`add_bot`), if a rule did
    /// rather than a spawn brick.
    #[serde(default)]
    pub spawner: Option<String>,
    /// An Add-On marked this body exempt from NPC reaction sounds
    /// (`set_bot_voice_muted`): the reactions check it before cueing one.
    #[serde(default)]
    pub voice_muted: bool,
    /// The player this one rides (`getObjectMount`), and on which of its
    /// mount points.
    #[serde(default)]
    pub riding: Option<(u64, u8)>,
    /// Copy work of theirs goes on over the next ticks (a big selection,
    /// plant, cut, paint, wrench, undo or load; `cancel_copy` stops it).
    #[serde(default)]
    pub copy_working: bool,
    /// The image worn in the emote slot (`getMountedImage(3)`), empty for
    /// none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub emote: String,
    /// The copy they hold from a duplicator (`copy_build`, `load_copy`):
    /// the Add-On that took it and its bricks.
    #[serde(default)]
    pub copy: Option<(String, u64)>,
    /// They hold bricks with a ghost brick out, where it would plant.
    #[serde(default)]
    pub ghost: bool,
}
/// A held gun's magazine and the reserve that fills it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MagazineView {
    /// The item whose magazine it is.
    pub item: String,
    pub rounds: u32,
    pub size: u32,
    /// Its ammo type, shared by every gun that loads the same rounds.
    pub ammo: String,
    /// Rounds of that ammo in reserve; `None` never runs out.
    pub reserve: Option<u32>,
    pub reloading: bool,
}
/// An accepted human connection, independently of whether it has a body.
/// A loading minigame is an authorized entry destination, not membership.
#[derive(Debug, Clone)]
pub struct ConnectionView {
    pub id: u64,
    pub name: String,
    pub loading: bool,
    pub minigame: Option<u64>,
    pub team: Option<u32>,
    pub alive: Option<bool>,
    pub position: Option<[f32; 3]>,
}
/// Live questions a script may ask the engine during a call. They read the
/// world as it is when the call runs: a call's own operations apply after it
/// returns, so a brick it removes still stops its rays.
pub trait World {
    fn connection(&self, _owner: u64) -> Option<ConnectionView> {
        None
    }
    /// The first thing a ray meets within `range` of `from` along the unit
    /// `direction`, passing through the body of the player `ignore`.
    fn raycast(
        &self,
        from: [f32; 3],
        direction: [f32; 3],
        range: f32,
        ignore: Option<u64>,
    ) -> Option<RayHit>;
    /// How long the sound profile `profile` plays, in seconds, when its
    /// pack says.
    fn sound_seconds(&self, _profile: &str) -> Option<f32> {
        None
    }
    /// The music loops this server offers to sound bricks, as (profile id,
    /// display name), in catalog order.
    fn music_tracks(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The map's keyed movers (doors), in map order.
    fn movers(&self) -> Vec<MoverInfo> {
        Vec::new()
    }
    /// The movers whose collision lies within `reach` of player `player`'s
    /// body (touching it, for a reach of a hair), nearest first.
    fn movers_near(&self, _player: u64, _reach: f32) -> Vec<String> {
        Vec::new()
    }
    /// The shown movers whose collision lies within `radius` of `at`, as
    /// (id, distance, nearest point of it), nearest first.
    fn movers_within(&self, _at: [f32; 3], _radius: f32) -> Vec<(String, f32, [f32; 3])> {
        Vec::new()
    }
    /// The map's volumes holding the world point `at`, highest priority
    /// first and then in map order.
    fn volumes_at(&self, _at: [f32; 3]) -> Vec<VolumeInfo> {
        Vec::new()
    }
    /// The map's spatial partition and package-authored properties at a point.
    /// None means no authored partition, not an inferred outdoor region.
    fn map_region_at(&self, _at: [f32; 3]) -> Option<RegionInfo> {
        None
    }
    /// The ledge player `player` faces, looked for as `probe` says
    /// (`ledge_at`), or `None` when there is none.
    fn ledge(&self, _player: u64, _probe: &LedgeProbe) -> Option<Ledge> {
        None
    }
    /// Whether a box of half extents `half` centred on `at` touches nothing
    /// that never moves (the map, bricks): `fits`.
    fn fits(&self, _half: [f32; 3], _at: [f32; 3]) -> bool {
        false
    }
    /// Whether the minigame and trust rules let player `by` hurt `target`
    /// (`minigameCanDamage`).
    fn can_damage(&self, by: u64, target: ObjectRef) -> bool;
    /// The box brick `brick` fills (its grid cells), lowest corner first.
    fn brick_box(&self, brick: u64) -> Option<([f32; 3], [f32; 3])>;
    /// The generated world's voxel that `brick` is: its voxel coordinates
    /// and material id.
    fn voxel(&self, brick: u64) -> Option<([i64; 3], String)>;
    /// Whether a voxel could be placed at voxel coordinates `position`
    /// now: inside the world, its chunk generated, and nothing in the way.
    fn can_place_voxel(&self, position: [i64; 3]) -> bool;
    /// Up to `limit` bricks of definition `kind`, lowest id first.
    fn bricks_of(&self, _kind: &str, _limit: usize) -> Vec<BrickView> {
        Vec::new()
    }
    fn brick(&self, _brick: u64) -> Option<BrickView> {
        None
    }
    /// The first brick named `name` (case-insensitive), or none. Rarely
    /// called; a whole-world scan is fine at that rate.
    fn brick_by_name(&self, _name: &str) -> Option<BrickView> {
        None
    }
    /// The value a package keeps on `brick` as `key` (`set_brick_field`):
    /// the calling package's own key, or `namespace:key` for another's.
    fn brick_field(&self, _brick: u64, _key: &str) -> Option<serde_json::Value> {
        None
    }
    /// The world's paint palette, RGBA from 0 to 1, by colour index.
    fn palette(&self) -> Vec<[f32; 4]> {
        Vec::new()
    }
    /// The server's avatar pack choices, in the pack's order (v20's list
    /// positions): each part slot's (`hat`, `pack`, ...), `face` and
    /// `decal`, and `accents.<hat>` for the accents each hat wears
    /// (`$accentsAllowed`). Empty when the server has no avatar pack.
    fn avatar_choices(&self) -> BTreeMap<String, Vec<String>> {
        BTreeMap::new()
    }
    /// The items the calling package put in the world with `drop_item`
    /// that still lie there.
    fn drops(&self) -> Vec<DropView> {
        Vec::new()
    }
    /// Bricks whose box overlaps the box from `min` to `max`, at most
    /// `limit` of them (`InitContainerBoxSearch`).
    fn bricks_in(&self, _min: [f32; 3], _max: [f32; 3], _limit: usize) -> Vec<u64> {
        vec![]
    }
    /// Whether a rule acting for `caller` may remove brick `brick`, or
    /// plant into its build (`miniGameCanDamage` with the trust rules).
    fn can_edit(&self, _caller: Option<u64>, _brick: u64) -> bool {
        false
    }
    /// How far player `actor` is trusted with `builder`'s bricks
    /// (`getTrustLevel`): 0 none, 1 build, 2 full, 3 their own.
    fn trust_level(&self, _actor: u64, _builder: u64) -> u8 {
        0
    }
    /// Whether a copy by `player` under `rule` would take brick `brick`
    /// (the trust a copy checks, [`crate::ops::CopyRule`]).
    fn may_copy(&self, _player: u64, _brick: u64, _rule: crate::ops::CopyRule) -> bool {
        false
    }
    /// Whether a brick of `kind` turned `turns` quarter turns would fit
    /// centred at `position` now (snapped to the grid as `plant_brick`
    /// does): nothing in the way, inside the world.
    fn can_plant(&self, _kind: &str, _position: [f32; 3], _turns: u8) -> bool {
        false
    }
    /// Which part of player `player` a hit at `point` strikes
    /// (`getDamageLocation`): `"head"`, `"torso"` or `"legs"`, or `None`
    /// for no living player.
    fn hit_region(&self, _player: u64, _point: [f32; 3]) -> Option<&'static str> {
        None
    }
    /// An Add-On setting of mini-game `game` (or of its team `team`), or
    /// a server-wide one (no game): `key` is the calling package's own or
    /// `namespace:key`. Its value, or its default when nobody changed it;
    /// an error names what is wrong (no such game, team or setting).
    fn setting(
        &self,
        _game: Option<u64>,
        _team: Option<u64>,
        _key: &str,
    ) -> Result<bri_package::setting::SettingValue, String> {
        Err("this host has no Add-On settings".into())
    }
    /// An Add-On setting's value as players read it: `True`/`False`, a
    /// list choice's name, an item's or player type's name, a number or
    /// the text (Slayer's `getDisplayValue`).
    fn setting_text(&self, _game: u64, _team: Option<u64>, _key: &str) -> Result<String, String> {
        Err("this host has no Add-On settings".into())
    }
    /// How an Add-On setting is declared (`key` as [`World::setting`]):
    /// its title, category, scope, kind, and whether changing it is
    /// announced (`quiet`) or resets the game (`resets`). `None` when no
    /// setting has that key.
    fn setting_info(&self, _key: &str) -> Option<serde_json::Value> {
        None
    }
    /// Mini-game `game` as a build saves it (settings, Add-On settings,
    /// teams, per-game state), for `restore_minigame`.
    fn minigame_snapshot(&self, _game: u64) -> Option<serde_json::Value> {
        None
    }
    /// What the calling package keeps on the host as `key`.
    fn host_data(&self, _key: &str) -> Option<serde_json::Value> {
        None
    }
    /// The lines of the calling package's data file `id`.
    fn data_lines(&self, _id: &str) -> Option<Vec<String>> {
        None
    }
    /// The server setting standing for the v20 global `name`
    /// (`$Pref::Server::TT::Ammo`), whichever running Add-On declares it;
    /// `None` when none does, as an unset global.
    fn pref(&self, _name: &str) -> Option<bri_package::setting::SettingValue> {
        None
    }
    /// Whether the Add-On `id` is enabled in this game, so a package can
    /// use an optional dependency's content only while it is there.
    fn enabled(&self, _id: &str) -> bool {
        false
    }
    /// Whether this is a single-player or LAN game (v20 `$Server::LAN`),
    /// whose rules some Add-Ons loosen.
    fn lan(&self) -> bool {
        false
    }
    /// Another package's state as the host holds it, for a call into its
    /// exported functions (`call_addon`).
    fn addon_state(&self, _package: &str) -> Option<Namespace> {
        None
    }
    /// Another package's entity variables, for the same.
    fn addon_vars(&self, _package: &str) -> Arc<EntityVars> {
        Arc::default()
    }
    /// Run `f` with this world as another package's call sees it (its host
    /// data, settings, data files), for a call into that package's exports
    /// (`call_addon`); `None` where the world has no per-package view.
    fn as_package(&self, _package: &str, f: &mut dyn FnMut(Option<&dyn World>)) {
        f(None)
    }
}

/// A world reference as a running call keeps it (see `with_world`): the
/// caller keeps the reference alive for as long as the pointer is used.
pub(crate) fn erase_world(w: &dyn World) -> *const (dyn World + 'static) {
    let w: *const (dyn World + '_) = w;
    // SAFETY: only the trait object's lifetime bound changes.
    unsafe { std::mem::transmute::<*const (dyn World + '_), *const (dyn World + 'static)>(w) }
}
/// A placed brick as a script reads it ([`World::brick`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BrickInfo {
    /// Its brick catalog id (`v20/brick/brick2x4data`,
    /// `gamemode_trenchdigging:brick/brick4xcubedirtdata`).
    pub kind: String,
    pub position: [f32; 3],
    /// Clockwise quarter turns seen from above.
    pub turns: u8,
    /// Palette index.
    pub color: u8,
    /// The build it belongs to (0 for the world's own bricks).
    pub owner: u64,
    pub min: [f32; 3],
    pub max: [f32; 3],
}
/// Most bricks one `bricks_in` returns.
pub const MAX_BRICKS_IN: usize = 1024;
/// What a ray met.
#[derive(Debug, Clone, PartialEq)]
pub enum RayTarget {
    Object(ObjectRef),
    Brick(u64),
    /// A map mover's collision (a door, a lift), by the id `mover(id)`
    /// takes.
    Mover(String),
    /// The map, its terrain or a map shape.
    Map,
}
#[derive(Debug, Clone, PartialEq)]
pub struct RayHit {
    pub target: RayTarget,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub distance: f32,
    /// The part of a player the ray struck (`"head"`, `"torso"` or
    /// `"legs"`), `None` for anything else.
    pub region: Option<&'static str>,
}
/// A loose physics body or other movable thing, as scripts see it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectView {
    pub object: ObjectRef,
    /// A vehicle's definition, an entity's kind; empty for players.
    pub definition: String,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub mass: f32,
    /// Radius of a sphere around it, units.
    pub radius: f32,
    /// The player it belongs to (a vehicle's spawner, the player
    /// themselves), when there is one.
    pub owner: Option<u64>,
    /// The package that spawned it (`spawn_vehicle`), or empty.
    #[serde(default)]
    pub package: String,
    /// How much of its body sits in water or other liquid (0 to 1): the
    /// deepest coverage over all liquids, map waters and brick waters alike.
    #[serde(default)]
    pub liquid: f32,
}
/// What a player holds (`hold`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoldView {
    pub player: u64,
    pub object: ObjectRef,
    pub distance: f32,
}
/// A player's rope (`tether`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TetherView {
    pub player: u64,
    pub anchor: [f32; 3],
    /// Its length now, and the length it reels toward.
    pub length: f32,
    pub target: f32,
    /// The brick it is tied to, if any.
    pub brick: Option<u64>,
    /// The player, vehicle or entity it is tied to, if any.
    #[serde(default)]
    pub object: Option<ObjectRef>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityView {
    pub id: u64,
    pub kind: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub label: String,
    pub health: f32,
    /// Horizontal speed, units per second.
    pub speed: f32,
}
/// What the caller is aiming at, resolved by the engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aim {
    pub brick: Option<u64>,
    /// The brick's provider tag (for generated voxels, the material id).
    pub tag: Option<String>,
    /// The brick's block and its state, when it shows a block.
    #[serde(default)]
    pub look: Option<(String, String)>,
    pub position: [f32; 3],
    /// The face it met points this way (zero when it met only an object).
    #[serde(default)]
    pub normal: [f32; 3],
    pub distance: f32,
    /// The movable object the aim met before any brick.
    #[serde(default)]
    pub object: Option<AimObject>,
}
/// A movable object an aim met, and whether the caller may move it under
/// the minigame and trust rules.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AimObject {
    pub object: ObjectRef,
    pub position: [f32; 3],
    pub distance: f32,
    pub movable: bool,
}
/// The host's Max bots, [`ops::DEFAULT_BOTS`] until it sets one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotLimit(pub usize);
impl Default for BotLimit {
    fn default() -> Self {
        Self(ops::DEFAULT_BOTS)
    }
}
/// A save still loading into the world (`build_load()`): bricks appear
/// over following ticks while the game keeps running.
#[derive(Debug, Clone, Default)]
pub struct BuildLoadView {
    /// What started it: a rule's `load_world_save` file, or empty for a
    /// player's Load Bricks.
    pub label: String,
    /// Bricks placed so far, and the total to place (skips count against
    /// the line).
    pub created: u64,
    pub total: u64,
}
/// Read-only game facts for one tick.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub tick: u64,
    /// The host's game version, as players see it on the main menu
    /// (`game_version()`).
    pub game_version: String,
    /// The map being played (`map_id()`): `<package>:map/<name>` for an
    /// Add-On's map, the base map's name otherwise; empty when unknown.
    pub map_id: String,
    pub seed: i64,
    /// The live environment settings (`environment()`).
    pub environment: bri_content::atmosphere::Settings,
    pub players: Vec<PlayerView>,
    /// Bots: player bodies without a connection. [`player`](Self::player)
    /// finds them; `players()` leaves them out.
    pub bots: Vec<PlayerView>,
    /// The bot kinds enabled Add-Ons provide (`bot_kinds()`).
    pub bot_kinds: Vec<bots::BotKindView>,
    /// How many bots the server runs at once (`bot_limit()`).
    pub bot_limit: BotLimit,
    pub entities: Vec<EntityView>,
    /// Vehicles and other loose physics bodies, and bots (players without
    /// a connection, `object: player`, `definition` their kind, `owner`
    /// their spawn brick's). Players and entities are in their own lists,
    /// and in [`object`](Self::object)'s answers.
    pub objects: Vec<ObjectView>,
    pub holds: Vec<HoldView>,
    /// Every mini-game, with its members and teams.
    pub minigames: Vec<MinigameView>,
    pub tethers: Vec<TetherView>,
    /// The Add-On packages loaded in this session (`package_loaded()`): their ids.
    pub package_ids: Vec<String>,
    /// Explicitly exported per-player state of other Add-Ons, indexed by
    /// package, player and key. Client visibility never grants export access.
    pub peer_state: BTreeMap<String, BTreeMap<u64, BTreeMap<String, serde_json::Value>>>,
    /// The save still loading into the world, or none in flight.
    pub build_load: Option<BuildLoadView>,
}
impl Snapshot {
    /// A connected player or a bot.
    pub fn player(&self, id: u64) -> Option<&PlayerView> {
        self.players.iter().chain(&self.bots).find(|p| p.id == id)
    }
    /// Any movable object by reference, players and entities included.
    pub fn object(&self, object: ObjectRef) -> Option<ObjectView> {
        match object {
            ObjectRef::Vehicle(_) => self.objects.iter().find(|o| o.object == object).cloned(),
            ObjectRef::Player(id) => self
                .players
                .iter()
                .find(|p| p.id == id)
                .map(|p| ObjectView {
                    object,
                    definition: String::new(),
                    position: p.position,
                    velocity: p.velocity,
                    mass: crate::ops::PLAYER_MASS,
                    radius: 1.3,
                    owner: Some(id),
                    package: String::new(),
                    liquid: p.liquid,
                })
                // A bot: a player body among the objects.
                .or_else(|| self.objects.iter().find(|o| o.object == object).cloned()),
            ObjectRef::Entity(id) => {
                self.entities
                    .iter()
                    .find(|e| e.id == id)
                    .map(|e| ObjectView {
                        object,
                        definition: e.kind.clone(),
                        position: e.position,
                        velocity: [0.0; 3],
                        mass: crate::ops::PLAYER_MASS,
                        radius: 1.3,
                        owner: None,
                        package: String::new(),
                        liquid: 0.0,
                    })
            }
        }
    }
}

/// One call's inputs.
pub struct Call<'a> {
    pub function: &'a str,
    pub args: Vec<Dynamic>,
    pub budget: Budget,
    pub snapshot: Arc<Snapshot>,
    pub caller: Option<u64>,
    pub aim: Option<Aim>,
    /// The entity a `think` call is for.
    pub entity: Option<u64>,
    pub state: Namespace,
    /// Package-local variables of the package's entities, shared by every
    /// call in a tick; a call's writes come back in its [`Outcome`].
    pub entity_vars: Arc<EntityVars>,
    /// The live world `raycast` and `can_damage` ask; without one they fail.
    pub world: Option<&'a dyn World>,
}
/// Each entity's package-local variables.
pub type EntityVars = BTreeMap<u64, BTreeMap<String, serde_json::Value>>;
/// One call's results. Only produced when the call succeeded.
#[derive(Debug)]
pub struct Outcome {
    pub returned: Dynamic,
    pub ops: Vec<Op>,
    /// Indices into `ops` the script marked with `require`: the call's
    /// state is kept only if every one of them is carried out. The host
    /// checks what it can before keeping anything, and keeps nothing when
    /// one fails anyway.
    pub required: BTreeSet<usize>,
    pub state: Namespace,
    /// The complete variables of each entity the call wrote to.
    pub entity_vars: EntityVars,
    pub output: Vec<String>,
    /// Events the call sent (`emit`), for the Add-Ons that listen.
    pub events: Vec<Emitted>,
    /// What other Add-Ons' exported functions did for this call
    /// (`call_addon`): each one's part, to commit under its own name and
    /// capabilities, or not at all when this call is not kept.
    pub nested: Vec<Nested>,
}

struct Invocation {
    /// The package whose function runs.
    package: String,
    snapshot: Arc<Snapshot>,
    caller: Option<u64>,
    aim: Option<Aim>,
    entity: Option<u64>,
    state: Namespace,
    entity_vars: Arc<EntityVars>,
    /// Entities this call wrote, with all their variables.
    written: EntityVars,
    ops: Vec<Op>,
    required: BTreeSet<usize>,
    output: Vec<String>,
    read_only: bool,
    write_attempted: bool,
    /// The call's [`World`], valid only while the call runs (see
    /// [`Runtime::call`]).
    ///
    /// Why a raw pointer: script functions are registered once as
    /// `'static` closures and reach the running call through this
    /// thread-local, and Rhai's per-call channels (`CallFnOptions` tags,
    /// `this_ptr`) carry only `'static` `Dynamic` values. The world borrows
    /// the session for the call, so it cannot be `'static`; making it so
    /// would mean copying the physics world per call, or running scripts
    /// on another thread. The pointer is set and cleared in `Runtime::call`
    /// only, and read only through `with_world`.
    world: Option<*const (dyn World + 'static)>,
    rays: usize,
    /// The players, bricks and other things this call has read, by what
    /// they are ([`view`]), and how many views it made and how much it
    /// wrote into them.
    views: BTreeMap<Of, view::View>,
    views_made: usize,
    view_writes: usize,
    events: Vec<Emitted>,
}
thread_local! {
    static CURRENT: RefCell<Option<Invocation>> = const { RefCell::new(None) };
    /// Script operations the running call may use.
    static LIMIT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// A point as a script reads it, `[x, y, z]`.
fn point3(p: [f32; 3]) -> Dynamic {
    Dynamic::from_array(
        p.iter()
            .map(|v| Dynamic::from_float(f64::from(*v)))
            .collect(),
    )
}
/// The running call's world.
fn with_world<T>(f: impl FnOnce(&dyn World, &mut Invocation) -> Fallible<T>) -> Fallible<T> {
    with(|i| {
        let Some(world) = i.world else {
            return fail("the world cannot be asked here");
        };
        // SAFETY: `Runtime::call` stores this pointer from a reference that
        // outlives the call and takes the invocation back out before it
        // returns, so it is only reached while the reference is live.
        let world = unsafe { &*world };
        f(world, i)
    })
}
type Fallible<T> = Result<T, Box<EvalAltResult>>;
fn fail<T>(message: impl Into<String>) -> Fallible<T> {
    Err(message.into().into())
}
/// `#{ color: n }`, `#{ color_effect: n }` or `#{ shape_effect: n }`, for
/// `paint_fill` and `paint_copy`.
fn fill_paint(what: &str, paint: &Map) -> Fallible<FillPaint> {
    let index = |v: &Dynamic, key: &str| {
        v.as_int()
            .ok()
            .and_then(|i| u8::try_from(i).ok())
            .ok_or_else(|| format!("{key} is a number, 0 to 255"))
    };
    let mut chosen = None;
    for (key, value) in paint {
        let p = match key.as_str() {
            "color" => FillPaint::Color(index(value, "color")?),
            "color_effect" => FillPaint::ColorEffect(index(value, "color_effect")?),
            "shape_effect" => FillPaint::ShapeEffect(index(value, "shape_effect")?),
            other => {
                return fail(format!(
                    "{what} paints color, color_effect or shape_effect, not `{other}`"
                ));
            }
        };
        if chosen.replace(p).is_some() {
            return fail(format!(
                "{what} paints one of color, color_effect or shape_effect"
            ));
        }
    }
    chosen.ok_or_else(|| format!("{what} needs #{{ color: n }} or an effect").into())
}
fn with<T>(f: impl FnOnce(&mut Invocation) -> Fallible<T>) -> Fallible<T> {
    CURRENT.with(|c| match c.borrow_mut().as_mut() {
        Some(invocation) => f(invocation),
        None => fail("no script call is active"),
    })
}
fn number(value: &Dynamic) -> Fallible<f64> {
    if let Ok(i) = value.as_int() {
        Ok(i as f64)
    } else if let Ok(f) = value.as_float() {
        Ok(f)
    } else {
        fail(format!("expected a number, got {}", value.type_name()))
    }
}
fn float(value: &Dynamic) -> Fallible<f32> {
    let v = number(value)?;
    if v.is_finite() {
        Ok(v as f32)
    } else {
        fail("number is not finite")
    }
}
fn id(value: &Dynamic) -> Fallible<u64> {
    match value.as_int() {
        Ok(i) if i >= 0 => Ok(i as u64),
        _ => fail(format!("expected an id, got {}", value.type_name())),
    }
}
/// Queue an operation for the host to carry out after the call, and
/// return its handle: the number `require` takes.
fn push(op: Op) -> Fallible<INT> {
    with(|i| {
        permit_write(i)?;
        if i.ops.len() >= MAX_OPS_PER_CALL {
            return fail(format!(
                "more than {MAX_OPS_PER_CALL} operations in one call"
            ));
        }
        i.ops.push(op);
        Ok((i.ops.len() - 1) as INT)
    })
}
/// `require(op)`: the call's state changes are kept only if this operation
/// is carried out. `op` is what an operation function returned.
fn require(op: INT) -> Fallible<()> {
    with(|i| {
        let index = usize::try_from(op)
            .ok()
            .filter(|index| *index < i.ops.len())
            .ok_or("require takes what an operation function returned, such as give_item")?;
        i.required.insert(index);
        Ok(())
    })
}
fn permit_write(i: &mut Invocation) -> Fallible<()> {
    if i.read_only {
        i.write_attempted = true;
        return fail("this query is read-only");
    }
    Ok(())
}
fn to_json(value: &Dynamic) -> Fallible<serde_json::Value> {
    let json: serde_json::Value = rhai::serde::from_dynamic(&view::plain(value))?;
    check_value(&json).map_err(|e| e.to_string())?;
    Ok(json)
}
fn to_dynamic(value: &serde_json::Value) -> Dynamic {
    rhai::serde::to_dynamic(value).unwrap_or(Dynamic::UNIT)
}
fn map(entries: impl IntoIterator<Item = (&'static str, Dynamic)>) -> Dynamic {
    let mut m = Map::new();
    for (k, v) in entries {
        m.insert(k.into(), v);
    }
    Dynamic::from_map(m)
}
fn position(p: [f32; 3]) -> [(&'static str, Dynamic); 3] {
    [
        ("x", Dynamic::from_float(p[0] as f64)),
        ("y", Dynamic::from_float(p[1] as f64)),
        ("z", Dynamic::from_float(p[2] as f64)),
    ]
}
fn float_entry(key: &'static str, v: f32) -> (&'static str, Dynamic) {
    (key, Dynamic::from_float(v as f64))
}
fn player_map(p: &PlayerView) -> Dynamic {
    let [x, y, z] = position(p.position);
    map([
        ("id", Dynamic::from_int(p.id as i64)),
        ("name", p.name.clone().into()),
        ("uid", p.key.uid().into()),
        ("durable", p.key.durable().into()),
        x,
        y,
        z,
        ("alive", p.alive.into()),
        ("admin", p.admin.into()),
        ("super_admin", p.super_admin.into()),
        ("host", p.host.into()),
        (
            "invite",
            p.invite
                .map_or(Dynamic::UNIT, |g| Dynamic::from_int(g as i64)),
        ),
        ("copy_working", p.copy_working.into()),
        ("ghost", p.ghost.into()),
        (
            "copy",
            p.copy.as_ref().map_or(Dynamic::UNIT, |(package, bricks)| {
                map([
                    ("addon", package.clone().into()),
                    ("bricks", Dynamic::from_int(*bricks as i64)),
                ])
            }),
        ),
        float_entry("ex", p.eye[0]),
        float_entry("ey", p.eye[1]),
        float_entry("ez", p.eye[2]),
        float_entry("lx", p.look[0]),
        float_entry("ly", p.look[1]),
        float_entry("lz", p.look[2]),
        float_entry("tlx", p.true_look[0]),
        float_entry("tly", p.true_look[1]),
        float_entry("tlz", p.true_look[2]),
        (
            "camera",
            map([
                (
                    "at",
                    Dynamic::from_array(
                        p.camera
                            .iter()
                            .map(|v| Dynamic::from_float(f64::from(*v)))
                            .collect(),
                    ),
                ),
                float_entry("yaw", p.camera_yaw),
                float_entry("pitch", p.camera_pitch),
            ]),
        ),
        float_entry("vx", p.velocity[0]),
        float_entry("vy", p.velocity[1]),
        float_entry("vz", p.velocity[2]),
        ("item", p.item.clone().into()),
        (
            "minigame",
            p.minigame
                .map_or(Dynamic::UNIT, |g| Dynamic::from_int(g as i64)),
        ),
        float_entry("health", p.health),
        float_entry("max_health", p.max_health),
        ("archetype", p.archetype.clone().into()),
        ("crouched", p.crouched.into()),
        ("jet_held", p.jet_held.into()),
        ("grounded", p.grounded.into()),
        ("prone", p.prone.into()),
        ("hanging", p.hanging.into()),
        float_entry("liquid", p.liquid),
        ("mounted", p.mounted.into()),
        (
            "mount",
            p.mount
                .map_or(Dynamic::UNIT, |m| Dynamic::from_int(m as i64)),
        ),
        ("model", p.model.clone().into()),
        ("bot_kind", p.bot_kind.clone().into()),
        float_entry("scale", p.scale),
        float_entry("cx", p.center[0]),
        float_entry("cy", p.center[1]),
        float_entry("cz", p.center[2]),
        (
            "slot",
            p.slot
                .map_or(Dynamic::UNIT, |s| Dynamic::from_int(s as i64)),
        ),
        ("image", p.image.clone().into()),
        ("image_state", p.image_state.clone().into()),
        ("paint", Dynamic::from_int(i64::from(p.paint))),
        (
            "fx_can",
            p.fx_can
                .map_or(Dynamic::UNIT, |c| Dynamic::from_int(i64::from(c))),
        ),
        ("may_paint", p.may_paint.into()),
        float_entry("mx", p.muzzle[0]),
        float_entry("my", p.muzzle[1]),
        float_entry("mz", p.muzzle[2]),
        (
            "tools",
            Dynamic::from_array(p.tools.iter().map(|t| t.clone().into()).collect()),
        ),
        (
            "magazine",
            p.magazine.as_ref().map_or(Dynamic::UNIT, |m| {
                map([
                    ("item", m.item.clone().into()),
                    ("rounds", Dynamic::from_int(i64::from(m.rounds))),
                    ("size", Dynamic::from_int(i64::from(m.size))),
                    ("ammo", m.ammo.clone().into()),
                    (
                        "reserve",
                        m.reserve
                            .map_or(Dynamic::UNIT, |r| Dynamic::from_int(i64::from(r))),
                    ),
                    ("reloading", m.reloading.into()),
                ])
            }),
        ),
        (
            "reserves",
            Dynamic::from_map(
                p.reserves
                    .iter()
                    .map(|(ammo, r)| {
                        let r = r.map_or(Dynamic::UNIT, |r| Dynamic::from_int(i64::from(r)));
                        (ammo.as_str().into(), r)
                    })
                    .collect(),
            ),
        ),
        (
            "team",
            p.team
                .map_or(Dynamic::UNIT, |t| Dynamic::from_int(t as i64)),
        ),
        ("score", Dynamic::from_int(p.score)),
        ("bot", p.bot.into()),
        (
            "bot_owner",
            p.bot_owner
                .map_or(Dynamic::UNIT, |o| Dynamic::from_int(o as i64)),
        ),
        (
            "spawner",
            p.spawner.clone().map_or(Dynamic::UNIT, Dynamic::from),
        ),
        (
            "bot_brick",
            p.bot_brick
                .map_or(Dynamic::UNIT, |id| Dynamic::from_int(id as i64)),
        ),
        (
            "bot_spawn_team",
            p.bot_spawn_team
                .map_or(Dynamic::UNIT, |id| Dynamic::from_int(id as i64)),
        ),
        ("voice_muted", p.voice_muted.into()),
        (
            "riding",
            p.riding
                .map_or(Dynamic::UNIT, |(m, _)| Dynamic::from_int(m as i64)),
        ),
        (
            "seat",
            p.riding
                .map_or(Dynamic::UNIT, |(_, s)| Dynamic::from_int(i64::from(s))),
        ),
        ("emote", p.emote.clone().into()),
    ])
}
fn object_map(o: &ObjectView) -> Dynamic {
    let [x, y, z] = position(o.position);
    let speed = (o.velocity[0].powi(2) + o.velocity[1].powi(2) + o.velocity[2].powi(2)).sqrt();
    map([
        ("ref", o.object.to_string().into()),
        ("kind", o.object.kind().into()),
        ("id", Dynamic::from_int(o.object.id() as i64)),
        ("definition", o.definition.clone().into()),
        x,
        y,
        z,
        float_entry("vx", o.velocity[0]),
        float_entry("vy", o.velocity[1]),
        float_entry("vz", o.velocity[2]),
        float_entry("speed", speed),
        float_entry("mass", o.mass),
        float_entry("radius", o.radius),
        (
            "owner",
            o.owner
                .map_or(Dynamic::UNIT, |owner| Dynamic::from_int(owner as i64)),
        ),
        ("spawner", o.package.clone().into()),
        float_entry("liquid", o.liquid),
    ])
}
/// `[r, g, b]` or `[r, g, b, a]`, each 0 to 1.
fn color<const N: usize>(value: Dynamic, what: &str) -> Fallible<[f32; N]> {
    let list = value
        .into_typed_array::<Dynamic>()
        .map_err(|_| format!("{what} is a list of {N} numbers from 0 to 1"))?;
    let list = list.iter().map(float).collect::<Fallible<Vec<f32>>>()?;
    <[f32; N]>::try_from(list)
        .map_err(|_| format!("{what} is a list of {N} numbers from 0 to 1").into())
}
fn color_value(c: &[f32]) -> Dynamic {
    Dynamic::from_array(
        c.iter()
            .map(|v| Dynamic::from_float(f64::from(*v)))
            .collect(),
    )
}
/// The set environment settings as a script reads them; unset ones are
/// absent (the map's own).
fn environment_map(e: &bri_content::atmosphere::Settings, tick: u64) -> Dynamic {
    let mut m = Map::new();
    let mut put = |k: &str, v: Dynamic| {
        m.insert(k.into(), v);
    };
    if let Some(d) = &e.day_cycle {
        put(
            "day_length",
            Dynamic::from_float(f64::from(d.length_seconds)),
        );
        put("time_of_day", Dynamic::from_float(d.time_at(tick as f64)));
        put("time_passes", (!d.paused).into());
    }
    for (k, v) in [
        ("sun_azimuth", e.sun_azimuth),
        ("sun_elevation", e.sun_elevation),
    ]
    .into_iter()
    .chain([
        ("visible_distance", e.visible_distance),
        ("fog_distance", e.fog_distance),
        ("fog_height", e.fog_height),
        ("fog_max", e.fog_max),
        ("overcast", e.overcast),
    ]) {
        if let Some(v) = v {
            put(k, Dynamic::from_float(f64::from(v)));
        }
    }
    for (k, c) in [
        ("direct_light", e.direct_light),
        ("ambient_light", e.ambient_light),
        ("shadow_color", e.shadow_color),
        ("fog_color", e.fog_color),
        ("sky_color", e.sky_color),
    ] {
        if let Some(c) = c {
            put(k, color_value(&c));
        }
    }
    if let Some(f) = &e.sun_flare {
        put("sun_flare_color", color_value(&f.color));
        put("sun_flare_size", Dynamic::from_float(f64::from(f.size)));
    }
    if let Some(v) = &e.vignette {
        put("vignette_color", color_value(&v.color));
        put("vignette_multiply", v.multiply.into());
    }
    for (k, name) in [("sky", &e.sky), ("ground", &e.ground), ("water", &e.water)] {
        if let Some(name) = name {
            put(k, name.as_str().into());
        }
    }
    if let Some(h) = e.water_height {
        put("water_height", Dynamic::from_float(f64::from(h)));
    }
    for (k, c) in [
        ("ground_color", e.ground_color),
        ("water_color", e.water_color),
        ("underwater_color", e.underwater_color),
    ] {
        if let Some(c) = c {
            put(k, color_value(&c));
        }
    }
    Dynamic::from_map(m)
}
/// `set_environment(#{ ... })`: each key sets one setting, `()` puts it
/// back to the map's own (see docs/modding/rules.md, "Environment").
fn set_environment(options: Map) -> Fallible<INT> {
    use bri_content::atmosphere::{DEFAULT_DAY_LENGTH, DayCycle, Settings, SunFlare, Vignette};
    let (current, tick) = with(|i| Ok((i.snapshot.environment.clone(), i.snapshot.tick)))?;
    let mut changes = Settings::default();
    let mut unset = Vec::new();
    let mut day_length = None;
    let mut time_of_day = None;
    let mut day_cycle_off = false;
    let mut passes = None;
    let mut flare = current.sun_flare;
    let mut flare_set = false;
    let mut vignette = current.vignette;
    let mut vignette_set = false;
    let mut remove = |k: &str| unset.push(k.to_owned());
    for (key, value) in options {
        let clear = value.is_unit();
        match key.as_str() {
            "day_length" if clear => day_cycle_off = true,
            "day_length" => day_length = Some(float(&value)?),
            "time_of_day" if !clear => time_of_day = Some(float(&value)?),
            "time_of_day" => {}
            "day_cycle" => {
                if !value.as_bool().map_err(|_| "day_cycle is true or false")? {
                    day_cycle_off = true;
                } else {
                    passes.get_or_insert(true);
                }
            }
            "time_passes" => {
                passes = Some(
                    value
                        .as_bool()
                        .map_err(|_| "time_passes is true or false")?,
                );
            }
            "sun_azimuth" | "sun_elevation" | "visible_distance" | "fog_distance"
            | "fog_height" | "fog_max" | "overcast"
                if clear =>
            {
                remove(key.as_str())
            }
            "overcast" => changes.overcast = Some(float(&value)?),
            "sun_azimuth" => changes.sun_azimuth = Some(float(&value)?),
            "sun_elevation" => changes.sun_elevation = Some(float(&value)?),
            "visible_distance" => changes.visible_distance = Some(float(&value)?),
            "fog_distance" => changes.fog_distance = Some(float(&value)?),
            "fog_height" => changes.fog_height = Some(float(&value)?),
            "fog_max" => changes.fog_max = Some(float(&value)?),
            "direct_light" | "ambient_light" | "shadow_color" | "fog_color" | "sky_color"
                if clear =>
            {
                remove(key.as_str())
            }
            "direct_light" => changes.direct_light = Some(color(value, "direct_light")?),
            "ambient_light" => changes.ambient_light = Some(color(value, "ambient_light")?),
            "shadow_color" => changes.shadow_color = Some(color(value, "shadow_color")?),
            "fog_color" => changes.fog_color = Some(color(value, "fog_color")?),
            "sky_color" => changes.sky_color = Some(color(value, "sky_color")?),
            "sky" | "ground" | "water" | "water_height" | "ground_color" | "water_color"
            | "underwater_color"
                if clear =>
            {
                remove(key.as_str())
            }
            "sky" | "ground" | "water" => {
                let name = Some(
                    value
                        .into_string()
                        .map_err(|_| format!("{key} is a name (a string)"))?,
                );
                match key.as_str() {
                    "sky" => changes.sky = name,
                    "ground" => changes.ground = name,
                    _ => changes.water = name,
                }
            }
            "water_height" => changes.water_height = Some(float(&value)?),
            "ground_color" => changes.ground_color = Some(color(value, "ground_color")?),
            "water_color" => changes.water_color = Some(color(value, "water_color")?),
            "underwater_color" => {
                changes.underwater_color = Some(color(value, "underwater_color")?)
            }
            "sun_flare_color" | "sun_flare_size" if clear => {
                flare = None;
                flare_set = true;
            }
            "sun_flare_color" => {
                flare.get_or_insert_with(SunFlare::default).color =
                    color(value, "sun_flare_color")?;
                flare_set = true;
            }
            "sun_flare_size" => {
                flare.get_or_insert_with(SunFlare::default).size = float(&value)?;
                flare_set = true;
            }
            "vignette_color" if clear => {
                vignette = None;
                vignette_set = true;
            }
            "vignette_color" => {
                let color = color(value, "vignette_color")?;
                vignette
                    .get_or_insert(Vignette {
                        color,
                        multiply: false,
                    })
                    .color = color;
                vignette_set = true;
            }
            "vignette_multiply" => {
                let multiply = value
                    .as_bool()
                    .map_err(|_| "vignette_multiply is true or false")?;
                let Some(v) = &mut vignette else {
                    return fail("set vignette_color before vignette_multiply");
                };
                v.multiply = multiply;
                vignette_set = true;
            }
            other => {
                return fail(format!(
                    "set_environment has no setting `{other}` (day_cycle, day_length, time_of_day, \
                     time_passes, overcast, sun_azimuth, sun_elevation, direct_light, ambient_light, shadow_color, \
                     sun_flare_color, sun_flare_size, visible_distance, fog_distance, fog_height, \
                     fog_max, fog_color, sky_color, vignette_color, vignette_multiply, sky, ground, \
                     ground_color, water, water_height, water_color, underwater_color)"
                ));
            }
        }
    }
    if flare_set {
        match flare {
            Some(f) => changes.sun_flare = Some(f),
            None => unset.push("sun_flare".into()),
        }
    }
    if vignette_set {
        match vignette {
            Some(v) => changes.vignette = Some(v),
            None => unset.push("vignette".into()),
        }
    }
    if day_cycle_off {
        unset.push("day_cycle".into());
    } else if day_length.is_some() || time_of_day.is_some() || passes.is_some() {
        let running = current.day_cycle;
        let length = day_length
            .or(running.map(|d| d.length_seconds))
            .unwrap_or(DEFAULT_DAY_LENGTH);
        let time = time_of_day
            .or(running.map(|d| d.time_at(tick as f64) as f32))
            .unwrap_or(0.5);
        // A day length starts the clock; a time of day alone holds the
        // sun there unless a cycle is already running.
        let paused = match passes {
            Some(p) => !p,
            None if day_length.is_some() => false,
            None => running.is_none_or(|d| d.paused),
        };
        changes.day_cycle = Some(DayCycle {
            length_seconds: length,
            time: time.rem_euclid(1.0),
            anchor_tick: 0,
            paused,
        });
    }
    changes
        .validate()
        .map_err(|e| format!("set_environment: {e}"))?;
    push(Op::SetEnvironment(ops::SetEnvironment {
        changes: Box::new(changes),
        unset,
    }))
}
fn object_ref(value: &Dynamic) -> Fallible<ObjectRef> {
    let text = value.clone().into_string().map_err(|_| {
        format!(
            "expected an object like \"vehicle:3\", got {}",
            value.type_name()
        )
    })?;
    ObjectRef::parse(&text)
        .ok_or_else(|| format!("`{text}` is not an object like \"vehicle:3\"").into())
}
/// `[x, y, z]`.
fn path_knot(value: &Dynamic) -> Fallible<crate::ops::PathKnot> {
    let knot = value
        .read_lock::<rhai::Map>()
        .ok_or("a knot is #{ at, yaw, pitch, speed, type, path, jump }")?;
    let field = |key: &str| knot.get(key).cloned().unwrap_or(Dynamic::UNIT);
    let text = |key: &str, default: &str| -> Fallible<String> {
        let v = field(key);
        if v.is_unit() {
            Ok(default.to_owned())
        } else {
            v.into_string()
                .map(|s| s.to_ascii_lowercase())
                .map_err(|_| format!("a knot's {key} is a string").into())
        }
    };
    let at = field("at")
        .try_cast::<Array>()
        .ok_or("a knot's at is [x, y, z]")?;
    let number = |key: &str, default: f32| -> Fallible<f32> {
        let v = field(key);
        if v.is_unit() { Ok(default) } else { float(&v) }
    };
    Ok(crate::ops::PathKnot {
        at: vector(&at)?,
        yaw: number("yaw", 0.0)?,
        pitch: number("pitch", 0.0)?,
        speed: number("speed", 7.0)?,
        kind: match text("type", "normal")?.as_str() {
            "normal" => crate::ops::KnotKind::Normal,
            "kink" => crate::ops::KnotKind::Kink,
            "position" | "position only" => crate::ops::KnotKind::PositionOnly,
            other => {
                return fail(format!(
                    "a knot's type is normal, kink or position, not {other}"
                ));
            }
        },
        linear: match text("path", "spline")?.as_str() {
            "spline" => false,
            "linear" => true,
            other => return fail(format!("a knot's path is spline or linear, not {other}")),
        },
        jump: field("jump").as_bool().unwrap_or(false),
    })
}
fn vector(value: &Array) -> Fallible<[f32; 3]> {
    match value.as_slice() {
        [x, y, z] => Ok([float(x)?, float(y)?, float(z)?]),
        _ => fail("a point or direction is [x, y, z]"),
    }
}
/// The player a set of shapes goes with, or `()` for none.
fn shape_owner(value: &Dynamic) -> Fallible<Option<u64>> {
    if value.is_unit() {
        Ok(None)
    } else {
        id(value).map(Some)
    }
}
/// A shape map: `#{min, max, color, inside, sides, label}`, colours RGBA
/// from 0 to 1 (all but `min` and `max` optional; `sides` is the outside
/// colours across x, y and z).
fn world_shape(value: Dynamic) -> Fallible<WorldShape> {
    let Some(map) = value.try_cast::<Map>() else {
        return fail("a shape is #{min, max, color, inside, sides, label}");
    };
    for key in map.keys() {
        if !["min", "max", "color", "inside", "sides", "label"].contains(&key.as_str()) {
            return fail(format!(
                "a shape has no `{key}` (min, max, color, inside, sides, label)"
            ));
        }
    }
    let point = |key: &str| -> Fallible<[f32; 3]> {
        match map.get(key).and_then(|v| v.clone().try_cast::<Array>()) {
            Some(v) => vector(&v),
            None => fail(format!("a shape's {key} is [x, y, z]")),
        }
    };
    let byte = |v: Dynamic, what: &str| -> Fallible<[u8; 4]> {
        let c = color::<4>(v, what)?;
        Ok(c.map(|v| (v.clamped(0.0, 1.0) * 255.0).round() as u8))
    };
    let rgba = |key: &str| -> Fallible<[u8; 4]> {
        match map.get(key).filter(|v| !v.is_unit()) {
            None => Ok([0; 4]),
            Some(v) => byte(v.clone(), &format!("a shape's {key}")),
        }
    };
    let sides = match map.get("sides").filter(|v| !v.is_unit()) {
        None => None,
        Some(v) => {
            let what = "a shape's sides are three colours, across x, y and z";
            let list = v.clone().into_typed_array::<Dynamic>().map_err(|_| what)?;
            let list = list
                .into_iter()
                .map(|c| byte(c, what))
                .collect::<Fallible<Vec<_>>>()?;
            Some(<[[u8; 4]; 3]>::try_from(list).map_err(|_| what)?)
        }
    };
    let label = match map.get("label").filter(|v| !v.is_unit()) {
        None => String::new(),
        Some(v) => v
            .clone()
            .into_string()
            .map_err(|_| "a shape's label is text")?,
    };
    Ok(WorldShape {
        min: point("min")?,
        max: point("max")?,
        color: rgba("color")?,
        inside: rgba("inside")?,
        sides,
        label,
    })
}
/// A player by id, or an object like `"vehicle:3"`.
fn target(value: &Dynamic) -> Fallible<ObjectRef> {
    if value.is_string() {
        object_ref(value)
    } else {
        Ok(ObjectRef::Player(id(value)?))
    }
}
/// A player to credit or ignore: an id, `"player:3"`, or `()` for none.
fn player_or_none(value: &Dynamic) -> Fallible<Option<u64>> {
    match target(value) {
        _ if value.is_unit() => Ok(None),
        Ok(ObjectRef::Player(p)) => Ok(Some(p)),
        Ok(other) => fail(format!("expected a player, got {other}")),
        Err(e) => Err(e),
    }
}
fn ray_map(hit: &RayHit) -> Dynamic {
    let [x, y, z] = position(hit.position);
    let (kind, id, reference) = match &hit.target {
        RayTarget::Object(o) => (
            o.kind(),
            Dynamic::from_int(o.id() as i64),
            Dynamic::from(o.to_string()),
        ),
        RayTarget::Brick(b) => ("brick", Dynamic::from_int(*b as i64), Dynamic::UNIT),
        RayTarget::Mover(id) => ("mover", Dynamic::UNIT, Dynamic::from(id.clone())),
        RayTarget::Map => ("map", Dynamic::UNIT, Dynamic::UNIT),
    };
    let mut entries = vec![
        ("kind", kind.into()),
        ("id", id),
        ("ref", reference),
        x,
        y,
        z,
        float_entry("nx", hit.normal[0]),
        float_entry("ny", hit.normal[1]),
        float_entry("nz", hit.normal[2]),
        float_entry("distance", hit.distance),
    ];
    if let Some(region) = hit.region {
        entries.push(("region", region.into()));
    }
    map(entries)
}
fn credit(value: &Dynamic) -> Fallible<Option<u64>> {
    if value.is_unit() {
        Ok(None)
    } else {
        Ok(Some(id(value)?))
    }
}
pub fn entity_map(e: &EntityView) -> Dynamic {
    let [x, y, z] = position(e.position);
    map([
        ("id", Dynamic::from_int(e.id as i64)),
        ("kind", e.kind.clone().into()),
        x,
        y,
        z,
        ("yaw", Dynamic::from_float(e.yaw as f64)),
        ("label", e.label.clone().into()),
        ("health", Dynamic::from_float(e.health as f64)),
        ("speed", Dynamic::from_float(e.speed as f64)),
    ])
}
fn player_key(i: &Invocation, player: &Dynamic) -> Fallible<PlayerKey> {
    let player = id(player)?;
    // Bots keep state too while they play (a mini-game's rules track
    // their members alike).
    i.snapshot
        .player(player)
        .map(|p| p.key.clone())
        .ok_or_else(|| format!("no player {player}").into())
}

fn register_api(engine: &mut Engine) {
    engine.register_fn("tick", || with(|i| Ok(i.snapshot.tick as i64)));
    engine.register_fn("seed", || with(|i| Ok(i.snapshot.seed)));
    engine.register_fn("require", require);
    engine.register_fn("caller", || {
        with(|i| {
            Ok(i.caller
                .map_or(Dynamic::UNIT, |c| Dynamic::from_int(c as i64)))
        })
    });
    engine.register_fn("game_version", || {
        with(|i| Ok(i.snapshot.game_version.clone()))
    });
    engine.register_fn("map_id", || with(|i| Ok(i.snapshot.map_id.clone())));
    // Players, bots and entities are views ([`view`]): a list of them, or
    // a script's own list of some, never meets a script value's limits.
    engine.register_fn("players", || {
        with(|i| {
            let snapshot = i.snapshot.clone();
            snapshot
                .players
                .iter()
                .map(|p| view_in(i, Some(Of::Player(p.id)), || player_map(p)))
                .collect::<Fallible<Array>>()
        })
    });
    engine.register_fn("player", |player: Dynamic| {
        with(|i| {
            let player = id(&player)?;
            let snapshot = i.snapshot.clone();
            match snapshot.player(player) {
                Some(p) => view_in(i, Some(Of::Player(p.id)), || player_map(p)),
                None => Ok(Dynamic::UNIT),
            }
        })
    });
    engine.register_fn("bots", || {
        with(|i| {
            let snapshot = i.snapshot.clone();
            snapshot
                .bots
                .iter()
                .map(|p| view_in(i, Some(Of::Player(p.id)), || player_map(p)))
                .collect::<Fallible<Array>>()
        })
    });
    engine.register_fn("entities", || {
        with(|i| {
            let snapshot = i.snapshot.clone();
            snapshot
                .entities
                .iter()
                .map(|e| view_in(i, Some(Of::Entity(e.id)), || entity_map(e)))
                .collect::<Fallible<Array>>()
        })
    });
    engine.register_fn("me", || {
        with(|i| {
            let Some(me) = i.entity else {
                return Ok(Dynamic::UNIT);
            };
            let snapshot = i.snapshot.clone();
            match snapshot.entities.iter().find(|e| e.id == me) {
                Some(e) => view_in(i, Some(Of::Entity(e.id)), || entity_map(e)),
                None => Ok(Dynamic::UNIT),
            }
        })
    });
    engine.register_fn("aim", || {
        with(|i| {
            Ok(i.aim.as_ref().map_or(Dynamic::UNIT, |a| {
                let [x, y, z] = position(a.position);
                map([
                    (
                        "brick",
                        a.brick
                            .map_or(Dynamic::UNIT, |b| Dynamic::from_int(b as i64)),
                    ),
                    ("tag", a.tag.clone().map_or(Dynamic::UNIT, Dynamic::from)),
                    (
                        "block",
                        a.look
                            .as_ref()
                            .map_or(Dynamic::UNIT, |(b, _)| Dynamic::from(b.clone())),
                    ),
                    (
                        "state",
                        a.look
                            .as_ref()
                            .map_or(Dynamic::UNIT, |(_, s)| Dynamic::from(s.clone())),
                    ),
                    x,
                    y,
                    z,
                    float_entry("nx", a.normal[0]),
                    float_entry("ny", a.normal[1]),
                    float_entry("nz", a.normal[2]),
                    ("distance", Dynamic::from_float(a.distance as f64)),
                    (
                        "object",
                        a.object
                            .as_ref()
                            .map_or(Dynamic::UNIT, |o| Dynamic::from(o.object.to_string())),
                    ),
                    (
                        "movable",
                        a.object.as_ref().is_some_and(|o| o.movable).into(),
                    ),
                    (
                        "object_distance",
                        a.object
                            .as_ref()
                            .map_or(Dynamic::UNIT, |o| Dynamic::from_float(o.distance as f64)),
                    ),
                    // Where the aim met the object: beyond a portal, on
                    // its far side, not straight out from the eye.
                    (
                        "object_at",
                        a.object.as_ref().map_or(Dynamic::UNIT, |o| {
                            Dynamic::from_array(
                                o.position
                                    .iter()
                                    .map(|c| Dynamic::from_float(*c as f64))
                                    .collect(),
                            )
                        }),
                    ),
                ])
            }))
        })
    });
    // Package state: global keys, then per-player keys.
    engine.register_fn("get", |key: &str| {
        with(|i| Ok(i.state.global.get(key).map_or(Dynamic::UNIT, to_dynamic)))
    });
    engine.register_fn("set", |key: &str, value: Dynamic| {
        with(|i| {
            permit_write(i)?;
            i.state.global.insert(key.into(), to_json(&value)?);
            Ok(())
        })
    });
    engine.register_fn("get_player", |player: Dynamic, key: &str| {
        with(|i| {
            let k = player_key(i, &player)?;
            Ok(i.state
                .players
                .get(&k)
                .and_then(|m| m.get(key))
                .map_or(Dynamic::UNIT, to_dynamic))
        })
    });
    engine.register_fn(
        "set_player",
        |player: Dynamic, key: &str, value: Dynamic| {
            with(|i| {
                permit_write(i)?;
                let k = player_key(i, &player)?;
                let v = to_json(&value)?;
                i.state.players.entry(k).or_default().insert(key.into(), v);
                Ok(())
            })
        },
    );
    // Read-only feature detection and explicitly exported state.
    engine.register_fn("package_loaded", |id: &str| {
        with(|i| Ok(i.snapshot.package_ids.iter().any(|p| p == id)))
    });
    engine.register_fn("state_of", |package: &str, player: Dynamic, key: &str| {
        with(|i| {
            let pid = match id(&player) {
                Ok(pid) => pid,
                Err(_) => return Ok(Dynamic::UNIT), // a gone body reads as unset, not an error
            };
            Ok(i.snapshot
                .peer_state
                .get(package)
                .and_then(|m| m.get(&pid))
                .and_then(|v| v.get(key))
                .map_or(Dynamic::UNIT, to_dynamic))
        })
    });
    engine.register_fn(
        "add_player",
        |player: Dynamic, key: &str, amount: Dynamic| {
            with(|i| {
                permit_write(i)?;
                let k = player_key(i, &player)?;
                let values = i.state.players.entry(k).or_default();
                let current = values
                    .get(key)
                    .cloned()
                    .unwrap_or(serde_json::Value::from(0));
                let next = match (current.as_i64(), amount.as_int()) {
                    (Some(a), Ok(b)) => {
                        serde_json::Value::from(a.checked_add(b).ok_or("state number overflow")?)
                    }
                    _ => {
                        let sum = current.as_f64().unwrap_or(0.0) + number(&amount)?;
                        serde_json::Number::from_f64(sum)
                            .map(serde_json::Value::Number)
                            .ok_or("state number is not finite")?
                    }
                };
                values.insert(key.into(), next.clone());
                Ok(to_dynamic(&next))
            })
        },
    );
    // Package-local entity variables.
    engine.register_fn("entity_get", |entity: Dynamic, key: &str| {
        with(|i| {
            let e = id(&entity)?;
            Ok(i.written
                .get(&e)
                .or_else(|| i.entity_vars.get(&e))
                .and_then(|m| m.get(key))
                .map_or(Dynamic::UNIT, to_dynamic))
        })
    });
    engine.register_fn(
        "entity_set",
        |entity: Dynamic, key: &str, value: Dynamic| {
            with(|i| {
                permit_write(i)?;
                let e = id(&entity)?;
                if !i.written.contains_key(&e) {
                    let Some(vars) = i.entity_vars.get(&e) else {
                        return fail(format!("entity {e} does not belong to this package"));
                    };
                    let vars = vars.clone();
                    i.written.insert(e, vars);
                }
                let v = to_json(&value)?;
                i.written
                    .get_mut(&e)
                    .expect("inserted above")
                    .insert(key.into(), v);
                Ok(())
            })
        },
    );
    // Pure helpers.
    engine.register_fn("noise", |seed: i64, x: Dynamic, z: Dynamic| {
        Ok::<_, Box<EvalAltResult>>(crate::noise::value2(seed, number(&x)?, number(&z)?))
    });
    engine.register_fn("hash3", |seed: i64, x: i64, y: i64, z: i64| {
        crate::noise::hash3(seed, x, y, z)
    });
    // Operations.
    engine.register_fn("remove_brick", |brick: Dynamic| {
        push(Op::RemoveBrick(ops::RemoveBrick { brick: id(&brick)? }))
    });
    engine.register_fn("place_voxel", |x: i64, y: i64, z: i64, material: &str| {
        push(Op::PlaceVoxel(ops::PlaceVoxel {
            position: [x, y, z],
            material: material.into(),
        }))
    });
    // A brick into build `owner` (a brick's owner): plant_brick(kind,
    // [x, y, z], turns, color, owner).
    engine.register_fn(
        "plant_brick",
        |kind: &str, position: Array, turns: i64, color: i64, owner: i64| {
            let position = vector(&position)?;
            let Ok(color) = u8::try_from(color) else {
                return fail("plant_brick's colour is a palette index, 0 to 255");
            };
            push(Op::PlantBrick(ops::PlantBrick {
                kind: kind.into(),
                position,
                turns: u8::try_from(turns.rem_euclid(4)).expect("0..4"),
                color,
                owner: u64::try_from(owner).or_else(|_| fail("an owner is 0 or more"))?,
            }))
        },
    );
    engine.register_fn(
        "place_brick",
        |shape: &str, x: Dynamic, y: Dynamic, z: Dynamic, r: Dynamic, g: Dynamic, b: Dynamic| {
            push(Op::PlaceBrick(ops::PlaceBrick {
                shape: shape.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                color: [float(&r)?, float(&g)?, float(&b)?, 1.0],
            }))
        },
    );
    engine.register_fn(
        "explode",
        |x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         radius: Dynamic,
         damage: Dynamic,
         brick_radius: Dynamic| {
            push(Op::Explode(ops::Explode {
                position: [float(&x)?, float(&y)?, float(&z)?],
                radius: float(&radius)?,
                damage: float(&damage)?,
                brick_radius: float(&brick_radius)?,
                explosion: None,
                kill_radius: 0.0,
                cone: None,
            }))
        },
    );
    engine.register_fn(
        "explode",
        |x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         radius: Dynamic,
         damage: Dynamic,
         brick_radius: Dynamic,
         explosion: &str| {
            push(Op::Explode(ops::Explode {
                position: [float(&x)?, float(&y)?, float(&z)?],
                radius: float(&radius)?,
                damage: float(&damage)?,
                brick_radius: float(&brick_radius)?,
                explosion: Some(explosion.into()),
                kill_radius: 0.0,
                cone: None,
            }))
        },
    );
    // With the distance within which it kills outright.
    engine.register_fn(
        "explode",
        |x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         radius: Dynamic,
         damage: Dynamic,
         brick_radius: Dynamic,
         explosion: &str,
         kill_radius: Dynamic| {
            push(Op::Explode(ops::Explode {
                position: [float(&x)?, float(&y)?, float(&z)?],
                radius: float(&radius)?,
                damage: float(&damage)?,
                brick_radius: float(&brick_radius)?,
                explosion: Some(explosion.into()),
                kill_radius: float(&kill_radius)?,
                cone: None,
            }))
        },
    );
    // With a cone: only bodies within it of the centre are hurt.
    engine.register_fn(
        "explode",
        |x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         radius: Dynamic,
         damage: Dynamic,
         brick_radius: Dynamic,
         explosion: &str,
         kill_radius: Dynamic,
         dx: Dynamic,
         dy: Dynamic,
         dz: Dynamic,
         cos: Dynamic| {
            push(Op::Explode(ops::Explode {
                position: [float(&x)?, float(&y)?, float(&z)?],
                radius: float(&radius)?,
                damage: float(&damage)?,
                brick_radius: float(&brick_radius)?,
                explosion: Some(explosion.into()),
                kill_radius: float(&kill_radius)?,
                cone: Some(ops::Cone {
                    direction: [float(&dx)?, float(&dy)?, float(&dz)?],
                    cos: float(&cos)?,
                }),
            }))
        },
    );
    engine.register_fn(
        "fire",
        |projectile: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         vx: Dynamic,
         vy: Dynamic,
         vz: Dynamic| {
            fire_op(
                projectile,
                [x, y, z],
                [vx, vy, vz],
                Dynamic::UNIT,
                Dynamic::from(0 as INT),
            )
        },
    );
    engine.register_fn(
        "fire",
        |projectile: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         vx: Dynamic,
         vy: Dynamic,
         vz: Dynamic,
         by: Dynamic| {
            fire_op(
                projectile,
                [x, y, z],
                [vx, vy, vz],
                by,
                Dynamic::from(0 as INT),
            )
        },
    );
    // `fire(projectile, x, y, z, vx, vy, vz, by, age)`: `age` ticks of its life already used.
    engine.register_fn(
        "fire",
        |projectile: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         vx: Dynamic,
         vy: Dynamic,
         vz: Dynamic,
         by: Dynamic,
         age: Dynamic| { fire_op(projectile, [x, y, z], [vx, vy, vz], by, age) },
    );
    engine.register_fn("damage", |target: Dynamic, amount: Dynamic| {
        damage_op(&target, &amount, &Dynamic::UNIT, None, None)
    });
    // `()` credits nobody, as `on_death` passes `()` for no killer.
    engine.register_fn("damage", |target: Dynamic, amount: Dynamic, by: Dynamic| {
        damage_op(&target, &amount, &by, None, None)
    });
    engine.register_fn(
        "damage",
        |target: Dynamic, amount: Dynamic, by: Dynamic, damage_type: &str| {
            damage_op(&target, &amount, &by, Some(damage_type.into()), None)
        },
    );
    // `damage(target, amount, by, type, [vx, vy, vz])`: the hit's Momentum / Mass, a velocity change in units a second.
    engine.register_fn(
        "damage",
        |target: Dynamic, amount: Dynamic, by: Dynamic, damage_type: &str, knock: Array| {
            damage_op(
                &target,
                &amount,
                &by,
                Some(damage_type.into()),
                Some(vector(&knock)?),
            )
        },
    );
    engine.register_fn(
        "teleport",
        |player: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic| {
            push(Op::Teleport(ops::Teleport {
                player: id(&player)?,
                position: [float(&x)?, float(&y)?, float(&z)?],
                yaw: None,
            }))
        },
    );
    // The same, turned to face `yaw` radians.
    engine.register_fn(
        "teleport",
        |player: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic, yaw: Dynamic| {
            push(Op::Teleport(ops::Teleport {
                player: id(&player)?,
                position: [float(&x)?, float(&y)?, float(&z)?],
                yaw: Some(float(&yaw)?),
            }))
        },
    );
    engine.register_fn("respawn", |player: Dynamic| {
        push(Op::Respawn(ops::Respawn {
            player: id(&player)?,
        }))
    });
    engine.register_fn("remove_body", |player: Dynamic| {
        push(Op::RemoveBody(ops::RemoveBody {
            player: id(&player)?,
        }))
    });
    // `set_nametag_visible(player, visible)`: hide or show its name tag.
    engine.register_fn("set_nametag_visible", |player: Dynamic, visible: bool| {
        push(Op::SetNametagVisible(ops::SetNametagVisible {
            player: id(&player)?,
            visible,
        }))
    });
    // `set_player_light(player, on)`: set its native light (the Light key's
    // own) without a press; an Add-On owning the key clears a stale one this way.
    engine.register_fn("set_player_light", |player: Dynamic, on: bool| {
        push(Op::SetPlayerLight(ops::SetPlayerLight {
            player: id(&player)?,
            on,
        }))
    });
    // `set_image_light_flicker(player, amount)`: 0 to 1, how hard the image
    // lights they wear or hold flicker; generic for any rule that wants a held
    // device to stutter. Rides in vitals so each client flickers its own copy.
    engine.register_fn(
        "set_image_light_flicker",
        |player: Dynamic, amount: Dynamic| {
            push(Op::SetImageLightFlicker(ops::SetImageLightFlicker {
                player: id(&player)?,
                amount: float(&amount)?,
            }))
        },
    );
    engine.register_fn("set_archetype", |player: Dynamic, archetype: &str| {
        push(Op::SetArchetype(ops::SetArchetype {
            player: id(&player)?,
            archetype: archetype.into(),
        }))
    });
    engine.register_fn("push_archetype", |player: Dynamic, archetype: &str| {
        push(Op::PushArchetype(ops::PushArchetype {
            player: id(&player)?,
            archetype: archetype.into(),
        }))
    });
    engine.register_fn("pop_archetype", |player: Dynamic, archetype: &str| {
        push(Op::PopArchetype(ops::PopArchetype {
            player: id(&player)?,
            archetype: archetype.into(),
        }))
    });
    engine.register_fn("set_block_state", |brick: Dynamic, state: &str| {
        push(Op::SetBlockState(ops::SetBlockState {
            brick: id(&brick)?,
            state: state.into(),
        }))
    });
    engine.register_fn("control", |player: Dynamic, entity: Dynamic| {
        push(Op::Control(ops::Control {
            player: id(&player)?,
            entity: Some(id(&entity)?),
        }))
    });
    engine.register_fn("release", |player: Dynamic| {
        push(Op::Control(ops::Control {
            player: id(&player)?,
            entity: None,
        }))
    });
    engine.register_fn(
        "spawn_entity",
        |kind: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
            push(Op::SpawnEntity(ops::SpawnEntity {
                kind: kind.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                vars: BTreeMap::new(),
            }))
        },
    );
    engine.register_fn(
        "spawn_entity",
        |kind: &str, x: Dynamic, y: Dynamic, z: Dynamic, vars: Map| {
            let vars = vars
                .into_iter()
                .map(|(k, v)| Ok((k.to_string(), to_json(&v)?)))
                .collect::<Fallible<_>>()?;
            push(Op::SpawnEntity(ops::SpawnEntity {
                kind: kind.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                vars,
            }))
        },
    );
    engine.register_fn("remove_entity", |entity: Dynamic| {
        push(Op::RemoveEntity(ops::RemoveEntity {
            entity: id(&entity)?,
        }))
    });
    engine.register_fn(
        "steer",
        |entity: Dynamic, dx: Dynamic, dz: Dynamic, jump: bool| {
            push(Op::Steer(ops::Steer {
                entity: id(&entity)?,
                direction: [float(&dx)?, float(&dz)?],
                jump,
            }))
        },
    );
    engine.register_fn("label", |entity: Dynamic, label: &str| {
        push(Op::Label(ops::Label {
            entity: id(&entity)?,
            label: label.into(),
        }))
    });
    engine.register_fn("tell", |player: Dynamic, text: &str| {
        push(Op::Tell(ops::Tell {
            player: id(&player)?,
            text: text.into(),
        }))
    });
    // One line to each of a list of players, as one line of the share.
    engine.register_fn("tell", |players: Array, text: &str| {
        let players = players.iter().map(id).collect::<Fallible<Vec<u64>>>()?;
        push(Op::TellPlayers(ops::TellPlayers {
            players,
            text: text.into(),
        }))
    });
    engine.register_fn("broadcast", |text: &str| {
        push(Op::Broadcast(ops::Broadcast { text: text.into() }))
    });
    // log("name", "text") writes a named line to the host's game log;
    // warn("name", "text") also lists it among the Add-On's problems.
    engine.register_fn("log", |name: &str, text: &str| {
        push(Op::Log(ops::Log {
            name: name.into(),
            text: text.into(),
        }))
    });
    engine.register_fn("warn", |name: &str, text: &str| {
        push(Op::Warn(ops::Warn {
            name: name.into(),
            text: text.into(),
        }))
    });
    // copy_build(player, brick, limit, "up" | "down", tool[, options]),
    // copy_box(player, min, max, limit, tool[, options]); options are
    // `copy_rule`'s.
    fn copy_build(
        player: Dynamic,
        brick: Dynamic,
        limit: i64,
        reach: &str,
        tool: &str,
        options: Map,
    ) -> Fallible<INT> {
        let (rule, limited, hold) = copy_rule(&options)?;
        let limited = limited.unwrap_or(false);
        push(Op::CopyBuild(ops::CopyBuild {
            player: id(&player)?,
            brick: id(&brick)?,
            limit: u32::try_from(limit).map_err(|_| "limit must be 1 to 1000000")?,
            reach: crate::ops::StackReach {
                up: match reach {
                    "up" => true,
                    "down" => false,
                    _ => return Err("a stack goes \"up\" or \"down\"".into()),
                },
                limited,
            },
            rule,
            tool: tool.into(),
            hold,
        }))
    }
    engine.register_fn(
        "copy_build",
        |player: Dynamic, brick: Dynamic, limit: i64, reach: &str, tool: &str| {
            copy_build(player, brick, limit, reach, tool, Map::new())
        },
    );
    engine.register_fn("copy_build", copy_build);
    fn copy_box(
        player: Dynamic,
        min: Array,
        max: Array,
        limit: i64,
        tool: &str,
        options: Map,
    ) -> Fallible<INT> {
        let (rule, limited, hold) = copy_rule(&options)?;
        push(Op::CopyBox(ops::CopyBox {
            player: id(&player)?,
            min: vector(&min)?,
            max: vector(&max)?,
            // A box takes what lies wholly inside it unless told otherwise.
            limited: limited.unwrap_or(true),
            limit: u32::try_from(limit).map_err(|_| "limit must be 1 to 1000000")?,
            rule,
            tool: tool.into(),
            hold,
        }))
    }
    engine.register_fn(
        "copy_box",
        |player: Dynamic, min: Array, max: Array, limit: i64, tool: &str| {
            copy_box(player, min, max, limit, tool, Map::new())
        },
    );
    engine.register_fn("copy_box", copy_box);
    engine.register_fn("copy_name", |typed: &str| -> Dynamic {
        crate::ops::copy_name(typed).map_or(Dynamic::UNIT, Dynamic::from)
    });
    fn saved_name(name: &str) -> Result<String, Box<EvalAltResult>> {
        crate::ops::copy_name(name)
            .filter(|n| n == name)
            .ok_or_else(|| format!("`{name}` is not a copy name (see copy_name)").into())
    }
    engine.register_fn("save_copy", |player: Dynamic, name: &str| {
        push(Op::SaveCopy(ops::SaveCopy {
            player: id(&player)?,
            name: saved_name(name)?,
            overwrite: true,
        }))
    });
    // save_copy(player, name, #{ overwrite: false }): keep one saved
    // before, and hear `exists`.
    engine.register_fn("save_copy", |player: Dynamic, name: &str, options: Map| {
        let mut overwrite = true;
        for (key, value) in &options {
            match key.as_str() {
                "overwrite" => {
                    overwrite = value
                        .as_bool()
                        .map_err(|_| "save option `overwrite` is true or false")?
                }
                other => return Err(format!("unknown save option `{other}`").into()),
            }
        }
        push(Op::SaveCopy(ops::SaveCopy {
            player: id(&player)?,
            name: saved_name(name)?,
            overwrite,
        }))
    });
    engine.register_fn("list_copies", |player: Dynamic, filter: &str| {
        let filter = filter.trim();
        if !filter.is_empty() {
            saved_name(filter)?;
        }
        push(Op::ListCopies(ops::ListCopies {
            player: id(&player)?,
            filter: filter.into(),
        }))
    });
    fn load_copy(
        player: Dynamic,
        name: &str,
        limit: i64,
        tool: &str,
        options: Map,
    ) -> Fallible<INT> {
        let mut partial = false;
        let mut whole = false;
        for (key, value) in &options {
            let flag = || {
                value
                    .as_bool()
                    .map_err(|_| format!("load option `{key}` is true or false"))
            };
            match key.as_str() {
                "partial" => partial = flag()?,
                "whole" => whole = flag()?,
                other => return Err(format!("unknown load option `{other}`").into()),
            }
        }
        push(Op::LoadCopy(ops::LoadCopy {
            player: id(&player)?,
            name: saved_name(name)?,
            limit: u32::try_from(limit).map_err(|_| "limit must be 1 to 1000000")?,
            tool: tool.into(),
            partial,
            whole,
        }))
    }
    engine.register_fn(
        "load_copy",
        |player: Dynamic, name: &str, limit: i64, tool: &str| {
            load_copy(player, name, limit, tool, Map::new())
        },
    );
    engine.register_fn("load_copy", load_copy);
    // load_world_save(file): a rule starts loading one of its saved builds
    // from the host's content; it appears over following ticks, as v20's
    // serverDirectSaveFileLoad did for a gamemode's map.
    engine.register_fn("load_world_save", |file: &str| {
        push(Op::LoadWorldSave(ops::LoadWorldSave { file: file.into() }))
    });
    // build_load(): the save still loading, or () when none is in flight.
    engine.register_fn("build_load", || {
        with(|i| {
            Ok(i.snapshot.build_load.as_ref().map_or(Dynamic::UNIT, |l| {
                map([
                    ("label", Dynamic::from(l.label.clone())),
                    ("created", Dynamic::from_int(l.created as i64)),
                    ("total", Dynamic::from_int(l.total as i64)),
                ])
            }))
        })
    });
    engine.register_fn(
        "highlight_copy",
        |player: Dynamic, color: Dynamic, seconds: Dynamic| {
            // `()` keeps each brick's own colour and only makes it glow.
            let color = if color.is_unit() {
                None
            } else {
                let color: Array = color
                    .try_cast()
                    .ok_or("highlight_copy's colour is [r, g, b(, a)] or ()")?;
                let rgb = vector(&color[..color.len().min(3)].to_vec())?;
                let alpha = match color.get(3) {
                    Some(a) => float(a)?,
                    None => 1.0,
                };
                Some([rgb[0], rgb[1], rgb[2], alpha])
            };
            push(Op::HighlightCopy(ops::HighlightCopy {
                player: id(&player)?,
                color,
                seconds: float(&seconds)?,
            }))
        },
    );
    engine.register_fn("mirror_copy", |player: Dynamic, axis: &str| {
        push(Op::MirrorCopy(ops::MirrorCopy {
            player: id(&player)?,
            axis: crate::ops::MirrorAxis::parse(axis)
                .ok_or("mirror_copy's axis is \"x\", \"z\", \"view\" or \"y\"")?,
        }))
    });
    // mirror_ghost(player, axis, asymmetric): the player's ghost brick
    // mirrored where it stands; `asymmetric` is what they are told when it
    // has no exact mirror image.
    engine.register_fn(
        "mirror_ghost",
        |player: Dynamic, axis: &str, asymmetric: &str| {
            push(Op::MirrorGhost(ops::MirrorGhost {
                player: id(&player)?,
                axis: crate::ops::MirrorAxis::parse(axis)
                    .ok_or("mirror_ghost's axis is \"x\", \"z\", \"view\" or \"y\"")?,
                asymmetric: asymmetric.into(),
            }))
        },
    );
    engine.register_fn(
        "move_copy",
        |player: Dynamic, point: Array, normal: Array| {
            push(Op::MoveCopy(ops::MoveCopy {
                player: id(&player)?,
                point: vector(&point)?,
                normal: vector(&normal)?,
            }))
        },
    );
    engine.register_fn("drop_copy", |player: Dynamic| {
        push(Op::DropCopy(ops::DropCopy {
            player: id(&player)?,
        }))
    });
    for (name, show) in [("show_copy", true), ("hide_copy", false)] {
        engine.register_fn(name, move |player: Dynamic| {
            let player = id(&player)?;
            push(if show {
                Op::ShowCopy(ops::ShowCopy { player })
            } else {
                Op::HideCopy(ops::HideCopy { player })
            })
        });
    }
    engine.register_fn(
        "shift_copy",
        |player: Dynamic, x: i64, y: i64, z: i64, super_shift: bool| {
            let step = |v: i64| i32::try_from(v).map_err(|_| "a shift is a few studs or plates");
            push(Op::ShiftCopy(ops::ShiftCopy {
                player: id(&player)?,
                offset: [step(x)?, step(y)?, step(z)?],
                super_shift,
            }))
        },
    );
    engine.register_fn("rotate_copy", |player: Dynamic, direction: i64| {
        push(Op::RotateCopy(ops::RotateCopy {
            player: id(&player)?,
            direction: if direction < 0 { -1 } else { 1 },
        }))
    });
    fn plant_copy(player: Dynamic, options: Map) -> Fallible<INT> {
        let mut float = false;
        for (key, value) in &options {
            match key.as_str() {
                "float" => {
                    float = value
                        .as_bool()
                        .map_err(|_| "plant option `float` is true or false")?
                }
                other => return Err(format!("unknown plant option `{other}`").into()),
            }
        }
        push(Op::PlantCopy(ops::PlantCopy {
            player: id(&player)?,
            float,
        }))
    }
    engine.register_fn("plant_copy", |player: Dynamic| {
        plant_copy(player, Map::new())
    });
    engine.register_fn("plant_copy", plant_copy);
    engine.register_fn("float_copy", |player: Dynamic, float: bool| {
        push(Op::FloatCopy(ops::FloatCopy {
            player: id(&player)?,
            float,
            admin_only: false,
        }))
    });
    // float_copy(player, float, #{ admin_only: true }): floating only
    // while the player is an administrator, checked at each plant.
    engine.register_fn(
        "float_copy",
        |player: Dynamic, float: bool, options: Map| {
            let mut admin_only = false;
            for (key, value) in &options {
                match key.as_str() {
                    "admin_only" => {
                        admin_only = value
                            .as_bool()
                            .map_err(|_| "float option `admin_only` is true or false")?
                    }
                    other => return Err(format!("unknown float option `{other}`").into()),
                }
            }
            push(Op::FloatCopy(ops::FloatCopy {
                player: id(&player)?,
                float,
                admin_only,
            }))
        },
    );
    engine.register_fn("wrench_copy", |player: Dynamic| {
        push(Op::WrenchCopy(ops::WrenchCopy {
            player: id(&player)?,
        }))
    });
    engine.register_fn("super_cut", |player: Dynamic, min: Array, max: Array| {
        push(Op::SuperCut(ops::SuperCut {
            player: id(&player)?,
            min: vector(&min)?,
            max: vector(&max)?,
        }))
    });
    engine.register_fn(
        "fill_box",
        |player: Dynamic, min: Array, max: Array, color: i64| {
            push(Op::FillBox(ops::FillBox {
                player: id(&player)?,
                min: vector(&min)?,
                max: vector(&max)?,
                color: u8::try_from(color).map_err(|_| "color is a palette index, 0 to 255")?,
            }))
        },
    );
    engine.register_fn("plant_wait", |player: Dynamic, seconds: Dynamic| {
        push(Op::PlantWait(ops::PlantWait {
            player: id(&player)?,
            seconds: float(&seconds)?,
        }))
    });
    engine.register_fn("cancel_copy", |player: Dynamic| {
        push(Op::CancelCopy(ops::CancelCopy {
            player: id(&player)?,
        }))
    });
    engine.register_fn("pivot_copy", |player: Dynamic, pivot: &str| {
        let whole = match pivot {
            "whole" => true,
            "start" => false,
            _ => return Err("pivot_copy is \"whole\" or \"start\"".into()),
        };
        push(Op::PivotCopy(ops::PivotCopy {
            player: id(&player)?,
            whole,
        }))
    });
    engine.register_fn("plant_as", |player: Dynamic, target: &str, admin: bool| {
        push(Op::PlantAs(ops::PlantAs {
            player: id(&player)?,
            target: target.trim().into(),
            admin,
        }))
    });
    engine.register_fn("take_paint", |player: Dynamic, take: bool| {
        push(Op::TakePaint(ops::TakePaint {
            player: id(&player)?,
            take,
        }))
    });
    engine.register_fn("scroll_mode", |player: Dynamic, mode: &str| {
        push(Op::SetScrollMode(ops::SetScrollMode {
            player: id(&player)?,
            mode: crate::ops::ScrollMode::parse(mode)
                .ok_or("scroll_mode is \"none\", \"bricks\", \"paint\" or \"tools\"")?,
        }))
    });
    engine.register_fn("cut_copy", |player: Dynamic| {
        push(Op::CutCopy(ops::CutCopy {
            player: id(&player)?,
            each: false,
        }))
    });
    // cut_copy(player, #{ each: true }): each brick the player may cut,
    // the rest counted for `on_copy`.
    engine.register_fn("cut_copy", |player: Dynamic, options: Map| {
        let mut each = false;
        for (key, value) in &options {
            match key.as_str() {
                "each" => {
                    each = value
                        .as_bool()
                        .map_err(|_| "cut option `each` is true or false")?
                }
                other => return Err(format!("unknown cut option `{other}`").into()),
            }
        }
        push(Op::CutCopy(ops::CutCopy {
            player: id(&player)?,
            each,
        }))
    });
    engine.register_fn("paint_copy", |player: Dynamic, color: i64| {
        push(Op::PaintCopy(ops::PaintCopy {
            player: id(&player)?,
            paint: FillPaint::Color(
                u8::try_from(color).map_err(|_| "color is a palette index, 0 to 255")?,
            ),
            each: false,
        }))
    });
    // paint_copy(player, #{ color | color_effect | shape_effect: n }): each
    // brick the player may paint, the rest counted for `on_copy`.
    engine.register_fn("paint_copy", |player: Dynamic, paint: Map| {
        push(Op::PaintCopy(ops::PaintCopy {
            player: id(&player)?,
            paint: fill_paint("paint_copy", &paint)?,
            each: true,
        }))
    });
    // paint_fill(player, brick, paint, options): paint is #{ color: n },
    // #{ color_effect: n } or #{ shape_effect: n }; options holds limit
    // (required) and may hold reach: [sideways, vertical], stop_at_limit
    // limit_message: [text, seconds], limit_error (the plant-limit error
    // when the limit stops it) and refusal_seconds.
    engine.register_fn(
        "paint_fill",
        |player: Dynamic, brick: Dynamic, paint: Map, options: Map| {
            let paint = fill_paint("paint_fill", &paint)?;
            let (mut limit, mut reach, mut stop_at_limit, mut limit_message) =
                (None, None, false, None);
            let (mut refusal_seconds, mut limit_error) = (None, false);
            for (key, value) in options {
                match key.as_str() {
                    "limit" => {
                        limit = Some(
                            value
                                .as_int()
                                .ok()
                                .and_then(|l| u32::try_from(l).ok())
                                .ok_or("limit is a count of bricks")?,
                        )
                    }
                    "reach" => {
                        let r = value.try_cast::<Array>().ok_or("reach is [sideways, vertical]")?;
                        let [side, up] = r.as_slice() else {
                            return fail("reach is [sideways, vertical]");
                        };
                        reach = Some([float(side)?, float(up)?]);
                    }
                    "stop_at_limit" => {
                        stop_at_limit = value.as_bool().map_err(|_| "stop_at_limit is true or false")?
                    }
                    "limit_message" => {
                        let m = value.try_cast::<Array>().ok_or("limit_message is [text, seconds]")?;
                        let [text, seconds] = m.as_slice() else {
                            return fail("limit_message is [text, seconds]");
                        };
                        limit_message = Some((text.to_string(), float(seconds)?));
                    }
                    "limit_error" => {
                        limit_error = value.as_bool().map_err(|_| "limit_error is true or false")?
                    }
                    "refusal_seconds" => refusal_seconds = Some(float(&value)?),
                    other => {
                        return fail(format!(
                            "paint_fill has no option `{other}` (limit, reach, stop_at_limit, limit_message, limit_error, refusal_seconds)"
                        ));
                    }
                }
            }
            push(Op::PaintFill(ops::PaintFill {
                player: id(&player)?,
                brick: id(&brick)?,
                paint,
                limit: limit.ok_or("paint_fill needs a limit")?,
                reach,
                stop_at_limit,
                limit_message,
                refusal_seconds,
                limit_error,
            }))
        },
    );
    // paint_vehicle(player, vehicle, paint, options): paint is #{ color: n }
    // (a palette colour) or #{ rgb: [r, g, b] }; options may hold
    // riders_seconds and refusal_seconds.
    engine.register_fn(
        "paint_vehicle",
        |player: Dynamic, vehicle: Dynamic, paint: Map, options: Map| {
            let vehicle = match object_ref(&vehicle) {
                Ok(ObjectRef::Vehicle(v)) => v,
                Ok(other) => return fail(format!("{other} is not a vehicle")),
                Err(_) => id(&vehicle)?,
            };
            let mut chosen = None;
            for (key, value) in paint {
                let p = match key.as_str() {
                    "color" => VehiclePaint::Color(
                        value
                            .as_int()
                            .ok()
                            .and_then(|i| u8::try_from(i).ok())
                            .ok_or("color is a palette index, 0 to 255")?,
                    ),
                    "rgb" => VehiclePaint::Rgb(color(value, "rgb")?),
                    other => {
                        return fail(format!("paint_vehicle paints color or rgb, not `{other}`"));
                    }
                };
                if chosen.replace(p).is_some() {
                    return fail("paint_vehicle paints one of color or rgb");
                }
            }
            let paint = chosen.ok_or("paint_vehicle needs #{ color: n } or #{ rgb: [r, g, b] }")?;
            let (mut riders_seconds, mut refusal_seconds) = (None, None);
            for (key, value) in options {
                match key.as_str() {
                    "riders_seconds" => riders_seconds = Some(float(&value)?),
                    "refusal_seconds" => refusal_seconds = Some(float(&value)?),
                    other => {
                        return fail(format!(
                            "paint_vehicle has no option `{other}` (riders_seconds, refusal_seconds)"
                        ));
                    }
                }
            }
            push(Op::PaintVehicle(ops::PaintVehicle {
                player: id(&player)?,
                vehicle,
                paint,
                riders_seconds,
                refusal_seconds,
            }))
        },
    );
    engine.register_fn(
        "show_box",
        |player: Dynamic, min: Array, max: Array, tool: &str| {
            push(Op::ShowBox(ops::ShowBox {
                player: id(&player)?,
                area: Some((vector(&min)?, vector(&max)?)),
                tool: tool.into(),
            }))
        },
    );
    engine.register_fn("hide_box", |player: Dynamic| {
        push(Op::ShowBox(ops::ShowBox {
            player: id(&player)?,
            area: None,
            tool: String::new(),
        }))
    });
    engine.register_fn("show_shapes", |owner: Dynamic, key: &str, shapes: Array| {
        push(Op::ShowShapes(ops::ShowShapes {
            owner: shape_owner(&owner)?,
            key: key.into(),
            shapes: shapes
                .into_iter()
                .map(world_shape)
                .collect::<Fallible<_>>()?,
        }))
    });
    engine.register_fn("hide_shapes", |owner: Dynamic, key: &str| {
        push(Op::ShowShapes(ops::ShowShapes {
            owner: shape_owner(&owner)?,
            key: key.into(),
            shapes: Vec::new(),
        }))
    });
    engine.register_fn("give_item", |player: Dynamic, item: &str, equip: bool| {
        push(Op::GiveItem(ops::GiveItem {
            player: id(&player)?,
            item: item.into(),
            equip,
        }))
    });
    // Every tool slot at once (`forceEquip`): an item id or () per slot.
    engine.register_fn("set_tools", |player: Dynamic, tools: Array| {
        let tools = tools
            .into_iter()
            .map(|t| {
                if t.is_unit() || t.to_string().is_empty() {
                    Ok(None)
                } else {
                    t.into_string()
                        .map(Some)
                        .map_err(|_| "a tool is an item id or ()")
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        push(Op::SetTools(ops::SetTools {
            player: id(&player)?,
            tools,
        }))
    });
    engine.register_fn("take_item", |player: Dynamic, item: &str| {
        push(Op::TakeItem(ops::TakeItem {
            player: id(&player)?,
            item: item.into(),
        }))
    });
    engine.register_fn(
        "drop_item",
        |item: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
            push(Op::DropItem(ops::DropItem {
                item: item.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                velocity: [0.0; 3],
                paint: None,
                data: None,
                seconds: None,
            }))
        },
    );
    engine.register_fn(
        "drop_item",
        |item: &str, x: Dynamic, y: Dynamic, z: Dynamic, vx: Dynamic, vy: Dynamic, vz: Dynamic| {
            push(Op::DropItem(ops::DropItem {
                item: item.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                velocity: [float(&vx)?, float(&vy)?, float(&vz)?],
                paint: None,
                data: None,
                seconds: None,
            }))
        },
    );
    // `data` (`()` for none) reaches `on_pickup` as `info.data`.
    engine.register_fn(
        "drop_item",
        |item: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         vx: Dynamic,
         vy: Dynamic,
         vz: Dynamic,
         data: Dynamic| {
            push(Op::DropItem(ops::DropItem {
                item: item.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                velocity: [float(&vx)?, float(&vy)?, float(&vz)?],
                data: if data.is_unit() {
                    None
                } else {
                    Some(to_json(&data)?)
                },
                paint: None,
                seconds: None,
            }))
        },
    );
    // A world item held where it is put, on a map mover when `mover` names
    // one (`()` for none): place_item(item, x, y, z, nx, ny, nz, mover,
    // seconds).
    engine.register_fn(
        "place_item",
        |item: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         nx: Dynamic,
         ny: Dynamic,
         nz: Dynamic,
         mover: Dynamic,
         seconds: i64| {
            let mover = if mover.is_unit() {
                None
            } else {
                Some(
                    mover
                        .into_string()
                        .map_err(|_| "a mover is named by text")?,
                )
            };
            push(Op::PlaceItem(ops::PlaceItem {
                item: item.into(),
                position: [float(&x)?, float(&y)?, float(&z)?],
                normal: [float(&nx)?, float(&ny)?, float(&nz)?],
                mover,
                data: None,
                seconds: u32::try_from(seconds).map_err(|_| "seconds is 1 up to ten minutes")?,
            }))
        },
    );
    engine.register_fn("heal", |player: Dynamic, amount: Dynamic| {
        push(Op::Heal(ops::Heal {
            player: id(&player)?,
            amount: float(&amount)?,
        }))
    });
    engine.register_fn(
        "spawn_explosion",
        |player: Dynamic, projectile: &str, scale: Dynamic| {
            push(Op::SpawnExplosion(ops::SpawnExplosion {
                player: id(&player)?,
                projectile: projectile.into(),
                scale: float(&scale)?,
            }))
        },
    );
    // `()` as the player prints to everyone.
    for (name, bottom) in [("center_print", false), ("bottom_print", true)] {
        engine.register_fn(
            name,
            move |player: Dynamic, text: &str, seconds: Dynamic| {
                push(Op::Print(ops::Print {
                    player: if player.is_unit() {
                        None
                    } else {
                        Some(id(&player)?)
                    },
                    text: text.into(),
                    seconds: float(&seconds)?,
                    bottom,
                    hide_bar: false,
                }))
            },
        );
    }
    engine.register_fn(
        "bottom_print",
        |player: Dynamic, text: &str, seconds: Dynamic, hide_bar: bool| {
            push(Op::Print(ops::Print {
                player: if player.is_unit() {
                    None
                } else {
                    Some(id(&player)?)
                },
                text: text.into(),
                seconds: float(&seconds)?,
                bottom: true,
                hide_bar,
            }))
        },
    );
    // hud_line(player, feed, text, seconds[, options]): a line on a HUD
    // message feed; `()` as the player posts it for everyone. Options:
    // `color` ([r, g, b] or [r, g, b, a]) and `icon` (one of the element's
    // icon names).
    fn hud_line(
        player: Dynamic,
        feed: &str,
        text: &str,
        seconds: Dynamic,
        options: Map,
    ) -> Fallible<INT> {
        let (mut color, mut icon) = (None, None);
        for (key, value) in options {
            match key.as_str() {
                "color" => {
                    let c = value
                        .into_typed_array::<Dynamic>()
                        .map_err(|_| "color is [r, g, b] or [r, g, b, a]")?;
                    let c = c.iter().map(float).collect::<Fallible<Vec<f32>>>()?;
                    color = Some(match c[..] {
                        [r, g, b] => [r, g, b, 1.0],
                        [r, g, b, a] => [r, g, b, a],
                        _ => return fail("color is [r, g, b] or [r, g, b, a]"),
                    });
                }
                "icon" => {
                    icon = Some(
                        value
                            .into_string()
                            .map_err(|_| "icon is the name of one of the feed's icons")?,
                    );
                }
                other => {
                    return fail(format!("hud_line has no option `{other}` (color, icon)"));
                }
            }
        }
        push(Op::HudLine(ops::HudLine {
            player: if player.is_unit() {
                None
            } else {
                Some(id(&player)?)
            },
            feed: feed.into(),
            text: text.into(),
            seconds: float(&seconds)?,
            color,
            icon,
        }))
    }
    engine.register_fn(
        "hud_line",
        |player: Dynamic, feed: &str, text: &str, seconds: Dynamic| {
            hud_line(player, feed, text, seconds, Map::new())
        },
    );
    engine.register_fn("hud_line", hud_line);
    // `()` as the player flashes everyone's screen.
    engine.register_fn(
        "screen_flash",
        |player: Dynamic, color: Array, seconds: Dynamic| {
            let color = match color.as_slice() {
                [r, g, b, a] => [float(r)?, float(g)?, float(b)?, float(a)?],
                _ => return fail("a colour is [r, g, b, a] from 0 to 1"),
            };
            push(Op::ScreenFlash(ops::ScreenFlash {
                player: if player.is_unit() {
                    None
                } else {
                    Some(id(&player)?)
                },
                color,
                seconds: float(&seconds)?,
            }))
        },
    );
    // screen_overlay(player, #{ seconds, peak, light, dark, curve }): a
    // full-screen overlay following a curve, `()` as the player for
    // everyone. See docs/modding/rules.md.
    engine.register_fn("screen_overlay", |player: Dynamic, spec: Dynamic| {
        let overlay: bri_content::screen_overlay::Overlay =
            serde_json::to_value(view::plain(&spec))
                .and_then(serde_json::from_value)
                .map_err(|e| {
                    format!("a screen overlay is #{{ seconds, peak, light, dark, curve }}: {e}")
                })?;
        push(Op::ScreenOverlay(ops::ScreenOverlay {
            player: if player.is_unit() {
                None
            } else {
                Some(id(&player)?)
            },
            overlay,
        }))
    });
    // screen_image(player, #{ images=[...] or sequence=#{prefix,count}, fps,
    // seconds, aspect }): a full-screen still or animated image cycled
    // client-side at `fps`, held for `seconds` then faded out; `()` as the
    // player for everyone. An empty spec (`screen_image(player, ())`) clears
    // the board showing (fading it out). See docs/modding/rules.md.
    engine.register_fn("screen_image", |player: Dynamic, spec: Dynamic| {
        let cue = if spec.is_unit() {
            None
        } else {
            Some(
                serde_json::to_value(view::plain(&spec))
                    .and_then(serde_json::from_value)
                    .map_err(|e| {
                        format!(
                            "a screen image is #{{ images or sequence, fps, seconds, aspect }}: {e}"
                        )
                    })?,
            )
        };
        push(Op::ScreenImage(ops::ScreenImage {
            player: if player.is_unit() {
                None
            } else {
                Some(id(&player)?)
            },
            cue,
        }))
    });
    // Every member of a mini-game, counted once.
    engine.register_fn("tell_minigame", |game: Dynamic, text: &str| {
        push(Op::TellMinigame(ops::TellMinigame {
            game: id(&game)?,
            text: text.into(),
            except: None,
        }))
    });
    engine.register_fn(
        "tell_minigame",
        |game: Dynamic, text: &str, except: Dynamic| {
            push(Op::TellMinigame(ops::TellMinigame {
                game: id(&game)?,
                text: text.into(),
                except: Some(id(&except)?),
            }))
        },
    );
    for (name, bottom) in [
        ("center_print_minigame", false),
        ("bottom_print_minigame", true),
    ] {
        engine.register_fn(name, move |game: Dynamic, text: &str, seconds: Dynamic| {
            push(Op::PrintMinigame(ops::PrintMinigame {
                game: id(&game)?,
                text: text.into(),
                seconds: float(&seconds)?,
                bottom,
            }))
        });
    }
    engine.register_fn("message_box", |player: Dynamic, title: &str, text: &str| {
        push(Op::MessageBox(ops::MessageBox {
            player: id(&player)?,
            title: title.into(),
            text: text.into(),
        }))
    });
    engine.register_fn(
        "ask",
        |player: Dynamic, title: &str, text: &str, command: &str| {
            push(Op::Ask(ops::Ask {
                player: id(&player)?,
                title: title.into(),
                text: text.into(),
                command: command.into(),
            }))
        },
    );
    // music_menu(p, title, command): the wrench Sound dialog as this
    // package's track picker (V21's Script_VehicleStereo).
    engine.register_fn(
        "music_menu",
        |player: Dynamic, title: &str, command: &str| {
            push(Op::MusicMenu(ops::MusicMenu {
                player: id(&player)?,
                title: title.into(),
                command: command.into(),
            }))
        },
    );
    engine.register_fn("plant_error", |player: Dynamic, error: &str| {
        push(Op::PlantError(ops::PlantError {
            player: id(&player)?,
            error: error.to_ascii_lowercase(),
        }))
    });
    engine.register_fn("play_sound", |player: Dynamic, profile: &str| {
        push(Op::Sound(sound(
            profile,
            SoundAt::Player(id(&player)?),
            1.0,
            1.0,
            0.0,
        )))
    });
    engine.register_fn(
        "play_sound",
        |player: Dynamic, profile: &str, volume: Dynamic| {
            push(Op::Sound(sound(
                profile,
                SoundAt::Player(id(&player)?),
                float(&volume)?,
                1.0,
                0.0,
            )))
        },
    );
    // `PlaySound(sound, slot, volume, bNoOverride, radius, pitch)`: the
    // volume, then the pitch (times the profile's own).
    engine.register_fn(
        "play_sound",
        |player: Dynamic, profile: &str, volume: Dynamic, pitch: Dynamic| {
            push(Op::Sound(sound(
                profile,
                SoundAt::Player(id(&player)?),
                float(&volume)?,
                float(&pitch)?,
                0.0,
            )))
        },
    );
    engine.register_fn(
        "sound_at",
        |profile: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
            push(Op::Sound(sound(
                profile,
                SoundAt::Position([float(&x)?, float(&y)?, float(&z)?]),
                1.0,
                1.0,
                0.0,
            )))
        },
    );
    engine.register_fn(
        "sound_at",
        |profile: &str, x: Dynamic, y: Dynamic, z: Dynamic, volume: Dynamic| {
            push(Op::Sound(sound(
                profile,
                SoundAt::Position([float(&x)?, float(&y)?, float(&z)?]),
                float(&volume)?,
                1.0,
                0.0,
            )))
        },
    );
    // Explicit actor attribution: ordinary sound effects never imply speech.
    engine.register_fn(
        "speak_at",
        |actor: Dynamic,
         profile: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         volume: Dynamic,
         pitch: Dynamic,
         radius: Dynamic| {
            push(Op::Sound(sound(
                profile,
                SoundAt::Speech {
                    actor: id(&actor)?,
                    position: [float(&x)?, float(&y)?, float(&z)?],
                },
                float(&volume)?,
                float(&pitch)?,
                float(&radius)?,
            )))
        },
    );
    // With the volume, the pitch and the radius it is heard out to.
    engine.register_fn(
        "sound_at",
        |profile: &str,
         x: Dynamic,
         y: Dynamic,
         z: Dynamic,
         volume: Dynamic,
         pitch: Dynamic,
         radius: Dynamic| {
            push(Op::Sound(sound(
                profile,
                SoundAt::Position([float(&x)?, float(&y)?, float(&z)?]),
                float(&volume)?,
                float(&pitch)?,
                float(&radius)?,
            )))
        },
    );
    // Cut every instance of a profile playing for one player, with a short
    // fade on the client: the static's crackle under Render's kill sting.
    engine.register_fn("stop_sound", |player: Dynamic, profile: &str| {
        push(Op::StopSound(ops::StopSound {
            player: id(&player)?,
            profile: profile.to_string(),
        }))
    });
    physics::register(engine);
    register_queries(engine);
    register_presentation(engine);
    games::register(engine);
    bots::register(engine);
}

/// A copy's options map: `trust` ("build" or "full"), `public_bricks`, `admin`,
/// `partial` (bools, see [`crate::ops::CopyRule`]) and `limited`: a stack
/// keeps to its side of the clicked brick (default false); a box takes only
/// what lies wholly inside it (default true). Unnamed options keep their
/// defaults.
type CopyOptions = (crate::ops::CopyRule, Option<bool>, crate::ops::CopyHold);
fn copy_rule(options: &Map) -> Result<CopyOptions, Box<EvalAltResult>> {
    let mut rule = crate::ops::CopyRule::default();
    let mut limited = None;
    let mut hold = crate::ops::CopyHold::default();
    for (key, value) in options {
        let flag = || {
            value
                .as_bool()
                .map_err(|_| format!("copy option `{key}` is true or false"))
        };
        match key.as_str() {
            "trust" => {
                rule.trust = match value.clone().into_string().as_deref() {
                    Ok("none") => crate::ops::CopyTrust::None,
                    Ok("build") => crate::ops::CopyTrust::Build,
                    Ok("full") => crate::ops::CopyTrust::Full,
                    Ok("self") => crate::ops::CopyTrust::Own,
                    _ => {
                        return Err(
                            "copy option `trust` is \"none\", \"build\", \"full\" or \"self\""
                                .into(),
                        );
                    }
                }
            }
            "public_bricks" => rule.public = flag()?,
            "admin" => rule.admin = flag()?,
            "partial" => rule.partial = flag()?,
            "stack" => rule.stack = flag()?,
            "limited" => limited = Some(flag()?),
            "hidden" => hold.hidden = flag()?,
            "add" => hold.add = flag()?,
            other => return Err(format!("unknown copy option `{other}`").into()),
        }
    }
    Ok((rule, limited, hold))
}

fn damage_op(
    target_value: &Dynamic,
    amount: &Dynamic,
    by: &Dynamic,
    damage_type: Option<String>,
    knock: Option<[f32; 3]>,
) -> Fallible<INT> {
    push(Op::Damage(ops::Damage {
        target: target(target_value)?,
        amount: float(amount)?,
        by: player_or_none(by)?,
        damage_type,
        knock,
    }))
}

/// Questions for the live world: rays and the damage rules.
fn register_queries(engine: &mut Engine) {
    engine.register_fn("connection", |owner: Dynamic| {
        let owner = id(&owner)?;
        with_world(|world, i| match world.connection(owner) {
            Some(c) => view_in(i, Some(Of::Player(owner)), || {
                map([
                    ("id", Dynamic::from_int(c.id as i64)),
                    ("name", c.name.into()),
                    ("loading", c.loading.into()),
                    (
                        "minigame",
                        c.minigame
                            .map_or(Dynamic::UNIT, |g| Dynamic::from_int(g as i64)),
                    ),
                    (
                        "team",
                        c.team
                            .map_or(Dynamic::UNIT, |t| Dynamic::from_int(t as i64)),
                    ),
                    ("alive", c.alive.map_or(Dynamic::UNIT, Dynamic::from_bool)),
                    (
                        "x",
                        c.position
                            .map_or(Dynamic::UNIT, |p| Dynamic::from_float(p[0] as f64)),
                    ),
                    (
                        "y",
                        c.position
                            .map_or(Dynamic::UNIT, |p| Dynamic::from_float(p[1] as f64)),
                    ),
                    (
                        "z",
                        c.position
                            .map_or(Dynamic::UNIT, |p| Dynamic::from_float(p[2] as f64)),
                    ),
                ])
            }),
            None => Ok(Dynamic::UNIT),
        })
    });
    fn raycast(
        from: Array,
        direction: Array,
        range: Dynamic,
        ignore: Dynamic,
    ) -> Fallible<Dynamic> {
        let from = vector(&from)?;
        let direction = vector(&direction)?;
        let range = float(&range)?;
        let ignore = player_or_none(&ignore)?;
        let length = (direction[0].powi(2) + direction[1].powi(2) + direction[2].powi(2)).sqrt();
        if !length.is_finite() || length <= 1e-6 {
            return fail("a ray's direction cannot be zero");
        }
        if range <= 0.0 || range > crate::ops::MAX_RAY_RANGE {
            return fail(format!(
                "a ray reaches 0 to {} units",
                crate::ops::MAX_RAY_RANGE
            ));
        }
        if from.iter().any(|c| c.abs() > 1_000_000.0) {
            return fail("a ray starts inside the world's bounds");
        }
        let direction = direction.map(|c| c / length);
        with_world(|world, i| {
            if i.rays >= crate::ops::MAX_RAYS_PER_CALL {
                return fail(format!(
                    "more than {} rays in one call",
                    crate::ops::MAX_RAYS_PER_CALL
                ));
            }
            i.rays += 1;
            Ok(world
                .raycast(from, direction, range, ignore)
                .map_or(Dynamic::UNIT, |hit| ray_map(&hit)))
        })
    }
    engine.register_fn(
        "raycast",
        |from: Array, direction: Array, range: Dynamic| {
            raycast(from, direction, range, Dynamic::UNIT)
        },
    );
    engine.register_fn("raycast", raycast);
    engine.register_fn("can_damage", |by: Dynamic, target_value: Dynamic| {
        let Some(by) = player_or_none(&by)? else {
            return fail("can_damage asks about a player");
        };
        let target = target(&target_value)?;
        with_world(|world, _| Ok(world.can_damage(by, target)))
    });
    // Whether an Add-On is enabled in this game (an optional dependency).
    engine.register_fn("enabled", |id: &str| {
        with_world(|world, _| Ok(world.enabled(id)))
    });
    // Whether this is a single-player or LAN game (`$Server::LAN`).
    engine.register_fn("lan", || with_world(|world, _| Ok(world.lan())));
    // The generated world's voxel a brick is, #{ x, y, z, material } in
    // voxel coordinates, or () for any other brick.
    engine.register_fn("voxel", |brick: Dynamic| {
        let brick = id(&brick)?;
        with_world(|world, _| {
            Ok(world
                .voxel(brick)
                .map_or(Dynamic::UNIT, |([x, y, z], material)| {
                    map([
                        ("x", Dynamic::from_int(x)),
                        ("y", Dynamic::from_int(y)),
                        ("z", Dynamic::from_int(z)),
                        ("material", material.into()),
                    ])
                }))
        })
    });
    engine.register_fn("can_place_voxel", |x: i64, y: i64, z: i64| {
        with_world(|world, _| Ok(world.can_place_voxel([x, y, z])))
    });
    // The part of a player a hit at a point strikes, "head", "torso" or
    // "legs" (`getDamageLocation`), or () for no living player.
    engine.register_fn(
        "hit_region",
        |player: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic| {
            let player = id(&player)?;
            let point = [float(&x)?, float(&y)?, float(&z)?];
            with_world(|world, _| {
                Ok(world
                    .hit_region(player, point)
                    .map_or(Dynamic::UNIT, Dynamic::from))
            })
        },
    );
    // The bricks overlapping a box, as ids: up to 1024.
    engine.register_fn("bricks_in", |min: Array, max: Array| {
        let min = vector(&min)?;
        let max = vector(&max)?;
        if (0..3).any(|a| max[a] < min[a] || max[a] - min[a] > crate::ops::MAX_BOX_SPAN) {
            return fail("bricks_in needs a box no more than 256 units a side, min before max");
        }
        with_world(|world, _| {
            Ok(Dynamic::from_array(
                world
                    .bricks_in(min, max, MAX_BRICKS_IN)
                    .into_iter()
                    .map(|b| Dynamic::from_int(b as i64))
                    .collect(),
            ))
        })
    });
    // Whether this call's player may change a brick: their own trust, or
    // inside a minigame a build it plays with.
    engine.register_fn("can_edit", |brick: Dynamic| {
        let brick = id(&brick)?;
        with_world(|world, i| Ok(world.can_edit(i.caller, brick)))
    });
    // How far `player` is trusted with `builder`'s bricks
    // (`getTrustLevel`): 0 none, 1 build, 2 full, 3 their own.
    engine.register_fn("trust", |player: Dynamic, builder: Dynamic| {
        let (player, builder) = (id(&player)?, id(&builder)?);
        with_world(|world, _| Ok(i64::from(world.trust_level(player, builder))))
    });
    // may_copy(player, brick, options): whether a copy by the player with
    // these copy options (`copy_build`'s) would take the brick: the New
    // Duplicator's `ndTrustCheckSelect` for a box corner.
    engine.register_fn(
        "may_copy",
        |player: Dynamic, brick: Dynamic, options: Map| {
            let (player, brick) = (id(&player)?, id(&brick)?);
            let (rule, _, _) = copy_rule(&options)?;
            with_world(|world, _| Ok(world.may_copy(player, brick, rule)))
        },
    );
    engine.register_fn("can_plant", |kind: &str, position: Array, turns: i64| {
        let position = vector(&position)?;
        let turns = u8::try_from(turns.rem_euclid(4)).expect("0..4");
        with_world(|world, _| Ok(world.can_plant(kind, position, turns)))
    });
    // The box a brick fills, #{ min: [x, y, z], max: [x, y, z] } in world
    // units, or () when there is no such brick.
    engine.register_fn("brick_box", |brick: Dynamic| {
        let brick = id(&brick)?;
        with_world(|world, _| {
            Ok(world.brick_box(brick).map_or(Dynamic::UNIT, |(min, max)| {
                let point = |p: [f32; 3]| {
                    Dynamic::from_array(
                        p.iter()
                            .map(|v| Dynamic::from_float(f64::from(*v)))
                            .collect(),
                    )
                };
                map([("min", point(min)), ("max", point(max))])
            }))
        })
    });
}

/// The `effects` operations, and the player view and image operations.
fn register_presentation(engine: &mut Engine) {
    fn beam(from: Array, to: Array, options: Map) -> Fallible<INT> {
        let mut color = [1.0, 0.9, 0.6, 1.0];
        let mut width = 0.05;
        let mut seconds = 0.1;
        let mut muzzle = None;
        for (key, value) in options {
            match key.as_str() {
                "color" => {
                    let c = value
                        .into_typed_array::<Dynamic>()
                        .map_err(|_| "color is [r, g, b] or [r, g, b, a]")?;
                    let c = c.iter().map(float).collect::<Fallible<Vec<f32>>>()?;
                    color = match c[..] {
                        [r, g, b] => [r, g, b, 1.0],
                        [r, g, b, a] => [r, g, b, a],
                        _ => return fail("color is [r, g, b] or [r, g, b, a]"),
                    };
                }
                "width" => width = float(&value)?,
                "seconds" => seconds = float(&value)?,
                "muzzle" => muzzle = player_or_none(&value)?,
                other => {
                    return fail(format!(
                        "beam has no option `{other}` (color, width, seconds, muzzle)"
                    ));
                }
            }
        }
        push(Op::Beam(ops::Beam {
            from: vector(&from)?,
            to: vector(&to)?,
            color,
            width,
            seconds,
            muzzle,
        }))
    }
    engine.register_fn(
        "body_flash",
        |player: Dynamic, color: Array, seconds: Dynamic| {
            let color = match color.as_slice() {
                [r, g, b, a] => [float(r)?, float(g)?, float(b)?, float(a)?],
                _ => return fail("a colour is [r, g, b, a] from 0 to 1"),
            };
            push(Op::BodyFlash(ops::BodyFlash {
                player: id(&player)?,
                color,
                seconds: float(&seconds)?,
            }))
        },
    );
    // body_shell(player, shell, strength, seconds): one of the weapons pack's
    // shells over a body at a strength from 0 to 1, fading over `seconds`.
    engine.register_fn(
        "body_shell",
        |player: Dynamic, shell: &str, strength: Dynamic, seconds: Dynamic| {
            push(Op::BodyShell(ops::BodyShell {
                player: id(&player)?,
                shell: shell.to_owned(),
                strength: float(&strength)?,
                seconds: float(&seconds)?,
            }))
        },
    );
    // effect_at(effect, position, direction[, scale]): direction is the
    // surface normal the effect faces out of; it need not be unit length.
    fn effect_at(effect: &str, position: Array, direction: Array, scale: f32) -> Fallible<INT> {
        let direction = vector(&direction)?;
        let length = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !(length.is_finite() && length > 1e-6) {
            return fail("effect_at needs a direction that is not zero");
        }
        push(Op::EffectAt(ops::EffectAt {
            effect: effect.to_owned(),
            position: vector(&position)?,
            direction: direction.map(|v| v / length),
            scale,
        }))
    }
    engine.register_fn("effect_at", |e: &str, p: Array, d: Array| {
        effect_at(e, p, d, 1.0)
    });
    engine.register_fn("effect_at", |e: &str, p: Array, d: Array, s: Dynamic| {
        effect_at(e, p, d, float(&s)?)
    });
    // set_teleport_sound(profile): what a map teleporter plays at the ears
    // of each player it sends through; () for none.
    engine.register_fn("set_teleport_sound", |profile: &str| {
        push(Op::SetTeleportSound(ops::SetTeleportSound {
            profile: Some(profile.to_owned()),
        }))
    });
    engine.register_fn("set_teleport_sound", |_none: ()| {
        push(Op::SetTeleportSound(ops::SetTeleportSound {
            profile: None,
        }))
    });
    engine.register_fn("beam", |from: Array, to: Array| beam(from, to, Map::new()));
    engine.register_fn("beam", beam);
    // play_music(player, track[, options]) / play_music_all(track[, options]),
    // stop_music(player[, fade]) / stop_music_all([fade]). Options:
    // `looping` (default true; `loop` is a Rhai keyword) and `fade`,
    // seconds to fade in, and `volume` (0..=1, default 1).
    fn music(player: Option<u64>, track: &str, options: Map) -> Fallible<INT> {
        let (mut looping, mut fade, mut volume) = (true, 0.0, 1.0);
        for (key, value) in options {
            match key.as_str() {
                "looping" => {
                    looping = value.as_bool().map_err(|_| "looping is true or false")?;
                }
                "fade" => fade = float(&value)?,
                "volume" => volume = float(&value)?,
                other => {
                    return fail(format!(
                        "play_music has no option `{other}` (looping, fade, volume)"
                    ));
                }
            }
        }
        push(Op::Music(ops::Music {
            player,
            track: Some(track.into()),
            looping,
            fade,
            volume,
        }))
    }
    fn stop_music(player: Option<u64>, fade: f32) -> Fallible<INT> {
        push(Op::Music(ops::Music {
            player,
            track: None,
            looping: false,
            fade,
            volume: 1.0,
        }))
    }
    engine.register_fn("play_music", |p: Dynamic, track: &str| {
        music(Some(id(&p)?), track, Map::new())
    });
    engine.register_fn("play_music", |p: Dynamic, track: &str, options: Map| {
        music(Some(id(&p)?), track, options)
    });
    engine.register_fn("play_music_all", |track: &str| {
        music(None, track, Map::new())
    });
    engine.register_fn("play_music_all", |track: &str, options: Map| {
        music(None, track, options)
    });
    engine.register_fn("stop_music", |p: Dynamic| stop_music(Some(id(&p)?), 0.0));
    engine.register_fn("stop_music", |p: Dynamic, fade: Dynamic| {
        stop_music(Some(id(&p)?), float(&fade)?)
    });
    engine.register_fn("stop_music_all", || stop_music(None, 0.0));
    engine.register_fn("stop_music_all", |fade: Dynamic| {
        stop_music(None, float(&fade)?)
    });
    // play_ambient(player, key, track[, options]) /
    // play_ambient_all(key, track[, options]), stop_ambient(player, key[,
    // fade]) / stop_ambient_all(key[, fade]). Options: `volume` (0 to 1),
    // `fade` (seconds to fade in), `at` ([x, y, z] to place it in the
    // world) and `range` (how far a placed one carries, default 60).
    fn ambient(player: Option<u64>, key: &str, track: &str, options: Map) -> Fallible<INT> {
        let mut op = ops::Ambient {
            player,
            key: key.into(),
            track: Some(track.into()),
            volume: 1.0,
            fade: 0.0,
            at: None,
            range: 60.0,
        };
        for (name, value) in options {
            match name.as_str() {
                "volume" => op.volume = float(&value)?,
                "fade" => op.fade = float(&value)?,
                "range" => op.range = float(&value)?,
                "at" => {
                    let at = value
                        .try_cast::<Array>()
                        .ok_or("play_ambient's `at` is [x, y, z]")?;
                    op.at = Some(vector(&at)?);
                }
                other => {
                    return fail(format!(
                        "play_ambient has no option `{other}` (volume, fade, at, range)"
                    ));
                }
            }
        }
        push(Op::Ambient(op))
    }
    fn stop_ambient(player: Option<u64>, key: &str, fade: f32) -> Fallible<INT> {
        push(Op::Ambient(ops::Ambient {
            player,
            key: key.into(),
            track: None,
            volume: 1.0,
            fade,
            at: None,
            range: 60.0,
        }))
    }
    engine.register_fn("play_ambient", |p: Dynamic, key: &str, track: &str| {
        ambient(Some(id(&p)?), key, track, Map::new())
    });
    engine.register_fn(
        "play_ambient",
        |p: Dynamic, key: &str, track: &str, options: Map| {
            ambient(Some(id(&p)?), key, track, options)
        },
    );
    engine.register_fn("play_ambient_all", |key: &str, track: &str| {
        ambient(None, key, track, Map::new())
    });
    engine.register_fn(
        "play_ambient_all",
        |key: &str, track: &str, options: Map| ambient(None, key, track, options),
    );
    engine.register_fn("stop_ambient", |p: Dynamic, key: &str| {
        stop_ambient(Some(id(&p)?), key, 0.0)
    });
    engine.register_fn("stop_ambient", |p: Dynamic, key: &str, fade: Dynamic| {
        stop_ambient(Some(id(&p)?), key, float(&fade)?)
    });
    engine.register_fn("stop_ambient_all", |key: &str| stop_ambient(None, key, 0.0));
    engine.register_fn("stop_ambient_all", |key: &str, fade: Dynamic| {
        stop_ambient(None, key, float(&fade)?)
    });
    // world_volume(player, scale, seconds[, fade]) / world_volume_all(scale,
    // seconds[, fade]): the world's sounds at `scale` (0 to 1) times their
    // volume for `seconds`, easing in and out over `fade`. See
    // docs/modding/rules.md.
    fn world_volume(player: Option<u64>, scale: f32, seconds: f32, fade: f32) -> Fallible<INT> {
        push(Op::WorldVolume(ops::WorldVolume {
            player,
            scale,
            seconds,
            fade,
        }))
    }
    engine.register_fn(
        "world_volume",
        |p: Dynamic, scale: Dynamic, seconds: Dynamic| {
            world_volume(Some(id(&p)?), float(&scale)?, float(&seconds)?, 0.0)
        },
    );
    engine.register_fn(
        "world_volume",
        |p: Dynamic, scale: Dynamic, seconds: Dynamic, fade: Dynamic| {
            world_volume(
                Some(id(&p)?),
                float(&scale)?,
                float(&seconds)?,
                float(&fade)?,
            )
        },
    );
    engine.register_fn("world_volume_all", |scale: Dynamic, seconds: Dynamic| {
        world_volume(None, float(&scale)?, float(&seconds)?, 0.0)
    });
    engine.register_fn(
        "world_volume_all",
        |scale: Dynamic, seconds: Dynamic, fade: Dynamic| {
            world_volume(None, float(&scale)?, float(&seconds)?, float(&fade)?)
        },
    );
    // `%player.playThread(thread, sequence)`, or its `schedule(ms, ...)`
    // `after` seconds later.
    fn play_thread(player: Dynamic, thread: i64, sequence: &str, after: f64) -> Fallible<INT> {
        push(Op::PlayThread(ops::PlayThread {
            player: id(&player)?,
            thread: u8::try_from(thread).map_err(|_| "thread is 0 to 3")?,
            sequence: sequence.into(),
            after: after as f32,
        }))
    }
    engine.register_fn(
        "play_thread",
        |player: Dynamic, thread: i64, sequence: &str| play_thread(player, thread, sequence, 0.0),
    );
    engine.register_fn("play_thread", play_thread);
    // Every map light within `radius` of `at`: `on` (true), `color`
    // ([1.0, 1.0, 1.0], times the recovered colour) and `brightness` (1.0);
    // an empty map puts them back as the map was lit.
    fn set_map_lights(at: Array, radius: Dynamic, options: Map) -> Fallible<INT> {
        let mut on = true;
        let mut color = [1.0f32; 3];
        let mut brightness = 1.0f32;
        for (key, value) in options {
            match key.as_str() {
                "on" => on = value.as_bool().map_err(|_| "on is true or false")?,
                "color" => {
                    let c = value
                        .into_typed_array::<Dynamic>()
                        .map_err(|_| "color is [r, g, b]")?;
                    let c = c.iter().map(float).collect::<Fallible<Vec<f32>>>()?;
                    color = match c[..] {
                        [r, g, b] => [r, g, b],
                        _ => return fail("color is [r, g, b]"),
                    };
                }
                "brightness" => brightness = float(&value)?,
                other => {
                    return fail(format!(
                        "set_map_lights has no option `{other}` (on, color, brightness)"
                    ));
                }
            }
        }
        let scale = if on { brightness } else { 0.0 };
        push(Op::SetMapLights(ops::SetMapLights {
            position: vector(&at)?,
            radius: float(&radius)?,
            tint: color.map(|c| c * scale),
        }))
    }
    engine.register_fn("set_map_lights", set_map_lights);
    // The map's keyed movers (doors): #[id, key (-1 between keys), from, to,
    // moving, blocked, progress, keys, position, rest, params].
    engine.register_fn("movers", || {
        with_world(|world, _| {
            Ok(Dynamic::from_array(
                world
                    .movers()
                    .iter()
                    .map(|m| {
                        // Without the params, which one `mover(id)` gives:
                        // a script's values hold 4096 bytes together.
                        let mut m = m.clone();
                        m.params.clear();
                        movers::mover_map(&m)
                    })
                    .collect(),
            ))
        })
    });
    // One mover, with its params, or ().
    engine.register_fn("mover", |name: &str| {
        with_world(|world, _| {
            Ok(world
                .movers()
                .iter()
                .find(|m| m.id == name)
                .map_or(Dynamic::UNIT, movers::mover_map))
        })
    });
    // The ids of the movers touching a player's body (within `reach`).
    engine.register_fn("movers_near", |player: Dynamic, reach: Dynamic| {
        let player = id(&player)?;
        let reach = float(&reach)?;
        if !(0.0..=64.0).contains(&reach) {
            return fail("movers_near reaches 0 to 64 units");
        }
        with_world(|world, _| {
            Ok(Dynamic::from_array(
                world
                    .movers_near(player, reach)
                    .into_iter()
                    .map(Dynamic::from)
                    .collect(),
            ))
        })
    });
    // The shown movers a blast at a point reaches: #[#{ id, gap, x, y, z }]
    // with the nearest point of each, nearest first.
    engine.register_fn(
        "movers_within",
        |x: Dynamic, y: Dynamic, z: Dynamic, radius: Dynamic| {
            let at = [float(&x)?, float(&y)?, float(&z)?];
            let radius = float(&radius)?;
            if !(0.0..=64.0).contains(&radius) {
                return fail("movers_within reaches 0 to 64 units");
            }
            with_world(|world, _| {
                Ok(Dynamic::from_array(
                    world
                        .movers_within(at, radius)
                        .into_iter()
                        .map(|(id, gap, [px, py, pz])| {
                            map([
                                ("id", id.into()),
                                float_entry("gap", gap),
                                float_entry("x", px),
                                float_entry("y", py),
                                float_entry("z", pz),
                            ])
                        })
                        .collect(),
                ))
            })
        },
    );
    // How long a sound profile plays, in seconds, or () when its pack does
    // not say.
    engine.register_fn("sound_seconds", |profile: &str| {
        with_world(|world, _| {
            Ok(world
                .sound_seconds(profile)
                .map_or(Dynamic::UNIT, |s| Dynamic::from_float(f64::from(s))))
        })
    });
    engine.register_fn("map_region_at", |x: Dynamic, y: Dynamic, z: Dynamic| {
        let at = [float(&x)?, float(&y)?, float(&z)?];
        with_world(|world, _| {
            Ok(world
                .map_region_at(at)
                .as_ref()
                .map_or(Dynamic::UNIT, volumes::region_map))
        })
    });
    // The map's volumes holding a point, highest priority first.
    engine.register_fn("volumes_at", |x: Dynamic, y: Dynamic, z: Dynamic| {
        let at = [float(&x)?, float(&y)?, float(&z)?];
        with_world(|world, _| {
            Ok(Dynamic::from_array(
                world
                    .volumes_at(at)
                    .iter()
                    .map(volumes::volume_map)
                    .collect(),
            ))
        })
    });
    // The first of them, or ().
    engine.register_fn("volume_at", |x: Dynamic, y: Dynamic, z: Dynamic| {
        let at = [float(&x)?, float(&y)?, float(&z)?];
        with_world(|world, _| {
            Ok(world
                .volumes_at(at)
                .first()
                .map_or(Dynamic::UNIT, volumes::volume_map))
        })
    });
    // The ledge a player faces: a ledge_at(p, #{ reach, wall_reach, drop,
    // up, edge_half[, vertical, max_slope] }) map of its x, y, z, nx, nz,
    // height, slope and edge_a / edge_b, or ().
    engine.register_fn("ledge_at", |player: Dynamic, options: Map| {
        let player = id(&player)?;
        let probe = ledges::probe(&options)?;
        with_world(|world, i| {
            if i.rays >= crate::ops::MAX_RAYS_PER_CALL {
                return fail(format!(
                    "more than {} rays in one call",
                    crate::ops::MAX_RAYS_PER_CALL
                ));
            }
            i.rays += 1;
            Ok(world
                .ledge(player, &probe)
                .map_or(Dynamic::UNIT, |l| ledges::ledge_map(&l)))
        })
    });
    // Whether a box of half extents [hx, hy, hz] centred on a point touches
    // nothing fixed.
    engine.register_fn("fits", |half: Array, x: Dynamic, y: Dynamic, z: Dynamic| {
        let half = vector(&half)?;
        if half.iter().any(|h| !(0.0..=100.0).contains(h)) {
            return fail("a box's half extents are 0 to 100");
        }
        let at = [float(&x)?, float(&y)?, float(&z)?];
        with_world(|world, _| Ok(world.fits(half, at)))
    });
    // Send a mover to a key over a number of seconds, or hold it.
    engine.register_fn("mover_goto", |name: &str, key: i64, seconds: Dynamic| {
        let key = u8::try_from(key).map_err(|_| "a mover key is 0 to 15")?;
        push(Op::MoverGoto(ops::MoverGoto {
            id: name.to_owned(),
            key,
            seconds: float(&seconds)?,
        }))
    });
    engine.register_fn("mover_show", |name: &str, shown: bool| {
        push(Op::MoverShow(ops::MoverShow {
            id: name.to_owned(),
            shown,
        }))
    });
    engine.register_fn("mover_stop", |name: &str| {
        push(Op::MoverStop(ops::MoverStop {
            id: name.to_owned(),
        }))
    });
    // A uniform over the avatar's own colours: #{ torso: [r, g, b], ... }
    // per colour slot, or () for the player's own colours again.
    engine.register_fn("set_avatar_colors", |player: Dynamic, colors: Dynamic| {
        let mut out = BTreeMap::new();
        if !colors.is_unit() {
            let Some(colors) = colors.try_cast::<Map>() else {
                return fail("set_avatar_colors takes #{ slot: [r, g, b], ... } or ()");
            };
            for (slot, c) in colors {
                let c = c
                    .try_cast::<Array>()
                    .ok_or("a colour is [r, g, b] or [r, g, b, a]")?;
                let c = match c.as_slice() {
                    [r, g, b] => [float(r)?, float(g)?, float(b)?, 1.0],
                    [r, g, b, a] => [float(r)?, float(g)?, float(b)?, float(a)?],
                    _ => return fail("a colour is [r, g, b] or [r, g, b, a]"),
                };
                if !crate::ops::AVATAR_SLOTS.contains(&slot.as_str()) {
                    return fail(format!(
                        "`{slot}` is not an avatar colour slot ({})",
                        crate::ops::AVATAR_SLOTS.join(", ")
                    ));
                }
                out.insert(slot.to_string(), c);
            }
        }
        push(Op::SetAvatarColors(ops::SetAvatarColors {
            player: id(&player)?,
            colors: out,
        }))
    });
    // A uniform's parts over the avatar's own choices: #{ hat: "copHat",
    // pack: "none", face: "smiley", decal: "AAA-None" }, or () for the
    // player's own again.
    engine.register_fn("set_avatar_parts", |player: Dynamic, look: Dynamic| {
        let (mut parts, mut face, mut decal) = (BTreeMap::new(), None, None);
        if !look.is_unit() {
            let Some(look) = look.try_cast::<Map>() else {
                return fail(
                    "set_avatar_parts takes #{ slot: part, face: name, decal: name } or ()",
                );
            };
            for (slot, name) in look {
                let name = name
                    .into_string()
                    .map_err(|_| "a part, face or decal is its name")?;
                match slot.as_str() {
                    "face" => face = Some(name),
                    "decal" => decal = Some(name),
                    s if crate::ops::AVATAR_PARTS.contains(&s) => {
                        parts.insert(s.to_owned(), name);
                    }
                    s => {
                        return fail(format!(
                            "`{s}` is not an avatar part slot ({}), face or decal",
                            crate::ops::AVATAR_PARTS.join(", ")
                        ));
                    }
                }
            }
        }
        push(Op::SetAvatarParts(ops::SetAvatarParts {
            player: id(&player)?,
            parts,
            face,
            decal,
        }))
    });
    // One avatar material drawn unlit (full brightness regardless of light):
    // set_avatar_unlit(player, "face") — a bot's face glowing in the dark.
    engine.register_fn("set_avatar_unlit", |player: Dynamic, material: &str| {
        push(Op::SetAvatarUnlit(ops::SetAvatarUnlit {
            player: id(&player)?,
            material: material.to_owned(),
            enabled: true,
        }))
    });
    engine.register_fn(
        "set_avatar_unlit",
        |player: Dynamic, material: &str, enabled: bool| {
            push(Op::SetAvatarUnlit(ops::SetAvatarUnlit {
                player: id(&player)?,
                material: material.to_owned(),
                enabled,
            }))
        },
    );
    // A body's dress: #{ skins: #{ face: "face_3.png", shirt: "shirt_1.png" },
    // scale: 1.12 }, or () for the body's own again.
    engine.register_fn("set_body_dress", |player: Dynamic, look: Dynamic| {
        let mut dress = bri_content::avatar::Dress::default();
        if !look.is_unit() {
            let Some(look) = look.try_cast::<Map>() else {
                return fail(
                    "set_body_dress takes #{ skins: #{ material: file }, scale: n } or ()",
                );
            };
            for (key, value) in look {
                match key.as_str() {
                    "skins" => {
                        let Some(skins) = value.try_cast::<Map>() else {
                            return fail("skins is #{ material: image file }");
                        };
                        for (material, file) in skins {
                            let file = file
                                .into_string()
                                .map_err(|_| "a skin is the name of an image file")?;
                            dress.skins.insert(material.to_string(), file);
                        }
                    }
                    "scale" => {
                        dress.scale = value
                            .as_float()
                            .or_else(|_| value.as_int().map(|i| i as f64))
                            .map_err(|_| "scale is a number")?
                            as f32;
                    }
                    k => {
                        return fail(format!("`{k}` is not skins or scale"));
                    }
                }
            }
        }
        push(Op::SetBodyDress(ops::SetBodyDress {
            player: id(&player)?,
            dress,
        }))
    });
    // temp_look(player, look, seconds): for a while every colour slot
    // #{ color: [r, g, b, a] } or palette colour #{ paint: n } (and no
    // decal), a face #{ face: "name" },
    // worn parts at an opacity #{ alpha: #{ accent: 0.7 } }.
    engine.register_fn(
        "temp_look",
        |player: Dynamic, look: Map, seconds: Dynamic| {
            let mut out = TempLook::default();
            for (key, value) in look {
                match key.as_str() {
                    "color" => {
                        let c = value
                            .try_cast::<Array>()
                            .ok_or("color is [r, g, b] or [r, g, b, a]")?;
                        out.color = Some(match c.as_slice() {
                            [r, g, b] => [float(r)?, float(g)?, float(b)?, 1.0],
                            [r, g, b, a] => [float(r)?, float(g)?, float(b)?, float(a)?],
                            _ => return fail("color is [r, g, b] or [r, g, b, a]"),
                        });
                    }
                    "paint" => {
                        out.paint = Some(
                            value
                                .as_int()
                                .ok()
                                .and_then(|i| u8::try_from(i).ok())
                                .ok_or("paint is a palette index, 0 to 255")?,
                        )
                    }
                    "face" => out.face = Some(value.to_string()),
                    "alpha" => {
                        let slots = value
                            .try_cast::<Map>()
                            .ok_or("alpha is #{ slot: opacity }")?;
                        for (slot, a) in slots {
                            if !crate::ops::AVATAR_SLOTS.contains(&slot.as_str()) {
                                return fail(format!("`{slot}` is not an avatar colour slot"));
                            }
                            out.alpha.insert(slot.to_string(), float(&a)?);
                        }
                    }
                    other => {
                        return fail(format!(
                            "temp_look has no `{other}` (color, paint, face, alpha)"
                        ));
                    }
                }
            }
            push(Op::SetTempLook(ops::SetTempLook {
                player: id(&player)?,
                look: out,
                seconds: float(&seconds)?,
            }))
        },
    );
    engine.register_fn("set_environment", set_environment);
    engine.register_fn("reset_environment", || {
        push(Op::SetEnvironment(ops::SetEnvironment {
            changes: Box::default(),
            unset: bri_content::atmosphere::KEYS.map(String::from).to_vec(),
        }))
    });
    engine.register_fn("environment", || {
        with(|i| {
            let tick = i.snapshot.tick;
            Ok(environment_map(&i.snapshot.environment, tick))
        })
    });
    engine.register_fn("set_fov", |player: Dynamic, fov: Dynamic| {
        push(Op::SetFov(ops::SetFov {
            player: id(&player)?,
            fov: if fov.is_unit() {
                None
            } else {
                Some(float(&fov)?)
            },
        }))
    });
    engine.register_fn("set_prone", |player: Dynamic, prone: bool| {
        push(Op::SetProne(ops::SetProne {
            player: id(&player)?,
            prone,
        }))
    });
    engine.register_fn(
        "set_drive",
        |player: Dynamic,
         x: Dynamic,
         z: Dynamic,
         accel: Dynamic,
         max_speed: Dynamic,
         seconds: Dynamic| {
            push(Op::SetDrive(ops::SetDrive {
                player: id(&player)?,
                direction: [float(&x)?, float(&z)?],
                accel: float(&accel)?,
                max_speed: float(&max_speed)?,
                seconds: float(&seconds)?,
            }))
        },
    );
    // start_climb(p, ledge, #{ back_off, land_in, accel, speed, clear,
    // seconds, end }): carry a player up a ledge `ledge_at` found.
    engine.register_fn(
        "start_climb",
        |player: Dynamic, ledge: Map, options: Map| {
            let get = |m: &Map, key: &str| -> Fallible<f32> {
                match m.get(key) {
                    Some(v) => float(v),
                    None => fail(format!("start_climb needs `{key}`")),
                }
            };
            let mut values = [0.0_f32; 6];
            let mut end = None;
            for (key, value) in &options {
                match key.as_str() {
                    "back_off" => values[0] = float(value)?,
                    "land_in" => values[1] = float(value)?,
                    "accel" => values[2] = float(value)?,
                    "speed" => values[3] = float(value)?,
                    "clear" => values[4] = float(value)?,
                    "seconds" => values[5] = float(value)?,
                    "end" => {
                        end = Some(
                            value
                                .clone()
                                .into_string()
                                .map_err(|_| "end is \"stand\", \"crouch\", \"prone\" or \"keep\"")?,
                        )
                    }
                    other => {
                        return fail(format!(
                            "start_climb has no option `{other}` (back_off, land_in, accel, speed, clear, seconds, end)"
                        ));
                    }
                }
            }
            for key in ["back_off", "land_in", "accel", "speed", "clear", "seconds"] {
                if !options.contains_key(key) {
                    return fail(format!("start_climb needs `{key}`"));
                }
            }
            push(Op::StartClimb(ops::StartClimb {
                player: id(&player)?,
                point: [get(&ledge, "x")?, get(&ledge, "y")?, get(&ledge, "z")?],
                normal: [get(&ledge, "nx")?, get(&ledge, "nz")?],
                back_off: values[0],
                land_in: values[1],
                accel: values[2],
                speed: values[3],
                clear: values[4],
                seconds: values[5],
                end: end.ok_or("start_climb needs `end`")?,
            }))
        },
    );
    // start_hang(p, ledge, #{ back_off, land_in, speed, slide, clear,
    // seconds, step_rise, step_time, step_rest, step_time_down, end[,
    // camera] }): hold a player to a ledge's edge for the move keys to
    // run — W and S stepping it up and down the wall, A and D sliding it
    // along the edge at `slide`; `camera` (0 for none) hands them the
    // climb camera orbiting their own body.
    engine.register_fn(
        "start_hang",
        |player: Dynamic, ledge: Map, options: Map| {
            let get = |m: &Map, key: &str| -> Fallible<f32> {
                match m.get(key) {
                    Some(v) => float(v),
                    None => fail(format!("start_hang needs `{key}`")),
                }
            };
            let mut values = [0.0_f32; 10];
            let mut camera = 0.0_f32;
            let mut end = None;
            for (key, value) in &options {
                match key.as_str() {
                    "back_off" => values[0] = float(value)?,
                    "land_in" => values[1] = float(value)?,
                    "speed" => values[2] = float(value)?,
                    "clear" => values[3] = float(value)?,
                    "seconds" => values[4] = float(value)?,
                    "step_rise" => values[5] = float(value)?,
                    "step_time" => values[6] = float(value)?,
                    "step_rest" => values[7] = float(value)?,
                    "step_time_down" => values[8] = float(value)?,
                    "slide" => values[9] = float(value)?,
                    "camera" => camera = float(value)?,
                    "end" => {
                        end = Some(
                            value
                                .clone()
                                .into_string()
                                .map_err(|_| "end is \"stand\", \"crouch\", \"prone\" or \"keep\"")?,
                        )
                    }
                    other => {
                        return fail(format!(
                            "start_hang has no option `{other}` (back_off, land_in, speed, slide, clear, seconds, step_rise, step_time, step_rest, step_time_down, end, camera)"
                        ));
                    }
                }
            }
            for key in [
                "back_off",
                "land_in",
                "speed",
                "slide",
                "clear",
                "seconds",
                "step_rise",
                "step_time",
                "step_rest",
                "step_time_down",
            ] {
                if !options.contains_key(key) {
                    return fail(format!("start_hang needs `{key}`"));
                }
            }
            push(Op::StartHang(ops::StartHang {
                player: id(&player)?,
                point: [get(&ledge, "x")?, get(&ledge, "y")?, get(&ledge, "z")?],
                normal: [get(&ledge, "nx")?, get(&ledge, "nz")?],
                back_off: values[0],
                land_in: values[1],
                speed: values[2],
                clear: values[3],
                seconds: values[4],
                step_rise: values[5],
                step_time: values[6],
                step_rest: values[7],
                step_time_down: values[8],
                slide: values[9],
                end: end.ok_or("start_hang needs `end`")?,
                camera,
            }))
        },
    );
    engine.register_fn("set_lean", |player: Dynamic, lean: Dynamic| {
        push(Op::SetLean(ops::SetLean {
            player: id(&player)?,
            lean: float(&lean)?,
        }))
    });
    engine.register_fn("set_speed_scale", |player: Dynamic, scale: Dynamic| {
        push(Op::SetSpeedScale(ops::SetSpeedScale {
            player: id(&player)?,
            scale: float(&scale)?,
        }))
    });
    engine.register_fn("set_crouched", |player: Dynamic, crouched: bool| {
        push(Op::SetCrouched(ops::SetCrouched {
            player: id(&player)?,
            crouched,
        }))
    });
    engine.register_fn("set_can_jump", |player: Dynamic, can: bool| {
        push(Op::SetCanJump(ops::SetCanJump {
            player: id(&player)?,
            can,
        }))
    });
    engine.register_fn("set_walking", |player: Dynamic, walking: bool| {
        push(Op::SetWalking(ops::SetWalking {
            player: id(&player)?,
            walking,
        }))
    });
    engine.register_fn(
        "set_speed_modifier",
        |player: Dynamic, key: &str, scale: Dynamic| {
            push(Op::SetSpeedModifier(ops::SetSpeedModifier {
                player: id(&player)?,
                key: key.into(),
                scale: float(&scale)?,
            }))
        },
    );
    // `scale_velocity(p, horizontal, vertical)` ([`ops::ScaleVelocity`]).
    engine.register_fn(
        "scale_velocity",
        |player: Dynamic, horizontal: Dynamic, vertical: Dynamic| {
            push(Op::ScaleVelocity(ops::ScaleVelocity {
                player: id(&player)?,
                horizontal: float(&horizontal)?,
                vertical: float(&vertical)?,
            }))
        },
    );
    engine.register_fn(
        "give_ammo",
        |player: Dynamic, ammo: &str, rounds: Dynamic| {
            push(Op::GiveAmmo(ops::GiveAmmo {
                player: id(&player)?,
                ammo: ammo.into(),
                rounds: id(&rounds)?,
            }))
        },
    );
    engine.register_fn(
        "set_reserve",
        |player: Dynamic, ammo: &str, rounds: Dynamic| {
            push(Op::SetReserve(ops::SetReserve {
                player: id(&player)?,
                ammo: ammo.into(),
                rounds: if rounds.is_unit() {
                    None
                } else {
                    Some(id(&rounds)?)
                },
            }))
        },
    );
    engine.register_fn(
        "set_rounds",
        |player: Dynamic, item: &str, rounds: Dynamic| {
            push(Op::SetRounds(ops::SetRounds {
                player: id(&player)?,
                item: item.into(),
                rounds: id(&rounds)?,
            }))
        },
    );
    engine.register_fn("reload", |player: Dynamic| {
        push(Op::Reload(ops::Reload {
            player: id(&player)?,
        }))
    });
    engine.register_fn("set_image_state", |player: Dynamic, state: &str| {
        push(Op::SetImageState(ops::SetImageState {
            player: id(&player)?,
            state: state.into(),
        }))
    });
    // Pick a world item up as walking onto it would.
    engine.register_fn("pick_up", |player: Dynamic, drop: Dynamic| {
        push(Op::PickUp(ops::PickUp {
            player: id(&player)?,
            drop: u64::try_from(drop.as_int().map_err(|_| "a drop is a number")?)
                .map_err(|_| "a drop is not negative")?,
        }))
    });
    // Take the tool in a slot out, or () to put tools away.
    engine.register_fn("select_tool", |player: Dynamic, slot: Dynamic| {
        let slot = if slot.is_unit() {
            None
        } else {
            Some(
                u8::try_from(slot.as_int().map_err(|_| "a slot is a number")?)
                    .map_err(|_| "a slot is 0 to 15")?,
            )
        };
        push(Op::SelectTool(ops::SelectTool {
            player: id(&player)?,
            slot,
        }))
    });
    engine.register_fn("quick_use", |player: Dynamic, item: &str| {
        push(Op::QuickUse(ops::QuickUse {
            player: id(&player)?,
            item: item.into(),
        }))
    });
    engine.register_fn("set_image_ammo", |player: Dynamic, ammo: bool| {
        push(Op::SetImageAmmo(ops::SetImageAmmo {
            player: id(&player)?,
            ammo,
        }))
    });
    engine.register_fn("set_image_loaded", |player: Dynamic, loaded: bool| {
        push(Op::SetImageLoaded(ops::SetImageLoaded {
            player: id(&player)?,
            loaded,
        }))
    });
    engine.register_fn("set_aim_scale", |player: Dynamic, scale: Dynamic| {
        push(Op::SetAimScale(ops::SetAimScale {
            player: id(&player)?,
            scale: number(&scale)? as f32,
        }))
    });
    engine.register_fn(
        "kick_view",
        |player: Dynamic, pitch: Dynamic, yaw: Dynamic| {
            push(Op::KickView(ops::KickView {
                player: id(&player)?,
                pitch: number(&pitch)? as f32,
                yaw: number(&yaw)? as f32,
            }))
        },
    );
    // Draw a player's view toward a world point, capped so they can resist;
    // no point clears the pull and leaves their look where it is. While
    // active, `grip` (0.25 to 1) makes their aim heavy — looking away is a
    // struggle but never impossible — and `fov_delta` (-30 to +10 degrees)
    // dollies the camera in or out; both are temporary, restored by the
    // clear with the pull.
    engine.register_fn("steer_view", |player: Dynamic| {
        push(Op::SteerView(ops::SteerView {
            player: id(&player)?,
            seconds: 1.0,
            at: None,
            rate: 0.0,
            grip: 1.0,
            fov_delta: 0.0,
        }))
    });
    engine.register_fn(
        "steer_view",
        |player: Dynamic, at: Dynamic, rate: Dynamic| {
            let Some(arr) = at.try_cast::<Array>() else {
                return fail("a point to look at is [x, y, z]");
            };
            push(Op::SteerView(ops::SteerView {
                player: id(&player)?,
                seconds: 1.0,
                at: Some(vector(&arr)?),
                rate: number(&rate)? as f32,
                grip: 1.0,
                fov_delta: 0.0,
            }))
        },
    );
    engine.register_fn(
        "steer_view",
        |player: Dynamic, at: Dynamic, rate: Dynamic, grip: Dynamic, fov_delta: Dynamic| {
            let Some(arr) = at.try_cast::<Array>() else {
                return fail("a point to look at is [x, y, z]");
            };
            push(Op::SteerView(ops::SteerView {
                player: id(&player)?,
                seconds: 1.0,
                at: Some(vector(&arr)?),
                rate: number(&rate)? as f32,
                grip: number(&grip)? as f32,
                fov_delta: number(&fov_delta)? as f32,
            }))
        },
    );
    engine.register_fn(
        "steer_view",
        |player: Dynamic,
         at: Dynamic,
         rate: Dynamic,
         grip: Dynamic,
         fov_delta: Dynamic,
         seconds: Dynamic| {
            let arr = at
                .try_cast::<Array>()
                .ok_or_else(|| Box::<EvalAltResult>::from("a point to look at is [x, y, z]"))?;
            push(Op::SteerView(ops::SteerView {
                player: id(&player)?,
                at: Some(vector(&arr)?),
                rate: number(&rate)? as f32,
                grip: number(&grip)? as f32,
                fov_delta: number(&fov_delta)? as f32,
                seconds: number(&seconds)? as f32,
            }))
        },
    );
    engine.register_fn("unmount_image", |player: Dynamic| {
        push(Op::UnmountImage(ops::UnmountImage {
            player: id(&player)?,
        }))
    });
    engine.register_fn("set_scale", |player: Dynamic, scale: Dynamic| {
        push(Op::SetScale(ops::SetScale {
            player: id(&player)?,
            scale: float(&scale)?,
        }))
    });
    engine.register_fn(
        "set_look_limits",
        |player: Dynamic, up: Dynamic, down: Dynamic| {
            push(Op::SetLookLimits(ops::SetLookLimits {
                player: id(&player)?,
                limits: Some([float(&down)?, float(&up)?]),
            }))
        },
    );
    // How long `player` waits to respawn, in ms, or () for their
    // mini-game's time.
    engine.register_fn("set_respawn_time", |player: Dynamic, ms: Dynamic| {
        let ms = if ms.is_unit() {
            None
        } else {
            Some(
                ms.as_int()
                    .ok()
                    .and_then(|ms| u32::try_from(ms).ok())
                    .filter(|ms| *ms <= crate::ops::MAX_RESPAWN_MS)
                    .ok_or("a respawn time is 0 to 999999 ms, or ()")?,
            )
        };
        push(Op::SetRespawnTime(ops::SetRespawnTime {
            player: id(&player)?,
            ms,
        }))
    });
    engine.register_fn("hold_respawn", |player: Dynamic, held: bool| {
        push(Op::HoldRespawn(ops::HoldRespawn {
            player: id(&player)?,
            held,
        }))
    });
    // A rule's `watch`: the frozen orbit camera (`orbit_camera` below)
    // around `target` at the corpse camera's distance, which the wheel
    // does not zoom; `watch(p, ())` hands back any rules camera.
    engine.register_fn("watch", |player: Dynamic, target: Dynamic| {
        let at = crate::ops::WATCH_DISTANCE;
        push(Op::OrbitCamera(ops::OrbitCamera {
            player: id(&player)?,
            body: crate::ops::OrbitBody::Frozen,
            orbit: Some(crate::ops::Orbit {
                target: id(&target)?,
                min: at,
                max: at,
                distance: at,
            }),
        }))
    });
    engine.register_fn("watch", |player: Dynamic, _: ()| {
        push(Op::OrbitCamera(ops::OrbitCamera {
            player: id(&player)?,
            body: crate::ops::OrbitBody::Frozen,
            orbit: None,
        }))
    });
    // A camera path (`PathCamera`): `knots` is an array of
    // `#{ at: [x, y, z], yaw, pitch, speed, type, path, jump }`, `type`
    // "normal", "kink" or "position", `path` "spline" or "linear".
    engine.register_fn("follow_path", |player: Dynamic, knots: Array| {
        push(Op::FollowPath(ops::FollowPath {
            player: id(&player)?,
            knots: Some(knots.iter().map(path_knot).collect::<Fallible<_>>()?),
        }))
    });
    // `view_shake(p, direction, min, max, rate)`, radians: the aim kicked
    // out along `direction` to `max`, back to `min` ([`ops::ViewShake`]).
    engine.register_fn(
        "view_shake",
        |player: Dynamic, direction: Dynamic, min: Dynamic, max: Dynamic, rate: Dynamic| {
            push(Op::ViewShake(ops::ViewShake {
                player: id(&player)?,
                direction: float(&direction)?,
                min: float(&min)?,
                max: float(&max)?,
                rate: float(&rate)?,
            }))
        },
    );
    // `camera_shake(p, translation, rotation, seconds, hold)`: the player's view
    // alone shaken ([`ops::CameraShake`]); the aim is not touched.
    engine.register_fn(
        "camera_shake",
        |player: Dynamic,
         translation: Dynamic,
         rotation: Dynamic,
         seconds: Dynamic,
         hold: Dynamic| {
            push(Op::CameraShake(ops::CameraShake {
                player: id(&player)?,
                translation: float(&translation)?,
                rotation: float(&rotation)?,
                seconds: float(&seconds)?,
                hold: float(&hold)?,
            }))
        },
    );
    engine.register_fn("follow_path", |player: Dynamic, _: ()| {
        push(Op::FollowPath(ops::FollowPath {
            player: id(&player)?,
            knots: None,
        }))
    });
    // A spectator's free camera from where their camera is, and an orbit
    // `distance` units out around a point; `watch(p, ())` ends either.
    engine.register_fn("free_camera", |player: Dynamic| {
        push(Op::Camera(ops::Camera {
            player: id(&player)?,
            camera: crate::ops::CameraOp::Free,
        }))
    });
    engine.register_fn(
        "orbit_point",
        |player: Dynamic, at: Array, distance: Dynamic| {
            push(Op::Camera(ops::Camera {
                player: id(&player)?,
                camera: crate::ops::CameraOp::Point {
                    at: vector(&at)?,
                    distance: float(&distance)?,
                },
            }))
        },
    );
    // An orbit `distance` units out around an object (`"vehicle:12"`)
    // that follows it as it moves; `watch(p, ())` ends it.
    engine.register_fn(
        "orbit_object",
        |player: Dynamic, object: &str, distance: Dynamic| {
            let Some(object) = crate::ops::ObjectRef::parse(object) else {
                return fail(format!("\"{object}\" is not an object"));
            };
            push(Op::Camera(ops::Camera {
                player: id(&player)?,
                camera: crate::ops::CameraOp::Object {
                    object,
                    distance: float(&distance)?,
                },
            }))
        },
    );
    engine.register_fn("set_look_limits", |player: Dynamic, _: ()| {
        push(Op::SetLookLimits(ops::SetLookLimits {
            player: id(&player)?,
            limits: None,
        }))
    });
    /// `"acts"` (the default) or `"frozen"`: see [`crate::ops::OrbitBody`].
    fn orbit_body(body: &str) -> Fallible<crate::ops::OrbitBody> {
        match body {
            "acts" => Ok(crate::ops::OrbitBody::Acts),
            "frozen" => Ok(crate::ops::OrbitBody::Frozen),
            _ => fail(format!(
                "an orbit camera's body \"acts\" or is \"frozen\", not \"{body}\""
            )),
        }
    }
    fn orbit_camera(
        player: Dynamic,
        target: Dynamic,
        min: Dynamic,
        max: Dynamic,
        distance: Dynamic,
        body: crate::ops::OrbitBody,
    ) -> Fallible<INT> {
        let range = crate::ops::ORBIT_DISTANCE;
        let units = |v: &Dynamic| -> Fallible<u8> {
            let v = float(v)?;
            if !(f32::from(*range.start())..=f32::from(*range.end())).contains(&v) {
                return fail(format!(
                    "an orbit camera sits {} to {} units out",
                    range.start(),
                    range.end()
                ));
            }
            Ok(v.round() as u8)
        };
        let orbit = crate::ops::Orbit {
            target: id(&target)?,
            min: units(&min)?,
            max: units(&max)?,
            distance: units(&distance)?,
        };
        if !orbit.valid() {
            return fail("an orbit camera starts between its nearest and farthest");
        }
        push(Op::OrbitCamera(ops::OrbitCamera {
            player: id(&player)?,
            body,
            orbit: Some(orbit),
        }))
    }
    // `orbit_camera(p, target[, nearest, farthest], distance[, body])`,
    // `body` "acts" (the default: the click still reaches `on_activate`)
    // or "frozen" (`watch`'s: keys go to `on_observer`);
    // `orbit_camera(p, ()[, body])` ends that kind.
    engine.register_fn(
        "orbit_camera",
        |player: Dynamic, target: Dynamic, distance: Dynamic| {
            let body = crate::ops::OrbitBody::Acts;
            orbit_camera(
                player,
                target,
                distance.clone(),
                distance.clone(),
                distance,
                body,
            )
        },
    );
    engine.register_fn(
        "orbit_camera",
        |player: Dynamic, target: Dynamic, min: Dynamic, max: Dynamic, distance: Dynamic| {
            let body = crate::ops::OrbitBody::Acts;
            orbit_camera(player, target, min, max, distance, body)
        },
    );
    engine.register_fn(
        "orbit_camera",
        |player: Dynamic,
         target: Dynamic,
         min: Dynamic,
         max: Dynamic,
         distance: Dynamic,
         body: rhai::ImmutableString| {
            orbit_camera(player, target, min, max, distance, orbit_body(&body)?)
        },
    );
    engine.register_fn("orbit_camera", |player: Dynamic, _: ()| {
        push(Op::OrbitCamera(ops::OrbitCamera {
            player: id(&player)?,
            body: crate::ops::OrbitBody::Acts,
            orbit: None,
        }))
    });
    engine.register_fn(
        "orbit_camera",
        |player: Dynamic, _: (), body: rhai::ImmutableString| {
            push(Op::OrbitCamera(ops::OrbitCamera {
                player: id(&player)?,
                body: orbit_body(&body)?,
                orbit: None,
            }))
        },
    );
    // `lock_camera(player, [x, y, z], [x, y, z])`: fix the player's camera at
    // the first point looking at the second (V21 Event_Camera_Control);
    // `lock_camera(player)` hands it back to their body.
    engine.register_fn(
        "lock_camera",
        |player: Dynamic, at: Array, look_at: Array| {
            push(Op::LockedCamera(ops::LockedCamera {
                player: id(&player)?,
                view: Some(ops::LockedView {
                    at: vector(&at)?,
                    look_at: vector(&look_at)?,
                }),
            }))
        },
    );
    engine.register_fn("lock_camera", |player: Dynamic| {
        push(Op::LockedCamera(ops::LockedCamera {
            player: id(&player)?,
            view: None,
        }))
    });
    engine.register_fn("mount_image", |player: Dynamic, image: Dynamic| {
        push(Op::MountImage(ops::MountImage {
            player: id(&player)?,
            image: image_or_none(image)?,
        }))
    });
    // `%player.emote(%image, %skipSpam)`: the image on their body in the
    // emote slot; `()` takes it off.
    engine.register_fn("emote", |player: Dynamic, image: Dynamic| {
        push(Op::Emote(ops::Emote {
            player: id(&player)?,
            image: image_or_none(image)?,
            skip_spam: false,
        }))
    });
    engine.register_fn(
        "emote",
        |player: Dynamic, image: Dynamic, skip_spam: bool| {
            push(Op::Emote(ops::Emote {
                player: id(&player)?,
                image: image_or_none(image)?,
                skip_spam,
            }))
        },
    );
}

fn image_or_none(image: Dynamic) -> Fallible<Option<String>> {
    if image.is_unit() {
        return Ok(None);
    }
    Ok(Some(image.into_string().map_err(
        |_| "an image is a string like \"pkg:image/scope\", or ()",
    )?))
}

fn fire_op(
    projectile: &str,
    at: [Dynamic; 3],
    velocity: [Dynamic; 3],
    by: Dynamic,
    age: Dynamic,
) -> Fallible<INT> {
    let [x, y, z] = at;
    let [vx, vy, vz] = velocity;
    push(Op::Fire(ops::Fire {
        projectile: projectile.into(),
        position: [float(&x)?, float(&y)?, float(&z)?],
        velocity: [float(&vx)?, float(&vy)?, float(&vz)?],
        by: credit(&by)?,
        age: u32::try_from(id(&age)?).or_else(|_| fail("an age is 0 or more ticks"))?,
    }))
}
fn push_op(target: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic, by: Dynamic) -> Fallible<INT> {
    push_hop_op(target, x, y, z, by, Dynamic::UNIT)
}
fn push_hop_op(
    target: Dynamic,
    x: Dynamic,
    y: Dynamic,
    z: Dynamic,
    by: Dynamic,
    jump: Dynamic,
) -> Fallible<INT> {
    let jump = if jump.is_unit() {
        false
    } else {
        jump.as_bool().map_err(|_| "jump is true or false")?
    };
    push(Op::Push(ops::Push {
        target: object_ref(&target)?,
        velocity: [float(&x)?, float(&y)?, float(&z)?],
        by: credit(&by)?,
        jump,
    }))
}
fn tumble_op(player: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic, by: Dynamic) -> Fallible<INT> {
    tumble_for(player, x, y, z, by, Dynamic::UNIT)
}
fn tumble_for(
    player: Dynamic,
    x: Dynamic,
    y: Dynamic,
    z: Dynamic,
    by: Dynamic,
    seconds: Dynamic,
) -> Fallible<INT> {
    let player = match object_ref(&player) {
        Ok(ObjectRef::Player(p)) => p,
        Ok(other) => return fail(format!("only players tumble, not {other}")),
        Err(_) => id(&player)?,
    };
    push(Op::Tumble(ops::Tumble {
        player,
        velocity: [float(&x)?, float(&y)?, float(&z)?],
        by: credit(&by)?,
        seconds: if seconds.is_unit() {
            None
        } else {
            Some(float(&seconds)?)
        },
    }))
}

fn tether_op(player: Dynamic, anchor: Array, length: Dynamic, options: rhai::Map) -> Fallible<INT> {
    for key in options.keys() {
        if !matches!(
            key.as_str(),
            "brick" | "object" | "reel" | "swing" | "keys" | "straight"
        ) {
            return fail(format!(
                "tether has no option `{key}` (brick, object, reel, swing, keys, straight)"
            ));
        }
    }
    let a = anchor.iter().map(float).collect::<Fallible<Vec<f32>>>()?;
    let [x, y, z] = a[..] else {
        return fail("tether's anchor is [x, y, z]");
    };
    let option = |key: &str| options.get(key).filter(|v| !v.is_unit());
    let brick = match option("brick") {
        None => None,
        Some(b) => Some(id(b)?),
    };
    let object = option("object").map(object_ref).transpose()?;
    let keys = match option("keys") {
        None => None,
        Some(k) => {
            let Some(k) = k.clone().try_cast::<Array>() else {
                return fail("tether's keys are [shortest, longest]");
            };
            let k = k.iter().map(float).collect::<Fallible<Vec<f32>>>()?;
            let [short, long] = k[..] else {
                return fail("tether's keys are [shortest, longest]");
            };
            Some([short, long])
        }
    };
    push(Op::Tether(ops::Tether {
        player: id(&player)?,
        anchor: [x, y, z],
        length: if length.is_unit() {
            None
        } else {
            Some(float(&length)?)
        },
        brick,
        reel: option("reel").map(float).transpose()?,
        swing: option("swing").map(float).transpose()?,
        object,
        keys,
        straight: match option("straight").map(Dynamic::as_bool) {
            None => false,
            Some(Ok(straight)) => straight,
            Some(Err(_)) => return fail("tether's straight is true or false"),
        },
    }))
}

/// Whether `source` compiles as a package script, with the line of the
/// first problem: for tools that write scripts (an Add-On port's rules)
/// to refuse one the game would not load.
pub fn check_syntax(source: &str) -> Result<(), String> {
    sandbox()
        .compile(source)
        .map(drop)
        .map_err(|e| match e.1.line() {
            Some(line) => format!("line {line}: {}", e.0),
            None => e.0.to_string(),
        })
}

/// `\cN` colour escapes as the codes the game's text draws in colour
/// (U+E000 + N; `r`, `p` and `o`, reset, push and pop, after the ten).
pub fn torque_colors(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'c') {
            let mut ahead = chars.clone();
            ahead.next();
            let code = match ahead.next() {
                Some(d @ '0'..='9') => Some(d as u32 - '0' as u32),
                Some('r') => Some(10),
                Some('p') => Some(11),
                Some('o') => Some(12),
                _ => None,
            };
            if let Some(code) = code.and_then(|n| char::from_u32(0xE000 + n)) {
                out.push(code);
                chars = ahead;
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn sandbox() -> Engine {
    use rhai::packages::{
        BasicArrayPackage, BasicMapPackage, BasicMathPackage, BasicStringPackage, CorePackage,
        LogicPackage, MoreStringPackage, Package,
    };
    let mut engine = Engine::new_raw();
    CorePackage::new().register_into_engine(&mut engine);
    LogicPackage::new().register_into_engine(&mut engine);
    BasicMathPackage::new().register_into_engine(&mut engine);
    BasicArrayPackage::new().register_into_engine(&mut engine);
    BasicMapPackage::new().register_into_engine(&mut engine);
    BasicStringPackage::new().register_into_engine(&mut engine);
    MoreStringPackage::new().register_into_engine(&mut engine);
    math::register(&mut engine);
    engine.disable_symbol("eval");
    // TorqueScript's colour escapes: `\c0`..`\c9`, `\cr`, `\cp` and `\co`
    // in a string literal are the codes chat and prints colour by, as
    // v20's scripts wrote them. Only literals: text a player typed or
    // named stays as it is. (Rhai marks the token hook volatile, not
    // deprecated; the lockfile pins the version.)
    #[allow(deprecated)]
    engine.on_parse_token(|token, _, _| {
        use rhai::Token;
        match token {
            Token::StringConstant(s) if s.contains("\\c") => {
                Token::StringConstant(Box::new(torque_colors(&s).into()))
            }
            Token::InterpolatedString(s) if s.contains("\\c") => {
                Token::InterpolatedString(Box::new(torque_colors(&s).into()))
            }
            token => token,
        }
    });
    engine.set_max_call_levels(32);
    engine.set_max_expr_depths(64, 32);
    engine.set_max_string_size(MAX_SCRIPT_TEXT);
    view::register(&mut engine);
    // `for key in map`: a map's keys one at a time, so a script walks a
    // map of any size without `keys()` gathering all its text into one
    // value (the text limit counts a whole array's strings together).
    let mut maps = rhai::Module::new();
    maps.set_iter(std::any::TypeId::of::<Map>(), |map: Dynamic| {
        let keys: Vec<Dynamic> = map
            .try_cast::<Map>()
            .map(|m| {
                m.into_keys()
                    .map(|k| Dynamic::from(rhai::ImmutableString::from(k.as_str())))
                    .collect()
            })
            .unwrap_or_default();
        Box::new(keys.into_iter())
    });
    engine.register_global_module(maps.into());
    engine.set_max_array_size(65_536);
    engine.set_max_map_size(65_536);
    engine.set_max_variables(256);
    // A whole game mode's rules (Slayer's) define a few hundred.
    engine.set_max_functions(512);
    engine.on_print(|text| {
        CURRENT.with(|c| {
            if let Some(i) = c.borrow_mut().as_mut()
                && i.output.len() < MAX_OUTPUT_LINES
            {
                i.output.push(text.chars().take(256).collect());
            }
        })
    });
    engine.on_debug(|_, _, _| {});
    // Each call's budget is enforced here, so `call` needs no `&mut`: the
    // engine may run while the world it asks is borrowed.
    engine.set_max_operations(Budget::Tick.operations().max(Budget::Generate.operations()) + 1);
    engine.on_progress(|operations| {
        // A call into another Add-On's exports evaluates on its own and
        // counts from 0: the offset carries what the chain used before it.
        let operations = operations + OFFSET.with(std::cell::Cell::get);
        OPERATIONS.with(|o| o.set(operations));
        (operations > LIMIT.with(std::cell::Cell::get)).then_some(Dynamic::UNIT)
    });
    register_api(&mut engine);
    interop::register(&mut engine);
    engine
}

thread_local! {
    /// Operations the running call has used so far.
    static OPERATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Operations the running evaluation's call chain used before it began.
    static OFFSET: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Compiled scripts for every package with behaviour.
pub struct Runtime {
    engine: Engine,
    scripts: BTreeMap<String, Arc<AST>>,
    /// Script file per package, for diagnostics.
    sources: BTreeMap<String, String>,
    /// What each package exports and sends, and whose exports it may call.
    interop: BTreeMap<String, interop::Interop>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            engine: sandbox(),
            scripts: BTreeMap::new(),
            sources: BTreeMap::new(),
            interop: BTreeMap::new(),
        }
    }
}
impl Runtime {
    /// Compile each package's script and check that the functions its
    /// content names exist with the right arity.
    pub fn compile(set: &crate::Catalog) -> Result<Self, Vec<Diagnostic>> {
        let mut runtime = Self::default();
        let mut problems = Vec::new();
        for (id, package) in &set.packages {
            let Some(behaviour) = &package.behaviour else {
                continue;
            };
            let sources = package.script_sources();
            if sources.is_empty() {
                continue;
            }
            // Each file compiles on its own, so a problem names its file and
            // line; the files then load as one script.
            let mut combined: Option<AST> = None;
            let mut defined: BTreeMap<(String, usize), &str> = BTreeMap::new();
            for (file, source) in sources {
                let part = match runtime.engine.compile(source) {
                    Ok(ast) => ast,
                    Err(e) => {
                        let at = match e.1.line() {
                            Some(line) => format!("{}:{line}", location(id, file)),
                            None => location(id, file),
                        };
                        problems.push(Diagnostic::error("script.syntax", e.0.to_string()).at(at));
                        continue;
                    }
                };
                if !part.statements().is_empty() {
                    problems.push(
                        Diagnostic::error("script.top_level", "scripts may only define functions")
                            .at(location(id, file))
                            .hint("move top-level statements into a function; keep constants in behaviour state"),
                    );
                }
                for f in part.iter_functions() {
                    if let Some(first) = defined.insert((f.name.to_string(), f.params.len()), file)
                    {
                        problems.push(
                            Diagnostic::error(
                                "script.duplicate_function",
                                format!(
                                    "`fn {}` with {} parameter(s) is defined in both {first} and {file}",
                                    f.name,
                                    f.params.len()
                                ),
                            )
                            .at(location(id, file)),
                        );
                    }
                }
                combined = Some(match combined {
                    Some(whole) => whole.merge(&part),
                    None => part,
                });
            }
            let Some(ast) = combined else {
                continue;
            };
            let has = |name: &str, arity: usize| {
                ast.iter_functions()
                    .any(|f| f.name == name && f.params.len() == arity)
            };
            if behaviour.on_voice && !package.manifest.capabilities.iter().any(|c| c == "voice") {
                problems.push(
                    Diagnostic::error("voice.capability", "on_voice requires the voice capability")
                        .at(id.clone()),
                );
            }
            let mut need = |name: String, arity: usize, why: &str| {
                if !has(&name, arity) {
                    problems.push(
                        Diagnostic::error(
                            "script.missing_function",
                            format!("{why} needs `fn {name}` with {arity} parameter(s)"),
                        )
                        .at(location(id, &behaviour.script)),
                    );
                }
            };
            for c in &behaviour.commands {
                need(
                    format!("cmd_{}", c.name),
                    1 + c.args.len(),
                    &format!("command `{}`", c.name),
                );
            }
            if behaviour.on_join {
                need("on_join".into(), 1, "on_join");
            }
            if behaviour.on_loadout {
                need("on_loadout".into(), 1, "on_loadout");
            }
            if behaviour.on_death {
                need("on_death".into(), 2, "on_death");
            }
            if behaviour.on_spawn {
                need("on_spawn".into(), 1, "on_spawn");
            }
            if behaviour.on_leave {
                need("on_leave".into(), 1, "on_leave");
            }
            if behaviour.on_path_node {
                need("on_path_node".into(), 2, "on_path_node");
            }
            if behaviour.on_observer {
                need("on_observer".into(), 2, "on_observer");
            }
            if behaviour.on_damage {
                need("on_damage".into(), 4, "on_damage");
            }
            if behaviour.on_entity_damage {
                need("on_entity_damage".into(), 4, "on_entity_damage");
            }
            if behaviour.on_vehicle_damage {
                need("on_vehicle_damage".into(), 4, "on_vehicle_damage");
            }
            if behaviour.on_entity_death {
                need("on_entity_death".into(), 3, "on_entity_death");
            }
            if behaviour.on_pickup {
                need("on_pickup".into(), 3, "on_pickup");
            }
            if behaviour.bot_objectives {
                need("bot_objectives".into(), 1, "bot_objectives");
            }
            if behaviour.on_drop {
                need("on_drop".into(), 3, "on_drop");
            }
            if behaviour.on_collected {
                need("on_collected".into(), 3, "on_collected");
            }
            if behaviour.on_projectile_hit {
                need("on_projectile_hit".into(), 1, "on_projectile_hit");
            }
            if behaviour.on_explosion {
                need("on_explosion".into(), 1, "on_explosion");
            }
            if behaviour.on_minigame {
                need("on_minigame".into(), 1, "on_minigame");
            }
            if behaviour.on_pick_spawn {
                need("on_pick_spawn".into(), 1, "on_pick_spawn");
            }
            if !behaviour.zones.is_empty() {
                need("on_zone".into(), 3, "zones");
            }
            if behaviour.zones.iter().any(|z| z.objects) {
                need("on_zone_object".into(), 3, "zones with objects");
            }
            if !behaviour.brick_outputs.is_empty() {
                need("on_brick_output".into(), 4, "brick_outputs");
            }
            let follows = behaviour.brick_inputs.iter().any(|i| i.follows.is_some());
            if follows {
                need(
                    "on_brick_input".into(),
                    3,
                    "brick_inputs that follow an input",
                );
            }
            if !behaviour.on_brick_activate.is_empty() {
                need("on_brick_activate".into(), 3, "on_brick_activate");
            }
            if behaviour.on_copy {
                need("on_copy".into(), 2, "on_copy");
            }
            if behaviour.on_place {
                need("on_place".into(), 2, "on_place");
            }
            if behaviour.on_copy_ghost {
                need("on_copy_ghost".into(), 2, "on_copy_ghost");
            }
            if behaviour.on_activate {
                need("on_activate".into(), 1, "on_activate");
            }
            if behaviour.on_event_row {
                need("on_event_row".into(), 3, "on_event_row");
            }
            if behaviour.on_trigger {
                need("on_trigger".into(), 3, "on_trigger");
            }
            if behaviour.on_drop_key {
                need("on_drop_key".into(), 1, "on_drop_key");
            }
            if behaviour.on_light {
                need("on_light".into(), 1, "on_light");
            }
            if behaviour.on_panel {
                need("on_panel".into(), 2, "on_panel");
            }
            if behaviour.on_contact {
                need("on_contact".into(), 1, "on_contact");
            }
            if behaviour.on_bot_ability {
                need("on_bot_ability".into(), 4, "on_bot_ability");
            }
            for (declared, name, arity) in [
                (behaviour.on_bot_spotted, "on_bot_spotted", 2),
                (behaviour.on_bot_heard_gunfire, "on_bot_heard_gunfire", 2),
                (behaviour.on_bot_under_fire, "on_bot_under_fire", 2),
                (behaviour.on_bot_sees_grenade, "on_bot_sees_grenade", 2),
                (behaviour.on_bot_friend_died, "on_bot_friend_died", 2),
                (behaviour.on_bot_lost_enemy, "on_bot_lost_enemy", 2),
                (behaviour.on_bot_out_of_ammo, "on_bot_out_of_ammo", 1),
                (
                    behaviour.on_bot_objective_acquired,
                    "on_bot_objective_acquired",
                    1,
                ),
                (
                    behaviour.on_bot_objective_completed,
                    "on_bot_objective_completed",
                    1,
                ),
                (behaviour.on_bot_stalled, "on_bot_stalled", 1),
            ] {
                if declared {
                    need(name.into(), arity, name);
                }
            }
            for policy in &behaviour.policies {
                need(format!("allow_{policy}"), 1, &format!("policy `{policy}`"));
            }
            for export in &behaviour.exports {
                need(
                    format!("api_{}", export.name),
                    1 + usize::from(export.args),
                    &format!("export `{}`", export.name),
                );
            }
            if !behaviour.listens.is_empty() {
                need("on_addon_event".into(), 3, "listens");
            }
            if behaviour.on_use_object {
                need("on_use_object".into(), 2, "on_use_object");
            }
            if behaviour.on_use_release {
                need("on_use_release".into(), 2, "on_use_release");
            }
            if behaviour.on_object {
                need("on_object".into(), 1, "on_object");
            }
            if behaviour.on_vehicle_lights {
                need("on_vehicle_lights".into(), 3, "on_vehicle_lights");
            }
            if behaviour.double_tap_seconds.is_some() {
                need("on_double_tap".into(), 2, "double_tap_seconds");
            }
            if behaviour.on_voice {
                need("voice_routes".into(), 2, "on_voice");
            }
            if behaviour.on_volume {
                need("on_volume".into(), 1, "on_volume");
            }
            if behaviour.on_climb_end {
                need("on_climb_end".into(), 1, "on_climb_end");
            }
            if behaviour.tick_interval.is_some() {
                need("on_tick".into(), 0, "tick_interval");
            }
            for w in package.worlds.values() {
                need(w.generate.clone(), 2, "the world provider");
            }
            for e in package.entities.values() {
                need(e.think.clone(), 1, &format!("entity `{}`", e.name));
            }
            for name in &behaviour.listens {
                let namespace = name.split(':').next().unwrap_or_default();
                let known = namespace == id
                    || package.manifest.dependencies.contains_key(namespace)
                    || package
                        .manifest
                        .optional_dependencies
                        .contains_key(namespace);
                if !known {
                    problems.push(
                        Diagnostic::error(
                            "behaviour.listens",
                            format!(
                                "listens: `{name}` is an event of `{namespace}`, which this Add-On \
                                 does not depend on"
                            ),
                        )
                        .at(location(id, &behaviour.script))
                        .hint(format!(
                            "add \"{namespace}\" to dependencies or optional_dependencies in package.json"
                        )),
                    );
                } else if let Some(other) = set.packages.get(namespace)
                    && let Some((_, event)) = name.split_once(':')
                    && event != "*"
                    && !other
                        .behaviour
                        .as_ref()
                        .is_some_and(|b| b.events.iter().any(|e| e == event))
                {
                    problems.push(
                        Diagnostic::error(
                            "behaviour.listens",
                            format!("listens: `{namespace}` sends no event `{event}`"),
                        )
                        .at(location(id, &behaviour.script))
                        .hint(format!(
                            "the events `{namespace}` sends are in its behaviour's `events`"
                        )),
                    );
                }
            }
            let adds_events = follows
                || !behaviour.brick_outputs.is_empty()
                || !behaviour.brick_targets.is_empty();
            if adds_events
                && !package
                    .manifest
                    .capabilities
                    .iter()
                    .any(|c| c == "brick_events")
            {
                problems.push(
                    Diagnostic::error(
                        "behaviour.brick_outputs",
                        "brick_outputs, brick_targets and inputs that follow another need the \
                         `brick_events` capability",
                    )
                    .at(location(id, &behaviour.script))
                    .hint("add \"brick_events\" to the manifest's capabilities"),
                );
            }
            runtime.scripts.insert(id.clone(), Arc::new(ast));
            runtime.sources.insert(id.clone(), behaviour.script.clone());
        }
        let scripted: Vec<String> = runtime.scripts.keys().cloned().collect();
        for id in &scripted {
            let Some(behaviour) = set.packages.get(id).and_then(|p| p.behaviour.as_ref()) else {
                continue;
            };
            runtime.interop.insert(
                id.clone(),
                interop::Interop {
                    exports: behaviour
                        .exports
                        .iter()
                        .map(|e| (e.name.clone(), e.args))
                        .collect(),
                    events: behaviour.events.iter().cloned().collect(),
                    uses: scripted
                        .iter()
                        .filter(|other| *other != id && set.uses(id, other))
                        .cloned()
                        .collect(),
                },
            );
        }
        if problems.is_empty() {
            Ok(runtime)
        } else {
            Err(problems)
        }
    }
    /// Calls in the compiled scripts to functions that exist nowhere, as
    /// warnings at their lines: each fails whenever its line runs, which a
    /// load alone never shows (see [`lint`]).
    pub fn unknown_calls(&self) -> Vec<Diagnostic> {
        let natives = lint::natives(&self.engine);
        let mut out = Vec::new();
        for (id, ast) in &self.scripts {
            let script = self.sources.get(id).map_or("", String::as_str);
            let at = location(id, script);
            for unknown in lint::unknown_calls(ast, &natives) {
                out.push(lint::warning(&unknown, &at, &natives, ast));
            }
        }
        out
    }
    pub fn has_script(&self, package: &str) -> bool {
        self.scripts.contains_key(package)
    }
    /// Script operations the last [`call`](Self::call) used, whether it
    /// succeeded or not: what the engine charges to the caller's share.
    pub fn last_operations(&self) -> u64 {
        OPERATIONS.with(std::cell::Cell::get)
    }
    /// Run one function. On error nothing of the call is kept.
    pub fn call(&self, package: &str, call: Call<'_>) -> Result<Outcome, Diagnostic> {
        self.call_impl(package, call, false)
    }
    /// Whether `package` sends the event `name` (`emit`).
    pub fn sends(&self, package: &str, name: &str) -> bool {
        self.interop
            .get(package)
            .is_some_and(|o| o.events.contains(name))
    }
    /// The same sandbox/budget, with attempted operations/state writes rejected.
    /// A script cannot hide a denied write by catching its error or restoring it.
    pub fn query(&self, package: &str, call: Call<'_>) -> Result<Outcome, Diagnostic> {
        self.call_impl(package, call, true)
    }
    fn call_impl(
        &self,
        package: &str,
        call: Call<'_>,
        read_only: bool,
    ) -> Result<Outcome, Diagnostic> {
        // The world reference outlives this function; the pointer is taken
        // back out below, before `call.world`'s borrow ends, and is never
        // reached after that (see `with_world`).
        let world = call.world.map(erase_world);
        let previous_limit = LIMIT.with(|l| l.replace(call.budget.operations()));
        OPERATIONS.with(|o| o.set(0));
        let previous_offset = OFFSET.with(|o| o.replace(0));
        let previous_runtime = interop::RUNTIME.with(|r| r.replace(Some(self as *const Runtime)));
        let previous_chain = interop::CHAIN.with(|c| std::mem::take(&mut *c.borrow_mut()));
        let previous_transaction =
            interop::TRANSACTION.with(|t| std::mem::take(&mut *t.borrow_mut()));
        let result = self.run(package, call, read_only, world);
        let nested = interop::TRANSACTION
            .with(|t| std::mem::replace(&mut *t.borrow_mut(), previous_transaction));
        interop::CHAIN.with(|c| *c.borrow_mut() = previous_chain);
        interop::RUNTIME.with(|r| r.set(previous_runtime));
        OFFSET.with(|o| o.set(previous_offset));
        LIMIT.with(|l| l.set(previous_limit));
        result.map(|mut outcome| {
            outcome.nested = nested;
            outcome
        })
    }
    /// Run `call.function` of `package`, inside the outermost call (whose
    /// budget, runtime and transaction [`Self::call_impl`] set up) or a call
    /// into its exports (`call_addon`). `world` stands for `call.world`.
    fn run(
        &self,
        package: &str,
        call: Call<'_>,
        read_only: bool,
        world: Option<*const (dyn World + 'static)>,
    ) -> Result<Outcome, Diagnostic> {
        let ast =
            self.scripts.get(package).cloned().ok_or_else(|| {
                Diagnostic::error("script.none", "package has no script").at(package)
            })?;
        // This evaluation counts its operations from 0; the offset carries
        // what the chain spent before it, and afterwards what it spent too.
        let offset = OFFSET.with(|o| o.replace(OPERATIONS.with(std::cell::Cell::get)));
        interop::CHAIN.with(|c| c.borrow_mut().push(package.to_owned()));
        let previous = CURRENT.with(|c| {
            c.borrow_mut().replace(Invocation {
                package: package.to_owned(),
                snapshot: call.snapshot,
                caller: call.caller,
                aim: call.aim,
                entity: call.entity,
                state: call.state,
                entity_vars: call.entity_vars,
                written: BTreeMap::new(),
                ops: Vec::new(),
                required: BTreeSet::new(),
                output: Vec::new(),
                read_only,
                write_attempted: false,
                world,
                rays: 0,
                views: BTreeMap::new(),
                views_made: 0,
                view_writes: 0,
                events: Vec::new(),
            })
        });
        let options = rhai::CallFnOptions::new()
            .eval_ast(false)
            .rewind_scope(true);
        let mut scope = rhai::Scope::new();
        let result = self.engine.call_fn_with_options::<Dynamic>(
            options,
            &mut scope,
            &ast,
            call.function,
            call.args,
        );
        let invocation = CURRENT
            .with(|c| std::mem::replace(&mut *c.borrow_mut(), previous))
            .expect("set above");
        interop::CHAIN.with(|c| c.borrow_mut().pop());
        // What the chain spent, this evaluation included, for the
        // evaluation that called this one to count on from.
        let spent = OPERATIONS.with(std::cell::Cell::get);
        OFFSET.with(|o| o.set(offset + spent.saturating_sub(OFFSET.with(std::cell::Cell::get))));
        if read_only && (invocation.write_attempted || !invocation.output.is_empty()) {
            return Err(Diagnostic::error(
                "script.read_only",
                "read-only query attempted a state/operation/output write",
            )
            .at(package));
        }
        match result {
            Ok(returned) => Ok(Outcome {
                // What leaves the script holds plain maps, not views.
                returned: view::plain(&returned),
                ops: invocation.ops,
                required: invocation.required,
                state: invocation.state,
                entity_vars: invocation.written,
                output: invocation.output,
                events: invocation.events,
                nested: Vec::new(),
            }),
            Err(e) => {
                let code = match e.unwrap_inner() {
                    EvalAltResult::ErrorTooManyOperations(_)
                    | EvalAltResult::ErrorTerminated(..) => "script.budget",
                    EvalAltResult::ErrorDataTooLarge(..) | EvalAltResult::ErrorStackOverflow(_) => {
                        "script.limit"
                    }
                    _ => "script.error",
                };
                // Name the function and line that threw, not only the
                // hook it threw under: `on_minigame → bot_name`.
                let (functions, inner) = thrown_in(&e);
                let position = inner.position();
                let script = self
                    .sources
                    .get(package)
                    .map_or(String::new(), Clone::clone);
                let mut path = call.function.to_owned();
                for f in &functions {
                    path.push_str(" → ");
                    path.push_str(f);
                }
                // Rhai's message ends with the line and position.
                let message = format!("{path}: {inner}");
                let mut problem = Diagnostic::error(code, message).at(match position.line() {
                    Some(line) => format!("{}:{line}", location(package, &script)),
                    None => location(package, &script),
                });
                if code == "script.budget" {
                    problem = problem.hint(format!(
                        "the call exceeded {} script operations",
                        call.budget.operations()
                    ));
                }
                if matches!(inner, EvalAltResult::ErrorDataTooLarge(..)) {
                    problem = problem.hint(format!(
                        "one value's text all together holds at most {MAX_SCRIPT_TEXT} bytes"
                    ));
                }
                Err(problem)
            }
        }
    }
}

/// The script functions a thrown error passed out of, outermost first, and
/// the error itself as the innermost one threw it (its line is in that
/// function).
fn thrown_in(e: &EvalAltResult) -> (Vec<&str>, &EvalAltResult) {
    let mut functions = Vec::new();
    let mut at = e;
    while let EvalAltResult::ErrorInFunctionCall(name, _, inner, _) = at {
        functions.push(name.as_str());
        at = inner;
    }
    (functions, at)
}

/// Convert a script's `[[x, y, z, m], ...]` into voxels, bounded.
pub fn voxels(value: &Dynamic, materials: usize, limit: usize) -> Result<Vec<[i64; 4]>, String> {
    let array = value.read_lock::<Array>().ok_or_else(|| {
        format!(
            "expected an array of [x, y, z, material], got {}",
            value.type_name()
        )
    })?;
    if array.len() > limit {
        return Err(format!(
            "{} voxels is more than the chunk limit {limit}",
            array.len()
        ));
    }
    let mut out = Vec::with_capacity(array.len());
    for entry in array.iter() {
        let v = entry
            .read_lock::<Array>()
            .filter(|v| v.len() == 4)
            .ok_or("each voxel is [x, y, z, material]")?;
        let mut item = [0_i64; 4];
        for (slot, value) in item.iter_mut().zip(v.iter()) {
            *slot = value
                .as_int()
                .map_err(|_| "voxel coordinates and material are integers")?;
        }
        if item[3] < 0 || item[3] as usize >= materials {
            return Err(format!("material {} is not declared", item[3]));
        }
        if item.iter().take(3).any(|c| c.unsigned_abs() > 100_000) {
            return Err("voxel coordinate out of range".into());
        }
        out.push(item);
    }
    Ok(out)
}

fn sound(profile: &str, at: SoundAt, volume: f32, pitch: f32, radius: f32) -> ops::Sound {
    ops::Sound {
        profile: profile.into(),
        at,
        volume,
        pitch,
        radius,
    }
}

#[cfg(test)]
mod objective_queries {
    use super::*;
    fn runtime(source: &str) -> Runtime {
        let mut runtime = Runtime::default();
        let ast = runtime.engine.compile(source).unwrap();
        runtime.scripts.insert("unfamiliar".into(), Arc::new(ast));
        runtime
            .sources
            .insert("unfamiliar".into(), "test.rhai".into());
        runtime
    }
    fn call() -> Call<'static> {
        Call {
            function: "bot_objectives",
            args: vec![Dynamic::from_int(1)],
            budget: Budget::Objective,
            snapshot: Arc::new(Snapshot::default()),
            caller: Some(1),
            aim: None,
            entity: None,
            state: Namespace {
                global: [("counter".into(), serde_json::json!(0))].into(),
                ..Default::default()
            },
            entity_vars: Arc::new(EntityVars::default()),
            world: None,
        }
    }
    #[test]
    fn read_only_discovery_can_observe_but_never_commit() {
        let runtime = runtime("fn bot_objectives(p) { get(\"counter\") }");
        let before = call().state;
        let result = runtime.query("unfamiliar", call()).unwrap();
        assert_eq!(result.returned.as_int().unwrap(), 0);
        crate::bot_objectives::read_only(&before, &result).unwrap();
    }
    #[test]
    fn state_operations_and_output_are_denied_even_if_caught() {
        for write in [
            "set(\"counter\", 1)",
            "set_player(p, \"counter\", 1)",
            "add_player(p, \"counter\", 1)",
            "entity_set(1, \"counter\", 1)",
            "add_score(p, 1)",
            "print(\"side effect\")",
        ] {
            let runtime = runtime(&format!(
                "fn bot_objectives(p) {{ try {{ {write}; }} catch(e) {{ }} [] }}"
            ));
            assert!(runtime.query("unfamiliar", call()).is_err(), "{write}");
        }
    }
    #[test]
    fn restoring_state_is_still_a_denied_attempt_and_normal_calls_keep_working() {
        let guarded = runtime(
            "fn bot_objectives(p) { try { set(\"counter\", 1); } catch(e) {} try { set(\"counter\", 0); } catch(e) {} [] }",
        );
        assert!(guarded.query("unfamiliar", call()).is_err());
        let normal = runtime("fn bot_objectives(p) { set(\"counter\", 2); [] }");
        assert_eq!(
            normal.call("unfamiliar", call()).unwrap().state.global["counter"],
            serde_json::json!(2)
        );
    }
    #[test]
    fn objective_queries_use_the_same_bounded_script_work_accounting() {
        let runtime = runtime("fn bot_objectives(p) { loop {} }");
        assert!(runtime.query("unfamiliar", call()).is_err());
        assert!(runtime.last_operations() > 0);
        assert!(runtime.last_operations() <= Budget::Objective.operations() + 1);
    }
}
