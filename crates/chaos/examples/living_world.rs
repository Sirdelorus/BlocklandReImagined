//! Bounded, content-free session benchmark. Run with full Blockhead brains,
//! real team assignments and simultaneous moving gates on two separate decks.
//! This isolates unarmed movement and perception. Use bot_gauntlet for gameplay.
//! cargo run -p bri-chaos --example living_world -- 64 100000 480
use anyhow::{Result, ensure};
use bri_chaos::fixture;
use bri_content::mover::{MoverDef, MoverKey};
use bri_sim::map::MapMover;
use bri_sim::session::{Command, MiniGameRequest, Session, TeamEdit, ToolCatalog};
use bri_sim::simulation::Simulation;
use bri_world::{Brick, ContentRef, VehicleSpawn, World, build::SavedBuild};
use glam::{Mat4, Vec3};
use rapier3d::prelude::ColliderBuilder;
use std::collections::BTreeSet;
use std::time::Instant;

#[path = "../tests/support/crew.rs"]
mod crew;

fn world() -> World {
    World::new("Two decks".into(), "bench/decks".into(), vec![[1.; 4]])
}

fn plate(at: [f32; 3], owner: u64) -> Brick {
    Brick::new(ContentRef::Resolved(fixture::PLATE.into()), at, owner)
}

fn setup(bots: usize, bricks: usize) -> Result<Session> {
    // Keep generation separate from loading the in-memory save. A solid
    // field below the decks exercises actual chunk construction and queries.
    let mut saved = world();
    let side = (bricks as f64).sqrt().ceil() as usize;
    for i in 0..bricks - bots {
        let x = (i % side) as f32 * 0.5 + 0.25;
        let z = (i / side) as f32 * 0.5 + 0.25;
        saved.bricks.insert(i as u64 + 1, plate([x, -1.1, z], 0));
    }
    saved.next_brick_id = saved.bricks.len() as u64 + 1;
    let mut geometry = Vec::new();
    let mut movers = Vec::new();
    for deck in [0., 8.] {
        geometry.push(
            ColliderBuilder::cuboid(70., 0.5, 40.).translation(Vec3::new(0., deck - 0.5, 0.)),
        );
        for lane in 0..8 {
            let i = geometry.len();
            let at = Vec3::new(0., deck + 5.5, lane as f32 * 5. - 17.5);
            geometry.push(ColliderBuilder::cuboid(0.25, 1.5, 2.45).translation(at));
            movers.push(MapMover {
                node: i as u32,
                placement: Mat4::from_translation(at),
                colliders: i..i + 1,
                def: MoverDef {
                    id: format!("gate-{}", movers.len()),
                    keys: vec![
                        MoverKey::default(),
                        MoverKey {
                            translation: [0., -4., 0.],
                            ..Default::default()
                        },
                    ],
                    glide: Default::default(),
                    encroach: Default::default(),
                    spin: None,
                    collide: true,
                    params: Default::default(),
                    sounds: None,
                    hidden: false,
                },
            });
        }
    }
    let defs = fixture::synthetic_definitions()?;
    let load = Instant::now();
    let sim = Simulation::new(saved, defs, geometry)?;
    let sim_ms = load.elapsed().as_secs_f64() * 1000.;
    let mut s = Session::new(sim);
    let session_ms = load.elapsed().as_secs_f64() * 1000.;
    s.set_map_movers(movers)?;
    s.set_server_settings(bri_admin::ServerSettings {
        max_bots: bots as u32,
        brick_limit: bricks as u32,
        ..Default::default()
    })?;
    s.set_vehicle_pack(
        fixture::synthetic_vehicles()?.0,
        bri_sim::bot_kind::BotPack::from_json(include_bytes!(
            "../../../packages/bot_blockhead/assets/bots.json"
        ))?
        .bots,
    )?;
    s.set_tool_catalog(ToolCatalog {
        vehicles: [fixture::BOT.into()].into(),
        vehicle_bricks: [fixture::PLATE.into()].into(),
        ..Default::default()
    })?;
    s.install_packages(crew::addon(), None)?;
    let spawn = Vec3::new(-60., 0.05, 30.);
    s.set_spawn_points(vec![spawn])?;
    let host = s.join("Host".into(), spawn, true)?;
    let mut pads = world();
    for n in 0..bots {
        let x = (21. + (n / 32) as f32 * 5.) * if n % 2 == 0 { -1. } else { 1. };
        let deck = ((n / 2) % 2) as f32 * 8.;
        let z = ((n / 4) % 8) as f32 * 5. - 17.5;
        let mut pad = plate([x + 0.25, deck + 0.1, z + 0.25], host);
        pad.vehicle = Some(Box::new(VehicleSpawn {
            vehicle: ContentRef::Resolved(fixture::BOT.into()),
            recolor: false,
            team: None,
        }));
        pads.bricks.insert(n as u64 + 1, pad);
    }
    pads.next_brick_id = bots as u64 + 1;
    s.command(
        host,
        1,
        Command::LoadBuild {
            build: Box::new(SavedBuild::new(pads)),
            ownership: false,
        },
    )?;
    for _ in 0..20 {
        s.step()?;
    }
    ensure!(
        s.simulation().state().bricks.len() == bricks,
        "incomplete build"
    );
    let players: Vec<_> = s
        .names()
        .keys()
        .copied()
        .filter(|id| s.is_bot(*id))
        .collect();
    ensure!(
        players.len() == bots,
        "only {} bots admitted",
        players.len()
    );
    s.command(
        host,
        2,
        Command::MiniGame(MiniGameRequest::Create {
            color: 0,
            settings: bri_minigames::Settings {
                loadout: Default::default(),
                ..Default::default()
            },
        }),
    )?;
    let game = s.minigame_views()[0].id;
    s.command(
        host,
        3,
        Command::MiniGame(MiniGameRequest::AddOnSettings {
            game,
            settings: vec![],
            quiet: true,
            reset: false,
            teams: Some(
                ["West", "East"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| TeamEdit {
                        id: None,
                        name: name.into(),
                        color: i as u8,
                        settings: vec![],
                    })
                    .collect(),
            ),
        }),
    )?;
    let views = s.minigame_views();
    for (i, &target) in players.iter().enumerate() {
        // Keep team assignments within the same command rate as a host.
        if i == 32 {
            for _ in 0..bri_world::TICKS_PER_SECOND {
                s.step()?;
            }
        }
        s.command(
            host,
            4 + i as u64,
            Command::MiniGame(MiniGameRequest::SetTeam {
                game,
                target,
                team: Some(views[0].teams[i % 2].id.0),
            }),
        )?;
    }
    for _ in 0..60 {
        s.step()?;
    }
    println!(
        "bots={bots} bricks={bricks} simulation_ms={sim_ms:.2} through_session_ms={session_ms:.2} setup_including_warmup_ms={:.2}",
        load.elapsed().as_secs_f64() * 1000.
    );
    Ok(s)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut arg = |default| args.next().map_or(Ok(default), |s| s.parse::<usize>());
    let (bots, bricks, ticks) = (arg(64)?, arg(100_000)?, arg(480)?);
    ensure!(
        args.next().is_none()
            && (4..=bri_admin::MOST_BOTS as usize).contains(&bots)
            && (bots..=bri_world::MAX_BRICKS).contains(&bricks)
            && (240..=7200).contains(&ticks),
        "usage: living_world [bots 4..64] [bricks bots..1000000] [ticks 240..7200]"
    );
    let mut s = setup(bots, bricks)?;
    let start = s.snapshot();
    let work = s.bot_work_counts();
    let nav = s.nav_work_counts();
    let cpu = s.bot_think_nanos();
    let mut times = Vec::with_capacity(ticks);
    let mut saw = BTreeSet::new();
    let mut read_allies = BTreeSet::new();
    let mut team_terms = BTreeSet::new();
    let mut reacquired = BTreeSet::new();
    let mut gates = BTreeSet::new();
    let mut reopened = BTreeSet::new();
    let mut remembered = BTreeSet::new();
    for tick in 0..ticks {
        if tick % 120 == 0 {
            for gate in s.mover_views() {
                s.mover_goto(&gate.id, u8::from(tick % 240 == 0), 0.5)?;
            }
        }
        let now = Instant::now();
        s.step()?;
        times.push(now.elapsed().as_secs_f64() * 1000.);
        if tick % 12 == 0 {
            for t in s.bot_thoughts() {
                if t.visible.is_some() {
                    saw.insert(t.bot);
                    if remembered.contains(&t.bot) {
                        reacquired.insert(t.bot);
                    }
                }
                if t.remembered.is_some() && t.visible.is_none() {
                    remembered.insert(t.bot);
                }
                if t.team.allies > 0 {
                    read_allies.insert(t.bot);
                    if !t.team.terms.is_empty() {
                        team_terms.insert(t.bot);
                    }
                }
            }
            for g in s.mover_views() {
                if g.key == Some(1) {
                    gates.insert(g.id);
                } else if g.key == Some(0) && gates.contains(&g.id) {
                    reopened.insert(g.id);
                }
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let p = |n: usize| times[(ticks * n).div_ceil(100) - 1];
    let (asks, derived, looks) = s.bot_work_counts();
    let (samples, arcs, edges, forgotten) = s.nav_work_counts();
    let end = s.snapshot();
    let present = end.players.iter().filter(|p| s.is_bot(p.owner)).count();
    let moved = end
        .players
        .iter()
        .filter(|b| {
            s.is_bot(b.owner)
                && start.players.iter().any(|a| {
                    a.owner == b.owner && Vec3::from(a.feet).distance(Vec3::from(b.feet)) > 1.
                })
        })
        .count();
    println!(
        "ticks={ticks} step_ms p50={:.3} p95={:.3} p99={:.3} max={:.3} bot_cpu_ms={:.2}",
        p(50),
        p(95),
        p(99),
        p(100),
        (s.bot_think_nanos() - cpu) as f64 / 1e6
    );
    println!(
        "asks={} derived={} looks={} samples={} arcs={} edges={} forgotten={}",
        asks - work.0,
        derived - work.1,
        looks - work.2,
        samples - nav.0,
        arcs - nav.1,
        edges - nav.2,
        forgotten - nav.3
    );
    println!(
        "present={present} moved={moved} saw={} remembered={} saw_again={} read_allies={} team_terms={} gates_closed={} reopened={}",
        saw.len(),
        remembered.len(),
        reacquired.len(),
        read_allies.len(),
        team_terms.len(),
        gates.len(),
        reopened.len()
    );
    ensure!(s.bot_step_failures().0 == 0, "{:?}", s.bot_step_failures());
    ensure!(s.take_event_diagnostics().is_empty(), "event errors");
    ensure!(
        present == bots
            && moved * 2 >= bots
            && saw.len() * 2 >= bots
            && !read_allies.is_empty()
            && !remembered.is_empty()
            && !reacquired.is_empty()
            && gates.len() == 16
            && reopened == gates,
        "incomplete workload, see outcomes above"
    );
    Ok(())
}
