//! Local headway and overtaking for continuous road offers. A passing
//! line is a temporary steering target. The normal braking, hull, edge
//! and crew checks still run on every move.
use super::*;
use crate::reach::Handling;

/// Keep one side until the rear has cleared the slower vehicle. The
/// projected merge point also bounds how far a pass may take us.
#[derive(Clone, Copy, Debug)]
pub(in crate::session::bots) struct Pass {
    lead: VehicleId,
    axis: Vec3,
    lane: Vec3,
    merge: Vec3,
    goal: Vec3,
    blocked: bool,
    returning: bool,
}

struct Car {
    id: VehicleId,
    along: f32,
    across: f32,
    speed: f32,
    drift: f32,
    half_length: f32,
    half_width: f32,
}

impl Session {
    /// Look only in the local physics index. The shared observation for
    /// this tick is in vehicle ID order. Decline the manoeuvre altogether
    /// in a crowd rather than choosing a lane from a partial observation.
    fn lane_traffic(&self, v: &VehicleSnapshot, axis: Vec3, size: Vec3) -> Option<Vec<Car>> {
        let world = self.vehicles.world.as_ref()?;
        let at = Vec3::from(v.transform.position);
        let side = Vec3::Y.cross(axis);
        let (low, high) = self.bot_vehicle_heights(v)?;
        let a = at - axis * size.z * 5.;
        let b = at + axis * size.z * 16.;
        let margin = side.abs() * size.x * 3.;
        let mut lo = a.min(b) - margin;
        let mut hi = a.max(b) + margin;
        lo.y = low;
        hi.y = high;
        let area = Aabb::new(lo, hi);
        let tagged = |_: ColliderHandle, c: &Collider| {
            c.user_data >> 64 == crate::session::VEHICLE_TAG >> 64 && c.user_data as u64 != v.id.0
        };
        let query = self.simulation.physics.query_pipeline_with_filter(
            QueryFilter::default().exclude_sensors().predicate(&tagged),
        );
        let mut cars: Vec<Car> = Vec::new();
        for (n, (_, c)) in query.intersect_aabb_conservative(area).enumerate() {
            if n >= 16 {
                return None;
            }
            let id = VehicleId(c.user_data as u64);
            let bounds = c.compute_aabb();
            if bounds.maxs.y <= low || bounds.mins.y >= high || cars.iter().any(|o| o.id == id) {
                continue;
            }
            let objects = &self.bots.objects;
            let other = &objects[objects.binary_search_by_key(&id, |o| o.id).ok()?];
            let d = world.definition_of(id)?;
            let delta = object_centre(other, d) - at;
            let velocity = Vec3::from(other.velocity);
            let local = glam::Quat::from_array(other.transform.rotation).inverse();
            let half = (Vec3::from(d.bounds_max) - Vec3::from(d.bounds_min)) * (other.scale * 0.5);
            cars.push(Car {
                id,
                along: delta.dot(axis),
                across: delta.dot(side),
                speed: velocity.dot(axis),
                drift: velocity.dot(side),
                half_length: (local * axis).abs().dot(half),
                half_width: (local * side).abs().dot(half),
            });
        }
        Some(cars)
    }

    /// Three short straight sweeps, including the return. Require the
    /// entire width to stay on the same dry, level deck. A nearby vehicle
    /// cannot stand in for the missing shoulder under a wheel.
    fn passing_room(&self, bot: OwnerId, v: &VehicleSnapshot, size: Vec3, path: &[Vec3]) -> bool {
        let sim = &self.simulation;
        let ground = Ground {
            physics: &sim.physics,
            terrain: &|o, d, r| sim.terrain_ray(o, d, r),
            passages: sim.passages(),
            waters: &[],
            bodies: &[],
            motions: &[],
            solid: &crate::nav::all_solid,
        };
        let at = Vec3::from(v.transform.position);
        let heading =
            flat(glam::Quat::from_array(v.transform.rotation) * Vec3::NEG_Z).normalize_or_zero();
        let floor = |p: Vec3| {
            ground
                .ray(p + Vec3::Y * size.y, Vec3::NEG_Y, size.y * 2. + size.z)
                .filter(|(_, normal)| normal.y >= DRIVE_FLOOR_COS)
                .map(|(depth, _)| p.y + size.y - depth)
        };
        let Some(y) = floor(at) else {
            return false;
        };
        let liquids = sim.liquids();
        let margin = size.x * 0.5;
        let (lo, hi) = path
            .iter()
            .fold((at, at), |(lo, hi), &p| (lo.min(p), hi.max(p)));
        let waters: Vec<_> = liquids
            .iter()
            .filter(|w| {
                w.repeat_period.is_some()
                    || (w.max[0] > lo.x - margin
                        && w.min[0] < hi.x + margin
                        && w.max[2] > lo.z - margin
                        && w.min[2] < hi.z + margin)
            })
            .collect();
        let mut from = at;
        for &to in path {
            let delta = to - from;
            let Some(way) = delta.try_normalize() else {
                continue;
            };
            let samples = (delta.length() / (size.z * 0.5)).ceil() as usize;
            let turn = glam::Quat::from_rotation_arc(heading, way);
            if samples > 32
                || !self.bot_hull_clear(bot, v, (from - at, turn), delta, 1., Sweep::Clear)
            {
                return false;
            }
            let side = Vec3::Y.cross(way) * (size.x * 0.5);
            for i in 0..=samples {
                let centre = from + delta * (i as f32 / samples as f32);
                for p in [centre - side, centre, centre + side] {
                    let Some(h) = floor(p) else {
                        return false;
                    };
                    if (h - y).abs() > crate::nav::HINT_BAND
                        || waters
                            .iter()
                            .any(|w| w.coverage([p.x, h, p.z], size.y) > 0.)
                    {
                        return false;
                    }
                }
            }
            from = to;
        }
        !self.bot_vehicle_edge(v, from, from - at)
    }

    pub(super) fn bot_traffic(
        &self,
        bot: OwnerId,
        v: &VehicleSnapshot,
        toward: Option<Vec3>,
        road: Option<(Vec3, Vec3)>,
        handling: &Handling,
        style: f32,
    ) -> (Option<Vec3>, f32, Option<Pass>) {
        let normal = (toward, f32::INFINITY, None);
        if self.bots.objects.len() < 2 && self.bots.brains[&bot].traffic_pass.is_none() {
            return normal;
        }
        let (Some(desired), Some((point, exit))) = (toward, road) else {
            return normal;
        };
        let Some(d) = self
            .vehicles
            .world
            .as_ref()
            .and_then(|w| w.definition_of(v.id))
        else {
            return normal;
        };
        let at = Vec3::from(v.transform.position);
        let size = (Vec3::from(d.bounds_max) - Vec3::from(d.bounds_min)) * v.scale;
        let brain = &self.bots.brains[&bot];
        let passing = brain.traffic_pass.filter(|p| p.goal == point);
        let axis = passing.map_or_else(|| desired.normalize_or_zero(), |p| p.axis);
        let side = Vec3::Y.cross(axis);
        let speed = Vec3::from(v.velocity).dot(axis);
        let heading = glam::Quat::from_array(v.transform.rotation) * Vec3::NEG_Z;
        let hold = passing.map_or(normal, |p| (Some(axis * size.z), 0., Some(p)));
        if (passing.is_none() && speed <= STOPPED_SPEED)
            || heading.dot(axis) < 0.85
            || size.min_element() <= 0.
            || !v.wheel_contact.iter().any(|c| *c)
            || brain.edge_stop
        {
            return hold;
        }
        let Some(cars) = self.lane_traffic(v, axis, size) else {
            return hold;
        };
        let nose = -d.bounds_min[2] * v.scale;
        let gap = |c: &Car| c.along - c.half_length - nose;
        let leader = cars
            .iter()
            // A car alongside on a converging line is not our leader.
            // The ordinary rolling sweep still handles crossing conflicts.
            .filter(|c| gap(c) > 0. && c.across.abs() < size.x * 0.5 + c.half_width)
            .min_by(|a, b| gap(a).total_cmp(&gap(b)).then(a.id.cmp(&b.id)));
        // Match speed with half a chassis and a reaction interval in
        // hand. A faster car pulling away needs no extra brake input.
        let limit = leader
            .filter(|c| c.speed < speed && c.drift.abs() < size.x * 0.5)
            .map_or(f32::INFINITY, |c| {
                let reserve = size.z * 0.5 + c.speed.max(0.) * (0.55 - style * 0.1);
                (c.speed.max(0.) + gap(c) - reserve).max(0.)
            });
        let follow = (toward, limit, None);
        let change = size.z * 2.;
        let check = super::super::cadence::beat(
            bot,
            super::super::cadence::salt::DRIVING,
            self.simulation.state().tick,
            12,
        );
        let open = |p: Pass| {
            let end = (p.merge - at).dot(axis);
            let shift = (p.lane - at).dot(side);
            let back = (p.merge - at).dot(side);
            let time = end
                / speed
                    .max(handling.manoeuvre_speed(size.x * 0.5))
                    .max(STOPPED_SPEED);
            // Include traffic converging on either the passing lane or
            // the return, even if the hull sweep is currently clear.
            if cars.iter().any(|c| {
                let ahead = c.along + c.speed * time;
                let across = c.across + c.drift * time;
                let room = c.half_width + size.x * 0.5;
                c.id != p.lead
                    && c.along.min(ahead) - c.half_length < end
                    && c.along.max(ahead) + c.half_length > -size.z
                    && c.across.min(across) < shift.max(back) + room
                    && c.across.max(across) > shift.min(back) - room
            }) {
                return false;
            }
            let merge = at + flat(p.merge - at);
            if p.returning {
                return self.passing_room(bot, v, size, &[merge]);
            }
            let run = (end - change).max(0.);
            let lane = at + side * shift;
            self.passing_room(
                bot,
                v,
                size,
                &[lane + axis * change.min(run), lane + axis * run, merge],
            )
        };
        let steer = |p: Pass| {
            let offset = (p.lane - at).dot(side);
            (Some(axis * (change * 0.75) + side * offset), limit, Some(p))
        };
        if let Some(mut p) = passing {
            let other = cars.iter().find(|c| c.id == p.lead);
            let left = (p.merge - at).dot(axis);
            let returning = other.is_none_or(|c| c.along + c.half_length < -size.z);
            if left <= size.z * 0.5 {
                return if p.returning && returning && !p.blocked {
                    follow
                } else {
                    hold
                };
            }
            // Do not turn back across the other driver's nose.
            if check || returning != p.returning {
                p.returning = returning;
                p.blocked = !open(p);
            }
            if p.blocked || !returning && left <= change {
                // With another car alongside, slow in our own lane.
                // Steering across its nose to abort would cut it off.
                if other.is_some_and(|c| gap(c) > size.z) {
                    return follow;
                }
                return (Some(axis * change), 0., Some(p));
            }
            if returning {
                // Look through the merge. Aiming at a single close point
                // carries lateral momentum straight across the home lane.
                let across = (p.merge - at).dot(side);
                let drift = Vec3::from(v.velocity).dot(side);
                let return_line = axis * left.max(change) + side * (across - drift * 0.35);
                return (Some(return_line), limit, Some(p));
            }
            return steer(p);
        }
        let Some(lead) = leader else {
            return follow;
        };
        // Project the slower driver's motion until our rear is clear.
        // Reserve a full lane change at both ends of the straight and
        // never commit through the next direction or a bend.
        if !check
            || heading.dot(axis) < 0.98
            || flat(exit - point).normalize_or_zero().dot(axis) < 0.98
            || lead.speed <= STOPPED_SPEED
            || lead.speed > speed * (0.65 + style * 0.1)
            || gap(lead) < change
            || gap(lead) > size.z * 5.
        {
            return follow;
        }
        let time = (lead.along + lead.half_length + size.z) / (speed - lead.speed);
        // Allow a chassis length for speed lost during the lane change.
        let run = time * speed + size.z;
        let end = run + change;
        if end + handling.stopping(speed) > (point - at).dot(axis)
            || end > size.z * 12.
            || lead.drift.abs() * time > size.x * 0.5
        {
            return follow;
        }
        let merge = at + axis * end;
        let preferred = if lead.across > 0. { -1. } else { 1. };
        for sign in [preferred, -preferred] {
            let shift = lead.across + sign * (lead.half_width + size.x * 1.25);
            let pass = Pass {
                lead: lead.id,
                axis,
                lane: at + side * shift,
                merge,
                goal: point,
                blocked: false,
                returning: false,
            };
            if open(pass) {
                return steer(pass);
            }
        }
        follow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bri_vehicles::testing::CAR;

    fn street(half_width: f32, wall: bool, cars: &[(Vec3, f32)]) -> (Session, OwnerId) {
        road_with_speed(half_width, wall, 14., cars)
    }

    fn road_with_speed(
        half_width: f32,
        wall: bool,
        speed: f32,
        cars: &[(Vec3, f32)],
    ) -> (Session, OwnerId) {
        let mut solids =
            vec![ColliderBuilder::cuboid(half_width, 0.5, 120.).translation(Vec3::NEG_Y * 0.5)];
        if wall {
            solids.push(ColliderBuilder::cuboid(0.5, 1., 3.).translation(Vec3::new(-4., 1., -20.)));
        }
        let sim = crate::simulation::Simulation::new(
            bri_world::World::new("Road".into(), "fixture".into(), vec![[1.; 4]]),
            crate::testing::definitions(),
            solids,
        )
        .unwrap();
        let mut s = Session::new(sim);
        s.set_vehicle_pack(bri_vehicles::testing::pack(), vec![])
            .unwrap();
        let bot = s.join("Driver".into(), Vec3::X * 20., true).unwrap();
        s.bots.brains.insert(
            bot,
            Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0),
        );
        let w = s.vehicles.world.as_mut().unwrap();
        let physics = &mut s.simulation.physics;
        for (n, (at, speed)) in std::iter::once((Vec3::ZERO, speed))
            .chain(cars.iter().copied())
            .enumerate()
        {
            let id = VehicleId(n as u64 + 1);
            w.spawn(
                physics,
                bri_vehicles::Spawn {
                    id,
                    owner: bri_vehicles::OwnerId(bot),
                    definition: CAR.into(),
                    transform: bri_vehicles::Transform {
                        position: at.to_array(),
                        ..Default::default()
                    },
                    spawn_id: None,
                    respawn_ticks: None,
                    scale: 1.,
                },
            )
            .unwrap();
            for h in w.colliders_of(physics, id) {
                physics.colliders[h].user_data = crate::session::VEHICLE_TAG | u128::from(id.0);
            }
            w.set_velocity(physics, id, [0., 0., -speed]).unwrap();
        }
        physics.step();
        w.pre_step(physics, &[]).unwrap();
        physics.step();
        w.post_step(physics).unwrap();
        s.observe_bot_objects();
        assert!(s.bots.objects[0].wheel_contact.iter().any(|c| *c));
        let tick = (0..24)
            .find(|&t| {
                crate::session::bots::cadence::beat(
                    bot,
                    crate::session::bots::cadence::salt::DRIVING,
                    t,
                    12,
                )
            })
            .unwrap();
        s.simulation.set_tick(tick);
        (s, bot)
    }

    fn drive(s: &Session, bot: OwnerId, exit: Vec3) -> (Option<Vec3>, f32, Option<Pass>) {
        let car = &s.bots.objects[0];
        let world = s.vehicles.world.as_ref().unwrap();
        let h = Handling::of(world, world.definition_of(car.id).unwrap(), 1.).unwrap();
        let point = Vec3::NEG_Z * 100.;
        s.bot_traffic(bot, car, Some(point), Some((point, point + exit)), &h, 0.)
    }

    #[test]
    fn passes_a_moving_driver_and_returns_to_the_road_line() {
        const WIDTH: f32 = 9.;
        let (mut s, bot) = road_with_speed(WIDTH, false, 0., &[(Vec3::NEG_Z * 24., 0.)]);
        // Settle the just-spawned chassis on the springs before boarding.
        for _ in 0..240 {
            s.vehicle_pre_step().unwrap();
            s.step_physics().unwrap();
            s.vehicle_post_step().unwrap();
        }
        let beside = Vec3::new(-2.5, 0.05, 0.);
        s.peers
            .get_mut(&bot)
            .unwrap()
            .player
            .teleport(&mut s.simulation.physics, beside, 0.)
            .unwrap();
        let slow = s.join("Lead".into(), beside - Vec3::Z * 24., true).unwrap();
        s.board_vehicle(bot, 1, 0).unwrap();
        s.board_vehicle(slow, 2, 0).unwrap();
        let point = Vec3::NEG_Z * 100.;
        let mut road = objectives::View::locomotion(point, point);
        road.drive = Some((1, 0));
        road.exit = Some(Vec3::NEG_Z * 115.);
        s.bots.brains.get_mut(&bot).unwrap().behaviour = Behaviour::Objective;
        let world = s.vehicles.world.as_ref().unwrap();
        let [a, b] = [1, 2].map(|id| world.colliders_of(&s.simulation.physics, VehicleId(id))[0]);
        let mut passed = false;
        for tick in 0..1200 {
            s.simulation.set_tick(tick);
            s.observe_bot_objects();
            let [car, lead] = [&s.bots.objects[0], &s.bots.objects[1]];
            let [x, _, z] = car.transform.position;
            let lead_speed = -lead.velocity[2];
            let physics = &s.simulation.physics;
            let bounds = physics.colliders[a].compute_aabb();
            assert!(
                bounds.mins.x > -WIDTH
                    && bounds.maxs.x < WIDTH
                    && car.wheel_contact.iter().any(|c| *c),
                "tick {tick}, at {:?}, wheels {:?}",
                car.transform.position,
                car.wheel_contact
            );
            assert!(
                !physics
                    .contact_pair(a, b)
                    .is_some_and(|p| p.has_any_active_contact()),
                "contact at {x}, {z}"
            );
            assert_eq!(s.mounted(bot), Some((1, 0)));
            assert_eq!(s.mounted(slow), Some((2, 0)));
            if (z - lead.transform.position[2]).abs() < 1. {
                assert!(lead_speed > 1. && x.abs() > 2.4, "alongside at {x}, {z}");
                passed = true;
            }
            if z < -85. {
                assert!(
                    passed && z < lead.transform.position[2] - 5. && x.abs() < 1.,
                    "failed to rejoin at {x}, {z}"
                );
                return;
            }
            let input = s
                .bot_seated_input(
                    bot,
                    MoveInput::default(),
                    Some(Waypoint::walk(point)),
                    Behaviour::Objective,
                    s.simulation.state().tick,
                    Some(road),
                )
                .unwrap();
            let pace = MoveInput {
                forward: if lead_speed < 4. { 0.25 } else { 0. },
                jump: lead_speed > 5.,
                ..Default::default()
            };
            for (owner, movement) in [(bot, input), (slow, pace)] {
                let peer = s.peers.get_mut(&owner).unwrap();
                peer.input = movement;
                peer.player.hold(&mut s.simulation.physics);
                s.vehicle_input(owner, movement).unwrap();
            }
            s.vehicle_pre_step().unwrap();
            s.step_physics().unwrap();
            s.vehicle_post_step().unwrap();
        }
        panic!(
            "overtake stalled at {:?}, passed={passed}",
            s.bots.objects[0].transform.position
        );
    }

    #[test]
    fn closing_speed_matters_and_the_next_lane_and_bridge_are_separate() {
        let (s, bot) = street(10., false, &[(Vec3::new(2.9, 0., -3.), 3.)]);
        assert!(drive(&s, bot, Vec3::NEG_Z).1.is_infinite(), "alongside");
        let (mut s, bot) = street(
            10.,
            false,
            &[
                (Vec3::NEG_Z * 10., 4.),
                (Vec3::new(3., 0., -6.), 0.),
                (Vec3::new(0., 10., -6.), 0.),
            ],
        );
        let (aim, limit, pass) = drive(&s, bot, Vec3::NEG_Z);
        assert!(limit > 4. && limit < 14. && pass.is_none());
        assert_eq!(aim.unwrap().x, 0.);
        s.vehicles
            .world
            .as_mut()
            .unwrap()
            .set_velocity(&mut s.simulation.physics, VehicleId(2), [0., 0., -18.])
            .unwrap();
        s.observe_bot_objects();
        assert!(drive(&s, bot, Vec3::NEG_Z).1.is_infinite());
    }

    #[test]
    fn a_pass_needs_a_straight_with_a_supported_clear_shoulder() {
        let lead = (Vec3::NEG_Z * 18., 4.);
        let (s, bot) = street(10., true, &[lead]);
        let (aim, _, pass) = drive(&s, bot, Vec3::NEG_Z);
        assert!(pass.is_some() && aim.unwrap().x > 0., "wall on the left");
        assert!(drive(&s, bot, Vec3::X).2.is_none(), "bend ahead");
        let (s, bot) = street(5., false, &[lead]);
        assert!(
            drive(&s, bot, Vec3::NEG_Z).2.is_none(),
            "outer wheels over the edge"
        );
        let fast = (Vec3::new(4., 0., 15.), 25.);
        let (mut s, bot) = street(10., true, &[lead, fast]);
        assert!(
            drive(&s, bot, Vec3::NEG_Z).2.is_none(),
            "overtaken on the right"
        );
        s.bots.brains.get_mut(&bot).unwrap().traffic_pass = pass;
        assert!(
            drive(&s, bot, Vec3::NEG_Z).2.is_none(),
            "a previously clear lane closed"
        );
    }
}
