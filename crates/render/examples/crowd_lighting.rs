//! Bounded, content-free offscreen latency probe. Run on an idle GPU with
//! `cargo run -p bri-render --profile playtest --example crowd_lighting`.
//! Timings include renderer updates, encoding and submission. Completion also
//! waits for that submission, so this measures latency with one frame in flight.
//! Fixture animation and the final image digest are outside the timed region.
use anyhow::Result;
use bri_content::testing::{cuboid, plain};
use bri_render::{scene::*, shadow::ShadowSettings};
use glam::{Mat4, Vec3};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const WARMUP: usize = 16;
const FRAMES: usize = 120;
const TIMEOUT: Duration = Duration::from_secs(30);

// One opaque mesh batch, shared by the entire crowd.
fn boxes(parts: &[(Vec3, Vec3)]) -> SceneData {
    let mut data = SceneData::default();
    data.materials.push(Material::vertex_lit("matte", 0));
    for &(centre, half) in parts {
        let mesh = cuboid(centre, half, plain(0));
        let base = data.vertices.len() as u32;
        for (i, position) in mesh.positions.into_iter().enumerate() {
            data.vertices.push(SceneVertex {
                position,
                normal: mesh.normals[i],
                uv: mesh.uv[i],
                lightmap_uv: [0.; 2],
                color: [1.; 4],
                fx: [0.; 4],
            });
        }
        for primitive in mesh.primitives {
            data.indices
                .extend(primitive.triangles.into_iter().flatten().map(|i| base + i));
        }
    }
    data.batches.push(MeshBatch {
        indices: 0..data.indices.len() as u32,
        material: 0,
        center: parts[0].0.to_array(),
        zone: None,
    });
    data
}

fn digest(device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::Texture) -> Result<String> {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("final frame"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(WIDTH * 4),
                ..Default::default()
            },
        },
        target.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(TIMEOUT),
    })?;
    rx.recv_timeout(TIMEOUT)??;
    let pixels = buffer.slice(..).get_mapped_range()?;
    Ok(format!("{:x}", Sha256::digest(&*pixels)))
}

fn percentiles(samples: &mut [Duration]) -> String {
    samples.sort_unstable();
    let [a, b, c] =
        [50, 95, 99].map(|p| samples[(samples.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.);
    format!("{a:.3}/{b:.3}/{c:.3}")
}

fn main() -> Result<()> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let specialized = info.vendor == 0x10de;
    let mut renderer = SceneRenderer::with_settings(
        &device,
        format,
        1,
        Some(ShadowSettings::MEDIUM),
        specialized,
    );
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("crowd"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color = target.create_view(&Default::default());
    let depth = create_depth(&device, WIDTH, HEIGHT).create_view(&Default::default());
    let mut parts = vec![
        (Vec3::Y * 1.1, Vec3::new(0.4, 0.45, 0.25)),
        (Vec3::Y * 1.85, Vec3::splat(0.3)),
    ];
    for sign in [-1., 1.] {
        parts.push((
            Vec3::new(sign * 0.2, 0.325, 0.),
            Vec3::new(0.16, 0.325, 0.2),
        ));
        parts.push((Vec3::new(sign * 0.55, 1.1, 0.), Vec3::new(0.15, 0.4, 0.2)));
    }
    let actor = renderer.upload(&device, &queue, &boxes(&parts))?;
    let decks: Vec<_> = (0..5)
        .map(|i| {
            let level = i as f32;
            (
                Vec3::new(0., level * 3. - 0.5, -13.5 - level * 36.),
                Vec3::new(28., 0.5, 18.),
            )
        })
        .collect();
    let build = renderer.upload(&device, &queue, &boxes(&decks))?;
    let mut camera = Camera::perspective(
        [0., 15., 26.],
        [0., 4., -35.],
        WIDTH as f32 / HEIGHT as f32,
        1.05,
        0.1,
        400.,
    );
    camera.ambient = [0.22, 0.22, 0.22, 2.];
    camera.sky_bands = [[[0.45, 0.7, 1., 1.]; SKY_AZIMUTHS]; SKY_ELEVATIONS];
    camera.set_sky_ambient(true);
    let mut actors = [SceneTransform::default(); 500];
    let mut instances = GpuInstances::new(&device, actors.len())?;
    let mut lights = [PointLight::default(); 200];
    println!(
        "{info:?}\n{WIDTH}x{HEIGHT} Unified, specialized={specialized}, sky + Medium sun, 500 actors, 200 point lights, {WARMUP} warmup + {FRAMES} samples, p50/p95/p99 ms"
    );
    for (case, animate, motion, fade) in [
        ("stable", false, false, false),
        ("color", true, false, false),
        ("moving", true, true, false),
        ("moving+faded", true, true, true),
    ] {
        let mut submit = Vec::with_capacity(FRAMES);
        let mut complete = Vec::with_capacity(FRAMES);
        for frame in 0..WARMUP + FRAMES {
            let t = if animate { frame as f32 / 30. } else { 0. };
            for (i, actor) in actors.iter_mut().enumerate() {
                let row = i / 25;
                let phase = (t + i as f32 * 0.23).sin();
                let x = (i % 25) as f32 * 2. - 24. + if motion { phase * 0.6 } else { 0. };
                let y = (row / 4) as f32 * 3.;
                actor.transform = Mat4::from_translation(Vec3::new(x, y, -9. * row as f32));
                let alpha = if fade && i % 20 == 10 { 0.5 } else { 1. };
                actor.tint = [0.6 + 0.3 * phase, 0.45, 0.6 - 0.3 * phase, alpha];
            }
            for (i, light) in lights.iter_mut().enumerate() {
                let row = i / 10;
                let x = (i % 10) as f32 * 5. - 22.5;
                light.position_radius = [x, (row / 4) as f32 * 3. + 3., -9. * row as f32, 8.];
                light.color = [0.2 + 0.15 * (t + i as f32).sin(), 0.08, 0.12, 0.];
            }
            let start = Instant::now();
            instances.update(&queue, &actors)?;
            renderer.update_camera(&queue, &camera);
            renderer.update_lights(&queue, &lights)?;
            let scenes = [&build];
            let groups = [(&actor, &instances)];
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer.render_view_sky_exposure_with_moving(
                &mut encoder,
                0,
                ShadowCasters {
                    scenes: &scenes,
                    instances: &[],
                },
                ShadowCasters {
                    scenes: &[],
                    instances: &groups,
                },
            );
            renderer.render_shadows(
                &mut encoder,
                ShadowCasters {
                    scenes: &scenes,
                    instances: &groups,
                },
                ShadowCasters::default(),
            );
            renderer.render_with_instances(
                &mut encoder,
                &color,
                &depth,
                &scenes,
                &groups,
                Some(wgpu::Color::BLACK),
            );
            let submission = queue.submit([encoder.finish()]);
            let sent = start.elapsed();
            device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(TIMEOUT),
            })?;
            if frame >= WARMUP {
                complete.push(start.elapsed());
                submit.push(sent);
            }
        }
        println!(
            "{case}: submit={} complete={}\nlast_frame={} sha256={}",
            percentiles(&mut submit),
            percentiles(&mut complete),
            serde_json::to_string(&renderer.stats())?,
            digest(&device, &queue, &target)?
        );
    }
    Ok(())
}
