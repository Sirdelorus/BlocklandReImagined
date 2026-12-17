//! Bounded, deterministic native weapon-shell presentation.
//!
//! The host provides the original animated image's shell-eject transform and a
//! collision sweep. This module owns cosmetic casing state only: it never
//! chooses gameplay hits or guesses an attachment pose.
use anyhow::{Context, Result, ensure};
use bri_console::Clamp;
use bri_content::{animation::sample, shape::Shape};
use bri_render::scene::{AlphaMode, Material, SceneData, SceneImage};
use bri_render::shape_scene::ShapeInstance;
use bri_sim::presentation::{Cue, CueKind};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
};

const MAX_BODIES: usize = 512;
const MAX_PENDING: usize = 512;
const PENDING_SECONDS: f64 = 0.5;
/// How far a casing stopped at a wall stands off it, native units.
const CLIP_MARGIN: f32 = 0.02;
/// A surface this level (within 60 degrees of up) is a floor a casing can lie on.
const FLOOR_NORMAL_Y: f32 = 0.5;
const FIXED_STEP: f64 = 1. / 120.;
const MAX_FRAME_SECONDS: f64 = 0.25;
/// Most images with a casing of their own.
const MAX_CASINGS: usize = 256;
/// The base game's casing model, which the stock shell pack draws.
const STOCK_SHELL_MODEL: &str = "add-ons/weapon_gun/gunshell.dts";

#[derive(Clone, Debug, Default)]
pub struct WeaponDebrisDiagnostics {
    pub accepted_cues: u64,
    pub duplicate_cues: u64,
    pub missing_pose_expired: u64,
    pub invalid_cues: u64,
    pub body_capacity_drops: u64,
    pub pending_capacity_drops: u64,
    pub collision_queries: u64,
    pub bounces: u64,
    pub settled: u64,
    /// Casings dropped because the collision sweep returned no usable hit.
    pub invalid_collisions: u64,
    pub capped_frame_time: u64,
}
#[derive(Clone, Copy, Debug)]
pub struct WeaponDebrisLimits {
    pub bodies: usize,
    pub pending: usize,
}
impl Default for WeaponDebrisLimits {
    fn default() -> Self {
        Self {
            bodies: MAX_BODIES,
            pending: MAX_PENDING,
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
struct Pack {
    schema_version: u32,
    id: String,
    weapons_sha256: String,
    models: Vec<ModelResource>,
    textures: Vec<TextureResource>,
    shell: ShellDefinition,
}
#[derive(Clone, Debug, Deserialize)]
struct ModelResource {
    id: String,
    file: String,
    native_sha256: String,
}
#[derive(Clone, Debug, Deserialize)]
struct TextureResource {
    id: String,
    file: String,
    source_sha256: String,
    width: u32,
    height: u32,
}
#[derive(Clone, Debug, Deserialize)]
struct ShellDefinition {
    model: String,
    lifetime_seconds: f32,
    min_spin_degrees_per_second: f32,
    max_spin_degrees_per_second: f32,
    elasticity: f32,
    friction: f32,
    bounces: u32,
    static_on_max_bounce: bool,
    snap_on_max_bounce: bool,
    fade: bool,
    gravity_multiplier: f32,
    exit_direction: [f32; 3],
    exit_offset: [f32; 3],
    exit_variance_degrees: f32,
    velocity: f32,
    /// World-axis acceleration, native units per second squared; absent, it
    /// is `gravity_multiplier` times Torque's debris gravity, downward.
    #[serde(default)]
    acceleration: Option<[f32; 3]>,
    /// Fraction of each world axis's velocity lost per second.
    #[serde(default)]
    damping: [f32; 3],
    /// Most it turns about each axis, turns per second; absent, one random
    /// axis at the spin range above.
    #[serde(default)]
    axis_spin: Option<[f32; 3]>,
    /// Spin picked again on every bounce.
    #[serde(default)]
    respin_on_bounce: bool,
    /// Pitch and yaw spread of the throw, degrees; absent, `exit_variance_degrees`
    /// turns it about Y.
    #[serde(default)]
    exit_spread: Option<[f32; 2]>,
    /// Most the speed differs from `velocity` either way; absent, 8% of it.
    #[serde(default)]
    velocity_variance: Option<f32>,
    /// A bounce leaving it slower than this comes to rest.
    #[serde(default)]
    rest_speed: Option<f32>,
    /// Sound profile played where it lands.
    #[serde(default)]
    sound: String,
    /// Sound profile by surface kind, over `sound`.
    #[serde(default)]
    landing_sounds: std::collections::BTreeMap<String, String>,
    /// Direction and offset are in the owner's yaw frame.
    #[serde(default)]
    owner_frame: bool,
    /// Share of the owner's velocity it starts with.
    #[serde(default = "full_inherit")]
    inherit_velocity: f32,
    /// The start is traced from the eject point and stops at a surface.
    #[serde(default)]
    clip_start: bool,
}
fn full_inherit() -> f32 {
    1.
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn validate_shell(d: &ShellDefinition) -> Result<()> {
    ensure!(
        d.model == "v20.weapon_debris.gun_shell"
            && d.lifetime_seconds.is_finite()
            && (0.01..=30.).contains(&d.lifetime_seconds)
            && d.min_spin_degrees_per_second.is_finite()
            && d.max_spin_degrees_per_second.is_finite()
            && d.min_spin_degrees_per_second <= d.max_spin_degrees_per_second
            && (0. ..=1.).contains(&d.elasticity)
            && (0. ..=1.).contains(&d.friction)
            && d.bounces <= 32
            && d.static_on_max_bounce
            && !d.snap_on_max_bounce
            && d.fade
            && d.gravity_multiplier.is_finite()
            && (0. ..=20.).contains(&d.gravity_multiplier)
            && d.exit_direction.iter().all(|v| v.is_finite())
            && Vec3::from_array(d.exit_direction).length_squared() > 1e-8
            && d.exit_offset
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 100.)
            && d.exit_variance_degrees.is_finite()
            && (0. ..=180.).contains(&d.exit_variance_degrees)
            && d.velocity.is_finite()
            && (0. ..=200.).contains(&d.velocity),
        "invalid native shell definition"
    );
    Ok(())
}

/// Shared immutable original model geometry and source texture images. Upload
/// `shell_scene` once, then render `instances()` through `GpuInstances`.
pub struct WeaponDebrisAssets {
    pub pack_id: String,
    pub shell_scene: SceneData,
    shell: ShellDefinition,
}
impl WeaponDebrisAssets {
    pub fn load(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let bytes = crate::materials::read_resource(&root, "pack.json", 8 * 1024 * 1024)?;
        let pack: Pack = serde_json::from_slice(&bytes)?;
        ensure!(
            pack.schema_version == 1 && pack.id == "v20.weapon-debris.001",
            "unsupported debris pack"
        );
        ensure!(
            valid_hash(&pack.weapons_sha256),
            "invalid weapons identity hash"
        );
        ensure!(
            pack.models.len() == 2 && pack.textures.len() == 2,
            "unexpected debris resource inventory"
        );
        validate_shell(&pack.shell)?;
        ensure!(
            pack.models.iter().all(|m| valid_hash(&m.native_sha256)
                && bri_content::brick_materials::safe_relative(&m.file))
                && pack.textures.iter().all(|t| valid_hash(&t.source_sha256)
                    && bri_content::brick_materials::safe_relative(&t.file)),
            "invalid debris resource path or hash"
        );
        ensure!(
            pack.models
                .iter()
                .filter(|m| m.id == pack.shell.model)
                .count()
                == 1,
            "shell model reference must resolve exactly once"
        );
        ensure!(
            pack.textures
                .iter()
                .map(|t| t.width as u64 * t.height as u64)
                .sum::<u64>()
                <= 16 * 1024 * 1024,
            "debris decoded texture budget exceeded"
        );
        let mut textures = BTreeMap::new();
        for resource in &pack.textures {
            ensure!(
                resource.width > 0
                    && resource.height > 0
                    && resource.width <= 4096
                    && resource.height <= 4096,
                "invalid debris texture dimensions"
            );
            let bytes = crate::materials::read_resource(&root, &resource.file, 16 * 1024 * 1024)?;
            ensure!(
                sha(&bytes) == resource.source_sha256,
                "debris texture checksum mismatch: {}",
                resource.id
            );
            let reader =
                image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
            ensure!(
                reader.into_dimensions()? == (resource.width, resource.height),
                "debris texture dimensions changed"
            );
            let image = image::load_from_memory(&bytes)?.to_rgba8();
            textures.insert(
                resource.id.clone(),
                SceneImage {
                    label: resource.id.clone(),
                    width: resource.width,
                    height: resource.height,
                    rgba: image.into_raw(),
                    srgb: true,
                },
            );
        }
        let mut vertex_budget = 0usize;
        let mut shapes = BTreeMap::new();
        for resource in &pack.models {
            let bytes = crate::materials::read_resource(&root, &resource.file, 32 * 1024 * 1024)?;
            ensure!(
                sha(&bytes) == resource.native_sha256,
                "debris model checksum mismatch: {}",
                resource.id
            );
            let shape: Shape = bri_gltf::read_model(&bytes)?;
            vertex_budget += shape
                .meshes
                .iter()
                .flatten()
                .map(|m| m.positions.len())
                .sum::<usize>();
            ensure!(
                vertex_budget <= 2_000_000,
                "debris geometry budget exceeded"
            );
            shapes.insert(resource.id.clone(), shape);
        }
        let shape = shapes
            .get(&pack.shell.model)
            .context("shell model missing from pack")?;
        let shell_resource = pack
            .models
            .iter()
            .find(|m| m.id == pack.shell.model)
            .context("shell model missing from pack")?;
        let pose = sample(shape, None, 0.)?;
        let mut scene = SceneData {
            id: shell_resource.id.clone(),
            name: "Original v20 gunShell DTS".into(),
            ..Default::default()
        };
        let mut texture_ids = BTreeMap::new();
        for (id, image) in textures {
            texture_ids.insert(id, scene.images.len());
            scene.images.push(image);
        }
        let mut bindings = Vec::new();
        for material in &shape.materials {
            // The original casing uses its authored black50/yellow reflectance
            // slots. They are retained as texture images; the generic runtime
            // treats them as source color maps because the renderer has no cubemap.
            let image_id = match material.name.to_ascii_lowercase().as_str() {
                "black50" => "gun_black50",
                "yellow" => "gun_yellow",
                name => anyhow::bail!("unbound original shell material {name}"),
            };
            let image = *texture_ids
                .get(image_id)
                .with_context(|| format!("missing source texture {image_id}"))?;
            let mut native =
                Material::vertex_lit(format!("weapon-debris/{}", material.name), image);
            bri_render::shape_material::apply(&mut native, material, "weapon-debris", |blend| {
                Ok(if blend != "opaque" {
                    AlphaMode::Blend
                } else {
                    AlphaMode::Opaque
                })
            })?;
            bindings.push(scene.materials.len());
            scene.materials.push(native);
        }
        let fallback = scene.materials.len();
        scene
            .materials
            .push(Material::vertex_lit("unassigned original shell face", 0));
        let detail = shape
            .details
            .iter()
            .enumerate()
            .filter(|(_, d)| !d.collision)
            .max_by(|(_, a), (_, b)| a.pixel_threshold.total_cmp(&b.pixel_threshold))
            .map(|(i, _)| i)
            .context("shell model has no visible detail")?;
        scene.append_shape(
            ShapeInstance {
                shape,
                pose: &pose,
                detail,
                transform: Mat4::IDENTITY,
                materials: &bindings,
                translucent_materials: None,
                unassigned_material: fallback,
            },
            |_| Some([1.; 4]),
        )?;
        scene.validate()?;
        Ok(Self {
            pack_id: pack.id,
            shell_scene: scene,
            shell: pack.shell,
        })
    }
}

/// A native image's mesh casing's motion, from the numbers its pack authors.
fn native_shell(mesh: &bri_weapons::ShellMesh) -> ShellDefinition {
    ShellDefinition {
        model: mesh.model.clone(),
        lifetime_seconds: mesh.lifetime,
        min_spin_degrees_per_second: 0.,
        max_spin_degrees_per_second: 0.,
        elasticity: mesh.bounce,
        friction: 0.,
        bounces: 32,
        static_on_max_bounce: false,
        snap_on_max_bounce: false,
        fade: false,
        gravity_multiplier: 0.,
        exit_direction: mesh.exit_direction,
        exit_offset: mesh.exit_offset,
        exit_variance_degrees: 0.,
        velocity: mesh.velocity,
        exit_spread: Some(mesh.exit_variance),
        velocity_variance: Some(mesh.velocity_variance),
        acceleration: Some(mesh.acceleration),
        damping: mesh.damping,
        axis_spin: Some(mesh.spin),
        respin_on_bounce: mesh.respin_on_bounce,
        rest_speed: Some(mesh.rest_speed),
        sound: mesh.sound.clone(),
        landing_sounds: mesh.landing_sounds.clone(),
        owner_frame: mesh.owner_frame,
        inherit_velocity: mesh.inherit_velocity,
        clip_start: mesh.clip_start,
    }
}

/// An Add-On casing's motion from its `DebrisData` and its image's shell
/// fields, held to the ranges the stock shell is.
fn add_on_shell(model: &str, casing: &bri_weapons::debris::Casing) -> ShellDefinition {
    let d = &casing.debris;
    let finite = |v: f32, default: f32| if v.is_finite() { v } else { default };
    let direction = Vec3::from_array(casing.exit_direction);
    let spin = d.spin.map(|v| finite(v, 0.).clamped(-100_000., 100_000.));
    ShellDefinition {
        model: model.to_owned(),
        lifetime_seconds: finite(d.lifetime, 3.).clamped(0.01, 30.),
        min_spin_degrees_per_second: spin[0].min(spin[1]),
        max_spin_degrees_per_second: spin[0].max(spin[1]),
        elasticity: finite(d.elasticity, 0.3).clamped(0., 1.),
        friction: finite(d.friction, 0.2).clamped(0., 1.),
        bounces: d.bounces.min(32),
        static_on_max_bounce: d.static_on_max_bounce,
        snap_on_max_bounce: d.snap_on_max_bounce,
        fade: d.fade,
        gravity_multiplier: finite(d.gravity, 1.).clamped(0., 20.),
        exit_direction: if direction.is_finite() && direction.length_squared() > 1e-8 {
            casing.exit_direction
        } else {
            [1., 1., 0.]
        },
        exit_offset: casing
            .exit_offset
            .map(|v| finite(v, 0.).clamped(-100., 100.)),
        exit_variance_degrees: finite(casing.exit_variance, 20.).clamped(0., 180.),
        velocity: finite(casing.velocity, 1.).clamped(0., 200.),
        exit_spread: None,
        velocity_variance: None,
        acceleration: None,
        damping: [0.; 3],
        axis_spin: None,
        respin_on_bounce: false,
        rest_speed: None,
        sound: String::new(),
        landing_sounds: Default::default(),
        owner_frame: false,
        inherit_velocity: 1.,
        clip_start: false,
    }
}

#[cfg(test)]
impl WeaponDebrisAssets {
    /// The stock shell's motion with no model, for tests without content.
    pub(crate) fn stock_for_test() -> Self {
        Self {
            pack_id: "test".into(),
            shell_scene: SceneData::default(),
            shell: ShellDefinition {
                model: "v20.weapon_debris.gun_shell".into(),
                lifetime_seconds: 2.,
                min_spin_degrees_per_second: -400.,
                max_spin_degrees_per_second: 200.,
                elasticity: 0.5,
                friction: 0.2,
                bounces: 3,
                static_on_max_bounce: true,
                snap_on_max_bounce: false,
                fade: true,
                gravity_multiplier: 2.,
                exit_direction: [1., 1., 1.3],
                exit_offset: [0.; 3],
                exit_variance_degrees: 15.,
                velocity: 7.,
                exit_spread: None,
                velocity_variance: None,
                acceleration: None,
                damping: [0.; 3],
                axis_spin: None,
                respin_on_bounce: false,
                rest_speed: None,
                sound: String::new(),
                landing_sounds: Default::default(),
                owner_frame: false,
                inherit_velocity: 1.,
                clip_start: false,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebrisInstance {
    pub cue_id: u64,
    pub transform: Mat4,
    pub tint: [f32; 4],
}
#[derive(Clone, Debug)]
pub struct DebrisHit {
    /// Fraction along the tested segment, in `[0,1]`.
    pub fraction: f32,
    pub normal: Vec3,
    /// Kind of surface struck, for a per-surface landing sound.
    pub surface: Option<String>,
}
struct Body {
    cue_id: u64,
    /// An Add-On casing's index in `WeaponDebris::casings`, or the stock
    /// shell.
    casing: Option<usize>,
    position: Vec3,
    velocity: Vec3,
    rotation: Quat,
    spin_axis: Vec3,
    spin: f32,
    age: f32,
    bounces_left: u32,
    settled: bool,
    /// Where it left the gun, until its first step has been swept from there.
    clip_from: Option<Vec3>,
}
struct Pending {
    cue: Cue,
    queued_at: f64,
    inherited_velocity: Vec3,
    owner_yaw: f32,
}

/// Per-session deterministic shell bodies. The owner must feed ordered reliable
/// `WeaponShell` cues exactly once and provide poses from its animated image.
pub struct WeaponDebris {
    assets: WeaponDebrisAssets,
    /// Images whose casing has its own model, and how they throw it.
    casings: Vec<ShellDefinition>,
    by_image: BTreeMap<String, usize>,
    limits: WeaponDebrisLimits,
    bodies: BTreeMap<u64, Body>,
    pending: VecDeque<Pending>,
    cursor: u64,
    /// Casings thrown without a cue (`eject`), for their ids.
    ejected: u64,
    /// Where casings landed that have a sound, until `take_sounds`.
    sounds: Vec<(String, [f32; 3])>,
    seconds: f64,
    accumulator: f64,
    pub diagnostics: WeaponDebrisDiagnostics,
}
/// The id bit of casings thrown without a cue (`WeaponDebris::eject`).
const EJECTED_IDS: u64 = 1 << 63;
impl WeaponDebris {
    pub fn new(assets: WeaponDebrisAssets, limits: WeaponDebrisLimits) -> Result<Self> {
        ensure!(
            (1..=MAX_BODIES).contains(&limits.bodies)
                && (1..=MAX_PENDING).contains(&limits.pending),
            "invalid weapon debris limits"
        );
        validate_shell(&assets.shell)?;
        Ok(Self {
            assets,
            casings: Vec::new(),
            by_image: BTreeMap::new(),
            limits,
            bodies: BTreeMap::new(),
            pending: VecDeque::new(),
            cursor: 0,
            ejected: 0,
            sounds: Vec::new(),
            seconds: 0.,
            accumulator: 0.,
            diagnostics: Default::default(),
        })
    }
    pub fn reset(&mut self, checkpoint_cue_cursor: u64) {
        self.bodies.clear();
        self.pending.clear();
        self.cursor = checkpoint_cue_cursor;
        self.seconds = 0.;
        self.accumulator = 0.;
        self.diagnostics = Default::default();
    }
    pub fn clear(&mut self) {
        self.reset(0);
    }
    /// The landing sounds of casings since the last call: profile and place.
    pub fn take_sounds(&mut self) -> Vec<(String, [f32; 3])> {
        std::mem::take(&mut self.sounds)
    }
    pub fn cue_cursor(&self) -> u64 {
        self.cursor
    }
    pub fn assets(&self) -> &WeaponDebrisAssets {
        &self.assets
    }
    pub fn active_count(&self) -> usize {
        self.bodies.len()
    }
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
    /// Images whose `casing` (`bri_weapons::debris::casings`) has a model
    /// of its own that `has_model` can draw throw it, with its own motion;
    /// others (the base game's `gunShellDebris`, a model that did not
    /// convert) throw the stock shell. Returns the Add-On problems of what
    /// was left out.
    pub fn set_casings(
        &mut self,
        pack: &bri_weapons::Pack,
        has_model: impl Fn(&str) -> bool,
    ) -> Vec<bri_package::health::Problem> {
        let mut notes = Vec::new();
        self.casings.clear();
        self.by_image.clear();
        // Casings thrown under the old list go with it.
        self.bodies.retain(|_, b| b.casing.is_none());
        for (image, casing) in bri_weapons::debris::casings(pack) {
            let model = casing.debris.model.replace('\\', "/").to_ascii_lowercase();
            if model.is_empty() || model == STOCK_SHELL_MODEL {
                continue;
            }
            let problem = |effect: String| {
                bri_package::health::Problem::new(
                    bri_weapons::add_on_of(&image).unwrap_or(&image),
                    bri_package::health::Kind::Model,
                    &model,
                    effect,
                )
                .used_by(format!("image {image} casing"))
            };
            if !has_model(&model) {
                notes.push(problem(
                    "is not loaded, so it throws the stock shell".into(),
                ));
                continue;
            }
            if self.casings.len() == MAX_CASINGS {
                notes.push(problem(format!(
                    "more than {MAX_CASINGS} casings, so it throws the stock shell"
                )));
                continue;
            }
            self.casings.push(add_on_shell(&model, &casing));
            let index = self.casings.len() - 1;
            self.by_image.insert(image, index);
        }
        for (image, mesh) in pack
            .images
            .iter()
            .filter_map(|(id, i)| Some((id, i.shell_mesh.as_ref()?)))
        {
            if !has_model(&mesh.model) {
                notes.push(
                    bri_package::health::Problem::new(
                        bri_weapons::add_on_of(image).unwrap_or(image),
                        bri_package::health::Kind::Model,
                        &mesh.model,
                        "is not loaded, so it throws the stock shell".to_owned(),
                    )
                    .used_by(format!("image {image} casing")),
                );
                continue;
            }
            if self.casings.len() == MAX_CASINGS {
                continue;
            }
            self.casings.push(native_shell(mesh));
            self.by_image.insert(image.clone(), self.casings.len() - 1);
        }
        notes
    }
    fn shell(&self, body: &Body) -> &ShellDefinition {
        body.casing
            .and_then(|i| self.casings.get(i))
            .unwrap_or(&self.assets.shell)
    }
    fn fade(&self, body: &Body) -> f32 {
        let d = self.shell(body);
        if d.fade {
            (1. - body.age / d.lifetime_seconds).clamped(0., 1.)
        } else {
            1.
        }
    }
    /// Stock shells, drawn from `WeaponDebrisAssets::shell_scene`.
    pub fn instances(&self) -> impl Iterator<Item = DebrisInstance> + '_ {
        self.bodies
            .values()
            .filter(|b| b.casing.is_none())
            .map(|b| DebrisInstance {
                cue_id: b.cue_id,
                transform: Mat4::from_rotation_translation(b.rotation, b.position),
                tint: [1., 1., 1., self.fade(b)],
            })
    }
    /// Add-On casings: model key, transform and tint, for the item
    /// renderer (`WorldItems::set_loose`).
    pub fn model_instances(&self) -> impl Iterator<Item = (String, Mat4, [f32; 4])> + '_ {
        self.bodies.values().filter_map(|b| {
            let d = self.casings.get(b.casing?)?;
            Some((
                d.model.clone(),
                Mat4::from_rotation_translation(b.rotation, b.position),
                [1., 1., 1., self.fade(b)],
            ))
        })
    }
    /// Missing poses remain pending for at most 0.5 cosmetic seconds. `pose`
    /// must resolve `(actor,image,hand)` to the exact authored shell-eject node.
    pub fn cues(
        &mut self,
        cues: &[Cue],
        mut pose: impl FnMut(u64, &str, u8) -> Option<Mat4>,
        mut owner: impl FnMut(u64) -> (Vec3, f32),
    ) -> Result<()> {
        let mut previous = None;
        for cue in cues {
            cue.validate()?;
            ensure!(
                previous.is_none_or(|last| cue.id > last),
                "unordered weapon debris cues"
            );
            previous = Some(cue.id);
        }
        for cue in cues {
            let CueKind::WeaponShell { actor, image, hand } = &cue.kind else {
                continue;
            };
            if cue.id <= self.cursor {
                self.diagnostics.duplicate_cues += 1;
                continue;
            }
            ensure!(cue.id > 0, "invalid shell cue id");
            self.cursor = cue.id;
            let (inherited, owner_yaw) = owner(*actor);
            if !inherited.is_finite() {
                self.diagnostics.invalid_cues += 1;
                continue;
            }
            if let Some(transform) = pose(*actor, image, *hand) {
                self.spawn(cue, transform, inherited, owner_yaw)?;
            } else if self.pending.len() < self.limits.pending {
                self.pending.push_back(Pending {
                    cue: cue.clone(),
                    queued_at: self.seconds,
                    inherited_velocity: inherited,
                    owner_yaw,
                });
            } else {
                self.diagnostics.pending_capacity_drops += 1;
            }
            self.diagnostics.accepted_cues += 1;
        }
        Ok(())
    }
    fn spawn(&mut self, cue: &Cue, eject: Mat4, inherited: Vec3, owner_yaw: f32) -> Result<()> {
        let image = match &cue.kind {
            CueKind::WeaponShell { image, .. } => Some(image.as_str()),
            _ => None,
        };
        self.throw(cue.id, image, eject, inherited, owner_yaw)
    }
    /// Throw image `image`'s casing from `eject` now, without a cue: a gun
    /// on a vehicle (`ActorEffects::take_ejected`), whose firing is not a
    /// held image's. Casings are cosmetic, so each client throws its own.
    pub fn eject(&mut self, image: &str, eject: Mat4, inherited: Vec3) -> Result<()> {
        if !inherited.is_finite() {
            self.diagnostics.invalid_cues += 1;
            return Ok(());
        }
        // Their own ids, above any cue's.
        self.ejected = self.ejected.wrapping_add(1);
        let id = EJECTED_IDS | (self.ejected & !EJECTED_IDS);
        self.throw(id, Some(image), eject, inherited, 0.)
    }
    fn throw(
        &mut self,
        id: u64,
        image: Option<&str>,
        eject: Mat4,
        inherited: Vec3,
        owner_yaw: f32,
    ) -> Result<()> {
        ensure!(
            eject.is_finite() && eject.determinant() > 1e-8 && eject.w_axis.w == 1.,
            "invalid shell-eject transform"
        );
        if self.bodies.len() >= self.limits.bodies {
            self.diagnostics.body_capacity_drops += 1;
            return Ok(());
        }
        let casing = image.and_then(|image| self.by_image.get(image).copied());
        let d = casing
            .and_then(|i| self.casings.get(i))
            .unwrap_or(&self.assets.shell);
        let mut rng = Deterministic(id ^ 0x9e37_79b9_7f4a_7c15);
        let dir = Vec3::from_array(d.exit_direction).normalize();
        // Engine-family assumption: shellExitVariance is a symmetric azimuthal
        // spread around the authored local ejection vector; Torque source only
        // exposes the scalar parameter, not the proprietary sampling routine.
        let local = match d.exit_spread {
            Some([pitch, yaw]) => {
                Quat::from_rotation_y(rng.signed() * yaw.to_radians())
                    * Quat::from_rotation_x(rng.signed() * pitch.to_radians())
                    * dir
            }
            None => {
                Quat::from_rotation_y(rng.signed() * d.exit_variance_degrees.to_radians()) * dir
            }
        };
        let offset = Vec3::from_array(d.exit_offset);
        let (direction, position) = if d.owner_frame && owner_yaw.is_finite() {
            // The owner's yaw turns the throw, not the animated eject node.
            let frame = Quat::from_rotation_y(-owner_yaw);
            (
                (frame * local).normalize(),
                eject.transform_point3(Vec3::ZERO) + frame * offset,
            )
        } else {
            (
                eject.transform_vector3(local).normalize(),
                eject.transform_point3(offset),
            )
        };
        let speed = d.velocity;
        let variation = match d.velocity_variance {
            Some(v) if speed > 0. => rng.signed() * v / speed,
            Some(_) => 0.,
            None => rng.signed() * 0.08,
        };
        let spin = (d.min_spin_degrees_per_second
            + rng.unit() * (d.max_spin_degrees_per_second - d.min_spin_degrees_per_second))
            .to_radians();
        let (spin_axis, spin) = match d.axis_spin {
            Some(turns) => spin_about(&mut rng, turns),
            None => (
                Vec3::new(rng.signed(), rng.signed(), rng.signed()).normalize_or_zero(),
                spin,
            ),
        };
        let start = eject.to_scale_rotation_translation().1;
        self.bodies.insert(
            id,
            Body {
                cue_id: id,
                casing,
                position,
                velocity: direction * (speed * (1. + variation)) + inherited * d.inherit_velocity,
                rotation: start,
                spin_axis,
                spin,
                age: 0.,
                bounces_left: d.bounces,
                settled: false,
                clip_from: d.clip_start.then(|| eject.transform_point3(Vec3::ZERO)),
            },
        );
        Ok(())
    }
    /// Advance at a fixed 120 Hz with bounded frame catch-up. Collision is a
    /// caller-supplied cosmetic sweep; gameplay and authoritative physics stay
    /// in the host. `pose` retries deferred image attachments.
    pub fn advance(
        &mut self,
        dt: f32,
        mut pose: impl FnMut(u64, &str, u8) -> Option<Mat4>,
        mut sweep: impl FnMut(Vec3, Vec3) -> Option<DebrisHit>,
    ) -> Result<()> {
        // A frame that took long (a stall, a slow capture) is not a fault:
        // the catch-up below is capped, so any length of one is safe.
        ensure!(dt.is_finite() && dt >= 0., "invalid debris frame delta");
        let applied = f64::from(dt).min(MAX_FRAME_SECONDS);
        if f64::from(dt) > MAX_FRAME_SECONDS {
            self.diagnostics.capped_frame_time += 1;
        }
        self.seconds += applied;
        self.accumulator += applied;
        let mut pending = std::mem::take(&mut self.pending);
        while let Some(item) = pending.pop_front() {
            if let CueKind::WeaponShell { actor, image, hand } = &item.cue.kind {
                if let Some(transform) = pose(*actor, image, *hand) {
                    self.spawn(
                        &item.cue,
                        transform,
                        item.inherited_velocity,
                        item.owner_yaw,
                    )?;
                } else if self.seconds - item.queued_at >= PENDING_SECONDS {
                    self.diagnostics.missing_pose_expired += 1;
                } else if self.pending.len() < self.limits.pending {
                    self.pending.push_back(item);
                } else {
                    self.diagnostics.pending_capacity_drops += 1;
                }
            }
        }
        let steps = (self.accumulator / FIXED_STEP).floor() as usize;
        self.accumulator -= steps as f64 * FIXED_STEP;
        let stock = self.assets.shell.clone();
        let casings = self.casings.clone();
        for _ in 0..steps {
            let dt = FIXED_STEP as f32;
            let ids: Vec<_> = self.bodies.keys().copied().collect();
            for id in ids {
                let Some(body) = self.bodies.get_mut(&id) else {
                    continue;
                };
                let d = body.casing.and_then(|i| casings.get(i)).unwrap_or(&stock);
                body.age += dt;
                if body.age >= d.lifetime_seconds {
                    self.bodies.remove(&id);
                    continue;
                }
                if !body.settled {
                    body.velocity += match d.acceleration {
                        Some(a) => Vec3::from_array(a),
                        None => Vec3::new(0., -9.81 * d.gravity_multiplier, 0.),
                    } * dt;
                    body.velocity *= (Vec3::ONE - Vec3::from_array(d.damping) * dt).max(Vec3::ZERO);
                    if let Some(origin) = body.clip_from.take()
                        && let Some(hit) = sweep(origin, body.position)
                        && hit.fraction.is_finite()
                        && hit.normal.is_finite()
                    {
                        // The gun's muzzle is behind a wall: stop at the wall.
                        let at = origin.lerp(body.position, hit.fraction.clamped(0., 1.));
                        body.position = at + hit.normal.normalize_or_zero() * CLIP_MARGIN;
                    }
                    let from = body.position;
                    let to = from + body.velocity * dt;
                    self.diagnostics.collision_queries += 1;
                    if let Some(hit) = sweep(from, to) {
                        // A ray that starts inside a brick reports a zero
                        // normal (normalized to NaN). A cosmetic casing is
                        // never worth the game: drop it and note it once.
                        if !(hit.fraction.is_finite()
                            && (0. ..=1.).contains(&hit.fraction)
                            && hit.normal.is_finite()
                            && (hit.normal.length_squared() - 1.).abs() < 0.01)
                        {
                            if self.diagnostics.invalid_collisions == 0 {
                                eprintln!(
                                    "Weapon debris: dropped a casing on an invalid collision \
                                     (fraction {}, normal {})",
                                    hit.fraction, hit.normal
                                );
                            }
                            self.diagnostics.invalid_collisions += 1;
                            self.bodies.remove(&id);
                            continue;
                        }
                        let normal = hit.normal.normalize();
                        // A cosmetic sweep stops on the surface. Leaving the
                        // next ray exactly there makes a two-sided map triangle
                        // report another hit at distance zero while the casing
                        // is moving away, reversing it and replaying its sound.
                        // Use the same contact separation as the initial clip.
                        body.position =
                            from.lerp(to, hit.fraction.clamped(0., 1.)) + normal * CLIP_MARGIN;
                        let vn = body.velocity.dot(normal);
                        // The speed a fall through the contact separation
                        // gives: an impact slower than this is noise, and a
                        // rebound that cannot clear the separation again is
                        // the casing lying on the surface.
                        let separation_speed =
                            (2. * match d.acceleration {
                                Some(a) => Vec3::from_array(a).length(),
                                None => 9.81 * d.gravity_multiplier,
                            } * CLIP_MARGIN)
                                .sqrt();
                        let landing = -vn > separation_speed;
                        if vn < 0. {
                            let normal_v = normal * vn;
                            let tangent = body.velocity - normal_v;
                            body.velocity = tangent * (1. - d.friction) - normal_v * d.elasticity;
                        }
                        body.bounces_left = body.bounces_left.saturating_sub(1);
                        self.diagnostics.bounces += 1;
                        let sound = hit
                            .surface
                            .as_ref()
                            .and_then(|kind| d.landing_sounds.get(kind))
                            .unwrap_or(&d.sound);
                        if landing && !sound.is_empty() && self.sounds.len() < 16 {
                            self.sounds.push((sound.clone(), body.position.to_array()));
                        }
                        if d.respin_on_bounce
                            && let Some(turns) = d.axis_spin
                        {
                            let mut rng = Deterministic(id ^ u64::from(body.age.to_bits()) << 32);
                            (body.spin_axis, body.spin) = spin_about(&mut rng, turns);
                        }
                        let on_floor = normal.y > FLOOR_NORMAL_Y
                            && body.velocity.dot(normal) <= separation_speed;
                        if on_floor || d.rest_speed.is_some_and(|r| body.velocity.length() < r) {
                            body.settled = true;
                            body.velocity = Vec3::ZERO;
                            self.diagnostics.settled += 1;
                        }
                        if !body.settled && body.bounces_left == 0 && d.static_on_max_bounce {
                            body.settled = true;
                            body.velocity = Vec3::ZERO;
                            self.diagnostics.settled += 1;
                        }
                    } else {
                        body.position = to;
                    }
                    body.rotation = (Quat::from_axis_angle(body.spin_axis, body.spin * dt)
                        * body.rotation)
                        .normalize();
                }
            }
        }
        Ok(())
    }
}
/// A turn rate about each axis, up to `turns` per second either way, as an
/// axis and a rate in radians per second.
fn spin_about(rng: &mut Deterministic, turns: [f32; 3]) -> (Vec3, f32) {
    let rate = Vec3::from_array(turns) * Vec3::new(rng.signed(), rng.signed(), rng.signed());
    (
        rate.normalize_or_zero(),
        rate.length() * std::f32::consts::TAU,
    )
}
struct Deterministic(u64);
impl Deterministic {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f32 {
        ((self.next() >> 40) as f32) / (1u32 << 24) as f32
    }
    fn signed(&mut self) -> f32 {
        self.unit() * 2. - 1.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }
    fn cue(id: u64) -> Cue {
        Cue {
            id,
            tick: id,
            kind: CueKind::WeaponShell {
                actor: 7,
                image: "v20.image.gunimage".into(),
                hand: 0,
            },
            position: [0.; 3],
        }
    }
    /// The debris pack a test runs on: the made-up one
    /// (`crate::testing::weapon_debris`) or the generated v20 one.
    struct Debris {
        content: bool,
    }
    impl Debris {
        fn synthetic() -> Result<Self> {
            Ok(Self { content: false })
        }
        fn content() -> Result<Self> {
            Ok(Self { content: true })
        }
        fn assets(&self) -> Result<WeaponDebrisAssets> {
            if !self.content {
                return crate::testing::weapon_debris::assets();
            }
            let base = bri_package::packages::PackageSet::base();
            // The debris pack merged into the weapons pack; without its own
            // role, pack.json and the shell assets live in the weapons dir.
            let pack = match base.role("weapon_debris") {
                Ok(package) => package.dir.clone(),
                Err(_) => base.role("weapons")?.dir.clone(),
            };
            WeaponDebrisAssets::load(&root().join("content").join(pack))
        }
    }
    crate::testing::synthetic_and_content!(
        Debris: native_shell_model_and_texture_bindings_load_without_substitutes,
        cue_delivery_is_once_deferred_pose_can_resolve_and_disconnect_resets,
        a_zero_normal_hit_drops_the_casing_instead_of_failing,
        unresolved_pose_expires_and_native_bounces_are_bounded
    );
    fn malformed_pack(root: &Path, shell_patch: serde_json::Value, model_file: &str) {
        std::fs::create_dir_all(root).unwrap();
        let mut shell = serde_json::json!({"model":"v20.weapon_debris.gun_shell","lifetime_seconds":2.0,
            "min_spin_degrees_per_second":-400.0,"max_spin_degrees_per_second":200.0,"elasticity":0.5,
            "friction":0.2,"bounces":3,"static_on_max_bounce":true,"snap_on_max_bounce":false,
            "fade":true,"gravity_multiplier":2.0,"exit_direction":[1.0,1.0,1.3],
            "exit_offset":[0.0,0.0,0.0],"exit_variance_degrees":15.0,"velocity":7.0});
        if let (Some(dst), Some(src)) = (shell.as_object_mut(), shell_patch.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        let hash = "0".repeat(64);
        let pack = serde_json::json!({"schema_version":1,"id":"v20.weapon-debris.001","weapons_sha256":hash,
            "models":[{"id":"v20.weapon_debris.gun_shell","file":model_file,"native_sha256":hash},
                {"id":"v20.weapon_debris.rocket_explosion_sphere","file":"models/rocket.json","native_sha256":hash}],
            "textures":[{"id":"gun_black50","file":"textures/black.png","source_sha256":hash,"width":16,"height":16},
                {"id":"gun_yellow","file":"textures/yellow.png","source_sha256":hash,"width":16,"height":16}],"shell":shell});
        std::fs::write(root.join("pack.json"), serde_json::to_vec(&pack).unwrap()).unwrap();
    }
    fn scratch() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "weapon-debris-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn malformed_pack_rejects_escaping_paths_before_resource_reads() {
        let root = scratch();
        malformed_pack(&root, serde_json::json!({}), "../outside.json");
        let error = WeaponDebrisAssets::load(&root).err().unwrap().to_string();
        assert!(error.contains("invalid debris resource path"), "{error}");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn malformed_pack_rejects_out_of_range_physics_before_resource_reads() {
        let root = scratch();
        malformed_pack(
            &root,
            serde_json::json!({"gravity_multiplier":99.0}),
            "models/shell.json",
        );
        let error = WeaponDebrisAssets::load(&root).err().unwrap().to_string();
        assert!(error.contains("invalid native shell definition"), "{error}");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn malformed_pack_manifest_is_byte_bounded() {
        let root = scratch();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("pack.json"), vec![b' '; 8 * 1024 * 1024 + 1]).unwrap();
        let error = WeaponDebrisAssets::load(&root).err().unwrap().to_string();
        assert!(error.contains("Oversized native brick resource"), "{error}");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn native_shell_model_and_texture_bindings_load_without_substitutes(fx: &Debris) -> Result<()> {
        let assets = fx.assets()?;
        assert_eq!(assets.pack_id, "v20.weapon-debris.001");
        assert!(!assets.shell_scene.vertices.is_empty());
        assert!(!assets.shell_scene.indices.is_empty());
        assert!(assets.shell_scene.images.len() >= 2);
        assert!(
            assets
                .shell_scene
                .images
                .iter()
                .any(|i| i.label == "gun_black50")
        );
        assert!(
            assets
                .shell_scene
                .images
                .iter()
                .any(|i| i.label == "gun_yellow")
        );
        assert!(
            assets
                .shell_scene
                .batches
                .iter()
                .all(|b| b.material < assets.shell_scene.materials.len())
        );
        Ok(())
    }

    #[test]
    fn a_frame_that_took_seconds_is_capped_not_refused() -> Result<()> {
        let fx = Debris::synthetic()?;
        let mut world = WeaponDebris::new(fx.assets()?, WeaponDebrisLimits::default())?;
        world.cues(
            &[cue(1)],
            |_, _, _| Some(Mat4::IDENTITY),
            |_| (Vec3::ZERO, 0.),
        )?;
        world.advance(24., |_, _, _| Some(Mat4::IDENTITY), |_, _| None)?;
        assert_eq!(world.diagnostics.capped_frame_time, 1);
        assert!(
            world
                .advance(f32::NAN, |_, _, _| None, |_, _| None)
                .is_err()
        );
        assert!(world.advance(-1., |_, _, _| None, |_, _| None).is_err());
        Ok(())
    }
    fn cue_delivery_is_once_deferred_pose_can_resolve_and_disconnect_resets(
        fx: &Debris,
    ) -> Result<()> {
        let mut world = WeaponDebris::new(fx.assets()?, WeaponDebrisLimits::default())?;
        world.cues(&[cue(1)], |_, _, _| None, |_| (Vec3::ZERO, 0.))?;
        assert_eq!(world.pending.len(), 1);
        assert_eq!(world.cue_cursor(), 1);
        world.cues(
            &[cue(1)],
            |_, _, _| Some(Mat4::IDENTITY),
            |_| (Vec3::ZERO, 0.),
        )?;
        assert_eq!(world.diagnostics.duplicate_cues, 1);
        world.advance(1. / 60., |_, _, _| Some(Mat4::IDENTITY), |_, _| None)?;
        assert_eq!(world.instances().count(), 1);
        let before = world.instances().next().unwrap();
        let mut same = WeaponDebris::new(fx.assets()?, WeaponDebrisLimits::default())?;
        same.cues(
            &[cue(1)],
            |_, _, _| Some(Mat4::IDENTITY),
            |_| (Vec3::ZERO, 0.),
        )?;
        same.advance(1. / 60., |_, _, _| Some(Mat4::IDENTITY), |_, _| None)?;
        let after = same.instances().next().unwrap();
        assert_eq!(
            before.transform.to_cols_array().map(f32::to_bits),
            after.transform.to_cols_array().map(f32::to_bits)
        );
        world.clear();
        assert_eq!(world.instances().count(), 0);
        assert_eq!(world.cue_cursor(), 0);
        Ok(())
    }

    fn a_zero_normal_hit_drops_the_casing_instead_of_failing(fx: &Debris) -> Result<()> {
        // a16 multiplayer crash: a casing ejected inside a brick got a hit
        // whose zero normal normalized to NaN, and advance returned an error
        // that closed the game.
        let mut world = WeaponDebris::new(fx.assets()?, WeaponDebrisLimits::default())?;
        world.cues(
            &[cue(1)],
            |_, _, _| Some(Mat4::IDENTITY),
            |_| (Vec3::ZERO, 0.),
        )?;
        world.advance(
            1. / 60.,
            |_, _, _| None,
            |_, _| {
                Some(DebrisHit {
                    fraction: 0.,
                    normal: Vec3::ZERO.normalize(),
                    surface: None,
                })
            },
        )?;
        assert_eq!(world.instances().count(), 0);
        assert_eq!(world.diagnostics.invalid_collisions, 1);
        Ok(())
    }

    fn unresolved_pose_expires_and_native_bounces_are_bounded(fx: &Debris) -> Result<()> {
        let mut world = WeaponDebris::new(fx.assets()?, WeaponDebrisLimits::default())?;
        world.cues(&[cue(9)], |_, _, _| None, |_| (Vec3::ZERO, 0.))?;
        world.advance(0.25, |_, _, _| None, |_, _| None)?;
        world.advance(0.25, |_, _, _| None, |_, _| None)?;
        assert_eq!(world.diagnostics.missing_pose_expired, 1);
        world.cues(
            &[cue(10)],
            |_, _, _| Some(Mat4::from_translation(Vec3::Y)),
            |_| (Vec3::ZERO, 0.),
        )?;
        for _ in 0..100 {
            world.advance(
                1. / 60.,
                |_, _, _| None,
                |a, b| {
                    if a.y > 0. && b.y <= 0. {
                        Some(DebrisHit {
                            fraction: (a.y / (a.y - b.y)).clamped(0., 1.),
                            normal: Vec3::Y,
                            surface: None,
                        })
                    } else {
                        None
                    }
                },
            )?;
        }
        let bounces = fx.assets()?.shell.bounces;
        assert!(world.diagnostics.bounces <= u64::from(bounces));
        assert!(world.diagnostics.settled <= 1);
        assert!(world.instances().count() <= 1);
        Ok(())
    }

    fn kit() -> bri_weapons::Pack {
        let def = |name: &str, class: &str, fields: serde_json::Value| {
            serde_json::json!({
                "name": name, "class": class, "parent": null,
                "source": { "path": "Add-Ons/Weapon_Kit/kit.cs", "sha256": "0".repeat(64), "line": 1 },
                "fields": fields,
            })
        };
        let json = serde_json::json!({
            "schema_version": 5, "id": "kit", "items": {},
            "images": {
                "kit:image/gun": { "name": "kitGunImage", "casing": "kitShellDebris",
                    "states": [{ "name": "Ready" }] },
                "kit:image/rifle": { "name": "kitRifleImage", "casing": "gunShellDebris",
                    "states": [{ "name": "Ready" }] },
                "kit:image/lost": { "name": "kitLostImage", "casing": "kitLostDebris",
                    "states": [{ "name": "Ready" }] }
            },
            "definitions": [
                def("kitShellDebris", "DebrisData", serde_json::json!({
                    "shapefile": "\"./shell.dts\"", "lifetime": "1.5", "numbounces": "2",
                    "gravmodifier": "0", "fade": "false" })),
                def("kitLostDebris", "DebrisData", serde_json::json!({
                    "shapefile": "\"./missing.dts\"" })),
                def("gunShellDebris", "DebrisData", serde_json::json!({
                    "shapefile": "\"./gunshell.dts\"" })),
                def("kitGunImage", "ShapeBaseImageData", serde_json::json!({
                    "shellexitdir": "\"0 0 1\"", "shellvelocity": "4",
                    "shellexitvariance": "0" })),
            ]
        });
        let mut json = json;
        // The base game's casing lives in Weapon_Gun.
        json["definitions"][2]["source"]["path"] = "Add-Ons/Weapon_Gun/server.cs".into();
        bri_weapons::Pack::from_json(&serde_json::to_vec(&json).unwrap()).unwrap()
    }
    fn shell_cue(id: u64, image: &str) -> Cue {
        Cue {
            id,
            tick: id,
            kind: CueKind::WeaponShell {
                actor: 7,
                image: image.into(),
                hand: 0,
            },
            position: [0.; 3],
        }
    }
    /// An Add-On's casing with its own model flies as its `DebrisData` and
    /// image say and is drawn by its model; the base game's casing, and one
    /// whose model is not loaded, throw the stock shell.
    #[test]
    fn an_add_on_casing_throws_its_own_model_and_motion() -> Result<()> {
        let mut world = WeaponDebris::new(
            WeaponDebrisAssets::stock_for_test(),
            WeaponDebrisLimits::default(),
        )?;
        let notes = world.set_casings(&kit(), |m| m == "add-ons/weapon_kit/shell.dts");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].reference.contains("missing.dts"));
        let cues = [
            shell_cue(1, "kit:image/gun"),
            shell_cue(2, "kit:image/rifle"),
            shell_cue(3, "kit:image/lost"),
        ];
        world.cues(&cues, |_, _, _| Some(Mat4::IDENTITY), |_| (Vec3::ZERO, 0.))?;
        assert_eq!(
            world.instances().count(),
            2,
            "rifle and lost throw the stock shell"
        );
        let casings: Vec<_> = world.model_instances().collect();
        assert_eq!(casings.len(), 1);
        assert_eq!(casings[0].0, "add-ons/weapon_kit/shell.dts");
        // Straight up at shellVelocity, with no gravity and no fade.
        let start = casings[0].1.w_axis.truncate();
        world.advance(0.25, |_, _, _| None, |_, _| None)?;
        let (_, moved, tint) = world.model_instances().next().unwrap();
        let rise = moved.w_axis.truncate() - start;
        assert!(rise.x.abs() < 1e-4 && rise.z.abs() < 1e-4, "{rise}");
        assert!((rise.y / 0.25 - 4.0).abs() < 4.0 * 0.09, "{rise}");
        assert_eq!(tint[3], 1.0);
        // Its 1.5 s lifetime ends before the stock shell's 2 s.
        for _ in 0..5 {
            world.advance(0.25, |_, _, _| None, |_, _| None)?;
        }
        world.advance(0.05, |_, _, _| None, |_, _| None)?;
        assert_eq!(world.model_instances().count(), 0);
        assert_eq!(world.instances().count(), 2);
        // Replacing the list forgets casings thrown under the old one.
        world.cues(
            &[shell_cue(4, "kit:image/gun")],
            |_, _, _| Some(Mat4::IDENTITY),
            |_| (Vec3::ZERO, 0.),
        )?;
        world.set_casings(&kit(), |_| false);
        assert_eq!(world.model_instances().count(), 0);
        Ok(())
    }
    /// A native image's mesh casing falls under its own acceleration, loses
    /// speed to damping, bounces off a floor with a sound and comes to rest
    /// once a bounce leaves it slower than its rest speed.
    #[test]
    fn a_native_mesh_casing_bounces_sounds_and_rests() -> Result<()> {
        let json = serde_json::json!({
            "schema_version": 5, "id": "kit", "items": {},
            "images": { "kit:image/rifle": { "id": "kit:image/rifle", "name": "rifle",
                "shell_mesh": { "model": "kit/casing", "exit_direction": [0.0, 1.0, 0.0],
                    "velocity": 2.0, "velocity_variance": 0.5, "exit_variance": [5.0, 10.0], "acceleration": [0.0, -30.0, 0.0],
                    "damping": [0.5, 0.0, 0.5], "spin": [1.0, 1.0, 1.0],
                    "respin_on_bounce": true, "bounce": 0.4, "rest_speed": 4.0,
                    "lifetime": 10.0, "sound": "kit:casing" },
                "states": [{ "name": "Ready" }] } }
        });
        let pack = bri_weapons::Pack::from_json(&serde_json::to_vec(&json).unwrap()).unwrap();
        let mut world = WeaponDebris::new(
            WeaponDebrisAssets::stock_for_test(),
            WeaponDebrisLimits::default(),
        )?;
        assert!(world.set_casings(&pack, |m| m == "kit/casing").is_empty());
        world.cues(
            &[shell_cue(1, "kit:image/rifle")],
            |_, _, _| Some(Mat4::from_translation(Vec3::Y)),
            |_| (Vec3::X * 12., 0.),
        )?;
        // Use the same solid surface query as the client. Starting exactly
        // on a real triangle reports a zero-distance contact, unlike a toy
        // crossing test that requires a.y > 0 and misses repeated impacts.
        let building = crate::building::Building::new(
            bri_sim::definitions::Definitions::default(),
            vec![rapier3d::prelude::ColliderBuilder::trimesh(
                vec![
                    Vec3::new(-100., 0., -100.),
                    Vec3::new(100., 0., -100.),
                    Vec3::new(100., 0., 100.),
                    Vec3::new(-100., 0., 100.),
                ],
                vec![[0, 2, 1], [0, 3, 2]],
            )?],
        )?;
        let mut rose_after_bounce = false;
        for _ in 0..240 {
            world.advance(
                1. / 60.,
                |_, _, _| None,
                |a, b| {
                    let length = a.distance(b);
                    if length < 1e-5 {
                        return None;
                    }
                    let (hit, surface) = building.surface_at(a, b).ok()??;
                    Some(DebrisHit {
                        fraction: (hit.distance / length).clamped(0., 1.),
                        normal: hit.normal.normalize_or(Vec3::Y),
                        surface: Some(surface.to_owned()),
                    })
                },
            )?;
            if world.diagnostics.bounces > 0
                && world
                    .model_instances()
                    .next()
                    .is_some_and(|(_, at, _)| at.w_axis.y > 0.03)
            {
                rose_after_bounce = true;
            }
        }
        assert!(
            rose_after_bounce,
            "an energetic casing must leave the floor after its first bounce"
        );
        let sounds = world.take_sounds();
        assert!(!sounds.is_empty() && sounds.iter().all(|s| s.0 == "kit:casing"));
        assert_eq!(world.diagnostics.settled, 1);
        let (model, at, tint) = world.model_instances().next().unwrap();
        assert_eq!((model.as_str(), tint[3]), ("kit/casing", 1.));
        assert!(at.w_axis.y.abs() < 0.05, "rests on the floor");
        // Rest is final: it neither moves nor sounds again.
        let before = at.w_axis;
        world.advance(0.5, |_, _, _| None, |_, _| None)?;
        assert_eq!(world.model_instances().next().unwrap().1.w_axis, before);
        assert!(world.take_sounds().is_empty());
        Ok(())
    }
    /// A casing whose image sets a rest speed of zero still lies down once what
    /// gravity gives it in a step is all its bounce has left, and the
    /// ground is struck once for each landing, not once a frame.
    #[test]
    fn a_casing_whose_rest_speed_is_zero_lies_still_and_sounds_only_landings() -> Result<()> {
        let json = serde_json::json!({
            "schema_version": 5, "id": "kit", "items": {},
            "images": { "kit:image/rifle": { "id": "kit:image/rifle", "name": "rifle",
                "shell_mesh": { "model": "kit/casing", "exit_direction": [0.0, 1.0, 0.0],
                    "velocity": 2.0, "velocity_variance": 0.5, "exit_variance": [5.0, 10.0], "acceleration": [0.0, -30.0, 0.0],
                    "damping": [0.5, 0.0, 0.5], "spin": [1.0, 1.0, 1.0],
                    "respin_on_bounce": true, "bounce": 0.4, "rest_speed": 0.0,
                    "lifetime": 10.0, "sound": "kit:casing" },
                "states": [{ "name": "Ready" }] } }
        });
        let pack = bri_weapons::Pack::from_json(&serde_json::to_vec(&json).unwrap()).unwrap();
        let mut world = WeaponDebris::new(
            WeaponDebrisAssets::stock_for_test(),
            WeaponDebrisLimits::default(),
        )?;
        assert!(world.set_casings(&pack, |m| m == "kit/casing").is_empty());
        world.cues(
            &[shell_cue(1, "kit:image/rifle")],
            |_, _, _| Some(Mat4::from_translation(Vec3::Y)),
            |_| (Vec3::X * 12., 0.),
        )?;
        let building = crate::building::Building::new(
            bri_sim::definitions::Definitions::default(),
            vec![rapier3d::prelude::ColliderBuilder::trimesh(
                vec![
                    Vec3::new(-100., 0., -100.),
                    Vec3::new(100., 0., -100.),
                    Vec3::new(100., 0., 100.),
                    Vec3::new(-100., 0., 100.),
                ],
                vec![[0, 2, 1], [0, 3, 2]],
            )?],
        )?;
        let mut sounds = 0;
        for _ in 0..600 {
            world.advance(
                1. / 60.,
                |_, _, _| None,
                |a, b| {
                    let length = a.distance(b);
                    if length < 1e-5 {
                        return None;
                    }
                    let (hit, surface) = building.surface_at(a, b).ok()??;
                    Some(DebrisHit {
                        fraction: (hit.distance / length).clamped(0., 1.),
                        normal: hit.normal.normalize_or(Vec3::Y),
                        surface: Some(surface.to_owned()),
                    })
                },
            )?;
            sounds += world.take_sounds().len();
        }
        assert_eq!(world.diagnostics.settled, 1, "it lies down");
        assert!(
            (1..=8).contains(&sounds),
            "a landing sounds once, not every frame: {sounds}"
        );
        Ok(())
    }
}
