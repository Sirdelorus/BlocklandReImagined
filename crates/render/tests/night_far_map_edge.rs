//! Night-time far-map edge: when the live sun/moon direction differs from the
//! baked sun direction (`baked_sun_direction_kept() == false`), receivers past
//! the cascade range that no far_map page covers must not fall back to baked
//! daytime shadows under moonlight - that creates a visible dark square at the
//! cascade boundary that travels with the camera. The fallback should be fully
//! lit (1.0) instead.
//!
//! Runs both scene shaders (Classic `mode=0` and Unified `mode=2`).

#[path = "unified_lighting/common.rs"]
mod common;

use anyhow::Result;
use bri_render::{
    map_lighting::{MapLighting, VisibilityVolume},
    scene::*,
    shadow::ShadowSettings,
};
use common::*;
use glam::{Mat4, Vec3};

/// At night (live sun/moon direction differs from baked), receivers past the
/// cascade range without far_map coverage should receive moonlight. The
/// unchanged-direction control should still use the baked mask.
fn night_far_map_fallback_is_lit(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mode: f32,
) -> Result<()> {
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let (width, height) = (512u32, 512u32);
    let settings = ShadowSettings::BEST;
    let mut renderer = SceneRenderer::with_settings(device, format, 1, Some(settings), false);

    // Ground plane covering a wide area past cascade range (~320 units).
    let ground = renderer.upload(
        device,
        queue,
        &cuboid(Vec3::new(-300., -0.5, -700.), Vec3::new(300., 0., 200.)),
    )?;
    // A static caster that would cast a shadow on part of the ground.
    let caster = renderer.upload(
        device,
        queue,
        &cuboid(Vec3::new(-10., 20., -10.), Vec3::new(10., 20.2, 10.)),
    )?;

    // Supply real baked shade. An unbound volume defaults to full sun,
    // which cannot distinguish a correct fallback from the daytime mask.
    let dark = bri_render::light_volume::LightVolume {
        origin: [0.0; 3],
        cell: 1.0,
        dims: [1; 3],
        texels: vec![[0; 4]],
        rays: 0,
    };
    renderer.set_map_lighting(
        device,
        queue,
        Some(&MapLighting {
            lights: vec![],
            report: Default::default(),
            visibility: VisibilityVolume {
                origin: [-512.0, -128.0, -768.0],
                cell: 256.0,
                dims: [4, 2, 4],
                texels: vec![[0; 8]; 32],
            },
            residual: dark.clone(),
            residual_all: dark,
            leaks: vec![],
            dynamic: vec![],
        }),
        false,
    )?;

    // Camera positioned so the ground extends past the last cascade split.
    // Night: live sun/moon points down from above.
    let mut camera = Camera::perspective(
        [0., 10., 1.],
        [0., 10., 0.],
        width as f32 / height as f32,
        1.0,
        0.05,
        1000.0,
    );
    camera.sun_direction = [0., -1., 0., 0.];
    camera.sun_color = [0.3, 0.3, 0.4, 0.];
    // Baked sun: from the side (daytime), different from live -> relit() true.
    camera.baked_sun_direction = [1., 0., 0., 1.];
    camera.ambient = [0.1, 0.1, 0.1, mode];
    // Mode 0 = scene_original.wgsl, mode 2 = scene.wgsl.
    // shading is sky strength and tint. Use a neutral sky at unit
    // strength so black extrapolation cannot cancel the direct light.
    if mode != 0. {
        camera.shading = [1.; 4];
    }
    renderer.update_camera(queue, &camera);

    let target = color_target(device, format, width, height);
    let pixels = render(
        device,
        queue,
        &mut renderer,
        &target,
        &[&ground],
        &[&caster],
        &[&ground],
    )?;

    let view_projection = Mat4::from_cols_array(&camera.view_projection);
    let at = |pixels: &[u8], point: Vec3| -> f32 {
        let ndc = view_projection.project_point3(point);
        let x = ((ndc.x * 0.5 + 0.5) * width as f32) as usize;
        let y = ((0.5 - ndc.y * 0.5) * height as f32) as usize;
        assert!(
            x < width as usize && y < height as usize,
            "{point:?} off screen"
        );
        f32::from(pixels[(y * width as usize + x) * 4 + 1])
    };

    // Sample points past cascade range (~320 units) where no far_map page
    // covers. Camera looks toward negative Z, so points at Z=-400 are in front
    // of the camera. These should be fully lit at night (fallback = 1.0), not
    // dark from baked daytime shadows.
    let far_points = [
        Vec3::new(150., 0., -400.),
        Vec3::new(-150., 0., -400.),
        Vec3::new(150., 0., -600.),
        Vec3::new(-150., 0., -600.),
    ];
    for p in far_points {
        let lit = at(&pixels, p);
        // Moon color [0.3, 0.3, 0.4] + ambient 0.1 => green channel ~102 for
        // fully lit surfaces. Baked daytime shadows would give < 60.
        assert!(
            lit > 80.0,
            "mode {mode}: point {p:?} at night should be moon-lit (fallback=1.0), got {lit:.0} - baked daytime shadows leaking"
        );
    }

    if mode != 0. {
        // Keep the relighting flag on, but restore the same direction at
        // a different magnitude. Only the colour changed. The original
        // occluded volume must win even where an empty page reads as lit.
        camera.baked_sun_direction = [0., -2., 0., 1.];
        camera.baked_sun_color = [0.8; 4];
        renderer.update_camera(queue, &camera);
        let shaded = render(
            device,
            queue,
            &mut renderer,
            &target,
            &[&ground],
            &[&caster],
            &[&ground],
        )?;
        for p in far_points {
            assert!(at(&shaded, p) < 60.0, "lost baked shade at {p:?}");
        }
    }
    Ok(())
}

/// Classic (mode 0) night: far-map fallback must be fully lit.
#[test]
fn night_far_map_fallback_classic() -> Result<()> {
    let (device, queue) = gpu()?;
    night_far_map_fallback_is_lit(&device, &queue, 0.)
}

/// Unified (mode 2) night: far-map fallback must be fully lit.
#[test]
fn night_far_map_fallback_unified() -> Result<()> {
    let (device, queue) = gpu()?;
    night_far_map_fallback_is_lit(&device, &queue, 2.)
}
