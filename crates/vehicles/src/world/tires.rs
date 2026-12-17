//! Torque's `WheeledVehicle` wheels, which blocklandv20.exe keeps from stock
//! Torque (`extendWheels`, `updateForces` 0x574490): each wheel is a ray
//! from its hub down the spring and tyre, a spring pushing up by how far it
//! is compressed, and a tyre that is itself a spring sideways and lengthways.
//! The tyre stretches as the ground slides under it and pulls the vehicle
//! with that stretch, inside a friction circle of its load. So a tyre gives
//! a little before it grips and slides once it is pushed past its grip:
//! v20's Tank pivots almost on the spot at full lock because its rear
//! tyres, steering the other way, slide round instead of holding a line.
use super::*;
use bri_console::Clamp;

/// One wheel as `WheeledVehicle::Wheel` keeps it between ticks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WheelState {
    /// Spring extension: 0 fully compressed, 1 fully extended.
    pub extension: f32,
    /// On the ground at the last update (`surface.contact`).
    pub contact: bool,
    /// Rolled angle, radians, forward positive (`apos`).
    pub rotation: f32,
    /// While the brake pedal was held and the wheel was braking, the
    /// lateral force the friction circle actually let through. Stored so
    /// the release can ease cornering back up from it instead of
    /// snapping to full the instant the pedal comes up.
    #[serde(default)]
    pub brake_release_from: f32,
    /// 0 at the tick the brake pedal is released while the wheel is still
    /// sliding, ramping to 1 over about four ticks. Multiplies the gap
    /// between the brake-limited lateral force and full demand, so the
    /// kart turns in smoothly instead of twitching — trail braking stays
    /// a skill, not a one-tick snap.
    #[serde(default)]
    pub brake_release_ease: f32,
    pub tire: TireState,
}
impl Default for WheelState {
    fn default() -> Self {
        Self {
            extension: 1.,
            contact: false,
            rotation: 0.,
            brake_release_from: 0.,
            brake_release_ease: 0.,
            tire: TireState::default(),
        }
    }
}
/// A tyre's motion state, which the next tick's forces start from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TireState {
    /// `avel`: the wheel's spin, rad/s, rolling forward positive.
    pub spin: f32,
    /// `Dx`, `Dy`: how far the tyre is stretched sideways and lengthways.
    pub lateral: f32,
    pub longitudinal: f32,
    /// Past its grip at the last update: kinetic friction holds it.
    pub slipping: bool,
    /// The brake pedal wound this wheel into a slide at the last update:
    /// its [`brake_skid`](crate::schema::Definition)'s soft pull carries
    /// past letting go of the pedal, and the same definition's
    /// `brake_lock_seconds` unwind turns the wound wheel back up to its
    /// rolling speed at the rate the lock wound it down — until the tyre rolls again, its own
    /// pull back within the cap's softness — so a skid's release hands
    /// the force back gently instead of slamming the friction circle's
    /// whole grip into the momentum the skid was carrying, and the kart
    /// stops steering on locked tyres. Older checkpoints restore it
    /// false.
    #[serde(default)]
    pub pedal_skid: bool,
}
impl TireState {
    pub fn is_finite(&self) -> bool {
        self.spin.is_finite() && self.lateral.is_finite() && self.longitudinal.is_finite()
    }
}
/// What the driver asks of the wheels this tick.
pub(super) struct Drive {
    /// `mSteering.x`, radians up to `maxSteeringAngle`, right positive.
    pub steering: f32,
    pub throttle: f32,
    pub braking: bool,
    /// The brake pedal itself, apart from a reversed throttle's brake
    /// under `throttle_brakes`: `brake_assist` floors the pedal only.
    pub brake_pedal: bool,
    pub jetting: bool,
    /// Whether each tyre force wakes the body (a driven vehicle) or
    /// leaves Rapier's sleep timer alone (an empty one).
    pub(super) wake: bool,
}
/// The wheel opposite each one (`WheeledVehicleData::preload`): level with
/// it front to back on the other side, for the anti-sway spring.
pub(super) fn opposites(d: &Definition) -> Vec<Option<usize>> {
    d.wheels
        .iter()
        .enumerate()
        .map(|(i, w)| {
            d.wheels.iter().enumerate().position(|(j, o)| {
                j != i
                    && (o.position[2] - w.position[2]).abs() < 0.1
                    && (o.position[0] + w.position[0]).abs() < 0.1
            })
        })
        .collect()
}
struct Surface {
    normal: Vec3,
    point: Vec3,
    /// What the ground under the wheel is worth as a share of the tyre's
    /// friction (`Definition::surface_grip`): 1 is v20's whole circle.
    share: f32,
}
/// What a wheel ray meets: how far along it ran, that surface's normal
/// as seen from the body's side, and the hit's collider and triangle —
/// what the surface kind under the wheel is named on
/// ([`SurfaceResolver`]).
#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    pub distance: f32,
    pub normal: Vec3,
    pub collider: ColliderHandle,
    pub triangle: u32,
}
/// `WheeledVehicle::extendWheels` then the wheel half of `updateForces`:
/// finds each wheel's ground, adds the spring and tyre forces to the body
/// and advances the wheels' spin and tyre stretch by `dt`.
/// The openings (portals) near a vehicle, for its wheel rays: a wheel whose
/// ray goes in through one meets the ground beyond its partner.
#[derive(Default)]
pub(super) struct Through {
    pub openings: bri_content::passage::Passages,
}
impl Through {
    /// A ray from the hub's mount at `start` along `direction` for
    /// `length`, as from the body's middle at `from`: through any opening
    /// between the middle and the mount, and then any it goes in by. What
    /// it meets ([`Hit`]): the distance, that surface's normal as seen
    /// from the body's side, and the hit's collider and triangle.
    pub fn cast(
        &self,
        q: &QueryPipeline,
        from: Vec3,
        start: Vec3,
        direction: Vec3,
        length: f32,
    ) -> Option<Hit> {
        if self.openings.list.is_empty() {
            return q
                .cast_ray_and_get_normal(&Ray::new(start, direction), length, true)
                .map(|(collider, hit)| Hit {
                    distance: hit.time_of_impact,
                    normal: hit.normal,
                    collider,
                    triangle: hit.subshape,
                });
        }
        // A mount already past an opening's plane is beyond the partner.
        let (start, before) = self.openings.travel(from, start);
        let before = before.unwrap_or(glam::Affine3A::IDENTITY);
        let direction = before.transform_vector3(direction);
        self.openings
            .cast(start, direction, length, |leg| {
                Ok::<_, ()>(
                    q.cast_ray_and_get_normal(&Ray::new(leg.from, leg.direction), leg.length, true)
                        .map(|(collider, hit)| Hit {
                            distance: leg.start + hit.time_of_impact,
                            normal: hit.normal,
                            collider,
                            triangle: hit.subshape,
                        }),
                )
            })
            .ok()
            .flatten()
            .map(|(hit, leg)| {
                let back = (leg.carry * before).inverse();
                Hit {
                    normal: back.transform_vector3(hit.normal),
                    ..hit
                }
            })
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn update(
    world: &mut PhysicsWorld,
    body: RigidBodyHandle,
    d: &Definition,
    scale: f32,
    wheels: &mut [WheelState],
    drive: Drive,
    dt: f32,
    through: &Through,
    resolver: Option<&dyn SurfaceResolver>,
) {
    let wake = drive.wake;
    let (origin, rotation, middle) = {
        let b = &world.bodies[body];
        (b.translation(), *b.rotation(), b.center_of_mass())
    };
    let right = rotation * Vec3::X;
    let forward = rotation * -Vec3::Z;
    let up = rotation * Vec3::Y;
    let mount = |w: &Wheel| origin + rotation * (Vec3::from_array(w.position) * scale);
    // The ray runs from the hub's mount down the whole spring and tyre; a
    // hit within the tyre's radius of the mount compresses it fully.
    let surfaces: Vec<Option<Surface>> = {
        // Through an opening too, the rays meet what the body itself meets.
        let groups = world.bodies[body]
            .colliders()
            .first()
            .map_or(InteractionGroups::all(), |c| {
                world.colliders[*c].collision_groups()
            });
        let q = world.query_pipeline_with_filter(
            QueryFilter::default()
                .exclude_rigid_body(body)
                .exclude_sensors()
                .groups(groups),
        );
        // The resolver reads the physics the ray hit — what its collider
        // is tagged as — so the loop below holds the world as a shared
        // borrow: the query pipeline and the resolver are both borrows
        // of it, and neither outlives this block.
        let ground: &PhysicsWorld = world;
        d.wheels
            .iter()
            .zip(wheels.iter_mut())
            .map(|(w, s)| {
                let (length, radius) = (w.rest_length * scale, w.radius * scale);
                let start = mount(w);
                let hit = through.cast(&q, middle, start, -up, length + radius);
                s.contact = hit.is_some();
                s.extension = hit.map_or(1., |h| ((h.distance - radius) / length).clamped(0., 1.));
                // What the ground under the wheel is worth: the row's
                // share for the kind the resolver names, `*` for a kind
                // nothing names, and v20's whole circle when no row, no
                // resolver or no hit — times 1 changes no bits.
                let share = match (d.surface_grip.as_ref(), resolver, hit.as_ref()) {
                    (Some(row), Some(r), Some(h)) => match r.kind(ground, h.collider, h.triangle) {
                        Some(kind) => row.get(kind).or_else(|| row.get("*")),
                        None => row.get("*"),
                    }
                    .copied()
                    .unwrap_or(1.),
                    _ => 1.,
                };
                hit.map(|h| Surface {
                    normal: if h.normal.length_squared() > 0.5 {
                        h.normal
                    } else {
                        up
                    },
                    point: start - up * h.distance,
                    share,
                })
            })
            .collect()
    };
    let opposite = opposites(d);
    let extensions: Vec<Option<f32>> = wheels
        .iter()
        .map(|s| s.contact.then_some(s.extension))
        .collect();
    let b = &mut world.bodies[body];
    let mass = d.mass;
    let momentum = mass / wheels.len().max(1) as f32;
    // `downforce`: the wing's grip bonus, grown by the square of the
    // ground speed and split across the wheels. It feeds the friction
    // circles alone below, never the springs, so a winged kart pins
    // itself down without its ride height turning stiff.
    let downforce = d.downforce * b.linvel().length_squared() / wheels.len().max(1) as f32;
    // `brake_skid`'s cap for the pedal's wheels: the wheel loop below
    // checks its windows per wheel — the pedal's above its speed, and a
    // wheel the pedal wound carrying its soft pull past the release.
    // `None` for every other brake — the engine's, and a reversed
    // throttle's crisp stop.
    let skid = d.brake_skid.as_ref();
    // `brake_lock_seconds`: the pedal's progressive lock-up — while the
    // pedal is held, a wheel on the ground winds its spin toward the
    // lock at a rate that would finish in `seconds` from its own
    // rolling speed, so the lock-up winds on over about half a second
    // and the tyre slides on the stretch the wind-up feeds it, instead
    // of the pedal's whole demand slamming every wheel to spin 0 in a
    // few ticks. Each wheel winds at its own rolling speed, so front
    // and rear reach the lock together and the skid stays balanced;
    // the drift's lateral share still shapes the slide a held turn
    // runs. The pedal only: a reversed throttle's brake never winds
    // here, its crisp stop untouched.
    let lock = d.brake_lock_seconds.filter(|_| drive.brake_pedal);
    // `drift`: braking at speed trades grip for a slide. V20's brakes
    // stop the kart far before a slide can build, and a turn entered at
    // speed grips instead of drifting — the playtest's karts "can't
    // drift when braking at high speed". Past `min_speed`, while the
    // driver brakes into a turn, the brake's demand backs off to the
    // drift's brake share — None, `grip`'s share — of its v20 strength,
    // so the kart keeps its speed in the drift window, and the tyre's
    // lateral room, the cornering share of its friction circle, shrinks
    // to `grip` of its v20 size, so the steering's demand runs past the
    // shrunk edge and the kart drifts: a long, steered slide that
    // carries its speed through the turn. Braking straight keeps v20's
    // full strength, a turn on the throttle keeps v20's circle, and
    // released or below `min_speed`, the tyres hold v20's ellipse bit
    // for bit. The two shares are apart so a pack can raise
    // `brake_force` — the plain pedal locking the wheels, as the
    // speedkart playtest asked — without moving the braking its tuned
    // drift was measured with.
    let drifting = d.drift.as_ref().filter(|drift| {
        b.linvel().length() > drift.min_speed && drive.braking && drive.steering != 0.
    });
    let drift_share = drifting.map_or(1., |drift| drift.grip);
    let drift_brake = drifting.map_or(1., |drift| drift.brake.unwrap_or(drift.grip));
    // Engine and brakes: the brake — backed off to the drift's brake
    // share while the drift is live — else the throttle (doubled while
    // jetting forward), else the engine brake.
    let (engine, brake) = if drive.braking {
        // `throttle_brake_share`: the reversed throttle's brake, rolled
        // straight, pulls with the pack's share of `brake_force` instead
        // of all of it — a casual deceleration that carries the kart's
        // momentum without winding the wheels down to their lock. A held
        // turn keeps the whole force (its crisp stop is what turns a kart
        // around, and past the drift's floor the drift's share backs it
        // off just the same), and the pedal never lands here: its
        // lock-up skid is the whole force under the `brake_skid` cap.
        // Multiplying by 1 changes no bits, so every pack that leaves
        // the share out brakes exactly as before.
        let share = if drive.brake_pedal || drive.steering != 0. {
            1.
        } else {
            d.throttle_brake_share.unwrap_or(1.)
        };
        (0., d.brake_force * share / momentum * dt * drift_brake)
    } else if drive.throttle != 0. {
        let doubled = if drive.throttle > 0. && drive.jetting {
            2.
        } else {
            1.
        };
        (d.engine_force * drive.throttle * doubled, 0.)
    } else {
        (0., d.engine_brake / momentum * dt)
    };
    // blocklandv20.exe squares the steering (0x5746ea); each wheel's axle
    // turns by its own share of it (the Tank's rear, -0.8, against the front).
    let com = b.center_of_mass();
    let inverse_inertia = b.mass_properties().effective_world_inv_inertia;
    for (i, ((w, s), surface)) in d
        .wheels
        .iter()
        .zip(wheels.iter_mut())
        .zip(&surfaces)
        .enumerate()
    {
        let steering = if w.linear_steering {
            drive.steering
        } else {
            drive.steering * drive.steering.abs()
        };
        let (sin, cos) = (-steering).sin_cos();
        let (length, radius) = (w.rest_length * scale, w.radius * scale);
        let t = &w.tire;
        let tire = &mut s.tire;
        let mut fy = 0.;
        // The ground speed along the tyre in rad/s, for the brake
        // assist's floor: 0 in the air, where v20's brake still stops
        // a wheel's spin outright.
        let mut rolling = 0.;
        if let Some(surface) = surface {
            let at = mount(w);
            let velocity = b.velocity_at_point(at);
            let spring = w.spring * (1. - s.extension);
            if s.extension == 0. {
                // Bottomed out: an impulse along world up stops the mount
                // sinking into the ground, applied as a force.
                let n = -velocity.y;
                if n >= 0. {
                    let r = at - com;
                    let zero = 1. / (1. / mass + (inverse_inertia * r.cross(Vec3::Y)).cross(r).y);
                    b.add_force(Vec3::Y * (n * (1. + d.restitution) * zero), wake);
                }
            }
            // Torque's damper only resists compression; an Add-On's
            // `rebound_damping` resists the spring extending again, never
            // pulling the wheel off the ground harder than it pushes.
            // The rate it reads is the strut's own — how fast the ray's
            // hit distance shortens — and the body's velocity along
            // `up` is not that on a face: the ground rises under the
            // wheel as the kart climbs it, and a forward speed projects
            // onto the pitched `up` as phantom extension. So the rate
            // is the plane's: for a hit normal `n`, the distance
            // shortens at (n·v)/(n·up), and on level ground, where `n`
            // is `up`, that is exactly -up·v, the body's reading. A
            // damper reading the body instead pulls its rebound
            // through a climb as though the strut were extending,
            // unloading the strut exactly where the face needs the
            // push — the catch on sharp brick geometry a rebound soak
            // was never meant to carry. A tilted ray can hit the side of
            // a road plate. Past 60 degrees to the strut a plane would
            // amplify the normal velocity more than twofold, diverging at
            // grazing incidence. Use the mount's rate on these faces.
            let through = surface.normal.dot(up);
            let closing = if through >= 0.5 {
                -(surface.normal.dot(velocity)) / through
            } else {
                -up.dot(velocity)
            };
            let damping = if closing >= 0. {
                w.damping * closing / length
            } else {
                w.rebound_damping * closing / length
            };
            let anti_sway = opposite[i]
                .and_then(|o| extensions[o])
                .map_or(0., |other| ((other - s.extension) * w.anti_sway).max(0.));
            // `weight_transfer`: load shifts front-to-back under brake or
            // throttle — the kart dives under brake and squats under power.
            // position[2] < 0 is front (forward is -Z). Brake loads the
            // front and unloads the rear; throttle does the reverse.
            let z = Vec3::from_array(w.position).z;
            let sign = if z < 0. { 1. } else { -1. };
            let input = if drive.brake_pedal {
                1.
            } else {
                drive.throttle
            };
            let transfer = w.weight_transfer * input * sign;
            let load = (spring + damping + anti_sway + transfer).max(0.);
            b.add_force_at_point(up * load, at, wake);
            // The tyre's own axes along the ground.
            let axle = right * cos + forward * (sin * w.steering);
            let along = surface.normal.cross(axle).normalize_or_zero();
            let across = along.cross(surface.normal).normalize_or_zero();
            let ground = b.velocity_at_point(surface.point);
            let (xv, yv) = (across.dot(ground), along.dot(ground));
            rolling = yv / radius;
            let dy = (tire.spin * radius - yv)
                - relax_rate(t.longitudinal_relaxation, tire.spin, dt) * tire.longitudinal;
            tire.longitudinal += dy * dt;
            fy = t.longitudinal_force * tire.longitudinal + t.longitudinal_damping * dy;
            let dx = xv - relax_rate(t.lateral_relaxation, tire.spin, dt) * tire.lateral;
            tire.lateral += dx * dt;
            let mut fx = -(t.lateral_force * tire.lateral + t.lateral_damping * dx);
            // The lateral force the driver is asking for this tick,
            // before the friction circle trims it to fit alongside
            // braking. Saved so the brake release can ease cornering
            // back up from the brake-limited value instead of snapping.
            let fx_demand = fx;
            // `brake_skid`: above the skid's speed, a wheel the pedal
            // brakes pulls with at most the skid's own friction of its
            // load instead of the tyre's whole circle: the kart skids on
            // carrying its momentum — the wheel winding down to the lock
            // the squeal and the streaks read — and the steering's share
            // of the circle untouched, the cap applied before the circle
            // sees the force so a skidding kart still steers. The stretch
            // scales with the force, as the circle's does, so the cap
            // lifting near a stop finds no blown-out stretch to grab
            // with. Below the floor the lock settles the stop crisply,
            // and no other brake reaches here — the engine's never, and
            // a reversed throttle never sets the pedal.
            //
            // And past the pedal's release: a wheel the pedal wound
            // (`pedal_skid`) asks for the cap while it still slides —
            // below the floor too — until the tyre's own pull falls back
            // within the cap's softness and the wheel has rolled again:
            // letting go of a skid hands the force back gently instead
            // of slamming the circle's whole grip — this pack's friction
            // is worth some 100 m/s² — into the momentum the skid was
            // carrying. Only the pedal's winding ever marks a wheel, so
            // the engine's brake and a reversed throttle's crisp stop,
            // braking karts that never slid, never land in this window.
            let braking = fy * rolling < 0.;
            if drive.brake_pedal && braking {
                tire.pedal_skid = true;
            } else if !drive.brake_pedal && !braking {
                // The pedal is off and the wheel no longer pulls against
                // its rolling — rolled again, coasting on a spun-up wheel,
                // or settled: nothing left for the mark to carry, and a
                // stale mark must not leak the cap into the next brake —
                // a reversed throttle's crisp stop, above all.
                tire.pedal_skid = false;
            }
            let skid = skid.filter(|skid| {
                (drive.brake_pedal && b.linvel().length() > skid.min_speed)
                    || (tire.pedal_skid && !drive.brake_pedal && braking)
            });
            if let Some(skid) = skid.filter(|_| braking) {
                let cap = (load.max(0.) + downforce) * surface.share * skid.friction;
                if fy.abs() > cap {
                    let k = cap / fy.abs();
                    fy *= k;
                    tire.longitudinal *= k;
                } else if tire.pedal_skid && !drive.brake_pedal {
                    // The tyre has rolled again: its pull is within the
                    // skid's softness, and the wound wheel's mark lifts.
                    tire.pedal_skid = false;
                }
            }
            // `surface.share`: what the ground under the wheel is worth
            // (`Definition::surface_grip`) — ice worth 0.3 slides where
            // tarmac holds. A share of 1 — no row, or a kind the row
            // names no share for — is v20's grip bit for bit.
            let grip = (load.max(0.) + downforce)
                * surface.share
                * if tire.slipping {
                    t.kinetic_friction
                } else {
                    t.static_friction
                };
            // Across the tyre the grip is `lateral_grip` of the grip along
            // it: measured against an ellipse, which is Torque's circle
            // when it is 1 (dividing by 1 changes no bits). The live
            // drift's share shrinks that lateral room, so a braked turn's
            // steering runs the forces past the shrunk edge and the slide
            // runs on; outside the drift, this is v20's ellipse bit for
            // bit.
            let across_share = fx / (t.lateral_grip * drift_share);
            let (limit, pull) = (grip * grip, across_share * across_share + fy * fy);
            if pull > limit {
                let k = (limit / pull).sqrt();
                fx *= k;
                fy *= k;
                tire.lateral *= k;
                tire.longitudinal *= k;
                tire.slipping = true;
            } else {
                tire.slipping = false;
            }
            // `brake_release_ease`: easing the cornering force back after
            // the pedal lets go, so the kart doesn't snap into a sharper
            // turn the instant the brake is released — trail braking stays
            // a skill instead of a one-tick twitch. While the pedal is
            // held and the wheel is braking we remember what the circle
            // actually let the tyre pull sideways; past the release we
            // interpolate from that brake-limited value back up to the
            // full demand over about four ticks.
            let released = tire.pedal_skid && !drive.brake_pedal;
            if drive.brake_pedal && braking {
                s.brake_release_from = fx;
                s.brake_release_ease = 0.;
            } else if released {
                s.brake_release_ease = (s.brake_release_ease + 0.25).min(1.0);
                fx = s.brake_release_from
                    + (fx_demand - s.brake_release_from) * s.brake_release_ease;
            } else {
                s.brake_release_ease = 0.;
            }
            // `counter_steer`: sliding and steering opposite to the
            // lateral force straightens the kart — a quick flick recovers
            // grip. Steering into the slide holds the drift angle. Arcadey
            // but physical: a slide you can catch, or hold.
            if tire.slipping && drive.steering != 0. {
                let steer = drive.steering.signum();
                let recovering = steer * fx.signum() < 0.;
                let max_lat = grip * t.lateral_grip;
                fx = if recovering {
                    (fx + steer * max_lat * 0.2).clamped(-max_lat, max_lat)
                } else {
                    fx * 0.9
                };
            }
            // Tyre forces act at the hub.
            let hub = at - up * (length * s.extension);
            b.add_force_at_point(across * fx + along * fy, hub, wake);
        } else {
            // In the air the stretch relaxes as the wheel spins.
            tire.slipping = true;
            tire.longitudinal -=
                relax_rate(t.longitudinal_relaxation, tire.spin, dt) * tire.longitudinal * dt;
            tire.lateral -= relax_rate(t.lateral_relaxation, tire.spin, dt) * tire.lateral * dt;
        }
        // The engine turns powered wheels, less as they near maxWheelSpeed;
        // the tyre's pull turns every wheel back.
        let scale_torque = if w.powered {
            let top = if d.reverse_limited && tire.spin < 0. {
                d.reverse_speed
            } else {
                d.max_speed
            };
            d.engine_torque(tire.spin.abs() / (top / radius))
        } else {
            0.
        };
        tire.spin += (scale_torque * engine - fy * radius) / momentum * dt;
        // Brakes after, so a braked wheel comes to a full stop —
        // except `brake_assist`, which never lets a braking wheel's
        // spin drop below its share of the rolling speed: a tyre that
        // keeps some slip keeps room in its friction circle to steer
        // with, where v20's lockup spends nearly all of it sliding
        // straight. The pedal only: never the engine brake, and never
        // a reversed throttle's brake either, whose crisp lockup stop
        // is what turns a kart around — the floor's stretch-limited
        // braking drags that stop out (measured on the pre-lock-up
        // speedkart force: 0.72 s against 0.26 s from 6 m/s) while a
        // held steer yaws the wrong way.
        // And only above a few rad/s of rolling speed: near a stop a
        // locked wheel is what lets the tyre's damper settle the
        // vehicle, and a floor there keeps the wheel spinning — and the
        // backwards creep its stretch feeds — alive. At 0 the floor is
        // 0 and this is v20 bit for bit.
        let floor = if drive.brake_pedal && rolling.abs() > 4. {
            rolling.abs() * d.brake_assist
        } else {
            0.
        };
        // The lock's unwind past the pedal's release: a wheel the pedal
        // wound spins back up to its rolling speed at the rate the lock
        // wound it down, and never past it — the brake let go, the road
        // turns the wheel again, and the tyre's relaxation and grip come
        // back inside the half second the lock took. Without it the
        // cap's weak reaction torque — this pack's skid friction is
        // worth some 375 N a wheel — leaves the wheel locked for the
        // whole slide at some 4 rad/s² of spin-up, and the kart steers
        // on locked tyres, their stretch integrating raw slip with no
        // relaxation at all: a drift's release that never ends, the
        // playtest's "goes crazy like the timescale is 2".
        if let Some(seconds) = d
            .brake_lock_seconds
            .filter(|_| !drive.brake_pedal && tire.pedal_skid && rolling != 0.)
        {
            let rate = rolling.abs() / seconds * dt;
            tire.spin = if rolling > 0. {
                (tire.spin + rate).min(rolling)
            } else {
                (tire.spin - rate).max(rolling)
            };
        } else {
            // The lock's own demand winds the spin toward the lock at a
            // rate that would finish in `seconds` from the rolling speed;
            // it stands in for the pedal's demand while there is rolling to
            // track, and the pedal's v20 demand — which stops a wheel's
            // spin outright in the air — takes a wheel with no rolling
            // under it.
            let demand = match lock.filter(|_| rolling != 0.) {
                Some(seconds) => rolling.abs() / seconds * dt,
                None => brake,
            };
            let sign = tire.spin.signum();
            let braked = if demand > tire.spin.abs() {
                0.
            } else {
                tire.spin - demand * sign
            };
            tire.spin = if sign == rolling.signum() && braked.abs() < floor {
                floor * sign
            } else {
                braked
            };
        }
        s.rotation = (s.rotation + tire.spin * dt).rem_euclid(std::f32::consts::TAU);
    }
}
/// How fast a tyre's stretch relaxes as its wheel spins: Torque's
/// `relaxation * |avel|`, at most `1 / dt`. Torque steps it explicitly, so
/// past `2 / dt` every step overshoots zero by more than it started and the
/// stretch grows without bound: a wheel left spinning fast in the air
/// reached infinity in a few ticks and the vehicle's pose went non-finite.
/// Capped, one step relaxes the stretch at most to zero; below the cap
/// (every ordinary drive) the result is Torque's exactly.
fn relax_rate(relaxation: f32, spin: f32, dt: f32) -> f32 {
    (relaxation * spin.abs()).min(1. / dt)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{
        Controls, Motion, Occupant, OccupantId, OwnerId, Spawn, VehicleId, VehiclesWorld,
    };

    /// Torque's `WheeledVehicle::updateForces` on flat ground in two
    /// dimensions, each wheel carrying a quarter of the weight: the tyre
    /// springs, friction circle, wheel spin and v20's drag, integrated at
    /// the datablock's `integration = 4` (8 ms). No suspension or load
    /// transfer, so it is a check on the full model, not a copy of it.
    /// Returns the circle's radius (speed over yaw rate) after `seconds`
    /// at full throttle with the steering held at `steer`.
    fn torque_circle(d: &Definition, steer: f32, seconds: f32) -> f32 {
        let dt = 0.032 / 4.;
        let n = d.wheels.len();
        let momentum = d.mass / n as f32;
        let load = d.mass * VEHICLE_GRAVITY / n as f32;
        let [bx, _, bz] = d.inertia_box;
        let inertia = d.mass / 12. * (bx * bx + bz * bz);
        let (mut position, mut heading) = (glam::Vec2::ZERO, 0f32);
        let (mut velocity, mut yaw) = (glam::Vec2::ZERO, 0f32);
        let mut tires = vec![TireState::default(); n];
        let (sin, cos) = (-(steer * steer.abs())).sin_cos();
        let mut t = 0.;
        while t < seconds {
            // x right, y forward; heading turns left positive.
            let right = glam::Vec2::new(heading.cos(), -heading.sin());
            let forward = glam::Vec2::new(heading.sin(), heading.cos());
            let (mut force, mut torque) = (glam::Vec2::ZERO, 0.);
            for (w, tire) in d.wheels.iter().zip(&mut tires) {
                let t = &w.tire;
                let axle = (right * cos + forward * (sin * w.steering)).normalize();
                let (across, along) = (axle, glam::Vec2::new(-axle.y, axle.x));
                let r = right * w.position[0] + forward * -w.position[2];
                let at = velocity + glam::Vec2::new(-yaw * r.y, yaw * r.x);
                let (xv, yv) = (across.dot(at), along.dot(at));
                let dy = (tire.spin * w.radius - yv)
                    - t.longitudinal_relaxation * tire.spin.abs() * tire.longitudinal;
                tire.longitudinal += dy * dt;
                let mut fy = t.longitudinal_force * tire.longitudinal + t.longitudinal_damping * dy;
                let dx = xv - t.lateral_relaxation * tire.spin.abs() * tire.lateral;
                tire.lateral += dx * dt;
                let mut fx = -(t.lateral_force * tire.lateral + t.lateral_damping * dx);
                let mu = if tire.slipping {
                    t.kinetic_friction
                } else {
                    t.static_friction
                };
                let (limit, pull) = ((load * mu).powi(2), fx * fx + fy * fy);
                tire.slipping = pull > limit;
                if tire.slipping {
                    let k = (limit / pull).sqrt();
                    fx *= k;
                    fy *= k;
                    tire.lateral *= k;
                    tire.longitudinal *= k;
                }
                let f = across * fx + along * fy;
                force += f;
                torque += r.perp_dot(f);
                let max = d.max_speed / w.radius;
                let engine = if w.powered && tire.spin.abs() <= max {
                    (1. - tire.spin.abs() / max) * d.engine_force
                } else {
                    0.
                };
                tire.spin += (engine - fy * w.radius) / momentum * dt;
            }
            velocity += (force - velocity * d.drag) / d.mass * dt;
            yaw += (torque / inertia - yaw * (d.angular_drag + d.drag)) * dt;
            position += velocity * dt;
            heading += yaw * dt;
            t += dt;
        }
        velocity.length() / yaw.abs()
    }

    /// Ours, in the full simulation: a driver holds the mouse steering at
    /// `steer` and full throttle on flat ground.
    fn driven(pack: Pack, id: &str) -> (VehiclesWorld, PhysicsWorld) {
        let mut v = VehiclesWorld::new(pack).unwrap();
        let mut w = bri_physics::new_world();
        w.insert(
            RigidBodyBuilder::fixed().translation(Vec3::new(0., -0.5, 0.)),
            ColliderBuilder::cuboid(2000., 0.5, 2000.),
        );
        v.spawn(
            &mut w,
            Spawn {
                scale: 1.,
                id: VehicleId(1),
                owner: OwnerId(10),
                definition: id.into(),
                transform: Transform {
                    position: [0., 1.5, 0.],
                    ..Default::default()
                },
                spawn_id: None,
                respawn_ticks: None,
            },
        )
        .unwrap();
        w.detect_collisions(&(), &());
        let seat = v.snapshot(&w).vehicles[0].seats[0].transform.position;
        let rider = Occupant {
            id: OccupantId(20),
            owner: OwnerId(10),
            body: [1.25, 2.65],
        };
        v.mount(&w, VehicleId(1), 0, rider, seat).unwrap();
        (v, w)
    }
    fn drive(v: &mut VehiclesWorld, w: &mut PhysicsWorld, c: Controls) {
        v.set_controls(OwnerId(10), OccupantId(20), c).unwrap();
        v.pre_step(w, &[]).unwrap();
        w.step();
        v.post_step(w).unwrap();
    }
    /// Full throttle, the mouse turned by `steer` on the first step.
    fn turning(step: usize, steer: f32) -> Controls {
        Controls {
            throttle: 1.,
            strafe_steering_off: true,
            auto_return_off: true,
            look_delta: [if step == 0 { steer } else { 0. }, 0.],
            ..Default::default()
        }
    }
    fn our_circle(pack: Pack, id: &str, steer: f32, seconds: f32) -> f32 {
        let (mut v, mut w) = driven(pack, id);
        for step in 0..(seconds / FIXED_DT).round() as usize {
            drive(&mut v, &mut w, turning(step, steer));
        }
        let s = &v.snapshot(&w).vehicles[0];
        Vec3::from(s.velocity).length() / s.angular_velocity[1].abs()
    }

    fn check(pack: Pack, id: &str) {
        let d = pack
            .definitions
            .iter()
            .find(|d| d.id == id)
            .unwrap()
            .clone();
        for steer in [0.25, 0.5, d.max_steering] {
            let torque = torque_circle(&d, steer, 6.);
            let ours = our_circle(pack.clone(), id, steer, 6.);
            assert!(
                (ours - torque).abs() < torque * 0.2,
                "steering {steer}: ours circles in {ours}, Torque's tyres in {torque}"
            );
        }
    }

    /// At full lock a tank's rear tyres, steering against the front, slide
    /// round and it pivots almost on the spot; at part lock it holds a wide
    /// circle. Rapier's near-rigid wheels circled far wider at full lock
    /// than Torque's tyres do.
    #[test]
    fn a_tank_turns_as_torques_tyres_do() {
        check(crate::testing::pack(), crate::testing::TANK);
    }

    /// A driving client resets its vehicle to the host's pose and replays
    /// its moves: with the wheels' spin and tyre stretch in the pose, the
    /// replay lands exactly where the host does, slipping tyres included.
    #[test]
    fn a_replay_from_the_hosts_pose_matches_the_host() {
        replay_matches(|_| {});
    }

    /// The same with the centre of mass well off the hull's origin (a
    /// nose-heavy Warthog): the pose's velocity is the origin's or the
    /// centre's, and the replay must read it the way the host wrote it.
    #[test]
    fn a_replay_of_an_off_centre_vehicle_matches_the_host() {
        replay_matches(|d| d.mass_center = [0.1, 0.05, -0.4]);
    }

    fn replay_matches(edit: impl Fn(&mut Definition) + Copy) {
        let tank = crate::testing::TANK;
        let full_lock = crate::testing::definition(tank).max_steering;
        // Slick tyres, so the replay has slipping wheels to get right.
        let slick = || {
            crate::testing::pack_with(|d| {
                edit(d);
                for wheel in &mut d.wheels {
                    wheel.tire.static_friction = 0.3;
                    wheel.tire.kinetic_friction = 0.2;
                }
            })
        };
        let (mut host, mut hw) = driven(slick(), tank);
        let (mut client, mut cw) = driven(slick(), tank);
        for step in 0..240 {
            drive(&mut host, &mut hw, turning(step, full_lock));
        }
        let s = host.snapshot(&hw).vehicles.remove(0);
        assert!(s.wheel_tire.iter().any(|t| t.slipping), "full lock slides");
        let motion = Motion {
            passage_frame: Default::default(),
            transform: s.transform.clone(),
            velocity: s.velocity,
            angular_velocity: s.angular_velocity,
            mouse_steering: s.mouse_steering,
            steering: s.steering,
            steering_quiet: s.steering_quiet,
            wheel_suspension: s.wheel_suspension.clone(),
            wheel_rotation: s.wheel_rotation.clone(),
            wheel_contact: s.wheel_contact.clone(),
            wheel_tire: s.wheel_tire.clone(),
            actor: None,
        };
        client
            .restore_motion(&mut cw, VehicleId(1), &motion)
            .unwrap();
        for step in 1..121 {
            drive(&mut host, &mut hw, turning(step, 0.));
            drive(&mut client, &mut cw, turning(step, 0.));
        }
        let (a, b) = (
            &host.snapshot(&hw).vehicles[0],
            &client.snapshot(&cw).vehicles[0],
        );
        let apart = Vec3::from(a.transform.position).distance(Vec3::from(b.transform.position));
        assert!(apart < 1e-3, "the replay ends {apart} from the host");
        assert_eq!(a.wheel_tire.len(), 4);
        for (a, b) in a.wheel_tire.iter().zip(&b.wheel_tire) {
            assert!((a.spin - b.spin).abs() < 1e-2, "{a:?} {b:?}");
        }
    }

    /// A wheel spinning fast in the air relaxes its tyre's stretch to zero
    /// and no further. Torque's explicit step overshot zero by more each
    /// tick once `relaxation * spin * dt` passed 2, so a jeep whose wheels
    /// spun up in a tumble carried an infinite stretch into its next pose
    /// (chaos seed 0x1daa66d2b0), and every client dropped it as invalid.
    #[test]
    fn a_fast_spinning_wheel_in_the_air_keeps_its_tyre_stretch_finite() {
        let (mut v, mut w) = driven(crate::testing::pack(), crate::testing::TANK);
        let s = v.snapshot(&w).vehicles.remove(0);
        let stretched = TireState {
            spin: 400.,
            lateral: 0.2,
            longitudinal: -0.2,
            slipping: true,
            pedal_skid: false,
        };
        let motion = Motion {
            passage_frame: Default::default(),
            transform: Transform {
                position: [0., 200., 0.],
                ..s.transform.clone()
            },
            velocity: [0.; 3],
            angular_velocity: [0.; 3],
            mouse_steering: s.mouse_steering,
            steering: s.steering,
            steering_quiet: s.steering_quiet,
            wheel_suspension: s.wheel_suspension.clone(),
            wheel_rotation: s.wheel_rotation.clone(),
            wheel_contact: vec![false; s.wheel_contact.len()],
            wheel_tire: vec![stretched; s.wheel_tire.len()],
            actor: None,
        };
        v.restore_motion(&mut w, VehicleId(1), &motion).unwrap();
        for _ in 0..30 {
            drive(&mut v, &mut w, Controls::default());
            for tire in &v.snapshot(&w).vehicles[0].wheel_tire {
                assert!(tire.is_finite(), "{tire:?}");
                assert!(
                    tire.lateral.abs() <= 0.2 && tire.longitudinal.abs() <= 0.2,
                    "{tire:?}"
                );
            }
        }
    }

    /// The same for v20's own Tank, whose part-lock circles were right once
    /// its steering was squared and whose full lock circled 12 on
    /// Rapier's wheels.
    #[test]
    #[ignore = "requires generated v20 content"]
    fn the_v20_tank_turns_as_torques_tyres_do() {
        let pack = crate::merge::load_native(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
        );
        check(pack, "v20.vehicle.tankvehicle");
    }
}
