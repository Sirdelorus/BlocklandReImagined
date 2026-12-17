//! The per-frame update, in its fixed order (see docs/architecture/client-app-split.md).
use super::*;
use bri_console::Clamp;

impl App {
    pub(super) fn frame(&mut self, elapsed: Duration) -> Result<()> {
        self.perf.frame_stats.push(elapsed);
        let menu_open = self.ui.stack().contains(&ScreenId::MainMenu);
        self.menu_backgrounds
            .tick(elapsed, menu_open, &self.runtime);
        if menu_open && let Some(background) = self.menu_backgrounds.view() {
            self.ui.apply(UiUpdate::MainMenuBackground(background));
        }
        // Tell the player about a newer release outside a game, not as a
        // dialog over play.
        if !self.ui.core.in_game()
            && let Some(check) = &self.lobby.update_check
        {
            match check.try_recv() {
                Ok(newer) => {
                    self.lobby.update_check = None;
                    self.ui.apply(UiUpdate::NewerVersion {
                        name: newer.name,
                        url: newer.url,
                    });
                }
                Err(mpsc::TryRecvError::Disconnected) => self.lobby.update_check = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let mut listener = bri_audio::Listener::default();
        // `setTimeScale` slows or speeds the whole game, not the interface:
        // every in-world visual advances by `game_elapsed`; only the UI and
        // camera easing use wall time. Audio plays at the world's rate -
        // pitch and tempo bend with the scale, as V20/V21 did.
        let scale = self
            .net
            .attempt
            .as_ref()
            .and_then(|a| a.view.as_ref())
            .map_or(1.0, |v| v.time_scale);
        if scale != self.audio_time_scale {
            self.audio_time_scale = scale;
            self.audio.set_time_scale(scale);
        }
        let game_elapsed = elapsed.mul_f32(scale);
        self.avatar.animation_time += game_elapsed.as_secs_f64().min(0.25);
        self.avatar.preview_time += elapsed.as_secs_f64().min(0.25);
        let span = crate::frame_trace::span("network");
        let polled = self.poll_network();
        drop(span);
        self.end_session_on_fault(polled);
        // The server's settings decide some weapon fields: play the pack
        // they make, and the authored one outside a game.
        let values = self.net.attempt.as_ref().and_then(|a| a.view.as_ref());
        let values = values
            .map(|v| v.weapon_settings.clone())
            .unwrap_or_default();
        match self.content.weapons.apply_settings(&values) {
            Ok(false) => {}
            // Items a setting shows or hides: the lists offer what the
            // server does.
            Ok(true) => {
                let choices = self.content.weapons.item_choices.clone();
                let rebuilt = self
                    .build
                    .tool_ui
                    .install_items(choices.clone())
                    .and_then(|()| {
                        self.item_ui = crate::item_ui::ItemUi::new(
                            &self.item_assets,
                            &choices,
                            &self.content.ui_pack,
                        )?;
                        Ok(())
                    });
                if let Err(error) = rebuilt {
                    bri_console::warn(format!("The server's items: {error:#}"));
                }
            }
            Err(error) => bri_console::warn(format!("The server's weapon settings: {error:#}")),
        }
        let span = crate::frame_trace::span("files");
        self.poll_files();
        if let Some((map, name)) = self.files.save_previews.poll() {
            self.ui.apply(UiUpdate::SavePreview {
                map,
                name,
                preview: IconRef::None,
            });
        }
        self.poll_old_saves();
        drop(span);
        self.update_package_hud();
        if let Some(a) = self.net.attempt.as_ref().filter(|a| a.entered) {
            for text in self.addons.client_code.take_messages() {
                self.ui.apply_session(a.id, UiUpdate::Chat { text });
            }
        }
        self.notice_add_on_edits();
        self.refresh_tune();
        let alive = self.local_alive();
        self.follow_control();
        self.controls
            .fly(elapsed.as_secs_f32(), &self.motion.passages());
        let prefs = &self.ui.core.prefs;
        self.controls.set_fov_prefs(
            bri_ui::screens::options::default_fov(prefs),
            bri_ui::screens::options::zoom_fov(prefs),
        );
        let mouse = self.ui.core.mouse_settings();
        self.controls
            .set_invert_prefs(mouse.invert, mouse.vehicle_invert);
        // The chase camera toggle: off, the vehicle's chase and orbit cams
        // ride stiff, locked to the vehicle instead of trailing its turn.
        self.controls
            .set_chase_smoothing(prefs.bool_or(bri_ui::screens::options::SMOOTH_CHASE_CAM, true));
        let prefs = &self.ui.core.prefs;
        let steering = steering_prefs(prefs);
        if let Some(a) = self.net.attempt.as_ref().filter(|a| a.entered)
            && self.net.steering_sent != Some((a.id, steering))
        {
            self.net.steering_sent = Some((a.id, steering));
            self.ui.core.request(UiAction::SteeringPrefs {
                strafe: steering.0,
                auto_return: steering.1,
            });
        }
        self.update_held_weapon();
        self.controls.advance_sway(elapsed.as_secs_f32());
        self.controls.advance_zoom(elapsed.as_secs_f32());
        self.controls.advance_view_shake(elapsed.as_secs_f32());
        self.controls.advance_camera_shakes(elapsed.as_secs_f32());
        if let Some(breath) = self.controls.advance_breath(elapsed.as_secs_f32()) {
            self.audio.profile(&breath, bri_audio::Placement::Listener);
        }
        self.controls.ease_roll(elapsed.as_secs_f32());
        let third_person_only = self
            .net
            .attempt
            .as_ref()
            .filter(|a| a.entered)
            .and_then(|a| {
                let view = a.view.as_ref()?;
                let body = self.motion.presented().get(&view.owner)?;
                Some(
                    view.archetypes
                        .resolve(body.archetype)
                        .look
                        .third_person_only,
                )
            });
        self.controls
            .set_third_person_only(third_person_only.unwrap_or(false));
        // The active body's camera profile owns the on-foot view; another
        // body (or none) hands it over at once.
        let body = self
            .net
            .attempt
            .as_ref()
            .filter(|a| a.entered)
            .and_then(|a| {
                let view = a.view.as_ref()?;
                let body = self.motion.presented().get(&view.owner)?;
                let velocity = glam::Vec3::from(body.velocity);
                Some((
                    view.archetypes.resolve(body.archetype).look.camera.clone(),
                    body.scale,
                    glam::Vec2::new(velocity.x, velocity.z).length(),
                    body.grounded,
                ))
            });
        let (camera, scale, ground_speed, grounded) = body.unwrap_or_default();
        self.controls.set_body_camera(&camera, scale);
        self.controls
            .advance_body_camera(elapsed.as_secs_f32(), ground_speed, grounded);
        self.controls.advance_view(elapsed.as_secs_f32());
        self.controls.advance_head(elapsed.as_secs_f32());
        // A rule's view pull (`steer_view`) runs from the eye drawn this
        // frame: the posed one while riding or sitting, else the smoothed
        // predicted eye.
        self.controls.advance_view_steer(
            elapsed.as_secs_f32(),
            self.mounts.posed_eye.or(self.motion.local_eye()),
        );
        let span = crate::frame_trace::span("local game");
        let advanced = self.advance_local_game(alive, game_elapsed);
        drop(span);
        self.end_session_on_fault(advanced);
        let span = crate::frame_trace::span("combat");
        self.update_combat_presentation();
        drop(span);
        self.update_perf();
        self.update_lag();
        self.update_host_problems();
        let span = crate::frame_trace::span("background jobs");
        self.poll_background_jobs();
        drop(span);
        // Build macro playback: one recorded building action per frame so the
        // server's action budget is never exceeded.
        if let Some(action) = self.build.macro_playback.pop_front() {
            self.ui.core.request(action);
        }
        let third_person = self.third_person_view();
        self.ui.apply(UiUpdate::FirstPerson(!third_person));
        self.update_screen_flash(!third_person, game_elapsed.as_secs_f32());
        let weapon_checkpoint = self
            .net
            .attempt
            .as_ref()
            .filter(|a| a.entered)
            .and_then(|a| {
                a.view
                    .as_ref()
                    .map(|view| (a.id, view.checkpoint_cue_cursor))
            });
        if let Some((session, cursor)) = weapon_checkpoint {
            self.reset_weapon_effect_session(session, cursor);
        }
        // Bricks are aimed on through portals, as the host's tools are.
        if let Some(building) = &mut self.build.building {
            building.set_passages(&self.motion.passages());
        }
        if let Some(view) = self.net.attempt.as_ref().and_then(|a| a.view.as_ref()) {
            let muted = self
                .voice
                .muted()
                .union(&view.voice_muted)
                .copied()
                .collect();
            self.audio.sync_speech_mutes(muted, self.motion.presented());
        }
        let span = crate::frame_trace::span("world presentation");
        let presented = self.advance_world_presentation(game_elapsed, third_person, &mut listener);
        drop(span);
        self.end_session_on_fault(presented);
        let span = crate::frame_trace::span("audio");
        self.hear_world(&listener);
        // Proximity voice: the player's voice out, the others' in, placed
        // by the same listener as the game's own sounds.
        self.voice
            .set_preview_active(self.ui.core.voice_preview_active);
        let voice_listener = (self
            .net
            .attempt
            .as_ref()
            .is_some_and(|a| a.entered && !a.reloading)
            && self.view.rendered_camera.is_some())
        .then_some(listener);
        self.voice.set_listener(voice_listener);
        if let Some(indicator) = self.voice.indicator_change() {
            self.ui.apply(UiUpdate::VoiceIndicator(indicator));
        }
        self.ui.apply(UiUpdate::VoicePreview(self.voice.preview()));
        self.present_voice();
        self.audio.tick(elapsed.as_secs_f32(), listener);
        drop(span);
        self.view.drawn_controls = Some(self.controls.clone());
        Ok(())
    }

    /// A fault while following the session (a map's weather, a tool
    /// catalog, a closed connection, the local player's movement) ends that
    /// session with its real reason, never the whole game.
    fn end_session_on_fault(&mut self, result: Result<()>) {
        if let Err(error) = result {
            bri_console::warn(format!("Session ended by a client error: {error:#}"));
            self.ui.apply(UiUpdate::Connection(ConnectionState::Failed {
                reason: format!("{error:#}"),
            }));
            self.disconnect();
        }
    }
    /// Steps 12-19 of the frame schedule: the local player's motion, then
    /// mounts, vehicles, riders, loose models and music. Every fault here is
    /// the session's ([`Self::end_session_on_fault`]).
    fn advance_local_game(&mut self, alive: bool, game_elapsed: Duration) -> Result<()> {
        if let Some(a) = self.net.attempt.as_ref().filter(|a| a.entered) {
            if let Some(view) = &a.view {
                let vitals = view.vitals.get(&view.owner);
                let mounted = vitals.and_then(|v| v.mounted);
                let ride = vitals.and_then(|v| v.ride);
                let driving = vitals.is_some_and(|v| {
                    matches!(v.control, bri_sim::session::ControlObject::Entity(_))
                });
                self.motion
                    .set_mounted(mounted.is_some() || ride.is_some() || driving);
                let driven = driven_vehicle(mounted, |vehicle, seat| {
                    view.vehicles
                        .get(&vehicle)
                        .and_then(|info| self.vehicle_assets.definition(&info.definition))
                        .and_then(|d| d.seats.get(seat))
                        .is_some_and(|s| s.controls)
                });
                Self::predict_driven(
                    &mut self.motion,
                    &mut self.vehicles,
                    &self.vehicle_assets,
                    &self.ui.core.prefs,
                    &mut self.cosmetic_faults,
                    view,
                    driven,
                );
            }
            let mounted = a
                .view
                .as_ref()
                .and_then(|v| v.vitals.get(&v.owner))
                .is_some_and(|v| v.mounted.is_some() || v.ride.is_some());
            // Controls an Add-On took over while held stop acting in the
            // game at once.
            let captured = self.addons.client_code.captured_controls();
            for control in crate::client_code::HELD_CONTROLS {
                if captured & crate::client_code::control_bit(control) != 0 {
                    self.controls.let_go(control);
                }
            }
            let mut input = if alive {
                rider_input(self.net.abilities, self.controls.movement(), mounted)
            } else {
                // Corpses ignore controls; keep aim so the server agrees.
                bri_sim::player::MoveInput {
                    yaw: self.controls.yaw,
                    pitch: self.controls.pitch,
                    ..Default::default()
                }
            };
            // A tool in hand with a jet command (v20's `onTrigger` slot 4)
            // takes right click: predict no jet, as the host runs none.
            let tool_jet = a.view.as_ref().is_some_and(|v| {
                v.weapons.images.get(&v.owner).is_some_and(|images| {
                    images.iter().any(|m| {
                        m.hand == 0
                            && self
                                .content
                                .weapons
                                .pack
                                .images
                                .get(&m.image)
                                .is_some_and(|i| i.commands.jet.is_some())
                    })
                })
            });
            self.motion.set_tool_jet(tool_jet);
            // When this move saw everyone else, for the host to meet our
            // shots with them there.
            input.seen = self.motion.seen_tick();
            if let Some((newest, inputs)) = self.motion.advance(
                game_elapsed.as_secs_f32(),
                input,
                bri_net::protocol::MOVEMENT_REDUNDANCY,
            )? {
                a.worker
                    .movement(newest, inputs, self.camera_view(), self.mounts.seat_report)?;
            }
            // Through an opening: the look turns as the body did.
            if let Some(carry) = self.motion.take_passed() {
                self.controls.carry_look(&carry);
            }
            if let Some((speed, archetype)) = self.motion.take_impact() {
                self.controls.land_body_camera(speed);
                let min = bri_sim::player_types::PlayerType::from_archetype(archetype)
                    .unwrap_or_default()
                    .min_impact_speed();
                self.fx.actor_effects.ground_impact(
                    speed,
                    min,
                    self.avatar.animation_time.to_bits(),
                );
            }
            if let Some(view) = &a.view {
                Self::view_kick(
                    &mut self.shot_kicks,
                    &mut self.kick_seen,
                    &mut self.fx.actor_effects,
                    &self.content.weapons.pack,
                    &view.weapons,
                    view.owner,
                    |actor, hand| self.world_items.held_muzzle(actor, hand),
                    self.avatar.animation_time.to_bits(),
                );
            }
            if let Some(view) = &a.view {
                let vitals = view.vitals.get(&view.owner);
                let mounted = vitals.and_then(|v| v.mounted);
                // A player riding another player shows the host's pose too.
                let ride = vitals.and_then(|v| v.ride);
                self.controls
                    .set_mounted(mounted.is_some() || ride.is_some());
                let first_person_only = self
                    .presented_local()
                    .is_some_and(|p| view.archetypes.resolve(p.archetype).look.first_person_only);
                self.controls.set_first_person_only(first_person_only);
                let head_yaw = self.controls.movement().head_yaw;
                self.motion.present(
                    view,
                    self.controls.yaw,
                    self.controls.body_pitch(),
                    head_yaw,
                );
                let driven = driven_vehicle(mounted, |vehicle, seat| {
                    view.vehicles
                        .get(&vehicle)
                        .and_then(|info| self.vehicle_assets.definition(&info.definition))
                        .and_then(|d| d.seats.get(seat))
                        .is_some_and(|s| s.controls)
                });
                self.vehicles.update(
                    &view.vehicles,
                    &view.vehicle_poses,
                    self.motion.server_tick(),
                    driven,
                    &self.motion.passages(),
                );
                let mover_sounds = self.fx.map_movers.update(
                    &view.map_movers,
                    self.motion.server_tick().unwrap_or(view.tick as f64),
                );
                for sound in mover_sounds {
                    self.audio.profile_scaled(
                        &sound.profile,
                        bri_audio::Placement::World(sound.position),
                        sound.volume,
                    );
                }
                self.audio
                    .sync_positional_sources(&self.fx.map_movers.loops());
                self.fx.tutorial_targets.update(
                    &view.targets,
                    self.motion.server_tick().unwrap_or(view.tick as f64),
                );
                let new_seat = mounted != self.mounts.seated_on;
                // A new seat starts facing it (`Armor::onMount` resets the
                // transform), even from one passenger seat to another.
                if new_seat {
                    self.mounts.seated_on = mounted;
                    self.mounts.takes_turret = mounted.is_some();
                    self.controls.set_ride(None);
                    // Tell the host the steering prefs again with every seat,
                    // should its copy have been lost (a reconnect).
                    self.net.steering_sent = None;
                }
                // The view rides along: it faces the seat, follows a
                // mouse-steered vehicle, keeps a gunner's world heading, and
                // stays put on a mount facing the look.
                let riding = mounted.and_then(|(vehicle, seat)| {
                    let info = view.vehicles.get(&vehicle)?;
                    let d = self.vehicle_assets.definition(&info.definition)?;
                    let frame = self.vehicles.frame(vehicle)?;
                    let seat_rotation = self
                        .vehicles
                        .seat_transform(&self.vehicle_assets, info, usize::from(seat))
                        .map(|(_, rotation)| rotation);
                    // skiVehicle::onWreck whites the screen out by the crash
                    // speed: clamp(1 + (speed - 10) / 50 * 7, 1, 7) / 7.
                    if d.family == bri_vehicles::Family::Tumble
                        && self.mounts.tumble != Some(vehicle)
                    {
                        self.mounts.tumble = Some(vehicle);
                        let seconds =
                            (1.0 + (frame.velocity.length() - 10.0) / 50.0 * 7.0).clamped(1.0, 7.0);
                        self.ui.apply(UiUpdate::Whiteout(seconds / 7.0));
                    }
                    let forward = frame.rotation * Vec3::NEG_Z;
                    // A driver steers as the host steers them (its copy of
                    // their prefs, in the pose), so view and prediction agree.
                    let pose = view
                        .vehicle_poses
                        .get(&vehicle)
                        .filter(|_| d.control_seat() == Some(usize::from(seat)));
                    let (strafe, _) = steering_in_use(pose, &self.ui.core.prefs);
                    let role = d.seat_role_for(usize::from(seat), strafe);
                    // The first-person view rides the seat on a vehicle and
                    // the hull under a gunner's turret; a player-type mount
                    // stays upright like any player.
                    self.controls.set_ride(match role {
                        // Any passenger, a rowboat's too: the mouse turns the
                        // body on the seat and pitches the head.
                        SeatRole::Passenger => seat_rotation.map(|r| {
                            crate::controls::Ride::Seat(r, crate::controls::SeatLook::Passenger)
                        }),
                        // A player-type mount's rider controls a Player:
                        // upright, and its head never springs back.
                        _ if d.is_actor() => None,
                        SeatRole::StrafeDriver => seat_rotation.map(|r| {
                            crate::controls::Ride::Seat(r, crate::controls::SeatLook::StrafeDriver)
                        }),
                        SeatRole::MouseDriver => seat_rotation.map(|r| {
                            crate::controls::Ride::Seat(r, crate::controls::SeatLook::MouseDriver)
                        }),
                        SeatRole::Gunner => Some(crate::controls::Ride::Hull(frame.rotation)),
                        SeatRole::Actor => None,
                    });
                    let toward_look = role == SeatRole::StrafeDriver && d.steering.toward_look;
                    self.controls.hold_world_look(
                        toward_look.then(|| forward.x.atan2(-forward.z)),
                        (toward_look && d.family == bri_vehicles::Family::Flying)
                            .then(|| forward.y.clamped(-1.0, 1.0).asin()),
                    );
                    let orbit = matches!(role, SeatRole::StrafeDriver | SeatRole::MouseDriver)
                        .then_some(d.camera.orbit.as_ref())
                        .flatten();
                    self.controls
                        .set_driver_orbit(orbit.map(|o| o.pitch_range()));
                    self.controls.trail_orbit(
                        orbit.map(|_| frame.position),
                        orbit.map_or(0.0, |o| o.lag),
                        game_elapsed.as_secs_f32(),
                    );
                    // A driver's chase camera trails the vehicle's heading
                    // by `camera.lag`; an orbiting camera trails its pivot
                    // instead, and every other seat rides rigidly.
                    let chase = matches!(role, SeatRole::StrafeDriver | SeatRole::MouseDriver)
                        && orbit.is_none();
                    self.controls.trail_chase(
                        chase.then(|| (forward.x.atan2(-forward.z), frame.position)),
                        if chase { d.camera.lag } else { 0. },
                        game_elapsed.as_secs_f32(),
                    );
                    Some((
                        role,
                        forward.x.atan2(-forward.z),
                        forward.y.clamped(-1.0, 1.0).asin(),
                        seat_rotation.map(|r| {
                            let forward = r * Vec3::NEG_Z;
                            forward.x.atan2(-forward.z)
                        }),
                    ))
                });
                if riding.is_none() {
                    self.controls.trail_orbit(None, 0.0, 0.0);
                    self.controls.trail_chase(None, 0.0, 0.0);
                    // A passenger on another player (no control object)
                    // turns on its seat like one on a vehicle.
                    let seat = ride.filter(|r| !r.steers).and_then(|r| {
                        let heading = self.motion.presented().get(&r.mount)?.yaw;
                        Some(crate::controls::Ride::Seat(
                            glam::Quat::from_rotation_y(-heading),
                            crate::controls::SeatLook::Passenger,
                        ))
                    });
                    self.controls.set_ride(seat);
                }
                if !matches!(
                    riding,
                    Some((SeatRole::Passenger | SeatRole::StrafeDriver, ..))
                ) {
                    self.controls.set_seat_yaw(None);
                }
                match riding {
                    Some((SeatRole::MouseDriver, heading, pitch, _)) => {
                        self.controls.set_vehicle_view(Some((heading, pitch)));
                    }
                    Some((SeatRole::Actor, ..)) => {
                        self.controls.set_vehicle_view(None);
                    }
                    None => {
                        self.controls.set_vehicle_view(None);
                    }
                    // Passengers and the Jeep's driver sit fixed in the seat:
                    // the mouse only tilts their view (`Player::processTick`
                    // takes the mount transform; the driver's yaw goes to the
                    // vehicle, which ignores it when the keys steer).
                    Some((SeatRole::Passenger | SeatRole::StrafeDriver, heading, _, seat_yaw)) => {
                        self.controls.set_vehicle_view(None);
                        self.controls.set_seat_yaw(seat_yaw.or(Some(heading)));
                    }
                    Some((SeatRole::Gunner, ..)) => {
                        self.controls.set_vehicle_view(None);
                        // A new gunner takes control of an attached turret
                        // looking where it points, whichever seat they came
                        // from, once its pose is known (the host holds it
                        // there until they do). Last, so leaving the old
                        // seat's view can't undo it.
                        let turret = mounted.and_then(|(vehicle, _)| {
                            let info = view.vehicles.get(&vehicle)?;
                            let d = self.vehicle_assets.definition(&info.definition)?;
                            (!d.is_actor() && d.attachment_mount.is_some())
                                .then(|| view.vehicle_poses.get(&vehicle))
                        });
                        match (self.mounts.takes_turret, turret) {
                            (true, Some(Some(pose))) => {
                                self.mounts.takes_turret = false;
                                let (yaw, pitch) = crate::vehicles::turret_look(pose);
                                self.controls.take_turret(yaw, pitch);
                            }
                            (true, Some(None)) => {}
                            // Once control is handed over, only the gunner
                            // changes the world aim. Both the host and local
                            // barrel prediction subtract the current hull
                            // heading; carrying it here defeats that mapping
                            // and lets the driver's turns drag the gun around.
                            _ => self.mounts.takes_turret = false,
                        }
                    }
                }
                // From the next move on, moves are shaped for this seat once
                // its view is in place: the seat's frame is known and a new
                // gunner looks along the turret.
                let shaped = match riding {
                    None => mounted.is_none(),
                    Some((SeatRole::Gunner, ..)) => !self.mounts.takes_turret,
                    Some(_) => true,
                };
                if shaped {
                    self.mounts.seat_report = bri_sim::session::SeatSince::follow(
                        self.mounts.seat_report,
                        mounted,
                        self.motion.next_sequence(),
                    );
                }
                // The local gunner's barrel follows their own look this frame.
                if let Some((vehicle, seat)) = mounted
                    && let Some(info) = view.vehicles.get(&vehicle)
                    && let Some(d) = self.vehicle_assets.definition(&info.definition)
                    && d.seats.get(usize::from(seat)).is_some_and(|s| s.weapon)
                {
                    self.vehicles
                        .aim_locally(vehicle, d, self.controls.yaw, self.controls.pitch);
                }
                // On another player, a passenger faces the seat like one on a
                // vehicle; the first seat of a bot mount turns it instead.
                if let Some(ride) = ride.filter(|r| !r.steers)
                    && let Some(heading) = self.motion.presented().get(&ride.mount).map(|m| m.yaw)
                {
                    self.controls.set_seat_yaw(Some(heading));
                }
                Self::pose_mounts(
                    &mut self.avatar.mount_meshes,
                    &self.avatar.avatar_assets,
                    &self.vehicle_assets,
                    &self.vehicles,
                    self.avatar.animation_time,
                    view,
                )?;
                // Riders sit exactly on their rendered vehicle's seat, tilted
                // with it (`Player::processTick` takes the mount transform).
                self.mounts.rider_rotations.clear();
                self.mounts.rider_fallback_hips.clear();
                self.mounts.rider_hands.clear();
                self.mounts.rider_aims.clear();
                self.mounts.rider_overlays.clear();
                self.mounts.posed_eye = None;
                for (owner, vitals) in &view.vitals {
                    let Some((vehicle, seat)) = vitals.mounted else {
                        continue;
                    };
                    if let Some(info) = view.vehicles.get(&vehicle)
                        && let Some((mut feet, mut rotation)) = self.vehicles.seat_transform(
                            &self.vehicle_assets,
                            info,
                            usize::from(seat),
                        )
                    {
                        // A horse's rider rides its animated mount node, rising
                        // and falling with the gait like v20's `mountObject`.
                        let animated_mount = self
                            .avatar
                            .mount_meshes
                            .get(&vehicle)
                            .zip(
                                self.vehicle_assets
                                    .definition(&info.definition)
                                    .and_then(|d| d.seats.get(usize::from(seat))),
                            )
                            .and_then(|(mesh, s)| {
                                mesh.world_node(&self.avatar.avatar_assets, &s.node)
                            });
                        if let Some(node) = animated_mount {
                            let (_, node_rotation, position) = node.to_scale_rotation_translation();
                            feet = position;
                            rotation = node_rotation;
                        }
                        if vitals.alive
                            && let Some(target) = self.vehicles.seat_fallback_hip(
                                &self.vehicle_assets,
                                info,
                                usize::from(seat),
                                animated_mount,
                            )
                        {
                            self.mounts.rider_fallback_hips.insert(*owner, target);
                        }
                        let forward = rotation * Vec3::NEG_Z;
                        let mut yaw = forward.x.atan2(-forward.z);
                        // A passenger's body turns on the seat by its own
                        // `mRot.z` (`Player::setPosition` 0x5a6bc0): the
                        // local one by the mouse, others by the host's yaw.
                        // A tumbling body only rolls with its tumble: its
                        // player watches through the corpse camera.
                        let passenger = self
                            .vehicle_assets
                            .definition(&info.definition)
                            .is_some_and(|d| {
                                d.family != bri_vehicles::Family::Tumble
                                    && d.seat_role(usize::from(seat)) == SeatRole::Passenger
                            });
                        let turn = if !passenger {
                            0.0
                        } else if *owner == view.owner {
                            self.controls.passenger_turn()
                        } else {
                            self.motion.presented().get(owner).map_or(0.0, |p| {
                                (p.yaw - yaw + std::f32::consts::PI)
                                    .rem_euclid(std::f32::consts::TAU)
                                    - std::f32::consts::PI
                            })
                        };
                        rotation *= glam::Quat::from_rotation_y(-turn);
                        yaw += turn;
                        // A control-seat driver leans into a turn like v21's
                        // SpeedKart rider: the body rolls about the seat's
                        // forward by its steer angle. Positive steer turns
                        // right (the host yaws it nose-right), so a negative
                        // local-z roll tips the head over to the right with it.
                        if vitals.alive
                            && let Some(d) = self.vehicle_assets.definition(&info.definition)
                            && !d.is_actor()
                            && let Some(pose) = view.vehicle_poses.get(&vehicle)
                        {
                            // The host's copy of this driver's prefs, echoed in
                            // the pose: with strafe steering the mouse only looks
                            // around and never pitches the kart.
                            let (strafe, _) = steering_in_use(Some(pose), &self.ui.core.prefs);
                            if matches!(
                                d.seat_role_for(usize::from(seat), strafe),
                                SeatRole::MouseDriver | SeatRole::StrafeDriver
                            ) && let Some(frame) = self.vehicles.frame(vehicle)
                            {
                                let limit = d.max_steering.max(0.01);
                                rotation *= glam::Quat::from_rotation_z(
                                    -RIDER_LEAN_MAX * (frame.steering / limit).clamped(-1., 1.),
                                );
                                // Mouse-steered karts also dip their nose by the
                                // pitch steer (the host's `pitchForce`), so lean
                                // forward with it: a positive pitch steer dips the
                                // nose, which is a positive local-x rotation of the
                                // rider; strafe-steered karts never pitch.
                                if !strafe {
                                    let pitch = (pose.mouse_steering[1] / limit).clamped(-1., 1.);
                                    rotation *=
                                        glam::Quat::from_rotation_x(RIDER_PITCH_LEAN_MAX * pitch);
                                }
                            }
                        }
                        self.mounts.rider_rotations.insert(*owner, rotation);
                        let hands =
                            self.vehicles
                                .hand_holds(&self.vehicle_assets, info, usize::from(seat));
                        if hands.iter().any(Option::is_some) {
                            self.mounts.rider_hands.insert(*owner, hands);
                        }
                        if let Some(aim) =
                            self.vehicles
                                .seat_aim(&self.vehicle_assets, info, usize::from(seat))
                        {
                            self.mounts.rider_aims.insert(*owner, aim);
                        }
                        let overlays = self.vehicles.seat_overlays(
                            &self.vehicle_assets,
                            info,
                            usize::from(seat),
                        );
                        if !overlays.is_empty() {
                            self.mounts.rider_overlays.insert(*owner, overlays);
                        }
                        let velocity = self
                            .vehicles
                            .frame(vehicle)
                            .map_or(Vec3::ZERO, |f| f.velocity);
                        // Every rider faces the seat.
                        self.motion.override_presented(
                            *owner,
                            feet,
                            Some(yaw),
                            rotation * Vec3::Y,
                            velocity,
                            *owner == view.owner,
                        );
                    }
                }
                // Players riding players sit on the mount's mount node,
                // rising and falling with its gait (`mountObject`).
                for (owner, vitals) in &view.vitals {
                    let Some(ride) = vitals.ride else {
                        continue;
                    };
                    let Some(mount) = self.motion.presented().get(&ride.mount).cloned() else {
                        continue;
                    };
                    let Some(point) = view
                        .archetypes
                        .resolve(mount.archetype)
                        .mount_points
                        .get(usize::from(ride.seat))
                    else {
                        continue;
                    };
                    let body = glam::Quat::from_rotation_y(-mount.yaw);
                    let (feet, rotation) =
                        match self.avatar.avatars.get(&ride.mount).and_then(|mesh| {
                            mesh.model_node(&self.avatar.avatar_assets, &point.node)
                        }) {
                            Some(node) => {
                                let (_, turn, offset) = node.to_scale_rotation_translation();
                                (
                                    Vec3::from(mount.feet) + body * offset * mount.scale,
                                    body * turn,
                                )
                            }
                            None => (
                                point.seat(Vec3::from(mount.feet), mount.yaw, mount.scale),
                                body,
                            ),
                        };
                    // A passenger's body turns on the seat by its own
                    // `mRot.z`; the rider steering a bot mount faces it.
                    let turn = if ride.steers {
                        0.0
                    } else if *owner == view.owner {
                        self.controls.passenger_turn()
                    } else {
                        self.motion.presented().get(owner).map_or(0.0, |p| {
                            (p.yaw - mount.yaw + std::f32::consts::PI)
                                .rem_euclid(std::f32::consts::TAU)
                                - std::f32::consts::PI
                        })
                    };
                    let rotation = rotation * glam::Quat::from_rotation_y(-turn);
                    self.mounts.rider_rotations.insert(*owner, rotation);
                    self.motion.override_presented(
                        *owner,
                        feet,
                        Some(mount.yaw + turn),
                        rotation * Vec3::Y,
                        Vec3::from(mount.velocity),
                        *owner == view.owner,
                    );
                }
                self.vehicles.set_passages(&self.motion.passages());
                self.vehicles
                    .prepare(&mut self.vehicle_assets, &view.vehicles);
                // Add-On casings, and debris that is not a vehicle's model,
                // draw as loose item models.
                let mut loose: Vec<_> = self.fx.weapon_shells.model_instances().collect();
                for (model, transform, tint) in self.fx.explosion_debris.models() {
                    if !self
                        .vehicle_assets
                        .push_source_model(model, transform, tint)
                    {
                        loose.push((
                            model.replace('\\', "/").to_ascii_lowercase(),
                            transform,
                            tint,
                        ));
                    }
                }
                self.world_items.set_loose(loose);
                let presented = self.motion.presented();
                let mut loops = BTreeMap::new();
                for (owner, images) in &view.weapons.images {
                    let Some(player) = presented.get(owner) else {
                        continue;
                    };
                    for mounted in images {
                        let sound = self
                            .content
                            .weapons
                            .pack
                            .images
                            .get(&mounted.image)
                            .and_then(|image| image.states.iter().find(|s| s.name == mounted.state))
                            .map(|state| state.sound.as_str())
                            .filter(|sound| !sound.is_empty() && self.audio.is_looping(sound));
                        if let Some(sound) = sound {
                            let seated = sit_posed(view, &self.vehicle_assets, presented, *owner);
                            let eye = view.archetypes.posed_eye(player, seated);
                            loops.insert(
                                (*owner, mounted.hand),
                                (sound.to_string(), eye.to_array()),
                            );
                        }
                    }
                }
                self.audio.sync_image_loops(&loops);
                let mut engines = BTreeMap::new();
                let dt = game_elapsed.as_secs_f32();
                for (id, info) in &view.vehicles {
                    let (Some(d), Some(frame)) = (
                        self.vehicle_assets.definition(&info.definition),
                        self.vehicles.frame(*id),
                    ) else {
                        continue;
                    };
                    // Effective RPM for the simulated transmission: the
                    // client tracks revs per vehicle and shifts up at
                    // redline, so the same looping sound revs and drops
                    // like a geared engine. One gear (the default) is the
                    // old straight speed-to-pitch line.
                    let speed = frame.velocity.length();
                    let state = self.audio.engine_rpms.entry(*id).or_default();
                    let rpm = crate::audio::engine_rpm(state, d, speed, dt);
                    // Layer n plays under the key of its vehicle and n.
                    for (layer, e) in crate::audio::engine_loops(d, info, frame, Some(rpm))
                        .into_iter()
                        .enumerate()
                    {
                        engines.insert(*id | (layer as u64) << 56, e);
                    }
                    // The squeal plays beside the engine, keyed apart from it.
                    if let Some(e) = crate::audio::skid_loop(d, info, frame) {
                        engines.insert(*id | 1 << 63, e);
                    }
                    // Its stereo (set_vehicle_stereo) loops at its body until
                    // cleared or wrecked, keyed apart from the engine's.
                    if let Some(track) = &info.stereo
                        && !info.destroyed
                        && frame.position.is_finite()
                    {
                        engines.insert(
                            *id | 1u64 << 62,
                            crate::audio::EngineLoop {
                                sound: track.clone(),
                                position: frame.position.to_array(),
                                volume: 1.0,
                                pitch: 1.0,
                            },
                        );
                    }
                }
                self.audio.sync_engines(&engines);
                let held = presented
                    .iter()
                    .filter_map(|(owner, player)| {
                        let vitals = view.vitals.get(owner)?;
                        let sound = view
                            .archetypes
                            .resolve(player.archetype)
                            .sounds
                            .jet
                            .as_ref()?;
                        (vitals.alive && vitals.mounted.is_none() && vitals.ride.is_none())
                            .then(|| (*owner, (sound.clone(), player.feet, player.jetting)))
                    })
                    .collect();
                self.audio.sync_held(&held);
            }
        }
        Ok(())
    }

    /// Step 22: the Add-On import, LAN query and firewall fix jobs.
    pub(super) fn poll_background_jobs(&mut self) {
        self.poll_package_reload();
        if let Some(receiver) = &self.addons.add_on_sync {
            let mut notes = vec![];
            let mut done = false;
            loop {
                match receiver.try_recv() {
                    Ok(note) => {
                        done |= note.finished;
                        notes.push(note);
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        done = true;
                        break;
                    }
                }
            }
            if done {
                self.addons.add_on_sync = None;
            }
            if !notes.is_empty() || done {
                let mut view = crate::add_ons::view(&self.content.paths.root);
                let last = notes.iter().rev().find(|n| !n.notice.is_empty());
                if let Some(note) = last {
                    view.notice = note.notice.clone();
                }
                if last.is_some_and(|n| n.finished) {
                    // A conversion that was on, replaced or removed.
                    self.add_ons_changed(view);
                } else {
                    self.show_add_ons(view);
                }
            }
            if done {
                self.resume_after_sync();
            }
        }
        if let Some(receiver) = &self.lobby.lan_query
            && let Some(found) = finished(receiver, "LAN query")
        {
            self.lobby.lan_query = None;
            // A query that died finds nothing rather than spinning forever.
            let found = found.unwrap_or_default();
            self.lobby.lan_hosts.clear();
            let mut servers = Vec::new();
            for (address, beacon) in found.lan {
                if let Ok(certificate) = beacon.certificate_der() {
                    self.lobby
                        .lan_hosts
                        .insert(address.to_string(), certificate);
                    servers.push(ServerInfo {
                        address: address.to_string(),
                        name: plain_chat(&beacon.name),
                        password: false,
                        dedicated: false,
                        ping_ms: None,
                        players: beacon.players,
                        max_players: beacon.max_players,
                        bricks: 0,
                        map: plain_chat(&beacon.map),
                        favorite: false,
                    });
                }
            }
            // Servers joined before or starred, favourites first, with what
            // their game port answered just now.
            let mut saved_rows = Vec::new();
            for (saved, probe) in found.saved {
                let lan = servers
                    .iter_mut()
                    .find(|s| s.address.eq_ignore_ascii_case(&saved.address));
                if let Some(lan) = lan {
                    lan.favorite = saved.favorite;
                    continue;
                }
                let name = if saved.name.is_empty() {
                    saved.address.clone()
                } else {
                    plain_chat(&saved.name)
                };
                let mut row = ServerInfo {
                    address: saved.target().to_string(),
                    name,
                    password: false,
                    dedicated: false,
                    ping_ms: None,
                    players: 0,
                    max_players: 0,
                    bricks: 0,
                    map: String::new(),
                    favorite: saved.favorite,
                };
                match probe {
                    Ok(probe) => {
                        if !probe.listing.name.is_empty() {
                            row.name = plain_chat(&probe.listing.name);
                        }
                        row.map = plain_chat(&probe.listing.map);
                        row.players = probe.listing.players;
                        row.max_players = probe.listing.max_players;
                        row.ping_ms = Some(probe.ping.as_millis().min(9999) as u32);
                    }
                    Err(reason) => row.map = reason,
                }
                saved_rows.push(row);
            }
            // LAN favourites and saved favourites lead the list.
            servers.sort_by_key(|s| !s.favorite);
            saved_rows.sort_by_key(|s| !s.favorite);
            let (favorites, rest): (Vec<_>, Vec<_>) =
                saved_rows.into_iter().partition(|s| s.favorite);
            let mut list = favorites;
            list.extend(servers);
            list.extend(rest);
            self.ui.apply(UiUpdate::LanServers {
                servers: list,
                querying: false,
            });
        }
        if let Some(receiver) = &self.lobby.firewall_fix
            && let Some(result) = finished(receiver, "Firewall fix")
        {
            self.lobby.firewall_fix = None;
            let result = result.unwrap_or_else(|reason| Err(reason.to_string()));
            let (title, text) = match result {
                Ok(()) => (
                    "Windows Firewall",
                    "Blockland ReImagined can now accept friends through Windows Firewall."
                        .to_string(),
                ),
                Err(reason) => ("Windows Firewall", reason),
            };
            self.ui.apply(UiUpdate::MessageBox {
                title: title.into(),
                text,
            });
        }
    }

    /// Step 26, in game only: moving entities, ghosts, liquids, avatar
    /// animation, rider eyes and world effects; sets the audio `listener`.
    /// Every fault here is the session's ([`Self::end_session_on_fault`]).
    fn advance_world_presentation(
        &mut self,
        game_elapsed: Duration,
        third_person: bool,
        listener: &mut bri_audio::Listener,
    ) -> Result<()> {
        if let Some(view) = self
            .net
            .attempt
            .as_ref()
            .filter(|a| a.entered)
            .and_then(|a| a.view.as_ref())
            && let Some(local) = self.motion.presented().get(&view.owner)
            && let Some(meshes) = &self.scene.meshes
            && let Some(building) = &self.build.building
        {
            let presented = self.motion.presented();
            let mut voice_speakers = self.voice.speaking_owners(view.owner);
            voice_speakers.extend(self.audio.speaking_owners());
            // Balls, projectiles, dropped items and package entities move at
            // the frame rate between the host's 20 Hz updates.
            let projectiles = &self.content.weapons.pack.projectiles;
            let passages = self.motion.passages();
            self.ghosts.update(
                game_elapsed.as_secs_f32(),
                view.tick,
                &view.weapons,
                &view.entities,
                |id| {
                    let d = projectiles.get(id)?;
                    // The host's fall per tick, as an acceleration.
                    let gravity =
                        bri_weapons::runtime::fall_per_tick(d) * bri_weapons::TICK_HZ as f32;
                    Some(crate::ghosts::Flight {
                        acceleration: Vec3::NEG_Y * gravity,
                        lifetime: d.lifetime_ticks,
                        // Balls and grenades bounce; the rest stop until the
                        // host says what the contact did.
                        bounce: (d.ballistic && d.elasticity > 0.0).then_some(
                            crate::ghosts::Bounce {
                                elasticity: d.elasticity,
                                friction: d.friction,
                                rest_speed: d.rest_speed,
                            },
                        ),
                    })
                },
                // Through portals as the host flies them.
                |from, to| {
                    crate::ghosts::Hit::first(&passages, from, to, |from, to| {
                        let length = (to - from).length();
                        let hit = building.solid_segment(from, to).ok()??;
                        Some(crate::ghosts::Hit {
                            position: hit.position,
                            normal: hit.normal,
                            fraction: hit.distance / length,
                            carry: None,
                        })
                    })
                },
            );
            // Each shot drawn from its shooter's muzzle as this client draws
            // the gun, closing on the host's path where the aim meets the
            // world (`crate::shot_origins`).
            let world_items = &self.world_items;
            let shown = self.shot_origins.shown(
                self.ghosts.weapons(),
                |actor| {
                    world_items
                        .held_muzzle(actor.0, 0)
                        .or_else(|| world_items.held_muzzle(actor.0, 1))
                },
                |from, direction, most| {
                    building
                        .solid_segment(from, from + direction * most)
                        .ok()
                        .flatten()
                        .map_or(most, |hit| hit.distance)
                },
                |p| {
                    projectiles.get(&p.definition).map_or(0.0, |d| {
                        p.velocity.length() * d.lifetime_ticks as f32 / bri_weapons::TICK_HZ as f32
                    })
                },
            );
            let mut shown = shown;
            let vehicles = &self.vehicles;
            crate::shot_origins::ride_bodies(&mut shown, |target| match target {
                bri_weapons::TargetId::Actor(actor) => presented
                    .get(&actor.0)
                    .map(|p| bri_weapons::attach_frame(Vec3::from(p.feet), p.yaw)),
                bri_weapons::TargetId::Vehicle(id) => {
                    vehicles.frame(id).map(|f| (f.position, f.rotation))
                }
                _ => None,
            });
            let weapons: &bri_sim::session::WeaponView = &shown;
            // Rebuilt only when the liquids or the paint change; they were
            // cloned (textures' names and all) several times every frame.
            let (liquids, waters) = match self.motion.collision() {
                Some(mirror) => {
                    let generation = mirror.water_generation();
                    if self.scene.liquid_cache.as_ref().is_none_or(|c| {
                        c.generation != generation || c.palette != view.world.palette
                    }) {
                        let liquids: Arc<[bri_sim::water::TintedWater]> = mirror
                            .tinted_waters(&view.world.bricks, &view.world.palette)
                            .into();
                        self.scene.liquid_cache = Some(LiquidCache {
                            generation,
                            palette: view.world.palette.clone(),
                            waters: liquids.iter().map(|w| w.water.clone()).collect(),
                            liquids,
                        });
                    }
                    let cache = self.scene.liquid_cache.as_ref().expect("filled above");
                    (cache.liquids.clone(), cache.waters.clone())
                }
                None => (Arc::from(Vec::new()), Arc::from(Vec::new())),
            };
            // Sample every body, including the hidden first-person body, once.
            // Visible geometry and attached items consume these same original nodes.
            Self::update_avatar_animation_inputs(
                &mut self.avatar.avatar_actions,
                &mut self.avatar.avatar_threads,
                &mut self.avatar.avatar_action_images,
                &mut self.fx.weapon_animation_cues,
                &mut self.fx.weapon_animation_drops,
                view,
                game_elapsed.as_secs_f32(),
            );
            self.avatar
                .avatars
                .retain(|owner, _| view.poses.contains_key(owner));
            self.avatar
                .avatar_actions
                .retain(|owner, _| view.poses.contains_key(owner));
            // Corpses past their timeout are no longer drawn.
            let corpses = CombatPresentation::corpse_opacities(view);
            let gone = CombatPresentation::hidden_bodies(view);
            let avatars_span = crate::frame_trace::span("avatars");
            for (owner, player) in presented {
                let appearance = view
                    .avatars
                    .get(owner)
                    .unwrap_or(&self.avatar.avatar_assets.package.defaults);
                // `HorseArmor` players, and archetypes that look like it,
                // draw horse.dts.
                let look = &view.archetypes.resolve(player.archetype).look;
                let model = self
                    .avatar
                    .avatar_assets
                    .has_body(&look.model)
                    .then(|| look.model.clone());
                if self
                    .avatar
                    .avatars
                    .get(owner)
                    .is_none_or(|mesh| &mesh.appearance != appearance || mesh.model != model)
                {
                    let mut mesh = if let Some(model) = &model {
                        self.avatar
                            .avatar_assets
                            .body_mesh(model, appearance.clone())?
                    } else {
                        self.avatar.avatar_assets.mesh(appearance.clone())?
                    };
                    // The drawn mesh is built at render time, and only for
                    // bodies in view (`render_scene`).
                    mesh.defer_mesh = true;
                    mesh.instanced = true;
                    // Outfit changes (spray paint included) keep the running
                    // action thread instead of restarting the clip.
                    if let Some(old) = self
                        .avatar
                        .avatars
                        .get(owner)
                        .filter(|old| old.model == model)
                    {
                        mesh.continue_animation(old);
                    }
                    self.avatar.avatars.insert(*owner, mesh);
                }
                // How the archetype fits the drawn mesh: its sockets and
                // clips, or a box (or no) body the mesh only stands in for.
                let archetype = view.archetypes.resolve(player.archetype);
                let stand_in = model.is_none()
                    && (look.hides_body()
                        || packages_for(&self.addons.package_catalog, view)
                            .is_some_and(|catalog| catalog.model(&look.model).is_some()));
                let mesh = self.avatar.avatars.get_mut(owner).unwrap();
                mesh.set_body_kind(crate::avatar::BodyKind::of(archetype, stand_in));
                crate::avatar::report_body(
                    &archetype.id,
                    &look.model,
                    mesh,
                    &self.avatar.avatar_assets,
                );
                // Death and respawn as of the drawn pose, not the newest vitals.
                let life = view.vitals.get(owner).map(|vitals| {
                    let (tick, spawned) = if *owner == view.owner {
                        view.poses
                            .get(owner)
                            .map_or((u64::MAX, None), |p| (p.tick, Some(p.spawn_tick)))
                    } else {
                        (self.motion.ticked_at(*owner).unwrap_or(u64::MAX), None)
                    };
                    crate::avatar::drawn_life(vitals, tick, spawned)
                });
                // A respawned body starts fresh: no corpse pose, and none of
                // the old body's action or gesture threads.
                let mesh = self.avatar.avatars.get_mut(owner).unwrap();
                if life
                    .and_then(|life| life.body)
                    .is_some_and(|body| mesh.set_body(body))
                {
                    self.avatar.avatar_actions.remove(owner);
                    self.avatar.avatar_threads.remove(owner);
                    self.avatar.avatar_action_images.remove(owner);
                }
                let mut ready_hands = Vec::new();
                let mut hidden_nodes = Vec::new();
                // Where the off hand goes on what the right hand holds.
                let mut support = None;
                if let Some(images) = view.weapons.images.get(owner) {
                    for mounted in images {
                        if mounted.hand == 0 {
                            support = self.world_items.assets().image_support(&mounted.image);
                        }
                        let image = self.content.weapons.pack.images.get(&mounted.image);
                        if let Some(image) = image {
                            hidden_nodes.extend(image.hide_nodes.iter().cloned());
                        }
                        let raised = image.and_then(|image| {
                            image
                                .states
                                .iter()
                                .find(|s| s.name == mounted.state)?
                                .raised_arms
                        });
                        if let Some((right, left)) = raised {
                            ready_hands.extend([(0, right), (1, left)]);
                        } else if let Some(image) = image {
                            if image.both_arms {
                                ready_hands.extend([(0, true), (1, true)]);
                            } else {
                                ready_hands.push((mounted.hand, image.arm_ready));
                            }
                        }
                    }
                }
                self.avatar
                    .avatars
                    .get_mut(owner)
                    .unwrap()
                    .set_hidden_nodes(hidden_nodes);
                // `Player::startSkiing` shows the LSki/RSki nodes in the
                // skier's paint colour, carried by the ski vehicle.
                let skis = view
                    .vitals
                    .get(owner)
                    .and_then(|v| v.mounted)
                    .and_then(|(vehicle, _)| view.vehicles.get(&vehicle))
                    .filter(|info| {
                        self.vehicle_assets
                            .definition(&info.definition)
                            .is_some_and(|d| d.family == bri_vehicles::Family::Skis)
                    })
                    .map(|info| {
                        info.color
                            .or_else(|| view.world.palette.first().copied())
                            .unwrap_or([1.0; 4])
                    });
                self.avatar.avatars.get_mut(owner).unwrap().set_skis(skis);
                let dead = life.is_some_and(|life| life.dead);
                // A body whose archetype has a ragdoll goes limp where it
                // died, in the pose it was drawn in the frame before.
                let ragdoll = archetype.look.ragdoll.as_ref();
                if !dead {
                    self.fx.ragdolls.stop(*owner);
                }
                let limp = dead && ragdoll.is_some() && !self.fx.ragdolls.is_refused(*owner);
                self.avatar.avatars.get_mut(owner).unwrap().set_dead(dead);
                // A dead body fades out over its last `corpse_fade` seconds.
                let opacity = corpses.get(owner).copied().flatten().unwrap_or(1.0);
                self.avatar
                    .avatars
                    .get_mut(owner)
                    .unwrap()
                    .set_opacity(opacity);
                // Only the player's own first-person image follows the arm.
                self.avatar.avatars.get_mut(owner).unwrap().wants_unacted = *owner == view.owner;
                // `Armor::onMount` applies the mount's look limits; the Tank's
                // gunner rides TankTurretPlayer, so it takes that datablock's.
                let look_limits = view
                    .vitals
                    .get(owner)
                    .and_then(|v| v.mounted)
                    .and_then(|(vehicle, seat)| {
                        let info = view.vehicles.get(&vehicle)?;
                        let d = self.vehicle_assets.definition(&info.definition)?;
                        if d.seat_role(usize::from(seat)) == SeatRole::Gunner
                            && d.attachment_mount.is_some()
                        {
                            return self
                                .vehicle_assets
                                .definition("v20.vehicle.tankturretplayer")
                                .map(|t| t.look_limits);
                        }
                        Some(d.look_limits)
                    })
                    // A rule's `setLookLimits` for the body.
                    .or_else(|| view.vitals.get(owner).and_then(|v| v.look_limits));
                let held = crate::avatar::HeldToolPose::from_mounted_images(ready_hands);
                let threads = self
                    .avatar
                    .avatar_threads
                    .get(owner)
                    .filter(|_| !dead)
                    .cloned()
                    .unwrap_or_default();
                let riding = view
                    .vitals
                    .get(owner)
                    .is_some_and(|v| v.mounted.is_some() || v.ride.is_some());
                let mounted_seat = view
                    .vitals
                    .get(owner)
                    .filter(|_| !dead)
                    .and_then(|v| v.mounted)
                    .and_then(|(vehicle, seat)| {
                        let info = view.vehicles.get(&vehicle)?;
                        if info.destroyed || info.turret_broken {
                            return None;
                        }
                        self.vehicle_assets
                            .definition(&info.definition)?
                            .seats
                            .get(usize::from(seat))
                    });
                let seat_ready = seat_ready_matches(
                    mounted_seat,
                    view.weapons.images.get(owner).map(Vec::as_slice),
                );
                // A hand holding a tool lets go of the wheel grip it would
                // otherwise hold; stowing the tool resumes the grip. An
                // aim-locked image (a flashlight) re-poses its own hand
                // toward the view instead, unless a seat control owns that
                // hand already.
                let held_pose = if dead {
                    self.combat.hugging.remove(owner);
                    crate::avatar::HeldToolPose::None
                } else {
                    self.combat.hug_pose(*owner, held)
                };
                let mut seat_holds = self
                    .mounts
                    .rider_hands
                    .get(owner)
                    .copied()
                    .filter(|_| !dead)
                    .unwrap_or_default();
                if !dead && let Some(images) = view.weapons.images.get(owner) {
                    for mounted in images {
                        let hand = usize::from(mounted.hand);
                        if hand >= 2 || seat_holds[hand].is_some() {
                            continue;
                        }
                        let Some(lock) = self
                            .content
                            .weapons
                            .pack
                            .images
                            .get(&mounted.image)
                            .and_then(|image| image.aim_lock)
                        else {
                            continue;
                        };
                        let Some(barrel) = self
                            .world_items
                            .assets()
                            .aim_lock_barrel(&mounted.image, lock.axis)
                        else {
                            continue;
                        };
                        // Where this holder aims: the body's aim without
                        // held free-look, so Free Look never twists an
                        // aim-locked hand through the arm.
                        let look_dir = if *owner == view.owner {
                            let (yaw, pitch) = self.controls.action_angles();
                            glam::Quat::from_rotation_y(-yaw)
                                * glam::Quat::from_rotation_x(pitch)
                                * glam::Vec3::NEG_Z
                        } else {
                            glam::Quat::from_rotation_y(-player.yaw)
                                * glam::Quat::from_rotation_x(player.pitch)
                                * glam::Vec3::NEG_Z
                        };
                        if let Some(hold) =
                            self.avatar.avatars.get_mut(owner).unwrap().aim_lock_hold(
                                &self.avatar.avatar_assets,
                                hand,
                                barrel,
                                look_dir,
                                lock.max_degrees.to_radians(),
                            )
                        {
                            seat_holds[hand] = Some(hold);
                        }
                    }
                }
                let input = crate::avatar::AvatarAnimationInput {
                    seat_ready,
                    seat_fallback_hip: mounted_seat
                        .and_then(|_| self.mounts.rider_fallback_hips.get(owner).copied()),
                    look_limits,
                    mount_rotation: self.mounts.rider_rotations.get(owner).copied(),
                    seat_aim: self.mounts.rider_aims.get(owner).copied().filter(|_| !dead),
                    seat_overlays: self
                        .mounts
                        .rider_overlays
                        .get(owner)
                        .cloned()
                        .filter(|_| !dead)
                        .unwrap_or_default(),
                    hand_holds: held_pose.release_seat_holds(seat_holds),
                    support,
                    held_tool_pose: held_pose,
                    action: self
                        .avatar
                        .avatar_actions
                        .get(owner)
                        .cloned()
                        .filter(|_| !dead),
                    gesture: threads[3].clone(),
                    voice_talking: !dead && voice_speakers.contains(owner),
                    body: [threads[0].clone(), threads[1].clone()],
                    dead: dead && !limp,
                    death: view
                        .vitals
                        .get(owner)
                        .and_then(|v| v.death)
                        .filter(|_| dead && !limp),
                    sitting: !dead && sit_posed(view, &self.vehicle_assets, presented, *owner),
                    seat_pose: mounted_seat.and_then(|s| s.rider_pose.clone()),
                    // Riders hold `root` (`Armor::onMount` sets the action
                    // thread to root and mountThread on thread 0); they do
                    // not run, jump or fall with their mount's motion.
                    tick_state: if riding {
                        Some(bri_sim::player::PlayerState {
                            velocity: [0.0; 3],
                            grounded: true,
                            jetting: false,
                            crouched: false,
                            ..player.clone()
                        })
                    } else {
                        self.motion.ticked(*owner).cloned()
                    },
                    water_coverage: bri_sim::water::deepest(
                        &waters,
                        player.feet,
                        bri_sim::water::body_height(
                            player,
                            &view.archetypes.tuning(player.archetype, player.scale),
                        ),
                    )
                    .map_or(0.0, |(_, c)| c),
                    // A rider's controller does not run, so its last
                    // intent says nothing about the seat.
                    lean_tilt: if riding || dead {
                        0.0
                    } else {
                        player
                            .lean_body_tilt(&view.archetypes.tuning(player.archetype, player.scale))
                    },
                    intent_clip: player.controller.filter(|_| !riding).and_then(|c| {
                        view.archetypes
                            .resolve(player.archetype)
                            .look
                            .intent_clips
                            .get(&c.intent)
                            .cloned()
                    }),
                };
                let avatar = self.avatar.avatars.get_mut(owner).unwrap();
                avatar.screen_height = self
                    .view
                    .rendered_camera
                    .zip(self.view.pixels_per_unit)
                    .map(|((eye, _, _), ppu)| {
                        let height = bri_sim::water::body_height(
                            player,
                            &view.archetypes.tuning(player.archetype, player.scale),
                        );
                        height * ppu / eye.distance(Vec3::from(player.feet)).max(0.01)
                    });
                let posed = avatar.pose_with_animation(
                    &self.avatar.avatar_assets,
                    player,
                    self.avatar.animation_time,
                    &input,
                );
                if limp && posed.is_ok() {
                    if !self.fx.ragdolls.is_live(*owner) {
                        let started = Self::start_ragdoll(
                            &mut self.fx.ragdolls,
                            avatar,
                            &self.avatar.avatar_assets,
                            ragdoll.expect("limp bodies have a ragdoll"),
                            *owner,
                            player,
                            view,
                        );
                        self.cosmetic_faults.absorb("ragdoll", started);
                    }
                    let nodes = self.fx.ragdolls.nodes(*owner);
                    if !nodes.is_empty() {
                        avatar.override_nodes(&self.avatar.avatar_assets, &nodes);
                    }
                }
                // Add-On code (`avatar.pose`) may draw the body its own way:
                // a ragdoll, a dance. Only the drawing changes.
                if posed.is_ok()
                    && let Some(nodes) = self.addons.client_code.pose(*owner)
                {
                    avatar.override_nodes(&self.avatar.avatar_assets, nodes);
                }
                for clip in avatar.take_started_clips() {
                    self.fx.clip_sounds.started(
                        &view.archetypes.resolve(player.archetype).sounds,
                        &clip,
                        player.feet,
                    );
                }
                // Footfalls the clip marks sound as the clip goes by them, on
                // the surface under the foot they name.
                if let Some(span) = avatar.take_clip_span() {
                    let sounds = &view.archetypes.resolve(player.archetype).sounds;
                    let feet = Vec3::from(player.feet);
                    let avatar_assets = &self.avatar.avatar_assets;
                    for fall in self.fx.footsteps.on_clip(
                        *owner,
                        sounds,
                        &span,
                        |event| match event
                            .foot
                            .as_deref()
                            .and_then(|name| avatar.world_node(avatar_assets, name))
                        {
                            Some(node) => {
                                let node = node.w_axis.truncate();
                                [node.x, feet.y, node.z]
                            }
                            None => feet.to_array(),
                        },
                        |at| {
                            let at = Vec3::from(at);
                            // On a ladder the rungs say what it sounds like.
                            if player.posture.climbing
                                && let Some(kind) = building.climb_surface_at(at + Vec3::Y * 0.5)
                            {
                                return kind.to_string();
                            }
                            building
                                .surface_at(at + Vec3::Y * 0.5, at - Vec3::Y)
                                .ok()
                                .flatten()
                                .map_or(bri_content::surface::DEFAULT, |(_, kind)| kind)
                                .to_string()
                        },
                    ) {
                        play_footfall(&mut self.audio, &fall);
                        leave_foot_contact(&mut self.fx, &self.item_assets, &fall);
                    }
                }
                avatar.remember_drawn_offset(gone.contains(owner));
                self.cosmetic_faults.absorb(
                    "avatar pose",
                    posed.with_context(|| format!("player {owner}")),
                );
            }
            drop(avatars_span);
            self.mounts.posed_eye = Self::posed_eye(
                &self.avatar.avatars,
                &self.avatar.avatar_assets,
                &self.vehicle_assets,
                &self.vehicles,
                view,
                local,
                self.motion.local_eye(),
            );
            let sync_span = crate::frame_trace::span("effects sync");
            self.fx.effects.observe_deaths(&self.fx.brick_kills);
            let synced = self.fx.effects.sync(view.world.clone(), meshes);
            drop(sync_span);
            self.cosmetic_faults.absorb("world effects", synced);
            self.foliage.advance(game_elapsed);
            // Match the actual view for flare occlusion, including third-person camera collision.
            let (eye, yaw, pitch, roll) = Self::view_camera(
                &self.controls,
                presented,
                building,
                self.motion.collision(),
                &self.vehicle_assets,
                &self.vehicles,
                view,
                local,
                self.local_eye()
                    .unwrap_or_else(|| view.archetypes.eye(local)),
                &self.motion.passages(),
                orbit_drawn_offset(&self.controls, &self.avatar.avatars),
            )?;
            let (forward, view_right, view_up) = rolled_view_basis(yaw, pitch, roll);
            self.view.observer_eye = self.controls.observer().map(|_| eye);
            *listener = bri_audio::Listener {
                position: eye.to_array(),
                forward: forward.to_array(),
                up: view_up.to_array(),
            };
            // What is seen through a portal is heard through it.
            self.audio.hear_through(crate::portal_view::hearing(
                &self.motion.passages(),
                listener,
            ));
            // v20 tints the screen with the liquid the camera is in, and
            // colours player splashes and froth with the liquid they touch.
            self.ui
                .apply(UiUpdate::Underwater(bri_sim::water::screen_tints(
                    &liquids, eye,
                )));
            self.fx.actor_effects.set_liquids(liquids, waters);
            let (local_view_yaw, local_view_pitch) = self.controls.view_angles();
            self.world_items.set_palette(&view.world.palette);
            self.world_items.set_render_my_items(
                self.ui
                    .core
                    .prefs
                    .bool_or("$pref::Player::renderMyItems", true),
            );
            self.fx.weapon_effects.set_palette(&view.world.palette);
            // Shots' trails, spray, smoke and sparks fly on through portals.
            let passages = self.motion.passages();
            self.fx.weapon_effects.set_passages(&passages);
            self.fx.effects.world.set_passages(&passages);
            self.fx.actor_effects.set_passages(&passages);
            self.fx.brick_debris.set_passages(&passages);
            // drawn_controls is cloned from these controls after presentation.
            self.world_items.set_first_person_fov(self.controls.fov());
            if let Some(mine) = self.avatar.avatars.get(&view.owner) {
                self.world_items.set_wearer_colors(&mine.appearance.colors);
            }
            let items = self.world_items.sync(
                weapons,
                crate::world_items::WorldItemFrame {
                    tick: view.tick,
                    seconds: self.avatar.animation_time,
                    eye,
                    local_owner: Some(view.owner),
                    first_person: !third_person,
                    // Mirrors, metal and shadows show the player's own
                    // items as others see them, not at the eye.
                    reflected_self: true,
                    held_values: held_values(self.net.held_ammo.as_ref()),
                },
                |owner| {
                    let avatar = self.avatar.avatars.get(&owner)?;
                    let player = presented.get(&owner)?;
                    // Torque draws a first-person image in the eye's frame,
                    // and the eye is the camera: it pitches, rolls and loops
                    // with any seat, so the image stays where it sits on
                    // screen.
                    let own_view = owner == view.owner && !third_person;
                    let eye = if own_view {
                        // The body's weapon sway and bob ride the view.
                        crate::controls::view_frame(eye, yaw, pitch, roll).map(|frame| {
                            let frame = match self.controls.view_model_sway() {
                                Some(sway) => frame * sway,
                                None => frame,
                            };
                            match self.controls.view_model_sights() {
                                Some(sights) => frame * sights,
                                None => frame,
                            }
                        })
                    } else {
                        let (yaw, pitch) = if owner == view.owner {
                            (local_view_yaw, local_view_pitch)
                        } else {
                            (player.yaw, player.pitch)
                        };
                        avatar.eye_transform(&self.avatar.avatar_assets, yaw, pitch)
                    }?;
                    Some(crate::world_items::MountPose {
                        eye,
                        // The hands are the body's hand sockets, and an
                        // image for a hand the body has no socket for is not
                        // drawn. Torque mounts an image whose other mount
                        // point has no `mountN` node (the dribbled
                        // basketball's Mount8) at the player's own transform.
                        mounts: (0..32)
                            .filter_map(|n| {
                                let aim = if owner == view.owner {
                                    local_view_pitch
                                } else {
                                    player.pitch
                                };
                                // A fitted body's hand in first person is
                                // where it holds from its eye, on screen.
                                let node = own_view
                                    .then(|| avatar.first_person_hand(n as usize))
                                    .flatten()
                                    .map(|hand| eye * hand)
                                    .or_else(|| {
                                        avatar.mount_socket(
                                            &self.avatar.avatar_assets,
                                            n as usize,
                                            aim,
                                        )
                                    });
                                match node {
                                    Some(node) => Some((n, node)),
                                    None if n < 2 => None,
                                    None => Some((n, avatar.body_transform())),
                                }
                            })
                            .collect(),
                        actions: (0..32)
                            .filter_map(|n| {
                                Some((
                                    n,
                                    avatar.mount_action(&self.avatar.avatar_assets, n as usize)?,
                                ))
                            })
                            .collect(),
                        velocity: Vec3::from_array(player.velocity),
                        straddle: body_straddle(&self.vehicles, view, &passages, owner, avatar),
                    })
                },
            );
            self.cosmetic_faults.absorb("held and dropped items", items);
            // Ropes the held image draws (`Image::rope`), from its muzzle
            // to where the rope is tied.
            let ropes: Vec<_> = presented
                .iter()
                .filter_map(|(owner, player)| {
                    let tether = player.tether.as_ref()?;
                    Some(crate::weapon_effects::HeldRope {
                        owner: *owner,
                        image: self.world_items.held_image(*owner, 0)?.to_owned(),
                        from: self.world_items.held_muzzle(*owner, 0)?,
                        to: Vec3::from(tether.anchor),
                    })
                })
                .collect();
            let ropes = self
                .fx
                .weapon_effects
                .sync_ropes(&ropes, game_elapsed.as_secs_f32());
            self.cosmetic_faults.absorb("held ropes", ropes);
            let parts = Self::update_weapon_effect_parts(
                &mut self.fx.weapon_effects,
                &mut self.fx.weapon_cues,
                &self.world_items,
                Some(building),
                weapons,
                game_elapsed.as_secs_f32(),
                |owner| {
                    view.vitals
                        .get(&owner)
                        .map(|v| v.image_light_flicker)
                        .unwrap_or(0.)
                },
            );
            self.cosmetic_faults.absorb("weapon effects", parts);
            for (profile, point, seed) in self.fx.weapon_effects.take_contact_audio(|impact| {
                crate::weapon_effects::contact_surface(building, impact)
            }) {
                self.audio.contact_profile(&profile, point, seed);
            }

            let lamp_effects = self
                .vehicles
                .lamp_effects(&self.vehicle_assets, &view.vehicles);
            let lamps = self.fx.weapon_effects.sync_attached_lights(&lamp_effects);
            self.cosmetic_faults.absorb("vehicle lamp effects", lamps);
            let trails = self
                .fx
                .actor_effects
                .update_debris_trails(&self.fx.explosion_debris.trails());
            self.cosmetic_faults.absorb("explosion debris", trails);
            // Show Jets in First Person (`$pref::Player::renderMyJets`, off
            // in v20): one's own jets stay out of one's own eye in first
            // person, but mirrors and portals still show them.
            let own_jets_hidden = !third_person
                && !self
                    .ui
                    .core
                    .prefs
                    .bool_or("$pref::Player::renderMyJets", false);
            self.fx
                .actor_effects
                .set_own_eye(own_jets_hidden.then_some(view.owner));
            let actors = Self::update_actor_effects(
                &mut self.fx.actor_effects,
                &mut self.fx.weapon_shells,
                &self.avatar.avatar_assets,
                &self.avatar.avatars,
                &self.vehicles,
                &self.vehicle_assets,
                view,
                presented,
                game_elapsed.as_secs_f32(),
                // `fxLight::TestLOS` casts from the camera to the flare,
                // ignoring the player carrying it.
                |at| {
                    Ok(eye.distance(at) < bri_fx_runtime::FLARE_MAX_DISTANCE
                        && building.effect_visible(bri_world::BrickId::MAX, eye, at)?)
                },
                |from, direction, length| {
                    let hit = building.target(from, direction, length).ok()??;
                    Some((hit.distance, hit.normal))
                },
            );
            self.cosmetic_faults
                .absorb("player and vehicle effects", actors);
            self.fx.explosion_shapes.advance(game_elapsed.as_secs_f32());
            self.fx.beams.advance(game_elapsed.as_secs_f32());
            self.fx
                .weapon_effects
                .advance_contrails(game_elapsed.as_secs_f32(), eye);
            self.fx.body_flashes.advance(game_elapsed.as_secs_f32());
            self.fx.body_shells.advance(game_elapsed.as_secs_f32());
            let movers = &self.fx.map_movers;
            self.fx.decals.advance_following(
                game_elapsed.as_secs_f32(),
                |brick| building.brick_stands(brick),
                |id| movers.transform_by_id(id),
            );
            // Bodies with their own footfalls step and land where they are
            // drawn; riders and sitters do neither.
            let walking = presented
                .values()
                .filter(|p| {
                    view.vitals
                        .get(&p.owner)
                        .is_none_or(|v| v.mounted.is_none() && v.ride.is_none() && !v.sitting)
                })
                .map(crate::footsteps::Walk::from);
            for fall in self.fx.footsteps.update(
                game_elapsed.as_secs_f32(),
                walking,
                &view.archetypes,
                |feet| {
                    let feet = Vec3::from(feet);
                    building
                        .surface_at(feet + Vec3::Y * 0.5, feet - Vec3::Y)
                        .ok()
                        .flatten()
                        .map_or(bri_content::surface::DEFAULT, |(_, kind)| kind)
                        .to_string()
                },
            ) {
                play_footfall(&mut self.audio, &fall);
                leave_foot_contact(&mut self.fx, &self.item_assets, &fall);
            }
            for (sound, at) in self.fx.clip_sounds.advance(game_elapsed.as_secs_f32()) {
                self.audio.profile(&sound, bri_audio::Placement::World(at));
            }
            // Slipping tyres throw up what the surface under them says.
            let drawn: Vec<_> = view
                .vehicles
                .iter()
                .filter(|(_, info)| !info.destroyed)
                .filter_map(|(id, info)| {
                    Some((
                        *id,
                        self.vehicle_assets.definition(&info.definition)?,
                        self.vehicles.frame(*id)?,
                    ))
                })
                .collect();
            // Slipping tyres streak dark marks on the ground beneath them.
            self.fx.skid_marks.update(&drawn, &mut self.fx.decals);
            for burst in self
                .fx
                .wheel_contacts
                .update(game_elapsed.as_secs_f32(), drawn, |at| {
                    building
                        .surface_at(at + Vec3::Y * 0.5, at - Vec3::Y)
                        .ok()
                        .flatten()
                        .map_or(bri_content::surface::DEFAULT, |(_, kind)| kind)
                        .to_string()
                })
            {
                let transform = bri_fx_runtime::SourceTransform {
                    position: burst.position,
                    ..Default::default()
                };
                if let Some(effect) = &burst.effect
                    && self.fx.weapon_effects.resolves(effect)
                    && let Err(error) =
                        self.fx
                            .weapon_effects
                            .burst_at_input(effect, transform, burst.input)
                {
                    bri_console::warn(format!("Wheel contact effect {effect}: {error:#}"));
                }
                if let Some(sound) = &burst.sound {
                    self.audio.profile(
                        sound,
                        bri_audio::Placement::World(burst.position.to_array()),
                    );
                }
            }
            self.fx
                .explosion_debris
                .advance(game_elapsed.as_secs_f32(), |from, to| {
                    let delta = to - from;
                    let length = delta.length();
                    if length < 1e-5 {
                        return None;
                    }
                    let hit = building.target(from, delta / length, length).ok()??;
                    Some(crate::weapon_debris::DebrisHit {
                        fraction: (hit.distance / length).clamped(0., 1.),
                        normal: hit.normal.normalize_or(Vec3::Y),
                        surface: None,
                    })
                });
            let mut shells = Vec::new();
            for request in self.fx.weapon_effects.take_host_requests() {
                match request {
                    crate::weapon_effects::HostRequest::Shell(cue) => shells.push(cue),
                    crate::weapon_effects::HostRequest::Animation(cue) => {
                        if let bri_sim::presentation::CueKind::WeaponAnimation {
                            actor,
                            thread: 0,
                            sequence,
                            image_hand: Some(hand),
                        } = &cue.kind
                        {
                            self.world_items
                                .restart_image_sequence(*actor, *hand, sequence);
                        }
                    }
                }
            }
            let world_items = &self.world_items;
            let eject = |actor: u64, image: &str, hand: u8| {
                world_items
                    .mounted_node(actor, hand, image, "ejectPoint")
                    .or_else(|_| world_items.mounted_node(actor, hand, image, "muzzlePoint"))
                    .ok()
            };
            let mut model_shells = Vec::new();
            for cue in shells {
                if let bri_sim::presentation::CueKind::WeaponShell { actor, image, hand } =
                    &cue.kind
                    && let Some(effect) = self
                        .content
                        .weapons
                        .pack
                        .images
                        .get(image)
                        .map(|i| i.shell_effect.as_str())
                        .filter(|e| !e.is_empty())
                {
                    if let Some(at) = eject(*actor, image, *hand) {
                        let (_, rotation, position) = at.to_scale_rotation_translation();
                        let result = self.fx.weapon_effects.burst_at(
                            effect,
                            bri_fx_runtime::SourceTransform {
                                position,
                                rotation: rotation
                                    * glam::Quat::from_rotation_arc(Vec3::Y, Vec3::NEG_Z),
                                velocity: presented
                                    .get(actor)
                                    .map_or(Vec3::ZERO, |p| Vec3::from(p.velocity)),
                            },
                        );
                        self.cosmetic_faults.absorb("ejection effects", result);
                    } else {
                        self.fx.weapon_effects.defer_shell(cue, view.tick);
                    }
                } else {
                    model_shells.push(cue);
                }
            }
            // The first casings thrown say where they start against where
            // their owner stands, so a casing thrown far from its gun shows.
            for cue in &model_shells {
                if self.fx.casings_told >= 8 {
                    break;
                }
                if let bri_sim::presentation::CueKind::WeaponShell { actor, image, hand } =
                    &cue.kind
                {
                    self.fx.casings_told += 1;
                    let owner = presented.get(actor).map(|p| Vec3::from(p.feet));
                    match eject(*actor, image, *hand) {
                        Some(at) => {
                            let start = at.w_axis.truncate();
                            eprintln!(
                                "Casing thrown for actor {actor} ({image}): eject node at {start:?}, owner's feet {owner:?}, {:?} apart",
                                owner.map(|feet| feet.distance(start))
                            );
                        }
                        None => eprintln!(
                            "Casing thrown for actor {actor} ({image}): no eject or muzzle node to start from yet"
                        ),
                    }
                }
            }
            let queued = self.fx.weapon_shells.cues(&model_shells, eject, |actor| {
                presented
                    .get(&actor)
                    .map_or((Vec3::ZERO, 0.), |p| (Vec3::from(p.velocity), p.yaw))
            });
            self.cosmetic_faults.absorb("gun casings", queued);
            let moved =
                self.fx
                    .weapon_shells
                    .advance(game_elapsed.as_secs_f32(), eject, |from, to| {
                        let delta = to - from;
                        let length = delta.length();
                        if length < 1e-5 {
                            return None;
                        }
                        let (hit, surface) = building.surface_at(from, to).ok()??;
                        Some(crate::weapon_debris::DebrisHit {
                            fraction: (hit.distance / length).clamped(0., 1.),
                            normal: hit.normal.normalize_or(Vec3::Y),
                            surface: Some(surface.to_owned()),
                        })
                    });
            self.cosmetic_faults.absorb("gun casings", moved);
            for (sound, at) in self.fx.weapon_shells.take_sounds() {
                self.audio.profile(&sound, bri_audio::Placement::World(at));
            }
            self.audio
                .sync_projectiles(&weapons.projectiles, &self.content.weapons.pack);
            // Physics Quality (or the console's maxdebris) picks the limit.
            let limit = bri_ui::screens::options::debris_limit(&self.ui.core.prefs);
            if limit != self.fx.brick_debris.limit() {
                self.fx.brick_debris.set_limit(limit);
            }
            let debris_span = crate::frame_trace::span("brick debris");
            let changes_span = crate::frame_trace::span("debris changes");
            let kills = std::mem::take(&mut self.fx.brick_kills);
            self.audio.observe_music_deaths(&kills);
            let thrown = self.fx.brick_debris.cues(&kills, building);
            // A kill announced after its brick started fading out stops the
            // fade (see the chunk rebuild's `observe`), and a dead brick
            // leaves its drawn chunk this frame.
            for cue in &kills {
                if let bri_sim::presentation::CueKind::BrickKill { brick, .. } = cue.kind {
                    self.fx.brick_fades.settle(brick);
                    if self.fx.brick_debris.is_dead(brick) {
                        self.scene
                            .chunk_hides
                            .entry(brick)
                            .or_insert((crate::world_chunks::chunk_key(cue.position), false));
                    }
                }
            }
            settle_blasted(&mut self.fx.brick_fades, &view.world.bricks, &kills);
            if self
                .cosmetic_faults
                .absorb("brick debris", thrown)
                .unwrap_or(0)
                > 0
            {
                // Newly dead bricks are not hidden bricks to reveal.
                self.gpu.hidden_uploaded = None;
            }
            drop(changes_span);
            // Debris and Add-On bodies are local and cosmetic: everyone
            // drawn here shoves them, and nothing about them goes back to
            // the server.
            let queries_span = crate::frame_trace::span("debris hit queries");
            let bodies = self.addons.client_code.has_bodies();
            let (pushers, shots) = if !self.fx.brick_debris.is_empty() || bodies {
                let pushers = Self::pushers(
                    self.motion.presented(),
                    view,
                    &self.vehicles,
                    &self.vehicle_assets,
                );
                let shots: Vec<_> = weapons
                    .fired()
                    .map(|p| crate::local_physics::Shot {
                        id: p.id,
                        position: p.position,
                        velocity: p.velocity,
                    })
                    .collect();
                (pushers, shots)
            } else {
                (Vec::new(), Vec::new())
            };
            if !self.fx.brick_debris.is_empty() {
                self.fx.brick_debris.push(&pushers);
                self.fx.brick_debris.shots(&shots);
            }
            drop(queries_span);
            self.fx
                .brick_debris
                .set_audio_listener(Vec3::from(listener.position));
            let models_span = crate::frame_trace::span("debris model readiness");
            self.fx.brick_debris.prepare_models(&self.fx.debris_models);
            drop(models_span);
            let moved = self
                .fx
                .brick_debris
                .advance(game_elapsed.as_secs_f32().min(0.25), building);
            self.cosmetic_faults.absorb("brick debris", moved);
            for sound in self.fx.brick_debris.take_audio() {
                self.audio
                    .contact_shaped(&sound.profile, sound.point, sound.seed, sound.voice);
            }
            drop(debris_span);
            if !self.fx.ragdolls.is_empty() {
                let _span = crate::frame_trace::span("ragdolls");
                self.fx
                    .ragdolls
                    .retain(|owner| view.poses.contains_key(&owner));
                let moved = self
                    .fx
                    .ragdolls
                    .advance(game_elapsed.as_secs_f32().min(0.25), building);
                self.cosmetic_faults.absorb("ragdolls", moved);
            }
            if bodies {
                let _span = crate::frame_trace::span("Add-On bodies");
                // A corpse does not shove bodies: it may be the one lying in
                // them (a ragdoll drawn over it).
                let alive: Vec<_> = pushers
                    .iter()
                    .filter(|p| {
                        p.id & 1 << 63 != 0 || view.vitals.get(&p.id).is_none_or(|v| v.alive)
                    })
                    .cloned()
                    .collect();
                self.addons
                    .client_code
                    .set_audio_listener(Vec3::from(listener.position));
                let moved = self.addons.client_code.advance_physics(
                    game_elapsed.as_secs_f32().min(0.25),
                    building,
                    &alive,
                    &shots,
                );
                self.cosmetic_faults.absorb("Add-On bodies", moved);
                for sound in self.addons.client_code.take_audio() {
                    self.audio
                        .contact_shaped(&sound.profile, sound.point, sound.seed, sound.voice);
                }
            }
            self.fx
                .brick_fades
                .advance(game_elapsed.as_secs_f32(), &self.scene.chunks_left_out);
            // The avatar/image shell and sequence playback APIs are still a host
            // boundary. Retain requests in the adapter and expose its queue-drop
            // diagnostics; do not claim these have been rendered or played.
            let effects_span = crate::frame_trace::span("effects");
            let advanced = self.fx.effects.advance_with_debris(
                game_elapsed.as_secs_f32(),
                eye,
                Vec3::ZERO,
                &self.fx.brick_debris,
                |id, from, to| building.effect_visible(id, from, to),
            );
            drop(effects_span);
            self.cosmetic_faults.absorb("world effects", advanced);
            self.audio
                .sync_music_with_debris(&view.world.bricks, &self.fx.brick_debris);
            let _weather_span = crate::frame_trace::span("weather");
            let weather = self.weather.advance(
                game_elapsed.as_secs_f32(),
                bri_weather::CameraState {
                    position: eye,
                    forward,
                    right: view_right,
                    up: view_up,
                    velocity: Vec3::from_array(local.velocity),
                },
                building,
            );
            self.cosmetic_faults.absorb("weather", weather);
        }
        Ok(())
    }
}

/// A footfall's sound, at the volume and reach its mark gave it.
fn play_footfall(audio: &mut crate::audio::ClientAudio, fall: &crate::footsteps::Footfall) {
    audio.profile_shaped(
        &fall.sound,
        bri_audio::Placement::World(fall.at),
        crate::audio::Voice {
            volume: fall.volume,
            radius: fall.radius,
            ..crate::audio::Voice::AS_AUTHORED
        },
    );
}

/// What a footfall leaves where it landed ([`bri_sim::archetype::Sounds::contacts`]):
/// a burst of dust and a mark on the ground.
fn leave_foot_contact(
    fx: &mut fx::Effects,
    item_assets: &crate::items::ItemAssets,
    fall: &crate::footsteps::Footfall,
) {
    let Some(contact) = &fall.contact else {
        return;
    };
    let at = Vec3::from(fall.at);
    if let Some(effect) = &contact.effect
        && fx.weapon_effects.resolves(effect)
        && let Err(error) = fx.weapon_effects.burst_at_input(
            effect,
            bri_fx_runtime::SourceTransform {
                position: at,
                ..Default::default()
            },
            1.0,
        )
    {
        bri_console::warn(format!("Footfall effect {effect}: {error:#}"));
    }
    if let Some(print) = &contact.decal {
        let decal = bri_weapons::Decal {
            blend: bri_weapons::DecalBlend::Alpha,
            texture: Some(print.texture.clone()),
            surfaces: Default::default(),
            profiles: Default::default(),
            require_profile: false,
            fade_seconds: None,
            rotation_degrees: 0.0,
            size: print.size,
            color: print.color,
            seconds: print.seconds,
        };
        // A mark whose texture did not load shows nothing.
        if let Some(image) = item_assets.texture(&print.texture) {
            fx.decals
                .add_textured(None, at, Vec3::Y, &decal, 1.0, Some(image));
        }
    }
}

/// What the local player's held gun shows on its own model's live digits.
fn held_values(ammo: Option<&bri_sim::session::HeldAmmo>) -> bri_content::shape::LiveValues {
    ammo.map_or_else(Default::default, |a| bri_content::shape::LiveValues {
        rounds: a.rounds,
        reserve: a.reserve,
        magazine: Some(a.size),
    })
}

/// The frame adapter uses actual mounted slots/IDs, with one overflow sentinel.
/// The seat/owned-clip and body-role guards remain separate from this mapping.
fn seat_ready_matches(
    seat: Option<&bri_vehicles::schema::Seat>,
    images: Option<&[bri_sim::session::MountedImage]>,
) -> bri_vehicles::schema::SeatReadyMatches {
    let Some(seat) = seat.filter(|s| s.rider_ready_policy.is_some()) else {
        return Default::default();
    };
    let images: Vec<_> = images
        .into_iter()
        .flatten()
        .take(bri_vehicles::schema::SEAT_READY_IMAGE_SLOTS + 1)
        .map(|m| (m.hand, m.image.as_str()))
        .collect();
    seat.ready_matches(&images)
}

impl App {
    /// Make `owner`'s dead body limp where it stands, from the pose it is
    /// drawn in, set moving by the death it died.
    fn start_ragdoll(
        ragdolls: &mut crate::ragdoll::Ragdolls,
        avatar: &mut crate::avatar::AvatarMesh,
        assets: &crate::avatar::AvatarAssets,
        ragdoll: &bri_content::body::Ragdoll,
        owner: u64,
        player: &bri_sim::player::PlayerState,
        view: &crate::network::View,
    ) -> Result<()> {
        let names: Vec<&str> = ragdoll.bones.iter().map(|b| b.node.as_str()).collect();
        let frames = avatar.bone_frames(assets, &names).map_err(|missing| {
            anyhow::anyhow!(
                "its rig has no node {}, which its ragdoll names",
                missing.join(", ")
            )
        })?;
        let pose =
            view.vitals
                .get(&owner)
                .and_then(|v| v.death)
                .unwrap_or(bri_sim::session::DeathPose {
                    from: None,
                    roll: 0,
                    hit: None,
                });
        let height = bri_sim::water::body_height(
            player,
            &view.archetypes.tuning(player.archetype, player.scale),
        );
        ragdolls.start(
            owner,
            &frames,
            &crate::ragdoll::Death {
                ragdoll,
                pose,
                velocity: Vec3::from(player.velocity),
                centre: Vec3::from(player.feet) + Vec3::Y * (height * 0.5),
            },
        )
    }
}

impl App {
    /// Judge how the sounds placed in the world reach the listener, and ring the listener's room: a wall between them cuts a
    /// sound's range, as do rooms the map does not join ([`crate::sound_carry`]).
    fn hear_world(&mut self, listener: &bri_audio::Listener) {
        let ear = Vec3::from(listener.position);
        let building = self.build.building.as_ref();
        let map_interior = self.audio.needs_map_interior_context();
        if self.audio.needs_exposure() {
            self.audio.probe_exposure(
                listener.position,
                building.map_or(0, |building| building.query_generation()),
                map_interior,
                |direction| {
                    let direction = Vec3::from(direction).normalize();
                    building.is_some_and(|building| {
                        crate::sound_carry::EnclosureProbe::blocked(
                            building,
                            ear,
                            direction,
                            map_interior,
                        )
                    })
                },
            );
        }
        let regions = self.scene.regions.as_ref();
        let model = self.scene.sound_carry.as_ref();
        let room = regions.map_or(bri_audio::Room::DRY, |regions| {
            crate::sound_carry::room(regions, listener.position)
        });
        self.audio.hear_world(
            |source| {
                let to = Vec3::from(source);
                let length = ear.distance(to);
                let clear = length < 0.001
                    || building.is_none_or(|building| {
                        let end = ear + (to - ear) * (2000.0 / length).min(1.0);
                        building
                            .solid_segment(ear, end)
                            .ok()
                            .flatten()
                            .is_none_or(|hit| hit.distance >= length - SOUND_LINE_SLACK)
                    });
                match (regions, model) {
                    (Some(regions), Some(model)) => {
                        model.hearing(regions, listener.position, source, clear)
                    }
                    _ if clear => bri_audio::Hearing::CLEAR,
                    _ => bri_audio::Hearing {
                        reach: 0.65,
                        reference: 0.35,
                    },
                }
            },
            room,
        );
    }
}

/// How far a control-seat driver's body rolls into a full-steer turn,
/// radians (v21 leaned the SpeedKart rider this way; its exact amount is
/// not in the reference scripts, so take a modest tilt).
const RIDER_LEAN_MAX: f32 = 0.25;
/// How far the body pitches into a full pitch steer, radians: the kart dips
/// its nose by `pitchForce` and the rider leans forward with it.
const RIDER_PITCH_LEAN_MAX: f32 = 0.25;
/// How near its source a sound's line may be stopped and still count as clear: the surface the source stands in or on.
const SOUND_LINE_SLACK: f32 = 0.5;

#[cfg(test)]
mod seat_ready_wiring_tests {
    use super::seat_ready_matches;
    use bri_sim::session::MountedImage;
    use bri_vehicles::schema::{SeatHeldImage, SeatReadyContract, SeatReadyPolicy, SeatReadyPose};

    #[test]
    fn disconnect_forgets_fallback_hip_before_another_session() -> anyhow::Result<()> {
        let content = crate::testing::content_root::ContentRoot::synthetic()?;
        let state = content.state()?;
        let mut app = super::App::load(&content.root, state.path(), (320, 240))?;
        app.mounts
            .rider_fallback_hips
            .insert(3, glam::Vec3::new(4., 5., 6.));
        app.disconnect();
        assert!(app.mounts.rider_fallback_hips.is_empty());
        Ok(())
    }

    #[test]
    fn seat_frame_uses_whole_current_mounted_view_and_fails_closed() {
        let mut seat = bri_vehicles::testing::car().seats.remove(0);
        seat.rider_pose = Some("invented_seat".into());
        let binding = |slot, image: &str| SeatHeldImage {
            slot,
            image: image.into(),
        };
        seat.rider_ready_policy = Some(SeatReadyPolicy {
            contracts: vec![SeatReadyContract {
                pose: SeatReadyPose::Both,
                images: vec![binding(0, "test:rifle"), binding(2, "test:attachment")],
            }],
        });
        let mounted = |hand, image: &str| MountedImage {
            hand,
            image: image.into(),
            state: "held".into(),
            paint: None,
        };
        let mut images = vec![mounted(2, "test:attachment"), mounted(0, "test:rifle")];
        assert!(seat_ready_matches(Some(&seat), Some(&images)).covers(SeatReadyPose::Both));
        assert_eq!(seat_ready_matches(None, Some(&images)), Default::default());
        assert_eq!(seat_ready_matches(Some(&seat), None), Default::default());
        images.push(mounted(1, "test:unmatched"));
        assert_eq!(
            seat_ready_matches(Some(&seat), Some(&images)),
            Default::default()
        );
        images.pop();
        images[0].hand = 3;
        assert_eq!(
            seat_ready_matches(Some(&seat), Some(&images)),
            Default::default()
        );
        images[0].hand = 2;
        images.extend([mounted(1, "a"), mounted(3, "b"), mounted(0, "overflow")]);
        assert_eq!(
            seat_ready_matches(Some(&seat), Some(&images)),
            Default::default()
        );
        seat.rider_ready_policy = None;
        assert_eq!(
            seat_ready_matches(Some(&seat), Some(&images)),
            Default::default()
        );
    }
}
