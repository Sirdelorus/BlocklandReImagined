use bri_content::{
    brick::Brick as Mesh,
    collision::{CollisionBody, Part},
};
use bri_sim::player::PlayerTuning;
use bri_sim::{
    definitions::{Definition, Definitions},
    item_spawners::{ContactIndex, ItemSpawners, facing, placement},
    session::{Command, Session},
    simulation::Simulation,
};
use bri_weapons::{CORE_TOOLS, ItemBounds};
use bri_world::{Brick, ContentRef, World};
use glam::Vec3;
use rapier3d::prelude::*;
use std::collections::BTreeMap;
fn mesh() -> Mesh {
    Mesh {
        schema_version: 1,
        id: "plate".into(),
        footprint_studs: [2, 2],
        height_plates: 1,
        attachment_rows: vec!["bb".into(), "bb".into()],
        collision_boxes: vec![],
        needs_external_collision: false,
        coverage: None,
        quads: vec![],
    }
}
fn definitions() -> Definitions {
    let mesh = mesh();
    let collision = CollisionBody {
        id: "plate".into(),
        parts: vec![Part::Box {
            center: [0.; 3],
            size: [1., 0.2, 1.],
        }],
    };
    let shape = bri_physics::content::collider(&collision)
        .unwrap()
        .build()
        .shared_shape()
        .clone();
    Definitions {
        entries: BTreeMap::from([(
            "plate".into(),
            Definition {
                mesh,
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
        )]),
    }
}
fn bounds() -> BTreeMap<String, ItemBounds> {
    CORE_TOOLS
        .into_iter()
        .map(|id| {
            (
                id.into(),
                ItemBounds {
                    min: [-0.1; 3],
                    max: [0.1; 3],
                },
            )
        })
        .collect()
}
fn brick() -> Brick {
    let mut b = Brick::new(ContentRef::Resolved("plate".into()), [0., 0.1, 0.], 77);
    b.item_spawn.item = Some(ContentRef::Resolved(CORE_TOOLS[3].into()));
    b.item_spawn.respawn_ms = 1000;
    b
}
fn session() -> Session {
    let mut world = World::new("Items".into(), "test".into(), vec![[1.; 4]]);
    world.bricks.insert(1, brick());
    world.next_brick_id = 2;
    let simulation = Simulation::new(
        world,
        definitions(),
        vec![ColliderBuilder::cuboid(100., 0.5, 100.).translation(Vector::new(0., -0.5, 0.))],
    )
    .unwrap();
    let mut s = Session::new(simulation);
    s.set_item_bounds(bounds()).unwrap();
    s
}
#[test]
fn static_pickup_is_contact_driven_not_builder_trust_and_duplicates_do_not_restart_timer() {
    let mut s = session();
    let far = s
        .join("Far".into(), Vec3::new(5., 0.35, 0.), false)
        .unwrap();
    let player = s
        .join("Visitor".into(), Vec3::new(0., 0.35, 0.), false)
        .unwrap();
    assert_ne!(player, 77);
    s.step().unwrap();
    assert_eq!(
        s.tool_inventories()[&player].slots[3].as_deref(),
        Some(CORE_TOOLS[3])
    );
    assert!(s.tool_inventories()[&far].slots[3].is_none());
    let timer = s.weapon_view().static_items[0].available_at;
    assert_eq!(timer, 121);
    // v20 has no duplicate check: the respawned wand fills the last slot.
    for _ in 0..125 {
        s.step().unwrap();
    }
    assert_eq!(
        s.tool_inventories()[&player].slots[4].as_deref(),
        Some(CORE_TOOLS[3])
    );
    let timer = s.weapon_view().static_items[0].available_at;
    assert!(timer > 121);
    // A full inventory leaves the next respawn in place.
    for _ in 0..125 {
        s.step().unwrap();
    }
    assert_eq!(s.weapon_view().static_items[0].available_at, timer);
    assert!(s.set_item_bounds(bounds()).is_err());
    // After the original owner leaves, another overlapping player can consume
    // the respawned item.
    s.disconnect(player).unwrap();
    let next = s
        .join("Next".into(), Vec3::new(0., 0.35, 0.), false)
        .unwrap();
    s.step().unwrap();
    assert_eq!(
        s.tool_inventories()[&next].slots[3].as_deref(),
        Some(CORE_TOOLS[3])
    );
    assert!(s.weapon_view().static_items[0].available_at > timer);
}
#[test]
fn drop_uses_current_host_pose_and_another_player_can_collect_immediately() {
    let mut s = session();
    let a = s
        .join("Thrower".into(), Vec3::new(8., 1., 8.), false)
        .unwrap();
    s.command(a, 1, Command::EquipTool { slot: Some(0) })
        .unwrap();
    s.command(a, 2, Command::DropTool { slot: 0 }).unwrap();
    let drop = s.weapon_view().drops[0].clone();
    assert_eq!(drop.position, Vec3::new(8., 2.5, 7.));
    assert_eq!(drop.velocity, Vec3::NEG_Z * 20.);
    assert_eq!((drop.pickup_after, drop.expires), (58, 1200));
    assert!(s.tool_inventories()[&a].slots[0].is_none());
    assert_eq!(s.tool_inventories()[&a].selected, None);
    // Recipient starts with no Hammer; dropping it from afar frees the slot.
    let b = s
        .join("Recipient".into(), Vec3::new(8., 2.4, 6.3), false)
        .unwrap();
    s.command(b, 1, Command::DropTool { slot: 0 }).unwrap();
    s.step().unwrap();
    assert_eq!(
        s.tool_inventories()[&b].slots[0].as_deref(),
        Some(CORE_TOOLS[0])
    );
    assert!(s.weapon_view().drops.iter().all(|d| d.id != drop.id));
    assert!(s.command(a, 2, Command::DropTool { slot: 1 }).is_err());
    assert!(s.command(a, 3, Command::DropTool { slot: 5 }).is_err());
}
#[test]
fn placement_preserves_asymmetric_pivot_world_axes_and_reconciliation_clock() {
    let shape = ItemBounds {
        min: [-0.1, -0.2, -0.8],
        max: [0.3, 0.6, 0.2],
    };
    let mut b = brick();
    b.position = [10., 2., -3.];
    let mut mesh = mesh();
    mesh.footprint_studs = [4, 2];
    b.quarter_turns = 1;
    for direction in 2..=5 {
        b.item_spawn.direction = direction;
        for (selector, axis) in [
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
            Vec3::X,
            Vec3::Z,
            Vec3::NEG_X,
        ]
        .into_iter()
        .enumerate()
        {
            b.item_spawn.position = selector as u8;
            let pos = placement(&b, &mesh, shape).unwrap();
            let world = shape.transformed(pos, facing(direction));
            let center = (Vec3::from(world.min) + Vec3::from(world.max)) * 0.5;
            let half = (Vec3::from(world.max) - Vec3::from(world.min)) * 0.5;
            let expected = Vec3::from(b.position) + axis * (Vec3::new(0.5, 0.1, 1.) + half);
            assert!((center - expected).length() < 0.00001);
        }
    }
    let mut s = ItemSpawners::new(bounds());
    let mut b = brick();
    s.reconcile(1, Some(&b), &definitions(), 7).unwrap();
    s.picked_up(1, 7, Some(127)).unwrap();
    b.item_spawn.respawn_ms = 3000;
    b.item_spawn.direction = 3;
    s.reconcile(1, Some(&b), &definitions(), 10).unwrap();
    assert_eq!(s.items[&1].available_at, 127);
    // Setting the item again (`fxDTSBrick::setItem`) replaces the faded Item;
    // it never postpones an available one.
    s.restock(1, 10);
    assert_eq!(s.items[&1].available_at, 10);
    s.restock(1, 11);
    assert_eq!(s.items[&1].available_at, 10);
    s.reconcile(1, None, &definitions(), 11).unwrap();
    assert!(s.items.is_empty());
    assert!(
        s.contacts(ItemBounds {
            min: [-2.; 3],
            max: [2.; 3]
        })
        .is_empty()
    );
}
#[test]
fn broadphase_includes_boundary_contacts_negative_cells_and_large_shapes() {
    let mut index = ContactIndex::default();
    index.insert(
        1,
        ItemBounds {
            min: [-8.; 3],
            max: [0.; 3],
        },
    );
    index.insert(
        2,
        ItemBounds {
            min: [-1000.; 3],
            max: [1000.; 3],
        },
    );
    assert_eq!(
        index.query(ItemBounds {
            min: [0.; 3],
            max: [0.1; 3]
        }),
        [1, 2].into()
    );
    index.insert(
        1,
        ItemBounds {
            min: [20.; 3],
            max: [21.; 3],
        },
    );
    assert_eq!(
        index.query(ItemBounds {
            min: [-0.1; 3],
            max: [0.; 3]
        }),
        [2].into()
    );
    index.remove(2);
    assert!(
        index
            .query(ItemBounds {
                min: [-1.; 3],
                max: [1.; 3]
            })
            .is_empty()
    );
}

#[test]
fn destroyed_startup_sources_keep_author_intent_and_invisible_sources_still_work() {
    let mut s = ItemSpawners::new(bounds());
    let mut b = brick();
    b.damage_hidden = true;
    b.visible = false;
    b.raycast = false;
    b.colliding = false;
    let contact = ItemBounds {
        min: [-2.0; 3],
        max: [2.0; 3],
    };
    s.reconcile(1, Some(&b), &definitions(), 42).unwrap();
    assert_eq!(
        s.present().count(),
        0,
        "a hidden saved source starts suspended"
    );
    assert!(s.contacts(contact).is_empty());
    assert!(!s.available(1, 1000));
    assert!(s.picked_up(1, 1000, Some(1120)).is_err());
    // Explicit author operations still affect the retained clock, but do not
    // grant pickup or presentation while the source is destroyed.
    s.hide(1);
    s.reconcile(1, Some(&b), &definitions(), 80).unwrap();
    assert_eq!(s.items[&1].available_at, bri_sim::item_spawners::NEVER);
    s.restock(1, 100);
    assert_eq!(s.items[&1].available_at, 100);
    assert_eq!(s.present().count(), 0);
    b.damage_hidden = false;
    // All presentation/collision flags remain off intentionally. This is an
    // authored invisible source, and destruction must not be inferred from it.
    s.reconcile(1, Some(&b), &definitions(), 110).unwrap();
    assert_eq!(s.present().count(), 1);
    assert!(s.available(1, 110));
    assert!(s.contacts(contact).contains(&1));
    b.damage_hidden = true;
    s.reconcile(1, Some(&b), &definitions(), 120).unwrap();
    s.reconcile(1, None, &definitions(), 121).unwrap();
    assert!(s.items.is_empty());
    assert_eq!(s.present().count(), 0);
    // A removed source must not leave stale suspension behind on restoration.
    b.damage_hidden = false;
    s.reconcile(1, Some(&b), &definitions(), 130).unwrap();
    assert_eq!(s.present().count(), 1);
    assert!(s.available(1, 130));
}

#[test]
fn item_catalog_and_capacity_are_preflighted_before_world_mutation() {
    let spawners = ItemSpawners::new(bounds());
    let mut world = World::new("Capacity".into(), "test".into(), vec![[1.; 4]]);
    for id in 1..=bri_sim::item_spawners::MAX_STATIC_ITEMS as u64 {
        world.bricks.insert(id, brick());
    }
    let properties = bri_world::authority::WrenchProperties {
        name: None,
        light: None,
        emitter: None,
        emitter_direction: 0,
        item_spawn: brick().item_spawn,
        raycast: true,
        colliding: true,
        visible: true,
        ..Default::default()
    };
    let edit = bri_world::authority::Edit::Properties(properties.clone());
    assert!(spawners.validate_edit(&world, 1, &edit).is_ok());
    assert!(spawners.validate_edit(&world, 5000, &edit).is_err());
    assert!(spawners.validate_append(&world, [&brick()]).is_err());
    let mut unknown = properties;
    unknown.item_spawn.item = Some(ContentRef::Resolved("v20.weapon.missing".into()));
    assert!(
        spawners
            .validate_edit(&world, 1, &bri_world::authority::Edit::Properties(unknown))
            .is_err()
    );
    let mut empty = brick();
    empty.item_spawn.item = None;
    assert!(spawners.validate_append(&world, [&empty]).is_ok());
    assert_eq!(world.bricks.len(), bri_sim::item_spawners::MAX_STATIC_ITEMS);
}
#[test]
fn dropped_item_rests_on_the_bottom_of_its_box() {
    let mut tall = bounds();
    // v20 hammerItem's authored box: origin mid-handle, 0.73 above its foot.
    tall.insert(
        CORE_TOOLS[0].into(),
        ItemBounds {
            min: [-0.18, -0.73, -0.32],
            max: [0.18, 0.73, 0.32],
        },
    );
    let mut s = session();
    s.set_item_bounds(tall).unwrap();
    let a = s
        .join("Thrower".into(), Vec3::new(8., 1., 8.), false)
        .unwrap();
    s.command(a, 2, Command::DropTool { slot: 0 }).unwrap();
    for _ in 0..600 {
        s.step().unwrap();
    }
    let drop = s.weapon_view().drops[0].clone();
    assert_eq!(drop.velocity, Vec3::ZERO);
    assert!(
        (drop.position.y - 0.73).abs() < 0.01,
        "hammer origin rests {} above the floor",
        drop.position.y
    );
}
#[test]
fn dropping_and_picking_up_a_tool_play_the_item_sound() {
    use bri_sim::session::Notice;
    let mut s = session();
    let a = s
        .join("Thrower".into(), Vec3::new(8., 1., 8.), false)
        .unwrap();
    let b = s
        .join("Recipient".into(), Vec3::new(8., 2.4, 6.3), false)
        .unwrap();
    s.command(b, 1, Command::DropTool { slot: 0 }).unwrap();
    s.take_private_notices();
    s.command(a, 1, Command::DropTool { slot: 0 }).unwrap();
    s.step().unwrap();
    let sounds: Vec<_> = s
        .take_private_notices()
        .into_iter()
        .filter(|(_, n)| matches!(n, Notice::Sound(p) if p == "ItemPickup"))
        .map(|(o, _)| o)
        .collect();
    assert_eq!(sounds, [a, b]);
}

#[test]
fn pickups_need_the_player_box_itself_to_touch_the_item() {
    // PlayerData::preload: pickupRadius (0.625) below the box's larger XY
    // side (1.25) is raised to it, so pickupDelta = (S32)(radius - side) = 0
    // and the item box must overlap the player's own box, unexpanded
    // (TGE lineage player.cc; 0.625 is below the side at any player scale).
    let half = PlayerTuning::default().width * 0.5;
    assert!(0.625 <= 2.0 * half, "pickupRadius never widens the box");
    for (gap, picked) in [(-0.02, true), (0.05, false)] {
        let mut s = session();
        let at = Vec3::from(s.weapon_view().static_items[0].position);
        // Item bounds reach 0.1 from its origin.
        let x = at.x + half + 0.1 + gap;
        let player = s
            .join("Reacher".into(), Vec3::new(x, 0.35, at.z), false)
            .unwrap();
        s.step().unwrap();
        assert_eq!(
            s.tool_inventories()[&player].slots[3].is_some(),
            picked,
            "gap {gap}"
        );
    }
}

/// Close Quarters stocks HE Grenades, which a fresh install's default Add-On
/// choices leave off. The save loads without them instead of refusing.
#[test]
fn a_saved_item_whose_add_on_is_off_is_left_out_and_the_world_still_loads() {
    let missing = "addon.weapon_hegrenade.item";
    let mut off = brick();
    off.item_spawn.item = Some(ContentRef::Resolved(missing.into()));
    let mut world = World::new("Items".into(), "test".into(), vec![[1.; 4]]);
    world.bricks.insert(1, brick());
    world.bricks.insert(2, {
        let mut b = off.clone();
        b.position = [4., 0.1, 0.];
        b
    });
    world.next_brick_id = 3;
    let simulation = Simulation::new(world.clone(), definitions(), vec![]).unwrap();
    let mut s = Session::new(simulation);
    s.set_item_bounds(bounds()).unwrap();
    s.step().unwrap();
    let items = s.weapon_view().static_items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].brick, 1);

    let spawners = ItemSpawners::new(bounds());
    assert!(spawners.validate_append(&world, [&off]).is_ok());
    // A wrench Send that leaves the brick's item alone passes; choosing an
    // item this server doesn't have does not.
    let properties = bri_world::authority::WrenchProperties {
        item_spawn: off.item_spawn.clone(),
        raycast: true,
        colliding: true,
        visible: true,
        ..Default::default()
    };
    let edit = bri_world::authority::Edit::Properties(properties);
    assert!(spawners.validate_edit(&world, 2, &edit).is_ok());
    assert!(spawners.validate_edit(&world, 1, &edit).is_err());
}
