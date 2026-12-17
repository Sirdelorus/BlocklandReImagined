//! Speedkart traction and collision repros, for the report that karts
//! "slide on the ground like they don't have traction, it seems to
//! especially happen on ramps", and that "in network games sometimes
//! karts can drive into each other".
//!
//! The kart's numbers are copied from the shipped pack
//! (`.research/speedkart-pack/speedkart-karts/assets/vehicles.json`, which
//! is gitignored, so the tests embed them instead of loading it) onto the
//! synthetic car's hull and seats: same mass, tyres, springs, engine and
//! steering, so every measurement below is the shipped handling's. The
//! native additions ride along — rebound damping on every spring, 450,
//! below its compression damping (the crease and climb tests are why),
//! brakes on reversed throttle (the reverse-turn test is why), a locked
//! wheel's skid, brake_skid 10/0.5 (the pedal-skid test is why), and the
//! handling tuning (speed_lock 0.8, brake_assist 0, brake_force 25600,
//! drift 10/0.25 with the brake share 1/32 and the deceleration share
//! 0.05, downforce 2) that
//! speedkart_pack.rs pins and the package's provenance notes record.
//! Each test prints its numbers; the asserts are loose bounds that a
//! fix must keep, not a verdict on the feel.
#![allow(unused_macros)]
use bri_vehicles::schema::{Tire, Wheel};
use bri_vehicles::testing;
use bri_vehicles::*;
use glam::{Quat, Vec3};
use rapier3d::prelude::*;

const KART: &str = testing::CAR;

/// The synthetic car retuned to the shipped SpeedKart 64's numbers.
fn speedkart() -> Pack {
    testing::pack_with(|d| {
        if d.id != KART {
            return;
        }
        d.mass = 200.;
        d.friction = 0.6;
        d.restitution = 0.6;
        d.max_speed = 45.;
        d.reverse_speed = 20.;
        d.engine_force = 3200.;
        // The pedal locks: a fat brake_force saturates the tyres' grip
        // under the brake (at the 3200 the pack carried when the drift
        // was tuned, a straight brake from 31.8 m/s was grip-limited to
        // 1.16 s with the wheels never reaching spin 0), after the
        // playtest's "pressing space or brake is the same as slowing
        // down ... the wheels are supposed to lock". The lock alone
        // stopped the kart in a yard — "the brake feels way too intense
        // ... it should just cause the wheels to start skidding, not stop
        // the speedkart immediately basically carry the inertia and
        // momentum" — so `brake_skid` below caps the pedal's braking
        // force above 10 m/s at 0.5 of the wheel's load instead, and
        // the reversed throttle's crisp stop (what turns a kart around)
        // never touches it: only the pedal sets `brake_pedal`. 12800 was
        // the lock that settled; the next playtest asked the wheels to
        // lock up a bit sooner (measured: 0.225 s from top speed against
        // 12800, the spin winding down at brake_force over momentum), so
        // the force doubles to 25600 — the lock lands in ~0.11 s — and
        // the two shares that keep the tuned feel exact in binary
        // floating point follow: the drift's brake share halves to 1/32
        // (25600 * 1/32 = 800 = 12800 * 1/16 = 3200 * 0.25, the swept
        // torque), so the tuned drift is bit for bit unchanged, and the
        // reversed throttle's straight deceleration share halves to
        // 0.05 (0.05 is exactly half of 0.1 in binary, so 25600 * 0.05
        // is the very product 12800 * 0.1 was), keeping its measured
        // casual 10.0 m/s². The sweeps and baselines ran at the 3200 the
        // pack carried when they were measured.
        d.brake_force = 25600.;
        d.engine_brake = 700.;
        d.drag = 4.5;
        d.angular_drag = 0.;
        d.pitch_force = -1000.;
        d.yaw_force = 600.;
        d.roll_force = 900.;
        d.max_steering = 0.6;
        d.strafe_steering = true;
        // The pack's second native addition: reversed throttle brakes
        // instead of pushing on (see the reverse-turn test).
        d.throttle_brakes = true;
        // The pack's handling tuning (speedkart_pack.rs pins the values,
        // the package's provenance notes the sweeps behind them). The
        // brake assist is 0 - v20's lock-up pedal - after the playtest's
        // "pressing space or brake is the same as slowing down": the
        // 0.95 floor kept the pedal's wheels rolling, so it braked like
        // a decelerator, while the drift never felt it (above min_speed
        // the brake's demand backs off to 0.25 and the floor never
        // engaged - a held braking turn is bit for bit with and without).
        d.steering.speed_lock = 0.8;
        d.brake_assist = 0.;
        // The pack's third native addition: a locked wheel's skid. Above
        // 10 m/s the pedal's locked wheel pulls with at most 0.5 of its
        // load instead of the tyre's whole 6.67 circle - the kart skids
        // on carrying its momentum, the wheel still locked (the squeal
        // and the streaks ride spin 0), the steering's share untouched -
        // and below the floor the lock still settles the stop crisply.
        // (speedkart_traction's pedal-brake test measures the pair;
        // speedkart_pack.rs pins it on every kart.)
        d.brake_skid = Some(schema::BrakeSkid {
            min_speed: 10.,
            friction: 0.5,
        });
        d.downforce = 2.;
        // The pack's hang tuning: the kart falls at 0.75 of v20's gravity,
        // so it hangs longer off a ramp's lip, and the tyres' frictions
        // scale by 1 / 0.75 (see kart_wheel) to hold the friction circle
        // at its v20 size - the wheel load scales with the gravity, so
        // without the fatter circle the lighter kart would drift less and
        // grip less (speedkart_pack.rs pins the pair).
        d.gravity_scale = Some(0.75);
        d.steering.strafe_rate = 0.08;
        d.steering.auto_return = true;
        d.steering.auto_return_rate = 1.0;
        d.steering.auto_return_max_speed = 10.0;
        d.steering.strafe_roll = true;
        d.inertia_box = [3.0349827, 1.721524, 4.5425215];
        d.mass_center = [0., 0.3, 0.3];
        d.energy.maximum = 100.;
        d.energy.minimum_jet = 30.;
        d.energy.drain_per_32ms = 2.;
        d.energy.recharge_per_32ms = 0.;
        d.energy.jet_force = 3000.;
        d.wheels = vec![
            kart_wheel([-1.1104, 0.4042, -0.8556], 1., false),
            kart_wheel([1.1056, 0.4045, -0.8551], 1., false),
            kart_wheel([-1.1119, 0.4046, 1.4063], 0., true),
            kart_wheel([1.1054, 0.4047, 1.4063], 0., true),
        ];
    })
}

/// The pack's wheel: hub mount at `position`, the pack's tyre, spring
/// and suspension numbers, its outer face pointing away from the chassis.
fn kart_wheel(position: [f32; 3], steering: f32, powered: bool) -> Wheel {
    let outward = if position[0] < 0. { 1. } else { -1. };
    Wheel {
        position,
        radius: 0.542,
        rest_length: 0.35,
        spring: 4000.,
        damping: 900.,
        anti_sway: 3.,
        // One of the pack's two native additions: the springs' rebound
        // soaks a ramp-base crease without launching the kart, held
        // below the compression damping because the rebound phase
        // subtracts load while the springs extend, and at 900 that
        // collapsed them to the bumps under climb load (see the crease
        // and climb tests).
        rebound_damping: 450.,
        weight_transfer: 0.,
        tire: Tire {
            // The pack's hang pair: v20's 5 divided by the kart's
            // gravity_scale, so the friction circle (load x mu) keeps its
            // v20 size under the lighter kart - load scales with gravity,
            // mu scales by its inverse.
            static_friction: 5. / 0.75,
            kinetic_friction: 5. / 0.75,
            lateral_force: 6000.,
            lateral_damping: 500.,
            lateral_relaxation: 0.3,
            longitudinal_force: 5000.,
            longitudinal_damping: 2000.,
            longitudinal_relaxation: 0.1,
            lateral_grip: 1.,
        },
        steering,
        linear_steering: false,
        powered,
        model: "test/tire.dts".into(),
        model_rotation: Quat::from_rotation_y(outward * std::f32::consts::FRAC_PI_2).to_array(),
    }
}

/// A flat world: ground plane with its top at `y = 0`.
fn flat() -> PhysicsWorld {
    let mut w = bri_physics::new_world();
    w.insert(
        RigidBodyBuilder::fixed().translation(Vec3::new(0., -0.5, 0.)),
        ColliderBuilder::cuboid(4000., 0.5, 4000.),
    );
    w
}

/// A ground plane tilted `slope` radians, rising towards -Z (the way a
/// kart faces and drives), its surface passing through the origin.
fn slope(slope: f32) -> PhysicsWorld {
    let tilt = Quat::from_rotation_x(slope);
    let mut w = bri_physics::new_world();
    w.insert(
        RigidBodyBuilder::fixed().pose(Pose::from_parts(tilt * Vec3::new(0., -0.5, 0.), tilt)),
        ColliderBuilder::cuboid(2000., 0.5, 2000.),
    );
    w
}

/// Flat ground whose top meets a `slope` ramp's face at the origin, the
/// ramp rising towards -Z for `run` metres along its face: a crease at
/// `z = 0` exactly where a kart driving -Z crosses from flat onto ramp.
fn ramp(slope: f32, run: f32) -> PhysicsWorld {
    let tilt = Quat::from_rotation_x(slope);
    let mut w = flat();
    w.insert(
        RigidBodyBuilder::fixed().pose(Pose::from_parts(
            tilt * Vec3::new(0., -0.5, -run / 2.),
            tilt,
        )),
        ColliderBuilder::cuboid(20., 0.5, run / 2.),
    );
    w
}

fn ride(
    v: &mut VehiclesWorld,
    w: &mut PhysicsWorld,
    id: VehicleId,
    owner: OwnerId,
    occ: OccupantId,
    at: Vec3,
    rot: Quat,
) {
    v.spawn(
        w,
        Spawn {
            scale: 1.,
            id,
            owner,
            definition: KART.into(),
            transform: Transform {
                position: at.to_array(),
                rotation: rot.to_array(),
            },
            spawn_id: None,
            respawn_ticks: None,
        },
    )
    .unwrap();
    w.detect_collisions(&(), &());
    let seat = v.seat_position(w, id, 0).unwrap();
    v.mount(
        w,
        id,
        0,
        Occupant {
            id: occ,
            owner,
            body: [1.25, 2.65],
        },
        seat,
    )
    .unwrap();
}

fn drive(v: &mut VehiclesWorld, owner: OwnerId, occ: OccupantId, c: Controls) {
    v.set_controls(owner, occ, c).unwrap();
}

fn step(v: &mut VehiclesWorld, w: &mut PhysicsWorld) -> Vec<VehicleSnapshot> {
    v.pre_step(w, &[]).unwrap();
    w.step();
    v.post_step(w).unwrap();
    v.snapshot(w).vehicles
}

/// `step`, with a wheel-surface resolver naming the ground under each
/// wheel ([`VehiclesWorld::pre_step_through`]'s last argument).
fn step_resolved(
    v: &mut VehiclesWorld,
    w: &mut PhysicsWorld,
    resolver: Option<&dyn SurfaceResolver>,
) -> Vec<VehicleSnapshot> {
    v.pre_step_through(
        w,
        &[],
        &(),
        &bri_content::passage::Passages::default(),
        resolver,
    )
    .unwrap();
    w.step();
    v.post_step(w).unwrap();
    v.snapshot(w).vehicles
}

fn seconds(s: f32) -> usize {
    (s * 120.).round() as usize
}

/// Full throttle, no steering, the driver's strafe and auto-return
/// prefs off so nothing but the tyres decides the line.
fn throttle() -> Controls {
    Controls {
        throttle: 1.,
        strafe_steering_off: true,
        auto_return_off: true,
        ..Default::default()
    }
}

fn heading(t: &Transform) -> f32 {
    let f = Quat::from_array(t.rotation) * Vec3::NEG_Z;
    f.x.atan2(-f.z)
}

/// A kart settles onto `world` aligned with the surface (or level, when
/// `aligned` is false), then `secs` pass with the driver's hands off.
fn settle(v: &mut VehiclesWorld, w: &mut PhysicsWorld, secs: f32) {
    drive(v, OwnerId(10), OccupantId(20), Controls::default());
    for _ in 0..seconds(secs) {
        step(v, w);
    }
}

// A single plate above a solid road, like a painted road tile. Sweep
// the entry phase because only a small part of the tilted rear wheel ray
// intersects the vertical face as the front wheels climb onto the plate.
#[test]
fn a_plate_edge_cannot_launch_a_kart() {
    for phase in 0..16 {
        let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), flat());
        w.insert(
            RigidBodyBuilder::fixed().translation(Vec3::new(0., 0.1, -8.)),
            ColliderBuilder::cuboid(8., 0.1, 8.),
        );
        ride(
            &mut v,
            &mut w,
            VehicleId(1),
            OwnerId(10),
            OccupantId(20),
            Vec3::new(0., 0.6, 20. + phase as f32 * 0.01),
            Quat::IDENTITY,
        );
        settle(&mut v, &mut w, 1.);

        let mut high = 0.0f32;
        let mut z = 0.;
        for _ in 0..seconds(5.) {
            drive(&mut v, OwnerId(10), OccupantId(20), throttle());
            let kart = &step(&mut v, &mut w)[0];
            high = high.max(kart.transform.position[1]);
            z = kart.transform.position[2];
            if z < -10. {
                break;
            }
        }
        assert!(z < -3. && high < 2., "phase {phase}: z={z}, height={high}");
    }
}

#[test]
fn a_kart_parked_on_a_steep_slope_stays_put() {
    // 20 degrees: tan 20 = 0.36 against a tyre mu of 5, a gripped kart
    // has no business sliding. If it does, the report's "no traction on
    // ramps" is real and measurable at rest.
    let a = 20f32.to_radians();
    let tilt = Quat::from_rotation_x(a);
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), slope(a));
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.6, 0.),
        tilt,
    );
    settle(&mut v, &mut w, 2.);
    let start = Vec3::from(step(&mut v, &mut w)[0].transform.position);
    settle(&mut v, &mut w, 3.);
    let end = Vec3::from(step(&mut v, &mut w)[0].transform.position);
    let slide = end - start;
    eprintln!("20° parked 3 s: slid {slide:?} ({} m)", slide.length());
    assert!(
        slide.length() < 0.25,
        "a gripped kart slid {} m",
        slide.length()
    );
}

#[test]
fn a_kart_climbs_a_ramp_straight_at_full_throttle() {
    // 15 degrees under full throttle, no steering: the kart should
    // climb and hold its heading. Sideways drift mid-climb is traction
    // giving out on the ramp.
    let a = 15f32.to_radians();
    let tilt = Quat::from_rotation_x(a);
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), slope(a));
    // On the surface at z = 6, the plane's height there: y = -z tan a.
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., -6. * a.tan() + 0.6, 6.),
        tilt,
    );
    settle(&mut v, &mut w, 1.5);
    let start = step(&mut v, &mut w)[0].transform.clone();
    let mut air_ticks = 0;
    let mut min_contacts = 4;
    for _ in 0..seconds(1.5) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        let s = step(&mut v, &mut w).remove(0);
        let down = s.wheel_contact.iter().filter(|c| **c).count();
        min_contacts = min_contacts.min(down);
        if down == 0 {
            air_ticks += 1;
        }
    }
    let end = step(&mut v, &mut w).remove(0);
    let travelled = Vec3::from(end.transform.position) - Vec3::from(start.position);
    eprintln!(
        "15° climb 1.5 s: travelled {travelled:?}, min wheels down {min_contacts}, \
         all-air ticks {air_ticks}, heading off by {}",
        heading(&end.transform) - heading(&start)
    );
    assert!(travelled.z < -3., "the kart barely climbed: {travelled:?}");
    assert!(
        travelled.x.abs() < 1.,
        "the kart drifted sideways: {travelled:?}"
    );
}

#[test]
fn a_kart_crossing_a_ramp_base_keeps_its_wheels_down() {
    // The report pins the sliding on ramps. Here is the ramp's cruelest
    // spot: flat ground meeting a 20 degree face at a crease. Full
    // throttle across it, per tick: how many wheels stay down, what the
    // crease costs in speed, and whether the kart is thrown sideways.
    //
    // This is the test the rebound tuning exists for. Torque's damper
    // has no rebound phase, so the crease bottomed the springs out and
    // the stored launch threw the kart 46 ticks fully airborne, then
    // pogo-sticked it back up the ramp gaining speed at every landing
    // (10.5 -> 17.7 m/s, pitch stuck above the slope). With the pack's
    // rebound damping the same run keeps two wheels down through the
    // whole crease and climbs smoothly.
    let a = 20f32.to_radians();
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), ramp(a, 14.));
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 6.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 2.);
    let start = step(&mut v, &mut w)[0].transform.clone();
    let mut speed_before = None;
    let mut air_ticks = 0;
    let mut min_contacts = 4;
    let mut crease_speed = None;
    let mut ticks_at_crease = 0;
    let mut timeline_at = 0;
    let mut heading_at_crease = None;
    let mut last_heading = None;
    for _ in 0..seconds(2.) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        let s = step(&mut v, &mut w).remove(0);
        let down = s.wheel_contact.iter().filter(|c| **c).count();
        min_contacts = min_contacts.min(down);
        if down == 0 {
            air_ticks += 1;
        }
        let speed = Vec3::from(s.velocity).length();
        let z = s.transform.position[2];
        if speed_before.is_none() && z < 1. {
            speed_before = Some(speed);
        }
        // The ticks within half a metre of the crease, either side.
        if z.abs() < 0.5 {
            ticks_at_crease += 1;
            if crease_speed.is_none() {
                crease_speed = Some(speed);
                heading_at_crease = Some(heading(&s.transform));
            }
        }
        // A per-tick timeline from half a metre before the crease.
        if z < 0.5 && timeline_at < 100 {
            timeline_at += 1;
            let f = Quat::from_array(s.transform.rotation) * Vec3::NEG_Z;
            let pitch = f.y.asin().to_degrees();
            let p = Vec3::from(s.transform.position);
            eprintln!(
                "t{timeline_at:03} z={z:6.2} y={y:5.2} down={down} v={speed:5.1} \
                 pitch={pitch:5.1} vy={vy:5.1} hdg={hdg:6.1}",
                y = p.y,
                vy = Vec3::from(s.velocity).y,
                hdg = heading(&s.transform).to_degrees(),
            );
        }
        last_heading = Some(heading(&s.transform));
    }
    if let (Some(h0), Some(h1)) = (heading_at_crease, last_heading) {
        eprintln!(
            "heading at crease {:.1}°, after the run {:.1}°",
            h0.to_degrees(),
            h1.to_degrees()
        );
    }
    let end = step(&mut v, &mut w).remove(0);
    let travelled = Vec3::from(end.transform.position) - Vec3::from(start.position);
    eprintln!(
        "flat into 20° crease, full throttle 2 s: before {speed_before:?} m/s, \
         in the crease {crease_speed:?} m/s over {ticks_at_crease} ticks, \
         min wheels down {min_contacts}, all-air ticks {air_ticks}, \
         travelled {travelled:?}"
    );
    assert!(
        travelled.z < -4.,
        "the kart never made it up the ramp: {travelled:?}"
    );
    assert!(
        travelled.x.abs() < 1.5,
        "the crease threw it sideways: {travelled:?}"
    );
    assert!(
        air_ticks < 12,
        "the crease threw it airborne {air_ticks} ticks (the rebound tuning lost?)"
    );
    assert!(
        min_contacts >= 2,
        "the crease lifted it to only {min_contacts} wheels down"
    );
}

#[test]
fn a_sideways_shove_on_flat_ground_is_killed_quickly() {
    // The kart faces -Z and is shoved straight sideways at 8 m/s. Four
    // tyres of lateral damping (500 each) on 200 kg should kill that in
    // a fraction of a second; a kart that keeps skating is the "slides
    // a lot" feel on flat ground too.
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 0.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    v.set_velocity(&mut w, VehicleId(1), [8., 0., 0.]).unwrap();
    let mut residuals = vec![];
    for i in 1..=4 {
        for _ in 0..30 {
            drive(&mut v, OwnerId(10), OccupantId(20), Controls::default());
            step(&mut v, &mut w);
        }
        let s = step(&mut v, &mut w).remove(0);
        residuals.push((i as f32 * 0.25, Vec3::from(s.velocity).x));
    }
    eprintln!("sideways 8 m/s, lateral speed left: {residuals:?}");
    let after = residuals.last().unwrap().1;
    assert!(
        after.abs() < 1.,
        "the kart is still skating sideways: {after:?} m/s"
    );
}

#[test]
fn a_kart_parked_across_a_slope_holds_its_line() {
    // The parked test above aligns the kart with the fall line, so the
    // tyres hold gravity along their longest spring. Here the kart is
    // parked facing *across* the slope instead: gravity pulls along the
    // lateral tyre spring, and each wheel's ray runs across the surface.
    // If a kart facing across a ramp slides, the report's "no traction
    // on ramps" is in the statics, not only in the creases.
    let a = 20f32.to_radians();
    let tilt = Quat::from_rotation_x(a);
    let across = tilt * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), slope(a));
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.6, 0.),
        across,
    );
    settle(&mut v, &mut w, 2.);
    let start = Vec3::from(step(&mut v, &mut w)[0].transform.position);
    settle(&mut v, &mut w, 3.);
    let end = Vec3::from(step(&mut v, &mut w)[0].transform.position);
    let slide = end - start;
    eprintln!(
        "20° parked across the slope 3 s: slid {slide:?} ({} m)",
        slide.length()
    );
    assert!(
        slide.length() < 0.25,
        "a gripped kart slid {} m across the slope",
        slide.length()
    );
}

#[test]
fn a_kart_cornering_on_a_ramp_keeps_grip() {
    // The report's scenario: a kart at ramp speed, the driver turns in.
    // A gripped kart holds a small slip angle through the turn; a kart
    // whose tyres have run out of load skates instead. The same turn on
    // the flat is the control, so the ramp's cost is visible.
    let a = 20f32.to_radians();
    let tilt = Quat::from_rotation_x(a);
    for (label, world, rot, y0) in [
        ("flat", flat(), Quat::IDENTITY, 0.6),
        ("20° ramp", slope(a), tilt, -6. * a.tan() + 0.6),
    ] {
        let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), world);
        ride(
            &mut v,
            &mut w,
            VehicleId(1),
            OwnerId(10),
            OccupantId(20),
            Vec3::new(0., y0, 6.),
            rot,
        );
        settle(&mut v, &mut w, 1.5);
        let n = rot * Vec3::Y;
        let mut max_slip = 0f32;
        let mut min_contacts = 4;
        let mut air_ticks = 0;
        let mut speed_at_turn = None;
        for i in 0..seconds(2.2) {
            // v20's default steering: the strafe keys turn the kart (its
            // `strafe_steering`), leaning it into the turn.
            let mut c = Controls {
                throttle: 1.,
                strafe_steering_off: false,
                auto_return_off: true,
                ..Default::default()
            };
            if i >= seconds(1.) {
                c.strafe = 1.;
            }
            drive(&mut v, OwnerId(10), OccupantId(20), c);
            let s = step(&mut v, &mut w).remove(0);
            let down = s.wheel_contact.iter().filter(|c| **c).count();
            min_contacts = min_contacts.min(down);
            if down == 0 {
                air_ticks += 1;
            }
            let vel = Vec3::from(s.velocity);
            if i + 1 == seconds(1.) {
                speed_at_turn = Some(vel.length());
            }
            if i >= seconds(1.) && vel.length() > 1. {
                // The slip angle: the velocity's line on the surface
                // against the kart's nose, both projected onto it.
                let in_plane = vel - n * vel.dot(n);
                let f = Quat::from_array(s.transform.rotation) * Vec3::NEG_Z;
                let nose = (f - n * f.dot(n)).normalize();
                max_slip = max_slip.max(in_plane.normalize().angle_between(nose).to_degrees());
            }
        }
        let s = step(&mut v, &mut w).remove(0);
        let travelled = Vec3::from(s.transform.position) - Vec3::new(0., y0, 6.);
        eprintln!(
            "{label}: into the turn at {:.1} m/s, max slip {:.1}°, min wheels down \
             {min_contacts}, all-air ticks {air_ticks}, travelled {travelled:?}",
            speed_at_turn.unwrap_or_default(),
            max_slip
        );
        assert!(
            max_slip < 60.,
            "{label}: the kart skated at {max_slip:.1}° of slip through the turn"
        );
        assert!(
            air_ticks < 60,
            "{label}: {air_ticks} ticks with no wheel down through the turn"
        );
    }
}

#[test]
fn a_kart_crossing_a_ramp_seam_keeps_grip() {
    // Blockland ramps are bricks, not one smooth slab: every seam is a
    // small step the kart crosses at speed. Here the ramp's face drops
    // 6 cm where two slabs meet — the milder mismatch, a step *down* the
    // face, which lightens the front axle mid-climb. Crossing it should
    // cost speed and maybe a hop, not a slide.
    let a = 20f32.to_radians();
    let tilt = Quat::from_rotation_x(a);
    let drop = 0.06;
    let mut w = flat();
    // The ramp face from the crease (z = 0) back to z = -7 along it.
    w.insert(
        RigidBodyBuilder::fixed().pose(Pose::from_parts(tilt * Vec3::new(0., -0.5, -3.5), tilt)),
        ColliderBuilder::cuboid(20., 0.5, 3.5),
    );
    // The same face `drop` lower along its normal, z = -7 back to -14:
    // a step down at the seam.
    w.insert(
        RigidBodyBuilder::fixed().pose(Pose::from_parts(
            tilt * Vec3::new(0., -0.5 - drop, -10.5),
            tilt,
        )),
        ColliderBuilder::cuboid(20., 0.5, 3.5),
    );
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), w);
    // Already on the face below the seam, so the crease launch cannot
    // drown it out: the kart builds its speed from rest with the wheels
    // turning, and crosses the seam rolling at ~10 m/s.
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5 * a.tan() + 0.55, -0.5),
        tilt,
    );
    settle(&mut v, &mut w, 1.);
    // The seam's world z: the face point 7 along it from the crease.
    let seam_z = (tilt * Vec3::new(0., 0., -7.)).z;
    let mut seam_air = 0;
    let mut min_contacts = 4;
    let mut before = None;
    let mut after = None;
    for _ in 0..seconds(2.) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        let s = step(&mut v, &mut w).remove(0);
        let z = s.transform.position[2];
        let down = s.wheel_contact.iter().filter(|c| **c).count();
        let speed = Vec3::from(s.velocity).length();
        min_contacts = min_contacts.min(down);
        if (z - seam_z).abs() < 0.6 {
            if down == 0 {
                seam_air += 1;
            }
            if (z - seam_z).abs() > 0.4 && before.is_none() && speed > 1. {
                before = Some(speed);
            }
        }
        if before.is_some() && z < seam_z - 0.8 && after.is_none() {
            after = Some(speed);
        }
        if z < seam_z - 2.5 {
            break;
        }
    }
    eprintln!(
        "6 cm seam drop, climbed from rest: {:.1} m/s in, {:.1} m/s out, seam air \
         ticks {seam_air}, min wheels down {min_contacts}",
        before.unwrap_or_default(),
        after.unwrap_or_default(),
    );
    assert!(
        after.unwrap_or_default() > 0.6 * before.unwrap_or_default(),
        "the seam stopped the kart: {:?} -> {:?}",
        before,
        after
    );
    assert!(
        seam_air < 24,
        "the seam threw it airborne: {seam_air} ticks"
    );
}

#[test]
fn two_karts_driven_into_each_other_collide_rather_than_pass_through() {
    // Host authority: both karts are dynamic bodies in the one world,
    // so Rapier resolves kart-into-kart hits itself. Drive one into the
    // other head-on; they must not end up inside each other. (What a
    // *client* predicts against a remote kart is a different question —
    // the client's world has no collider for it at all.)
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    ride(
        &mut v,
        &mut w,
        VehicleId(2),
        OwnerId(11),
        OccupantId(21),
        Vec3::new(0., 0.5, 2.),
        Quat::from_rotation_y(std::f32::consts::PI),
    );
    let at = |v: &VehiclesWorld, w: &PhysicsWorld, id: VehicleId| {
        v.snapshot(w)
            .vehicles
            .into_iter()
            .find(|s| s.id == id)
            .unwrap()
    };
    let mut min_gap = f32::MAX;
    for _ in 0..seconds(2.) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        drive(&mut v, OwnerId(11), OccupantId(21), Controls::default());
        let s = step(&mut v, &mut w);
        let (a, b) = (
            s.iter().find(|s| s.id == VehicleId(1)).unwrap(),
            s.iter().find(|s| s.id == VehicleId(2)).unwrap(),
        );
        let gap = (Vec3::from(a.transform.position) - Vec3::from(b.transform.position)).length();
        min_gap = min_gap.min(gap);
    }
    let (s1, s2) = (at(&v, &w, VehicleId(1)), at(&v, &w, VehicleId(2)));
    let (p1, p2) = (
        Vec3::from(s1.transform.position),
        Vec3::from(s2.transform.position),
    );
    let v1 = Vec3::from(s1.velocity);
    let v2 = Vec3::from(s2.velocity);
    eprintln!(
        "head-on at full throttle: closest {min_gap:?} m, ended {p1:?} vs {p2:?}, speeds {:?} / {:?}",
        v1.length(),
        v2.length()
    );
    assert!(
        min_gap > 2.,
        "the karts ended up {min_gap:?} m apart — they passed through"
    );
    assert!(
        (p2 - p1).length() > 2.,
        "the karts never separated after the hit"
    );
}

#[test]
fn a_kart_reversing_into_a_held_turn_stops_rather_than_plowing_on() {
    // The report after the crease fix: karts "sometimes slide without
    // grip when reversing and steering to turn around". From speed, pull
    // the throttle back and hold the strafe turn. V20's reversed engine
    // does next to nothing against the roll, and the free-rolling fronts
    // keep pushing: the kart plows forward for half a second (~2.5 m)
    // while the held steer yaws it the wrong way (+12.9° of heading on a
    // - turn), until the loaded rear tyre's friction circle saturates and
    // lets go — 72 wheel-ticks of slip, its stretch blown out to -58
    // against the other rear's -10. That's the slide. With the pack's
    // throttle_brakes, braking against the roll stops the kart in
    // 0.11 s and turns it where the driver points it instead (+1.1°
    // wrong way, -33.6° of heading at 1.5 s, 0.26 m of plow) — the
    // locking pedal tightens that stop well past the ~0.26 s the
    // pre-lock-up force measured. The loaded rear still lets go - 84
    // of the 720 wheel-ticks - but the hang pair's lighter gravity
    // transfers more load through the braking turn, and all of the
    // slide lands in the turnaround that follows the stop: the tyre's
    // stretch turns the kart where the driver points it instead of
    // carrying it forward. A brake-assist floor stays off the reversed
    // throttle on purpose: the floor would stretch the stop out and
    // let the held steer yaw the kart the wrong way before it ever
    // reversed (measured on the pre-lock-up force: 0.72 s against
    // 0.26 s from 6 m/s, 15.6° of wrong-way yaw; see tires.rs).
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 0.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    // Half a second of full throttle: the kart is at speed when the
    // driver pulls back and holds the turn.
    for _ in 0..seconds(0.5) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        step(&mut v, &mut w);
    }
    let start = step(&mut v, &mut w).remove(0);
    let start_fwd =
        Vec3::from(start.velocity).dot(Quat::from_array(start.transform.rotation) * Vec3::NEG_Z);
    let start_pos = Vec3::from(start.transform.position);
    let start_hdg = heading(&start.transform).to_degrees();
    let c = Controls {
        throttle: -1.,
        strafe: 1.,
        ..Default::default()
    };
    let mut slip_ticks = 0;
    let mut wrong_way = 0.;
    let mut plowed = 0.;
    let mut stopped_at = None;
    for tick in 0..seconds(1.5) {
        drive(&mut v, OwnerId(10), OccupantId(20), c);
        let s = step(&mut v, &mut w).remove(0);
        slip_ticks += s.wheel_tire.iter().filter(|t| t.slipping).count() as u32;
        let q = Quat::from_array(s.transform.rotation);
        let fwd = Vec3::from(s.velocity).dot(q * Vec3::NEG_Z);
        wrong_way = wrong_way.max(heading(&s.transform).to_degrees() - start_hdg);
        // The kart faces -Z: forward plow is its z going below the start.
        plowed = plowed.max(start_pos.z - Vec3::from(s.transform.position).z);
        if stopped_at.is_none() && fwd < 0. {
            stopped_at = Some(tick as f32 / 120.);
        }
    }
    let end = step(&mut v, &mut w).remove(0);
    let end_hdg = heading(&end.transform).to_degrees() - start_hdg;
    let total = seconds(1.5) * 4;
    let stopped = stopped_at.unwrap_or(seconds(1.5) as f32 / 120.);
    eprintln!(
        "reverse + held turn from {start_fwd:.1} m/s: reversing after {stopped:.2} s, \
         plowed {plowed:.2} m forward, yawed {wrong_way:.1}° the wrong way, \
         {slip_ticks}/{total} slipping wheel-ticks, heading {end_hdg:.1}° at 1.5 s"
    );
    assert!(
        start_fwd > 4.,
        "the maneuver never started at speed: {start_fwd:.1} m/s"
    );
    assert!(
        stopped < 0.4,
        "the kart plowed on for {stopped:.2} s before the brakes took hold"
    );
    assert!(plowed < 1.5, "the kart plowed {plowed:.2} m forward");
    assert!(
        wrong_way < 5.,
        "the held steer yawed it {wrong_way:.1}° the wrong way"
    );
    assert!(
        slip_ticks < 100,
        "the tyres let go for {slip_ticks} of {total} wheel-ticks"
    );
    assert!(
        end_hdg < -15.,
        "the kart barely turned around: {end_hdg:.1}° at 1.5 s"
    );
}

/// A kart at speed, the driver holding the turn (`steer` 1) or running
/// straight (`steer` 0) while braking or not: the drift's numbers.
/// Returns how far the kart yawed over the held turn, its speed at the
/// end, the hardest slip angle it ran, how many wheel-ticks the tyres
/// spent sliding, and the ground speed it carried into the maneuver.
fn held_turn(
    brake_force: f32,
    drift: Option<schema::Drift>,
    turn_at: f32,
    turn_secs: f32,
    brake: bool,
    steer: f32,
) -> (f32, f32, f32, u32, f32) {
    let mut pack = speedkart();
    pack.definitions
        .iter_mut()
        .find(|d| d.id == KART)
        .unwrap()
        .brake_force = brake_force;
    if let Some(drift) = drift {
        pack.definitions
            .iter_mut()
            .find(|d| d.id == KART)
            .unwrap()
            .drift = Some(drift);
    }
    let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    // Build speed in a straight line, then hold the turn (or run
    // straight on). Auto-return on, as the pack ships: the held key
    // turns every tick, so the steering holds with it.
    let mut start_hdg = None;
    let mut entry_speed = 0f32;
    let mut max_slip = 0f32;
    let mut slip_ticks = 0u32;
    for tick in 0..seconds(turn_at + turn_secs) {
        let mut c = Controls {
            throttle: 1.,
            strafe_steering_off: false,
            ..Default::default()
        };
        if tick >= seconds(turn_at) {
            c.strafe = steer;
            if brake {
                c.throttle = -1.;
            }
        }
        drive(&mut v, OwnerId(10), OccupantId(20), c);
        let s = step(&mut v, &mut w).remove(0);
        slip_ticks += s.wheel_tire.iter().filter(|t| t.slipping).count() as u32;
        if tick == seconds(turn_at) - 1 {
            start_hdg = Some(heading(&s.transform));
            entry_speed = Vec3::from(s.velocity).length();
        }
        if tick >= seconds(turn_at) {
            let vel = Vec3::from(s.velocity);
            if vel.length() > 1. {
                let f = Quat::from_array(s.transform.rotation) * Vec3::NEG_Z;
                let nose = (f - Vec3::Y * f.y).normalize();
                let in_plane = vel - Vec3::Y * vel.y;
                max_slip = max_slip.max(in_plane.normalize().angle_between(nose).to_degrees());
            }
        }
    }
    let end = step(&mut v, &mut w).remove(0);
    let yaw = heading(&end.transform).to_degrees() - start_hdg.unwrap().to_degrees();
    let speed = Vec3::from(end.velocity).length();
    eprintln!("{entry_speed:.1} m/s into the maneuver");
    (yaw, speed, max_slip, slip_ticks, entry_speed)
}

/// A kart at speed, the driver pressing the brake pedal (space) —
/// straight (`steer` 0) or into a held turn (`steer` 1), with or without
/// the pack's `brake_skid`: the pedal lock-up's numbers. Returns the
/// ground speed carried into the brake, the seconds the stop took from
/// there, the degrees it yawed over the braking, how many wheel-ticks
/// the wheels spent locked, and the speed it still carried half a second
/// in.
fn pedal_brake(skid: bool, steer: f32) -> (f32, f32, f32, u32, f32) {
    let mut pack = speedkart();
    if !skid {
        pack.definitions
            .iter_mut()
            .find(|d| d.id == KART)
            .unwrap()
            .brake_skid = None;
    }
    let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    // Build speed in a straight line, as the drift runs do.
    for _ in 0..seconds(4.5) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        step(&mut v, &mut w);
    }
    let start = step(&mut v, &mut w).remove(0);
    let entry = Vec3::from(start.velocity).length();
    let start_hdg = heading(&start.transform);
    let c = Controls {
        strafe: steer,
        brake: true,
        ..Default::default()
    };
    let mut locked = 0u32;
    let mut half = None;
    let mut stopped_at = None;
    for tick in 0..seconds(6.0) {
        drive(&mut v, OwnerId(10), OccupantId(20), c);
        let s = step(&mut v, &mut w).remove(0);
        locked += s.wheel_tire.iter().filter(|t| t.spin == 0.).count() as u32;
        let speed = Vec3::from(s.velocity).length();
        if half.is_none() && tick >= seconds(0.5) {
            half = Some(speed);
        }
        if stopped_at.is_none() && speed < 0.5 {
            stopped_at = Some(tick as f32 / 120.);
        }
    }
    let end = step(&mut v, &mut w).remove(0);
    let yaw = heading(&end.transform).to_degrees() - start_hdg.to_degrees();
    eprintln!(
        "{entry:.1} m/s into the pedal: stopped in {:.2} s, yawed {yaw:.1}°, \
         {locked} wheel-ticks locked, {:.1} m/s half a second in",
        stopped_at.unwrap_or(6.0),
        half.unwrap_or(0.0)
    );
    (
        entry,
        stopped_at.unwrap_or(6.0),
        yaw,
        locked,
        half.unwrap_or(0.0),
    )
}

/// A kart that has carried `accel` seconds of throttle, the driver then
/// holding one slowing control (`c`) with the pack's
/// `throttle_brake_share` set: the numbers of whatever that control
/// does. Returns the ground speed carried in, the forward speed half a
/// second on, the seconds the forward speed took to fall below half a
/// metre per second, how many wheel-ticks the wheels spent locked, and
/// how many the tyres spent slipping.
fn slowed_run(share: f32, accel: f32, c: Controls) -> (f32, f32, f32, u32, u32) {
    let mut pack = speedkart();
    pack.definitions
        .iter_mut()
        .find(|d| d.id == KART)
        .unwrap()
        .throttle_brake_share = Some(share);
    let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    for _ in 0..seconds(accel) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        step(&mut v, &mut w);
    }
    let start = step(&mut v, &mut w).remove(0);
    let entry = Vec3::from(start.velocity).length();
    let fwd0 = Vec3::from(start.velocity) / entry;
    let mut locked = 0u32;
    let mut slipped = 0u32;
    let mut half = None;
    let mut stopped_at = None;
    for tick in 0..seconds(6.0) {
        drive(&mut v, OwnerId(10), OccupantId(20), c);
        let s = step(&mut v, &mut w).remove(0);
        for t in &s.wheel_tire {
            locked += (t.spin == 0.) as u32;
            slipped += t.slipping as u32;
        }
        let fwd = Vec3::from(s.velocity).dot(fwd0);
        if half.is_none() && tick >= seconds(0.5) {
            half = Some(fwd);
        }
        if stopped_at.is_none() && fwd < 0.5 {
            stopped_at = Some(tick as f32 / 120.);
        }
    }
    (
        entry,
        half.unwrap_or(0.),
        stopped_at.unwrap_or(6.0),
        locked,
        slipped,
    )
}

/// A kart at speed, the driver pressing the brake pedal (space) —
/// straight (`steer` 0) or into a held turn (`steer` 1) — with the
/// pack's `brake_lock_seconds` winding the wheels to their lock: the
/// progressive lock-up's numbers. Returns the ground speed carried
/// into the brake, the seconds the first wheel took to reach spin 0,
/// the speed still carried half a second in, the seconds the stop took
/// from entry, the degrees it yawed over the braking, and how many
/// wheel-ticks the wheels spent locked.
fn lock_up(steer: f32, lock: Option<f32>) -> (f32, Option<f32>, f32, f32, f32, u32) {
    let mut pack = speedkart();
    pack.definitions
        .iter_mut()
        .find(|d| d.id == KART)
        .unwrap()
        .brake_lock_seconds = lock;
    let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    // Build speed in a straight line, as the drift runs do.
    for _ in 0..seconds(4.5) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        step(&mut v, &mut w);
    }
    let start = step(&mut v, &mut w).remove(0);
    let entry = Vec3::from(start.velocity).length();
    let start_hdg = heading(&start.transform);
    let c = Controls {
        strafe: steer,
        brake: true,
        ..Default::default()
    };
    let mut first_lock = None;
    let mut locked = 0u32;
    let mut half = None;
    let mut stopped_at = None;
    for tick in 0..seconds(6.0) {
        drive(&mut v, OwnerId(10), OccupantId(20), c);
        let s = step(&mut v, &mut w).remove(0);
        if first_lock.is_none() && s.wheel_tire.iter().any(|t| t.spin == 0.) {
            first_lock = Some(tick as f32 / 120.);
        }
        locked += s.wheel_tire.iter().filter(|t| t.spin == 0.).count() as u32;
        let speed = Vec3::from(s.velocity).length();
        if half.is_none() && tick >= seconds(0.5) {
            half = Some(speed);
        }
        if stopped_at.is_none() && speed < 0.5 {
            stopped_at = Some(tick as f32 / 120.);
        }
    }
    let end = step(&mut v, &mut w).remove(0);
    let yaw = heading(&end.transform).to_degrees() - start_hdg.to_degrees();
    (
        entry,
        first_lock,
        half.unwrap_or(0.),
        stopped_at.unwrap_or(6.0),
        yaw,
        locked,
    )
}

/// What a pedal's release mid-skid measured over the two seconds after
/// it: the speed carried into the release, the speed a true half
/// second after it, the average deceleration over that half second,
/// the metres carried, the degrees the heading turned (wrapped each
/// tick, so a drift's spin reads whole), the seconds until every
/// wound wheel's mark lifted — the unwind finished — and the seconds
/// until the kart's drift angle, heading against its velocity,
/// settled within 3° of straight while moving faster than 0.5 m/s,
/// None if it never did.
struct Release {
    entry: f32,
    half: f32,
    worst: f32,
    carried: f32,
    yaw: f32,
    unwound: Option<f32>,
    settled: Option<f32>,
}

/// A kart at speed, the driver braking into a skid — straight or into
/// a held turn — then letting go of the pedal mid-slide. With
/// `drive_away` the driver gets back on the throttle and off the turn
/// after the release, the playtest's shape; otherwise the hands stay
/// off and the slide runs its course.
fn released_mid_skid(steer: f32, drive_away: bool) -> Release {
    let mut pack = speedkart();
    pack.definitions
        .iter_mut()
        .find(|d| d.id == KART)
        .unwrap()
        .brake_lock_seconds = Some(0.5);
    let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), flat());
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    for _ in 0..seconds(4.5) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        step(&mut v, &mut w);
    }
    let braking = Controls {
        strafe: steer,
        brake: true,
        ..Default::default()
    };
    for _ in 0..seconds(1.0) {
        drive(&mut v, OwnerId(10), OccupantId(20), braking);
        step(&mut v, &mut w);
    }
    let release = step(&mut v, &mut w).remove(0);
    let entry = Vec3::from(release.velocity).length();
    let mut hdg = heading(&release.transform);
    let after = if drive_away {
        Controls {
            throttle: 1.,
            ..Default::default()
        }
    } else {
        Controls::default()
    };
    let mut half = 0.;
    let mut worst = 0.;
    let mut carried = 0.;
    let mut yaw = 0.;
    let mut unwound = None;
    let mut settled = None;
    for tick in 1..=seconds(2.0) {
        drive(&mut v, OwnerId(10), OccupantId(20), after);
        let s = step(&mut v, &mut w).remove(0);
        let speed = Vec3::from(s.velocity).length();
        if tick == 60 {
            half = speed;
            worst = (entry - speed) / 0.5;
        }
        carried += speed / 120.;
        let now = heading(&s.transform);
        let mut d = now - hdg;
        if d.abs() > std::f32::consts::PI {
            d -= d.signum() * 2. * std::f32::consts::PI;
        }
        yaw += d.to_degrees();
        hdg = now;
        if speed > 0.5 {
            let vel = Vec3::from(s.velocity);
            let vh = vel.x.atan2(-vel.z);
            if unwound.is_none() && s.wheel_tire.iter().all(|t| !t.pedal_skid) {
                unwound = Some(tick as f32 / 120.);
            }
            let mut drift = hdg - vh;
            if drift.abs() > std::f32::consts::PI {
                drift -= drift.signum() * 2. * std::f32::consts::PI;
            }
            if settled.is_none() && speed > 2. && drift.abs().to_degrees() < 3. {
                settled = Some(tick as f32 / 120.);
            }
        }
    }
    Release {
        entry,
        half,
        worst,
        carried,
        yaw,
        unwound,
        settled,
    }
}

#[test]
fn the_release_of_the_pedal_mid_skid_carries_the_karts_momentum() {
    // The playtest: holding the pedal into a skid and then letting go,
    // "the car seemingly comes to a stop like it lost its momentum and
    // inertia" — the `brake_skid`'s cap died with the pedal, and the
    // tyre's whole circle, worth some 100 m/s² at this pack's friction,
    // slammed the momentum away in a few ticks (measured before the
    // wound wheel's mark: 20.4 m/s into the release, 9.2 m/s a tenth
    // later — 112 m/s² over the first tenth). The mark carries the
    // soft pull past the release until the tyre rolls again, and the
    // unwind turns the wound wheels back up to their rolling speed at
    // the rate the lock wound them down: measured, a straight release
    // gives up 8.7 m/s² over the first half second — the cap's pull
    // with the drag on top — carrying 16.1 of its 20.4 m/s a half
    // second after and 26.4 m over the two seconds after it, its
    // mark lifting at 0.43 s as the wheels roll again; a held turn's
    // release carries 10.6 of its 15.6 m/s at 10.1 m/s² over the half
    // second, turning 111.6° as the slide runs its course hands-off,
    // its mark lifting at 0.40 s.
    let straight = released_mid_skid(0., false);
    let turned = released_mid_skid(1., false);
    assert!(
        straight.half > 15.,
        "the release killed the momentum: {:.1} m/s half a second after",
        straight.half
    );
    assert!(
        straight.worst < 20.,
        "the release still slams the circle's grip in: {:.1} m/s² over the \
         first half second",
        straight.worst
    );
    assert!(
        straight.carried > 15.,
        "the released kart barely travelled: {:.1} m over two seconds",
        straight.carried
    );
    assert!(
        turned.half > 10.,
        "the drift's release killed the momentum: {:.1} m/s half a second \
         after",
        turned.half
    );
    assert!(
        turned.worst < 25.,
        "the drift's release still slams: {:.1} m/s² over the first half \
         second",
        turned.worst
    );
    for (name, r) in [("straight", &straight), ("turned", &turned)] {
        let unwound = r.unwound.expect("the wound wheels never rolled again");
        assert!(
            unwound < 1.5,
            "the {name} release's wheels stayed wound {unwound:.1} s — the \
             unwind never finished"
        );
    }
    eprintln!(
        "straight: {:.1} m/s into the release, {:.1} m/s half a second after, \
         {:.1} m/s² over the first half second, {:.1} m carried, {:.1}° yawed, \
         unwound at {:.2} s, settled at {:?}; steered: {:.1} m/s in, {:.1} m/s \
         half a second after, {:.1} m/s², {:.1} m carried, {:.1}° yawed, \
         unwound at {:.2} s",
        straight.entry,
        straight.half,
        straight.worst,
        straight.carried,
        straight.yaw,
        straight.unwound.unwrap(),
        straight.settled.map_or(f32::NAN, |s| s),
        turned.entry,
        turned.half,
        turned.worst,
        turned.carried,
        turned.yaw,
        turned.unwound.unwrap(),
    );
}

#[test]
fn the_released_drift_settles_rather_than_spinning_on() {
    // The playtest's next round: the lock and the carry both worked,
    // but "after letting go, the car seems to go crazy like I set the
    // timescale to 2 so I can turn faster" — the wound wheels stayed
    // wound for the whole slide, because the cap's weak reaction
    // torque (some 375 N a wheel at this pack's skid friction) spun
    // them back up at only some 4 rad/s², and a locked tyre's stretch
    // integrates raw slip with no relaxation at all: the kart steered
    // on skis, its drift angle pinned at some -10° and its heading
    // turning on long after the pedal was gone. The unwind turns the
    // wheels back up at the rate the lock wound them down; measured
    // with the driver back on the throttle and off the turn, the
    // drift's release settles 0.19 s out — the drift angle converging
    // from -10.7° to within 3° of straight — where before it never
    // settled at all, the kart turns just 33.0° of heading over the
    // two seconds after, and the throttle drives it away: 16.5 m/s
    // and climbing by the half-second mark.
    let r = released_mid_skid(1., true);
    let settled = r.settled.expect("the released drift never settled");
    assert!(
        settled < 0.6,
        "the released drift kept turning: settled {:.2} s out",
        settled
    );
    assert!(
        r.yaw.abs() < 90.,
        "the released kart spun on: {:.1}° of heading over two seconds",
        r.yaw
    );
    assert!(
        r.half > 10.,
        "the release killed the momentum: {:.1} m/s half a second after",
        r.half
    );
    eprintln!(
        "drift's release, driver driving away: {:.1} m/s in, {:.1} m/s half \
         a second after, {:.1} m/s² over the first half second, settled \
         {:.2} s out, {:.1}° of heading over two seconds, {:.1} m carried",
        r.entry, r.half, r.worst, settled, r.yaw, r.carried
    );
}

#[test]
fn the_pedal_winds_the_wheels_to_their_lock_progressively() {
    // The playtest: every brake-attempt-to-drift failed — the pedal's
    // whole demand slammed every wheel to spin 0 in 0.108 s (25600 over
    // momentum), the skid never got a wind-up to ride, and the ask was
    // to "lock up the steering tires progressively like 0.5 seconds when
    // the space button is being held down to force the tires to skid
    // and for drifting". The wind-up's rate finishes the lock in the
    // pack's seconds from each wheel's own rolling speed: measured, the
    // first lock lands 0.583 s into a straight brake from 31.8 m/s where
    // the pedal's demand took 0.108 s, the kart still carrying 25.8 m/s
    // half a second in and easing off over 2.94 s — the skid's momentum
    // under a lock that winds instead of slams. Every wheel winds at its
    // own rolling speed, so front and rear reach the lock together and
    // the skid stays balanced. A held turn winds the same lock (0.592 s)
    // and runs the drift's shrunk lateral room under it: 172.7° of yaw
    // carrying 22.7 m/s half a second in, the momentum-carrying slide
    // the cap alone measured (169.7°) with the wind-up beneath it.
    let plain = lock_up(0., None);
    let wound = lock_up(0., Some(0.5));
    let turned = lock_up(1., Some(0.5));
    assert!(wound.0 > 20., "the run never reached speed: {:.1}", wound.0);
    assert!(
        plain.1.is_some_and(|s| s < 0.2),
        "the pedal's demand no longer slams the lock: {:?}",
        plain.1
    );
    assert!(
        wound.1.is_some_and(|s| (0.4..0.8).contains(&s)),
        "the lock-up no longer winds over about half a second: {:?}",
        wound.1
    );
    assert!(
        wound.2 > 20.,
        "the wind-up killed the momentum: {:.1} m/s half a second in",
        wound.2
    );
    assert!(
        wound.3 < 3.5,
        "the skid never settled: {:.2} s to halt",
        wound.3
    );
    assert!(
        turned.4.abs() > 15.,
        "the steered skid barely turned: {:.1}° of yaw",
        turned.4
    );
    assert!(
        turned.2 > 15.,
        "the held turn killed the momentum: {:.1} m/s half a second in",
        turned.2
    );
    eprintln!(
        "straight brake from {:.1} m/s: the pedal's demand locks in {:.3} s, \
         the 0.5 s wind-up in {:.3} s — {:.1} m/s half a second in, a halt in \
         {:.2} s, {} locked wheel-ticks; steered, the wind-up yaws {:.1}° \
         carrying {:.1} m/s half a second in",
        wound.0,
        plain.1.unwrap(),
        wound.1.unwrap(),
        wound.2,
        wound.3,
        wound.5,
        turned.4,
        turned.2
    );
}

#[test]
fn the_pedal_brake_skids_on_carrying_the_karts_momentum_above_its_speed() {
    // The playtest: "the brake feels way too intense... while the wheels
    // should lock, if the speedkart is going too fast, it should just
    // cause the wheels to start skidding, not stop the speedkart
    // immediately basically carry the inertia and momentum."
    //
    // The lock alone (brake_skid off) is that yard-long stop: 25600
    // saturates the whole 6.67 circle on every wheel, the wheels wind
    // down to their lock inside the third of a second it takes the kart
    // to halt from 31.8 m/s, and the skid never gets a word in. The
    // pack's brake_skid (min_speed 10, friction 0.5) caps the pedal's
    // braking force above the floor at 0.5 of the wheel's load instead
    // of the tyre's whole circle: the kart skids on carrying its
    // momentum — still doing 25.7 m/s half a second in, 2.28 s to a
    // halt — the wheels winding down to their lock inside the quarter
    // second, the squeal and the streaks riding spin 0, and the
    // steering's share of the circle untouched, until the floor lifts
    // the cap near a stop and the lock settles it crisply. A first cap
    // of 1.5 stretched the stop to 0.87 s and drew the next round's
    // "the breaks feel too intense ... the brakes or deceleration
    // shouldnt stop the car immediately", which is why the cap rides
    // at 0.5.
    let plain = pedal_brake(false, 0.);
    let skid = pedal_brake(true, 0.);
    assert!(plain.0 > 20., "the run never reached speed: {:.1}", plain.0);
    assert!(
        plain.1 < 0.5,
        "the lock alone no longer stops crisply: {:.2} s",
        plain.1
    );
    assert!(
        skid.0 > 20.,
        "the skid run never reached the cap's floor: {:.1}",
        skid.0
    );
    assert!(
        skid.1 > 2.0 * plain.1,
        "the skid stopped in {:.2} s against the lock's {:.2} s",
        skid.1,
        plain.1
    );
    assert!(
        skid.4 > 5.,
        "half a second into the brake the kart still carried only {:.1} m/s",
        skid.4
    );
    assert!(
        skid.1 < 3.,
        "the cap never lifted near a stop: {:.2} s to halt",
        skid.1
    );
    // The wheels lock inside the quarter second and stay locked through
    // the skid: the streaks and the squeal read spin 0.
    let ticks = seconds(6.0) as u32 * 4;
    assert!(
        skid.3 > ticks / 2,
        "the wheels unlocked for much of the skid: {} of {ticks} ticks",
        skid.3
    );
    // A skidding kart still steers: the cap touches the force along the
    // tyre alone, so the held turn yaws it round the skid...
    let turned = pedal_brake(true, 1.);
    assert!(
        turned.2.abs() > 15.,
        "the skidding kart barely steered: {:.1}° of yaw",
        turned.2
    );
    // ...measured: the same held turn without the cap stops the kart in
    // 0.64 s yawing 14.4° — its speed gone before the turn can bite —
    // while the capped one rolls on for 1.68 s and the held steer, on
    // the drift's shrunk lateral room, yaws it 169.7° round: a full
    // momentum-carrying slide, the cap holding the force along the tyre
    // alone.
    // ...where the reversed throttle never lands: a held turn keeps its
    // crisp stop (the reverse-turn test's business), and rolled straight
    // the pack's `throttle_brake_share` eases the kart off instead (its
    // own test below) — neither ever sets the pedal.
    eprintln!(
        "lock alone: {:.1} m/s to a halt in {:.2} s; with the skid: {:.2} s, \
         {:.1} m/s half a second in; steered through the skid: {:.1}°",
        plain.0, plain.1, skid.1, skid.4, turned.2
    );
}

#[test]
fn a_straight_reversed_throttle_decelerates_while_a_held_turn_stops_crisp() {
    // The playtest: "braking and decelerating feel the same... braking
    // should try to lock the wheels... decelerate just tries to slow
    // the car down without wheel locking" — and the decelerate key is
    // S, the reversed throttle against the roll. Measured, the two were
    // backwards from that ask: the reversed throttle against the roll
    // was the hardest brake in the game — 68.8 m/s², 31.8 m/s to a halt
    // in 0.34 s and straight into reverse, the kart's momentum dead on
    // the floor — while the pedal's locked skid was the one that
    // carried 25.7 m/s half a second in. The share decouples them:
    // rolled straight, the reversed throttle's brake pulls with the
    // pack's share of brake_force — 25600 × 0.05, the very product
    // 12800 × 0.1 was when the share was tuned (0.05 is exactly half
    // of 0.1 in binary, the force having doubled for the sooner lock)
    // — a casual 10.0 m/s², about twice the coasting's 5.4, the stop
    // easing off over 2.92 s still carrying 26.8 m/s half a second on,
    // and not one wheel-tick locked or slipped: the decelerator never
    // touches the wheels' roll. A held turn keeps the whole force —
    // the crisp stop-and-turn the reversed throttle exists for, the
    // share never reaching past the straight — and the pedal never
    // lands in the share's branch at all: its lock-up skid measures
    // the same stop and lock with the share set.
    let (entry, half, stopped, locked, slipped) = slowed_run(
        0.05,
        4.5,
        Controls {
            throttle: -1.,
            ..Default::default()
        },
    );
    let decel = (entry - half) / 0.5;
    eprintln!(
        "straight reversed throttle from {entry:.1} m/s: {decel:.1} m/s², \
         a halt in {stopped:.2} s carrying {half:.1} m/s half a second in, \
         {locked} locked + {slipped} slipped wheel-ticks",
    );
    assert!(entry > 30., "the run never reached speed: {entry:.1} m/s");
    assert!(
        (9.0..11.0).contains(&decel),
        "the straight deceleration measures {decel:.1} m/s², off the swept 10.0"
    );
    assert!(
        (2.5..3.4).contains(&stopped),
        "the straight stop took {stopped:.2} s, off the swept 2.92"
    );
    assert!(
        half > 25.,
        "the deceleration killed the momentum: {half:.1} m/s half a second in"
    );
    assert_eq!(locked, 0, "the decelerator locked its wheels");
    assert_eq!(slipped, 0, "the decelerator slipped its wheels");
    // A held turn from the maneuver's own speed keeps the crisp stop:
    // the share is the straight's alone.
    let (entry, _, stopped, _, _) = slowed_run(
        0.05,
        0.5,
        Controls {
            throttle: -1.,
            strafe: 1.,
            ..Default::default()
        },
    );
    eprintln!("held turn from {entry:.1} m/s: a halt in {stopped:.2} s");
    assert!(
        entry > 4.,
        "the maneuver never started at speed: {entry:.1} m/s"
    );
    assert!(
        stopped < 0.4,
        "the share bled into the held turn: {stopped:.2} s to a halt"
    );
    // The pedal keeps its lock-up skid with the share set: same 2.28 s
    // stop, same locked wheels, same momentum carried.
    let (entry, half, stopped, locked, _) = slowed_run(
        0.05,
        4.5,
        Controls {
            brake: true,
            ..Default::default()
        },
    );
    eprintln!(
        "pedal from {entry:.1} m/s with the share set: a halt in {stopped:.2} s, \
         {half:.1} m/s half a second in, {locked} locked wheel-ticks",
    );
    assert!(
        (2.0..2.6).contains(&stopped),
        "the pedal's skid moved off its 2.28 s: {stopped:.2} s"
    );
    assert!(
        locked > 2000,
        "the pedal no longer locks: {locked} wheel-ticks"
    );
    assert!(
        half > 24.,
        "the pedal's skid lost its momentum: {half:.1} m/s"
    );
}

#[test]
fn a_kart_braking_into_a_fast_turn_drifts_rather_than_stopping_straight() {
    // The ask: "I can't seem to be able to drift when I brake the car
    // when going in high speeds. It feels like the brake is too strong
    // or something so I can't really drift." Measured on v20: braking
    // from top speed decays speed at ~16 m/s² — under a second to drop
    // below any drift's window — and the friction circle never reaches
    // its edge, so a braked turn is bit for bit a straight stop: no
    // slide, no drift, the kart pointing where it started to brake.
    // With drift, a braked turn above the drift speed backs the brake's
    // demand off to the pack's share and shrinks the tyre's lateral
    // room by it: the kart keeps its speed in the drift window, the
    // steering runs the forces past the shrunk edge, and one long
    // steered slide follows — streaks, dust and squeal all ride it.
    // The sweep below is the tuning record; the shipped numbers are
    // pinned after.
    // The sweep ran at the 3200 the pack carried when it was tuned: the
    // drift's braking is brake_force times the share, and the shipping
    // 25600 * 1/32 reproduces every swept torque exactly (the share
    // test below pins that bit for bit).
    let sweep = |min_speed: f32, grip: f32| {
        let (yaw, speed, slip, ticks, entry) = held_turn(
            3200.,
            Some(schema::Drift {
                min_speed,
                grip,
                brake: None,
            }),
            4.5,
            2.0,
            true,
            1.,
        );
        eprintln!(
            "brake turn min_speed {min_speed} grip {grip}: {entry:.1} m/s in, \
             yawed {yaw:6.1}°, {speed:4.1} m/s out, max slip {slip:4.1}°, \
             {ticks}/960 slipping wheel-ticks"
        );
    };
    sweep(20., 0.45); // the first shipped pair: the window shuts before the slide builds
    sweep(20., 0.3);
    sweep(16., 0.45);
    sweep(18., 0.4);
    sweep(16., 0.3); // the first winner, then reported still hard to catch: its
    // slide scrubbed the kart to 8.1 m/s, v20's braking speed, so the
    // drift read as a stop
    sweep(14., 0.3); // a lower floor opens the window earlier, into the braking
    // before the turn: the slide builds on the way in (385 ticks) but
    // the kart carries 12.3 m/s, less than the 16 floor's 16.3
    sweep(16., 0.25); // the winner: the slide runs on and the speed carries
    sweep(16., 0.2); // too slack: the kart barely turns (88°) and barely brakes
    let (yaw, speed, slip, ticks, entry) = held_turn(3200., None, 4.5, 2.0, true, 1.);
    eprintln!(
        "brake turn v20:      {entry:.1} m/s in, yawed {yaw:6.1}°, {speed:4.1} m/s out, \
         max slip {slip:4.1}°, {ticks}/960 slipping wheel-ticks"
    );

    // The shipped drift (min_speed 10, grip 0.25, the pack's numbers):
    // a braking turn from top speed slides where v20 stopped straight —
    // the tyres let go 0.17 s into the maneuver and spend 440 slipping
    // wheel-ticks against the no-drift run's 61 (the hang pair's lighter
    // gravity transfers more load through the braking turn, so even the
    // no-drift run lets one tyre go, where the old kart's slipped 0) —
    // but the slide stays steered (2.6° of slip angle, no spin), the kart
    // turns where v20's braking only pointed (108.6° against 48.1°), and
    // it carries 16.3 m/s out of the turn where v20's brakes left 8.7:
    // the drift runs on instead of scrubbing the kart to a stop, the
    // slide the playtest asked for. The pack's 6.0/12.0 skid ramp sees it
    // too — |velocity · axle| peaks near 8.4, strength 0.39 over 166 of
    // the turn's ticks — so the squeal, dust and streaks all ride it.
    let drift = held_turn(
        25600.,
        Some(schema::Drift {
            min_speed: 10.,
            grip: 0.25,
            brake: Some(0.03125),
        }),
        4.5,
        2.0,
        true,
        1.,
    );
    // The no-drift contrast stays at the 3200 the sweep and its quoted
    // numbers ran at; the drift run above is bit for bit that force's
    // (the share test below pins it - the floor's drop from 16 to 10
    // leaves the measured slide untouched, the kart never falling below
    // 16 inside the window), so every number quoted here holds.
    let v20 = held_turn(3200., None, 4.5, 2.0, true, 1.);
    eprintln!(
        "shipped drift: {}/960 slipping wheel-ticks vs v20's {}",
        drift.3, v20.3
    );
    assert!(drift.3 > v20.3, "the shipped drift never slid");
    assert!(drift.2 < 75., "the drift spun out at {:.1}°", drift.2);
    assert!(
        drift.1 > v20.1 + 0.5,
        "the drift carried no more speed than v20's brake: {:.1} vs {:.1}",
        drift.1,
        v20.1
    );
    assert!(drift.0.abs() > 90., "the drift stopped turning the kart");
    assert!(
        drift.0.abs() > v20.0.abs(),
        "the drift turned the kart less than v20's braking did"
    );
}

#[test]
fn drift_only_reaches_into_a_braking_turn_above_its_speed() {
    // The drift is a braking mechanic, and everywhere else the tyres
    // must hold v20's ellipse bit for bit, or the assist would reach
    // into ordinary driving. Three windows, each the same run with and
    // without the section traced to the same bits: a braked turn below
    // the drift speed, a straight brake from top speed (no steering:
    // the brake keeps its whole strength), and a held throttle turn
    // from top speed (the throttle keeps v20's circle whole).
    let drift = || {
        Some(schema::Drift {
            min_speed: 10.,
            grip: 0.25,
            brake: Some(0.03125),
        })
    };
    let same = |a: (f32, f32, f32, u32, f32), b: (f32, f32, f32, u32, f32), what: &str| {
        assert_eq!(
            (a.0, a.1, a.2, a.3),
            (b.0, b.1, b.2, b.3),
            "drift reached into {what}"
        );
    };
    let slow = held_turn(25600., drift(), 0.75, 1.5, true, 1.);
    same(
        slow,
        held_turn(25600., None, 0.75, 1.5, true, 1.),
        "a braked turn below its speed",
    );
    let straight = held_turn(25600., drift(), 4.5, 1.5, true, 0.);
    same(
        straight,
        held_turn(25600., None, 4.5, 1.5, true, 0.),
        "a straight brake from speed",
    );
    let turned = held_turn(25600., drift(), 4.5, 1.5, false, 1.);
    same(
        turned,
        held_turn(25600., None, 4.5, 1.5, false, 1.),
        "a throttle turn from speed",
    );
    eprintln!(
        "below speed, braking straight, and on the throttle: yawed {:.1}° with and \
         without the section, bit for bit",
        slow.0
    );
}

#[test]
fn the_drift_brake_share_reproduces_the_tuned_drift_bit_for_bit() {
    // The pedal-lock retune raised brake_force 3200 -> 12800 so a
    // straight brake saturates the tyres' grip and locks the wheels
    // (measured: 0.33 s of stop from 31.8 m/s against 3200's
    // grip-limited 1.16 s, spin reaching 0), and the next playtest's
    // sooner lock doubled it to 25600 - but the drift's braking is
    // brake_force times the drift's share, and the shipping pair
    // 25600 * 1/32 = 800 still reproduces 3200 * 0.25 = 800 exactly
    // in binary floating point, every quotient and share a power of
    // two over the same dt. The floor's drop 16 -> 10 leaves the
    // measured slide untouched - the kart never falls below 16 m/s
    // inside the window, the drift staying live throughout - and the
    // drift's lateral room never moved (grip 0.25 either way), so the
    // tuned braking turn at the shipping numbers must come out bit
    // for bit the swept one.
    let swept = held_turn(
        3200.,
        Some(schema::Drift {
            min_speed: 16.,
            grip: 0.25,
            brake: None,
        }),
        4.5,
        2.0,
        true,
        1.,
    );
    let shipped = held_turn(
        25600.,
        Some(schema::Drift {
            min_speed: 10.,
            grip: 0.25,
            brake: Some(0.03125),
        }),
        4.5,
        2.0,
        true,
        1.,
    );
    assert_eq!(swept, shipped, "the brake share moved the drift");
    eprintln!(
        "drift at the shipping force: {}/960 slipping wheel-ticks, {:?} \
         bit for bit the swept run",
        shipped.3, shipped
    );
}

#[test]
fn a_kart_climbing_a_steep_face_keeps_its_suspension_off_the_bumps() {
    // The report after the crease fix: going up ramps the suspension
    // felt too weak, the kart unable to keep itself lifted, and steep
    // but climbable faces and loops turned hard to drive. The rebound
    // was the cause: the rebound phase subtracts wheel load while the
    // springs extend, which is constant under acceleration and
    // climbing. At the compression damping's 900 that subtraction
    // out-pushed the springs, collapsing every one to full bottom-out
    // during the run-up: dead suspension with no travel, and the
    // steering tyres unloading until their friction circle let go. The
    // pack's 450 soaks the crease (test above) and keeps the travel:
    // full throttle up a 25 degree face, the grounded front springs in
    // the last two seconds average well off the bumps and bottom out
    // only in the flat-to-face transition.
    let a = 25f32.to_radians();
    let (mut v, mut w) = (VehiclesWorld::new(speedkart()).unwrap(), ramp(a, 90.));
    ride(
        &mut v,
        &mut w,
        VehicleId(1),
        OwnerId(10),
        OccupantId(20),
        Vec3::new(0., 0.5, 8.),
        Quat::IDENTITY,
    );
    settle(&mut v, &mut w, 1.5);
    let mut front_ext = 0f64;
    let mut front_ticks = 0u32;
    let mut bottomed = 0u32;
    let mut crossed = false;
    for tick in 0..seconds(4.) {
        drive(&mut v, OwnerId(10), OccupantId(20), throttle());
        let s = step(&mut v, &mut w).remove(0);
        let p = Vec3::from(s.transform.position);
        if p.z < 0. {
            crossed = true;
        }
        if crossed && p.z < 0.5 && tick >= seconds(2.) {
            for (i, (c, e)) in s.wheel_contact.iter().zip(&s.wheel_suspension).enumerate() {
                if !*c || i >= 2 {
                    continue;
                }
                front_ticks += 1;
                front_ext += *e as f64;
                bottomed += (*e < 0.01) as u32;
            }
        }
    }
    let avg = front_ext / front_ticks.max(1) as f64;
    let bottomed_pct = bottomed as f64 / front_ticks.max(1) as f64 * 100.;
    eprintln!(
        "25° face, full throttle: the front springs average {avg:.3} m of their \
         0.35 m rest, bottomed out {bottomed_pct:.0}% of grounded ticks"
    );
    assert!(
        avg > 0.2,
        "the springs collapsed to {avg:.3} m — the rebound is killing the travel"
    );
    assert!(
        bottomed_pct < 50.,
        "the front springs bottomed out {bottomed_pct:.0}% of the climb"
    );
}

/// A resolver naming every wheel hit `dirt` — the surface kind a grip
/// row prices. The hit's physics and identity are not the question: the
/// row's share for the kind the resolver names is.
struct Dirt;
impl SurfaceResolver for Dirt {
    fn kind(
        &self,
        _world: &PhysicsWorld,
        _collider: ColliderHandle,
        _triangle: u32,
    ) -> Option<&str> {
        Some("dirt")
    }
}

#[test]
fn a_surface_grip_row_prices_the_ground_under_the_wheels() {
    // The row is a share of the tyre's friction by the surface kind a
    // map names: on ground worth half of v20's grip, the same steering
    // demand runs past the shrunk edge sooner — round a held turn the
    // tyres slip where v20's hold — yet the kart still turns on dirt:
    // it keeps its control. The share needs a resolver naming the
    // ground's kind — with none, the row never comes into it, and the
    // kart holds v20's line bit for bit, row or no row.
    let dirt = Dirt;
    let half: std::collections::BTreeMap<String, f32> =
        [("*".to_string(), 0.5)].into_iter().collect();
    let grass: std::collections::BTreeMap<String, f32> =
        [("grass".to_string(), 0.5)].into_iter().collect();
    let turn = |row: Option<std::collections::BTreeMap<String, f32>>,
                resolver: Option<&dyn SurfaceResolver>|
     -> (f32, f32, f32, u32) {
        let mut pack = speedkart();
        pack.definitions
            .iter_mut()
            .find(|d| d.id == KART)
            .unwrap()
            .surface_grip = row;
        let (mut v, mut w) = (VehiclesWorld::new(pack).unwrap(), flat());
        ride(
            &mut v,
            &mut w,
            VehicleId(1),
            OwnerId(10),
            OccupantId(20),
            Vec3::new(0., 0.5, 8.),
            Quat::IDENTITY,
        );
        settle(&mut v, &mut w, 1.5);
        // Build speed in a straight line, then hold the turn. The held
        // key turns every tick, so the steering holds with it, as the
        // pack ships.
        let mut start_hdg = None;
        let mut end_hdg = None;
        let mut end_speed = 0f32;
        let mut max_slip = 0f32;
        let mut slip_ticks = 0u32;
        for tick in 0..seconds(3.0) {
            let mut c = Controls {
                throttle: 1.,
                strafe_steering_off: false,
                ..Default::default()
            };
            if tick >= seconds(1.5) {
                c.strafe = 1.;
            }
            drive(&mut v, OwnerId(10), OccupantId(20), c);
            let s = step_resolved(&mut v, &mut w, resolver).remove(0);
            slip_ticks += s.wheel_tire.iter().filter(|t| t.slipping).count() as u32;
            if tick == seconds(1.5) - 1 {
                start_hdg = Some(heading(&s.transform));
            }
            if tick >= seconds(1.5) {
                let vel = Vec3::from(s.velocity);
                if vel.length() > 1. {
                    let f = Quat::from_array(s.transform.rotation) * Vec3::NEG_Z;
                    let nose = (f - Vec3::Y * f.y).normalize();
                    let in_plane = vel - Vec3::Y * vel.y;
                    max_slip = max_slip.max(in_plane.normalize().angle_between(nose).to_degrees());
                }
            }
            if tick == seconds(3.0) - 1 {
                end_hdg = Some(heading(&s.transform));
                end_speed = Vec3::from(s.velocity).length();
            }
        }
        let yaw = end_hdg.unwrap().to_degrees() - start_hdg.unwrap().to_degrees();
        (yaw, end_speed, max_slip, slip_ticks)
    };
    // v20: no row, no resolver.
    let baseline = turn(None, None);
    // The row prices every kind at half of v20's grip: the same turn
    // runs the tyres past their shrunk edge — they slip where v20's
    // hold — yet the kart still turns: it keeps its control.
    let priced = turn(Some(half.clone()), Some(&dirt));
    // No resolver: the row never comes into it — v20's line, bit for
    // bit, row or no row.
    let row_alone = turn(Some(half), None);
    // A row naming only kinds the resolver never names, and no `*`:
    // the ground holds v20's whole circle.
    let other = turn(Some(grass), Some(&dirt));
    eprintln!(
        "held turn: v20 turns {:+.1}° at {:.1} m/s, slips {:.1}° over {} tyre-ticks; \
         dirt at 0.5: {:+.1}° at {:.1} m/s, {:.1}° over {}; \
         row without resolver: {:+.1}°; an unpriced kind: {:+.1}°",
        baseline.0,
        baseline.1,
        baseline.2,
        baseline.3,
        priced.0,
        priced.1,
        priced.2,
        priced.3,
        row_alone.0,
        other.0
    );
    assert!(
        priced.3 > baseline.3,
        "half the grip should slip more often"
    );
    assert!(
        priced.0 > 45.,
        "the kart on dirt still turns — it keeps its control"
    );
    assert_eq!(
        row_alone.0, baseline.0,
        "a row without a resolver changes no bits"
    );
    assert_eq!(row_alone.1, baseline.1);
    assert_eq!(row_alone.2, baseline.2);
    assert_eq!(row_alone.3, baseline.3);
    assert_eq!(other.0, baseline.0, "an unpriced kind holds v20");
    assert_eq!(other.1, baseline.1);
    assert_eq!(other.2, baseline.2);
    assert_eq!(other.3, baseline.3);
}

/// A steep incline faceted like a ModTer rock face: `count` flat
/// facets, each tilted `bump` above or below the mean `slope`, meeting
/// at sharp convex creases — wedge bricks laid up a hill. Facet `i`
/// spans `depth` metres along Z, its nose at the crease before it.
fn facets(slope: f32, depth: f32, count: usize, bump: f32) -> PhysicsWorld {
    let mut w = flat();
    let mut nose = Vec3::new(0., 0., 0.);
    for i in 0..count {
        let a = slope + if i % 2 == 0 { bump } else { -bump };
        let len = depth / a.cos();
        // The facet's nose (its top's front edge) sits at `nose`; the
        // slab hangs 0.5 below its top face, tilted by `a`.
        let t = Quat::from_rotation_x(a);
        let pose = Pose::from_parts(nose - t * Vec3::new(0., 0.5, len / 2.), t);
        w.insert(
            RigidBodyBuilder::fixed().pose(pose),
            ColliderBuilder::cuboid(20., 0.5, len / 2.),
        );
        // The next facet's nose: along this facet's face, `depth` in Z.
        nose += Vec3::new(0., depth * a.tan(), -depth);
    }
    w
}

#[test]
fn a_kart_climbing_a_faceted_face_does_not_catch_on_its_creases() {
    // The catch report: karts catching and sticking on sharp brick
    // geometry — ModTer-style rock faces, steep faceted inclines. A
    // faceted hill at brick scale, the shipped pack at full throttle
    // from two run-ups. The strut's damper read the body's velocity
    // along `up`; on a face that misreads the climb as extension, and
    // the rebound unloaded the strut mid-face — the kart stuck to the
    // creases it should roll over, crossing the nose at 4.5 m/s from a
    // 16 m run-up where it carries 12.6. The damper reads the hit
    // plane's rate now, and the climb holds at any rebound.
    for run_up in [10., 16.] {
        let mut w = facets(40f32.to_radians(), 2.0, 8, 10f32.to_radians());
        let mut v = VehiclesWorld::new(speedkart()).unwrap();
        ride(
            &mut v,
            &mut w,
            VehicleId(1),
            OwnerId(10),
            OccupantId(20),
            Vec3::new(0., 0.6, run_up),
            Quat::IDENTITY,
        );
        settle(&mut v, &mut w, 1.);
        let mut entry = 0.;
        let mut entered = false;
        let mut low = 0.;
        let mut worst_stall = 0.;
        for _ in 0..seconds(4.) {
            drive(&mut v, OwnerId(10), OccupantId(20), throttle());
            let s = step(&mut v, &mut w).remove(0);
            let speed = Vec3::from(s.velocity).length();
            if !entered && Vec3::from(s.transform.position).z < 0. {
                entered = true;
                entry = speed;
            }
            if entered {
                if speed < 0.5 {
                    low += 1. / 120.;
                    worst_stall = worst_stall.max(low);
                } else {
                    low = 0.;
                }
            }
        }
        assert!(
            entry >= 8.,
            "run-up {run_up} m: the face took the kart at {entry:.1} m/s —              caught on its creases"
        );
        assert!(
            worst_stall < 0.5,
            "run-up {run_up} m: stalled {worst_stall:.2} s against the face"
        );
    }
}
