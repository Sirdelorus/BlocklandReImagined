//! `packages.json`: the packages a client or server loads, from where, and on
//! which side. The client and the dedicated server both read it from the
//! content root; without one they load the base game's own list and the
//! default Add-Ons.
use crate::diag::{Diagnostic, Diagnostics};
use crate::id::{self, Version};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub const PACKAGES_FILE: &str = "packages.json";
pub const PACKAGES_SCHEMA: u32 = 1;
/// The Add-On budget: the stock list plus a player's whole imported bundle,
/// with room to grow. A co-located Add-On counts once per component the
/// lists name, and discovery counts what it finds beside them.
pub const MAX_PACKAGES: usize = 512;
pub const MAX_PACKAGES_BYTES: u64 = 1024 * 1024;

/// Where a package runs, which decides what a joining client must agree on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Only the server loads it (reference worlds, lesson scripts). Never
    /// compared at join and never sent.
    Server,
    /// Both load it and simulate with it. Its hash must match to join.
    Shared,
    /// Presentation only (UI, sound, effects). A difference is reported to
    /// the joining player but does not refuse the join.
    Client,
}

impl Side {
    pub fn on_client(self) -> bool {
        self != Self::Server
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageSet {
    pub schema_version: u32,
    /// In load order.
    pub packages: Vec<PackageEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageEntry {
    /// Package id; see [`id::content_namespace`] for the namespace its
    /// content uses.
    pub id: String,
    /// `major.minor.patch`.
    pub version: String,
    pub side: Side,
    /// Directory under the content root.
    pub dir: String,
    /// The engine system that reads this package, for packages the engine
    /// consumes directly (`weapons`, `map_bundle`, ...). At most one package
    /// fills each role. Packages without a role are loaded, hashed and agreed
    /// on, and are read by whichever system consumes their content kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// The base game's package list, used when the content root has no
/// `packages.json` of its own.
pub const BASE_PACKAGES: &str = include_str!("../base-packages.json");

impl PackageSet {
    pub fn base() -> Self {
        Self::parse(BASE_PACKAGES.as_bytes()).expect("the base package list is valid")
    }

    /// `root/packages.json` when present, otherwise [`Self::base`] followed
    /// by the default Add-Ons installed under `root` ([`crate::defaults`]):
    /// what a release's own `packages.json` lists. Each Add-On's side is
    /// its manifest's ([`crate::library::follow_manifest_sides`]), and each
    /// Add-On's companions follow it ([`crate::library::follow_companions`]).
    pub fn load_root(root: &Path) -> Result<Self> {
        let path = root.join(PACKAGES_FILE);
        if path.exists() {
            let mut set = Self::load(&path)?;
            crate::library::follow_manifest_sides(root, &mut set);
            crate::library::follow_companions(root, &mut set);
            Ok(set)
        } else {
            let mut set = Self::base();
            set.packages.extend(crate::defaults::installed(root));
            Ok(set)
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let set: Self = serde_json::from_slice(bytes).context("Decoding packages.json")?;
        set.validate().into_result()?;
        Ok(set)
    }

    /// Read `packages.json` from a content root.
    pub fn load(path: &Path) -> Result<Self> {
        let meta = std::fs::symlink_metadata(path)
            .with_context(|| format!("Missing package list {}", path.display()))?;
        ensure!(
            meta.is_file() && meta.len() <= MAX_PACKAGES_BYTES,
            "Package list must be a regular file of at most {MAX_PACKAGES_BYTES} bytes: {}",
            path.display()
        );
        Self::parse(&std::fs::read(path)?).with_context(|| format!("Reading {}", path.display()))
    }

    pub fn validate(&self) -> Diagnostics {
        let mut out = Diagnostics::default();
        let here = PACKAGES_FILE;
        if self.schema_version != PACKAGES_SCHEMA {
            out.push(
                Diagnostic::error(
                    "packages.schema_version",
                    format!(
                        "schema_version {} is not supported; this game reads {PACKAGES_SCHEMA}",
                        self.schema_version
                    ),
                )
                .at(format!("{here}#/schema_version")),
            );
        }
        if self.packages.len() > MAX_PACKAGES {
            out.push(Diagnostic::error(
                "packages.too_many",
                format!(
                    "{} packages; the limit is {MAX_PACKAGES}",
                    self.packages.len()
                ),
            ));
        }
        let mut ids = BTreeSet::new();
        let mut dirs = BTreeSet::new();
        let mut roles = BTreeSet::new();
        for (index, package) in self.packages.iter().enumerate() {
            let at = |field: &str| format!("{here}#/packages/{index}/{field}");
            if let Some(problem) = id::namespace_problem(&package.id) {
                out.push(
                    Diagnostic::error(
                        "packages.id",
                        format!("package id `{}` {problem}", package.id),
                    )
                    .at(at("id")),
                );
            }
            if !ids.insert(package.id.as_str()) {
                out.push(
                    Diagnostic::error(
                        "packages.duplicate",
                        format!("package `{}` is listed twice", package.id),
                    )
                    .at(at("id")),
                );
            }
            if let Err(problem) = Version::parse(&package.version) {
                out.push(Diagnostic::error("packages.version", problem).at(at("version")));
            }
            if let Err(problem) = relative_dir(&package.dir) {
                out.push(Diagnostic::error("packages.dir", problem).at(at("dir")));
            } else if !dirs.insert(package.dir.to_ascii_lowercase()) {
                out.push(
                    Diagnostic::error(
                        "packages.duplicate_dir",
                        format!("directory `{}` is used by two packages", package.dir),
                    )
                    .at(at("dir")),
                );
            }
            if let Some(role) = &package.role
                && !roles.insert(role.as_str())
            {
                out.push(
                    Diagnostic::error(
                        "packages.role_conflict",
                        format!("role `{role}` is filled by more than one package"),
                    )
                    .at(at("role"))
                    .hint("the engine reads exactly one package per role; list only one"),
                );
            }
        }
        out
    }

    /// The package filling `role`.
    pub fn role(&self, role: &str) -> Result<&PackageEntry> {
        self.packages
            .iter()
            .find(|p| p.role.as_deref() == Some(role))
            .with_context(|| format!("No package provides the `{role}` role in packages.json"))
    }

    /// The directory of the package filling `role`, contained in `root`.
    pub fn role_dir(&self, root: &Path, role: &str) -> Result<PathBuf> {
        package_dir(root, self.role(role)?)
    }
}

/// A package's directory, resolved and confirmed to stay inside `root`.
pub fn package_dir(root: &Path, package: &PackageEntry) -> Result<PathBuf> {
    relative_dir(&package.dir).map_err(anyhow::Error::msg)?;
    let root = root
        .canonicalize()
        .with_context(|| format!("Missing content root {}", root.display()))?;
    let path = root.join(&package.dir).canonicalize().with_context(|| {
        format!(
            "Package `{}` is missing its directory {}",
            package.id, package.dir
        )
    })?;
    ensure!(
        path.starts_with(&root) && path.is_dir(),
        "Package `{}` directory must be a directory inside the content root",
        package.id
    );
    Ok(path)
}

fn relative_dir(dir: &str) -> std::result::Result<(), String> {
    match crate::path::problem(dir) {
        None => Ok(()),
        Some(problem) => Err(format!(
            "`{dir}` must be a plain relative directory under the content root: {problem}"
        )),
    }
}

/// The animation libraries the archetypes of the package at `dir` give the
/// body `model` (`animation_libraries`: asset ids `package:asset/file`, as
/// UE2 links animation sets to a mesh), each once, in the order read.
pub fn animation_library_ids(dir: &Path, model: &str) -> Vec<String> {
    let mut libraries: Vec<String> = Vec::new();
    let Ok(archetypes) = std::fs::read_dir(dir.join("assets/archetypes")) else {
        return libraries;
    };
    let mut paths: Vec<_> = archetypes.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Some(json) = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            continue;
        };
        if json["model"].as_str() != Some(model) {
            continue;
        }
        for library in json["animation_libraries"].as_array().into_iter().flatten() {
            if let Some(id) = library.as_str()
                && !libraries.iter().any(|l| l.eq_ignore_ascii_case(id))
            {
                libraries.push(id.to_owned());
            }
        }
    }
    libraries
}

/// Every animation library (lower-case `package:asset/file` id) any enabled
/// package's archetypes name. These shapes are read whole as libraries
/// (`animation_library_ids`), so a scan of a package's standalone shapes
/// leaves them out.
pub fn animation_library_set(
    root: &Path,
    packages: &PackageSet,
) -> std::collections::BTreeSet<String> {
    let mut libraries = std::collections::BTreeSet::new();
    for entry in &packages.packages {
        let Ok(dir) = package_dir(root, entry) else {
            continue;
        };
        let Ok(archetypes) = std::fs::read_dir(dir.join("assets/archetypes")) else {
            continue;
        };
        for path in archetypes.flatten().map(|e| e.path()) {
            let Some(json) = std::fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            else {
                continue;
            };
            libraries.extend(
                json["animation_libraries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|id| id.as_str().map(str::to_ascii_lowercase)),
            );
        }
    }
    libraries
}

/// Where the animation library `id` (`package:asset/file`) is: its package's
/// directory and the shape file its `assets/content.json` gives it, relative to
/// that directory. The package must be enabled.
pub fn animation_library_file(
    root: &Path,
    packages: &PackageSet,
    id: &str,
) -> Result<(PathBuf, String)> {
    let (package, _) = id
        .split_once(':')
        .context("an animation library is `package:asset/file`")?;
    let entry = packages
        .packages
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(package))
        .with_context(|| format!("animation library {id}: package {package} is not enabled"))?;
    let dir = package_dir(root, entry)?.canonicalize()?;
    let content: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("assets/content.json"))?)?;
    let file = content["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["id"].as_str().is_some_and(|c| c.eq_ignore_ascii_case(id)))
        .and_then(|c| c["file"].as_str())
        .with_context(|| format!("animation library {id} is not in its package"))?;
    Ok((dir, file.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, dir: &str, role: Option<&str>) -> PackageEntry {
        PackageEntry {
            id: id.into(),
            version: "1.0.0".into(),
            side: Side::Shared,
            dir: dir.into(),
            role: role.map(Into::into),
        }
    }

    #[test]
    fn problems_are_named() {
        let set = PackageSet {
            schema_version: 1,
            packages: vec![
                entry("v20-weapons", "weapons/pack", Some("weapons")),
                entry("v20-weapons", "../escape", Some("weapons")),
                entry("Bad", "x", None),
            ],
        };
        let d = set.validate();
        assert_eq!(
            d.codes(),
            [
                "packages.duplicate",
                "packages.dir",
                "packages.role_conflict",
                "packages.id"
            ]
        );
    }

    #[test]
    fn base_list_is_valid_and_namespaced() {
        let base = PackageSet::base();
        assert_eq!(base.packages.len(), 16);
        for package in &base.packages {
            assert!(id::is_reserved(&package.id), "{}", package.id);
            assert_eq!(id::content_namespace(&package.id), id::BASE_NAMESPACE);
            assert!(package.role.is_some());
        }
    }

    #[test]
    fn animation_libraries_are_the_ones_archetypes_name() {
        let root = std::env::temp_dir().join(format!("bri-libs-{}", std::process::id()));
        let archetypes = root.join("soldier/assets/archetypes");
        std::fs::create_dir_all(&archetypes).unwrap();
        std::fs::write(
            archetypes.join("a.json"),
            r#"{"model":"m","animation_libraries":["Anims:asset/Run.shape.json","anims:asset/aim.shape.json"]}"#,
        )
        .unwrap();
        std::fs::write(archetypes.join("b.json"), r#"{"model":"m"}"#).unwrap();
        let set = PackageSet {
            schema_version: 1,
            packages: vec![entry("soldier", "soldier", None)],
        };
        let libraries = animation_library_set(&root, &set);
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(
            libraries.into_iter().collect::<Vec<_>>(),
            ["anims:asset/aim.shape.json", "anims:asset/run.shape.json"]
        );
    }

    #[test]
    fn roles_resolve() {
        let set = PackageSet {
            schema_version: 1,
            packages: vec![entry("v20-weapons", "weapons/pack", Some("weapons"))],
        };
        assert!(set.validate().is_empty());
        assert_eq!(set.role("weapons").unwrap().dir, "weapons/pack");
        assert!(set.role("audio").is_err());
    }
}
