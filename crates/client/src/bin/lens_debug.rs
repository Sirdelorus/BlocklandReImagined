//! Offscreen discrimination of where a vehicle's lamp lens ramp fails, run
//! exactly as the client runs it (base pack plus every Add-On's vehicles.json):
//! Phase A renders one lamped vehicle with its lamps off and on; Phase B
//! forces every material to carry the headlamp-lens flag, re-uploads, and
//! renders both states again. Instance-buffer readbacks show the glow levels
//! the GPU actually has per phase; material parameter readbacks show the flag
//! bits as packed for the vehicle's lens materials (`white`/`red`). A working
//! chain shows changed pixels in Phase A; if only Phase B changes, the flags
//! are lost between load and the GPU parameters; if neither does, the instance
//! attribute or the shader block is broken.
//!
//! Usage: lens_debug <content-root> [definition-substring]

use anyhow::{Context, Result};
use bri_client::content::ClientContent;
use bri_client::vehicles::{ClientVehicles, VehicleAssets};
use bri_render::scene::{Camera, GpuInstances, GpuScene, SceneRenderer, create_depth};
use bri_sim::session::{VehicleInfo, VehiclePose};
use std::collections::BTreeMap;

const SIZE: u32 = 384;

fn wait(device: &wgpu::Device) -> Result<()> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(120)),
        })
        .map(|_| ())
        .map_err(|error| anyhow::anyhow!("the GPU did not finish: {error}"))
}

/// Copy `src` into a mappable buffer (scene buffers lack COPY_SRC) and read it.
fn readback(device: &wgpu::Device, queue: &wgpu::Queue, src: &wgpu::Buffer) -> Result<Vec<u8>> {
    let size = src.size();
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lens_debug readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(src, 0, &staging, 0, size);
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(device)?;
    rx.recv_timeout(std::time::Duration::from_secs(30))??;
    Ok(staging.slice(..).get_mapped_range()?.to_vec())
}

fn f32_at(bytes: &[u8], offset: usize) -> Option<f32> {
    Some(f32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

/// One frame of the current draws, read back as RGBA.
fn render_frame(
    renderer: &mut SceneRenderer,
    camera: &Camera,
    depth: &wgpu::Texture,
    draws: &[(&GpuScene, &GpuInstances)],
    gpu: &bri_ui::gpu::Headless,
) -> Result<Vec<u8>> {
    let extent = wgpu::Extent3d {
        width: SIZE,
        height: SIZE,
        depth_or_array_layers: 1,
    };
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lens_debug frame"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    renderer.update_camera(&gpu.queue, camera);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render_with_instances(
        &mut encoder,
        &target.create_view(&Default::default()),
        &depth.create_view(&Default::default()),
        &[],
        draws,
        Some(wgpu::Color {
            r: 0.2,
            g: 0.3,
            b: 0.5,
            a: 1.0,
        }),
    );
    let row = SIZE * 4;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lens_debug readback"),
        size: u64::from(row * SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(SIZE),
            },
        },
        extent,
    );
    gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(&gpu.device)?;
    rx.recv_timeout(std::time::Duration::from_secs(30))??;
    Ok(buffer.slice(..).get_mapped_range()?.to_vec())
}

/// Update + ramp the lamps to steady state + prepare + upload, as one frame.
#[allow(clippy::too_many_arguments)] // a debug probe: every phase input is genuinely needed
fn step_phase(
    assets: &mut VehicleAssets,
    vehicles: &mut ClientVehicles,
    renderer: &SceneRenderer,
    gpu: &bri_ui::gpu::Headless,
    id: u64,
    definition: &str,
    lights: bool,
    wheels: usize,
) {
    let info = VehicleInfo {
        id,
        definition: definition.to_string(),
        color: Some([0.6, 0.25, 0.25, 1.0]),
        occupants: vec![],
        destroyed: false,
        turret_broken: false,
        scale: 1.0,
        lights,
        powered_off: false,
        stereo: None,
    };
    let infos = BTreeMap::from([(id, info)]);
    let pose = VehiclePose {
        id,
        tick: 100,
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        velocity: [0.0; 3],
        steering: 0.0,
        wheel_suspension: vec![0.3; wheels],
        wheel_rotation: vec![0.0; wheels],
        wheel_contact: vec![true; wheels],
        wheel_tire: vec![Default::default(); wheels],
        turret_aim: [0.0; 2],
        jetting: false,
        driver_jump_held: false,
        driver_reversing: false,
        driver_braking: false,
        angular_velocity: [0.0; 3],
        mouse_steering: [0.0; 2],
        driver_input: 0,
        passage_frame: Default::default(),
        driver_steering: (false, false),
        steering_quiet: 0,
        actor: None,
    };
    vehicles.update(
        &infos,
        &BTreeMap::from([(id, pose)]),
        None,
        None,
        &Default::default(),
    );
    // Ramp the lamps to steady state (the longest ramp is 0.3 s).
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let _ = assets.lamp_lights(vehicles, &infos);
    }
    vehicles.prepare(assets, &infos);
    ClientVehicles::upload(assets, renderer, &gpu.device, &gpu.queue).expect("vehicle upload");
}

/// Read back what the GPU has for this phase: each drawn model's instance
/// glow (record 0) and its `white`/`red` materials' packed parameter flags.
fn diagnose(gpu: &bri_ui::gpu::Headless, assets: &VehicleAssets, tag: &str) -> Result<()> {
    for (scene, instances) in ClientVehicles::draws(assets) {
        let Some(first) = scene.materials().first() else {
            continue;
        };
        if !first.name.contains("speedkartbuggy") && !first.name.contains("speedkart") {
            continue;
        }
        let label: String = first.name.chars().take(56).collect();
        let bytes = readback(&gpu.device, &gpu.queue, instances.buffer())?;
        if bytes.len() >= 136 {
            let head = f32_at(&bytes, 128).unwrap_or(f32::NAN);
            let tail = f32_at(&bytes, 132).unwrap_or(f32::NAN);
            println!(
                "  [{tag}] {label}... instance record0 lens_glow [head {head:.2}, tail {tail:.2}]"
            );
        }
        for (i, m) in scene.materials().iter().enumerate() {
            let Some(suf) = m.name.rsplit('/').next() else {
                continue;
            };
            if suf != "white" && suf != "red" {
                continue;
            }
            let Some(buffer) = scene.param_buffer(i) else {
                continue;
            };
            let p = readback(&gpu.device, &gpu.queue, buffer)?;
            let kind = f32_at(&p, 0).unwrap_or(f32::NAN);
            let flags = f32_at(&p, 12).map(f32::to_bits).unwrap_or(u32::MAX);
            println!(
                "  [{tag}] {label}... material {suf}: kind={kind:.0} flags=0x{flags:04x} (lens bits 0x{:04x})",
                flags & 6144
            );
        }
    }
    Ok(())
}

fn count_changed(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| (0..3).any(|c| (i32::from(y[c]) - i32::from(x[c])).abs() > 10))
        .count()
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        !args.is_empty(),
        "Usage: lens_debug <content-root> [definition-substring]"
    );
    let root = std::path::PathBuf::from(&args[0]);
    let want = args.get(1).map_or("buggy", |a| a.as_str());

    let content = ClientContent::load(&root)
        .with_context(|| format!("loading client content from {root:?}"))?;
    let mut assets = VehicleAssets::load_with(
        &content.paths.root,
        content.paths.vehicles.as_deref(),
        &content.paths.vehicle_extras,
    )
    .context("loading vehicle assets")?;

    let definition = assets
        .pack()
        .definitions
        .iter()
        .filter(|d| !d.lights.is_empty())
        .map(|d| d.id.clone())
        .find(|id| id.contains(want))
        .with_context(|| format!("no lamped definition containing {want}"))?;
    let def = assets.definition(&definition).unwrap();
    println!("{definition}: model {}", def.model);
    for (name, head, tail) in assets.model_lens_flags(&def.model) {
        if head || tail {
            println!("  load-time lens material {name}: head={head} tail={tail}");
        }
    }

    let gpu = bri_client::platform::offscreen_gpu().context("offscreen vehicle adapter")?;
    let mut renderer = SceneRenderer::new(&gpu.device, wgpu::TextureFormat::Rgba8UnormSrgb);
    let depth = create_depth(&gpu.device, SIZE, SIZE);
    // Dimmed like a garage bay: full-strength sun saturates a white lens to
    // pure white with or without its lamps, hiding the ramp behind the clamp.
    let mut camera = Camera::perspective(
        [0.0, 1.3, -7.0],
        [0.0, 1.3, 0.0],
        1.0,
        50f32.to_radians(),
        0.05,
        200.0,
    );
    camera.sun_color = [0.25, 0.25, 0.25, 0.0];
    camera.ambient = [0.12, 0.12, 0.12, 0.0];

    let wheels = def.wheels.len();
    let mut vehicles = ClientVehicles::default();

    // Phase A: as loaded.
    step_phase(
        &mut assets,
        &mut vehicles,
        &renderer,
        &gpu,
        1,
        &definition,
        false,
        wheels,
    );
    diagnose(&gpu, &assets, "A-off")?;
    let a_off = {
        let draws = ClientVehicles::draws(&assets);
        render_frame(&mut renderer, &camera, &depth, &draws, &gpu)?
    };
    step_phase(
        &mut assets,
        &mut vehicles,
        &renderer,
        &gpu,
        1,
        &definition,
        true,
        wheels,
    );
    diagnose(&gpu, &assets, "A-on")?;
    let a_on = {
        let draws = ClientVehicles::draws(&assets);
        render_frame(&mut renderer, &camera, &depth, &draws, &gpu)?
    };
    let changed_a = count_changed(&a_off, &a_on);
    println!("Phase A (as loaded): {changed_a} pixels changed between lamps off and on");

    // Phase B: every material carries the headlamp-lens flag.
    ClientVehicles::gpu_stopped(&mut assets);
    assets.force_lens_flags();
    step_phase(
        &mut assets,
        &mut vehicles,
        &renderer,
        &gpu,
        1,
        &definition,
        false,
        wheels,
    );
    diagnose(&gpu, &assets, "B-off")?;
    let b_off = {
        let draws = ClientVehicles::draws(&assets);
        render_frame(&mut renderer, &camera, &depth, &draws, &gpu)?
    };
    step_phase(
        &mut assets,
        &mut vehicles,
        &renderer,
        &gpu,
        1,
        &definition,
        true,
        wheels,
    );
    diagnose(&gpu, &assets, "B-on")?;
    let b_on = {
        let draws = ClientVehicles::draws(&assets);
        render_frame(&mut renderer, &camera, &depth, &draws, &gpu)?
    };
    let changed_b = count_changed(&b_off, &b_on);
    println!("Phase B (all materials forced headlamp-lens): {changed_b} pixels changed");

    if changed_a > 0 {
        println!("VERDICT: Phase A works - the full chain is fine as loaded.");
    } else if changed_b > 0 {
        println!(
            "VERDICT: only forced flags work - the lens flags are lost between load and the GPU parameters."
        );
    } else {
        println!(
            "VERDICT: neither phase changes - the instance glow attribute or the shader lamp block is broken on the GPU."
        );
    }
    Ok(())
}
