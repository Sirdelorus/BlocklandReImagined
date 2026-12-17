//! The lifetime of a route is independent of the decision that requested it.
//! A new body, failed leg or edited corridor invalidates different evidence.
use super::*;

impl Brain {
    fn discard_route(&mut self) {
        self.drive_departure = None;
        self.bridge = None;
        self.plan.clear();
        self.search = None;
        self.partial_route = None;
        self.settled = false;
        self.path_stop = None;
        self.jet_leg = None;
        self.leap_leg = None;
        self.climb_since = None;
    }

    fn forget_obstruction(&mut self) {
        self.confined = None;
        self.out_of_reach = None;
        self.home_given_up = None;
        self.blocked_region = None;
    }

    pub(super) fn reset_navigation(&mut self) {
        self.discard_route();
        self.forget_obstruction();
        self.vehicle_detour = None;
    }

    pub(super) fn route_failed(&mut self) {
        self.discard_route();
        self.replans += 1;
    }

    pub(super) fn navigate_as(&mut self, body: &Body) {
        if self.path_body.as_ref() != Some(body) {
            self.reset_navigation();
            self.path_body = Some(body.clone());
            self.progress.reset();
        }
    }

    pub(super) fn set_goal(&mut self, goal: Option<Goal>) {
        if self.goal == goal {
            return;
        }
        let same_intent = self
            .goal
            .zip(goal)
            .is_some_and(|(old, new)| std::mem::discriminant(&old) == std::mem::discriminant(&new));
        let bridge = self
            .plan
            .first()
            .copied()
            .filter(|w| w.mode == Mode::Walk && w.through.is_none() && !w.jump && !w.crouch);
        self.discard_route();
        self.goal = goal;
        self.bridge = bridge;
        self.replans = 0;
        // A drifting destination is not physical headway.
        if !same_intent {
            self.progress.reset();
        }
    }

    /// Invalidate both positive and negative route evidence before choosing
    /// this tick's behaviour. Keep the intent, dated observations and stall
    /// history. A portal connects two sites without sweeping the gap.
    pub(super) fn collision_changed(&mut self, feet: Vec3, body: &Body, changes: &[(Vec3, Vec3)]) {
        if changes.is_empty() {
            return;
        }
        let touches = |(lo, hi): (Vec3, Vec3)| {
            changes
                .iter()
                .any(|&(a, b)| lo.cmple(b).all() && hi.cmpge(a).all())
        };
        let blocked = self.blocked_region.is_some_and(touches);
        if blocked {
            self.forget_obstruction();
        }
        if blocked && (self.settled || self.partial_route.is_some())
            || self
                .search
                .as_ref()
                .is_some_and(|s| touches(s.region(body)))
        {
            self.discard_route();
            return;
        }
        let half = body.width * 0.5 + crate::nav::CELL * 0.5;
        let segment = |a: Vec3, b: Vec3, top: f32| {
            touches((
                a.min(b) - Vec3::new(half, body.step, half),
                a.max(b).max(Vec3::new(a.x, top, a.z)) + Vec3::new(half, body.height, half),
            ))
        };
        let mut from = feet;
        for w in self
            .drive_departure
            .map(Waypoint::walk)
            .iter()
            .chain(&self.bridge)
            .chain(&self.plan)
        {
            let top = match w.mode {
                Mode::Jet { apex, .. } => apex,
                Mode::Leap { .. } => from.y + body.motion.apex(),
                _ if w.jump => from.y + body.motion.apex().max(body.jump),
                _ => from.y,
            };
            if segment(from, w.through.unwrap_or(w.feet), top)
                || w.through.is_some() && segment(w.feet, w.feet, w.feet.y)
            {
                self.discard_route();
                return;
            }
            from = w.feet;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::prelude::ColliderBuilder;

    #[test]
    fn a_new_lower_landing_can_reopen_an_exhausted_search() {
        check_corridor(
            Vec3::new(-3.0, 4.05, 0.0),
            Vec3::new(5.0, 1.05, 0.0),
            ColliderBuilder::cuboid(3.0, 0.5, 2.0).translation(Vec3::new(-3.0, 3.5, 0.0)),
            ColliderBuilder::cuboid(4.0, 0.5, 2.0).translation(Vec3::new(4.0, 0.5, 0.0)),
            true,
        );
    }

    #[test]
    fn a_stationary_goal_is_reconsidered_when_its_corridor_reopens() {
        check_corridor(
            Vec3::new(-5.0, 0.05, 0.0),
            Vec3::new(5.0, 0.05, 0.0),
            ColliderBuilder::cuboid(8.0, 0.5, 2.0).translation(Vec3::new(0.0, -0.5, 0.0)),
            ColliderBuilder::cuboid(0.2, 5.0, 6.0).translation(Vec3::new(0.0, 5.0, 0.0)),
            false,
        );
    }

    fn check_corridor(
        from: Vec3,
        to: Vec3,
        floor: ColliderBuilder,
        change: ColliderBuilder,
        open_when_enabled: bool,
    ) {
        let mut simulation = crate::simulation::Simulation::new(
            bri_world::World::new("Corridor".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![
                floor,
                change,
                ColliderBuilder::cuboid(1.0, 1.0, 1.0).translation(Vec3::NEG_Y * 60.0),
            ],
        )
        .unwrap();
        simulation
            .set_map_colliders(1..2, open_when_enabled)
            .unwrap();
        simulation.track_collision_changes(true);
        let mut session = Session::new(simulation);
        let bot = session.join("Walker".into(), from, true).unwrap();
        let mut body = Body::of(session.peers[&bot].player.tuning(), 1.0);
        body.drop = 4.0;
        let state = session.peers[&bot].player.state().clone();
        let mut brain = Brain::new(None, BotKind::default(), from, bot, 0);
        brain.navigate_as(&body);
        brain.goal = Some(Goal::Chase(to));
        brain.chase_feet = Some(to);
        brain.reach = (1.0, 2.0);
        session.bots.brains.insert(bot, brain);
        let plan = |s: &mut Session| {
            for tick in 1..=100 {
                for (_, nav) in &mut s.bots.navs {
                    nav.begin_tick();
                }
                s.bot_path(bot, from, &body, Default::default(), None, &state, tick);
                if s.bots.brains[&bot].search.is_none() {
                    return;
                }
            }
            panic!("corridor search did not finish");
        };
        let edit = |s: &mut Session, index, enabled| {
            s.simulation
                .set_map_colliders(index..index + 1, enabled)
                .unwrap();
            let changes = s.simulation.take_collision_changes();
            for (body, nav) in &mut s.bots.navs {
                nav.invalidate_all(&changes, body);
            }
            s.bots
                .brains
                .get_mut(&bot)
                .unwrap()
                .collision_changed(from, &body, &changes);
        };
        plan(&mut session);
        let route = session.bots.brains[&bot].plan.clone();
        assert!(route.last().unwrap().feet.distance(to) < 2.0);
        edit(&mut session, 2, false);
        assert_eq!(session.bots.brains[&bot].plan, route);
        edit(&mut session, 1, !open_when_enabled);
        assert!(session.bots.brains[&bot].plan.is_empty());
        plan(&mut session);
        assert_eq!(session.bots.brains[&bot].out_of_reach, Some(to));
        edit(&mut session, 2, true);
        assert_eq!(session.bots.brains[&bot].out_of_reach, Some(to));
        edit(&mut session, 1, open_when_enabled);
        assert_eq!(session.bots.brains[&bot].out_of_reach, None);
        plan(&mut session);
        assert!(
            session.bots.brains[&bot]
                .plan
                .last()
                .unwrap()
                .feet
                .distance(to)
                < 2.0
        );
    }
}
