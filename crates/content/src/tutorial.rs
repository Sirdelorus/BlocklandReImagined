//! Native tutorial pack index (`tutorial.json`): the Tutorial map's brick
//! layouts, its target practice schedule and the target models, converted
//! from `Map_Tutorial`.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Schema 3 records each texture's SHA-256 beside its file name; schema 2
/// named the files by their hash instead.
pub const PACK_SCHEMA: u32 = 3;
pub const PACK_INDEX: &str = "tutorial.json";

/// `TutorialTarget`, `TutorialTargetM` and the `...Hit` datablocks
/// `ProjectileData::onCollision` swaps in (`tutorial.cs`, "Target
/// Shooting"): each names one of these shapes.
pub const TARGET_SHAPE: &str = "v20/add-ons/map_tutorial/target.dts";
pub const TARGET_HIT_SHAPE: &str = "v20/add-ons/map_tutorial/targethit.dts";
pub const TARGET_M_SHAPE: &str = "v20/add-ons/map_tutorial/targetm.dts";
pub const TARGET_M_HIT_SHAPE: &str = "v20/add-ons/map_tutorial/targetmhit.dts";
pub const TARGET_SHAPES: [&str; 4] = [
    TARGET_SHAPE,
    TARGET_HIT_SHAPE,
    TARGET_M_SHAPE,
    TARGET_M_HIT_SHAPE,
];
/// `setSkinName` replaces the `base.` prefix of a skinnable material:
/// `launchTarget` gives the marked target these skins.
pub const TARGET_SKINS: [&str; 4] = ["base", "m1", "m2", "m3"];
const MAX_TEXTURES: usize = 64;

/// `tutorial.json` in the tutorial pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackIndex {
    pub schema_version: u32,
    /// Native world loaded whenever the tutorial starts (`Tutorial_Part1.bls`).
    pub part1: String,
    /// Native world that replaces it at the Light room (`Tutorial_Part2.bls`).
    pub part2: String,
    /// `targetSetup.txt` resolved to launch times.
    pub targets: Vec<TargetLaunch>,
    /// When the schedule reaches the end of `targetSetup.txt`.
    pub targets_end_ms: u32,
    /// Native shape file of each of [`TARGET_SHAPES`], by asset id; each
    /// value is pack-relative, bare or under `models/`.
    pub shapes: BTreeMap<String, String>,
    /// The target shapes' textures and skins, by lower-case material file
    /// name as the shapes name them (`gray50.png`, `m1.target.png`); each
    /// value is pack-relative, bare or under `textures/`.
    pub textures: BTreeMap<String, String>,
    /// The SHA-256 of each texture's stored bytes, keyed like
    /// [`Self::textures`]. Schema 2 embedded the hash in the file name.
    pub texture_sha256: BTreeMap<String, String>,
}
/// One `launchTarget(row, speed, type)` call of the target practice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetLaunch {
    pub at_ms: u32,
    /// Lane 1-3.
    pub row: u8,
    /// Scroll speed 1-5.
    pub speed: u8,
    /// Original target type word: empty for the plain target, `m`/`m1`-`m4`
    /// for the marked target and its skins.
    pub kind: String,
}
impl TargetLaunch {
    /// `launchTarget`: a type containing `m` is `TutorialTargetM`, and `m1`
    /// to `m4` pick the skins `base`, `m1`, `m2` and `m3`. Returns whether
    /// the target is marked and its skin (`base` when none is set).
    pub fn look(&self) -> (bool, &'static str) {
        let marked = self.kind.contains('m');
        let skin = match self.kind.as_str() {
            "m4" => "m3",
            "m3" => "m2",
            "m2" => "m1",
            _ => "base",
        };
        (marked, skin)
    }
}

fn plain_file(file: &str, suffix: &[&str]) -> bool {
    suffix.iter().any(|s| file.ends_with(s))
        && !file.contains(['/', '\\', ':'])
        && !file.starts_with('.')
        && file.len() <= 128
}

/// A pack-relative file value: a bare name (what a regenerated pack stores)
/// or the same name one directory down under `dir`, for packs that sort
/// their shapes and textures into subfolders. The remainder still has to
/// pass [`plain_file`], so `..`, separators and dotfiles stay out.
fn packed_file(file: &str, suffix: &[&str], dir: &str) -> bool {
    plain_file(file, suffix)
        || file
            .strip_prefix(&format!("{dir}/"))
            .is_some_and(|rest| plain_file(rest, suffix))
}

impl PackIndex {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == PACK_SCHEMA,
            "Unsupported tutorial pack schema {}",
            self.schema_version
        );
        for file in [&self.part1, &self.part2] {
            ensure!(
                plain_file(file, &[".world.json"]),
                "Invalid tutorial world filename"
            );
        }
        ensure!(self.targets.len() <= 1024, "Too many tutorial targets");
        let mut last = 0;
        for target in &self.targets {
            ensure!(
                (1..=3).contains(&target.row)
                    && (1..=5).contains(&target.speed)
                    && ["", "m", "m1", "m2", "m3", "m4"].contains(&target.kind.as_str())
                    && target.at_ms >= last
                    && target.at_ms <= self.targets_end_ms,
                "Invalid tutorial target launch"
            );
            last = target.at_ms;
        }
        ensure!(
            self.targets_end_ms <= 3_600_000,
            "Tutorial target schedule too long"
        );
        ensure!(
            self.shapes.len() == TARGET_SHAPES.len()
                && TARGET_SHAPES.iter().all(|id| self.shapes.contains_key(*id))
                && self
                    .shapes
                    .values()
                    .all(|f| packed_file(f, &[".glb", ".shape.json"], "models")),
            "The tutorial pack needs exactly the four target shapes"
        );
        ensure!(
            self.textures.len() <= MAX_TEXTURES
                && self.textures.iter().all(|(name, file)| {
                    name.len() <= 64
                        && *name == name.to_ascii_lowercase()
                        && !name.contains(['/', '\\', ':'])
                        && packed_file(file, &[".png", ".jpg"], "textures")
                }),
            "Invalid tutorial target textures"
        );
        ensure!(
            self.textures.keys().collect::<Vec<_>>()
                == self.texture_sha256.keys().collect::<Vec<_>>()
                && self
                    .texture_sha256
                    .values()
                    .all(|sha| sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())),
            "Every tutorial texture needs its SHA-256 checksum"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packed_files_allow_one_subfolder_and_stay_traversal_safe() {
        assert!(packed_file("target.glb", &[".glb"], "models"));
        assert!(packed_file("models/target.glb", &[".glb"], "models"));
        assert!(packed_file("models/board shape.glb", &[".glb"], "models"));
        assert!(!packed_file("models/target.dae", &[".glb"], "models"));
        assert!(!packed_file("../models/target.glb", &[".glb"], "models"));
        assert!(!packed_file("models/../target.glb", &[".glb"], "models"));
        assert!(!packed_file("models/.hidden.glb", &[".glb"], "models"));
        assert!(!packed_file("textures/target.glb", &[".glb"], "models"));
        assert!(packed_file(
            "textures/red.png",
            &[".png", ".jpg"],
            "textures"
        ));
    }
    #[test]
    fn launch_types_pick_the_datablock_and_skin_like_launch_target() {
        let look = |kind: &str| {
            TargetLaunch {
                at_ms: 0,
                row: 1,
                speed: 1,
                kind: kind.into(),
            }
            .look()
        };
        assert_eq!(look(""), (false, "base"));
        assert_eq!(look("m"), (true, "base"));
        assert_eq!(look("m1"), (true, "base"));
        assert_eq!(look("m2"), (true, "m1"));
        assert_eq!(look("m4"), (true, "m3"));
    }
}
