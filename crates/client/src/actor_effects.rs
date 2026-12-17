//! Cosmetic player and vehicle effects: emote, pain and burn images on the
//! head (their original image state emitters), jet exhaust, vehicle burning,
//! water splashes, vehicle weapon smoke, `serverCmdLight` player lights, admin
//! teleports and camera orbs. Driven by reliable presentation
//! cues and the presented poses; no gameplay authority.
use anyhow::Result;
use bri_console::Clamp;
use bri_fx_runtime::{
    BlendMode, EffectHandle, EffectsLimits, EffectsPack, EffectsWorld, Recolor, SourceOptions,
    SourceTransform, StopMode,
};
use bri_sim::presentation::{Cue, CueKind};
use glam::{Mat4, Quat, Vec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const MAX_MESSAGES: usize = 64;
const TICK_SECONDS: f32 = 1.0 / bri_weapons::TICK_HZ as f32;
const JET_EMITTER: &str = "v20/emitter/playerjetemitter";
/// `PlayerStandardArmor.jetGroundEmitter`; every stock jetting type inherits it.
const JET_GROUND_EMITTER: &str = "v20/emitter/playerjetgroundemitter";
/// `PlayerStandardArmor.jetGroundDistance`.
pub const JET_GROUND_DISTANCE: f32 = 4.0;
/// How far above the surface the dust starts (blocklandv20.exe 0x711fb0).
pub const JET_GROUND_LIFT: f32 = 0.1;
/// `cameraImage`: its two states re-emit CameraEmitterA every 50 ms, so the
/// admin camera glows for as long as it is mounted.
const CAMERA_EMITTER: &str = "v20/emitter/cameraemittera";
/// PlayerTeleportExplosion: `emitter[0]` for its 150 ms `lifetimeMS`.
const TELEPORT_BURST: &str = "v20/emitter/playerteleportemittera";
const TELEPORT_BURST_SECONDS: f32 = 0.15;
/// `$BackSlot`, where PlayerTeleportImage mounts.
const BACK_SLOT: u32 = 2;
/// `vehicleSplash` (SplashData): its two finite emitters.
const VEHICLE_SPLASH: [&str; 2] = [
    "v20/emitter/vehiclesplashemitter",
    "v20/emitter/vehiclesplashmistemitter",
];

/// `PlayerStandardArmor.splashEmitter[0..1]`: the froth `Player::updateFroth`
/// emits where the surface crosses a moving player's body.
const PLAYER_FROTH: [&str; 2] = [
    "v20/emitter/playerfoamdropletsemitter",
    "v20/emitter/playerfoamemitter",
];
/// `splashEmitter[2]`, emitted at the body for `bubbleEmitTime` after a splash.
const PLAYER_BUBBLES: &str = "v20/emitter/playerbubbleemitter";
/// `PlayerSplash`'s expanding rings, which the effects importer converts from
/// `SplashData` into a finite emitter of ring particles.
const PLAYER_SPLASH_RING: &str = "v20/emitter/playersplash";
/// `serverCmdLight`'s `PlayerLight` fxLight: its point light and corona flare.
const PLAYER_LIGHT: &str = "v20/light/playerlight";

/// One player's light this frame: where v20's attached fxLight sits (the
/// player's mount point 1, `getRenderMountTransform(1)`) and whether the
/// camera has line of sight to its flare.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerLight {
    pub actor: u64,
    pub position: Vec3,
    pub flare_visible: bool,
}

/// Where an image or emitter is attached this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Anchor {
    /// A player's `Mount<n>` node.
    Actor { actor: u64, mount: u32 },
    /// A vehicle weapon's muzzle, emitting along the barrel.
    Muzzle { vehicle: u64 },
    /// A vehicle's body, emitting upward.
    Vehicle { vehicle: u64 },
}

/// An image slot: `Player::emote` and `Player::burn` share slot 3, so a new
/// emote replaces the flames; vehicle images are keyed by their datablock.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Player(u64),
    Vehicle(u64, String),
}

#[derive(Clone, Debug, Default)]
pub struct Diagnostics {
    pub started_images: u64,
    pub missing: u64,
    pub capacity_rejections: u64,
    pub messages: BTreeSet<String>,
}

struct Source {
    emitter: String,
    handle: EffectHandle,
    expires: f32,
}

/// One mounted image stepping through its original states.
struct Playback {
    anchor: Anchor,
    image: bri_weapons::Image,
    state: usize,
    left: f32,
    clock: f32,
    /// `Player::burn` time; the burn image loops until `clearBurn`.
    until: Option<f32>,
    finished: bool,
    sources: Vec<Source>,
    pending: Vec<(String, f32)>,
}

/// A player's liquid emitters: froth at the surface, bubbles after a splash.
#[derive(Default)]
struct Froth {
    foam: [Option<EffectHandle>; 2],
    bubbles: Option<EffectHandle>,
    /// `mBubbleEmitterTime` left under `bubbleEmitTime`.
    bubble_left: f32,
}

/// One wheel's tire emitter this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct TireSpray {
    pub vehicle: u64,
    pub wheel: usize,
    /// Native emitter id of the datablock's `tireEmitter`.
    pub emitter: String,
    /// Where the tire meets the ground.
    pub position: Vec3,
    /// Seconds of emitter time per second; zero stops the spray.
    pub rate: f32,
}

/// `WheeledVehicle::advanceTime` (blocklandv20.exe 0x571c60): moving faster
/// than 1, every wheel on the ground runs its `tireEmitter` at its contact
/// point for `dt × speed / maxWheelSpeed` of emitter time, straight up.
pub fn tire_sprays(
    vehicle: u64,
    d: &bri_vehicles::Definition,
    frame: &crate::vehicles::VehicleFrame,
) -> Vec<TireSpray> {
    let Some(name) = d
        .authored
        .get("tireemitter")
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
    else {
        return Vec::new();
    };
    let emitter = format!("v20/emitter/{}", name.to_ascii_lowercase());
    let speed = frame.velocity.length();
    let rate = if speed > 1.0 && d.max_speed > 0.0 {
        speed / d.max_speed
    } else {
        0.0
    };
    d.wheels
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let suspension = frame
                .wheel_suspension
                .get(i)
                .copied()
                .unwrap_or(w.rest_length);
            let hub = Vec3::from(w.position) - Vec3::Y * (suspension + w.radius);
            let touching = frame.wheel_contact.get(i).copied().unwrap_or(false);
            TireSpray {
                vehicle,
                wheel: i,
                emitter: emitter.clone(),
                position: frame.position + frame.rotation * hub,
                rate: if touching { rate } else { 0.0 },
            }
        })
        .collect()
}

/// How hard wheel `wheel` of `d` skids right now, 0 when the tyre grips:
/// the vehicle's presented slide against the wheel, run through the
/// skid's `strength` - across the wheel's steered axle, and along the
/// wheel's rolling direction, the difference between the speed its spin
/// would carry and the speed the vehicle travels. Whichever of the two
/// slides harder is the slide, so a sideways drift squeals as before
/// and a locking brake or a wheelspin squeals too. Every client derives
/// it the same way from the presented motion, so the smoke, the squeal
/// and the streaks all see the same slide with nothing on the wire.
pub fn skid_strength(
    d: &bri_vehicles::Definition,
    frame: &crate::vehicles::VehicleFrame,
    wheel: usize,
) -> f32 {
    let w = &d.wheels[wheel];
    let turn = frame.rotation * Quat::from_rotation_y(-w.steer_angle(frame.steering));
    let axle = turn * Vec3::X;
    let across = frame.velocity.dot(axle).abs();
    // The physics reads the slide along the wheel against the surface's
    // normal crossed with the axle; on presented level ground that is
    // world up. Only a pose carrying a live tyre state reads the length
    // of it: a locking wheel's spin lags the ground and a wheelspin's
    // outruns it, both a slide; without one, the axle's alone.
    let slide = frame
        .wheel_spin
        .get(wheel)
        .filter(|spin| spin.is_finite())
        .map_or(across, |spin| {
            let along = Vec3::Y.cross(axle).normalize_or_zero();
            across.max((spin * w.radius - frame.velocity.dot(along)).abs())
        });
    d.skid.as_ref().map_or(0.0, |skid| skid.strength(slide))
}

/// A vehicle's sliding tyres this frame (`Definition::skid`): a spray at
/// each grounded wheel whose contact slides - across its axle or along
/// its roll - faster than `min_slip`, run harder the harder it slides,
/// and the hardest slide of any wheel (0 when none skids) for the
/// squeal. A skid's `wheel` counts on from the vehicle's wheels, so it
/// runs beside the wheel's own spray.
pub fn tire_skids(
    vehicle: u64,
    d: &bri_vehicles::Definition,
    frame: &crate::vehicles::VehicleFrame,
) -> (Vec<TireSpray>, f32) {
    let Some(skid) = d.skid.as_ref() else {
        return (Vec::new(), 0.0);
    };
    let mut sprays = Vec::new();
    let mut hardest = 0.0f32;
    for (i, w) in d.wheels.iter().enumerate() {
        if !frame.wheel_contact.get(i).copied().unwrap_or(false) {
            continue;
        }
        let strength = skid_strength(d, frame, i);
        if strength <= 0.0 {
            continue;
        }
        hardest = hardest.max(strength);
        if let Some(emitter) = &skid.emitter {
            let suspension = frame
                .wheel_suspension
                .get(i)
                .copied()
                .unwrap_or(w.rest_length);
            let hub = Vec3::from(w.position) - Vec3::Y * (suspension + w.radius);
            sprays.push(TireSpray {
                vehicle,
                wheel: d.wheels.len() + i,
                emitter: emitter.clone(),
                position: frame.position + frame.rotation * hub,
                rate: strength,
            });
        }
    }
    (sprays, hardest)
}

/// One vehicle trail emitting this frame.
#[derive(Clone, Debug)]
pub struct TrailSource {
    pub vehicle: u64,
    /// Index into the definition's `trails`.
    pub trail: usize,
    pub emitter: String,
    pub transform: SourceTransform,
}

/// The vehicle's trails whose speed range holds its presented speed, placed
/// at their nodes. v20's scripts mount the emitting image on a timer
/// (`contrailCheck` every 2 s); a trail here starts and stops the frame the
/// speed crosses, as speed-switched animation threads do. The image
/// emitter is handed the vehicle's velocity (`ShapeBase::updateImageState`).
pub fn vehicle_trails(
    vehicle: u64,
    d: &bri_vehicles::Definition,
    frame: &crate::vehicles::VehicleFrame,
) -> Vec<TrailSource> {
    let speed = frame.velocity.length();
    d.trails
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            if let Some(wheel) = t.contact_wheel {
                let up = frame.rotation * Vec3::Y;
                frame.wheel_contact.get(wheel).copied().unwrap_or(false)
                    && t.matches((frame.velocity - up * frame.velocity.dot(up)).length())
            } else {
                t.matches(speed)
            }
        })
        .map(|(i, t)| TrailSource {
            vehicle,
            trail: i,
            emitter: t.emitter.clone(),
            transform: SourceTransform {
                position: frame.position + frame.rotation * Vec3::from(t.transform.position),
                rotation: (frame.rotation * Quat::from_array(t.transform.rotation)).normalize(),
                velocity: frame.velocity,
            },
        })
        .filter(|t| t.transform.position.is_finite() && t.transform.rotation.is_finite())
        .collect()
}

/// The effects pack with every vehicle's own particles and emitters
/// (`Definition::effects`) added, for its trails. An id already in the pack
/// keeps the pack's definition; a particle whose texture the pack lacks is
/// left out with the emitters that use it. Returns notes for what was left
/// out.
pub fn with_vehicle_effects(
    pack: Arc<EffectsPack>,
    vehicles: &bri_vehicles::Pack,
) -> Result<(Arc<EffectsPack>, Vec<String>)> {
    let mut library = pack.library.clone();
    let mut notes = Vec::new();
    let mut added = false;
    for d in &vehicles.definitions {
        for p in &d.effects.particles {
            if library.particles.iter().any(|q| q.id == p.id) {
                continue;
            }
            if !library.textures.contains_key(&p.texture) {
                notes.push(format!(
                    "{}: particle {} draws {}, which the effects pack lacks",
                    d.id, p.id, p.texture
                ));
                continue;
            }
            library.particles.push(p.clone());
            added = true;
        }
        for e in &d.effects.emitters {
            if library.emitters.iter().any(|x| x.id == e.id) {
                continue;
            }
            if !e
                .particles
                .iter()
                .all(|p| library.particles.iter().any(|q| &q.id == p))
            {
                notes.push(format!("{}: emitter {} lacks a particle", d.id, e.id));
                continue;
            }
            library.emitters.push(e.clone());
            added = true;
        }
    }
    if !added {
        return Ok((pack, notes));
    }
    let textures = pack
        .textures
        .iter()
        .map(|t| bri_fx_runtime::pack::TextureImage {
            id: t.id.clone(),
            width: t.width,
            height: t.height,
            rgba: t.rgba.clone(),
        })
        .collect();
    Ok((
        EffectsPack::from_parts(library, pack.manifest.clone(), textures)?,
        notes,
    ))
}

/// One foot's jet ground dust this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JetDust {
    pub actor: u64,
    pub foot: u8,
    /// Where the dust starts: the surface lifted along its normal.
    pub position: Vec3,
    /// The surface normal, the dust's ejection axis.
    pub normal: Vec3,
    /// Seconds of emitter time per second.
    pub rate: f32,
}

/// `Player::updateJetEffects` (blocklandv20.exe 0x5ad1b0): while jetting,
/// each foot (`LFoot`, `RFoot`) casts `jetGroundDistance` along its exhaust
/// axis against the static world. On a hit, `jetGroundEmitter` runs at the
/// hit point lifted 0.1 along the normal, ejecting along the normal, for
/// `dt * (distance - d) / distance` of emitter time, where `d` runs from the
/// foot to that lifted point: full rate at the ground, none at 4 units.
/// `hit` is the cast's (distance, normal) along `axis` from `origin`.
pub fn jet_dust(
    actor: u64,
    foot: u8,
    origin: Vec3,
    axis: Vec3,
    hit: Option<(f32, Vec3)>,
) -> Option<JetDust> {
    let (distance, normal) = hit?;
    let normal = normal.try_normalize()?;
    let position = origin + axis * distance + normal * JET_GROUND_LIFT;
    let rate = (JET_GROUND_DISTANCE - origin.distance(position)) / JET_GROUND_DISTANCE;
    (rate > 0.0 && position.is_finite()).then_some(JetDust {
        actor,
        foot,
        position,
        normal,
        rate: rate.min(1.0),
    })
}

/// A presented player for liquid effects.
#[derive(Clone, Copy, Debug)]
pub struct Swimmer {
    pub actor: u64,
    pub feet: Vec3,
    pub height: f32,
    pub velocity: Vec3,
}

/// Blockland's liquid colour override on player splash emitters: the
/// `waterColor` at full alpha fading to clear, blending by the colour's alpha.
fn liquid_options(color: [f32; 4]) -> SourceOptions {
    let [r, g, b, _] = color;
    SourceOptions {
        colors: Some([
            [r, g, b, 1.0],
            [r, g, b, 1.0],
            [r, g, b, 0.0],
            [r, g, b, 0.0],
        ]),
        recolor: Some(Recolor {
            rgb: [r, g, b],
            blend: Some(if bri_sim::water::tint_blends_alpha(color) {
                BlendMode::Alpha
            } else {
                BlendMode::Additive
            }),
        }),
        ..Default::default()
    }
}

/// A shot this client saw fired since the last frame ([`new_shots`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeenShot {
    pub actor: u64,
    pub hand: u8,
    /// Where it left, for a projectile; a hitscan shot leaves the hand's
    /// muzzle, which the caller draws.
    pub from: Option<Vec3>,
}

/// Every hand that shot since the last frame, once each, from what this
/// client already sees: hitscan `tracers` (actor, hand) and any projectile
/// newer than `seen`, the newest id looked at (None before the first view,
/// so whatever is already flying on joining is not a shot). A projectile is
/// the first hand's shot.
pub fn new_shots(
    tracers: &[(u64, u8)],
    seen: &mut Option<u64>,
    weapons: &bri_sim::session::WeaponView,
) -> Vec<SeenShot> {
    let mut shots: Vec<SeenShot> = vec![];
    let mut add = |shot: SeenShot| {
        if shot.hand < 2
            && shots.len() < 64
            && !shots
                .iter()
                .any(|s| s.actor == shot.actor && s.hand == shot.hand)
        {
            shots.push(shot);
        }
    };
    for &(actor, hand) in tracers {
        add(SeenShot {
            actor,
            hand,
            from: None,
        });
    }
    if let Some(last) = *seen {
        for p in weapons.fired().filter(|p| p.id > last) {
            add(SeenShot {
                actor: p.source.0,
                hand: 0,
                from: Some(p.origin),
            });
        }
    }
    let newest = weapons.fired().map(|p| p.id).max().unwrap_or(0);
    *seen = Some(seen.unwrap_or(0).max(newest));
    shots
}
/// An explosion's `CameraShake`, amplitude fixed on first sight of the camera.
struct Shake {
    spec: bri_weapons::CameraShake,
    position: Vec3,
    elapsed: f32,
    phase: Vec3,
    amplitude: Option<Vec3>,
}

pub struct ActorEffects {
    world: EffectsWorld,
    shakes: Vec<Shake>,
    weapons: Arc<bri_weapons::Pack>,
    images: BTreeMap<Slot, Playback>,
    /// Finite emitters that follow their anchor until they expire.
    one_shots: Vec<(Anchor, EffectHandle)>,
    jets: BTreeMap<(u64, u8), EffectHandle>,
    /// Jet ground dust by (player, foot).
    jet_dust: BTreeMap<(u64, u8), EffectHandle>,
    /// Wreck fire by (vehicle, emitter id).
    burning: BTreeMap<(u64, String), EffectHandle>,
    lights: BTreeMap<u64, EffectHandle>,
    froth: BTreeMap<u64, Froth>,
    /// Tire emitters by (vehicle, wheel).
    tires: BTreeMap<(u64, usize), EffectHandle>,
    /// Vehicle trail emitters by (vehicle, trail).
    trails: BTreeMap<(u64, usize), EffectHandle>,
    /// Explosion debris trail emitters by (piece, emitter slot).
    debris_trails: BTreeMap<(u64, u8), EffectHandle>,
    liquids: std::sync::Arc<[bri_sim::water::TintedWater]>,
    /// The liquids' volumes, in the same order.
    waters: std::sync::Arc<[bri_content::water::Water]>,
    orbs: BTreeMap<u64, EffectHandle>,
    /// The emitters the map places (`Scene::emitters`), and the sources
    /// keeping them running by scene node.
    placed: Vec<bri_content::scene::PlacedEmitter>,
    placed_live: BTreeMap<usize, EffectHandle>,
    /// Other admins' free-camera eyes, set by `set_orbs` for the next advance.
    orb_eyes: Vec<(u64, Vec3)>,
    /// The first-person player whose jets stay out of their own eye but
    /// show in mirrors and portals (`set_own_eye`).
    own_eye: Option<u64>,
    /// Casings mounted images threw this frame (`stateEjectShell`), for
    /// the host to place at their anchor (`take_ejected`).
    ejected: Vec<Ejected>,
    cursor: u64,
    pub diagnostics: Diagnostics,
}

/// A casing an image mounted on a vehicle or body threw as it entered a
/// state with `stateEjectShell`: its casing is the image's.
#[derive(Clone, Debug, PartialEq)]
pub struct Ejected {
    pub anchor: Anchor,
    pub image: String,
}

impl ActorEffects {
    pub fn new(
        pack: Arc<EffectsPack>,
        weapons: Arc<bri_weapons::Pack>,
        limits: EffectsLimits,
    ) -> Result<Self> {
        // Image emitters follow the image's rotation, eulerToMatrix included.
        let mut corrected = (*weapons).clone();
        bri_weapons::rotation::correct_image_rotations(&mut corrected);
        let weapons = Arc::new(corrected);
        Ok(Self {
            world: EffectsWorld::new(pack, limits, 0x4143544f52)?,
            shakes: Vec::new(),
            weapons,
            images: BTreeMap::new(),
            one_shots: Vec::new(),
            jets: BTreeMap::new(),
            jet_dust: BTreeMap::new(),
            burning: BTreeMap::new(),
            lights: BTreeMap::new(),
            froth: BTreeMap::new(),
            tires: BTreeMap::new(),
            trails: BTreeMap::new(),
            debris_trails: BTreeMap::new(),
            liquids: std::sync::Arc::from(Vec::new()),
            waters: std::sync::Arc::from(Vec::new()),
            orbs: BTreeMap::new(),
            placed: Vec::new(),
            placed_live: BTreeMap::new(),
            orb_eyes: Vec::new(),
            own_eye: None,
            ejected: Vec::new(),
            cursor: 0,
            diagnostics: Diagnostics::default(),
        })
    }
    pub fn world(&self) -> &EffectsWorld {
        &self.world
    }
    /// The world's portals: particles fly on through them.
    pub fn set_passages(&mut self, passages: &bri_content::passage::Passages) {
        self.world.set_passages(passages);
    }
    pub fn image_count(&self) -> usize {
        self.images.len()
    }
    pub fn jet_count(&self) -> usize {
        self.jets.len()
    }
    pub fn jet_dust_count(&self) -> usize {
        self.jet_dust.len()
    }
    pub fn trail_count(&self) -> usize {
        self.trails.len()
    }
    pub fn burning_count(&self) -> usize {
        self.burning.len()
    }
    pub fn light_count(&self) -> usize {
        self.lights.len()
    }
    pub fn orb_count(&self) -> usize {
        self.orbs.len()
    }
    /// Other admins' free cameras (`cameraImage` on the Observer camera):
    /// owner and eye. They glow from the next `advance` until replaced.
    pub fn set_orbs(&mut self, orbs: Vec<(u64, Vec3)>) {
        self.orb_eyes = orbs;
    }
    /// The emitters the map places: each runs from the next `advance`, and
    /// starts again when it ends, until replaced.
    pub fn set_placed(&mut self, placed: Vec<bri_content::scene::PlacedEmitter>) {
        for handle in std::mem::take(&mut self.placed_live).into_values() {
            self.world.stop(handle, StopMode::Drain);
        }
        self.placed = placed;
    }
    pub fn placed(&self) -> &[bri_content::scene::PlacedEmitter] {
        &self.placed
    }
    /// A new session starts after its checkpoint; earlier one-shots never replay.
    pub fn reset(&mut self, checkpoint_cursor: u64) {
        self.world.teardown();
        self.ejected.clear();
        self.shakes.clear();
        self.images.clear();
        self.one_shots.clear();
        self.jets.clear();
        self.jet_dust.clear();
        self.burning.clear();
        self.lights.clear();
        self.froth.clear();
        self.tires.clear();
        self.trails.clear();
        self.debris_trails.clear();
        self.orbs.clear();
        self.placed_live.clear();
        self.orb_eyes.clear();
        self.cursor = checkpoint_cursor;
    }
    fn note(&mut self, message: String) {
        bri_console::fallback::report(
            bri_console::fallback::kind::DROPPED_PARTICLE_GROUP,
            "",
            &message,
            "the effect is not drawn",
        );
        self.diagnostics.missing = self.diagnostics.missing.saturating_add(1);
        if self.diagnostics.messages.len() < MAX_MESSAGES {
            self.diagnostics.messages.insert(message);
        }
    }

    /// Consume one reliable cue once, in order.
    pub fn cue(&mut self, cue: &Cue) {
        if cue.id <= self.cursor {
            return;
        }
        self.cursor = cue.id;
        match &cue.kind {
            // `unMountImage(3)`: what the emote slot wore comes off.
            CueKind::Emote { actor, name } if name.is_empty() => {
                if let Some(old) = self.images.remove(&Slot::Player(*actor)) {
                    self.release(old);
                }
            }
            // An Add-On's image on the body, by its id.
            CueKind::Emote { actor, name } if name.contains(':') => {
                self.mount_player(*actor, name, None);
            }
            // `serverCmdLove`, `serverCmdHate`, `serverCmdConfusion`.
            CueKind::Emote { actor, name } => {
                if let Some(image) = bri_sim::presentation::emote_image(name) {
                    self.mount_player(*actor, image, None);
                }
            }
            CueKind::Pain { actor, level, .. } => {
                self.mount_player(*actor, bri_sim::presentation::pain_image(*level), None);
            }
            CueKind::Burn { actor, seconds } => {
                self.mount_player(*actor, "PlayerBurnImage", Some(*seconds));
            }
            // `teleportEffect`: the explosion where the player or vehicle
            // arrived, and on a player `emote(PlayerTeleportImage, 1)`.
            CueKind::Teleport { actor, player, .. } => {
                let at = SourceTransform {
                    position: Vec3::from(cue.position),
                    ..Default::default()
                };
                let started = self
                    .world
                    .start_emitter(TELEPORT_BURST, at, SourceOptions::default())
                    .and_then(|h| self.world.set_remaining_lifetime(h, TELEPORT_BURST_SECONDS));
                if started.is_err() {
                    self.note(format!("Teleport emitter unavailable: {TELEPORT_BURST}"));
                }
                if *player {
                    let anchor = Anchor::Actor {
                        actor: *actor,
                        mount: BACK_SLOT,
                    };
                    self.mount(Slot::Player(*actor), anchor, teleport_image(), None);
                }
            }
            CueKind::VehicleEffect {
                vehicle,
                effect,
                active,
            } => self.vehicle_effect(*vehicle, effect, *active),
            // `Player::updateSplash`: the `PlayerSplash` ring in the liquid's
            // colour, then bubbles at the body for `bubbleEmitTime`.
            CueKind::Water {
                actor,
                entered: true,
                ..
            } => {
                let position = Vec3::from(cue.position);
                let at = SourceTransform {
                    position,
                    ..Default::default()
                };
                let options = SourceOptions {
                    colors: None,
                    ..liquid_options(self.liquid_color(position - Vec3::Y * 0.01))
                };
                let ring = self.world.start_emitter(PLAYER_SPLASH_RING, at, options);
                if ring.is_err() {
                    self.note(format!(
                        "Player splash emitter unavailable: {PLAYER_SPLASH_RING}"
                    ));
                }
                self.froth.entry(*actor).or_default().bubble_left = bri_sim::water::BUBBLE_SECONDS;
            }
            CueKind::WeaponEffect { definition, .. } => {
                if let Some(spec) = self
                    .weapons
                    .explosions
                    .get(&definition.to_ascii_lowercase())
                    .and_then(|e| e.shake)
                    && self.shakes.len() < 32
                {
                    // `CameraShake::init`: x starts at zero, y and z at random offsets.
                    let seed = cue.id.wrapping_mul(0x9e37_79b9_7f4a_7c15);
                    let unit = |shift: u32| ((seed >> shift) & 0xffff) as f32 / 65536.0;
                    self.shakes.push(Shake {
                        spec,
                        position: Vec3::from(cue.position),
                        elapsed: 0.0,
                        phase: Vec3::new(0.0, unit(16), unit(32)),
                        amplitude: None,
                    });
                }
            }
            _ => {}
        }
    }

    /// The liquids players can be in this frame, with their colours.
    pub fn set_liquids(
        &mut self,
        liquids: std::sync::Arc<[bri_sim::water::TintedWater]>,
        waters: std::sync::Arc<[bri_content::water::Water]>,
    ) {
        self.liquids = liquids;
        self.waters = waters;
    }

    /// The `waterColor` of the liquid at `point`: a water brick zone first,
    /// else map water, else the map default.
    fn liquid_color(&self, point: Vec3) -> [f32; 4] {
        let inside = |brick: bool| {
            self.liquids
                .iter()
                .find(|w| w.brick == brick && bri_sim::water::contains(&w.water, point))
        };
        inside(true)
            .or_else(|| inside(false))
            .map_or(bri_sim::water::MAP_WATER_COLOR, |w| w.color)
    }

    /// `Player::updateFroth` for each presented player: foam at the surface
    /// while partly submerged, running `speed * splashFreqMod` ms of emitter
    /// time per second, and bubbles at the body after a splash. v20 checks
    /// neither mounting nor death here.
    /// Keep one emitter per spraying wheel; wheels that stop let their
    /// particles drain.
    /// Keep one trail emitter on each explosion debris piece; a piece's
    /// trail drains when the piece is gone (`deleteWhenEmpty`).
    pub fn update_debris_trails(
        &mut self,
        trails: &[crate::explosion_debris::Trail],
    ) -> Result<()> {
        let world = &mut self.world;
        self.debris_trails.retain(|key, handle| {
            let keep = trails.iter().any(|t| t.key == *key) && world.is_active(*handle);
            if !keep {
                world.stop(*handle, StopMode::Drain);
            }
            keep
        });
        for t in trails.iter().filter(|t| t.transform.position.is_finite()) {
            match self.debris_trails.get(&t.key) {
                Some(&h) => self.world.update_source(h, t.transform)?,
                None => match self.world.start_emitter(
                    &t.emitter,
                    t.transform,
                    SourceOptions::default(),
                ) {
                    Ok(h) => {
                        self.debris_trails.insert(t.key, h);
                    }
                    Err(_) => self.note(format!("Debris trail unavailable: {}", t.emitter)),
                },
            }
        }
        Ok(())
    }

    pub fn update_tires(&mut self, sprays: &[TireSpray]) -> Result<()> {
        let world = &mut self.world;
        self.tires.retain(|key, handle| {
            let keep = sprays
                .iter()
                .any(|s| (s.vehicle, s.wheel) == *key && s.rate > 0.0);
            if !keep {
                world.stop(*handle, StopMode::Drain);
            }
            keep && world.is_active(*handle)
        });
        for s in sprays
            .iter()
            .filter(|s| s.rate > 0.0 && s.position.is_finite())
        {
            let transform = SourceTransform {
                position: s.position,
                ..Default::default()
            };
            let options = SourceOptions {
                time_scale: s.rate.clamped(0.001, 1000.0),
                ..Default::default()
            };
            match self.tires.get(&(s.vehicle, s.wheel)) {
                Some(&h) => {
                    self.world.update_source(h, transform)?;
                    self.world.update_options(h, options)?;
                }
                None => match self.world.start_emitter(&s.emitter, transform, options) {
                    Ok(h) => {
                        self.tires.insert((s.vehicle, s.wheel), h);
                    }
                    Err(_) => self.note(format!("Tire emitter unavailable: {}", s.emitter)),
                },
            }
        }
        Ok(())
    }

    /// Runs [`vehicle_trails`] sources; a trail left out drains, its
    /// particles living out their lifetimes.
    pub fn update_trails(&mut self, trails: &[TrailSource]) -> Result<()> {
        let world = &mut self.world;
        self.trails.retain(|key, handle| {
            let keep = trails.iter().any(|t| (t.vehicle, t.trail) == *key);
            if !keep {
                world.stop(*handle, StopMode::Drain);
            }
            keep && world.is_active(*handle)
        });
        for t in trails {
            match self.trails.get(&(t.vehicle, t.trail)) {
                Some(&h) => self.world.update_source(h, t.transform)?,
                None => match self.world.start_emitter(
                    &t.emitter,
                    t.transform,
                    SourceOptions::default(),
                ) {
                    Ok(h) => {
                        self.trails.insert((t.vehicle, t.trail), h);
                    }
                    Err(_) => self.note(format!("Trail emitter unavailable: {}", t.emitter)),
                },
            }
        }
        Ok(())
    }

    /// The player looking out of their own eyes in first person: their jets
    /// and jet dust are left out of that view
    /// ([`EffectsWorld::snapshot_in_view`]) and drawn in every other.
    pub fn set_own_eye(&mut self, actor: Option<u64>) {
        self.own_eye = actor;
    }

    /// Runs [`jet_dust`] sources; a foot without one drains its dust.
    pub fn update_jet_dust(&mut self, dust: &[JetDust]) -> Result<()> {
        let world = &mut self.world;
        self.jet_dust.retain(|key, handle| {
            let keep = dust.iter().any(|d| (d.actor, d.foot) == *key);
            if !keep {
                world.stop(*handle, StopMode::Drain);
            }
            keep && world.is_active(*handle)
        });
        for d in dust {
            let transform = SourceTransform {
                position: d.position,
                rotation: Quat::from_rotation_arc(Vec3::Y, d.normal),
                ..Default::default()
            };
            let options = SourceOptions {
                time_scale: d.rate.clamped(0.001, 1.0),
                hidden_from_own_eye: self.own_eye == Some(d.actor),
                ..Default::default()
            };
            match self.jet_dust.get(&(d.actor, d.foot)) {
                Some(&h) => {
                    self.world.update_source(h, transform)?;
                    self.world.update_options(h, options)?;
                }
                None => match self
                    .world
                    .start_emitter(JET_GROUND_EMITTER, transform, options)
                {
                    Ok(h) => {
                        self.jet_dust.insert((d.actor, d.foot), h);
                    }
                    Err(_) => self.note(format!("Jet dust unavailable: {JET_GROUND_EMITTER}")),
                },
            }
        }
        Ok(())
    }

    pub fn update_water(&mut self, dt: f32, swimmers: &[Swimmer]) -> Result<()> {
        anyhow::ensure!(
            dt.is_finite() && (0.0..=86400.0).contains(&dt),
            "Invalid actor effects timestep"
        );
        let world = &mut self.world;
        self.froth.retain(|actor, froth| {
            let keep = swimmers.iter().any(|s| s.actor == *actor);
            if !keep {
                for h in froth.foam.iter().chain([&froth.bubbles]).flatten() {
                    world.stop(*h, StopMode::Drain);
                }
            }
            keep
        });
        let waters = self.waters.clone();
        for s in swimmers {
            if !(s.feet.is_finite() && s.velocity.is_finite() && s.height.is_finite()) {
                continue;
            }
            let deepest = bri_sim::water::deepest(&waters, s.feet.to_array(), s.height);
            let rate = bri_sim::water::froth_rate(s.velocity.length());
            let foam = deepest
                .and_then(|(i, coverage)| {
                    bri_sim::water::froth_point(s.feet, s.height, coverage)
                        .map(|p| (p, self.liquids[i].color))
                })
                .filter(|_| rate > 0.0);
            let bubble_color = self.liquid_color(s.feet);
            let froth = self.froth.entry(s.actor).or_default();
            froth.bubble_left = (froth.bubble_left - dt).max(0.0);
            for (slot, emitter) in froth.foam.iter_mut().zip(PLAYER_FROTH) {
                sync_liquid_source(&mut self.world, slot, emitter, foam, rate)?;
            }
            let bubbles = (froth.bubble_left > 0.0).then_some((s.feet, bubble_color));
            sync_liquid_source(
                &mut self.world,
                &mut froth.bubbles,
                PLAYER_BUBBLES,
                bubbles,
                1.0,
            )?;
        }
        Ok(())
    }

    /// A base image by its datablock name, or an Add-On's by its id.
    fn image(&mut self, name: &str) -> Option<bri_weapons::Image> {
        let id = if name.contains(':') {
            name.to_owned()
        } else {
            bri_weapons::native_id("image", name)
        };
        let image = self.weapons.images.get(&id).cloned();
        if image.is_none() {
            self.note(format!("Missing image {name}"));
        }
        image
    }

    fn mount_player(&mut self, actor: u64, name: &str, until: Option<f32>) {
        if let Some(image) = self.image(name) {
            let anchor = Anchor::Actor {
                actor,
                mount: image.mount_point,
            };
            self.mount(Slot::Player(actor), anchor, image, until);
        }
    }

    /// The casings mounted images threw since the last call.
    pub fn take_ejected(&mut self) -> Vec<Ejected> {
        std::mem::take(&mut self.ejected)
    }
    /// Returns true when the image supplies an authored sprite/composite casing.
    pub fn eject_effect(&mut self, image: &str, at: Mat4, velocity: Vec3) -> Result<bool> {
        let Some(effect) = self
            .weapons
            .images
            .get(image)
            .map(|i| &i.shell_effect)
            .filter(|e| !e.is_empty())
        else {
            return Ok(false);
        };
        let mut transform = source(at);
        transform.velocity = velocity;
        self.world
            .burst_effect(effect, transform, SourceOptions::default())?;
        Ok(true)
    }

    fn vehicle_effect(&mut self, vehicle: u64, effect: &str, active: bool) {
        if effect.eq_ignore_ascii_case("vehicleSplash") {
            for emitter in VEHICLE_SPLASH {
                self.one_shot(Anchor::Vehicle { vehicle }, emitter);
            }
            return;
        }
        // Weapon images (`TankSmokeImage`, `CannonSmokeImage`, the charging
        // `CannonFuseImage`) mounted at the weapon like `mountImage`.
        let slot = Slot::Vehicle(vehicle, effect.to_ascii_lowercase());
        if !active {
            if let Some(old) = self.images.remove(&slot) {
                self.release(old);
            }
            return;
        }
        if let Some(image) = self.image(effect) {
            self.mount(slot, Anchor::Muzzle { vehicle }, image, None);
        }
    }

    fn mount(&mut self, slot: Slot, anchor: Anchor, image: bri_weapons::Image, until: Option<f32>) {
        if let Some(old) = self.images.remove(&slot) {
            self.release(old);
        }
        self.diagnostics.started_images = self.diagnostics.started_images.saturating_add(1);
        let left = image
            .states
            .first()
            .map_or(0.0, |s| s.ticks as f32 * TICK_SECONDS);
        let finished = image.states.is_empty();
        self.images.insert(
            slot.clone(),
            Playback {
                anchor,
                image,
                state: 0,
                left,
                clock: 0.0,
                until,
                finished,
                sources: Vec::new(),
                pending: Vec::new(),
            },
        );
        self.enter(&slot, 0);
    }

    fn release(&mut self, playback: Playback) {
        for s in playback.sources {
            self.world.stop(s.handle, StopMode::Drain);
        }
    }

    /// Enter a state: start its `stateEmitter` for `stateEmitterTime`, or
    /// extend the same emitter already running for this image. Sources start
    /// at the origin; `advance` places them before they emit.
    fn enter(&mut self, slot: &Slot, state: usize) {
        let Some(playback) = self.images.get_mut(slot) else {
            return;
        };
        let Some(s) = playback.image.states.get(state) else {
            playback.finished = true;
            return;
        };
        playback.state = state;
        // A gun on a vehicle throws its casings as a held one does.
        if s.eject_shell && playback.image.throws_shell() && self.ejected.len() < 64 {
            self.ejected.push(Ejected {
                anchor: playback.anchor,
                image: playback.image.id.clone(),
            });
        }
        if s.emitter.is_empty() || s.emitter_seconds <= 0.0 {
            return;
        }
        // An Add-On image names its own emitters by id.
        let emitter = if s.emitter.contains(':') {
            s.emitter.clone()
        } else {
            format!("v20/emitter/{}", s.emitter.to_ascii_lowercase())
        };
        let seconds = s.emitter_seconds;
        let expires = playback.clock + seconds;
        let world = &mut self.world;
        if let Some(source) = playback
            .sources
            .iter_mut()
            .find(|x| x.emitter == emitter && world.is_active(x.handle))
        {
            if expires > source.expires {
                source.expires = expires;
                let _ = world.set_remaining_lifetime(source.handle, seconds);
            }
            return;
        }
        // An Add-On's explosion (its emitters and a light for a moment,
        // a muzzle flash that lights the ground) plays whole.
        let composite = world
            .pack()
            .manifest
            .composites
            .iter()
            .any(|c| c.id == emitter);
        if composite {
            // Bursts emit immediately: wait until advance resolves the real
            // mount instead of permanently leaving their particles at origin.
            if playback.pending.len() < 64 {
                playback.pending.push((emitter, seconds));
            }
            return;
        }
        let started = world
            .start_emitter(
                &emitter,
                SourceTransform::default(),
                SourceOptions::default(),
            )
            .and_then(|h| world.set_remaining_lifetime(h, seconds).map(|_| vec![h]));
        match started {
            Ok(handles) => playback
                .sources
                .extend(handles.into_iter().map(|handle| Source {
                    emitter: emitter.clone(),
                    handle,
                    expires,
                })),
            Err(_) => {
                self.diagnostics.capacity_rejections =
                    self.diagnostics.capacity_rejections.saturating_add(1);
            }
        }
    }

    fn one_shot(&mut self, anchor: Anchor, emitter: &str) {
        let finite = self
            .world
            .pack()
            .library
            .emitters
            .iter()
            .find(|e| e.id == emitter)
            .map(|e| e.lifetime > 0.0);
        match finite {
            None => self.note(format!("Missing emitter {emitter}")),
            Some(false) => self.note(format!("No finite duration for {emitter}")),
            Some(true) => match self.world.start_emitter(
                emitter,
                SourceTransform::default(),
                SourceOptions::default(),
            ) {
                Ok(handle) => self.one_shots.push((anchor, handle)),
                Err(_) => {
                    self.diagnostics.capacity_rejections =
                        self.diagnostics.capacity_rejections.saturating_add(1);
                }
            },
        }
    }

    /// `Player::updatePos` shakes the controlling client's camera when its
    /// player hits a surface faster than `groundImpactMinSpeed` (10). Every
    /// stock PlayerData sets frequency 4, amplitude 1, 0.8 s and falloff 10;
    /// the amplitude scales by the speed past 10 over `minImpactSpeed`.
    pub fn ground_impact(&mut self, speed: f32, min_impact_speed: f32, seed: u64) {
        const MIN_SPEED: f32 = 10.0;
        if speed.is_nan()
            || speed <= MIN_SPEED
            || min_impact_speed <= 0.0
            || self.shakes.len() >= 32
        {
            return;
        }
        let scale = (speed - MIN_SPEED) / min_impact_speed;
        let seed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let unit = |shift: u32| ((seed >> shift) & 0xffff) as f32 / 65536.0;
        self.shakes.push(Shake {
            spec: bri_weapons::CameraShake {
                frequency: [4.0; 3],
                amplitude: [1.0; 3],
                seconds: 0.8,
                radius: f32::INFINITY,
                falloff: 10.0,
            },
            position: Vec3::ZERO,
            elapsed: 0.0,
            phase: Vec3::new(0.0, unit(16), unit(32)),
            // Not an explosion: no distance falloff.
            amplitude: Some(Vec3::splat(scale)),
        });
    }

    /// A gun's `shot.kick` on the holder's own view: no distance falloff.
    pub fn kick(&mut self, kick: bri_weapons::Kick, seed: u64) {
        let full = Some(Vec3::splat(kick.amplitude));
        self.push_kick(kick, Vec3::ZERO, f32::INFINITY, full, seed);
    }
    /// Another player's `kick` with a radius, felt from `at` as an
    /// explosion's shake there would be.
    pub fn kick_near(&mut self, kick: bri_weapons::Kick, at: Vec3, seed: u64) {
        if kick.radius > 0.0 {
            self.push_kick(kick, at, kick.radius, None, seed);
        }
    }
    fn push_kick(
        &mut self,
        kick: bri_weapons::Kick,
        position: Vec3,
        radius: f32,
        amplitude: Option<Vec3>,
        seed: u64,
    ) {
        if self.shakes.len() >= 32 {
            return;
        }
        let seed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let unit = |shift: u32| ((seed >> shift) & 0xffff) as f32 / 65536.0;
        self.shakes.push(Shake {
            spec: bri_weapons::CameraShake {
                frequency: [kick.frequency; 3],
                amplitude: [kick.amplitude; 3],
                seconds: kick.seconds,
                radius,
                falloff: 10.0,
            },
            position,
            elapsed: 0.0,
            phase: Vec3::new(0.0, unit(16), unit(32)),
            amplitude,
        });
    }
    /// The summed explosion shake for a camera at `eye`, in its own frame
    /// (x right, y forward, z up). Distance falloff as in `Explosion::explode`.
    pub fn camera_shake(&mut self, eye: Vec3) -> Vec3 {
        let mut offset = Vec3::ZERO;
        for shake in &mut self.shakes {
            let s = shake.spec;
            let amplitude = *shake.amplitude.get_or_insert_with(|| {
                let distance = eye.distance(shake.position);
                if distance >= s.radius {
                    return Vec3::ZERO;
                }
                let falloff = 1.0 + distance / s.radius * 10.0;
                Vec3::from(s.amplitude) / (falloff * falloff)
            });
            // `CameraShake::fadeAmplitude`.
            let done = (shake.elapsed / s.seconds.max(0.001)).min(1.0);
            let fade = 1.0 / (1.0 + done * s.falloff).powi(2);
            let time = shake.phase + Vec3::splat(shake.elapsed);
            let wave = (time * Vec3::from(s.frequency) * std::f32::consts::TAU)
                .to_array()
                .map(f32::sin);
            offset += amplitude * fade * Vec3::from(wave);
        }
        offset
    }
    /// Step image states, keep sources on their anchors and simulate particles.
    /// `jets`: jetting players' two foot transforms and velocity. `burning`:
    /// destroyed vehicles' bodies with each of their wreck emitters. `lights`: players whose light is on. A source whose
    /// anchor is gone drains.
    pub fn advance(
        &mut self,
        dt: f32,
        pose: impl Fn(Anchor) -> Option<Mat4>,
        jets: &[(u64, [Mat4; 2], Vec3)],
        burning: &[(u64, String, Mat4)],
        lights: &[PlayerLight],
    ) -> Result<()> {
        anyhow::ensure!(
            dt.is_finite() && (0.0..=86400.0).contains(&dt),
            "Invalid actor effects timestep"
        );
        let dt = dt.min(0.25);
        for shake in &mut self.shakes {
            shake.elapsed += dt;
        }
        self.shakes.retain(|s| s.elapsed < s.spec.seconds);
        let slots: Vec<Slot> = self.images.keys().cloned().collect();
        for slot in &slots {
            let mut entered = Vec::new();
            if let Some(p) = self.images.get_mut(slot) {
                p.clock += dt;
                p.left -= dt;
                if p.until.is_some_and(|t| p.clock >= t) {
                    p.finished = true;
                }
                // Bounded: zero-length state loops cannot spin a frame.
                while !p.finished && p.left <= 0.0 && entered.len() < 16 {
                    match p.image.states.get(p.state).and_then(|s| s.timeout) {
                        Some(target) => {
                            p.left += p.image.states[target].ticks as f32 * TICK_SECONDS;
                            p.state = target;
                            entered.push(target);
                        }
                        None => p.finished = true,
                    }
                }
            }
            for state in entered {
                self.enter(slot, state);
            }
        }
        let mut gone = Vec::new();
        for (slot, p) in &mut self.images {
            let transform = pose(p.anchor).map(|m| source(image_emitter(m, &p.image)));
            // Burning ends at `clearBurn`; an emote ends when its emitters do.
            let cleared = p.until.is_some() && p.finished;
            if let Some(t) = transform
                && !cleared
            {
                for (emitter, seconds) in std::mem::take(&mut p.pending) {
                    match self
                        .world
                        .play_composite(&emitter, t, SourceOptions::default())
                    {
                        Ok(handles) => p.sources.extend(handles.into_iter().map(|handle| Source {
                            emitter: emitter.clone(),
                            handle,
                            expires: p.clock + seconds,
                        })),
                        Err(_) => {
                            self.diagnostics.capacity_rejections =
                                self.diagnostics.capacity_rejections.saturating_add(1)
                        }
                    }
                }
            }
            p.sources.retain(|s| self.world.is_active(s.handle));
            for s in &p.sources {
                match transform {
                    Some(t) if !cleared => self.world.update_source(s.handle, t)?,
                    _ => {
                        self.world.stop(s.handle, StopMode::Drain);
                    }
                }
            }
            if transform.is_none() || cleared || (p.finished && p.sources.is_empty()) {
                gone.push(slot.clone());
            }
        }
        for slot in gone {
            if let Some(p) = self.images.remove(&slot) {
                self.release(p);
            }
        }
        let world = &mut self.world;
        self.one_shots.retain(|(anchor, handle)| {
            if !world.is_active(*handle) {
                return false;
            }
            match pose(*anchor) {
                Some(m) => world.update_source(*handle, source(m)).is_ok(),
                None => {
                    world.stop(*handle, StopMode::Drain);
                    false
                }
            }
        });
        // `jetEmitter` at both feet while jetting, exhausting downward.
        let down = Quat::from_rotation_arc(Vec3::Y, Vec3::NEG_Y);
        let wanted: BTreeMap<(u64, u8), SourceTransform> = jets
            .iter()
            .flat_map(|(actor, feet, velocity)| {
                feet.iter().zip(0u8..).map(move |(m, i)| {
                    let t = SourceTransform {
                        rotation: down,
                        velocity: *velocity,
                        ..source(*m)
                    };
                    ((*actor, i), t)
                })
            })
            .collect();
        let own = self.own_eye;
        let options = |&(actor, _): &(u64, u8)| SourceOptions {
            hidden_from_own_eye: own == Some(actor),
            ..Default::default()
        };
        sync_sources(world, &mut self.jets, &wanted, JET_EMITTER, options)?;
        // `damageEmitter` fire on a destroyed vehicle until it is removed.
        let wanted: BTreeMap<(u64, String), SourceTransform> = burning
            .iter()
            .map(|(vehicle, emitter, m)| {
                let t = SourceTransform {
                    rotation: Quat::IDENTITY,
                    ..source(*m)
                };
                ((*vehicle, emitter.clone()), t)
            })
            .collect();
        let plain = |_: &_| SourceOptions::default();
        sync_sources_by(
            world,
            &mut self.burning,
            &wanted,
            |(_, emitter)| emitter.as_str(),
            plain,
        )?;
        // `serverCmdLight` deletes the fxLight outright: no drain.
        self.lights.retain(|actor, handle| {
            let keep = lights.iter().any(|l| l.actor == *actor) && world.is_active(*handle);
            if !keep {
                world.stop(*handle, StopMode::Immediate);
            }
            keep
        });
        for light in lights {
            let transform = SourceTransform {
                position: light.position,
                ..Default::default()
            };
            // `fxLight::renderObject` fades the flare over `FadeTime` toward
            // its line-of-sight result.
            let options = SourceOptions {
                flare_visibility: if light.flare_visible { 1.0 } else { 0.0 },
                ..Default::default()
            };
            if let Some(handle) = self.lights.get(&light.actor) {
                world.update_source(*handle, transform)?;
                world.update_options(*handle, options)?;
            } else {
                match world.start_light(PLAYER_LIGHT, transform, options) {
                    Ok(handle) => {
                        self.lights.insert(light.actor, handle);
                    }
                    Err(e) => {
                        self.diagnostics.missing = self.diagnostics.missing.saturating_add(1);
                        if self.diagnostics.messages.len() < MAX_MESSAGES {
                            self.diagnostics
                                .messages
                                .insert(format!("Player light unavailable: {e:#}"));
                        }
                    }
                }
            }
        }
        // Other admins' free cameras (`cameraImage` on the Observer camera).
        let wanted: BTreeMap<u64, SourceTransform> = self
            .orb_eyes
            .iter()
            .map(|(owner, eye)| {
                let t = SourceTransform {
                    position: *eye,
                    ..Default::default()
                };
                (*owner, t)
            })
            .collect();
        let plain = |_: &_| SourceOptions::default();
        sync_sources(world, &mut self.orbs, &wanted, CAMERA_EMITTER, plain)?;
        // The map's own emitters run all the time, whatever is in view: the
        // world draws only what the camera sees.
        let missing: Vec<String> = self
            .placed
            .iter()
            .filter(|e| {
                !world
                    .pack()
                    .library
                    .emitters
                    .iter()
                    .any(|x| x.id == e.effect)
            })
            .map(|e| format!("Missing emitter {} for map node {}", e.effect, e.node))
            .collect();
        let missing_nodes: Vec<usize> = self
            .placed
            .iter()
            .filter(|e| {
                !world
                    .pack()
                    .library
                    .emitters
                    .iter()
                    .any(|x| x.id == e.effect)
            })
            .map(|e| e.node)
            .collect();
        self.placed.retain(|e| !missing_nodes.contains(&e.node));
        for message in missing {
            self.note(message);
        }
        let world = &mut self.world;
        let wanted: BTreeMap<usize, SourceTransform> = self
            .placed
            .iter()
            .map(|e| {
                let rotation = Quat::from_array(e.rotation);
                let t = SourceTransform {
                    position: Vec3::from(e.position),
                    rotation,
                    velocity: Vec3::ZERO,
                };
                (e.node, t)
            })
            .collect();
        let by_node: BTreeMap<usize, &bri_content::scene::PlacedEmitter> =
            self.placed.iter().map(|e| (e.node, e)).collect();
        sync_sources_by(
            world,
            &mut self.placed_live,
            &wanted,
            |node| by_node[node].effect.as_str(),
            |node| SourceOptions {
                half_extents: Vec3::from(by_node[node].half),
                ..Default::default()
            },
        )?;
        world.advance(dt, Vec3::ZERO)?;
        Ok(())
    }
}

/// A vehicle weapon's muzzle as the server fires it: the authored muzzle
/// swung about the pivot by the turret aim, local up along the barrel.
pub fn muzzle(
    position: Vec3,
    rotation: Quat,
    aim: [f32; 2],
    definition: &bri_vehicles::Definition,
) -> Option<Mat4> {
    let (local, direction) = definition.muzzle(aim)?;
    let direction = rotation * direction;
    Some(Mat4::from_rotation_translation(
        Quat::from_rotation_arc(Vec3::Y, direction.normalize_or(Vec3::Y)),
        position + rotation * local,
    ))
}

/// Keep a liquid emitter at `wanted` in its liquid's colour, running its
/// emission clock at `rate`; it drains when not wanted.
fn sync_liquid_source(
    world: &mut EffectsWorld,
    slot: &mut Option<EffectHandle>,
    emitter: &str,
    wanted: Option<(Vec3, [f32; 4])>,
    rate: f32,
) -> Result<()> {
    if slot.is_some_and(|h| !world.is_active(h)) {
        *slot = None;
    }
    let Some((position, color)) = wanted else {
        if let Some(h) = slot.take() {
            world.stop(h, StopMode::Drain);
        }
        return Ok(());
    };
    let transform = SourceTransform {
        position,
        ..Default::default()
    };
    let options = SourceOptions {
        time_scale: rate.clamped(0.001, 1000.0),
        ..liquid_options(color)
    };
    match *slot {
        Some(h) => {
            world.update_source(h, transform)?;
            world.update_options(h, options)?;
        }
        None => *slot = world.start_emitter(emitter, transform, options).ok(),
    }
    Ok(())
}

/// PlayerTeleportImage: `Ready` for 0.01 s, then `FireA` runs
/// playerTeleportEmitterB for 3 s, then `Done` unmounts it.
fn teleport_image() -> bri_weapons::Image {
    let ticks = |seconds: f32| (seconds * bri_weapons::TICK_HZ as f32).round() as u32;
    bri_weapons::Image {
        shell_effect: String::new(),
        shell_mesh: None,
        first_person_nodes: BTreeMap::new(),
        first_person_effects: BTreeMap::new(),
        first_person_offsets: Default::default(),
        id: bri_weapons::native_id("image", "PlayerTeleportImage"),
        name: "PlayerTeleportImage".into(),
        model: "base/data/shapes/empty.dts".into(),
        projectile: None,
        mount_point: BACK_SLOT,
        offset: [0.0; 3],
        eye_offset: [0.0; 3],
        source_rotation_degrees: [0.0; 3],
        correct_muzzle: false,
        melee: false,
        color: [1.0; 4],
        color_shift: false,
        arm_ready: false,
        casing: String::new(),
        min_shot_ticks: 0,
        states: vec![
            bri_weapons::State {
                name: "Ready".into(),
                ticks: ticks(0.01),
                timeout: Some(1),
                ..Default::default()
            },
            bri_weapons::State {
                name: "FireA".into(),
                ticks: ticks(3.0),
                wait: true,
                timeout: Some(2),
                emitter: "playerTeleportEmitterB".into(),
                emitter_seconds: 3.0,
                ..Default::default()
            },
            bri_weapons::State {
                name: "Done".into(),
                script: "onDone".into(),
                ..Default::default()
            },
        ],
        command: None,
        commands: Default::default(),
        shot: None,
        eye_rotation: [0.0; 3],
        zoom: None,
        screen_flash: None,
        bot: None,
        crosshair: true,
        follow_arm: false,
        first_person_origin: None,
        first_person_view: None,
        hide_nodes: Vec::new(),
        aim_assist: None,
        movement: None,
        both_arms: false,
        paint_tint: false,
        left_image: None,
        stance: Default::default(),
        lower: None,
        redraw: None,
        magazine: None,
        volleys: vec![],
        last_shot: None,
        state_shots: Default::default(),
        cook: None,
        on_fire: None,
        sport: None,
        riding_image: None,
        guard: None,
        rope: None,
        light: None,
        paint_picker: false,
        scripts: Default::default(),
        aim_lock: None,
    }
}

/// Keep one continuous emitter per key, with `options(key)`; removed keys
/// drain.
fn sync_sources<'e, K: Ord + Clone>(
    world: &mut EffectsWorld,
    live: &mut BTreeMap<K, EffectHandle>,
    wanted: &'e BTreeMap<K, SourceTransform>,
    emitter: &'e str,
    options: impl Fn(&K) -> SourceOptions,
) -> Result<()> {
    sync_sources_by(world, live, wanted, |_| emitter, options)
}

/// [`sync_sources`] where each source names its own emitter.
fn sync_sources_by<'e, K: Ord + Clone>(
    world: &mut EffectsWorld,
    live: &mut BTreeMap<K, EffectHandle>,
    wanted: &'e BTreeMap<K, SourceTransform>,
    emitter: impl Fn(&'e K) -> &'e str,
    options: impl Fn(&K) -> SourceOptions,
) -> Result<()> {
    live.retain(|key, handle| {
        let keep = wanted.contains_key(key) && world.is_active(*handle);
        if !keep {
            world.stop(*handle, StopMode::Drain);
        }
        keep
    });
    for (key, transform) in wanted {
        if let Some(handle) = live.get(key) {
            world.update_source(*handle, *transform)?;
            world.update_options(*handle, options(key))?;
        } else if let Ok(handle) = world.start_emitter(emitter(key), *transform, options(key)) {
            live.insert(key.clone(), handle);
        }
    }
    Ok(())
}

/// `ShapeBase::updateImageState` emits an image's state emitters along
/// column 1 of the image transform (the image's source +Y, native -Z) from
/// mount * offset * rotation. A head-slot emote therefore sprays forward,
/// and HateImage's `rotation = "1 0 0 -90"` turns its steam upward.
pub fn image_emitter(mount: Mat4, image: &bri_weapons::Image) -> Mat4 {
    mount
        * Mat4::from_rotation_translation(
            crate::items::source_euler(image.source_rotation_degrees),
            Vec3::from(image.offset),
        )
        * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, Vec3::NEG_Z))
}

/// A world matrix as an emitter transform: its origin and orientation, whose
/// local up is the ejection axis.
fn source(m: Mat4) -> SourceTransform {
    let (_, rotation, position) = m.to_scale_rotation_translation();
    SourceTransform {
        position,
        rotation: rotation.normalize(),
        velocity: Vec3::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicles::VehicleFrame;

    /// The car with the skid the audio tests play with: the default
    /// min_slip 3 and full_slip 12, the 9-unit ramp.
    fn skidding() -> bri_vehicles::Definition {
        let mut d = bri_vehicles::testing::car();
        d.skid = Some(
            serde_json::from_value(serde_json::json!({
                "emitter": "car:skid", "sound": "car:squeal"
            }))
            .unwrap(),
        );
        d
    }

    fn frame(d: &bri_vehicles::Definition, velocity: Vec3, spin: Vec<f32>) -> VehicleFrame {
        VehicleFrame {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            velocity,
            steering: 0.,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: spin,
            wheel_contact: vec![true; d.wheels.len()],
            turret_aim: [0.; 2],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
        }
    }

    /// A wheel rolling straight at 20 with its spin matching is silent;
    /// the brake locking it turns the whole speed into the slide.
    #[test]
    fn a_rolling_wheel_is_silent_and_a_locked_one_squeals() {
        let d = skidding();
        let r = d.wheels[0].radius;
        let rolling = frame(&d, Vec3::new(0., 0., -20.), vec![20. / r; 4]);
        assert_eq!(skid_strength(&d, &rolling, 0), 0.);
        let locked = frame(&d, Vec3::new(0., 0., -20.), vec![0.; 4]);
        assert_eq!(skid_strength(&d, &locked, 0), 1.);
        // A slide of 7.5 is half way up the 3-to-12 ramp.
        let slow = frame(&d, Vec3::new(0., 0., -7.5), vec![0.; 4]);
        assert!((skid_strength(&d, &slow, 0) - 0.5).abs() < 1e-4);
    }

    /// Launching on the throttle, the wheel outruns the ground and its
    /// excess is a slide too.
    #[test]
    fn a_wheelspin_outrunning_the_ground_squeals() {
        let d = skidding();
        let r = d.wheels[0].radius;
        // 32 of tyre speed against 20 of ground: 12 of slide, full.
        let launch = frame(&d, Vec3::new(0., 0., -20.), vec![32. / r; 4]);
        assert_eq!(skid_strength(&d, &launch, 0), 1.);
        // The same wheel rolling with the launch: silent.
        let rolling = frame(&d, Vec3::new(0., 0., -32.), vec![32. / r; 4]);
        assert_eq!(skid_strength(&d, &rolling, 0), 0.);
    }

    /// A drift still reads its sideways slide, and a pose without tyre
    /// state keeps reading the axle's alone.
    #[test]
    fn a_drift_reads_across_and_a_pose_without_spin_keeps_the_axle() {
        let d = skidding();
        let r = d.wheels[0].radius;
        // Sideways 7.5 with the wheels rolling along their direction.
        let drift = frame(&d, Vec3::new(7.5, 0., -20.), vec![20. / r; 4]);
        assert!((skid_strength(&d, &drift, 0) - 0.5).abs() < 1e-4);
        // The audio and decal frames carry no tyre state: the same
        // lateral slide, the reading the skids have always had.
        let plain = frame(&d, Vec3::new(7.5, 0., -20.), vec![]);
        assert!((skid_strength(&d, &plain, 0) - 0.5).abs() < 1e-4);
    }
}
