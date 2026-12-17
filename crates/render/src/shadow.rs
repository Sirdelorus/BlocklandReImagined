//! Cascaded sun shadow maps. v20 drew per-shape projected shadows from
//! players, vehicles and items (quality from `setShadowResolution`), never
//! from bricks, and baked the map's own shadows into lightmaps. Here those
//! casters render into stabilized cascades instead; bricks are optional.
//! Each cascade fades into the next over the last part of its range, so the
//! step to coarser texels never shows as a line.
//!
//! Map geometry never casts. v20 lit bricks and players by the sun even
//! inside the Bedroom and Kitchen interiors, so map shadows on bricks would
//! darken nearly every indoor build (checked with Cottage and Town renders).
//! Lightmapped surfaces (which cannot separate their baked sun from other
//! light) darken by a bounded fixed share, as v20's projected shadows did.
//!
//! Bricks that do not cast (Brick Shadows off) still stop a shadow: they
//! render into a second, occluder depth map, and a caster's shadow is
//! dropped wherever an occluder lies between the caster and the receiving
//! surface. A player on a brick tower shades the tower top, not the floor
//! beneath it. Occluders write only past the caster along the sun (they
//! read the finished caster layer), so the map keeps the first surface
//! below the caster; a ceiling or overhang above the player would otherwise
//! hide the tower and let the shadow through.
//!
//! The map (interiors and terrain) is not an occluder either. Its shadows
//! are baked, as engines with baked static lighting treat static geometry
//! for movable casters: a beam or shelf between a build and a wall would
//! otherwise erase the build's shadow in the beam's silhouette while casting
//! none of its own, leaving lit cut-outs. Where the map really blocks the
//! sun, the receiver is in the map's shadow anyway, so the caster's shadow
//! continuing there is what a fully lit scene would show.
//!
//! PCSS Sun Shadows (`ShadowSettings::pcss`, off unless chosen): the shader
//! searches the caster layer around a receiver for blockers, takes the
//! average blocker's distance along the sun, and filters over a disc whose
//! radius grows with it (`PCSS_SUN_TAN`), so a shadow is sharp where its
//! caster touches the surface and soft far from it. The disc is rotated per
//! pixel, and the occluder rules above apply to every tap.
//!
//! Lamps: in the Unified lighting modes the nearest, strongest of a map's
//! recovered lights (`crate::map_lighting`) also cast live shadows, from a
//! cube of six perspective maps each, so a build on the Bedroom dresser or
//! a player by the Kitchen stove shades what the lamp lights. How many lamps
//! and how sharp follow the Shadow Quality setting. The same casters render
//! into them (the map's own lamp shadows are baked). The faces are tiles in
//! extra layers of the sun's map array, after the cascades' layers (a stage
//! may bind only 16 textures).
//!
//! Each lamp also keeps a coarse cube of the map's own surfaces (drawn once
//! when the lamp takes its slot), which says whether its light reaches a
//! point at all: on the map's surfaces, whose live lamp shadows take away
//! only light the lamp gave them, and on objects, which it lights. The map's
//! visibility volume is a few units coarse, and beside furniture its cells
//! can sit inside the geometry and hide a lamp from everything next to it
//! (the Bedroom desk lamp from a player on the dresser); it stays for the
//! lights without a shadow slot.
//!
//! The map's own sun shadows reach objects the same way the map's baked
//! sun reached its walls. In the Unified modes the map's opaque interior
//! surfaces render into a third layer per cascade (never a caster or an
//! occluder of the first two, so the map's baked look is untouched), which
//! only bricks, players, items and vehicles read: sun through a window
//! lands on a build with the same filtered edge as any live shadow, and an
//! object is sunlit exactly where the walls beside it are. That layer
//! reaches much farther toward the sun than the casters' (`MAP_REACH`):
//! the map is large and its walls stand far from the eye.
//!
//! Dynamic shades map surfaces and objects from the live sun, ambient and
//! recovered light parameters. Every recovered map light keeps a map-geometry
//! cube, populated 24 faces per frame. No legacy lightmap, visibility volume or
//! residual is sampled. Geometry changes invalidate the cubes. The nearest
//! quality-limited lamps additionally receive live brick and moving shadows;
//! sun cascades read current opaque map geometry including terrain and models.
//! Dynamic and Unified receivers blend their fitted sun shadows into the
//! view-independent far map. The far layer holds map geometry and casters
//! at lower texel density and is refreshed when their content or the sun moves.
//!
//! Bricks hardly ever move, so their lamp faces are kept: a face is drawn
//! again only when its lamp or view changes, or when the static chunks
//! inside it change (a brick placed or removed there shows in its shadow
//! the same frame), plus one face a frame in turn as a backstop. Players,
//! vehicles and items draw every frame into their own, coarser faces; a
//! receiver is lit by the lamp only where neither shades it.
//! Inside a million-brick build this keeps lamp shadows to a few percent.
use crate::far_tiles::{
    FAR_INDEX_SLOTS, FAR_PAGE_TEXELS, FarCell, FarIndexEntry, FarTiles, FarWant, MAX_FAR_PAGES,
    far_index_build,
};
use crate::map_lighting::MAX_LIGHTS;
use crate::scene::{FAR_DEPTH, NEAR_DEPTH};
use anyhow::{Result, ensure};
use glam::{Mat4, Vec3, Vec4};

pub const MAX_CASCADES: usize = 4;
/// Lamps that may cast live shadows at once (Best quality).
pub const MAX_LAMPS: usize = 4;
/// Cube faces, in the order the shader picks them: +X, -X, +Y, -Y, +Z, -Z.
const FACES: usize = 6;
/// Lamp shadows reach no nearer to their lamp than this.
pub(crate) const LAMP_NEAR: f32 = 0.05;
/// Lights reaching farther than this are the fit's broad fill (bounced
/// light spread over a room), not lamps: a shadow from one would be a long
/// smear across the room.
const LAMP_MAX_REACH: f32 = 200.0;
/// Extra texels each face covers past 90 degrees, so filter taps at a
/// face's edge stay inside it.
pub(crate) const LAMP_MARGIN_TEXELS: f32 = 3.0;
pub const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Cascade radii are multiples of this (world units).
const RADIUS_STEP: f32 = 0.25;
/// Relative rounding noise in a slice's measured radius as the camera
/// turns (it is 1e-4 at a 1000-unit far plane).
const RADIUS_NOISE: f32 = 1e-3;
/// Casters this far beyond a cascade toward the sun still cast into it.
pub(crate) const CASTER_REACH: f32 = 400.0;
/// Map surfaces this far beyond a cascade toward the sun still shade it
/// (the map layer): past the stock maps' extent.
const MAP_REACH: f32 = 10000.0;
/// The virtualized far coverage: a world-anchored grid of cells - fine for
/// static content, coarse for the ground (see `crate::far_tiles`) - each
/// resident cell holding one `FAR_PAGE_TEXELS`-square page packed as a tile
/// of the one far layer. A page fits its own cell, so distant shadows keep
/// a steady texel size everywhere instead of one whole-map fit coarsening
/// with the map's extent - and coverage can never move with the eye, because
/// a receiver's cell is a pure function of its position.
/// One page's world margin, in page texels: keeps the cell's extreme
/// surfaces off the page's edges and inside its depth range, room enough
/// for the receiver bias push that scales with the coarse texel.
const FAR_PAGE_MARGIN_TEXELS: f32 = 4.0;
/// The stride of one `FarPageEntry`, pinned to the WGSL `FarPage` struct in
/// `scene.wgsl`/`scene_original.wgsl`: cell, tile, matrix, texel, padding.
pub(crate) const FAR_PAGE_STRIDE: u64 = 96;
/// Caster uniform stride; dynamic offsets must be 256-byte aligned.
const CASTER_STRIDE: u64 = 256;
/// Caster uniform: light matrix, then the occluder gap (padded to a vec4).
const CASTER_SIZE: u64 = 80;
/// Views whose receivers read sun cascades of their own: the player's, then
/// each live mirror or window plane (`ShadowMaps::fit_view`). A plane's eye
/// can be anywhere (a window onto a far place), out of the player's reach.
pub const FITTED_VIEWS: usize = 1 + crate::reflection::ReflectionSettings::MAX_PLANES;
/// Receiver uniform stride per view; bound offsets must be 256-byte aligned.
const RECEIVER_STRIDE: u64 = (std::mem::size_of::<ShadowUniform>() as u64).div_ceil(256) * 256;
/// How wide the sun looks to PCSS: the tangent of its apparent half angle.
/// A shadow edge's half width is this times the distance between the caster
/// and the receiver along the sun. The real sun is 0.0047; this is several
/// times that, so softening shows at the scale of a Blockland build (a
/// blocker 10 units away blurs about 0.3 units) while contact stays sharp.
pub const PCSS_SUN_TAN: f32 = 0.03;
/// Occluders must lie this many world units past a caster to stop its
/// shadow, so the brick a player stands on still receives it.
const OCCLUDER_GAP: f32 = 0.1;
/// Caster slot of the first plane view's matrices: after the player's
/// cascades, lamp faces, map layers, map light cube faces and kept brick
/// layers.
const VIEW_SLOTS: usize =
    MAX_CASCADES * 3 + MAX_LAMPS * FACES + crate::map_lighting::MAX_LIGHTS * FACES;
/// Caster slot of the first far page's matrix, after every other slot (the
/// plane views' casters and map layers included). Each resident page draws
/// through a slot of its own - two writes to one slot before a submission
/// would leave the last one for every page's draws.
const FAR_SLOT: usize = VIEW_SLOTS + 2 * MAX_CASCADES * (FITTED_VIEWS - 1);
/// One entry of the receiver's far page table: the cell the page holds
/// (its grid level picks which grid the coordinates live on), its tile
/// rectangle in the far layer, the matrix its depth was drawn with, and the
/// world size of one of its texels. Exactly [`FAR_PAGE_STRIDE`] bytes,
/// mirrored by the WGSL `FarPage`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FarPageEntry {
    /// The grid cell `(x, z)` the page answers lookups for.
    pub cell: [i32; 2],
    /// The tile's origin in the far layer `(x, y)` and its texel size.
    pub tile: [u32; 2],
    /// The projection the page's depth was rendered under.
    pub matrix: [[f32; 4]; 4],
    /// The world size of one page texel.
    pub texel: f32,
    /// The cell's grid level (0 fine, 1 coarse).
    pub level: u32,
    /// Padding to the pinned stride.
    pub pad: [f32; 2],
}
const _: () = assert!(std::mem::size_of::<FarPageEntry>() == FAR_PAGE_STRIDE as usize);
/// One far page to draw this frame (`ShadowMaps::plan_far_pages`): the
/// slot it lives in, the cell it holds, its texel rectangle in the far
/// layer, the projection to draw it under, and the world size of one of
/// its texels.
pub struct FarDraw {
    pub slot: usize,
    pub cell: FarCell,
    pub tile: [u32; 3],
    pub matrix: Mat4,
    pub texel: f32,
}

/// Sun shadow quality: the number and square resolution of the fitted
/// cascades and their distance from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    pub cascades: u32,
    pub resolution: u32,
    pub distance: f32,
    /// Map lamps casting live shadows in the Unified lighting modes, and
    /// the square resolution of each of their six faces (a divisor of
    /// `resolution`: faces are tiles of the sun's map layers).
    pub lamps: u32,
    pub lamp_resolution: u32,
    /// Dynamic: every recovered map light keeps a geometry-derived cube.
    /// Map surfaces and objects both read it; no legacy visibility channel.
    /// Cached faces are rebuilt when map geometry or light parameters change.
    pub light_cubes: bool,
    /// Dynamic: the lights nearest the eye whose cube shadows keep their
    /// soft 3x3-texel edge; the rest take one 2x2 comparison, a harder edge
    /// that only shows far away. Every light stays shadowed at any quality.
    pub soft_cubes: u32,
    /// Percentage-closer soft shadows for the sun (the PCSS Sun Shadows
    /// option): the edge of a sun shadow widens with the distance from its
    /// caster to the surface it lands on, sharp at contact and soft far
    /// away, instead of one fixed-width filter. Costs several times the
    /// sun-shadow texture reads, so it is off unless chosen.
    pub pcss: bool,
}
impl ShadowSettings {
    pub const BEST: Self = Self {
        cascades: 4,
        resolution: 2048,
        distance: 320.0,
        lamps: 4,
        lamp_resolution: 1024,
        light_cubes: false,
        soft_cubes: 24,
        pcss: false,
    };
    pub const HIGH: Self = Self {
        cascades: 3,
        resolution: 2048,
        distance: 240.0,
        lamps: 2,
        lamp_resolution: 512,
        light_cubes: false,
        soft_cubes: 12,
        pcss: false,
    };
    pub const MEDIUM: Self = Self {
        cascades: 3,
        resolution: 1024,
        distance: 160.0,
        lamps: 1,
        lamp_resolution: 512,
        light_cubes: false,
        soft_cubes: 6,
        pcss: false,
    };
    pub const LOW: Self = Self {
        cascades: 2,
        resolution: 1024,
        distance: 100.0,
        lamps: 0,
        lamp_resolution: 256,
        light_cubes: false,
        soft_cubes: 3,
        pcss: false,
    };
    /// Faces of moving casters (players, vehicles, items): half the
    /// resolution of the kept brick faces.
    pub fn lamp_dynamic_resolution(&self) -> u32 {
        (self.lamp_resolution / 2).max(64)
    }
    /// Faces of `size` per row of a layer, and the layers all lamps' fill.
    fn tiles_of(&self, size: u32) -> u32 {
        (self.resolution / size.max(1)).max(1)
    }
    fn layers_of(&self, size: u32) -> u32 {
        let per_layer = self.tiles_of(size) * self.tiles_of(size);
        (self.lamps * FACES as u32).div_ceil(per_layer)
    }
    /// Each Dynamic map light face: moving-caster resolution, at least
    /// 256 (512 at Best). Finite MAX_LIGHTS x 6 faces in the shared atlas.
    pub fn cube_resolution(&self) -> u32 {
        self.lamp_dynamic_resolution().max(256).min(self.resolution)
    }
    /// The map lights' cubes' layers, after the lamps' (none unless
    /// `light_cubes`).
    pub fn cube_layers(&self) -> u32 {
        if !self.light_cubes {
            return 0;
        }
        let tiles = self.tiles_of(self.cube_resolution());
        (crate::map_lighting::MAX_LIGHTS as u32 * FACES as u32).div_ceil(tiles * tiles)
    }
    /// Map light `index / 6`'s cube face `index % 6`: layer and texel
    /// rectangle.
    pub(crate) fn cube_tile(&self, index: usize) -> (u32, [u32; 3]) {
        self.tile_in(
            self.cube_resolution(),
            self.cascade_layers() + self.lamp_layers(),
            index,
        )
    }
    /// Per cascade: casters, occluders and the map, before the lamps.
    pub fn cascade_layers(&self) -> u32 {
        self.cascades * 3
    }
    /// The view-independent sun map used past the fitted cascades.
    pub fn far_layer(&self) -> u32 {
        self.cascade_layers() + self.lamp_layers() + self.cube_layers()
    }
    pub fn far_layers(&self) -> u32 {
        1
    }
    /// Brick faces' layers, then moving casters' layers, then the map's.
    pub fn lamp_layers(&self) -> u32 {
        self.layers_of(self.lamp_resolution) + 2 * self.layers_of(self.lamp_dynamic_resolution())
    }
    fn tile_in(&self, size: u32, first_layer: u32, index: usize) -> (u32, [u32; 3]) {
        let tiles = self.tiles_of(size);
        let (layer, tile) = (
            index as u32 / (tiles * tiles),
            index as u32 % (tiles * tiles),
        );
        (
            first_layer + layer,
            [(tile % tiles) * size, (tile / tiles) * size, size],
        )
    }
    /// A lamp face's kept brick tile: layer and texel rectangle (x, y, size).
    pub(crate) fn lamp_tile(&self, index: usize) -> (u32, [u32; 3]) {
        self.tile_in(self.lamp_resolution, self.cascade_layers(), index)
    }
    /// A lamp face's moving-caster tile.
    pub(crate) fn lamp_dynamic_tile(&self, index: usize) -> (u32, [u32; 3]) {
        let first = self.cascade_layers() + self.layers_of(self.lamp_resolution);
        self.tile_in(self.lamp_dynamic_resolution(), first, index)
    }
    /// A lamp face's kept map tile, the size of a moving-caster tile: the
    /// map only tells whether the lamp reaches a point at all.
    pub(crate) fn lamp_map_tile(&self, index: usize) -> (u32, [u32; 3]) {
        let dynamic = self.lamp_dynamic_resolution();
        let first =
            self.cascade_layers() + self.layers_of(self.lamp_resolution) + self.layers_of(dynamic);
        self.tile_in(dynamic, first, index)
    }
    pub fn validate(&self, device: &wgpu::Device) -> Result<()> {
        ensure!(
            (1..=MAX_CASCADES as u32).contains(&self.cascades)
                && (256..=device.limits().max_texture_dimension_2d).contains(&self.resolution)
                && self.cascade_layers() <= device.limits().max_texture_array_layers
                && self.distance.is_finite()
                && (10.0..=2000.0).contains(&self.distance)
                && self.lamps <= MAX_LAMPS as u32
                && (self.lamps == 0
                    || ((64..=self.resolution).contains(&self.lamp_resolution)
                        && self.resolution.is_multiple_of(self.lamp_resolution)
                        && self
                            .resolution
                            .is_multiple_of(self.lamp_dynamic_resolution())))
                && self.resolution.is_multiple_of(self.cube_resolution())
                && self.cascade_layers()
                    + self.lamp_layers()
                    + self.cube_layers()
                    + self.far_layers()
                    <= device.limits().max_texture_array_layers,
            "Invalid shadow settings {self:?}"
        );
        Ok(())
    }
}

/// Receiver uniform: cascade matrices, far split distances, world size of
/// one texel per cascade, view forward + cascade count, and map resolution.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ShadowUniform {
    matrices: [[f32; 16]; MAX_CASCADES],
    splits: [f32; 4],
    texels: [f32; 4],
    forward_count: [f32; 4],
    params: [f32; 4],
    /// Shadow-map depth per world unit along the sun, per cascade.
    depth_scale: [f32; 4],
    /// The eye the cascades were fitted from: every view (a mirror's too)
    /// measures cascade distances from it.
    origin: [f32; 4],
    /// Per lamp slot, its six face matrices.
    lamp_faces: [[f32; 16]; MAX_LAMPS * FACES],
    /// Per shaded map light (as the shader indexes them), its lamp slot, or
    /// -1 without one.
    light_slots: [[f32; 4]; MAX_LIGHTS / 4],
    /// Lamps in use, face resolution, world texel size per unit of distance,
    /// and the eye distance lamp shadows fade out by.
    lamp_params: [f32; 4],
    /// Kept brick faces: first layer, faces per row, a face's share of a
    /// layer.
    lamp_atlas: [f32; 4],
    /// Moving casters' faces: the same, then their resolution.
    lamp_dynamic: [f32; 4],
    /// Per slot: lamp position and its shadow's reach.
    lamp_centers: [[f32; 4]; MAX_LAMPS],
    /// Per cascade, a caster depth `z` in the map layer is `z * map_scale +
    /// map_offset` (the map layer's longer reach toward the sun).
    map_scale: [f32; 4],
    map_offset: [f32; 4],
    /// x: 1 when the map layers (and the lamps' map faces) hold the map
    /// this frame; y: the lamps' first map layer (laid out as `lamp_dynamic`).
    map_params: [f32; 4],
    /// The virtualized far coverage (`ShadowSettings::far_layer`, whose
    /// layer holds the pages): x the resident pages this frame, y the layer
    /// they are packed in, z one map texel in map coordinates, w one page
    /// texel in page coordinates. Each page's cell, tile, matrix and world
    /// texel travel in the receiver's far page table (`FarPageEntry`), so
    /// no whole-map matrix rides the uniform any more.
    far_params: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Cascade {
    pub view_projection: Mat4,
    /// The same map, reaching `MAP_REACH` toward the sun (the map layer).
    pub map_view_projection: Mat4,
    /// Caster depth to map-layer depth: `z * scale + offset`.
    pub map_depth: [f32; 2],
    pub far: f32,
    pub texel: f32,
    pub depth_scale: f32,
    /// Half the map's width in world units (a multiple of `RADIUS_STEP`).
    pub radius: f32,
    /// Light space (`light_rotation`): the map's centre in whole texels,
    /// its half width in texels, and its depth range along the sun, near
    /// then far (world units; the view looks down -z, so depth is -z).
    pub center_texels: [i64; 2],
    pub half_texels: i64,
    pub depth_range: [f32; 2],
}

/// Light space for sun direction `sun` (normalized): x and y across the
/// sun, looking down -z along it. Cascades snap to texels in it.
pub(crate) fn light_rotation(sun: Vec3) -> Mat4 {
    let up = if sun.dot(Vec3::Y).abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    glam::camera::rh::view::look_to_mat4(Vec3::ZERO, sun, up)
}

/// Split the view from its near plane to `settings.distance` and fit each
/// slice with a texel-snapped sphere in light space, so cascades do not
/// shimmer as the camera turns or moves.
#[cfg(test)]
pub(crate) fn cascades(
    view_projection: Mat4,
    eye: Vec3,
    sun_direction: Vec3,
    settings: &ShadowSettings,
) -> Option<(Vec<Cascade>, Vec3)> {
    cascades_after(view_projection, eye, sun_direction, settings, &[])
}
/// `cascades`, keeping each cascade's radius from the `previous` frame's
/// while the slice still fits it (within rounding noise) and needs no less
/// than a step below it.
/// A slice's bounding sphere does not change as the camera turns, but the
/// corners it is measured from carry rounding noise, which would flip the
/// quantized radius (and so the texel size and grid) between two steps as
/// the camera turns: shimmering edges, and kept brick layers
/// (`crate::kept_shadows`) that no longer line up.
pub(crate) fn cascades_after(
    view_projection: Mat4,
    eye: Vec3,
    sun_direction: Vec3,
    settings: &ShadowSettings,
    previous: &[Cascade],
) -> Option<(Vec<Cascade>, Vec3)> {
    let sun = sun_direction.normalize_or_zero();
    let inverse = view_projection.inverse();
    if sun == Vec3::ZERO || !inverse.is_finite() {
        return None;
    }
    let corner = |x: f32, y: f32, z: f32| inverse.project_point3(Vec3::new(x, y, z));
    let far: Vec<Vec3> = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
        .iter()
        .map(|&(x, y)| corner(x, y, FAR_DEPTH))
        .collect();
    let near_center = corner(0.0, 0.0, NEAR_DEPTH);
    let far_center = corner(0.0, 0.0, FAR_DEPTH);
    let forward = (far_center - near_center).normalize_or_zero();
    let far_depth = (far_center - eye).dot(forward);
    let near_depth = (near_center - eye).dot(forward).max(0.01);
    if forward == Vec3::ZERO
        || far_depth.partial_cmp(&near_depth) != Some(std::cmp::Ordering::Greater)
    {
        return None;
    }
    let distance = settings.distance.min(far_depth);
    let count = settings.cascades as usize;
    // Practical split scheme: mostly logarithmic, partly uniform.
    let splits: Vec<f32> = (1..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            let log = near_depth * (distance / near_depth).powf(t);
            let uniform = near_depth + (distance - near_depth) * t;
            0.75 * log + 0.25 * uniform
        })
        .collect();
    let rotation = light_rotation(sun);
    // Each corner ray scaled by its own depth along the view: the far
    // corners come back from the inverse projection with rounding noise in
    // depth, which would otherwise skew the slice as the camera turns.
    let point_at = |ray: Vec3, depth: f32| eye + (ray - eye) * (depth / (ray - eye).dot(forward));
    let mut start = near_depth;
    let mut out = Vec::with_capacity(count);
    for split in splits {
        let slice: Vec<Vec3> = far
            .iter()
            .flat_map(|&ray| [point_at(ray, start), point_at(ray, split)])
            .collect();
        let center = slice.iter().copied().sum::<Vec3>() / slice.len() as f32;
        let radius = slice
            .iter()
            .map(|p| p.distance(center))
            .fold(0.0f32, f32::max);
        // Quantize the radius so the texel size (and snapping grid) is stable.
        let radius = match previous.get(out.len()).map(|c| c.radius) {
            Some(kept) if radius <= kept * (1.0 + RADIUS_NOISE) && radius > kept - RADIUS_STEP => {
                kept
            }
            _ => (radius / RADIUS_STEP).ceil() * RADIUS_STEP,
        };
        let texel = radius * 2.0 / settings.resolution as f32;
        let light = rotation.transform_point3(center);
        let (x, y) = (
            (light.x / texel).round() * texel,
            (light.y / texel).round() * texel,
        );
        // Right-handed view looks down -Z: depth along the sun is -z.
        let depth = -light.z;
        let projection = glam::camera::rh::proj::directx::orthographic(
            x - radius,
            x + radius,
            y - radius,
            y + radius,
            depth - radius - CASTER_REACH,
            depth + radius,
        );
        let map_projection = glam::camera::rh::proj::directx::orthographic(
            x - radius,
            x + radius,
            y - radius,
            y + radius,
            depth - radius - MAP_REACH,
            depth + radius,
        );
        let span = 2.0 * radius + CASTER_REACH;
        let map_span = 2.0 * radius + MAP_REACH;
        out.push(Cascade {
            view_projection: projection * rotation,
            map_view_projection: map_projection * rotation,
            map_depth: [span / map_span, (MAP_REACH - CASTER_REACH) / map_span],
            far: split,
            texel,
            depth_scale: 1.0 / (2.0 * radius + CASTER_REACH),
            radius,
            center_texels: [
                (light.x / texel).round() as i64,
                (light.y / texel).round() as i64,
            ],
            half_texels: i64::from(settings.resolution / 2),
            depth_range: [depth - radius - CASTER_REACH, depth + radius],
        });
        start = split;
    }
    Some((out, forward))
}

/// A map light that may cast lamp shadows (the shaded lights, in the order
/// the shader indexes them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LampLight {
    pub position: Vec3,
    pub color: Vec3,
    pub outer: f32,
}

/// A lamp chosen to cast this frame: its light and six face matrices.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lamp {
    pub light: usize,
    pub faces: [Mat4; FACES],
    /// Where the lamp stands and how far its shadow reaches.
    pub center: Vec3,
    pub reach: f32,
}

/// The lamps worth a shadow this frame: lights whose reach the view sees,
/// ranked by how much of their light reaches around the eye, past the map's
/// walls (`seen`: the share of the eye's surroundings the light reaches, so
/// a bulb shut inside its lamp shade never takes a slot from the light
/// falling on the player). Lamps already casting keep a lead, so the choice
/// does not flicker as the eye moves.
pub(crate) fn pick_lamps(
    lights: &[LampLight],
    eye: Vec3,
    budget: usize,
    previous: &[usize],
    in_view: impl Fn(Vec3, f32) -> bool,
    seen: impl Fn(usize) -> f32,
) -> Vec<usize> {
    let mut scored: Vec<(f32, usize)> = lights
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            (LAMP_NEAR..=LAMP_MAX_REACH).contains(&l.outer) && in_view(l.position, l.outer)
        })
        .filter_map(|(i, l)| {
            let brightness = l.color.dot(Vec3::new(0.2126, 0.7152, 0.0722));
            // Light near the eye: what the lamp gives the nearest things
            // the player looks at (the eye itself may sit past its reach).
            let reach = 1.0 - (l.position.distance(eye) - 8.0).max(0.0) / l.outer;
            let lead = if previous.contains(&i) { 1.5 } else { 1.0 };
            // The visibility volume is coarse (its cells can sit inside
            // furniture beside the eye), so a lamp it hides only ranks lower.
            let score = brightness * reach * lead * (0.25 + 0.75 * seen(i));
            (reach > 0.0 && score > 0.01).then_some((score, i))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(budget).map(|(_, i)| i).collect()
}

/// Dynamic: the lights whose cube shadows keep their soft edge this frame,
/// one bit per light in uniform order. The `soft` lights whose reach comes
/// nearest `eye` (any that reach it first, then the nearest centre) keep
/// it; with `soft` at or above the count, every light does.
pub fn soft_cube_mask(eye: Vec3, lights: &[Option<(Vec3, f32)>], soft: u32) -> u32 {
    let lights = &lights[..lights.len().min(MAX_LIGHTS)];
    let mut order: Vec<(f32, f32, usize)> = lights
        .iter()
        .enumerate()
        .filter_map(|(i, light)| {
            let (position, reach) = (*light)?;
            let distance = position.distance(eye);
            Some(((distance - reach).max(0.0), distance, i))
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    order
        .iter()
        .take(soft as usize)
        .fold(0, |mask, &(_, _, i)| mask | 1 << i)
}
/// Six perspective faces around `position` out to `outer`, each a little
/// wider than 90 degrees (see `LAMP_MARGIN_TEXELS`).
pub(crate) fn lamp_faces(position: Vec3, outer: f32, resolution: u32) -> [Mat4; FACES] {
    let half = 1.0 + 2.0 * LAMP_MARGIN_TEXELS / resolution as f32;
    let projection =
        glam::camera::rh::proj::directx::perspective(2.0 * half.atan(), 1.0, LAMP_NEAR, outer);
    let looks = [
        (Vec3::X, Vec3::NEG_Y),
        (Vec3::NEG_X, Vec3::NEG_Y),
        (Vec3::Y, Vec3::Z),
        (Vec3::NEG_Y, Vec3::NEG_Z),
        (Vec3::Z, Vec3::NEG_Y),
        (Vec3::NEG_Z, Vec3::NEG_Y),
    ];
    looks.map(|(forward, up)| {
        projection * glam::camera::rh::view::look_to_mat4(position, forward, up)
    })
}

/// Admission uses the same six-face construction as rendering, rather than a
/// coordinate envelope. All face axes are checked. Resolution changes only the
/// lateral margin (scale <= 1); the overflow-prone depth coefficients are the
/// same at every quality, so the standard cube faces cover that contract.
pub(crate) fn finite_lamp_faces(position: Vec3, outer: f32) -> bool {
    position.is_finite()
        && outer.is_finite()
        && outer > LAMP_NEAR
        && lamp_faces(position, outer, ShadowSettings::BEST.cube_resolution())
            .iter()
            .all(|face| face.to_cols_array().iter().all(|value| value.is_finite()))
}

/// Freshness is distinct from availability. A geometry change schedules new
/// faces but the previous runtime geometry cubes remain usable for the same
/// lamp projectors until their replacements are drawn. A source change has no
/// such history: its missing faces are explicitly unavailable.
#[derive(Default)]
struct CubeCache {
    key: Vec<usize>,
    projectors: Vec<Option<(Vec3, f32)>>,
    drawn: Vec<Option<Mat4>>,
    available: bool,
}
impl CubeCache {
    fn refresh(
        &mut self,
        settings: ShadowSettings,
        key: &[usize],
        lights: &[Option<(Vec3, f32)>],
        budget: usize,
    ) -> (Vec<(usize, usize, Mat4)>, bool) {
        if key.is_empty() {
            *self = Self::default();
            return (Vec::new(), false);
        }
        let lights = &lights[..lights.len().min(crate::map_lighting::MAX_LIGHTS)];
        if self.projectors.as_slice() != lights {
            self.drawn.clear();
            self.available = false;
            self.projectors = lights.to_vec();
        }
        if self.key.as_slice() != key {
            self.drawn.clear();
            self.key = key.to_vec();
        }
        self.drawn.resize(lights.len() * FACES, None);
        self.drawn.truncate(lights.len() * FACES);
        let mut stale = Vec::new();
        let mut fresh = true;
        for (light, cube) in lights.iter().enumerate() {
            let Some((position, reach)) = *cube else {
                continue;
            };
            let faces = lamp_faces(position, reach, settings.cube_resolution());
            for (face, matrix) in faces.iter().enumerate() {
                let index = light * FACES + face;
                if self.drawn[index] != Some(*matrix) {
                    if stale.len() < budget {
                        self.drawn[index] = Some(*matrix);
                        stale.push((light, face, *matrix));
                    } else {
                        fresh = false;
                    }
                }
            }
        }
        self.available |= fresh;
        (stale, self.available)
    }
}

/// The page fitting one grid cell: the cell's XZ square extruded through
/// the cell's Y range (what stands over it), squared so its texels are, and
/// the world size of one texel. A cell with no content yet still fits its
/// empty square, so a page never changes size with what it holds - only
/// with the sun and its neighbours' heights.
pub(crate) fn far_page_fit(cell: FarCell, y_range: Option<(f32, f32)>, sun: Vec3) -> (Mat4, f32) {
    let origin = cell.origin_xz();
    let (lo_x, lo_z) = (origin.x, origin.y);
    let (lo_y, hi_y) = y_range.unwrap_or((0.0, 0.0));
    let edge = cell.size();
    far_box_fit(
        (
            Vec3::new(lo_x, lo_y, lo_z),
            Vec3::new(lo_x + edge, hi_y, lo_z + edge),
        ),
        sun,
    )
}
/// The far coverage's reach box: the square light-space fit of `bounds` -
/// the union of the paged content's extents - with a page's margins. A
/// body inside it stays built: the pages rasterize only static geometry,
/// but the far coverage answers the receivers past the last cascade, and
/// the world-static box keeps those bodies from popping in and out of
/// being built at the far coverage's edge as the eye moves.
pub(crate) fn far_reach_fit(bounds: (Vec3, Vec3), sun: Vec3) -> Mat4 {
    far_box_fit(bounds, sun).0
}
/// The square light-space fit of one world box from `sun`: squared so its
/// texels are equal across both light axes, a margin of page texels off
/// every edge, and the depth range reaching [`CASTER_REACH`] toward the sun
/// so cross-box casters stay in range; and the world size of one texel.
fn far_box_fit(bounds: (Vec3, Vec3), sun: Vec3) -> (Mat4, f32) {
    let sun = sun.normalize_or_zero();
    let rotation = light_rotation(if sun == Vec3::ZERO { Vec3::NEG_Y } else { sun });
    let (lo, hi) = bounds;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let light = rotation.transform_point3(corner);
        min = min.min(light);
        max = max.max(light);
    }
    let centre = (min + max) * 0.5;
    // A margin of `FAR_PAGE_MARGIN_TEXELS` page texels off every edge,
    // solved with the half it widens (one texel is the half over 128), so
    // the cell's extreme surfaces stay off the page's edges and inside its
    // depth range - with room for the receiver bias push, which scales with
    // the coarse texel.
    let extent_half = ((max.x - min.x).max(max.y - min.y)) * 0.5;
    let half = extent_half * FAR_PAGE_TEXELS as f32
        / (FAR_PAGE_TEXELS as f32 - 2.0 * FAR_PAGE_MARGIN_TEXELS);
    let margin = half / (FAR_PAGE_TEXELS as f32 / (2.0 * FAR_PAGE_MARGIN_TEXELS));
    // Right-handed view looks down -Z: depth along the sun is -z.
    let projection = glam::camera::rh::proj::directx::orthographic(
        centre.x - half,
        centre.x + half,
        centre.y - half,
        centre.y + half,
        // Casters (bricks, players, vehicles) stand beyond a cell's own
        // surfaces: a tall build or a flyer can reach well toward the sun of
        // the cell's highest surface, and would be cut by the near plane and
        // missing from this page while still in the cascades - its distant
        // shadow then vanished at the hand off. Reach toward the sun as far
        // as the cascades' casters do.
        -max.z - margin - CASTER_REACH,
        -min.z + margin,
    );
    (projection * rotation, 2.0 * half / FAR_PAGE_TEXELS as f32)
}

/// Shadow map textures, uniforms and caster pipelines. Disabled shadows keep
/// a 1x1 map and a zero cascade count so receivers need no variant.
pub(crate) struct ShadowMaps {
    pub settings: Option<ShadowSettings>,
    pub array_view: wgpu::TextureView,
    pub layer_views: Vec<wgpu::TextureView>,
    pub comparison: wgpu::Sampler,
    /// Nearest sampling for gathering caster and occluder depths.
    pub point: wgpu::Sampler,
    pub receiver: wgpu::Buffer,
    caster: wgpu::Buffer,
    pub caster_group: wgpu::BindGroup,
    pub caster_layout: wgpu::BindGroupLayout,
    /// Per cascade: the caster group plus that cascade's caster depth, which
    /// occluders test against.
    pub occluder_groups: Vec<wgpu::BindGroup>,
    /// Opaque (depth only), alpha-masked and clip-plane-cut opaque caster
    /// pipelines.
    pub pipelines: [wgpu::RenderPipeline; 3],
    /// Opaque, alpha-masked and cut opaque occluder pipelines.
    pub occluder_pipelines: [wgpu::RenderPipeline; 3],
    pub cascades: Vec<Cascade>,
    /// The player's receiver uniform this frame, which every view starts
    /// from.
    player: ShadowUniform,
    /// Per live plane (view 1 and up): its own cascades, while it fits them
    /// this frame (kept from frame to frame as `cascades_after`'s previous).
    views: Vec<(bool, Vec<Cascade>)>,
    /// The sun direction the cascades were fitted to (normalized): the live
    /// sun, which the cascades track exactly - they refit and snap every
    /// frame anyway.
    pub sun: Vec3,
    /// The far grid's latched sun ([`crate::far_tiles::latch_far_sun`]):
    /// what the far pages are fitted to, stepping toward the live sun only
    /// in [`crate::far_tiles::FAR_SUN_LATCH_DEGREES`] increments so a day
    /// cycle cannot redraw every far page every frame.
    pub far_sun: Vec3,
    /// Bumped every time the latched far sun steps: the far pages'
    /// redraw-all signal (`crate::far_tiles::FarTiles::due`).
    sun_version: u64,
    /// Per slot, the lamp casting there (a lamp keeps its slot while it
    /// casts, so its kept faces stay valid).
    pub lamps: Vec<Option<Lamp>>,
    /// Per kept brick face: the matrix it was last drawn with.
    drawn: Vec<Option<Mat4>>,
    /// Per kept brick face: draw it this frame.
    pub stale: Vec<bool>,
    /// Per kept brick face: what it was last drawn from (`kept_casters`).
    kept_casters: std::cell::RefCell<Vec<Option<u64>>>,
    /// Per whole sun layer (casters, occluders, map; by layer index), what
    /// the player's view last drew into it (`render_view_shadows` skips a
    /// layer that would be drawn the same again).
    pub(crate) kept_layers: std::cell::RefCell<std::collections::HashMap<usize, u64>>,
    /// What the lamps' moving-caster tiles were last drawn from.
    pub(crate) dynamic_tiles: std::cell::Cell<Option<u64>>,
    /// Clears one tile of a layer (depth 1) before a kept face redraws.
    pub clear_pipeline: wgpu::RenderPipeline,
    /// Per lamp face: the matrix its kept map face was drawn with, and the
    /// map it was drawn from. The map never changes while it is loaded, so
    /// a map face is drawn only when its lamp takes a slot.
    map_faces: std::cell::RefCell<(Vec<usize>, Vec<Option<Mat4>>)>,
    /// Per map light face (Dynamic mode): the matrix its cube face was
    /// drawn with, and the map it was drawn from.
    cubes: std::cell::RefCell<CubeCache>,
    /// The virtualized far coverage: which cells hold pages and which owe a
    /// redraw (see `crate::far_tiles`).
    pub(crate) far_tiles: std::cell::RefCell<FarTiles>,
    /// The receiver's far page table: one [`FarPageEntry`] per slot of the
    /// tier's far layer, rewritten wholesale every planning frame;
    /// receivers find their cell's page through the index beside it.
    pub far_pages: wgpu::Buffer,
    /// The receiver's page-lookup index ([`crate::far_tiles`]): an
    /// open-addressing hash over the frame's drawn pages, rewritten
    /// wholesale beside the table every planning frame. Receivers probe
    /// it instead of scanning the table - the lookup v0.4.7's whole-map
    /// fit answered with one uniform read, which paging must not turn
    /// into a per-fragment scan of every resident page.
    pub far_index: wgpu::Buffer,
}
impl ShadowMaps {
    pub fn new(
        device: &wgpu::Device,
        settings: Option<ShadowSettings>,
        material_layout: &wgpu::BindGroupLayout,
        vertex_layouts: &[Option<wgpu::VertexBufferLayout<'_>>],
    ) -> Self {
        // Per cascade: caster depth, then (after all cascades) occluder
        // depth, then map depth, then the lamp faces' layers.
        let (size, layers) = settings.map_or((1, 3), |s| {
            (
                s.resolution,
                s.cascade_layers() + s.lamp_layers() + s.cube_layers() + s.far_layers(),
            )
        });
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun shadow maps"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHADOW_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layer_views: Vec<_> = (0..layers)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let comparison = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sun shadow comparison"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let point = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sun shadow depth gather"),
            ..Default::default()
        });
        use crate::BufferInit;
        let mut receivers = vec![0; (RECEIVER_STRIDE as usize) * FITTED_VIEWS];
        let disabled = ShadowUniform::zeroed_disabled();
        let uniform = bytemuck::bytes_of(&disabled);
        for region in receivers.chunks_exact_mut(RECEIVER_STRIDE as usize) {
            region[..uniform.len()].copy_from_slice(uniform);
        }
        let receiver = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sun shadow receiver uniform"),
            contents: &receivers,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        // One caster slot per far page: every resident page draws through
        // its own, never sharing the single slot a whole-map fit had.
        let caster = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sun shadow caster matrices"),
            size: CASTER_STRIDE * (FAR_SLOT + MAX_FAR_PAGES) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The receiver's far page table, wholesale-rewritten every planning
        // frame (see `FarPageEntry`).
        let far_pages = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sun shadow far pages"),
            size: FAR_PAGE_STRIDE * MAX_FAR_PAGES as u64,
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The receiver's page index, rebuilt beside the table every
        // planning frame (see `crate::far_tiles::far_index_build`).
        let far_index = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sun shadow far page index"),
            size: FAR_INDEX_SLOTS as u64 * std::mem::size_of::<FarIndexEntry>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let caster_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun shadow caster"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(CASTER_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let occluder_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun shadow occluder"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(CASTER_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let mask_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let caster_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sun shadow caster"),
            layout: &caster_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &caster,
                        offset: 0,
                        size: wgpu::BufferSize::new(CASTER_SIZE),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&mask_sampler),
                },
            ],
        });
        // Caster layers come first, so layer i is cascade i's caster depth.
        let cascade_count = settings.map_or(1, |s| s.cascades as usize);
        let occluder_groups = (0..cascade_count)
            .map(|cascade| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("sun shadow occluder"),
                    layout: &occluder_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &caster,
                                offset: 0,
                                size: wgpu::BufferSize::new(CASTER_SIZE),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&mask_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&layer_views[cascade]),
                        },
                    ],
                })
            })
            .collect();
        // Opaque casters need no material, so whole chunks draw without
        // rebinding; masked casters sample their material's alpha.
        let opaque_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun shadow casters"),
            bind_group_layouts: &[Some(&caster_layout)],
            immediate_size: 0,
        });
        let masked_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun shadow masked casters"),
            bind_group_layouts: &[Some(&caster_layout), Some(material_layout)],
            immediate_size: 0,
        });
        let occluder_opaque_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sun shadow occluders"),
                bind_group_layouts: &[Some(&occluder_layout)],
                immediate_size: 0,
            });
        let occluder_masked_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sun shadow masked occluders"),
                bind_group_layouts: &[Some(&occluder_layout), Some(material_layout)],
                immediate_size: 0,
            });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun shadow casters"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });
        let pipeline = |label: &str, layout: &wgpu::PipelineLayout, fragment: Option<&str>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: vertex_layouts,
                },
                // Single-sided map geometry must still block the sun.
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: SHADOW_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                fragment: fragment.map(|entry| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let clear_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lamp face clear"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let clear_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lamp face clear"),
            layout: Some(&clear_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_clear"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: SHADOW_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Self {
            settings,
            array_view,
            layer_views,
            comparison,
            point,
            receiver,
            caster,
            caster_group,
            caster_layout,
            occluder_groups,
            pipelines: [
                pipeline("sun shadow casters", &opaque_layout, None),
                pipeline(
                    "sun shadow masked casters",
                    &masked_layout,
                    Some("fs_masked"),
                ),
                pipeline("sun shadow cut casters", &opaque_layout, Some("fs_clipped")),
            ],
            occluder_pipelines: [
                pipeline(
                    "sun shadow occluders",
                    &occluder_opaque_layout,
                    Some("fs_occluder"),
                ),
                pipeline(
                    "sun shadow masked occluders",
                    &occluder_masked_layout,
                    Some("fs_occluder_masked"),
                ),
                pipeline(
                    "sun shadow cut occluders",
                    &occluder_opaque_layout,
                    Some("fs_occluder"),
                ),
            ],
            cascades: Vec::new(),
            player: ShadowUniform::zeroed_disabled(),
            views: vec![(false, Vec::new()); FITTED_VIEWS - 1],
            sun: Vec3::ZERO,
            far_sun: Vec3::ZERO,
            sun_version: 0,
            lamps: Vec::new(),
            drawn: Vec::new(),
            stale: Vec::new(),
            kept_casters: Default::default(),
            kept_layers: Default::default(),
            dynamic_tiles: Default::default(),
            clear_pipeline,
            map_faces: Default::default(),
            // The tier's page count: its far layer holds
            // `(resolution / FAR_PAGE_TEXELS)^2` tiles and never grows, so
            // lower qualities simply page less (16 at 1024, 64 at 2048).
            far_tiles: {
                let mut tiles = FarTiles::default();
                tiles.set_capacity(settings.map_or(MAX_FAR_PAGES, |s| {
                    let tiles = s.tiles_of(FAR_PAGE_TEXELS) as usize;
                    (tiles * tiles).clamp(1, MAX_FAR_PAGES)
                }));
                std::cell::RefCell::new(tiles)
            },
            far_pages,
            far_index,
            cubes: Default::default(),
        }
    }
    /// Fit cascades to this frame's camera, pick the lamps that cast (from
    /// `lamps`; none outside the Unified modes) and upload caster/receiver
    /// data.
    pub fn update(
        &mut self,
        queue: &wgpu::Queue,
        view_projection: Mat4,
        eye: Vec3,
        sun: Vec3,
        lamps: &[LampLight],
        seen: &[f32],
    ) {
        let fitted = self.settings.and_then(|settings| {
            cascades_after(view_projection, eye, sun, &settings, &self.cascades)
        });
        let mut uniform = ShadowUniform::zeroed_disabled();
        self.cascades.clear();
        let sun = sun.normalize_or_zero();
        // Bit-exact, so no sub-ulp drift leaks into a redraw.
        if sun.to_array().map(f32::to_bits) != self.sun.to_array().map(f32::to_bits) {
            self.sun = sun;
            // The far grid's sun latches instead of tracking: a day cycle
            // turns the sun every frame, and a bit-exact version bump per
            // frame would redraw every resident far page every frame -
            // emptying the cache exactly when it should pay off. The latch
            // steps to the live sun once it has moved a whole
            // [`crate::far_tiles::FAR_SUN_LATCH_DEGREES`] from it, and each
            // step redraws every page at once (pages drawn under different
            // suns would seam where they meet).
            let latched = crate::far_tiles::latch_far_sun(self.far_sun, sun);
            if latched.to_array().map(f32::to_bits) != self.far_sun.to_array().map(f32::to_bits) {
                self.sun_version += 1;
                self.far_sun = latched;
            }
        }
        if let (Some(settings), Some((cascades, forward))) = (self.settings, fitted) {
            self.write_cascades(queue, 0, &mut uniform, &settings, &cascades, forward, eye);
            self.cascades = cascades;
        }
        let previous: Vec<usize> = self.lamps.iter().flatten().map(|l| l.light).collect();
        let mut slots: Vec<Option<Lamp>> = Vec::new();
        self.stale.clear();
        if let Some(settings) = self.settings.filter(|s| s.lamps > 0) {
            let count = settings.lamps as usize;
            let planes = crate::scene::frustum_planes(view_projection);
            let in_view = |center: Vec3, radius: f32| {
                planes.iter().all(|p| {
                    let normal = p.truncate();
                    normal.dot(center) + p.w >= -radius * normal.length()
                })
            };
            let picked = pick_lamps(lamps, eye, count, &previous, in_view, |i| {
                seen.get(i).copied().unwrap_or(1.0)
            });
            // Lamps that stay keep their slots (and kept faces); new ones
            // take the free slots.
            let mut next: Vec<Option<usize>> = (0..count)
                .map(|slot| {
                    self.lamps
                        .get(slot)
                        .copied()
                        .flatten()
                        .map(|l| l.light)
                        .filter(|light| picked.contains(light))
                })
                .collect();
            for light in picked {
                if !next.contains(&Some(light))
                    && let Some(free) = next.iter_mut().find(|s| s.is_none())
                {
                    *free = Some(light);
                }
            }
            let dynamic = settings.lamp_dynamic_resolution();
            slots = next
                .iter()
                .map(|slot| {
                    slot.map(|light| {
                        let l = lamps[light];
                        Lamp {
                            light,
                            faces: lamp_faces(l.position, l.outer, dynamic),
                            center: l.position,
                            reach: l.outer,
                        }
                    })
                })
                .collect();
            self.drawn.resize(count * FACES, None);
            self.stale = vec![false; count * FACES];
            for (slot, lamp) in slots.iter().enumerate() {
                let Some(lamp) = lamp else {
                    self.drawn[slot * FACES..(slot + 1) * FACES].fill(None);
                    continue;
                };
                let l = lamps[lamp.light];
                for (face, matrix) in lamp.faces.iter().enumerate() {
                    let index = slot * FACES + face;
                    uniform.lamp_faces[index] = matrix.to_cols_array();
                    let mut caster = [0.0f32; 20];
                    caster[..16].copy_from_slice(&matrix.to_cols_array());
                    queue.write_buffer(
                        &self.caster,
                        Self::lamp_offset(slot, face) as u64,
                        bytemuck::bytes_of(&caster),
                    );
                    if self.drawn[index] != Some(*matrix) {
                        self.stale[index] = true;
                        self.drawn[index] = Some(*matrix);
                    }
                }
                uniform.light_slots[lamp.light / 4][lamp.light % 4] = slot as f32;
                uniform.lamp_centers[slot] = l.position.extend(l.outer).to_array();
            }
            let half = 1.0 + 2.0 * LAMP_MARGIN_TEXELS / dynamic as f32;
            uniform.lamp_atlas = [
                settings.cascade_layers() as f32,
                settings.tiles_of(settings.lamp_resolution) as f32,
                settings.lamp_resolution as f32 / settings.resolution as f32,
                0.0,
            ];
            uniform.lamp_dynamic = [
                settings.lamp_dynamic_tile(0).0 as f32,
                settings.tiles_of(dynamic) as f32,
                dynamic as f32 / settings.resolution as f32,
                dynamic as f32,
            ];
            uniform.lamp_params = [
                count as f32,
                settings.lamp_resolution as f32,
                2.0 * half / dynamic as f32,
                settings.distance,
            ];
            uniform.origin = eye.extend(1.0).to_array();
        }
        self.lamps = slots;
        // Every view reads the player's shadows until it fits its own.
        for view in 0..FITTED_VIEWS {
            queue.write_buffer(
                &self.receiver,
                view as u64 * RECEIVER_STRIDE,
                bytemuck::bytes_of(&uniform),
            );
        }
        for (fitted, _) in &mut self.views {
            *fitted = false;
        }
        self.player = uniform;
    }
    /// The sun's part of `uniform` and the casters' matrices for `view`'s
    /// `cascades`, split along `forward` from `eye`.
    #[allow(clippy::too_many_arguments)]
    fn write_cascades(
        &self,
        queue: &wgpu::Queue,
        view: usize,
        uniform: &mut ShadowUniform,
        settings: &ShadowSettings,
        cascades: &[Cascade],
        forward: Vec3,
        eye: Vec3,
    ) {
        for (i, cascade) in cascades.iter().enumerate() {
            uniform.matrices[i] = cascade.view_projection.to_cols_array();
            uniform.splits[i] = cascade.far;
            uniform.texels[i] = cascade.texel;
            uniform.depth_scale[i] = cascade.depth_scale;
            let mut caster = [0.0f32; 20];
            caster[..16].copy_from_slice(&cascade.view_projection.to_cols_array());
            caster[16] = OCCLUDER_GAP * cascade.depth_scale;
            queue.write_buffer(
                &self.caster,
                Self::caster_offset(view, i) as u64,
                bytemuck::bytes_of(&caster),
            );
            caster[..16].copy_from_slice(&cascade.map_view_projection.to_cols_array());
            caster[16] = 0.0;
            queue.write_buffer(
                &self.caster,
                Self::map_offset(view, i) as u64,
                bytemuck::bytes_of(&caster),
            );
            uniform.map_scale[i] = cascade.map_depth[0];
            uniform.map_offset[i] = cascade.map_depth[1];
        }
        uniform.forward_count = forward.extend(cascades.len() as f32).to_array();
        uniform.origin = eye.extend(1.0).to_array();
        // z: 1 for PCSS sun shadows; w: the sun's apparent size for them.
        uniform.params = [
            settings.cascades as f32,
            settings.resolution as f32,
            f32::from(u8::from(settings.pcss)),
            PCSS_SUN_TAN,
        ];
    }
    /// Fit cascades of `view`'s own (a live plane, after `update`) to its
    /// camera, for receivers it draws: what it shows lies outside the
    /// player's frustum. Lamps stay the player's. False when `view` cannot have its
    /// own (shadows off, or not a plane), and it reads the player's.
    pub fn fit_view(
        &mut self,
        queue: &wgpu::Queue,
        view: usize,
        view_projection: Mat4,
        eye: Vec3,
    ) -> bool {
        let (Some(settings), Some(index)) = (self.settings, view.checked_sub(1)) else {
            return false;
        };
        let Some((_, previous)) = self.views.get(index) else {
            return false;
        };
        let Some((cascades, forward)) =
            cascades_after(view_projection, eye, self.sun, &settings, previous)
        else {
            return false;
        };
        let mut uniform = self.player;
        self.write_cascades(
            queue,
            view,
            &mut uniform,
            &settings,
            &cascades,
            forward,
            eye,
        );
        queue.write_buffer(
            &self.receiver,
            view as u64 * RECEIVER_STRIDE,
            bytemuck::bytes_of(&uniform),
        );
        self.views[index] = (true, cascades);
        true
    }
    /// The cascades `view` draws its own sun shadows into: the player's for
    /// view 0, a plane's while it fits its own this frame.
    pub fn view_cascades(&self, view: usize) -> Option<&[Cascade]> {
        match view.checked_sub(1) {
            None => Some(&self.cascades),
            Some(index) => match self.views.get(index) {
                Some((true, cascades)) => Some(cascades),
                _ => None,
            },
        }
    }
    /// Every view's sun cascades this frame: the player's, then each plane
    /// fitting its own.
    pub(crate) fn every_cascade(&self) -> impl Iterator<Item = &Cascade> {
        self.cascades.iter().chain(
            self.views
                .iter()
                .filter(|(fitted, _)| *fitted)
                .flat_map(|(_, cascades)| cascades),
        )
    }
    /// `view`'s receiver uniform (views past the planes read the player's).
    pub fn receiver_binding(&self, view: usize) -> wgpu::BindingResource<'_> {
        let region = if view < FITTED_VIEWS { view } else { 0 };
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.receiver,
            offset: region as u64 * RECEIVER_STRIDE,
            size: wgpu::BufferSize::new(std::mem::size_of::<ShadowUniform>() as u64),
        })
    }
    /// Caster matrices: the player's cascades first; a plane's own after
    /// the kept brick layers' (`kept_offset`), casters then map layers.
    fn view_slot(view: usize) -> usize {
        VIEW_SLOTS + (view - 1) * 2 * MAX_CASCADES
    }
    pub fn caster_offset(view: usize, cascade: usize) -> u32 {
        let slot = match view {
            0 => cascade,
            _ => Self::view_slot(view) + cascade,
        };
        (slot as u64 * CASTER_STRIDE) as u32
    }
    /// A lamp face's caster matrix, after the cascades'.
    pub fn lamp_offset(slot: usize, face: usize) -> u32 {
        ((MAX_CASCADES + slot * FACES + face) as u64 * CASTER_STRIDE) as u32
    }
    /// A cascade's map-layer matrix, after the lamps' (a plane's after its
    /// casters').
    pub fn map_offset(view: usize, cascade: usize) -> u32 {
        let slot = match view {
            0 => MAX_CASCADES + MAX_LAMPS * FACES + cascade,
            _ => Self::view_slot(view) + MAX_CASCADES + cascade,
        };
        (slot as u64 * CASTER_STRIDE) as u32
    }
    /// A map light's cube face matrix, after the map layers'.
    pub fn cube_offset(light: usize, face: usize) -> u32 {
        ((MAX_CASCADES * 2 + MAX_LAMPS * FACES + light * FACES + face) as u64 * CASTER_STRIDE)
            as u32
    }
    /// Far page `page`'s matrix, after every other slot: one slot per page.
    pub fn far_offset(page: usize) -> u32 {
        ((FAR_SLOT + page) as u64 * CASTER_STRIDE) as u32
    }
    /// Writes a map light's cube face matrix for its draw.
    pub fn set_cube_matrix(&self, queue: &wgpu::Queue, light: usize, face: usize, matrix: Mat4) {
        let mut caster = [0.0f32; 20];
        caster[..16].copy_from_slice(&matrix.to_cols_array());
        queue.write_buffer(
            &self.caster,
            Self::cube_offset(light, face) as u64,
            bytemuck::bytes_of(&caster),
        );
    }
    /// The cascades' square resolution (1 while shadows are off).
    pub fn resolution(&self) -> u32 {
        self.settings.map_or(1, |s| s.resolution)
    }
    /// A cascade's kept brick layer matrix (`crate::kept_shadows`), after
    /// the map lights' cube faces.
    pub fn kept_offset(cascade: usize) -> u32 {
        ((MAX_CASCADES * 2 + MAX_LAMPS * FACES + crate::map_lighting::MAX_LIGHTS * FACES + cascade)
            as u64
            * CASTER_STRIDE) as u32
    }
    /// Writes a kept brick layer's matrix for its draws.
    pub fn set_kept_matrix(&self, queue: &wgpu::Queue, cascade: usize, matrix: Mat4) {
        let mut caster = [0.0f32; 20];
        caster[..16].copy_from_slice(&matrix.to_cols_array());
        queue.write_buffer(
            &self.caster,
            Self::kept_offset(cascade) as u64,
            bytemuck::bytes_of(&caster),
        );
    }
    /// Marks whether the map layers hold the map this frame (written after
    /// `update`, before the frame is submitted).
    pub fn set_map_drawn(&self, queue: &wgpu::Queue, drawn: bool) {
        let first = self.settings.map_or(0, |s| s.lamp_map_tile(0).0);
        let flag = [f32::from(u8::from(drawn)), first as f32, 0.0, 0.0];
        for view in 0..FITTED_VIEWS {
            queue.write_buffer(
                &self.receiver,
                view as u64 * RECEIVER_STRIDE
                    + std::mem::offset_of!(ShadowUniform, map_params) as u64,
                bytemuck::bytes_of(&flag),
            );
        }
    }
}
impl ShadowMaps {
    /// The lamp faces whose map tile must be drawn this frame from `map`
    /// (identified by `key`), marking them drawn; with no map, forgets them
    /// all.
    pub fn stale_map_faces(&self, key: &[usize]) -> Vec<usize> {
        let mut state = self.map_faces.borrow_mut();
        let (drawn_key, drawn) = &mut *state;
        if key.is_empty() || drawn_key.as_slice() != key {
            drawn.clear();
            *drawn_key = key.to_vec();
        }
        if key.is_empty() {
            return Vec::new();
        }
        drawn.resize(MAX_LAMPS * FACES, None);
        let mut stale = Vec::new();
        for (slot, lamp) in self.lamps.iter().enumerate() {
            let Some(lamp) = lamp else { continue };
            for (face, matrix) in lamp.faces.iter().enumerate() {
                let index = slot * FACES + face;
                if drawn[index] != Some(*matrix) {
                    drawn[index] = Some(*matrix);
                    stale.push(index);
                }
            }
        }
        stale
    }
    /// Whether kept brick face `index` must be drawn this frame: it is
    /// stale (a new lamp or a moved face), or the static
    /// casters inside it (identified by `casters`, from the chunks' own
    /// geometry) differ from those it was drawn with: a brick placed or
    /// removed there reaches the lamp's shadow the same frame. Marks the
    /// face drawn with them when it is.
    pub fn kept_face_due(&self, index: usize, casters: u64) -> bool {
        let mut drawn = self.kept_casters.borrow_mut();
        if drawn.len() <= index {
            drawn.resize(index + 1, None);
        }
        let due = self.stale.get(index).copied().unwrap_or(true) || drawn[index] != Some(casters);
        if due {
            drawn[index] = Some(casters);
        }
        due
    }
    /// Forgets the drawn map faces (a new map or new map lighting).
    pub fn forget_map_faces(&self) {
        self.map_faces.borrow_mut().1.clear();
        *self.cubes.borrow_mut() = CubeCache::default();
        self.far_tiles.borrow_mut().reset();
    }
    /// Plans this frame's far pages: assigns the wanted cells (priority,
    /// then distance from the eye), redraws the due ones - every one when
    /// the latched sun stepped, at most
    /// [`crate::far_tiles::FAR_REDRAW_BUDGET`] nearest first otherwise -
    /// fits each redrawn page to its cell, writes its
    /// matrix to the page's own caster slot, and refreshes the receiver's
    /// page table when the drawn entries change. Returns the pages to
    /// draw this frame; a page mid-queue keeps answering lookups under the
    /// matrix its depth was rendered with until its redraw lands.
    pub fn plan_far_pages(
        &self,
        queue: &wgpu::Queue,
        eye: Vec3,
        wanted: &[FarWant],
        cell_version: impl Fn(FarCell) -> u64,
        y_range: impl Fn(FarCell) -> Option<(f32, f32)>,
    ) -> Vec<FarDraw> {
        let Some(settings) = self.settings else {
            return Vec::new();
        };
        let mut tiles = self.far_tiles.borrow_mut();
        let previous = tiles.drawn().count();
        tiles.assign(eye, wanted);
        let due = tiles.due(
            eye,
            self.sun_version,
            cell_version,
            crate::far_tiles::FAR_REDRAW_BUDGET,
        );
        // Assignment only removes drawn entries. Only mark_drawn below
        // can add or replace one. With neither event, both GPU tables
        // still match. The per-view uniform is refreshed every frame.
        if due.is_empty() && tiles.drawn().count() == previous {
            self.set_far_params(queue, previous);
            return Vec::new();
        }
        let mut draws = Vec::with_capacity(due.len());
        for &(slot, cell) in &due {
            let (matrix, texel) = far_page_fit(cell, y_range(cell), self.far_sun);
            // The page draws through a caster slot of its own: two pages
            // sharing one slot would leave the last write for every page's
            // draws (the buffer applies writes in submission order).
            let mut caster = [0.0f32; 20];
            caster[..16].copy_from_slice(&matrix.to_cols_array());
            queue.write_buffer(
                &self.caster,
                u64::from(Self::far_offset(slot)),
                bytemuck::bytes_of(&caster),
            );
            tiles.mark_drawn(slot, (matrix, texel));
            let (_, tile) = settings.tile_in(FAR_PAGE_TEXELS, settings.far_layer(), slot);
            draws.push(FarDraw {
                slot,
                cell,
                tile,
                matrix,
                texel,
            });
        }
        // The receiver's page table: every drawn page, the fine tier's first
        // in slot order, then the coarse tier's. Receivers reach a page
        // through the lookup index built beside it, keyed by the cell -
        // the order no longer decides an answer, the fine tier's head
        // position is only a stable layout. The count (`far_params.x`)
        // still guards the receiver's reads: past it nothing is written
        // nor read.
        let mut table: Vec<FarPageEntry> = Vec::with_capacity(MAX_FAR_PAGES);
        for level in [crate::far_tiles::FAR_FINE, crate::far_tiles::FAR_COARSE] {
            for (slot, cell, matrix, texel) in tiles.drawn() {
                if cell.level != level {
                    continue;
                }
                let (_, tile) = settings.tile_in(FAR_PAGE_TEXELS, settings.far_layer(), slot);
                table.push(FarPageEntry {
                    cell: [cell.x, cell.z],
                    tile: [tile[0], tile[1]],
                    // Column-major, one column per inner array: matches the
                    // WGSL `mat4x4<f32>` the receiver reads back.
                    matrix: matrix.to_cols_array_2d(),
                    texel,
                    level: level as u32,
                    pad: [0.0; 2],
                });
            }
        }
        drop(tiles);
        queue.write_buffer(&self.far_pages, 0, bytemuck::cast_slice(&table));
        // The lookup index beside it: the table's position of every drawn
        // page keyed by the cell it answers, so a receiver probes straight
        // to its page instead of scanning the table (see `far_tiles`).
        // Empty when nothing is drawn - the index empties with it.
        let keys: Vec<(i32, i32, u32, u32)> = table
            .iter()
            .enumerate()
            .map(|(i, page)| (page.cell[0], page.cell[1], page.level, i as u32))
            .collect();
        queue.write_buffer(
            &self.far_index,
            0,
            bytemuck::cast_slice(&far_index_build(&keys)),
        );
        self.set_far_params(queue, table.len());
        draws
    }
    /// How many far pages the receiver's table holds this frame (written
    /// after planning, before the frame is submitted - only planning knows
    /// the count), with the layer they are packed in and the filter widths:
    /// one map texel in map coordinates, and one page texel in page
    /// coordinates (the plain 4-tap filter's half-step).
    pub fn set_far_params(&self, queue: &wgpu::Queue, pages: usize) {
        let Some(settings) = self.settings else {
            return;
        };
        let params = [
            pages as f32,
            settings.far_layer() as f32,
            1.0 / settings.resolution as f32,
            1.0 / FAR_PAGE_TEXELS as f32,
        ];
        for view in 0..FITTED_VIEWS {
            queue.write_buffer(
                &self.receiver,
                view as u64 * RECEIVER_STRIDE
                    + std::mem::offset_of!(ShadowUniform, far_params) as u64,
                bytemuck::bytes_of(&params),
            );
        }
    }
    /// The map lights' cube faces to draw this frame from `map` (identified
    /// by `key`), at most `budget`, lights in order, marking them drawn; and
    /// whether a whole runtime cube cohort is available (including the last
    /// geometry version during a bounded refresh). `lights` are each light's position
    /// and reach, or `None` for an inactive light. Without cubes or a map, none.
    pub fn stale_cube_faces(
        &self,
        key: &[usize],
        lights: &[Option<(Vec3, f32)>],
        budget: usize,
    ) -> (Vec<(usize, usize, Mat4)>, bool) {
        let Some(settings) = self.settings.filter(|s| s.light_cubes) else {
            return (Vec::new(), false);
        };
        self.cubes
            .borrow_mut()
            .refresh(settings, key, lights, budget)
    }
}
impl ShadowUniform {
    fn zeroed_disabled() -> Self {
        Self {
            matrices: [Mat4::IDENTITY.to_cols_array(); MAX_CASCADES],
            splits: [0.0; 4],
            texels: [0.0; 4],
            forward_count: Vec4::ZERO.to_array(),
            params: [0.0, 1.0, 0.0, 0.0],
            depth_scale: [0.0; 4],
            origin: [0.0; 4],
            lamp_faces: [Mat4::IDENTITY.to_cols_array(); MAX_LAMPS * FACES],
            light_slots: [[-1.0; 4]; MAX_LIGHTS / 4],
            lamp_params: [0.0, 1.0, 0.0, 0.0],
            lamp_atlas: [0.0, 1.0, 1.0, 0.0],
            lamp_dynamic: [0.0, 1.0, 1.0, 1.0],
            lamp_centers: [[0.0; 4]; MAX_LAMPS],
            map_scale: [1.0; 4],
            map_offset: [0.0; 4],
            map_params: [0.0; 4],
            // x 0: no far pages until planning writes the count (and y..w
            // with it), so receivers skip the far path meanwhile.
            far_params: [0.0; 4],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(eye: Vec3, target: Vec3) -> Mat4 {
        crate::scene::perspective(1.5, 16.0 / 9.0, 0.05, 4000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y)
    }

    /// Every caster matrix has a slot of its own inside the caster buffer:
    /// a third live mirror plane's map layers once ran past its end (a
    /// wgpu validation panic in `Queue::write_buffer`).
    #[test]
    fn caster_slots_are_distinct_and_inside_the_buffer() {
        let size = CASTER_STRIDE * (FAR_SLOT + MAX_FAR_PAGES) as u64;
        let mut offsets: Vec<u32> = (0..MAX_FAR_PAGES).map(ShadowMaps::far_offset).collect();
        for cascade in 0..MAX_CASCADES {
            offsets.push(ShadowMaps::kept_offset(cascade));
            for view in 0..FITTED_VIEWS {
                offsets.push(ShadowMaps::caster_offset(view, cascade));
                offsets.push(ShadowMaps::map_offset(view, cascade));
            }
        }
        for slot in 0..MAX_LAMPS {
            for face in 0..FACES {
                offsets.push(ShadowMaps::lamp_offset(slot, face));
            }
        }
        for light in 0..crate::map_lighting::MAX_LIGHTS {
            for face in 0..FACES {
                offsets.push(ShadowMaps::cube_offset(light, face));
            }
        }
        for &offset in &offsets {
            assert!(
                u64::from(offset) + CASTER_SIZE <= size,
                "slot at {offset} overruns the {size}-byte caster buffer"
            );
        }
        let count = offsets.len();
        offsets.sort_unstable();
        offsets.dedup();
        assert_eq!(offsets.len(), count, "two caster matrices share a slot");
        assert_eq!(count as u64 * CASTER_STRIDE, size, "no slot left unused");
    }

    /// Two mirrors facing each other bounce into each other's views: on
    /// High every pass goes to them, one plane seen in another, so the
    /// third plane is a reflection of a reflection. Each live plane's own
    /// casters and map layers still fit the caster buffer (v0.2.11 crashed
    /// here).
    #[test]
    fn facing_mirrors_on_high_keep_every_planes_shadows_inside_the_buffer() {
        use crate::reflection::{Looks, Mirror, ReflectionSettings, SILVER, plan};
        let wall = |z: f32, facing: f32| Mirror {
            corners: [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(x, y)| Vec3::new(x * facing, y, z) * Vec3::new(2.0, 2.0, 1.0)),
            tint: [1.0; 3],
            strength: 1.0,
            looks: Looks::Reflect,
            fallback: SILVER,
            recess: 0.0,
        };
        let eye = Vec3::new(0.3, 0.2, 4.0);
        let mirrors = [wall(0.0, 1.0), wall(8.0, -1.0)];
        let p = plan(
            &mirrors,
            camera(eye, Vec3::ZERO),
            eye,
            &ReflectionSettings::HIGH,
            (960, 540),
        );
        assert_eq!(p.planes.len(), ReflectionSettings::MAX_PLANES);
        assert!(
            p.planes.iter().any(|plane| plane.parent >= 2),
            "a reflection of a reflection goes live: {:?}",
            p.planes
                .iter()
                .map(|plane| plane.parent)
                .collect::<Vec<_>>()
        );
        let size = CASTER_STRIDE * (FAR_SLOT + MAX_FAR_PAGES) as u64;
        for view in 1..=p.planes.len() {
            assert!(view < FITTED_VIEWS, "plane view {view} has no shadow slots");
            for cascade in 0..MAX_CASCADES {
                for offset in [
                    ShadowMaps::caster_offset(view, cascade),
                    ShadowMaps::map_offset(view, cascade),
                ] {
                    assert!(u64::from(offset) + CASTER_SIZE <= size, "view {view}");
                    assert!(
                        offset < ShadowMaps::far_offset(0),
                        "view {view} overruns into the far pages"
                    );
                }
            }
        }
    }

    #[test]
    fn far_page_fit_holds_every_corner_of_its_cell_with_room_to_spare() {
        for cell in [
            FarCell::new(0, 0, crate::far_tiles::FAR_FINE),
            FarCell::new(-3, 5, crate::far_tiles::FAR_FINE),
            FarCell::new(12, -9, crate::far_tiles::FAR_FINE),
            FarCell::new(0, 0, crate::far_tiles::FAR_COARSE),
            FarCell::new(-1, 2, crate::far_tiles::FAR_COARSE),
            FarCell::new(7, -6, crate::far_tiles::FAR_COARSE),
        ] {
            // A cell with content over it, and one the fit knows nothing
            // about yet: both hold their corners with the same margin.
            for y_range in [None, Some((10.0, 300.0))] {
                for sun in [
                    Vec3::new(0.3, -1.0, 0.2),
                    Vec3::new(-0.9, -0.1, 0.4),
                    Vec3::NEG_Y,
                ] {
                    let (matrix, texel) = far_page_fit(cell, y_range, sun);
                    let origin = cell.origin_xz();
                    let (lo_x, lo_z) = (origin.x, origin.y);
                    let edge = cell.size();
                    let (lo_y, hi_y) = y_range.unwrap_or((0.0, 0.0));
                    let (lo, hi) = (
                        Vec3::new(lo_x, lo_y, lo_z),
                        Vec3::new(lo_x + edge, hi_y, lo_z + edge),
                    );
                    for i in 0..8 {
                        let corner = Vec3::new(
                            if i & 1 == 0 { lo.x } else { hi.x },
                            if i & 2 == 0 { lo.y } else { hi.y },
                            if i & 4 == 0 { lo.z } else { hi.z },
                        );
                        let clip = matrix.project_point3(corner);
                        assert!(
                            clip.x.abs() < 1.0
                                && clip.y.abs() < 1.0
                                && clip.z > 0.0
                                && clip.z < 1.0,
                            "{sun:?} {corner:?} -> {clip:?}"
                        );
                    }
                    // Square, and no coarser than the cell's longest
                    // diagonal (plus the margin's slack) over the page.
                    let span = (hi - lo).max_element() * 3f32.sqrt();
                    assert!(
                        texel > 0.0 && texel <= span * 1.1 / FAR_PAGE_TEXELS as f32,
                        "{texel}"
                    );
                }
            }
        }
    }

    #[test]
    fn soft_cube_mask_keeps_the_nearest_lights_soft() {
        let at = |x: f32, reach: f32| Some((Vec3::new(x, 0.0, 0.0), reach));
        // The eye stands inside light 2's reach; 0 is near, 1 far, 3 off.
        let lights = [at(10.0, 4.0), at(100.0, 4.0), at(30.0, 40.0), None];
        assert_eq!(soft_cube_mask(Vec3::ZERO, &lights, 0), 0);
        assert_eq!(soft_cube_mask(Vec3::ZERO, &lights, 1), 0b100);
        assert_eq!(soft_cube_mask(Vec3::ZERO, &lights, 2), 0b101);
        assert_eq!(soft_cube_mask(Vec3::ZERO, &lights, 24), 0b111);
        // Best keeps every one of the most lights a map can have soft.
        let full = vec![at(5.0, 1.0); MAX_LIGHTS];
        let best = ShadowSettings::BEST.soft_cubes;
        assert_eq!(
            soft_cube_mask(Vec3::ZERO, &full, best),
            (1 << MAX_LIGHTS) - 1
        );
        // Lower qualities keep fewer.
        let counts = [
            ShadowSettings::BEST,
            ShadowSettings::HIGH,
            ShadowSettings::MEDIUM,
            ShadowSettings::LOW,
        ]
        .map(|s| soft_cube_mask(Vec3::ZERO, &full, s.soft_cubes).count_ones());
        assert_eq!(counts, [24, 12, 6, 3]);
    }

    #[test]
    fn cascades_cover_the_view_and_every_slice_corner() {
        let eye = Vec3::new(10.0, 5.0, -20.0);
        let view = camera(eye, eye + Vec3::new(1.0, -0.2, -1.0));
        let sun = Vec3::new(0.3, -1.0, 0.4);
        let (cascades, forward) = cascades(view, eye, sun, &ShadowSettings::BEST).unwrap();
        assert_eq!(cascades.len(), 4);
        assert!((cascades[3].far - 320.0).abs() < 0.01);
        assert!(cascades.windows(2).all(|w| w[0].far < w[1].far));
        assert!(cascades.windows(2).all(|w| w[0].texel < w[1].texel));
        // A point on the view axis at each cascade's far split projects inside it.
        for cascade in &cascades {
            let point = eye + forward * (cascade.far * 0.99);
            let clip = cascade.view_projection.project_point3(point);
            assert!(clip.x.abs() < 1.0 && clip.y.abs() < 1.0, "{clip:?}");
            assert!((0.0..1.0).contains(&clip.z), "{clip:?}");
            // A caster 100 units toward the sun still lands in the map.
            let caster = cascade
                .view_projection
                .project_point3(point - sun.normalize() * 100.0);
            assert!((0.0..1.0).contains(&caster.z), "{caster:?}");
        }
    }

    #[test]
    fn cascades_snap_to_texels_as_the_eye_moves() {
        let sun = Vec3::new(0.3, -1.0, 0.4);
        let settings = ShadowSettings::LOW;
        let base = Vec3::new(3.0, 2.0, 1.0);
        let fit = |eye: Vec3| {
            cascades(camera(eye, eye + Vec3::NEG_Z), eye, sun, &settings)
                .unwrap()
                .0
        };
        let (a, b) = (fit(base), fit(base + Vec3::new(0.013, 0.0, 0.007)));
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.texel, b.texel);
            // The same world point lands on the same sub-texel phase.
            let pa = a.view_projection.project_point3(Vec3::ZERO);
            let pb = b.view_projection.project_point3(Vec3::ZERO);
            let texels = (pa - pb).truncate() * settings.resolution as f32 / 2.0;
            assert!((texels - texels.round()).length() < 0.01, "{texels:?}");
        }
        assert!(cascades(Mat4::ZERO, base, sun, &settings).is_none());
        assert!(cascades(camera(base, Vec3::ZERO), base, Vec3::ZERO, &settings).is_none());
    }

    fn lamp(x: f32, brightness: f32, outer: f32) -> LampLight {
        LampLight {
            position: Vec3::new(x, 10.0, 0.0),
            color: Vec3::splat(brightness),
            outer,
        }
    }

    #[test]
    fn the_brightest_lamps_near_the_eye_cast_and_keep_casting() {
        let lights = [
            lamp(0.0, 0.5, 40.0),
            lamp(20.0, 1.0, 40.0),
            lamp(200.0, 1.0, 40.0),
            lamp(-10.0, 0.005, 40.0),
            lamp(5.0, 1.0, 40.0),
        ];
        let everywhere = |_: Vec3, _: f32| true;
        let all = |_: usize| 1.0;
        // Out of reach (200 away) and too dim never cast; the budget holds.
        let picked = pick_lamps(&lights, Vec3::ZERO, 4, &[], everywhere, all);
        assert_eq!(picked, vec![4, 1, 0]);
        assert_eq!(
            pick_lamps(&lights, Vec3::ZERO, 1, &[], everywhere, all),
            vec![4]
        );
        assert!(pick_lamps(&lights, Vec3::ZERO, 0, &[], everywhere, all).is_empty());
        // A lamp already casting keeps its slot against a slightly brighter one.
        let close = [lamp(0.0, 0.9, 40.0), lamp(0.0, 1.0, 40.0)];
        assert_eq!(
            pick_lamps(&close, Vec3::ZERO, 1, &[0], everywhere, all),
            vec![0]
        );
        assert_eq!(
            pick_lamps(&close, Vec3::ZERO, 1, &[], everywhere, all),
            vec![1]
        );
        // Lamps whose reach the view never sees do not cast.
        let ahead = |c: Vec3, r: f32| c.x + r > 55.0;
        assert_eq!(pick_lamps(&lights, Vec3::ZERO, 4, &[], ahead, all), vec![1]);
        // A bright lamp the map's walls hide from the eye's surroundings
        // (a bulb inside its shade) gives its slot to one that reaches it.
        let hidden = |i: usize| if i == 4 { 0.0 } else { 1.0 };
        assert_eq!(
            pick_lamps(&lights, Vec3::ZERO, 1, &[], everywhere, hidden),
            vec![1]
        );
    }

    #[test]
    fn validated_light_radii_have_finite_shadow_faces() {
        for outer in [0.001, LAMP_NEAR, 0.050001, 1.0, 50.0] {
            if crate::lighting_parameters::valid_radii(0.0, outer) {
                assert!(
                    lamp_faces(Vec3::new(3.0, 4.0, 5.0), outer, 512)
                        .iter()
                        .all(|face| face.to_cols_array().iter().all(|v| v.is_finite()))
                );
            } else {
                assert!(
                    outer <= LAMP_NEAR,
                    "tiny/equal inputs must be rejected before projection"
                );
            }
        }
    }

    #[test]
    fn geometry_cube_refresh_preserves_available_lighting_and_bounded_work() {
        let settings = ShadowSettings {
            light_cubes: true,
            ..ShadowSettings::BEST
        };
        let lights = vec![Some((Vec3::new(0.0, 12.0, 0.0), 40.0)); 24];
        let mut cache = CubeCache::default();
        for frame in 0..6 {
            let (drawn, available) = cache.refresh(settings, &[1], &lights, 24);
            assert_eq!(drawn.len(), 24);
            assert_eq!(
                available,
                frame == 5,
                "first-use cohort has no valid history"
            );
        }
        for _ in 0..6 {
            let (drawn, available) = cache.refresh(settings, &[2], &lights, 24);
            assert_eq!(drawn.len(), 24);
            assert!(available, "geometry invalidation must not zero every lamp");
        }
        assert!(cache.refresh(settings, &[2], &lights, 24).0.is_empty());
        let mut moved = lights.clone();
        moved[23] = Some((Vec3::new(1.0, 12.0, 0.0), 40.0));
        assert!(
            !cache.refresh(settings, &[2], &moved, 24).1,
            "new projector identities cannot reuse an old source's cohort"
        );
        assert!(!cache.refresh(settings, &[], &moved, 24).1);
    }

    #[test]
    fn finite_positions_can_overflow_shadow_depth_projection() {
        let position = Vec3::new(1e38, 0.0, 0.0);
        let outer = 0.050001;
        assert!(position.is_finite());
        assert!(crate::lighting_parameters::valid_radii(0.0, outer));
        for resolution in [256, 512] {
            assert!(
                lamp_faces(position, outer, resolution)
                    .iter()
                    .any(|face| face.to_cols_array().iter().any(|value| !value.is_finite()))
            );
        }
        assert!(!finite_lamp_faces(position, outer));
        // There is no invented position limit: the math itself decides.
        assert!(finite_lamp_faces(position, 50.0));
        assert!(finite_lamp_faces(Vec3::new(3.0, 4.0, 5.0), outer));
    }

    #[test]
    fn each_lamp_face_holds_its_axis_and_reaches_the_light_range() {
        let at = Vec3::new(3.0, 4.0, 5.0);
        let faces = lamp_faces(at, 50.0, 512);
        let axes = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ];
        for (face, axis) in faces.iter().zip(axes) {
            // Straight along the axis lands in the face's centre.
            let centre = face.project_point3(at + axis * 20.0);
            assert!(centre.x.abs() < 1e-4 && centre.y.abs() < 1e-4, "{centre:?}");
            assert!((0.0..1.0).contains(&centre.z), "{centre:?}");
            // 45 degrees off (a cube edge) is still inside, with margin.
            let side = if axis.x != 0.0 { Vec3::Z } else { Vec3::X };
            let edge = face.project_point3(at + (axis + side) * 10.0);
            assert!(edge.x.abs().max(edge.y.abs()) < 1.0, "{edge:?}");
            assert!(edge.x.abs().max(edge.y.abs()) > 0.97, "{edge:?}");
            // Past the light's reach is past the far plane.
            assert!(face.project_point3(at + axis * 60.0).z > 1.0);
        }
        // Tiles pack into layers after the cascades' (casters, occluders
        // and the map: 12 at Best).
        let best = ShadowSettings::BEST;
        assert_eq!(best.lamp_layers(), 10);
        assert_eq!(best.lamp_tile(0), (12, [0, 0, 1024]));
        assert_eq!(best.lamp_tile(5), (13, [1024, 0, 1024]));
        assert_eq!(best.lamp_tile(16), (16, [0, 0, 1024]));
        // Moving casters' coarser faces follow in layers of their own.
        assert_eq!(best.lamp_dynamic_tile(0), (18, [0, 0, 512]));
        assert_eq!(best.lamp_dynamic_tile(9), (18, [512, 1024, 512]));
        // Then the map's faces, as coarse.
        assert_eq!(best.lamp_map_tile(0), (20, [0, 0, 512]));
        assert_eq!(best.lamp_map_tile(23), (21, [1536, 512, 512]));
        assert_eq!(ShadowSettings::MEDIUM.lamp_layers(), 4);
        assert_eq!(ShadowSettings::LOW.lamp_layers(), 0);
        // Dynamic: 24 lights' cubes after the lamps, 16 faces of 512 a layer.
        assert_eq!(best.cube_layers(), 0);
        let dynamic = ShadowSettings {
            light_cubes: true,
            ..best
        };
        assert_eq!((dynamic.cube_resolution(), dynamic.cube_layers()), (512, 9));
        assert_eq!(dynamic.cube_tile(0), (22, [0, 0, 512]));
        assert_eq!(dynamic.cube_tile(143), (30, [1536, 1536, 512]));
        let low = ShadowSettings {
            light_cubes: true,
            ..ShadowSettings::LOW
        };
        assert_eq!(
            (low.cube_resolution(), low.cube_layers(), low.cube_tile(0).0),
            (256, 9, 6)
        );
    }
}
