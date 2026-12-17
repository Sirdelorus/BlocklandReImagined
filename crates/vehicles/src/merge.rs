//! One vehicles pack built from every package that provides vehicles: the
//! base game's pack first, then each other package in `packages.json` order.
use crate::schema::{Asset, Pack};
use bri_package::health::{Kind, Problem, package_folder};
use std::path::{Path, PathBuf};

/// The directory an asset's `path` is relative to: its package's, when the
/// pack was merged, else the pack's own `root`. A merged package's stamped
/// `dir` is relative to the content root (`content_root`), which is not
/// beside the base pack: the base packs sit under `base/`, so resolving a
/// package directory against `root`'s parent would land one level too low.
pub fn asset_root(content_root: &Path, root: &Path, asset: &Asset) -> PathBuf {
    match &asset.package {
        Some(dir) => content_root.join(dir),
        None => root.to_path_buf(),
    }
}

impl Pack {
    /// An empty pack: no definitions, no assets. The hollowed base
    /// `vehicles` stub was removed 2026-12-15 (the vehicles live in
    /// Add-On folders), so a merged view with no base package starts
    /// here. Every merged asset carries its package's stamped `dir`, so
    /// nothing resolves against a base root.
    pub fn empty() -> Self {
        Self {
            schema_version: crate::schema::SCHEMA_VERSION,
            definitions: vec![],
            assets: vec![],
            evidence: vec![],
            unresolved: vec![],
            animation_aliases: std::collections::BTreeMap::new(),
        }
    }

    /// Adds `parts`, each with the content-root-relative directory of its
    /// package, to this (the base) pack. A duplicate vehicle id keeps the
    /// first. Asset paths stay relative to their own package, recorded in
    /// `Asset::package`. Verify each part's assets before merging it. A
    /// duplicate is returned as a problem of the later package's folder.
    pub fn merge(mut self, parts: Vec<(String, Pack)>) -> (Pack, Vec<Problem>) {
        let mut notes = Vec::new();
        for (dir, part) in parts {
            for d in part.definitions {
                if self.definitions.iter().any(|e| e.id == d.id) {
                    notes.push(Problem::new(
                        package_folder(&dir),
                        Kind::Vehicle,
                        d.id.clone(),
                        "is already declared by an earlier Add-On, which keeps it; this one's is ignored",
                    ));
                } else {
                    self.definitions.push(d);
                }
            }
            self.assets.extend(part.assets.into_iter().map(|mut a| {
                a.package.get_or_insert_with(|| dir.clone());
                a
            }));
            self.evidence.extend(part.evidence);
            self.unresolved
                .extend(part.unresolved.into_iter().map(|u| format!("{dir}: {u}")));
            for (k, v) in part.animation_aliases {
                self.animation_aliases.entry(k).or_insert(v);
            }
        }
        (self, notes)
    }
}

/// The merged native catalog under `content_root`: the base `vehicles`
/// package when one still fills the role, then every Add-On's
/// `assets/vehicles.json` in `packages.json` order, as the dedicated host
/// collects them. The ignored probes that run on the converted content
/// load their catalog through here; the hollowed base stub's removal
/// (2026-12-15) means this is usually the Add-On folders alone.
#[cfg(test)]
pub fn load_native(content_root: &Path) -> Pack {
    let set = bri_package::packages::PackageSet::load_root(content_root)
        .unwrap_or_else(|e| panic!("{}: {e:#}", content_root.display()));
    let base = match set.role("vehicles") {
        Ok(entry) => Pack::load(
            bri_package::packages::package_dir(content_root, entry)
                .expect("vehicles package directory")
                .join("vehicles.json"),
        )
        .expect("Run the documented importer first"),
        Err(_) => Pack::empty(),
    };
    let mut parts = Vec::new();
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(content_root, p) else {
            continue;
        };
        let file = dir.join("assets/vehicles.json");
        if !file.is_file() {
            continue;
        }
        let part = Pack::load(&file).unwrap_or_else(|e| panic!("{file:?}: {e:#}"));
        parts.push((format!("{}/assets", p.dir), part));
    }
    let (pack, problems) = base.merge(parts);
    for problem in &problems {
        eprintln!("vehicle merge: {problem}");
    }
    pack
}
