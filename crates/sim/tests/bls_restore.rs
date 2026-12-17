//! Restore brick lines a first conversion lost from a `.world.json`: parse
//! the original V21 save with the current reader and append whatever it has
//! that the committed conversion lacks, keeping every field later edits wrote
//! (rewritten event rows, names). Point `SK_BLS` at the original save and
//! `SK_WORLD` at its converted file (relative to content/); set `SK_FIX=1`
//! to write the result back.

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

// A one-shot migration diagnostic, not a regression test: it needs the
// original V21 save on disk. Run with `SK_BLS=/path/to/save.bls cargo test
// -- --ignored --exact restore_missing_bricks` (add SK_FIX=1 to write).
#[test]
#[ignore = "needs SK_BLS pointed at an original .bls"]
fn restore_missing_bricks() {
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
    let (fresh, skipped) = bri_bls::bls::read_counting(&bytes, &catalog, "restore", "map/restore")
        .unwrap_or_else(|e| panic!("parse: {e:#}"));
    assert_eq!(skipped.lines(), 0, "the reader lost lines: {skipped}");

    let path = root.join(&world_file);
    let mut committed: bri_world::World =
        serde_json::from_slice(&std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?}: {e}")))
            .unwrap();
    let before = committed.bricks.len();

    // Committed bricks by their own source line.
    let mut have: BTreeMap<String, bri_world::BrickId> = BTreeMap::new();
    for (id, brick) in committed.bricks.iter() {
        if let Some(rec) = brick.source_records.first() {
            have.insert(rec.text.clone(), *id);
        }
    }

    let mut added = 0;
    for brick in fresh.bricks.values() {
        let own = brick
            .source_records
            .first()
            .expect("a brick keeps its own line");
        if !have.contains_key(&own.text) {
            let id = committed.next_brick_id;
            eprintln!("  +{id} {}", own.text);
            committed.bricks.insert(id, brick.clone());
            committed.next_brick_id += 1;
            added += 1;
        }
    }

    eprintln!(
        "{world_file}: {before} bricks before, +{added} restored, {} after",
        committed.bricks.len()
    );
    assert_eq!(committed.bricks.len(), fresh.bricks.len());

    if std::env::var("SK_FIX").is_ok_and(|v| v == "1") {
        committed
            .validate()
            .unwrap_or_else(|e| panic!("restored world: {e:#}"));
        let bytes = serde_json::to_vec(&committed).expect("serialize");
        std::fs::write(&path, &bytes).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        eprintln!("wrote {path:?} ({} bytes)", bytes.len());
    }
}
