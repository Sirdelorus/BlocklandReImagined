//! Work backwards from upcoming bends using the vehicle's measured
//! braking curve. Extra directions affect pace only, never progress.
use super::*;
use crate::reach::Handling;

pub(super) fn bend_limit(
    handling: &Handling,
    length: f32,
    style: f32,
    at: Vec3,
    point: Vec3,
    exit: Vec3,
    beyond: &[Option<Vec3>],
) -> f32 {
    let mut approach = flat(point - at);
    let mut distance = approach.length();
    let mut corner = point;
    let mut limit = f32::INFINITY;
    for next in std::iter::once(exit).chain(beyond.iter().flatten().copied()) {
        let out = flat(next - corner);
        let bend = out.normalize_or_zero().dot(approach.normalize_or_zero());
        // Same circular approximation at each direction. Reserve the
        // measured braking distance now, even for two short linked bends.
        let radius = length * 2.25 / (2. * (1. - bend)).max(0.001).sqrt();
        let speed = handling
            .arc_speed(radius)
            .min(handling.stopping_speed(radius))
            .max(handling.stopping_speed(handling.tightest));
        let entry = (distance - length * (2. + style)).max(0.);
        limit = limit.min(handling.stopping_speed(entry + handling.stopping(speed)));
        distance += out.length();
        if distance > handling.stopping(handling.top) + 3. * length {
            break;
        }
        corner = next;
        approach = out;
    }
    limit
}

/// A suggested approach pace can be reused briefly. World, vehicle,
/// obstacle and wheel checks at the actual edge are always live.
#[derive(Clone, Copy, Debug)]
pub(in crate::session::bots) struct RunUp {
    pub(super) lip: Vec3,
    pub(super) end: Vec3,
    pub(super) measured: u64,
    pub(super) target: Option<f32>,
    pub(super) missed_speed: bool,
}

impl Session {
    /// Locate the near end of the connected receiving surface. Estimate
    /// the speed to reach a whole chassis onto it using the same gravity
    /// and grade as the flight check. This estimate never permits a jump.
    pub(super) fn launch_pace(
        &self,
        lip: Vec3,
        end: Vec3,
        length: f32,
        gravity: f32,
        handling: &Handling,
    ) -> Option<f32> {
        let road = flat(end - lip);
        let axis = road.try_normalize()?;
        let half = length * 0.5;
        if half <= 0. || gravity <= 0. || road.length() > 64. * half {
            return None;
        }
        let grade = self.approach_grade(lip, axis, length)?;
        if grade < 0. {
            return None;
        }
        let mut y = end.y;
        let mut distance = road.length();
        let mut near = distance;
        for _ in 0..64 {
            let p = lip + axis * distance;
            let Some(depth) = self.world_ray(Vec3::new(p.x, y + half, p.z), Vec3::NEG_Y, length)
            else {
                break;
            };
            y += half - depth;
            near = distance;
            distance -= half;
            if distance <= half {
                return None;
            }
        }
        let land = near + length;
        let drop = lip.y + grade * land - y;
        if drop <= 0. || land >= road.length() {
            return None;
        }
        let speed = land * (gravity * (1. + grade * grade) / (2. * drop)).sqrt();
        (speed <= handling.top && land + handling.stopping(speed) + half < road.length())
            .then_some(speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_short_straight_does_not_hide_the_turn_after_it() {
        let vehicle = crate::reach::test_car(|_| {});
        let h = Handling::measure(&vehicle, 1.).unwrap();
        let length = vehicle.bounds_max[2] - vehicle.bounds_min[2];
        let exit = Vec3::X * length * 2.;
        let limit = |after: &[Option<Vec3>]| {
            bend_limit(&h, length, 0., Vec3::ZERO, Vec3::X * length, exit, after)
        };
        let approach = limit(&[]);
        let tight = limit(&[Some(exit + 10. * Vec3::Z)]);
        assert!(tight < approach);
        assert_eq!(limit(&[Some(exit + 10. * Vec3::X)]), approach);
    }
}
