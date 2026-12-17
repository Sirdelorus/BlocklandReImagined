//! Map movers (doors): a package starts one and the session eases it
//! along its keys with its collision, holds it when a body stands in its
//! way, and tells clients its state so their copies of the world agree.
use bri_content::mover::{Encroach, Glide, MoverDef, MoverKey, MoverState};
use bri_sim::{
    definitions::Definitions, map::MapMover, player::MoveInput, prediction::CollisionMirror,
    session::Session, simulation::Simulation,
};
use bri_world::World;
use glam::{Mat4, Vec3};
use rapier3d::prelude::*;
use std::collections::BTreeMap;

/// A wall slab 3 wide, 6 tall and 0.2 thick hinged at the origin, lying
/// along +X (a door shut across a doorway), swinging 90 degrees to lie
/// along +Z.
fn door_collider() -> ColliderBuilder {
    ColliderBuilder::compound(vec![(
        Pose::translation(1.5, 3.0, 0.0),
        SharedShape::cuboid(1.5, 3.0, 0.1),
    )])
    .position(Pose::IDENTITY)
}

fn door() -> MapMover {
    door_that(Encroach::Stop)
}

fn door_that(encroach: Encroach) -> MapMover {
    MapMover {
        node: 5,
        def: MoverDef {
            id: "door".into(),
            keys: vec![
                MoverKey::default(),
                MoverKey {
                    translation: [0.0; 3],
                    rotation: [0.0, -std::f32::consts::FRAC_PI_2, 0.0],
                },
            ],
            glide: Glide::Smooth,
            encroach,
            spin: None,
            collide: true,
            params: BTreeMap::from([("kind".to_string(), "door".to_string())]),
            sounds: None,
            hidden: false,
        },
        placement: Mat4::IDENTITY,
        colliders: 1..2,
    }
}

fn session() -> Session {
    session_of(door())
}

fn session_of(door: MapMover) -> Session {
    let mut s = Session::new(
        Simulation::new(
            World::new("Doors".into(), "test".into(), vec![[1.0; 4]; 2]),
            Definitions {
                entries: Default::default(),
            },
            vec![
                ColliderBuilder::cuboid(200.0, 0.5, 200.0).translation(Vector::new(0.0, -0.5, 0.0)),
                door_collider(),
            ],
        )
        .unwrap(),
    );
    s.set_spawn_points(vec![Vec3::new(1.5, 0.05, 4.0)]).unwrap();
    s.set_map_movers(vec![door]).unwrap();
    s
}

fn walk(s: &mut Session, owner: u64, sequence: &mut u64, forward: f32, ticks: usize) {
    for _ in 0..ticks {
        *sequence += 1;
        s.movement(
            owner,
            *sequence,
            MoveInput {
                forward,
                ..Default::default()
            },
        )
        .unwrap();
        s.step().unwrap();
    }
}

fn feet(s: &Session) -> Vec3 {
    Vec3::from(s.snapshot().players[0].feet)
}

#[test]
fn stopping_between_ticks_keeps_the_last_checked_pose() {
    let mut gate = door();
    gate.def.keys[1].translation[2] = 3.;
    gate.def.keys[1].rotation = [0.; 3];
    let mut s = session_of(gate);
    s.join("Stander".into(), Vec3::new(1.5, 0.05, 1.5), true)
        .unwrap();
    s.step().unwrap();
    assert!(s.mover_goto("door", 1, 2. / 120.).unwrap());
    s.step().unwrap();
    s.mover_stop("door").unwrap();
    s.step().unwrap();
    assert_eq!(s.mover_views()[0].position, [0.; 3]);
    assert_eq!(s.mover_at(Vec3::new(1., 1., 0.)), Some("door"));
    assert_eq!(s.mover_at(Vec3::new(1., 1., 1.5)), None);
}

#[test]
fn simultaneous_doors_publish_collision_together() {
    let mut second = door();
    second.node += 1;
    second.def.id = "other".into();
    second.placement = Mat4::from_translation(Vec3::X * 10.);
    second.colliders = 1..2;
    let mut first = door();
    first.colliders = 0..1;
    let mut s = Session::new(
        Simulation::new(
            World::new("Doors".into(), "test".into(), vec![[1.; 4]]),
            bri_sim::testing::definitions(),
            vec![door_collider(), door_collider()],
        )
        .unwrap(),
    );
    s.set_map_movers(vec![first, second]).unwrap();
    s.step().unwrap();
    for id in ["door", "other"] {
        assert!(s.mover_goto(id, 1, 0.).unwrap());
    }
    let before = s.simulation().collision_refreshes();
    for _ in 0..3 {
        s.step().unwrap();
    }
    assert_eq!(s.simulation().collision_refreshes() - before, 1);
    for (x, id) in [(0., "door"), (10., "other")] {
        assert_eq!(s.mover_at(Vec3::new(x, 1., 2.)), Some(id));
        assert_eq!(s.mover_at(Vec3::new(x + 2., 1., 0.)), None);
    }
}

#[test]
fn a_clear_destination_does_not_let_a_fast_mover_cross_a_body() {
    for (shift, turn) in [
        (3.0, 0.0),
        (0.0, -std::f32::consts::FRAC_PI_2),
        (0.0, -std::f32::consts::TAU),
    ] {
        for policy in [Encroach::Stop, Encroach::Return, Encroach::Ignore] {
            let mut mover = door_that(policy);
            mover.def.keys[1].translation[2] = shift;
            mover.def.keys[1].rotation[1] = turn;
            let mut s = session_of(mover);
            s.join("Stander".into(), Vec3::new(1.5, 0.05, 1.5), true)
                .unwrap();
            s.step().unwrap();
            assert!(s.mover_goto("door", 1, 0.0).unwrap());
            for _ in 0..4 {
                s.step().unwrap();
            }
            let v = &s.mover_views()[0];
            assert_eq!(
                v.key,
                Some(if policy == Encroach::Ignore { 1 } else { 0 }),
                "{policy:?}, shift={shift}, turn={turn}: {v:?}"
            );
            assert_eq!(v.blocked, policy == Encroach::Stop, "{v:?}");
            assert!(!v.moving);
        }
    }
}

#[test]
fn a_change_of_rotation_axis_does_not_block_the_entire_bounding_sphere() {
    // At mid-key the local point (2, 1, 0) is at about (1.2, 1.8, -0.56).
    // Both endpoint slabs are at z=0. The far sample is inside the hinge
    // sphere but on the side the upper part of the door never visits.
    let pi = std::f32::consts::PI;
    for (feet, blocked) in [
        (Vec3::new(1.2, 0.05, -0.8), true),
        (Vec3::new(0.0, 0.05, -5.5), false),
    ] {
        let mut mover = door();
        mover.def.keys[1].rotation = [pi, 0.0, 0.0];
        mover.def.keys.push(MoverKey {
            rotation: [0.0, pi, 0.0],
            ..Default::default()
        });
        let mut s = session_of(mover);
        s.step().unwrap();
        assert!(s.mover_goto("door", 1, 0.0).unwrap());
        for _ in 0..4 {
            s.step().unwrap();
        }
        assert_eq!(s.mover_views()[0].key, Some(1));
        s.join("Stander".into(), feet, true).unwrap();
        s.step().unwrap();
        assert!(s.mover_goto("door", 2, 0.0).unwrap());
        s.step().unwrap();
        s.step().unwrap();
        assert_eq!(s.mover_views()[0].blocked, blocked, "{feet:?}");
    }
}

#[test]
fn hidden_movers_travel_freely_and_visible_sweeps_respect_near_misses() {
    for (hidden, x, z) in [(true, 1.5, 1.5), (false, 2.95, 2.95)] {
        let mut s = session();
        s.join("Stander".into(), Vec3::new(x, 0.05, z), true)
            .unwrap();
        s.step().unwrap();
        if hidden {
            s.mover_show("door", false).unwrap();
        }
        assert!(
            s.mover_goto("door", 1, if hidden { 0.25 } else { 0.0 })
                .unwrap()
        );
        for _ in 0..40 {
            s.step().unwrap();
        }
        let v = &s.mover_views()[0];
        assert_eq!(v.key, Some(1), "{v:?}");
        assert!(!v.blocked);
    }
}

#[test]
fn a_shut_door_stops_a_player_and_an_open_one_lets_them_through() {
    let mut s = session();
    let owner = s
        .join("Walker".into(), Vec3::new(1.5, 0.05, 4.0), true)
        .unwrap();
    let mut sequence = 0;
    walk(&mut s, owner, &mut sequence, 1.0, 240);
    assert!(feet(&s).z > 0.4, "the shut door stops them: {:?}", feet(&s));
    walk(&mut s, owner, &mut sequence, -1.0, 120);
    // Open it; it is not yet open after half a second.
    assert!(s.mover_goto("door", 1, 1.5).unwrap());
    let views = s.mover_views();
    assert!(views[0].moving && views[0].key.is_none());
    for _ in 0..60 {
        s.step().unwrap();
    }
    let mid = s.mover_views();
    assert!(mid[0].moving && mid[0].progress > 0.3 && mid[0].progress < 0.7);
    for _ in 0..150 {
        s.step().unwrap();
    }
    let open = s.mover_views();
    assert_eq!(open[0].key, Some(1));
    assert!(!open[0].moving && !open[0].blocked);
    walk(&mut s, owner, &mut sequence, 1.0, 300);
    assert!(feet(&s).z < -1.0, "through the open door: {:?}", feet(&s));
}

#[test]
fn a_door_held_by_a_player_in_its_way_waits_and_the_script_can_reverse_it() {
    let mut s = session();
    // Standing where the door sweeps through.
    let owner = s
        .join("Stander".into(), Vec3::new(1.5, 0.05, 1.5), true)
        .unwrap();
    let _ = owner;
    assert!(s.mover_goto("door", 1, 1.0).unwrap());
    for _ in 0..200 {
        s.step().unwrap();
    }
    let v = &s.mover_views()[0];
    assert!(v.blocked && !v.moving, "{v:?}");
    assert!(v.progress < 0.6, "stopped part way: {}", v.progress);
    assert!(s.map_mover_states()[0].blocked);
    // Back the way it came; nothing is in the way of that.
    assert!(s.mover_goto("door", 0, 1.0).unwrap());
    for _ in 0..200 {
        s.step().unwrap();
    }
    let v = &s.mover_views()[0];
    assert_eq!(v.key, Some(0), "{v:?}");
    assert!(!v.blocked);
}

#[test]
fn a_player_touching_a_door_is_near_it_and_one_across_the_room_is_not() {
    let mut s = session();
    let near = s
        .join("Near".into(), Vec3::new(1.5, 0.05, 0.8), true)
        .unwrap();
    let far = s
        .join("Far".into(), Vec3::new(30.0, 0.05, 30.0), true)
        .unwrap();
    s.step().unwrap();
    assert_eq!(s.movers_near_player(near, 0.5), vec!["door".to_string()]);
    assert!(s.movers_near_player(far, 0.5).is_empty());
    assert!(s.mover_goto("door", 7, 1.0).is_err());
    assert!(s.mover_goto("nothing", 0, 1.0).is_err());
}

#[test]
fn a_clients_copy_of_the_world_puts_the_door_where_the_hosts_states_do() {
    let mut s = session();
    assert!(s.mover_goto("door", 1, 1.0).unwrap());
    for _ in 0..130 {
        s.step().unwrap();
    }
    let states = s.map_mover_states();
    assert_eq!(states.len(), 1);
    let tick = s.snapshot().world.tick;
    let mut mirror = CollisionMirror::new(
        Definitions {
            entries: Default::default(),
        },
        vec![
            ColliderBuilder::cuboid(200.0, 0.5, 200.0).translation(Vector::new(0.0, -0.5, 0.0)),
            door_collider(),
        ],
        Vec::new(),
    );
    mirror.set_movers(&[door()]);
    // Shut, a ray along the doorway hits the slab; open, it does not.
    let ray = Ray::new(Vector::new(1.5, 1.0, 4.0), Vector::new(0.0, 0.0, -1.0));
    let hit = |mirror: &CollisionMirror| {
        mirror
            .physics()
            .query_pipeline_with_filter(QueryFilter::default())
            .cast_ray(&ray, 10.0, true)
            .is_some_and(|(_, toi)| toi < 8.0 && toi > 0.0 && (4.0 - toi).abs() < 0.2)
    };
    assert!(hit(&mirror), "a shut door is in the way");
    assert!(mirror.set_map_movers(&states, tick));
    assert!(!hit(&mirror), "the open door is out of the way");
    assert!(!mirror.set_map_movers(&states, tick), "no change, no move");
    assert_eq!(
        states[0],
        MoverState {
            moving: false,
            ..states[0]
        }
    );
}

#[test]
fn a_point_on_a_movers_collision_names_the_mover_and_one_off_it_does_not() {
    let mut s = session();
    // The shut door's face (it is 0.2 thick across z, lying along +X).
    assert_eq!(s.mover_at(Vec3::new(1.5, 1.0, 0.1)), Some("door"));
    assert_eq!(s.mover_at(Vec3::new(1.5, 1.0, 2.0)), None);
    // Swung open it lies along +Z, and the old place is bare.
    s.mover_goto("door", 1, 0.1).unwrap();
    for _ in 0..30 {
        s.step().unwrap();
    }
    assert_eq!(s.mover_at(Vec3::new(1.5, 1.0, 0.1)), None);
    assert_eq!(s.mover_at(Vec3::new(0.1, 1.0, 1.5)), Some("door"));
}

#[test]
fn a_blocked_door_publishes_its_last_nonpenetrating_pose() {
    let mut s = session();
    s.join("Stander".into(), Vec3::new(1.5, 0.05, 1.5), true)
        .unwrap();
    s.step().unwrap();
    assert!(s.mover_goto("door", 1, 1.0).unwrap());
    for _ in 0..120 {
        s.step().unwrap();
        let state = s.map_mover_states()[0];
        if !state.blocked {
            continue;
        }
        let tick = s.snapshot().world.tick;
        let transform = door().transform(&state, tick);
        let (_, rotation, translation) = transform.to_scale_rotation_translation();
        let pose = Pose::from_parts(
            Vector::from_array(translation.to_array()),
            Rotation::from_array(rotation.to_array()),
        );
        assert!(
            !s.simulation().map_collider_meets_player(1, &pose),
            "a stopped door must publish its accepted pose, not the rejected penetrating step: {state:?}"
        );
        // The same published state drives a client collision mirror. Its
        // surface must coincide with the host, including the blocked frame.
        let mut mirror = CollisionMirror::new(
            Definitions {
                entries: Default::default(),
            },
            vec![door_collider()],
            Vec::new(),
        );
        let mut mirrored_door = door();
        mirrored_door.colliders = 0..1;
        mirror.set_movers(&[mirrored_door]);
        mirror.set_map_movers(&[state], tick);
        for local in [Vec3::new(0.5, 1.0, 0.1), Vec3::new(2.5, 4.0, -0.1)] {
            let point = transform.transform_point3(local);
            assert!(
                s.simulation().map_collider_gap(1, point).unwrap() < 0.0001,
                "published surface differs from authoritative collision"
            );
            let collider = mirror.physics().colliders.iter().next().unwrap().1;
            assert!(
                collider.shape().distance_to_point(
                    collider.position(),
                    Vector::from_array(point.to_array()),
                    true
                ) < 0.0001,
                "observer collision differs from published surface"
            );
        }
        let before = feet(&s);
        for _ in 0..30 {
            s.step().unwrap();
        }
        assert!(
            feet(&s).distance(before) < 0.02,
            "stopped door pushed idle player: {before:?} -> {:?}",
            feet(&s)
        );
        return;
    }
    panic!("door did not meet the player");
}

#[test]
fn a_door_that_returns_when_it_meets_a_player_goes_back_to_the_key_it_left() {
    let mut s = session_of(door_that(Encroach::Return));
    s.join("Stander".into(), Vec3::new(1.5, 0.05, 1.5), true)
        .unwrap();
    assert!(s.mover_goto("door", 1, 1.0).unwrap());
    for _ in 0..300 {
        s.step().unwrap();
    }
    let v = &s.mover_views()[0];
    assert_eq!(v.key, Some(0), "it went back and rests shut: {v:?}");
    assert!(!v.moving);
}

#[test]
fn a_hidden_mover_is_not_solid_until_a_rule_shows_it() {
    let mut hidden = door();
    hidden.def.hidden = true;
    let mut s = session_of(hidden);
    assert!(s.map_mover_states()[0].hidden);
    let owner = s
        .join("Walker".into(), Vec3::new(1.5, 0.05, 4.0), true)
        .unwrap();
    let mut sequence = 0;
    walk(&mut s, owner, &mut sequence, 1.0, 240);
    assert!(feet(&s).z < -1.0, "through the hidden door: {:?}", feet(&s));
    walk(&mut s, owner, &mut sequence, -1.0, 600);
    assert!(feet(&s).z > 1.0, "back on the near side: {:?}", feet(&s));
    s.mover_show("door", true).unwrap();
    assert!(!s.map_mover_states()[0].hidden);
    walk(&mut s, owner, &mut sequence, 1.0, 240);
    assert!(
        feet(&s).z > 0.4,
        "the shown door stops them: {:?}",
        feet(&s)
    );
}
