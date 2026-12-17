//! The Ragdoll showcase Add-On's client code (`packages/showcase/ragdoll/content`):
//! built from its WebAssembly text, it turns a dead player's body into
//! jointed, shared local bodies and poses the body from them.
use bri_client_sandbox::{
    AddOn, AddOnCode, Budgets, FrameInput, Sandbox, TrustLevel, World,
    bodies::{BodySpec, BodyState, PhysicsCommand, Shape},
    world::Player,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "support/blockhead.rs"]
mod blockhead;
use blockhead::{blockhead, blockhead_hatted};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/showcase/ragdoll/content")
}

#[test]
fn the_ragdoll_module_is_built_from_its_source() {
    let built = wat::parse_file(dir().join("client/main.wat")).unwrap();
    let path = dir().join("client/main.wasm");
    if std::env::var_os("BRI_BLESS").is_some() {
        std::fs::write(&path, &built).unwrap();
    }
    assert_eq!(
        std::fs::read(&path).unwrap_or_default(),
        built,
        "ragdoll/client/main.wasm is stale; rerun with BRI_BLESS=1"
    );
}

fn start() -> AddOn {
    let code = AddOnCode::load(&dir()).unwrap().unwrap();
    assert_eq!(code.name, "Ragdoll");
    Sandbox::new()
        .unwrap()
        .start_in(&code, Budgets::untimed(), TrustLevel::Sandboxed, 2)
        .unwrap()
}

fn world(alive: bool, feet: [f32; 3]) -> Arc<World> {
    world_in(alive, feet, 100)
}

/// The player in the life that spawned at tick `life`.
fn world_in(alive: bool, feet: [f32; 3], life: u64) -> Arc<World> {
    Arc::new(World {
        local: 1,
        players: vec![Player {
            id: 7,
            alive,
            feet,
            velocity: [2.0, 0.0, 0.0],
            life,
            ..Default::default()
        }],
        skeletons: [(7, blockhead(feet))].into(),
        ..Default::default()
    })
}

fn frame(world: &Arc<World>, bodies: &Arc<BTreeMap<u32, BodyState>>) -> FrameInput {
    FrameInput {
        dt: 1.0 / 60.0,
        world: world.clone(),
        bodies: bodies.clone(),
        ..Default::default()
    }
}

#[test]
fn a_death_builds_a_jointed_shared_ragdoll_and_poses_the_body_from_it() {
    let mut addon = start();
    let none = Arc::default();
    // Alive: nothing.
    let out = addon.frame(frame(&world(true, [0.0; 3]), &none)).unwrap();
    assert!(out.physics.is_empty() && out.poses.is_empty());
    // Dies: nine bodies (every part on its own node, femchest sharing the
    // chest's) and eight joints hanging them from the torso.
    let dead = world(false, [0.0; 3]);
    let out = addon.frame(frame(&dead, &none)).unwrap().clone();
    let created: Vec<_> = out
        .physics
        .iter()
        .filter_map(|c| match c {
            PhysicsCommand::Create { body, spec } => Some((*body, *spec)),
            _ => None,
        })
        .collect();
    let joints = out
        .physics
        .iter()
        .filter(|c| matches!(c, PhysicsCommand::Joint { .. }))
        .count();
    assert_eq!((created.len(), joints), (9, 8), "{:#?}", out.physics);
    for (body, spec) in &created {
        assert_eq!(bri_client_sandbox::bodies::body_slot(*body), Some(2));
        assert!(spec.shared && spec.group == 1, "{spec:?}");
        assert!(
            spec.velocity[0] > -0.1 && spec.velocity[1] > 3.0,
            "moves as it died, with a pop"
        );
    }
    // The torso box sits round what is drawn on the torso, in its frame.
    let torso = created[0].1;
    assert_eq!(torso.position, [0.0, 1.3, 0.0]);
    assert!((torso.offset[1] - 0.5).abs() < 1e-5, "{torso:?}");
    // The head hangs from the torso at the neck, twisting up along it.
    let neck = out
        .physics
        .iter()
        .find_map(|c| match c {
            PhysicsCommand::Joint { a, b, spec } if *a == created[0].0 && *b == created[2].0 => {
                Some(*spec)
            }
            _ => None,
        })
        .expect("neck joint");
    assert_eq!(neck.anchor, [0.0, 2.3, 0.0]);
    assert!(neck.axis[1] > 0.99);
    // The game simulated them: the body is drawn where they lie.
    let bodies: Arc<BTreeMap<u32, BodyState>> = Arc::new(
        created
            .iter()
            .map(|(id, spec)| {
                (
                    *id,
                    BodyState {
                        position: [spec.position[0] + 1.0, spec.position[1], spec.position[2]],
                        rotation: spec.rotation,
                        velocity: [0.0; 3],
                        spin: [0.0; 3],
                        resting: false,
                        shared: true,
                        group: 1,
                        mass: 1.0,
                        radius: 0.5,
                    },
                )
            })
            .collect(),
    );
    let out = addon.frame(frame(&dead, &bodies)).unwrap().clone();
    assert!(
        out.physics
            .iter()
            .all(|c| !matches!(c, PhysicsCommand::Create { .. }))
    );
    assert_eq!(out.poses.len(), 1);
    let pose = &out.poses[0];
    assert_eq!((pose.player, pose.nodes.len()), (7, 9));
    assert!(
        pose.nodes
            .iter()
            .any(|(node, at, _)| *node == 3 && at[0] == 1.0)
    );
    // The ragdoll belongs to the life it died in, not to the alive flag:
    // the corpse read as alive for a frame keeps it.
    let out = addon
        .frame(frame(&world(true, [0.0; 3]), &bodies))
        .unwrap()
        .clone();
    assert!(
        out.physics
            .iter()
            .all(|c| !matches!(c, PhysicsCommand::Remove { .. }))
    );
    // A new body spawned (the owner id stays the same): the bodies go and
    // the body is the game's again.
    let out = addon
        .frame(frame(&world_in(true, [0.0; 3], 900), &bodies))
        .unwrap()
        .clone();
    let removed = out
        .physics
        .iter()
        .filter(|c| matches!(c, PhysicsCommand::Remove { .. }))
        .count();
    assert_eq!((removed, out.poses.len()), (9, 0));
}

#[test]
fn a_blast_on_the_corpse_throws_every_limb_but_landing_does_not() {
    let mut addon = start();
    let none = Arc::default();
    let mut corpse = World::clone(&world(false, [0.0; 3]));
    addon
        .frame(frame(&Arc::new(corpse.clone()), &none))
        .unwrap();
    corpse.players[0].velocity = [0.0, 0.0, 0.0];
    let landed = addon
        .frame(frame(&Arc::new(corpse.clone()), &none))
        .unwrap();
    assert!(
        landed
            .physics
            .iter()
            .all(|c| !matches!(c, PhysicsCommand::Push { .. }))
    );
    corpse.players[0].velocity = [0.0, 20.0, 12.0];
    let blasted = addon.frame(frame(&Arc::new(corpse), &none)).unwrap();
    let pushes: Vec<_> = blasted
        .physics
        .iter()
        .filter_map(|c| match c {
            PhysicsCommand::Push { velocity, .. } => Some(*velocity),
            _ => None,
        })
        .collect();
    assert_eq!(pushes, vec![[0.0, 20.0, 12.0]; 9]);
}

/// A hatted player: the world helper's world on the rig that wears one.
fn hatted(alive: bool, feet: [f32; 3], gib: bool, gibbing: bool) -> Arc<World> {
    Arc::new(World {
        local: 1,
        players: vec![Player {
            id: 7,
            alive,
            feet,
            velocity: [2.0, 0.0, 0.0],
            gib,
            gibbing,
            ..Default::default()
        }],
        skeletons: [(7, blockhead_hatted(feet))].into(),
        ..Default::default()
    })
}

/// The bodies the frame's commands made: handle, spec.
fn create_specs(commands: &[PhysicsCommand]) -> Vec<(u32, BodySpec)> {
    commands
        .iter()
        .filter_map(|c| match c {
            PhysicsCommand::Create { body, spec } => Some((*body, *spec)),
            _ => None,
        })
        .collect()
}

/// A killing blow on a hatted player: ten bodies — the nine parts and
/// the hat, which hangs by no joint and is thrown by every push.
#[test]
fn a_killing_blow_takes_the_hat_off_the_head_with_it() {
    let mut addon = start();
    let none = Arc::default();
    let out = addon
        .frame(frame(&hatted(false, [0.0; 3], true, true), &none))
        .unwrap()
        .clone();
    let made = create_specs(&out.physics);
    let joints = out
        .physics
        .iter()
        .filter(|c| matches!(c, PhysicsCommand::Joint { .. }))
        .count();
    assert_eq!((made.len(), joints), (10, 8), "{:#?}", out.physics);
    // The hat: where the hat is drawn, above the head, shared like the rest.
    let (hat, spec) = made
        .iter()
        .find(|(_, spec)| spec.position[1] > 3.0)
        .expect("the hat is a body");
    assert_eq!(bri_client_sandbox::bodies::body_slot(*hat), Some(2));
    assert!(spec.shared && spec.group == 1, "{spec:?}");
    let Shape::Box(half) = spec.shape else {
        panic!("the hat is a box: {spec:?}");
    };
    // 0.46 of the drawn box (0.9, 0.4, 0.9) about its middle.
    for (got, want) in half.iter().zip([0.414, 0.184, 0.414]) {
        assert!((got - want).abs() < 1e-3, "{half:?}");
    }
    assert!((spec.offset[1] - 0.1).abs() < 1e-5, "{spec:?}");
    assert!(spec.velocity[1] > 3.0, "born with the pop: {spec:?}");
    // No joint holds it, and the killing blow throws it with every limb.
    assert!(out.physics.iter().all(|c| !matches!(
        c,
        PhysicsCommand::Joint { a, b, .. } if *a == *hat || *b == *hat
    )));
    let pushes: Vec<_> = out
        .physics
        .iter()
        .filter_map(|c| match c {
            PhysicsCommand::Push { velocity, .. } => Some(*velocity),
            _ => None,
        })
        .collect();
    assert_eq!(pushes.len(), 10);
    assert!(pushes.iter().all(|p| p[1] > 14.0), "{pushes:?}");
    // The game simulated them: the hat's node is posed where its body lies.
    let bodies: Arc<BTreeMap<u32, BodyState>> = Arc::new(
        made.iter()
            .map(|(id, spec)| {
                (
                    *id,
                    BodyState {
                        position: [spec.position[0] + 1.0, spec.position[1], spec.position[2]],
                        rotation: spec.rotation,
                        velocity: [0.0; 3],
                        spin: [0.0; 3],
                        resting: false,
                        shared: true,
                        group: 1,
                        mass: 1.0,
                        radius: 0.5,
                    },
                )
            })
            .collect(),
    );
    let out = addon
        .frame(frame(&hatted(false, [0.0; 3], true, true), &bodies))
        .unwrap();
    let pose = &out.poses[0];
    assert_eq!((pose.player, pose.nodes.len()), (7, 10));
    assert!(
        pose.nodes
            .iter()
            .any(|(node, at, _)| *node == 11 && at[0] == 1.0)
    );
}

/// The host's gibbing toggle off (`Vitals::gibbing`, record flag 16):
/// the same killing blow leaves the body in one piece — the hat stays
/// on the head and no limb is pushed.
#[test]
fn gibbing_off_a_killing_blow_leaves_the_body_in_one_piece() {
    let mut addon = start();
    let none = Arc::default();
    let out = addon
        .frame(frame(&hatted(false, [0.0; 3], true, false), &none))
        .unwrap()
        .clone();
    let made = create_specs(&out.physics);
    let joints = out
        .physics
        .iter()
        .filter(|c| matches!(c, PhysicsCommand::Joint { .. }))
        .count();
    assert_eq!((made.len(), joints), (9, 8), "{:#?}", out.physics);
    assert!(
        made.iter().all(|(_, spec)| spec.position[1] < 3.0),
        "the hat stays on the head: {:#?}",
        out.physics
    );
    assert!(
        out.physics
            .iter()
            .all(|c| !matches!(c, PhysicsCommand::Push { .. })),
        "no limb is pushed: {:#?}",
        out.physics
    );
}

/// The host's gibbing toggle and a blast on a corpse born at blast
/// speed (seen alive at a stroll the frame before): on, the build
/// frame pushes the blast's whole speed onto every limb; off, the
/// ragdoll is born with the corpse's motion riding its pop and every
/// joint holds what the fall was born with.
#[test]
fn gibbing_gates_the_blast_the_build_frame_sees() {
    let none = Arc::default();
    let world = |alive: bool, gibbing: bool, velocity: [f32; 3]| -> Arc<World> {
        Arc::new(World {
            local: 1,
            players: vec![Player {
                id: 7,
                alive,
                feet: [0.0; 3],
                velocity,
                gibbing,
                ..Default::default()
            }],
            skeletons: [(7, blockhead([0.0; 3]))].into(),
            ..Default::default()
        })
    };
    for gibbing in [false, true] {
        let mut addon = start();
        addon
            .frame(frame(&world(true, gibbing, [2.0, 0.0, 0.0]), &none))
            .unwrap();
        let out = addon
            .frame(frame(&world(false, gibbing, [0.0, 20.0, 12.0]), &none))
            .unwrap();
        let pushes: Vec<_> = out
            .physics
            .iter()
            .filter_map(|c| match c {
                PhysicsCommand::Push { velocity, .. } => Some(*velocity),
                _ => None,
            })
            .collect();
        if gibbing {
            assert_eq!(
                pushes,
                vec![[0.0, 20.0, 12.0]; 9],
                "the blast's whole speed onto every limb"
            );
        } else {
            assert!(pushes.is_empty(), "the toggle holds the joints: {pushes:?}");
        }
    }
}

/// A plain death of a hatted player keeps the hat on the head: nine
/// bodies as always, and the hat's node is not posed — the game's
/// follow anchors keep it with the head.
#[test]
fn a_plain_death_keeps_the_hat_on_the_head() {
    let mut addon = start();
    let none = Arc::default();
    let out = addon
        .frame(frame(&hatted(false, [0.0; 3], false, true), &none))
        .unwrap()
        .clone();
    let made = create_specs(&out.physics);
    let joints = out
        .physics
        .iter()
        .filter(|c| matches!(c, PhysicsCommand::Joint { .. }))
        .count();
    assert_eq!((made.len(), joints), (9, 8), "{:#?}", out.physics);
    assert!(
        made.iter().all(|(_, spec)| spec.position[1] < 3.0),
        "the hat is no body: {:#?}",
        out.physics
    );
    let bodies: Arc<BTreeMap<u32, BodyState>> = Arc::new(
        made.iter()
            .map(|(id, spec)| {
                (
                    *id,
                    BodyState {
                        position: spec.position,
                        rotation: spec.rotation,
                        velocity: [0.0; 3],
                        spin: [0.0; 3],
                        resting: false,
                        shared: true,
                        group: 1,
                        mass: 1.0,
                        radius: 0.5,
                    },
                )
            })
            .collect(),
    );
    let out = addon
        .frame(frame(&hatted(false, [0.0; 3], false, true), &bodies))
        .unwrap();
    let pose = &out.poses[0];
    assert_eq!((pose.player, pose.nodes.len()), (7, 9));
    assert!(pose.nodes.iter().all(|(node, ..)| *node != 11));
}

/// The frame's bodies as the game simulated them: the root — the chest,
/// built first, what the others hang from — at `root_y`, moving
/// `velocity` and `resting` as told; the others where they were born,
/// at rest.
fn bodies_with_root(
    made: &[(u32, BodySpec)],
    root_y: f32,
    velocity: [f32; 3],
    resting: bool,
) -> Arc<BTreeMap<u32, BodyState>> {
    Arc::new(
        made.iter()
            .enumerate()
            .map(|(i, (id, spec))| {
                let root = i == 0;
                (
                    *id,
                    BodyState {
                        position: [
                            spec.position[0],
                            if root { root_y } else { spec.position[1] },
                            spec.position[2],
                        ],
                        rotation: spec.rotation,
                        velocity: if root { velocity } else { [0.0; 3] },
                        spin: [0.0; 3],
                        resting: if root { resting } else { true },
                        shared: true,
                        group: 1,
                        mass: 1.0,
                        radius: 0.5,
                    },
                )
            })
            .collect(),
    )
}

/// Far below its corpse but at rest on something lower — a pit, a
/// storey — the ragdoll stays: the death camera keeps following it,
/// however long it lies there.
#[test]
fn a_ragdoll_that_lands_far_below_its_corpse_stays_there() {
    let mut addon = start();
    let none = Arc::default();
    let dead = world(false, [0.0; 3]);
    let made = create_specs(&addon.frame(frame(&dead, &none)).unwrap().physics);
    assert_eq!(made.len(), 9);
    let landed = bodies_with_root(&made, -70.0, [0.0; 3], true);
    for _ in 0..120 {
        let out = addon.frame(frame(&dead, &landed)).unwrap();
        assert!(
            out.physics
                .iter()
                .all(|c| !matches!(c, PhysicsCommand::Remove { .. })),
            "landed somewhere real, not out of the world"
        );
        assert_eq!(out.poses.len(), 1, "still posed from its bodies");
    }
}

/// Sinking below its corpse for half a second and then landing: the
/// sink clock starts over, and the ragdoll stays.
#[test]
fn a_ragdoll_that_sinks_then_lands_stays() {
    let mut addon = start();
    let none = Arc::default();
    let dead = world(false, [0.0; 3]);
    let made = create_specs(&addon.frame(frame(&dead, &none)).unwrap().physics);
    assert_eq!(made.len(), 9);
    let sinking = bodies_with_root(&made, -70.0, [0.0, -20.0, 0.0], false);
    for _ in 0..30 {
        let out = addon.frame(frame(&dead, &sinking)).unwrap();
        assert!(
            out.physics
                .iter()
                .all(|c| !matches!(c, PhysicsCommand::Remove { .. })),
            "half a second of sinking is not out of the world"
        );
    }
    let landed = bodies_with_root(&made, -70.0, [0.0; 3], true);
    for _ in 0..90 {
        let out = addon.frame(frame(&dead, &landed)).unwrap();
        assert!(
            out.physics
                .iter()
                .all(|c| !matches!(c, PhysicsCommand::Remove { .. })),
            "it landed somewhere real: the clock starts over"
        );
        assert_eq!(out.poses.len(), 1);
    }
}

/// Sinking out of the world for good: a steady second far below its
/// corpse gives the ragdoll up — but not in a frame or two, and not
/// before it has really sunk. Given up, the game animates the corpse.
#[test]
fn a_ragdoll_that_keeps_sinking_gives_up() {
    let mut addon = start();
    let none = Arc::default();
    let dead = world(false, [0.0; 3]);
    let made = create_specs(&addon.frame(frame(&dead, &none)).unwrap().physics);
    assert_eq!(made.len(), 9);
    let sinking = bodies_with_root(&made, -70.0, [0.0, -20.0, 0.0], false);
    let mut sunk = 0;
    let mut removed = 0;
    while sunk < 70 && removed == 0 {
        let out = addon.frame(frame(&dead, &sinking)).unwrap();
        sunk += 1;
        removed = out
            .physics
            .iter()
            .filter(|c| matches!(c, PhysicsCommand::Remove { .. }))
            .count();
    }
    assert_eq!(removed, 9, "every body goes");
    assert!(
        (58..=65).contains(&sunk),
        "a steady second of sinking at 60 Hz, got {sunk}"
    );
    // Given up: the slot poses nothing more — the corpse is the game's.
    let out = addon.frame(frame(&dead, &sinking)).unwrap();
    assert!(out.physics.is_empty() && out.poses.is_empty());
}
