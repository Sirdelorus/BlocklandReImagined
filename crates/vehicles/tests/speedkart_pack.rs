/// The SpeedKart karts the game ships must load, and every one of them
/// keeps its V21 handling: the horn on the trigger, the inverted pitch lean
/// (push the mouse away to dive) and strafe-key turn roll.
#[test]
fn the_shipped_speedkart_karts_load_with_their_v21_controls() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    assert_eq!(pack.definitions.len(), 15);
    for d in &pack.definitions {
        assert_eq!(d.pitch_force, -1000., "{} pitches the wrong way", d.id);
        assert!(d.horn_sound.is_some(), "{} has no horn sound", d.id);
        assert!(
            d.steering.strafe_roll,
            "{} does not roll into its turns",
            d.id
        );
    }
}

/// Every shipped kart's springs resist rebound: the pack's native
/// addition to the V21 Add-On's suspension. Without it Torque's
/// rebound-free damper lets a ramp-base crease launch the kart
/// airborne to pogo back up the ramp (see speedkart_traction.rs). The
/// value sits below the compression damping on purpose: the rebound
/// phase subtracts wheel load while the springs extend, and at the
/// compression damping's 900 that subtraction collapsed the springs to
/// full bottom-out under acceleration and climbing, leaving the karts
/// dead on their bumps down steep faces and through loops.
#[test]
fn the_shipped_speedkart_karts_springs_resist_rebound() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        for w in &d.wheels {
            assert_eq!(
                w.rebound_damping, 450.,
                "{}'s spring drifted off the crease-and-travel compromise",
                d.id
            );
            assert!(
                w.rebound_damping < w.damping,
                "{}'s rebound collapses the springs under climb load",
                d.id
            );
        }
    }
}

/// Every shipped kart brakes when the throttle is pulled against the way
/// it rolls: the pack's second native addition, so reversing with the
/// wheel held stops the kart and turns it instead of plowing it forward
/// through a wrong-way yaw until a rear tyre lets go (see
/// speedkart_traction.rs).
#[test]
fn the_shipped_speedkart_karts_brake_on_reversed_throttle() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert!(
            d.throttle_brakes,
            "{} plows on when the driver reverses into a turn",
            d.id
        );
    }
}

/// Every shipped kart carries the pack's handling tuning (see the
/// provenance notes in package.json and the sweeps in
/// speedkart_traction.rs): the steering lock narrows with speed so a
/// fast kart held at full lock grips instead of sliding its front tyres
/// straight; the brake pedal locks - no assist, and enough force to
/// spend the tyres' grip - after playtesting found otherwise:
/// the 0.95 floor braked like a decelerator and never locked, and
/// dropping it alone left 3200 short of the grip's edge (the wheels
/// held 92% of rolling through a 1.16 s smooth stop from 31.8 m/s,
/// against the locking pedal's 0.33 s at 12800 with spin reaching
/// 0); a third round asked the wheels to lock up sooner still (0.225 s
/// from top speed at 12800), doubling the force to 25600 - the first
/// lock lands in 0.108 s - with the drift's and the deceleration's
/// shares halving to keep every tuned torque exact; and the wing
/// presses the tyres down with the square of the ground speed so a
/// ramp landing keeps its grip. The values are the sweeps' winners,
/// not round numbers: 0.8 is the no-slide lock that keeps its
/// mid-speed bite (0.6 turned 44°/s at full lock from 19 m/s against
/// 54°/s here and 65°/s unlocked — playtested as hard to turn), 25600
/// is the force whose thirty-second is exactly the drift's swept
/// braking torque (800 = 3200 × 0.25 = 25600 × 1/32, every quotient
/// exact in binary), so the locking pedal leaves the tuned drift bit
/// for bit (pinned below), and 2 is where the kart's slip ticks
/// bottom out (4 buys nothing more).
#[test]
fn the_shipped_speedkart_karts_keep_their_tuned_handling() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert_eq!(
            d.steering.speed_lock, 0.8,
            "{}'s steering lock has drifted off the no-slide tuning",
            d.id
        );
        assert_eq!(
            d.brake_assist, 0.,
            "{} carries brake assist again - playtesting asked for v20's lock-up pedal",
            d.id
        );
        assert_eq!(
            d.brake_force, 25600.,
            "{}'s pedal no longer locks - playtesting asked for wheels that lock when it brakes",
            d.id
        );
        assert_eq!(
            d.downforce, 2.,
            "{}'s wing has drifted off the tuning",
            d.id
        );
    }
}

/// Every shipped kart skids instead of stopping when the pedal brakes
/// it above 10 m/s: the pack's third native addition. The lock alone
/// stopped the kart in 0.34 s from 31.8 m/s — "the brake
/// feels way too intense ... it should just cause the wheels to start
/// skidding, not stop the speedkart immediately basically carry the
/// inertia and momentum" — and a first cap of 1.5 stretched the stop
/// to 0.87 s without settling it, the next round finding "the breaks
/// feel too intense ... the brakes or deceleration shouldnt stop the
/// car immediately". The cap lets the pedal's braking pull with at
/// most 0.5 of a wheel's load above the floor instead of the tyre's
/// whole 6.67 circle: measured on the harness, the stop stretches to
/// 2.28 s still carrying 25.7 m/s half a second in, the wheels winding
/// down to their lock inside the quarter second (the squeal and the
/// streaks ride spin 0), 169.7° of yaw steered through the skid, and
/// the floor lifting the cap near a stop so the kart settles crisply.
/// Below 10 m/s — and for every brake but the pedal's, the reversed
/// throttle's crisp stop included — v20 bit for bit (see
/// speedkart_traction.rs).
#[test]
fn the_shipped_speedkart_karts_skid_rather_than_stop_above_their_speed() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        let skid = d.brake_skid.as_ref().unwrap_or_else(|| {
            panic!(
                "{} stops the kart in a yard again - playtesting asked \
                 for the pedal's wheels to skid and carry its momentum \
                 above their speed",
                d.id
            )
        });
        assert_eq!(
            skid.min_speed, 10.,
            "{}'s skid floor no longer matches the tuning",
            d.id
        );
        assert_eq!(
            skid.friction, 0.5,
            "{}'s skid friction no longer matches the tuning",
            d.id
        );
    }
}

/// Every shipped kart winds the pedal's wheels to their lock
/// progressively (`brake_lock_seconds` 0.5): the playtest's every
/// brake-attempt-to-drift failed under the pedal's whole demand
/// slamming every wheel to spin 0 in 0.108 s, and the ask was to lock
/// the tires up progressively - like 0.5 seconds of held pedal - to
/// force them to skid and for drifting. The wind-up's rate finishes
/// the lock in half a second from each wheel's own rolling speed:
/// measured, the first lock lands 0.583 s into a straight brake from
/// 31.8 m/s, the kart carrying 25.8 m/s half a second in and easing
/// off over 2.94 s under the skid cap; front and rear wind together
/// so the skid stays balanced, and a held turn runs the drift's
/// shrunk lateral room under the wound lock - 172.7° of yaw carrying
/// 22.7 m/s half a second in (see speedkart_traction.rs).
#[test]
fn the_shipped_speedkart_karts_lock_their_wheels_up_progressively() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert_eq!(
            d.brake_lock_seconds,
            Some(0.5),
            "{}'s pedal slams its wheels to the lock again - playtesting \
             asked for a wind-up that forces the tires to skid and drift",
            d.id
        );
    }
}

/// Every shipped kart eases off on a straight reversed throttle
/// (`throttle_brake_share` 0.05, halved with the lock's force
/// doubling so 25600 × 0.05 is the very product 12800 × 0.1 was)
/// instead of braking with the whole force: playtesting found
/// braking and decelerating conflated —
/// "braking and decelerating feel the same... braking should try to
/// lock the wheels... decelerate just tries to slow the car down
/// without wheel locking" — and measured, the reversed throttle
/// against the roll was the hardest brake in the game: 68.8 m/s²,
/// 31.8 m/s to a halt in 0.34 s and straight into reverse, the
/// momentum dead, while the pedal's locked skid was the one carrying
/// 25.7 m/s half a second in. The share backs the straight brake off
/// to a twentieth of the force: 10.0 m/s², about twice the coasting's,
/// 2.92 s off from top speed still carrying 26.8 m/s half a second
/// on, and not one wheel-tick locked or slipped. A held turn keeps
/// the whole force's crisp stop-and-turn, and the pedal never lands
/// in the share's branch (see speedkart_traction.rs).
#[test]
fn the_shipped_speedkart_karts_decelerate_on_a_straight_reversed_throttle() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert_eq!(
            d.throttle_brake_share,
            Some(0.05),
            "{}'s reversed throttle brakes the kart to a standstill \
             straight again - playtesting asked for a deceleration \
             that carries the momentum and never locks the wheels",
            d.id
        );
    }
}

/// Every shipped kart's chase camera trails its heading
/// (`camera.lag` 0.2 s): the dynamic camera the playtest asked for —
/// "more dynamic like a chase cam sort of so it follows the speedkart
/// but doesn't fall behind and stuff like GTA IV." The camera's
/// heading closes on the vehicle's by the frame's share a frame
/// instead of riding it rigidly, so through a turn the boom swings
/// round the kart and catches up while its distance never changes;
/// 0 follows the vehicle exactly, the rigid chase the stock
/// vehicles carry.
#[test]
fn the_shipped_speedkart_karts_chase_cameras_trail_their_heading() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert_eq!(
            d.camera.lag, 0.2,
            "{}'s camera no longer trails its heading - the playtest \
             asked for a chase cam that follows the kart like GTA IV's",
            d.id
        );
    }
}

/// Every shipped kart shows its skids, the drift presentation the
/// playtest asked for: the pack's squeal loops at the kart while a tyre
/// slides, the base game's own tyre emitter fires at each sliding
/// wheel's contact - the playtest asked for the tyre emitter to be the
/// skid effect, where the pack first authored a smaller puff of its own -
/// and dark streaks mark the ground beneath, their marks overlapping
/// into one streak rather than a row of dots (see the provenance notes in
/// package.json). The slide has to be real before any of it fires: the
/// pack doubles the default `min_slip` to 6.0, because at 3.0 even a tap
/// of the turn key at cruising speed fired the effect (a 0.4 s tap at
/// 15.5 m/s peaked at 4.3 with the tyres gripping) while a hard brake
/// into a drift peaks at 8 or above. All of it stays cosmetic: every
/// client derives the slide from the vehicle's presented motion, with
/// nothing riding on the wire.
#[test]
fn the_shipped_speedkart_karts_show_their_skids() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        let skid = d
            .skid
            .as_ref()
            .unwrap_or_else(|| panic!("{} does not skid at all", d.id));
        assert_eq!(
            skid.sound.as_deref(),
            Some("speedkart-karts:speedkartskidsound"),
            "{} no longer squeals with the pack's skid sound",
            d.id
        );
        assert_eq!(
            skid.emitter.as_deref(),
            Some("v20/emitter/vehicletireemitter"),
            "{} no longer sprays the base game's tyre dust at its sliding wheels",
            d.id
        );
        assert_eq!(
            (skid.min_slip, skid.full_slip),
            (6.0, 12.0),
            "{}'s skid sensitivity has drifted off the real-slides-only tuning",
            d.id
        );
        assert!(
            skid.streaks.is_some(),
            "{} no longer streaks the ground beneath it",
            d.id
        );
        let streaks = skid.streaks.as_ref().unwrap();
        assert!(
            streaks.spacing < streaks.size,
            "{}'s streak marks no longer overlap into one streak",
            d.id
        );
        skid.validate().expect("the kart's skid validates");
    }
}

/// Every shipped kart drifts when the driver brakes into a turn at
/// speed, the pack's answer to the report that the karts cannot be
/// drifted when braking (see speedkart_traction.rs): v20's brakes stop
/// the kart in under a second from top speed, below any slide's window,
/// so a braked turn is bit for bit a straight stop. Above the drift
/// speed a braking turn backs the brake's demand off to the drift's
/// brake share and shrinks the tyre's lateral room - the cornering
/// share of its friction circle - by `grip`, so the kart keeps its
/// speed in the window, slides where v20 stopped, and stays steered.
/// The brake share is 1/32 so the locking pedal's 25600 reproduces the
/// swept braking torque exactly (25600 × 1/32 = 800 = 3200 × 0.25,
/// every quotient exact in binary floating point): the drift the
/// sweeps tuned is bit for bit the drift that ships. The values are
/// the sweeps' winners, not round numbers: 0.25 is the grip that
/// slides on (440 slipping wheel-ticks through a held braking turn
/// from 31.8 m/s, where the no-drift run slipped 61 under the hang
/// pair's load transfer) while the slide stays steered - bounded at
/// 2.6°, no spin - and turns the kart 108.6° against the no-drift
/// run's 48.1°, carrying 16.3 m/s out where the brakes left 8.7. The
/// first winner's 0.3 still scrubbed the kart to 8.1 m/s, a stop in
/// play rather than a drift; 0.2 was too slack (the kart barely
/// turned, 88°, and barely braked). The floor's 16 was the sweep's
/// winner - at 20 the kart fell out of the window before the tyres
/// let go - but playtesting never slid at all: the window only opened
/// above 57 km/h, past the speeds karts corner at, so the drift waits
/// for 10 m/s now, from 22.1 m/s a held braking turn slipping 330
/// wheel-ticks through 100° of yaw where the 16 floor's slide built
/// late and short (219 ticks, 97°), and from top speed the slide
/// running 605 ticks through 172°. The tuned slide is untouched by
/// the drop: inside its window the kart never falls below 16 m/s, the
/// drift staying live throughout (the tests pin the shipping run bit
/// for bit the swept one). Braking straight, throttle turns, and
/// driving below 10 m/s stay bit for bit v20.
#[test]
fn the_shipped_speedkart_karts_drift_when_they_brake_at_speed() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        let drift = d
            .drift
            .as_ref()
            .unwrap_or_else(|| panic!("{} does not drift at all", d.id));
        assert_eq!(
            drift.min_speed, 10.,
            "{}'s drift speed has drifted off the tuning",
            d.id
        );
        assert_eq!(
            drift.grip, 0.25,
            "{}'s drift grip has drifted off the tuning",
            d.id
        );
        assert_eq!(
            drift.brake,
            Some(0.03125),
            "{}'s drift brake share no longer reproduces the swept torque at the locking pedal's force",
            d.id
        );
    }
}

/// Every shipped kart hangs longer off a jump: the pack's hang tuning.
/// `gravity_scale` 0.75 falls the kart at 0.75 of v20's gravity, so a
/// ramp launch carries 1.31 s of hang against 1.04 s at full weight,
/// and every tyre's frictions scale by 1 / 0.75 - 6.6666665 against
/// v20's 5 - to hold the friction circles at their v20 size: the wheel
/// load scales with the gravity, so uncompensated the lighter kart
/// would drift less (82.9° of yaw through the held braking turn against
/// 108.6° with the pair) and grip less. The pair costs 2 cm of ride
/// height and measures clean everywhere else: launch and landing speeds
/// within 0.3 m/s of v20's, no pogo off the ramp's lip, the drift's
/// slide and the grip turns' bite intact.
#[test]
fn the_shipped_speedkart_karts_hang_on_a_lighter_gravity() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert_eq!(
            d.gravity_scale,
            Some(0.75),
            "{}'s hang has drifted off the tuning",
            d.id
        );
        for w in &d.wheels {
            assert_eq!(
                (w.tire.static_friction, w.tire.kinetic_friction),
                (6.6666665, 6.6666665),
                "{}'s tyres no longer hold their v20-sized friction circles under the hang pair",
                d.id
            );
        }
    }
}

/// The karts keep their tyre dust on the slide: the Add-On's datablocks
/// carried a tyre emitter that sprayed at every grounded wheel while
/// the kart moved, but the playtest found the puffs read as smoke, and
/// the pack drops them - the base game's tyre emitter fires at each
/// sliding wheel's contact instead (pinned above), so the dust means a
/// slide. A datablock sprays while driving again, and the karts read as
/// smoking on straights, this guard fails.
#[test]
fn the_shipped_speedkart_karts_keep_their_tyre_dust_on_the_slide() {
    let pack = bri_vehicles::Pack::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json"
    ))
    .expect("the speedkart karts pack loads");
    for d in &pack.definitions {
        assert!(
            !d.authored.contains_key("tireemitter"),
            "{} sprays tyre dust while it drives again",
            d.id
        );
    }
}
