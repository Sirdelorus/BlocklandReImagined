//! A single retreat and a fresh approach share the original stall clock.
//! Neither changing gear nor obtaining a new path proves progress.
use super::*;

const VEHICLE_PROGRESS: f32 = 3.0;
pub(super) const VEHICLE_STALLED: u64 = 360;
pub(super) const VEHICLE_GIVE_UP: u64 = 720;

pub(super) fn backing_up(stuck: u64) -> bool {
    stuck > VEHICLE_STALLED && stuck < VEHICLE_STALLED + 120
}

impl Brain {
    pub(super) fn drive_idle_ticks(
        &mut self,
        at: Vec3,
        toward: Option<Vec3>,
        waiting: bool,
        tick: u64,
    ) -> u64 {
        let pursuing = self.memory.is_some()
            || matches!(
                self.behaviour,
                Behaviour::Return | Behaviour::Objective | Behaviour::Explore
            );
        if waiting || !pursuing {
            self.vehicle_headway.mark(at, tick);
        } else {
            let goal = self
                .goal
                .map(|g| g.point(self.home))
                .or_else(|| toward.map(|delta| at + delta));
            // Compare both positions against the same goal. Being pushed
            // sideways or rocking back and forth cannot renew the attempt.
            self.vehicle_headway.note(at, tick, |mark, at| {
                goal.is_some_and(|goal| {
                    flat(goal - at).length() + VEHICLE_PROGRESS <= flat(goal - mark).length()
                })
            });
        }
        self.vehicle_headway.idle(tick)
    }
}

impl Session {
    pub(super) fn give_up_drive(
        &mut self,
        bot: OwnerId,
        tick: u64,
        course: bool,
        failed_launch: Option<objectives::SpentRunUp>,
    ) {
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        brain.next_interaction = tick + GIVE_UP_TICKS;
        brain.vehicle_headway.restart(tick);
        if course {
            // Leaving alone turns the very same step back into a request
            // to board. Let the planner consider other offers first.
            if let Some(run) = failed_launch {
                // Reboarding at the same lip cannot restore the run-up.
                // Use the planner's assignment failure, not a path retry.
                brain.objective.run_up_failed(tick, run);
            } else {
                brain
                    .objective
                    .navigation_failed(tick, "objective drive stalled");
            }
            brain.set_goal(None);
            self.bots.claims.release_interaction(bot);
        }
        self.bot_leave_seat(bot, Leave::Stalled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retreat_and_return_to_the_same_spot_do_not_buy_another_attempt() {
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, 1, 0);
        brain.behaviour = Behaviour::Objective;
        brain.set_goal(Some(Goal::Objective(30. * Vec3::X)));
        // A long powered-down wait is harmless. The clock starts on release.
        for tick in [0, 1000] {
            assert_eq!(brain.drive_idle_ticks(Vec3::ZERO, None, true, tick), 0);
        }
        let mut idle =
            |x: f32, tick: u64| brain.drive_idle_ticks(Vec3::X * x, None, false, 1000 + tick);
        assert!(backing_up(idle(0., 361)));
        assert!(!backing_up(idle(-5., 500)));
        assert_eq!(idle(0., 720), VEHICLE_GIVE_UP);
        assert_eq!(idle(4., 721), 0);
    }
}
