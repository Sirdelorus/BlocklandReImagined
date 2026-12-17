//! First person in every seat of a Tank, for a guest who joined a LAN game
//! and for the host: the rendered camera sits where v20 puts the rider's
//! eye and faces the way the seat does. `Player::getCameraTransform` at
//! `pos` 0 (blocklandv20.exe 0x5ab7d0) gives every rider of a vehicle
//! `getRenderEyeTransform`: the posed `eye` node through the seat, turned
//! with it. In third person a passenger keeps their own camera; only a
//! player with a control object (the driver) hands it to the Tank.
//! The expected eye is built here from the vehicle pack and the avatar rig,
//! not from the app. The Tank's seats hold `root`, so the old fixed 1.6 over
//! the seat sat the eye about half a unit too low, inside the hull.
//! Runs on the made-up content root (its Tank the fixture tank: a driver,
//! a passenger and a turret gunner); the ignored variants run on the
//! generated v20 content (`-- --ignored`, BRI_CONTENT or content/).
//! Loopback QUIC (a free port) and an offscreen GPU; never opens a window
//! or moves the mouse.
use anyhow::{Context, Result, ensure};
use bri_client::{
    app::App,
    avatar::{AvatarAnimationInput, AvatarAssets},
    platform::{PlatformApp, RenderContext},
};
use bri_ui::{
    api::*,
    gpu::{Headless, UiRenderer},
    screens::ScreenId,
};
use bri_vehicles::schema::{Definition, Pack, SeatRole};
use glam::{Mat4, Quat, Vec3};
use sha2::Digest;
use std::{
    collections::BTreeSet,
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[macro_use]
mod support;
use support::{content_root::ContentRoot, wait};

synthetic_and_release_content!(
    ContentRoot: every_tank_seat_sees_from_the_riders_eye_for_host_and_guest,
    invert_mouse_in_vehicles_turns_the_nose_both_ways_through_the_app,
    the_tank_turret_keeps_its_aim_through_seat_changes_for_gunner_and_watcher
);

const SIZE: (u32, u32) = (320, 240);
const SLATE: &str = "v20/add-ons/map_slate/slate.mis";
/// The vehicles a root offers for these tests: (Tank, Flying Wheeled Jeep).
fn vehicles(f: &ContentRoot) -> (&'static str, &'static str) {
    if f.content {
        (
            "v20.vehicle.tankvehicle",
            "v20.vehicle.flyingwheeledjeepvehicle",
        )
    } else {
        (
            bri_vehicles::testing::TANK,
            bri_vehicles::testing::FLYING_CAR,
        )
    }
}
/// `vehicle`'s definition in `f`'s vehicle pack: the base pack's when one
/// fills the role, merged with every Add-On's (the hollowed base stub was
/// removed 2026-12-15).
fn definition(f: &ContentRoot, vehicle: &str) -> Result<Definition> {
    let (base, extras) = bri_client::testing::vehicle_parts(&f.root)?;
    let pack = match base {
        Some(dir) => Pack::load(dir.join("vehicles.json"))?,
        None => bri_vehicles::Pack::empty(),
    };
    let mut parts = Vec::new();
    for (dir, abs) in &extras {
        parts.push((dir.clone(), Pack::load(abs.join("vehicles.json"))?));
    }
    pack.merge(parts)
        .0
        .definitions
        .into_iter()
        .find(|d| d.id == vehicle)
        .with_context(|| format!("{vehicle} is not in the vehicle pack"))
}

fn request(app: &mut App, action: UiAction) -> Result<()> {
    app.ui.core.request(action);
    ensure!(app.pump()?.is_empty(), "Unexpected window command");
    app.ui.update(0);
    Ok(())
}
fn step(app: &mut App, dt: Duration) -> Result<()> {
    app.tick(dt)?;
    app.ui.update(dt.as_millis() as u64);
    ensure!(app.pump()?.is_empty(), "Unexpected window command");
    Ok(())
}
/// Server ticks in `seconds` of game time (120 a second).
fn ticks(seconds: f32) -> u64 {
    (f64::from(seconds) * 120.0).ceil() as u64
}
/// Step every app until `ready`, with `secs` of game time once every app is
/// in game ([`wait::until`]).
fn until(
    apps: &mut [&mut App],
    what: &str,
    secs: u64,
    ready: impl FnMut(&mut [&mut App]) -> Result<bool>,
) -> Result<()> {
    wait::until(apps, what, Duration::from_secs(secs), step_all, ready)
}
/// Let `seconds` of game time pass ([`wait::run_for`]).
fn run_for(apps: &mut [&mut App], seconds: f32) -> Result<()> {
    wait::run_for(apps, Duration::from_secs_f32(seconds), step_all)
}
fn step_all(apps: &mut [&mut App], elapsed: Duration) -> Result<()> {
    for app in apps.iter_mut() {
        step(app, elapsed)?;
    }
    Ok(())
}
fn in_game(app: &App) -> bool {
    matches!(app.ui.core.conn, ConnectionState::InGame { .. })
        && app
            .network_view()
            .is_some_and(|v| v.poses.contains_key(&v.owner))
}
fn app(content: &Path, state: &Path, name: &str) -> Result<Box<App>> {
    let state = state.join(name);
    let _ = std::fs::remove_dir_all(&state);
    let mut app = App::load(content, &state, SIZE)?;
    app.ui.core.pop(ScreenId::DefaultControls);
    app.ui.core.settings.avatar.lan_name = name.into();
    Ok(app)
}
fn seat(app: &App) -> Option<(u64, usize)> {
    let view = app.network_view()?;
    let (vehicle, seat) = view.vitals.get(&view.owner)?.mounted?;
    Some((vehicle, usize::from(seat)))
}
/// Load a spawn brick for `vehicle` eight units ahead of the host's player.
fn load_vehicle(f: &ContentRoot, app: &mut App, state: &Path, vehicle: &str) -> Result<()> {
    let view = app.network_view().context("not in a game")?;
    let player = &view.poses.get(&view.owner).context("no player")?.player;
    let feet = Vec3::from(player.feet);
    let ahead = Vec3::new(player.yaw.sin(), 0.0, -player.yaw.cos()) * 8.0;
    let map_id = view.world.map_id.clone();
    let mut world =
        bri_world::World::new("Tank".into(), map_id.clone(), view.world.palette.clone());
    let mut brick = bri_world::Brick::new(
        bri_world::ContentRef::Resolved(f.vehicle_spawn.clone()),
        [
            ((feet.x + ahead.x) * 2.0).round() / 2.0,
            (feet.y / 0.2).round() * 0.2 + 0.1,
            ((feet.z + ahead.z) * 2.0).round() / 2.0,
        ],
        view.owner,
    );
    brick.vehicle = Some(Box::new(bri_world::VehicleSpawn {
        vehicle: bri_world::ContentRef::Resolved(vehicle.into()),
        recolor: false,
        team: None,
    }));
    world.bricks.insert(1, brick);
    world.next_brick_id = 2;
    let folder = state
        .join("saves")
        .join(format!("map-{:x}", sha2::Sha256::digest(map_id.as_bytes())));
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join("tank.world.json"),
        serde_json::to_vec(&bri_world::build::SavedBuild::new(world))?,
    )?;
    let map = app
        .content
        .maps
        .iter()
        .find(|m| m.id == map_id)
        .context("the map's name")?
        .name
        .clone();
    request(
        app,
        UiAction::LoadBricks {
            map,
            name: "tank.world.json".into(),
            ownership: true,
        },
    )
}
fn held(app: &mut App, control: HeldControl, down: bool) -> Result<()> {
    request(app, UiAction::Game(GameAction::Held { control, down }))
}
/// Run and jump at the Tank until `apps[rider]` boards it.
fn board(apps: &mut [&mut App], rider: usize) -> Result<()> {
    for attempt in 0..160 {
        if seat(apps[rider]).is_some() {
            break;
        }
        let app = &mut *apps[rider];
        let view = app.network_view().context("view")?;
        let target = view
            .vehicle_poses
            .values()
            .next()
            .map(|p| Vec3::from(p.position))
            .context("no tank")?;
        let (player, _) = app.local_motion().context("player")?;
        let to = target - Vec3::from(player.feet);
        let yaw = to.x.atan2(-to.z);
        let (current, _) = app.controls.view_angles();
        let turn = (yaw - current + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        request(
            app,
            UiAction::Game(GameAction::Look {
                yaw: turn,
                pitch: 0.0,
            }),
        )?;
        held(app, HeldControl::Forward, true)?;
        held(app, HeldControl::Jump, attempt % 2 == 0)?;
        run_for(apps, 0.25)?;
    }
    held(apps[rider], HeldControl::Forward, false)?;
    held(apps[rider], HeldControl::Jump, false)?;
    ensure!(
        seat(apps[rider]).is_some(),
        "never boarded the Tank: center={:?}, feet={:?}, vehicle={:?}",
        apps[rider].ui.core.center_print,
        apps[rider].local_motion().map(|(p, _)| p.feet),
        apps[rider].network_view().map(|v| &v.vehicle_poses)
    );
    Ok(())
}
/// The rider's `eye` node in the seat's pose, in its own shape space.
fn eye_node(assets: &AvatarAssets, sitting: bool) -> Result<Vec3> {
    let mut body = assets.mesh(assets.package.defaults.clone())?;
    let rider = bri_sim::player::PlayerState {
        owner: 1,
        feet: [0.0; 3],
        velocity: [0.0; 3],
        yaw: 0.0,
        pitch: 0.0,
        head_yaw: 0.0,
        grounded: true,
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
    for time in [0.0, 1.0] {
        body.pose_with_animation(
            assets,
            &rider,
            time,
            &AvatarAnimationInput {
                sitting,
                ..Default::default()
            },
        )?;
    }
    Ok(body
        .model_node(assets, "Eye")
        .context("eye node")?
        .w_axis
        .truncate())
}
/// Where v20 puts `app`'s first-person eye in its current seat, on the tank
/// as it was drawn (between the host's poses), not its newest pose: a
/// moving tank is drawn a little behind that.
fn expected_eye(app: &App, tank: &Definition, assets: &AvatarAssets) -> Result<Vec3> {
    let (vehicle, index) = seat(app).context("not seated")?;
    let (position, rotation, turret_aim) = app.drawn_vehicle(vehicle).context("tank drawn")?;
    let s = &tank.seats[index];
    let eye = eye_node(assets, s.pose == "sit")?;
    let node = Vec3::from(s.transform.position);
    let world = Mat4::from_rotation_translation(rotation, position);
    let mut seat = Mat4::from_rotation_translation(Quat::from_array(s.transform.rotation), node);
    // The gunner rides the turret, turned by its aim about its mount.
    if let (Some(mount), SeatRole::Gunner) = (&tank.attachment_mount, tank.seat_role(index)) {
        let pivot = Vec3::from(mount.position);
        seat = Mat4::from_translation(pivot)
            * Mat4::from_rotation_y(turret_aim[0])
            * Mat4::from_translation(-pivot)
            * seat;
    }
    Ok((world * seat).transform_point3(eye))
}
fn render(app: &mut App, gpu: &Headless, renderer: &mut UiRenderer) -> Result<Vec3> {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("first-person offscreen target"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    ensure!(
        app.render_scene(&mut RenderContext {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &target,
            format: wgpu::TextureFormat::Rgba8Unorm,
            size: SIZE,
            ui_renderer: renderer,
        })?,
        "App did not render a session camera"
    );
    gpu.queue.submit([encoder.finish()]);
    Ok(app.rendered_camera().context("rendered camera")?.0)
}
/// Check `apps[rider]`'s first-person camera in its seat against v20's.
fn check(
    apps: &mut [&mut App],
    rider: usize,
    who: &str,
    tank: &Definition,
    assets: &AvatarAssets,
    gpu: &Headless,
    renderer: &mut UiRenderer,
) -> Result<usize> {
    run_for(apps, 1.0)?;
    let app = &mut *apps[rider];
    ensure!(
        !app.controls.third_person_view(),
        "{who} is not in first person"
    );
    let (_, index) = seat(app).context("not seated")?;
    let eye = render(app, gpu, renderer)?;
    let expected = expected_eye(app, tank, assets)?;
    println!(
        "{who}: seat {index} ({:?}) eye {eye} expected {expected}",
        tank.seat_role(index)
    );
    ensure!(
        eye.distance(expected) < 0.05,
        "{who} seat {index}: first-person eye {eye}, v20 {expected}"
    );
    // A driver or passenger looks the way the seat faces, pitched and
    // rolled with the hull, until they move their head.
    if tank.seat_role(index) != SeatRole::Gunner {
        let (vehicle, _) = seat(app).context("not seated")?;
        let (_, hull, _) = app.drawn_vehicle(vehicle).context("tank drawn")?;
        let expected = hull * Quat::from_array(tank.seats[index].transform.rotation);
        let (_, yaw, pitch) = app.rendered_camera().context("rendered camera")?;
        let drawn = Quat::from_rotation_y(-yaw)
            * Quat::from_rotation_x(pitch)
            * Quat::from_rotation_z(app.rendered_roll());
        ensure!(
            drawn.angle_between(expected) < 0.01,
            "{who} seat {index}: view {drawn}, seat {expected}"
        );
    }
    Ok(index)
}
/// In third person a passenger, who has no control object, keeps their own
/// player camera round the seat (`Player::getCameraTransform` 0x5ab80e only
/// hands a controlling player's camera to what they control), not the
/// Tank's chase camera.
fn check_passenger_own_camera(
    apps: &mut [&mut App],
    rider: usize,
    tank: &Definition,
    gpu: &Headless,
    renderer: &mut UiRenderer,
) -> Result<()> {
    request(
        apps[rider],
        UiAction::Game(GameAction::ToggleFirstPerson { fast: true }),
    )?;
    run_for(apps, 0.5)?;
    let app = &mut *apps[rider];
    let eye = render(app, gpu, renderer)?;
    let (vehicle, _) = seat(app).context("not seated")?;
    let pose = app
        .network_view()
        .and_then(|v| v.vehicle_poses.get(&vehicle))
        .context("tank pose")?;
    let center = (Vec3::from(tank.bounds_min) + Vec3::from(tank.bounds_max)) * 0.5;
    let (expected, ..) = bri_client::vehicle_camera::driver_view(
        Vec3::from(pose.position),
        Quat::from_array(pose.rotation),
        center,
        &tank.camera,
        None,
        None,
        1.0,
        |_, _| Ok(None),
    )?;
    let (feet, _) = app
        .network_view()
        .and_then(|v| {
            let s = &tank.seats[seat(app)?.1];
            let world = Mat4::from_rotation_translation(
                Quat::from_array(pose.rotation),
                Vec3::from(pose.position),
            );
            Some((world.transform_point3(Vec3::from(s.transform.position)), v))
        })
        .context("seat")?;
    println!("passenger third person: eye {eye}, seat {feet}, chase camera {expected}");
    ensure!(
        eye.distance(expected) > 1.0 && eye.distance(feet) < 10.0,
        "passenger's third-person camera {eye} should orbit the seat {feet}, not sit at the Tank's chase camera {expected}"
    );
    request(
        apps[rider],
        UiAction::Game(GameAction::ToggleFirstPerson { fast: true }),
    )?;
    run_for(apps, 0.5)?;
    Ok(())
}

fn every_tank_seat_sees_from_the_riders_eye_for_host_and_guest(f: &ContentRoot) -> Result<()> {
    let content = f.root.clone();
    let (tank_id, _) = vehicles(f);
    let tank = definition(f, tank_id)?;
    let assets = AvatarAssets::load(
        &bri_package::packages::PackageSet::load_root(&content)?.role_dir(&content, "avatar")?,
    )?;
    let scratch = f.state()?;
    let state = scratch.path().to_path_buf();
    // The GPU turn first: tests holding it never share a port.
    let gpu = support::gpu::turn().context("offscreen renderer")?;
    let mut host = app(&content, &state, "Host")?;
    let mut guest = app(&content, &state, "Guest")?;
    // A port the system picks as it binds: tests side by side never share one.
    host.host_on_any_port();
    request(
        &mut host,
        UiAction::HostGame {
            map: SLATE.into(),
            mode: ServerMode::Lan,
            game_mode: None,
            max_players: 4,
            server_name: "Vehicle first person".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )?;
    until(&mut [&mut host], "host in game", 180, |a| Ok(in_game(a[0])))?;
    let port = host.hosted_port().context("the host has no server")?;
    request(
        &mut guest,
        UiAction::JoinServer {
            address: format!("127.0.0.1:{port}"),
            password: String::new(),
        },
    )?;
    until(&mut [&mut host, &mut guest], "guest in game", 240, |a| {
        Ok(in_game(a[1]))
    })?;
    run_for(&mut [&mut host, &mut guest], 2.0)?;
    load_vehicle(f, &mut host, &state.join("Host"), tank_id)?;
    until(&mut [&mut host, &mut guest], "the Tank", 60, |a| {
        Ok(a.iter().all(|a| {
            a.network_view()
                .is_some_and(|v| !v.vehicle_poses.is_empty())
        }))
    })?;
    run_for(&mut [&mut host, &mut guest], 1.0)?;

    let mut renderer = UiRenderer::new(&gpu.device, &gpu.queue);
    for app in [&mut host, &mut guest] {
        app.gpu_ready(&gpu.device, &gpu.queue, wgpu::TextureFormat::Rgba8Unorm)?;
        if app.controls.third_person_view() {
            request(
                app,
                UiAction::Game(GameAction::ToggleFirstPerson { fast: true }),
            )?;
        }
    }
    // The guest boards and takes every seat in turn.
    board(&mut [&mut host, &mut guest], 1)?;
    let mut seen = BTreeSet::new();
    for _ in 0..tank.seats.len() {
        let index = check(
            &mut [&mut host, &mut guest],
            1,
            "guest",
            &tank,
            &assets,
            &gpu,
            &mut renderer,
        )?;
        seen.insert(index);
        if tank.seat_role(index) == SeatRole::Passenger {
            check_passenger_own_camera(
                &mut [&mut host, &mut guest],
                1,
                &tank,
                &gpu,
                &mut renderer,
            )?;
        }
        request(&mut guest, UiAction::Game(GameAction::NextSeat))?;
        until(&mut [&mut host, &mut guest], "the next seat", 30, |a| {
            Ok(seat(a[1]).is_some_and(|(_, s)| s != index))
        })?;
    }
    ensure!(seen.len() == tank.seats.len(), "guest sat in {seen:?}");
    // The guest moves to the turret, and the host boards below it.
    while seat(&guest).is_some_and(|(_, s)| tank.seat_role(s) != SeatRole::Gunner) {
        let index = seat(&guest).map(|(_, s)| s);
        request(&mut guest, UiAction::Game(GameAction::NextSeat))?;
        until(&mut [&mut host, &mut guest], "the turret", 30, |a| {
            Ok(seat(a[1]).map(|(_, s)| s) != index)
        })?;
    }
    board(&mut [&mut guest, &mut host], 1)?;
    check(
        &mut [&mut guest, &mut host],
        1,
        "host",
        &tank,
        &assets,
        &gpu,
        &mut renderer,
    )?;
    for app in [&mut guest, &mut host] {
        request(app, UiAction::Disconnect)?;
        app.gpu_stopped();
    }
    Ok(())
}

/// The driven vehicle's nose pitch (radians, up positive) in the host's
/// newest pose, and its speed.
fn nose(app: &App) -> Option<(f32, f32)> {
    let view = app.network_view()?;
    let (vehicle, _) = seat(app)?;
    let pose = view.vehicle_poses.get(&vehicle)?;
    let forward = Quat::from_array(pose.rotation) * Vec3::NEG_Z;
    Some((forward.y.asin(), Vec3::from(pose.velocity).length()))
}

/// Looks in the push, each `PUSH_FRAME` apart.
const PUSH_LOOKS: u64 = 30;
/// One 60 Hz frame (a hair over, so every frame runs two 120 Hz moves).
const PUSH_FRAME: Duration = Duration::from_nanos(16_667_000);
/// Moves the client may send ahead of the host's newest pose.
const MOVES_AHEAD: u64 = 4;
/// Server ticks the host's newest move must stay put, with none being sent,
/// for every move sent to have arrived and been run.
const MOVES_SETTLE: u64 = 120;
/// The host's poses of one vehicle, oldest first: the newest of the
/// driver's moves each includes, its tick, the nose's pitch, and the
/// driver's accumulated mouse steering pitch (positive dips the nose).
#[derive(Default)]
struct Poses(Vec<(u64, u64, f32, f32)>);
impl Poses {
    fn note(&mut self, app: &App, vehicle: u64) {
        let Some(pose) = app
            .network_view()
            .and_then(|v| v.vehicle_poses.get(&vehicle))
        else {
            return;
        };
        if self.0.last().is_some_and(|p| p.1 >= pose.tick) {
            return;
        }
        let forward = Quat::from_array(pose.rotation) * Vec3::NEG_Z;
        self.0.push((
            pose.driver_input,
            pose.tick,
            forward.y.asin(),
            pose.mouse_steering[1],
        ));
    }
    fn newest_move(&self) -> u64 {
        self.0.last().map_or(0, |p| p.0)
    }
    /// The host ran no move for `MOVES_SETTLE` ticks: a seated driver's
    /// queue runs at least one a tick, so it is empty.
    fn moves_settled(&self) -> bool {
        let Some(&(newest, tick, ..)) = self.0.last() else {
            return false;
        };
        self.0
            .iter()
            .find(|p| p.0 == newest)
            .is_some_and(|p| tick - p.1 >= MOVES_SETTLE)
    }
}
/// Step `app` without advancing its own time, so it sends no moves, while
/// the host runs on, until `ready` holds for the poses seen.
fn hold_moves(
    app: &mut App,
    vehicle: u64,
    poses: &mut Poses,
    what: &str,
    ready: impl Fn(&Poses) -> bool,
) -> Result<()> {
    let apps = [app];
    let first = wait::seen_tick(&apps).context("held out of game")?;
    let start = Instant::now();
    let budget = Duration::from_secs(10);
    loop {
        step(apps[0], Duration::ZERO)?;
        poses.note(apps[0], vehicle);
        if ready(poses) {
            return Ok(());
        }
        let tick = wait::seen_tick(&apps).context("left the game")?;
        ensure!(
            tick - first < ticks(budget.as_secs_f32()),
            "Timed out waiting for {what}"
        );
        ensure!(
            start.elapsed() < budget * 20 + Duration::from_secs(60),
            "Timed out waiting for {what}: the game stopped advancing"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

/// How the host took a push of the mouse ([`mouse_up_pitch`]).
struct Push {
    /// How far the host's mouse steering pitch moved over the push's
    /// moves: positive dips the nose.
    host_steering: f32,
    /// How far the host's nose pitched, up positive: reported, not checked
    /// (see [`mouse_up_pitch`]).
    host_nose: f32,
    /// How far this client's predicted view pitched, up positive.
    view: f32,
}

/// Through the whole app: take off in a Flying Wheeled Jeep (mouse-steered
/// like the Stunt Plane) in first person, push the mouse up, and return how
/// the host steered and pitched and how far this client's predicted view
/// pitched. `invert` is Options' Invert Mouse In Vehicles; `None` leaves the
/// default.
///
/// The hosted server ticks on the wall clock and runs one of a seated
/// driver's moves a tick, repeating the last when the next is late. The
/// push is the same 60 moves however slow the machine, but on a loaded one
/// the client cannot always send them as fast as the host ticks, so the
/// host runs the push over more ticks than moves (the repeats turn
/// nothing). Its accumulated mouse steering after the last move is the same
/// either way: the push's turns added up. Its nose is not: a push stretched
/// over more ticks dips the nose sooner, skimming the ground at take-off
/// speed, and it can strike and bounce back up by the last move (+0.005
/// after mouse up under gate load, against -0.07 predicted). The client
/// predicts one tick a move, so its view pitches the same each run.
fn mouse_up_pitch(
    f: &ContentRoot,
    invert: Option<bool>,
    gpu: &Headless,
    renderer: &mut UiRenderer,
) -> Result<Push> {
    let content = f.root.clone();
    let scratch = f.state()?;
    let state = scratch.path().to_path_buf();
    let (_, flying_jeep) = vehicles(f);
    // Fast enough that the lift nearly carries the jeep: v20's take-off
    // speed, or just under the made-up car's top flying speed.
    let take_off = if f.content {
        39.0
    } else {
        definition(f, flying_jeep)?
            .wheeled_flight
            .context("the flying car flies")?
            .max_forward_vel
            - 2.0
    };
    let mut host = app(&content, &state, "Host")?;
    host.gpu_ready(&gpu.device, &gpu.queue, wgpu::TextureFormat::Rgba8Unorm)?;
    // A port the system picks as it binds: tests side by side never share one.
    host.host_on_any_port();
    if let Some(invert) = invert {
        host.ui.core.prefs.set(
            "$Pref::Input::VehicleMouseInvert",
            if invert { "1" } else { "0" },
        );
    }
    request(
        &mut host,
        UiAction::HostGame {
            map: SLATE.into(),
            mode: ServerMode::Lan,
            game_mode: None,
            max_players: 4,
            server_name: "Vehicle mouse".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )?;
    until(&mut [&mut host], "host in game", 180, |a| Ok(in_game(a[0])))?;
    run_for(&mut [&mut host], 1.0)?;
    load_vehicle(f, &mut host, &state.join("Host"), flying_jeep)?;
    until(&mut [&mut host], "the jeep", 60, |a| {
        Ok(a[0]
            .network_view()
            .is_some_and(|v| !v.vehicle_poses.is_empty()))
    })?;
    run_for(&mut [&mut host], 1.0)?;
    board(&mut [&mut host], 0)?;
    ensure!(
        seat(&host).is_some_and(|(_, s)| s == 0),
        "not in the driver's seat"
    );
    if host.controls.third_person_view() {
        request(
            &mut host,
            UiAction::Game(GameAction::ToggleFirstPerson { fast: true }),
        )?;
    }
    held(&mut host, HeldControl::Forward, true)?;
    until(&mut [&mut host], "take-off speed", 60, |a| {
        Ok(nose(a[0]).is_some_and(|(_, speed)| speed > take_off))
    })?;
    run_for(&mut [&mut host], 3.0)?;
    let (vehicle, _) = seat(&host).context("seat")?;
    // The host's poses of the jeep from here on: the newest move of the
    // driver's each includes, the tick, and the nose.
    let mut poses = Poses::default();
    poses.note(&host, vehicle);
    let started = poses.0.last().context("no jeep pose")?.0;
    render(&mut host, gpu, renderer)?;
    let view_before = host.rendered_camera().context("camera")?.2;
    // Mouse up: the OS reports y shrinking. Each look is followed by one
    // 60 Hz frame of the client's time, so the push is the same moves
    // however slow the machine: a look in every other move. Frames wait for
    // the host to take the moves already sent, so they never pile up.
    for look in 0..PUSH_LOOKS {
        let taken = started + (2 * look).saturating_sub(MOVES_AHEAD);
        hold_moves(
            &mut host,
            vehicle,
            &mut poses,
            "the host to take the push",
            |p| p.newest_move() >= taken,
        )?;
        request(
            &mut host,
            UiAction::Game(GameAction::Look {
                yaw: 0.0,
                pitch: -0.03,
            }),
        )?;
        step(&mut host, PUSH_FRAME)?;
        poses.note(&host, vehicle);
    }
    // The predicted view as the push ends.
    render(&mut host, gpu, renderer)?;
    let view_after = host.rendered_camera().context("camera")?.2;
    // The host as the push ends: from the pose with the push's last move.
    // With no more moves sent the host runs off what is queued and then
    // repeats the last move, as it would were they still coming.
    hold_moves(
        &mut host,
        vehicle,
        &mut poses,
        "the host to take every move",
        |p| p.moves_settled(),
    )?;
    let last = poses.newest_move();
    // Read as the push ends. At take-off speed the jeep's lift only just
    // carries it, so it skims the ground on v20's springs, which damp only
    // compression: a moment later a dipped nose can strike the ground and
    // bounce up, whichever way the mouse went.
    let after = *poses.0.iter().find(|p| p.0 >= last).context("nose")?;
    let before = *poses
        .0
        .iter()
        .rev()
        .find(|p| p.0 + 2 * PUSH_LOOKS <= last)
        .unwrap_or(&poses.0[0]);
    request(&mut host, UiAction::Disconnect)?;
    host.gpu_stopped();
    Ok(Push {
        host_steering: after.3 - before.3,
        host_nose: after.2 - before.2,
        view: view_after - view_before,
    })
}

/// Stock v20's Invert Mouse In Vehicles is on: mouse up dips the nose, in
/// the host's steering and in the view this client predicts. Turned off in
/// Options, mouse up raises it.
fn invert_mouse_in_vehicles_turns_the_nose_both_ways_through_the_app(
    f: &ContentRoot,
) -> Result<()> {
    let gpu = support::gpu::turn().context("offscreen renderer")?;
    let mut renderer = UiRenderer::new(&gpu.device, &gpu.queue);
    for (invert, down) in [(None, true), (Some(false), false), (Some(true), true)] {
        let Push {
            host_steering,
            host_nose,
            view,
        } = mouse_up_pitch(f, invert, &gpu, &mut renderer)?;
        println!(
            "invert {invert:?}: host steering {host_steering:+.3} (nose {host_nose:+.3}), predicted view {view:+.3}"
        );
        let sign = if down { -1.0 } else { 1.0 };
        // Positive steering pitch dips the nose (`VehiclesWorld::step`).
        ensure!(
            -host_steering * sign > 0.01,
            "invert {invert:?}: host steering moved {host_steering}"
        );
        ensure!(
            view * sign > 0.01,
            "invert {invert:?}: predicted view moved {view}"
        );
    }
    Ok(())
}

/// Move `apps[rider]` round the seats until it sits in one with `role`,
/// checking every frame on the way that no one sees the turret leave `aim`.
fn seat_to(
    apps: &mut [&mut App],
    rider: usize,
    tank: &Definition,
    role: fn(SeatRole) -> bool,
    aim: Option<[f32; 2]>,
) -> Result<()> {
    for _ in 0..tank.seats.len() {
        let Some((_, index)) = seat(apps[rider]) else {
            anyhow::bail!("not on the Tank");
        };
        if role(tank.seat_role(index)) {
            return Ok(());
        }
        request(apps[rider], UiAction::Game(GameAction::NextSeat))?;
        until(apps, "the next seat", 30, |a| {
            if let Some(aim) = aim {
                turret_stays(a, rider, aim, "changing seats")?;
            }
            Ok(seat(a[rider]).is_some_and(|(_, s)| s != index))
        })?;
    }
    ensure!(
        seat(apps[rider]).is_some_and(|(_, s)| role(tank.seat_role(s))),
        "never reached the seat"
    );
    Ok(())
}
/// Every app's replicated turret aim is still `aim`; a failure says where
/// `apps[rider]` sat and looked.
fn turret_stays(apps: &mut [&mut App], rider: usize, aim: [f32; 2], phase: &str) -> Result<()> {
    let wrap = |a: f32| {
        (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
    };
    let look = (apps[rider].controls.yaw, apps[rider].controls.pitch);
    let sat = seat(apps[rider]);
    for (i, app) in apps.iter().enumerate() {
        let view = app.network_view().context("view")?;
        let pose = view.vehicle_poses.values().next().context("no tank")?;
        let got = pose.turret_aim;
        let forward = Quat::from_array(pose.rotation) * Vec3::NEG_Z;
        ensure!(
            wrap(got[0] - aim[0]).abs() < 0.05 && (got[1] - aim[1]).abs() < 0.05,
            "{phase}: app {i} sees the turret at {got:?}, left at {aim:?} \
             (hull heading {}, rider in seat {sat:?} looking {look:?})",
            forward.x.atan2(-forward.z)
        );
    }
    Ok(())
}

/// Max's report on v0.1.10: a guest aims the Tank's turret, moves to the
/// driver's seat and back to the gun. Through all of it the turret stays
/// where it was aimed, for the guest and for the host watching, and the
/// guest takes the gun back looking along the barrel. On 1b2747e the view
/// leaving the mouse-steered driver's seat put the guest's look back on the
/// hull's heading after it had been turned onto the barrel, and the turret
/// swung round to it. Uses only `App` API that 1b2747e has, so it can be
/// run there to see it fail.
fn the_tank_turret_keeps_its_aim_through_seat_changes_for_gunner_and_watcher(
    f: &ContentRoot,
) -> Result<()> {
    let content = f.root.clone();
    let (tank_id, _) = vehicles(f);
    let tank = definition(f, tank_id)?;
    if !f.content {
        // This test now drives, rather than only changing seats. The small
        // fixture room let the tank drive off its finite floor while the
        // two clients caught up. Give its bounded turns a driving surface.
        let mut rooms = bri_content::testing::map_bundle::rooms_for(
            &bri_client::testing::content_root::V20_MAP_IDS,
        );
        let room = rooms
            .iter_mut()
            .find(|r| r.id == SLATE)
            .context("Slate fixture")?;
        room.half += tank.max_speed * 20.0; // two turns, each budgeted ten seconds
        let dir = bri_package::packages::PackageSet::load_root(&f.root)?
            .role_dir(&f.root, "map_bundle")?;
        bri_content::testing::map_bundle::write_bundle(&dir, &rooms)?;
    }
    let scratch = f.state()?;
    let state = scratch.path().to_path_buf();
    let mut host = app(&content, &state, "Host")?;
    let mut guest = app(&content, &state, "Guest")?;
    // A port the system picks as it binds: tests side by side never share one.
    host.host_on_any_port();
    request(
        &mut host,
        UiAction::HostGame {
            map: SLATE.into(),
            mode: ServerMode::Lan,
            game_mode: None,
            max_players: 4,
            server_name: "Turret seats".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )?;
    until(&mut [&mut host], "host in game", 180, |a| Ok(in_game(a[0])))?;
    let port = host.hosted_port().context("the host has no server")?;
    request(
        &mut guest,
        UiAction::JoinServer {
            address: format!("127.0.0.1:{port}"),
            password: String::new(),
        },
    )?;
    until(&mut [&mut host, &mut guest], "guest in game", 240, |a| {
        Ok(in_game(a[1]))
    })?;
    run_for(&mut [&mut host, &mut guest], 2.0)?;
    load_vehicle(f, &mut host, &state.join("Host"), tank_id)?;
    until(&mut [&mut host, &mut guest], "the Tank", 60, |a| {
        Ok(a.iter().all(|a| {
            a.network_view()
                .is_some_and(|v| !v.vehicle_poses.is_empty())
        }))
    })?;
    run_for(&mut [&mut host, &mut guest], 1.0)?;
    let gpu = Headless::new().context("offscreen renderer")?;
    for app in [&mut host, &mut guest] {
        app.gpu_ready(&gpu.device, &gpu.queue, wgpu::TextureFormat::Rgba8Unorm)?;
    }
    board(&mut [&mut host, &mut guest], 1)?;
    let gunner = |r: SeatRole| r == SeatRole::Gunner;
    let driver = |r: SeatRole| matches!(r, SeatRole::MouseDriver | SeatRole::StrafeDriver);
    // The guest turns the turret well round to the right.
    seat_to(&mut [&mut host, &mut guest], 1, &tank, gunner, None)?;
    run_for(&mut [&mut host, &mut guest], 1.0)?;
    for _ in 0..40 {
        request(
            &mut guest,
            UiAction::Game(GameAction::Look {
                yaw: 0.05,
                pitch: 0.0,
            }),
        )?;
        run_for(&mut [&mut host, &mut guest], 1.0 / 60.0)?;
    }
    // Both copies settle on the aim of the guest's last look: the host has
    // taken every look move and both have its pose. Agreeing alone is not
    // enough; under load they can agree on a look the host has not finished.
    let mut aim = [0.0; 2];
    until(&mut [&mut host, &mut guest], "the aim to settle", 10, |a| {
        let wrap = |x: f32| {
            (x + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
        };
        let poses: Vec<_> = a
            .iter()
            .filter_map(|app| app.network_view()?.vehicle_poses.values().next().cloned())
            .collect();
        let [host_pose, _] = poses.as_slice() else {
            return Ok(false);
        };
        let forward = Quat::from_array(host_pose.rotation) * Vec3::NEG_Z;
        let looked = wrap(forward.x.atan2(-forward.z) - a[1].controls.yaw);
        aim = host_pose.turret_aim;
        Ok(wrap(aim[0] - looked).abs() < 1e-3
            && poses
                .iter()
                .all(|p| wrap(p.turret_aim[0] - aim[0]).abs() < 1e-3))
    })?;
    ensure!(aim[0].abs() > 1.0, "the turret never turned: {aim:?}");
    // To the driver's seat and back to the gun, through the passenger's.
    seat_to(&mut [&mut host, &mut guest], 1, &tank, driver, Some(aim))?;
    for _ in 0..90 {
        run_for(&mut [&mut host, &mut guest], 1.0 / 60.0)?;
        turret_stays(&mut [&mut host, &mut guest], 1, aim, "driving")?;
    }
    seat_to(&mut [&mut host, &mut guest], 1, &tank, gunner, Some(aim))?;
    for _ in 0..90 {
        run_for(&mut [&mut host, &mut guest], 1.0 / 60.0)?;
        turret_stays(&mut [&mut host, &mut guest], 1, aim, "back on the gun")?;
    }
    // The guest holds the gun looking along the barrel.
    let view = guest.network_view().context("view")?;
    let pose = view.vehicle_poses.values().next().context("no tank")?;
    let forward = Quat::from_array(pose.rotation) * Vec3::NEG_Z;
    let along = forward.x.atan2(-forward.z) - aim[0];
    let off = (guest.controls.yaw - along + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    ensure!(off.abs() < 0.1, "the gunner looks {off} off the barrel");
    // A second player drives while the guest leaves the mouse still. The
    // turret's world heading must stay fixed through left and right turns;
    // agreement between replicated relative aims alone misses this regression.
    board(&mut [&mut host, &mut guest], 0)?;
    seat_to(&mut [&mut host, &mut guest], 0, &tank, driver, None)?;
    run_for(&mut [&mut host, &mut guest], 1.0)?;
    let fixed_yaw = guest.controls.yaw;
    let fixed_pitch = guest.controls.pitch;
    let wrap = |a: f32| {
        (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
    };
    for turn in [HeldControl::Left, HeldControl::Right] {
        let start = host
            .network_view()
            .context("driver view")?
            .vehicle_poses
            .values()
            .next()
            .context("driver tank")?
            .rotation;
        held(&mut host, HeldControl::Forward, true)?;
        held(&mut host, turn, true)?;
        // Wait for the observed turn, rather than sending a fixed count of
        // frames: slow clients otherwise drive much farther in server time.
        until(
            &mut [&mut host, &mut guest],
            "driver turns the hull",
            10,
            |apps| {
                request(
                    apps[0],
                    UiAction::Game(GameAction::Look {
                        yaw: if turn == HeldControl::Left {
                            -0.025
                        } else {
                            0.025
                        },
                        pitch: 0.0,
                    }),
                )?;
                ensure!(
                    wrap(apps[1].controls.yaw - fixed_yaw).abs() < 1e-4,
                    "driver's {turn:?} turn dragged gunner aim from {fixed_yaw} to {}",
                    apps[1].controls.yaw
                );
                ensure!(
                    (apps[1].controls.pitch - fixed_pitch).abs() < 1e-4,
                    "driving changed gunner pitch"
                );
                let pose = apps[0]
                    .network_view()
                    .context("host view")?
                    .vehicle_poses
                    .values()
                    .next()
                    .context("host tank")?;
                let forward = Quat::from_array(pose.rotation) * Vec3::NEG_Z;
                let before = Quat::from_array(start) * Vec3::NEG_Z;
                let turned = wrap(forward.x.atan2(-forward.z) - before.x.atan2(-before.z));
                let sign = if turn == HeldControl::Left { -1.0 } else { 1.0 };
                Ok(turned * sign > 0.15 && pose.wheel_contact.iter().any(|c| *c))
            },
        )?;
        held(&mut host, turn, false)?;
        held(&mut host, HeldControl::Forward, false)?;
        run_for(&mut [&mut host, &mut guest], 0.5)?;
        for app in [&host, &guest] {
            let pose = app
                .network_view()
                .context("crew view")?
                .vehicle_poses
                .values()
                .next()
                .context("crew tank")?;
            let forward = Quat::from_array(pose.rotation) * Vec3::NEG_Z;
            let world_yaw = forward.x.atan2(-forward.z) - pose.turret_aim[0];
            ensure!(
                wrap(world_yaw - fixed_yaw).abs() < 0.05,
                "replicated barrel drifted from held world aim: {world_yaw} vs {fixed_yaw}"
            );
        }
    }
    for app in [&mut guest, &mut host] {
        request(app, UiAction::Disconnect)?;
        app.gpu_stopped();
    }
    let _ = std::fs::remove_dir_all(&state);
    Ok(())
}

/// Reproduces mouse-steering angles being mistaken for a personal gun's aim.
/// Ordinary App actions, loopback QUIC, real boarding and offscreen camera;
/// the invented automatic gun isolates direction from spread/inherited motion.
#[test]
fn personal_gun_clicks_and_holds_follow_the_rendered_seat_for_host_and_guest() -> Result<()> {
    use bri_weapons::testing::{BOW_IMAGE, GUN_IMAGE, GUN_ITEM, GUN_PROJECTILE};
    let f = ContentRoot::synthetic()?;
    let weapons = bri_package::packages::PackageSet::load_root(&f.root)?
        .role_dir(&f.root, "weapons")?
        .join("weapons.json");
    let mut pack: bri_weapons::Pack = serde_json::from_slice(&std::fs::read(&weapons)?)?;
    let automatic = pack.images[BOW_IMAGE].states.clone();
    let gun = pack.images.get_mut(GUN_IMAGE).context("gun")?;
    gun.states = automatic;
    // Observe the requested ray directly, without muzzle-to-crosshair
    // convergence changing the projectile's direction near the vehicle.
    gun.correct_muzzle = false;
    let projectile = pack
        .projectiles
        .get_mut(GUN_PROJECTILE)
        .context("gun projectile")?;
    projectile.inherit = 0.0;
    projectile.speed = 50.0;
    pack.validate()?;
    let bytes = serde_json::to_vec(&pack)?;
    std::fs::write(&weapons, &bytes)?;
    // Model geometry/bounds are unchanged; refresh the presentation's binding
    // to this deliberately authored trigger/projectile fixture.
    let presentation_file = bri_package::packages::PackageSet::load_root(&f.root)?
        .role_dir(&f.root, "item_presentation")?
        .join("presentation.json");
    let mut presentation: bri_client::items::Presentation =
        serde_json::from_slice(&std::fs::read(&presentation_file)?)?;
    presentation.weapons_sha256 = bri_client::testing::sha256(&bytes);
    std::fs::write(presentation_file, serde_json::to_vec(&presentation)?)?;
    // A server package supplies the test weapon through the ordinary loadout
    // hook, without introducing mini-game respawn/ownership into an aim test.
    let policy = f.root.join("mounted-aim");
    std::fs::create_dir(&policy)?;
    std::fs::write(policy.join("package.json"), serde_json::json!({"schema_version":1,"id":"mounted-aim","version":"1.0.0","api":1,"name":"Mounted aim fixture","license":"CC0-1.0","capabilities":["player"],"provides":[{"kind":"behaviour","id":"mounted-aim:behaviour/main","file":"behaviour.json"},{"kind":"script","id":"mounted-aim:script/main","file":"main.rhai"}]}).to_string())?;
    std::fs::write(
        policy.join("behaviour.json"),
        serde_json::json!({"schema_version":1,"script":"main.rhai","on_loadout":true}).to_string(),
    )?;
    std::fs::write(
        policy.join("main.rhai"),
        format!("fn on_loadout(p) {{ require(give_item(p, \"{GUN_ITEM}\", false)); }}"),
    )?;
    let mut packages = bri_package::packages::PackageSet::load_root(&f.root)?;
    packages.packages.push(bri_package::packages::PackageEntry {
        id: "mounted-aim".into(),
        version: "1.0.0".into(),
        side: bri_package::packages::Side::Server,
        dir: "mounted-aim".into(),
        role: None,
    });
    std::fs::write(f.root.join("packages.json"), serde_json::to_vec(&packages)?)?;
    let gpu = support::gpu::turn().context("offscreen mounted gun")?;
    let mut renderer = UiRenderer::new(&gpu.device, &gpu.queue);
    for strafe in [false, true] {
        for rider in [0usize, 1] {
            let scratch = f.state()?;
            let state = scratch.path();
            let mut host = app(&f.root, state, "Host")?;
            let mut guest = app(&f.root, state, "Guest")?;
            for app in [&mut host, &mut guest] {
                app.ui.core.prefs.set(
                    "$pref::Input::UseStrafeSteering",
                    if strafe { "1" } else { "0" },
                );
                app.gpu_ready(&gpu.device, &gpu.queue, wgpu::TextureFormat::Rgba8Unorm)?;
            }
            host.host_on_any_port();
            request(
                &mut host,
                UiAction::HostGame {
                    map: SLATE.into(),
                    mode: ServerMode::Lan,
                    game_mode: None,
                    max_players: 4,
                    server_name: "Mounted personal aim".into(),
                    password: String::new(),
                    admin_password: String::new(),
                    super_admin_password: String::new(),
                },
            )?;
            until(&mut [&mut host], "aim host", 180, |a| Ok(in_game(a[0])))?;
            let port = host.hosted_port().context("hosted port")?;
            request(
                &mut guest,
                UiAction::JoinServer {
                    address: format!("127.0.0.1:{port}"),
                    password: String::new(),
                },
            )?;
            until(&mut [&mut host, &mut guest], "aim guest", 240, |a| {
                Ok(in_game(a[1]))
            })?;
            until(&mut [&mut host, &mut guest], "aim loadout", 30, |a| {
                Ok(a.iter().all(|app| {
                    app.network_view().is_some_and(|v| {
                        v.tools
                            .get(&v.owner)
                            .is_some_and(|t| t.slots[3].as_deref() == Some(GUN_ITEM))
                    })
                }))
            })?;
            run_for(&mut [&mut host, &mut guest], 2.0)?;
            load_vehicle(
                &f,
                &mut host,
                &state.join("Host"),
                bri_vehicles::testing::CAR,
            )?;
            until(&mut [&mut host, &mut guest], "aim car", 60, |a| {
                Ok(a.iter().all(|app| {
                    app.network_view()
                        .is_some_and(|v| !v.vehicle_poses.is_empty())
                }))
            })?;
            run_for(&mut [&mut host, &mut guest], 1.0)?;
            board(&mut [&mut host, &mut guest], rider)?;
            let mut apps = [&mut *host, &mut *guest];
            ensure!(
                seat(apps[rider]).is_some_and(|(_, seat)| seat == 0),
                "must test driver"
            );
            if apps[rider].controls.third_person_view() {
                request(
                    apps[rider],
                    UiAction::Game(GameAction::ToggleFirstPerson { fast: true }),
                )?;
            }
            request(apps[rider], UiAction::UseTool { slot: 3 })?;
            let ready = |app: &App| {
                app.network_view().is_some_and(|v| {
                    v.weapons.images.get(&v.owner).is_some_and(|images| {
                        images
                            .iter()
                            .any(|i| i.image == GUN_IMAGE && i.state == "Ready")
                    })
                })
            };
            until(&mut apps, "driver gun ready", 30, |a| Ok(ready(a[rider])))?;
            render(apps[rider], &gpu, &mut renderer)?;
            until(&mut apps, "host acknowledges steering mode", 10, |a| {
                Ok(a[rider].controls.ride_context() == Some((true, !strafe)))
            })?;
            render(apps[rider], &gpu, &mut renderer)?;
            let owner = apps[rider].network_view().context("driver view")?.owner;
            for (yaw, pitch) in [(1.8, -0.6), (-2.4, 0.9), (0.7, -0.2)] {
                request(apps[rider], UiAction::Game(GameAction::Look { yaw, pitch }))?;
                render(apps[rider], &gpu, &mut renderer)?;
                let (_, yaw, pitch) = apps[rider].rendered_camera().context("driver camera")?;
                let expected = Vec3::new(
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                    -yaw.cos() * pitch.cos(),
                );
                let mut seen: BTreeSet<_> = apps[rider]
                    .network_view()
                    .context("driver view")?
                    .weapons
                    .projectiles
                    .iter()
                    .map(|p| p.id)
                    .collect();
                // The live vehicle settles while QUIC carries inputs and
                // projectiles. Retain actual rendered rays at each frame;
                // a held shot must match a sampled view, not the first
                // frame's now-stale seat transform.
                let mut rendered_rays = vec![expected];
                let mut count = 0;
                held(apps[rider], HeldControl::Fire, true)?;
                until(&mut apps, "driver click and held shots", 10, |a| {
                    render(a[rider], &gpu, &mut renderer)?;
                    let (_, yaw, pitch) = a[rider].rendered_camera().context("firing camera")?;
                    rendered_rays.push(Vec3::new(
                        yaw.sin() * pitch.cos(),
                        pitch.sin(),
                        -yaw.cos() * pitch.cos(),
                    ));
                    for shot in a[rider]
                        .network_view()
                        .context("driver view")?
                        .weapons
                        .fired()
                    {
                        if shot.source.0 == owner && seen.insert(shot.id) {
                            let actual = shot.velocity.normalize();
                            ensure!(
                                rendered_rays
                                    .iter()
                                    .any(|ray| actual.abs_diff_eq(*ray, 1e-4)),
                                "strafe={strafe} rider={rider} shot={count}: {actual} versus drawn rays {rendered_rays:?}"
                            );
                            count += 1;
                        }
                    }
                    Ok(count >= 2)
                })?;
                held(apps[rider], HeldControl::Fire, false)?;
                until(&mut apps, "driver trigger release", 30, |a| {
                    Ok(ready(a[rider]))
                })?;
                println!("Mounted gun: strafe={strafe}, rider={rider}, {count} matched shots");
            }
            request(&mut guest, UiAction::Disconnect)?;
            request(&mut host, UiAction::Disconnect)?;
        }
    }
    Ok(())
}
