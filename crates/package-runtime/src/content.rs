//! The content kinds a package may provide, and their typed definitions.
//! Each kind declares which side needs it: server-only kinds (behaviour,
//! scripts, world providers) never leave the host.
use anyhow::{Result, ensure};
use bri_package::packages::Side;
pub use bri_package::setting::{SettingDef, SettingItems};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Server behaviour: declared commands, state and hooks (JSON).
    Behaviour,
    /// Sandboxed server script source referenced by a behaviour.
    Script,
    /// A chunked world provider (JSON).
    World,
    /// An entity kind: name, model, body and think function (JSON). Server
    /// side: clients learn the model id from the replicated entity.
    Entity,
    /// A declarative box model (JSON).
    Model,
    /// A declarative HUD panel (JSON).
    Hud,
    /// A player archetype: movement, collision body, health and look
    /// (JSON). Server side: clients receive the host's archetype table with
    /// the checkpoint and predict from it. Being data, a shared package may
    /// carry it too (an imported Add-On's player types).
    Archetype,
    /// A PNG image drawn on block faces. Client side: downloaded with the
    /// package like any file.
    Texture,
    /// A block: textures or flipbooks per face, and named states game rules
    /// switch between (JSON). Drawn on bricks whose `look` names it.
    Block,
    /// A weapons pack (`weapons.json`) merged onto the base game's by the
    /// engine's content loading (`content_identity::kind_providers`).
    Weapons,
    /// A vehicles pack (`vehicles.json`), merged the same way.
    Vehicles,
    /// A brick catalog (`brick-catalog/stock-catalog.json` with its meshes
    /// and collisions beside it), merged the same way.
    Bricks,
    /// Bot kinds a Vehicle Spawn brick can hold (`bots.json`): the name the
    /// list shows and how the engine's bot brain plays. Read by the engine
    /// like weapons and vehicles; players load it for the wrench list.
    Bots,
    /// A game mode the host can pick in Start Game: which Add-Ons run and
    /// on which map (JSON). Server side: only the host reads it.
    Mode,
    /// Keys players can bind to packages' commands in Options → Controls
    /// (`binds.json`). Client side, like HUD panels.
    Binds,
    /// Lines of UTF-8 text rules read with `data_line(id, i)` (Slayer's bot
    /// first names). Server side.
    Data,
    /// Pages the Help dialog (F1) lists for players (`help.json`, Slayer's
    /// guide). Client side.
    Help,
    /// A picture (PNG or JPEG) a splash draws. Client side.
    Image,
    /// A screen shown over the main menu on some days of the year
    /// (`splash.json`, Slayer's Happy Holidays). Client side.
    Splash,
    /// A movement controller: a WebAssembly module an archetype names as
    /// its `controller` (`bri-controller`). Server side like the archetype:
    /// clients receive the module with the host's archetype table, so they
    /// predict with exactly the bytes the host runs.
    Controller,
    /// A player body: a compiled model an archetype names as
    /// its `model`, its textures listed in `assets/content.json`. Client
    /// side: every player draws it, so an Add-On with a player type and its
    /// body is shared and joiners download both.
    Body,
    /// A map: its native map bundle's `bundle.json`, beside the scene and
    /// assets it names (`bri_sim::map_catalog`). Shared: everyone loads the
    /// map, so joiners download it.
    Map,
    /// A print pack (`prints.json`, `bri_content::brick_materials::PrintPack`)
    /// joining the base game's prints, merged by the engine's content
    /// loading like weapons. Client side: every player draws the prints.
    Prints,
}
impl Kind {
    pub const NAMES: [&str; 23] = [
        "behaviour",
        "script",
        "world",
        "entity",
        "model",
        "hud",
        "archetype",
        "texture",
        "block",
        "weapons",
        "vehicles",
        "bricks",
        "bots",
        "mode",
        "binds",
        "data",
        "help",
        "image",
        "splash",
        "controller",
        "body",
        "map",
        "prints",
    ];
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "behaviour" => Self::Behaviour,
            "script" => Self::Script,
            "world" => Self::World,
            "entity" => Self::Entity,
            "model" => Self::Model,
            "hud" => Self::Hud,
            "archetype" => Self::Archetype,
            "texture" => Self::Texture,
            "block" => Self::Block,
            "weapons" => Self::Weapons,
            "vehicles" => Self::Vehicles,
            "bricks" => Self::Bricks,
            "bots" => Self::Bots,
            "mode" => Self::Mode,
            "binds" => Self::Binds,
            "data" => Self::Data,
            "help" => Self::Help,
            "image" => Self::Image,
            "splash" => Self::Splash,
            "controller" => Self::Controller,
            "body" => Self::Body,
            "map" => Self::Map,
            "prints" => Self::Prints,
            _ => return None,
        })
    }
    pub fn side(self) -> Side {
        match self {
            Self::Behaviour
            | Self::Script
            | Self::World
            | Self::Entity
            | Self::Archetype
            | Self::Mode
            | Self::Data
            | Self::Controller => Side::Server,
            // Shared gameplay data is client-visible: clients load it too.
            Self::Model
            | Self::Hud
            | Self::Texture
            | Self::Block
            | Self::Weapons
            | Self::Vehicles
            | Self::Bricks
            | Self::Bots
            | Self::Binds
            | Self::Help
            | Self::Image
            | Self::Splash
            | Self::Body
            | Self::Map
            | Self::Prints => Side::Client,
        }
    }
    /// Largest accepted file of this kind.
    pub fn max_bytes(self) -> usize {
        match self {
            Self::Script => 256 * 1024,
            Self::Data | Self::Map => 1024 * 1024,
            Self::Image | Self::Texture => 4 * 1024 * 1024,
            Self::Weapons | Self::Vehicles | Self::Bricks | Self::Body => 32 * 1024 * 1024,
            Self::Prints => 8 * 1024 * 1024,
            Self::Controller => 64 * 1024,
            _ => 128 * 1024,
        }
    }
}

fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
fn color(c: &[f32; 4]) -> bool {
    c.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
}

/// Server behaviour: what clients may ask for, what state exists, and which
/// script functions the engine calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Behaviour {
    pub schema_version: u32,
    /// Package-relative script file (also listed as a `script` provide).
    pub script: String,
    /// More script files, each also listed as a `script` provide and held to
    /// the same size limit as `script`. They load together with it as one
    /// script: a function in any of them calls any other, and the engine
    /// calls hooks in whichever file defines them. A function name defined
    /// twice (same parameter count) is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<String>,
    #[serde(default)]
    pub commands: Vec<CommandDef>,
    #[serde(default)]
    pub state: StateSchema,
    /// Read-only explicit desired-state discovery for ordinary NPC controls.
    /// `bot_objectives(player)` describes supported semantics, not bot scripts.
    #[serde(default)]
    pub bot_objectives: bool,
    /// `on_join(player)` when a player joins.
    #[serde(default)]
    pub on_join: bool,
    /// `on_death(victim, killer)` after any player dies, however it
    /// happened; `killer` is the player credited, or `()`. Delivered at the
    /// start of the next tick.
    #[serde(default)]
    pub on_death: bool,
    /// `on_loadout(player)` after a player's items are set afresh: when
    /// they spawn or respawn, and when they join or leave a minigame. The
    /// place to hand out an Add-On's items. Delivered at the start of the
    /// next tick.
    #[serde(default)]
    pub on_loadout: bool,
    /// `on_spawn(player)` after a player comes to life: joining, respawning
    /// or `respawn`. Delivered at the start of the next tick, after
    /// `on_loadout`.
    #[serde(default)]
    pub on_spawn: bool,
    /// `on_leave(player)` as a player leaves the server, while their state
    /// is still readable.
    #[serde(default)]
    pub on_leave: bool,
    /// `on_path_node(player, knot)` as a camera path this package gave the
    /// player (`follow_path`) reaches each knot, from 0
    /// (`PathCameraData::onNode`).
    #[serde(default)]
    pub on_path_node: bool,
    /// `on_observer(player, button)` as a spectator presses a key: a dead
    /// player whose respawn a rule holds, or one under a rules camera
    /// (`watch`, `follow_path`, `free_camera`, `orbit_point`). `button` is
    /// `"fire"`, `"jump"`, `"jet"` or `"light"` (`Observer::onTrigger`'s
    /// triggers 0, 2 and 4, and `serverCmdLight`). Return `true` to take
    /// it; every package that declares it is asked, in load order, until
    /// one does. Called as it happens, so it must be quick.
    #[serde(default)]
    pub on_observer: bool,
    /// `on_damage(victim, attacker, amount, info)` before a player takes
    /// damage: return the amount to take instead (0 prevents it), `()` to
    /// leave it, or `#{ amount, type }` to change either and the damage
    /// type (`$DamageType::<name>` of the weapons pack, whose kill message
    /// a death shows). `attacker` is the player responsible, or `()`; `info`
    /// is `#{ kind, type, direct }`, plus for a shot or blast `x, y, z`
    /// (where it struck) and `dx, dy, dz` (the unit direction it was
    /// travelling, outward from the centre for a blast). Called as the damage happens, so it
    /// must be quick; damage its own operations cause is not filtered
    /// again.
    #[serde(default)]
    pub on_damage: bool,
    /// `on_entity_damage(entity, attacker, amount, info)` before one of
    /// this package's entities is hurt by a shot, a blast or `explode`:
    /// answered like `on_damage`. `info` is `#{ kind, type }`, `kind` being
    /// `weapon` or `package`.
    #[serde(default)]
    pub on_entity_damage: bool,
    /// `on_vehicle_damage(vehicle, attacker, amount, info)` before a
    /// vehicle is hurt by a shot, a blast, a smashing vehicle or a
    /// package's `damage`: answered like `on_damage`, by every package that declares
    /// it. `info` is `#{ kind, type, part, max_health, x, y, z }`, plus
    /// `projectile` for a shot: `kind` is `weapon`, `package` or `smash`,
    /// `part` the `chassis` or an attached `turret` it struck, and
    /// `max_health` the damage that part takes to be destroyed.
    #[serde(default)]
    pub on_vehicle_damage: bool,
    /// `on_entity_death(entity, killer, info)` as one of this package's
    /// entities runs out of health, while it can still be read; it is
    /// removed right after. `killer` is the player responsible, or `()`.
    #[serde(default)]
    pub on_entity_death: bool,
    /// `on_pickup(player, item, info)` as a living player touches an item
    /// of this package (or one it depends on) lying in the world, before
    /// they pick it up, whether or not they have room: `false` leaves it,
    /// `"take"` uses it up without giving it (a spawn brick's item starts
    /// its respawn), `()` or `true` picks it up as usual, and `#{ rounds }`
    /// sets what a dropped gun's magazine holds, then picks it up as usual.
    /// `info` is `#{ drop, spawner, data, rounds }`: the dropped item's id
    /// or the spawn brick's, what `on_drop` kept with it, and a dropped
    /// gun's magazine rounds (`()` without one). Called as it happens, so
    /// it must be quick.
    #[serde(default)]
    pub on_pickup: bool,
    /// `on_drop(player, item, slot)` as a player drops a tool of this
    /// package (or one it depends on). What it returns (a number, a map:
    /// a magazine's rounds) is kept with the dropped item and handed to
    /// `on_pickup` as `info.data`.
    #[serde(default)]
    pub on_drop: bool,
    /// `on_collected(player, item, info)` once a player has really taken
    /// an item of this package (or one it depends on): it is in their tools
    /// or used up, and a spawn brick's item is gone until it comes back.
    /// `on_pickup` is the attempt; this is the result, so a reward given
    /// here is given once per item taken, never for a touch that failed
    /// (full tools, hands busy). `info` is `#{ drop, spawner }`: the
    /// dropped item's id or the spawn brick's. What it returns is ignored.
    #[serde(default)]
    pub on_collected: bool,
    /// `on_projectile_hit(hit)` after a projectile of this package's
    /// weapons (or one it depends on) strikes something. `hit` is
    /// `#{ projectile, by, kind, id, ref, x, y, z, nx, ny, nz, vx, vy,
    /// vz }`, `kind` being `player`, `vehicle`, `entity`, `brick` or `map`
    /// and `by` the shooter or `()`. Delivered at the start of the next
    /// tick.
    #[serde(default)]
    pub on_projectile_hit: bool,
    /// `on_explosion(blast)` after a projectile of this package's weapons
    /// (or one it depends on) explodes with a blast radius. `blast` is
    /// `#{ projectile, by, x, y, z, radius }`. Delivered at the start of the
    /// next tick.
    #[serde(default)]
    pub on_explosion: bool,
    /// `on_minigame(event)` after something happens to a mini-game:
    /// `event` is `#{ kind, game, player, team }`, `kind` being `created`,
    /// `configured`, `reset`, `ended`, `joined`, `left`, `team` (a member's
    /// team changed; `team` is the new one or `()`), `teams` (the game's
    /// team list changed; `by` who changed it in the Add-On Settings window
    /// and `quiet` when they asked not to tell the players), `round_end`
    /// (`teams`, `players`), `kicked` (`by`), `rejected` (`ignored`),
    /// `loaded` or `settings` (`by`, `quiet`, `keys` and `changes`, each
    /// `#{ key, team }`). Delivered at the start of the next tick.
    #[serde(default)]
    pub on_minigame: bool,
    /// `on_pick_spawn(player)` as a player is about to (re)spawn: return a
    /// brick id to appear on that brick, `[x, y, z]` to appear there,
    /// `"map"` for one of the map's own drop points (past every spawn
    /// brick), or `()` to leave the choice to the engine (spawn bricks,
    /// then the map).
    /// The first package answering decides. Called as it happens, so it
    /// must be quick (Slayer's team spawns).
    #[serde(default)]
    pub on_pick_spawn: bool,
    /// Touch zones over bricks (Torque triggers a brick made with
    /// `createTrigger`): `on_zone(player, brick, event)` as a living player
    /// enters (`"enter"`), stays in (`"tick"`, when `ticks` is set) or
    /// leaves (`"leave"`) the box over a brick of one of `bricks`; a zone
    /// with `objects` also calls `on_zone_object(object, brick, event)`.
    #[serde(default)]
    pub zones: Vec<ZoneDef>,
    /// `on_copy(player, info)` after this package's `copy_build` or
    /// `copy_box` for `player`: `info` is `#{ bricks, limit_reached,
    /// refused, error, message }`, `error` being `()` or why nothing was
    /// copied (`trust`, `public`, `empty`, `invalid`) and `message` the
    /// engine's words for it. Declaring it keeps the engine's own message
    /// from the player. Delivered at the start of the next tick.
    #[serde(default)]
    pub on_copy: bool,
    /// `on_place(player, info)` after `player` plants (or fails to plant)
    /// a copy this package gave them: `info` is `#{ planted, bricks,
    /// error, message }`, `error` being `()` or the plant failure
    /// (`overlap`, `float`, `buried`, `stuck`, `too_far`, `limit`,
    /// `forbidden`, `other`). Declaring it keeps the engine's own message from the
    /// player. Delivered at the start of the next tick.
    #[serde(default)]
    pub on_place: bool,
    /// `on_copy_ghost(player, info)` as `player` moves, turns, mirrors or
    /// flips a copy this package gave them to place (its bricks only they
    /// see), and once it is gone: `info.box` is `#{ min, max }` round it,
    /// or `()`. Delivered at the start of the next tick.
    #[serde(default)]
    pub on_copy_ghost: bool,
    /// `on_activate(player)` as a living player clicks with nothing to
    /// fire (`serverCmdActivateStuff`, which v20 Add-Ons packaged as
    /// `Player::activateStuff`), before the engine's own activation: the
    /// arm's swing, flipping a vehicle, a brick's `onActivate`. Return
    /// `true` to take the click, so the engine does nothing more; anything
    /// else lets it carry on. Every package that declares it is asked, in
    /// load order, until one takes the click. Called as it happens, so it
    /// must be quick.
    #[serde(default)]
    pub on_activate: bool,
    /// `on_use_object(player, target)` as a living player clicks Use (the
    /// empty-hand click) at a dropped item or an Add-On creature within a
    /// brick's reach and nearer than any brick: `target` is `#{ kind, id,
    /// ref, distance }`, `kind` being `drop` (with `item`) or `entity`.
    /// Return `true` to take the click, so the engine does nothing more.
    /// Every package that declares it is asked, in load order, until one
    /// takes it. Called as it happens, so it must be quick.
    #[serde(default)]
    pub on_use_object: bool,
    /// `on_use_release(player, target)` as the Use key comes up after a
    /// click `on_use_object` took, with the same `target` the press was
    /// given (a hold-to-secure, a held pick-up). Every package that
    /// declares it is called, even if the player died holding the key.
    #[serde(default)]
    pub on_use_release: bool,
    /// `on_event_row(player, brick, row)` for each row of events a player
    /// sends from the wrench, before they are kept: return `false` or a
    /// reason to leave that row out (Slayer's Restrict Output Events, as
    /// its `serverCmdAddEvent`), anything else to keep it. `row` is
    /// `#{ index, input, target, class, output, package }`.
    #[serde(default)]
    pub on_event_row: bool,
    /// `on_trigger(player, trigger, down)` as a living player with nothing
    /// in their hand presses (`down` true) or lets go of a trigger
    /// (v20's `Armor::onTrigger`). Trigger 0 is fire, the empty-hand click;
    /// its press comes before `on_activate`. Return `true` to take the
    /// press, so the engine does nothing more with it. Every package that
    /// declares it is asked, in load order, until one takes it.
    #[serde(default)]
    pub on_trigger: bool,
    /// `on_drop_key(player)` as a living player with nothing in their hand
    /// presses the Drop Tool key (v20's `serverCmdDropTool` while
    /// `currTool` is -1, which Capture the Flag packaged to drop a carried
    /// flag). Return `true` to take the key. Every package that declares
    /// it is asked, in load order, until one takes it.
    #[serde(default)]
    pub on_drop_key: bool,
    /// `on_light(player)` as a living player presses the light key (v20's
    /// `serverCmdLight`, the built-in Light button), after the held image's
    /// own light command, a magazine reload and vehicle lights have had
    /// their chance. Return `true` to take it; every package that declares
    /// it is asked, in load order, until one does — v20 Add-Ons packaged
    /// `serverCmdLight` this way at the back of their stack (an off-hand
    /// flashlight). A press nobody takes falls through to the engine's own
    /// player light. Called as it happens, so it must be quick.
    #[serde(default)]
    pub on_light: bool,
    /// `on_bot_ability(bot, kind, ability, target)` as a bot whose kind
    /// has an `ability` (`bots.json`) finishes winding it up: what the
    /// ability does (a blast, a spit, a heal) is this hook's, the brain
    /// only decides when. `target` is the enemy it was aimed at, or `()`.
    /// Every package that declares it hears it, in load order; one checks
    /// `kind` for its own.
    #[serde(default)]
    pub on_bot_ability: bool,
    /// `on_bot_spotted(bot, enemy)` as a bot takes `enemy` as its target:
    /// once per change of target (it first sees someone, or turns from one
    /// enemy to another), not per tick, for every bot. Every package that
    /// declares it hears it, in load order. The perception hooks below
    /// are delivered the same way, for every bot, each once per occurrence.
    #[serde(default)]
    pub on_bot_spotted: bool,
    /// `on_bot_heard_gunfire(bot, shooter)` as a bot with nothing else to go
    /// on hears an enemy's weapon and takes note of where it was.
    #[serde(default)]
    pub on_bot_heard_gunfire: bool,
    /// `on_bot_under_fire(bot, shooter)` as a hitscan shot of an enemy
    /// passes within the kind's `under_fire_range` of the bot and does not
    /// hit it.
    #[serde(default)]
    pub on_bot_under_fire: bool,
    /// `on_bot_sees_grenade(bot, projectile)` the first time a bot sees a
    /// live projectile that explodes (not its own), `projectile` its id.
    #[serde(default)]
    pub on_bot_sees_grenade: bool,
    /// `on_bot_friend_died(bot, friend)` as a bot sees an ally die.
    #[serde(default)]
    pub on_bot_friend_died: bool,
    /// `on_bot_lost_enemy(bot, enemy)` as a bot that had `enemy` in sight
    /// no longer sees them (they live).
    #[serde(default)]
    pub on_bot_lost_enemy: bool,
    /// `on_bot_out_of_ammo(bot)` as a bot finds it cannot fire its weapon
    /// for want of rounds; again only after it has fired since.
    #[serde(default)]
    pub on_bot_out_of_ammo: bool,
    /// `on_bot_objective_acquired(bot)` after a provider's carried-state
    /// observation confirms the source was acquired, once per pickup step.
    #[serde(default)]
    pub on_bot_objective_acquired: bool,
    /// `on_bot_objective_completed(bot)` after the requested authoritative
    /// completion is observed. An ended round without the requested win is
    /// not success. This describes an individual objective, not a round win.
    #[serde(default)]
    pub on_bot_objective_completed: bool,
    /// `on_bot_stalled(bot)` when commanded movement repeatedly makes no
    /// headway. Planned pauses, guards and deliberate goofs do not report it.
    #[serde(default)]
    pub on_bot_stalled: bool,
    /// `on_contact(info)` as two bodies begin to touch: `info` is
    /// `#{ kind, by, target, vehicle, target_vehicle, from, speed, velocity }`.
    /// `kind` is `"body"` (a player's body meeting another's), `"vehicle"`
    /// (a vehicle running into a player) or `"vehicles"` (two vehicles
    /// crashing: `vehicle` ran into `target_vehicle`, and `by` and
    /// `target` are their drivers or `()`); `by` is the one that came down
    /// on, ran into or drove into `target` (the upper body, the quicker one,
    /// the vehicle's driver or `()`); `from` is `"above"`, `"below"` or
    /// `"side"`; `velocity` is `by`'s (the vehicle's) less `target`'s as
    /// they met, `[x, y, z]`, and `speed` its length. A stomp, a run-over
    /// or a shove means what the rules make it mean.
    #[serde(default)]
    pub on_contact: bool,
    /// `on_panel(player, event)` when a player presses a button or picks
    /// a list row in a panel this Add-On showed them (`show_panel`), drags
    /// a row onto a list, or closes it: `event` is `#{ panel, control,
    /// fields, lists, drop }`, with `control` the button's or list's id or
    /// `"close"`, `fields` each field's text, `lists` each list's picked
    /// row (or `()`), and `drop` for a dragged row `#{ from, row, at, text
    /// }` (the list it came from, its row and text there, and the row of
    /// `control` it was let go over, or `()` below the last), else `()`.
    #[serde(default)]
    pub on_panel: bool,
    /// `on_tick()` every `tick_interval` ticks, when set.
    #[serde(default)]
    pub tick_interval: Option<u32>,
    /// Engine decisions this package is asked about ([`POLICIES`]). For
    /// each, the engine calls `allow_<policy>(player)` before acting: `true`
    /// allows, `false` or a reason string refuses.
    #[serde(default)]
    pub policies: Vec<String>,
    /// Settings a host edits in the Mini-Game window's Add-On Settings and
    /// these rules read with `setting(game, key)` (Slayer's preferences).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<SettingDef>,
    /// Choices added to a list setting of an Add-On this one depends on
    /// (a game mode joining Slayer's mode picker).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setting_items: Vec<SettingItems>,
    /// Show the team list of the Add-On Settings window only while a
    /// setting holds one of some values, or none of them (`is_not`;
    /// Slayer's Teams tab, locked in a mode without teams).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teams_shown_when: Option<bri_package::setting::ShownWhen>,
    /// Wrench event inputs these rules fire with `fire_brick_input`
    /// (`registerInputEvent`; Slayer_CTF's `onFlagPickedUp`). Builders wire
    /// them to outputs on their bricks like the engine's own inputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub brick_inputs: Vec<BrickInputDef>,
    /// Names of the host event catalog's own inputs these rules may fire with
    /// `fire_brick_input` - V21 core events maps wire rows to (Bot_Hole's
    /// `onBotReachBrick`). They are never registered in the catalog, so they
    /// cannot collide with an input the engine already has; firing one still
    /// requires it to exist in the running catalog.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub core_brick_inputs: Vec<String>,
    /// Wrench event outputs these rules carry out (`registerOutputEvent`;
    /// Slayer's `setTeamControl`): builders pick them like the engine's
    /// own, and a row that runs one calls
    /// `on_brick_output(output, target, params, info)`. Needs the
    /// `brick_events` capability.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub brick_outputs: Vec<BrickOutputDef>,
    /// Wrench event targets these rules resolve (`registerEventTarget`;
    /// Slayer's `Team(Client)`): every input with the target's `from` slot
    /// offers it, and its rows run this behaviour's `brick_outputs` of the
    /// target's class, `on_brick_output` getting the `from` entity and the
    /// target's name in `info.target`. Needs the `brick_events` capability.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub brick_targets: Vec<BrickTargetDef>,
    /// When set, a player's undo (Ctrl+Z) of a step this package's copy
    /// ops made (a plant, paint, wrench, cut or fill) that changed more
    /// bricks than this is held the first time: `on_copy` hears `action`
    /// `"undo"` with the `bricks` it would change, and the next undo goes
    /// ahead. Any other undo between starts over.
    #[serde(default)]
    pub undo_confirm_over: Option<u32>,
    /// `on_minigame_request(player, action, info)` before the engine acts
    /// on a player's mini-game request: `action` is `create`, `join`,
    /// `leave`, `edit` (the Mini-Game window's settings), `reset`,
    /// `respawn_all`, `end`, `invite`, `kick`, `team` (an editor moving a
    /// player between teams) or `ignore` (ignoring an invitation); `info`
    /// is `#{ game, target, team, teams }`, `game` the game acted on (the
    /// player's own, or the one they join), `target` the player invited,
    /// kicked or moved, `team` the team they are moved to and `teams` how
    /// many teams an `edit` that changes them leaves. Return `()` to leave it to the engine (a game's
    /// owner runs it), `true` to let the player do it to that game though
    /// they do not own it (Slayer's Edit and Reset Rights; a join skips
    /// invite-only and the join wait), `false` or a reason to refuse, or
    /// `#{ title, text }` to refuse in a message box. A refused `ignore`
    /// still turns the invitation down, without ignoring the owner. Every
    /// package that declares it is asked, in load order; the first refusal
    /// stands. Called as it happens, so it must be quick.
    #[serde(default)]
    pub on_minigame_request: bool,
    /// `on_chat(player, info)` as a player sends a chat line, after the
    /// engine's flood and mute checks: `info` is `#{ text, plain, name,
    /// clan_prefix, clan_suffix, team }`, `plain` and the name parts safe to
    /// put in a line and `team` true for team chat. Return `()` to send it as usual, `false` or a
    /// reason to drop it (the reason goes to the sender), or `#{ line, to }`
    /// to send `line` as written (the sender's name included) to the players
    /// in `to` instead (Slayer's Team Display Mode and dead talking). The
    /// first package answering decides. Called as it happens, so it must be
    /// quick.
    #[serde(default)]
    pub on_chat: bool,
    /// `on_death_message(victim, killer, info)` as the engine is about to
    /// tell a mini-game a player died: `info` is `#{ kind, type, victim_name,
    /// killer_name, line }`, `line` the engine's.
    /// Return `()` for the engine's line, `false` to send none, or a map of
    /// what to change: `victim` and `killer` (the names as shown, colour
    /// codes allowed), `hide_killer` (true: the line of a death without a
    /// killer, Slayer's Hide Kills), `suffix` (text after the line, Slayer's
    /// `(Killing Spree | 5)`) and `to` (who hears it). Called as it
    /// happens, so it must be quick.
    #[serde(default)]
    pub on_death_message: bool,
    /// Brick kinds (`namespace:brick/name`, `v20/brick/<datablock>`, or
    /// `*` for every brick) whose changes these rules hear with
    /// `on_brick(event, brick, player, info)`: `event` is `planted` (by a
    /// player), `loaded` (from a build, or standing when the rules start),
    /// `painted`, `named` or `removed`; `player` who did it by hand, or
    /// `()`; `info.brick` the brick as it is (as it was, when removed).
    /// Heard at the next tick (Slayer's `slayerPrepareBrick`, `onRemove`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_brick: Vec<String>,
    /// Brick kinds (`namespace:brick/name`, `v20/brick/<datablock>`, or
    /// `*` for every brick) whose activation these rules hear with
    /// `on_brick_activate(player, brick, info)`: a click within reach
    /// stopped on the brick. `info.brick` is the brick as it is. Return
    /// `true` to take the activation: the brick's native special handling
    /// and its `onActivate` event rows are then skipped, as a game's
    /// `OnActivate` override took them (the treasure chest's).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_brick_activate: Vec<String>,
    /// `on_ride(player, info)` as a player is about to board a vehicle the
    /// mini-game rules let them use: `info` is `#{ vehicle, owner,
    /// spawn_brick }`. Return `()` or `true` to let them, `false` or a
    /// reason to keep them off (the reason is printed in the middle of
    /// their screen; Slayer's Team Vehicle spawns). Called as it happens,
    /// so it must be quick.
    #[serde(default)]
    pub on_ride: bool,
    /// Read-only `voice_routes(speaker, listeners)`, at most five times/second.
    #[serde(default)]
    pub on_voice: bool,
    /// How mini-games' own settings start and how far they may go while
    /// these rules run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minigame_settings: Option<MinigameSettingsDef>,
    /// Least ticks between two of these rules' commands from one player,
    /// whichever they are (Slayer's `isSpamming`): on top of each
    /// command's own `cooldown_ticks`.
    #[serde(default)]
    pub command_cooldown_ticks: u32,
    /// Functions other Add-Ons call with `call_addon(id, name, args...)`
    /// and get an answer from at once: an economy's `balance` and
    /// `charge`, an inventory's `give`. Each runs as `api_<name>(from,
    /// args...)` in this Add-On's own sandbox, on its own state and with its
    /// own capabilities, `from` being the calling Add-On's id. Only an
    /// Add-On that depends on this one (or lists it in
    /// `optional_dependencies`) may call them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<ExportDef>,
    /// Events these rules send with `emit(name, data)`, for Add-Ons built
    /// on this one to hear (`listens`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    /// Events these rules hear with `on_addon_event(from, name, data)`:
    /// `"economy:paid"`, or `"economy:*"` for all of one Add-On's. Each
    /// names this Add-On or one it depends on. Delivered at the start of the
    /// next tick, in the order they were sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listens: Vec<String>,
    /// `on_object(event)` as an object comes into the world, leaves it or
    /// changes hands: `event` is `#{ kind, ref, object, definition, addon,
    /// owner, driver, x, y, z }`, `kind` being `created`, `removed` or
    /// `changed` (its owner or driver changed; `was` holds the old ones).
    /// Objects are vehicles and loose physics bodies (`vehicle`), bots
    /// (`player`), Add-On creatures (`entity`) and items lying in the world
    /// (`drop`). Delivered at the start of the next tick.
    #[serde(default)]
    pub on_object: bool,
    /// `on_vehicle_lights(driver, ref, lights)` as a driver turns its
    /// vehicle's lamps on or off with the light key: `driver` is that player,
    /// `ref` names the vehicle as `object` does (`"vehicle:N"`), and `lights`
    /// whether they are now on. Called as it happens, so it must be quick.
    #[serde(default)]
    pub on_vehicle_lights: bool,
    /// `on_double_tap(player, direction)` when a living player presses a
    /// move key (`"forward"`, `"back"`, `"left"`, `"right"`) again within
    /// this many seconds (0.05 to 2) of its last press. Needs the hook.
    #[serde(default)]
    pub double_tap_seconds: Option<f32>,
    /// `on_volume(event)` as a living player's body centre goes into or out of
    /// a map volume: `event` is `#{ kind, player, id, priority, properties }`,
    /// `kind` being `enter` or `leave` and the rest the volume as `volumes_at`
    /// gives it. A player who dies or leaves the game leaves every volume.
    /// Delivered at the start of the next tick.
    #[serde(default)]
    pub on_volume: bool,
    /// `on_climb_end(player)` as a climb a rule started (`start_climb`)
    /// ends: the body is on the ledge. Delivered at the start of the next
    /// tick.
    #[serde(default)]
    pub on_climb_end: bool,
}
/// A function an Add-On offers others ([`Behaviour::exports`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportDef {
    /// The name callers use; the script function is `api_<name>`.
    pub name: String,
    /// How many arguments callers pass, 0 to [`MAX_EXPORT_ARGS`]; the
    /// function takes one more, the caller's id, first.
    #[serde(default)]
    pub args: u8,
}
/// Most arguments an exported function takes from its callers.
pub const MAX_EXPORT_ARGS: u8 = 6;
/// Most exports, events and listens one behaviour declares, each.
pub const MAX_INTEROP: usize = 64;
/// Whether `name` is an event another Add-On may listen for: `ns:event`
/// or `ns:*`, `ns` an Add-On id.
pub fn is_event_ref(name: &str) -> bool {
    name.split_once(':').is_some_and(|(ns, event)| {
        bri_package::id::namespace_problem(ns).is_none() && (event == "*" || identifier(event))
    })
}
/// A mini-game's own settings as these rules start them and bound them
/// ([`Behaviour::minigame_settings`]); what is left out stays v20's.
/// Seconds throughout, as the Mini-Game window shows them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MinigameSettingsDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Longest title, in characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_length: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respawn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respawn_range: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_respawn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_respawn_range: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brick_respawn: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brick_respawn_range: Option<[u32; 2]>,
    /// A brick respawn time of -1 keeps knocked-out bricks out until the
    /// next reset.
    #[serde(default)]
    pub brick_never: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_wand: Option<bool>,
    /// The five start tools, `""` for an empty slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout: Option<[String; 5]>,
}
impl MinigameSettingsDef {
    pub fn validate(&self) -> Result<()> {
        let range = |r: Option<[u32; 2]>, floor: u32, what: &str| -> Result<()> {
            if let Some([lo, hi]) = r {
                ensure!(
                    floor <= lo && lo <= hi && hi <= 999,
                    "minigame_settings: {what} runs {floor} to 999 seconds, low to high"
                );
            }
            Ok(())
        };
        range(self.respawn_range, 1, "respawn_range")?;
        range(self.vehicle_respawn_range, 0, "vehicle_respawn_range")?;
        range(self.brick_respawn_range, 0, "brick_respawn_range")?;
        if let Some(n) = self.title_length {
            ensure!(
                (1..=256).contains(&n),
                "minigame_settings: title_length is 1 to 256"
            );
        }
        if let Some(t) = &self.title {
            ensure!(
                !t.trim().is_empty()
                    && t.chars().count() <= self.title_length.unwrap_or(35) as usize
                    && !t.chars().any(char::is_control),
                "minigame_settings: title must fit its length"
            );
        }
        for (what, v) in [
            ("respawn", self.respawn),
            ("vehicle_respawn", self.vehicle_respawn),
            ("brick_respawn", self.brick_respawn),
        ] {
            ensure!(
                v.is_none_or(|v| v <= 999),
                "minigame_settings: {what} is at most 999"
            );
        }
        for item in self.loadout.iter().flatten() {
            ensure!(
                item.is_empty() || bri_package::id::is_content_ref(item, None),
                "minigame_settings: loadout item `{item}` is not a content id"
            );
        }
        Ok(())
    }
}
/// Most wrench event inputs one behaviour declares.
pub const MAX_BRICK_INPUTS: usize = 32;
/// Targets an Add-On's input may offer besides `Self`, the brick, with the
/// class each one is (`registerInputEvent`'s target list). `OwnerPlayer`
/// and `OwnerClient` are the brick owner's, while they are on the server;
/// `Player(Killer)` and `Client(Killer)` whoever killed the player an input
/// is about (`fire_game_input`'s `killer`).
pub const BRICK_INPUT_TARGETS: [(&str, &str); 7] = [
    ("Player", "Player"),
    ("Client", "GameConnection"),
    ("MiniGame", "MiniGame"),
    ("OwnerPlayer", "Player"),
    ("OwnerClient", "GameConnection"),
    ("Player(Killer)", "Player"),
    ("Client(Killer)", "GameConnection"),
];
/// A wrench event input: its name as builders pick it, and the targets its
/// rows may aim at besides the brick itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrickInputDef {
    pub name: String,
    #[serde(default)]
    pub targets: Vec<String>,
    /// One of the engine's inputs this one may follow
    /// (`onPlayerTouch`, `onActivate`): when a player sets that input off on
    /// a brick with rows on this one, the rules' `on_brick_input` decides
    /// whether this one runs too (Slayer's `onPlayerTouch(Team1)`). Needs
    /// the `brick_events` capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
}
impl BrickInputDef {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (3..=64).contains(&self.name.len())
                && self.name.starts_with("on")
                && self
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_()".contains(c)),
            "brick input `{}`: a name like onFlagPickedUp, 3 to 64 letters, digits, _ or ()",
            self.name
        );
        if let Some(follows) = &self.follows {
            ensure!(
                (3..=64).contains(&follows.len())
                    && follows.starts_with("on")
                    && follows.chars().all(|c| c.is_ascii_alphanumeric()),
                "brick input `{}`: follows `{follows}`, which is not an input name like onPlayerTouch",
                self.name
            );
        }
        for (i, t) in self.targets.iter().enumerate() {
            ensure!(
                BRICK_INPUT_TARGETS.iter().any(|(slot, _)| slot == t),
                "brick input `{}`: target `{t}` is not one of {}",
                self.name,
                BRICK_INPUT_TARGETS.map(|(s, _)| s).join(", ")
            );
            ensure!(
                !self.targets[..i].contains(t),
                "brick input `{}`: target `{t}` listed twice",
                self.name
            );
        }
        Ok(())
    }
}
/// Most wrench event targets one behaviour declares.
pub const MAX_BRICK_TARGETS: usize = 8;
/// Classes of the engine's own targets, which an Add-On target's class is
/// not.
const NATIVE_CLASSES: [&str; 6] = [
    "fxDTSBrick",
    "Player",
    "GameConnection",
    "MiniGame",
    "Projectile",
    "Vehicle",
];
/// A wrench event target an Add-On adds to the inputs: its name as
/// builders pick it (`Team(Client)`), the class of thing it stands for
/// (`Slayer_TeamSO`), which only this behaviour's outputs act on, and the
/// slot it is found from: `Self`, the brick, or one of
/// [`BRICK_INPUT_TARGETS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrickTargetDef {
    pub name: String,
    pub class: String,
    pub from: String,
    /// One line the wrench shows while a row aims at it, saying what it
    /// stands for ("The teams whose colour this brick is painted").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}
/// Longest brick target description, in characters.
pub const MAX_TARGET_DESCRIPTION: usize = 160;
impl BrickTargetDef {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=64).contains(&self.name.len())
                && self
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_()".contains(c))
                && self.name != "Self"
                && !BRICK_INPUT_TARGETS
                    .iter()
                    .chain(&[
                        ("Projectile", ""),
                        ("Bot", ""),
                        ("Driver", ""),
                        ("Ball", "")
                    ])
                    .any(|(slot, _)| slot.eq_ignore_ascii_case(&self.name)),
            "brick target `{}`: a name like Team(Client), 1 to 64 letters, digits, _ or (), \
             not one of the engine's own",
            self.name
        );
        ensure!(
            (1..=64).contains(&self.class.len())
                && self
                    .class
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !NATIVE_CLASSES
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(&self.class)),
            "brick target `{}`: class `{}` must be the Add-On's own, like Slayer_TeamSO",
            self.name,
            self.class
        );
        ensure!(
            self.from == "Self"
                || BRICK_INPUT_TARGETS
                    .iter()
                    .any(|(slot, _)| *slot == self.from),
            "brick target `{}`: from `{}` is not Self or one of {}",
            self.name,
            self.from,
            BRICK_INPUT_TARGETS.map(|(s, _)| s).join(", ")
        );
        ensure!(
            self.description.as_ref().is_none_or(|d| {
                !d.trim().is_empty()
                    && d.chars().count() <= MAX_TARGET_DESCRIPTION
                    && !d.chars().any(char::is_control)
            }),
            "brick target `{}`: a description is one line of 1 to {MAX_TARGET_DESCRIPTION} characters",
            self.name
        );
        Ok(())
    }
}
/// Most wrench event outputs one behaviour declares, and parameters one
/// output takes (the wrench's four).
pub const MAX_BRICK_OUTPUTS: usize = 32;
pub const MAX_OUTPUT_PARAMS: usize = 4;
/// The classes an Add-On's output may act on: what a row's target is.
pub const BRICK_OUTPUT_CLASSES: [&str; 4] = ["fxDTSBrick", "Player", "GameConnection", "MiniGame"];
/// A wrench event output: its name, the kind of thing it acts on, and the
/// parameters a builder fills in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrickOutputDef {
    pub name: String,
    /// One of [`BRICK_OUTPUT_CLASSES`], or the class of one of the
    /// behaviour's `brick_targets`.
    pub class: String,
    #[serde(default)]
    pub params: Vec<OutputParam>,
}
/// One field of an output row, as the wrench shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum OutputParam {
    /// A whole number from `min` to `max`.
    Int {
        min: i64,
        max: i64,
        default: i64,
    },
    /// A number from `min` to `max` in steps of `step`.
    Float {
        min: f32,
        max: f32,
        step: f32,
        default: f32,
    },
    Bool,
    /// Text of at most `max_length` characters in a box `width` wide.
    String {
        max_length: u32,
        width: i32,
    },
    /// A colour of the server's palette.
    PaintColor {
        default: u8,
    },
    /// One of named choices, each with the number the rules receive.
    List {
        items: Vec<(String, i64)>,
    },
    /// A vector at most `max_length` long.
    Vector {
        max_length: f32,
    },
}
impl OutputParam {
    fn valid(&self) -> bool {
        match self {
            Self::Int { min, max, default } => {
                min <= default && default <= max && *min >= -1_000_000 && *max <= 1_000_000
            }
            Self::Float {
                min,
                max,
                step,
                default,
            } => {
                [min, max, step, default].iter().all(|v| v.is_finite())
                    && min <= default
                    && default <= max
                    && *step > 0.
                    && *step <= 10_000.
            }
            Self::Bool | Self::PaintColor { .. } => true,
            Self::String { max_length, width } => *max_length <= 4096 && (0..=1024).contains(width),
            Self::List { items } => {
                !items.is_empty()
                    && items.len() <= 256
                    && items.iter().all(|(s, _)| !s.is_empty() && s.len() <= 128)
            }
            Self::Vector { max_length } => {
                max_length.is_finite() && *max_length > 0. && *max_length <= 10_000.
            }
        }
    }
}
impl BrickOutputDef {
    /// Checks the output; `classes` are the behaviour's own target classes
    /// it may act on besides [`BRICK_OUTPUT_CLASSES`].
    pub fn validate(&self, classes: &[&str]) -> Result<()> {
        ensure!(
            (1..=64).contains(&self.name.len())
                && self
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "brick output `{}`: a name like setTeamControl, 1 to 64 letters, digits or _",
            self.name
        );
        ensure!(
            BRICK_OUTPUT_CLASSES.contains(&self.class.as_str())
                || classes.contains(&self.class.as_str()),
            "brick output `{}`: class `{}` is not one of {} or a brick_targets class",
            self.name,
            self.class,
            BRICK_OUTPUT_CLASSES.join(", ")
        );
        ensure!(
            self.params.len() <= MAX_OUTPUT_PARAMS,
            "brick output `{}`: at most {MAX_OUTPUT_PARAMS} params",
            self.name
        );
        for p in &self.params {
            ensure!(
                p.valid(),
                "brick output `{}`: parameter {p:?} is out of range",
                self.name
            );
        }
        Ok(())
    }
}
/// Most touch zones one behaviour declares, and brick kinds one zone names.
pub const MAX_ZONES: usize = 16;
/// Most bodies one mini-game lists.
pub const MAX_MINIGAME_BODIES: usize = 4096;
/// Most commands one package declares.
pub const MAX_COMMANDS: usize = 4096;
/// Most state keys one behaviour declares, player and server-wide together.
pub const MAX_STATE_KEYS: usize = 4096;
/// Most extra script files one behaviour loads beside its main `script`.
pub const MAX_SCRIPT_MODULES: usize = 32;
pub const MAX_ZONE_KINDS: usize = 16;
/// A touch zone: the box over every brick of some kinds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneDef {
    /// Brick definitions (`namespace:brick/name` of this package or one it
    /// depends on, or `v20/brick/<datablock>`).
    pub bricks: Vec<String>,
    /// How far the box reaches above the brick's top, units. v20's
    /// `createTrigger` reached 0.2 above it.
    #[serde(default = "ZoneDef::default_above")]
    pub above: f32,
    /// How often the zone is checked, milliseconds: a Torque trigger's
    /// `tickPeriodMS` (100 unless the trigger's datablock says otherwise),
    /// 10 to 10000, rounded up to whole ticks.
    #[serde(default = "ZoneDef::default_period")]
    pub period_ms: u32,
    /// Also call `on_zone(player, brick, "tick")` for players staying in.
    #[serde(default)]
    pub ticks: bool,
    /// Also notice objects: every vehicle (any loose physics body: a
    /// car, a ball, a crate) whose box meets the zone calls
    /// `on_zone_object(object, brick, event)`, `object` its reference
    /// (`"vehicle:12"`), with the same events as players.
    #[serde(default)]
    pub objects: bool,
}
impl ZoneDef {
    fn default_above() -> f32 {
        0.2
    }
    fn default_period() -> u32 {
        100
    }
    /// The check period in ticks (120 a second), at least one.
    pub fn period_ticks(&self) -> u32 {
        Self::ticks_of(self.period_ms)
    }
    /// `period_ms` in ticks, at least one.
    pub fn ticks_of(period_ms: u32) -> u32 {
        (period_ms * 120).div_ceil(1000).max(1)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.bricks.is_empty() && self.bricks.len() <= MAX_ZONE_KINDS,
            "a zone names 1 to {MAX_ZONE_KINDS} brick kinds"
        );
        for b in &self.bricks {
            ensure!(
                bri_package::id::is_content_ref(b, Some("brick")) || b.starts_with("v20/brick/"),
                "zone brick `{b}` is not a brick id"
            );
        }
        ensure!(
            self.above.is_finite() && (0.0..=64.0).contains(&self.above),
            "a zone's `above` must be 0 to 64"
        );
        ensure!(
            (10..=10_000).contains(&self.period_ms),
            "a zone's period_ms must be 10 to 10000"
        );
        Ok(())
    }
}
/// Farthest a command's `aim_reach` looks: the New Duplicator selected
/// bricks up to 1000 units away.
pub const MAX_AIM_REACH: f32 = 1000.0;
/// Decisions the engine owns the mechanism for and asks packages about.
pub const POLICIES: &[&str] = &[
    // A dead player asking to come back.
    "respawn", // Any command that builds (plant, paint, wand, wrench edits).
    "build",
    // Taking a tool, spray can or FX can into the hand, or putting it away
    // (`serverCmdUseTool`, `serverCmdUnUseTool`, `serverCmdUseSprayCan`,
    // `serverCmdUseFXCan`).
    "equip",
    // The light key (`serverCmdLight`).
    "light",
    // `/suicide` and its key (`serverCmdSuicide`).
    "suicide",
    // An administrator's F7 and F8 (`serverCmdDropPlayerAtCamera`,
    // `serverCmdDropCameraAtPlayer`).
    "admin_camera",
];
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDef {
    /// Command name; the script function is `cmd_<name>`.
    pub name: String,
    /// Argument types, in order: `int`, `float`, `string` or `bool`.
    #[serde(default)]
    pub args: Vec<ArgType>,
    /// When set, the engine resolves the caller's aim against bricks up to
    /// this distance (at most [`MAX_AIM_REACH`]) and passes the hit to the
    /// script as `aim()`.
    #[serde(default)]
    pub aim_reach: Option<f32>,
    /// Minimum ticks between two uses by one player.
    #[serde(default)]
    pub cooldown_ticks: u32,
    /// Only administrators may send it.
    #[serde(default)]
    pub admin: bool,
    /// Dead players may send it too (a spectator vote, a class pick). By
    /// default only living players can (stress campaign W4: preconditions
    /// are declared, never left to each handler).
    #[serde(default)]
    pub while_dead: bool,
    /// Only an image runs it (a state, jet, light, cancel or wheel command
    /// of the held image): typed in chat or sent from a HUD it is refused,
    /// so players cannot type a gun's `/fire` or `/reload`.
    #[serde(default)]
    pub tool_only: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgType {
    Int,
    Float,
    String,
    Bool,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSchema {
    /// Keys every player has, with defaults. Stored per durable player.
    #[serde(default)]
    pub player: BTreeMap<String, StateKey>,
    /// Server-wide keys.
    #[serde(default)]
    pub global: BTreeMap<String, StateKey>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateKey {
    pub default: serde_json::Value,
    /// Explicit read-only export to other server Add-Ons through `state_of`.
    /// Independent of which clients receive this value; private by default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exported: bool,
    /// Which clients receive the value. HUD panels may bind only visible
    /// keys.
    #[serde(default)]
    pub visible: Visible,
    /// Saved by the host and restored after a restart.
    #[serde(default = "yes")]
    pub persist: bool,
    /// A server-wide map from mini-game id (as text) to that game's value:
    /// a game's entry saves with a build saved by whoever runs it and comes
    /// back under the game the build loads into (Slayer's fly-through path,
    /// kept beside its saved mini-game config). The rules remove a game's
    /// entry when it ends, as they keep it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_minigame: bool,
}
fn yes() -> bool {
    true
}
/// The audience of a state value: a player's secret (a hand of cards, a
/// unit's position under fog) is visible to that player alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visible {
    /// Stays on the server.
    #[default]
    Server,
    /// A player key sent only to the player it belongs to.
    Owner,
    /// Sent to every client.
    Everyone,
}
impl Behaviour {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == 1,
            "behaviour schema_version must be 1"
        );
        ensure!(
            self.modules.len() <= MAX_SCRIPT_MODULES,
            "at most {MAX_SCRIPT_MODULES} modules"
        );
        let mut files = std::collections::BTreeSet::from([&self.script]);
        for m in &self.modules {
            ensure!(files.insert(m), "script file `{m}` is listed twice");
        }
        ensure!(
            self.commands.len() <= MAX_COMMANDS,
            "{} commands is over the limit of {MAX_COMMANDS}",
            self.commands.len()
        );
        ensure!(self.zones.len() <= MAX_ZONES, "at most {MAX_ZONES} zones");
        for z in &self.zones {
            z.validate()?;
        }
        let mut names = std::collections::BTreeSet::new();
        for c in &self.commands {
            ensure!(
                identifier(&c.name),
                "command name `{}` must be lowercase a-z, 0-9, _",
                c.name
            );
            ensure!(names.insert(&c.name), "duplicate command `{}`", c.name);
            ensure!(
                c.args.len() <= 8,
                "command `{}` has more than 8 arguments",
                c.name
            );
            if let Some(reach) = c.aim_reach {
                ensure!(
                    reach.is_finite() && (0.0..=MAX_AIM_REACH).contains(&reach),
                    "aim_reach must be 0 to {MAX_AIM_REACH}"
                );
            }
        }
        for (key, def) in self.state.player.iter().chain(&self.state.global) {
            ensure!(
                identifier(key),
                "state key `{key}` must be lowercase a-z, 0-9, _"
            );
            crate::state::check_value(&def.default)?;
        }
        if let Some(m) = &self.minigame_settings {
            m.validate()?;
        }
        ensure!(
            self.on_brick.len() <= 64,
            "on_brick lists at most 64 brick kinds"
        );
        for kind in &self.on_brick {
            ensure!(
                kind == "*"
                    || bri_package::id::is_content_ref(kind, Some("brick"))
                    || kind.starts_with("v20/brick/"),
                "on_brick: `{kind}` is not a brick kind or *"
            );
        }
        ensure!(
            self.on_brick_activate.len() <= 64,
            "on_brick_activate lists at most 64 brick kinds"
        );
        for kind in &self.on_brick_activate {
            ensure!(
                kind == "*"
                    || bri_package::id::is_content_ref(kind, Some("brick"))
                    || kind.starts_with("v20/brick/"),
                "on_brick_activate: `{kind}` is not a brick kind or *"
            );
        }
        ensure!(
            self.command_cooldown_ticks <= 120 * 60,
            "command_cooldown_ticks is at most a minute"
        );
        ensure!(
            self.exports.len() <= MAX_INTEROP
                && self.events.len() <= MAX_INTEROP
                && self.listens.len() <= MAX_INTEROP,
            "at most {MAX_INTEROP} exports, events and listens each"
        );
        for (i, e) in self.exports.iter().enumerate() {
            ensure!(
                identifier(&e.name),
                "export name `{}` must be lowercase a-z, 0-9, _",
                e.name
            );
            ensure!(
                e.args <= MAX_EXPORT_ARGS,
                "export `{}` takes at most {MAX_EXPORT_ARGS} arguments",
                e.name
            );
            ensure!(
                !self.exports[..i].iter().any(|o| o.name == e.name),
                "export `{}` declared twice",
                e.name
            );
        }
        for (i, name) in self.events.iter().enumerate() {
            ensure!(
                identifier(name),
                "event name `{name}` must be lowercase a-z, 0-9, _"
            );
            ensure!(
                !self.events[..i].contains(name),
                "event `{name}` declared twice"
            );
        }
        for name in &self.listens {
            ensure!(
                is_event_ref(name),
                "listens: `{name}` is not `add-on:event` or `add-on:*`"
            );
        }
        for (i, policy) in self.policies.iter().enumerate() {
            ensure!(
                POLICIES.contains(&policy.as_str()),
                "unknown policy `{policy}`; known: {}",
                POLICIES.join(", ")
            );
            ensure!(
                !self.policies[..i].contains(policy),
                "policy `{policy}` listed twice"
            );
        }
        ensure!(
            self.settings.len() <= bri_package::setting::MAX_SETTINGS,
            "at most {} settings",
            bri_package::setting::MAX_SETTINGS
        );
        ensure!(self.setting_items.len() <= 16, "at most 16 setting_items");
        let mut keys = std::collections::BTreeSet::new();
        for def in &self.settings {
            def.validate().map_err(anyhow::Error::msg)?;
            ensure!(
                keys.insert(&def.key),
                "setting `{}` declared twice",
                def.key
            );
        }
        for def in &self.settings {
            if let Some(when) = &def.shown_when {
                ensure!(
                    when.setting.contains(':') || keys.contains(&when.setting),
                    "setting `{}`: shown_when names `{}`, which is not one of these settings",
                    def.key,
                    when.setting
                );
            }
        }
        if let Some(when) = &self.teams_shown_when {
            ensure!(
                bri_package::setting::is_setting_ref(&when.setting)
                    && when.validate().is_ok()
                    && (when.setting.contains(':') || keys.contains(&when.setting)),
                "teams_shown_when names one of these settings and 1 to {} values it is or is not",
                bri_package::setting::MAX_ITEMS
            );
        }
        for more in &self.setting_items {
            more.validate().map_err(anyhow::Error::msg)?;
        }
        ensure!(
            self.brick_inputs.len() <= MAX_BRICK_INPUTS,
            "at most {MAX_BRICK_INPUTS} brick_inputs"
        );
        for (i, input) in self.brick_inputs.iter().enumerate() {
            input.validate()?;
            ensure!(
                !self.brick_inputs[..i]
                    .iter()
                    .any(|o| o.name.eq_ignore_ascii_case(&input.name)),
                "brick input `{}` declared twice",
                input.name
            );
        }
        ensure!(
            self.core_brick_inputs.len() <= MAX_BRICK_INPUTS,
            "at most {MAX_BRICK_INPUTS} core_brick_inputs"
        );
        for (i, name) in self.core_brick_inputs.iter().enumerate() {
            ensure!(
                !name.is_empty() && name.len() <= 48 && !name.chars().any(char::is_control),
                "core_brick_inputs holds short event input names"
            );
            ensure!(
                !self.core_brick_inputs[..i]
                    .iter()
                    .any(|o| o.eq_ignore_ascii_case(name)),
                "core brick input `{name}` declared twice"
            );
            ensure!(
                !self
                    .brick_inputs
                    .iter()
                    .any(|o| o.name.eq_ignore_ascii_case(name)),
                "core brick input `{name}` is already this Add-On's own brick_input"
            );
        }
        ensure!(
            self.brick_outputs.len() <= MAX_BRICK_OUTPUTS,
            "at most {MAX_BRICK_OUTPUTS} brick_outputs"
        );
        ensure!(
            self.brick_targets.len() <= MAX_BRICK_TARGETS,
            "at most {MAX_BRICK_TARGETS} brick_targets"
        );
        for (i, target) in self.brick_targets.iter().enumerate() {
            target.validate()?;
            ensure!(
                !self.brick_targets[..i]
                    .iter()
                    .any(|o| o.name.eq_ignore_ascii_case(&target.name)),
                "brick target `{}` declared twice",
                target.name
            );
        }
        let classes: Vec<&str> = self
            .brick_targets
            .iter()
            .map(|t| t.class.as_str())
            .collect();
        for (i, output) in self.brick_outputs.iter().enumerate() {
            output.validate(&classes)?;
            ensure!(
                !self.brick_outputs[..i]
                    .iter()
                    .any(|o| o.class == output.class && o.name.eq_ignore_ascii_case(&output.name)),
                "brick output `{}` declared twice for {}",
                output.name,
                output.class
            );
        }
        for (key, def) in &self.state.global {
            ensure!(
                def.visible != Visible::Owner,
                "server-wide key `{key}` has no owner; use \"everyone\" or \"server\""
            );
            ensure!(
                !def.per_minigame || def.default.as_object().is_some_and(|m| m.is_empty()),
                "per-mini-game key `{key}` is a map by mini-game id: its default is {{}}"
            );
        }
        for (key, def) in &self.state.player {
            ensure!(
                !def.per_minigame,
                "player key `{key}` cannot be per mini-game; make it server-wide"
            );
        }
        let keys = self.state.player.len() + self.state.global.len();
        ensure!(
            keys <= MAX_STATE_KEYS,
            "{keys} state keys is over the limit of {MAX_STATE_KEYS}"
        );
        if let Some(over) = self.undo_confirm_over {
            ensure!(
                (1..=1_000_000).contains(&over),
                "undo_confirm_over must be 1 to 1000000"
            );
        }
        if let Some(window) = self.double_tap_seconds {
            ensure!(
                (0.05..=2.0).contains(&window),
                "double_tap_seconds must be 0.05 to 2"
            );
        }
        if let Some(interval) = self.tick_interval {
            ensure!(
                (1..=12_000).contains(&interval),
                "tick_interval must be 1 to 12000"
            );
        }
        Ok(())
    }
}

/// A game mode: a named choice in Start Game that says which Add-Ons run
/// and, optionally, on which map. Like a v21 gamemode, it is data: the
/// Add-Ons it names bring the rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameMode {
    pub schema_version: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// A world an included Add-On provides (`package:world/name`) or a base
    /// game map id. None lets the host pick any base map.
    #[serde(default)]
    pub map: Option<String>,
    /// Package ids that run: the mode's own package or its dependencies,
    /// so turning the mode on turns them on. An optional dependency runs
    /// only while it is enabled.
    pub add_ons: Vec<String>,
    /// The mode's own mini-game, as v21 gamemodes had: the server runs it,
    /// every player is in it from joining, and nobody can start, join or
    /// leave another. None leaves mini-games to the players.
    #[serde(default)]
    pub minigame: Option<ModeMiniGame>,
}
/// A game mode's mini-game settings, the Mini-Game dialog's fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ModeMiniGame {
    /// Shown in the mini-game list; the mode's name when empty.
    pub title: String,
    /// Up to five items, by id (`v20.weapon.gunitem`, `package:weapon/name`).
    /// Add-Ons can hand out more in `on_loadout`.
    pub loadout: Vec<String>,
    /// The body every player gets (`v20.player.<datablock>` or a package
    /// archetype); the Standard Player when empty.
    pub player_type: String,
    pub respawn_seconds: f32,
    pub brick_respawn_seconds: f32,
    pub vehicle_respawn_seconds: f32,
    pub points_kill_player: i32,
    pub points_kill_self: i32,
    pub points_die: i32,
    pub points_break_brick: i32,
    pub points_plant_brick: i32,
    pub falling_damage: bool,
    pub weapon_damage: bool,
    pub self_damage: bool,
    pub vehicle_damage: bool,
    /// Whether weapons break the game's bricks (the world's own, and every
    /// player's with `use_all_players_bricks`).
    pub brick_damage: bool,
    pub building: bool,
    pub painting: bool,
    pub use_all_players_bricks: bool,
    /// Bodies a player may pick for themselves with `/body`, besides
    /// `player_type` (archetype ids, as `player_type`).
    pub bodies: Vec<String>,
    /// A player who picks a body (a brick event, `/body`) respawns as it.
    /// On by default; a mode that forces its bodies turns it off.
    pub keep_chosen_body: bool,
    /// Seconds a new life cannot be hurt until the player fires (v20's
    /// 2.5); 0 turns spawn protection off.
    pub spawn_protection_seconds: f32,
    /// Seconds a spawned vehicle may stand empty before it goes back to
    /// its spawn brick; 0 never. Left out, each vehicle's own
    /// `return_seconds`.
    pub vehicle_return_seconds: Option<f32>,
    /// Seconds a dead player's view holds still on their body before they
    /// may look around it (0: at once, as v20).
    pub death_view_seconds: f32,
    /// A player who joins gets no body until the mode's rules release their
    /// spawn (`respawn(p)`); they wait as the dead do.
    pub hold_first_spawn: bool,
    /// Whether the game's chat and kill feed name bots (v20 does). Off, only
    /// humans are announced: bots joining, and kills with no human in them.
    pub announce_bots: bool,
}
impl Default for ModeMiniGame {
    fn default() -> Self {
        Self {
            title: String::new(),
            loadout: Vec::new(),
            player_type: String::new(),
            respawn_seconds: 5.0,
            brick_respawn_seconds: 30.0,
            vehicle_respawn_seconds: 5.0,
            points_kill_player: 1,
            points_kill_self: 0,
            points_die: 0,
            points_break_brick: 0,
            points_plant_brick: 0,
            falling_damage: true,
            weapon_damage: true,
            self_damage: true,
            vehicle_damage: true,
            brick_damage: true,
            building: true,
            painting: true,
            use_all_players_bricks: false,
            bodies: Vec::new(),
            keep_chosen_body: true,
            spawn_protection_seconds: 2.5,
            vehicle_return_seconds: None,
            death_view_seconds: 0.0,
            hold_first_spawn: false,
            announce_bots: true,
        }
    }
}
impl ModeMiniGame {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.title.chars().count() <= 35 && !self.title.chars().any(char::is_control),
            "minigame title must be at most 35 characters"
        );
        ensure!(
            self.loadout.len() <= 5,
            "a minigame loadout has at most 5 items"
        );
        for item in &self.loadout {
            ensure!(
                bri_package::id::is_content_ref(item, Some("weapon")),
                "minigame loadout item `{item}` is not an item id"
            );
        }
        ensure!(
            self.player_type.is_empty() || bri_package::id::is_content_ref(&self.player_type, None),
            "minigame player_type `{}` is not a player type id",
            self.player_type
        );
        ensure!(
            self.bodies.len() <= MAX_MINIGAME_BODIES,
            "a minigame lists {} bodies, over the limit of {MAX_MINIGAME_BODIES}",
            self.bodies.len()
        );
        for body in &self.bodies {
            ensure!(
                bri_package::id::is_content_ref(body, None),
                "minigame body `{body}` is not a player type id"
            );
        }
        ensure!(
            (1.0..=30.0).contains(&self.respawn_seconds),
            "respawn_seconds must be 1 to 30"
        );
        ensure!(
            (2.0..=300.0).contains(&self.brick_respawn_seconds),
            "brick_respawn_seconds must be 2 to 300"
        );
        ensure!(
            (0.0..=300.0).contains(&self.vehicle_respawn_seconds),
            "vehicle_respawn_seconds must be 0 to 300"
        );
        ensure!(
            (0.0..=60.0).contains(&self.spawn_protection_seconds),
            "spawn_protection_seconds must be 0 to 60"
        );
        ensure!(
            self.vehicle_return_seconds
                .is_none_or(|s| (0.0..=3600.0).contains(&s)),
            "vehicle_return_seconds must be 0 to 3600"
        );
        ensure!(
            (0.0..=30.0).contains(&self.death_view_seconds),
            "death_view_seconds must be 0 to 30"
        );
        Ok(())
    }
}
impl GameMode {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "mode schema_version must be 1");
        ensure!(text(&self.name, 48), "name must be 1 to 48 characters");
        ensure!(
            self.description.len() <= 512 && !self.description.chars().any(char::is_control),
            "description must be at most 512 characters on one line"
        );
        ensure!(
            self.map.as_ref().is_none_or(|m| text(m, 160)),
            "map must be a world id or a map id"
        );
        ensure!(self.add_ons.len() <= 64, "at most 64 add_ons");
        if let Some(minigame) = &self.minigame {
            minigame.validate()?;
        }
        for id in &self.add_ons {
            ensure!(
                bri_package::id::namespace_problem(id).is_none(),
                "add_ons entry `{id}` is not a package id"
            );
        }
        Ok(())
    }
}

/// A world made of chunks the package generates on demand. The engine owns
/// streaming, collision, replication and persistence of edits; the package
/// owns what a chunk contains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkWorld {
    pub schema_version: u32,
    /// Script function `fn(cx, cz)` returning `[[x, y, z, material], ...]`
    /// in voxel coordinates.
    pub generate: String,
    /// Voxels along a chunk's X and Z.
    pub chunk_voxels: u32,
    /// World units per voxel edge.
    pub voxel_size: f32,
    /// Brick definition drawn for each voxel.
    pub voxel_brick: String,
    /// Chunks kept generated around each player, in chunks.
    pub view_chunks: u32,
    /// The world ends this many chunks from the origin.
    pub radius_chunks: u32,
    /// Palette entries a voxel may use, indexed by the script's `material`.
    pub materials: Vec<Material>,
    /// Seed when the server owner gives none.
    #[serde(default)]
    pub seed: i64,
    /// A base-game map whose sky, light and ground the world stands on,
    /// until packages can provide environments of their own.
    #[serde(default = "default_environment")]
    pub environment: String,
}
fn default_environment() -> String {
    "v20/add-ons/map_slate/slate.mis".into()
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// Namespaced id, reported to scripts as a brick's tag.
    pub id: String,
    pub name: String,
    pub color: [f32; 4],
    /// Engine-side protection: operations cannot remove it.
    #[serde(default)]
    pub indestructible: bool,
    /// A package block (`namespace:block/name`) drawn on this material's
    /// voxels in place of `color`.
    #[serde(default)]
    pub block: Option<String>,
}
impl ChunkWorld {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "world schema_version must be 1");
        ensure!(
            identifier(&self.generate),
            "generate must name a script function"
        );
        ensure!(
            (1..=32).contains(&self.chunk_voxels),
            "chunk_voxels must be 1 to 32"
        );
        ensure!(
            self.voxel_size.is_finite() && (0.25..=16.0).contains(&self.voxel_size),
            "voxel_size must be 0.25 to 16"
        );
        ensure!(text(&self.voxel_brick, 256), "voxel_brick is required");
        ensure!(
            (1..=8).contains(&self.view_chunks),
            "view_chunks must be 1 to 8"
        );
        ensure!(
            (1..=256).contains(&self.radius_chunks),
            "radius_chunks must be 1 to 256"
        );
        ensure!(
            !self.materials.is_empty() && self.materials.len() <= 64,
            "1 to 64 materials"
        );
        for m in &self.materials {
            ensure!(
                bri_package::id::ContentId::parse(&m.id).is_ok(),
                "material id `{}` is not namespace:kind/name",
                m.id
            );
            ensure!(
                text(&m.name, 64) && color(&m.color),
                "material `{}` needs a name and a 0..1 RGBA color",
                m.id
            );
            ensure!(
                m.block
                    .as_ref()
                    .is_none_or(|b| bri_package::id::ContentId::parse(b).is_ok()),
                "material `{}`: block must be namespace:block/name",
                m.id
            );
        }
        Ok(())
    }
    pub fn chunk_size(&self) -> f32 {
        self.chunk_voxels as f32 * self.voxel_size
    }
}

/// A non-player actor kind. Its body is an engine character body; its
/// behaviour is the package's `think(entity)` function.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityKind {
    pub schema_version: u32,
    pub name: String,
    /// Model id (`namespace:model/name`) the clients draw.
    pub model: String,
    /// Script function `fn(entity)` run every `think_interval` ticks.
    pub think: String,
    pub think_interval: u32,
    /// Walking speed relative to a player.
    #[serde(default = "one")]
    pub speed: f32,
    /// Body scale relative to a player.
    #[serde(default = "one")]
    pub scale: f32,
    pub health: f32,
    /// Most live entities of this kind.
    pub max_alive: u32,
    /// The body's archetype (a package `archetype` id or v20's
    /// `v20.player.<datablock>`): how it moves and steers, whether a think
    /// or a player (`control`) drives it. Absent: a Blockhead's movement.
    #[serde(default)]
    pub archetype: Option<String>,
}
fn one() -> f32 {
    1.0
}
impl EntityKind {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "entity schema_version must be 1");
        ensure!(text(&self.name, 64), "entity name is required");
        ensure!(
            bri_package::id::ContentId::parse(&self.model).is_ok(),
            "model must be namespace:model/name"
        );
        ensure!(identifier(&self.think), "think must name a script function");
        ensure!(
            (1..=120).contains(&self.think_interval),
            "think_interval must be 1 to 120 ticks"
        );
        ensure!(
            self.speed.is_finite() && (0.0..=4.0).contains(&self.speed),
            "speed must be 0 to 4"
        );
        ensure!(
            self.scale.is_finite() && (0.2..=4.0).contains(&self.scale),
            "scale must be 0.2 to 4"
        );
        ensure!(
            self.health.is_finite() && self.health > 0.0 && self.health <= 100_000.0,
            "health must be positive"
        );
        ensure!(
            (1..=256).contains(&self.max_alive),
            "max_alive must be 1 to 256"
        );
        ensure!(
            self.archetype.as_ref().is_none_or(|a| text(a, 160)),
            "archetype must name an archetype"
        );
        Ok(())
    }
}

/// The damage multipliers of a crouched body (`crouch_damage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrouchDamageDef {
    /// On a direct hit.
    pub direct: f32,
    /// On any other damage.
    pub indirect: f32,
}

/// A player archetype: what a player is. It starts from `base` (an
/// archetype id; v20's standard player by default) and overrides only what
/// it names. `movement` takes any motor constant by name (`gravity`,
/// `forward`, `body`: `box` or `ball`, ...); the engine checks the result.
///
/// With `adjusts` it is no new archetype: it changes the named fields of one
/// of v20's own (`v20.player.playernojet`) for everyone while the Add-On is
/// on, as a v20 Add-On's `PlayerNoJet.maxStepHeight = 1.2;` did. Players of
/// other types are untouched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchetypeDef {
    pub schema_version: u32,
    /// Shown in menus; empty when players cannot pick it.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base: Option<String>,
    /// A v20 player type (`v20.player.<datablock>`) this changes in place.
    #[serde(default)]
    pub adjusts: Option<String>,
    #[serde(default)]
    pub movement: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub max_health: Option<f32>,
    #[serde(default)]
    pub energy_bar: Option<bool>,
    #[serde(default)]
    pub rideable: Option<bool>,
    #[serde(default)]
    pub can_ride: Option<bool>,
    /// Rider seats (`numMountPoints`, `mountNode`, `mountThread`), replacing
    /// the base's. A rideable archetype needs at least one to be mounted.
    #[serde(default)]
    pub mount_points: Option<Vec<MountPointDef>>,
    /// What a shot can meet of the body, one cylinder per bone with its
    /// damage multiplier, replacing the base's. Left out, the base's.
    #[serde(default)]
    pub hit_bones: Option<Vec<bri_content::hit_bones::HitBone>>,
    /// The bones where a crouched body's animation holds them, replacing the
    /// base's. Left out, the base's.
    #[serde(default)]
    pub hit_bones_crouched: Option<Vec<bri_content::hit_bones::HitBone>>,
    /// The bones where a body lying prone holds them, replacing the base's.
    /// Left out, the base's.
    #[serde(default)]
    pub hit_bones_prone: Option<Vec<bri_content::hit_bones::HitBone>>,
    /// Damage multipliers while the body is crouched, `direct` for direct
    /// hits and `indirect` for the rest, replacing the base's. v20's
    /// players take 2.1 and 0.75; `{"direct": 1, "indirect": 1}` makes
    /// crouching change nothing. Left out, the base's.
    #[serde(default)]
    pub crouch_damage: Option<CrouchDamageDef>,
    /// Model id the clients draw: a package model (`namespace:model/name`)
    /// or one of v20's shapes (`v20.shape.m` is the Blockhead).
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub camera_distance: Option<f32>,
    /// The view stays first person (v20 `firstPersonOnly`).
    #[serde(default)]
    pub first_person_only: Option<bool>,
    /// `thirdPersonOnly`.
    #[serde(default)]
    pub third_person_only: Option<bool>,
    /// The body's camera while it is active: `fov`, `eye_offset`, `bob`,
    /// weapon `sway` and the `third_person` pivot; replacing the base's.
    /// Left out, the stock camera.
    #[serde(default)]
    pub camera: Option<bri_content::camera::CameraProfile>,
    /// Whether it fires and uses items; `false` for a body that only
    /// waits (`PlayerData::onTrigger` doing nothing).
    #[serde(default)]
    pub uses_items: Option<bool>,
    /// Where the body holds items, sees from and sits (`right_hand`,
    /// `left_hand`, `eye`, `seat`), each a model node, an offset from the
    /// feet, or both; replacing the base's.
    #[serde(default)]
    pub sockets: Option<bri_content::body::Sockets>,
    /// The model's clip for each animation role (`idle`, `run`, `jump`,
    /// `aim_right`, `sit`, `death`...); replacing the base's. A role left
    /// out asks for the Blockhead's clip name, then falls back.
    #[serde(default)]
    pub animations: Option<bri_content::body::Animations>,
    /// Animation libraries the body links, as UE2 meshes link animation sets: asset ids
    /// (`package:asset/file.shape.json`) of shapes whose clips join the body's own, keyed by
    /// their original sequence names and matched without regard to case (`PlayAnim`'s rule).
    /// A clip the body has itself wins; an unknown library or a clip on a bone the body does
    /// not have is a fault of the Add-On, named in its health report.
    #[serde(default)]
    pub animation_libraries: Vec<String>,
    /// How the body composes crouched locomotion with the legacy crouch thread.
    #[serde(default)]
    pub crouch_composition: Option<bri_content::body::CrouchComposition>,
    /// The model's own death clips by the side the killing hit came from
    /// (`front`, `back`, `left`, `right`) and at random (`any`); replacing
    /// the base's.
    #[serde(default)]
    pub deaths: Option<bri_content::body::Deaths>,
    /// A body that goes limp when it dies, drawn on each screen only and
    /// replacing its death clip (see the content kinds document: `ragdoll`).
    #[serde(default)]
    pub ragdoll: Option<bri_content::body::Ragdoll>,
    /// The model's clip for each of its movement controller's intents
    /// (`{"11": "triple"}`), replacing the base's.
    #[serde(default)]
    pub intent_clips: Option<BTreeMap<u8, String>>,
    /// A sound of this Add-On heard where the body is each time its
    /// controller changes to that intent, replacing the base's.
    #[serde(default)]
    pub intent_sounds: Option<BTreeMap<u8, String>>,
    /// The speed (units/s) at which each locomotion role's clip plays at
    /// 1x (`run`, `back`, `side`, `crouch_run`...), replacing the base's.
    #[serde(default)]
    pub ground_speeds: Option<bri_content::body::GroundSpeeds>,
    /// The fastest a locomotion clip plays for its speed (v20's
    /// `maxTimeScale`, 1.5).
    #[serde(default)]
    pub max_time_scale: Option<f32>,
    /// Seconds a thread action a rule starts or ends blends from the pose
    /// before it (AA's `BlendChangeTime`, .25); 0 cuts as v20 does, 0 to 2.
    #[serde(default)]
    pub action_blend: Option<f32>,
    /// How the ground locomotion clip is picked: `torque` (v20) or `ue2_four_way` (Army Ops).
    #[serde(default)]
    pub locomotion_pick: Option<bri_content::body::LocomotionPick>,
    /// Seconds a dead body lies before it is gone (v20's 5), 0 to 600.
    #[serde(default)]
    pub corpse_seconds: Option<f32>,
    /// The body lies until its player spawns again, whatever `corpse_seconds` says.
    #[serde(default)]
    pub corpse_stays: Option<bool>,
    /// The last of those seconds the body fades out over, instead of
    /// vanishing in a puff; 0 to `corpse_seconds`.
    #[serde(default)]
    pub corpse_fade: Option<f32>,
    /// Its own movement rules: a `controller` this Add-On or one it
    /// depends on provides (`namespace:controller/name`).
    #[serde(default)]
    pub controller: Option<String>,
    /// Its own jump, pain and death sounds, each an `AudioProfile` name
    /// (an empty one plays nothing); one left out keeps the base's.
    #[serde(default)]
    pub sounds: ArchetypeSounds,
}
/// [`ArchetypeDef::sounds`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchetypeSounds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death: Option<String>,
    /// Footfall sounds, one picked each step (at most 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footsteps: Vec<String>,
    /// Footfall sounds by the surface kind underfoot (`dirt`, `metal`; a
    /// map material's `bri_surface`), in place of `footsteps` on that kind.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, Vec<String>>,
    /// Ground between footfalls in units (0.25 to 32); none is 1.1 times
    /// the body's standing height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stride: Option<f32>,
    /// The sound of landing from a fall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<String>,
    /// Held propulsion sound, driven by accepted jetting rather than input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jet: Option<String>,
    /// With no `land` sound, landing sounds like a footfall on the surface
    /// underfoot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub land_on_surface: bool,
    /// Sounds tied to a clip by its name: the sound plays at the body once
    /// the clip has run `seconds` (at most 32 clips; 0 to 60 s).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clips: BTreeMap<String, ClipSoundDef>,
    /// Footfalls its clips mark, by clip name, in place of the stride timer
    /// (see the content kinds document: `steps`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub steps: BTreeMap<String, Vec<StepEventDef>>,
    /// Frames a second of the clips, for steps marked by `frame`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f32>,
    /// How loud each marked footfall is to bots, 0 to 1 (see the content
    /// kinds document: `step_noise`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_noise: Option<f32>,
    /// The noise of landing from a fall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land_noise: Option<LandNoiseDef>,
    /// A sound for entering each posture (`stand`, `crouch`, `prone`, `climb`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub postures: BTreeMap<String, String>,
    /// Taking off in a jump sounds like a footfall on the surface underfoot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takeoff_on_surface: bool,
    /// What a footfall leaves on a surface kind (`*` for any other): dust
    /// and a mark (see the content kinds document: `contacts`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contacts: BTreeMap<String, FootContactDef>,
    /// Footfalls of their own in a posture (`prone`), in place of
    /// `footsteps` and `surfaces` there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub posture_steps: BTreeMap<String, PostureStepsDef>,
}
/// [`ArchetypeSounds::posture_steps`]: one posture's `footsteps` and
/// `surfaces`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostureStepsDef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footsteps: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, Vec<String>>,
}
/// [`ArchetypeSounds::land_noise`]: `factor` times the speed fallen over the
/// larger of the body's jump speed and `jump_floor`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandNoiseDef {
    pub factor: f32,
    pub jump_floor: f32,
}
/// [`ArchetypeSounds::contacts`]: what a footfall leaves on one surface kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootContactDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decal: Option<FootDecalDef>,
}
/// [`FootContactDef::decal`]: a footprint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootDecalDef {
    pub texture: String,
    /// Across, in units at scale 1: 0.02 to 4.
    pub size: f32,
    /// Seconds it stays: 0.5 to 600.
    pub seconds: f32,
    /// Colour and opacity, each 0 to 1; white by default.
    #[serde(default = "FootDecalDef::white")]
    pub color: [f32; 4],
}
impl FootDecalDef {
    fn white() -> [f32; 4] {
        [1.0; 4]
    }
}
/// [`ArchetypeSounds::steps`]: one footfall of a clip, by `seconds` or `frame`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepEventDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<u32>,
    /// The body node that lands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foot: Option<String>,
    /// Another sound source in place of the surface's footfall. The footfall
    /// is heard at `volume` (0 to 4) times its own out to `radius`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// How loud the mark is to bots, 0 to 1, in place of `step_noise`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<f32>,
}
/// [`ArchetypeSounds::clips`]: a sound at a moment of a clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSoundDef {
    pub sound: String,
    pub seconds: f32,
}
/// One rider seat: the model node riders follow, its rest position from
/// the feet (facing -Z, at scale 1) and the rider's action (`root`, `sit`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountPointDef {
    pub node: String,
    pub position: [f32; 3],
    #[serde(default = "root_pose")]
    pub pose: String,
}
fn root_pose() -> String {
    "root".into()
}
impl ArchetypeDef {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == 1,
            "archetype schema_version must be 1"
        );
        ensure!(
            self.name.is_empty() || text(&self.name, 64),
            "archetype name must be at most 64 printable characters"
        );
        ensure!(
            self.movement.len() <= 64 && self.movement.keys().all(|k| identifier(k)),
            "movement names motor constants"
        );
        ensure!(
            self.model.as_ref().is_none_or(|m| text(m, 160)),
            "model must be a model id"
        );
        if let Some(crouch) = self.crouch_damage {
            ensure!(
                [crouch.direct, crouch.indirect]
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=100.0).contains(v)),
                "crouch_damage multipliers are between 0 and 100"
            );
        }
        for (name, bones) in [
            ("hit_bones", &self.hit_bones),
            ("hit_bones_crouched", &self.hit_bones_crouched),
            ("hit_bones_prone", &self.hit_bones_prone),
        ] {
            if let Some(bones) = bones {
                ensure!(
                    bones.len() <= bri_content::hit_bones::MAX_HIT_BONES,
                    "{name} names up to {} bones",
                    bri_content::hit_bones::MAX_HIT_BONES
                );
                for bone in bones {
                    bone.validate()?;
                }
            }
        }
        if let Some(sockets) = &self.sockets {
            sockets.validate()?;
        }
        if let Some(animations) = &self.animations {
            bri_content::body::validate_animations(animations)?;
        }
        ensure!(
            self.animation_libraries.len() <= 8
                && self
                    .animation_libraries
                    .iter()
                    .all(|l| text(l, 160) && l.contains(":asset/")),
            "animation_libraries names up to 8 asset ids (`package:asset/file.shape.json`)"
        );
        ensure!(
            [&self.intent_clips, &self.intent_sounds]
                .into_iter()
                .flatten()
                .all(|m| m.len() <= 64 && m.values().all(|v| text(v, 160))),
            "intent_clips and intent_sounds name up to 64 clips and sounds"
        );
        if let Some(speeds) = &self.ground_speeds {
            bri_content::body::validate_ground_speeds(speeds)?;
        }
        if let Some(deaths) = &self.deaths {
            deaths.validate()?;
        }
        if let Some(ragdoll) = &self.ragdoll {
            ragdoll.validate()?;
        }
        ensure!(
            self.max_time_scale
                .is_none_or(|v| v.is_finite() && (0.1..=16.0).contains(&v)),
            "max_time_scale must be 0.1 to 16"
        );
        ensure!(
            self.action_blend
                .is_none_or(|v| v.is_finite() && (0.0..=2.0).contains(&v)),
            "action_blend must be 0 to 2"
        );
        ensure!(
            self.corpse_seconds.is_none_or(
                |v| v.is_finite() && (0.0..=bri_content::body::MAX_CORPSE_SECONDS).contains(&v)
            ),
            "corpse_seconds must be 0 to {}",
            bri_content::body::MAX_CORPSE_SECONDS
        );
        ensure!(
            self.corpse_fade.is_none_or(|v| v.is_finite() && v >= 0.0),
            "corpse_fade must be 0 or more"
        );
        if let Some(camera) = &self.camera {
            camera.validate()?;
        }
        ensure!(
            self.controller.as_ref().is_none_or(|c| text(c, 160)),
            "controller must be a controller id"
        );
        ensure!(
            [
                &self.sounds.jump,
                &self.sounds.pain,
                &self.sounds.death,
                &self.sounds.land,
                &self.sounds.jet
            ]
            .into_iter()
            .flatten()
            .all(|s| s.is_empty() || text(s, 128)),
            "sounds name sound profiles"
        );
        ensure!(
            self.sounds.footsteps.len() <= 8 && self.sounds.footsteps.iter().all(|s| text(s, 128)),
            "sounds.footsteps names 1 to 8 sound profiles"
        );
        ensure!(
            self.sounds.surfaces.len() <= 16
                && self.sounds.surfaces.iter().all(|(kind, ids)| {
                    bri_content::surface::valid_name(kind)
                        && (1..=8).contains(&ids.len())
                        && ids.iter().all(|s| text(s, 128))
                }),
            "sounds.surfaces names up to 16 surface kinds, each with 1 to 8 sound profiles"
        );
        ensure!(
            self.sounds.posture_steps.len() <= 4
                && self.sounds.posture_steps.iter().all(|(posture, p)| {
                    ["stand", "crouch", "prone", "climb"].contains(&posture.as_str())
                        && p.footsteps.len() <= 8
                        && p.footsteps.iter().all(|s| text(s, 128))
                        && p.surfaces.len() <= 16
                        && p.surfaces.iter().all(|(kind, ids)| {
                            bri_content::surface::valid_name(kind)
                                && (1..=8).contains(&ids.len())
                                && ids.iter().all(|s| text(s, 128))
                        })
                }),
            "sounds.posture_steps names up to 4 postures (stand, crouch, prone, climb), each with up to 8 footsteps and up to 16 surface kinds of 1 to 8 sound profiles"
        );
        ensure!(
            self.sounds
                .step_noise
                .is_none_or(|n| n.is_finite() && (0.0..=1.0).contains(&n))
                && self.sounds.land_noise.as_ref().is_none_or(|l| {
                    l.factor.is_finite()
                        && (0.0..=10.0).contains(&l.factor)
                        && l.jump_floor.is_finite()
                        && l.jump_floor > 0.0
                }),
            "sounds.step_noise is 0 to 1; sounds.land_noise has a factor of 0 to 10 and a positive jump_floor"
        );
        ensure!(
            self.sounds.postures.len() <= 3
                && self.sounds.postures.iter().all(|(posture, sound)| {
                    ["stand", "crouch", "prone", "climb"].contains(&posture.as_str())
                        && text(sound, 128)
                }),
            "sounds.postures names stand, crouch or prone, each with a sound profile"
        );
        ensure!(
            self.sounds.contacts.len() <= 17
                && self.sounds.contacts.iter().all(|(kind, c)| {
                    (kind == "*" || bri_content::surface::valid_name(kind))
                        && c.effect.as_ref().is_none_or(|e| text(e, 128))
                        && c.decal.as_ref().is_none_or(|d| {
                            text(&d.texture, 128)
                                && d.size.is_finite()
                                && (0.02..=4.0).contains(&d.size)
                                && d.seconds.is_finite()
                                && (0.5..=600.0).contains(&d.seconds)
                                && d.color
                                    .iter()
                                    .all(|c| c.is_finite() && (0.0..=1.0).contains(c))
                        })
                }),
            "sounds.contacts names up to 17 surface kinds (or `*`), each with an effect and a decal of size 0.02 to 4, 0.5 to 600 seconds, colour 0 to 1"
        );
        ensure!(
            self.sounds
                .stride
                .is_none_or(|s| s.is_finite() && (0.25..=32.0).contains(&s)),
            "sounds.stride must be 0.25 to 32 units"
        );
        ensure!(
            self.sounds.clips.len() <= 32
                && self.sounds.clips.iter().all(|(clip, c)| {
                    text(clip, 64)
                        && text(&c.sound, 128)
                        && c.seconds.is_finite()
                        && (0.0..=60.0).contains(&c.seconds)
                }),
            "sounds.clips names up to 32 clips, each with a sound profile and 0 to 60 seconds"
        );
        if let Some(stock) = &self.adjusts {
            ensure!(
                stock.starts_with("v20.player.") && text(stock, 160),
                "adjusts names one of v20's player types (v20.player.<datablock>)"
            );
            ensure!(
                self.base.is_none() && self.name.is_empty(),
                "an adjustment has no base or name of its own"
            );
        }
        Ok(())
    }
}

/// A PNG texture's size, read from its header: clients decode it, the
/// package loader only checks it is a PNG of a drawable size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
}
impl Texture {
    pub const MAX_EDGE: u32 = 4096;
    /// A wide HUD atlas can preserve its frames without allowing an
    /// arbitrarily large decoded image.
    pub const MAX_PIXELS: u64 = 4 * 1024 * 1024;
    pub fn read(bytes: &[u8]) -> Result<Self> {
        const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        ensure!(
            bytes.len() >= 24 && bytes[..8] == SIGNATURE && &bytes[12..16] == b"IHDR",
            "a texture must be a PNG image"
        );
        let edge = |at: usize| {
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let (width, height) = (edge(16), edge(20));
        ensure!(
            (1..=Self::MAX_EDGE).contains(&width) && (1..=Self::MAX_EDGE).contains(&height),
            "a texture is 1 to {} pixels on each edge, not {width}x{height}",
            Self::MAX_EDGE
        );
        ensure!(
            u64::from(width) * u64::from(height) <= Self::MAX_PIXELS,
            "a texture exceeds the decoded pixel budget"
        );
        Ok(Self { width, height })
    }
}

/// One face of a block: a texture id, or a flipbook of texture ids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FaceLook {
    Texture(String),
    Flipbook(Flipbook),
}
/// Frames shown in turn at `fps`; `once` holds the last frame instead of
/// looping (a crack that spreads, then stays).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flipbook {
    pub frames: Vec<String>,
    pub fps: f32,
    #[serde(default)]
    pub once: bool,
}
impl FaceLook {
    /// Every texture id this face uses.
    pub fn textures(&self) -> impl Iterator<Item = &String> {
        match self {
            Self::Texture(t) => std::slice::from_ref(t).iter(),
            Self::Flipbook(f) => f.frames.iter(),
        }
    }
    /// The texture shown `seconds` after the face began showing.
    pub fn frame(&self, seconds: f32) -> &str {
        match self {
            Self::Texture(t) => t,
            Self::Flipbook(f) => {
                let n = f.frames.len();
                let i = (seconds.max(0.0) * f.fps) as usize;
                let i = if f.once { i.min(n - 1) } else { i % n };
                &f.frames[i]
            }
        }
    }
    fn validate(&self) -> Result<()> {
        if let Self::Flipbook(f) = self {
            ensure!(
                (1..=64).contains(&f.frames.len()),
                "a flipbook has 1 to 64 frames"
            );
            ensure!(
                f.fps.is_finite() && (0.5..=60.0).contains(&f.fps),
                "a flipbook runs at 0.5 to 60 fps"
            );
        }
        for t in self.textures() {
            ensure!(
                bri_package::id::ContentId::parse(t).is_ok(),
                "`{t}` must be a texture id, namespace:texture/name"
            );
        }
        Ok(())
    }
}
/// Faces by name: `all`, `side` (the four walls), or one of `top`,
/// `bottom`, `north`, `south`, `east`, `west`. The most specific wins.
pub type Faces = BTreeMap<String, FaceLook>;
pub const FACE_NAMES: [&str; 8] = [
    "all", "side", "top", "bottom", "north", "south", "east", "west",
];
/// A block: what each face shows, and named states that replace some faces
/// (a dig tool sets `cracking`, the server's rules decide).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockDef {
    pub schema_version: u32,
    pub name: String,
    pub faces: Faces,
    #[serde(default)]
    pub states: BTreeMap<String, Faces>,
}
impl BlockDef {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "block schema_version must be 1");
        ensure!(text(&self.name, 64), "block name is required");
        ensure!(self.states.len() <= 32, "a block has at most 32 states");
        for (state, faces) in std::iter::once(("", &self.faces))
            .chain(self.states.iter().map(|(k, v)| (k.as_str(), v)))
        {
            ensure!(
                state.is_empty() || identifier(state),
                "state `{state}` must be an identifier"
            );
            for (face, look) in faces {
                ensure!(
                    FACE_NAMES.contains(&face.as_str()),
                    "unknown face `{face}`: use one of {FACE_NAMES:?}"
                );
                look.validate()?;
            }
        }
        for face in ["top", "bottom", "north", "south", "east", "west"] {
            ensure!(
                self.look(face, "").is_some(),
                "the block's own faces must cover `{face}` (use `all` or `side`)"
            );
        }
        Ok(())
    }
    /// What `face` shows in `state`: the state's most specific face, else
    /// the block's own.
    pub fn look(&self, face: &str, state: &str) -> Option<&FaceLook> {
        fn pick<'a>(faces: &'a Faces, face: &str) -> Option<&'a FaceLook> {
            let wall = matches!(face, "north" | "south" | "east" | "west");
            faces
                .get(face)
                .or_else(|| wall.then(|| faces.get("side")).flatten())
                .or_else(|| faces.get("all"))
        }
        self.states
            .get(state)
            .and_then(|faces| pick(faces, face))
            .or_else(|| pick(&self.faces, face))
    }
    /// Every texture id any face or state uses.
    pub fn textures(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.faces)
            .chain(self.states.values())
            .flat_map(|faces| faces.values().flat_map(FaceLook::textures))
    }
}

/// Boxes in the entity's frame: feet at the origin, facing -Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxModel {
    pub schema_version: u32,
    pub boxes: Vec<ModelBox>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelBox {
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub color: [f32; 4],
    /// Colour while the entity's label equals this key, e.g. a flashing fuse.
    #[serde(default)]
    pub label_colors: BTreeMap<String, [f32; 4]>,
}
impl BoxModel {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "model schema_version must be 1");
        ensure!(
            !self.boxes.is_empty() && self.boxes.len() <= 64,
            "1 to 64 boxes"
        );
        for b in &self.boxes {
            ensure!(
                b.center.iter().all(|v| v.is_finite() && v.abs() <= 16.0)
                    && b.size
                        .iter()
                        .all(|v| v.is_finite() && *v > 0.0 && *v <= 16.0)
                    && color(&b.color)
                    && b.label_colors.values().all(color)
                    && b.label_colors.len() <= 8,
                "box needs a finite center, positive size up to 16 and 0..1 colors"
            );
        }
        Ok(())
    }
}

/// A HUD panel drawn by the client from replicated package state. It is
/// data: labels bound to state keys, never code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudPanel {
    pub schema_version: u32,
    /// Named HUD slot; today `hud.overlay`.
    pub slot: String,
    pub anchor: Anchor,
    pub title: String,
    pub background: [f32; 4],
    pub accent: [f32; 4],
    pub text: [f32; 4],
    pub rows: Vec<HudRow>,
    /// Keys that send a package command, shown as hints on the panel.
    #[serde(default)]
    pub keys: Vec<HudKey>,
    /// Show the panel only while the viewer holds one of these in hand: a
    /// weapons package's id (any of its images) or an image id. Empty: the
    /// panel always shows. An ammo counter lists its guns' package.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holding: Vec<String>,
}
impl HudPanel {
    /// Whether the panel shows while the viewer holds `image` (`""` for
    /// empty hands).
    pub fn shows_holding(&self, image: &str) -> bool {
        self.holding.is_empty()
            || (!image.is_empty()
                && self.holding.iter().any(|h| {
                    h.eq_ignore_ascii_case(image)
                        || image
                            .split_once(':')
                            .is_some_and(|(package, _)| package.eq_ignore_ascii_case(h))
                }))
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudKey {
    /// One letter `A`-`Z`. The client refuses keys the base game already uses.
    pub key: String,
    pub label: String,
    pub package: String,
    /// A command the package's behaviour declares (with no arguments).
    pub command: String,
}
/// Keys a player can bind to packages' commands, listed in Options →
/// Controls under `division` (`binds.json`). Data only: a key sends its
/// command to the host as a typed command would.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binds {
    pub schema_version: u32,
    /// The Controls heading the binds go under.
    pub division: String,
    /// The profile the binds belong to; none: the stock Blockland one.
    /// Must be declared by this package's `profiles` (or another's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Profiles this file declares ([`bri_content::controls`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<bri_content::controls::ProfileDef>,
    pub binds: Vec<BindDef>,
}
/// Stock actions a control profile may bind to its own inputs.
pub const STOCK_COMMANDS: [&str; 9] = [
    "moveforward",
    "movebackward",
    "moveleft",
    "moveright",
    "jump",
    "crouch",
    "jet",
    "walk",
    "mousefire",
];
/// Most binds one file may offer.
pub const MAX_BINDS: usize = 128;
impl Binds {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "binds schema_version must be 1");
        ensure!(
            text(&self.division, 64),
            "division must be 1 to 64 characters"
        );
        ensure!(
            !self.binds.is_empty() && self.binds.len() <= MAX_BINDS,
            "1 to {MAX_BINDS} binds"
        );
        ensure!(
            self.profiles.len() <= bri_content::controls::MAX_PROFILES,
            "up to {} profiles",
            bri_content::controls::MAX_PROFILES
        );
        for (i, p) in self.profiles.iter().enumerate() {
            p.validate()?;
            ensure!(
                !self.profiles[..i].iter().any(|o| o.id == p.id),
                "profile `{}` declared twice",
                p.id
            );
        }
        if let Some(profile) = &self.profile {
            ensure!(
                profile == bri_content::controls::DEFAULT_PROFILE
                    || !profile.is_empty() && profile.len() <= 32,
                "bad profile `{profile}`"
            );
        }
        for (i, bind) in self.binds.iter().enumerate() {
            if let Some(m) = &bind.mouse {
                ensure!(
                    bri_content::controls::MOUSE_INPUTS.contains(&m.as_str()),
                    "bind `{}` mouse input `{m}` must be one of {}",
                    bind.name,
                    bri_content::controls::MOUSE_INPUTS.join(", ")
                );
            }
            if let Some(stock) = &bind.stock {
                ensure!(
                    STOCK_COMMANDS.contains(&stock.as_str())
                        && bind.command.is_empty()
                        && bind.screen.is_none()
                        && !bind.hold
                        && self
                            .profile
                            .as_deref()
                            .is_some_and(|p| p != bri_content::controls::DEFAULT_PROFILE),
                    "bind `{}` names a stock action ({}) with no command, in a control profile",
                    bind.name,
                    STOCK_COMMANDS.join(", ")
                );
            }
            if let Some(layer) = &bind.layer {
                let rule_layer = self
                    .profile
                    .as_deref()
                    .and_then(|profile| self.profiles.iter().find(|p| p.id == profile))
                    .is_some_and(|p| {
                        p.layers.iter().any(|l| {
                            l.id == *layer
                                && matches!(l.when, bri_content::controls::LayerWhen::Rule(_))
                        })
                    });
                ensure!(
                    rule_layer
                        && bind.key.is_some() != bind.mouse.is_some()
                        && bind.stock.is_none()
                        && bind.screen.is_none()
                        && !bind.hold,
                    "bind `{}` names layer `{layer}`, which must be a rule layer of this file's profile; it needs a key or a mouse input (not both), and is no hold, stock or screen bind",
                    bind.name
                );
            }
            ensure!(text(&bind.name, 64), "bind names are 1 to 64 characters");
            ensure!(
                !self.binds[..i].iter().any(|b| b.name == bind.name),
                "bind `{}` listed twice",
                bind.name
            );
            ensure!(
                bri_package::id::namespace_problem(&bind.package).is_none()
                    && match &bind.screen {
                        None if bind.stock.is_some() => true,
                        None => identifier(&bind.command),
                        Some(screen) => {
                            bind.command.is_empty()
                                && !bind.hold
                                && BIND_SCREENS.contains(&screen.as_str())
                        }
                    },
                "bind `{}` must name a package and one of its commands, or a screen ({})",
                bind.name,
                BIND_SCREENS.join(", ")
            );
            for key in bind.key.iter().chain(&bind.mac_key).chain(&bind.alt_key) {
                ensure!(
                    !key.trim().is_empty()
                        && key.len() <= 32
                        && key.chars().all(|c| c.is_ascii_graphic() || c == ' '),
                    "bind `{}` has a bad key `{key}`",
                    bind.name
                );
            }
        }
        Ok(())
    }
}
/// Pages an Add-On adds to the Help dialog (`help.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelpPages {
    pub schema_version: u32,
    pub pages: Vec<HelpPageDef>,
}
/// One help page: its name in the list and its text in the Help dialog's
/// markup (`<font:..>`, `<color:..>`, `<just:..>`, `<a:#tag>` jumping to a
/// `<tag:tag>` on the same page, and the rest the UI draws).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelpPageDef {
    pub title: String,
    pub text: String,
    /// Opened by itself the first time a player joins a server running
    /// the Add-On (Slayer's welcome page).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub welcome: bool,
}
/// Most pages one file may add.
pub const MAX_HELP_PAGES: usize = 16;
/// Longest page text (what the Help dialog lays out).
pub const MAX_HELP_TEXT: usize = 64 * 1024;
impl HelpPages {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "help schema_version must be 1");
        ensure!(
            !self.pages.is_empty() && self.pages.len() <= MAX_HELP_PAGES,
            "1 to {MAX_HELP_PAGES} pages"
        );
        ensure!(
            self.pages.iter().filter(|p| p.welcome).count() <= 1,
            "one welcome page at most"
        );
        for page in &self.pages {
            ensure!(text(&page.title, 64), "page titles are 1 to 64 characters");
            ensure!(
                page.text.len() <= MAX_HELP_TEXT,
                "page `{}` is over {MAX_HELP_TEXT} bytes",
                page.title
            );
        }
        Ok(())
    }
}
/// A screen over the main menu on some days of the year (`splash.json`):
/// pictures fading in, pictures falling, a line of text, all fading out
/// at a click (Slayer's Happy Holidays from 20 December).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Splash {
    pub schema_version: u32,
    /// First and last day shown, as `[month, day]`.
    pub from: [u8; 2],
    pub to: [u8; 2],
    /// Pictures from the back, each over the 640x480 screen it was laid
    /// out on.
    pub layers: Vec<SplashLayer>,
    /// Pictures falling from the top (snowflakes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falling: Option<SplashFalling>,
    /// A line shown after a while (`click anywhere to continue`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<SplashTip>,
    /// No click closes it before this.
    #[serde(default)]
    pub close_after_ms: u32,
    /// How long it fades out after the click.
    #[serde(default)]
    pub fade_out_ms: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplashLayer {
    /// An `image` the package provides, by its file.
    pub image: String,
    /// `[x, y, width, height]` on a 640x480 screen; the whole screen when
    /// left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[i32; 4]>,
    #[serde(default)]
    pub fade_in_ms: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplashFalling {
    /// `image` files, one picked at random for each.
    pub images: Vec<String>,
    /// Square size in pixels of a 640x480 screen.
    pub size: u32,
    /// One starts on a step with a 1 in `chance` roll.
    pub chance: u32,
    /// Pixels a step, lowest and highest.
    pub speed: [u32; 2],
    pub step_ms: u32,
    /// Added to each speed once it closes.
    #[serde(default)]
    pub closing_speed: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplashTip {
    /// ML text.
    pub text: String,
    pub rect: [i32; 4],
    pub after_ms: u32,
}
impl Splash {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "splash schema_version must be 1");
        let day = |[m, d]: [u8; 2]| (1..=12).contains(&m) && (1..=31).contains(&d);
        ensure!(
            day(self.from) && day(self.to),
            "from and to are [month, day]"
        );
        ensure!(
            !self.layers.is_empty() && self.layers.len() <= 8,
            "1 to 8 layers"
        );
        let file = |f: &str| !f.is_empty() && f.len() <= 128 && !f.contains("..");
        ensure!(
            self.layers.iter().all(|l| file(&l.image)),
            "layer images are package files"
        );
        if let Some(f) = &self.falling {
            ensure!(
                !f.images.is_empty()
                    && f.images.len() <= 8
                    && f.images.iter().all(|i| file(i))
                    && (1..=256).contains(&f.size)
                    && f.chance >= 1
                    && f.speed[0] <= f.speed[1]
                    && f.speed[1] <= 64
                    && (16..=1000).contains(&f.step_ms),
                "falling: 1 to 8 images, size 1 to 256, speed up to 64, step 16 to 1000 ms"
            );
        }
        if let Some(t) = &self.tip {
            ensure!(t.text.len() <= 1024, "tip text is at most 1024 bytes");
        }
        let ms = 60_000;
        ensure!(
            self.close_after_ms <= ms
                && self.fade_out_ms <= ms
                && self.layers.iter().all(|l| l.fade_in_ms <= ms)
                && self.tip.as_ref().is_none_or(|t| t.after_ms <= ms),
            "times are at most a minute"
        );
        Ok(())
    }
}
/// Screens a bind may open ([`BindDef::screen`]).
pub const BIND_SCREENS: [&str; 3] = ["minigame_addons", "help", "options"];
/// A key a player can bind to a package's command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindDef {
    /// What Controls calls it.
    pub name: String,
    /// The package whose behaviour declares the command.
    pub package: String,
    /// The command it sends, or empty for a bind that opens a `screen`.
    #[serde(default)]
    pub command: String,
    /// A screen of the game it opens instead of sending a command
    /// ([`BIND_SCREENS`]): `minigame_addons` (the player's own mini-game's
    /// Add-On Settings, Slayer's Edit Minigame key), `help` (the package's
    /// help pages) or `options` (the Options pane with the Add-On welcome
    /// page toggle, Slayer's Options key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    /// Default key, as Controls writes it (`ctrl c`, `shift-ctrl x`,
    /// `lcontrol`); none leaves it unbound until the player picks one.
    #[serde(default)]
    pub key: Option<String>,
    /// The default key on a Mac, when it differs (`cmd c`).
    #[serde(default)]
    pub mac_key: Option<String>,
    /// A second default key for the same action (`ctrl`, as AA fires on
    /// Ctrl as well as the mouse): it does the same as `key` and is not
    /// listed apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_key: Option<String>,
    /// A stock Blockland action this binds in the file's control profile
    /// ([`STOCK_COMMANDS`]), so a profile can move one (Crouch off Shift
    /// when Shift sprints). Needs a non-default `profile`, and no `command`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<String>,
    /// A default mouse input instead of a key (`button0`..`button4`,
    /// `zaxis` for the wheel). Mouse movement is not an action input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouse: Option<String>,
    /// Sent with `true` as the key goes down and `false` as it comes up,
    /// to a command taking one `bool`; else sent once as it goes down, to
    /// a command with no arguments.
    #[serde(default)]
    pub hold: bool,
    /// One of the file's profile's layers whose `when` is a rule flag: the
    /// bind works only while the flag is on, and then over the profile's
    /// own binds on the same input. Needs a `key` or a `mouse` input, not
    /// both; a layer's binds are fixed to their inputs (not in Controls),
    /// send a command once, and cannot be a `hold`, `stock` or `screen` bind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudRow {
    pub label: String,
    /// `package:player/key` for the viewing player's value, or
    /// `package:global/key`.
    pub bind: String,
    #[serde(default)]
    pub color: Option<[f32; 4]>,
}
pub const HUD_SLOTS: [&str; 1] = ["hud.overlay"];
impl HudPanel {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.schema_version == 1, "hud schema_version must be 1");
        ensure!(
            HUD_SLOTS.contains(&self.slot.as_str()),
            "unknown HUD slot `{}`; known: {}",
            self.slot,
            HUD_SLOTS.join(", ")
        );
        ensure!(text(&self.title, 48), "title must be 1 to 48 characters");
        ensure!(
            color(&self.background) && color(&self.accent) && color(&self.text),
            "colors must be 0..1 RGBA"
        );
        ensure!(
            !self.rows.is_empty() && self.rows.len() <= 16,
            "1 to 16 rows"
        );
        for row in &self.rows {
            ensure!(text(&row.label, 32), "row label must be 1 to 32 characters");
            ensure!(
                Binding::parse(&row.bind).is_some(),
                "bind `{}` is not package:player/key or package:global/key",
                row.bind
            );
            ensure!(
                row.color.as_ref().is_none_or(color),
                "row color must be 0..1 RGBA"
            );
        }
        ensure!(self.keys.len() <= 8, "at most 8 keys");
        ensure!(self.holding.len() <= 32, "at most 32 holding entries");
        for h in &self.holding {
            ensure!(
                bri_package::id::namespace_problem(h).is_none()
                    || bri_package::id::ContentId::parse(h).is_ok_and(|id| id.kind == "image"),
                "holding `{h}` is neither a package id nor an image id"
            );
        }
        for k in &self.keys {
            ensure!(
                k.key.len() == 1 && k.key.chars().all(|c| c.is_ascii_uppercase()),
                "key `{}` must be one letter A-Z",
                k.key
            );
            ensure!(text(&k.label, 24), "key label must be 1 to 24 characters");
            ensure!(
                bri_package::id::namespace_problem(&k.package).is_none() && identifier(&k.command),
                "key needs a package id and a command name"
            );
        }
        Ok(())
    }
}
/// Check a HUD region layout (`bri_content::hud::Layout`): its own rules,
/// and that every rule state it reads is a binding a HUD panel row could
/// read.
/// Checks a `map` file: a native map bundle index (`bundle.json`) listing
/// exactly the provided map. The scene and assets beside it are checked when
/// the map loads (`bri_sim::map::NativeMap::load`).
pub fn map_index(bytes: &[u8], provided: &str) -> Result<()> {
    let index: serde_json::Value = serde_json::from_slice(bytes)?;
    ensure!(
        index["schema_version"].as_u64() == Some(1),
        "a map file is a native map bundle's bundle.json (schema_version 1)"
    );
    let maps = index["maps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    ensure!(
        maps.len() == 1 && maps[0]["id"].as_str() == Some(provided),
        "a map's bundle.json lists exactly one map, with the provided id `{provided}`"
    );
    ensure!(
        maps[0]["file"].as_str().is_some_and(|f| !f.is_empty()),
        "the map in bundle.json names its scene `file`"
    );
    if let Some(fog) = maps[0].get("fog") {
        let fog: bri_content::environment::Fog =
            serde_json::from_value(fog.clone()).map_err(|e| {
                anyhow::anyhow!(
                    "the map's `fog` is start, end, color, and optionally height and max: {e}"
                )
            })?;
        fog.validate()?;
    }
    Ok(())
}
pub fn hud_layout(layout: &bri_content::hud::Layout) -> Result<()> {
    layout.validate()?;
    for source in layout.sources() {
        if let bri_content::hud::Source::State(bind) = source {
            ensure!(
                Binding::parse(&bind).is_some_and(|b| b.scope != Scope::Players),
                "`{bind}` is not package:player/key or package:global/key"
            );
        }
    }
    Ok(())
}
/// A parsed state binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub package: String,
    pub scope: Scope,
    pub key: String,
}
/// Whose value a binding shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// `package:global/key`: the server-wide value.
    Global,
    /// `package:player/key`: the viewing player's own value.
    Player,
    /// `package:players/key`: every player's value, one line each (a
    /// scoreboard). The key must be visible to everyone.
    Players,
}
impl Binding {
    pub fn parse(bind: &str) -> Option<Self> {
        let id = bri_package::id::ContentId::parse(bind).ok()?;
        let (package, key) = (id.namespace, id.name);
        let scope = match id.kind.as_str() {
            "player" => Scope::Player,
            "players" => Scope::Players,
            "global" => Scope::Global,
            _ => return None,
        };
        identifier(&key).then_some(Self {
            package,
            scope,
            key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        bytes.extend(b"IHDR");
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    }

    #[test]
    fn binds_can_declare_control_profiles_actions_and_mouse_defaults() {
        let binds: Binds = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "division": "Arena Assault", "profile": "aa",
            "profiles": [{
                "id": "aa", "name": "Arena Assault",
                "player_types": ["aa-soldier"],
                "mouse_sensitivity": 0.5,
                "layers": [{ "id": "aircraft", "when": "mouse_driver", "invert_mouse": true }]
            }],
            "binds": [
                { "name": "Sprint", "package": "aa-rules", "command": "sprint",
                  "key": "lshift", "hold": true },
                { "name": "Next Weapon", "package": "aa-rules", "command": "next",
                  "mouse": "zaxis" }
            ]
        }))
        .unwrap();
        binds.validate().unwrap();
        assert_eq!(binds.profiles[0].layers[0].id, "aircraft");
        // Old files without profiles still parse.
        let old: Binds = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "division": "Tools",
            "binds": [{ "name": "Copy", "package": "t", "command": "copy" }]
        }))
        .unwrap();
        old.validate().unwrap();
        assert!(old.profile.is_none() && old.profiles.is_empty());
    }

    #[test]
    fn a_layer_a_rule_switches_takes_fixed_press_binds() {
        let file = |when: &str, bind: serde_json::Value| {
            let binds: Binds = serde_json::from_value(serde_json::json!({
                "schema_version": 1, "division": "D", "profile": "aa",
                "profiles": [{ "id": "aa", "name": "AA", "layers": [
                    { "id": "radio", "when": when } ] }],
                "binds": [bind]
            }))
            .unwrap();
            binds.validate()
        };
        let radio = |extra: serde_json::Value| {
            let mut bind = serde_json::json!({ "name": "Radio 1", "package": "aa",
                "command": "radio1", "key": "1", "layer": "radio" });
            bind.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            bind
        };
        let on = "rule:aa:player/radio";
        assert!(file(on, radio(serde_json::json!({}))).is_ok());
        // Not a rule layer, no such layer, or a bind a layer cannot take.
        assert!(file("driver", radio(serde_json::json!({}))).is_err());
        assert!(file(on, radio(serde_json::json!({ "layer": "other" }))).is_err());
        assert!(file(on, radio(serde_json::json!({ "hold": true }))).is_err());
        assert!(file(on, radio(serde_json::json!({ "key": null }))).is_err());
        // A mouse button instead of a key; both at once is unclear.
        let button = serde_json::json!({ "key": null, "mouse": "button0" });
        assert!(file(on, radio(button)).is_ok());
        assert!(file(on, radio(serde_json::json!({ "mouse": "button0" }))).is_err());
        // The flag is a rule's player value.
        assert!(
            serde_json::from_value::<bri_content::controls::LayerWhen>(serde_json::json!(
                "rule:aa:global/radio"
            ))
            .is_err()
        );
    }

    #[test]
    fn bad_control_profiles_and_mouse_defaults_are_refused() {
        let with = |profile: serde_json::Value, bind: serde_json::Value| {
            let binds: Binds = serde_json::from_value(serde_json::json!({
                "schema_version": 1, "division": "D", "profiles": [profile],
                "binds": [bind]
            }))
            .unwrap();
            binds.validate()
        };
        let ok_bind = serde_json::json!({ "name": "A", "package": "p", "command": "a" });
        let ok_profile = serde_json::json!({ "id": "aa", "name": "AA" });
        assert!(with(ok_profile.clone(), ok_bind.clone()).is_ok());
        // The Blockland profile is the engine's, not an Add-On's to declare.
        assert!(
            with(
                serde_json::json!({ "id": "blockland", "name": "B" }),
                ok_bind.clone()
            )
            .is_err()
        );
        assert!(
            with(
                serde_json::json!({ "id": "Bad Id", "name": "B" }),
                ok_bind.clone()
            )
            .is_err()
        );
        assert!(
            with(
                serde_json::json!({ "id": "aa", "name": "AA", "mouse_sensitivity": 9.0 }),
                ok_bind.clone()
            )
            .is_err()
        );
        // A stock action can be moved only inside a control profile.
        let crouch = serde_json::json!({ "name": "Crouch", "package": "p", "stock": "crouch", "key": "lcontrol" });
        let in_profile = |bind: serde_json::Value| {
            let binds: Binds = serde_json::from_value(serde_json::json!({
                "schema_version": 1, "division": "D", "profile": "aa",
                "profiles": [{ "id": "aa", "name": "AA" }], "binds": [bind]
            }))
            .unwrap();
            binds.validate()
        };
        assert!(in_profile(crouch.clone()).is_ok());
        assert!(
            with(ok_profile.clone(), crouch).is_err(),
            "not in the default profile"
        );
        let unknown = serde_json::json!({ "name": "X", "package": "p", "stock": "quit" });
        assert!(in_profile(unknown).is_err());
        // Mouse movement is not an action input: only buttons and the wheel.
        let axis =
            serde_json::json!({ "name": "A", "package": "p", "command": "a", "mouse": "xaxis" });
        assert!(with(ok_profile, axis).is_err());
    }

    #[test]
    fn a_panel_can_show_only_while_its_guns_are_held() {
        let mut panel: HudPanel = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "slot": "hud.overlay", "anchor": "bottom_right",
            "title": "AMMO", "background": [0, 0, 0, 0.5], "accent": [1, 1, 1, 1],
            "text": [1, 1, 1, 1],
            "rows": [{ "label": "Rounds", "bind": "guns-rules:player/ammo" }],
            "holding": ["guns", "tools:image/scope"]
        }))
        .unwrap();
        panel.validate().unwrap();
        assert!(
            panel.shows_holding("guns:image/rifle"),
            "any image of the package"
        );
        assert!(panel.shows_holding("tools:image/scope"), "one named image");
        assert!(!panel.shows_holding("tools:image/hammer"));
        assert!(
            !panel.shows_holding("gunsmith:image/rifle"),
            "not a prefix match"
        );
        assert!(!panel.shows_holding(""), "empty hands");
        panel.holding.clear();
        assert!(panel.shows_holding(""), "no list: always shown");
        panel.holding = vec!["Not An Id".into()];
        assert!(panel.validate().is_err());
        panel.holding = vec!["guns:weapon/rifle".into()];
        assert!(panel.validate().is_err(), "an item is not an image");
    }

    #[test]
    fn textures_are_pngs_of_a_drawable_size() {
        assert_eq!(
            Texture::read(&png(16, 32)).unwrap(),
            Texture {
                width: 16,
                height: 32
            }
        );
        assert!(Texture::read(&png(2580, 550)).is_ok());
        assert!(Texture::read(&png(4096, 1024)).is_ok());
        assert!(Texture::read(&png(4096, 1025)).is_err());
        assert!(Texture::read(&png(4097, 16)).is_err());
        assert!(Texture::read(&png(0, 16)).is_err());
        assert!(Texture::read(b"GIF89a not a png at all....").is_err());
    }

    #[test]
    fn a_block_covers_every_face_and_names_only_known_faces() {
        let block = |faces: serde_json::Value| -> Result<BlockDef> {
            let b: BlockDef = serde_json::from_value(serde_json::json!({
                "schema_version": 1, "name": "Test", "faces": faces
            }))?;
            b.validate()?;
            Ok(b)
        };
        assert!(block(serde_json::json!({ "all": "a:texture/x" })).is_ok());
        assert!(
            block(serde_json::json!({ "top": "a:texture/x", "side": "a:texture/y" })).is_err(),
            "the bottom is not covered"
        );
        assert!(
            block(serde_json::json!({ "all": "a:texture/x", "front": "a:texture/y" })).is_err()
        );
        assert!(
            block(serde_json::json!({ "all": { "frames": [], "fps": 4 } })).is_err(),
            "a flipbook needs frames"
        );
        assert!(
            block(serde_json::json!({ "all": { "frames": ["a:texture/x"], "fps": 900 } })).is_err()
        );
    }
    #[test]
    fn a_brick_target_is_the_add_ons_own_and_found_from_a_slot() {
        let target = |name: &str, class: &str, from: &str| {
            BrickTargetDef {
                name: name.into(),
                class: class.into(),
                from: from.into(),
                description: None,
            }
            .validate()
        };
        assert!(target("Team(Client)", "Slayer_TeamSO", "Client").is_ok());
        assert!(target("Team(Brick)", "Slayer_TeamSO", "Self").is_ok());
        assert!(
            target("Client", "Slayer_TeamSO", "Self").is_err(),
            "a slot's name"
        );
        assert!(
            target("Team(Client)", "GameConnection", "Client").is_err(),
            "a native class"
        );
        assert!(
            target("Team(Client)", "Slayer_TeamSO", "Driver").is_err(),
            "not a base"
        );
        assert!(target("Team Client", "Slayer_TeamSO", "Client").is_err());
        let output = BrickOutputDef {
            name: "IncScore".into(),
            class: "Slayer_TeamSO".into(),
            params: vec![],
        };
        assert!(output.validate(&["Slayer_TeamSO"]).is_ok());
        assert!(
            output.validate(&[]).is_err(),
            "only a class of its own targets"
        );
    }

    #[test]
    fn a_brick_input_follows_an_input_by_name_and_may_aim_at_the_killer() {
        let input = |follows: Option<&str>, targets: &[&str]| {
            BrickInputDef {
                name: "onPlayerTouch(Team1)".into(),
                targets: targets.iter().map(|t| t.to_string()).collect(),
                follows: follows.map(Into::into),
            }
            .validate()
        };
        assert!(input(Some("onPlayerTouch"), &["Player", "Client"]).is_ok());
        assert!(input(None, &["Client", "Player(Killer)", "Client(Killer)"]).is_ok());
        assert!(
            input(Some("PlayerTouch"), &[]).is_err(),
            "not an input name"
        );
        assert!(
            input(Some("onTouch(Team1)"), &[]).is_err(),
            "one of the engine's, plain"
        );
    }

    #[test]
    fn a_map_may_give_its_own_fog() {
        let index = |fog: serde_json::Value| {
            let mut map =
                serde_json::json!({ "id": "a:map/a", "name": "A", "file": "a.scene.json" });
            if !fog.is_null() {
                map["fog"] = fog;
            }
            let bundle = serde_json::json!({ "schema_version": 1, "maps": [map] });
            map_index(&serde_json::to_vec(&bundle).unwrap(), "a:map/a")
        };
        assert!(index(serde_json::Value::Null).is_ok());
        let haze = serde_json::json!({ "start": 50, "end": 900, "color": [0.7, 0.7, 0.8], "height": 30, "max": 0.8 });
        assert!(index(haze).is_ok());
        let plain = serde_json::json!({ "start": 50, "end": 900, "color": [0.7, 0.7, 0.8] });
        assert!(index(plain).is_ok());
        for bad in [
            serde_json::json!({ "start": 50, "end": 900 }),
            serde_json::json!({ "start": 50, "end": 900, "color": [0.7, 0.7, 0.8], "max": 1.5 }),
            serde_json::json!({ "start": 50, "end": 900, "color": [0.7, 0.7, 0.8], "density": 2 }),
        ] {
            assert!(index(bad.clone()).is_err(), "{bad}");
        }
    }
}
