//! Offscreen check of vehicle lamp binding, light emission and lens glow, as
//! the client runs it: loads the base pack plus every Add-On's `vehicles.json`
//! exactly like the app does (`VehicleAssets::load_with`), then for each
//! definition carrying lamps feeds [`bri_client::vehicles::ClientVehicles`] a
//! synthetic pose and ramps its lamps to steady state with the driver switch on
//! (and, with `--brake`, the brake held too). It prints the resulting point
//! lights, the model's lamp lens material flags as bound at load time, and the
//! vehicle's lens glow levels while lit and after the switch is turned off. A
//! missing lamp node warns at load time on stderr.
//!
//! Usage: lamp_probe <content-root> [--brake] [definition-substring]

use anyhow::{Context, Result};
use bri_client::content::ClientContent;
use bri_sim::session::{VehicleInfo, VehiclePose};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        !args.is_empty(),
        "Usage: lamp_probe <content-root> [--brake] [definition-substring]"
    );
    let root = PathBuf::from(&args[0]);
    let brake = args.iter().any(|a| a == "--brake");
    // args: [content-root, (--brake)?, (definition-substring)?]
    let want = args
        .iter()
        .filter(|a| a.as_str() != "--brake")
        .nth(1)
        .map_or("", |a| a.as_str());

    // Load failures and missing lamp nodes warn here, on stderr.
    let content = ClientContent::load(&root)
        .with_context(|| format!("loading client content from {root:?}"))?;
    let mut assets = bri_client::vehicles::VehicleAssets::load_with(
        &content.paths.root,
        content.paths.vehicles.as_deref(),
        &content.paths.vehicle_extras,
    )
    .context("loading vehicle assets")?;

    println!(
        "loaded {} definitions, {} assets",
        assets.pack().definitions.len(),
        assets.pack().assets.len()
    );
    let defs: Vec<(String, usize)> = assets
        .pack()
        .definitions
        .iter()
        .filter(|d| !d.lights.is_empty())
        .map(|d| (d.id.clone(), d.lights.len()))
        .collect();
    let mut checked = 0usize;
    for (index, (definition, declared)) in defs.iter().enumerate() {
        if !want.is_empty() && !definition.contains(want) {
            continue;
        }
        checked += 1;
        let id = (index + 1) as u64;
        let model = assets.definition(definition).unwrap().model.clone();
        println!(
            "{}: {} lamps declared, model {}",
            definition, declared, model
        );
        for (name, head, tail) in assets.model_lens_flags(&model) {
            if head || tail {
                let flags = format!("headlamp={head} taillamp={tail}");
                println!("    lens material {name}: {flags}");
            }
        }
        let mut vehicles = bri_client::vehicles::ClientVehicles::default();
        let info = |lights: bool| VehicleInfo {
            id,
            definition: definition.clone(),
            color: None,
            occupants: vec![Some(0)],
            destroyed: false,
            turret_broken: false,
            scale: 1.0,
            lights,
            powered_off: false,
            stereo: None,
        };
        let pose = VehiclePose {
            id,
            tick: 100,
            position: [0.0, 5.0, 0.0],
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
            driver_braking: brake,
            angular_velocity: [0.0; 3],
            mouse_steering: [0.0; 2],
            driver_input: 0,
            passage_frame: Default::default(),
            driver_steering: (false, false),
            steering_quiet: 0,
            actor: None,
        };

        // Ramp toward the steady state with the switch on (the longest ramp
        // down is 0.3 s).
        let infos = BTreeMap::from([(id, info(true))]);
        let poses = BTreeMap::from([(id, pose.clone())]);
        vehicles.update(
            &infos,
            &poses,
            None,
            None,
            &bri_content::passage::Passages {
                list: vec![],
                closed: vec![],
            },
        );
        let mut lights = Vec::new();
        for _ in 0..12 {
            thread::sleep(Duration::from_millis(50));
            lights = assets.lamp_lights(&vehicles, &infos);
        }
        println!(
            "    lit{}: {} point lights, lens glow [head {:.2}, tail {:.2}]",
            if brake { " (brake held)" } else { "" },
            lights.len(),
            assets.lens_level(id)[0],
            assets.lens_level(id)[1]
        );
        for light in &lights {
            let [x, y, z, radius] = light.position_radius;
            let [r, g, b, w] = light.color;
            println!(
                "    pos=({x:.2},{y:.2},{z:.2}) r={radius:.1} color=({r:.2},{g:.2},{b:.2},w={w}) cone={:?}",
                light.cone
            );
        }

        // Now the switch off, ramped dark again.
        let infos = BTreeMap::from([(id, info(false))]);
        for _ in 0..12 {
            thread::sleep(Duration::from_millis(50));
            lights = assets.lamp_lights(&vehicles, &infos);
        }
        println!(
            "    unlit: {} point lights, lens glow [head {:.2}, tail {:.2}]",
            lights.len(),
            assets.lens_level(id)[0],
            assets.lens_level(id)[1]
        );
        let _ = Instant::now();
    }
    if checked == 0 {
        println!("no definitions with lamps matched");
    }
    Ok(())
}
