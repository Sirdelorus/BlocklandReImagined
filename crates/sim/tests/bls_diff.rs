//! V21's SpeedKart saves against their converted `.world.json`: which brick
//! lines did the conversion lose, and why? Point `SK_BLS` at an original
//! save (e.g. from .research/reference/Blockland V21/Add-Ons) and optionally
//! `SK_WORLD` at its converted file (default: descent's).

use bri_package::packages::PackageSet;
use bri_sim::definitions::catalog_with;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn content_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("content")
}

/// The merged brick catalog a dedicated host builds for this content root.
fn catalog(root: &Path) -> bri_content::brick::Catalog {
    let set = PackageSet::load_root(root).unwrap_or_else(|e| panic!("content packages: {e:#}"));
    let extras: Vec<(String, PathBuf)> = set
        .packages
        .iter()
        .filter(|p| p.role.is_none())
        .filter_map(|p| {
            let dir = bri_package::packages::package_dir(root, p)
                .ok()?
                .join("assets");
            if dir.join("brick-catalog/stock-catalog.json").is_file() {
                Some((format!("{}/assets", p.dir), dir.join("brick-catalog")))
            } else {
                None
            }
        })
        .collect();
    catalog_with(
        &bri_package::testing::pack_dir(root, "brick_catalog"),
        &extras,
    )
    .expect("Run the documented importer first")
}

// A diagnostic, not a regression test: it needs the original V21 save on
// disk. Run with `SK_BLS=/path/to/save.bls cargo test -- --ignored --exact
// bls_vs_world_json`.
#[test]
#[ignore = "needs SK_BLS pointed at an original .bls"]
fn bls_vs_world_json() {
    let root = content_root();
    let save =
        std::env::var("SK_BLS").unwrap_or_else(|_| panic!("set SK_BLS to the original .bls"));
    // The kart pack lives in the default content tree (it used to live in
    // `.research/speedkart-pack`).
    let world_file = std::env::var("SK_WORLD").unwrap_or_else(|_| {
        "addons/speedkart-pack/gamemode_speedkart/server/assets/tracks/descent.world.json".into()
    });

    let catalog = catalog(&root);
    let bytes = std::fs::read(&save).unwrap_or_else(|e| panic!("{save}: {e}"));
    let (world, skipped) = bri_bls::bls::read_counting(&bytes, &catalog, "probe", "map/probe")
        .unwrap_or_else(|e| panic!("parse: {e:#}"));
    eprintln!("parsed bricks: {}; skipped: {skipped}", world.bricks.len());

    // The committed conversion's brick lines (each brick's own record).
    let value: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join(&world_file)).unwrap_or_else(|e| panic!("{world_file}: {e}")),
    )
    .unwrap();
    let bricks = value["bricks"].as_object().expect("bricks map");
    let mut have: BTreeMap<String, usize> = BTreeMap::new();
    for brick in bricks.values() {
        if let Some(recs) = brick["source_records"].as_array() {
            for rec in recs {
                let text = rec["text"].as_str().unwrap_or("");
                if !text.starts_with("+-") {
                    *have.entry(text.to_owned()).or_insert(0) += 1;
                }
            }
        }
    }

    // Every parsed brick's own line, counted once per brick.
    let mut want: BTreeMap<String, usize> = BTreeMap::new();
    for brick in world.bricks.values() {
        if let Some(rec) = brick.source_records.first() {
            *want.entry(rec.text.clone()).or_insert(0) += 1;
        }
    }

    eprintln!("world.json bricks: {}", bricks.len());
    for (text, n) in &want {
        if *n > have.get(text).copied().unwrap_or(0) {
            eprintln!("  x{n} lost from conversion: {text}");
        }
    }
    let mut extras = 0;
    for (text, n) in &have {
        if *n > want.get(text).copied().unwrap_or(0) {
            extras += 1;
            if extras <= 20 {
                eprintln!("  x{n} only in world.json: {text}");
            }
        }
    }
    let _ = extras;
}
