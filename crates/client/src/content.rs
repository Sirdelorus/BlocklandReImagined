//! Native-only content index and lazy session loading. No Torque reader or
//! original installation is needed by this module.
use anyhow::{Context, Result, ensure};
use bri_content::{
    brick::Catalog,
    collision::CollisionLibrary,
    effects::Library,
    scene::{Kind, Scene},
};
use bri_package::{
    environment::Environment,
    packages::{PackageSet, package_dir},
};
use bri_ui::{
    api::{BrickInfo, Choice, DatablockMenus, IconRef, MapInfo, PaintDivision},
    pack::Pack,
    schema::{PACK_SCHEMA_VERSION, UiPack},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::Digest;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

const INDEX_LIMIT: u64 = 32 * 1024 * 1024;
const GEOMETRY_LIMIT: u64 = 256 * 1024 * 1024;
/// A native model of a map bundle (a whole level is one model, 1.6 million
/// triangles in the largest so far).
const MAP_GEOMETRY_LIMIT: u64 = 1024 * 1024 * 1024;

/// How a source checkout creates or refreshes its content (tools/bootstrap.py).
pub const REGENERATE_HINT: &str = "If content packs are missing or out of date, regenerate them from a source checkout with: python tools/bootstrap.py --v20 \"<Blockland v20 folder>\" (docs/content-regeneration.md)";

/// Send-friendly handles for a background hosting/loading worker. These paths
/// contain generated native content only; Rc<Pack> never crosses threads.
#[derive(Debug, Clone)]
pub struct ContentPaths {
    pub root: PathBuf,
    /// The packages.json this content was resolved from.
    pub packages: PackageSet,
    /// Other packages adding weapons and vehicles to the base packages
    /// (`content_identity::kind_providers`).
    pub weapon_extras: Vec<(String, PathBuf)>,
    pub vehicle_extras: Vec<(String, PathBuf)>,
    pub brick_extras: Vec<(String, PathBuf)>,
    /// Each Add-On's print pack (`content_identity::print_providers`).
    pub print_extras: Vec<(String, PathBuf)>,
    /// Each Add-On's full-screen image pack
    /// (`content_identity::ui_image_providers`), for rules' `screen_image`.
    pub ui_image_extras: Vec<(String, PathBuf)>,
    /// Each Add-On's bot kinds file (`content_identity::bot_providers`).
    pub bot_extras: Vec<(String, PathBuf)>,
    /// The base game's converted map bundle, when a package fills the
    /// `map_bundle` role. Vanilla maps may live entirely in Add-On folders,
    /// and then no package fills it.
    pub map_bundle: Option<PathBuf>,
    /// Every map this content can load: the base bundle's and each
    /// enabled Add-On's ([`bri_sim::map_catalog`]).
    pub maps: bri_sim::map_catalog::MapCatalog,
    pub brick_catalog: PathBuf,
    pub geometry: PathBuf,
    pub effects: PathBuf,
    pub worlds: PathBuf,
    pub ui_pack: PathBuf,
    pub brick_materials: PathBuf,
    pub avatar: PathBuf,
    pub effects_runtime: PathBuf,
    pub audio: PathBuf,
    pub weather: PathBuf,
    pub foliage: PathBuf,
    pub weapons: PathBuf,
    pub item_presentation: PathBuf,
    pub weapon_debris: PathBuf,
    /// The base game's converted vehicles pack, when a package fills the
    /// `vehicles` role. The vehicles may live entirely in Add-On folders
    /// (the hollowed base stub was removed 2026-12-15), and then no
    /// package fills it.
    pub vehicles: Option<PathBuf>,
    pub events: PathBuf,
    pub tutorial: PathBuf,
    /// What every Host, Join and Change Map of this content builds alike,
    /// built once and shared by every clone of these paths. Loading
    /// content again makes new paths, so nothing outlives the packs it
    /// was built from.
    pub(crate) shared: Arc<SharedLoads>,
    /// The Environment window's Steam skies, grounds and waters (empty
    /// when setup had no Steam release); None for a package list without
    /// that role.
    pub environments: Option<PathBuf>,
}

/// See [`ContentPaths::shared`].
#[derive(Default)]
pub(crate) struct SharedLoads {
    map_content: std::sync::Mutex<Option<bri_net::map_content::MapContent>>,
    materials: std::sync::Mutex<Option<Arc<crate::materials::BrickMaterials>>>,
}
impl std::fmt::Debug for SharedLoads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedLoads").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WorldEntry {
    pub id: String,
    pub name: String,
    pub map_id: String,
    /// Validated package-local native filename, not an original BLS path.
    pub file: String,
    /// The provider pack's directory; `file` resolves against it (the
    /// `worlds` role pack, or an add-on carrying its own reference-world
    /// index).
    pub root: PathBuf,
    pub brick_count: usize,
    pub loadable: bool,
    /// Whether the conversion brought the save's picture along
    /// (`<stem>.jpg` beside `file`); `None` when the pack predates that.
    pub picture: Option<bool>,
}

pub use bri_net::map_content::LoadedMap;

pub struct ClientContent<P = Rc<Pack>> {
    pub paths: ContentPaths,
    pub ui_pack: P,
    pub maps: Vec<MapInfo>,
    pub bricks: Vec<BrickInfo>,
    /// Every brick's catalog entry, the base game's then each Add-On's
    /// (`bri_sim::definitions::catalog_with`).
    pub catalog: Catalog,
    /// Every brick the brick menu offers, stock then Add-On, with its
    /// orientation fix: the one list hosting, joining and Change Map use.
    pub selectable: Vec<(String, u8)>,
    pub paint: Vec<PaintDivision>,
    pub datablocks: DatablockMenus,
    pub worlds: Vec<WorldEntry>,
    /// Builds made for this game that ship with it (the repository's
    /// `saves/<Map>/`, carried in the worlds pack): Load Bricks lists them
    /// beside the converted originals.
    pub bundled_saves: Vec<WorldEntry>,
    pub effects: Library,
    pub weapons: bri_net::content_identity::WeaponContent,
    pub item_physics: bri_net::content_identity::ItemPhysicsContent,
    pub vehicles: bri_vehicles::Pack,
    /// Music-brick loops: (sound id, display name).
    pub music: Vec<(String, String)>,
    /// The drop-in tracks scanned from the content root's `addons/music` folder at
    /// load: what [`music`](Self::music) gained beyond the audio pack, by
    /// id, name and file, for the audio to decode when a track first plays.
    pub music_folder: Vec<bri_package::music_folder::Track>,
    /// Wrench event catalog and the sounds `playSound` may use.
    pub events: bri_events::Catalog,
    pub event_sounds: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

impl<P> ClientContent<P> {
    /// Move content between a worker's owned UI schema and the UI thread's cache.
    pub(crate) fn map_ui<Q>(self, convert: impl FnOnce(P) -> Q) -> ClientContent<Q> {
        let Self {
            paths,
            ui_pack,
            maps,
            bricks,
            catalog,
            selectable,
            paint,
            datablocks,
            worlds,
            bundled_saves,
            effects,
            weapons,
            item_physics,
            vehicles,
            music,
            music_folder,
            events,
            event_sounds,
            warnings,
        } = self;
        ClientContent {
            paths,
            ui_pack: convert(ui_pack),
            maps,
            bricks,
            catalog,
            selectable,
            paint,
            datablocks,
            worlds,
            bundled_saves,
            effects,
            weapons,
            item_physics,
            vehicles,
            music,
            music_folder,
            events,
            event_sounds,
            warnings,
        }
    }
}

#[derive(Deserialize)]
struct Bundle {
    schema_version: u32,
    maps: Vec<MapEntry>,
    assets: BTreeMap<String, String>,
    textures: BTreeMap<String, String>,
    #[serde(default)]
    bindings: Vec<TextureBinding>,
    #[serde(default)]
    lighting: BTreeMap<String, Lighting>,
    #[serde(default)]
    unresolved_textures: Vec<serde_json::Value>,
    #[serde(default)]
    environments: BTreeMap<String, bri_content::environment::Environment>,
}
#[derive(Deserialize)]
struct MapEntry {
    id: String,
    name: String,
    file: String,
    #[serde(default)]
    preview: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct TextureBinding {
    asset: String,
    texture: Option<String>,
}
#[derive(Default, Deserialize)]
struct Lighting {
    #[serde(default)]
    interiors: Vec<LightingFile>,
    #[serde(default)]
    terrain: Vec<LightingFile>,
}
#[derive(Deserialize)]
struct LightingFile {
    file: String,
    node: usize,
}
#[derive(Deserialize)]
struct CatalogAudit {
    resolved_meshes: Vec<MeshEntry>,
}
#[derive(Deserialize)]
struct MeshEntry {
    id: String,
    native_mesh: String,
}
#[derive(Deserialize)]
struct WorldReport {
    schema_version: u32,
    saves: Vec<WorldRecord>,
    /// Builds made for this game, copied in as they are (`import_saves`'s
    /// bundled folder); absent from a pack made before they shipped.
    #[serde(default)]
    bundled: Vec<WorldRecord>,
}
#[derive(Deserialize)]
struct WorldRecord {
    source: String,
    file: String,
    bricks: usize,
    /// Whether `import_saves` found the save's picture; absent from a pack
    /// converted before pictures travelled with their worlds.
    #[serde(default)]
    picture: Option<bool>,
}

fn read_json<T: DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    let file = fs::File::open(path)
        .with_context(|| format!("Opening native content {}", path.display()))?;
    ensure!(
        file.metadata()?.len() <= limit,
        "Native content file exceeds {limit} bytes: {}",
        path.display()
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Native content grew beyond limit: {}",
        path.display()
    );
    serde_json::from_slice(&bytes)
        .with_context(|| format!("Decoding native content {}", path.display()))
}

fn relative_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && !name.contains(['\\', ':', '\0', '<', '>', '"', '|', '?', '*']),
        "Invalid relative content path: {name}"
    );
    ensure!(
        name.split('/')
            .all(|s| !s.is_empty() && s != "." && s != ".." && !s.ends_with([' ', '.'])),
        "Ambiguous relative content path: {name}"
    );
    Ok(())
}

/// Resolve existing aliases before accepting a file. A junction/symlink inside
/// a package may not escape that package, even if its spelling looks relative.
fn contained(root: &Path, name: &str) -> Result<PathBuf> {
    relative_name(name)?;
    let root = root
        .canonicalize()
        .with_context(|| format!("Missing content directory {}", root.display()))?;
    let resolved = root
        .join(name)
        .canonicalize()
        .with_context(|| format!("Missing native content {name} in {}", root.display()))?;
    ensure!(
        resolved.starts_with(&root),
        "Content path escapes its package: {name}"
    );
    Ok(resolved)
}

fn file(root: &Path, name: &str, limit: u64) -> Result<PathBuf> {
    let path = contained(root, name)?;
    let meta = fs::metadata(&path)?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "Missing, oversized or non-file native asset: {}",
        path.display()
    );
    Ok(path)
}

impl ContentPaths {
    pub fn resolve(root: &Path, packages: &PackageSet) -> Result<Self> {
        packages.validate().into_result()?;
        let given = root;
        let root = root
            .canonicalize()
            .with_context(|| format!("Content directory {} is missing", root.display()))?;
        // Name every absent package at once so one regeneration run fixes them all.
        let missing: Vec<String> = packages
            .packages
            .iter()
            .filter(|p| !root.join(&p.dir).is_dir())
            .map(|p| format!("{} ({})", p.id, p.dir))
            .collect();
        ensure!(
            missing.is_empty(),
            "Content packages missing from {}: {}",
            given.display(),
            missing.join(", ")
        );
        let role = |role: &str| packages.role_dir(&root, role);
        let weapons = role("weapons")?;
        // The item-presentation pack was merged into the weapons pack: when its
        // role is absent, presentation.json and its models/textures share the
        // weapons directory.
        let item_presentation = role("item_presentation").unwrap_or_else(|_| weapons.clone());
        // The weapon-debris pack was merged into the weapons pack: when its
        // role is absent, pack.json and its shell models/textures
        // share the weapons directory.
        let weapon_debris = role("weapon_debris").unwrap_or_else(|_| weapons.clone());
        Ok(Self {
            map_bundle: role("map_bundle").ok(),
            maps: bri_net::map_content::catalog(&root, packages)?,
            brick_catalog: role("brick_catalog")?,
            geometry: role("geometry")?,
            effects: role("effects")?,
            worlds: role("worlds")?,
            ui_pack: role("ui_pack")?,
            brick_materials: role("brick_materials")?,
            avatar: role("avatar")?,
            effects_runtime: role("effects_runtime")?,
            audio: role("audio")?,
            weather: role("weather")?,
            foliage: role("foliage")?,
            weapons,
            item_presentation,
            weapon_debris,
            vehicles: role("vehicles").ok(),
            events: role("events")?,
            tutorial: role("tutorial")?,
            environments: role("environments").ok(),
            weapon_extras: bri_net::content_identity::kind_providers(
                &root,
                packages,
                "weapons.json",
            )?,
            vehicle_extras: bri_net::content_identity::kind_providers(
                &root,
                packages,
                "vehicles.json",
            )?,
            brick_extras: bri_net::content_identity::brick_catalog_providers(&root, packages)?,
            bot_extras: bri_net::content_identity::bot_providers(&root, packages)?,
            print_extras: bri_net::content_identity::print_providers(&root, packages)?,
            ui_image_extras: bri_net::content_identity::ui_image_providers(&root, packages)?,
            packages: packages.clone(),
            root,
            shared: Default::default(),
        })
    }

    /// The base weapons pack merged with every other package's.
    /// Where a game this client hosts loads its maps, Change Map included.
    /// Built once per content (see [`Self::shared`]): its weapons, brick
    /// geometry and brick definitions do not depend on the map. Hosting
    /// and joining still check the weapons on disk against startup's.
    pub fn map_content(&self) -> Result<bri_net::map_content::MapContent> {
        let mut kept = self
            .shared
            .map_content
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(content) = &*kept {
            return Ok(content.clone());
        }
        let content = bri_net::map_content::MapContent {
            maps: self.maps.clone(),
            brick_catalog: self.brick_catalog.clone(),
            geometry: self.geometry.clone(),
            tutorial: Some(self.tutorial.clone()),
            brick_extras: self.brick_extras.clone(),
            brick_geometry: bri_net::content_identity::brick_geometry_assets(
                &self.root,
                &self.packages,
            )?,
            weapons: self.weapon_content()?,
            environments: std::sync::Arc::new(bri_net::map_content::environments(
                &self.root,
                &self.packages,
            )?),
            definitions: Default::default(),
        };
        *kept = Some(content.clone());
        Ok(content)
    }
    /// Every brick surface and print image, decoded once per content (see
    /// [`Self::shared`]) rather than on every Host, Join and Change Map.
    pub fn materials(&self) -> Result<Arc<crate::materials::BrickMaterials>> {
        let mut kept = self
            .shared
            .materials
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(materials) = &*kept {
            return Ok(materials.clone());
        }
        let materials = Arc::new(crate::materials::BrickMaterials::load_with(
            &self.brick_materials,
            &self.print_extras,
        )?);
        *kept = Some(materials.clone());
        Ok(materials)
    }
    pub fn weapon_content(&self) -> Result<bri_net::content_identity::WeaponContent> {
        bri_net::content_identity::WeaponContent::load_with(&self.weapons, &self.weapon_extras)
    }
    pub fn item_physics(
        &self,
        weapons: &bri_net::content_identity::WeaponContent,
    ) -> Result<bri_net::content_identity::ItemPhysicsContent> {
        bri_net::content_identity::ItemPhysicsContent::load_with(
            &self.item_presentation,
            weapons,
            &self.weapon_extras,
        )
    }
    /// The base vehicles pack merged with every other package's.
    /// The bot kinds the enabled Add-Ons provide (`bots.json`): what a
    /// vehicle spawn brick may make besides vehicles.
    pub fn bot_kinds(&self) -> Result<Vec<bri_sim::bot_kind::BotKind>> {
        bri_net::content_identity::bot_kinds_from_files(&self.bot_extras)
    }
    pub fn vehicle_pack(&self) -> Result<bri_vehicles::Pack> {
        Ok(self.merged_vehicles()?.0)
    }
    /// [`Self::vehicle_pack`] with what merging left out or overrode.
    fn merged_vehicles(&self) -> Result<(bri_vehicles::Pack, Vec<bri_package::health::Problem>)> {
        let mut parts = Vec::new();
        for (dir, abs) in &self.vehicle_extras {
            let part = bri_vehicles::Pack::load(abs.join("vehicles.json"))?;
            part.verify_assets(abs)?;
            parts.push((dir.clone(), part));
        }
        // No package fills the `vehicles` role (the hollowed base stub was
        // removed 2026-12-15): the merged view is the Add-Ons' alone.
        let base = match &self.vehicles {
            Some(dir) => bri_vehicles::Pack::load(dir.join("vehicles.json"))?,
            None => bri_vehicles::Pack::empty(),
        };
        let (pack, problems) = base.merge(parts);
        pack.validate()?;
        Ok((pack, problems))
    }

    /// Hash every package this content loads. Blocking: run it on a worker.
    pub fn environment(&self) -> Result<Environment> {
        let started = std::time::Instant::now();
        let (environment, read) = Environment::load_counting(&self.root, &self.packages)?;
        bri_console::echo(format!(
            "Content hashes: {} packages checked in {} ms, {:.1} MB read",
            environment.packages.len(),
            started.elapsed().as_millis(),
            read as f64 / 1e6
        ));
        Ok(environment)
    }

    /// Expensive geometry decoding and collider construction belongs on the host
    /// worker. Only the requested saved world is read, never the whole corpus.
    pub fn load_map(&self, map_id: &str, world_id: Option<&str>) -> Result<LoadedMap> {
        self.load_map_with_palette(map_id, world_id, None)
    }

    /// A selected host colorset initializes a fresh world's palette. Saved
    /// reference worlds retain their own palette and cannot be overridden.
    pub fn load_map_with_palette(
        &self,
        map_id: &str,
        world_id: Option<&str>,
        palette: Option<&[[f32; 4]]>,
    ) -> Result<LoadedMap> {
        self.map_content()?
            .load(self.start_world(map_id, world_id, palette)?)
    }

    /// The world [`Self::load_map_with_palette`] loads the map with, as it
    /// is before loading (what a match recording keeps).
    pub fn start_world(
        &self,
        map_id: &str,
        world_id: Option<&str>,
        palette: Option<&[[f32; 4]]>,
    ) -> Result<bri_world::World> {
        ensure!(
            world_id.is_none() || palette.is_none(),
            "Cannot replace a saved world's colorset"
        );
        // Old saves and menu rules name vanilla maps by their v20 mission
        // ids; the loaders match a bundle's scenes by the catalog's exact
        // id, so normalize here — the one boundary every loaded world
        // crosses.
        let map_id = self
            .maps
            .canonical_id(map_id)
            .with_context(|| format!("Unknown native map {map_id}"))?;
        let root = self.maps.root(map_id)?;
        let bundle = load_bundle(root)?;
        let entry = bundle
            .maps
            .iter()
            .find(|m| m.id == map_id)
            .context("Selected map is missing from native map bundle")?;
        validate_scene(root, entry, &bundle)?;
        validate_catalog(self)?;
        Ok(if let Some(id) = world_id {
            let (saves, bundled) = self.world_entries()?;
            let entry = saves
                .iter()
                .chain(bundled.iter())
                .find(|w| w.id == id)
                .context("Unknown native reference-world ID")?;
            ensure!(
                self.maps.canonical_id(&entry.map_id) == Some(map_id),
                "Reference world belongs to another map: {}",
                entry.name
            );
            let path = file(
                &entry.root,
                &entry.file,
                bri_world::persistence::MAX_SAVE_BYTES,
            )?;
            let mut world = bri_world::persistence::load(&path)?;
            // The save names its map by whatever id it was written with
            // (a v20 mission id for old builds); the catalog's id is
            // canonical from here on.
            let saved = self
                .maps
                .canonical_id(&world.map_id)
                .with_context(|| format!("Saved world names unknown map {}", world.map_id))?;
            world.map_id = saved.to_string();
            ensure!(
                world.map_id == map_id && world.bricks.len() == entry.brick_count,
                "Native reference world metadata disagrees with its index"
            );
            world
        } else {
            let pack = load_ui_schema(&self.ui_pack)?;
            bri_world::World::new(
                entry.name.clone(),
                map_id.into(),
                palette.map_or_else(|| default_palette(&pack), |colors| Ok(colors.to_vec()))?,
            )
        })
    }

    /// The palette Change Map paints new worlds with: `palette`, or the
    /// default colorset.
    pub fn map_palette(&self, palette: Option<&[[f32; 4]]>) -> Result<Vec<[f32; 4]>> {
        palette.map_or_else(
            || default_palette(&load_ui_schema(&self.ui_pack)?),
            |colors| Ok(colors.to_vec()),
        )
    }
}

impl ClientContent {
    /// Loads the packages listed by `root/packages.json`, or the base game's
    /// packages when the content root has none.
    pub fn load(root: &Path) -> Result<Self> {
        Self::load_packages(root, &PackageSet::load_root(root)?)
    }

    /// [`Self::load_packages`], but an enabled Add-On that breaks loading
    /// is left out instead of stopping the game: each Add-On (a package
    /// without a base role) is tried out in turn, then all of them. Returns
    /// the content and, for each Add-On left out, why. Base content that
    /// does not load is still an error.
    pub fn load_leaving_out_broken(
        root: &Path,
        packages: &PackageSet,
    ) -> Result<(Self, Vec<String>)> {
        let error = match Self::load_packages(root, packages) {
            Ok(content) => return Ok((content, Vec::new())),
            Err(error) => error,
        };
        let add_ons: Vec<usize> = (0..packages.packages.len())
            .filter(|&i| packages.packages[i].role.is_none())
            .collect();
        if add_ons.is_empty() {
            return Err(error);
        }
        let without = |left_out: &[usize]| PackageSet {
            packages: packages
                .packages
                .iter()
                .enumerate()
                .filter(|(i, _)| !left_out.contains(i))
                .map(|(_, p)| p.clone())
                .collect(),
            ..packages.clone()
        };
        let reason = format!("{error:#}");
        // The last one first: the one most recently turned on, usually.
        for &i in add_ons.iter().rev() {
            if let Ok(content) = Self::load_packages(root, &without(&[i])) {
                let id = &packages.packages[i].id;
                eprintln!("Add-On {id} left out: {reason}");
                return Ok((content, vec![format!("{id}: {reason}")]));
            }
        }
        let content = Self::load_packages(root, &without(&add_ons)).map_err(|_| error)?;
        eprintln!("Every Add-On left out: {reason}");
        Ok((
            content,
            add_ons
                .iter()
                .map(|&i| format!("{}: {reason}", packages.packages[i].id))
                .collect(),
        ))
    }

    pub fn load_packages(root: &Path, packages: &PackageSet) -> Result<Self> {
        let paths = ContentPaths::resolve(root, packages)?;
        let weapons = paths.weapon_content()?;
        for problem in &weapons.problems {
            crate::add_on_health::report(problem.clone());
        }
        let item_physics = paths.item_physics(&weapons)?;
        let mut schema = load_ui_schema(&paths.ui_pack)?;
        install_death_icons(&mut schema, &weapons.pack, &paths.root, &paths.weapons)?;
        let paint = palette(&schema)?;
        // The base bundle, while a package fills the `map_bundle` role;
        // once the vanilla maps live entirely in Add-On folders there is
        // no bundle, and the folders' maps are all there is.
        let base_bundle = match &paths.map_bundle {
            Some(map_bundle) => Some(load_bundle(map_bundle)?),
            None => None,
        };
        let mut maps = Vec::new();
        let mut warnings = vec![
            "All 14 reference maps load native architecture, fixtures and water; Tutorial behavior, weather, foliage and full gameplay fidelity remain required.".into(),
            "Native brick materials include verified default print packages; complete historical vanilla inventory and exact material/color fidelity remain acceptance work.".into(),
            "Native item choices are loaded; complete item presentation and pickup/respawn fidelity still require gameplay verification.".into(),
            "Reference worlds include installed sample/community builds; their index is not vanilla certification.".into(),
            "Terrain streams around the camera and bodies at full detail with classic detail/emboss passes; underwater presentation and dynamic map-object behavior remain pending.".into(),
        ];
        // The base bundle's maps in the list. A bundle holds nothing but
        // integrated maps, so every entry loads and none is filtered.
        if let (Some(map_bundle), Some(bundle)) = (&paths.map_bundle, base_bundle.as_ref()) {
            for entry in &bundle.maps {
                validate_scene(map_bundle, entry, bundle)?;
                let legacy = entry.id.strip_prefix("v20/").unwrap_or(&entry.id);
                let display = schema
                    .maps
                    .iter()
                    .find(|m| m.mission.eq_ignore_ascii_case(legacy));
                let preview = display
                    .and_then(|m| m.preview.clone())
                    .filter(|id| schema.images.contains_key(id))
                    .map_or(IconRef::None, IconRef::Pack);
                maps.push(MapInfo {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    description: display.map(|m| m.description.clone()).unwrap_or_default(),
                    preview,
                });
            }
        }
        // Add-On maps follow the base game's, named by their own bundles.
        for source in paths.maps.iter().filter(|m| m.package.is_some()) {
            let bundle =
                load_bundle(&source.root).with_context(|| format!("Add-On map {}", source.id))?;
            let entry = bundle
                .maps
                .iter()
                .find(|m| m.id == source.id)
                .context("Add-On map is missing from its bundle")?;
            validate_scene(&source.root, entry, &bundle)
                .with_context(|| format!("Add-On map {}", source.id))?;
            let preview = install_map_preview(
                &mut schema,
                &source.root,
                &source.id,
                entry.preview.as_ref(),
                &mut warnings,
            );
            // A vanilla map now living in its Add-On folder keeps the
            // description the UI pack wrote for it: the pack names the
            // mission v20-relative (`Add-Ons/Map_Bedroom/bedroom.mis`), so
            // match it against the folder's own package name. A map no
            // pack describes stays "Add-On <package>" — player-facing,
            // never "package".
            let described = source.package.as_deref().and_then(|package| {
                let prefix = format!("add-ons/{}/", package.to_ascii_lowercase());
                schema
                    .maps
                    .iter()
                    .find(|m| m.mission.to_ascii_lowercase().starts_with(&prefix))
            });
            maps.push(MapInfo {
                id: source.id.clone(),
                name: source.name.clone(),
                description: described.map(|m| m.description.clone()).unwrap_or_else(|| {
                    format!("Add-On {}", source.package.as_deref().unwrap_or_default())
                }),
                preview,
            });
        }
        let mut catalog = validate_catalog(&paths)?;
        let mut bricks = Vec::new();
        let mut selectable: Vec<_> = catalog
            .bricks
            .iter()
            .filter(|b| b.selectable())
            .map(|b| (b.id.clone(), b.orientation_fix))
            .collect();
        let mut shape_icons = BTreeMap::new();
        for entry in catalog.bricks.iter().filter(|b| b.selectable()) {
            let icon = base_icon(&entry.icon_source);
            ensure!(
                schema.images.contains_key(&icon),
                "UI pack lacks selectable brick icon {icon} for {}",
                entry.id
            );
            shape_icons
                .entry(entry.mesh_id.clone())
                .or_insert_with(|| icon.clone());
            bricks.push(BrickInfo {
                id: entry.id.clone(),
                ui_name: entry.display_name.clone(),
                category: entry.category.clone(),
                subcategory: entry.subcategory.clone(),
                icon: IconRef::Pack(icon),
            });
        }
        for (dir, catalog_dir) in &paths.brick_extras {
            install_package_bricks(
                &mut schema,
                &mut bricks,
                &mut selectable,
                dir,
                catalog_dir,
                &shape_icons,
            )
            .with_context(|| format!("Loading bricks of {dir}"))?;
        }
        for (dir, assets) in &paths.print_extras {
            install_print_icons(&mut schema, dir, assets);
        }
        let mut ui_pixels_left = bri_content::screen_image::ImagePack::MAX_SET_PIXELS;
        for (dir, assets) in &paths.ui_image_extras {
            install_ui_images(&mut schema, dir, assets, &mut ui_pixels_left);
        }
        // Add-On bricks are named, printed and wrenched like base ones.
        bri_sim::definitions::extend_catalog(&mut catalog, &paths.brick_extras)?;
        let effects: Library = read_json(
            &file(&paths.effects, "effects.json", INDEX_LIMIT)?,
            INDEX_LIMIT,
        )?;
        effects
            .validate()
            .context("Invalid native effect catalog")?;
        for name in effects.textures.values() {
            file(&paths.effects, name, INDEX_LIMIT)?;
        }
        let mut datablocks = DatablockMenus::new();
        datablocks.insert(
            "ItemData".into(),
            weapons
                .item_choices
                .iter()
                .map(|(id, name)| Choice {
                    id: id.clone(),
                    name: name.clone(),
                })
                .collect(),
        );
        datablocks.insert(
            "FxLightData".into(),
            effects
                .lights
                .iter()
                .filter(|e| !e.name.is_empty())
                .map(|e| Choice {
                    id: e.id.clone(),
                    name: e.name.clone(),
                })
                .collect(),
        );
        datablocks.insert(
            "ParticleEmitterData".into(),
            effects
                .emitters
                .iter()
                .filter(|e| !e.name.is_empty())
                .map(|e| Choice {
                    id: e.id.clone(),
                    name: e.name.clone(),
                })
                .collect(),
        );
        // Every provider pack's index, merged: the `worlds` role pack first,
        // then add-ons carrying their own reference-world saves.
        let (worlds, bundled_saves) = paths.world_entries()?;
        if let Some(bundle) = &base_bundle
            && !bundle.unresolved_textures.is_empty()
        {
            warnings.push(format!(
                "Map bundle reports {} unresolved textures",
                bundle.unresolved_textures.len()
            ));
        }
        let (vehicles, vehicle_problems) =
            paths.merged_vehicles().context("Loading native vehicles")?;
        vehicle_problems
            .into_iter()
            .for_each(crate::add_on_health::report);
        let music_folder = dropin_music(&paths.root, &paths.audio);
        let mut music = music_choices(&paths.audio)?;
        for track in &music_folder {
            // The audio pack's own ids never carry the `music:` prefix,
            // but a track named alike is listed once, the pack's first.
            if !music.iter().any(|(id, _)| id == &track.id) {
                music.push((track.id.clone(), track.name.clone()));
            }
        }
        let event_sounds = event_sound_choices(&paths.audio)?;
        let events = bri_events::Catalog::load(paths.events.join("catalog.json"))
            .context("Loading the wrench event catalog")?;
        Ok(Self {
            vehicles,
            music,
            music_folder,
            events,
            event_sounds,
            ui_pack: Rc::new(Pack::from_parts(schema, paths.ui_pack.clone())),
            paths,
            maps,
            bricks,
            catalog,
            selectable,
            paint,
            datablocks,
            worlds,
            bundled_saves,
            effects,
            weapons,
            item_physics,
            warnings,
        })
    }

    pub fn load_map(&self, map_id: &str, world_id: Option<&str>) -> Result<LoadedMap> {
        self.paths.load_map(map_id, world_id)
    }
}

/// Optional native map art uses the existing UI image path, never a renderer
/// handle or a basename shared with another package. Bad art leaves the map usable.
fn install_map_preview(
    schema: &mut UiPack,
    root: &Path,
    map: &str,
    metadata: Option<&serde_json::Value>,
    warnings: &mut Vec<String>,
) -> IconRef {
    let Some(metadata) = metadata else {
        return IconRef::None;
    };
    let result = (|| -> Result<(String, bri_ui::schema::ImageEntry)> {
        let image: bri_content::environment::Image = serde_json::from_value(metadata.clone())?;
        ensure!(
            image.width > 0
                && image.height > 0
                && image.width <= 8192
                && image.height <= 8192
                && u64::from(image.width) * u64::from(image.height) <= 16_777_216,
            "Invalid map preview dimensions"
        );
        let path = file(root, &image.file, 4 * 1024 * 1024)?;
        let bytes = fs::read(&path)?;
        ensure!(
            format!("{:x}", sha2::Sha256::digest(&bytes)) == image.sha256,
            "Map preview checksum mismatch"
        );
        let mut reader =
            image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
        let expected = image::ImageFormat::from_path(&path)?;
        ensure!(
            matches!(expected, image::ImageFormat::Png | image::ImageFormat::Jpeg)
                && reader.format() == Some(expected),
            "Map preview format disagrees with native image extension"
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader.decode()?;
        ensure!(
            (decoded.width(), decoded.height()) == (image.width, image.height),
            "Map preview dimensions disagree with image"
        );
        let id = format!("native-map-preview/{map}");
        ensure!(
            !schema.images.contains_key(&id),
            "Duplicate map preview image identity"
        );
        Ok((
            id,
            bri_ui::schema::ImageEntry {
                file: path.to_string_lossy().into_owned(),
                source: image.source,
                sha256: image.sha256,
                width: image.width,
                height: image.height,
            },
        ))
    })();
    match result {
        Ok((id, image)) => {
            schema.images.insert(id.clone(), image);
            IconRef::Pack(id)
        }
        Err(error) => {
            warnings.push(format!(
                "Map {map} preview unavailable: {error:#}; using menu placeholder"
            ));
            IconRef::None
        }
    }
}

/// Music bricks play the `music-brick:*` loops declared by the audio pack.
/// Sounds the `playSound` event may play: (sound id, name).
fn event_sound_choices(audio: &Path) -> Result<Vec<(String, String)>> {
    let manifest: serde_json::Value =
        read_json(&file(audio, "manifest.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
    Ok(manifest["sounds"]
        .as_array()
        .context("Audio manifest has no sounds")?
        .iter()
        .filter(|s| {
            s["lists"]
                .as_array()
                .is_some_and(|l| l.iter().any(|v| v == "event-param:Sound"))
        })
        .filter_map(|s| {
            let id = s["id"].as_str()?.to_string();
            let name = s["ui_name"]
                .as_str()
                .or(s["name"].as_str())
                .unwrap_or(&id)
                .to_string();
            Some((id, name))
        })
        .collect())
}
fn music_choices(audio: &Path) -> Result<Vec<(String, String)>> {
    #[derive(Deserialize)]
    struct Trigger {
        key: String,
        sound: String,
    }
    #[derive(Deserialize)]
    struct Manifest {
        triggers: Vec<Trigger>,
    }
    let manifest: Manifest = read_json(&file(audio, "manifest.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
    Ok(manifest
        .triggers
        .into_iter()
        .filter_map(|t| {
            let name = t.key.strip_prefix("music-brick:")?;
            Some((t.sound, name.replace('_', " ").trim().to_string()))
        })
        .collect())
}

/// The drop-in tracks in the content root's `addons/music` folder: every playable
/// file the audio pack does not manage, named by its path. Problems are
/// warned by name — a personal folder never fails the load, and its
/// warnings stay out of the counted fallbacks, which the push gate polices
/// against stock content.
pub fn dropin_music(root: &Path, audio: &Path) -> Vec<bri_package::music_folder::Track> {
    let manifest = file(audio, "manifest.json", INDEX_LIMIT)
        .and_then(|path| read_json(&path, INDEX_LIMIT))
        .unwrap_or_default();
    let scan =
        bri_package::music_folder::scan(root, &bri_package::music_folder::pack_managed(&manifest));
    for problem in &scan.problems {
        bri_console::warn(format!(
            "Music folder {}: {}",
            problem.relative, problem.reason
        ));
    }
    scan.tracks
}

fn load_bundle(root: &Path) -> Result<Bundle> {
    let bundle: Bundle = read_json(&file(root, "bundle.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
    ensure!(
        bundle.schema_version == 1,
        "Unsupported native map-bundle schema {}",
        bundle.schema_version
    );
    ensure!(
        bundle.maps.len() <= 1024 && bundle.assets.len() <= 65536,
        "Oversized native map index"
    );
    let mut ids = BTreeSet::new();
    for entry in &bundle.maps {
        ensure!(
            ids.insert(&entry.id),
            "Duplicate native map ID {}",
            entry.id
        );
        file(root, &entry.file, INDEX_LIMIT)?;
    }
    for name in bundle.assets.values() {
        file(root, name, MAP_GEOMETRY_LIMIT)?;
    }
    for name in bundle.textures.values() {
        file(root, name, INDEX_LIMIT)?;
    }
    for (map, environment) in &bundle.environments {
        ensure!(ids.contains(map), "Environment references an unknown map");
        environment.validate()?;
        for image in environment
            .faces
            .iter()
            .chain(environment.reflection.iter())
            .chain(environment.clouds.iter().map(|c| &c.image))
        {
            file(root, &image.file, INDEX_LIMIT)?;
        }
    }
    for binding in &bundle.bindings {
        ensure!(
            bundle.assets.contains_key(&binding.asset),
            "Texture binding has unknown asset {}",
            binding.asset
        );
        if let Some(name) = &binding.texture {
            file(root, name, INDEX_LIMIT)?;
        }
    }
    for (id, light) in &bundle.lighting {
        ensure!(
            bundle.maps.iter().any(|m| &m.id == id),
            "Lighting has unknown map ID {id}"
        );
        for entry in light.interiors.iter().chain(&light.terrain) {
            file(root, &entry.file, INDEX_LIMIT)?;
        }
    }
    Ok(bundle)
}

fn validate_scene(root: &Path, entry: &MapEntry, bundle: &Bundle) -> Result<()> {
    let scene: Scene = read_json(&file(root, &entry.file, INDEX_LIMIT)?, INDEX_LIMIT)?;
    ensure!(
        scene.schema_version == 1 && scene.id == entry.id,
        "Native scene schema/identity mismatch: {}",
        entry.id
    );
    ensure!(
        !scene.nodes.is_empty() && scene.nodes.len() <= 65536,
        "Invalid native scene node count"
    );
    let mut physics = false;
    let mut spawn = false;
    for (i, node) in scene.nodes.iter().enumerate() {
        ensure!(
            node.transform.iter().all(|v| v.is_finite()),
            "Non-finite scene transform in {}",
            node.name
        );
        ensure!(
            node.parent.is_none_or(|p| p < i),
            "Invalid/cyclic scene parent at node {i}"
        );
        // A map Add-On's own models collide through their collision detail.
        if matches!(node.kind, Kind::Interior | Kind::Terrain)
            || (matches!(node.kind, Kind::StaticModel) && node.asset.is_some())
        {
            let asset = node
                .asset
                .as_ref()
                .context("Physical scene node lacks asset")?;
            ensure!(
                bundle.assets.contains_key(asset),
                "Scene references missing geometry {asset}"
            );
            physics = true;
        }
        spawn |= matches!(node.kind, Kind::Spawn);
    }
    ensure!(
        physics && spawn,
        "Native scene lacks physical geometry or authored spawn: {}",
        entry.id
    );
    if let Some(light) = bundle.lighting.get(&entry.id) {
        ensure!(
            light
                .interiors
                .iter()
                .chain(&light.terrain)
                .all(|l| l.node < scene.nodes.len()),
            "Lighting references missing scene node"
        );
    }
    Ok(())
}

fn validate_catalog(paths: &ContentPaths) -> Result<Catalog> {
    let catalog: Catalog = read_json(
        &file(&paths.brick_catalog, "stock-catalog.json", INDEX_LIMIT)?,
        INDEX_LIMIT,
    )?;
    let audit: CatalogAudit = read_json(
        &file(&paths.brick_catalog, "catalog-audit.json", INDEX_LIMIT)?,
        INDEX_LIMIT,
    )?;
    let collisions: CollisionLibrary = read_json(
        &file(&paths.brick_catalog, "native-collisions.json", INDEX_LIMIT)?,
        INDEX_LIMIT,
    )?;
    ensure!(
        catalog.schema_version == 1 && collisions.schema_version == 1,
        "Unsupported native brick/collision catalog schema"
    );
    ensure!(
        !catalog.bricks.is_empty() && catalog.bricks.len() <= 65536,
        "Invalid native brick catalog count"
    );
    let mut ids = BTreeSet::new();
    for brick in &catalog.bricks {
        ensure!(
            !brick.id.is_empty() && ids.insert(brick.id.as_str()),
            "Duplicate/empty brick ID {}",
            brick.id
        );
    }
    let mut mesh_ids = BTreeSet::new();
    for mesh in &audit.resolved_meshes {
        ensure!(
            mesh_ids.insert(mesh.id.as_str()) && ids.contains(mesh.id.as_str()),
            "Duplicate/unbound native mesh ID {}",
            mesh.id
        );
        ensure!(
            mesh.native_mesh.ends_with(".brick.json"),
            "Expected native brick JSON: {}",
            mesh.native_mesh
        );
        file(&paths.geometry, &mesh.native_mesh, GEOMETRY_LIMIT)?;
    }
    ensure!(
        mesh_ids == ids,
        "Native mesh bindings do not cover the brick catalog"
    );
    let mut collision_ids = BTreeSet::new();
    for body in &collisions.bodies {
        body.validate()?;
        ensure!(
            collision_ids.insert(body.id.as_str()),
            "Duplicate collision ID {}",
            body.id
        );
    }
    ensure!(
        collision_ids == ids,
        "Native collision bindings do not cover the brick catalog"
    );
    Ok(catalog)
}

/// Kill messages name add-on death icons (`AddDamageType`) that live in the
/// weapon pack as original bytes; the UI draws them beside its own images.
/// `content_root` is the content directory the merged packages' stamped
/// `dir`s are relative to; `root` is the base weapons pack's own directory.
fn install_death_icons(
    schema: &mut UiPack,
    weapons: &bri_weapons::Pack,
    content_root: &Path,
    root: &Path,
) -> Result<()> {
    for (key, id) in weapons
        .damage_types
        .iter()
        .flat_map(|(key, t)| t.icons().map(move |id| (key, id)))
    {
        if schema.images.contains_key(&id) {
            continue;
        }
        let source = format!("{id}.png");
        let resource = weapons
            .resources
            .iter()
            .find(|r| r.path.eq_ignore_ascii_case(&source));
        let entry = (|| -> Result<bri_ui::schema::ImageEntry> {
            let (resource, native) = resource
                .and_then(|r| Some((r, r.native_file.as_deref()?)))
                .with_context(|| format!("Weapon pack lacks death icon {id}"))?;
            let path = file(
                &bri_weapons::resource_root(content_root, root, resource),
                native,
                INDEX_LIMIT,
            )?;
            let bytes = fs::read(&path)?;
            ensure!(
                format!("{:x}", sha2::Sha256::digest(&bytes)) == resource.sha256,
                "Death icon checksum mismatch: {id}"
            );
            let (width, height) = image::ImageReader::new(std::io::Cursor::new(&bytes))
                .with_guessed_format()?
                .into_dimensions()?;
            ensure!(
                width > 0 && height > 0 && width <= 256 && height <= 256,
                "Invalid death icon size: {id}"
            );
            Ok(bri_ui::schema::ImageEntry {
                file: path.to_string_lossy().into_owned(),
                width,
                height,
                sha256: resource.sha256.clone(),
                source: resource.path.clone(),
            })
        })();
        // An Add-On's death icon that does not load leaves the kill message
        // as text (`crate::cosmetic`).
        let owner = resource
            .and_then(|r| {
                let dir = r.package.as_ref()?;
                Some(bri_package::library::add_on_label(
                    &bri_weapons::resource_root(content_root, root, r),
                    dir,
                ))
            })
            .or_else(|| key.split_once(':').map(|(package, _)| package.to_string()));
        match (entry, owner) {
            (Ok(entry), _) => {
                schema.images.insert(id, entry);
            }
            (Err(error), Some(dir)) => {
                crate::cosmetic::add_on_fault(&dir, &source, format!("{error:#}"));
            }
            (Err(error), None) => return Err(error),
        }
    }
    Ok(())
}
/// The UI pack's key for a base game brick's `iconName`.
fn base_icon(source: &str) -> String {
    let icon = source.replace('\\', "/").to_ascii_lowercase();
    icon.strip_suffix(".png")
        .or_else(|| icon.strip_suffix(".jpg"))
        .unwrap_or(&icon)
        .to_string()
}
/// An Add-On print pack's icons, under the key the print selector names
/// them by (`ToolUi::new`): the original package and icon path, as the base
/// game's are. An icon that does not load leaves its print without one
/// (`crate::cosmetic`).
fn install_print_icons(schema: &mut UiPack, dir: &str, assets: &Path) {
    let pack = file(assets, "prints.json", INDEX_LIMIT)
        .and_then(|path| read_json::<bri_content::brick_materials::PrintPack>(&path, INDEX_LIMIT));
    let pack = match pack {
        Ok(pack) => pack,
        Err(error) => {
            let label = bri_package::library::add_on_label(assets.parent().unwrap_or(assets), dir);
            crate::cosmetic::add_on_fault(&label, "prints.json", format!("{error:#}"));
            return;
        }
    };
    for print in &pack.prints {
        let icon = &print.icon;
        let Some(key) = print_icon_key(icon) else {
            continue;
        };
        let loaded = file(assets, &icon.path, INDEX_LIMIT).and_then(|path| {
            let bytes = fs::read(&path)?;
            ensure!(
                format!("{:x}", sha2::Sha256::digest(&bytes)) == icon.sha256,
                "Print icon checksum mismatch: {}",
                print.id
            );
            Ok(path)
        });
        match loaded {
            Ok(path) => {
                schema.images.insert(
                    key,
                    bri_ui::schema::ImageEntry {
                        file: path.to_string_lossy().into_owned(),
                        width: icon.width,
                        height: icon.height,
                        sha256: icon.sha256.clone(),
                        source: format!(
                            "{}:{}",
                            icon.source.archive.as_deref().unwrap_or_default(),
                            icon.source.path
                        ),
                    },
                );
            }
            Err(error) => {
                let label =
                    bri_package::library::add_on_label(assets.parent().unwrap_or(assets), dir);
                crate::cosmetic::add_on_fault(&label, &icon.path, format!("{error:#}"));
            }
        }
    }
}
/// The UI pack key of a print's icon: its original package and file
/// (`add-ons/print_letters_default/icons/a`).
pub(crate) fn print_icon_key(icon: &bri_content::brick_materials::Image) -> Option<String> {
    let archive = icon.source.archive.as_deref()?.strip_suffix(".zip")?;
    let source = icon.source.path.strip_suffix(".png")?;
    Some(format!("{archive}/{source}").to_ascii_lowercase())
}
/// An Add-On's full-screen image pack (`assets/ui-images.json`): UI-pack keys
/// for bitmaps the package stores on disk, so a rule's `screen_image` can name
/// them. A frame that does not load leaves its key missing (the board shows
/// what loaded); each failure is reported once (`crate::cosmetic`).
use bri_content::screen_image::ImagePack as UiImagePack;

fn install_ui_images(schema: &mut UiPack, dir: &str, assets: &Path, pixels_left: &mut u64) {
    let pack = file(assets, "ui-images.json", INDEX_LIMIT)
        .and_then(|path| read_json::<UiImagePack>(&path, INDEX_LIMIT));
    let pack = match pack {
        Ok(pack) => pack,
        Err(error) => {
            let label = bri_package::library::add_on_label(assets.parent().unwrap_or(assets), dir);
            crate::cosmetic::add_on_fault(&label, "ui-images.json", format!("{error:#}"));
            return;
        }
    };
    let owner = assets
        .parent()
        .and_then(|p| fs::read(p.join("package.json")).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["id"].as_str().map(str::to_owned));
    let Some(owner) = owner.filter(|id| bri_package::id::namespace_problem(id).is_none()) else {
        crate::cosmetic::add_on_fault(dir, "ui-images.json", "Missing package identity");
        return;
    };
    if let Err(error) = pack.validate(&owner) {
        crate::cosmetic::add_on_fault(dir, "ui-images.json", error);
        return;
    }
    if pack.pixels() > *pixels_left {
        crate::cosmetic::add_on_fault(
            dir,
            "ui-images.json",
            "Enabled UI image indexes exceed 64 million pixels",
        );
        return;
    }
    *pixels_left -= pack.pixels();
    for entry in &pack.images {
        let loaded = file(assets, &entry.file, INDEX_LIMIT).and_then(|path| {
            ensure!(
                !schema.images.contains_key(&entry.key),
                "Duplicate UI image key {}",
                entry.key
            );
            let bytes = fs::read(&path)?;
            entry.verify(&bytes)?;
            Ok(path)
        });
        match loaded {
            Ok(path) => {
                schema.images.insert(
                    entry.key.clone(),
                    bri_ui::schema::ImageEntry {
                        file: path.to_string_lossy().into_owned(),
                        width: entry.width,
                        height: entry.height,
                        sha256: entry.sha256.clone(),
                        source: format!("{dir}/{}", entry.file),
                    },
                );
            }
            Err(error) => {
                let label =
                    bri_package::library::add_on_label(assets.parent().unwrap_or(assets), dir);
                crate::cosmetic::add_on_fault(&label, &entry.file, format!("{error:#}"));
            }
        }
    }
}
/// Another package's selectable bricks join the brick menu under the
/// category and subcategory they declare, with the icons the package stores
/// beside its catalog (`brick-icons.json`, written by `bri-import-addon`).
fn install_package_bricks(
    schema: &mut UiPack,
    bricks: &mut Vec<BrickInfo>,
    selectable: &mut Vec<(String, u8)>,
    dir: &str,
    catalog_dir: &Path,
    shape_icons: &BTreeMap<String, String>,
) -> Result<()> {
    #[derive(Deserialize)]
    struct Icons {
        icons: BTreeMap<String, bri_ui::schema::ImageEntry>,
    }
    let catalog: Catalog = read_json(
        &file(catalog_dir, "stock-catalog.json", INDEX_LIMIT)?,
        INDEX_LIMIT,
    )?;
    let icons = if catalog_dir.join("brick-icons.json").is_file() {
        read_json::<Icons>(
            &file(catalog_dir, "brick-icons.json", INDEX_LIMIT)?,
            INDEX_LIMIT,
        )?
        .icons
    } else {
        BTreeMap::new()
    };
    for entry in catalog.bricks.iter().filter(|b| b.selectable()) {
        let loaded = icons.get(&entry.icon_source).map(|image| -> Result<_> {
            let path = file(catalog_dir, &image.file, INDEX_LIMIT)?;
            let bytes = fs::read(&path)?;
            ensure!(
                format!("{:x}", sha2::Sha256::digest(&bytes)) == image.sha256,
                "Brick icon checksum mismatch: {}",
                entry.id
            );
            Ok(bri_ui::schema::ImageEntry {
                file: path.to_string_lossy().into_owned(),
                ..image.clone()
            })
        });
        // A brick icon that does not load leaves the brick without one
        // (`crate::cosmetic`), as a brick with no icon already shows.
        let icon = match loaded {
            Some(Ok(image)) => {
                schema.images.insert(entry.icon_source.clone(), image);
                IconRef::Pack(entry.icon_source.clone())
            }
            Some(Err(error)) => {
                let label = bri_package::library::add_on_label(
                    catalog_dir.parent().unwrap_or(catalog_dir),
                    dir,
                );
                crate::cosmetic::add_on_fault(&label, &entry.icon_source, format!("{error:#}"));
                IconRef::None
            }
            // A brick built on a base game brick shows its own base game
            // icon, else the icon of the base brick whose shape it reuses.
            None => Some(base_icon(&entry.icon_source))
                .filter(|icon| schema.images.contains_key(icon))
                .or_else(|| shape_icons.get(&entry.mesh_id).cloned())
                .map_or(IconRef::None, IconRef::Pack),
        };
        bricks.push(BrickInfo {
            id: entry.id.clone(),
            ui_name: entry.display_name.clone(),
            category: entry.category.clone(),
            subcategory: entry.subcategory.clone(),
            icon,
        });
        selectable.push((entry.id.clone(), entry.orientation_fix));
    }
    Ok(())
}
fn load_ui_schema(root: &Path) -> Result<UiPack> {
    let pack: UiPack = read_json(&file(root, "ui-pack.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
    ensure!(
        pack.schema_version == PACK_SCHEMA_VERSION,
        "Unsupported UI pack schema {}",
        pack.schema_version
    );
    for (id, image) in &pack.images {
        ensure!(
            image.width > 0
                && image.height > 0
                && image.width <= 8192
                && image.height <= 8192
                && u64::from(image.width) * u64::from(image.height) <= 16_777_216,
            "Invalid UI image size: {id}"
        );
        file(root, &image.file, INDEX_LIMIT)?;
    }
    for (id, font) in &pack.fonts {
        ensure!(
            font.glyphs.len() == 256 && !font.sheets.is_empty() && font.sheets.len() <= 64,
            "Invalid UI font {id}"
        );
        for sheet in &font.sheets {
            file(root, sheet, INDEX_LIMIT)?;
        }
        ensure!(
            font.glyphs
                .iter()
                .flatten()
                .all(|g| (g.sheet as usize) < font.sheets.len()),
            "UI font glyph references missing sheet: {id}"
        );
    }
    for style in pack.styles.values() {
        if let Some(font) = &style.font {
            ensure!(
                pack.fonts.contains_key(font),
                "UI style references missing font {font}"
            );
        }
    }
    for id in pack.skins.keys() {
        ensure!(
            pack.images.contains_key(id),
            "UI skin references missing bitmap {id}"
        );
    }
    Ok(pack)
}

fn default_palette(pack: &UiPack) -> Result<Vec<[f32; 4]>> {
    Ok(palette(pack)?.into_iter().flat_map(|p| p.colors).collect())
}

fn palette(pack: &UiPack) -> Result<Vec<PaintDivision>> {
    let paint: Vec<_> = pack
        .data
        .brick_colorset
        .iter()
        .map(|d| PaintDivision {
            name: d.name.clone(),
            colors: d.colors.clone(),
        })
        .collect();
    let count: usize = paint.iter().map(|d| d.colors.len()).sum();
    ensure!(
        (1..=256).contains(&count)
            && paint
                .iter()
                .flat_map(|d| &d.colors)
                .flatten()
                .all(|c| c.is_finite() && (0.0..=1.0).contains(c)),
        "Invalid native default paint palette"
    );
    Ok(paint)
}

/// The map a v20 `saves/<folder>/` belongs to, by the v20 mission id the
/// saves and rules still name it by. v20 names the folder after the
/// mission's `saveName`, which every Slate variant shares with Slate and the
/// dark rooms share with their lit ones, so the base map stands for them.
/// Wherever the map lives now — base bundle or Add-On folder — the map
/// catalog resolves these ids to it.
pub fn map_for_save_folder(folder: &str) -> Option<&'static str> {
    Some(match folder.to_ascii_lowercase().as_str() {
        "bedroom" => "v20/add-ons/map_bedroom/bedroom.mis",
        "kitchen" => "v20/add-ons/map_kitchen/kitchen.mis",
        "slopes" => "v20/add-ons/map_slopes/slopes.mis",
        "slate" => "v20/add-ons/map_slate/slate.mis",
        "tutorial" => bri_sim::tutorial::MAP_ID,
        _ => return None,
    })
}

/// Every package contributing reference worlds: the `worlds` role pack
/// first (required), then any other package whose root `report.json` is a
/// schema-1 reference-world index. An add-on can carry its own saves this
/// way — SpeedKart's gamemode ships its tracks beside its rules.
fn world_providers(root: &Path, packages: &PackageSet) -> Result<Vec<PathBuf>> {
    let mut out = vec![package_dir(root, packages.role("worlds")?)?];
    for package in &packages.packages {
        if package.role.as_deref() == Some("worlds") {
            continue;
        }
        let dir = match package_dir(root, package) {
            Ok(dir) => dir,
            Err(_) => continue,
        };
        // A root report.json counts as a worlds index only when it sniffs
        // as one: schema 1 with save records. The other packs' reports
        // (effects, tutorial) lack the fields or use another schema and are
        // skipped.
        let path = dir.join("report.json");
        let meta = fs::metadata(&path).ok();
        if !meta.is_some_and(|m| m.is_file() && m.len() <= INDEX_LIMIT) {
            continue;
        }
        #[derive(Deserialize)]
        struct WorldsIndexSniff {
            schema_version: u32,
            saves: Vec<WorldRecord>,
        }
        let bytes = fs::read(&path)
            .with_context(|| format!("Reading native content {}", path.display()))?;
        // An index with no saves at all is not a worlds provider.
        if !serde_json::from_slice::<WorldsIndexSniff>(&bytes)
            .is_ok_and(|index| index.schema_version == 1 && !index.saves.is_empty())
        {
            continue;
        }
        out.push(dir);
    }
    Ok(out)
}

/// The merged reference-world index of every provider pack (the first
/// provider wins a duplicate id): converted originals, then bundled builds.
fn all_world_indexes(providers: &[PathBuf]) -> Result<(Vec<WorldEntry>, Vec<WorldEntry>)> {
    let mut ids = BTreeSet::new();
    let mut saves = Vec::new();
    let mut bundled = Vec::new();
    for provider in providers {
        let report: WorldReport =
            read_json(&file(provider, "report.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
        ensure!(
            report.schema_version == 1,
            "Unsupported reference-world index schema"
        );
        saves.extend(entries(
            provider,
            &report.saves,
            ".bls",
            "v20/world",
            &mut ids,
        )?);
        bundled.extend(entries(
            provider,
            &report.bundled,
            ".world.json",
            "bri/build",
            &mut ids,
        )?);
    }
    Ok((saves, bundled))
}

impl ContentPaths {
    /// The reference-world index of every provider pack this content has:
    /// converted originals first, then bundled builds, each entry resolving
    /// its files against its own provider directory.
    pub(crate) fn world_entries(&self) -> Result<(Vec<WorldEntry>, Vec<WorldEntry>)> {
        all_world_indexes(&world_providers(&self.root, &self.packages)?)
    }
}

/// A pack's records as Load Bricks entries: each source is
/// `<map save folder>/<name><suffix>`, its id `<prefix>/<folder>/<name>`.
fn entries(
    root: &Path,
    records: &[WorldRecord],
    suffix: &str,
    prefix: &str,
    seen_ids: &mut BTreeSet<String>,
) -> Result<Vec<WorldEntry>> {
    let mut out = Vec::new();
    for entry in records {
        relative_name(&entry.source)?;
        ensure!(
            entry.file.ends_with(".world.json") && entry.bricks <= bri_world::MAX_BRICKS,
            "Invalid reference-world entry"
        );
        file(root, &entry.file, bri_world::persistence::MAX_SAVE_BYTES)?;
        let source = entry.source.replace('\\', "/");
        let (folder, name) = source
            .split_once('/')
            .context("Reference-world source lacks map folder")?;
        let name = name
            .strip_suffix(suffix)
            .with_context(|| format!("Reference-world source lacks its {suffix} suffix"))?;
        let map_id = map_for_save_folder(folder).unwrap_or("").to_string();
        let id = format!(
            "{prefix}/{}/{}",
            folder.to_ascii_lowercase(),
            name.to_ascii_lowercase()
        );
        ensure!(
            seen_ids.insert(id.clone()),
            "Duplicate reference-world ID {id}"
        );
        out.push(WorldEntry {
            id,
            name: name.into(),
            // A save folder whose map is known: the world loads on that
            // map, whatever name the catalog gives it now.
            loadable: !map_id.is_empty(),
            map_id,
            file: entry.file.clone(),
            root: root.to_path_buf(),
            brick_count: entry.bricks,
            picture: entry.picture,
        });
    }
    Ok(out)
}

/// The picture Load Bricks shows for a converted world: `<stem>.jpg`
/// beside its `<stem>.world.json`.
pub fn world_picture(file: &str) -> Option<String> {
    Some(format!("{}.jpg", file.strip_suffix(".world.json")?))
}

#[cfg(test)]
/// One pack's converted originals, for the tests below.
fn world_index(root: &Path) -> Result<Vec<WorldEntry>> {
    let report: WorldReport = read_json(&file(root, "report.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
    ensure!(
        report.schema_version == 1,
        "Unsupported reference-world index schema"
    );
    entries(
        root,
        &report.saves,
        ".bls",
        "v20/world",
        &mut BTreeSet::new(),
    )
}

#[cfg(test)]
/// One pack's bundled builds, for the tests below.
fn bundled_index(root: &Path) -> Result<Vec<WorldEntry>> {
    let report: WorldReport = read_json(&file(root, "report.json", INDEX_LIMIT)?, INDEX_LIMIT)?;
    entries(
        root,
        &report.bundled,
        ".world.json",
        "bri/build",
        &mut BTreeSet::new(),
    )
}

/// How many converted stock builds bring their picture, checked for
/// `--check` and the release: a pack converted before pictures travelled
/// with their worlds, one that recorded a picture it does not have, or one
/// with builds but no pictures at all is stale and fails, so it cannot ship
/// silently again.
pub fn check_world_pictures(root: &Path, worlds: &[WorldEntry]) -> Result<usize> {
    // Only the pack named by `root` is checked; entries of other provider
    // packs (add-ons carrying their own saves) keep their own records.
    let mut found = 0;
    for world in worlds.iter().filter(|w| w.root.as_path() == root) {
        let picture = world.picture.with_context(|| {
            format!(
                "The worlds pack was converted before save pictures; {}",
                REBUILD_WORLDS
            )
        })?;
        if picture {
            let name = world_picture(&world.file).context("Invalid reference-world file")?;
            file(root, &name, crate::save_picture::MAX_BYTES)
                .with_context(|| format!("Save picture of {} is missing", world.name))?;
            found += 1;
        }
    }
    let in_pack = worlds.iter().filter(|w| w.root.as_path() == root).count();
    ensure!(
        in_pack == 0 || found > 0,
        "No converted build has its save picture; {REBUILD_WORLDS}"
    );
    Ok(found)
}
const REBUILD_WORLDS: &str = "rebuild it with `python tools/bootstrap.py --rebuild worlds`";

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().canonicalize().unwrap();
            let path = root.join(format!(
                "bri-native-content-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let temp = std::env::temp_dir().canonicalize().unwrap();
            assert_eq!(self.0.parent(), Some(temp.as_path()));
            assert!(
                self.0
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("bri-native-content-")
            );
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn add_on_bricks_join_the_one_selectable_list() {
        let fixture = Fixture::new();
        let entry = |id: &str, name: &str, fix: u8| {
            serde_json::json!({
                "id": id, "display_name": name, "category": "Bricks",
                "subcategory": "Odd", "mesh_id": id, "collision_source": null,
                "icon_source": "", "print_aspect_ratio": null,
                "orientation_fix": fix, "can_cover": false,
                "indestructible": false, "special_kind": null,
                "other_properties": {}
            })
        };
        fs::write(
            fixture.0.join("stock-catalog.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "bricks": [entry("pkg:odd", "Odd Brick", 3), entry("pkg:hidden", "", 0)],
            }))
            .unwrap(),
        )
        .unwrap();
        let mut schema = UiPack::default();
        let (mut bricks, mut selectable) = (Vec::new(), vec![("plate".to_string(), 0)]);
        install_package_bricks(
            &mut schema,
            &mut bricks,
            &mut selectable,
            "fixture",
            &fixture.0,
            &BTreeMap::new(),
        )
        .unwrap();
        // The menu entry and the plantable list agree.
        assert_eq!(bricks.len(), 1);
        assert_eq!(
            selectable,
            [("plate".to_string(), 0), ("pkg:odd".to_string(), 3)]
        );
    }

    #[test]
    fn reference_world_index_is_lazy_and_only_advertises_integrated_maps() {
        let fixture = Fixture::new();
        // Deliberately invalid world bytes: an index scan must not parse them.
        fs::write(
            fixture.0.join("lazy.world.json"),
            b"not decoded during startup",
        )
        .unwrap();
        fs::write(
            fixture.0.join("report.json"),
            serde_json::to_vec(&serde_json::json!({"schema_version":1,"saves":[
                {"source":"Bedroom/Example.bls","file":"lazy.world.json","bricks":12},
                {"source":"Slate/Example.bls","file":"lazy.world.json","bricks":34},
                {"source":"Unsupported/Example.bls","file":"lazy.world.json","bricks":56}
            ]}))
            .unwrap(),
        )
        .unwrap();
        let index = world_index(&fixture.0).unwrap();
        assert_eq!(index[0].id, "v20/world/bedroom/example");
        assert!(index[0].loadable);
        assert!(index[1].loadable);
        assert_eq!(index[1].map_id, "v20/add-ons/map_slate/slate.mis");
        assert!(!index[2].loadable);
        assert!(bri_world::persistence::load(&fixture.0.join(&index[0].file)).is_err());
    }

    #[test]
    fn bundled_builds_are_indexed_apart_from_the_converted_originals() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("field.world.json"), b"not decoded").unwrap();
        fs::write(
            fixture.0.join("report.json"),
            serde_json::to_vec(&serde_json::json!({"schema_version":1,
                "saves":[{"source":"Bedroom/Example.bls","file":"field.world.json","bricks":1}],
                "bundled":[{"source":"Slate/Soccer 2v2.world.json","file":"field.world.json","bricks":90}]}))
            .unwrap(),
        )
        .unwrap();
        let originals = world_index(&fixture.0).unwrap();
        assert_eq!(originals.len(), 1);
        let bundled = bundled_index(&fixture.0).unwrap();
        assert_eq!(bundled.len(), 1);
        assert_eq!(bundled[0].id, "bri/build/slate/soccer 2v2");
        assert_eq!(bundled[0].name, "Soccer 2v2");
        assert_eq!(bundled[0].map_id, "v20/add-ons/map_slate/slate.mis");
        assert_eq!(bundled[0].brick_count, 90);
        // A pack made before builds shipped has none.
        fs::write(
            fixture.0.join("report.json"),
            serde_json::to_vec(&serde_json::json!({"schema_version":1,"saves":[]})).unwrap(),
        )
        .unwrap();
        assert!(bundled_index(&fixture.0).unwrap().is_empty());
    }

    #[test]
    fn a_worlds_pack_without_its_save_pictures_fails_the_check() {
        let fixture = Fixture::new();
        let report = |saves: serde_json::Value| {
            fs::write(
                fixture.0.join("report.json"),
                serde_json::to_vec(&serde_json::json!({"schema_version":1,"saves":saves})).unwrap(),
            )
            .unwrap();
            world_index(&fixture.0).unwrap()
        };
        let checked = |worlds: &[WorldEntry]| check_world_pictures(&fixture.0, worlds);
        fs::write(fixture.0.join("a.world.json"), b"{}").unwrap();
        fs::write(fixture.0.join("b.world.json"), b"{}").unwrap();
        // Converted before pictures travelled with their worlds (v0.1.12's
        // shipped pack): stale.
        let stale = report(serde_json::json!([
            {"source":"Bedroom/A.bls","file":"a.world.json","bricks":1}
        ]));
        assert!(
            checked(&stale)
                .unwrap_err()
                .to_string()
                .contains("--rebuild worlds")
        );
        // A picture recorded but not there, or none at all: stale too.
        let pictured = serde_json::json!([
            {"source":"Bedroom/A.bls","file":"a.world.json","bricks":1,"picture":true},
            {"source":"Bedroom/B.bls","file":"b.world.json","bricks":1,"picture":false}
        ]);
        let worlds = report(pictured);
        assert!(checked(&worlds).is_err());
        let none = report(serde_json::json!([
            {"source":"Bedroom/B.bls","file":"b.world.json","bricks":1,"picture":false}
        ]));
        assert!(checked(&none).is_err());
        // Once there, a save without a picture of its own is fine.
        fs::write(fixture.0.join("a.jpg"), b"jpeg").unwrap();
        assert_eq!(checked(&worlds).unwrap(), 1);
        assert_eq!(checked(&[]).unwrap(), 0);
    }

    #[test]
    #[ignore = "requires generated native content; CPU only"]
    fn every_converted_stock_build_brings_its_save_picture() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let content = ClientContent::load(&root).unwrap();
        // The stock pack ships pictures; add-on packs may carry saves
        // without them.
        let in_stock_pack = |w: &&WorldEntry| w.root == content.paths.worlds;
        let missing: Vec<_> = content
            .worlds
            .iter()
            .filter(|w| in_stock_pack(w) && w.picture != Some(true))
            .map(|w| &w.name)
            .collect();
        assert!(missing.is_empty(), "no save picture: {missing:?}");
        let stock_count = content.worlds.iter().filter(in_stock_pack).count();
        assert_eq!(
            check_world_pictures(&content.paths.worlds, &content.worlds).unwrap(),
            stock_count
        );
    }

    #[test]
    fn map_index_rejects_unsupported_schema_and_missing_geometry() {
        let fixture = Fixture::new();
        let mut value = serde_json::json!({"schema_version":2,"maps":[],"assets":{},"textures":{}});
        fs::write(
            fixture.0.join("bundle.json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        assert!(
            load_bundle(&fixture.0)
                .err()
                .unwrap()
                .to_string()
                .contains("schema")
        );
        value["schema_version"] = serde_json::json!(1);
        value["assets"] = serde_json::json!({"v20/geometry":"missing.terrain.json"});
        fs::write(
            fixture.0.join("bundle.json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        assert!(
            load_bundle(&fixture.0)
                .err()
                .unwrap()
                .to_string()
                .contains("missing.terrain.json")
        );
        assert!(file(&fixture.0, "../escape.world.json", 1024).is_err());
    }
    #[test]
    fn config_and_paths_are_send_without_ui_pack() {
        fn send<T: Send + Sync>() {}
        send::<PackageSet>();
        send::<ContentPaths>();
    }
    #[test]
    fn portable_content_paths_reject_traversal_and_alias_spellings() {
        for p in [
            "../pack",
            "/pack",
            "x/../pack",
            "C:/pack",
            "x\\pack",
            "x:stream",
            "x/.",
            "x/name.",
            "x/name ",
        ] {
            assert!(relative_name(p).is_err(), "{p}");
        }
        assert!(relative_name("ui-pack-004/images/base/client/ui/btn.png").is_ok());
    }
    #[test]
    fn invalid_config_fails_before_filesystem_loading() {
        let c = PackageSet {
            schema_version: 99,
            ..PackageSet::base()
        };
        assert!(
            ContentPaths::resolve(Path::new("nonexistent"), &c)
                .unwrap_err()
                .to_string()
                .contains("schema")
        );
    }
    #[test]
    fn missing_native_reference_has_actionable_error() {
        let err = file(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            "definitely-missing-native.json",
            1024,
        )
        .unwrap_err();
        assert!(err.to_string().contains("definitely-missing-native.json"));
    }
    #[test]
    #[ignore = "requires ignored generated native content; no game window or OS input"]
    fn local_native_content_index_and_lazy_maps() {
        let root = std::env::var_os("BRI_CONTENT")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"));
        let content = ClientContent::load(&root).unwrap();
        // The 14 vanilla maps, whichever name the catalog knows them by:
        // their v20 mission ids resolve to the Add-On folders' ids, and
        // every resolved id is one the list offers.
        let vanilla: std::collections::BTreeSet<String> = crate::testing::content_root::V20_MAP_IDS
            .iter()
            .filter_map(|legacy| content.paths.maps.canonical_id(legacy))
            .map(|id| id.to_string())
            .collect();
        assert_eq!(vanilla.len(), 14);
        assert_eq!(
            (
                content
                    .maps
                    .iter()
                    .filter(|m| vanilla.contains(m.id.as_str()))
                    .count(),
                content
                    .bricks
                    .iter()
                    .filter(|b| !b.id.contains(':'))
                    .count(),
                content.worlds.len()
            ),
            (14, 166, 35)
        );
        assert_eq!(content.datablocks["FxLightData"].len(), 13);
        assert_eq!(content.datablocks["ParticleEmitterData"].len(), 102);
        assert!(
            content
                .maps
                .iter()
                .filter(|m| vanilla.contains(m.id.as_str()))
                .all(|m| matches!(m.preview, IconRef::Pack(_)))
        );
        // v20's 21 items, plus any a loaded Add-On adds (the default
        // Add-Ons, once a checkout's content has them installed).
        let items = &content.weapons.pack.items;
        assert_eq!(items.keys().filter(|id| !id.contains(':')).count(), 21);
        // Script-only hidden items deliberately have no picker entry. Check
        // identities, not a total that assumes every installed item is public.
        let visible: std::collections::BTreeSet<_> = items
            .values()
            .filter(|item| !item.hidden)
            .map(|item| item.id.as_str())
            .collect();
        let choices = &content.datablocks["ItemData"];
        let offered: std::collections::BTreeSet<_> =
            choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(offered, visible);
        assert_eq!(
            choices.len(),
            offered.len(),
            "duplicate item picker entries"
        );
        assert!(
            content
                .paths
                .load_map("v20/add-ons/map_unsupported/unsupported.mis", None)
                .is_err()
        );
        let mut maps = Vec::new();
        // Sea's authored surface floats its native spawn: find the map by
        // the id the catalog resolves, legacy v20 or Add-On folder alike.
        let sea = content
            .paths
            .maps
            .canonical_id("v20/add-ons/map_slate_sea_revised/slatesearevised.mis");
        for map in &content.maps {
            let loaded = content.paths.load_map(&map.id, None).unwrap();
            assert!(loaded.simulation.state().bricks.is_empty());
            assert_eq!(loaded.scene.id, map.id);
            assert!(loaded.spawn.iter().all(|v| v.is_finite()));
            maps.push(serde_json::json!({"id":map.id,"spawn":loaded.spawn,"scene_nodes":loaded.scene.nodes.len(),
                "colliders":loaded.simulation.physics.colliders.len(),"water_regions":loaded.simulation.waters.len(),"empty_world":true,"pending_objects":loaded.pending_objects}));
            if sea == Some(map.id.as_str()) {
                assert_eq!(loaded.simulation.waters.len(), 2);
                let mut session = bri_sim::session::Session::new(loaded.simulation);
                session
                    .join("Water check".into(), glam::Vec3::from(loaded.spawn), true)
                    .unwrap();
                for _ in 0..1800 {
                    session.step().unwrap();
                }
                let player = &session.snapshot().players[0];
                assert!(
                    (player.feet[1] - (9.0 - 2.65 * 0.7)).abs() < 0.08,
                    "Native Sea spawn did not float to authored surface: {:?}",
                    player
                );
            }
        }
        let demo = content
            .worlds
            .iter()
            .find(|w| w.name == "Demo House")
            .unwrap();
        let loaded = content
            .paths
            .load_map(&demo.map_id, Some(&demo.id))
            .unwrap();
        assert_eq!(loaded.simulation.state().bricks.len(), demo.brick_count);
        assert!(
            content
                .paths
                .load_map("v20/add-ons/map_kitchen/kitchen.mis", Some(&demo.id))
                .is_err()
        );
        let report = serde_json::json!({"schema_version":1,"passed":true,"maps":maps,"selectable_bricks":content.bricks.len(),
            "reference_world_entries":content.worlds.len(),"light_menu_entries":content.datablocks["FxLightData"].len(),
            "emitter_menu_entries":content.datablocks["ParticleEmitterData"].len(),"default_palette_colors":content.paint.iter().map(|d|d.colors.len()).sum::<usize>(),
            "reference_world_loaded":{"id":demo.id,"bricks":demo.brick_count},"warnings":content.warnings,
            "scope":"native content index and lazy map/reference-world collider construction; not gameplay or full vanilla acceptance"});
        let output =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/native-client-content");
        fs::create_dir_all(&output).unwrap();
        fs::write(
            output.join("integration.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tutorial_hammer {
    use super::*;
    /// The Tutorial's walls must come down with the hammer alone, top first,
    /// as in v20: every layout brick eventually stops holding others up.
    #[test]
    #[ignore = "requires generated native content; CPU only"]
    fn every_tutorial_brick_can_be_hammered_top_down() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let content = ClientContent::load(&root).unwrap();
        let map = "v20/add-ons/map_tutorial/tutorial.mis";
        let tutorial = content.load_map(map, None).unwrap().tutorial.unwrap();
        for world in [tutorial.part1, tutorial.part2] {
            let mut sim = content.load_map(map, None).unwrap().simulation;
            let actor = bri_world::authority::Actor {
                owner: 1,
                administrator: true,
                ..Default::default()
            };
            let build = bri_world::build::SavedBuild::new(world);
            let plan =
                bri_world::build::LoadPlan::prepare(sim.state(), build, 1, false, 2).unwrap();
            sim.load_build(&actor, plan).unwrap();
            loop {
                let ids: Vec<_> = sim.state().bricks.keys().copied().collect();
                let free = ids
                    .iter()
                    .copied()
                    .find(|&id| !sim.will_cause_chain_kill(id).unwrap());
                let Some(free) = free else {
                    let stuck: Vec<_> = ids
                        .iter()
                        .map(|id| (*id, sim.state().bricks[id].position))
                        .collect();
                    assert!(stuck.is_empty(), "never hammerable: {stuck:?}");
                    break;
                };
                sim.remove(&actor, free).unwrap();
            }
        }
    }
    /// Host, Join and Change Map build the map-independent parts once per
    /// content: a second ask reads nothing from disk.
    #[test]
    fn shared_loads_are_built_once_per_content() -> Result<()> {
        let content = crate::testing::content_root::ContentRoot::synthetic()?;
        let paths = ContentPaths::resolve(&content.root, &PackageSet::load_root(&content.root)?)?;
        let definitions = paths.map_content()?.definitions()?.entries.len();
        let materials = paths.materials()?;
        // Take the packs away: only what was kept can answer now.
        for dir in [
            &paths.brick_catalog,
            &paths.geometry,
            &paths.brick_materials,
        ] {
            fs::rename(dir, dir.with_extension("moved"))?;
        }
        let again = paths.clone();
        assert_eq!(
            again.map_content()?.definitions()?.entries.len(),
            definitions
        );
        assert!(Arc::ptr_eq(&again.materials()?, &materials));
        Ok(())
    }
}
