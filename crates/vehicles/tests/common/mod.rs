//! The vehicle catalog a test runs on, by role: the synthetic stand-ins
//! (`bri_vehicles::testing`) everywhere, and v20's converted vehicles where
//! that content is present (the push gate runs those with
//! `--include-ignored`).
#![allow(dead_code)]
use bri_vehicles::{testing, *};
use rapier3d::prelude::*;

pub struct Fixture {
    pub pack: Pack,
    /// A strafe-steered four-wheel car with passenger seats.
    pub car: &'static str,
    /// Wheeled, with an attached turret and its gunner in seat 2.
    pub tank: &'static str,
    /// Wheeled, with Blockland's wheeled flying forces.
    pub flying_car: &'static str,
    pub skis: &'static str,
    /// The `Flying` family.
    pub carpet: &'static str,
    pub horse: &'static str,
    pub rowboat: &'static str,
    /// A player-type gun that charges.
    pub cannon: &'static str,
    /// A standalone player-type gun turret.
    pub turret: &'static str,
    pub ball: &'static str,
    pub tumble: &'static str,
}

impl Fixture {
    pub fn synthetic() -> Self {
        Self {
            pack: testing::pack(),
            car: testing::CAR,
            tank: testing::TANK,
            flying_car: testing::FLYING_CAR,
            skis: testing::SKIS,
            carpet: testing::CARPET,
            horse: testing::HORSE,
            rowboat: testing::ROWBOAT,
            cannon: testing::CANNON,
            turret: testing::TURRET,
            ball: testing::BALL,
            tumble: testing::TUMBLE,
        }
    }
    /// v20's vehicles, converted by `tools/bootstrap.py`.
    pub fn content() -> Self {
        Self {
            pack: content_pack(),
            car: "v20.vehicle.jeepvehicle",
            tank: "v20.vehicle.tankvehicle",
            flying_car: "v20.vehicle.flyingwheeledjeepvehicle",
            skis: "v20.vehicle.skivehicle",
            carpet: "v20.vehicle.magiccarpetvehicle",
            horse: "v20.vehicle.horsearmor",
            rowboat: "v20.vehicle.rowboatarmor",
            cannon: "v20.vehicle.cannonturret",
            turret: "v20.vehicle.tankturretplayer",
            ball: "v20.vehicle.ballvehicle",
            tumble: "v20.vehicle.deathvehicle",
        }
    }
    pub fn definition(&self, id: &str) -> &Definition {
        self.pack
            .definitions
            .iter()
            .find(|d| d.id == id)
            .unwrap_or_else(|| panic!("no vehicle {id}"))
    }
    pub fn vehicles(&self) -> VehiclesWorld {
        VehiclesWorld::new(self.pack.clone()).unwrap()
    }
}

/// The repository's `content` folder, where the generated packs live.
pub fn content_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

/// Every package providing vehicles, as (content-root-relative key, the
/// directory its `vehicles.json` and asset paths resolve against): the
/// base `vehicles` package when one fills the role, then each Add-On's
/// `assets` folder in `packages.json` order, as the dedicated host
/// collects them. The hollowed base stub was removed 2026-12-15 — the
/// vehicles live in Add-On folders — so this is usually the Add-Ons
/// alone.
pub fn content_parts() -> Vec<(String, std::path::PathBuf)> {
    let content = content_root();
    let set = bri_package::packages::PackageSet::load_root(&content)
        .expect("content packages: run the documented importer first");
    let mut out = Vec::new();
    if let Ok(entry) = set.role("vehicles") {
        let dir =
            bri_package::packages::package_dir(&content, entry).expect("vehicles package dir");
        if dir.join("vehicles.json").is_file() {
            out.push((entry.dir.clone(), dir));
        }
    }
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(&content, p) else {
            continue;
        };
        let assets = dir.join("assets");
        if assets.join("vehicles.json").is_file() {
            out.push((format!("{}/assets", p.dir), assets));
        }
    }
    out
}

/// The merged catalog: the base pack when one fills the role, then each
/// Add-On's `assets/vehicles.json` merged into it (a duplicate id keeps
/// the first, and every merged asset is stamped with its package's dir).
pub fn content_pack() -> Pack {
    let content = content_root();
    let set = bri_package::packages::PackageSet::load_root(&content)
        .expect("content packages: run the documented importer first");
    let base = match set.role("vehicles") {
        Ok(entry) => Pack::load(
            bri_package::packages::package_dir(&content, entry)
                .expect("vehicles package directory")
                .join("vehicles.json"),
        )
        .expect("Run the documented importer first"),
        Err(_) => Pack::empty(),
    };
    let mut parts = Vec::new();
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(&content, p) else {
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

/// A physics world with a flat floor `half` units each way around the origin.
pub fn floor(half: f32) -> PhysicsWorld {
    let mut w = bri_physics::new_world();
    w.insert(
        RigidBodyBuilder::fixed().translation(glam::Vec3::new(0., -0.5, 0.)),
        ColliderBuilder::cuboid(half, 0.5, half),
    );
    w
}

/// Runs a test body on the synthetic catalog, and again on v20's converted
/// vehicles when that content is there (`--include-ignored`).
macro_rules! on_both {
    ($(#[$meta:meta])* fn $name:ident($f:ident: &Fixture) $body:block) => {
        $(#[$meta])*
        mod $name {
            #[allow(unused_imports)]
            use super::*;
            fn body($f: &Fixture) $body
            #[test]
            fn synthetic() {
                body(&Fixture::synthetic())
            }
            #[test]
            #[ignore = "requires generated v20 content"]
            fn content() {
                body(&Fixture::content())
            }
        }
    };
}
