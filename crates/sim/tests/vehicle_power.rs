//! V21's `setVehiclePowered` only cuts wheel torque, so a vehicle with its
//! engine off must not accelerate or reverse — but its brake and all
//! steering (strafe keys or mouse) stay live. The engine used to zero the
//! driver's strafe input along with the throttle, which froze the wheels
//! under a held turn key whenever strafe steering was on. This plays the
//! whole chain headlessly on the made-up test car: a script Add-On toggles
//! the power through the same `set_vehicle_power` operation V21's gamemodes
//! call, the driver's steering prefs go in as their client sends them, and
//! the session steps the mounted driver against the car. No game content.
use bri_package::packages::{PackageEntry, PackageSet, Side};
use bri_package_runtime::Catalog;
use bri_sim::{
    player::MoveInput,
    session::{Command, PackageArg, PackageCommand, Session, VehiclePose},
    simulation::Simulation,
};
use bri_world::{Brick, ContentRef, VehicleSpawn, World};
use glam::Vec3;
use rapier3d::prelude::*;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::Arc,
    sync::atomic::{AtomicUsize, Ordering},
};

mod common;
use common::{Fixture, Vehicle};

/// A temp root for the made-up package, removed when the test ends.
struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The power-toggle Add-On: one command that flips a vehicle's engine
/// through the physics operation, exactly as a V21 minigame would.
fn power_catalog() -> Arc<Catalog> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = Root(std::env::temp_dir().join(format!(
        "bri-vehicle-power-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )));
    let dir = root.0.join("power_probe");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = json!({
        "schema_version": 1, "id": "power_probe", "version": "1.0.0", "api": 1,
        "name": "power_probe", "license": "CC0-1.0",
        "capabilities": ["physics"],
        "provides": [
            { "kind": "behaviour", "id": "power_probe:behaviour/main", "file": "behaviour.json" },
            { "kind": "script", "id": "power_probe:script/main", "file": "main.rhai" }
        ]
    });
    std::fs::write(dir.join("package.json"), manifest.to_string()).unwrap();
    let behaviour = json!({
        "schema_version": 1,
        "script": "main.rhai",
        "commands": [{ "name": "power", "args": ["int", "bool"] }]
    });
    std::fs::write(dir.join("behaviour.json"), behaviour.to_string()).unwrap();
    std::fs::write(
        dir.join("main.rhai"),
        "fn cmd_power(p, vehicle, on) { set_vehicle_power(vehicle, on); }\n",
    )
    .unwrap();
    let set = PackageSet {
        schema_version: 1,
        packages: vec![PackageEntry {
            id: "power_probe".into(),
            version: "1.0.0".into(),
            side: Side::Server,
            dir: "power_probe".into(),
            role: None,
        }],
    };
    Arc::new(Catalog::load(&root.0, &set, true).unwrap_or_else(|e| panic!("{e:#?}")))
}

fn ground() -> ColliderBuilder {
    ColliderBuilder::cuboid(200.0, 0.5, 200.0).translation(Vector::new(0.0, -0.5, 0.0))
}

/// A session with the made-up car on its spawn brick 12 ahead of the
/// driver-to-be, and the power-toggle Add-On installed.
fn session(f: &Fixture) -> anyhow::Result<(Session, u64)> {
    let car = f.vehicle(Vehicle::Car);
    let mut world = World::new(
        "VehiclePower".into(),
        "test".into(),
        vec![[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]],
    );
    let mut brick = Brick::new(
        ContentRef::Resolved(f.vehicle_spawn_brick().into()),
        [0.0, 0.1, -12.0],
        0,
    );
    brick.vehicle = Some(Box::new(VehicleSpawn {
        vehicle: ContentRef::Resolved(car.into()),
        recolor: true,
        team: None,
    }));
    world.bricks.insert(1, brick);
    world.next_brick_id = 2;
    let mut s = Session::new(Simulation::new(world, f.bricks(), vec![ground()])?);
    s.set_weapon_pack(f.weapons.clone())?;
    s.set_vehicle_pack(f.vehicles(), Vec::new())?;
    s.set_spawn_points(vec![Vec3::new(0.0, 0.05, 0.0)])?;
    s.install_packages(power_catalog(), None)?;
    let owner = s.join("Driver".into(), Vec3::new(0.0, 0.05, 0.0), true)?;
    Ok((s, owner))
}

/// The pose of `vehicle`, or a panic naming the ones there are.
fn pose_of(s: &Session, vehicle: u64) -> VehiclePose {
    s.vehicle_poses()
        .into_iter()
        .find(|p| p.id == vehicle)
        .unwrap_or_else(|| panic!("no pose for vehicle {vehicle}"))
}

/// Feed the driver's move for `ticks`, stepping the session each tick.
fn feed(s: &mut Session, owner: u64, input: MoveInput, ticks: usize) {
    for _ in 0..ticks {
        s.movement(owner, common::move_sequence(s), input).unwrap();
        s.step().unwrap();
    }
}

/// Run the Add-On's power command: the script flips the vehicle's engine
/// through the physics operation, as a V21 minigame does.
fn power(s: &mut Session, owner: u64, sequence: &mut u64, car: u64, on: bool) {
    *sequence += 1;
    s.command(
        owner,
        *sequence,
        Command::Package(PackageCommand {
            package: "power_probe".into(),
            command: "power".into(),
            args: vec![PackageArg::Int(car as i64), PackageArg::Bool(on)],
        }),
    )
    .unwrap_or_else(|e| panic!("power {on}: {e:#}"));
}

#[test]
fn a_powered_off_vehicle_takes_no_throttle_but_still_steers_and_drives_again_when_powered_on() {
    let f = Fixture::synthetic();
    let (mut s, owner) = session(&f).unwrap();
    let mut sequence = 0;
    // Let the car settle on its brick, then hop onto it the way the driving
    // regression does: walk forward, tapping jump.
    feed(&mut s, owner, MoveInput::default(), 120);
    let infos = s.vehicle_infos();
    assert_eq!(infos.len(), 1, "the spawn brick produced its car");
    let car = infos[0].id;
    for i in 0..60 {
        feed(
            &mut s,
            owner,
            MoveInput {
                forward: 1.0,
                jump: i % 3 == 0,
                ..Default::default()
            },
            10,
        );
        if s.mounted(owner).is_some() {
            break;
        }
    }
    let (mounted, seat) = s.mounted(owner).expect("walked to the car and mounted");
    assert_eq!((mounted, seat), (car, 0));
    let start = Vec3::from(pose_of(&s, car).position);

    // The driver turns strafe steering on, as their client sends it, and the
    // Add-On switches the engine off through the physics operation.
    sequence += 1;
    s.command(
        owner,
        sequence,
        Command::SteeringPrefs {
            strafe: true,
            auto_return: true,
        },
    )
    .unwrap_or_else(|e| panic!("steering prefs: {e:#}"));
    power(&mut s, owner, &mut sequence, car, false);
    assert!(
        s.vehicle_infos()[0].powered_off,
        "the script's set_vehicle_power did not switch the engine off"
    );

    // Full throttle while powered off: the car must not move.
    feed(
        &mut s,
        owner,
        MoveInput {
            forward: 1.0,
            ..Default::default()
        },
        240,
    );
    let after_throttle = Vec3::from(pose_of(&s, car).position);
    assert!(
        start.distance(after_throttle) < 0.5,
        "the car moved {start:?} -> {after_throttle:?} on throttle while powered off"
    );

    // A held turn key must still steer it while it sits there: right for the
    // first half, left for the second, so net roll and net steer cancel and
    // nothing carries the car along. The accumulated steering is the wheels
    // turning — v21's setVehiclePowered cut wheel torque only, so strafe
    // steering must still turn them with the engine off.
    let mut steered = 0.0_f32;
    for i in 0..960 {
        let right = if i < 480 { 1.0 } else { -1.0 };
        feed(
            &mut s,
            owner,
            MoveInput {
                forward: 1.0,
                right,
                ..Default::default()
            },
            1,
        );
        steered = steered.max(pose_of(&s, car).mouse_steering[0].abs());
    }
    let after_steering = Vec3::from(pose_of(&s, car).position);
    assert!(
        start.distance(after_steering) < 1.0,
        "the car moved {start:?} -> {after_steering:?} while strafe-steering it in place"
    );
    assert!(
        steered > 0.01,
        "the wheels never turned under a held key while powered off (max steer \
         {steered}): v21's setVehiclePowered cut wheel torque only, so strafe \
         steering must still turn them"
    );

    // The engine comes back on: the same throttle now drives. Auto-return
    // steering centers the wheels on the way out (no turn key held, throttle
    // on), so the run ends up straight enough to measure.
    power(&mut s, owner, &mut sequence, car, true);
    assert!(
        !s.vehicle_infos()[0].powered_off,
        "the script's set_vehicle_power did not switch the engine back on"
    );
    feed(
        &mut s,
        owner,
        MoveInput {
            forward: 1.0,
            ..Default::default()
        },
        240,
    );
    let pose = pose_of(&s, car);
    let after_power_on = Vec3::from(pose.position);
    let speed = Vec3::from(pose.velocity).length();
    assert!(
        speed > 5.0,
        "the car was still at {speed} m/s four seconds after its engine was \
         powered back on and the throttle held"
    );
    assert!(
        after_steering.distance(after_power_on) > 5.0,
        "the car did not drive after its engine was powered back on: \
         {after_steering:?} -> {after_power_on:?}"
    );
}
