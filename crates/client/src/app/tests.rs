#[test]
fn accepted_loading_chat_routes_ui_typing_and_survives_transport_close() -> anyhow::Result<()> {
    use super::*;
    use bri_ui::input::{InputEvent, Key, Modifiers};
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (800, 600))?;
    let simulation = bri_sim::simulation::Simulation::new(
        bri_world::World::new("Loading".into(), "fixture".into(), vec![[1.; 4]]),
        bri_sim::testing::definitions(),
        Vec::new(),
    )?;
    let server = {
        let _entered = app.runtime.enter();
        bri_net::server::start(
            bri_sim::session::Session::new(simulation),
            bri_net::server::ServerOptions {
                bind: "127.0.0.1:0".parse()?,
                environment: bri_package::environment::Environment::empty(),
                spawn_points: vec![glam::Vec3::ZERO],
                certificate: None,
                map_loader: None,
                packages: None,
            },
        )?
    };
    let identity =
        bri_identity::ClientIdentity::load_or_create(state.path().join("loading.identity"))?;
    let arrival = app.runtime.block_on(bri_net::client::Arrival::open(
        server.address,
        &bri_net::client::HostPin::from(&server.certificate[..]),
        "Bob".into(),
        None,
        &identity,
    ))?;
    // Establish the UI session token, but use the real accepted Arrival above.
    // This driver holds the loading phase; it does not claim the complete join.
    let id = app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::Lan,
        game_mode: None,
        max_players: 8,
        server_name: "Loading test".into(),
        password: String::new(),
        admin_password: String::new(),
        super_admin_password: String::new(),
    });
    app.ui.drain_actions();
    app.ui.apply_session(
        id,
        UiUpdate::Connection(ConnectionState::Loading {
            map: "Loading".into(),
            preview: IconRef::None,
            status: "DOWNLOADING ADD-ONS".into(),
            progress: 0.25,
        }),
    );
    app.ui.apply_session(id, UiUpdate::LoadingChat(true));
    app.net.arrival = Some(HeldArrival {
        id,
        address: server.address.to_string(),
        last_chat: arrival.chat_cursor,
        rows: Vec::new(),
        arrival,
    });
    app.ui.core.binds.bind(
        bri_ui::api::BindInput::Key(bri_ui::input::Chord::plain(Key::Letter('t'))),
        "globalChat",
    );
    app.ui.handle_input(InputEvent::KeyDown {
        key: Key::Letter('t'),
        mods: Modifiers::NONE,
        repeat: false,
    });
    app.ui.handle_input(InputEvent::KeyUp {
        key: Key::Letter('t'),
        mods: Modifiers::NONE,
    });
    app.ui.handle_input(InputEvent::Char('t'));
    app.ui.handle_input(InputEvent::Char('h'));
    app.dispatch()?;
    let wait = |app: &mut App, expected: &[&str]| -> anyhow::Result<()> {
        let start = std::time::Instant::now();
        loop {
            app.poll_arrival();
            if app
                .ui
                .core
                .talking
                .iter()
                .map(String::as_str)
                .eq(expected.iter().copied())
                && app
                    .ui
                    .core
                    .players
                    .iter()
                    .any(|p| p.name == "Bob" && p.loading)
            {
                return Ok(());
            }
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(5),
                "Missing authoritative typing: {:?}",
                app.ui.core.talking
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait(&mut app, &["Bob"])?;
    assert!(
        app.ui
            .core
            .players
            .iter()
            .any(|p| p.name == "Bob" && p.loading),
        "the accepted loading connection receives the authoritative roster"
    );
    assert!(
        app.network_view().is_none(),
        "loading typing needs no spawned body"
    );
    let named = app.ui.draw().cmds;
    app.ui.handle_input(InputEvent::KeyDown {
        key: Key::Return,
        mods: Modifiers::NONE,
        repeat: false,
    });
    app.dispatch()?;
    wait(&mut app, &[])?;
    assert_ne!(app.ui.draw().cmds, named);
    app.runtime.block_on(server.stop())?;
    // The same closed-writer boundary occurs when a successful game join
    // replaces its loading connection. A late typing edge is UI presence,
    // never an application-fatal network operation.
    let start = std::time::Instant::now();
    while app
        .net
        .arrival
        .as_ref()
        .context("Loading arrival ended before the transport-close regression")?
        .arrival
        .talking(false)
        .is_ok()
    {
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(5),
            "loading writer never closed"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    app.ui.core.request(UiAction::StartTyping);
    app.dispatch()?;
    app.ui.core.request(UiAction::StopTyping);
    app.dispatch()?;
    app.net.arrival.take();
    Ok(())
}

#[test]
fn body_threads_hold_until_replaced_or_root() {
    let mut threads = std::collections::BTreeMap::new();
    // An image's own thread 0 and the image-bound thread 2 are not body
    // threads.
    assert!(!super::play_free_thread(
        &mut threads,
        7,
        0,
        "fire",
        Some(0),
        1.0
    ));
    assert!(!super::play_free_thread(
        &mut threads,
        7,
        2,
        "plant",
        None,
        1.0
    ));
    assert!(threads.is_empty());
    assert!(super::play_free_thread(
        &mut threads,
        7,
        0,
        "jump",
        None,
        1.0
    ));
    assert!(super::play_free_thread(
        &mut threads,
        7,
        3,
        "talk",
        None,
        1.5
    ));
    assert!(super::play_free_thread(
        &mut threads,
        7,
        0,
        "plant",
        None,
        2.0
    ));
    let sequences = |threads: &std::collections::BTreeMap<u64, super::AvatarThreads>| {
        threads[&7]
            .iter()
            .map(|t| t.as_ref().map(|t| (t.sequence.clone(), t.started_at)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sequences(&threads),
        vec![
            Some(("plant".into(), 2.0)),
            None,
            None,
            Some(("talk".into(), 1.5)),
        ]
    );
    assert!(super::play_free_thread(
        &mut threads,
        7,
        0,
        "Root",
        None,
        3.0
    ));
    assert!(super::play_free_thread(
        &mut threads,
        7,
        3,
        "root",
        None,
        3.0
    ));
    assert!(threads.is_empty());
}
/// A host's report reaches the Report window as plain text, a cell for
/// every column in order and team names in their paint.
#[test]
fn a_score_report_shows_in_column_order_as_plain_text() {
    use bri_package_runtime::report::{Report, ReportColumn, ReportRow, ReportSection};
    let report = Report {
        title: "End of Round Report".into(),
        banner: Some("VICTORY".into()),
        columns: ["score", "kills"]
            .map(|k| ReportColumn {
                key: k.into(),
                title: k.to_uppercase(),
            })
            .into(),
        sections: vec![ReportSection {
            title: "Teams:".into(),
            rows: vec![ReportRow {
                key: "team:1".into(),
                name: "<b>Blue".into(),
                color: Some(1),
                cells: [("kills".to_string(), "2".to_string())].into(),
            }],
        }],
    };
    let view = super::report_view(&report, &[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
    assert_eq!(view.columns, ["SCORE", "KILLS"]);
    let row = &view.sections[0].rows[0];
    assert_eq!(row.name, "‹b›Blue");
    assert_eq!(row.color, Some([0, 0, 255, 255]));
    assert_eq!(row.cells, ["", "2"]);
}
/// A first-person image sits in the view's frame, so it stays put on
/// screen however a seat pitches, rolls or loops: the frame's axes are
/// the rendered camera's.
#[test]
fn a_first_person_image_stays_on_screen_through_a_loop() {
    use super::{Vec3, rolled_view_basis};
    // A held item's eye offset: right, forward and down of the eye.
    let offset = Vec3::new(0.5, -0.4, -1.1);
    let eye = Vec3::new(3.0, 40.0, -7.0);
    for (yaw, pitch, roll) in [
        (0.0, 0.0, 0.0),
        (0.7, 1.2, 0.0),
        (-2.1, 0.3, 2.8),
        (1.4, -1.5, -3.1),
        (0.2, 0.1, std::f32::consts::PI),
    ] {
        let frame = crate::controls::view_frame(eye, yaw, pitch, roll).unwrap();
        let (forward, right, up) = rolled_view_basis(yaw, pitch, roll);
        let placed = frame.transform_point3(offset) - eye;
        let on_screen = Vec3::new(placed.dot(right), placed.dot(up), -placed.dot(forward));
        assert!(
            on_screen.abs_diff_eq(offset, 1e-4),
            "yaw {yaw} pitch {pitch} roll {roll}: {on_screen} vs {offset}"
        );
    }
}
#[test]
fn a_broken_bulb_switches_off_its_lights_and_rules_tint_the_rest() {
    use super::{BTreeSet, Vec3, map_light_tints};
    use bri_render::map_lighting::MapLight;
    use bri_sim::session::MapLightRule;
    let light = |x: f32, z: f32| MapLight {
        position: [x, 10.0, z],
        color: [1.0; 3],
        inner: 0.0,
        outer: 30.0,
        channel: Some(0),
    };
    // The bulb at x = 0 and the positions v20's Bedroom fit gives its
    // lights: 5.9, 11.8 and 19.9 units off. One light across the room.
    // Two tubes at x = 100 and 107 fit as one light between them.
    let lights = [
        light(5.9, 0.0),
        light(0.0, 11.8),
        light(-19.9, 0.0),
        light(60.0, 0.0),
        light(104.0, 14.0),
    ];
    let shapes = [
        (7u32, Vec3::new(0.0, 10.0, 0.0)),
        (8, Vec3::new(100.0, 10.0, 0.0)),
        (9, Vec3::new(107.0, 10.0, 0.0)),
    ];
    let rule = MapLightRule {
        position: [60.0, 10.0, 0.0],
        radius: 2.0,
        tint: [1.0, 0.0, 0.0],
    };
    let whole = map_light_tints(&lights, &shapes, &BTreeSet::new(), &[rule]);
    assert_eq!(whole, [Vec3::ONE, Vec3::ONE, Vec3::ONE, Vec3::X, Vec3::ONE]);
    let broken = map_light_tints(&lights, &shapes, &BTreeSet::from([7, 8]), &[rule]);
    assert_eq!(
        broken,
        [
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::X,
            Vec3::splat(0.5)
        ]
    );
    let both = map_light_tints(&lights, &shapes, &BTreeSet::from([8, 9]), &[]);
    assert_eq!(both[4], Vec3::ZERO);
    // An Add-On cannot light a broken bulb again.
    let lit = MapLightRule {
        position: [0.0, 10.0, 0.0],
        radius: 30.0,
        tint: [2.0; 3],
    };
    assert_eq!(
        map_light_tints(&lights, &shapes, &BTreeSet::from([7]), &[lit])[0],
        Vec3::ZERO
    );
}
/// Max, v0.1.9: holding a jeep with the Gravity Gun, the wheel
/// switched tools instead of reeling. Fire on foot goes to the
/// building path, which never told `controls` the trigger was down, so
/// the tool never got the wheel. The trigger is noted before routing.
#[test]
fn the_trigger_is_noted_whichever_path_takes_the_click() {
    use bri_ui::api::{GameAction, HeldControl, UiAction};
    let mut c = super::Controls::default();
    let fire = |down| {
        UiAction::Game(GameAction::Held {
            control: HeldControl::Fire,
            down,
        })
    };
    assert!(
        super::building_action(&fire(true)),
        "on foot, building takes the click"
    );
    super::note_trigger(&mut c, &fire(true));
    assert!(c.held(HeldControl::Fire));
    super::note_trigger(&mut c, &UiAction::Game(GameAction::DropTool));
    assert!(c.held(HeldControl::Fire), "other actions leave it");
    super::note_trigger(&mut c, &fire(false));
    assert!(!c.held(HeldControl::Fire));
}
/// Max, v0.1.10: "gravity gun scrolling still switches tool instead of
/// letting me reel in or out whatever i am currently grabbed on to".
/// Every frame `follow_control` told `controls` the player was in
/// control of their body, which dropped the held trigger, so the tool
/// never claimed the wheel. Here the real UI takes the mouse, and each
/// frame runs as the game's does: actions drained and the trigger
/// noted, control followed, the held tool's wheel claimed.
#[test]
fn rolling_the_wheel_with_the_trigger_held_reels_and_never_switches_tools() {
    use super::{PathBuf, Ui, UiUpdate};
    use bri_ui::{
        api::{BindInput, GameAction, HeldControl, UiAction},
        binds::Platform,
        geom::Rect,
        input::{InputEvent, MouseButton},
        schema::UiPack,
        screens::ctrl,
        ui::UiConfig,
    };
    let mut pack = UiPack::default();
    for name in ["PlayGui", "LoadingGui"] {
        pack.layouts.insert(
            name.into(),
            ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 480)),
        );
    }
    let mut ui = Ui::new(
        std::rc::Rc::new(bri_ui::pack::Pack::from_parts(pack, PathBuf::new())),
        UiConfig {
            size: (1280, 960),
            scale: Some(2.0),
            platform: Platform::Windows,
        },
        bri_ui::api::Settings {
            binds: Some(vec![]),
            mouse_type: 2,
            ..Default::default()
        },
    );
    ui.core.binds.bind(BindInput::Wheel, "scrollInventory");
    ui.core
        .binds
        .bind(BindInput::Mouse(MouseButton::Left), "mouseFire");
    ui.apply(UiUpdate::Connection(bri_ui::api::ConnectionState::InGame {
        server_name: "Test".into(),
        max_players: 8,
        local: true,
        single_player: true,
        admin: true,
    }));
    ui.drain_actions();
    let mut controls = super::Controls::default();
    let mut tool_wheel = None;
    let mut frame = |ui: &mut Ui, controls: &mut super::Controls| -> Vec<UiAction> {
        let actions: Vec<_> = ui.drain_actions().into_iter().map(|(_, a)| a).collect();
        for action in &actions {
            super::note_trigger(controls, action);
            if let UiAction::Game(action) = action {
                controls.action(action);
            }
        }
        controls.follow(bri_sim::session::ControlObject::Player, 1, None);
        super::claim_wheel(ui, &mut tool_wheel, Some("gravity-gun-rules:reel".into()));
        actions
    };
    let reels = |actions: &[UiAction]| {
        actions
            .iter()
            .filter(|a| matches!(a, UiAction::Game(GameAction::ToolWheel { .. })))
            .count()
    };
    let (x, y) = (640.0, 480.0);
    let button = MouseButton::Left;
    // Grab: the trigger held over many frames stays held.
    ui.handle_input(InputEvent::MouseDown { button, x, y });
    for _ in 0..10 {
        frame(&mut ui, &mut controls);
    }
    assert!(
        controls.held(HeldControl::Fire),
        "the trigger is still held"
    );
    // Rolled forward and back: each notch reels, nothing else moves.
    for delta in [1.0, 1.0, -1.0] {
        ui.handle_input(InputEvent::Wheel { delta });
        let actions = frame(&mut ui, &mut controls);
        assert_eq!(
            actions,
            vec![UiAction::Game(GameAction::ToolWheel {
                notches: delta as i32
            })],
            "only the tool sees the wheel"
        );
    }
    // Let go: the wheel is the inventory's again.
    ui.handle_input(InputEvent::MouseUp { button, x, y });
    frame(&mut ui, &mut controls);
    assert!(!controls.held(HeldControl::Fire));
    ui.handle_input(InputEvent::Wheel { delta: 1.0 });
    assert_eq!(reels(&frame(&mut ui, &mut controls)), 0);
}
#[test]
fn only_a_steering_seat_drives_its_vehicle() {
    let steers = |yes: bool| move |_: u64, seat: usize| yes && seat == 0;
    assert_eq!(super::driven_vehicle(Some((7, 0)), steers(true)), Some(7));
    assert_eq!(
        super::driven_vehicle(Some((7, 1)), steers(true)),
        None,
        "a passenger"
    );
    assert_eq!(
        super::driven_vehicle(Some((7, 2)), |_, seat| seat == 2),
        Some(7),
        "an authored control seat need not be first"
    );
    // A tumble's seat: its rider is drawn from the host's poses.
    assert_eq!(
        super::driven_vehicle(Some((7, 0)), steers(false)),
        None,
        "a tumble"
    );
    assert_eq!(super::driven_vehicle(None, steers(true)), None);
}
#[test]
fn the_own_body_hides_only_once_the_camera_reaches_the_eye() {
    use bri_ui::api::GameAction;
    let mut c = super::Controls::default();
    c.action(&GameAction::ToggleFirstPerson { fast: false });
    c.advance_view(1.0);
    assert!(super::draws_third_person(&c, true));
    c.action(&GameAction::ToggleFirstPerson { fast: false });
    c.advance_view(0.1);
    assert!(
        super::draws_third_person(&c, true),
        "halfway in, the body still draws"
    );
    c.advance_view(0.1);
    assert!(!super::draws_third_person(&c, true));
    assert!(
        super::draws_third_person(&c, false),
        "the dead see their body"
    );
    c.action(&GameAction::ToggleFirstPerson { fast: false });
    c.advance_view(1.0 / 60.0);
    assert!(
        super::draws_third_person(&c, true),
        "the body shows as soon as the camera starts out"
    );
}
/// Max, a16: in the Tutorial's horse lesson (no jet on foot) the jet
/// key never reached the horse, so the rider could not get off.
#[test]
fn a_tutorial_rider_still_sends_jet_and_jump_to_the_mount() {
    let no_jet = bri_sim::session::Abilities {
        run: true,
        jump: false,
        jet: false,
    };
    let pressed = bri_sim::player::MoveInput {
        forward: 1.0,
        jump: true,
        jet: true,
        ..Default::default()
    };
    let riding = super::rider_input(no_jet, pressed, true);
    assert!(
        riding.jet && riding.jump,
        "dismount and horse jump reach the mount"
    );
    let walking = super::rider_input(no_jet, pressed, false);
    assert!(
        !walking.jet && !walking.jump,
        "the lesson's limits still hold on foot"
    );
    assert_eq!(walking.forward, 1.0);
}
/// Found by the screen harness: a joined guest's Player List read
/// "127.0.0.1:28000 - 2/64 Players" instead of the host's name and size.
#[test]
fn a_joined_server_goes_by_its_listed_name_and_size() {
    let listing = |name: &str, max_players| bri_net::protocol::Listing {
        name: name.into(),
        map: "Bedroom".into(),
        players: 1,
        max_players,
    };
    assert_eq!(
        super::joined_server(&listing("Max's Build Server", 12), "127.0.0.1:28000", 64),
        ("Max's Build Server".to_string(), 12)
    );
    // A listing without a name or size keeps what the join had.
    assert_eq!(
        super::joined_server(&listing("  ", 0), "10.0.0.5:28000", 64),
        ("10.0.0.5:28000".to_string(), 64)
    );
}
#[test]
fn looking_straight_down_or_past_it_keeps_turning_with_the_yaw() {
    use glam::Vec3;
    use std::f32::consts::FRAC_PI_2;
    // v20's look limits are exactly +-90 degrees; the chase camera adds
    // cameraTilt (0.261) past that.
    for pitch in [-FRAC_PI_2 - 0.261, -FRAC_PI_2, -1.2, 0.0, FRAC_PI_2] {
        for yaw in [0.0f32, 1.0, -2.5] {
            let (forward, right, up) = super::view_basis(yaw, pitch);
            for v in [forward, right, up] {
                assert!(v.is_finite() && (v.length() - 1.0).abs() < 1e-5);
            }
            assert!(forward.dot(right).abs() < 1e-5 && forward.dot(up).abs() < 1e-5);
            assert!(right.y.abs() < 1e-6, "the horizon stays level");
            let camera = bri_render::scene::Camera::oriented(
                [0.0; 3],
                forward.to_array(),
                up.to_array(),
                1.5,
                1.0,
                0.05,
                100.0,
            );
            assert!(camera.view_projection.iter().all(|v| v.is_finite()));
        }
    }
    // Straight down, turning spins the view (no snap to a fixed roll).
    let (_, a, _) = super::view_basis(0.0, -FRAC_PI_2);
    let (_, b, _) = super::view_basis(1.0, -FRAC_PI_2);
    assert!(a.angle_between(b) > 0.99);
    // The chase camera passes over the head smoothly.
    let (before, _, _) = super::view_basis(0.3, -FRAC_PI_2 + 0.01);
    let (after, _, _) = super::view_basis(0.3, -FRAC_PI_2 - 0.01);
    assert!(before.angle_between(after) < 0.021);
    assert!(after.dot(Vec3::new(0.3f32.sin(), 0.0, -0.3f32.cos())) < 0.0);
}
#[test]
fn fov_is_horizontal_like_torque() {
    let aspect = 16.0 / 9.0;
    let fov_y = super::vertical_fov(90f32.to_radians(), aspect);
    // The projected width at fov_y and this aspect spans 90 degrees.
    let across = 2.0 * ((fov_y * 0.5).tan() * aspect).atan();
    assert!((across.to_degrees() - 90.0).abs() < 1e-3, "{across}");
    assert!(fov_y.to_degrees() < 60.0);
}

#[test]
fn third_person_camera_keeps_the_pivot_centered_at_the_downward_limit() {
    use glam::Vec3;
    use std::f32::consts::FRAC_PI_2;
    let controls = super::Controls::default();
    let (_, pivot, tilt) = super::pivot_camera(
        2.65,
        1.0,
        super::PLAYER_CAMERA,
        Vec3::new(3.0, 1.0, -2.0),
        1.0,
    );
    for yaw in [0.0, 1.0, -2.5] {
        for input_pitch in [
            -FRAC_PI_2,
            -FRAC_PI_2 + tilt - 0.001,
            -FRAC_PI_2 + tilt + 0.001,
            -1.2,
            0.0,
            FRAC_PI_2,
        ] {
            for roll in [0.0, 0.3] {
                let look = crate::portal_view::leaned((yaw, input_pitch, roll), tilt);
                let (forward, _, _) = super::rolled_view_basis(look.0, look.1, look.2);
                // Full chase distance and collision-shortened booms must keep
                // looking at the same anchor, including through vertical.
                for distance in [8.0, 2.0, 0.5] {
                    let eye = pivot - forward * distance;
                    let (eye, yaw, pitch, roll) = super::finish_camera(&controls, eye, look, 0.0);
                    let frame = crate::controls::view_frame(eye, yaw, pitch, roll).unwrap();
                    let anchor = frame.inverse().transform_point3(pivot);
                    assert!(
                        anchor.x.abs() < 1e-4 && anchor.y.abs() < 1e-4,
                        "pivot drift: input {input_pitch}, distance {distance}, anchor {anchor}"
                    );
                    assert!((anchor.z + distance).abs() < 1e-4);
                }
            }
        }
    }
}
#[test]
fn saved_pins_are_keyed_by_the_typed_host() {
    assert_eq!(
        super::target_host("play.example.com:28000"),
        "play.example.com"
    );
    assert_eq!(super::target_host("[2001:db8::1]:28000"), "2001:db8::1");
    assert_eq!(super::target_host("203.0.113.10:28001"), "203.0.113.10");
}
#[test]
fn small_state_files_update_in_place() {
    let dir = std::env::temp_dir().join(format!("bri-recent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("state.json");
    for address in ["a.example.com", "b.example.com", "A.example.com"] {
        super::update_small_json(&file, |list: &mut Vec<String>| {
            list.retain(|a| !a.eq_ignore_ascii_case(address));
            list.insert(0, address.to_string());
        })
        .unwrap();
    }
    let list: Vec<String> = super::read_small_json(&file).unwrap();
    assert_eq!(list, ["A.example.com", "b.example.com"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
/// Each game is told only about its own state folder's damaged files, so
/// one running beside another (as tests do) never takes the other's.
#[test]
fn damaged_state_files_are_told_to_their_own_state_folder() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for dir in [&one, &two] {
        std::fs::write(dir.path().join("servers.json"), b"{ torn").unwrap();
        assert!(super::read_small_json::<Vec<String>>(&dir.path().join("servers.json")).is_none());
    }
    let told = super::take_damaged_files(two.path());
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, two.path().join("servers.json"));
    let told = super::take_damaged_files(one.path());
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, one.path().join("servers.json"));
    assert!(super::take_damaged_files(one.path()).is_empty());
}
use crate::testing::content_root::ContentRoot;
/// Run the app until `ready`. Waits follow the game, not the wall clock:
/// one fails when the server has run ten seconds of game time without
/// `ready`, or when neither loading nor the server has moved for two
/// minutes (a stopped game, not a machine busy building something else).
fn until(
    app: &mut super::App,
    what: &str,
    ready: impl Fn(&super::App) -> bool,
) -> anyhow::Result<()> {
    use super::*;
    const TICKS: u64 = 1200;
    const STALL: std::time::Duration = std::time::Duration::from_secs(120);
    let moved = |app: &super::App| (app.loading_revision(), app.network_view().map(|v| v.tick));
    let mut previous = std::time::Instant::now();
    let mut seen = moved(app);
    let mut since = previous;
    let mut first_tick = None;
    loop {
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("{what} failed: {reason}");
        }
        if ready(app) {
            return Ok(());
        }
        let now_seen = moved(app);
        if now_seen != seen {
            seen = now_seen;
            since = now;
        }
        let tick = seen.1;
        first_tick = first_tick.or(tick);
        ensure!(
            tick.zip(first_tick).is_none_or(|(t, f)| t - f < TICKS),
            "{what} timed out after {TICKS} server ticks: {:?}",
            app.ui.core.conn
        );
        ensure!(
            since.elapsed() < STALL,
            "{what} stopped advancing: {:?}",
            app.ui.core.conn
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
crate::testing::synthetic_and_content!(
    ContentRoot: app_weapon_effect_path_consumes_cues_once_and_syncs_projectile_trails,
    native_weapon_catalog_startup_and_headless_host,
    a_save_covers_the_world_as_the_host_took_it,
    a_movement_fault_ends_the_session_not_the_game,
);

/// Save Bricks' build is the world when the host answered; a brick placed
/// while the file is still being written is not saved, so leaving still
/// asks about it.
fn a_save_covers_the_world_as_the_host_took_it(f: &ContentRoot) -> anyhow::Result<()> {
    use super::*;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (320, 240))?;
    app.ui.core.request(UiAction::HostGame {
        map: "v20/add-ons/map_bedroom/bedroom.mis".into(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "Save revision test".into(),
        password: String::new(),
        admin_password: "headless-admin-fixture".into(),
        super_admin_password: "headless-super-fixture".into(),
    });
    until(&mut app, "Hosting", |app| {
        app.net
            .attempt
            .as_ref()
            .is_some_and(|a| a.entered && a.view.is_some())
    })?;
    let mut a = app.net.attempt.take().context("no game")?;
    let taken = a.view.as_ref().context("no view")?.world_revision;
    let map = a.view.as_ref().context("no view")?.world.map_id.clone();
    // The host's answer came at `taken`; the write is queued.
    app.files.file_jobs.enqueue(crate::saves::Request {
        id: 9001,
        session: Some(a.id),
        action: UiAction::SaveBricks {
            name: "Covered.world.json".into(),
            description: String::new(),
            events: true,
            ownership: true,
            overwrite: false,
        },
        build: Some(Box::new(bri_world::build::SavedBuild::new(
            bri_world::World::new("Covered".into(), map, vec![[1.0; 4]]),
        ))),
        revision: Some(taken),
    })?;
    // A brick lands before the file is written.
    a.view.as_mut().context("no view")?.world_revision = taken + 1;
    a.settling = None;
    app.net.attempt = Some(a);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while app.files.save_picture.is_none() {
        ensure!(
            std::time::Instant::now() < deadline,
            "the save was never written"
        );
        app.poll_files();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut a = app.net.attempt.take().context("no game")?;
    assert_eq!(a.saved_revision, Some(taken));
    app.track_unsaved(&mut a);
    app.net.attempt = Some(a);
    assert!(
        app.ui.core.unsaved_changes,
        "the brick placed while saving counts as saved"
    );
    Ok(())
}

/// A fault in the local player's movement (here, a look that is not a
/// number, which the predictor refuses) ends the session with its reason,
/// as a network fault does; the frame itself succeeds, so the game window
/// stays open on the failure screen instead of closing.
fn a_movement_fault_ends_the_session_not_the_game(f: &ContentRoot) -> anyhow::Result<()> {
    use super::*;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (320, 240))?;
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "Movement fault test".into(),
        password: String::new(),
        admin_password: "movement-fault-admin".into(),
        super_admin_password: "movement-fault-super".into(),
    });
    let start = std::time::Instant::now();
    let mut previous = start;
    while !(app.motion.predicting() && app.net.attempt.as_ref().is_some_and(|a| a.entered)) {
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "never entered: {:?}",
            app.ui.core.conn
        );
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("hosting failed: {reason}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    app.controls.yaw = f32::NAN;
    // Long enough for a prediction tick to run the bad input.
    app.tick(Duration::from_millis(100))?;
    let ConnectionState::Failed { reason } = &app.ui.core.conn else {
        anyhow::bail!("the session went on: {:?}", app.ui.core.conn);
    };
    ensure!(
        reason.contains("look"),
        "the movement fault's reason: {reason}"
    );
    ensure!(app.net.attempt.is_none(), "the session ended");
    Ok(())
}

fn app_weapon_effect_path_consumes_cues_once_and_syncs_projectile_trails(
    f: &ContentRoot,
) -> anyhow::Result<()> {
    use super::*;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (320, 240))?;
    let trail = app
        .content
        .weapons
        .pack
        .projectiles
        .values()
        .find(|projectile| !projectile.trail.is_empty())
        .context("Native weapon pack has no projectile trails")?;
    let mut view = bri_sim::session::WeaponView::default();
    view.projectiles.push(bri_weapons::Projectile {
        paint: None,
        heading: None,
        bounces: 0,
        fuse_started: None,
        spawned: 0,
        id: 1,
        definition: trail.id.clone(),
        source: bri_weapons::ActorId(1),
        position: Vec3::new(0., 1., 0.),
        velocity: Vec3::NEG_Z,
        scale: 1.,
        age: 0,
        bounced: false,
        stuck: false,
        stuck_to: None,
        origin: Vec3::ZERO,
        was_thrown: false,
    });
    let emitter = app
        .fx
        .weapon_effects
        .world()
        .pack()
        .library
        .emitters
        .iter()
        // Finite, and sure to emit within the first 0.1 s step.
        .find(|emitter| emitter.lifetime > 0. && emitter.period + emitter.period_variance <= 0.1)
        .context("Native effects pack has no finite emitter")?
        .id
        .clone();
    let cue = bri_sim::presentation::Cue {
        id: 1,
        tick: 1,
        position: [0., 1., 0.],
        kind: bri_sim::presentation::CueKind::WeaponEffect {
            source: bri_weapons::TargetId::Map(0),
            definition: emitter,
            node: String::new(),
            seconds: 0.,
            image: None,
            hand: None,
            direction: None,
            contact: None,
            scale: 1.,
        },
    };
    app.queue_weapon_cue(cue.clone());
    app.update_weapon_effects(&view, 0.1)?;
    assert_eq!(app.fx.weapon_effects.cue_cursor(), 1);
    assert_eq!(app.weapon_effect_diagnostics().accepted_cues, 1);
    assert!(app.fx.weapon_effects.world().particle_count() > 0);
    let accepted = app.weapon_effect_diagnostics().accepted_cues;
    app.queue_weapon_cue(cue.clone());
    app.update_weapon_effects(&view, 0.)?;
    assert_eq!(app.weapon_effect_diagnostics().accepted_cues, accepted);
    assert_eq!(app.weapon_effect_diagnostics().duplicate_cues, 1);
    assert_eq!(app.fx.weapon_effects.attachment_count(), 1);

    let attached = bri_sim::presentation::Cue {
        id: 2,
        tick: 2,
        position: [0., 1., 0.],
        kind: bri_sim::presentation::CueKind::WeaponEffect {
            source: bri_weapons::TargetId::Actor(bri_weapons::ActorId(1)),
            definition: app
                .fx
                .weapon_effects
                .world()
                .pack()
                .library
                .emitters
                .iter()
                .find(|emitter| emitter.lifetime > 0.)
                .unwrap()
                .id
                .clone(),
            node: "muzzlePoint".into(),
            seconds: 0.2,
            image: Some("v20.image.missing-pose-test".into()),
            hand: Some(0),
            direction: None,
            contact: None,
            scale: 1.,
        },
    };
    app.queue_weapon_cue(attached.clone());
    app.update_weapon_effects(&view, 0.1)?;
    assert_eq!(
        app.weapon_effect_backlog().0,
        1,
        "cue waits for a sampled mount"
    );
    assert_eq!(app.fx.weapon_effects.cue_cursor(), 1);
    app.update_weapon_effects(&view, 0.25)?;
    app.update_weapon_effects(&view, 0.25)?;
    assert_eq!(app.weapon_effect_backlog().0, 0);
    assert_eq!(app.fx.weapon_effects.cue_cursor(), 2);
    assert_eq!(app.weapon_effect_diagnostics().missing_poses, 1);
    app.queue_weapon_cue(attached);
    app.update_weapon_effects(&view, 0.)?;
    assert_eq!(app.weapon_effect_diagnostics().missing_poses, 1);
    assert_eq!(app.weapon_effect_backlog().0, 1);
    app.update_weapon_effects(&view, 0.25)?;
    app.update_weapon_effects(&view, 0.25)?;
    assert_eq!(app.weapon_effect_diagnostics().duplicate_cues, 2);

    app.reset_weapon_effect_session(999, 2);
    app.queue_weapon_cue(cue);
    app.update_weapon_effects(&view, 0.)?;
    assert_eq!(app.fx.weapon_effects.cue_cursor(), 2);
    assert_eq!(app.weapon_effect_diagnostics().duplicate_cues, 1);
    assert_eq!(app.fx.weapon_effects.attachment_count(), 1);
    app.disconnect();
    assert_eq!(app.fx.weapon_effects.cue_cursor(), 0);
    assert_eq!(app.fx.weapon_effects.world().source_count(), 0);
    Ok(())
}

/// The base game's items (ids outside any Add-On's namespace) the
/// root's base weapons package carries.
fn base_weapon_items(root: &std::path::Path) -> anyhow::Result<usize> {
    let dir = bri_package::packages::PackageSet::load_root(root)?.role_dir(root, "weapons")?;
    let pack = bri_weapons::Pack::from_json(&std::fs::read(dir.join("weapons.json"))?)?;
    Ok(pack.items.keys().filter(|id| !id.contains(':')).count())
}

#[test]
#[ignore = "requires generated v20 content"]
fn the_stock_weapons_pack_has_v20s_21_items() -> anyhow::Result<()> {
    assert_eq!(base_weapon_items(&ContentRoot::content()?.root)?, 21);
    Ok(())
}

fn native_weapon_catalog_startup_and_headless_host(f: &ContentRoot) -> anyhow::Result<()> {
    use super::*;
    let state_dir = f.state()?;
    let state = state_dir.path().to_path_buf();
    let mut app = App::load(&f.root, &state, (960, 720))?;
    assert_eq!(
        app.content.paths.effects_runtime.canonicalize()?,
        bri_package::packages::PackageSet::load_root(&f.root)?
            .role_dir(&f.root, "effects_runtime")?
            .canonicalize()?
    );
    // The base pack's items, plus any a loaded Add-On adds (the default
    // Add-Ons, once a checkout's content has them installed).
    let items = &app.content.weapons.pack.items;
    let base = items.keys().filter(|id| !id.contains(':')).count();
    assert_eq!(base, base_weapon_items(&f.root)?);
    // Authored hidden items remain usable by scripts and physics, but are
    // deliberately absent from player-facing item selectors.
    let selectable: BTreeSet<_> = items
        .iter()
        .filter(|(_, item)| !item.hidden)
        .map(|(id, _)| id.clone())
        .collect();
    assert_eq!(app.build.tool_ui.server_catalog().items, selectable);
    assert_eq!(
        app.content.datablocks["ItemData"]
            .iter()
            .map(|item| item.id.clone())
            .collect::<BTreeSet<_>>(),
        selectable
    );
    assert_eq!(
        app.content
            .item_physics
            .bounds
            .keys()
            .collect::<BTreeSet<_>>(),
        items.keys().collect::<BTreeSet<_>>()
    );
    app.ui.core.request(UiAction::HostGame {
        map: "v20/add-ons/map_bedroom/bedroom.mis".into(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "Weapon catalog test".into(),
        password: String::new(),
        admin_password: "headless-admin-fixture".into(),
        super_admin_password: "headless-super-fixture".into(),
    });
    // Waits follow the game, not the wall clock: one fails when the
    // server has run ten seconds of game time without `ready`, or when
    // neither loading nor the server has moved for two minutes (a stopped
    // game, not a machine busy building something else).
    until(&mut app, "Headless host", |app| {
        let Some(view) = app.network_view() else {
            return false;
        };
        let Some(inventory) = view.tools.get(&view.owner) else {
            return false;
        };
        for (slot, expected) in bri_weapons::CORE_TOOLS[..3].iter().enumerate() {
            assert_eq!(inventory.slots[slot].as_deref(), Some(*expected));
        }
        true
    })?;
    until(&mut app, "Inventory action", |a| {
        a.ui.core.admin.snapshot.is_some()
    })?;
    assert_eq!(
        app.ui.core.admin.snapshot.as_ref().unwrap().role,
        bri_ui::models::admin::AdminRole::SuperAdmin
    );
    assert!(
        app.ui
            .core
            .admin
            .snapshot
            .as_ref()
            .unwrap()
            .players
            .iter()
            .any(|player| player.owner && player.persistent_identity)
    );
    let stored_identity =
        bri_identity::ClientIdentity::load_or_create(state.join("client.identity"))?;
    let original_public_key = *stored_identity.public_key();
    app.ui.core.request(UiAction::OpenAdmin);
    until(&mut app, "Inventory action", |a| {
        !a.ui.core.admin.busy() && a.ui.stack().contains(&ScreenId::Admin)
    })?;
    app.ui
        .core
        .admin_request(bri_ui::models::admin::AdminAction::RequestBrickGroups)
        .context("Host could not request original brick management list")?;
    until(&mut app, "Inventory action", |a| {
        !a.ui.core.admin.busy() && a.pending_requests() == 0
    })?;
    assert!(app.ui.core.admin.groups.is_empty());
    app.ui
        .core
        .admin_request(bri_ui::models::admin::AdminAction::RequestBans)
        .context("Host could not request persistent ban list")?;
    until(&mut app, "Inventory action", |a| {
        !a.ui.core.admin.busy() && a.pending_requests() == 0
    })?;
    assert!(app.ui.core.admin.bans.is_empty());
    assert!(
        app.ui.core.admin.status.is_empty(),
        "Ban query was not accepted: {}",
        app.ui.core.admin.status
    );
    app.ui
        .core
        .admin_request(bri_ui::models::admin::AdminAction::SetPassword {
            slot: bri_ui::models::admin::AdminPasswordSlot::Admin,
            password: bri_ui::models::admin::AdminSecret("changed-admin-fixture".into()),
        })
        .context("Host could not change administrator password")?;
    until(&mut app, "Inventory action", |a| {
        !a.ui.core.admin.busy() && a.pending_requests() == 0
    })?;
    assert!(app.ui.core.admin.status.contains("accepted"));
    assert!(
        !app.ui
            .core
            .admin
            .available(bri_ui::models::admin::AdminFeature::Ban)
    );
    assert_eq!(app.ui.core.hud.tools.len(), 5);
    assert_eq!(
        app.ui.core.hud.tools[2].as_ref().unwrap().id,
        bri_weapons::PRINTER
    );
    assert!(matches!(
        app.ui.core.hud.tools[2].as_ref().unwrap().icon,
        IconRef::External(_)
    ));
    app.ui.core.request(UiAction::UseTool { slot: 2 });
    until(&mut app, "Inventory action", |a| {
        a.network_view()
            .is_some_and(|v| v.tools[&v.owner].selected == Some(2))
            && a.pending_requests() == 0
    })?;
    // The HUD names a tool by its uiName as the pack writes it.
    let ui_name = |app: &App, id: &str| app.content.weapons.pack.items[id].ui_name.clone();
    assert_eq!(
        app.ui.core.hud.tool_name,
        ui_name(&app, bri_weapons::PRINTER)
    );
    app.ui.core.request(UiAction::UseTool { slot: 1 });
    until(&mut app, "Inventory action", |a| {
        a.network_view()
            .is_some_and(|v| v.tools[&v.owner].selected == Some(1))
            && a.pending_requests() == 0
    })?;
    // As written: v20 names it "wrench" (wrenchItem uiName), lower case.
    assert_eq!(
        app.ui.core.hud.tool_name,
        ui_name(&app, bri_weapons::WRENCH)
    );
    let owner = app.network_view().unwrap().owner;
    assert!(
        app.world_items.instances().any(|(identity, _)| {
            identity == crate::world_items::ItemIdentity::Mounted(owner, 0)
        })
    );
    assert_eq!(app.world_item_stats().missing_poses, 0);
    assert_eq!(app.world_item_stats().missing_bindings, 0);
    // A state-machine transition on the SAME mounted image must not cancel
    // the authored avatar thread; changing the actual equipment must.
    let mut animation_view = app.network_view().unwrap().clone();
    animation_view.tools.get_mut(&owner).unwrap().selected = None;
    animation_view.weapons.images.insert(
        owner,
        vec![bri_sim::session::MountedImage {
            paint: None,
            image: "v20.image.gunimage".into(),
            state: "Fire".into(),
            hand: 0,
        }],
    );
    let mut animations = BTreeMap::new();
    let mut identities = BTreeMap::new();
    let mut cues = VecDeque::from([(
        bri_sim::presentation::Cue {
            id: 1,
            tick: animation_view.tick,
            position: [0.; 3],
            kind: bri_sim::presentation::CueKind::WeaponAnimation {
                actor: owner,
                thread: 2,
                sequence: "armattack".into(),
                image_hand: None,
            },
        },
        0.,
        10.,
    )]);
    let mut discarded = 0;
    App::update_avatar_animation_inputs(
        &mut animations,
        &mut BTreeMap::new(),
        &mut identities,
        &mut cues,
        &mut discarded,
        &animation_view,
        0.01,
    );
    assert_eq!(animations[&owner].started_at, 10.);
    animation_view.weapons.images.get_mut(&owner).unwrap()[0].state = "Smoke".into();
    App::update_avatar_animation_inputs(
        &mut animations,
        &mut BTreeMap::new(),
        &mut identities,
        &mut cues,
        &mut discarded,
        &animation_view,
        0.01,
    );
    assert_eq!(animations[&owner].started_at, 10.);
    animation_view.weapons.images.get_mut(&owner).unwrap()[0].image = "v20.image.bowimage".into();
    App::update_avatar_animation_inputs(
        &mut animations,
        &mut BTreeMap::new(),
        &mut identities,
        &mut cues,
        &mut discarded,
        &animation_view,
        0.01,
    );
    assert!(animations.is_empty());
    app.ui.core.request(UiAction::Game(GameAction::DropTool));
    until(&mut app, "Inventory action", |a| {
        a.network_view()
            .is_some_and(|v| v.tools[&v.owner].slots[1].is_none())
            && a.pending_requests() == 0
    })?;
    assert!(app.ui.core.hud.tools[1].is_none());
    assert!(
        app.network_view()
            .unwrap()
            .weapons
            .drops
            .iter()
            .any(|d| d.item == bri_weapons::WRENCH)
    );
    let dropped = app.network_view().unwrap().weapons.drops.last().unwrap().id;
    assert!(
        app.world_items
            .instances()
            .any(|(identity, _)| { identity == crate::world_items::ItemIdentity::Drop(dropped) })
    );
    assert!(
        !app.world_items.instances().any(|(identity, _)| {
            identity == crate::world_items::ItemIdentity::Mounted(owner, 0)
        })
    );
    assert_eq!(app.world_item_stats().missing_poses, 0);
    assert_eq!(app.world_item_stats().missing_bindings, 0);
    app.disconnect();
    assert!(app.network_view().is_none());
    assert!(app.ui.core.admin.snapshot.is_none());
    assert_eq!(
        *bri_identity::ClientIdentity::load_or_create(state.join("client.identity"))?.public_key(),
        original_public_key,
    );
    assert_eq!(app.world_item_stats().cached_models, 0);
    assert_eq!(app.world_item_stats().geometry_slots, 0);
    assert!(app.world_items.instances().next().is_none());
    assert!(app.ui.core.hud.tools.iter().all(Option::is_none));
    assert!(!app.ui.core.hud.tool_active);
    assert!(app.build.building.is_none());
    Ok(())
}
#[test]
fn ghost_matches_v20_temp_brick_shells() {
    let mut scene = bri_render::scene::SceneData::default();
    scene
        .materials
        .push(bri_render::scene::Material::vertex_lit("literal", 0));
    for x in [0.0, 1.0, 0.0] {
        scene.vertices.push(bri_render::scene::SceneVertex {
            position: [x, 0.0, x - 1.0],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            lightmap_uv: [0.0; 2],
            color: [0.4, 0.6, 0.2, 0.5],
            fx: [0.; 4],
        });
    }
    scene.indices = vec![0, 1, 2];
    scene.batches.push(bri_render::scene::MeshBatch {
        zone: None,
        indices: 0..3,
        material: 0,
        center: [0.0; 3],
    });
    super::translucent_ghost(&mut scene, &Default::default());
    // Outside: paint x1.5, pushed 0.02 along the normal, forward winding.
    assert_eq!(scene.vertices[0].position, [0.0, 0.02, -1.0]);
    assert!((scene.vertices[0].color[0] - 0.6).abs() < 1e-6);
    assert!((scene.vertices[0].color[1] - 0.9).abs() < 1e-6);
    // Inside: black copy drawn first with reversed winding.
    assert_eq!(scene.vertices[3].color, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(scene.indices, vec![3, 5, 4, 0, 1, 2]);
    assert_eq!(scene.batches[0].indices, 0..6);
    let material = &scene.materials[0];
    assert_eq!(material.alpha, bri_render::scene::AlphaMode::Blend);
    assert!(material.temp_brick_flash);
    assert_eq!(
        material.parameters.map(|p| p[0]),
        Some([0.8, 0.3, 0.3, 0.0])
    );
}
/// A driver steers, and is predicted, by the steering prefs the host
/// uses (its copy, in the pose), never by a copy the host lacks; with
/// no pose yet, by their own, which the host assumes too.
#[test]
fn a_driver_is_predicted_with_the_hosts_steering_prefs() {
    let mut prefs = bri_ui::prefs::Prefs::default();
    assert_eq!(
        super::steering_in_use(None, &prefs),
        bri_sim::session::DEFAULT_STEERING,
        "the shipped prefs are the host's default"
    );
    prefs.set("$pref::Input::UseStrafeSteering", "1");
    assert_eq!(super::steering_in_use(None, &prefs), (true, false));
    let pose = bri_sim::session::VehiclePose {
        passage_frame: Default::default(),
        id: 1,
        tick: 3,
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        velocity: [0.0; 3],
        steering: 0.0,
        wheel_suspension: vec![],
        wheel_rotation: vec![],
        wheel_contact: vec![],
        wheel_tire: vec![],
        turret_aim: [0.0; 2],
        jetting: false,
        driver_jump_held: false,
        driver_reversing: false,
        driver_braking: false,
        angular_velocity: [0.0; 3],
        mouse_steering: [0.0; 2],
        driver_input: 0,
        driver_steering: (false, false),
        steering_quiet: 0,
        actor: None,
    };
    // The host has not heard (or lost) the change: it still steers by
    // the mouse, so the client predicts the mouse too.
    assert_eq!(super::steering_in_use(Some(&pose), &prefs), (false, false));
}
#[test]
fn temp_brick_options_colour_and_flash_the_ghost() {
    let mut prefs = bri_ui::prefs::Prefs::default();
    prefs.set("$pref::HUD::tempBrickOutsideUsePaintColor", "0");
    prefs.set("$pref::HUD::tempBrickOutsideGreen", "1");
    prefs.set("$pref::HUD::tempBrickInsideUsePaintColor", "1");
    prefs.set("$pref::HUD::tempBrickFlashTime", "2000");
    let look = crate::world_scene::TempBrickLook::from_prefs(&prefs);
    assert_eq!(look.outside, Some([0.0, 1.0, 0.0]));
    assert_eq!(look.inside, None);
    assert_eq!(look.flash_ms, 2000.0);
    assert_eq!(
        crate::world_scene::TempBrickLook::from_prefs(&Default::default()),
        Default::default()
    );
}
#[test]
fn world_and_weapon_effects_share_depth_order_and_nearest_light_budget() {
    use glam::Vec3;
    let particle = |z, texture| bri_fx_runtime::ParticleInstance {
        lit: false,
        plane_right: Vec3::ZERO,
        layout: Default::default(),
        position: Vec3::new(0., 0., z),
        size: 1.,
        color: Vec3::ONE.extend(1.),
        spin: 0.,
        axis: Vec3::ZERO,
        texture,
        blend: bri_fx_runtime::BlendMode::Alpha,
        depth_test: true,
    };
    let light = |id, x| bri_fx_runtime::LightSnapshot {
        handle: bri_fx_runtime::EffectHandle(id),
        position: Vec3::new(x, 0., 0.),
        color: Vec3::ONE,
        radius: 1.,
        cone: bri_content::presentation::ALL_ROUND,
    };
    let world = bri_fx_runtime::FrameEffects {
        particles: vec![particle(-3., 2)],
        lights: (0..bri_render::scene::MAX_POINT_LIGHTS)
            .map(|i| light(i as u64, 1000. + i as f32))
            .collect(),
    };
    let weapon = bri_fx_runtime::FrameEffects {
        particles: vec![particle(-1., 7)],
        lights: vec![light(9000, 1.)],
    };
    let actor = bri_fx_runtime::FrameEffects {
        particles: vec![],
        lights: vec![],
    };
    let others = [weapon.clone(), actor.clone()];
    let (combined, cuts) =
        super::combine_effect_frames(world.clone(), others, &[Vec3::ZERO], usize::MAX);
    assert_eq!(combined.particles[0].texture, 2);
    assert_eq!(combined.particles[1].texture, 7);
    assert_eq!(combined.lights.len(), bri_render::scene::MAX_POINT_LIGHTS);
    assert_eq!(combined.lights[0].handle.0, 9000);
    assert_eq!(cuts.lights, 1);
    assert_eq!(cuts.sprites, 0);
    // A mirror's eye far down the row keeps the lights beside it: the
    // farthest from the player is kept, the next nearest dropped.
    let mirror = Vec3::new(1000. + bri_render::scene::MAX_POINT_LIGHTS as f32, 0., 0.);
    let (combined, _) =
        super::combine_effect_frames(world, [weapon, actor], &[Vec3::ZERO, mirror], usize::MAX);
    let kept = |id: u64| combined.lights.iter().any(|l| l.handle.0 == id);
    assert!(kept(9000) && kept(bri_render::scene::MAX_POINT_LIGHTS as u64 - 1));
    assert!(!kept(0), "the light nearest neither eye goes");
}
/// Busy battles once closed the game: three effect worlds fed a renderer
/// sized for two, and an over-full frame was a render error. The renderer
/// is now sized from every world's limits, and a frame past its budget
/// loses its farthest sprites instead of failing.
#[test]
fn three_full_effect_worlds_fit_the_renderer_and_overflow_drops_the_farthest() {
    use glam::Vec3;
    let limits = bri_fx_runtime::EffectsLimits::default();
    let pack = bri_fx_runtime::testing::pack(|_| {});
    let worlds: Vec<_> = (0..3)
        .map(|seed| bri_fx_runtime::EffectsWorld::new(pack.clone(), limits, seed).unwrap())
        .collect();
    let budget = super::effects_instance_budget([&worlds[0], &worlds[1], &worlds[2]]);
    // Every world's snapshot at its fullest: all particles and a flare per light.
    let full = |texture| bri_fx_runtime::FrameEffects {
        particles: (0..limits.max_sprites())
            .rev()
            .map(|i| bri_fx_runtime::ParticleInstance {
                lit: false,
                plane_right: Vec3::ZERO,
                layout: Default::default(),
                position: Vec3::new(i as f32, 0., 0.),
                size: 1.,
                color: Vec3::ONE.extend(1.),
                spin: 0.,
                axis: Vec3::ZERO,
                texture,
                blend: bri_fx_runtime::BlendMode::Alpha,
                depth_test: true,
            })
            .collect(),
        lights: Vec::new(),
    };
    let (combined, cuts) =
        super::combine_effect_frames(full(0), [full(1), full(2)], &[Vec3::ZERO], budget);
    assert_eq!(combined.particles.len(), 3 * limits.max_sprites());
    assert_eq!(cuts.sprites, 0, "three full worlds fit the renderer");
    // A smaller budget (a renderer capped below the worlds) keeps the nearest.
    let (combined, cuts) =
        super::combine_effect_frames(full(0), [full(1), full(2)], &[Vec3::ZERO], 10);
    assert_eq!(
        (combined.particles.len(), cuts.sprites),
        (10, 3 * limits.max_sprites() - 10)
    );
    let far = |p: &bri_fx_runtime::ParticleInstance| p.position.x;
    assert!(combined.particles.iter().all(|p| far(p) <= 3.));
    assert!(
        combined
            .particles
            .windows(2)
            .all(|w| far(&w[0]) >= far(&w[1]))
    );
}
#[test]
fn remote_chat_cannot_inject_color_stack_or_markup() {
    assert_eq!(
        super::plain_chat("<color:ff0000>A\u{e003}B\u{e00b}C\u{e00c}\n"),
        "‹color:ff0000›ABC"
    );
}
/// A server's message box keeps its line breaks: a grouped list ends
/// before the sentence that follows it.
#[test]
fn message_box_text_keeps_line_breaks_and_drops_markup() {
    assert_eq!(
        super::plain_lines("Prints not found (6):\n  print/x x6\n<b>Install\u{e003}"),
        "Prints not found (6):\n  print/x x6\n‹b›Install"
    );
}
#[test]
fn server_prints_keep_ml_markup_for_the_shared_renderer() {
    let binds = bri_ui::binds::BindMap::default();
    let event = "<color:FFFFFF>It's no longer Badspot's' Birthday.<br>Attempts\u{7} ignored";
    assert_eq!(
        super::print_markup(&binds, event),
        "<color:FFFFFF>It's no longer Badspot's' Birthday.<br>Attempts ignored"
    );
    assert_eq!(
        super::print_markup(
            &binds,
            "Press \u{E003}<key:jump>\u{E000} now\n<bitmap:base/client/ui/CI/trophy>"
        ),
        "Press \u{E003}(unbound)\u{E000} now\n<bitmap:base/client/ui/CI/trophy>"
    );
}
#[test]
fn chat_links_like_v20() {
    assert_eq!(
        super::player_chat(
            &Default::default(),
            "Max",
            "see https://blockland.us/x<y now"
        ),
        "\u{e007}\u{e003}Max\u{e007}\u{e006}: see <a:blockland.us/xy>blockland.us/xy</a>\u{e006} now"
    );
    assert_eq!(super::linked_chat("no link <b>", '\u{e006}'), "no link ‹b›");
}
#[test]
fn chat_lines_carry_v20_colors() {
    // `'\c7%1\c3%2\c7%3\c6: %4'`: the name is yellow, the text white.
    assert_eq!(
        super::player_chat(&Default::default(), "Max", "hi \u{e003}<b>"),
        "\u{e007}\u{e003}Max\u{e007}\u{e006}: hi ‹b›"
    );
    // Clan tags sit grey around the name, stripped of colour escapes.
    let clan = bri_sim::session::Clan {
        prefix: "[B\u{e003}]".into(),
        suffix: "~".into(),
    };
    assert_eq!(
        super::player_chat(&clan, "Max", "hi"),
        "\u{e007}[B]\u{e003}Max\u{e007}~\u{e006}: hi"
    );
    // Server lines keep markup and colour escapes around a death icon.
    assert_eq!(
        bri_ui::ml::sanitize("\u{e003}Max<bitmap:base/client/ui/CI/skull>\u{e000}!"),
        "\u{e003}Max<bitmap:base/client/ui/CI/skull>\u{e000}!"
    );
}
#[test]
fn a_player_camera_pivots_over_the_middle_of_the_box() {
    use glam::Vec3;
    let feet = Vec3::new(3.0, 1.0, -2.0);
    // PlayerStandardArmor: feet + 2.65 / 2 + 0.75, 8 back, tilted 0.261.
    let (distance, pivot, tilt) = super::pivot_camera(2.65, 1.0, super::PLAYER_CAMERA, feet, 1.0);
    assert_eq!(distance, 8.0);
    assert!(pivot.distance(feet + Vec3::Y * 2.075) < 1e-5, "{pivot}");
    assert_eq!(tilt, 0.261);
    // Sliding in, the offset eases to 0.75 and the distance to nothing.
    let (distance, pivot, _) = super::pivot_camera(2.4, 1.0, (8.0, 2.3, 0.261), feet, 0.0);
    assert_eq!(distance, 0.0);
    assert!(pivot.distance(feet + Vec3::Y * 1.95) < 1e-5, "{pivot}");
}
/// A vehicle pack on disk, and the roles its vehicles play.
struct Mounts {
    assets: crate::vehicles::VehicleAssets,
    /// Each vehicle, and whether the client predicts its first seat.
    predicted: Vec<(String, bool)>,
    car: String,
    tank: String,
    horse: String,
    /// The player-type mount the tank carries as its turret.
    tank_turret: String,
}
impl Mounts {
    fn synthetic() -> anyhow::Result<Self> {
        use bri_vehicles::testing as vt;
        let scratch = crate::testing::ScratchDir::new("app-mounts")?;
        crate::testing::vehicles::write_pack(scratch.path())?;
        let assets = crate::vehicles::VehicleAssets::load(scratch.path())?;
        Ok(Self {
            assets,
            // The ball has no seat; the tumble body's seat has no controls.
            predicted: vt::ALL
                .map(|id| (id.to_string(), ![vt::BALL, vt::TUMBLE].contains(&id)))
                .into(),
            car: vt::CAR.into(),
            tank: vt::TANK.into(),
            horse: vt::HORSE.into(),
            tank_turret: crate::testing::vehicles::TANK_TURRET.into(),
        })
    }
    fn content() -> anyhow::Result<Self> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let (base, extras) = crate::testing::vehicle_parts(&root)?;
        Ok(Self {
            assets: crate::vehicles::VehicleAssets::load_with(&root, base.as_deref(), &extras)?,
            predicted: [
                ("v20.vehicle.jeepvehicle", true),
                ("v20.vehicle.tankvehicle", true),
                ("v20.vehicle.flyingwheeledjeepvehicle", true),
                ("v20.vehicle.magiccarpetvehicle", true),
                ("v20.vehicle.skivehicle", true),
                ("v20.vehicle.horsearmor", true),
                ("v20.vehicle.rowboatarmor", true),
                ("v20.vehicle.cannonturret", true),
                ("v20.vehicle.tankturretplayer", true),
                ("v20.vehicle.deathvehicle", false),
            ]
            .map(|(id, p)| (id.to_string(), p))
            .into(),
            car: "v20.vehicle.jeepvehicle".into(),
            tank: "v20.vehicle.tankvehicle".into(),
            horse: "v20.vehicle.horsearmor".into(),
            tank_turret: "v20.vehicle.tankturretplayer".into(),
        })
    }
}
crate::testing::synthetic_and_content!(
    Mounts: the_client_predicts_the_live_vehicles_and_mounts_it_controls,
    a_horse_rider_sees_the_horse_player_camera
);
/// Which first seats the client predicts, and when it starts again: a
/// live vehicle a player steers or a player-type mount they control; a
/// respawn (new id), a new definition or scale restarts it; the tumble
/// body (no controls) and a destroyed vehicle show the host's poses.
fn the_client_predicts_the_live_vehicles_and_mounts_it_controls(fx: &Mounts) -> anyhow::Result<()> {
    let assets = &fx.assets;
    let info = |definition: &str| bri_sim::session::VehicleInfo {
        id: 7,
        definition: definition.into(),
        color: None,
        occupants: vec![Some(1)],
        destroyed: false,
        turret_broken: false,
        scale: 1.0,
        lights: false,
        powered_off: false,
        stereo: None,
    };
    let target = |info: &bri_sim::session::VehicleInfo, strafe: bool| {
        super::drive_target(info, assets.definition(&info.definition).unwrap(), strafe)
    };
    for (definition, predicted) in &fx.predicted {
        for strafe in [false, true] {
            assert_eq!(
                target(&info(definition), strafe).is_some(),
                *predicted,
                "{definition}, strafe steering {strafe}"
            );
        }
    }
    let jeep = info(&fx.car);
    let base = target(&jeep, false).unwrap();
    let destroyed = bri_sim::session::VehicleInfo {
        destroyed: true,
        ..jeep.clone()
    };
    assert_eq!(target(&destroyed, false), None, "a wreck is the host's");
    for changed in [
        bri_sim::session::VehicleInfo {
            id: 8,
            ..jeep.clone()
        },
        bri_sim::session::VehicleInfo {
            scale: 2.0,
            lights: false,
            ..jeep.clone()
        },
        bri_sim::session::VehicleInfo {
            definition: fx.tank.clone(),
            ..jeep.clone()
        },
    ] {
        assert_ne!(target(&changed, false), Some(base.clone()), "{changed:?}");
    }
    Ok(())
}
/// Max, a21: riding a horse, the chase camera sat 2.3 over the horse's
/// feet. v20's rider looks through the horse's own player camera: the
/// middle of its 2.4 tall box plus `cameraVerticalOffset` 2.3, 8 back.
fn a_horse_rider_sees_the_horse_player_camera(fx: &Mounts) -> anyhow::Result<()> {
    use glam::Vec3;
    let assets = &fx.assets;
    // v20's camera pivot: the middle of the mount's box plus its
    // `cameraVerticalOffset`, `cameraMaxDist` back, tilted `cameraTilt`.
    let pivot_height = |d: &bri_vehicles::Definition| {
        let (low, high) = d
            .collision_hulls
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
        (high - low) * 0.5 + d.camera.offset
    };
    let horse = assets.definition(&fx.horse).unwrap();
    assert_eq!(
        horse.seat_role(0),
        bri_vehicles::schema::SeatRole::Actor,
        "the horse's rider takes the actor path"
    );
    let feet = Vec3::new(10.0, 4.0, -6.0);
    let (distance, pivot, tilt) = super::mount_camera(horse, feet, 1.0);
    assert_eq!(distance, horse.camera.max_dist);
    assert!(
        pivot.distance(feet + Vec3::Y * pivot_height(horse)) < 1e-4,
        "{pivot}"
    );
    assert!((tilt - horse.camera.tilt).abs() < 1e-6);
    // The other player-type mounts use their own boxes and offsets.
    let turret = assets.definition(&fx.tank_turret).unwrap();
    let (_, pivot, _) = super::mount_camera(turret, feet, 1.0);
    assert!(
        pivot.distance(feet + Vec3::Y * pivot_height(turret)) < 1e-4,
        "{pivot}"
    );
    // The Tank's gunner looks through that turret, not the Tank.
    let tank = assets.definition(&fx.tank).unwrap();
    assert_eq!(tank.seat_role(2), bri_vehicles::schema::SeatRole::Gunner);
    let carried = assets.attachment_definition(tank).unwrap();
    assert_eq!(carried.id, fx.tank_turret);
    Ok(())
}
/// v20's own numbers: the horse's 2.4 tall box and 2.3 offset, 8 back,
/// tilted 0.261; the tank turret's 0.85 half height; its 8 distance.
#[test]
#[ignore = "requires generated v20 content"]
fn original_mount_cameras() -> anyhow::Result<()> {
    use glam::Vec3;
    let fx = Mounts::content()?;
    let feet = Vec3::new(10.0, 4.0, -6.0);
    let horse = fx.assets.definition(&fx.horse).unwrap();
    let (distance, pivot, tilt) = super::mount_camera(horse, feet, 1.0);
    assert_eq!(distance, 8.0);
    assert!(pivot.distance(feet + Vec3::Y * 3.5) < 1e-4, "{pivot}");
    assert!((tilt - 0.261).abs() < 1e-6);
    let turret = fx.assets.definition(&fx.tank_turret).unwrap();
    let (_, pivot, _) = super::mount_camera(turret, feet, 1.0);
    assert!(
        pivot.distance(feet + Vec3::Y * (0.85 + 2.3)) < 1e-4,
        "{pivot}"
    );
    let tank = fx.assets.definition(&fx.tank).unwrap();
    let carried = fx.assets.attachment_definition(tank).unwrap();
    assert_eq!(carried.camera.max_dist, 8.0);
    Ok(())
}

crate::testing::synthetic_and_content!(
    ContentRoot: leaving_a_game_forgets_its_seat_eyes_and_liquids
);
fn leaving_a_game_forgets_its_seat_eyes_and_liquids(f: &ContentRoot) -> anyhow::Result<()> {
    use super::*;
    let scratch = f.state()?;
    let mut app = App::load(&f.root, scratch.path(), (320, 240))?;
    // What a game in progress leaves behind: a seat, a rider's eye, a
    // tumble, eyes the camera drew from and the map's liquids.
    app.mounts.seated_on = Some((7, 1));
    app.mounts.takes_turret = true;
    app.mounts.posed_eye = Some(Vec3::ONE);
    app.mounts.tumble = Some(9);
    app.mounts
        .rider_rotations
        .insert(3, glam::Quat::from_rotation_y(1.0));
    app.mounts.rider_hands.insert(
        3,
        [
            Some(bri_content::body_pose::HandHold::position_only(Vec3::ONE)),
            None,
        ],
    );
    app.view.observer_eye = Some(Vec3::ONE);
    app.view.rendered_camera = Some((Vec3::ONE, 1.0, 0.5));
    app.view.rendered_roll = 0.3;
    app.view.drawn_controls = Some(app.controls.clone());
    app.scene.liquid_cache = Some(LiquidCache {
        generation: 1,
        palette: Vec::new(),
        liquids: Arc::from(Vec::new()),
        waters: Arc::from(Vec::new()),
    });
    app.disconnect();
    // The next game starts on foot, with nothing of the last one's view.
    assert_eq!(app.mounts.seated_on, None);
    assert!(!app.mounts.takes_turret);
    assert_eq!(app.mounts.posed_eye, None);
    assert_eq!(app.mounts.tumble, None);
    assert!(app.mounts.rider_rotations.is_empty());
    assert!(app.mounts.rider_hands.is_empty());
    assert_eq!(app.mounts.seat_report, None);
    assert_eq!(app.view.observer_eye, None);
    assert_eq!(app.view.rendered_camera, None);
    assert_eq!(app.view.rendered_roll, 0.0);
    assert!(app.view.drawn_controls.is_none());
    assert!(app.scene.liquid_cache.is_none());
    Ok(())
}

/// A joined game whose network drops is rejoined at the address it was
/// joined at, even after the host's listing named the server.
#[test]
fn a_lost_connection_rejoins_the_address_not_the_server_name() -> anyhow::Result<()> {
    use super::*;
    let content = ContentRoot::synthetic()?;
    let state = content.state()?;
    let mut app = App::load(&content.root, state.path(), (320, 240))?;
    let id = app.ui.core.request(UiAction::JoinServer {
        address: "127.0.0.1:28000".into(),
        password: String::new(),
    });
    app.join(id, "127.0.0.1:28000".into(), String::new())?;
    let attempt = app
        .net
        .attempt
        .as_mut()
        .context("join started no attempt")?;
    // In the game, with the host's listing name shown in place of the
    // address, when the connection is lost.
    attempt.entered = true;
    attempt.name = "Blockland Server".into();
    attempt.worker =
        network::Worker::start(app.runtime.handle(), bri_progress::Progress::new(), async {
            Err(anyhow::anyhow!(bri_net::client::CONNECTION_LOST))
        });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app
        .net
        .attempt
        .as_ref()
        .is_some_and(|a| a.worker.events.is_empty())
    {
        assert!(std::time::Instant::now() < deadline, "no failure arrived");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.poll_network()?;
    assert!(app.net.attempt.is_some(), "the lost game was not rejoined");
    assert_eq!(app.net.reconnects, 1);
    Ok(())
}

/// Every stage a join reports is on screen. Until the host answers, the
/// Connecting dialog says what the join waits on; from then on the loading
/// screen shows the stage and its bar, even before the host names its map,
/// and never falls back to the dialog. Regression for v0.2.8, where the
/// host's Add-Ons downloaded behind "Connecting to ..." because the loading
/// screen waited for the map's name, which came only after the download.
#[test]
fn every_stage_of_a_join_is_on_screen() -> anyhow::Result<()> {
    use super::*;
    use bri_progress::{Stage, Unit};
    // The order a join visits the stages in. StartingServer is a host's.
    const JOIN: [Stage; 14] = [
        Stage::Starting,
        Stage::CheckingContent,
        Stage::Connecting,
        Stage::DownloadingPackages,
        Stage::VerifyingPackages,
        Stage::LoadingAddOns,
        Stage::Connecting,
        Stage::WaitingForServer,
        Stage::ReceivingWorld,
        Stage::LoadingMap,
        Stage::BuildingBricks,
        Stage::LoadingGraphics,
        Stage::CompilingShaders,
        Stage::Spawning,
    ];
    for stage in Stage::ALL {
        assert!(
            stage == Stage::StartingServer || JOIN.contains(&stage),
            "{stage:?} is missing from the join's stages"
        );
    }
    let content = ContentRoot::synthetic()?;
    let state = content.state()?;
    let mut app = App::load(&content.root, state.path(), (320, 240))?;
    let known = app.content.maps[0].clone();
    // The host's listing names its map by id, or by name once advertised;
    // a host that names none shows its address.
    for named in [None, Some(known.id.clone()), Some(known.name.clone())] {
        let id = app.ui.core.request(UiAction::JoinServer {
            address: "127.0.0.1:9".into(),
            password: String::new(),
        });
        app.join(id, "127.0.0.1:9".into(), String::new())?;
        let progress = bri_progress::Progress::new();
        let attempt = app
            .net
            .attempt
            .as_mut()
            .context("join started no attempt")?;
        attempt.worker = network::Worker::start(
            app.runtime.handle(),
            progress.clone(),
            std::future::pending(),
        );
        attempt.progress = progress.clone();
        attempt.stages_ended = 0;
        let mut loading = false;
        for (step, stage) in JOIN.into_iter().enumerate() {
            // The host answers the first Connecting with its listing.
            if step == 3
                && let Some(map) = &named
            {
                progress.set_subject(map);
            }
            progress.begin(stage, Unit::Bytes, Some(4 << 20));
            progress.set(1 << 20);
            app.poll_network()?;
            let snapshot = progress.snapshot();
            match &app.ui.core.conn {
                ConnectionState::Connecting { text } => {
                    assert!(!loading, "{stage:?} went back to the Connecting dialog");
                    assert!(
                        named.is_none() || step < 3,
                        "{stage:?} hid behind Connecting after the host named its map"
                    );
                    assert!(
                        session::in_connecting_dialog(stage),
                        "{stage:?} hid behind Connecting: {text}"
                    );
                    assert_eq!(*text, session::connecting_text(stage, "127.0.0.1:9", 0));
                }
                ConnectionState::Loading {
                    map,
                    preview,
                    status,
                    progress: fraction,
                } => {
                    loading = true;
                    assert_eq!(*status, snapshot.status(), "{stage:?}");
                    assert_eq!(*fraction, 0.25, "{stage:?}");
                    match &named {
                        Some(name) if step >= 3 => {
                            assert_eq!(map, name);
                            assert_eq!(*preview, known.preview);
                        }
                        _ => assert_eq!(map, "127.0.0.1:9"),
                    }
                }
                other => panic!("{stage:?} showed {other:?}"),
            }
        }
        assert!(loading, "the join never reached the loading screen");
        app.ui.core.request(UiAction::CancelConnect);
        app.disconnect();
        app.net.attempt = None;
    }
    Ok(())
}

/// The world's pipelines can take many seconds to compile (FXC on Windows,
/// about 20 s on an RTX 4070). Hosting before they finish keeps the loading
/// screen up, drawing and responsive, and enters once they have compiled,
/// instead of entering and stalling a frame on the compile.
#[test]
fn a_game_entered_before_the_world_pipelines_compile_waits_on_the_loading_screen()
-> anyhow::Result<()> {
    use super::*;
    /// The outer guard: how long loading may take, and the compile is held.
    const HELD_STALL: Duration = Duration::from_secs(300);
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (320, 240))?;
    let gpu = bri_ui::gpu::Headless::new()?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    app.gpu_ready(&gpu.device, &gpu.queue, format)?;
    // The compile finishes only when the test says so. A frame that waited
    // on it would never return, so the hold also ends after the stall
    // guard: that frame then returns with the pipelines built, and fails.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let device = gpu.device.clone();
    app.gpu.renderer = Some(crate::gpu_build::Building::spawn(
        "held scene pipelines",
        move || {
            let _ = held.recv_timeout(HELD_STALL);
            SceneRenderer::new(&device, format)
        },
    ));
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("held pipelines frame"),
        size: wgpu::Extent3d {
            width: 320,
            height: 240,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut ui = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    // A frame as the platform draws it.
    let mut frame = |app: &mut App| -> anyhow::Result<bool> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let drew = app.render_scene(&mut RenderContext {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &view,
            format,
            size: (320, 240),
            ui_renderer: &mut ui,
        })?;
        gpu.queue.submit([encoder.finish()]);
        Ok(drew)
    };
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "Held pipelines test".into(),
        password: String::new(),
        admin_password: "held-pipelines-admin".into(),
        super_admin_password: "held-pipelines-super".into(),
    });
    // Load until the world is built; it would have been entered by now.
    let start = std::time::Instant::now();
    let mut previous = start;
    let mut release = Some(release);
    let mut held_frames = 0;
    loop {
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("hosting failed: {reason}");
        }
        let built =
            app.scene.world_source.is_some() && app.net.attempt.as_ref().is_some_and(|a| a.ready);
        if release.is_some() {
            if built {
                ensure!(
                    !matches!(app.ui.core.conn, ConnectionState::InGame { .. }),
                    "entered before the world's pipelines compiled"
                );
            }
            let drew = frame(&mut app)?;
            ensure!(
                !app.scene_pipelines_ready(),
                "a frame waited on the held compile"
            );
            ensure!(!drew, "drew the world without its pipelines");
            if built {
                held_frames += 1;
                if held_frames == 20
                    && let Some(release) = release.take()
                {
                    // The loading screen names the wait instead of keeping
                    // the last network stage's full bar up through it.
                    let ConnectionState::Loading { status, .. } = &app.ui.core.conn else {
                        anyhow::bail!("not loading while held: {:?}", app.ui.core.conn);
                    };
                    ensure!(
                        status == "COMPILING SHADERS",
                        "the held compile shows as {status:?}"
                    );
                    // Compiled: the game enters and draws.
                    release.send(())?;
                }
            }
        } else if matches!(app.ui.core.conn, ConnectionState::InGame { .. }) {
            break;
        }
        ensure!(
            start.elapsed() < HELD_STALL,
            "never entered: {:?}",
            app.ui.core.conn
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let start = std::time::Instant::now();
    while !frame(&mut app)? {
        ensure!(
            start.elapsed() < Duration::from_secs(60),
            "never drew the world once entered"
        );
        app.tick(Duration::from_millis(16))?;
    }
    Ok(())
}

/// Render Scale below 100% draws the world into a smaller texture and
/// stretches it over the whole window: the frame still shows the same world,
/// not a corner of it or a cleared screen, and 100% goes back to drawing
/// every pixel directly.
#[test]
fn render_scale_draws_the_world_smaller_and_fills_the_window() -> anyhow::Result<()> {
    use super::*;
    const SIZE: (u32, u32) = (320, 240);
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), SIZE)?;
    let gpu = bri_ui::gpu::Headless::new()?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    app.gpu_ready(&gpu.device, &gpu.queue, format)?;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("render scale test frame"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut ui = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("render scale test readback"),
        size: u64::from(SIZE.0 * SIZE.1 * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    // A frame as the platform draws it, and its pixels when it drew.
    let mut frame = |app: &mut App| -> anyhow::Result<Option<Vec<u8>>> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let drew = app.render_scene(&mut RenderContext {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &view,
            format,
            size: SIZE,
            ui_renderer: &mut ui,
        })?;
        if !drew {
            gpu.queue.submit([encoder.finish()]);
            return Ok(None);
        }
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE.0 * 4),
                    rows_per_image: Some(SIZE.1),
                },
            },
            wgpu::Extent3d {
                width: SIZE.0,
                height: SIZE.1,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| drop(send.send(r)));
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        receive.recv_timeout(Duration::from_secs(60))??;
        let pixels = readback.slice(..).get_mapped_range()?.to_vec();
        readback.unmap();
        Ok(Some(pixels))
    };
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "Render scale test".into(),
        password: String::new(),
        admin_password: "render-scale-admin".into(),
        super_admin_password: "render-scale-super".into(),
    });
    let start = std::time::Instant::now();
    let mut previous = start;
    loop {
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("hosting failed: {reason}");
        }
        if frame(&mut app)?.is_some() && matches!(app.ui.core.conn, ConnectionState::InGame { .. })
        {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "never drew the game: {:?}",
            app.ui.core.conn
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let full = frame(&mut app)?.context("the full frame drew no game")?;
    ensure!(app.gpu.upscale.is_none(), "100% drew through a copy");
    app.graphics.render_scale = 50;
    let half = frame(&mut app)?.context("the half-scale frame drew no game")?;
    ensure!(
        app.gpu.upscale.as_ref().and_then(|u| u.size()) == Some((160, 120)),
        "the world did not draw at half the window"
    );
    // The same world over the whole window: close to the full frame on
    // average, the bottom-right corner included, and not one flat colour.
    let difference = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| f64::from(x.abs_diff(*y)))
            .sum::<f64>()
            / a.len() as f64
    };
    let whole = difference(&full, &half);
    ensure!(
        whole < 12.0,
        "the scaled frame differs by {whole:.1} on average"
    );
    let corner = |p: &[u8]| -> Vec<u8> {
        (SIZE.1 * 3 / 4..SIZE.1)
            .flat_map(|y| {
                let row = (y * SIZE.0 * 4) as usize;
                p[row + (SIZE.0 * 3) as usize..row + (SIZE.0 * 4) as usize].to_vec()
            })
            .collect()
    };
    let corner_difference = difference(&corner(&full), &corner(&half));
    ensure!(
        corner_difference < 16.0,
        "the bottom-right corner differs by {corner_difference:.1}"
    );
    ensure!(
        half.chunks(4).any(|p| p != &half[..4]),
        "the scaled frame is one flat colour"
    );
    app.graphics.render_scale = 100;
    frame(&mut app)?.context("the frame back at 100% drew no game")?;
    ensure!(
        app.gpu.upscale.is_none(),
        "100% kept drawing through a copy"
    );
    Ok(())
}

/// FSR 3.1 reconstructs the scaled-down world at window size: with Upscaler =
/// FSR and Render Scale below 100%, the frame still shows the whole world (not
/// one flat colour or a cleared screen), the upscaler's context stays alive
/// across frames, its output differs from the plain bilinear stretch of the
/// same scene, and toggling back to Bilinear and forward again keeps drawing.
#[test]
fn fsr_upscaler_reconstructs_the_scaled_world_at_window_size() -> anyhow::Result<()> {
    use super::*;
    const SIZE: (u32, u32) = (320, 240);
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), SIZE)?;
    let gpu = bri_ui::gpu::Headless::new()?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    app.gpu_ready(&gpu.device, &gpu.queue, format)?;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fsr test frame"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut ui = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fsr test readback"),
        size: u64::from(SIZE.0 * SIZE.1 * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    // A frame as the platform draws it, and its pixels when it drew.
    let mut frame = |app: &mut App| -> anyhow::Result<Option<Vec<u8>>> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let drew = app.render_scene(&mut RenderContext {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &view,
            format,
            size: SIZE,
            ui_renderer: &mut ui,
        })?;
        if !drew {
            gpu.queue.submit([encoder.finish()]);
            return Ok(None);
        }
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE.0 * 4),
                    rows_per_image: Some(SIZE.1),
                },
            },
            wgpu::Extent3d {
                width: SIZE.0,
                height: SIZE.1,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| drop(send.send(r)));
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        receive.recv_timeout(Duration::from_secs(60))??;
        let pixels = readback.slice(..).get_mapped_range()?.to_vec();
        readback.unmap();
        Ok(Some(pixels))
    };
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "FSR test".into(),
        password: String::new(),
        admin_password: "fsr-admin".into(),
        super_admin_password: "fsr-super".into(),
    });
    let start = std::time::Instant::now();
    let mut previous = start;
    loop {
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("hosting failed: {reason}");
        }
        if frame(&mut app)?.is_some() && matches!(app.ui.core.conn, ConnectionState::InGame { .. })
        {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "never drew the game: {:?}",
            app.ui.core.conn
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // The whole window at every pixel, to compare against.
    let full = frame(&mut app)?.context("the full frame drew no game")?;
    // The plain stretch of half the pixels (Upscaler's default).
    app.graphics.render_scale = 50;
    let bilinear = frame(&mut app)?.context("the half-scale frame drew no game")?;
    ensure!(
        app.gpu.upscale.as_ref().and_then(|u| u.size()) == Some((160, 120)),
        "the world did not draw at half the window"
    );
    // FSR reconstructs that same half-resolution world at window size; a few
    // frames so its temporal history settles before reading back.
    app.graphics.upscaler = crate::graphics::Upscaler::Fsr;
    let mut fsr_frame = None;
    for _ in 0..6 {
        if let Some(pixels) = frame(&mut app)? {
            fsr_frame = Some(pixels);
        }
    }
    let fsr_frame = fsr_frame.context("the FSR frame drew no game")?;
    ensure!(
        app.gpu.fsr.is_some(),
        "FSR's context did not survive the scaled frames"
    );
    // The same world over the whole window: close to the full frame on
    // average (looser than bilinear's bound — reconstruction adds variance),
    // the bottom-right corner included, and not one flat colour.
    let difference = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| f64::from(x.abs_diff(*y)))
            .sum::<f64>()
            / a.len() as f64
    };
    let whole = difference(&full, &fsr_frame);
    ensure!(
        whole < 20.0,
        "the reconstructed frame differs by {whole:.1} on average"
    );
    let corner = |p: &[u8]| -> Vec<u8> {
        (SIZE.1 * 3 / 4..SIZE.1)
            .flat_map(|y| {
                let row = (y * SIZE.0 * 4) as usize;
                p[row + (SIZE.0 * 3) as usize..row + (SIZE.0 * 4) as usize].to_vec()
            })
            .collect()
    };
    let corner_difference = difference(&corner(&full), &corner(&fsr_frame));
    ensure!(
        corner_difference < 24.0,
        "the bottom-right corner differs by {corner_difference:.1}"
    );
    ensure!(
        fsr_frame.chunks(4).any(|p| p != &fsr_frame[..4]),
        "the reconstructed frame is one flat colour"
    );
    // The upscaler's output is not the plain stretch: its world pass drew
    // with a sub-pixel jitter and AMD's passes reconstruct, so some pixel
    // must differ from bilinear's.
    ensure!(fsr_frame != bilinear, "FSR produced exactly the bilinear stretch");
    // Toggling back to Bilinear and forward again keeps drawing through the
    // same upscaler context (the in-game toggle path).
    app.graphics.upscaler = crate::graphics::Upscaler::Bilinear;
    frame(&mut app)?.context("back on bilinear drew no game")?;
    ensure!(
        app.gpu.fsr.is_some(),
        "toggling to Bilinear dropped FSR's context"
    );
    app.graphics.upscaler = crate::graphics::Upscaler::Fsr;
    let again = frame(&mut app)?.context("back on FSR drew no game")?;
    ensure!(
        app.gpu.fsr.is_some(),
        "re-enabling FSR did not restore its context"
    );
    ensure!(
        again.chunks(4).any(|p| p != &again[..4]),
        "the re-enabled frame is one flat colour"
    );
    Ok(())
}

#[test]
fn nis_upscaler_reconstructs_the_scaled_world_at_window_size() -> anyhow::Result<()> {
    nis_upscaler_reconstructs_at(wgpu::TextureFormat::Rgba8Unorm)
}

/// The windowed game on Linux draws into a Bgra8Unorm surface, which the
/// pass's blit must handle (the compute side is format-agnostic; only the
/// blit's colour attachment changes).
#[test]
fn nis_upscaler_reconstructs_on_a_bgra_surface() -> anyhow::Result<()> {
    nis_upscaler_reconstructs_at(wgpu::TextureFormat::Bgra8Unorm)
}

fn nis_upscaler_reconstructs_at(format: wgpu::TextureFormat) -> anyhow::Result<()> {
    use super::*;
    const SIZE: (u32, u32) = (320, 240);
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), SIZE)?;
    let gpu = bri_ui::gpu::Headless::new()?;
    app.gpu_ready(&gpu.device, &gpu.queue, format)?;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nis test frame"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut ui = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nis test readback"),
        size: u64::from(SIZE.0 * SIZE.1 * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    // A frame as the platform draws it, and its pixels when it drew.
    let mut frame = |app: &mut App| -> anyhow::Result<Option<Vec<u8>>> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let drew = app.render_scene(&mut RenderContext {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &view,
            format,
            size: SIZE,
            ui_renderer: &mut ui,
        })?;
        if !drew {
            gpu.queue.submit([encoder.finish()]);
            return Ok(None);
        }
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE.0 * 4),
                    rows_per_image: Some(SIZE.1),
                },
            },
            wgpu::Extent3d {
                width: SIZE.0,
                height: SIZE.1,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| drop(send.send(r)));
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        receive.recv_timeout(Duration::from_secs(60))??;
        let pixels = readback.slice(..).get_mapped_range()?.to_vec();
        readback.unmap();
        Ok(Some(pixels))
    };
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "NIS test".into(),
        password: String::new(),
        admin_password: "nis-admin".into(),
        super_admin_password: "nis-super".into(),
    });
    let start = std::time::Instant::now();
    let mut previous = start;
    loop {
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("hosting failed: {reason}");
        }
        if frame(&mut app)?.is_some() && matches!(app.ui.core.conn, ConnectionState::InGame { .. })
        {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "never drew the game: {:?}",
            app.ui.core.conn
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // The whole window at every pixel, to compare against.
    let full = frame(&mut app)?.context("the full frame drew no game")?;
    // The plain stretch of half the pixels (Upscaler's default).
    app.graphics.render_scale = 50;
    let bilinear = frame(&mut app)?.context("the half-scale frame drew no game")?;
    ensure!(
        app.gpu.upscale.as_ref().and_then(|u| u.size()) == Some((160, 120)),
        "the world did not draw at half the window"
    );
    // NIS reconstructs that same half-resolution world with one spatial pass;
    // it keeps no history, so a couple of frames is all it needs.
    app.graphics.upscaler = crate::graphics::Upscaler::Nis;
    let mut nis_frame = None;
    for _ in 0..3 {
        if let Some(pixels) = frame(&mut app)? {
            nis_frame = Some(pixels);
        }
    }
    let nis_frame = nis_frame.context("the NIS frame drew no game")?;
    ensure!(
        app.gpu.nis.is_some(),
        "NIS's context did not survive the scaled frames"
    );
    // The same world over the whole window: close to the full frame on
    // average, the bottom-right corner included, and not one flat colour.
    let difference = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| f64::from(x.abs_diff(*y)))
            .sum::<f64>()
            / a.len() as f64
    };
    let whole = difference(&full, &nis_frame);
    ensure!(
        whole < 20.0,
        "the reconstructed frame differs by {whole:.1} on average"
    );
    let corner = |p: &[u8]| -> Vec<u8> {
        (SIZE.1 * 3 / 4..SIZE.1)
            .flat_map(|y| {
                let row = (y * SIZE.0 * 4) as usize;
                p[row + (SIZE.0 * 3) as usize..row + (SIZE.0 * 4) as usize].to_vec()
            })
            .collect()
    };
    let corner_difference = difference(&corner(&full), &corner(&nis_frame));
    ensure!(
        corner_difference < 24.0,
        "the bottom-right corner differs by {corner_difference:.1}"
    );
    ensure!(
        nis_frame.chunks(4).any(|p| p != &nis_frame[..4]),
        "the reconstructed frame is one flat colour"
    );
    // The upscaler's output is not the plain stretch: its phase filter and
    // unsharp mask change the pixels, so some must differ from bilinear's.
    ensure!(nis_frame != bilinear, "NIS produced exactly the bilinear stretch");
    // Toggling back to Bilinear and forward again keeps drawing through the
    // same upscaler context (the in-game toggle path).
    app.graphics.upscaler = crate::graphics::Upscaler::Bilinear;
    frame(&mut app)?.context("back on bilinear drew no game")?;
    ensure!(
        app.gpu.nis.is_some(),
        "toggling to Bilinear dropped NIS's context"
    );
    app.graphics.upscaler = crate::graphics::Upscaler::Nis;
    let again = frame(&mut app)?.context("back on NIS drew no game")?;
    ensure!(
        app.gpu.nis.is_some(),
        "re-enabling NIS did not restore its context"
    );
    ensure!(
        again.chunks(4).any(|p| p != &again[..4]),
        "the re-enabled frame is one flat colour"
    );
    Ok(())
}

/// A save's picture is drawn and submitted on its own, before the frame
/// that takes it records anything. Drawn into that frame's encoder, the
/// frame's own buffer writes (camera, lights, indirect draw arguments), all
/// applied at its one submit, replaced the picture's: its world chunks drew
/// with another pass's arguments and bricks went missing from the picture.
/// So the picture here is written while the frame's encoder is held back.
#[test]
fn a_save_picture_is_drawn_in_a_submission_of_its_own() -> anyhow::Result<()> {
    use super::*;
    const SIZE: (u32, u32) = (320, 240);
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), SIZE)?;
    let gpu = bri_ui::gpu::Headless::new()?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    app.gpu_ready(&gpu.device, &gpu.queue, format)?;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("save picture test frame"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut ui = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    // A frame as the platform draws it, recorded into `encoder`.
    let mut record = |app: &mut App, encoder: &mut wgpu::CommandEncoder| {
        app.render_scene(&mut RenderContext {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder,
            target: &view,
            format,
            size: SIZE,
            ui_renderer: &mut ui,
        })
    };
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "Save picture test".into(),
        password: String::new(),
        admin_password: "save-picture-admin".into(),
        super_admin_password: "save-picture-super".into(),
    });
    let start = std::time::Instant::now();
    let mut previous = start;
    loop {
        let now = std::time::Instant::now();
        app.tick(now.duration_since(previous))?;
        app.ui
            .update(now.duration_since(previous).as_millis() as u64);
        previous = now;
        ensure!(app.pump()?.is_empty(), "Unexpected native window command");
        if let ConnectionState::Failed { reason } = &app.ui.core.conn {
            anyhow::bail!("hosting failed: {reason}");
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let drew = record(&mut app, &mut encoder)?;
        gpu.queue.submit([encoder.finish()]);
        if drew && matches!(app.ui.core.conn, ConnectionState::InGame { .. }) {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "never drew the game: {:?}",
            app.ui.core.conn
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let picture = state.path().join("Picture.jpg");
    app.files.save_picture = Some(picture.clone());
    let mut held = gpu.device.create_command_encoder(&Default::default());
    ensure!(record(&mut app, &mut held)?, "the frame drew no game");
    ensure!(
        app.files.save_picture.is_none(),
        "the picture waited for another frame"
    );
    // Only a hang ends this early: a software adapter can take many seconds
    // over the picture, and the frame's own encoder is still held back, so
    // finishing at all shows the picture did not wait on its submit.
    let start = std::time::Instant::now();
    while app.files.save_shots.busy() {
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "the picture waited on the frame's own submit"
        );
        gpu.device.poll(wgpu::PollType::Poll)?;
        let messages = app.files.save_shots.poll(&gpu.device);
        ensure!(
            messages.is_empty(),
            "a save picture is written quietly: {messages:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("the picture was written in {:.1?}", start.elapsed());
    // The console is the whole process's; only this picture's lines count.
    let failures: Vec<_> = bri_console::log::lines()
        .into_iter()
        .filter(|l| l.text.contains(&picture.display().to_string()))
        .map(|l| l.text)
        .collect();
    ensure!(failures.is_empty(), "the picture failed: {failures:?}");
    let written = image::open(&picture)
        .with_context(|| format!("the picture {} was not written", picture.display()))?;
    ensure!(
        (written.width(), written.height()) == SIZE,
        "the picture is the frame, unscaled: {}x{}",
        written.width(),
        written.height()
    );
    // The frame itself still submits after the picture.
    gpu.queue.submit([held.finish()]);
    Ok(())
}

#[test]
fn aim_on_a_body_finds_it_and_aim_beside_or_behind_does_not() {
    use glam::Vec3;
    let (feet, eye) = (Vec3::new(0.0, 0.0, -10.0), Vec3::new(0.0, 2.0, -10.0));
    let camera = Vec3::new(0.0, 1.5, 0.0);
    // Straight at the chest.
    assert!(super::aimed_at(camera, Vec3::NEG_Z, feet, eye, 0.5));
    // Two units to the side at ten away misses a half-unit body.
    let beside = (Vec3::new(2.0, 0.0, -10.0)).normalize();
    assert!(!super::aimed_at(camera, beside, feet, eye, 0.5));
    // Looking away.
    assert!(!super::aimed_at(camera, Vec3::Z, feet, eye, 0.5));
    // Over the head.
    let over = (Vec3::new(0.0, 2.0, -10.0)).normalize();
    assert!(!super::aimed_at(camera, over, feet, eye, 0.5));
}

/// Source-free ordinary App/host state eligibility, not source-game policy.
#[test]
fn scope_state_eligibility_follows_ordinary_authority_without_releasing_rmb() -> anyhow::Result<()>
{
    use super::*;
    use bri_ui::input::{InputEvent, MouseButton};
    use serde_json::json;
    let f = ContentRoot::synthetic()?;
    let mut packages = bri_package::packages::PackageSet::load_root(&f.root)?;
    let weapon_dir = packages.role_dir(&f.root, "weapons")?;
    let item_dir = packages.role_dir(&f.root, "item_presentation")?;
    let gun = bri_weapons::testing::GUN_IMAGE;
    let item = bri_weapons::testing::GUN_ITEM;
    let weapon_file = weapon_dir.join("weapons.json");
    let mut pack: serde_json::Value = serde_json::from_slice(&std::fs::read(&weapon_file)?)?;
    pack["images"][gun]["zoom"] = json!({"fov":40.0,"on_jet":true,"jets":false,"first_person":true,"overlay":"scope","allowed_states":["Ready","Fire","WaitRelease"]});
    // State eligibility is under test, not short timeout scheduling. Keep
    // barred states until the explicit Ready command: a busy host/client can
    // otherwise advance past Reload before the ordinary click reaches it.
    pack["images"][gun]["states"] = json!([
        {"name":"Draw"},
        {"name":"Ready","down":2},
        {"name":"Fire","ticks":2,"script":"onFire","timeout":3},
        {"name":"WaitRelease","up":1},
        {"name":"Lower"},
        {"name":"Hold"},
        {"name":"Raise"},
        {"name":"Reload"}
    ]);
    pack["images"][gun]["magazine"] =
        json!({"size":12,"ammo":"probe","reload_ticks":120,"reserve":0});
    pack["images"][gun]["follow_arm"] = json!(false);
    pack["images"][gun]["eye_offset"] = json!([0.35, -0.25, -0.9]);
    pack["images"][gun]["eye_rotation"] = json!([0., 0., 0.]);
    pack["images"][gun]["first_person_origin"] =
        serde_json::to_value(bri_weapons::FirstPersonOrigin::Eye)?;
    let weapon_bytes = serde_json::to_vec(&pack)?;
    std::fs::write(&weapon_file, &weapon_bytes)?;
    bri_weapons::Pack::from_json(&weapon_bytes)?;
    let presentation_file = item_dir.join("presentation.json");
    let mut presentation: crate::items::Presentation =
        serde_json::from_slice(&std::fs::read(&presentation_file)?)?;
    presentation.weapons_sha256 = crate::testing::sha256(&weapon_bytes);
    let image = presentation
        .images
        .get_mut(gun)
        .context("Fixture gun presentation")?;
    image.eye_offset = [0.35, -0.25, -0.9];
    image.eye_rotation_degrees = [0.; 3];
    image.first_person_origin = Some(bri_weapons::FirstPersonOrigin::Eye);
    image.follow_arm = false;
    image.overlay = Some("probe:scope".into());
    let overlay = crate::testing::png(16, 16, |x, y| {
        if (5..11).contains(&x) && (5..11).contains(&y) {
            [0, 0, 0, 0]
        } else {
            [40, 60, 80, 255]
        }
    })?;
    std::fs::write(item_dir.join("probe-scope.png"), &overlay)?;
    presentation.textures.insert(
        "probe:scope".into(),
        crate::items::TextureResource {
            file: "probe-scope.png".into(),
            sha256: crate::testing::sha256(&overlay),
            width: 16,
            height: 16,
            source: "invented scope".into(),
        },
    );
    std::fs::write(presentation_file, serde_json::to_vec(&presentation)?)?;
    let rules = f.root.join("ads-probe-rules");
    std::fs::create_dir(&rules)?;
    std::fs::write(rules.join("package.json"),json!({"schema_version":1,"id":"adsprobe","version":"1.0.0","api":1,"name":"Source free ADS diagnostic","license":"CC0-1.0","capabilities":["player"],"provides":[{"kind":"behaviour","id":"adsprobe:behaviour/main","file":"behaviour.json"},{"kind":"script","id":"adsprobe:script/main","file":"main.rhai"}]}).to_string())?;
    std::fs::write(
        rules.join("behaviour.json"),
        json!({"schema_version":1,"script":"main.rhai","on_loadout":true,"commands":[{"name":"draw"},{"name":"lower"},{"name":"hold"},{"name":"raise"},{"name":"reload"},{"name":"ready"}]}).to_string(),
    )?;
    std::fs::write(
        rules.join("main.rhai"),
        format!(
            "fn on_loadout(p) {{ require(give_item(p, \"{item}\", false)); }} fn cmd_draw(p) {{ require(set_image_state(p, \"Draw\")); }} fn cmd_lower(p) {{ require(set_image_state(p, \"Lower\")); }} fn cmd_hold(p) {{ require(set_image_state(p, \"Hold\")); }} fn cmd_raise(p) {{ require(set_image_state(p, \"Raise\")); }} fn cmd_reload(p) {{ require(set_image_state(p, \"Reload\")); }} fn cmd_ready(p) {{ require(set_image_state(p, \"Ready\")); }}"
        ),
    )?;
    packages.packages.push(bri_package::packages::PackageEntry {
        id: "adsprobe".into(),
        version: "1.0.0".into(),
        side: bri_package::packages::Side::Server,
        dir: "ads-probe-rules".into(),
        role: None,
    });
    std::fs::write(f.root.join("packages.json"), serde_json::to_vec(&packages)?)?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (800, 600))?;
    app.host_on_any_port();
    app.ui.core.pop(ScreenId::DefaultControls);
    app.apply_packages(&packages)?;
    app.ui.core.request(UiAction::HostGame {
        map: f.map.0.clone(),
        mode: ServerMode::SinglePlayer,
        game_mode: None,
        max_players: 1,
        server_name: "ADS diagnostic".into(),
        password: String::new(),
        admin_password: String::new(),
        super_admin_password: String::new(),
    });
    until(&mut app, "ordinary fixture host", |a| {
        matches!(a.ui.core.conn, ConnectionState::InGame { .. })
            && a.network_view().is_some_and(|v| {
                v.tools
                    .get(&v.owner)
                    .is_some_and(|t| t.slots.iter().any(|s| s.as_deref() == Some(item)))
            })
    })?;
    let slot = {
        let v = app.network_view().unwrap();
        v.tools[&v.owner]
            .slots
            .iter()
            .position(|s| s.as_deref() == Some(item))
            .unwrap()
    };
    app.ui.core.request(UiAction::UseTool { slot });
    until(&mut app, "ordinary equip/sample", |a| {
        a.network_view().is_some_and(|v| {
            v.tools[&v.owner].selected == Some(slot)
                && v.poses[&v.owner].player.grounded
                && a.world_items.held_image(v.owner, 0) == Some(gun)
        }) && a
            .net
            .held_ammo
            .as_ref()
            .is_some_and(|a| a.rounds == Some(12))
    })?;
    if app.controls.third_person_view() {
        app.ui
            .core
            .request(UiAction::Game(GameAction::ToggleFirstPerson { fast: true }));
    }
    until(&mut app, "first person", |a| {
        !a.controls.third_person_view() && a.controls.at_eye()
    })?;

    let owner = app.network_view().unwrap().owner;
    fn accepted(a: &App, state: &str) -> bool {
        a.network_view().is_some_and(|v| {
            v.weapons
                .images
                .get(&v.owner)
                .is_some_and(|images| images.iter().any(|m| m.hand == 0 && m.state == state))
        })
    }
    fn command(a: &mut App, name: &str) {
        a.ui.core.request(UiAction::Game(GameAction::Package {
            package: "adsprobe".into(),
            command: name.into(),
            pressed: None,
        }));
    }
    let rmb = |a: &mut App, down| {
        a.ui.handle_input(if down {
            InputEvent::MouseDown {
                button: MouseButton::Right,
                x: 400.,
                y: 300.,
            }
        } else {
            InputEvent::MouseUp {
                button: MouseButton::Right,
                x: 400.,
                y: 300.,
            }
        })
    };
    let lmb = |a: &mut App, down| {
        a.ui.handle_input(if down {
            InputEvent::MouseDown {
                button: MouseButton::Left,
                x: 400.,
                y: 300.,
            }
        } else {
            InputEvent::MouseUp {
                button: MouseButton::Left,
                x: 400.,
                y: 300.,
            }
        })
    };
    command(&mut app, "ready");
    until(&mut app, "initial native Ready", |a| accepted(a, "Ready"))?;
    rmb(&mut app, true);
    until(&mut app, "Ready scope", |a| {
        a.controls.aiming()
            && (a.controls.fov() - 40.).abs() < 0.01
            && a.view.scope_overlay.is_some()
    })?;
    assert!(app.controls.at_eye());
    assert!(
        !app.world_items
            .instances()
            .any(|(id, _)| id == crate::world_items::ItemIdentity::Mounted(owner, 0)),
        "scope hides the first-person rig"
    );
    lmb(&mut app, true);
    until(&mut app, "ordinary held shot WaitRelease", |a| {
        accepted(a, "WaitRelease")
            && a.net
                .held_ammo
                .as_ref()
                .is_some_and(|a| a.rounds == Some(11))
    })?;
    assert!(
        app.controls.aiming() && app.view.scope_overlay.is_some(),
        "accepted Fire/WaitRelease must retain scope with LMB still held"
    );
    lmb(&mut app, false);
    until(&mut app, "ordinary shot release", |a| accepted(a, "Ready"))?;
    let mut checked = Vec::new();
    for (name, state) in [
        ("draw", "Draw"),
        ("lower", "Lower"),
        ("hold", "Hold"),
        ("raise", "Raise"),
        ("reload", "Reload"),
    ] {
        command(&mut app, name);
        until(&mut app, "accepted barred image state", |a| {
            accepted(a, state)
                && !a.controls.aiming()
                && a.view.scope_overlay.is_none()
                && (a.controls.fov() - 90.).abs() < 0.01
        })?;
        assert!(
            !app.controls.third_person_view() && app.controls.at_eye(),
            "explicit first-person rig check"
        );
        assert!(
            app.world_items
                .instances()
                .any(|(id, _)| id == crate::world_items::ItemIdentity::Mounted(owner, 0)),
            "barred {state} must expose the same first-person rig"
        );
        assert!(
            !app.controls.movement().jet,
            "RMB still belongs to jets:false profile in {state}"
        );
        lmb(&mut app, true);
        lmb(&mut app, false);
        let tick = app.network_view().unwrap().tick;
        until(&mut app, "barred trigger processed", |a| {
            a.network_view().unwrap().tick >= tick + 6 && a.pending_requests() == 0
        })?;
        assert_eq!(
            app.net.held_ammo.as_ref().unwrap().rounds,
            Some(11),
            "host's {state} fire policy is unchanged"
        );
        checked.push(state);
        command(&mut app, "ready");
        until(&mut app, "held intent reaim after accepted Ready", |a| {
            accepted(a, "Ready")
                && a.controls.aiming()
                && a.view.scope_overlay.is_some()
                && (a.controls.fov() - 40.).abs() < 0.01
        })?;
    }
    rmb(&mut app, false);
    until(&mut app, "ordinary RMB release", |a| {
        !a.controls.aiming()
            && a.view.scope_overlay.is_none()
            && (a.controls.fov() - 90.).abs() < 0.01
    })?;
    rmb(&mut app, true);
    until(&mut app, "reaim before focus loss", |a| a.controls.aiming())?;
    app.ui.handle_input(InputEvent::FocusLost);
    until(&mut app, "focus releases RMB", |a| {
        !a.controls.held(HeldControl::Jet) && !a.controls.aiming() && a.view.scope_overlay.is_none()
    })?;
    assert_ne!(slot, 0, "positive different-item swap");
    app.ui.core.request(UiAction::UseTool { slot: 0 });
    until(&mut app, "ordinary different-item swap", |a| {
        a.world_items.held_image(owner, 0) != Some(gun)
            && a.network_view().unwrap().tools[&owner].selected == Some(0)
    })?;
    assert!(app.view.scope_overlay.is_none());
    app.ui.core.request(UiAction::UseTool { slot });
    until(&mut app, "ordinary rifle redraw", |a| {
        a.world_items.held_image(owner, 0) == Some(gun) && accepted(a, "Draw")
    })?;
    command(&mut app, "ready");
    until(&mut app, "redraw fixture Ready", |a| accepted(a, "Ready"))?;
    rmb(&mut app, true);
    until(&mut app, "scope before death", |a| {
        a.view.scope_overlay.is_some()
    })?;
    app.ui.core.request(UiAction::Game(GameAction::Suicide));
    until(&mut app, "ordinary death clears scope", |a| {
        !a.network_view().unwrap().vitals[&owner].alive
            && !a.controls.aiming()
            && a.view.scope_overlay.is_none()
    })?;
    rmb(&mut app, false);
    until(&mut app, "ordinary respawn eligibility", |a| {
        let v = a.network_view().unwrap();
        v.tick >= v.vitals[&owner].respawn_tick
    })?;
    lmb(&mut app, true);
    lmb(&mut app, false);
    until(&mut app, "ordinary respawn", |a| {
        a.network_view().unwrap().vitals[&owner].alive
    })?;
    app.ui.core.request(UiAction::UseTool { slot });
    until(&mut app, "respawn rifle Draw", |a| {
        accepted(a, "Draw") && a.world_items.held_image(owner, 0) == Some(gun)
    })?;
    command(&mut app, "ready");
    until(&mut app, "respawn rifle Ready", |a| {
        accepted(a, "Ready") && a.world_items.held_image(owner, 0) == Some(gun)
    })?;
    assert!(!app.controls.aiming() && app.view.scope_overlay.is_none());
    rmb(&mut app, true);
    until(&mut app, "fresh held input after respawn", |a| {
        a.controls.aiming() && a.view.scope_overlay.is_some()
    })?;
    rmb(&mut app, false);
    until(&mut app, "final release", |a| {
        !a.controls.aiming() && a.view.scope_overlay.is_none()
    })?;
    eprintln!(
        "ZOOM_STATE_APP_GREEN allowed Ready/Fire/WaitRelease; barred={checked:?}; ordinary shot12->11; each barred fire preserved11; RMB ownership/release/focus/different-item swap/death/respawn pass; same-ID remount not asserted"
    );
    Ok(())
}

#[test]
fn weapon_frame_probe_drops_owned_buffers_on_toggle_session_reset_and_disconnect()
-> anyhow::Result<()> {
    use super::*;
    use crate::weapon_effects::WeaponFrameObservation;
    let f = ContentRoot::synthetic()?;
    let state = f.state()?;
    let mut app = App::load(&f.root, state.path(), (320, 240))?;
    assert!(!app.fx.weapon_frame_probe && app.weapon_frame_observation().is_none());
    app.set_weapon_frame_probe(true);
    let sample = WeaponFrameObservation {
        session: Some(99),
        replica_tick: 100,
        owner: 1,
        cue_cursor: 9,
        camera: bri_fx_runtime::Camera {
            view_projection: glam::Mat4::IDENTITY,
            position: Vec3::ZERO,
            right: Vec3::X,
            up: Vec3::Y,
        },
        attachments: Vec::new(),
        mounted_images: Vec::new(),
        local_views: Vec::new(),
        weapon_frame: Default::default(),
        combined_particles: 0,
        combined_lights: 0,
        cut_sprites: 0,
        cut_lights: 0,
    };
    app.fx.weapon_effect_session = Some(99);
    app.fx.weapon_frame_observation = Some(sample.clone());
    assert!(
        app.weapon_frame_observation().is_none(),
        "no current entered session: reject stale capture"
    );
    app.reset_weapon_effect_session(100, 9);
    assert!(app.fx.weapon_frame_observation.is_none());
    app.fx.weapon_frame_observation = Some(sample.clone());
    app.set_weapon_frame_probe(false);
    assert!(app.fx.weapon_frame_observation.is_none());
    app.set_weapon_frame_probe(true);
    app.fx.weapon_frame_observation = Some(sample);
    app.disconnect();
    assert!(app.fx.weapon_frame_observation.is_none());
    assert!(app.weapon_frame_observation().is_none());
    Ok(())
}
#[test]
fn menu_photos_change_through_the_application_frame() -> anyhow::Result<()> {
    use super::*;
    use bri_ui::{draw::DrawCmd, pack::TexKey};
    let fixture = ContentRoot::synthetic()?;
    let state = fixture.state()?;
    let dir = bri_package::testing::pack_dir(&fixture.root, "ui_pack");
    let path = dir.join("ui-pack.json");
    let mut pack: bri_ui::schema::UiPack = serde_json::from_slice(&std::fs::read(&path)?)?;
    for (name, color) in [("one", [230, 20, 20, 255]), ("two", [20, 20, 230, 255])] {
        let file = format!("{name}.png");
        let bytes = crate::testing::png(32, 24, |_, _| color)?;
        std::fs::write(dir.join(&file), &bytes)?;
        pack.images.insert(
            format!("screenshots/{name}"),
            bri_ui::schema::ImageEntry {
                file,
                width: 32,
                height: 24,
                sha256: crate::testing::sha256(&bytes),
                source: "invented menu regression".into(),
            },
        );
    }
    let mut background = bri_ui::screens::bitmap(
        "GuiDefaultProfile",
        bri_ui::geom::Rect::new(0, 0, 640, 480),
        "screenshots/one",
    );
    background.name = Some("MM_BG".into());
    background.h_sizing = bri_ui::schema::HSizing::Width;
    background.v_sizing = bri_ui::schema::VSizing::Height;
    pack.layouts
        .get_mut("MainMenuGui")
        .unwrap()
        .children
        .insert(0, background);
    std::fs::write(path, serde_json::to_vec(&pack)?)?;
    let mut app = App::load(&fixture.root, state.path(), (640, 480))?;
    let photo = |app: &App| {
        app.ui
            .draw()
            .cmds
            .into_iter()
            .find_map(|command| match command {
                DrawCmd::Image { tex, dst, tint, .. }
                    if dst == [0., 0., 640., 480.] && tint[3] == 255 =>
                {
                    Some(tex)
                }
                _ => None,
            })
            .expect("the main menu must draw a photograph")
    };
    // Allow asynchronous file preparation without advancing slideshow time.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        app.frame(Duration::ZERO)?;
        app.ui.update(0);
        if app
            .menu_backgrounds
            .view()
            .is_some_and(|b| b.next.is_some())
        {
            break;
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "menu photos did not prepare"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let first = photo(&app);
    assert!(!matches!(
        first,
        TexKey::FontSheet(..) | TexKey::Fallback(..)
    ));
    for _ in 0..60 {
        app.frame(Duration::from_millis(100))?;
        app.ui.update(100);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_ne!(
        first,
        photo(&app),
        "the menu is stuck on the first photo after six seconds"
    );
    Ok(())
}

#[test]
#[ignore = "requires generated v20 content and an offscreen GPU"]
fn menu_slideshow_actual_pack_pixels_and_personal_photo() -> anyhow::Result<()> {
    use super::*;
    let fixture = ContentRoot::content()?;
    let state = fixture.state()?;
    let mut app = App::load(&fixture.root, state.path(), (960, 540))?;
    app.lobby.update_check = None; // Keep the menu text fixed during pixel comparisons.
    assert!(
        app.content
            .ui_pack
            .data
            .images
            .keys()
            .filter(|k| k.starts_with("screenshots/"))
            .count()
            >= 2,
        "the assembled package needs stock photographs"
    );
    let ready = |app: &mut App| -> anyhow::Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while app.menu_backgrounds.view().is_none_or(|b| b.next.is_none()) {
            app.frame(Duration::ZERO)?;
            app.ui.update(0);
            anyhow::ensure!(
                std::time::Instant::now() < deadline,
                "the menu photographs never became ready"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    };
    ready(&mut app)?;
    let gpu = bri_ui::gpu::Headless::new()?;
    let mut renderer = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    let capture =
        |app: &mut App, renderer: &mut bri_ui::gpu::UiRenderer| -> anyhow::Result<Vec<u8>> {
            app.menu_backgrounds
                .upload(&gpu.device, &gpu.queue, renderer);
            gpu.render_rgba(
                renderer,
                &app.ui.core.pack,
                &app.ui.draw(),
                (960, 540),
                app.ui.scale(),
                [0., 0., 0., 1.],
            )
        };
    let before = capture(&mut app, &mut renderer)?;
    app.frame(Duration::from_secs(4))?;
    app.ui.update(4000);
    app.frame(Duration::from_millis(500))?;
    app.ui.update(500);
    assert_eq!(app.ui.core.menu_background.as_ref().unwrap().blend, 0.5);
    let middle = capture(&mut app, &mut renderer)?;
    app.frame(Duration::from_millis(500))?;
    app.ui.update(500);
    let after = capture(&mut app, &mut renderer)?;
    let mut changed = 0;
    for ((a, b), m) in before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .zip(middle.chunks_exact(4))
    {
        if (0..3).any(|i| a[i].abs_diff(b[i]) > 20) {
            changed += 1;
            for i in 0..3 {
                let expected = ((u16::from(a[i]) * 127 + u16::from(b[i]) * 128) / 255) as u8;
                assert!(
                    m[i].abs_diff(expected) <= 3,
                    "fade pixel {m:?} disagrees with endpoints {a:?} / {b:?}"
                );
            }
        }
    }
    assert!(
        changed > 100_000,
        "the full-size photographs did not visibly change ({changed} pixels)"
    );
    // Re-upload the same two photographs after a device restart, without rereading files.
    app.menu_backgrounds.gpu_stopped();
    let mut restored = bri_ui::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
    assert_eq!(capture(&mut app, &mut restored)?, after);
    let out = std::env::var_os("BRI_MENU_OUT")
        .map(PathBuf::from)
        .unwrap_or(fixture.out("menu-slideshow")?);
    std::fs::create_dir_all(&out)?;
    for (name, rgba) in [
        ("before", &before),
        ("half-fade", &middle),
        ("after", &after),
    ] {
        image::save_buffer(
            out.join(format!("{name}.png")),
            rgba,
            960,
            540,
            image::ColorType::Rgba8,
        )?;
    }
    // This is the same screenshots directory normal screenshot actions write.
    // Force the existing stock library to one current photo so the newly added
    // personal photo is the only next choice; exercise the real return scan.
    app.menu_backgrounds.retain_current_for_test();
    let directory = state.path().join("screenshots");
    std::fs::create_dir_all(&directory)?;
    std::fs::write(
        directory.join("Blockland_test.png"),
        crate::testing::png(40, 80, |_, y| {
            if !(20..60).contains(&y) {
                [255, 0, 0, 255]
            } else {
                [0, 220, 0, 255]
            }
        })?,
    )?;
    app.menu_backgrounds
        .tick(Duration::ZERO, false, &app.runtime);
    ready(&mut app)?;
    app.frame(Duration::from_secs(5))?;
    app.ui.update(5000);
    let personal = capture(&mut app, &mut renderer)?;
    image::save_buffer(
        out.join("personal-portrait.png"),
        &personal,
        960,
        540,
        image::ColorType::Rgba8,
    )?;
    let pixel = |x: usize, y: usize| &personal[(y * 960 + x) * 4..(y * 960 + x) * 4 + 4];
    assert_eq!(
        pixel(950, 10),
        [0, 220, 0, 255],
        "portrait photo must cover/crop instead of stretching its red ends"
    );
    // Stay left of the original copyright artwork in the lower-right corner.
    assert_eq!(pixel(700, 530), [0, 220, 0, 255]);
    println!(
        "menu: stock before/half/after; {changed} changing pixels; GPU recovery; personal screenshot and portrait crop; {}",
        out.display()
    );
    Ok(())
}

#[test]
fn a_talking_name_is_bold_and_its_blue_follows_loudness() {
    let white = [255u8; 3];
    // Quiet speech is bold and only a fourth of the way over to dark blue.
    let (quiet, bold) = super::voice_tag(white, 0.0);
    assert!(bold, "talking is bold");
    assert_eq!(quiet, [179, 217, 255], "quiet speech stays readable");
    // Loud speech reaches dark blue itself.
    let (loud, _) = super::voice_tag(white, 1.0);
    assert_eq!(loud, [64, 160, 255], "full loudness is bright blue");
    // The shade moves monotonically with the level in between...
    let mid = super::voice_tag(white, 0.5).0;
    assert_eq!(mid[2], 255);
    for i in 0..2 {
        assert!(
            mid[i] < quiet[i] && mid[i] > loud[i],
            "channel {i}: {mid:?}"
        );
    }
    // ...and out-of-range levels are tamed to the ends.
    assert_eq!(super::voice_tag(white, 9.0).0, loud);
    assert_eq!(super::voice_tag(white, -1.0).0, quiet);
}
