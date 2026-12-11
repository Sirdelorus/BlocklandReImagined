//! A ledge's top is found by a ray looking down from above the wall's hit.
//! A ray that starts inside a solid meets no face but its own origin, and
//! the origin's height is no surface: the gas station's trace showed the
//! down-ray beginning inside the roof over the wall it faced, and handing
//! back a "ledge" at the player's own eye height that tracked them as they
//! moved. The probe must refuse those hits and find no ledge.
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
fn cmd_probe(p) {
    let l = ledge_at(p, #{ reach: 4.0, wall_reach: 3.5, drop: 0.6, up: 1.5, edge_half: 0.6 });
    if l == () {
        set("probe", "none");
        return;
    }
    set("probe", `${l.x} ${l.y} ${l.z} ${l.nx} ${l.nz} ${l.height} ${l.slope}`);
}
"#;

fn catalog() -> Arc<Catalog> {
    let root = tempfile::Builder::new()
        .prefix("bri-ledge-origin-")
        .tempdir()
        .unwrap();
    std::fs::create_dir_all(root.path().join("origin")).unwrap();
    let write = |file: &str, value: String| {
        std::fs::write(root.path().join("origin").join(file), value).unwrap()
    };
    write(
        "package.json",
        json!({
            "schema_version": 1, "id": "origin", "version": "1.0.0", "api": 1,
            "name": "origin", "license": "CC0-1.0", "capabilities": ["player"],
            "provides": [
                { "kind": "behaviour", "id": "origin:behaviour/main", "file": "behaviour.json" },
                { "kind": "script", "id": "origin:script/main", "file": "main.rhai" }
            ]
        })
        .to_string(),
    );
    write(
        "behaviour.json",
        json!({
            "schema_version": 1, "script": "main.rhai",
            "commands": [
                { "name": "probe", "args": [] }
            ],
            "state": { "global": {
                "probe": { "default": "", "visible": "everyone" }
            } }
        })
        .to_string(),
    );
    write("main.rhai", RULES.into());
    let set = PackageSet {
        schema_version: 1,
        packages: vec![PackageEntry {
            id: "origin".into(),
            version: "1.0.0".into(),
            side: Side::Server,
            dir: "origin".into(),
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
    /// A wall whose face at z = 0 rises to y = 3, south of a player at
    /// z = 2.5 whose eye meets the face at about y = 2.2. `overhead` adds a
    /// slab straddling the height the wall's top ray begins at — eye plus
    /// `up` — the way the gas station's roof and sign sat over the shelf
    /// the player faced.
    fn wall(overhead: bool) -> Self {
        let mut colliders = vec![
            // The floor, its top at y = 0.
            ColliderBuilder::cuboid(100.0, 0.5, 100.0).translation(Vector::new(0.0, -0.5, 0.0)),
            // The wall: its face at z = 0, its top at y = 3.
            ColliderBuilder::cuboid(8.0, 1.5, 8.0).translation(Vector::new(0.0, 1.5, -8.0)),
        ];
        if overhead {
            // The slab: y 3.4..4.0 over the face's south side, wide enough
            // for all three top rays (the centre and one each side).
            colliders.push(
                ColliderBuilder::cuboid(1.2, 0.3, 2.1).translation(Vector::new(0.0, 3.7, -1.9)),
            );
        }
        let mut s = Session::new(
            Simulation::new(
                World::new("Ledges".into(), "ledges".into(), vec![[1.0; 4]]),
                Definitions::default(),
                colliders,
            )
            .unwrap(),
        );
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
                    package: "origin".into(),
                    command: name.into(),
                    args,
                }),
            )
            .unwrap();
        self.steps(3);
    }
    fn probe(&self) -> String {
        self.s.package_state().packages["origin"].global["probe"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

/// The gas station's phantom: the view meets the face at eye height, and
/// the top ray begins inside the slab overhead. A ray starting inside a
/// solid meets its own origin — no face — so the probe says "none" rather
/// than hand back the origin's height as a ledge that tracks the player.
#[test]
fn a_down_ray_starting_inside_a_solid_finds_no_ledge() {
    let mut g = Game::wall(true);
    g.look(0.0, 0.0);
    g.cmd("probe", vec![]);
    assert_eq!(g.probe(), "none", "{:?}", g.probe());
}

/// The same wall under open sky: the top ray falls from above the face and
/// meets the wall's own top — the ledge the probe is for.
#[test]
fn the_same_wall_under_open_sky_still_finds_its_top() {
    let mut g = Game::wall(false);
    g.look(0.0, 0.0);
    g.cmd("probe", vec![]);
    let at: Vec<f32> = g
        .probe()
        .split(' ')
        .map(|v| v.parse().expect("ledge fields"))
        .collect();
    assert_eq!(at.len(), 7, "{:?}", g.probe());
    assert!((at[1] - 3.0).abs() < 0.05, "{:?}", g.probe()); // the wall's top
    assert!(at[2].abs() < 0.1, "{:?}", g.probe()); // on the wall face
    assert!((at[4] - 1.0).abs() < 0.01, "{:?}", g.probe()); // out towards the player
    assert!(at[6].abs() < 0.01, "{:?}", g.probe()); // a level edge
}
