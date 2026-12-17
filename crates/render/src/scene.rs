//! Persistent world-space rendering on the caller's device. The caller owns
//! the swapchain/offscreen attachment, encoder and submission, so UI passes can
//! follow this pass without another adapter/device or scene re-upload.
use crate::BufferInit;
use anyhow::{Context, Result, ensure};
use bri_console::Clamp;
use glam::{Mat4, Vec3, Vec4};
use std::{ops::Range, sync::Arc};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The world's depth runs reversed: 1 at the near plane, 0 at the far one.
/// A float depth buffer holds most of its precision near 0, and a
/// perspective divide spends most of its range near the eye, so the two
/// cancel out: depth stays about a ten-millionth of the distance apart at
/// any range. Forward depth (0 near) made surfaces a millimetre apart (a
/// mirror over its brick, a model's layered faces) fight from about 30
/// units away, with the near plane at 0.05.
pub const DEPTH_CLEAR: f32 = 0.0;
/// What a world draw passes against the depth already there: nearer or
/// equal, in [`DEPTH_CLEAR`]'s reversed depth.
pub const DEPTH_NEARER: wgpu::CompareFunction = wgpu::CompareFunction::GreaterEqual;
/// [`DEPTH_NEARER`] without the tie.
pub const DEPTH_STRICTLY_NEARER: wgpu::CompareFunction = wgpu::CompareFunction::Greater;
/// Clip-space depth of the near plane, and of the far one, in the world's
/// reversed depth.
pub const NEAR_DEPTH: f32 = 1.0;
pub const FAR_DEPTH: f32 = 0.0;

/// The world's perspective projection (right-handed, Y up, reversed 0..1
/// depth): `near` maps to depth 1 and `far` to depth 0.
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    // The directx projection maps its first plane to 0 and its second to 1:
    // handing it the planes the other way round is the reversed one, with
    // no subtraction that would give the precision back.
    glam::camera::rh::proj::directx::perspective(fov_y, aspect, far, near)
}
/// Bytes of one `DrawIndexedIndirectArgs`.
const INDIRECT_ARGS_SIZE: u64 = 20;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SceneVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub lightmap_uv: [f32; 2],
    /// Display-encoded original material/brick color, straight alpha.
    pub color: [f32; 4],
    /// Brick FX only: world brick centre and packed ids (`BrickFx::encode`).
    /// All zero for everything else, including bricks without FX.
    pub fx: [f32; 4],
}

/// v20 colour FX 0..6 (None, Pearl, Chrome, Glow, Blink, Swirl, Rainbow) and
/// shape FX 0..2 (None, Undulo, Water). The shader evaluates the per-vertex
/// equations of `blocklandv20.exe`'s quad emitter 0x52ed70; see
/// docs/audits/bricks.md.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrickFx {
    pub color: u8,
    pub shape: u8,
}
/// Decoded per-vertex FX record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrickFxVertex {
    pub fx: BrickFx,
    /// v20 quad corner 0..3; swirl phases each corner by 250 ms.
    pub corner: u8,
    /// Datablock depth (brickSizeY) in studs, scaling pearl and chrome.
    pub depth_studs: u8,
    pub centre: [f32; 3],
}
impl BrickFx {
    pub fn new(color: u8, shape: u8) -> Result<Self> {
        ensure!(color <= 6 && shape <= 2, "Unsupported brick FX IDs");
        Ok(Self { color, shape })
    }
    /// `[centre, 1 + color + 8*shape + 32*corner + 128*depth]`, or zeros
    /// when the brick has no FX. Integers stay exact in f32.
    pub fn encode(self, centre: [f32; 3], corner: u8, depth_studs: u8) -> Result<[f32; 4]> {
        Self::new(self.color, self.shape)?;
        ensure!(
            corner < 4 && depth_studs > 0,
            "Invalid brick FX corner/depth"
        );
        if self == Self::default() {
            return Ok([0.; 4]);
        }
        let code = 1
            + u32::from(self.color)
            + 8 * u32::from(self.shape)
            + 32 * u32::from(corner)
            + 128 * u32::from(depth_studs);
        Ok([centre[0], centre[1], centre[2], code as f32])
    }
    pub fn decode(value: [f32; 4]) -> Option<BrickFxVertex> {
        if value == [0.; 4] {
            return Some(BrickFxVertex {
                fx: Self::default(),
                corner: 0,
                depth_studs: 1,
                centre: [0.; 3],
            });
        }
        if !value.iter().all(|v| v.is_finite()) || value[3] < 1. || value[3].fract() != 0. {
            return None;
        }
        let code = value[3] as u32 - 1;
        let fx = Self::new((code % 8) as u8, (code / 8 % 4) as u8).ok()?;
        let depth = code / 128;
        (fx != Self::default() && (1..=255).contains(&depth)).then_some(BrickFxVertex {
            fx,
            corner: (code / 32 % 4) as u8,
            depth_studs: depth as u8,
            centre: [value[0], value[1], value[2]],
        })
    }
    /// Conservative world-axis visual bounds; gameplay collision stays authored.
    /// Undulo moves each axis by at most 0.08; water only lowers, by up to 0.2.
    pub fn displacement_bounds(self) -> [f32; 3] {
        match self.shape {
            1 => [0.08; 3],
            2 => [0., 0.2, 0.],
            _ => [0.; 3],
        }
    }
}
/// A checked native interpretation; raw BLB values remain unchanged in content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrickVertexColor {
    pub rgba: [f32; 4],
    pub provisional: bool,
}
pub fn resolve_brick_vertex_color(
    paint: [f32; 4],
    authored: Option<[f32; 4]>,
) -> Result<BrickVertexColor> {
    ensure!(
        paint
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v)),
        "Invalid brick paint"
    );
    let Some(c) = authored else {
        return Ok(BrickVertexColor {
            rgba: paint,
            provisional: false,
        });
    };
    ensure!(
        c.iter().all(|v| v.is_finite()),
        "Nonfinite authored brick color"
    );
    if c[3] == -1. {
        // Stock negative-alpha encoding selects signed RGB paint offsets.
        // Retain the existing inherited-paint-alpha policy with its diagnostic.
        return Ok(BrickVertexColor {
            rgba: [
                (paint[0] + c[0]).clamped(0., 1.),
                (paint[1] + c[1]).clamped(0., 1.),
                (paint[2] + c[2]).clamped(0., 1.),
                paint[3],
            ],
            provisional: paint[3] != 1.,
        });
    }
    ensure!(
        (0. ..=1.).contains(&c[3]),
        "Unsupported authored brick alpha sentinel"
    );
    // Preserve unresolved literal RGB exactly. Stock pumpkin200/150 cannot
    // safely be classified as normalized floats, bytes or a special encoding
    // without an original reader/reference comparison. Do not guess here.
    Ok(BrickVertexColor {
        rgba: c,
        provisional: c[..3].iter().any(|v| !(0. ..=1.).contains(v)),
    })
}

#[derive(Clone, Debug)]
pub struct SceneImage {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Diffuse images use sRGB; authored lightmaps and weights are raw UNORM.
    pub srgb: bool,
}
/// The maps of a [`MaterialKind::Physical`] material, in its `maps` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceMap {
    Normal,
    MetalRough,
    Occlusion,
    Glow,
    Detail,
    ReflectionEnvironment,
    ReflectionMask,
}
impl SurfaceMap {
    pub const ALL: [Self; 7] = [
        Self::Normal,
        Self::MetalRough,
        Self::Occlusion,
        Self::Glow,
        Self::Detail,
        Self::ReflectionEnvironment,
        Self::ReflectionMask,
    ];
    /// The material (by index) whose texture holds this map.
    pub fn of(self, surface: &bri_content::shape::Surface) -> Option<usize> {
        match self {
            Self::Normal => surface.normal,
            Self::MetalRough => surface.metallic_roughness,
            Self::Occlusion => surface.occlusion,
            Self::Glow => surface.emissive_map,
            Self::Detail => surface.detail,
            Self::ReflectionEnvironment => surface.reflection.map(|r| r.environment),
            Self::ReflectionMask => surface.reflection.map(|r| r.mask),
        }
    }
    /// Colour (sRGB) rather than data.
    pub fn srgb(self) -> bool {
        matches!(self, Self::Glow | Self::ReflectionEnvironment)
    }
    /// What a model without this map draws with: a flat normal, the
    /// factors unchanged, no occlusion, the glow colour as it is, no grain.
    pub fn stand_in(self) -> SceneImage {
        let (label, rgba) = match self {
            Self::Normal => ("flat normal", [128, 128, 255, 255]),
            Self::MetalRough => ("plain metal-roughness", [255; 4]),
            Self::Occlusion => ("no occlusion", [255; 4]),
            Self::Glow => ("plain glow", [255; 4]),
            Self::Detail => ("no detail", [128, 128, 128, 255]),
            Self::ReflectionEnvironment => ("no authored reflection", [0, 0, 0, 255]),
            Self::ReflectionMask => ("no reflection mask", [255; 4]),
        };
        SceneImage {
            label: label.into(),
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
            srgb: self.srgb(),
        }
    }
}
impl SceneImage {
    pub fn white() -> Self {
        Self {
            label: "white".into(),
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            srgb: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialKind {
    Surface,
    Terrain,
    VertexLit,
    /// Original brick mask/print: display-space RGB overlay on paint. Texture
    /// alpha controls pigment coverage, not the geometry's transparency.
    BrickOverlay,
    /// Camera-relative authored sky; never writes world depth or receives fog.
    Sky,
    /// Camera-relative repeating cloud layer; normal.xy carries UV velocity.
    Cloud,
    Water,
    /// Display-space pigment coverage over vertex tint, without scene lighting.
    UnlitOverlay,
    /// Texture/tint multiplication and texture coverage, without scene lighting.
    Unlit,
    /// Every brick surface in one material, so a chunk draws its bricks in
    /// one batch instead of one per surface image: diffuse slots 0..4 hold
    /// TOP, SIDE, BOTTOMEDGE, BOTTOMLOOP and RAMP (each a `BrickOverlay`,
    /// SIDE clamped like `clamp_nearest`), slot 5 a white image for unprinted
    /// print faces (a `VertexLit` surface). Each vertex names its slot in
    /// `lightmap_uv.x`, which brick materials do not otherwise read.
    BrickSurfaces,
    /// Bare metal (`bri_content::shape::Metal`): reflects the environment
    /// probe (`crate::environment_probe`) and takes GGX highlights, with no
    /// diffuse light. Slot 0 tints its reflectance (sRGB), slot 1 is fine
    /// surface detail (linear: roughness scale, grime, tilt u, tilt v);
    /// slot 2 is always the probe's map, whatever the material names.
    /// `parameters[0]`: roughness, detail repeats, detail strength;
    /// `parameters[1]`: reflectance at normal incidence (linear RGB).
    Metal,
    /// A modern model's full look (`bri_content::shape::Surface`, glTF's
    /// metallic-roughness material): base colour in slot 0 (sRGB), a
    /// tangent-space normal map in 1, metal (blue) and roughness (green) in
    /// 3, ambient occlusion (red) in 4 (all linear), glow colour in 5
    /// (sRGB) and a repeating detail texture in 6 (linear); slot 2 is the environment probe's map, as for metal. Lit like
    /// other models where diffuse, with GGX highlights and reflections.
    /// `parameters[0]`: metallic, roughness, normal strength, occlusion
    /// strength; `parameters[1]`: glow (linear RGB); `parameters[2]`:
    /// detail repeats, detail strength.
    Physical,
    /// The picture times twice the vertex colour (0.5 neutral), fogged, lit by nothing else: a mesh whose light was baked into its
    /// vertices. Slot 0 is the picture.
    VertexLight,
    /// A moving body lit when it is drawn, per vertex: the scene's ambient plus the
    /// sun and the best four lights that reach it (see `actor_light` in the shaders), times the picture and twice. `parameters[0].x` scales
    /// the sun and `.y` the lights. Slot 0 is the picture.
    ActorLit,
    /// A glow whose colour runs from `parameters[0].rgb` where the surface faces
    /// the eye to `parameters[1].rgb` where it turns edge on (brightness
    /// already multiplied in), patterned by the product of two scrolling noise
    /// maps (image slots 0 and 1: repeats, scroll u, scroll v and seconds a
    /// scroll takes in `parameters[2]` and `parameters[3]`), at the vertex
    /// colour's alpha strength: Halo's plasma shader, a shield taking a hit. An
    /// image taller than wide is a volume of square slices stacked down it,
    /// moving through its depth at `parameters[0].w` (the first) and
    /// `parameters[1].w` (the second) volumes per scroll. Unlit; use with
    /// `AlphaMode::Additive`.
    Plasma,
    /// Up to four diffuse layers (slots 0..=3, sRGB) blended by the red, green,
    /// blue and alpha of one weight map (slot 9, read with `lightmap_uv`), each
    /// layer's `uv` first moved by its own affine matrix
    /// ([`Material::layer_transforms`]); the sum is multiplied by twice the
    /// vertex colour (the vertex colour carries the baked light, 0.5 being
    /// neutral), fogged, and drawn without other scene lighting.
    LayerBlend,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask(f32),
    Blend,
    /// Straight-alpha-weighted source RGB added to destination; no depth writes.
    Additive,
    /// Unlit modulation of the existing surface, fading toward a neutral multiplier.
    Multiply,
    /// One of Unreal Engine 2's frame-buffer blends the other modes lack
    /// ([`FrameBlend`]); unlit, like `Multiply`.
    Frame(FrameBlend),
}
/// Unreal Engine 2 `FinalBlend.FrameBufferBlending` modes with their own
/// (source, destination) blend factors, read from D3DDrv.dll's switch at RVA
/// 0x9e6f (see `docs/modding/materials.md`). `Multiply` stands for
/// TrueModulated (zero, source colour) and `Additive` for Brighten (source
/// alpha, one); the rest are here. Each draws the texture times the vertex
/// colour, fading with its alpha toward the mode's neutral output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameBlend {
    /// Modulate: (destination colour, source colour) = 2 x source x destination;
    /// neutral output is 0.5.
    Modulate,
    /// Darken: (zero, 1 - source colour); neutral output is 0.
    Darken,
    /// Translucent and BrightenSmooth: (one, 1 - source colour); neutral 0.
    Screen,
    /// AlphaModulate: (one, 1 - source alpha) on colour times alpha.
    Premultiplied,
    /// Invisible: (zero, one); draws nothing.
    Invisible,
    /// TrueAdditive: (one, one) on colour times alpha.
    TrueAdditive,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    /// Slots 0..8 diffuse layers, 8 lightmap, 9/10 RGBA weight maps,
    /// 11 terrain detail, 12 terrain emboss bump. A decomposed interior
    /// lightmap (`DECOMPOSED_LIGHTMAP`) puts its decomposition in 9; in the
    /// Unified's switchable sheets (`map_lighting::DynamicSheet::equip`) its leftover
    /// light in 10 and its lights' visibility in 1..=6.
    /// A surface/VertexLit material uses diffuse slot 0; supply valid fallback
    /// indices in unused slots (normally the 1x1 white image).
    pub images: [usize; 13],
    pub kind: MaterialKind,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    pub uv_motion: Option<bri_content::shape::UvMotion>,
    /// A chain of texture modifiers, outermost first, composed on the CPU every frame into one
    /// map (`bri_content::uv_affine`); it replaces `uv_motion`.
    pub uv_chain: Vec<bri_content::shape::UvMotion>,
    /// [`MaterialKind::LayerBlend`]: per layer `[a, b, c, d, tx, ty]` with
    /// `uv' = (a u + c v + tx, b u + d v + ty)`.
    pub layer_transforms: Option<[[f32; 6]; 4]>,
    /// v20 `fxBrickBatcher` loads brickSIDE with `GL_CLAMP` and nearest
    /// magnification; every other brick surface repeats with linear filtering.
    pub clamp_nearest: bool,
    /// v20 temp-brick flash: opacity follows `$pref::HUD::tempBrickFlash*`
    /// (triangle wave 0.3..0.6 over 800 ms) instead of vertex alpha.
    pub temp_brick_flash: bool,
    /// Texture alpha neither blends nor discards. Torque draws DTS materials
    /// without the Translucent flag with blending and alpha test off
    /// (`TSMesh::setMaterial`), so texels whose alpha is zero still show their
    /// colour: the Sharp_Trees frond stems sample such texels.
    pub ignore_texture_alpha: bool,
    /// A `VertexLit` model texture drawn as v20 draws one with no
    /// translucent texel: the texture times the light (`GL_MODULATE` under a
    /// white colour, `TSMesh` 0x63ac97), so the model's colour shift does not
    /// tint it.
    pub untinted: bool,
    /// Texture alpha selects self-lit artwork over the ordinarily lit vertex paint.
    pub emissive_overlay: bool,
    /// A vehicle's headlamp lens: additive glow in step with its instance's
    /// lamp level ([`InstanceRecord::lens_glow`] x), dark when the lamps are off.
    pub headlamp_lens: bool,
    /// A vehicle's taillamp lens (the y of [`InstanceRecord::lens_glow`]): it
    /// glows while the brake and reverse lamps are lit.
    pub taillamp_lens: bool,
    /// A baked lightmap ([`Material::images`] slot 8, read with the vertices'
    /// `lightmap_uv`) on a [`MaterialKind::Physical`] material, and how much
    /// it is multiplied by. It stands for the sun and ambient light, shadows
    /// included; lights, moving shadows and highlights still add to it.
    pub baked_lightmap: Option<f32>,
    /// The baked lightmap is the surface's only light: texture times lightmap times its strength, then fog (see
    /// `bri_content::shape::Surface::lightmap_exact`).
    pub baked_exact: bool,
    /// The vertex colour tints only where image slot 10's red channel says
    /// (`bri_content::shape::TintMask`): texel * ((1 - mask) + mask * colour).
    /// Lit model materials (`VertexLit`, `Physical`) only.
    pub tint_mask: bool,
    /// Kind-specific uniforms; required by the material kinds documented above.
    /// Water: flow/wave/opacity, distortion/depth flag, surface+shore
    /// tiling/reflection/parallax. Terrain: see `terrain_scene::parameters`.
    /// Brick overlays/surfaces optionally use `[3][0]` as normal-map strength
    /// and image slot 6 for its linear tangent-space normal map. `[3][1..4]`
    /// optionally hold specular strength, exponent and an enabled flag.
    pub parameters: Option<[[f32; 4]; 4]>,
}
impl Material {
    pub fn brick_overlay(name: impl Into<String>, diffuse: usize) -> Self {
        let mut material = Self::vertex_lit(name, diffuse);
        material.kind = MaterialKind::BrickOverlay;
        material
    }
    /// Optional tangent-space normal map for an ordinary brick overlay or
    /// batched brick surface. The image is linear RGB; zero strength leaves the
    /// original geometric normal unchanged. This does not affect collision.
    pub fn set_brick_normal_map(&mut self, image: usize, strength: f32) -> Result<()> {
        ensure!(
            matches!(
                self.kind,
                MaterialKind::BrickOverlay | MaterialKind::BrickSurfaces
            ),
            "Normal detail requires a brick surface material"
        );
        ensure!(
            strength.is_finite() && (0.0..=1.0).contains(&strength),
            "Brick normal strength must be between 0 and 1"
        );
        self.images[6] = image;
        self.parameters.get_or_insert([[0.0; 4]; 4])[3][0] = strength;
        Ok(())
    }
    /// Opt into a bounded direct-light highlight on an ordinary brick.
    /// A zero strength removes the highlight; the exponent controls its width.
    pub fn set_brick_specular(&mut self, strength: f32, exponent: f32) -> Result<()> {
        ensure!(
            matches!(
                self.kind,
                MaterialKind::BrickOverlay | MaterialKind::BrickSurfaces
            ),
            "Specular detail requires a brick surface material"
        );
        ensure!(
            strength.is_finite()
                && (0.0..=1.0).contains(&strength)
                && exponent.is_finite()
                && (1.0..=256.0).contains(&exponent),
            "Brick specular strength or exponent is out of range"
        );
        let values = &mut self.parameters.get_or_insert([[0.0; 4]; 4])[3];
        values[1..4].copy_from_slice(&[strength, exponent, 1.0]);
        Ok(())
    }
    /// A [`MaterialKind::Physical`] material for a model's
    /// `bri_content::shape::Surface`: `base` its colour image and `maps`
    /// its normal, metal-roughness, occlusion, glow and detail images, in
    /// [`SurfaceMap`] order (each the [`SurfaceMap::stand_in`] where the
    /// model has none).
    pub fn physical(
        name: impl Into<String>,
        base: usize,
        maps: [usize; 7],
        surface: &bri_content::shape::Surface,
    ) -> Self {
        let mut material = Self::vertex_lit(name, base);
        material.kind = MaterialKind::Physical;
        material.images[1] = maps[0];
        material.images[3] = maps[1];
        material.images[4] = maps[2];
        material.images[5] = maps[3];
        material.images[6] = maps[4];
        material.images[7] = maps[5];
        material.images[9] = maps[6];
        material.parameters = Some([
            [
                surface.metallic,
                surface.roughness,
                surface.normal_scale,
                surface.occlusion_strength,
            ],
            [
                surface.emissive[0],
                surface.emissive[1],
                surface.emissive[2],
                0.0,
            ],
            [
                surface.detail_scale,
                if surface.detail.is_some() { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
            [0.0; 4],
        ]);
        if let Some(reflection) = surface.reflection {
            let parameters = material.parameters.as_mut().expect("physical parameters");
            parameters[1][3] = if reflection.detail_inverse_mask {
                2.0
            } else {
                1.0
            };
            parameters[2][2] = reflection.perpendicular[0];
            parameters[2][3] = reflection.perpendicular[1];
            parameters[3] = [
                reflection.perpendicular[2],
                reflection.parallel[0],
                reflection.parallel[1],
                reflection.parallel[2],
            ];
        }
        material
    }
    pub fn vertex_lit(name: impl Into<String>, diffuse: usize) -> Self {
        let mut material = Self::surface(name, diffuse, 0);
        material.kind = MaterialKind::VertexLit;
        material
    }
    pub fn surface(name: impl Into<String>, diffuse: usize, lightmap: usize) -> Self {
        let mut images = [0; 13];
        images[0] = diffuse;
        images[8] = lightmap;
        Self {
            name: name.into(),
            images,
            kind: MaterialKind::Surface,
            alpha: AlphaMode::Opaque,
            double_sided: false,
            uv_motion: None,
            uv_chain: Vec::new(),
            layer_transforms: None,
            clamp_nearest: false,
            temp_brick_flash: false,
            ignore_texture_alpha: false,
            untinted: false,
            emissive_overlay: false,
            headlamp_lens: false,
            taillamp_lens: false,
            baked_lightmap: None,
            baked_exact: false,
            tint_mask: false,
            parameters: None,
        }
    }
}

/// `Material::parameters` of a sky material drawn in the live fog colour
/// (the fog backdrop and horizon band) rather than tinted like the sky.
pub const FOG_BACKDROP: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
/// `Material::parameters` of an interior surface whose lightmap is split into
/// static light (RGB) and baked sun visibility (A); see `crate::map_lighting`.
pub const DECOMPOSED_LIGHTMAP: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
/// Whether `parameters` mark a decomposed interior lightmap: exactly
/// `DECOMPOSED_LIGHTMAP`, or it with Unified's switchable light channels
/// (`map_lighting::DynamicSheet::equip`).
pub fn decomposed_lightmap(parameters: Option<[[f32; 4]; 4]>) -> bool {
    parameters.is_some_and(|p| p[0][0] == 1.0)
}

#[derive(Clone, Debug)]
pub struct MeshBatch {
    pub indices: Range<u32>,
    pub material: usize,
    /// World-space center used for back-to-front translucent batch ordering.
    pub center: [f32; 3],
    /// The map zone this batch lies in, when the map authors zones: it is
    /// drawn only while the viewer can see into that zone.
    pub zone: Option<u16>,
}

#[derive(Clone, Debug)]
pub struct SceneData {
    pub id: String,
    pub name: String,
    pub spawn: [f32; 3],
    pub vertices: Vec<SceneVertex>,
    pub indices: Vec<u32>,
    pub images: Vec<SceneImage>,
    pub materials: Vec<Material>,
    pub batches: Vec<MeshBatch>,
    /// Explicitly exposed conversion/render gaps; the host should retain them
    /// in logs and handoff evidence instead of calling the map fully supported.
    pub omissions: Vec<String>,
    /// Authored sunlight for non-lightmapped meshes, in native Y-up coordinates.
    pub sun_direction: [f32; 3],
    pub sun_color: [f32; 3],
    pub ambient: [f32; 3],
    /// The map's ambient light where the sky cannot see (an interior's
    /// lamp-lit rooms), in place of `ambient`; Dynamic lighting blends to it
    /// by how closed off from the sky a surface is (`sky_exposure`).
    pub enclosed_ambient: Option<[f32; 3]>,
    /// How much of a baked lightmap's static light came from the sun and
    /// sky, 0 to 1 (the sun node's `lightmap_sky_share`; 0 when absent: the
    /// static light is lamps and bounce, and stays). Under a dimmer live sun
    /// and ambient (night) that share dims and tints with them
    /// ([`Camera::apply_atmosphere`]); a sky-lit map's lightmaps otherwise
    /// keep their daylight at night.
    pub lightmap_sky_share: f32,
    pub fog: bri_content::environment::Fog,
    /// The sky goes on below the horizon (a bottom face, Skylands' floor),
    /// so fog below the eye thins as it does above (`Fog::sky_amount`).
    pub sky_below: bool,
    /// Authored fog backdrop below the sky horizon, or a diagnostic clear color.
    pub clear_color: [f32; 4],
    /// Each decomposed interior lightmap (an image index, see
    /// `map_lighting::decompose_sheet`) with the interior's own lightmap it
    /// came from: the authored light alone, which the light fit reads.
    pub lightmap_bases: Vec<(usize, Arc<SceneImage>)>,
    /// The authored sky's colour by direction, which far geometry fogs
    /// toward ([`SkyBands`]); all zero where only the fog backdrop shows.
    pub sky_bands: SkyBands,
    /// The sun's lens flare (`Environment::lens_flare`), drawn over the world
    /// by [`crate::lens_flare::LensFlareRenderer`].
    pub lens_flare: Option<std::sync::Arc<LensFlareScene>>,
}

/// A map's lens flare as loaded: the cut-off angle and each element's
/// picture, place, size and colour.
#[derive(Debug)]
pub struct LensFlareScene {
    pub cutoff_angle: f32,
    pub elements: Vec<(SceneImage, bri_content::environment::FlareElement)>,
}

/// Directions around the eye the sky's colour is kept for: 8 around
/// (by `atan2(x, z)`) and 16 up, by `sign(up) * sqrt(|up|)` so the bands
/// are finest at the horizon, where far geometry stands.
pub const SKY_AZIMUTHS: usize = 8;
pub const SKY_ELEVATIONS: usize = 16;
/// The authored sky faces' average display colour in each direction band,
/// untinted, with the share of the band they cover in alpha (the rest is
/// the fog backdrop). Rows are elevations, bottom first.
pub type SkyBands = [[[f32; 4]; SKY_AZIMUTHS]; SKY_ELEVATIONS];
impl Default for SceneData {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            spawn: [0.0; 3],
            vertices: vec![],
            indices: vec![],
            images: vec![SceneImage::white()],
            materials: vec![],
            batches: vec![],
            omissions: vec![],
            sun_direction: [0.3, -1.0, 0.4],
            sun_color: [0.7; 3],
            ambient: [0.35; 3],
            enclosed_ambient: None,
            lightmap_sky_share: 0.0,
            clear_color: [0.05, 0.08, 0.12, 1.0],
            fog: Default::default(),
            sky_below: false,
            lightmap_bases: vec![],
            sky_bands: Default::default(),
            lens_flare: None,
        }
    }
}
impl SceneData {
    /// Append one native brick using an independent authored mesh identity.
    /// Surface materials are [Top, Side, BottomEdge, BottomLoop, Ramp, Print];
    /// the caller binds converted original images/print textures explicitly.
    /// This does not depend on simulation/physics handles, nor infer authority.
    /// Replace/upload the resulting brick SceneData separately from the map.
    pub fn append_brick(
        &mut self,
        mesh: &bri_content::brick::Brick,
        transform: [f32; 16],
        paint: [f32; 4],
        surface_materials: [usize; 6],
    ) -> Result<()> {
        self.append_brick_with_fx(
            mesh,
            transform,
            paint,
            surface_materials,
            BrickFx::default(),
        )
    }
    /// The real replicated-brick path uses this; default append remains unchanged
    /// for ghosts and unrelated mesh adapters. FX metadata never changes UV0.
    pub fn append_brick_with_fx(
        &mut self,
        mesh: &bri_content::brick::Brick,
        transform: [f32; 16],
        paint: [f32; 4],
        surface_materials: [usize; 6],
        fx: BrickFx,
    ) -> Result<()> {
        mesh.validate()?;
        self.append_validated_brick_with_fx(mesh, transform, paint, surface_materials, fx)
    }
    /// As `append_brick_with_fx`, for a mesh the caller already validated once
    /// (chunk builders place the same mesh thousands of times).
    pub fn append_validated_brick_with_fx(
        &mut self,
        mesh: &bri_content::brick::Brick,
        transform: [f32; 16],
        paint: [f32; 4],
        surface_materials: [usize; 6],
        fx: BrickFx,
    ) -> Result<()> {
        self.append_validated_brick_hiding(mesh, transform, paint, surface_materials, fx, 0)
    }
    /// As `append_validated_brick_with_fx`, leaving out the quads of the
    /// faces set in `hidden` (bit `i` for `bri_content::brick::FACES[i]`,
    /// top to west): faces neighbours cover (v20 BLB COVERAGE).
    pub fn append_validated_brick_hiding(
        &mut self,
        mesh: &bri_content::brick::Brick,
        transform: [f32; 16],
        paint: [f32; 4],
        surface_materials: [usize; 6],
        fx: BrickFx,
        hidden: u8,
    ) -> Result<()> {
        use bri_content::brick::Surface;
        let centre = [transform[12], transform[13], transform[14]];
        let depth_studs = mesh.footprint_studs[1].clamp(1, 255) as u8;
        fx.encode(centre, 0, depth_studs)?;
        resolve_brick_vertex_color(paint, None)?;
        // Validate all authored sentinels before publishing any geometry.
        for quad in &mesh.quads {
            if let Some(colors) = quad.colors {
                for color in colors {
                    resolve_brick_vertex_color(paint, Some(color))?;
                }
            }
        }
        ensure!(
            transform.iter().chain(&paint).all(|v| v.is_finite()),
            "Nonfinite brick transform/color"
        );
        ensure!(
            surface_materials.iter().all(|i| *i < self.materials.len()),
            "Brick surface material is unbound"
        );
        ensure!(
            self.vertices
                .len()
                .saturating_add(mesh.quads.len().saturating_mul(4))
                < u32::MAX as usize
                && self
                    .indices
                    .len()
                    .saturating_add(mesh.quads.len().saturating_mul(6))
                    < u32::MAX as usize,
            "Brick scene too large"
        );
        ensure!(
            fx == BrickFx::default()
                || surface_materials.iter().all(|i| matches!(
                    self.materials[*i].kind,
                    MaterialKind::VertexLit
                        | MaterialKind::BrickOverlay
                        | MaterialKind::BrickSurfaces
                )),
            "Brick FX require non-lightmapped brick materials"
        );
        let placement = Mat4::from_cols_array(&transform);
        ensure!(
            placement.determinant().abs() > 0.0000001,
            "Singular brick transform"
        );
        let normals = placement.inverse().transpose();
        let mirrored = placement.determinant() < 0.0;
        // v20 keeps brickTOP world-aligned: for TOP quads its grid-brick quad
        // emitter (0x52f7fc..0x52fc0f, texture slot 0 only) turns the datablock
        // UV by the brick's angle ID, (v,-u), (u,v), (-v,u), (-u,-v) for angles
        // 0..3. Without it neighbouring bricks at other angles disagree on
        // which bevel edges are lit. The angle is the placement's quarter turn
        // about the vertical (clockwise from above, as `quarter_turns`).
        let x_axis = placement.transform_vector3(Vec3::X);
        let angle = (x_axis.z.atan2(x_axis.x) / std::f32::consts::FRAC_PI_2)
            .round()
            .rem_euclid(4.0) as u8;
        let top_uv = |[u, v]: [f32; 2]| match angle {
            0 => [v, -u],
            1 => [u, v],
            2 => [-v, u],
            _ => [-u, -v],
        };
        let mut groups = std::collections::BTreeMap::<usize, Vec<u32>>::new();
        let mut blend_materials = std::collections::BTreeMap::new();
        let mut provisional_color = false;
        for quad in &mesh.quads {
            if hidden != 0 {
                use bri_content::brick::Face;
                let bit = match quad.face {
                    Face::Top => 1,
                    Face::Bottom => 2,
                    Face::North => 4,
                    Face::East => 8,
                    Face::South => 16,
                    Face::West => 32,
                    Face::Omni => 0,
                };
                if hidden & bit != 0 {
                    continue;
                }
            }
            let slot = match quad.surface {
                Surface::Top => 0,
                Surface::Side => 1,
                Surface::BottomEdge => 2,
                Surface::BottomLoop => 3,
                Surface::Ramp => 4,
                Surface::Print => 5,
            };
            let mut material = surface_materials[slot];
            let colors = quad.colors.map_or([paint; 4], |colors| {
                colors.map(|color| {
                    let resolved =
                        resolve_brick_vertex_color(paint, Some(color)).expect("prevalidated color");
                    provisional_color |= resolved.provisional;
                    resolved.rgba
                })
            });
            if colors.iter().any(|c| c[3] < 1.0)
                && self.materials[material].alpha != AlphaMode::Blend
            {
                material = *blend_materials.entry(material).or_insert_with(|| {
                    let mut copy = self.materials[material].clone();
                    copy.alpha = AlphaMode::Blend;
                    if let Some(index) = self.materials.iter().position(|m| m == &copy) {
                        return index;
                    }
                    let index = self.materials.len();
                    self.materials.push(copy);
                    index
                });
            }
            // v20 applies colour FX only to paint quads (negative authored
            // alpha); literal-colour quads keep shape FX alone.
            let quad_fx = if quad.colors.is_some_and(|c| c.iter().any(|c| c[3] >= 0.0)) {
                BrickFx { color: 0, ..fx }
            } else {
                fx
            };
            let base = self.vertices.len() as u32;
            // Native quads list v20's corners in order 0, 3, 2, 1.
            for ((vertex, color), corner) in quad.vertices.iter().zip(colors).zip([0, 3, 2, 1]) {
                self.vertices.push(SceneVertex {
                    position: placement
                        .transform_point3(Vec3::from(vertex.position))
                        .to_array(),
                    normal: normals
                        .transform_vector3(Vec3::from(vertex.normal))
                        .normalize_or_zero()
                        .to_array(),
                    uv: if quad.surface == Surface::Top {
                        top_uv(vertex.uv)
                    } else {
                        vertex.uv
                    },
                    // The surface slot, for `MaterialKind::BrickSurfaces`.
                    lightmap_uv: [slot as f32, 0.],
                    color,
                    fx: quad_fx.encode(centre, corner, depth_studs)?,
                });
            }
            let group = groups.entry(material).or_default();
            group.extend(if mirrored {
                [base, base + 2, base + 1, base, base + 3, base + 2]
            } else {
                [base, base + 1, base + 2, base, base + 2, base + 3]
            });
        }
        for (material, indices) in groups {
            let start = self.indices.len() as u32;
            self.indices.extend(indices);
            self.batches.push(MeshBatch {
                zone: None,
                indices: start..self.indices.len() as u32,
                material,
                center: placement.transform_point3(Vec3::ZERO).to_array(),
            });
        }
        if provisional_color {
            self.omissions.push(format!("Brick mesh {} uses explicit native sentinel/opacity adaptation; exact transparent-paint or out-of-range literal input conversion remains unverified",mesh.id));
        }
        if fx != BrickFx::default() {
            self.omissions.push("Brick FX IDs are source-backed; reflection, phase and displacement equations are native visual approximations pending original-engine calibration".into());
        }
        Ok(())
    }

    /// Consolidate opaque geometry after appending many bricks. Per-vertex
    /// paint/UVs stay intact; translucent batches remain independently sortable.
    pub fn coalesce_opaque_batches(&mut self) -> Result<()> {
        self.validate_geometry()?;
        let mut opaque = std::collections::BTreeMap::<usize, Vec<u32>>::new();
        let mut translucent = Vec::new();
        for batch in &self.batches {
            let indices =
                self.indices[batch.indices.start as usize..batch.indices.end as usize].to_vec();
            if matches!(
                self.materials[batch.material].alpha,
                AlphaMode::Blend | AlphaMode::Additive | AlphaMode::Multiply | AlphaMode::Frame(_)
            ) {
                translucent.push((batch.material, batch.center, indices));
            } else {
                opaque.entry(batch.material).or_default().extend(indices);
            }
        }
        self.indices.clear();
        self.batches.clear();
        for (material, indices) in opaque {
            let start = self.indices.len() as u32;
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = Vec3::splat(f32::NEG_INFINITY);
            for &index in &indices {
                let p = Vec3::from(self.vertices[index as usize].position);
                min = min.min(p);
                max = max.max(p);
            }
            let center = if indices.is_empty() {
                [0.0; 3]
            } else {
                ((min + max) * 0.5).to_array()
            };
            self.indices.extend(indices);
            self.batches.push(MeshBatch {
                zone: None,
                indices: start..self.indices.len() as u32,
                material,
                center,
            });
        }
        for (material, center, indices) in translucent {
            let start = self.indices.len() as u32;
            self.indices.extend(indices);
            self.batches.push(MeshBatch {
                zone: None,
                indices: start..self.indices.len() as u32,
                material,
                center,
            });
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_geometry()?;
        for image in &self.images {
            let bytes = u64::from(image.width)
                .checked_mul(u64::from(image.height))
                .and_then(|pixels| pixels.checked_mul(4));
            ensure!(
                image.width > 0 && image.height > 0 && bytes == Some(image.rgba.len() as u64),
                "Invalid scene image {}",
                image.label
            );
        }
        for material in &self.materials {
            ensure!(
                material.images.iter().all(|i| *i < self.images.len()),
                "Material {} references missing image",
                material.name
            );
            if matches!(
                material.kind,
                MaterialKind::BrickOverlay | MaterialKind::BrickSurfaces
            ) && material.parameters.is_some_and(|p| p[3][0] > 0.0)
            {
                ensure!(
                    !self.images[material.images[6]].srgb,
                    "Brick normal map on {} must use linear data",
                    material.name
                );
            }
        }
        Ok(())
    }
    /// Geometry, batches and material uniforms, without image resources. Chunk
    /// geometry bound to a shared material palette carries no images itself.
    pub fn validate_geometry(&self) -> Result<()> {
        self.fog.validate()?;
        ensure!(
            self.vertices.len() <= u32::MAX as usize && self.indices.len() <= u32::MAX as usize,
            "Scene exceeds indexed geometry limits"
        );
        ensure!(
            self.vertices.iter().all(|v| v
                .position
                .iter()
                .chain(&v.normal)
                .chain(&v.uv)
                .chain(&v.lightmap_uv)
                .chain(&v.color)
                .chain(&v.fx)
                .all(|f| f.is_finite())),
            "Non-finite scene vertex"
        );
        ensure!(
            self.indices
                .iter()
                .all(|i| (*i as usize) < self.vertices.len()),
            "Scene index out of range"
        );
        for material in &self.materials {
            // Water, terrain and metal need their uniforms; bricks may carry
            // flash or normal detail, and an interior surface may mark its
            // lightmap decomposed.
            let wants = matches!(
                material.kind,
                MaterialKind::Water
                    | MaterialKind::Terrain
                    | MaterialKind::Metal
                    | MaterialKind::Physical
                    | MaterialKind::Plasma
                    | MaterialKind::ActorLit
            );
            let decomposed =
                material.kind == MaterialKind::Surface && decomposed_lightmap(material.parameters);
            let fog =
                material.kind == MaterialKind::Sky && material.parameters == Some(FOG_BACKDROP);
            let brick_normal = matches!(
                material.kind,
                MaterialKind::BrickOverlay | MaterialKind::BrickSurfaces
            ) && material.parameters.is_some_and(|p| {
                (0.0..=1.0).contains(&p[3][0])
                    && p[1] == [0.0; 4]
                    && p[2] == [0.0; 4]
                    && (p[3][1..] == [0.0; 3]
                        || ((0.0..=1.0).contains(&p[3][1])
                            && (1.0..=256.0).contains(&p[3][2])
                            && p[3][3] == 1.0))
                    && (material.temp_brick_flash || p[0] == [0.0; 4])
            });
            ensure!(
                (material.parameters.is_some() == wants
                    || (material.temp_brick_flash && !wants)
                    || decomposed
                    || brick_normal
                    || fog)
                    && material
                        .parameters
                        .as_ref()
                        .is_none_or(|p| p.iter().flatten().all(|x| x.is_finite())),
                "Invalid material uniforms on `{}` ({:?}, uniforms {}, wanted {})",
                material.name,
                material.kind,
                if material.parameters.is_some() {
                    "set"
                } else {
                    "unset"
                },
                if wants { "set" } else { "unset" },
            );
            if let AlphaMode::Mask(cutoff) = material.alpha {
                ensure!(
                    cutoff.is_finite() && (0.0..=1.0).contains(&cutoff),
                    "Invalid alpha cutoff"
                );
            }
        }
        for batch in &self.batches {
            ensure!(
                batch.indices.start <= batch.indices.end
                    && batch.indices.end as usize <= self.indices.len()
                    && (batch.indices.end - batch.indices.start).is_multiple_of(3)
                    && batch.material < self.materials.len()
                    && batch.center.iter().all(|f| f.is_finite()),
                "Invalid scene batch"
            );
            for &index in &self.indices[batch.indices.start as usize..batch.indices.end as usize] {
                let fx = self.vertices[index as usize].fx;
                if fx != [0.; 4] {
                    ensure!(
                        BrickFx::decode(fx).is_some()
                            && matches!(
                                self.materials[batch.material].kind,
                                MaterialKind::VertexLit
                                    | MaterialKind::BrickOverlay
                                    | MaterialKind::BrickSurfaces
                            ),
                        "Invalid or non-brick FX marker"
                    );
                }
            }
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Camera {
    pub view_projection: [f32; 16],
    pub eye: [f32; 4],
    pub sun_direction: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient: [f32; 4],
    pub fog_color: [f32; 4],
    /// Fog start, visible distance, animation seconds, fog enabled.
    pub atmosphere: [f32; 4],
    /// Sky tint; w the sun flare's size.
    pub sky: [f32; 4],
    /// Sun flare colour; w its strength (0: none).
    pub flare: [f32; 4],
    /// Light where the sun does not reach; w 1 when set.
    pub shadow_color: [f32; 4],
    /// The map's own sun and ambient, which its lightmaps were baked with;
    /// `baked_sun_direction[3]` is 1 while the live light differs from them
    /// ([`Camera::apply_atmosphere`]), and 0 means they are not read.
    pub baked_sun_direction: [f32; 4],
    pub baked_sun_color: [f32; 4],
    pub baked_ambient: [f32; 4],
    /// The map's [`SceneData::sky_bands`], which far geometry fogs toward.
    pub sky_bands: SkyBands,
    /// Sky-tinted ambient ([`Camera::set_sky_ambient`]): x the strength (0:
    /// off, the flat ambient), yzw the sky's colour at unit brightness.
    pub shading: [f32; 4],
    /// The fog's height and most cover (`bri_content::environment::Fog::haze_uniform`).
    pub haze: [f32; 4],
    /// The ambient light in spaces the sky cannot see
    /// ([`SceneData::enclosed_ambient`]); w 1 when the map sets one.
    pub enclosed: [f32; 4],
    /// x: the run-time multiplier of every baked lightmap on a physical material (1: as the material's own strength gives it). The level's own factor
    /// is each material's `baked_lightmap` strength; a game raises this one for a view that brightens lightmaps (night vision doubles them again).
    pub lightmap: [f32; 4],
    /// How many of `actor_suns` are set, in x.
    pub actor_sun_count: [f32; 4],
    /// The suns a lit moving body may take ([`ActorLight::suns`]): for sun `i`, entry `2i` is the direction its light travels and
    /// `2i + 1` its colour ([`Camera::set_actor_suns`]).
    pub actor_suns: [[f32; 4]; 2 * MAX_ACTOR_SUNS],
}
/// Most suns a lit moving body can be offered.
pub const MAX_ACTOR_SUNS: usize = 64;
/// Most of them one body can take.
pub const MAX_BODY_SUNS: u8 = 8;
/// One sun a lit moving body can take: the direction its light travels and its colour (brightness included).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorSun {
    pub direction: [f32; 3],
    pub color: [f32; 3],
}
/// The light one lit moving body ([`MaterialKind::ActorLit`]) takes in place of the scene's: an ambient colour and the run of the camera's
/// [`ActorSun`]s that reach it (`sun_count` of them from `sun_first`, at most [`MAX_BODY_SUNS`]; bit `i` of `sun_mask` says sun
/// `sun_first + i` can see the body, a sun the map's geometry hides from it lighting nothing). A body with `scene_sun` keeps the scene's
/// own sun and takes `ambient` only as a floor under the scene's ambient (the light of the room it stands in). `radius` is the body's
/// bounding sphere, added to a lamp's radius when the lamp is ranked and reached, as the original does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorLight {
    pub ambient: [f32; 3],
    pub radius: f32,
    /// The sphere's middle: lamps are ranked and fitted at it, and the vertices lit by distance from the lamp.
    pub centre: [f32; 3],
    pub sun_first: u8,
    pub sun_count: u8,
    pub sun_mask: u8,
    pub scene_sun: bool,
}
impl ActorLight {
    fn valid(&self) -> bool {
        self.ambient
            .iter()
            .all(|v| v.is_finite() && (0.0..=MAX_TINT).contains(v))
            && self.radius.is_finite()
            && self.radius >= 0.0
            && self.centre.iter().all(|v| v.is_finite())
            && self.sun_count <= MAX_BODY_SUNS
            && usize::from(self.sun_first) + usize::from(self.sun_count) <= MAX_ACTOR_SUNS
    }
}
impl Camera {
    /// Offer lit moving bodies these suns (at most [`MAX_ACTOR_SUNS`]; extra ones are ignored).
    pub fn set_actor_suns(&mut self, suns: &[ActorSun]) {
        self.actor_sun_count = [0.0; 4];
        self.actor_suns = [[0.0; 4]; 2 * MAX_ACTOR_SUNS];
        for (i, sun) in suns.iter().take(MAX_ACTOR_SUNS).enumerate() {
            let d = sun.direction;
            let c = sun.color;
            if d.iter().chain(&c).any(|v| !v.is_finite()) {
                continue;
            }
            self.actor_suns[2 * i] = [d[0], d[1], d[2], 0.0];
            self.actor_suns[2 * i + 1] = [c[0], c[1], c[2], 0.0];
            self.actor_sun_count[0] = (i + 1) as f32;
        }
    }
    /// Set the run-time lightmap multiplier ([`Camera::lightmap`]); a non-finite or negative value is 1.
    pub fn set_lightmap_scale(&mut self, scale: f32) {
        self.lightmap[0] = if scale.is_finite() && scale >= 0.0 {
            scale.min(16.0)
        } else {
            1.0
        };
    }
    /// Native world uses Y up, right-handed coordinates and reversed 0..1
    /// depth ([`perspective`]).
    pub fn perspective(
        eye: [f32; 3],
        target: [f32; 3],
        aspect: f32,
        fov_y: f32,
        near: f32,
        far: f32,
    ) -> Self {
        let eye_v = Vec3::from(eye);
        let target_v = Vec3::from(target);
        let direction = (target_v - eye_v).normalize_or_zero();
        let target_v = if direction.length_squared() < 0.5 {
            eye_v + Vec3::NEG_Z
        } else {
            target_v
        };
        let up = if direction.dot(Vec3::Y).abs() > 0.9999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let view = glam::camera::rh::view::look_at_mat4(eye_v, target_v, up);
        let projection = perspective(fov_y, aspect, near, far);
        Self {
            view_projection: (projection * view).to_cols_array(),
            eye: [eye[0], eye[1], eye[2], 1.0],
            sun_direction: [0.3, -1.0, 0.4, 0.0],
            sun_color: [0.7, 0.7, 0.7, 0.0],
            ambient: [0.35, 0.35, 0.35, 0.0],
            fog_color: [0.0; 4],
            atmosphere: [0.0; 4],
            ..Self::default()
        }
    }
    /// A camera looking along `forward` with its own `up`, so a view at or
    /// past straight up or down keeps its roll (the player camera turns by
    /// yaw then pitch, as Torque's eye transform does).
    pub fn oriented(
        eye: [f32; 3],
        forward: [f32; 3],
        up: [f32; 3],
        aspect: f32,
        fov_y: f32,
        near: f32,
        far: f32,
    ) -> Self {
        let forward = Vec3::from(forward).normalize_or_zero();
        let up = Vec3::from(up).normalize_or_zero();
        if forward.length_squared() < 0.5
            || up.length_squared() < 0.5
            || forward.cross(up).length_squared() < 1e-6
        {
            let target = Vec3::from(eye) + forward;
            return Self::perspective(eye, target.to_array(), aspect, fov_y, near, far);
        }
        let view = glam::camera::rh::view::look_to_mat4(Vec3::from(eye), forward, up);
        let projection = perspective(fov_y, aspect, near, far);
        Self {
            view_projection: (projection * view).to_cols_array(),
            ..Self::perspective(
                eye,
                [eye[0], eye[1], eye[2] - 1.0],
                aspect,
                fov_y,
                near,
                far,
            )
        }
    }
    pub fn apply_environment(&mut self, scene: &SceneData) {
        self.sun_direction[..3].copy_from_slice(&scene.sun_direction);
        self.sun_color[..3].copy_from_slice(&scene.sun_color);
        self.ambient[..3].copy_from_slice(&scene.ambient);
        self.fog_color[..3].copy_from_slice(&scene.fog.color);
        self.fog_color[3] = f32::from(u8::from(scene.sky_below));
        self.atmosphere[0] = scene.fog.start;
        self.atmosphere[1] = scene.fog.end;
        self.atmosphere[3] = if scene.fog.end > 0.0 { 1.0 } else { 0.0 };
        self.sky_bands = scene.sky_bands;
        self.haze = scene.fog.haze_uniform();
        self.enclosed = scene
            .enclosed_ambient
            .map_or([0.0; 4], |c| [c[0], c[1], c[2], 1.0]);
        // Kept in baked_ambient.w until a live environment relights.
        self.baked_ambient[3] = scene.lightmap_sky_share.clamped(0.0, 1.0);
    }
    /// The live environment (`bri_content::atmosphere::resolve`) over the
    /// map's own values, set by [`Camera::apply_environment`] first.
    /// Lightmaps are relit only when the sun or ambient light differs from
    /// what they were baked with, so an untouched map costs nothing.
    pub fn apply_atmosphere(&mut self, live: &bri_content::atmosphere::Live) {
        let baked_direction = [
            self.sun_direction[0],
            self.sun_direction[1],
            self.sun_direction[2],
        ];
        let baked_color = [self.sun_color[0], self.sun_color[1], self.sun_color[2]];
        let baked_ambient = [self.ambient[0], self.ambient[1], self.ambient[2]];
        let differs = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1e-4);
        let relit = differs(baked_direction, live.sun_direction)
            || differs(baked_color, live.direct_light)
            || differs(baked_ambient, live.ambient_light)
            || live.shadow_color.is_some();
        self.baked_sun_direction = [
            baked_direction[0],
            baked_direction[1],
            baked_direction[2],
            f32::from(u8::from(relit)),
        ];
        self.baked_sun_color = [baked_color[0], baked_color[1], baked_color[2], 0.0];
        self.baked_ambient = [
            baked_ambient[0],
            baked_ambient[1],
            baked_ambient[2],
            self.baked_ambient[3],
        ];
        self.sun_direction[..3].copy_from_slice(&live.sun_direction);
        self.sun_color[..3].copy_from_slice(&live.direct_light);
        self.ambient[..3].copy_from_slice(&live.ambient_light);
        self.shadow_color = match live.shadow_color {
            Some([r, g, b]) => [r, g, b, 1.0],
            None => [0.0; 4],
        };
        self.fog_color[..3].copy_from_slice(&live.fog_color);
        self.atmosphere[0] = live.fog_start;
        self.atmosphere[1] = live.fog_end;
        self.atmosphere[3] = if live.fog_end > 0.0 { 1.0 } else { 0.0 };
        if let Some(height) = live.fog_height {
            self.haze[0] = height;
        }
        if let Some(max) = live.fog_max {
            self.haze[1] = max;
        }
        self.sky = [
            live.sky_tint[0],
            live.sky_tint[1],
            live.sky_tint[2],
            live.flare.1,
        ];
        self.flare = live.flare.0;
    }
    /// Turn sky-tinted ambient on or off. On, faces turned up take the
    /// ambient light in the sky's colour and faces turned down a darker one,
    /// in Unified and Dynamic lighting (Classic keeps the flat ambient).
    /// Call after the environment is applied: it reads the sky's upper
    /// bands, tint and the fog colour behind them.
    pub fn set_sky_ambient(&mut self, on: bool) {
        self.set_sky_ambient_shading(on);
        if shadow_debug() {
            static PREV: std::sync::Mutex<Option<([f32; 4], [f32; 4])>> =
                std::sync::Mutex::new(None);
            let now = (self.shading, self.enclosed);
            let mut prev = PREV.lock().unwrap_or_else(|e| e.into_inner());
            if prev.as_ref() != Some(&now) {
                eprintln!(
                    "shadow-debug: sky ambient shading {:?} enclosed {:?} (w 1 when the map sets one)",
                    self.shading, self.enclosed
                );
                *prev = Some(now);
            }
        }
    }
    fn set_sky_ambient_shading(&mut self, on: bool) {
        self.shading = [0.0; 4];
        if !on {
            return;
        }
        let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
        for row in &self.sky_bands[SKY_ELEVATIONS * 2 / 3..] {
            for band in row {
                let share = if band[3] > 1.0 { 1.0 } else { band[3].max(0.0) };
                for c in 0..3 {
                    let tinted = band[c] * self.sky[c];
                    sum[c] += tinted * share + self.fog_color[c] * (1.0 - share);
                }
                weight += 1.0;
            }
        }
        if weight <= 0.0 {
            return;
        }
        let colour = sum.map(|c| c / weight);
        let luma = 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2];
        if luma.is_nan() || luma <= 0.02 || !colour.iter().all(|c| c.is_finite()) {
            return;
        }
        // A tint may remove light but must not raise any channel: otherwise
        // clamping saturated paint can make even its perceived brightness rise.
        let peak = colour.iter().copied().fold(0.0f32, f32::max);
        self.shading = [1.0, colour[0] / peak, colour[1] / peak, colour[2] / peak];
    }
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            view_projection: Mat4::IDENTITY.to_cols_array(),
            eye: [0.0, 0.0, 0.0, 1.0],
            sun_direction: [0.0, -1.0, 0.0, 0.0],
            sun_color: [0.7, 0.7, 0.7, 0.0],
            ambient: [0.3, 0.3, 0.3, 0.0],
            fog_color: [0.0; 4],
            atmosphere: [0.0; 4],
            sky: [1.0, 1.0, 1.0, 1.0],
            flare: [0.0; 4],
            shadow_color: [0.0; 4],
            baked_sun_direction: [0.0; 4],
            baked_sun_color: [0.0; 4],
            baked_ambient: [0.0; 4],
            shading: [0.0; 4],
            haze: bri_content::environment::Fog::default().haze_uniform(),
            enclosed: [0.0; 4],
            lightmap: [1.0, 0.0, 0.0, 0.0],
            actor_sun_count: [0.0; 4],
            actor_suns: [[0.0; 4]; 2 * MAX_ACTOR_SUNS],
            sky_bands: Default::default(),
        }
    }
}

/// The material buffers of a scene whose texture coordinates follow a chain of modifiers.
pub(crate) struct DynamicUv {
    entries: Vec<(wgpu::Buffer, Vec<bri_content::shape::UvMotion>)>,
}

impl DynamicUv {
    /// Write the map each chain makes at `time` seconds into its buffer (floats 21 to 26).
    fn write(&self, queue: &wgpu::Queue, time: f64) {
        for (buffer, chain) in &self.entries {
            let map = bri_content::uv_affine::chain_affine(chain, time).to_array();
            queue.write_buffer(buffer, 21 * 4, bytemuck::cast_slice(&map));
        }
    }
}

pub struct GpuScene {
    sky_revision: Arc<std::sync::atomic::AtomicU64>,
    /// Unique to this scene value (a batch view gets its own), so a shadow
    /// layer can name it without a pointer that a later scene may reuse.
    unique: u64,
    material_descriptors: Vec<Material>,
    image_signatures: Vec<([u32; 2], bool, [u8; 32])>,
    /// The images' textures, for `patch_images`.
    textures: Arc<Vec<wgpu::Texture>>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    materials: Vec<wgpu::BindGroup>,
    /// The material parameter buffers, by material index: diagnostics read
    /// back what the GPU actually has (the bind groups alone hide them).
    param_buffers: Vec<wgpu::Buffer>,
    /// Material buffers whose texture map is rewritten every frame (UV chains).
    #[allow(dead_code)] // held so the renderer registry keeps seeing it
    dynamic_uv: Option<Arc<DynamicUv>>,
    batches: Vec<MeshBatch>,
    /// Opaque/alpha/additive, double sided, background, alpha-masked.
    /// (blend, double sided, sky/cloud background, alpha mask, water plane)
    material_modes: Vec<MaterialMode>,
    /// Whether any of its surfaces can be emissive (unlit materials, or a
    /// brick with the Glow colour FX): only those scenes draw into the
    /// ambient occlusion exclusion mask, so the mask pass skips the rest
    /// of the world instead of drawing it a second time.
    pub(crate) emissive: bool,
    /// World-space bounds of static chunk geometry; unbounded scenes always draw.
    pub(crate) bounds: Option<(Vec3, Vec3)>,
    /// The bounds of the scene's own vertices (model space for instanced
    /// scenes), whether or not it is culled by them; None when empty.
    extent: Option<(Vec3, Vec3)>,
    /// The bounds of the vertices the sun-shadow passes can draw (see
    /// [`shadow_vertex_extent`]): what the far pages' fits and the
    /// offscreen casters' reach cover. None when no batch can cast.
    shadow_extent: Option<(Vec3, Vec3)>,
    /// Per batch, the bounds [`shadow_vertex_extent`] gives it alone, so
    /// [`GpuScene::batch_view`] can narrow a scene to one of them.
    batch_shadow_extents: Vec<Option<(Vec3, Vec3)>>,
    /// Shader-displaced geometry retains the full instance path.
    instance_cullable: bool,
    /// Extents belong to this revision of the shared vertex geometry.
    instance_bounds_revision: u64,
    /// A pooled chunk's place in its shared block (`crate::pool`); its
    /// indices are chunk-local, drawn from `first_index` at `base_vertex`.
    /// Zero for scenes with buffers of their own.
    slot: Option<Arc<crate::pool::Slot>>,
    base_vertex: i32,
    first_index: u32,
    /// A pooled chunk's translucent batches, in the translucent pool.
    translucent: Option<Box<GpuScene>>,
    /// Where the source `SceneData`'s vertices landed in this scene: runs of
    /// source vertices and the local vertex each starts at, for
    /// `hide_vertices`. Empty when every source vertex is at its own index.
    vertex_runs: Vec<(Range<u32>, u32)>,
    pub vertex_count: usize,
    pub index_count: usize,
    pub image_count: usize,
}
fn image_signatures(data: &SceneData) -> Vec<([u32; 2], bool, [u8; 32])> {
    data.images.iter().map(image_signature).collect()
}

fn image_signature(image: &SceneImage) -> ([u32; 2], bool, [u8; 32]) {
    use sha2::{Digest, Sha256};
    (
        [image.width, image.height],
        image.srgb,
        Sha256::digest(&image.rgba).into(),
    )
}

/// One uploaded image: its mipmapped texture, the views materials bind and
/// the signature `upload_geometry_shared` compares.
#[derive(Clone)]
struct SharedTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    base_view: wgpu::TextureView,
    signature: ([u32; 2], bool, [u8; 32]),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextureKey {
    label: String,
    size: [u32; 2],
    srgb: bool,
    cutoff: Option<u32>,
}

/// Textures [`SceneRenderer::upload_cached`] made, kept for the next scene
/// that draws the same images (a new outfit on a body). Belongs to one
/// device: drop it with the renderer.
#[derive(Default)]
pub struct TextureCache {
    textures: std::collections::HashMap<TextureKey, SharedTexture>,
}

impl TextureCache {
    /// Prune only a caller-owned cache; used by the water copy lifetime.
    pub(crate) fn retain_labels(&mut self, labels: &std::collections::BTreeSet<String>) {
        self.textures.retain(|key, _| labels.contains(&key.label));
    }

    /// Images held.
    pub fn len(&self) -> usize {
        self.textures.len()
    }
    pub fn is_empty(&self) -> bool {
        self.textures.is_empty()
    }
}

/// Make, mipmap and fill `image`'s texture.
fn image_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &SceneImage,
    cutoff: Option<f32>,
) -> SharedTexture {
    let size = wgpu::Extent3d {
        width: image.width,
        height: image.height,
        depth_or_array_layers: 1,
    };
    let levels = match cutoff {
        Some(cutoff) => crate::mipmap::chain_preserving_coverage(
            image.width,
            image.height,
            &image.rgba,
            image.srgb,
            cutoff,
        ),
        None => crate::mipmap::chain(image.width, image.height, &image.rgba, image.srgb),
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&image.label),
        size,
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if image.srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, (width, height, rgba)) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba.as_ref(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(*height),
            },
            wgpu::Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            },
        );
    }
    SharedTexture {
        view: texture.create_view(&Default::default()),
        base_view: texture.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(1),
            ..Default::default()
        }),
        signature: image_signature(image),
        texture,
    }
}

/// Most a tint channel may be: above 1 brightens (a 2x modulated colour reaches 2).
pub const MAX_TINT: f32 = 4.0;

/// Per-object state. Geometry, materials and textures remain in a shared GpuScene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTransform {
    pub transform: Mat4,
    pub tint: [f32; 4],
}
impl Default for SceneTransform {
    fn default() -> Self {
        Self {
            transform: Mat4::IDENTITY,
            tint: [1.; 4],
        }
    }
}
impl SceneTransform {
    fn validate(&self) -> Result<()> {
        let m = self.transform;
        ensure!(
            m.is_finite()
                && m.determinant() > 1e-8
                && m.x_axis.w == 0.
                && m.y_axis.w == 0.
                && m.z_axis.w == 0.
                && m.w_axis.w == 1.
                && m.w_axis.truncate().abs().max_element() < 1e7
                && [m.x_axis, m.y_axis, m.z_axis]
                    .iter()
                    .all(|v| v.truncate().length() <= 1000.)
                && self
                    .tint
                    .iter()
                    .all(|v| v.is_finite() && (0. ..=MAX_TINT).contains(v)),
            "Invalid scene instance transform/tint"
        );
        Ok(())
    }
    fn record(
        &self,
        clip: ClipPlane,
        light: Option<ActorLight>,
        lens_glow: [f32; 2],
    ) -> InstanceRecord {
        InstanceRecord {
            transform: self.transform.to_cols_array_2d(),
            tint: self.tint,
            clip,
            // w below zero: the scene's own sun, under an ambient floor (zero when none).
            light: light.map_or([0.0, 0.0, 0.0, -1.0], |l| {
                [
                    l.ambient[0],
                    l.ambient[1],
                    l.ambient[2],
                    if l.scene_sun {
                        -1.0
                    } else {
                        f32::from(l.sun_first)
                            + 256.0 * f32::from(l.sun_count)
                            + 65536.0 * f32::from(l.sun_mask)
                    },
                ]
            }),
            reach: light.map_or([0.0; 4], |l| {
                [l.radius, l.centre[0], l.centre[1], l.centre[2]]
            }),
            lens_glow,
        }
    }
}
/// A world plane `[x, y, z, w]` cutting one instance: it draws only where
/// `x*px + y*py + z*pz + w >= 0`. A body part way through a portal draws
/// twice, each copy cut at the opening, so half shows on either side.
pub type ClipPlane = [f32; 4];
/// Cuts nothing.
pub const KEEP_ALL: ClipPlane = [0., 0., 0., 1.];
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct InstanceRecord {
    transform: [[f32; 4]; 4],
    tint: [f32; 4],
    clip: ClipPlane,
    /// A lit moving body's own light: ambient rgb and its suns (first + 256 * count), or w -1 for the scene's sun (ambient then a floor).
    light: [f32; 4],
    /// The lit body's bounding sphere: radius (added to a lamp's radius), then its centre.
    reach: [f32; 4],
    /// A vehicle's lamp lens glow, 0 to 1 per headlamp and taillamp:
    /// the lens materials' emission ramps with these levels.
    lens_glow: [f32; 2],
}

/// One bounded persistent instance buffer per shared model group. Update at most
/// once per submission, like the camera. Empty updates remove every instance.
pub struct GpuInstances {
    buffer: wgpu::Buffer,
    transforms: Vec<SceneTransform>,
    /// Per instance, or empty when none is cut.
    clips: Vec<ClipPlane>,
    /// Per instance, or empty when every instance takes the scene's light.
    lights: Vec<ActorLight>,
    /// Per instance, or empty when no lens glows: `[headlamp, taillamp]` 0 to 1.
    lens_glows: Vec<[f32; 2]>,
    capacity: usize,
    /// Depth passes share the same opaque runs, including across fades.
    opaque: Vec<Range<u32>>,
    /// Color, ambient light and lamp glow never change depth.
    depth_revision: u64,
}
impl GpuInstances {
    pub fn new(device: &wgpu::Device, capacity: usize) -> Result<Self> {
        ensure!(
            (1..=16384).contains(&capacity),
            "Scene instance capacity must be1..16384"
        );
        let size = capacity as u64 * std::mem::size_of::<InstanceRecord>() as u64;
        ensure!(
            size <= device.limits().max_buffer_size,
            "Instance buffer exceeds device limit"
        );
        Ok(Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("shared model instances"),
                size,
                // COPY_SRC serves the offscreen lens diagnostics' readback.
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            transforms: Vec::new(),
            clips: Vec::new(),
            lights: Vec::new(),
            lens_glows: Vec::new(),
            capacity,
            depth_revision: next_unique(),
            opaque: Vec::new(),
        })
    }
    pub fn len(&self) -> usize {
        self.transforms.len()
    }
    pub fn is_empty(&self) -> bool {
        self.transforms.is_empty()
    }
    /// Diagnostics: the instance buffer itself, for a readback copy.
    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }
    /// Validate everything before changing CPU/GPU state. Returns false when
    /// unchanged, allowing static world items to incur no per-frame upload.
    pub fn update(&mut self, queue: &wgpu::Queue, transforms: &[SceneTransform]) -> Result<bool> {
        self.update_clipped(queue, transforms, &[])
    }
    /// `update`, with each instance cut by its plane in `clips` (one per
    /// transform, or none).
    pub fn update_clipped(
        &mut self,
        queue: &wgpu::Queue,
        transforms: &[SceneTransform],
        clips: &[ClipPlane],
    ) -> Result<bool> {
        self.update_lit(queue, transforms, clips, &[])
    }
    /// [`Self::update_clipped`], with each instance of a lit moving body ([`MaterialKind::ActorLit`]) taking its own
    /// light from `lights` (one per transform, or none for the scene's).
    pub fn update_lit(
        &mut self,
        queue: &wgpu::Queue,
        transforms: &[SceneTransform],
        clips: &[ClipPlane],
        lights: &[ActorLight],
    ) -> Result<bool> {
        self.update_lensed(queue, transforms, clips, lights, &[])
    }
    /// [`Self::update_lit`], with each instance's lamp lens glow levels from
    /// `lens_glows` (one `[headlamp, taillamp]` per transform, or none for all off).
    pub fn update_lensed(
        &mut self,
        queue: &wgpu::Queue,
        transforms: &[SceneTransform],
        clips: &[ClipPlane],
        lights: &[ActorLight],
        lens_glows: &[[f32; 2]],
    ) -> Result<bool> {
        ensure!(
            lights.is_empty() || lights.len() == transforms.len(),
            "One light per scene instance"
        );
        ensure!(
            lens_glows.is_empty() || lens_glows.len() == transforms.len(),
            "One lamp glow per scene instance"
        );
        ensure!(
            lights.iter().all(ActorLight::valid),
            "Invalid scene instance light"
        );
        ensure!(
            transforms.len() <= self.capacity,
            "Scene instance capacity exceeded"
        );
        ensure!(
            clips.is_empty() || clips.len() == transforms.len(),
            "One clip plane per scene instance"
        );
        for transform in transforms {
            transform.validate()?;
        }
        ensure!(
            clips.iter().flatten().all(|v| v.is_finite()),
            "Invalid scene instance clip plane"
        );
        ensure!(
            lens_glows
                .iter()
                .flatten()
                .all(|v| v.is_finite() && (0. ..=4.).contains(v)),
            "Invalid scene instance lamp glow"
        );
        let clips = if clips.iter().all(|c| *c == KEEP_ALL) {
            &[]
        } else {
            clips
        };
        let lens_glows = if lens_glows.iter().all(|g| *g == [0.; 2]) {
            &[]
        } else {
            lens_glows
        };
        if self.transforms == transforms
            && self.clips == clips
            && self.lights == lights
            && self.lens_glows == lens_glows
        {
            return Ok(false);
        }
        if !transforms.is_empty() {
            let records: Vec<_> = transforms
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    t.record(
                        clips.get(i).copied().unwrap_or(KEEP_ALL),
                        lights.get(i).copied(),
                        lens_glows.get(i).copied().unwrap_or([0.; 2]),
                    )
                })
                .collect();
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&records));
        }
        let membership_changed = self.transforms.len() != transforms.len()
            || self
                .transforms
                .iter()
                .zip(transforms)
                .any(|(a, b)| (a.tint[3] == 1.) != (b.tint[3] == 1.));
        if membership_changed {
            self.opaque.clear();
            for (i, t) in transforms.iter().enumerate() {
                if t.tint[3] == 1. {
                    let i = i as u32;
                    if let Some(run) = self.opaque.last_mut().filter(|r| r.end == i) {
                        run.end += 1;
                    } else {
                        self.opaque.push(i..i + 1);
                    }
                }
            }
        }
        if membership_changed
            || self.clips != clips
            || self
                .transforms
                .iter()
                .zip(transforms)
                .any(|(a, b)| a.transform != b.transform)
        {
            self.depth_revision = next_unique();
        }
        transforms.clone_into(&mut self.transforms);
        clips.clone_into(&mut self.clips);
        lights.clone_into(&mut self.lights);
        lens_glows.clone_into(&mut self.lens_glows);
        Ok(true)
    }
    /// The transforms the last update wrote: where the instances draw.
    pub fn transforms(&self) -> &[SceneTransform] {
        &self.transforms
    }
    /// Whether some instance is cut by a clip plane.
    pub fn clipped(&self) -> bool {
        !self.clips.is_empty()
    }
}

impl GpuScene {
    /// Stop drawing every batch that lies inside one of `ranges` (index
    /// ranges of a smashed map shape). Upload the scene again to restore them.
    /// A batch's index range in the scene's (possibly shared) index buffer.
    fn index_range(&self, batch: &Range<u32>) -> Range<u32> {
        self.first_index + batch.start..self.first_index + batch.end
    }
    /// Stop drawing the source vertices `range` (one brick of a chunk) now,
    /// without a rebuild: they collapse to one point, so their triangles
    /// cover nothing, shadows included. A later upload of the scene draws
    /// them again.
    pub fn hide_vertices(&self, queue: &wgpu::Queue, range: Range<u32>) {
        self.sky_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        const HIDDEN: SceneVertex = SceneVertex {
            position: [0.; 3],
            normal: [0.; 3],
            uv: [0.; 2],
            lightmap_uv: [0.; 2],
            color: [0.; 4],
            fx: [0.; 4],
        };
        let size = std::mem::size_of::<SceneVertex>() as u64;
        for local in local_spans(&self.vertex_runs, self.vertex_count as u32, range.clone()) {
            let first = self.base_vertex as u64 + u64::from(local.start);
            let hidden = vec![HIDDEN; local.len()];
            queue.write_buffer(&self.vertices, first * size, bytemuck::cast_slice(&hidden));
        }
        if let Some(translucent) = &self.translucent {
            translucent.hide_vertices(queue, range);
        }
    }
    pub fn hide_indices(&mut self, ranges: &[Range<u32>]) {
        self.sky_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.batches.retain(|b| {
            !ranges
                .iter()
                .any(|r| r.start <= b.indices.start && b.indices.end <= r.end)
        });
    }
    /// Update a posed model with unchanged topology/materials. The caller must
    /// re-upload if visibility, mesh frame topology or appearance bindings change.
    /// One update per scene per submission: GPU writes are not per-draw snapshots.
    pub fn update_vertices(
        &mut self,
        queue: &wgpu::Queue,
        vertices: &[SceneVertex],
        centers: &[[f32; 3]],
    ) -> Result<()> {
        ensure!(
            vertices.len() == self.vertex_count && centers.len() == self.batches.len(),
            "Dynamic scene topology changed"
        );
        // Every float of every vertex (fx included), as one flat slice: a
        // dynamic scene re-sends its vertices every frame.
        ensure!(
            bytemuck::cast_slice::<SceneVertex, f32>(vertices)
                .iter()
                .all(|x| x.is_finite())
                && centers.iter().flatten().all(|x| x.is_finite()),
            "Non-finite dynamic scene"
        );
        if !vertices.is_empty() {
            queue.write_buffer(&self.vertices, 0, bytemuck::cast_slice(vertices));
        }
        // Posed scenes are casters and never form the far layer, so
        // the full vertex extent stands in for the shadow extent: a batch's
        // blend or sky material would only shrink the box, and the pose
        // path re-sends vertices every frame.
        let extent = vertex_extent(vertices);
        self.extent = extent;
        self.shadow_extent = extent;
        self.batch_shadow_extents = vec![extent; self.batches.len()];
        self.instance_cullable = vertices.iter().all(|v| v.fx == [0.; 4]);
        self.emissive = emissive_geometry(&self.material_descriptors, vertices);
        self.instance_bounds_revision = self
            .sky_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .wrapping_add(1);
        for (batch, center) in self.batches.iter_mut().zip(centers) {
            batch.center = *center;
        }
        Ok(())
    }
}

impl GpuScene {
    /// Rewrites images `changed` of the uploaded scene from `images` (the
    /// same scene data, edited in place: same sizes), every mip level. The
    /// map's lightmaps take their leak cleanup this way once the map
    /// lighting bake is done. Masked (alpha-tested) images keep their
    /// coverage-preserving mips only through a full upload.
    pub fn patch_images(
        &self,
        queue: &wgpu::Queue,
        images: &[SceneImage],
        changed: &[usize],
    ) -> Result<()> {
        if !changed.is_empty() {
            self.sky_revision
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        for &index in changed {
            let (Some(image), Some(texture)) = (images.get(index), self.textures.get(index)) else {
                anyhow::bail!("Patched image {index} is not in the scene");
            };
            ensure!(
                texture.width() == image.width && texture.height() == image.height,
                "Patched image {index} changed size"
            );
            for (level, (width, height, rgba)) in
                crate::mipmap::chain(image.width, image.height, &image.rgba, image.srgb)
                    .iter()
                    .enumerate()
            {
                if level as u32 >= texture.mip_level_count() {
                    break;
                }
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: level as u32,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    rgba.as_ref(),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(*height),
                    },
                    wgpu::Extent3d {
                        width: *width,
                        height: *height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        Ok(())
    }
    /// A view drawing only `batch`, sharing this scene's GPU buffers, textures
    /// and bind groups. Lets one uploaded mesh set carry independently
    /// instanced parts (terrain tiles) without duplicating GPU resources.
    pub fn batch_view(&self, batch: usize) -> Result<GpuScene> {
        let selected = self
            .batches
            .get(batch)
            .context("Scene batch view out of range")?
            .clone();
        // The view draws one batch, so the shadow extent narrows to that
        // batch's own vertices (a terrain tile, not the whole field).
        let shadow_extent = self.batch_shadow_extents.get(batch).copied().flatten();
        Ok(GpuScene {
            dynamic_uv: None,
            sky_revision: self.sky_revision.clone(),
            unique: next_unique(),
            material_descriptors: self.material_descriptors.clone(),
            image_signatures: self.image_signatures.clone(),
            textures: self.textures.clone(),
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
            materials: self.materials.clone(),
            param_buffers: self.param_buffers.clone(),
            batches: vec![selected],
            material_modes: self.material_modes.clone(),
            emissive: self.emissive,
            bounds: self.bounds,
            extent: self.extent,
            shadow_extent,
            batch_shadow_extents: vec![shadow_extent],
            instance_cullable: self.instance_cullable,
            instance_bounds_revision: self.instance_bounds_revision,
            slot: self.slot.clone(),
            base_vertex: self.base_vertex,
            first_index: self.first_index,
            translucent: None,
            vertex_runs: self.vertex_runs.clone(),
            vertex_count: self.vertex_count,
            index_count: self.index_count,
            image_count: self.image_count,
        })
    }
    /// Diagnostics: the GPU parameter buffer of material index `i`, so a
    /// probe can read back what the shader actually sees.
    pub fn param_buffer(&self, i: usize) -> Option<&wgpu::Buffer> {
        self.param_buffers.get(i)
    }
    /// Diagnostics: the CPU-side material descriptors (names and kinds), by index.
    pub fn materials(&self) -> &[Material] {
        &self.material_descriptors
    }
}

/// The bounds of `vertices`, widened by what brick shape FX move them in
/// the shader (up to 0.1 units); None when there are none.
/// Whether `vertices` drawn with `materials` can show an emissive surface:
/// an unlit material, or a brick vertex carrying the Glow colour FX (code
/// bits 0..3 of `BrickFx::encode`, colour 3).
fn emissive_geometry(materials: &[Material], vertices: &[SceneVertex]) -> bool {
    materials.iter().any(|m| {
        m.emissive_overlay || matches!(m.kind, MaterialKind::Unlit | MaterialKind::UnlitOverlay)
    }) || vertices.iter().any(glow_vertex)
}
fn glow_vertex(v: &SceneVertex) -> bool {
    let code = v.fx[3];
    code >= 1.0 && ((code as u32 - 1) & 7) == 3
}
fn vertex_extent(vertices: &[SceneVertex]) -> Option<(Vec3, Vec3)> {
    let (min, max) = vertices.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(min, max), v| {
            (
                min.min(Vec3::from(v.position)),
                max.max(Vec3::from(v.position)),
            )
        },
    );
    let margin = Vec3::splat(0.2);
    (!vertices.is_empty()).then_some((min - margin, max + margin))
}
/// Whether a batch's material draws in the sun-shadow passes: the caster
/// pass skips blended and sky/cloud batches (see `render_view_shadows`), so
/// only the rest can cast a shadow.
fn shadow_batch(modes: &[MaterialMode], batch: &MeshBatch) -> bool {
    modes
        .get(batch.material)
        .is_some_and(|mode| mode.0 == 0 && !mode.2)
}
/// The bounds of the vertices `batches` reference, widened like
/// [`vertex_extent`]: what the sun-shadow passes of those batches can draw.
/// A batch drawn with a material the shadow passes skip - a sky box's, a sea
/// of blended water - holds none, so a scene holding only those has none too
/// and must not drag the far pages' fits towards geometry that never
/// shades: a sky box centred on the world origin or a sea plate a thousand
/// units wider than the map would otherwise stretch the pages' boxes until
/// their coarse texels smear distant shadows away.
fn shadow_vertex_extent(
    vertices: &[SceneVertex],
    indices: &[u32],
    batches: &[MeshBatch],
    modes: &[MaterialMode],
) -> Option<(Vec3, Vec3)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for batch in batches.iter().filter(|batch| shadow_batch(modes, batch)) {
        for &index in &indices[batch.indices.start as usize..batch.indices.end as usize] {
            if let Some(vertex) = vertices.get(index as usize) {
                let position = Vec3::from(vertex.position);
                min = min.min(position);
                max = max.max(position);
            }
        }
    }
    let margin = Vec3::splat(0.2);
    min.x.is_finite().then_some((min - margin, max + margin))
}
/// Per batch, the bounds [`shadow_vertex_extent`] gives it alone.
fn batch_shadow_extents(
    vertices: &[SceneVertex],
    indices: &[u32],
    batches: &[MeshBatch],
    modes: &[MaterialMode],
) -> Vec<Option<(Vec3, Vec3)>> {
    batches
        .iter()
        .map(|batch| shadow_vertex_extent(vertices, indices, std::slice::from_ref(batch), modes))
        .collect()
}
/// The smallest box holding every extent of a scene's batches.
fn union_shadow_extents(extents: &[Option<(Vec3, Vec3)>]) -> Option<(Vec3, Vec3)> {
    extents.iter().flatten().fold(None, |union, &(min, max)| {
        Some(match union {
            Some((lo, hi)) => (lo.min(min), hi.max(max)),
            None => (min, max),
        })
    })
}
/// Vertex/index buffers never have zero size; empty scenes carry no batches.
fn geometry_buffers(
    device: &wgpu::Device,
    label: &str,
    data: &SceneData,
) -> (wgpu::Buffer, wgpu::Buffer) {
    let empty_vertex = [SceneVertex {
        position: [0.; 3],
        normal: [0.; 3],
        uv: [0.; 2],
        lightmap_uv: [0.; 2],
        color: [0.; 4],
        fx: [0.; 4],
    }];
    let vertices = device.buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(if data.vertices.is_empty() {
            &empty_vertex
        } else {
            &data.vertices
        }),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });
    let indices = device.buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("scene indices"),
        contents: bytemuck::cast_slice(if data.indices.is_empty() {
            &[0u32]
        } else {
            &data.indices
        }),
        usage: wgpu::BufferUsages::INDEX,
    });
    (vertices, indices)
}

/// A chunk's geometry split in two by `second`: each part keeps only the
/// vertices its batches use, re-indexed from zero.
/// Where source vertices `range` are in a scene with these `runs` (empty:
/// every source vertex at its own index, `count` of them): local spans.
fn local_spans(runs: &[(Range<u32>, u32)], count: u32, range: Range<u32>) -> Vec<Range<u32>> {
    let identity = [(0..count, 0)];
    let runs = if runs.is_empty() { &identity[..] } else { runs };
    runs.iter()
        .filter_map(|(run, local)| {
            let (start, end) = (range.start.max(run.start), range.end.min(run.end));
            (start < end).then(|| local + (start - run.start)..local + (end - run.start))
        })
        .collect()
}

/// One part of a split scene: vertices, indices, batches and vertex runs.
type SplitPart = (
    Vec<SceneVertex>,
    Vec<u32>,
    Vec<MeshBatch>,
    Vec<(Range<u32>, u32)>,
);

/// Split a scene's batches into two parts with vertices of their own. Each
/// part keeps its vertices in source order, so one brick's vertices stay
/// together; the runs map source vertices to the part's (see
/// `GpuScene::vertex_runs`).
fn split_batches(data: &SceneData, second: impl Fn(&MeshBatch) -> bool) -> [SplitPart; 2] {
    let mut parts: [SplitPart; 2] = Default::default();
    let mut remap = [
        vec![u32::MAX; data.vertices.len()],
        vec![u32::MAX; data.vertices.len()],
    ];
    let range = |batch: &MeshBatch| batch.indices.start as usize..batch.indices.end as usize;
    for batch in &data.batches {
        let p = usize::from(second(batch));
        for &index in &data.indices[range(batch)] {
            remap[p][index as usize] = 0;
        }
    }
    for (p, (vertices, _, _, runs)) in parts.iter_mut().enumerate() {
        for (source, mapped) in remap[p].iter_mut().enumerate() {
            if *mapped == u32::MAX {
                continue;
            }
            let (source, local) = (source as u32, vertices.len() as u32);
            *mapped = local;
            vertices.push(data.vertices[source as usize]);
            match runs.last_mut() {
                Some((run, start))
                    if run.end == source && *start + (run.end - run.start) == local =>
                {
                    run.end += 1;
                }
                _ => runs.push((source..source + 1, local)),
            }
        }
    }
    for batch in &data.batches {
        let p = usize::from(second(batch));
        let (_, indices, batches, _) = &mut parts[p];
        let start = indices.len() as u32;
        indices.extend(
            data.indices[range(batch)]
                .iter()
                .map(|&index| remap[p][index as usize]),
        );
        batches.push(MeshBatch {
            zone: batch.zone,
            indices: start..indices.len() as u32,
            material: batch.material,
            center: batch.center,
        });
    }
    parts
}

/// Clip-space planes (a, b, c, d) with inside meaning ax+by+cz+d >= 0.
/// The world bounds of `casters`' geometry: every scene's shadow extent (the
/// vertices its shadow passes draw - never a sky box or a blended sea, which
/// shade nothing), and each instanced scene's shadow extent under its
/// transforms. None without any.
fn world_bounds(casters: ShadowCasters<'_>) -> Option<(Vec3, Vec3)> {
    let mut bounds: Option<(Vec3, Vec3)> = None;
    let mut extend = |scene: &GpuScene, model: Mat4| {
        if let Some((min, max)) = scene.shadow_extent {
            for i in 0..8 {
                let p = model.transform_point3(Vec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                ));
                bounds = Some(bounds.map_or((p, p), |(a, b)| (a.min(p), b.max(p))));
            }
        }
    };
    for scene in casters.scenes {
        extend(scene, Mat4::IDENTITY);
    }
    for (scene, instances) in casters.instances {
        for t in &instances.transforms {
            extend(scene, t.transform);
        }
    }
    bounds.filter(|(a, b)| a.is_finite() && b.is_finite())
}
/// The smallest box holding both; the side that is present when only one
/// is. A map scene of nothing but sky, or a map without static casters,
/// must not erase the other's extent: the far fit would lose its whole box
/// and with it every distant shadow (the fade-out bug).
fn union_bounds(a: Option<(Vec3, Vec3)>, b: Option<(Vec3, Vec3)>) -> Option<(Vec3, Vec3)> {
    match (a, b) {
        (Some((alo, ahi)), Some((blo, bhi))) => Some((alo.min(blo), ahi.max(bhi))),
        (some, None) | (None, some) => some,
    }
}
/// `BRI_SHADOW_DEBUG` in the environment turns on the shadow-fit
/// diagnostics ([`shadow_debug_beat`]): which extents the far map's box is
/// built from and which one anchors it, how many static chunks the far
/// pass would cull against the fitted box, and what the kept cascade
/// layers do. Purely informational - the fits and draws are unchanged.
fn shadow_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BRI_SHADOW_DEBUG").is_some())
}
/// Counts the frames the diagnostics run on and beats every 180 of them
/// (about three seconds at 60 fps), so a log stays readable.
fn shadow_debug_beat() -> bool {
    static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    FRAMES
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .is_multiple_of(180)
}
pub fn frustum_planes(view_projection: Mat4) -> [glam::Vec4; 6] {
    let (r0, r1, r2, r3) = (
        view_projection.row(0),
        view_projection.row(1),
        view_projection.row(2),
        view_projection.row(3),
    );
    // 0..1 depth: row 2 alone bounds one end and row 3 - row 2 the other,
    // whichever way round depth runs.
    [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2]
}
/// Back-to-front order for translucent draws, each a centre and, for a
/// water surface, the height of its horizontal plane. Torque sorts water
/// blocks as planes (`SceneRenderImage::Plane`), not points: a plane is drawn
/// after everything beyond it and before everything on the camera's side,
/// and stacked planes go farthest first. So an ocean covers the sand layer
/// under it wherever their strips' centres happen to lie.
pub fn translucent_order(eye: Vec3, draws: &[(Vec3, Option<f32>)]) -> Vec<usize> {
    let mut planes: Vec<f32> = draws.iter().filter_map(|d| d.1).collect();
    planes.sort_by(|a, b| (a - eye.y).abs().total_cmp(&(b - eye.y).abs()));
    planes.dedup();
    // Planes between a point and the camera; a plane's rank counts itself.
    let level = |(center, plane): &(Vec3, Option<f32>)| match plane {
        Some(h) => planes.iter().position(|p| p == h).unwrap_or(0) * 2 + 1,
        None => {
            let behind = |p: &f32| (center.y - p) * (eye.y - p) < 0.0;
            match planes.iter().rposition(behind) {
                Some(i) => i * 2 + 2,
                None => 0,
            }
        }
    };
    let mut order: Vec<usize> = (0..draws.len()).collect();
    order.sort_by(|&a, &b| {
        level(&draws[b]).cmp(&level(&draws[a])).then_with(|| {
            draws[b]
                .0
                .distance_squared(eye)
                .total_cmp(&draws[a].0.distance_squared(eye))
        })
    });
    order
}

/// Identifies a set of static chunks by their geometry (buffers, where
/// their indices start and how many), which a rebuilt chunk never keeps.
/// Shadow targets' extras (the sun's targets only): where the casters fall
/// in an occluder layer, the texels a kept layer's changed region may
/// change, and the cascade whose kept brick layer a caster layer starts
/// from.
#[derive(Default)]
struct TargetExtra {
    limit_to_casters: bool,
    scissor: Option<[u32; 4]>,
    blit: Option<usize>,
    /// A whole sun layer (its index) and what it is drawn from: skipped
    /// while the layer still holds exactly that (`ShadowMaps::kept_layers`).
    keep: Option<(usize, u64)>,
    /// The target draws one tile of a shared layer (a far page): its clear,
    /// if any, erases just the tile, never the whole layer, and the other
    /// tiles' content stays. Such a target never counts as a whole-layer
    /// clear for the layer it shares.
    own_tile: bool,
}
/// Where a cascade's casters fall in its clip space: each caster's xy
/// rectangle (min x, min y, max x, max y), widened by a few texels for the
/// receivers' filter, and the map's resolution.
struct Footprints {
    rects: Vec<[f32; 4]>,
    resolution: u32,
}
impl Footprints {
    /// Texels past a caster's edge an occluder must still cover: the
    /// receivers' 4x4 filter footprint and the normal offset.
    const MARGIN_TEXELS: f32 = 4.0;
    /// None when a caster has no bounds (every occluder then draws).
    fn of(matrix: Mat4, casters: ShadowCasters<'_>, resolution: u32) -> Option<Self> {
        let margin = Self::MARGIN_TEXELS * 2.0 / resolution as f32;
        let mut rects = Vec::new();
        let mut add = |min: Vec3, max: Vec3, transform: Mat4| {
            let (lo, hi) = clip_rect(matrix * transform, (min, max));
            // Past the far plane or behind the near one it casts nothing.
            if hi.z < 0.0 || lo.z > 1.0 || hi.x < -1.0 || lo.x > 1.0 || hi.y < -1.0 || lo.y > 1.0 {
                return;
            }
            rects.push([lo.x - margin, lo.y - margin, hi.x + margin, hi.y + margin]);
        };
        for scene in casters.scenes {
            if scene.vertex_count == 0 || scene.index_count == 0 {
                continue;
            }
            let (min, max) = scene.bounds.or(scene.extent)?;
            add(min, max, Mat4::IDENTITY);
        }
        for &(scene, instances) in casters.instances {
            if instances.is_empty() || scene.vertex_count == 0 || scene.index_count == 0 {
                continue;
            }
            let (min, max) = scene.extent?;
            for transform in &instances.transforms {
                // Fading copies stop casting once they turn translucent.
                if transform.tint[3] == 1. {
                    add(min, max, transform.transform);
                }
            }
        }
        Some(Self { rects, resolution })
    }
    /// Whether world `bounds` overlap any caster.
    fn covers(&self, matrix: Mat4, bounds: (Vec3, Vec3)) -> bool {
        let (lo, hi) = clip_rect(matrix, bounds);
        self.rects
            .iter()
            .any(|r| lo.x <= r[2] && hi.x >= r[0] && lo.y <= r[3] && hi.y >= r[1])
    }
    /// The texels holding every caster (x, y, width, height), or None when
    /// no caster falls in the map.
    fn scissor(&self) -> Option<[u32; 4]> {
        let size = self.resolution as f32;
        let mut union: Option<[f32; 4]> = None;
        for r in &self.rects {
            union = Some(union.map_or(*r, |u| {
                [
                    u[0].min(r[0]),
                    u[1].min(r[1]),
                    u[2].max(r[2]),
                    u[3].max(r[3]),
                ]
            }));
        }
        let [x0, y0, x1, y1] = union?.map(|v| v.clamped(-1.0, 1.0));
        // Clip y points up; texel rows go down.
        let left = ((x0 * 0.5 + 0.5) * size).floor() as u32;
        let right = ((x1 * 0.5 + 0.5) * size).ceil() as u32;
        let top = ((0.5 - y1 * 0.5) * size).floor() as u32;
        let bottom = ((0.5 - y0 * 0.5) * size).ceil() as u32;
        (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
    }
}
/// The clip-space box around world box `(min, max)` under `matrix` (an
/// orthographic light: no divide by zero).
pub(crate) fn clip_rect(matrix: Mat4, (min, max): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        );
        let p = matrix.project_point3(corner);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}
pub(crate) fn kept_casters_key<'a>(scenes: impl Iterator<Item = &'a GpuScene>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for scene in scenes {
        (std::ptr::from_ref(scene) as usize).hash(&mut hash);
        scene.vertices.hash(&mut hash);
        (
            scene.first_index,
            scene.base_vertex,
            scene.index_count,
            scene.vertex_count,
        )
            .hash(&mut hash);
        // A dead brick hidden in place (`hide_vertices`) changes it too.
        scene
            .sky_revision
            .load(std::sync::atomic::Ordering::Relaxed)
            .hash(&mut hash);
    }
    hash.finish()
}
/// A new scene's revision counter: unique among every scene's, so a scene
/// uploaded where a dropped one lay never reads as that one.
fn next_unique() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
fn fresh_revision() -> Arc<std::sync::atomic::AtomicU64> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Arc::new(std::sync::atomic::AtomicU64::new(
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32,
    ))
}
/// Everything `casters` would draw into a depth map: each scene's geometry
/// as uploaded (its revision moves with every in-place rewrite, a posed
/// body's included), its batches, and each instance set's revision (its
/// transforms, tints and clip planes). Equal signatures draw equal depth
/// under equal matrices.
/// Geometry, masked textures and visibility all advance the scene revision.
fn scene_identity(scene: &GpuScene, hash: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    scene.unique.hash(hash);
    scene
        .sky_revision
        .load(std::sync::atomic::Ordering::Relaxed)
        .hash(hash);
    (
        scene.first_index,
        scene.base_vertex,
        scene.index_count,
        scene.vertex_count,
    )
        .hash(hash);
}
fn depth_key(scene: &GpuScene, instances: Option<&GpuInstances>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    scene_identity(scene, &mut hash);
    if let Some(instances) = instances {
        instances.depth_revision.hash(&mut hash);
    }
    hash.finish()
}

pub(crate) fn casters_signature(casters: ShadowCasters<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    casters.scenes.len().hash(&mut hash);
    for s in casters.scenes {
        scene_identity(s, &mut hash);
    }
    casters.instances.len().hash(&mut hash);
    for (s, instances) in casters.instances {
        scene_identity(s, &mut hash);
        instances.depth_revision.hash(&mut hash);
    }
    hash.finish()
}
fn matrix_key(matrix: Mat4, hash: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    for f in matrix.to_cols_array() {
        f.to_bits().hash(hash);
    }
}
pub(crate) fn aabb_visible(planes: &[glam::Vec4; 6], (min, max): (Vec3, Vec3)) -> bool {
    planes.iter().all(|plane| {
        let normal = plane.truncate();
        let farthest = Vec3::select(normal.cmpge(Vec3::ZERO), max, min);
        normal.dot(farthest) + plane.w >= 0.
    })
}

/// Diffuse texture filtering, from v20's Trilinear Filtering, Use Sharp
/// Filter and Anisotropy options. Lightmaps and weight maps always use plain
/// bilinear sampling of their base level.
///
/// v20 reads Use Sharp Filter (`gUseGLNearest`, 0x8705e0) only in its two
/// brick draw paths (0x52ceb0, 0x4c7b40), for brick textures that are not
/// smooth-filtered: brickSIDE. Those always magnify nearest; sharp switches
/// their minification from `GL_NEAREST_MIPMAP_LINEAR` to `GL_NEAREST` with
/// anisotropy turned down. The texture manager, which filters interiors,
/// terrain, shapes and skies, never reads it, so map textures stay smooth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureFiltering {
    /// Blend between mip levels instead of snapping to the nearest one.
    pub trilinear: bool,
    /// `useGLNearest`: brickSIDE minifies to the nearest base-level texel.
    pub sharp: bool,
    /// Maximum anisotropic samples: 1, 2, 4, 8 or 16.
    pub anisotropy: u16,
}
impl Default for TextureFiltering {
    fn default() -> Self {
        Self {
            trilinear: true,
            sharp: false,
            anisotropy: 8,
        }
    }
}
impl TextureFiltering {
    /// Diffuse sampler state: repeating and clamped images, then brickSIDE
    /// (which the shader snaps to texel centres for nearest magnification).
    /// Only brickSIDE follows `sharp`, sampling its nearest base-level texel.
    pub fn diffuse_samplers(self) -> [wgpu::SamplerDescriptor<'static>; 3] {
        // Anisotropy requires linear filtering throughout.
        let anisotropic = self.anisotropy > 1 && self.trilinear;
        let filtered = |address_mode| wgpu::SamplerDescriptor {
            address_mode_u: address_mode,
            address_mode_v: address_mode,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: if self.trilinear {
                wgpu::MipmapFilterMode::Linear
            } else {
                wgpu::MipmapFilterMode::Nearest
            },
            anisotropy_clamp: if anisotropic { self.anisotropy } else { 1 },
            ..Default::default()
        };
        let side = if self.sharp {
            wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                lod_max_clamp: 0.0,
                ..Default::default()
            }
        } else {
            filtered(wgpu::AddressMode::ClampToEdge)
        };
        [
            filtered(wgpu::AddressMode::Repeat),
            filtered(wgpu::AddressMode::ClampToEdge),
            side,
        ]
    }
    /// v20 stores anisotropy as a 0..1 slider value.
    pub fn from_v20(trilinear: bool, sharp: bool, anisotropy: f32) -> Self {
        let samples = if anisotropy.is_finite() {
            1.0 + anisotropy.clamped(0.0, 1.0) * 15.0
        } else {
            1.0
        };
        Self {
            trilinear,
            sharp,
            anisotropy: [16, 8, 4, 2]
                .into_iter()
                .find(|n| samples >= f32::from(*n))
                .unwrap_or(1),
        }
    }
}
const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Float32x2,4=>Float32x4,10=>Float32x4];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
    5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4,9=>Float32x4,11=>Float32x4,12=>Float32x4,13=>Float32x4,14=>Float32x2
];
/// Scene vertices plus per-instance model matrix, tint and clip plane.
fn vertex_layouts() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SceneVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRecord>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE_ATTRIBUTES,
        }),
    ]
}
fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}
/// Camera, lights and the four shared samplers: filtered repeat/clamp for
/// diffuse images, plain bilinear repeat/clamp for lightmaps and weights.
#[allow(clippy::too_many_arguments)] // one resource per camera-group binding
fn camera_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: usize,
    camera: &wgpu::Buffer,
    lights: &wgpu::Buffer,
    light_grid: &wgpu::Buffer,
    filtering: TextureFiltering,
    shadows: &crate::shadow::ShadowMaps,
    volume: &VolumeBinding,
    map_lights: &MapLightBinding,
    probe: &crate::environment_probe::ProbeBinding,
    sky: &crate::sky_exposure::SkyExposure,
) -> wgpu::BindGroup {
    let [tiled, clamped, side] = filtering.diffuse_samplers();
    let exact = |address_mode| wgpu::SamplerDescriptor {
        address_mode_u: address_mode,
        address_mode_v: address_mode,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    };
    let samplers = [
        tiled,
        clamped,
        exact(wgpu::AddressMode::Repeat),
        exact(wgpu::AddressMode::ClampToEdge),
    ]
    .map(|d| device.create_sampler(&d));
    let side = device.create_sampler(&side);
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: camera.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: lights.as_entire_binding(),
        },
    ];
    for (i, sampler) in samplers.iter().enumerate() {
        entries.push(wgpu::BindGroupEntry {
            binding: 2 + i as u32,
            resource: wgpu::BindingResource::Sampler(sampler),
        });
    }
    entries.extend([
        wgpu::BindGroupEntry {
            binding: 6,
            resource: wgpu::BindingResource::TextureView(&shadows.array_view),
        },
        wgpu::BindGroupEntry {
            binding: 7,
            resource: wgpu::BindingResource::Sampler(&shadows.comparison),
        },
        wgpu::BindGroupEntry {
            binding: 8,
            resource: shadows.receiver_binding(view),
        },
        wgpu::BindGroupEntry {
            binding: 9,
            resource: wgpu::BindingResource::Sampler(&shadows.point),
        },
        wgpu::BindGroupEntry {
            binding: 10,
            resource: wgpu::BindingResource::TextureView(&volume.view),
        },
        wgpu::BindGroupEntry {
            binding: 11,
            resource: volume.parameters.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 12,
            resource: wgpu::BindingResource::Sampler(&side),
        },
        wgpu::BindGroupEntry {
            binding: 13,
            resource: wgpu::BindingResource::TextureView(&map_lights.visibility),
        },
        wgpu::BindGroupEntry {
            binding: 14,
            resource: map_lights.lights.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 15,
            resource: light_grid.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 16,
            resource: shadows.far_pages.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 21,
            resource: shadows.far_index.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 17,
            resource: wgpu::BindingResource::Sampler(&probe.sampler),
        },
        wgpu::BindGroupEntry {
            binding: 18,
            resource: probe.uniform.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 19,
            resource: sky.depths.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 20,
            resource: sky.receiver.as_entire_binding(),
        },
    ]);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("camera"),
        layout,
        entries: &entries,
    })
}

/// Scenes and instanced model groups that cast sun shadows.
#[derive(Clone, Copy, Default)]
pub struct ShadowCasters<'a> {
    pub scenes: &'a [&'a GpuScene],
    pub instances: &'a [(&'a GpuScene, &'a GpuInstances)],
}

impl<'a> ShadowCasters<'a> {
    /// Sky, sun and lamps see exactly the same opaque instances. A faded
    /// copy splits the run so it cannot write to any depth layer.
    fn depth_draws(
        self,
        identity: &'a wgpu::Buffer,
    ) -> impl Iterator<Item = (&'a GpuScene, &'a wgpu::Buffer, Range<u32>, bool)> {
        self.scenes
            .iter()
            .map(move |&scene| (scene, identity, 0..1, false))
            .chain(self.instances.iter().flat_map(|&(scene, instances)| {
                instances
                    .opaque
                    .iter()
                    .cloned()
                    .map(move |range| (scene, &instances.buffer, range, instances.clipped()))
            }))
    }
}

/// Where a moving caster changes a shadow this frame
/// ([`SceneRenderer::shadow_reach`]): orthographic boxes as the
/// view-projection matrices that draw into them, and spheres.
#[derive(Clone, Debug, Default)]
pub struct ShadowReach {
    pub boxes: Vec<Mat4>,
    pub spheres: Vec<(Vec3, f32)>,
}

/// Assemble a scene variant with the shared sun-shadow, color and fog code.
pub fn scene_shader_source(variant: &str) -> String {
    let shadows = include_str!("sun_shadows.wgsl");
    let variant = variant.replace("// @sky_ambient", include_str!("sky_ambient.wgsl"));
    crate::color::shader_source(&format!("{shadows}\n{variant}"))
}

pub const MAX_POINT_LIGHTS: usize = 256;
/// The point light uniform's header before the lights: their count, then
/// the grid's placement (`LightGrid::header`).
const LIGHT_HEADER: usize = 48;

/// The light volume texture and its placement: origin and cell size, then
/// dimensions and 1 when enabled (an empty 1x1x1 volume is bound otherwise).
struct VolumeBinding {
    view: wgpu::TextureView,
    parameters: wgpu::Buffer,
}
impl VolumeBinding {
    fn new(
        device: &wgpu::Device,
        volume: Option<(&wgpu::Queue, &crate::light_volume::LightVolume)>,
    ) -> Self {
        let dims = volume.map_or([1; 3], |(_, v)| v.dims);
        let size = wgpu::Extent3d {
            width: dims[0],
            height: dims[1],
            depth_or_array_layers: dims[2],
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light volume"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut parameters = [0f32; 8];
        if let Some((queue, volume)) = volume {
            queue.write_texture(
                texture.as_image_copy(),
                bytemuck::cast_slice(&volume.texels),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(dims[0] * 4),
                    rows_per_image: Some(dims[1]),
                },
                size,
            );
            parameters = [
                volume.origin[0],
                volume.origin[1],
                volume.origin[2],
                volume.cell,
                dims[0] as f32,
                dims[1] as f32,
                dims[2] as f32,
                1.0,
            ];
        }
        Self {
            view: texture.create_view(&Default::default()),
            parameters: device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("light volume placement"),
                contents: bytemuck::cast_slice(&parameters),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
        }
    }
}
/// A map's recovered lights and visibility volume (`crate::map_lighting`):
/// the volume stacks two RGBA blocks along z (sun and light channels 0-2,
/// then channels 3-6), each padded by a copy of its edge layer so filtering
/// never blends one block into the other.
struct MapLightBinding {
    visibility: wgpu::TextureView,
    lights: wgpu::Buffer,
    /// The shaded lights, in uniform order, for picking shadowed lamps.
    lamps: Vec<crate::shadow::LampLight>,
    /// Each shaded light's visibility channel (none for a light the
    /// Dynamic mode shades without one), and the volume on the CPU, to weigh
    /// lamps by what they light around the eye.
    channels: Vec<Option<u8>>,
    volume: Option<crate::map_lighting::VisibilityVolume>,
    /// Per uploaded light (in uniform order: those objects shade first, as
    /// `lamps`, then the rest, which only map surfaces' per-texel shares
    /// read), its index in `MapLighting::lights` and fitted colour, for
    /// run-time tints (`set_map_light_tints`).
    shaded: Vec<(usize, Vec3)>,
    /// Tints of the uploaded lights now (1 as fitted).
    tints: Vec<Vec3>,
}
/// Light cube faces drawn in one frame (the Dynamic mode), so the map's
/// lights gain their cubes over a few frames instead of one long one.
const CUBE_FACES_PER_FRAME: usize = 24;
/// `MapLights` in scene.wgsl: volume origin and cell, dimensions and 1 when
/// bound, the counts of lights objects shade and of all uploaded (with the
/// tint flag between), then each light's position and inner radius, colour
/// and outer radius, and visibility channel (-1 for none) with its tint;
/// each `MapLighting::lights` index's place among them (-1 for none); then
/// the Dynamic mode's light cubes: 1 when a valid runtime cohort exists (kept
/// during geometry refresh), first layer, faces
/// per row and a face's share of a layer; face resolution, world texel per
/// unit of distance and the soft lights' bits (`shadow::soft_cube_mask`);
/// and each light's six face matrices.
/// A map light's cone words for a light that shines all round.
const ALL_ROUND: [f32; 4] = [0.0, 0.0, 0.0, -1.0];
/// A spot light's cone words: full light within `inner` degrees of
/// `direction`, fading to none at `outer`.
pub fn spot_words(direction: Vec3, inner: f32, outer: f32) -> [f32; 4] {
    bri_content::presentation::cone_words(direction, inner, outer)
}
const MAP_LIGHTS_BYTES: usize = MAP_LIGHT_CUBES + 32 + crate::map_lighting::MAX_LIGHTS * 6 * 64;
const MAP_LIGHT_CUBES: usize =
    48 + crate::map_lighting::MAX_LIGHTS * 64 + crate::map_lighting::MAX_LIGHTS * 4;
fn validate_light_parameters(lights: &[crate::map_lighting::MapLight]) -> Result<()> {
    ensure!(
        lights.len() <= crate::map_lighting::MAX_LIGHTS
            && lights.iter().all(|l| l
                .position
                .iter()
                .chain(&l.color)
                .chain([&l.inner, &l.outer])
                .all(|x| x.is_finite())
                && crate::lighting_parameters::valid_geometry(l.position, l.inner, l.outer)),
        "Invalid map light parameters"
    );
    Ok(())
}

impl MapLightBinding {
    /// `every_light`: shade every recovered light (the Dynamic mode, where
    /// light cubes stand in for visibility channels), not only those with a
    /// channel.
    fn new(
        device: &wgpu::Device,
        lighting: Option<(&wgpu::Queue, &crate::map_lighting::MapLighting)>,
        dynamic: Option<(&wgpu::Queue, &[crate::map_lighting::MapLight])>,
    ) -> Self {
        let every_light = dynamic.is_some();
        let visibility = lighting;
        let dims = visibility.map_or([1; 3], |(_, l)| l.visibility.dims);
        let size = wgpu::Extent3d {
            width: dims[0],
            height: dims[1],
            depth_or_array_layers: dims[2] * 2 + 2,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("map light visibility"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut uniform = vec![0u8; MAP_LIGHTS_BYTES];
        let mut shaded = Vec::new();
        let mut lamps = Vec::new();
        let mut channels = Vec::new();
        if let Some((queue, lighting)) = lighting {
            let v = &lighting.visibility;
            if !every_light {
                let layer = (dims[0] * dims[1]) as usize;
                let mut texels =
                    Vec::with_capacity(layer * size.depth_or_array_layers as usize * 4);
                let block = |texels: &mut Vec<u8>, z: u32, half: usize| {
                    for t in &v.texels[z as usize * layer..(z as usize + 1) * layer] {
                        texels.extend_from_slice(&t[half * 4..half * 4 + 4]);
                    }
                };
                for z in 0..dims[2] {
                    block(&mut texels, z, 0);
                }
                block(&mut texels, dims[2] - 1, 0);
                block(&mut texels, 0, 1);
                for z in 0..dims[2] {
                    block(&mut texels, z, 1);
                }
                queue.write_texture(
                    texture.as_image_copy(),
                    &texels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(dims[0] * 4),
                        rows_per_image: Some(dims[1]),
                    },
                    size,
                );
            }
        }
        let source = dynamic.or_else(|| lighting.map(|(q, l)| (q, l.lights.as_slice())));
        if let Some((_, source)) = source {
            let mut words: Vec<f32> = if every_light {
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0]
            } else {
                let v = &lighting.unwrap().1.visibility;
                vec![
                    v.origin[0],
                    v.origin[1],
                    v.origin[2],
                    v.cell,
                    dims[0] as f32,
                    dims[1] as f32,
                    dims[2] as f32,
                    1.0,
                ]
            };
            // Objects shade the lights with a channel (every light in the
            // Dynamic mode); the rest follow, for map surfaces' per-texel
            // shares alone.
            let on_objects = |l: &crate::map_lighting::MapLight| every_light || l.channel.is_some();
            let mut lights: Vec<_> = source
                .iter()
                .enumerate()
                .take(crate::map_lighting::MAX_LIGHTS)
                .collect();
            lights.sort_by_key(|(_, l)| !on_objects(l));
            let count = lights.iter().filter(|(_, l)| on_objects(l)).count();
            words.extend([
                f32::from_bits(count as u32),
                0.0,
                f32::from_bits(lights.len() as u32),
                0.0,
            ]);
            for &(index, l) in &lights {
                shaded.push((index, Vec3::from(l.color)));
                if on_objects(l) {
                    lamps.push(crate::shadow::LampLight {
                        position: Vec3::from(l.position),
                        color: Vec3::from(l.color),
                        outer: l.outer,
                    });
                    channels.push(if every_light { None } else { l.channel });
                }
                words.extend([l.position[0], l.position[1], l.position[2], l.inner]);
                words.extend([l.color[0], l.color[1], l.color[2], l.outer]);
                let channel = if every_light { None } else { l.channel };
                words.extend([channel.map_or(-1.0, f32::from), 1.0, 1.0, 1.0]);
                words.extend(ALL_ROUND);
            }
            // Each `MapLighting::lights` index's place in the uniform.
            let mut slots = [-1.0f32; crate::map_lighting::MAX_LIGHTS];
            for (slot, &(index, _)) in lights.iter().enumerate() {
                slots[index] = slot as f32;
            }
            for _ in lights.len()..crate::map_lighting::MAX_LIGHTS {
                words.extend([0.0; 12]);
                words.extend(ALL_ROUND);
            }
            words.extend(slots);
            let bytes: &[u8] = bytemuck::cast_slice(&words);
            uniform[..bytes.len()].copy_from_slice(bytes);
        }
        Self {
            visibility: texture.create_view(&Default::default()),
            lights: device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("map lights"),
                contents: &uniform,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
            lamps,
            channels,
            volume: visibility.map(|(_, l)| l.visibility.clone()),
            tints: vec![Vec3::ONE; shaded.len()],
            shaded,
        }
    }
    /// Cones of the shaded lights: `spot(i)` for light `i` of the lights
    /// set ([`spot_words`]); `None` lights all round.
    fn set_spots(&self, queue: &wgpu::Queue, spot: impl Fn(usize) -> Option<[f32; 4]>) {
        for (slot, &(index, _)) in self.shaded.iter().enumerate() {
            let words = spot(index).unwrap_or(ALL_ROUND);
            queue.write_buffer(
                &self.lights,
                (48 + slot * 64 + 48) as u64,
                bytemuck::cast_slice(&words),
            );
        }
    }
    /// Tints the shaded lights: `tint(i)` for light `i` of
    /// `MapLighting::lights` (1 as fitted, 0 off). Lamps then pick their
    /// shadow slots by the light they give now.
    fn set_tints(&mut self, queue: &wgpu::Queue, tint: impl Fn(usize) -> Vec3) {
        let tints: Vec<Vec3> = self
            .shaded
            .iter()
            .map(|&(index, _)| tint(index).max(Vec3::ZERO))
            .collect();
        if tints == self.tints {
            return;
        }
        for (slot, (&(_, color), t)) in self.shaded.iter().zip(&tints).enumerate() {
            if let Some(lamp) = self.lamps.get_mut(slot) {
                lamp.color = color * *t;
            }
            // Each light is 64 bytes after the 48-byte header; its tint is
            // words 9 to 11.
            let offset = 48 + slot * 64 + 36;
            queue.write_buffer(
                &self.lights,
                offset as u64,
                bytemuck::cast_slice(&t.to_array()),
            );
        }
        let any = u32::from(tints.iter().any(|t| *t != Vec3::ONE));
        queue.write_buffer(&self.lights, 36, bytemuck::bytes_of(&any));
        self.tints = tints;
    }
    /// Tells the shader whether the lights have a valid runtime cube cohort
    /// (`ready`), retained while the same projectors refresh changed geometry,
    /// where their faces lie in the shadow map array and
    /// the face matrices drawn this frame (`drawn`: light, face, matrix).
    fn set_cubes(
        &self,
        queue: &wgpu::Queue,
        settings: Option<crate::shadow::ShadowSettings>,
        ready: bool,
        drawn: &[(usize, usize, Mat4)],
        soft: u32,
    ) {
        let mut header = [0.0f32; 8];
        if let Some(s) = settings.filter(|s| s.light_cubes) {
            let size = s.cube_resolution();
            let (first, _) = s.cube_tile(0);
            let half = 1.0 + 2.0 * crate::shadow::LAMP_MARGIN_TEXELS / size as f32;
            header = [
                f32::from(u8::from(ready)),
                first as f32,
                (s.resolution / size) as f32,
                size as f32 / s.resolution as f32,
                size as f32,
                2.0 * half / size as f32,
                f32::from_bits(soft),
                0.0,
            ];
        }
        queue.write_buffer(
            &self.lights,
            MAP_LIGHT_CUBES as u64,
            bytemuck::cast_slice(&header),
        );
        for &(light, face, matrix) in drawn {
            let offset = MAP_LIGHT_CUBES + 32 + (light * 6 + face) * 64;
            queue.write_buffer(
                &self.lights,
                offset as u64,
                bytemuck::cast_slice(&matrix.to_cols_array()),
            );
        }
    }
    /// Per shaded light, the share of the cells around `eye` (a 3x3x3 block)
    /// its light reaches past the map's walls; 1 outside the volume.
    fn seen_near(&self, eye: Vec3) -> Vec<f32> {
        let Some(v) = &self.volume else {
            return vec![1.0; self.lamps.len()];
        };
        let dims = glam::IVec3::from(v.dims.map(|d| d as i32));
        let at = ((eye - Vec3::from(v.origin)) / v.cell).floor().as_ivec3();
        let mut reached = vec![0u32; self.lamps.len()];
        let mut cells = 0u32;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let c = at + glam::IVec3::new(dx, dy, dz);
                    if c.cmplt(glam::IVec3::ZERO).any() || c.cmpge(dims).any() {
                        continue;
                    }
                    let texel = v.texels[(c.x + dims.x * (c.y + dims.y * c.z)) as usize];
                    cells += 1;
                    for (count, channel) in reached.iter_mut().zip(&self.channels) {
                        *count += u32::from(channel.is_none_or(|c| texel[c as usize + 1] > 127));
                    }
                }
            }
        }
        if cells == 0 {
            return vec![1.0; self.lamps.len()];
        }
        reached.iter().map(|&n| n as f32 / cells as f32).collect()
    }
}
/// The colour `w` of a map lamp that only lit moving bodies take (`actor_light`); the map's surfaces have its light already.
pub const ACTOR_LAMP: f32 = 3.0;
/// Native unshadowed point illumination. Radius and RGB come from the effect clock.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PointLight {
    pub position_radius: [f32; 4],
    /// RGB, then the falloff curve: 0 the smooth native one (squared linear), 1 a map light's linear one, 2 the cubic
    /// `2 (1 - 3 t^2 + 2 t^3)` of `t` = distance over radius (on objects it replaces v20's `1 / (1 + 0.1 d^2)`); 3 a map lamp only
    /// lit moving bodies take (`ACTOR_LAMP`): surfaces and bricks already have it from the map's own lighting.
    pub color: [f32; 4],
    /// A cone: the unit direction scaled by `1 / (cos inner - cos outer)`
    /// and `cos outer` times that scale ([`spot_words`] without its all-round
    /// sentinel); all zero shines all round.
    pub cone: [f32; 4],
}

/// Scenes a renderer has uploaded since it was made: what a frame's work
/// probes compare from frame to frame, since a full upload (textures,
/// mipmaps and bind groups) is the costly kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct UploadCounts {
    /// Whole scenes ([`SceneRenderer::upload`]) and the textures they made.
    pub scenes: u64,
    pub textures: u64,
    /// Geometry sharing another scene's materials and textures
    /// ([`SceneRenderer::upload_geometry_shared`]).
    pub shared_geometry: u64,
    /// Geometry on the brick palette's materials (chunks, palette models).
    pub palette_geometry: u64,
}

/// What the last frame's world and shadow passes recorded. Counts, unlike
/// times, do not change with the load on the machine, so they make stable
/// regression checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct RenderStats {
    /// Indexed draws in the world pass.
    pub draws: u32,
    /// Pipeline, bind group and buffer binds in the world pass.
    pub binds: u32,
    /// Bounded scenes (chunks) drawn and skipped outside the view.
    pub scenes_drawn: u32,
    pub scenes_culled: u32,
    /// Batches skipped because their map zone is out of sight.
    pub zone_batches_culled: u32,
    /// Per-view blended/faded instances rejected before sorting/submission.
    pub blended_draws_culled: u32,
    pub instance_triangles_culled: u64,
    /// Indexed draws and binds across every shadow cascade.
    pub shadow_draws: u32,
    pub shadow_binds: u32,
    /// Triangles submitted to the sun's cascades (casters, occluders and
    /// the map layer) and to lamp faces.
    pub shadow_triangles: u64,
    pub lamp_triangles: u64,
    /// Sun cascades copied from their kept brick layer, and kept layers
    /// drawn (whole or a changed region) this frame.
    pub kept_cascades: u32,
    pub kept_redraws: u32,
    /// Shadow layers and lamp tile sets left as the last frame drew them,
    /// since nothing they are drawn from changed.
    pub shadow_layers_kept: u32,
    /// Triangles submitted by the world pass.
    pub triangles: u64,
    /// World-pass batches of blended geometry, sorted back to front.
    pub translucent_draws: u32,
    /// Chunk batches drawn through indirect multi-draws (counted in `draws`
    /// once per multi-draw), in the world and shadow passes.
    pub batched: u32,
    pub shadow_batched: u32,
    /// World passes drawn from mirrors' reflected views, and what they drew.
    pub reflection_passes: u32,
    pub reflection_draws: u32,
    pub reflection_scenes: u32,
    pub reflection_triangles: u64,
    /// Point lights uploaded, and the most listed in one cell of their grid
    /// (the most any pixel adds up).
    pub point_lights: u32,
    pub lights_per_cell: u32,
    /// Draws of the world pass by material kind, indexed by `MaterialKind as usize`
    /// (Surface 0, Terrain 1, VertexLit 2, BrickOverlay 3, Sky 4, Cloud 5, Water 6,
    /// UnlitOverlay 7, Unlit 8, BrickSurfaces 9, Metal 10, Physical 11, ...), so a frame
    /// that draws the same count but looks different can be told apart.
    pub kind_draws: [u32; KIND_SLOTS],
}
/// Room for every [`MaterialKind`] in [`RenderStats::kind_draws`].
pub const KIND_SLOTS: usize = 24;

/// The pass state last bound, so repeated binds are skipped.
#[derive(Default)]
struct Bound<'a> {
    pipeline: Option<&'a wgpu::RenderPipeline>,
    material: Option<&'a wgpu::BindGroup>,
    vertices: Option<&'a wgpu::Buffer>,
    instances: Option<&'a wgpu::Buffer>,
    indices: Option<&'a wgpu::Buffer>,
    binds: u32,
}
impl<'a> Bound<'a> {
    fn pipeline(&mut self, pass: &mut wgpu::RenderPass<'_>, pipeline: &'a wgpu::RenderPipeline) {
        if self.pipeline != Some(pipeline) {
            pass.set_pipeline(pipeline);
            self.pipeline = Some(pipeline);
            self.binds += 1;
        }
    }
    fn material(&mut self, pass: &mut wgpu::RenderPass<'_>, group: &'a wgpu::BindGroup) {
        if self.material != Some(group) {
            pass.set_bind_group(1, group, &[]);
            self.material = Some(group);
            self.binds += 1;
        }
    }
    fn geometry(
        &mut self,
        pass: &mut wgpu::RenderPass<'_>,
        vertices: &'a wgpu::Buffer,
        instances: &'a wgpu::Buffer,
        indices: &'a wgpu::Buffer,
    ) {
        if self.vertices != Some(vertices) {
            pass.set_vertex_buffer(0, vertices.slice(..));
            self.vertices = Some(vertices);
            self.binds += 1;
        }
        if self.instances != Some(instances) {
            pass.set_vertex_buffer(1, instances.slice(..));
            self.instances = Some(instances);
            self.binds += 1;
        }
        if self.indices != Some(indices) {
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            self.indices = Some(indices);
            self.binds += 1;
        }
    }
}

/// One camera the world is drawn from: the player's view (0), or a
/// mirror's reflected view.
struct View {
    sky: crate::sky_exposure::SkyExposure,
    sky_on: bool,
    camera: wgpu::Buffer,
    group: wgpu::BindGroup,
    eye: Vec3,
    /// Selected once per view. None draws with the base shader.
    lighting_slot: Option<usize>,
    frustum: Option<[glam::Vec4; 6]>,
    /// The map zones this view can see into; a batch in any other zone is
    /// skipped. None draws every zone.
    zones: Option<bri_content::zones::VisibleZones>,
}

/// Where and how one world pass records (`SceneRenderer::render_world`).
pub struct WorldPass<'a> {
    /// 0 is the player's view; 1 and up are views `update_view` set.
    pub view: usize,
    pub color: &'a wgpu::TextureView,
    /// Where multisampled colour resolves, when `color` is multisampled
    /// and nothing later resolves it.
    pub resolve: Option<&'a wgpu::TextureView>,
    pub depth: &'a wgpu::TextureView,
    /// x, y, width, height in pixels; the whole attachment when None.
    pub viewport: Option<[f32; 4]>,
    /// Clear starts a frame; None loads what earlier passes drew.
    pub clear: Option<wgpu::Color>,
    /// Records after opaque geometry and before blended geometry, with its
    /// own pipeline and bind groups: surfaces such as mirrors that hide
    /// what lies behind them but show through glass in front. In a split
    /// pass this records after `between`, preserving secondary-view images
    /// from effects based on the main camera's depth.
    pub after_opaque: Option<&'a dyn Fn(&mut wgpu::RenderPass<'_>)>,
    /// Records last, over everything the pass drew, with its own pipelines
    /// and bind groups: sprites, plants and weather seen from this view.
    pub after_all: Option<&'a dyn Fn(&mut wgpu::RenderPass<'_>)>,
}

/// Blend variants a pipeline is built for: opaque, alpha, additive,
/// multiply, then one per [`FrameBlend`] (see `world_pipelines`).
const BLEND_VARIANTS: usize = 10;
/// Families of surface the fragment shader is specialised for (`SURFACE_GROUP` in the shaders): ordinary, water, metal, physical,
/// plasma and the unlit frame blends. Each pipeline compiles only its own family; the whole shader costs several times as much.
const SURFACE_GROUPS: usize = 6;
/// Slots for a group's background, blend and sidedness variants.
const GROUP_SLOTS: usize = 2 * BLEND_VARIANTS * 2;

/// The world's pipelines for one shader: a slot for each background, blend and sidedness that is built the first time something
/// needs it. Most scenes use a few of the forty combinations, and each one costs seconds to compile.
struct WorldPipelines {
    device: wgpu::Device,
    color_format: wgpu::TextureFormat,
    samples: u32,
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    constants: Vec<(&'static str, f64)>,
    slots: Vec<std::sync::OnceLock<wgpu::RenderPipeline>>,
    /// Slots a worker has been asked to build (or has).
    requested: Vec<std::sync::atomic::AtomicBool>,
    /// Workers still compiling.
    outstanding: std::sync::atomic::AtomicUsize,
}

impl WorldPipelines {
    fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        samples: u32,
        layout: wgpu::PipelineLayout,
        shader: wgpu::ShaderModule,
        modern: bool,
        lighting_mode: Option<i32>,
    ) -> Self {
        let mut constants = crate::color::output_constants(color_format).to_vec();
        if modern {
            constants.push(("MODERN_SKY_SHADING", 1.0));
        }
        // Lighting-mode specialization: each pipeline family is compiled for
        // one mode (0 classic, 2 unified, 3 dynamic), so branches on
        // lighting_mode() become compile-time constants and the other modes'
        // code is dropped by DCE, freeing registers. `None` (the pristine
        // shader, which declares no override) keeps the runtime uniform.
        if let Some(mode) = lighting_mode {
            constants.push(("LIGHTING_MODE", mode as f64));
        }
        Self {
            device: device.clone(),
            color_format,
            samples,
            layout,
            shader,
            constants,
            slots: (0..SURFACE_GROUPS * GROUP_SLOTS)
                .map(|_| std::sync::OnceLock::new())
                .collect(),
            requested: (0..SURFACE_GROUPS * GROUP_SLOTS)
                .map(|_| std::sync::atomic::AtomicBool::new(false))
                .collect(),
            outstanding: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The slot for a surface `group` drawn with `blend`; the unlit frame blends (3 and up) are one family whatever the material.
    fn index(group: usize, background: bool, blend: usize, double_sided: bool) -> usize {
        let group = if blend >= 3 { 5 } else { group };
        group * GROUP_SLOTS
            + usize::from(background) * BLEND_VARIANTS * 2
            + blend * 2
            + usize::from(double_sided)
    }

    /// The pipeline in slot `index`, built now if no one has needed it yet.
    fn get(&self, index: usize) -> &wgpu::RenderPipeline {
        self.slots[index].get_or_init(|| {
            let start = std::time::Instant::now();
            let pipeline = self.create(index);
            bri_console::echo(format!(
                "Compiled scene pipeline {index} in {} ms",
                start.elapsed().as_millis()
            ));
            pipeline
        })
    }

    /// Whether slot `index` draws a sky or cloud background.
    fn is_background(index: usize) -> bool {
        index % GROUP_SLOTS / (BLEND_VARIANTS * 2) == 1
    }

    /// The pipeline if it is built; never waits.
    fn ready(&self, index: usize) -> Option<&wgpu::RenderPipeline> {
        self.slots[index].get()
    }

    /// Start building slot `index` on a worker, if nobody has: a draw that needs it is skipped until it is built.
    fn request(self: &Arc<Self>, index: usize) {
        use std::sync::atomic::Ordering;
        if self.slots[index].get().is_some() || self.requested[index].swap(true, Ordering::AcqRel) {
            return;
        }
        self.outstanding.fetch_add(1, Ordering::AcqRel);
        let me = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("scene pipeline".into())
            .spawn(move || {
                let start = std::time::Instant::now();
                me.slots[index].get_or_init(|| me.create(index));
                bri_console::echo(format!(
                    "Compiled scene pipeline {index} in {} ms",
                    start.elapsed().as_millis()
                ));
                me.outstanding.fetch_sub(1, Ordering::AcqRel);
            });
        if started.is_err() {
            // No thread to compile on: build it here rather than never.
            self.outstanding.fetch_sub(1, Ordering::AcqRel);
            self.get(index);
        }
    }

    /// Ask for the pipelines these materials draw with (`material_modes`) without waiting.
    fn request_modes(self: &Arc<Self>, modes: &[MaterialMode]) {
        for &(blend, double_sided, background, _, group) in modes {
            self.request(Self::index(group, background, blend, double_sided));
        }
    }

    /// Build the pipelines in `indices` that are not built. One at a time: measured on this machine, compiling them side by side
    /// is no faster with DXC and several times slower with FXC, which serialises them and fights for the cores.
    fn warm_indices(&self, indices: impl IntoIterator<Item = usize>) {
        for index in indices {
            self.get(index);
        }
    }

    /// The pipelines a scene with these materials draws with (`material_modes`).
    fn warm(&self, modes: &[MaterialMode]) {
        self.warm_indices(
            modes
                .iter()
                .map(|&(blend, double_sided, background, _, group)| {
                    Self::index(group, background, blend, double_sided)
                }),
        );
    }

    /// What every renderer needs at once: opaque and alpha, either side.
    fn warm_basics(&self) {
        self.warm_indices([0, 1].into_iter().flat_map(|blend| {
            [false, true].map(|double_sided| Self::index(0, false, blend, double_sided))
        }));
    }

    fn create(&self, index: usize) -> wgpu::RenderPipeline {
        let group = index / GROUP_SLOTS;
        let index = index % GROUP_SLOTS;
        let double_sided = index % 2 == 1;
        let blend = (index / 2) % BLEND_VARIANTS;
        let background = index / (BLEND_VARIANTS * 2) == 1;
        let mut constants = self.constants.clone();
        constants.push(("SURFACE_GROUP", group as f64));
        let device = &self.device;
        use wgpu::BlendFactor::{Dst, One, OneMinusSrc, OneMinusSrcAlpha, Src, SrcAlpha, Zero};
        // (source, destination) colour factors; the alpha channel keeps
        // the target's alpha.
        let factors = match blend {
            0 => None,
            1 => Some((SrcAlpha, OneMinusSrcAlpha)),
            3 => Some((Dst, Zero)),
            4 => Some((Dst, Src)),
            5 => Some((Zero, OneMinusSrc)),
            6 => Some((One, OneMinusSrc)),
            7 => Some((One, OneMinusSrcAlpha)),
            8 => Some((Zero, One)),
            9 => Some((One, One)),
            _ => Some((SrcAlpha, One)),
        };
        let blend_state = factors.map(|(src_factor, dst_factor)| wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor,
                dst_factor,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: if blend == 1 {
                wgpu::BlendState::ALPHA_BLENDING.alpha
            } else {
                wgpu::BlendComponent {
                    src_factor: Zero,
                    dst_factor: One,
                    operation: wgpu::BlendOperation::Add,
                }
            },
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("persistent scene"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &vertex_layouts(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: if double_sided {
                    None
                } else {
                    Some(wgpu::Face::Back)
                },
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(blend == 0 && !background),
                depth_compare: Some(DEPTH_NEARER),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.color_format,
                    blend: blend_state,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// A material's (blend, double sided, background, masked, surface group), which choose its pipeline.
type MaterialMode = (usize, bool, bool, bool, usize);

pub struct SceneRenderer {
    /// Scenes with UV chains, rewritten each frame from the camera's clock.
    dynamic_uv: std::cell::RefCell<Vec<std::sync::Weak<DynamicUv>>>,
    identity_instance: wgpu::Buffer,
    light_buffer: wgpu::Buffer,
    /// The lights' grid: cell table and per-cell lists (`light_grid`).
    light_grid: wgpu::Buffer,
    light_counts: std::cell::Cell<(u32, u32)>,
    uploaded_lights: std::cell::RefCell<crate::light_grid::UploadedLights>,
    /// The largest lit body's radius, which the light grid's reach is widened by ([`Self::set_body_reach`]).
    body_reach: std::cell::Cell<f32>,
    uploads: std::cell::Cell<UploadCounts>,
    volume: VolumeBinding,
    map_lights: MapLightBinding,
    probe: crate::environment_probe::ProbeBinding,
    camera_layout: wgpu::BindGroupLayout,
    views: Vec<View>,
    material_layout: wgpu::BindGroupLayout,
    /// On specialized GPUs this is Classic only. On other GPUs it reads
    /// the camera's mode and can also draw views without sky exposure.
    pipelines: Arc<WorldPipelines>,
    /// Unified and Dynamic lighting. Without specialization both share slot 0.
    /// Each is `Some` once `build_modern_pipelines` has run for its mode.
    modern_pipelines: [Option<Arc<WorldPipelines>>; 2],
    /// Whether lighting-mode specialization is enabled for this GPU.
    /// Only true for vendors where we've measured a benefit (NVIDIA):
    /// their pipelines compile from the specialized WGSL variants, one
    /// family per lighting mode. Other vendors draw the pristine shaders,
    /// which read lighting_mode from the runtime uniform.
    use_specialization: bool,
    /// Every (background, blend, sidedness) a scene uploaded here draws with, so a set made later is warmed for them.
    used_modes: std::cell::RefCell<std::collections::BTreeSet<MaterialMode>>,
    /// Compile what a scene needs on workers and skip its draws until it is built (a game), rather than wait for it (tests, tools).
    background_pipelines: std::cell::Cell<bool>,
    color_format: wgpu::TextureFormat,
    occlusion_mask_pipelines: std::cell::RefCell<Vec<wgpu::RenderPipeline>>,
    filtering: TextureFiltering,
    samples: u32,
    shadows: crate::shadow::ShadowMaps,
    stats: std::cell::Cell<RenderStats>,
    /// Shared buffers for static chunks (`upload_chunk`): opaque batches,
    /// and translucent ones apart.
    pool: crate::pool::GeometryPool,
    translucent_pool: crate::pool::GeometryPool,
    device: wgpu::Device,
    /// The queue from the last `update_camera`, for this frame's indirect
    /// draw arguments, and where in `indirect` the frame has written.
    queue: std::cell::RefCell<Option<wgpu::Queue>>,
    indirect: std::cell::RefCell<(Option<wgpu::Buffer>, u64)>,
    /// GPU time per pass while timing is on (`time_passes`).
    timer: std::cell::RefCell<Option<crate::timing::GpuTimer>>,
    /// Each sun cascade's kept brick layer, while bricks cast sun shadows
    /// (`crate::kept_shadows`).
    kept: std::cell::RefCell<Option<crate::kept_shadows::KeptShadows>>,
    /// Directions of a skylight field drawn a frame while a new one is
    /// staged (`crate::sky_exposure`): one, unless `sky_exposure_budget`
    /// raises it.
    sky_budget: std::cell::Cell<usize>,
    /// Whether bricks keep their sun shadow depth (on unless
    /// `BRI_KEPT_SHADOWS=0`, for comparing frame times).
    keep_brick_shadows: std::cell::Cell<bool>,
    keep_from: std::cell::Cell<u64>,
}

impl SceneRenderer {
    /// Match the game's shader selection in offscreen captures. Per-mode
    /// constants help NVIDIA, but regressed Intel heavily. Other adapters
    /// keep the uniform path (see the 2026-12-08 specialization measurements).
    pub fn prefer_lighting_specialization(device: &wgpu::Device) -> bool {
        device.adapter_info().vendor == 0x10DE
    }

    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        Self::with_samples(device, color_format, 1)
    }
    /// Pipelines for `samples`-per-pixel color and depth attachments (see
    /// `create_depth_samples`); the caller resolves the color attachment.
    pub fn with_samples(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        samples: u32,
    ) -> Self {
        Self::with_settings(device, color_format, samples, None, false)
    }
    /// As `with_samples`, with cascaded sun shadows (None disables them).
    /// `use_specialization` compiles one pipeline family per lighting mode
    /// from the specialized WGSL variants (NVIDIA only, where it is measured
    /// faster); `false` draws the pristine shaders, which read the mode from
    /// the runtime uniform. Call `render_shadows` before the world pass each
    /// frame.
    pub fn with_settings(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        samples: u32,
        shadows: Option<crate::shadow::ShadowSettings>,
        use_specialization: bool,
    ) -> Self {
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene camera"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                sampler_entry(2),
                sampler_entry(3),
                sampler_entry(4),
                sampler_entry(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 11,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                sampler_entry(12),
                wgpu::BindGroupLayoutEntry {
                    binding: 13,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 14,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 15,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 16,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                sampler_entry(17),
                wgpu::BindGroupLayoutEntry {
                    binding: 19,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 20,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 18,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 21,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mut entries = vec![];
        for binding in 0..13 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 15,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene material"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&camera_layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("world-space scene"),
            source: wgpu::ShaderSource::Wgsl(
                scene_shader_source(if use_specialization {
                    include_str!("scene_original_specialized.wgsl")
                } else {
                    include_str!("scene_original.wgsl")
                })
                .into(),
            ),
        });
        let pipelines = Arc::new(WorldPipelines::new(
            device,
            color_format,
            samples,
            layout,
            shader,
            false,
            use_specialization.then_some(0),
        ));
        pipelines.warm_basics();
        let light_buffer = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("native point lights"),
            contents: &vec![
                0u8;
                LIGHT_HEADER + MAX_POINT_LIGHTS * std::mem::size_of::<PointLight>()
            ],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let light_grid = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("point light grid"),
            size: (crate::light_grid::CAPACITY * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let filtering = TextureFiltering::default();
        let shadows =
            crate::shadow::ShadowMaps::new(device, shadows, &material_layout, &vertex_layouts());
        let volume = VolumeBinding::new(device, None);
        let map_lights = MapLightBinding::new(device, None, None);
        let mut renderer = Self {
            dynamic_uv: Default::default(),
            identity_instance: device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("identity scene instance"),
                contents: bytemuck::bytes_of(
                    &SceneTransform::default().record(KEEP_ALL, None, [0.; 2]),
                ),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            light_buffer,
            light_grid,
            light_counts: Default::default(),
            uploaded_lights: Default::default(),
            body_reach: Default::default(),
            uploads: Default::default(),
            volume,
            map_lights,
            probe: crate::environment_probe::ProbeBinding::new(device, color_format),
            camera_layout,
            views: Vec::new(),
            material_layout,
            pipelines,
            modern_pipelines: [None, None],
            use_specialization,
            used_modes: Default::default(),
            background_pipelines: std::cell::Cell::new(false),
            color_format,
            occlusion_mask_pipelines: std::cell::RefCell::new(Vec::new()),
            filtering,
            samples,
            shadows,
            stats: Default::default(),
            timer: Default::default(),
            kept: Default::default(),
            sky_budget: std::cell::Cell::new(1),
            keep_brick_shadows: std::cell::Cell::new(
                std::env::var("BRI_KEPT_SHADOWS").map_or(true, |v| v != "0"),
            ),
            keep_from: std::cell::Cell::new(crate::kept_shadows::KEEP_TRIANGLES),
            pool: Default::default(),
            translucent_pool: Default::default(),
            device: device.clone(),
            queue: Default::default(),
            indirect: Default::default(),
        };
        renderer.set_view_count(device, 1);
        renderer
    }
    fn view_group(
        &self,
        device: &wgpu::Device,
        view: usize,
        camera: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        camera_group(
            device,
            &self.camera_layout,
            view,
            camera,
            &self.light_buffer,
            &self.light_grid,
            self.filtering,
            &self.shadows,
            &self.volume,
            &self.map_lights,
            &self.probe,
            &self.views[view].sky,
        )
    }
    /// At least the player's view plus `count - 1` more (mirrors' reflected
    /// views, the environment probe's faces), each with its own camera;
    /// lights, shadows and samplers are shared. Views are kept once made,
    /// so passes that use higher views do not rebuild them every frame.
    pub fn set_view_count(&mut self, device: &wgpu::Device, count: usize) {
        let count = count.max(1);
        while self.views.len() < count {
            let camera = device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("camera uniform"),
                contents: bytemuck::bytes_of(&Camera::default()),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let sky =
                crate::sky_exposure::SkyExposure::new(device, &self.shadows.caster_layout, false);
            let group = camera_group(
                device,
                &self.camera_layout,
                self.views.len(),
                &camera,
                &self.light_buffer,
                &self.light_grid,
                self.filtering,
                &self.shadows,
                &self.volume,
                &self.map_lights,
                &self.probe,
                &sky,
            );
            self.views.push(View {
                sky,
                sky_on: false,
                camera,
                group,
                eye: Vec3::ZERO,
                lighting_slot: None,
                frustum: None,
                zones: None,
            });
        }
    }
    pub fn view_count(&self) -> usize {
        self.views.len()
    }
    pub(crate) fn probe(&self) -> &crate::environment_probe::ProbeBinding {
        &self.probe
    }
    pub(crate) fn set_probe(
        &self,
        queue: &wgpu::Queue,
        probe: crate::environment_probe::ProbeUniform,
    ) {
        queue.write_buffer(&self.probe.uniform, 0, bytemuck::bytes_of(&probe));
    }
    fn rebuild_view_groups(&mut self, device: &wgpu::Device) {
        for i in 0..self.views.len() {
            self.views[i].group = self.view_group(device, i, &self.views[i].camera);
        }
    }
    /// Draw the scenes `old` uploaded, so a renderer rebuilt on the same
    /// device for other settings (sample count, shadows, colour vision)
    /// needs no upload of the world again. Their material bind groups stay
    /// valid: both renderers' material layouts have one descriptor, which
    /// wgpu treats as one layout. This renderer takes `old`'s chunk pools,
    /// so later chunks share its blocks, and its environment probe map,
    /// which Metal materials sample. Call before uploading anything to
    /// this renderer, whose own probe then goes with `old`.
    pub fn adopt_scenes(&mut self, old: &mut SceneRenderer) -> Result<()> {
        ensure!(
            self.device == old.device && self.color_format == old.color_format,
            "Scenes uploaded for another device or format"
        );
        std::mem::swap(&mut self.pool, &mut old.pool);
        std::mem::swap(&mut self.translucent_pool, &mut old.translucent_pool);
        std::mem::swap(&mut self.probe, &mut old.probe);
        let device = self.device.clone();
        self.rebuild_view_groups(&device);
        Ok(())
    }
    /// Before uploading many chunks at once (a load): room for all of them
    /// in one shared block per pool.
    pub fn reserve_chunks(&self, chunks: &[&SceneData]) -> Result<()> {
        let mut totals = [[0u64; 2]; 2];
        for chunk in chunks {
            for batch in &chunk.batches {
                let clear = matches!(
                    chunk.materials[batch.material].alpha,
                    AlphaMode::Blend
                        | AlphaMode::Additive
                        | AlphaMode::Multiply
                        | AlphaMode::Frame(_)
                );
                let count = u64::from(batch.indices.end - batch.indices.start);
                // Quads: four vertices for six indices.
                totals[usize::from(clear)][0] += count * 2 / 3;
                totals[usize::from(clear)][1] += count;
            }
        }
        self.pool
            .reserve(&self.device, totals[0][0], totals[0][1])?;
        self.translucent_pool
            .reserve(&self.device, totals[1][0], totals[1][1])
    }
    /// Shared chunk geometry: blocks allocated and their bytes.
    pub fn pool_usage(&self) -> (usize, u64) {
        let (a, b) = (self.pool.usage(), self.translucent_pool.usage());
        (a.0 + b.0, a.1 + b.1)
    }
    /// Write indirect draw arguments for this frame; returns the buffer and
    /// the offset they start at, or None before any `update_camera`.
    fn upload_indirect(
        &self,
        args: &[wgpu::util::DrawIndexedIndirectArgs],
    ) -> Option<(wgpu::Buffer, u64)> {
        if args.is_empty() {
            return None;
        }
        let queue = self.queue.borrow().clone()?;
        let bytes: Vec<u8> = args.iter().flat_map(|a| a.as_bytes()).copied().collect();
        let mut indirect = self.indirect.borrow_mut();
        let (buffer, cursor) = &mut *indirect;
        let needed = *cursor + bytes.len() as u64;
        if buffer.as_ref().is_none_or(|b| b.size() < needed) {
            // Passes recorded earlier this frame keep the old buffer alive.
            *buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("indirect draw arguments"),
                size: (bytes.len() as u64 * 2).next_power_of_two().max(1 << 16),
                usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            *cursor = 0;
        }
        let buffer = buffer.clone()?;
        let offset = *cursor;
        queue.write_buffer(&buffer, offset, &bytes);
        *cursor = (offset + bytes.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        Some((buffer, offset))
    }
    /// Counts from the passes recorded since the last `update_camera`.
    pub fn stats(&self) -> RenderStats {
        let (point_lights, lights_per_cell) = self.light_counts.get();
        RenderStats {
            point_lights,
            lights_per_cell,
            ..self.stats.get()
        }
    }
    /// Upload once. Construct another GpuScene for dynamic bricks/characters;
    /// replacing that handle leaves the map buffers and textures untouched.
    /// What this renderer has uploaded since it was made.
    pub fn upload_counts(&self) -> UploadCounts {
        self.uploads.get()
    }
    fn count(&self, add: impl FnOnce(&mut UploadCounts)) {
        let mut counts = self.uploads.get();
        add(&mut counts);
        self.uploads.set(counts);
    }
    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &SceneData,
    ) -> Result<GpuScene> {
        self.upload_with(device, queue, data, None)
    }
    /// As [`Self::upload`], binding images `cache` already holds instead of
    /// making and mipmapping a texture of their own, and keeping the ones
    /// it makes there. The cache knows an image by its label, size and
    /// colour space: the caller promises a label always names the same
    /// pixels (a content pack's texture id). Scenes sharing textures must
    /// not `patch_images`.
    pub fn upload_cached(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &SceneData,
        cache: &mut TextureCache,
    ) -> Result<GpuScene> {
        self.upload_with(device, queue, data, Some(cache))
    }
    fn upload_with(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &SceneData,
        mut cache: Option<&mut TextureCache>,
    ) -> Result<GpuScene> {
        data.validate()?;
        let limits = device.limits();
        ensure!(
            data.vertices.len() as u64 * std::mem::size_of::<SceneVertex>() as u64
                <= limits.max_buffer_size
                && data.indices.len() as u64 * 4 <= limits.max_buffer_size,
            "Scene buffer exceeds device limits"
        );
        let (vertices, indices) = geometry_buffers(device, &data.name, data);
        // Every image is mipmapped; lightmap and weight slots bind only the
        // base level so atlas sheets never blend neighbouring surfaces.
        let mut views = Vec::with_capacity(data.images.len());
        let mut textures = Vec::with_capacity(data.images.len());
        let mut base_views = Vec::with_capacity(data.images.len());
        let mut signatures = Vec::with_capacity(data.images.len());
        // An alpha-tested image keeps its cut-out coverage at every mip level;
        // plain averaging thins leaves until distant crowns turn to sparse
        // stripes with only their blended soft edges left.
        let mut cutoffs = vec![None; data.images.len()];
        for material in &data.materials {
            if let AlphaMode::Mask(cutoff) = material.alpha {
                cutoffs[material.images[0]].get_or_insert(cutoff);
            }
        }
        let mut made = 0;
        for (image, cutoff) in data.images.iter().zip(cutoffs) {
            ensure!(
                image.width <= limits.max_texture_dimension_2d
                    && image.height <= limits.max_texture_dimension_2d,
                "Texture {} exceeds device limits",
                image.label
            );
            let key = TextureKey {
                label: image.label.clone(),
                size: [image.width, image.height],
                srgb: image.srgb,
                cutoff: cutoff.map(f32::to_bits),
            };
            let shared = match cache.as_deref_mut().and_then(|c| c.textures.get(&key)) {
                Some(shared) => shared.clone(),
                None => {
                    made += 1;
                    let shared = image_texture(device, queue, image, cutoff);
                    if let Some(cache) = cache.as_deref_mut() {
                        cache.textures.insert(key, shared.clone());
                    }
                    shared
                }
            };
            views.push(shared.view);
            textures.push(shared.texture);
            base_views.push(shared.base_view);
            signatures.push(shared.signature);
        }
        self.count(|c| {
            c.scenes += 1;
            c.textures += made;
        });
        let mut materials = vec![];
        let mut param_buffers = Vec::new();
        let mut chains = Vec::new();
        for material in &data.materials {
            let mut parameters: [f32; 80] = [0.0; 80];
            parameters[..4].copy_from_slice(&[
                match material.kind {
                    MaterialKind::Surface => 0.0,
                    MaterialKind::Terrain => 1.0,
                    MaterialKind::VertexLit => 2.0,
                    MaterialKind::BrickOverlay => 3.0,
                    MaterialKind::Sky => 4.0,
                    MaterialKind::Cloud => 5.0,
                    MaterialKind::Water => 6.0,
                    MaterialKind::UnlitOverlay => 7.0,
                    MaterialKind::Unlit => 8.0,
                    MaterialKind::BrickSurfaces => 9.0,
                    MaterialKind::Metal => 10.0,
                    MaterialKind::Physical => 11.0,
                    MaterialKind::Plasma => 12.0,
                    MaterialKind::LayerBlend => 13.0,
                    MaterialKind::VertexLight => 14.0,
                    MaterialKind::ActorLit => 15.0,
                },
                match material.alpha {
                    AlphaMode::Mask(c) => c,
                    _ => 0.0,
                },
                if material.clamp_nearest { 1.0 } else { 0.0 },
                // Flags: 1 temp-brick flash, 2 ignore texture alpha, 4 untinted,
                // 8 unlit frame blend (multiply and `Frame`), 16 baked lightmap,
                // 32 masked tint, 64 neutral output 0.5 (Modulate), 128 colour times
                // alpha output (Darken, Screen, Premultiplied; Invisible draws none), 256 lit by the baked lightmap alone, 512 and an alpha picture (FB_Brighten for dynamic lights),
                // 1024 emissive overlay, 2048 headlamp lens, 4096 taillamp lens.
                f32::from(
                    u16::from(material.temp_brick_flash)
                        | u16::from(material.ignore_texture_alpha) << 1
                        | u16::from(material.untinted) << 2
                        | u16::from(matches!(
                            material.alpha,
                            AlphaMode::Multiply | AlphaMode::Frame(_)
                        )) << 3
                        | u16::from(material.baked_lightmap.is_some()) << 4
                        | u16::from(material.tint_mask) << 5
                        | u16::from(material.alpha == AlphaMode::Frame(FrameBlend::Modulate)) << 6
                        | u16::from(matches!(
                            material.alpha,
                            AlphaMode::Frame(
                                FrameBlend::Darken
                                    | FrameBlend::Screen
                                    | FrameBlend::Premultiplied
                                    | FrameBlend::Invisible
                                    | FrameBlend::TrueAdditive
                            )
                        )) << 7
                        | u16::from(material.baked_exact) << 8
                        | u16::from(material.baked_exact && material.alpha == AlphaMode::Blend)
                            << 9
                        | u16::from(material.emissive_overlay) << 10
                        | u16::from(material.headlamp_lens) << 11
                        | u16::from(material.taillamp_lens) << 12,
                ),
            ]);
            if let Some(groups) = material.parameters {
                for (i, group) in groups.iter().enumerate() {
                    parameters[(i + 1) * 4..(i + 2) * 4].copy_from_slice(group);
                }
            }
            if let Some(uv) = material.uv_motion.filter(|_| material.uv_chain.is_empty()) {
                ensure!(uv.valid(), "Invalid UV motion on {}", material.name);
                parameters[20..24].copy_from_slice(&[
                    1.,
                    uv.scale[0],
                    uv.scale[1],
                    uv.rotation_degrees.to_radians(),
                ]);
                parameters[24..28].copy_from_slice(&[
                    uv.offset[0],
                    uv.offset[1],
                    uv.scroll[0],
                    uv.scroll[1],
                ]);
                parameters[28..32].copy_from_slice(&[
                    uv.center[0],
                    uv.center[1],
                    uv.rotation_rate_degrees.to_radians(),
                    0.,
                ]);
                for (axis, wave) in uv.waves.iter().enumerate() {
                    parameters[32 + axis * 4..36 + axis * 4].copy_from_slice(&[
                        wave.kind as u32 as f32,
                        wave.rate,
                        wave.phase,
                        wave.amplitude,
                    ]);
                }
            }
            let chained = !material.uv_chain.is_empty();
            if chained {
                ensure!(
                    material.uv_chain.iter().all(|m| m.valid()),
                    "Invalid UV motion chain on {}",
                    material.name
                );
                // material[5].x = 2 selects the map in floats 21 to 26, written every frame.
                parameters[20] = 2.;
                let map = bri_content::uv_affine::chain_affine(&material.uv_chain, 0.).to_array();
                parameters[21..27].copy_from_slice(&map);
            }
            if let Some(r) = material
                .uv_motion
                .and_then(|uv| uv.rotator)
                .filter(|_| !chained)
            {
                // material[16..20]: flag and base angles, constant rates, swing amplitudes
                // and swing rates and phases, in radians and cycles.
                let rad = |v: [f32; 3]| v.map(f32::to_radians);
                let (base, rate, amplitude) = (
                    rad(r.base_degrees),
                    rad(r.rate_degrees),
                    rad(r.wave_amplitude_degrees),
                );
                parameters[64..68].copy_from_slice(&[1., base[0], base[1], base[2]]);
                parameters[68..72].copy_from_slice(&[0., rate[0], rate[1], rate[2]]);
                parameters[72..76].copy_from_slice(&[0., amplitude[0], amplitude[1], amplitude[2]]);
                parameters[76..80].copy_from_slice(&[
                    r.wave_rate[0],
                    r.wave_rate[1],
                    r.wave_rate[2],
                    0.,
                ]);
                // The three phases ride in the unused w of the first three groups.
                parameters[68] = r.wave_phase[0];
                parameters[72] = r.wave_phase[1];
                parameters[79] = r.wave_phase[2];
            }
            if let Some(layers) = material.layer_transforms {
                for (i, m) in layers.iter().enumerate() {
                    parameters[40 + i * 4..44 + i * 4].copy_from_slice(&[m[0], m[1], m[2], m[3]]);
                    parameters[56 + i * 2..58 + i * 2].copy_from_slice(&[m[4], m[5]]);
                }
            }
            if let Some(strength) = material.baked_lightmap {
                // material[7].w, which no uv motion reads.
                parameters[31] = strength;
            }
            let buffer = device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&material.name),
                contents: bytemuck::cast_slice(&parameters),
                // COPY_SRC serves the offscreen lens diagnostics' readback.
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
            });
            let mut entries: Vec<_> = material
                .images
                .iter()
                .enumerate()
                .map(|(i, image)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: wgpu::BindingResource::TextureView(
                        if matches!(material.kind, MaterialKind::Metal | MaterialKind::Physical)
                            && i == 2
                        {
                            // Metal reflects the environment probe's map.
                            &self.probe.map
                        } else if (8..=10).contains(&i) {
                            &base_views[*image]
                        } else {
                            &views[*image]
                        },
                    ),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 15,
                resource: buffer.as_entire_binding(),
            });
            if chained {
                chains.push((buffer.clone(), material.uv_chain.clone()));
            }
            materials.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&material.name),
                layout: &self.material_layout,
                entries: &entries,
            }));
            param_buffers.push(buffer.clone());
        }
        let dynamic_uv = (!chains.is_empty()).then(|| {
            let set = Arc::new(DynamicUv { entries: chains });
            self.dynamic_uv.borrow_mut().push(Arc::downgrade(&set));
            set
        });
        let sky_revision = fresh_revision();
        let instance_bounds_revision = sky_revision.load(std::sync::atomic::Ordering::Relaxed);
        let modes = self.noted_modes(&data.materials);
        let batch_shadows =
            batch_shadow_extents(&data.vertices, &data.indices, &data.batches, &modes);
        Ok(GpuScene {
            dynamic_uv,
            sky_revision,
            unique: next_unique(),
            material_descriptors: data.materials.clone(),
            image_signatures: signatures,
            textures: Arc::new(textures),
            vertices,
            indices,
            materials,
            param_buffers,
            batches: data.batches.clone(),
            material_modes: modes,
            emissive: emissive_geometry(&data.materials, &data.vertices),
            bounds: None,
            extent: vertex_extent(&data.vertices),
            shadow_extent: union_shadow_extents(&batch_shadows),
            batch_shadow_extents: batch_shadows,
            instance_cullable: data.vertices.iter().all(|v| v.fx == [0.; 4]),
            instance_bounds_revision,
            slot: None,
            base_vertex: 0,
            first_index: 0,
            translucent: None,
            vertex_runs: Vec::new(),
            vertex_count: data.vertices.len(),
            index_count: data.indices.len(),
            image_count: data.images.len(),
        })
    }
    /// Upload one static world chunk whose batches index `palette`'s materials.
    /// Only geometry is created; textures and bind groups stay shared, and the
    /// chunk's bounds let the renderer skip it outside the view frustum.
    pub fn upload_chunk(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &SceneData,
        palette: &GpuScene,
    ) -> Result<GpuScene> {
        self.upload_palette_geometry(device, Some(queue), data, palette)
    }
    /// A chunk goes into the shared pool (`queue` given) or buffers of its own.
    fn upload_palette_geometry(
        &self,
        device: &wgpu::Device,
        queue: Option<&wgpu::Queue>,
        data: &SceneData,
        palette: &GpuScene,
    ) -> Result<GpuScene> {
        data.validate_geometry()?;
        self.count(|c| c.palette_geometry += 1);
        ensure!(
            data.materials == palette.material_descriptors,
            "Chunk geometry was built against a different material palette"
        );
        ensure!(
            data.vertices.len() as u64 * std::mem::size_of::<SceneVertex>() as u64
                <= device.limits().max_buffer_size
                && data.indices.len() as u64 * 4 <= device.limits().max_buffer_size,
            "Chunk buffer exceeds device limits"
        );
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for vertex in &data.vertices {
            min = min.min(Vec3::from(vertex.position));
            max = max.max(Vec3::from(vertex.position));
        }
        // Brick shape FX displace vertices in the shader by up to 0.1 units.
        let margin = Vec3::splat(0.2);
        let bounds = (!data.vertices.is_empty()).then_some((min - margin, max + margin));
        let Some(queue) = queue.filter(|_| !data.vertices.is_empty() && !data.indices.is_empty())
        else {
            let (vertices, indices) = geometry_buffers(device, &data.name, data);
            return Ok(self.palette_scene(
                palette,
                (vertices, indices, None),
                (
                    data.batches.clone(),
                    batch_shadow_extents(
                        &data.vertices,
                        &data.indices,
                        &data.batches,
                        &palette.material_modes,
                    ),
                ),
                bounds,
                (data.vertices.len(), data.indices.len()),
                emissive_geometry(&palette.material_descriptors, &data.vertices),
            ));
        };
        // Translucent batches live in a pool of their own: sorted back to
        // front across chunks, they draw in long runs only when they share
        // one buffer.
        let blended = |b: &MeshBatch| palette.material_modes[b.material].0 != 0;
        let [opaque, clear] = split_batches(data, blended);
        let mut parts = Vec::with_capacity(2);
        for (part, pool) in [(opaque, &self.pool), (clear, &self.translucent_pool)] {
            if part.1.is_empty() {
                continue;
            }
            let slot = pool.store(device, queue, &part.0, &part.1)?;
            let batch_shadows =
                batch_shadow_extents(&part.0, &part.1, &part.2, &palette.material_modes);
            let mut scene = self.palette_scene(
                palette,
                (
                    slot.block.vertices.clone(),
                    slot.block.indices.clone(),
                    Some(Arc::new(slot)),
                ),
                (part.2, batch_shadows),
                bounds,
                (part.0.len(), part.1.len()),
                emissive_geometry(&palette.material_descriptors, &part.0),
            );
            scene.vertex_runs = part.3;
            parts.push(scene);
        }
        let mut scene = parts.remove(0);
        scene.translucent = parts.pop().map(Box::new);
        Ok(scene)
    }
    /// A chunk scene on `palette`'s materials over the given buffers.
    fn palette_scene(
        &self,
        palette: &GpuScene,
        (vertices, indices, slot): (wgpu::Buffer, wgpu::Buffer, Option<Arc<crate::pool::Slot>>),
        (batches, batch_shadows): (Vec<MeshBatch>, Vec<Option<(Vec3, Vec3)>>),
        bounds: Option<(Vec3, Vec3)>,
        (vertex_count, index_count): (usize, usize),
        emissive: bool,
    ) -> GpuScene {
        let sky_revision = fresh_revision();
        let instance_bounds_revision = sky_revision.load(std::sync::atomic::Ordering::Relaxed);
        GpuScene {
            dynamic_uv: None,
            emissive,
            sky_revision,
            unique: next_unique(),
            vertices,
            indices,
            base_vertex: slot.as_ref().map_or(0, |s| s.vertices.start as i32),
            first_index: slot.as_ref().map_or(0, |s| s.indices.start),
            slot,
            translucent: None,
            vertex_runs: Vec::new(),
            materials: palette.materials.clone(),
            param_buffers: palette.param_buffers.clone(),
            material_modes: palette.material_modes.clone(),
            material_descriptors: palette.material_descriptors.clone(),
            image_signatures: palette.image_signatures.clone(),
            textures: palette.textures.clone(),
            batches,
            bounds,
            extent: bounds,
            shadow_extent: union_shadow_extents(&batch_shadows),
            batch_shadow_extents: batch_shadows,
            instance_cullable: false,
            instance_bounds_revision,
            vertex_count,
            index_count,
            image_count: palette.image_count,
        }
    }
    /// Upload one instanced model whose batches index `palette`'s materials:
    /// geometry only, like a chunk, but never culled by its model-space
    /// bounds, since its instances may be anywhere.
    pub fn upload_palette_model(
        &self,
        device: &wgpu::Device,
        data: &SceneData,
        palette: &GpuScene,
    ) -> Result<GpuScene> {
        let mut scene = self.upload_palette_geometry(device, None, data, palette)?;
        scene.bounds = None;
        Ok(scene)
    }
    /// Upload changed animation geometry while sharing the original material
    /// bind groups and textures. A foreign/recolored binding table is rejected.
    pub fn upload_geometry_shared(
        &self,
        device: &wgpu::Device,
        data: &SceneData,
        base: &GpuScene,
    ) -> Result<GpuScene> {
        data.validate()?;
        self.count(|c| c.shared_geometry += 1);
        ensure!(
            data.materials == base.material_descriptors
                && image_signatures(data) == base.image_signatures,
            "Shared geometry changed immutable material/image bindings"
        );
        ensure!(
            data.vertices.len() as u64 * std::mem::size_of::<SceneVertex>() as u64
                <= device.limits().max_buffer_size
                && data.indices.len() as u64 * 4 <= device.limits().max_buffer_size,
            "Shared scene buffer exceeds device limits"
        );
        // A pose may hide every object (the spear's `fire` sequence while it
        // is thrown): the placeholder keeps the buffers non-empty, as upload
        // does, because wgpu panics on slicing an empty buffer.
        let (vertices, indices) = geometry_buffers(device, "shared-material posed vertices", data);
        let sky_revision = fresh_revision();
        let instance_bounds_revision = sky_revision.load(std::sync::atomic::Ordering::Relaxed);
        Ok(GpuScene {
            dynamic_uv: None,
            sky_revision,
            unique: next_unique(),
            vertices,
            indices,
            materials: base.materials.clone(),
            param_buffers: base.param_buffers.clone(),
            material_modes: base.material_modes.clone(),
            material_descriptors: base.material_descriptors.clone(),
            image_signatures: base.image_signatures.clone(),
            textures: base.textures.clone(),
            batches: data.batches.clone(),
            emissive: emissive_geometry(&data.materials, &data.vertices),
            bounds: None,
            extent: vertex_extent(&data.vertices),
            shadow_extent: shadow_vertex_extent(
                &data.vertices,
                &data.indices,
                &data.batches,
                &base.material_modes,
            ),
            batch_shadow_extents: batch_shadow_extents(
                &data.vertices,
                &data.indices,
                &data.batches,
                &base.material_modes,
            ),
            instance_cullable: data.vertices.iter().all(|v| v.fx == [0.; 4]),
            instance_bounds_revision,
            slot: None,
            base_vertex: 0,
            first_index: 0,
            translucent: None,
            vertex_runs: Vec::new(),
            vertex_count: data.vertices.len(),
            index_count: data.indices.len(),
            image_count: base.image_count,
        })
    }
    /// A scene's materials as (blend, double sided, background, masked, water), with the pipelines they draw with built now (while the
    /// map loads) and remembered for a lighting set built later.
    fn noted_modes(&self, materials: &[Material]) -> Vec<MaterialMode> {
        let modes: Vec<_> = materials
            .iter()
            .map(|m| {
                (
                    match m.alpha {
                        AlphaMode::Blend => 1,
                        AlphaMode::Additive => 2,
                        AlphaMode::Multiply => 3,
                        AlphaMode::Frame(f) => 4 + f as usize,
                        _ => 0,
                    },
                    m.double_sided,
                    matches!(m.kind, MaterialKind::Sky | MaterialKind::Cloud),
                    matches!(m.alpha, AlphaMode::Mask(_)),
                    match m.kind {
                        MaterialKind::Water => 1,
                        MaterialKind::Metal => 2,
                        MaterialKind::Physical => 3,
                        MaterialKind::Plasma => 4,
                        _ => 0,
                    },
                )
            })
            .collect();
        if self.background_pipelines.get() {
            self.pipelines.request_modes(&modes);
            for modern in self.modern_pipelines.iter().flatten() {
                modern.request_modes(&modes);
            }
        } else {
            self.pipelines.warm(&modes);
            for modern in self.modern_pipelines.iter().flatten() {
                modern.warm(&modes);
            }
        }
        self.used_modes.borrow_mut().extend(modes.iter().copied());
        modes
    }

    /// A game compiles pipelines on workers and skips draws that wait for one; the default waits for them where they are needed.
    pub fn set_background_pipelines(&self, on: bool) {
        self.background_pipelines.set(on);
    }

    /// Start compiling the pipelines these materials draw with, behind a loading screen; poll [`Self::pipelines_pending`].
    pub fn request_materials(&self, materials: &[Material]) {
        self.noted_modes(materials);
    }

    /// Start compiling the pipelines of the surfaces an environment adds to a map after it loads (a picked sky and its
    /// clouds, the ground plane, the sea): a map without a sky of its own would otherwise draw none, a blank sky, until
    /// they compiled once the host's environment arrived.
    pub fn request_environment_pipelines(&self) {
        let surface = |kind, alpha, double_sided| {
            let mut material = Material::surface("environment", 0, 0);
            material.kind = kind;
            material.alpha = alpha;
            material.double_sided = double_sided;
            material
        };
        let materials: Vec<_> = [AlphaMode::Opaque, AlphaMode::Blend]
            .into_iter()
            .flat_map(|alpha| {
                [
                    surface(MaterialKind::Sky, alpha, true),
                    surface(MaterialKind::Cloud, alpha, true),
                    surface(MaterialKind::VertexLit, alpha, true),
                    surface(MaterialKind::UnlitOverlay, alpha, false),
                ]
            })
            .collect();
        self.noted_modes(&materials);
    }

    /// Pipelines still compiling on workers; a draw that needs one is skipped until it is built.
    pub fn pipelines_pending(&self) -> usize {
        use std::sync::atomic::Ordering;
        self.pipelines.outstanding.load(Ordering::Acquire)
            + self
                .modern_pipelines
                .iter()
                .flatten()
                .map(|m| m.outstanding.load(Ordering::Acquire))
                .sum::<usize>()
    }

    fn ready_pipeline(&self, slot: Option<usize>, index: usize) -> Option<&wgpu::RenderPipeline> {
        let set = slot.map_or(&self.pipelines, |slot| {
            self.modern_pipelines[slot]
                .as_ref()
                .expect("prepared lighting slot")
        });
        // The sky has to draw even if its pipeline hasn't finished warming.
        if !self.background_pipelines.get() || WorldPipelines::is_background(index) {
            return Some(set.get(index));
        }
        if let Some(pipeline) = set.ready(index) {
            return Some(pipeline);
        }
        set.request(index);
        // Only the uniform-driven base can interpret another mode's data
        // while the requested material compiles on a worker.
        if slot.is_some() && !self.use_specialization {
            return self.pipelines.ready(index);
        }
        None
    }
    pub fn samples(&self) -> u32 {
        self.samples
    }
    /// Where a moving caster (a body, a vehicle) can change a shadow some
    /// view reads this frame: every view's sun cascades, the casting lamps'
    /// reach and the skylight fields' projectors. Something outside all of
    /// them and outside every view's frustum shows nowhere, so its mesh need
    /// not be built. Call after `update_camera` and the planes'
    /// `fit_view_shadows`. Supply the map geometry used by the shadow passes
    /// so offscreen casters can be kept for the distant map as well.
    pub fn shadow_reach(&self, map: ShadowCasters<'_>) -> ShadowReach {
        let mut reach = ShadowReach::default();
        if self.shadows.settings.is_some() {
            // The far coverage's reach: the square fit of the paged
            // content's extent under the latched sun the pages are drawn
            // with, still wherever the eye is. Bodies inside it stay built:
            // the pages rasterize only static geometry, but the far coverage
            // answers the receivers past the last cascade.
            if let Some(bounds) = world_bounds(map) {
                reach
                    .boxes
                    .push(crate::shadow::far_reach_fit(bounds, self.shadows.far_sun));
            }
            reach.boxes.extend(
                self.shadows
                    .every_cascade()
                    .map(|cascade| cascade.view_projection),
            );
            reach.spheres.extend(
                self.shadows
                    .lamps
                    .iter()
                    .flatten()
                    .map(|lamp| (lamp.center, lamp.reach)),
            );
        }
        for view in self.views.iter().filter(|v| v.sky_on && v.sky.enabled) {
            reach.boxes.extend(view.sky.matrices.get());
        }
        reach
    }
    pub fn shadow_settings(&self) -> Option<crate::shadow::ShadowSettings> {
        self.shadows.settings
    }
    pub fn filtering(&self) -> TextureFiltering {
        self.filtering
    }
    /// Texture filtering is sampler state shared by every uploaded scene, so
    /// changing it rebuilds only the camera bind group.
    pub fn set_filtering(&mut self, device: &wgpu::Device, filtering: TextureFiltering) {
        if filtering != self.filtering {
            self.filtering = filtering;
            self.rebuild_view_groups(device);
        }
    }
    /// Baked interior light for vertex-lit surfaces (see `crate::light_volume`);
    /// None removes it. Rebuilds only the camera bind group.
    pub fn set_light_volume(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        volume: Option<&crate::light_volume::LightVolume>,
    ) -> Result<()> {
        if let Some(volume) = volume {
            ensure!(
                volume.dims.iter().all(|d| (1..=2048).contains(d))
                    && volume.texels.len()
                        == volume.dims.iter().map(|d| *d as usize).product::<usize>()
                    && volume.cell.is_finite()
                    && volume.cell > 0.0
                    && volume.origin.iter().all(|v| v.is_finite()),
                "Invalid light volume"
            );
        }
        self.volume = VolumeBinding::new(device, volume.map(|v| (queue, v)));
        self.rebuild_view_groups(device);
        Ok(())
    }
    /// A map's recovered lights and their visibility volume (see
    /// `crate::map_lighting`), read in the Unified lighting modes; None
    /// removes them. The residual volume binds through `set_light_volume`.
    ///
    /// `every_light` shades every recovered light, not only those with a
    /// visibility channel: the Dynamic mode, whose light cubes (see
    /// `ShadowSettings::light_cubes`) say where each light reaches.
    pub fn set_map_lighting(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lighting: Option<&crate::map_lighting::MapLighting>,
        every_light: bool,
    ) -> Result<()> {
        // Kept for existing probes: Dynamic extracts descriptors only. New
        // runtime callers use set_dynamic_lights and never need a legacy bake.
        if every_light {
            return self.set_dynamic_lights(device, queue, lighting.map_or(&[], |l| &l.lights));
        }
        if let Some(l) = lighting {
            let v = &l.visibility;
            ensure!(
                v.dims.iter().all(|d| (1..=1024).contains(d))
                    && v.texels.len() == v.dims.iter().map(|d| *d as usize).product::<usize>()
                    && v.cell.is_finite()
                    && v.cell > 0.0
                    && v.origin.iter().all(|x| x.is_finite()),
                "Invalid map lighting visibility"
            );
            validate_light_parameters(&l.lights)?;
        }
        self.map_lights = MapLightBinding::new(device, lighting.map(|l| (queue, l)), None);
        self.shadows.forget_map_faces();
        self.rebuild_view_groups(device);
        Ok(())
    }
    /// Modern Dynamic lighting accepts only source descriptors. No visibility
    /// volume, lightmap shares or residual can enter this binding.
    pub fn set_dynamic_lights(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lights: &[crate::map_lighting::MapLight],
    ) -> Result<()> {
        validate_light_parameters(lights)?;
        self.volume = VolumeBinding::new(device, None);
        self.map_lights = MapLightBinding::new(device, None, Some((queue, lights)));
        self.shadows.forget_map_faces();
        self.rebuild_view_groups(device);
        Ok(())
    }
    /// Run-time colour and brightness of the map's recovered lights, in
    /// the Unified modes: `tints[i]` multiplies light `i` of the
    /// `MapLighting` last set (missing entries stay 1; 0 switches a light
    /// off). The light leaves objects and its share of the map's baked light
    /// alike; the rest of the baked light stays. Nothing is uploaded when
    /// the tints did not change.
    /// Spot cones of the Dynamic mode's lights: `(index, cone)` for light
    /// `index` of the lights last given `set_dynamic_lights`, the cone from
    /// [`spot_words`]. Every other light shines all round.
    pub fn set_map_light_spots(&mut self, queue: &wgpu::Queue, spots: &[(usize, [f32; 4])]) {
        self.map_lights.set_spots(queue, |i| {
            spots.iter().find(|(index, _)| *index == i).map(|(_, w)| *w)
        });
    }
    pub fn set_map_light_tints(&mut self, queue: &wgpu::Queue, tints: &[Vec3]) {
        self.map_lights
            .set_tints(queue, |i| tints.get(i).copied().unwrap_or(Vec3::ONE));
    }
    /// Warm both live modes on the startup worker. A lighting source can
    /// change without rebuilding the renderer. Use the same selection as
    /// a live camera so disabling sky tint cannot skip a required shader.
    pub fn prepare_lighting_pipelines(&mut self, soft_shading: bool, occlusion: bool) {
        for mode in [2, 3] {
            self.prepare_lighting_slot(mode, soft_shading);
        }
        if occlusion {
            self.build_occlusion_mask_pipelines();
        }
    }
    /// Soft Shading controls sky exposure, never the mode used to interpret
    /// map data. Keep specializing live lighting even with a dark or disabled
    /// sky. Other adapters can use the base shader whenever the sky is off.
    fn prepare_lighting_slot(&mut self, mode: i32, sky_on: bool) -> Option<usize> {
        if mode == 0 || (!self.use_specialization && !sky_on) {
            return None;
        }
        // Legacy mode 1 is Unified too.
        let mode = if mode == 3 { 3 } else { 2 };
        let slot = usize::from(self.use_specialization && mode == 3);
        if self.modern_pipelines[slot].is_none() {
            self.build_modern_pipelines(mode, slot);
        }
        Some(slot)
    }
    fn build_modern_pipelines(&mut self, lighting_mode: i32, slot: usize) {
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("modern scene"),
                bind_group_layouts: &[Some(&self.camera_layout), Some(&self.material_layout)],
                immediate_size: 0,
            });
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("modern scene"),
                source: wgpu::ShaderSource::Wgsl(
                    scene_shader_source(if self.use_specialization {
                        include_str!("scene_specialized.wgsl")
                    } else {
                        include_str!("scene.wgsl")
                    })
                    .into(),
                ),
            });
        let modern = Arc::new(WorldPipelines::new(
            &self.device,
            self.color_format,
            self.samples,
            layout,
            shader,
            true,
            self.use_specialization.then_some(lighting_mode),
        ));
        let used: Vec<_> = self.used_modes.borrow().iter().copied().collect();
        if !self.background_pipelines.get() {
            modern.warm_basics();
            modern.warm(&used);
        } else {
            for blend in [0, 1] {
                for double_sided in [false, true] {
                    modern.request(WorldPipelines::index(0, false, blend, double_sided));
                }
            }
            modern.request_modes(&used);
        }
        self.modern_pipelines[slot] = Some(modern);
    }
    /// Call once before encoding/submitting a frame. Multiple writes before a
    /// single submission would intentionally use the latest camera everywhere.
    pub fn update_camera(&mut self, queue: &wgpu::Queue, camera: &Camera) {
        self.stats.set(RenderStats::default());
        // A new frame: its indirect arguments start over.
        *self.queue.borrow_mut() = Some(queue.clone());
        self.indirect.borrow_mut().1 = 0;
        self.update_view(queue, 0, camera);
        {
            let mut scenes = self.dynamic_uv.borrow_mut();
            scenes.retain(|w| w.strong_count() > 0);
            let time = f64::from(camera.atmosphere[2]);
            for scene in scenes.iter().filter_map(std::sync::Weak::upgrade) {
                scene.write(queue, time);
            }
        }
        // Lamps cast only in the Unified modes (Classic keeps v20's look).
        let lamps: &[crate::shadow::LampLight] = if camera.ambient[3] >= 0.5 {
            &self.map_lights.lamps
        } else {
            &[]
        };
        let seen = if lamps.is_empty() {
            Vec::new()
        } else {
            self.map_lights.seen_near(self.views[0].eye)
        };
        self.shadows.update(
            queue,
            Mat4::from_cols_array(&camera.view_projection),
            self.views[0].eye,
            Vec4::from(camera.sun_direction).truncate(),
            lamps,
            &seen,
        );
    }
    /// Another view's camera for this frame (after `update_camera`, which
    /// fits the shadows every view reads to the player's view, unless
    /// `fit_view_shadows` gives it its own). Views past `view_count` are
    /// ignored.
    /// Draw only the map zones `zones` holds in `view` (0 is the player's);
    /// None draws them all. Shadows and other views are unaffected.
    pub fn set_view_zones(&mut self, view: usize, zones: Option<bri_content::zones::VisibleZones>) {
        if let Some(v) = self.views.get_mut(view) {
            v.zones = zones;
        }
    }
    pub fn update_view(&mut self, queue: &wgpu::Queue, view: usize, camera: &Camera) {
        if view >= self.views.len() {
            return;
        }
        let mode = (camera.ambient[3] + 0.5) as i32;
        let sky_on = mode != 0 && camera.shading[0] > 0.0;
        let lighting_slot = self.prepare_lighting_slot(mode, sky_on);
        if sky_on && !self.views[view].sky.enabled {
            self.views[view].sky = crate::sky_exposure::SkyExposure::new(
                &self.device,
                &self.shadows.caster_layout,
                true,
            );
            self.views[view].group = self.view_group(&self.device, view, &self.views[view].camera);
        }
        let v = &mut self.views[view];
        v.sky_on = sky_on;
        v.sky.prepared.set(false);
        v.lighting_slot = lighting_slot;
        v.eye = Vec3::new(camera.eye[0], camera.eye[1], camera.eye[2]);
        v.frustum = Some(frustum_planes(Mat4::from_cols_array(
            &camera.view_projection,
        )));
        queue.write_buffer(&v.camera, 0, bytemuck::bytes_of(camera));
    }
    /// Fit sun shadows of `view`'s own to `camera`, drawn by
    /// `render_view_shadows(view)` before its pass: the player's are fitted
    /// to the player's frustum, so a view showing elsewhere (a window onto
    /// another place, a mirror's room behind the player) would show few or
    /// none. Only mirror and window planes' views (1 to
    /// `ReflectionSettings::MAX_PLANES`) can; false when it cannot, and it
    /// reads the player's.
    pub fn fit_view_shadows(&mut self, queue: &wgpu::Queue, view: usize, camera: &Camera) -> bool {
        self.shadows.fit_view(
            queue,
            view,
            Mat4::from_cols_array(&camera.view_projection),
            Vec4::from(camera.eye).truncate(),
        )
    }
    /// The largest radius of any [`ActorLight`] body drawn: lamps are binned a body's radius further out, so one at the edge of a lamp's
    /// reach still finds it (the original adds the body's radius to the lamp's).
    pub fn set_body_reach(&self, radius: f32) {
        self.body_reach.set(radius.max(0.0));
    }
    /// Validate before writing, including an empty update to clear the previous frame.
    pub fn update_lights(&self, queue: &wgpu::Queue, lights: &[PointLight]) -> Result<()> {
        let reach = self.body_reach.get();
        let upload = self.uploaded_lights.borrow_mut().update(lights, reach)?;
        if upload.lights {
            queue.write_buffer(
                &self.light_buffer,
                LIGHT_HEADER as u64,
                bytemuck::cast_slice(lights),
            );
        }
        if !upload.grid {
            return Ok(());
        }
        let grid = crate::light_grid::LightGrid::build_for_bodies(lights, reach);
        queue.write_buffer(
            &self.light_buffer,
            0,
            bytemuck::cast_slice(&grid.header(lights.len())),
        );
        if !grid.words.is_empty() {
            queue.write_buffer(&self.light_grid, 0, bytemuck::cast_slice(&grid.words));
        }
        self.light_counts
            .set((lights.len() as u32, grid.most_per_cell()));
        Ok(())
    }
    /// How many of a staged skylight field's nine directions draw a frame
    /// (`crate::sky_exposure`): one by default, so a move or a build change
    /// never redraws the whole world nine times in one frame; nine makes a
    /// change show the same frame (tests).
    pub fn sky_exposure_budget(&self, directions_per_frame: usize) {
        self.sky_budget.set(directions_per_frame.max(1));
    }
    /// Keep static bricks' sun shadow depth between frames (the default) or
    /// draw them into every cascade each frame.
    pub fn keep_brick_shadows(&self, on: bool) {
        self.keep_brick_shadows.set(on);
    }
    /// Keep a cascade's bricks only when that many brick triangles or more
    /// fall in it (copying a kept layer costs about what drawing that many
    /// does); `crate::kept_shadows::KEEP_TRIANGLES` by default.
    pub fn keep_brick_shadows_from(&self, triangles: u64) {
        self.keep_from.set(triangles);
    }
    /// Time this renderer's passes on the GPU (where the device has
    /// timestamps) or stop. The caller brackets the frame with
    /// `begin_timing` and `end_timing` and may `mark` its own stretches;
    /// the renderer marks its shadow passes and the player's world pass.
    pub fn time_passes(&self, device: &wgpu::Device, queue: &wgpu::Queue, on: bool) {
        let mut timer = self.timer.borrow_mut();
        if on != timer.is_some() {
            *timer = if on {
                crate::timing::GpuTimer::new(device, queue)
            } else {
                None
            };
        }
    }
    pub fn begin_timing(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(timer) = self.timer.borrow_mut().as_mut() {
            timer.begin(encoder);
        }
    }
    /// Ends the stretch `label` here (see `crate::timing`).
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, label: &'static str) {
        if let Some(timer) = self.timer.borrow_mut().as_mut() {
            timer.mark(encoder, label);
        }
    }
    pub fn end_timing(&self, encoder: &mut wgpu::CommandEncoder, label: &'static str) {
        if let Some(timer) = self.timer.borrow_mut().as_mut() {
            timer.end(encoder, label);
        }
    }
    /// Frames timed and read back so far; it changes when `pass_times`
    /// has a new frame.
    pub fn pass_readings(&self) -> u64 {
        self.timer.borrow().as_ref().map_or(0, |t| t.readings())
    }
    /// After submitting: the latest timed frame, whole and per stretch.
    pub fn pass_times(
        &self,
        device: &wgpu::Device,
    ) -> Option<(
        std::time::Duration,
        Vec<(&'static str, std::time::Duration)>,
    )> {
        self.timer.borrow_mut().as_mut()?.collect(device).cloned()
    }
    /// Measure sky exposure from current occluding geometry for this view.
    /// Callers can supply the persistent map/build separately from moving
    /// receivers, keeping the cache steady while characters and cars move.
    /// All receivers, including secondary views, sample world-space visibility.
    pub fn render_view_sky_exposure(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: usize,
        geometry: ShadowCasters<'_>,
    ) {
        self.render_view_sky_exposure_with_moving(
            encoder,
            view,
            geometry,
            ShadowCasters::default(),
        );
    }

    /// Keep the map/build cache while overlaying current moving occluders.
    /// Moving geometry never writes back into the persistent depth maps.
    pub fn render_view_sky_exposure_with_moving(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: usize,
        geometry: ShadowCasters<'_>,
        moving: ShadowCasters<'_>,
    ) {
        let Some(v) = self.views.get(view).filter(|v| v.sky_on) else {
            return;
        };
        let Some(queue) = self.queue.borrow().clone() else {
            return;
        };
        let bounds = world_bounds(geometry);
        // SkyExposure sorts these keys. Submission order alone must never
        // restart a pending nine-direction rebuild.
        let key = geometry
            .scenes
            .iter()
            .map(|s| depth_key(s, None))
            .chain(
                geometry
                    .instances
                    .iter()
                    .map(|(s, i)| depth_key(s, Some(i))),
            )
            .collect();
        // One direction of a new field a frame, into the pending maps; the
        // field changes only once all nine are drawn.
        let mut changed = false;
        if let Some(directions) = v
            .sky
            .plan(&queue, v.eye, key, bounds, self.sky_budget.get())
        {
            let layers: Vec<(&wgpu::TextureView, u32)> = directions
                .map(|i| {
                    (
                        &v.sky.pending_layers[i],
                        crate::sky_exposure::SkyExposure::pending_offset(i),
                    )
                })
                .collect();
            self.record_sky_depths(encoder, &v.sky, &layers, geometry, false);
            changed = v.sky.finish(&queue, encoder);
        }
        let has_moving = !moving.scenes.is_empty()
            || moving
                .instances
                .iter()
                .any(|(_, i)| !i.transforms.is_empty());
        let moving_key = has_moving.then(|| casters_signature(moving));
        let kept = !changed && moving_key.is_some() && v.sky.moving_key.get() == moving_key;
        v.sky.moving_key.set(moving_key);
        if kept {
            // The receivers' depths already hold this field with these
            // moving casters in it.
            let mut stats = self.stats.get();
            stats.shadow_layers_kept += 1;
            self.stats.set(stats);
            v.sky.had_moving.set(true);
            return;
        }
        if has_moving {
            v.sky.merge(encoder);
            let layers: Vec<(&wgpu::TextureView, u32)> = v
                .sky
                .working_layers
                .iter()
                .enumerate()
                .map(|(i, layer)| (layer, crate::sky_exposure::SkyExposure::offset(i)))
                .collect();
            self.record_sky_depths(encoder, &v.sky, &layers, moving, true);
        }
        if changed || has_moving || v.sky.had_moving.get() {
            v.sky.copy(encoder, has_moving);
            self.mark(encoder, "sky exposure");
        }
        v.sky.had_moving.set(has_moving);
    }

    /// Draws `geometry` into each of `layers` (a depth layer and the byte
    /// offset of its projector in the sky's caster buffer), over what the
    /// layer holds (`load`) or from clear.
    fn record_sky_depths(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        sky: &crate::sky_exposure::SkyExposure,
        layers: &[(&wgpu::TextureView, u32)],
        geometry: ShadowCasters<'_>,
        load: bool,
    ) {
        for &(layer, offset) in layers {
            let matrix = sky.projector(offset);
            let planes = frustum_planes(matrix);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sky exposure"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations {
                        load: if load {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(1.0)
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &sky.group, &[offset]);
            let mut bound = Bound::default();
            for (scene, instance_buffer, range, cut) in
                geometry.depth_draws(&self.identity_instance)
            {
                if scene.vertex_count == 0
                    || scene.index_count == 0
                    || scene.bounds.is_some_and(|b| !aabb_visible(&planes, b))
                {
                    continue;
                }
                bound.geometry(&mut pass, &scene.vertices, instance_buffer, &scene.indices);
                for batch in &scene.batches {
                    let (blend, _, background, masked, _) = scene.material_modes[batch.material];
                    if blend != 0 || background {
                        continue;
                    }
                    bound.pipeline(
                        &mut pass,
                        &self.shadows.pipelines[if masked {
                            1
                        } else if cut {
                            2
                        } else {
                            0
                        }],
                    );
                    if masked {
                        bound.material(&mut pass, &scene.materials[batch.material]);
                    }
                    pass.draw_indexed(
                        scene.index_range(&batch.indices),
                        scene.base_vertex,
                        range.clone(),
                    );
                }
            }
        }
    }

    /// Render sun shadow casters (bricks, players, vehicles, items; never map
    /// interiors or terrain, see `crate::shadow`) for the camera last passed
    /// to `update_camera`. Only opaque and alpha-masked, non-background
    /// materials cast. Without shadows this records nothing.
    ///
    /// Occluders (bricks that do not cast) render into a separate map that
    /// only stops shadows from passing through them.
    pub fn render_shadows(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        casters: ShadowCasters<'_>,
        occluders: ShadowCasters<'_>,
    ) {
        self.render_shadows_with_map(encoder, casters, occluders, &[]);
    }
    /// `render_shadows`, plus the map scene(s) whose opaque interior
    /// surfaces shade bricks, players, items and vehicles from the sun in
    /// the Unified lighting modes (the map layer, see `crate::shadow`). Pass
    /// the map whenever the camera's lighting mode is Unified; without it
    /// objects fall back to the coarse visibility volume's sun.
    pub fn render_shadows_with_map(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        casters: ShadowCasters<'_>,
        occluders: ShadowCasters<'_>,
        map: &[&GpuScene],
    ) {
        self.render_shadows_with_geometry(
            encoder,
            casters,
            occluders,
            ShadowCasters {
                scenes: map,
                instances: &[],
            },
        );
    }
    /// Current map geometry, including instanced terrain. Compatibility
    /// callers keep their old scene-only map layer through the wrapper above.
    pub fn render_shadows_with_geometry(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        casters: ShadowCasters<'_>,
        occluders: ShadowCasters<'_>,
        map: ShadowCasters<'_>,
    ) {
        self.render_view_shadows(encoder, 0, casters, occluders, map, None);
    }
    /// The shadows `view` reads, drawn before its pass. View 0 draws the
    /// player's (sun cascades, lamps and map light cubes), which every view
    /// without its own reads. A view that fitted its own
    /// (`fit_view_shadows`) draws only its sun cascades, into the same
    /// layers as the player's, so it draws (and its pass records) before
    /// the player's do; the lamps stay the player's. Any other view draws
    /// nothing.
    ///
    /// `field_extents` is the instanced map geometry's whole-world extent
    /// (the terrain fields'), in world space and independent of the eye:
    /// the far map fit's box anchors to these instead of the eye-following
    /// selection's extent, so the box - and the square its coverage fades
    /// at - holds still wherever the eye is. None where the fields repeat
    /// (infinite) or no instanced map draws; the fit then falls back to
    /// snapping the selection's extent to a grid.
    pub fn render_view_shadows(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: usize,
        casters: ShadowCasters<'_>,
        occluders: ShadowCasters<'_>,
        map: ShadowCasters<'_>,
        field_extents: Option<(Vec3, Vec3)>,
    ) {
        let Some(cascades) = self.shadows.view_cascades(view) else {
            return;
        };
        let player = view == 0;
        // The far layer and the kept cascades are the player's; the beat
        // counts only those frames (see `shadow_debug`).
        let debug_beat = player && shadow_debug() && shadow_debug_beat();
        let map_drawn =
            (!map.scenes.is_empty() || !map.instances.is_empty()) && !cascades.is_empty();
        if player && let Some(queue) = self.queue.borrow().as_ref() {
            self.shadows.set_map_drawn(queue, map_drawn);
        }
        // What the sun layers are drawn from this frame. The player's whole
        // layers are skipped while they still hold exactly this (a still
        // camera and nothing moving: the matrices are texel-snapped, so
        // they repeat bit for bit). A plane fitting its own cascades draws
        // into the same layers, so after it nothing is known to be kept.
        let (caster_signature, occluder_signature, map_signature) = if player {
            (
                casters_signature(casters),
                casters_signature(occluders),
                casters_signature(map),
            )
        } else {
            self.shadows.kept_layers.borrow_mut().clear();
            (0, 0, 0)
        };
        // Every map this frame draws: its layer, view, casters, bind group
        // and pipelines, and caster matrix offset. Casters before occluders
        // (which read their cascade's caster layer), then lamp faces.
        // Lamp faces: bricks (static chunks, which have bounds) into kept
        // faces, redrawn only when stale; everything else every frame.
        let static_scenes: Vec<&GpuScene> = casters
            .scenes
            .iter()
            .copied()
            .filter(|s| s.bounds.is_some())
            .collect();
        let moving_scenes: Vec<&GpuScene> = casters
            .scenes
            .iter()
            .copied()
            .filter(|s| s.bounds.is_none())
            .collect();
        // The scenes the far pages rasterize: the static casters (world
        // bounds or a shadow extent: the chunks and any posed scene that
        // casts), never the moving ones.
        let page_scenes: Vec<&GpuScene> = casters
            .scenes
            .iter()
            .copied()
            .filter(|s| s.bounds.is_some() || s.shadow_extent.is_some())
            .collect();
        // Layer, tile, matrix, casters, bind group, pipelines, caster offset,
        // whether the tile (not its layer) is cleared first, and whether
        // only map surfaces draw.
        type Target<'b> = (
            &'b wgpu::TextureView,
            Option<[u32; 3]>,
            Mat4,
            ShadowCasters<'b>,
            &'b wgpu::BindGroup,
            &'b [wgpu::RenderPipeline; 3],
            u32,
            bool,
            bool,
        );
        let mut targets: Vec<Target<'_>> = Vec::new();
        // Per target, from the first: where the casters fall in it (an
        // occluder layer), the texels it may change, and the kept brick
        // layer it starts from (see `TargetExtra`).
        let mut extras: Vec<TargetExtra> = Vec::new();
        // Bricks casting (Brick Shadows on) keep their depth per cascade
        // around the player: what each cascade does with its kept layer
        // this frame. A view's own cascades draw them directly.
        if player {
            if static_scenes.is_empty() || cascades.is_empty() || !self.keep_brick_shadows.get() {
                *self.kept.borrow_mut() = None;
            } else if self.kept.borrow().is_none()
                && let Some(settings) = self.shadows.settings
            {
                *self.kept.borrow_mut() = crate::kept_shadows::KeptShadows::new(
                    &self.device,
                    settings.cascades,
                    settings.resolution,
                );
            }
        }
        let kept = self.kept.borrow();
        if let Some(kept) = kept.as_ref() {
            kept.keep_from.set(self.keep_from.get());
        }
        let uses: Vec<crate::kept_shadows::Use<'_>> =
            match (kept.as_ref(), self.queue.borrow().as_ref()) {
                (Some(kept), Some(queue)) if player && !static_scenes.is_empty() => kept.plan(
                    queue,
                    cascades,
                    self.shadows.sun,
                    self.views[0].eye,
                    &static_scenes,
                    |cascade, matrix| self.shadows.set_kept_matrix(queue, cascade, matrix),
                ),
                _ => Vec::new(),
            };
        if debug_beat && !uses.is_empty() {
            let direct = uses
                .iter()
                .filter(|u| matches!(u, crate::kept_shadows::Use::Direct))
                .count();
            let redraws = uses
                .iter()
                .filter(|u| matches!(u, crate::kept_shadows::Use::Kept { redraw: Some(_) }))
                .count();
            eprintln!(
                "shadow-debug: kept cascades: {} of {} kept, {} redrawing, {} direct",
                uses.len() - direct,
                uses.len(),
                redraws,
                direct
            );
        }
        let mut kept_cascades = 0;
        let mut kept_redraws = 0;
        for (index, used) in uses.iter().enumerate() {
            if let (
                crate::kept_shadows::Use::Kept {
                    redraw: Some(redraw),
                },
                Some(kept),
            ) = (used, kept.as_ref())
            {
                kept_redraws += 1;
                targets.push((
                    kept.view(index),
                    None,
                    redraw.matrix,
                    ShadowCasters {
                        scenes: &redraw.scenes,
                        instances: &[],
                    },
                    &self.shadows.caster_group,
                    &self.shadows.pipelines,
                    crate::shadow::ShadowMaps::kept_offset(index),
                    redraw.scissor.is_some(),
                    false,
                ));
                extras.push(TargetExtra {
                    scissor: redraw.scissor,
                    ..Default::default()
                });
            }
        }
        let sun_casters = casters;
        for (group, casters) in [casters, occluders].iter().enumerate() {
            for (index, cascade) in cascades.iter().enumerate() {
                let from_kept = group == 0
                    && matches!(uses.get(index), Some(crate::kept_shadows::Use::Kept { .. }));
                kept_cascades += u32::from(from_kept);
                let layer = group * cascades.len() + index;
                let keep = player.then(|| {
                    use std::hash::{Hash, Hasher};
                    let mut hash = std::collections::hash_map::DefaultHasher::new();
                    matrix_key(cascade.view_projection, &mut hash);
                    // Occluders read their cascade's caster layer.
                    (caster_signature, occluder_signature, from_kept).hash(&mut hash);
                    if from_kept {
                        // A kept layer redrawn (whole or a region) changes
                        // what the cascade copies; one only reused does not.
                        let redrawn = matches!(
                            uses.get(index),
                            Some(crate::kept_shadows::Use::Kept { redraw: Some(_) })
                        );
                        (redrawn, self.keep_from.get()).hash(&mut hash);
                        if redrawn {
                            u64::MAX.hash(&mut hash);
                            self.shadows.kept_layers.borrow_mut().remove(&layer);
                        }
                    }
                    (layer, hash.finish())
                });
                extras.push(TargetExtra {
                    limit_to_casters: group == 1
                        && (!casters.scenes.is_empty() || !casters.instances.is_empty()),
                    scissor: None,
                    blit: from_kept.then_some(index),
                    keep,
                    own_tile: false,
                });
                // Copied from the kept layer: only moving casters draw.
                let casters = if from_kept {
                    &ShadowCasters {
                        scenes: &moving_scenes,
                        instances: casters.instances,
                    }
                } else {
                    casters
                };
                let (bind_group, pipelines) = if group == 0 {
                    (&self.shadows.caster_group, &self.shadows.pipelines)
                } else {
                    (
                        &self.shadows.occluder_groups[index],
                        &self.shadows.occluder_pipelines,
                    )
                };
                targets.push((
                    &self.shadows.layer_views[group * cascades.len() + index],
                    None,
                    cascade.view_projection,
                    *casters,
                    bind_group,
                    pipelines,
                    crate::shadow::ShadowMaps::caster_offset(view, index),
                    false,
                    false,
                ));
            }
        }
        if map_drawn {
            for (index, cascade) in cascades.iter().enumerate() {
                targets.push((
                    &self.shadows.layer_views[2 * cascades.len() + index],
                    None,
                    cascade.map_view_projection,
                    map,
                    &self.shadows.caster_group,
                    &self.shadows.pipelines,
                    crate::shadow::ShadowMaps::map_offset(view, index),
                    false,
                    true,
                ));
                let layer = 2 * cascades.len() + index;
                extras.push(TargetExtra {
                    keep: player.then(|| {
                        use std::hash::{Hash, Hasher};
                        let mut hash = std::collections::hash_map::DefaultHasher::new();
                        matrix_key(cascade.map_view_projection, &mut hash);
                        map_signature.hash(&mut hash);
                        (layer, hash.finish())
                    }),
                    ..Default::default()
                });
            }
        }
        // The map's identity this frame: its scenes' geometry and the
        // terrain instances' placement (the lamps' map faces, the Dynamic
        // light cubes and the far map layer are drawn from it once).
        let map_key = (map_drawn && player).then_some(map_signature as usize);
        // The virtualized far layer: a world-anchored grid of cells, each
        // resident cell one page - a 256^2 tile of the far layer packed by
        // the tile machinery (`crate::far_tiles`). A receiver's page is a
        // pure function of its world position, so coverage can never ride
        // the eye or the sun, and every page fits its own cell, so texels
        // stay uniform however far the eye looks. Two grids share the pool:
        // static content pages on the fine grid, and the ground - whose
        // terrain selection runs out to the fog's end and would want
        // hundreds of fine cells - on a coarse grid with a reserved share
        // of the pages, so distant ground keeps casting instead of piling
        // up wants no budget can page. Pages redraw under a budget (nearest
        // first) as content moves; a latched-sun step redraws every page at once.
        // The pages rasterize the map and the static casters (the replicated
        // bricks' chunks, when bricks cast); moving casters stay out, as
        // UE's virtual shadow maps keep them out.
        if player
            && let Some(queue) = self.queue.borrow().as_ref()
            && let Some(settings) = self.shadows.settings
        {
            // What the pages want, and what stands over each wanted cell.
            // Static content wants fine cells at priority 0 (the chunks and
            // the map's own scenes; unbounded extent-less scenes cast
            // nothing); the terrain wants coarse cells at priority 1 - the
            // ground's own tier, so a city-sized selection pages a handful
            // of ground cells instead of starving the buildings. Both fold
            // into both grids' versions and Y ranges: a ground page redraws
            // when a build over or upwind of it changes.
            let mut wanted: Vec<crate::far_tiles::FarWant> = Vec::new();
            // Each contributor's identity, folded into every cell it stands
            // over and every cell its shadow reaches downwind: a cell whose
            // version matches its page's last draw keeps it, the rest redraw
            // within the frame's budget.
            let mut versions: std::collections::HashMap<crate::far_tiles::FarCell, u64> =
                std::collections::HashMap::new();
            // What stands over each cell, so the page fits its own depth
            // range: a page never changes size with the sun alone.
            let mut y_ranges: std::collections::HashMap<crate::far_tiles::FarCell, (f32, f32)> =
                std::collections::HashMap::new();
            // The latched sun the pages are fitted to, not the live one:
            // the sweep below marks the cells a page's casters land on, so
            // it must match the fit or a step's drift could leave a cell
            // unfired. The sun's horizontal reach per unit of height: a
            // caster's top shadows ground this far downwind of it, so its
            // version folds into the cells its shadow lands on as well
            // (capped, so a sun near the horizon cannot flood the grid).
            let sun = self.shadows.far_sun;
            let slant = (sun.x * sun.x + sun.z * sun.z).sqrt() / sun.y.abs().max(1e-4);
            let downwind = Vec3::new(sun.x, 0.0, sun.z).normalize_or_zero();
            // Static content nearer than `fine_distance` takes fine pages
            // (sharp, near the eye - where cascades already cover, fine is
            // redundant but harmless); beyond it, statics join the coarse
            // tier with the ground: lower quality, but never vanish.
            let eye = self.views[0].eye;
            let fine_distance_sq =
                crate::far_tiles::FAR_FINE_DISTANCE * crate::far_tiles::FAR_FINE_DISTANCE;
            // Folds one contributor's world extent into the cells it touches
            // on both grids: its footprint wanted on the grids `wants` names
            // (bit 0 fine at priority 0, bit 1 coarse at priority 1), its Y
            // range over every cell it touches, and its version folded once
            // per grid over the footprint swept downwind by its height. The
            // sweep always contains the footprint, so folding it there alone
            // marks every cell the contributor's shadow lands on - itself
            // included - exactly once; folding it over the footprint as well
            // would XOR the same identity twice and cancel out, leaving a
            // changed caster's own cells stale. When `is_static` is set, fine
            // cells are only wanted within `fine_distance` of the eye; coarse
            // cells are always wanted so distant statics keep casting on the
            // coarse tier instead of disappearing.
            let mut contribute =
                |extent: (Vec3, Vec3), version: u64, wants: u8, is_static: bool| {
                    let (lo, hi) = extent;
                    let reach = (hi.y.max(0.0) * slant).min(1024.0);
                    let swept = downwind * reach;
                    let shadowed = (
                        Vec3::new(lo.x.min(lo.x + swept.x), lo.y, lo.z.min(lo.z + swept.z)),
                        Vec3::new(hi.x.max(hi.x + swept.x), hi.y, hi.z.max(hi.z + swept.z)),
                    );
                    let fine_filter =
                        |cell: crate::far_tiles::FarCell| cell.distance_sq(eye) < fine_distance_sq;
                    let filter: Option<&dyn Fn(crate::far_tiles::FarCell) -> bool> = is_static
                        .then_some(&fine_filter as &dyn Fn(crate::far_tiles::FarCell) -> bool);
                    let mut cells =
                    |bounds: (Vec3, Vec3), level: u8, is_wanted: bool, priority: u8, folds: bool,
                     filter: Option<&dyn Fn(crate::far_tiles::FarCell) -> bool>| {
                        let Some((first, last)) =
                            crate::far_tiles::far_cell_range(bounds, level)
                        else {
                            return;
                        };
                        let width = last.x - first.x + 1;
                        let depth = last.z - first.z + 1;
                        if width.saturating_mul(depth) > crate::far_tiles::FAR_WANTED_CAP as i32 {
                            return;
                        }
                        for x in first.x..=last.x {
                            for z in first.z..=last.z {
                                let cell = crate::far_tiles::FarCell::new(x, z, level);
                                if filter.is_some_and(|f| !f(cell)) {
                                    continue;
                                }
                                if folds {
                                    *versions.entry(cell).or_insert(0) ^= version;
                                }
                                if is_wanted {
                                    wanted.push(crate::far_tiles::FarWant { cell, priority });
                                }
                                let entry = y_ranges.entry(cell).or_insert((lo.y, hi.y));
                                entry.0 = entry.0.min(lo.y);
                                entry.1 = entry.1.max(hi.y);
                            }
                        }
                    };
                    if wants & 1 != 0 {
                        cells((lo, hi), crate::far_tiles::FAR_FINE, true, 0, false, filter);
                    }
                    if wants & 2 != 0 {
                        cells((lo, hi), crate::far_tiles::FAR_COARSE, true, 1, false, None);
                    }
                    cells(shadowed, crate::far_tiles::FAR_FINE, false, 0, true, None);
                    cells(shadowed, crate::far_tiles::FAR_COARSE, false, 1, true, None);
                };
            // One scene's identity: its geometry and images, plus its
            // instances' placement when instanced. A scene in both the
            // casters and the map folds once, by its unique id.
            let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
            for scene in casters.scenes.iter().chain(map.scenes.iter()).copied() {
                if !seen.insert(scene.unique) {
                    continue;
                }
                if let Some(extent) = union_bounds(scene.bounds, scene.shadow_extent) {
                    // Statics want fine near the eye, coarse everywhere:
                    // distant statics keep casting on the coarse tier.
                    contribute(extent, depth_key(scene, None), 3, true);
                }
            }
            // The terrain ground: each instance's transformed extent (the
            // transforms are translations), wanted on the ground's own
            // coarse cells - the selection runs out to the fog's end, and
            // coarse cells are the handful that can page it. The union of
            // those transformed extents is the ground's coverage reach; the
            // debug beat prints it, because on a repeating field that reach
            // is the eye-following selection's edge - where the ground's
            // baked fallback begins.
            let mut selection: Option<(Vec3, Vec3)> = None;
            let mut selection_skipped = 0usize;
            for (scene, instances) in map.instances {
                let Some(extent) = scene.shadow_extent else {
                    selection_skipped += instances.transforms().len();
                    continue;
                };
                // The scene's identity alone: the selection only translates
                // the field's own mesh, so a cell's ground content is that
                // same mesh wherever the copies stand. Folding the instances'
                // revision - bumped whenever the eye moves the selection -
                // would dirty every ground cell and redraw identical pages
                // as the player walks.
                let version = depth_key(scene, None);
                for transform in &instances.transforms {
                    let (min, max) = extent;
                    let mut lo = Vec3::splat(f32::INFINITY);
                    let mut hi = Vec3::splat(f32::NEG_INFINITY);
                    for i in 0..8 {
                        let p = transform.transform.transform_point3(Vec3::new(
                            if i & 1 == 0 { min.x } else { max.x },
                            if i & 2 == 0 { min.y } else { max.y },
                            if i & 4 == 0 { min.z } else { max.z },
                        ));
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                    if debug_beat {
                        selection = Some(match selection {
                            None => (lo, hi),
                            Some((alo, ahi)) => (alo.min(lo), ahi.max(hi)),
                        });
                    }
                    // Ground always goes coarse; its tier is shared with
                    // distant statics, ranked by distance from the eye.
                    contribute((lo, hi), version, 2, false);
                }
            }
            // A finite field's whole-world extent: wanted ground even where
            // the eye-following selection has not reached yet.
            if let Some(field) = field_extents {
                contribute(field, 0, 2, false);
            } else if map.instances.iter().any(|(scene, instances)| {
                scene.shadow_extent.is_some() && !instances.transforms.is_empty()
            }) {
                // No field also has no finite extent. Only a repeating
                // field needs the additional coarse cells around the eye.
                // Extend to FAR_GROUND_DISTANCE so
                // the coverage boundary sits past visible distance instead of
                // riding the eye-following tile selection.
                let ground_radius = crate::far_tiles::FAR_GROUND_DISTANCE;
                let ground_extent = (
                    Vec3::new(eye.x - ground_radius, -256.0, eye.z - ground_radius),
                    Vec3::new(eye.x + ground_radius, 256.0, eye.z + ground_radius),
                );
                contribute(ground_extent, 0, 2, false);
            }
            let far_view = &self.shadows.layer_views[settings.far_layer() as usize];
            let page_casters = ShadowCasters {
                scenes: &page_scenes,
                instances: &[],
            };
            let draws = self.shadows.plan_far_pages(
                queue,
                self.views[0].eye,
                &wanted,
                |cell| versions.get(&cell).copied().unwrap_or(0),
                |cell| y_ranges.get(&cell).copied(),
            );
            if debug_beat {
                // How many static scenes the redrawn pages would drop
                // against their own fits' frusta - the distant-statics
                // fault, counted rather than guessed. The pages carry no
                // footprint, so the planes alone decide.
                let mut culled = 0;
                let mut total = 0;
                for draw in &draws {
                    let planes = frustum_planes(draw.matrix);
                    total += page_scenes.iter().filter(|s| s.bounds.is_some()).count();
                    culled += page_scenes
                        .iter()
                        .filter(|s| s.bounds.is_some_and(|b| !aabb_visible(&planes, b)))
                        .count();
                }
                let (fine_wanted, coarse_wanted) = wanted.iter().fold((0, 0), |(f, c), w| {
                    if w.cell.level == crate::far_tiles::FAR_FINE {
                        (f + 1, c)
                    } else {
                        (f, c + 1)
                    }
                });
                let tiles = self.shadows.far_tiles.borrow();
                let (fine_resident, coarse_resident) =
                    tiles.resident().fold((0, 0), |(f, c), (_, cell)| {
                        if cell.level == crate::far_tiles::FAR_FINE {
                            (f + 1, c)
                        } else {
                            (f, c + 1)
                        }
                    });
                let resident = fine_resident + coarse_resident;
                drop(tiles);
                eprintln!(
                    "shadow-debug: eye {:?} terrain sel {:?} (+{} copies with no extent), far pages: {} wanted ({} fine, {} coarse), {} resident ({} fine, {} coarse), {} redrawing, versions {}, culled {}/{} static scenes",
                    self.views[0].eye,
                    selection.map(|(lo, hi)| (lo.x, lo.z, hi.x, hi.z)),
                    selection_skipped,
                    wanted.len(),
                    fine_wanted,
                    coarse_wanted,
                    resident,
                    fine_resident,
                    coarse_resident,
                    draws.len(),
                    versions.len(),
                    culled,
                    total,
                );
            }
            for draw in &draws {
                // The caster pass draws the static casters into the page's
                // own tile, clearing just the tile first; the map pass loads
                // that depth and draws the whole map on top: one combined
                // shadow for everything past the last cascade (occluders
                // stay out: they never cast).
                targets.push((
                    far_view,
                    Some(draw.tile),
                    draw.matrix,
                    page_casters,
                    &self.shadows.caster_group,
                    &self.shadows.pipelines,
                    crate::shadow::ShadowMaps::far_offset(draw.slot),
                    true,
                    false,
                ));
                extras.push(TargetExtra {
                    own_tile: true,
                    ..Default::default()
                });
                targets.push((
                    far_view,
                    Some(draw.tile),
                    draw.matrix,
                    map,
                    &self.shadows.caster_group,
                    &self.shadows.pipelines,
                    crate::shadow::ShadowMaps::far_offset(draw.slot),
                    false,
                    true,
                ));
                extras.push(TargetExtra {
                    own_tile: true,
                    ..Default::default()
                });
            }
        }
        // Everything before is the sun's (casters, occluders, map layer).
        let sun_targets = targets.len();
        let mut total_targets = 0;
        // Per lamp slot, the static chunks within its reach: what its kept
        // faces draw, and how they tell a build changed there.
        let near_lamps: Vec<Vec<&GpuScene>> = self
            .shadows
            .lamps
            .iter()
            .filter(|_| player)
            .map(|lamp| {
                let Some(lamp) = lamp else { return Vec::new() };
                static_scenes
                    .iter()
                    .copied()
                    .filter(|s| {
                        s.bounds.is_some_and(|(min, max)| {
                            lamp.center.clamp(min, max).distance_squared(lamp.center)
                                <= lamp.reach * lamp.reach
                        })
                    })
                    .collect()
            })
            .collect();
        // Lamps and map light cubes are the player's alone.
        if player {
            // The lamps' map faces: drawn once per lamp slot while the map
            // stays, with only its surfaces (as the map layer), so they tell
            // whether a lamp's light reaches a point past the map's own walls.
            let stale_map = self.shadows.stale_map_faces(map_key.as_slice());
            // The Dynamic mode's light cubes: the view of the map's surfaces from
            // every recovered map light. Same-projector geometry refreshes keep
            // their previous runtime results available until replacement faces draw.
            let cube_lights: Vec<Option<(Vec3, f32)>> = self
                .map_lights
                .lamps
                .iter()
                .map(|l| Some((l.position, l.outer)))
                .collect();
            let (stale_cubes, cubes_ready) = self.shadows.stale_cube_faces(
                map_key.as_slice(),
                &cube_lights,
                CUBE_FACES_PER_FRAME,
            );
            if let Some(queue) = self.queue.borrow().as_ref() {
                for &(light, face, matrix) in &stale_cubes {
                    self.shadows.set_cube_matrix(queue, light, face, matrix);
                }
                let soft = self.shadows.settings.map_or(0, |s| {
                    crate::shadow::soft_cube_mask(self.views[0].eye, &cube_lights, s.soft_cubes)
                });
                self.map_lights.set_cubes(
                    queue,
                    self.shadows.settings,
                    cubes_ready,
                    &stale_cubes,
                    soft,
                );
            }
            if let Some(settings) = self.shadows.settings {
                for &(light, face, matrix) in &stale_cubes {
                    let (layer, tile) = settings.cube_tile(light * 6 + face);
                    targets.push((
                        &self.shadows.layer_views[layer as usize],
                        Some(tile),
                        matrix,
                        map,
                        &self.shadows.caster_group,
                        &self.shadows.pipelines,
                        crate::shadow::ShadowMaps::cube_offset(light, face),
                        true,
                        true,
                    ));
                }
                for &index in &stale_map {
                    let (slot, face) = (index / 6, index % 6);
                    let Some(lamp) = &self.shadows.lamps[slot] else {
                        continue;
                    };
                    let (layer, tile) = settings.lamp_map_tile(index);
                    targets.push((
                        &self.shadows.layer_views[layer as usize],
                        Some(tile),
                        lamp.faces[face],
                        map,
                        &self.shadows.caster_group,
                        &self.shadows.pipelines,
                        crate::shadow::ShadowMaps::lamp_offset(slot, face),
                        true,
                        true,
                    ));
                }
                // The moving casters' tiles hold what they held last frame
                // while those casters and every lamp face stand still: all
                // of them are skipped together, since a layer of tiles
                // clears before its first.
                let moving_key = {
                    use std::hash::{Hash, Hasher};
                    let mut hash = std::collections::hash_map::DefaultHasher::new();
                    casters_signature(ShadowCasters {
                        scenes: &moving_scenes,
                        instances: casters.instances,
                    })
                    .hash(&mut hash);
                    for (slot, lamp) in self.shadows.lamps.iter().enumerate() {
                        if let Some(lamp) = lamp {
                            slot.hash(&mut hash);
                            for face in &lamp.faces {
                                matrix_key(*face, &mut hash);
                            }
                        }
                    }
                    hash.finish()
                };
                let moving_kept =
                    self.shadows.dynamic_tiles.replace(Some(moving_key)) == Some(moving_key);
                if moving_kept && self.shadows.lamps.iter().any(Option::is_some) {
                    let mut stats = self.stats.get();
                    stats.shadow_layers_kept += 1;
                    self.stats.set(stats);
                }
                for (slot, lamp) in self.shadows.lamps.iter().enumerate() {
                    let Some(lamp) = lamp else { continue };
                    let near = &near_lamps[slot];
                    for (face, matrix) in lamp.faces.iter().enumerate() {
                        let index = slot * 6 + face;
                        let offset = crate::shadow::ShadowMaps::lamp_offset(slot, face);
                        let planes = frustum_planes(*matrix);
                        let inside = kept_casters_key(
                            near.iter()
                                .copied()
                                .filter(|s| s.bounds.is_some_and(|b| aabb_visible(&planes, b))),
                        );
                        if self.shadows.kept_face_due(index, inside) {
                            let (layer, tile) = settings.lamp_tile(index);
                            targets.push((
                                &self.shadows.layer_views[layer as usize],
                                Some(tile),
                                *matrix,
                                ShadowCasters {
                                    scenes: near,
                                    instances: &[],
                                },
                                &self.shadows.caster_group,
                                &self.shadows.pipelines,
                                offset,
                                true,
                                false,
                            ));
                        }
                        if moving_kept {
                            continue;
                        }
                        let (layer, tile) = settings.lamp_dynamic_tile(index);
                        targets.push((
                            &self.shadows.layer_views[layer as usize],
                            Some(tile),
                            *matrix,
                            ShadowCasters {
                                scenes: &moving_scenes,
                                instances: casters.instances,
                            },
                            &self.shadows.caster_group,
                            &self.shadows.pipelines,
                            offset,
                            false,
                            false,
                        ));
                    }
                }
            }
        }
        {
            // A layer of lamp tiles clears once, before its first tile.
            let mut cleared: Vec<*const wgpu::TextureView> = Vec::new();
            for (
                target,
                (view, tile, matrix, casters, bind_group, pipelines, offset, clear_tile, map_only),
            ) in targets.into_iter().enumerate()
            {
                total_targets = target + 1;
                if player && target == sun_targets {
                    self.mark(encoder, "sun shadows");
                }
                let sun = target < sun_targets;
                let mut triangles = 0u64;
                let planes = frustum_planes(matrix);
                // An occluder only counts where a caster's depth is below it
                // (elsewhere its fragments are all discarded), so an
                // occluder layer draws only the static scenes over some
                // caster, inside the casters' rectangle.
                let extra = extras.get(target);
                if let Some((layer, key)) = extra.and_then(|e| e.keep) {
                    let mut kept_layers = self.shadows.kept_layers.borrow_mut();
                    if kept_layers.get(&layer) == Some(&key) {
                        let mut stats = self.stats.get();
                        stats.shadow_layers_kept += 1;
                        self.stats.set(stats);
                        continue;
                    }
                    kept_layers.insert(layer, key);
                }
                // Computing footprints projects every caster. Kept layers
                // and empty occluder sets need none of that work.
                let footprints = if extra.is_some_and(|e| e.limit_to_casters) {
                    Footprints::of(matrix, sun_casters, self.shadows.resolution())
                } else {
                    None
                };
                let footprint = footprints.as_ref();
                // Kept faces share layers with other kept faces: never clear
                // a whole layer under them. A view already cleared this frame
                // keeps its content - a later target on the same layer (the
                // far map's second pass, or another tile of it) loads over
                // what drew before. A target drawing one tile of a shared
                // layer (a far page) never whole-clears it: the clear
                // pipeline below erases just the tile, and the layer's other
                // tiles keep their pages.
                let load = if extra.is_some_and(|e| e.own_tile)
                    || clear_tile
                    || cleared.contains(&(view as *const _))
                {
                    wgpu::LoadOp::Load
                } else {
                    cleared.push(view as *const _);
                    wgpu::LoadOp::Clear(1.0)
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("shadow map"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, bind_group, &[offset]);
                if let Some([x, y, size]) = tile {
                    pass.set_viewport(x as f32, y as f32, size as f32, size as f32, 0.0, 1.0);
                    pass.set_scissor_rect(x, y, size, size);
                }
                if let Some([x, y, w, h]) = extra.and_then(|e| e.scissor) {
                    pass.set_scissor_rect(x, y, w, h);
                }
                if clear_tile {
                    pass.set_pipeline(&self.shadows.clear_pipeline);
                    pass.draw(0..3, 0..1);
                }
                if let (Some(cascade), Some(kept)) = (extra.and_then(|e| e.blit), kept.as_ref()) {
                    kept.blit(&mut pass, cascade);
                    pass.set_bind_group(0, bind_group, &[offset]);
                }
                if let Some(footprint) = footprint {
                    match footprint.scissor() {
                        Some([x, y, w, h]) => pass.set_scissor_rect(x, y, w, h),
                        // No caster in this cascade: the layer stays clear.
                        None => continue,
                    }
                }
                // Everything this cascade draws, then recorded with repeated
                // binds skipped.
                // Instances cut by a clip plane draw opaque batches through
                // the cut pipeline; the rest stay depth only.
                let mut bound = Bound::default();
                let mut draws = 0;
                // Opaque runs of pooled chunks, drawn per block with one
                // indirect multi-draw after the rest.
                let mut pooled: Vec<(
                    &wgpu::Buffer,
                    &wgpu::Buffer,
                    wgpu::util::DrawIndexedIndirectArgs,
                )> = Vec::new();
                for (scene, buffer, range, cut) in casters.depth_draws(&self.identity_instance) {
                    // A pose can hide every object (the spear's `fire`
                    // sequence while it is thrown); wgpu panics on slicing
                    // the empty buffers.
                    if scene.vertex_count == 0 || scene.index_count == 0 {
                        continue;
                    }
                    if let Some(bounds) = scene.bounds
                        && (!aabb_visible(&planes, bounds)
                            || footprint.is_some_and(|f| !f.covers(matrix, bounds)))
                    {
                        continue;
                    }
                    let indirect = scene.slot.is_some()
                        && buffer == &self.identity_instance
                        && range == (0..1)
                        && !cut;
                    // Adjacent opaque batches (a chunk's coalesced materials)
                    // share one draw; masked batches bind their material.
                    let mut run: Option<Range<u32>> = None;
                    macro_rules! flush {
                        () => {
                            if let Some(indices) = run.take() {
                                if indirect {
                                    pooled.push((
                                        &scene.vertices,
                                        &scene.indices,
                                        wgpu::util::DrawIndexedIndirectArgs {
                                            index_count: indices.end - indices.start,
                                            instance_count: 1,
                                            first_index: scene.first_index + indices.start,
                                            base_vertex: scene.base_vertex,
                                            first_instance: 0,
                                        },
                                    ));
                                } else {
                                    bound.geometry(
                                        &mut pass,
                                        &scene.vertices,
                                        buffer,
                                        &scene.indices,
                                    );
                                    bound.pipeline(&mut pass, &pipelines[if cut { 2 } else { 0 }]);
                                    triangles += u64::from(indices.end - indices.start) / 3
                                        * u64::from(range.end - range.start);
                                    pass.draw_indexed(
                                        scene.index_range(&indices),
                                        scene.base_vertex,
                                        range.clone(),
                                    );
                                    draws += 1;
                                }
                            }
                        };
                    }
                    for batch in &scene.batches {
                        let (blend, _, background, masked, _) =
                            scene.material_modes[batch.material];
                        if blend != 0 || background {
                            continue;
                        }
                        // The map layer takes the surfaces the map's sun
                        // bake and visibility volume treat as walls: no
                        // water, sky or vertex-lit models.
                        if map_only
                            && scene.material_descriptors[batch.material].kind
                                != MaterialKind::Surface
                            && !(self.shadows.settings.is_some_and(|s| s.light_cubes)
                                && matches!(
                                    scene.material_descriptors[batch.material].kind,
                                    MaterialKind::Terrain
                                        | MaterialKind::VertexLit
                                        | MaterialKind::Metal
                                        | MaterialKind::Physical
                                        | MaterialKind::Unlit
                                ))
                        {
                            flush!();
                            continue;
                        }
                        if masked {
                            flush!();
                            bound.geometry(&mut pass, &scene.vertices, buffer, &scene.indices);
                            bound.pipeline(&mut pass, &pipelines[1]);
                            bound.material(&mut pass, &scene.materials[batch.material]);
                            triangles += u64::from(batch.indices.end - batch.indices.start) / 3
                                * u64::from(range.end - range.start);
                            pass.draw_indexed(
                                scene.index_range(&batch.indices),
                                scene.base_vertex,
                                range.clone(),
                            );
                            draws += 1;
                        } else if let Some(indices) =
                            run.as_mut().filter(|r| r.end == batch.indices.start)
                        {
                            indices.end = batch.indices.end;
                        } else {
                            flush!();
                            run = Some(batch.indices.clone());
                        }
                    }
                    flush!();
                }
                let mut batched = 0;
                if !pooled.is_empty() {
                    triangles += pooled
                        .iter()
                        .map(|(_, _, a)| u64::from(a.index_count) / 3)
                        .sum::<u64>();
                    pooled.sort_by(|a, b| a.0.cmp(b.0));
                    let args: Vec<_> = pooled.iter().map(|(_, _, a)| *a).collect();
                    let uploaded = self.upload_indirect(&args);
                    let mut start = 0;
                    while start < pooled.len() {
                        let (vertices, indices, _) = pooled[start];
                        let end = start
                            + pooled[start..]
                                .iter()
                                .take_while(|(v, _, _)| *v == vertices)
                                .count();
                        bound.geometry(&mut pass, vertices, &self.identity_instance, indices);
                        bound.pipeline(&mut pass, &pipelines[0]);
                        match &uploaded {
                            Some((buffer, offset)) => {
                                pass.multi_draw_indexed_indirect(
                                    buffer,
                                    offset + start as u64 * INDIRECT_ARGS_SIZE,
                                    (end - start) as u32,
                                );
                                draws += 1;
                            }
                            None => {
                                for (_, _, a) in &pooled[start..end] {
                                    pass.draw_indexed(
                                        a.first_index..a.first_index + a.index_count,
                                        a.base_vertex,
                                        0..1,
                                    );
                                    draws += 1;
                                }
                            }
                        }
                        batched += (end - start) as u32;
                        start = end;
                    }
                }
                let mut stats = self.stats.get();
                stats.shadow_draws += draws;
                stats.shadow_binds += bound.binds;
                stats.shadow_batched += batched;
                if sun {
                    stats.shadow_triangles += triangles;
                } else {
                    stats.lamp_triangles += triangles;
                }
                self.stats.set(stats);
            }
        }
        let mut stats = self.stats.get();
        stats.kept_cascades += kept_cascades;
        stats.kept_redraws += kept_redraws;
        self.stats.set(stats);
        if player {
            let label = if total_targets <= sun_targets {
                "sun shadows"
            } else {
                "lamp shadows"
            };
            self.mark(encoder, label);
        }
    }
    /// Clear starts a world frame; None loads existing color/depth for another
    /// scene pass. Native UI can render afterward with color LoadOp::Load.
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        scenes: &[&GpuScene],
        clear: Option<wgpu::Color>,
    ) {
        self.render_with_instances(encoder, color, depth, scenes, &[], clear);
    }
    /// Rigid objects share geometry/materials. Opaque groups use one instanced
    /// draw per mesh batch. Blended/fading objects are sorted with ordinary
    /// world batches using transformed centers, never just their model pivots.
    #[allow(clippy::too_many_arguments)] // same render attachments plus shared model groups
    pub fn render_with_instances(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        scenes: &[&GpuScene],
        instances: &[(&GpuScene, &GpuInstances)],
        clear: Option<wgpu::Color>,
    ) {
        self.render_world(
            encoder,
            WorldPass {
                view: 0,
                color,
                resolve: None,
                depth,
                viewport: None,
                clear,
                after_opaque: None,
                after_all: None,
            },
            scenes,
            instances,
        );
    }
    /// As `render_with_instances`, from any view, into part of an
    /// attachment, with surfaces drawn between opaque and blended geometry.
    /// Counts from views other than the player's go to the reflection stats.
    pub fn render_world(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: WorldPass<'_>,
        scenes: &[&GpuScene],
        instances: &[(&GpuScene, &GpuInstances)],
    ) {
        self.record_world(encoder, target, scenes, instances, None, false);
    }
    /// As [`Self::render_world`], but the pass ends once the opaque geometry
    /// (and `after_opaque`) is drawn, `between` records on the encoder (a
    /// pass that reads the finished opaque depth, such as ambient
    /// occlusion), and a second pass loads both attachments and draws the
    /// blended geometry and `after_all`, so `between` never touches them.
    pub fn render_world_split(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: WorldPass<'_>,
        scenes: &[&GpuScene],
        instances: &[(&GpuScene, &GpuInstances)],
        between: &mut dyn FnMut(&mut wgpu::CommandEncoder),
    ) {
        self.record_world(encoder, target, scenes, instances, Some(between), false);
    }
    fn build_occlusion_mask_pipelines(&self) {
        let mut pipelines = self.occlusion_mask_pipelines.borrow_mut();
        if !pipelines.is_empty() {
            return;
        }
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("occlusion exclusion mask"),
                bind_group_layouts: &[Some(&self.camera_layout), Some(&self.material_layout)],
                immediate_size: 0,
            });
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("occlusion exclusion mask"),
                source: wgpu::ShaderSource::Wgsl(
                    scene_shader_source(include_str!("scene.wgsl")).into(),
                ),
            });
        for double_sided in [false, true] {
            pipelines.push(
                self.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("occlusion exclusion mask"),
                        layout: Some(&layout),
                        vertex: wgpu::VertexState {
                            module: &shader,
                            entry_point: Some("vs_main"),
                            compilation_options: Default::default(),
                            buffers: &vertex_layouts(),
                        },
                        primitive: wgpu::PrimitiveState {
                            cull_mode: if double_sided {
                                None
                            } else {
                                Some(wgpu::Face::Back)
                            },
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: DEPTH_FORMAT,
                            depth_write_enabled: Some(false),
                            depth_compare: Some(wgpu::CompareFunction::Equal),
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: wgpu::MultisampleState {
                            count: self.samples,
                            ..Default::default()
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &shader,
                            entry_point: Some("fs_occlusion_mask"),
                            compilation_options: wgpu::PipelineCompilationOptions {
                                constants: &crate::color::output_constants(
                                    wgpu::TextureFormat::R8Unorm,
                                ),
                                ..Default::default()
                            },
                            targets: &[Some(wgpu::ColorTargetState {
                                format: wgpu::TextureFormat::R8Unorm,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        multiview_mask: None,
                        cache: None,
                    }),
            );
        }
    }
    /// Visible emissive surfaces excluded from AO. Loads the finished depth;
    /// never changes it, and follows the same instancing/culling/cut-out rules.
    pub fn render_occlusion_mask(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: WorldPass<'_>,
        scenes: &[&GpuScene],
        instances: &[(&GpuScene, &GpuInstances)],
    ) {
        self.build_occlusion_mask_pipelines();
        // Only scenes that can show an emissive surface draw; the pass still
        // begins (and clears the mask) with none.
        let scenes: Vec<&GpuScene> = scenes.iter().copied().filter(|s| s.emissive).collect();
        let instances: Vec<(&GpuScene, &GpuInstances)> = instances
            .iter()
            .copied()
            .filter(|(s, _)| s.emissive)
            .collect();
        self.record_world(encoder, target, &scenes, &instances, None, true);
    }
    #[allow(clippy::too_many_arguments)]
    fn record_world(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: WorldPass<'_>,
        scenes: &[&GpuScene],
        instances: &[(&GpuScene, &GpuInstances)],
        mut between: Option<&mut dyn FnMut(&mut wgpu::CommandEncoder)>,
        mask_only: bool,
    ) {
        if !mask_only
            && self
                .views
                .get(target.view)
                .is_some_and(|v| v.sky_on && !v.sky.prepared.get())
        {
            self.render_view_sky_exposure_with_moving(
                encoder,
                target.view,
                ShadowCasters {
                    scenes,
                    instances: &[],
                },
                ShadowCasters {
                    scenes: &[],
                    instances,
                },
            );
        }
        let Some(view) = self.views.get(target.view) else {
            return;
        };
        let WorldPass {
            color,
            resolve,
            depth,
            viewport,
            clear,
            mut after_opaque,
            after_all,
            ..
        } = target;
        struct Draw<'a> {
            scene: &'a GpuScene,
            batch: &'a MeshBatch,
            buffer: &'a wgpu::Buffer,
            range: Range<u32>,
            center: Vec3,
            blend: usize,
        }
        fn pipeline_of(d: &Draw<'_>) -> usize {
            let (_, double_sided, background, _, group) = d.scene.material_modes[d.batch.material];
            WorldPipelines::index(group, background, d.blend, double_sided)
        }
        /// What a pooled chunk batch binds; None for everything else.
        #[allow(clippy::type_complexity)]
        fn pooled_key<'a>(
            d: &Draw<'a>,
            identity: &wgpu::Buffer,
        ) -> Option<(usize, &'a wgpu::BindGroup, &'a wgpu::Buffer)> {
            (d.scene.slot.is_some() && d.range == (0..1) && d.buffer == identity).then(|| {
                (
                    pipeline_of(d),
                    &d.scene.materials[d.batch.material],
                    &d.scene.vertices,
                )
            })
        }
        let mut order = Vec::new();
        let mut stats = RenderStats::default();
        // Unbounded scenes (the map, characters) keep their order and come
        // first, as before; chunks follow nearest first so the depth test
        // rejects hidden fragments early, and each chunk's buffers bind once.
        let mut visible: Vec<(f32, &GpuScene)> = Vec::with_capacity(scenes.len());
        for &scene in scenes {
            let Some(bounds) = scene.bounds else {
                visible.push((f32::NEG_INFINITY, scene));
                continue;
            };
            if let Some(frustum) = &view.frustum
                && !aabb_visible(frustum, bounds)
            {
                stats.scenes_culled += 1;
                continue;
            }
            stats.scenes_drawn += 1;
            let nearest = view.eye.clamp(bounds.0, bounds.1);
            visible.push((nearest.distance_squared(view.eye), scene));
        }
        visible.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, whole) in visible {
            for scene in std::iter::once(whole).chain(whole.translucent.as_deref()) {
                for batch in &scene.batches {
                    if let (Some(zones), Some(zone)) = (&view.zones, batch.zone)
                        && !zones.contains(zone)
                    {
                        stats.zone_batches_culled += 1;
                        continue;
                    }
                    order.push(Draw {
                        scene,
                        batch,
                        buffer: &self.identity_instance,
                        range: 0..1,
                        center: Vec3::from(batch.center),
                        blend: scene.material_modes[batch.material].0,
                    });
                }
            }
        }
        for &(scene, instances) in instances {
            if instances.is_empty() {
                continue;
            }
            let all_opaque = matches!(instances.opaque.as_slice(), [run] if run.start == 0 && run.end == instances.len() as u32);
            // Opaque instance ranges already use one cheap draw: do not split
            // them or rebuild/upload geometry. Blended placements are sorted
            // separately, so reject offscreen ones before building those draws.
            let visibility = (scene.instance_cullable
                && scene.instance_bounds_revision
                    == scene
                        .sky_revision
                        .load(std::sync::atomic::Ordering::Relaxed))
            .then_some(())
            .and_then(|_| {
                let planes = view.frustum.as_ref()?;
                let (low, high) = scene.extent?;
                let center = (low + high) * 0.5;
                let half = (high - low) * 0.5;
                let needed = !all_opaque || scene.material_modes.iter().any(|m| m.0 != 0);
                needed.then(|| {
                    instances
                        .transforms
                        .iter()
                        .map(|instance| {
                            let transform = instance.transform;
                            let center = transform.transform_point3(center);
                            let half = transform.x_axis.truncate().abs() * half.x
                                + transform.y_axis.truncate().abs() * half.y
                                + transform.z_axis.truncate().abs() * half.z;
                            aabb_visible(planes, (center - half, center + half))
                        })
                        .collect::<Vec<_>>()
                })
            });
            for batch in &scene.batches {
                let blend = scene.material_modes[batch.material].0;
                if blend == 0 && all_opaque {
                    order.push(Draw {
                        scene,
                        batch,
                        buffer: &instances.buffer,
                        range: 0..instances.len() as u32,
                        center: Vec3::ZERO,
                        blend,
                    });
                } else {
                    for (i, transform) in instances.transforms.iter().enumerate() {
                        if transform.tint[3] == 0. {
                            continue;
                        }
                        let mode = scene.material_modes[batch.material];
                        if !mode.2
                            && scene.material_descriptors[batch.material].kind
                                != MaterialKind::Water
                            && visibility.as_ref().is_some_and(|seen| !seen[i])
                        {
                            stats.blended_draws_culled += 1;
                            stats.instance_triangles_culled +=
                                u64::from(batch.indices.end - batch.indices.start) / 3;
                            continue;
                        }
                        order.push(Draw {
                            scene,
                            batch,
                            buffer: &instances.buffer,
                            range: i as u32..i as u32 + 1,
                            center: transform
                                .transform
                                .transform_point3(Vec3::from(batch.center)),
                            blend: if transform.tint[3] < 1. && blend == 0 {
                                1
                            } else {
                                blend
                            },
                        });
                    }
                }
            }
        }
        order.retain(|d| {
            d.scene.vertex_count != 0
                && d.scene.index_count != 0
                && (!mask_only || (d.blend == 0 && !d.scene.material_modes[d.batch.material].2))
        });
        order.sort_by(|a, b| {
            let sky_a = a.scene.material_modes[a.batch.material].2;
            let sky_b = b.scene.material_modes[b.batch.material].2;
            if sky_a != sky_b {
                return sky_b.cmp(&sky_a);
            }
            if sky_a {
                return std::cmp::Ordering::Equal;
            } // authored sky/cloud/band order
            let aa = a.blend != 0;
            let ba = b.blend != 0;
            aa.cmp(&ba)
        });
        // Translucent draws go back to front; water surfaces sort as planes.
        let first = order
            .iter()
            .position(|d| d.blend != 0 && !d.scene.material_modes[d.batch.material].2)
            .unwrap_or(order.len());
        let translucent = order.split_off(first);
        // Opaque pooled chunk batches regroup by what they bind (nearest
        // first within a group), after everything else opaque, so each group
        // is one indirect multi-draw. Opaque order only matters for coplanar
        // faces, which already resolve arbitrarily between chunks.
        let identity = &self.identity_instance;
        let sky_end = order
            .iter()
            .position(|d| !d.scene.material_modes[d.batch.material].2)
            .unwrap_or(order.len());
        order[sky_end..].sort_by(|a, b| pooled_key(a, identity).cmp(&pooled_key(b, identity)));
        let keys: Vec<_> = translucent
            .iter()
            .map(|d| {
                (
                    d.center,
                    (d.scene.material_modes[d.batch.material].4 == 1).then_some(d.center.y),
                )
            })
            .collect();
        let mut translucent: Vec<_> = translucent.into_iter().map(Some).collect();
        order.extend(
            translucent_order(view.eye, &keys)
                .into_iter()
                .filter_map(|i| translucent[i].take()),
        );
        // Preserve the completed global transparency order, then combine only
        // adjacent ascending instance ranges of the exact same draw. Faded
        // scatter can otherwise submit thousands of identical one-instance
        // draws. An intervening object, different blend or reversed range must
        // stay separate; another view may require a different order.
        let mut compacted: Vec<Draw<'_>> = Vec::with_capacity(order.len());
        for draw in order {
            if let Some(previous) = compacted.last_mut()
                && std::ptr::eq(previous.scene, draw.scene)
                && std::ptr::eq(previous.batch, draw.batch)
                && previous.buffer == draw.buffer
                && previous.blend == draw.blend
                && previous.range.end == draw.range.start
            {
                previous.range.end = draw.range.end;
            } else {
                compacted.push(draw);
            }
        }
        let order = compacted;
        // Runs of pooled chunk batches that bind the same things become one
        // indirect multi-draw each; their arguments upload together.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut args = Vec::new();
        let mut i = 0;
        while i < order.len() {
            let key = pooled_key(&order[i], identity);
            let mut end = i + 1;
            if key.is_some() {
                while end < order.len() && pooled_key(&order[end], identity) == key {
                    end += 1;
                }
            }
            if end - i > 1 {
                for d in &order[i..end] {
                    args.push(wgpu::util::DrawIndexedIndirectArgs {
                        index_count: d.batch.indices.end - d.batch.indices.start,
                        instance_count: 1,
                        first_index: d.scene.first_index + d.batch.indices.start,
                        base_vertex: d.scene.base_vertex,
                        first_instance: 0,
                    });
                }
            }
            runs.push((i, end));
            i = end;
        }
        let uploaded = self.upload_indirect(&args);
        fn begin<'e>(
            encoder: &'e mut wgpu::CommandEncoder,
            (color, resolve, depth): (
                &wgpu::TextureView,
                Option<&wgpu::TextureView>,
                &wgpu::TextureView,
            ),
            clear: Option<wgpu::Color>,
            mask_only: bool,
            viewport: Option<[f32; 4]>,
            group: &wgpu::BindGroup,
        ) -> wgpu::RenderPass<'e> {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("persistent world scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if clear.is_some() && !mask_only {
                            wgpu::LoadOp::Clear(DEPTH_CLEAR)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some([x, y, w, h]) = viewport {
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
            }
            pass.set_bind_group(0, group, &[]);
            pass
        }
        let mask_pipelines = mask_only.then(|| self.occlusion_mask_pipelines.borrow());
        // A split pass resolves multisampled colour only in its second half.
        let first_resolve = if between.is_some() { None } else { resolve };
        let mut pass = begin(
            encoder,
            (color, first_resolve, depth),
            clear,
            mask_only,
            viewport,
            &view.group,
        );
        let mut bound = Bound::default();
        let mut binds = 0;
        let mut next_args = 0u64;
        // The first run of blended geometry; `after_opaque` records before it.
        let blended = runs
            .iter()
            .position(|(start, _)| {
                let d = &order[*start];
                d.blend != 0 && !d.scene.material_modes[d.batch.material].2
            })
            .unwrap_or(runs.len());
        for (i, (start, end)) in runs.into_iter().enumerate() {
            if i == blended
                && let Some(between) = between.take()
            {
                drop(pass);
                between(encoder);
                pass = begin(
                    encoder,
                    (color, resolve, depth),
                    None,
                    mask_only,
                    viewport,
                    &view.group,
                );
                binds += bound.binds;
                bound = Bound::default();
            }
            if i == blended
                && let Some(after_opaque) = after_opaque.take()
            {
                // Secondary-view images belong after the main view's AO:
                // its depth cannot describe the world inside a mirror or
                // portal. Still compose before transparent world geometry.
                after_opaque(&mut pass);
                binds += bound.binds;
                bound = Bound::default();
                pass.set_bind_group(0, &view.group, &[]);
            }
            let draw = &order[start];
            let (scene, batch) = (draw.scene, draw.batch);
            let pipeline = if mask_only {
                &mask_pipelines.as_ref().expect("mask pass")[pipeline_of(draw) % 2]
            } else if let Some(pipeline) =
                self.ready_pipeline(view.lighting_slot, pipeline_of(draw))
            {
                pipeline
            } else {
                // Still compiling on a worker: nothing is drawn with it until it is.
                if end - start > 1 {
                    next_args += (end - start) as u64;
                }
                continue;
            };
            bound.pipeline(&mut pass, pipeline);
            bound.material(&mut pass, &scene.materials[batch.material]);
            bound.geometry(&mut pass, &scene.vertices, draw.buffer, &scene.indices);
            for d in &order[start..end] {
                stats.translucent_draws += u32::from(d.blend != 0);
                let kind = d.scene.material_descriptors[d.batch.material].kind as usize;
                stats.kind_draws[kind.min(KIND_SLOTS - 1)] += 1;
                stats.triangles += u64::from(d.batch.indices.end - d.batch.indices.start) / 3
                    * u64::from(d.range.end - d.range.start);
            }
            match (&uploaded, end - start > 1) {
                (Some((buffer, offset)), true) => {
                    pass.multi_draw_indexed_indirect(
                        buffer,
                        offset + next_args * INDIRECT_ARGS_SIZE,
                        (end - start) as u32,
                    );
                    next_args += (end - start) as u64;
                    stats.draws += 1;
                    stats.batched += (end - start) as u32;
                }
                _ => {
                    // No queue for indirect arguments (a renderer used
                    // before `update_camera`): one draw each.
                    if end - start > 1 {
                        next_args += (end - start) as u64;
                    }
                    for d in &order[start..end] {
                        pass.draw_indexed(
                            d.scene.index_range(&d.batch.indices),
                            d.scene.base_vertex,
                            d.range.clone(),
                        );
                        stats.draws += 1;
                    }
                }
            }
        }
        if let Some(between) = between {
            drop(pass);
            between(encoder);
            pass = begin(
                encoder,
                (color, resolve, depth),
                None,
                mask_only,
                viewport,
                &view.group,
            );
        }
        if let Some(after_opaque) = after_opaque {
            after_opaque(&mut pass);
        }
        if let Some(after_all) = after_all {
            after_all(&mut pass);
        }
        drop(pass);
        if mask_only {
            return;
        }
        stats.binds += binds + bound.binds;
        let mut total = self.stats.get();
        if target.view == 0 {
            total.draws += stats.draws;
            total.binds += stats.binds;
            total.scenes_drawn += stats.scenes_drawn;
            total.scenes_culled += stats.scenes_culled;
            total.blended_draws_culled += stats.blended_draws_culled;
            total.instance_triangles_culled += stats.instance_triangles_culled;
            total.triangles += stats.triangles;
            total.translucent_draws += stats.translucent_draws;
            total.batched += stats.batched;
            for (all, one) in total.kind_draws.iter_mut().zip(stats.kind_draws) {
                *all += one;
            }
        } else {
            total.reflection_passes += 1;
            total.reflection_draws += stats.draws;
            total.reflection_scenes += stats.scenes_drawn;
            total.reflection_triangles += stats.triangles;
        }
        self.stats.set(total);
    }
}

/// Recreate only this attachment when the viewport changes.
pub fn create_depth(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    create_depth_samples(device, width, height, 1)
}
pub fn create_depth_samples(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    samples: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        // Sampled by the ambient occlusion pass once the world is drawn.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches shader edits (sun_shadows.wgsl included) that would otherwise
    // only fail at pipeline creation when the game starts.
    #[test]
    fn the_scene_shaders_validate() {
        use wgpu::naga;
        for variant in [
            include_str!("scene.wgsl"),
            include_str!("scene_original.wgsl"),
            include_str!("scene_specialized.wgsl"),
            include_str!("scene_original_specialized.wgsl"),
        ] {
            let module =
                naga::front::wgsl::parse_str(&super::scene_shader_source(variant)).expect("parses");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .expect("validates");
        }
    }

    fn shadow_test_vertex(position: [f32; 3]) -> SceneVertex {
        SceneVertex {
            position,
            ..bytemuck::Zeroable::zeroed()
        }
    }
    fn shadow_test_batch(range: Range<u32>, material: usize) -> MeshBatch {
        MeshBatch {
            indices: range,
            material,
            center: [0.0; 3],
            zone: None,
        }
    }
    // The modes `noted_modes` records: an opaque surface, a blended sea, a
    // sky-box background and a masked surface.
    fn shadow_test_modes() -> Vec<MaterialMode> {
        vec![
            (0, false, false, false, 0),
            (1, false, false, false, 1),
            (0, false, true, false, 0),
            (0, false, false, true, 0),
        ]
    }

    // The far pages fit their boxes to what the passes draw, so the extent
    // must skip exactly the batches they skip: blended and sky/cloud. A sky
    // box or a sea stretching the fits coarsens the pages' texels until
    // distant shadows smear away.
    #[test]
    fn the_shadow_extent_skips_what_no_shadow_pass_draws() {
        let vertices = vec![
            shadow_test_vertex([-1.0, 0.0, -1.0]),
            shadow_test_vertex([2.0, 3.0, 1.0]),
            shadow_test_vertex([-900.0, -50.0, -900.0]),
            shadow_test_vertex([900.0, 500.0, 900.0]),
            shadow_test_vertex([-1200.0, -10.0, -1200.0]),
            shadow_test_vertex([1200.0, 0.0, 1200.0]),
        ];
        let indices: Vec<u32> = (0..vertices.len() as u32).collect();
        let batches = vec![
            shadow_test_batch(0..2, 0),
            shadow_test_batch(2..4, 2),
            shadow_test_batch(4..6, 1),
        ];
        let modes = shadow_test_modes();
        let bricks = Some((Vec3::new(-1.2, -0.2, -1.2), Vec3::new(2.2, 3.2, 1.2)));
        assert_eq!(
            shadow_vertex_extent(&vertices, &indices, &batches, &modes),
            bricks
        );
        // Per batch the sky box and the sea hold nothing; their union is the
        // bricks alone.
        let per = batch_shadow_extents(&vertices, &indices, &batches, &modes);
        assert_eq!(per, vec![bricks, None, None]);
        assert_eq!(union_shadow_extents(&per), bricks);
        // A scene of nothing but sky and sea casts no shadow anywhere, so it
        // has no shadow extent and must not stretch anyone's fit.
        let only_sky_and_sea = vec![shadow_test_batch(2..4, 2), shadow_test_batch(4..6, 1)];
        assert_eq!(
            shadow_vertex_extent(&vertices, &indices, &only_sky_and_sea, &modes),
            None
        );
    }

    // Masked batches write depth through their alpha test - the shadow passes
    // draw them, so they cast and belong in the extent.
    #[test]
    fn masked_batches_stay_in_the_shadow_extent() {
        let vertices = vec![
            shadow_test_vertex([-4.0, 0.0, -4.0]),
            shadow_test_vertex([4.0, 8.0, 4.0]),
        ];
        let indices = vec![0, 1];
        let batch = shadow_test_batch(0..2, 3);
        let modes = shadow_test_modes();
        assert!(shadow_batch(&modes, &batch));
        assert_eq!(
            shadow_vertex_extent(&vertices, &indices, &[batch], &modes),
            Some((Vec3::new(-4.2, -0.2, -4.2), Vec3::new(4.2, 8.2, 4.2)))
        );
    }

    // A side with no extent (a sky-only map scene, a map without static
    // casters) must not erase the other's: the far fit would lose its whole
    // box and with it every distant shadow.
    #[test]
    fn union_bounds_keeps_the_side_that_is_there() {
        let a = Some((Vec3::splat(-1.0), Vec3::splat(1.0)));
        let b = Some((Vec3::new(0.5, 0.5, 0.5), Vec3::new(3.0, 2.0, 4.0)));
        assert_eq!(
            union_bounds(a, b),
            Some((Vec3::new(-1.0, -1.0, -1.0), Vec3::new(3.0, 2.0, 4.0)))
        );
        assert_eq!(union_bounds(a, None), a);
        assert_eq!(union_bounds(None, b), b);
        assert_eq!(union_bounds(None, None), None);
    }

    #[test]
    fn a_body_keeps_the_scene_sun_under_its_room_light_or_takes_a_zones_suns() {
        let at = SceneTransform::default();
        let room = ActorLight {
            ambient: [0.3, 0.2, 0.1],
            radius: 40.0,
            centre: [1.0, 2.0, 3.0],
            sun_first: 0,
            sun_count: 0,
            sun_mask: 0,
            scene_sun: true,
        };
        assert_eq!(
            at.record(KEEP_ALL, Some(room), [0.; 2]).light,
            [0.3, 0.2, 0.1, -1.0]
        );
        assert_eq!(
            at.record(KEEP_ALL, Some(room), [0.; 2]).reach,
            [40.0, 1.0, 2.0, 3.0]
        );
        let zone = ActorLight {
            scene_sun: false,
            sun_first: 2,
            sun_count: 3,
            sun_mask: 0b101,
            ..room
        };
        assert_eq!(
            at.record(KEEP_ALL, Some(zone), [0.; 2]).light,
            [0.3, 0.2, 0.1, 2.0 + 256.0 * 3.0 + 65536.0 * 5.0]
        );
        assert_eq!(
            at.record(KEEP_ALL, None, [0.; 2]).light,
            [0.0, 0.0, 0.0, -1.0]
        );
    }

    #[test]
    fn only_glow_bricks_and_unlit_materials_count_as_emissive() {
        let vertex = |fx: [f32; 4]| SceneVertex {
            position: [0.; 3],
            normal: [0., 1., 0.],
            uv: [0.; 2],
            lightmap_uv: [0.; 2],
            color: [1.; 4],
            fx,
        };
        let plain = vertex([0.; 4]);
        let glow = vertex(BrickFx::new(3, 0).unwrap().encode([1.; 3], 2, 3).unwrap());
        let pearl = vertex(BrickFx::new(1, 2).unwrap().encode([1.; 3], 3, 1).unwrap());
        let bricks = [Material::brick_overlay("brick", 0)];
        assert!(!emissive_geometry(&bricks, &[plain, pearl]));
        assert!(emissive_geometry(&bricks, &[plain, glow]));
        let mut unlit = Material::surface("unlit", 0, 0);
        unlit.kind = MaterialKind::Unlit;
        assert!(emissive_geometry(&[unlit], &[plain]));
        assert!(!emissive_geometry(
            &[Material::surface("wall", 0, 0)],
            &[plain]
        ));
    }

    #[test]
    fn the_lightmap_scale_is_one_until_set_and_refuses_nonsense() {
        let mut camera = Camera::default();
        assert_eq!(camera.lightmap[0], 1.0);
        camera.set_lightmap_scale(2.0);
        assert_eq!(camera.lightmap[0], 2.0);
        camera.set_lightmap_scale(f32::NAN);
        assert_eq!(camera.lightmap[0], 1.0);
        camera.set_lightmap_scale(-3.0);
        assert_eq!(camera.lightmap[0], 1.0);
        camera.set_lightmap_scale(1.0e6);
        assert_eq!(camera.lightmap[0], 16.0);
    }

    #[test]
    fn sky_ambient_is_off_unless_asked_and_never_adds_light() {
        let mut camera = Camera {
            sky_bands: [[[0.4, 0.6, 1.0, 1.0]; SKY_AZIMUTHS]; SKY_ELEVATIONS],
            ..Default::default()
        };
        camera.set_sky_ambient(false);
        assert_eq!(camera.shading, [0.0; 4]);
        camera.set_sky_ambient(true);
        assert_eq!(camera.shading[0], 1.0);
        let [_, r, g, b] = camera.shading;
        // Bluer than neutral, without raising any channel.
        assert!([r, g, b].iter().all(|c| (0.0..=1.0).contains(c)));
        assert!(b > r);
        // A black sky leaves the flat ambient.
        camera.sky_bands = Default::default();
        camera.set_sky_ambient(true);
        assert_eq!(camera.shading, [0.0; 4]);
    }

    #[test]
    fn shadowed_light_parameters_reject_tiny_or_equal_near_radii() {
        let mut light = crate::map_lighting::MapLight {
            position: [0.0; 3],
            color: [1.0; 3],
            inner: 0.0,
            outer: 1.0,
            channel: None,
        };
        for outer in [0.001, crate::shadow::LAMP_NEAR] {
            light.outer = outer;
            assert!(validate_light_parameters(&[light]).is_err());
        }
        light.outer = 1.0;
        assert!(validate_light_parameters(&[light]).is_ok());
    }

    #[test]
    fn shadowed_light_parameters_reject_finite_position_projection_overflow() {
        let light = crate::map_lighting::MapLight {
            position: [1e38, 0.0, 0.0],
            color: [1.0; 3],
            inner: 0.0,
            outer: 0.050001,
            channel: None,
        };
        assert!(light.position.iter().all(|value| value.is_finite()));
        assert!(crate::lighting_parameters::valid_radii(
            light.inner,
            light.outer
        ));
        assert!(validate_light_parameters(&[light]).is_err());
    }

    fn vertex(n: u32) -> SceneVertex {
        SceneVertex {
            position: [n as f32, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            lightmap_uv: [0.0; 2],
            color: [1.0; 4],
            fx: [0.0; 4],
        }
    }

    /// Three bricks of four vertices each; the middle one is translucent.
    fn three_bricks() -> SceneData {
        let mut data = SceneData::default();
        for brick in 0..3u32 {
            let first = brick * 4;
            data.vertices.extend((first..first + 4).map(vertex));
            let start = data.indices.len() as u32;
            data.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            data.batches.push(MeshBatch {
                zone: None,
                indices: start..data.indices.len() as u32,
                material: usize::from(brick == 1),
                center: [0.0; 3],
            });
        }
        data
    }

    #[test]
    fn split_parts_keep_each_bricks_vertices_together_and_findable() {
        let data = three_bricks();
        let parts = split_batches(&data, |b| b.material == 1);
        for part in &parts {
            // Every index still draws the vertex it drew before.
            let mut source = Vec::new();
            for (run, local) in &part.3 {
                for (k, v) in run.clone().enumerate() {
                    assert_eq!(
                        part.0[*local as usize + k].position,
                        data.vertices[v as usize].position
                    );
                    source.push(v);
                }
            }
            assert_eq!(source.len(), part.0.len(), "runs cover the part");
        }
        let (opaque, clear) = (&parts[0], &parts[1]);
        assert_eq!(opaque.0.len(), 8);
        assert_eq!(clear.0.len(), 4);
        // The last brick is found where the split put it, in one span.
        assert_eq!(local_spans(&opaque.3, 8, 8..12), vec![4..8]);
        assert!(local_spans(&clear.3, 4, 8..12).is_empty());
        assert_eq!(local_spans(&clear.3, 4, 4..8), vec![0..4]);
        // A scene with vertices of its own maps them to themselves.
        assert_eq!(local_spans(&[], 12, 4..8), vec![4..8]);
        assert_eq!(local_spans(&[], 12, 10..20), vec![10..12]);
        // Indices still form the same triangles.
        for part in &parts {
            for &i in &part.1 {
                assert!((i as usize) < part.0.len());
            }
        }
        assert_eq!(opaque.1[6..], [4, 5, 6, 4, 6, 7]);
    }
}
