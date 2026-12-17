//! CPU-only lighting workloads. Compare the same build profile on an idle machine.
//! Run with `cargo run -p bri-render --example lighting_cost` (renderer at opt-level 2).
use bri_render::{
    far_tiles::{FAR_COARSE, FAR_FINE, FAR_REDRAW_BUDGET, FarCell, FarTiles, FarWant},
    light_grid::LightGrid,
    scene::PointLight,
};
use glam::{Mat4, Vec3};
use std::{hint::black_box, time::Instant};

fn measure(name: &str, frames: usize, mut frame: impl FnMut(usize) -> u64) {
    let mut times = [0.; 5];
    let mut check = 0;
    for time in &mut times {
        let start = Instant::now();
        for i in 0..frames {
            check = frame(black_box(i)).wrapping_add(check);
        }
        *time = start.elapsed().as_secs_f64() * 1e6 / frames as f64;
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{name}: {:.2} us/frame (median of 5 x {frames}, checksum {check})",
        times[2]
    );
}

fn main() {
    for (name, side, repeats, frames) in [("ground", 9, 1, 1000), ("dense build", 32, 8, 64)] {
        let mut tiles = FarTiles::default();
        let mut wants = Vec::new();
        for copy in 0..repeats {
            for i in 0..side * side {
                let level = if i % 5 == 0 || repeats == 1 {
                    FAR_COARSE
                } else {
                    FAR_FINE
                };
                wants.push(FarWant {
                    cell: FarCell::new(i % side - side / 2, i / side - side / 2, level),
                    priority: (copy % 2) as u8,
                });
            }
        }
        measure(name, frames, |i| {
            let eye = Vec3::new(i as f32 * 2., 4., 0.);
            tiles.assign(eye, black_box(&wants));
            let due = tiles.due(eye, 1, |_| 1, FAR_REDRAW_BUDGET);
            for &(slot, _) in &due {
                tiles.mark_drawn(slot, (Mat4::IDENTITY, 1.));
            }
            tiles
                .resident()
                .fold(due.len() as u64, |sum, (slot, cell)| {
                    sum.wrapping_add((slot as u64 + 1).wrapping_mul((cell.x * 37 + cell.z) as u64))
                })
        });
    }
    let mut lights: Vec<_> = (0..256)
        .map(|i| PointLight {
            position_radius: [
                (i % 16) as f32 * 8.,
                (i % 5) as f32 * 4.,
                (i / 16) as f32 * 8.,
                10.,
            ],
            color: [1.; 4],
            ..Default::default()
        })
        .collect();
    measure("moving lights", 1000, |i| {
        lights[0].position_radius[0] = (i % 64) as f32;
        let grid = LightGrid::build_for_bodies(black_box(&lights), 2.);
        black_box(&grid.words);
        grid.words.len() as u64 + grid.most_per_cell() as u64
    });
}
