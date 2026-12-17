//! Offscreen snapshot of a native map from its spawn, rendered with the game's
//! scene renderer into a PNG. No window, input or original-file access.
//!
//! Usage: scene_snapshot <map-bundle-dir> <map-id> <out.png> [yaw-degrees] [pitch-degrees] [eye-x eye-y eye-z]
//! The optional eye is in Torque mission coordinates (Z up); the default is the spawn.
//! `BRI_SKY` draws a sky the Environment window offers (its name in the
//! settings) over the map's own, with its look; `BRI_GROUND`, `BRI_WATER`
//! and `BRI_WATER_HEIGHT` lay a ground and water over a flat map's plate.
//! `BRI_ENV_PACK` names the environment pack they come from.
//! `BRI_CONTENT_ROOT` names the content root whose `addons/` folders and
//! `packages.json` resolve the pack's pictures that live in Add-On folders.
use anyhow::{Context, Result, ensure};
use bri_render::{
    scene::{Camera, SceneRenderer, create_depth},
    scene_loader::load_map_bundle,
    terrain_scene::GpuTerrain,
};
use glam::Vec3;
use std::path::PathBuf;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ensure!(
        (3..=5).contains(&args.len()) || args.len() == 8,
        "Usage: scene_snapshot <map-bundle-dir> <map-id> <out.png> [yaw-degrees] [pitch-degrees] [eye-x eye-y eye-z]"
    );
    let yaw = args
        .get(3)
        .map_or(Ok(0.0), |v| v.parse::<f32>())?
        .to_radians();
    let pitch = args
        .get(4)
        .map_or(Ok(-20.0), |v| v.parse::<f32>())?
        .to_radians();
    let mut map = load_map_bundle(&PathBuf::from(&args[0]), &args[1])?;
    let var = |name: &str| std::env::var(name).ok();
    let mut look = None;
    if var("BRI_SKY").is_some() || var("BRI_GROUND").is_some() || var("BRI_WATER").is_some() {
        let pack = var("BRI_ENV_PACK").map(PathBuf::from);
        // The pack's pictures that live in Add-On folders resolve from
        // the content root's packages.json and addons/ folders.
        let addons = match var("BRI_CONTENT_ROOT") {
            Some(content) => {
                let content = PathBuf::from(content);
                Some(bri_render::environment_choices::Addons::new(
                    content.clone(),
                    bri_package::packages::PackageSet::load_root(&content)?,
                ))
            }
            None => None,
        };
        let choices = bri_render::environment_choices::Choices::load(
            Some(PathBuf::from(&args[0]).as_path()),
            pack.as_deref(),
            addons,
        )?;
        let settings = bri_content::atmosphere::Settings {
            sky: var("BRI_SKY"),
            ground: var("BRI_GROUND"),
            water: var("BRI_WATER"),
            water_height: var("BRI_WATER_HEIGHT").map(|h| h.parse()).transpose()?,
            ..Default::default()
        };
        let planes = bri_render::environment_planes::Planes::of(&choices.pack, &settings);
        if let Some(sky) = &settings.sky {
            let choice = choices.sky(sky).with_context(|| format!("No sky {sky}"))?;
            look = Some(choice.look.clone());
            choices.set_sky(&mut map.scene, &args[1], Some(sky), planes.ground_shows())?;
        }
        if settings.ground.is_some() || settings.water.is_some() {
            let plate = bri_sim::map::NativeMap::load(&PathBuf::from(&args[0]), &args[1])?
                .plate
                .context("Not a flat map")?;
            // Match the App's flat-map override: a known selection (including
            // explicit no-water) replaces both static and camera-following water.
            if planes.water.is_some() {
                let materials = &map.scene.materials;
                map.scene.batches.retain(|b| {
                    materials[b.material].kind != bri_render::scene::MaterialKind::Water
                });
                map.repeated_water.clear();
            }
            let ground = planes
                .ground
                .map(|(g, _)| choices.picture(&g.texture))
                .transpose()?;
            let water = match planes.water {
                Some(Some((w, ..))) => {
                    Some((choices.picture(&w.top)?, choices.picture(&w.bottom)?))
                }
                _ => None,
            };
            bri_render::environment_planes::append(&mut map.scene, &plate, &planes, ground, water);
        }
    }
    let scene = map.scene;
    let eye = if args.len() == 8 {
        let v = args[5..8]
            .iter()
            .map(|v| v.parse::<f32>())
            .collect::<Result<Vec<_>, _>>()?;
        Vec3::new(v[0], v[2], -v[1])
    } else {
        Vec3::from(scene.spawn) + Vec3::Y * 2.4
    };
    let forward = Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .context("No headless GPU adapter")?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let (width, height) = (1280u32, 720u32);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size: wgpu::Extent3d {
            width,
            height,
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
    let depth = create_depth(&device, width, height).create_view(&Default::default());
    let mut renderer = SceneRenderer::new(&device, format);
    let gpu = renderer.upload(&device, &queue, &scene)?;
    let mut terrain = map
        .terrain
        .into_iter()
        .map(|t| GpuTerrain::upload(&renderer, &device, &queue, t.into(), 4000.0))
        .collect::<Result<Vec<_>>>()?;
    for t in &mut terrain {
        t.update(&device, &queue, &[eye], 4000.0)?;
    }
    let terrain_draws: Vec<_> = terrain.iter().flat_map(GpuTerrain::draws).collect();
    let mut waters = map
        .repeated_water
        .into_iter()
        .map(|water| bri_render::water_scene::GpuWater::new(water.into(), 4000.))
        .collect::<Result<Vec<_>>>()?;
    bri_render::water_scene::GpuWater::update_all(
        &mut waters,
        &renderer,
        &device,
        &queue,
        &[eye],
        4000.,
    )?;
    eprintln!(
        "Repeated water: copies={}, masks built={}, cached textures={}, conservative resource bound={} bytes",
        waters.iter().map(|w| w.copy_count()).sum::<usize>(),
        waters.iter().map(|w| w.mask_builds()).sum::<usize>(),
        waters.iter().map(|w| w.texture_count()).sum::<usize>(),
        waters
            .iter()
            .map(|w| w.resource_bound_bytes())
            .collect::<Result<Vec<_>>>()?
            .iter()
            .sum::<usize>()
    );
    let scenes: Vec<_> = std::iter::once(&gpu)
        .chain(waters.iter().flat_map(|w| w.draws()))
        .collect();

    let mut camera = Camera::perspective(
        eye.to_array(),
        (eye + forward).to_array(),
        width as f32 / height as f32,
        90f32.to_radians(),
        0.05,
        4000.0,
    );
    camera.apply_environment(&scene);
    if let Some(look) = look.filter(|l| !l.is_empty()) {
        let authored = bri_content::atmosphere::Authored {
            sun_direction: scene.sun_direction,
            direct_light: scene.sun_color,
            ambient_light: scene.ambient,
            fog_start: scene.fog.start,
            fog_end: scene.fog.end,
            fog_color: scene.fog.color,
        };
        camera.apply_atmosphere(&bri_content::atmosphere::resolve(&authored, &look, 0.0));
    }
    renderer.update_camera(&queue, &camera);
    let row = (width * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("snapshot readback"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render_with_instances(
        &mut encoder,
        &view,
        &depth,
        &scenes,
        &terrain_draws,
        Some(wgpu::Color::BLACK),
    );
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    })?;
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| anyhow::anyhow!("readback: {e:?}"))?;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for line in mapped.chunks_exact(row as usize) {
        pixels.extend_from_slice(&line[..width as usize * 4]);
    }
    image::save_buffer(&args[2], &pixels, width, height, image::ColorType::Rgba8)?;
    println!("Wrote {}", args[2]);
    Ok(())
}
