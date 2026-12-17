//! Dense-scene stress simulation for the soft voice budget.
//!
//! A scripted "big fight" — music, vehicle loops, sustained weapon fire and a
//! walking listener — driven through the offline mixer with the budget the
//! client ships (16 full-mix / 48 hard cap / -3 dB per rank, see
//! `crates/client/src/audio.rs`). Every block the engine's guarantees are
//! checked: the hard cap is never exceeded, demotion tracks the budget, the
//! output stays finite and in range, the command/event rings never drop under
//! load, the same script always mixes the same samples, and the scene
//! recovers to silence and then back to sound.
//!
//! Companion to `tests/demotion.rs` (unit-level behaviour of the cap) and
//! docs/progress/2026-12-07-audio-budget-integration.md.
mod common;
use bri_audio::*;
use common::*;

/// The budget the client ships. Kept explicit so a client retune that drops
/// these numbers is visible here too.
const SHIP_BUDGET: usize = 16;
const SHIP_CAP: usize = 48;

fn offline(cfg: impl FnOnce(&mut RuntimeConfig)) -> AudioRuntime {
    let mut c = RuntimeConfig::default();
    c.engine.sample_rate = OUT_RATE;
    c.engine.gain_curve = GainCurve::Linear;
    cfg(&mut c);
    AudioRuntime::new(bank(), c, OutputKind::Offline).unwrap()
}

fn ship(c: &mut RuntimeConfig) {
    c.engine.voices.max_real_voices = SHIP_BUDGET;
    c.engine.voices.max_mixed_voices = SHIP_CAP;
    c.engine.voices.demotion_gain_per_rank = 0.708;
}

/// What the fight script observed while it ran.
#[derive(Default, Debug)]
struct Probe {
    max_real: u32,
    max_demoted: u32,
    /// Blocks where more than the budget was real but nothing was demoted.
    /// Done (retiring) voices count as real but keep demotion 1.0, so a
    /// brief mismatch is legal only while one-shots retire; the fight fires
    /// continuously, so this staying 0 is the point.
    over_budget_undemoted: u32,
}

/// The per-block contract every phase of the simulation must satisfy.
fn check(s: &AudioStats, probe: &mut Probe, phase: &str) {
    assert!(
        s.real_voices <= SHIP_CAP as u32,
        "{phase}: {} real voices exceeds the {SHIP_CAP} hard cap",
        s.real_voices
    );
    assert!(
        s.demoted_voices <= s.real_voices,
        "{phase}: {} demoted > {} real",
        s.demoted_voices,
        s.real_voices
    );
    assert!(
        s.virtual_voices <= 128,
        "{phase}: virtual list grew past its 128 cap: {}",
        s.virtual_voices
    );
    assert_eq!(
        s.non_finite_samples, 0,
        "{phase}: mixer produced non-finite samples"
    );
    assert_eq!(
        s.clipped_samples, 0,
        "{phase}: mix clipped (master kept low)"
    );
    assert_eq!(
        s.commands_dropped, 0,
        "{phase}: command ring dropped under load"
    );
    assert_eq!(
        s.events_dropped, 0,
        "{phase}: event ring dropped under load"
    );
    probe.max_real = probe.max_real.max(s.real_voices);
    probe.max_demoted = probe.max_demoted.max(s.demoted_voices);
    if s.real_voices > SHIP_BUDGET as u32 && s.demoted_voices == 0 {
        probe.over_budget_undemoted += 1;
    }
}

/// The scripted fight, shared by the behaviour and determinism tests. Runs
/// about 1.3 s of simulated audio; returns the rendered PCM and what it saw.
fn scripted_fight(rt: &mut AudioRuntime) -> (Vec<f32>, Probe) {
    // Low master keeps the sum of dozens of voices clear of the ±1 clamp so
    // `clipped_samples == 0` is a meaningful contract, not a lucky number.
    rt.set_volume(VolumeControl::Master, 0.02).unwrap();
    let mut out = Vec::new();
    let mut probe = Probe::default();

    // Ambience: the music track (enabled by default) plus two listener loops.
    rt.play("musicData_Test", Placement::Listener).unwrap();
    rt.play("Loop2dSound", Placement::Listener).unwrap();
    rt.play("Loop2dSound", Placement::Listener).unwrap();
    out.extend(rt.render_offline(OUT_RATE as usize / 5)); // 0.2 s
    check(&rt.stats(), &mut probe, "ambience");

    // The fight: a world boom every 5.3 ms block (250 ms clip => ~47 alive,
    // past the budget and churning the cap), two more vehicle loops every
    // third of a second, and the listener walking a circle around the scene.
    let mut t = 0.0f32;
    for tick in 0..160 {
        let a = t * 2.4;
        let d = 2.0 + (tick as f32 % 7.0) * 4.0; // 2..26 units out
        rt.play(
            "BoomSound",
            Placement::World([d * a.sin(), 0.0, d * a.cos()]),
        )
        .unwrap();
        if tick % 30 == 0 {
            for k in 0..2 {
                let ang = (tick as f32 / 30.0 + k as f32) * 1.7;
                rt.play(
                    "LoopSound",
                    Placement::World([6.0 * ang.sin(), 0.0, 6.0 * ang.cos()]),
                )
                .unwrap();
            }
        }
        t += 0.0053;
        let (s, c) = (t.sin(), t.cos());
        rt.set_listener(Listener {
            position: [8.0 * s, 0.0, 8.0 * c],
            forward: [-s, 0.0, -c],
            up: [0.0, 1.0, 0.0],
        })
        .unwrap();
        out.extend(rt.render_offline(256)); // one engine block
        check(&rt.stats(), &mut probe, "fight");
    }
    (out, probe)
}

/// The whole simulation: a dense fight under the shipped budget must stay
/// inside every guarantee, actually exercise demotion, mix identically on a
/// replay, and recover to silence and back to sound.
#[test]
fn dense_fight_under_ship_budget() {
    let mut rt = offline(ship);
    let (pcm, probe) = scripted_fight(&mut rt);
    assert!(pcm.len() >= OUT_RATE as usize, "scene rendered too little");

    // The scene really passed the soft budget and demotion really engaged:
    // booms retire continuously, but never so many at once that every
    // over-budget block went un-demoted.
    assert!(
        probe.max_real > SHIP_BUDGET as u32,
        "fight never passed the {SHIP_BUDGET}-voice budget: {}",
        probe.max_real
    );
    assert!(
        probe.max_demoted > 0,
        "fight stayed over budget without ever demoting"
    );
    assert!(
        probe.over_budget_undemoted <= 2,
        "over-budget blocks mixed undemoted: {}",
        probe.over_budget_undemoted
    );

    // A quiet steady scene (loops + music only, nothing retiring) must match
    // the budget arithmetic exactly: 21 real voices => 5 demoted at 16/48.
    rt.stop_all().unwrap();
    rt.render_offline(OUT_RATE as usize); // let everything retire
    let calm = rt.stats();
    assert_eq!(
        (calm.real_voices, calm.virtual_voices, calm.suspended_voices),
        (0, 0, 0),
        "stop_all did not clear the scene: {calm:?}"
    );
    rt.play("musicData_Test", Placement::Listener).unwrap();
    for i in 0..20 {
        let ang = i as f32 * std::f32::consts::TAU / 20.0;
        rt.play(
            "LoopSound",
            Placement::World([5.0 * ang.cos(), 0.0, 5.0 * ang.sin()]),
        )
        .unwrap();
    }
    rt.render_offline(OUT_RATE as usize / 10);
    let s = rt.stats();
    assert_eq!(
        (s.real_voices, s.demoted_voices, s.suspended_voices),
        (21, 5, 0),
        "steady scene at the shipped budget: {s:?}"
    );

    // The scene recovers: a fresh boom after the silence is audible again.
    rt.stop_all().unwrap();
    rt.render_offline(OUT_RATE as usize);
    rt.play("BoomSound", Placement::World([0.0, 0.0, -1.0]))
        .unwrap();
    let a = rt.render_offline(OUT_RATE as usize / 10);
    assert!(rms(&a) > 0.0, "scene did not recover to sound");
}

/// The same script on a second runtime must mix the same samples and count
/// the same events: the mixer is deterministic, so demotion ranking and
/// eviction cannot depend on hash order or wall-clock timing.
#[test]
fn identical_scripts_mix_identically() {
    let mut a = offline(ship);
    let mut b = offline(ship);
    let (pa, _) = scripted_fight(&mut a);
    let (pb, _) = scripted_fight(&mut b);
    assert_eq!(pa.len(), pb.len());
    let max_delta = pa
        .iter()
        .zip(&pb)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    assert_eq!(max_delta, 0.0, "same script mixed differently");
    let (sa, sb) = (a.stats(), b.stats());
    assert_eq!(
        (
            sa.started,
            sa.finished,
            sa.culled,
            sa.rejected,
            sa.virtualized,
            sa.revived
        ),
        (
            sb.started,
            sb.finished,
            sb.culled,
            sb.rejected,
            sb.virtualized,
            sb.revived
        ),
        "same script counted differently"
    );
}

/// Demand far past the hard cap (60 identical-score loopers): loopers
/// virtualize instead of being rejected, the real list never exceeds the
/// cap, and freeing voices revives the virtual ones back to full strength.
#[test]
fn overflow_past_hard_cap_is_bounded_and_recovers() {
    let mut rt = offline(ship);
    rt.set_volume(VolumeControl::Master, 0.02).unwrap();
    let mut handles = Vec::new();
    for i in 0..60 {
        // All audible (5..9 units, LoopSound range 5..30) and all looping.
        let d = 5.0 + (i % 5) as f32;
        let ang = i as f32 * 0.7;
        handles.push(
            rt.play(
                "LoopSound",
                Placement::World([d * ang.cos(), 0.0, d * ang.sin()]),
            )
            .unwrap(),
        );
        rt.render_offline(256);
        let s = rt.stats();
        assert!(
            s.real_voices <= SHIP_CAP as u32,
            "cap exceeded while admitting looper {}: {}",
            i,
            s.real_voices
        );
    }
    rt.render_offline(OUT_RATE as usize / 10);
    let s = rt.stats();
    assert_eq!(
        s.started, 60,
        "loopers were rejected instead of virtualized"
    );
    assert_eq!((s.rejected, s.culled), (0, 0));
    assert_eq!(
        (s.real_voices, s.virtual_voices),
        (SHIP_CAP as u32, 12),
        "60 loopers at a 48 cap: {s:?}"
    );
    assert!(s.demoted_voices > 0, "48 real voices must demote 32");

    // Stop a fifth of them: past the uncull delay the virtual list refills
    // the freed slots, so every surviving looper mixes again.
    for h in handles.iter().take(20) {
        rt.stop(*h).unwrap();
    }
    rt.render_offline(OUT_RATE as usize); // > the 500 ms uncull delay
    let s = rt.stats();
    assert_eq!(
        (s.real_voices, s.virtual_voices),
        (40, 0),
        "stopping 20 loopers should revive the rest: {s:?}"
    );
}

/// Re-enabling music under shipped-budget pressure takes a real slot right
/// away (Music-bus priority ranks it first, ahead of the tied loops) instead
/// of going virtual — the same contract `demotion.rs` pins at small numbers,
/// at 16/48.
#[test]
fn music_resumes_under_ship_budget_pressure() {
    let mut rt = offline(ship);
    rt.set_volume(VolumeControl::Master, 0.02).unwrap();
    rt.play("musicData_Test", Placement::Listener).unwrap();
    rt.render_offline(OUT_RATE as usize / 10);
    rt.set_music_enabled(false).unwrap();
    // Twenty loops at the reference distance: score 1.0, like the music.
    for i in 0..20 {
        let ang = i as f32 * std::f32::consts::TAU / 20.0;
        rt.play(
            "LoopSound",
            Placement::World([5.0 * ang.cos(), 0.0, 5.0 * ang.sin()]),
        )
        .unwrap();
    }
    rt.render_offline(OUT_RATE as usize / 10);
    let before = rt.stats();
    assert_eq!(
        (
            before.real_voices,
            before.suspended_voices,
            before.demoted_voices
        ),
        (20, 1, 4),
        "music off under load: {before:?}"
    );
    rt.set_music_enabled(true).unwrap();
    rt.render_offline(256); // one block: the command applies and re-ranks
    let after = rt.stats();
    assert_eq!(
        (
            after.real_voices,
            after.virtual_voices,
            after.suspended_voices,
            after.revived
        ),
        (21, 0, 0, 0),
        "re-enabled music did not take a real slot: {after:?}"
    );
    // Music-bus priority puts it ahead of the tied loops, so it keeps full
    // mix and the five quietest loops demote.
    assert_eq!(after.demoted_voices, 5);
}

/// Hostile voice policies must not break the mixer: a zero budget demotes
/// everything but stays audible, an inverted budget/cap pair sanitizes up to
/// the budget, an over-one factor behaves like no demotion, a negative
/// factor silences past the budget without going virtual, and a NaN factor
/// falls back to the no-demotion default. None may panic, clip or emit
/// non-finite samples.
#[test]
fn hostile_voice_policies_stay_sane() {
    // Eight voices (music + six loops + one boom), all admitted under every
    // policy here; the expected demotion counts follow the sanitization in
    // `Engine::new` (cap raised to the budget, factor clamped to 0..=1 with
    // NaN falling back to 1.0).
    let cases: Vec<(&str, RuntimeConfig, u32, bool)> = vec![
        // Every voice ranks past a zero budget: all demoted, still audible.
        ("zero budget", mk(0, 8, 0.708), 8, true),
        // Cap 16 < budget 64 sanitizes up to 64: nothing exceeds the budget.
        ("inverted budget/cap", mk(64, 16, 0.708), 0, false),
        // Factor above one clamps to 1.0: demotion is a no-op.
        ("factor above one", mk(2, 8, 2.0), 0, false),
        // Negative factor clamps to 0.0: six voices past the budget mix at
        // silence (slots still consumed, ranked, counted as demoted).
        ("negative factor", mk(2, 8, -1.0), 6, false),
        // NaN falls back to the no-demotion default.
        ("nan factor", mk(2, 8, f32::NAN), 0, false),
    ];
    for (name, cfg, expect_demoted, expect_audible) in cases {
        let mut rt = AudioRuntime::new(bank(), cfg, OutputKind::Offline).unwrap();
        rt.set_volume(VolumeControl::Master, 0.02).unwrap();
        rt.play("musicData_Test", Placement::Listener).unwrap();
        for i in 0..6 {
            let ang = i as f32 * 1.1;
            rt.play(
                "LoopSound",
                Placement::World([5.0 * ang.cos(), 0.0, 5.0 * ang.sin()]),
            )
            .unwrap();
        }
        rt.play("BoomSound", Placement::World([0.0, 0.0, -1.0]))
            .unwrap();
        // 0.1 s: the 0.25 s boom must still be alive at the stats snapshot
        // (finished voices are reclaimed before the counts publish).
        let out = rt.render_offline(OUT_RATE as usize / 10);
        let s = rt.stats();
        assert!(
            out.iter().all(|x| x.is_finite()),
            "{name}: non-finite output"
        );
        assert_eq!(s.non_finite_samples, 0, "{name}");
        assert_eq!(s.clipped_samples, 0, "{name}: mix clipped");
        assert_eq!(s.suspended_voices, 0, "{name}: music never resumed");
        assert_eq!(s.real_voices, 8, "{name}: admission changed");
        assert_eq!(s.virtual_voices, 0, "{name}: voices virtualized");
        assert_eq!(
            s.demoted_voices, expect_demoted,
            "{name}: unexpected demotion count"
        );
        if expect_audible {
            assert!(rms(&out) > 0.0, "{name}: fully demoted scene is silent");
        }
    }

    fn mk(budget: usize, cap: usize, factor: f32) -> RuntimeConfig {
        let mut c = RuntimeConfig::default();
        c.engine.sample_rate = OUT_RATE;
        c.engine.gain_curve = GainCurve::Linear;
        c.engine.voices.max_real_voices = budget;
        c.engine.voices.max_mixed_voices = cap;
        c.engine.voices.demotion_gain_per_rank = factor;
        c
    }
}

/// Measurement, not a contract: at the *default* master volume a 45-voice
/// dense scene can drive the raw mix past the ±1.0 output clamp (the mixer
/// hard-clamps and counts; there is no soft limiter, and `AudioStats::peak`
/// reports the pre-clamp level by design). The synthetic bank is one 440 Hz
/// tone, so its voices sum coherently — a worst case, not representative of
/// varied game content. This probe reports how often clamping happens so the
/// playtest tuning (master, cap or a soft limiter) is a decision backed by
/// numbers rather than ears alone.
#[test]
fn dense_scene_clipping_at_default_master_is_measured() {
    let mut rt = offline(ship);
    rt.play("musicData_Test", Placement::Listener).unwrap();
    for i in 0..44 {
        let ang = i as f32 * 0.9;
        let d = 5.0 + (i % 6) as f32;
        rt.play(
            "LoopSound",
            Placement::World([d * ang.cos(), 0.0, d * ang.sin()]),
        )
        .unwrap();
    }
    let out = rt.render_offline(OUT_RATE as usize / 2);
    let s = rt.stats();
    assert_eq!(s.non_finite_samples, 0);
    // Whatever the raw mix reaches, the samples handed back are clamped.
    assert!(
        out.iter().all(|x| x.abs() <= 1.0),
        "output escaped the clamp"
    );
    assert_eq!(
        (s.real_voices, s.demoted_voices),
        (45, 45 - SHIP_BUDGET as u32),
        "measurement scene miscounted: {s:?}"
    );
    eprintln!(
        "dense scene at default master: {} real ({} demoted), pre-clamp peak {:.2}, clamped {} of {} samples",
        s.real_voices,
        s.demoted_voices,
        s.peak,
        s.clipped_samples,
        s.frames_rendered * 2
    );
}
