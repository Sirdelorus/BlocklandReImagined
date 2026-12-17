//! A client predicting the vehicle it drives, against the host running the
//! same moves: a flying car in the air, pitched up and down by a scripted
//! mouse. The host's poses reach the client late and only every few ticks,
//! as on a real connection. The vehicles are the made-up ones of
//! [`bri_vehicles::testing`]: a flying wheeled car, skis and a horse, one of
//! each kind the client predicts, so it needs no game content.
use bri_sim::{
    definitions::Definitions,
    player::{MoveInput, PlayerState},
    prediction::{CollisionMirror, DriveSpawn, Predictor},
    session::{VehicleInfo, VehiclePose, driver_controls},
};
use bri_vehicles::*;
use glam::{Quat, Vec3};
use rapier3d::prelude::*;
use std::collections::{BTreeMap, VecDeque};

const CAR: &str = testing::FLYING_CAR;
const SKIS: &str = testing::SKIS;
const HORSE: &str = testing::HORSE;
/// A round trip of 100 ms.
const DELAY: u64 = 12;
/// A pose every third tick.
const POSE_EVERY: u64 = 3;
/// Inputs recorded to settle the cars before the run: sequence space runs
/// this far ahead of the host's pose ticks.
const SETTLED: u64 = 180;

fn pack() -> Pack {
    testing::pack()
}
fn ground() -> ColliderBuilder {
    ColliderBuilder::cuboid(2000., 0.5, 2000.).translation(Vector::new(0., -0.5, 0.))
}
fn occupant() -> Occupant {
    Occupant {
        id: OccupantId(20),
        owner: OwnerId(10),
        body: [1.25, 2.65],
    }
}
fn spawn() -> Spawn {
    Spawn {
        scale: 1.,
        id: VehicleId(1),
        owner: OwnerId(10),
        definition: CAR.into(),
        transform: Transform {
            position: [0., 120., 0.],
            ..Default::default()
        },
        spawn_id: None,
        respawn_ticks: None,
    }
}
/// The host: the car flying at 45 toward its nose, its driver seated.
fn host() -> (VehiclesWorld, PhysicsWorld) {
    let mut v = VehiclesWorld::new(pack()).unwrap();
    let mut w = bri_physics::new_world();
    w.insert(RigidBodyBuilder::fixed(), ground());
    v.spawn(&mut w, spawn()).unwrap();
    w.detect_collisions(&(), &());
    let seat = v.seat_position(&w, VehicleId(1), 0).unwrap();
    v.mount(&w, VehicleId(1), 0, occupant(), seat).unwrap();
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(0., 0., -45.), true);
    v.drain_intents();
    (v, w)
}
fn motion(v: &VehiclesWorld, w: &PhysicsWorld) -> Motion {
    let s = &v.snapshot(w).vehicles[0];
    Motion {
        passage_frame: Default::default(),
        // As the session sends it: a mount drawn between its ticks.
        transform: s.shown_transform(),
        velocity: s.velocity,
        angular_velocity: s.angular_velocity,
        mouse_steering: s.mouse_steering,
        steering: s.steering,
        steering_quiet: s.steering_quiet,
        wheel_suspension: s.wheel_suspension.clone(),
        wheel_rotation: s.wheel_rotation.clone(),
        wheel_contact: s.wheel_contact.clone(),
        wheel_tire: s.wheel_tire.clone(),
        actor: s.actor.clone(),
    }
}
/// Full throttle; the mouse pushes the nose one way, then the other, then
/// rests, as a player pulling up into a loop and correcting would.
fn input(tick: u64) -> MoveInput {
    let pitch = match tick {
        0..=40 => -0.012 * tick as f32,
        41..=90 => -0.48 + 0.02 * (tick - 40) as f32,
        _ => 0.52,
    };
    MoveInput {
        forward: 1.0,
        pitch,
        yaw: 0.004 * tick as f32,
        ..Default::default()
    }
}
fn nose(t: &Transform) -> f32 {
    (Quat::from_array(t.rotation) * Vec3::NEG_Z).y.asin()
}

#[test]
fn a_driven_vehicle_answers_its_own_mouse_at_once_and_agrees_with_the_host() {
    let (mut v, mut w) = host();
    let mirror = CollisionMirror::new(Definitions::default(), vec![ground()], vec![]);
    let rider = PlayerState {
        owner: 10,
        feet: v.seat_position(&w, VehicleId(1), 0).unwrap(),
        velocity: [0.0; 3],
        yaw: 0.0,
        pitch: 0.0,
        head_yaw: 0.0,
        grounded: false,
        crouched: false,
        jetting: false,
        jump: Default::default(),
        archetype: Default::default(),
        scale: 1.0,
        energy: 100.0,
        speed_scale: 1.0,
        walking: false,
        jump_locked: false,
        tick: Default::default(),
        tether: None,
        controller: None,
        pass_group: 0,
        posture: Default::default(),
    };
    let mut client = Predictor::new(mirror, rider, Default::default()).unwrap();
    client
        .drive(Some((
            pack(),
            DriveSpawn {
                spawn: spawn(),
                seat: 0,
                prefs: (false, false),
                powered_off: false,
            },
            motion(&v, &w),
        )))
        .unwrap();
    // What the host shows after each of the driver's inputs, and the poses
    // on their way to the client.
    let mut host_after = vec![motion(&v, &w).transform];
    let mut in_flight: VecDeque<(u64, u64, Motion)> = VecDeque::new();
    let mut last = input(0);
    let mut worst = 0.0_f32;
    for tick in 1..=150_u64 {
        let sequence = client.record(input(tick)).unwrap();
        assert_eq!(sequence, tick);
        // The host runs the same move this tick.
        let controls = driver_controls(
            &input(tick),
            (last.yaw, last.pitch),
            false,
            (false, false),
            false,
        );
        last = input(tick);
        v.set_controls(OwnerId(10), OccupantId(20), controls)
            .unwrap();
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
        v.drain_intents();
        host_after.push(motion(&v, &w).transform);
        if tick % POSE_EVERY == 0 {
            in_flight.push_back((tick + DELAY, tick, motion(&v, &w)));
        }
        while in_flight
            .front()
            .is_some_and(|(arrive, ..)| *arrive <= tick)
        {
            let (_, at, pose) = in_flight.pop_front().unwrap();
            client.drive_pose(at, at, &pose).unwrap();
        }
        let (_, _, predicted) = client.driven().unwrap();
        let host = &host_after[tick as usize];
        let apart = Vec3::from(predicted.position).distance(Vec3::from(host.position));
        let turned =
            Quat::from_array(predicted.rotation).angle_between(Quat::from_array(host.rotation));
        worst = worst.max(apart);
        assert!(
            apart < 0.05 && turned < 0.01,
            "tick {tick}: predicted {predicted:?} vs host {host:?}"
        );
    }
    // The mouse moved the nose while the host's poses were still a round
    // trip behind: the prediction answered on the tick of the input.
    let (_, _, now) = client.driven().unwrap();
    assert!(
        (nose(now) - nose(&host_after[150 - DELAY as usize])).abs() > 0.01,
        "the prediction should lead the delayed poses"
    );
    println!("worst prediction error {worst}");
}

fn rider_at(feet: [f32; 3]) -> PlayerState {
    PlayerState {
        owner: 10,
        feet,
        velocity: [0.0; 3],
        yaw: 0.0,
        pitch: 0.0,
        head_yaw: 0.0,
        grounded: false,
        crouched: false,
        jetting: false,
        jump: Default::default(),
        archetype: Default::default(),
        scale: 1.0,
        energy: 100.0,
        speed_scale: 1.0,
        walking: false,
        jump_locked: false,
        tick: Default::default(),
        tether: None,
        controller: None,
        pass_group: 0,
        posture: Default::default(),
    }
}
fn predict(definition: &str, motion: Motion) -> anyhow::Result<Predictor> {
    let mirror = CollisionMirror::new(Definitions::default(), vec![ground()], vec![]);
    let mut client = Predictor::new(
        mirror,
        rider_at(motion.transform.position),
        Default::default(),
    )?;
    client.drive(Some((
        pack(),
        DriveSpawn {
            spawn: Spawn {
                definition: definition.into(),
                ..spawn()
            },
            seat: 0,
            prefs: (false, false),
            powered_off: false,
        },
        motion,
    )))?;
    Ok(client)
}
fn at(position: [f32; 3], rotation: Quat) -> Motion {
    Motion {
        passage_frame: Default::default(),
        transform: Transform {
            position,
            rotation: rotation.to_array(),
        },
        velocity: [0.0; 3],
        angular_velocity: [0.0; 3],
        mouse_steering: [0.0; 2],
        steering: 0.0,
        steering_quiet: 0,
        wheel_suspension: vec![],
        wheel_rotation: vec![],
        wheel_contact: vec![],
        wheel_tire: vec![],
        actor: None,
    }
}

/// Maxwell's crash: skis crashing upside down. The host wrecks them; the
/// client's copy must not, and prediction must never stop the game.
#[test]
fn crashing_predicted_skis_never_fails() {
    let mut client = predict(
        SKIS,
        at([0., 6., 0.], Quat::from_rotation_z(std::f32::consts::PI)),
    )
    .unwrap();
    for tick in 1..=240 {
        client
            .record(MoveInput {
                forward: 1.0,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("tick {tick}: {e:#}"));
    }
    assert!(client.driving(), "the copy is not wrecked on the client");
}

/// A pose the copy cannot take (here, not finite) stops prediction instead
/// of failing: the game goes on showing the host's poses.
#[test]
fn a_bad_pose_stops_prediction_without_failing() {
    let mut client = predict(CAR, at([0., 50., 0.], Quat::IDENTITY)).unwrap();
    client.record(MoveInput::default()).unwrap();
    let mut bad = at([0., 50., 0.], Quat::IDENTITY);
    bad.velocity = [f32::NAN, 0.0, 0.0];
    assert!(client.drive_pose(10, 1, &bad).unwrap().is_none());
    assert!(!client.driving());
    assert!(client.driven().is_none());
    for _ in 0..10 {
        client.record(MoveInput::default()).unwrap();
    }
    // Stopping again is harmless.
    client.drive(None).unwrap();
    client.drive(None).unwrap();
}

/// A horse its rider controls is predicted like any vehicle a client
/// controls: the host's own motor on the client, one step per move, agreeing
/// with the host under a 100 ms round trip.
#[test]
fn a_ridden_horse_is_predicted_and_agrees_with_the_host() {
    let horse = HORSE;
    let mut v = VehiclesWorld::new(pack()).unwrap();
    let mut w = bri_physics::new_world();
    w.insert(RigidBodyBuilder::fixed(), ground());
    v.spawn(
        &mut w,
        Spawn {
            definition: horse.into(),
            transform: Transform {
                position: [0., 0.05, 0.],
                ..Default::default()
            },
            ..spawn()
        },
    )
    .unwrap();
    w.detect_collisions(&(), &());
    let seat = v.seat_position(&w, VehicleId(1), 0).unwrap();
    v.mount(&w, VehicleId(1), 0, occupant(), seat).unwrap();
    for _ in 0..30 {
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
    }
    v.drain_intents();
    let mut client = predict(horse, motion(&v, &w)).unwrap();
    let input = |tick: u64| MoveInput {
        forward: 1.0,
        yaw: 0.01 * tick as f32,
        jump: tick.is_multiple_of(90),
        ..Default::default()
    };
    let mut in_flight: VecDeque<(u64, u64, Motion)> = VecDeque::new();
    let mut worst = 0.0_f32;
    for tick in 1..=240_u64 {
        client.record(input(tick)).unwrap();
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            bri_sim::session::actor_controls(&input(tick), false, true),
        )
        .unwrap();
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
        v.drain_intents();
        // Both drawn between the motor's 32 ms ticks.
        let host = v.snapshot(&w).vehicles[0].shown_transform();
        if tick % POSE_EVERY == 0 {
            in_flight.push_back((tick + DELAY, tick, motion(&v, &w)));
        }
        while in_flight
            .front()
            .is_some_and(|(arrive, ..)| *arrive <= tick)
        {
            let (_, at, pose) = in_flight.pop_front().unwrap();
            client.drive_pose(at, at, &pose).unwrap();
        }
        let (_, _, predicted) = client.driven().expect("the horse is predicted");
        let apart = Vec3::from(predicted.position).distance(Vec3::from(host.position));
        worst = worst.max(apart);
        assert!(
            apart < 0.05,
            "tick {tick}: predicted {predicted:?} vs host {host:?}"
        );
    }
    let (_, _, end) = client.driven().unwrap();
    assert!(
        Vec3::from(end.position).length() > 5.0,
        "the horse ran: {end:?}"
    );
    println!("worst horse prediction error {worst}");
}

/// An unknown vehicle is refused cleanly and leaves nothing in the mirror.
#[test]
fn an_unknown_vehicle_is_refused_cleanly() {
    let mirror = CollisionMirror::new(Definitions::default(), vec![ground()], vec![]);
    let mut client = Predictor::new(mirror, rider_at([0., 1., 0.]), Default::default()).unwrap();
    let bodies = client.world().physics().bodies.len();
    let refused = client.drive(Some((
        pack(),
        DriveSpawn {
            spawn: Spawn {
                definition: "test:vehicle/nosuchvehicle".into(),
                ..spawn()
            },
            seat: 0,
            prefs: (false, false),
            powered_off: false,
        },
        at([0., 1., 0.], Quat::IDENTITY),
    )));
    assert!(refused.is_err());
    assert!(!client.driving());
    assert_eq!(client.world().physics().bodies.len(), bodies);
    client.record(MoveInput::default()).unwrap();
}

/// The Playground buggy (four-wheel drive, its weight forward of the
/// hull's origin as the Warthog's is) on the ground, weaving at full
/// throttle by the driver's look: the prediction keeps agreeing with the
/// host, so a nose-heavy Add-On vehicle does not rubber-band its driver.
#[test]
fn a_nose_heavy_buggy_weaving_on_the_ground_agrees_with_the_host() {
    const BUGGY: &str = "playground-buggy:vehicle/buggy";
    let buggy = || {
        Pack::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/playground/playground-buggy/assets/vehicles.json"),
        )
        .unwrap()
    };
    let at = Spawn {
        definition: BUGGY.into(),
        transform: Transform {
            position: [0., 1.5, 0.],
            ..Default::default()
        },
        ..spawn()
    };
    let mut v = VehiclesWorld::new(buggy()).unwrap();
    let mut w = bri_physics::new_world();
    w.insert(RigidBodyBuilder::fixed(), ground());
    v.spawn(&mut w, at.clone()).unwrap();
    w.detect_collisions(&(), &());
    for _ in 0..240 {
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
    }
    let seat = v.seat_position(&w, VehicleId(1), 0).unwrap();
    v.mount(&w, VehicleId(1), 0, occupant(), seat).unwrap();
    v.drain_intents();
    let mirror = CollisionMirror::new(Definitions::default(), vec![ground()], vec![]);
    let mut client = Predictor::new(mirror, rider_at(seat), Default::default()).unwrap();
    let start = motion(&v, &w);
    client
        .drive(Some((
            buggy(),
            DriveSpawn {
                spawn: Spawn {
                    transform: start.transform.clone(),
                    ..at
                },
                seat: 0,
                prefs: (true, true),
                powered_off: false,
            },
            start,
        )))
        .unwrap();
    let weave = |tick: u64| {
        let t = tick as f32 / 120.;
        MoveInput {
            forward: 1.0,
            head_yaw: (t * 0.9).sin() * 0.9,
            ..Default::default()
        }
    };
    let mut host_after = vec![motion(&v, &w).transform];
    let mut in_flight: VecDeque<(u64, u64, Motion)> = VecDeque::new();
    let mut last = weave(0);
    let mut worst = 0.0_f32;
    for tick in 1..=1200_u64 {
        assert_eq!(client.record(weave(tick)).unwrap(), tick);
        let controls = driver_controls(
            &weave(tick),
            (last.yaw, last.pitch),
            false,
            (true, true),
            false,
        );
        last = weave(tick);
        v.set_controls(OwnerId(10), OccupantId(20), controls)
            .unwrap();
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
        v.drain_intents();
        host_after.push(motion(&v, &w).transform);
        if tick % POSE_EVERY == 0 {
            in_flight.push_back((tick + DELAY, tick, motion(&v, &w)));
        }
        while in_flight
            .front()
            .is_some_and(|(arrive, ..)| *arrive <= tick)
        {
            let (_, at, pose) = in_flight.pop_front().unwrap();
            client.drive_pose(at, at, &pose).unwrap();
        }
        let (_, _, predicted) = client.driven().unwrap();
        let host = &host_after[tick as usize];
        let apart = Vec3::from(predicted.position).distance(Vec3::from(host.position));
        worst = worst.max(apart);
    }
    println!("worst prediction error {worst}");
    assert!(worst < 0.05, "{worst}");
}

/// The host's listing entry for a remote vehicle: what the replica holds
/// for the mirror to copy.
fn remote_info(id: u64, definition: &str, scale: f32) -> VehicleInfo {
    VehicleInfo {
        id,
        definition: definition.into(),
        color: None,
        occupants: vec![],
        destroyed: false,
        turret_broken: false,
        scale,
        lights: false,
        powered_off: false,
        stereo: None,
    }
}
/// A remote vehicle's replicated pose at `transform`, at rest.
fn remote_pose(id: u64, transform: &Transform) -> VehiclePose {
    VehiclePose {
        id,
        tick: 0,
        position: transform.position,
        rotation: transform.rotation,
        velocity: [0.; 3],
        steering: 0.,
        wheel_suspension: vec![],
        wheel_rotation: vec![],
        wheel_contact: vec![],
        wheel_tire: vec![],
        turret_aim: [0.; 2],
        jetting: false,
        driver_jump_held: false,
        driver_reversing: false,
        driver_braking: false,
        angular_velocity: [0.; 3],
        mouse_steering: [0.; 2],
        driver_input: 0,
        passage_frame: Default::default(),
        driver_steering: (false, false),
        steering_quiet: 0,
        actor: None,
    }
}
/// A car dropped at `position` and settled on the host's own world, at the
/// pose the host's replication would carry.
fn settled_car(position: [f32; 3]) -> Transform {
    let mut v = VehiclesWorld::new(pack()).unwrap();
    let mut w = bri_physics::new_world();
    w.insert(RigidBodyBuilder::fixed(), ground());
    v.spawn(
        &mut w,
        Spawn {
            transform: Transform {
                position,
                ..Default::default()
            },
            ..spawn()
        },
    )
    .unwrap();
    w.detect_collisions(&(), &());
    for _ in 0..180 {
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
        v.drain_intents();
    }
    v.snapshot(&w).vehicles[0].shown_transform()
}

/// "In network games sometimes karts can drive into each other": the host
/// collides every kart with every other, but the client's prediction world
/// mirrored only players, so the kart a client drives passed through the
/// karts around it. The mirror carries remote karts now.
#[test]
fn a_predicted_kart_stops_at_a_remote_kart_it_would_have_driven_through() {
    let parked = settled_car([0., 2., -12.]);
    let mut client = predict(CAR, at([0., 2., 0.], Quat::IDENTITY)).unwrap();
    // The driven car settles on its springs first, as a real one does.
    for _ in 0..180 {
        client.record(MoveInput::default()).unwrap();
    }
    let infos = BTreeMap::from([(2, remote_info(2, CAR, 1.))]);
    let poses = BTreeMap::from([(2, remote_pose(2, &parked))]);
    client.set_vehicles(&pack(), &infos, &poses).unwrap();
    let mut min_z = f32::MAX;
    for tick in 1..=240_u64 {
        client
            .record(MoveInput {
                forward: 1.0,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("tick {tick}: {e:#}"));
        let (_, _, predicted) = client.driven().unwrap();
        min_z = min_z.min(predicted.position[2]);
    }
    // The car drove to the parked kart's hull — two 4.8-long hulls touch
    // with their centres 4.8 apart — and stopped there: its centre got
    // close enough to have touched, then never came within 4.2 of the
    // parked centre, allowing solver penetration at speed.
    assert!(
        min_z < parked.position[2] + 5.5,
        "the car never reached the parked kart: min z {min_z}"
    );
    assert!(
        min_z > parked.position[2] + 4.2,
        "the car drove through the parked kart: min z {min_z}"
    );
}

/// The same drive with nothing mirrored: the kart crosses where the remote
/// kart's hull was. The control keeps the test above from passing by the
/// car simply failing to move.
#[test]
fn without_the_mirror_a_kart_drives_through_where_a_remote_kart_was() {
    let parked = settled_car([0., 2., -12.]);
    let mut client = predict(CAR, at([0., 2., 0.], Quat::IDENTITY)).unwrap();
    for _ in 0..180 {
        client.record(MoveInput::default()).unwrap();
    }
    client
        .set_vehicles(&pack(), &BTreeMap::new(), &BTreeMap::new())
        .unwrap();
    let mut min_z = f32::MAX;
    for _ in 0..240_u64 {
        client
            .record(MoveInput {
                forward: 1.0,
                ..Default::default()
            })
            .unwrap();
        let (_, _, predicted) = client.driven().unwrap();
        min_z = min_z.min(predicted.position[2]);
    }
    assert!(
        min_z < parked.position[2] - 5.,
        "the unmirrored kart should have driven through: min z {min_z}"
    );
}

/// Remote karts refresh the mirror only when they move: a kart held still
/// costs nothing frame after frame, a definition the pack does not have is
/// left out cleanly, the kart this client drives is never mirrored (its
/// simulated body is already there), and a kart the host stops listing
/// leaves no body behind.
#[test]
fn remote_karts_refresh_the_mirror_only_when_they_move() {
    let mut client = predict(CAR, at([0., 2., 0.], Quat::IDENTITY)).unwrap();
    let bodies = client.world().physics().bodies.len();
    let parked = Transform {
        position: [0., 1., -12.],
        ..Default::default()
    };
    let moved = Transform {
        position: [0., 1., -11.],
        ..Default::default()
    };
    // First sight: a body, and one refresh.
    client
        .set_vehicles(
            &pack(),
            &BTreeMap::from([(7, remote_info(7, CAR, 1.))]),
            &BTreeMap::from([(7, remote_pose(7, &parked))]),
        )
        .unwrap();
    assert_eq!(client.vehicles_refreshes(), 1);
    assert_eq!(client.world().physics().bodies.len(), bodies + 1);
    // The same pose again: nothing moved, nothing refreshed.
    client
        .set_vehicles(
            &pack(),
            &BTreeMap::from([(7, remote_info(7, CAR, 1.))]),
            &BTreeMap::from([(7, remote_pose(7, &parked))]),
        )
        .unwrap();
    assert_eq!(client.vehicles_refreshes(), 1);
    // A moved pose repositions the copy.
    client
        .set_vehicles(
            &pack(),
            &BTreeMap::from([(7, remote_info(7, CAR, 1.))]),
            &BTreeMap::from([(7, remote_pose(7, &moved))]),
        )
        .unwrap();
    assert_eq!(client.vehicles_refreshes(), 2);
    // A definition the pack does not have is left out, cleanly.
    client
        .set_vehicles(
            &pack(),
            &BTreeMap::from([
                (7, remote_info(7, CAR, 1.)),
                (8, remote_info(8, "test:vehicle/nosuchvehicle", 1.)),
            ]),
            &BTreeMap::from([(7, remote_pose(7, &moved)), (8, remote_pose(8, &moved))]),
        )
        .unwrap();
    assert_eq!(client.vehicles_refreshes(), 2);
    assert_eq!(client.world().physics().bodies.len(), bodies + 1);
    // The kart this client drives is never mirrored: its simulated body is.
    client
        .set_vehicles(
            &pack(),
            &BTreeMap::from([(7, remote_info(7, CAR, 1.)), (1, remote_info(1, CAR, 1.))]),
            &BTreeMap::from([(7, remote_pose(7, &moved)), (1, remote_pose(1, &parked))]),
        )
        .unwrap();
    assert_eq!(client.vehicles_refreshes(), 2);
    assert_eq!(client.world().physics().bodies.len(), bodies + 1);
    // The host stops listing the kart: its copy goes.
    client
        .set_vehicles(&pack(), &BTreeMap::new(), &BTreeMap::new())
        .unwrap();
    assert_eq!(client.vehicles_refreshes(), 3);
    assert_eq!(client.world().physics().bodies.len(), bodies);
}

/// Runs the host with the driven car ramming a remote kart, the client
/// predicting beside it with the remote kart's poses DELAY ticks late at
/// POSE_EVERY cadence, and returns the worst corrected prediction error
/// and the worst per-correction lurch (the pose's drawn difference, what
/// the renderer's warp has to absorb — what the player feels).
fn ram_push_outcome() -> (f32, f32) {
    let mut v = VehiclesWorld::new(pack()).unwrap();
    let mut w = bri_physics::new_world();
    w.insert(RigidBodyBuilder::fixed(), ground());
    v.spawn(
        &mut w,
        Spawn {
            id: VehicleId(1),
            transform: Transform {
                position: [0., 2., 0.],
                ..Default::default()
            },
            ..spawn()
        },
    )
    .unwrap();
    v.spawn(
        &mut w,
        Spawn {
            id: VehicleId(2),
            transform: Transform {
                position: [0., 2., -12.],
                ..Default::default()
            },
            ..spawn()
        },
    )
    .unwrap();
    w.detect_collisions(&(), &());
    let seat = v.seat_position(&w, VehicleId(1), 0).unwrap();
    v.mount(&w, VehicleId(1), 0, occupant(), seat).unwrap();
    for _ in 0..180 {
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
        v.drain_intents();
    }
    let mut client = predict(CAR, motion(&v, &w)).unwrap();
    for _ in 0..SETTLED {
        client.record(MoveInput::default()).unwrap();
    }
    let infos = BTreeMap::from([(2, remote_info(2, CAR, 1.))]);
    let mut delivered: BTreeMap<u64, VehiclePose> = BTreeMap::new();
    let mut in_flight: VecDeque<(u64, u64, VehiclePose, Motion)> = VecDeque::new();
    let mut last = MoveInput::default();
    let mut worst = 0.0_f32;
    let mut lurch = 0.0_f32;
    for tick in 1..=300_u64 {
        let input = MoveInput {
            forward: 1.0,
            ..Default::default()
        };
        client.record(input).unwrap();
        // The host runs the same move this tick.
        let controls =
            driver_controls(&input, (last.yaw, last.pitch), false, (false, false), false);
        last = input;
        v.set_controls(OwnerId(10), OccupantId(20), controls)
            .unwrap();
        v.pre_step(&mut w, &[]).unwrap();
        w.step();
        v.post_step(&mut w).unwrap();
        v.drain_intents();
        let driven = motion(&v, &w);
        let snapshot = v.snapshot(&w);
        let remote = snapshot.vehicles[1].shown_transform();
        if tick % POSE_EVERY == 0 {
            let mut pose = remote_pose(2, &remote);
            pose.tick = tick;
            pose.velocity = snapshot.vehicles[1].velocity;
            in_flight.push_back((tick + DELAY, tick, pose, driven.clone()));
        }
        while in_flight
            .front()
            .is_some_and(|(arrive, ..)| *arrive <= tick)
        {
            let (_, at, remote, driven) = in_flight.pop_front().unwrap();
            // The client settled with SETTLED recorded inputs before the
            // run, so sequence space runs SETTLED ahead of the pose ticks.
            let before = client.drive_pose(at, SETTLED + at, &driven).unwrap();
            if let Some(before) = before {
                let (_, _, after) = client.driven().unwrap();
                lurch = lurch.max(Vec3::from(before.position).distance(Vec3::from(after.position)));
            }
            delivered.insert(remote.id, remote);
            client.set_vehicles(&pack(), &infos, &delivered).unwrap();
        }
        let (_, _, predicted) = client.driven().unwrap();
        let apart = Vec3::from(predicted.position).distance(Vec3::from(driven.transform.position));
        worst = worst.max(apart);
    }
    (worst, lurch)
}

/// Ramming a remote kart at speed answers like the host, not like a wall:
/// the hit is shared (the rammer keeps the dynamic-vs-dynamic outcome, not
/// the stop-dead bounce), the mirrored surface carries the push the host's
/// kart is earning meanwhile (a still surface sticks the rammer to it), and
/// the poses a round trip late keep the worst divergence from the host and
/// the per-correction lurch — the warp the renderer absorbs — small. The
/// margins are the measured ones with room for float noise: a mirror that
/// bounces, sticks or snaps past them fails here.
#[test]
fn ramming_a_remote_kart_answers_like_the_host_not_a_wall() {
    let (worst, lurch) = ram_push_outcome();
    assert!(
        worst < 0.65,
        "the prediction diverged {worst} from the host while ramming"
    );
    assert!(
        lurch < 0.8,
        "a pose correction lurched the drawn kart {lurch}"
    );
}
