//! The stale collected count of the treasure chest: the game kept counting
//! chests found on a map that was gone (clear a map of 3 chests, load a map
//! of 4, and the game still thinks 3 were collected). The engine's native
//! chest handling keys finds by position and rotation and never prunes, so
//! it keeps the stale count; the `brick_treasure_chest` Add-On (the classic
//! chest rules) tracks by brick id and prunes when a chest is removed. These
//! tests pin down both halves: the Add-On starts a new map fresh, and the
//! native path still shows the bug it replaces, honestly.
use bri_admin::{Action, Request};
use bri_package::packages::{PackageEntry, PackageSet, Side};
use bri_package_runtime::Catalog;
use bri_sim::player::{MoveInput, PlayerTuning};
use bri_sim::presentation::{Cue, CueKind};
use bri_sim::session::{ActionAim, Command, Notice, PackageArg, PackageCommand, Reply, Session};
use bri_sim::simulation::Simulation;
use bri_sim::testing;
use bri_world::{Brick, ContentRef, World, build::SavedBuild};
use glam::Vec3;
use rapier3d::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;

const CHEST: &str = testing::TREASURE_CHEST;
const CHEST_OPEN: &str = testing::TREASURE_CHEST_OPEN;
const C3: &str = "\u{E003}";
const C0: &str = "\u{E000}";
const C6: &str = "\u{E006}";

/// Where each chest stands: x, z and its quarter turns.
type Chests = &'static [(f32, f32, u8)];

fn palette() -> Vec<[f32; 4]> {
    vec![
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 0.5],
        [1.0; 4],
    ]
}

fn map_world(name: &str, chests: Chests) -> World {
    let mut world = World::new(name.into(), "chaos/treasure".into(), palette());
    for (i, (x, z, turns)) in chests.iter().enumerate() {
        // A 2x2 stud, 3 plate chest: its centre sits 0.3 above the floor.
        let mut brick = Brick::new(ContentRef::Resolved(CHEST.into()), [*x, 0.3, *z], 0);
        brick.quarter_turns = *turns;
        world.bricks.insert(i as u64 + 1, brick);
    }
    world.next_brick_id = chests.len() as u64 + 1;
    world
}

/// A floor, the made-up chest bricks, and optionally the Add-On under test
/// (its real files, compiled by the catalog like any host loads them).
fn session_with(chests: Chests, with_package: bool) -> Session {
    let colliders =
        vec![ColliderBuilder::cuboid(100.0, 0.5, 100.0).translation(Vector::new(0.0, -0.5, 0.0))];
    let mut session = Session::new(
        Simulation::new(
            map_world("Treasure", chests),
            testing::definitions(),
            colliders,
        )
        .unwrap(),
    );
    session
        .set_spawn_points(vec![Vec3::new(0.0, 0.05, 0.0)])
        .unwrap();
    if with_package {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        let set = PackageSet {
            schema_version: 1,
            packages: vec![PackageEntry {
                id: "brick_treasure_chest".into(),
                version: "1.0.0".into(),
                side: Side::Server,
                dir: "brick_treasure_chest".into(),
                role: None,
            }],
        };
        let catalog =
            Arc::new(Catalog::load(&root, &set, true).unwrap_or_else(|e| panic!("{e:#?}")));
        session.install_packages(catalog, None).unwrap();
    }
    session
}

/// A joined player and the sequence its next command or move takes.
#[derive(Clone, Copy)]
struct Player {
    owner: u64,
    seq: u64,
}

impl Player {
    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

fn join(session: &mut Session, name: &str, at: [f32; 3], admin: bool) -> Player {
    let owner = session.join(name.into(), Vec3::from(at), admin).unwrap();
    let mut player = Player { owner, seq: 0 };
    // Let the body settle on the floor before anything aims from it.
    for _ in 0..10 {
        let seq = player.next();
        session.movement(owner, seq, MoveInput::default()).unwrap();
        session.step().unwrap();
    }
    player
}

fn steps(session: &mut Session, players: &mut [Player], count: usize) {
    for _ in 0..count {
        for player in players.iter_mut() {
            let seq = player.next();
            session
                .movement(player.owner, seq, MoveInput::default())
                .unwrap();
        }
        session.step().unwrap();
    }
}

fn only(players: &mut Player) -> &mut [Player] {
    std::slice::from_mut(players)
}

/// A click at a point in the world, aimed exactly as the client would:
/// one ray from the eye, which stands `stand_eye` over the feet with the
/// eye's own lead ahead of the body.
fn click(session: &mut Session, player: &mut Player, target: [f32; 3]) -> Reply {
    let state = session
        .motion_states()
        .into_iter()
        .find(|(state, _)| state.owner == player.owner)
        .map(|(state, _)| state)
        .unwrap();
    let tuning = PlayerTuning::default();
    let eye = Vec3::from(state.feet)
        + Vec3::Y * tuning.stand_eye
        + Vec3::new(state.yaw.sin(), 0.0, -state.yaw.cos()) * tuning.eye_forward;
    let to = Vec3::from(target) - eye;
    let flat = Vec3::new(to.x, 0.0, to.z).length();
    let aim = ActionAim {
        yaw: to.x.atan2(-to.z),
        pitch: to.y.atan2(flat),
    };
    let seq = player.next();
    session
        .command_with_aim(player.owner, seq, Command::Activate, Some(aim))
        .unwrap()
}

/// This player's bottom prints, in order, with their seconds.
fn bottoms(session: &mut Session, owner: u64) -> Vec<(String, f32)> {
    session
        .take_private_notices()
        .into_iter()
        .filter_map(|(o, notice)| match notice {
            Notice::Bottom { text, seconds, .. } if o == owner => Some((text, seconds)),
            _ => None,
        })
        .collect()
}

/// This player's private chat lines, in order.
fn chats_to(session: &mut Session, owner: u64) -> Vec<String> {
    session
        .take_private_notices()
        .into_iter()
        .filter_map(|(o, notice)| match notice {
            Notice::Chat(text) if o == owner => Some(text),
            _ => None,
        })
        .collect()
}

/// Server chat lines (owner 0) newer than `after`.
fn system_lines(session: &Session, after: u64) -> Vec<String> {
    session
        .chat_after(after)
        .into_iter()
        .filter(|line| line.owner == 0)
        .map(|line| line.text)
        .collect()
}

/// Every brick's kind, by id.
fn kinds(session: &Session) -> std::collections::BTreeMap<u64, String> {
    session
        .simulation()
        .state()
        .bricks
        .iter()
        .map(|(id, brick)| {
            let kind = match &brick.definition {
                ContentRef::Resolved(kind) => kind.clone(),
                other => panic!("unresolved {other:?}"),
            };
            (*id, kind)
        })
        .collect()
}

fn treasure_status(session: &mut Session, player: &mut Player) {
    let seq = player.next();
    session
        .command(player.owner, seq, Command::TreasureStatus)
        .unwrap();
}

fn nextchest(
    session: &mut Session,
    player: &mut Player,
    arg: Option<&str>,
) -> anyhow::Result<Reply> {
    let args = arg
        .map(|a| vec![PackageArg::String(a.into())])
        .unwrap_or_default();
    let seq = player.next();
    session.command(
        player.owner,
        seq,
        Command::Package(PackageCommand {
            package: String::new(),
            command: "nextchest".into(),
            args,
        }),
    )
}

fn clear_all(session: &mut Session, admin: &mut Player) {
    let seq = admin.next();
    session
        .command(
            admin.owner,
            seq,
            Command::Admin(Request::new(Action::ClearAllBricks)),
        )
        .unwrap();
}

fn load_chests(session: &mut Session, admin: &mut Player, chests: Chests) {
    // The saved ids do not matter; the load hands out fresh ones.
    let world = map_world("Treasure2", chests);
    let seq = admin.next();
    let reply = session
        .command(
            admin.owner,
            seq,
            Command::LoadBuild {
                build: Box::new(SavedBuild::new(world)),
                ownership: false,
            },
        )
        .unwrap();
    assert!(matches!(reply, Reply::Loaded { .. }), "{reply:?}");
}

fn has_sound(cues: &[Cue], profile: &str) -> bool {
    cues.iter()
        .any(|cue| matches!(&cue.kind, CueKind::WeaponSound { profile: p } if p == profile))
}

fn has_effect(cues: &[Cue], definition: &str) -> bool {
    cues.iter().any(
        |cue| matches!(&cue.kind, CueKind::WeaponEffect { definition: d, .. } if d == definition),
    )
}

/// The reported bug, with the Add-On running: three chests found on one
/// map, the map cleared and a four-chest map loaded, and the count starts
/// from zero again.
#[test]
fn the_port_starts_a_new_map_fresh() {
    let mut session = session_with(&[(0.0, -3.0, 0), (3.0, -3.0, 0), (-3.0, -3.0, 0)], true);
    let mut admin = join(&mut session, "Finder", [0.0, 0.05, 0.0], true);
    steps(&mut session, only(&mut admin), 3);
    let chat_after = session.chat().last().map(|line| line.id).unwrap_or(0);

    // The first find survives the closed-to-open swap: the rules hear a
    // removed+planted pair for the same standing brick and must not prune.
    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    treasure_status(&mut session, &mut admin);
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![
            (format!("{C3}You have found 1 / 3 treasure chests!"), 2.0),
            (format!("{C3}You have found 1 of 3 treasure chests!"), 2.0),
        ],
        "the find counts, and the status is the Add-On's (native progress stayed empty)"
    );

    click(&mut session, &mut admin, [3.0, 0.3, -3.0]);
    let reply = click(&mut session, &mut admin, [-3.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![
            (format!("{C3}You have found 2 / 3 treasure chests!"), 2.0),
            (format!("{C3}You have found all 3 treasure chests!"), 2.0),
        ]
    );
    assert!(
        system_lines(&session, chat_after).contains(&format!(
            "{C3}Finder{C0} found all {C6}3{C0} treasure chests!"
        )),
        "the victory broadcast went out"
    );

    // The map goes and a new one comes: the count starts over.
    clear_all(&mut session, &mut admin);
    steps(&mut session, only(&mut admin), 3);
    load_chests(
        &mut session,
        &mut admin,
        &[
            (2.0, -3.0, 0),
            (3.0, -3.0, 0),
            (-2.0, -3.0, 0),
            (-3.0, -3.0, 0),
        ],
    );
    steps(&mut session, only(&mut admin), 10);

    treasure_status(&mut session, &mut admin);
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You have found 0 of 4 treasure chests!"), 2.0)],
        "the old map's finds are gone with the map"
    );

    let reply = click(&mut session, &mut admin, [2.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You have found 1 / 4 treasure chests!"), 2.0)]
    );
}

/// Without the Add-On the engine's own chest handling answers, and it keeps
/// the old map's finds: the bug the port replaces, kept honest here.
#[test]
fn the_native_path_still_reports_the_stale_count() {
    let mut session = session_with(&[(0.0, -3.0, 0), (3.0, -3.0, 0), (-3.0, -3.0, 0)], false);
    let mut admin = join(&mut session, "Finder", [0.0, 0.05, 0.0], true);
    steps(&mut session, only(&mut admin), 3);

    for x in [0.0, 3.0, -3.0] {
        let reply = click(&mut session, &mut admin, [x, 0.3, -3.0]);
        assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    }
    bottoms(&mut session, admin.owner);

    clear_all(&mut session, &mut admin);
    steps(&mut session, only(&mut admin), 3);
    load_chests(
        &mut session,
        &mut admin,
        &[
            (2.0, -3.0, 0),
            (3.0, -3.0, 0),
            (-2.0, -3.0, 0),
            (-3.0, -3.0, 0),
        ],
    );
    steps(&mut session, only(&mut admin), 10);

    treasure_status(&mut session, &mut admin);
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You have found 3 of 4 treasure chests!"), 2.0)],
        "native progress is keyed by position and never pruned: the stale count"
    );
}

/// Vanilla counted a chest by where it stood: a chest replanted on the same
/// spot counted as already opened. The port counts by brick id instead, so
/// the replanted chest is a new find.
#[test]
fn the_port_counts_a_replanted_chest_as_a_new_find() {
    let mut session = session_with(&[(0.0, -3.0, 0)], true);
    let mut admin = join(&mut session, "Finder", [0.0, 0.05, 0.0], true);
    steps(&mut session, only(&mut admin), 3);

    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You have found the treasure chest!"), 2.0)]
    );

    clear_all(&mut session, &mut admin);
    steps(&mut session, only(&mut admin), 3);
    load_chests(&mut session, &mut admin, &[(0.0, -3.0, 0)]);
    steps(&mut session, only(&mut admin), 10);

    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You have found the treasure chest!"), 2.0)],
        "a new brick at the old spot is a new chest"
    );
    assert!(
        kinds(&session).values().any(|k| k == CHEST_OPEN),
        "and it opened"
    );
}

/// The native path on the same spot: the position key survives the swap, so
/// the replanted chest reads as already opened.
#[test]
fn the_native_path_counts_a_replanted_position_as_already_opened() {
    let mut session = session_with(&[(0.0, -3.0, 0)], false);
    let mut admin = join(&mut session, "Finder", [0.0, 0.05, 0.0], true);
    steps(&mut session, only(&mut admin), 3);

    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    bottoms(&mut session, admin.owner);

    clear_all(&mut session, &mut admin);
    steps(&mut session, only(&mut admin), 3);
    load_chests(&mut session, &mut admin, &[(0.0, -3.0, 0)]);
    steps(&mut session, only(&mut admin), 10);

    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(
            format!("{C3}You already opened this treasure chest (1 / 1 found)"),
            2.0
        )],
        "the old position is still counted as found"
    );
    assert!(
        !kinds(&session).values().any(|k| k == CHEST_OPEN),
        "and the click did not open it"
    );
}

/// The chest's whole two seconds: the find opens it with the win star, a
/// click on the open chest is swallowed, the rules close it on their own
/// schedule with the plant sound, and clicking the closed chest again only
/// prints.
#[test]
fn an_opened_chest_closes_on_its_two_seconds() {
    let mut session = session_with(&[(0.0, -3.0, 0)], true);
    let mut admin = join(&mut session, "Finder", [0.0, 0.05, 0.0], true);
    steps(&mut session, only(&mut admin), 3);
    session.take_cues();

    treasure_status(&mut session, &mut admin);
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You haven't found the treasure chest yet"), 2.0)]
    );

    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        kinds(&session).get(&1).map(String::as_str),
        Some(CHEST_OPEN),
        "the find opened the chest"
    );
    assert!(
        has_effect(&session.take_cues(), "WinStarExplosion"),
        "the win star played at the finder"
    );
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You have found the treasure chest!"), 2.0)]
    );

    // A click on the open chest is swallowed whole: no print, no rows.
    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert!(bottoms(&mut session, admin.owner).is_empty(), "silent");

    treasure_status(&mut session, &mut admin);
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You already found the treasure chest"), 2.0)]
    );

    // Two seconds (240 ticks) up, the rules close it with the plant sound.
    steps(&mut session, only(&mut admin), 250);
    assert_eq!(
        kinds(&session).get(&1).map(String::as_str),
        Some(CHEST),
        "the chest closed again"
    );
    assert!(
        has_sound(&session.take_cues(), "v20/sound/brickplant"),
        "the close played the plant sound"
    );

    // The closed chest counts once: clicking it again only prints.
    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(
            format!("{C3}You already opened this treasure chest (1 / 1 found)"),
            2.0
        )]
    );
    assert_eq!(
        kinds(&session).get(&1).map(String::as_str),
        Some(CHEST),
        "and it stays closed"
    );
}

/// `/nextchest`: an administrator's tour. The gate holds, the cursor walks
/// the standing chests lowest id first and wraps, a number sets where it
/// starts (a negative or garbage one lands on the first), each stop moves
/// the admin to the chest, and a map without chests ends the tour politely.
#[test]
fn nextchest_tours_wraps_and_gates() {
    let mut session = session_with(&[(0.0, -4.0, 0), (3.0, -4.0, 0)], true);
    let mut admin = join(&mut session, "Guide", [0.0, 0.05, 0.0], true);
    let mut looky = join(&mut session, "Looky", [2.0, 0.05, 2.0], false);
    steps(&mut session, &mut [admin, looky], 3);

    let refused = nextchest(&mut session, &mut looky, None);
    assert!(refused.is_err(), "a player is not an administrator");
    assert!(
        format!("{:#}", refused.unwrap_err()).contains("administrators"),
        "and is told why"
    );

    let tour = |session: &mut Session, admin: &mut Player, arg: Option<&str>| {
        let reply = nextchest(session, admin, arg).unwrap();
        assert!(matches!(reply, Reply::Accepted), "{reply:?}");
        let texts = bottoms(session, admin.owner);
        steps(session, only(admin), 2);
        texts
    };
    assert_eq!(
        tour(&mut session, &mut admin, None),
        vec![("Chest 0 / 2".to_string(), 3.0)]
    );
    let feet = session
        .motion_states()
        .into_iter()
        .find(|(state, _)| state.owner == admin.owner)
        .map(|(state, _)| Vec3::from(state.feet))
        .unwrap();
    assert!(
        Vec3::new(feet.x, 0.0, feet.z).distance(Vec3::new(0.0, 0.0, -4.0)) < 3.0,
        "the tour moved the admin to the chest, not left at the spawn"
    );
    assert_eq!(
        tour(&mut session, &mut admin, None),
        vec![("Chest 1 / 2".to_string(), 3.0)]
    );
    // Past the last chest the cursor wraps; a number sets it, clamped and
    // parsed like the original's mFloor.
    assert_eq!(
        tour(&mut session, &mut admin, Some("5")),
        vec![("Chest 0 / 2".to_string(), 3.0)]
    );
    assert_eq!(
        tour(&mut session, &mut admin, Some("-2")),
        vec![("Chest 0 / 2".to_string(), 3.0)]
    );
    assert_eq!(
        tour(&mut session, &mut admin, Some("junk")),
        vec![("Chest 0 / 2".to_string(), 3.0)]
    );

    // A map without chests ends the tour.
    clear_all(&mut session, &mut admin);
    steps(&mut session, only(&mut admin), 3);
    let reply = nextchest(&mut session, &mut admin, None).unwrap();
    assert!(matches!(reply, Reply::Accepted), "{reply:?}");
    assert!(
        chats_to(&mut session, admin.owner)
            .contains(&"There aren't any treasure chests".to_string()),
        "the empty map says so"
    );
}

/// A removed chest leaves every connected player's count, not just the one
/// whose rules ran: both finders start the new map at zero.
#[test]
fn removal_prunes_every_players_count() {
    let mut session = session_with(&[(0.0, -3.0, 0), (3.0, -3.0, 0), (-3.0, -3.0, 0)], true);
    let mut admin = join(&mut session, "Finder", [0.0, 0.05, 0.0], true);
    let mut viewer = join(&mut session, "Viewer", [1.5, 0.05, 0.5], false);
    steps(&mut session, &mut [admin, viewer], 3);

    let reply = click(&mut session, &mut admin, [0.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    let reply = click(&mut session, &mut viewer, [3.0, 0.3, -3.0]);
    assert!(matches!(reply, Reply::Activated(Some(_))), "{reply:?}");
    bottoms(&mut session, admin.owner);
    treasure_status(&mut session, &mut viewer);
    assert_eq!(
        bottoms(&mut session, viewer.owner),
        vec![(format!("{C3}You have found 1 of 3 treasure chests!"), 2.0)]
    );

    clear_all(&mut session, &mut admin);
    steps(&mut session, &mut [admin, viewer], 3);
    load_chests(&mut session, &mut admin, &[(0.0, -3.0, 0)]);
    steps(&mut session, &mut [admin, viewer], 10);

    treasure_status(&mut session, &mut admin);
    assert_eq!(
        bottoms(&mut session, admin.owner),
        vec![(format!("{C3}You haven't found the treasure chest yet"), 2.0)],
        "the finder's own count went with the map"
    );
    treasure_status(&mut session, &mut viewer);
    assert_eq!(
        bottoms(&mut session, viewer.owner),
        vec![(format!("{C3}You haven't found the treasure chest yet"), 2.0)],
        "and so did the watcher's"
    );
}
