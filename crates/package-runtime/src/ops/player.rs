//! Operations behind the `player` capability.
use super::*;

/// Colour a player's avatar over their own colours, per avatar slot
/// (`torso`, `larm`, `rleg`, ...): a team's uniform. An empty map
/// gives them their own colours back. Kept across respawns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetAvatarColors {
    pub player: u64,
    pub colors: BTreeMap<String, [f32; 4]>,
}
impl ScriptOp for SetAvatarColors {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_avatar_colors";
    fn bounded(&self) -> bool {
        let SetAvatarColors { colors, .. } = self;
        colors.len() <= AVATAR_SLOTS.len()
            && colors.iter().all(|(slot, c)| {
                AVATAR_SLOTS.contains(&slot.as_str())
                    && c.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            })
    }
}

/// Dress a player's avatar in parts over their own choices, per part
/// slot (`hat: "copHat"`, `pack: "none"`), and a face and decal: a
/// team's full uniform (Slayer's `hideAllNodes` and `unHideNode`). A
/// part, face or decal the server's avatar pack lacks is left as theirs.
/// No parts, face or decal gives them their own back. Kept across
/// respawns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetAvatarParts {
    pub player: u64,
    pub parts: BTreeMap<String, String>,
    pub face: Option<String>,
    pub decal: Option<String>,
}
impl ScriptOp for SetAvatarParts {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_avatar_parts";
    fn bounded(&self) -> bool {
        let SetAvatarParts {
            parts, face, decal, ..
        } = self;
        let name = |n: &str| !n.is_empty() && n.len() <= 64 && n.is_ascii();
        parts.len() <= AVATAR_PARTS.len()
            && parts
                .iter()
                .all(|(slot, part)| AVATAR_PARTS.contains(&slot.as_str()) && name(part))
            && face
                .iter()
                .chain(decal)
                .all(|n| n.len() <= 256 && n.is_ascii())
    }
}

/// Draw one of a player's avatar materials unlit (`set_avatar_unlit`): full
/// brightness regardless of light, so it reads as glowing in the dark (a bot's
/// face, a mask). `material` is the rig's material name ("face", "decal" or a
/// surface); one the body lacks does nothing. Additive — every other material
/// stays lit — and kept across respawns like parts and colours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetAvatarUnlit {
    pub player: u64,
    pub material: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}
impl ScriptOp for SetAvatarUnlit {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_avatar_unlit";
    fn bounded(&self) -> bool {
        !self.material.is_empty() && self.material.len() <= 32 && self.material.is_ascii() && !self.material.chars().any(char::is_control)
    }
}

/// Move a living player, keeping their facing unless a `yaw` (radians, as
/// the player's own, 0 facing -Z) turns them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Teleport {
    pub player: u64,
    pub position: [f32; 3],
    #[serde(default)]
    pub yaw: Option<f32>,
}
impl ScriptOp for Teleport {
    const CAPABILITY: &str = "player";
    const NAME: &str = "teleport";
    fn bounded(&self) -> bool {
        let Teleport { position, yaw, .. } = self;
        finite(position) && yaw.is_none_or(f32::is_finite)
    }
}

/// Give a player a new life at a spawn point, alive or dead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Respawn {
    pub player: u64,
}
impl ScriptOp for Respawn {
    const CAPABILITY: &str = "player";
    const NAME: &str = "respawn";
    fn bounded(&self) -> bool {
        true
    }
}

/// Take a living player's body away without a death (`player.delete()`):
/// nobody scores, no death line, no `on_death`. They wait to respawn as
/// the dead do (held, if their respawn is held). A body already dead goes
/// at once too: its corpse clears now, with no poof.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveBody {
    pub player: u64,
}
impl ScriptOp for RemoveBody {
    const CAPABILITY: &str = "player";
    const NAME: &str = "remove_body";
    fn bounded(&self) -> bool {
        true
    }
}

/// Show or hide a player's name tag (`set_nametag_visible`): while hidden,
/// the client draws no tag for them, though their name still shows in the
/// player list and chat. A bot is a player body without a connection, so
/// it works for one too: a rule can keep its own unseen. `true` brings the
/// tag back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetNametagVisible {
    pub player: u64,
    pub visible: bool,
}
impl ScriptOp for SetNametagVisible {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_nametag_visible";
    fn bounded(&self) -> bool {
        true
    }
}

/// Set a player's native light — the one the Light key toggles when no Add-On
/// takes it (v20's `PlayerLight`, drawn at their off hand) — on or off, without
/// asking them to press anything. An Add-On that owns the Light key for its own
/// tool uses this so a stale native light (toggled before the package took over,
/// or by a client on an older binary) cannot shine from one hand with the tool's
/// own beam; as generic as the flag itself, any rule may give or take it. A bot
/// has no connection and no native light, so this works for players only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetPlayerLight {
    pub player: u64,
    pub on: bool,
}
impl ScriptOp for SetPlayerLight {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_player_light";
    fn bounded(&self) -> bool {
        true
    }
}

/// Set how hard a player's worn image lights flicker (`set_image_light_flicker`):
/// 0 to 1, where 0 is steady and 1 fully unstable — the client dims every light
/// their mounted images give off (a flashlight's beam and lens glow) with an
/// irregular pulse. As generic as the flag itself: any rule can make a held or
/// worn device stutter (an unstable tool, a dying generator). It rides in vitals,
/// so each client flickers its own copy on its own clock; a bot has no connection
/// and no image lights of its own, so this works for players only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetImageLightFlicker {
    pub player: u64,
    /// 0 to 1 (clamped on perform): how unstable the lights are.
    pub amount: f32,
}
impl ScriptOp for SetImageLightFlicker {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_image_light_flicker";
    fn bounded(&self) -> bool {
        self.amount.is_finite()
    }
}

/// Make a player this archetype (a package's `archetype` id or v20's
/// `v20.player.<datablock>`), now and at every respawn. An empty id
/// hands the choice back to the mini-game's player type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetArchetype {
    pub player: u64,
    pub archetype: String,
}
impl ScriptOp for SetArchetype {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_archetype";
    fn bounded(&self) -> bool {
        let SetArchetype { archetype, .. } = self;
        archetype.len() <= 160 && !archetype.chars().any(char::is_control)
    }
}

/// Lay an archetype over a living player's own for a while (Kai's
/// `pushDatablock`: a machine gunner walking slowly as they fire). The
/// player moves as the newest one laid on, keeping the damage they
/// have taken; `set_archetype` meanwhile changes the one underneath.
/// Refused quietly for a body of another model, or one already laid
/// on. All are lifted when the player dies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushArchetype {
    pub player: u64,
    pub archetype: String,
}
impl ScriptOp for PushArchetype {
    const CAPABILITY: &str = "player";
    const NAME: &str = "push_archetype";
    fn bounded(&self) -> bool {
        let PushArchetype { archetype, .. } = self;
        !archetype.is_empty() && archetype.len() <= 160 && !archetype.chars().any(char::is_control)
    }
}

/// Lift an archetype [`Op::PushArchetype`] laid on (`popDatablock`);
/// nothing when it is not on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopArchetype {
    pub player: u64,
    pub archetype: String,
}
impl ScriptOp for PopArchetype {
    const CAPABILITY: &str = "player";
    const NAME: &str = "pop_archetype";
    fn bounded(&self) -> bool {
        let PopArchetype { archetype, .. } = self;
        !archetype.is_empty() && archetype.len() <= 160 && !archetype.chars().any(char::is_control)
    }
}

/// Hand a player's movement input to one of the package's entities
/// (`entity`), or back to the player's own body (`None`). The avatar
/// stands where it was while the entity is driven.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub player: u64,
    pub entity: Option<u64>,
}
impl ScriptOp for Control {
    const CAPABILITY: &str = "player";
    const NAME: &str = "control";
    fn bounded(&self) -> bool {
        true
    }
}

/// Switch what `player`'s mouse wheel and number keys pick
/// (`clientCmdSetScrollMode`), without changing what is in hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetScrollMode {
    pub player: u64,
    pub mode: ScrollMode,
}
impl ScriptOp for SetScrollMode {
    const CAPABILITY: &str = "player";
    const NAME: &str = "scroll_mode";
    fn bounded(&self) -> bool {
        true
    }
}

/// For `seconds`, a player looks different (`SetTempColor`,
/// `setFaceName`, `setNodeColor`), then as they were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetTempLook {
    pub player: u64,
    pub look: TempLook,
    pub seconds: f32,
}
impl ScriptOp for SetTempLook {
    const CAPABILITY: &str = "player";
    const NAME: &str = "temp_look";
    fn bounded(&self) -> bool {
        let SetTempLook { look, seconds, .. } = self;
        (0.0..=MAX_TEMP_LOOK_SECONDS).contains(seconds)
            && look
                .color
                .is_none_or(|c| c.iter().all(|v| (0.0..=1.0).contains(v)))
            && look.face.as_ref().is_none_or(|f| {
                !f.is_empty() && f.len() <= 64 && f.chars().all(|c| c.is_ascii_graphic())
            })
            && look.alpha.len() <= AVATAR_SLOTS.len()
            && look
                .alpha
                .iter()
                .all(|(slot, a)| AVATAR_SLOTS.contains(&slot.as_str()) && (0.0..=1.0).contains(a))
    }
}

/// Put an item in a player's tool list (unless they carry it) and,
/// with `equip`, in their hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GiveItem {
    pub player: u64,
    pub item: String,
    pub equip: bool,
}
impl ScriptOp for GiveItem {
    const CAPABILITY: &str = "player";
    const NAME: &str = "give_item";
    fn bounded(&self) -> bool {
        let GiveItem { item: id, .. } = self;
        item(id)
    }
}

/// Put a whole tool list in a living player's hands, slot by slot
/// (`forceEquip`, a team's start tools): `None` empties a slot, slots
/// past the list are emptied, and items the server lacks leave theirs
/// empty. What they held is put away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetTools {
    pub player: u64,
    pub tools: Vec<Option<String>>,
}
impl ScriptOp for SetTools {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_tools";
    fn bounded(&self) -> bool {
        let SetTools { tools, .. } = self;
        tools.len() <= MAX_TOOL_SLOTS
            && tools
                .iter()
                .flatten()
                .all(|id| !id.is_empty() && id.len() <= 160 && id.is_ascii())
    }
}

/// Take one `item` out of a player's tool list (`%obj.tool[%slot] =
/// 0`): the held slot if it holds one, else the first that does. A held
/// item is put away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeItem {
    pub player: u64,
    pub item: String,
}
impl ScriptOp for TakeItem {
    const CAPABILITY: &str = "player";
    const NAME: &str = "take_item";
    fn bounded(&self) -> bool {
        let TakeItem { item: id, .. } = self;
        item(id)
    }
}

/// Put an item of this package (or one it depends on) in the world as
/// a pickup at `position`, moving at `velocity`, that pops after ten
/// seconds like a dropped tool. `data` travels with it to `on_pickup`
/// as `info.data`, as what `on_drop` keeps does (a dead player's
/// ammo in the bag they leave).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DropItem {
    pub item: String,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    /// A palette colour tinting it (a team's flag).
    #[serde(default)]
    pub paint: Option<u8>,
    /// Kept with it: `on_pickup` sees it as `info.data`, `drops()` too.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// Seconds until it pops (1 to [`MAX_DROP_SECONDS`]); `None` is
    /// v20's ten.
    #[serde(default)]
    pub seconds: Option<u32>,
}
impl ScriptOp for DropItem {
    const CAPABILITY: &str = "player";
    const NAME: &str = "drop_item";
    fn bounded(&self) -> bool {
        let DropItem {
            item: id,
            position,
            velocity,
            data,
            seconds,
            ..
        } = self;
        seconds.is_none_or(|s| (1..=MAX_DROP_SECONDS).contains(&s))
            && data
                .as_ref()
                .is_none_or(|d| serde_json::to_vec(d).is_ok_and(|b| b.len() <= MAX_DROP_DATA_BYTES))
            && item(id)
            && finite(position)
            && finite(velocity)
            && glam_length(velocity) <= MAX_PUSH_SPEED
            && data
                .as_ref()
                .is_none_or(|d| crate::state::check_value(d).is_ok())
    }
}

/// Put an item of this package in the world held at `position`, its up
/// axis turned to `normal` (a charge stuck to a wall): it does not fall and
/// nobody picks it up, until the package takes it back (`remove_drop`) or
/// `seconds` run out. With `mover` it rides that map mover (a door).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceItem {
    pub item: String,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    #[serde(default)]
    pub mover: Option<String>,
    /// Kept with it, as `drop_item`'s: `drops()` shows it.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// Seconds until it pops (1 to [`MAX_DROP_SECONDS`]).
    pub seconds: u32,
}
impl ScriptOp for PlaceItem {
    const CAPABILITY: &str = "player";
    const NAME: &str = "place_item";
    fn bounded(&self) -> bool {
        let PlaceItem {
            item: id,
            position,
            normal,
            mover,
            data,
            seconds,
        } = self;
        (1..=MAX_DROP_SECONDS).contains(seconds)
            && item(id)
            && finite(position)
            && finite(normal)
            && glam_length(normal) > 1e-6
            && mover
                .as_ref()
                .is_none_or(|m| !m.is_empty() && m.len() <= 64)
            && data.as_ref().is_none_or(|d| {
                serde_json::to_vec(d).is_ok_and(|b| b.len() <= MAX_DROP_DATA_BYTES)
                    && crate::state::check_value(d).is_ok()
            })
    }
}

/// Keep an existing owned world item for this many seconds from now. A package
/// renews its objective items while active; ordinary dropped tools still expire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenewDrop {
    pub drop: u64,
    pub seconds: u32,
}
impl ScriptOp for RenewDrop {
    const CAPABILITY: &str = "player";
    const NAME: &str = "renew_drop";
    fn bounded(&self) -> bool {
        (1..=MAX_DROP_SECONDS).contains(&self.seconds)
    }
}

/// Have `player` pick up world item `drop` as walking onto it would: its
/// rules may leave it, and a full inventory leaves it too. The Use key on a
/// `use_only` item is this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickUp {
    pub player: u64,
    pub drop: u64,
}
impl ScriptOp for PickUp {
    const CAPABILITY: &str = "player";
    const NAME: &str = "pick_up";
    fn bounded(&self) -> bool {
        true
    }
}

/// Take back an item this package put in the world with `drop_item`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoveDrop {
    pub drop: u64,
}
impl ScriptOp for RemoveDrop {
    const CAPABILITY: &str = "player";
    const NAME: &str = "remove_drop";
    fn bounded(&self) -> bool {
        true
    }
}

/// Float `text` over an item this package put in the world, in palette
/// colour `color` (`setShapeName` with `setShapeNameColor`: a dropped
/// flag's countdown), or take it away with `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NameDrop {
    pub drop: u64,
    pub text: Option<String>,
    pub color: u8,
}
impl ScriptOp for NameDrop {
    const CAPABILITY: &str = "player";
    const NAME: &str = "name_drop";
    fn bounded(&self) -> bool {
        let NameDrop { text, .. } = self;
        text.as_deref().is_none_or(|t| {
            t.chars().count() <= bri_weapons::MAX_DROP_NAME && !t.chars().any(char::is_control)
        })
    }
}

/// Set a player's field of view (`setControlCameraFov`), or hand it back
/// to their own setting with `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetFov {
    pub player: u64,
    pub fov: Option<f32>,
}
impl ScriptOp for SetFov {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_fov";
    fn bounded(&self) -> bool {
        let SetFov { fov, .. } = self;
        fov.is_none_or(|f| FOV_RANGE.contains(&f))
    }
}

/// Move a player's body at this share of its running, crouching and
/// swimming speeds (0 to 4; 1 is its archetype's own) until changed or
/// they respawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetSpeedScale {
    pub player: u64,
    pub scale: f32,
}
impl ScriptOp for SetSpeedScale {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_speed_scale";
    fn bounded(&self) -> bool {
        let SetSpeedScale { scale, .. } = self;
        scale.is_finite() && (0.0..=MAX_SPEED_SCALE).contains(scale)
    }
}

/// Whether a player is walking: a body with momentum accelerates by its `walking_share` while it is. Until changed or they
/// respawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetWalking {
    pub player: u64,
    pub walking: bool,
}
impl ScriptOp for SetWalking {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_walking";
    fn bounded(&self) -> bool {
        true
    }
}

/// Whether a rule holds a player crouched, whatever their crouch key does
/// (a toggled crouch). Until changed or they respawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetCrouched {
    pub player: u64,
    pub crouched: bool,
}
impl ScriptOp for SetCrouched {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_crouched";
    fn bounded(&self) -> bool {
        true
    }
}
/// Whether a player may jump, whatever they press: AA's `CanJump` gates (not
/// while crouched, reloading or landing). Until changed or they respawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetCanJump {
    pub player: u64,
    pub can: bool,
}
impl ScriptOp for SetCanJump {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_can_jump";
    fn bounded(&self) -> bool {
        true
    }
}

/// A named share of a player's speeds, for one Add-On system to own: the
/// shares of every key (and of `set_speed_scale`, which is the key "") are
/// multiplied, so a lock another system writes (0, as a posture change
/// does) cannot be undone by a system that writes its own key every tick.
/// A key set to 1 is dropped. 0 to 4 each, at most [`MAX_SPEED_KEYS`] keys
/// a player; they clear when the player respawns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetSpeedModifier {
    pub player: u64,
    pub key: String,
    pub scale: f32,
}
/// Most [`SetSpeedModifier`] keys one player may hold at once.
pub const MAX_SPEED_KEYS: usize = 16;
/// Whether `key` is a fine modifier key: 1 to 32 of a to z, 0 to 9 and `_`.
pub fn speed_key_ok(key: &str) -> bool {
    (1..=32).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
impl ScriptOp for SetSpeedModifier {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_speed_modifier";
    fn bounded(&self) -> bool {
        speed_key_ok(&self.key) && self.scale.is_finite() && (0.0..=MAX_SPEED_SCALE).contains(&self.scale)
    }
}

/// Lay a player down or get them up, for a body whose archetype can lie
/// prone (`movement.prone`). Getting up needs room to crouch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetProne {
    pub player: u64,
    pub prone: bool,
}
impl ScriptOp for SetProne {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_prone";
    fn bounded(&self) -> bool {
        true
    }
}

/// Lean a player, -1 (left) to 1 (right), 0 upright, for a body whose
/// archetype can lean (`movement.lean`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetLean {
    pub player: u64,
    pub lean: f32,
}
impl ScriptOp for SetLean {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_lean";
    fn bounded(&self) -> bool {
        self.lean.is_finite() && (-1.0..=1.0).contains(&self.lean)
    }
}

/// Push a player lying prone on the ground along `direction` (x, z of the
/// world, any length but 0) at `accel` units per second squared until they
/// move `max_speed` along it, for `seconds` (up to 10): a combat roll. It
/// ends early when they leave the ground or stand. All zero ends a drive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetDrive {
    pub player: u64,
    pub direction: [f32; 2],
    pub accel: f32,
    pub max_speed: f32,
    pub seconds: f32,
}
impl ScriptOp for SetDrive {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_drive";
    fn bounded(&self) -> bool {
        let SetDrive {
            direction,
            accel,
            max_speed,
            seconds,
            ..
        } = self;
        direction.iter().all(|v| v.is_finite())
            && [accel, max_speed, seconds]
                .iter()
                .all(|v| v.is_finite() && **v >= 0.0)
    }
}

/// Carry a player up the ledge `ledge_at` found (`start_climb`): the body is
/// set `back_off` out from the wall, rises straight up (accelerating at
/// `accel` to at most `speed`) until its feet are `clear` above the ledge,
/// is set down `land_in` back from the edge, and takes `end` (`"stand"`,
/// `"crouch"`, `"prone"` or `"keep"`), all within `seconds`. The rules' own
/// `fits` check and `on_climb_end` go with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartClimb {
    pub player: u64,
    pub point: [f32; 3],
    /// The wall's horizontal normal, toward the player.
    pub normal: [f32; 2],
    pub back_off: f32,
    pub land_in: f32,
    pub accel: f32,
    pub speed: f32,
    pub clear: f32,
    pub seconds: f32,
    pub end: String,
}
impl ScriptOp for StartClimb {
    const CAPABILITY: &str = "player";
    const NAME: &str = "start_climb";
    fn bounded(&self) -> bool {
        let StartClimb {
            point,
            normal,
            back_off,
            land_in,
            accel,
            speed,
            clear,
            seconds,
            end,
            ..
        } = self;
        finite(point)
            && normal.iter().all(|v| v.is_finite())
            && (normal[0].hypot(normal[1]) - 1.0).abs() < 1e-3
            && [back_off, land_in, accel, speed, clear, seconds]
                .iter()
                .all(|v| v.is_finite() && **v >= 0.0)
            && ["stand", "crouch", "prone", "keep"].contains(&end.as_str())
    }
}

/// Hold a player to a ledge's edge (`start_hang`): the body is pinned
/// `back_off` off the wall face below the edge `point` and gravity lets
/// go; the move keys run it — W and S step it up and down the wall, A and
/// D slide it along the edge at `slide`, stopped at the ledge's ends, a
/// step's run and the slide summing to no more than `speed`. A jump
/// pressed after the grab, `seconds` running
/// out, the ground underfoot without climbing, or the pin ending up
/// inside geometry lets go; once the feet are `clear` above the edge the
/// body is set down on the ledge `land_in` back from it and takes `end`,
/// as `start_climb` does. `camera` (0 for none) hands the player the
/// hang's climb camera: an orbit around their own body `camera` units
/// out, the body keeping its move keys (v20 Player_Fluidity's
/// `setOrbitMode` on the grab); the climb ending takes it back. The
/// rules' own `fits` check and `on_climb_end` go with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartHang {
    pub player: u64,
    pub point: [f32; 3],
    /// The wall's horizontal normal, toward the player.
    pub normal: [f32; 2],
    pub back_off: f32,
    pub land_in: f32,
    pub clear: f32,
    /// The bound a step's run and the edge's slide sum to on a diagonal.
    pub speed: f32,
    /// Fastest the body slides sideways along the edge, units a second.
    pub slide: f32,
    /// One step's rise up or down the wall, units.
    pub step_rise: f32,
    /// How long an up step's run takes, seconds.
    pub step_time: f32,
    /// The breath between steps, seconds.
    pub step_rest: f32,
    /// How long a down step's run takes, seconds.
    pub step_time_down: f32,
    pub seconds: f32,
    pub end: String,
    /// How far out the climb camera orbits the body, units (0: none).
    pub camera: f32,
}
impl ScriptOp for StartHang {
    const CAPABILITY: &str = "player";
    const NAME: &str = "start_hang";
    fn bounded(&self) -> bool {
        let StartHang {
            point,
            normal,
            back_off,
            land_in,
            speed,
            slide,
            clear,
            seconds,
            step_rise,
            step_time,
            step_rest,
            step_time_down,
            end,
            camera,
            ..
        } = self;
        finite(point)
            && normal.iter().all(|v| v.is_finite())
            && (normal[0].hypot(normal[1]) - 1.0).abs() < 1e-3
            && [
                back_off,
                land_in,
                speed,
                slide,
                clear,
                seconds,
                step_rise,
                step_rest,
            ]
            .iter()
            .all(|v| v.is_finite() && **v >= 0.0)
            && [step_time, step_time_down]
                .iter()
                .all(|v| v.is_finite() && **v > 0.0)
            && camera.is_finite() && (0.0..=255.0).contains(camera)
            && ["stand", "crouch", "prone", "keep"].contains(&end.as_str())
    }
}

/// Add rounds of `ammo` to a player's reserve (an ammo box), up to the
/// most its magazines carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GiveAmmo {
    pub player: u64,
    pub ammo: String,
    pub rounds: u64,
}
impl ScriptOp for GiveAmmo {
    const CAPABILITY: &str = "player";
    const NAME: &str = "give_ammo";
    fn bounded(&self) -> bool {
        let GiveAmmo { ammo, rounds, .. } = self;
        ammo_name(ammo) && (1..=MAX_AMMO_ROUNDS).contains(rounds)
    }
}

/// Set a player's reserve of `ammo`; `None` never runs out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetReserve {
    pub player: u64,
    pub ammo: String,
    pub rounds: Option<u64>,
}
impl ScriptOp for SetReserve {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_reserve";
    fn bounded(&self) -> bool {
        let SetReserve { ammo, rounds, .. } = self;
        ammo_name(ammo) && rounds.is_none_or(|r| r <= MAX_AMMO_ROUNDS)
    }
}

/// Set the rounds in a player's magazine of `item`, up to its size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetRounds {
    pub player: u64,
    pub item: String,
    pub rounds: u64,
}
impl ScriptOp for SetRounds {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_rounds";
    fn bounded(&self) -> bool {
        let SetRounds {
            item: id, rounds, ..
        } = self;
        item(id) && *rounds <= MAX_AMMO_ROUNDS
    }
}

/// Start reloading the gun in a player's hand, as the light key does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reload {
    pub player: u64,
}
impl ScriptOp for Reload {
    const CAPABILITY: &str = "player";
    const NAME: &str = "reload";
    fn bounded(&self) -> bool {
        true
    }
}

/// Send the image in a player's hand to its state named `state`, as a
/// trigger would: a melee swing with whatever is held, an inspect, a
/// special move a key of the Add-On's starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetImageState {
    pub player: u64,
    pub state: String,
}
impl ScriptOp for SetImageState {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_image_state";
    fn bounded(&self) -> bool {
        !self.state.trim().is_empty()
            && self.state.len() <= 64
            && !self.state.chars().any(char::is_control)
    }
}

/// Take the tool in inventory slot `slot` out (or put tools away with
/// `None`), as the player's own number key would: the one in hand is put
/// down first when its image says so. A rule's swap key between two long
/// arms is this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectTool {
    pub player: u64,
    pub slot: Option<u8>,
}
impl ScriptOp for SelectTool {
    const CAPABILITY: &str = "player";
    const NAME: &str = "select_tool";
    fn bounded(&self) -> bool {
        self.slot.is_none_or(|s| s < 16)
    }
}

/// Use a carried item once without switching to it for good: take it out,
/// pull its trigger until it fires (a thrown grenade, a quick heal), then
/// put the item held before back in hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuickUse {
    pub player: u64,
    pub item: String,
}
impl ScriptOp for QuickUse {
    const CAPABILITY: &str = "player";
    const NAME: &str = "quick_use";
    fn bounded(&self) -> bool {
        item(&self.item)
    }
}

/// Whether the image in a player's hand has ammo (`setImageAmmo`), which
/// its states' `ammo` transitions read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetImageAmmo {
    pub player: u64,
    pub ammo: bool,
}
impl ScriptOp for SetImageAmmo {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_image_ammo";
    fn bounded(&self) -> bool {
        true
    }
}

/// Whether the image in a player's hand is loaded (`setImageLoaded`),
/// which its states' `loaded` and `not_loaded` transitions read: a tool
/// that spins while it works.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetImageLoaded {
    pub player: u64,
    pub loaded: bool,
}
impl ScriptOp for SetImageLoaded {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_image_loaded";
    fn bounded(&self) -> bool {
        true
    }
}

/// Scale the random spread of a player's next shots (`shot.spread` and its
/// stance variants): 1 leaves it, 0 makes shots true, 2 doubles the cone. A
/// rule that models how steady a shooter is sets it as that changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetAimScale {
    pub player: u64,
    pub scale: f32,
}
impl ScriptOp for SetAimScale {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_aim_scale";
    fn bounded(&self) -> bool {
        self.scale.is_finite() && (0.0..=8.0).contains(&self.scale)
    }
}

/// Turn a player's own view by `pitch` degrees up and `yaw` degrees to the
/// right and leave it there: a rifle's recoil climb. The player's game adds
/// it to where they look; nothing pulls it back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KickView {
    pub player: u64,
    pub pitch: f32,
    pub yaw: f32,
}
impl ScriptOp for KickView {
    const CAPABILITY: &str = "player";
    const NAME: &str = "kick_view";
    fn bounded(&self) -> bool {
        [self.pitch, self.yaw].iter().all(|a| a.is_finite() && a.abs() <= 30.0)
    }
}

/// Ease a player's own view toward a world point and hold it there while
/// active: an Add-On drawing their gaze at something (an entity that wants
/// to be looked at), turning it at most `rate` degrees a second. The client
/// recomputes the direction from its own eye each frame, so movement of the eye
/// needs no re-aiming by the host; moving targets require a refreshed point; player input remains active alongside the bounded pull. No point clears it, leaving the
/// view exactly where it is. While active, `grip` scales their look
/// sensitivity — a heavy aim that makes looking away a struggle — and
/// `fov_delta` dollies their camera in or out; both are temporary, restored
/// by the clear with the pull.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SteerView {
    pub player: u64,
    /// Lease duration; refresh before expiry to continue. A clear needs no renewal.
    #[serde(default = "steer_seconds_default")]
    pub seconds: f32,
    /// The world point to draw their gaze toward; `None` clears the pull.
    pub at: Option<[f32; 3]>,
    /// How fast the pull turns the view, degrees a second (0 to 180).
    pub rate: f32,
    /// The look-sensitivity share while the pull is active (0.1 to 1):
    /// below 1 their aim feels heavy, so fighting it off is a struggle;
    /// never less than one tenth of normal. Cleared with the pull.
    #[serde(default = "steer_grip_default")]
    pub grip: f32,
    /// A temporary FOV offset in degrees (-30 to +10) that rides the pull —
    /// negative dollies in for a close-up. Cleared with the pull.
    #[serde(default)]
    pub fov_delta: f32,
}
fn steer_seconds_default() -> f32 { 1.0 }
fn default_enabled() -> bool { true }
fn steer_grip_default() -> f32 {
    1.0
}
impl ScriptOp for SteerView {
    const CAPABILITY: &str = "player";
    const NAME: &str = "steer_view";
    fn bounded(&self) -> bool {
        self.seconds.is_finite() && (0.1..=60.0).contains(&self.seconds)
            && self.at.is_none_or(|p| finite(&p))
            && self.rate.is_finite()
            && (0.0..=180.0).contains(&self.rate)
            && self.grip.is_finite()
            && (0.1..=1.0).contains(&self.grip)
            && self.fov_delta.is_finite()
            && (-30.0..=10.0).contains(&self.fov_delta)
    }
}

/// Put another image in a player's hand, keeping their tool slot
/// (`mountImage`): a scope, a second fire mode. `None` puts back the
/// selected tool's own image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MountImage {
    pub player: u64,
    pub image: Option<String>,
}
impl ScriptOp for MountImage {
    const CAPABILITY: &str = "player";
    const NAME: &str = "mount_image";
    fn bounded(&self) -> bool {
        let MountImage { image, .. } = self;
        image
            .as_deref()
            .is_none_or(|i| bri_package::id::is_content_ref(i, Some("image")))
    }
}

/// Mount an image on a player's body in the emote slot
/// (`%player.emote(%image)`), replacing the emote, pain or flames there:
/// every client plays it, and its states run their commands for the
/// wearer (a heal over time). `None` empties the slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Emote {
    pub player: u64,
    pub image: Option<String>,
    /// `%skipSpam`: without it an image counts toward the player's
    /// emote spam check (more than five quick emotes are dropped), as
    /// the stock emotes do.
    #[serde(default)]
    pub skip_spam: bool,
}
impl ScriptOp for Emote {
    const CAPABILITY: &str = "player";
    const NAME: &str = "emote";
    fn bounded(&self) -> bool {
        let Emote { image, .. } = self;
        image
            .as_deref()
            .is_none_or(|i| bri_package::id::is_content_ref(i, Some("image")))
    }
}

/// Put an image in a worn slot of a player — the off hand (`1`, beside the
/// held tool: an akimbo gun's left, or a kept flashlight) or on the body
/// (`2` or `3`, a flag on the back), tinted with a palette colour
/// (`mountImage(%image, 3)`), or take it off with `None`. In slot 1, with
/// `keep`, the image comes back after every tool switch that empties the
/// hand (an off-hand flashlight stays mounted while they swap tools); in
/// any slot, no other package replaces or takes off a kept image while it is
/// worn (Slayer CTF's
/// `Player::mountImage` and `unMountImage` overrides, which guard the flag).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WearImage {
    pub player: u64,
    pub slot: u8,
    pub image: Option<String>,
    pub paint: Option<u8>,
    #[serde(default)]
    pub keep: bool,
}
impl ScriptOp for WearImage {
    const CAPABILITY: &str = "player";
    const NAME: &str = "mount_image";
    fn bounded(&self) -> bool {
        let WearImage { slot, image, .. } = self;
        (1..=3).contains(slot)
            && image
                .as_deref()
                .is_none_or(|i| bri_package::id::is_content_ref(i, Some("image")))
    }
}

/// Empty a player's hand (`unMountImage(0)`): the tool they held is put
/// away, still in its slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnmountImage {
    pub player: u64,
}
impl ScriptOp for UnmountImage {
    const CAPABILITY: &str = "player";
    const NAME: &str = "unmount_image";
    fn bounded(&self) -> bool {
        true
    }
}

/// A player's body scale (`setScale`, `setPlayerScale`); a new body
/// is full size again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetScale {
    pub player: u64,
    pub scale: f32,
}
impl ScriptOp for SetScale {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_scale";
    fn bounded(&self) -> bool {
        let SetScale { scale, .. } = self;
        scale.is_finite() && SCALE_RANGE.contains(scale)
    }
}

/// Dress a player's Add-On body: a texture in place of each named
/// material's (`skins`) and a drawn size (`scale`, AA's `DrawScale`: what
/// the body collides with and how fast it moves do not change). One body
/// then serves many looks. An empty dress gives the body its own again.
/// Kept across respawns until changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetBodyDress {
    pub player: u64,
    pub dress: bri_content::avatar::Dress,
}
impl ScriptOp for SetBodyDress {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_body_dress";
    fn bounded(&self) -> bool {
        self.dress.valid()
    }
}

/// Bound how far a player's arms and head follow their look
/// (`setLookLimits(%up, %down)`), as `[down, up]` positions from 0
/// (all the way up) to 1, or `None` for the whole range. A new body
/// looks freely again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetLookLimits {
    pub player: u64,
    pub limits: Option<[f32; 2]>,
}
impl ScriptOp for SetLookLimits {
    const CAPABILITY: &str = "player";
    const NAME: &str = "set_look_limits";
    fn bounded(&self) -> bool {
        let SetLookLimits { limits, .. } = self;
        limits.is_none_or(|[down, up]| (0.0..=1.0).contains(&down) && (0.0..=1.0).contains(&up))
    }
}

/// Fly a player's camera along knots (`setControlObject(pathCamera)`),
/// their body standing still, or with `None` hand control back. The
/// package's `on_path_node` hears each knot reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowPath {
    pub player: u64,
    pub knots: Option<Vec<PathKnot>>,
}
impl ScriptOp for FollowPath {
    const CAPABILITY: &str = "player";
    const NAME: &str = "follow_path";
    fn bounded(&self) -> bool {
        let FollowPath { knots, .. } = self;
        knots.as_ref().is_none_or(|k| {
            (1..=MAX_PATH_KNOTS).contains(&k.len())
                && k.iter().all(|k| {
                    finite(&k.at)
                        && k.yaw.is_finite()
                        && k.pitch.is_finite()
                        && k.pitch.abs() <= std::f32::consts::FRAC_PI_2
                        && (0.1..=1000.0).contains(&k.speed)
                })
        })
    }
}

/// Give a player a free camera from where their camera is
/// (`Camera::setMode("Observer")`), or an orbit around a point
/// (`setOrbitPointMode`); a frozen [`Op::OrbitCamera`]'s `None` hands
/// control back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub player: u64,
    pub camera: CameraOp,
}
impl ScriptOp for Camera {
    const CAPABILITY: &str = "player";
    const NAME: &str = "orbit_point";
    fn bounded(&self) -> bool {
        let Camera { camera, .. } = self;
        match camera {
            CameraOp::Free => true,
            CameraOp::Point { at, distance } => finite(at) && ORBIT_DISTANCES.contains(distance),
            CameraOp::Object { distance, .. } => ORBIT_DISTANCES.contains(distance),
        }
    }
}

/// Give a player an orbit camera around a player's body (v20's
/// `setOrbitMode` and `setControlObject(camera)`), or (`None`) their
/// body back from the kind of camera `body` names. One seam for both
/// of v20's uses: Throwing's held player, whose click still acts, and
/// a rule's `watch`, whose body freezes and whose keys go to the rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrbitCamera {
    pub player: u64,
    pub body: OrbitBody,
    pub orbit: Option<Orbit>,
}
impl ScriptOp for OrbitCamera {
    const CAPABILITY: &str = "player";
    const NAME: &str = "orbit_camera";
    fn bounded(&self) -> bool {
        let OrbitCamera {
            player,
            body,
            orbit,
        } = self;
        orbit.is_none_or(|o| o.valid() && (o.target != *player || *body == OrbitBody::Frozen))
    }
}
/// The fixed view of a locked camera (`lock_camera`; V21's
/// Event_Camera_Control `setCameraBrick`): the eye sits at `at`, looking at
/// `look_at`, and neither moves until it is taken back.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LockedView {
    pub at: [f32; 3],
    pub look_at: [f32; 3],
}
impl LockedView {
    pub fn valid(&self) -> bool {
        finite(self.at.as_slice()) && finite(self.look_at.as_slice())
    }
}
/// Lock a player's camera at [`LockedView::at`], looking at
/// [`LockedView::look_at`] (V21's Event_Camera_Control): the body stands
/// still and takes no moves, as a rule's frozen orbit does. `None` hands
/// control back to the body - or the corpse camera while dead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockedCamera {
    pub player: u64,
    pub view: Option<LockedView>,
}
impl ScriptOp for LockedCamera {
    const CAPABILITY: &str = "player";
    const NAME: &str = "lock_camera";
    fn bounded(&self) -> bool {
        self.view.as_ref().is_none_or(LockedView::valid)
    }
}

/// Kick a player's real view (`HumanController.ClientStartViewShake`): the
/// look turns out along `direction` (radians in the view plane, 0 up and
/// pi/2 across) up to `max`, bounces back at half the speed and settles
/// where it has come back to `min`, so a hit leaves the aim a little off.
/// `rate` is radians a second. Peaks may reach a quarter turn; the client
/// runs the kick and clamps the resulting pitch to its ordinary look limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewShake {
    pub player: u64,
    pub direction: f32,
    pub min: f32,
    pub max: f32,
    pub rate: f32,
}
impl ScriptOp for ViewShake {
    const CAPABILITY: &str = "player";
    const NAME: &str = "view_shake";
    fn bounded(&self) -> bool {
        let ViewShake { direction, min, max, rate, .. } = self;
        [direction, min, max, rate].iter().all(|v| v.is_finite())
            && direction.abs() <= 100.0
            && (-1.0..=1.0).contains(min)
            && (0.0..=std::f32::consts::FRAC_PI_2).contains(max)
            && (0.01..=100.0).contains(&rate.abs())
    }
}

/// Shake a player's camera and nothing else (`camera_shake`): each frame the
/// view is moved a random way up to `translation` units in its own plane and
/// turned a random way up to `rotation` radians, the share of both fading over
/// `seconds` as `1 - (1 - left)^hold` of the time left (1 a straight fade, more
/// holds the shake before it drops). The aim, the body and everyone else's view
/// are untouched, unlike `view_shake`. Presentation only; the client runs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraShake {
    pub player: u64,
    pub translation: f32,
    pub rotation: f32,
    pub seconds: f32,
    pub hold: f32,
}
impl ScriptOp for CameraShake {
    const CAPABILITY: &str = "player";
    const NAME: &str = "camera_shake";
    fn bounded(&self) -> bool {
        (0.0..=4.0).contains(&self.translation)
            && (0.0..=0.5).contains(&self.rotation)
            && (0.05..=10.0).contains(&self.seconds)
            && (1.0..=8.0).contains(&self.hold)
    }
}

/// Scale a player's velocity: the horizontal part by `horizontal`, the
/// vertical part by `vertical` (both 0 to 2). A jump that takes some of its
/// run with it, as AA's `DoJump` slows a hopper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleVelocity {
    pub player: u64,
    pub horizontal: f32,
    pub vertical: f32,
}
impl ScriptOp for ScaleVelocity {
    const CAPABILITY: &str = "player";
    const NAME: &str = "scale_velocity";
    fn bounded(&self) -> bool {
        let ScaleVelocity { horizontal, vertical, .. } = self;
        [horizontal, vertical].iter().all(|v| v.is_finite() && (0.0..=2.0).contains(*v))
    }
}

#[cfg(test)]
mod speed_modifier_tests {
    use super::*;
    #[test]
    fn keys_are_short_lowercase_names_and_shares_are_bounded() {
        assert!(speed_key_ok("prone_lock") && speed_key_ok("movement2"));
        for bad in ["", "Prone", "a b", "a-b", &"k".repeat(33)] {
            assert!(!speed_key_ok(bad), "{bad:?}");
        }
        let op = |key: &str, scale: f32| SetSpeedModifier { player: 1, key: key.into(), scale }.bounded();
        assert!(op("lock", 0.0) && op("lock", 4.0));
        assert!(!op("lock", 4.5) && !op("lock", -0.1) && !op("lock", f32::NAN) && !op("Lock", 1.0));
    }
}

#[cfg(test)]
mod steer_view_tests {
    use super::*;
    #[test]
    fn rate_grip_and_fov_delta_are_bounded() {
        let op = |rate: f32, grip: f32, fov: f32| {
            SteerView { player: 1, seconds: 1.0, at: Some([0.0; 3]), rate, grip, fov_delta: fov }.bounded()
        };
        assert!(op(45.0, 1.0, 0.0));
        assert!(op(6.0, 0.35, -18.0));
        assert!(op(45.0, 0.1, 0.0) && op(45.0, 0.24, 0.0));   // the floor is one tenth
        assert!(!op(180.1, 1.0, 0.0) && !op(-0.1, 1.0, 0.0) && !op(f32::NAN, 1.0, 0.0));
        assert!(!op(45.0, 0.09, 0.0) && !op(45.0, 1.01, 0.0) && !op(45.0, f32::NAN, 0.0));
        assert!(!op(45.0, 1.0, -30.1) && !op(45.0, 1.0, 10.1) && !op(45.0, 1.0, f32::INFINITY));
    }
}
