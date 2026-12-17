//! Soft voice budget: voices past the full-mix budget are demoted (attenuated
//! per rank, panned centred) instead of culled. See
//! docs/progress/2026-11-15-audio-soft-voice-budget.md. Music-bus voices rank
//! ahead of every world sound in that ranking and are parked last, so a quiet
//! music brick is never demoted or virtualized to protect a louder gunshot.
mod common;
use bri_audio::*;
use common::*;

fn offline(cfg: impl FnOnce(&mut RuntimeConfig)) -> AudioRuntime {
    let mut c = RuntimeConfig::default();
    c.engine.sample_rate = OUT_RATE;
    c.engine.gain_curve = GainCurve::Linear;
    cfg(&mut c);
    AudioRuntime::new(bank(), c, OutputKind::Offline).unwrap()
}

/// Eight world booms at increasing distance over a full-mix budget of two:
/// all eight start and mix (none culled), six are demoted, and the demoted
/// run carries measurably less energy than the same scene undemoted.
#[test]
fn dense_scene_demotes_instead_of_culling() {
    // Keep every voice far under the master limiter so the assertion below
    // measures the mix network's energy, not the limiter's output ceiling.
    let scene = |c: &mut RuntimeConfig, factor: f32| {
        c.engine.voices.max_real_voices = 2;
        c.engine.voices.max_mixed_voices = 8;
        c.engine.voices.demotion_gain_per_rank = factor;
    };

    let mut demoted = offline(|c| scene(c, 0.5));
    let mut undemoted = offline(|c| scene(c, 1.0));
    for rt in [&mut demoted, &mut undemoted] {
        rt.set_volume(VolumeControl::Master, 0.05).unwrap();
        for d in [1.0f32, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0] {
            rt.play("BoomSound", Placement::World([0.0, 0.0, -d]))
                .unwrap();
        }
    }
    let a = demoted.render_offline(OUT_RATE as usize / 10); // 0.1 s
    let b = undemoted.render_offline(OUT_RATE as usize / 10);

    let sa = demoted.stats();
    // Nothing rejected, culled or virtualized: the hard cap is 8 and eight
    // voices started. (Vanilla's 16 is the full-mix budget, not the cap.)
    assert_eq!((sa.rejected, sa.culled, sa.virtualized), (0, 0, 0));
    assert_eq!((sa.real_voices, sa.demoted_voices), (8, 6));
    // The two loudest keep full gain, so the cut is bounded by them; the six
    // over budget fade per rank and the mix energy drops by roughly sqrt of
    // the lost per-voice energy (~0.8x here).
    assert!(
        rms(&a) < rms(&b) * 0.9,
        "demotion should cut dense-scene energy: {} vs {}",
        rms(&a),
        rms(&b)
    );
    // Demotion never clips or produces non-finite output.
    assert_eq!((sa.clipped_samples, sa.non_finite_samples), (0, 0));

    // Control: the undemoted run has no demoted voices at all.
    let sb = undemoted.stats();
    assert_eq!((sb.real_voices, sb.demoted_voices), (8, 0));
}

/// Defaults unchanged = vanilla: the full-mix budget is also the hard cap, so
/// a twentieth equal-loudness boom is rejected under voice pressure, exactly
/// as before this change, and no voice is ever demoted.
#[test]
fn default_policy_still_hard_culls_at_sixteen() {
    let mut rt = offline(|_| {});
    for _ in 0..20 {
        rt.play("BoomSound", Placement::World([0.0, 0.0, -1.0]))
            .unwrap();
    }
    rt.render_offline(OUT_RATE as usize / 100);
    let s = rt.stats();
    assert_eq!(s.real_voices, 16);
    assert_eq!(s.demoted_voices, 0);
    assert_eq!(s.rejected, 4); // equal scores: nothing quieter to evict
    assert_eq!(s.culled, 0);
}

/// A demoted voice keeps its distance attenuation but loses its direction:
/// a hard-right loop pans centred once the demotion applies, while the same
/// loop at full mix stays hard-right.
#[test]
fn demoted_voice_pans_centred() {
    // LoopSound: spatial (5, 30); at [20, 0, 0] the attenuation is 0.4 and
    // the listener (facing -Z) has +X as right, so full mix is hard-right.
    let pan_case = |budget: usize| -> (f32, f32) {
        let mut rt = offline(|c| {
            c.engine.voices.max_real_voices = budget;
            c.engine.voices.max_mixed_voices = 8;
            c.engine.voices.demotion_gain_per_rank = 0.9;
        });
        rt.play("LoopSound", Placement::World([20.0, 0.0, 0.0]))
            .unwrap();
        let out = rt.render_offline(OUT_RATE as usize * 8 / 10); // 0.8 s
        // Skip the first blocks (the voice starts at full-mix pan and the
        // ramp settles): the tail reflects the steady demoted state.
        let tail = &out[out.len() - OUT_RATE as usize / 2 * 2..];
        rms_lr(tail)
    };
    let (full_l, full_r) = pan_case(1); // within budget: full mix
    let (dem_l, dem_r) = pan_case(0); // over budget: demoted
    assert!(
        full_l < full_r * 0.02,
        "full mix must pan right: {full_l} {full_r}"
    );
    assert!(
        (dem_l - dem_r).abs() < dem_r.max(1e-6) * 0.02,
        "demoted voice must pan centred: {dem_l} {dem_r}"
    );
    assert!(dem_r > 0.0, "demoted voice must still be audible: {dem_r}");
}

/// Re-enabled music competes for a slot exactly like any other voice: with
/// room under the hard cap it mixes at once — demoted when it ranks past the
/// soft budget — instead of going virtual and waiting out the uncull delay.
#[test]
fn reenabled_music_mixes_under_the_soft_budget() {
    let mut rt = offline(|c| {
        c.engine.voices.max_real_voices = 2;
        c.engine.voices.max_mixed_voices = 8;
    });
    // Start the music track, then disable it: the looper suspends.
    rt.play("musicData_Test", Placement::Listener).unwrap();
    rt.render_offline(OUT_RATE as usize / 10);
    rt.set_music_enabled(false).unwrap();
    // Four world loops (score 0.8 over the two-voice budget): two at full
    // mix, two demoted.
    for _ in 0..4 {
        rt.play("LoopSound", Placement::World([0.0, 0.0, -10.0]))
            .unwrap();
    }
    rt.render_offline(OUT_RATE as usize / 10);
    let before = rt.stats();
    assert_eq!((before.real_voices, before.demoted_voices), (4, 2));

    // Re-enable with four real voices live: the hard cap (8) still has room,
    // so the music voice (score 1.0, the loudest) takes a slot immediately.
    rt.set_music_enabled(true).unwrap();
    rt.render_offline(OUT_RATE as usize / 10);
    let after = rt.stats();
    assert_eq!((after.real_voices, after.virtual_voices), (5, 0));
    assert_eq!(after.suspended_voices, 0);
    // It never went virtual, so nothing was revived out of the virtual list.
    assert_eq!(after.revived, 0);
    // Music ranks first and keeps full mix; the three quietest loops demote.
    assert_eq!(after.demoted_voices, 3);
}

/// A music-bus looper ranks ahead of louder world sounds: `QuietMusicData`
/// (score 0.3 at [20, 0, 0], hard-right) stays at full mix while two louder
/// 2D loops take the demotion, and a demoted voice pans centred — so the
/// right channel dominates only when the music keeps its authored pan. The
/// 880 Hz clip keeps the music's energy out of phase-sum with the 440 Hz
/// loops. Playtest inversion this pins: gunshots and music demoted to
/// protect footsteps (2026-12-08).
#[test]
fn quiet_music_keeps_full_mix_over_louder_loops() {
    let scene = |budget: usize, expect_demoted: u32| {
        let mut rt = offline(|c| {
            c.engine.voices.max_real_voices = budget;
            c.engine.voices.max_mixed_voices = 8;
            c.engine.voices.demotion_gain_per_rank = 0.5;
        });
        rt.set_volume(VolumeControl::Master, 0.05).unwrap();
        rt.play("QuietMusicData", Placement::World([20.0, 0.0, 0.0]))
            .unwrap();
        rt.play("Loop2dSound", Placement::Listener).unwrap();
        rt.play("Loop2dSound", Placement::Listener).unwrap();
        let out = rt.render_offline(OUT_RATE as usize * 8 / 10); // 0.8 s
        let tail = &out[out.len() - OUT_RATE as usize / 2 * 2..];
        let s = rt.stats();
        assert_eq!(
            (s.real_voices, s.demoted_voices),
            (3, expect_demoted),
            "admission changed under budget {budget}"
        );
        rms_lr(tail)
    };

    // Over budget (1): the music ranks first and keeps its hard-right pan;
    // the two centred loops absorb the demotion.
    let (l, r) = scene(1, 2);
    assert!(
        r > l * 1.1,
        "music must keep full-mix pan over louder loops: L {l} R {r}"
    );
    // Control (budget 3): nobody demotes; the same scene is still right-
    // dominant, which anchors the ratio above to the music's authored pan.
    let (cl, cr) = scene(3, 0);
    assert!(cr > cl, "full-mix control must pan right: L {cl} R {cr}");
}

/// At the hard cap a louder one-shot evicts the quietest *world* voice, not
/// the quiet music track: the parked looper is the far one, and the music
/// keeps its real slot (and its handle never appears as virtualized). The
/// old ranking parked the music here — the "music stopped mid-battle"
/// report from the same playtest.
#[test]
fn loud_one_shot_parks_a_world_looper_not_music() {
    let mut rt = offline(|c| {
        c.engine.voices.max_real_voices = 3;
        c.engine.voices.max_mixed_voices = 3;
    });
    rt.set_volume(VolumeControl::Master, 0.02).unwrap();
    // Scores: music 0.3 at [20, 0, 0], far loop 0.4 at 20 units, near loop
    // 1.0 at the reference distance; the incoming boom scores 1.0.
    let music = rt
        .play("QuietMusicData", Placement::World([20.0, 0.0, 0.0]))
        .unwrap();
    let near = rt
        .play("LoopSound", Placement::World([0.0, 0.0, -5.0]))
        .unwrap();
    let far = rt
        .play("LoopSound", Placement::World([0.0, 0.0, -20.0]))
        .unwrap();
    rt.render_offline(256);
    let before = rt.stats();
    assert_eq!(before.real_voices, 3, "pool not full before the boom");

    rt.play("BoomSound", Placement::World([0.0, 0.0, -1.0]))
        .unwrap();
    rt.render_offline(256);
    let after = rt.stats();
    assert_eq!(
        (after.real_voices, after.virtual_voices),
        (3, 1),
        "the boom should displace exactly one looper: {after:?}"
    );
    assert_eq!((after.culled, after.rejected), (0, 0));

    let parked: Vec<SoundHandle> = rt
        .drain_events()
        .iter()
        .filter_map(|e| match e {
            AudioEvent::Virtualized { handle } => Some(*handle),
            _ => None,
        })
        .collect();
    assert_eq!(parked.len(), 1, "exactly one voice parked: {parked:?}");
    assert_eq!(
        parked[0], far,
        "the far world looper must be the one parked"
    );
    assert_ne!(parked[0], music, "music must not be parked");
    assert_ne!(parked[0], near, "the near loop must not be parked");
}
