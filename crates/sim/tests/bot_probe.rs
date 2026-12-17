//! Headless SpeedKart audits. Set BRI_SPEEDKART_CONTENT to a separate
//! content root for the optional pack. Only race_drivers needs the host preview.
//!
//! Track hole bots (V21 parity): on Green Hills,
//! V21's powered holes spawned bots that moved about; the statues stayed put.
//! This loads each hole-bearing track through the mode itself and measures
//! which of its hole bots actually move once the round is live, and asserts
//! no member is left stuck dead-and-held (the late-load bug: a hole brick
//! whose bot joined inside the engine's 0.2 s respawn cooldown missed the
//! one-shot reset chain and stood bodyless until some later reset).

use bri_package::packages::PackageSet;
use bri_package_runtime::{Catalog, Store};
use bri_sim::{
    bot_kind::{BotKind, BotPack},
    definitions::Definitions,
    map_catalog::{MapCatalog, MapProvider},
    player::MoveInput,
    session::{PackageSave, Session},
    simulation::Simulation,
};
use bri_world::World;
use glam::Vec3;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The game mode this test runs (the pack's own).
const MODE: &str = "gamemode_speedkart-rules:mode/speedkart";

// The host pack stores the index in its rotation, in slugs() order.
const TRACKS: &[&str] = &[
    "descent",
    "green-hills",
    "harbor",
    "hydro-plant",
    "lighthouse",
    "north-pole",
    "sand-castle",
    "after-dark",
    "cavern-cross",
    "cliffside-cruise",
    "eskimo-raceway",
    "glacial-run",
    "neolith-cross",
    "red-raceway",
    "sandstorm",
    "sierra-castle",
    "volcano",
    "voyage",
];

fn content_root() -> PathBuf {
    if let Some(root) = std::env::var_os("BRI_SPEEDKART_CONTENT") {
        return root.into();
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("content")
}

/// The brick definitions a dedicated host builds for this content root.
fn definitions() -> Definitions {
    let root = content_root();
    let set = PackageSet::load_root(&root).unwrap_or_else(|e| panic!("content packages: {e:#}"));
    let extras: Vec<(String, PathBuf)> = set
        .packages
        .iter()
        .filter(|p| p.role.is_none())
        .filter_map(|p| {
            let dir = bri_package::packages::package_dir(&root, p)
                .ok()?
                .join("assets");
            if dir.join("brick-catalog/stock-catalog.json").is_file() {
                Some((format!("{}/assets", p.dir), dir.join("brick-catalog")))
            } else {
                None
            }
        })
        .collect();
    Definitions::load_with(
        &bri_package::testing::pack_dir(&root, "brick_catalog"),
        &bri_package::testing::pack_dir(&root, "geometry"),
        &extras,
    )
    .expect("Run the documented importer first")
}

/// v20's vehicles merged with the mode's karts, as a host merges them.
fn vehicle_pack() -> bri_vehicles::Pack {
    let root = content_root();
    // The restructured content root has no `vehicles` role; the dedicated
    // host treats it as optional and starts from an empty base pack.
    let base = match PackageSet::load_root(&root).and_then(|set| set.role_dir(&root, "vehicles")) {
        Ok(dir) => bri_vehicles::Pack::load(dir.join("vehicles.json"))
            .unwrap_or_else(|e| panic!("v20 vehicles: {e:#}")),
        Err(_) => bri_vehicles::Pack::empty(),
    };
    let karts = bri_vehicles::Pack::load(
        root.join("addons/speedkart-pack/speedkart-karts/assets/vehicles.json"),
    )
    .unwrap_or_else(|e| panic!("speedkart karts: {e:#}"));
    let (pack, problems) = base.merge(vec![("speedkart-karts".into(), karts)]);
    assert!(problems.is_empty(), "{problems:?}");
    pack
}

/// The weapon pack a dedicated host builds: v20's base weapons package with
/// every Add-On's `assets/weapons.json` merged on, so an event mounting one of
/// the game's images (a SetWeapon row) finds it in the session.
fn weapon_pack() -> bri_weapons::Pack {
    let root = content_root();
    let set = PackageSet::load_root(&root).unwrap_or_else(|e| panic!("content packages: {e:#}"));
    let base_path = bri_package::testing::pack_dir(&root, "weapons").join("weapons.json");
    let base = bri_weapons::Pack::from_json(
        &std::fs::read(&base_path).unwrap_or_else(|e| panic!("v20 weapons: {e}")),
    )
    .unwrap_or_else(|e| panic!("v20 weapons: {e:#}"));
    let mut parts = Vec::new();
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(&root, p) else {
            continue;
        };
        let file = dir.join("assets/weapons.json");
        if !file.is_file() {
            continue;
        }
        let part = bri_weapons::Pack::from_json(
            &std::fs::read(&file).unwrap_or_else(|e| panic!("{file:?}: {e}")),
        )
        .unwrap_or_else(|e| panic!("{file:?}: {e:#}"));
        parts.push((format!("{}/assets", p.dir), part));
    }
    let (pack, problems) = base.merge(parts);
    for problem in &problems {
        eprintln!("weapon merge: {problem}");
    }
    // Every image a SetWeapon row can mount must survive the merge.
    for id in [
        "v20.image.swordimage",
        "v20.image.gunimage",
        "v20.image.wandimage",
        "v20.image.wrenchimage",
        "v20.image.spearimage",
        "v20.image.bowimage",
        "v20.image.rocketlauncherimage",
        "v20.image.akimbogunimage",
    ] {
        assert!(pack.images.contains_key(id), "merged pack lost {id}");
    }
    pack
}

/// Every enabled Add-On's bot kinds, as the dedicated host collects them:
/// each Add-On's declared `bots` files (the host's `bot_providers` reads the
/// manifest's provisions; `assets/bots.json` when it declares none —
/// Blockhead carries a second file for its hole bot), a later id replacing an
/// earlier one.
fn bot_kinds(root: &Path) -> Vec<BotKind> {
    let set = PackageSet::load_root(root).unwrap_or_else(|e| panic!("content packages: {e:#}"));
    let mut by_id: BTreeMap<String, BotKind> = BTreeMap::new();
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(root, p) else {
            continue;
        };
        let mut files: Vec<String> = std::fs::read(dir.join("package.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .map(|manifest| {
                manifest["provides"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|p| p["kind"] == "bots")
                    .filter_map(|p| p["file"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if files.is_empty() && dir.join("assets/bots.json").is_file() {
            files.push("assets/bots.json".to_owned());
        }
        for file in files {
            let path = dir.join(&file);
            if !path.is_file() {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            let pack: BotPack =
                BotPack::from_json(&bytes).unwrap_or_else(|e| panic!("{path:?}: {e:#}"));
            for kind in pack.bots {
                by_id.insert(kind.id.clone(), kind);
            }
        }
    }
    by_id.into_values().collect()
}

/// The content root's map providers, the way `bri_net::map_content::catalog`
/// builds them: every roleless package's `map` provisions.
fn map_providers(root: &Path, set: &PackageSet) -> Vec<MapProvider> {
    let mut out = Vec::new();
    for p in set.packages.iter().filter(|p| p.role.is_none()) {
        let Ok(dir) = bri_package::packages::package_dir(root, p) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(dir.join("package.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        for provided in manifest["provides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["kind"] == "map")
        {
            let (Some(id), Some(file)) = (provided["id"].as_str(), provided["file"].as_str())
            else {
                continue;
            };
            out.push(MapProvider {
                package: p.id.clone(),
                id: id.to_owned(),
                bundle: dir.join(file),
            });
        }
    }
    out
}

/// The mode's server on its own content, with its `track` global seeded so it
/// loads the named save instead of the rotation default.
fn session_with_track(track: &str) -> Session {
    let root = content_root();
    let set = PackageSet::load_root(&root).unwrap_or_else(|e| panic!("content packages: {e:#}"));
    let (catalog, problems) = Catalog::load_skipping(&root, &set, true);
    let narrowed = catalog
        .for_mode(MODE)
        .unwrap_or_else(|e| panic!("mode {MODE}: {e:#?} (skipped: {problems:?})"));
    eprintln!(
        "mode catalog packages: {:?}",
        narrowed.packages.keys().collect::<Vec<_>>()
    );

    let index = TRACKS.iter().position(|name| *name == track).unwrap();
    let mut store = Store::default();
    store
        .namespace_mut("gamemode_speedkart-rules")
        .global
        .insert("track_index".into(), json!(index));
    let save = PackageSave {
        schema_version: bri_sim::session::PACKAGE_SAVE_SCHEMA,
        store,
        world: None,
    };

    // Slate is an Add-On map after the content restructure: no `map_bundle`
    // role remains, and the catalog resolves the legacy v20 mission id to
    // the map_slate Add-On's own directory.
    const SLATE: &str = "v20/add-ons/map_slate/slate.mis";
    let maps = MapCatalog::without_base(&map_providers(&root, &set)).expect("map catalog");
    let slate = maps.canonical_id(SLATE).expect("slate in map catalog");
    let native = bri_sim::map::NativeMap::load(maps.root(slate).unwrap(), slate).unwrap();
    let anchors = native.spawn_anchors().unwrap();
    let mut sim = Simulation::new(
        World::new(track.into(), SLATE.into(), vec![[1.0; 4], [0.0; 4]]),
        definitions(),
        native.colliders,
    )
    .unwrap();
    sim.attach_terrain(native.terrain, anchors).unwrap();
    sim.set_map_surfaces(native.surfaces);
    sim.set_map_regions(native.regions).unwrap();
    let seas =
        bri_content::environment_pack::Pack::load(&set.role_dir(&root, "environments").unwrap())
            .unwrap();
    sim.set_map_waters(native.waters, native.plate, std::sync::Arc::new(seas));
    let points =
        bri_sim::spawn::candidates(&sim.physics, &native.scene, &Default::default()).unwrap();
    let mut s = Session::new(sim);
    s.set_spawn_points(points).unwrap();
    s.set_map_id(SLATE);
    s.set_lan_host(false);
    s.set_world_save_root(root.clone());
    // As the host does (session_with): item definitions before any peer joins.
    s.set_weapon_pack(weapon_pack())
        .unwrap_or_else(|e| panic!("weapons: {e:#}"));
    // As the host does (playable_bot_kinds): only kinds whose body this
    // game's Add-Ons provide.
    let mut kinds = bot_kinds(&root);
    kinds.retain(|kind| {
        kind.body
            .as_deref()
            .is_none_or(|body| narrowed.archetypes().any(|(id, _)| id == body))
    });
    eprintln!(
        "bot kinds: {:?}",
        kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>()
    );
    s.set_vehicle_pack(vehicle_pack(), kinds)
        .unwrap_or_else(|e| panic!("vehicle pack: {e:#}"));
    s.set_tool_catalog(bri_sim::session::ToolCatalog {
        vehicles: s.vehicle_choices().into_iter().map(|(id, _)| id).collect(),
        ..Default::default()
    })
    .unwrap();
    let audio: serde_json::Value = serde_json::from_slice(
        &std::fs::read(set.role_dir(&root, "audio").unwrap().join("manifest.json")).unwrap(),
    )
    .unwrap();
    let sounds = audio["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["lists"]
                .as_array()
                .is_some_and(|l| l.iter().any(|v| v == "event-param:Sound"))
        })
        .filter_map(|s| s["id"].as_str().map(str::to_owned));
    s.set_event_catalog(
        bri_events::Catalog::load(
            bri_package::testing::pack_dir(&root, "events").join("catalog.json"),
        )
        .expect("Run the documented importer first"),
        sounds,
    )
    .unwrap();
    let spawn_points = s
        .install_packages(std::sync::Arc::new(narrowed), Some(save))
        .unwrap_or_else(|e| panic!("packages: {e:#}"));
    assert!(
        spawn_points.is_empty(),
        "the mode supplies no package world"
    );
    s
}

fn tick(s: &Session) -> u64 {
    s.simulation().state().tick
}

fn idle(s: &mut Session, owner: u64) -> u64 {
    let seq = 1_000_000 + tick(s);
    let _ = s.movement(owner, seq, MoveInput::default());
    s.step()
        .unwrap_or_else(|e| panic!("step at {}: {e:#}", tick(s)));
    tick(s)
}

/// Load `track` through the mode and audit its hole bots: wait for the round
/// to release, watch a window of ticks so any death is pinned to its tick,
/// assert no member is stuck dead-and-held (the late-load signature), then
/// sample every peer's feet over the movement window. V21's powered holes
/// spawn moving bots, so `min_movers` or more must move; the statues stay
/// put and are simply not counted.
fn audit(track: &str, min_movers: usize, watch_ticks: u32, sample_ticks: u32) {
    eprintln!("=== auditing {track} ===");
    let mut s = session_with_track(track);
    let p = s
        .join("Racer".into(), Vec3::new(0.0, 5.0, 0.0), false)
        .unwrap();

    // Wait until the mode has released its racers (the track is in).
    let mut released = None;
    for _ in 0..6000 {
        idle(&mut s, p);
        if s.is_alive(p) {
            released = Some(tick(&s));
            break;
        }
    }
    let l =
        released.unwrap_or_else(|| panic!("the racer was never released (now tick {})", tick(&s)));

    // Which save is actually loaded?
    let view = s.package_state();
    let index = view
        .packages
        .get("gamemode_speedkart")
        .and_then(|n| n.global.get("track_index"))
        .cloned()
        .unwrap_or_default();
    eprintln!("released at tick {l}; track_index: {index}");

    // Which save is really in the world? Count its bricks and bot holes.
    let state = s.simulation().state();
    let total = state.bricks.len();
    let holes = state
        .bricks
        .values()
        .filter(
            |b| matches!(&b.definition, bri_world::ContentRef::Resolved(k) if k.contains("hole")),
        )
        .count();
    eprintln!("world bricks: {total}; bot holes: {holes}");

    // Watch every peer through the window so a death is pinned to its tick
    // (and place), not just noticed later.
    let mut was_alive = s
        .vitals()
        .iter()
        .map(|(o, v)| (*o, v.alive))
        .collect::<BTreeMap<_, _>>();
    for i in 1..=watch_ticks {
        idle(&mut s, p);
        let now = s.vitals();
        for (owner, alive) in now.iter().map(|(o, v)| (*o, v.alive)) {
            if was_alive.get(&owner).copied() == Some(true) && !alive {
                eprintln!("owner {owner} died at tick {} (t+{i})", tick(&s));
            }
        }
        was_alive = now.iter().map(|(o, v)| (*o, v.alive)).collect();
    }
    for (owner, v) in s.vitals() {
        let hit_point = v.death.and_then(|d| d.hit).and_then(|h| h.point);
        eprintln!(
            "  owner {owner}: alive={} held={} died_tick={:?} death_point={hit_point:?}",
            v.alive, v.respawn_held, v.died_tick
        );
    }

    // The late-load bug's signature: a member dead and still respawn-held long
    // after the round went live. A bot whose hole landed inside the engine's
    // 0.2 s cooldown missed the one-shot chain; no later reset has come yet,
    // so it must be standing by now.
    let stuck = s
        .vitals()
        .iter()
        .filter(|(_, v)| !v.alive && v.respawn_held)
        .map(|(o, _)| *o)
        .collect::<Vec<_>>();
    assert!(
        stuck.is_empty(),
        "{track}: members stuck dead-and-held at tick {}: {stuck:?}",
        tick(&s)
    );

    let mut first: BTreeMap<u64, Vec3> = BTreeMap::new();
    let mut last: BTreeMap<u64, Vec3> = BTreeMap::new();
    for i in 0..sample_ticks {
        idle(&mut s, p);
        if i % 120 == 60 {
            for (st, _) in s.motion_states() {
                let owner = st.owner;
                if owner == p || !s.is_alive(owner) {
                    continue;
                }
                let feet = Vec3::from(st.feet);
                first.entry(owner).or_insert(feet);
                last.insert(owner, feet);
            }
        }
    }

    eprintln!("peers other than the racer: {}", first.len());
    let mut movers = 0;
    for (owner, f) in &first {
        let moved = last[owner].distance(*f);
        if moved > 0.5 {
            movers += 1;
        }
        eprintln!("peer {owner}: moved {moved:.2} over the window");
    }

    // V21's powered holes' bots walked about while the SetBotPowered(false)
    // ones stood as statues: several must move.
    assert!(
        movers >= min_movers,
        "{track}: only {movers} of {} hole bots moved (V21's powered holes \
         spawn moving bots)",
        first.len()
    );
    for text in s.take_event_diagnostics() {
        eprintln!("diag [{track}]: {text}");
    }
    eprintln!("=== {track} audit passed: {movers} movers ===");
}

// V21's /nexttrack told the whole game "\c3<name>\c2 changed the track"
// before the rotation began. The typed line goes through on_chat, as a
// client sends it; whoever pressed must see their own announcement.
#[test]
fn nexttrack_announces_the_changer() {
    let mut s = session_with_track("descent");
    let p = s
        .join("Admin".into(), Vec3::new(0.0, 5.0, 0.0), true)
        .unwrap();

    // Wait until the mode has released its racers (the track is in).
    for _ in 0..6000 {
        idle(&mut s, p);
        if s.is_alive(p) {
            break;
        }
    }
    assert!(s.is_alive(p), "never released");

    // Drain whatever the load itself announced.
    let _ = s.take_private_notices();

    // Typed /nexttrack, as a client sends it.
    let seq = 1_000_000 + tick(&s);
    let reply = s.command(p, seq, bri_sim::session::Command::Chat("/nexttrack".into()));
    eprintln!("command reply: {reply:?}");

    for _ in 0..8 {
        idle(&mut s, p);
    }
    let notices = s.take_private_notices();
    for (owner, notice) in &notices {
        match notice {
            bri_sim::session::Notice::Chat(text)
            | bri_sim::session::Notice::Center { text, .. }
            | bri_sim::session::Notice::Bottom { text, .. } => {
                eprintln!("chat to owner {owner}: {text}")
            }
            _ => {}
        }
    }
    let announced = notices.iter().any(|(_, n)| match n {
        bri_sim::session::Notice::Chat(text) => text.contains("changed the track"),
        _ => false,
    });
    assert!(announced, "no 'changed the track' line reached the admin");
}

// Load one track through the mode and prove every brick its save declares
// lands in the world: a missing brick definition drops its bricks at load,
// and v21's terrain class (modters, large cubes) may overlap what the first
// conversion once lost. The load reassigns ids, so match by definition and
// position instead.
fn track_places_every_brick(track: &str) {
    let mut s = session_with_track(track);
    let p = s
        .join("Admin".into(), Vec3::new(0.0, 5.0, 0.0), true)
        .unwrap();

    for _ in 0..6000 {
        idle(&mut s, p);
        if s.is_alive(p) {
            break;
        }
    }
    assert!(s.is_alive(p), "never released");

    let state = s.simulation().state();
    eprintln!("{track} world bricks: {}", state.bricks.len());

    // The load reassigns ids, so match by definition and position instead:
    // every brick the file declares must stand where the save put it.
    let value: serde_json::Value = serde_json::from_slice(
        &std::fs::read(content_root().join(format!(
            "addons/speedkart-pack/gamemode_speedkart/server/assets/tracks/{track}.world.json"
        )))
        .unwrap(),
    )
    .unwrap();
    // Exact match by definition and position bits: the session deserializes
    // this very file, so no epsilon is needed.
    let bits = |p: [f32; 3]| [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
    let mut have: std::collections::HashMap<(String, [u32; 3]), i64> = Default::default();
    for brick in state.bricks.values() {
        let bri_world::ContentRef::Resolved(id) = &brick.definition else {
            continue;
        };
        *have.entry((id.clone(), bits(brick.position))).or_insert(0) += 1;
    }
    let mut missing = Vec::new();
    for (id, brick) in value["bricks"].as_object().expect("bricks") {
        let def = brick["definition"]["value"]
            .as_str()
            .unwrap_or("?")
            .to_string();
        let pos: [f32; 3] = serde_json::from_value(brick["position"].clone()).unwrap();
        let key = (def.clone(), bits(pos));
        match have.get_mut(&key) {
            Some(count) if *count > 0 => *count -= 1,
            _ => missing.push(format!("{id} {def} @ {pos:?}")),
        }
    }
    assert!(
        missing.is_empty(),
        "{track}: {} of {} bricks not placed:\n{}",
        missing.len(),
        value["bricks"].as_object().unwrap().len(),
        missing.join("\n")
    );
    for (owner, notice) in s.take_private_notices() {
        match notice {
            bri_sim::session::Notice::MessageBox { title, text } => {
                eprintln!("box to {owner}: {title}\n{text}");
            }
            bri_sim::session::Notice::Chat(text)
            | bri_sim::session::Notice::Center { text, .. }
            | bri_sim::session::Notice::Bottom { text, .. } => {
                eprintln!("notice to {owner}: {text}");
            }
            other => eprintln!("other notice to {owner}: {other:?}"),
        }
    }
}
// V21's Descent save declares 13815 bricks (its Linecount); the check above
// proves all of them stand where the save put them.
#[test]
fn descent_load_bricks() {
    track_places_every_brick("descent");
}
// Every track, in order: each session carries its own physics world, and the
// tracks' brick counts keep that memory worth respecting (one at a time).
#[test]
fn all_tracks_place_every_brick() {
    for track in TRACKS {
        eprintln!("== {track}");
        track_places_every_brick(track);
    }
}

// Where each file brick dies in the load pipeline: `mapping.brick` (colour
// and owner validation) or `on_grid` (the build grid). The full load drops
// overlaps after both, so this isolates the earlier stages.
#[test]
fn descent_load_pipeline_probe() {
    use bri_world::build::SavedBuild;
    let path = content_root()
        .join("addons/speedkart-pack/gamemode_speedkart/server/assets/tracks/descent.world.json");
    let world: World = serde_json::from_slice(&std::fs::read(path).unwrap()).expect("descent save");
    let build =
        SavedBuild::capture(&world, false, true).unwrap_or_else(|e| panic!("capture: {e:#}"));
    let target = World::new("probe".into(), "map/probe".into(), vec![[1.0; 4]]);
    let sim = Simulation::new(target, definitions(), Vec::new())
        .unwrap_or_else(|e| panic!("simulation: {e:#}"));
    let mapping = bri_world::build::LoadMapping::new(sim.state(), &build, 1, true, 2)
        .unwrap_or_else(|e| panic!("mapping: {e:#}"));
    for (id, brick) in world.bricks.iter() {
        if let Err(e) = mapping.brick(brick.clone()) {
            eprintln!("MAPPING FAIL {id}: {e:#}");
        }
    }
    for (id, brick) in world.bricks.iter() {
        let Ok(mapped) = mapping.brick(brick.clone()) else {
            continue;
        };
        if sim.on_grid(mapped).is_none() {
            eprintln!("GRID FAIL {id} @ {:?}", brick.position);
        }
    }
}

#[test]
fn speedkart_track_bots_audit() {
    // One track at a time, in order: each session carries its own physics
    // world, and the tracks' brick counts keep that memory worth respecting.
    audit("green-hills", 3, 1500, 2880);
    audit("harbor", 3, 600, 1440);
    audit("hydro-plant", 3, 600, 1440);
    audit("north-pole", 1, 600, 1440);
}

// Hydro Plant's sharks in detail: map every hole brick (by id and kind) to
// the peer that first stands over it, then measure how far each moves. V21's
// fountain and horizontal sharks launch off their own pad's onBotTouch
// SetVelocity row; a powered-off statue stays put.
#[test]
fn hydro_shark_detail() {
    let mut s = session_with_track("hydro-plant");
    let p = s
        .join("Racer".into(), Vec3::new(0.0, 5.0, 0.0), false)
        .unwrap();

    for _ in 0..6000 {
        idle(&mut s, p);
        if s.is_alive(p) {
            break;
        }
    }
    assert!(s.is_alive(p));

    // The hole bricks by id, kind and position.
    let state = s.simulation().state();
    let mut holes: Vec<(u64, String, [f32; 3])> = Vec::new();
    for (id, brick) in &state.bricks {
        if let bri_world::ContentRef::Resolved(kind) = &brick.definition
            && kind.contains("hole")
        {
            holes.push((*id, kind.clone(), brick.position));
        }
    }
    eprintln!("holes:");
    for (id, kind, pos) in &holes {
        eprintln!("  {id} {kind} @ {pos:?}");
    }

    // Sample every peer's feet over the window; each maps to its hole by the
    // first place it stood.
    let mut first: BTreeMap<u64, Vec3> = BTreeMap::new();
    let mut last: BTreeMap<u64, Vec3> = BTreeMap::new();
    for _ in 0..1800 {
        idle(&mut s, p);
        for (st, _) in s.motion_states() {
            let owner = st.owner;
            if owner == p || !s.is_alive(owner) {
                continue;
            }
            let feet = Vec3::from(st.feet);
            first.entry(owner).or_insert(feet);
            last.insert(owner, feet);
        }
    }
    for (owner, f) in &first {
        let mut best: Option<(u64, f32)> = None;
        for (id, _, pos) in &holes {
            let d = Vec3::from(*pos).distance(*f);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((*id, d));
            }
        }
        eprintln!(
            "peer {owner}: first @ {:?} last @ {:?} moved {:.2} <- hole {:?}",
            f,
            last[owner],
            last[owner].distance(*f),
            best
        );
    }
    // What colliders cover the point above hole 47 in the loaded physics
    // world? (Chunk colliders sit at their chunk's center, so test each one's
    // whole AABB against a small box around the pad.)
    use rapier3d::prelude::*;
    let probe = Aabb::new(
        Vector::from([245.0, -0.5, -288.0]),
        Vector::from([247.0, 1.0, -286.0]),
    );
    for (_, c) in s.simulation().physics.colliders.iter() {
        let aabb = c.shape().compute_aabb(c.position());
        if probe.intersects(&aabb) {
            eprintln!(
                "collider tag={} sensor={} covers hole 47 pad: aabb ({:.2}, {:.2}, {:.2})..({:.2}, {:.2}, {:.2})",
                c.user_data,
                c.is_sensor(),
                aabb.mins.x,
                aabb.mins.y,
                aabb.mins.z,
                aabb.maxs.x,
                aabb.maxs.y,
                aabb.maxs.z
            );
        }
    }

    // Does brick 49 (the little flat inside hole 47's footprint) survive the
    // load?
    let state = s.simulation().state();
    for (id, brick) in &state.bricks {
        if Vec3::from(brick.position).distance(Vec3::new(244.2, 0.1, -289.2)) < 0.5
            || Vec3::from(brick.position).distance(Vec3::new(246.0, 0.1, -287.0)) < 0.5
        {
            eprintln!(
                "loaded brick {id}: {:?} @ {:?} colliding={}",
                match &brick.definition {
                    bri_world::ContentRef::Resolved(k) => k.as_str(),
                    _ => "?",
                },
                brick.position,
                brick.colliding
            );
        }
    }
    for text in s.take_event_diagnostics() {
        if !text.contains("playSound") && !text.contains("beep_checkout_sound") {
            eprintln!("diag: {text}");
        }
    }
}

// V21's Hydro Plant fountain, end to end: each hole over 47/48 launches its
// shark straight up (the pad's onBotTouch SetVelocity row, native Z-up), the
// shark falls back, and whatever kills it is home again a second later on
// the engine's hole-bot clock (`spawnHoleBot`). Over a long window each
// column must see height in at least two separate stretches - one launch
// that never repeats is not the fountain.
#[test]
fn hydro_shark_fountain() {
    let mut s = session_with_track("hydro-plant");
    // A real hosted game resolves a bot trigger's Client slot through its
    // host; the fixture defaults to none, which swallows every bot input.
    s.set_lan_host(true);
    let p = s
        .join("Racer".into(), Vec3::new(0.0, 5.0, 0.0), false)
        .unwrap();
    for _ in 0..6000 {
        idle(&mut s, p);
        if s.is_alive(p) {
            break;
        }
    }
    assert!(s.is_alive(p));

    // The two fountain pads (hole bricks 47/48), by their engine positions.
    let homes: [(f32, f32); 2] = [(246.0, -287.0), (246.0, -295.0)];
    const BUCKET: u32 = 300; // two and a half seconds
    let mut high_buckets: [u32; 2] = [0, 0];
    let mut max_y: [f32; 2] = [-1e9, -1e9];
    for t in 0..3600 {
        idle(&mut s, p);
        if t % BUCKET == 0 && t > 0 {
            // The previous bucket closed: did it see the column up high?
            for i in 0..2 {
                if max_y[i] > 8.0 {
                    high_buckets[i] += 1;
                }
                max_y[i] = -1e9;
            }
        }
        for (st, _) in s.motion_states() {
            let owner = st.owner;
            if owner == p || !s.is_alive(owner) {
                continue;
            }
            let feet = Vec3::from(st.feet);
            for (i, &(hx, hz)) in homes.iter().enumerate() {
                if (feet.x - hx).abs() < 3.0 && (feet.z - hz).abs() < 3.0 {
                    max_y[i] = max_y[i].max(feet.y);
                }
            }
        }
    }
    for i in 0..2 {
        eprintln!(
            "column {}: high buckets {}/12, peak y {:.2}",
            i + 47,
            high_buckets[i],
            max_y[i].max(-1e9)
        );
    }
    assert!(
        high_buckets[0] >= 2,
        "hole 47's shark launched at most once (peak y before the last bucket: see output)"
    );
    assert!(
        high_buckets[1] >= 2,
        "hole 48's shark launched at most once"
    );

    for text in s.take_event_diagnostics() {
        if !text.contains("playSound") && !text.contains("beep_checkout_sound") {
            eprintln!("diag: {text}");
        }
    }
}

/// The pack can also end a round because its other entrants died. Such
/// a win would tell us nothing about whether a bot completed the course.
#[test]
#[ignore = "Requires BRI_SPEEDKART_CONTENT with the Red Raceway host preview"]
fn race_drivers() {
    const RULES: &str = "gamemode_speedkart-rules";
    let mut s = session_with_track("red-raceway");
    s.set_lan_host(true);
    let host = s
        .join("Marshal".into(), Vec3::new(0., 5., 0.), true)
        .unwrap();
    let mut grid = BTreeMap::new();
    let mut landed = BTreeMap::new();
    // Include the real countdown and the mode's five minute time limit.
    for _ in 0..41_000 {
        let now = idle(&mut s, host);
        if !now.is_multiple_of(12) {
            continue;
        }
        let state = &s.package_store().unwrap().namespace(RULES).unwrap().global;
        let race = state["race"].as_object().unwrap().values().next().unwrap();
        if race["phase"] == "waiting" {
            // Sample one intact grid, never a union of transient riders.
            grid.clear();
            for v in s.vehicle_infos() {
                if v.powered_off
                    && let Some(Some(driver)) = v.occupants.first()
                    && s.is_bot(*driver)
                    && s.package_value(RULES, *driver, "sk_driver") == Some(json!(true))
                {
                    grid.insert(*driver, v.id);
                }
            }
        } else if race["phase"] == "racing" {
            for v in s.vehicle_poses() {
                // The actual missing deck is Z 501..517.5, at Y 32.
                let [_, y, z] = v.position;
                let contact = v.wheel_contact.iter().any(|wheel| *wheel);
                if (501.0..517.5).contains(&z) && y > 32. && !contact {
                    landed.entry(v.id).or_insert(false);
                } else if z >= 517.5
                    && y >= 32.
                    && contact
                    && let Some(done) = landed.get_mut(&v.id)
                {
                    *done = true;
                }
            }
        } else if race["phase"] == "won" {
            assert_eq!(race["sk_result"], "finish", "{race}");
            let winner = race["winner_id"].as_u64().unwrap();
            assert_eq!(grid.len(), 3, "missing rival at the start");
            assert!(
                grid.values().all(|id| landed.get(id) == Some(&true)),
                "missed a landing: {landed:?}"
            );
            let car = grid[&winner];
            let road = state["sk_route_0"].as_array().unwrap();
            assert_eq!(
                s.package_value(RULES, winner, "sk_section"),
                Some(json!(road.len() + 1)),
                "winner skipped the road or never reached the pad"
            );
            assert_eq!(s.mounted(winner), Some((car, 0)));
            assert_eq!(
                s.package_value(RULES, winner, "sk_finish_tick"),
                Some(race["win_tick"].clone())
            );
            eprintln!(
                "{} won after {} ticks. Grid {grid:?}, landings {landed:?}",
                s.names()[&winner],
                race["win_tick"].as_u64().unwrap() - race["start_tick"].as_u64().unwrap()
            );
            // Rematch with fresh karts, then switch to a course without
            // a road declaration. No old racer may follow the host there.
            for _ in 0..5_000 {
                let t = idle(&mut s, host);
                if !t.is_multiple_of(30) {
                    continue;
                }
                let state = &s.package_store().unwrap().namespace(RULES).unwrap().global;
                let next = state["race"].as_object().unwrap().values().next().unwrap();
                if next["phase"] == "racing" {
                    for (&driver, &old) in &grid {
                        let (car, seat) = s.mounted(driver).expect("missing rematch driver");
                        assert_ne!(car, old);
                        assert_eq!(seat, 0);
                    }
                    s.command(
                        host,
                        1_000_000 + t,
                        bri_sim::session::Command::Chat("/nexttrack".into()),
                    )
                    .unwrap();
                    for _ in 0..1200 {
                        idle(&mut s, host);
                    }
                    let state = &s.package_store().unwrap().namespace(RULES).unwrap().global;
                    assert_eq!(state["track"], "sandstorm");
                    assert!(grid.keys().all(|driver| !s.is_bot(*driver)));
                    assert_eq!(s.names()[&host], "Marshal");
                    return;
                }
            }
            panic!("no rematch");
        }
    }
    panic!("no race finish: {:?}", s.package_diagnostics());
}
