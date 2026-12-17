//! End-to-end live streaming playback: a real ogg track fed to the pump in
//! chunks while the engine mixes it like race music — looping across the end
//! of the feed, replaying through a crossfade, and restarting from a full
//! ring. The playtest of 2026-12-12 found a track that played briefly and
//! then died; these walk the whole sequence a session puts a stream through.

mod common;

use bri_audio::live::{BytePipe, MAX_STREAM_BYTES, Pump, RingStatus};
use bri_audio::*;
use common::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Two seconds of stereo tone: small enough to feed chunk by chunk, long
/// enough to cross its end and loop while a session renders.
const TRACK: &[u8] = include_bytes!("fixtures/live_tone.ogg");

fn offline() -> AudioRuntime {
    let mut c = RuntimeConfig::default();
    c.engine.sample_rate = OUT_RATE;
    AudioRuntime::new(bank(), c, OutputKind::Offline).unwrap()
}

/// Append `TRACK` to `pipe` a little at a time, like a host serving chunks
/// over a link, and finish when every byte has landed.
fn feed_in_chunks(pipe: BytePipe) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for chunk in TRACK.chunks(4096) {
            std::thread::sleep(Duration::from_millis(2));
            pipe.append(chunk).expect("the pipe takes the chunk");
        }
        pipe.finish();
    })
}

/// Wait for the pump's header outcome; the track must open.
fn wait_ready(pump: &Pump) -> (u32, u16) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(ready) = pump.ready_take() {
            return ready.expect("the header probes from the arriving bytes");
        }
        assert!(Instant::now() < deadline, "the pump never reported ready");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Render `seconds` of audio in 50 ms blocks with wall-clock gaps between,
/// the way a session renders while the pump decodes; returns each block's RMS.
fn render_blocks(rt: &mut AudioRuntime, seconds: f32) -> Vec<f32> {
    let mut levels = Vec::new();
    for _ in 0..(seconds * 20.0) as usize {
        let block = rt.render_offline(OUT_RATE as usize / 20);
        levels.push(rms(&block));
        std::thread::sleep(Duration::from_millis(5));
    }
    levels
}

fn start_track(rt: &mut AudioRuntime, pump: Arc<Pump>) -> SoundHandle {
    let asset = Arc::new(SoundAsset::live("race_track", pump).as_music(true));
    rt.play_asset(asset, Placement::Listener, 1.0)
        .expect("the live track starts")
}

fn assert_ring_alive(pump: &Pump) {
    match pump.state() {
        RingStatus::Failed(error) => panic!("the feed failed: {error}"),
        RingStatus::Stopped => panic!("the pump stopped under a live track"),
        RingStatus::Running | RingStatus::Finished => {}
    }
}

/// Whether an event ended a voice (as opposed to merely moving it).
fn ends_voice(event: &AudioEvent) -> Option<SoundHandle> {
    match event {
        AudioEvent::Finished { handle }
        | AudioEvent::Culled { handle, .. }
        | AudioEvent::Stopped { handle } => Some(*handle),
        _ => None,
    }
}

/// The session's first ask: the track plays from arriving bytes, loops across
/// the end of the feed, and never ends or gets culled while it plays.
#[test]
fn a_streamed_track_plays_loops_across_its_end_and_never_dies() {
    let pipe = BytePipe::new(MAX_STREAM_BYTES);
    let pump = Pump::start(pipe.clone(), "ogg");
    pump.set_looping(true);
    let feeder = feed_in_chunks(pipe);
    let (rate, channels) = wait_ready(&pump);
    assert_eq!((rate, channels), (48_000, 2));

    let mut rt = offline();
    let handle = start_track(&mut rt, pump.clone());

    // Render well past the track's two seconds — several loops' worth — while
    // the ring stays alive and the voice keeps mixing. The track is longer
    // than the ring buffers, so this is also the regression: without the
    // pump being woken as the mixer drains a full ring, the music stops once
    // the buffered tail runs out and never returns.
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut recent: Vec<bool> = Vec::new();
    let mut heard = false;
    while Instant::now() < deadline {
        let block = rt.render_offline(OUT_RATE as usize / 20);
        let loud = rms(&block) > 0.01;
        heard |= loud;
        recent.push(loud);
        if recent.len() > 20 {
            recent.remove(0);
        }
        assert_ring_alive(&pump);
        assert_ne!(
            pump.state(),
            RingStatus::Finished,
            "a looping track ended instead of restarting"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    feeder.join().unwrap();
    assert!(heard, "the track never played");
    assert_ring_alive(&pump);
    let late = recent.iter().filter(|loud| **loud).count();
    assert!(
        late >= recent.len() / 2,
        "the music went silent near the end ({late}/{})",
        recent.len()
    );
    for event in rt.drain_events() {
        if let Some(ended) = ends_voice(&event) {
            assert_ne!(
                ended, handle,
                "the voice ended while the track loops: {event:?}"
            );
        }
    }
    assert_eq!(rt.stats().real_voices, 1, "the voice died");
    pump.stop();
}

/// The round transition: the old voice fades out while the rule re-asks for
/// the same track, the pump rewinds, and the new voice carries on. The music
/// must not die in the crossfade.
#[test]
fn a_crossfade_replays_the_streamed_track_without_killing_it() {
    let pipe = BytePipe::new(MAX_STREAM_BYTES);
    let pump = Pump::start(pipe.clone(), "ogg");
    pump.set_looping(true);
    let feeder = feed_in_chunks(pipe);
    let _ = wait_ready(&pump);

    let mut rt = offline();
    let old = start_track(&mut rt, pump.clone());
    render_blocks(&mut rt, 0.5);

    // The rule re-asks: stop the old voice over a fade, rewind, start fresh —
    // in the order `ClientAudio::play_music` does them.
    rt.stop_with_fade(old, 0.25).expect("the old voice stops");
    assert!(pump.rewind(), "the pump acknowledged the replay");
    let fresh = start_track(&mut rt, pump.clone());
    assert_ne!(fresh, old);

    let levels = render_blocks(&mut rt, 1.5);
    feeder.join().unwrap();
    assert_ring_alive(&pump);
    let tail: usize = levels.iter().rev().take(10).filter(|l| **l > 0.01).count();
    assert!(
        tail >= 5,
        "the music went silent after the crossfade: {levels:?}"
    );
    let mut ended_old = false;
    let mut ended_fresh = false;
    for event in rt.drain_events() {
        match ends_voice(&event) {
            Some(h) if h == old => ended_old = true,
            Some(h) if h == fresh => ended_fresh = true,
            _ => {}
        }
    }
    assert!(ended_old, "the faded voice should end");
    assert!(!ended_fresh, "the replayed voice died: {ended_fresh:?}");
    pump.stop();
}

/// A replay can land while the ring is full and no voice drains it (the
/// previous fade finished, the new track has not started): the rewind must
/// still be acknowledged, and playback must resume from the top.
#[test]
fn a_rewind_answers_when_the_ring_is_full_and_nobody_drains() {
    let pipe = BytePipe::new(MAX_STREAM_BYTES);
    let pump = Pump::start(pipe.clone(), "ogg");
    pump.set_looping(true);
    let feeder = feed_in_chunks(pipe);
    let _ = wait_ready(&pump);

    let mut rt = offline();
    let handle = start_track(&mut rt, pump.clone());
    render_blocks(&mut rt, 0.3);
    // Stop rendering: with no voice draining, the ring fills to its bound and
    // the pump waits under it — the state a finished fade leaves behind.
    std::thread::sleep(Duration::from_millis(300));
    assert!(pump.rewind(), "the rewind must answer a full ring");

    let levels = render_blocks(&mut rt, 1.0);
    feeder.join().unwrap();
    assert_ring_alive(&pump);
    let tail: usize = levels.iter().rev().take(10).filter(|l| **l > 0.01).count();
    assert!(
        tail >= 5,
        "the music did not resume after the rewind: {levels:?}"
    );
    for event in rt.drain_events() {
        if let Some(ended) = ends_voice(&event) {
            assert_ne!(ended, handle, "the voice died across the rewind: {event:?}");
        }
    }
    assert_eq!(rt.stats().real_voices, 1);
    pump.stop();
}
