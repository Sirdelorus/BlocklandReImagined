//! A mode owns the starting grid, the course and the finish. No player
//! input, steering, seat or vehicle pose is supplied by the test.
mod gauntlet;
#[path = "support/ramp.rs"]
mod ramp;

use bri_sim::session::{Command, PackageArg, PackageCommand};
use gauntlet::{Arena, spawner};
use glam::Vec3;
use ramp::Jump::{self, Catch, Drop, Long, Ramp, Short};
use serde_json::json;

const MODE: &str = r#"
fn on_object(e) {
    if e["ref"] == "vehicle:" + get("car") {
        let driver = if e.kind == "removed" || e.driver == () { -1 } else { e.driver };
        set("driver", driver);
    }
}
fn cmd_grid(host, vehicle, jump) {
    set("jump", jump);
    set("car", vehicle);
    set_vehicle_power(vehicle, false);
    add_bot(player(host).minigame, #{kind:"bot.blockhead", name:"Driver"});
}
fn cmd_mark(host, known) {
    set("marked",known);
    if known { for p in bots() { add_player(p.id, "section", 1); } }
}
fn cmd_approach(host) { set("preview", true); }
fn cmd_go(host) {
    set_vehicle_power(get("car"), true);
    set("live", true);
}
fn road() { [[0.0, 44.0], [28.0, 16.0], [60.0, 16.0]] }
fn bot_objectives(p) {
    let car = get("car");
    if !player(p).bot || car < 0 || get_player(p, "finished") { return []; }
    if get("jump") {
        if get("preview") && get_player(p,"section") == 0 {
            return [#{kind:"drive", id:"road", vehicle:car,
                at:[-40.0,12.0,24.0], exit:[-40.0,8.0,-52.0], next_launch:[-40.0,12.0,0.0],
                completion:#{scope:"player", key:"section"}}];
        }
        let leg = #{kind:"drive", id:"straight", vehicle:car,
            at:[-40.0,8.0,-52.0],
            completion:#{scope:"player", key:"section"}};
        // Raising the priority after a dismount must not erase a failed assignment.
        if get("live") && !player(p).mounted { leg.weight = 2.0; }
        if get("marked") { leg.launch = [get("lip_x"),12.0,0.0]; }
        if get("through") { leg.exit = [-35.0,8.0,-58.0]; }
        if get("long") {
            leg.at = [-40.0,8.0,-96.0];
            leg.exit = [-40.0,8.0,-108.0];
        }
        return [leg];
    }
    let i = get_player(p, "section");
    let target = road()[i];
    let offer = #{kind:"drive", id:"road", vehicle:car, at:[target[0], 0.0, target[1]],
        completion:#{scope:"player", key:"section"}};
    if get("through") && i+1 < road().len() {
        let next = road()[i+1];
        offer.exit = [next[0], 0.0, next[1]];
        if i+2 < road().len() {
            let bend = road()[i+2];
            offer.lookahead = [[bend[0], 0.0, bend[1]]];
        }
    }
    [offer]
}
fn on_tick() {
    if !get("live") { return; }
    for p in players() + bots() {
        if p.id != get("driver") || !p.mounted || get_player(p.id, "finished") { continue; }
        // Only the finish scores. The two bends just describe the road.
        let finish = if get("jump") {
            p.z < -45.0 && p.y >= 8.0 && abs(p.x + 40.0) < 10.0
        } else { p.x >= 54.0 && abs(p.z - 16.0) < 8.0 };
        if finish {
            add_score(p.id, 1);
            set_player(p.id, "finished", true);
            add_player(p.id, "section", 1);
            continue;
        }
        if get("jump") {
            if get("preview") && p.z < 30.0 && get_player(p.id,"section") == 0 {
                add_player(p.id,"section",1);
            }
            continue;
        }
        let i = get_player(p.id, "section");
        let point = road()[i];
        let x = p.x - point[0];
        let z = p.z - point[1];
        if i < 2 && x*x + z*z < 36.0 { add_player(p.id, "section", 1); }
    }
}
"#;

fn grid(
    kind: &str,
    pack: Option<bri_vehicles::Pack>,
    jump: Option<Jump>,
    blocked: bool,
    through: bool,
) -> (Arena, u64, u64, u64) {
    let (mut arena, mut bricks) = if let Some(jump) = jump {
        ramp::course(kind, jump)
    } else {
        let mut bay = spawner(kind, Vec3::new(0., 0.1, 88.));
        bay.colliding = false;
        (Arena::new(&[kind]), vec![bay])
    };
    if let Some(pack) = pack {
        arena
            .s
            .set_vehicle_pack(pack, gauntlet::blockhead_kinds())
            .unwrap();
    }
    // On the wide short ramp the marker is one lane to the right.
    // The parked car, when present, stays in the driver's actual lane.
    let lip_x = if matches!(jump, Some(Short(_))) {
        -37.
    } else {
        -40.
    };
    arena.package(
        "road-test",
        &["minigame", "player", "physics", "bots"],
        json!({"bot_objectives":true, "on_object":true, "tick_interval":4,
            "commands":[{"name":"grid","args":["int","bool"]},{"name":"go"},{"name":"approach"},{"name":"mark","args":["bool"]}],
            "state":{"global":{"long":{"default":matches!(jump, Some(Long(_)))},"lip_x":{"default":lip_x},"preview":{"default":false},"marked":{"default":true},"through":{"default":through},"jump":{"default":false},"driver":{"default":-1},"car":{"default":-1},"live":{"default":false}},
                "player":{"section":{"default":0},"finished":{"default":false}}}}),
        MODE,
    );
    let owner = arena.join("Starter", Vec3::new(-60.0, 0.05, 75.0));
    if blocked {
        let mut bay = spawner(kind, Vec3::new(-40., 8.1, -jump.unwrap().gap() - 13.));
        bay.colliding = false;
        bricks.push(bay);
    }
    arena.load(owner, bricks);
    arena.minigame(
        owner,
        bri_minigames::Settings {
            loadout: Default::default(),
            ..Default::default()
        },
    );
    arena.step(20);
    arena
        .s
        .set_spawn_points(vec![jump.map_or(Vec3::new(-7., 0.05, 88.), Jump::driver)])
        .unwrap();
    let car = arena
        .s
        .vehicle_infos()
        .iter()
        .find(|v| v.definition == kind)
        .unwrap()
        .id;
    let cmd = |name: &str, args| {
        Command::Package(PackageCommand {
            package: "road-test".into(),
            command: name.into(),
            args,
        })
    };
    arena.command(
        owner,
        cmd(
            "grid",
            vec![
                PackageArg::Int(car as i64),
                PackageArg::Bool(jump.is_some()),
            ],
        ),
    );
    arena.step(2);
    let bot = arena.bots()[0];
    for _ in 0..1200 {
        arena.step(1);
        if arena.s.mounted(bot).is_some() {
            break;
        }
    }
    assert_eq!(
        arena.s.mounted(bot),
        Some((car, 0)),
        "boarding: {:?} {:?}",
        arena.s.bot_thoughts(),
        arena.s.package_diagnostics()
    );
    assert!(
        arena
            .s
            .vehicle_infos()
            .iter()
            .any(|v| v.id == car && v.powered_off)
    );
    let grid = arena.feet(bot).unwrap();
    for _ in 0..960 {
        arena.step(1);
        assert_eq!(arena.s.mounted(bot), Some((car, 0)), "wait for the start");
    }
    assert!(arena.feet(bot).unwrap().distance(grid) < 2.);
    arena.command(owner, cmd("go", vec![]));
    (arena, owner, bot, car)
}

fn race(kind: &str, pack: Option<bri_vehicles::Pack>, jump: Option<Jump>, through: bool) {
    let (mut arena, _, bot, car) = grid(kind, pack, jump, false, through);
    let mut bends = [false; 2];
    let (mut approach, mut airborne, mut landed) = (false, false, false);
    let mut caught_slope = false;
    for tick in 0..7200 {
        arena.step(1);
        let p = arena.feet(bot).unwrap();
        if let Some(jump) = jump {
            let pose = arena
                .s
                .vehicle_poses()
                .into_iter()
                .find(|v| v.id == car)
                .unwrap();
            let contact = pose.wheel_contact.iter().any(|v| *v);
            let [_, y, z] = pose.position;
            approach |= contact && z > 0.;
            airborne |= approach && !contact && z < 0. && z > -jump.gap();
            if let Catch(gap) = jump {
                // The test car extends 2.4 units ahead of its centre.
                // Even its nose must still be short of the flat deck.
                caught_slope |= airborne && contact && z < -gap && z - 2.4 > -gap - 16.;
            }
            landed |= airborne && contact && z < -jump.gap() && y >= 8.;
        }
        assert_eq!(
            arena.s.mounted(bot),
            Some((car, 0)),
            "left at {tick}: {p:?}"
        );
        bends[0] |= p.distance(Vec3::new(0., 0., 44.)) < 8.;
        bends[1] |= p.distance(Vec3::new(28., 0., 16.)) < 8.;
        if arena.s.vitals()[&bot].score == 1 {
            assert_eq!(
                arena.s.package_value("road-test", bot, "section"),
                Some(json!(if jump.is_some() { 1 } else { 3 }))
            );
            if jump.is_some() {
                assert!(landed);
                if matches!(jump, Some(Catch(_))) {
                    assert!(caught_slope);
                }
            } else {
                assert_eq!(bends, [true, true]);
            }
            arena.step(120);
            assert!(
                arena
                    .s
                    .bot_thoughts()
                    .iter()
                    .all(|b| b.objective_detail.is_none())
            );
            return;
        }
    }
    panic!(
        "finish missed: {:?} {:?}",
        arena.s.bot_thoughts(),
        arena.s.package_diagnostics()
    );
}

#[test]
fn a_driver_boards_waits_for_power_and_races_to_a_single_finish() {
    race(bri_vehicles::testing::CAR, None, None, false);
    race(bri_vehicles::testing::CAR, None, None, true);
}
#[test]
fn a_receiving_slope_can_catch_the_driver_before_the_flat_deck() {
    let car = bri_vehicles::testing::CAR;
    race(car, None, Some(Catch(10.)), true);
    stop_before_launch(car, None, Catch(42.), false);
}

#[test]
fn short_takeoff_checks_the_actual_lane_on_a_wide_road() {
    let car = bri_vehicles::testing::CAR;
    race(car, None, Some(Short(8.)), true);
    stop_before_launch(car, None, Short(8.), true);
    stop_before_launch(car, None, Short(42.), false);
}

#[test]
fn a_newly_marked_crossing_can_release_an_edge_stop_while_still_moving() {
    let (mut arena, host, bot, car) = grid(
        bri_vehicles::testing::CAR,
        None,
        Some(Drop(8.)),
        false,
        true,
    );
    let mark = |known| {
        Command::Package(PackageCommand {
            package: "road-test".into(),
            command: "mark".into(),
            args: vec![PackageArg::Bool(known)],
        })
    };
    arena.command(host, mark(false));
    let mut marked = false;
    for _ in 0..2400 {
        arena.step(1);
        assert_eq!(arena.s.mounted(bot), Some((car, 0)));
        if !marked
            && arena
                .s
                .bot_thoughts()
                .iter()
                .any(|b| b.bot == bot && b.driving.as_ref().is_some_and(|d| d.edge && d.brake))
        {
            // The mode records progress and supplies the next road leg
            // on the first tick after the driver detects the drop.
            arena.command(host, mark(true));
            marked = true;
        }
        if marked && arena.feet(bot).unwrap().z > 0. {
            let pose = arena
                .s
                .vehicle_poses()
                .into_iter()
                .find(|v| v.id == car)
                .unwrap();
            assert!(pose.velocity[2] < -0.5, "lost the run-up before the lip");
        }
        if arena.s.vitals()[&bot].score == 1 {
            assert!(marked);
            return;
        }
    }
    panic!("driver missed a newly marked crossing, marked={marked}");
}

#[test]
fn a_stalled_delivery_does_not_immediately_claim_the_same_seat() {
    let (mut arena, host, bot, _) = grid(
        bri_vehicles::testing::CAR,
        None,
        Some(Drop(42.)),
        false,
        false,
    );
    for _ in 0..2400 {
        arena.step(1);
        if arena.s.bot_seat_leaves().contains_key("stalled") {
            break;
        }
    }
    assert_eq!(arena.s.bot_seat_leaves().get("stalled"), Some(&1));
    for _ in 0..180 {
        arena.step(1);
        assert_eq!(arena.s.mounted(bot), None, "reboarded a failed drive");
    }
    // The same job id can offer a different route before the original
    // cooldown expires. Withdraw the launch and allow normal navigation.
    arena.command(
        host,
        Command::Package(PackageCommand {
            package: "road-test".into(),
            command: "mark".into(),
            args: vec![PackageArg::Bool(false)],
        }),
    );
    for _ in 0..150 {
        arena.step(1);
        if arena
            .s
            .bot_thoughts()
            .iter()
            .any(|t| t.bot == bot && t.objective_detail.is_some())
        {
            return;
        }
    }
    panic!(
        "changed route was still excluded: {:?}",
        arena.s.bot_thoughts()
    );
}

#[test]
fn plans_a_long_gap_before_the_last_road_direction() {
    preview_approach(false);
    preview_approach(true);
}

fn preview_approach(blocked: bool) {
    let (mut arena, host, bot, car) = grid(
        bri_vehicles::testing::CAR,
        None,
        Some(Drop(12.)),
        blocked,
        true,
    );
    arena.command(
        host,
        Command::Package(PackageCommand {
            package: "road-test".into(),
            command: "approach".into(),
            args: vec![],
        }),
    );
    let mut airborne = false;
    let mut braked = false;
    for _ in 0..2400 {
        arena.step(1);
        let pose = arena
            .s
            .vehicle_poses()
            .into_iter()
            .find(|v| v.id == car)
            .unwrap();
        let [_, y, z] = pose.position;
        let contact = pose.wheel_contact.iter().any(|c| *c);
        assert_eq!(arena.s.mounted(bot), Some((car, 0)), "left at {z}, {y}");
        assert!(y > 7., "missed at {z}, {y}");
        if blocked {
            assert!(z > 0., "drove off a blocked approach at {z}");
            braked |= arena
                .s
                .bot_thoughts()
                .iter()
                .any(|t| t.bot == bot && t.driving.as_ref().is_some_and(|d| d.edge && d.brake));
            if braked && Vec3::from(pose.velocity).length() < 0.5 {
                return;
            }
            continue;
        }
        airborne |= z < 0. && z > -12. && !contact;
        if airborne && contact && z < -12. {
            return;
        }
    }
    panic!(
        "approach unresolved, blocked={blocked}, {:?}",
        arena.s.bot_thoughts()
    );
}

#[test]
fn a_driver_brakes_when_the_same_ramp_cannot_reach_the_far_side() {
    stop_before_launch(bri_vehicles::testing::CAR, None, Ramp(42.), false);
}
#[test]
fn a_parked_car_blocks_a_jump_that_otherwise_lands() {
    stop_before_launch(bri_vehicles::testing::CAR, None, Ramp(8.), true);
}
fn stop_before_launch(kind: &str, pack: Option<bri_vehicles::Pack>, jump: Jump, blocked: bool) {
    let (mut arena, _, bot, car) = grid(kind, pack, Some(jump), blocked, false);
    if blocked {
        assert!(
            arena
                .s
                .vehicle_poses()
                .iter()
                .any(|v| v.id != car && v.position[2] < -jump.gap())
        );
    }
    let mut braked = false;
    for _ in 0..1440 {
        arena.step(1);
        let pose = arena
            .s
            .vehicle_poses()
            .into_iter()
            .find(|v| v.id == car)
            .unwrap();
        let [_, height, z] = pose.position;
        assert!(
            z > 0.0 && height > 7.0,
            "drove off the ramp at {z}, {height}"
        );
        let thoughts = arena.s.bot_thoughts();
        braked |= z < 20.
            && thoughts
                .iter()
                .any(|t| t.bot == bot && t.driving.as_ref().is_some_and(|d| d.edge && d.brake));
        if braked && Vec3::from(pose.velocity).length() < 0.5 {
            assert_eq!(arena.s.vitals()[&bot].score, 0);
            return;
        }
    }
    panic!("did not approach and stop before the missing landing");
}
#[test]
fn a_driver_jumps_a_gap_and_reaches_the_finish() {
    race(bri_vehicles::testing::CAR, None, Some(Ramp(8.)), false);
    race(bri_vehicles::testing::CAR, None, Some(Ramp(8.)), true);
}

#[test]
fn a_slow_accelerating_car_builds_speed_early_but_still_respects_a_blocked_landing() {
    let car = bri_vehicles::testing::CAR;
    let pack = bri_vehicles::testing::pack_with(|d| {
        if d.id == car {
            d.max_speed = 45.;
            d.engine_force = 1250.;
        }
    });
    race(car, Some(pack.clone()), Some(Long(24.)), true);
    stop_before_launch(car, Some(pack), Long(24.), true);
}

#[test]
fn a_level_takeoff_still_needs_a_reachable_clear_landing_below() {
    let car = bri_vehicles::testing::CAR;
    race(car, None, Some(Drop(8.)), true);
    stop_before_launch(car, None, Drop(42.), false);
    stop_before_launch(car, None, Drop(8.), true);
}

const KART: &str = "speedkart-karts:vehicle/speedkartvehicle";
fn kart_pack() -> Option<bri_vehicles::Pack> {
    let path = std::path::PathBuf::from(std::env::var_os("BRI_KART_VEHICLES").unwrap());
    Some(bri_vehicles::Pack::load(&path).unwrap())
}

#[test]
#[ignore = "requires BRI_KART_VEHICLES pointing at a local converted SpeedKart vehicles.json"]
fn external_kart_on_the_same_course() {
    race(KART, kart_pack(), None, false);
    race(KART, kart_pack(), None, true);
}

#[test]
#[ignore = "requires BRI_KART_VEHICLES pointing at a local converted SpeedKart vehicles.json"]
fn external_kart_across_a_gap() {
    race(KART, kart_pack(), Some(Ramp(8.)), false);
    race(KART, kart_pack(), Some(Long(28.)), true);
    stop_before_launch(KART, kart_pack(), Long(28.), true);
    for launch in [Ramp, Drop] {
        race(KART, kart_pack(), Some(launch(8.)), true);
        stop_before_launch(KART, kart_pack(), launch(42.), false);
        stop_before_launch(KART, kart_pack(), launch(8.), true);
    }
}

#[test]
fn a_driver_started_short_of_the_run_up_regains_speed_and_crosses() {
    // Cavern Cross direction 25 stalled racers that reached the lip too
    // slowly to launch. Started too close to the lip, the driver backs off
    // to the run-up, completes the crossing mounted, and the lip records
    // the verdicts: the edge stop holds while the run-up rebuilds, the
    // crossing is refused short of the lip, then admitted across it.
    let (mut arena, _, bot, car) = grid(
        bri_vehicles::testing::CAR,
        None,
        Some(Jump::Late { gap: 16., deck: 96 }),
        false,
        true,
    );
    let mut verdicts: Vec<(bool, bool, Option<&'static str>)> = Vec::new();
    let mut crossed = None;
    for tick in 0..3600 {
        arena.step(1);
        let pose = arena
            .s
            .vehicle_poses()
            .into_iter()
            .find(|v| v.id == car)
            .unwrap();
        let [_, _, z] = pose.position;
        let driving = arena
            .s
            .bot_thoughts()
            .into_iter()
            .find(|t| t.bot == bot)
            .and_then(|t| t.driving);
        if let Some(d) = driving
            && z < 26.
            && z > -2.
        {
            verdicts.push((d.edge, d.edge_stop, d.crossing));
        }
        assert_eq!(arena.s.mounted(bot), Some((car, 0)), "left at {tick}: {z}");
        if arena.s.vitals()[&bot].score == 1 {
            crossed = Some(tick);
            break;
        }
    }
    let tick = crossed.unwrap_or_else(|| {
        panic!(
            "the backed-off run-up never crossed: {:?}",
            arena.s.bot_thoughts()
        )
    });
    assert!(tick < 2400, "crossed too late: {tick}");
    // The edge stop held the driver at the lip while the run-up rebuilt.
    assert!(
        verdicts.iter().any(|(edge, stop, _)| *edge && *stop),
        "no edge stop at the lip: {verdicts:?}"
    );
    // The crossing was refused short of the lip and admitted across it.
    assert!(
        verdicts
            .iter()
            .any(|(_, _, c)| c.is_some() && *c != Some("land")),
        "the lip never recorded a refusal: {verdicts:?}"
    );
    assert!(
        verdicts.iter().any(|(_, _, c)| *c == Some("land")),
        "the crossing was never admitted: {verdicts:?}"
    );
}

#[test]
fn a_driver_held_at_an_unreachable_lip_stops_at_the_edge_and_gives_up() {
    // The same lip with a gap the backed-off run-up cannot reach. The
    // driver never abandons a moving car to the drop: it brakes to rest
    // short of the lip, the give-up follows at rest, and the car stays on
    // the approach instead of sticking below the deck.
    check_failed_approach(96, false);
}

#[test]
fn a_short_rear_deck_is_reported_before_retrying_the_jump() {
    check_failed_approach(12, true);
}

fn check_failed_approach(deck: u8, short: bool) {
    let (mut arena, host, bot, car) = grid(
        bri_vehicles::testing::CAR,
        None,
        Some(Jump::Late { gap: 20., deck }),
        false,
        true,
    );
    let mut saw_short = false;
    let mut stalls = 0;
    for tick in 0..4200 {
        arena.step(1);
        if stalls > 0 {
            assert_eq!(arena.s.mounted(bot), None, "reboarded at {tick}");
        }
        if !saw_short {
            saw_short = arena
                .s
                .bot_thoughts()
                .into_iter()
                .find(|t| t.bot == bot)
                .and_then(|t| t.driving)
                .and_then(|d| d.crossing)
                == Some("short-run-up");
        }
        let pose = arena
            .s
            .vehicle_poses()
            .into_iter()
            .find(|v| v.id == car)
            .unwrap();
        let [_, y, z] = pose.position;
        assert!(
            z > 0. && y >= 8. && z < 16. + deck as f32,
            "drove off the lip into the gap at tick {tick}: z={z}, y={y}"
        );
        assert_ne!(
            arena.s.vitals()[&bot].score,
            1,
            "an unreachable gap was crossed"
        );
        stalls = *arena.s.bot_seat_leaves().get("stalled").unwrap_or(&0);
    }
    assert_eq!(saw_short, short);
    assert_eq!(stalls, 1, "repeated the same failed run-up");
    assert_eq!(arena.s.mounted(bot), None);

    // The same car and lip can be offered for a new progress counter.
    arena.command(
        host,
        Command::Package(PackageCommand {
            package: "road-test".into(),
            command: "mark".into(),
            args: vec![PackageArg::Bool(true)],
        }),
    );
    for _ in 0..1200 {
        arena.step(1);
        if arena.s.mounted(bot) == Some((car, 0)) {
            return;
        }
    }
    panic!("a fresh assignment could not use the car");
}
