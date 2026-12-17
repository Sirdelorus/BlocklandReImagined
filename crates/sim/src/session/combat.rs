//! Player health, damage, death, respawn and minigame membership.
//!
//! The deterministic `bri-minigames` world owns membership, lives and scores;
//! this adapter owns health, bodies, loadouts, spawn selection and messages.
//! Behavior follows the recovered vanilla scripts: `Armor::Damage`,
//! `Armor::onImpact`, `GameConnection::onDeath`, `createPlayer` and the
//! `MiniGameSO` membership functions.
use super::*;
use crate::player_types::PlayerType;
use bri_minigames::{
    self as mg, DamageSource, Decision, EnvironmentDamage, GameId, LifeState, MinigamesWorld,
};
use bri_motor::player::{Blocker, Placement};
use bri_package::setting::SettingValue;
use bri_weapons::{ActorId, CORE_TOOLS};

/// Who may hurt whom, over only the state those rules read: players and
/// minigames. A weapons step asks it lazily, pair by pair, while the weapon
/// world is borrowed, instead of deciding every pair of players up front.
pub(super) struct DamagePolicy<'a> {
    pub(super) peers: &'a BTreeMap<OwnerId, Peer>,
    pub(super) minigames: &'a MinigamesWorld,
    pub(super) tick: u64,
}
impl DamagePolicy<'_> {
    pub(super) fn alive(&self, owner: OwnerId) -> bool {
        self.peers.get(&owner).is_some_and(|p| p.combat.alive)
    }
    pub(super) fn game_of(&self, owner: OwnerId) -> Option<GameId> {
        let player = self.peers.get(&owner)?.combat.player;
        self.minigames.player(player).ok()?.game
    }
    /// `getSimTime() - %client.lastF8Time < ms` inside a minigame; with
    /// `weapon_damage`, only when that minigame has `weaponDamage` on.
    pub(super) fn teleport_lockout(&self, owner: OwnerId, ms: u64, weapon_damage: bool) -> bool {
        let Some(at) = self.peers.get(&owner).and_then(|p| p.last_drop_tick) else {
            return false;
        };
        let Some(game) = self.game_of(owner) else {
            return false;
        };
        if weapon_damage
            && !self
                .minigames
                .game(game)
                .is_ok_and(|g| g.settings.weapon_damage)
        {
            return false;
        }
        self.tick.saturating_sub(at) < ms * u64::from(bri_weapons::TICK_HZ) / 1000
    }
    pub(super) fn player(&self, source: OwnerId, target: OwnerId, radius: bool) -> bool {
        let (Some(s), Some(t)) = (self.peers.get(&source), self.peers.get(&target)) else {
            return false;
        };
        if !t.combat.alive
            || self.teleport_lockout(source, super::admin_players::TELEPORT_WEAPON_LOCK_MS, false)
        {
            return false;
        }
        let Ok(source) = self.minigames.projectile_source(s.combat.player) else {
            return false;
        };
        let Ok(target) = self.minigames.target_for_player(t.combat.player) else {
            return false;
        };
        let decision = if radius {
            self.minigames.can_radius_damage(source, target)
        } else {
            self.minigames.can_damage(source, target)
        };
        decision == Decision::Allow
    }
    /// Whether living `target` is `source`'s teammate or ally in a
    /// mini-game with weapon damage on, friendly fire or not.
    pub(super) fn ally(&self, source: OwnerId, target: OwnerId) -> bool {
        let (Some(s), Some(t)) = (self.peers.get(&source), self.peers.get(&target)) else {
            return false;
        };
        source != target
            && t.combat.alive
            && self.minigames.allied(s.combat.player, t.combat.player)
            && self
                .minigames
                .player(s.combat.player)
                .ok()
                .and_then(|p| p.game)
                .and_then(|g| self.minigames.game(g).ok())
                .is_some_and(|g| g.settings.weapon_damage)
    }
    /// `WheeledVehicle::damage`: vehicles outside minigames can be damaged;
    /// inside, the minigame's vehicle damage rule applies. `owner` is the
    /// vehicle's owner, `None` when there is no such vehicle.
    pub(super) fn vehicle(&self, source: OwnerId, owner: Option<OwnerId>) -> bool {
        let (Some(owner), Some(peer)) = (owner, self.peers.get(&source)) else {
            return false;
        };
        let Ok(source) = self.minigames.projectile_source(peer.combat.player) else {
            return false;
        };
        let target = mg::Target::Object {
            kind: mg::ObjectKind::Vehicle,
            owner: Some(mg::AccountId(owner)),
            membership: mg::Membership::Owner,
            spawn_brick: true,
        };
        matches!(
            self.minigames.can_damage(source, target),
            Decision::Allow | Decision::OutsideMinigames
        )
    }
}

/// `PlayerStandardArmor.maxDamage`.
pub const MAX_HEALTH: f32 = 100.0;
/// Ticks a dead body lies (`Look::corpse_seconds`: v20's
/// `$CorpseTimeoutValue`, 5 s, unless its archetype sets it); then
/// `Player::RemoveBody` deletes the corpse.
fn corpse_ticks(look: &bri_motor::archetype::Look) -> u64 {
    if look.corpse_stays {
        return u64::MAX;
    }
    (look.corpse_seconds * bri_weapons::TICK_HZ as f32).round() as u64
}
/// `Armor::damage` sums hits less than 300 ms apart into one pain level.
const PAIN_TICKS: u64 = 36;
/// `Player::emote`: emotes under 1000 ms apart count, 10000 ms forgive,
/// and more than five counted are dropped.
const VOICE_QUICK_TICKS: u64 = 120;
const VOICE_FORGIVE_TICKS: u64 = 1200;
const VOICE_MAX: u32 = 5;
/// `speedDamageScale` (every stock player type sets 3.8).
const SPEED_DAMAGE_SCALE: f32 = 3.8;
/// `mass` of the standard player: impulses divide by it.
pub(super) const PLAYER_MASS: f32 = 90.0;
/// Minimum respawn delay outside minigames (`$Game::MinRespawnTime`).
const MIN_RESPAWN_TICKS: u64 = 120;
/// `GameConnection::spawnPlayer`'s effect on every join and respawn.
pub const SPAWN_PROJECTILE: &str = "v20.projectile.spawnprojectile";
/// The effect a body leaves when it disappears.
pub const DEATH_PROJECTILE: &str = "v20.projectile.deathprojectile";
/// The alarm emote's flare (`serverCmdAlarm`).
pub const ALARM_PROJECTILE: &str = "v20.projectile.alarmprojectile";
const MAX_NOTICES: usize = 256;

/// Per-player authoritative combat state.
#[derive(Debug, Clone)]
pub(super) struct Combat {
    pub player: mg::PlayerId,
    pub health: f32,
    pub alive: bool,
    /// Which body this is, from 1 on joining: each spawn is a new `Player`
    /// object in v20, and what was scheduled on the old one went with it.
    /// Event targets of class Player carry it as their generation.
    pub body: u64,
    pub died_tick: u64,
    pub respawn_tick: u64,
    pub spawn_tick: u64,
    pub shot_once: bool,
    pub light: bool,
    /// An Add-On's flicker for this body's worn image lights
    /// (`set_image_light_flicker`), 0 to 1 (steady to fully unstable).
    pub image_light_flicker: f32,
    /// Last direct damage type and tick (death messages prefer it).
    pub last_direct: Option<(String, u64)>,
    pub corpse_cleared: bool,
    /// A rule holds this player out of the world (`Effect::Held`: before a
    /// round's first spawn, out of lives): no body is simulated or drawn
    /// until the next spawn.
    pub held: bool,
    pub pain_level: f32,
    pub pain_tick: u64,
    /// The share of their speeds an Add-On's `set_speed_scale` gives.
    pub speed_rule: f32,
    /// Named shares systems own (`set_speed_modifier`), multiplied in with the rest.
    pub speed_mods: std::collections::BTreeMap<String, f32>,
    /// A gun's slowdown on top ([`bri_weapons::Slow`]): the share kept and
    /// the tick it ends.
    pub gun_slow: Option<(f32, u64)>,
    /// The share of their speeds the held image leaves
    /// ([`bri_weapons::MovementScale`]), 1 with none.
    pub image_speed: f32,
    /// `Player::emote`'s spam check (`lastVoiceTime`, `voiceCount`): the
    /// tick of the last emote let through and the quick ones counted.
    pub voice: Option<u64>,
    pub voice_count: u32,
    /// Who last pushed this body with a weapon's impulse, or drove a
    /// vehicle over it, and the tick.
    pub pushed: Option<(OwnerId, u64)>,
    /// In lava: the tick it burns this body next.
    pub lava: Option<u64>,
    /// How this body fell, for its death clip; `None` while alive.
    pub death: Option<DeathPose>,
    /// The killing blow hit for at least twice this body's max health: an
    /// Add-On ragdoll's limbs come apart with the death (`Vitals::gib`).
    /// Every death clears it here; the damage path sets the verdict after.
    pub gib: bool,
    /// The tick the player last pulled the trigger, for motion trackers.
    pub fired_tick: Option<u64>,
}

/// The side of a body a hit came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitSide {
    Front,
    Back,
    Left,
    Right,
}
impl HitSide {
    /// The side of a body facing `body_yaw` that a hit travelling along
    /// `direction` (world) came from, or `None` for no level direction.
    pub fn of(direction: Vec3, body_yaw: f32) -> Option<Self> {
        // In the body's frame (facing -Z, right +X), as the avatar reads
        // its velocity; the hit came from the other way.
        let from = -(glam::Quat::from_rotation_y(body_yaw) * direction);
        if !from.is_finite() || from.x.abs().max(from.z.abs()) < 1e-4 {
            return None;
        }
        Some(if from.z.abs() >= from.x.abs() {
            if from.z < 0.0 {
                Self::Front
            } else {
                Self::Back
            }
        } else if from.x > 0.0 {
            Self::Right
        } else {
            Self::Left
        })
    }
}

/// How a body died, for every client to pick the same death clip
/// (`Look::deaths`): the side the killing hit came from, if it had one,
/// and a roll that picks among the clips for it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeathPose {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<HitSide>,
    pub roll: u8,
    /// The killing hit, for a body that goes limp (`Look::ragdoll`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<DeathHit>,
}

/// The hit that killed a body, as every client's ragdoll takes it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeathHit {
    /// Which way it was travelling (a unit vector), if it had a way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f32; 3]>,
    /// Where it struck, in the world, if it had a place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<[f32; 3]>,
    /// What it gives the body: its damage type's kick, else the archetype's.
    pub kick: bri_content::body::DeathKick,
    /// A shot killed a body lying prone, which a ragdoll takes gently.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prone_shot: bool,
}

impl Combat {
    /// `Player::emote` without `%skipSpam`: an emote within a second of the
    /// last counts, ten quiet seconds forgive them, and past five counted
    /// the emote does nothing (and does not move the last time on).
    pub fn emote_allowed(&mut self, tick: u64) -> bool {
        let since = self
            .voice
            .map_or(u64::MAX, |last| tick.saturating_sub(last));
        if since < VOICE_QUICK_TICKS {
            self.voice_count += 1;
        } else if since > VOICE_FORGIVE_TICKS {
            self.voice_count = 0;
        }
        if self.voice_count > VOICE_MAX {
            return false;
        }
        self.voice = Some(tick);
        true
    }
}

/// `image_light_flicker` leaves the wire while it is 0 (the client reads an
/// absent field as 0 through `serde(default)`), so a steady player costs no
/// bytes for it — the same pattern as `nametag_hidden`. The predicate must be
/// true exactly when the value is ABSENT: skipping the nonzero values would
/// drop precisely the destabilized lights (round 53 playtest: "the spotlight
/// isn't even flickering").
fn flicker_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Replicated per-player status. Health drives the damage flash; the rest
/// drives the death camera, respawn prompt, player list and lights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vitals {
    pub health: f32,
    pub alive: bool,
    /// Earliest tick at which "click to respawn" is accepted while dead.
    pub respawn_tick: u64,
    /// A rule holds this player's respawn (out of lives, between rounds):
    /// no respawn prompt until it lets go or the mini-game resets.
    #[serde(default)]
    pub respawn_held: bool,
    /// The tick this body spawned. Every spawn is a new v20 `Player` object,
    /// so a new value means a new body whose animation starts over.
    pub spawn_tick: u64,
    /// The tick this player last died, if ever. With `spawn_tick` it puts
    /// death and respawn on the pose timeline, which runs on its own clock.
    pub died_tick: Option<u64>,
    /// How the body fell, while dead: picks its death clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death: Option<DeathPose>,
    /// A lethal blow hit for at least twice this body's max health: the
    /// Add-On ragdoll the death leaves comes apart. False while alive (a
    /// living body's last verdict is stale); off the wire while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gib: bool,
    /// The host's ragdoll gibbing toggle (`ragdoll-rules:gibbing`), as
    /// this body's world: off, no ragdoll comes apart however hard it is
    /// hit. Always sent — unlike `gib`, its false is a state worth
    /// sending — so every client's ragdoll knows the server's word.
    #[serde(default)]
    pub gibbing: bool,
    /// Holding the trigger now, and the tick they last pulled it: a
    /// motion tracker shows shooters.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub firing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fired_tick: Option<u64>,
    pub score: i64,
    pub minigame: Option<u64>,
    /// The team of their mini-game they play for (an Add-On's teams):
    /// their name shows in its colour, as Slayer's `setShapeNameColor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u32>,
    pub invite: Option<u64>,
    pub light: bool,
    /// An Add-On's flicker for this body's worn image lights
    /// (`set_image_light_flicker`), 0 to 1. Each client dims its own copy.
    /// Off the wire while 0 (see `flicker_zero`).
    #[serde(default, skip_serializing_if = "flicker_zero")]
    pub image_light_flicker: f32,
    /// Vehicle id and seat while riding.
    pub mounted: Option<(u64, u8)>,
    /// What is left of the hull of the vehicle they ride, 1 to 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_health: Option<f32>,
    /// The player this one rides, and the seat.
    pub ride: Option<super::Ride>,
    /// A rule's look limits for this body (`setLookLimits`), `[down, up]`.
    pub look_limits: Option<[f32; 2]>,
    /// What this player's moves steer.
    pub control: super::ControlObject,
    /// The path their camera flies while `control` is `Path`.
    #[serde(default)]
    pub camera_path: Option<super::CameraPath>,
    /// The point their camera circles while `control` is `Point`.
    #[serde(default)]
    pub camera_point: Option<super::OrbitPoint>,
    /// The view their locked camera sits at while `control` is `Locked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_lock: Option<super::LockedView>,
    /// Typing in the chat box (`MsgStartTalking`).
    pub talking: bool,
    /// Seated by the sit emote.
    pub sitting: bool,
    /// An Add-On hides this body's name tag (`set_nametag_visible`): no tag
    /// is drawn for it, though its name still shows in lists and chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nametag_hidden: bool,
    /// The unplanted ghost brick others see.
    pub ghost: Option<super::GhostBrick>,
    /// The body the player is while archetypes are laid over it
    /// (`push_archetype`: a stance, a carried-object pose): what a HUD or
    /// control profile keyed to a body follows, as the overlay is only how
    /// the body looks and moves for a while.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_body: Option<crate::archetype::ArchetypeId>,
    /// A rule holds the player out of the world: it has no body, so none is
    /// drawn and no corpse lies (`Combat::held`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// Replicated minigame listing for the Mini-Games dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MiniGameView {
    pub id: u64,
    pub owner: OwnerId,
    /// Last known display name, including when the creator is offline.
    pub owner_name: String,
    pub color: u8,
    pub settings: mg::Settings,
    pub members: Vec<OwnerId>,
    /// Its teams, which an Add-On sets up (Slayer).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<mg::Team>,
    /// Add-On settings changed from their defaults, by `namespace:key`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub addon_settings: BTreeMap<String, mg::SettingValue>,
    /// The server's default game, which players in none join (Slayer's
    /// Default Minigame): the Mini-Game list's Default column.
    #[serde(default)]
    pub default: bool,
    /// A paint palette colour the host's rules gave it in place of
    /// `color` (Slayer's Color).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint_color: Option<u8>,
    /// Owned by the server (`owner` 0) but not a game mode's: players come
    /// and go as in a player's game.
    #[serde(default)]
    pub shared: bool,
    /// How far away its members' names show (Slayer's Name Distance), or
    /// v20's own.
    #[serde(default)]
    pub name_distance: Option<u32>,
}
impl MiniGameView {
    /// Within what a host may send (a client checks what it receives).
    pub fn is_valid(&self) -> bool {
        let settings_ok = |map: &BTreeMap<String, mg::SettingValue>| {
            map.len() <= mg::MAX_ADDON_SETTINGS
                && map.iter().all(|(k, v)| {
                    k.len() <= mg::MAX_SETTING_KEY
                        && !matches!(v, mg::SettingValue::Text(t) if t.len() > mg::MAX_SETTING_TEXT)
                })
        };
        self.members.len() <= MAX_PARTICIPANTS
            && self.owner_name.chars().count() <= bri_world::MAX_OWNER_NAME
            && !self.owner_name.chars().any(char::is_control)
            && self.color < 10
            && self.paint_color.is_none_or(|c| c < 64)
            && self
                .name_distance
                .is_none_or(|d| d <= mg::MAX_NAME_DISTANCE)
            && self.settings.title.len() <= 256
            && !self.settings.title.chars().any(char::is_control)
            && self.teams.len() <= mg::MAX_TEAMS
            && self.teams.iter().all(|t| {
                t.name.len() <= 4 * mg::MAX_TEAM_NAME
                    && !t.name.chars().any(char::is_control)
                    && settings_ok(&t.addon_settings)
            })
            && settings_ok(&self.addon_settings)
    }
}

/// What the gun in a player's hand has to shoot ([`Notice::Ammo`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldAmmo {
    /// The item (or image) id of the gun.
    pub item: String,
    /// Rounds ready to fire: the magazine, or for a gun counted from its
    /// reserve (grenades) the reserve. `None` when they never run out.
    pub rounds: Option<u32>,
    /// A full magazine.
    pub size: u32,
    /// Rounds carried for it beyond the magazine; `None` when endless.
    pub reserve: Option<u32>,
    pub reloading: bool,
    /// The ammo display shows this as the bottom print now, so a HUD that
    /// draws its own counter hides that print.
    pub printed: bool,
}

/// Owner-private ammunition in one inventory slot, independent of selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InventoryAmmo {
    pub item: String,
    pub rounds: Option<u32>,
    pub capacity: u32,
    pub reserve: Option<u32>,
    pub reloading: bool,
}
pub type InventoryAmmoSlots = [Option<InventoryAmmo>; super::inventory::TOOL_SLOTS];

/// The music a rule plays for a player ([`Notice::Music`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MusicPlay {
    /// A sound an Add-On marks `music`, or the game's (a music loop);
    /// `None` stops what plays.
    pub track: Option<String>,
    /// Plays again from the start when it ends.
    pub looping: bool,
    /// Seconds the new track fades in, or the stopped one out.
    pub fade: f32,
    /// Rule-selected gain, 0..=1, multiplied by the profile and Music slider.
    pub volume: f32,
}

/// A death as a kill feed shows it ([`Notice::Kill`]), with the chat line
/// a client prints when it has no feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KillLine {
    /// The chat line (markup), after Add-On rules changed it.
    pub line: String,
    pub victim: OwnerId,
    pub victim_name: String,
    /// `None` for a death with no killer (a fall, a suicide, a hidden one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killer: Option<OwnerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killer_name: Option<String>,
    /// The damage type's name (`Gun`, `Rocket Direct`, `Fall`).
    pub weapon: String,
}

/// The world's sounds turned down for a player ([`Notice::WorldVolume`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldVolumeSet {
    /// 0 to 1, times the world's volume.
    pub scale: f32,
    /// Seconds it lasts, easing included.
    pub seconds: f32,
    /// Seconds it eases in, and again out.
    pub fade: f32,
}

/// An ambient bed a rule plays for a player ([`Notice::Ambient`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbientPlay {
    /// The rule's name for the bed; a new play under it replaces it.
    pub key: String,
    /// A sound an Add-On declares, or the game's; `None` stops the bed.
    pub track: Option<String>,
    /// 0 to 1.
    pub volume: f32,
    /// Seconds it fades in, or the stopped one out.
    pub fade: f32,
    /// Where it plays in the world, or at the ears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f32; 3]>,
    /// How far a placed bed carries, units.
    pub range: f32,
}

/// A message for one player only (minigame chat, prints, invitations).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Notice {
    /// Chat line; may contain color escapes and `<bitmap:...>` death icons.
    Chat(String),
    Center {
        text: String,
        seconds: f32,
    },
    Bottom {
        text: String,
        seconds: f32,
        /// `bottomPrintBar` hidden: the global `bottomPrint(%client, ...)`
        /// passes its line count as `hideBar`; `commandToClient` prints and
        /// `GameConnection::BottomPrint` keep the bar.
        hide_bar: bool,
    },
    /// The screen tinted `color` (RGBA 0..1), fading over `seconds`
    /// (rules' `screen_flash`).
    Flash {
        color: [f32; 4],
        seconds: f32,
    },
    /// A full-screen overlay on a curve (rules' `screen_overlay`).
    Overlay(bri_content::screen_overlay::Overlay),
    /// A full-screen still or animated image cycled client-side
    /// (rules' `screen_image`): v20's death boards and similar beats. The
    /// client holds it for its seconds, then fades it out; a `None` cue
    /// clears the board showing early (fading from where it is).
    ScreenImage(Option<bri_content::screen_image::ScreenImageCue>),
    /// The aim kicked by a rule (`view_shake`): out along `direction` to
    /// `max`, back to `min`, radians and radians a second.
    ViewShake {
        direction: f32,
        min: f32,
        max: f32,
        rate: f32,
    },
    /// The view alone shaken (rules' `camera_shake`): up to `translation`
    /// units and `rotation` radians a frame, fading over `seconds` held by
    /// `hold`.
    CameraShake {
        translation: f32,
        rotation: f32,
        seconds: f32,
        hold: f32,
    },
    /// Invitation from a minigame owner, answered with Accept/Reject.
    Invite {
        game: u64,
        owner_name: String,
        title: String,
    },
    /// `openWrenchDlg` / `openPrintSelectorDlg` after a wrench or printer hit.
    Inspected {
        brick_id: bri_world::BrickId,
        brick: Box<bri_world::Brick>,
        mode: super::InspectMode,
    },
    /// Movement the player may use now; the client predicts with the same mask.
    Abilities(super::Abilities),
    /// `GameConnection::play2D`: a sound profile only this client hears.
    Sound(String),
    /// Add-On rule music (`play_music`, `stop_music`): the track this
    /// player hears at their ears on the music bus, replacing any before.
    Music(MusicPlay),
    /// Add-On rule ambience (`play_ambient`, `stop_ambient`): a looping
    /// bed this player hears on the effects bus, by key.
    Ambient(AmbientPlay),
    /// Add-On rule `world_volume`: the world's sounds this player hears
    /// turned down for a while.
    WorldVolume(WorldVolumeSet),
    /// A death line: a client with a kill feed shows it there, else in chat.
    Kill(KillLine),
    /// `MessageBoxOK` from the server.
    MessageBox {
        title: String,
        text: String,
    },
    /// `MessageBoxYesNo` from an Add-On: yes sends `package`'s `command`.
    Question {
        title: String,
        text: String,
        package: String,
        command: String,
    },
    /// An Add-On's track picker (`music_menu`): open this player's wrench
    /// Sound dialog under `title`; choosing a track sends `package`'s
    /// `command` with the profile id, NONE with an empty string.
    MusicMenu {
        title: String,
        package: String,
        command: String,
    },
    /// `clientCmdTrustInvite`.
    TrustInvite {
        from: OwnerId,
        name: String,
        principal: [u8; 32],
        level: u8,
    },
    /// `updateClientTrustList`: save this level in the local trust list.
    TrustSaved {
        principal: [u8; 32],
        level: u8,
        name: String,
    },
    /// `secureClientCmd_ClientTrust` for every player, as this viewer sees them.
    PlayerTrust(BTreeMap<OwnerId, super::PlayerTrust>),
    /// The music loops this host's music bricks offer (its Music Files).
    MusicTracks(BTreeSet<String>),
    /// `tempBrick.setColor` under Random Brick Color: the colour the
    /// player's next brick takes, shown on their ghost.
    TempBrickColor(u8),
    /// The build this player copied, to show and place with its tool;
    /// `None` takes it away.
    Blueprint(Option<Box<crate::blueprint::Blueprint>>),
    /// Mirror the copy this player holds, as they see and place it: across
    /// the world's z axis (north and south swap), or else across its x
    /// axis (east and west swap).
    MirrorCopy {
        across_z: bool,
    },
    /// This player's ghost brick becomes `definition` turned
    /// `quarter_turns` where it stands: its mirror image
    /// ([`super::Session::mirror_ghost`]).
    MirrorGhost {
        definition: String,
        quarter_turns: u8,
    },
    /// Put the copy this player holds against the surface at `point`
    /// facing out along `normal`, as a ghost brick is put where it is
    /// aimed.
    MoveCopy {
        point: [f32; 3],
        normal: [f32; 3],
    },
    /// Turn the copy this player holds upside down where it stands, as
    /// they see and place it.
    FlipCopy,
    /// What this player's copies turn about, are super shifted by and put
    /// against a clicked surface by from now on: the whole copy (`whole`),
    /// else the brick each was taken from first.
    PivotCopy {
        whole: bool,
    },
    /// Move the copy this player holds as their brick shift keys would.
    ShiftCopy {
        offset: [i32; 3],
        super_shift: bool,
    },
    /// Turn the copy this player holds as their rotate keys would.
    RotateCopy {
        direction: i8,
    },
    /// Plant the copy this player holds where it stands, as their plant
    /// key would.
    PlantCopy,
    /// Open the wrench for every brick of this player's copy: what they
    /// tick comes back as `Command::WrenchCopy`.
    WrenchCopy {
        bricks: u32,
    },
    /// Whether the image in this player's hand takes their paint and FX
    /// cans (its `commands.paint`) rather than the can coming out.
    TakePaint(bool),
    /// `clientCmdSetScrollMode`: what this player's mouse wheel picks.
    ScrollMode(bri_package_runtime::ops::ScrollMode),
    /// Outline a box for this player while its tool is in their hand (an
    /// Add-On's selection); `None` takes it away.
    SelectionBox(Option<Box<crate::blueprint::Outline>>),
    /// `messageClient(%client, 'MsgPlantError_…')`: the plant-error icon
    /// (and sound, where the player turned it on), as a refused plant shows.
    PlantError(crate::simulation::PlantFailure),
    /// `setControlCameraFov`: an Add-On sets this player's field of view,
    /// or hands it back to their own setting with `None`.
    Fov(Option<f32>),
    /// The gun in this player's hand and what it has to shoot, for HUDs
    /// that draw their own ammo counter, or `None` with no such gun. Sent
    /// as it changes, right after the ammo display's bottom print.
    Ammo(Option<HeldAmmo>),
    /// This player's five inventory slots, including ammunition not held.
    /// Fixed size bounds the wire representation; sent privately on change.
    InventoryAmmo(Box<InventoryAmmoSlots>),
    /// The host emptied this player's hand (an Add-On's `unmount_image`):
    /// bricks, spray can and tools are put away on the client too.
    PutAway,
    /// The minigame turned building off for this player (the minigames'
    /// `cancel_building`, v21's `updateEnableBuilding`): the brick cart
    /// empties and the ghost goes with it, as v21's `MsgSetInvData(0)`
    /// reaches the client. Joining a disabled game sends nothing — the
    /// cart survives joining, as v21's `addMember` leaves it.
    BuildingCancelled,
    /// A score report in its own window (an Add-On's `show_report`, Slayer's
    /// End of Round Report), or `None` to close it.
    Report(Option<Box<bri_package_runtime::report::Report>>),
    /// A panel an Add-On shows this player (`show_panel`), in place of any
    /// open one, or `None` to close it.
    Panel(Option<Box<crate::session::PanelShown>>),
    /// A rule turned this player's view (`kick_view`): degrees up and to
    /// the right, added to where they look.
    ViewKick {
        pitch: f32,
        yaw: f32,
    },
    /// `Sound` at `volume` times its own and `pitch` times its own pitch,
    /// heard out to `radius` (0: its own): an Add-On's radio line, a whisper.
    SoundShaped {
        profile: String,
        volume: f32,
        pitch: f32,
        radius: f32,
    },
    /// A line for a HUD `message_feed` (rules' `hud_line`): shown for
    /// `seconds`, in `color` when given, with one of the feed's `icons`.
    Line {
        feed: String,
        text: String,
        seconds: f32,
        color: Option<[f32; 4]>,
        icon: Option<String>,
    },
    /// A rule is drawing this player's view toward a world point
    /// (`steer_view`): their game eases it there at `rate` degrees a second
    /// while active, recomputing the direction from its own eye each frame;
    /// no point clears the pull, leaving the view exactly where it is. While
    /// active, `grip` scales their look sensitivity (a heavy aim that makes
    /// looking away a struggle) and `fov_delta` dollies their camera in or
    /// out — both temporary: the clear restores them with the pull.
    SteerView {
        seconds: f32,
        at: Option<[f32; 3]>,
        rate: f32,
        grip: f32,
        fov_delta: f32,
    },
    /// `stop_sound`: cut every instance of this profile playing for this
    /// player (a short fade on the client); other players and queued-but-
    /// unstarted cues are untouched.
    StopSound {
        profile: String,
    },
}

/// Minigame requests. The actor is always the authenticated connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MiniGameRequest {
    Create {
        color: u8,
        settings: mg::Settings,
    },
    Configure {
        settings: mg::Settings,
    },
    Join {
        game: u64,
    },
    Leave,
    Invite {
        target: OwnerId,
    },
    Accept {
        game: u64,
    },
    Reject {
        game: u64,
        ignore_owner: bool,
    },
    Kick {
        target: OwnerId,
    },
    Reset,
    RespawnAll,
    End,
    /// Change Add-On settings of `game` (the Mini-Game window's Add-On
    /// Settings), and with `teams` its team list and team settings. The
    /// game's owner or an admin.
    AddOnSettings {
        game: u64,
        settings: Vec<super::SettingEdit>,
        teams: Option<Vec<super::TeamEdit>>,
        /// Do not tell the game's players what changed (Slayer's Notify
        /// Players on Update, off).
        #[serde(default)]
        quiet: bool,
        /// Reset the game once the change is made (Update & Reset).
        #[serde(default)]
        reset: bool,
    },
    /// `request` (Configure, Invite, Kick, Reset, RespawnAll or End) on
    /// `game`, which the player may edit but need not be in: an admin or
    /// a player the host's rules let edit it, from the Mini-Game list.
    Manage {
        game: u64,
        request: Box<MiniGameRequest>,
    },
    /// Put `target` on `team` of `game` (`None`: off its teams), bringing
    /// them into the game first: an editor moving players between teams
    /// (Slayer's Add Member / Remove Member).
    SetTeam {
        game: u64,
        target: OwnerId,
        team: Option<u32>,
    },
}

/// Damage classes from `DamageTypes.cs`; weapon types carry their own name.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum DamageKind {
    Weapon {
        name: String,
        direct: bool,
        /// Which way it was travelling as it struck (a unit vector), when a
        /// shot did it.
        direction: Option<Vec3>,
        /// The projectile that did it, when one did.
        projectile: Option<String>,
        /// The special kill it makes ([`bri_weapons::DamageType::special`]):
        /// a shot a guard sent back.
        special: Option<String>,
        /// The landings of a ricocheting shot before this one.
        bounces: u32,
    },
    Fall,
    Impact,
    Suicide,
    /// A water that kills (`bri_content::environment_pack::LAVA`).
    Lava,
    /// Wrench event output (`kill`, negative `addHealth`).
    Event,
    /// A package operation (explosion, direct damage), named by package.
    Package {
        name: String,
    },
}
impl DamageKind {
    /// A weapon's damage with no hit point (vehicles, the hammer).
    pub(super) fn weapon(name: impl Into<String>, direct: bool) -> Self {
        Self::Weapon {
            name: name.into(),
            direct,
            direction: None,
            projectile: None,
            special: None,
            bounces: 0,
        }
    }
    /// The projectile that did it, as `on_damage` hooks read it.
    pub(super) fn projectile(&self) -> Option<&str> {
        match self {
            Self::Weapon { projectile, .. } => projectile.as_deref(),
            _ => None,
        }
    }
    pub(super) fn direction(&self) -> Option<Vec3> {
        match self {
            Self::Weapon { direction, .. } => *direction,
            _ => None,
        }
    }
    pub(super) fn bounces(&self) -> u32 {
        match self {
            Self::Weapon { bounces, .. } => *bounces,
            _ => 0,
        }
    }
    pub(super) fn special(&self) -> Option<&str> {
        match self {
            Self::Weapon { special, .. } => special.as_deref(),
            _ => None,
        }
    }
    pub(super) fn direct(&self) -> bool {
        matches!(self, Self::Weapon { direct: true, .. })
    }
    /// How `on_damage` hooks name this kind of damage.
    pub(super) fn hook_kind(&self) -> &'static str {
        match self {
            Self::Weapon { .. } => "weapon",
            Self::Fall => "fall",
            Self::Impact => "impact",
            Self::Suicide => "suicide",
            Self::Lava => "lava",
            Self::Event => "event",
            Self::Package { .. } => "package",
        }
    }
    /// The `AddDamageType` name whose kill message this death shows.
    pub(super) fn type_name(&self) -> &str {
        match self {
            Self::Weapon { name, .. } => name,
            Self::Fall => "Fall",
            Self::Impact => "Impact",
            Self::Lava => "Lava",
            Self::Suicide | Self::Event => "Suicide",
            Self::Package { name } => name,
        }
    }
    /// [`Self::type_name`] as hooks see it: a weapon's damage type by its
    /// name, without Torque's `$DamageType::` prefix, so a round's type and
    /// one a script passed to `damage` read the same. A type an Add-On
    /// declared under a name another already had is kept as
    /// `<package>:<name>` ([`bri_weapons::Pack::merge_with`]); hooks see
    /// the name the Add-On gave it.
    pub(super) fn hook_type(&self) -> &str {
        let name = self.type_name();
        let name = match name.get(..13) {
            Some(prefix) if prefix.eq_ignore_ascii_case("$damagetype::") => &name[13..],
            _ => name,
        };
        match self {
            Self::Weapon { .. } => name.rsplit(':').next().unwrap_or(name),
            _ => name,
        }
    }
}

/// The one gate every build action passes, whichever command or tool
/// performs it: a living player, in no mini-game or in one that allows the
/// action (`EnableBuilding`, `EnablePainting`, `EnableWand`).
pub(super) fn ensure_may_build(
    combat: &Combat,
    minigames: &MinigamesWorld,
    action: mg::BuildAction,
) -> Result<()> {
    ensure!(combat.alive, "You are dead");
    let denied = matches!(
        minigames.can_build(combat.player, action),
        Ok(mg::Decision::Deny(_))
    );
    ensure!(
        !denied,
        match action {
            mg::BuildAction::Build => "Building is disabled in this mini-game",
            mg::BuildAction::Paint => "Painting is disabled in this mini-game",
            mg::BuildAction::Wand => "The wand is disabled in this mini-game",
        }
    );
    Ok(())
}

pub(super) fn catalog(pack: &bri_weapons::Pack) -> mg::Catalog {
    let mut items: BTreeMap<String, Option<String>> = CORE_TOOLS
        .iter()
        .map(|id| ((*id).to_string(), None))
        .collect();
    for (id, item) in pack.items.iter().filter(|(_, i)| !i.hidden) {
        items.insert(id.clone(), item.sport.then(|| item.image.clone()));
    }
    mg::Catalog {
        schema_version: mg::SCHEMA_VERSION,
        player_types: [mg::STANDARD_PLAYER.to_string()].into(),
        items,
        limits: mg::Limits::default(),
        defaults: mg::Settings::default(),
    }
}

/// Widen `catalog`'s bounds and change its new games' settings as an
/// Add-On's `minigame_settings` asks (Slayer's Title and respawn times).
pub(super) fn apply_minigame_settings(
    catalog: &mut mg::Catalog,
    def: &bri_package_runtime::content::MinigameSettingsDef,
) -> Result<()> {
    let ms = |range: [u32; 2]| [range[0] * 1000, range[1] * 1000];
    let mut limits = catalog.limits;
    if let Some(n) = def.title_length {
        limits.title = limits.title.max(n);
    }
    let wider = |r: [u32; 2], with: Option<[u32; 2]>| match with {
        Some(w) => {
            let w = ms(w);
            [r[0].min(w[0]), r[1].max(w[1])]
        }
        None => r,
    };
    limits.respawn_ms = wider(limits.respawn_ms, def.respawn_range);
    limits.respawn_ms[0] = limits.respawn_ms[0].max(1000);
    limits.vehicle_respawn_ms = wider(limits.vehicle_respawn_ms, def.vehicle_respawn_range);
    limits.brick_respawn_ms = wider(limits.brick_respawn_ms, def.brick_respawn_range);
    limits.brick_never |= def.brick_never;
    catalog.limits = limits;
    let d = &mut catalog.defaults;
    if let Some(title) = &def.title {
        d.title = title.clone();
    }
    if let Some(s) = def.respawn {
        d.respawn_ms = s.max(1) * 1000;
    }
    if let Some(s) = def.vehicle_respawn {
        d.vehicle_respawn_ms = s * 1000;
    }
    if let Some(s) = def.brick_respawn {
        d.brick_respawn_ms = s * 1000;
    }
    if let Some(wand) = def.enable_wand {
        d.enable_wand = wand;
    }
    if let Some(loadout) = &def.loadout {
        for (slot, item) in d.loadout.iter_mut().zip(loadout) {
            *slot = (!item.is_empty()).then(|| item.clone());
        }
    }
    // A start tool this server lacks is left out rather than refusing the
    // Add-On.
    for slot in &mut d.loadout {
        if slot
            .as_ref()
            .is_some_and(|id| !catalog.items.contains_key(id))
        {
            *slot = None;
        }
    }
    Ok(())
}

/// A game mode's mini-game (`mode.json` `minigame`) as the Mini-Game
/// dialog's settings.
pub(super) fn mode_settings(
    name: &str,
    m: &bri_package_runtime::content::ModeMiniGame,
) -> mg::Settings {
    let ms = |seconds: f32| (seconds * 1000.0).round() as u32;
    let mut loadout: [Option<String>; 5] = Default::default();
    for (slot, item) in loadout.iter_mut().zip(&m.loadout) {
        *slot = Some(item.clone());
    }
    let title = if m.title.trim().is_empty() {
        name.chars().take(35).collect()
    } else {
        m.title.clone()
    };
    mg::Settings {
        title,
        invite_only: false,
        use_all_players_bricks: m.use_all_players_bricks,
        players_use_own_bricks: false,
        use_spawn_bricks: true,
        points_break_brick: m.points_break_brick,
        points_plant_brick: m.points_plant_brick,
        points_kill_player: m.points_kill_player,
        points_kill_self: m.points_kill_self,
        points_die: m.points_die,
        respawn_ms: ms(m.respawn_seconds),
        vehicle_respawn_ms: ms(m.vehicle_respawn_seconds),
        brick_respawn_ms: ms(m.brick_respawn_seconds),
        falling_damage: m.falling_damage,
        weapon_damage: m.weapon_damage,
        self_damage: m.self_damage,
        vehicle_damage: m.vehicle_damage,
        brick_damage: m.brick_damage,
        enable_wand: false,
        enable_building: m.building,
        enable_painting: m.painting,
        player_type: if m.player_type.is_empty() {
            mg::STANDARD_PLAYER.into()
        } else {
            m.player_type.clone()
        },
        loadout,
        lives: mg::Lives::Unlimited,
        bodies: m.bodies.iter().cloned().collect(),
        keep_chosen_body: m.keep_chosen_body,
        spawn_protection_ms: ms(m.spawn_protection_seconds),
        vehicle_return_ms: m.vehicle_return_seconds.map(ms),
        death_view_ms: ms(m.death_view_seconds),
        hold_join_spawn: m.hold_first_spawn,
        announce_bots: m.announce_bots,
    }
}

/// Every selectable archetype (v20's datablocks and packages' named
/// archetypes), whatever weapons are installed.
pub(super) fn new_world(
    mut catalog: mg::Catalog,
    archetypes: &crate::archetype::Archetypes,
) -> MinigamesWorld {
    catalog.player_types = archetypes.choosable().map(|(_, a)| a.id.clone()).collect();
    MinigamesWorld::new(catalog, mg::PolicyMode::Internet, true).unwrap_or_else(|_| {
        MinigamesWorld::new(
            mg::Catalog::minimal_vanilla(),
            mg::PolicyMode::Internet,
            true,
        )
        .expect("minimal vanilla catalog is valid")
    })
}

pub(super) fn color_code(n: u32) -> char {
    char::from_u32(0xE000 + n).unwrap_or(' ')
}

/// `fxDTSBrick::getSpawnPoint`: feet this far below a spawn brick's centre,
/// on its pad, when nothing else is in the way.
const SPAWN_DROP: f32 = 1.3;
/// `fxDTSBrick::getSpawnPoint`: the ray down to that point starts this far
/// above it.
const SPAWN_RAY: f32 = 2.8;
/// `fxDTSBrick::getSpawnPoint`: feet this far above what the ray meets.
const SPAWN_LIFT: f32 = 0.1;

impl Session {
    /// Map spawn points (feet positions) for respawns outside spawn bricks.
    pub fn set_spawn_points(&mut self, points: Vec<Vec3>) -> Result<()> {
        ensure!(
            !points.is_empty() && points.len() <= 256 && points.iter().all(|p| p.is_finite()),
            "Invalid spawn points"
        );
        self.spawn_points = points;
        Ok(())
    }
    pub(super) fn combat_connect(
        &mut self,
        owner: OwnerId,
        name: &str,
        admin: bool,
    ) -> Result<Combat> {
        let player = self
            .minigames
            .connect(mg::AccountId(owner), name.to_string(), admin)
            .map_err(|e| anyhow::anyhow!("Minigame registration failed: {e}"))?;
        self.minigames
            .set_ready(player, true)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let tick = self.simulation.state().tick;
        Ok(Combat {
            player,
            health: MAX_HEALTH,
            alive: true,
            body: 1,
            died_tick: 0,
            respawn_tick: 0,
            spawn_tick: tick,
            shot_once: false,
            light: false,
            image_light_flicker: 0.,
            last_direct: None,
            corpse_cleared: false,
            held: false,
            pain_level: 0.0,
            pain_tick: 0,
            speed_rule: 1.0,
            speed_mods: Default::default(),
            gun_slow: None,
            image_speed: 1.0,
            voice: None,
            voice_count: 0,
            pushed: None,
            lava: None,
            death: None,
            gib: false,
            fired_tick: None,
        })
    }
    pub(super) fn combat_disconnect(&mut self, player: mg::PlayerId) {
        if let Ok(effects) = self.minigames.disconnect(player) {
            let _ = self.apply_minigame_effects(effects);
        }
    }
    pub(super) fn owner_of(&self, player: mg::PlayerId) -> Option<OwnerId> {
        self.peers
            .iter()
            .find(|(_, p)| p.combat.player == player)
            .map(|(id, _)| *id)
    }
    pub(super) fn game_of(&self, owner: OwnerId) -> Option<GameId> {
        self.damage_policy().game_of(owner)
    }
    /// Affiliation of a creator-owned resource group, not the creator's body.
    pub(super) fn resource_game(&self, owner: OwnerId) -> Option<GameId> {
        self.minigames.resource_game(mg::AccountId(owner))
    }
    /// The damage rules over the state they read.
    pub(super) fn damage_policy(&self) -> DamagePolicy<'_> {
        DamagePolicy {
            peers: &self.peers,
            minigames: &self.minigames,
            tick: self.simulation.state().tick,
        }
    }

    /// Who last pushed `owner`'s body with a weapon's impulse, or drove a
    /// vehicle over it, and the tick it landed. Not stable until the modding API freeze.
    pub fn pushed_by(&self, owner: OwnerId) -> Option<(OwnerId, u64)> {
        self.peers.get(&owner)?.combat.pushed
    }
    /// The tick `owner`'s current body spawned (`Vitals::spawn_tick`).
    pub fn spawn_tick(&self, owner: OwnerId) -> Option<u64> {
        Some(self.peers.get(&owner)?.combat.spawn_tick)
    }
    pub fn vitals(&self) -> BTreeMap<OwnerId, Vitals> {
        // The Ragdoll Add-On's `gibbing` toggle, read once for every body:
        // off, the clients' ragdolls hold together however hard they fall
        // apart. Not declared (Add-On not running), gibbing stays on.
        let gibbing = match self.setting_value("ragdoll-rules", None, None, "gibbing") {
            Ok(SettingValue::Bool(b)) => b,
            _ => true,
        };
        self.peers
            .iter()
            .map(|(owner, peer)| {
                let state = self.minigames.player(peer.combat.player).ok();
                (
                    *owner,
                    Vitals {
                        health: peer.combat.health,
                        alive: peer.combat.alive,
                        respawn_tick: peer.combat.respawn_tick,
                        respawn_held: state.is_some_and(|s| s.respawn_held),
                        spawn_tick: peer.combat.spawn_tick,
                        died_tick: (peer.combat.died_tick > 0 || !peer.combat.alive)
                            .then_some(peer.combat.died_tick),
                        death: peer
                            .combat
                            .death
                            .filter(|_| !peer.combat.alive && !peer.combat.held),
                        // Only the death being drawn reads it: a living body
                        // still carries its last verdict until it falls again.
                        gib: peer.combat.gib && !peer.combat.alive,
                        gibbing,
                        firing: peer.combat.alive
                            && self
                                .weapons
                                .actor(ActorId(*owner))
                                .is_some_and(|a| a.trigger_held()),
                        fired_tick: peer.combat.fired_tick,
                        score: state.map_or(0, |s| s.score),
                        minigame: state.and_then(|s| s.game).map(|g| g.0),
                        team: state.and_then(|s| s.team).map(|t| t.0),
                        invite: state.and_then(|s| s.invite).map(|g| g.0),
                        light: peer.combat.light,
                        image_light_flicker: peer.combat.image_light_flicker,
                        mounted: self.mounted(*owner),
                        vehicle_health: self.mounted_health(*owner),
                        ride: self.ride(*owner),
                        look_limits: peer.look_limits,
                        control: peer.control,
                        camera_path: peer
                            .path
                            .as_ref()
                            .filter(|_| peer.control == super::ControlObject::Path)
                            .map(|f| f.path.clone()),
                        camera_point: peer
                            .orbit
                            .filter(|_| peer.control == super::ControlObject::Point),
                        camera_lock: peer
                            .locked
                            .filter(|_| peer.control == super::ControlObject::Locked),
                        talking: peer.talking,
                        sitting: peer.sitting,
                        nametag_hidden: peer.nametag_hidden,
                        ghost: self.ghost_brick(*owner),
                        base_body: peer.overlays.as_ref().map(|o| o.base),
                        held: peer.combat.held,
                    },
                )
            })
            .collect()
    }
    /// `team`'s score in `game` as rules read it: its own points and its
    /// members' scores together (headless probes and tests).
    pub fn team_total(&self, game: u64, team: u32) -> Option<i64> {
        self.minigames
            .team_score(mg::GameId(game), mg::TeamId(team))
            .ok()
    }
    pub fn minigame_views(&self) -> Vec<MiniGameView> {
        self.minigames
            .games()
            .map(|game| {
                MiniGameView {
                    id: game.id.0,
                    // A game mode's mini-game belongs to the server (0).
                    owner: game.owner.0,
                    owner_name: if game.is_server() {
                        "Server".into()
                    } else {
                        self.brick_group_name(game.owner.0)
                    },
                    color: game.color,
                    settings: game.settings.clone(),
                    members: game
                        .members
                        .iter()
                        .filter_map(|m| self.owner_of(*m))
                        .collect(),
                    teams: game.teams.list.clone(),
                    addon_settings: game.addon_settings.clone(),
                    default: self.minigames.default_game() == Some(game.id),
                    paint_color: game.paint_color,
                    shared: game.shared,
                    name_distance: game.name_distance,
                }
            })
            .collect()
    }
    pub fn take_private_notices(&mut self) -> Vec<(OwnerId, Notice)> {
        self.private_notices.drain(..).collect()
    }
    pub(super) fn notify(&mut self, owner: OwnerId, notice: Notice) {
        if self.private_notices.len() == MAX_NOTICES {
            self.private_notices.pop_front();
        }
        self.private_notices.push_back((owner, notice));
    }
    /// A server chat line only `owner` sees.
    pub fn private_chat(&mut self, owner: OwnerId, text: String) {
        self.notify(owner, Notice::Chat(text));
    }
    /// Server-authored chat line (owner 0) visible to everyone.
    pub(super) fn system_chat(&mut self, text: String) {
        self.system_message(None, text);
    }
    /// `MessageAll(tag, text)`: a server chat line whose v20 message type
    /// clients answer with a sound.
    pub(super) fn system_message(&mut self, tag: Option<MessageTag>, text: String) {
        let tick = self.simulation.state().tick;
        let Some(next) = self.next_chat.checked_add(1) else {
            return;
        };
        self.chat.push_back(ChatLine {
            id: self.next_chat,
            owner: 0,
            name: String::new(),
            clan: Default::default(),
            text,
            tick,
            tag,
        });
        self.next_chat = next;
        if self.chat.len() > 100 {
            self.chat.pop_front();
        }
    }
    pub(super) fn chat_game(
        &mut self,
        game: Option<GameId>,
        except: Option<OwnerId>,
        text: String,
    ) {
        match game {
            None => self.system_chat(text),
            Some(game) => {
                for owner in self.conversation_recipients(game) {
                    if Some(owner) != except {
                        self.notify(owner, Notice::Chat(text.clone()));
                    }
                }
            }
        }
    }

    /// Whether `game`'s chat and kill feed name bots
    /// ([`mg::Settings::announce_bots`]); outside a game, always.
    fn announces_bots(&self, game: Option<GameId>) -> bool {
        game.and_then(|g| self.minigames.game(g).ok())
            .is_none_or(|g| g.settings.announce_bots)
    }
    /// A death line to a mini-game's members, for their kill feeds or chat;
    /// outside a game, everyone's chat as [`Self::chat_game`] sends it.
    pub(super) fn kill_game(&mut self, game: Option<GameId>, kill: KillLine) {
        // Outside a game the line is everyone's chat, kept for joiners.
        let Some(game) = game else {
            return self.system_chat(kill.line);
        };
        // A game that names only humans leaves out a kill none took part in.
        let human = |o: OwnerId| !self.bots.is_bot(o);
        if !self.announces_bots(Some(game))
            && !human(kill.victim)
            && !kill.killer.is_some_and(human)
        {
            return;
        }
        let to = self.conversation_recipients(game);
        for owner in to {
            self.notify(owner, Notice::Kill(kill.clone()));
        }
    }
    /// `miniGameCanDamage` for player targets: only members of the same
    /// minigame with weapon damage (and self damage for oneself) can hurt a
    /// player. Players outside minigames are never damaged by weapons.
    pub(super) fn can_damage_player(&self, source: OwnerId, target: OwnerId, radius: bool) -> bool {
        self.damage_policy().player(source, target, radius)
    }

    /// `Armor::Damage`'s spawn protection: the first 2.5 s of a life, until
    /// the player fires (`$Game::PlayerInvulnerabilityTime`), or as long as
    /// their mini-game's `spawn_protection_ms` says (0: none).
    pub(super) fn spawn_protected(&self, owner: OwnerId) -> bool {
        let tick = self.simulation.state().tick;
        let protection = self.spawn_protection_ticks(owner);
        self.peers.get(&owner).is_some_and(|peer| {
            tick.saturating_sub(peer.combat.spawn_tick) < protection && !peer.combat.shot_once
        })
    }
    /// How many ticks of a new life `owner`'s mini-game protects (v20's
    /// 2.5 s outside one).
    fn spawn_protection_ticks(&self, owner: OwnerId) -> u64 {
        let ms = self
            .game_of(owner)
            .and_then(|g| self.minigames.game(g).ok())
            .map_or(mg::DEFAULT_SPAWN_PROTECTION_MS, |g| {
                g.settings.spawn_protection_ms
            });
        u64::from(ms) * mg::TICKS_PER_SECOND / 1000
    }

    /// Which part of living player `owner` a hit at `point` strikes
    /// (`crate::player::hit_region`), or `None` for no living player.
    pub(super) fn region_of(&self, owner: OwnerId, point: Vec3) -> Option<&'static str> {
        let peer = self.peers.get(&owner).filter(|p| p.combat.alive)?;
        Some(crate::player::hit_region(&peer.player, point.to_array()))
    }

    /// `Armor::Damage`: invulnerability, crouch scaling, health and death.
    pub(super) fn damage_player(
        &mut self,
        target: OwnerId,
        amount: f32,
        kind: DamageKind,
        source: Option<OwnerId>,
    ) -> Result<()> {
        self.damage_player_at(target, amount, kind, source, None)
    }

    /// [`Self::damage_player`] from a hit at `at` (a shot's contact point
    /// or a blast's centre, as Torque's `Armor::damage` gets it), which
    /// `on_damage` hooks see with the part of the body it names.
    pub(super) fn damage_player_at(
        &mut self,
        target: OwnerId,
        amount: f32,
        kind: DamageKind,
        source: Option<OwnerId>,
        at: Option<Vec3>,
    ) -> Result<()> {
        if self
            .peers
            .get(&target)
            .is_some_and(|peer| peer.awaiting_client)
        {
            return Ok(());
        }
        let tick = self.simulation.state().tick;
        if !matches!(kind, DamageKind::Suicide | DamageKind::Event)
            && self.passenger_protected(
                target,
                if kind.direct() {
                    bri_vehicles::DamageKind::Direct
                } else {
                    bri_vehicles::DamageKind::Radius
                },
            )
        {
            return Ok(());
        }
        let protection = self.spawn_protection_ticks(target);
        let source_observation = source.and_then(|o| {
            self.peers
                .get(&o)
                .map(|p| (o, Vec3::from(p.player.state().feet)))
        });
        let Some(peer) = self.peers.get_mut(&target) else {
            return Ok(());
        };
        if !peer.combat.alive || !amount.is_finite() || amount <= 0.0 {
            return Ok(());
        }
        if tick.saturating_sub(peer.combat.spawn_tick) < protection
            && !peer.combat.shot_once
            && !matches!(kind, DamageKind::Suicide | DamageKind::Event)
        {
            return Ok(());
        }
        let mut amount = amount;
        if peer.player.state().crouched {
            let crouch = self
                .archetypes
                .resolve(peer.player.state().archetype)
                .crouch_damage;
            amount *= if kind.direct() {
                crouch.direct
            } else {
                crouch.indirect
            };
        }
        // Where it struck, measured before any hook moves the body. A body
        // with hit bones is struck at the bone nearest the point: its part
        // is the bone's, and a direct hit hurts by the bone's multiplier.
        let bone = at.and_then(|point| {
            self.simulation
                .body_bones(target)
                .and_then(|body| body.nearest(point))
        });
        if let Some(bone) = bone
            && kind.direct()
        {
            amount *= bone.modifier;
        }
        let hit = at.map(|point| {
            (
                point,
                bone.map_or_else(
                    || crate::player::hit_region(&peer.player, point.to_array()),
                    |bone| bone.region.name(),
                ),
            )
        });
        // Add-Ons have the last word on how much it hurts.
        let (amount, renamed) = self.package_damage(target, source, amount, &kind, hit);
        if amount <= 0.0 {
            return Ok(());
        }
        // A hook may name another damage type (a crit's kill message).
        let kind = match renamed {
            Some(name) => DamageKind::Weapon {
                direct: self
                    .weapons
                    .pack
                    .damage_type(&name)
                    .is_some_and(|t| t.direct),
                direction: kind.direction(),
                projectile: kind.projectile().map(str::to_owned),
                special: kind.special().map(str::to_owned),
                bounces: kind.bounces(),
                name,
            },
            None => kind,
        };
        let Some(peer) = self.peers.get_mut(&target) else {
            return Ok(());
        };
        if !peer.combat.alive {
            return Ok(());
        }
        if let DamageKind::Weapon {
            name, direct: true, ..
        } = &kind
        {
            peer.combat.last_direct = Some((name.clone(), tick));
        }
        let lost = amount.min(peer.combat.health);
        peer.combat.health = (peer.combat.health - amount).max(0.0);
        peer.combat.pain_level = if tick.saturating_sub(peer.combat.pain_tick) > PAIN_TICKS {
            amount
        } else {
            peer.combat.pain_level + amount
        };
        peer.combat.pain_tick = tick;
        let alive = peer.combat.health > 0.0;
        let level = peer.combat.pain_level;
        let feet = peer.player.state().feet;
        let sound = self
            .archetypes
            .resolve(peer.player.state().archetype)
            .sounds
            .pain
            .clone();
        self.bots.note_hurt(target, source_observation, tick);
        self.observe_damage_result(DamageResult {
            victim: target,
            source,
            amount: lost,
            projectile: match &kind {
                DamageKind::Weapon { projectile, .. } => projectile.clone(),
                _ => None,
            },
            tick,
        });
        self.emote_cue(
            tick,
            crate::presentation::CueKind::Pain {
                actor: target,
                level,
                cry: alive && amount > 10.0,
                sound,
            },
            feet,
        );
        if alive {
            return Ok(());
        }
        self.kill(target, source, kind, at)?;
        // A killing blow hitting for at least twice the body's max health
        // takes an Add-On ragdoll apart as it falls — unless the Ragdoll
        // Rules Add-On's `gibbing` server setting is off. Replicated health
        // can't tell which blow killed (a 250 on 20 and a 20 on 20 both
        // arrive as 20 to 0), so the verdict rides `Vitals::gib`: `kill`
        // cleared it and this sets it either way. When the setting isn't
        // declared (Add-On not running), gibbing stays on as before.
        let gib_enabled = match self.setting_value("ragdoll-rules", None, None, "gibbing") {
            Ok(SettingValue::Bool(b)) => b,
            _ => true,
        };
        let gib = amount >= 2.0 * self.max_health(target) && gib_enabled;
        if let Some(peer) = self.peers.get_mut(&target) {
            peer.combat.gib = gib;
        }
        Ok(())
    }

    /// The killing hit as a ragdoll body takes it: none for a body without
    /// one. A damage type's own kick wins over the archetype's.
    fn death_hit(
        &self,
        state: &crate::player::PlayerState,
        kind: &DamageKind,
        direction: Option<Vec3>,
        at: Option<Vec3>,
    ) -> Option<DeathHit> {
        let ragdoll = self
            .archetypes
            .resolve(state.archetype)
            .look
            .ragdoll
            .as_ref()?;
        let own = match kind {
            DamageKind::Weapon { name, .. } => self
                .weapons
                .pack
                .damage_type(name)
                .and_then(|t| t.death_kick),
            _ => None,
        };
        Some(DeathHit {
            direction: direction
                .and_then(Vec3::try_normalize)
                .map(|d| d.to_array()),
            point: at.map(|p| p.to_array()),
            kick: own.unwrap_or(ragdoll.kick),
            prone_shot: state.posture.prone && kind.projectile().is_some(),
        })
    }

    pub(super) fn kill(
        &mut self,
        victim: OwnerId,
        killer: Option<OwnerId>,
        kind: DamageKind,
        at: Option<Vec3>,
    ) -> Result<()> {
        let tick = self.simulation.state().tick;
        let Some(peer) = self.peers.get(&victim) else {
            return Ok(());
        };
        let player = peer.combat.player;
        let LifeState::Alive { life } = self
            .minigames
            .player(player)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .life
        else {
            return Ok(());
        };
        let instigator = killer.filter(|k| self.peers.contains_key(k));
        // The side the killing hit came from: the shot's way, else from
        // whoever killed them.
        let state = peer.player.state();
        let direction = kind.direction().or_else(|| {
            let killer = instigator.filter(|k| *k != victim)?;
            let from = Vec3::from(self.peers.get(&killer)?.player.state().feet);
            Some(Vec3::from(state.feet) - from)
        });
        let death_pose = DeathPose {
            from: direction.and_then(|d| HitSide::of(Vec3::new(d.x, 0.0, d.z), state.body_yaw())),
            roll: (victim ^ tick)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .to_be_bytes()[0],
            hit: self.death_hit(state, &kind, direction, at),
        };
        // A killer from another minigame (or none) cannot be credited.
        let killer = killer.filter(|k| *k == victim || self.game_of(*k) == self.game_of(victim));
        let killer_player = killer
            .and_then(|k| self.peers.get(&k))
            .map(|p| p.combat.player);
        let game = self.game_of(victim);
        let round = game.and_then(|g| self.minigames.game(g).ok().map(|g| g.round));
        let effects = self
            .minigames
            .died(player, life, killer_player)
            .map_err(|e| anyhow::anyhow!("Death rejected: {e}"))?;
        let death = super::DeathResult {
            victim,
            life,
            killer: killer.filter(|k| self.peers.contains_key(k)),
            game: game.map(|g| g.0),
            round,
            tick,
        };
        // Radius deaths within 0.1 s of a direct hit report the direct type.
        let kind = match (&kind, &peer.combat.last_direct) {
            (
                DamageKind::Weapon {
                    direct: false,
                    special,
                    ..
                },
                Some((name, at)),
            ) if tick.saturating_sub(*at) < 12 => DamageKind::Weapon {
                name: name.clone(),
                direct: true,
                direction: None,
                projectile: None,
                special: special.clone(),
                bounces: 0,
            },
            _ => kind,
        };
        // Packages see every death and who caused it; their own policy
        // decides credit.
        self.package_death(victim, instigator);
        if let Some(game) = self.game_of(victim) {
            self.fire_rule_game_fact("onRulePlayerDied", game, Some(victim), instigator);
        }
        self.eject(victim);
        // `Armor::onDisabled` forces every rider off.
        self.release_riders(victim);
        {
            let peer = self.peers.get_mut(&victim).unwrap();
            peer.combat.alive = false;
            // Every death starts un-gibbed: the damage path overwrites this
            // once `kill` returns, so every other way of dying stays silent.
            peer.combat.gib = false;
            self.bots
                .note_death(victim, Vec3::from(peer.player.state().feet));
            peer.player.set_corpse(&mut self.simulation.physics, true);
            peer.combat.health = 0.0;
            peer.combat.died_tick = tick;
            peer.combat.death = Some(death_pose);
            // A corpse keeps no laid-on archetypes (`pushDatablock`).
            peer.overlays = None;
            peer.stance = None;
            peer.combat.corpse_cleared = false;
            peer.discard_inputs();
            // A rule-locked view outlives its body - V21's win camera held
            // through a crash and only the Add-On that set it releases it.
            if peer.control != super::ControlObject::Locked {
                peer.control = super::ControlObject::Corpse;
            }
        }
        self.observe_death_result(death);
        if let Some(brick) = self.bots.spawn_brick(victim) {
            self.fire_package_input(
                brick,
                "onBotDeath",
                instigator.filter(|killer| !self.is_bot(*killer)),
                super::events::InputExtra {
                    bot: Some(self.player_entity(victim)),
                    killer: instigator,
                    game,
                    ..Default::default()
                },
            );
        }
        self.weapons.trigger(ActorId(victim), false)?;
        self.weapon_triggers.remove(&victim);
        // `armor::onDisabled` drops a held ball before the body goes limp.
        let _ = self.weapons.drop_ball(ActorId(victim));
        let _ = self.weapons.equip(ActorId(victim), None);
        // A corpse's emote slot runs nothing more. An image whose states
        // run commands comes off, as `medigunHealImage::onHeal` unmounted
        // itself from a dead wearer; an emote or pain plays out.
        let scripted = self
            .weapons
            .emote_state(ActorId(victim))
            .is_some_and(|(image, _)| {
                self.weapons
                    .pack
                    .images
                    .get(image)
                    .is_some_and(|i| !i.commands.is_empty())
            });
        if scripted {
            let feet = self.peers[&victim].player.state().feet;
            self.emote_cue(
                tick,
                crate::presentation::CueKind::Emote {
                    actor: victim,
                    name: String::new(),
                },
                feet,
            );
        } else {
            let _ = self.weapons.emote(ActorId(victim), None);
        }
        // What an Add-On hung on the body (a carried flag) goes with it; the
        // Add-On's `on_death` decides what becomes of it.
        self.weapons.clear_worn(ActorId(victim));
        let state = self.peers[&victim].player.state();
        let feet = state.feet;
        let sound = self
            .archetypes
            .resolve(state.archetype)
            .sounds
            .death
            .clone();
        self.cues.emit(
            tick,
            crate::presentation::CueKind::Death {
                actor: victim,
                sound,
            },
            feet,
        );
        self.apply_minigame_effects(effects)?;
        // `GameConnection::onDeath`: the type's suicide or murder message.
        let victim_name = self.peers[&victim].name.clone();
        let killer_name = killer
            .filter(|k| *k != victim)
            // A killer who has left since the shot counts as no killer.
            .and_then(|k| self.peers.get(&k).map(|p| p.name.clone()));
        let pack = &self.weapons.pack;
        // v20 has no Lava type; its line is the suicide's (a skull and the
        // name), as v21's is.
        let base = pack
            .damage_type(kind.type_name())
            .or_else(|| {
                matches!(kind, DamageKind::Lava)
                    .then(|| pack.damage_type("Suicide"))
                    .flatten()
            })
            .cloned();
        // A special kill (Support_SpecialKills) lays its message over the
        // killing type's.
        let special = kind
            .special()
            .and_then(|name| pack.damage_types.get(&name.to_ascii_lowercase()))
            .filter(|t| t.special)
            .cloned();
        // The line for these names: an Add-On's death message may rename
        // the victim or killer, or hide the killer.
        let line = |victim_name: &str, killer_name: Option<&str>| match (&special, &base) {
            (Some(s), base) => s.special_message(base.as_ref(), victim_name, killer_name),
            (None, Some(t)) => t.message(victim_name, killer_name),
            (None, None) => killer_name.map_or_else(
                || victim_name.to_owned(),
                |k| format!("{k} killed {victim_name}"),
            ),
        };
        let text = line(&victim_name, killer_name.as_deref());
        let game = self.game_of(victim);
        let shown_killer = killer.filter(|k| *k != victim && killer_name.is_some());
        let weapon = kind.type_name().to_string();
        let feed = |line: String, victim_name: String, killer_name: Option<String>| KillLine {
            line,
            victim,
            victim_name,
            killer: shown_killer.filter(|_| killer_name.is_some()),
            killer_name,
            weapon: weapon.clone(),
        };
        match self.package_death_message(
            victim,
            shown_killer,
            kind.hook_kind(),
            kind.type_name(),
            &text,
        ) {
            super::packages::DeathLine::Engine => {
                let kill = feed(text, victim_name.clone(), killer_name.clone());
                self.kill_game(game, kill);
            }
            super::packages::DeathLine::Hidden => {}
            super::packages::DeathLine::Changed {
                victim: v,
                killer: k,
                hide_killer,
                suffix,
                line: whole,
                to,
            } => {
                let mut text = whole.unwrap_or_else(|| {
                    line(
                        v.as_deref().unwrap_or(&victim_name),
                        if hide_killer {
                            None
                        } else {
                            k.as_deref().or(killer_name.as_deref())
                        },
                    )
                });
                if !suffix.is_empty() {
                    text.push(' ');
                    text.push_str(&suffix);
                }
                let shown_killer_name = if hide_killer {
                    None
                } else {
                    k.or(killer_name.clone())
                };
                let kill = feed(
                    text,
                    v.unwrap_or_else(|| victim_name.clone()),
                    shown_killer_name,
                );
                match to {
                    Some(to) => {
                        for owner in to {
                            self.notify(owner, Notice::Kill(kill.clone()));
                        }
                    }
                    None => self.kill_game(game, kill),
                }
            }
        }
        Ok(())
    }

    /// `player.delete()` (Slayer's `/addLives` taking a living member's
    /// last life): the body goes without a death, so nobody scores, no
    /// death line is printed and no rules hear of a death. The member waits
    /// as the dead do, and the corpse is cleared at once. A body the rules
    /// already count as dead (a fresh kill) is cleared the same way: its
    /// death was the game's to process, so only the lie goes, at once and
    /// without a poof.
    pub(super) fn remove_body(&mut self, owner: OwnerId) -> Result<()> {
        let Some(peer) = self.peers.get(&owner) else {
            return Ok(());
        };
        if !peer.combat.alive && !peer.combat.corpse_cleared {
            // Dead bodies have no life to remove; the corpse alone is ours.
            self.clear_body(owner)?;
            return Ok(());
        }
        let player = peer.combat.player;
        let LifeState::Alive { life } = self
            .minigames
            .player(player)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .life
        else {
            return Ok(());
        };
        let effects = self
            .minigames
            .removed(player, life)
            .map_err(|e| anyhow::anyhow!("Body removal rejected: {e}"))?;
        self.clear_body(owner)?;
        self.apply_minigame_effects(effects)
    }

    /// The body of a member the rules already count as dead goes at once, with no death: the rider and weapon state with it, the
    /// corpse cleared on the next step.
    fn clear_body(&mut self, owner: OwnerId) -> Result<()> {
        let tick = self.simulation.state().tick;
        self.eject(owner);
        self.release_riders(owner);
        {
            let peer = self.peers.get_mut(&owner).unwrap();
            peer.combat.alive = false;
            peer.player.set_corpse(&mut self.simulation.physics, true);
            peer.combat.health = 0.0;
            // Held out of the world: no body to lie, fall or be drawn.
            peer.combat.held = true;
            peer.combat.death = None;
            peer.combat.died_tick = tick;
            peer.player.set_solid(&mut self.simulation.physics, false);
            peer.combat.corpse_cleared = true;
            peer.discard_inputs();
            // A rule-locked view outlives its body - V21's win camera held
            // through a crash and only the Add-On that set it releases it.
            if peer.control != super::ControlObject::Locked {
                peer.control = super::ControlObject::Corpse;
            }
        }
        self.weapons.trigger(ActorId(owner), false)?;
        self.weapon_triggers.remove(&owner);
        let _ = self.weapons.drop_ball(ActorId(owner));
        let _ = self.weapons.equip(ActorId(owner), None);
        self.weapons.clear_worn(ActorId(owner));
        Ok(())
    }

    /// A chat line an Add-On's rules wrote: to `to`, or everyone.
    pub(super) fn send_rules_line(&mut self, line: String, to: Option<Vec<OwnerId>>) {
        let to = to.unwrap_or_else(|| self.peers.keys().copied().collect());
        for owner in to {
            self.notify(owner, Notice::Chat(line.clone()));
        }
    }

    /// Minigame team chat (`serverCmdTeamMessageSent`).
    pub(super) fn team_chat(
        &mut self,
        owner: OwnerId,
        name: &str,
        clan: &super::Clan,
        text: &str,
    ) -> Result<()> {
        let Some(game) = self.game_of(owner) else {
            self.notify(
                owner,
                Notice::Chat(format!(
                    "{}Team chat disabled - You are not in a mini-game.",
                    color_code(5)
                )),
            );
            return Ok(());
        };
        match self.package_chat(owner, text, true) {
            super::packages::ChatAnswer::Engine => {}
            super::packages::ChatAnswer::Dropped => return Ok(()),
            super::packages::ChatAnswer::Line { line, to } => {
                self.send_rules_line(line, to);
                return Ok(());
            }
        }
        // Private-use escapes are color codes; strip any the sender typed.
        let plain = |text: &str| -> String {
            text.chars()
                .filter(|c| !c.is_control() && !(0xE000..0xE010).contains(&(*c as u32)))
                .map(|c| match c {
                    '<' => '\u{2039}',
                    '>' => '\u{203A}',
                    c => c,
                })
                .collect()
        };
        let line =
            // `'\c7%1\c3%2\c7%3\c4: %4'`: clan prefix, name, clan suffix.
            format!(
                "{}{}{}{}{}{}{}: {}",
                color_code(7),
                plain(&clan.prefix),
                color_code(3),
                plain(name),
                color_code(7),
                plain(&clan.suffix),
                color_code(4),
                plain(text)
            );
        // On a team (an Add-On's teams), only teammates and allies hear it.
        let player = self.peers[&owner].combat.player;
        if self.minigames.team_of(player).is_some() {
            let hearers: Vec<_> = self
                .minigames
                .game(game)
                .map(|g| g.members.iter().copied().collect())
                .unwrap_or_default();
            for member in hearers {
                if (member == player || self.minigames.allied(player, member))
                    && let Some(to) = self.owner_of(member)
                {
                    self.notify(to, Notice::Chat(line.clone()));
                }
            }
        } else {
            self.chat_game(Some(game), None, line);
        }
        Ok(())
    }
    /// Self-inflicted death (`serverCmdSuicide`).
    pub(super) fn suicide(&mut self, owner: OwnerId) -> Result<()> {
        let peer = self.peers.get(&owner).context("Unknown connection")?;
        ensure!(peer.combat.alive, "You are already dead");
        self.kill(owner, Some(owner), DamageKind::Suicide, None)
    }

    /// Click-to-respawn after death.
    pub(super) fn request_respawn(&mut self, owner: OwnerId) -> Result<()> {
        let tick = self.simulation.state().tick;
        let peer = self.peers.get(&owner).context("Unknown connection")?;
        ensure!(!peer.combat.alive, "You are alive");
        ensure!(tick >= peer.combat.respawn_tick, "Not ready to respawn yet");
        ensure!(
            self.bots.spawn_brick(owner).is_none_or(|source| {
                self.simulation
                    .state()
                    .bricks
                    .get(&source)
                    .is_some_and(|b| !b.damage_hidden)
            }),
            "The bot's spawn brick is destroyed"
        );
        self.package_policy("respawn", owner)?;
        let peer = self.peers.get(&owner).context("Unknown connection")?;
        let effects = self
            .minigames
            .execute(mg::Command::Respawn {
                actor: peer.combat.player,
            })
            .map_err(|e| anyhow::anyhow!("Respawn rejected: {e}"))?;
        self.apply_minigame_effects(effects)
    }

    pub(super) fn toggle_light(&mut self, owner: OwnerId) -> Result<()> {
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        ensure!(peer.combat.alive, "Dead players cannot use lights");
        peer.combat.light = !peer.combat.light;
        Ok(())
    }

    /// A player's mini-game request, as the Mini-Game window and its
    /// commands send it: the host's Add-On rules are asked first
    /// (`on_minigame_request`).
    pub(super) fn minigame_request(
        &mut self,
        owner: OwnerId,
        request: MiniGameRequest,
    ) -> Result<()> {
        let player = self
            .peers
            .get(&owner)
            .context("Unknown connection")?
            .combat
            .player;
        let current = self.minigames.player(player).ok().and_then(|p| p.game);
        let own = self.minigames.owned_game(player).ok();
        // An editor acting on another game names it.
        let (on, request) = match request {
            MiniGameRequest::Manage { game, request } => {
                ensure!(
                    matches!(
                        *request,
                        MiniGameRequest::Configure { .. }
                            | MiniGameRequest::Invite { .. }
                            | MiniGameRequest::Kick { .. }
                            | MiniGameRequest::Reset
                            | MiniGameRequest::RespawnAll
                            | MiniGameRequest::End
                    ),
                    "Not a request about a mini-game"
                );
                (Some(GameId(game)), *request)
            }
            other => (None, other),
        };
        let mine = on.or(own).or(current);
        let (action, game, target) = match &request {
            MiniGameRequest::Create { .. } => ("create", mine, None),
            MiniGameRequest::Configure { .. } => ("edit", mine, None),
            MiniGameRequest::AddOnSettings { game, .. } => ("edit", Some(GameId(*game)), None),
            MiniGameRequest::Join { game } => ("join", Some(GameId(*game)), None),
            MiniGameRequest::Leave => ("leave", current, None),
            MiniGameRequest::Invite { target } => ("invite", mine, Some(*target)),
            MiniGameRequest::Kick { target } => ("kick", mine, Some(*target)),
            MiniGameRequest::Reset => ("reset", mine, None),
            MiniGameRequest::RespawnAll => ("respawn_all", mine, None),
            MiniGameRequest::End => ("end", mine, None),
            MiniGameRequest::SetTeam { game, target, .. } => {
                ("team", Some(GameId(*game)), Some(*target))
            }
            MiniGameRequest::Reject {
                game,
                ignore_owner: true,
            } => ("ignore", Some(GameId(*game)), None),
            MiniGameRequest::Accept { .. } | MiniGameRequest::Reject { .. } => {
                return self.minigame_act(owner, request, false, None);
            }
            MiniGameRequest::Manage { .. } => anyhow::bail!("Not a request about a mini-game"),
        };
        // On another game, or on their own game when they do not own it
        // (an admin managing the game they play in), the engine's own rule:
        // its editors (owner or admin) may.
        let foreign = on.filter(|g| {
            Some(*g) != own
                || self
                    .minigames
                    .game(*g)
                    .is_ok_and(|game| game.owner != player.account)
        });
        let team = match &request {
            MiniGameRequest::SetTeam { team, .. } => *team,
            _ => None,
        };
        let teams = match &request {
            MiniGameRequest::AddOnSettings { teams, .. } => teams.as_ref().map(Vec::len),
            _ => None,
        };
        match self.package_minigame_request(owner, action, game, target, team, teams) {
            super::packages::Answer::Engine if foreign.is_some() => {
                let game = foreign.expect("checked");
                ensure!(
                    self.minigames.can_edit(player, game),
                    "Only the mini-game's owner or an admin can do that"
                );
                self.minigame_act(owner, request, true, Some(game))
            }
            super::packages::Answer::Engine => self.minigame_act(owner, request, false, None),
            super::packages::Answer::Granted => self.minigame_act(owner, request, true, on),
            super::packages::Answer::Refused { .. } if action == "ignore" => {
                let MiniGameRequest::Reject { game, .. } = request else {
                    unreachable!("ignore is a reject")
                };
                self.minigame_act(
                    owner,
                    MiniGameRequest::Reject {
                        game,
                        ignore_owner: false,
                    },
                    false,
                    None,
                )
            }
            // The Mini-Game window waits on its Save: a refusal is its
            // answer, not a success with a message beside it.
            super::packages::Answer::Refused { text, .. } if action == "edit" => {
                // Without its colour codes: the window shows it as is.
                anyhow::bail!(
                    "{}",
                    text.chars()
                        .filter(|c| !('\u{e000}'..='\u{e00f}').contains(c))
                        .collect::<String>()
                )
            }
            super::packages::Answer::Refused {
                title: Some(title),
                text,
            } => {
                self.notify(owner, Notice::MessageBox { title, text });
                Ok(())
            }
            super::packages::Answer::Refused { title: None, text } => {
                self.notify(owner, Notice::Chat(format!("{}{text}", color_code(5))));
                Ok(())
            }
        }
    }

    /// Carry out a mini-game request; `granted`: the host's rules let the
    /// player do it to their game (or the game `on`) though they do not
    /// own it.
    pub(super) fn minigame_act(
        &mut self,
        owner: OwnerId,
        request: MiniGameRequest,
        granted: bool,
        on: Option<GameId>,
    ) -> Result<()> {
        let actor = self
            .peers
            .get(&owner)
            .context("Unknown connection")?
            .combat
            .player;
        let lookup = |session: &Self, target: OwnerId| -> Result<mg::PlayerId> {
            Ok(session
                .peers
                .get(&target)
                .context("Unknown player")?
                .combat
                .player)
        };
        let owned = |session: &Self| -> Result<GameId> {
            session
                .minigames
                .owned_game(actor)
                .map_err(|_| anyhow::anyhow!("You do not own a mini-game"))
        };
        let mine = |session: &Self| -> Result<GameId> {
            on.or_else(|| session.minigames.owned_game(actor).ok())
                .or_else(|| session.minigames.player(actor).ok().and_then(|p| p.game))
                .context("You are not in a mini-game")
        };
        if granted {
            let manage = |action| -> Result<mg::Command> {
                Ok(mg::Command::Manage {
                    actor,
                    game: mine(self)?,
                    action,
                })
            };
            let command = match request {
                MiniGameRequest::SetTeam { game, target, team } => {
                    return self.move_to_team(GameId(game), target, team);
                }
                MiniGameRequest::AddOnSettings {
                    game,
                    settings,
                    teams,
                    quiet,
                    reset,
                } => {
                    let resets = self.edit_settings(
                        super::packages::Editor::Granted(owner),
                        GameId(game),
                        settings,
                        teams,
                        quiet,
                        false,
                    )?;
                    if !reset && !resets {
                        return Ok(());
                    }
                    mg::Command::Manage {
                        actor,
                        game: GameId(game),
                        action: mg::Manage::Reset,
                    }
                }
                MiniGameRequest::Join { game } => {
                    let game = GameId(game);
                    ensure!(
                        self.minigames.player(actor).ok().and_then(|p| p.game) != Some(game),
                        "Already in that mini-game"
                    );
                    let effects = self
                        .minigames
                        .host_place(actor, Some(game))
                        .map_err(|e| anyhow::anyhow!("Mini-game request rejected: {e}"))?;
                    return self.apply_minigame_effects(effects);
                }
                MiniGameRequest::Configure { settings } => {
                    manage(mg::Manage::Configure(Box::new(settings)))?
                }
                MiniGameRequest::Invite { target } => {
                    manage(mg::Manage::Invite(lookup(self, target)?))?
                }
                MiniGameRequest::Kick { target } => {
                    manage(mg::Manage::Kick(lookup(self, target)?))?
                }
                MiniGameRequest::Reset => manage(mg::Manage::Reset)?,
                MiniGameRequest::RespawnAll => manage(mg::Manage::RespawnAll)?,
                MiniGameRequest::End => manage(mg::Manage::End)?,
                // Creating, leaving and answering invitations are the
                // player's own to do.
                other => return self.minigame_act(owner, other, false, None),
            };
            return self.run_minigame_command(owner, command);
        }
        let command = match request {
            MiniGameRequest::AddOnSettings {
                game,
                settings,
                teams,
                quiet,
                reset,
            } => {
                let resets = self.edit_settings(
                    super::packages::Editor::Player(owner),
                    GameId(game),
                    settings,
                    teams,
                    quiet,
                    false,
                )?;
                // A changed setting that resets the game (Slayer's Game
                // Mode) resets it as Update & Reset would.
                if !reset && !resets {
                    return Ok(());
                }
                // Update & Reset: whoever may edit the game may reset it
                // with the change.
                mg::Command::Manage {
                    actor,
                    game: GameId(game),
                    action: mg::Manage::Reset,
                }
            }
            MiniGameRequest::Manage { .. } => anyhow::bail!("Not a request about a mini-game"),
            MiniGameRequest::SetTeam { game, target, team } => {
                ensure!(
                    self.minigames.can_edit(actor, GameId(game)),
                    "Only the mini-game's owner or an admin can do that"
                );
                return self.move_to_team(GameId(game), target, team);
            }
            MiniGameRequest::Create { color, settings } => mg::Command::Create {
                actor,
                color,
                settings,
            },
            MiniGameRequest::Configure { settings } => mg::Command::Configure { actor, settings },
            MiniGameRequest::Join { game } => mg::Command::Join {
                actor,
                game: GameId(game),
            },
            MiniGameRequest::Leave => mg::Command::Leave { actor },
            MiniGameRequest::Invite { target } => mg::Command::Invite {
                actor,
                target: lookup(self, target)?,
            },
            MiniGameRequest::Accept { game } => mg::Command::Accept {
                actor,
                game: GameId(game),
            },
            MiniGameRequest::Reject { game, ignore_owner } => mg::Command::Reject {
                actor,
                game: GameId(game),
                ignore_owner,
            },
            MiniGameRequest::Kick { target } => mg::Command::Kick {
                actor,
                target: lookup(self, target)?,
            },
            MiniGameRequest::Reset => mg::Command::Reset {
                game: owned(self)?,
                authority: mg::EventAuthority::Owner(actor),
            },
            MiniGameRequest::RespawnAll => mg::Command::RespawnAll {
                game: owned(self)?,
                authority: mg::EventAuthority::Owner(actor),
            },
            MiniGameRequest::End => mg::Command::End { actor },
        };
        self.run_minigame_command(owner, command)
    }

    /// Put `target` on `team` of `game`, bringing them into it first.
    fn move_to_team(&mut self, game: GameId, target: OwnerId, team: Option<u32>) -> Result<()> {
        let player = self
            .peers
            .get(&target)
            .context("Unknown player")?
            .combat
            .player;
        let team = team.map(mg::TeamId);
        if let Some(t) = team {
            ensure!(
                self.minigames
                    .game(game)
                    .is_ok_and(|g| g.teams.get(t).is_some()),
                "No such team"
            );
        }
        if self.minigames.player(player).ok().and_then(|p| p.game) != Some(game) {
            let effects = self
                .minigames
                .host_place(player, Some(game))
                .map_err(|e| anyhow::anyhow!("Mini-game request rejected: {e}"))?;
            self.apply_minigame_effects(effects)?;
        }
        let effects = self
            .minigames
            .assign_team(player, team)
            .map_err(|e| anyhow::anyhow!("Team rejected: {e}"))?;
        self.apply_minigame_effects(effects)
    }

    /// Run a player's mini-game command and tell those it concerns.
    fn run_minigame_command(&mut self, owner: OwnerId, command: mg::Command) -> Result<()> {
        let reset = matches!(
            command,
            mg::Command::Reset { .. }
                | mg::Command::Manage {
                    action: mg::Manage::Reset,
                    ..
                }
        );
        let kicked = match &command {
            mg::Command::Kick { target, .. }
            | mg::Command::Manage {
                action: mg::Manage::Kick(target),
                ..
            } => Some(*target),
            _ => None,
        };
        let rejected = match &command {
            mg::Command::Reject {
                game, ignore_owner, ..
            } => Some((*game, *ignore_owner)),
            _ => None,
        };
        let created = matches!(command, mg::Command::Create { .. });
        // MiniGameSO::endGame tells every member; they are gone afterwards.
        let ending: Vec<OwnerId> = if let mg::Command::Manage {
            action: mg::Manage::End,
            game,
            ..
        } = &command
        {
            self.minigames
                .game(*game)
                .map(|g| g.members.iter().filter_map(|&m| self.owner_of(m)).collect())
                .unwrap_or_default()
        } else if matches!(command, mg::Command::End { .. }) {
            self.game_of(owner)
                .and_then(|game| self.minigames.game(game).ok())
                .map(|g| g.members.iter().filter_map(|&m| self.owner_of(m)).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let kicked =
            kicked.and_then(|t| Some((self.owner_of(t)?, self.minigames.player(t).ok()?.game?)));
        let effects = self.minigames.execute(command).map_err(|e| {
            anyhow::anyhow!(match e {
                mg::Error::Cooldown => "Please wait before doing that again".to_string(),
                mg::Error::InviteOnly => "That mini-game is invite only".to_string(),
                mg::Error::ColorUnavailable => "That color is already taken".to_string(),
                mg::Error::AlreadyOwner => "You already own a mini-game".to_string(),
                mg::Error::NotOwner => "Only the mini-game owner can do that".to_string(),
                mg::Error::AlreadyMember => "Already in that mini-game".to_string(),
                mg::Error::InvalidSettings => "Invalid mini-game settings".to_string(),
                mg::Error::UnknownContent => "Unknown item or player type".to_string(),
                mg::Error::ServerGame => {
                    "This server's game mode runs the only mini-game".to_string()
                }
                other => format!("Mini-game request rejected: {other}"),
            })
        })?;
        if created {
            self.notify(
                owner,
                Notice::Chat(format!("{}Mini-game created.", color_code(5))),
            );
        }
        for member in ending {
            self.notify(
                member,
                Notice::Chat(format!("{}The mini-game ended.", color_code(5))),
            );
        }
        if let Some((victim, game)) = kicked {
            self.queue_player_event("kicked", game.0, victim, Some(owner), false);
        }
        if let Some((game, ignored)) = rejected {
            self.queue_player_event("rejected", game.0, owner, None, ignored);
        }
        if reset {
            let name = self.peers[&owner].name.clone();
            let game = self.game_of(owner);
            self.chat_game(
                game,
                None,
                format!(
                    "{}{name}{} reset the mini-game",
                    color_code(3),
                    color_code(5)
                ),
            );
        }
        // Start/reset wave: pre-assign each member a distinct spawn brick
        // from a shuffled list so nobody stacks on the same brick.
        #[allow(clippy::collapsible_if)]
        if created || reset {
            if let Some(game) = self.game_of(owner) {
                self.assign_wave_spawns(game);
            }
        }
        self.apply_minigame_effects(effects)
    }

    /// Apply rule-engine side effects in order.
    pub(super) fn apply_minigame_effects(&mut self, effects: Vec<mg::Effect>) -> Result<()> {
        let tick = self.simulation.state().tick;
        // A rule can change sides inside another bot's turn. Hooks and
        // subsequent decisions must see the new alliances immediately.
        if effects.iter().any(|effect| {
            matches!(
                effect,
                mg::Effect::Membership { .. }
                    | mg::Effect::TeamChanged { .. }
                    | mg::Effect::TeamsConfigured { .. }
            )
        }) {
            self.bots.invalidate_relations();
        }
        for effect in effects {
            self.observe_round_result(&effect);
            if let mg::Effect::Membership {
                player,
                game: Some(_),
                ..
            } = &effect
                && let Some(owner) = self.owner_of(*player)
                && self.is_bot(owner)
            {
                self.ensure_package_player_defaults(owner);
            }
            self.rule_minigame_effect(&effect);
            self.note_minigame_effect(&effect);
            match effect {
                mg::Effect::Spawn {
                    player, equipment, ..
                } => {
                    if let Some(owner) = self.owner_of(player) {
                        self.respawn(owner, equipment)?;
                    }
                }
                mg::Effect::Held { player } => {
                    if let Some(owner) = self.owner_of(player) {
                        self.clear_body(owner)?;
                        self.peers.get_mut(&owner).unwrap().combat.respawn_tick = tick;
                    }
                }
                mg::Effect::RestoreOwner { player, .. } => {
                    if let Some(owner) = self.owner_of(player) {
                        // Outside a minigame the body is a Standard Player
                        // (or the one an Add-On chose, as at respawn), and
                        // respawns at once.
                        self.drop_stale_body(owner);
                        let body = self
                            .kept_body(owner)
                            .unwrap_or_else(|| PlayerType::Standard.archetype());
                        let peer = self.peers.get_mut(&owner).unwrap();
                        peer.respawn_ms = None;
                        self.set_player_archetype(owner, body)?;
                        self.set_player_scale(owner, 1.0)?;
                        let max = self.max_health(owner);
                        self.peers.get_mut(&owner).unwrap().combat.health = max;
                        self.give_loadout(owner, None)?;
                    }
                }
                mg::Effect::ApplyEquipment {
                    player,
                    equipment,
                    changed_slots,
                    change_player_type,
                    cancel_building,
                    unmount_paint,
                } => {
                    if let Some(owner) = self.owner_of(player) {
                        // `MiniGameSO::updatePlayerDatablock` for live members.
                        // A body an Add-On chose outranks the game's player
                        // type, as it does at respawn.
                        if change_player_type
                            && self.is_alive(owner)
                            && self.kept_body(owner).is_none()
                        {
                            let archetype = self
                                .archetypes
                                .find(&equipment.player_type)
                                .unwrap_or_default();
                            self.set_player_archetype(owner, archetype)?;
                        }
                        if changed_slots.iter().any(|c| *c) {
                            self.give_loadout(owner, Some(&equipment))?;
                        }
                        // `updateEnableBuilding`/`updateEnablePainting`'s
                        // per-member cleanups, after the loadout: a stowed
                        // brick is not re-mounted by the game's tools.
                        if cancel_building {
                            self.cancel_building(owner)?;
                        }
                        if unmount_paint {
                            self.unmount_paint(owner)?;
                        }
                    }
                }
                mg::Effect::Death {
                    player, ready_at, ..
                } => {
                    if let Some(owner) = self.owner_of(player) {
                        let peer = self.peers.get_mut(&owner).unwrap();
                        // Rule-engine ticks advance with ours; convert to world ticks.
                        let delay = match peer.respawn_ms {
                            // A rule's own time for them (`setRespawnTime`).
                            Some(ms) => {
                                (u64::from(ms) * u64::from(bri_weapons::TICK_HZ)).div_ceil(1000)
                            }
                            None => ready_at.saturating_sub(self.minigames.tick()),
                        };
                        peer.combat.respawn_tick = tick + delay.max(MIN_RESPAWN_TICKS);
                    }
                }
                mg::Effect::RespawnDeadline {
                    player, ready_at, ..
                } => {
                    if let Some(owner) = self.owner_of(player) {
                        let delay = ready_at.saturating_sub(self.minigames.tick());
                        self.peers.get_mut(&owner).unwrap().combat.respawn_tick = tick + delay;
                    }
                }
                mg::Effect::Membership { player, game, .. } => {
                    let Some(owner) = self.owner_of(player) else {
                        continue;
                    };
                    let name = self.peers[&owner].name.clone();
                    let previous = self.last_membership.insert(owner, game);
                    // A rule's respawn time is for this player in that
                    // game (`setRespawnTime`): it ends as they leave it,
                    // whichever way, and a new game's rules set their own.
                    if previous.flatten() != game
                        && let Some(peer) = self.peers.get_mut(&owner)
                    {
                        peer.respawn_ms = None;
                    }
                    // A bot the rules add comes and goes unannounced
                    // (Slayer's `addMember` greets only connections).
                    let quiet_in = |session: &Self, game: GameId| {
                        session.bots.rules_package(owner).is_some()
                            || session.bots.is_bot(owner) && !session.announces_bots(Some(game))
                    };
                    if let Some(Some(old)) = previous
                        && !quiet_in(self, old)
                        && Some(old) != game
                        && self.minigames.game(old).is_ok()
                    {
                        self.chat_game(
                            Some(old),
                            Some(owner),
                            format!("{}{name} left the mini-game.", color_code(1)),
                        );
                    }
                    if let Some(new) = game.filter(|g| !quiet_in(self, *g)) {
                        self.chat_game(
                            Some(new),
                            Some(owner),
                            format!("{}{name} joined the mini-game.", color_code(1)),
                        );
                    }
                }
                mg::Effect::Invitation { player, game } => {
                    if let (Some(owner), Some(game)) = (self.owner_of(player), game)
                        && let Ok(g) = self.minigames.game(game)
                    {
                        let owner_name = self
                            .peers
                            .get(&g.owner.0)
                            .map(|p| p.name.clone())
                            .unwrap_or_default();
                        let title = g.settings.title.clone();
                        self.notify(
                            owner,
                            Notice::Invite {
                                game: game.0,
                                owner_name,
                                title,
                            },
                        );
                    }
                }
                mg::Effect::Ended { game } => {
                    let members: Vec<_> = self
                        .last_membership
                        .iter()
                        .filter(|(_, g)| **g == Some(game))
                        .map(|(o, _)| *o)
                        .collect();
                    for owner in members {
                        self.notify(
                            owner,
                            Notice::Chat(format!("{}The mini-game ended.", color_code(5))),
                        );
                        self.last_membership.insert(owner, None);
                        if let Some(peer) = self.peers.get_mut(&owner) {
                            peer.respawn_ms = None;
                        }
                    }
                }
                mg::Effect::Message {
                    recipients,
                    kind,
                    text,
                } => {
                    for player in recipients {
                        if let Some(owner) = self.owner_of(player) {
                            let notice = match kind {
                                mg::MessageKind::Chat => Notice::Chat(text.clone()),
                                mg::MessageKind::Center { seconds } => Notice::Center {
                                    text: text.clone(),
                                    seconds: f32::from(seconds),
                                },
                                mg::MessageKind::Bottom { seconds } => Notice::Bottom {
                                    text: text.clone(),
                                    seconds: f32::from(seconds),
                                    hide_bar: false,
                                },
                            };
                            self.notify(owner, notice);
                        }
                    }
                }
                // `MiniGameSO::Reset`: `spawnVehicle(0)` on the owners'
                // vehicle bricks and `Item.fadeIn(0)` on their item bricks.
                mg::Effect::ResetBricks {
                    owners,
                    respawn_vehicles,
                    reveal_items,
                } => {
                    let bricks: Vec<(BrickId, bool)> = self
                        .simulation
                        .state()
                        .bricks
                        .iter()
                        .filter(|(_, b)| owners.contains(&mg::AccountId(b.owner)))
                        .map(|(id, b)| {
                            (
                                *id,
                                b.vehicle.is_some() || self.brick_spawn_kind(b).is_some(),
                            )
                        })
                        .collect();
                    for (brick, vehicle) in bricks {
                        // A blocked respawn must not abort the reset.
                        if respawn_vehicles
                            && vehicle
                            && let Err(error) = self.respawn_vehicle_brick(brick)
                        {
                            if self.notices.len() == 64 {
                                self.notices.pop_front();
                            }
                            self.notices
                                .push_back(format!("Reset vehicle {brick}: {error:#}"));
                        }
                        if reveal_items && let Some(item) = self.item_spawners.items.get_mut(&brick)
                        {
                            item.available_at = tick;
                        }
                    }
                }
                // Joining, leaving or resetting a minigame off LAN:
                // `ClearEventSchedules` and `resetVehicles` for the client.
                mg::Effect::Cleanup {
                    owner,
                    clear_event_schedules,
                    reset_owned_vehicles,
                    clear_spawned_objects,
                } => {
                    if clear_event_schedules {
                        self.cancel_owner_events(owner.0);
                    }
                    if clear_spawned_objects {
                        self.clear_event_projectiles(owner.0);
                    }
                    if reset_owned_vehicles {
                        self.reset_owned_vehicles(owner.0);
                    }
                }
                mg::Effect::EjectVehicles { brick_owner } => {
                    self.eject_unwelcome_riders(brick_owner.0);
                }
                mg::Effect::Created { .. }
                | mg::Effect::Configured { .. }
                | mg::Effect::Score { .. }
                | mg::Effect::TeamScore { .. }
                | mg::Effect::Reset { .. }
                | mg::Effect::TeamsConfigured { .. }
                | mg::Effect::AddOnSettings { .. }
                | mg::Effect::RoundEnded { .. }
                | mg::Effect::TeamChanged { .. } => {}
                // `updatePlayerBalls`: members with empty hands get the ball.
                mg::Effect::StartBall { player, image, .. } => {
                    if let Some(owner) = self.owner_of(player)
                        && self.is_alive(owner)
                    {
                        self.weapons.start_ball(ActorId(owner), &image)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Install the minigame loadout, or the default building tools outside.
    fn give_loadout(&mut self, owner: OwnerId, equipment: Option<&mg::Equipment>) -> Result<()> {
        let slots: Vec<Option<String>> = match equipment {
            Some(e) => e.tools.to_vec(),
            None => self.spawn_loadout.slots.clone(),
        };
        let slots: Vec<_> = slots
            .into_iter()
            .map(|s| s.filter(|id| self.weapons.contains_item(id)))
            .collect();
        self.weapons.set_inventory(ActorId(owner), &slots)?;
        if let Some(ball) = equipment.and_then(|e| e.start_ball.as_deref())
            && self.is_alive(owner)
        {
            self.weapons.start_ball(ActorId(owner), ball)?;
        } else if self.brick_equipped(owner) && self.is_alive(owner) {
            // A new loadout empties the hands, but the client keeps its brick
            // selected (through death too).
            self.hold_brick(owner)?;
        }
        if let Some(peer) = self.peers.get_mut(&owner) {
            peer.inspection = None;
        }
        self.package_loadout(owner);
        Ok(())
    }

    /// `GameConnection::spawnPlayer`: pick a spawn, heal, equip and relocate.
    fn respawn(&mut self, owner: OwnerId, equipment: Option<mg::Equipment>) -> Result<()> {
        let tick = self.simulation.state().tick;
        // A new body is on no mount, carries nobody and wears nothing.
        self.dismount_player(owner, true);
        self.weapons.clear_worn(ActorId(owner));
        self.release_riders(owner);
        // Their vehicle ride, too: a reset respawns them out of their seat
        // with no Dismounted intent to clear it.
        self.clear_vehicle_ride(owner);
        let (feet, yaw) = self.pick_spawn(owner);
        self.drop_stale_body(owner);
        let kept = self.kept_body(owner);
        {
            let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
            // The corpse is this same player: an early respawn removes it now.
            if !peer.combat.alive && !peer.combat.corpse_cleared {
                let corpse = Vec3::from(peer.player.state().feet);
                let _ =
                    self.weapons
                        .spawn(DEATH_PROJECTILE, ActorId(owner), corpse, Vec3::ZERO, 1.0);
            }
            peer.player
                .teleport(&mut self.simulation.physics, feet, yaw)?;
            // A new body: the minigame's player type, unscaled, full energy.
            let archetype = kept.unwrap_or_else(|| {
                equipment
                    .as_ref()
                    .and_then(|e| self.archetypes.find(&e.player_type))
                    .unwrap_or_default()
            });
            let kind = self.archetypes.resolve(archetype);
            peer.player.set_archetype(
                &mut self.simulation.physics,
                archetype,
                kind.movement.clone(),
                1.0,
            )?;
            // A spot the body does not fit moves to the nearest that it does
            // (a body with no `unstick` keeps it, as v20 does).
            match peer.player.spot_near(&self.simulation.physics, feet) {
                Placement::Moved { to, blocker } => {
                    report_relocation(owner, feet, Some(to), blocker);
                    peer.player
                        .teleport(&mut self.simulation.physics, to, yaw)?;
                }
                Placement::Stuck { blocker } => report_relocation(owner, feet, None, blocker),
                Placement::Clear(_) => {}
            }
            peer.player.refill_energy();
            peer.overlays = None;
            peer.stance = None;
            peer.combat.speed_rule = 1.0;
            peer.combat.speed_mods.clear();
            peer.combat.gun_slow = None;
            peer.player.set_speed_scale(1.0)?;
            peer.player.set_walking(false);
            peer.player.set_held_crouch(false);
            peer.player.set_can_jump(true);
            peer.player.set_solid(&mut self.simulation.physics, true);
            peer.player.set_corpse(&mut self.simulation.physics, false);
            peer.combat.health = kind.max_health;
            peer.combat.alive = true;
            peer.combat.body += 1;
            peer.combat.spawn_tick = tick;
            peer.look_limits = None;
            peer.combat.shot_once = false;
            peer.combat.last_direct = None;
            // `lastVoiceTime` and `voiceCount` were on the old `Player`.
            peer.combat.voice = None;
            peer.combat.voice_count = 0;
            // A new life starts with full magazines and starting reserves.
            let _ = self.weapons.reset_ammo(ActorId(owner));
            let _ = self.weapons.respawned(ActorId(owner));
            peer.combat.corpse_cleared = false;
            peer.combat.held = false;
            // `serverCmdLight` mounts its fxLight on the player object, which
            // stays with the corpse: a new body starts dark.
            peer.combat.light = false;
            // Schedules on the old `Player` object went with it.
            peer.thread_timers.clear();
            // The new body wears the client's own colours (`ApplyBodyColors`).
            peer.temp_color = None;
            peer.temp_look = None;
            peer.discard_inputs();
            // `spawnPlayer` hands control back to the new body.
            peer.control = super::ControlObject::Player;
        }
        // A forced respawn can replace a live body without a dead bot tick.
        self.reset_bot_life(owner);
        self.reset_bot_facing(owner);
        // Skiing belongs to the old Player object: a new body starts off skis.
        let _ = self.weapons.cancel_skis(ActorId(owner));
        self.new_animation_life(owner)?;
        self.give_loadout(owner, equipment.as_ref())?;
        self.package_spawn(owner);
        self.fire_bot_spawn(owner);
        // `GameConnection::spawnPlayer`: a spawnProjectile at the hack position.
        // A bot Add-On rules placed re-enters without that presentation, as
        // it joined (its own script plays its poof).
        if self.bots.rules_package(owner).is_none() {
            let center = feet + Vec3::Y * self.peers[&owner].player.tuning().stand_height * 0.5;
            let _ = self
                .weapons
                .spawn(SPAWN_PROJECTILE, ActorId(owner), center, Vec3::ZERO, 1.0);
        }
        Ok(())
    }

    /// `GameConnection::spawnPlayer` on joining: the same spawn choice as a
    /// respawn and the same spawn effect. The host's map drop point stands
    /// when nothing better applies.
    /// A game mode's mini-game takes every player in as they join, and
    /// failing that the default game.
    pub(super) fn join_server_game(&mut self, owner: OwnerId) -> Result<()> {
        if self.bots.is_bot(owner) {
            // Bots follow their spawn brick owner's mini-game.
            return Ok(());
        }
        let player = self
            .peers
            .get(&owner)
            .context("Unknown connection")?
            .combat
            .player;
        if self
            .minigames
            .player(player)
            .is_ok_and(|p| p.game.is_none())
            && let Some(game) = self.retained_connection_game(owner)
        {
            let effects = self
                .minigames
                .host_place(player, Some(game))
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            return self.apply_minigame_effects(effects);
        }
        let Some(game) = self.minigames.server_game() else {
            // Players in no game join the default one (Slayer's Default
            // Minigame) as they first spawn.
            let effects = self
                .minigames
                .join_default(player)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            return self.apply_minigame_effects(effects);
        };
        let effects = self
            .minigames
            .host_place(player, Some(game))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        self.apply_minigame_effects(effects)
    }
    /// `rules_placed`: a bot Add-On rules placed — it enters without the
    /// player-join spawn poof (its own script plays one where it wants).
    pub(super) fn enter_world(&mut self, owner: OwnerId, rules_placed: bool) -> Result<()> {
        let choice = self.spawn_choice(owner);
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        let mut feet = Vec3::from(peer.player.state().feet);
        if let Some((at, yaw)) = choice {
            peer.player
                .teleport(&mut self.simulation.physics, at, yaw)?;
            feet = at;
            match peer.player.spot_near(&self.simulation.physics, at) {
                Placement::Moved { to, blocker } => {
                    report_relocation(owner, at, Some(to), blocker);
                    peer.player
                        .teleport(&mut self.simulation.physics, to, yaw)?;
                    feet = to;
                }
                Placement::Stuck { blocker } => report_relocation(owner, at, None, blocker),
                Placement::Clear(_) => {}
            }
        }
        if !rules_placed {
            let center = feet + Vec3::Y * self.peers[&owner].player.tuning().stand_height * 0.5;
            let _ = self
                .weapons
                .spawn(SPAWN_PROJECTILE, ActorId(owner), center, Vec3::ZERO, 1.0);
        }
        // Joining starts with the default tools: Add-Ons hand out theirs.
        self.package_loadout(owner);
        self.package_spawn(owner);
        Ok(())
    }

    /// Minigame spawn bricks per `MiniGameSO::pickSpawnPoint`, then the
    /// player's own spawn bricks outside minigames, then the map drop points.
    fn pick_spawn(&mut self, owner: OwnerId) -> (Vec3, f32) {
        // A minigame's start/reset wave pre-assigns each member a distinct
        // brick; consume it here so every member lands on their own brick.
        if let Some(brick) = self.spawn_wave_assignments.remove(&owner)
            && let Some(point) = self.brick_spawn_point(brick)
        {
            return point;
        }
        if let Some(choice) = self.spawn_choice(owner) {
            return choice;
        }
        self.map_spawn(owner)
    }

    /// One of the map's own drop points (`pickSpawnPoint()`), ignoring
    /// spawn bricks. v21 redraws until a player-sized box clears at the
    /// spot it drew; BRI's candidates were ground-snapped and statically
    /// clear when the map loaded, so the runtime retry only avoids living
    /// players: draw a start, walk forward for the first spot nobody
    /// stands on, and when every spot is taken v21's loop ends wherever
    /// it last looked — the drawn point itself.
    pub(super) fn map_spawn(&mut self, owner: OwnerId) -> (Vec3, f32) {
        let word = self.next_spawn_word();
        let points = &self.spawn_points;
        if points.is_empty() {
            return (Vec3::new(0.0, 1.0, 0.0), 0.0);
        }
        let start = (word % points.len() as u64) as usize;
        let index = first_open_spawn(points.len(), word, |i| {
            self.drop_point_blocked(owner, points[i])
        })
        .unwrap_or(start);
        (points[index], 0.0)
    }

    fn next_spawn_word(&mut self) -> u64 {
        self.spawn_seed = self
            .spawn_seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.spawn_seed
    }

    /// At a minigame's start or reset, assign each member a distinct spawn brick
    /// from a shuffled list. When there aren't enough bricks for everyone the
    /// list is re-shuffled and cycled, so later members get a different random
    /// brick rather than the same one every time. Assignments are consumed once
    /// by `pick_spawn`; normal respawns never consult them.
    fn assign_wave_spawns(&mut self, game: mg::GameId) {
        let members: Vec<mg::PlayerId> = match self.minigames.game(game) {
            Ok(g) => g.members.iter().copied().collect(),
            Err(_) => return,
        };
        if members.is_empty() {
            return;
        }
        let reference = members[0];
        let peer_owner = match self
            .peers
            .iter()
            .find(|(_, p)| p.combat.player == reference)
            .map(|(&o, _)| o)
        {
            Some(o) => o,
            None => return,
        };
        let in_game = self
            .peers
            .get(&peer_owner)
            .and_then(|peer| self.minigames.player(peer.combat.player).ok())
            .map(|p| p.game.is_some())
            .unwrap_or(false);
        let spawn_bricks = self.spawn_bricks();
        let eligible: Vec<BrickId> = if in_game {
            let peer = self.peers.get(&peer_owner).unwrap();
            let points: Vec<_> = spawn_bricks
                .iter()
                .map(|(id, owner)| mg::SpawnPoint {
                    id: *id,
                    owner: mg::AccountId(*owner),
                })
                .collect();
            self.minigames
                .eligible_spawn_bricks(peer.combat.player, &points)
                .ok()
                .unwrap_or_default()
        } else {
            spawn_bricks
                .iter()
                .filter(|(_, o)| *o == peer_owner)
                .map(|(id, _)| *id)
                .collect()
        };
        if eligible.is_empty() {
            return;
        }
        // Fisher-Yates shuffle with the engine's LCG.
        let mut bricks = eligible;
        let mut i = bricks.len();
        while i > 1 {
            i -= 1;
            let j = (self.next_spawn_word() % (i + 1) as u64) as usize;
            bricks.swap(i, j);
        }
        // Assign each member a distinct brick, cycling when the list is short.
        for (i, &member) in members.iter().enumerate() {
            if let Some(owner) = self.owner_of(member) {
                self.spawn_wave_assignments
                    .insert(owner, bricks[i % bricks.len()]);
            }
        }
    }

    /// Where this player should appear, if anywhere more specific than a map
    /// drop point: a bot's home, a checkpoint, or a spawn brick.
    fn spawn_choice(&mut self, owner: OwnerId) -> Option<(Vec3, f32)> {
        if let Some(choice) = self.bot_spawn_choice(owner) {
            return Some(choice);
        }
        if let Some(checkpoint) = self.checkpoint_spawn(owner) {
            return Some(checkpoint);
        }
        // An Add-On's rules (Slayer's team spawns) choose before the
        // engine's spawn bricks.
        if let Some(chosen) = self.package_pick_spawn(owner) {
            return Some(chosen);
        }
        let spawn_bricks = self.spawn_bricks();
        let word = self.next_spawn_word();
        let chosen = self.peers.get(&owner).and_then(|peer| {
            let eligible: Vec<BrickId> = if self
                .minigames
                .player(peer.combat.player)
                .ok()?
                .game
                .is_some()
            {
                let points: Vec<_> = spawn_bricks
                    .iter()
                    .map(|(id, owner)| mg::SpawnPoint {
                        id: *id,
                        owner: mg::AccountId(*owner),
                    })
                    .collect();
                self.minigames
                    .eligible_spawn_bricks(peer.combat.player, &points)
                    .ok()
                    .unwrap_or_default()
            } else {
                spawn_bricks
                    .iter()
                    .filter(|(_, o)| *o == owner)
                    .map(|(id, _)| *id)
                    .collect()
            };
            if eligible.is_empty() {
                return None;
            }
            // v21's `SimGroup::getBrickSpawnPoint` draws a start index,
            // walks forward and takes the first brick no player stands or
            // lies dead on; a plain random draw put respawning players on
            // top of each other. When every eligible brick is taken, v21
            // keeps the last one it looked at.
            let start = (word % eligible.len() as u64) as usize;
            let index = first_open_spawn(eligible.len(), word, |i| {
                self.spawn_brick_blocked(owner, eligible[i])
            })
            .unwrap_or((start + eligible.len() - 1) % eligible.len());
            Some(eligible[index])
        });
        let id = chosen?;
        let point = self.brick_spawn_point(id)?;
        Some(point)
    }

    /// Whether a brick counts as taken for the spawn scan. v21's
    /// `fxDTSBrick::isBlocked` searched `PlayerObjectType` around the
    /// brick and measured each hit against
    /// `(boundingBox[0] / 8) * 0.75` — three quarters of the player's
    /// half-width, 0.47 world units for the standard 1.25-wide body,
    /// vertical zeroed as its box search is only a broad phase. That
    /// radius is narrower than the body standing on the brick, so two
    /// players side by side on one brick could each sit outside it and
    /// the next scan read the brick as free — the shared spawn a
    /// Speedkart playtest hit. BRI keeps v21's structure and decides
    /// taken with the body's own footprint instead: the brick's world
    /// box grown horizontally by the peer's half-width, so a brick any
    /// part of a peer's body leans on is skipped. The mask has no alive
    /// filter — a dead player's object keeps `PlayerObjectType` until
    /// `RemoveBody` times it out, and BRI's corpse lies the same five
    /// seconds, until `corpse_cleared` — so a corpse takes the brick as
    /// a living peer does. The respawning player is v20's old `Player`
    /// object, which v21 deletes before it picks the point, so they
    /// never block their own scan.
    fn spawn_brick_blocked(&self, owner: OwnerId, id: BrickId) -> bool {
        let Some((low, high)) = self.simulation.brick_box(id) else {
            return false;
        };
        self.peers.iter().any(|(other, peer)| {
            *other != owner && (peer.combat.alive || !peer.combat.corpse_cleared) && {
                let feet = Vec3::from(peer.player.state().feet);
                let reach = peer.player.tuning().width * 0.5;
                feet.x >= low.x - reach
                    && feet.x <= high.x + reach
                    && feet.z >= low.z - reach
                    && feet.z <= high.z + reach
            }
        })
    }

    /// v21's `pickSpawnPoint` retry test (`containerBoxClear`): the
    /// player-sized box v21 clears — half extents 0.6, 0.6, 1.3 at 1.6
    /// above the spot, Z-up there and Y-up here — must not intersect a
    /// player. The mask there is the same `PlayerObjectType`, so a corpse
    /// that still lies blocks the spot too, as on a spawn brick. v21's
    /// mask also clears static geometry, which BRI's load-time candidate
    /// pass already did; only players and corpses move or lie at runtime.
    fn drop_point_blocked(&self, owner: OwnerId, point: Vec3) -> bool {
        let center = point + Vec3::Y * 1.6;
        self.peers.iter().any(|(other, peer)| {
            *other != owner && (peer.combat.alive || !peer.combat.corpse_cleared) && {
                let tuning = peer.player.tuning();
                let feet = Vec3::from(peer.player.state().feet);
                let body = feet + Vec3::Y * tuning.stand_height * 0.5;
                (feet.x - center.x).abs() < 0.6 + tuning.width * 0.5
                    && (body.y - center.y).abs() < 1.3 + tuning.stand_height * 0.5
                    && (feet.z - center.z).abs() < 0.6 + tuning.width * 0.5
            }
        })
    }

    /// `fxDTSBrick::getSpawnPoint`: feet [`SPAWN_DROP`] below the brick's
    /// centre (on a spawn brick's pad), or [`SPAWN_LIFT`] above the first
    /// map, terrain or other brick a ray meets going down [`SPAWN_RAY`] from
    /// [`SPAWN_RAY`] above that point.
    pub(super) fn brick_spawn_point(&self, id: BrickId) -> Option<(Vec3, f32)> {
        let brick = self.simulation.state().bricks.get(&id)?;
        let yaw = -f32::from(brick.quarter_turns) * std::f32::consts::FRAC_PI_2;
        let base = Vec3::from(brick.position) - Vec3::Y * SPAWN_DROP;
        let start = base + Vec3::Y * SPAWN_RAY;
        let simulation = &self.simulation;
        let terrain = simulation
            .terrain_ray(start, Vec3::NEG_Y, SPAWN_RAY)
            .map(|(distance, _)| distance);
        let map = {
            use rapier3d::prelude::*;
            let interior =
                |h: ColliderHandle, _: &Collider| simulation.map_collider_index(h).is_some();
            simulation
                .physics
                .query_pipeline_with_filter(
                    QueryFilter::default()
                        .exclude_sensors()
                        .predicate(&interior),
                )
                .cast_ray(
                    &Ray::new(Vector::from_array(start.to_array()), Vector::NEG_Y),
                    SPAWN_RAY,
                    true,
                )
                .map(|(_, distance)| distance)
        };
        let other = simulation
            .brick_ray(start, Vec3::NEG_Y, SPAWN_RAY, |other, _, _| other != id)
            .ok()
            .flatten()
            .map(|hit| hit.distance);
        let feet = match [terrain, map, other]
            .into_iter()
            .flatten()
            .min_by(f32::total_cmp)
        {
            Some(distance) => start + Vec3::NEG_Y * distance + Vec3::Y * SPAWN_LIFT,
            None => base,
        };
        // Never inside the spawn brick's own collision: v20's spawn pad is
        // thin enough for Torque to lift a player out of, but a spawn plate
        // (Slayer's team spawns) would hold feet inside it.
        let own = simulation
            .brick_ray(start, Vec3::NEG_Y, SPAWN_RAY, |other, _, _| other == id)
            .ok()
            .flatten()
            .map(|hit| hit.position.y);
        let feet = Vec3::new(feet.x, own.map_or(feet.y, |top| feet.y.max(top)), feet.z);
        Some((feet, yaw))
    }

    /// Every spawn point brick (the base Spawn Point and bricks inheriting
    /// it) with its owner, from the definition index.
    pub(super) fn spawn_bricks(&self) -> Vec<(BrickId, u64)> {
        let world = self.simulation.state();
        let mut out: Vec<_> = self
            .simulation
            .definitions
            .entries
            .iter()
            .filter(|(_, d)| d.special == crate::definitions::Special::SpawnPoint)
            .flat_map(|(id, _)| self.simulation.bricks_of(id))
            .filter_map(|id| world.bricks.get(&id).map(|b| (id, b.owner)))
            .collect();
        out.sort_unstable();
        out
    }
    /// Per tick: rule clock, corpse timeouts and falling damage.
    pub(super) fn step_combat(&mut self, impacts: Vec<(OwnerId, Vec3)>) -> Result<()> {
        let effects = self
            .minigames
            .step()
            .map_err(|e| anyhow::anyhow!("Minigame clock: {e}"))?;
        self.apply_minigame_effects(effects)?;
        let tick = self.simulation.state().tick;
        let mut bodies = Vec::new();
        for (&owner, peer) in self.peers.iter_mut() {
            let look = &self.archetypes.resolve(peer.player.state().archetype).look;
            if !peer.combat.alive
                && !peer.combat.corpse_cleared
                && tick.saturating_sub(peer.combat.died_tick) >= corpse_ticks(look)
            {
                peer.player.set_solid(&mut self.simulation.physics, false);
                peer.combat.corpse_cleared = true;
                // A body that fades away leaves no puff.
                if look.corpse_fade == 0.0 {
                    bodies.push((ActorId(owner), Vec3::from(peer.player.state().feet)));
                }
            }
        }
        // `Player::RemoveBody`: a deathProjectile where the corpse lay.
        for (actor, feet) in bodies {
            let _ = self
                .weapons
                .spawn(DEATH_PROJECTILE, actor, feet, Vec3::ZERO, 1.0);
        }
        for (owner, impact) in impacts {
            if let Some(amount) = self.fall_damage(owner, impact) {
                let kind = if impact.normalize_or_zero().dot(Vec3::NEG_Y) > 0.5 {
                    DamageKind::Fall
                } else {
                    DamageKind::Impact
                };
                self.weapons
                    .guard_fall_clang(ActorId(owner), impact.normalize_or_zero());
                self.damage_player(owner, amount, kind, None)?;
            }
        }
        self.step_lava()
    }

    /// v21's lava (`Armor::onEnterLiquid` with `waterType` 8): a body
    /// takes [`LAVA_DAMAGE`] on going in, then again every
    /// [`LAVA_PERIOD_MS`] it stays.
    fn step_lava(&mut self) -> Result<()> {
        use bri_content::environment_pack::{LAVA, LAVA_DAMAGE, LAVA_PERIOD_MS};
        let tick = self.simulation.state().tick;
        let period = (u64::from(LAVA_PERIOD_MS) * u64::from(bri_weapons::TICK_HZ)).div_ceil(1000);
        let mut burned = Vec::new();
        for (&owner, peer) in self.peers.iter_mut() {
            let state = peer.player.state();
            let height = crate::water::body_height(state, peer.player.tuning()) * state.scale;
            let in_lava = peer.combat.alive
                && self
                    .simulation
                    .liquid_at(state.feet, height)
                    .is_some_and(|(water, _)| water.liquid_type == LAVA);
            if !in_lava {
                peer.combat.lava = None;
            } else if peer.combat.lava.is_none_or(|due| tick >= due) {
                peer.combat.lava = Some(tick + period);
                burned.push(owner);
            }
        }
        for owner in burned {
            self.damage_player(owner, LAVA_DAMAGE, DamageKind::Lava, None)?;
        }
        Ok(())
    }

    /// The health `owner` would lose striking the ground or a wall at
    /// `impact` (its velocity as it struck), as `step_combat` takes it: 0
    /// when the blow is too soft, they hold the admin wand, or the game's
    /// falling damage is off. Changes nothing, so a bot can ask where a
    /// shove would land someone. Not stable until the modding API freeze.
    pub fn fall_harm(&self, owner: OwnerId, impact: Vec3) -> f32 {
        self.fall_damage(owner, impact).unwrap_or(0.0)
    }

    /// The one fall formula ([`Self::fall_harm`]): None when the blow does
    /// not hurt at all.
    fn fall_damage(&self, owner: OwnerId, impact: Vec3) -> Option<f32> {
        let peer = self.peers.get(&owner)?;
        // A body with its own falling law (`movement.fall`): only the speed
        // downward counts, and nothing below the threshold hurts.
        let law = peer.player.tuning().fall;
        let speed = law.map_or_else(|| impact.length(), |_| -impact.y);
        // The engine raises `onImpact` past the datablock's
        // `minImpactSpeed` (the Horse's is 250), and `Armor::onImpact`
        // also wants `minImpactSpeed` times the player's height scale.
        let state = peer.player.state();
        let min = PlayerType::from_archetype(state.archetype)
            .unwrap_or_default()
            .min_impact_speed();
        if law.is_none() && (speed <= min || speed < min * state.scale) {
            return None;
        }
        if law.is_some_and(|l| speed <= l.threshold * state.scale) {
            return None;
        }
        // `Armor::onImpact` never hurts a player holding the admin wand.
        if self.holds_admin_tool(owner) {
            return None;
        }
        // `Armor::onImpact`: a mini-game's own Falling Damage rule, or
        // outside mini-games the host's `$Pref::Server::FallingDamage`
        // (Advanced Config; on in v20's server/defaults.cs).
        let outside = self.admin.settings.falling_damage;
        let allowed = self
            .minigames
            .target_for_player(peer.combat.player)
            .map(|target| {
                match self.minigames.can_damage(
                    DamageSource::Environment(EnvironmentDamage::Falling),
                    target,
                ) {
                    Decision::Allow => true,
                    Decision::OutsideMinigames => outside,
                    _ => false,
                }
            })
            .unwrap_or(false);
        if !allowed {
            return None;
        }
        // A guard faced the way they fell takes some of it.
        let amount = match law {
            Some(l) => l.harm(speed, state.scale)?,
            None => speed * SPEED_DAMAGE_SCALE,
        };
        Some(
            self.weapons
                .guard_fall_share(ActorId(owner), impact.normalize_or_zero())
                .map_or(amount, |share| amount * share),
        )
    }

    /// Weapon knockback: `Player::AddVelocity(impulse / mass)`.
    /// A player's speeds: an Add-On's scale times any gun's slowdown.
    pub(super) fn apply_speed(&mut self, target: OwnerId) -> Result<()> {
        if let Some(peer) = self.peers.get_mut(&target) {
            let slow = peer.combat.gun_slow.map_or(1.0, |(m, _)| m);
            let named: f32 = peer.combat.speed_mods.values().product();
            peer.player.set_speed_scale(
                (peer.combat.speed_rule * named * slow * peer.combat.image_speed)
                    .min(bri_package_runtime::ops::MAX_SPEED_SCALE),
            )?;
        }
        Ok(())
    }
    /// A bullet slows the player it hit ([`bri_weapons::Slow`]): their velocity
    /// divided, their speeds lowered until a moment after the last shot.
    pub(super) fn slow_player(&mut self, target: OwnerId, slow: bri_weapons::Slow) -> Result<()> {
        let tick = self.simulation.state().tick;
        let Some(peer) = self.peers.get_mut(&target).filter(|p| p.combat.alive) else {
            return Ok(());
        };
        let velocity = Vec3::from(peer.player.state().velocity);
        peer.player.push(-velocity * (1.0 - 1.0 / slow.divisor));
        let kept = slow.after_hit(peer.combat.gun_slow.map(|(m, _)| m));
        peer.combat.gun_slow = Some((kept, tick + bri_weapons::Slow::TICKS));
        self.apply_speed(target)
    }
    /// Gun slowdowns whose time is up end.
    pub(super) fn end_gun_slows(&mut self) -> Result<()> {
        let tick = self.simulation.state().tick;
        let ended: Vec<OwnerId> = self
            .peers
            .iter_mut()
            .filter(|(_, p)| p.combat.gun_slow.is_some_and(|(_, until)| tick >= until))
            .map(|(owner, p)| {
                p.combat.gun_slow = None;
                *owner
            })
            .collect();
        for owner in ended {
            self.apply_speed(owner)?;
        }
        Ok(())
    }
    pub(super) fn push_player(&mut self, target: OwnerId, impulse: Vec3) {
        // A corpse is pushed too: a blast that kills throws the body (the
        // package `explode` shoves its victims the same way, dead or
        // alive), and Add-On ragdolls read the corpse's recorded velocity
        // to send every limb flying with it.
        if let Some(peer) = self.peers.get_mut(&target) {
            peer.player.push(impulse / PLAYER_MASS);
        }
    }
    pub(super) fn note_shot(&mut self, owner: OwnerId) {
        let tick = self.simulation.state().tick;
        if let Some(peer) = self.peers.get_mut(&owner) {
            peer.combat.shot_once = true;
            peer.combat.fired_tick = Some(tick);
        }
    }
    /// `addHealth` / `setHealth` event outputs.
    pub(super) fn change_health(
        &mut self,
        owner: OwnerId,
        change: bri_events::semantics::HealthChange,
    ) -> Result<()> {
        use bri_events::semantics::HealthChange;
        match change {
            HealthChange::Unchanged => Ok(()),
            HealthChange::SetDamage(damage) => {
                let max = self.max_health(owner);
                if let Some(peer) = self.peers.get_mut(&owner) {
                    peer.combat.health = (max - damage).clamp(0.0, max);
                }
                Ok(())
            }
            HealthChange::Damage(amount) => {
                self.damage_player(owner, amount, DamageKind::Event, None)
            }
        }
    }
    /// The player's archetype's `maxDamage`.
    pub(super) fn max_health(&self, owner: OwnerId) -> f32 {
        self.peers.get(&owner).map_or(MAX_HEALTH, |p| {
            self.archetypes
                .resolve(p.player.state().archetype)
                .max_health
        })
    }
    /// The archetype table clients predict with.
    pub fn archetypes(&self) -> &crate::archetype::Archetypes {
        &self.archetypes
    }
    /// `Player::setDataBlock`: the one transition into another body, which
    /// every way of changing body takes (`choose_body`, respawns, laid-on
    /// bodies, the ball shot). It keeps the player's scale, place, motion
    /// and the share of health they had; a new movement controller starts
    /// afresh (the motor). A body that cannot ride leaves its seat safely;
    /// one that can stays seated and gets out later with room for the body
    /// it is now. A body that uses no items puts its tool away, still
    /// carried. Riders on this body move to its seats or get off.
    pub(super) fn set_player_archetype(
        &mut self,
        owner: OwnerId,
        archetype: crate::archetype::ArchetypeId,
    ) -> Result<()> {
        let previous_body = self.peers.get(&owner).map(|p| {
            self.archetypes
                .resolve(p.player.state().archetype)
                .look
                .clone()
        });
        let old = self.max_health(owner);
        let kind = self.archetypes.resolve(archetype);
        let (movement, max, can_ride, uses_items) = (
            kind.movement.clone(),
            kind.max_health,
            kind.can_ride,
            kind.uses_items,
        );
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        let scale = peer.player.state().scale;
        peer.player
            .set_archetype(&mut self.simulation.physics, archetype, movement, scale)?;
        // Neither a free heal nor a death: the same share of a new maximum.
        if peer.combat.alive {
            let share = (peer.combat.health / old).clamp(0.0, 1.0);
            peer.combat.health = share * max;
        }
        let body = {
            let tuning = peer.player.tuning();
            [tuning.width, tuning.stand_height]
        };
        if let Some(world) = &mut self.vehicles.world {
            world.resize_occupant(bri_vehicles::OccupantId(owner), body);
        }
        if !can_ride {
            self.eject(owner);
        }
        self.reseat_riders(owner);
        if !uses_items
            && self
                .weapons
                .actor(ActorId(owner))
                .is_some_and(|a| a.selected.is_some())
        {
            self.weapons.equip(ActorId(owner), None)?;
        }
        // `Armor::onNewDataBlock` swaps a held brick for the new datablock's.
        if self.holds_brick(owner) {
            self.hold_brick(owner)?;
        }
        if previous_body.as_ref()
            != self
                .peers
                .get(&owner)
                .map(|p| &self.archetypes.resolve(p.player.state().archetype).look)
        {
            self.new_animation_body(owner)?;
        }
        Ok(())
    }
    /// `Player::setPlayerScale`: `setScale` on all three axes.
    pub(super) fn set_player_scale(&mut self, owner: OwnerId, scale: f32) -> Result<()> {
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        let archetype = peer.player.state().archetype;
        let movement = self.archetypes.resolve(archetype).movement.clone();
        peer.player
            .set_archetype(&mut self.simulation.physics, archetype, movement, scale)
    }
    pub fn is_alive(&self, owner: OwnerId) -> bool {
        self.peers.get(&owner).is_some_and(|p| p.combat.alive)
    }
}

/// v21's spawn scans (`SimGroup::getBrickSpawnPoint` and the retry in
/// `pickSpawnPoint`) draw a start index, then walk forward wrapping around
/// for the first candidate no player stands or lies dead on. `None` when
/// every candidate is taken; each caller falls back the way v21 does.
fn first_open_spawn(count: usize, word: u64, blocked: impl Fn(usize) -> bool) -> Option<usize> {
    let start = (word % count as u64) as usize;
    (0..count)
        .map(|step| (start + step) % count)
        .find(|&index| !blocked(index))
}

/// A spawn spot the body did not fit, said where it is logged: the spot,
/// what overlaps it and how far the body was moved, or that nothing near
/// was free and it stays (a relocation is never silent).
fn report_relocation(owner: OwnerId, spawn: Vec3, moved: Option<Vec3>, blocker: Blocker) {
    let (at, c, z) = (spawn, blocker.centre, blocker.size);
    let what = format!(
        "player {owner}'s spawn spot ({:.2}, {:.2}, {:.2}) overlaps collider {} (tag {}, centred ({:.2}, {:.2}, {:.2}), {:.2} x {:.2} x {:.2} across)",
        at.x, at.y, at.z, blocker.collider, blocker.tag, c.x, c.y, c.z, z.x, z.y, z.z
    );
    let instead = match moved {
        Some(spot) => format!("the nearest spot it fits, {:.2} away", spot.distance(spawn)),
        None => "the spot as it is (nothing near is free)".to_owned(),
    };
    bri_console::fallback::report(bri_console::fallback::kind::OTHER, "", &what, &instead);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_side_is_where_it_came_from_in_the_bodys_frame() {
        let yaw = 0.7_f32;
        let forward = Vec3::new(yaw.sin(), 0.0, -yaw.cos());
        let right = Vec3::new(yaw.cos(), 0.0, yaw.sin());
        // A shot travelling toward the body's face came from the front.
        assert_eq!(HitSide::of(-forward, yaw), Some(HitSide::Front));
        assert_eq!(HitSide::of(forward, yaw), Some(HitSide::Back));
        assert_eq!(HitSide::of(-right, yaw), Some(HitSide::Right));
        assert_eq!(HitSide::of(right, yaw), Some(HitSide::Left));
        assert_eq!(HitSide::of(Vec3::Y, yaw), None);
    }

    fn session() -> Result<Session> {
        use rapier3d::prelude::*;
        let simulation = crate::simulation::Simulation::new(
            bri_world::World::new("Games".into(), "test".into(), vec![[1.0; 4]]),
            crate::definitions::Definitions::default(),
            vec![ColliderBuilder::cuboid(100., 0.5, 100.).translation(Vector::new(0., -0.5, 0.))],
        )?;
        Ok(Session::new(simulation))
    }

    /// A client still loading its world cannot be hurt (a hazard that fires while a slow machine compiles its
    /// graphics must not kill a player who has not seen the map); its first move makes it as vulnerable as anyone.
    #[test]
    fn a_player_whose_client_is_still_loading_takes_no_damage_until_it_moves() -> Result<()> {
        let mut s = session()?;
        let loading = s.join_client("Loading".into(), Vec3::new(0.0, 0.1, 0.0), false, None)?;
        let local = s.join("Local".into(), Vec3::new(6.0, 0.1, 0.0), false)?;
        for _ in 0..30 {
            s.step()?;
        }
        let health = |s: &Session, who| s.peers[&who].combat.health;
        let full = health(&s, loading);
        s.damage_player(loading, 30.0, DamageKind::Event, None)?;
        s.damage_player(local, 30.0, DamageKind::Event, None)?;
        assert_eq!(health(&s, loading), full, "a loading client is not hurt");
        assert!(
            health(&s, local) < full,
            "a player made without a client is"
        );
        s.movement(loading, 1, MoveInput::default())?;
        s.damage_player(loading, 30.0, DamageKind::Event, None)?;
        assert!(
            health(&s, loading) < full,
            "its first move makes it vulnerable"
        );
        Ok(())
    }

    /// A served game holds a player's world entry until their client reports its load finished; the report releases it.
    #[test]
    fn a_held_player_enters_when_its_client_reports_its_load_finished() -> Result<()> {
        let mut s = session()?;
        s.hold_entries();
        let held = s.join("Held".into(), Vec3::new(0.0, 0.1, 0.0), false)?;
        assert!(
            s.peers[&held].pending_entry.is_some(),
            "a served game holds the entry"
        );
        // v21 had no player before the client's load was done; the embodied
        // placeholder waits held out of the world (#472) -- not drawn, not
        // simulated, not collided with -- instead of hanging at its drop
        // point until the entry lands.
        assert!(
            s.peers[&held].combat.held && !s.peers[&held].combat.alive,
            "the deferred body waits held out of the world"
        );
        assert!(
            s.vitals()[&held].held,
            "and vitals say so, so no client draws it"
        );
        s.command(held, 1, Command::LoadComplete)?;
        assert!(
            s.peers[&held].pending_entry.is_none(),
            "the report releases it"
        );
        assert!(
            s.peers[&held].combat.alive && !s.peers[&held].combat.held,
            "the entry lands them a living body"
        );
        Ok(())
    }

    /// A held player whose client never reports its load finished still enters on the fallback tick.
    #[test]
    fn a_held_player_whose_client_never_reports_still_enters() -> Result<()> {
        let mut s = session()?;
        s.hold_entries();
        let held = s.join("Held".into(), Vec3::new(0.0, 0.1, 0.0), false)?;
        assert!(
            s.peers[&held].combat.held,
            "the placeholder waits held out of the world (#472)"
        );
        // The tick the fallback reads is the one before physics advances it.
        for _ in 0..=LOAD_ENTRY_FALLBACK_TICKS {
            s.step()?;
        }
        assert!(
            s.peers[&held].pending_entry.is_none(),
            "the fallback enters them"
        );
        assert!(
            s.peers[&held].combat.alive && !s.peers[&held].combat.held,
            "and the fallback lands them a living body"
        );
        Ok(())
    }

    /// A body lies for its archetype's `corpse_seconds` (v20's 5 s unless it
    /// sets them), and one that fades leaves no puff of smoke behind.
    #[test]
    fn a_body_lies_as_long_as_its_archetype_says() -> Result<()> {
        let mut s = session()?;
        let mut long = s.archetypes.resolve(Default::default()).clone();
        long.id = "test:archetype/lingerer".into();
        long.look.corpse_seconds = 20.0;
        long.look.corpse_fade = 4.0;
        let long = s.archetypes.add(long)?;
        let stock = s.join("Stock".into(), Vec3::new(0.0, 0.1, 0.0), false)?;
        let slow = s.join("Slow".into(), Vec3::new(6.0, 0.1, 0.0), false)?;
        s.set_player_archetype(slow, long)?;
        s.damage_player(stock, 1000.0, DamageKind::Event, None)?;
        s.damage_player(slow, 1000.0, DamageKind::Event, None)?;
        let hz = bri_weapons::TICK_HZ as usize;
        let cleared = |s: &Session, who| s.peers[&who].combat.corpse_cleared;
        for _ in 0..hz * 6 {
            s.step()?;
        }
        assert!(cleared(&s, stock), "v20's 5 s are up");
        assert!(!cleared(&s, slow), "its 20 s are not");
        for _ in 0..hz * 15 {
            s.step()?;
        }
        assert!(cleared(&s, slow), "20 s are up");
        Ok(())
    }

    #[test]
    fn a_body_that_stays_lies_until_its_player_spawns_again() -> Result<()> {
        let mut s = session()?;
        let mut stays = s.archetypes.resolve(Default::default()).clone();
        stays.id = "test:archetype/stays".into();
        stays.look.corpse_stays = true;
        let stays = s.archetypes.add(stays)?;
        let who = s.join("Stays".into(), Vec3::new(0.0, 0.1, 0.0), false)?;
        s.set_player_archetype(who, stays)?;
        s.damage_player(who, 1000.0, DamageKind::Event, None)?;
        for _ in 0..bri_weapons::TICK_HZ as usize * 700 {
            s.step()?;
        }
        assert!(
            !s.peers[&who].combat.corpse_cleared,
            "past the longest timeout"
        );
        assert!(s.archetypes.resolve(stays).look.corpse_opacity(1.0e6) == Some(1.0));
        Ok(())
    }

    #[test]
    fn a_dead_body_goes_at_once_when_removed() -> Result<()> {
        let mut s = session()?;
        let who = s.join("Gone".into(), Vec3::new(0.0, 0.1, 0.0), false)?;
        s.damage_player(who, 1000.0, DamageKind::Event, None)?;
        assert!(
            !s.peers[&who].combat.corpse_cleared,
            "it lies until removed"
        );
        s.remove_body(who)?;
        let peer = &s.peers[&who];
        assert!(peer.combat.corpse_cleared && peer.combat.held);
        // And it stays gone: the lie time has no corpse left to clear.
        for _ in 0..bri_weapons::TICK_HZ as usize * 3 {
            s.step()?;
        }
        assert!(s.peers[&who].combat.corpse_cleared);
        Ok(())
    }

    #[test]
    fn a_held_player_has_no_body_to_move_or_draw() -> Result<()> {
        let mut s = session()?;
        let who = s.join("Held".into(), Vec3::new(0.0, 0.1, 0.0), false)?;
        s.clear_body(who)?;
        let at = s.peers[&who].player.state().feet;
        for sequence in 1..=5 {
            s.movement(who, sequence, MoveInput::default())?;
        }
        for _ in 0..bri_weapons::TICK_HZ as usize * 3 {
            s.step()?;
        }
        let peer = &s.peers[&who];
        assert_eq!(peer.player.state().feet, at, "nothing moves or falls");
        assert!(
            peer.inputs.is_empty() && peer.processed_move == 5,
            "inputs are drained"
        );
        assert!(s.vitals()[&who].held && s.vitals()[&who].death.is_none());
        Ok(())
    }

    /// Spawn feet per `fxDTSBrick::getSpawnPoint`: on the floor brick or
    /// map floor under the spawn brick, else 1.3 below its centre; never
    /// inside the spawn brick itself (these test spawns are whole plates).
    #[test]
    fn a_spawn_brick_places_feet_on_what_lies_under_it() -> Result<()> {
        use rapier3d::prelude::*;
        let spawn_at = |floor_brick: bool, map_floor: bool, y: f32| -> Result<Vec3> {
            let mut world = bri_world::World::new("Spawn".into(), "test".into(), vec![[1.0; 4]]);
            let mut next = 1;
            if floor_brick {
                world.bricks.insert(
                    next,
                    bri_world::Brick::new(
                        bri_world::ContentRef::Resolved(crate::testing::BASEPLATE.into()),
                        [0.0, 0.1, 0.0],
                        1,
                    ),
                );
                next += 1;
            }
            let spawn = next;
            world.bricks.insert(
                spawn,
                bri_world::Brick::new(
                    bri_world::ContentRef::Resolved(crate::testing::SPAWN_POINT.into()),
                    [0.0, y, 0.0],
                    1,
                ),
            );
            world.next_brick_id = spawn + 1;
            let colliders = if map_floor {
                vec![
                    ColliderBuilder::cuboid(100., 0.5, 100.).translation(Vector::new(0., -0.5, 0.)),
                ]
            } else {
                Vec::new()
            };
            let simulation = crate::simulation::Simulation::new(
                world,
                crate::testing::definitions(),
                colliders,
            )?;
            let s = Session::new(simulation);
            Ok(s.brick_spawn_point(spawn).context("spawn brick")?.0)
        };
        // On a baseplate whose top is at 0.2.
        let feet = spawn_at(true, false, 0.3)?;
        assert!(
            (feet.y - 0.4).abs() < 1e-3,
            "on its plate, on a floor brick: {feet}"
        );
        // On the map's floor at 0.
        let feet = spawn_at(false, true, 0.1)?;
        assert!(
            (feet.y - 0.2).abs() < 1e-3,
            "on its plate, on the map floor: {feet}"
        );
        // Over nothing: on top of itself, as the 1.3 drop from its centre
        // would be inside this whole-plate spawn.
        let feet = spawn_at(false, false, 5.1)?;
        assert!((feet.y - 5.2).abs() < 1e-3, "over nothing: {feet}");
        Ok(())
    }

    /// An admin playing in someone else's game manages it through the
    /// Add-On Settings window (`Manage` naming the game they are in); a
    /// plain member doing the same is refused.
    #[test]
    fn an_admin_manages_the_game_they_play_in_but_a_member_cannot() -> Result<()> {
        let mut s = session()?;
        let host = s.join("Host".into(), Vec3::new(0., 0.05, 0.), false)?;
        let admin = s.join("Admin".into(), Vec3::new(2., 0.05, 0.), true)?;
        let member = s.join("Member".into(), Vec3::new(-2., 0.05, 0.), false)?;
        let mut seq = 0;
        let mut send = |s: &mut Session, who, request| {
            seq += 1;
            s.command(who, seq, Command::MiniGame(request))
        };
        send(
            &mut s,
            host,
            MiniGameRequest::Create {
                color: 0,
                settings: Default::default(),
            },
        )?;
        let game = s.minigame_views()[0].id;
        send(&mut s, admin, MiniGameRequest::Join { game })?;
        send(&mut s, member, MiniGameRequest::Join { game })?;
        let manage = |request| MiniGameRequest::Manage {
            game,
            request: Box::new(request),
        };
        let refused = send(
            &mut s,
            member,
            manage(MiniGameRequest::Kick { target: admin }),
        );
        assert!(refused.is_err(), "a member may not kick");
        assert!(s.minigame_views()[0].members.contains(&admin));
        send(
            &mut s,
            admin,
            manage(MiniGameRequest::Kick { target: member }),
        )?;
        assert!(!s.minigame_views()[0].members.contains(&member));
        send(&mut s, admin, manage(MiniGameRequest::End))?;
        assert!(s.minigame_views().is_empty());
        Ok(())
    }

    /// A session on the map floor with `count` spawn bricks planted by the
    /// host at 4-unit spacing along x, and their centres in scan order.
    fn spawn_brick_session(count: usize) -> Result<(Session, OwnerId, Vec<Vec3>)> {
        use rapier3d::prelude::*;
        let simulation = crate::simulation::Simulation::new(
            bri_world::World::new("Spawns".into(), "test".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![ColliderBuilder::cuboid(100., 0.5, 100.).translation(Vector::new(0., -0.5, 0.))],
        )?;
        let mut s = Session::new(simulation);
        let host = s.join("Host".into(), Vec3::new(-20.0, 0.05, 0.0), true)?;
        let mut centres = vec![];
        for i in 0..count {
            let x = -6.0 + i as f32 * 4.0;
            let planted = s.command(
                host,
                i as u64 + 1,
                Command::Plant {
                    definition: crate::testing::SPAWN_POINT.into(),
                    position: [x, 0.1, 0.0],
                    quarter_turns: 0,
                    color: 0,
                },
            )?;
            assert!(matches!(planted, Reply::Planted(_)), "brick {i} planted");
            centres.push(Vec3::new(x, 0.1, 0.0));
        }
        Ok((s, host, centres))
    }

    /// v21's scan skips the brick a living player stands on (`isBlocked`)
    /// instead of drawing one at random: a respawn wave never piles onto
    /// the same brick while another player holds it.
    #[test]
    fn spawn_scans_skip_bricks_a_living_player_stands_on() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(4)?;
        let guest = s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?;
        s.peers.get_mut(&guest).context("guest")?.player.teleport(
            &mut s.simulation.physics,
            centres[1] + Vec3::Y,
            0.0,
        )?;
        for _ in 0..8 {
            let (feet, _) = s.spawn_choice(host).context("spawn choice")?;
            assert!(
                centres.iter().enumerate().any(|(i, c)| i != 1
                    && (feet.x - c.x).abs() < 1.0
                    && (feet.z - c.z).abs() < 1.0),
                "spawned onto the occupied brick at {feet}"
            );
        }
        Ok(())
    }

    /// A player killed on a brick leaves its corpse there for v21's five
    /// seconds, and v21's mask has no alive filter: the next respawn walks
    /// past the brick instead of landing on the corpse.
    #[test]
    fn a_corpse_still_lying_blocks_its_spawn_brick() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        let guest = s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?;
        s.peers.get_mut(&guest).context("guest")?.player.teleport(
            &mut s.simulation.physics,
            centres[1] + Vec3::Y,
            0.0,
        )?;
        s.damage_player(guest, 1000.0, DamageKind::Event, None)?;
        assert!(
            !s.peers[&guest].combat.corpse_cleared,
            "the corpse still lies on the brick"
        );
        for _ in 0..8 {
            let (feet, _) = s.spawn_choice(host).context("spawn choice")?;
            assert!(
                (feet.x - centres[0].x).abs() < 1.0 && (feet.z - centres[0].z).abs() < 1.0,
                "spawned onto the brick the corpse lies on, at {feet}"
            );
        }
        Ok(())
    }

    /// Once the corpse times out and is cleared, its brick is free again:
    /// v21's object is gone with `RemoveBody`, so the scan sees no one.
    #[test]
    fn a_cleared_corpse_frees_the_brick_it_lay_on() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        // Sequence continues past the two planted bricks.
        s.command(
            host,
            3,
            Command::MiniGame(MiniGameRequest::Create {
                color: 0,
                settings: Default::default(),
            }),
        )?;
        let game = s.minigame_views()[0].id;
        let guest = s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?;
        s.command(guest, 1, Command::MiniGame(MiniGameRequest::Join { game }))?;
        s.peers.get_mut(&guest).context("guest")?.player.teleport(
            &mut s.simulation.physics,
            centres[1] + Vec3::Y,
            0.0,
        )?;
        s.damage_player(guest, 1000.0, DamageKind::Event, None)?;
        for _ in 0..bri_weapons::TICK_HZ as usize * 6 {
            s.step()?;
        }
        assert!(
            s.peers[&guest].combat.corpse_cleared,
            "v21's five seconds are up"
        );
        // The host stands on the first brick: only the freed second is open.
        s.peers.get_mut(&host).context("host")?.player.teleport(
            &mut s.simulation.physics,
            centres[0] + Vec3::Y,
            0.0,
        )?;
        let (feet, _) = s.spawn_choice(guest).context("spawn choice")?;
        assert!(
            (feet.x - centres[1].x).abs() < 1.0 && (feet.z - centres[1].z).abs() < 1.0,
            "the cleared brick stayed blocked, got {feet}"
        );
        Ok(())
    }

    /// v21's radius was narrower than a body, so two peers side by side
    /// on one brick could each sit outside it and the next scan read the
    /// brick as free — the sharing a Speedkart playtest hit. A body
    /// leaning on the brick, half a stud off its centre, takes it: the
    /// footprint rule grows the brick by the body's half-width instead
    /// of measuring against a point.
    #[test]
    fn a_body_leaning_off_the_brick_centre_still_takes_the_brick() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        let guest = s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?;
        // Half a stud off the second brick's centre: outside v21's 0.47
        // radius, on the brick itself.
        s.peers.get_mut(&guest).context("guest")?.player.teleport(
            &mut s.simulation.physics,
            centres[1] + Vec3::new(0.5, 0.0, 0.0),
            0.0,
        )?;
        let (feet, _) = s.spawn_choice(host).context("spawn choice")?;
        assert!(
            (feet.x - centres[0].x).abs() < 1.0 && (feet.z - centres[0].z).abs() < 1.0,
            "spawned onto the brick the leaning guest holds, at {feet}"
        );
        Ok(())
    }

    /// The leaning body takes the brick dead or alive: a corpse that
    /// died half a stud off centre blocks the same way v21's unfiltered
    /// mask would, and the next respawner walks past it.
    #[test]
    fn a_corpse_leaning_off_the_brick_centre_still_takes_the_brick() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        let guest = s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?;
        s.peers.get_mut(&guest).context("guest")?.player.teleport(
            &mut s.simulation.physics,
            centres[1] + Vec3::new(0.5, 0.0, 0.0),
            0.0,
        )?;
        s.damage_player(guest, 1000.0, DamageKind::Event, None)?;
        assert!(
            !s.peers[&guest].combat.corpse_cleared,
            "the corpse still lies on the brick"
        );
        let (feet, _) = s.spawn_choice(host).context("spawn choice")?;
        assert!(
            (feet.x - centres[0].x).abs() < 1.0 && (feet.z - centres[0].z).abs() < 1.0,
            "spawned onto the brick the leaning corpse lies on, at {feet}"
        );
        Ok(())
    }

    /// v21's `pickSpawnPoint` clears the same `PlayerObjectType`: a corpse
    /// still lying on a drop point blocks the retry as a living player does.
    #[test]
    fn a_corpse_still_lying_blocks_a_map_drop_point() -> Result<()> {
        let mut s = session()?;
        let points = vec![
            Vec3::new(-10.0, 0.05, 0.0),
            Vec3::new(0.0, 0.05, 0.0),
            Vec3::new(10.0, 0.05, 0.0),
        ];
        s.set_spawn_points(points.clone())?;
        let host = s.join("Host".into(), Vec3::new(-20.0, 0.05, 0.0), true)?;
        let guest = s.join("Guest".into(), Vec3::new(0.0, 0.05, 20.0), false)?;
        s.peers.get_mut(&guest).context("guest")?.player.teleport(
            &mut s.simulation.physics,
            points[1],
            0.0,
        )?;
        s.damage_player(guest, 1000.0, DamageKind::Event, None)?;
        assert!(
            !s.peers[&guest].combat.corpse_cleared,
            "the corpse still lies on the point"
        );
        for _ in 0..6 {
            let (feet, _) = s.map_spawn(host);
            assert!(
                (feet.x.abs() - 10.0).abs() < 1e-3,
                "dropped onto the point the corpse lies on, at {feet}"
            );
        }
        Ok(())
    }

    /// When every eligible brick is taken, v21 keeps the last one it
    /// looked at: with a zeroed seed the first word is odd, so the scan
    /// starts at the second brick, wraps past both and falls back to the
    /// first.
    #[test]
    fn a_full_spawn_scan_keeps_the_last_brick_v21_looked_at() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        let guests = [
            s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?,
            s.join("Third".into(), Vec3::new(-20.0, 0.05, 20.0), false)?,
        ];
        for (guest, centre) in guests.iter().zip(&centres) {
            s.peers.get_mut(guest).context("guest")?.player.teleport(
                &mut s.simulation.physics,
                *centre + Vec3::Y,
                0.0,
            )?;
        }
        s.spawn_seed = 0;
        let (feet, _) = s.spawn_choice(host).context("spawn choice")?;
        assert!(
            (feet.x - centres[0].x).abs() < 1.0 && (feet.z - centres[0].z).abs() < 1.0,
            "kept the wrapped-to first brick, got {feet}"
        );
        Ok(())
    }

    /// The minigame branch scans the game's eligible bricks the same way:
    /// a member respawning onto the host's game walks past the brick the
    /// host stands on.
    #[test]
    fn a_minigame_spawn_scan_skips_occupied_eligible_bricks() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        // Sequence continues past the two planted bricks.
        s.command(
            host,
            3,
            Command::MiniGame(MiniGameRequest::Create {
                color: 0,
                settings: Default::default(),
            }),
        )?;
        let game = s.minigame_views()[0].id;
        let guest = s.join("Guest".into(), Vec3::new(20.0, 0.05, 0.0), false)?;
        s.command(guest, 1, Command::MiniGame(MiniGameRequest::Join { game }))?;
        // The host stands on the second (eligible) brick.
        s.peers.get_mut(&host).context("host")?.player.teleport(
            &mut s.simulation.physics,
            centres[1] + Vec3::Y,
            0.0,
        )?;
        let (feet, _) = s.spawn_choice(guest).context("minigame spawn")?;
        assert!(
            (feet.x - centres[0].x).abs() < 1.0 && (feet.z - centres[0].z).abs() < 1.0,
            "walked past the occupied brick, got {feet}"
        );
        Ok(())
    }

    /// Which planted brick a member's feet stand on, by centre.
    fn brick_under(s: &Session, owner: OwnerId, centres: &[Vec3]) -> Result<usize> {
        let feet = Vec3::from(s.peers[&owner].player.state().feet);
        centres
            .iter()
            .position(|c| (feet.x - c.x).abs() < 0.5 && (feet.z - c.z).abs() < 0.5)
            .with_context(|| format!("{owner} is not standing on a brick: {feet}"))
    }
    fn assert_distinct(used: &mut Vec<usize>, at: usize, when: &str) {
        assert!(!used.contains(&at), "two members share brick {at} {when}");
        used.push(at);
    }

    /// A game's start and its resets assign every member a distinct spawn
    /// brick from a shuffled list — enough bricks for everyone means nobody
    /// stacks. A reset re-shuffles and re-assigns, so the second wave also
    /// lands on distinct bricks.
    #[test]
    fn a_spawn_wave_gives_every_member_its_own_brick() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(7)?;
        // Creating the game joins the host, which gets a brick from the
        // shuffled list at once.
        s.command(
            host,
            8,
            Command::MiniGame(MiniGameRequest::Create {
                color: 0,
                settings: Default::default(),
            }),
        )?;
        let game = s.minigame_views()[0].id;
        let mut members = vec![host];
        let mut used = vec![brick_under(&s, host, &centres)?];
        for i in 0..6 {
            // Each guest joins clear of the bricks and of the last guest:
            // the query pipeline only syncs on a step, so a shared join
            // spot would read the previous guest's body as still there.
            let guest = s.join(
                format!("Guest{i}"),
                Vec3::new(24.0 + i as f32 * 4.0, 0.05, 0.0),
                false,
            )?;
            s.command(guest, 1, Command::MiniGame(MiniGameRequest::Join { game }))?;
            for _ in 0..4 {
                s.step()?;
            }
            members.push(guest);
            assert_distinct(
                &mut used,
                brick_under(&s, guest, &centres)?,
                "after joining",
            );
        }
        // A reset respawns all seven members in one tick: still distinct,
        // re-shuffled from the same list.
        s.command(host, 9, Command::MiniGame(MiniGameRequest::Reset))?;
        let mut used = vec![];
        for member in &members {
            assert_distinct(
                &mut used,
                brick_under(&s, *member, &centres)?,
                "after the reset",
            );
        }
        Ok(())
    }

    /// When there are fewer bricks than members the list cycles in a new
    /// random order: later members don't all land on the same brick.
    #[test]
    fn a_spawn_wave_cycles_when_not_enough_bricks() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(2)?;
        s.command(
            host,
            8,
            Command::MiniGame(MiniGameRequest::Create {
                color: 0,
                settings: Default::default(),
            }),
        )?;
        let game = s.minigame_views()[0].id;
        let mut members = vec![host];
        for i in 0..5 {
            let guest = s.join(
                format!("Guest{i}"),
                Vec3::new(24.0 + i as f32 * 4.0, 0.05, 0.0),
                false,
            )?;
            s.command(guest, 1, Command::MiniGame(MiniGameRequest::Join { game }))?;
            for _ in 0..4 {
                s.step()?;
            }
            members.push(guest);
        }
        // Seven members on two bricks: they cycle. Nobody is left without
        // a brick, and on a reset the order changes.
        s.command(host, 9, Command::MiniGame(MiniGameRequest::Reset))?;
        // Every member must be standing on one of the two bricks.
        for member in &members {
            let at = brick_under(&s, *member, &centres)
                .with_context(|| format!("{member} not on any brick"))?;
            assert!(
                at < 2,
                "{member} spawned off the planted bricks at brick {at}"
            );
        }
        Ok(())
    }

    /// v21's `pickSpawnPoint` retry: a drop point a living player stands
    /// on is skipped, and when every point is taken the loop ends where
    /// it picked.
    #[test]
    fn map_drop_retry_avoids_occupied_points_and_ends_where_it_picked() -> Result<()> {
        let mut s = session()?;
        let points = vec![
            Vec3::new(-10.0, 0.05, 0.0),
            Vec3::new(0.0, 0.05, 0.0),
            Vec3::new(10.0, 0.05, 0.0),
        ];
        s.set_spawn_points(points.clone())?;
        let host = s.join("Host".into(), Vec3::new(-20.0, 0.05, 0.0), true)?;
        let guests: Vec<OwnerId> = [
            ("Guest", Vec3::new(20.0, 0.05, 0.0)),
            ("Third", Vec3::new(0.0, 0.05, 20.0)),
            ("Fourth", Vec3::new(0.0, 0.05, -20.0)),
        ]
        .into_iter()
        .map(|(name, at)| s.join(name.into(), at, false))
        .collect::<Result<_>>()?;
        // A player on the middle point: every draw walks past it.
        s.peers
            .get_mut(&guests[0])
            .context("guest")?
            .player
            .teleport(&mut s.simulation.physics, points[1], 0.0)?;
        for _ in 0..6 {
            let (feet, _) = s.map_spawn(host);
            assert!(
                (feet.x.abs() - 10.0).abs() < 1e-3,
                "dropped onto the occupied point at {feet}"
            );
        }
        // Every point taken: the first word of a zeroed seed picks the
        // start, and the loop ends there.
        for (guest, point) in guests.iter().zip(&points) {
            s.peers.get_mut(guest).context("guest")?.player.teleport(
                &mut s.simulation.physics,
                *point,
                0.0,
            )?;
        }
        s.spawn_seed = 0;
        let word = 1442695040888963407;
        let (feet, _) = s.map_spawn(host);
        let start = (word % points.len() as u64) as usize;
        assert!(
            (feet.x - points[start].x).abs() < 1e-3 && (feet.z - points[start].z).abs() < 1e-3,
            "all taken: drew point {start}, got {feet}"
        );
        Ok(())
    }

    /// The scan is deterministic: the same seed on the same world picks
    /// the same spawn.
    #[test]
    fn the_same_seed_picks_the_same_spawn() -> Result<()> {
        let (mut s, host, centres) = spawn_brick_session(4)?;
        s.spawn_seed = 777;
        let first = s.spawn_choice(host).context("first")?;
        s.spawn_seed = 777;
        let second = s.spawn_choice(host).context("second")?;
        assert_eq!(first, second, "same seed, same world, same spawn");
        assert!(
            centres.iter().any(|c| (first.0.x - c.x).abs() < 1.0),
            "picked a planted brick, got {}",
            first.0
        );
        Ok(())
    }
}
