//! Offscreen check of what a vehicle's lamp lens materials actually render as,
//! through the same instancing path the game uses: loads the base pack plus
//! every Add-On's `vehicles.json` exactly like the app (`VehicleAssets::load_with`),
//! places one matching vehicle at the origin facing -z with a camera in front of
//! its nose, then renders it twice offscreen - lamps ramped down to steady state,
//! then ramped up - and reports which pixels changed between the frames plus their
//! brightness in each state. A working lens ramp shows a compact cluster (the
//! lenses) that is dark when unlit and bright when lit; zero changed pixels means
//! the materials never see the lamp level at all. Both frames are also written as
//! PPM files so they can be inspected by eye.
//!
//! Usage: lens_pixel <content-root> [definition-substring] [off.ppm out-dir]

use anyhow::{Context, Result};
use bri_client::content::ClientContent;
use bri_client::vehicles::{ClientVehicles, VehicleAssets};
use bri_render::scene::{Camera, SceneRenderer, create_depth};
use bri_sim::session::{VehicleInfo, VehiclePose};
use std::collections::BTreeMap;

/// Wait until the GPU has finished everything submitted so far.
fn wait(device: &wgpu::Device) -> Result<()> {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(120)),
        })
        .map(|_| ())
        .map_err(|error| anyhow::anyhow!("the GPU did not finish: {error}"))
}

const SIZE: u32 = 384;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        !args.is_empty(),
        "Usage: lens_pixel <content-root> [definition-substring] [out-dir]"
    );
    let root = std::path::PathBuf::from(&args[0]);
    let want = args.get(1).map_or("buggy", |a| a.as_str());
    let out_dir = args
        .get(2)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);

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

    let gpu = bri_client::platform::offscreen_gpu().context("offscreen vehicle adapter")?;
    let mut renderer = SceneRenderer::new(&gpu.device, wgpu::TextureFormat::Rgba8UnormSrgb);
    let depth = create_depth(&gpu.device, SIZE, SIZE);
    // The nose is -z: the camera sits in front of it at lens height. Dimmed
    // like a garage bay: full-strength sun saturates a white lens to pure
    // white with or without its lamps, hiding the ramp behind the clamp.
    let mut camera = Camera::perspective(
        [0.0, 1.3, -7.0],
        [0.0, 1.3, 0.0],
        1.0,
        50f32.to_radians(),
        0.05,
        200.0,
    );
    camera.sun_color = [0.25, 0.25, 0.25, 0.0];
    // LENS_LIGHTING selects the lighting mode (camera.ambient.w): 0 classic
    // (baked lightmap only - a white default lightmap saturates a white lens to
    // pure 255 in both states), 3 dynamic (live lights only, none here).
    let ambient_w = std::env::var("LENS_LIGHTING")
        .ok()
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.0);
    camera.ambient = [0.12, 0.12, 0.12, ambient_w];

    let pose = |wheels: usize, braking: bool| VehiclePose {
        id: 1,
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
        // The lit phase holds the brake too, so the taillamp lenses ramp as
        // well and a red lens shows the transition without saturating.
        driver_braking: braking,
        angular_velocity: [0.0; 3],
        mouse_steering: [0.0; 2],
        driver_input: 0,
        passage_frame: Default::default(),
        driver_steering: (false, false),
        steering_quiet: 0,
        actor: None,
    };

    let mut vehicles = ClientVehicles::default();
    let wheels = def.wheels.len();
    let mut render_phase = |lights: bool| -> Result<Vec<u8>> {
        let info = VehicleInfo {
            id: 1,
            definition: definition.clone(),
            color: Some([0.6, 0.25, 0.25, 1.0]),
            occupants: vec![],
            destroyed: false,
            turret_broken: false,
            scale: 1.0,
            lights,
            powered_off: false,
            stereo: None,
        };
        let infos = BTreeMap::from([(1u64, info)]);
        vehicles.update(
            &infos,
            &BTreeMap::from([(1u64, pose(wheels, lights))]),
            None,
            None,
            &Default::default(),
        );
        // Ramp the lamps to steady state (the longest ramp is 0.3 s).
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = assets.lamp_lights(&vehicles, &infos);
        }
        vehicles.prepare(&mut assets, &infos);
        ClientVehicles::upload(&mut assets, &renderer, &gpu.device, &gpu.queue)?;

        let extent = wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        };
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lens pixel offscreen"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        renderer.update_camera(&gpu.queue, &camera);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render_with_instances(
            &mut encoder,
            &target.create_view(&Default::default()),
            &depth.create_view(&Default::default()),
            &[],
            &ClientVehicles::draws(&assets),
            Some(wgpu::Color {
                r: 0.2,
                g: 0.3,
                b: 0.5,
                a: 1.0,
            }),
        );
        let row = SIZE * 4;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lens pixel readback"),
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
    };

    let off = render_phase(false)?;
    let on = render_phase(true)?;

    // Background is the clear colour, sRGB-encoded.
    let bg: [i32; 3] = [0, 1, 2].map(|i| (([0.2f32, 0.3, 0.5][i]).powf(1.0 / 2.2) * 255.0) as i32);
    let visible = off
        .chunks_exact(4)
        .filter(|p| (0..3).any(|i| (i32::from(p[i]) - bg[i]).abs() > 12))
        .count();
    println!("vehicle pixels: {visible} of {}x{}", SIZE, SIZE);

    let mut changed = Vec::new();
    for (i, (a, b)) in off.chunks_exact(4).zip(on.chunks_exact(4)).enumerate() {
        if (0..3).any(|c| (i32::from(b[c]) - i32::from(a[c])).abs() > 10) {
            changed.push(i);
        }
    }
    println!(
        "pixels that changed between unlit and lit: {}",
        changed.len()
    );
    if !changed.is_empty() {
        let mut min_x = usize::MAX;
        let mut max_x = 0usize;
        let mut min_y = usize::MAX;
        let mut max_y = 0usize;
        let mut sum_off = [0i64; 3];
        let mut sum_on = [0i64; 3];
        for &i in &changed {
            let x = i % SIZE as usize;
            let y = i / SIZE as usize;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            for c in 0..3 {
                sum_off[c] += off[i * 4 + c] as i64;
                sum_on[c] += on[i * 4 + c] as i64;
            }
        }
        let n = changed.len() as i64;
        println!(
            "changed region: x {}..{} y {}..{}",
            min_x, max_x, min_y, max_y
        );
        println!(
            "mean colour in that region - unlit ({:.0},{:.0},{:.0}) lit ({:.0},{:.0},{:.0})",
            sum_off[0] / n,
            sum_off[1] / n,
            sum_off[2] / n,
            sum_on[0] / n,
            sum_on[1] / n,
            sum_on[2] / n
        );
    }

    for (name, img) in [("lens_pixel_off.ppm", &off), ("lens_pixel_on.ppm", &on)] {
        let mut out = std::path::PathBuf::from(&out_dir);
        out.push(name);
        let mut ppm = Vec::with_capacity(img.len() + 64);
        ppm.extend_from_slice(format!("P6\n{SIZE} {SIZE}\n255\n").as_bytes());
        for p in img.chunks_exact(4) {
            ppm.extend_from_slice(&p[0..3]);
        }
        std::fs::write(&out, &ppm).with_context(|| format!("writing {}", out.display()))?;
    }
    println!(
        "frames written to {}/lens_pixel_{{off,on}}.ppm",
        out_dir.display()
    );
    Ok(())
}
