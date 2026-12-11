//! The climb seams (docs/modding/rules.md, "Ledges and climbing"):
//! `ledge_at` finds the wall a player faces and the ledge on its top,
//! `fits` says whether there is room above that ledge, `start_climb`
//! carries the body up it, and `start_hang` holds it to the ledge's edge
//! for the move keys to run. The rules hear `on_climb_end` when the climb
//! or hang is over.
use bri_package::packages::{PackageEntry, PackageSet, Side};
use bri_package_runtime::Catalog;
use bri_sim::{
    definitions::Definitions,
    session::{Command, ControlObject, PackageArg, PackageCommand, Session},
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
fn hang(p, seconds) {
    let l = ledge_at(p, #{ reach: 4.0, wall_reach: 3.5, drop: 0.6, up: 1.5, edge_half: 0.6 });
    if l == () {
        set("probe", "nolege");
        return;
    }
    start_hang(p, l, #{
        back_off: 0.4, land_in: 0.6, speed: 3.0, slide: 1.5, clear: 0.3,
        seconds: seconds, end: "stand",
        step_rise: 0.5, step_time: 0.2, step_rest: 0.1, step_time_down: 0.4
    });
    set("probe", "hanging");
}
fn cmd_hang(p) {
    hang(p, 5.0);
}
fn cmd_hang_short(p) {
    hang(p, 1.0);
}
fn cmd_hang_cam(p) {
    let l = ledge_at(p, #{ reach: 4.0, wall_reach: 3.5, drop: 0.6, up: 1.5, edge_half: 0.6 });
    if l == () {
        set("probe", "nolege");
        return;
    }
    start_hang(p, l, #{
        back_off: 0.4, land_in: 0.6, speed: 3.0, slide: 1.5, clear: 0.3,
        seconds: 5.0, end: "stand", camera: 5.0,
        step_rise: 0.5, step_time: 0.2, step_rest: 0.1, step_time_down: 0.4
    });
    set("probe", "hanging");
}
fn cmd_hang_phantom(p) {
    // An edge with no wall beneath it: out over the open floor, far from
    // the ledge — the lie a grab can tell, which the hang's wall check
    // must catch.
    start_hang(p, #{ x: 20.0, y: 0.5, z: 10.0, nx: 0.0, nz: -1.0 }, #{
        back_off: 0.4, land_in: 0.6, speed: 3.0, slide: 1.5, clear: 0.3,
        seconds: 5.0, end: "stand",
        step_rise: 0.5, step_time: 0.2, step_rest: 0.1, step_time_down: 0.4
    });
    set("probe", "hanging");
}
fn cmd_hang_away(p) {
    // A grab taken whatever the look: the ledge map the probe finds on
    // this world's wall — its face at z = 0, its top at 1.5 — hung from
    // while the body looks elsewhere. The turn the grab takes is the
    // body's own look, as v21 pinned it, not the wall's.
    start_hang(p, #{ x: 0.0, y: 1.5, z: 0.0, nx: 0.0, nz: 1.0 }, #{
        back_off: 0.4, land_in: 0.6, speed: 3.0, slide: 1.5, clear: 0.3,
        seconds: 5.0, end: "stand",
        step_rise: 0.5, step_time: 0.2, step_rest: 0.1, step_time_down: 0.4
    });
    set("probe", "hanging");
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
                { "name": "fitsat", "args": ["float", "float", "float"] },
                { "name": "hang", "args": [] },
                { "name": "hang_short", "args": [] },
                { "name": "hang_cam", "args": [] },
                { "name": "hang_phantom", "args": [] },
                { "name": "hang_away", "args": [] }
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
        Self::ledge(8.0, false)
    }
    /// A ledge two studs either side of the grab: for the edge stops.
    fn narrow() -> Self {
        Self::ledge(2.0, false)
    }
    /// The ledge as one brick wall instead of raw map collision: in a
    /// Blockland world most walls are bricks, and the seam must see them.
    fn brick_ledge() -> Self {
        Self::ledge(8.0, true)
    }
    /// A low block at the wall's foot, standing where a hang's pin lands:
    /// the body pinned `back_off` off the wall face ends up inside it, and
    /// the engine's own obstruction probe lets go. It stays below the
    /// walking and jumping corridor (the body never comes closer than half
    /// a unit to the wall before the pin), under the eye's view onto the
    /// ledge's top, and clear of the probes that find the face — so only
    /// the pinned box meets it.
    fn pillar_at_the_pin() -> Self {
        let pillar =
            ColliderBuilder::cuboid(0.3, 0.425, 0.225).translation(Vector::new(0.0, 0.425, 0.275));
        Self::ledge_with(8.0, false, vec![pillar])
    }
    fn ledge(half_x: f32, brick: bool) -> Self {
        Self::ledge_with(half_x, brick, vec![])
    }
    fn ledge_with(half_x: f32, brick: bool, extra: Vec<ColliderBuilder>) -> Self {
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
                ColliderBuilder::cuboid(half_x, 0.75, 8.0)
                    .translation(Vector::new(0.0, 0.75, -8.0)),
            );
        }
        colliders.extend(extra);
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
    /// One tick of the jump key.
    fn jump(&mut self) {
        self.input.jump = true;
        self.steps(1);
        self.input.jump = false;
    }
    /// Walk toward the wall for a moment, as one who grabs it does.
    fn toward_the_wall(&mut self) {
        self.input.forward = 1.0;
        self.steps(30);
        self.input.forward = 0.0;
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
    fn yaw(&self) -> f32 {
        self.s
            .motion_states()
            .into_iter()
            .find(|(state, _)| state.owner == self.p)
            .map(|(state, _)| state.yaw)
            .unwrap()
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

/// The hang: the body takes hold of the ledge's edge in the air, gravity
/// lets go, and W runs it up the wall — over the top it is set down on
/// the ledge and `on_climb_end` is heard.
#[test]
fn start_hang_holds_and_w_runs_it_over_the_top() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    // W up the wall: the ledge is a unit and a half up, the hang's speed
    // three a second, the seconds bound is five. Give it twice the room,
    // but stop the moment the body is over: a mantle leaves it standing
    // on the ledge, and W would walk it off the far side.
    g.input.forward = 1.0;
    for _ in 0..48 {
        g.steps(10);
        if !g.log().is_empty() {
            break;
        }
    }
    g.input.forward = 0.0;
    let feet = g.feet();
    assert!(feet.y > 1.2, "never got over: {feet:?}");
    assert!(feet.z < -0.2, "did not land on the ledge: {feet:?}");
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}

/// v21's climb is a step, not a slide (FluidUp): one press of W runs one
/// step's rise — however briefly the key is held, the step completes —
/// and a press inside the step runs nothing, the delay before it can
/// climb again, as v21's isFluidClimb froze the whole hang.
#[test]
fn a_hangs_w_runs_the_wall_in_steps_not_a_slide() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    let start = g.feet().y;
    // One press of W. The motor hears the wall in 32 ms torque ticks —
    // every fourth tick at 120 a second — so a press spans several ticks
    // to be heard at all. However briefly the key is then held, the step
    // runs to completion: its rise (0.5) over the run (0.2), quantised
    // to whole torque ticks — seven of them, each a step's rate of
    // 0.5/0.2 for 0.032, or 0.08 — and surging (HANG_HUP_RUSH) over the
    // last of them once within the edge's reach. One step, then: more
    // than its rise, less than a wholly surged step's.
    g.input.forward = 1.0;
    g.steps(5);
    g.input.forward = 0.0;
    // A press inside the step — its run or its rest — runs nothing: the
    // delay before it can climb again. It lands while the first step
    // still holds, well inside the step's ten torque ticks.
    g.steps(1);
    g.input.forward = 1.0;
    g.steps(4);
    g.input.forward = 0.0;
    // The step finishes on its own; wait it out — its run, its rest and
    // the breath, ten torque ticks of them, some forty of the seconds'
    // 120 ticks.
    g.steps(35);
    let one = g.feet().y;
    assert!(
        (start + 0.5..start + 0.95).contains(&one),
        "one step ran {} from {start}",
        one - start
    );
    // Past the step, the next press runs the next step. From where the
    // first left it the edge is within a step's reach, so this one
    // surges over the top and the body is set down on the ledge, as a
    // mantle sets one down.
    g.steps(5);
    g.input.forward = 1.0;
    g.steps(5);
    g.input.forward = 0.0;
    g.steps(40);
    let feet = g.feet();
    assert!(feet.y > 1.5, "never got over: {feet:?}");
    assert!(feet.z < -0.2, "did not land on the ledge: {feet:?}");
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}

/// A and D run the body along the edge, and the ledge's ends stop it:
/// a narrow ledge holds the shuffle, a wide one does not need to.
#[test]
fn the_ledge_s_ends_stop_a_shuffle_along_the_edge() {
    let mut g = Game::narrow();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    // D along the edge at the slide's 1.5 — half the hang's bound of 3,
    // v21 capping its side velocity below its climb speed — two seconds
    // of it run the body to the ledge's end two studs out, stopped
    // short of it.
    g.input.right = 1.0;
    g.steps(240);
    let feet = g.feet();
    assert!(feet.x > 0.8, "never shuffled along: {feet:?}");
    assert!(feet.x < 1.8, "went past the ledge's end: {feet:?}");
    // A brings it back along the edge, at the slide's rate.
    g.input.right = -1.0;
    g.steps(60);
    let back = g.feet();
    assert!(back.x < feet.x, "A did not bring it back: {back:?}");
    assert!(
        (feet.x - back.x) > 0.3,
        "A crawled back instead of sliding: {feet:?} {back:?}"
    );
}

/// The body turns to the look it grabbed with and holds it: v21 pinned
/// its transform's rotation at the grab (`setTransform(%pos SPC %rot)`),
/// so a hang taken looking behind — a backward jump's look at the ledge
/// it throws itself toward — hangs facing behind, not turned to the
/// wall, and the look circling the body does not turn it.
#[test]
fn the_hang_holds_the_grab_look_as_its_facing() {
    let mut g = Game::new();
    // Looking away from the wall the hang takes: the grab's turn is the
    // body's own look, whatever the ledge map says.
    let grab = 3.0;
    g.look(grab, -0.505);
    g.steps(60);
    // A jump held across the motor's torque ticks, so the press is heard
    // and the body is truly in the air when its hands take the ledge —
    // a grab from the ground lets go at once, as a body that comes to the
    // ground without climbing does.
    g.input.jump = true;
    g.steps(4);
    g.input.jump = false;
    g.cmd("hang_away", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    assert!(
        (g.yaw() - grab).abs() < 0.05,
        "the body turned away from the grab's look: {}",
        g.yaw()
    );
    // The look moves on — the climb camera circles the body — and the
    // body keeps the turn it grabbed with, still hanging.
    g.look(0.0, -0.505);
    g.steps(30);
    assert!(
        (g.yaw() - grab).abs() < 0.05,
        "the body turned with the look: {}",
        g.yaw()
    );
    // And the hang still runs: D slides it along the edge — the wall
    // face's right, whatever look the body holds — without letting go.
    let x0 = g.feet().x;
    g.input.right = 1.0;
    g.steps(60);
    g.input.right = 0.0;
    assert!(
        g.feet().x > x0 + 0.2,
        "the slide stopped: {:?}",
        g.feet()
    );
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
}

/// A jump pressed after the grab lets go: the body drops where it hangs,
/// never mantling, and `on_climb_end` is heard. A jump still held from
/// the throw does not (the grab above is made mid-jump).
#[test]
fn a_jump_pressed_after_the_grab_lets_go() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    // It hangs: gravity does not pull it.
    let hung = g.feet();
    g.steps(60);
    let still = g.feet();
    assert!(
        (still.y - hung.y).abs() < 0.05,
        "fell while hanging: {hung:?} {still:?}"
    );
    // A jump pressed now lets go.
    g.jump();
    g.steps(240);
    let feet = g.feet();
    assert!(feet.y < 0.5, "never came down: {feet:?}");
    assert!(feet.z > 0.0, "mantled instead of letting go: {feet:?}");
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}

/// A hang whose seconds run out lets go where it is.
#[test]
fn a_hangs_seconds_running_out_lets_go() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang_short", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    // Up the wall a little, then let the seconds (one) run out.
    g.input.forward = 1.0;
    g.steps(30);
    g.input.forward = 0.0;
    g.steps(240);
    let feet = g.feet();
    assert!(feet.y < 0.5, "hang lasted past its seconds: {feet:?}");
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}

/// A hang with no wall under its hands does not hold: an edge out over
/// the open floor is no ledge to hang from, and the body lets go at
/// once — `on_climb_end` heard within a few ticks, long before the
/// seconds could run out. W is held so the ground underfoot is not what
/// ends it: the wall check is.
#[test]
fn a_hang_with_no_wall_under_it_lets_go() {
    let mut g = Game::new();
    g.steps(30);
    g.input.forward = 1.0;
    g.cmd("hang_phantom", vec![]);
    g.steps(12);
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
    let feet = g.feet();
    assert!(feet.y < 0.5, "the body never let go: {feet:?}");
}

/// The pin keeps its stand-off off the wall face: a `back_off` tighter
/// than the body's own half-width plus a clear is widened to it, so the
/// pinned box never grinds the wall it hangs from — the jitter a tight
/// `back_off` gave in playtest.
#[test]
fn a_tight_back_off_is_widened_off_the_wall() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    // The rules ask for a back_off of 0.4; the body is 1.25 wide, so the
    // pin is widened to its half-width plus the clear (0.625 + 0.05).
    g.cmd("hang", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    let feet = g.feet();
    // The wall face is at z = 0 and the normal points out towards the
    // player (+z): the pin stands 0.675 off it, not the 0.4 asked for.
    assert!(
        (0.6..0.75).contains(&feet.z),
        "the pin did not keep its stand-off: {feet:?}"
    );
}

/// A pin that lands inside geometry is no hang: the body lets go where it
/// is, well before its seconds run out. The rules' own `fits` check at the
/// pin refuses the grab before it starts; this is the engine's backstop.
#[test]
fn a_pin_inside_geometry_lets_go() {
    let mut g = Game::pillar_at_the_pin();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang", vec![]);
    // The grab starts: the engine sets the hang without checking the pin.
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    // The first tick's obstruction probe finds the body's box inside the
    // block at the wall's foot, and the hang ends at once — `on_climb_end`
    // is heard within the command's own ticks, never over the top, and far
    // inside its five seconds.
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
    g.steps(10);
    let feet = g.feet();
    assert!(feet.y < 1.0, "mantled instead of letting go: {feet:?}");
}

/// Near the top, a forward press surges over the edge: the climb out of
/// the hang is the quick part of it, as v20's FluidHup top-out ran 10.5
/// against its 6.5 base. Within the reach of the edge the body rises
/// faster than the hang's base speed.
#[test]
fn a_forward_press_near_the_edge_surges_over_the_top() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    g.cmd("hang", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    g.input.forward = 1.0;
    // The base rate, well below the top-out reach (the ledge's edge is 1.5
    // up, the reach half a unit below it).
    let y0 = g.feet().y;
    assert!(y0 < 0.75, "grabbed too high to measure: {y0}");
    g.steps(6);
    let base = (g.feet().y - y0) / 6.0;
    // Climb to within the reach of the edge.
    let mut guard = 0;
    while g.feet().y < 0.9 && guard < 200 && g.log().is_empty() {
        g.steps(1);
        guard += 1;
    }
    assert!(
        g.feet().y >= 0.75,
        "never reached the reach: {:?}",
        g.feet()
    );
    // The surge rate, a few ticks inside the reach and still hanging.
    let y1 = g.feet().y;
    g.steps(4);
    let surge = (g.feet().y - y1) / 4.0;
    g.input.forward = 0.0;
    assert!(
        surge > base * 1.4,
        "the top-out did not surge: base {base}, surge {surge}"
    );
    assert!(g.log().is_empty(), "ended before measuring: {:?}", g.log());
}

/// The hang's climb camera: `start_hang`'s `camera` grants a fixed-distance
/// orbit around the body (v20 Player_Fluidity's `setOrbitMode` on the
/// grab), and the climb ending hands the body its control back.
#[test]
fn the_hangs_camera_orbits_the_body_and_comes_back() {
    let mut g = Game::new();
    g.look(0.0, -0.505);
    g.steps(60);
    g.toward_the_wall();
    g.jump();
    // On foot to start.
    assert_eq!(g.s.control(g.p), Some(ControlObject::Player));
    g.cmd("hang_cam", vec![]);
    assert_eq!(g.probe(), "hanging", "{:?}", g.probe());
    // The grab grants the climb camera at its fixed distance.
    assert_eq!(g.s.control(g.p), Some(ControlObject::Climb { distance: 5 }));
    // A jump lets go, and the body has its control back.
    g.jump();
    g.steps(30);
    assert_eq!(g.s.control(g.p), Some(ControlObject::Player));
    assert_eq!(g.log(), vec![g.p.to_string()], "{:?}", g.log());
}
