//! Versioned native weapon content. No legacy parser is linked into this crate.
use anyhow::{Context, Result, ensure};
use bri_console::Clamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub mod brick_audio;
pub mod debris;
mod merge;
pub mod muzzle;
mod references;
pub use references::{Reference, add_on_of};
pub mod rotation;
pub mod settings;
pub mod testing;
pub use merge::{resource_root, sound_root};
pub mod runtime;
pub use runtime::*;
pub use settings::Binding;
/// 3 adds explosion vertical impulse and per-type vehicle damage scale.
/// 4 declares stock script behaviour in data (`Image::on_fire`,
/// `Image::sport`, `ProjectileDef::sport_hit`, `ProjectileDef::turns_into`).
pub const SCHEMA: u32 = 5;

/// A weapons pack written for another version of the game. Shown to a
/// player it says so plainly ([`std::fmt::Display`]); [`Self::developer`]
/// says how to rebuild it, for `--check` and the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtherSchema {
    pub found: u32,
}
impl OtherSchema {
    /// The schema, and the command that regenerates the packs.
    pub fn developer(&self) -> String {
        format!(
            "Unknown weapon schema {} (this build reads {SCHEMA}): regenerate the packs with `python tools/bootstrap.py --rebuild weapons --rebuild item_presentation`, which also rebuilds the bundled Add-Ons",
            self.found
        )
    }
    /// The developer line for `error`, when a pack of another schema
    /// caused it.
    pub fn developer_of(error: &anyhow::Error) -> Option<String> {
        error
            .chain()
            .find_map(|e| e.downcast_ref::<Self>())
            .map(Self::developer)
    }
}
impl std::fmt::Display for OtherSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.found < SCHEMA {
            "made for an older version of the game; reinstall it or get an updated copy"
        } else {
            "made for a newer version of the game; update the game to use it"
        })
    }
}
impl std::error::Error for OtherSchema {}
pub const TICK_HZ: u32 = 120;
/// Authored DTS object bounds converted offline to native coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ItemBounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}
impl ItemBounds {
    /// Half a unit each way: the stand-in box for an item whose model gave
    /// no bounds (an Add-On item with no art, or one imported without its
    /// item physics), so a gap in presentation never refuses the item.
    pub const FALLBACK: Self = Self {
        min: [-0.25; 3],
        max: [0.25; 3],
    };
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (0..3).all(|a| self.min[a].is_finite()
                && self.max[a].is_finite()
                && self.min[a] <= self.max[a]
                && self.min[a].abs() <= 1000.
                && self.max[a].abs() <= 1000.),
            "Invalid authored item bounds"
        );
        Ok(())
    }
    pub fn transformed(&self, position: glam::Vec3, rotation: glam::Quat) -> Self {
        let mut min = glam::Vec3::splat(f32::INFINITY);
        let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
        for bits in 0..8 {
            let p = glam::Vec3::from_array(std::array::from_fn(|axis| {
                if bits & (1 << axis) == 0 {
                    self.min[axis]
                } else {
                    self.max[axis]
                }
            }));
            let p = position + rotation * p;
            min = min.min(p);
            max = max.max(p);
        }
        Self {
            min: min.to_array(),
            max: max.to_array(),
        }
    }
    /// Depth of a rotated box's lowest corner below its centre.
    pub fn lowest(half: glam::Vec3, rotation: glam::Quat) -> f32 {
        let m = glam::Mat3::from_quat(rotation);
        (m.row(1).abs() * half).element_sum()
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        (0..3).all(|a| self.min[a] <= other.max[a] && self.max[a] >= other.min[a])
    }
}
pub fn native_id(kind: &str, name: &str) -> String {
    format!("v20.{kind}.{}", name.to_ascii_lowercase())
}
/// `setSprayCanColor` copies each `bluePaint*` datablock as
/// `color<N>Paint*` for palette index N. Effects carry that name so the
/// presentation tints the blue can's particles with the palette colour.
pub fn paint_effect(definition: &str, paint: Option<u8>) -> String {
    match (paint, definition.get(..9)) {
        (Some(paint), Some(prefix)) if prefix.eq_ignore_ascii_case("bluepaint") => {
            format!("color{paint}Paint{}", &definition[9..])
        }
        _ => definition.to_owned(),
    }
}
/// Inverse of [`paint_effect`]: the palette index and the `bluePaint*` base.
pub fn paint_effect_base(definition: &str) -> Option<(u8, String)> {
    let rest = definition
        .get(..5)?
        .eq_ignore_ascii_case("color")
        .then(|| &definition[5..])?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let paint = rest[..digits].parse().ok()?;
    let suffix = rest[digits..]
        .get(..5)?
        .eq_ignore_ascii_case("paint")
        .then(|| &rest[digits + 5..])?;
    Some((paint, format!("bluePaint{suffix}")))
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    pub path: String,
    pub sha256: String,
    pub line: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Definition {
    pub name: String,
    pub class: String,
    pub parent: Option<String>,
    pub source: Evidence,
    pub fields: BTreeMap<String, String>,
}
/// What a state holds still in its holder ([`State::lock`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lock {
    /// The holder does not walk.
    pub movement: bool,
    /// The holder's view does not turn.
    pub look: bool,
}
impl Lock {
    pub fn is_none(&self) -> bool {
        !self.movement && !self.look
    }
}
/// One state of an image's state machine (`stateName[i]` and its fields).
/// Every field may be left out of `weapons.json`: an Add-On writes only
/// what it uses.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default = "State::authored")]
pub struct State {
    pub name: String,
    pub ticks: u32,
    pub wait: bool,
    pub allow_change: bool,
    pub timeout: Option<usize>,
    pub down: Option<usize>,
    pub up: Option<usize>,
    pub ammo: Option<usize>,
    pub no_ammo: Option<usize>,
    /// The archetype laid over the holder's body while the image is in this
    /// state, in place of the image's own `stance` for that body: the
    /// movement set of a grenade in hand, then of one with its pin pulled.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stance: BTreeMap<String, String>,
    /// What the holder cannot do while the image is in this state: the
    /// walk and the look both held still for a charge's pull.
    #[serde(default, skip_serializing_if = "Lock::is_none")]
    pub lock: Lock,
    /// Where the state goes while the image in hand is loaded or not
    /// (`stateTransitionOnLoaded`, `stateTransitionOnNotLoaded`), which a
    /// rule sets with `set_image_loaded` (v20's `setImageLoaded`). Checked
    /// before ammo, as `ShapeBase::updateImageState` does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loaded: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_loaded: Option<usize>,
    /// Where the state goes while its holder aims the image (the right
    /// button of a [`Zoom::on_jet`] image) or does not: an aim down sights
    /// raising its sight picture, and lowering it again. Checked after
    /// `loaded`, before ammo and the trigger, so a state that sets one
    /// leaves at once when the holder's aim matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aimed: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_aimed: Option<usize>,
    /// What the image's `spin` sequence does in this state
    /// (`stateSpinThread`).
    #[serde(skip_serializing_if = "Spin::is_keep")]
    pub spin: Spin,
    pub script: String,
    pub sequence: String,
    /// The holder's arm animation (thread 2) played on entering the state,
    /// as v20 scripts did with `playThread(2, armAttack)` in `onPreFire`:
    /// `armattack` for a swing, `root` to stop.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub arm: String,
    /// `arm` plays as the state is entered from another, not again each
    /// time it times out into itself: a script that guarded its
    /// `playThread` with a flag it then cleared (the molotov's
    /// `getImageAmmo` in `onArmed`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub arm_once: bool,
    /// The arms held up in this state, (right, left), where a script raised
    /// them on thread 1 and they stay up into the states after (the
    /// football's `onCharge` plays `playThread(1, armReadyRight)` and its
    /// `onFire` lowers them). None follows the image's `arm_ready` and
    /// `both_arms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised_arms: Option<(bool, bool)>,
    /// The holder's thread-3 animation played on entering the state, as
    /// v20 scripts' `playThread(3, shiftLeft)`: the other arm's move, a
    /// gesture over whatever thread 2 plays; `root` stops it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub gesture: String,
    pub sound: String,
    pub emitter: String,
    pub emitter_node: String,
    pub emitter_seconds: f32,
    pub eject_shell: bool,
    /// Entering the state shows the image's `screen_flash` to its holder,
    /// in first person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen_flash: bool,
    /// After the image rests in this state for a random while, it goes to
    /// another ([`Fidget`]): a weapon's idle fidget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fidget: Option<Fidget>,
    /// What happens a while after the state is entered, as v20 scripts
    /// scheduled it by hand (`%obj.schedule(450, "playThread", 2, plant)`,
    /// `schedule(650, 0, serverPlay3D, ...)`): up to 16, each played even
    /// if the state has moved on, as a scheduled call was.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<Cue>,
}
/// One of a [`State`]'s timed cues: an animation on one of the holder's
/// threads, a sound where the holder was as the state began, or both.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    /// Milliseconds after the state is entered, up to 10000.
    #[serde(default)]
    pub after_ms: u32,
    /// The holder's animation thread, 0 to 3, playing `sequence`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sequence: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sound: String,
    /// The image throws its shell (casing) at this time, in place of at the
    /// state's start (`eject_shell`): where the clip ejects it
    /// (`AnimNotify_ShellEject`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub eject_shell: bool,
}
impl Cue {
    /// The most cues a state has.
    pub const MAX: usize = 16;
    /// The longest wait, in milliseconds.
    pub const MAX_AFTER_MS: u32 = 10_000;
    fn validate(&self) -> Result<()> {
        ensure!(
            self.after_ms <= Self::MAX_AFTER_MS
                && self.thread.is_none_or(|t| t <= 3)
                && self.thread.is_some() != self.sequence.is_empty()
                && is_sequence_name(&self.sequence)
                && (self.thread.is_some() || !self.sound.is_empty() || self.eject_shell),
            "Invalid state cue: up to {} ms, thread 0 to 3 with a sequence, a sound, or a shell ejected",
            Self::MAX_AFTER_MS
        );
        Ok(())
    }
    /// Ticks (120 a second) from the state's start, rounded up.
    pub fn ticks(&self) -> u64 {
        (u64::from(self.after_ms) * 120).div_ceil(1000)
    }
}
/// An image's spin thread (`stateSpinThread`): its `spin` sequence played
/// under the state's own, at a speed the state sets. Presentation only;
/// each game works it out from the state the image is in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spin {
    /// Leave it as the last state did (v20's `Ignore`).
    #[default]
    Keep,
    /// Stop where it is.
    Stop,
    /// Speed up from still to full over the state's timeout.
    SpinUp,
    /// Slow from full to still over the state's timeout.
    SpinDown,
    FullSpeed,
}
impl Spin {
    fn is_keep(&self) -> bool {
        *self == Self::Keep
    }
    /// The spin's speed, 0 to 1, `elapsed` of `timeout` seconds into a
    /// state, from the speed it had on entering; `None` keeps it.
    pub fn speed(self, elapsed: f64, timeout: f64, entered: f64) -> f64 {
        let through = if timeout > 0. {
            (elapsed / timeout).clamped(0., 1.)
        } else {
            1.
        };
        match self {
            Self::Keep => entered,
            Self::Stop => 0.,
            Self::SpinUp => through,
            Self::SpinDown => 1. - through,
            Self::FullSpeed => 1.,
        }
    }
}
/// [`State::fidget`]: once the image has been in the state for a random time
/// in `seconds`, it enters state `to`, unless the draw falls under `skip`,
/// which draws a new time instead. Any other transition out of the state
/// (the trigger, a timeout) comes first and ends the wait. Halo's rifle waits
/// 10 to 15 seconds, skips a quarter of the draws, and plays its posing clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fidget {
    /// The shortest and longest wait, seconds (0.1 to 3600).
    pub seconds: [f32; 2],
    /// The state it goes to, by index.
    pub to: usize,
    /// The share of draws that skip the fidget (0 to 0.95).
    #[serde(default)]
    pub skip: f32,
}
impl Fidget {
    pub fn valid(&self) -> bool {
        let [low, high] = self.seconds;
        low.is_finite()
            && high.is_finite()
            && (0.1..=3600.0).contains(&low)
            && (low..=3600.0).contains(&high)
            && self.skip.is_finite()
            && (0.0..=0.95).contains(&self.skip)
    }
}
impl State {
    /// What a field left out of `weapons.json` means: v20's
    /// `ShapeBaseImageData` defaults, which wait for their timeout and let
    /// the holder switch items.
    pub fn authored() -> Self {
        Self {
            wait: true,
            allow_change: true,
            ..Self::default()
        }
    }
}
fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn zero3(v: &[f32; 3]) -> bool {
    *v == [0.0; 3]
}
/// [`Image::screen_flash`]: a picture added to the screen's light (drawn
/// additively) where the gun's flash is, for `seconds`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenFlash {
    /// A PNG named without `.png`, relative to the folder `weapons.json` is
    /// in (as a scope's `overlay`).
    pub texture: String,
    /// Where its middle lies, as offsets from the screen's middle in
    /// fractions of the screen's width and height (-1 to 1).
    pub center: [f32; 2],
    /// Its size as a multiple of its own pixels on a screen 640 wide,
    /// growing with the screen's width.
    pub scale: f32,
    /// How long it shows, seconds.
    pub seconds: f32,
    /// Each showing is turned over, left to right and top to bottom, at
    /// random.
    #[serde(default)]
    pub flip: bool,
}
impl ScreenFlash {
    pub fn validate(&self) -> std::result::Result<(), String> {
        let t = &self.texture;
        if t.is_empty()
            || t.len() > 128
            || t.starts_with('/')
            || t.contains(':')
            || t.contains('\\')
            || t.split('/').any(|part| part == ".." || part.is_empty())
        {
            return Err("texture: a PNG path inside the Add-On, without .png".into());
        }
        if !self.center.iter().all(|v| v.is_finite() && v.abs() <= 1.) {
            return Err("center: -1 to 1".into());
        }
        if !(self.scale.is_finite() && (0.01..=16.).contains(&self.scale)) {
            return Err("scale: 0.01 to 16".into());
        }
        if !(self.seconds.is_finite() && (0.001..=2.).contains(&self.seconds)) {
            return Err("seconds: 0.001 to 2".into());
        }
        Ok(())
    }
}
/// Where a scope picture sits on screen ([`Zoom::overlay_fit`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayFit {
    /// Fitted to the screen's height and centred, the rest of the screen black.
    #[default]
    HeightBlack,
    /// Fitted to the screen's height and centred, the world showing either side.
    Height,
    /// Stretched over the whole screen, whatever its shape.
    Stretch,
}
impl OverlayFit {
    fn is_default(&self) -> bool {
        *self == Self::HeightBlack
    }
}
/// Aiming with an image: the view zooms to `fov` while the zoom key is
/// held (and, with `on_jet`, while jet, the right mouse button, is held).
/// Presentation only: each player's own game zooms its own view, draws
/// its own scope and moves its own aim, so none of it costs bandwidth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    /// Horizontal field of view while aiming, 5 to 85 degrees.
    pub fov: f32,
    /// A magnification in place of `fov` for the first aim step, 1.05 to 16:
    /// the view zooms to this many times the view the player has when not
    /// aiming, by tangent (a 2 narrows 90 degrees to 53.1 and 70 to 38.6), as a
    /// weapon's zoom range does. `fov` stays as the fallback and must still be
    /// valid; `levels` keep their own fixed fields of view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnification: Option<f32>,
    /// Image states that permit visual aiming. Omitted allows every state;
    /// an explicit empty list allows none. Names match ASCII case-insensitively.
    /// This never changes trigger eligibility or the right button's jet ownership.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_states: Option<Vec<String>>,
    /// The right mouse button aims too (aim down sights). The holder jets
    /// as well unless `jets` is false or their body cannot jet.
    #[serde(default)]
    pub on_jet: bool,
    /// With `on_jet`, whether pressing jet also jets. `false` makes the
    /// right mouse button the scope's alone while the weapon is in hand;
    /// the holder jets again when they put it away.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub jets: bool,
    /// The game's crosshair shows while aiming (a scope draws its own).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub crosshair: bool,
    /// Aiming switches a third-person view to first person until released.
    #[serde(default)]
    pub first_person: bool,
    /// Further magnifications the mouse wheel steps through while aiming,
    /// each a narrower field of view than the one before (up to
    /// [`Zoom::MAX_LEVELS`], 5 to 85 degrees): rolled forward zooms in,
    /// back zooms out, and the wheel does not change tools meanwhile. The
    /// step taken is kept while the weapon stays in hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<f32>,
    /// Mouse look speed while aiming, as a multiple of the player's own.
    /// Look already slows as the view narrows (v20 scales it by the field
    /// of view), so 1 keeps that feel; 0.1 to 4.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub sensitivity: f32,
    /// A scope's picture, drawn over the whole screen while aiming in
    /// first person: a PNG named without `.png`, relative to the folder
    /// `weapons.json` is in (as an item's `icon`), transparent where the
    /// lens shows the world. It is fitted to the screen's height and
    /// centred, the rest of the screen is black, and the weapon itself is
    /// not drawn while it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<String>,
    /// How `overlay` is laid out on screens wider than its picture.
    #[serde(default, skip_serializing_if = "OverlayFit::is_default")]
    pub overlay_fit: OverlayFit,
    /// The aim drifting while aiming: a steady figure of eight, as a
    /// marksman's breathing moves a scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sway: Option<Sway>,
    /// The sound of breath while aiming: the owner hears `exhale` and
    /// `inhale` alternate every half `period` (AA's `BreatheCycle`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breath: Option<Breath>,
    /// Aiming through the weapon's own sights: the held model, in the eye's
    /// frame, moves to `sights` over its `seconds` as the aim comes up and
    /// back as it goes, while the view zooms to `fov` and the weapon and
    /// its flash stay drawn (a model with real iron sights, no `overlay`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sights: Option<Sights>,
    /// The horizontal field of view the held image is drawn with at each
    /// aim step ([`Image::first_person_view`]'s `horizontal_fov` the rest of
    /// the time): the first for `fov`, then one per entry of `levels`, the
    /// last repeating for steps beyond the list. The world narrows as the
    /// aim comes up while the image keeps its own field, so a scope does not
    /// magnify the gun; the image's field moves between the two with the
    /// world's. 1 to 150 degrees; images without a `first_person_view` are
    /// drawn in the world's own and are unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_fov: Vec<f32>,
    /// The view jumps to the aim's field of view and back with no ease (a
    /// scope that snaps into place, AA's `bInstantZoom`). The held image's
    /// own `sights` motion keeps its `seconds`.
    #[serde(default)]
    pub instant: bool,
}
/// A point in a model node's own frame ([`Image::first_person_offsets`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeOffset {
    /// Moved by this much, world units.
    #[serde(default)]
    pub offset: [f32; 3],
    /// Turned by this much, Euler degrees in x, y, z order.
    #[serde(default)]
    pub rotation_degrees: [f32; 3],
}
impl NodeOffset {
    fn valid(&self) -> bool {
        self.offset.iter().all(|v| v.is_finite() && v.abs() <= 100.)
            && self.rotation_degrees.iter().all(|v| v.is_finite())
    }
}
/// Where the held model sits to look down its sights ([`Zoom::sights`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sights {
    /// Moved by this much in the view's frame (x right, y up, -z ahead), world units.
    #[serde(default)]
    pub offset: [f32; 3],
    /// Turned by this much about the eye, Euler degrees in x, y, z order.
    #[serde(default)]
    pub rotation_degrees: [f32; 3],
    /// Seconds to bring the weapon up to the sights, and back: 0 to 5.
    pub seconds: f32,
}
impl Sights {
    fn validate(&self) -> std::result::Result<(), String> {
        let ok = self.offset.iter().all(|v| v.is_finite() && v.abs() <= 10.)
            && self
                .rotation_degrees
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 180.)
            && self.seconds.is_finite()
            && (0. ..=5.).contains(&self.seconds);
        if ok {
            Ok(())
        } else {
            Err("sights: offset within 10, rotation within 180 degrees, seconds 0 to 5".into())
        }
    }
}
/// Breathing sounds while aiming ([`Zoom::breath`]): sound profile names,
/// heard only by the player aiming.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breath {
    pub exhale: String,
    pub inhale: String,
    /// Seconds for one breath out and in, 1 to 30.
    #[serde(default = "Breath::default_period")]
    pub period: f32,
}
impl Breath {
    fn default_period() -> f32 {
        std::f32::consts::TAU
    }
    fn validate(&self) -> std::result::Result<(), String> {
        let name = |s: &String| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        if !(name(&self.exhale) && name(&self.inhale)) {
            return Err("breath: exhale and inhale name sound profiles".into());
        }
        if !(self.period.is_finite() && (1.0..=30.0).contains(&self.period)) {
            return Err("breath: period 1 to 30 seconds".into());
        }
        Ok(())
    }
}
impl Zoom {
    pub const MAX_LEVELS: usize = 8;
    /// The field of view at wheel step `level` (0 is `fov`), clamped to the
    /// steps there are.
    pub fn level_fov(&self, level: usize) -> f32 {
        match level.min(self.levels.len()) {
            0 => self.fov,
            n => self.levels[n - 1],
        }
    }
    /// The held image's field of view at wheel step `level`
    /// ([`Self::model_fov`]), or none when the aim sets none.
    pub fn model_fov_at(&self, level: usize) -> Option<f32> {
        self.model_fov
            .get(level)
            .or_else(|| self.model_fov.last())
            .copied()
    }
    /// [`Self::level_fov`], with a `magnification` applied to the field of
    /// view `unzoomed` the player has when not aiming.
    pub fn level_fov_from(&self, level: usize, unzoomed: f32) -> f32 {
        match (level.min(self.levels.len()), self.magnification) {
            (0, Some(m)) if m.is_finite() && m > 0.0 && unzoomed.is_finite() => {
                2.0 * ((unzoomed.to_radians() / 2.0).tan() / m)
                    .atan()
                    .to_degrees()
            }
            _ => self.level_fov(level),
        }
    }
    /// Whether a known current image state allows visual aiming. Restricted
    /// profiles with no current state fail closed; an omitted list is legacy.
    pub fn allows_state(&self, state: Option<&str>) -> bool {
        self.allowed_states.as_ref().is_none_or(|allowed| {
            state.is_some_and(|state| allowed.iter().any(|name| name.eq_ignore_ascii_case(state)))
        })
    }
    pub fn validate(&self) -> std::result::Result<(), String> {
        let fov = |f: f32| f.is_finite() && (5.0..=85.0).contains(&f);
        if !fov(self.fov) {
            return Err("fov 5 to 85 degrees".into());
        }
        if self.levels.len() > Self::MAX_LEVELS
            || !self.levels.iter().all(|f| fov(*f))
            || !std::iter::once(self.fov)
                .chain(self.levels.iter().copied())
                .zip(self.levels.iter().copied())
                .all(|(wider, narrower)| narrower < wider)
        {
            return Err(format!(
                "levels: up to {} fields of view, 5 to 85 degrees, each narrower than the last",
                Self::MAX_LEVELS
            ));
        }
        if self.model_fov.len() > Self::MAX_LEVELS + 1
            || !self
                .model_fov
                .iter()
                .all(|f| f.is_finite() && (1.0..=150.0).contains(f))
        {
            return Err(format!(
                "model_fov: up to {} fields of view, 1 to 150 degrees",
                Self::MAX_LEVELS + 1
            ));
        }
        if self
            .magnification
            .is_some_and(|m| !(m.is_finite() && (1.05..=16.0).contains(&m)))
        {
            return Err("magnification 1.05 to 16".into());
        }
        if !(self.sensitivity.is_finite() && (0.1..=4.0).contains(&self.sensitivity)) {
            return Err("sensitivity 0.1 to 4".into());
        }
        if let Some(o) = &self.overlay
            && (o.is_empty()
                || o.len() > 128
                || o.starts_with('/')
                || o.contains(':')
                || o.contains('\\')
                || o.split('/').any(|part| part == ".." || part.is_empty()))
        {
            return Err("overlay: a PNG path inside the Add-On, without .png".into());
        }
        if let Some(states) = &self.allowed_states {
            if states.len() > 64 {
                return Err("allowed_states: at most 64 image states".into());
            }
            for (index, name) in states.iter().enumerate() {
                if name.trim().is_empty()
                    || name.len() > 128
                    || !name.is_ascii()
                    || name.bytes().any(|byte| byte.is_ascii_control())
                    || states[..index]
                        .iter()
                        .any(|prior| prior.eq_ignore_ascii_case(name))
                {
                    return Err(
                        "allowed_states: unique nonempty ASCII state names, at most 128 bytes each"
                            .into(),
                    );
                }
            }
        }
        if let Some(s) = &self.sway {
            s.validate()?;
        }
        if let Some(b) = &self.breath {
            b.validate()?;
        }
        if let Some(s) = &self.sights {
            s.validate()?;
        }
        Ok(())
    }
}
/// How far and how fast an aim sways ([`Zoom::sway`]). The drift is a
/// Lissajous figure of eight, `degrees` across and half as high, once
/// round every `seconds`: the same path on every machine, eased in as
/// the player aims and out as they stop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sway {
    /// How far the aim drifts each side, 0 to 5 degrees.
    pub degrees: f32,
    /// Seconds for one round of the figure of eight, 0.5 to 30.
    pub seconds: f32,
    /// The drift while crouched, as a multiple of standing's: 0 steadies
    /// the aim completely, 1 not at all.
    #[serde(default = "Sway::crouched_default")]
    pub crouched: f32,
    /// The drift while walking or in the air, as a multiple of standing
    /// still's, 1 to 4.
    #[serde(default = "Sway::moving_default")]
    pub moving: f32,
}
impl Sway {
    fn crouched_default() -> f32 {
        0.35
    }
    fn moving_default() -> f32 {
        2.0
    }
    fn validate(&self) -> std::result::Result<(), String> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if within(self.degrees, 0.0, 5.0)
            && within(self.seconds, 0.5, 30.0)
            && within(self.crouched, 0.0, 1.0)
            && within(self.moving, 1.0, 4.0)
        {
            Ok(())
        } else {
            Err("sway: degrees 0 to 5, seconds 0.5 to 30, crouched 0 to 1, moving 1 to 4".into())
        }
    }
    /// The drift `(yaw, pitch)` in radians at `phase` rounds into the
    /// figure of eight, before any easing: `degrees` side to side, half as
    /// far up and down at twice the rate.
    pub fn offset(&self, phase: f64) -> (f32, f32) {
        let a = (self.degrees as f64).to_radians();
        let t = phase * std::f64::consts::TAU;
        ((a * t.sin()) as f32, (0.5 * a * (2.0 * t).sin()) as f32)
    }
}
fn one() -> f32 {
    1.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
/// A sound an Add-On's weapons pack ships: state `sound` fields and rules
/// name it by its key, like a v20 `AudioProfile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundDef {
    /// A `.wav` or `.ogg` file, relative to the folder `weapons.json` is in.
    pub file: String,
    /// Explicit authored distances. Ambient playback preserves these instead
    /// of synthesizing a reference distance from its legacy range argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial: Option<SoundSpatial>,
    /// Optional acoustic intent; absent sounds do not follow shelter blending.
    /// Ordinary positional obstruction remains independent of this choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<SoundEnvironment>,
    /// Optional weighted choices of other, single-clip profiles in this pack.
    /// Chosen once per one-shot playback. `file` remains the authored fallback.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<SoundVariant>,
    /// 0 to 1.
    #[serde(default = "full_volume")]
    pub volume: f32,
    /// Plays until its state ends (a charging hum), rather than once.
    #[serde(default)]
    pub looping: bool,
    /// PCM intro once, then loop from this offset until released.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sustain: Option<SustainDef>,
    /// Heard only by the player who caused it, at their ears (a reload
    /// click), rather than by everyone near where it happens.
    #[serde(default)]
    pub local: bool,
    /// A music track for rules' `play_music`: heard at the ears under the
    /// Music volume, streamed as it plays, and up to 10 minutes long
    /// rather than 30 seconds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub music: bool,
    /// `file` is not downloaded with the package at join; a player who
    /// plays it fetches the file from the server holding it, just before
    /// playing. Only meaningful for `music` tracks so far.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stream_only: bool,
    /// Content-root-relative directory of the package holding `file`, set
    /// when packs are merged; None is this pack's own directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// `file` is a file of the installed game, by its v20 path
    /// (`base/data/sound/vehicleExplosion.wav`), as an Add-On's
    /// `AudioProfile` may name one: it plays the game's own copy, so the
    /// Add-On ships none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stock: bool,
    /// How long the clip plays, in seconds, for rules' `sound_seconds`
    /// (a line of speech that must finish before the next). The Add-On
    /// check compares it with the file and refuses a different length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundSpatial {
    pub reference_distance: f32,
    pub max_distance: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundEnvironment {
    Exterior,
    Interior,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SustainDef {
    pub loop_start_seconds: f32,
    pub attack_seconds: f32,
    pub release_seconds: f32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundVariant {
    pub profile: String,
    pub weight: f32,
}
/// How bots use an image (`Image::bot`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotUse {
    #[serde(default)]
    pub fire: BotFire,
    /// How far it reaches, in units, when its projectile does not say
    /// (or it has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<f32>,
    /// Closest it is used from: nearer, a bot gives ground. Without, a
    /// bot keeps clear of its splash (a tool that reaches and holds, such
    /// as the Gravity Gun, grabs from right up close).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<f32>,
    /// Grounded mechanics supplied by this image's package. Unknown script
    /// effects are never inferred from an item's name or command string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manipulation: Option<BotManipulation>,
    /// Where the package's rules keep this image's ammunition, for an image
    /// they fire (`command`) and reload themselves. Bots read it to see
    /// whether the gun still has rounds to give, as they read a native
    /// magazine, and fire it by the ordinary controls. They never top it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<BotAmmo>,
}
/// Rounds a package's rules keep in its per-player state (`state.player` of
/// its behaviour). The package stays the authority over firing, reloading
/// and what a shot costs; this only says where to read the count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotAmmo {
    /// The Add-On whose state it is (the rules companion, often).
    pub package: String,
    /// Where the rounds ready to fire are kept.
    pub loaded: StateRef,
    /// Where rounds a reload brings are kept: each a number, or a list of
    /// numbers such as spare magazines. A bot treats the sum as rounds
    /// still to be had once the loaded ones are gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spare: Vec<StateRef>,
}
/// A number in a package's per-player state: a key, and the field of its
/// value when the value is an object (empty: the value itself).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateRef {
    pub key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub field: String,
}
impl StateRef {
    fn validate(&self) -> bool {
        let name = |s: &str| {
            s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        !self.key.is_empty() && name(&self.key) && name(&self.field)
    }
}
impl BotAmmo {
    fn validate(&self) -> bool {
        !self.package.is_empty()
            && self.package.len() <= 128
            && self.loaded.validate()
            && self.spare.len() <= 4
            && self.spare.iter().all(StateRef::validate)
    }
}
/// Experimental bot affordances for ordinary image-trigger mechanics.
/// This describes the executor's limits; it is not an object-transport action.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BotManipulation {
    /// Trigger down acquires/maintains a native physical hold; trigger up
    /// releases it. Force is the existing hold's force ceiling.
    Hold {
        near: f32,
        reach: f32,
        force: f32,
        turn: bool,
    },
}
/// A building mechanism the host runs when an image fires, instead of
/// launching a projectile: v20's `hammerImage::onFire`, `wrenchImage::onFire`
/// and kin raycast and act on what they hit. The runtime reports
/// [`Event::ToolFire`] with it and the host performs the hit.
///
/// Not stable yet: the variants may still be renamed before the modding API
/// freeze.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostTool {
    /// Breaks the brick it hits (trust and chain-kill rules permitting),
    /// strikes a player or object, and knocks a vehicle (the hammer).
    Break,
    /// Destroys a trusted brick it hits and launches a player upward (the
    /// player wand).
    Destroy,
    /// An administrator's long reach: destroys any brick and flings players
    /// (the Destructo Wand).
    AdminDestroy,
    /// Opens the brick it hits for inspection and its settings dialog (the
    /// wrench).
    Inspect,
    /// Opens the print picker for the printable brick it hits (the printer).
    Print,
}
/// [`Image::on_fire`]: what an image's `onFire` does instead of launching
/// its projectile, for scripts that call engine functions no reader can
/// turn into data. The v20 importer fills it for the stock images; an
/// Add-On image says it itself.
///
/// Not stable yet: may be renamed before the modding API freeze.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnFire {
    /// Raycasts and runs the host's building mechanism on what it hits.
    Tool(HostTool),
    /// Puts the skis on or takes them off (`skiWeaponImage::onFire`).
    Skis,
    /// Tries the brick it points at (`keyImage::onFire`).
    Key,
    /// Swaps itself for this image in the same hand, which then fires
    /// (`basketballImage::onFire` mounting `basketballShootImage`). A
    /// sports ball's trigger keys swap it the same way.
    Mount(String),
}
/// What a held sports ball does with the movement keys
/// (`WeaponsWorld::sport_trigger`, Item_Sports' `onTrigger`).
///
/// Not stable yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SportKeys {
    /// Jet pressed on foot: a football's lateral.
    Lateral,
    /// Jet pressed pops a soccer ball up; any other key drops it.
    Pop,
    /// Jet released on foot: a basketball's pass.
    Pass,
}
/// The Item_Sports balls that catches and drops treat differently.
///
/// Not stable yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ball {
    Basketball,
    Football,
}
/// [`Image::sport`]: how an image throws the sports ball it holds, as
/// Item_Sports' `onFire` scripts did with `spawnBall`.
///
/// Not stable yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sport {
    /// Forward speed and upward speed of a throw, before the holder's own
    /// velocity.
    pub throw: [f32; 2],
    /// The throw aims at what the holder looks at (a basketball's).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub aimed_throw: bool,
    /// Ticks after its holder spawns before it can be thrown (a
    /// dodgeball's).
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub spawn_grace_ticks: u32,
    /// Its projectile counts as thrown (a football's, which can be caught).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub thrown: bool,
    /// What the movement keys do while it is held.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<SportKeys>,
    /// The ball it is, for the catches and drops that treat one ball
    /// differently.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ball: Option<Ball>,
}
impl Default for Sport {
    /// `basketballShootImage::onFire`'s throw from the free-throw line
    /// ("power = 7, lob 7.5"), the one every other ball image used.
    fn default() -> Self {
        Self {
            throw: [7.0, 7.5],
            aimed_throw: false,
            spawn_grace_ticks: 0,
            thrown: false,
            keys: None,
            ball: None,
        }
    }
}
/// [`ProjectileDef::sport_hit`]: what a sports projectile's `onCollision`
/// script did to a player it hit.
///
/// Not stable yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SportHit {
    /// A hit before it bounces knocks the player out (`dodgeballProjectile`).
    KnockOut,
    /// A catch before it bounces scores the throw's distance
    /// (`footballProjectile`).
    Catch,
}
/// How a bot pulls an image's trigger.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotFire {
    /// Pressed again and again, so a semi-automatic weapon keeps firing.
    #[default]
    Tap,
    /// Held down while it is on target: a tool that reaches and holds
    /// (the Gravity Gun).
    Hold,
}
fn full_volume() -> f32 {
    1.0
}
/// Explicit first-person placement; omission preserves legacy numeric inference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstPersonOrigin {
    Eye,
    Mount,
}
/// Opt-in local held-image camera. FOV is horizontal in degrees; near/far
/// use the authored camera-relative native units. A fresh depth layer is drawn
/// after the world. Scale changes local model/nodes, never eye translation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirstPersonView {
    pub horizontal_fov: f32,
    pub near: f32,
    pub far: f32,
    #[serde(default = "one")]
    pub scale: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_offset_reference_fov: Option<f32>,
    /// The screen aspect the held image's field of view is measured at. With it the image keeps the
    /// vertical field of view `horizontal_fov` has at this aspect on every screen (a wider one shows
    /// more to the side, never a more cropped gun); without it the horizontal field is kept, as
    /// Torque does, and the gun crops on a screen wider than the one the view was authored for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_aspect: Option<f32>,
}
impl FirstPersonView {
    /// The vertical field of view (radians) to draw the held image with on a screen of `screen_aspect`.
    pub fn vertical_fov(&self, screen_aspect: f32) -> f32 {
        let aspect = self.reference_aspect.unwrap_or(screen_aspect);
        2. * ((self.horizontal_fov.to_radians() * 0.5).tan() / aspect).atan()
    }
    pub fn validate(&self) -> Result<()> {
        let fov = |f: f32| {
            let tangent = (f.to_radians() * 0.5).tan();
            f.is_finite()
                && f > 0.
                && f < 180.
                && tangent.is_normal()
                && tangent.recip().is_normal()
        };
        ensure!(
            fov(self.horizontal_fov)
                && self.near.is_finite()
                && self.near > 0.
                && self.far.is_finite()
                && self.far > self.near
                && self.scale.is_finite()
                && self.scale > 0.
                && self.eye_offset_reference_fov.is_none_or(fov)
                && self
                    .reference_aspect
                    .is_none_or(|a| a.is_finite() && (0.5..=4.).contains(&a)),
            "Invalid first-person view: finite FOV in (0,180), 0 < near < far, positive scale"
        );
        let determinant = self.scale * self.scale * self.scale;
        let projection = glam::camera::rh::proj::directx::perspective(
            self.horizontal_fov.to_radians(),
            1.,
            self.far,
            self.near,
        );
        ensure!(
            determinant.is_finite()
                && determinant > 1e-8
                && projection.is_finite()
                && projection.inverse().is_finite(),
            "First-person view exceeds native transform/projection precision"
        );
        Ok(())
    }
    /// Exact immutable policy identity; zero means no eye-offset compensation.
    pub fn key(self) -> [u32; 6] {
        [
            self.horizontal_fov.to_bits(),
            self.near.to_bits(),
            self.far.to_bits(),
            self.scale.to_bits(),
            self.eye_offset_reference_fov.unwrap_or(0.).to_bits(),
            self.reference_aspect.unwrap_or(0.).to_bits(),
        ]
    }
}
/// A casing a native image throws: a static mesh, client-only and cosmetic
/// (no network traffic), in native units (y up) in the eject point's frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellMesh {
    /// The model's key, as the image's `model` is.
    pub model: String,
    /// Direction, from the eject point, the casing leaves in.
    pub exit_direction: [f32; 3],
    #[serde(default)]
    pub exit_offset: [f32; 3],
    /// Most each throw turns `exit_direction` either way, degrees: about the
    /// eject point's X axis (pitch) and its Y axis (yaw).
    #[serde(default)]
    pub exit_variance: [f32; 2],
    /// Launch speed, native units per second.
    pub velocity: f32,
    /// Most each throw's speed differs from `velocity` either way.
    #[serde(default)]
    pub velocity_variance: f32,
    /// Native units per second squared, world axes.
    pub acceleration: [f32; 3],
    /// Fraction of each world axis's velocity lost per second.
    #[serde(default)]
    pub damping: [f32; 3],
    /// Most the casing turns about each axis, turns per second; each throw
    /// picks its own between the negative and positive.
    #[serde(default)]
    pub spin: [f32; 3],
    /// Spin picked again on every bounce, so a casing tumbles off a floor.
    #[serde(default)]
    pub respin_on_bounce: bool,
    /// Share of the speed along the surface normal kept by a bounce.
    pub bounce: f32,
    /// A bounce leaving it slower than this, native units per second,
    /// comes to rest.
    pub rest_speed: f32,
    /// Seconds before it is gone.
    pub lifetime: f32,
    /// Sound profile played where it lands.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sound: String,
    /// Sound profile by the kind of surface it lands on (the map's surface
    /// kinds), instead of `sound` for the kinds listed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub landing_sounds: BTreeMap<String, String>,
    /// `exit_direction` and `exit_offset` are measured in the owner's yaw
    /// frame (their body's heading, level) instead of the eject point's.
    #[serde(default)]
    pub owner_frame: bool,
    /// Share of the owner's velocity the casing starts with, 0 to 2.
    #[serde(default = "one")]
    pub inherit_velocity: f32,
    /// The start is traced from the eject point to the offset position and
    /// stops at what it meets (a muzzle against a wall).
    #[serde(default)]
    pub clip_start: bool,
}
impl Image {
    /// Whether a state with `eject_shell` throws something.
    pub fn throws_shell(&self) -> bool {
        !self.casing.is_empty() || !self.shell_effect.is_empty() || self.shell_mesh.is_some()
    }
}
impl ShellMesh {
    pub fn validate(&self) -> anyhow::Result<()> {
        let finite = |v: &[f32]| v.iter().all(|v| v.is_finite());
        ensure!(
            !self.model.is_empty()
                && self.model.len() <= 256
                && self.sound.len() <= 160
                && !self
                    .model
                    .chars()
                    .chain(self.sound.chars())
                    .any(char::is_control)
                && finite(&self.exit_direction)
                && self.exit_direction.iter().any(|v| *v != 0.)
                && finite(&self.exit_offset)
                && self.exit_offset.iter().all(|v| v.abs() <= 100.)
                && self.exit_variance.iter().all(|v| (0. ..=180.).contains(v))
                && (0. ..=200.).contains(&self.velocity)
                && (0. ..=200.).contains(&self.velocity_variance)
                && finite(&self.acceleration)
                && self.acceleration.iter().all(|v| v.abs() <= 1000.)
                && self.damping.iter().all(|v| (0. ..=1.).contains(v))
                && self.spin.iter().all(|v| (0. ..=100.).contains(v))
                && (0. ..=1.).contains(&self.bounce)
                && (0. ..=200.).contains(&self.rest_speed)
                && (0.01..=30.).contains(&self.lifetime)
                && (0. ..=2.).contains(&self.inherit_velocity)
                && self.landing_sounds.len() <= 32
                && self.landing_sounds.iter().all(|(surface, sound)| {
                    !surface.is_empty()
                        && surface.len() <= 64
                        && sound.len() <= 160
                        && !sound.chars().chain(surface.chars()).any(char::is_control)
                }),
            "Invalid shell mesh"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Image {
    pub id: String,
    pub name: String,
    pub model: String,
    pub projectile: Option<String>,
    pub mount_point: u32,
    pub offset: [f32; 3],
    pub eye_offset: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_person_origin: Option<FirstPersonOrigin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_person_view: Option<FirstPersonView>,
    /// Logical attachment name to authored node for the local first-person model.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub first_person_nodes: BTreeMap<String, String>,
    /// Logical effect to authored effect for the local first-person model.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub first_person_effects: BTreeMap<String, String>,
    /// Where an effect or shell leaves the local first-person model from its
    /// node, by the logical attachment name (`muzzlePoint`, `ejectPoint`):
    /// moved and turned in the node's own frame, as a muzzle flash that is
    /// attached to a bone with an offset (`_FPMuzzleFlashOffset`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub first_person_offsets: BTreeMap<String, NodeOffset>,
    /// Euler XYZ degrees in the original Z-up frame, explicitly transformed by presentation.
    pub source_rotation_degrees: [f32; 3],
    pub correct_muzzle: bool,
    pub melee: bool,
    pub color: [f32; 4],
    pub color_shift: bool,
    pub arm_ready: bool,
    pub casing: String,
    /// Authored sprite/composite ejection instead of a debris model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shell_effect: String,
    /// A casing thrown as a mesh from `ejectPoint`, with motion the image
    /// authors itself (no `DebrisData`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_mesh: Option<ShellMesh>,
    pub min_shot_ticks: u32,
    pub states: Vec<State>,
    /// An Add-On tool's image: its `onFire` runs this Add-On command
    /// (`package:command`) for the holder, aimed where they look, instead
    /// of firing a projectile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// More of an Add-On tool's moments that run Add-On commands.
    #[serde(default, skip_serializing_if = "ImageCommands::is_empty")]
    pub commands: ImageCommands,
    /// Several projectiles per shot, spread and recoil. None fires one
    /// projectile straight along the aim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<Shot>,
    /// First-person rotation beside `eye_offset` (`eyeRotation`), Euler
    /// XYZ degrees in the same frame as `source_rotation_degrees`.
    #[serde(skip_serializing_if = "zero3")]
    pub eye_rotation: [f32; 3],
    /// A flat picture laid over the holder's screen, in first person, for a
    /// moment each time a state with `screen_flash` is entered: a muzzle
    /// flash drawn at the screen's edge of the gun. See [`ScreenFlash`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_flash: Option<ScreenFlash>,
    /// Aiming zoom (a scope, or aim down sights).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<Zoom>,
    /// How bots use it. Without, they take its reach from its projectile
    /// (close range without one) and tap the trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<BotUse>,
    /// The game's crosshair shows while this image is held.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub crosshair: bool,
    /// In first person an image with an `eye_offset` sits at the eye and
    /// offset alone, as Torque places it, so a scope's sight stays on the
    /// line of sight. `true` also moves it with the arm's actions (shift,
    /// plant, swing), as v20's own tools do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_arm: bool,
    /// The holder's body nodes hidden while this image is held, as a v20
    /// Add-On's `onMount` did with `%obj.hideNode("lhand")` and its
    /// `onUnMount` undid: a model that draws its own hands hides the
    /// Blockhead's (`lhand`, `rhand`, `lhook`, `rhook`). Up to 16 names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide_nodes: Vec<String>,
    /// Help aiming at bodies the holder could hurt, as console shooters
    /// give a thumbstick: shots bend onto a body near the aim, and the
    /// holder's own game slows their look while the aim is on one. None
    /// for v20's unaided aim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_assist: Option<AimAssist>,
    /// How much of its holder's speed this image leaves while it reloads
    /// and while its holder aims it ([`MovementScale`]). None slows nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<MovementScale>,
    /// Held up with both arms (`armReadyBoth`), as `onMount`'s
    /// `%obj.playThread(2, armReadyBoth)` did, not with the mount hand's
    /// arm alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub both_arms: bool,
    /// Held, the image takes its holder's spray colour (the palette colour
    /// they last picked) as a colour spray can does: a tool that paints
    /// with that colour shows it. Its item on a brick shows the brick's
    /// colour, and worn or dropped by an Add-On's rules it shows the colour
    /// they give (a team's flag).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paint_tint: bool,
    /// The image held in the left hand alongside this one (dual pistols),
    /// mounted and unmounted with it, as v20's akimbo gun mounted its left
    /// gun in image slot 1. A state script `onFireAkimbo` pulls the left
    /// image's trigger for one tick; both hands share the holder's ammo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_image: Option<String>,
    /// The archetype laid over the holder's body while this image is in
    /// their right hand, by the body's archetype id (`push_archetype`'s
    /// effect, kept by the engine so a switch of tool lifts it): a stance
    /// for a held grenade. A body with no entry keeps its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stance: BTreeMap<String, String>,
    /// The state (an index into `states`) the image goes to when its holder
    /// asks for another tool: it plays out, and the change comes when it
    /// reaches a state that allows one, so a weapon is put down before the
    /// next comes up. The tool asked for again while it plays is raised
    /// from `redraw`. None changes at once, as v20 does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower: Option<usize>,
    /// The state (an index) a draw starts in when the holder has already
    /// drawn this image since they spawned: the quick raise after the first
    /// draw's long one. None always starts in state 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redraw: Option<usize>,
    /// Rounds in a magazine and a reserve to reload it from, kept by the
    /// engine for every gun that declares one: tactical packs' magazines
    /// (Tier+Tactical's `ammo` system, the Adventure Pack's), in data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magazine: Option<Magazine>,
    /// More projectiles each shot fires after the image's own, as v20
    /// shotguns' `onFire` fired a slug or close blast after the pellets:
    /// each volley its own projectile, count and spread, from the same
    /// muzzle along the same aim, inheriting the shot's recoil.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volleys: Vec<Volley>,
    /// What a gun's last few rounds fire instead of `shot` and `volleys`,
    /// when its magazine holds [`Magazine::last_rounds`] or fewer: a
    /// two-barrel gun's single barrel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_shot: Option<LastShot>,
    /// Shots fired on entering a state whose script is not `onFire`, by
    /// that script, lowercase: v20 guns whose fire states each ran a
    /// script of their own (`onFire2`, `onFire3`) with its own spread and
    /// recoil, as a heavy gun's fire spreads wider as it keeps firing.
    /// Each takes rounds (unless [`Shot::free`]) and fires `volleys` as
    /// `onFire`'s shot does.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state_shots: BTreeMap<String, Shot>,
    /// A grenade cooked in the hand ([`Cook`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cook: Option<Cook>,
    /// What its `onFire` does instead of launching its projectile
    /// ([`OnFire`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_fire: Option<OnFire>,
    /// How it throws the sports ball its projectile is ([`Sport`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sport: Option<Sport>,
    /// The image a ball's catcher holds instead while riding a horse
    /// (`passBallCheck` mounting `horseBasketballImage` for
    /// `basketballImage`). Not stable yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub riding_image: Option<String>,
    /// While its holder hangs on a rope (`tether`), each player's game
    /// draws the rope with this: v20 Add-Ons fired a stream of projectiles
    /// whose trails drew it, from the muzzle to the rope's end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rope: Option<Rope>,
    /// Picking a colour or FX can with this image in hand remembers the
    /// pick and puts this image back in hand (v20 Add-Ons packaged
    /// `serverCmdUseSprayCan` and `serverCmdUseFXCan` to remount theirs):
    /// a tool that paints with the picked can stays out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paint_picker: bool,
    /// What the image's own state scripts do, by script name in lower case
    /// (`oncharge`, `onfire`, `onfiretwo`): entering a state whose `script`
    /// is listed does this instead of the game's built-in handling of that
    /// name. A port writes here what a v20 Add-On's `Image::on...` function
    /// did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scripts: BTreeMap<String, Script>,
    /// Held in a guarding state, the image stops hurt that comes at its
    /// holder from in front ([`Guard`]): a riot shield.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Guard>,
    /// The light it gives off while mounted on a player (`hasLight`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<ImageLight>,
    /// Cosmetic wrist alignment. The authored model axis follows action aim,
    /// within its declared maximum turn; this does not change authoritative hits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_lock: Option<ImageAimLock>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageAimLock {
    pub axis: [f32; 3],
    /// Maximum wrist turn from the animated pose, degrees (0..180).
    pub max_degrees: f32,
}
fn light_anchor_is_default(offset: &[f32; 3]) -> bool {
    *offset == [0.; 3]
}
/// A mounted image's light ([`Image::light`]): v20's `ConstantLight`
/// image light, a point light at the image (Capture the Flag's flag glows
/// in its team's colour on the carrier's back).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageLight {
    /// Units, above 0 and at most [`MAX_IMAGE_LIGHT_RADIUS`]
    /// (`lightRadius`).
    pub radius: f32,
    /// Shared native spotlight geometry in the mounted image's local frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cone: Option<bri_content::presentation::LightCone>,
    /// RGB from 0 to 1 (`lightColor`). Worn in a paint colour (a
    /// `paint_tint` image), the light takes that colour too.
    pub color: [f32; 3],
    /// Where inside the mounted image's local frame the light sits, so a
    /// beam can leave from its lens instead of its grip. `[0, 0, 0]` keeps
    /// the old behaviour (at the mount point).
    #[serde(default, skip_serializing_if = "light_anchor_is_default")]
    pub offset: [f32; 3],
    /// A small all-round point light at the same anchor as the main one
    /// (`glow`): where a beam leaves from its lens, a little of it spills on
    /// the holder and what is near them (a flashlight's own `ConstantLight`
    /// spill). No cone of its own; radius and colour are validated like the
    /// main light's. None leaves the image with only its main light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<ImageGlow>,
}
/// [`ImageLight`]'s `glow`: the small all-round point at the same anchor as
/// the main light (its lens), so a beam also lights its holder a little.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageGlow {
    /// Units, above 0 and at most [`MAX_IMAGE_LIGHT_RADIUS`].
    pub radius: f32,
    /// RGB from 0 to 1. Worn in a paint colour (a `paint_tint` image), the
    /// glow takes that colour too.
    pub color: [f32; 3],
}
/// Largest radius an image's light may have, units.
pub const MAX_IMAGE_LIGHT_RADIUS: f32 = 100.0;
/// How a held image's rope is drawn ([`Image::rope`]): the trail of the
/// projectile v20 fired along it, swept from the image's muzzle to the
/// rope's anchor every frame, laying as many particles along the rope as
/// that projectile flying it at `speed` would. Presentation only: it costs
/// nothing on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rope {
    /// A projectile of the pack, whose `trail` draws the rope.
    pub projectile: String,
    /// Units a second, 1 to 1000: how fast v20 fired it along the rope.
    pub speed: f32,
}
impl Image {
    /// Whether letting go of the trigger in `state` fires: the image is
    /// charged (a spear held back), and a bot holding it lets go now.
    pub fn fires_on_release(&self, state: &State) -> bool {
        state
            .up
            .and_then(|to| self.states.get(to))
            .is_some_and(|s| s.script.eq_ignore_ascii_case("onfire"))
    }
    /// Whether the image fires on letting go of its trigger after holding
    /// it (a charge, as the Spear's), rather than as it is pressed.
    pub fn charges(&self) -> bool {
        self.states.iter().any(|s| self.fires_on_release(s))
    }
    /// Every projectile the image can launch: its own, its shots' moving
    /// and rested ones, its volleys' and its scripts'.
    pub fn projectile_refs(&self) -> impl Iterator<Item = &String> {
        let shots = self
            .shot
            .iter()
            .chain(self.last_shot.iter().map(|l| &l.shot))
            .chain(self.state_shots.values());
        let volleys = self
            .volleys
            .iter()
            .chain(self.last_shot.iter().flat_map(|l| &l.volleys));
        self.projectile
            .iter()
            .chain(shots.flat_map(Shot::projectile_refs))
            .chain(volleys.map(|v| &v.projectile))
            .chain(self.scripts.values().filter_map(|s| s.projectile.as_ref()))
    }
}
/// [`Image::cook`]: a fuse that starts burning in the hand, as v20 grenade
/// scripts timed one (`getSimTime` as the pin drops, a schedule to go off
/// in the hand). The image's next shot carries what is left of it and goes
/// off when it runs out; held that long, it goes off in the hand instead:
/// the image's projectile explodes above the holder, who puts it away and
/// keeps the grenade. Putting it away first puts the fuse out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cook {
    /// The state script that lights the fuse (`onPinDrop`), lowercase.
    pub script: String,
    /// How long the fuse burns, in ticks (120 a second), 1 to 36000.
    pub fuse_ticks: u32,
    /// Where it goes off in the hand, in units above the holder's feet.
    #[serde(default)]
    pub burst_height: f32,
    /// Shown in the middle of the holder's screen while it burns, every
    /// `print_ticks` from the first, for `print_seconds`: `{seconds}` is
    /// the time left to a tenth (`3.9`, `1`) and `{s}` an `s` unless that is
    /// exactly 1. `first_print` replaces the first. Empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub print: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub first_print: String,
    /// 1 to 1200.
    #[serde(default = "twelve")]
    pub print_ticks: u32,
    /// 0 to 10.
    #[serde(default)]
    pub print_seconds: f32,
}
fn twelve() -> u32 {
    12
}
impl Cook {
    /// What the holder reads `burned` ticks after the fuse was lit, if
    /// it is a print tick: the first at `print_ticks`, showing it whole.
    pub fn print_at(&self, burned: u32) -> Option<String> {
        if self.print.is_empty() || burned == 0 || !burned.is_multiple_of(self.print_ticks) {
            return None;
        }
        if burned == self.print_ticks && !self.first_print.is_empty() {
            return Some(self.first_print.clone());
        }
        // Counted down a step at a time from the whole fuse, as the
        // scripts' own text was.
        let left = self
            .fuse_ticks
            .checked_sub(burned - self.print_ticks)
            .filter(|l| *l > 0)?;
        let tenths = (left as f32 / 12.0).round() as u32;
        let seconds = if tenths.is_multiple_of(10) {
            format!("{}", tenths / 10)
        } else {
            format!("{}.{}", tenths / 10, tenths % 10)
        };
        Some(
            self.print
                .replace("{seconds}", &seconds)
                .replace("{s}", if tenths == 10 { "" } else { "s" }),
        )
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.script.is_empty()
                && self.script.len() <= 64
                && self.script == self.script.to_ascii_lowercase()
                && (1..=36_000).contains(&self.fuse_ticks)
                && self.burst_height.is_finite()
                && (-10.0..=10.0).contains(&self.burst_height)
                && (1..=1200).contains(&self.print_ticks)
                && (0.0..=10.0).contains(&self.print_seconds)
                && self.print.len() <= 255
                && self.first_print.len() <= 255,
            "Invalid cook"
        );
        Ok(())
    }
}
/// [`Image::guard`]: held in one of `states`, the image takes the hurt
/// that comes at its holder from in front, as Kai's riot shield's `Shield`
/// package did in `ProjectileData::damage` (a projectile's direct hit) and
/// `ShapeBase::damage` (everything else that hurts with a place it struck:
/// that hit again, blasts, rays, swings). Falls and crashes it leaves be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    /// The states it guards in, by name (`Ready`): 1 to 16.
    pub states: Vec<String>,
    /// How steep a look turns the guard over or under the holder
    /// ([`GuardFront`]); none guards only what comes at them from the way
    /// they look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<GuardFront>,
    /// The share of a stopped projectile's direct hit that still hurts,
    /// 0 to 1, before `damage` takes its share again.
    pub projectile_damage: f32,
    /// The share of other hurt from in front that still hurts, 0 to 1:
    /// blasts, rays and swings, and a stopped projectile's hit. Hurt of
    /// more than 5000 at once, or struck at the holder's own feet, is never
    /// stopped.
    pub damage: f32,
    /// The share of a stopped projectile's push, and of its blast's, that
    /// still pushes, 0 to 1. Its blast does not hurt the holder.
    pub push: f32,
    /// A stopped projectile flies back the way the holder looks, as fast
    /// as it came, from in front of them and as theirs: once in half a
    /// second, so two guards do not trade one shot back and forth.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reflect: bool,
    /// A kill by a projectile it sent back reads with this special kill
    /// laid over the killing type's message ([`DamageType::special`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflect_kill: Option<String>,
    /// A projectile (by id, or datablock name in any loaded pack) that goes
    /// off at the holder each time the guard stops something
    /// (`spawnExplosion`): the clang of the hit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hit_explosion: String,
    /// Sounds played where a stopped projectile struck, one drawn each time:
    /// up to [`Guard::MAX_SOUNDS`], and one listed twice comes twice as
    /// often.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<String>,
    /// The projectiles it stops before it breaks, 1 to 100000, counted for
    /// each holder until they die; none never breaks. Broken, it leaves
    /// the holder's hand and tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub durability: Option<u32>,
    /// Goes off at the holder as the guard breaks (its pieces flying), as
    /// `hit_explosion` does.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub break_explosion: String,
    /// A bot's guard never wears out (Kai's Riot Shield Breaks for Bots
    /// off): `durability` counts players' stops only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bots_keep: bool,
    /// The share of a fall's or a crash's hurt that still hurts when the
    /// holder, guarding, looks the way they were going (down, for a fall),
    /// 0 to 1, with `hit_explosion` at twice the holder's scale (Kai's
    /// Riot Shield Stops Falls: an eighth). None leaves falls alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall_damage: Option<f32>,
}
/// [`Guard::front`]: looking more than `up` up (the look's upward part,
/// 0 to 1), the guard covers what strikes above `above` units below the
/// middle of the holder's body; looking more than `down` down, what
/// strikes more than `below` units below it; both times the holder's
/// scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuardFront {
    pub up: f32,
    pub above: f32,
    pub down: f32,
    pub below: f32,
}
impl Guard {
    /// The most sounds a guard draws from.
    pub const MAX_SOUNDS: usize = 8;
    /// Whether the image guards in the state named `state`.
    pub fn guards_in(&self, state: &str) -> bool {
        self.states.iter().any(|s| s.eq_ignore_ascii_case(state))
    }
    /// Whether hurt travelling along `travel` that strikes at `at` comes
    /// from in front of a holder looking along `look` (a unit vector, Y
    /// up) whose body's middle is `middle`, at `scale`.
    pub fn covers(
        &self,
        look: glam::Vec3,
        middle: glam::Vec3,
        scale: f32,
        at: glam::Vec3,
        travel: glam::Vec3,
    ) -> bool {
        match self.front {
            Some(f) if look.y > f.up => at.y > middle.y - f.above * scale,
            Some(f) if look.y < -f.down => at.y < middle.y - f.below * scale,
            _ => travel.normalize_or_zero().dot(look) < 0.0,
        }
    }
    fn validate(&self) -> Result<()> {
        let name = |s: &String| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        let share = |v: f32| (0.0..=1.0).contains(&v);
        ensure!(
            (1..=16).contains(&self.states.len())
                && self.states.iter().all(|s| name(s) && s.len() <= 64)
                && self.front.is_none_or(|f| {
                    share(f.up)
                        && share(f.down)
                        && [f.above, f.below]
                            .iter()
                            .all(|v| v.is_finite() && (-100.0..=100.0).contains(v))
                })
                && share(self.projectile_damage)
                && share(self.damage)
                && share(self.push)
                && self.reflect_kill.as_ref().is_none_or(name)
                && [&self.hit_explosion, &self.break_explosion]
                    .iter()
                    .all(|e| e.is_empty() || name(e))
                && self.sounds.len() <= Self::MAX_SOUNDS
                && self.sounds.iter().all(name)
                && self.durability.is_none_or(|d| (1..=100_000).contains(&d))
                && self.fall_damage.is_none_or(share),
            "Invalid guard: 1 to 16 states, shares 0 to 1, steep looks 0 to 1 and heights \
             -100 to 100, up to 8 sounds, durability 1 to 100000, names up to 128 bytes"
        );
        Ok(())
    }
}
/// [`Image::last_shot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastShot {
    pub shot: Shot,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volleys: Vec<Volley>,
}
/// [`Image::volleys`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volley {
    /// A projectile of the pack (or one it depends on).
    pub projectile: String,
    /// 1 to 64.
    pub projectiles: u32,
    /// v20's `%spread`, 0 to 1, as [`Shot::spread`].
    #[serde(default)]
    pub spread: f32,
}
/// [`Image::magazine`]. Each holder has a magazine per item and a reserve
/// per `ammo` type, shared by every gun of that type. A shot takes
/// `per_shot` rounds and is refused (the gun clicks) without them or while
/// reloading; an empty magazine reloads itself when there is reserve, and
/// the light key reloads one that is not full. Rounds move when the reload
/// ends, all at once, or one at a time with `one_by_one` (a shotgun's
/// shells, which a pull of the trigger interrupts). Switching away cancels
/// a reload.
///
/// The magazine sets the image's flags for its states. With `checks`, the
/// image's states run the magazine as a v20 script ammo system did
/// (Tier+Tactical's): its state scripts set the flags (`TT_onLoadCheck`'s
/// `setImageLoaded` and `setImageAmmo`), which keep their value until the
/// next check; the rounds move only as the image enters its
/// `reload_state`, so a reload is the image's own states, with no timer;
/// and an empty gun neither fires nor reloads by itself, its checks send
/// it to its reload states. Without `checks`, an image whose states use
/// `loaded`/`not_loaded` is loaded while its magazine has a shot and no
/// reload is under way, and has ammo while there is reserve to reload
/// from; any other image has ammo exactly when its magazine has a shot and
/// no reload is under way, so `ammo`/`no_ammo` states follow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Magazine {
    /// Rounds a full magazine holds, 1 to 1000.
    pub size: u32,
    /// The reserve it reloads from, by name (`9mm`, `shells`): 1 to 32
    /// letters, digits, `.`, `_` or `-`.
    pub ammo: String,
    /// Rounds one shot uses, 1 to `size`.
    #[serde(default = "one_u32")]
    pub per_shot: u32,
    /// How long a reload takes (each round's with `one_by_one`), in ticks
    /// (120 a second), 1 to 1200.
    pub reload_ticks: u32,
    /// Reload one round at a time.
    #[serde(default)]
    pub one_by_one: bool,
    /// With `one_by_one`, the rounds each load brings, 1 to `size`: the
    /// Paired Shotgun's script loaded two shells a pass.
    #[serde(default = "one_u32", skip_serializing_if = "is_one_u32")]
    pub per_load: u32,
    /// The reserve a holder starts with for this ammo, 0 to 100000.
    #[serde(default)]
    pub reserve: u32,
    /// The most reserve a holder carries of this ammo, 1 to 100000.
    #[serde(default = "max_reserve")]
    pub max_reserve: u32,
    /// The holder's arm animation as a reload starts (`shiftDown`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reload_sequence: String,
    /// An animation of the held image itself, independent of body actions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reload_image_sequence: String,
    /// The sound as a reload starts, and as a click with nothing to shoot.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reload_sound: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub empty_sound: String,
    /// A reload that starts with nothing loaded takes these in place of
    /// `reload_ticks`, `reload_image_sequence` and `reload_sound` (a gun
    /// whose empty reload also works the slide or the bolt): 0 or empty
    /// keeps the usual one.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub empty_reload_ticks: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub empty_reload_image_sequence: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub empty_reload_sound: String,
    /// What the ammo display calls it; the `ammo` name when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub display: String,
    /// The state script of the image's own reload (`onReloaded`): a reload
    /// under way moves its rounds as the image enters a state running it,
    /// so they arrive with the reload's own animation and sound, or when
    /// `reload_ticks` are up if that comes first.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reload_state: String,
    /// The flags each state script sets on entering its state, by script
    /// name (`TT_onLoadCheck`), up to 16.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<String, Check>,
    /// With `checks`: the flags as a reload starts (the light key, or
    /// reserve for an empty gun), and as its rounds arrive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_reload: Option<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_loaded: Option<Check>,
    /// With this many rounds or fewer left (at least one), a pull fires the
    /// image's `last_shot` and takes them all, even fewer than `per_shot`:
    /// a two-barrel gun's last barrel. 0 for none.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub last_rounds: u32,
    /// The image states (by name, any case) the light key reloads in. In
    /// any other state, or when no reload can start (a full magazine, no
    /// reserve, one already under way), the key works the light as usual,
    /// as the hl2 ammo system's packaged `serverCmdLight` did and
    /// Tier+Tactical's (`Ready`, `Empty`, `EmptyFire`). With `checks`, no
    /// reload starts outside them either. Empty: the key reloads in any
    /// state and never works the light. At most 8.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub light_states: Vec<String>,
    /// How long the ammo display stays up each time it changes, in ticks
    /// (120 a second), up to 7200: Tier+Tactical's `bottomPrint` for
    /// `$Pref::Server::TT::DisplayTime` seconds. 0 keeps it up until the
    /// gun is put away.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub display_ticks: u32,
    /// State scripts (any case) whose state shows the ammo display again
    /// as the image enters it, its rounds unchanged: a dry pull's
    /// `TT_onEmptyFire`. At most 8.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_scripts: Vec<String>,
    /// No magazine of its own: each shot takes `per_shot` straight from
    /// the reserve and nothing reloads, as Tier+Tactical counted a
    /// `TT_grenade` in `%obj.quantity[type]`. Out of reserve, the image
    /// leaves the hand as it enters its next state (the grenades'
    /// `TT_needsAmmo` then `unMountImage`) while its tool stays selected,
    /// and comes back into the hand as reserve arrives (`TT_onGiveAmmo`'s
    /// `mountImage`). The ammo display shows the reserve alone. Not with
    /// `checks`, `one_by_one`, `last_rounds` or `light_states`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_reserve: bool,
    /// Where its shots' rounds come from ([`Supply`]): Tier+Tactical's Ammo
    /// System server setting.
    #[serde(default, skip_serializing_if = "Supply::is_reserve")]
    pub supply: Supply,
    /// No ammo display at all (Tier+Tactical's Display Ammo off).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_display: bool,
    /// Another copy of the gun drawn while one is in hand is put away and
    /// drawn afresh, its draw states and sounds again (Tier+Tactical's
    /// Remount Duplicate Items); without it the image stays as it is and
    /// takes that copy's rounds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remount: bool,
    /// Its tool is taken from the holder's inventory as the last of its
    /// reserve goes (Tier+Tactical's Clear Unusable Grenades), for a
    /// magazine counted `from_reserve`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear_when_out: bool,
    /// A round comes back every this many ticks (120 a second) while the
    /// gun is held, the magazine is neither full nor empty and no reload is
    /// under way: a gun whose rounds are heat, which leaves as time passes
    /// (a Halo plasma gun's heat loss per second). Nothing is refunded from
    /// the reserve. 0 for none; up to 1200.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub cool_ticks: u32,
}
/// [`Magazine::supply`]: what a shot uses and a reload fills, as
/// Tier+Tactical's four ammo systems (`$Pref::Server::TT::Ammo`) did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Supply {
    /// Shots take the magazine's rounds and a reload fills it from the
    /// reserve (T+T2).
    #[default]
    Reserve,
    /// Shots take the magazine's rounds and a reload fills it from nothing,
    /// the reserve untouched; the display shows the magazine's size (T+T1).
    Endless,
    /// Nothing is used: every shot fires, nothing reloads and there is no
    /// display (Classic).
    Unlimited,
    /// No magazine: each shot takes its rounds from the reserve and nothing
    /// reloads; with none left the gun clicks. The display shows the
    /// reserve alone (Arena).
    Counted,
    /// Shots take the magazine's rounds and as many from the reserve; a
    /// reload fills the magazine from nothing while there is reserve. The
    /// display shows the reserve alone (Arena, for a gun that must
    /// reload).
    Both,
}
impl Supply {
    fn is_reserve(&self) -> bool {
        *self == Self::Reserve
    }
}
/// [`Magazine::checks`]: the flags a script sets, each left as it was when
/// absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded: Option<Cond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<Cond>,
    /// When it leaves the hand loaded, it takes a shot's rounds itself, so
    /// the shot its states fire next is [`Shot::free`] (Tier+Tactical's
    /// burst check: `TT_canFire`, then `TT_decrementAmmo`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spend: bool,
    /// While a reload of the magazine is under way the hand is not loaded,
    /// whatever `loaded` says, so a reload begun under another image of
    /// the same gun carries on in this one (Tier+Tactical's
    /// `TT_forceToolReload`: a scope handing its reload to the unscoped
    /// image).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_reload: bool,
}
/// A flag's value in a [`Check`]: `true`, `false`, or true when any of the
/// listed facts about the holder's magazine holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Cond {
    Is(bool),
    Any(Vec<Fact>),
}
/// What a [`Cond`] can ask of the magazine and its reserve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fact {
    /// At least one shot's rounds in the magazine, and not.
    Shot,
    Empty,
    /// The magazine is full, and not.
    Full,
    NotFull,
    /// Some reserve of its ammo, and none.
    Reserve,
    NoReserve,
}
impl Cond {
    /// The flag, from the magazine's rounds and whether there is reserve.
    pub fn holds(&self, magazine: &Magazine, rounds: u32, reserve: bool) -> bool {
        match self {
            Cond::Is(v) => *v,
            Cond::Any(facts) => facts.iter().any(|f| match f {
                Fact::Shot => magazine.fires(rounds),
                Fact::Empty => !magazine.fires(rounds),
                Fact::Full => rounds >= magazine.size,
                Fact::NotFull => rounds < magazine.size,
                Fact::Reserve => reserve,
                Fact::NoReserve => !reserve,
            }),
        }
    }
}
fn max_reserve() -> u32 {
    100_000
}
impl Magazine {
    /// Whether its rounds are the reserve's: a grenade's, or a gun's under
    /// [`Supply::Counted`].
    pub fn counts_reserve(&self) -> bool {
        self.from_reserve || self.supply == Supply::Counted
    }
    /// Whether it ever reloads.
    pub fn reloads(&self) -> bool {
        !self.from_reserve
            && matches!(
                self.supply,
                Supply::Reserve | Supply::Endless | Supply::Both
            )
    }
    /// Whether its display shows.
    pub fn displayed(&self) -> bool {
        !self.hide_display && self.supply != Supply::Unlimited
    }
    /// Whether `rounds` in the magazine make a shot.
    pub fn fires(&self, rounds: u32) -> bool {
        rounds >= self.per_shot || self.last(rounds)
    }
    /// Whether a shot with `rounds` in the magazine is its last
    /// ([`Self::last_rounds`]).
    pub fn last(&self, rounds: u32) -> bool {
        rounds > 0 && rounds <= self.last_rounds
    }
    /// Whether the image's states run it ([`Magazine::checks`]).
    pub fn scripted(&self) -> bool {
        !self.checks.is_empty()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=1000).contains(&self.size)
                && (1..=self.size).contains(&self.per_shot)
                && (1..=self.size).contains(&self.per_load)
                && self.last_rounds <= self.size
                && (1..=1200).contains(&self.reload_ticks)
                && self.empty_reload_ticks <= 1200
                && self.reserve <= 100_000
                && (1..=100_000).contains(&self.max_reserve),
            "Invalid magazine numbers"
        );
        ensure!(
            (1..=32).contains(&self.ammo.len())
                && self
                    .ammo
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "Invalid magazine ammo name"
        );
        ensure!(
            self.reload_image_sequence.len() <= 64
                && self
                    .reload_image_sequence
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && self.reload_sequence.len() <= 64
                && self
                    .reload_sequence
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && self.empty_reload_image_sequence.len() <= 64
                && self
                    .empty_reload_image_sequence
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && self.display.len() <= 64
                && self.reload_state.len() <= 64,
            "Invalid magazine reload sequence, display or reload state"
        );
        for sound in [
            &self.reload_sound,
            &self.empty_sound,
            &self.empty_reload_sound,
        ] {
            ensure!(sound.len() <= 128, "Invalid magazine sound");
        }
        ensure!(
            self.checks.len() <= 16
                && (self.checks.is_empty() || !self.reload_state.is_empty())
                && self.checks.keys().all(|k| (1..=64).contains(&k.len()))
                && self
                    .checks
                    .values()
                    .chain(&self.on_reload)
                    .chain(&self.on_loaded)
                    .flat_map(|c| [&c.loaded, &c.ammo])
                    .flatten()
                    .all(|c| !matches!(c, Cond::Any(f) if f.is_empty() || f.len() > 6)),
            "Invalid magazine checks"
        );
        ensure!(
            self.light_states.len() <= 8
                && self
                    .light_states
                    .iter()
                    .all(|s| (1..=64).contains(&s.len())),
            "Invalid magazine light states"
        );
        ensure!(
            self.display_ticks <= 7200
                && self.display_scripts.len() <= 8
                && self
                    .display_scripts
                    .iter()
                    .all(|s| (1..=64).contains(&s.len())),
            "Invalid magazine display"
        );
        ensure!(
            !self.from_reserve || self.supply == Supply::Reserve,
            "A magazine counted from the reserve has no other supply"
        );
        ensure!(
            self.cool_ticks <= 1200,
            "A magazine cools by a round every 1200 ticks at most"
        );
        ensure!(
            self.from_reserve || !self.clear_when_out,
            "Only a magazine counted from the reserve clears its tool when out"
        );
        ensure!(
            !self.from_reserve
                || (self.checks.is_empty()
                    && !self.one_by_one
                    && self.last_rounds == 0
                    && self.light_states.is_empty()),
            "A magazine counted from its reserve has no checks, reloads or last rounds"
        );
        Ok(())
    }
    /// What the ammo display calls it.
    pub fn name(&self) -> &str {
        if self.display.is_empty() {
            &self.ammo
        } else {
            &self.display
        }
    }
}
/// One image state script as data: what a v20 `Image::onCharge`,
/// `onFire` or a custom `stateScript` function did to its holder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// The holder's arm animation (thread 2) started first, as
    /// `%obj.playThread(2, ...)`: `spearReady` while charging,
    /// `spearThrow` or `armattack` on the swing, `root` to lower the arm.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arm: String,
    /// Launch a projectile as `Parent::onFire` does: aimed and spread like
    /// the image's own shots, after the arm animation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fire: bool,
    /// The projectile `fire` launches instead of the image's own: a second
    /// attack of one weapon, as a script that spawned its own
    /// `ProjectileData` (a knife's quick jab beside its charged stab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projectile: Option<String>,
    /// The held item is used up: it leaves the holder's tools and hand, as
    /// a thrown grenade's script cleared `%obj.tool[%slot]` and called
    /// `serverCmdUnUseTool`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub use_up: bool,
}
/// A sequence name (an arm animation, an idle loop): letters, digits and `_`, up to 64 bytes.
fn is_sequence_name(name: &str) -> bool {
    name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
/// Add-On commands (`package:command`) an image runs for its holder, aimed
/// where they look, beyond `command` (which is `onFire`'s): v20 Add-Ons
/// scripted these in their image's state callbacks and `onTrigger`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageCommands {
    /// By state script, lowercase (`oncharge`, `onfire`, `onabortcharge`):
    /// entering a state with that script runs the command. A charge
    /// (trigger held) and its release are two states of the image.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, String>,
    /// Pressing jet while the image is in hand (v20 `onTrigger` slot 4, the
    /// right mouse button). Jetting players still jet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jet: Option<String>,
    /// Pressing the light key while the image is in hand (v20 Add-Ons
    /// packaged `serverCmdLight` for this, often to reload). The light
    /// does not toggle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    /// Turning the mouse wheel while the trigger is held down with the
    /// image in hand: the command runs with the notches turned as its one
    /// `int` argument (positive away from the player, as a wheel rolled
    /// forward). With the trigger up the wheel switches tools as always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheel: Option<String>,
    /// Pressing the cancel key while the image is in hand (v20 Add-Ons
    /// packaged `serverCmdCancelBrick` for this: a rifle's grenade
    /// launcher, the next kind of round). The key still clears the
    /// player's ghost brick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<String>,
    /// The brick shift keys while the image is in hand and the player holds
    /// no copy to place with it (v20 Add-Ons packaged `serverCmdShiftBrick`
    /// and `serverCmdSuperShiftBrick`: a duplicator's selection box). The
    /// command runs with v20's arguments, `(x, y, z, super)`: studs away
    /// from and to the left of the player's facing, plates up, and whether
    /// it was the super shift.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<String>,
    /// The rotate keys likewise (`serverCmdRotateBrick`), with the
    /// direction, 1 clockwise seen from above or -1, as its argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate: Option<String>,
    /// The plant key likewise (`serverCmdPlantBrick`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plant: Option<String>,
    /// The next and previous seat keys while the image is in hand on foot
    /// (`serverCmdNextSeat`, `serverCmdPrevSeat`), with 1 or -1 as the
    /// argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
    /// The image coming into the holder's hand (v20 `onMount`), however it
    /// got there: the tool drawn, an Add-On mounting it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<String>,
    /// The image leaving the holder's hand (`onUnMount`): the tool put
    /// away, another mounted, the holder dead or gone. Declare the command
    /// `while_dead`, since a dying holder lets go too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmount: Option<String>,
    /// The paint and FX cans while the image is in hand and its Add-On
    /// takes them (`take_paint`; v20 Add-Ons packaged
    /// `serverCmdUseSprayCan` and `serverCmdUseFXCan`): the can stays out
    /// of hand and the command runs with `(fx, index)`, `fx` false and a
    /// palette index, or true and the FX can, 0 to 8 as v20 numbers them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<String>,
}
impl ImageCommands {
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
            && self.jet.is_none()
            && self.light.is_none()
            && self.wheel.is_none()
            && self.cancel.is_none()
            && self.shift.is_none()
            && self.rotate.is_none()
            && self.plant.is_none()
            && self.seat.is_none()
            && self.mount.is_none()
            && self.unmount.is_none()
            && self.paint.is_none()
    }
    /// The commands the client sends itself as a key is pressed with the
    /// image in hand, rather than the host's image running them.
    pub fn sent_by_client(&self, command: &str) -> bool {
        [
            &self.wheel,
            &self.shift,
            &self.rotate,
            &self.plant,
            &self.paint,
        ]
        .into_iter()
        .any(|c| c.as_deref() == Some(command))
    }
    /// Whether the image runs `command` (`package:command`) from any of its
    /// moments: a state, jet, light, wheel, cancel, brick key or paint can.
    pub fn runs(&self, command: &str) -> bool {
        self.states.values().any(|c| c == command)
            || [
                &self.jet,
                &self.light,
                &self.wheel,
                &self.cancel,
                &self.shift,
                &self.rotate,
                &self.plant,
                &self.seat,
                &self.mount,
                &self.unmount,
                &self.paint,
            ]
            .into_iter()
            .any(|c| c.as_deref() == Some(command))
    }
    /// The command for entering a state with `script`, if any.
    pub fn for_script(&self, script: &str) -> Option<&String> {
        if script.is_empty() {
            return None;
        }
        self.states.get(&script.to_ascii_lowercase())
    }
}
/// A well-formed `package:command` an image may name.
pub fn is_image_command(c: &str) -> bool {
    c.len() <= 128
        && c.split_once(':').is_some_and(|(package, command)| {
            !package.is_empty()
                && !command.is_empty()
                && !command.contains(':')
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-:".contains(&b))
        })
}

/// [`Image::movement`]: the share of the holder's speeds the image leaves,
/// each 0.05 to 1 (1 slows nothing): Halo's rocket launcher slows its holder
/// to 0.75 while zoomed or reloading.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovementScale {
    /// While the magazine reloads.
    #[serde(default = "full_speed")]
    pub reloading: f32,
    /// While the holder aims it with the right mouse button ([`Zoom::on_jet`]),
    /// which the host sees as the jet button held. A zoom on the zoom key
    /// alone is the holder's own view and does not slow them.
    #[serde(default = "full_speed")]
    pub aiming: f32,
}
impl MovementScale {
    pub fn valid(&self) -> bool {
        [self.reloading, self.aiming]
            .iter()
            .all(|s| s.is_finite() && (0.05..=1.0).contains(s))
    }
    /// The share of speed left in this moment. Reloading and aiming multiply.
    pub fn scale(&self, reloading: bool, aiming: bool) -> f32 {
        let mut scale = 1.0;
        if reloading {
            scale *= self.reloading;
        }
        if aiming {
            scale *= self.aiming;
        }
        scale
    }
}

/// [`Image::aim_assist`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AimAssist {
    /// A shot turns onto the middle of the nearest such body whose middle
    /// is within this many radians of the aim (0 to 0.35), in sight,
    /// before its spread. 0 bends nothing.
    #[serde(default)]
    pub angle: f32,
    /// How far away a body is helped, in units at the holder's scale
    /// (1 to 1000).
    pub range: f32,
    /// Look speed's multiple while the aim is on such a body within
    /// range (0.1 to 1); 1 does not slow it.
    #[serde(default = "full_speed")]
    pub slowdown: f32,
}
fn full_speed() -> f32 {
    1.0
}
impl AimAssist {
    pub fn valid(&self) -> bool {
        (0.0..=0.35).contains(&self.angle)
            && (1.0..=1000.0).contains(&self.range)
            && (0.1..=1.0).contains(&self.slowdown)
    }
}

/// What v20 Add-Ons scripted in `onFire` with the common spread code
/// (`%shellcount`, `%spread`, `%obj.setVelocity(... getEyeVector() * -n)`):
/// the recoil first, then each projectile's velocity turned by its own
/// random angles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// Projectiles per shot, 1 to 64 (`%shellcount`); 1 when left out.
    #[serde(default = "one_projectile")]
    pub projectiles: u32,
    /// v20's `%spread`: each projectile's velocity turns by random Euler
    /// angles of up to ±5π·spread radians about each axis.
    #[serde(default)]
    pub spread: f32,
    /// Speed the shooter loses along their aim, in units per second.
    #[serde(default)]
    pub recoil: f32,
    /// The speed lost along the aim's vertical part, in place of `recoil`
    /// there, 0 to 100: Tier+Tactical's `TT_knockback(%obj, 0, 0, -1)`
    /// pushes a machine gunner only up or down as they fire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recoil_vertical: Option<f32>,
    /// The spread while the shooter moves faster than `moving_speed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving_spread: Option<f32>,
    /// Units per second above which the shooter counts as moving, 0 to 50.
    #[serde(default = "default_moving_speed")]
    pub moving_speed: f32,
    /// The spread while the shooter crouches and is not moving, when it is
    /// tighter than the spread they would have standing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crouched_spread: Option<f32>,
    /// The spread while the shooter is off the ground (jumping, falling)
    /// and not riding anything, in place of every other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub airborne_spread: Option<f32>,
    /// The projectile a shot on the move flies in place of the image's
    /// (Tier+Tactical's Sport Rifle fires a weaker round when not still),
    /// of this pack or one it depends on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving_projectile: Option<String>,
    /// A steadier shot when the holder has not fired for a while (and,
    /// with `still`, stands still): the first shot of a burst.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rested: Option<Rested>,
    /// A spread that builds as the holder keeps firing and settles when
    /// they stop (Halo's trigger error): it replaces `spread` and the
    /// `moving`, `crouched`, `airborne` and `rested` variants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ShotError>,
    /// Each projectile arrives instantly along a ray instead of flying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hitscan: Option<Hitscan>,
    /// The holder's view shakes with each shot. Drawn only by the holder's
    /// own game, from the shot it already sees: nothing is sent for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kick: Option<Kick>,
    /// The projectiles' size against their holder's, 0.1 to 10, as a v20
    /// script's `scale` on the projectiles it made: it grows their look
    /// and blast and, unless [`ProjectileDef::fixed_damage`], their
    /// damage. Their speed is the shot's.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale: f32,
    /// It takes no rounds from the magazine, as a script that fired
    /// without spending any (Tier+Tactical's light machine gun's
    /// `onFire2`, a free second round each cycle).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// The projectile lobbed to come down about where the holder looks,
    /// in place of flying at its speed along the aim (Tier+Tactical's
    /// mortar).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lob: Option<Lob>,
}
/// [`Shot::lob`], as the mortar's `onFire` threw its shell: `speed` along
/// the aim, plus upward the distance from the holder's feet to where the
/// look meets something (`otherwise` when nothing within `range` times
/// their scale) over `distance_divisor`, plus along the world's x and -z
/// (v20's x and y) each a whole number from 0 to that axis's
/// `jitter_steps` over its `jitter_divisor`. Neither the holder's velocity
/// nor their scale is added, as the script made the projectile itself.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lob {
    /// Units a second along the aim, 0 to 200 (`18.25`).
    pub speed: f32,
    /// How far the look reaches, 1 to 1000 (`300`).
    pub range: f32,
    /// The distance taken when it meets nothing, 0 to `range` (`100`).
    pub otherwise: f32,
    /// 0.5 to 100 (`%dist / 3.75`).
    pub distance_divisor: f32,
    /// 0 to 16 each (`getRandom(0, 3)`).
    #[serde(default)]
    pub jitter_steps: [u32; 2],
    /// 1 to 100 each (`/ 6`).
    #[serde(default = "ones")]
    pub jitter_divisor: [f32; 2],
}
fn ones() -> [f32; 2] {
    [1.0; 2]
}
impl Lob {
    fn valid(&self) -> bool {
        (0.0..=200.0).contains(&self.speed)
            && (1.0..=1000.0).contains(&self.range)
            && (0.0..=self.range).contains(&self.otherwise)
            && (0.5..=100.0).contains(&self.distance_divisor)
            && self.jitter_steps.iter().all(|&n| n <= 16)
            && self
                .jitter_divisor
                .iter()
                .all(|d| (1.0..=100.0).contains(d))
    }
}
/// [`ProjectileDef::slow`], Tier+Tactical's `TT_dampenVelocity(%col,
/// divisor)` in a bullet's `damage`: each hit divides the player's velocity
/// by `divisor` and lowers their speeds to a share that falls with every
/// hit, from halfway to the floor `1 / (3 · divisor)` down to it, back to
/// normal 200 ms after the last.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slow {
    /// 1 to 10.
    pub divisor: f32,
}
impl Slow {
    /// The share of their speeds a player keeps after a hit, from what
    /// they kept before it (None when not slowed).
    pub fn after_hit(&self, before: Option<f32>) -> f32 {
        let floor = 1.0 / (3.0 * self.divisor);
        match before {
            None => (1.0 + floor) / 2.0,
            Some(m) if m > floor => (m / self.divisor).max(floor),
            Some(m) => m,
        }
    }
    /// How long a slowdown lasts after the last hit, in ticks (120 a
    /// second): `TT_slow`'s 200 ms.
    pub const TICKS: u64 = 24;
}
/// [`Shot::kick`]: a Torque `CameraShake` on the shooter's own view, in
/// its units (about 10 degrees of turn per unit of amplitude), fading out
/// over `seconds`. With a `radius`, players within it feel it too, weaker
/// with distance as an explosion's shake (a v20 gun's recoil blast).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kick {
    /// 0 to 1.
    pub amplitude: f32,
    /// Shakes a second, 0.1 to 30.
    #[serde(default = "default_kick_frequency")]
    pub frequency: f32,
    /// 0.05 to 2.
    #[serde(default = "default_kick_seconds")]
    pub seconds: f32,
    /// How far other players feel it, 0 to 100 units; 0 (the default)
    /// shakes only the shooter.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub radius: f32,
}
fn is_zero_f32(n: &f32) -> bool {
    *n == 0.0
}
fn default_kick_frequency() -> f32 {
    2.0
}
fn default_kick_seconds() -> f32 {
    0.5
}
fn default_moving_speed() -> f32 {
    0.1
}
fn one_projectile() -> u32 {
    1
}
impl Shot {
    /// The projectiles the shot flies in place of the image's.
    pub fn projectile_refs(&self) -> impl Iterator<Item = &String> {
        self.moving_projectile
            .iter()
            .chain(self.rested.as_ref().and_then(|r| r.projectile.as_ref()))
    }
    /// One projectile straight along the aim: an image without `shot`.
    pub const SINGLE: Shot = Shot {
        projectiles: 1,
        spread: 0.0,
        recoil: 0.0,
        recoil_vertical: None,
        moving_spread: None,
        moving_speed: 0.1,
        crouched_spread: None,
        airborne_spread: None,
        moving_projectile: None,
        rested: None,
        error: None,
        hitscan: None,
        kick: None,
        scale: 1.0,
        free: false,
        lob: None,
    };
    /// The velocity the recoil adds to a shooter aiming along `direction`
    /// (a unit vector, Y up), before the projectiles inherit it.
    pub fn recoil_velocity(&self, direction: glam::Vec3) -> glam::Vec3 {
        let vertical = self.recoil_vertical.unwrap_or(self.recoil);
        -glam::Vec3::new(
            direction.x * self.recoil,
            direction.y * vertical,
            direction.z * self.recoil,
        )
    }
    /// The spread of a shot from a holder moving at `speed`, `idle_ticks`
    /// after their last shot (None for never): moving spread while moving,
    /// else the rested spread once rested, else `spread`.
    pub fn spread_for(&self, speed: f32, idle_ticks: Option<u64>) -> f32 {
        if let Some(moving) = self.moving_spread
            && speed > self.moving_speed
        {
            return moving;
        }
        match self.rested_at(speed, idle_ticks) {
            Some(r) => r.spread,
            None => self.spread,
        }
    }
    /// [`Self::spread_for`] for a holder crouched or not and on the ground
    /// (or riding) or not: `airborne_spread` off the ground, else
    /// `crouched_spread` crouched and not moving, when tighter.
    pub fn spread_in(
        &self,
        speed: f32,
        idle_ticks: Option<u64>,
        crouched: bool,
        grounded: bool,
    ) -> f32 {
        if !grounded && let Some(airborne) = self.airborne_spread {
            return airborne;
        }
        let spread = self.spread_for(speed, idle_ticks);
        let moving = self.moving_spread.is_some() && speed > self.moving_speed;
        match self.crouched_spread {
            Some(crouched_spread) if crouched && !moving => crouched_spread.min(spread),
            _ => spread,
        }
    }
    /// The projectile a shot flies in place of the image's, if any: the
    /// moving one while moving, else the rested one once rested.
    pub fn projectile_for(&self, speed: f32, idle_ticks: Option<u64>) -> Option<&String> {
        if speed > self.moving_speed
            && let Some(moving) = &self.moving_projectile
        {
            return Some(moving);
        }
        self.rested_at(speed, idle_ticks)?.projectile.as_ref()
    }
    /// [`Shot::rested`] when a shot `idle_ticks` after the last, at `speed`,
    /// is rested.
    fn rested_at(&self, speed: f32, idle_ticks: Option<u64>) -> Option<&Rested> {
        self.rested.as_ref().filter(|r| {
            (!r.still || speed <= self.moving_speed)
                && idle_ticks.is_none_or(|t| t >= u64::from(r.after_ticks))
        })
    }
}
/// [`Shot::error`]: each tick (120 a second) a holder's error rises by
/// `1 / rise_ticks` while the trigger is held or a shot was fired within
/// `recover_ticks`, and falls by `1 / fall_ticks` otherwise, between 0 and
/// 1; a shot's spread is `min` at error 0 and `max` at 1, as Halo's
/// `weapon_trigger` error runs (`weapons.c`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShotError {
    pub min: f32,
    pub max: f32,
    pub rise_ticks: u32,
    pub fall_ticks: u32,
    /// How long after a shot the error keeps rising with the trigger up:
    /// the trigger's recovering state, a round's own period.
    pub recover_ticks: u32,
}
impl ShotError {
    pub fn valid(&self) -> bool {
        (0.0..=1.0).contains(&self.min)
            && (0.0..=1.0).contains(&self.max)
            && self.min <= self.max
            && (1..=7200).contains(&self.rise_ticks)
            && (1..=7200).contains(&self.fall_ticks)
            && self.recover_ticks <= 7200
    }
    /// The error a tick on, from `error`.
    pub fn step(&self, error: f32, rising: bool) -> f32 {
        if rising {
            (error + 1.0 / self.rise_ticks as f32).min(1.0)
        } else {
            (error - 1.0 / self.fall_ticks as f32).max(0.0)
        }
    }
    /// The spread at `error`.
    pub fn spread(&self, error: f32) -> f32 {
        self.min + (self.max - self.min) * error.clamped(0.0, 1.0)
    }
}
/// [`Shot::rested`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rested {
    /// Ticks since the holder's last shot (120 a second), 1 to 1200.
    pub after_ticks: u32,
    /// The spread of that shot, 0 to 1.
    pub spread: f32,
    /// Only while the holder moves no faster than the shot's
    /// `moving_speed`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// The projectile that shot flies in place of the image's, of this
    /// pack or one it depends on (Tier+Tactical's Assault Rifle fires a
    /// truer round after a pause).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projectile: Option<String>,
}
/// [`Shot::hitscan`]: the image's projectile arrives at once where a ray
/// from the muzzle (or the eye) first meets something, and does there what
/// it would have done on landing: its contact, damage, push, brick impact
/// and explosion. v20 raycast weapons worked this way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hitscan {
    /// Units, 1 to 8192, times the shooter's scale.
    pub range: f32,
    /// The range while the shooter moves faster than the shot's
    /// `moving_speed` (Tier+Tactical's guns reach less on the move).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving_range: Option<f32>,
    /// Cast from the eye along the look rather than from the muzzle, so a
    /// scope's shot lands on its crosshair.
    #[serde(default)]
    pub from_eye: bool,
    /// A muzzle shot is cast from the eye instead when something stands
    /// within this many units of the eye along the look, so a gun held
    /// against a wall cannot shoot through it (Bushido's raycasting
    /// guns' `checkForObstruction`): 0.1 to 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_within: Option<f32>,
    /// A muzzle shot aims at what the eye's look meets within `range` (or
    /// its end), so it lands on the crosshair from a muzzle off to the
    /// side (the 1019 Adventure Pack's `getLOSPoint`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converge: bool,
    /// The streak each player draws from the muzzle to where the ray ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracer: Option<Tracer>,
    /// A projectile exploded where it lands, by id or datablock name, from
    /// this pack or any other loaded (`raycastExplosionProjectile`): its
    /// explosion's effects and sound, and its blast, in place of the landing
    /// projectile's own explosion.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub explosion: String,
    /// A projectile flown from the muzzle to where the ray ended, by id or
    /// datablock name, from this pack or any other loaded: a raycasting
    /// script's `raycastTracerProjectile`, seen by everyone, which still
    /// pushes and knocks loose bricks as it lands.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub flown: String,
    /// Sounds where it lands on a player, and on anything else
    /// (`raycastExplosionPlayerSound`, `raycastExplosionBrickSound`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub player_sound: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub other_sound: String,
    /// Landing sounds a script drew at random before each shot (`if
    /// (getRandom(0, 1)) %this.TT_raycastExplosionBrickSound = A; else
    /// ... = B;`, then `Parent::onFire`): each shot plays one pair, drawn
    /// alike by its every ray, up to [`HitSounds::MAX`]. A side a pair
    /// leaves out keeps `player_sound` or `other_sound`; an empty one
    /// plays nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<HitSounds>,
    /// The direct damage each ray deals, -100 to 100, in place of its
    /// projectile's: a script that set the damage field before
    /// `Parent::onFire` (a knife's slash and its weaker stab, each a fire
    /// state of its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<f32>,
    /// The ray glances off what it meets and goes on (ShortRifleKai's
    /// `raycastRicochets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ricochet: Option<Ricochet>,
    /// The ray carries a strength that the surfaces it meets wear down;
    /// a landing deals the shot's damage times that strength. Not with
    /// `ricochet`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<TraceStrength>,
}
/// [`Hitscan::trace`]: the ray starts with strength 1. At each landing on
/// something other than a player it either glances off (when the angle it
/// struck at, measured from the surface's normal as the cosine, is under
/// the surface's `ricochet` times a draw between 0 and 1, so shallower
/// angles glance more often and a `ricochet` of 0 never does), keeping
/// `loss` of its strength, or goes through (the surface's `penetration`
/// of its strength, straight on), or stops. It also stops when its
/// strength falls under `floor`, after `max_landings` landings, or at the
/// end of its range. Landing on a player stops it, after its damage. What
/// range is left after a landing is multiplied by the strength then, and
/// the seeded draws make a shot repeatable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceStrength {
    /// Most landings, including the first, 1 to 16.
    pub max_landings: u32,
    /// The share of its strength a glancing ray keeps, 0 to 1.
    #[serde(default = "TraceStrength::default_loss")]
    pub loss: f32,
    /// The far face of what it went through is a landing like any other: a
    /// fresh glance draw against that face and the surface's `penetration`
    /// share again (so a wall costs that share twice), as when the engine
    /// traces on from inside and meets the shape again. Off, the far face
    /// is only the way out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exit_lands: bool,
    /// The strength under which it stops, 0 to 1.
    #[serde(default = "TraceStrength::default_floor")]
    pub floor: f32,
    /// How far a ray strays, 0 to 1: a glancing ray's turn is eased off
    /// the normal and bent toward a random direction by this times the
    /// cosine it struck at, and a ray going through strays by this times
    /// what it has lost.
    #[serde(default = "TraceStrength::default_scatter")]
    pub scatter: f32,
    /// How each kind of surface treats it, by the surface's name as map
    /// materials and `surface_kind` give it; up to 32.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, TraceSurface>,
    /// Any surface not named above: by default it stops the ray.
    #[serde(default)]
    pub other: TraceSurface,
    /// What a player's body does to the ray after taking its damage: the
    /// `penetration` share of its strength goes on out of the body
    /// (`depth` as for any surface; a body never glances it). The default
    /// stops the ray at the first player.
    #[serde(default)]
    pub players: TraceSurface,
}
impl TraceStrength {
    fn default_loss() -> f32 {
        0.9
    }
    fn default_floor() -> f32 {
        0.1
    }
    fn default_scatter() -> f32 {
        0.5
    }
    fn valid(&self) -> bool {
        (1..=16).contains(&self.max_landings)
            && (0.0..=1.0).contains(&self.loss)
            && (0.0..=1.0).contains(&self.floor)
            && (0.0..=1.0).contains(&self.scatter)
            && self.surfaces.len() <= 32
            && self
                .surfaces
                .iter()
                .all(|(k, v)| !k.is_empty() && k.len() <= 128 && v.valid())
            && self.other.valid()
            && self.players.valid()
    }
}
/// What one kind of surface does to a [`TraceStrength`] ray.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TraceSurface {
    /// Glances the ray when the cosine of its angle to the normal is under
    /// this times a draw, 0 to 1.
    pub ricochet: f32,
    /// The share of its strength the ray keeps going through, 0 to 1; 0
    /// stops it.
    pub penetration: f32,
    /// Thickness loss, in units, 0 to 1000; 0 is none. Through `t` units
    /// of the surface the ray also keeps `1 - t * (1 - penetration) /
    /// depth` of its strength, so a thick slab costs more than a thin one
    /// of the same stuff.
    pub depth: f32,
}
impl TraceSurface {
    fn valid(&self) -> bool {
        (0.0..=1.0).contains(&self.ricochet)
            && (0.0..=1.0).contains(&self.penetration)
            && (0.0..=1000.0).contains(&self.depth)
    }
    /// The share of its strength a ray keeps through `thickness` units of
    /// this surface, beyond `penetration` ([`Self::depth`]).
    pub fn thickness_share(&self, thickness: f32) -> f32 {
        if self.depth > 0.0 {
            (1.0 - thickness * (1.0 - self.penetration) / self.depth).clamped(0.0, 1.0)
        } else {
            1.0
        }
    }
}
/// [`Hitscan::ricochet`]: after each landing the ray turns off the surface
/// it met, mirrored about its face, and goes on with the range it has left
/// from there, landing again as it did the first time (contact, damage,
/// push, explosion, sound, a streak from where it turned). Once it has
/// turned, the shooter can be hit too.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ricochet {
    /// The most times it turns, 1 to 8.
    pub times: u32,
    /// Direct damage added for each landing before this one, -100 to 100;
    /// a landing deals -100 to 100 in all.
    #[serde(default)]
    pub damage: f32,
    /// The share of the shot's own damage it deals to the shooter, 0 to 1,
    /// with nothing added.
    #[serde(default = "default_ricochet_self")]
    pub shooter: f32,
}
fn default_ricochet_self() -> f32 {
    1.0
}
impl Hitscan {
    /// Within its limits; `what` names it in the error.
    fn validate(&self, what: &str) -> Result<()> {
        let sounds = self
            .sounds
            .iter()
            .flat_map(|s| [&s.player, &s.other])
            .flatten();
        ensure!(
            [
                &self.explosion,
                &self.flown,
                &self.player_sound,
                &self.other_sound
            ]
            .into_iter()
            .chain(sounds)
            .all(|t| t.len() <= 128)
                && self.sounds.len() <= HitSounds::MAX,
            "Invalid hitscan of {what}: explosion, flown projectile and sounds up to 128 \
             bytes, at most {} sound pairs",
            HitSounds::MAX
        );
        ensure!(
            (1.0..=8192.0).contains(&self.range)
                && self
                    .moving_range
                    .is_none_or(|r| (1.0..=8192.0).contains(&r))
                && self.eye_within.is_none_or(|r| (0.1..=50.0).contains(&r))
                && self.damage.is_none_or(|d| (-100.0..=100.0).contains(&d))
                && self.tracer.is_none_or(|t| {
                    t.color.iter().all(|c| (0.0..=1.0).contains(c))
                        && t.width > 0.0
                        && t.width <= 1.0
                        && t.seconds > 0.0
                        && t.seconds <= 2.0
                        && (1..=1000).contains(&t.every)
                })
                && self.ricochet.is_none_or(|r| {
                    (1..=8).contains(&r.times)
                        && (-100.0..=100.0).contains(&r.damage)
                        && (0.0..=1.0).contains(&r.shooter)
                })
                && self.trace.as_ref().is_none_or(|t| t.valid())
                && (self.trace.is_none() || self.ricochet.is_none()),
            "Invalid hitscan of {what}: range 1 to 8192, eye_within 0.1 to 50, damage -100 \
             to 100, tracer colour 0 to 1, width to 1, seconds to 2, every 1 to 1000, ricochet 1 to 8 times, \
             damage -100 to 100, shooter 0 to 1, trace 1 to 16 landings with loss, floor, scatter, \
             ricochet and penetration 0 to 1, at most 32 surfaces, not with ricochet"
        );
        Ok(())
    }
    /// The landing sound for a ray meeting a player or anything else, with
    /// `draw` (0 to 1) picking the shot's pair.
    pub fn sound(&self, player: bool, draw: f32) -> &str {
        let pair = (!self.sounds.is_empty()).then(|| {
            let n = self.sounds.len();
            &self.sounds[((draw * n as f32) as usize).min(n - 1)]
        });
        let (own, picked) = if player {
            (&self.player_sound, pair.and_then(|p| p.player.as_ref()))
        } else {
            (&self.other_sound, pair.and_then(|p| p.other.as_ref()))
        };
        picked.unwrap_or(own)
    }
}
/// One of [`Hitscan::sounds`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitSounds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}
impl HitSounds {
    /// The most pairs a hitscan draws from.
    pub const MAX: usize = 8;
}
/// A hitscan shot's streak, drawn on every player's screen from their own
/// copy of the weapons pack: the shot sends only where it ended.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tracer {
    /// RGBA, 0 to 1.
    pub color: [f32; 4],
    /// Units, up to 1.
    #[serde(default = "default_tracer_width")]
    pub width: f32,
    /// Up to 2.
    #[serde(default = "default_tracer_seconds")]
    pub seconds: f32,
    /// Only every this-many-th round fired since the image came up draws
    /// its streak (a belt with a tracer every fifth round): 1 to 1000, 1
    /// all of them.
    #[serde(
        default = "default_tracer_every",
        skip_serializing_if = "is_every_round"
    )]
    pub every: u32,
}
fn default_tracer_every() -> u32 {
    1
}
fn is_every_round(n: &u32) -> bool {
    *n == 1
}
fn default_tracer_width() -> f32 {
    0.04
}
fn default_tracer_seconds() -> f32 {
    0.08
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub ui_name: String,
    pub image: String,
    pub model: String,
    pub icon: String,
    pub can_drop: bool,
    pub sport: bool,
    /// Only scripts put it in the world (v20's `ItemData` with no
    /// `uiName`, such as a dead player's ammo bag): no spawn list, loadout
    /// or `/give` offers it, and it needs no `ui_name`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// A name everyone sees above the item where it lies, as v20's
    /// `setShapeName` on an item (an ammo box's round count): up to 32
    /// characters.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Where it lies, it turns slowly about its up axis, once every three
    /// seconds, as a v20 item whose `onAdd` set `%obj.rotate = true` (an
    /// ammo box). Only its look turns.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rotate: bool,
    /// The sequence the item's shape loops while it lies in the world, as
    /// a script's `%obj.playThread(0, <sequence>)` in `ItemData::onAdd`
    /// did (Slayer CTF's waving flag). Empty: it lies still.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub idle: String,
    /// A dropped copy stays where it lies until someone takes it or the
    /// world resets, rather than popping after ten seconds as v20's drops
    /// do (a rifle a soldier put down in a mission).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lingers: bool,
    /// Where it lies it is taken only when a rule picks it up for the Use
    /// key (`pick_up`), not by walking over it as v20's items are.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub use_only: bool,
}
impl Default for Item {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            ui_name: String::new(),
            image: String::new(),
            model: String::new(),
            icon: String::new(),
            can_drop: true,
            sport: false,
            hidden: false,
            label: String::new(),
            rotate: false,
            idle: String::new(),
            lingers: false,
            use_only: false,
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Explosion {
    pub effect: String,
    pub damage: f32,
    pub radius: f32,
    pub impulse: f32,
    pub impulse_radius: f32,
    /// `impulseVertical`: a straight-up push alongside the radial one.
    pub impulse_vertical: f32,
    pub burn_seconds: f32,
    /// A blast whose damage holds, then falls in a line: `damage` out to
    /// `core_radius`, then straight down to `edge_damage` times `damage` at
    /// `radius`, and nothing past it. Left at 0 (`edge_damage`), the damage
    /// falls off as v20's does, quadratically from the middle. Both up to
    /// the radius, and `edge_damage` up to 1.
    pub core_radius: f32,
    pub edge_damage: f32,
    /// Within this distance of the blast's centre (scaled with the
    /// projectile) whatever the blast reaches takes a lethal hit, whatever
    /// the falloff would give: a rocket's kill radius. 0: none.
    pub kill_radius: f32,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrickImpact {
    pub radius: f32,
    pub direct: bool,
    pub force: f32,
    pub max_volume: f32,
    pub max_floating_volume: f32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectileDef {
    pub id: String,
    pub name: String,
    pub model: String,
    pub speed: f32,
    pub inherit: f32,
    pub gravity: f32,
    pub lifetime_ticks: u32,
    pub fade_ticks: u32,
    pub arm_ticks: u32,
    /// Latest an unarmed projectile arms, in ticks: each shot arms at a
    /// random tick from `arm_ticks` to this (AA's M203 arms between 0.1 and
    /// 0.7 seconds). 0, or below `arm_ticks`, arms at `arm_ticks` exactly.
    pub arm_ticks_max: u32,
    pub ballistic: bool,
    pub elasticity: f32,
    pub friction: f32,
    /// What a bounce keeps off a surface of each authored kind, times
    /// `elasticity` (a grenade bounces off wood and glass harder than off
    /// dirt). A kind left out keeps `elasticity`; each 0 to 2.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub elasticity_surfaces: BTreeMap<String, f32>,
    /// The effect (an explosion effect, as `bounce_effect` names one) a
    /// bounce off a surface of each authored kind makes, in place of
    /// `bounce_effect`: a grenade's different knock off wood, dirt and metal.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bounce_surfaces: BTreeMap<String, String>,
    pub damage: f32,
    pub damage_type: String,
    pub radius_damage_type: String,
    pub impulse: f32,
    pub vertical: f32,
    pub explode_player: bool,
    pub explode_death: bool,
    pub collide_players: bool,
    /// Never meets its shooter's body: it flies through it, as a thrown grenade does
    /// (`ThrowWeaponPickup.Touch` skips the Instigator). The default: it may come back
    /// to the shooter after leaving their body.
    pub pass_source: bool,
    pub explosion: Explosion,
    pub brick: BrickImpact,
    pub bounce_effect: String,
    pub stick_effect: String,
    pub blood_effect: String,
    pub bounce_angle: f32,
    pub min_stick_speed: f32,
    pub trail: String,
    pub sound: String,
    pub light_radius: f32,
    pub light_color: [f32; 3],
    pub sport_image: Option<String>,
    pub rest_speed: f32,
    /// A bounce that would leave it slower than this (native units/second) settles it instead: it stops, and makes no
    /// bounce effect, sound or on-bounce children (a thrown grenade under 20 source units a second stops bouncing).
    /// 0 leaves every bounce an impact.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub settle_speed: f32,
    /// Native units from its centre to what it rests on: a grenade lies this far above the floor
    /// it touched, so where it goes off (`on_explosion`'s `body`) is the contact point lifted by it.
    /// 0 for a point projectile.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub collision_radius: f32,
    /// Explode on this bounce (a grenade that pops on its third knock);
    /// 0 leaves bounces to `arm_ticks` and the lifetime.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub max_bounces: u32,
    /// Smaller projectiles it throws out as it flies, bounces or explodes
    /// (flak sparks, a molotov's embers, a cluster bomb): one set, or a
    /// list of up to 4 (a grenade's shrapnel and its smoke trails).
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub children: Vec<Children>,
    /// Hurts whatever stands near it every so often while it lives (fire,
    /// gas, a lingering ember).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aura: Option<Aura>,
    /// Slows a player it hits directly, as Tier+Tactical's submachine gun
    /// and machine gun bullets do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slow: Option<Slow>,
    /// Its direct damage changes with the distance it has flown, as a Halo
    /// projectile's air damage range does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub falloff: Option<Falloff>,
    /// It turns toward a player or vehicle it picks as it is made, as a
    /// guided shot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homing: Option<Homing>,
    /// A ribbon it leaves behind it as it flies, drawn by each player's own
    /// game from where the projectile has been.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrail: Option<Contrail>,
    /// A lens flare on the light it carries (`light_radius`): a sprite
    /// drawn at the projectile, sized and faded by the camera's distance as an
    /// effect light's flare is. Its texture is an Add-On presentation texture
    /// key, as a particle's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flare: Option<bri_content::effects::Flare>,
    /// Its direct damage stays as authored at any scale, where v20's own
    /// `ProjectileData::damage` scaled it with the projectile: projectiles
    /// whose `damage` method dealt `directDamage` as it was.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fixed_damage: bool,
    /// A sound its script's `onCollision` played each time it hit
    /// something (a sports ball's bounce).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision_sound: Option<CollisionSound>,
    /// What it does to a player it hits, as a sports ball ([`SportHit`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sport_hit: Option<SportHit>,
    /// A player it hits becomes this player type, dismounted, keeping their
    /// colours (`horseRayProjectile::onCollision`). It does no damage.
    /// Not stable yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turns_into: Option<String>,
    /// The mark it leaves where it hits a brick (a bullet hole), drawn by
    /// every player until it fades or the brick goes. None leaves no mark,
    /// as v20's own projectiles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decal: Option<Decal>,
    /// It sticks to any player or vehicle it hits, whatever the speed or
    /// angle, and rides along with it (a sticky grenade). Off: v20's
    /// sticking, in place, only to what it meets fast and steep enough.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stick_to_bodies: bool,
    /// The explosion effect it makes by what it lands on, in place of
    /// `explosion.effect`: sparks off a vehicle, dust off the ground.
    /// Effects only: the blast's damage and push stay `explosion`'s.
    #[serde(skip_serializing_if = "Impacts::is_empty")]
    pub impacts: Impacts,
    /// A fuse that starts burning when something happens to the projectile
    /// rather than at launch: a grenade that goes off a moment after its
    /// first bounce, or once it lies still ([`Fuse`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuse: Option<Fuse>,
}
/// When a projectile's [`Fuse`] starts burning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FuseStart {
    /// At its first bounce.
    Bounce,
    /// When it lies still: a bounce that leaves it slower than
    /// [`ProjectileDef::rest_speed`], or sticking to anything.
    Rest,
}
/// A fuse that starts at a moment of the flight ([`ProjectileDef::fuse`]).
/// It goes off `ticks` after it starts, and never before the projectile is
/// `not_before_ticks` old.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fuse {
    pub start: FuseStart,
    /// How long it burns, in ticks (120 a second), 1 to 36000.
    pub ticks: u32,
    /// The least age it may go off at, in ticks (0 to 36000).
    #[serde(default)]
    pub not_before_ticks: u32,
    /// The explosion effect played where it starts burning, a plasma
    /// grenade's flare and beeping.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
}
/// [`ProjectileDef::falloff`]: its direct damage is `damage` up to `near`
/// units from where it was fired, `far_damage` from `far` on, and moves in
/// a line between.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Falloff {
    /// 0 to 10000.
    pub near: f32,
    /// `near` to 10000.
    pub far: f32,
    /// 0 to 100.
    pub far_damage: f32,
}
impl Falloff {
    /// The damage after flying `distance`, from the `damage` it starts with.
    pub fn damage_at(&self, damage: f32, distance: f32) -> f32 {
        let span = (self.far - self.near).max(f32::EPSILON);
        let along = ((distance - self.near) / span).clamped(0.0, 1.0);
        damage + (self.far_damage - damage) * along
    }
}
/// [`ProjectileDef::homing`]: as it is made it picks the nearest player or
/// vehicle (not its shooter, nothing `can_affect` refuses) within `range`
/// units and `angle` radians of the way it is flying, then turns toward
/// that target by at most `turn_rate` radians a second, keeping its speed.
/// It flies straight on without one, and when its target is gone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Homing {
    /// Radians a second, above 0 to 20.
    pub turn_rate: f32,
    /// Units, 1 to 1000.
    pub range: f32,
    /// Radians either side of its heading, 0 to 3.2.
    pub angle: f32,
}
fn one_f32() -> f32 {
    1.0
}
/// [`ProjectileDef::contrail`]: a ribbon of textured quads through the points
/// the projectile has passed, a camera-facing strip (`rate` points a second,
/// each a quad to the next) whose width and colour change with a point's age
/// along `keys` (linear between them) and which is gone when the last key's
/// age is reached. Presentation only: nothing is sent while it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contrail {
    /// An Add-On presentation texture key, as a particle's.
    pub texture: String,
    /// Points a second, 1 to 240.
    pub rate: f32,
    /// 2 to 8 keys, ages ascending from 0 and ending by 10 seconds.
    pub keys: Vec<ContrailKey>,
    /// Added to the picture behind (light) rather than blended over it.
    #[serde(default)]
    pub additive: bool,
    /// Times the texture repeats along the ribbon from a point's birth to the
    /// last key's age (its length); 0.01 to 64.
    #[serde(default = "one_f32")]
    pub repeats: f32,
}
/// One key of a [`Contrail`]: at `age` seconds a point is `width` units wide
/// and `color` (RGB, and alpha as opacity).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContrailKey {
    pub age: f32,
    /// 0 to 100 units.
    pub width: f32,
    pub color: [f32; 4],
}
impl Contrail {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.texture.is_empty()
                && self.texture.len() <= 256
                && !self.texture.contains(':')
                && !self.texture.contains('\\')
                && !self.texture.chars().any(char::is_control)
                && self.texture.split('/').all(|s| !s.is_empty() && s != "..")
                && self.rate.is_finite()
                && (1.0..=240.0).contains(&self.rate)
                && self.repeats.is_finite()
                && (0.01..=64.0).contains(&self.repeats)
                && (2..=8).contains(&self.keys.len())
                && self.keys[0].age == 0.0
                && self.keys.windows(2).all(|k| k[0].age < k[1].age)
                && self.keys.last().is_some_and(|k| k.age <= 10.0)
                && self.keys.iter().all(|k| {
                    k.age.is_finite()
                        && (0.0..=100.0).contains(&k.width)
                        && k.color
                            .iter()
                            .all(|c| c.is_finite() && (0.0..=4.0).contains(c))
                }),
            "Invalid contrail: a texture key, 1 to 240 points a second, repeats 0.01 to 64, 2 to 8 keys by \
             rising age from 0 to at most 10 s, widths to 100, colours 0 to 4"
        );
        Ok(())
    }
    /// The width and colour of a point `age` seconds old (None once it has
    /// gone).
    pub fn at(&self, age: f32) -> Option<(f32, [f32; 4])> {
        let end = self.keys.last()?.age;
        if !(0.0..end).contains(&age) {
            return None;
        }
        let pair = self.keys.windows(2).find(|k| age < k[1].age)?;
        let t = (age - pair[0].age) / (pair[1].age - pair[0].age);
        Some((
            pair[0].width + (pair[1].width - pair[0].width) * t,
            std::array::from_fn(|i| pair[0].color[i] + (pair[1].color[i] - pair[0].color[i]) * t),
        ))
    }
}
/// A projectile's explosion effect by what it lands on, each an explosion
/// effect as `Explosion::effect` names one. One left empty, and a burst in
/// the air, play `explosion.effect`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Impacts {
    /// Authored surface kinds take precedence over broad target categories.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, String>,
    /// A player, or a creature or object an Add-On spawned.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub player: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub vehicle: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub brick: String,
    /// The map: its terrain, buildings and the shapes its script moves.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub map: String,
}
impl Impacts {
    pub fn is_empty(&self) -> bool {
        self.all().iter().all(|e| e.is_empty())
    }
    /// Every surface's effect: player, vehicle, brick, map.
    pub fn all(&self) -> Vec<&str> {
        [&self.player, &self.vehicle, &self.brick, &self.map]
            .into_iter()
            .map(String::as_str)
            .chain(self.surfaces.values().map(String::as_str))
            .collect()
    }
}
/// A projectile's mark on a static hit face. Authored images retain their
/// full UV/alpha coverage; content without an image uses the stock soft disc.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecalBlend {
    #[default]
    Alpha,
    Additive,
    Multiply,
    DoubleMultiply,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decal {
    #[serde(default)]
    pub blend: DecalBlend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Texture overrides for the map's authored surface kinds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, String>,
    /// Complete authored marks by surface; null explicitly leaves no mark.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, Option<DecalProfile>>,
    /// Unknown surfaces leave no mark instead of using the default style.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_profile: bool,
    /// Final seconds spent fading, at most the mark's lifetime. None keeps
    /// the stock one-second fade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_seconds: Option<f32>,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub rotation_degrees: f32,
    /// Across, in units at scale 1: 0.02 to 4.
    pub size: f32,
    /// Its colour and opacity in the middle, each 0 to 1. A bullet hole's
    /// near black by default.
    #[serde(default = "Decal::hole")]
    pub color: [f32; 4],
    /// How long it stays, in seconds: 0.5 to 600.
    #[serde(default = "Decal::stays")]
    pub seconds: f32,
}
/// One surface's complete mark. Ranges are sampled from the shared host cue id,
/// so clients choose the same size, lifetime and rotation without extra packets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecalProfile {
    pub texture: String,
    #[serde(default)]
    pub blend: DecalBlend,
    pub size: [f32; 2],
    pub color: [f32; 4],
    pub seconds: [f32; 2],
    pub fade_seconds: f32,
    #[serde(default)]
    pub rotation_degrees: [f32; 2],
}
fn decal_texture_valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && !s.contains([':', '\\'])
        && !s.starts_with('/')
        && s.split('/').all(|p| p != ".." && !p.is_empty())
}
impl DecalProfile {
    pub fn valid(&self) -> bool {
        let range = |v: [f32; 2], min: f32, max: f32| {
            v[0] <= v[1] && v.iter().all(|v| v.is_finite() && (min..=max).contains(v))
        };
        decal_texture_valid(&self.texture)
            && range(self.size, 0.02, 12.)
            && range(self.seconds, 0.5, 600.)
            && range(self.rotation_degrees, -36000., 36000.)
            && self
                .color
                .iter()
                .all(|c| c.is_finite() && (0.0..=1.0).contains(c))
            && self.fade_seconds.is_finite()
            && (0.0..=600.).contains(&self.fade_seconds)
    }
}
impl Decal {
    pub fn textures(&self) -> impl Iterator<Item = &str> {
        self.texture
            .iter()
            .chain(self.surfaces.values())
            .map(String::as_str)
            .chain(self.profiles.values().flatten().map(|p| p.texture.as_str()))
    }
    /// Resolve a mark once before drawing, retaining legacy texture overrides
    /// for packages without complete surface profiles.
    pub fn for_surface(&self, surface: Option<&str>, seed: u64) -> Option<Self> {
        if let Some(profile) = surface.and_then(|name| self.profiles.get(name)) {
            let profile = profile.as_ref()?;
            let mut state = seed ^ 0x9e3779b97f4a7c15;
            let mut sample = |range: [f32; 2]| {
                state = state.wrapping_add(0x9e3779b97f4a7c15);
                let mut mixed = state;
                mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d049bb133111eb);
                let unit = ((mixed ^ (mixed >> 31)) >> 40) as f32 / 16777216.;
                range[0] + (range[1] - range[0]) * unit
            };
            return Some(Self {
                texture: Some(profile.texture.clone()),
                blend: profile.blend,
                size: sample(profile.size),
                color: profile.color,
                seconds: sample(profile.seconds),
                fade_seconds: Some(profile.fade_seconds),
                rotation_degrees: sample(profile.rotation_degrees),
                surfaces: BTreeMap::new(),
                profiles: BTreeMap::new(),
                require_profile: false,
            });
        }
        if self.require_profile {
            return None;
        }
        let mut selected = self.clone();
        if let Some(texture) = surface.and_then(|name| self.surfaces.get(name)) {
            selected.texture = Some(texture.clone());
        }
        selected.surfaces.clear();
        selected.profiles.clear();
        Some(selected)
    }
    fn hole() -> [f32; 4] {
        [0.04, 0.035, 0.03, 0.9]
    }
    fn stays() -> f32 {
        30.0
    }
    pub fn valid(&self) -> bool {
        self.textures().all(decal_texture_valid)
            && self.surfaces.len() <= 64
            && self.profiles.len() <= 64
            && self
                .profiles
                .keys()
                .all(|k| bri_content::surface::valid_name(k))
            && self.profiles.values().flatten().all(DecalProfile::valid)
            && self
                .fade_seconds
                .is_none_or(|s| s.is_finite() && (0.0..=600.).contains(&s))
            && self.rotation_degrees.is_finite()
            && self.rotation_degrees.abs() <= 36000.
            && self
                .surfaces
                .keys()
                .all(|k| bri_content::surface::valid_name(k))
            && self.size.is_finite()
            && (0.02..=12.0).contains(&self.size)
            && self.color.iter().all(|c| (0.0..=1.0).contains(c))
            && self.seconds.is_finite()
            && (0.5..=600.0).contains(&self.seconds)
    }
}
/// A sound played where a projectile hits something, bounce or not, as
/// `serverPlay3D(sound, ...)` in its `onCollision` (or a helper it calls)
/// did, with that script's own guards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollisionSound {
    /// The sound profile, by name or package id.
    pub profile: String,
    /// Only when moving faster than this, in units per second, before
    /// the hit; 0 to 1000.
    #[serde(default)]
    pub min_speed: f32,
    /// At most once in this many ticks (120 a second); 0 to 1200.
    #[serde(default)]
    pub gap_ticks: u32,
}
fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}
/// Projectiles a projectile throws out in random directions, each `speed`
/// fast plus `inherit` of its parent's velocity. Directions come from the
/// tick and the parent, so the host and every player agree with nothing
/// sent. A child may not have children of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Children {
    /// The child projectile, of this pack or one it depends on.
    pub projectile: String,
    /// How many each time, 1 to 16.
    #[serde(default = "one_u32")]
    pub count: u32,
    /// Units per second, 0 to 500.
    #[serde(default)]
    pub speed: f32,
    /// Share of the parent's velocity each child keeps, 0 to 1.
    #[serde(default)]
    pub inherit: f32,
    /// Every this many ticks of flight (120 a second, at least 4); 0 never.
    #[serde(default)]
    pub every_ticks: u32,
    /// Each time it bounces.
    #[serde(default)]
    pub on_bounce: bool,
    /// When it explodes.
    #[serde(default)]
    pub on_explode: bool,
    /// Each child goes off after a random number of ticks in this range,
    /// inclusive, as scripts scheduled each one's `explode` (cluster
    /// bomblets bursting one after another); 0 to 36000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuse_ticks: Option<[u32; 2]>,
    /// Up to this many each time, from `count`, chosen at random as a
    /// script's `getRandom(3, 4)` was; 0 is always `count`. At most 16.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub max_count: u32,
    /// Each child's velocity chosen along each axis apart, in place of a
    /// random direction at `speed`, as scripts built it from one
    /// `getRandom` per axis ([`Steps`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Steps>,
    /// Each time it hits something, bouncing off or bursting on it, as a
    /// script's `onCollision` threw them; not when it dies in the air.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_hit: bool,
    /// Each child flies along `(cos a, cos b, sin a)` (x, up, back) times
    /// `speed`, `a` and `b` whole degrees from 0 to 360 at random, as
    /// Tier+Tactical's `PrjLoop_emitPrj` built it: not one length, up to
    /// √2 × `speed`, and more of them flung up and down than a random
    /// direction would. Not with `steps`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub angles: bool,
    /// The limit is drawn again before each child past `count`, from
    /// `count` to `max_count`, as a loop `for(%i = 0; %i < getRandom(3, 5);
    /// %i++)` drew it, so the larger counts come up less often.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redraw: bool,
    /// With `every_ticks`, at most this many times, as a script loop's
    /// `PrjLoop_maxTicks`; 0 for as long as it lives. Up to 100000.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub max_times: u32,
}
/// [`Children::steps`]: along each axis (x right, y up, z back), a whole
/// number from that axis's `low` to `high` at random, plus its `offset`,
/// times its `step` units a second: `(getRandom(-3, 3) - 0.5) * 3.14`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steps {
    /// -100 to 100, each `low` at most its `high`.
    pub low: [i32; 3],
    pub high: [i32; 3],
    /// -100 to 100 each.
    #[serde(default)]
    pub offset: [f32; 3],
    /// -100 to 100 each.
    pub step: [f32; 3],
}
fn is_one_u32(n: &u32) -> bool {
    *n == 1
}
fn one_u32() -> u32 {
    1
}
/// [`ProjectileDef::children`]: one set as an object, or a list.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Children>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(Children),
        Many(Vec<Children>),
    }
    Ok(match Option::<OneOrMany>::deserialize(d)? {
        None => Vec::new(),
        Some(OneOrMany::One(c)) => vec![c],
        Some(OneOrMany::Many(c)) => c,
    })
}
/// Damage to everything within `radius` every `every_ticks` while the
/// projectile lives, stuck or flying, under the same rules as its
/// explosion's splash. Unlike an explosion it does not fall off with
/// distance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aura {
    /// Units, up to 16.
    pub radius: f32,
    /// Each pulse, up to 100.
    pub damage: f32,
    /// Ticks between pulses, 4 to 1200.
    pub every_ticks: u32,
    /// `$DamageType::<name>` for the kill message; empty is the
    /// projectile's `radius_damage_type`.
    #[serde(default)]
    pub damage_type: String,
    /// Sets those it hurts burning this long, up to 30 seconds.
    #[serde(default)]
    pub burn_seconds: f32,
    /// Only players (and bots and Add-On creatures, which stand in for
    /// them), not vehicles: a script's `$TypeMasks::PlayerObjectType`
    /// search.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub players_only: bool,
    /// An explosion effect of the pack on each one it hurts, at their
    /// scale (`%target.spawnExplosion(...)`): flames on a burning player.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
    /// A sound each player it hurts hears alone, at their ears (`play2D`).
    /// Up to 128 bytes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target_sound: String,
    /// At most this many pulses, then none for the rest of its life (a
    /// script loop's `PrjLoop_maxTicks`); 0 for as long as it lives. Up
    /// to 100000.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub max_pulses: u32,
    /// At most this many hurt each pulse, the first found (a script's
    /// search loop that `break`s after the first it damaged); 0 is all.
    /// Up to 64.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub max_targets: u32,
    /// What it does each pulse to a teammate or ally of its thrower in a
    /// mini-game with weapon damage on, 0 to 100, friendly fire or not
    /// (Kai's Molotov Friendly Fire Override: 1); its effect and sound come
    /// too. None leaves allies to the splash rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ally_damage: Option<f32>,
}
/// v20's `ProjectileData` defaults, for fields an Add-On leaves out.
impl ProjectileDef {
    /// The tick projectile `id` arms at: `arm_ticks`, or a tick drawn from
    /// `arm_ticks..=arm_ticks_max` by its id (the same on the host and on
    /// every machine, and different for every shot).
    pub fn arm_ticks_for(&self, id: u64) -> u32 {
        if self.arm_ticks_max <= self.arm_ticks {
            return self.arm_ticks;
        }
        let span = self.arm_ticks_max - self.arm_ticks;
        let mut z = id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A_1234_5678;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        self.arm_ticks + (z % u64::from(span + 1)) as u32
    }
    /// The middle of the arming range, for a bot that foresees a shot it
    /// has no id for.
    pub fn arm_ticks_mean(&self) -> u32 {
        self.arm_ticks + self.arm_ticks_max.saturating_sub(self.arm_ticks) / 2
    }
}
impl Default for ProjectileDef {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            model: String::new(),
            speed: 50.0,
            inherit: 1.0,
            gravity: 1.0,
            lifetime_ticks: 240,
            fade_ticks: 240,
            arm_ticks: 0,
            arm_ticks_max: 0,
            ballistic: false,
            elasticity: 0.999,
            friction: 0.3,
            elasticity_surfaces: BTreeMap::new(),
            bounce_surfaces: BTreeMap::new(),
            damage: 0.0,
            damage_type: String::new(),
            radius_damage_type: String::new(),
            impulse: 0.0,
            vertical: 0.0,
            explode_player: false,
            explode_death: false,
            collide_players: true,
            pass_source: false,
            settle_speed: 0.0,
            collision_radius: 0.0,
            explosion: Explosion::default(),
            brick: BrickImpact::default(),
            bounce_effect: String::new(),
            stick_effect: String::new(),
            blood_effect: String::new(),
            bounce_angle: 0.0,
            min_stick_speed: 0.0,
            trail: String::new(),
            sound: String::new(),
            light_radius: 0.0,
            light_color: [0.0; 3],
            sport_image: None,
            rest_speed: 0.0,
            max_bounces: 0,
            children: Vec::new(),
            aura: None,
            slow: None,
            falloff: None,
            homing: None,
            contrail: None,
            flare: None,
            fixed_damage: false,
            collision_sound: None,
            sport_hit: None,
            turns_into: None,
            decal: None,
            stick_to_bodies: false,
            impacts: Impacts::default(),
            fuse: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Resource {
    pub path: String,
    pub sha256: String,
    pub native_file: Option<String>,
    pub diagnostics: Vec<String>,
    /// Content-root-relative directory of the package holding `native_file`,
    /// set when packs from several packages are merged; None is this pack's
    /// own directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
}
/// `AddDamageType`: kill-message templates, `%1` the victim and `%2` the
/// killer, with `<bitmap:...>` death icons kept verbatim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DamageType {
    pub name: String,
    pub suicide_message: String,
    pub murder_message: String,
    /// `$Damage::VehicleDamageScale`: vehicles take this share of the damage.
    pub vehicle_scale: f32,
    pub direct: bool,
    /// A special kill (`addSpecialDamageMsg`, Space Guy's
    /// Support_SpecialKills): never the type a kill is dealt with, but laid
    /// over that type's message when a rule says the kill was special
    /// ([`Guard::reflect_kill`]). Its `%3` is the killing type's text
    /// between the names (its death icon).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub special: bool,
    /// What a kill of this type gives a ragdoll body, in place of the
    /// archetype's own kick (a grenade throws a body further than a bullet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death_kick: Option<bri_content::body::DeathKick>,
}
impl DamageType {
    /// Lower-case ids of the icons both templates show.
    /// Take the `<bitmap:id>` tags of `icons` (lower case) out of both
    /// messages, leaving their text.
    pub fn remove_icons(&mut self, icons: &[String]) {
        for message in [&mut self.suicide_message, &mut self.murder_message] {
            let mut out = String::with_capacity(message.len());
            let mut removed = false;
            let mut rest = message.as_str();
            while let Some(start) = rest.find("<bitmap:") {
                let tag = &rest[start..];
                let Some(end) = tag.find('>') else {
                    break;
                };
                out.push_str(&rest[..start]);
                if icons.contains(&tag[8..end].to_ascii_lowercase()) {
                    removed = true;
                } else {
                    out.push_str(&tag[..=end]);
                }
                rest = &tag[end + 1..];
            }
            out.push_str(rest);
            // The space either side of the icon becomes one.
            if removed {
                out = out.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            *message = out;
        }
    }
    pub fn icons(&self) -> impl Iterator<Item = String> + '_ {
        [&self.suicide_message, &self.murder_message]
            .into_iter()
            .flat_map(|m| m.split("<bitmap:").skip(1))
            .filter_map(|rest| rest.split_once('>'))
            .map(|(id, _)| id.to_ascii_lowercase())
    }
    /// Substitute names in one pass so a name containing `%1` stays literal.
    pub fn message(&self, victim: &str, killer: Option<&str>) -> String {
        let (template, killer) = match killer {
            Some(k) => (&self.murder_message, k),
            None => (&self.suicide_message, ""),
        };
        fill_names(template, victim, killer, "")
    }
    /// A [`DamageType::special`] kill's message over `base`, the type that
    /// killed, as Support_SpecialKills' `GameConnection::onDeath` builds
    /// it: this type's message with `%3` standing for the text `base`'s
    /// own message has between the names, the rest of `base`'s left out.
    pub fn special_message(
        &self,
        base: Option<&DamageType>,
        victim: &str,
        killer: Option<&str>,
    ) -> String {
        let between = base.map_or("", |b| match killer {
            // Between `%2` and `%1`.
            Some(_) => b
                .murder_message
                .find("%2")
                .and_then(|from| {
                    let rest = &b.murder_message[from + 2..];
                    rest.find("%1").map(|to| &rest[..to])
                })
                .unwrap_or(""),
            // Before `%1`.
            None => b
                .suicide_message
                .find("%1")
                .map_or("", |to| &b.suicide_message[..to]),
        });
        let (template, killer) = match killer {
            Some(k) => (&self.murder_message, k),
            None => (&self.suicide_message, ""),
        };
        fill_names(template, victim, killer, between)
    }
}
/// `%1` the victim, `%2` the killer and `%3` `between`, in one pass so a
/// name containing `%1` stays literal.
fn fill_names(template: &str, victim: &str, killer: &str, between: &str) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('%', Some('1')) => {
                chars.next();
                out.push_str(victim);
            }
            ('%', Some('2')) => {
                chars.next();
                out.push_str(killer);
            }
            ('%', Some('3')) => {
                chars.next();
                out.push_str(between);
            }
            _ => out.push(c),
        }
    }
    out
}
/// `ExplosionData` fields presented beside its native effects composite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplosionInfo {
    pub name: String,
    /// Original `soundProfile`, empty when silent.
    pub sound: String,
    /// `shakeCamera` with its `camShake*` fields.
    pub shake: Option<CameraShake>,
    /// `explosionShape` model (converted like projectile models), or empty.
    pub shape: String,
    /// `lifetimeMS` in seconds.
    pub seconds: f32,
    pub play_speed: f32,
    pub face_viewer: bool,
    /// `explosionScale` times `sizes[i]` at `times[i]` of the lifetime.
    pub scale: [f32; 3],
    pub sizes: Vec<([f32; 3], f32)>,
}
/// Torque `CameraShake`: per-axis sine offsets in the camera frame
/// (x right, y forward, z up) fading as `1 / (1 + t * falloff)^2`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraShake {
    pub frequency: [f32; 3],
    pub amplitude: [f32; 3],
    pub seconds: f32,
    pub radius: f32,
    pub falloff: f32,
}
/// Particles, emitters and lights an Add-On's weapons bring, in the base
/// game's effects library format, and its explosions' effects. Ids carry
/// the package's namespace (`pkg:emitter/flash`); particle textures are the
/// base game's. Image states and projectile trails name an emitter by id;
/// an explosion's effect is found by its explosion's name, the last part of
/// its id, as the base game's are.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PackEffects {
    /// Exclusive native presentation slot. Packages supply the sound policy;
    /// the client supplies bounded cosmetic contact reporting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brick_debris_audio: Option<brick_audio::Policy>,
    /// Exclusive slot for the Add-Ons' jointed bodies' foley (a ragdoll's
    /// bones and what comes apart off one): the same policy as the
    /// brick-debris audio, for packages that bring their own voices. The
    /// client prefers it over `brick_debris_audio` for Add-On bodies when
    /// a package brings one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ragdoll_audio: Option<brick_audio::Policy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub particles: Vec<bri_content::effects::Particle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emitters: Vec<bri_content::effects::Emitter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<bri_content::effects::Light>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explosions: Vec<ExplosionEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shells: Vec<Shell>,
}
/// A glowing shell drawn over a body, just outside it, that a rule shows at
/// a strength and lets fade (`body_shell`): a shield taking a hit. Its colour
/// runs from `facing` where the body faces the eye to `edge` where it turns
/// away, patterned by the product of two scrolling noise images, and the
/// shell stands `stand_off` units off the body at full strength.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shell {
    pub id: String,
    /// Red, green, blue (0 to 4, as light can be brighter than white) and
    /// the brightness they are multiplied by (0 to 16).
    pub facing: [f32; 4],
    pub edge: [f32; 4],
    /// Units off the body at full strength (squared with the strength), 0 to 2.
    #[serde(default)]
    pub stand_off: f32,
    /// How quickly the strength falls away at first: the strength shown is
    /// `1 - (1 - s)^ease` for the remaining share `s` of the fade (1 is a
    /// straight fade; more holds the glow longer), 1 to 8.
    #[serde(default = "Shell::default_ease")]
    pub ease: f32,
    pub noise: [ShellNoise; 2],
}
impl Shell {
    fn default_ease() -> f32 {
        1.0
    }
    pub fn valid(&self) -> bool {
        let colour = |c: &[f32; 4]| {
            c[..3]
                .iter()
                .all(|v| v.is_finite() && (0.0..=4.0).contains(v))
                && c[3].is_finite()
                && (0.0..=16.0).contains(&c[3])
        };
        !self.id.is_empty()
            && self.id.len() <= 160
            && !self.id.chars().any(char::is_control)
            && colour(&self.facing)
            && colour(&self.edge)
            && self.stand_off.is_finite()
            && (0.0..=2.0).contains(&self.stand_off)
            && self.ease.is_finite()
            && (1.0..=8.0).contains(&self.ease)
            && self.noise.iter().all(ShellNoise::valid)
    }
}
/// One of a shell's two noise images and how it moves: `repeats` over the
/// body, scrolling `scroll` (u and v in repeats, and through the depth of an
/// image that is a stack of square slices, in volumes) every `seconds`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellNoise {
    pub texture: String,
    pub repeats: f32,
    pub scroll: [f32; 3],
    pub seconds: f32,
}
impl ShellNoise {
    fn valid(&self) -> bool {
        self.repeats.is_finite()
            && (0.01..=64.0).contains(&self.repeats)
            && self.scroll.iter().all(|v| v.is_finite() && v.abs() <= 64.0)
            && self.seconds.is_finite()
            && (0.01..=3600.0).contains(&self.seconds)
    }
}
/// What an explosion draws: emitters running for its lifetime, a light, and
/// a burst of one emitter's particles at once (`particleEmitter`,
/// `particleDensity`, `particleRadius`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplosionEffect {
    pub id: String,
    /// Seconds.
    pub lifetime: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emitters: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    /// Emitter, particle count and radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst: Option<(String, u32, f32)>,
    /// Additional independent particle groups emitted at the same contact.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bursts: Vec<bri_content::effects::Burst>,
}
/// The name an effect id is bound by: its last part (`pkg:explosion/boom`
/// is `boom`).
pub fn effect_symbol(id: &str) -> &str {
    id.rsplit(['/', ':']).next().unwrap_or(id)
}
impl PackEffects {
    pub fn textures(&self) -> impl Iterator<Item = (&str, &str)> {
        self.particles
            .iter()
            .flat_map(|p| p.textures().map(move |t| (p.id.as_str(), t)))
            .chain(self.lights.iter().filter_map(|l| {
                l.flare
                    .as_ref()
                    .map(|f| (l.id.as_str(), f.texture.as_str()))
            }))
            .chain(self.shells.iter().flat_map(|s| {
                s.noise
                    .iter()
                    .map(move |n| (s.id.as_str(), n.texture.as_str()))
            }))
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
            && self.emitters.is_empty()
            && self.lights.is_empty()
            && self.explosions.is_empty()
            && self.shells.is_empty()
            && self.brick_debris_audio.is_none()
            && self.ragdoll_audio.is_none()
    }
    /// Checks the definitions as the effects library would, textures aside:
    /// the client finds those among the base game's, or else among the
    /// Add-On's item presentation textures (a relative path key). An
    /// explosion may use the base game's emitters (`v20/emitter/...`).
    pub fn validate(&self) -> Result<()> {
        if let Some(policy) = &self.brick_debris_audio {
            policy.validate("brick_debris_audio")?;
        }
        if let Some(policy) = &self.ragdoll_audio {
            policy.validate("ragdoll_audio")?;
        }
        for (id, texture) in self.textures() {
            ensure!(
                !texture.is_empty()
                    && texture.len() <= 256
                    && !texture.starts_with('/')
                    && !texture.contains(':')
                    && !texture.chars().any(char::is_control)
                    && texture.split('/').all(|s| !s.is_empty() && s != "..")
                    && !texture.contains('\\'),
                "effect {id} names an invalid texture"
            );
        }
        ensure!(
            [
                self.particles.len(),
                self.emitters.len(),
                self.lights.len(),
                self.explosions.len(),
                self.shells.len()
            ]
            .iter()
            .all(|n| *n <= 4096),
            "too many weapon effects"
        );
        let library = bri_content::effects::Library {
            schema_version: 1,
            lights: self.lights.clone(),
            particles: self.particles.clone(),
            emitters: self.emitters.clone(),
            textures: self
                .textures()
                .map(|(_, t)| (t.to_owned(), "texture.png".to_owned()))
                .collect(),
        };
        library.validate()?;
        let mut shells = std::collections::BTreeSet::new();
        for s in &self.shells {
            ensure!(
                s.valid() && shells.insert(s.id.to_ascii_lowercase()),
                "Invalid shell {}",
                s.id
            );
        }
        let mut ids = std::collections::BTreeSet::new();
        for e in &self.explosions {
            let emitter = |id: &String| {
                id.starts_with("v20/emitter/") || self.emitters.iter().any(|x| &x.id == id)
            };
            ensure!(
                ids.insert(e.id.to_ascii_lowercase())
                    && !e.id.is_empty()
                    && e.id.len() <= 160
                    && !e.id.chars().any(char::is_control)
                    && e.lifetime.is_finite()
                    && e.lifetime > 0.0
                    && e.lifetime <= 3600.0
                    && e.emitters.len() <= 8
                    && e.emitters.iter().all(emitter)
                    && e.light
                        .as_ref()
                        .is_none_or(|l| self.lights.iter().any(|x| &x.id == l))
                    && e.burst.as_ref().is_none_or(|(id, count, radius)| {
                        emitter(id) && *count <= 32768 && radius.is_finite() && *radius >= 0.0
                    })
                    && e.bursts.len() <= 32
                    && e.bursts.iter().all(|b| b.valid() && emitter(&b.emitter)),
                "Invalid explosion effect {}",
                e.id
            );
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pack {
    pub schema_version: u32,
    pub id: String,
    #[serde(default)]
    pub items: BTreeMap<String, Item>,
    #[serde(default)]
    pub images: BTreeMap<String, Image>,
    #[serde(default)]
    pub projectiles: BTreeMap<String, ProjectileDef>,
    /// Projectiles this pack's images launch that a package it depends on
    /// declares: Tier 2's guns fire Tier 1's `weapon_package_tier1:projectile/...`,
    /// an Add-On gun the base game's `v20.projectile.gunprojectile`.
    /// They resolve when the packs are merged ([`Pack::merge`]): an image
    /// whose projectile no merged package provides is dropped there.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub external_projectiles: BTreeSet<String>,
    /// Keyed by lower-case damage type name (`$DamageType::<name>`).
    #[serde(default)]
    pub damage_types: BTreeMap<String, DamageType>,
    /// Keyed by lower-case explosion datablock name.
    #[serde(default)]
    pub explosions: BTreeMap<String, ExplosionInfo>,
    /// Sounds the pack ships, keyed by lower-case profile name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sounds: BTreeMap<String, SoundDef>,
    /// Particles, emitters, lights and explosions the pack brings.
    #[serde(default, skip_serializing_if = "PackEffects::is_empty")]
    pub effects: PackEffects,
    #[serde(default)]
    pub definitions: Vec<Definition>,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub diagnostics: Vec<String>,
    /// Fields of this pack server settings decide ([`settings`]); the game
    /// plays [`Pack::with_settings`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<Binding>,
}
/// Most sounds a (merged) pack defines. A weapon Add-On with its own impact
/// and fire sounds is a few dozen; a game of many hundreds of weapons is
/// not rare. Packages should not copy a sound another provides: they name
/// it (`other:sound/name`) and it resolves once the packs are merged.
pub const MAX_SOUNDS: usize = 4096;
/// A music profile id's display name: the words after any `package:`
/// prefix, split on `-` and `_`, each capitalized ("vehicle-stereo:
/// retro-racer" -> "Retro Racer"). An id without words reads as itself.
pub fn music_display_name(profile: &str) -> String {
    let tail = profile.rsplit(':').next().unwrap_or(profile);
    let mut out = String::new();
    for word in tail.split(['-', '_']).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        profile.to_string()
    } else {
        out
    }
}
impl Pack {
    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= 32 * 1024 * 1024,
            "Weapon pack exceeds byte limit"
        );
        let mut pack: Self = bri_content::strict::from_slice(bytes)?;
        pack.fill_ids();
        pack.validate()?;
        Ok(pack)
    }
    /// Items, images and projectiles written without an `id` take their
    /// key's, so an Add-On names each once.
    pub fn fill_ids(&mut self) {
        for (key, item) in &mut self.items {
            if item.id.is_empty() {
                item.id.clone_from(key);
            }
        }
        for (key, image) in &mut self.images {
            if image.id.is_empty() {
                image.id.clone_from(key);
            }
        }
        for (key, projectile) in &mut self.projectiles {
            if projectile.id.is_empty() {
                projectile.id.clone_from(key);
            }
        }
    }
    /// The sound a state or rule names, from this pack's own sounds.
    pub fn sound(&self, profile: &str) -> Option<&SoundDef> {
        self.sounds.get(&profile.to_ascii_lowercase())
    }
    /// The music loops an Add-On marks `music`, as (profile id, display
    /// name): what the wrench's Sound list and a stereo picker offer beside
    /// the game's own music-brick loops, as V21's wrench listed every music
    /// datablock a loaded Add-On brought. The display name reads the
    /// profile id's words capitalized ([`music_display_name`]).
    pub fn music_loops(&self) -> Vec<(String, String)> {
        self.sounds
            .iter()
            .filter(|(_, def)| def.music)
            .map(|(id, _)| (id.clone(), music_display_name(id)))
            .collect()
    }
    /// The type named by a `$DamageType::<name>` reference; unknown names
    /// fall back to `Default` as an unset Torque global indexes type 0.
    pub fn damage_type(&self, reference: &str) -> Option<&DamageType> {
        self.damage_types
            .get(&references::damage_type_key(reference))
            .or_else(|| self.damage_types.get("default"))
    }
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != SCHEMA {
            return Err(OtherSchema {
                found: self.schema_version,
            }
            .into());
        }
        settings::validate(self)?;
        ensure!(
            self.items.len() <= 1024
                && self.images.len() <= 4096
                && self.projectiles.len() <= 4096
                && self.damage_types.len() <= 1024
                && self.explosions.len() <= 4096,
            "Definition budget exceeded"
        );
        ensure!(
            self.external_projectiles.len() <= 4096
                && self.external_projectiles.iter().all(|p| {
                    !p.is_empty()
                        && p.len() <= 128
                        && !p.chars().any(char::is_control)
                        && !self.projectiles.contains_key(p)
                }),
            "Invalid external_projectiles: at most 4096 ids of up to 128 characters \
             this pack does not declare itself"
        );
        for (key, t) in &self.damage_types {
            ensure!(
                key == &t.name.to_ascii_lowercase()
                    && [&t.suicide_message, &t.murder_message]
                        .iter()
                        .all(|m| m.len() <= 256 && !m.chars().any(char::is_control))
                    && t.icons().all(|id| {
                        id.len() <= 128
                            && id
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b))
                    }),
                "Invalid damage type {key}"
            );
            if let Some(kick) = &t.death_kick {
                kick.validate()
                    .map_err(|e| anyhow::anyhow!("Invalid damage type {key}: {e}"))?;
            }
        }
        for (key, e) in &self.explosions {
            ensure!(
                key == &e.name.to_ascii_lowercase()
                    && e.sound.len() <= 128
                    && !e.sound.chars().any(char::is_control)
                    && [e.seconds, e.play_speed]
                        .into_iter()
                        .chain(e.scale)
                        .chain(
                            e.sizes
                                .iter()
                                .flat_map(|(s, t)| s.iter().copied().chain([*t]))
                        )
                        .all(|v| v.is_finite() && (0.0..=1000.0).contains(&v))
                    && e.sizes.len() <= 4
                    && e.shake.is_none_or(|s| {
                        s.frequency
                            .into_iter()
                            .chain(s.amplitude)
                            .chain([s.seconds, s.radius, s.falloff])
                            .all(|v| v.is_finite() && (0.0..=1000.0).contains(&v))
                    }),
                "Invalid explosion {key}"
            );
        }
        for (id, item) in &self.items {
            ensure!(
                item.label.chars().count() <= 32 && !item.label.chars().any(char::is_control),
                "Invalid label of item {id}: up to 32 characters"
            );
            // An item with no image is picked up but held by nobody (an
            // ammo box, a health pack): equipping it mounts nothing.
            ensure!(
                id == &item.id && (item.image.is_empty() || self.images.contains_key(&item.image)),
                "Invalid item/image {id}"
            );
            // Players choose items by name (the inventory, spawn bricks,
            // /give), so a nameless item is refused here, where the fault
            // names its Add-On, not later in the server's item catalog.
            ensure!(
                (item.hidden || !item.ui_name.trim().is_empty())
                    && item.ui_name.len() <= 128
                    && !item.ui_name.chars().any(char::is_control),
                "Item {id} needs a ui_name, the name players pick it by, unless hidden"
            );
            ensure!(
                item.idle.is_empty() || is_sequence_name(&item.idle),
                "Item {id}'s idle sequence must be a sequence name"
            );
        }
        for (id, image) in &self.images {
            ensure!(
                image.first_person_effects.len() <= 16
                    && image
                        .first_person_effects
                        .iter()
                        .all(|(from, to)| !from.is_empty()
                            && !to.is_empty()
                            && from.len() <= 160
                            && to.len() <= 160
                            && !from.chars().chain(to.chars()).any(char::is_control)),
                "Invalid first-person effect map of image {id}"
            );
            ensure!(
                image.first_person_nodes.len() <= 16
                    && image
                        .first_person_nodes
                        .iter()
                        .all(|(from, to)| !from.is_empty()
                            && !to.is_empty()
                            && from.len() <= 128
                            && to.len() <= 128
                            && !from.chars().chain(to.chars()).any(char::is_control)),
                "Invalid first-person attachment map of image {id}"
            );
            ensure!(
                image.shell_effect.len() <= 160
                    && !image.shell_effect.chars().any(char::is_control),
                "Invalid shell effect of image {id}"
            );
            if let Some(mesh) = &image.shell_mesh {
                ensure!(
                    image.shell_effect.is_empty() && image.casing.is_empty(),
                    "Image {id} names more than one kind of casing"
                );
                mesh.validate()
                    .with_context(|| format!("Invalid shell mesh of image {id}"))?;
            }
            ensure!(
                id == &image.id && image.states.len() <= 64,
                "Invalid image {id}"
            );
            ensure!(
                image
                    .offset
                    .into_iter()
                    .chain(image.eye_offset)
                    .chain(image.source_rotation_degrees)
                    .chain(image.color)
                    .all(f32::is_finite),
                "Invalid image transform/color"
            );
            ensure!(
                image.min_shot_ticks <= 36000 && image.mount_point < 32,
                "Invalid image mount/timing"
            );
            ensure!(
                image.bot.as_ref().is_none_or(|b| [b.reach, b.near]
                    .into_iter()
                    .flatten()
                    .all(|r| { r.is_finite() && (0.0..=2000.0).contains(&r) })
                    && b.reach.is_none_or(|r| r > 0.0)
                    && b.near.is_none_or(|n| b.reach.is_none_or(|r| n < r))),
                "Invalid image bot reach or near"
            );
            ensure!(
                image
                    .bot
                    .as_ref()
                    .and_then(|b| b.ammo.as_ref())
                    .is_none_or(|a| {
                        a.validate()
                            && (image.command.is_some() || !image.commands.states.is_empty())
                    }),
                "Invalid image bot ammo: it names a package state key, and only a rule-fired image has one"
            );
            if let Some(BotManipulation::Hold {
                near, reach, force, ..
            }) = image.bot.as_ref().and_then(|b| b.manipulation)
            {
                ensure!(
                    near.is_finite()
                        && reach.is_finite()
                        && force.is_finite()
                        && near > 0.0
                        && near < reach
                        && reach <= 2000.0
                        && force > 0.0
                        && image.bot.as_ref().is_some_and(|b| b.fire == BotFire::Hold)
                        && (image.command.is_some() || !image.commands.states.is_empty())
                        && image.projectile.is_none()
                        && !image.melee,
                    "Invalid image bot hold manipulation"
                );
            }
            ensure!(
                image.command.as_deref().is_none_or(is_image_command)
                    && image.commands.states.len() <= 16
                    && image.commands.states.iter().all(|(script, c)| {
                        !script.is_empty()
                            && script.len() <= 64
                            && script
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                            && is_image_command(c)
                    })
                    && image.commands.jet.as_deref().is_none_or(is_image_command)
                    && image.commands.light.as_deref().is_none_or(is_image_command)
                    && image.commands.wheel.as_deref().is_none_or(is_image_command)
                    && [
                        &image.commands.cancel,
                        &image.commands.shift,
                        &image.commands.rotate,
                        &image.commands.plant,
                        &image.commands.seat,
                        &image.commands.mount,
                        &image.commands.unmount,
                        &image.commands.paint,
                    ]
                    .into_iter()
                    .all(|c| c.as_deref().is_none_or(is_image_command)),
                "Invalid image command {id}"
            );
            let shot_ok = |s: &Shot| {
                s.error.is_none_or(|e| e.valid())
                    && (1..=64).contains(&s.projectiles)
                    && (0.0..=1.0).contains(&s.spread)
                    && (0.0..=100.0).contains(&s.recoil)
                    && s.recoil_vertical.is_none_or(|v| (0.0..=100.0).contains(&v))
                    && s.moving_spread.is_none_or(|m| (0.0..=1.0).contains(&m))
                    && s.crouched_spread.is_none_or(|m| (0.0..=1.0).contains(&m))
                    && s.airborne_spread.is_none_or(|m| (0.0..=1.0).contains(&m))
                    && (0.0..=50.0).contains(&s.moving_speed)
                    && (0.1..=10.0).contains(&s.scale)
                    && s.kick.is_none_or(|k| {
                        (0.0..=1.0).contains(&k.amplitude)
                            && (0.1..=30.0).contains(&k.frequency)
                            && (0.05..=2.0).contains(&k.seconds)
                            && (0.0..=100.0).contains(&k.radius)
                    })
                    && s.rested.as_ref().is_none_or(|r| {
                        (1..=1200).contains(&r.after_ticks) && (0.0..=1.0).contains(&r.spread)
                    })
                    && s.lob.is_none_or(|l| l.valid() && s.hitscan.is_none())
            };
            let volleys_ok = |volleys: &[Volley]| {
                volleys.len() <= 4
                    && volleys.iter().all(|v| {
                        (1..=64).contains(&v.projectiles) && (0.0..=1.0).contains(&v.spread)
                    })
            };
            ensure!(
                image.last_shot.as_ref().is_none_or(|l| shot_ok(&l.shot)
                    && l.shot.hitscan.is_none()
                    && volleys_ok(&l.volleys))
                    && image.last_shot.is_some()
                        == image.magazine.as_ref().is_some_and(|m| m.last_rounds > 0),
                "Invalid last shot of image {id}: a shot and volleys as its own, no hitscan, \
                 with a magazine whose last_rounds is set"
            );
            ensure!(
                image.light.is_none_or(|l| {
                    l.radius > 0.0
                        && l.radius <= MAX_IMAGE_LIGHT_RADIUS
                        && l.cone.is_none_or(|c| c.valid())
                        && l.color.iter().all(|c| (0.0..=1.0).contains(c))
                        && l.offset.iter().all(|v| v.is_finite())
                        && l.glow.is_none_or(|g| {
                            g.radius > 0.0
                                && g.radius <= MAX_IMAGE_LIGHT_RADIUS
                                && g.color.iter().all(|c| (0.0..=1.0).contains(c))
                        })
                }),
                "Invalid image light {id}: radius above 0 to {MAX_IMAGE_LIGHT_RADIUS}, colour 0 to 1, \
                 finite local anchor"
            );
            ensure!(
                image.rope.as_ref().is_none_or(|r| {
                    self.projectiles.contains_key(&r.projectile)
                        && (1.0..=1000.0).contains(&r.speed)
                }),
                "Invalid image rope {id}: a projectile of the pack, speed 1 to 1000"
            );
            ensure!(
                image.aim_lock.is_none_or(|a| {
                    a.axis.iter().all(|v| v.is_finite())
                        && a.axis.iter().map(|v| v * v).sum::<f32>().is_finite()
                        && a.axis.iter().map(|v| v * v).sum::<f32>() > 1e-6
                        && (0.0..=180.0).contains(&a.max_degrees)
                }),
                "Invalid aim lock axis of image {id}: finite and not zero"
            );
            ensure!(
                image.shot.as_ref().is_none_or(shot_ok),
                "Invalid image shot {id}: 1 to 64 projectiles, spreads 0 to 1, recoil 0 to 100, \
                 moving_speed 0 to 50, scale 0.1 to 10, rested after 1 to 1200 ticks, kick amplitude 0 to 1, \
                 frequency 0.1 to 30, seconds 0.05 to 2, radius 0 to 100, a lob within its limits and \
                 without hitscan"
            );
            ensure!(
                image.movement.as_ref().is_none_or(MovementScale::valid),
                "Invalid image movement {id}: reloading and aiming 0.05 to 1"
            );
            ensure!(
                image.aim_assist.as_ref().is_none_or(AimAssist::valid),
                "Invalid image aim_assist {id}: angle 0 to 0.35 radians, range 1 to 1000, slowdown 0.1 to 1"
            );
            ensure!(
                image.state_shots.len() <= 16
                    && image.state_shots.iter().all(|(script, s)| {
                        !script.is_empty()
                            && script.len() <= 64
                            && *script == script.to_ascii_lowercase()
                            && script != "onfire"
                            && shot_ok(s)
                    }),
                "Invalid state shots of image {id}: at most 16, by lowercase state script other \
                 than onfire, each a shot as its own"
            );
            if let Some(guard) = &image.guard {
                guard.validate().with_context(|| format!("image {id}"))?;
            }
            if let Some(cook) = &image.cook {
                cook.validate()
                    .with_context(|| format!("image {id}: fuse_ticks 1 to 36000, burst_height -10 to 10, print_ticks 1 to 1200, print_seconds 0 to 10, a lowercase script"))?;
                ensure!(
                    image.projectile.is_some(),
                    "Image {id} cooks but has no projectile to go off"
                );
            }
            ensure!(
                volleys_ok(&image.volleys),
                "Invalid volleys of image {id}: at most 4, each 1 to 64 projectiles, spread 0 to 1"
            );
            let hitscans = image
                .shot
                .iter()
                .chain(image.state_shots.values())
                .filter_map(|s| s.hitscan.as_ref());
            for h in hitscans {
                ensure!(
                    image.projectile.is_some(),
                    "Invalid hitscan of image {id}: it needs a projectile"
                );
                h.validate(&format!("image {id}"))?;
            }
            ensure!(
                image
                    .eye_rotation
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 360.0),
                "Invalid image eye_rotation {id}"
            );
            ensure!(
                image.hide_nodes.len() <= 16
                    && image.hide_nodes.iter().all(|n| {
                        (1..=32).contains(&n.len())
                            && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    }),
                "Invalid image hide_nodes {id}: up to 16 body node names"
            );
            if let Some(view) = image.first_person_view {
                view.validate().with_context(|| format!("Image {id}"))?;
            }
            if let Some(flash) = &image.screen_flash {
                flash
                    .validate()
                    .map_err(|e| anyhow::anyhow!("Invalid image screen_flash {id}: {e}"))?;
            }
            if let Some(zoom) = &image.zoom {
                zoom.validate()
                    .map_err(|e| anyhow::anyhow!("Invalid image zoom {id}: {e}"))?;
                if let Some(allowed) = &zoom.allowed_states {
                    for name in allowed {
                        ensure!(
                            image
                                .states
                                .iter()
                                .filter(|state| state.name.eq_ignore_ascii_case(name))
                                .count()
                                == 1,
                            "Invalid image zoom {id}: allowed state `{name}` must match exactly one image state"
                        );
                    }
                }
            }
            for state in &image.states {
                ensure!(
                    state.ticks <= 36000
                        && state.emitter_seconds.is_finite()
                        && (0.0..=300.0).contains(&state.emitter_seconds),
                    "Invalid state duration"
                );
                ensure!(state.cues.len() <= Cue::MAX, "Too many state cues");
                for cue in &state.cues {
                    cue.validate()?;
                }
                for index in [
                    state.timeout,
                    state.down,
                    state.up,
                    state.ammo,
                    state.no_ammo,
                    state.loaded,
                    state.not_loaded,
                    state.aimed,
                    state.not_aimed,
                ]
                .into_iter()
                .flatten()
                {
                    ensure!(index < image.states.len(), "Invalid state target");
                }
                if let Some(fidget) = &state.fidget {
                    ensure!(
                        fidget.valid() && fidget.to < image.states.len(),
                        "Invalid state fidget: seconds 0.1 to 3600 (shortest first), a state of the image, skip 0 to 0.95"
                    );
                }
            }
            ensure!(
                image.first_person_offsets.len() <= 16
                    && image
                        .first_person_offsets
                        .iter()
                        .all(|(name, o)| !name.is_empty() && name.len() <= 64 && o.valid()),
                "Invalid first-person attachment offsets"
            );
            ensure!(
                [image.lower, image.redraw]
                    .into_iter()
                    .flatten()
                    .all(|index| index < image.states.len()),
                "Invalid lower or redraw state"
            );
            for p in image.projectile_refs() {
                ensure!(
                    self.projectiles.contains_key(p) || self.external_projectiles.contains(p),
                    "Missing projectile {p} of image {id}: neither this pack's nor \
                     listed in external_projectiles"
                );
            }
            if let Some(magazine) = &image.magazine {
                magazine
                    .validate()
                    .with_context(|| format!("magazine of image {id}"))?;
            }
            if let Some(OnFire::Mount(other)) = &image.on_fire {
                ensure!(
                    other != id && self.images.contains_key(other),
                    "on_fire of image {id} mounts {other}, which is not another image of this pack"
                );
            }
            if let Some(riding) = &image.riding_image {
                ensure!(
                    riding != id && self.images.contains_key(riding),
                    "riding_image {riding} of image {id} is not another image of this pack"
                );
            }
            if let Some(sport) = &image.sport {
                ensure!(
                    sport
                        .throw
                        .iter()
                        .all(|v| v.is_finite() && v.abs() <= 1000.0)
                        && sport.spawn_grace_ticks <= 36_000,
                    "Invalid sport of image {id}: throw speeds within 1000, spawn_grace_ticks at most 36000"
                );
            }
            if let Some(left) = &image.left_image {
                let held = self
                    .images
                    .get(left)
                    .ok_or_else(|| anyhow::anyhow!("Missing left_image {left} of image {id}"))?;
                ensure!(
                    held.left_image.is_none(),
                    "left_image {left} of image {id} has a left_image of its own"
                );
            }
            ensure!(
                image.scripts.len() <= 16
                    && image.scripts.iter().all(|(script, s)| {
                        !script.is_empty()
                            && script.len() <= 64
                            && script
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                            && is_sequence_name(&s.arm)
                            && (s.fire || s.projectile.is_none())
                    }),
                "Invalid image scripts {id}: up to 16, lower-case names, arm letters, digits and _, projectile only with fire"
            );
        }
        for (id, p) in &self.projectiles {
            ensure!(
                id == &p.id
                    && p.lifetime_ticks > 0
                    && p.lifetime_ticks <= 36000
                    && p.arm_ticks_max <= 36000,
                "Invalid projectile lifetime"
            );
            ensure!(
                [
                    p.speed,
                    p.inherit,
                    p.gravity,
                    p.elasticity,
                    p.friction,
                    p.damage,
                    p.impulse,
                    p.vertical,
                    p.explosion.damage,
                    p.explosion.radius,
                    p.explosion.impulse,
                    p.explosion.impulse_radius,
                    p.rest_speed,
                    p.explosion.burn_seconds,
                    p.explosion.core_radius,
                    p.explosion.edge_damage,
                    p.explosion.kill_radius,
                    p.brick.radius,
                    p.brick.force,
                    p.brick.max_volume,
                    p.brick.max_floating_volume,
                    p.light_radius,
                    p.bounce_angle,
                    p.min_stick_speed
                ]
                .iter()
                .all(|n| n.is_finite() && *n >= 0.0 && *n <= 100000.0),
                "Invalid projectile scalar {id}"
            );
            ensure!(
                p.elasticity <= 1.0 && p.friction <= 1.0 && p.speed <= 10000.0,
                "Invalid trajectory"
            );
            ensure!(
                p.elasticity_surfaces.len() <= 32
                    && p.elasticity_surfaces
                        .values()
                        .all(|e| e.is_finite() && (0.0..=2.0).contains(e)),
                "Invalid projectile elasticity_surfaces {id}"
            );
            ensure!(
                p.max_bounces <= 64,
                "Invalid max_bounces of projectile {id}: 0 to 64"
            );
            ensure!(
                p.fuse
                    .as_ref()
                    .is_none_or(|f| (1..=36_000).contains(&f.ticks)
                        && f.not_before_ticks <= 36_000
                        && f.effect.len() <= 128),
                "Invalid fuse of projectile {id}: 1 to 36000 ticks"
            );
            ensure!(
                p.turns_into
                    .as_ref()
                    .is_none_or(|t| !t.is_empty() && t.len() <= 128),
                "Invalid turns_into of projectile {id}: a player type id"
            );
            ensure!(
                p.impacts
                    .all()
                    .iter()
                    .all(|e| e.len() <= 160 && !e.chars().any(char::is_control)),
                "Invalid impacts of projectile {id}: explosion effect names"
            );
            ensure!(
                p.impacts.surfaces.len() <= 64
                    && p.impacts
                        .surfaces
                        .keys()
                        .all(|k| bri_content::surface::valid_name(k)),
                "Invalid impact surface kinds of projectile {id}"
            );
            ensure!(
                p.decal.as_ref().is_none_or(Decal::valid),
                "Invalid decal of projectile {id}: size 0.02 to 12, colour 0 to 1, seconds 0.5 to 600"
            );
            if let Some(c) = &p.collision_sound {
                ensure!(
                    !c.profile.is_empty()
                        && c.min_speed.is_finite()
                        && (0.0..=1000.0).contains(&c.min_speed)
                        && c.gap_ticks <= 1200,
                    "Invalid collision_sound of projectile {id}"
                );
            }
            ensure!(
                p.children.len() <= 4,
                "Projectile {id} has more than 4 sets of children"
            );
            for c in &p.children {
                let child = self.projectiles.get(&c.projectile).ok_or_else(|| {
                    anyhow::anyhow!("Missing child projectile {} of {id}", c.projectile)
                })?;
                ensure!(
                    child.children.is_empty(),
                    "Child projectile {} of {id} has children of its own",
                    c.projectile
                );
                ensure!(
                    (1..=16).contains(&c.count)
                        && (0.0..=500.0).contains(&c.speed)
                        && (0.0..=1.0).contains(&c.inherit)
                        && (c.every_ticks == 0 || c.every_ticks >= 4)
                        && (c.every_ticks > 0 || c.on_bounce || c.on_explode || c.on_hit)
                        && !(c.angles && c.steps.is_some())
                        && (!c.redraw || c.max_count > c.count)
                        && c.max_times <= 100_000
                        && c.fuse_ticks.is_none_or(|[a, b]| a <= b && b <= 36_000)
                        && (c.max_count == 0 || (c.count..=16).contains(&c.max_count))
                        && c.steps.as_ref().is_none_or(|s| {
                            (0..3).all(|i| {
                                s.low[i] <= s.high[i]
                                    && (-100..=100).contains(&s.low[i])
                                    && (-100..=100).contains(&s.high[i])
                                    && (-100.0..=100.0).contains(&s.offset[i])
                                    && (-100.0..=100.0).contains(&s.step[i])
                            })
                        }),
                    "Invalid children of projectile {id}: count 1 to 16, speed 0 to 500, \
                     inherit 0 to 1, every_ticks 0 or at least 4, some moment to throw them, \
                     fuse_ticks rising and at most 36000, max_count from count to 16, \
                     steps from -100 to 100, each rising, not with angles, redraw only \
                     with a max_count above count, max_times to 100000"
                );
            }
            if let Some(a) = &p.aura {
                ensure!(
                    (0.0..=16.0).contains(&a.radius)
                        && (0.0..=100.0).contains(&a.damage)
                        && (4..=1200).contains(&a.every_ticks)
                        && (0.0..=30.0).contains(&a.burn_seconds)
                        && a.target_sound.len() <= 128
                        && a.effect.len() <= 128
                        && a.max_pulses <= 100_000
                        && a.max_targets <= 64
                        && a.ally_damage.is_none_or(|d| (0.0..=100.0).contains(&d)),
                    "Invalid aura of projectile {id}: radius to 16, damage and ally_damage \
                     to 100, every_ticks 4 to 1200, burn_seconds to 30, names to 128 bytes, \
                     max_targets to 64"
                );
            }
            if let Some(slow) = p.slow {
                ensure!(
                    (1.0..=10.0).contains(&slow.divisor),
                    "Invalid slow of projectile {id}: divisor 1 to 10"
                );
            }
            if let Some(f) = &p.flare {
                ensure!(
                    p.light_radius > 0.0
                        && !f.texture.is_empty()
                        && f.texture.len() <= 256
                        && !f.texture.contains(':')
                        && !f.texture.contains('\\')
                        && !f.texture.chars().any(char::is_control)
                        && f.texture.split('/').all(|s| !s.is_empty() && s != "..")
                        && f.color
                            .iter()
                            .all(|c| c.is_finite() && (0.0..=4.0).contains(c))
                        && [f.near_size, f.far_size, f.near_distance, f.far_distance]
                            .iter()
                            .all(|v| v.is_finite() && (0.0..=10_000.0).contains(v))
                        && f.far_distance > f.near_distance
                        && f.blend_mode <= 2,
                    "Invalid flare of projectile {id}: a light_radius, a texture key, finite sizes and distances (far above near), blend_mode 0 to 2"
                );
            }
            if let Some(c) = &p.contrail {
                c.validate()
                    .map_err(|e| anyhow::anyhow!("projectile {id}: {e}"))?;
            }
            if let Some(h) = p.homing {
                ensure!(
                    h.turn_rate > 0.0
                        && h.turn_rate <= 20.0
                        && (1.0..=1000.0).contains(&h.range)
                        && (0.0..=3.2).contains(&h.angle),
                    "Invalid homing of projectile {id}: turn_rate above 0 to 20, range 1 to \
                     1000, angle 0 to 3.2"
                );
            }
            if let Some(f) = p.falloff {
                ensure!(
                    (0.0..=10_000.0).contains(&f.near)
                        && (f.near..=10_000.0).contains(&f.far)
                        && (0.0..=100.0).contains(&f.far_damage),
                    "Invalid falloff of projectile {id}: near 0 to 10000, far from near to \
                     10000, far_damage 0 to 100"
                );
            }
        }
        self.effects.validate()?;
        for (slot, policy) in [
            ("Brick debris audio", &self.effects.brick_debris_audio),
            ("Ragdoll audio", &self.effects.ragdoll_audio),
        ] {
            if let Some(policy) = policy {
                for response in policy.responses() {
                    if let Some(sound) = self.sounds.get(&response.profile) {
                        ensure!(
                            !sound.local
                                && !sound.looping
                                && !sound.music
                                && sound.sustain.is_none(),
                            "{slot} {} must use positional one-shots",
                            response.profile
                        );
                    }
                }
            }
        }
        ensure!(
            self.sounds.len() <= MAX_SOUNDS,
            "Definition budget exceeded"
        );
        for (key, sound) in &self.sounds {
            ensure!(
                sound.sustain.is_none_or(|s| sound.looping
                    && !sound.music
                    && sound.variants.is_empty()
                    && s.loop_start_seconds.is_finite()
                    && (0.0..30.0).contains(&s.loop_start_seconds)
                    && s.attack_seconds.is_finite()
                    && (0.0..=2.0).contains(&s.attack_seconds)
                    && s.release_seconds.is_finite()
                    && (0.0..=2.0).contains(&s.release_seconds)),
                "Invalid held sound {key}"
            );
            ensure!(
                sound.variants.len() <= 64
                    && (sound.variants.is_empty() || (!sound.looping && !sound.music)),
                "Invalid sound {key}: variations are limited to 64 one-shot clips"
            );
            let mut seen = BTreeSet::new();
            for variant in &sound.variants {
                let target = self.sounds.get(&variant.profile);
                ensure!(
                    variant.weight.is_finite()
                        && (0.0..=1000.0).contains(&variant.weight)
                        && variant.weight > 0.
                        && seen.insert(&variant.profile)
                        && target.is_some_and(|t| t.variants.is_empty()
                            && !t.looping
                            && !t.music
                            && t.local == sound.local
                            && t.spatial == sound.spatial
                            && t.environment == sound.environment),
                    "Invalid sound {key}: variants need distinct single-clip profiles with matching placement and positive weights"
                );
            }
            ensure!(
                sound
                    .spatial
                    .is_none_or(|s| s.reference_distance.is_finite()
                        && s.max_distance.is_finite()
                        && s.reference_distance >= 0.01
                        && s.reference_distance <= s.max_distance
                        && s.max_distance <= 20_000.0),
                "Invalid sound {key}: spatial distances must be finite, 0.01 <= reference <= max <= 20000"
            );
            let lower = sound.file.to_ascii_lowercase();
            ensure!(
                key == &key.to_ascii_lowercase()
                    && !key.is_empty()
                    && key.len() <= 128
                    && !key.chars().any(char::is_control)
                    && sound.volume.is_finite()
                    && (0.0..=1.0).contains(&sound.volume)
                    && sound
                        .seconds
                        .is_none_or(|s| s.is_finite() && s > 0.0 && s <= 600.0)
                    && (lower.ends_with(".wav") || lower.ends_with(".ogg")),
                "Invalid sound {key}: keys are lower case, volume 0 to 1, seconds 0 to 600, file .wav or .ogg"
            );
            ensure!(
                !(sound.stock && sound.package.is_some()),
                "Invalid sound {key}: the game's own sound belongs to no package"
            );
        }
        let sound_paths = self
            .sounds
            .values()
            .flat_map(|s| std::iter::once(&s.file).chain(&s.package));
        for path in self
            .resources
            .iter()
            .flat_map(|r| r.native_file.iter().chain(&r.package))
            .chain(sound_paths)
        {
            ensure!(
                !path.starts_with('/')
                    && !path.contains(':')
                    && !path.contains('\\')
                    && !path.split('/').any(|part| part == ".."),
                "Unsafe native resource path"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod music_loop_tests {
    #[test]
    fn a_music_profile_ids_words_read_as_a_display_name() {
        assert_eq!(
            super::music_display_name("vehicle-stereo:retro-racer"),
            "Retro Racer"
        );
        assert_eq!(super::music_display_name("pack:garage_beat"), "Garage Beat");
        // No prefix, no separators: capitalized as it reads.
        assert_eq!(super::music_display_name("creepy"), "Creepy");
        // An id without words reads as itself.
        assert_eq!(super::music_display_name(":"), ":");
    }

    #[test]
    fn a_pack_offers_its_music_marked_loops_only() {
        let mut pack = super::Pack::default();
        pack.sounds.insert(
            "pack:retro-racer".into(),
            super::SoundDef {
                file: "retro-racer.ogg".to_string(),
                spatial: None,
                environment: None,
                variants: Vec::new(),
                volume: 1.,
                looping: false,
                sustain: None,
                local: false,
                music: true,
                stream_only: false,
                package: None,
                stock: false,
                seconds: None,
            },
        );
        pack.sounds.insert(
            "pack:bang".into(),
            super::SoundDef {
                file: "bang.wav".to_string(),
                spatial: None,
                environment: None,
                variants: Vec::new(),
                volume: 1.,
                looping: true,
                sustain: None,
                local: false,
                music: false,
                stream_only: false,
                package: None,
                stock: false,
                seconds: None,
            },
        );
        assert_eq!(
            pack.music_loops(),
            vec![("pack:retro-racer".to_string(), "Retro Racer".to_string())]
        );
    }

    #[test]
    fn stream_only_reads_on_a_sound_def_and_stays_out_when_unset() {
        // Absent: a sound ships with its package like any other.
        let plain: super::SoundDef = serde_json::from_str(r#"{"file": "bang.wav"}"#).unwrap();
        assert!(!plain.stream_only);
        // Set: the file streams from the server holding it when played.
        let streamed: super::SoundDef =
            serde_json::from_str(r#"{"file": "track.ogg", "music": true, "stream_only": true}"#)
                .unwrap();
        assert!(streamed.stream_only && streamed.music);
        // What an Add-On writes back leaves an unset mark out.
        assert!(
            !serde_json::to_string(&plain)
                .unwrap()
                .contains("stream_only")
        );
        // A misspelling is still refused.
        assert!(
            serde_json::from_str::<super::SoundDef>(
                r#"{"file": "track.ogg", "stream_onlyy": true}"#
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod spin_tests {
    use super::Spin;

    #[test]
    fn a_spin_speeds_up_and_slows_over_its_state_and_keeps_otherwise() {
        assert_eq!(Spin::SpinUp.speed(0., 0.25, 0.), 0.);
        assert_eq!(Spin::SpinUp.speed(0.125, 0.25, 0.), 0.5);
        assert_eq!(Spin::SpinUp.speed(1., 0.25, 0.), 1.);
        assert_eq!(Spin::SpinDown.speed(0.125, 0.25, 1.), 0.5);
        assert_eq!(Spin::SpinDown.speed(1., 0.25, 1.), 0.);
        assert_eq!(Spin::FullSpeed.speed(0., 0., 0.), 1.);
        assert_eq!(Spin::Stop.speed(0., 0., 1.), 0.);
        assert_eq!(Spin::Keep.speed(3., 0., 0.75), 0.75);
        // With no timeout the change is at once.
        assert_eq!(Spin::SpinUp.speed(0., 0., 0.), 1.);
    }
}
