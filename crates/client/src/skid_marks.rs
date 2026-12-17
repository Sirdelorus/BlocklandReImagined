//! Dark tyre marks: what sliding tyres streak onto the ground beneath
//! them ([`bri_vehicles::Definition::skid`]'s `streaks`). A sliding
//! wheel stamps a disc under its contact every `spacing` units it
//! travels, marks along the segment it crossed in one frame alike, so a
//! fast slide lays one continuous streak rather than a row of dots one
//! frame apart; like the marks projectiles leave, they fade and give way
//! to newer ones as [`Decals`] fills up. Every client derives the slide
//! from the vehicle's presented motion — the same slide as the skid
//! smoke and squeal ([`skid_strength`]) — with nothing on the wire.

use glam::Vec3;
use std::collections::BTreeMap;

use crate::actor_effects::skid_strength;
use crate::decals::Decals;
use crate::vehicles::VehicleFrame;

/// The most discs one frame's slide stamps under one wheel. Travel past
/// it is not a slide but a teleport (a respawn, a portal): the wheel's
/// streak resets where it lands instead of marking the jump.
const MARKS_PER_UPDATE: f32 = 8.;

/// One wheel's last streak.
#[derive(Default)]
struct Streak {
    /// Where the wheel's last mark was stamped; None until it slides.
    last: Option<Vec3>,
}

/// The streaks under sliding wheels, by vehicle and wheel.
#[derive(Default)]
pub struct SkidMarks {
    wheels: BTreeMap<(u64, usize), Streak>,
}

impl SkidMarks {
    /// Stamp marks for the vehicles drawn now: each sliding wheel lays a
    /// disc under its contact every `spacing` units it travels, marks
    /// along the segment it crossed in one frame alike, so a fast slide
    /// stays one continuous streak instead of a row of dots one frame
    /// apart. Wheels that stop sliding — gripping, airborne, or a
    /// vehicle gone from the draw — drop their streaks, so the next
    /// slide marks at once.
    pub fn update(
        &mut self,
        vehicles: &[(u64, &bri_vehicles::Definition, &VehicleFrame)],
        decals: &mut Decals,
    ) {
        let mut seen = Vec::new();
        for (id, d, frame) in vehicles {
            let Some(streaks) = d.skid.as_ref().and_then(|skid| skid.streaks.as_ref()) else {
                continue;
            };
            if !frame.position.is_finite() || !frame.velocity.is_finite() {
                continue;
            }
            for (i, w) in d.wheels.iter().enumerate() {
                if !frame.wheel_contact.get(i).copied().unwrap_or(false) {
                    continue;
                }
                if skid_strength(d, frame, i) <= 0.0 {
                    continue;
                }
                let suspension = frame
                    .wheel_suspension
                    .get(i)
                    .copied()
                    .unwrap_or(w.rest_length);
                let at = frame.position
                    + frame.rotation * (Vec3::from(w.position) - Vec3::Y * (suspension + w.radius));
                if !at.is_finite() {
                    continue;
                }
                let key = (*id, i);
                let last = self.wheels.get(&key).and_then(|streak| streak.last);
                let marks: Vec<Vec3> = match last {
                    None => vec![at],
                    Some(last) => {
                        let delta = at - last;
                        let travelled = delta.length();
                        if travelled < streaks.spacing {
                            Vec::new()
                        } else if travelled > streaks.spacing * MARKS_PER_UPDATE {
                            // Not a slide but a teleport: reset without
                            // marking the jump.
                            self.wheels.entry(key).or_default().last = Some(at);
                            seen.push(key);
                            continue;
                        } else {
                            let steps = (travelled / streaks.spacing).floor() as usize;
                            (1..=steps)
                                .map(|k| last + delta * (streaks.spacing * k as f32 / travelled))
                                .collect()
                        }
                    }
                };
                if marks.is_empty() {
                    continue;
                }
                self.wheels.entry(key).or_default().last = Some(*marks.last().unwrap());
                seen.push(key);
                let decal = bri_weapons::Decal {
                    blend: bri_weapons::DecalBlend::Alpha,
                    // No texture: the stock soft disc, like a bullet hole.
                    texture: None,
                    surfaces: Default::default(),
                    profiles: Default::default(),
                    require_profile: false,
                    fade_seconds: None,
                    rotation_degrees: 0.0,
                    size: streaks.size,
                    color: streaks.color,
                    seconds: streaks.seconds,
                };
                for mark in &marks {
                    decals.add(None, *mark, Vec3::Y, &decal, 1.0);
                }
            }
        }
        self.wheels.retain(|key, _| seen.contains(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sliding tyres streak the ground beneath them: a mark per wheel to
    /// start, none again until the wheel has slid `spacing` past its last
    /// mark, and a fresh start once the tyre grips and slides again.
    #[test]
    fn sliding_wheels_streak_the_ground_beneath_them() {
        let mut d = bri_vehicles::testing::car();
        d.skid = Some(
            serde_json::from_value(serde_json::json!({
                "sound": "car:squeal",
                "streaks": {}
            }))
            .unwrap(),
        );
        d.skid.as_ref().unwrap().validate().unwrap();
        let wheels = d.wheels.len();
        let frame = |at: f32, velocity: glam::Vec3, grounded: bool| VehicleFrame {
            position: glam::Vec3::new(at, 0.0, 0.0),
            rotation: glam::Quat::IDENTITY,
            velocity,
            steering: 0.0,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: vec![],
            wheel_contact: vec![grounded; wheels],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
            turret_aim: [0.0; 2],
        };
        let slide = |at: f32| frame(at, glam::Vec3::new(7.5, 0.0, 20.0), true);
        let mut marks = SkidMarks::default();
        let mut decals = Decals::default();
        marks.update(&[(1, &d, &slide(0.0))], &mut decals);
        assert_eq!(decals.live_count(), wheels, "one mark per sliding wheel");
        marks.update(&[(1, &d, &slide(0.1))], &mut decals);
        assert_eq!(decals.live_count(), wheels, "0.1 is under the 0.2 spacing");
        marks.update(&[(1, &d, &slide(0.25))], &mut decals);
        assert_eq!(
            decals.live_count(),
            wheels * 2,
            "0.25 past the start stretches a new mark"
        );
        // The tyre grips: its streak drops, so the next slide marks at once.
        marks.update(
            &[(1, &d, &frame(0.25, glam::Vec3::ZERO, true))],
            &mut decals,
        );
        assert_eq!(
            decals.live_count(),
            wheels * 2,
            "a gripping tyre leaves none"
        );
        marks.update(&[(1, &d, &slide(0.0))], &mut decals);
        assert_eq!(
            decals.live_count(),
            wheels * 3,
            "a fresh slide marks at once"
        );
        // A vehicle gone from the draw drops its wheels' streaks too.
        marks.update(&[], &mut decals);
        marks.update(&[(1, &d, &slide(0.0))], &mut decals);
        assert_eq!(decals.live_count(), wheels * 4);
    }

    /// A fast slide lays a mark every `spacing` along the segment its
    /// wheel crossed in one frame — not one mark at the end of it — so
    /// the streak stays connected at speed; the stretch left over past
    /// the last whole spacing carries to the next mark, and a jump too
    /// far to be a slide resets the wheel's streak without marking.
    #[test]
    fn a_fast_slide_stamps_a_mark_every_spacing_along_its_segment() {
        let mut d = bri_vehicles::testing::car();
        d.skid = Some(
            serde_json::from_value(serde_json::json!({
                "sound": "car:squeal",
                "streaks": {}
            }))
            .unwrap(),
        );
        let wheels = d.wheels.len();
        let frame = |at: f32| VehicleFrame {
            position: glam::Vec3::new(at, 0.0, 0.0),
            rotation: glam::Quat::IDENTITY,
            velocity: glam::Vec3::new(7.5, 0.0, 20.0),
            steering: 0.0,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: vec![],
            wheel_contact: vec![true; wheels],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
            turret_aim: [0.0; 2],
        };
        let mut marks = SkidMarks::default();
        let mut decals = Decals::default();
        marks.update(&[(1, &d, &frame(0.0))], &mut decals);
        assert_eq!(decals.live_count(), wheels, "a fresh slide marks at once");
        // Half a metre in one frame at the 0.2 spacing: marks along the
        // way at 0.2 and 0.4, the last 0.1 carrying to the next mark.
        marks.update(&[(1, &d, &frame(0.5))], &mut decals);
        assert_eq!(
            decals.live_count(),
            wheels * 3,
            "the segment gets a mark every spacing"
        );
        // From the 0.4 mark, 0.6 is a whole spacing past: one more.
        marks.update(&[(1, &d, &frame(0.6))], &mut decals);
        assert_eq!(decals.live_count(), wheels * 4, "the carry marks at once");
        // A jump far past any slide — a respawn — marks nothing and
        // resets the wheel to where it landed.
        marks.update(&[(1, &d, &frame(60.0))], &mut decals);
        assert_eq!(decals.live_count(), wheels * 4, "a teleport marks nothing");
        marks.update(&[(1, &d, &frame(60.5))], &mut decals);
        assert_eq!(
            decals.live_count(),
            wheels * 6,
            "the slide resumes from where it landed"
        );
    }

    /// A kart without streaks, a tyre rolling straight, or one off the
    /// ground leaves no marks.
    #[test]
    fn gripping_straight_and_airborne_wheels_leave_no_marks() {
        let mut d = bri_vehicles::testing::car();
        let frame = |velocity: glam::Vec3, grounded: bool| VehicleFrame {
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            velocity,
            steering: 0.0,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: vec![],
            wheel_contact: vec![grounded; d.wheels.len()],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
            turret_aim: [0.0; 2],
        };
        let slide = glam::Vec3::new(7.5, 0.0, 20.0);
        let mut marks = SkidMarks::default();
        let mut decals = Decals::default();
        marks.update(&[(1, &d, &frame(slide, true))], &mut decals);
        assert_eq!(decals.live_count(), 0, "a kart without streaks leaves none");
        d.skid = Some(
            serde_json::from_value(serde_json::json!({
                "emitter": "car:skid",
                "sound": "car:squeal",
                "streaks": {}
            }))
            .unwrap(),
        );
        marks.update(
            &[(1, &d, &frame(glam::Vec3::new(0.0, 0.0, 20.0), true))],
            &mut decals,
        );
        assert_eq!(
            decals.live_count(),
            0,
            "a tyre rolling straight does not slide"
        );
        marks.update(&[(1, &d, &frame(slide, false))], &mut decals);
        assert_eq!(decals.live_count(), 0, "an airborne wheel leaves none");
        marks.update(&[(1, &d, &frame(slide, true))], &mut decals);
        assert!(
            decals.live_count() > 0,
            "a sliding wheel on the ground marks"
        );
    }
}
