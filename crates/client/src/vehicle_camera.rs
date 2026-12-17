//! v20's third-person camera for a vehicle's riders.
//!
//! In third person a mounted player asks its mount for the camera
//! (`Player::getCameraTransform` 0x5ab7d0 hands off to
//! `Vehicle::getCameraTransform` 0x56cc10). Blockland rewrote Torque's
//! version: with `cameraRoll` off, as on every stock vehicle, the camera
//! stays level behind the vehicle's heading instead of following the
//! driver's look, rises with its distance and looks down by `cameraTilt`.
//! In first person riders see from their eye node through the seat; the rider
//! of a player-type mount sees from its mount node ([`driver_eye`]).
use anyhow::{Result, ensure};
use bri_console::Clamp;
use glam::{Quat, Vec2, Vec3};

/// The start of the camera ray sits this far above the vehicle's box center.
const RAY_LIFT: f32 = 2.0;
/// The ray reaches a tenth past the camera so a wall just behind it eases
/// the camera in rather than popping it.
const RAY_REACH: f32 = 1.1;
/// A hit backs the camera off by this share of `1 + normal . ray`: next to
/// nothing from a wall faced head on, most of it along a grazed one.
const BACK_OFF: f32 = 0.8;
const MIN_BACK_OFF_SHARE: f32 = 0.05;
/// How far the chase camera's boom swings around the vehicle with the
/// driver's head pitch - the elevation, looking down positive: looking
/// down raises it toward the bird's view (75°), looking up lowers it
/// until the boom's own ray grounds it (-30°, the camera near the kart's
/// own height and the look no higher than its nose). The head's own
/// clamp (±90° off an orbitless camera) is wider; the boom's geometry
/// is not, and the head simply runs past it.
const CHASE_PITCH: (f32, f32) = (-30.0f32.to_radians(), 75.0f32.to_radians());

/// Where the driver's camera sits and how it looks (yaw, pitch).
///
/// `position`/`rotation` is the vehicle, `bounds_center` its shape box
/// center in vehicle space, and `pos` how far the view has slid out to
/// third person. `head` is the driver's head turn and pitch on the vehicle:
/// v20 builds the camera from the rider's head, turned by it and pitched by
/// `cameraTilt`, before levelling it. The rigid chase keeps that levelling -
/// only the turn counts - while the trailed chase lets the head's pitch
/// swing the boom up and down around the box center within [`CHASE_PITCH`],
/// the look pitching with it. `trail` is a chase camera's trailed heading
/// yaw (`VehicleCamera::lag`), or `None` for the rigid v20 chase: with it
/// the boom points along the world yaw it trails by, turned by the head's
/// turn, at a distance that never changes — through a turn the camera
/// swings round the vehicle and catches up instead of falling behind it. A
/// camera with an `orbit` swings round by both instead ([`orbit_view`]).
/// `solid` casts a ray from the first point to the second against terrain,
/// interiors and colliding bricks (mask 0x300000c), returning the hit's
/// distance and surface normal.
#[allow(clippy::too_many_arguments)]
pub fn driver_view(
    position: Vec3,
    rotation: Quat,
    bounds_center: Vec3,
    camera: &bri_vehicles::schema::VehicleCamera,
    head: Option<(f32, f32)>,
    trail: Option<f32>,
    pos: f32,
    solid: impl FnOnce(Vec3, Vec3) -> Result<Option<(f32, Vec3)>>,
) -> Result<(Vec3, f32, f32)> {
    ensure!(
        position.is_finite()
            && rotation.is_finite()
            && bounds_center.is_finite()
            && camera.max_dist.is_finite()
            && camera.max_dist > 0.0
            && camera.offset.is_finite()
            && camera.tilt.is_finite()
            && head.is_none_or(|(turn, pitch)| turn.is_finite() && pitch.is_finite())
            && trail.is_none_or(f32::is_finite)
            && pos.is_finite(),
        "Invalid vehicle camera"
    );
    if let Some(orbit) = &camera.orbit {
        return orbit_view(
            position,
            rotation,
            bounds_center,
            camera.max_dist,
            orbit,
            head.unwrap_or_default(),
            pos,
            solid,
        );
    }
    let (heading, elev) = match trail {
        // The trailed chase heading: the world yaw the camera trails,
        // turned by the head's turn. Level by construction — a vehicle
        // tipping never swings it — and the boom keeps its distance from
        // the vehicle whatever the yaw trails by. The head's pitch
        // swings the boom up and down around the box center within
        // `CHASE_PITCH` instead of levelling: looking down raises it,
        // the rigid chase never does.
        Some(trail) => {
            let (turn, pitch) = head.unwrap_or((0.0, 0.0));
            let yaw = trail + turn;
            (
                Vec3::new(yaw.sin(), 0.0, -yaw.cos()),
                (-pitch).clamped(CHASE_PITCH.0, CHASE_PITCH.1),
            )
        }
        None => {
            let local = match head.map(|(yaw, _)| yaw) {
                Some(yaw) => {
                    let pitch = -camera.tilt;
                    Vec3::new(
                        yaw.sin() * pitch.cos(),
                        pitch.sin(),
                        -yaw.cos() * pitch.cos(),
                    )
                }
                None => Vec3::NEG_Z,
            };
            // Level the eye's forward; a vehicle standing on its nose or
            // tail falls back to the roof's heading.
            let forward = rotation * local;
            let up = rotation * Vec3::Y;
            (
                Vec3::new(forward.x, 0.0, forward.z)
                    .try_normalize()
                    .or_else(|| Vec3::new(-up.x, 0.0, -up.z).try_normalize())
                    .unwrap_or(Vec3::NEG_Z),
                0.0,
            )
        }
    };
    // `cameraMinDist` is 0 on every stock vehicle (the data default).
    let center = position + rotation * bounds_center;
    let dist = camera.max_dist * pos.clamped(0.0, 1.0);
    let back = center - heading * dist;
    // The camera's height over the vehicle's origin grows with its level
    // distance from it, reaching `cameraOffset` at `cameraMaxDist`.
    let rise = Vec2::new(back.x - position.x, back.z - position.z).length() / camera.max_dist;
    let end = Vec3::new(back.x, position.y + camera.offset * rise, back.z);
    // The head's pitch swings that boom around the box center the way an
    // orbiting camera swings round its pivot: the boom's level reach and
    // its rise trade by the elevation, its length from the center never
    // changing. The ray below runs from the swung end, so walls and the
    // ground still pull the camera in.
    let (sin_e, cos_e) = elev.sin_cos();
    let rest = end.y - center.y;
    let reach = dist * cos_e - rest * sin_e;
    let end = Vec3::new(
        center.x - heading.x * reach,
        center.y + (dist * sin_e + rest * cos_e),
        center.z - heading.z * reach,
    );
    // The look keeps its shape — the heading turned down by the tilt —
    // rotated by the same elevation: looking down tilts it further down,
    // looking up raises it.
    let look = (heading * (cos_e - camera.tilt * sin_e) - Vec3::Y * (sin_e + camera.tilt * cos_e))
        .normalize();
    let (yaw, pitch) = (
        heading.x.atan2(-heading.z),
        look.y.clamped(-1.0, 1.0).asin(),
    );
    let start = center + Vec3::Y * RAY_LIFT;
    Ok((boom(start, end, solid)?, yaw, pitch))
}

/// The free-orbit camera ([`bri_vehicles::schema::CameraOrbit`]): `head`
/// (yaw, pitch) on the vehicle turns it round the pivot over the box center,
/// heading and pitch both levelled, so the vehicle tipping never swings it.
/// Looking down by the head's pitch raises it by as much, within the orbit's
/// range; it looks at the pivot.
#[allow(clippy::too_many_arguments)]
pub fn orbit_view(
    position: Vec3,
    rotation: Quat,
    bounds_center: Vec3,
    max_dist: f32,
    orbit: &bri_vehicles::schema::CameraOrbit,
    head: (f32, f32),
    pos: f32,
    solid: impl FnOnce(Vec3, Vec3) -> Result<Option<(f32, Vec3)>>,
) -> Result<(Vec3, f32, f32)> {
    let (low, high) = orbit.pitch_range();
    ensure!(
        head.0.is_finite() && head.1.is_finite() && low.is_finite() && high.is_finite(),
        "Invalid vehicle orbit"
    );
    let forward = rotation * Quat::from_rotation_y(-head.0) * Vec3::NEG_Z;
    let up = rotation * Vec3::Y;
    let heading = Vec3::new(forward.x, 0.0, forward.z)
        .try_normalize()
        .or_else(|| Vec3::new(-up.x, 0.0, -up.z).try_normalize())
        .unwrap_or(Vec3::NEG_Z);
    let elevation = (-head.1).clamped(low, high.max(low));
    let pivot = position + rotation * bounds_center + Vec3::Y * orbit.height;
    let away = -heading * elevation.cos() + Vec3::Y * elevation.sin();
    let end = pivot + away * (max_dist * pos.clamped(0.0, 1.0));
    let yaw = heading.x.atan2(-heading.z);
    Ok((boom(pivot, end, solid)?, yaw, -elevation))
}

/// The camera at `end` on a boom from `start`, pulled in by whatever
/// `solid` finds between and eased in by a wall just past it.
fn boom(
    start: Vec3,
    end: Vec3,
    solid: impl FnOnce(Vec3, Vec3) -> Result<Option<(f32, Vec3)>>,
) -> Result<Vec3> {
    let reach = end - start;
    let length = reach.length();
    if length < 0.001 {
        return Ok(end);
    }
    let direction = reach / length;
    Ok(match solid(start, start + reach * RAY_REACH)? {
        Some((distance, normal)) => {
            let back_off =
                -direction * (1.0 + normal.dot(direction)).max(MIN_BACK_OFF_SHARE) * BACK_OFF;
            if distance < length {
                start + direction * distance + back_off
            } else {
                // Only the extra tenth hit: ease in as the wall nears.
                let share =
                    (1.0 - (distance - length) / (length * (RAY_REACH - 1.0))).clamped(0.0, 1.0);
                end + back_off * share
            }
        }
        None => end,
    })
}

/// Where the rider controlling a player-type mount (horse, rowboat, cannon)
/// sees from in first person.
///
/// `Player::getCameraTransform` (0x5ab7d0) at `pos` 0, for a rider whose
/// control object is the `PlayerObjectType` (0x4000) mount it sits on: the
/// seat's mount node position plus the rider's posed `eye` node, both in the
/// mount's frame (the mount node's own rotation is not applied to the eye),
/// placed by the mount's transform. `eye` is the rider's `eye` node in its
/// own shape space, already scaled by the rider's scale. Everyone else,
/// including every rider of a vehicle (`VehicleObjectType`, 0x10000), sees
/// from their own posed `eye` node through the seat
/// (`Player::getRenderEyeTransform` 0x5aafa0).
pub fn driver_eye(position: Vec3, rotation: Quat, mount_node: Vec3, eye: Vec3) -> Vec3 {
    position + rotation * (mount_node + eye)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn the_drivers_eye_adds_the_posed_eye_to_the_mount_node_in_the_vehicle_frame() {
        let turn = Quat::from_rotation_y(FRAC_PI_2);
        let eye = driver_eye(
            Vec3::new(10.0, 1.0, 0.0),
            turn,
            Vec3::new(0.0, 0.5, -1.0),
            Vec3::new(0.0, 1.2, -0.2),
        );
        assert!(eye.distance(Vec3::new(8.8, 2.7, 0.0)) < 1e-5, "{eye}");
    }

    /// The Jeep's authored camera.
    fn jeep() -> bri_vehicles::schema::VehicleCamera {
        bri_vehicles::schema::VehicleCamera {
            max_dist: 13.0,
            offset: 7.5,
            tilt: 0.4,
            lag: 0.0,
            decay: 0.75,
            orbit: None,
        }
    }
    fn open(_: Vec3, _: Vec3) -> Result<Option<(f32, Vec3)>> {
        Ok(None)
    }

    #[test]
    fn the_camera_sits_level_behind_the_heading_and_looks_down_by_the_tilt() {
        let at = Vec3::new(10.0, 5.0, -3.0);
        let (eye, yaw, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!(eye.distance(at + Vec3::new(0.0, 7.5, 13.0)) < 1e-4, "{eye}");
        assert!(yaw.abs() < 1e-6);
        assert!((pitch - (-0.4f32).atan()).abs() < 1e-6);
    }

    #[test]
    fn pitch_and_roll_of_the_vehicle_never_tilt_the_camera() {
        let at = Vec3::new(0.0, 2.0, 0.0);
        let level = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            open,
        )
        .unwrap();
        for rotation in [
            Quat::from_rotation_x(0.6),
            Quat::from_rotation_x(-1.2),
            Quat::from_rotation_z(0.9),
            Quat::from_rotation_z(0.9) * Quat::from_rotation_x(0.3),
        ] {
            let (eye, yaw, pitch) =
                driver_view(at, rotation, Vec3::ZERO, &jeep(), None, None, 1.0, open).unwrap();
            assert!((pitch - level.2).abs() < 1e-5, "pitch {pitch}");
            // Rolling alone keeps the heading; pitching keeps it too.
            if rotation == Quat::from_rotation_x(0.6) || rotation == Quat::from_rotation_z(0.9) {
                assert!(
                    yaw.abs() < 1e-5 && eye.distance(level.0) < 1e-4,
                    "{eye} {yaw}"
                );
            }
            assert!((eye.y - (at.y + 7.5)).abs() < 1e-4, "height {eye}");
        }
    }

    #[test]
    fn the_camera_follows_the_vehicle_heading_not_the_mouse() {
        let turned = Quat::from_rotation_y(-FRAC_PI_2);
        let (eye, yaw, _) = driver_view(
            Vec3::ZERO,
            turned,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            open,
        )
        .unwrap();
        // Facing +X (yaw right), the camera is 13 back along -X.
        assert!((yaw - FRAC_PI_2).abs() < 1e-5);
        assert!(eye.distance(Vec3::new(-13.0, 7.5, 0.0)) < 1e-4, "{eye}");
    }

    #[test]
    fn free_look_swings_the_camera_around_the_vehicle() {
        let (eye, yaw, pitch) = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            Some((FRAC_PI_2, 0.0)),
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!((yaw - FRAC_PI_2).abs() < 1e-5);
        assert!(eye.distance(Vec3::new(-13.0, 7.5, 0.0)) < 1e-4, "{eye}");
        assert!(
            (pitch - (-0.4f32).atan()).abs() < 1e-6,
            "the head pitch is levelled away"
        );
    }

    /// A chase camera's heading trails the vehicle's (`VehicleCamera::lag`):
    /// through a turn the boom swings round the vehicle and catches up
    /// instead of falling behind, at a distance that never changes.
    #[test]
    fn the_trailed_chase_camera_swing_round_the_vehicle_instead_of_falling_behind() {
        let at = Vec3::new(10.0, 2.0, -3.0);
        // The vehicle has yawed 90° right (facing +X) while the camera
        // still trails the heading it came from: it sits 13 back along
        // +Z — where the trailed heading points — not behind the vehicle.
        let turned = Quat::from_rotation_y(-FRAC_PI_2);
        let (eye, yaw, _) =
            driver_view(at, turned, Vec3::ZERO, &jeep(), None, Some(0.0), 1.0, open).unwrap();
        assert!(yaw.abs() < 1e-6);
        assert!(eye.distance(at + Vec3::new(0.0, 7.5, 13.0)) < 1e-4, "{eye}");
        // The boom keeps its distance from the vehicle whatever the
        // heading trails by: round a whole turn the eye never falls
        // behind, and looks along the trailed heading.
        let reach = (13.0f32 * 13.0 + 7.5 * 7.5).sqrt();
        for trail in [0.0, FRAC_PI_2, std::f32::consts::PI, -FRAC_PI_2, 2.5] {
            let (eye, yaw, _) = driver_view(
                at,
                turned,
                Vec3::ZERO,
                &jeep(),
                None,
                Some(trail),
                1.0,
                open,
            )
            .unwrap();
            assert!((eye.distance(at) - reach).abs() < 1e-4, "{eye}");
            // The look's yaw, compared the short way round: at ±π the
            // atan2 seam flips the sign of the whole turn.
            let turn = (yaw - trail + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI)
                - std::f32::consts::PI;
            assert!(turn.abs() < 1e-5, "{yaw}");
        }
        // The head's turn swings it round the trailed heading, and the
        // head's pitch swings the boom around the box center: looking
        // down 0.3 trades the boom's reach and its rise by the
        // elevation - its length from the vehicle never changing - and
        // pitches the look down with it, past the tilt alone...
        let (eye, yaw, pitch) = driver_view(
            at,
            turned,
            Vec3::ZERO,
            &jeep(),
            Some((0.5, -0.3)),
            Some(0.3),
            1.0,
            open,
        )
        .unwrap();
        assert!((yaw - 0.8).abs() < 1e-5, "{yaw}");
        assert!((eye.distance(at) - reach).abs() < 1e-4, "{eye}");
        let (sin, cos) = (0.3f32).sin_cos();
        let heading = Vec3::new(0.8f32.sin(), 0.0, -0.8f32.cos());
        assert!(
            eye.distance(
                at - heading * (13.0 * cos - 7.5 * sin) + Vec3::Y * (13.0 * sin + 7.5 * cos)
            ) < 1e-4,
            "{eye}"
        );
        let look_down = (sin + 0.4 * cos) / (1.0f32 + 0.4 * 0.4).sqrt();
        assert!((pitch + look_down.asin()).abs() < 1e-6, "{pitch}");
        // ...and a vehicle tipping never swings it: level by construction.
        let level = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            Some(0.4),
            1.0,
            open,
        )
        .unwrap();
        for rotation in [
            Quat::from_rotation_x(0.6),
            Quat::from_rotation_z(0.9),
            Quat::from_rotation_z(0.9) * Quat::from_rotation_x(-1.2),
        ] {
            let (eye, yaw, pitch) = driver_view(
                at,
                rotation,
                Vec3::ZERO,
                &jeep(),
                None,
                Some(0.4),
                1.0,
                open,
            )
            .unwrap();
            assert!(eye.distance(level.0) < 1e-4, "{eye}");
            assert!((yaw - level.1).abs() < 1e-5, "{yaw}");
            assert!((pitch - level.2).abs() < 1e-6, "{pitch}");
        }
    }

    /// The chase camera's boom swings with the driver's head pitch within
    /// `CHASE_PITCH`: looking down raises it toward the bird's view,
    /// looking up lowers it toward the kart's own height, and the head
    /// running past the range leaves the boom holding at its edge. Its
    /// length from the vehicle never changes, and the boom's ray runs
    /// from the swung end, so the ground and walls pull it in as they
    /// always did.
    #[test]
    fn the_chase_boom_swing_clamps_with_the_heads_pitch() {
        let at = Vec3::ZERO;
        let reach = (13.0f32 * 13.0 + 7.5 * 7.5).sqrt();
        // Looking down past the range: the boom holds at 75°, high over
        // the kart and a little in front of it, the look nearly straight
        // down.
        let down = 75.0f32.to_radians();
        let (eye, _, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            Some((0.0, -down - 0.5)),
            Some(0.0),
            1.0,
            open,
        )
        .unwrap();
        let (sin, cos) = down.sin_cos();
        assert!(
            eye.distance(Vec3::new(
                0.0,
                13.0 * sin + 7.5 * cos,
                13.0 * cos - 7.5 * sin
            )) < 1e-4,
            "{eye}"
        );
        assert!((eye.distance(at) - reach).abs() < 1e-4, "{eye}");
        let look = (sin + 0.4 * cos) / (1.0f32 + 0.4 * 0.4).sqrt();
        // Near vertical the asin's slope amplifies the last bits of
        // rounding, so this one holds at 1e-4 (0.006°).
        assert!((pitch + look.asin()).abs() < 1e-4, "{pitch}");
        // Looking up past the range: the boom holds at -30°, the camera
        // at the kart's own height behind it, the look a little up.
        let up = -30.0f32.to_radians();
        let (eye, _, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            Some((0.0, 2.0)),
            Some(0.0),
            1.0,
            open,
        )
        .unwrap();
        let (sin, cos) = up.sin_cos();
        assert!(
            eye.distance(Vec3::new(
                0.0,
                13.0 * sin + 7.5 * cos,
                13.0 * cos - 7.5 * sin
            )) < 1e-4,
            "{eye}"
        );
        assert!((eye.distance(at) - reach).abs() < 1e-4, "{eye}");
        let look = (sin + 0.4 * cos) / (1.0f32 + 0.4 * 0.4).sqrt();
        assert!((pitch + look.asin()).abs() < 1e-6, "{pitch}");
    }

    #[test]
    fn the_camera_rises_as_it_slides_out() {
        let half = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            0.5,
            open,
        )
        .unwrap()
        .0;
        assert!(half.distance(Vec3::new(0.0, 3.75, 6.5)) < 1e-4, "{half}");
        let first = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            0.0,
            open,
        )
        .unwrap()
        .0;
        assert!(first.distance(Vec3::ZERO) < 1e-4);
    }

    #[test]
    fn the_box_center_moves_the_camera_but_the_rise_is_from_the_origin() {
        let center = Vec3::new(0.0, 1.5, -1.0);
        let (eye, ..) = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            center,
            &jeep(),
            None,
            None,
            1.0,
            open,
        )
        .unwrap();
        // 13 behind the center is 12 behind the origin: 12/13 of the offset.
        assert!(
            eye.distance(Vec3::new(0.0, 7.5 * 12.0 / 13.0, 12.0)) < 1e-4,
            "{eye}"
        );
    }

    #[test]
    fn a_wall_pulls_the_camera_in_and_a_wall_just_behind_eases_it() {
        let start = Vec3::new(0.0, 2.0, 0.0);
        let end = Vec3::new(0.0, 7.5, 13.0);
        let length = start.distance(end);
        let direction = (end - start) / length;
        // A wall facing the ray head on stops the camera just in front of it.
        let (eye, ..) = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            |a, b| {
                assert_eq!(a, start);
                assert!(b.distance(start + (end - start) * 1.1) < 1e-4);
                Ok(Some((length * 0.5, -direction)))
            },
        )
        .unwrap();
        let hit = start + direction * length * 0.5;
        assert!(eye.distance(hit - direction * 0.05 * 0.8) < 1e-4, "{eye}");
        // A grazed floor backs it off further.
        let (eye, ..) = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            |_, _| Ok(Some((length * 0.5, Vec3::Y))),
        )
        .unwrap();
        let share = 1.0 + Vec3::Y.dot(direction);
        assert!(eye.distance(hit - direction * share * 0.8) < 1e-4, "{eye}");
        // A wall in the tenth past the camera: halfway in, half the back-off.
        let (eye, ..) = driver_view(
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            |_, _| Ok(Some((length * 1.05, -direction))),
        )
        .unwrap();
        assert!(
            eye.distance(end - direction * 0.05 * 0.8 * 0.5) < 1e-4,
            "{eye}"
        );
    }

    fn orbiting() -> bri_vehicles::schema::VehicleCamera {
        bri_vehicles::schema::VehicleCamera {
            orbit: Some(bri_vehicles::schema::CameraOrbit {
                min_pitch: -10.0,
                max_pitch: 80.0,
                height: 1.0,
                lag: 0.0,
            }),
            ..jeep()
        }
    }

    #[test]
    fn an_orbiting_camera_swings_round_and_over_with_the_drivers_look() {
        let at = Vec3::new(0.0, 2.0, 0.0);
        let pivot = at + Vec3::Y;
        // Level, looking ahead: straight behind the pivot at its height.
        let (eye, yaw, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, 0.0)),
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!(
            eye.distance(pivot + Vec3::new(0.0, 0.0, 13.0)) < 1e-4,
            "{eye}"
        );
        assert!(yaw.abs() < 1e-6 && pitch.abs() < 1e-6);
        // Turned right a quarter: behind to the left, facing +X.
        let (eye, yaw, _) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((FRAC_PI_2, 0.0)),
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!((yaw - FRAC_PI_2).abs() < 1e-5);
        assert!(
            eye.distance(pivot + Vec3::new(-13.0, 0.0, 0.0)) < 1e-4,
            "{eye}"
        );
        // Looking down 60 degrees: 60 up over the pivot, looking down at it.
        let down = 60f32.to_radians();
        let (eye, _, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, -down)),
            None,
            1.0,
            open,
        )
        .unwrap();
        let expected = pivot + Vec3::new(0.0, down.sin(), down.cos()) * 13.0;
        assert!(eye.distance(expected) < 1e-4, "{eye}");
        assert!((pitch + down).abs() < 1e-5);
        // The range holds it: no higher than 80, no lower than -10.
        let (eye, _, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, -1.5)),
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!((pitch + 80f32.to_radians()).abs() < 1e-5, "{pitch}");
        assert!((eye.y - (pivot.y + 13.0 * 80f32.to_radians().sin())).abs() < 1e-4);
        let (_, _, pitch) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, 1.5)),
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!((pitch - 10f32.to_radians()).abs() < 1e-5, "{pitch}");
    }

    #[test]
    fn an_orbiting_camera_stays_level_and_out_of_the_ground() {
        let at = Vec3::new(0.0, 2.0, 0.0);
        // A vehicle pitched and rolled keeps the orbit level.
        let (level, ..) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, 0.1)),
            None,
            1.0,
            open,
        )
        .unwrap();
        let (tipped, ..) = driver_view(
            at,
            Quat::from_rotation_x(0.4) * Quat::from_rotation_z(0.3),
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, 0.1)),
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!((tipped.y - level.y).abs() < 1e-4, "{tipped} {level}");
        // Swung low, a rise at y 1.5 stops it short: the boom runs from
        // the pivot and the hit pulls the camera in above the ground.
        let pivot = at + Vec3::Y;
        let (eye, ..) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.0, 1.5)),
            None,
            1.0,
            |from: Vec3, to: Vec3| {
                assert!(from.distance(pivot) < 1e-5);
                let t = (from.y - 1.5) / (from.y - to.y);
                Ok((to.y < 1.5).then(|| (from.distance(to) * t, Vec3::Y)))
            },
        )
        .unwrap();
        assert!(eye.y > 1.5 && eye.z < 13.0 * 0.9, "{eye}");
        // In first person it sits at the pivot.
        let (eye, ..) = driver_view(
            at,
            Quat::IDENTITY,
            Vec3::ZERO,
            &orbiting(),
            Some((0.7, -0.5)),
            None,
            0.0,
            open,
        )
        .unwrap();
        assert!(eye.distance(pivot) < 1e-5);
    }

    #[test]
    fn a_vehicle_on_its_nose_still_has_a_heading() {
        let (eye, yaw, pitch) = driver_view(
            Vec3::ZERO,
            Quat::from_rotation_x(-FRAC_PI_2),
            Vec3::ZERO,
            &jeep(),
            None,
            None,
            1.0,
            open,
        )
        .unwrap();
        assert!(eye.is_finite() && yaw.is_finite() && pitch.is_finite());
    }

    /// Every seat of the stock vehicles and the stand-in plane, seen
    /// from the rider's posed `eye` node as v20 places it, next to the old
    /// fixed 1.6 above the seat. Run with `--ignored --nocapture` for the table.
    /// Riders and what they ride: the made-up avatar and vehicles
    /// (`crate::testing::avatar`, `bri_vehicles::testing`), or the
    /// converted v20 packs with the stand-in plane.
    struct Riders {
        assets: crate::avatar::AvatarAssets,
        definitions: Vec<bri_vehicles::schema::Definition>,
        /// Seats the definitions have at least.
        min_seats: usize,
    }
    impl Riders {
        fn synthetic() -> Result<Self> {
            let definitions = bri_vehicles::testing::definitions();
            Ok(Self {
                assets: crate::testing::avatar::assets()?,
                min_seats: definitions.iter().map(|d| d.seats.len()).sum(),
                definitions,
            })
        }
        fn content() -> Result<Self> {
            use bri_vehicles::schema::Pack;
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            // The hollowed base vehicles stub was removed 2026-12-15: the
            // definitions are the Add-Ons' merged view, plus the plane.
            let (base, extras) = crate::testing::vehicle_parts(&root.join("content"))?;
            let mut definitions = match base {
                Some(dir) => Pack::load(dir.join("vehicles.json"))?.definitions,
                None => vec![],
            };
            for (_, abs) in &extras {
                definitions.extend(Pack::load(abs.join("vehicles.json"))?.definitions);
            }
            definitions.extend(
                Pack::load(
                    root.join("crates/vehicles/tests/fixtures/stand-in-plane/assets/vehicles.json"),
                )?
                .definitions,
            );
            Ok(Self {
                assets: crate::avatar::AvatarAssets::load(&bri_package::testing::pack_dir(
                    &root.join("content"),
                    "avatar",
                ))?,
                definitions,
                min_seats: 30,
            })
        }
    }
    crate::testing::synthetic_and_content!(
        Riders: every_seats_first_person_eye_comes_from_the_posed_eye_node
    );
    fn every_seats_first_person_eye_comes_from_the_posed_eye_node(fx: &Riders) -> Result<()> {
        use crate::avatar::AvatarAnimationInput;
        use bri_vehicles::schema::SeatRole;
        let (assets, definitions) = (&fx.assets, &fx.definitions);
        assert!(fx.min_seats > 0, "the fixture has seats");
        let mut seats = 0;
        for d in definitions {
            for (index, seat) in d.seats.iter().enumerate() {
                let node = Vec3::from(seat.transform.position);
                let turn = Quat::from_array(seat.transform.rotation).normalize();
                let mut rider = bri_sim::player::PlayerState {
                    owner: 1,
                    feet: node.to_array(),
                    velocity: [0.0; 3],
                    yaw: 0.0,
                    pitch: 0.0,
                    head_yaw: 0.0,
                    grounded: true,
                    crouched: false,
                    jetting: false,
                    jump: Default::default(),
                    archetype: Default::default(),
                    scale: 1.0,
                    energy: 100.0,
                    speed_scale: 1.0,
                    walking: false,
                    jump_locked: false,
                    tick: Default::default(),
                    tether: None,
                    controller: None,
                    pass_group: 0,
                    posture: Default::default(),
                };
                rider.yaw = {
                    let forward = turn * Vec3::NEG_Z;
                    forward.x.atan2(-forward.z)
                };
                let mut body = assets.mesh(assets.package.defaults.clone())?;
                // `mountThread`: held from the first frame.
                for time in [0.0, 1.0] {
                    body.pose_with_animation(
                        assets,
                        &rider,
                        time,
                        &AvatarAnimationInput {
                            voice_talking: false,
                            mount_rotation: Some(turn),
                            sitting: seat.pose == "sit",
                            ..Default::default()
                        },
                    )?;
                }
                let eye_node = body.model_node(assets, "Eye").expect("eye node");
                let through_seat = body.world_node(assets, "Eye").expect("eye node");
                // The body sits on the mount node's full transform.
                let expected = node + turn * eye_node.w_axis.truncate();
                assert!(
                    through_seat.w_axis.truncate().distance(expected) < 1e-4,
                    "{} seat {index}",
                    d.datablock
                );
                let driver = d.seat_role(index) == SeatRole::Actor;
                let eye = if driver {
                    driver_eye(Vec3::ZERO, Quat::IDENTITY, node, eye_node.w_axis.truncate())
                } else {
                    through_seat.w_axis.truncate()
                };
                let old = node + turn * Vec3::Y * 1.6;
                println!(
                    "{:<26} seat {index} {:<11} {:<4} node {:>6.3} {:>6.3} {:>6.3}  v20 eye {:>6.3} {:>6.3} {:>6.3}  old {:>6.3} {:>6.3} {:>6.3}",
                    d.datablock,
                    format!("{:?}", d.seat_role(index)),
                    seat.pose,
                    node.x,
                    node.y,
                    node.z,
                    eye.x,
                    eye.y,
                    eye.z,
                    old.x,
                    old.y,
                    old.z,
                );
                assert!(
                    eye.is_finite() && eye.y > node.y,
                    "{} seat {index}",
                    d.datablock
                );
                seats += 1;
            }
        }
        assert!(seats >= fx.min_seats, "{seats} seats");
        Ok(())
    }
}
