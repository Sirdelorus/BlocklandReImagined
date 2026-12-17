//! Point lights binned into a world-space grid, so a pixel adds up only the
//! lights whose reach covers its cell instead of every light in the frame.
//! The grid spans the union of the lights' reach, which makes it independent
//! of the view: the player's camera and every mirror's reflected camera read
//! the same grid. A pixel outside it is outside every light.
use glam::Vec3;

use crate::scene::PointLight;

/// Most cells along one axis.
pub const MAX_DIM: u32 = 32;
/// Room for the cell table and the per-cell light lists, in `u32`s.
pub const CAPACITY: usize = (MAX_DIM * MAX_DIM * MAX_DIM) as usize + 4 * 32768;
/// Cells narrower than this cull no better and cost more lists.
const MIN_CELL: f32 = 2.;
/// Low bits of a cell entry holding its light count (up to 256).
pub const COUNT_BITS: u32 = 9;

/// The grid's uniform header and its storage words: the cell table, then
/// each cell's light indices. A cell entry is `offset << COUNT_BITS | count`,
/// `offset` indexing the same word array.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightGrid {
    pub origin: Vec3,
    pub cell: f32,
    pub dims: [u32; 3],
    pub words: Vec<u32>,
}

/// The renderer's last successful upload. Colour and cone animation change
/// the uniform only. Moving a lamp or resizing a body affects cell membership.
#[derive(Default)]
pub(crate) struct UploadedLights {
    lights: Vec<PointLight>,
    body: f32,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Upload {
    pub lights: bool,
    pub grid: bool,
}

impl UploadedLights {
    pub fn update(&mut self, lights: &[PointLight], body: f32) -> anyhow::Result<Upload> {
        anyhow::ensure!(
            lights.len() <= crate::scene::MAX_POINT_LIGHTS,
            "Point light budget exceeded"
        );
        let changed = self.lights != lights;
        let mut grid = self.lights.len() != lights.len() || self.body != body && !lights.is_empty();
        if changed {
            // Reject the entire update before mutating the last good state.
            for (index, light) in lights.iter().enumerate() {
                anyhow::ensure!(
                    light
                        .position_radius
                        .iter()
                        .chain(&light.color)
                        .chain(&light.cone)
                        .all(|v| v.is_finite())
                        && light.position_radius[3] >= 0.
                        && light.color.iter().all(|v| *v >= 0.),
                    "Invalid point light"
                );
                grid = grid
                    || self
                        .lights
                        .get(index)
                        .is_none_or(|old| old.position_radius != light.position_radius);
            }
            self.lights.clear();
            self.lights.extend_from_slice(lights);
        }
        self.body = body;
        Ok(Upload {
            lights: changed && !lights.is_empty(),
            grid,
        })
    }
}

/// A light's box, widened by `body` (a lit body's radius adds to the light's when the body is ranked and reached).
fn reach(light: &PointLight, body: f32) -> Option<(Vec3, Vec3)> {
    let [x, y, z, radius] = light.position_radius;
    (radius > 0.).then(|| {
        let p = Vec3::new(x, y, z);
        (p - (radius + body), p + (radius + body))
    })
}

impl LightGrid {
    pub fn build(lights: &[PointLight]) -> Self {
        Self::build_for_bodies(lights, 0.0)
    }
    /// As [`Self::build`], with every light's reach widened by `body`, the largest lit body's radius, so a body at the edge of a lamp's
    /// reach still finds it in its cell.
    pub fn build_for_bodies(lights: &[PointLight], body: f32) -> Self {
        let reaches: Vec<_> = lights.iter().map(|l| reach(l, body)).collect();
        let Some((min, max)) = reaches
            .iter()
            .flatten()
            .copied()
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
        else {
            return Self::default();
        };
        let extent = max - min;
        // Finest cells that fit the table, coarsened until every light's
        // list fits too.
        let mut cell = (extent.max_element() / MAX_DIM as f32).max(MIN_CELL);
        loop {
            let dims = extent
                .to_array()
                .map(|e| ((e / cell).ceil() as u32).clamp(1, MAX_DIM));
            let span = |lo: Vec3, hi: Vec3| {
                let a = ((lo - min) / cell).floor().as_uvec3();
                let b = ((hi - min) / cell).floor().as_uvec3();
                let top = glam::UVec3::from(dims) - 1;
                (a.min(top), b.min(top))
            };
            let cells = (dims[0] * dims[1] * dims[2]) as usize;
            let mut listed = 0usize;
            let spans: Vec<_> = reaches
                .iter()
                .enumerate()
                .filter_map(|(light, reach)| {
                    let (lo, hi) = (*reach)?;
                    let (a, b) = span(lo, hi);
                    listed += (b - a + 1).element_product() as usize;
                    Some((light as u32, a, b))
                })
                .collect();
            if cells + listed > CAPACITY {
                cell *= 1.25;
                continue;
            }
            let index = |x: u32, y: u32, z: u32| (x + dims[0] * (y + dims[1] * z)) as usize;
            let mut words = vec![0u32; cells + listed];
            // Count whole X runs by their endpoints. The prefix sum below
            // turns the differences into counts in the final table itself.
            for &(_, a, b) in &spans {
                for z in a.z..=b.z {
                    for y in a.y..=b.y {
                        let first = index(a.x, y, z);
                        let end = index(b.x, y, z) + 1;
                        words[first] = words[first].wrapping_add(1);
                        words[end] = words[end].wrapping_sub(1);
                    }
                }
            }
            let mut count = 0u32;
            let mut next = cells as u32;
            for entry in &mut words[..cells] {
                count = count.wrapping_add(*entry);
                next += count;
                *entry = next << COUNT_BITS | count;
            }
            // Use the encoded offsets as backwards cursors. Filling in
            // reverse preserves the original light order, including ties.
            for &(light, a, b) in spans.iter().rev() {
                for z in a.z..=b.z {
                    for y in a.y..=b.y {
                        for c in index(a.x, y, z)..=index(b.x, y, z) {
                            words[c] -= 1 << COUNT_BITS;
                            let at = (words[c] >> COUNT_BITS) as usize;
                            words[at] = light;
                        }
                    }
                }
            }
            return Self {
                origin: min,
                cell,
                dims,
                words,
            };
        }
    }
    /// The longest cell list.
    pub fn most_per_cell(&self) -> u32 {
        let cells = (self.dims[0] * self.dims[1] * self.dims[2]) as usize;
        self.words
            .iter()
            .take(cells)
            .map(|w| w & ((1 << COUNT_BITS) - 1))
            .max()
            .unwrap_or(0)
    }
    /// The lights listed for the cell holding `point` (for tests).
    pub fn lights_at(&self, point: Vec3) -> &[u32] {
        let c = ((point - self.origin) / self.cell).floor();
        if self.words.is_empty()
            || c.min_element() < 0.
            || c.cmpge(glam::UVec3::from(self.dims).as_vec3()).any()
        {
            return &[];
        }
        let c = c.as_uvec3();
        let entry = self.words[(c.x + self.dims[0] * (c.y + self.dims[1] * c.z)) as usize];
        let offset = (entry >> COUNT_BITS) as usize;
        &self.words[offset..offset + (entry & ((1 << COUNT_BITS) - 1)) as usize]
    }
    /// The shader's header: origin and inverse cell size, then dimensions.
    pub fn header(&self, count: usize) -> [u32; 12] {
        let o = self.origin;
        let inverse = if self.words.is_empty() {
            0.
        } else {
            1. / self.cell
        };
        [
            count as u32,
            0,
            0,
            0,
            o.x.to_bits(),
            o.y.to_bits(),
            o.z.to_bits(),
            inverse.to_bits(),
            self.dims[0],
            self.dims[1],
            self.dims[2],
            u32::from(!self.words.is_empty()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(x: f32, y: f32, z: f32, radius: f32) -> PointLight {
        PointLight {
            position_radius: [x, y, z, radius],
            color: [1.; 4],
            ..Default::default()
        }
    }

    #[test]
    fn grid_uploads_follow_reach_and_keep_the_last_valid_frame() {
        let mut cache = UploadedLights::default();
        let mut lamp = light(0., 0., 0., 1.);
        let full = Upload {
            lights: true,
            grid: true,
        };
        let unchanged = Upload {
            lights: false,
            grid: false,
        };
        let grid_only = Upload {
            lights: false,
            grid: true,
        };
        assert_eq!(cache.update(&[lamp], 0.).unwrap(), full);
        assert_eq!(cache.update(&[lamp], 0.).unwrap(), unchanged);
        lamp.color[1] = 0.25;
        lamp.cone[2] = 1.;
        assert_eq!(
            cache.update(&[lamp], 0.).unwrap(),
            Upload {
                lights: true,
                grid: false
            }
        );
        let bad = PointLight {
            cone: [f32::NAN; 4],
            ..lamp
        };
        assert!(cache.update(&[lamp, bad], 3.).is_err());
        assert_eq!(cache.update(&[lamp], 0.).unwrap(), unchanged);
        assert_eq!(cache.update(&[lamp], 2.).unwrap(), grid_only);
        lamp.position_radius[0] = 3.;
        assert_eq!(cache.update(&[lamp], 2.).unwrap(), full);
        assert_eq!(cache.update(&[], 2.).unwrap(), grid_only);
        assert_eq!(cache.update(&[], 0.).unwrap(), unchanged);
    }

    #[test]
    fn overlapping_lists_keep_input_order_across_rows_and_zero_radius_holes() {
        let lights: Vec<_> = (0..256)
            .map(|i| light(0., 0., 0., if i % 5 == 1 { 0. } else { 20. }))
            .collect();
        let grid = LightGrid::build_for_bodies(&lights, 2.);
        let expected: Vec<u32> = (0..256).filter(|i| i % 5 != 1).collect();
        for p in [Vec3::splat(-21.), Vec3::ZERO, Vec3::splat(21.)] {
            assert_eq!(grid.lights_at(p), expected);
        }
    }

    #[test]
    fn a_point_lists_every_light_that_reaches_it_and_few_that_do_not() {
        let lights: Vec<_> = (0..256)
            .map(|i| {
                light(
                    (i % 16) as f32 * 20.,
                    (i / 64) as f32 * 5.,
                    (i / 16 % 4) as f32 * 30.,
                    8.,
                )
            })
            .collect();
        let grid = LightGrid::build(&lights);
        assert!(grid.words.len() <= CAPACITY);
        let mut listed = 0;
        let mut checked = 0;
        for step in 0..4000 {
            let p = Vec3::new(
                (step * 37 % 330) as f32 - 10.,
                (step * 13 % 30) as f32 - 5.,
                (step * 53 % 110) as f32 - 10.,
            );
            let near = grid.lights_at(p);
            for (i, l) in lights.iter().enumerate() {
                let [x, y, z, r] = l.position_radius;
                if Vec3::new(x, y, z).distance(p) < r {
                    assert!(near.contains(&(i as u32)), "light {i} missing at {p}");
                }
            }
            listed += near.len();
            checked += 1;
        }
        // Each point pays for a handful of lights, not all 256.
        assert!(
            listed / checked < 16,
            "{} lights per point",
            listed / checked
        );
    }

    #[test]
    fn a_body_finds_a_lamp_within_its_own_radius_past_the_lamps() {
        let lights = [light(0., 0., 0., 10.)];
        let past = Vec3::new(20., 0., 0.);
        assert!(!LightGrid::build(&lights).lights_at(past).contains(&0));
        assert!(
            LightGrid::build_for_bodies(&lights, 15.)
                .lights_at(past)
                .contains(&0)
        );
    }

    #[test]
    fn lights_spread_far_apart_still_fit_the_buffer() {
        let lights: Vec<_> = (0..256)
            .map(|i| light(i as f32 * 400., 0., (i % 7) as f32 * 900., 60.))
            .collect();
        let grid = LightGrid::build(&lights);
        assert!(grid.words.len() <= CAPACITY);
        // Cells this coarse still list only the few lights sharing one.
        let near = grid.lights_at(Vec3::new(400., 0., 900.));
        assert!(near.contains(&1) && near.len() <= 8, "{near:?}");
        assert!(LightGrid::build(&[]).words.is_empty());
        assert!(LightGrid::build(&[light(0., 0., 0., 0.)]).words.is_empty());
    }
}
