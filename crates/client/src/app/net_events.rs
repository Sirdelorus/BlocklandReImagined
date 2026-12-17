//! Draining the network worker's events each frame.
use super::*;

impl App {
    /// Voice has its own live connection state while the world is still loading.
    pub(super) fn present_voice(&mut self) {
        let context = self.voice.context();
        let loading = self
            .net
            .attempt
            .as_ref()
            .is_some_and(|a| !a.entered || a.reloading)
            || self.net.arrival.is_some();
        let Some((owner, control)) = context else {
            self.ui.core.voice_on_server = false;
            self.ui.core.voice_muted.clear();
            self.ui.core.server_voice_muted.clear();
            self.ui.core.voice_speaking.clear();
            self.ui.core.voice_speakers.clear();
            self.ui.apply(UiUpdate::LoadingVoiceConversation(None));
            return;
        };
        self.ui.core.voice_on_server = control.metadata.enabled;
        self.ui.core.voice_muted = self.voice.muted();
        self.ui.core.server_voice_muted = control.metadata.muted;
        self.ui.core.voice_speaking = self.voice.speaking_owners(owner);
        if loading {
            if let Some(held) = &self.net.arrival
                && self.net.attempt.as_ref().is_none_or(|a| a.view.is_none())
                && self.ui.core.players != held.rows
            {
                self.ui.apply_session(
                    held.id,
                    UiUpdate::Players {
                        rows: held.rows.clone(),
                        server_name: plain_chat(&held.arrival.listing.name),
                        max_players: held.arrival.listing.max_players,
                        voice_chat: self.ui.core.voice_on_server,
                        voice_muted: self.ui.core.voice_muted.iter().copied().collect(),
                        server_voice_muted: self
                            .ui
                            .core
                            .server_voice_muted
                            .iter()
                            .copied()
                            .collect(),
                        voice_speaking: self.ui.core.voice_speaking.iter().copied().collect(),
                    },
                );
            }
            if control.revision > 0 {
                self.ui.apply(UiUpdate::LoadingChat(true));
            }
        }
        let conversation = (loading && control.metadata.enabled)
            .then(|| {
                control
                    .metadata
                    .conversation
                    .as_ref()
                    .map(|c| plain_chat(&c.title))
            })
            .flatten();
        self.ui
            .apply(UiUpdate::LoadingVoiceConversation(conversation));
        self.ui.core.voice_speakers = self
            .voice
            .speaking_labels(owner)
            .into_iter()
            .filter_map(|(id, (label, alpha))| {
                let name = self
                    .ui
                    .core
                    .players
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone())
                    .or_else(|| (id == owner).then(|| "You".into()))?;
                Some(bri_ui::api::VoiceSpeaker { name, label, alpha })
            })
            .collect();
    }

    /// The loading connection's chat and server lines, while the player
    /// downloads Add-Ons and loads the map; it ends once they enter the
    /// game, whose updates carry chat from then on.
    pub(super) fn poll_arrival(&mut self) {
        if let Some(a) = &self.net.attempt
            && let Ok(mut slot) = a.arrival.lock()
            && let Some(arrival) = slot.take()
            && let Some(address) = a.join_target.clone()
        {
            self.ui.apply_session(a.id, UiUpdate::LoadingChat(true));
            self.net.arrival = Some(HeldArrival {
                id: a.id,
                address: address.trim().to_string(),
                last_chat: arrival.chat_cursor,
                rows: Vec::new(),
                arrival,
            });
        }
        let Some(held) = self.net.arrival.as_mut() else {
            return;
        };
        let entered = self.net.attempt.as_ref().is_some_and(|a| a.entered);
        if self.ui.session_request() != Some(held.id) || entered {
            // Entered: the game's own chat starts after what was shown here.
            if let Some(a) = self.net.attempt.as_mut() {
                a.last_chat = a.last_chat.max(held.last_chat);
            }
            self.net.arrival = None;
            self.ui.apply(UiUpdate::LoadingChat(false));
            return;
        }
        let id = held.id;
        let mut events = Vec::new();
        while let Some(event) = held.arrival.try_next() {
            events.push(event);
        }
        for event in events {
            match event {
                bri_net::client::ArrivalEvent::Players(players) => {
                    if let Some(held) = &mut self.net.arrival {
                        held.rows = players
                            .into_iter()
                            .map(|p| PlayerRow {
                                id: p.owner,
                                name: plain_chat(&p.name),
                                bot: p.bot,
                                score: p.score.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                                admin: p.administrator,
                                super_admin: p.super_admin,
                                bl_id: p.principal.as_ref().map(crate::trust_list::display_id),
                                loading: p.loading,
                                ignoring: false,
                                trust: if p.owner == held.arrival.owner {
                                    "You".into()
                                } else {
                                    String::new()
                                },
                            })
                            .collect();
                        self.ui.apply_session(
                            id,
                            UiUpdate::Players {
                                rows: held.rows.clone(),
                                server_name: plain_chat(&held.arrival.listing.name),
                                max_players: held.arrival.listing.max_players,
                                voice_chat: self.ui.core.voice_on_server,
                                voice_muted: self.ui.core.voice_muted.iter().copied().collect(),
                                server_voice_muted: self
                                    .ui
                                    .core
                                    .server_voice_muted
                                    .iter()
                                    .copied()
                                    .collect(),
                                voice_speaking: self
                                    .ui
                                    .core
                                    .voice_speaking
                                    .iter()
                                    .copied()
                                    .collect(),
                            },
                        );
                    }
                }
                bri_net::client::ArrivalEvent::Talking(names) => {
                    self.ui.apply_session(
                        id,
                        UiUpdate::Talking(names.iter().map(|name| plain_chat(name)).collect()),
                    );
                }
                bri_net::client::ArrivalEvent::Chat(lines) => {
                    for line in lines {
                        let shown = self.net.arrival.as_ref().map_or(u64::MAX, |h| h.last_chat);
                        if line.id > shown {
                            self.show_chat_line(id, &line);
                            if let Some(held) = self.net.arrival.as_mut() {
                                held.last_chat = line.id;
                            }
                        }
                    }
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::Chat(text)) => {
                    self.ui.apply_session(
                        id,
                        UiUpdate::Chat {
                            text: bri_ui::ml::sanitize(&text),
                        },
                    );
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::Sound(profile)) => {
                    self.audio.profile(&profile, bri_audio::Placement::Listener);
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::SoundShaped {
                    profile,
                    volume,
                    pitch,
                    radius,
                }) => {
                    let voice = crate::audio::Voice {
                        volume,
                        pitch,
                        radius,
                    };
                    self.audio
                        .profile_shaped(&profile, bri_audio::Placement::Listener, voice);
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::StopSound {
                    profile,
                }) => {
                    self.audio.stop_profile(&profile);
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::Music(play)) => {
                    self.audio.play_music(&play);
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::Ambient(play)) => {
                    self.audio.play_ambient(&play);
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::WorldVolume(
                    set,
                )) => {
                    self.audio.set_world_volume(set);
                }
                bri_net::client::ArrivalEvent::Notice(bri_sim::session::Notice::Kill(kill)) => {
                    self.ui.apply_session(
                        id,
                        UiUpdate::Chat {
                            text: bri_ui::ml::sanitize(&kill.line),
                        },
                    );
                    self.combat.note_kill(kill);
                }
                bri_net::client::ArrivalEvent::Notice(_) => {}
                // The game join spawned the player, or the host is gone:
                // the join itself says which.
                bri_net::client::ArrivalEvent::Closed(_) => {}
            }
        }
        if let Some(a) = self.net.attempt.as_mut()
            && let Some(held) = &self.net.arrival
        {
            a.last_chat = a.last_chat.max(held.last_chat);
        }
    }
    /// One chat line in the chat HUD, with its message type's sound.
    pub(super) fn show_chat_line(&mut self, id: RequestId, line: &bri_sim::session::ChatLine) {
        // Owner 0 lines are server-authored (death messages) and
        // may carry ML markup, colour codes and death icons.
        // Player lines use v20's chat format
        // `\c7<clan prefix>\c3<name>\c7<clan suffix>\c6: <text>`.
        let text = if line.owner == 0 {
            bri_ui::ml::sanitize(&line.text)
        } else {
            player_chat(&line.clan, &line.name, &line.text)
        };
        self.ui.apply_session(id, UiUpdate::Chat { text });
        // addMessageCallback: the message type's GUI sound.
        if let Some(tag) = line.tag {
            use bri_sim::session::MessageTag;
            let key = match tag {
                MessageTag::UploadStart => "ui.upload_start",
                MessageTag::UploadEnd => "ui.upload_end",
                MessageTag::ProcessComplete => "ui.process_complete",
                MessageTag::ClearBricks => "ui.brick_clear",
            };
            self.audio.trigger(key, bri_audio::Placement::Listener);
        }
    }
    pub(super) fn poll_network(&mut self) -> Result<()> {
        self.poll_arrival();
        let Some(mut a) = self.net.attempt.take() else {
            // No game in flight: a streamed track still arriving is dropped.
            for fetching in self.net.stream_fetch.values() {
                fetching.abort();
            }
            self.net.stream_fetch.clear();
            self.audio.drop_streams();
            return Ok(());
        };
        if self.ui.session_request() != Some(a.id) {
            self.disconnect();
            return Ok(());
        }
        self.drain_stream_music();
        if a.worker.view.has_changed().unwrap_or(false) {
            a.view = a.worker.view.borrow_and_update().clone();
            // A join knows only the typed address until the host names
            // itself; hosting keeps the name and size it was started with.
            if !a.local
                && let Some(view) = &a.view
            {
                (a.name, a.max_players) = joined_server(&view.listing, &a.name, a.max_players);
            }
        }
        self.show_progress(&mut a);
        let mut failed = self.drain_events(&mut a)?;
        if failed.is_none() && a.worker.events.is_closed() {
            failed = Some("Connection worker stopped".into());
        }
        if let Some(reason) = failed {
            // A joined remote game whose network dropped is rejoined
            // automatically a few times; the host gives the player their
            // owner number, and so their bricks, back.
            let id = a.id;
            let rejoin = a
                .join_target
                .clone()
                .filter(|_| a.entered && reason.contains(bri_net::client::CONNECTION_LOST));
            if let Some(target) = rejoin
                && self.net.reconnects < MAX_RECONNECTS
            {
                self.net.reconnects += 1;
                let resume = a.view.as_ref().map(|view| view.resume.clone());
                let kept = a.view.as_ref().and_then(|view| view.kept.clone());
                if self
                    .join_resuming(id, target, String::new(), resume, kept, None)
                    .is_ok()
                {
                    return Ok(());
                }
            }
            self.net.reconnects = 0;
            // The server's Add-Ons bring content: load it and join again
            // (the downloads are cached, so this join fetches nothing).
            let add_ons = a.add_ons.lock().ok().and_then(|mut slot| slot.take());
            if let Some(set) = add_ons {
                self.clear_gameplay();
                self.queue_package_reload(
                    set,
                    None,
                    Some(addons::ReloadResume::Downloaded {
                        id,
                        address: a.join_target.clone().unwrap_or_default(),
                        map: a.progress.subject().unwrap_or_else(|| a.name.clone()),
                    }),
                )?;
                return Ok(());
            }
            if a.identity_changed
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                // The saved server is known by its address, not an invite.
                let address = a
                    .join_target
                    .as_deref()
                    .and_then(|t| bri_net::invite::JoinTarget::parse(t).ok())
                    .map_or_else(|| a.name.clone(), |t| t.address());
                let question = self.identity_question(&address);
                self.ui
                    .apply_session(id, UiUpdate::FailureQuestion(question));
            }
            // A game this player hosted failed: its build waits to be kept.
            if a.local
                && let Some(left) = crate::recovery::left(&self.state_dir, &self.files.saves)
            {
                let question = crate::recovery::question(&left, Some("it hit an internal error"));
                self.ui
                    .apply_session(id, UiUpdate::FailureQuestion(question));
            }
            if let Some(mismatch) = crate::add_ons::mismatch(&self.content.paths.root, &reason) {
                self.ui.apply_session(id, UiUpdate::AddOnMismatch(mismatch));
            }
            // The join is over: the host tells everyone this player left.
            self.net.arrival = None;
            self.ui
                .apply_session(id, UiUpdate::Connection(ConnectionState::Failed { reason }));
            self.disconnect();
            return Ok(());
        }
        if let Some(reason) = a.map_failure.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.ui.apply_session(
                a.id,
                UiUpdate::Connection(ConnectionState::Failed {
                    reason: format!("Could not load the new map: {reason}"),
                }),
            );
            self.disconnect();
            return Ok(());
        }
        self.take_prepared_scene(&mut a)?;
        if a.worker.view.has_changed().unwrap_or(false) {
            a.view = a.worker.view.borrow_and_update().clone();
        }
        // The server's Add-Ons' wrench events join the wrench's lists.
        if let Some(view) = &a.view
            && let Some(update) = self.build.tool_ui.offer_events(&view.brick_events)
            && a.entered
        {
            self.ui.apply_session(a.id, update);
        }
        // So do the Add-On bodies its ChangeDatablock event may name.
        if let Some(view) = &a.view
            && let Some(update) = self.build.tool_ui.offer_bodies(&view.archetypes)
            && a.entered
        {
            self.ui.apply_session(a.id, update);
        }
        // A game that claims the building interface has no bricks in hand: the stock brick and its ghost never show.
        if self.ui.core.building_off()
            && let Some(building) = self.build.building.as_mut()
            && matches!(building.equipment(), crate::building::Equipment::Brick(_))
        {
            for update in building.put_away() {
                self.ui.apply_session(a.id, update);
            }
        }
        if let (Some(building), Some(view)) = (&mut self.build.building, &a.view) {
            building.set_held_brick(view.weapons.images.get(&view.owner).is_some_and(|images| {
                images.iter().any(|image| {
                    image.hand == 0
                        && bri_sim::session::BRICK_HAND_IMAGES.contains(&image.image.as_str())
                })
            }));
            building.set_held_image(view.weapons.images.get(&view.owner).is_some_and(|images| {
                images.iter().any(|image| {
                    image.hand == 0
                        && !bri_sim::session::BRICK_HAND_IMAGES.contains(&image.image.as_str())
                })
            }));
        }
        if let (Some(building), Some(view)) = (&mut self.build.building, &a.view)
            && let Some(inventory) = view.tools.get(&view.owner)
        {
            match building.sync_tools(inventory, view.tick) {
                Ok(updates) => {
                    for update in updates {
                        self.ui.apply_session(a.id, update);
                    }
                }
                Err(error) => {
                    self.ui.apply_session(
                        a.id,
                        UiUpdate::Connection(ConnectionState::Failed {
                            reason: format!("Native tool inventory: {error:#}"),
                        }),
                    );
                    self.disconnect();
                    return Ok(());
                }
            }
        }
        if a.entered
            && let Some(building) = &self.build.building
        {
            let hand = bri_sim::session::BrickHand {
                stocked: building.inventory().iter().any(Option::is_some),
                equipped: matches!(building.equipment(), crate::building::Equipment::Brick(_)),
                ghost: building.ghost().is_some(),
            };
            // A full request queue leaves the report pending for the next frame.
            if self.net.brick_hand != Some(hand)
                && a.worker
                    .request(REPORT_REQUEST, Command::BrickHand(hand))
                    .is_ok()
            {
                self.net.brick_hand = Some(hand);
            }
            // Others see the ghost too (v20 ghosted `tempBrick`). Moves are
            // sent at most ten times a second; putting it away goes at once.
            let ghost = building.ghost().and_then(|ghost| {
                let id = |r: &bri_world::ContentRef| match r {
                    bri_world::ContentRef::Resolved(id) => Some(id.clone()),
                    _ => None,
                };
                Some(bri_sim::session::GhostBrick {
                    definition: id(&ghost.definition)?,
                    position: ghost.position,
                    quarter_turns: ghost.quarter_turns,
                    color: ghost.color,
                    print: ghost.print.as_ref().and_then(id),
                })
            });
            let due = self.build.ghost_report.as_ref().is_none_or(|(sent, at)| {
                *sent != ghost && (ghost.is_none() || at.elapsed() >= GHOST_REPORT_INTERVAL)
            });
            if due
                && a.worker
                    .request(REPORT_REQUEST, Command::GhostBrick(ghost.clone()))
                    .is_ok()
            {
                self.build.ghost_report = Some((ghost, std::time::Instant::now()));
            }
            // Where the copy in hand stands, for its Add-On to show the
            // others; at the same pace.
            let copy = building.copy_report();
            let due = self.copy_report.as_ref().is_none_or(|(sent, at)| {
                *sent != copy && (copy.is_none() || at.elapsed() >= GHOST_REPORT_INTERVAL)
            }) && (copy.is_some() || self.copy_report.is_some());
            if due
                && a.worker
                    .request(
                        REPORT_REQUEST,
                        Command::CopyPose(copy.map(|(_, pose)| pose)),
                    )
                    .is_ok()
            {
                self.copy_report = Some((copy, std::time::Instant::now()));
            }
        }
        if let (Some(building), Some(view)) = (&mut self.build.building, &a.view) {
            building.set_broken_shapes(&view.broken_shapes)?;
            // A section's Ready can arrive after its final brick edit. Its
            // generation is recoverable even if the world Arc is unchanged.
            building.set_world_tick(view.tick);
        }
        if let (Some(building), Some(view)) = (&mut self.build.building, &a.view)
            && self
                .scene
                .query_source
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, &view.world))
        {
            let known = self
                .scene
                .query_log
                .as_ref()
                .filter(|(log, _)| {
                    self.scene.query_source.is_some() && Arc::ptr_eq(log, &view.world_log)
                })
                .and_then(|(log, revision)| log.between(*revision, view.world_revision));
            if let Err(error) = building.sync_world_changes(&view.world, known.as_ref()) {
                self.ui.apply_session(
                    a.id,
                    UiUpdate::Connection(ConnectionState::Failed {
                        reason: format!("Native query mirror: {error:#}"),
                    }),
                );
                self.disconnect();
                return Ok(());
            }
            if a.entered
                && self
                    .scene
                    .query_source
                    .as_ref()
                    .is_none_or(|old| old.palette != view.world.palette)
            {
                let colors = self.colorset(&view.world.palette);
                self.ui.apply_session(a.id, UiUpdate::Colorset(colors));
            }
            self.scene.query_source = Some(view.world.clone());
            self.scene.query_log = Some((view.world_log.clone(), view.world_revision));
            self.gpu.ghost_uploaded = u64::MAX;
            self.fx.brick_debris.sync_world(&view.world);
        }
        if let Some(view) = &a.view {
            self.scene.mirror_index.follow(
                &view.world,
                &view.world_log,
                view.world_revision,
                &self.scene.mirror_shapes,
            );
            // One set of openings: the windows show where bodies go.
            if let Some(collision) = self.motion.collision() {
                self.scene
                    .mirror_index
                    .link(collision.links(), &self.scene.mirror_shapes);
            }
        }
        if let Some(job) = &mut self.scene.world_job
            && let Ok((source, revision, log, result)) = job.receiver.try_recv()
        {
            let _span = crate::frame_trace::span("chunks applied");
            let left_out = std::mem::take(&mut job.left_out);
            self.scene.world_job = None;
            match result {
                // Always applied: chunk state is consistent with `source`, and
                // a newer replica is reached by the next incremental update.
                Ok((chunked, changes)) => {
                    self.scene.chunked = chunked;
                    self.scene.chunks_rebuilt += changes.len() as u64;
                    for (key, built) in changes {
                        if let Some(built) = built {
                            self.scene.cpu_chunks.insert(key, built.scene);
                            self.scene
                                .cpu_chunk_bricks
                                .insert(key, Arc::new(built.bricks));
                            self.gpu.chunk_uploads.insert(key);
                        } else {
                            self.scene.cpu_chunks.remove(&key);
                            self.scene.cpu_chunk_bricks.remove(&key);
                            self.gpu.gpu_chunks.remove(&key);
                            self.gpu.gpu_chunk_bricks.remove(&key);
                            self.gpu.chunk_uploads.remove(&key);
                        }
                    }
                    self.scene.world_source = Some(source);
                    self.scene.world_revision = revision;
                    self.scene.world_log = Some(log);
                    self.fx.brick_fades.chunks_applied(&left_out);
                    self.scene.chunks_left_out = left_out;
                }
                Err(reason) => {
                    self.ui.apply_session(
                        a.id,
                        UiUpdate::Connection(ConnectionState::Failed { reason }),
                    );
                    self.disconnect();
                    return Ok(());
                }
            }
        }
        if self.scene.world_job.is_none()
            && let (Some(meshes), Some(materials), Some(palette), Some(view)) = (
                &self.scene.meshes,
                &self.scene.materials,
                &self.scene.palette,
                &a.view,
            )
            && (self
                .scene
                .world_source
                .as_ref()
                .is_none_or(|previous| !Arc::ptr_eq(previous, &view.world))
                || self
                    .fx
                    .brick_fades
                    .needs_rebuild(&self.scene.chunks_left_out))
        {
            let meshes = meshes.clone();
            let materials = materials.clone();
            let palette = palette.clone();
            let world = view.world.clone();
            let (revision, log) = (view.world_revision, view.world_log.clone());
            // Compare only the bricks the replica reports changed since the
            // applied revision; without that history, compare whole worlds.
            let known = self
                .scene
                .world_log
                .as_ref()
                .filter(|applied| Arc::ptr_eq(applied, &log))
                .and_then(|log| log.between(self.scene.world_revision, revision));
            // v20 eases repainted bricks to their new colour (`brick_fade`).
            match (&self.scene.world_source, &known) {
                (Some(drawn), Some(known)) if !known.palette => {
                    self.fx
                        .brick_fades
                        .observe(drawn, &world, known.bricks.iter().copied());
                    // A knocked-out brick does not fade out in place: its
                    // debris replaces it at once. Easing it would draw it
                    // twice and cost a model per brick plus a second
                    // chunk rebuild once the fades settle.
                    let killing = self.pending_kills();
                    for id in &known.bricks {
                        if self.fx.brick_debris.is_dead(*id) || killing.contains(id) {
                            self.fx.brick_fades.settle(*id);
                        }
                    }
                }
                _ => self.fx.brick_fades.settle_all(),
            }
            settle_blasted(
                &mut self.fx.brick_fades,
                &world.bricks,
                &self.fx.brick_kills,
            );
            let left_out = self.fx.brick_fades.left_out();
            let job_left_out = left_out.clone();
            let mut chunked = std::mem::take(&mut self.scene.chunked);
            let (send, receive) = mpsc::sync_channel(1);
            self.scene.chunk_jobs += 1;
            let load_limit = self.load_limit.clone();
            let task = self.runtime.spawn(async move {
                let Ok(permit) = load_limit.acquire_owned().await else {
                    return;
                };
                let source = world.clone();
                let result = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    chunked
                        .update_leaving_out(
                            world,
                            known.as_ref(),
                            &left_out,
                            &meshes,
                            &palette,
                            Some(&materials),
                            WORLD_TRIANGLE_BUDGET,
                        )
                        .map(|changes| (chunked, changes))
                        .map_err(|e| format!("{e:#}"))
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
                let _ = send.send((source, revision, log, result));
            });
            self.scene.world_job = Some(WorldJob {
                receiver: receive,
                abort: task.abort_handle(),
                left_out: job_left_out,
            });
        }
        if a.reloading
            && self.scene_pipelines_ready()
            && let Some(view) = &a.view
            && self.scene.scene_map.as_deref() == Some(view.world.map_id.as_str())
            && self
                .scene
                .world_source
                .as_ref()
                .is_some_and(|source| Arc::ptr_eq(source, &view.world))
        {
            a.reloading = false;
            self.ui.apply_session(
                a.id,
                UiUpdate::Connection(ConnectionState::InGame {
                    server_name: a.name.clone(),
                    max_players: a.max_players,
                    local: a.local,
                    single_player: a.single,
                    admin: view.administrator,
                }),
            );
            log_entered(&mut a);
        }
        self.show_entry_wait(&mut a);
        self.report_load_complete(&mut a);
        self.enter_when_ready(&mut a)?;
        self.present_session(&mut a)?;
        if let Some(view) = &a.view
            && let Err(error) = self.motion.observe(view, self.vehicle_assets.pack())
        {
            self.ui.apply_session(
                a.id,
                UiUpdate::Connection(ConnectionState::Failed {
                    reason: format!("Movement prediction: {error:#}"),
                }),
            );
            self.disconnect();
            return Ok(());
        }
        self.track_unsaved(&mut a);
        self.net.attempt = Some(a);
        Ok(())
    }

    /// A rule's music request: a streamed track this client does not hold
    /// is streamed from the host while it plays; one already streaming
    /// rewinds and replays; any other track plays as it always has. The
    /// request itself waits its aligned moment
    /// ([`ClientAudio::schedule_music`]) so every client begins the song
    /// together, feeds and on-disk tracks alike.
    fn music_play(&mut self, a: &Attempt, play: bri_sim::session::MusicPlay) {
        if let Some(track) = play.track.clone() {
            if self.audio.has_stream(&track) {
                // The feed is open: the request waits for its aligned moment,
                // then play_music rewinds it for a replay.
                self.audio.schedule_music(play);
                return;
            }
            if let Some(spec) = self.audio.stream_spec(&track).cloned()
                && let Some((address, pin)) = a.stream_source.clone()
            {
                // The merged pack names a sound's package by its folder; the
                // package list this client joined with names the same folder
                // by its id, which is what the host's stream manifest is asked
                // by. A package no list names cannot be fetched; the track
                // fails like any missing sound.
                let package = self
                    .content
                    .paths
                    .packages
                    .packages
                    .iter()
                    .find(|entry| {
                        entry.role.is_none() && format!("{}/assets", entry.dir) == spec.package
                    })
                    .map(|entry| entry.id.clone());
                if let Some(package) = package
                    && self.open_stream(&track, &spec, address, pin, package)
                {
                    // The feed opens now, so its header can arrive during the
                    // wait; the request starts at its aligned moment.
                    self.audio.schedule_music(play);
                    return;
                }
            }
        }
        self.audio.schedule_music(play);
    }

    /// Stream one music track from the host while it plays: the feeder task
    /// writes its bytes into the track's pump as they arrive. False when the
    /// feed is already open (nothing to spawn).
    fn open_stream(
        &mut self,
        track: &str,
        spec: &crate::audio::StreamSpec,
        address: std::net::SocketAddr,
        pin: bri_net::client::HostPin,
        package: String,
    ) -> bool {
        let Some(pipe) = self.audio.begin_stream(track, spec) else {
            return false;
        };
        let file = format!("assets/{}", spec.file);
        let task = self.runtime.spawn(async move {
            bri_net::packages::stream_file_to(address, &pin, &package, &file, pipe).await;
        });
        self.net
            .stream_fetch
            .insert(track.to_ascii_lowercase(), task);
        true
    }

    /// Poll the streamed tracks while the game runs: a header that arrived
    /// starts the request waiting on it, a feed that failed evicts its
    /// track, and a feeder task that ended leaves the map.
    fn drain_stream_music(&mut self) {
        self.net.stream_fetch.retain(|_, task| !task.is_finished());
        self.audio.drain_streams();
    }

    /// Handles the worker's queued events in order; the failure that ends
    /// the connection, if one came.
    fn drain_events(&mut self, a: &mut Attempt) -> Result<Option<String>> {
        let mut failed = None;
        while let Ok(event) = a.worker.events.try_recv() {
            match event {
                network::Event::Presentation { cues, dropped } => {
                    self.audio.server_dropped = dropped;
                    // The attempt is out of `self` here, so ask it directly
                    // where the local player hears from.
                    let view = a.view.as_ref().filter(|_| a.entered);
                    let heard_at = listener(&self.motion, view);
                    let mut cues = cues;
                    crate::avatar::follow_drawn_bodies(&mut cues, |owner| {
                        self.avatar.avatars.get(&owner)
                    });
                    for cue in cues {
                        self.queue_cue_heard_at(cue, heard_at);
                    }
                    // Several deltas can arrive before one frame. Preserve
                    // section seeds and terminal controls across that batch.
                    bri_net::replica::bound_presentation(&mut self.fx.brick_kills);
                }
                network::Event::Ready => a.ready = true,
                network::Event::StreamSource(source) => a.stream_source = source,
                network::Event::MapChanged(map) => {
                    a.saved_revision = None;
                    // Movement limits belong to the old map's Tutorial; the
                    // new map sends its own if it has any.
                    self.net.abilities = Default::default();
                    a.settling = Some(std::time::Instant::now() + SETTLE);
                    // Load the new map's scene and prediction world; the old
                    // scene stays until it is ready.
                    let paths = self.content.paths.clone();
                    let lighting = self.graphics.lighting;
                    let light_cache = self.state_dir.join("light-volumes");
                    let selected = self.content.selectable.clone();
                    let catalog = self.build.tool_ui.server_catalog();
                    let load_limit = self.load_limit.clone();
                    let (scene_tx, scene) = mpsc::sync_channel(1);
                    a.scene = scene;
                    self.world_items.reset();
                    self.fx.brick_debris.clear();
                    self.fx.brick_kills.clear();
                    let (failed_tx, failed_rx) = mpsc::sync_channel(1);
                    a.map_failure = Some(failed_rx);
                    // v20 shows the loading GUI while the new mission loads.
                    a.reloading = true;
                    a.progress.begin(
                        bri_progress::Stage::LoadingMap,
                        bri_progress::Unit::Steps,
                        None,
                    );
                    self.ui.apply_session(
                        a.id,
                        UiUpdate::Connection(ConnectionState::Loading {
                            map: map.clone(),
                            preview: self
                                .content
                                .maps
                                .iter()
                                .find(|m| m.id == map)
                                .map_or(IconRef::None, |m| m.preview.clone()),
                            status: "LOADING".into(),
                            progress: 0.0,
                        }),
                    );
                    self.runtime.spawn(async move {
                        let prepared = async {
                            let permit = load_limit.acquire_owned().await?;
                            tokio::task::spawn_blocking(move || {
                                let _permit = permit;
                                prepare_map(
                                    &paths,
                                    &map,
                                    selected,
                                    &catalog,
                                    &light_cache,
                                    lighting,
                                )
                            })
                            .await?
                        }
                        .await;
                        match prepared {
                            Ok(prepared) => {
                                let _ = scene_tx.send(prepared);
                            }
                            Err(error) => {
                                let _ = failed_tx.send(format!("{error:#}"));
                            }
                        }
                    });
                }
                network::Event::Notice(bri_sim::session::Notice::Inspected {
                    brick_id,
                    brick,
                    mode,
                }) => {
                    // A wrench/printer hit opens its dialog only over plain
                    // play, never over a newer modal or while typing, and
                    // only for a click nothing has cancelled since.
                    if self.ui.stack() != [ScreenId::Play]
                        || self.net.trigger_epoch != Some(self.net.dialog_epoch)
                    {
                        continue;
                    }
                    let Some(view) = a.view.as_ref() else {
                        continue;
                    };
                    self.invalidate_tool_dialogs();
                    let reply = Reply::Inspected {
                        brick_id,
                        brick,
                        mode,
                    };
                    match self.build.tool_ui.accept_inspection(
                        &reply,
                        mode,
                        None,
                        &view.world,
                        &view.names,
                        view.owner,
                    ) {
                        Ok(updates) => {
                            for mut update in updates {
                                region_defaults(&mut update, &reply, self.scene.meshes.as_deref());
                                self.ui.apply_session(a.id, update);
                            }
                        }
                        Err(error) => {
                            self.ui.apply_session(
                                a.id,
                                UiUpdate::CenterPrint {
                                    text: format!("{error:#}"),
                                    seconds: 2.0,
                                },
                            );
                        }
                    }
                }
                network::Event::Notice(notice) => {
                    // A change the Tune window sent and the host refused:
                    // said in the window too, where it was made.
                    if let bri_sim::session::Notice::Chat(text) = &notice
                        && text.starts_with(bri_sim::session::NOT_TUNED)
                    {
                        self.tune_refused(text);
                    }
                    let update = match notice {
                        bri_sim::session::Notice::Chat(text) => UiUpdate::Chat {
                            text: bri_ui::ml::sanitize(&text),
                        },
                        // A drawn kill feed shows it in place of chat.
                        bri_sim::session::Notice::Kill(kill) => {
                            let text = bri_ui::ml::sanitize(&kill.line);
                            self.combat.note_kill(kill);
                            if self.addons.hud_regions.kill_feed() {
                                continue;
                            }
                            UiUpdate::Chat { text }
                        }
                        bri_sim::session::Notice::Center { text, seconds } => {
                            UiUpdate::CenterPrint {
                                text: print_markup(&self.ui.core.binds, &text),
                                seconds,
                            }
                        }
                        bri_sim::session::Notice::Bottom {
                            text,
                            seconds,
                            hide_bar,
                        } => {
                            // The ammo display, which an Add-On's `ammo`
                            // HUD region replaces.
                            self.ui.core.bottom_print_ammo =
                                std::mem::take(&mut self.net.next_print_is_ammo);
                            UiUpdate::BottomPrint {
                                text: print_markup(&self.ui.core.binds, &text),
                                seconds,
                                hide_bar,
                            }
                        }
                        bri_sim::session::Notice::Abilities(abilities) => {
                            self.net.abilities = abilities;
                            continue;
                        }
                        bri_sim::session::Notice::MusicTracks(music) => {
                            let Some(update) = self.build.tool_ui.offer_music(&music) else {
                                continue;
                            };
                            update
                        }
                        bri_sim::session::Notice::TempBrickColor(color) => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.set_random_color(color);
                            }
                            continue;
                        }
                        bri_sim::session::Notice::Sound(profile) => {
                            self.audio.profile(&profile, bri_audio::Placement::Listener);
                            continue;
                        }
                        bri_sim::session::Notice::SoundShaped {
                            profile,
                            volume,
                            pitch,
                            radius,
                        } => {
                            let voice = crate::audio::Voice {
                                volume,
                                pitch,
                                radius,
                            };
                            self.audio.profile_shaped(
                                &profile,
                                bri_audio::Placement::Listener,
                                voice,
                            );
                            continue;
                        }
                        bri_sim::session::Notice::StopSound { profile } => {
                            self.audio.stop_profile(&profile);
                            continue;
                        }
                        bri_sim::session::Notice::Flash { color, seconds } => {
                            UiUpdate::Flash { color, seconds }
                        }
                        bri_sim::session::Notice::Overlay(overlay) => UiUpdate::Overlay(overlay),
                        bri_sim::session::Notice::ScreenImage(cue) => UiUpdate::ScreenImage(cue),
                        bri_sim::session::Notice::Line {
                            feed,
                            text,
                            seconds,
                            color,
                            icon,
                        } => {
                            self.combat.note_line(feed, text, seconds, color, icon);
                            continue;
                        }
                        bri_sim::session::Notice::ViewShake {
                            direction,
                            min,
                            max,
                            rate,
                        } => {
                            self.controls.start_view_shake(direction, min, max, rate);
                            continue;
                        }
                        bri_sim::session::Notice::CameraShake {
                            translation,
                            rotation,
                            seconds,
                            hold,
                        } => {
                            self.controls
                                .start_camera_shake(translation, rotation, seconds, hold);
                            continue;
                        }
                        bri_sim::session::Notice::Music(play) => {
                            self.music_play(a, play);
                            continue;
                        }
                        bri_sim::session::Notice::Ambient(play) => {
                            self.audio.play_ambient(&play);
                            continue;
                        }
                        bri_sim::session::Notice::WorldVolume(set) => {
                            self.audio.set_world_volume(set);
                            continue;
                        }
                        bri_sim::session::Notice::InventoryAmmo(slots) => {
                            self.net.inventory_ammo = *slots;
                            continue;
                        }
                        bri_sim::session::Notice::Ammo(held) => {
                            self.net.next_print_is_ammo = held.as_ref().is_some_and(|h| h.printed);
                            self.net.held_ammo = held;
                            continue;
                        }
                        bri_sim::session::Notice::ViewKick { pitch, yaw } => {
                            self.controls
                                .kick_view(yaw.to_radians(), pitch.to_radians());
                            continue;
                        }
                        bri_sim::session::Notice::SteerView {
                            seconds,
                            at,
                            rate,
                            grip,
                            fov_delta,
                        } => {
                            self.controls.steer_view(
                                at.map(glam::Vec3::from),
                                rate,
                                grip,
                                fov_delta,
                                seconds,
                            );
                            continue;
                        }
                        bri_sim::session::Notice::Fov(fov) => {
                            self.controls.set_server_fov(fov);
                            continue;
                        }
                        bri_sim::session::Notice::PlantError(failure) => {
                            UiUpdate::PlantError(plant_error(failure))
                        }
                        bri_sim::session::Notice::Invite {
                            game,
                            owner_name,
                            title,
                        } => UiUpdate::MiniGameInvite(MiniGameInvitation {
                            game: MiniGameId(game),
                            title: plain_chat(&title),
                            owner: MiniGamePlayerId(0),
                            owner_name: plain_chat(&owner_name),
                            owner_display_id: String::new(),
                        }),
                        bri_sim::session::Notice::MessageBox { title, text } => {
                            UiUpdate::MessageBox {
                                title: plain_chat(&title),
                                text: plain_lines(&text),
                            }
                        }
                        bri_sim::session::Notice::Question {
                            title,
                            text,
                            package,
                            command,
                        } => UiUpdate::Confirm {
                            title: plain_chat(&title),
                            text: plain_lines(&text),
                            action: Box::new(UiAction::Game(GameAction::Package {
                                package,
                                command,
                                pressed: None,
                            })),
                        },
                        bri_sim::session::Notice::MusicMenu {
                            title,
                            package,
                            command,
                        } => UiUpdate::OpenMusicMenu {
                            title: plain_chat(&title),
                            package,
                            command,
                        },
                        bri_sim::session::Notice::TrustInvite {
                            from,
                            name,
                            principal,
                            level,
                        } => {
                            // `clientCmdTrustInvite` refuses ignored players.
                            if a.trust.get(&from).is_some_and(|t| t.ignoring) {
                                continue;
                            }
                            UiUpdate::TrustInvite(TrustInvitation {
                                from,
                                name: plain_chat(&name),
                                bl_id: crate::trust_list::display_id(&principal).to_string(),
                                level,
                            })
                        }
                        bri_sim::session::Notice::TrustSaved {
                            principal,
                            level,
                            name,
                        } => {
                            let path = self.state_dir.join("trust-list.json");
                            let saved = crate::trust_list::TrustList::load(&path).update(
                                &principal,
                                level,
                                &plain_chat(&name),
                            );
                            if let Err(error) = saved {
                                UiUpdate::Chat {
                                    text: plain_chat(&format!("{error:#}")),
                                }
                            } else {
                                continue;
                            }
                        }
                        bri_sim::session::Notice::PlayerTrust(rows) => {
                            a.trust = rows;
                            continue;
                        }
                        bri_sim::session::Notice::Blueprint(blueprint) => {
                            if let Some(building) = self.build.building.as_mut()
                                && let Err(error) = building.set_blueprint(blueprint.map(|b| *b))
                            {
                                bri_console::echo(format!("Copied build ignored: {error:#}"));
                            }
                            continue;
                        }
                        bri_sim::session::Notice::PutAway => {
                            if let Some(building) = self.build.building.as_mut() {
                                for update in building.put_away() {
                                    self.ui.apply_session(a.id, update);
                                }
                            }
                            continue;
                        }
                        bri_sim::session::Notice::BuildingCancelled => {
                            // v21's `updateEnableBuilding` cart clear: the
                            // bricks empty here, the bar stows through the
                            // `BuildingAllowed` flag on its own.
                            if let Some(building) = self.build.building.as_mut() {
                                for update in building.cancel_building() {
                                    self.ui.apply_session(a.id, update);
                                }
                            }
                            continue;
                        }
                        bri_sim::session::Notice::MirrorCopy { across_z } => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.mirror_copy(across_z);
                            }
                            continue;
                        }
                        bri_sim::session::Notice::MirrorGhost {
                            definition,
                            quarter_turns,
                        } => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.mirror_ghost(&definition, quarter_turns);
                            }
                            continue;
                        }
                        bri_sim::session::Notice::MoveCopy { point, normal } => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.move_copy(point, normal);
                            }
                            continue;
                        }
                        bri_sim::session::Notice::FlipCopy => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.flip_copy();
                            }
                            continue;
                        }
                        bri_sim::session::Notice::PivotCopy { whole } => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.pivot_copy(whole);
                            }
                            continue;
                        }
                        // The host's Add-On pressed a brick key for the
                        // player: it goes through as theirs would, moving
                        // the copy they now hold.
                        bri_sim::session::Notice::ShiftCopy {
                            offset: [x, y, z],
                            super_shift,
                        } => {
                            self.ui.core.request(UiAction::Game(if super_shift {
                                GameAction::SuperShiftBrick { x, y, z }
                            } else {
                                GameAction::ShiftBrick { x, y, z }
                            }));
                            continue;
                        }
                        bri_sim::session::Notice::RotateCopy { direction } => {
                            self.ui
                                .core
                                .request(UiAction::Game(GameAction::RotateBrick {
                                    dir: i32::from(direction),
                                }));
                            continue;
                        }
                        bri_sim::session::Notice::PlantCopy => {
                            self.ui.core.request(UiAction::Game(GameAction::PlantBrick));
                            continue;
                        }
                        bri_sim::session::Notice::WrenchCopy { bricks } => {
                            UiUpdate::OpenFillWrench { bricks }
                        }
                        bri_sim::session::Notice::TakePaint(take) => {
                            if let Some(building) = self.build.building.as_mut() {
                                building.set_paint_taken(take);
                            }
                            continue;
                        }
                        bri_sim::session::Notice::ScrollMode(mode) => {
                            use bri_package_runtime::ops::ScrollMode as Host;
                            use bri_ui::models::hud::ScrollMode as Hud;
                            UiUpdate::ScrollMode(match mode {
                                Host::None => Hud::None,
                                Host::Bricks => Hud::Bricks,
                                Host::Paint => Hud::Paint,
                                Host::Tools => Hud::Tools,
                            })
                        }
                        bri_sim::session::Notice::SelectionBox(outline) => {
                            if let Some(building) = self.build.building.as_mut()
                                && let Err(error) = building.set_outline(outline.map(|o| *o))
                            {
                                bri_console::echo(format!("Selection box ignored: {error:#}"));
                            }
                            continue;
                        }
                        bri_sim::session::Notice::Panel(panel) => {
                            let catalog = a
                                .view
                                .as_ref()
                                .and_then(|v| packages_for(&self.addons.package_catalog, v));
                            UiUpdate::Panel(
                                panel.map(|p| {
                                    panel_view(*p, catalog, &mut self.addons.panel_textures)
                                }),
                            )
                        }
                        bri_sim::session::Notice::Report(report) => {
                            let palette = a.view.as_ref().map_or(&[][..], |v| &v.world.palette[..]);
                            UiUpdate::Report(report.map(|r| report_view(&r, palette)))
                        }
                        bri_sim::session::Notice::Inspected { .. } => unreachable!(),
                    };
                    self.ui.apply_session(a.id, update);
                }
                network::Event::Reply {
                    request,
                    result,
                    revision,
                    tick,
                } => {
                    self.accept_reply(a, request, result, revision, tick);
                }
                network::Event::Failed(reason) => {
                    failed = Some(reason);
                    break;
                }
            }
        }
        Ok(failed)
    }

    /// Takes the map scene the loader prepared and sets up the world for it.
    fn take_prepared_scene(&mut self, a: &mut Attempt) -> Result<()> {
        if let Ok(prepared) = a.scene.try_recv() {
            crate::frame_trace::note(format!("set up map {}", prepared.map_id));
            let _span = crate::frame_trace::span("map setup");
            a.progress.begin(
                bri_progress::Stage::LoadingGraphics,
                bri_progress::Unit::Steps,
                None,
            );
            // A map change: renderers keep per-map sky and terrain state,
            // so rebuild them for the new map like a fresh join, once it is
            // set up below. Finishing the change waits for their pipelines
            // (`scene_pipelines_ready`), so they are rebuilt here, not on
            // the next frame: a window drawing no frames (minimized, or
            // covered) would otherwise never finish it.
            let mut rebuild = None;
            if self.scene.cpu_scene.is_some() {
                rebuild = self.gpu.device.take();
                self.gpu_stopped();
                self.gpu.gpu_restart = rebuild.is_none();
            }
            self.scene.scene_map = Some(prepared.map_id.clone());
            self.foliage.set_map(prepared.foliage);
            self.fx
                .effects
                .set_map_effects(prepared.map_effects.as_ref())?;
            self.fx.actor_effects.set_placed(prepared.placed_emitters);
            self.weather
                .set_map(&prepared.map_id, prepared.waters.clone())?;
            self.scene.scenery.set_map(prepared.plate, prepared.waters);
            self.lighting.light_volume = prepared.light_volume;
            self.scene.cpu_scene = Some(prepared.scene);
            self.scene.backdrop = prepared.backdrop;
            self.scene.set_regions(prepared.regions);
            self.scene.zones = prepared.zones;
            self.scene.display_ramp = prepared.display_ramp;
            self.scene.decals = prepared.decals;
            self.scene.receiver_index = Some(prepared.receiver_index);
            self.scene.fog_blend = Default::default();
            self.scene.shape_indices = prepared.shape_indices;
            self.scene.broken_models = prepared.broken_models;
            self.gpu.gpu_broken_models.clear();
            self.fx
                .map_movers
                .set_map(prepared.map_movers, prepared.mover_scenes);
            self.fx.map_scatter.set_map(prepared.scatter);
            self.scene.cpu_terrain = prepared.terrain;
            self.scene.cpu_water = prepared.repeated_water;
            self.scene.meshes = Some(prepared.meshes);
            self.scene.mirror_shapes = prepared.mirror_shapes;
            self.scene.mirror_index.clear();
            self.scene.materials = Some(prepared.materials);
            self.scene.palette = Some(prepared.palette);
            self.gpu.gpu_palette = None;
            // Both model caches bind the old palette's materials.
            self.fx.fade_models.clear();
            self.fx.debris_models.clear();
            let old = self.build.building.replace(prepared.building);
            // The new controller has not seen any world or palette yet.
            // The replica can be unchanged while the background map load finishes.
            self.scene.query_source = None;
            self.scene.query_log = None;
            self.motion.install(prepared.mirror);
            let building = self.build.building.as_mut().unwrap();
            building.set_tool_catalog(self.item_ui.catalog())?;
            building.set_host_tools(self.item_assets.host_tools.clone());
            if let Some(old) = &old {
                building.carry_over(old);
            }
            self.gpu.gpu_scene = None;
            self.gpu.gpu_terrain.clear();
            self.gpu.gpu_water.clear();
            if let Some((device, queue, format)) = rebuild {
                self.gpu_ready(&device, &queue, format)?;
            }
            // A map change replaced what first entry set the HUD up from.
            if a.entered
                && let (Some(scene), Some(view)) = (&self.scene.cpu_scene, &a.view)
            {
                for update in self.map_setup_updates(scene, &view.world.palette)? {
                    self.ui.apply_session(a.id, update);
                }
                // The setup above re-allowed building; let the minigame
                // rules re-decide it (and painting) from here on.
                self.combat.building_allowed = None;
                self.combat.painting_allowed = None;
            }
        }
        Ok(())
    }

    /// Names what entering still waits on once the network part is done.
    /// Without it the loading screen kept the last network stage (a full
    /// Receiving World bar) through the brick meshing and the world shader
    /// compile, which takes minutes on FXC or a slow GPU and starts again
    /// when the GPU drops out: a load that looks frozen.
    fn show_entry_wait(&mut self, a: &mut Attempt) {
        let stage = if a.reloading {
            // A map change: the new map's scene is in, the renderers restart.
            let scene_in = a.view.as_ref().is_some_and(|view| {
                self.scene.scene_map.as_deref() == Some(view.world.map_id.as_str())
            });
            if !scene_in || self.scene_pipelines_ready() {
                return;
            }
            bri_progress::Stage::CompilingShaders
        } else {
            if !a.ready || a.entered || self.scene.cpu_scene.is_none() {
                return;
            }
            if self.scene.world_source.is_none() {
                bri_progress::Stage::BuildingBricks
            } else if !self.scene_pipelines_ready() {
                bri_progress::Stage::CompilingShaders
            } else {
                return;
            }
        };
        if a.progress.snapshot().stage != stage {
            a.progress.begin(stage, bri_progress::Unit::Steps, None);
        }
    }

    /// A served game holds this player's entry until their machine finishes loading (v20-V21 spawned them only once their game had loaded): report that load is done, once per connection, when the rendered world is up. The server answers with a no-op when there was nothing to release (a map change re-enters players at once).
    fn report_load_complete(&mut self, a: &mut Attempt) {
        if !a.ready
            || a.load_reported
            || !self.scene_pipelines_ready()
            || self.scene.world_source.is_none()
            || a.view.is_none()
        {
            return;
        }
        a.load_reported = true;
        let _ = a.worker.request(REPORT_REQUEST, Command::LoadComplete);
    }
    /// Enters the game once the connection is ready and the world is built.
    fn enter_when_ready(&mut self, a: &mut Attempt) -> Result<()> {
        if a.ready
            && !a.entered
            && self.scene.world_source.is_some()
            && self.scene_pipelines_ready()
            && let Some(scene) = &self.scene.cpu_scene
        {
            self.ui.apply_session(
                a.id,
                UiUpdate::ActionResult {
                    id: a.id,
                    result: Ok(()),
                },
            );
            self.ui.apply_session(
                a.id,
                UiUpdate::Connection(ConnectionState::InGame {
                    server_name: a.name.clone(),
                    max_players: a.max_players,
                    local: a.local,
                    single_player: a.single,
                    admin: a.view.as_ref().is_some_and(|v| v.administrator),
                }),
            );
            let palette = &a
                .view
                .as_ref()
                .context("Ready connection has no world")?
                .world
                .palette;
            for update in self.map_setup_updates(scene, palette)? {
                self.ui.apply_session(a.id, update);
            }
            // Let the minigame rules decide building/painting afresh.
            self.combat.building_allowed = None;
            self.combat.painting_allowed = None;
            a.entered = true;
            log_entered(a);
            self.net.reconnects = 0;
            for text in std::mem::take(&mut self.net.join_notices) {
                self.ui.apply_session(a.id, UiUpdate::Chat { text });
            }
            // Admins hear once per game what this computer's Add-Ons lack.
            if a.view.as_ref().is_some_and(|v| v.administrator)
                && let Some(text) = self.addons.add_on_health.summary()
            {
                self.ui.apply_session(a.id, UiUpdate::Chat { text });
            }
            // A game this player hosts runs their own Add-Ons' code; someone
            // else's server runs only code the player trusted for its host
            // key (never its address, which another host can take over).
            let server = a
                .view
                .as_ref()
                .map_or_else(String::new, |v| v.host_key.clone());
            // The code of the Add-Ons this game runs: the server's list when
            // joining changed it, else this client's own.
            let set = (!a.local)
                .then(|| a.joined.lock().ok().and_then(|mut slot| slot.take()))
                .flatten()
                .unwrap_or_else(|| self.content.paths.packages.clone());
            if self.addons.client_code.loaded_from() != Some(&set) {
                self.addons.client_code =
                    crate::client_code::ClientCode::load(&self.content.paths.root, &set);
            }
            self.addons.client_code.start(
                if a.local {
                    crate::client_code::Host::Local
                } else {
                    crate::client_code::Host::Remote(&server)
                },
                &self.state_dir,
            );
            // Code the player has not trusted on this server yet: ask before
            // any of it runs. Leave ends the game.
            if !a.local
                && let Some(prompt) = self.addons.client_code.trust_prompt(
                    &server,
                    &plain_chat(&a.name),
                    &self.state_dir,
                )
            {
                self.ui
                    .apply_session(a.id, UiUpdate::Question(trust_question(&prompt)));
            }
            if let Some(view) = &a.view {
                self.reset_weapon_effect_session(a.id, view.checkpoint_cue_cursor);
            }
            // `handleYourSpawn`: no favorites auto-buy in a local Tutorial,
            // whose lessons hand out the bricks.
            let tutorial = a.local
                && a.view
                    .as_ref()
                    .is_some_and(|v| bri_sim::tutorial::is_map(&v.world.map_id));
            if !tutorial {
                self.ui.apply_session(a.id, UiUpdate::FirstSpawn);
            }
            self.ui
                .core
                .request(UiAction::SetAvatar(self.ui.settings().avatar));
            // `clientCmdTrustListUpload_Start`; the reply needs no handling.
            let list = crate::trust_list::TrustList::load(&self.state_dir.join("trust-list.json"));
            a.worker
                .request(REPORT_REQUEST, Command::TrustList(list.entries()))?;
        }
        Ok(())
    }

    /// Hands the session's view to the interface: environment, players,
    /// minigames and the other windows that follow the game.
    fn present_session(&mut self, a: &mut Attempt) -> Result<()> {
        if let Some(view) = &a.view {
            // The Environment window's view: on every change, and each
            // second while a day/night cycle turns.
            if let Some(scene) = &self.scene.cpu_scene {
                let next = bri_ui::models::environment::EnvironmentView {
                    authored: authored_environment(scene),
                    settings: view.environment.clone(),
                    tick: view.tick,
                };
                let due = self
                    .net
                    .environment_sent
                    .as_ref()
                    .is_none_or(|(session, sent)| {
                        *session != a.id
                            || sent.authored != next.authored
                            || sent.settings != next.settings
                            || next.settings.day_cycle.is_some()
                                && next.tick.abs_diff(sent.tick)
                                    >= bri_content::atmosphere::TICKS_PER_SECOND
                    });
                if due {
                    self.net.environment_sent = Some((a.id, next.clone()));
                    self.ui.apply_session(a.id, UiUpdate::Environment(next));
                }
            }
            if let Some(snapshot) = &view.admin_snapshot
                && (self.ui.core.admin.snapshot.is_none()
                    || snapshot.revision > self.ui.core.admin.revision)
            {
                self.ui.apply_session(
                    a.id,
                    UiUpdate::Admin(bri_ui::models::admin::AdminUpdate::State(
                        crate::admin_ui::state(snapshot),
                    )),
                );
            }
            for line in &view.chat {
                if line.id > a.last_chat {
                    self.show_chat_line(a.id, line);
                    a.last_chat = line.id;
                }
            }
            // MsgStartTalking / MsgStopTalking keep WhoTalkSO's order.
            let talking = &mut a.talking;
            talking.retain(|o| view.vitals.get(o).is_some_and(|v| v.talking));
            for (owner, vitals) in &view.vitals {
                if vitals.talking && !talking.contains(owner) {
                    talking.push(*owner);
                }
            }
            let names = talking
                .iter()
                .filter_map(|o| view.names.get(o))
                .map(|n| plain_chat(n))
                .collect();
            self.ui.apply_session(a.id, UiUpdate::Talking(names));
            if a.entered
                && let Some(router) = &a.router
            {
                while let Ok(notice) = router.try_recv() {
                    for (text, confirm) in self.host_notice(notice) {
                        self.ui.apply_session(
                            a.id,
                            UiUpdate::Chat {
                                text: format!("\u{E006}{}", plain_chat(&text)),
                            },
                        );
                        if let Some(update) = confirm {
                            self.ui.apply_session(a.id, update);
                        }
                    }
                }
            }
            // Rank and bot classification from the host's administration list. Names
            // are unique on a server, so they pair the two lists.
            let player = |name: &str| {
                view.admin_snapshot
                    .as_ref()
                    .and_then(|s| s.players.iter().find(|p| p.name == name))
            };
            self.ui.apply_session(
                a.id,
                UiUpdate::Players {
                    // Players still loading are listed from the moment they
                    // connect, as v20's `onConnect` adds them.
                    rows: view
                        .names
                        .iter()
                        .map(|(&owner, name)| (owner, name, false))
                        .chain(
                            view.loading
                                .iter()
                                .filter(|(owner, _)| !view.names.contains_key(owner))
                                .map(|(&owner, name)| (owner, name, true)),
                        )
                        .map(|(owner, name, loading)| PlayerRow {
                            id: owner,
                            bot: player(name).is_some_and(|p| p.bot),
                            name: plain_chat(name),
                            score: view.vitals.get(&owner).map_or(0, |v| {
                                v.score.clamp(i32::MIN as i64, i32::MAX as i64) as i32
                            }),
                            admin: player(name).map(|p| p.role).map_or(
                                owner == view.owner && view.administrator,
                                bri_admin::Role::is_admin,
                            ),
                            super_admin: player(name)
                                .is_some_and(|p| p.role == bri_admin::Role::SuperAdmin),
                            bl_id: a
                                .trust
                                .get(&owner)
                                .and_then(|t| t.principal.as_ref())
                                .map(crate::trust_list::display_id),
                            trust: crate::trust_list::label(a.trust.get(&owner).map_or(
                                if owner == view.owner {
                                    bri_sim::session::TrustLevel::You
                                } else {
                                    bri_sim::session::TrustLevel::None
                                },
                                |t| t.level,
                            ))
                            .into(),
                            ignoring: a.trust.get(&owner).is_some_and(|t| t.ignoring),
                            loading,
                        })
                        .collect(),
                    server_name: a.name.clone(),
                    max_players: a.max_players,
                    voice_chat: view.voice_chat,
                    voice_muted: self.voice.muted().iter().copied().collect(),
                    server_voice_muted: view.voice_muted.iter().copied().collect(),
                    voice_speaking: self.voice.speaking_owners(view.owner).into_iter().collect(),
                },
            );
        }
        Ok(())
    }
}

/// Closes the load's trail in the session log (`App::show_progress`) with
/// how long its last stage took.
fn log_entered(a: &mut Attempt) {
    if let Some((_, since)) = a.logged_stage.take() {
        let map = a.progress.subject().unwrap_or_else(|| a.name.clone());
        bri_console::echo(format!(
            "Loading {map}: IN GAME (after {} ms)",
            since.elapsed().as_millis()
        ));
    }
}

/// An Add-On's panel as the panel screen lays it out, with its pictures read
/// from the Add-On that showed it.
fn panel_view(
    shown: bri_sim::session::PanelShown,
    catalog: Option<&bri_package_runtime::Catalog>,
    textures: &mut crate::panel_textures::PanelTextures,
) -> bri_ui::api::PanelView {
    use bri_package_runtime::panel::{PanelAction, PanelAlign, PanelKind};
    use bri_ui::api::{PanelBackgroundView, PanelButtonView, PanelItemView};
    let panel = shown.panel;
    let package = shown.package;
    let mut picture = |texture: &str| {
        (!texture.is_empty())
            .then(|| textures.picture(catalog, &package, texture))
            .flatten()
    };
    let rect = |x: Option<i16>, y: Option<i16>, w: Option<u16>, h: Option<u16>| {
        Some([i32::from(x?), i32::from(y?), i32::from(w?), i32::from(h?)])
    };
    let background = panel.background.map(|b| PanelBackgroundView {
        picture: picture(&b.texture),
        slice: b.slice,
        tint: b.tint.unwrap_or([1.0; 4]),
    });
    // A text or list item's own place, when the rules gave one.
    let place = |x: Option<i16>, y: Option<i16>, width: Option<u16>| {
        Some(bri_ui::api::PanelPlace {
            x: i32::from(x?),
            y: i32::from(y?),
            width,
        })
    };
    let items = panel
        .items
        .into_iter()
        .map(|item| {
            let max = item.max_chars();
            match item.kind {
                PanelKind::Text => PanelItemView::Text {
                    text: item.text,
                    style: bri_ui::api::PanelTextView {
                        size: item.size,
                        font: Some(item.font).filter(|f| !f.is_empty()),
                        color: item.color,
                        align: match item.align.unwrap_or_default() {
                            PanelAlign::Left => bri_ui::api::PanelAlign::Left,
                            PanelAlign::Center => bri_ui::api::PanelAlign::Center,
                            PanelAlign::Right => bri_ui::api::PanelAlign::Right,
                        },
                        height: item.height,
                        place: place(item.x, item.y, item.w),
                    },
                },
                PanelKind::List => PanelItemView::List {
                    id: item.id,
                    rows: item.rows,
                    selected: item.selected,
                    height: item.height.unwrap_or(120),
                    drag: item.drag,
                    filter: item.filter,
                    columns: item.columns,
                    icons: item.icons.iter().map(|i| picture(i)).collect(),
                    place: place(item.x, item.y, item.w),
                    color: item.color,
                    back: item.back,
                },
                PanelKind::Field => PanelItemView::Field {
                    id: item.id,
                    label: item.label,
                    text: item.text,
                    max,
                },
                PanelKind::Buttons => PanelItemView::Buttons(
                    item.buttons
                        .into_iter()
                        .map(|b| {
                            let normal = picture(&b.texture);
                            // Without its own hover picture a button keeps its normal one.
                            let hover = if b.hover_texture.is_empty() {
                                normal
                            } else {
                                picture(&b.hover_texture)
                            };
                            PanelButtonView {
                                rect: rect(b.x, b.y, b.w, b.h),
                                id: b.id,
                                label: b.label,
                                picture: normal,
                                hover_picture: hover,
                                color: b.color,
                                action: b.action.map(|a| match a {
                                    PanelAction::Settings => bri_ui::api::PanelAction::Settings,
                                    PanelAction::Disconnect => bri_ui::api::PanelAction::Disconnect,
                                    PanelAction::Quit => bri_ui::api::PanelAction::Quit,
                                }),
                            }
                        })
                        .collect(),
                ),
                PanelKind::Image => PanelItemView::Image {
                    picture: picture(&item.texture),
                    rect: rect(item.x, item.y, item.w, item.h).unwrap_or_default(),
                    tint: item.tint.unwrap_or([1.0; 4]),
                },
            }
        })
        .collect();
    bri_ui::api::PanelView {
        package: package.clone(),
        id: panel.id,
        title: panel.title,
        width: panel.width,
        height: panel.height,
        items,
        border: panel.border,
        modal: panel.modal,
        background,
    }
}
