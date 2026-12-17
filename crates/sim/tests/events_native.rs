//! Every converted vanilla save runs its wrench events on the native engine.
use bri_sim::{
    definitions::Definitions,
    player::MoveInput,
    session::{Session, ToolCatalog},
    simulation::Simulation,
};
use glam::Vec3;
use rapier3d::prelude::*;
use std::{collections::BTreeMap, path::Path};

mod common;

fn json(path: &Path) -> anyhow::Result<serde_json::Value> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

#[test]
#[ignore = "requires generated v20 content"]
fn vanilla_save_events_install_and_run() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let content = root.join("content");
    let catalog = bri_events::Catalog::load(
        bri_package::testing::pack_dir(&content, "events").join("catalog.json"),
    )?;
    let audio = json(&bri_package::testing::pack_dir(&content, "audio").join("manifest.json"))?;
    let sounds: Vec<String> = audio["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["lists"]
                .as_array()
                .is_some_and(|l| l.iter().any(|v| v == "event-param:Sound"))
        })
        .filter_map(|s| s["id"].as_str().map(str::to_string))
        .collect();
    let music: Vec<String> = audio["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["lists"]
                .as_array()
                .is_some_and(|l| l.iter().any(|v| v == "event-param:Music"))
        })
        .filter_map(|s| s["id"].as_str().map(str::to_string))
        .collect();
    let brick_catalog = serde_json::from_value(json(
        &bri_package::testing::pack_dir(&content, "brick_catalog").join("stock-catalog.json"),
    )?)?;
    let effects = serde_json::from_value(json(
        &bri_package::testing::pack_dir(&content, "effects").join("effects.json"),
    )?)?;
    // The merged materials: the base bundle with every Add-On's print
    // packs after it (the C4 move, 2026-12-15, took the stock prints out
    // of the base `brick-materials.json`).
    let materials = common::merged_materials();
    let weapons = bri_weapons::Pack::from_json(&std::fs::read(
        bri_package::testing::pack_dir(&content, "weapons").join("weapons.json"),
    )?)?;
    // The hollowed base vehicles stub was removed 2026-12-15: merge the
    // Add-On providers, base first when one still fills the role.
    let set = bri_package::packages::PackageSet::load_root(&content)?;
    let vehicles = match set.role("vehicles") {
        Ok(entry) => {
            let dir = bri_package::packages::package_dir(&content, entry)?;
            bri_vehicles::Pack::load(dir.join("vehicles.json"))?
        }
        Err(_) => bri_vehicles::Pack::empty(),
    };
    let mut vehicle_parts = Vec::new();
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(&content, p) else {
            continue;
        };
        let file = dir.join("assets/vehicles.json");
        if !file.is_file() {
            continue;
        }
        vehicle_parts.push((
            format!("{}/assets", p.dir),
            bri_vehicles::Pack::load(&file)?,
        ));
    }
    let vehicles = vehicles.merge(vehicle_parts).0;
    let mut totals = BTreeMap::<String, usize>::new();
    let mut worlds = 0;
    for entry in std::fs::read_dir(bri_package::testing::pack_dir(&content, "worlds"))? {
        let path = entry?.path();
        if !path.to_string_lossy().ends_with(".world.json") {
            continue;
        }
        // The worlds pack holds JSON worlds and binary builds under the
        // same .world.json name; decode reads both, as the game does.
        let world = bri_world::build::decode(&std::fs::read(&path)?)?.world;
        if !world.bricks.values().any(|b| !b.events.is_empty()) {
            continue;
        }
        worlds += 1;
        let name = world.name.clone();
        let definitions = Definitions::load(
            &bri_package::testing::pack_dir(&content, "brick_catalog"),
            &bri_package::testing::pack_dir(&content, "geometry"),
        )?;
        let mut s = Session::new(Simulation::new(
            world,
            definitions,
            vec![
                ColliderBuilder::cuboid(500.0, 0.5, 500.0).translation(Vector::new(0.0, -0.5, 0.0)),
            ],
        )?);
        let mut tools = ToolCatalog::from_native(&brick_catalog, &effects, &materials)?;
        tools.install_items(weapons.items.keys().cloned())?;
        s.set_weapon_pack(weapons.clone())?;
        s.set_vehicle_pack(vehicles.clone(), Vec::new())?;
        tools.install_special(
            music.clone(),
            s.vehicle_choices().into_iter().map(|(id, _)| id),
        )?;
        s.set_tool_catalog(tools)?;
        s.set_event_catalog(catalog.clone(), sounds.clone())?;
        s.set_spawn_points(vec![Vec3::new(0.0, 0.05, 0.0)])?;
        let owner = s.join("Tester".into(), Vec3::new(0.0, 0.05, 0.0), true)?;
        s.movement(owner, 1, MoveInput::default())?;
        s.step()?;
        let install: Vec<_> = s.take_event_diagnostics();
        assert!(
            install.iter().all(|d| !d.contains("events disabled")),
            "{name}: {install:?}"
        );
        let triggered: Vec<_> = s
            .simulation()
            .state()
            .bricks
            .iter()
            .filter(|(_, b)| {
                b.events.iter().any(|r| {
                    matches!(
                        r.input.as_str(),
                        "onActivate" | "onPlayerTouch" | "onProjectileHit"
                    )
                })
            })
            .map(|(id, b)| (*id, b.events[0].input.clone()))
            .collect();
        for (brick, input) in &triggered {
            s.fire_brick_input(*brick, input, Some(owner));
        }
        for tick in 0..1200u64 {
            s.movement(owner, tick + 2, MoveInput::default())?;
            s.step()?;
        }
        let diagnostics = s.take_event_diagnostics();
        for d in &diagnostics {
            let key = d
                .split(": ")
                .skip(1)
                .collect::<Vec<_>>()
                .join(": ")
                .chars()
                .take(90)
                .collect::<String>();
            *totals.entry(key).or_default() += 1;
        }
        eprintln!(
            "{name}: fired {} bricks, {} diagnostics, {} pending",
            triggered.len(),
            diagnostics.len(),
            s.pending_events()
        );
    }
    eprintln!("{worlds} evented worlds; diagnostics by kind:");
    for (kind, count) in &totals {
        eprintln!("  {count:5}  {kind}");
    }
    assert!(worlds > 0);
    Ok(())
}
