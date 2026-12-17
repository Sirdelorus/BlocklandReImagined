//! Hardware-free runtime behaviour tests (offline/null output only).

mod common;

use bri_audio::*;
use common::*;

fn offline(cfg: impl FnOnce(&mut RuntimeConfig)) -> AudioRuntime {
    let mut c = RuntimeConfig::default();
    c.engine.sample_rate = OUT_RATE;
    cfg(&mut c);
    AudioRuntime::new(bank(), c, OutputKind::Offline).unwrap()
}

fn linear(c: &mut RuntimeConfig) {
    c.engine.gain_curve = GainCurve::Linear;
}

fn seconds(rt: &mut AudioRuntime, s: f32) -> Vec<f32> {
    rt.render_offline((s * OUT_RATE as f32) as usize)
}

fn assert_finite(v: &[f32]) {
    assert!(
        v.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
        "non-finite or out-of-range sample"
    );
}

#[test]
fn one_shot_plays_then_finishes_and_frees_its_voice() {
    let mut rt = offline(|_| {});
    let h = rt.play("UiSound", Placement::Listener).unwrap();
    let a = seconds(&mut rt, 0.1);
    assert!(rms(&a) > 0.01);
    assert_eq!(rt.stats().real_voices, 1);
    let b = seconds(&mut rt, 0.3); // clip is 0.25 s
    assert_finite(&b);
    let ev = rt.drain_events();
    assert!(ev.contains(&AudioEvent::Started {
        handle: h,
        real: true
    }));
    assert!(ev.contains(&AudioEvent::Finished { handle: h }));
    assert_eq!(rt.stats().real_voices, 0);
    let tail = seconds(&mut rt, 0.05);
    assert_eq!(rms(&tail), 0.0);
}

/// Quiet one-shot music and fade-in silence must not hit effects-only MIN_GAIN.
#[test]
fn quiet_music_one_shots_start_silent_and_can_fade_without_a_burst() {
    use std::sync::Arc;
    let mut rt = offline(linear);
    let asset = Arc::new(rt.bank().resolve("UiSound").unwrap().as_music(false));
    let h = rt.play_asset(asset, Placement::Listener, 0.0).unwrap();
    assert_eq!(rms(&seconds(&mut rt, 0.02)), 0.0);
    assert!(rt.drain_events().contains(&AudioEvent::Started {
        handle: h,
        real: true
    }));
    rt.set_voice_params(h, 0.01, 1.0).unwrap();
    let quiet = seconds(&mut rt, 0.05);
    assert!(rms(&quiet) > 0.0001);
    assert_finite(&quiet);
    rt.set_volume(VolumeControl::Music, 0.0).unwrap();
    let muted = seconds(&mut rt, 0.05);
    assert_eq!(rms(&muted[muted.len() / 2..]), 0.0);
    seconds(&mut rt, 0.3);
    assert!(
        rt.drain_events()
            .contains(&AudioEvent::Finished { handle: h })
    );
}

#[test]
fn resampled_duration_matches_source_duration() {
    let mut rt = offline(|_| {});
    rt.play("UiSound", Placement::Listener).unwrap(); // 0.25 s at 22.05 kHz
    let out = seconds(&mut rt, 0.5);
    let last_nonzero = out
        .chunks(2)
        .rposition(|f| f[0] != 0.0 || f[1] != 0.0)
        .unwrap();
    let played = (last_nonzero + 1) as f32 / OUT_RATE as f32;
    assert!((played - 0.25).abs() < 0.002, "played {played} s");
}

/// V20/V21 parity: the game's time scale bends audio playback - pitch and
/// tempo together - so a one-shot at 2x finishes in half the wall time and
/// at half speed drags out to twice as long.
#[test]
fn time_scale_bends_playback_rate_and_pitch() {
    let played_for = |scale: f32, render: f32| -> f32 {
        let mut rt = offline(|_| {});
        rt.set_time_scale(scale).unwrap();
        rt.play("UiSound", Placement::Listener).unwrap(); // 0.25 s at 1x
        let out = seconds(&mut rt, render);
        let last_nonzero = out
            .chunks(2)
            .rposition(|f| f[0] != 0.0 || f[1] != 0.0)
            .unwrap();
        (last_nonzero + 1) as f32 / OUT_RATE as f32
    };
    let fast = played_for(2.0, 0.5);
    assert!((fast - 0.125).abs() < 0.004, "played {fast} s");
    let slow = played_for(0.5, 0.6);
    assert!((slow - 0.5).abs() < 0.008, "played {slow} s");

    // A degenerate scale falls back to normal speed instead of muting the mixer.
    let mut rt = offline(|_| {});
    rt.set_time_scale(f32::NAN).unwrap();
    assert!(rt.play("UiSound", Placement::Listener).is_ok());
    seconds(&mut rt, 0.3);
}

#[test]
fn loop_continues_until_stopped_and_stop_is_declicked() {
    let mut rt = offline(|_| {});
    let h = rt.play("Loop2dSound", Placement::Listener).unwrap();
    let a = seconds(&mut rt, 2.5); // clip is 1 s
    assert_finite(&a);
    assert!(
        rms(&a[a.len() - 4800..]) > 0.05,
        "still audible after wrapping twice"
    );
    rt.stop(h).unwrap();
    let b = seconds(&mut rt, 0.02);
    // 5 ms fade: first samples still non-zero, last 10 ms silent.
    assert!(b[..40].iter().any(|s| *s != 0.0));
    assert_eq!(rms(&b[b.len() - 960..]), 0.0);
    assert!(
        rt.drain_events()
            .contains(&AudioEvent::Stopped { handle: h })
    );
    assert_eq!(rt.stats().real_voices + rt.stats().virtual_voices, 0);
}

#[test]
fn attenuation_follows_torque_linear_rolloff() {
    // LoopSound: reference 5, max 30. Linear curve for exact ratios.
    let level = |d: f32| {
        let mut rt = offline(linear);
        rt.play("LoopSound", Placement::World([0.0, 0.0, -d]))
            .unwrap();
        rms(&seconds(&mut rt, 0.5))
    };
    let near = level(2.0);
    let refd = level(5.0);
    let half = level(17.5);
    let edge = level(30.0);
    let far = level(45.0);
    assert!(
        (near - refd).abs() < 1e-4,
        "full volume inside reference distance"
    );
    assert!(
        (half / refd - 0.5).abs() < 0.01,
        "half way => 0.5, got {}",
        half / refd
    );
    assert_eq!(edge, 0.0);
    assert_eq!(far, 0.0);

    // Default Torque gain table: monotonic and quieter than linear at half distance.
    let mut rt = offline(|_| {});
    rt.play("LoopSound", Placement::World([0.0, 0.0, -17.5]))
        .unwrap();
    let table_half = rms(&seconds(&mut rt, 0.5));
    assert!(table_half > 0.0 && table_half < half);
}

/// Max's video: a crash seen through a portal is heard as near as it
/// shows, and from that side, not from wherever it really is (here 100
/// units off, past LoopSound's 30 unit reach).
#[test]
fn a_sound_seen_through_a_window_is_heard_from_where_it_shows() {
    // A window ahead in the plane z = -2 leads 100 along x, the same way
    // round: the far face is at x = 100, facing -z.
    let window = Window {
        ear: Listener {
            position: [100.0, 0.0, 0.0],
            ..Listener::default()
        },
        centre: [100.0, 0.0, -2.0],
        normal: [0.0, 0.0, -1.0],
        u: [1.0, 0.0, 0.0],
        v: [0.0, 1.0, 0.0],
        half: [2.0, 2.0],
    };
    let level = |at: Vec3, windows: &[Window]| {
        let mut rt = offline(linear);
        rt.set_windows(windows).unwrap();
        rt.play("LoopSound", Placement::World(at)).unwrap();
        rms_lr(&seconds(&mut rt, 0.5)[9600..])
    };
    let (dl, dr) = level([1.0, 0.0, -8.0], &[]);
    // The same source past the far face, a little to the right.
    let (l, r) = level([101.0, 0.0, -8.0], &[window]);
    assert!(
        (l - dl).abs() < 0.02 * dl && (r - dr).abs() < 0.02 * dr,
        "through {l}/{r}, direct {dl}/{dr}"
    );
    assert!(r > l, "heard from its right");
    // Without the window, too far to hear.
    let (l, r) = level([101.0, 0.0, -8.0], &[]);
    assert_eq!(l + r, 0.0);
}

#[test]
fn panning_uses_listener_orientation_y_up() {
    let mut rt = offline(|_| {});
    rt.play("LoopSound", Placement::World([3.0, 0.0, 0.0]))
        .unwrap(); // +X = right of default listener
    let (l, r) = rms_lr(&seconds(&mut rt, 0.3));
    assert!(r > 10.0 * l.max(1e-6), "l={l} r={r}");
    // Turn to face +X (right becomes +Z): source is now straight ahead.
    rt.set_listener(Listener {
        forward: [1.0, 0.0, 0.0],
        ..Listener::default()
    })
    .unwrap();
    let (l, r) = rms_lr(&seconds(&mut rt, 0.3)[4800..]);
    assert!(
        (l - r).abs() / r < 0.02,
        "centred after turning: l={l} r={r}"
    );
}

#[test]
fn attached_sources_follow_entities_and_despawn_stops_them() {
    let mut rt = offline(linear);
    let car = EntityKey(7);
    let engine = rt
        .play(
            "LoopSound",
            Placement::Attached {
                entity: car,
                position: [0.0, 0.0, -2.0],
            },
        )
        .unwrap();
    let other = rt
        .play(
            "LoopSound",
            Placement::Attached {
                entity: EntityKey(8),
                position: [0.0, 0.0, -2.0],
            },
        )
        .unwrap();
    let close = rms(&seconds(&mut rt, 0.2));
    rt.update_entity(car, [0.0, 0.0, -17.5]).unwrap();
    let moved = rms(&seconds(&mut rt, 0.2)[2400..]);
    assert!(moved < close * 0.9, "moving one source away lowers the mix");
    rt.despawn(car).unwrap();
    seconds(&mut rt, 0.05);
    let ev = rt.drain_events();
    assert!(ev.contains(&AudioEvent::Stopped { handle: engine }));
    assert!(!ev.contains(&AudioEvent::Stopped { handle: other }));
    assert_eq!(rt.stats().real_voices, 1);
    rt.despawn(EntityKey(8)).unwrap();
    seconds(&mut rt, 0.05);
    assert_eq!(rt.stats().real_voices, 0);
}

#[test]
fn master_channel_and_music_gains() {
    let mut rt = offline(|_| {});
    rt.play("Loop2dSound", Placement::Listener).unwrap(); // effects (channel 2)
    let base = rms(&seconds(&mut rt, 0.2));
    assert!(base > 0.0);
    rt.set_volume(VolumeControl::Effects, 0.0).unwrap();
    assert_eq!(rms(&seconds(&mut rt, 0.2)[4800..]), 0.0);
    rt.set_volume(VolumeControl::Effects, 1.0).unwrap();
    assert!(rt.apply_ui_volume("master", 0.0).unwrap());
    assert_eq!(rms(&seconds(&mut rt, 0.2)[4800..]), 0.0);
    assert!(!rt.apply_ui_volume("bogus", 1.0).unwrap());
    rt.apply_ui_volume("master", 1.0).unwrap();
    rt.apply_ui_volume("shell", 0.0).unwrap(); // interface channel does not affect effects
    assert!(rms(&seconds(&mut rt, 0.2)[4800..]) > 0.0);

    let mut rt = offline(|_| {});
    rt.play("musicData_Test", Placement::Listener).unwrap();
    assert!(rms(&seconds(&mut rt, 0.2)) > 0.0);
    rt.set_volume(VolumeControl::Music, 0.0).unwrap();
    assert_eq!(rms(&seconds(&mut rt, 0.2)[4800..]), 0.0);
}

/// A rule turns the world (the effects bus) down; music and a rule's own
/// bed stay as they were.
#[test]
fn the_world_gain_turns_effects_down_but_not_music_or_beds() {
    let mut rt = offline(|_| {});
    rt.play("Loop2dSound", Placement::Listener).unwrap();
    let base = rms(&seconds(&mut rt, 0.2));
    rt.set_volume(VolumeControl::World, 0.5).unwrap();
    let half = rms(&seconds(&mut rt, 0.2)[4800..]);
    assert!(half > 0.0 && half < base, "{half} vs {base}");
    rt.set_volume(VolumeControl::World, 0.0).unwrap();
    assert_eq!(rms(&seconds(&mut rt, 0.2)[4800..]), 0.0);

    let mut rt = offline(|_| {});
    rt.play("musicData_Test", Placement::Listener).unwrap();
    rt.set_volume(VolumeControl::World, 0.0).unwrap();
    assert!(rms(&seconds(&mut rt, 0.2)[4800..]) > 0.0);

    let mut rt = offline(|_| {});
    let bed = std::sync::Arc::new(rt.bank().resolve("Loop2dSound").unwrap().as_ambient(None));
    rt.play_asset(bed, Placement::Listener, 1.0).unwrap();
    rt.set_volume(VolumeControl::World, 0.0).unwrap();
    assert!(rms(&seconds(&mut rt, 0.2)[4800..]) > 0.0);
}

#[test]
fn voice_pressure_is_bounded_observable_and_leak_free() {
    let mut rt = offline(|c| c.command_capacity = 20_000);
    let mut handles = Vec::new();
    for i in 0..40 {
        // Increasing distance: later sounds are quieter.
        handles.push(
            rt.play("BoomSound", Placement::World([0.0, 0.0, -(i as f32)]))
                .unwrap(),
        );
    }
    seconds(&mut rt, 0.01);
    let s = rt.stats();
    assert_eq!(s.real_voices, 16);
    let culled = rt
        .drain_events()
        .iter()
        .filter(|e| {
            matches!(
                e,
                AudioEvent::Culled {
                    reason: CullReason::VoicePressure,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        culled, 24,
        "one-shots beyond the budget are culled, not queued"
    );

    // Sustained spam: 10,000 one-shots over 10 simulated seconds.
    for n in 0..10_000u32 {
        rt.play(
            "BoomSound",
            Placement::World([0.0, 0.0, -((n % 50) as f32)]),
        )
        .unwrap();
        if n % 100 == 0 {
            rt.update(0.1);
            let s = rt.stats();
            assert!(s.real_voices <= 16 && s.virtual_voices == 0);
            rt.drain_events();
        }
    }
    seconds(&mut rt, 1.0);
    let s = rt.stats();
    assert_eq!(
        s.real_voices + s.virtual_voices,
        0,
        "every one-shot retired"
    );
    let requested = 40 + 10_000;
    assert_eq!(
        s.started + s.rejected,
        requested,
        "every request started or was rejected"
    );
    assert_eq!(
        s.started,
        s.finished + s.stopped + s.culled,
        "every started voice retired"
    );
    assert_eq!(s.commands_dropped, 0);
    // 16 in-phase copies exceed full scale: output is clamped and the clipping is counted.
    assert!(s.peak.is_finite() && s.peak > 1.0 && s.clipped_samples > 0);
}

#[test]
fn loopers_virtualize_under_pressure_and_revive() {
    let mut rt = offline(|c| c.engine.voices.max_virtual_voices = 8);
    let mut near = Vec::new();
    for _ in 0..16 {
        near.push(
            rt.play("LoopSound", Placement::World([0.0, 0.0, -1.0]))
                .unwrap(),
        );
    }
    let far = rt
        .play("LoopSound", Placement::World([0.0, 0.0, -20.0]))
        .unwrap();
    seconds(&mut rt, 0.05);
    let s = rt.stats();
    assert_eq!((s.real_voices, s.virtual_voices), (16, 1));
    assert!(rt.drain_events().contains(&AudioEvent::Started {
        handle: far,
        real: false
    }));

    // Virtual list is bounded.
    for _ in 0..20 {
        rt.play("LoopSound", Placement::World([0.0, 0.0, -25.0]))
            .unwrap();
    }
    seconds(&mut rt, 0.05);
    assert_eq!(rt.stats().virtual_voices, 8);
    assert!(rt.drain_events().iter().any(|e| matches!(
        e,
        AudioEvent::Culled {
            reason: CullReason::VirtualLimit,
            ..
        }
    )));

    // Free a real voice: the loudest eligible virtual looper revives after the delay.
    rt.stop(near[0]).unwrap();
    seconds(&mut rt, 0.2);
    assert_eq!(
        rt.stats().real_voices,
        15,
        "not before the 500 ms uncull delay"
    );
    seconds(&mut rt, 0.5);
    assert_eq!(rt.stats().real_voices, 16);
    assert!(
        rt.drain_events()
            .contains(&AudioEvent::Revived { handle: far })
    );
    rt.stop_all().unwrap();
    seconds(&mut rt, 0.05);
    let s = rt.stats();
    assert_eq!(s.real_voices + s.virtual_voices, 0);
}

#[test]
fn inaudible_one_shots_are_not_started() {
    let mut rt = offline(|_| {});
    let h = rt
        .play("BoomSound", Placement::World([0.0, 0.0, -100.0]))
        .unwrap();
    seconds(&mut rt, 0.01);
    assert!(rt.drain_events().contains(&AudioEvent::Culled {
        handle: h,
        reason: CullReason::BelowMinimumGain
    }));
    assert_eq!(rt.stats().real_voices, 0);
}

#[test]
fn three_d_description_without_position_plays_2d() {
    let mut rt = offline(|_| {});
    rt.play("BoomSound", Placement::Listener).unwrap(); // like client.play2D(profile)
    let (l, r) = rms_lr(&seconds(&mut rt, 0.1));
    assert!(l > 0.01 && (l - r).abs() < 1e-6);
}

#[test]
fn missing_and_unknown_sounds_fail_cleanly() {
    let mut rt = offline(|_| {});
    assert!(matches!(
        rt.play("MissingSound", Placement::Listener),
        Err(AudioError::SoundUnavailable { .. })
    ));
    assert!(matches!(
        rt.play("NoSuchSound", Placement::Listener),
        Err(AudioError::UnknownSound(_))
    ));
    assert!(matches!(
        rt.play_trigger("no.such.trigger", Placement::Listener),
        Err(AudioError::UnknownSound(_))
    ));
    let h = rt
        .play_trigger("test.boom", Placement::World([0.0, 0.0, -1.0]))
        .unwrap();
    seconds(&mut rt, 0.01);
    assert!(rt.drain_events().contains(&AudioEvent::Started {
        handle: h,
        real: true
    }));
    // Invalid positions / listener are ignored rather than poisoning the mix.
    rt.set_listener(Listener {
        forward: [0.0, 1.0, 0.0],
        ..Listener::default()
    })
    .unwrap();
    rt.update_entity(EntityKey(1), [f32::NAN, 0.0, 0.0])
        .unwrap();
    rt.play("BoomSound", Placement::World([f32::INFINITY, 0.0, 0.0]))
        .unwrap();
    assert_finite(&seconds(&mut rt, 0.1));
}

#[test]
fn full_command_queue_reports_and_drops() {
    let mut rt = offline(|c| c.command_capacity = 16);
    let mut errors = 0;
    for _ in 0..40 {
        if matches!(
            rt.play("UiSound", Placement::Listener),
            Err(AudioError::QueueFull)
        ) {
            errors += 1;
        }
    }
    assert_eq!(errors, 24);
    assert_eq!(rt.stats().commands_dropped, 24);
    seconds(&mut rt, 0.01);
    assert!(
        rt.play("UiSound", Placement::Listener).is_ok(),
        "queue drains on render"
    );
}

#[test]
fn streamed_music_loops_seamlessly() {
    let mut rt = offline(linear);
    rt.play("musicData_Test", Placement::World([0.0, 0.0, -1.0]))
        .unwrap(); // 0.7 s streamed clip
    let out = seconds(&mut rt, 3.0);
    assert_finite(&out);
    // No dropout across loop boundaries: every 10 ms window has energy.
    for (i, w) in out.chunks(960).enumerate() {
        assert!(rms(w) > 0.05, "silent window {i}");
    }
    assert_eq!(rt.stats().real_voices, 1);
}

#[test]
fn music_disable_suspends_and_enable_restarts() {
    let mut rt = offline(|_| {});
    rt.play("musicData_Test", Placement::Listener).unwrap();
    rt.play("Loop2dSound", Placement::Listener).unwrap();
    seconds(&mut rt, 0.1);
    rt.set_music_enabled(false).unwrap();
    let with_effects_only = rms(&seconds(&mut rt, 0.2)[4800..]);
    let s = rt.stats();
    assert_eq!((s.real_voices, s.suspended_voices), (1, 1));
    assert!(
        with_effects_only > 0.0,
        "disabling music does not stop other sounds"
    );
    rt.set_music_enabled(true).unwrap();
    seconds(&mut rt, 0.1);
    assert_eq!(rt.stats().real_voices, 2);
    rt.set_music_enabled(false).unwrap();
    let h = rt.play("musicData_Test", Placement::Listener).unwrap();
    seconds(&mut rt, 0.01);
    assert!(rt.drain_events().contains(&AudioEvent::Started {
        handle: h,
        real: false
    }));
    assert_eq!(rt.stats().suspended_voices, 2);
}

/// A placed 3D sound with a stereo clip (the Mini-Nuke's launch and blast)
/// is folded to mono, then panned and faded with distance like any other.
/// OpenAL played it unplaced at full volume wherever it went off.
#[test]
fn placed_stereo_clips_are_spatialised() {
    // StereoSound: reference 10, max 60; its right channel is silent.
    let level = |at: [f32; 3]| {
        let mut rt = offline(linear);
        rt.play("StereoSound", Placement::World(at)).unwrap();
        rms_lr(&seconds(&mut rt, 0.2))
    };
    let (l, r) = level([5.0, 0.0, 0.0]); // right of the listener
    assert!(r > 10.0 * l.max(1e-6), "panned right: l={l} r={r}");
    let (l, r) = level([-5.0, 0.0, 0.0]);
    assert!(l > 10.0 * r.max(1e-6), "panned left: l={l} r={r}");
    let near = level([0.0, 0.0, -5.0]);
    assert!(
        near.0 > 0.01 && (near.0 - near.1).abs() / near.0 < 0.02,
        "both ears hear the folded clip ahead: {near:?}"
    );
    let half = level([0.0, 0.0, -35.0]);
    assert!(
        (half.0 / near.0 - 0.5).abs() < 0.01,
        "half way to max distance => 0.5, got {}",
        half.0 / near.0
    );
    assert_eq!(
        level([0.0, 0.0, -60.0]),
        (0.0, 0.0),
        "silent at max distance"
    );
}

/// Played at the listener (2D), a stereo clip keeps its channels.
#[test]
fn unplaced_stereo_clips_keep_their_channels() {
    let mut rt = offline(|_| {});
    rt.play("StereoSound", Placement::Listener).unwrap();
    let (l, r) = rms_lr(&seconds(&mut rt, 0.2));
    assert!(l > 0.05, "left channel carries the clip's left channel");
    assert_eq!(r, 0.0, "the clip's right channel is silent");
}

#[test]
fn mono_output_and_determinism() {
    let render = || {
        let mut rt = offline(|c| c.engine.channels = 1);
        rt.play("LoopSound", Placement::World([2.0, 0.0, -4.0]))
            .unwrap();
        rt.play("UiSound", Placement::Listener).unwrap();
        let mut out = seconds(&mut rt, 0.3);
        rt.update_entity(EntityKey(1), [0.0; 3]).unwrap();
        out.extend(seconds(&mut rt, 0.3));
        out
    };
    let a = render();
    let b = render();
    assert_eq!(a.len(), (0.6 * OUT_RATE as f32) as usize);
    assert!(rms(&a) > 0.0);
    assert!(a == b, "identical commands give bit-identical output");
}

#[test]
fn update_tick_advances_null_output_time() {
    let mut rt = AudioRuntime::new(bank(), RuntimeConfig::default(), OutputKind::Null).unwrap();
    let h = rt.play("UiSound", Placement::Listener).unwrap();
    for _ in 0..20 {
        rt.update(1.0 / 60.0);
    }
    assert!(
        rt.drain_events()
            .contains(&AudioEvent::Finished { handle: h })
    );
    assert!(rt.take_capture().is_empty(), "null output keeps nothing");
    let frames = rt.stats().frames_rendered;
    assert!(
        (frames as i64 - 16_000).abs() <= 1,
        "20 ticks of 1/60 s at 48 kHz, got {frames}"
    );
}

#[test]
fn device_output_is_explicit() {
    #[cfg(not(feature = "cpal-output"))]
    {
        let r = AudioRuntime::new(bank(), RuntimeConfig::default(), OutputKind::Device);
        assert!(matches!(r, Err(AudioError::Unsupported(_))));
        let (rt, why) = AudioRuntime::open_or_null(bank(), RuntimeConfig::default());
        assert!(why.is_some());
        assert_eq!(rt.output_format(), (48_000, 2));
    }
}

/// Upward zero crossings of the left channel: twice the pitch, twice as many.
fn crossings(stereo: &[f32]) -> usize {
    stereo
        .chunks(2)
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0)
        .count()
}

#[test]
fn a_playing_loop_changes_volume_and_pitch_in_place() {
    let mut rt = offline(linear);
    let clip = bri_audio::wav::encode_pcm16(22050, 1, &sine(22050, 1, 1.0, 220.0, 0.5));
    let mut asset = SoundAsset::decoded("engine", &clip, "wav", 10.0, 60.0).unwrap();
    asset.playback.looping = true;
    let h = rt
        .play_asset(std::sync::Arc::new(asset), Placement::Listener, 1.0)
        .unwrap();
    seconds(&mut rt, 0.05);
    let base = seconds(&mut rt, 0.5);
    rt.set_voice_params(h, 0.5, 2.0).unwrap();
    // One block to glide to the new gain.
    seconds(&mut rt, 0.05);
    let changed = seconds(&mut rt, 0.5);
    assert_finite(&changed);
    let ratio = rms(&changed) / rms(&base);
    assert!((ratio - 0.5).abs() < 0.05, "gain ratio {ratio}");
    let (a, b) = (crossings(&base) as f32, crossings(&changed) as f32);
    assert!((b / a - 2.0).abs() < 0.05, "{a} then {b} crossings");
    // Nonsense values neither silence it forever nor break the mix.
    rt.set_voice_params(h, f32::NAN, f32::INFINITY).unwrap();
    assert_finite(&seconds(&mut rt, 0.1));
    rt.set_voice_params(h, 1.0, 1.0).unwrap();
    seconds(&mut rt, 0.05);
    let back = seconds(&mut rt, 0.5);
    assert!((crossings(&back) as f32 / a - 1.0).abs() < 0.05);
    assert!(
        !rt.drain_events()
            .iter()
            .any(|e| matches!(e, AudioEvent::Finished { .. }))
    );
}

#[test]
fn a_cut_hearing_range_silences_a_sound_beyond_it_and_restores() {
    let mut rt = offline(linear);
    let clip = bri_audio::wav::encode_pcm16(22050, 1, &sine(22050, 1, 1.0, 220.0, 0.5));
    let mut asset = SoundAsset::decoded("hum", &clip, "wav", 10.0, 60.0).unwrap();
    asset.playback.looping = true;
    let h = rt
        .play_asset(
            std::sync::Arc::new(asset),
            Placement::World([0.0, 0.0, -30.0]),
            1.0,
        )
        .unwrap();
    seconds(&mut rt, 0.05);
    let open = rms(&seconds(&mut rt, 0.3));
    assert!(open > 0.01, "heard {open}");
    // A wall: the way carries 40% as far, so 30 units is beyond it.
    rt.set_voice_hearing(
        h,
        Hearing {
            reach: 0.4,
            reference: 0.35,
        },
    )
    .unwrap();
    seconds(&mut rt, 0.1);
    assert_eq!(rms(&seconds(&mut rt, 0.3)), 0.0);
    rt.set_voice_hearing(h, Hearing::CLEAR).unwrap();
    seconds(&mut rt, 0.1);
    assert!((rms(&seconds(&mut rt, 0.3)) / open - 1.0).abs() < 0.05);
}

#[test]
fn a_room_gives_effects_a_tail_and_a_dry_room_none() {
    let tail_after = |room: Room| {
        let mut rt = offline(linear);
        rt.set_reverb(room).unwrap();
        // The room glides in.
        seconds(&mut rt, 1.0);
        rt.play("BoomSound", Placement::Listener).unwrap();
        seconds(&mut rt, 0.3);
        let tail = seconds(&mut rt, 0.5);
        assert_finite(&tail);
        rms(&tail)
    };
    assert_eq!(tail_after(Room::DRY), 0.0);
    let wet = tail_after(Room {
        wet: 0.8,
        decay_seconds: 2.0,
    });
    assert!(wet > 0.001, "tail {wet}");
}

#[test]
fn a_sound_shaped_by_pitch_and_radius_plays_higher_and_carries_that_far() {
    let clip = bri_audio::wav::encode_pcm16(22050, 1, &sine(22050, 1, 1.0, 220.0, 0.5));
    let plain = SoundAsset::decoded("voice", &clip, "wav", 10.0, 60.0).unwrap();
    let shaped = plain.shaped(2.0, 30.0);
    assert_eq!(shaped.playback.pitch, 2.0 * plain.playback.pitch);
    let spatial = shaped.playback.spatial.as_ref().unwrap();
    assert_eq!(spatial.max_distance, 30.0);
    // The share of the reach that is full volume stays what it was.
    assert!((spatial.reference_distance - 5.0).abs() < 1e-4);
    let unshaped = plain.shaped(1.0, 0.0);
    assert_eq!(unshaped.playback.spatial, plain.playback.spatial);
}
