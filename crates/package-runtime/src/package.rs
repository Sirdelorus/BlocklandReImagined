//! Loading the mod packages listed in `packages.json`: their manifests and
//! typed content. Identity, hashing and the join comparison are
//! `bri-package`'s; this adds what the packages provide.
use crate::content::{self, Kind};
use crate::manifest::{MANIFEST_FILE, Manifest, Rejected, location};
use bri_package::diag::Diagnostic;
use bri_package::id::{Requirement, Version};
use bri_package::packages::{PackageEntry, PackageSet, Side};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One provided file with its bytes.
#[derive(Debug, Clone)]
pub struct Asset {
    pub id: String,
    pub kind: Kind,
    pub file: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Package {
    /// The folder it was read from, for reading its rules again
    /// ([`Package::reread_scripts`]).
    pub dir: std::path::PathBuf,
    pub side: Side,
    pub manifest: Manifest,
    pub version: Version,
    pub assets: Vec<Asset>,
    pub behaviour: Option<content::Behaviour>,
    pub worlds: BTreeMap<String, content::ChunkWorld>,
    pub entities: BTreeMap<String, content::EntityKind>,
    pub models: BTreeMap<String, content::BoxModel>,
    pub huds: BTreeMap<String, content::HudPanel>,
    /// HUD files that claim a region (`"region"`) rather than add a panel.
    pub hud_regions: BTreeMap<String, bri_content::hud::Layout>,
    pub binds: BTreeMap<String, content::Binds>,
    pub help: BTreeMap<String, content::HelpPages>,
    pub splashes: BTreeMap<String, content::Splash>,
    pub archetypes: BTreeMap<String, content::ArchetypeDef>,
    /// Movement controllers' WebAssembly modules.
    pub controllers: BTreeMap<String, Vec<u8>>,
    pub textures: BTreeMap<String, content::Texture>,
    pub blocks: BTreeMap<String, content::BlockDef>,
    pub modes: BTreeMap<String, content::GameMode>,
}

/// All of one package's files together; the same size the sync wire allows.
pub const MAX_PACKAGE_BYTES: usize = 2 * 1024 * 1024 * 1024;

impl Package {
    /// It brings something a host runs for some games and not others
    /// (rules, bodies, HUD, creatures, blocks, a world or a game mode), as
    /// opposed to weapons and vehicles, which load with the game's content
    /// whatever the game.
    pub fn runs_per_game(&self) -> bool {
        self.behaviour.is_some()
            || !self.archetypes.is_empty()
            || !self.controllers.is_empty()
            || !self.entities.is_empty()
            || !self.models.is_empty()
            || !self.huds.is_empty()
            || !self.hud_regions.is_empty()
            || !self.binds.is_empty()
            || !self.blocks.is_empty()
            || !self.worlds.is_empty()
            || !self.modes.is_empty()
    }
    /// Read a mod package directory. Every problem is returned, not just the
    /// first.
    pub fn load(dir: &Path, entry: &PackageEntry) -> Result<Self, Vec<Diagnostic>> {
        match Self::inspect(dir, entry) {
            (Some(package), problems) if problems.is_empty() => Ok(package),
            (_, problems) => Err(problems),
        }
    }
    /// Read as much of a package as its manifest allows, with every problem.
    /// A package with problems is only for reporting (`Catalog::inspect`).
    pub fn inspect(dir: &Path, entry: &PackageEntry) -> (Option<Self>, Vec<Diagnostic>) {
        match Self::read(dir, entry) {
            Ok(package) => (Some(package), Vec::new()),
            Err(rejected) => *rejected,
        }
    }
    fn read(dir: &Path, entry: &PackageEntry) -> Result<Self, Rejected<Self>> {
        let manifest_bytes = bri_package::path::inside(dir, MANIFEST_FILE)
            .map_err(std::io::Error::other)
            .and_then(std::fs::read)
            .map_err(|e| {
                (
                    None,
                    vec![
                        Diagnostic::error(
                            "package.manifest_missing",
                            format!("cannot read {MANIFEST_FILE}: {e}"),
                        )
                        .at(location(&entry.id, MANIFEST_FILE))
                        .hint("a mod package is a folder containing package.json"),
                    ],
                )
            })?;
        let (manifest, mut out) = Manifest::inspect(&manifest_bytes, &entry.id);
        let Some(manifest) = manifest else {
            return Err(Box::new((None, out)));
        };
        let id = entry.id.clone();
        if manifest.version != entry.version {
            out.push(
                Diagnostic::error(
                    "package.version.mismatch",
                    format!(
                        "package.json is version {} but packages.json lists {}",
                        manifest.version, entry.version
                    ),
                )
                .at(location(&id, MANIFEST_FILE)),
            );
        }
        let mut assets = Vec::new();
        let mut total = manifest_bytes.len();
        for provide in &manifest.provides {
            // Unknown kinds were reported with the manifest.
            let Some(kind) = Kind::parse(&provide.kind) else {
                continue;
            };
            let at = location(&id, &provide.file);
            let path = match bri_package::path::inside(dir, &provide.file) {
                Ok(path) => path,
                Err(problem) => {
                    out.push(
                        Diagnostic::error("package.file.path", problem)
                            .at(at)
                            .hint("provide files by plain relative paths inside the package"),
                    );
                    continue;
                }
            };
            match (kind.side(), entry.side) {
                (Side::Server, Side::Server) | (Side::Client, Side::Client | Side::Shared) => {}
                // A player type is data, not code: a shared Add-On (an
                // imported one with weapons and player types) may carry
                // it. Only the host's table counts; clients receive that
                // with the checkpoint and ignore the file.
                (Side::Server, Side::Shared)
                    if matches!(kind, Kind::Archetype | Kind::Controller) => {}
                (Side::Server, _) => {
                    out.push(
                        Diagnostic::error(
                            "package.side.server_content",
                            format!("{:?} content is server behaviour, but this package is `{:?}` and would be loaded by clients", kind, entry.side),
                        )
                        .at(at.clone())
                        .hint("move server behaviour into a package listed with \"side\": \"server\"; clients never receive package code"),
                    );
                }
                _ => {
                    out.push(
                        Diagnostic::error(
                            "package.side.client_content",
                            format!("{:?} content is drawn by clients, but clients never load `server` packages", kind),
                        )
                        .at(at.clone())
                        .hint("put models and HUD panels in a `client` package"),
                    );
                }
            }
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    out.push(
                        Diagnostic::error(
                            "package.file.missing",
                            format!("cannot read `{}`: {e}", provide.file),
                        )
                        .at(at),
                    );
                    continue;
                }
            };
            if bytes.len() > kind.max_bytes() {
                out.push(
                    Diagnostic::error(
                        "package.file.too_large",
                        format!("{} bytes; the limit is {}", bytes.len(), kind.max_bytes()),
                    )
                    .at(at),
                );
                continue;
            }
            total += bytes.len();
            assets.push(Asset {
                id: provide.id.clone(),
                kind,
                file: provide.file.clone(),
                bytes,
            });
        }
        if total > MAX_PACKAGE_BYTES {
            out.push(
                Diagnostic::error("package.too_large", format!("{total} bytes of files is over the package limit of {MAX_PACKAGE_BYTES} bytes"))
                    .at(location(&id, "")),
            );
        }
        let mut package = Self {
            dir: dir.to_path_buf(),
            side: entry.side,
            version: Version::parse(&manifest.version).unwrap_or(Version {
                major: 0,
                minor: 0,
                patch: 0,
            }),
            behaviour: None,
            worlds: BTreeMap::new(),
            entities: BTreeMap::new(),
            models: BTreeMap::new(),
            huds: BTreeMap::new(),
            hud_regions: BTreeMap::new(),
            binds: BTreeMap::new(),
            help: BTreeMap::new(),
            splashes: BTreeMap::new(),
            archetypes: BTreeMap::new(),
            controllers: BTreeMap::new(),
            textures: BTreeMap::new(),
            blocks: BTreeMap::new(),
            modes: BTreeMap::new(),
            manifest,
            assets,
        };
        package.parse_content(&mut out);
        if out.is_empty() {
            Ok(package)
        } else {
            Err(Box::new((Some(package), out)))
        }
    }

    fn parse_content(&mut self, out: &mut Vec<Diagnostic>) {
        fn parse<T: serde::de::DeserializeOwned>(
            asset: &Asset,
            package: &str,
            validate: impl Fn(&T) -> anyhow::Result<()>,
            out: &mut Vec<Diagnostic>,
        ) -> Option<T> {
            let value: T = match serde_json::from_slice(&asset.bytes) {
                Ok(v) => v,
                Err(e) => {
                    out.push(Diagnostic::error("content.json", e.to_string()).at(format!(
                        "{}:{}:{}",
                        location(package, &asset.file),
                        e.line(),
                        e.column()
                    )));
                    return None;
                }
            };
            if let Err(e) = validate(&value) {
                out.push(
                    Diagnostic::error("content.invalid", format!("{e:#}"))
                        .at(location(package, &asset.file)),
                );
                return None;
            }
            Some(value)
        }
        let id = self.manifest.id.clone();
        for asset in &self.assets {
            let at = location(&id, &asset.file);
            match asset.kind {
                Kind::Behaviour => {
                    if self.behaviour.is_some() {
                        out.push(
                            Diagnostic::error(
                                "content.behaviour.duplicate",
                                "a package has at most one behaviour",
                            )
                            .at(at),
                        );
                        continue;
                    }
                    if let Some(b) = parse::<content::Behaviour>(asset, &id, |b| b.validate(), out)
                    {
                        for file in std::iter::once(&b.script).chain(&b.modules) {
                            if !self
                                .assets
                                .iter()
                                .any(|a| a.kind == Kind::Script && &a.file == file)
                            {
                                out.push(
                                    Diagnostic::error(
                                        "content.behaviour.script",
                                        format!("script `{file}` is not provided as kind `script`"),
                                    )
                                    .at(at.clone()),
                                );
                            }
                        }
                        self.behaviour = Some(b);
                    }
                }
                Kind::Script | Kind::Data => {
                    if std::str::from_utf8(&asset.bytes).is_err() {
                        out.push(
                            Diagnostic::error("content.script.utf8", "script is not UTF-8").at(at),
                        );
                    }
                }
                Kind::World => {
                    if let Some(w) = parse::<content::ChunkWorld>(asset, &id, |w| w.validate(), out)
                    {
                        self.worlds.insert(asset.id.clone(), w);
                    }
                }
                Kind::Entity => {
                    if let Some(e) = parse::<content::EntityKind>(asset, &id, |e| e.validate(), out)
                    {
                        self.entities.insert(asset.id.clone(), e);
                    }
                }
                Kind::Model => {
                    if let Some(m) = parse::<content::BoxModel>(asset, &id, |m| m.validate(), out) {
                        self.models.insert(asset.id.clone(), m);
                    }
                }
                Kind::Hud => {
                    let layout = serde_json::from_slice::<serde_json::Value>(&asset.bytes)
                        .is_ok_and(|v| bri_content::hud::is_layout(&v));
                    if layout {
                        if let Some(l) =
                            parse::<bri_content::hud::Layout>(asset, &id, content::hud_layout, out)
                        {
                            self.hud_regions.insert(asset.id.clone(), l);
                        }
                    } else if let Some(h) =
                        parse::<content::HudPanel>(asset, &id, |h| h.validate(), out)
                    {
                        self.huds.insert(asset.id.clone(), h);
                    }
                }
                Kind::Binds => {
                    if let Some(b) = parse::<content::Binds>(asset, &id, |b| b.validate(), out) {
                        self.binds.insert(asset.id.clone(), b);
                    }
                }
                Kind::Splash => {
                    if let Some(s) = parse::<content::Splash>(asset, &id, |s| s.validate(), out) {
                        self.splashes.insert(asset.id.clone(), s);
                    }
                }
                // Decoded by the client that draws it.
                Kind::Image => {}
                Kind::Help => {
                    if let Some(h) = parse::<content::HelpPages>(asset, &id, |h| h.validate(), out)
                    {
                        self.help.insert(asset.id.clone(), h);
                    }
                }
                Kind::Archetype => {
                    if let Some(a) =
                        parse::<content::ArchetypeDef>(asset, &id, |a| a.validate(), out)
                    {
                        self.archetypes.insert(asset.id.clone(), a);
                    }
                }
                Kind::Controller => {
                    if asset.bytes.starts_with(b"\0asm") {
                        self.controllers
                            .insert(asset.id.clone(), asset.bytes.clone());
                    } else {
                        out.push(
                            Diagnostic::error(
                                "content.controller",
                                "a controller is a WebAssembly binary module (.wasm)",
                            )
                            .at(location(&id, &asset.file)),
                        );
                    }
                }
                Kind::Texture => match content::Texture::read(&asset.bytes) {
                    Ok(t) => {
                        let pixels: u64 = self
                            .textures
                            .values()
                            .map(|t| u64::from(t.width) * u64::from(t.height))
                            .sum();
                        if pixels + u64::from(t.width) * u64::from(t.height) > 16 * 1024 * 1024 {
                            out.push(
                                Diagnostic::error(
                                    "content.texture.budget",
                                    "package textures exceed the 64 MiB decoded RGBA budget",
                                )
                                .at(location(&id, &asset.file)),
                            );
                        } else {
                            self.textures.insert(asset.id.clone(), t);
                        }
                    }
                    Err(e) => out.push(
                        Diagnostic::error("content.texture", format!("{e:#}"))
                            .at(location(&id, &asset.file)),
                    ),
                },
                Kind::Block => {
                    if let Some(b) = parse::<content::BlockDef>(asset, &id, |b| b.validate(), out) {
                        self.blocks.insert(asset.id.clone(), b);
                    }
                }
                // Drawn by clients (`bri-client` `AvatarAssets::load_bodies`);
                // checked here so a broken one is named before anyone joins.
                Kind::Body => {
                    if let Err(error) = bri_gltf::read_model(&asset.bytes) {
                        out.push(
                            Diagnostic::error("content.body", format!("{error:#}"))
                                .at(location(&id, &asset.file)),
                        );
                    }
                }
                // Loaded by the map catalog and map loaders; checked here so
                // a broken one is named before anyone picks it.
                Kind::Map => {
                    if let Err(e) = content::map_index(&asset.bytes, &asset.id) {
                        out.push(
                            Diagnostic::error("content.map", format!("{e:#}"))
                                .at(location(&id, &asset.file)),
                        );
                    }
                }
                // Read and validated by the engine systems that merge them.
                Kind::Weapons | Kind::Vehicles | Kind::Bricks | Kind::Bots | Kind::Prints => {}
                Kind::Mode => {
                    if let Some(m) = parse::<content::GameMode>(asset, &id, |m| m.validate(), out) {
                        self.modes.insert(asset.id.clone(), m);
                    }
                }
            }
        }
        // A region layout draws this Add-On's own textures.
        for (hud, layout) in &self.hud_regions {
            for texture in layout.textures() {
                if !self.textures.contains_key(texture) {
                    let file = self
                        .assets
                        .iter()
                        .find(|a| &a.id == hud)
                        .map_or("", |a| a.file.as_str());
                    out.push(
                        Diagnostic::error(
                            "content.hud.texture",
                            format!("texture `{texture}` is not provided by this Add-On as kind `texture`"),
                        )
                        .at(location(&id, file)),
                    );
                }
            }
        }
        if (!self.worlds.is_empty() || !self.entities.is_empty()) && self.behaviour.is_none() {
            out.push(
                Diagnostic::error(
                    "content.behaviour.missing",
                    "worlds and entities call script functions, so the package needs a behaviour",
                )
                .at(location(&id, MANIFEST_FILE)),
            );
        }
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }
    pub fn asset(&self, file: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.file == file)
    }
    /// The lines of data file `id` (`Kind::Data`).
    pub fn data_lines(&self, id: &str) -> Option<Vec<&str>> {
        let asset = self.assets.iter().find(|a| {
            a.kind == Kind::Data && (a.id == id || a.id.rsplit('/').next() == Some(id))
        })?;
        Some(
            std::str::from_utf8(&asset.bytes)
                .ok()?
                .lines()
                .map(str::trim_end)
                .collect(),
        )
    }
    /// Its rules script files with their text, the main `script` first and
    /// then the behaviour's `modules` in order.
    pub fn script_sources(&self) -> Vec<(&str, &str)> {
        let Some(b) = &self.behaviour else {
            return Vec::new();
        };
        std::iter::once(&b.script)
            .chain(&b.modules)
            .filter_map(|file| {
                let bytes = &self.asset(file)?.bytes;
                Some((file.as_str(), std::str::from_utf8(bytes).ok()?))
            })
            .collect()
    }
    pub fn script_source(&self) -> Option<&str> {
        let b = self.behaviour.as_ref()?;
        std::str::from_utf8(&self.asset(&b.script)?.bytes).ok()
    }
    /// Each rules script file as it is now, when it differs from the one
    /// loaded: empty when nothing changed or the package has no rules.
    pub fn reread_scripts(&self) -> Result<Vec<(String, String)>, String> {
        let mut changed = Vec::new();
        for (file, loaded) in self.script_sources() {
            let path = bri_package::path::inside(&self.dir, file)?;
            let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {file}: {e}"))?;
            if bytes.len() > Kind::Script.max_bytes() {
                return Err(format!(
                    "{file} is {} bytes; the limit is {}",
                    bytes.len(),
                    Kind::Script.max_bytes()
                ));
            }
            let source = String::from_utf8(bytes).map_err(|_| format!("{file} is not UTF-8"))?;
            if source != loaded {
                changed.push((file.to_string(), source));
            }
        }
        Ok(changed)
    }
    /// Swap in a new text for one rules script file (from
    /// [`Package::reread_scripts`]).
    pub fn set_script(&mut self, file: &str, source: String) {
        if let Some(asset) = self.assets.iter_mut().find(|a| a.file == file) {
            asset.bytes = source.into_bytes();
        }
    }
}

/// The mod packages a peer loaded, by id. Base game packages (listed with a
/// `role`) are read by their engine systems, not here.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub packages: BTreeMap<String, Package>,
    /// The game mode a host runs this catalog for ([`Catalog::for_mode`]).
    pub mode: Option<String>,
}
impl Catalog {
    /// Load every package in `set` that carries its own `package.json`.
    /// `server` packages are skipped when `server` is false (a client never
    /// loads them).
    pub fn load(root: &Path, set: &PackageSet, server: bool) -> Result<Self, Vec<Diagnostic>> {
        let (catalog, problems) = Self::inspect(root, set, server);
        if problems.is_empty() {
            Ok(catalog)
        } else {
            Err(problems)
        }
    }
    /// Load what can run: a package with problems, and every package that
    /// needs it, is left out and its problems returned, so one bad Add-On
    /// does not turn off the others. Deterministic, so a host and its
    /// clients leave out the same packages from the same files.
    pub fn load_skipping(root: &Path, set: &PackageSet, server: bool) -> (Self, Vec<Diagnostic>) {
        Self::skipping(
            set.packages.clone(),
            |e| e,
            |packages| {
                let set = PackageSet {
                    schema_version: set.schema_version,
                    packages: packages.to_vec(),
                };
                Self::inspect(root, &set, server)
            },
        )
    }
    /// [`Self::load_skipping`] for packages loaded from where they are, as
    /// [`Self::load_dirs`] does (a joining client's downloads).
    pub fn load_dirs_skipping(
        packages: &[(std::path::PathBuf, PackageEntry)],
        server: bool,
    ) -> (Self, Vec<Diagnostic>) {
        Self::skipping(
            packages.to_vec(),
            |(_, e)| e,
            |packages| {
                let listed: BTreeMap<&str, &PackageEntry> =
                    packages.iter().map(|(_, p)| (p.id.as_str(), p)).collect();
                Self::inspect_dirs(packages, &listed, server)
            },
        )
    }
    /// Inspect `items`, leave out the packages the problems name and try
    /// again until what is left loads cleanly. Problems no package owns
    /// leave out the last listed Add-On, one at a time, so they never
    /// empty the whole set at once.
    fn skipping<T: Clone>(
        mut items: Vec<T>,
        entry: impl Fn(&T) -> &PackageEntry,
        inspect: impl Fn(&[T]) -> (Self, Vec<Diagnostic>),
    ) -> (Self, Vec<Diagnostic>) {
        let mut skipped = Vec::new();
        loop {
            let (catalog, problems) = inspect(&items);
            if problems.is_empty() {
                return (catalog, skipped);
            }
            let owner = |d: &Diagnostic| {
                let at = d.location.as_deref()?;
                items
                    .iter()
                    .map(&entry)
                    .filter(|e| at.starts_with(&format!("{}/", e.id)))
                    .max_by_key(|e| e.id.len())
                    .map(|e| e.id.clone())
            };
            let mut bad: BTreeSet<String> = problems.iter().filter_map(owner).collect();
            skipped.extend(problems);
            if bad.is_empty() {
                let Some(last) = items.iter().map(&entry).rev().find(|e| e.role.is_none()) else {
                    return (Self::default(), skipped);
                };
                skipped.push(
                    Diagnostic::warning(
                        "set.left_out",
                        format!("`{}` was left out so the other Add-Ons load", last.id),
                    )
                    .at(location(&last.id, MANIFEST_FILE)),
                );
                bad.insert(last.id.clone());
            }
            items.retain(|t| !bad.contains(&entry(t).id));
        }
    }
    /// Load for reporting: every package that could be read, even with
    /// problems, and every problem once. Never run a catalog with problems.
    pub fn inspect(root: &Path, set: &PackageSet, server: bool) -> (Self, Vec<Diagnostic>) {
        let mut out = Vec::new();
        let listed: BTreeMap<&str, &PackageEntry> =
            set.packages.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut dirs = Vec::new();
        for entry in &set.packages {
            if entry.role.is_some() {
                continue;
            }
            match bri_package::packages::package_dir(root, entry) {
                Ok(dir) => dirs.push((dir, entry.clone())),
                Err(e) => out.push(
                    Diagnostic::error("package.dir", format!("{e:#}")).at(location(&entry.id, "")),
                ),
            }
        }
        let (catalog, mut problems) = Self::inspect_dirs(&dirs, &listed, server);
        out.append(&mut problems);
        (catalog, out)
    }
    /// Load packages from where they are, each with its entry: a client's
    /// downloaded packages live in its cache, not under a content root.
    /// Directories without a `package.json` (base game content) are skipped.
    pub fn load_dirs(
        packages: &[(std::path::PathBuf, PackageEntry)],
        server: bool,
    ) -> Result<Self, Vec<Diagnostic>> {
        let listed: BTreeMap<&str, &PackageEntry> =
            packages.iter().map(|(_, p)| (p.id.as_str(), p)).collect();
        match Self::inspect_dirs(packages, &listed, server) {
            (catalog, problems) if problems.is_empty() => Ok(catalog),
            (_, problems) => Err(problems),
        }
    }
    fn inspect_dirs(
        packages: &[(std::path::PathBuf, PackageEntry)],
        listed: &BTreeMap<&str, &PackageEntry>,
        server: bool,
    ) -> (Self, Vec<Diagnostic>) {
        let mut catalog = Self::default();
        let mut out = Vec::new();
        let mut failed = BTreeSet::new();
        for (dir, entry) in packages {
            if entry.role.is_some() || (!server && entry.side == Side::Server) {
                continue;
            }
            if !dir.join(MANIFEST_FILE).is_file() {
                continue;
            }
            let (package, mut problems) = Package::inspect(dir, entry);
            if !problems.is_empty() {
                failed.insert(entry.id.clone());
                out.append(&mut problems);
            }
            if let Some(package) = package {
                catalog.packages.insert(entry.id.clone(), package);
            }
        }
        out.extend(catalog.check(listed, &failed, server));
        (catalog, out)
    }
    /// Cross-package checks: dependencies, model and state references.
    fn check(
        &self,
        listed: &BTreeMap<&str, &PackageEntry>,
        failed: &std::collections::BTreeSet<String>,
        server: bool,
    ) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        // One key press sends one command: two panels may share a key only
        // if they send the same thing.
        let mut keys: BTreeMap<String, (&str, &str, &str)> = BTreeMap::new();
        for (id, p) in &self.packages {
            for (panel, hud) in &p.huds {
                for key in &hud.keys {
                    let target = (key.package.as_str(), key.command.as_str(), panel.as_str());
                    match keys.entry(key.key.to_ascii_uppercase()) {
                        std::collections::btree_map::Entry::Vacant(v) => {
                            v.insert(target);
                        }
                        std::collections::btree_map::Entry::Occupied(o) => {
                            let (package, command, first) = *o.get();
                            if (package, command) != (target.0, target.1) {
                                out.push(
                                    Diagnostic::error(
                                        "set.hud.key.conflict",
                                        format!(
                                            "key {} sends `{}:{}` in `{panel}` but `{package}:{command}` in `{first}`",
                                            key.key, key.package, key.command
                                        ),
                                    )
                                    .at(location(id, MANIFEST_FILE))
                                    .hint("give one of the panels a different key"),
                                );
                            }
                        }
                    }
                }
            }
        }
        // References into a package that failed to load are reported once,
        // there, rather than again for every reference.
        let broken = |package: &str| failed.contains(package);
        for (id, p) in &self.packages {
            let at = location(id, MANIFEST_FILE);
            for (dependency, requirement) in &p.manifest.dependencies {
                let Ok(requirement) = Requirement::parse(requirement) else {
                    continue;
                };
                if broken(dependency) {
                    out.push(
                        Diagnostic::error(
                            "set.dependency.broken",
                            format!(
                                "`{id}` needs `{dependency}`, which has errors of its own (above)"
                            ),
                        )
                        .at(at.clone()),
                    );
                    continue;
                }
                let Some(entry) = listed.get(dependency.as_str()) else {
                    out.push(
                        Diagnostic::error(
                            "set.dependency.missing",
                            format!("`{id}` needs `{dependency}`, which is not enabled"),
                        )
                        .at(at.clone())
                        .hint(format!("add `{dependency}` to packages.json")),
                    );
                    continue;
                };
                // A client does not load server packages, so it cannot check them.
                if !server && entry.side == Side::Server {
                    continue;
                }
                if !Version::parse(&entry.version).is_ok_and(|v| requirement.matches(v)) {
                    out.push(
                        Diagnostic::error(
                            "set.dependency.version",
                            format!(
                                "`{id}` needs `{dependency}` {requirement:?} but {} is enabled",
                                entry.version
                            ),
                        )
                        .at(at.clone()),
                    );
                }
            }
            // An optional dependency need not be on; one that is must meet
            // the requirement.
            for (dependency, requirement) in &p.manifest.optional_dependencies {
                let (Ok(requirement), Some(entry)) = (
                    Requirement::parse(requirement),
                    listed.get(dependency.as_str()),
                ) else {
                    continue;
                };
                if broken(dependency) || (!server && entry.side == Side::Server) {
                    continue;
                }
                if !Version::parse(&entry.version).is_ok_and(|v| requirement.matches(v)) {
                    out.push(
                        Diagnostic::error(
                            "set.dependency.version",
                            format!(
                                "`{id}` uses `{dependency}` {requirement:?} but {} is enabled",
                                entry.version
                            ),
                        )
                        .at(at.clone()),
                    );
                }
            }
            if server {
                for kind in p.entities.values() {
                    let model = &kind.model;
                    let owner = model.split(':').next().unwrap_or_default();
                    if broken(owner) {
                        continue;
                    }
                    if !listed.get(owner).is_some_and(|e| e.side.on_client()) {
                        out.push(
                            Diagnostic::error(
                                "set.model.missing",
                                format!(
                                    "entity model `{model}` has no enabled client package `{owner}`"
                                ),
                            )
                            .at(at.clone()),
                        );
                    } else if let Some(o) = self.packages.get(owner)
                        && !o.models.contains_key(model)
                    {
                        let known: Vec<&String> = o.models.keys().collect();
                        out.push(
                            Diagnostic::error(
                                "set.model.unknown",
                                format!("`{owner}` provides no model `{model}`"),
                            )
                            .at(at.clone())
                            .hint(format!("it provides {known:?}")),
                        );
                    }
                }
                for world in p.worlds.values() {
                    for block in world.materials.iter().filter_map(|m| m.block.as_ref()) {
                        let owner = block.split(':').next().unwrap_or_default();
                        if broken(owner) {
                            continue;
                        }
                        if self.block(block).is_none() {
                            out.push(
                                Diagnostic::error(
                                    "set.block.unknown",
                                    format!("material block `{block}` is not provided by an enabled client package"),
                                )
                                .at(at.clone()),
                            );
                        }
                    }
                }
            }
            for block in p.blocks.values() {
                for texture in block.textures() {
                    let owner = texture.split(':').next().unwrap_or_default();
                    if !broken(owner) && self.texture(texture).is_none() {
                        out.push(
                            Diagnostic::error(
                                "set.texture.unknown",
                                format!("block `{}` uses texture `{texture}`, which no enabled package provides", block.name),
                            )
                            .at(at.clone())
                            .hint("provide it as kind `texture` (a PNG) in this or an enabled package"),
                        );
                    }
                }
            }
            for binds in p.binds.values() {
                for bind in &binds.binds {
                    if broken(&bind.package) {
                        continue;
                    }
                    // Clients do not load the server package it sends to.
                    let Some(owner) = self.packages.get(&bind.package) else {
                        if server || !listed.contains_key(bind.package.as_str()) {
                            out.push(
                                Diagnostic::error(
                                    "set.binds.package",
                                    format!(
                                        "bind `{}` sends to `{}`, which is not enabled",
                                        bind.name, bind.package
                                    ),
                                )
                                .at(at.clone()),
                            );
                        }
                        continue;
                    };
                    // A screen bind opens a screen of the game.
                    if bind.screen.is_some() || bind.stock.is_some() {
                        continue;
                    }
                    let takes: &[content::ArgType] = if bind.hold {
                        &[content::ArgType::Bool]
                    } else {
                        &[]
                    };
                    let declared = owner.behaviour.as_ref().is_some_and(|b| {
                        b.commands
                            .iter()
                            .any(|c| c.name == bind.command && c.args == takes && !c.tool_only)
                    });
                    if !declared {
                        out.push(
                            Diagnostic::error(
                                "set.binds.command",
                                format!(
                                    "bind `{}` sends `{}`, which `{}` does not declare {}",
                                    bind.name,
                                    bind.command,
                                    bind.package,
                                    if bind.hold {
                                        "with one bool"
                                    } else {
                                        "without arguments"
                                    }
                                ),
                            )
                            .at(at.clone()),
                        );
                    }
                }
            }
            for hud in p.huds.values() {
                for key in &hud.keys {
                    if broken(&key.package) {
                        continue;
                    }
                    if let Some(owner) = self.packages.get(&key.package) {
                        let declared = owner.behaviour.as_ref().is_some_and(|b| {
                            b.commands
                                .iter()
                                .any(|c| c.name == key.command && c.args.is_empty())
                        });
                        if !declared {
                            out.push(
                                Diagnostic::error("set.hud.key", format!("key {} sends `{}` which `{}` does not declare without arguments", key.key, key.command, key.package))
                                    .at(at.clone()),
                            );
                        }
                    } else if server || !listed.contains_key(key.package.as_str()) {
                        out.push(
                            Diagnostic::error(
                                "set.hud.key",
                                format!(
                                    "key {} sends to `{}`, which is not enabled",
                                    key.key, key.package
                                ),
                            )
                            .at(at.clone()),
                        );
                    }
                }
                for row in &hud.rows {
                    let binding = content::Binding::parse(&row.bind).expect("checked by the HUD");
                    if broken(&binding.package) {
                        continue;
                    }
                    // Clients do not load the server package that owns the state.
                    let Some(owner) = self.packages.get(&binding.package) else {
                        if server || !listed.contains_key(binding.package.as_str()) {
                            out.push(
                                Diagnostic::error(
                                    "set.hud.binding",
                                    format!("`{}` binds a package that is not enabled", row.bind),
                                )
                                .at(at.clone()),
                            );
                        }
                        continue;
                    };
                    let visible = owner.behaviour.as_ref().is_some_and(|b| {
                        let (keys, needed): (_, &[content::Visible]) = match binding.scope {
                            content::Scope::Global => {
                                (&b.state.global, &[content::Visible::Everyone])
                            }
                            content::Scope::Player => (
                                &b.state.player,
                                &[content::Visible::Owner, content::Visible::Everyone],
                            ),
                            content::Scope::Players => {
                                (&b.state.player, &[content::Visible::Everyone])
                            }
                        };
                        keys.get(&binding.key)
                            .is_some_and(|k| needed.contains(&k.visible))
                    });
                    if !visible {
                        out.push(
                            Diagnostic::error("set.hud.binding", format!("`{}` is not a state key clients receive", row.bind))
                                .at(at.clone())
                                .hint("declare it under the owner's behaviour state with \"visible\": \"owner\" (a player's own key) or \"everyone\" (global keys and scoreboards)"),
                        );
                    }
                }
            }
        }
        // Several world providers may be enabled; a hosted game runs one
        // (`for_world`, `for_mode`). Each mode names only what it can run.
        for (id, p) in &self.packages {
            for (mode_id, mode) in &p.modes {
                let at = location(id, mode_id);
                for add_on in &mode.add_ons {
                    if add_on != id
                        && !p.manifest.dependencies.contains_key(add_on)
                        && !p.manifest.optional_dependencies.contains_key(add_on)
                    {
                        out.push(
                            Diagnostic::error(
                                "set.mode.add_on",
                                format!("mode runs `{add_on}`, which `{id}` does not depend on"),
                            )
                            .at(at.clone())
                            .hint(format!(
                                "add `{add_on}` to dependencies, so turning the mode on turns it on, or to optional_dependencies, to run it while it is on"
                            )),
                        );
                    }
                }
                if let Some(map) = mode.map.as_ref().filter(|m| m.contains(':')) {
                    let roots = mode.add_ons.iter().map(String::as_str).chain([id.as_str()]);
                    if !self.closure(roots).iter().any(|p| {
                        let package = &self.packages[*p];
                        package.worlds.contains_key(map)
                            || package
                                .assets
                                .iter()
                                .any(|a| a.kind == Kind::Map && &a.id == map)
                    }) {
                        out.push(
                            Diagnostic::error(
                                "set.mode.map",
                                format!(
                                    "mode plays on `{map}`, which none of its Add-Ons provides"
                                ),
                            )
                            .at(at.clone()),
                        );
                    }
                }
            }
        }
        out
    }
    /// Every game mode the enabled packages declare, by content id.
    pub fn modes(&self) -> impl Iterator<Item = (&String, &content::GameMode)> {
        self.packages.values().flat_map(|p| p.modes.iter())
    }
    /// `roots`, every enabled package they depend on, and each one's
    /// companions, transitively: an Add-On's host rules run wherever its
    /// content runs, so a game mode naming the content names the rules too
    /// (their settings are the Add-On's, not the mode's).
    fn closure<'a>(&'a self, roots: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        let mut out = BTreeSet::new();
        let mut queue: Vec<&str> = roots.into_iter().collect();
        while let Some(id) = queue.pop() {
            let Some((id, p)) = self.packages.get_key_value(id) else {
                continue;
            };
            if out.insert(id.as_str()) {
                queue.extend(
                    p.manifest
                        .dependencies
                        .keys()
                        .chain(p.manifest.optional_dependencies.keys())
                        .chain(p.manifest.companions.iter())
                        .map(String::as_str),
                );
            }
        }
        out
    }
    fn only(&self, keep: &BTreeSet<&str>) -> Result<Catalog, Vec<Diagnostic>> {
        let catalog = Catalog {
            mode: None,
            packages: self
                .packages
                .iter()
                .filter(|(id, _)| keep.contains(id.as_str()))
                .map(|(id, p)| (id.clone(), p.clone()))
                .collect(),
        };
        let worlds: Vec<&String> = catalog
            .packages
            .values()
            .flat_map(|p| p.worlds.keys())
            .collect();
        if worlds.len() > 1 {
            return Err(vec![
                Diagnostic::error(
                    "set.world.conflict",
                    format!("more than one world provider would run: {worlds:?}"),
                )
                .hint("a game runs one world provider; pick a game mode that names one"),
            ]);
        }
        Ok(catalog)
    }
    /// What a host runs for game mode `mode`: its package, the Add-Ons it
    /// names and their dependencies.
    pub fn for_mode(&self, mode: &str) -> Result<Catalog, Vec<Diagnostic>> {
        let owner = mode.split(':').next().unwrap_or_default();
        let Some(m) = self.packages.get(owner).and_then(|p| p.modes.get(mode)) else {
            return Err(vec![Diagnostic::error(
                "set.mode.unknown",
                format!("no enabled Add-On provides game mode `{mode}`"),
            )]);
        };
        let roots = m.add_ons.iter().map(String::as_str).chain([owner]);
        let mut catalog = self.only(&self.closure(roots))?;
        catalog.mode = Some(mode.to_string());
        Ok(catalog)
    }
    /// The enabled Add-Ons [`Self::for_mode`] runs for a mode: the ones it
    /// names plus their dependencies, so a screen can show which rows a mode
    /// turns on and keeps on.
    pub fn mode_add_ons(&self, mode: &str) -> Vec<String> {
        let owner = mode.split(':').next().unwrap_or_default();
        let Some(m) = self.packages.get(owner).and_then(|p| p.modes.get(mode)) else {
            return Vec::new();
        };
        let roots = m.add_ons.iter().map(String::as_str).chain([owner]);
        let mut out: Vec<String> = self
            .closure(roots)
            .into_iter()
            .map(|id| (*id).to_string())
            .collect();
        out.sort();
        out
    }
    /// The game mode this catalog runs for, when a host picked one.
    pub fn running_mode(&self) -> Option<(&String, &content::GameMode)> {
        let mode = self.mode.as_ref()?;
        self.packages
            .get(mode.split(':').next()?)?
            .modes
            .get_key_value(mode)
    }
    /// What a host runs on a base game map without a game mode: every
    /// enabled package that needs no package world and leans on no package
    /// a game mode claims. A mode claims its own package and the Add-Ons it
    /// names; those run in that mode, not in every game.
    pub fn for_base_map(&self) -> Result<Catalog, Vec<Diagnostic>> {
        self.only(&self.base_map_packages())
    }
    /// [`Self::for_base_map`]'s packages.
    fn base_map_packages(&self) -> BTreeSet<&str> {
        let claimed: BTreeSet<&str> = self
            .packages
            .iter()
            .flat_map(|(owner, p)| {
                p.modes
                    .values()
                    .flat_map(move |m| m.add_ons.iter().map(String::as_str).chain([owner.as_str()]))
            })
            .collect();
        self.needing_only("")
            .into_iter()
            .filter(|id| self.closure([*id]).is_disjoint(&claimed))
            .collect()
    }
    /// What a host runs on package world `world` without a game mode: every
    /// enabled package except those that need a different world.
    pub fn for_world(&self, world: &str) -> Result<Catalog, Vec<Diagnostic>> {
        let catalog = self.only(&self.needing_only(world))?;
        if catalog.world().is_none_or(|(_, id, _)| id != world) {
            return Err(vec![Diagnostic::error(
                "set.world.unknown",
                format!("no enabled Add-On provides world `{world}`"),
            )]);
        }
        Ok(catalog)
    }
    /// Why the enabled package `id` does not run in every game, in plain
    /// words for the Add-Ons screen: a game mode uses it (or something it
    /// needs), so a Custom game leaves it out ([`Self::for_base_map`]), or
    /// it needs a package world. None: every game the host starts runs it,
    /// or it brings nothing a game leaves out (weapons and vehicles load
    /// with the game's content whatever the game).
    pub fn plays_only(&self, id: &str) -> Option<String> {
        if !self.packages.get(id).is_some_and(Package::runs_per_game) {
            return None;
        }
        let needs = self.closure([id]);
        let name = |id: &str| {
            self.packages
                .get(id)
                .map_or(id, |p| p.manifest.name.as_str())
                .to_string()
        };
        // Each game mode using it or something it needs, and which.
        let mut modes: Vec<(&str, &str)> = Vec::new();
        for (owner, p) in &self.packages {
            for mode in p.modes.values() {
                let via = mode
                    .add_ons
                    .iter()
                    .map(String::as_str)
                    .chain([owner.as_str()])
                    .filter(|c| needs.contains(c))
                    .min_by_key(|c| *c != id);
                if let Some(via) = via {
                    modes.push((mode.name.as_str(), via));
                }
            }
        }
        if let Some(&(first, via)) = modes.first() {
            let names: Vec<&str> = modes.iter().map(|(m, _)| *m).collect();
            let list = match names.as_slice() {
                [one] => (*one).to_string(),
                [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
                [] => unreachable!(),
            };
            let direct = modes.iter().any(|(_, v)| *v == id);
            if direct && !self.packages[id].modes.is_empty() {
                return Some(format!(
                    "Plays only when you pick {list} as the game mode in Start Game."
                ));
            }
            let because = if direct {
                String::new()
            } else {
                format!(" It needs {}, which {first} uses.", name(via))
            };
            return Some(format!(
                "Plays only in {list} games: a Custom game leaves out the rules and bodies a game mode uses.{because} Pick {first} as the game mode in Start Game to play it."
            ));
        }
        let world = *needs
            .iter()
            .find(|dep| !self.packages[**dep].worlds.is_empty())?;
        Some(if world == id {
            format!(
                "Plays only on its own map: pick {} as the map in Start Game.",
                name(world)
            )
        } else {
            format!(
                "Plays only on {}'s map, which it needs: pick that map in Start Game.",
                name(world)
            )
        })
    }
    /// The enabled packages whose rules, bodies or HUD a game of `mode`
    /// (None: Custom) on `map` leaves out, each with why in plain words: the
    /// same choice [`Self::for_mode`], [`Self::for_world`] and
    /// [`Self::for_base_map`] make.
    pub fn left_out(&self, mode: Option<&str>, map: &str) -> Vec<(String, String)> {
        let (kept, playing) = match mode {
            Some(mode) => {
                let owner = mode.split(':').next().unwrap_or_default();
                let def = self.packages.get(owner).and_then(|p| p.modes.get(mode));
                let roots = def
                    .into_iter()
                    .flat_map(|m| m.add_ons.iter().map(String::as_str))
                    .chain([owner]);
                (self.closure(roots), def.map(|m| m.name.as_str()))
            }
            None if self.packages.values().any(|p| p.worlds.contains_key(map)) => {
                (self.needing_only(map), None)
            }
            None => (self.base_map_packages(), None),
        };
        self.packages
            .iter()
            .filter(|(id, p)| p.runs_per_game() && !kept.contains(id.as_str()))
            .map(|(id, _)| {
                let why = match playing {
                    Some(mode) => format!("This game plays {mode}, which does not use it."),
                    None => self
                        .plays_only(id)
                        .unwrap_or_else(|| "It needs another world than this map.".into()),
                };
                (id.clone(), why)
            })
            .collect()
    }
    /// Packages whose dependencies provide no world other than `world`.
    fn needing_only(&self, world: &str) -> BTreeSet<&str> {
        self.packages
            .keys()
            .map(String::as_str)
            .filter(|id| {
                self.closure([*id])
                    .iter()
                    .all(|dep| self.packages[*dep].worlds.keys().all(|w| w == world))
            })
            .collect()
    }
    /// Whether `package` may use content of the namespace `namespace`: its
    /// own, a dependency's, or an enabled optional dependency's.
    pub fn uses(&self, package: &str, namespace: &str) -> bool {
        namespace == package
            || self.packages.get(package).is_some_and(|p| {
                p.manifest.dependencies.contains_key(namespace)
                    || (p.manifest.optional_dependencies.contains_key(namespace)
                        && self.packages.contains_key(namespace))
            })
    }
    /// Whether the package `id` is enabled.
    pub fn enabled(&self, id: &str) -> bool {
        self.packages.contains_key(id)
    }
    pub fn world(&self) -> Option<(&Package, &String, &content::ChunkWorld)> {
        self.packages
            .values()
            .find_map(|p| p.worlds.iter().next().map(|(id, w)| (p, id, w)))
    }
    pub fn entity(&self, id: &str) -> Option<(&Package, &content::EntityKind)> {
        let p = self.packages.get(id.split(':').next()?)?;
        Some((p, p.entities.get(id)?))
    }
    pub fn model(&self, id: &str) -> Option<&content::BoxModel> {
        self.packages.get(id.split(':').next()?)?.models.get(id)
    }
    pub fn texture(&self, id: &str) -> Option<&content::Texture> {
        self.packages.get(id.split(':').next()?)?.textures.get(id)
    }
    pub fn block(&self, id: &str) -> Option<&content::BlockDef> {
        self.packages.get(id.split(':').next()?)?.blocks.get(id)
    }
    /// A movement controller's module.
    pub fn controller(&self, id: &str) -> Option<&[u8]> {
        self.packages
            .get(id.split(':').next()?)?
            .controllers
            .get(id)
            .map(Vec::as_slice)
    }
    /// Every package's archetypes, in package then id order.
    pub fn archetypes(&self) -> impl Iterator<Item = (&String, &content::ArchetypeDef)> {
        self.packages.values().flat_map(|p| p.archetypes.iter())
    }
    pub fn huds(&self) -> impl Iterator<Item = (&String, &content::HudPanel)> {
        self.packages.values().flat_map(|p| p.huds.iter())
    }
    /// Every package's HUD region layouts, with the package they come from.
    pub fn hud_regions(&self) -> impl Iterator<Item = (&str, &String, &bri_content::hud::Layout)> {
        self.packages.iter().flat_map(|(package, p)| {
            p.hud_regions
                .iter()
                .map(move |(id, l)| (package.as_str(), id, l))
        })
    }
    pub fn binds(&self) -> impl Iterator<Item = (&String, &content::Binds)> {
        self.packages.values().flat_map(|p| p.binds.iter())
    }
    /// Help pages, by package id.
    pub fn help(&self) -> impl Iterator<Item = (&String, &content::HelpPages)> {
        self.packages
            .iter()
            .flat_map(|(id, p)| p.help.values().map(move |h| (id, h)))
    }
    pub fn behaviours(&self) -> impl Iterator<Item = (&String, &content::Behaviour)> {
        self.packages
            .iter()
            .filter_map(|(id, p)| p.behaviour.as_ref().map(|b| (id, b)))
    }
}
