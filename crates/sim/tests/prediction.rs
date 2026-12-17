//! Client prediction against the real server session input queue, with
//! delayed and lossy delivery in both directions.
use bri_sim::{
    definitions::Definitions,
    player::MoveInput,
    prediction::{CollisionMirror, INPUT_HISTORY, Predictor},
    session::Session,
    simulation::Simulation,
};
use bri_world::World;
use glam::Vec3;
use rapier3d::prelude::*;
use std::collections::VecDeque;

fn map() -> Vec<ColliderBuilder> {
    vec![
        ColliderBuilder::cuboid(100.0, 0.5, 100.0).translation(Vector::new(0.0, -0.5, 0.0)),
        // A wall and a step so collision response is part of the replay.
        ColliderBuilder::cuboid(0.5, 4.0, 6.0).translation(Vector::new(4.0, 4.0, -10.0)),
        ColliderBuilder::cuboid(3.0, 0.2, 2.0).translation(Vector::new(0.0, 0.2, -6.0)),
    ]
}
fn server() -> Session {
    Session::new(
        Simulation::new(
            World::new("Prediction".into(), "test".into(), vec![[1.0; 4]]),
            Definitions::default(),
            map(),
        )
        .unwrap(),
    )
}
fn input(tick: u64) -> MoveInput {
    MoveInput {
        forward: if tick < 200 { 1.0 } else { 0.0 },
        right: if (100..160).contains(&tick) { 1.0 } else { 0.0 },
        yaw: (tick as f32 * 0.004).sin() * 0.8,
        jump: (30..70).contains(&tick),
        jet: (220..320).contains(&tick),
        crouch: (280..330).contains(&tick),
        ..Default::default()
    }
}

#[test]
fn prediction_matches_server_under_delay_loss_and_redundancy() {
    let mut session = server();
    let owner = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let (initial, _) = session.motion_states().remove(0);
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, initial, Default::default()).unwrap();
    let mut to_server: VecDeque<(u64, u64, Vec<MoveInput>)> = VecDeque::new();
    let mut to_client = VecDeque::new();
    let mut worst = 0.0_f32;
    let mut acknowledged = false;
    for tick in 1..=600_u64 {
        // Like the real client, keep sending (idle) inputs every tick.
        if tick <= 581 {
            prediction.step(input(tick)).unwrap();
            // Deterministic 20% datagram loss; redundancy repeats six inputs.
            if !tick.is_multiple_of(5) {
                let recent: Vec<_> = prediction.recent(6).map(|(_, i)| *i).collect();
                to_server.push_back((tick + 6, prediction.sequence(), recent));
            }
        }
        while to_server.front().is_some_and(|(due, _, _)| *due <= tick) {
            let (_, newest, inputs) = to_server.pop_front().unwrap();
            let first = newest + 1 - inputs.len() as u64;
            for (i, input) in inputs.into_iter().enumerate() {
                session.movement(owner, first + i as u64, input).unwrap();
            }
        }
        session.step().unwrap();
        if tick.is_multiple_of(3) && !tick.is_multiple_of(7) {
            let (state, ack) = session.motion_states().remove(0);
            to_client.push_back((tick + 6, tick, ack, state));
        }
        while to_client.front().is_some_and(|(due, _, _, _)| *due <= tick) {
            let (_, server_tick, ack, state) = to_client.pop_front().unwrap();
            let first = !acknowledged;
            if let Some(offset) = prediction
                .reconcile(server_tick, ack, state, Default::default())
                .unwrap()
            {
                // Before any input arrives the server idles the player (it may
                // fall); the first acknowledgement absorbs that difference.
                if !first {
                    worst = worst.max(offset.length());
                }
                acknowledged |= ack > 0;
            }
        }
    }
    // Same motor, same collision, same input sequence: no visible corrections.
    assert!(worst < 1e-3, "prediction diverged by {worst}");
    let (state, ack) = session.motion_states().remove(0);
    assert_eq!(ack, 581);
    prediction
        .reconcile(601, ack, state.clone(), Default::default())
        .unwrap();
    assert_eq!(prediction.state(), &state);
    assert_eq!(prediction.pending_len(), 0);
    // The run exercised jumping, jetting and the raised step.
    assert!(Vec3::from(state.feet).distance(Vec3::ZERO) > 5.0);
}

#[test]
fn prediction_bumps_into_other_players_like_the_host() {
    let mut session = server();
    let a = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let b = session
        .join("b".into(), Vec3::new(0.0, 0.05, -3.0), false)
        .unwrap();
    let state = |session: &Session, owner| {
        session
            .motion_states()
            .into_iter()
            .find(|(s, _)| s.owner == owner)
            .unwrap()
            .0
    };
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, state(&session, a), Default::default()).unwrap();
    // Walk straight at the other player, in lockstep with the host.
    let walk = MoveInput {
        forward: 1.0,
        ..Default::default()
    };
    let mut worst = 0.0_f32;
    for tick in 1..=240_u64 {
        prediction.set_others([&state(&session, b)]).unwrap();
        let (sequence, _) = prediction.step(walk).unwrap();
        session.movement(a, sequence, walk).unwrap();
        session.movement(b, tick, MoveInput::default()).unwrap();
        session.step().unwrap();
        let host = Vec3::from(state(&session, a).feet);
        worst = worst.max(host.distance(Vec3::from(prediction.state().feet)));
    }
    // The host stopped the walker at the other body; so did the prediction.
    assert!(Vec3::from(state(&session, a).feet).z > -3.0);
    assert!(worst < 0.05, "prediction walked {worst} past the host");
}

#[test]
fn prediction_stops_colliding_with_a_player_as_soon_as_the_host_kills_them() {
    use bri_sim::session::Command;
    let mut session = server();
    let a = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let b = session
        .join("b".into(), Vec3::new(0.0, 0.05, -3.0), false)
        .unwrap();
    let state = |s: &Session, owner| {
        s.motion_states()
            .into_iter()
            .find(|(p, _)| p.owner == owner)
            .unwrap()
            .0
    };
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, state(&session, a), Default::default()).unwrap();
    let walk = MoveInput {
        forward: 1.0,
        ..Default::default()
    };
    let mut worst = 0.0_f32;
    for tick in 1..=240_u64 {
        if tick == 100 {
            assert!(
                state(&session, a).feet[2] > -3.0,
                "living player blocked the walker"
            );
            session.command(b, 1, Command::Suicide).unwrap();
            assert!(!session.is_alive(b));
        }
        if session.is_alive(b) {
            prediction.set_others([&state(&session, b)]).unwrap();
        } else {
            prediction.set_others([]).unwrap();
        }
        let (sequence, _) = prediction.step(walk).unwrap();
        session.movement(a, sequence, walk).unwrap();
        session.step().unwrap();
        worst = worst
            .max(Vec3::from(state(&session, a).feet).distance(Vec3::from(prediction.state().feet)));
    }
    let host = state(&session, a);
    assert!(
        host.feet[2] < -4.5,
        "host must walk past the corpse: {:?}",
        host.feet
    );
    assert!(worst < 0.05, "prediction disagreed with host by {worst}");
}

#[test]
fn server_input_queue_ignores_duplicates_and_bounds_rate() {
    let mut session = server();
    let owner = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    for sequence in 1..=10 {
        session.movement(owner, sequence, input(sequence)).unwrap();
        // Redundant resend of the same input is ignored, not an error.
        session.movement(owner, sequence, input(sequence)).unwrap();
    }
    session.step().unwrap();
    // Backlog above the target drains three inputs per tick.
    assert_eq!(session.motion_states()[0].1, 3);
    // The token bucket rejects sustained floods.
    let mut rejected = false;
    for sequence in 11..200 {
        rejected |= session
            .movement(owner, sequence, MoveInput::default())
            .is_err();
    }
    assert!(rejected);
    assert_eq!(
        session.motion_states()[0].1,
        3,
        "drops do not acknowledge ahead of queued controls"
    );
    session.step().unwrap();
    // Malformed input must not poison the valid sequence high-water mark.
    assert!(
        session
            .movement(
                owner,
                4000,
                MoveInput {
                    yaw: f32::NAN,
                    ..Default::default()
                }
            )
            .is_err()
    );
    session.movement(owner, 200, MoveInput::default()).unwrap();
}

#[test]
fn an_excess_burst_does_not_make_redundancy_starve_fresh_inputs() {
    let mut session = server();
    let owner = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let walk = MoveInput {
        forward: 1.0,
        ..Default::default()
    };
    // A stalled link releases more distinct inputs than the admission burst.
    // Refusing excess work is intentional; retrying those refused old controls
    // forever must not consume the allowance ahead of current controls.
    let mut sequence = 80;
    let mut burst_refused = 0;
    for seq in 1..=sequence {
        burst_refused += usize::from(session.movement(owner, seq, walk).is_err());
    }
    assert!(burst_refused > 0, "the flood allowance still applies");
    let mut late_refused = 0;
    let mut worst_late_trail = 0;
    for tick in 1..=600 {
        sequence += 1;
        // The ordinary transport repeats twelve controls, in order, every
        // other tick. Both clocks now advance at exactly the same rate.
        if tick % 2 == 0 {
            for seq in sequence - 11..=sequence {
                let refused = session.movement(owner, seq, walk).is_err();
                if tick > 120 {
                    late_refused += usize::from(refused);
                }
            }
        }
        session.step().unwrap();
        if tick > 120 {
            let acknowledged = session.motion_states()[0].1;
            worst_late_trail = worst_late_trail.max(sequence - acknowledged);
        }
    }
    assert_eq!(late_refused, 0, "old retries keep starving fresh input");
    assert!(
        worst_late_trail <= 2,
        "persistent input trail: {worst_late_trail}"
    );
}

/// A host stall (its clock skips the ticks it could not run) while a
/// client kept making a move a tick, as a hosting player's own client
/// does. Returns the moves the host refused over the last five seconds and
/// how many moves the host's acknowledgement trailed by at the end.
fn after_a_host_stall() -> (u32, u64) {
    let mut session = server();
    let owner = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let (initial, _) = session.motion_states().remove(0);
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, initial, Default::default()).unwrap();
    let mut refused = 0;
    let mut stalled = 0;
    for tick in 1..=120 * 15_u64 {
        prediction
            .step(MoveInput {
                forward: 1.0,
                yaw: tick as f32 * 0.01 % 6.0 - 3.0,
                jet: tick % 240 < 100,
                ..Default::default()
            })
            .unwrap();
        // A datagram about every 14 ms with the usual twelve recent moves.
        if tick % 12 == 5 || tick % 2 == 0 && tick % 12 != 6 {
            let recent: Vec<_> = prediction.recent(12).map(|(_, i)| *i).collect();
            let first = prediction.sequence() + 1 - recent.len() as u64;
            for (i, input) in recent.into_iter().enumerate() {
                let late = tick > 120 * 10;
                if session.movement(owner, first + i as u64, input).is_err() && late {
                    refused += 1;
                }
            }
        }
        // Half a second at the third second the host runs nothing, then
        // catches up as the tick clock does: eight ticks, the rest skipped.
        if (360..420).contains(&tick) {
            stalled += 1;
            continue;
        }
        let catch_up = std::mem::take(&mut stalled);
        for _ in 0..1 + catch_up.min(8) {
            session.step().unwrap();
        }
        if catch_up > 8 {
            session.skipped_ticks(catch_up - 8);
        }
    }
    let (_, ack) = session.motion_states().remove(0);
    (refused, prediction.sequence() - ack)
}

#[test]
fn a_host_stall_does_not_leave_a_players_moves_refused() {
    let (refused, trail) = after_a_host_stall();
    assert_eq!(refused, 0);
    assert!(
        trail < 12,
        "acknowledgement fell outside the transport's redundancy: {trail}"
    );
}

#[test]
fn skipped_host_ticks_preserve_credit_without_running_the_motor() {
    let run = |credit| {
        let mut session = server();
        let owner = session
            .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
            .unwrap();
        for sequence in 1..=40 {
            session
                .movement(owner, sequence, MoveInput::default())
                .unwrap();
        }
        // Sixteen real ticks passed which the host did not simulate. Their
        // credit must admit those controls without allowing extra motor steps.
        if credit {
            session.skipped_ticks(16);
        }
        let refused = (41..=56)
            .filter(|sequence| {
                session
                    .movement(owner, *sequence, MoveInput::default())
                    .is_err()
            })
            .count();
        assert_eq!(
            session.motion_states()[0].1,
            0,
            "credit is not simulated movement"
        );
        refused
    };
    assert!(
        run(false) > 0,
        "uncredited time still meets the flood bound"
    );
    assert_eq!(
        run(true),
        0,
        "real skipped time retains its admission credit"
    );
}

#[test]
fn stale_and_forged_corrections_are_rejected_and_history_is_bounded() {
    let session = {
        let mut s = server();
        s.join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
            .unwrap();
        s
    };
    let (initial, _) = session.motion_states().remove(0);
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, initial.clone(), Default::default()).unwrap();
    for _ in 0..INPUT_HISTORY + 20 {
        prediction.step(MoveInput::default()).unwrap();
    }
    assert_eq!(prediction.pending_len(), INPUT_HISTORY);
    let mut forged = initial.clone();
    forged.owner += 1;
    assert!(
        prediction
            .reconcile(10, 1, forged, Default::default())
            .is_err()
    );
    assert!(
        prediction
            .reconcile(
                10,
                prediction.sequence() + 1,
                initial.clone(),
                Default::default()
            )
            .is_err()
    );
    assert!(
        prediction
            .reconcile(10, 5, initial.clone(), Default::default())
            .unwrap()
            .is_some()
    );
    // Older server ticks never rewind an applied correction.
    assert!(
        prediction
            .reconcile(9, 6, initial, Default::default())
            .unwrap()
            .is_none()
    );
}

/// A correction that moves the body no further than float noise keeps the
/// local motion, but takes everything else the host decided: a rope the
/// host tied to a player standing still reaches their own prediction (the
/// Grapple Rope's, which the client once dropped until they moved).
#[test]
fn a_correction_within_noise_still_takes_the_hosts_rope() {
    let session = {
        let mut s = server();
        s.join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
            .unwrap();
        s
    };
    let (initial, _) = session.motion_states().remove(0);
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, initial.clone(), Default::default()).unwrap();
    let mut roped = initial.clone();
    roped.tether = Some(bri_sim::player::Tether {
        anchor: [0.0, 8.0, -4.0],
        length: 9.0,
        target: 9.0,
        reel: 0.0,
        swing: 0.0,
        drift: [0.0; 3],
        keys: None,
        winding: 0,
        straight: false,
    });
    assert_eq!(
        prediction
            .reconcile(1, 0, roped.clone(), Default::default())
            .unwrap(),
        Some(Vec3::ZERO),
        "no visible correction"
    );
    assert_eq!(prediction.state().tether, roped.tether);
}

fn plate_definitions() -> Definitions {
    use bri_content::{
        brick::Brick as Mesh,
        collision::{CollisionBody, Part},
    };
    let collision = CollisionBody {
        id: "plate".into(),
        parts: vec![Part::Box {
            center: [0.0; 3],
            size: [1.0, 0.2, 0.5],
        }],
    };
    let shape = bri_physics::content::collider(&collision)
        .unwrap()
        .build()
        .shared_shape()
        .clone();
    Definitions {
        entries: [(
            "plate".into(),
            bri_sim::definitions::Definition {
                mesh: Mesh {
                    schema_version: 1,
                    id: "plate".into(),
                    footprint_studs: [2, 1],
                    height_plates: 1,
                    attachment_rows: vec!["bb".into()],
                    collision_boxes: vec![],
                    needs_external_collision: false,
                    coverage: None,
                    quads: vec![],
                },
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
        )]
        .into(),
    }
}
/// `count` plates on a grid, keyed from 1.
fn plates(count: u64) -> bri_world::Bricks {
    (1..=count)
        .map(|id| {
            let (x, z) = ((id % 200) as f32, (id / 200) as f32);
            let position = [x - 100.0, 0.1, z * 0.5 - 50.0];
            let brick =
                bri_world::Brick::new(bri_world::ContentRef::Resolved("plate".into()), position, 1);
            (id, brick)
        })
        .collect()
}
#[test]
fn change_log_sync_matches_a_full_compare() {
    let mut bricks = plates(500);
    let mut full = CollisionMirror::new(plate_definitions(), map(), vec![]);
    let mut logged = CollisionMirror::new(plate_definitions(), map(), vec![]);
    assert!(full.sync(&bricks).unwrap());
    assert!(logged.sync(&bricks).unwrap());
    // Plant one, move one, remove one, as one replica revision.
    bricks.insert(900, bricks[&1].clone());
    bricks.get_mut(&900).unwrap().position[1] = 0.3;
    bricks.get_mut(&7).unwrap().position[1] = 0.5;
    bricks.remove(&8);
    assert!(full.sync(&bricks).unwrap());
    assert!(logged.sync_changes(&bricks, [900, 7, 8]).unwrap());
    // A log entry for an unchanged brick is harmless.
    assert!(!logged.sync_changes(&bricks, [9]).unwrap());
    assert!(!logged.sync(&bricks).unwrap(), "change log missed an edit");
    let count = |m: &CollisionMirror| m.physics().colliders.len();
    assert_eq!(count(&full), count(&logged));
    for (id, y) in [(900, 0.3), (7, 0.5)] {
        let hit = |m: &CollisionMirror| {
            let p = bricks[&id].position;
            m.physics()
                .query_pipeline()
                .cast_ray(
                    &Ray::new(Vector::new(p[0], 5.0, p[2]), Vector::new(0.0, -1.0, 0.0)),
                    10.0,
                    true,
                )
                .map(|(_, toi)| 5.0 - toi)
        };
        assert!(hit(&full).is_some_and(|top| (top - (y + 0.1)).abs() < 1e-4));
        assert_eq!(hit(&logged), hit(&full));
    }
}
/// `cargo test --release -p bri-sim --test prediction mirror_sync_timing -- --ignored --nocapture`
#[test]
#[ignore = "timing probe"]
fn mirror_sync_timing() {
    let mut bricks = plates(44_000);
    let mut full = CollisionMirror::new(plate_definitions(), map(), vec![]);
    let mut logged = CollisionMirror::new(plate_definitions(), map(), vec![]);
    full.sync(&bricks).unwrap();
    logged.sync(&bricks).unwrap();
    let (mut t_full, mut t_logged) = (Vec::new(), Vec::new());
    for plant in 0..20u64 {
        let id = 100_000 + plant;
        let mut brick = bricks[&(plant + 1)].clone();
        brick.position[1] = 0.3;
        bricks.insert(id, brick);
        let start = std::time::Instant::now();
        full.sync(&bricks).unwrap();
        t_full.push(start.elapsed().as_secs_f64() * 1e3);
        let start = std::time::Instant::now();
        logged.sync_changes(&bricks, [id]).unwrap();
        t_logged.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    println!(
        "44k bricks, one plant: full {:.3} ms, change log {:.3} ms (median of 20)",
        median(&mut t_full),
        median(&mut t_logged)
    );
}

/// The client hands the predictor the newest poses every frame; between
/// pose arrivals they are the same states, which must not cost a physics
/// refresh of the whole mirror.
#[test]
fn unchanged_others_do_not_refresh_the_mirror() {
    let mut session = server();
    let a = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let b = session
        .join("b".into(), Vec3::new(0.0, 0.05, -3.0), false)
        .unwrap();
    let state = |session: &Session, owner| {
        session
            .motion_states()
            .into_iter()
            .find(|(s, _)| s.owner == owner)
            .unwrap()
            .0
    };
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, state(&session, a), Default::default()).unwrap();
    assert_eq!(prediction.others_refreshes(), 0);
    // Nobody else there: no refresh at all.
    for _ in 0..10 {
        prediction.set_others([]).unwrap();
    }
    assert_eq!(prediction.others_refreshes(), 0);
    // A newcomer refreshes once; the same pose again does not.
    let other = state(&session, b);
    for _ in 0..10 {
        prediction.set_others([&other]).unwrap();
    }
    assert_eq!(prediction.others_refreshes(), 1);
    // A moved pose refreshes again, once.
    let mut moved = other.clone();
    moved.feet[2] -= 0.5;
    for _ in 0..10 {
        prediction.set_others([&moved]).unwrap();
    }
    assert_eq!(prediction.others_refreshes(), 2);
    // Leaving refreshes once more; an empty set after that is free.
    for _ in 0..10 {
        prediction.set_others([]).unwrap();
    }
    assert_eq!(prediction.others_refreshes(), 3);
    // The refresh still happens when it matters: the walker is stopped by
    // the other body exactly as before.
    let walk = MoveInput {
        forward: 1.0,
        ..Default::default()
    };
    for tick in 1..=240_u64 {
        prediction.set_others([&state(&session, b)]).unwrap();
        let (sequence, _) = prediction.step(walk).unwrap();
        session.movement(a, sequence, walk).unwrap();
        session.movement(b, tick, MoveInput::default()).unwrap();
        session.step().unwrap();
    }
    assert!(Vec3::from(prediction.state().feet).z > -3.0);
    assert!(
        prediction.others_refreshes() < 10,
        "a standing body kept refreshing the mirror ({} times)",
        prediction.others_refreshes()
    );
}

/// `cargo test --release -p bri-sim --test prediction others_refresh_timing -- --ignored --nocapture`
///
/// What one frame's `set_others` costs on a large mirror when nobody moved
/// (the common case between pose arrivals, and every frame alone).
#[test]
#[ignore = "timing probe"]
fn others_refresh_timing() {
    let bricks = plates(44_000);
    let mut mirror = CollisionMirror::new(plate_definitions(), map(), vec![]);
    mirror.sync(&bricks).unwrap();
    let mut session = server();
    let a = session
        .join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let names = ["b", "c", "d", "e", "f", "g", "h", "i"];
    for (i, name) in names.iter().enumerate() {
        session
            .join((*name).into(), Vec3::new(i as f32 * 2.0, 0.05, -3.0), false)
            .unwrap();
    }
    let states: Vec<_> = session
        .motion_states()
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    let own = states.iter().find(|s| s.owner == a).unwrap().clone();
    let others: Vec<_> = states.iter().filter(|s| s.owner != a).collect();
    let mut prediction = Predictor::new(mirror, own, Default::default()).unwrap();
    let time = |prediction: &mut Predictor, others: &[&bri_sim::player::PlayerState]| {
        let mut samples = Vec::new();
        for _ in 0..200 {
            let start = std::time::Instant::now();
            prediction.set_others(others.iter().copied()).unwrap();
            samples.push(start.elapsed().as_secs_f64() * 1e6);
        }
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let alone = time(&mut prediction, &[]);
    let eight = time(&mut prediction, &others);
    println!(
        "44k bricks, set_others per frame with unchanged poses: alone {alone:.1} us, 8 others {eight:.1} us (median of 200); refreshes {}",
        prediction.others_refreshes()
    );
}

/// A tool that takes the jet button: the prediction sends the press (the
/// host runs the tool's command from it) but its motor, like the host's,
/// never jets, and a correction replays exactly that.
#[test]
fn a_tool_that_takes_jet_is_predicted_without_jetting() {
    let session = {
        let mut s = server();
        s.join("a".into(), Vec3::new(0.0, 0.05, 0.0), false)
            .unwrap();
        s
    };
    let (initial, _) = session.motion_states().remove(0);
    let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
    let mut prediction = Predictor::new(mirror, initial.clone(), Default::default()).unwrap();
    for _ in 0..30 {
        prediction.step(MoveInput::default()).unwrap();
    }
    let ground = prediction.state().feet[1];
    prediction.set_tool_jet(true);
    let jet = MoveInput {
        jet: true,
        ..Default::default()
    };
    for _ in 0..60 {
        prediction.step(jet).unwrap();
    }
    assert!((prediction.state().feet[1] - ground).abs() < 0.01);
    assert!(
        prediction.recent(6).all(|(_, input)| input.jet),
        "the press still reaches the host"
    );
    // A correction from the start replays the unjetted steps.
    prediction
        .reconcile(1, 0, initial, Default::default())
        .unwrap();
    assert!((prediction.state().feet[1] - ground).abs() < 0.05);
    prediction.set_tool_jet(false);
    for _ in 0..60 {
        prediction.step(jet).unwrap();
    }
    assert!(
        prediction.state().feet[1] > ground + 0.1,
        "without it, jet jets"
    );
}

/// Use real fall damage or an ordinary authoritative blast, not fabricated
/// invalid poses. Feed every resulting death/corpse/respawn pose through the
/// same restore/replay boundary that reports client movement disconnects.
#[test]
fn normal_death_physics_and_respawn_poses_remain_valid_authoritative_corrections() {
    use bri_sim::session::{Command, MiniGameRequest};
    for falling in [false, true] {
        let mut session = server();
        let spawn = Vec3::new(0.0, if falling { 80.0 } else { 0.05 }, 0.0);
        session.set_spawn_points(vec![spawn]).unwrap();
        let owner = session.join("Lifecycle".into(), spawn, false).unwrap();
        session
            .command(
                owner,
                1,
                Command::MiniGame(MiniGameRequest::Create {
                    color: 0,
                    settings: bri_minigames::Settings::default(),
                }),
            )
            .unwrap();
        let (initial, _) = session.motion_states().remove(0);
        let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
        let mut prediction = Predictor::new(mirror, initial, Default::default()).unwrap();
        let mut died = None;
        let mut respawned = false;
        let mut dead_poses = 0;
        let mut ticks_after_respawn = 0;
        for tick in 1..=1800 {
            let input = if respawned && !falling {
                MoveInput {
                    forward: 1.0,
                    jump: tick % 20 < 10,
                    ..Default::default()
                }
            } else {
                MoveInput::default()
            };
            prediction.step(input).unwrap();
            session
                .movement(owner, prediction.sequence(), input)
                .unwrap();
            session.step().unwrap();
            if !falling && tick == 320 {
                let (state, _) = session.motion_states().remove(0);
                // A slightly off-centre blast kills and launches the ordinary
                // corpse into real map geometry using the canonical push.
                session
                    .explode(
                        Vec3::from(state.feet) + Vec3::new(0.3, 1.0, 0.4),
                        4.0,
                        1000.0,
                        0.0,
                        None,
                        0.0,
                        None,
                        "lifecycle",
                        None,
                    )
                    .unwrap();
                assert!(!session.is_alive(owner), "the blast caused a real death");
            }
            let vitals = session.vitals();
            if !vitals[&owner].alive {
                died.get_or_insert(tick);
            }
            if tick % 3 == 0 {
                let (state, ack) = session.motion_states().remove(0);
                if !vitals[&owner].alive {
                    dead_poses += 1;
                }
                prediction
                    .reconcile(
                        session.simulation().state().tick,
                        ack,
                        state,
                        session.passage_frame(owner),
                    )
                    .unwrap_or_else(|error| {
                        panic!(
                            "falling={falling} tick={tick} alive={} spawn={} died={:?}: {error:#}",
                            vitals[&owner].alive,
                            vitals[&owner].spawn_tick,
                            vitals[&owner].died_tick
                        )
                    });
            }
            // Wait through the actual five-second corpse timeout before
            // ordinary click-to-respawn; a new life must still reconcile.
            if !respawned && died.is_some_and(|at| tick >= at + 650) {
                session.command(owner, 2, Command::Respawn).unwrap();
                assert!(session.is_alive(owner));
                respawned = true;
                let (state, ack) = session.motion_states().remove(0);
                prediction
                    .reconcile(
                        session.simulation().state().tick,
                        ack,
                        state,
                        session.passage_frame(owner),
                    )
                    .unwrap();
            }
            if respawned {
                ticks_after_respawn += 1;
                if ticks_after_respawn == 120 {
                    break;
                }
            }
        }
        assert!(
            died.is_some(),
            "falling={falling}: ordinary damage killed the player"
        );
        assert!(dead_poses > 200, "observed the complete corpse lifecycle");
        assert!(
            respawned && session.is_alive(owner),
            "the respawned body remains connected to prediction"
        );
        assert_eq!(ticks_after_respawn, 120);
    }
}

/// The host's own states always pass the client's correction checks: a
/// rider of a vehicle faster than a player may move (`Player::place`, as
/// the session seats riders) and a light body's long fall (an imported
/// player type with little drag) both reconcile instead of disconnecting.
#[test]
fn a_fast_rider_and_a_low_drag_fall_stay_valid_authoritative_corrections() {
    use bri_sim::player::{MAX_SPEED, Player, PlayerTuning};
    let predict = |state: bri_sim::player::PlayerState| {
        let mirror = CollisionMirror::new(Definitions::default(), map(), vec![]);
        let mut prediction = Predictor::new(mirror, state.clone(), Default::default())?;
        prediction.teleport(1, 0, state.clone())?;
        prediction.reconcile(2, 0, state, Default::default())?;
        anyhow::Ok(())
    };
    let mut physics = bri_physics::new_world();
    // A seated rider of a 1500 u/s vehicle, high above the map.
    let mut rider = Player::spawn(
        &mut physics,
        7,
        Vec3::new(0.0, 500.0, 0.0),
        PlayerTuning::default(),
    )
    .unwrap();
    rider.place(
        &mut physics,
        Vec3::new(0.0, 500.0, 0.0),
        0.0,
        Vec3::new(0.0, 0.0, -1500.0),
    );
    let speed = Vec3::from(rider.state().velocity).length();
    assert!(
        (speed - MAX_SPEED).abs() < 0.01,
        "rides at the limit: {speed}"
    );
    predict(rider.state().clone()).unwrap_or_else(|e| panic!("fast rider: {e:#}"));
    // A body with a hundredth of v20's drag falls past 1000 u/s.
    let light = PlayerTuning {
        drag: 0.001,
        ..PlayerTuning::default()
    };
    let mut faller = Player::spawn(&mut physics, 8, Vec3::new(50.0, 0.0, 50.0), light).unwrap();
    for _ in 0..9000 {
        faller.step(&mut physics, MoveInput::default()).unwrap();
        physics.step();
    }
    let speed = Vec3::from(faller.state().velocity).length();
    assert!(
        (speed - MAX_SPEED).abs() < 0.01,
        "falls at the limit: {speed}"
    );
    predict(faller.state().clone()).unwrap_or_else(|e| panic!("low-drag fall: {e:#}"));
}
