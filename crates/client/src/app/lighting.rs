//! Isolated modern source lighting and compatibility light-volume preparation.
use super::*;

/// Map lighting, reflections and the environment probe.
pub(super) struct Lighting {
    pub(super) light_volume: LightVolumeState,
    /// Mirror surfaces and their reflections, for the world pass's format.
    pub(super) reflections: Option<bri_render::reflection::Reflections>,
    /// The cube metal surfaces reflect, drawn around the nearest one.
    pub(super) environment_probe: Option<bri_render::environment_probe::EnvironmentProbe>,
    /// The run-time multiplier of baked lightmaps ([`bri_render::scene::Camera::lightmap`]); 1 unless a game mode raises it (night vision).
    pub(super) lightmap_scale: f32,
}

/// Compatibility preparation runs only for a compatibility scene: Classic's
/// light volume and Unified's recovered lights, visibility, residual and
/// switchable per-texel shares. Dynamic loads an offline descriptor sidecar,
/// without starting either bake. A mode switch lazily prepares its own scene.
pub(super) enum Baked {
    Volume(bri_render::light_volume::LightVolume),
    /// The Unified bake, including its legacy switchable-light shares.
    Map(Box<bri_render::map_lighting::MapLighting>),
}
#[derive(Default)]
pub(super) struct LightVolumeState {
    /// Behind a mutex so a prepared map (which carries it) stays `Sync`.
    pub(super) baking: Option<std::sync::Mutex<LightVolumeReceiver>>,
    /// One compatibility request per current map, retained through mode flips.
    compatibility_ticket: Option<CompatibilityTicket>,
    compatibility_source: Option<Arc<SceneData>>,
    compatibility_started: bool,
    pub(super) volume: Option<bri_render::light_volume::LightVolume>,
    /// Whether a sun saw a half-unit cell ([`Self::sun_sees`]), behind a mutex like the bake.
    sun_sight: std::sync::Mutex<HashMap<(glam::IVec3, [u32; 3]), bool>>,
    /// The largest body radius [`Self::actor_light`] has met (an `f32`'s bits, which order as the numbers do while they are not negative).
    body_reach: std::sync::atomic::AtomicU32,
    pub(super) map: Option<bri_render::map_lighting::MapLighting>,
    /// The bake's lightmap leak cleanup, until the map's lightmaps take it.
    pub(super) leaks: Vec<bri_render::map_lighting::TexelFix>,
    /// The bake's per-texel lightmaps (leftover light and each light's
    /// share), for the map's images once a mode needs them.
    pub(super) switchable_sheets: Vec<bri_render::map_lighting::DynamicSheet>,
    /// Prepared source descriptors; no recovery runs in the client.
    pub(super) recovered: Vec<bri_render::map_lighting::MapLight>,
    pub(super) source_modern: bool,
    /// The map is lit by its own light nodes, so it is Dynamic whatever the
    /// lighting setting (`MapScene::lit_by_nodes`).
    pub(super) nodes_lit: bool,
    pub(super) source_loading: Option<(bool, std::sync::Mutex<LightingSourceReceiver>)>,
    source_failed: Option<bool>,
    /// The map's images hold the per-texel lightmaps (the scene uploaded
    /// again with them).
    pub(super) switchable_equipped: bool,
    pub(super) uploaded: bool,
    /// The lighting mode the bound volumes serve.
    pub(super) bound_mode: u8,
    /// The map's breakable light shapes (scene node, centre): a broken bulb
    /// switches its lights off.
    pub(super) light_shapes: Vec<(u32, Vec3)>,
    /// Animated map lights (index into `recovered`) and their timing.
    pub(super) animations: Vec<(usize, bri_content::light_animation::LightAnimation)>,
    /// Spot lights' cones (index into `recovered`).
    pub(super) spots: Vec<(usize, [f32; 4])>,
    /// Plain map lights past the shaded budget, drawn unshadowed (nearest
    /// first, see `overflow_point_lights`).
    pub(super) overflow: Vec<bri_render::scene_loader::OverflowLight>,
    /// Each map light's run-time tint as last uploaded (broken bulbs, Add-On rules, animation), for `actor_lamps`.
    lamp_tints: Vec<Vec3>,
}
type LightingSource = (bri_render::scene_loader::MapScene, Option<Arc<SceneData>>);
type LightingSourceReceiver =
    std::sync::mpsc::Receiver<std::result::Result<LightingSource, String>>;

/// Dropping a map cancels its work before the next expensive stage. Source-mode
/// changes retain this ticket. A running stage is not interrupted, but there is
/// only one process-wide worker and one pending input, including across maps.
struct CompatibilityTicket(Arc<std::sync::atomic::AtomicBool>);
impl Drop for CompatibilityTicket {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
impl CompatibilityTicket {
    fn cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}
struct CompatibilityWork {
    source: Arc<SceneData>,
    cache: PathBuf,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    tx: std::sync::mpsc::Sender<Baked>,
}
impl CompatibilityWork {
    fn cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn send(&self, baked: Baked) -> bool {
        !self.cancelled() && self.tx.send(baked).is_ok()
    }
}
#[derive(Default)]
struct CompatibilityQueue {
    pending: std::sync::Mutex<Option<CompatibilityWork>>,
    ready: std::sync::Condvar,
}
impl CompatibilityQueue {
    fn enqueue(&self, work: CompatibilityWork) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = pending.replace(work) {
            previous
                .cancelled
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.ready.notify_one();
    }
    fn next(&self) -> CompatibilityWork {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(work) = pending.take() {
                return work;
            }
            pending = self.ready.wait(pending).unwrap_or_else(|e| e.into_inner());
        }
    }
    fn worker() -> Option<&'static Arc<Self>> {
        static QUEUE: std::sync::OnceLock<Option<Arc<CompatibilityQueue>>> =
            std::sync::OnceLock::new();
        QUEUE
            .get_or_init(|| {
                let queue = Arc::new(Self::default());
                let worker = queue.clone();
                match std::thread::Builder::new()
                    .name("compatibility lighting".into())
                    .spawn(move || {
                        loop {
                            LightVolumeState::bake_compatibility(worker.next());
                        }
                    }) {
                    Ok(_) => Some(queue),
                    Err(error) => {
                        eprintln!("Compatibility lighting worker failed: {error}");
                        None
                    }
                }
            })
            .as_ref()
    }
}
/// Each recovered light's run-time tint: what the Add-On rules give it (1
/// as the map was lit), scaled by the share of its owning light shapes still
/// whole, so it goes dark when all of them break and half when one of two
/// does. Rules cannot light a broken shape again.
pub(super) fn map_light_tints(
    lights: &[bri_render::map_lighting::MapLight],
    light_shapes: &[(u32, Vec3)],
    broken: &BTreeSet<u32>,
    rules: &[bri_sim::session::MapLightRule],
) -> Vec<Vec3> {
    lights
        .iter()
        .zip(bri_render::map_lighting::fixture_owners(
            lights,
            light_shapes,
        ))
        .map(|(light, owners)| {
            let tint = bri_sim::session::MapLightRule::tint_at(rules, Vec3::from(light.position));
            let whole = owners
                .iter()
                .filter(|&&(node, _)| !broken.contains(&node))
                .count();
            if owners.is_empty() {
                tint
            } else {
                tint * (whole as f32 / owners.len() as f32)
            }
        })
        .collect()
}
impl LightVolumeState {
    /// The map's own lamps as lit moving bodies take them: every plain lamp
    /// the lighting mode is using, at its run-time colour, nearest `eye` first,
    /// at most `room` of them. They ride the point light grid as
    /// [`bri_render::scene::ACTOR_LAMP`] lights, which `actor_light` ranks
    /// with every other light (the best four reach each vertex), and which
    /// surfaces ignore: their light is in the map's own lighting already.
    /// A spot lamp carries its cone, so a body is lit only within it.
    pub(super) fn actor_lamps(&self, eye: Vec3, room: usize) -> Vec<bri_render::scene::PointLight> {
        let lamps = if self.bound_mode == 3 {
            Some(self.recovered.as_slice())
        } else {
            self.map.as_ref().map(|m| m.lights.as_slice())
        };
        let mut near: Vec<_> = lamps
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let tint = self.lamp_tints.get(i).copied().unwrap_or(Vec3::ONE);
                let cone = self
                    .spots
                    .iter()
                    .find(|(s, _)| *s == i)
                    .map_or([0.0; 4], |(_, words)| *words);
                (
                    Vec3::from(l.position).distance(eye) - l.outer,
                    l,
                    tint,
                    cone,
                )
            })
            .filter(|(_, _, tint, _)| tint.max_element() > 0.0)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(room);
        near.into_iter()
            .map(|(_, l, tint, cone)| {
                let colour = Vec3::from(l.color) * tint;
                bri_render::scene::PointLight {
                    position_radius: [l.position[0], l.position[1], l.position[2], l.outer],
                    color: [colour.x, colour.y, colour.z, bri_render::scene::ACTOR_LAMP],
                    cone,
                }
            })
            .collect()
    }
}
/// The overflow lights that fit beside `taken` point lights, nearest to `eye`
/// first (by distance to their reach, so a big lamp counts from its edge).
/// Colour w 1 marks the linear falloff the shaded map lights use.
pub(super) fn overflow_point_lights(
    overflow: &[bri_render::scene_loader::OverflowLight],
    eye: Vec3,
    taken: usize,
) -> Vec<bri_render::scene::PointLight> {
    let room = bri_render::scene::MAX_POINT_LIGHTS.saturating_sub(taken);
    let mut near: Vec<_> = overflow
        .iter()
        .map(|l| {
            (
                Vec3::from(l.light.position).distance(eye) - l.light.outer,
                l,
            )
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(room);
    near.into_iter()
        .map(|(_, o)| {
            let l = &o.light;
            bri_render::scene::PointLight {
                position_radius: [l.position[0], l.position[1], l.position[2], l.outer],
                color: [l.color[0], l.color[1], l.color[2], 1.0],
                cone: o.cone,
            }
        })
        .collect()
}
/// Stores `bytes` as `file`, through a partial file. A lost write only
/// means baking again next time.
pub(super) fn store_bake(cache: &std::path::Path, file: &std::path::Path, bytes: Vec<u8>) {
    let partial = file.with_extension("partial");
    let _ = std::fs::create_dir_all(cache)
        .and_then(|_| std::fs::write(&partial, bytes))
        .and_then(|_| std::fs::rename(&partial, file));
}
impl LightVolumeState {
    /// The light of the room a lit moving body stands in, from the map's
    /// baked volume (the full lightmap light, which every lighting mode
    /// keeps on the CPU): the brightest of the volume's light at three
    /// heights through the body's box, so a cell in a wall or under a bench
    /// does not darken a body standing in a lit room. Zero without a volume.
    pub(super) fn room_light(&self, low: [f32; 3], high: [f32; 3]) -> [f32; 3] {
        let Some(volume) = &self.volume else {
            return [0.0; 3];
        };
        let mut room = [0.0f32; 3];
        for at in [0.25, 0.5, 0.75] {
            let point = [0, 1, 2].map(|a| low[a] + (high[a] - low[a]) * at);
            for (best, light) in room.iter_mut().zip(volume.light(point, ROOM_NORMAL)) {
                *best = best.max(light);
            }
        }
        room
    }
}
/// What the map's sun can be hidden by: its geometry and the grid that finds the triangles on a line.
#[derive(Clone, Copy)]
pub(super) struct Sky<'a> {
    pub(super) scene: &'a SceneData,
    pub(super) index: &'a bri_render::decals::ReceiverIndex,
}
/// The cell, in world units, a body's sun sight is worked out for and cached by.
const SUN_SIGHT_CELL: f32 = 0.5;
/// A hit this near the body is the surface it stands on or holds against, and hides no sun.
const SUN_SIGHT_SKIN: f32 = 0.25;
/// Most sights kept before the cache starts again (a few bodies move through a few thousand cells).
const SUN_SIGHT_CACHE: usize = 16_384;
/// Which way the room's light is read for a body: up, as the volume's form shading reads a roof-lit surface.
const ROOM_NORMAL: [f32; 3] = [0.0, 1.0, 0.0];
impl LightVolumeState {
    /// The largest body radius met so far, for the light grid ([`bri_render::scene::SceneRenderer::set_body_reach`]).
    pub(super) fn body_reach(&self) -> f32 {
        f32::from_bits(self.body_reach.load(std::sync::atomic::Ordering::Relaxed))
    }
    /// The light a lit moving thing in `low..high` takes where it is: its
    /// zone's ambient and suns, and the light of the room it stands in (the
    /// map's baked volume) as a floor under the ambient, so a body or a held
    /// weapon in a lit room reads as lit by it. A sun lights it only if it can
    /// see the body (`sky`: the map's geometry; the original's
    /// `bLightingVisibility`), so a body under a roof takes no sun. `None`
    /// where the scene's own light stands (no zones and no room light).
    pub(super) fn actor_light(
        &self,
        regions: Option<&bri_content::regions::RegionMap>,
        sky: Option<Sky<'_>>,
        low: [f32; 3],
        high: [f32; 3],
    ) -> Option<bri_render::scene::ActorLight> {
        let room = self.room_light(low, high);
        // The body's bounding sphere: about its box's middle, out to a corner.
        let radius = Vec3::from(high).distance(Vec3::from(low)) * 0.5;
        let centre = Vec3::from(low).midpoint(Vec3::from(high)).to_array();
        self.body_reach
            .fetch_max(radius.to_bits(), std::sync::atomic::Ordering::Relaxed);
        match regions {
            Some(regions) => {
                let (ambient, suns) = regions.actor_light(low, high, 0.0);
                let (sun_first, sun_count) = suns.unwrap_or((0, 0));
                let sun_mask = if sun_count == 0 {
                    0
                } else {
                    let table = regions.sun_table().0;
                    let centre = Vec3::from(low).midpoint(Vec3::from(high));
                    (0..sun_count)
                        .filter(|i| {
                            table
                                .get(usize::from(sun_first) + usize::from(*i))
                                .is_none_or(|sun| self.sun_sees(sky, centre, sun))
                        })
                        .fold(0u8, |mask, i| mask | 1 << i)
                };
                Some(bri_render::scene::ActorLight {
                    ambient: [0, 1, 2].map(|c| ambient[c].max(room[c])),
                    radius,
                    centre,
                    sun_first,
                    sun_count,
                    sun_mask,
                    scene_sun: false,
                })
            }
            None => room
                .iter()
                .any(|c| *c > 0.0)
                .then_some(bri_render::scene::ActorLight {
                    ambient: room,
                    radius,
                    centre,
                    sun_first: 0,
                    sun_count: 0,
                    sun_mask: 0,
                    scene_sun: true,
                }),
        }
    }
    /// Whether `sun` can see `at`: no triangle of the map's geometry between the point and the sun along its light. Kept per
    /// half-unit cell and sun for the map's life; without geometry to ask (`sky` none) every sun sees.
    fn sun_sees(
        &self,
        sky: Option<Sky<'_>>,
        at: Vec3,
        sun: &bri_content::regions::RegionSun,
    ) -> bool {
        let Some(Sky { scene, index }) = sky else {
            return true;
        };
        let toward = -Vec3::from(sun.direction).normalize_or_zero();
        if toward == Vec3::ZERO {
            return true;
        }
        let cell = (at / SUN_SIGHT_CELL).floor().as_ivec3();
        let key = (cell, toward.to_array().map(f32::to_bits));
        if let Some(seen) = self
            .sun_sight
            .lock()
            .ok()
            .and_then(|cache| cache.get(&key).copied())
        {
            return seen;
        }
        let from = (cell.as_vec3() + Vec3::splat(0.5)) * SUN_SIGHT_CELL;
        let seen = !index.segment_blocked_by_solid(
            scene,
            from,
            from + toward * index.extent(),
            SUN_SIGHT_SKIN,
        );
        if let Ok(mut cache) = self.sun_sight.lock() {
            if cache.len() >= SUN_SIGHT_CACHE {
                cache.clear();
            }
            cache.insert(key, seen);
        }
        seen
    }
    /// A map's prepared room light (Dynamic reads no lightmaps to bake one
    /// from), kept until a bake of the lightmaps replaces it.
    pub(super) fn use_prepared_volume(
        &mut self,
        volume: Option<bri_render::light_volume::LightVolume>,
    ) {
        if volume.is_some() {
            self.volume = volume;
        }
    }
    /// Cells of at least 2 units, at most a million (4 MB): about 4.7 units
    /// across the whole Bedroom.
    const MIN_CELL: f32 = bri_render::light_volume::BAKE_MIN_CELL;
    const MAX_CELLS: usize = bri_render::light_volume::BAKE_MAX_CELLS;
    /// Map light visibility: cells of at least 2 units, at most 2 million
    /// (16 MB, two RGBA layers per cell): 3.6 units across Bedroom. Finer
    /// grids cost frame time where many surfaces overlap on screen.
    const VIS_CELL: f32 = 2.0;
    const VIS_CELLS: usize = 2_000_000;
    pub(super) fn start(
        scene: &SceneData,
        cache: &std::path::Path,
        modern_lights: Option<&[bri_render::map_lighting::MapLight]>,
    ) -> Self {
        let mut state = Self::default();
        // start is called by the map preparation worker, not the render thread.
        let compatibility_source = modern_lights.is_none().then(|| Arc::new(scene.clone()));
        state.change_source(compatibility_source, cache, modern_lights);
        state
    }
    /// Keep the compatibility job/results owned by this map while replacing
    /// only its render source. A fresh legacy scene needs its patches reapplied.
    pub(super) fn change_source(
        &mut self,
        compatibility_source: Option<Arc<SceneData>>,
        cache: &Path,
        modern_lights: Option<&[bri_render::map_lighting::MapLight]>,
    ) {
        self.source_modern = modern_lights.is_some();
        self.recovered = modern_lights.unwrap_or_default().to_vec();
        if let Some(source) = compatibility_source {
            self.compatibility_source = Some(source);
        }
        self.source_loading = None;
        self.source_failed = None;
        self.switchable_equipped = false;
        self.uploaded = false;
        self.leaks = if self.source_modern {
            Vec::new()
        } else {
            self.map
                .as_ref()
                .map_or_else(Vec::new, |map| map.leaks.clone())
        };
        if !self.source_modern {
            self.ensure_compatibility(cache);
        }
    }
    /// A newer map can supersede a queued request. Only the accepted legacy
    /// source retries it; Dynamic never creates or resubmits compatibility work.
    pub(super) fn ensure_compatibility(&mut self, cache: &Path) {
        if self.source_modern
            || (self.compatibility_started
                && self
                    .compatibility_ticket
                    .as_ref()
                    .is_none_or(|ticket| !ticket.cancelled()))
        {
            return;
        }
        self.compatibility_started = true;
        let Some(source) = self.compatibility_source.as_ref() else {
            return;
        };
        let Some(queue) = CompatibilityQueue::worker() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        queue.enqueue(CompatibilityWork {
            source: source.clone(),
            cache: cache.to_owned(),
            cancelled: cancelled.clone(),
            tx,
        });
        self.compatibility_ticket = Some(CompatibilityTicket(cancelled));
        self.baking = Some(std::sync::Mutex::new(rx));
    }
    /// Source-mode changes prepare off-thread; completed work is applied only
    /// if the user's latest selection still wants it. Gameplay is untouched.
    pub(super) fn poll_source(
        &mut self,
        root: &Path,
        id: &str,
        modern: bool,
    ) -> Option<LightingSource> {
        if let Some((loading, rx)) = &mut self.source_loading {
            let received = rx.get_mut().ok().map(|rx| rx.try_recv());
            match received {
                Some(Ok(Ok(scene))) => {
                    let applies = *loading == modern;
                    self.source_loading = None;
                    if applies {
                        return Some(scene);
                    }
                }
                Some(Ok(Err(error))) => {
                    eprintln!("Lighting mode preparation failed: {error}");
                    self.source_failed = Some(*loading);
                    self.source_loading = None;
                }
                Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return None,
                _ => self.source_loading = None,
            }
        }
        if modern == self.source_modern {
            self.source_failed = None;
            return None;
        }
        if self.source_failed == Some(modern) {
            return None;
        }
        let root = root.to_owned();
        let id = id.to_owned();
        let prepare_compatibility_source = !modern && !self.compatibility_started;
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("lighting mode source".into())
            .spawn(move || {
                let result = super::load_visual_map(&root, &id, if modern { 3 } else { 2 })
                    .map(|scene| {
                        // Clone only on this source-loading thread. BVH and
                        // texel construction run later on the bounded worker.
                        let input =
                            prepare_compatibility_source.then(|| Arc::new(scene.scene.clone()));
                        (scene, input)
                    })
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(result);
            });
        if spawned.is_ok() {
            self.source_loading = Some((modern, std::sync::Mutex::new(rx)));
        } else {
            self.source_failed = Some(modern);
        }
        None
    }
    fn bake_compatibility(work: CompatibilityWork) {
        // DIAGNOSTIC (#470): stage markers on the compatibility bake, so a
        // hang or overflow inside it names the stage. Remove with the rest.
        eprintln!("DIAG bake: enter (volume stage)");
        if work.cancelled() {
            eprintln!("DIAG bake: cancelled before volume");
            return;
        }
        let Some(baker) = bri_render::light_volume::Baker::new(work.source.as_ref()) else {
            eprintln!("DIAG bake: no surface geometry, done");
            return;
        };
        if work.cancelled() {
            eprintln!("DIAG bake: cancelled after volume geometry");
            return;
        }
        let hex = |key: [u8; 32]| key.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let key = baker.key(Self::MIN_CELL, Self::MAX_CELLS);
        let file = work.cache.join(format!("{}.lightvolume", hex(key)));
        let stored = std::fs::read(&file)
            .ok()
            .and_then(|bytes| bri_render::light_volume::LightVolume::from_bytes(&bytes));
        let (volume, bytes) = match stored {
            Some(volume) => {
                eprintln!("DIAG bake: volume from cache, done");
                (volume, None)
            }
            None => {
                eprintln!("DIAG bake: volume baking now");
                let volume = baker.bake(Self::MIN_CELL, Self::MAX_CELLS);
                eprintln!("DIAG bake: volume baked");
                if work.cancelled() {
                    eprintln!("DIAG bake: cancelled after volume bake");
                    return;
                }
                let bytes = volume.to_bytes();
                (volume, Some(bytes))
            }
        };
        // An abandoned map cannot begin map-light fitting after this stage.
        if !work.send(Baked::Volume(volume)) {
            eprintln!("DIAG bake: volume send refused (map abandoned)");
            return;
        }
        if let Some(bytes) = bytes {
            store_bake(&work.cache, &file, bytes);
        }
        if work.cancelled() {
            eprintln!("DIAG bake: cancelled before map lighting");
            return;
        }
        let Some(map) = bri_render::map_lighting::Bake::new(work.source.as_ref()) else {
            eprintln!("DIAG bake: no map-light geometry, done");
            return;
        };
        if work.cancelled() {
            eprintln!("DIAG bake: cancelled after map geometry");
            return;
        }
        let key = map.key();
        let file = work.cache.join(format!("{}.maplighting", hex(key)));
        let stored = std::fs::read(&file)
            .ok()
            .and_then(|bytes| bri_render::map_lighting::MapLighting::from_bytes(&bytes, key));
        let (lighting, bytes) = match stored {
            Some(lighting) => {
                eprintln!("DIAG bake: map lighting from cache, done");
                (lighting, None)
            }
            None => {
                eprintln!("DIAG bake: map lighting fitting now");
                let lighting = map.bake_compatibility(
                    Self::MIN_CELL,
                    Self::MAX_CELLS,
                    Self::VIS_CELL,
                    Self::VIS_CELLS,
                );
                eprintln!("DIAG bake: map lighting fitted");
                if work.cancelled() {
                    eprintln!("DIAG bake: cancelled after map lighting");
                    return;
                }
                let bytes = lighting.to_bytes(key);
                (lighting, Some(bytes))
            }
        };
        if !work.send(Baked::Map(Box::new(lighting))) {
            eprintln!("DIAG bake: map send refused (map abandoned)");
            return;
        }
        if let Some(bytes) = bytes {
            store_bake(&work.cache, &file, bytes);
        }
        eprintln!("DIAG bake: complete");
    }
    /// The map's light bulbs and tubes, whose breaking puts their lights out.
    pub(super) fn set_light_shapes(&mut self, breakables: &[bri_sim::map::Breakable]) {
        self.light_shapes = breakables
            .iter()
            .filter(|b| {
                LIGHT_SHAPES
                    .iter()
                    .any(|name| b.datablock.eq_ignore_ascii_case(name))
            })
            .map(|b| (b.node, b.center))
            .collect();
    }
    /// Broken bulbs and Add-On rules onto the bound map lights; uploads
    /// only when a tint changed.
    pub(super) fn tint(
        &mut self,
        renderer: &mut SceneRenderer,
        queue: &wgpu::Queue,
        broken: &BTreeSet<u32>,
        rules: &[bri_sim::session::MapLightRule],
        seconds: f64,
    ) {
        let lights = if self.bound_mode == 3 {
            Some(self.recovered.as_slice())
        } else {
            self.map.as_ref().map(|m| m.lights.as_slice())
        };
        if let Some(lights) = lights {
            let mut tints = map_light_tints(lights, &self.light_shapes, broken, rules);
            // Animated lights are the authored ones Dynamic lighting draws.
            if self.bound_mode == 3 {
                for (index, animation) in &self.animations {
                    if let Some(tint) = tints.get_mut(*index) {
                        *tint *= Vec3::from(animation.tint_at(seconds));
                    }
                }
            }
            self.lamp_tints.clone_from(&tints);
            renderer.set_map_light_tints(queue, &tints);
        }
    }
    /// The lighting mode frames can draw with now: a Unified mode needs the
    /// map bake when the map has interior lightmaps (their residual light
    /// replaces the classic volume).
    pub(super) fn mode(&self, requested: u8) -> u8 {
        // Dynamic uses current geometry and the live environment immediately;
        // recovered point parameters join when preparation completes.
        if self.source_modern {
            return 3;
        }
        if requested == 3 || requested == 0 || self.map.is_some() || self.baking.is_none() {
            requested
        } else {
            0
        }
    }

    /// No lighting-mode source is loading and no compatibility bake is
    /// still to arrive: nothing will replace the map's lighting.
    pub(super) fn settled(&self) -> bool {
        self.source_loading.is_none() && (self.source_modern || self.baking.is_none())
    }

    fn poll_compatibility(&mut self) {
        // Queued supersession is retried by ensure_compatibility; preserve its
        // source until that retry rather than treating it as a completed bake.
        if self.source_modern
            || self
                .compatibility_ticket
                .as_ref()
                .is_some_and(CompatibilityTicket::cancelled)
        {
            return;
        }
        while let Some(rx) = self.baking.as_mut() {
            let received = match rx.get_mut() {
                Ok(rx) => rx.try_recv(),
                Err(_) => Err(std::sync::mpsc::TryRecvError::Disconnected),
            };
            match received {
                Ok(Baked::Volume(volume)) => {
                    self.volume = Some(volume);
                    self.uploaded = false;
                }
                Ok(Baked::Map(map)) => {
                    self.leaks = map.leaks.clone();
                    self.switchable_sheets = map.dynamic.clone();
                    self.map = Some(*map);
                    self.uploaded = false;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.baking = None;
                    self.compatibility_ticket = None;
                    self.compatibility_source = None;
                }
            }
        }
    }

    pub(super) fn upload(
        &mut self,
        renderer: &mut SceneRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        requested: u8,
    ) -> Result<()> {
        if requested != 3 && !self.source_modern {
            self.poll_compatibility();
        }
        let mode = self.mode(requested);
        if self.uploaded && self.bound_mode == mode {
            return Ok(());
        }
        if mode == 3 {
            renderer.set_dynamic_lights(device, queue, &self.recovered)?;
            // The map's baked room light, which keeps the overflow lights to what it holds.
            renderer.set_light_volume(device, queue, self.volume.as_ref())?;
            eprintln!(
                "Dynamic lighting: {} map lights, {} overflow lights, room light volume {}",
                self.recovered.len(),
                self.overflow.len(),
                self.volume
                    .as_ref()
                    .map_or("none".to_owned(), |v| format!("{:?} cells", v.dims))
            );
            renderer.set_map_light_spots(queue, &self.spots);
        } else {
            let unified = mode > 0;
            let map = self.map.as_ref().filter(|_| unified);
            let volume = match map {
                Some(map) => Some(&map.residual),
                None if unified => None,
                None => self.volume.as_ref(),
            };
            renderer.set_light_volume(device, queue, volume)?;
            renderer.set_map_lighting(device, queue, map, false)?;
        }
        self.uploaded = true;
        self.bound_mode = mode;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modern_scene() -> bri_render::scene_loader::MapScene {
        bri_render::scene_loader::MapScene {
            scene: SceneData::default(),
            terrain: Vec::new(),
            repeated_water: Vec::new(),
            shape_indices: Default::default(),
            broken_models: Vec::new(),
            movers: Vec::new(),
            scatter: Vec::new(),
            backdrop: None,
            regions: None,
            zones: None,
            display_ramp: None,
            decals: None,
            receiver_index: std::sync::Arc::new(bri_render::decals::ReceiverIndex::build(
                &SceneData::default(),
            )),
            modern_lights: Some(Vec::new()),
            light_animations: Vec::new(),
            light_spots: Vec::new(),
            overflow_lights: Vec::new(),
            light_volume: None,
            lit_by_nodes: false,
        }
    }

    #[test]
    fn overflow_lights_fill_what_the_effects_leave_nearest_first() {
        let lamp = |x: f32, outer: f32| bri_render::scene_loader::OverflowLight {
            light: bri_render::map_lighting::MapLight {
                position: [x, 0.0, 0.0],
                color: [0.5, 0.4, 0.3],
                inner: 0.0,
                outer,
                channel: None,
            },
            cone: [0.0; 4],
        };
        // Reach counts from a lamp's edge: the big lamp 100 away (5 to its
        // edge) comes before the small one 10 away (9).
        let lamps = [lamp(10.0, 1.0), lamp(100.0, 95.0), lamp(-4.0, 1.0)];
        let max = bri_render::scene::MAX_POINT_LIGHTS;
        let all = overflow_point_lights(&lamps, Vec3::ZERO, 0);
        let order: Vec<f32> = all.iter().map(|l| l.position_radius[0]).collect();
        assert_eq!(order, [-4.0, 100.0, 10.0]);
        assert!(all.iter().all(|l| l.color[3] == 1.0));
        assert_eq!(overflow_point_lights(&lamps, Vec3::ZERO, max - 2).len(), 2);
        assert!(overflow_point_lights(&lamps, Vec3::ZERO, max).is_empty());
    }

    #[test]
    fn modern_state_has_no_compatibility_preparation() {
        let descriptor = bri_render::map_lighting::MapLight {
            position: [1.0, 2.0, 3.0],
            color: [0.5; 3],
            inner: 0.0,
            outer: 20.0,
            channel: None,
        };
        let scene = SceneData::default();
        let state = LightVolumeState::start(
            &scene,
            Path::new("unused"),
            Some(std::slice::from_ref(&descriptor)),
        );
        assert!(state.baking.is_none());
        assert!(state.volume.is_none() && state.map.is_none());
        assert!(state.leaks.is_empty() && state.switchable_sheets.is_empty());
        assert_eq!(state.recovered, vec![descriptor]);
        assert_eq!(state.mode(3), 3);
        // Until the compatibility source reload arrives, keep this scene in
        // modern shading; its placeholder illumination cannot enter Classic.
        assert_eq!(state.mode(0), 3);
    }

    #[test]
    fn latest_source_selection_discards_stale_completion() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok((modern_scene(), None))).unwrap();
        let mut state = LightVolumeState {
            source_modern: false,
            nodes_lit: false,
            source_loading: Some((true, std::sync::Mutex::new(rx))),
            ..Default::default()
        };
        assert!(
            state
                .poll_source(Path::new("unused"), "unused", false)
                .is_none()
        );
        assert!(state.source_loading.is_none());
        assert!(!state.source_modern);
    }
    fn volume() -> bri_render::light_volume::LightVolume {
        bri_render::light_volume::LightVolume {
            origin: [0.0; 3],
            cell: 1.0,
            dims: [1; 3],
            texels: vec![[3, 4, 5, 255]],
            rays: 0,
        }
    }

    #[test]
    fn a_body_takes_the_light_of_the_room_it_stands_in() {
        let lit = bri_render::light_volume::LightVolume {
            origin: [0.0; 3],
            cell: 4.0,
            dims: [1; 3],
            texels: vec![[200, 160, 120, 255]],
            rays: 0,
        };
        let state = LightVolumeState {
            volume: Some(lit),
            ..Default::default()
        };
        let room = state.room_light([1.0, 0.0, 1.0], [2.0, 3.6, 2.0]);
        assert!(room[0] > room[1] && room[1] > room[2] && room[2] > 0.35);
        // Outside the volume, or with none, a body takes nothing from it.
        assert_eq!(
            state.room_light([9.0, 0.0, 9.0], [10.0, 3.6, 10.0]),
            [0.0; 3]
        );
        assert_eq!(
            LightVolumeState::default().room_light([1.0; 3], [2.0; 3]),
            [0.0; 3]
        );
    }

    #[test]
    fn a_held_item_in_a_lit_room_takes_the_room_light_under_the_scene_sun() {
        let state = LightVolumeState {
            volume: Some(bri_render::light_volume::LightVolume {
                origin: [0.0; 3],
                cell: 4.0,
                dims: [1; 3],
                texels: vec![[200, 160, 120, 255]],
                rays: 0,
            }),
            ..Default::default()
        };
        let light = state
            .actor_light(None, None, [1.0, 1.0, 1.0], [2.0, 2.0, 2.0])
            .expect("a lit room");
        assert!(light.scene_sun && light.ambient[0] > 0.4);
        // Outside any room light, and with no zones, the scene's own light stands.
        assert!(state.actor_light(None, None, [9.0; 3], [10.0; 3]).is_none());
        assert!(
            LightVolumeState::default()
                .actor_light(None, None, [1.0; 3], [2.0; 3])
                .is_none()
        );
    }

    #[test]
    fn the_maps_lamps_reach_bodies_nearest_first_at_their_run_time_colour() {
        let lamp = |x: f32| bri_render::map_lighting::MapLight {
            position: [x, 0.0, 0.0],
            color: [1.0, 0.5, 0.25],
            inner: 1.0,
            outer: 10.0,
            channel: None,
        };
        let cone = bri_render::scene::spot_words(Vec3::NEG_Y, 20.0, 40.0);
        let state = LightVolumeState {
            bound_mode: 3,
            recovered: vec![lamp(40.0), lamp(5.0), lamp(20.0), lamp(1.0)],
            // Lamp 1 is out, lamp 3 half bright, lamp 2 a spot.
            lamp_tints: vec![Vec3::ONE, Vec3::ZERO, Vec3::ONE, Vec3::splat(0.5)],
            spots: vec![(2, cone)],
            ..Default::default()
        };
        let lamps = state.actor_lamps(Vec3::ZERO, 8);
        let at: Vec<_> = lamps.iter().map(|l| l.position_radius[0]).collect();
        assert_eq!(at, vec![1.0, 20.0, 40.0]);
        assert_eq!(
            lamps[0].color,
            [0.5, 0.25, 0.125, bri_render::scene::ACTOR_LAMP]
        );
        // The spot keeps its cone; the plain lamps shine all round.
        assert_eq!(lamps[1].cone, cone);
        assert_eq!(lamps[0].cone, [0.0; 4]);
        assert_eq!(state.actor_lamps(Vec3::ZERO, 1).len(), 1);
    }

    #[test]
    fn mode_flips_keep_one_compatibility_ticket_and_queued_result() {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut state = LightVolumeState {
            baking: Some(std::sync::Mutex::new(rx)),
            compatibility_ticket: Some(CompatibilityTicket(cancelled.clone())),
            compatibility_source: Some(Arc::new(SceneData::default())),
            compatibility_started: true,
            light_shapes: vec![(7, Vec3::ZERO)],
            ..Default::default()
        };
        tx.send(Baked::Volume(volume())).unwrap();
        for _ in 0..100 {
            state.change_source(None, Path::new("unused"), Some(&[]));
            state.uploaded = true;
            state.poll_compatibility();
            assert!(
                state.volume.is_none(),
                "Dynamic must not consume legacy completion"
            );
            assert!(
                state.uploaded,
                "Legacy completion cannot invalidate Dynamic bindings"
            );
            state.change_source(None, Path::new("unused"), None);
            assert!(state.baking.is_some());
            assert!(Arc::ptr_eq(
                &state.compatibility_ticket.as_ref().unwrap().0,
                &cancelled
            ));
            assert!(!cancelled.load(std::sync::atomic::Ordering::Relaxed));
            assert_eq!(state.light_shapes, vec![(7, Vec3::ZERO)]);
        }
        state.poll_compatibility();
        assert_eq!(state.volume, Some(volume()));
        drop(tx);
        state.poll_compatibility();
        assert!(state.baking.is_none() && state.compatibility_source.is_none());
        state.change_source(None, Path::new("unused"), Some(&[]));
        state.change_source(None, Path::new("unused"), None);
        assert!(
            state.baking.is_none(),
            "Completed compatibility results must be reused"
        );
        assert_eq!(state.volume, Some(volume()));
    }

    #[test]
    fn compatibility_queue_has_only_the_latest_pending_input() {
        let queue = CompatibilityQueue::default();
        let mut tickets = Vec::new();
        let mut sources = Vec::new();
        let mut receivers = Vec::new();
        for i in 0..100 {
            let source = Arc::new(SceneData {
                id: format!("queued-{i}"),
                ..Default::default()
            });
            sources.push(Arc::downgrade(&source));
            let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (tx, rx) = std::sync::mpsc::channel();
            queue.enqueue(CompatibilityWork {
                source,
                cache: PathBuf::new(),
                cancelled: cancelled.clone(),
                tx,
            });
            tickets.push(CompatibilityTicket(cancelled));
            receivers.push(rx);
        }
        assert!(tickets[..99].iter().all(CompatibilityTicket::cancelled));
        assert!(
            sources[..99]
                .iter()
                .all(|source| source.upgrade().is_none())
        );
        assert!(receivers[..99].iter().all(|rx| matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        )));
        let active = queue.next();
        assert_eq!(active.source.id, "queued-99");
        assert!(!active.cancelled());
        assert!(queue.pending.lock().unwrap().is_none());
        // Dropping the active map ticket prevents delivery and entry to the
        // next expensive stage, without starting any constructor in this test.
        drop(tickets);
        assert!(active.cancelled());
        assert!(!active.send(Baked::Volume(volume())));
        assert!(matches!(
            receivers[99].try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }

    #[test]
    fn failed_compatibility_source_keeps_modern_lights_and_shadow_policy() {
        let descriptor = bri_render::map_lighting::MapLight {
            position: [1.0, 2.0, 3.0],
            color: [0.5; 3],
            inner: 0.0,
            outer: 20.0,
            channel: None,
        };
        for requested in [0, 2] {
            let mut state = LightVolumeState::start(
                &SceneData::default(),
                Path::new("unused"),
                Some(std::slice::from_ref(&descriptor)),
            );
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(Err("missing compatibility illumination".into()))
                .unwrap();
            state.source_loading = Some((false, std::sync::Mutex::new(rx)));
            for _ in 0..20 {
                assert!(
                    state
                        .poll_source(Path::new("unused"), "unused", false)
                        .is_none()
                );
                state.ensure_compatibility(Path::new("unused"));
                let mut settings = bri_ui::api::Settings::default();
                settings
                    .prefs
                    .insert(crate::graphics::LIGHTING.into(), requested.to_string());
                let intent = crate::graphics::Graphics::from_settings(&settings);
                let effective = intent.with_lighting(state.mode(requested));
                assert_eq!(intent.lighting, requested);
                assert_eq!(effective.lighting, 3);
                assert!(effective.shadows.unwrap().light_cubes);
                assert!(effective.brick_shadows || effective.lighting == 3);
                assert_ne!(effective.lighting, 0, "current map geometry still casts");
                assert_eq!(effective.lighting, 3, "current terrain still casts");
                assert_eq!(state.recovered, vec![descriptor]);
                assert!(state.baking.is_none() && state.source_loading.is_none());
            }
        }
    }
    #[test]
    fn returning_to_legacy_reapplies_retained_cleanup_without_rebaking() {
        use bri_render::map_lighting::{
            DynamicSheet, FitReport, MapLighting, TexelFix, VisibilityVolume,
        };
        let fix = TexelFix {
            image: 0,
            index: 0,
            rgba: [11, 22, 33, 255],
        };
        let sheets = vec![DynamicSheet {
            parts_image: 1,
            width: 1,
            height: 1,
            left: vec![13, 13, 13, 0],
            lights: Vec::new(),
            visibility: Vec::new(),
        }];
        let mut state = LightVolumeState {
            compatibility_started: true,
            map: Some(MapLighting {
                lights: Vec::new(),
                report: FitReport::default(),
                visibility: VisibilityVolume {
                    origin: [0.0; 3],
                    cell: 1.0,
                    dims: [1; 3],
                    texels: vec![[0; 8]],
                },
                residual: volume(),
                residual_all: volume(),
                leaks: vec![fix],
                dynamic: sheets.clone(),
            }),
            switchable_sheets: sheets.clone(),
            switchable_equipped: true,
            ..Default::default()
        };
        state.change_source(None, Path::new("unused"), Some(&[]));
        assert!(state.leaks.is_empty());
        state.change_source(None, Path::new("unused"), None);
        let mut images = vec![bri_render::scene::SceneImage::white()];
        bri_render::map_lighting::TexelFix::apply(&state.leaks, &mut images);
        assert_eq!(images[0].rgba, fix.rgba);
        assert_eq!(state.switchable_sheets, sheets);
        assert!(
            !state.switchable_equipped,
            "a fresh legacy source must equip its retained shares"
        );
        assert!(
            state.baking.is_none(),
            "the completed map did not start another job"
        );
    }

    #[test]
    fn a_sun_lights_a_body_only_where_the_map_lets_it_through() {
        use bri_content::regions::{Region, RegionMap, RegionSun};
        let regions = RegionMap {
            planes: Vec::new(),
            front: Vec::new(),
            back: Vec::new(),
            front_region: Vec::new(),
            back_region: Vec::new(),
            regions: vec![Region {
                suns: vec![RegionSun {
                    direction: [0.0, -1.0, 0.0],
                    color: [1.0; 3],
                    position: [0.0, 50.0, 0.0],
                }],
                ..Default::default()
            }],
            sound: None,
        };
        // A roof 10 units up over the origin, and nothing over x = 50.
        let mut scene = SceneData::default();
        for (x, z) in [(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0)] {
            scene.vertices.push(bri_render::scene::SceneVertex {
                position: [x, 10.0, z],
                normal: [0.0, -1.0, 0.0],
                uv: [0.0; 2],
                lightmap_uv: [0.0; 2],
                color: [1.0; 4],
                fx: [0.0; 4],
            });
        }
        scene.indices = vec![0, 1, 2];
        scene
            .materials
            .push(bri_render::scene::Material::vertex_lit("roof", 0));
        scene.batches.push(bri_render::scene::MeshBatch {
            zone: None,
            indices: 0..3,
            material: 0,
            center: [0.0; 3],
        });
        let index = bri_render::decals::ReceiverIndex::build(&scene);
        let sky = Some(Sky {
            scene: &scene,
            index: &index,
        });
        let state = LightVolumeState::default();
        let under = state
            .actor_light(Some(&regions), sky, [-1.0, 0.0, -1.0], [1.0, 2.0, 1.0])
            .unwrap();
        assert_eq!(
            (under.sun_count, under.sun_mask),
            (1, 0),
            "the roof hides the sun"
        );
        let open = state
            .actor_light(Some(&regions), sky, [49.0, 0.0, 0.0], [51.0, 2.0, 2.0])
            .unwrap();
        assert_eq!((open.sun_count, open.sun_mask), (1, 1));
        // With nothing to ask, every sun sees.
        let unasked = state
            .actor_light(Some(&regions), None, [-1.0, 0.0, -1.0], [1.0, 2.0, 1.0])
            .unwrap();
        assert_eq!(unasked.sun_mask, 1);
    }
}
