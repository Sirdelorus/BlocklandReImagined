//! The three climb seams (docs/modding/rules.md, "Ledges and climbing"):
//! `ledge_at` finds the wall a player faces and the ledge on its top,
//! `fits` says whether there is room above that ledge, and `start_climb`
//! carries the body up it. The rules hear `on_climb_end` when the climb is
//! over and the body stands on the ledge.
use bri_package::packages::{PackageEntry, PackageSet, Side};
use bri_package_runtime::Catalog;
use bri_sim::{
    definitions::Definitions,
    session::{Command, PackageArg, PackageCommand, Session},
    simulation::Simulation,
};
use bri_world::{OwnerId, World};
use glam::Vec3;
use rapier3d::prelude::*;
use serde_json::json;
use std::sync::Arc;

const RULES: &str = r#"
fn on_climb_end(player) {
    let log = get("log");
    log.push(`${player}`);
    set("log", log);
}
fn cmd_probe(p) {
    let l = ledge_at(p, #{ reach: 4.0, wall_reach: 3.5, drop: 0.6, up: 1.5, edge_half: 0.6 });
    if l == () {
        set("probe", "none");
        return;
    }
    set("probe", `${l.x} ${l.y} ${l.z} ${l.nx} ${l.nz} ${l.height} ${l.slope}`);
}
fn cmd_climb(p) {
    let l = ledge_at(p, #{ reach: 4.0, wall_reach: 3.5, drop: 0.6, up: 1.5, edge_half: 0.6 });
    if l == () {
        set("probe", "nolege");
        return;
    }
    // Room to stand on the ledge, a unit inside its edge: the rules' own
    // fits check before the climb.
    if !fits([0.4, 0.9, 0.4], l.x, l.y + 0.95, l.z - 1.0) {
        set("probe", "nofits");
        return;
    }
    start_climb(p, l, #{
        back_off: 0.4, land_in: 0.6, accel: 20.0, speed: 4.0,
        clear: 0.3, seconds: 3.0, end: "stand"
    });
    set("probe", "climbing");
}
fn cmd_fitsat(p, x, y, z) {
    set("fitsat", if fits([0.4, 0.9, 0.4], x, y, z) { "yes" } else { "no" });
}
"#;

fn catalog() -> Arc<Catalog> {
    let root = tempfile::Builder::new()
        .prefix("bri-climb-seams-")
        .tempdir()
        .unwrap();
    std::fs::create_dir_all(root.path().join("climb")).unwrap();
    let write = |file: &str, value: String| {
        std::fs::write(root.path().join("climb").join(file), value).unwrap()
    };
    write(
        "package.json",
        json!({
            "schema_version": 1, "id": "climb", "version": "1.0.0", "api": 1,
            "name": "climb", "license": "CC0-1.0", "capabilities": ["player"],
            "provides": [
                { "kind": "behaviour", "id": "climb:behaviour/main", "file": "behaviour.json" },
                { "kind": "script", "id": "climb:script/main", "file": "main.rhai" }
            ]
        })
        .to_string(),
    );
    write(
        "behaviour.json",
        json!({
            "schema_version": 1, "script": "main.rhai", "on_climb_end": true,
            "commands": [
                { "name": "probe", "args": [] },
                { "name": "climb", "args": [] },
                { "name": "fitsat", "args": ["float", "float", "float"] }
            ],
            "state": { "global": {
                "log": { "default": [], "visible": "everyone" },
                "probe": { "default": "", "visible": "everyone" },
                "fitsat": { "default": "", "visible": "everyone" }
            } }
        })
        .to_string(),
    );
    write("main.rhai", RULES.into());
    let set = PackageSet {
        schema_version: 1,
        packages: vec![PackageEntry {
            id: "climb".into(),
            version: "1.0.0".into(),
            side: Side::Server,
            dir: "climb".into(),
            role: None,
        }],
    };
    Arc::new(Catalog::load(root.path(), &set, true).unwrap_or_else(|e| panic!("{e:#?}")))
}

struct Game {
    s: Session,
    p: OwnerId,
    seq: u64,
    input: bri_sim::player::MoveInput,
}
impl Game {
    fn new() -> Self {
        Self::start(false)
    }
    /// The ledge as one brick wall instead of raw map collision: in a
    /// Blockland world most walls are bricks, and the seam must see them.
    fn brick_ledge() -> Self {
        Self::start(true)
    }
    fn start(brick: bool) -> Self {
        let mut definitions = Definitions::default();
        if brick {
            let mesh = bri_content::brick::Brick {
                schema_version: 1,
                id: "ledge_wall".into(),
                footprint_studs: [8, 8],
                height_plates: 10,
                attachment_rows: vec!["bb".into()],
                collision_boxes: vec![],
                needs_external_collision: false,
                coverage: None,
                quads: vec![],
            };
            let collision = bri_content::collision::CollisionBody {
                id: "ledge_wall".into(),
                parts: vec![bri_content::collision::Part::Box {
                    center: [0.0; 3],
                    size: [4.0, 2.0, 4.0],
                }],
            };
            let shape = bri_physics::content::collider(&collision)
                .unwrap()
                .build()
                .shared_shape()
                .clone();
            definitions.entries.insert(
                "ledge_wall".into(),
                bri_sim::definitions::Definition {
                    mesh,
                    collision,
                    shape,
                    indestructible: false,
                    terrain: false,
                    special: Default::default(),
                    reflection: None,
                    link: None,
                    glass: [0.0; 4],
                    bot: None,
                },
            );
        }
        let mut world = World::new("Ledges".into(), "ledges".into(), vec![[1.0; 4]]);
        let mut colliders = vec![
            // The floor, its top at y = 0.
            ColliderBuilder::cuboid(100.0, 0.5, 100.0).translation(Vector::new(0.0, -0.5, 0.0)),
        ];
        if brick {
            // One brick: its top at y = 2, its wall face at z = 0, rising to
            // the north (-z) of the player.
            let wall = bri_world::Brick::new(
                bri_world::ContentRef::Resolved("ledge_wall".into()),
                [0.0, 1.0, -2.0],
                0,
            );
            world.bricks.insert(1, wall);
            world.next_brick_id = 2;
        } else {
            // The ledge as map collision: its top at y = 1.5, its wall face
            // at z = 0, rising to the north (-z) of the player.
            colliders.push(
                ColliderBuilder::cuboid(8.0, 0.75, 8.0).translation(Vector::new(0.0, 0.75, -8.0)),
            );
        }
        let mut s = Session::new(Simulation::new(world, definitions, colliders).unwrap());
        s.install_packages(catalog(), None).unwrap();
        s.set_spawn_points(vec![Vec3::new(0.0, 0.05, 2.5)]).unwrap();
        let p = s
            .join("P".into(), Vec3::new(0.0, 0.05, 2.5), false)
            .unwrap();
        Self {
            s,
            p,
            seq: 0,
            input: bri_sim::player::MoveInput::default(),
        }
    }
    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.seq += 1;
            self.s.movement(self.p, self.seq, self.input).unwrap();
            self.s.step().unwrap();
        }
    }
    /// Face `yaw`/`pitch`, letting the body settle.
    fn look(&mut self, yaw: f32, pitch: f32) {
        self.input.yaw = yaw;
        self.input.pitch = pitch;
        self.steps(2);
    }
    fn cmd(&mut self, name: &str, args: Vec<PackageArg>) {
        self.seq += 1;
        self.s
            .command(
                self.p,
                self.seq,
                Command::Package(PackageCommand {
                    package: "climb".into(),
                    command: name.into(),
                    args,
                }),
            )
            .unwrap();
        self.steps(3);
    }
    fn global(&self, key: &str) -> serde_json::Value {
        self.s.package_state().packages["climb"].global[key].clone()
    }
    fn probe(&self) -> String {
        self.global("probe").as_str().unwrap().to_owned()
    }
    fn log(&self) -> Vec<String> {
        self.global("log")
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    }
    fn feet(&self) -> Vec3 {
        Vec3::from(
            self.s
                .motion_states()
                .into_iter()
                .find(|(state, _)| state.owner == self.p)
                .map(|(state, _)| state)
                .unwrap()
                .feet,
        )
    }
}

/// The view meets the wall's face: the ledge is the wall's top edge below
/// the hit, its normal out towards the player. Turned away, the same view
/// finds open field and no ledge.
#[test]
fn ledge_at_finds_the_wall_a_player_faces() {
    let mut g = Game::new();
    // From the eye towards the wall face at (0, 0.9, 0).
    g.look(0.0, -0.505);
    g.cmd("probe", vec![]);
    let at: Vec<f32> = g
        .probe()
        .split(' ')
        .map(|v| v.parse().expect("ledge fields"))
        .collect();
    assert_eq!(at.len(), 7, "{:?}", g.probe());
    let (x, y, z, nx, nz, height, slope) = (at[0], at[1], at[2], at[3], at[4], at[5], at[6]);
    assert!(x.abs() < 0.1, "{x}");
    assert!((y - 1.5).abs() < 0.05, "{y}"); // the ledge's top
    assert!(z.abs() < 0.1, "{z}"); // on the wall face
    assert!(nx.abs() < 0.01, "{nx}");
    assert!((nz - 1.0).abs() < 0.01, "{nz}"); // out towards the player
    assert!((1.2..1.7).contains(&height), "{height}"); // above the feet
    assert!(slope.abs() < 0.01, "{slope}"); // a level edge

    g.look(std::f32::consts::PI, 0.0);
    g.cmd("probe", vec![]);
    assert_eq!(g.probe(), "none", "{:?}", g.probe());
}

/// `fits` sees the room above a ledge and the solid under one.
#[test]
fn fits_sees_room_and_solid() {
    let mut g = Game::new();
    let arg = |v: f64| PackageArg::Float(v);
    // Open air over the floor, a hair above it.
    g.cmd("fitsat", vec![arg(0.0), arg(0.95), arg(5.0)]);
    assert_eq!(g.global("fitsat"), "yes");
    // Inside the ledge's solid.
    g.cmd("fitsat", vec![arg(0.0), arg(0.5), arg(-4.0)]);
    assert_eq!(g.global("fitsat"), "no");
}

/// The whole seam: the rules probe, check fits, start the climb, the body
/// comes to stand on the ledge, and `on_climb_end` is heard once.
#[test]
fn start_climb_carries_the_body_up_and_the_end_is_heard() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.cmd("climb", vec![]);
    assert_eq!(g.probe(), "climbing", "{:?}", g.probe());
    assert!(g.log().is_empty(), "{:?}", g.log());
    // The climb rises about a unit in well under a second; the seconds
    // bound is 3. Give it twice the room.
    g.steps(480);
    let feet = g.feet();
    assert!(feet.y > 1.2, "stood at {feet:?}");
    assert!(feet.z < -0.2, "landed on the ledge at {feet:?}");
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}

/// A brick wall counts as the map's wall: the seam sees the brick's face
/// and its top, and carries the body up it.
#[test]
fn brick_walls_count_as_walls() {
    let mut g = Game::brick_ledge();
    // From the eye towards the brick's wall face at (0, 1.0, 0).
    g.look(0.0, -0.473);
    g.cmd("probe", vec![]);
    let at: Vec<f32> = g
        .probe()
        .split(' ')
        .map(|v| v.parse().expect("ledge fields"))
        .collect();
    assert_eq!(at.len(), 7, "{:?}", g.probe());
    assert!((at[1] - 2.0).abs() < 0.05, "{:?}", g.probe()); // the brick's top
    assert!((at[4] - 1.0).abs() < 0.01, "{:?}", g.probe()); // towards the player
    assert!((1.7..2.2).contains(&at[5]), "{:?}", g.probe()); // above the feet

    g.cmd("climb", vec![]);
    assert_eq!(g.probe(), "climbing", "{:?}", g.probe());
    g.steps(480);
    let feet = g.feet();
    assert!(feet.y > 1.7, "stood at {feet:?}");
    assert!(feet.z < -0.2, "landed on the brick at {feet:?}");
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}
