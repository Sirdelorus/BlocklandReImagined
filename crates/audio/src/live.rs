//! Continuous playback of music the host streams while it plays.
//!
//! A `stream_only` track never sits in a client's cache: the join listing
//! skips it, and when a rule asks for one the host serves it in chunks. A
//! [`BytePipe`] carries those chunks from the network feeder to a decoder
//! thread (the [`Pump`]), which blocks for bytes as they arrive and pushes
//! decoded PCM into a bounded [`PumpRing`]. The mixer drains the ring; when
//! the ring runs dry mid-track the voice stalls — buffering, like a voice
//! chat catching up — instead of ending, and resumes in place when bytes
//! land. Looping restarts the decoder over the bytes already received, so a
//! track is fetched once per session however often it plays.
//!
//! The bytes still cross the network, spread across playback time instead
//! of arriving up front: playback starts as soon as the header is probed,
//! and a slow link shows as a brief stall the music buffers through.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::bank::MAX_MUSIC_SECONDS;

/// The error a pipe read returns while an external rewind is pending: the
/// pump turns it into a decoder reopen from byte zero.
pub(crate) const RESET_MARKER: &str = "bri live stream: decoder reset";

/// How much decoded PCM one pump buffers ahead of the mixer (interleaved
/// samples): a few seconds of music, enough to ride out a network stutter.
const RING_SAMPLES: usize = 48_000 * 4;

/// How much of a streamed file a pipe holds: one track's worth of bytes,
/// the same budget a decoded clip gets, so a misbehaving host cannot grow
/// the feed without bound.
pub const MAX_STREAM_BYTES: usize = 8 * 1024 * 1024;

/// How long [`Pump::rewind`] waits for the pump thread to acknowledge.
const REWIND_ACK: Duration = Duration::from_millis(250);

fn unpoison<'a, T>(
    guard: Result<MutexGuard<'a, T>, PoisonError<MutexGuard<'a, T>>>,
) -> MutexGuard<'a, T> {
    guard.unwrap_or_else(PoisonError::into_inner)
}

/// The decoder interface the pump drives. [`crate::decode::LiveDecoder`]
/// implements it for real tracks; tests substitute one of their own.
pub(crate) trait DecoderOps: Send {
    /// Append the next decoded packet's interleaved frames to `out`.
    /// `Ok(false)` at end of stream.
    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String>;
    /// The format every packet carries, learned from the first one.
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
}

type DecoderFactory = Box<dyn Fn(&BytePipe, &str) -> Result<Box<dyn DecoderOps>, String> + Send>;

/// A stream header's outcome once: the format's `(sample rate, channels)`
/// when the probe succeeded, or the reason it failed. The pump holds it
/// until the game takes it with [`Pump::ready_take`].
type HeaderProbe = Result<(u32, u16), String>;

fn live_decoder(pipe: &BytePipe, extension: &str) -> Result<Box<dyn DecoderOps>, String> {
    Ok(Box::new(crate::decode::LiveDecoder::open(pipe, extension)?))
}

/// A byte pipe from the network feeder to the decoder thread. Bytes are
/// kept (a loop restart reads them again), the reader blocks until a full
/// buffer arrives or the stream ends, and the whole pipe is capped so a
/// misbehaving host cannot grow it without bound.
#[derive(Clone)]
pub struct BytePipe {
    inner: Arc<PipeInner>,
}

struct PipeInner {
    state: Mutex<PipeState>,
    cv: Condvar,
}

struct PipeState {
    bytes: Vec<u8>,
    pos: usize,
    max_bytes: usize,
    finished: bool,
    error: Option<String>,
    aborted: bool,
    rewind: bool,
}

impl BytePipe {
    /// A pipe holding at most `max_bytes` of a track.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: Arc::new(PipeInner {
                state: Mutex::new(PipeState {
                    bytes: Vec::new(),
                    pos: 0,
                    max_bytes,
                    finished: false,
                    error: None,
                    aborted: false,
                    rewind: false,
                }),
                cv: Condvar::new(),
            }),
        }
    }

    /// Writer side: take a chunk the host sent.
    pub fn append(&self, chunk: &[u8]) -> Result<(), String> {
        let mut st = unpoison(self.inner.state.lock());
        if st.aborted {
            return Err("the stream was abandoned".into());
        }
        if let Some(error) = &st.error {
            return Err(error.clone());
        }
        if st.finished {
            return Err("the stream already ended".into());
        }
        if st.bytes.len() + chunk.len() > st.max_bytes {
            let error = format!(
                "more than the {} bytes a streamed track may have",
                st.max_bytes
            );
            st.error = Some(error.clone());
            self.inner.cv.notify_all();
            return Err(error);
        }
        st.bytes.extend_from_slice(chunk);
        self.inner.cv.notify_all();
        Ok(())
    }

    /// Writer side: every byte arrived; readers see end of stream.
    pub fn finish(&self) {
        let mut st = unpoison(self.inner.state.lock());
        if st.error.is_none() && !st.aborted {
            st.finished = true;
        }
        self.inner.cv.notify_all();
    }

    /// Writer side: the feed failed; readers see the error and stop.
    pub fn fail(&self, error: impl Into<String>) {
        let mut st = unpoison(self.inner.state.lock());
        if st.error.is_none() && !st.aborted {
            st.error = Some(error.into());
        }
        self.inner.cv.notify_all();
    }

    /// End the pipe without an error story (the session is over). The pump
    /// stops on its own flag; this only unblocks a read in progress.
    pub fn abort(&self) {
        let mut st = unpoison(self.inner.state.lock());
        st.aborted = true;
        self.inner.cv.notify_all();
    }

    /// Reader side: block until `out` is full, the stream ends, or
    /// something goes wrong. A pending rewind answers with the reset error
    /// and consumes nothing; [`BytePipe::apply_rewind`] then takes the
    /// reader to byte zero.
    pub fn read(&self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut st = unpoison(self.inner.state.lock());
        loop {
            if st.rewind {
                return Err(io::Error::other(RESET_MARKER));
            }
            if st.aborted {
                return Err(io::Error::other("the stream was abandoned"));
            }
            if let Some(error) = &st.error {
                return Err(io::Error::other(error.clone()));
            }
            let available = st.bytes.len() - st.pos;
            if available >= out.len() {
                out.copy_from_slice(&st.bytes[st.pos..st.pos + out.len()]);
                st.pos += out.len();
                return Ok(out.len());
            }
            if st.finished {
                // End of stream, possibly with a short tail left over.
                out[..available].copy_from_slice(&st.bytes[st.pos..]);
                st.pos += available;
                return Ok(available);
            }
            st = unpoison(self.inner.cv.wait(st));
        }
    }

    /// Whether an external rewind is pending.
    pub fn rewind_requested(&self) -> bool {
        unpoison(self.inner.state.lock()).rewind
    }

    /// Ask the decoder to reopen from byte zero (an external rewind).
    pub fn request_rewind(&self) {
        let mut st = unpoison(self.inner.state.lock());
        st.rewind = true;
        self.inner.cv.notify_all();
    }

    /// Take the reader to byte zero and clear the request; the pump calls
    /// this right before it reopens the decoder.
    pub fn apply_rewind(&self) {
        let mut st = unpoison(self.inner.state.lock());
        st.rewind = false;
        st.pos = 0;
        self.inner.cv.notify_all();
    }

    /// Bytes received so far.
    pub fn received(&self) -> usize {
        unpoison(self.inner.state.lock()).bytes.len()
    }

    /// The most bytes this pipe will hold.
    pub fn cap(&self) -> usize {
        unpoison(self.inner.state.lock()).max_bytes
    }

    /// Wake every reader (used when the pump stops).
    pub fn wake(&self) {
        self.inner.cv.notify_all();
    }

    /// Block until something notifies the pipe (an append, finish, fail,
    /// abort, a rewind request, or [`BytePipe::wake`]); the caller
    /// re-checks its own conditions afterwards.
    pub fn wait_wake(&self) {
        let st = unpoison(self.inner.state.lock());
        let _guard = unpoison(self.inner.cv.wait(st));
    }
}

impl std::fmt::Debug for BytePipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BytePipe")
            .field("received", &self.received())
            .finish()
    }
}

/// The byte source symphonia reads a streamed track through; wrapped in an
/// unseekable [`symphonia::core::io::ReadOnlySource`] by the decoder.
pub(crate) struct PipeSource {
    pub(crate) pipe: BytePipe,
}

impl Read for PipeSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.pipe.read(buf)
    }
}

/// What a blocking ring push ended on.
enum PushOutcome {
    Pushed,
    Reset,
    Stopped,
}

/// The ring the pump fills and the mixer drains: decoded PCM waiting to be
/// heard, bounded so the pump slows to the network instead of growing.
#[derive(Clone)]
pub struct PumpRing {
    inner: Arc<RingInner>,
}

/// Where a ring's track left off, as the mixer sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum RingStatus {
    Running,
    Finished,
    Failed(String),
    Stopped,
}

struct RingInner {
    state: Mutex<RingState>,
    cv: Condvar,
}

struct RingState {
    frames: VecDeque<f32>,
    status: RingStatus,
    seq: u64,
    cap: usize,
}

impl PumpRing {
    fn new(cap: usize) -> Self {
        Self {
            inner: Arc::new(RingInner {
                state: Mutex::new(RingState {
                    frames: VecDeque::with_capacity(cap),
                    status: RingStatus::Running,
                    seq: 0,
                    cap,
                }),
                cv: Condvar::new(),
            }),
        }
    }

    /// Producer side (the pump thread): block until every sample fits. A
    /// rewind request, a stop, or a terminal status ends the call early;
    /// the pump's loop then re-checks and acts.
    fn push_blocking(&self, samples: &[f32], pipe: &BytePipe, stop: &AtomicBool) -> PushOutcome {
        let mut st = unpoison(self.inner.state.lock());
        loop {
            if stop.load(Ordering::Acquire) {
                return PushOutcome::Stopped;
            }
            if pipe.rewind_requested() {
                return PushOutcome::Reset;
            }
            if st.status != RingStatus::Running {
                return PushOutcome::Stopped;
            }
            if st.frames.len() + samples.len() <= st.cap {
                st.frames.extend(samples);
                return PushOutcome::Pushed;
            }
            st = unpoison(self.inner.cv.wait(st));
        }
    }

    /// Consumer side (the mixer thread, never blocks): move buffered frames
    /// into `out` (which starts empty, with room for a block); returns how
    /// many samples arrived.
    pub(crate) fn pop(&self, out: &mut Vec<f32>) -> usize {
        let mut st = unpoison(self.inner.state.lock());
        let room = out.capacity() - out.len();
        let n = st.frames.len().min(room);
        for _ in 0..n {
            if let Some(sample) = st.frames.pop_front() {
                out.push(sample);
            }
        }
        if n > 0 {
            // Waking the pump is what keeps a looping track alive: it waits
            // here whenever the ring is full, and only this drain makes room
            // for its next chunk. Without the notify a track longer than the
            // ring buffers fills it once, strands the pump in the wait, and
            // goes silent when the buffered tail runs out.
            self.inner.cv.notify_all();
        }
        n
    }

    pub(crate) fn running(&self) -> bool {
        matches!(
            unpoison(self.inner.state.lock()).status,
            RingStatus::Running
        )
    }

    /// The rewind generation: bumped by every external rewind the pump
    /// handled, so voices can tell a reset from their own track.
    pub(crate) fn seq(&self) -> u64 {
        unpoison(self.inner.state.lock()).seq
    }

    fn status(&self) -> RingStatus {
        unpoison(self.inner.state.lock()).status.clone()
    }

    fn finish(&self) {
        let mut st = unpoison(self.inner.state.lock());
        st.status = RingStatus::Finished;
        self.inner.cv.notify_all();
    }

    fn fail(&self, error: String) {
        let mut st = unpoison(self.inner.state.lock());
        st.status = RingStatus::Failed(error);
        self.inner.cv.notify_all();
    }

    fn stop(&self) {
        let mut st = unpoison(self.inner.state.lock());
        st.status = RingStatus::Stopped;
        self.inner.cv.notify_all();
    }

    /// Clear the buffer for a restart. An external rewind also bumps `seq`
    /// so voices notice; a loop restart does not (voices simply continue).
    fn reset(&self, bump_seq: bool) {
        let mut st = unpoison(self.inner.state.lock());
        st.frames.clear();
        st.status = RingStatus::Running;
        if bump_seq {
            st.seq += 1;
        }
        self.inner.cv.notify_all();
    }

    fn wake(&self) {
        self.inner.cv.notify_all();
    }
}

impl std::fmt::Debug for PumpRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PumpRing")
            .field("status", &self.status())
            .finish()
    }
}

/// A music clip the host streams while it plays: the pump is shared by
/// every voice that plays the track, and the bytes behind it live in the
/// pipe, so a track is fetched once per session.
pub struct LiveClip {
    pub pump: Arc<Pump>,
}

impl std::fmt::Debug for LiveClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveClip")
            .field("pump", &self.pump)
            .finish()
    }
}

/// One streamed track's decoder thread: opens the container as bytes
/// arrive, reports the format once the header is probed, and keeps the ring
/// fed while the track plays. The pump outlives a single play — a track
/// loops over the bytes it already has, and a replay rewinds it — until
/// [`Pump::stop`] ends it, or the last handle drops.
pub struct Pump {
    pipe: BytePipe,
    ring: PumpRing,
    stop: Arc<AtomicBool>,
    looping: Arc<AtomicBool>,
    sample_rate: Arc<AtomicU32>,
    channels: Arc<AtomicU16>,
    rewind_requests: Arc<AtomicU64>,
    ready: Arc<Mutex<Option<HeaderProbe>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Pump {
    /// Start a pump decoding `pipe` as an `extension` track: the thread
    /// blocks for bytes, and [`Pump::ready_take`] answers once the header
    /// is probed (`Ok` with the format) or the stream failed (`Err` with
    /// the reason).
    pub fn start(pipe: BytePipe, extension: &str) -> Arc<Self> {
        Self::start_with(pipe, extension, live_decoder)
    }

    /// [`Pump::start`] with a decoder factory of the caller's own; the game
    /// only ever uses [`Pump::start`], tests substitute a decoder.
    pub(crate) fn start_with(
        pipe: BytePipe,
        extension: &str,
        factory: impl Fn(&BytePipe, &str) -> Result<Box<dyn DecoderOps>, String> + Send + 'static,
    ) -> Arc<Self> {
        let ring = PumpRing::new(RING_SAMPLES);
        let stop = Arc::new(AtomicBool::new(false));
        let looping = Arc::new(AtomicBool::new(false));
        let sample_rate = Arc::new(AtomicU32::new(0));
        let channels = Arc::new(AtomicU16::new(0));
        let rewind_requests = Arc::new(AtomicU64::new(0));
        let ready: Arc<Mutex<Option<HeaderProbe>>> = Arc::new(Mutex::new(None));
        let thread = std::thread::Builder::new()
            .name("bri-live-pump".to_string())
            .spawn({
                let (pipe, ring) = (pipe.clone(), ring.clone());
                let (stop, looping) = (stop.clone(), looping.clone());
                let (sample_rate, channels) = (sample_rate.clone(), channels.clone());
                let (rewind_requests, ready) = (rewind_requests.clone(), ready.clone());
                let extension = extension.to_string();
                move || {
                    drive(
                        &pipe,
                        &extension,
                        &ring,
                        &stop,
                        &looping,
                        &sample_rate,
                        &channels,
                        &rewind_requests,
                        &ready,
                        Box::new(factory),
                    );
                }
            })
            .expect("the live pump thread starts");
        Arc::new(Self {
            pipe,
            ring,
            stop,
            looping,
            sample_rate,
            channels,
            rewind_requests,
            ready,
            thread: Some(thread),
        })
    }

    /// The ring the mixer drains for this track.
    pub fn ring(&self) -> &PumpRing {
        &self.ring
    }

    /// The pipe the feeder writes.
    pub fn pipe(&self) -> &BytePipe {
        &self.pipe
    }

    /// The format the pump learned; 0 until the header is probed.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Acquire)
    }

    pub fn channels(&self) -> u16 {
        self.channels.load(Ordering::Acquire)
    }

    /// Whether the track restarts at end of stream (a looping race track).
    pub fn set_looping(&self, looping: bool) {
        self.looping.store(looping, Ordering::Release);
    }

    /// The header outcome once: `Ok((rate, channels))` or the failure.
    pub fn ready_take(&self) -> Option<HeaderProbe> {
        unpoison(self.ready.lock()).take()
    }

    /// The ring's current state, for the game's warnings and evictions.
    pub fn state(&self) -> RingStatus {
        self.ring.status()
    }

    /// Ask the pump to reopen the track from byte zero — a replay starts at
    /// the top, like a whole-file download does — and wait (briefly) for
    /// the pump to acknowledge.
    pub fn rewind(&self) -> bool {
        let target = self.rewind_requests.fetch_add(1, Ordering::AcqRel) + 1;
        self.request_rewind();
        let deadline = Instant::now() + REWIND_ACK;
        while Instant::now() < deadline {
            if self.ring.seq() >= target {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    /// Ask for a rewind without waiting (the mixer thread must not block).
    pub fn request_rewind(&self) {
        self.pipe.request_rewind();
        self.ring.wake();
    }

    /// End the pump and its thread; voices hearing the track finish
    /// quietly.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.pipe.abort();
        self.ring.wake();
        self.pipe.wake();
    }
}

impl std::fmt::Debug for Pump {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pump")
            .field("state", &self.state())
            .field("sample_rate", &self.sample_rate())
            .field("channels", &self.channels())
            .finish()
    }
}

impl Drop for Pump {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The pump thread: reopen the decoder on requests and end of stream, push
/// decoded frames into the ring, and turn every failure into a ring the
/// mixer culls on. The arguments are the pump's own shared state, cloned
/// into the thread; bundling them would only hide which piece each is.
#[allow(clippy::too_many_arguments)]
fn drive(
    pipe: &BytePipe,
    extension: &str,
    ring: &PumpRing,
    stop: &AtomicBool,
    looping: &AtomicBool,
    sample_rate: &AtomicU32,
    channels: &AtomicU16,
    rewind_requests: &AtomicU64,
    ready: &Mutex<Option<HeaderProbe>>,
    factory: DecoderFactory,
) {
    let mut decoder: Option<Box<dyn DecoderOps>> = None;
    let mut handled_rewind = rewind_requests.load(Ordering::Acquire);
    let mut frames: u64 = 0;
    while !stop.load(Ordering::Acquire) {
        let reopening = decoder.is_none()
            || pipe.rewind_requested()
            || rewind_requests.load(Ordering::Acquire) != handled_rewind;
        if reopening {
            // Only a request (not the first open, nor a loop restart) is an
            // external rewind: those bump the generation voices watch.
            let is_rewind = pipe.rewind_requested()
                || rewind_requests.load(Ordering::Acquire) != handled_rewind;
            handled_rewind = rewind_requests.load(Ordering::Acquire);
            pipe.apply_rewind();
            match factory(pipe, extension) {
                Ok(opened) => {
                    let (rate, ch) = (opened.sample_rate(), opened.channels());
                    sample_rate.store(rate, Ordering::Release);
                    channels.store(ch, Ordering::Release);
                    *unpoison(ready.lock()) = Some(Ok((rate, ch)));
                    frames = 0;
                    if is_rewind {
                        // An external rewind restarts the track from the top:
                        // the ring loses what it held. A loop restart keeps
                        // the ring — the pass's tail must still be heard
                        // before the next pass begins.
                        ring.reset(true);
                    }
                    decoder = Some(opened);
                }
                Err(error) => {
                    *unpoison(ready.lock()) = Some(Err(error.clone()));
                    ring.fail(error);
                    break;
                }
            }
            continue;
        }
        let mut restart = false;
        {
            let Some(current) = decoder.as_mut() else {
                break;
            };
            let mut chunk: Vec<f32> = Vec::with_capacity(4096);
            match current.next_chunk(&mut chunk) {
                Ok(true) => {
                    frames += (chunk.len() / usize::from(current.channels().max(1))) as u64;
                    let rate = current.sample_rate();
                    if rate > 0 && frames as f64 / f64::from(rate) > MAX_MUSIC_SECONDS {
                        ring.fail(format!(
                            "a streamed track must last at most {MAX_MUSIC_SECONDS} seconds"
                        ));
                        break;
                    }
                    match ring.push_blocking(&chunk, pipe, stop) {
                        PushOutcome::Pushed => {}
                        // A rewind landed while the ring was full: the loop
                        // top reopens the track from byte zero.
                        PushOutcome::Reset => continue,
                        PushOutcome::Stopped => break,
                    }
                }
                Ok(false) => {
                    if looping.load(Ordering::Acquire) {
                        // End of stream means the feed finished, so the whole
                        // track is here: restart over the bytes received.
                        pipe.apply_rewind();
                        restart = true;
                    } else {
                        ring.finish();
                        // Stay alive: a replay can still rewind this track.
                        while !stop.load(Ordering::Acquire)
                            && !pipe.rewind_requested()
                            && rewind_requests.load(Ordering::Acquire) == handled_rewind
                        {
                            pipe.wait_wake();
                        }
                    }
                }
                Err(error) => {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if pipe.rewind_requested()
                        || rewind_requests.load(Ordering::Acquire) != handled_rewind
                    {
                        continue;
                    }
                    if error.contains(RESET_MARKER) {
                        // A reset nobody asked for: reopen to be sure.
                        restart = true;
                    } else {
                        ring.fail(error);
                        break;
                    }
                }
            }
        }
        if restart {
            decoder = None;
        }
    }
    // Any exit still hearing the track ends it quietly.
    if ring.running() {
        ring.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake decoder: every chunk is `step` samples of a rising counter,
    /// and the "track" is `left` chunks long.
    struct FakeDecoder {
        left: usize,
        step: usize,
    }

    impl DecoderOps for FakeDecoder {
        fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
            if self.left == 0 {
                return Ok(false);
            }
            self.left -= 1;
            for i in 0..self.step {
                out.push(i as f32 / 1000.0);
            }
            Ok(true)
        }
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn channels(&self) -> u16 {
            2
        }
    }

    fn fake_pipe() -> BytePipe {
        BytePipe::new(1024 * 1024)
    }

    fn fake_factory(left: usize) -> DecoderFactory {
        Box::new(move |_pipe: &BytePipe, _extension: &str| {
            Ok(Box::new(FakeDecoder { left, step: 64 }))
        })
    }

    /// Wait for the pump's header outcome, polling as the thread starts.
    fn wait_ready(pump: &Pump) -> Result<(u32, u16), String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(ready) = pump.ready_take() {
                return ready;
            }
            assert!(Instant::now() < deadline, "the pump never reported ready");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Drain the pump's ring into `out` until it holds `want` samples or
    /// the track ends; returns how many arrived.
    fn drain_until(pump: &Pump, out: &mut Vec<f32>, want: usize) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let mut held = Vec::with_capacity(4096);
            let _ = pump.ring().pop(&mut held);
            out.extend_from_slice(&held);
            if out.len() >= want || pump.state() != RingStatus::Running {
                return out.len() >= want;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn a_pipe_blocks_until_a_full_buffer_arrives_or_the_stream_ends() {
        let pipe = fake_pipe();
        let reader = pipe.clone();
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 4];
            assert_eq!(reader.read(&mut buf).unwrap(), 4);
            assert_eq!(&buf, b"abcd");
            // End of stream with nothing left: a clean zero.
            assert_eq!(reader.read(&mut buf).unwrap(), 0);
        });
        std::thread::sleep(Duration::from_millis(20));
        pipe.append(b"ab").expect("the pipe has room");
        std::thread::sleep(Duration::from_millis(20));
        pipe.append(b"cd").expect("the pipe has room");
        pipe.finish();
        handle.join().unwrap();
    }

    #[test]
    fn a_pipe_hands_over_a_short_tail_only_at_end_of_stream() {
        let pipe = fake_pipe();
        pipe.append(b"xyz").expect("the pipe has room");
        // Not finished: a short read blocks rather than reporting a tail.
        let reader = pipe.clone();
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 8];
            assert_eq!(reader.read(&mut buf).unwrap(), 3);
            assert_eq!(&buf[..3], b"xyz");
        });
        std::thread::sleep(Duration::from_millis(20));
        pipe.finish();
        handle.join().unwrap();
    }

    #[test]
    fn a_pipe_fails_and_aborts_readers() {
        let pipe = fake_pipe();
        pipe.fail("the host went away");
        let err = pipe.read(&mut [0u8; 4]).unwrap_err();
        assert!(err.to_string().contains("the host went away"));

        let pipe = fake_pipe();
        pipe.abort();
        assert!(pipe.read(&mut [0u8; 4]).is_err());
        assert!(pipe.append(b"x").is_err());
    }

    #[test]
    fn a_pipe_caps_what_a_host_can_grow() {
        let pipe = BytePipe::new(4);
        assert!(pipe.append(b"1234").is_ok());
        let err = pipe.append(b"5").unwrap_err();
        assert!(err.contains("4 bytes"));
        // The cap poisons the pipe: readers and the writer see it.
        assert!(pipe.read(&mut [0u8; 4]).is_err());
    }

    #[test]
    fn a_rewind_takes_the_reader_back_without_consuming() {
        let pipe = fake_pipe();
        pipe.append(b"abcdef").expect("the pipe has room");
        let mut buf = [0u8; 3];
        assert_eq!(pipe.read(&mut buf).unwrap(), 3);
        pipe.request_rewind();
        // A pending rewind answers the reader with the reset marker...
        assert!(
            pipe.read(&mut buf)
                .unwrap_err()
                .to_string()
                .contains(RESET_MARKER)
        );
        // ...and applying it rewinds and clears the request.
        pipe.apply_rewind();
        assert!(!pipe.rewind_requested());
        assert_eq!(pipe.read(&mut buf).unwrap(), 3);
        assert_eq!(&buf, b"abc");
    }

    #[test]
    fn a_ring_holds_its_bound_and_ends_cleanly() {
        let ring = PumpRing::new(4);
        let pipe = fake_pipe();
        let stop = AtomicBool::new(false);
        assert!(matches!(
            ring.push_blocking(&[1.0, 2.0, 3.0, 4.0], &pipe, &stop),
            PushOutcome::Pushed
        ));
        // Full: the push blocks until the ring stops under it.
        let (ring2, pipe2) = (ring.clone(), pipe.clone());
        let handle = std::thread::spawn(move || {
            let outcome = ring2.push_blocking(&[5.0], &pipe2, &AtomicBool::new(false));
            assert!(matches!(outcome, PushOutcome::Stopped));
        });
        std::thread::sleep(Duration::from_millis(20));
        ring.stop();
        handle.join().unwrap();

        let ring = PumpRing::new(8);
        let mut out = Vec::with_capacity(8);
        assert_eq!(ring.pop(&mut out), 0);
        ring.finish();
        assert_eq!(ring.status(), RingStatus::Finished);
        ring.fail("boom".into());
        assert!(matches!(ring.status(), RingStatus::Failed(_)));
    }

    #[test]
    fn a_pump_reports_its_format_and_drains_to_the_end() {
        let pipe = fake_pipe();
        let pump = Pump::start_with(pipe, "ogg", fake_factory(3));
        let (rate, ch) = wait_ready(&pump).unwrap();
        assert_eq!((rate, ch), (48_000, 2));
        assert_eq!(pump.sample_rate(), 48_000);
        let mut seen = Vec::new();
        assert!(drain_until(&pump, &mut seen, 3 * 64), "every chunk arrived");
        assert_eq!(pump.state(), RingStatus::Finished);
        assert_eq!(seen.len(), 3 * 64);
    }

    #[test]
    fn a_pump_loops_over_bytes_it_already_has() {
        let pipe = fake_pipe();
        let pump = Pump::start_with(pipe, "ogg", fake_factory(2));
        pump.set_looping(true);
        let _ = wait_ready(&pump);
        // Two chunks per pass, looping: the ring keeps refilling past the
        // first end of stream, and the track never finishes.
        let mut passes = 0usize;
        let mut held = 0usize;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && passes < 3 {
            let mut chunk = Vec::with_capacity(4096);
            held += pump.ring().pop(&mut chunk);
            if held >= 2 * 64 {
                passes += 1;
                held = 0;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(passes >= 2, "the looping pump restarted {passes} times");
        assert_eq!(pump.state(), RingStatus::Running);
    }

    #[test]
    fn a_rewind_restarts_a_finished_track_and_answers() {
        let pipe = fake_pipe();
        let pump = Pump::start_with(pipe, "ogg", fake_factory(2));
        let _ = wait_ready(&pump);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && pump.state() != RingStatus::Finished {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(pump.state(), RingStatus::Finished);
        assert!(pump.rewind(), "the pump acknowledged the rewind");
        let mut seen = Vec::new();
        assert!(drain_until(&pump, &mut seen, 2 * 64), "the track replayed");
    }

    #[test]
    fn a_failed_feed_culls_the_ring() {
        let pipe = fake_pipe();
        // The decoder blocks on the pipe: fail the feed and the pump follows.
        let pump = Pump::start_with(pipe.clone(), "ogg", {
            let pipe = pipe.clone();
            Box::new(
                move |_pipe: &BytePipe, _extension: &str| -> Result<Box<dyn DecoderOps>, String> {
                    Ok(Box::new(BlockOnPipe { pipe: pipe.clone() }))
                },
            )
        });
        let _ = wait_ready(&pump);
        std::thread::sleep(Duration::from_millis(50));
        pipe.fail("the host went away");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if matches!(pump.state(), RingStatus::Failed(_)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        match pump.state() {
            RingStatus::Failed(error) => assert!(error.contains("the host went away")),
            other => panic!("the ring failed: {other:?}"),
        }
    }

    /// A decoder whose chunks read the pipe, so the test can fail the feed
    /// mid-decode.
    struct BlockOnPipe {
        pipe: BytePipe,
    }

    impl DecoderOps for BlockOnPipe {
        fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
            let mut buf = [0u8; 64];
            match self.pipe.read(&mut buf) {
                Ok(0) => Ok(false),
                Ok(n) => {
                    out.extend(buf[..n].iter().map(|b| *b as f32 / 255.0));
                    Ok(true)
                }
                Err(e) => Err(format!("read failed: {e}")),
            }
        }
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn channels(&self) -> u16 {
            1
        }
    }

    #[test]
    fn a_stop_ends_the_pump_quietly() {
        let pipe = fake_pipe();
        let pump = Pump::start_with(pipe, "ogg", fake_factory(usize::MAX));
        let _ = wait_ready(&pump);
        pump.stop();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && pump.state() == RingStatus::Running {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(pump.state(), RingStatus::Stopped);
    }
}
