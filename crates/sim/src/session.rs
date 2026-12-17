//! Server-owned sessions and commands; transport adapters retain connection IDs.
use crate::{
    player::{MoveInput, Player, PlayerState, PlayerTuning},
    simulation::{Builder, Simulation},
};
use anyhow::{Context, Result, ensure};
use bri_world::{
    Brick, BrickId, ContentRef, OwnerId, World,
    authority::{Actor, Edit},
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
/// Shared admission and replicated roster budget, including bots and loading players.
pub const MAX_PARTICIPANTS: usize = bri_package_runtime::ops::MAX_PARTICIPANTS;

/// Public connected-player information, available before the viewer has a body.
/// Contains no addresses, credentials, administrative settings or control state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectedPlayer {
    pub owner: OwnerId,
    pub name: String,
    pub bot: bool,
    pub loading: bool,
    pub score: i64,
    pub administrator: bool,
    pub super_admin: bool,
    pub principal: Option<[u8; 32]>,
}
mod admin;
mod animation;
mod body_pose;
pub use animation::{
    ActiveAnimation, AnimationAsset, AnimationAssets, AnimationClip, AnimationImageAsset,
    AnimationOutcome, AnimationPose, AnimationPoseApplicability, AnimationPoseRetention,
    AnimationPoseState, AnimationPoseView, AnimationRecord, AnimationStart, AnimationTarget,
    AnimationView, EvaluatedActiveAnimation, EvaluatedAnimationView, LibraryClip,
    MAX_ASSETS as MAX_ANIMATION_ASSETS, PlaybackId, PreparedAnimationStart,
};
pub use body_pose::{BodyPoseAssetInfo, BodyPoseBinding, BodyPoseBindings};
mod bots;
pub use bots::{
    BotCandidate, BotDecision, BotDrive, BotEvidence, BotNotice, BotObjectiveDetail,
    BotPlannedHarm, BotReload, BotSurpriseView, BotTask, BotTeamView, BotThought, BotTuning,
    BreachWork,
};
mod breakables;
mod build_load;
mod teleporters;
mod volumes;
pub use build_load::LoadPace;
mod combat;
mod death_results;
pub use death_results::{DamageResult, DeathResult};
mod round_results;
pub use round_results::RoundResult;
mod connections;
mod control;
pub use control::{
    CameraView, ControlObject, LockedView, OrbitBody, OrbitPoint, RulesCamera, SeatSince,
};
pub mod camera_path;
pub use camera_path::CameraPath;
mod debris;
mod destruction;
pub use destruction::DestructionWork;
mod fracture;
pub use debris::MAX_BLAST_DEBRIS;
mod dirty;
mod events;
pub use events::{
    EVENT_COST_PER_OWNER, EVENT_COST_PER_TICK, EVENT_UNIT_COST_NS, EVENT_WATCHDOG, EventWork,
    SlowEventTicks, event_bodies, event_limits,
};
mod quotas;
use quotas::Quota;
mod admin_players;
mod admin_world;
mod environment;
mod highlight;
mod inventory;
mod map_change;
mod map_lights;
mod map_movers;
mod special;
mod trust;
mod tutorial;
mod use_object;
mod voice;
mod world_shapes;
pub use tutorial::{Abilities, BRICK_HAND_IMAGES, BrickHand};
mod bodies;
pub use bodies::AbsentBody;
mod tuning;
pub use tuning::{NOT_TUNED, apply_tuned};
mod grips;
pub use grips::{body_grips, shape_grips};
mod riding;
pub use riding::{Ride, shape_mount_points};
mod vehicles;
pub(crate) use vehicles::VEHICLE_TAG;
use vehicles::combat_input_burst;
pub use vehicles::{
    DEFAULT_STEERING, SeatedPace, VehicleInfo, VehiclePose, actor_controls, carry_through_openings,
    driver_controls, rider,
};
mod items;
mod weapon_settings;
mod weapons;
pub use weapons::{MountedImage, WeaponView};
mod blueprints;
mod copy_edits;
mod copy_jobs;
pub use copy_jobs::DEFAULT_COPY_WORK;
mod copy_store;
mod crossings;
pub use blueprints::Copied;
pub use copy_edits::{BoxEdit, WrenchFill};
pub use copy_store::{CopyStore, LoadedCopy, MemoryCopies, Saved, StoreDone, name_matches};
mod movables;
mod packages;
mod paint_fill;
mod quick_use;
mod rules;
pub use paint_fill::{Fill, FillRules};
mod script_world;
mod spray;
mod tools;
mod undo;
pub use admin::{
    AdminBrickGroup, AdminCall, AdminCapability, AdminData, AdminPlayer, AdminReply, AdminSnapshot,
    MapListing, disconnect_message,
};
pub use bri_world::authority::WrenchProperties;
pub use combat::{
    AmbientPlay, DEATH_PROJECTILE, DeathHit, DeathPose, HeldAmmo, HitSide, InventoryAmmo,
    InventoryAmmoSlots, KillLine, MAX_HEALTH, MiniGameRequest, MiniGameView, MusicPlay, Notice,
    SPAWN_PROJECTILE, Vitals, WorldVolumeSet,
};
pub use inventory::{TOOL_SLOTS, ToolInventory};
pub use packages::{
    AddOnData, AddOnSetting, ENTITY_TAG, EntityInfo, MAX_ADDON_SETTINGS, MemoryAddOnData,
    NamespaceView, PACKAGE_SAVE_SCHEMA, PackageArg, PackageCommand, PackageSave, PackageStateView,
    PackageStats, PanelCommand, PanelShown, SettingEdit, TeamEdit, WorldSave,
};
/// Stock emotes: the `Emote_*` add-ons (`/alarm`, `/love`, `/hate`,
/// `/confusion`) and v20's built-in `/bsd`, `/sit` and `/hug` (`/zombie` is
/// the same `playThread(1, armReadyBoth)`).
/// Chat lines a player may send in one second.
const CHATS_PER_SECOND: u32 = 4;
/// `serverCmdMessageSent`'s repeat window: 15 s of game time.
const REPEAT_CHAT_TICKS: u64 = 15 * 120;
/// Longest player name, in characters: v20's `onConnectRequest` takes
/// `trim(getSubStr(StripMLControlChars(%LANname), 0, 23))`.
pub const MAX_PLAYER_NAME: usize = 23;
/// Longest clan prefix or suffix, in characters: `onConnectRequest` takes
/// `trim(getSubStr(StripMLControlChars(%clanPrefix), 0, 4))`, and the
/// Avatar screen's `Avatar_Prefix` and `Avatar_Suffix` boxes have
/// `maxLength = 4`.
pub const MAX_CLAN_TAG: usize = 4;
/// v20's cleaning of connect arguments: ML control tags (`<color:ff0000>`,
/// `<br>`, anything from `<` to the next `>`) and control characters
/// (Torque's `\c` colour bytes among them, and our colour escapes) dropped,
/// cut to `max` characters, then trimmed. A small local strip; the shared
/// Torque ML parser can replace it.
///
/// Beyond v20's Windows-1252, any character `bri_console::names::name_char`
/// allows is kept (other scripts, symbols, emoji); invisible, joined and
/// combining characters go, so no name hides characters nobody can see.
fn clean_connect_text(raw: &str, max: usize) -> String {
    let mut kept = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('<') {
        kept.push_str(&rest[..start]);
        match rest[start..].find('>') {
            Some(end) => rest = &rest[start + end + 1..],
            None => {
                kept.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    kept.push_str(rest);
    kept.chars()
        .filter_map(bri_console::names::name_char)
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}
/// The name a player gets for what they typed, cleaned as v20's
/// `onConnectRequest` cleans `%LANname`, and "Blockhead" (v20's default LAN
/// name) when nothing is left. Joins and renames take this instead of
/// refusing a name.
pub fn clean_player_name(raw: &str) -> String {
    match clean_connect_text(raw, MAX_PLAYER_NAME) {
        name if name.is_empty() => "Blockhead".into(),
        name => name,
    }
}
/// Whether two names can pass for each other: equal ignoring case
/// (`Émile` and `émile`) and lookalike letters (Cyrillic `Мах` and `Max`).
fn same_name(a: &str, b: &str) -> bool {
    bri_console::names::skeleton(a) == bri_console::names::skeleton(b)
}
/// What to tell a player whose typed name was cleaned into `name`.
fn name_note(raw: &str, name: &str) -> Option<String> {
    if raw.trim().is_empty() || name == raw.trim() {
        None
    } else if raw.chars().count() > MAX_PLAYER_NAME {
        Some(format!("Your name was shortened to {name}."))
    } else {
        Some(format!("Your name was changed to {name}."))
    }
}
/// A player's clan tags, shown around their name in chat as v20 does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clan {
    pub prefix: String,
    pub suffix: String,
}
impl Clan {
    /// The tags as v20's `onConnectRequest` keeps them: ML tags and
    /// control characters dropped, cut to `MAX_CLAN_TAG` characters,
    /// trimmed. A tag may be empty.
    pub fn cleaned(&self) -> Self {
        Self {
            prefix: clean_connect_text(&self.prefix, MAX_CLAN_TAG),
            suffix: clean_connect_text(&self.suffix, MAX_CLAN_TAG),
        }
    }
}
/// `raw` for the host's log: escaped and cut short.
fn logged_name(raw: &str) -> String {
    let mut shown: String = raw.chars().take(64).collect();
    if shown.len() < raw.len() {
        shown.push('…');
    }
    format!("{shown:?}")
}
pub const EMOTES: [&str; 7] = ["alarm", "bsd", "confusion", "hate", "hug", "love", "sit"];
/// Height of m.dts's `Eye` node above the feet in the root pose
/// (avatar-rig-001), where `Player::emote` spawns its projectiles
/// (`%player.getEyePoint()`).
const V20_EYE_NODE: f32 = 2.156;
pub use map_lights::{MAX_MAP_LIGHT_RULES, MapLightRule};
pub use map_movers::MoverView;
pub use tools::{FX_CAN_IMAGES, InspectMode, SPRAY_CAN_IMAGE, ToolAction, ToolCatalog};
pub use trust::{MAX_TRUST_LIST, PlayerTrust, TrustEntry, TrustLevel};
pub use undo::UNDO_QUEUE_SIZE;
pub use world_shapes::{MAX_SHAPE_SETS, check_world_shapes};

/// Queued inputs above which the server simulates extra ticks to catch up.
const INPUT_TARGET: usize = 6;
/// Bound on buffered inputs (half a second at the 120 Hz input rate).
const INPUT_QUEUE: usize = 60;
/// Ticks without any input before the motor runs idle ticks.
const INPUT_STARVED: u64 = 30;
/// Token-bucket burst for inputs; it refills at one input per server tick.
const INPUT_BURST: f32 = 48.0;

/// Runs off a standing input backlog. Consuming one input per tick keeps
/// whatever backlog a jitter burst or a slightly fast client clock left
/// behind, and each queued input is a tick of added latency. The smallest
/// queue length seen over a window is backlog that no jitter needed, so the
/// next window runs it off with at most one extra input per tick (the same
/// idea as Overwatch's adaptive input buffer, done on the server).
#[derive(Default)]
struct InputDrain {
    ticks: u32,
    floor: Option<usize>,
    extra: usize,
}
impl InputDrain {
    /// Half a second of 120 Hz ticks.
    const WINDOW: u32 = 60;
    /// Inputs left queued to absorb jitter.
    const KEEP: usize = 1;
    /// Inputs to run this tick beyond the usual one, given the queue length
    /// at the start of the tick. Called once every tick.
    fn extra(&mut self, queued: usize) -> usize {
        self.floor = Some(self.floor.map_or(queued, |floor| floor.min(queued)));
        self.ticks += 1;
        if self.ticks == Self::WINDOW {
            self.extra = self.floor.take().unwrap_or(0).saturating_sub(Self::KEEP);
            self.ticks = 0;
        }
        if self.extra > 0 && queued > Self::KEEP + 1 {
            self.extra -= 1;
            1
        } else {
            0
        }
    }
}

/// Aim captured with a reliable action. Continuous actions use the same
/// direction contract on MoveInput; neither changes authoritative position.
pub use bri_motor::player::ActionLook as ActionAim;

/// The keys a spectator presses: Torque's triggers 0 (fire), 2 (jump) and 4
/// (jet), and the light key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObserverButton {
    Fire,
    Jump,
    Jet,
    Light,
}
impl ObserverButton {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fire => "fire",
            Self::Jump => "jump",
            Self::Jet => "jet",
            Self::Light => "light",
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Command {
    Admin(bri_admin::Request),
    Plant {
        definition: String,
        position: [f32; 3],
        quarter_turns: u8,
        color: u8,
    },
    Tool(ToolAction),
    /// Place the copied build this player holds (`Session::copy_build`)
    /// with its pivot at `position`, turned `quarter_turns`, and with
    /// `mirrored` seen in a mirror across its x axis and `flipped` upside
    /// down before it is turned.
    PlaceBlueprint {
        position: [f32; 3],
        quarter_turns: u8,
        mirrored: bool,
        #[serde(default)]
        flipped: bool,
    },
    /// The settings ticked in the fill wrench a duplicator opened
    /// (`Session::open_copy_wrench`), for every brick its copy was taken
    /// from.
    WrenchCopy(WrenchFill),
    /// `serverCmdUseSprayCan`: hold the colour can for a palette index.
    UseSprayCan {
        color: u8,
    },
    /// `serverCmdUseFXCan`: hold an FX can (0-6 colour effects, 7-8 shape).
    UseFxCan {
        fx: u8,
    },
    EquipTool {
        slot: Option<usize>,
    },
    DropTool {
        slot: usize,
    },
    /// The Drop Tool key with nothing in hand (v20's `serverCmdDropTool`
    /// while `currTool` is -1), for Add-Ons' `on_drop_key` (Capture the
    /// Flag drops a carried flag).
    DropKey,
    WeaponTrigger {
        down: bool,
    },
    Avatar(bri_content::avatar::Appearance),
    SaveBuild {
        events: bool,
        ownership: bool,
    },
    LoadBuild {
        build: Box<bri_world::build::SavedBuild>,
        ownership: bool,
    },
    Activate,
    /// Letting go of fire after an `Activate`: the empty-hand trigger's
    /// release, for Add-Ons' `on_trigger` (v20's `Armor::onTrigger`).
    ActivateRelease,
    Chat(String),
    /// `serverCmdSuicide`.
    Suicide,
    /// Click to respawn while dead.
    Respawn,
    /// `serverCmdLight`.
    ToggleLight,
    /// The client's own load has finished (shaders compiled, world rendered) and it can play: release the deferred world entry a served game held back for its player ([`Self::enter_loaded_world`]).
    LoadComplete,
    /// A key pressed by a spectator: dead with their respawn held by a rule,
    /// or under a rules camera (`Observer::onTrigger`, and `serverCmdLight`
    /// for a spectator). The rules hear it (`on_observer`).
    ObserverButton(ObserverButton),
    /// `serverCmdCancelBrick`: the cancel key. The client clears its own
    /// ghost brick; the host runs the held image's cancel command, if any.
    CancelBrick,
    Emote(String),
    MiniGame(MiniGameRequest),
    /// Next (+1) or previous (-1) free vehicle seat.
    SwitchSeat(i8),
    /// `teamChat`: only the sender's minigame members see it.
    TeamChat(String),
    /// `/clearCheckpoint`: forget the checkpoint brick and respawn.
    ClearCheckpoint,
    /// `/treasureStatus`: how many treasure chests this player has found.
    TreasureStatus,
    /// `serverCmdTrust_Invite` (level 1 build, 2 full).
    TrustInvite {
        target: OwnerId,
        level: u8,
    },
    /// `serverCmdAcceptTrustInvite`.
    AcceptTrust {
        from: OwnerId,
    },
    /// `serverCmdRejectTrustInvite`.
    RejectTrust {
        from: OwnerId,
    },
    /// `serverCmdIgnoreTrustInvite`.
    IgnoreTrust {
        from: OwnerId,
    },
    /// `serverCmdTrust_Demote` (level 0 none, 1 build).
    DemoteTrust {
        target: OwnerId,
        level: u8,
    },
    /// `serverCmdUnIgnore`.
    UnIgnore {
        target: OwnerId,
    },
    /// `TrustListUpload`: the client's saved trust list, sent after joining.
    TrustList(Vec<TrustEntry>),
    /// Admin `dropPlayerAtCamera` (F7): the body, or the vehicle it rides,
    /// goes to the camera and takes control back. Carries the client's camera
    /// at the key press while one is flying or orbiting.
    DropPlayerAtCamera(Option<CameraView>),
    /// `setControlObject(player)`: leave the admin free or spy camera.
    ControlPlayer,
    /// The client's brick inventory state, which only it knows.
    BrickHand(BrickHand),
    /// The client's unplanted ghost brick moved, or went away.
    GhostBrick(Option<GhostBrick>),
    /// The copy the client places moved, turned, mirrored or flipped, or
    /// went away: where it stands, for its Add-On to show the others.
    CopyPose(Option<CopyPose>),
    /// `serverCmdWand` (`/wand`): hold the player wand.
    Wand,
    /// `serverCmdStartTalking` / `serverCmdStopTalking`: the chat box is
    /// being typed in, shown to everyone above the chat.
    Talking(bool),
    /// `SteeringPrefsEvent`: the client's `$pref::Input::UseStrafeSteering`
    /// and `$pref::Input::UseAutoReturnSteering` (both on until it says).
    SteeringPrefs {
        strafe: bool,
        auto_return: bool,
    },
    /// A ghost-brick move, which stays client-side; the server only animates
    /// the builder.
    BuildGesture(BuildGesture),
    /// A command declared by an enabled package (v20 `commandToServer`).
    Package(PackageCommand),
    /// What the player did in a panel an Add-On showed them
    /// (`show_panel`): its rules hear it (`on_panel`).
    Panel(PanelCommand),
    /// Avatar screen Done while connected: take this name now. v20 only
    /// applied `$pref::Player::LANName` on the next join.
    SetName(String),
    /// Avatar screen Done while connected: take these clan tags now, as
    /// `SetName` does the name. The join carries them first.
    SetClan(Clan),
}

/// What a command needs of its sender, checked once before dispatch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preconditions {
    /// Refused while the sender is dead.
    pub alive: bool,
    /// Refused where the sender's mini-game denies this build action.
    pub build: Option<bri_minigames::BuildAction>,
}
impl Command {
    /// Every command declares its preconditions here, so a new command
    /// cannot skip the living or mini-game checks by omission (stress
    /// campaign W4). Checks that depend on the command's fields (firing only
    /// on trigger down) or must follow a role check stay in the handler.
    pub fn preconditions(&self) -> Preconditions {
        use bri_minigames::BuildAction;
        let (alive, build) = match self {
            Command::Plant { .. } | Command::PlaceBlueprint { .. } | Command::WrenchCopy(_) => {
                (true, Some(BuildAction::Build))
            }
            Command::UseSprayCan { .. }
            | Command::UseFxCan { .. }
            | Command::EquipTool { .. }
            | Command::Activate
            | Command::ToggleLight
            | Command::Wand
            | Command::BuildGesture(_) => (true, None),
            // The package's command declaration decides (`while_dead`);
            // checked with the rest of the declaration in `package_command`.
            Command::Package(_)
            | Command::Panel(_)
            | Command::CancelBrick
            | Command::Admin(_)
            | Command::Tool(_)
            | Command::DropTool { .. }
            | Command::DropKey
            | Command::WeaponTrigger { .. }
            | Command::ActivateRelease
            | Command::Avatar(_)
            | Command::SaveBuild { .. }
            | Command::LoadBuild { .. }
            | Command::Chat(_)
            | Command::Suicide
            | Command::Respawn
            | Command::LoadComplete
            | Command::ObserverButton(_)
            | Command::MiniGame(_)
            | Command::SwitchSeat(_)
            | Command::TeamChat(_)
            | Command::ClearCheckpoint
            | Command::TreasureStatus
            | Command::TrustInvite { .. }
            | Command::AcceptTrust { .. }
            | Command::RejectTrust { .. }
            | Command::IgnoreTrust { .. }
            | Command::DemoteTrust { .. }
            | Command::UnIgnore { .. }
            | Command::TrustList(_)
            | Command::DropPlayerAtCamera(_)
            | Command::ControlPlayer
            | Command::BrickHand(_)
            | Command::GhostBrick(_)
            | Command::CopyPose(_)
            // v20's emote commands quietly do nothing without a body.
            | Command::Emote(_)
            | Command::Talking(_)
            | Command::SteeringPrefs { .. }
            | Command::SetName(_)
            | Command::SetClan(_) => (false, None),
        };
        Preconditions { alive, build }
    }
}
/// A player's unplanted ghost brick (`tempBrick`). v20 ghosted it to every
/// client: others see it translucent, in its colour and shape, following the
/// owner's moves and turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GhostBrick {
    pub definition: String,
    pub position: [f32; 3],
    pub quarter_turns: u8,
    pub color: u8,
    pub print: Option<String>,
}
impl GhostBrick {
    pub fn validate(&self) -> Result<()> {
        let id = |s: &str| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control);
        ensure!(
            id(&self.definition)
                && self.print.as_deref().is_none_or(id)
                && self
                    .position
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
                && self.quarter_turns < 4,
            "Invalid ghost brick"
        );
        Ok(())
    }
}
/// Where a player's copy stands as they place it (only they see its
/// bricks): its pivot, its turn, and whether it is mirrored or upside
/// down, as `Command::PlaceBlueprint` would plant it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyPose {
    pub anchor: [f32; 3],
    pub quarter_turns: u8,
    pub mirrored: bool,
    pub flipped: bool,
}
impl CopyPose {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.anchor
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
                && self.quarter_turns < 4,
            "Invalid copy pose"
        );
        Ok(())
    }
}
/// `ServerCmdShiftBrick`, `ServerCmdSuperShiftBrick` and
/// `ServerCmdRotateBrick` play these on the builder's thread 3 - each one
/// before it looks for a temp brick, so v20/v21 animate the hands even with
/// no ghost out (and with a minigame's building off). `Plant` is what
/// `ServerCmdPlantBrick` plays when there is no ghost to place: the animation
/// and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildGesture {
    ShiftUp,
    ShiftDown,
    ShiftLeft,
    ShiftRight,
    ShiftAway,
    ShiftTowards,
    RotateCw,
    RotateCcw,
    Plant,
}
impl BuildGesture {
    /// The v20 shift test order: z, then y, then x. `x` is away (+) or
    /// towards (-), `y` left (+) or right (-), `z` up (+) or down (-).
    pub fn shift(x: i32, y: i32, z: i32) -> Option<Self> {
        Some(match (z.signum(), y.signum(), x.signum()) {
            (1, _, _) => Self::ShiftUp,
            (-1, _, _) => Self::ShiftDown,
            (0, 1, _) => Self::ShiftLeft,
            (0, -1, _) => Self::ShiftRight,
            (0, 0, 1) => Self::ShiftAway,
            (0, 0, -1) => Self::ShiftTowards,
            _ => return None,
        })
    }
    /// Positive turns are clockwise.
    pub fn rotate(dir: i32) -> Option<Self> {
        match dir.signum() {
            1 => Some(Self::RotateCw),
            -1 => Some(Self::RotateCcw),
            _ => None,
        }
    }
    /// The original avatar sequence name.
    pub fn sequence(self) -> &'static str {
        match self {
            Self::ShiftUp => "shiftUp",
            Self::ShiftDown => "shiftDown",
            Self::ShiftLeft => "shiftLeft",
            Self::ShiftRight => "shiftRight",
            Self::ShiftAway => "shiftAway",
            Self::ShiftTowards => "shiftTO",
            Self::RotateCw => "rotCW",
            Self::RotateCcw => "rotCCW",
            Self::Plant => "plant",
        }
    }
}
/// The v20 message type of a server chat line (`MessageAll('MsgUploadStart',
/// ...)`), which clients answer with its GUI sound (`addMessageCallback`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageTag {
    UploadStart,
    UploadEnd,
    ProcessComplete,
    ClearBricks,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatLine {
    pub id: u64,
    pub owner: OwnerId,
    pub name: String,
    /// The sender's clan tags when they said it (`serverCmdMessageSent`'s
    /// `%1` and `%3`).
    #[serde(default)]
    pub clan: Clan,
    pub text: String,
    pub tick: u64,
    pub tag: Option<MessageTag>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub weapons: WeaponView,
    pub schema_version: u32,
    pub world: World,
    pub players: Vec<PlayerState>,
    pub names: BTreeMap<OwnerId, String>,
    pub avatars: BTreeMap<OwnerId, bri_content::avatar::Appearance>,
    pub chat: Vec<ChatLine>,
    pub tools: BTreeMap<OwnerId, ToolInventory>,
}
/// A rejected command as sent to its client: a typed reason where the client
/// has a specific presentation for it, plus the readable message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rejection {
    pub plant: Option<crate::simulation::PlantFailure>,
    pub message: String,
}
impl Rejection {
    pub fn from_error(error: &anyhow::Error) -> Self {
        Self {
            plant: error
                .downcast_ref::<crate::simulation::PlantFailure>()
                .copied(),
            message: format!("{error:#}"),
        }
    }
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            plant: None,
            message: message.into(),
        }
    }
}
impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Rejection {}
/// Archetypes packages laid over a player's own for a while
/// (`push_archetype`, v20 Add-Ons' Support_AltDatablock `pushDatablock`),
/// newest last. The player moves as the newest; `base` is the one under
/// them, which `set_archetype` changes meanwhile.
#[derive(Debug, Clone)]
struct Overlays {
    base: crate::archetype::ArchetypeId,
    laid: Vec<crate::archetype::ArchetypeId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Accepted,
    Planted(BrickId),
    Activated(Option<BrickId>),
    Inspected {
        brick_id: BrickId,
        brick: Box<Brick>,
        mode: InspectMode,
    },
    Undone(Option<BrickId>),
    Saved(Box<bri_world::build::SavedBuild>),
    Loaded {
        bricks: usize,
    },
    Admin(Box<AdminReply>),
}
/// What `set_avatar_parts` dresses a player in over their own avatar.
#[derive(Debug, Clone, PartialEq)]
struct UniformParts {
    parts: BTreeMap<String, String>,
    face: Option<String>,
    decal: Option<String>,
}
impl UniformParts {
    /// `avatar` in these parts, face and decal, each only where the
    /// server's avatar `pack` has it (any without a pack); the rest stays
    /// the player's own, and an accent its new hat cannot wear comes off.
    fn dress(
        &self,
        avatar: &mut bri_content::avatar::Appearance,
        pack: Option<&bri_content::avatar::Package>,
    ) {
        // The pack's own spelling of `name`, or `name` itself without a pack.
        let pick = |list: Option<&Vec<String>>, name: &str| match pack {
            None => Some(name.to_owned()),
            Some(_) => list?.iter().find(|c| c.eq_ignore_ascii_case(name)).cloned(),
        };
        for (slot, name) in &self.parts {
            let found = pick(pack.and_then(|p| p.parts.get(slot)), name);
            let found = found.or_else(|| (slot == "accent").then(|| name.to_ascii_lowercase()));
            if let Some(found) = found {
                avatar.parts.insert(slot.clone(), found);
            }
        }
        // Faces and decals also admit unambiguous source short names. Parts
        // above are direct node names; using their exact picker for images
        // silently discarded authored choices such as `asciiTerror`.
        let requested = bri_content::avatar::Appearance {
            face: self.face.clone().unwrap_or_else(|| avatar.face.clone()),
            decal: self.decal.clone().unwrap_or_else(|| avatar.decal.clone()),
            ..avatar.clone()
        };
        if let Some(pack) = pack {
            let (resolved, _) = pack.repaired(&requested);
            // A missing/ambiguous request leaves the player's existing image,
            // rather than applying the pack default used by repair.
            if resolved.face.eq_ignore_ascii_case(&requested.face) {
                avatar.face = resolved.face;
            }
            if resolved.decal.eq_ignore_ascii_case(&requested.decal) {
                avatar.decal = resolved.decal;
            }
            *avatar = pack.repaired(avatar).0;
        } else {
            *avatar = requested;
        }
    }
}

/// What [`Session::admit`] decided about a connection.
struct Admitted {
    owner: OwnerId,
    name: String,
    /// The name as asked for, before cleaning.
    wanted: String,
    cleaned: bool,
    role: bri_admin::Role,
}
/// Which of a joining player's announcements a greeting makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Greeting {
    /// Accepted and spawned at once (no loading stage): both.
    Whole,
    /// Accepted, still loading: "connected."
    Connected,
    /// Done loading: "spawned."
    Spawned,
}
/// A player whose connection is accepted and who is still loading.
struct Arrival {
    name: String,
    clan: Clan,
    principal: Option<bri_admin::Principal>,
    trusted_host: bool,
    role: bri_admin::Role,
    window_tick: u64,
    chats: u32,
    last_chat: Option<(String, u64)>,
    talking: bool,
}
/// How far a move axis must lean to count as a key press.
const TAP_AXIS: f32 = 0.5;
/// The move keys a double tap names, in `Peer::taps` order.
const TAP_NAMES: [&str; 4] = ["forward", "back", "left", "right"];
struct Peer {
    player: Player,
    actor: Actor,
    name: String,
    clan: Clan,
    principal: Option<bri_admin::Principal>,
    /// Last consumed input; its look angles persist while the queue is empty.
    input: MoveInput,
    /// Received but not yet simulated inputs, one per client prediction tick.
    inputs: VecDeque<(u64, MoveInput)>,
    input_drain: InputDrain,
    /// Highest input sequence consumed by the motor; acknowledged in poses.
    processed_move: u64,
    /// How fast the host runs this player's moves while seated.
    seated_pace: SeatedPace,
    /// The seat the client last said its moves are made for, with the
    /// newest move that report came with; `None` inside is on foot. The
    /// outer `None`: this client never says (a host-side rider, a test), and
    /// its moves are read by the seat it is in.
    seat_since: Option<(u64, Option<SeatSince>)>,
    /// The tick each move key (forward, back, left, right) was last pressed,
    /// for `on_double_tap`.
    taps: [Option<u64>; 4],
    input_budget: f32,
    last_sequence: u64,
    /// Highest valid input classified by admission, including rate-limited
    /// drops. Redundant copies must not retry dropped old controls ahead of
    /// fresh ones; later consumed sequences acknowledge those gaps normally.
    last_move_sequence: u64,
    /// A transport client joined and has not sent a move yet: it is still loading the world, and nothing
    /// can hurt a player who is not there to see it ([`Session::join_client`]).
    awaiting_client: bool,
    /// World entry settle deferred for this player until their client reports its own load finished (`Command::LoadComplete`): the carried value is the `rules_placed` that entry runs under and when they were held (tick). Bots enter at once and never set it.
    pending_entry: Option<(bool, u64)>,
    last_input_tick: u64,
    /// The datablock a basketball shot swapped for `BallShootPlayer`.
    sport_datablock: Option<crate::archetype::ArchetypeId>,
    /// A body chosen for this player, kept across respawns as
    /// [`Session::kept_body`] says; otherwise the mini-game's player type
    /// decides.
    chosen_body: Option<bodies::ChosenBody>,
    /// When `/body` last switched them.
    body_command_tick: Option<u64>,
    /// Archetypes packages laid over this life's own (`push_archetype`).
    overlays: Option<Overlays>,
    /// The archetype the image in the right hand laid over the body.
    stance: Option<crate::archetype::ArchetypeId>,
    window_tick: u64,
    actions: u32,
    chats: u32,
    /// `serverCmdMessageSent`'s `lastChatText` and `lastChatTime`: the
    /// sender's last line, trimmed, and when they sent it.
    last_chat: Option<(String, u64)>,
    /// Bricks planted in the current one-second window
    /// (`$Pref::Server::MaxBricksPerSecond`).
    plants: u32,
    /// The colour Random Brick Color gave this builder's temp brick after
    /// their last plant, until they pick a paint.
    random_color: Option<u8>,
    saves: u32,
    /// Ghost brick reports this window; they have their own budget so a
    /// builder moving a ghost never starves real actions.
    ghost_reports: u32,
    inspection: Option<tools::Inspection>,
    avatar: Option<bri_content::avatar::Appearance>,
    /// `SetTempColor` spray paint over the avatar's own colours.
    temp_color: Option<spray::TempColor>,
    /// What Add-On rules put over the avatar for a while (`temp_look`).
    temp_look: Option<spray::TempLook>,
    /// Colours an Add-On puts over the avatar's own (`set_avatar_colors`):
    /// a team's uniform. Spray paint and burns still show over it.
    uniform: BTreeMap<String, [f32; 4]>,
    /// Parts, face and decal an Add-On dresses the avatar in over the
    /// player's own (`set_avatar_parts`): a team's full uniform.
    uniform_parts: Option<UniformParts>,
    /// Avatar materials an Add-On draws unlit (`set_avatar_unlit`) — they glow
    /// at full brightness regardless of light (a bot's face in the dark).
    unlit_materials: BTreeSet<String>,
    /// What an Add-On puts on the player's own body model (`set_body_dress`):
    /// other skins and a drawn size.
    dress: bri_content::avatar::Dress,
    /// `%client.currentColor`: the palette index of the last colour spray
    /// can picked (index 0 until one is).
    current_color: u8,
    /// The FX can (`serverCmdUseFXCan`'s index) picked after that colour,
    /// or `None` when a colour can was picked last.
    fx_can: Option<u8>,
    combat: combat::Combat,
    special: special::Progress,
    control: ControlObject,
    /// `%client.Camera`'s last transform; `None` until a camera is used.
    camera: Option<CameraView>,
    /// The camera path a rule has this player's camera fly
    /// (`ControlObject::Path`).
    path: Option<camera_path::Following>,
    /// The point a rule has this player's camera circle
    /// (`ControlObject::Point`).
    orbit: Option<control::OrbitPoint>,
    /// The view a rule has locked this player's camera to (`lock_camera`)
    /// (`ControlObject::Locked`).
    locked: Option<control::LockedView>,
    /// `%client.lastF8Time`: when an admin teleport last moved this player.
    last_drop_tick: Option<u64>,
    tutorial: tutorial::Progress,
    /// `%client.isTalking`.
    talking: bool,
    /// Seated by the sit emote until they move, mount or die. Lasting state,
    /// so it replicates in vitals and late joiners see it.
    sitting: bool,
    /// An Add-On hides this body's name tag (`set_nametag_visible`); the
    /// flag rides in vitals, as `sitting` does.
    nametag_hidden: bool,
    /// An Add-On marks this body exempt from NPC reaction sounds
    /// (`set_bot_voice_muted`): reaction Add-Ons read it through the player
    /// views before cueing a line or sound for it. Server-side only.
    voice_muted: bool,
    /// The unplanted ghost brick the client last reported (`tempBrick`).
    ghost: Option<GhostBrick>,
    /// `lastActivateTime` and `activateLevel` for the activate swing.
    last_activate: Option<u64>,
    activate_level: u32,
    /// The loose object an `on_use_object` rule took the Use click for, held
    /// until the key comes up (`on_use_release`).
    use_held: Option<use_object::HeldUse>,
    /// Pending `%player.schedule(ms, "playThread", thread, sequence)` calls
    /// (chat's `root` after 50 ms a character, packages' `play_thread` with
    /// `after`), in the order they fire. They go with the body, as a
    /// schedule on the old `Player` object did.
    thread_timers: Vec<ThreadTimer>,
    /// v20's splash arming and `inLiquid` exit-sound state.
    water: crate::water::SplashState,
    /// How much of the body sits in water or other liquid (0 to 1): set on
    /// each tick's walk step; riders and held bodies report dry.
    liquid: f32,
    /// A rule's `setLookLimits` for this body: `[down, up]` look
    /// positions its arms and head follow.
    look_limits: Option<[f32; 2]>,
    /// A rule's respawn time for this player in ms (`setRespawnTime`), in
    /// place of their mini-game's, until they leave it.
    respawn_ms: Option<u32>,
}
impl Peer {
    /// Drop the queued moves when the host moves the body itself (a
    /// dismount, teleport, death). They count as consumed: the next pose
    /// acknowledges them, so the client stops replaying moves the host will
    /// never run, the way it drops every move a pose acknowledges.
    fn discard_inputs(&mut self) {
        if let Some(&(sequence, _)) = self.inputs.back() {
            self.processed_move = self.processed_move.max(sequence);
        }
        self.inputs.clear();
    }
    /// A connection's player as it first arrives in a world: a new body and
    /// everything else at its start. Joins, resumes and map changes build
    /// on it, so state a field adds starts over unless one of them keeps it.
    #[allow(clippy::too_many_arguments)]
    fn fresh(
        player: Player,
        owner: OwnerId,
        administrator: bool,
        name: String,
        principal: Option<bri_admin::Principal>,
        combat: combat::Combat,
        avatar: Option<bri_content::avatar::Appearance>,
        tick: u64,
    ) -> Self {
        Self {
            player,
            actor: Actor {
                owner,
                administrator,
                ..Default::default()
            },
            name,
            principal,
            combat,
            special: Default::default(),
            control: ControlObject::Player,
            camera: None,
            last_drop_tick: None,
            tutorial: Default::default(),
            temp_color: None,
            temp_look: None,
            uniform: BTreeMap::new(),
            uniform_parts: None,
            unlit_materials: BTreeSet::new(),
            dress: Default::default(),
            current_color: 0,
            fx_can: None,
            talking: false,
            sitting: false,
            nametag_hidden: false,
            voice_muted: false,
            ghost: None,
            input: MoveInput::default(),
            inputs: VecDeque::new(),
            input_drain: InputDrain::default(),
            processed_move: 0,
            seated_pace: SeatedPace::default(),
            seat_since: None,
            clan: Clan::default(),
            taps: [None; 4],
            input_budget: INPUT_BURST,
            last_sequence: 0,
            last_move_sequence: 0,
            awaiting_client: false,
            pending_entry: None,
            last_input_tick: tick,
            sport_datablock: None,
            chosen_body: None,
            body_command_tick: None,
            overlays: None,
            stance: None,
            window_tick: tick,
            actions: 0,
            chats: 0,
            last_chat: None,
            plants: 0,
            random_color: None,
            saves: 0,
            ghost_reports: 0,
            inspection: None,
            last_activate: None,
            activate_level: 0,
            use_held: None,
            thread_timers: Vec::new(),
            water: Default::default(),
            liquid: 0.0,
            look_limits: None,
            respawn_ms: None,
            path: None,
            orbit: None,
            locked: None,
            avatar,
        }
    }
}
/// A client that never reports its load finished still enters: v20 spawned them whatever their machine was doing. Sixty seconds at 120 ticks per second.
const LOAD_ENTRY_FALLBACK_TICKS: u64 = 120 * 60;
/// `serverCmdActivateStuff`'s 320 ms repeat window at 120 ticks per second.
const ACTIVATE_REPEAT_TICKS: u64 = 38;
/// Chat talks for 50 ms per character: 6 ticks at 120 ticks per second.
const TALK_TICKS_PER_CHAR: u64 = 6;
/// Most `playThread` schedules one player's body holds at once.
const MAX_THREAD_TIMERS: usize = 64;
/// One scheduled `playThread` on a player's body.
#[derive(Clone, Debug)]
struct ThreadTimer {
    due: u64,
    thread: u8,
    sequence: String,
}
/// A build save taken off the tick: the world as it was at the command's
/// tick (a clone of the persistent maps, microseconds) with the strip,
/// validation and encoding left for a blocking thread (`finish`).
pub struct DeferredSave {
    world: bri_world::World,
    minigame: Option<serde_json::Value>,
    events: bool,
    ownership: bool,
}
impl DeferredSave {
    /// The saved build: the whole-world work of a save.
    pub fn finish(self) -> Result<bri_world::build::SavedBuild> {
        let mut build =
            bri_world::build::SavedBuild::capture(&self.world, self.events, self.ownership)?;
        build.minigame = self.minigame;
        build.validate()?;
        Ok(build)
    }
}

pub struct Session {
    animations: animation::AnimationClocks,
    body_poses: body_pose::BodyPoseInputs,
    events: events::Events,
    destruction: destruction::Destruction,
    specials: special::Specials,
    highlights: highlight::Highlights,
    copy_jobs: copy_jobs::CopyJobs,
    /// Installed only on the Tutorial map.
    tutorial: Option<Box<tutorial::Tutorial>>,
    bots: bots::Bots,
    /// Where each body marking its footfalls is in its locomotion clip (`footfall_noise`).
    gaits: crate::gait::Gaits,
    vehicles: vehicles::Vehicles,
    riding: riding::Riding,
    minigames: bri_minigames::MinigamesWorld,
    round_results: VecDeque<RoundResult>,
    death_results: VecDeque<DeathResult>,
    damage_results: VecDeque<DamageResult>,
    damage_recorded: u64,
    /// Script snapshots built so far (a work count for tests).
    package_snapshots: std::sync::atomic::AtomicU64,
    spawn_points: Vec<Vec3>,
    spawn_seed: u64,
    /// One-time spawn-brick assignments for a minigame's start/reset wave:
    /// each member is assigned a distinct brick from a shuffled list, which
    /// is re-shuffled and cycled when there aren't enough bricks for
    /// everyone. `pick_spawn` consumes an owner's assignment once; normal
    /// respawns never consult it.
    spawn_wave_assignments: BTreeMap<OwnerId, BrickId>,
    /// Whether `SaveBuild` answers `Accepted` and leaves the build for
    /// `take_deferred_save` (the host loop finishes it off the tick).
    deferred_saves: bool,
    /// A served game holds each player's world entry until their client reports its own load finished (`Command::LoadComplete`); direct joins (tests, replays) enter at once.
    hold_entries: bool,
    deferred_save: Option<DeferredSave>,
    private_notices: VecDeque<(OwnerId, Notice)>,
    /// When each builder no longer here left (for the Public Domain Timeout).
    abandoned_at: BTreeMap<OwnerId, u64>,
    /// When each player last ran `/clearBricks` (the tick).
    cleared_bricks_at: BTreeMap<OwnerId, u64>,
    /// When each player last used `/cancelEvents` (five seconds apart).
    cancelled_events_at: BTreeMap<OwnerId, u64>,
    /// Latest authoritative membership, retained for human reconnects. A fresh
    /// map's journal starts empty, so runtime game IDs cannot cross worlds.
    last_membership: BTreeMap<OwnerId, Option<bri_minigames::GameId>>,
    item_spawners: crate::item_spawners::ItemSpawners,
    spawn_loadout: ToolInventory,
    weapons: bri_weapons::WeaponsWorld,
    /// The weapons pack as authored; `weapons` plays it with the server
    /// settings its bindings read applied ([`weapon_settings`]).
    authored_weapons: Arc<bri_weapons::Pack>,
    /// Server settings the game reads only as it starts, as they were then.
    started_settings: BTreeMap<String, bri_package::setting::SettingValue>,
    /// The values of the settings the weapons play with, by binding name.
    weapon_values: BTreeMap<String, String>,
    weapon_triggers: BTreeMap<OwnerId, weapons::Triggers>,
    /// Items used once without switching to them (`quick_use`).
    quick_uses: BTreeMap<OwnerId, quick_use::QuickUse>,
    /// Where bodies stood over the last half second, for lag compensation.
    body_history: crate::rewind::History,
    weapon_gaps: BTreeMap<String, u64>,
    /// `$Pref::Server::FootballRecord`, in feet, for this server run.
    football_record: u32,
    /// Players whose ammo display is up, so it clears when they put the gun away.
    ammo_shown: BTreeSet<OwnerId>,
    inventory_ammo: BTreeMap<OwnerId, InventoryAmmoSlots>,
    cues: crate::presentation::Cues,
    simulation: Simulation,
    peers: BTreeMap<OwnerId, Peer>,
    /// Players still loading ([`Session::arrive`]).
    arrivals: BTreeMap<OwnerId, Arrival>,
    next_owner: OwnerId,
    chat: VecDeque<ChatLine>,
    next_chat: u64,
    departed: BTreeMap<
        OwnerId,
        (
            String,
            bool,
            Option<bri_content::avatar::Appearance>,
            Option<bri_admin::Principal>,
        ),
    >,
    /// A restarted host's mini-game (a recovery or shutdown save's), set up
    /// again for the player who ran it when they join
    /// ([`Session::hold_minigame`]).
    held_minigame: Option<serde_json::Value>,
    dirty: dirty::Dirty,
    load_pace: build_load::LoadPace,
    load_clock: build_load::LoadClock,
    notices: VecDeque<String>,
    tool_catalog: ToolCatalog,
    undo: BTreeMap<OwnerId, undo::UndoStack>,
    /// Each player's copied build (`copy_build`), waiting to be placed.
    blueprints: BTreeMap<OwnerId, Arc<crate::blueprint::Blueprint>>,
    /// What each held copy was taken from, by which Add-On.
    copies: BTreeMap<OwnerId, blueprints::HeldCopy>,
    /// Each player's pause between copy plants (`plant_wait`).
    plant_waits: BTreeMap<OwnerId, blueprints::PlantWait>,
    /// Copies being saved or loaded by name, and where they are kept.
    saved_copies: copy_store::SavedCopies,
    /// Where host-only Add-On data (presets, server-scope settings) lives;
    /// `None` keeps it in memory for this run.
    addon_data: Option<std::sync::Arc<dyn AddOnData>>,
    /// The host's game version, for Add-Ons to show (`game_version()`).
    game_version: String,
    /// The map being played, for `map_id()` (empty until the host says).
    map_id: String,
    /// The image each player held in their right hand last tick, for
    /// images' `mount` and `unmount` commands.
    held_images: BTreeMap<OwnerId, String>,
    /// Bricks' mirror images, found as mirrored copies are placed.
    mirrors: crate::mirror::Mirrors,
    /// v20 `%client.lastPrint[%ar]`: each player's last applied print per
    /// lowercase aspect ratio, used for the next brick of that aspect.
    last_prints: BTreeMap<OwnerId, BTreeMap<String, String>>,
    avatar_catalog: Option<bri_content::avatar::Package>,
    bulk_window_tick: u64,
    bulk_requests: u32,
    save_requests: u32,
    admin: admin::AdminRuntime,
    admin_disconnects: VecDeque<OwnerId>,
    /// Plain-words close message for a pending admin disconnect.
    admin_disconnect_messages: BTreeMap<OwnerId, String>,
    /// Players whose voice an admin has muted (the host relays none of it).
    voice_muted: BTreeSet<OwnerId>,
    voice_muted_principals: BTreeSet<bri_admin::Principal>,
    /// v20 `$Server::LAN`: single-player and LAN hosts use the looser brick
    /// damage rules.
    lan_host: bool,
    /// The save being loaded brick batch by brick batch.
    loading: Option<Box<build_load::Loading>>,
    /// Where a rule's `load_world_save` reads its saves from (the host's
    /// content root); without one rules cannot load world saves at all.
    world_save_root: Option<std::path::PathBuf>,
    /// Admin `/timeScale` (`setTimeScale`), 0.2 to 2.
    time_scale: f32,
    trust: trust::TrustBook,
    /// Admin Change Map choices and the pending request.
    map_list: Vec<MapListing>,
    map_change: Option<(OwnerId, String)>,
    /// Enabled mod packages and the gameplay they define.
    packages: Option<Box<packages::PackageHost>>,
    /// Bumped whenever package state a client sees may have changed
    /// (`package_state_revision`).
    package_revision: u64,
    /// v20's player datablocks, then every enabled package's archetypes.
    /// Clients receive the table with the checkpoint.
    archetypes: crate::archetype::Archetypes,
    /// Bodies the host's enabled Add-Ons have that this game left out, each
    /// with why (`set_absent_bodies`), so `/body` can say so.
    absent_bodies: Vec<bodies::AbsentBody>,
    /// Bodies the host tuned while the game runs (`/tune`).
    tuned: tuning::Tuned,
    /// Mount points by body model, for bodies that declare none.
    body_mounts: BTreeMap<String, Vec<crate::archetype::MountPoint>>,
    /// Bodies' hands and images' barrels, for shots from the muzzle.
    grips: grips::Grips,
    breakables: breakables::Breakables,
    /// The map's teleporters (`set_teleporters`).
    map_teleporters: teleporters::MapTeleporters,
    /// The map's named boxes (`set_volumes`).
    map_volumes: Vec<bri_content::scene::Volume>,
    /// Add-On map light rules (`set_map_lights`), replicated to clients.
    map_lights: Vec<map_lights::MapLightRule>,
    /// The map's keyed movers (doors) and where each is in its motion.
    map_movers: map_movers::MapMovers,
    /// The music an Add-On rule plays for everyone (`play_music_all`),
    /// sent to joiners too; cleared by a map change.
    music: Option<MusicPlay>,
    /// The ambient beds Add-On rules play for everyone (`play_ambient_all`)
    /// by key, sent to joiners too; cleared by a map change.
    ambient: BTreeMap<String, AmbientPlay>,
    /// Add-On world shapes (`show_shapes`), replicated to clients.
    world_shapes: world_shapes::WorldShapes,
    /// The live environment over the map's own (Admin Menu Environment,
    /// Add-Ons' `set_environment`), replicated to clients.
    environment: bri_content::atmosphere::Settings,
    /// Holds, pushes and Add-On vehicles (`physics` operations).
    movables: movables::Movables,
    /// Recent trips through portals, for whatever follows things across.
    crossings: crossings::Crossings,
    /// What this session reads from outside the game (the clock, the
    /// load budget, files) while a match is recorded or replayed
    /// ([`crate::replay`]); `None` reads it directly.
    tape: Option<crate::replay::Tape>,
}
impl Session {
    pub fn new(simulation: Simulation) -> Self {
        // Existing native owners, and every number the world has recorded
        // for a player, stay out of reach of new joins.
        let world = simulation.state();
        let next_owner = world
            .bricks
            .values()
            .map(|b| b.owner)
            .chain(world.owners.keys().copied())
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut weapons = inventory::core_runtime();
        weapons.tick = simulation.state().tick;
        Self {
            events: Default::default(),
            destruction: Default::default(),
            animations: Default::default(),
            body_poses: Default::default(),
            archetypes: Default::default(),
            absent_bodies: Vec::new(),
            tuned: Default::default(),
            body_mounts: BTreeMap::new(),
            grips: Default::default(),
            breakables: Default::default(),
            map_teleporters: Default::default(),
            map_volumes: Vec::new(),
            map_lights: Vec::new(),
            map_movers: Default::default(),
            music: None,
            ambient: BTreeMap::new(),
            world_shapes: Default::default(),
            environment: Default::default(),
            movables: Default::default(),
            crossings: Default::default(),
            specials: Default::default(),
            highlights: Default::default(),
            copy_jobs: Default::default(),
            tutorial: None,
            bots: Default::default(),
            gaits: Default::default(),
            vehicles: Default::default(),
            riding: Default::default(),
            minigames: combat::new_world(
                bri_minigames::Catalog::minimal_vanilla(),
                &Default::default(),
            ),
            round_results: VecDeque::new(),
            death_results: VecDeque::new(),
            damage_results: VecDeque::new(),
            damage_recorded: 0,
            package_snapshots: std::sync::atomic::AtomicU64::new(0),
            spawn_points: Vec::new(),
            spawn_seed: 0x9E37_79B9_7F4A_7C15,
            spawn_wave_assignments: BTreeMap::new(),
            private_notices: VecDeque::new(),
            deferred_saves: false,
            hold_entries: false,
            deferred_save: None,
            abandoned_at: BTreeMap::new(),
            cleared_bricks_at: BTreeMap::new(),
            cancelled_events_at: BTreeMap::new(),
            last_membership: BTreeMap::new(),
            item_spawners: Default::default(),
            spawn_loadout: ToolInventory::default(),
            authored_weapons: weapons.pack.clone(),
            started_settings: BTreeMap::new(),
            weapon_values: BTreeMap::new(),
            weapon_triggers: BTreeMap::new(),
            quick_uses: BTreeMap::new(),
            body_history: Default::default(),
            weapon_gaps: BTreeMap::new(),
            football_record: 0,
            ammo_shown: BTreeSet::new(),
            inventory_ammo: BTreeMap::new(),
            weapons,
            cues: Default::default(),
            simulation,
            peers: BTreeMap::new(),
            arrivals: BTreeMap::new(),
            next_owner,
            chat: VecDeque::new(),
            next_chat: 1,
            departed: BTreeMap::new(),
            held_minigame: None,
            dirty: dirty::Dirty::default(),
            load_pace: build_load::LoadPace::Budget,
            load_clock: Default::default(),
            notices: VecDeque::new(),
            tool_catalog: ToolCatalog::default(),
            undo: BTreeMap::new(),
            blueprints: BTreeMap::new(),
            copies: BTreeMap::new(),
            plant_waits: BTreeMap::new(),
            saved_copies: Default::default(),
            addon_data: None,
            game_version: "dev".into(),
            map_id: String::new(),
            held_images: BTreeMap::new(),
            mirrors: Default::default(),
            last_prints: BTreeMap::new(),
            avatar_catalog: None,
            bulk_window_tick: 0,
            bulk_requests: 0,
            save_requests: 0,
            admin: admin::AdminRuntime::default(),
            admin_disconnects: VecDeque::new(),
            admin_disconnect_messages: BTreeMap::new(),
            voice_muted: BTreeSet::new(),
            voice_muted_principals: BTreeSet::new(),
            lan_host: false,
            loading: None,
            world_save_root: None,
            time_scale: 1.0,
            trust: Default::default(),
            map_list: Vec::new(),
            map_change: None,
            packages: None,
            package_revision: 0,
            tape: None,
        }
    }
    /// Record or replay what this session reads from outside the game
    /// ([`crate::replay::Tape`]); `None` reads it directly again.
    pub fn set_tape(&mut self, tape: Option<crate::replay::Tape>) {
        self.tape = tape;
    }
    /// A value read from outside the game: taken from the replayed match,
    /// or read live (and kept, while recording).
    pub(crate) fn outside<T: crate::replay::Outside>(&self, live: impl FnOnce() -> T) -> T {
        crate::replay::outside(self.tape.as_ref(), live)
    }
    /// Seconds since the Unix epoch, for bans and administration.
    pub(crate) fn wall_clock(&self) -> u64 {
        self.outside(crate::replay::WallClock::now).0
    }
    /// Mark a single-player or LAN host (v20 `$Server::LAN`).
    pub fn set_lan_host(&mut self, lan: bool) {
        self.lan_host = lan;
        self.refresh_trust();
    }
    /// Where a rule's `load_world_save` reads its saves from (the host's
    /// content root). Without one rules cannot load world saves at all.
    pub fn set_world_save_root(&mut self, root: std::path::PathBuf) {
        self.world_save_root = Some(root);
    }
    pub fn simulation(&self) -> &Simulation {
        &self.simulation
    }
    pub fn cue_cursor(&self) -> u64 {
        self.cues.cursor()
    }
    pub fn dropped_cues(&self) -> u64 {
        self.cues.dropped()
    }
    pub fn take_cues(&mut self) -> Vec<crate::presentation::Cue> {
        self.cues.take()
    }
    pub fn set_avatar_catalog(&mut self, catalog: bri_content::avatar::Package) -> Result<()> {
        ensure!(
            self.peers.is_empty() && self.departed.is_empty(),
            "Cannot replace a live avatar catalog"
        );
        catalog.validate()?;
        self.avatar_catalog = Some(catalog);
        Ok(())
    }
    /// Install administrator login credentials before clients enter the session.
    /// Join passwords belong to transport admission and are configured separately.
    pub fn set_admin_passwords(
        &mut self,
        admin: bri_admin::Secret,
        super_admin: bri_admin::Secret,
    ) -> Result<()> {
        ensure!(
            self.peers.is_empty() && self.departed.is_empty(),
            "Administrator passwords can only be configured before clients connect"
        );
        // Validate both values before changing either slot so configuration is atomic.
        admin.validate()?;
        super_admin.validate()?;
        self.admin.set_passwords(admin, super_admin);
        Ok(())
    }
    pub fn avatars(&self) -> BTreeMap<OwnerId, bri_content::avatar::Appearance> {
        self.peers
            .iter()
            .filter_map(|(id, p)| {
                let mut avatar = p.avatar.clone()?;
                if let Some(uniform) = &p.uniform_parts {
                    uniform.dress(&mut avatar, self.avatar_catalog.as_ref());
                }
                avatar.unlit = p.unlit_materials.clone();
                for (slot, color) in &p.uniform {
                    avatar.colors.insert(slot.clone(), *color);
                }
                if let Some(look) = &p.temp_look {
                    look.apply(&mut avatar);
                }
                if let Some(temp) = &p.temp_color {
                    temp.apply(&mut avatar);
                }
                avatar.dress = p.dress.clone();
                Some((*id, avatar))
            })
            .collect()
    }
    /// The one writer of a player's administrator flag: the actor that
    /// guards bricks and commands and the minigame roster read the same role.
    pub(crate) fn set_role(&mut self, owner: OwnerId, administrator: bool) -> Result<()> {
        let peer = self
            .peers
            .get_mut(&owner)
            .context("Administration target is not in the session")?;
        peer.actor.administrator = administrator;
        self.minigames
            .set_admin(peer.combat.player, administrator)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    pub fn is_administrator(&self, owner: OwnerId) -> bool {
        self.peers
            .get(&owner)
            .is_some_and(|p| p.actor.administrator)
    }
    /// Spawn/admin are local server decisions, never fields from a join packet.
    /// A new body for `owner`: at `spawn` when it is clear, else at the
    /// first clear map spawn point, else at `spawn` regardless. Builds over
    /// every spawn point never lock players out (v20 `spawnPlayer` places the
    /// body whatever is there, as a respawn here does). A session that was
    /// given no spawn points refuses an obstructed `spawn`, so its caller can
    /// try its own next candidate.
    fn place_player(&mut self, owner: OwnerId, spawn: Vec3) -> Result<Player> {
        let tuning = PlayerTuning::default();
        let physics = &mut self.simulation.physics;
        if self.spawn_points.is_empty() {
            return Player::spawn(physics, owner, spawn, tuning);
        }
        let clear = std::iter::once(spawn)
            .chain(self.spawn_points.iter().copied())
            .find(|at| Player::clear(physics, *at, &tuning));
        match clear {
            Some(at) => Player::spawn(physics, owner, at, tuning),
            None => Player::spawn_overlapping(physics, owner, spawn, tuning),
        }
    }
    pub fn join(&mut self, name: String, spawn: Vec3, administrator: bool) -> Result<OwnerId> {
        self.join_verified(name, spawn, administrator, None)
    }
    /// [`Self::join_verified`] for a player whose game is still loading the world on its own PC: they cannot
    /// be hurt until their first move arrives, so a hazard that fires while a slow machine compiles its
    /// graphics (a Stress Lab creeper every ten seconds) does not kill a player who has not yet seen the map.
    pub fn join_client(
        &mut self,
        name: String,
        spawn: Vec3,
        trusted_host: bool,
        principal: Option<bri_admin::Principal>,
    ) -> Result<OwnerId> {
        let owner = self.join_verified(name, spawn, trusted_host, principal)?;
        if let Some(peer) = self.peers.get_mut(&owner) {
            peer.awaiting_client = true;
        }
        Ok(owner)
    }
    /// Register a transport-verified persistent principal. Callers must verify
    /// proof of possession before passing a principal here.
    pub fn join_verified(
        &mut self,
        name: String,
        spawn: Vec3,
        trusted_host: bool,
        principal: Option<bri_admin::Principal>,
    ) -> Result<OwnerId> {
        self.join_inner(name, spawn, trusted_host, false, principal, false)
    }
    /// Replace the host's Server Settings (v20's `$Pref::Server::*`); the
    /// same as the host's Admin > Server Settings. Tests and tools that plant
    /// faster than a player could raise the limits here.
    pub fn set_server_settings(&mut self, settings: bri_admin::ServerSettings) -> Result<()> {
        settings.validate()?;
        self.admin.settings = settings;
        self.start_weapon_settings();
        Ok(())
    }
    /// The host's current Server Settings.
    pub fn server_settings(&self) -> &bri_admin::ServerSettings {
        &self.admin.settings
    }
    /// `name`, or `name 2`, `name 3`... when a connected player has it.
    fn unique_name(&self, name: String) -> String {
        self.unique_name_except(&name, None)
    }
    /// `wanted` if no other connected player uses it (ignoring case), else
    /// the first free "wanted 2", "wanted 3"... within `MAX_PLAYER_NAME`.
    fn unique_name_except(&self, wanted: &str, except: Option<OwnerId>) -> String {
        let wanted = wanted.trim();
        let taken = |candidate: &str| {
            self.peers
                .iter()
                .any(|(id, p)| Some(*id) != except && same_name(&p.name, candidate))
                || self
                    .arrivals
                    .iter()
                    .any(|(id, a)| Some(*id) != except && same_name(&a.name, candidate))
        };
        if !taken(wanted) {
            return wanted.to_string();
        }
        (2..=65u32)
            .map(|n| {
                let suffix = format!(" {n}");
                let mut base = wanted.to_string();
                while base.chars().count() + suffix.len() > MAX_PLAYER_NAME {
                    base.pop();
                }
                format!("{}{suffix}", base.trim_end())
            })
            .find(|candidate| !taken(candidate))
            .unwrap_or_else(|| wanted.to_string())
    }
    /// A player's clan tags: from their join, then from Avatar screen Done.
    pub fn set_clan(&mut self, owner: OwnerId, wanted: &Clan) -> Result<()> {
        let clan = wanted.cleaned();
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        if peer.clan == clan {
            return Ok(());
        }
        peer.clan = clan.clone();
        // Surrounding spaces go quietly, as in v20; anything else is told.
        if clan.prefix != wanted.prefix.trim() || clan.suffix != wanted.suffix.trim() {
            eprintln!(
                "Player {owner}: clan tags {} {} taken as {:?} {:?}",
                logged_name(&wanted.prefix),
                logged_name(&wanted.suffix),
                clan.prefix,
                clan.suffix
            );
            self.private_chat(
                owner,
                format!(
                    "Your clan tags were changed to \"{}\" and \"{}\".",
                    clan.prefix, clan.suffix
                ),
            );
        }
        Ok(())
    }
    /// Every connected player's clan tags, for those who have any.
    pub fn clans(&self) -> BTreeMap<OwnerId, Clan> {
        self.peers
            .iter()
            .filter(|(_, p)| p.clan != Clan::default())
            .map(|(id, p)| (*id, p.clan.clone()))
            .collect()
    }
    /// A connected player changed their name (Avatar screen Done).
    fn rename(&mut self, owner: OwnerId, wanted: &str) -> Result<()> {
        self.peers.get(&owner).context("Unknown connection")?;
        let cleaned = clean_player_name(wanted);
        if cleaned != wanted.trim() {
            eprintln!(
                "Player {owner}: name {} taken as {cleaned:?}",
                logged_name(wanted)
            );
            if let Some(note) = name_note(wanted, &cleaned) {
                self.private_chat(owner, note);
            }
        }
        let name = self.unique_name_except(&cleaned, Some(owner));
        let peer = self.peers.get(&owner).context("Unknown connection")?;
        if peer.name == name {
            return Ok(());
        }
        let old = peer.name.clone();
        let player = peer.combat.player;
        // Bricks show the owner record's name while the player is away.
        let record = peer
            .principal
            .map(|p| bri_world::OwnerRecord::new(p.0, name.clone()))
            .filter(|r| self.simulation.state().owner_of(&r.principal) == Some(owner));
        self.admin.rename(owner, name.clone())?;
        if let Some(record) = record {
            self.simulation.claim_owner(owner, record)?;
        }
        let _ = self.minigames.rename(player, name.clone());
        self.peers
            .get_mut(&owner)
            .context("Unknown connection")?
            .name = name.clone();
        self.system_chat(format!("{old} is now known as {name}."));
        Ok(())
    }
    /// `rules_placed`: a bot Add-On rules placed this tick — it enters
    /// without a player-join presentation (no spawn poof; its own script
    /// plays one where it wants).
    fn join_inner(
        &mut self,
        name: String,
        spawn: Vec3,
        trusted_host: bool,
        is_bot: bool,
        principal: Option<bri_admin::Principal>,
        rules_placed: bool,
    ) -> Result<OwnerId> {
        let admitted = self.admit(name, trusted_host, is_bot, principal)?;
        let owner = admitted.owner;
        let (player, combat) = match self.embody(owner, &admitted.name, admitted.role, spawn) {
            Ok(body) => body,
            Err(error) => {
                self.admin_disconnect(owner);
                return Err(error);
            }
        };
        self.settle(
            admitted,
            Clan::default(),
            principal,
            trusted_host,
            is_bot,
            (player, combat),
            Greeting::Whole,
            rules_placed,
        )?;
        Ok(owner)
    }
    /// `GameConnection::onConnectRequest` and `onConnect`: the name, the
    /// owner number and the administration role a connection plays under.
    fn admit(
        &mut self,
        name: String,
        trusted_host: bool,
        is_bot: bool,
        principal: Option<bri_admin::Principal>,
    ) -> Result<Admitted> {
        ensure!(
            self.peers.len() + self.arrivals.len() < MAX_PARTICIPANTS,
            "Server is full"
        );
        let wanted = name;
        let name = clean_player_name(&wanted);
        let cleaned = name != wanted.trim();
        // Two players with one name cannot be told apart in chat or the
        // player list (everyone starts as "Blockhead"): the later gets a number.
        let name = self.unique_name(name);
        // A returning player builds under the owner number they had in this
        // world, so their bricks are theirs again after leaving or a
        // restart. A number held by a live connection is not handed out
        // twice; that connection gets a fresh number instead. A number left
        // by a dropped connection of the same principal is taken over.
        let record = principal
            .filter(|_| !is_bot)
            .map(|p| bri_world::OwnerRecord::new(p.0, name.clone()));
        let returning = record
            .as_ref()
            .and_then(|r| self.simulation.state().owner_of(&r.principal))
            .filter(|n| !self.peers.contains_key(n) && !self.arrivals.contains_key(n));
        let owner = match returning {
            Some(owner) => owner,
            None => {
                // Spent even if the join fails below, so a claimed number is
                // never offered again.
                let owner = self.next_owner;
                self.next_owner = owner.checked_add(1).context("Owner IDs exhausted")?;
                owner
            }
        };
        if let Some(record) = record {
            let known = self
                .simulation
                .state()
                .owner_of(&record.principal)
                .is_some();
            if returning.is_some() || !known {
                self.simulation.claim_owner(owner, record)?;
            }
        }
        let role = self.admin_connect(owner, name.clone(), trusted_host, is_bot, principal)?;
        Ok(Admitted {
            owner,
            name,
            wanted,
            cleaned,
            role,
        })
    }
    /// A new body for an admitted player at `spawn`, with its inventory
    /// and combat state. Undone on failure, except the administration
    /// role, which the caller keeps or lets go.
    fn embody(
        &mut self,
        owner: OwnerId,
        name: &str,
        role: bri_admin::Role,
        spawn: Vec3,
    ) -> Result<(Player, combat::Combat)> {
        let player = self.place_player(owner, spawn)?;
        if let Err(error) = self.spawn_inventory(owner) {
            player.despawn(&mut self.simulation.physics);
            return Err(error);
        }
        match self.combat_connect(owner, name, role.is_admin()) {
            Ok(combat) => Ok((player, combat)),
            Err(error) => {
                self.weapons.remove_actor(bri_weapons::ActorId(owner));
                player.despawn(&mut self.simulation.physics);
                Err(error)
            }
        }
    }
    /// The embodied player enters the world: `GameConnection::onClientEnterGame`.
    #[allow(clippy::too_many_arguments)]
    fn settle(
        &mut self,
        admitted: Admitted,
        clan: Clan,
        principal: Option<bri_admin::Principal>,
        trusted_host: bool,
        is_bot: bool,
        (player, combat): (Player, combat::Combat),
        greeting: Greeting,
        rules_placed: bool,
    ) -> Result<()> {
        let Admitted {
            owner,
            name,
            wanted,
            cleaned,
            role,
        } = admitted;
        let tick = self.simulation.state().tick;
        let avatar = self.avatar_catalog.as_ref().map(|c| c.defaults.clone());
        let mut peer = Peer::fresh(
            player,
            owner,
            role.is_admin(),
            name.clone(),
            principal,
            combat,
            avatar,
            tick,
        );
        peer.clan = clan;
        // A served game holds a player's entry until their client reports its own load finished (`Command::LoadComplete`): spawning them now would put them in a world they cannot see yet. Bots have no loading client and enter at once, as do direct joins (tests, replays).
        let held = !is_bot && self.hold_entries;
        if held {
            peer.pending_entry = Some((rules_placed, tick));
        }
        self.peers.insert(owner, peer);
        if held {
            // V21 created no player before the client's load was done: the
            // embodied placeholder waits held out of the world instead of
            // hanging or falling at its drop point until the entry lands
            // (#472).
            self.hold_pending_body(owner, tick);
        }
        // A fresh join replaces the dropped connection it took the number from.
        self.departed.remove(&owner);
        self.abandoned_at.remove(&owner);
        if !held {
            self.enter_world(owner, rules_placed)?;
        }
        if !is_bot {
            self.greet(owner, &name, role, trusted_host, greeting);
        }
        if cleaned && greeting == Greeting::Whole {
            eprintln!(
                "Player {owner}: name {} taken as {name:?}",
                logged_name(&wanted)
            );
            if !is_bot && let Some(note) = name_note(&wanted, &name) {
                self.private_chat(owner, note);
            }
        }
        self.refresh_trust();
        // A bot is not yet registered as one here; it never joins as a
        // player for Add-Ons.
        if !is_bot {
            self.packages_joined(owner);
        }
        // A held player enters the server's game (and any held minigame) when their client reports `Command::LoadComplete`; everyone else does it now. The music list is presentation only and goes out either way.
        if !held {
            self.join_server_game(owner)?;
            if !is_bot {
                self.restore_held_minigame(owner);
            }
        }
        if !is_bot {
            self.notify_music_tracks(owner);
        }
        Ok(())
    }
    /// A connection the host accepted while the player still downloads the
    /// server's Add-Ons and loads the map, as v20's `GameConnection::onConnect`
    /// runs before the client loads: everyone is told they connected, and
    /// they read and send chat. They have no body and do nothing else until
    /// [`Session::enter_arrival`]. Call only with a transport-verified
    /// principal, as [`Session::join_verified`].
    pub fn arrive(
        &mut self,
        name: String,
        clan: &Clan,
        trusted_host: bool,
        principal: Option<bri_admin::Principal>,
    ) -> Result<OwnerId> {
        let admitted = self.admit(name, trusted_host, false, principal)?;
        let owner = admitted.owner;
        let wanted_clan = clan;
        let clan = clan.cleaned();
        self.arrivals.insert(
            owner,
            Arrival {
                name: admitted.name.clone(),
                clan: clan.clone(),
                principal,
                trusted_host,
                role: admitted.role,
                window_tick: self.simulation.state().tick,
                chats: 0,
                last_chat: None,
                talking: false,
            },
        );
        self.greet(
            owner,
            &admitted.name,
            admitted.role,
            trusted_host,
            Greeting::Connected,
        );
        if admitted.cleaned {
            eprintln!(
                "Player {owner}: name {} taken as {:?}",
                logged_name(&admitted.wanted),
                admitted.name
            );
            if let Some(note) = name_note(&admitted.wanted, &admitted.name) {
                self.private_chat(owner, note);
            }
        }
        if clan.prefix != wanted_clan.prefix.trim() || clan.suffix != wanted_clan.suffix.trim() {
            self.private_chat(
                owner,
                format!(
                    "Your clan tags were changed to \"{}\" and \"{}\".",
                    clan.prefix, clan.suffix
                ),
            );
        }
        Ok(owner)
    }
    /// Players still loading ([`Session::arrive`]), by owner, with their names.
    pub fn arrivals(&self) -> BTreeMap<OwnerId, String> {
        self.arrivals
            .iter()
            .map(|(owner, a)| (*owner, a.name.clone()))
            .collect()
    }
    /// A live public roster for accepted connections, including those still
    /// downloading. This is presentation data and grants no gameplay authority.
    pub fn connected_players(&self) -> Vec<ConnectedPlayer> {
        self.peers
            .iter()
            .map(|(&owner, p)| ConnectedPlayer {
                owner,
                name: p.name.clone(),
                bot: self.is_bot(owner),
                loading: false,
                score: self
                    .minigames
                    .player(p.combat.player)
                    .map_or(0, |s| s.score),
                administrator: p.actor.administrator,
                super_admin: self.admin.rank(owner).0,
                principal: p.principal.map(|p| p.0),
            })
            .chain(self.arrivals.iter().map(|(&owner, a)| ConnectedPlayer {
                owner,
                name: a.name.clone(),
                bot: false,
                loading: true,
                score: 0,
                administrator: a.role.is_admin(),
                super_admin: self.admin.rank(owner).0,
                principal: a.principal.map(|p| p.0),
            }))
            .collect()
    }
    /// Authoritative typing names, including accepted connections still loading.
    pub fn talking_names(&self) -> BTreeMap<OwnerId, String> {
        self.peers
            .iter()
            .filter(|(_, peer)| peer.talking)
            .map(|(owner, peer)| (*owner, peer.name.clone()))
            .chain(
                self.arrivals
                    .iter()
                    .filter(|(_, arrival)| arrival.talking)
                    .map(|(owner, arrival)| (*owner, arrival.name.clone())),
            )
            .collect()
    }
    /// A loading player has the map and the server's Add-Ons and spawns at
    /// `spawn`: `GameConnection::onClientEnterGame` and the first
    /// `spawnPlayer`. Everyone else is told they spawned. On failure the
    /// player stays loading, so the host can try the next spawn point.
    pub fn enter_arrival(&mut self, owner: OwnerId, spawn: Vec3) -> Result<()> {
        let arrival = self
            .arrivals
            .get(&owner)
            .context("That player is not loading")?;
        let (name, role) = (arrival.name.clone(), arrival.role);
        let body = self.embody(owner, &name, role, spawn)?;
        let arrival = self
            .arrivals
            .remove(&owner)
            .context("That player is not loading")?;
        let admitted = Admitted {
            owner,
            wanted: name.clone(),
            name,
            cleaned: false,
            role,
        };
        self.settle(
            admitted,
            arrival.clan,
            arrival.principal,
            arrival.trusted_host,
            false,
            body,
            Greeting::Spawned,
            false,
        )?;
        // What they said while loading still counts against their pace.
        if let Some(peer) = self.peers.get_mut(&owner) {
            peer.window_tick = arrival.window_tick;
            peer.chats = arrival.chats;
            peer.last_chat = arrival.last_chat;
            peer.talking = arrival.talking;
        }
        Ok(())
    }
    /// `serverCmdMessageSent` from a player still loading: the same checks
    /// and the same line as [`Command::Chat`], without a body to talk with.
    /// Typing status is also accepted; gameplay still requires a body.
    fn arrival_command(&mut self, owner: OwnerId, command: Command) -> Result<Reply> {
        if let Command::Talking(talking) = command {
            self.arrivals
                .get_mut(&owner)
                .context("Unknown connection")?
                .talking = talking;
            return Ok(Reply::Accepted);
        }
        let Command::Chat(text) = command else {
            anyhow::bail!("You are still loading");
        };
        let tick = self.simulation.state().tick;
        let arrival = self
            .arrivals
            .get_mut(&owner)
            .context("Unknown connection")?;
        if tick - arrival.window_tick >= 120 {
            arrival.window_tick = tick;
            arrival.chats = 0;
        }
        arrival.chats = arrival.chats.saturating_add(1);
        ensure!(arrival.chats <= CHATS_PER_SECOND, "Chat rate exceeded");
        ensure!(
            !text.trim().is_empty() && text.len() <= 256 && !text.chars().any(char::is_control),
            "Invalid chat message"
        );
        let text: String = text
            .chars()
            .take(self.admin.settings.max_chat_length as usize)
            .collect();
        let trimmed = text.trim().to_string();
        let repeated = arrival.last_chat.as_ref().is_some_and(|(last, at)| {
            last.eq_ignore_ascii_case(&trimmed) && tick - at < REPEAT_CHAT_TICKS
        });
        arrival.last_chat = Some((trimmed, tick));
        if repeated {
            arrival.chats = arrival.chats.max(CHATS_PER_SECOND);
        }
        let (name, clan) = (arrival.name.clone(), arrival.clan.clone());
        if repeated {
            self.notify(
                owner,
                Notice::Chat("\u{E005}Do not repeat yourself.".into()),
            );
        }
        if self.chat_filtered(owner, &text) {
            return Ok(Reply::Accepted);
        }
        self.push_chat(owner, name, clan, text, tick)?;
        Ok(Reply::Accepted)
    }
    fn push_chat(
        &mut self,
        owner: OwnerId,
        name: String,
        clan: Clan,
        text: String,
        tick: u64,
    ) -> Result<()> {
        let next = self
            .next_chat
            .checked_add(1)
            .context("Chat IDs exhausted")?;
        self.chat.push_back(ChatLine {
            id: self.next_chat,
            owner,
            name,
            clan,
            text,
            tick,
            tag: None,
        });
        self.next_chat = next;
        if self.chat.len() > 100 {
            self.chat.pop_front();
        }
        Ok(())
    }
    /// The newest chat line's id: a player joining now has seen nothing
    /// after it.
    pub fn chat_cursor(&self) -> u64 {
        self.next_chat - 1
    }
    /// `GameConnection::startLoad` and `spawnPlayer`'s first spawn: the
    /// default `$Pref::Server::WelcomeMessage` to the joiner, "connected."
    /// to everyone else as the connection is accepted, then the auto-admin
    /// line to all (v20's `autoAdminCheck` runs on connect, not on spawn);
    /// "spawned." when the player enters the world.
    fn greet(
        &mut self,
        owner: OwnerId,
        name: &str,
        role: bri_admin::Role,
        host: bool,
        greeting: Greeting,
    ) {
        if greeting != Greeting::Spawned {
            self.notify(
                owner,
                Notice::Chat(format!("\u{E002}Welcome to Blockland {name}.")),
            );
            self.announce(owner, "connected.", "ClientJoinSound");
            let how = match (role, host) {
                (bri_admin::Role::SuperAdmin, true) => Some("Super Admin (Host)"),
                (bri_admin::Role::SuperAdmin, false) => Some("Super Admin (Auto)"),
                (bri_admin::Role::Admin, _) => Some("Admin (Auto)"),
                _ => None,
            };
            if let Some(how) = how {
                self.admin_announce(format!("\u{E002}{name} has become {how}"));
            }
        }
        if greeting == Greeting::Connected {
            return;
        }
        for other in self.human_peers_except(owner) {
            self.notify(other, Notice::Chat(format!("\u{E001}{name} spawned.")));
        }
    }
    /// Every player but `owner` and the bots, those still loading included.
    fn human_peers_except(&self, owner: OwnerId) -> Vec<OwnerId> {
        let mut humans: Vec<OwnerId> = self
            .peers
            .keys()
            .copied()
            .filter(|o| *o != owner && !self.bots.is_bot(*o))
            .collect();
        humans.extend(self.arrivals.keys().copied().filter(|o| *o != owner));
        humans
    }
    /// `MessageAll('MsgAdminForce', ...)`: a server line for everyone. The
    /// v20 client's `handleAdminForce` plays `AdminSound` with every one.
    pub(super) fn admin_announce(&mut self, text: String) {
        for other in self.human_peers_except(0) {
            self.notify(other, Notice::Chat(text.clone()));
            self.notify(other, Notice::Sound("AdminSound".into()));
        }
    }
    /// `MsgClientJoin` / `onDrop` lines and sounds for everyone else.
    fn announce(&mut self, owner: OwnerId, what: &str, sound: &str) {
        let Some(name) = self
            .peers
            .get(&owner)
            .map(|p| p.name.clone())
            .or_else(|| self.arrivals.get(&owner).map(|a| a.name.clone()))
        else {
            return;
        };
        for other in self.human_peers_except(owner) {
            self.notify(other, Notice::Chat(format!("\u{E001}{name} {what}")));
            self.notify(other, Notice::Sound(sound.into()));
        }
    }
    pub fn disconnect(&mut self, owner: OwnerId) -> Result<()> {
        self.voice_muted.remove(&owner);
        // Left while still loading: they had nothing in the world to undo.
        if self.arrivals.contains_key(&owner) {
            self.announce(owner, "has left the game.", "ClientDropSound");
            self.arrivals.remove(&owner);
            self.admin_disconnect(owner);
            self.abandoned_at
                .insert(owner, self.simulation.state().tick);
            return Ok(());
        }
        if !self.bots.is_bot(owner) {
            self.announce(owner, "has left the game.", "ClientDropSound");
        }
        self.package_leave(owner);
        self.forget_panel(owner);
        self.eject(owner);
        self.release_riders(owner);
        let peer = self.peers.remove(&owner).context("Unknown connection")?;
        self.forget_animation_owner(owner);
        self.crossings
            .forget(bri_package_runtime::ops::ObjectRef::Player(owner));
        self.admin_disconnect(owner);
        self.weapons.remove_actor(bri_weapons::ActorId(owner));
        self.weapon_triggers.remove(&owner);
        self.last_prints.remove(&owner);
        self.ammo_shown.remove(&owner);
        self.inventory_ammo.remove(&owner);
        self.abandoned_at
            .insert(owner, self.simulation.state().tick);
        self.forget_copy_job(owner);
        self.forget_blueprint(owner);
        self.plant_waits.remove(&owner);
        self.forget_world_shapes(owner);
        self.forget_copy_requests(owner);
        self.forget_mover(owner);
        self.departed.insert(
            owner,
            (
                peer.name,
                peer.actor.administrator,
                peer.avatar,
                peer.principal,
            ),
        );
        peer.player.despawn(&mut self.simulation.physics);
        self.release_spies(owner);
        self.combat_disconnect(peer.combat.player);
        // Human reconnects retain their authoritative entry grant. Bots have
        // no reconnecting connection, and map adoption starts a fresh journal.
        if self.bots.is_bot(owner) {
            self.last_membership.remove(&owner);
        }
        self.trust_disconnect(owner);
        self.set_steering_prefs(owner, DEFAULT_STEERING.0, DEFAULT_STEERING.1);
        Ok(())
    }
    /// Call only after the transport authenticates its server-issued resume token.
    pub fn resume(&mut self, owner: OwnerId, spawn: Vec3) -> Result<()> {
        self.resume_trusted(owner, spawn, false)
    }
    /// Resume an authenticated transport ticket, preserving host authority only
    /// when the separate host capability was verified again at admission.
    pub fn resume_trusted(
        &mut self,
        owner: OwnerId,
        spawn: Vec3,
        trusted_host: bool,
    ) -> Result<()> {
        let principal = self.departed.get(&owner).and_then(|departed| departed.3);
        self.resume_verified(owner, spawn, trusted_host, principal)
    }
    /// Resume only when the transport has bound the ticket to this verified principal.
    pub fn resume_verified(
        &mut self,
        owner: OwnerId,
        spawn: Vec3,
        trusted_host: bool,
        principal: Option<bri_admin::Principal>,
    ) -> Result<()> {
        ensure!(
            !self.peers.contains_key(&owner)
                && !self.arrivals.contains_key(&owner)
                && self.peers.len() + self.arrivals.len() < MAX_PARTICIPANTS,
            "Player is connected or server is full"
        );
        let (name, _previous_administrator, avatar, saved_principal) = self
            .departed
            .get(&owner)
            .context("Unknown disconnected owner")?
            .clone();
        ensure!(
            saved_principal == principal,
            "Resume identity does not match authenticated ticket"
        );
        // Someone may have taken the name while this player was away.
        let name = self.unique_name(name);
        let role = self.admin_connect(owner, name.clone(), trusted_host, false, principal)?;
        let player = match self.place_player(owner, spawn) {
            Ok(player) => player,
            Err(error) => {
                self.admin_disconnect(owner);
                return Err(error);
            }
        };
        if let Err(error) = self.spawn_inventory(owner) {
            player.despawn(&mut self.simulation.physics);
            self.admin_disconnect(owner);
            return Err(error);
        }
        let combat = match self.combat_connect(owner, &name, role.is_admin()) {
            Ok(combat) => combat,
            Err(error) => {
                self.weapons.remove_actor(bri_weapons::ActorId(owner));
                player.despawn(&mut self.simulation.physics);
                self.admin_disconnect(owner);
                return Err(error);
            }
        };
        let tick = self.simulation.state().tick;
        // A served game holds a resuming player's entry until their client reports its own load finished (`Command::LoadComplete`), as on join: their machine reloads the whole world.
        let held = self.hold_entries;
        let mut peer = Peer::fresh(
            player,
            owner,
            role.is_admin(),
            name.clone(),
            principal,
            combat,
            avatar,
            tick,
        );
        if held {
            peer.pending_entry = Some((false, tick));
        }
        self.peers.insert(owner, peer);
        self.departed.remove(&owner);
        self.abandoned_at.remove(&owner);
        if held {
            // As on join: their machine reloads the whole world, and the
            // placeholder waits held out of it until then (#472).
            self.hold_pending_body(owner, tick);
        }
        if !held {
            self.enter_world(owner, false)?;
        }
        self.announce(owner, "connected.", "ClientJoinSound");
        self.refresh_trust();
        self.packages_joined(owner);
        // A held player enters the server's game (and any held minigame) when their client reports `Command::LoadComplete`; everyone else does it now. The music list is presentation only and goes out either way.
        if !held {
            self.join_server_game(owner)?;
            self.restore_held_minigame(owner);
        }
        self.notify_music_tracks(owner);
        Ok(())
    }
    /// The body [`Session::embody`] placed for a peer whose entry is deferred
    /// ([`Peer::pending_entry`]) waits held out of the world until the entry
    /// lands: v21 created no player before the client's load was done, and
    /// this is the nearest state — not drawn (`Vitals::held`), not simulated
    /// (the step loop's held branch), not collided with (corpse, non-solid).
    /// [`Session::release_pending_body`] undoes it when a gameless host's
    /// entry lands; a game takes the player in as it likes -- respawned
    /// fresh, or held again by its own join rules.
    fn hold_pending_body(&mut self, owner: OwnerId, tick: u64) {
        let Some(peer) = self.peers.get_mut(&owner) else {
            return;
        };
        peer.combat.alive = false;
        peer.combat.health = 0.0;
        peer.combat.held = true;
        peer.combat.death = None;
        peer.combat.died_tick = tick;
        peer.combat.respawn_tick = tick;
        // Cleared from the start: the corpse timeout would otherwise put a
        // death puff where the placeholder waits (#472).
        peer.combat.corpse_cleared = true;
        peer.player.set_corpse(&mut self.simulation.physics, true);
        peer.player.set_solid(&mut self.simulation.physics, false);
        peer.discard_inputs();
        // A fresh peer controls no locked view; the placeholder answers to
        // no one until the entry lands.
        peer.control = ControlObject::Corpse;
    }
    /// The entry has landed and no game has taken the deferred player in:
    /// the embodied body becomes the living player v21's `spawnPlayer` would
    /// have made, where the entry teleport already placed it (#472). The
    /// exact inverse of [`Session::hold_pending_body`], back to the embodied
    /// defaults `combat_connect` joined with. A game that took the player in
    /// spawns or holds it itself and never reaches this.
    fn release_pending_body(&mut self, owner: OwnerId) {
        let max = self.max_health(owner);
        let tick = self.simulation.state().tick;
        let Some(peer) = self.peers.get_mut(&owner) else {
            return;
        };
        peer.combat.alive = true;
        peer.combat.health = max;
        peer.combat.held = false;
        // No death on the pose timeline, and a body whose animation starts
        // now: `spawn_tick` names the body every client draws.
        peer.combat.died_tick = 0;
        peer.combat.respawn_tick = 0;
        peer.combat.spawn_tick = tick;
        peer.combat.corpse_cleared = false;
        peer.player.set_corpse(&mut self.simulation.physics, false);
        peer.player.set_solid(&mut self.simulation.physics, true);
        // `spawnPlayer` hands control back to the new body.
        peer.control = ControlObject::Player;
    }
    /// The deferred world entry a held player ([`Peer::pending_entry`]) gets when their client reports its own load finished: the spawn teleport and poof, then the server's game and any held minigame. Idempotent — a duplicate report (or the fallback racing one) enters them once.
    pub fn enter_loaded_world(&mut self, owner: OwnerId) -> Result<()> {
        let Some((rules_placed, _held_at)) = self
            .peers
            .get_mut(&owner)
            .context("Unknown connection")?
            .pending_entry
            .take()
        else {
            return Ok(());
        };
        if let Err(error) = (|| {
            // Their machine has loaded: they are as vulnerable as anyone.
            self.peers
                .get_mut(&owner)
                .context("Unknown connection")?
                .awaiting_client = false;
            self.enter_world(owner, rules_placed)?;
            self.join_server_game(owner)?;
            self.restore_held_minigame(owner);
            // V21 spawned a client with no mini-game as a living player the
            // moment its load was done. A game takes the deferred player in
            // as it likes -- spawned, or held again until its round starts --
            // and keeps them; a host running no game leaves the placeholder
            // waiting, so the entry lands it a body instead (#472).
            let player = self.peers.get(&owner).map(|p| p.combat.player);
            let in_game = player
                .and_then(|player| self.minigames.player(player).ok())
                .is_some_and(|p| p.game.is_some());
            let waiting = self.peers.get(&owner).is_some_and(|p| p.combat.held);
            if !in_game && waiting {
                self.release_pending_body(owner);
            }
            Ok(())
        })() {
            // Leave them held for another minute (not the next tick), so a
            // failing entry does not log every tick.
            if let Some(peer) = self.peers.get_mut(&owner) {
                peer.pending_entry = Some((rules_placed, self.simulation.state().tick));
            }
            return Err(error);
        }
        Ok(())
    }
    /// A held player whose client never reported its load finished still enters, so a stuck loader cannot sit out the game forever.
    fn release_stale_entries(&mut self, tick: u64) {
        let stale = self
            .peers
            .iter()
            .filter(|(_, peer)| {
                peer.pending_entry.is_some_and(|(_, held_at)| {
                    tick.saturating_sub(held_at) >= LOAD_ENTRY_FALLBACK_TICKS
                })
            })
            .map(|(&owner, _)| owner)
            .collect::<Vec<_>>();
        for owner in stale {
            if let Err(error) = self.enter_loaded_world(owner) {
                eprintln!("Player {owner}: load entry fallback failed: {error:#}");
            }
        }
    }
    /// Queue one client input. Each input drives exactly one motor tick, so the
    /// client's prediction replays the same sequence the server simulates.
    /// Redundant copies of already-received inputs are ignored.
    pub fn movement(&mut self, owner: OwnerId, sequence: u64, input: MoveInput) -> Result<()> {
        input.validate()?;
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        if sequence <= peer.last_move_sequence {
            return Ok(());
        }
        // A valid input is either admitted once or dropped once. Otherwise a
        // burst empties the allowance and every redundant datagram spends its
        // next refill on old refused controls, keeping healthy movement late.
        // Invalid inputs never advance this mark, and no dropped input drives
        // the motor or receives an acknowledgement ahead of the queued ones.
        peer.last_move_sequence = sequence;
        ensure!(peer.input_budget >= 1.0, "Movement input rate exceeded");
        peer.input_budget -= 1.0;
        if peer.inputs.len() == INPUT_QUEUE {
            peer.inputs.pop_front();
        }
        peer.inputs.push_back((sequence, input));
        peer.awaiting_client = false;
        Ok(())
    }
    /// The host skipped `ticks` ticks of real time to catch up after a
    /// stall. Clients kept making one move a tick through it, so each
    /// player's move allowance gets those ticks too: the allowance holds a
    /// client to real time, and without them every stall left a player's
    /// moves refused on arrival until their own client next hitched, each
    /// move taken only from a later datagram's copy, late, or lost.
    pub fn skipped_ticks(&mut self, ticks: u64) {
        let ticks = ticks.min(INPUT_BURST as u64) as f32;
        for peer in self.peers.values_mut() {
            peer.input_budget = (peer.input_budget + ticks).min(INPUT_BURST);
        }
    }
    /// The `UseStrafeSteering` and `UseAutoReturnSteering` the host steers
    /// this player's moves by.
    pub fn steering_prefs(&self, owner: OwnerId) -> (bool, bool) {
        self.vehicles.steering(owner)
    }
    /// Authoritative player states with the last input sequence each consumed.
    pub fn motion_states(&self) -> Vec<(PlayerState, u64)> {
        self.peers
            .values()
            .map(|p| (p.player.state().clone(), p.processed_move))
            .collect()
    }
    /// The world as every save keeps it: manual saves and the dedicated
    /// server's shutdown save alike. A blown-up brick
    /// is only fake-dead; v20 saves it as it will respawn, not hidden.
    /// Have `SaveBuild` leave the whole-world work of a save to the caller
    /// (`take_deferred_save` after the command), answering `Accepted`.
    pub fn set_deferred_saves(&mut self, deferred: bool) {
        self.deferred_saves = deferred;
    }
    /// The save the last `SaveBuild` left for the caller to finish.
    pub fn take_deferred_save(&mut self) -> Option<DeferredSave> {
        self.deferred_save.take()
    }
    /// Hold each player's world entry until their client reports its own load finished (`Command::LoadComplete`), as a served game does: v20-V21 spawned a player only once their game had loaded, not while their machine was still compiling shaders. A report that never comes still enters them on the session's fallback tick, so a stuck loader cannot sit out the game forever.
    pub fn hold_entries(&mut self) {
        self.hold_entries = true;
    }
    pub fn saved_world(&self) -> bri_world::World {
        let mut world = self.simulation.state().clone();
        for id in self.simulation.damage_pieces() {
            world.bricks.remove(&id);
        }
        for id in self.events.respawns.keys() {
            if self.simulation.damage_ended(*id) {
                continue;
            }
            if let Some(b) = world.bricks.get_mut(id) {
                let [visible, raycast, colliding] =
                    self.simulation.damage_flags(*id).unwrap_or([true; 3]);
                b.visible = visible;
                b.raycast = raycast;
                b.colliding = colliding;
                b.damage_hidden = false;
                b.damage_section = None;
                b.damage_attachment = None;
            }
        }
        world
    }
    pub fn names(&self) -> BTreeMap<OwnerId, String> {
        self.peers
            .iter()
            .map(|(id, p)| (*id, p.name.clone()))
            .collect()
    }
    pub fn chat(&self) -> Vec<ChatLine> {
        self.chat.iter().cloned().collect()
    }
    /// Chat lines newer than line `after` (ids only grow), without copying
    /// the rest of the history.
    pub fn chat_after(&self, after: u64) -> Vec<ChatLine> {
        let start = self.chat.partition_point(|line| line.id <= after);
        self.chat.range(start..).cloned().collect()
    }
    /// Replication takes the changed bricks. Gameplay systems that reconcile
    /// against changes early in a tick keep the ones they have not seen yet.
    pub fn take_dirty(&mut self) -> BTreeSet<BrickId> {
        self.sync_damage_lifecycle();
        self.dirty.take()
    }
    pub fn take_notices(&mut self) -> Vec<String> {
        self.notices.drain(..).collect()
    }
    pub fn take_admin_disconnects(&mut self) -> Vec<OwnerId> {
        self.admin_disconnects.drain(..).collect()
    }
    /// What to tell `owner`, taken from [`Self::take_admin_disconnects`], as
    /// the connection closes.
    pub fn take_admin_disconnect_message(&mut self, owner: OwnerId) -> String {
        self.admin_disconnect_messages
            .remove(&owner)
            .unwrap_or_else(|| "You were removed from the server.".into())
    }
    /// `%player.playThread(thread, sequence)`: an animation on one of the
    /// body's four script threads every client sees, carried as an avatar
    /// animation cue (thread 3 the builder and chat gestures).
    fn play_thread(&mut self, tick: u64, owner: OwnerId, thread: u8, sequence: &str) {
        let Some(peer) = self.peers.get(&owner) else {
            return;
        };
        let position = peer.player.state().feet;
        self.native_animation(owner, thread, sequence, None, None);
        self.cues.emit(
            tick,
            crate::presentation::CueKind::WeaponAnimation {
                actor: owner,
                thread,
                sequence: sequence.into(),
                image_hand: None,
            },
            position,
        );
    }
    /// `%player.schedule(ms, "playThread", thread, sequence)`: plays at
    /// `due`, after any schedule already due by then.
    fn schedule_thread(
        &mut self,
        owner: OwnerId,
        due: u64,
        thread: u8,
        sequence: &str,
    ) -> Result<()> {
        let peer = self.peers.get_mut(&owner).context("No such player")?;
        ensure!(
            peer.thread_timers.len() < MAX_THREAD_TIMERS,
            "Dropped: {MAX_THREAD_TIMERS} animations already wait on this player"
        );
        let at = peer.thread_timers.partition_point(|timer| timer.due <= due);
        peer.thread_timers.insert(
            at,
            ThreadTimer {
                due,
                thread,
                sequence: sequence.into(),
            },
        );
        Ok(())
    }
    /// Plays every scheduled `playThread` due by `tick`.
    fn fire_thread_timers(&mut self, tick: u64) {
        let mut due = Vec::new();
        for (&owner, peer) in &mut self.peers {
            let ready = peer
                .thread_timers
                .partition_point(|timer| timer.due <= tick);
            due.extend(
                peer.thread_timers
                    .drain(..ready)
                    .map(|timer| (owner, timer)),
            );
        }
        for (owner, timer) in due {
            self.play_thread(tick, owner, timer.thread, &timer.sequence);
        }
    }
    /// `serverCmdMessageSent` and `serverCmdTeamMessageSent`: talk, then
    /// return thread 3 to root after 50 ms per character of the message,
    /// on its own timer whatever plays on it by then.
    fn start_talking(&mut self, tick: u64, owner: OwnerId, text_len: usize) {
        self.play_thread(tick, owner, 3, "talk");
        let chars = u64::try_from(text_len).unwrap_or(u64::MAX);
        let due = tick.saturating_add(chars.saturating_mul(TALK_TICKS_PER_CHAR));
        // A body already holding the most schedules keeps talking until one
        // of the earlier messages stops it.
        let _ = self.schedule_thread(owner, due, 3, "root");
    }
    pub fn command(&mut self, owner: OwnerId, sequence: u64, command: Command) -> Result<Reply> {
        self.command_with_aim(owner, sequence, command, None)
    }
    pub fn command_with_aim(
        &mut self,
        owner: OwnerId,
        sequence: u64,
        command: Command,
        aim: Option<ActionAim>,
    ) -> Result<Reply> {
        self.command_with_aim_and_admin_persistence(owner, sequence, command, aim, |_| {
            anyhow::bail!("Persistent administration storage is not configured")
        })
    }
    /// Network host adapter supplies an atomic durable-state commit callback.
    /// Ban/unban changes are published only after this callback succeeds.
    pub fn command_with_aim_and_admin_persistence(
        &mut self,
        owner: OwnerId,
        sequence: u64,
        command: Command,
        aim: Option<ActionAim>,
        persist: impl FnMut(&bri_admin::DurableState) -> Result<()>,
    ) -> Result<Reply> {
        let result = self.command_with_animation_boundary(owner, sequence, command, aim, persist);
        self.sync_damage_lifecycle();
        self.reconcile_animation_bindings();
        result
    }
    fn command_with_animation_boundary(
        &mut self,
        owner: OwnerId,
        sequence: u64,
        mut command: Command,
        aim: Option<ActionAim>,
        mut persist: impl FnMut(&bri_admin::DurableState) -> Result<()>,
    ) -> Result<Reply> {
        if self.arrivals.contains_key(&owner) {
            return self.arrival_command(owner, command);
        }
        // Their machine has loaded; release the deferred entry (a no-op when they already entered). It bypasses the admission checks below on purpose: a held player is not "in" the world in any of those senses yet.
        if matches!(command, Command::LoadComplete) {
            let _ = self.enter_loaded_world(owner);
            return Ok(Reply::Accepted);
        }
        if let Command::Admin(request) = &command {
            ensure!(
                aim.is_none(),
                "Administration requests do not accept aim data"
            );
            let tick = self.simulation.state().tick;
            {
                let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
                ensure!(sequence > peer.last_sequence, "Stale/replayed command");
                peer.last_sequence = sequence;
                if tick - peer.window_tick >= 120 {
                    peer.window_tick = tick;
                    peer.actions = 0;
                    peer.chats = 0;
                }
                peer.actions = peer.actions.saturating_add(1);
                ensure!(peer.actions <= 60, "Action command rate exceeded");
            }
            let now = self.wall_clock();
            let call = self.admin_request(owner, request.clone(), now, &mut persist)?;
            return Ok(Reply::Admin(Box::new(call.reply)));
        }
        // Cheap admission (sequence, rate) runs before any per-element work,
        // so a replayed or rate-limited request costs nothing to refuse.
        let tick = self.simulation.state().tick;
        let (alive, player) = {
            let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
            ensure!(sequence > peer.last_sequence, "Stale/replayed command");
            peer.last_sequence = sequence;
            if tick - peer.window_tick >= 120 {
                peer.window_tick = tick;
                peer.actions = 0;
                peer.chats = 0;
                peer.plants = 0;
                peer.saves = 0;
                peer.ghost_reports = 0;
            }
            if matches!(command, Command::GhostBrick(_) | Command::CopyPose(_)) {
                peer.ghost_reports = peer.ghost_reports.saturating_add(1);
                ensure!(peer.ghost_reports <= 30, "Ghost brick report rate exceeded");
            } else {
                peer.actions = peer.actions.saturating_add(1);
                ensure!(peer.actions <= 60, "Action command rate exceeded");
            }
            (peer.combat.alive, peer.combat.player)
        };
        let needs = command.preconditions();
        ensure!(alive || !needs.alive, "Dead players cannot do that");
        let watching = self.watching(owner);
        ensure!(
            !watching || !needs.alive,
            "You cannot do that while watching"
        );
        if let Some(action) = needs.build {
            ensure!(
                !matches!(
                    self.minigames.can_build(player, action),
                    Ok(bri_minigames::Decision::Deny(_))
                ),
                "Building is disabled in this mini-game"
            );
            self.package_policy("build", owner)?;
        }
        if let Command::Tool(ToolAction::SetEvents { events: rows, .. }) = &command {
            ensure!(
                rows.len() <= bri_world::MAX_EVENTS_PER_BRICK,
                "Brick exceeds the native {}-event admission limit",
                bri_world::MAX_EVENTS_PER_BRICK
            );
        }
        if let Command::Tool(ToolAction::SetEvents {
            brick,
            events: rows,
        }) = &mut command
        {
            for reason in self.drop_invalid_event_rows(rows)? {
                self.notify(owner, Notice::Chat(reason));
            }
            let refused = self.review_event_rows(owner, *brick, rows);
            for reason in refused {
                self.notify(owner, Notice::Chat(reason));
            }
        }
        if !self.is_administrator(owner)
            && let Command::Tool(ToolAction::SetEvents { events: rows, .. }) = &mut command
        {
            events::clamp_relay_delays(rows);
        }
        self.tutorial_check(&command)?;
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        if let Some(aim) = aim {
            aim.validate()?;
        }
        let direction = aim.map_or_else(|| peer.action_direction(), ActionAim::direction);
        if tick.saturating_sub(self.bulk_window_tick) >= 120 {
            self.bulk_window_tick = tick;
            self.bulk_requests = 0;
            self.save_requests = 0;
        }
        // Loads (administrators) and saves (anyone) have separate budgets, and
        // a player who is not an administrator may take only one of the
        // shared save slots, so players can neither starve the administrator
        // nor each other. An administrator saving again at once (save, load,
        // save over it) is the host's own work.
        if matches!(command, Command::LoadBuild { .. }) {
            ensure!(
                peer.actor.administrator,
                "Only the host/administrator may load builds"
            );
            self.bulk_requests = self.bulk_requests.saturating_add(1);
            ensure!(
                self.bulk_requests <= 4,
                "Build load rate exceeded; retry shortly"
            );
        }
        if matches!(command, Command::SaveBuild { .. }) {
            ensure!(
                peer.actor.administrator || peer.saves == 0,
                "Build save rate exceeded; retry shortly"
            );
            ensure!(
                self.save_requests < 4,
                "Build save rate exceeded; retry shortly"
            );
            peer.saves += 1;
            self.save_requests += 1;
        }
        // A watching body does not fire; letting go of a trigger still counts.
        ensure!(
            !(watching && matches!(command, Command::WeaponTrigger { down: true })),
            "You cannot fire while watching"
        );
        // A body whose archetype uses no items (`PlayerData::onTrigger` doing
        // nothing, `serverCmdUseTool` refused) neither fires, clicks nor
        // takes out a tool.
        if matches!(
            command,
            Command::WeaponTrigger { down: true }
                | Command::Activate
                | Command::EquipTool { slot: Some(_) }
        ) {
            let archetype = peer.player.state().archetype;
            ensure!(
                self.archetypes.resolve(archetype).uses_items,
                "You cannot use items right now"
            );
        }
        match command {
            Command::Admin(_) => unreachable!("handled by the authenticated admin branch above"),
            Command::LoadComplete => unreachable!("released at the top of the dispatch"),
            Command::DropTool { slot } => {
                self.drop_tool(owner, slot, direction)?;
                Ok(Reply::Accepted)
            }
            Command::DropKey => {
                if peer.combat.alive {
                    self.package_drop_key(owner);
                }
                Ok(Reply::Accepted)
            }
            // Riders fire their own tools (`Player::processTick` hands fire
            // to the rider), except in a gun seat, where fire shoots the
            // mount's gun and puts tools away.
            Command::WeaponTrigger { down } if self.vehicles.weapon_seat(owner) => {
                // `unmountImage` does not wait on `allowImageChange`.
                if down {
                    let _ = self.equip_tool(owner, None);
                }
                self.vehicles.set_fire(owner, down);
                Ok(Reply::Accepted)
            }
            Command::WeaponTrigger { down } => {
                // While mounted the trigger is also the vehicle's: a gunless
                // seat's rider honks (v21's SpeedKart) instead of only
                // shooting. A release ends any hold, wherever the press was.
                self.vehicles.set_fire(owner, down);
                ensure!(!down || peer.combat.alive, "Dead players cannot fire");
                // With nothing in hand (a tool switch an Add-On refused, or
                // one not yet mounted) the trigger is the empty-hand one.
                let ruled = peer.combat.alive
                    && self
                        .weapons
                        .image_state(bri_weapons::ActorId(owner), 0)
                        .is_none()
                    && self.package_trigger(owner, 0, down);
                // A rule that takes the press still leaves the button held:
                // an image mounted a moment later (the switch this press
                // came behind) fires without a second click.
                self.weapon_trigger(owner, down, direction, aim.is_some())?;
                if down && !ruled {
                    self.note_shot(owner);
                }
                Ok(Reply::Accepted)
            }
            Command::ActivateRelease => {
                let alive = peer.combat.alive;
                self.weapon_trigger(owner, false, direction, aim.is_some())?;
                if alive {
                    self.package_trigger(owner, 0, false);
                }
                self.package_use_release(owner);
                Ok(Reply::Accepted)
            }
            Command::Suicide => {
                self.package_policy("suicide", owner)?;
                self.suicide(owner)?;
                Ok(Reply::Accepted)
            }
            Command::Respawn => {
                self.request_respawn(owner)?;
                Ok(Reply::Accepted)
            }
            Command::ObserverButton(button) => {
                let peer = self.peers.get(&owner).context("Unknown connection")?;
                ensure!(
                    !peer.combat.alive || peer.control.rules_camera(),
                    "You are not watching anything"
                );
                self.package_observer(owner, button);
                Ok(Reply::Accepted)
            }
            Command::ToggleLight => {
                // An image may take the light key for its own command.
                if let Some(command) = self
                    .weapons
                    .image_state(bri_weapons::ActorId(owner), 0)
                    .and_then(|(image, _)| image.commands.light.clone())
                {
                    self.addon_tool_fire(owner, &command);
                    return Ok(Reply::Accepted);
                }
                // A gun with a magazine reloads on the light key, as tactical
                // packs packaged `serverCmdLight` to do; some leave the key
                // to the light when they cannot reload.
                if self.weapons.light_key(bri_weapons::ActorId(owner))? {
                    return Ok(Reply::Accepted);
                }
                if self.toggle_vehicle_lights(owner) {
                    return Ok(Reply::Accepted);
                }
                // A rule may take the light key for its own (v20 Add-Ons
                // packaged `serverCmdLight` this way, at the back of their
                // package stack: an off-hand flashlight).
                if self.package_light(owner) {
                    return Ok(Reply::Accepted);
                }
                self.package_policy("light", owner)?;
                self.toggle_light(owner)?;
                Ok(Reply::Accepted)
            }
            Command::CancelBrick => {
                // v20 Add-Ons packaged `serverCmdCancelBrick` to switch a
                // gun's fire mode or round; with no image taking it the key
                // only cleared the ghost brick, which the client does.
                // Dead players press it too, to clear a ghost; nothing to do.
                if let Some(command) = self
                    .weapons
                    .image_state(bri_weapons::ActorId(owner), 0)
                    .filter(|_| peer.combat.alive)
                    .and_then(|(image, _)| image.commands.cancel.clone())
                {
                    self.addon_tool_fire(owner, &command);
                }
                Ok(Reply::Accepted)
            }
            Command::Emote(name) => {
                ensure!(EMOTES.contains(&name.as_str()), "Unknown emote");
                // Every v20 emote command checks `isObject(%client.player)`
                // and quietly does nothing without one; the brick selector
                // sends `/bsd` whenever it opens, dead or alive.
                if !peer.combat.alive {
                    return Ok(Reply::Accepted);
                }
                if name == "sit" {
                    peer.sitting = true;
                    peer.player.set_seated(true);
                } else if !peer.combat.emote_allowed(self.simulation.state().tick) {
                    // The others are `Player::emote`, with its spam check.
                    return Ok(Reply::Accepted);
                }
                let feet = peer.player.state().feet;
                let eye = if peer.player.state().crouched || peer.player.seated() {
                    peer.player.eye()
                } else {
                    Vec3::from(feet) + Vec3::Y * V20_EYE_NODE
                };
                match name.as_str() {
                    // `serverCmdAlarm`: an AlarmProjectile at the eye point,
                    // `initialVelocity = "0 0 1"`, exploding on death.
                    "alarm" => {
                        let _ = self.weapons.spawn(
                            combat::ALARM_PROJECTILE,
                            bri_weapons::ActorId(owner),
                            eye,
                            Vec3::Y,
                            1.0,
                        );
                    }
                    // `serverCmdBSD`: BSDProjectile (lifetime 10 ms) explodes
                    // where it spawns, so its BSDExplosion plays at the eye.
                    "bsd" => self.cues.emit(
                        tick,
                        crate::presentation::CueKind::WeaponEffect {
                            source: bri_weapons::TargetId::Actor(bri_weapons::ActorId(owner)),
                            definition: "BSDExplosion".into(),
                            node: String::new(),
                            seconds: 0.0,
                            image: None,
                            hand: None,
                            direction: None,
                            contact: None,
                            scale: 1.0,
                        },
                        eye.to_array(),
                    ),
                    _ => {}
                }
                self.emote_cue(
                    tick,
                    crate::presentation::CueKind::Emote { actor: owner, name },
                    feet,
                );
                Ok(Reply::Accepted)
            }
            Command::MiniGame(request) => {
                self.minigame_request(owner, request)?;
                Ok(Reply::Accepted)
            }
            Command::TeamChat(text) => {
                peer.chats = peer.chats.saturating_add(1);
                ensure!(peer.chats <= 4, "Chat rate exceeded");
                ensure!(
                    !text.trim().is_empty()
                        && text.len() <= 256
                        && !text.chars().any(char::is_control),
                    "Invalid chat message"
                );
                peer.talking = false;
                let name = peer.name.clone();
                let clan = peer.clan.clone();
                if self.chat_filtered(owner, &text) {
                    return Ok(Reply::Accepted);
                }
                self.start_talking(tick, owner, text.len());
                self.team_chat(owner, &name, &clan, &text)?;
                Ok(Reply::Accepted)
            }
            Command::DropPlayerAtCamera(view) => {
                self.package_policy("admin_camera", owner)?;
                self.drop_player_at_camera(owner, view)?;
                Ok(Reply::Accepted)
            }
            Command::ControlPlayer => {
                // A rule's own cameras (an Add-On's orbit too) are the rule's to
                // hand back.
                ensure!(
                    !matches!(
                        self.control(owner),
                        Some(
                            ControlObject::Path
                                | ControlObject::Observer
                                | ControlObject::Point
                                | ControlObject::Locked
                                | ControlObject::Orbit { .. }
                        )
                    ),
                    "The game has your camera"
                );
                self.return_to_body(owner)?;
                Ok(Reply::Accepted)
            }
            Command::ClearCheckpoint => {
                self.clear_checkpoint(owner)?;
                Ok(Reply::Accepted)
            }
            Command::TrustInvite { target, level } => {
                self.trust_invite(owner, target, level)?;
                Ok(Reply::Accepted)
            }
            Command::AcceptTrust { from } => {
                self.trust_accept(owner, from)?;
                Ok(Reply::Accepted)
            }
            Command::RejectTrust { from } => {
                self.trust_reject(owner, from)?;
                Ok(Reply::Accepted)
            }
            Command::IgnoreTrust { from } => {
                self.trust_ignore(owner, from)?;
                Ok(Reply::Accepted)
            }
            Command::DemoteTrust { target, level } => {
                self.trust_demote(owner, target, level)?;
                Ok(Reply::Accepted)
            }
            Command::UnIgnore { target } => {
                self.trust_unignore(owner, target)?;
                Ok(Reply::Accepted)
            }
            Command::TrustList(list) => {
                self.trust_list(owner, list)?;
                Ok(Reply::Accepted)
            }
            Command::TreasureStatus => {
                // The client sends `/treasureStatus` here by name; an
                // Add-On that declares its own `/treasureStatus` (the
                // treasure chest rules) answers instead of the engine's
                // native count.
                let typed = PackageCommand {
                    package: String::new(),
                    command: "treasurestatus".into(),
                    args: Vec::new(),
                };
                match self.resolve_typed_command(typed) {
                    Ok(request) => self.run_command(owner, request, direction, false),
                    Err(_) => {
                        self.treasure_status(owner)?;
                        Ok(Reply::Accepted)
                    }
                }
            }
            Command::BrickHand(mut hand) => {
                // Taking bricks in hand is equipping (an Add-On's packaged
                // `serverCmdUseInventory`): refused, the client puts them
                // back and the player is told why, as a refused tool is.
                if hand.equipped
                    && !self.brick_equipped(owner)
                    && let Err(reason) = self.package_policy("equip", owner)
                {
                    hand.equipped = false;
                    self.notify(owner, Notice::PutAway);
                    self.center_print(owner, reason.to_string());
                }
                self.set_brick_hand(owner, hand)?;
                Ok(Reply::Accepted)
            }
            Command::GhostBrick(ghost) => {
                self.set_ghost_brick(owner, ghost)?;
                Ok(Reply::Accepted)
            }
            Command::CopyPose(pose) => {
                self.set_copy_pose(owner, pose)?;
                Ok(Reply::Accepted)
            }
            Command::BuildGesture(gesture) => {
                ensure!(peer.combat.alive, "Dead players cannot build");
                self.play_thread(tick, owner, 3, gesture.sequence());
                Ok(Reply::Accepted)
            }
            Command::SwitchSeat(step) => {
                ensure!(step == 1 || step == -1, "Invalid seat step");
                // On foot, an image may take the seat keys
                // (`serverCmdNextSeat` packaged by a duplicator).
                if let Some(command) = self
                    .weapons
                    .image_state(bri_weapons::ActorId(owner), 0)
                    .filter(|_| peer.combat.alive && !self.vehicles.is_mounted(owner))
                    .and_then(|(image, _)| image.commands.seat.clone())
                {
                    self.addon_tool_command(
                        owner,
                        &command,
                        vec![packages::PackageArg::Int(i64::from(step))],
                    );
                    return Ok(Reply::Accepted);
                }
                self.switch_seat(owner, i32::from(step))?;
                Ok(Reply::Accepted)
            }
            Command::EquipTool { slot } => {
                ensure!(peer.combat.alive, "Dead players cannot use tools");
                self.package_policy("equip", owner)?;
                self.equip_tool(owner, slot)?;
                Ok(Reply::Accepted)
            }
            Command::SaveBuild { events, ownership } => {
                let save = DeferredSave {
                    world: self.saved_world(),
                    minigame: self.saved_minigame(owner),
                    events,
                    ownership,
                };
                if self.deferred_saves {
                    self.deferred_save = Some(save);
                    Ok(Reply::Accepted)
                } else {
                    Ok(Reply::Saved(Box::new(save.finish()?)))
                }
            }
            Command::LoadBuild { build, ownership } => {
                let bricks = self.start_build_load(owner, None, *build, ownership)?;
                Ok(Reply::Loaded { bricks })
            }
            Command::Wand => {
                self.use_wand(owner)?;
                Ok(Reply::Accepted)
            }
            Command::Talking(talking) => {
                peer.talking = talking;
                Ok(Reply::Accepted)
            }
            Command::SteeringPrefs {
                strafe,
                auto_return,
            } => {
                self.set_steering_prefs(owner, strafe, auto_return);
                Ok(Reply::Accepted)
            }

            Command::Avatar(appearance) => {
                // Choices this host lacks fall back to its defaults; the
                // rest of the avatar is kept.
                let catalog = self
                    .avatar_catalog
                    .as_ref()
                    .context("Avatar catalog is not installed")?;
                let (appearance, changed) = catalog.repaired(&appearance);
                catalog.resolve(&appearance)?;
                peer.avatar = Some(appearance);
                if !changed.is_empty() {
                    let shown: Vec<String> =
                        changed.iter().take(8).map(|c| logged_name(c)).collect();
                    eprintln!(
                        "Player {owner}: avatar choices defaulted: {}",
                        shown.join(", ")
                    );
                    self.private_chat(
                        owner,
                        "Some avatar choices are not on this server, so the default is shown for them."
                            .into(),
                    );
                }
                Ok(Reply::Accepted)
            }
            Command::SetName(name) => {
                self.rename(owner, &name)?;
                Ok(Reply::Accepted)
            }
            Command::SetClan(clan) => {
                self.set_clan(owner, &clan)?;
                Ok(Reply::Accepted)
            }
            Command::Plant {
                definition,
                position,
                quarter_turns,
                color,
            } => {
                combat::ensure_may_build(
                    &peer.combat,
                    &self.minigames,
                    bri_minigames::BuildAction::Build,
                )?;
                let default_print = self
                    .tool_catalog
                    .brick_print_aspects
                    .get(&definition)
                    .and_then(|aspect| {
                        self.last_prints
                            .get(&owner)
                            .and_then(|last| last.get(&aspect.to_ascii_lowercase()))
                            .or(self.tool_catalog.default_print.as_ref())
                    })
                    .cloned();
                let mut brick = Brick::new(ContentRef::Resolved(definition), position, owner);
                brick.quarter_turns = quarter_turns;
                brick.color = color;
                brick.print = default_print.map(ContentRef::Resolved);
                // `$Pref::Server::RandomBrickColor`: a brick takes its temp
                // brick's colour, which each plant sets to one of six of the
                // palette's first eight (`getRandom(5)` in
                // `serverCmdPlantBrick`); the first takes the builder's paint.
                let random = self.admin.settings.random_brick_color;
                if random && let Some(temp) = peer.random_color {
                    brick.color = temp;
                }
                // `ServerCmdPlantBrick`: the server's brick limit, then the
                // plant rate for non-administrators, then TooFarDistance.
                let settings = &self.admin.settings;
                if self.simulation.state().bricks.len() >= settings.brick_limit as usize
                    || (!peer.actor.administrator && peer.plants >= settings.bricks_per_second)
                {
                    return Err(crate::simulation::PlantFailure::Limit.into());
                }
                let builder = Builder {
                    actor: &peer.actor,
                    position: Vec3::from(peer.player.state().feet),
                    reach: settings.too_far_distance.clamp(0.0, 100.0),
                };
                let id = self.simulation.plant(&builder, brick)?;
                if let Some(peer) = self.peers.get_mut(&owner) {
                    peer.plants = peer.plants.saturating_add(1);
                }
                let palette = self.simulation.state().palette.len();
                let choices: Vec<u8> = [0, 1, 3, 4, 5, 7]
                    .into_iter()
                    .filter(|&c| usize::from(c) < palette)
                    .collect();
                if random && !choices.is_empty() {
                    self.spawn_seed = self
                        .spawn_seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    let next = choices[(self.spawn_seed >> 33) as usize % choices.len()];
                    if let Some(peer) = self.peers.get_mut(&owner) {
                        peer.random_color = Some(next);
                    }
                    self.notify(owner, Notice::TempBrickColor(next));
                }
                self.special_planted(owner, id)?;
                self.dirty.insert(id);
                self.note_brick_actor(owner, id);
                self.push_undo(owner, undo::UndoEntry::Plant(id));
                self.cues
                    .emit(tick, crate::presentation::CueKind::Plant, position);
                self.play_thread(tick, owner, 3, "plant");
                Ok(Reply::Planted(id))
            }
            Command::UseSprayCan { color } => {
                self.package_policy("equip", owner)?;
                self.use_spray_can(owner, tools::SPRAY_CAN_IMAGE, Some(color))?;
                if let Some(peer) = self.peers.get_mut(&owner) {
                    peer.random_color = None;
                }
                Ok(Reply::Accepted)
            }
            Command::UseFxCan { fx } => {
                let image = tools::FX_CAN_IMAGES
                    .get(usize::from(fx))
                    .context("Unknown FX can")?;
                self.package_policy("equip", owner)?;
                self.use_spray_can(owner, image, None)?;
                Ok(Reply::Accepted)
            }
            Command::Activate => {
                ensure!(peer.combat.alive, "Dead players cannot activate bricks");
                // The empty-hand click is also the held move trigger, so a
                // tool taken out before letting go fires at once (v20).
                self.weapon_trigger(owner, true, direction, aim.is_some())?;
                // An Add-On may take the empty-hand click first: its
                // `on_trigger` (v20's packaged `Armor::onTrigger`), then its
                // `on_activate` (`Player::activateStuff`).
                if self.package_trigger(owner, 0, true) || self.package_activate(owner) {
                    return Ok(Reply::Activated(None));
                }
                let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
                // `serverCmdActivateStuff`: clicks within 320 ms build up a
                // level, and the fifth repeat plays the bigger swing.
                peer.activate_level = if peer
                    .last_activate
                    .is_some_and(|last| tick - last <= ACTIVATE_REPEAT_TICKS)
                {
                    peer.activate_level.saturating_add(1)
                } else {
                    0
                };
                peer.last_activate = Some(tick);
                let swing = if peer.activate_level >= 5 {
                    "activate2"
                } else {
                    "activate"
                };
                let eye = peer.player.eye();
                let scale = peer.player.state().scale;
                self.play_thread(tick, owner, 3, swing);
                if self.teleport_lockout(owner, admin_players::TELEPORT_PICKUP_LOCK_MS, true) {
                    return Ok(Reply::Activated(None));
                }
                // `Player::ActivateStuff`: one 10-unit ray, through portals as
                // the player sees. A brick on it stops the click, but only
                // activates within `$Game::BrickActivateRange` (5) times the
                // player's scale.
                let hit = self
                    .simulation
                    .target_through(eye, direction, 10.0)?
                    .and_then(|(hit, _)| Some((hit.brick?, hit.distance)));
                if self.board_vehicle_by_use(owner, eye, direction, hit.map(|(_, d)| d), tick)
                    || self.flip_vehicle(owner, eye, direction, hit.map(|(_, d)| d))
                {
                    return Ok(Reply::Activated(None));
                }
                let reach = 5.0 * scale;
                if self.package_use_object(owner, eye, direction, reach, hit.map(|(_, d)| d)) {
                    return Ok(Reply::Activated(None));
                }
                // V21's ActivateStuff also reaches the hole bots a Use click
                // points at; their `onBotActivated` rows run.
                self.activate_hole_bots(owner, eye, direction, reach);
                let hit = hit
                    .filter(|(_, distance)| *distance <= reach)
                    .map(|(brick, _)| brick);
                // An Add-On's rules may take the brick's activation first
                // (the treasure chest's): one that does skips the native
                // special handling and the brick's `onActivate` rows, as
                // v20's `OnActivate` override took them.
                if let Some(brick) = hit
                    && !self.package_brick_activate(owner, brick)
                    && self.special_activate(owner, brick)?
                {
                    self.fire_input(brick, "onActivate", Some(owner));
                }
                Ok(Reply::Activated(hit))
            }
            Command::Tool(action) => self.tool_action(owner, action),
            Command::PlaceBlueprint {
                position,
                quarter_turns,
                mirrored,
                flipped,
            } => self.place_blueprint(owner, position, quarter_turns, (mirrored, flipped)),
            Command::WrenchCopy(fill) => {
                self.wrench_copy(owner, &fill)?;
                Ok(Reply::Accepted)
            }
            Command::Package(request) => self.package_command(owner, request, direction),
            Command::Panel(request) => {
                self.panel_command(owner, request)?;
                Ok(Reply::Accepted)
            }
            Command::Chat(text) => {
                peer.chats = peer.chats.saturating_add(1);
                ensure!(peer.chats <= CHATS_PER_SECOND, "Chat rate exceeded");
                ensure!(
                    !text.trim().is_empty()
                        && text.len() <= 256
                        && !text.chars().any(char::is_control),
                    "Invalid chat message"
                );
                // `$Pref::Server::MaxChatLen` cuts a long message.
                let text: String = text
                    .chars()
                    .take(self.admin.settings.max_chat_length as usize)
                    .collect();
                // `serverCmdMessageSent` (mainServer.cs:1102): the same line
                // (ignoring case) within 15 s of the sender's last one warns
                // them and fills their spam allowance, so their next line in
                // this window is held; the line itself still goes out.
                let trimmed = text.trim().to_string();
                let repeated = peer.last_chat.as_ref().is_some_and(|(last, at)| {
                    last.eq_ignore_ascii_case(&trimmed) && tick - at < REPEAT_CHAT_TICKS
                });
                peer.last_chat = Some((trimmed, tick));
                if repeated {
                    peer.chats = peer.chats.max(CHATS_PER_SECOND);
                }
                peer.talking = false;
                let name = peer.name.clone();
                let clan = peer.clan.clone();
                if repeated {
                    self.notify(
                        owner,
                        Notice::Chat("\u{E005}Do not repeat yourself.".into()),
                    );
                }
                if self.chat_filtered(owner, &text) {
                    return Ok(Reply::Accepted);
                }
                match self.package_chat(owner, &text, false) {
                    packages::ChatAnswer::Engine => {}
                    packages::ChatAnswer::Dropped => return Ok(Reply::Accepted),
                    packages::ChatAnswer::Line { line, to } => {
                        let text_len = text.len();
                        self.send_rules_line(line, to);
                        self.start_talking(tick, owner, text_len);
                        return Ok(Reply::Accepted);
                    }
                }
                let next = self
                    .next_chat
                    .checked_add(1)
                    .context("Chat IDs exhausted")?;
                let text_len = text.len();
                self.chat.push_back(ChatLine {
                    id: self.next_chat,
                    owner,
                    name,
                    clan,
                    text,
                    tick,
                    tag: None,
                });
                self.next_chat = next;
                if self.chat.len() > 100 {
                    self.chat.pop_front();
                }
                self.start_talking(tick, owner, text_len);
                Ok(Reply::Accepted)
            }
        }
    }
    /// `serverCmdMessageSent`'s E-Tard Filter (`$Pref::Server::ETardFilter`,
    /// on in v20): a line using one of `$Pref::Server::ETardList`'s words
    /// is not sent, and its sender is told why.
    fn chat_filtered(&mut self, owner: OwnerId, text: &str) -> bool {
        if !self.admin.settings.chat_filter || etard_word(text).is_none() {
            return false;
        }
        self.notify(
            owner,
            Notice::Chat("\u{E005}This is a civilized game.  Please use full words.".into()),
        );
        true
    }
    /// `WebCom_PostServer`'s Public Domain Timeout: a builder away that many
    /// minutes (`$Pref::Server::BrickPublicDomainTimeout`, off at -1) leaves
    /// their bricks to everyone, as full trust.
    pub(super) fn public_domain(&self, owner: OwnerId) -> bool {
        let minutes = self.admin.settings.public_domain_timeout_minutes;
        if minutes <= 0 || self.peers.contains_key(&owner) {
            return false;
        }
        let since = self.abandoned_at.get(&owner).copied().unwrap_or(0);
        let tick = self.simulation.state().tick;
        tick.saturating_sub(since) >= u64::try_from(minutes).unwrap_or(0) * 60 * 120
    }
    pub fn step(&mut self) -> Result<()> {
        self.load_clock.start_step();
        let tick = self.simulation.state().tick;
        // Abandoned builds turn public on the minute (v20 checked every
        // five, with each server post).
        if self.admin.settings.public_domain_timeout_minutes > 0 && tick.is_multiple_of(60 * 120) {
            self.refresh_trust();
        }
        self.fire_thread_timers(tick);
        self.release_stale_entries(tick);
        // Each system contains its own failure: the rest of the tick still
        // runs and every failure is reported together at the end.
        let mut failures = Vec::new();
        let mut contain = |system: &str, result: Result<()>| {
            if let Err(error) = result {
                failures.push(format!("{system}: {error:#}"));
            }
        };
        contain("events", self.start_event_tick(tick + 1));
        contain("map movers", self.step_map_movers());
        let thinking = crate::cpu_time::thread();
        let bots = self.step_bots();
        self.bots.think_nanos +=
            (crate::cpu_time::thread().saturating_sub(thinking)).as_nanos() as u64;
        contain("bots", bots);
        let mut touches = Vec::new();
        let mut impacts = Vec::new();
        let mut glass_hits = Vec::new();
        let mut push_contacts = Vec::new();
        let mut crossed = Vec::new();
        let mut driving = Vec::new();
        let mut triggers = Vec::new();
        let mut double_taps = Vec::new();
        let tap_window = self.double_tap_ticks();
        // Moves of players driving a package entity, for `step_packages`.
        let mut entity_moves = Vec::new();
        let liquids = self.simulation.liquids();
        // Velocities before movement, for `on_contact` (meeting stops them).
        let moving: BTreeMap<OwnerId, Vec3> = self
            .peers
            .iter()
            .map(|(o, p)| (*o, Vec3::from(p.player.state().velocity)))
            .collect();
        let mut riding = Vec::new();
        for (&owner, peer) in self.peers.iter_mut() {
            // A rider or held body reports dry; the walk step below overwrites.
            peer.liquid = 0.0;
            let on_vehicle = self.vehicles.is_mounted(owner);
            let on_player = self.riding.is_riding(owner);
            if !peer.combat.alive || on_vehicle || on_player {
                peer.sitting = false;
            }
            if on_vehicle || on_player {
                peer.input_budget = (peer.input_budget + 1.0).min(combat_input_burst());
                // Seated players drive; consume inputs without the walking
                // motor, one per tick as their client predicts the vehicle.
                let runs = peer.seated_pace.runs(peer.inputs.len());
                for _ in 0..runs {
                    let Some((sequence, input)) = peer.inputs.pop_front() else {
                        break;
                    };
                    peer.processed_move = sequence;
                    peer.last_input_tick = tick;
                    peer.input = peer.body_input(input);
                }
                if on_vehicle {
                    driving.push((owner, peer.input));
                } else {
                    riding.push((owner, peer.input));
                }
                // A mouse driver's pitch is the vehicle's steering, which
                // wraps every half turn; their head stays level with the seat
                // (v20 springs it back in first person), so the arms' look
                // pose and aim do not swing with the plane's controls.
                if self.vehicles.mouse_steers(owner) {
                    peer.player.look(&MoveInput {
                        pitch: 0.0,
                        ..peer.input
                    });
                } else {
                    peer.player.look(&peer.input);
                }
                peer.player.hold(&mut self.simulation.physics);
                continue;
            }
            if peer.combat.held {
                peer.input_budget = (peer.input_budget + 1.0).min(INPUT_BURST);
                // A player a rule holds out of the world has no body to
                // move: its inputs are answered and dropped, and the
                // placeholder stays where it is.
                while let Some((sequence, _)) = peer.inputs.pop_front() {
                    peer.processed_move = sequence;
                    peer.last_input_tick = tick;
                }
                peer.player.hold(&mut self.simulation.physics);
                continue;
            }
            peer.input_budget = (peer.input_budget + 1.0).min(INPUT_BURST);
            peer.seated_pace = SeatedPace::default();
            // Normally consume one queued input. A large backlog (a burst
            // after a network stall) is drained a little faster, and a small
            // standing one is run off gently (`InputDrain`, the on-foot
            // counterpart of `SeatedPace`). An empty queue holds the player
            // briefly to absorb jitter; players who have not sent input yet,
            // or whose connection starved, run idle ticks so they cannot hang
            // mid-air.
            let extra = peer.input_drain.extra(peer.inputs.len());
            let runs = if peer.inputs.len() > INPUT_TARGET {
                3
            } else if !peer.inputs.is_empty()
                || peer.processed_move == 0
                || tick - peer.last_input_tick > INPUT_STARVED
            {
                1 + extra
            } else {
                0
            };
            if runs == 0 {
                peer.player.hold(&mut self.simulation.physics);
            }
            for _ in 0..runs {
                let input = if let Some((sequence, input)) = peer.inputs.pop_front() {
                    peer.processed_move = sequence;
                    peer.last_input_tick = tick;
                    if let ControlObject::Entity(entity) = peer.control {
                        entity_moves.push((entity, input));
                    }
                    // Corpses fall and camera operators stand, ignoring controls.
                    let previous = peer.input;
                    peer.input = peer.body_input(input);
                    if let Some(window) = tap_window {
                        let keys = |i: &MoveInput| {
                            [
                                i.forward > TAP_AXIS,
                                i.forward < -TAP_AXIS,
                                i.right < -TAP_AXIS,
                                i.right > TAP_AXIS,
                            ]
                        };
                        for (key, (was, now)) in keys(&previous)
                            .into_iter()
                            .zip(keys(&peer.input))
                            .enumerate()
                        {
                            if now && !was {
                                if peer.taps[key].is_some_and(|t| tick - t <= window) {
                                    double_taps.push((owner, TAP_NAMES[key]));
                                    peer.taps[key] = None;
                                } else {
                                    peer.taps[key] = Some(tick);
                                }
                            }
                        }
                    }
                    // `armor::onTrigger` for jump (2), crouch (3) and jet (4).
                    for (trigger, was, now) in [
                        (2, previous.jump, peer.input.jump),
                        (3, previous.crouch, peer.input.crouch),
                        (4, previous.jet, peer.input.jet),
                    ] {
                        if was != now {
                            triggers.push((owner, trigger, now));
                        }
                    }
                    // A tool that takes the jet button keeps it from jetting.
                    let tool_jet = self
                        .weapons
                        .image_state(bri_weapons::ActorId(owner), 0)
                        .is_some_and(|(image, _)| image.commands.jet.is_some());
                    crate::prediction::motor_input(
                        peer.tutorial.abilities().apply(peer.input),
                        tool_jet,
                    )
                } else {
                    MoveInput {
                        yaw: peer.input.yaw,
                        pitch: peer.input.pitch,
                        ..Default::default()
                    }
                };
                let before = Vec3::from(peer.player.state().feet);
                let intent = peer.player.state().controller.map_or(0, |c| c.intent);
                let motion = match self.simulation.step_body(&mut peer.player, input, &liquids) {
                    Ok(motion) => motion,
                    Err(error) => {
                        contain("movement", Err(error));
                        continue;
                    }
                };
                if let Some(carry) = motion.passed {
                    crossed.push((owner, carry));
                }
                let state = peer.player.state();
                if Vec3::from(state.velocity).length() > 0.5 {
                    peer.sitting = false;
                }
                let height = crate::water::body_height(state, peer.player.tuning());
                let deepest = crate::water::deepest(&liquids, state.feet, height);
                peer.liquid = deepest.map_or(0.0, |(_, c)| c);
                let speed = Vec3::from(state.velocity).length();
                let moved = Vec3::from(state.feet) != before;
                if let Some(crossing) =
                    peer.water
                        .step(deepest.map_or(0.0, |(_, c)| c), speed, moved)
                {
                    // The splash sits on the surface at `pos.z + height * coverage`.
                    let surface = deepest.map_or(state.feet[1], |(i, _)| liquids[i].max[1]);
                    self.cues.emit(
                        tick,
                        crate::presentation::CueKind::Water {
                            actor: owner,
                            entered: crossing == crate::water::Crossing::Splash,
                            speed: speed.min(10000.0),
                        },
                        [state.feet[0], surface, state.feet[2]],
                    );
                }
                // Corpses also call `Armor::onImpact`, so they break glass too.
                if !motion.hits.is_empty() {
                    glass_hits.push((owner, motion.hits));
                }
                if peer.combat.alive {
                    push_contacts.extend(motion.contacts.into_iter().map(|c| (owner, c)));
                    touches.extend(motion.touched.into_iter().map(|brick| (owner, brick)));
                    impacts.push((owner, motion.impact));
                }
                if motion.jumped {
                    let state = peer.player.state();
                    let sound = self.archetypes.resolve(state.archetype).sounds.jump.clone();
                    self.cues.emit(
                        tick,
                        crate::presentation::CueKind::Jump { sound },
                        state.feet,
                    );
                }
                // A movement controller's move sounds: the archetype's
                // sound for the intent it changed to.
                let state = peer.player.state();
                let now = state.controller.map_or(0, |c| c.intent);
                if now != intent
                    && let Some(profile) = self
                        .archetypes
                        .resolve(state.archetype)
                        .look
                        .intent_sounds
                        .get(&now)
                {
                    self.cues.emit(
                        tick,
                        crate::presentation::CueKind::WeaponSound {
                            profile: profile.clone(),
                        },
                        state.feet,
                    );
                }
            }
        }
        self.sync_seated();
        let smashers = match self.smash_breakables(glass_hits) {
            Ok(smashers) => smashers,
            Err(error) => {
                contain("breakables", Err(error));
                Default::default()
            }
        };
        self.push_contacts(push_contacts);
        self.package_body_contacts(&moving);
        self.package_vehicle_crashes();
        impacts.retain(|(owner, _)| !smashers.contains(owner));
        self.fire_touches(touches);
        contain("map teleporters", self.map_teleports());
        for (owner, carry) in crossed {
            self.crossed(bri_package_runtime::ops::ObjectRef::Player(owner), carry);
        }
        for (owner, direction) in double_taps {
            self.package_double_tap(owner, direction);
        }
        for (owner, trigger, down) in triggers {
            // An Add-On tool's jet command (v20 `onTrigger` slot 4).
            if trigger == 4
                && down
                && let Some(command) = self
                    .weapons
                    .image_state(bri_weapons::ActorId(owner), 0)
                    .and_then(|(image, _)| image.commands.jet.clone())
            {
                self.addon_tool_fire(owner, &command);
            }
            // The sports balls' `onBallTrigger` alternate actions.
            if self.weapons.holds_ball(bri_weapons::ActorId(owner)) {
                let _ = self
                    .weapons
                    .sport_trigger(bri_weapons::ActorId(owner), trigger, down);
            }
        }
        for (owner, input) in driving {
            contain("vehicle input", self.vehicle_input(owner, input));
        }
        for (owner, input) in riding {
            contain("rider input", self.ride_input(owner, input));
        }
        // Riders move with where their mounts walked this tick.
        self.follow_player_mounts();
        self.drive_package_entities(entity_moves);
        contain("packages", self.step_packages());
        self.tell_package_problems();
        self.step_holds();
        contain("vehicles", self.vehicle_pre_step());
        contain("physics", self.step_physics());
        contain("vehicles", self.vehicle_post_step());
        contain("vehicle return", self.return_abandoned_vehicles());
        self.player_mount_contacts();
        self.sync_seated();
        self.advance_animations();
        self.footfall_noise();
        contain("weapons", self.step_weapons());
        contain("image speeds", self.step_image_speeds());
        self.step_temp_colors();
        contain("items", self.step_items());
        contain("combat", self.step_combat(impacts));
        contain("breakables", self.step_breakables());
        contain("special bricks", self.step_specials());
        contain("rule observations", self.step_rule_observations());
        contain("copy jobs", self.step_copy_jobs());
        contain("tutorial", self.step_tutorial());
        contain("build loading", self.step_build_load());
        let changed = self.dirty.read(dirty::Reader::Events);
        contain("events", self.step_events(&changed));
        contain("items", self.reconcile_items());
        self.load_clock.end_step();
        self.sync_damage_lifecycle();
        self.reconcile_animation_bindings();
        ensure!(failures.is_empty(), "{}", failures.join("; "));
        Ok(())
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            weapons: self.weapon_view(),
            tools: self.tool_inventories(),
            avatars: self.avatars(),
            schema_version: 5,
            world: self.simulation.state().clone(),
            players: self
                .peers
                .values()
                .map(|p| p.player.state().clone())
                .collect(),
            names: self
                .peers
                .iter()
                .map(|(id, p)| (*id, p.name.clone()))
                .collect(),
            chat: self.chat.iter().cloned().collect(),
        }
    }
}

/// `chatFilter` with v20's `$Pref::Server::ETardList`: the first listed
/// word found in the line, spaced and with `.`, `?`, `!` and `/` read as
/// spaces.
fn etard_word(text: &str) -> Option<&'static str> {
    const LIST: [&str; 10] = [
        " u ", " r ", " ur ", " wat ", " wut ", " wuts ", " wit ", " dat ", " loel ", " y ",
    ];
    let lower = format!(" {} ", text.to_ascii_lowercase())
        .replace(".dat", "")
        .replace("/u/", "")
        .replace(['?', '!', '.', '/'], " ");
    LIST.into_iter().find(|w| lower.contains(w))
}

#[cfg(test)]
mod uniform_parts_tests {
    use super::*;

    #[test]
    fn authored_avatar_images_resolve_short_names_and_keep_unknown_choices_out() {
        let scratch = bri_content::testing::ScratchDir::new("uniform-image-aliases").unwrap();
        bri_content::testing::avatar::write(scratch.path()).unwrap();
        let mut pack: bri_content::avatar::Package =
            serde_json::from_slice(&std::fs::read(scratch.path().join("avatar.json")).unwrap())
                .unwrap();
        let mut avatar = pack.defaults.clone();
        UniformParts {
            parts: BTreeMap::new(),
            face: Some("FROWN".into()),
            decal: Some("STRIPES".into()),
        }
        .dress(&mut avatar, Some(&pack));
        let outfit = pack.resolve(&avatar).unwrap();
        assert_eq!(outfit.face, "faces/frown");
        assert_eq!(outfit.decal, "decals/stripes");

        let before = avatar.clone();
        UniformParts {
            parts: BTreeMap::new(),
            face: Some("absent".into()),
            decal: Some("absent".into()),
        }
        .dress(&mut avatar, Some(&pack));
        assert_eq!(
            avatar, before,
            "missing authored images leave the current look"
        );

        avatar.face = "faces/smile".into();
        pack.faces.push("another/frown".into());
        UniformParts {
            parts: BTreeMap::new(),
            face: Some("frown".into()),
            decal: None,
        }
        .dress(&mut avatar, Some(&pack));
        assert_eq!(
            avatar.face, "faces/smile",
            "ambiguous leaf names are rejected"
        );
        UniformParts {
            parts: BTreeMap::new(),
            face: Some("faces/frown".into()),
            decal: None,
        }
        .dress(&mut avatar, Some(&pack));
        assert_eq!(avatar.face, "faces/frown", "the full identity still works");
    }
}

#[cfg(test)]
mod etard_tests {
    #[test]
    fn etard_filter_catches_v20s_words_only_as_words() {
        assert_eq!(super::etard_word("r u there?"), Some(" u "));
        assert_eq!(super::etard_word("wat."), Some(" wat "));
        assert_eq!(super::etard_word("you are there"), None);
        assert_eq!(super::etard_word("the map.dat file"), None);
    }
}

#[cfg(test)]
mod input_drain_tests {
    use super::InputDrain;

    /// Queue lengths at the start of each tick for `arrivals` inputs per
    /// tick, starting from `backlog`, consuming as the session does.
    fn run(backlog: usize, arrivals: impl Iterator<Item = usize>) -> Vec<usize> {
        let (mut drain, mut queued, mut seen) = (InputDrain::default(), backlog, Vec::new());
        for arriving in arrivals {
            queued += arriving;
            seen.push(queued);
            let runs = if queued > 0 {
                1 + drain.extra(queued)
            } else {
                drain.extra(0)
            };
            queued -= runs.min(queued);
        }
        seen
    }

    #[test]
    fn a_standing_backlog_drains_back_to_one_queued_input() {
        let seen = run(5, std::iter::repeat_n(1, 240));
        // It stays for the first window, then drains within the next.
        assert!(seen[..60].iter().all(|q| *q == 6), "{seen:?}");
        assert!(seen[120..].iter().all(|q| *q == 2), "{seen:?}");
        // Never below what arrives, so the player never waits on input.
        assert!(seen.iter().all(|q| *q >= 1));
    }

    #[test]
    fn jitter_that_empties_the_queue_is_left_alone() {
        // Two inputs every other tick: the queue touches empty each pair.
        let seen = run(0, (0..240).map(|t| if t % 2 == 0 { 2 } else { 0 }));
        assert!(seen.iter().all(|q| *q <= 2), "{seen:?}");
    }
}

pub use voice::{
    VoiceContext, VoiceConversation, VoiceEffects, VoicePlayback, VoiceRoute, VoiceSelection,
};
