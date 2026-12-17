#[macro_use]
mod common;
use bri_vehicles::*;
use common::Fixture;
use glam::Vec3;
use rapier3d::prelude::*;
fn setup(f: &Fixture) -> (VehiclesWorld, PhysicsWorld) {
    (f.vehicles(), common::floor(500.))
}
fn spawn(v: &mut VehiclesWorld, w: &mut PhysicsWorld, definition: &str, y: f32) {
    v.spawn(
        w,
        Spawn {
            scale: 1.,
            id: VehicleId(1),
            owner: OwnerId(10),
            definition: definition.into(),
            transform: Transform {
                position: [0., y, 0.],
                ..Default::default()
            },
            spawn_id: Some(SpawnId(4)),
            respawn_ticks: Some(600),
        },
    )
    .unwrap();
    w.detect_collisions(&(), &());
}
fn mount(v: &mut VehiclesWorld, w: &PhysicsWorld, seat: usize) {
    let p = v.snapshot(w).vehicles[0].seats[seat].transform.position;
    v.mount(
        w,
        VehicleId(1),
        seat,
        Occupant {
            id: OccupantId(20 + seat as u64),
            owner: OwnerId(10),
            body: [1.25, 2.65],
        },
        p,
    )
    .unwrap();
}
fn step(v: &mut VehiclesWorld, w: &mut PhysicsWorld, n: usize, water: Option<f32>) {
    for _ in 0..n {
        let waters: Vec<_> = water
            .map(|h| bri_content::water::Water::volume([-1e4, -1e4, -1e4], [1e4, h, 1e4]))
            .into_iter()
            .collect();
        v.pre_step(w, &waters).unwrap();
        w.step();
        v.post_step(w).unwrap();
    }
}
#[test]
#[ignore = "requires generated v20 content"]
fn native_catalog_assets_and_authored_values() {
    let p = common::content_pack();
    // The merged pack stamps every asset with its package's dir; each
    // part's own `vehicles.json` verifies its assets against its folder.
    for (_key, dir) in common::content_parts() {
        Pack::load(dir.join("vehicles.json"))
            .unwrap()
            .verify_assets(dir)
            .unwrap();
    }
    // Eleven native vehicles plus the `steel-ball` Add-On's own: the
    // merged catalog is every provider's, not the base pack's alone.
    assert_eq!(p.definitions.len(), 12);
    assert_eq!(p.animation_aliases.len(), 39);
    let jeep = p
        .definitions
        .iter()
        .find(|d| d.datablock == "JeepVehicle")
        .unwrap();
    assert_eq!(jeep.seats.len(), 7);
    assert_eq!(jeep.engine_force, 12000.);
    assert_eq!(jeep.mass, 300.);
    assert_eq!(jeep.wheels.len(), 4);
    let horse = p
        .definitions
        .iter()
        .find(|d| d.datablock == "HorseArmor")
        .unwrap();
    assert_eq!(horse.jump_speed, 17.);
    assert_eq!(horse.seats[0].node, "mount2");
    assert!(
        p.definitions
            .iter()
            .find(|d| d.family == Family::Ball)
            .unwrap()
            .seats
            .is_empty()
    );
    assert_eq!(
        p.definitions
            .iter()
            .filter(|d| d.family == Family::Wheeled)
            .count(),
        3
    );
}
on_both! {
fn seats_authority_and_serialization(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 2.);
    mount(&mut v, &w, 0);
    assert!(
        v.set_controls(OwnerId(11), OccupantId(20), Controls::default())
            .is_err()
    );
    mount(&mut v, &w, 1);
    assert!(
        v.set_controls(OwnerId(10), OccupantId(21), Controls::default())
            .is_err()
    );
    assert!(
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            Controls {
                throttle: f32::NAN,
                ..Default::default()
            }
        )
        .is_err()
    );
    let s = v.snapshot(&w);
    let bytes = serde_json::to_vec(&s).unwrap();
    let r: Snapshot = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(r.vehicles[0].seats.len(), f.definition(f.car).seats.len());
    v.disconnect(&w, OwnerId(10));
    assert!(
        v.snapshot(&w).vehicles[0]
            .seats
            .iter()
            .all(|s| s.occupant.is_none())
    );
}
}
on_both! {
fn wheels_drive_brake_and_world_wall(f: &Fixture) {
    for name in [f.car, f.tank] {
        let (mut v, mut w) = setup(f);
        spawn(&mut v, &mut w, name, 2.);
        mount(&mut v, &w, 0);
        step(&mut v, &mut w, 240, None);
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            Controls {
                throttle: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        step(&mut v, &mut w, 300, None);
        let s = v.snapshot(&w);
        println!(
            "{name} after drive {:?} {:?}",
            s.vehicles[0].transform.position, s.vehicles[0].velocity
        );
        assert!(s.vehicles[0].transform.position[2] < -3., "must drive -Z");
        assert!(Vec3::from_array(s.vehicles[0].velocity).length() < 35.);
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            Controls {
                brake: true,
                ..Default::default()
            },
        )
        .unwrap();
        step(&mut v, &mut w, 240, None);
        let slow = v.snapshot(&w).vehicles[0].velocity;
        assert!(
            Vec3::from_array(slow).length() < 3.,
            "brake failed {slow:?}"
        );
    }
}
}
on_both! {
fn horse_run_jump_and_collision(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.horse, 0.2);
    mount(&mut v, &w, 0);
    w.insert(
        RigidBodyBuilder::fixed().translation(Vec3::new(0., 2., -9.)),
        ColliderBuilder::cuboid(10., 2., 0.2),
    );
    step(&mut v, &mut w, 120, None);
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            throttle: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 180, None);
    let p = v.snapshot(&w).vehicles[0].transform.position;
    println!("horse {p:?}");
    assert!(p[2] < -2. && p[2] > -9.);
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            jump: true,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 30, None);
    assert!(v.snapshot(&w).vehicles[0].transform.position[1] > 1.);
}
}
on_both! {
fn flight_and_water_families(f: &Fixture) {
    // The Flying Wheeled Jeep has no jet lift in v20; see tests/flying_jeep.rs.
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.carpet, 5.);
    mount(&mut v, &w, 0);
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            throttle: 0.5,
            vertical: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 120, None);
    let p = v.snapshot(&w).vehicles[0].transform.position;
    println!("flight {} {p:?}", f.carpet);
    assert!(p[1] > 1. && p[2] < -1.);
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.rowboat, 3.);
    mount(&mut v, &w, 0);
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            throttle: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 360, Some(5.));
    let p = v.snapshot(&w).vehicles[0].transform.position;
    println!("rowboat {p:?}");
    assert!(p[1] > 2. && p[1] < 6. && p[2] < -3.);
}
}
on_both! {
fn cancelling_a_vehicle_charge_never_fires_and_allows_a_fresh_shot(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.cannon, 0.1);
    mount(&mut v, &w, 0);
    v.drain_intents();
    v.set_controls(OwnerId(10), OccupantId(20), Controls { fire: true, ..Default::default() }).unwrap();
    step(&mut v, &mut w, 30, None);
    assert!(v.snapshot(&w).vehicles[0].charge > 0);
    v.drain_intents();
    v.cancel_weapon_charge(OccupantId(999));
    assert!(v.snapshot(&w).vehicles[0].charge > 0, "an unrelated occupant cannot cancel");
    v.cancel_weapon_charge(OccupantId(20));
    step(&mut v, &mut w, 1, None);
    let cancelled = v.drain_intents();
    assert_eq!(v.snapshot(&w).vehicles[0].charge, 0);
    assert!(!cancelled.iter().any(|i| matches!(i, Intent::Fire(_))));
    assert!(cancelled.iter().any(|i| matches!(i, Intent::Effect { active: false, .. })));
    v.set_controls(OwnerId(10), OccupantId(20), Controls { fire: true, ..Default::default() }).unwrap();
    step(&mut v, &mut w, 30, None);
    v.set_controls(OwnerId(10), OccupantId(20), Controls::default()).unwrap();
    step(&mut v, &mut w, 1, None);
    assert!(v.drain_intents().iter().any(|i| matches!(i, Intent::Fire(_))), "ordinary release still fires");
}
}
on_both! {
fn cannon_authored_charge_and_cooldown(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.cannon, 0.1);
    mount(&mut v, &w, 0);
    v.drain_intents();
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            fire: true,
            ..Default::default()
        },
    )
    .unwrap();
    // Held for 49 ticks: one charge step, then one more every `charge_ticks`.
    let weapon = f.definition(f.cannon).weapon.clone().unwrap();
    let charge = (1 + 48 / weapon.charge_ticks).min(u64::from(weapon.charge_steps)) as u8;
    assert!(charge > 1, "the hold charges past the first step");
    assert!(weapon.cooldown_ticks > 100, "still cooling down below");
    step(&mut v, &mut w, 49, None);
    assert_eq!(v.snapshot(&w).vehicles[0].charge, charge);
    assert!(
        !v.drain_intents()
            .iter()
            .any(|i| matches!(i, Intent::Fire(_)))
    );
    v.set_controls(OwnerId(10), OccupantId(20), Controls::default())
        .unwrap();
    step(&mut v, &mut w, 1, None);
    let intents = v.drain_intents();
    let fire = intents
        .iter()
        .find_map(|i| {
            if let Intent::Fire(f) = i {
                Some(f)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(fire.projectile, weapon.projectile);
    let speed = weapon.speed * f32::from(charge);
    assert!((Vec3::from_array(fire.velocity).length() - speed).abs() < 0.001);
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            fire: true,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 100, None);
    assert_eq!(v.snapshot(&w).vehicles[0].charge, 0);
}
}
on_both! {
fn tank_gunner_and_turret(f: &Fixture) {
    for name in [f.tank, f.turret] {
        let (mut v, mut w) = setup(f);
        spawn(&mut v, &mut w, name, 3.);
        let weapon = f.definition(name).weapon.clone().unwrap();
        let seat = f
            .definition(name)
            .seats
            .iter()
            .position(|s| s.weapon)
            .unwrap();
        mount(&mut v, &w, seat);
        v.drain_intents();
        v.set_controls(
            OwnerId(10),
            OccupantId(20 + seat as u64),
            Controls {
                fire: true,
                ..Default::default()
            },
        )
        .unwrap();
        step(&mut v, &mut w, 301, None);
        let fires: Vec<_> = v
            .drain_intents()
            .into_iter()
            .filter_map(|i| {
                if let Intent::Fire(f) = i {
                    Some(f)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(fires.len(), 1);
        assert_eq!(fires[0].projectile, weapon.projectile);
        assert!((Vec3::from_array(fires[0].velocity).length() - weapon.speed).abs() < 0.01);
    }
}
}
on_both! {
/// The Tank's turret is its own object in v20: leaving it, or a new gunner
/// sitting down, leaves it pointing where the last gunner left it.
fn the_tank_turret_keeps_its_aim_between_gunners(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.tank, 3.);
    step(&mut v, &mut w, 30, None);
    mount(&mut v, &w, 2);
    let aim = |v: &VehiclesWorld, w: &PhysicsWorld| {
        v.vehicle_snapshot(w, VehicleId(1)).unwrap().turret_aim
    };
    assert_eq!(aim(&v, &w)[0], 0.0, "a new tank's turret faces forward");
    v.set_controls(
        OwnerId(10),
        OccupantId(22),
        Controls {
            aim_yaw: 2.5,
            aim_pitch: 0.2,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 5, None);
    v.dismount(&w, OwnerId(10), OccupantId(22), false).unwrap();
    step(&mut v, &mut w, 5, None);
    let kept = aim(&v, &w);
    assert!((kept[0] - 2.5).abs() < 1e-6, "left alone {kept:?}");
    assert!((kept[1] - 0.2).abs() < 1e-6, "left alone {kept:?}");
    // The driver's seat never turns it.
    mount(&mut v, &w, 0);
    step(&mut v, &mut w, 5, None);
    assert_eq!(aim(&v, &w), kept);
    // Nor does the next gunner sitting down.
    mount(&mut v, &w, 2);
    step(&mut v, &mut w, 5, None);
    assert_eq!(aim(&v, &w), kept);
}
}
on_both! {
fn ball_rolls_without_mounts(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.ball, 4.);
    assert!(
        v.mount(
            &w,
            VehicleId(1),
            0,
            Occupant {
                id: OccupantId(20),
                owner: OwnerId(10),
                body: [1.25, 2.65]
            },
            [0., 4., 0.]
        )
        .is_err()
    );
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.apply_impulse(Vec3::X * 1000., true);
    step(&mut v, &mut w, 240, None);
    let p = v.snapshot(&w).vehicles[0].transform.position;
    assert!(p[0] > 1. && p[1] > 1.5);
}
}
on_both! {
fn destruction_cleanup_respawn_and_cancel(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 2.);
    mount(&mut v, &w, 0);
    v.damage(&w, VehicleId(1), 500., OwnerId(11)).unwrap();
    assert!(!v.snapshot(&w).vehicles[0].destroyed);
    step(&mut v, &mut w, 12, None);
    v.damage(&w, VehicleId(1), 500., OwnerId(11)).unwrap();
    assert!(v.snapshot(&w).vehicles[0].destroyed);
    step(&mut v, &mut w, 480, None);
    assert!(v.snapshot(&w).vehicles.is_empty());
    assert_eq!(w.bodies.len(), 1);
    step(&mut v, &mut w, 120, None);
    let intents = v.drain_intents();
    assert!(intents.iter().any(|i| matches!(
        i,
        Intent::RespawnDue {
            spawn_id: SpawnId(4),
            ..
        }
    )));
    assert!(
        intents
            .iter()
            .any(|i| matches!(i, Intent::Dismounted { forced: true, .. }))
    );
    spawn(&mut v, &mut w, f.tank, 2.);
    v.cancel_spawn(&mut w, SpawnId(4)).unwrap();
    assert_eq!(w.bodies.len(), 1);
}
}
fn dismounted(v: &mut VehiclesWorld) -> (Vec3, Vec3) {
    v.drain_intents()
        .into_iter()
        .find_map(|i| match i {
            Intent::Dismounted {
                transform,
                velocity,
                ..
            } => Some((
                Vec3::from_array(transform.position),
                Vec3::from_array(velocity),
            )),
            _ => None,
        })
        .expect("dismounted")
}
on_both! {
/// `Armor::doDismount` never refuses: with all five points blocked the
/// rider is put at the last one tried (3 along world -X) with no push, and
/// only a forced dismount stays on the seat.
fn a_blocked_dismount_takes_the_last_point_without_a_push(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 2.);
    mount(&mut v, &w, 0);
    let seat = Vec3::from_array(v.snapshot(&w).vehicles[0].seats[0].transform.position);
    w.insert(
        RigidBodyBuilder::fixed().translation(Vec3::new(0., 4., 0.)),
        ColliderBuilder::cuboid(10., 10., 10.),
    );
    w.detect_collisions(&(), &());
    assert!(v.clear_exit(&w, OccupantId(20)).is_none(),
        "the autonomous exit check must reject the blocked fallback");
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    assert!(v.snapshot(&w).vehicles[0].seats[0].occupant.is_none());
    let (at, velocity) = dismounted(&mut v);
    assert!(at.distance(seat - Vec3::X * 3.) < 1e-3, "{at} from {seat}");
    assert!(velocity.length() < 1e-3, "{velocity}");
    mount(&mut v, &w, 0);
    v.dismount(&w, OwnerId(10), OccupantId(20), true).unwrap();
    let (at, _) = dismounted(&mut v);
    assert!(at.distance(seat) < 1e-3, "forced stays on the seat: {at}");
}
}
on_both! {
/// The first point is 2.2 up the rider's own transform, so from a vehicle
/// on its side the rider steps out sideways, with the offset as a push.
fn the_first_dismount_point_is_up_the_tilted_seat(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    let roll = glam::Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2);
    let (_, body) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    body.set_rotation(roll, true);
    body.set_linvel(Vec3::ZERO, true);
    w.detect_collisions(&(), &());
    mount(&mut v, &w, 0);
    let seat = Vec3::from_array(v.snapshot(&w).vehicles[0].seats[0].transform.position);
    assert!(v.clear_exit(&w, OccupantId(20)).is_some(), "the ordinary tilted exit is usable");
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    let (at, velocity) = dismounted(&mut v);
    let up = roll * Vec3::Y * 2.2;
    assert!(up.x > 2.0, "rolled right, the seat's up is +X: {up}");
    assert!(at.distance(seat + up) < 1e-3, "{at} from {seat}");
    assert!(velocity.distance(up) < 1e-3, "{velocity}");
}
}
on_both! {
/// The rider takes the vehicle's velocity (`setVelocity(getVelocity())`)
/// plus the push, and none of its spin.
fn dismounting_a_spinning_vehicle_hands_on_its_velocity_only(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    mount(&mut v, &w, 0);
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(4., 0., 0.), true);
    b.set_angvel(Vec3::new(0., 3., 0.), true);
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    let (_, velocity) = dismounted(&mut v);
    assert!(
        velocity.distance(Vec3::new(4., 2.2, 0.)) < 1e-3,
        "the body's velocity plus the 2.2 push: {velocity}"
    );
}
}

on_both! {
fn turret_damage_removes_weapon_and_preserves_hull(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.tank, 3.);
    mount(&mut v, &w, 2);
    let before = v.snapshot(&w).vehicles[0].seats[2].transform.position;
    v.damage_turret(&mut w, VehicleId(1), 250., OwnerId(11))
        .unwrap();
    let snap = v.snapshot(&w);
    assert_eq!(snap.vehicles[0].turret_damage, Some(250.));
    assert_ne!(snap.vehicles[0].seats[2].transform.position, before);
    assert!(!snap.vehicles[0].destroyed);
    v.drain_intents();
    v.set_controls(
        OwnerId(10),
        OccupantId(22),
        Controls {
            fire: true,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 2, None);
    assert!(
        !v.drain_intents()
            .iter()
            .any(|i| matches!(i, Intent::Fire(_)))
    );
}
}
on_both! {
fn original_shapes_collide_tip_and_slope(f: &Fixture) {
    for name in [f.car, f.tank, f.ball] {
        let (mut v, mut w) = setup(f);
        spawn(&mut v, &mut w, name, 8.);
        let (_, body) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
        body.set_rotation(glam::Quat::from_rotation_z(0.6), true);
        body.set_linvel(Vec3::new(5., 0., 0.), true);
        w.insert(
            RigidBodyBuilder::fixed()
                .translation(Vec3::new(5., 1., 0.))
                .rotation(Vec3::new(0., 0., 0.2)),
            ColliderBuilder::cuboid(8., 0.2, 8.),
        );
        step(&mut v, &mut w, 480, None);
        let s = &v.snapshot(&w).vehicles[0];
        assert!(
            s.transform
                .position
                .iter()
                .chain(s.velocity.iter())
                .all(|x| x.is_finite())
        );
        assert!(s.transform.position[1] > 0. && s.transform.position[1] < 8.);
        assert_ne!(s.transform.rotation, [0., 0., 0., 1.]);
    }
}
}
on_both! {
fn rejects_invalid_native_data_and_fixed_rate(f: &Fixture) {
    let mut p = f.pack.clone();
    p.definitions[0].mass = f32::NAN;
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].drag = -1.;
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].id = p.definitions[1].id.clone();
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].downforce = -1.;
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].brake_assist = 1.5;
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].drift = Some(schema::Drift {
        min_speed: -1.,
        grip: 0.5,
        brake: None,
    });
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].drift = Some(schema::Drift {
        min_speed: 10.,
        grip: 1.5,
        brake: None,
    });
    assert!(p.validate().is_err());
    let mut p = f.pack.clone();
    p.definitions[0].drift = Some(schema::Drift {
        min_speed: 10.,
        grip: 0.5,
        brake: Some(1.5),
    });
    assert!(p.validate().is_err());
    let (mut v, mut w) = setup(f);
    w.integration_parameters.dt = 1. / 60.;
    assert!(v.pre_step(&mut w, &[]).is_err());
}
}
on_both! {
fn velocity_transfer_and_runover_intents(f: &Fixture) {
    // Driven, faster than `runover_speed`: speed times `runover_damage`.
    let d = f.definition(f.car);
    assert!(10. > d.runover_speed && d.runover_damage > 0.);
    let damage = 10. * d.runover_damage;
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    mount(&mut v, &w, 0);
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(10., 0., 0.), true);
    v.player_contact(&w, VehicleId(1), OccupantId(99), [0.; 3])
        .unwrap();
    assert!(
        v.drain_intents()
            .iter()
            .any(|i| matches!(i,Intent::RunOver{damage: d,..} if *d==damage))
    );
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    let intents = v.drain_intents();
    let vel = intents
        .iter()
        .find_map(|i| {
            if let Intent::Dismounted { velocity, .. } = i {
                Some(velocity)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(vel[0], 10.);
    assert!(vel[1] > 2.);
}
}

on_both! {
fn an_authored_zero_runover_scale_is_harmless_and_an_unset_one_is_the_default(f: &Fixture) {
    for (scale, damage) in [(0., 0.), (f32::MAX, 10. * 5.)] {
        let mut pack = f.pack.clone();
        pack.definitions
            .iter_mut()
            .find(|d| d.id == f.car)
            .unwrap()
            .runover_damage = scale;
        let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), common::floor(500.));
        spawn(&mut v, &mut w, f.car, 3.);
        mount(&mut v, &w, 0);
        let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
        b.set_linvel(Vec3::new(10., 0., 0.), true);
        v.player_contact(&w, VehicleId(1), OccupantId(99), [0.; 3])
            .unwrap();
        let dealt = v.drain_intents().iter().find_map(|i| match i {
            Intent::RunOver { damage, .. } => Some(*damage),
            _ => None,
        });
        assert_eq!(dealt, Some(damage), "scale {scale}");
    }
}
}

on_both! {
fn skis_drive_simple_dismount_and_wreck_transition(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.skis, 2.);
    mount(&mut v, &w, 0);
    v.set_velocity(&mut w, VehicleId(1), [0., 0., -15.])
        .unwrap();
    v.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            throttle: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut v, &mut w, 180, None);
    let p = v.snapshot(&w).vehicles[0].transform.position;
    assert!(p[2] < -5.);
    v.set_velocity(&mut w, VehicleId(1), [0., 0., -50.])
        .unwrap();
    v.drain_intents();
    v.wreck_skis(&mut w, VehicleId(1)).unwrap();
    let intents = v.drain_intents();
    assert!(matches!(
        intents.last(),
        Some(Intent::TumbleRequested {
            requested_ticks: 792,
            ..
        })
    ));
    assert!(v.snapshot(&w).vehicles.is_empty());
    assert_eq!(w.bodies.len(), 1);
    spawn(&mut v, &mut w, f.skis, 2.);
    mount(&mut v, &w, 0);
    v.set_velocity(&mut w, VehicleId(1), [3., 1., 2.]).unwrap();
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    assert!(
        v.drain_intents()
            .iter()
            .any(|i| matches!(i,Intent::Dismounted{velocity,..}if *velocity==[3.,1.,2.]))
    );
    step(&mut v, &mut w, 1, None);
    assert!(v.snapshot(&w).vehicles.is_empty());
}
}
on_both! {
fn tumble_blocks_controls_and_releases_on_water_at_two_seconds(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.tumble, 2.);
    mount(&mut v, &w, 0);
    assert!(v.dismount(&w, OwnerId(10), OccupantId(20), false).is_err());
    assert!(
        v.set_controls(OwnerId(10), OccupantId(20), Controls::default())
            .is_err()
    );
    step(&mut v, &mut w, 239, Some(10.));
    assert_eq!(v.snapshot(&w).vehicles.len(), 1);
    step(&mut v, &mut w, 1, Some(100.));
    assert!(v.snapshot(&w).vehicles.is_empty());
    assert_eq!(w.bodies.len(), 1);
}
}

on_both! {
/// A tumble given a length (a taser's ten-second knockdown) lets its rider
/// up when the time is up, still or not, and not before, even at rest; a
/// checkpoint keeps the deadline.
fn a_tumble_with_a_length_ends_on_time(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.tumble, 2.);
    mount(&mut v, &w, 0);
    v.set_tumble_ticks(VehicleId(1), 600).unwrap();
    // At rest past the two-second check: still down.
    step(&mut v, &mut w, 300, Some(10.));
    assert_eq!(v.snapshot(&w).vehicles.len(), 1);
    let cp = save(&mut v, &w);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, cp, |_, _, _| true).unwrap();
    for (v, w) in [(&mut v, &mut w), (&mut b, &mut bw)] {
        step(v, w, 299, None);
        assert_eq!(v.snapshot(w).vehicles.len(), 1, "not yet");
        step(v, w, 1, None);
        assert!(v.snapshot(w).vehicles.is_empty(), "up after ten seconds of 600 ticks");
    }
    // Only a tumble has a length.
    spawn(&mut v, &mut w, f.car, 3.);
    let car = v.snapshot(&w).vehicles[0].id;
    assert!(v.set_tumble_ticks(car, 10).is_err());
}
}

fn save(v: &mut VehiclesWorld, w: &PhysicsWorld) -> Checkpoint {
    v.drain_intents();
    let c = v.checkpoint(w).unwrap();
    Checkpoint::decode(&c.encode().unwrap()).unwrap()
}
on_both! {
fn checkpoint_mid_charge_preserves_edges_and_next_fire(f: &Fixture) {
    let (mut a, mut aw) = setup(f);
    spawn(&mut a, &mut aw, f.cannon, 40.);
    mount(&mut a, &aw, 0);
    a.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            fire: true,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut a, &mut aw, 49, None);
    let checkpoint = save(&mut a, &aw);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, checkpoint, |o, _, _| {
        o.owner == OwnerId(10) && o.id == OccupantId(20)
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(a.snapshot(&aw)).unwrap(),
        serde_json::to_value(b.snapshot(&bw)).unwrap()
    );
    for v in [&mut a, &mut b] {
        v.set_controls(OwnerId(10), OccupantId(20), Controls::default())
            .unwrap();
    }
    step(&mut a, &mut aw, 1, None);
    step(&mut b, &mut bw, 1, None);
    let ai = a.drain_intents();
    let bi = b.drain_intents();
    assert_eq!(
        serde_json::to_value(ai).unwrap(),
        serde_json::to_value(bi).unwrap()
    );
}
}
on_both! {
fn checkpoint_pending_respawn_and_tumble_keep_deadlines(f: &Fixture) {
    let (mut a, mut aw) = setup(f);
    spawn(&mut a, &mut aw, f.car, 3.);
    step(&mut a, &mut aw, 12, None);
    a.damage(&aw, VehicleId(1), 1000., OwnerId(11)).unwrap();
    step(&mut a, &mut aw, 480, None);
    let cp = save(&mut a, &aw);
    assert_eq!(cp.pending_respawns.len(), 1);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, cp, |_, _, _| true).unwrap();
    step(&mut a, &mut aw, 120, None);
    step(&mut b, &mut bw, 120, None);
    assert_eq!(
        serde_json::to_value(a.drain_intents()).unwrap(),
        serde_json::to_value(b.drain_intents()).unwrap()
    );
    let (mut a, mut aw) = setup(f);
    spawn(&mut a, &mut aw, f.tumble, 30.);
    mount(&mut a, &aw, 0);
    step(&mut a, &mut aw, 239, None);
    let cp = save(&mut a, &aw);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, cp, |_, _, _| true).unwrap();
    step(&mut a, &mut aw, 1, Some(100.));
    step(&mut b, &mut bw, 1, Some(100.));
    assert!(a.snapshot(&aw).vehicles.is_empty() && b.snapshot(&bw).vehicles.is_empty());
    assert_eq!(
        serde_json::to_value(a.drain_intents()).unwrap(),
        serde_json::to_value(b.drain_intents()).unwrap()
    );
}
}
on_both! {
fn checkpoint_rejection_is_atomic_for_shared_world(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.tank, 3.);
    mount(&mut v, &w, 0);
    let cp = save(&mut v, &w);
    let unrelated = w.insert_body(RigidBodyBuilder::dynamic().translation(Vec3::new(90., 9., 0.)));
    let before = serde_json::to_value(v.snapshot(&w)).unwrap();
    let count = w.bodies.len();
    let mut cases = vec![];
    let mut c = cp.clone();
    c.vehicles[0].sleeping = true;
    c.vehicles[0].angular_velocity[0] = 1.;
    cases.push(c);
    let mut c = cp.clone();
    c.vehicles[0].energy_phase = 96;
    cases.push(c);
    let mut c = cp.clone();
    c.vehicles[0].charge = 1;
    cases.push(c);
    let mut c = cp.clone();
    c.vehicles.push(c.vehicles[0].clone());
    cases.push(c);
    let mut c = cp.clone();
    c.vehicles[0].born_tick = c.tick + 1;
    cases.push(c);
    let mut c = cp.clone();
    c.content_fingerprint = "bad".into();
    cases.push(c);
    let mut c = cp.clone();
    c.vehicles[0].velocity[0] = f32::NAN;
    cases.push(c);
    let mut c = cp.clone();
    c.vehicles[0].spawn.scale = 0.;
    cases.push(c);
    for c in cases {
        assert!(v.restore_checkpoint(&mut w, c, |_, _, _| true).is_err());
        assert_eq!(w.bodies.len(), count);
        assert_eq!(w.bodies[unrelated].translation(), Vec3::new(90., 9., 0.));
        assert_eq!(serde_json::to_value(v.snapshot(&w)).unwrap(), before);
    }
    assert!(
        v.restore_checkpoint(&mut w, cp.clone(), |_, _, _| false)
            .is_err()
    );
    assert_eq!(w.bodies.len(), count);
    v.restore_checkpoint(&mut w, cp, |_, _, _| true).unwrap();
    assert_eq!(w.bodies.len(), count);
    assert!(w.bodies.get(unrelated).is_some());
}
}
on_both! {
fn scaled_geometry_mounts_wheels_and_restored_motion_agree(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    for (id, scale) in [(1, 1.), (2, 2.)] {
        v.spawn(
            &mut w,
            Spawn {
                id: VehicleId(id),
                owner: OwnerId(10),
                definition: "v20.vehicle.jeepvehicle".into(),
                transform: Transform {
                    position: [0., 30., 0.],
                    ..Default::default()
                },
                spawn_id: None,
                respawn_ticks: None,
                scale,
            },
        )
        .unwrap();
    }
    w.detect_collisions(&(), &());
    let s = v.snapshot(&w);
    let a = Vec3::from_array(s.vehicles[0].seats[0].transform.position) - Vec3::new(0., 30., 0.);
    let b = Vec3::from_array(s.vehicles[1].seats[0].transform.position) - Vec3::new(0., 30., 0.);
    assert!((b - a * 2.).length() < 0.0001);
    let mut widths = vec![];
    for (h, c) in w.colliders.iter() {
        if let Some((id, _)) = v.classify_collider(h) {
            let bb = c.compute_aabb();
            widths.push((id.0, bb.maxs.x - bb.mins.x));
        }
    }
    widths.sort_by_key(|x| x.0);
    assert!((widths[1].1 - widths[0].1 * 2.).abs() < 0.001);
    v.set_velocity(&mut w, VehicleId(2), [4., 5., 6.]).unwrap();
    let cp = save(&mut v, &w);
    assert_eq!(cp.vehicles[1].spawn.scale, 2.);
    let (mut restored, mut rw) = setup(f);
    restored
        .restore_checkpoint(&mut rw, cp, |_, _, _| true)
        .unwrap();
    assert_eq!(
        serde_json::to_value(v.snapshot(&w)).unwrap(),
        serde_json::to_value(restored.snapshot(&rw)).unwrap()
    );
}
}
on_both! {
fn checkpoint_requires_completed_tick_and_consumed_intents(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    mount(&mut v, &w, 0);
    assert!(v.checkpoint(&w).is_err());
    v.drain_intents();
    v.pre_step(&mut w, &[]).unwrap();
    assert!(v.checkpoint(&w).is_err());
    w.step();
    v.post_step(&mut w).unwrap();
    v.drain_intents();
    assert!(v.checkpoint(&w).is_ok());
}
}
on_both! {
fn carpet_hover_uses_geometry_and_no_free_jet_energy(f: &Fixture) {
    let mut heights = vec![];
    for y in [1., 5.] {
        let (mut v, mut w) = setup(f);
        spawn(&mut v, &mut w, f.carpet, y);
        mount(&mut v, &w, 0);
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            Controls {
                jet: true,
                ..Default::default()
            },
        )
        .unwrap();
        step(&mut v, &mut w, 1, None);
        let s = &v.snapshot(&w).vehicles[0];
        assert_eq!(s.energy, 0.);
        assert!(!s.jetting);
        heights.push(s.velocity[1]);
    }
    assert!(heights[0] > 0., "below hover height gets restoring lift");
    assert!(heights[1] < 0., "above hover height gets reduced support");
}
}
on_both! {
fn jet_resource_cadence_and_checkpoint_phase_survive_restore(f: &Fixture) {
    let (mut a, mut aw) = setup(f);
    spawn(&mut a, &mut aw, f.flying_car, 80.);
    mount(&mut a, &aw, 0);
    a.set_energy(VehicleId(1), 100.).unwrap();
    a.set_controls(
        OwnerId(10),
        OccupantId(20),
        Controls {
            jet: true,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut a, &mut aw, 17, None);
    let cp = save(&mut a, &aw);
    // 17 steps of 25/96 of a 32 ms tick: four ticks, each recharging then
    // draining the jet.
    let e = &f.definition(f.flying_car).energy;
    assert!(100. >= e.minimum_jet && e.drain_per_32ms > e.recharge_per_32ms);
    let mut energy = 100f32;
    for _ in 0..4 {
        energy = (energy + e.recharge_per_32ms).min(e.maximum) - e.drain_per_32ms;
    }
    assert!(energy > 0. && energy < 100.);
    assert_eq!(cp.vehicles[0].energy_phase, 41);
    assert_eq!(cp.vehicles[0].energy, energy);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, cp, |_, _, _| true).unwrap();
    step(&mut a, &mut aw, 7, None);
    step(&mut b, &mut bw, 7, None);
    assert_eq!(
        serde_json::to_value(a.snapshot(&aw)).unwrap(),
        serde_json::to_value(b.snapshot(&bw)).unwrap()
    );
    step(&mut a, &mut aw, 200, None);
    assert_eq!(a.snapshot(&aw).vehicles[0].energy, 0.);
    assert!(!a.snapshot(&aw).vehicles[0].jetting);
}
}
on_both! {
fn scaled_turret_pose_and_angular_velocity_restore_to_shared_geometry(f: &Fixture) {
    let (mut a, mut aw) = setup(f);
    spawn(&mut a, &mut aw, f.tank, 30.);
    mount(&mut a, &aw, 2);
    a.set_controls(
        OwnerId(10),
        OccupantId(22),
        Controls {
            aim_yaw: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    step(&mut a, &mut aw, 1, None);
    let mut cp = save(&mut a, &aw);
    cp.vehicles[0].spawn.scale = 2.;
    cp.vehicles[0].angular_velocity = [0.2, 0.3, 0.4];
    a.restore_checkpoint(&mut aw, cp, |_, _, _| true).unwrap();
    let turret = aw
        .colliders
        .iter()
        .find(|(h, _)| matches!(a.classify_collider(*h), Some((_, VehiclePart::Turret))))
        .unwrap()
        .1;
    let rotation = turret.position_wrt_parent().unwrap().rotation;
    let cp = save(&mut a, &aw);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, cp, |_, _, _| true).unwrap();
    assert_eq!(
        serde_json::to_value(a.snapshot(&aw)).unwrap(),
        serde_json::to_value(b.snapshot(&bw)).unwrap()
    );
    let other = bw
        .colliders
        .iter()
        .find(|(h, _)| matches!(b.classify_collider(*h), Some((_, VehiclePart::Turret))))
        .unwrap()
        .1;
    assert_eq!(rotation, other.position_wrt_parent().unwrap().rotation);
}
}
on_both! {
/// Every stock wheeled vehicle must rest upright on its tires, drive toward
/// its nose on W without pitching over, and turn right on D.
fn wheeled_vehicles_settle_upright_and_drive_forward(f: &Fixture) {
    let wheeled: Vec<_> = f
        .pack
        .definitions
        .iter()
        .filter(|d| d.family == Family::Wheeled)
        .cloned()
        .collect();
    assert!(wheeled.len() >= 3, "a car, a tank and a flying car");
    for d in wheeled {
        let name = d.id.as_str();
        for wheel in &d.wheels {
            let outer = glam::Quat::from_array(wheel.model_rotation) * Vec3::NEG_Z;
            assert!(
                (outer - Vec3::X * wheel.position[0].signum()).length() < 1e-4,
                "{name} tire must face outward"
            );
        }
        let (mut v, mut w) = setup(f);
        spawn(&mut v, &mut w, name, 2.);
        mount(&mut v, &w, 0);
        step(&mut v, &mut w, 240, None);
        let s = &v.snapshot(&w).vehicles[0];
        let rotation = glam::Quat::from_array(s.transform.rotation);
        assert!((rotation * Vec3::Y).y > 0.999, "{name} must settle upright");
        for (wheel, extension) in d.wheels.iter().zip(&s.wheel_suspension) {
            assert!(
                *extension > 0.01 && *extension < wheel.rest_length - 0.01,
                "{name} wheel must carry load, extension {extension}"
            );
            let hub = Vec3::from_array(s.transform.position)
                + rotation * (Vec3::from_array(wheel.position) - Vec3::Y * *extension);
            assert!(
                (hub.y - wheel.radius).abs() < 0.05,
                "{name} tire must touch the ground, bottom {}",
                hub.y - wheel.radius
            );
        }
        let start = Vec3::from_array(s.transform.position);
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            Controls {
                throttle: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        for _ in 0..36 {
            step(&mut v, &mut w, 10, None);
            let s = &v.snapshot(&w).vehicles[0];
            let up = glam::Quat::from_array(s.transform.rotation) * Vec3::Y;
            assert!(up.y > 0.98, "{name} tipped while accelerating: up {up}");
        }
        let s = &v.snapshot(&w).vehicles[0];
        let travel = Vec3::from_array(s.transform.position) - start;
        assert!(
            travel.z < -20. && travel.x.abs() < 1.,
            "{name} must drive toward its nose, moved {travel}"
        );
        v.set_controls(
            OwnerId(10),
            OccupantId(20),
            Controls {
                throttle: 1.,
                steer: 1.,
                // The Jeep's strafe keys steer; mouse-steered vehicles turn
                // by accumulating mouse motion.
                strafe: if d.strafe_steering { 1. } else { 0. },
                look_delta: if d.strafe_steering {
                    [0.; 2]
                } else {
                    [0.02, 0.]
                },
                ..Default::default()
            },
        )
        .unwrap();
        step(&mut v, &mut w, 90, None);
        let s = &v.snapshot(&w).vehicles[0];
        let rotation = glam::Quat::from_array(s.transform.rotation);
        assert!((rotation * Vec3::Y).y > 0.95, "{name} rolled over turning");
        assert!(
            (rotation * Vec3::NEG_Z).x > 0.2,
            "{name} must turn right on positive steer"
        );
    }
}
}
on_both! {
fn runover_needs_speed_but_always_pushes_and_skips_player_type_mounts(f: &Fixture) {
    // No driver: `runover_speed` plus 2 is above 5 m/s, which only pushes.
    let d = f.definition(f.car);
    assert!(5. <= d.runover_speed.max(2.) + 2. && d.runover_push > 0.);
    let pushed = (Vec3::new(5., 0., 0.) * d.runover_push).to_array();
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(5., 0., 0.), true);
    v.player_contact(&w, VehicleId(1), OccupantId(99), [0.; 3])
        .unwrap();
    let push = v.drain_intents().into_iter().find_map(|i| match i {
        Intent::RunOver {
            damage, velocity, ..
        } => Some((damage, velocity)),
        _ => None,
    });
    assert_eq!(push, Some((0., pushed)));
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.horse, 0.2);
    v.player_contact(&w, VehicleId(1), OccupantId(99), [0.; 3])
        .unwrap();
    assert!(
        v.drain_intents().is_empty(),
        "horses do not run players over"
    );
}
}
on_both! {
/// The run-over intent carries the vehicle's own speed whatever the damage
/// rule made of it: a `shove_speed` gate bowls players over below the damage
/// threshold, so the speed must arrive whole.
fn runover_intents_carry_the_speed_for_the_shove_gate(f: &Fixture) {
    // Driven past `runover_speed`: the speed and its damage together.
    let d = f.definition(f.car);
    assert!(10. > d.runover_speed && d.runover_damage > 0.);
    let damage_scale = d.runover_damage;
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    mount(&mut v, &w, 0);
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(10., 0., 0.), true);
    v.player_contact(&w, VehicleId(1), OccupantId(99), [0.; 3])
        .unwrap();
    let driven = v.drain_intents().into_iter().find_map(|i| match i {
        Intent::RunOver { speed, damage, .. } => Some((speed, damage)),
        _ => None,
    });
    assert_eq!(driven, Some((10., 10. * damage_scale)));
    // Undriven under `runover_speed` plus 2: no damage, but the speed still
    // arrives — the shove gate reads it against its own threshold.
    let (mut v, mut w) = setup(f);
    spawn(&mut v, &mut w, f.car, 3.);
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(5., 0., 0.), true);
    v.player_contact(&w, VehicleId(1), OccupantId(99), [0.; 3])
        .unwrap();
    let idle = v.drain_intents().into_iter().find_map(|i| match i {
        Intent::RunOver { speed, damage, .. } => Some((speed, damage)),
        _ => None,
    });
    assert_eq!(idle, Some((5., 0.)));
}
}
on_both! {
fn vehicle_spawned_before_an_unrelated_collision_pass_still_simulates(f: &Fixture) {
    let (mut v, mut w) = setup(f);
    step(&mut v, &mut w, 2, None);
    // A player joining or leaving runs a collision pass before the next step.
    spawn(&mut v, &mut w, f.car, 3.);
    w.detect_collisions(&(), &());
    step(&mut v, &mut w, 60, None);
    let s = &v.snapshot(&w).vehicles[0];
    assert!(s.transform.position[1] < 3., "the jeep fell under gravity");
}
}
on_both! {
fn restored_vehicles_join_an_island_even_before_their_first_pre_step(f: &Fixture) {
    let (mut a, mut aw) = setup(f);
    spawn(&mut a, &mut aw, f.car, 3.);
    step(&mut a, &mut aw, 12, None);
    let cp = save(&mut a, &aw);
    let (mut b, mut bw) = setup(f);
    b.restore_checkpoint(&mut bw, cp, |_, _, _| true).unwrap();
    // Other shared-world users may step physics before vehicles do.
    for _ in 0..30 {
        bw.step();
    }
    assert!(
        bw.bodies
            .iter()
            .any(|(_, body)| body.is_dynamic() && body.linvel().y < -1.)
    );
}
}

on_both! {
fn jeeps_sink_and_stop_spinning_in_water(f: &Fixture) {
    // In water of viscosity 40, buoyancy is the density ratio of the weight
    // and `torque -= angMomentum * mDrag` decays spin at 40 times `drag` per
    // second; `mDrag` on velocity is not mass-scaled.
    assert!(f.definition(f.car).density > 1., "denser than the water");
    let spin_after = |water: Option<f32>| {
        let (mut v, mut w) = setup(f);
        spawn(&mut v, &mut w, f.car, 60.);
        for (_, body) in w.bodies.iter_mut() {
            if body.is_dynamic() {
                body.set_angvel(Vec3::Y * 10., true);
            }
        }
        step(&mut v, &mut w, 12, water);
        let spin = w
            .bodies
            .iter()
            .filter(|(_, b)| b.is_dynamic())
            .map(|(_, b)| b.angvel().length())
            .fold(0., f32::max);
        (spin, v.snapshot(&w).vehicles[0].transform.position[1])
    };
    let (dry, dry_y) = spin_after(None);
    let (wet, wet_y) = spin_after(Some(1000.));
    assert!(dry > 5., "{dry}");
    assert!(wet < 0.05, "{wet}");
    // Still sinking, only a little slower than falling through air.
    assert!(wet_y < 60. && wet_y > dry_y, "{wet_y} {dry_y}");
}
}

on_both! {
/// `doSimpleDismount` on any datablock (an Add-On's, here set on the Jeep)
/// gets the rider out in place with the vehicle's velocity.
fn an_authored_simple_dismount_leaves_in_place(f: &Fixture) {
    let mut p = f.pack.clone();
    for d in &mut p.definitions {
        if d.id == f.car {
            d.authored.insert("dosimpledismount".into(), "true".into());
        }
    }
    let mut v = VehiclesWorld::new(p).unwrap();
    let mut w = bri_physics::new_world();
    w.insert(
        RigidBodyBuilder::fixed().translation(Vec3::new(0., -0.5, 0.)),
        ColliderBuilder::cuboid(500., 0.5, 500.),
    );
    spawn(&mut v, &mut w, f.car, 2.);
    mount(&mut v, &w, 0);
    let seat = Vec3::from_array(v.snapshot(&w).vehicles[0].seats[0].transform.position);
    let (_, b) = w.bodies.iter_mut().find(|(_, b)| b.is_dynamic()).unwrap();
    b.set_linvel(Vec3::new(3., 0., 0.), true);
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    let (at, velocity) = dismounted(&mut v);
    assert!(at.distance(seat) < 1e-3, "{at} vs {seat}");
    assert!(velocity.distance(Vec3::new(3., 0., 0.)) < 1e-3, "{velocity}");
}
}

on_both! {
fn leaving_other_seats_preserves_the_gunners_held_charge(f: &Fixture) {
    let mut pack = f.pack.clone();
    let gun = pack.definitions.iter_mut().find(|d| d.id == f.tank).unwrap()
        .weapon.as_mut().unwrap();
    gun.charge_ticks = 24;
    gun.charge_steps = 3;
    let mut v = VehiclesWorld::new(pack).unwrap();
    let mut w = common::floor(500.);
    spawn(&mut v, &mut w, f.tank, 2.);
    mount(&mut v, &w, 0);
    mount(&mut v, &w, 1);
    mount(&mut v, &w, 2);
    v.set_controls(OwnerId(10), OccupantId(22), Controls { fire: true, ..Default::default() }).unwrap();
    step(&mut v, &mut w, 1, None);
    assert!(v.snapshot(&w).vehicles[0].charge > 0);
    v.dismount(&w, OwnerId(10), OccupantId(20), false).unwrap();
    v.dismount(&w, OwnerId(10), OccupantId(21), false).unwrap();
    assert!(v.snapshot(&w).vehicles[0].charge > 0, "another role cannot cancel this gunner's action");
    step(&mut v, &mut w, 80, None);
    assert_eq!(v.occupant(OccupantId(22)), Some((VehicleId(1), 2)));
    assert_eq!(v.snapshot(&w).vehicles[0].charge, 3);
    v.drain_intents();
    v.set_controls(OwnerId(10), OccupantId(22), Controls::default()).unwrap();
    step(&mut v, &mut w, 1, None);
    assert!(v.drain_intents().iter().any(|i| matches!(i, Intent::Fire(f) if f.occupant == Some(OccupantId(22)))));
}
}

// Brake, jump and reverse are separate controls, including at rest, while
// airborne, after checkpoint restore, and after releasing the controls.
#[test]
fn driver_lamp_inputs_remain_independent_and_checkpointed() {
    let f = Fixture::synthetic();
    for y in [2., 40.] {
        let (mut a, mut aw) = setup(&f);
        spawn(&mut a, &mut aw, f.car, y);
        mount(&mut a, &aw, 0);
        for (jump, brake, throttle) in [
            (false, true, 0.),
            (true, false, 0.),
            (false, false, -1.),
            (false, false, 0.),
        ] {
            a.set_controls(
                OwnerId(10),
                OccupantId(20),
                Controls {
                    jump,
                    brake,
                    throttle,
                    ..Default::default()
                },
            )
            .unwrap();
            step(&mut a, &mut aw, 1, None);
            let assert_inputs = |v: &VehiclesWorld, w: &PhysicsWorld| {
                let snapshot = v.snapshot(w);
                let car = &snapshot.vehicles[0];
                assert_eq!(
                    (
                        car.driver_jump_held,
                        car.driver_braking,
                        car.driver_reversing
                    ),
                    (jump, brake, throttle < 0.)
                );
            };
            assert_inputs(&a, &aw);
            let cp = save(&mut a, &aw);
            let (mut restored, mut rw) = setup(&f);
            restored
                .restore_checkpoint(&mut rw, cp, |_, _, _| true)
                .unwrap();
            assert_inputs(&restored, &rw);
        }
    }
}
