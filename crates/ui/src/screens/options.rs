//! Native options and input capture. Script strings identify authored widgets;
//! they are never evaluated. Settings that only configured Torque's renderer,
//! audio drivers or network stack are hidden and the remaining authored rows
//! close up, so every visible control does something.
use super::*;
use crate::api::{BindInput, DisplayModes, UiAction, VoiceMode};
use crate::binds::{BindMap, RemapOutcome};
use crate::input::Chord;
use crate::prefs::Prefs;
use crate::profiles;
use crate::ui::Callback;
use crate::view::EventKind;
use bri_console::Clamp;
use bri_content::controls::DEFAULT_PROFILE;
use std::collections::HashMap;

/// Local screenshot encoding. JPEG uses the client's high-quality encoder;
/// PNG keeps exact pixels. Unset or invalid preferences use JPEG.
pub const SCREENSHOT_FORMAT: &str = "$pref::Screenshot::Format";
const SCREENSHOT_FORMAT_MENU: &str = "OptScreenshotFormatMenu";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenshotFormat {
    Jpeg,
    Png,
}
impl ScreenshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }
}
pub fn screenshot_format(prefs: &Prefs) -> ScreenshotFormat {
    if prefs
        .str_or(SCREENSHOT_FORMAT, "jpg")
        .trim()
        .eq_ignore_ascii_case("png")
    {
        ScreenshotFormat::Png
    } else {
        ScreenshotFormat::Jpeg
    }
}

const FULLSCREEN: &str = "$pref::Video::fullScreen";
const NO_VSYNC: &str = "$pref::Video::disableVerticalSync";
const RESOLUTION: &str = "$pref::Video::resolution";
/// v20's stock display defaults (800x600, VSync off) described the machines
/// of 2009, not this one. They are not defaults here, so a first Options
/// visit shows the real window and Done does not store them for next launch.
pub const MACHINE_PREFS: &[&str] = &[
    FULLSCREEN,
    NO_VSYNC,
    RESOLUTION,
    "$pref::Video::windowedRes",
];
pub const CHAT_SIZE: &str = "$Pref::Gui::ChatSize";
pub const KEYBOARD_TURN_SPEED: &str = "$pref::Input::KeyboardTurnSpeed";
const ANISOTROPY: &str = "$pref::OpenGL::anisotropy";
const SHADOW_QUALITY: &str = "$pref::ShadowQuality";
/// Not a v20 setting: 4x MSAA, on unless turned off.
const ANTI_ALIASING: &str = "$pref::Video::AntiAliasing";
/// Not a v20 setting (v20 shadowed only players, vehicles and items): bricks
/// cast sun shadows too, off unless turned on.
const BRICK_SHADOWS: &str = "$pref::Video::BrickShadows";
/// Not a v20 setting: percentage-closer soft shadows for the sun, whose edges
/// widen with the distance from their caster. Off unless turned on.
pub const PCSS_SUN_SHADOWS: &str = "$pref::Video::PcssSunShadows";
/// Not a v20 setting: sky-tinted shade in Unified and Dynamic lighting
/// (Classic never draws it), on unless turned off.
pub const SOFT_SHADING: &str = "$pref::Video::SoftShading";
/// Not a v20 setting: ambient occlusion, a contact-shading pass over the
/// world in Unified and Dynamic lighting, on unless turned off.
pub const AMBIENT_OCCLUSION: &str = "$pref::Video::AmbientOcclusion";
/// Not a v20 setting: a soft halo around the brightest parts of the world
/// (lamps, muzzle flashes), on unless turned off.
pub const BLOOM: &str = "$pref::Video::Bloom";
const SHADOW_RADIO: &str = "OPT_ShadowQuality";
/// Effect toggles under Display Settings: the gap above them and the margin
/// at either side of their two columns.
const TOGGLE_GAP: i32 = 4;
const TOGGLE_MARGIN: i32 = 10;
/// v20's Physics Quality radios (0 Best .. 4 Off; the stock default is 1,
/// High): how many knocked-out bricks tumble as debris at once.
pub const PHYSICS_QUALITY: &str = "$pref::PhysicsQuality";
const PHYSICS_RADIO: &str = "OPT_PhysicsQuality";
/// v20's `$pref::Physics::MaxBricks`: the debris limit itself. A radio sets
/// it to that quality's limit; the console sets any other number.
pub const MAX_BRICKS: &str = "$pref::Physics::MaxBricks";
/// Debris bodies alive at once for each Physics Quality, Best first. Off
/// leaves no debris: dead bricks just vanish.
pub const PHYSICS_LIMITS: [i64; 5] = [2048, 512, 256, 128, 0];
/// The most debris `$pref::Physics::MaxBricks` may ask for.
pub const MAX_BRICKS_RANGE: (i64, i64) = (0, 4096);
/// The debris limit the player chose: `$pref::Physics::MaxBricks` when they
/// set it, else their Physics Quality's.
pub fn debris_limit(p: &Prefs) -> usize {
    let limit = if p.is_set(MAX_BRICKS) {
        p.i64_or(MAX_BRICKS, PHYSICS_LIMITS[1])
    } else {
        PHYSICS_LIMITS[physics_quality(p)]
    };
    limit.clamp(MAX_BRICKS_RANGE.0, MAX_BRICKS_RANGE.1) as usize
}
fn physics_quality(p: &Prefs) -> usize {
    p.i64_or(PHYSICS_QUALITY, 1).clamp(0, 4) as usize
}
const PRECIPITATION: &str = "$pref::precipitationOn";
/// Not a v20 setting: the frame-rate cap in frames per second, 0 for none.
pub const MAX_FPS: &str = "$pref::Video::MaxFps";
/// The Max FPS menu's choices; 0 is Unlimited.
pub const MAX_FPS_CHOICES: &[u32] = &[30, 60, 75, 120, 144, 165, 240, 0];
const MAX_FPS_MENU: &str = "OptGraphicsMaxFpsMenu";
/// Not a v20 setting: colour-vision assistance for the 3D view (0 off,
/// 1 protanopia, 2 deuteranopia, 3 tritanopia).
pub const COLOR_VISION: &str = "$pref::Gui::ColorVision";
const COLOR_VISION_MENU: &str = "OptGraphicsColorVisionMenu";
const COLOR_VISION_CHOICES: [&str; 4] = ["Off", "Red-weak", "Green-weak", "Blue-weak"];
/// The colour-vision assistance `$pref::Gui::ColorVision` asks for.
pub fn color_vision(p: &Prefs) -> u32 {
    p.i64_or(COLOR_VISION, 0).clamp(0, 3) as u32
}
/// Not a v20 setting: the display ramp of games that set one through the
/// video driver (Unreal Engine 2's Brightness, Contrast and Gamma, as in Army
/// Operations' `Default.ini`), applied to the 3D view. The neutral values
/// are the identity ramp, so a game that sets nothing looks as it always has;
/// an Add-On's defaults script sets them for its own game.
pub const BRIGHTNESS: &str = "$pref::Video::Brightness";
pub const CONTRAST: &str = "$pref::Video::Contrast";
pub const GAMMA: &str = "$pref::Video::Gamma";
/// Brightness, Contrast and Gamma of the identity ramp (the renderer's
/// `bri_render::color::RAMP_NEUTRAL`; a client test keeps the two equal).
pub const DISPLAY_RAMP_NEUTRAL: [f32; 3] = [0.5, 0.5, 1.2];
const BRIGHTNESS_RANGE: (f32, f32) = (0.0, 1.0);
const CONTRAST_RANGE: (f32, f32) = (0.0, 1.0);
const GAMMA_RANGE: (f32, f32) = (0.5, 2.5);
/// The display ramp `$pref::Video::{Brightness,Contrast,Gamma}` ask for, as
/// `[brightness, contrast, gamma]`.
pub fn display_ramp(p: &Prefs) -> [f32; 3] {
    display_ramp_or(p, DISPLAY_RAMP_NEUTRAL)
}
/// As [`display_ramp`], with `fallback` (a map's own default) for each value the player has not set.
pub fn display_ramp_or(p: &Prefs, fallback: [f32; 3]) -> [f32; 3] {
    let [brightness, contrast, gamma] = fallback;
    let read = |pref, neutral: f32, range: (f32, f32)| {
        let v = p.f32_or(pref, neutral);
        if v.is_finite() {
            v.clamped(range.0, range.1)
        } else {
            neutral
        }
    };
    [
        read(BRIGHTNESS, brightness, BRIGHTNESS_RANGE),
        read(CONTRAST, contrast, CONTRAST_RANGE),
        read(GAMMA, gamma, GAMMA_RANGE),
    ]
}
/// The UI Size menu (`$pref::Gui::Scale`, percent; 0 is Auto).
const UI_SCALE_MENU: &str = "OptGraphicsUiScaleMenu";
pub const UI_SCALE_CHOICES: &[i64] = &[0, 100, 125, 150, 200, 250, 300];
const QUALITY_MENU: &str = "OptGraphicsQualityMenu";
/// Not a v20 setting (v20 had no mirrors): mirrors that reflect live, 0 Off
/// through 3 High, 2 unless chosen. The client's graphics settings read it.
pub const REFLECTIONS: &str = "$pref::Video::Reflections";
const REFLECTIONS_MENU: &str = "OptGraphicsReflectionsMenu";
const REFLECTIONS_CHOICES: [&str; 4] = ["Off", "Low", "Medium", "High"];
/// The Reflections level `$pref::Video::Reflections` asks for.
pub fn reflections(p: &Prefs) -> i64 {
    p.i64_or(REFLECTIONS, 2).clamp(0, 3)
}
/// Not a v20 setting: how maps and what stands on them are lit. 0 Classic
/// (v20: baked maps, sun-lit bricks), 2 Unified, the default (bricks share
/// the map's recovered lights, sun and shadows, with highlights), 3 Dynamic
/// (2, with the map's own surfaces lit live by those lights instead of its
/// baked lightmaps). 1, once Unified without highlights, reads as 2. The
/// client's graphics settings read it.
pub const LIGHTING: &str = "$pref::Video::Lighting";
const LIGHTING_MENU: &str = "OptGraphicsLightingMenu";
/// The menu's modes and the `$pref::Video::Lighting` value each saves.
const LIGHTING_CHOICES: [(&str, i64); 3] = [("Classic", 0), ("Unified", 2), ("Dynamic", 3)];
/// The lighting mode `$pref::Video::Lighting` asks for.
pub fn lighting(p: &Prefs) -> i64 {
    match p.i64_or(LIGHTING, 2) {
        ..=0 => 0,
        1 | 2 => 2,
        _ => 3,
    }
}
/// Not a v20 setting: the share of the window's width and height the world
/// draws at, in percent (100 unless chosen); the interface always draws at
/// full size. The client's graphics settings read it.
pub const RENDER_SCALE: &str = "$pref::Video::RenderScale";
const RENDER_SCALE_MENU: &str = "OptGraphicsRenderScaleMenu";
/// The menu's choices, highest first. A value set in the console that is no
/// choice still renders and lists itself as a percent.
const RENDER_SCALE_CHOICES: [i64; 4] = [100, 85, 75, 50];
/// A choice's menu label (anything else lists itself as a percent).
fn render_scale_label(p: i64) -> String {
    match p {
        100 => "Native".into(),
        85 => "Quality".into(),
        75 => "Balanced".into(),
        50 => "Performance".into(),
        _ => format!("{p}%"),
    }
}
/// The render scale `$pref::Video::RenderScale` asks for, 25 to 100.
pub fn render_scale(p: &Prefs) -> u32 {
    p.i64_or(RENDER_SCALE, 100).clamp(25, 100) as u32
}
/// Not a v20 setting: how the world is stretched over the window when Render
/// Scale draws fewer pixels than it does; 0 Bilinear (the interface's own
/// stretch), 1 FSR 3.1 (AMD's temporal reconstruction, `vendor/wgpu-ffx`),
/// 2 NIS (NVIDIA's spatial edge-aware scaling, `vendor/nvidia-image-scaling`).
/// The client's graphics settings read it.
pub const UPSCALER: &str = "$pref::Video::Upscaler";
const UPSCALER_MENU: &str = "OptGraphicsUpscalerMenu";
/// The menu's modes and the `$pref::Video::Upscaler` value each saves.
const UPSCALER_CHOICES: [(&str, i64); 3] = [("Bilinear", 0), ("FSR 3.1", 1), ("NIS", 2)];
/// The upscaler `$pref::Video::Upscaler` asks for (0 Bilinear, 1 FSR, 2 NIS).
pub fn upscaler(p: &Prefs) -> i64 {
    p.i64_or(UPSCALER, 0).clamp(0, 2)
}
/// Not a v20 setting: music bricks' volume (v20 only had Play Music).
pub const MUSIC_VOLUME: &str = "$pref::Audio::musicVolume";
/// Not a v20 setting: how loud other players' voices are in proximity voice
/// chat, 0 to 1 (0 silences them; voice chat stays on).
pub const VOICE_VOLUME: &str = "$pref::Voice::Volume";
/// Not a v20 setting: how the player's own voice is sent, as a
/// [`VoiceMode`] index: 0 Push-to-Talk, 1 Voice Activity Detection, 2 Disabled.
pub const VOICE_MODE: &str = "$pref::Voice::Mode";
/// Not a v20 setting: the microphone voice chat listens to, by name; empty
/// for the system's default.
pub const VOICE_DEVICE: &str = "$pref::Voice::InputDevice";
/// Before there was a mode, this chose voice activation.
const VOICE_ACTIVATION_LEGACY: &str = "$pref::Voice::VoiceActivation";
const VOICE_SLIDER: &str = "OptAudioVolumeVoice";
const VOICE_DEVICE_MENU: &str = "OptVoiceDeviceMenu";
const VOICE_MODE_MENU: &str = "OptVoiceModeMenu";
/// Height of the Voice section, including its microphone level preview.
const VOICE_HEIGHT: i32 = 350;
const VOICE_GAIN: &str = "OptVoiceMicGain";
const VOICE_THRESHOLD: &str = "OptVoiceThreshold";
const VOICE_METER: &str = "OptVoiceActivityMeter";
const VOICE_MODES: [(&str, VoiceMode); 3] = [
    ("Push-to-Talk", VoiceMode::PushToTalk),
    ("Voice Activity Detection", VoiceMode::VoiceActivity),
    ("Disabled", VoiceMode::Disabled),
];
/// The voice-activity mode the prefs ask for.
pub fn voice_mode(p: &Prefs) -> VoiceMode {
    match p.i64_or(VOICE_MODE, -1) {
        0 => VoiceMode::PushToTalk,
        1 => VoiceMode::VoiceActivity,
        2 => VoiceMode::Disabled,
        _ if p.bool_or(VOICE_ACTIVATION_LEGACY, false) => VoiceMode::VoiceActivity,
        _ => VoiceMode::PushToTalk,
    }
}
/// The microphone the prefs name, None for the default.
pub fn voice_device(p: &Prefs) -> Option<String> {
    let name = p.str_or(VOICE_DEVICE, "");
    (!name.trim().is_empty()).then(|| name.to_string())
}
/// Not a v20 setting: silence the game while another window has focus.
pub const MUTE_IN_BACKGROUND: &str = "$pref::Audio::MuteInBackground";
/// Not a v20 setting: short captions for game sounds ("[Explosion]").
pub const CAPTIONS: &str = "$pref::Audio::Captions";
/// v20's Advanced "Max Draw Distance" (`SliderGraphicsDistanceMax`): caps a
/// map's visible distance, 110 to 1000 units, 1000 by default.
pub const VISIBLE_DISTANCE_MAX: &str = "$pref::visibleDistanceMax";
const DISTANCE_SLIDER: &str = "SliderGraphicsDistanceMax";
const VISIBLE_DISTANCE_RANGE: (f32, f32) = (110.0, 1000.0);
/// The draw distance cap `$pref::visibleDistanceMax` asks for.
pub fn visible_distance_max(p: &Prefs) -> f32 {
    let v = p.f32_or(VISIBLE_DISTANCE_MAX, VISIBLE_DISTANCE_RANGE.1);
    if v.is_finite() {
        v.clamped(VISIBLE_DISTANCE_RANGE.0, VISIBLE_DISTANCE_RANGE.1)
    } else {
        VISIBLE_DISTANCE_RANGE.1
    }
}
/// Not a v20 setting: Crouch toggles instead of holding.
pub const TOGGLE_CROUCH: &str = "$pref::Input::ToggleCrouch";
const MUSIC_SLIDER: &str = "OptAudioVolumeMusic";
/// The renderer's anisotropy when the player never set one (8x, as
/// `bri_render::scene::TextureFiltering::default`).
const DEFAULT_ANISOTROPY: f32 = 7.0 / 15.0;

/// One Graphics Quality choice. Each sets the options that cost the most
/// frame time; the menu shows Custom when they match no preset.
struct Preset {
    name: &'static str,
    shadows: i64,
    anti_aliasing: bool,
    brick_shadows: bool,
    soft_sun_shadows: bool,
    anisotropy: f32,
    precipitation: bool,
    reflections: i64,
    /// The Lighting mode: Classic costs least, Dynamic most. High keeps the
    /// default Unified, so a new player's world looks as it always has.
    lighting: i64,
}
/// High is the renderer's defaults, so a new player sees High.
const PRESETS: &[Preset] = &[
    Preset {
        name: "Low",
        shadows: 4,
        anti_aliasing: false,
        brick_shadows: false,
        soft_sun_shadows: false,
        anisotropy: 0.0,
        precipitation: false,
        reflections: 0,
        lighting: 0,
    },
    Preset {
        name: "Medium",
        shadows: 2,
        anti_aliasing: true,
        brick_shadows: false,
        soft_sun_shadows: false,
        anisotropy: 3.0 / 15.0,
        precipitation: true,
        reflections: 1,
        lighting: 2,
    },
    Preset {
        name: "High",
        shadows: 0,
        anti_aliasing: true,
        brick_shadows: false,
        soft_sun_shadows: false,
        anisotropy: DEFAULT_ANISOTROPY,
        precipitation: true,
        reflections: 2,
        lighting: 2,
    },
    Preset {
        name: "Ultra",
        shadows: 0,
        anti_aliasing: true,
        brick_shadows: true,
        soft_sun_shadows: true,
        anisotropy: 1.0,
        precipitation: true,
        reflections: 3,
        lighting: 3,
    },
];
/// The Quality menu id for "Custom".
const CUSTOM_QUALITY: i64 = PRESETS.len() as i64;
/// Preferences a preset writes. Done always stores them, even when they
/// equal a stock default the renderer does not read.
const PRESET_PREFS: &[&str] = &[
    SHADOW_QUALITY,
    ANTI_ALIASING,
    BRICK_SHADOWS,
    PCSS_SUN_SHADOWS,
    ANISOTROPY,
    PRECIPITATION,
    REFLECTIONS,
    LIGHTING,
];
/// `$pref::Player::defaultFov`, the normal camera FOV in degrees (v20
/// default 90). The B4v21 patch of the reference v20 install adds its slider.
pub const DEFAULT_FOV: &str = "$pref::Player::defaultFov";
/// The patch's `SliderFOV` range; `validateFOV` rounds to whole degrees.
pub const FOV_RANGE: (f32, f32) = (70.0, 140.0);
const FOV_SLIDER: &str = "SliderFOV";
/// Not a v20 setting: look for a newer release once per start (on unless
/// turned off). The client's update check reads it.
pub const CHECK_FOR_UPDATES: &str = "$pref::Net::CheckForUpdates";
/// Slayer's client preference "Disable End of Round Report": score reports
/// a game opens (`Notice::Report`) stay closed.
pub const HIDE_REPORTS: &str = "$pref::HUD::HideReports";
/// Slayer's client preference "Display on Startup": an Add-On's welcome
/// help page opens on every join, not only the first.
pub const WELCOME_ALWAYS: &str = "$Pref::AddOnWelcome::Always";
/// The section an Add-On's Options key opens Options on (its client
/// preferences joined it).
pub const ADDON_SECTION: &str = "Gui Options";
/// Controls' "Invert Mouse In Vehicles"; the client reads it while driving
/// a mouse-steered vehicle. On by default, as stock v20's
/// `client/defaults.cs` ships it: moving the mouse up dips a plane's nose.
/// The reference install and v21 ship it off; Maxwell's v0.1.3 test with it
/// off reported the plane's pitch inverted.
pub const VEHICLE_MOUSE_INVERT: &str = "$Pref::Input::VehicleMouseInvert";
/// `$pref::Input::UseStrafeSteering`: the strafe keys steer a vehicle that
/// allows it, and the mouse looks around; off, the mouse steers it.
pub const USE_STRAFE_STEERING: &str = "$pref::Input::UseStrafeSteering";
/// `$pref::Input::UseAutoReturnSteering`.
pub const USE_AUTO_RETURN_STEERING: &str = "$pref::Input::UseAutoReturnSteering";
/// `$pref::Camera::SmoothChaseCam`: a vehicle's chase camera trails the
/// vehicle's heading and swings round to catch it up (`cameraLag`), the
/// smooth rotation fixing; off, the camera is stiff, locked to the
/// vehicle's direction like the on-foot camera. On by default, the feel
/// every build shipped with. The strafe driver's look-return is no part
/// of it: that eases home whenever strafe steering is on.
pub const SMOOTH_CHASE_CAM: &str = "$pref::Camera::SmoothChaseCam";
/// Defaults that replace the UI pack's, which come from stock v20's
/// `client/defaults.cs` (both steering prefs 1). The designated reference
/// install (`base/client/defaults.cs`) and Maxwell's own v20 prefs ship
/// both 0: a Jeep's driver steers with the mouse, as Maxwell expects.
/// The chase camera toggle is new: on, the smooth rotation chase every
/// build shipped with.
pub const NATIVE_DEFAULTS: &[(&str, &str)] = &[
    (USE_STRAFE_STEERING, "0"),
    (USE_AUTO_RETURN_STEERING, "0"),
    (SMOOTH_CHASE_CAM, "1"),
];
/// Checkboxes whose v20 default is on.
const DEFAULT_ON: &[&str] = &[
    "$pref::OpenGL::textureTrilinear",
    VEHICLE_MOUSE_INVERT,
    ANTI_ALIASING,
    SOFT_SHADING,
    AMBIENT_OCCLUSION,
    BLOOM,
    PRECIPITATION,
    CHECK_FOR_UPDATES,
];
/// Checkbox preferences the native game honours.
const CHECKBOX_PREFS: &[&str] = &[
    HIDE_REPORTS,
    WELCOME_ALWAYS,
    FULLSCREEN,
    NO_VSYNC,
    PRECIPITATION,
    "$pref::OpenGL::textureTrilinear",
    "$pref::OpenGL::useGLNearest",
    ANTI_ALIASING,
    BRICK_SHADOWS,
    PCSS_SUN_SHADOWS,
    SOFT_SHADING,
    AMBIENT_OCCLUSION,
    BLOOM,
    CHECK_FOR_UPDATES,
    "$Pref::Audio::PlayMusic",
    "$Pref::Audio::MenuSounds",
    "$Pref::Audio::PlayBrickPlantSound",
    "$Pref::Audio::PlayBrickMoveSound",
    "$Pref::Audio::PlantErrorSound",
    "$pref::HUD::showToolTips",
    "$pref::HUD::HidePaintBox",
    "$pref::HUD::HideToolBox",
    "$pref::HUD::HideBrickBox",
    "$pref::Hud::RecolorBrickIcons",
    "$pref::Gui::ShowBrickSlotNumbers",
    "$Pref::Gui::ColorEscapeMenu",
    super::play::SMALL_PLANT_ERRORS,
    "$pref::Input::FastFirstThirdPerson",
    "$pref::Input::UseSuperShiftSmartToggle",
    "$pref::Input::UseSuperShiftToggle",
    "$pref::Input::QueueBrickBuying",
    "$pref::Input::ReverseBrickScroll",
    "$pref::Input::noobjet",
    "$pref::Input::MouseInvert",
    VEHICLE_MOUSE_INVERT,
    MUTE_IN_BACKGROUND,
    TOGGLE_CROUCH,
    SMOOTH_CHASE_CAM,
    CAPTIONS,
    "$Pref::Chat::CurseFilter",
    "$pref::Chat::ChatRepeat",
    "$pref::Input::AutoLight",
    TEMP_BRICK_OUTSIDE_PAINT,
    TEMP_BRICK_INSIDE_PAINT,
    // v20 authored Render Items outside the Advanced pane, where nobody
    // could reach it; the game still honours the pref.
    "$pref::Player::renderMyJets",
    // Sent to the host (`SteeringPrefsEvent`); final touches builds them.
    USE_STRAFE_STEERING,
    USE_AUTO_RETURN_STEERING,
];
/// Advanced's temp brick rows: the ghost's outside and inside colours come
/// from the paint can unless these are off (`OptionsDlg::UpdateTempBrickBlockers`).
pub const TEMP_BRICK_OUTSIDE_PAINT: &str = "$pref::HUD::tempBrickOutsideUsePaintColor";
pub const TEMP_BRICK_INSIDE_PAINT: &str = "$pref::HUD::tempBrickInsideUsePaintColor";
/// The temp brick's number fields: (control, label, pref, min, max), clamped
/// as `optionsDlg::apply` did.
const TEMP_BRICK_FIELDS: &[(&str, &str, &str, f32, f32)] = &[
    (
        "Opt_TempBrickFlashTime",
        "Temp Brick Flash Time",
        "$pref::HUD::tempBrickFlashTime",
        100.0,
        10000.0,
    ),
    (
        "Opt_TempBrickFlashRange",
        "Temp Brick Flash Range",
        "$pref::HUD::tempBrickFlashRange",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickFlashOffset",
        "Temp Brick Flash Offset",
        "$pref::HUD::tempBrickFlashoffset",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickOutsideRed",
        "Temp Brick Outside Color",
        "$pref::HUD::tempBrickOutsideRed",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickOutsideGreen",
        "Temp Brick Outside Color",
        "$pref::HUD::tempBrickOutsideGreen",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickOutsideBlue",
        "Temp Brick Outside Color",
        "$pref::HUD::tempBrickOutsideBlue",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickInsideRed",
        "Temp Brick Inside Color",
        "$pref::HUD::tempBrickInsideRed",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickInsideGreen",
        "Temp Brick Inside Color",
        "$pref::HUD::tempBrickInsideGreen",
        0.0,
        1.0,
    ),
    (
        "Opt_TempBrickInsideBlue",
        "Temp Brick Inside Color",
        "$pref::HUD::tempBrickInsideBlue",
        0.0,
        1.0,
    ),
];
/// Other authored controls with native behaviour.
const SUPPORTED_CONTROLS: &[&str] = &[
    "OptGraphicsResolutionMenu",
    "OptAudioVolumeMaster",
    "OptAudioVolumeShell",
    "OptAudioVolumeSim",
    "SliderControlsMouseSensitivity",
    "slider_KeyboardTurnSpeed",
    "Opt_ChatLineTime",
    "Opt_MaxChatLines",
    "Opt_TempBrickFlashTime",
    "Opt_TempBrickFlashRange",
    "Opt_TempBrickFlashOffset",
    "Opt_TempBrickOutsideRed",
    "Opt_TempBrickOutsideGreen",
    "Opt_TempBrickOutsideBlue",
    "Opt_TempBrickInsideRed",
    "Opt_TempBrickInsideGreen",
    "Opt_TempBrickInsideBlue",
    "OptRemapList",
    "SliderGraphicsAnisotropy",
    DISTANCE_SLIDER,
    FOV_SLIDER,
];
const CHAT_SIZE_RADIO: &str = "OPT_ChatSize";
const VALUE_CLASSES: &[&str] = &[
    "GuiCheckBoxCtrl",
    "GuiRadioCtrl",
    "GuiSliderCtrl",
    "GuiPopUpMenuCtrl",
    "GuiTextEditCtrl",
    "GuiTextListCtrl",
];
pub(crate) const VOLUMES: &[(&str, &str, &str)] = &[
    (
        "OptAudioVolumeMaster",
        "$pref::Audio::masterVolume",
        "master",
    ),
    (
        "OptAudioVolumeShell",
        "$pref::Audio::channelVolume1",
        "shell",
    ),
    ("OptAudioVolumeSim", "$pref::Audio::channelVolume2", "sim"),
    (MUSIC_SLIDER, MUSIC_VOLUME, "music"),
    (VOICE_SLIDER, VOICE_VOLUME, "voice"),
];
/// Sliders that show their value to their right.
const READOUTS: &[&str] = &[
    "OptAudioVolumeMaster",
    "OptAudioVolumeShell",
    "OptAudioVolumeSim",
    MUSIC_SLIDER,
    VOICE_SLIDER,
    VOICE_GAIN,
    VOICE_THRESHOLD,
    "SliderControlsMouseSensitivity",
    "slider_KeyboardTurnSpeed",
    "SliderGraphicsAnisotropy",
    DISTANCE_SLIDER,
    FOV_SLIDER,
];

/// The text a slider's readout shows for `value`.
fn readout(slider: &str, value: f32) -> String {
    match slider {
        VOICE_GAIN => format!("{value:.1}x"),
        VOICE_THRESHOLD => format!("{:.0}%", value * 100.0),
        FOV_SLIDER | DISTANCE_SLIDER => format!("{value:.0}"),
        "SliderGraphicsAnisotropy" => {
            // As `TextureFiltering::from_v20` rounds it.
            let samples = 1.0 + value.clamped(0.0, 1.0) * 15.0;
            match [16, 8, 4, 2].into_iter().find(|n| samples >= *n as f32) {
                Some(n) => format!("{n}x"),
                None => "Off".into(),
            }
        }
        "SliderControlsMouseSensitivity" | "slider_KeyboardTurnSpeed" => format!("{value:.2}"),
        _ => format!("{:.0}%", value.clamped(0.0, 1.0) * 100.0),
    }
}

/// A volume pref as a gain in 0..=1 (full when unset or unreadable).
pub fn volume(p: &Prefs, pref: &str) -> f32 {
    let v = p.f32_or(pref, 1.0);
    if v.is_finite() {
        v.clamped(0.0, 1.0)
    } else {
        1.0
    }
}

/// The frame-rate cap `$pref::Video::MaxFps` asks for, `None` for none.
pub fn max_fps(p: &Prefs) -> Option<u32> {
    let fps = p.i64_or(MAX_FPS, 0);
    (fps > 0).then(|| fps.clamp(15, 1000) as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DisplaySettings {
    resolution: (u32, u32),
    fullscreen: bool,
    vsync: bool,
}

fn display(p: &Prefs, fallback: (i32, i32)) -> DisplaySettings {
    let words: Vec<_> = p.str_or(RESOLUTION, "").split_whitespace().collect();
    let resolution = words
        .first()
        .and_then(|w| w.parse().ok())
        .zip(words.get(1).and_then(|h| h.parse().ok()))
        .filter(|&(w, h)| w >= 640 && h >= 480)
        .unwrap_or((fallback.0.max(640) as u32, fallback.1.max(480) as u32));
    DisplaySettings {
        resolution,
        fullscreen: p.bool_or(FULLSCREEN, false),
        vsync: !p.bool_or(NO_VSYNC, false),
    }
}
/// A display change the platform made itself (Alt+Enter, or a saved mode
/// the monitor cannot show), kept so the next launch matches it.
pub fn record_display(p: &mut Prefs, resolution: (u32, u32), fullscreen: bool) {
    let vsync = !p.bool_or(NO_VSYNC, false);
    put_display(
        p,
        DisplaySettings {
            resolution,
            fullscreen,
            vsync,
        },
    );
}

/// Common window sizes, including aspect ratios often absent from a monitor's
/// exclusive video modes. The platform filters these to the available desktop.
/// Also used before a monitor has been reported to the options screen.
pub const COMMON_WINDOWED_SIZES: &[(u32, u32)] = &[
    (640, 480),
    (800, 600),
    (1024, 768),
    (1280, 960),
    (1600, 1200),
    (2048, 1536),
    (1280, 1024),
    (1280, 720),
    (1280, 800),
    (1440, 900),
    (1680, 1050),
    (1920, 1200),
    (2560, 1600),
    (1440, 960),
    (1920, 1280),
    (2160, 1440),
    (1680, 720),
    (2560, 1080),
    (3440, 1440),
    (5120, 2160),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];

/// v20's `OptGraphicsResolutionMenu::init`: the list depends on the
/// fullscreen toggle. Fullscreen is borderless at the monitor's own size;
/// windowed sizes come from the monitor's modes that fit on the desktop.
fn resolution_list(
    modes: Option<&DisplayModes>,
    fullscreen: bool,
    current: (u32, u32),
) -> Vec<(u32, u32)> {
    let mut list = match modes {
        Some(m) if fullscreen => vec![m.native],
        Some(m) if !m.windowed.is_empty() => m.windowed.clone(),
        _ => {
            let mut l = COMMON_WINDOWED_SIZES.to_vec();
            l.push(current);
            l
        }
    };
    list.sort_unstable();
    list.dedup();
    list
}

fn put_display(p: &mut Prefs, d: DisplaySettings) {
    p.set(
        RESOLUTION,
        format!("{} {} 32", d.resolution.0, d.resolution.1),
    );
    p.set_bool(FULLSCREEN, d.fullscreen);
    p.set_bool(NO_VSYNC, !d.vsync);
}

/// The normal camera FOV in whole degrees within the slider's range.
pub fn default_fov(p: &Prefs) -> f32 {
    let fov = p.f32_or(DEFAULT_FOV, 90.0);
    if fov.is_finite() {
        fov.round().clamped(FOV_RANGE.0, FOV_RANGE.1)
    } else {
        90.0
    }
}

/// `$pref::Input::MouseSensitivity`: v20 default 0.75, the Options slider's
/// range. Every reader and writer uses this range.
pub const MOUSE_SENSITIVITY: &str = "$pref::Input::MouseSensitivity";
pub const MOUSE_SENSITIVITY_RANGE: (f32, f32) = (0.02, 2.0);
pub fn mouse_sensitivity(p: &Prefs) -> f32 {
    let v = p.f32_or(MOUSE_SENSITIVITY, 0.75);
    if v.is_finite() {
        v.clamped(MOUSE_SENSITIVITY_RANGE.0, MOUSE_SENSITIVITY_RANGE.1)
    } else {
        0.75
    }
}

/// `$Pref::Chat::MaxDisplayLines`: v20 default 8, the Options field's range.
pub const CHAT_LINES: &str = "$Pref::Chat::MaxDisplayLines";
pub const CHAT_LINES_RANGE: (i64, i64) = (4, 100);
pub fn chat_lines(p: &Prefs) -> usize {
    p.i64_or(CHAT_LINES, 8)
        .clamp(CHAT_LINES_RANGE.0, CHAT_LINES_RANGE.1) as usize
}

/// `$Pref::player::CurrentFOV`, the zoom FOV: v20 default 10; the wheel
/// steps it by 5 within 5–85 while zoomed.
pub const ZOOM_FOV: &str = "$Pref::player::CurrentFOV";
pub const ZOOM_FOV_RANGE: (f32, f32) = (5.0, 85.0);
pub fn zoom_fov(p: &Prefs) -> f32 {
    let v = p.f32_or(ZOOM_FOV, 10.0);
    if v.is_finite() {
        v.clamped(ZOOM_FOV_RANGE.0, ZOOM_FOV_RANGE.1)
    } else {
        10.0
    }
}

/// `$Pref::Gui::ChatSize` (0–10, v20 default 4) selects the chat HUD font
/// profiles `BlockChatTextSize<n>Profile` and friends.
pub fn chat_size(p: &Prefs) -> i64 {
    p.i64_or(CHAT_SIZE, 4).clamp(0, 10)
}

fn supported(v: &View, n: NodeId) -> bool {
    let c = &v.node(n).ctrl;
    let name = c.name.as_deref().unwrap_or_default();
    c.variable
        .as_deref()
        .is_some_and(|var| CHECKBOX_PREFS.iter().any(|p| p.eq_ignore_ascii_case(var)))
        || SUPPORTED_CONTROLS.contains(&name)
        || name.starts_with(CHAT_SIZE_RADIO)
        || name.starts_with(SHADOW_RADIO)
        || name.starts_with(PHYSICS_RADIO)
}

fn is_value(v: &View, n: NodeId) -> bool {
    VALUE_CLASSES.contains(&v.node(n).ctrl.class.as_str())
}

/// Authored option sections are swatches whose first row is a title bar
/// swatch at (2, 2).
fn is_section(v: &View, n: NodeId) -> bool {
    let node = v.node(n);
    node.ctrl.class == "GuiSwatchCtrl"
        && node.children.iter().any(|&k| {
            let c = &v.node(k).ctrl;
            c.class == "GuiSwatchCtrl" && c.position == [2, 2]
        })
}

fn section_title(v: &View, n: NodeId) -> String {
    v.node(n)
        .children
        .iter()
        .find(|&&k| v.node(k).ctrl.class == "GuiTextCtrl" && v.node(k).ctrl.position[1] <= 3)
        .map(|&k| v.text_of(k))
        .unwrap_or_default()
}

fn find_section(v: &View, title: &str) -> Option<NodeId> {
    v.walk()
        .find(|&n| is_section(v, n) && section_title(v, n) == title)
}

fn shows_values(v: &View, n: NodeId) -> bool {
    v.node(n).state.visible
        && (is_value(v, n) || v.node(n).children.iter().any(|&k| shows_values(v, k)))
}

/// A label names the control that starts just right of it on its row.
fn labels(label: &Control, value: &Control) -> bool {
    let gap = value.position[0] - (label.position[0] + label.extent[0]);
    (-4..=24).contains(&gap)
        && label.position[1] < value.position[1] + value.extent[1]
        && value.position[1] < label.position[1] + label.extent[1]
}

/// Hide a section's labels whose control is gone, then move the
/// remaining rows up over the rows that are now empty. Returns the bottom
/// of the visible content in section coordinates.
fn close_rows(v: &mut View, section: NodeId) -> i32 {
    let body: Vec<NodeId> = v
        .node(section)
        .children
        .iter()
        .copied()
        .filter(|&k| v.node(k).ctrl.position[1] > 3)
        .collect();
    for &k in &body {
        if v.node(k).ctrl.class == "GuiTextCtrl"
            && !body.iter().any(|&o| {
                is_value(v, o)
                    && v.node(o).state.visible
                    && labels(&v.node(k).ctrl, &v.node(o).ctrl)
            })
        {
            v.set_visible(k, false);
        }
    }
    let mut rows: Vec<i32> = body.iter().map(|&k| v.node(k).ctrl.position[1]).collect();
    rows.sort_unstable();
    rows.dedup();
    let mut row_shifts = Vec::with_capacity(rows.len());
    let mut shift = 0;
    for (i, &row) in rows.iter().enumerate() {
        row_shifts.push((row, shift));
        let kept = body
            .iter()
            .any(|&k| v.node(k).ctrl.position[1] == row && v.node(k).state.visible);
        if !kept && let Some(next) = rows.get(i + 1) {
            shift += next - row;
        }
    }
    let mut kept: Vec<NodeId> = body
        .iter()
        .copied()
        .filter(|&k| v.node(k).state.visible)
        .collect();
    kept.sort_by_key(|&k| v.node(k).ctrl.position[1]);
    // Closing rows never slides a control onto one above it in the same
    // column (Fullscreen and Vsync, Precipitation and Trilinear): it stays
    // at least the upper one's height below, a checkbox's being its 16-pixel
    // row rather than its generous extent.
    let mut placed: Vec<(NodeId, i32)> = Vec::with_capacity(kept.len());
    for &k in &kept {
        let c = &v.node(k).ctrl;
        let y = c.position[1];
        let mut new_y = y - row_shifts
            .iter()
            .find(|(row, _)| *row == y)
            .map_or(0, |(_, s)| *s);
        let (x, w) = (c.position[0], c.extent[0]);
        for &(p, p_y) in &placed {
            let pc = &v.node(p).ctrl;
            let same_column = pc.position[0] < x + w && x < pc.position[0] + pc.extent[0];
            if same_column && pc.position[1] < y {
                let height = if pc.class == "GuiCheckBoxCtrl" {
                    16
                } else {
                    pc.extent[1]
                };
                new_y = new_y.max(p_y + (y - pc.position[1]).min(height));
            }
        }
        placed.push((k, new_y));
    }
    let mut bottom = 23;
    for (k, y) in placed {
        let c = &mut v.nodes[k].ctrl;
        c.position[1] = y;
        bottom = bottom.max(y + c.extent[1]);
    }
    bottom
}

/// v20 sized each volume label to its own text, ending where its slider
/// starts. The longer names ("Interface Volume") would be clipped at both
/// ends, so the label keeps its right edge and grows to the pane's edge.
fn widen_label(label: &mut Control) {
    let right = label.position[0] + label.extent[0];
    label.position[0] = 1;
    label.extent[0] = (right - 1).max(label.extent[0]);
}

/// Audio additions: v20's Shell and Sim volumes get the names players know,
/// and a Music volume and Mute in Background follow them.
fn audio_rows(v: &mut View) {
    let (Some(shell), Some(sim)) = (v.id("OptAudioVolumeShell"), v.id("OptAudioVolumeSim")) else {
        return;
    };
    let Some(parent) = v.node(sim).parent else {
        return;
    };
    let label_of = |v: &View, slider: NodeId| {
        v.node(parent).children.iter().copied().find(|&k| {
            v.node(k).ctrl.class == "GuiTextCtrl" && labels(&v.node(k).ctrl, &v.node(slider).ctrl)
        })
    };
    for (slider, from, to) in [(shell, "Shell", "Interface"), (sim, "Sim", "Effects")] {
        if let Some(l) = label_of(v, slider) {
            let text = v.text_of(l).replace(from, to);
            v.nodes[l].ctrl.text = Some(text);
            widen_label(&mut v.nodes[l].ctrl);
        }
    }
    let (s, sim_ctrl) = (v.node(shell).ctrl.clone(), v.node(sim).ctrl.clone());
    let step = match sim_ctrl.position[1] - s.position[1] {
        d if d > 0 => d,
        _ => sim_ctrl.extent[1] + 12,
    };
    let mut music = sim_ctrl.clone();
    music.name = Some(MUSIC_SLIDER.into());
    music.variable = None;
    music.command = None;
    music.position[1] += step;
    if let Some(l) = label_of(v, sim) {
        let mut label = v.node(l).ctrl.clone();
        let text = v.text_of(l).replace("Effects", "Music");
        label.text = Some(if text.contains("Music") {
            text
        } else {
            "Music:".into()
        });
        label.position[1] += step;
        widen_label(&mut label);
        v.add(parent, label);
    }
    // Voice Chat volume follows Music, with its own label.
    let mut voice = music.clone();
    voice.name = Some(VOICE_SLIDER.into());
    voice.position[1] += step;
    let voice_label = v
        .node(parent)
        .children
        .iter()
        .copied()
        .rev()
        .find(|&k| v.node(k).ctrl.class == "GuiTextCtrl" && labels(&v.node(k).ctrl, &music));
    if let Some(l) = voice_label {
        let mut label = v.node(l).ctrl.clone();
        label.text = Some("Voice Volume:".into());
        label.position[1] += step;
        widen_label(&mut label);
        v.add(parent, label);
    }
    v.add(parent, music);
    v.add(parent, voice.clone());
    let y = voice.position[1];
    let x = label_of(v, sim).map_or(sim_ctrl.position[0], |l| v.node(l).ctrl.position[0]);
    let mut mute = ctrl(
        "GuiCheckBoxCtrl",
        "GuiCheckBoxProfile",
        Rect::new(x, y + step, 220, 20),
    );
    // Look like the pane's own checkboxes.
    if let Some(style) = v
        .walk()
        .find(|&n| {
            v.node(n)
                .ctrl
                .variable
                .as_deref()
                .is_some_and(|var| var.eq_ignore_ascii_case("$Pref::Audio::PlayMusic"))
        })
        .map(|n| v.node(n).ctrl.clone())
    {
        mute.style = style.style;
        mute.extent[1] = style.extent[1];
    }
    mute.name = Some("OptAudioMuteInBackground".into());
    mute.variable = Some(MUTE_IN_BACKGROUND.into());
    mute.text = Some("Mute when in background".into());
    let mut captions = mute.clone();
    captions.position[1] += step;
    captions.name = Some("OptAudioCaptions".into());
    captions.variable = Some(CAPTIONS.into());
    captions.text = Some("Show captions for sounds".into());
    v.add(parent, mute);
    v.add(parent, captions);
}

/// The steering toggles ship in the Advanced pane, but they are input
/// options like the rest of the Controls pane: clone them into its Options
/// section, under Invert Mouse In Vehicles, and hide the Advanced originals.
/// The section pruning retires the emptied Advanced section on its own.
fn steering_rows(v: &mut View) {
    let Some(anchor) = v.walk().find(|&n| {
        v.node(n)
            .ctrl
            .variable
            .as_deref()
            .is_some_and(|var| var.eq_ignore_ascii_case(VEHICLE_MOUSE_INVERT))
    }) else {
        return;
    };
    let Some(parent) = v.node(anchor).parent else {
        return;
    };
    let (x, y) = {
        let c = &v.node(anchor).ctrl;
        (c.position[0], c.position[1])
    };
    for (i, pref) in [USE_STRAFE_STEERING, USE_AUTO_RETURN_STEERING]
        .into_iter()
        .enumerate()
    {
        let Some(src) = v.walk().find(|&n| {
            v.node(n)
                .ctrl
                .variable
                .as_deref()
                .is_some_and(|var| var.eq_ignore_ascii_case(pref))
        }) else {
            continue;
        };
        if !v.node(src).state.visible {
            continue;
        }
        let mut clone = v.node(src).ctrl.clone();
        // The Advanced pair carries stock v20's duplicated
        // OptGraphicsTexturedFog name; identity is the variable, so the
        // clone needs no name of its own.
        clone.name = None;
        clone.position = [x, y + 5 + i as i32 * 8];
        clone.extent[0] = clone.extent[0].max(220);
        v.add(parent, clone);
        v.set_visible(src, false);
    }
}

/// Controls additions: the Toggle Crouch and Smooth chase camera
/// checkboxes under v20's own input checkboxes, styled like them.
fn input_rows(v: &mut View) {
    let Some(anchor) = v.walk().find(|&n| {
        v.node(n)
            .ctrl
            .variable
            .as_deref()
            .is_some_and(|var| var.eq_ignore_ascii_case("$pref::Input::noobjet"))
    }) else {
        return;
    };
    let Some(parent) = v.node(anchor).parent else {
        return;
    };
    let bottom = v
        .node(parent)
        .children
        .iter()
        .map(|&k| v.node(k).ctrl.position[1] + v.node(k).ctrl.extent[1])
        .max()
        .unwrap_or(0);
    let row = v.node(anchor).ctrl.extent[1] + 2;
    for (i, (name, pref, text)) in [
        (
            "OptInputToggleCrouch",
            TOGGLE_CROUCH,
            "Toggle crouch (press once)",
        ),
        (
            "OptInputSmoothChaseCam",
            SMOOTH_CHASE_CAM,
            "Smooth chase camera",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut toggle = v.node(anchor).ctrl.clone();
        toggle.position[1] = bottom + 4 + i as i32 * row;
        toggle.extent[0] = toggle.extent[0].max(220);
        toggle.name = Some(name.into());
        toggle.variable = Some(pref.into());
        toggle.command = None;
        toggle.text = Some(text.into());
        v.add(parent, toggle);
    }
    // v20's Options section ends where the pane's sections do; its rows
    // close up to keep Invert Mouse In Vehicles, Toggle Crouch and the
    // chase camera toggle inside.
    let room = PANE_BOTTOM - v.node(parent).ctrl.position[1];
    let checks: Vec<NodeId> = v
        .node(parent)
        .children
        .iter()
        .copied()
        .filter(|&k| v.node(k).state.visible && v.node(k).ctrl.class == "GuiCheckBoxCtrl")
        .collect();
    let mut rows: Vec<i32> = checks.iter().map(|&k| v.node(k).ctrl.position[1]).collect();
    rows.sort_unstable();
    rows.dedup();
    let (Some(&first), Some(&last)) = (rows.first(), rows.last()) else {
        return;
    };
    let mut height = checks
        .iter()
        .map(|&k| v.node(k).ctrl.extent[1])
        .max()
        .unwrap_or(23);
    if last + height + 4 > room && rows.len() > 1 {
        // The steering toggles push the section past what its authored
        // heights allow; shrink every row to the checkbox row's height so
        // they tile exactly and each keeps a click target of its own.
        for &k in &checks {
            v.nodes[k].ctrl.extent[1] = CHECKBOX_ROW;
        }
        height = CHECKBOX_ROW;
        let step = (room - 4 - height - first) / (rows.len() as i32 - 1);
        for &k in &checks {
            let i = rows
                .iter()
                .position(|&r| r == v.node(k).ctrl.position[1])
                .unwrap_or(0);
            v.nodes[k].ctrl.position[1] = first + step * i as i32;
        }
    }
    let h = &mut v.nodes[parent].ctrl.extent[1];
    *h = (*h).max(room);
}

/// Where v20's option panes end: every tab's sections stop above Done.
const PANE_BOTTOM: i32 = 368;
/// The Options rows shrink to this when they no longer fit: the 13-pixel
/// checkbox bitmap and the 14-pixel text line both fit, and at the fitted
/// pitch the rows tile without overlapping click targets.
const CHECKBOX_ROW: i32 = 15;

/// The resolution menu fits "1920 x 1080"; Fullscreen, Vsync and Apply
/// shift right to make room.
fn widen_resolution_menu(v: &mut View) {
    let Some(menu) = v.id("OptGraphicsResolutionMenu") else {
        return;
    };
    let Some(parent) = v.node(menu).parent else {
        return;
    };
    let c = &v.node(menu).ctrl;
    let (right, grow) = (c.position[0] + c.extent[0], 90 - c.extent[0]);
    if grow <= 0 {
        return;
    }
    v.nodes[menu].ctrl.extent[0] += grow;
    for k in v.node(parent).children.clone() {
        let c = &mut v.nodes[k].ctrl;
        if c.position[0] >= right && c.position[1] > 3 {
            c.position[0] += grow;
            // Apply (by now the bitmap button native_layout gave it) gives
            // up the width, so it still ends inside the section.
            if c.class == "GuiButtonCtrl" || c.class == "GuiBitmapButtonCtrl" {
                c.extent[0] -= grow;
            }
        }
    }
}

/// Swatches directly on a pane that frame nothing any more (v20's fillers
/// between the quality sections, emptied driver panels) are hidden.
fn hide_empty_fillers(v: &mut View, pane: NodeId) {
    for k in v.node(pane).children.clone() {
        let n = v.node(k);
        if n.ctrl.class == "GuiSwatchCtrl"
            && n.state.visible
            && !n.children.iter().any(|&c| v.node(c).state.visible)
        {
            v.set_visible(k, false);
        }
    }
}

/// The bottom of a section's visible rows, in section coordinates.
fn content_bottom(v: &View, section: NodeId) -> i32 {
    v.node(section)
        .children
        .iter()
        .filter(|&&k| v.node(k).state.visible)
        .map(|&k| v.node(k).ctrl.position[1] + v.node(k).ctrl.extent[1])
        .max()
        .unwrap_or(0)
}

/// Graphics: Display Settings grows to hold the added rows, and Shadow
/// Quality and Physics Quality (the quality sections left) go side by side
/// under whichever column has room for them, the other column running the
/// full height. Nothing is clipped and no empty band is left where v20's
/// other quality sections were.
fn graphics_pane(v: &mut View) {
    let (Some(pane), Some(display), Some(gui), Some(shadow)) = (
        v.id("OptGraphicsPane"),
        find_section(v, "Display Settings"),
        find_section(v, "Gui Settings"),
        find_section(v, "Shadow Quality"),
    ) else {
        return;
    };
    hide_empty_fillers(v, pane);
    let d = v.node(display).ctrl.clone();
    let g = v.node(gui).ctrl.clone();
    let display_h = d.extent[1].max(content_bottom(v, display) + 8);
    let gui_h = g.extent[1].max(content_bottom(v, gui) + 8);
    let physics = find_section(v, "Physics Quality").filter(|&n| v.node(n).state.visible);
    let shadow_h = physics
        .map_or(0, |p| content_bottom(v, p))
        .max(content_bottom(v, shadow))
        + 8;
    let (above, full) = if d.position[1] + display_h + 3 + shadow_h <= PANE_BOTTOM {
        ((display, d.clone(), display_h), gui)
    } else {
        ((gui, g.clone(), gui_h), display)
    };
    let (column, c, height) = above;
    v.nodes[column].ctrl.extent[1] = height;
    let top = c.position[1] + height + 3;
    let sections: Vec<NodeId> = std::iter::once(shadow).chain(physics).collect();
    let gap = 3;
    let width = (c.extent[0] - gap * (sections.len() as i32 - 1)) / sections.len() as i32;
    for (i, &section) in sections.iter().enumerate() {
        let s = &mut v.nodes[section].ctrl;
        s.position = [c.position[0] + i as i32 * (width + gap), top];
        s.extent = [width, PANE_BOTTOM - top];
        // The title bar spans the section.
        for k in v.node(section).children.clone() {
            let c = &mut v.nodes[k].ctrl;
            if c.class == "GuiSwatchCtrl" && c.position == [2, 2] {
                c.extent[0] = width - 4;
            }
        }
    }
    let f = &mut v.nodes[full].ctrl;
    f.extent[1] = PANE_BOTTOM - f.position[1];
}

/// Audio: the driver panel under Volume is gone; Volume and Audio Options
/// run the full height.
fn audio_pane(v: &mut View) {
    let Some(pane) = v.id("OptAudioPane") else {
        return;
    };
    hide_empty_fillers(v, pane);
    let (Some(volume), Some(options)) =
        (find_section(v, "Volume"), find_section(v, "Audio Options"))
    else {
        return;
    };
    // One compact game-audio column, one full voice column. Voice controls
    // have a stable home and do not squeeze into whichever gap remains.
    voice_section(v, pane, options);
    v.nodes[volume].ctrl.position = [6, 7];
    v.nodes[volume].ctrl.extent = [304, 158];
    v.nodes[options].ctrl.position = [6, 171];
    v.nodes[options].ctrl.extent = [304, PANE_BOTTOM - 171];
    for section in [volume, options] {
        for child in v.node(section).children.clone() {
            let c = &mut v.nodes[child].ctrl;
            if c.class == "GuiSwatchCtrl" && c.position == [2, 2] {
                c.extent[0] = 300;
            }
        }
    }
    for (i, name) in [
        "OptAudioVolumeMaster",
        "OptAudioVolumeShell",
        "OptAudioVolumeSim",
        MUSIC_SLIDER,
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(slider) = v.id(name) {
            let old = v.node(slider).ctrl.clone();
            let label =
                v.node(volume).children.iter().copied().find(|&n| {
                    v.node(n).ctrl.class == "GuiTextCtrl" && labels(&v.node(n).ctrl, &old)
                });
            v.nodes[slider].ctrl.position = [108, 28 + i as i32 * 30];
            v.nodes[slider].ctrl.extent = [184, 24];
            if let Some(label) = label {
                v.nodes[label].ctrl.position[1] = 31 + i as i32 * 30;
            }
        }
    }
    // Background/caption choices belong with the other game-audio choices.
    for name in ["OptAudioMuteInBackground", "OptAudioCaptions"] {
        if let Some(n) = v.id(name) {
            if let Some(parent) = v.node(n).parent {
                v.nodes[parent].children.retain(|&c| c != n);
            }
            v.nodes[n].parent = Some(options);
            v.nodes[options].children.push(n);
        }
    }
    let checks: Vec<_> = v
        .node(options)
        .children
        .iter()
        .copied()
        .filter(|&n| v.node(n).ctrl.class == "GuiCheckBoxCtrl" && v.node(n).state.visible)
        .collect();
    for (i, n) in checks.into_iter().enumerate() {
        v.nodes[n].ctrl.position = [12, 27 + i as i32 * 23];
        v.nodes[n].ctrl.extent = [280, 22];
    }
}

/// The Voice section: input selection, voice activity and microphone preview.
/// It takes the lower part of `home`'s column and looks like the sections around it.
fn voice_section(v: &mut View, pane: NodeId, home: NodeId) {
    let top = 7;
    let mut home_ctrl = v.node(home).ctrl.clone();
    let (x, width) = (313, 303);
    let bar = v.node(home).children.iter().copied().find(|&k| {
        let c = &v.node(k).ctrl;
        c.class == "GuiSwatchCtrl" && c.position == [2, 2]
    });
    let title = v
        .node(home)
        .children
        .iter()
        .copied()
        .find(|&k| v.node(k).ctrl.class == "GuiTextCtrl" && v.node(k).ctrl.position[1] <= 3);
    home_ctrl.name = None;
    home_ctrl.children.clear();
    home_ctrl.position = [x, top];
    home_ctrl.extent = [width, (PANE_BOTTOM - top).max(VOICE_HEIGHT)];
    let section = v.add(pane, home_ctrl);
    for (source, text) in [(bar, None), (title, Some("Voice"))] {
        let Some(source) = source else { continue };
        let mut c = v.node(source).ctrl.clone();
        c.name = None;
        c.children.clear();
        if let Some(text) = text {
            c.text = Some(text.into());
        }
        if c.class == "GuiSwatchCtrl" {
            c.extent[0] = width - 4;
        }
        v.add(section, c);
    }
    let mut enabled = ctrl(
        "GuiCheckBoxCtrl",
        "GuiCheckBoxProfile",
        Rect::new(10, 29, 280, 22),
    );
    enabled.name = Some("OptVoiceEnabled".into());
    enabled.variable = Some("$pref::Voice::Enabled".into());
    enabled.text = Some("Enable voice chat".into());
    v.add(section, enabled);
    let menu_x = 100;
    for (row, (label, menu)) in [
        ("Input Device:", VOICE_DEVICE_MENU),
        ("Transmit:", VOICE_MODE_MENU),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 60 + row as i32 * 30;
        let mut text = ctrl(
            "GuiTextCtrl",
            "GuiTextProfile",
            Rect::new(10, y + 2, 92, 18),
        );
        text.text = Some(label.into());
        v.add(section, text);
        let mut popup = ctrl(
            "GuiPopUpMenuCtrl",
            "GuiPopUpMenuProfile",
            Rect::new(menu_x, y, (width - menu_x - 10).max(60), 22),
        );
        popup.name = Some(menu.into());
        v.add(section, popup);
    }
    let mut meter_label = ctrl("GuiTextCtrl", "GuiTextProfile", Rect::new(10, 128, 92, 18));
    meter_label.text = Some("Input Level:".into());
    v.add(section, meter_label);
    let mut meter = ctrl(
        "GuiProgressCtrl",
        "GuiProgressProfile",
        Rect::new(menu_x, 130, width - menu_x - 10, 12),
    );
    meter.name = Some(VOICE_METER.into());
    v.add(section, meter);
    let mut status = text(
        "GuiTextProfile",
        Rect::new(10, 149, width - 20, 18),
        "Microphone preview stays local",
    );
    status.name = Some("OptVoiceStatus".into());
    v.add(section, status);
    for (name, label, y, range) in [
        (VOICE_GAIN, "Mic gain:", 180, "0 4"),
        (VOICE_THRESHOLD, "Open above:", 218, "0 0.2"),
    ] {
        v.add(
            section,
            text("GuiTextProfile", Rect::new(10, y + 3, 90, 20), label),
        );
        let mut slider = ctrl(
            "GuiSliderCtrl",
            "GuiSliderProfile",
            Rect::new(100, y, width - 110, 24),
        );
        slider.name = Some(name.into());
        slider.fields.insert("range".into(), range.into());
        v.add(section, slider);
    }
    // Put incoming voice volume alongside microphone controls.
    if let Some(slider) = v.id(VOICE_SLIDER) {
        if let Some(parent) = v.node(slider).parent {
            let old = v.node(slider).ctrl.clone();
            let label =
                v.node(parent).children.iter().copied().find(|&n| {
                    v.node(n).ctrl.class == "GuiTextCtrl" && labels(&v.node(n).ctrl, &old)
                });
            if let Some(label) = label {
                v.set_visible(label, false);
            }
            v.nodes[parent].children.retain(|&n| n != slider);
        }
        v.nodes[slider].parent = Some(section);
        v.nodes[slider].ctrl.position = [100, 256];
        v.nodes[slider].ctrl.extent = [width - 110, 24];
        v.nodes[section].children.push(slider);
        v.add(
            section,
            text("GuiTextProfile", Rect::new(10, 259, 90, 20), "Hear voices:"),
        );
    }
    let mut hint = text(
        "GuiTextProfile",
        Rect::new(10, 293, width - 20, 20),
        "Push-to-talk: Controls > Voice Chat",
    );
    hint.name = Some("OptVoiceHint".into());
    v.add(section, hint);
    v.add(
        section,
        text(
            "GuiTextProfile",
            Rect::new(10, 317, width - 20, 20),
            "Voice activity: headphones recommended.",
        ),
    );
}

/// Name of the dropdown that picks which game's controls are shown, and of
/// the one that picks a context (a layer) of that game's mouse settings.
const GAME_MENU: &str = "OptGameMenu";
const LAYER_MENU: &str = "OptLayerMenu";
/// Room the game dropdown takes above the Controls list (logical pixels).
const GAME_ROWS: i32 = 26;

/// Controls added for games' control profiles: the dropdown above the list
/// and the context menu of the mouse panel.
struct GameUi {
    layer_label: NodeId,
    layer_menu: NodeId,
    /// The mouse sensitivity slider and where it sits without the menu.
    slider: Option<(NodeId, i32)>,
    /// The checkboxes of the Options panel in their authored order, and
    /// the rows they may take; those the profile hides are listed apart.
    checks: Vec<NodeId>,
    slots: Vec<i32>,
    hidden: Vec<NodeId>,
}

pub struct Options {
    view: View,
    draft: Prefs,
    initial: Prefs,
    saved_binds: BindMap,
    saved_profiles: std::collections::BTreeMap<String, BindMap>,
    /// The game selector (control profiles Add-Ons declare) and the layer
    /// of the viewed profile the mouse settings below belong to.
    game: Option<GameUi>,
    scope_layer: Option<String>,
    saved_hardware: (u8, u8),
    applied_display: DisplaySettings,
    pending_display: Option<(RequestId, DisplaySettings, bool)>,
    pending_enabled: Vec<NodeId>,
    resolutions: Vec<(u32, u32)>,
    modes: Option<DisplayModes>,
    committed: bool,
    sens_pref: String,
    /// The mouse controls: Invert Mouse and Invert Mouse in Vehicles.
    invert_node: Option<NodeId>,
    vehicle_node: Option<NodeId>,
    /// A volume slider was dragged, so its channel plays the draft value.
    previewed: bool,
    voice_previewed: bool,
    /// The microphones the Voice menu lists after Default (the saved one
    /// too when it is unplugged), and the system's list they came from.
    voice_names: Vec<String>,
    voice_listed: Vec<String>,
}

impl Options {
    pub fn new(core: &Core) -> Self {
        let current = display(&core.prefs, core.logical);
        let modes = core.display_modes.clone();
        let resolutions = resolution_list(modes.as_ref(), current.fullscreen, current.resolution);
        let mut s = Self {
            view: layout_view(core, "optionsDlg"),
            draft: core.prefs.clone(),
            initial: core.prefs.clone(),
            saved_binds: core.binds.clone(),
            saved_profiles: core.profiles.maps().clone(),
            game: None,
            scope_layer: None,
            saved_hardware: (core.settings.mouse_type, core.settings.keyboard_type),
            applied_display: current,
            pending_display: None,
            pending_enabled: Vec::new(),
            resolutions,
            modes,
            committed: false,
            sens_pref: MOUSE_SENSITIVITY.into(),
            invert_node: None,
            vehicle_node: None,
            previewed: false,
            voice_previewed: false,
            voice_names: Vec::new(),
            voice_listed: Vec::new(),
        };
        s.native_layout();
        // v20 let Options be resized, but its panes' sizing flags only push
        // their sections down; the tabs' fitted layout (native_layout) is
        // for the authored size, so this window keeps it.
        if let Some(n) = window(&s.view) {
            for field in ["resizeWidth", "resizeHeight"] {
                s.view.nodes[n].ctrl.fields.insert(field.into(), "0".into());
            }
        }
        // Duplicate authored names occur throughout Options. Preference identity
        // is the variable on each node, never the last matching widget name.
        for n in s.view.walk().collect::<Vec<_>>() {
            if let Some(var) = s.view.node(n).ctrl.variable.clone()
                && var.starts_with('$')
            {
                let on = DEFAULT_ON.iter().any(|d| d.eq_ignore_ascii_case(&var));
                s.view.set_bool(n, core.prefs.bool_or(&var, on));
            }
        }
        s.resolution_menu(current.resolution);
        for &(name, pref, _) in VOLUMES {
            s.slider(name, volume(&core.prefs, pref));
        }
        if let Some(n) = s.view.id("OptVoiceEnabled") {
            s.view
                .set_bool(n, core.prefs.bool_or("$pref::Voice::Enabled", true));
        }
        s.slider(
            VOICE_GAIN,
            core.prefs
                .f32_or("$pref::Voice::MicVolume", 1.0)
                .clamped(0.0, 4.0),
        );
        s.slider(
            VOICE_THRESHOLD,
            core.prefs
                .f32_or("$pref::Voice::Threshold", 0.02)
                .clamped(0.0, 0.2),
        );
        s.voice_menus(&core.prefs, &core.voice_devices);
        s.slider(
            "SliderControlsMouseSensitivity",
            mouse_sensitivity(&core.prefs),
        );
        s.slider(
            "slider_KeyboardTurnSpeed",
            core.prefs
                .f32_or(KEYBOARD_TURN_SPEED, 0.5)
                .clamped(0.02, 1.0),
        );
        for (name, pref, fallback) in [
            ("Opt_ChatLineTime", "$Pref::Chat::LineTime", 6500),
            ("Opt_MaxChatLines", "$Pref::Chat::MaxDisplayLines", 8),
        ] {
            if let Some(n) = s.view.id(name) {
                s.view
                    .set_text(n, core.prefs.i64_or(pref, fallback).to_string());
            }
        }
        for &(name, _, pref, min, max) in TEMP_BRICK_FIELDS {
            if let Some(n) = s.view.id(name) {
                let v = core.prefs.f32_or(pref, min).clamped(min, max);
                s.view.set_text(n, v.to_string());
            }
        }
        s.temp_brick_blockers();
        // The renderer ignores the stock default; show what it draws.
        let anisotropy = if core.prefs.is_set(ANISOTROPY) {
            core.prefs.f32_or(ANISOTROPY, 0.0)
        } else {
            DEFAULT_ANISOTROPY
        };
        s.slider(
            "SliderGraphicsAnisotropy",
            if anisotropy.is_finite() {
                anisotropy.clamped(0.0, 1.0)
            } else {
                0.0
            },
        );
        s.slider(FOV_SLIDER, default_fov(&core.prefs));
        s.slider(DISTANCE_SLIDER, visible_distance_max(&core.prefs));
        s.set_chat_size(chat_size(&core.prefs));
        s.set_shadow_quality(core.prefs.i64_or(SHADOW_QUALITY, 0));
        // A limit set in the console matches no radio: none is shown.
        let limit = debris_limit(&core.prefs) as i64;
        if let Some(quality) = PHYSICS_LIMITS.iter().position(|&l| l == limit)
            && let Some(n) = s.view.id(&format!("{PHYSICS_RADIO}{quality}"))
        {
            s.view.select_radio(n);
        }
        let fps = max_fps(&core.prefs).unwrap_or(0);
        let fps_items = MAX_FPS_CHOICES
            .iter()
            .copied()
            .chain((!MAX_FPS_CHOICES.contains(&fps)).then_some(fps))
            .map(|f| {
                let label = if f == 0 {
                    "Unlimited".into()
                } else {
                    f.to_string()
                };
                (label, i64::from(f))
            })
            .collect();
        s.menu(MAX_FPS_MENU, fps_items, i64::from(fps));
        let vision = COLOR_VISION_CHOICES
            .iter()
            .enumerate()
            .map(|(i, t)| (t.to_string(), i as i64))
            .collect();
        s.menu(
            COLOR_VISION_MENU,
            vision,
            i64::from(color_vision(&core.prefs)),
        );
        let scale = core.prefs.i64_or(crate::ui::UI_SCALE, 0).max(0);
        let scale_items = UI_SCALE_CHOICES
            .iter()
            .copied()
            .chain((!UI_SCALE_CHOICES.contains(&scale)).then_some(scale))
            .map(|p| {
                (
                    if p == 0 {
                        "Auto".into()
                    } else {
                        format!("{p}%")
                    },
                    p,
                )
            })
            .collect();
        s.menu(UI_SCALE_MENU, scale_items, scale);
        s.set_reflections(reflections(&core.prefs));
        s.set_lighting(lighting(&core.prefs));
        let scale = i64::from(render_scale(&core.prefs));
        let scale_items = RENDER_SCALE_CHOICES
            .iter()
            .copied()
            .chain((!RENDER_SCALE_CHOICES.contains(&scale)).then_some(scale))
            .map(|p| (render_scale_label(p), p))
            .collect();
        s.menu(RENDER_SCALE_MENU, scale_items, scale);
        // Every value `upscaler` can return is a choice, so no chain.
        let upscaler = upscaler(&core.prefs);
        s.menu(
            UPSCALER_MENU,
            UPSCALER_CHOICES
                .iter()
                .map(|&(label, value)| (label.to_string(), value))
                .collect(),
            upscaler,
        );
        s.menu(
            SCREENSHOT_FORMAT_MENU,
            vec![
                ("JPEG (high quality)".into(), 0),
                ("PNG (lossless)".into(), 1),
            ],
            if screenshot_format(&core.prefs) == ScreenshotFormat::Png {
                1
            } else {
                0
            },
        );
        s.refresh_quality();
        s.refresh_readouts();
        s.pane("Graphics");
        for n in s.view.walk().collect::<Vec<_>>() {
            match s.view.node(n).ctrl.variable.as_deref() {
                Some(v) if v.eq_ignore_ascii_case("$pref::Input::MouseInvert") => {
                    s.invert_node = Some(n)
                }
                Some(v) if v.eq_ignore_ascii_case(VEHICLE_MOUSE_INVERT) => s.vehicle_node = Some(n),
                _ => {}
            }
        }
        s.game_selector(core);
        s.refresh_binds(core);
        s.smart_toggle();
        s.refresh_game_ui(core);
        // v20's Display Settings predates Render Scale and Upscaler; fit its
        // rows to their text now that every menu holds its items.
        s.fit_display_menu_rows(&core.pack);
        s
    }

    /// The dropdown above the Controls list: the games whose control
    /// profiles Add-Ons declare (Blockland first). The list's header and
    /// rows move down to make room.
    fn game_selector(&mut self, core: &Core) {
        if core.profiles.tabs().len() < 2 {
            return;
        }
        let Some(list) = self.view.id("OptRemapList") else {
            return;
        };
        let Some(scroll) = self.view.node(list).parent else {
            return;
        };
        // The authored list sits in a scroll in the swatch that holds its
        // header; a bare list stands in its own container.
        let swatch = self.view.node(scroll).parent.unwrap_or(scroll);
        for k in self.view.node(swatch).children.clone() {
            let c = &mut self.view.nodes[k].ctrl;
            c.position[1] += GAME_ROWS;
            if k == scroll {
                c.extent[1] -= GAME_ROWS;
            }
        }
        let width = self.view.node(swatch).ctrl.extent[0];
        let mut menu = ctrl(
            "GuiPopUpMenuCtrl",
            "GuiPopUpMenuProfile",
            Rect::new(2, 2, width - 4, 22),
        );
        menu.name = Some(GAME_MENU.into());
        self.view.add(swatch, menu);
        let options_panel = self.invert_node.and_then(|n| self.view.node(n).parent);

        // The mouse panel's context menu, under the sensitivity slider.
        let slider = self.view.id("SliderControlsMouseSensitivity");
        let panel = slider
            .and_then(|n| self.view.node(n).parent)
            .unwrap_or(swatch);
        let mut label = ctrl("GuiTextCtrl", "GuiTextProfile", Rect::new(9, 55, 80, 18));
        label.text = Some("Mouse while:".into());
        let layer_label = self.view.add(panel, label);
        let mut menu = ctrl(
            "GuiPopUpMenuCtrl",
            "GuiPopUpMenuProfile",
            Rect::new(92, 53, 200, 22),
        );
        menu.name = Some(LAYER_MENU.into());
        let layer_menu = self.view.add(panel, menu);

        // The Options panel's rows and their authored places.
        let mut checks: Vec<(i32, NodeId)> = options_panel
            .map(|p| {
                self.view
                    .node(p)
                    .children
                    .iter()
                    .copied()
                    .filter(|&k| self.view.node(k).ctrl.class == "GuiCheckBoxCtrl")
                    .map(|k| (self.view.node(k).ctrl.position[1], k))
                    .collect()
            })
            .unwrap_or_default();
        checks.sort();
        self.game = Some(GameUi {
            layer_label,
            layer_menu,
            slider: slider.map(|n| (n, self.view.node(n).ctrl.position[1])),
            slots: checks.iter().map(|c| c.0).collect(),
            checks: checks.into_iter().map(|c| c.1).collect(),
            hidden: Vec::new(),
        });
    }
    /// Everything that follows the game and context being viewed: the
    /// dropdowns' items and the options rows the game has no use for.
    fn refresh_game_ui(&mut self, core: &Core) {
        let Some(g) = self.game.as_ref() else {
            return;
        };
        let (layer_label, layer_menu, slider) = (g.layer_label, g.layer_menu, g.slider);
        let games = core.profiles.tabs();
        let active = core.profiles.active().to_string();
        let viewed = core.profiles.viewed.clone();
        let in_game = matches!(core.conn, crate::api::ConnectionState::InGame { .. });
        let items = games
            .iter()
            .enumerate()
            .map(|(i, (id, n))| {
                let label = if in_game && *id == active {
                    format!("{n}  (in use)")
                } else {
                    n.clone()
                };
                (label, i as i64)
            })
            .collect();
        let selected = games.iter().position(|(i, _)| *i == viewed).unwrap_or(0);
        self.menu(GAME_MENU, items, selected as i64);

        // The mouse panel's context menu, when the game has layers.
        let layers: Vec<(String, String)> = core
            .profiles
            .def(&viewed)
            .map(|d| {
                d.layers
                    .iter()
                    .map(|l| (l.id.clone(), l.label().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let has_layers = !layers.is_empty();
        self.view.set_visible(layer_label, has_layers);
        self.view.set_visible(layer_menu, has_layers);
        if let Some((n, y)) = slider {
            self.view.nodes[n].ctrl.position[1] = if has_layers { y - 9 } else { y };
        }
        if has_layers {
            let mut items = vec![("On foot".to_string(), 0)];
            items.extend(
                layers
                    .iter()
                    .enumerate()
                    .map(|(i, (_, label))| (label.clone(), i as i64 + 1)),
            );
            let at = self
                .scope_layer
                .as_ref()
                .and_then(|l| layers.iter().position(|(id, _)| id == l))
                .map_or(0, |i| i as i64 + 1);
            self.menu(LAYER_MENU, items, at);
        }
        self.reflow_options(core);
        // Moved and resized controls take their places.
        self.view.relayout();
    }
    /// Hide the Options rows the viewed game has no use for (brick options
    /// where there is no building, the Jump/Jet Combo where nobody jets) and
    /// close the rest up into the rows left.
    fn reflow_options(&mut self, core: &Core) {
        let Some(g) = self.game.as_mut() else {
            return;
        };
        let hides = core.profiles.hides(&core.profiles.viewed);
        let (checks, slots) = (g.checks.clone(), g.slots.clone());
        let mut mine = std::mem::take(&mut g.hidden);
        for &n in &checks {
            let text = self.view.text_of(n);
            let off = match text.trim() {
                "Use Jump/Jet Combo" => hides.jet,
                "Reverse Brick Scrolling" | "Queue Brick Buying" | "Use Super Shift Toggle" => {
                    hides.building
                }
                _ => {
                    self.view.node(n).ctrl.name.as_deref() == Some("Opt_SSSmartToggle")
                        && hides.building
                }
            };
            if off {
                self.view.set_visible(n, false);
                if !mine.contains(&n) {
                    mine.push(n);
                }
            } else if let Some(i) = mine.iter().position(|&m| m == n) {
                mine.remove(i);
                self.view.set_visible(n, true);
            }
        }
        // Super Shift's own choice decides its Smart Toggle again.
        if !hides.building {
            self.smart_toggle();
        }
        let shown: Vec<NodeId> = checks
            .iter()
            .copied()
            .filter(|&n| self.view.node(n).state.visible)
            .collect();
        for (n, y) in shown.into_iter().zip(slots) {
            self.view.nodes[n].ctrl.position[1] = y;
        }
        if let Some(g) = self.game.as_mut() {
            g.hidden = mine;
        }
    }
    /// The preference each mouse control writes for the scope being viewed:
    /// sensitivity, Invert Mouse, Invert Mouse in Vehicles.
    fn mouse_prefs(&self, core: &Core) -> [String; 3] {
        let p = &core.profiles.viewed;
        if p == DEFAULT_PROFILE {
            return [
                MOUSE_SENSITIVITY.into(),
                "$pref::Input::MouseInvert".into(),
                VEHICLE_MOUSE_INVERT.into(),
            ];
        }
        match &self.scope_layer {
            None => [
                profiles::sensitivity_pref(p),
                profiles::invert_pref(p),
                profiles::vehicle_invert_pref(p),
            ],
            Some(l) => [
                profiles::pref_key(p, Some(l), "MouseSensitivity"),
                String::new(),
                profiles::pref_key(p, Some(l), "MouseInvert"),
            ],
        }
    }
    /// A game was picked in the dropdown (an index into the games).
    fn pick_game(&mut self, core: &mut Core, index: usize) {
        if let Some((id, _)) = core.profiles.tabs().get(index).cloned() {
            self.show_scope(core, &id, None);
        }
    }
    /// A context was picked in the mouse panel: 0 is on foot, then the
    /// viewed game's layers in order.
    fn pick_layer(&mut self, core: &mut Core, index: usize) {
        let viewed = core.profiles.viewed.clone();
        let layer = index
            .checked_sub(1)
            .and_then(|i| core.profiles.def(&viewed)?.layers.get(i))
            .map(|l| l.id.clone());
        self.show_scope(core, &viewed, layer);
    }
    /// Show another game or layer: the controls list, the mouse
    /// settings and each setting's preference follow it. What was set so
    /// far is kept in the draft under the scope being left.
    fn show_scope(&mut self, core: &mut Core, profile: &str, layer: Option<String>) {
        if profile == core.profiles.viewed && layer == self.scope_layer {
            return;
        }
        self.collect_mouse(core);
        let switched = profile != core.profiles.viewed;
        core.profiles.viewed = profile.to_string();
        self.scope_layer = if switched { None } else { layer };
        let prefs = self.mouse_prefs(core);
        self.sens_pref = prefs[0].clone();
        let def = core.profiles.def(profile).cloned();
        let draft = &self.draft;
        let (g_sens, g_inv, g_veh) = (
            mouse_sensitivity(draft),
            draft.bool_or("$pref::Input::MouseInvert", false),
            draft.bool_or(VEHICLE_MOUSE_INVERT, true),
        );
        let layer_def = self
            .scope_layer
            .as_ref()
            .and_then(|l| def.as_ref()?.layers.iter().find(|d| &d.id == l).cloned());
        let sens = draft
            .get(&prefs[0])
            .and_then(|v| v.trim().parse::<f32>().ok())
            .or(layer_def.as_ref().and_then(|l| l.mouse_sensitivity))
            .or(def.as_ref().and_then(|d| d.mouse_sensitivity))
            .unwrap_or(g_sens);
        let on_foot = draft
            .get(&prefs[1])
            .map(|_| draft.bool_or(&prefs[1], false))
            .or(def.as_ref().and_then(|d| d.invert_mouse))
            .unwrap_or(g_inv);
        let vehicle = draft
            .get(&prefs[2])
            .map(|_| draft.bool_or(&prefs[2], false))
            .or(layer_def.as_ref().and_then(|l| l.invert_mouse))
            .or(def.as_ref().and_then(|d| d.vehicle_invert_mouse))
            .unwrap_or(g_veh);
        self.slider("SliderControlsMouseSensitivity", sens);
        for (node, var, on) in [
            (self.invert_node, prefs[1].clone(), on_foot),
            (self.vehicle_node, prefs[2].clone(), vehicle),
        ] {
            if let Some(n) = node {
                if var.is_empty() {
                    // A layer holds only vehicle settings.
                    self.view.set_visible(n, false);
                } else {
                    self.view.set_visible(n, true);
                    self.view.nodes[n].ctrl.variable = Some(var);
                    self.view.set_bool(n, on);
                }
            }
        }
        self.refresh_game_ui(core);
        self.refresh_binds(core);
    }
    /// Keep the mouse controls' values in the draft under the scope shown.
    fn collect_mouse(&mut self, core: &Core) {
        let prefs = self.mouse_prefs(core);
        if let Some(n) = self.view.id("SliderControlsMouseSensitivity") {
            let v = self.view.num(n);
            if v.is_finite() {
                self.draft.set(
                    &prefs[0],
                    v.clamped(MOUSE_SENSITIVITY_RANGE.0, MOUSE_SENSITIVITY_RANGE.1)
                        .to_string(),
                );
            }
        }
        for (node, var) in [
            (self.invert_node, &prefs[1]),
            (self.vehicle_node, &prefs[2]),
        ] {
            if let Some(n) = node
                && !var.is_empty()
            {
                self.draft.set_bool(var, self.view.bool_value(n));
            }
        }
    }

    /// Hide the Torque-only settings and close up the authored layout
    /// around the ones that remain.
    fn native_layout(&mut self) {
        let v = &mut self.view;
        for n in v.walk().collect::<Vec<_>>() {
            let c = &v.node(n).ctrl;
            let hide = (is_value(v, n) && !supported(v, n))
                || c.name.as_deref().is_some_and(|n| n.ends_with("Blocker"))
                || c.name.as_deref() == Some("OptNetworkPane")
                || c.command.as_deref() == Some("optionsDlg.setPane(Network);")
                // The Advanced pane's Apply only applied Torque renderer state.
                || (c.class == "GuiBitmapButtonCtrl"
                    && c.command.as_deref() == Some("optionsDlg.applyGraphics();"));
            if hide {
                v.set_visible(n, false);
            }
        }
        // The authored Apply control is a flat GuiButtonCtrl and stands out
        // beside the stock bitmap Done button. Keep its command and location,
        // while using the same native button artwork as the rest of the UI.
        if let Some(n) = v.by_command("optionsDlg.applyGraphics();") {
            let old = v.node(n).ctrl.clone();
            let mut apply = button(
                "BlockButtonProfile",
                Rect::new(
                    old.position[0],
                    old.position[1] + (old.extent[1] - 30).max(0) / 2,
                    old.extent[0],
                    30,
                ),
                "base/client/ui/button1",
                "Apply",
                old.command
                    .as_deref()
                    .unwrap_or("optionsDlg.applyGraphics();"),
            );
            apply.name = old.name;
            v.nodes[n].ctrl = apply;
        }
        // The patched v20 FOV row (`SliderFOV`), in Advanced Graphics
        // Options below Anisotropy; close_rows moves it up with the rest.
        let aniso = v.id("SliderGraphicsAnisotropy");
        let section = aniso.and_then(|k| v.walk().find(|&n| v.node(n).children.contains(&k)));
        if let (Some(aniso), Some(section)) = (aniso, section) {
            let mut label = ctrl("GuiTextCtrl", "GuiTextProfile", Rect::new(235, 141, 25, 18));
            label.text = Some("FOV:".into());
            v.add(section, label);
            let mut slider = v.node(aniso).ctrl.clone();
            slider.name = Some(FOV_SLIDER.into());
            slider.position = [265, 141];
            slider
                .fields
                .insert("range".into(), format!("{} {}", FOV_RANGE.0, FOV_RANGE.1));
            slider.fields.insert("ticks".into(), "40".into());
            slider.fields.insert("snap".into(), "0".into());
            v.add(section, slider);
        }
        // "Hide end of round reports" and "Check for new versions" have no
        // v20 control; they end Gui Options.
        if let Some(section) = find_section(v, "Gui Options") {
            let checks: Vec<NodeId> = v
                .node(section)
                .children
                .iter()
                .copied()
                .filter(|&k| v.node(k).state.visible && v.node(k).ctrl.class == "GuiCheckBoxCtrl")
                .collect();
            let last = checks
                .iter()
                .copied()
                .max_by_key(|&k| v.node(k).ctrl.position[1]);
            let bottom = v
                .node(section)
                .children
                .iter()
                .map(|&k| v.node(k).ctrl.position[1] + v.node(k).ctrl.extent[1])
                .max();
            if let (Some(last), Some(mut bottom)) = (last, bottom) {
                // Slayer's client preference "Disable End of Round Report"
                // before it: score reports a game opens stay closed.
                for (name, variable, text) in [
                    (
                        "OptHideReportsToggle",
                        HIDE_REPORTS,
                        "Hide end of round reports",
                    ),
                    (
                        "OptWelcomeAlwaysToggle",
                        WELCOME_ALWAYS,
                        "Show Add-On welcome pages every time",
                    ),
                    (
                        "OptCheckForUpdatesToggle",
                        CHECK_FOR_UPDATES,
                        "Check for new versions",
                    ),
                ] {
                    let mut c = v.node(last).ctrl.clone();
                    c.name = Some(name.into());
                    c.variable = Some(variable.into());
                    c.text = Some(text.into());
                    c.command = None;
                    c.position[1] = bottom + 2;
                    c.extent[0] = c.extent[0].max(170);
                    let grow = c.extent[1] + 2;
                    bottom += grow;
                    v.add(section, c);
                    v.nodes[section].ctrl.extent[1] += grow;
                }
            }
        }
        // Local capture settings belong beside the other GUI preferences,
        // in Advanced's existing scroll page. Reuse the native popup styling.
        if let Some(section) = find_section(v, "Gui Options") {
            let y = v
                .node(section)
                .children
                .iter()
                .filter(|&&n| v.node(n).state.visible)
                .map(|&n| v.node(n).ctrl.position[1] + v.node(n).ctrl.extent[1])
                .max()
                .unwrap_or(24)
                + 6;
            let x = 10;
            let mut label = ctrl("GuiTextCtrl", "GuiTextProfile", Rect::new(x, y, 100, 22));
            label.text = Some("Screenshots:".into());
            let mut menu = v
                .id("OptGraphicsResolutionMenu")
                .map(|n| v.node(n).ctrl.clone())
                .unwrap_or_else(|| {
                    ctrl(
                        "GuiPopUpMenuCtrl",
                        "GuiPopUpMenuProfile",
                        Rect::new(0, 0, 200, 22),
                    )
                });
            menu.name = Some(SCREENSHOT_FORMAT_MENU.into());
            menu.position = [x + 110, y];
            menu.extent = [200, 22];
            menu.command = None;
            menu.variable = None;
            menu.children.clear();
            v.add(section, label);
            v.add(section, menu);
        }
        // The steering toggles move before the section pruning below, so
        // the Advanced section they leave behind retires with them.
        steering_rows(v);
        let sections: Vec<NodeId> = v.walk().filter(|&n| is_section(v, n)).collect();
        for &n in &sections {
            if !shows_values(v, n) {
                v.set_visible(n, false);
            }
        }
        // Slider labels, paired while the authored rows still line up.
        let slider_labels: Vec<(NodeId, NodeId)> = v
            .walk()
            .filter(|&n| v.node(n).state.visible && v.node(n).ctrl.class == "GuiSliderCtrl")
            .filter_map(|slider| {
                let parent = v.node(slider).parent?;
                let label = v.node(parent).children.iter().copied().find(|&k| {
                    v.node(k).ctrl.class == "GuiTextCtrl"
                        && labels(&v.node(k).ctrl, &v.node(slider).ctrl)
                })?;
                Some((label, slider))
            })
            .collect();
        let mut bottoms = HashMap::new();
        for &n in &sections {
            if v.node(n).state.visible {
                bottoms.insert(n, close_rows(v, n));
            }
        }
        // Closing rows moves a label and its slider by different amounts
        // when they sit on different authored rows; keep them level.
        for (label, slider) in slider_labels {
            v.nodes[label].ctrl.position[1] = v.node(slider).ctrl.position[1];
        }
        widen_resolution_menu(v);
        // Anti-aliasing and brick shadows have no v20 control; they join
        // Display Settings.
        let vsync = v.walk().find(|&n| {
            v.node(n)
                .ctrl
                .variable
                .as_deref()
                .is_some_and(|var| var.eq_ignore_ascii_case(NO_VSYNC))
        });
        let parent = vsync.and_then(|k| v.walk().find(|&n| v.node(n).children.contains(&k)));
        if let (Some(vsync), Some(parent)) = (vsync, parent) {
            let mut c = v.node(vsync).ctrl.clone();
            let menu = v
                .id("OptGraphicsResolutionMenu")
                .map(|m| v.node(m).ctrl.clone());
            // Two columns of effect toggles under the Resolution row and
            // the Apply button: shadows on the left, shading on the right.
            let apply_bottom = v
                .node(parent)
                .children
                .iter()
                .map(|&k| &v.node(k).ctrl)
                .find(|k| k.class == "GuiBitmapButtonCtrl" && k.text.as_deref() == Some("Apply"))
                .map(|k| k.position[1] + k.extent[1]);
            let top = apply_bottom.unwrap_or_else(|| {
                menu.as_ref()
                    .map_or(85, |m| m.position[1] + m.extent[1] + TOGGLE_GAP)
            }) + TOGGLE_GAP;
            let width = find_section(v, "Display Settings")
                .map_or(v.node(parent).ctrl.extent[0], |n| v.node(n).ctrl.extent[0]);
            let column = (width - 2 * TOGGLE_MARGIN) / 2;
            c.extent = [column, 23];
            c.command = None;
            let mut below = top;
            for (i, (name, var, text)) in [
                (
                    "OptGraphicsAntiAliasingToggle",
                    ANTI_ALIASING,
                    "Anti-Aliasing",
                ),
                ("OptGraphicsSoftShadingToggle", SOFT_SHADING, "Soft Shading"),
                (
                    "OptGraphicsBrickShadowsToggle",
                    BRICK_SHADOWS,
                    "Brick Shadows",
                ),
                (
                    "OptGraphicsAmbientOcclusionToggle",
                    AMBIENT_OCCLUSION,
                    "Ambient Occlusion",
                ),
                (
                    "OptGraphicsPcssSunShadowsToggle",
                    PCSS_SUN_SHADOWS,
                    "Soft Sun Shadows",
                ),
                ("OptGraphicsBloomToggle", BLOOM, "Bloom"),
            ]
            .into_iter()
            .enumerate()
            {
                let (col, row) = (i as i32 % 2, i as i32 / 2);
                c.name = Some(name.into());
                c.variable = Some(var.into());
                c.text = Some(text.into());
                c.position = [TOGGLE_MARGIN + col * column, top + row * (c.extent[1] - 3)];
                // Four pixels to the first menu row: enough breathing room
                // for all eight rows to stay above Done.
                below = c.position[1] + c.extent[1] + 4;
                v.add(parent, c.clone());
            }
            // Quality presets and the frame-rate cap follow as menu rows
            // shaped like Resolution.
            if let Some(menu) = menu {
                let label = v
                    .node(parent)
                    .children
                    .iter()
                    .map(|&k| v.node(k).ctrl.clone())
                    .find(|k| k.class == "GuiTextCtrl" && labels(k, &menu));
                let mut y = below;
                for (name, text) in [
                    (QUALITY_MENU, "Quality:"),
                    (LIGHTING_MENU, "Lighting:"),
                    (REFLECTIONS_MENU, "Reflections:"),
                    (RENDER_SCALE_MENU, "Render Scale:"),
                    (UPSCALER_MENU, "Upscaler:"),
                    (MAX_FPS_MENU, "Max FPS:"),
                    (UI_SCALE_MENU, "UI Size:"),
                    (COLOR_VISION_MENU, "Colors:"),
                ] {
                    let mut m = menu.clone();
                    m.name = Some(name.into());
                    m.position[1] = y;
                    m.extent[0] = m.extent[0].max(84);
                    m.command = None;
                    m.variable = None;
                    let mut l = label.clone().unwrap_or_else(|| {
                        ctrl(
                            "GuiTextCtrl",
                            "GuiTextProfile",
                            Rect::new(menu.position[0] - 60, 0, 56, 18),
                        )
                    });
                    l.name = None;
                    l.text = Some(text.into());
                    l.position[1] = y + (menu.extent[1] - l.extent[1]) / 2;
                    // Labels and values are sized to their text by
                    // fit_display_menu_rows once the menus hold their items.
                    v.add(parent, l);
                    v.add(parent, m);
                    // Keep all eight menu rows above Done, including the
                    // shading toggles. One pixel separates the popups.
                    y += menu.extent[1] + 1;
                }
            }
        }
        // Audio: Volume takes the driver section's place.
        if let Some(n) = find_section(v, "Volume") {
            v.nodes[n].ctrl.position[1] = 7;
            v.nodes[n].ctrl.extent[1] = 301;
        }
        audio_rows(v);
        input_rows(v);
        // Advanced: stack the remaining sections of the scrolled page.
        let page = v.walk().find(|&n| {
            v.node(n)
                .children
                .iter()
                .any(|&k| is_section(v, k) && section_title(v, k) == "Gui Options")
        });
        if let Some(page) = page {
            let mut kids = v.node(page).children.clone();
            kids.sort_by_key(|&k| v.node(k).ctrl.position[1]);
            let mut y = 0;
            for k in kids {
                if !v.node(k).state.visible {
                    continue;
                }
                let bottom = bottoms.get(&k).copied().unwrap_or(v.node(k).ctrl.extent[1]);
                let c = &mut v.nodes[k].ctrl;
                c.position[1] = y;
                c.extent[1] = bottom + 6;
                y += c.extent[1] + 3;
            }
            v.nodes[page].ctrl.extent[1] = y;
        }
        graphics_pane(v);
        audio_pane(v);
        // Tabs close ranks without Network.
        let mut tabs: Vec<NodeId> = v
            .walk()
            .filter(|&n| {
                v.node(n).state.visible
                    && v.node(n)
                        .ctrl
                        .command
                        .as_deref()
                        .is_some_and(|c| c.starts_with("optionsDlg.setPane("))
            })
            .collect();
        tabs.sort_by_key(|&n| v.node(n).ctrl.position[0]);
        for (i, n) in tabs.into_iter().enumerate() {
            v.nodes[n].ctrl.position[0] = 12 + 90 * i as i32;
        }
        // Sliders give up room on their right for their value.
        for &name in READOUTS {
            let Some(n) = v.id(name) else { continue };
            let Some(parent) = v.node(n).parent else {
                continue;
            };
            let c = &mut v.nodes[n].ctrl;
            c.extent[0] = (c.extent[0] - 44).max(40);
            let r = Rect::new(
                c.position[0] + c.extent[0] + 4,
                c.position[1],
                40,
                c.extent[1],
            );
            let mut t = ctrl("GuiTextCtrl", "GuiTextProfile", r);
            t.name = Some(format!("{name}Value"));
            v.add(parent, t);
        }
    }
    fn menu(&mut self, name: &str, items: Vec<(String, i64)>, selected: i64) {
        if let Some(n) = self.view.id(name) {
            self.view.state(n).items = items;
            self.view.select(n, Some(selected));
        }
    }
    /// v20 authored Display Settings before Render Scale and Upscaler
    /// existed, so its value column is only as wide as "1920 x 1080" and
    /// clips their longer entries ("Performance" runs past it). Once every
    /// menu holds its items - the end of `new` - size the eight rows to the
    /// widest entry they can show: the popup keeps four pixels left of text
    /// and sixteen for its arrow. Each label gets room for its own text,
    /// right-aligned a hair short of that column.
    fn fit_display_menu_rows(&mut self, pack: &Pack) {
        const ROWS: [&str; 8] = [
            QUALITY_MENU,
            LIGHTING_MENU,
            REFLECTIONS_MENU,
            RENDER_SCALE_MENU,
            UPSCALER_MENU,
            MAX_FPS_MENU,
            UI_SCALE_MENU,
            COLOR_VISION_MENU,
        ];
        let menus: Vec<NodeId> = ROWS.iter().filter_map(|name| self.view.id(name)).collect();
        if menus.len() != ROWS.len() || !menus.iter().all(|&m| self.view.is_shown(m)) {
            return;
        }
        // The widest entry any row can show, in that row's own profile font.
        let mut widest = 0i32;
        for &m in &menus {
            let style = self.view.node(m).ctrl.style.clone();
            for (text, _) in self.view.state(m).items.iter() {
                widest = widest.max(crate::view::View::profile_text_width(pack, &style, text));
            }
        }
        if widest <= 0 {
            return; // no profile fonts to measure against
        }
        let column = (widest + 20).max(84);
        for &m in &menus {
            let Some(parent) = self.view.node(m).parent else { continue };
            let cap =
                self.view.node(parent).ctrl.extent[0] - 6 - self.view.node(m).ctrl.position[0];
            let current = self.view.nodes[m].ctrl.extent[0];
            self.view.nodes[m].ctrl.extent[0] = column.max(current).min(cap);
        }
        for &m in &menus {
            let Some(parent) = self.view.node(m).parent else { continue };
            let menu_x = self.view.node(m).ctrl.position[0];
            let Some(&l) = self
                .view
                .node(parent)
                .children
                .iter()
                .find(|&&k| {
                    self.view.node(k).ctrl.class == "GuiTextCtrl"
                        && labels(&self.view.node(k).ctrl, &self.view.node(m).ctrl)
                })
            else {
                continue;
            };
            let text = self.view.text_of(l);
            let style = self.view.node(l).ctrl.style.clone();
            let w = crate::view::View::profile_text_width(pack, &style, &text);
            if w <= 0 {
                continue;
            }
            let need = (w + 2).max(self.view.nodes[l].ctrl.extent[0]);
            let x = self.view.nodes[l].ctrl.position[0];
            self.view.nodes[l].ctrl.extent[0] = need;
            // Right-align the label a hair short of the value column, but
            // never past the section's left edge: test packs author the
            // menu close to that edge and leave no room for wide labels.
            let target = (menu_x - need - 2).max(0);
            self.view.nodes[l].ctrl.position[0] = x.min(target);
        }
    }
    /// Fill the Voice menus: the microphones (Default first, then the
    /// system's list, then the saved one when it is not plugged in) and the
    /// Voice Activity modes. A refreshed list keeps what the player picked.
    fn voice_menus(&mut self, prefs: &Prefs, devices: &[String]) {
        let wanted = self
            .selected_voice_device()
            .unwrap_or_else(|| voice_device(prefs).unwrap_or_default());
        let mut names = devices.to_vec();
        if !wanted.is_empty() && !names.contains(&wanted) {
            names.push(wanted.clone());
        }
        let mut items = vec![("Default".to_string(), 0)];
        for (i, name) in names.iter().enumerate() {
            let label = if devices.contains(name) {
                name.clone()
            } else {
                format!("{name} (not connected)")
            };
            items.push((label, i as i64 + 1));
        }
        let selected = names
            .iter()
            .position(|n| *n == wanted)
            .map_or(0, |i| i as i64 + 1);
        self.voice_names = names;
        self.voice_listed = devices.to_vec();
        self.menu(VOICE_DEVICE_MENU, items, selected);
        let mode = self
            .view
            .id(VOICE_MODE_MENU)
            .and_then(|n| self.view.selected(n))
            .and_then(|i| usize::try_from(i).ok())
            .unwrap_or_else(|| {
                VOICE_MODES
                    .iter()
                    .position(|(_, m)| *m == voice_mode(prefs))
                    .unwrap_or(0)
            });
        let items = VOICE_MODES
            .iter()
            .enumerate()
            .map(|(i, (name, _))| ((*name).to_string(), i as i64))
            .collect();
        self.menu(VOICE_MODE_MENU, items, mode as i64);
    }
    /// The microphone the Voice menu shows: empty for Default, None before
    /// the menu has items.
    fn selected_voice_device(&self) -> Option<String> {
        let n = self.view.id(VOICE_DEVICE_MENU)?;
        let i = usize::try_from(self.view.selected(n)?).ok()?;
        match i {
            0 => Some(String::new()),
            _ => self.voice_names.get(i - 1).cloned(),
        }
    }
    /// Fill the resolution menu, selecting `want` or else the largest size.
    fn resolution_menu(&mut self, want: (u32, u32)) {
        let items = self
            .resolutions
            .iter()
            .enumerate()
            .map(|(i, (w, h))| (format!("{w} x {h}"), i as i64))
            .collect();
        let selected = self
            .resolutions
            .iter()
            .position(|r| *r == want)
            .unwrap_or(self.resolutions.len().saturating_sub(1));
        self.menu("OptGraphicsResolutionMenu", items, selected as i64);
    }
    fn slider(&mut self, name: &str, value: f32) {
        if let Some(n) = self.view.id(name) {
            self.view.set_num(n, value);
        }
    }
    fn refresh_readouts(&mut self) {
        for &name in READOUTS {
            if let (Some(n), Some(t)) = (self.view.id(name), self.view.id(&format!("{name}Value")))
            {
                self.view.state(t).text = Some(readout(name, self.view.num(n)));
            }
        }
    }
    /// Checkboxes bound to `var` (authored names repeat; variables identify).
    fn checkboxes(&self, var: &str) -> Vec<NodeId> {
        self.view
            .walk()
            .filter(|&n| {
                let c = &self.view.node(n).ctrl;
                c.class == "GuiCheckBoxCtrl"
                    && c.variable
                        .as_deref()
                        .is_some_and(|v| v.eq_ignore_ascii_case(var))
            })
            .collect()
    }
    fn check(&mut self, var: &str, on: bool) {
        for n in self.checkboxes(var) {
            self.view.set_bool(n, on);
        }
        self.draft.set_bool(var, on);
    }
    /// The preset the dialog's current values match, else Custom.
    fn quality(&self) -> i64 {
        let on = |var: &str| {
            self.checkboxes(var).first().map_or_else(
                || self.draft.bool_or(var, false),
                |&n| self.view.bool_value(n),
            )
        };
        let anisotropy = self
            .view
            .id("SliderGraphicsAnisotropy")
            .map_or(DEFAULT_ANISOTROPY, |n| self.view.num(n));
        let shadows = self.draft.i64_or(SHADOW_QUALITY, 0).clamp(0, 4);
        let mirrors = self
            .view
            .id(REFLECTIONS_MENU)
            .and_then(|n| self.view.selected(n))
            .unwrap_or_else(|| reflections(&self.draft));
        let mode = self
            .view
            .id(LIGHTING_MENU)
            .and_then(|n| self.view.selected(n))
            .unwrap_or_else(|| lighting(&self.draft));
        PRESETS
            .iter()
            .position(|p| {
                p.shadows == shadows
                    && p.reflections == mirrors
                    && p.lighting == mode
                    && p.anti_aliasing == on(ANTI_ALIASING)
                    && p.brick_shadows == on(BRICK_SHADOWS)
                    && p.soft_sun_shadows == on(PCSS_SUN_SHADOWS)
                    && p.precipitation == on(PRECIPITATION)
                    && (p.anisotropy - anisotropy).abs() < 0.02
            })
            .map_or(CUSTOM_QUALITY, |i| i as i64)
    }
    fn refresh_quality(&mut self) {
        let mut items: Vec<(String, i64)> = PRESETS
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.to_string(), i as i64))
            .collect();
        let quality = self.quality();
        // Custom is a state, not a choice: listed only while it applies.
        if quality == CUSTOM_QUALITY {
            items.push(("Custom".into(), CUSTOM_QUALITY));
        }
        self.menu(QUALITY_MENU, items, quality);
    }
    fn apply_preset(&mut self, index: usize) {
        let Some(p) = PRESETS.get(index) else {
            return;
        };
        self.set_shadow_quality(p.shadows);
        self.check(ANTI_ALIASING, p.anti_aliasing);
        self.check(BRICK_SHADOWS, p.brick_shadows);
        self.check(PCSS_SUN_SHADOWS, p.soft_sun_shadows);
        self.check(PRECIPITATION, p.precipitation);
        self.set_reflections(p.reflections);
        self.set_lighting(p.lighting);
        self.slider("SliderGraphicsAnisotropy", p.anisotropy);
        self.refresh_readouts();
    }
    fn set_lighting(&mut self, mode: i64) {
        let items = LIGHTING_CHOICES
            .iter()
            .map(|&(t, mode)| (t.to_string(), mode))
            .collect();
        self.menu(LIGHTING_MENU, items, mode);
    }
    fn set_reflections(&mut self, level: i64) {
        let items = REFLECTIONS_CHOICES
            .iter()
            .enumerate()
            .map(|(i, t)| (t.to_string(), i as i64))
            .collect();
        self.menu(REFLECTIONS_MENU, items, level.clamp(0, 3));
    }
    /// `optionsDlg::setShadowQuality`: 0 = Best through 4 = Minimum.
    fn set_shadow_quality(&mut self, quality: i64) {
        let quality = quality.clamp(0, 4);
        self.draft.set(SHADOW_QUALITY, quality.to_string());
        if let Some(n) = self.view.id(&format!("{SHADOW_RADIO}{quality}")) {
            self.view.select_radio(n);
        }
    }
    /// `optionsDlg::setPhysicsQuality`: 0 = Best through 4 = Off, and its
    /// debris limit.
    fn set_physics_quality(&mut self, quality: i64) {
        let quality = quality.clamp(0, 4);
        self.draft.set(PHYSICS_QUALITY, quality.to_string());
        self.draft
            .set(MAX_BRICKS, PHYSICS_LIMITS[quality as usize].to_string());
        if let Some(n) = self.view.id(&format!("{PHYSICS_RADIO}{quality}")) {
            self.view.select_radio(n);
        }
    }
    fn set_chat_size(&mut self, size: i64) {
        self.draft.set(CHAT_SIZE, size.to_string());
        if let Some(n) = self.view.id(&format!("{CHAT_SIZE_RADIO}{size}")) {
            self.view.select_radio(n);
        }
        if let Some(n) = self.view.id("ExampleChat") {
            self.view.nodes[n].ctrl.style = format!("HUDChatTextEditSize{size}Profile");
        }
    }
    /// The pane (`Graphics`, `Audio`...) whose page holds section `title`.
    fn pane_of_section(&self, title: &str) -> Option<String> {
        let v = &self.view;
        let mut n = find_section(v, title)?;
        loop {
            let name = v.node(n).ctrl.name.as_deref().unwrap_or_default();
            if let Some(pane) = name
                .strip_prefix("Opt")
                .and_then(|p| p.strip_suffix("Pane"))
            {
                return Some(pane.to_owned());
            }
            n = v.node(n).parent?;
        }
    }
    fn pane(&mut self, name: &str) {
        for p in ["Graphics", "Audio", "Controls", "AdvGraphics"] {
            if let Some(n) = self.view.id(&format!("Opt{p}Pane")) {
                self.view.set_visible(n, p == name);
            }
        }
        self.view.close_popup();
        self.view.focus = None;
    }
    fn audio_pane_visible(&self) -> bool {
        self.view
            .id("OptAudioPane")
            .is_some_and(|n| self.view.node(n).state.visible)
    }
    /// `OptionsDlg::UpdateTempBrickBlockers`: a colour taken from the paint
    /// can greys its red, green and blue fields out.
    fn temp_brick_blockers(&mut self) {
        for (blocker, pref) in [
            ("Opt_TempBrickOutsideColorBlocker", TEMP_BRICK_OUTSIDE_PAINT),
            ("Opt_TempBrickInsideColorBlocker", TEMP_BRICK_INSIDE_PAINT),
        ] {
            if let Some(n) = self.view.id(blocker) {
                let on = self.draft.bool_or(pref, false);
                self.view.set_visible(n, on);
            }
        }
    }
    fn smart_toggle(&mut self) {
        if let Some(n) = self.view.id("Opt_SSSmartToggle") {
            self.view.set_visible(
                n,
                self.draft
                    .bool_or("$pref::Input::UseSuperShiftToggle", true),
            );
        }
    }
    fn refresh_binds(&mut self, core: &Core) {
        if let Some(n) = self.view.id("OptRemapList") {
            let mut rows = Vec::new();
            let mut flagged = Vec::new();
            let binds = core.edit_binds();
            let entries = core.edit_remap();
            // Past the first `own` rows of a game's list are Blockland's
            // actions, which the game inherits unless it binds the input.
            let own = core.profiles.viewed_own_count();
            for (i, r) in entries.iter().enumerate() {
                if let Some(division) = &r.division {
                    rows.push((format!("   {division}"), -(i as i64) - 1));
                }
                let key = match own {
                    Some(n) if i < n => {
                        let d = binds.display(&r.command);
                        if d.is_empty() {
                            flagged.push(i as i64);
                        }
                        d
                    }
                    Some(_) if binds.binding_of(&r.command).is_none() => {
                        let taken = core
                            .binds
                            .binding_of(&r.command)
                            .and_then(|input| binds.command_for(&input))
                            .and_then(|other| {
                                entries
                                    .iter()
                                    .find(|e| e.command.eq_ignore_ascii_case(other))
                            });
                        match taken {
                            Some(other) => {
                                flagged.push(i as i64);
                                format!("Taken: {}", other.name)
                            }
                            None => core.binds.display(&r.command),
                        }
                    }
                    _ => binds.display(&r.command),
                };
                rows.push((format!("{}\t{}", r.name, key), i as i64));
            }
            if self.view.node(n).state.items != rows {
                self.view.state(n).items = rows;
            }
            // An action with no key, or whose key another action took,
            // draws red where the player scrolls past it.
            if self.view.node(n).state.flagged != flagged {
                self.view.state(n).flagged = flagged;
            }
        }
    }
    fn collect(&mut self) -> Result<(), String> {
        for n in self.view.walk().collect::<Vec<_>>() {
            let c = &self.view.node(n).ctrl;
            if self.view.node(n).state.visible
                && c.class == "GuiCheckBoxCtrl"
                && let Some(var) = c.variable.clone()
            {
                self.draft.set_bool(&var, self.view.bool_value(n));
            }
        }
        let sens_pref = self.sens_pref.clone();
        for (name, pref, lo, hi) in [
            (
                "SliderControlsMouseSensitivity",
                sens_pref.as_str(),
                MOUSE_SENSITIVITY_RANGE.0,
                MOUSE_SENSITIVITY_RANGE.1,
            ),
            ("slider_KeyboardTurnSpeed", KEYBOARD_TURN_SPEED, 0.02, 1.0),
            ("SliderGraphicsAnisotropy", ANISOTROPY, 0.0, 1.0),
            (
                DISTANCE_SLIDER,
                VISIBLE_DISTANCE_MAX,
                VISIBLE_DISTANCE_RANGE.0,
                VISIBLE_DISTANCE_RANGE.1,
            ),
        ] {
            if let Some(n) = self.view.id(name) {
                let v = self.view.num(n);
                if !v.is_finite() {
                    return Err("Sliders must hold finite numbers.".into());
                }
                self.draft.set(pref, v.clamped(lo, hi).to_string());
            }
        }
        if let Some(n) = self.view.id(FOV_SLIDER) {
            let v = self.view.num(n);
            if !v.is_finite() {
                return Err("Sliders must hold finite numbers.".into());
            }
            let fov = v.round().clamped(FOV_RANGE.0, FOV_RANGE.1);
            self.draft.set(DEFAULT_FOV, fov.to_string());
            self.view.set_num(n, fov);
        }
        if let Some(value) = self
            .view
            .id(SCREENSHOT_FORMAT_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft
                .set(SCREENSHOT_FORMAT, if value == 1 { "png" } else { "jpg" });
        }
        if let Some(fps) = self
            .view
            .id(MAX_FPS_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft.set(MAX_FPS, fps.clamp(0, 1000).to_string());
        }
        if let Some(mode) = self
            .view
            .id(COLOR_VISION_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft.set(COLOR_VISION, mode.clamp(0, 3).to_string());
        }
        if let Some(level) = self
            .view
            .id(REFLECTIONS_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft.set(REFLECTIONS, level.clamp(0, 3).to_string());
        }
        if let Some(mode) = self
            .view
            .id(LIGHTING_MENU)
            .and_then(|n| self.view.selected(n))
        {
            let mode = LIGHTING_CHOICES
                .iter()
                .map(|&(_, m)| m)
                .find(|&m| m == mode)
                .unwrap_or(2);
            self.draft.set(LIGHTING, mode.to_string());
        }
        if let Some(scale) = self
            .view
            .id(RENDER_SCALE_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft
                .set(RENDER_SCALE, scale.clamp(25, 100).to_string());
        }
        if let Some(mode) = self
            .view
            .id(UPSCALER_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft.set(UPSCALER, mode.clamp(0, 2).to_string());
        }
        if let Some(scale) = self
            .view
            .id(UI_SCALE_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft
                .set(crate::ui::UI_SCALE, scale.clamp(0, 800).to_string());
        }
        if let Some(i) = self
            .view
            .id(VOICE_MODE_MENU)
            .and_then(|n| self.view.selected(n))
        {
            self.draft.set(VOICE_MODE, i.clamp(0, 2).to_string());
        }
        if let Some(name) = self.selected_voice_device() {
            self.draft.set(VOICE_DEVICE, name);
        }
        for (name, pref, max) in [
            (VOICE_GAIN, "$pref::Voice::MicVolume", 4.0),
            (VOICE_THRESHOLD, "$pref::Voice::Threshold", 0.2),
        ] {
            if let Some(n) = self.view.id(name) {
                let value = self.view.num(n);
                if !value.is_finite() {
                    return Err("Microphone settings must be finite.".into());
                }
                self.draft.set(pref, value.clamped(0.0, max).to_string());
            }
        }
        for &(name, pref, _) in VOLUMES {
            if let Some(n) = self.view.id(name) {
                let v = self.view.num(n);
                if !v.is_finite() {
                    return Err("Volume must be a finite number.".into());
                }
                self.draft.set(pref, v.clamped(0.0, 1.0).to_string());
            }
        }
        for (name, label, pref, min, max) in [
            (
                "Opt_ChatLineTime",
                "Chat Line Time",
                "$Pref::Chat::LineTime",
                0,
                30000,
            ),
            (
                "Opt_MaxChatLines",
                "Max Chat Lines",
                CHAT_LINES,
                CHAT_LINES_RANGE.0,
                CHAT_LINES_RANGE.1,
            ),
        ] {
            if let Some(n) = self.view.id(name) {
                let v = self
                    .view
                    .edit_text(n)
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| format!("{label} must be a whole number."))?
                    .clamp(min, max);
                self.draft.set(pref, v.to_string());
                self.view.set_text(n, v.to_string());
            }
        }
        for &(name, label, pref, min, max) in TEMP_BRICK_FIELDS {
            if let Some(n) = self.view.id(name) {
                let v = self
                    .view
                    .edit_text(n)
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("{label} must be a number."))?
                    .clamped(min, max);
                self.draft.set(pref, v.to_string());
                self.view.set_text(n, v.to_string());
            }
        }
        Ok(())
    }
    fn selected_display(&self) -> DisplaySettings {
        let mut d = display(
            &self.draft,
            (
                self.applied_display.resolution.0 as i32,
                self.applied_display.resolution.1 as i32,
            ),
        );
        d.resolution = self
            .view
            .id("OptGraphicsResolutionMenu")
            .and_then(|n| self.view.selected(n))
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| self.resolutions.get(i))
            .copied()
            .unwrap_or(self.applied_display.resolution);
        d
    }
    /// Apply (`close` = false) or Done/Escape (`close` = true). A changed
    /// display mode is requested first; the dialog commits once it lands.
    fn apply(&mut self, core: &mut Core, close: bool) {
        if self.pending_display.is_some() {
            return;
        }
        if let Err(e) = self.collect() {
            core.message_ok("Options", &e);
            return;
        }
        let d = self.selected_display();
        if d != self.applied_display {
            let id = core.request_pending(
                UiAction::ApplyDisplay {
                    resolution: d.resolution,
                    fullscreen: d.fullscreen,
                    vsync: d.vsync,
                },
                Pending::Other,
            );
            self.pending_display = Some((id, d, close));
            self.pending_enabled = self
                .view
                .walk()
                .filter(|&n| {
                    self.view.node(n).state.active
                        && (is_value(&self.view, n)
                            || matches!(
                                self.view.node(n).ctrl.class.as_str(),
                                "GuiButtonCtrl" | "GuiBitmapButtonCtrl"
                            ))
                })
                .collect();
            for &n in &self.pending_enabled {
                self.view.set_active(n, false);
            }
            self.view.focus = None;
            self.view.close_popup();
        } else if close {
            self.commit(core);
        }
    }
    fn commit(&mut self, core: &mut Core) {
        // Copy only supported edited values. Preserve concurrent avatar/favorite
        // changes made by other dialogs and preferences owned by the host.
        for (key, value) in self.draft.overrides() {
            let preset = PRESET_PREFS.iter().any(|p| p.eq_ignore_ascii_case(&key));
            if preset || self.initial.get(&key) != Some(value.as_str()) {
                core.prefs.set(&key, value);
            }
        }
        put_display(&mut core.prefs, self.applied_display);
        core.apply_prefs();
        self.committed = true;
        core.save_settings();
        core.pop(ScreenId::Options);
    }
    /// The name of the viewed game when it is not Blockland (whose controls
    /// the buttons' own wording already describes).
    fn viewed_game(&self, core: &Core) -> Option<String> {
        let viewed = &core.profiles.viewed;
        (viewed != DEFAULT_PROFILE).then(|| {
            core.profiles
                .tabs()
                .into_iter()
                .find(|(id, _)| id == viewed)
                .map_or(viewed.clone(), |(_, name)| name)
        })
    }
    fn begin_remap(&mut self, core: &mut Core, all: bool) {
        let index = if all {
            // A game's Remap All walks its own actions, not Blockland's.
            Some(0).filter(|_| core.remap_all_limit() > 0)
        } else {
            self.view
                .id("OptRemapList")
                .and_then(|n| self.view.selected(n))
                .and_then(|i| usize::try_from(i).ok())
        };
        if let Some(i) = index.filter(|i| *i < core.edit_remap_commands().len()) {
            core.remap_target = Some(i);
            core.remap_all = all;
            core.push(ScreenId::Remap);
        }
    }
}
impl Screen for Options {
    fn id(&self) -> ScreenId {
        ScreenId::Options
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }
    fn blocks_accelerators(&self) -> bool {
        true
    }
    fn on_wake(&mut self, core: &mut Core) {
        core.options_open = true;
        // Microphones come and go: list them again; the answer refreshes
        // the menu.
        core.request(UiAction::RefreshVoiceDevices);
        self.voice_menus(&core.prefs, &core.voice_devices);
        // Opened in a game: show the controls in force there.
        if matches!(core.conn, crate::api::ConnectionState::InGame { .. }) {
            let active = core.profiles.active().to_string();
            self.show_scope(core, &active, None);
        }
        self.refresh_game_ui(core);
        // An Add-On's Options key: the pane holding its preferences.
        if let Some(title) = core.options_section.take()
            && let Some(pane) = self.pane_of_section(&title)
        {
            self.pane(&pane);
        }
        core.voice_preview_active = self.audio_pane_visible();
    }
    fn on_sleep(&mut self, core: &mut Core) {
        if !self.committed {
            // Volumes play live while dragged; undo the preview.
            for &(_, pref, channel) in VOLUMES.iter().filter(|_| self.previewed) {
                core.request(UiAction::SetVolume {
                    channel: channel.into(),
                    value: volume(&self.initial, pref),
                });
            }
            core.binds = self.saved_binds.clone();
            core.profiles.restore(self.saved_profiles.clone());
            core.settings.mouse_type = self.saved_hardware.0;
            core.settings.keyboard_type = self.saved_hardware.1;
        }
        core.options_open = false;
        core.voice_preview_active = false;
        if self.voice_previewed && !self.committed {
            core.request(UiAction::PreviewVoice(self.initial.overrides()));
        }
        core.remap_all = false;
        core.remap_target = None;
        core.profiles.viewed = DEFAULT_PROFILE.into();
    }
    fn tick(&mut self, _dt: u64, core: &mut Core) {
        self.refresh_binds(core);
        if core.voice_devices != self.voice_listed {
            self.voice_menus(&core.prefs, &core.voice_devices);
        }
        if let Some(n) = self.view.id("OptVoiceStatus") {
            let p = core.voice_preview;
            self.view.set_text(
                n,
                if !p.enabled {
                    "Microphone off"
                } else if !p.available {
                    "Microphone unavailable; retrying"
                } else {
                    "Input preview stays local"
                },
            );
        }
        if let Some(n) = self.view.id("OptVoiceHint") {
            let hint = match voice_mode(&self.draft) {
                VoiceMode::PushToTalk => format!(
                    "Hold {} to talk (change in Controls)",
                    core.key_name("voiceTalk")
                ),
                VoiceMode::VoiceActivity => "Sends speech even when the game is unfocused.".into(),
                VoiceMode::Disabled => String::new(),
            };
            self.view.set_text(n, hint);
        }
        if let Some(meter) = self.view.id(VOICE_METER) {
            let preview = core.voice_preview;
            self.view.set_num(
                meter,
                if preview.enabled && preview.available {
                    preview.level
                } else {
                    0.0
                },
            );
        }
    }
    fn on_update(&mut self, core: &mut Core) {
        self.refresh_binds(core);
    }
    fn on_event(&mut self, ev: &ViewEvent, core: &mut Core) {
        if self.pending_display.is_some() || !self.view.node(ev.node).state.active {
            return;
        }
        if ev.kind == EventKind::Close {
            self.apply(core, true);
            return;
        }
        if ev.kind == EventKind::Changed {
            let name = self
                .view
                .node(ev.node)
                .ctrl
                .name
                .clone()
                .unwrap_or_default();
            if [
                VOICE_DEVICE_MENU,
                VOICE_MODE_MENU,
                VOICE_GAIN,
                VOICE_THRESHOLD,
                "OptVoiceEnabled",
            ]
            .contains(&name.as_str())
                && self.collect().is_ok()
            {
                self.voice_previewed = true;
                core.request(UiAction::PreviewVoice(self.draft.overrides()));
            }
            if let Some(&(_, _, channel)) = VOLUMES.iter().find(|(n, _, _)| *n == name) {
                let value = self.view.num(ev.node);
                if value.is_finite() {
                    self.previewed = true;
                    core.request(UiAction::SetVolume {
                        channel: channel.into(),
                        value: value.clamped(0.0, 1.0),
                    });
                }
            }
            if name == GAME_MENU || name == LAYER_MENU {
                if let Some(i) = self
                    .view
                    .selected(ev.node)
                    .and_then(|i| usize::try_from(i).ok())
                {
                    if name == GAME_MENU {
                        self.pick_game(core, i);
                    } else {
                        self.pick_layer(core, i);
                    }
                }
                return;
            }
            if name == QUALITY_MENU {
                if let Some(i) = self
                    .view
                    .selected(ev.node)
                    .and_then(|i| usize::try_from(i).ok())
                {
                    self.apply_preset(i);
                }
                self.refresh_quality();
                return;
            }
            self.refresh_readouts();
            if let Some(var) = self
                .view
                .node(ev.node)
                .ctrl
                .variable
                .clone()
                .filter(|v| v.starts_with('$'))
            {
                self.draft.set_bool(&var, self.view.bool_value(ev.node));
                self.smart_toggle();
                self.temp_brick_blockers();
                if var.eq_ignore_ascii_case(FULLSCREEN) {
                    // OptGraphicsFullscreenToggle::onAction rebuilds the list.
                    let keep = self.selected_display().resolution;
                    self.resolutions = resolution_list(
                        self.modes.as_ref(),
                        self.view.bool_value(ev.node),
                        self.applied_display.resolution,
                    );
                    self.resolution_menu(keep);
                }
            }
            self.refresh_quality();
            return;
        }
        if !matches!(ev.kind, EventKind::Click | EventKind::Submit) {
            return;
        }
        if self.view.id("OptRemapList") == Some(ev.node) {
            if ev.kind == EventKind::Submit {
                self.begin_remap(core, false);
            }
            return;
        }
        let cmd = command_of(&self.view, ev.node);
        if let Some(pane) = cmd
            .strip_prefix("optionsDlg.setPane(")
            .and_then(|c| c.strip_suffix(");"))
        {
            self.pane(pane);
            core.voice_preview_active = self.audio_pane_visible();
            return;
        }
        if let Some(size) = cmd
            .strip_prefix("OPT_SetChatSize(")
            .and_then(|c| c.strip_suffix(");"))
            .and_then(|c| c.parse().ok())
        {
            self.set_chat_size(size);
            return;
        }
        if let Some(quality) = cmd
            .strip_prefix("optionsDlg.setShadowQuality(")
            .and_then(|c| c.strip_suffix(");"))
            .and_then(|c| c.parse().ok())
        {
            self.set_shadow_quality(quality);
            self.refresh_quality();
            return;
        }
        if let Some(quality) = cmd
            .strip_prefix("optionsDlg.setPhysicsQuality(")
            .and_then(|c| c.strip_suffix(");"))
            .and_then(|c| c.parse().ok())
        {
            self.set_physics_quality(quality);
            return;
        }
        match cmd.as_str() {
            "Canvas.popDialog(optionsDlg);" => self.apply(core, true),
            "optionsDlg.applyGraphics();" => self.apply(core, false),
            "optionsDlg.RemapAll();" => self.begin_remap(core, true),
            "optionsDlg.clearAllBinds();" => match self.viewed_game(core) {
                None => core.message_yes_no(
                    "Clear All Binds?",
                    "Are you sure you want to clear your control configuration?",
                    Callback::ClearBinds,
                ),
                Some(game) => core.message_yes_no(
                    &format!("Clear {game} Controls?"),
                    &format!(
                        "Clear every key you set for {game}? Blockland's own controls are not changed."
                    ),
                    Callback::ClearBinds,
                ),
            },
            "canvas.pushDialog(DefaultControlsGui);" => match self.viewed_game(core) {
                None => core.push(ScreenId::DefaultControls),
                Some(game) => core.message_yes_no(
                    &format!("Reset {game} Controls?"),
                    &format!(
                        "Put every {game} control back to the key its Add-On suggests? Blockland's own controls are not changed."
                    ),
                    Callback::DefaultProfileBinds,
                ),
            },
            "Canvas.pushDialog(AvatarGui);" => {
                // Remaps are live, as in v20; Player Appearance saves settings
                // with the current controls, so they become the baseline.
                self.saved_binds = core.binds.clone();
                self.saved_profiles = core.profiles.maps().clone();
                self.saved_hardware = (core.settings.mouse_type, core.settings.keyboard_type);
                core.push(ScreenId::Avatar);
            }
            _ => {}
        }
    }
    fn on_result(
        &mut self,
        id: RequestId,
        _kind: Option<&Pending>,
        result: &Result<(), String>,
        core: &mut Core,
    ) -> bool {
        let Some((pending, d, close)) = self.pending_display else {
            return false;
        };
        if pending != id {
            return false;
        }
        self.pending_display = None;
        for n in self.pending_enabled.drain(..) {
            self.view.set_active(n, true);
        }
        match result {
            Ok(()) => {
                self.applied_display = d;
                put_display(&mut self.draft, d);
                put_display(&mut core.prefs, d);
                if close {
                    self.commit(core);
                } else {
                    // Applying display is its own committed boundary.
                    let mut settings = core.settings.clone();
                    let mut prefs = core.prefs.clone();
                    put_display(&mut prefs, d);
                    settings.prefs = prefs.overrides();
                    settings.binds = Some(self.saved_binds.entries.clone());
                    settings.profile_binds = self
                        .saved_profiles
                        .iter()
                        .map(|(k, m)| (k.clone(), m.entries.clone()))
                        .collect();
                    settings.mouse_type = self.saved_hardware.0;
                    settings.keyboard_type = self.saved_hardware.1;
                    core.request(UiAction::SaveSettings(Box::new(settings)));
                }
            }
            Err(reason) => core.message_ok("Display Settings", reason),
        }
        true
    }
}

pub struct Remap {
    view: View,
    index: Option<usize>,
    conflict: Option<BindInput>,
}
impl Remap {
    pub fn new(core: &Core) -> Self {
        let mut s = Self {
            view: layout_view(core, "RemapDlg"),
            index: core.remap_target,
            conflict: None,
        };
        // Keep the authored skin and footer, but allow enough room for native
        // conflict instructions without clipping or an ambiguous hidden answer.
        if let Some(n) = window(&s.view) {
            s.view.nodes[n].ctrl.position = [120, 165];
            s.view.nodes[n].ctrl.extent = [400, 150];
        }
        for n in s.view.walk().collect::<Vec<_>>() {
            match s.view.text_of(n).as_str() {
                "Escape to cancel" => s.view.nodes[n].ctrl.position = [8, 130],
                "Backspace to clear" => s.view.nodes[n].ctrl.position = [298, 130],
                _ => {}
            }
        }
        if let Some(n) = s.view.id("OptRemapText") {
            s.view.nodes[n].ctrl.position = [10, 28];
            s.view.nodes[n].ctrl.extent = [380, 96];
            s.view.nodes[n].ctrl.class = "GuiMLTextCtrl".into();
        }
        s.prompt(core);
        s
    }
    fn set_text(&mut self, t: String) {
        if let Some(n) = self.view.id("OptRemapText") {
            self.view.set_text(n, t);
        }
    }
    fn prompt(&mut self, core: &Core) {
        let name = self
            .index
            .and_then(|i| core.edit_remap().get(i))
            .map(|r| r.name.as_str())
            .unwrap_or("No control selected");
        self.set_text(format!("REMAP \"{name}\""));
    }
    fn next(&mut self, core: &mut Core) {
        if core.remap_all
            && let Some(i) = self
                .index
                .and_then(|i| i.checked_add(1))
                .filter(|i| *i < core.remap_all_limit())
        {
            self.index = Some(i);
            core.remap_target = Some(i);
            self.conflict = None;
            self.prompt(core);
            return;
        }
        self.cancel(core);
    }
    fn cancel(&mut self, core: &mut Core) {
        core.remap_target = None;
        core.remap_all = false;
        core.pop(ScreenId::Remap);
    }
    fn capture(&mut self, input: BindInput, core: &mut Core) -> bool {
        if let BindInput::Key(c) = input {
            if c.key == Key::Escape {
                self.cancel(core);
                return true;
            }
            if self.conflict.is_some() {
                match c.key {
                    Key::Return | Key::Letter('y') => {
                        if let Some(command) = self
                            .index
                            .and_then(|i| core.edit_remap_commands().get(i))
                            .cloned()
                        {
                            core.edit_binds_mut()
                                .force_remap(&command, self.conflict.take().unwrap());
                            self.next(core);
                        }
                    }
                    Key::Letter('n') => {
                        self.conflict = None;
                        self.prompt(core);
                    }
                    _ => {}
                }
                return true;
            }
            if c.key == Key::Backspace {
                if let Some(command) = self
                    .index
                    .and_then(|i| core.edit_remap_commands().get(i))
                    .cloned()
                {
                    core.edit_binds_mut().unbind_command(&command);
                }
                self.next(core);
                return true;
            }
        }
        if self.conflict.is_some() {
            return true;
        }
        let Some(command) = self
            .index
            .and_then(|i| core.edit_remap_commands().get(i))
            .cloned()
        else {
            self.cancel(core);
            return true;
        };
        let reserved = match input {
            BindInput::Key(c) => core.globals.command_for_key(c.key, c.mods).is_some(),
            _ => core.globals.command_for(&input).is_some(),
        };
        if reserved {
            self.set_text(format!(
                "{} is reserved. Choose another input, or Esc.",
                input.label()
            ));
            return true;
        }
        let remappable = core.edit_remap_commands().to_vec();
        match core.edit_binds_mut().remap(&command, input, &remappable) {
            RemapOutcome::Bound => {
                core.edit_binds_mut().force_remap(&command, input);
                self.next(core);
            }
            RemapOutcome::Conflict { other } => {
                let name = core
                    .edit_remap()
                    .iter()
                    .find(|r| r.command.eq_ignore_ascii_case(&other))
                    .map_or(other.as_str(), |r| r.name.as_str());
                self.conflict = Some(input);
                self.set_text(format!(
                    "{} is bound to {name}. Replace? Enter/Y = yes; N = no; Esc = cancel.",
                    input.label()
                ));
            }
            RemapOutcome::NotRemappable { .. } => self.set_text(format!(
                "{} is reserved. Choose another input, or Esc.",
                input.label()
            )),
        }
        true
    }
}
impl Screen for Remap {
    fn id(&self) -> ScreenId {
        ScreenId::Remap
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }
    fn captures_keyboard(&self) -> bool {
        true
    }
    fn blocks_accelerators(&self) -> bool {
        true
    }
    fn on_bind_input(&mut self, input: BindInput, core: &mut Core) -> bool {
        self.capture(input, core)
    }
    fn on_key(&mut self, key: Key, mods: Modifiers, core: &mut Core) -> bool {
        self.capture(
            BindInput::Key(if key.is_modifier() {
                Chord::plain(key)
            } else {
                Chord { key, mods }
            }),
            core,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Settings, UiUpdate};
    use crate::binds::Platform;
    use crate::input::{InputEvent, MouseButton};
    use crate::schema::{RemapEntry, UiPack};
    use crate::ui::{Ui, UiConfig};
    use std::rc::Rc;

    fn fixture() -> Ui {
        let mut data = UiPack::default();
        let mut layout = ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 480));
        for (class, name, var, command) in [
            ("GuiCheckBoxCtrl", "duplicate", FULLSCREEN, ""),
            ("GuiCheckBoxCtrl", "duplicate", NO_VSYNC, ""),
            (
                "GuiCheckBoxCtrl",
                "audioDuplicate",
                "$Pref::Audio::PlayMusic",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "audioDuplicate",
                "$Pref::Audio::MenuSounds",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "audioDuplicate",
                "$Pref::Audio::PlayBrickPlantSound",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "audioDuplicate",
                "$Pref::Audio::PlayBrickMoveSound",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "audioDuplicate",
                "$Pref::Audio::PlantErrorSound",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "duplicate",
                "$pref::HUD::HideBrickBox",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "unsupported",
                "$pref::OpenGL::doAnimatedLights",
                "",
            ),
            ("GuiPopUpMenuCtrl", "OptGraphicsResolutionMenu", "", ""),
            (
                "GuiSliderCtrl",
                "SliderControlsMouseSensitivity",
                "value",
                "",
            ),
            ("GuiSliderCtrl", "OptAudioVolumeMaster", "value", ""),
            ("GuiSliderCtrl", "OptAudioVolumeShell", "value", ""),
            ("GuiSliderCtrl", "OptAudioVolumeSim", "value", ""),
            ("GuiTextEditCtrl", "Opt_ChatLineTime", "", ""),
            ("GuiTextEditCtrl", "Opt_MaxChatLines", "", ""),
            ("GuiTextListCtrl", "OptRemapList", "", ""),
            ("GuiButtonCtrl", "apply", "", "optionsDlg.applyGraphics();"),
            ("GuiButtonCtrl", "done", "", "Canvas.popDialog(optionsDlg);"),
            ("GuiButtonCtrl", "clear", "", "optionsDlg.clearAllBinds();"),
            ("GuiRadioCtrl", "OPT_ChatSize2", "", "OPT_SetChatSize(2);"),
            ("GuiRadioCtrl", "OPT_ChatSize4", "", "OPT_SetChatSize(4);"),
            (
                "GuiCheckBoxCtrl",
                "OptGraphicsTrilinearToggle",
                "$pref::OpenGL::textureTrilinear",
                "",
            ),
            (
                "GuiCheckBoxCtrl",
                "OptGraphicsTexturedFog",
                "$pref::OpenGL::useGLNearest",
                "",
            ),
            ("GuiSliderCtrl", "SliderGraphicsAnisotropy", "value", ""),
            ("GuiCheckBoxCtrl", "OptPrecipitation", PRECIPITATION, ""),
            ("GuiCheckBoxCtrl", "OptNoobJet", "$pref::Input::noobjet", ""),
            (
                "GuiCheckBoxCtrl",
                "OptVehicleInvert",
                VEHICLE_MOUSE_INVERT,
                "",
            ),
            ("GuiSliderCtrl", DISTANCE_SLIDER, "value", ""),
            (
                "GuiRadioCtrl",
                "OPT_ShadowQuality0",
                "",
                "optionsDlg.setShadowQuality(0);",
            ),
            (
                "GuiRadioCtrl",
                "OPT_ShadowQuality3",
                "",
                "optionsDlg.setShadowQuality(3);",
            ),
            (
                "GuiRadioCtrl",
                "OPT_PhysicsQuality0",
                "",
                "optionsDlg.setPhysicsQuality(0);",
            ),
            (
                "GuiRadioCtrl",
                "OPT_PhysicsQuality1",
                "",
                "optionsDlg.setPhysicsQuality(1);",
            ),
            (
                "GuiRadioCtrl",
                "OPT_PhysicsQuality4",
                "",
                "optionsDlg.setPhysicsQuality(4);",
            ),
        ] {
            let mut c = ctrl(class, "GuiDefaultProfile", Rect::new(0, 0, 100, 20));
            c.name = Some(name.into());
            if !var.is_empty() {
                c.variable = Some(var.into());
            }
            if !command.is_empty() {
                c.command = Some(command.into());
            }
            if name == "done" {
                c.accelerator = Some("escape".into());
            }
            if name == DISTANCE_SLIDER {
                c.fields.insert("range".into(), "110 1000".into());
            }
            // Authored radio sets sit in their own sections.
            if name.starts_with(SHADOW_RADIO) {
                c.group = Some(1);
            }
            if name.starts_with(PHYSICS_RADIO) {
                c.group = Some(2);
            }
            layout.children.push(c);
        }
        data.layouts.insert("optionsDlg".into(), layout);
        data.data.remap = vec![
            RemapEntry {
                division: Some("Movement".into()),
                name: "Forward".into(),
                command: "moveforward".into(),
            },
            RemapEntry {
                division: None,
                name: "Backward".into(),
                command: "movebackward".into(),
            },
        ];
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(data, Default::default())),
            UiConfig {
                size: (640, 480),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        ui.core.binds.bind(
            BindInput::Key(Chord::plain(Key::Letter('w'))),
            "moveforward",
        );
        ui.core.binds.bind(
            BindInput::Key(Chord::plain(Key::Letter('s'))),
            "movebackward",
        );
        ui.core.remap_commands = vec!["moveforward".into(), "movebackward".into()];
        ui.core.prefs.set(RESOLUTION, "640 480 32");
        ui.drain_actions();
        ui
    }
    fn click(s: &mut Options, name: &str, ui: &mut Ui) {
        let node = s.view.id(name).unwrap();
        s.on_event(
            &ViewEvent {
                node,
                kind: EventKind::Click,
            },
            &mut ui.core,
        );
    }
    fn key(key: Key) -> BindInput {
        BindInput::Key(Chord::plain(key))
    }

    const AUDIO_PREFS: [&str; 5] = [
        "$Pref::Audio::PlayMusic",
        "$Pref::Audio::MenuSounds",
        "$Pref::Audio::PlayBrickPlantSound",
        "$Pref::Audio::PlayBrickMoveSound",
        "$Pref::Audio::PlantErrorSound",
    ];
    fn audio_node(options: &Options, pref: &str) -> NodeId {
        options
            .view
            .walk()
            .find(|&n| {
                options
                    .view
                    .node(n)
                    .ctrl
                    .variable
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(pref))
            })
            .unwrap()
    }
    fn toggle_audio(options: &mut Options, ui: &mut Ui, pref: &str, value: bool) {
        let n = audio_node(options, pref);
        assert!(options.view.node(n).state.active);
        options.view.set_bool(n, value);
        options.on_event(
            &ViewEvent {
                node: n,
                kind: EventKind::Changed,
            },
            &mut ui.core,
        );
    }

    /// Slayer's Options key opens Options on the pane holding the Add-On
    /// client preferences, where "Show Add-On welcome pages every time"
    /// joins them; with it on, a welcome page opens on every join.
    #[test]
    fn an_addon_options_key_opens_the_pane_with_the_welcome_toggle() {
        let mut data = UiPack::default();
        let mut layout = ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 480));
        let mut graphics = ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 400));
        graphics.name = Some("OptGraphicsPane".into());
        let mut audio = ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 400));
        audio.name = Some("OptAudioPane".into());
        audio.visible = false;
        let mut section = ctrl(
            "GuiSwatchCtrl",
            "GuiDefaultProfile",
            Rect::new(0, 0, 300, 60),
        );
        section.children.push(ctrl(
            "GuiSwatchCtrl",
            "GuiDefaultProfile",
            Rect::new(2, 2, 296, 14),
        ));
        let mut title = ctrl("GuiTextCtrl", "GuiDefaultProfile", Rect::new(4, 0, 100, 14));
        title.text = Some(ADDON_SECTION.into());
        section.children.push(title);
        let mut tips = ctrl(
            "GuiCheckBoxCtrl",
            "GuiDefaultProfile",
            Rect::new(10, 20, 120, 18),
        );
        tips.variable = Some("$pref::HUD::showToolTips".into());
        tips.text = Some("Show Tooltips".into());
        section.children.push(tips);
        audio.children.push(section);
        layout.children.push(graphics);
        layout.children.push(audio);
        data.layouts.insert("optionsDlg".into(), layout);
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(data, Default::default())),
            UiConfig {
                size: (640, 480),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        ui.set_package_binds(vec![crate::api::PackageBind {
            division: "Slayer".into(),
            name: "Options".into(),
            package: "slayer".into(),
            command: String::new(),
            key: None,
            mouse: None,
            profile: String::new(),
            stock: None,
            hold: false,
            alt_key: None,
            screen: Some("options".into()),
            layer: String::new(),
        }]);
        assert!(ui.core.run_command("package:slayer:", true));
        ui.update(0);
        let options = ui.screen(ScreenId::Options).expect("the key opens Options");
        let v = options.view();
        let pane = |name: &str| v.node(v.id(name).unwrap()).state.visible;
        assert!(
            pane("OptAudioPane") && !pane("OptGraphicsPane"),
            "on the Add-On preferences' pane"
        );
        let welcome = v.id("OptWelcomeAlwaysToggle").expect("added");
        assert!(!v.bool_value(welcome), "off: a welcome page opens once");
        assert_eq!(
            v.node(welcome).ctrl.variable.as_deref(),
            Some(WELCOME_ALWAYS)
        );

        // Once per Add-On, unless the toggle is on.
        ui.core.addon_help = vec![crate::api::AddOnHelpPage {
            package: "slayer".into(),
            name: "Slayer".into(),
            text: String::new(),
            welcome: true,
        }];
        ui.welcome_addons();
        assert_eq!(ui.core.help_page.as_deref(), Some("Slayer"));
        ui.core.help_page = None;
        ui.welcome_addons();
        assert_eq!(ui.core.help_page, None, "seen already");
        ui.core.prefs.set(WELCOME_ALWAYS, "1");
        ui.welcome_addons();
        assert_eq!(ui.core.help_page.as_deref(), Some("Slayer"), "every time");
    }

    #[test]
    fn gui_options_end_with_hide_reports_and_check_for_new_versions_toggles() {
        let mut data = UiPack::default();
        let mut layout = ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 480));
        let mut section = ctrl(
            "GuiSwatchCtrl",
            "GuiDefaultProfile",
            Rect::new(0, 0, 300, 60),
        );
        section.children.push(ctrl(
            "GuiSwatchCtrl",
            "GuiDefaultProfile",
            Rect::new(2, 2, 296, 14),
        ));
        let mut title = ctrl("GuiTextCtrl", "GuiDefaultProfile", Rect::new(4, 0, 100, 14));
        title.text = Some("Gui Options".into());
        section.children.push(title);
        let mut tips = ctrl(
            "GuiCheckBoxCtrl",
            "GuiDefaultProfile",
            Rect::new(10, 20, 120, 18),
        );
        tips.variable = Some("$pref::HUD::showToolTips".into());
        tips.text = Some("Show Tooltips".into());
        section.children.push(tips);
        layout.children.push(section);
        let mut done = ctrl(
            "GuiButtonCtrl",
            "GuiDefaultProfile",
            Rect::new(0, 400, 100, 20),
        );
        done.name = Some("done".into());
        done.command = Some("Canvas.popDialog(optionsDlg);".into());
        layout.children.push(done);
        data.layouts.insert("optionsDlg".into(), layout);
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(data, Default::default())),
            UiConfig {
                size: (640, 480),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        let mut options = Options::new(&ui.core);
        let toggle = options.view.id("OptCheckForUpdatesToggle").expect("added");
        let hide = options.view.id("OptHideReportsToggle").expect("added");
        let tips = audio_node(&options, "$pref::HUD::showToolTips");
        {
            let (t, h, c) = (
                &options.view.node(tips).ctrl,
                &options.view.node(hide).ctrl,
                &options.view.node(toggle).ctrl,
            );
            assert!(
                h.position[1] >= t.position[1] + t.extent[1],
                "below the last row"
            );
            assert!(c.position[1] >= h.position[1] + h.extent[1], "updates last");
        }
        assert!(!options.view.bool_value(hide), "reports show unless hidden");
        toggle_audio(&mut options, &mut ui, HIDE_REPORTS, true);
        let (t, c) = (
            &options.view.node(tips).ctrl,
            &options.view.node(toggle).ctrl,
        );
        assert!(
            c.position[1] >= t.position[1] + t.extent[1],
            "below the last row"
        );
        assert_eq!(c.position[0], t.position[0]);
        assert!(options.view.node(toggle).state.visible);
        assert!(options.view.bool_value(toggle), "on unless turned off");
        toggle_audio(&mut options, &mut ui, CHECK_FOR_UPDATES, false);
        click(&mut options, "done", &mut ui);
        let saved = ui.drain_actions().into_iter().find_map(|(_, a)| match a {
            UiAction::SaveSettings(s) => Some(s),
            _ => None,
        });
        let saved = saved.expect("Done saves");
        let prefs = Prefs::new(&Default::default(), &saved.prefs);
        assert!(!prefs.bool_or(CHECK_FOR_UPDATES, true));
        assert!(prefs.bool_or(HIDE_REPORTS, false));
    }

    #[test]
    fn audio_preferences_use_seeded_defaults_and_apply_only_on_done() {
        let mut ui = fixture();
        for pref in AUDIO_PREFS {
            ui.core
                .prefs
                .set_bool(pref, pref != "$Pref::Audio::PlantErrorSound");
        }
        let before = ui.core.prefs.clone();
        let mut options = Options::new(&ui.core);
        for pref in AUDIO_PREFS {
            let initial = pref != "$Pref::Audio::PlantErrorSound";
            assert_eq!(options.view.bool_value(audio_node(&options, pref)), initial);
            toggle_audio(&mut options, &mut ui, pref, !initial);
        }
        ui.apply(UiUpdate::PlantError(crate::api::PlantError::Overlap));
        assert!(ui.drain_sounds().is_empty());
        assert!(ui.drain_actions().is_empty());
        assert_eq!(ui.core.prefs, before);
        options.on_sleep(&mut ui.core);
        assert_eq!(ui.core.prefs, before);
        assert!(ui.drain_actions().is_empty());
    }

    #[test]
    fn done_commits_all_five_audio_toggles_once_through_save_settings() {
        let mut ui = fixture();
        for pref in AUDIO_PREFS {
            ui.core.prefs.set_bool(pref, false);
        }
        let mut options = Options::new(&ui.core);
        for pref in AUDIO_PREFS {
            toggle_audio(&mut options, &mut ui, pref, true);
        }
        assert!(
            !options
                .view
                .node(options.view.id("unsupported").unwrap())
                .state
                .visible
        );
        assert!(ui.drain_actions().is_empty());
        click(&mut options, "done", &mut ui);
        let actions = ui.drain_actions();
        assert_eq!(
            actions
                .iter()
                .filter(|(_, a)| matches!(a, UiAction::SetVolume { .. }))
                .count(),
            VOLUMES.len()
        );
        let saves: Vec<_> = actions
            .iter()
            .filter_map(|(_, a)| {
                if let UiAction::SaveSettings(s) = a {
                    Some(s)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(saves.len(), 1);
        let saved = Prefs::new(&Default::default(), &saves[0].prefs);
        for pref in AUDIO_PREFS {
            assert!(ui.core.prefs.bool_or(pref, false));
            assert!(saved.bool_or(pref, false));
        }
        ui.apply(UiUpdate::PlantError(crate::api::PlantError::Overlap));
        assert_eq!(ui.drain_sounds().len(), 1);
    }

    fn change(s: &mut Options, ui: &mut Ui, node: NodeId) {
        s.on_event(
            &ViewEvent {
                node,
                kind: EventKind::Changed,
            },
            &mut ui.core,
        );
    }
    fn saved_prefs(ui: &mut Ui) -> Prefs {
        ui.drain_actions()
            .into_iter()
            .find_map(|(_, a)| match a {
                UiAction::SaveSettings(s) => Some(Prefs::new(&Default::default(), &s.prefs)),
                _ => None,
            })
            .expect("Done saves settings")
    }

    #[test]
    fn stock_v20_display_defaults_are_not_shown_or_saved() {
        // The v20 pack seeds 800x600 and VSync off; a first visit and Done
        // must keep the real window size and VSync on for the next launch.
        let mut data = fixture().core.pack.data.clone();
        data.data.prefs.insert(NO_VSYNC.into(), "1".into());
        data.data
            .prefs
            .insert(RESOLUTION.into(), "800 600 32".into());
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(data, Default::default())),
            UiConfig {
                size: (1280, 720),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        let mut s = Options::new(&ui.core);
        for n in s.checkboxes(NO_VSYNC) {
            assert!(!s.view.bool_value(n), "Disable Vsync shown ticked");
        }
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert!(!saved.bool_or(NO_VSYNC, false));
        assert_eq!(saved.get(RESOLUTION), Some("1280 720 32"));
    }

    /// Every graphics toggle and menu sits inside Display Settings, and no
    /// two of them cover each other.
    #[test]
    fn display_settings_controls_stay_inside_and_apart() {
        let ui = fixture();
        let s = Options::new(&ui.core);
        let menu = s.view.id(LIGHTING_MENU).unwrap();
        let parent = s
            .view
            .walk()
            .find(|&n| s.view.node(n).children.contains(&menu))
            .unwrap();
        let section = s.view.node(parent).ctrl.extent;
        let ours = [
            ANTI_ALIASING,
            SOFT_SHADING,
            BRICK_SHADOWS,
            AMBIENT_OCCLUSION,
            PCSS_SUN_SHADOWS,
            BLOOM,
        ];
        let rects: Vec<(i32, i32, i32, i32)> = s
            .view
            .node(parent)
            .children
            .iter()
            .map(|&k| &s.view.node(k).ctrl)
            .filter(|c| {
                c.class == "GuiPopUpMenuCtrl"
                    || c.variable.as_deref().is_some_and(|v| ours.contains(&v))
            })
            .map(|c| (c.position[0], c.position[1], c.extent[0], c.extent[1]))
            .collect();
        assert!(rects.len() >= ours.len() + 7, "{rects:?}");
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.0 >= 0 && a.1 >= 0 && a.0 + a.2 <= section[0] && a.1 + a.3 <= section[1],
                "{a:?} in {section:?}"
            );
            for b in &rects[i + 1..] {
                // Checkbox rows sit 20 apart though 23 tall: the art has margin.
                let apart = a.0 + a.2 <= b.0
                    || b.0 + b.2 <= a.0
                    || a.1 + a.3 - 3 <= b.1
                    || b.1 + b.3 - 3 <= a.1;
                assert!(apart, "{a:?} overlaps {b:?} in {rects:?}");
            }
        }
    }

    #[test]
    fn lighting_defaults_to_unified_and_saves_a_choice() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(LIGHTING_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Unified"));
        let items: Vec<&str> = s
            .view
            .node(menu)
            .state
            .items
            .iter()
            .map(|(t, _)| t.as_str())
            .collect();
        assert_eq!(items, ["Classic", "Unified", "Dynamic"]);
        // The row fits inside its section.
        let parent = s
            .view
            .walk()
            .find(|&n| s.view.node(n).children.contains(&menu))
            .unwrap();
        let (row, section) = (&s.view.node(menu).ctrl, &s.view.node(parent).ctrl);
        assert!(
            row.position[1] + row.extent[1] <= section.extent[1],
            "{row:?} in {section:?}"
        );
        s.view.select(menu, Some(0));
        change(&mut s, &mut ui, menu);
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(lighting(&saved), 0);
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(LIGHTING_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Classic"));
        s.view.select(menu, Some(3));
        change(&mut s, &mut ui, menu);
        click(&mut s, "done", &mut ui);
        assert_eq!(lighting(&saved_prefs(&mut ui)), 3);
        let s = Options::new(&ui.core);
        let menu = s.view.id(LIGHTING_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Dynamic"));
    }

    #[test]
    fn render_scale_defaults_to_every_pixel_and_saves_a_choice() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(RENDER_SCALE_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Native"));
        let items: Vec<&str> = s
            .view
            .node(menu)
            .state
            .items
            .iter()
            .map(|(t, _)| t.as_str())
            .collect();
        assert_eq!(items, ["Native", "Quality", "Balanced", "Performance"]);
        // The row sits under Lighting, inside Display Settings, and its
        // label ends before the menu starts.
        let parent = s.view.node(menu).parent.unwrap();
        let (row, section) = (&s.view.node(menu).ctrl, &s.view.node(parent).ctrl);
        assert!(
            row.position[1] + row.extent[1] <= section.extent[1],
            "{row:?} in {section:?}"
        );
        let lighting = &s.view.node(s.view.id(LIGHTING_MENU).unwrap()).ctrl;
        assert!(row.position[1] >= lighting.position[1] + lighting.extent[1]);
        // Render Scale is not part of a Quality preset.
        let quality = s.view.id(QUALITY_MENU).unwrap();
        s.view.select(menu, Some(75));
        change(&mut s, &mut ui, menu);
        assert_eq!(s.view.selected_text(quality).as_deref(), Some("High"));
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(render_scale(&saved), 75);
        let s = Options::new(&ui.core);
        let menu = s.view.id(RENDER_SCALE_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Balanced"));
        // A value set in the console is listed as itself.
        ui.core.prefs.set(RENDER_SCALE, "60");
        let s = Options::new(&ui.core);
        let menu = s.view.id(RENDER_SCALE_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("60%"));
    }

    #[test]
    fn upscaler_defaults_to_bilinear_and_saves_a_choice() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(UPSCALER_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Bilinear"));
        let items: Vec<&str> = s
            .view
            .node(menu)
            .state
            .items
            .iter()
            .map(|(t, _)| t.as_str())
            .collect();
        assert_eq!(items, ["Bilinear", "FSR 3.1", "NIS"]);
        // The row sits under Render Scale, inside Display Settings, and its
        // label ends before the menu starts.
        let parent = s.view.node(menu).parent.unwrap();
        let (row, section) = (&s.view.node(menu).ctrl, &s.view.node(parent).ctrl);
        assert!(
            row.position[1] + row.extent[1] <= section.extent[1],
            "{row:?} in {section:?}"
        );
        let scale = &s.view.node(s.view.id(RENDER_SCALE_MENU).unwrap()).ctrl;
        assert!(row.position[1] >= scale.position[1] + scale.extent[1]);
        // Upscaler is not part of a Quality preset.
        let quality = s.view.id(QUALITY_MENU).unwrap();
        s.view.select(menu, Some(1));
        change(&mut s, &mut ui, menu);
        assert_eq!(s.view.selected_text(quality).as_deref(), Some("High"));
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(upscaler(&saved), 1);
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(UPSCALER_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("FSR 3.1"));
        // The third choice survives Done too (collect clamps to the full range).
        s.view.select(menu, Some(2));
        change(&mut s, &mut ui, menu);
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(upscaler(&saved), 2);
        let s = Options::new(&ui.core);
        let menu = s.view.id(UPSCALER_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("NIS"));
    }

    #[test]
    fn quality_presets_pick_the_lighting() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let quality = s.view.id(QUALITY_MENU).unwrap();
        let lighting = s.view.id(LIGHTING_MENU).unwrap();
        for (preset, mode) in [
            (0, "Classic"),
            (1, "Unified"),
            (2, "Unified"),
            (3, "Dynamic"),
        ] {
            s.view.select(quality, Some(preset));
            change(&mut s, &mut ui, quality);
            assert_eq!(
                s.view.selected_text(lighting).as_deref(),
                Some(mode),
                "preset {preset}"
            );
            assert_ne!(s.view.selected_text(quality).as_deref(), Some("Custom"));
        }
        // Another Lighting under Ultra is Custom.
        s.view.select(lighting, Some(0));
        change(&mut s, &mut ui, lighting);
        assert_eq!(s.view.selected_text(quality).as_deref(), Some("Custom"));
        // Low, then Done, saves Classic.
        s.view.select(quality, Some(0));
        change(&mut s, &mut ui, quality);
        click(&mut s, "done", &mut ui);
        assert_eq!(super::lighting(&saved_prefs(&mut ui)), 0);
    }

    /// On the real Options layout, Apply sits beside Fullscreen and Disable
    /// Vsync, inside Display Settings (widening the Resolution menu used to
    /// push it past the section's right edge), and the Render Scale label
    /// ends before its menu, inside the section.
    #[test]
    #[ignore = "requires generated v20 content"]
    fn apply_and_render_scale_fit_display_settings() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = std::env::var_os("BRI_CONTENT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| root.join("content"));
        let pack =
            Rc::new(Pack::load(&bri_package::testing::pack_dir(&content, "ui_pack")).unwrap());
        let ui = Ui::new(
            pack,
            UiConfig {
                size: (1280, 720),
                scale: None,
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(RENDER_SCALE_MENU).unwrap();
        let parent = s.view.node(menu).parent.unwrap();
        let row = &s.view.node(menu).ctrl;
        let label = s
            .view
            .node(parent)
            .children
            .iter()
            .map(|&k| &s.view.node(k).ctrl)
            .find(|c| c.text.as_deref() == Some("Render Scale:"))
            .unwrap();
        assert!(label.position[0] >= 0, "{label:?}");
        assert!(
            label.position[0] + label.extent[0] <= row.position[0],
            "{label:?}"
        );
        let section = &s.view.node(parent).ctrl;
        assert!(
            row.position[1] + row.extent[1] <= section.extent[1],
            "{row:?} in {section:?}"
        );
        let apply = s
            .view
            .walk()
            .find(|&n| {
                s.view.node(n).state.visible
                    && s.view.node(n).ctrl.command.as_deref() == Some("optionsDlg.applyGraphics();")
            })
            .unwrap();
        let parent = s.view.node(apply).parent.unwrap();
        let (button, section) = (&s.view.node(apply).ctrl, &s.view.node(parent).ctrl);
        assert!(
            button.position[0] + button.extent[0] <= section.extent[0],
            "{button:?} in {section:?}"
        );
        let menu = &s
            .view
            .node(s.view.id("OptGraphicsResolutionMenu").unwrap())
            .ctrl;
        assert!(button.position[0] >= menu.position[0] + menu.extent[0]);
        // No label or value clips: every row's column fits its widest entry
        // (the popup keeps four pixels left of text and sixteen for its
        // arrow), and each label fits its own text.
        let rows = [
            QUALITY_MENU,
            LIGHTING_MENU,
            REFLECTIONS_MENU,
            RENDER_SCALE_MENU,
            UPSCALER_MENU,
            MAX_FPS_MENU,
            UI_SCALE_MENU,
            COLOR_VISION_MENU,
        ];
        for name in rows {
            let m = s.view.id(name).unwrap();
            let style = s.view.node(m).ctrl.style.clone();
            let widest = s
                .view
                .state(m)
                .items
                .iter()
                .map(|(t, _)| crate::view::View::profile_text_width(&ui.core.pack, &style, t))
                .max()
                .unwrap_or(0);
            assert!(s.view.node(m).ctrl.extent[0] - 20 >= widest, "{name}: {widest}");
        }
        let section = s
            .view
            .node(s.view.id(RENDER_SCALE_MENU).unwrap())
            .parent
            .unwrap();
        for name in rows {
            let m = s.view.id(name).unwrap();
            let mc = &s.view.node(m).ctrl;
            if let Some(&l) = s
                .view
                .node(section)
                .children
                .iter()
                .find(|&&k| {
                    s.view.node(k).ctrl.class == "GuiTextCtrl" && labels(&s.view.node(k).ctrl, mc)
                })
            {
                let lc = &s.view.node(l).ctrl;
                let w = crate::view::View::profile_text_width(
                    &ui.core.pack,
                    &lc.style,
                    &lc.text.clone().unwrap_or_default(),
                );
                assert!(w == 0 || lc.extent[0] >= w, "{name} label {lc:?}");
            }
        }
    }

    /// Unified and Unified+Shine are one mode: a saved Unified (1) or
    /// Unified+Shine (2) both open as Unified and save as 2.
    #[test]
    fn saved_unified_and_unified_shine_both_open_as_unified() {
        for old in ["1", "2"] {
            let mut ui = fixture();
            ui.core.prefs.set(LIGHTING, old);
            let s = Options::new(&ui.core);
            let menu = s.view.id(LIGHTING_MENU).unwrap();
            assert_eq!(
                s.view.selected_text(menu).as_deref(),
                Some("Unified"),
                "saved {old}"
            );
            assert_eq!(lighting(&ui.core.prefs), 2, "saved {old}");
        }
    }

    #[test]
    fn a_new_player_sees_high_quality_and_presets_set_every_option() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(QUALITY_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("High"));
        assert!(
            !s.view
                .node(menu)
                .state
                .items
                .iter()
                .any(|(t, _)| t == "Custom")
        );
        // Low turns off everything costly.
        s.view.select(menu, Some(0));
        change(&mut s, &mut ui, menu);
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Low"));
        let aa = s.checkboxes(ANTI_ALIASING)[0];
        assert!(!s.view.bool_value(aa));
        assert!(!s.view.bool_value(s.checkboxes(PRECIPITATION)[0]));
        let aniso = s.view.id("SliderGraphicsAnisotropy").unwrap();
        assert_eq!(s.view.num(aniso), 0.0);
        let mirrors = s.view.id(REFLECTIONS_MENU).unwrap();
        assert_eq!(s.view.selected_text(mirrors).as_deref(), Some("Off"));
        // Changing one option by hand makes it Custom.
        s.view.set_bool(aa, true);
        change(&mut s, &mut ui, aa);
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Custom"));
        // Ultra, then Done, stores every preset option explicitly.
        s.view.select(menu, Some(3));
        change(&mut s, &mut ui, menu);
        assert!(
            !s.view
                .node(menu)
                .state
                .items
                .iter()
                .any(|(t, _)| t == "Custom")
        );
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(saved.get(SHADOW_QUALITY), Some("0"));
        assert!(saved.bool_or(BRICK_SHADOWS, false));
        assert!(saved.bool_or(ANTI_ALIASING, false));
        assert!(saved.bool_or(PRECIPITATION, false));
        assert_eq!(saved.f32_or(ANISOTROPY, 0.0), 1.0);
        assert_eq!(reflections(&saved), 3);
        // The next open recognises Ultra.
        let s = Options::new(&ui.core);
        let menu = s.view.id(QUALITY_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Ultra"));
    }

    #[test]
    fn ui_size_menu_saves_the_scale_and_the_interface_follows() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(UI_SCALE_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Auto"));
        s.view.select(menu, Some(150));
        click(&mut s, "done", &mut ui);
        assert_eq!(saved_prefs(&mut ui).get(crate::ui::UI_SCALE), Some("150"));
        // 1920x1080: Auto is 2x; 150% gives 1280x720 logical pixels.
        ui.resize((1920, 1080), None);
        assert_eq!(ui.scale(), 1.5);
        assert_eq!(ui.logical_size(), (1280, 720));
        // Never below the 640x480 layouts: 300% fits 2.25x at 1080p.
        ui.core.prefs.set(crate::ui::UI_SCALE, "300");
        ui.update(0);
        assert_eq!(ui.scale(), 2.25);
        ui.core.prefs.set(crate::ui::UI_SCALE, "0");
        ui.update(0);
        assert_eq!(ui.scale(), 2.0);
    }

    #[test]
    fn display_ramp_is_neutral_until_a_game_sets_it() {
        let mut p = Prefs::default();
        assert_eq!(display_ramp(&p), DISPLAY_RAMP_NEUTRAL);
        p.set(BRIGHTNESS, "0.8");
        p.set(CONTRAST, "0.7");
        p.set(GAMMA, "1.0");
        assert_eq!(display_ramp(&p), [0.8, 0.7, 1.0]);
        p.set(GAMMA, "0");
        p.set(CONTRAST, "nan");
        assert_eq!(display_ramp(&p), [0.8, 0.5, 0.5]);
    }

    #[test]
    fn a_maps_display_ramp_fills_only_what_the_player_has_not_set() {
        let map = [0.8, 0.7, 1.0];
        let mut p = Prefs::default();
        assert_eq!(display_ramp_or(&p, map), map);
        p.set(CONTRAST, "0.4");
        assert_eq!(display_ramp_or(&p, map), [0.8, 0.4, 1.0]);
    }

    #[test]
    fn color_vision_menu_saves_the_mode() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(COLOR_VISION_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Off"));
        s.view.select(menu, Some(2));
        click(&mut s, "done", &mut ui);
        assert_eq!(color_vision(&saved_prefs(&mut ui)), 2);
        ui.core.prefs.set(COLOR_VISION, "9");
        assert_eq!(color_vision(&ui.core.prefs), 3);
    }

    #[test]
    fn max_fps_defaults_to_unlimited_and_saves_the_chosen_cap() {
        let mut ui = fixture();
        assert_eq!(max_fps(&ui.core.prefs), None);
        let mut s = Options::new(&ui.core);
        let menu = s.view.id(MAX_FPS_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("Unlimited"));
        s.view.select(menu, Some(144));
        click(&mut s, "done", &mut ui);
        assert_eq!(saved_prefs(&mut ui).get(MAX_FPS), Some("144"));
        assert_eq!(max_fps(&ui.core.prefs), Some(144));
        // A value typed in the console that the menu lacks still shows.
        ui.core.prefs.set(MAX_FPS, "50");
        let s = Options::new(&ui.core);
        let menu = s.view.id(MAX_FPS_MENU).unwrap();
        assert_eq!(s.view.selected_text(menu).as_deref(), Some("50"));
        ui.core.prefs.set(MAX_FPS, "-3");
        assert_eq!(max_fps(&ui.core.prefs), None);
    }

    #[test]
    fn music_volume_and_readouts_follow_their_sliders() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let music = s.view.id(MUSIC_SLIDER).unwrap();
        let text =
            |s: &Options, name: &str| s.view.text_of(s.view.id(&format!("{name}Value")).unwrap());
        assert_eq!(text(&s, MUSIC_SLIDER), "100%");
        assert_eq!(text(&s, "SliderGraphicsAnisotropy"), "8x");
        // Dragging previews the volume at once.
        s.view.set_num(music, 0.4);
        change(&mut s, &mut ui, music);
        assert_eq!(text(&s, MUSIC_SLIDER), "40%");
        let previews: Vec<_> = ui
            .drain_actions()
            .into_iter()
            .filter_map(|(_, a)| match a {
                UiAction::SetVolume { channel, value } => Some((channel, value)),
                _ => None,
            })
            .collect();
        assert_eq!(previews, [("music".to_string(), 0.4)]);
        // Leaving without Done restores what was playing before.
        s.on_sleep(&mut ui.core);
        let restored: Vec<_> = ui
            .drain_actions()
            .into_iter()
            .filter_map(|(_, a)| match a {
                UiAction::SetVolume { channel, value } => Some((channel, value)),
                _ => None,
            })
            .collect();
        assert!(restored.contains(&("music".to_string(), 1.0)));
        assert_eq!(ui.core.prefs.get(MUSIC_VOLUME), None);
        // Done keeps it.
        let mut s = Options::new(&ui.core);
        let music = s.view.id(MUSIC_SLIDER).unwrap();
        s.view.set_num(music, 0.25);
        click(&mut s, "done", &mut ui);
        assert_eq!(saved_prefs(&mut ui).f32_or(MUSIC_VOLUME, 1.0), 0.25);
        assert_eq!(readout(FOV_SLIDER, 90.0), "90");
        assert_eq!(readout("SliderControlsMouseSensitivity", 0.75), "0.75");
        assert_eq!(readout("SliderGraphicsAnisotropy", 0.0), "Off");
    }

    /// The options screen as v20 lays it out, in sections.
    fn sectioned() -> Ui {
        let mut ui = fixture();
        ui.core.pack = crate::testing::screens_pack();
        ui.core.prefs = Prefs::new(&ui.core.pack.data.data.prefs, &Default::default());
        ui.core.prefs.set(RESOLUTION, "640 480 32");
        ui
    }

    #[test]
    fn voice_chat_volume_is_a_slider_of_its_own() {
        let mut ui = sectioned();
        let mut s = Options::new(&ui.core);
        let voice = s.view.id(VOICE_SLIDER).expect("a Voice Chat slider");
        let music = s.view.id(MUSIC_SLIDER).unwrap();
        // Its own row under Music, with its own readout.
        assert_ne!(
            s.view.node(voice).parent,
            s.view.node(music).parent,
            "voice volume belongs to Voice"
        );
        assert_eq!(
            s.view
                .text_of(s.view.id(&format!("{VOICE_SLIDER}Value")).unwrap()),
            "100%"
        );
        // Only the voice channel moves, and 0 is allowed.
        s.view.set_num(voice, 0.0);
        change(&mut s, &mut ui, voice);
        let previews: Vec<_> = ui
            .drain_actions()
            .into_iter()
            .filter_map(|(_, a)| match a {
                UiAction::SetVolume { channel, value } => Some((channel, value)),
                _ => None,
            })
            .collect();
        assert_eq!(previews, [("voice".to_string(), 0.0)]);
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(saved.f32_or(VOICE_VOLUME, 1.0), 0.0);
        assert_eq!(saved.f32_or("$pref::Audio::masterVolume", 1.0), 1.0);
        assert_eq!(saved.f32_or(MUSIC_VOLUME, 1.0), 1.0);
    }

    #[test]
    fn the_voice_section_picks_the_microphone_and_voice_activity_mode() {
        let mut ui = sectioned();
        ui.core.voice_devices = vec!["USB Mic".into(), "Headset".into()];
        let mut s = Options::new(&ui.core);
        let device = s.view.id(VOICE_DEVICE_MENU).expect("a device menu");
        let mode = s.view.id(VOICE_MODE_MENU).expect("a mode menu");
        let items = |s: &Options, n| -> Vec<String> {
            s.view
                .node(n)
                .state
                .items
                .iter()
                .map(|(t, _)| t.clone())
                .collect()
        };
        assert_eq!(items(&s, device), ["Default", "USB Mic", "Headset"]);
        assert_eq!(
            items(&s, mode),
            ["Push-to-Talk", "Voice Activity Detection", "Disabled"]
        );
        // Defaults: the system's microphone, Push-to-Talk.
        assert_eq!(s.view.selected_text(device).as_deref(), Some("Default"));
        assert_eq!(s.view.selected_text(mode).as_deref(), Some("Push-to-Talk"));
        s.view.select(device, Some(2));
        s.view.select(mode, Some(2));
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(saved.get(VOICE_DEVICE), Some("Headset"));
        assert_eq!(voice_device(&saved).as_deref(), Some("Headset"));
        assert_eq!(voice_mode(&saved), VoiceMode::Disabled);
        // The next visit shows what was saved.
        ui.core.prefs = saved;
        let s = Options::new(&ui.core);
        let device = s.view.id(VOICE_DEVICE_MENU).unwrap();
        let mode = s.view.id(VOICE_MODE_MENU).unwrap();
        assert_eq!(s.view.selected_text(device).as_deref(), Some("Headset"));
        assert_eq!(s.view.selected_text(mode).as_deref(), Some("Disabled"));
    }

    #[test]
    fn a_microphone_that_is_unplugged_stays_chosen_and_a_new_list_keeps_the_pick() {
        let mut ui = sectioned();
        ui.core.voice_devices = vec!["USB Mic".into()];
        ui.core.prefs.set(VOICE_DEVICE, "Old Mic");
        let mut s = Options::new(&ui.core);
        let device = s.view.id(VOICE_DEVICE_MENU).unwrap();
        assert_eq!(
            s.view.selected_text(device).as_deref(),
            Some("Old Mic (not connected)")
        );
        // Picking another and then a fresh list arriving keeps the pick.
        s.view.select(device, Some(1));
        ui.core.voice_devices = vec!["Headset".into(), "USB Mic".into()];
        s.tick(0, &mut ui.core);
        let device = s.view.id(VOICE_DEVICE_MENU).unwrap();
        assert_eq!(s.view.selected_text(device).as_deref(), Some("USB Mic"));
        click(&mut s, "done", &mut ui);
        assert_eq!(
            voice_device(&saved_prefs(&mut ui)).as_deref(),
            Some("USB Mic")
        );
    }

    #[test]
    fn the_voice_mode_falls_back_to_the_old_activation_pref() {
        let mut p = Prefs::default();
        assert_eq!(voice_mode(&p), VoiceMode::PushToTalk);
        p.set("$pref::Voice::VoiceActivation", "1");
        assert_eq!(voice_mode(&p), VoiceMode::VoiceActivity);
        p.set(VOICE_MODE, "2");
        assert_eq!(voice_mode(&p), VoiceMode::Disabled);
        p.set(VOICE_MODE, "0");
        assert_eq!(voice_mode(&p), VoiceMode::PushToTalk);
        p.set(VOICE_MODE, "nonsense");
        assert_eq!(voice_mode(&p), VoiceMode::VoiceActivity);
    }

    #[test]
    fn the_voice_section_fits_the_audio_pane_without_overlap() {
        let ui = sectioned();
        let s = Options::new(&ui.core);
        let sections: Vec<_> = ["Volume", "Audio Options", "Voice"]
            .into_iter()
            .map(|t| find_section(&s.view, t).unwrap_or_else(|| panic!("{t}")))
            .map(|n| s.view.node(n).ctrl.clone())
            .collect();
        for c in &sections {
            assert!(
                c.position[1] + c.extent[1] <= PANE_BOTTOM,
                "inside the pane"
            );
        }
        let voice = &sections[2];
        assert!(voice.extent[1] >= VOICE_HEIGHT);
        for other in &sections[..2] {
            let apart = other.position[0] + other.extent[0] <= voice.position[0]
                || voice.position[0] + voice.extent[0] <= other.position[0]
                || other.position[1] + other.extent[1] <= voice.position[1]
                || voice.position[1] + voice.extent[1] <= other.position[1];
            assert!(apart, "the Voice section overlaps {other:?}");
        }
    }

    #[test]
    fn max_draw_distance_slider_saves_the_cap() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id(DISTANCE_SLIDER).unwrap();
        assert!(s.view.node(n).state.visible);
        assert_eq!(s.view.num(n), 1000.0);
        s.view.set_num(n, 400.0);
        change(&mut s, &mut ui, n);
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert_eq!(visible_distance_max(&saved), 400.0);
        assert_eq!(readout(DISTANCE_SLIDER, 400.4), "400");
        let mut p = Prefs::default();
        p.set(VISIBLE_DISTANCE_MAX, "5");
        assert_eq!(visible_distance_max(&p), 110.0);
    }

    #[test]
    fn toggle_crouch_is_a_controls_checkbox_saved_on_done() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptInputToggleCrouch").unwrap();
        assert!(!s.view.bool_value(n));
        s.view.set_bool(n, true);
        change(&mut s, &mut ui, n);
        click(&mut s, "done", &mut ui);
        assert!(saved_prefs(&mut ui).bool_or(TOGGLE_CROUCH, false));
    }

    #[test]
    fn the_chase_camera_toggle_ships_ticked_under_toggle_crouch_and_saves_off() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptInputSmoothChaseCam").unwrap();
        // On by default: the smooth rotation chase every build shipped.
        assert!(s.view.node(n).state.visible);
        assert!(s.view.bool_value(n));
        // Under Toggle Crouch, in the same section of the Controls pane.
        let crouch = s.view.id("OptInputToggleCrouch").unwrap();
        assert_eq!(
            s.view.node(n).parent,
            s.view.node(crouch).parent,
            "the chase camera toggle lands beside Toggle Crouch"
        );
        assert!(
            s.view.node(n).ctrl.position[1] > s.view.node(crouch).ctrl.position[1],
            "it sits below Toggle Crouch"
        );
        // Turning it off saves off.
        s.view.set_bool(n, false);
        change(&mut s, &mut ui, n);
        click(&mut s, "done", &mut ui);
        assert!(!saved_prefs(&mut ui).bool_or(SMOOTH_CHASE_CAM, true));
    }

    #[test]
    fn captions_are_an_audio_checkbox_saved_on_done() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptAudioCaptions").unwrap();
        assert!(!s.view.bool_value(n));
        s.view.set_bool(n, true);
        change(&mut s, &mut ui, n);
        click(&mut s, "done", &mut ui);
        assert!(saved_prefs(&mut ui).bool_or(CAPTIONS, false));
    }
    #[test]
    fn invert_mouse_in_vehicles_shows_on_by_default_and_saves_on_done() {
        // The pack carries stock v20's defaults: invert on, both steering
        // prefs on, which the native defaults turn off.
        let mut data = fixture().core.pack.data.clone();
        data.data
            .prefs
            .insert(VEHICLE_MOUSE_INVERT.into(), "1".into());
        data.data
            .prefs
            .insert(USE_STRAFE_STEERING.into(), "1".into());
        data.data
            .prefs
            .insert(USE_AUTO_RETURN_STEERING.into(), "1".into());
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(data, Default::default())),
            UiConfig {
                size: (1280, 720),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        let mut s = Options::new(&ui.core);
        assert!(!ui.core.prefs.bool_or(USE_STRAFE_STEERING, true));
        assert!(!ui.core.prefs.bool_or(USE_AUTO_RETURN_STEERING, true));
        let n = s.view.id("OptVehicleInvert").unwrap();
        assert!(s.view.node(n).state.visible);
        assert!(s.view.bool_value(n));
        s.view.set_bool(n, false);
        change(&mut s, &mut ui, n);
        click(&mut s, "done", &mut ui);
        assert!(!saved_prefs(&mut ui).bool_or(VEHICLE_MOUSE_INVERT, true));
    }

    #[test]
    fn steering_toggles_move_from_advanced_to_the_controls_options_section() {
        let mut ui = Ui::new(
            crate::testing::screens_pack(),
            UiConfig {
                size: (1024, 768),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        ui.drain_actions();
        let s = Options::new(&ui.core);
        let with_var = |var: &str| -> Vec<NodeId> {
            s.view
                .walk()
                .filter(|&n| {
                    s.view
                        .node(n)
                        .ctrl
                        .variable
                        .as_deref()
                        .is_some_and(|v| v.eq_ignore_ascii_case(var))
                })
                .collect()
        };
        let invert = with_var(VEHICLE_MOUSE_INVERT)
            .into_iter()
            .find(|&n| s.view.node(n).state.visible)
            .expect("Invert Mouse In Vehicles shows");
        for (var, text) in [
            (USE_STRAFE_STEERING, "Strafe Steering"),
            (USE_AUTO_RETURN_STEERING, "Steering Auto-Return"),
        ] {
            // The Advanced original stays in the tree, hidden; only the
            // clone shows...
            let nodes = with_var(var);
            assert_eq!(nodes.len(), 2, "{var}: original and clone");
            let visible: Vec<NodeId> = nodes
                .iter()
                .copied()
                .filter(|&n| s.view.node(n).state.visible)
                .collect();
            assert_eq!(visible.len(), 1, "{var}: exactly one checkbox shows");
            // ...and the visible one sits in the Controls pane's Options
            // section, right below Invert Mouse In Vehicles.
            let clone = visible[0];
            assert_eq!(
                s.view.node(clone).parent,
                s.view.node(invert).parent,
                "{var} lands beside Invert Mouse In Vehicles"
            );
            assert!(
                s.view.node(clone).ctrl.position[1] > s.view.node(invert).ctrl.position[1],
                "{var} sits below Invert Mouse In Vehicles"
            );
            assert_eq!(s.view.text_of(clone), text);
            let mut pane = s.view.node(clone).parent.unwrap();
            while s.view.node(pane).ctrl.name.as_deref() != Some("OptControlsPane") {
                pane = s.view.node(pane).parent.expect("a pane above the section");
            }
        }
        // The emptied Advanced section retires with its checkboxes.
        let advanced = find_section(&s.view, "Control Options").expect("the Advanced section");
        assert!(!s.view.node(advanced).state.visible);
    }

    #[test]
    fn steering_toggles_saved_from_the_controls_options_section() {
        let mut prefs = std::collections::BTreeMap::new();
        prefs.insert(USE_STRAFE_STEERING.into(), "1".into());
        let mut ui = Ui::new(
            crate::testing::screens_pack(),
            UiConfig {
                size: (1024, 768),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                prefs,
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        ui.drain_actions();
        let mut s = Options::new(&ui.core);
        let visible_for = |var: &str| -> NodeId {
            s.view
                .walk()
                .find(|&n| {
                    s.view.node(n).state.visible
                        && s.view
                            .node(n)
                            .ctrl
                            .variable
                            .as_deref()
                            .is_some_and(|v| v.eq_ignore_ascii_case(var))
                })
                .expect("a visible steering checkbox")
        };
        // The saved preference shows on the moved checkbox...
        let strafe = visible_for(USE_STRAFE_STEERING);
        assert!(s.view.bool_value(strafe));
        // ...and turning it off saves off. The untouched toggle keeps its
        // native default.
        s.view.set_bool(strafe, false);
        change(&mut s, &mut ui, strafe);
        click(&mut s, "done", &mut ui);
        let saved = saved_prefs(&mut ui);
        assert!(!saved.bool_or(USE_STRAFE_STEERING, true));
        // The untouched toggle saves off; matching the native default may
        // drop the key entirely, so off is its fallback too.
        assert!(!saved.bool_or(USE_AUTO_RETURN_STEERING, false));
    }

    #[test]
    fn mute_in_background_is_an_audio_checkbox_saved_on_done() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptAudioMuteInBackground").unwrap();
        assert!(!s.view.bool_value(n));
        s.view.set_bool(n, true);
        change(&mut s, &mut ui, n);
        click(&mut s, "done", &mut ui);
        assert!(saved_prefs(&mut ui).bool_or(MUTE_IN_BACKGROUND, false));
    }

    fn screenshot_menu_fit(pack: Rc<Pack>) {
        for size in [(400, 300), (1024, 768)] {
            let mut ui = Ui::new(
                pack.clone(),
                UiConfig {
                    size,
                    scale: None,
                    platform: Platform::Windows,
                },
                Settings {
                    binds: Some(vec![]),
                    ..Default::default()
                },
            );
            let mut screen = Options::new(&ui.core);
            screen.pane("AdvGraphics");
            screen.layout(ui.core.logical.0, ui.core.logical.1, &mut ui.core);
            let menu = screen.view.id(SCREENSHOT_FORMAT_MENU).unwrap();
            let section = screen.view.node(menu).parent.unwrap();
            let bounds = screen.view.node(section).rect;
            let rect = screen.view.node(menu).rect;
            assert!(rect.x >= bounds.x && rect.right() <= bounds.right());
            assert!(rect.y >= bounds.y && rect.bottom() <= bounds.bottom());
            let label = screen
                .view
                .node(section)
                .children
                .iter()
                .copied()
                .find(|&n| screen.view.node(n).ctrl.text.as_deref() == Some("Screenshots:"))
                .unwrap();
            assert!(screen.view.node(label).state.visible);
            assert!(screen.view.node(label).rect.right() <= rect.x);
            assert_eq!(screen.view.node(menu).state.items.len(), 2);
        }
    }

    #[test]
    fn screenshot_menu_fits_small_and_normal_options() {
        screenshot_menu_fit(crate::testing::screens_pack());
    }

    #[test]
    #[ignore = "requires generated original UI content; bounded offscreen render, no window"]
    #[cfg(feature = "gpu")]
    fn native_screenshot_menu_fit_and_capture() {
        let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let pack =
            crate::testing::content_pack(&bri_package::testing::pack_dir(&content, "ui_pack"));
        screenshot_menu_fit(pack.clone());
        let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/ui-native-screenshot-format");
        std::fs::create_dir_all(&output).unwrap();
        let gpu = crate::gpu::Headless::new().unwrap();
        let mut renderer = crate::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
        for size in [(400, 300), (1024, 768)] {
            let mut ui = Ui::new(
                pack.clone(),
                UiConfig {
                    size,
                    scale: None,
                    platform: Platform::Windows,
                },
                Settings {
                    binds: Some(vec![]),
                    ..Default::default()
                },
            );
            let mut screen = Options::new(&ui.core);
            screen.pane("AdvGraphics");
            screen.layout(ui.core.logical.0, ui.core.logical.1, &mut ui.core);
            let menu = screen.view.id(SCREENSHOT_FORMAT_MENU).unwrap();
            let mut parent = screen.view.node(menu).parent;
            while let Some(n) = parent {
                if screen.view.node(n).ctrl.class == "GuiScrollCtrl" {
                    for _ in 0..100 {
                        let viewport = screen.view.scroll_content_rect(&pack, n);
                        let rect = screen.view.node(menu).rect;
                        if rect.y >= viewport.y && rect.bottom() <= viewport.bottom() {
                            break;
                        }
                        screen
                            .view
                            .mouse_move(viewport.x + 2, viewport.y + 2, &mut vec![]);
                        assert!(screen.view.wheel(if rect.y < viewport.y { 1 } else { -1 }));
                    }
                    break;
                }
                parent = screen.view.node(n).parent;
            }
            let rect = screen.view.node(menu).rect;
            let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
            let mut events = vec![];
            screen.view.mouse_move(x, y, &mut events);
            screen
                .view
                .mouse_down(MouseButton::Left, x, y, &pack, &mut events);
            screen
                .view
                .mouse_up(MouseButton::Left, x, y, &pack, &mut events);
            assert_eq!(screen.view.open_popup_node(), Some(menu));
            let mut list = DrawList::new(Rect::new(0, 0, ui.core.logical.0, ui.core.logical.1));
            screen.draw(&pack, &mut list, &ui.core);
            let rgba = gpu
                .render_rgba(
                    &mut renderer,
                    &pack,
                    &list,
                    size,
                    ui.scale(),
                    [0.15, 0.15, 0.18, 1.0],
                )
                .unwrap();
            assert!(renderer.missing_textures().next().is_none());
            image::save_buffer(
                output.join(format!("Options-Screenshots-{}x{}.png", size.0, size.1)),
                &rgba,
                size.0,
                size.1,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    #[test]
    #[ignore = "requires generated v20 content"]
    fn native_graphics_panel_offscreen() {
        let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let pack =
            crate::testing::content_pack(&bri_package::testing::pack_dir(&content, "ui_pack"));
        let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/ui-native-graphics");
        std::fs::create_dir_all(&output).unwrap();
        let gpu = crate::gpu::Headless::new().unwrap();
        let mut renderer = crate::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
        for size in [(800, 450), (1280, 720)] {
            let mut ui = Ui::new(
                pack.clone(),
                UiConfig {
                    size,
                    scale: None,
                    platform: Platform::Windows,
                },
                Settings {
                    binds: Some(vec![]),
                    ..Default::default()
                },
            );
            let mut screen = Options::new(&ui.core);
            screen.pane("Graphics");
            screen.layout(ui.core.logical.0, ui.core.logical.1, &mut ui.core);
            let mut list = DrawList::new(Rect::new(0, 0, ui.core.logical.0, ui.core.logical.1));
            screen.draw(&pack, &mut list, &ui.core);
            let rgba = gpu
                .render_rgba(
                    &mut renderer,
                    &pack,
                    &list,
                    size,
                    ui.scale(),
                    [0.15, 0.15, 0.18, 1.0],
                )
                .unwrap();
            assert!(renderer.missing_textures().next().is_none());
            image::save_buffer(
                output.join(format!("Options-Graphics-{}x{}.png", size.0, size.1)),
                &rgba,
                size.0,
                size.1,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    #[test]
    fn screenshot_format_defaults_and_invalid_values_use_jpeg() {
        let mut prefs = Prefs::default();
        assert_eq!(screenshot_format(&prefs), ScreenshotFormat::Jpeg);
        assert_eq!(ScreenshotFormat::Jpeg.extension(), "jpg");
        assert_eq!(ScreenshotFormat::Png.extension(), "png");
        for (text, format) in [
            ("png", ScreenshotFormat::Png),
            (" PNG ", ScreenshotFormat::Png),
            ("jpeg", ScreenshotFormat::Jpeg),
            ("jpg", ScreenshotFormat::Jpeg),
            ("unexpected", ScreenshotFormat::Jpeg),
        ] {
            prefs.set(SCREENSHOT_FORMAT, text);
            assert_eq!(screenshot_format(&prefs), format);
        }
    }

    #[test]
    fn screenshot_format_is_a_labeled_draft_saved_only_on_done() {
        let mut ui = Ui::new(
            crate::testing::screens_pack(),
            UiConfig {
                size: (1024, 768),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        ui.drain_actions();
        let mut screen = Options::new(&ui.core);
        screen.pane("AdvGraphics");
        let menu = screen.view.id(SCREENSHOT_FORMAT_MENU).unwrap();
        assert_eq!(screen.view.selected(menu), Some(0));
        assert!(
            screen
                .view
                .walk()
                .any(
                    |n| screen.view.node(n).ctrl.text.as_deref() == Some("Screenshots:")
                        && screen.view.node(n).state.visible
                )
        );
        screen.view.select(menu, Some(1));
        change(&mut screen, &mut ui, menu);
        assert_eq!(screenshot_format(&ui.core.prefs), ScreenshotFormat::Jpeg);
        screen.on_sleep(&mut ui.core);
        assert!(
            !ui.drain_actions()
                .iter()
                .any(|(_, action)| matches!(action, UiAction::SaveSettings(_)))
        );
        let mut screen = Options::new(&ui.core);
        screen.pane("AdvGraphics");
        let menu = screen.view.id(SCREENSHOT_FORMAT_MENU).unwrap();
        screen.view.select(menu, Some(1));
        let done = screen
            .view
            .by_command("Canvas.popDialog(optionsDlg);")
            .unwrap();
        screen.on_event(
            &ViewEvent {
                node: done,
                kind: EventKind::Click,
            },
            &mut ui.core,
        );
        assert_eq!(
            screenshot_format(&saved_prefs(&mut ui)),
            ScreenshotFormat::Png
        );
        let reopened = Options::new(&ui.core);
        assert_eq!(
            reopened
                .view
                .selected(reopened.view.id(SCREENSHOT_FORMAT_MENU).unwrap()),
            Some(1)
        );
    }

    #[test]
    fn closing_without_done_discards_draft_audio_prefs_and_remaps() {
        let mut ui = fixture();
        let before = ui.core.binds.clone();
        let mut s = Options::new(&ui.core);
        s.on_wake(&mut ui.core);
        assert!(ui.core.options_open);
        let n = s.view.id("OptAudioVolumeMaster").unwrap();
        s.view.set_num(n, 0.25);
        ui.core.binds.force_remap("moveforward", key(Key::Up));
        s.on_sleep(&mut ui.core);
        assert_eq!(ui.core.binds, before);
        assert!(!ui.core.options_open);
        // Opening only asked for the microphones; nothing was saved or played.
        assert_eq!(
            ui.drain_actions()
                .into_iter()
                .map(|(_, a)| a)
                .collect::<Vec<_>>(),
            [UiAction::RefreshVoiceDevices]
        );
        assert_eq!(ui.core.prefs.get("$pref::Audio::masterVolume"), None);
    }
    #[test]
    fn done_commits_supported_values_and_emits_typed_audio() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptAudioVolumeMaster").unwrap();
        s.view.set_num(n, 0.25);
        let n = s.view.id("Opt_MaxChatLines").unwrap();
        s.view.set_text(n, "900");
        // Three controls intentionally share one authored name.
        let n = s
            .view
            .walk()
            .find(|&n| s.view.node(n).ctrl.variable.as_deref() == Some("$pref::HUD::HideBrickBox"))
            .unwrap();
        s.view.set_bool(n, true);
        assert!(!s.view.node(s.view.id("unsupported").unwrap()).state.visible);
        click(&mut s, "done", &mut ui);
        assert_eq!(ui.core.chat.max_lines, 100);
        assert!(ui.core.hud.prefs.hide_brick_box);
        let actions = ui.drain_actions();
        assert!(actions.iter().any(|(_,a)|matches!(a,UiAction::SetVolume{channel,value} if channel=="master" && *value==0.25)));
        assert!(
            actions
                .iter()
                .any(|(_, a)| matches!(a, UiAction::SaveSettings(_)))
        );
        assert!(
            !actions
                .iter()
                .any(|(_, a)| matches!(a, UiAction::ApplyDisplay { .. }))
        );
    }
    #[test]
    fn escape_is_done_as_in_v20() {
        let mut ui = fixture();
        ui.core.push(ScreenId::Options);
        ui.apply(UiUpdate::Maps(vec![]));
        assert_eq!(ui.top_id(), ScreenId::Options);
        ui.core.binds.force_remap("moveforward", key(Key::Up));
        ui.handle_input(InputEvent::KeyDown {
            key: Key::Escape,
            mods: Modifiers::NONE,
            repeat: false,
        });
        assert!(!ui.is_open(ScreenId::Options));
        assert_eq!(ui.core.binds.binding_of("moveforward"), Some(key(Key::Up)));
        assert!(
            ui.drain_actions()
                .iter()
                .any(|(_, a)| matches!(a, UiAction::SaveSettings(_)))
        );
    }
    #[test]
    fn clear_all_confirms_then_unbinds_only_remappable_controls() {
        let mut ui = fixture();
        ui.core.binds.bind(key(Key::F(9)), "toggleConsole");
        let mut s = Options::new(&ui.core);
        click(&mut s, "clear", &mut ui);
        ui.apply(UiUpdate::Maps(vec![]));
        assert_eq!(ui.top_id(), ScreenId::MessageBox);
        assert!(ui.core.binds.binding_of("moveforward").is_some());
        ui.handle_input(InputEvent::KeyDown {
            key: Key::Return,
            mods: Modifiers::NONE,
            repeat: false,
        });
        assert!(!ui.is_open(ScreenId::MessageBox));
        assert_eq!(ui.core.binds.binding_of("moveforward"), None);
        assert_eq!(ui.core.binds.binding_of("movebackward"), None);
        assert_eq!(
            ui.core.binds.binding_of("toggleConsole"),
            Some(key(Key::F(9)))
        );
    }
    #[test]
    fn chat_size_radio_restyles_example_and_saves_on_done() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let four = s.view.id("OPT_ChatSize4").unwrap();
        assert!(s.view.bool_value(four), "v20 default chat size is 4");
        click(&mut s, "OPT_ChatSize2", &mut ui);
        assert!(s.view.bool_value(s.view.id("OPT_ChatSize2").unwrap()));
        assert_eq!(ui.core.prefs.get(CHAT_SIZE), None);
        click(&mut s, "done", &mut ui);
        assert_eq!(chat_size(&ui.core.prefs), 2);
    }
    #[test]
    fn graphics_filters_shadows_and_anti_aliasing_save_on_done() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        assert!(
            s.view.bool_value(s.view.id("OPT_ShadowQuality0").unwrap()),
            "v20 default shadow quality is Best"
        );
        for pref in ["$pref::OpenGL::textureTrilinear", ANTI_ALIASING] {
            let n = audio_node(&s, pref);
            assert!(
                s.view.node(n).state.visible && s.view.bool_value(n),
                "{pref}"
            );
        }
        let sharp = audio_node(&s, "$pref::OpenGL::useGLNearest");
        assert!(s.view.node(sharp).state.visible && !s.view.bool_value(sharp));
        let bricks = audio_node(&s, BRICK_SHADOWS);
        assert!(s.view.node(bricks).state.visible && !s.view.bool_value(bricks));
        toggle_audio(&mut s, &mut ui, BRICK_SHADOWS, true);
        toggle_audio(&mut s, &mut ui, ANTI_ALIASING, false);
        toggle_audio(&mut s, &mut ui, "$pref::OpenGL::useGLNearest", true);
        s.slider("SliderGraphicsAnisotropy", 0.5);
        click(&mut s, "OPT_ShadowQuality3", &mut ui);
        assert_eq!(ui.core.prefs.get(SHADOW_QUALITY), None);
        click(&mut s, "done", &mut ui);
        let p = &ui.core.prefs;
        assert_eq!(p.i64_or(SHADOW_QUALITY, 0), 3);
        assert!(!p.bool_or(ANTI_ALIASING, true));
        assert!(p.bool_or(BRICK_SHADOWS, false));
        assert!(p.bool_or("$pref::OpenGL::useGLNearest", false));
        assert!(p.bool_or("$pref::OpenGL::textureTrilinear", false));
        assert_eq!(p.f32_or(ANISOTROPY, 0.0), 0.5);
    }
    #[test]
    fn physics_quality_picks_the_debris_limit_and_the_console_any_other() {
        let mut ui = fixture();
        // A player who never chose: High, as v20's default.
        assert_eq!(debris_limit(&ui.core.prefs), PHYSICS_LIMITS[1] as usize);
        let mut s = Options::new(&ui.core);
        let radio = |s: &Options, q: usize| {
            s.view
                .bool_value(s.view.id(&format!("{PHYSICS_RADIO}{q}")).unwrap())
        };
        assert!(radio(&s, 1) && !radio(&s, 0));
        assert!(
            s.view
                .node(s.view.id("OPT_PhysicsQuality0").unwrap())
                .state
                .visible
        );
        click(&mut s, "OPT_PhysicsQuality0", &mut ui);
        assert!(radio(&s, 0) && !radio(&s, 1));
        assert!(!ui.core.prefs.is_set(MAX_BRICKS), "only Done saves");
        click(&mut s, "done", &mut ui);
        assert_eq!(debris_limit(&ui.core.prefs), PHYSICS_LIMITS[0] as usize);
        assert_eq!(ui.core.prefs.i64_or(PHYSICS_QUALITY, 1), 0);
        // Off: no debris at all.
        let mut s = Options::new(&ui.core);
        click(&mut s, "OPT_PhysicsQuality4", &mut ui);
        click(&mut s, "done", &mut ui);
        assert_eq!(debris_limit(&ui.core.prefs), 0);
        // A console value matches no radio, and reopening Options keeps it.
        ui.core.prefs.set(MAX_BRICKS, "300");
        let mut s = Options::new(&ui.core);
        assert!((0..5).all(|q| {
            s.view
                .id(&format!("{PHYSICS_RADIO}{q}"))
                .is_none_or(|n| !s.view.bool_value(n))
        }));
        click(&mut s, "done", &mut ui);
        assert_eq!(debris_limit(&ui.core.prefs), 300);
        ui.core.prefs.set(MAX_BRICKS, "100000");
        assert_eq!(debris_limit(&ui.core.prefs), MAX_BRICKS_RANGE.1 as usize);
    }
    #[test]
    fn fov_slider_sits_right_of_its_label_and_saves_whole_degrees() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id(FOV_SLIDER).unwrap();
        assert!(s.view.node(n).state.visible);
        assert_eq!(s.view.num(n), 90.0, "v20 default");
        let label = s.view.by_text("GuiTextCtrl", "FOV:").unwrap();
        assert!(s.view.node(label).state.visible);
        assert!(labels(&s.view.node(label).ctrl, &s.view.node(n).ctrl));
        s.view.set_num(n, 101.6);
        click(&mut s, "done", &mut ui);
        assert_eq!(ui.core.prefs.get(DEFAULT_FOV), Some("102"));
        ui.core.prefs.set(DEFAULT_FOV, "500");
        assert_eq!(default_fov(&ui.core.prefs), FOV_RANGE.1);
    }
    #[test]
    fn resolution_list_follows_the_fullscreen_toggle_and_the_monitor() {
        let mut ui = fixture();
        ui.core.display_modes = Some(DisplayModes {
            native: (1920, 1080),
            windowed: vec![(800, 600), (1280, 720)],
        });
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptGraphicsResolutionMenu").unwrap();
        assert_eq!(s.resolutions, vec![(800, 600), (1280, 720)]);
        toggle_audio(&mut s, &mut ui, FULLSCREEN, true);
        assert_eq!(s.resolutions, vec![(1920, 1080)]);
        assert_eq!(s.view.selected(n), Some(0));
        toggle_audio(&mut s, &mut ui, FULLSCREEN, false);
        assert_eq!(s.view.selected(n), Some(1));
        s.view.select(n, Some(0));
        toggle_audio(&mut s, &mut ui, FULLSCREEN, true);
        toggle_audio(&mut s, &mut ui, FULLSCREEN, false);
        assert_eq!(s.selected_display().resolution, (1280, 720));
        let fallback = resolution_list(None, true, (1000, 700));
        assert!(fallback.contains(&(1000, 700)) && fallback.contains(&(1280, 1024)));
    }
    #[test]
    fn a_five_by_four_window_size_remains_selectable() {
        let mut ui = fixture();
        ui.core.display_modes = Some(DisplayModes {
            native: (1920, 1080),
            windowed: vec![(800, 600), (1280, 720), (1280, 1024)],
        });
        let mut screen = Options::new(&ui.core);
        let menu = screen.view.id("OptGraphicsResolutionMenu").unwrap();
        let index = screen
            .resolutions
            .iter()
            .position(|size| *size == (1280, 1024))
            .unwrap();
        screen.view.select(menu, Some(index as i64));
        assert_eq!(screen.selected_display().resolution, (1280, 1024));
        click(&mut screen, "apply", &mut ui);
        assert!(matches!(
            ui.drain_actions().first(),
            Some((
                _,
                UiAction::ApplyDisplay {
                    resolution: (1280, 1024),
                    fullscreen: false,
                    ..
                }
            ))
        ));
    }
    #[test]
    fn display_rejection_does_not_commit_then_success_retains_applied_boundary() {
        let mut ui = fixture();
        let mut s = Options::new(&ui.core);
        let n = s.view.id("OptGraphicsResolutionMenu").unwrap();
        let i = s
            .resolutions
            .iter()
            .position(|r| *r == (1280, 720))
            .unwrap();
        s.view.select(n, Some(i as i64));
        click(&mut s, "apply", &mut ui);
        let actions = ui.drain_actions();
        let (id, a) = actions.first().unwrap();
        assert!(matches!(
            a,
            UiAction::ApplyDisplay {
                resolution: (1280, 720),
                ..
            }
        ));
        assert_eq!(ui.core.prefs.get(RESOLUTION), Some("640 480 32"));
        assert!(s.on_result(*id, None, &Err("unsupported mode".into()), &mut ui.core));
        assert!(ui.drain_actions().is_empty());
        assert_eq!(ui.core.prefs.get(RESOLUTION), Some("640 480 32"));
        click(&mut s, "apply", &mut ui);
        let id = ui.drain_actions()[0].0;
        assert!(s.on_result(id, None, &Ok(()), &mut ui.core));
        assert_eq!(ui.core.prefs.get(RESOLUTION), Some("1280 720 32"));
        s.on_sleep(&mut ui.core);
        assert_eq!(ui.core.prefs.get(RESOLUTION), Some("1280 720 32"));
    }
    #[test]
    fn invalid_numbers_do_not_emit_settings_and_do_not_overwrite_concurrent_prefs() {
        let mut ui = fixture();
        ui.core.prefs.set("$pref::Avatar::Hat", "1");
        let mut s = Options::new(&ui.core);
        ui.core.prefs.set("$pref::Avatar::Hat", "3");
        let n = s.view.id("Opt_ChatLineTime").unwrap();
        s.view.set_text(n, "not a number");
        click(&mut s, "done", &mut ui);
        assert!(ui.drain_actions().is_empty());
        s.view.set_text(n, "6500");
        click(&mut s, "done", &mut ui);
        assert_eq!(ui.core.prefs.get("$pref::Avatar::Hat"), Some("3"));
    }
    #[test]
    fn remap_conflict_decline_confirm_clear_and_reserved_inputs() {
        let mut ui = fixture();
        ui.core.remap_target = Some(0);
        let mut r = Remap::new(&ui.core);
        r.capture(key(Key::Letter('s')), &mut ui.core);
        assert!(r.conflict.is_some());
        assert_eq!(
            ui.core.binds.binding_of("moveforward"),
            Some(key(Key::Letter('w')))
        );
        r.capture(key(Key::Letter('n')), &mut ui.core);
        assert!(r.conflict.is_none());
        r.capture(key(Key::Letter('s')), &mut ui.core);
        r.capture(key(Key::Return), &mut ui.core);
        assert_eq!(
            ui.core.binds.binding_of("moveforward"),
            Some(key(Key::Letter('s')))
        );
        assert_eq!(ui.core.binds.binding_of("movebackward"), None);
        ui.core.remap_target = Some(0);
        let mut r = Remap::new(&ui.core);
        ui.core.globals.bind(key(Key::F(1)), "help");
        r.capture(key(Key::F(1)), &mut ui.core);
        assert_eq!(
            ui.core.binds.binding_of("moveforward"),
            Some(key(Key::Letter('s')))
        );
        r.capture(key(Key::Backspace), &mut ui.core);
        assert_eq!(ui.core.binds.binding_of("moveforward"), None);
    }
    #[test]
    fn manager_captures_mouse_wheel_and_reserved_keys_before_globals() {
        let mut ui = fixture();
        ui.core.remap_target = Some(0);
        ui.core.remap_all = true;
        ui.core.push(ScreenId::Remap);
        // A model update flushes the stack; no desktop input or window exists.
        ui.apply(UiUpdate::Maps(vec![]));
        ui.core.globals.bind(key(Key::F(1)), "toggleConsole");
        ui.handle_input(InputEvent::KeyDown {
            key: Key::F(1),
            mods: Modifiers::NONE,
            repeat: false,
        });
        assert!(ui.drain_actions().is_empty());
        ui.handle_input(InputEvent::MouseDown {
            button: MouseButton::Right,
            x: 200.0,
            y: 200.0,
        });
        assert_eq!(
            ui.core.binds.binding_of("moveforward"),
            Some(BindInput::Mouse(MouseButton::Right))
        );
        assert_eq!(ui.top_id(), ScreenId::Remap);
        ui.handle_input(InputEvent::Wheel { delta: 1.0 });
        assert_eq!(
            ui.core.binds.binding_of("movebackward"),
            Some(BindInput::Wheel)
        );
        assert!(!ui.is_open(ScreenId::Remap));
    }

    /// Every options pane, a remap conflict, save/load and the player list
    /// drawn on `pack` and rendered offscreen; PNGs go to `output` when
    /// given.
    #[cfg(feature = "gpu")]
    fn options_save_players_offscreen(pack: Rc<Pack>, output: Option<&std::path::Path>) {
        let mut ui = fixture();
        ui.core.pack = pack.clone();
        ui.core.remap = crate::binds::remap_entries(&pack.data.data);
        ui.core.remap_commands = ui.core.remap.iter().map(|r| r.command.clone()).collect();
        ui.core.prefs = Prefs::new(&pack.data.data.prefs, &Default::default());
        ui.core.save_context = Some(("Bedroom".into(), crate::api::IconRef::None));
        ui.core.save_maps = vec!["Bedroom".into()];
        ui.core.save_files = vec![crate::api::SaveFileInfo {
            name: "Test.world.json".into(),
            map: "Bedroom".into(),
            modified: "2026-09-26".into(),
            description: "Native save test".into(),
            brick_count: Some(42),
            damaged: false,
        }];
        let gpu = crate::gpu::Headless::new().unwrap();
        let mut renderer = crate::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
        let mut render = |name: &str, screen: &mut dyn Screen, core: &mut Core| {
            screen.layout(640, 480, core);
            let mut dl = DrawList::new(Rect::new(0, 0, 640, 480));
            screen.draw(&pack, &mut dl, core);
            assert!(dl.glyph_count() > 20, "{name}");
            let rgba = gpu
                .render_rgba(
                    &mut renderer,
                    &pack,
                    &dl,
                    (640, 480),
                    1.0,
                    [0.12, 0.12, 0.15, 1.0],
                )
                .unwrap();
            assert_eq!(rgba.len(), 640 * 480 * 4);
            if let Some(output) = output {
                image::save_buffer(
                    output.join(format!("{name}.png")),
                    &rgba,
                    640,
                    480,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        };
        let mut options = Options::new(&ui.core);
        for pane in ["Graphics", "Controls", "Audio", "Network", "AdvGraphics"] {
            options.pane(pane);
            render(&format!("options-{pane}"), &mut options, &mut ui.core);
        }
        ui.core.remap_target = Some(0);
        let mut remap = Remap::new(&ui.core);
        remap.capture(key(Key::Letter('s')), &mut ui.core);
        render("remap-conflict", &mut remap, &mut ui.core);
        for id in [ScreenId::SaveBricks, ScreenId::LoadBricks] {
            let mut screen = crate::screens::saveload::SaveLoad::new(id, &ui.core);
            render(&format!("{id:?}"), &mut screen, &mut ui.core);
        }
        let mut players = crate::screens::players::Players::new(&ui.core);
        render("players", &mut players, &mut ui.core);
    }

    #[test]
    #[cfg(feature = "gpu")]
    fn options_save_players_offscreen_synthetic() {
        let mut data = fixture().core.pack.data.clone();
        crate::testing::add_dialogs(&mut data);
        options_save_players_offscreen(crate::testing::pack(data), None);
    }

    #[test]
    #[cfg(feature = "gpu")]
    #[ignore = "requires generated v20 content"]
    fn authored_options_save_players_offscreen() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = std::env::var_os("BRI_CONTENT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| root.join("content"));
        let pack =
            Rc::new(Pack::load(&bri_package::testing::pack_dir(&content, "ui_pack")).unwrap());
        let output = root.join("artifacts/ui-native-dialogs");
        std::fs::create_dir_all(&output).unwrap();
        options_save_players_offscreen(pack, Some(&output));
    }

    #[test]
    fn control_profile_tabs_edit_their_own_bindings_and_mouse_settings() {
        use bri_content::controls::{LayerDef, LayerWhen, ProfileDef};
        let mut ui = fixture();
        ui.set_profile_defs(vec![ProfileDef {
            id: "aa".into(),
            name: "Arena Assault".into(),
            inherit: true,
            player_types: vec!["soldier".into()],
            layers: vec![LayerDef {
                id: "aircraft".into(),
                name: None,
                when: LayerWhen::MouseDriver,
                invert_mouse: Some(true),
                mouse_sensitivity: None,
            }],
            invert_mouse: None,
            vehicle_invert_mouse: None,
            mouse_sensitivity: Some(1.0),
        }]);
        ui.set_package_binds(vec![crate::api::PackageBind {
            division: "Arena Assault".into(),
            name: "Sprint".into(),
            package: "aa".into(),
            command: "sprint".into(),
            key: Some("lshift".into()),
            mouse: None,
            profile: "aa".into(),
            stock: None,
            hold: true,
            alt_key: None,
            screen: None,
            layer: String::new(),
        }]);
        let blockland = ui.core.binds.clone();
        let mut s = Options::new(&ui.core);
        // One entry per game; the Blockland one lists Blockland's own.
        assert!(s.game.is_some());
        let list = s.view.id("OptRemapList").unwrap();
        s.refresh_binds(&ui.core);
        assert!(
            s.view
                .node(list)
                .state
                .items
                .iter()
                .all(|(t, _)| !t.contains("Sprint"))
        );
        s.pick_game(&mut ui.core, 1);
        assert_eq!(ui.core.profiles.viewed, "aa");
        let layer_menu = s.view.id(LAYER_MENU).unwrap();
        assert!(
            s.view.node(layer_menu).state.visible,
            "the layer menu appears"
        );
        assert!(
            s.view
                .node(list)
                .state
                .items
                .iter()
                .any(|(t, _)| t.starts_with("Sprint	LSHIFT")),
            "{:?}",
            s.view.node(list).state.items
        );
        // The mouse sensitivity here is the profile's, kept apart.
        let slider = s.view.id("SliderControlsMouseSensitivity").unwrap();
        assert_eq!(s.view.num(slider), 1.0);
        s.view.set_num(slider, 0.3);
        // The vehicle layer takes its own invert.
        s.pick_layer(&mut ui.core, 1);
        assert_eq!(s.scope_layer.as_deref(), Some("aircraft"));
        let inv = s.view.id("OptVehicleInvert").unwrap();
        assert!(s.view.bool_value(inv), "the layer's declared invert");
        s.view.set_bool(inv, false);
        s.pick_game(&mut ui.core, 0);
        assert_eq!(ui.core.profiles.viewed, "blockland");
        click(&mut s, "done", &mut ui);
        let saved = ui
            .drain_actions()
            .into_iter()
            .find_map(|(_, a)| match a {
                UiAction::SaveSettings(s) => Some(s),
                _ => None,
            })
            .expect("Done saves settings");
        let prefs = Prefs::new(&Default::default(), &saved.prefs);
        assert_eq!(prefs.f32_or(&profiles::sensitivity_pref("aa"), 0.0), 0.3);
        assert!(!prefs.bool_or(
            &profiles::pref_key("aa", Some("aircraft"), "MouseInvert"),
            true
        ));
        // The player's own Blockland sensitivity was not touched.
        assert_eq!(mouse_sensitivity(&prefs), 0.75);
        assert_eq!(saved.binds, Some(blockland.entries));
        assert!(saved.profile_binds.contains_key("aa"));
    }
}
