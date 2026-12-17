use crate::{
    admin_store::AdminStore,
    codec,
    protocol::*,
    traffic::{Kind, Traffic},
};
use anyhow::{Context, Result, ensure};
use bri_admin::Principal;
use bri_sim::{
    replay::{Recorder, panic_message},
    session::Session,
};
use bri_world::OwnerId;
use glam::Vec3;
use quinn::{Connection, Endpoint};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};

pub use crate::recovery::Recovery;

pub struct ServerOptions {
    pub bind: SocketAddr,
    /// Every package this server loaded; joining clients must agree on the
    /// shared ones.
    pub environment: bri_package::environment::Environment,
    pub spawn_points: Vec<Vec3>,
    /// A persistent host identity lets joiners keep trusting this host
    /// across restarts. None generates a throwaway certificate.
    pub certificate: Option<HostCertificate>,
    /// Builds a configured, empty session for a map id (admin Change Map).
    pub map_loader: Option<MapLoader>,
    /// Packages clients may download before joining. None offers nothing.
    pub packages: Option<Arc<crate::packages::PackageShelf>>,
}
/// What differs between a joiner's packages and the server's, for the
/// joining player to be told about.
struct PackageDifferences {
    /// Presentation only: things may look or sound different.
    cosmetic: Vec<bri_package::environment::Mismatch>,
    /// Shared content the joiner could not get from this server (never
    /// offered, or its download failed) and joined without.
    unavailable: Vec<bri_package::environment::Mismatch>,
}
/// Refuse a first join whose shared packages differ from the server's,
/// naming every differing package, so the joiner downloads them. A joiner
/// that already fetched what this server offers (`accept_differences`) is
/// let in with whatever still differs, and told what it lacks: a join never
/// fails over Add-Ons. Presentation-only differences are always allowed.
fn check_packages(
    environment: &bri_package::environment::Environment,
    client: &[bri_package::environment::PackageRef],
    accept_differences: bool,
) -> Result<PackageDifferences> {
    let (blocking, cosmetic): (Vec<_>, Vec<_>) = environment
        .compare(client)
        .into_iter()
        .partition(|m| m.blocks_join());
    if !blocking.is_empty() && !accept_differences {
        return Err(crate::client::PackagesDiffer(blocking).into());
    }
    Ok(PackageDifferences {
        cosmetic,
        unavailable: blocking,
    })
}
/// The host's side of Change Map: loads the next map's session and keeps
/// what a session leaving play (a map change, the host stopping) saves.
pub trait MapHost: Send + Sync {
    /// The session for `map`, set up as the host's first map was; runs on a
    /// blocking thread.
    fn load(&self, map: &str) -> Result<Session>;
    /// [`Self::load`], with the Add-On state the session was set up with
    /// (for a match recording).
    fn load_with_save(&self, map: &str) -> Result<(Session, Option<Vec<u8>>)> {
        Ok((self.load(map)?, None))
    }
    /// `session` is leaving play.
    fn outgoing(&self, _session: &Session) {}
}
impl<F: Fn(&str) -> Result<Session> + Send + Sync> MapHost for F {
    fn load(&self, map: &str) -> Result<Session> {
        self(map)
    }
}
pub type MapLoader = Arc<dyn MapHost>;
/// Self-signed QUIC host certificate and its PKCS#8 private key.
#[derive(Clone)]
pub struct HostCertificate {
    pub der: Vec<u8>,
    pub key: Vec<u8>,
}
impl HostCertificate {
    pub fn generate() -> Result<Self> {
        let cert = rcgen::generate_simple_self_signed(vec!["blockland.local".into()])?;
        Ok(Self {
            der: cert.cert.der().to_vec(),
            key: cert.signing_key.serialize_der(),
        })
    }
    /// Load `host-identity.bin` (certificate and key in one file, so a crash
    /// can never pair a certificate with the wrong key) from a private state
    /// directory, creating it on first use. A damaged file is reported, not
    /// replaced: a new certificate would break every friend's saved pin.
    pub fn load_or_create(dir: &std::path::Path) -> Result<Self> {
        let path = dir.join("host-identity.bin");
        match std::fs::read(&path) {
            Ok(bytes) => {
                return Self::decode(&bytes).with_context(|| {
                    format!(
                        "The host certificate file {} is damaged; move it aside to create a new one                          (friends will then need to trust this host again)",
                        path.display()
                    )
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Could not read the host certificate"),
        }
        let identity = Self::generate()?;
        bri_files::create_new_private(&path, &identity.encode())
            .context("Could not save the host certificate")?;
        Ok(identity)
    }
    const MAGIC: &[u8; 8] = b"BRIHOST1";
    fn encode(&self) -> Vec<u8> {
        let mut out = Self::MAGIC.to_vec();
        for part in [&self.der, &self.key] {
            out.extend((part.len() as u32).to_le_bytes());
            out.extend(part.iter());
        }
        out
    }
    fn decode(bytes: &[u8]) -> Result<Self> {
        let rest = bytes
            .strip_prefix(Self::MAGIC.as_slice())
            .context("Not a host certificate file")?;
        let mut parts = Vec::new();
        let mut rest = rest;
        for _ in 0..2 {
            ensure!(rest.len() >= 4, "Truncated host certificate file");
            let (length, tail) = rest.split_at(4);
            let length = u32::from_le_bytes(length.try_into()?) as usize;
            ensure!(
                (1..=16384).contains(&length) && tail.len() >= length,
                "Invalid host certificate length"
            );
            parts.push(tail[..length].to_vec());
            rest = &tail[length..];
        }
        ensure!(rest.is_empty(), "Trailing bytes in host certificate file");
        let key = parts.pop().unwrap();
        let der = parts.pop().unwrap();
        Ok(Self { der, key })
    }
}
pub struct ServerHandle {
    pub address: SocketAddr,
    pub certificate: Vec<u8>,
    /// Private in-process host capability. Never write this into public host metadata.
    pub host_token: ResumeToken,
    /// Live connected-player count (LAN listing).
    pub players: Arc<std::sync::atomic::AtomicU32>,
    /// What probes and the join list see; `players` is filled in live.
    listing: Arc<std::sync::Mutex<Listing>>,
    /// The host's own performance, refreshed about once a second.
    pub perf: Arc<Mutex<ServerPerf>>,
    /// Problems the host's Add-On scripts ran into since the game last
    /// took them (a script error, an operation refused or failed), for its
    /// Add-On health; at most [`MAX_HELD_PROBLEMS`], newest kept.
    pub package_problems: Arc<Mutex<Vec<bri_package::diag::Diagnostic>>>,
    /// What the host has sent, by kind.
    pub traffic: Arc<Traffic>,
    discovery: Option<tokio::task::JoinHandle<()>>,
    router: Option<RouterPorts>,
    /// The game port's endpoint, for join codes (outgoing connections to
    /// the service and hole punching share the port players reach).
    endpoint: Endpoint,
    /// The join code held while this host runs.
    code: Option<CodeSlot>,
    stop: Option<oneshot::Sender<()>>,
    recovery: mpsc::Sender<crate::recovery::Recovery>,
    task: tokio::task::JoinHandle<ServerReport>,
}
/// Add-On problems a host holds for the game to take
/// ([`ServerHandle::package_problems`]).
pub const MAX_HELD_PROBLEMS: usize = 256;
/// How the host's simulation is keeping up, for the host's performance
/// overlay. Measured on the host only; never sent to players.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ServerPerf {
    /// Simulation steps per second over the last window (120 when keeping up).
    pub ticks_per_second: f32,
    /// Wall-clock time of one simulation step: mean and worst in the window.
    pub tick_ms_mean: f32,
    pub tick_ms_max: f32,
    /// Script time per Add-On package, averaged per step, busiest first.
    pub script_ms: Vec<(String, f32)>,
    pub players: u32,
    /// Set by the host's own game while its overlay (F3) shows: the host
    /// then refreshes [`Self::bots`] four times a second.
    pub bots_wanted: bool,
    /// Each bot's "why" readout (`BotThought::why`), by bot.
    pub bots: Vec<(u64, Vec<String>)>,
}
/// Ticks between bot readout refreshes while the host's overlay wants them.
const BOT_WHY_TICKS: u64 = 30;
/// Collects step times until a window (about a second) closes.
#[derive(Default)]
struct PerfWindow {
    started: Option<std::time::Instant>,
    steps: u32,
    total: Duration,
    max: Duration,
}
impl PerfWindow {
    const LENGTH: Duration = Duration::from_secs(1);
    fn step(&mut self, took: Duration) {
        self.steps += 1;
        self.total += took;
        self.max = self.max.max(took);
    }
    /// The window's summary once it has run its length, then a new window.
    fn finish(
        &mut self,
        now: std::time::Instant,
        script: BTreeMap<String, Duration>,
        players: u32,
    ) -> Option<ServerPerf> {
        let started = *self.started.get_or_insert(now);
        let span = now.saturating_duration_since(started);
        if span < Self::LENGTH {
            return None;
        }
        let steps = self.steps.max(1) as f32;
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        let mut script_ms: Vec<(String, f32)> = script
            .into_iter()
            .map(|(id, t)| (id, ms(t) / steps))
            .collect();
        script_ms.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let perf = ServerPerf {
            ticks_per_second: self.steps as f32 / span.as_secs_f32(),
            tick_ms_mean: ms(self.total) / steps,
            tick_ms_max: ms(self.max),
            script_ms,
            players,
            ..Default::default()
        };
        *self = PerfWindow {
            started: Some(now),
            ..Default::default()
        };
        Some(perf)
    }
}
#[derive(Debug, Serialize)]
pub struct ServerReport {
    pub weapon_adapter_gaps: BTreeMap<String, u64>,
    pub ticks: u64,
    /// Ticks where a gameplay system failed and was contained.
    pub step_errors: u64,
    pub dropped_ticks: u64,
    pub dropped_cues: u64,
    pub joins: u64,
    pub resumes: u64,
    /// Resumes that downloaded only the bricks changed since the drop.
    pub kept_resumes: u64,
    pub commands: u64,
    pub rejected: u64,
    pub final_world: PublicWorld,
    #[serde(skip)]
    pub native_world: bri_world::World,
    /// The mini-game the host keeps with its world
    /// (`Session::recovery_snapshot`), for a shutdown save.
    #[serde(skip)]
    pub minigame: Option<serde_json::Value>,
    /// Why the host stopped by itself (it kept failing), when it did. The
    /// final world above is kept either way.
    pub failure: Option<String>,
    /// The recovery snapshot the host wrote of its final world after a
    /// failure ([`ServerHandle::keep_recovery`]).
    pub recovery: Option<std::path::PathBuf>,
    pub notices: Vec<String>,
    /// Durable package state and world edits for the host to save.
    #[serde(skip)]
    pub packages: Option<bri_sim::session::PackageSave>,
    pub package_diagnostics: Vec<bri_package::diag::Diagnostic>,
    pub package_stats: bri_sim::session::PackageStats,
}
impl ServerReport {
    /// The final world and mini-game as a build, for a shutdown save.
    pub fn saved_build(&self) -> Result<bri_world::build::SavedBuild> {
        let mut build = bri_world::build::SavedBuild::capture(&self.native_world, true, true)?;
        build.minigame = self.minigame.clone();
        build.validate()?;
        Ok(build)
    }
}
impl ServerHandle {
    /// Keep a crash-recovery snapshot of the world at `recovery`'s path
    /// while it changes; a clean stop deletes it ([`crate::recovery`]).
    pub fn keep_recovery(&self, recovery: crate::recovery::Recovery) -> Result<()> {
        self.recovery
            .try_send(recovery)
            .map_err(|_| anyhow::anyhow!("The host is not running"))
    }
    /// Answer LAN discovery queries for this host until it stops.
    pub async fn advertise(
        &mut self,
        name: String,
        map: String,
        max_players: u32,
        content_id: String,
    ) -> Result<()> {
        // Tests set BRI_TEST_DISCOVERY_PORT (0 picks a free port) so they
        // never collide with a game hosting on this machine.
        let discovery = std::env::var("BRI_TEST_DISCOVERY_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(crate::discovery::DISCOVERY_PORT);
        self.advertise_on(discovery, name, map, max_players, content_id)
            .await?;
        Ok(())
    }
    /// Answer LAN queries on `discovery_port` (0 picks a free port, for tests
    /// that must not collide with a running host). Returns the bound port.
    pub async fn advertise_on(
        &mut self,
        discovery_port: u16,
        name: String,
        map: String,
        max_players: u32,
        content_id: String,
    ) -> Result<u16> {
        if let Ok(mut listing) = self.listing.lock() {
            listing.name = name.clone();
            listing.map = map.clone();
            listing.max_players = max_players;
        }
        let beacon = crate::discovery::Beacon {
            version: VERSION,
            name,
            port: self.address.port(),
            players: 0,
            max_players,
            map,
            content_id,
            certificate: crate::discovery::hex(&self.certificate),
        };
        let (task, port) =
            crate::discovery::respond(beacon, self.players.clone(), discovery_port).await?;
        self.discovery = Some(task);
        Ok(port)
    }
    /// Internet hosts: ask the router to forward the game port for as long
    /// as this host runs, then check whether friends can reach it. The
    /// report is handed to `notify` once. LAN discovery (UDP 28050) is never
    /// forwarded: joining over the internet needs only the game port.
    pub fn open_to_internet(&mut self, notify: impl FnOnce(crate::reach::Report) + Send + 'static) {
        self.open_to_internet_with(None, notify);
    }
    /// [`ServerHandle::open_to_internet`], asking the STUN server `stun`
    /// (`host:port`) for the public address when the router reports none.
    pub fn open_to_internet_with(
        &mut self,
        stun: Option<String>,
        notify: impl FnOnce(crate::reach::Report) + Send + 'static,
    ) {
        let port = self.address.port();
        let certificate = self.certificate.clone();
        let slot = Arc::new(std::sync::Mutex::new(None::<crate::reach::Forward>));
        let held = slot.clone();
        let task = tokio::spawn(async move {
            let (report, forward) =
                crate::reach::open_and_check_with(port, certificate, stun.as_deref()).await;
            notify(report);
            let Some(forward) = forward else { return };
            if let Ok(mut guard) = held.lock() {
                *guard = Some(forward);
            }
            loop {
                tokio::time::sleep(crate::upnp::RENEW_EVERY).await;
                let held = held.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(mut guard) = held.lock()
                        && let Some(forward) = guard.as_mut()
                    {
                        let _ = forward.renew();
                    }
                })
                .await;
            }
        });
        self.router = Some(RouterPorts { task, slot });
    }
    /// Ask `codes` for a join code for this host; `notify` gets the code or
    /// why there is none. The code is held until the host stops.
    pub fn host_code(
        &mut self,
        codes: Arc<dyn crate::codes::JoinCodes>,
        name: String,
        locals: Vec<SocketAddr>,
        notify: impl FnOnce(Result<String>) + Send + 'static,
    ) {
        if let Ok(mut listing) = self.listing.lock() {
            listing.name = name.clone();
        }
        let endpoint = self.endpoint.clone();
        let key = crate::invite::host_key(&self.certificate);
        let slot = Arc::new(std::sync::Mutex::new(None::<crate::codes::HostCode>));
        let held = slot.clone();
        let task = tokio::spawn(async move {
            match codes.host(endpoint, key, locals, name).await {
                Ok(code) => {
                    let text = code.code.clone();
                    if let Ok(mut guard) = held.lock() {
                        *guard = Some(code);
                    }
                    notify(Ok(text));
                }
                Err(error) => notify(Err(error)),
            }
        });
        self.code = Some(CodeSlot { task, slot });
    }
    /// Whether the host has stopped (by itself, when not asked to).
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }
    /// Stop the host and fail if it had stopped by itself with an error.
    /// A host that saves its world uses [`ServerHandle::finish`], which
    /// keeps the final world either way.
    pub async fn stop(self) -> Result<ServerReport> {
        let report = self.finish().await?;
        if let Some(failure) = &report.failure {
            anyhow::bail!("{failure}");
        }
        Ok(report)
    }
    /// Stop the host and take its final state, whether it stopped cleanly
    /// or by itself after an error ([`ServerReport::failure`]).
    pub async fn finish(mut self) -> Result<ServerReport> {
        self.router.take();
        self.code.take();
        if let Some(discovery) = self.discovery.take() {
            discovery.abort();
        }
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        Ok(self.task.await?)
    }
}
/// The listing with the live player count.
fn current_listing(
    listing: &std::sync::Mutex<Listing>,
    players: &std::sync::atomic::AtomicU32,
) -> Listing {
    let mut listing = listing.lock().map(|l| l.clone()).unwrap_or_default();
    listing.players = players.load(std::sync::atomic::Ordering::Relaxed);
    listing
}
/// Router forwards held for a running internet host. Dropping this removes
/// them on a background thread so the caller never waits on the router.
struct RouterPorts {
    task: tokio::task::JoinHandle<()>,
    slot: Arc<std::sync::Mutex<Option<crate::reach::Forward>>>,
}
impl Drop for RouterPorts {
    fn drop(&mut self) {
        self.task.abort();
        let slot = self.slot.clone();
        std::thread::spawn(move || drop(slot.lock().ok().and_then(|mut m| m.take())));
    }
}
struct CodeSlot {
    task: tokio::task::JoinHandle<()>,
    slot: Arc<std::sync::Mutex<Option<crate::codes::HostCode>>>,
}
impl Drop for CodeSlot {
    fn drop(&mut self) {
        self.task.abort();
        if let Ok(mut code) = self.slot.lock() {
            code.take();
        }
    }
}
/// A world transfer's frames encoded so far, whether it is done, or why
/// encoding failed.
#[derive(Default)]
struct EncodedTransfer {
    frames: Vec<Arc<Vec<u8>>>,
    done: bool,
    error: Option<String>,
}
/// One entry in a peer's ordered reliable stream.
#[derive(Clone)]
enum Frame {
    Ready(Arc<Vec<u8>>),
    /// Frames still being encoded on a blocking thread (a world transfer).
    /// The writer sends them as they arrive, in place, so later frames stay
    /// behind the whole transfer.
    Pending(watch::Receiver<Arc<EncodedTransfer>>),
}
/// Encode a world transfer off the authority loop. Every peer given the
/// returned frame writes the transfer at that point in its stream.
fn encode_transfer(transfer: WorldTransfer, traffic: Arc<Traffic>, recipients: usize) -> Frame {
    let (ready, frames) = watch::channel(Arc::new(EncodedTransfer::default()));
    tokio::task::spawn_blocking(move || {
        let mut encoded = Vec::new();
        let result = transfer.encode_each(|frame| {
            traffic.add(Kind::World, frame.len(), recipients);
            encoded.push(Arc::new(frame));
            ready.send_replace(Arc::new(EncodedTransfer {
                frames: encoded.clone(),
                done: false,
                error: None,
            }));
        });
        ready.send_replace(Arc::new(EncodedTransfer {
            frames: encoded,
            done: true,
            error: result.err().map(|error| format!("{error:#}")),
        }));
    });
    Frame::Pending(frames)
}
/// Finish a deferred build save on a blocking thread and reply with it,
/// in place in the peer's stream.
fn encode_save_reply(
    save: bri_sim::session::DeferredSave,
    sequence: u64,
    traffic: Arc<Traffic>,
) -> Frame {
    let (ready, frames) = watch::channel(Arc::new(EncodedTransfer::default()));
    tokio::task::spawn_blocking(move || {
        use bri_sim::session::{Rejection, Reply};
        let result = save
            .finish()
            .map(|build| Reply::Saved(Box::new(build)))
            .map_err(|e| Rejection::from_error(&e));
        let encoded = codec::encode(&Message::Reply { sequence, result }).or_else(|error| {
            codec::encode(&Message::Reply {
                sequence,
                result: Err(Rejection::message(format!(
                    "Could not transfer reply: {error}"
                ))),
            })
        });
        let done = match encoded {
            Ok(bytes) => {
                traffic.add(Kind::Reply, bytes.len(), 1);
                EncodedTransfer {
                    frames: vec![Arc::new(bytes)],
                    done: true,
                    error: None,
                }
            }
            Err(error) => EncodedTransfer {
                frames: Vec::new(),
                done: true,
                error: Some(format!("{error:#}")),
            },
        };
        ready.send_replace(Arc::new(done));
    });
    Frame::Pending(frames)
}
/// Frames a peer's writer has not sent yet. Bounded in frames and in bytes:
/// a joining peer receives a legal world of up to the transfer budget while
/// every tick's deltas queue behind it, so the bound must be generous in
/// count and firm in bytes (stress campaign W7).
const RELIABLE_BACKLOG_FRAMES: usize = 8192;
const RELIABLE_BACKLOG_BYTES: usize = 64 * 1024 * 1024;
#[derive(Clone)]
struct Outbox {
    frames: mpsc::Sender<Frame>,
    bytes: Arc<std::sync::atomic::AtomicUsize>,
}
fn outbox() -> (
    Outbox,
    mpsc::Receiver<Frame>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let (frames, receiver) = mpsc::channel::<Frame>(RELIABLE_BACKLOG_FRAMES);
    let bytes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    (
        Outbox {
            frames,
            bytes: bytes.clone(),
        },
        receiver,
        bytes,
    )
}
impl Outbox {
    fn try_send(&self, frame: Frame) -> Result<()> {
        let size = match &frame {
            Frame::Ready(bytes) => bytes.len(),
            Frame::Pending(_) => 0,
        };
        let queued = self.bytes.fetch_add(size, Ordering::Relaxed) + size;
        if queued > RELIABLE_BACKLOG_BYTES || self.frames.try_send(frame).is_err() {
            self.bytes.fetch_sub(size, Ordering::Relaxed);
            anyhow::bail!("Reliable backlog exceeded");
        }
        Ok(())
    }
}
struct Peer {
    connection: Connection,
    out: Outbox,
    traffic: Arc<Traffic>,
    generation: usize,
    /// May send bulk requests (administrators); read by the connection task.
    bulk: Arc<AtomicBool>,
    voice: watch::Sender<crate::voice::Control>,
    voice_task: tokio::task::JoinHandle<()>,
}
impl Peer {
    fn new(
        connection: Connection,
        out: Outbox,
        traffic: Arc<Traffic>,
        bulk: Arc<AtomicBool>,
    ) -> Self {
        let (voice, mut latest) = watch::channel(crate::voice::Control::default());
        let link = connection.clone();
        let counters = traffic.clone();
        let voice_task = tokio::spawn(async move {
            let result: Result<()> = async {
                let mut send = link.open_uni().await?;
                send.set_priority(10)?;
                while latest.changed().await.is_ok() {
                    let control = latest.borrow_and_update().clone();
                    let bytes = control.encode()?;
                    tokio::time::timeout(
                        Duration::from_secs(10),
                        codec::write_frame(&mut send, &bytes),
                    )
                    .await??;
                    counters.add(Kind::Voice, bytes.len(), 1);
                }
                Ok(())
            }
            .await;
            if result.is_err() {
                link.close(3_u32.into(), b"Voice control delivery failed");
            }
        });
        Self {
            generation: connection.stable_id(),
            connection,
            out,
            traffic,
            bulk,
            voice,
            voice_task,
        }
    }

    /// Queue a reliable frame. A peer too far behind is disconnected rather
    /// than buffered without bound.
    fn send(&self, frame: Frame) {
        if self.out.try_send(frame).is_err() {
            self.connection
                .close(1_u32.into(), b"Reliable backlog exceeded");
        }
    }
    /// Encode and queue a message for this peer only.
    fn send_message(&self, kind: Kind, message: &Message) {
        match codec::encode(message) {
            Ok(bytes) => {
                self.traffic.add(kind, bytes.len(), 1);
                self.send(Frame::Ready(Arc::new(bytes)))
            }
            Err(error) => {
                eprintln!("Server could not encode a message: {error:#}");
                self.connection
                    .close(2_u32.into(), b"Host state exceeds transfer budget");
            }
        }
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.voice_task.abort();
    }
}
/// Encode once and queue for every peer. A message that cannot be encoded
/// disconnects the peers (their replicas would diverge) but never stops the
/// host: one oversized world or report must not end the server for everyone.
fn broadcast<'a>(peers: impl IntoIterator<Item = &'a Peer>, kind: Kind, message: &Message) {
    match codec::encode(message) {
        Ok(bytes) => {
            let size = bytes.len();
            let frame = Frame::Ready(Arc::new(bytes));
            for peer in peers {
                peer.traffic.add(kind, size, 1);
                peer.send(frame.clone());
            }
        }
        Err(error) => {
            eprintln!("Server could not encode a broadcast: {error:#}");
            for peer in peers {
                peer.connection
                    .close(2_u32.into(), b"Host state exceeds transfer budget");
            }
        }
    }
}
enum Event {
    Join {
        hello: Hello,
        principal: Option<Principal>,
        connection: Connection,
        out: Outbox,
        bulk: Arc<AtomicBool>,
        answer: oneshot::Sender<Result<OwnerId, Message>>,
    },
    Command {
        owner: OwnerId,
        generation: usize,
        request: Request,
        _body_permit: tokio::sync::OwnedSemaphorePermit,
    },
    Move {
        owner: OwnerId,
        generation: usize,
        movement: Movement,
    },
    /// A voice frame, to relay to the players near the speaker.
    Voice {
        owner: OwnerId,
        generation: usize,
        sequence: u16,
        source_epoch: u64,
        payload: Vec<u8>,
        received: std::time::Instant,
    },
    /// Voice activity is speech detected by the client's encoder, not a
    /// microphone-enabled or push-to-talk-key state.
    VoiceActivity {
        owner: OwnerId,
        generation: usize,
        source_epoch: u64,
        active: bool,
    },
    Lost {
        owner: OwnerId,
        generation: usize,
    },
    /// A loading connection's Hello ([`Purpose::Lobby`]).
    Arrive {
        hello: Hello,
        principal: Option<Principal>,
        connection: Connection,
        out: Outbox,
        answer: oneshot::Sender<Result<OwnerId, Message>>,
    },
    LobbyRequest {
        owner: OwnerId,
        generation: usize,
        request: LobbyRequest,
    },
    LobbyLost {
        owner: OwnerId,
        generation: usize,
    },
}
pub fn transport() -> quinn::TransportConfig {
    let mut t = quinn::TransportConfig::default();
    t.max_concurrent_bidi_streams(1_u32.into())
        .max_concurrent_uni_streams(0_u32.into())
        .datagram_receive_buffer_size(Some(64 * 1024))
        .datagram_send_buffer_size(64 * 1024)
        .keep_alive_interval(Some(Duration::from_secs(2)))
        .max_idle_timeout(Some(Duration::from_secs(15).try_into().unwrap()))
        // Players' links lose packets at random (Wi-Fi, mobile); loss-based
        // Cubic reads that as congestion and stalled reliable replies for
        // 3-8 s at 5% loss in the soak test. BBR paces by measured bandwidth
        // and RTT: the same link answers within ~0.5 s.
        .congestion_controller_factory(Arc::new(quinn::congestion::BbrConfig::default()))
        // A packet counts as lost once a later one is acknowledged and it
        // is still unacknowledged after this many round trips. QUIC's 9/8
        // read jitter as loss: 60 ms with 40 ms of jitter and nothing
        // dropped showed 10% loss on the net graph, and 5% real loss showed
        // 13%, each retransmitting reliable data that had arrived. 1.5
        // reports both truly (`link_loss.rs`).
        .time_threshold(1.5);
    t
}
pub fn start(session: Session, options: ServerOptions) -> Result<ServerHandle> {
    start_with_limit(session, options, 64)
}
/// Host-selected admission limit; clients cannot override it in their hello.
pub fn start_with_limit(
    session: Session,
    options: ServerOptions,
    max_players: usize,
) -> Result<ServerHandle> {
    start_configured(session, options, max_players, None, false, None, None)
}
/// Start on `socket` instead of binding `options.bind` (tests behind a
/// simulated router).
pub fn start_on_socket(
    session: Session,
    options: ServerOptions,
    socket: Arc<dyn quinn::AsyncUdpSocket>,
) -> Result<ServerHandle> {
    start_configured(session, options, 64, None, false, None, Some(socket))
}
/// Persistent administration variant preserving the host-selected player cap.
pub fn start_with_admin_store_and_limit(
    session: Session,
    options: ServerOptions,
    max_players: usize,
    path: impl AsRef<std::path::Path>,
) -> Result<ServerHandle> {
    start_with_admin_store_limit_and_recording(session, options, max_players, path, None)
}
/// [`start_with_admin_store_and_limit`], recording the match
/// ([`crate::replay`]) when `recording` says where. A recording that cannot
/// start is reported and the game is served unrecorded.
pub fn start_with_admin_store_limit_and_recording(
    mut session: Session,
    options: ServerOptions,
    max_players: usize,
    path: impl AsRef<std::path::Path>,
    recording: Option<crate::replay::Recording>,
) -> Result<ServerHandle> {
    let (store, state) = AdminStore::open(path)?;
    let mut bytes = Vec::new();
    state.write(&mut bytes)?;
    session.restore_admin_state(&bytes)?;
    start_configured(
        session,
        options,
        max_players,
        Some(store),
        true,
        recording,
        None,
    )
}
fn start_configured(
    session: Session,
    options: ServerOptions,
    max_players: usize,
    admin_store: Option<AdminStore>,
    require_identity: bool,
    recording: Option<crate::replay::Recording>,
    socket: Option<Arc<dyn quinn::AsyncUdpSocket>>,
) -> Result<ServerHandle> {
    start_stepping(
        session,
        options,
        max_players,
        admin_store,
        require_identity,
        Session::step,
        recording,
        socket,
    )
}
/// [`start_configured`] with what one simulation step is (tests make it fail).
#[allow(clippy::too_many_arguments)]
fn start_stepping(
    mut session: Session,
    options: ServerOptions,
    max_players: usize,
    admin_store: Option<AdminStore>,
    require_identity: bool,
    step: fn(&mut Session) -> Result<()>,
    recording: Option<crate::replay::Recording>,
    socket: Option<Arc<dyn quinn::AsyncUdpSocket>>,
) -> Result<ServerHandle> {
    ensure!((1..=64).contains(&max_players), "Invalid player limit");
    ensure!(
        !options.spawn_points.is_empty()
            && options.spawn_points.len() <= 256
            && options.environment.packages.len() <= bri_package::environment::MAX_PACKAGES,
        "Invalid server options"
    );
    let identity = match &options.certificate {
        Some(identity) => identity.clone(),
        None => HostCertificate::generate()?,
    };
    let certificate = identity.der.clone();
    let server_fingerprint: [u8; 32] = Sha256::digest(&certificate).into();
    let key = quinn::rustls::pki_types::PrivatePkcs8KeyDer::from(identity.key.clone());
    let mut config =
        quinn::ServerConfig::with_single_cert(vec![certificate.clone().into()], key.into())?;
    config.transport_config(Arc::new(transport()));
    let endpoint = match socket {
        Some(socket) => Endpoint::new_with_abstract_socket(
            quinn::EndpointConfig::default(),
            Some(config),
            socket,
            Arc::new(quinn::TokioRuntime),
        )?,
        None => Endpoint::server(config, options.bind)?,
    };
    let address = endpoint.local_addr()?;
    let (stop_tx, stop_rx) = oneshot::channel();
    let (recovery, recovery_rx) = mpsc::channel(1);
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("OS randomness failed: {e}"))?;
    let host_token = ResumeToken(bytes);
    let host_key = token_key(&host_token);
    let players = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let listing = Arc::new(std::sync::Mutex::new(Listing {
        name: session.simulation().state().name.clone(),
        map: session.simulation().state().map_id.clone(),
        players: 0,
        max_players: max_players as u32,
    }));
    let perf = Arc::new(Mutex::new(ServerPerf::default()));
    let package_problems = Arc::new(Mutex::new(Vec::new()));
    let traffic = Arc::new(Traffic::default());
    // The whole-world event scan runs here, before anyone can connect: on
    // the first tick it would hold the server's loop, and the handshakes
    // waiting behind it, for as long as a big world takes.
    session.prepare_events();
    session.set_deferred_saves(true);
    // Recording starts from the session as it is served.
    let recorder = match recording {
        None => Recorder::off(),
        Some(recording) => {
            let path = recording.path.clone();
            match crate::replay::start(&mut session, recording, &options.environment) {
                Ok(recorder) => {
                    println!("Recording this match to {}", path.display());
                    recorder
                }
                Err(error) => {
                    eprintln!("Not recording this match ({}): {error:#}", path.display());
                    Recorder::off()
                }
            }
        }
    };
    let task = tokio::spawn(run(
        players.clone(),
        perf.clone(),
        package_problems.clone(),
        traffic.clone(),
        listing.clone(),
        endpoint.clone(),
        session,
        options,
        max_players,
        host_key,
        server_fingerprint,
        require_identity,
        admin_store,
        stop_rx,
        recovery_rx,
        step,
        recorder,
    ));
    Ok(ServerHandle {
        address,
        certificate,
        host_token,
        players,
        listing,
        perf,
        package_problems,
        traffic,
        discovery: None,
        router: None,
        endpoint,
        code: None,
        stop: Some(stop_tx),
        recovery,
        task,
    })
}
/// Keep a connection open after its last reply (a refusal, or a finished
/// download) until the peer has read it and closed, up to a few seconds.
/// Closing sooner races the peer's read: QUIC discards stream data the
/// application has not read yet, so the player saw "connection lost"
/// instead of the refusal.
async fn linger(send: &mut quinn::SendStream, connection: &Connection) {
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        let _ = send.stopped().await;
        connection.closed().await;
    })
    .await;
}
#[allow(clippy::too_many_arguments)]
async fn connection_task(
    connection: Connection,
    events: mpsc::Sender<Event>,
    bulk_budget: Arc<Semaphore>,
    handshake: HandshakeSlot,
    deadline: tokio::time::Instant,
    server_fingerprint: [u8; 32],
    require_identity: bool,
    downloads: (Option<Arc<crate::packages::PackageShelf>>, HandshakeGate),
    listing: Listing,
) -> Result<()> {
    // The whole pre-join exchange shares one deadline, so a peer cannot hold
    // its handshake slot for a timeout per step.
    let (mut send, mut receive) =
        tokio::time::timeout_at(deadline, connection.accept_bi()).await??;
    let begin: JoinBegin =
        tokio::time::timeout_at(deadline, codec::read_small_request(&mut receive)).await??;
    if begin.version != VERSION {
        let reason = format!(
            "This server runs a {} version of Blockland ReImagined (protocol {VERSION}, yours is {}). {}",
            if begin.version < VERSION {
                "newer"
            } else {
                "older"
            },
            begin.version,
            if begin.version < VERSION {
                "Update your game to join."
            } else {
                "The host needs to update to the version you have."
            },
        );
        codec::write_frame(&mut send, &codec::encode(&Message::Rejected(reason))?).await?;
        send.finish()?;
        linger(&mut send, &connection).await;
        return Ok(());
    }
    if begin.purpose == Purpose::Download {
        let (shelf, gate) = downloads;
        let refusal = match (shelf, gate.admit(connection.remote_address().ip())) {
            (None, _) => "This server does not offer package downloads",
            (Some(_), None) => "Too many package downloads; try again shortly",
            (Some(shelf), Some(slot)) => {
                // A download holds its own slot, not a joining one.
                drop(handshake);
                let _slot = slot;
                crate::packages::serve(shelf, &mut send, &mut receive).await?;
                linger(&mut send, &connection).await;
                return Ok(());
            }
        };
        codec::write_frame(
            &mut send,
            &codec::encode(&Message::Rejected(refusal.into()))?,
        )
        .await?;
        send.finish()?;
        linger(&mut send, &connection).await;
        return Ok(());
    }
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce)
        .map_err(|error| anyhow::anyhow!("OS randomness failed: {error}"))?;
    codec::write_frame(
        &mut send,
        &codec::encode(&Message::Challenge { nonce, listing })?,
    )
    .await?;
    let hello: Hello =
        tokio::time::timeout_at(deadline, codec::read_small_request(&mut receive)).await??;
    let principal = match verify_identity(&hello, &nonce, &server_fingerprint, require_identity) {
        Ok(principal) => principal,
        Err(error) => {
            let bytes = codec::encode(&Message::Rejected(error.to_string()))?;
            let _ = codec::write_frame(&mut send, &bytes).await;
            let _ = send.finish();
            linger(&mut send, &connection).await;
            return Ok(());
        }
    };
    let (out, mut output, queued) = outbox();
    let (answer, accepted) = oneshot::channel();
    if begin.purpose == Purpose::Lobby {
        events
            .send(Event::Arrive {
                hello,
                principal,
                connection: connection.clone(),
                out,
                answer,
            })
            .await?;
        let owner = match accepted.await? {
            Ok(owner) => owner,
            Err(refusal) => {
                codec::write_frame(&mut send, &codec::encode(&refusal)?).await?;
                send.finish()?;
                linger(&mut send, &connection).await;
                return Ok(());
            }
        };
        // An accepted player is bounded by the player limit, as a join is.
        drop(handshake);
        let generation = connection.stable_id();
        let write = async {
            while let Some(frame) = output.recv().await {
                // Only ready frames (chat, notices) go to a loading client.
                if let Frame::Ready(bytes) = frame {
                    write_timed(&mut send, &bytes).await?;
                    queued.fetch_sub(bytes.len(), Ordering::Relaxed);
                }
            }
            Result::<()>::Ok(())
        };
        let read = async {
            // A few lines a second is all chat needs; a flood is dropped
            // here rather than crowding the shared event queue.
            let mut window = (tokio::time::Instant::now(), 0_u32);
            loop {
                let request: LobbyRequest = codec::read_small_request(&mut receive).await?;
                let now = tokio::time::Instant::now();
                if now.duration_since(window.0) >= Duration::from_secs(1) {
                    window = (now, 0);
                }
                window.1 += 1;
                if window.1 > LOBBY_REQUESTS_PER_SECOND {
                    continue;
                }
                events
                    .send(Event::LobbyRequest {
                        owner,
                        generation,
                        request,
                    })
                    .await?;
            }
            #[allow(unreachable_code)]
            Result::<()>::Ok(())
        };
        let datagrams = async {
            let mut admission = VoiceAdmission::new();
            loop {
                let bytes = connection.read_datagram().await?;
                admission.receive(&bytes, owner, generation, &events);
            }
            #[allow(unreachable_code)]
            Result::<()>::Ok(())
        };
        tokio::select! {_ = write=>{},_ = read=>{},_ = datagrams=>{}}
        connection.close(0_u32.into(), b"Session ended");
        let _ = events.send(Event::LobbyLost { owner, generation }).await;
        return Ok(());
    }
    let bulk = Arc::new(AtomicBool::new(false));
    events
        .send(Event::Join {
            hello,
            principal,
            connection: connection.clone(),
            out,
            bulk: bulk.clone(),
            answer,
        })
        .await?;
    let owner = match accepted.await? {
        Ok(owner) => owner,
        Err(refusal) => {
            codec::write_frame(&mut send, &codec::encode(&refusal)?).await?;
            send.finish()?;
            linger(&mut send, &connection).await;
            return Ok(());
        }
    };
    // Admitted players are bounded by the player limit, not handshake slots.
    drop(handshake);
    let generation = connection.stable_id();
    let own_budget = Arc::new(Semaphore::new(codec::PEER_REQUEST_BUDGET));
    let write = async {
        while let Some(frame) = output.recv().await {
            match frame {
                Frame::Ready(bytes) => {
                    write_timed(&mut send, &bytes).await?;
                    queued.fetch_sub(bytes.len(), Ordering::Relaxed);
                }
                Frame::Pending(mut ready) => {
                    let mut sent = 0;
                    loop {
                        let state = ready
                            .wait_for(|s| s.frames.len() > sent || s.done)
                            .await
                            .context("World transfer abandoned")?
                            .clone();
                        for bytes in &state.frames[sent..] {
                            write_timed(&mut send, bytes).await?;
                        }
                        sent = state.frames.len();
                        if let Some(error) = &state.error {
                            anyhow::bail!("World transfer failed: {error}");
                        }
                        if state.done {
                            break;
                        }
                    }
                }
            }
        }
        Result::<()>::Ok(())
    };
    let read = async {
        loop {
            let (mut request, permit) = codec::read_budgeted_request::<Request>(&mut receive, |length| {
                let bulk = bulk.load(Ordering::Relaxed);
                if length <= codec::PLAYER_MAX_REQUEST {
                    return Ok(codec::Admission {
                        budget: own_budget.clone(),
                        cost: length.max(codec::MIN_REQUEST_COST) as u32,
                        expanded: if bulk {
                            codec::MAX_BULK_DECODED
                        } else {
                            codec::PLAYER_MAX_REQUEST
                        },
                    });
                }
                if !bulk {
                    let reason = format!(
                        "A {length}-byte request exceeds the {}-byte player limit; only administrators may send bulk requests",
                        codec::PLAYER_MAX_REQUEST
                    );
                    connection.close(3_u32.into(), reason.as_bytes());
                    anyhow::bail!(reason);
                }
                Ok(codec::Admission {
                    budget: bulk_budget.clone(),
                    cost: length as u32,
                    expanded: codec::MAX_BULK_DECODED,
                })
            })
            .await?;
            // An uploaded build's bricks rejoin it here, off the authority loop.
            let request = tokio::task::spawn_blocking(move || {
                request.restore()?;
                anyhow::Ok(request)
            })
            .await??;
            events
                .send(Event::Command {
                    owner,
                    generation,
                    request,
                    _body_permit: permit,
                })
                .await?;
        }
        #[allow(unreachable_code)]
        Result::<()>::Ok(())
    };
    let datagrams = async {
        // Clients send at most one movement datagram per 120 Hz prediction
        // tick. Excess is dropped here so one flooding peer cannot crowd the
        // shared event queue that every other player's commands pass through.
        let mut allowance = MovementAllowance::new(tokio::time::Instant::now());
        let mut voice_admission = VoiceAdmission::new();
        loop {
            let bytes = connection.read_datagram().await?;
            if crate::voice::is_voice(&bytes) {
                voice_admission.receive(&bytes, owner, generation, &events);
                continue;
            }
            if !allowance.take(tokio::time::Instant::now()) {
                continue;
            }
            if let Ok(movement) = codec::decode_datagram::<Movement>(&bytes)
                && movement.validate().is_ok()
            {
                events
                    .send(Event::Move {
                        owner,
                        generation,
                        movement,
                    })
                    .await?;
            }
        }
        #[allow(unreachable_code)]
        Result::<()>::Ok(())
    };
    tokio::select! {_ = write=>{},_ = read=>{},_ = datagrams=>{}}
    connection.close(0_u32.into(), b"Session ended");
    let _ = events.send(Event::Lost { owner, generation }).await;
    Ok(())
}
/// Token bucket for one peer's movement datagrams: twice the prediction tick
/// rate sustained, with a burst for a stalled client's catch-up.
struct MovementAllowance {
    tokens: f64,
    at: tokio::time::Instant,
    rate: f64,
    burst: f64,
}
impl MovementAllowance {
    const RATE: f64 = 240.0;
    const BURST: f64 = 60.0;
    fn new(now: tokio::time::Instant) -> Self {
        Self::with(now, Self::RATE, Self::BURST)
    }
    /// The same bucket sized for a peer's voice frames.
    fn voice(now: tokio::time::Instant) -> Self {
        Self::with(
            now,
            crate::voice::UPSTREAM_RATE,
            crate::voice::UPSTREAM_BURST,
        )
    }
    fn with(now: tokio::time::Instant, rate: f64, burst: f64) -> Self {
        Self {
            tokens: burst,
            at: now,
            rate,
            burst,
        }
    }
    fn take(&mut self, now: tokio::time::Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}
/// One transport's bounded voice admission; loading confers no movement path.
struct VoiceAdmission {
    audio: MovementAllowance,
    activity: MovementAllowance,
    sequence: Option<(u16, std::time::Instant)>,
}
impl VoiceAdmission {
    fn new() -> Self {
        let now = tokio::time::Instant::now();
        Self {
            audio: MovementAllowance::voice(now),
            activity: MovementAllowance::with(now, 6.0, 3.0),
            sequence: None,
        }
    }
    fn receive(
        &mut self,
        bytes: &[u8],
        owner: OwnerId,
        generation: usize,
        events: &mpsc::Sender<Event>,
    ) {
        let now = std::time::Instant::now();
        if let Some((sequence, source_epoch, payload)) = crate::voice::decode_upstream(bytes) {
            let fresh = self.sequence.is_none_or(|(last, at)| {
                now.duration_since(at) > Duration::from_secs(2)
                    || crate::voice::newer(last, sequence)
            });
            if fresh && self.audio.take(tokio::time::Instant::now()) {
                self.sequence = Some((sequence, now));
                let _ = events.try_send(Event::Voice {
                    owner,
                    generation,
                    sequence,
                    source_epoch,
                    payload: payload.to_vec(),
                    received: now,
                });
            }
        } else if let Some((active, source_epoch)) = crate::voice::decode_upstream_activity(bytes)
            && self.activity.take(tokio::time::Instant::now())
        {
            let _ = events.try_send(Event::VoiceActivity {
                owner,
                generation,
                source_epoch,
                active,
            });
        }
    }
}
/// A borrowed view of accepted human transports; no per-audio-packet map allocation.
#[derive(Clone, Copy)]
struct VoicePeers<'a> {
    peers: &'a BTreeMap<OwnerId, Peer>,
    lobbies: &'a BTreeMap<OwnerId, Lobby>,
}
impl VoicePeers<'_> {
    fn iter(&self) -> impl Iterator<Item = (&OwnerId, &Peer)> {
        self.peers.iter().chain(
            self.lobbies
                .iter()
                .filter(|(id, _)| !self.peers.contains_key(id))
                .map(|(id, lobby)| (id, &lobby.peer)),
        )
    }
    fn get(&self, id: &OwnerId) -> Option<&Peer> {
        self.peers
            .get(id)
            .or_else(|| self.lobbies.get(id).map(|l| &l.peer))
    }
    fn contains_key(&self, id: &OwnerId) -> bool {
        self.get(id).is_some()
    }
}
/// Requests a loading client may send in one second; more are dropped.
const LOBBY_REQUESTS_PER_SECOND: u32 = 8;
/// A connection accepted while its player still loads ([`Purpose::Lobby`]).
struct Lobby {
    peer: Peer,
    /// [`token_key`] of the ticket its game join presents.
    ticket: [u8; 32],
    principal: Option<Principal>,
    shown_talking: Option<Vec<String>>,
    shown_players: Option<Vec<bri_sim::session::ConnectedPlayer>>,
}
/// Unauthenticated connections (QUIC handshake through Welcome) may take at
/// most this long in total.
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);
/// Connections still joining, across all sources.
const MAX_HANDSHAKES: usize = 64;
/// Connections still joining from one address. Enough for a LAN party behind
/// one router joining at once, too few for one source to fill the host.
const MAX_HANDSHAKES_PER_ADDRESS: usize = 8;
/// Package download connections, in total and from one address.
const MAX_DOWNLOADS: usize = 16;
const MAX_DOWNLOADS_PER_ADDRESS: usize = 2;
/// A global and a per-address bound on one kind of connection: those that
/// have not joined yet, or package downloads. Joined players are bounded by
/// the player limit.
#[derive(Clone)]
struct HandshakeGate {
    pending: Arc<Mutex<BTreeMap<IpAddr, usize>>>,
    total_limit: usize,
    address_limit: usize,
}
impl Default for HandshakeGate {
    fn default() -> Self {
        Self::new(MAX_HANDSHAKES, MAX_HANDSHAKES_PER_ADDRESS)
    }
}
/// One pending connection's share of the gate, returned when dropped.
struct HandshakeSlot {
    gate: HandshakeGate,
    address: IpAddr,
}
impl HandshakeGate {
    fn new(total_limit: usize, address_limit: usize) -> Self {
        Self {
            pending: Arc::default(),
            total_limit,
            address_limit,
        }
    }
    fn admit(&self, address: IpAddr) -> Option<HandshakeSlot> {
        let mut pending = self.pending.lock().ok()?;
        let total: usize = pending.values().sum();
        let from = pending.entry(address).or_default();
        if total >= self.total_limit || *from >= self.address_limit {
            if *from == 0 {
                pending.remove(&address);
            }
            return None;
        }
        *from += 1;
        Some(HandshakeSlot {
            gate: self.clone(),
            address,
        })
    }
    fn total(&self) -> usize {
        self.pending.lock().map_or(0, |p| p.values().sum())
    }
}
impl Drop for HandshakeSlot {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.gate.pending.lock()
            && let Some(count) = pending.get_mut(&self.address)
        {
            *count -= 1;
            if *count == 0 {
                pending.remove(&self.address);
            }
        }
    }
}
/// A peer that stops reading for 10 s is gone.
async fn write_timed(send: &mut quinn::SendStream, bytes: &[u8]) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), codec::write_frame(send, bytes)).await?
}
fn verify_identity(
    hello: &Hello,
    nonce: &[u8; 32],
    server_fingerprint: &[u8; 32],
    require_identity: bool,
) -> Result<Option<Principal>> {
    hello.validate_bounds()?;
    let Some(proof) = &hello.identity else {
        ensure!(
            !require_identity,
            "This server requires persistent client identity proof"
        );
        return Ok(None);
    };
    let transcript = identity_transcript(hello, nonce, server_fingerprint)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &proof.public_key)
        .verify(&transcript, &proof.signature)
        .map_err(|_| anyhow::anyhow!("Client identity proof failed"))?;
    let principal = Principal(Sha256::digest(proof.public_key).into());
    ensure!(principal.0 != [0; 32], "Invalid client principal");
    Ok(Some(principal))
}
fn token_key(token: &ResumeToken) -> [u8; 32] {
    Sha256::digest(token.0).into()
}
/// A server-issued resume capability. The host bit stays bound to the ticket
/// so a reconnect cannot claim a role through its Hello payload.
#[derive(Clone, Copy)]
struct Ticket {
    owner: OwnerId,
    host: bool,
    principal: Option<Principal>,
    issued: u64,
}
/// Bounded resume tickets. A full table forgets the least recently issued
/// ticket of a disconnected player (who then joins fresh) instead of
/// refusing every new player for the rest of the host's life.
#[derive(Default)]
struct Tickets {
    entries: BTreeMap<[u8; 32], Ticket>,
    issued: u64,
}
impl Tickets {
    const CAPACITY: usize = 4096;
    fn get(&self, key: &[u8; 32]) -> Option<Ticket> {
        self.entries.get(key).copied()
    }
    fn insert(
        &mut self,
        key: [u8; 32],
        mut ticket: Ticket,
        connected: impl Fn(OwnerId) -> bool,
    ) -> Result<()> {
        if !self.entries.contains_key(&key) && self.entries.len() >= Self::CAPACITY {
            let stale = self
                .entries
                .iter()
                .filter(|(_, t)| !connected(t.owner))
                .min_by_key(|(_, t)| t.issued)
                .map(|(key, _)| *key)
                .context("Server identity capacity reached")?;
            self.entries.remove(&stale);
        }
        self.issued += 1;
        ticket.issued = self.issued;
        self.entries.insert(key, ticket);
        Ok(())
    }
}
/// Views sent to each client, and the package state revision and set of
/// players they were built from; nothing is rebuilt while both hold.
#[derive(Default)]
struct PackageViews {
    sent: BTreeMap<OwnerId, bri_sim::session::PackageStateView>,
    built: Option<(u64, Vec<OwnerId>)>,
}
/// Send each client its view of package state when it changed: keys visible
/// to everyone plus its own owner-visible keys, never another player's.
fn send_package_views(
    session: &Session,
    peers: &BTreeMap<OwnerId, Peer>,
    views: &mut PackageViews,
) {
    let built = Some((
        session.package_state_revision(),
        peers.keys().copied().collect::<Vec<_>>(),
    ));
    if views.built == built {
        return;
    }
    views.built = built;
    let sent = &mut views.sent;
    for (owner, peer) in peers {
        let view = session.package_state_for(*owner);
        if sent.get(owner) != Some(&view) {
            peer.send_message(Kind::Package, &Message::PackageState(view.clone()));
            sent.insert(*owner, view);
        }
    }
}

struct SentVoiceRoutes {
    metadata: crate::voice::Metadata,
    table: crate::voice::RouteTable,
    conversations: BTreeMap<OwnerId, Option<bri_sim::session::VoiceConversation>>,
}
struct VoiceSource {
    epoch: u64,
    audience: BTreeMap<OwnerId, Option<bri_sim::session::VoiceConversation>>,
}
#[derive(Default)]
struct VoiceRouting {
    sources: BTreeMap<OwnerId, VoiceSource>,
    sent: BTreeMap<OwnerId, SentVoiceRoutes>,
    context: BTreeMap<OwnerId, (usize, bri_sim::session::VoiceContext)>,
    refreshed: Option<std::time::Instant>,
    muted: std::collections::BTreeSet<OwnerId>,
    next_revision: u64,
}
impl VoiceRouting {
    fn accepts_source(&self, session: &Session, owner: OwnerId, epoch: u64) -> bool {
        epoch > 0
            && self.sources.get(&owner).is_some_and(|s| s.epoch == epoch)
            && self.current_context(session, owner)
    }
    fn current_context(&self, session: &Session, owner: OwnerId) -> bool {
        self.context.get(&owner).is_some_and(|(_, old)| {
            let current = session.voice_context(owner);
            old.game == current.game && old.team == current.team
        })
    }
    fn refresh(&mut self, session: &mut Session, peers: VoicePeers<'_>, now: std::time::Instant) {
        let context: BTreeMap<_, _> = peers
            .iter()
            .map(|(id, peer)| (*id, (peer.generation, session.voice_context(*id))))
            .collect();
        if self.context == context
            && self.muted == *session.voice_mute_set()
            && self
                .refreshed
                .is_some_and(|at| now.duration_since(at) < Duration::from_millis(200))
        {
            return;
        }
        // Life changes refresh policy, but an unchanged allowed Global route
        // remains the same conversation. Membership/transport changes do not.
        let unchanged: std::collections::BTreeSet<_> = context
            .iter()
            .filter_map(|(id, (generation, current))| {
                let (old_generation, old) = self.context.get(id)?;
                (*generation == *old_generation
                    && current.game == old.game
                    && current.team == old.team)
                    .then_some(*id)
            })
            .collect();
        self.context = context;
        self.muted = session.voice_mute_set().clone();
        self.refreshed = Some(now);
        let owners: Vec<_> = peers.iter().map(|(id, _)| *id).collect();
        let mut routes = session.voice_selections(&owners);
        // Capture scopes use policy-eligible conversations BEFORE moving
        // distance filtering. Walking through proximity range must not rotate
        // the capture clock or codec. Provider keys and participant authority
        // changes do rotate it, even if the sender hears no inbound routes.
        let mut audiences: BTreeMap<
            OwnerId,
            BTreeMap<OwnerId, Option<bri_sim::session::VoiceConversation>>,
        > = BTreeMap::new();
        if session.voice_chat() {
            for (listener, selected) in &routes {
                for (speaker, selection) in selected {
                    if !session.is_voice_muted(*speaker) {
                        audiences
                            .entry(*speaker)
                            .or_default()
                            .insert(*listener, selection.conversation.clone());
                    }
                }
            }
        }
        let old_sources = std::mem::take(&mut self.sources);
        for (speaker, audience) in audiences {
            let epoch = old_sources
                .get(&speaker)
                .filter(|old| {
                    old.audience == audience
                        && unchanged.contains(&speaker)
                        && audience.keys().all(|id| unchanged.contains(id))
                })
                .map(|old| old.epoch)
                .unwrap_or_else(|| {
                    self.next_revision += 1;
                    self.next_revision
                });
            self.sources
                .insert(speaker, VoiceSource { epoch, audience });
        }
        self.sent.retain(|id, _| peers.contains_key(id));
        for (id, peer) in peers.iter() {
            let mut current = routes.remove(id).unwrap_or_default();
            current.retain(|speaker, selection| {
                let route = &selection.playback;
                !session.is_voice_muted(*speaker)
                    && (!route.spatial
                        || session
                            .voice_origin(*speaker)
                            .zip(session.viewpoint(*id))
                            .is_some_and(|(from, to)| crate::voice::audible(from, to, route.range)))
            });
            let old = self.sent.get(id);
            let metadata = crate::voice::Metadata {
                source_epoch: self.sources.get(id).map_or(0, |s| s.epoch),
                enabled: session.voice_chat(),
                muted: session.voice_mute_set().clone(),
                conversation: session
                    .connection_conversation(*id)
                    .map(|(game, title)| crate::voice::Conversation { game, title }),
            };
            // A host without voice has no routing state to announce. Keep
            // revocation messages when a previously active table is cleared.
            if current.is_empty() && old.is_none() && !metadata.enabled {
                self.next_revision += 1;
                let table = crate::voice::RouteTable::default();
                peer.voice.send_replace(crate::voice::Control {
                    revision: self.next_revision,
                    routes: table.clone(),
                    metadata: metadata.clone(),
                });
                self.sent.insert(
                    *id,
                    SentVoiceRoutes {
                        table,
                        metadata,
                        conversations: BTreeMap::new(),
                    },
                );
                continue;
            }
            if unchanged.contains(id)
                && old.is_some_and(|sent| {
                    sent.table.routes.len() == current.len()
                        && current.iter().all(|(speaker, selection)| {
                            unchanged.contains(speaker)
                                && sent.conversations.get(speaker) == Some(&selection.conversation)
                                && sent
                                    .table
                                    .routes
                                    .get(speaker)
                                    .is_some_and(|r| r.playback == selection.playback)
                        })
                })
            {
                if old.is_some_and(|s| s.metadata == metadata) {
                    continue;
                }
                self.next_revision += 1;
                peer.voice.send_replace(crate::voice::Control {
                    revision: self.next_revision,
                    routes: old.expect("same routes have prior state").table.clone(),
                    metadata: metadata.clone(),
                });
                self.sent
                    .get_mut(id)
                    .expect("same routes have prior state")
                    .metadata = metadata;
                continue;
            }
            let mut routed = BTreeMap::new();
            let mut conversations = BTreeMap::new();
            for (speaker, selection) in current {
                let generation = if let Some(route) = old
                    .filter(|sent| {
                        unchanged.contains(id)
                            && unchanged.contains(&speaker)
                            && sent.conversations.get(&speaker) == Some(&selection.conversation)
                    })
                    .and_then(|sent| sent.table.routes.get(&speaker))
                    .filter(|r| r.playback == selection.playback)
                {
                    route.generation
                } else {
                    self.next_revision += 1;
                    self.next_revision
                };
                conversations.insert(speaker, selection.conversation);
                routed.insert(
                    speaker,
                    crate::voice::RouteState {
                        generation,
                        playback: selection.playback,
                    },
                );
            }
            self.next_revision += 1;
            let table = crate::voice::RouteTable {
                revision: self.next_revision,
                routes: routed,
            };
            self.next_revision += 1;
            peer.voice.send_replace(crate::voice::Control {
                revision: self.next_revision,
                routes: table.clone(),
                metadata: metadata.clone(),
            });
            self.sent.insert(
                *id,
                SentVoiceRoutes {
                    metadata,
                    table,
                    conversations,
                },
            );
        }
    }
}

/// Relay one voice frame to every other player within earshot of the speaker.
/// The host's own view of where players stand decides who hears, and is
/// stamped on the frame: a client cannot place its voice anywhere else.
fn relay_voice(
    routing: &VoiceRouting,
    session: &Session,
    peers: VoicePeers<'_>,
    traffic: &Traffic,
    speaker: OwnerId,
    sequence: u16,
    payload: &[u8],
) {
    // An admin muted this player's voice: nobody hears it.
    if session.is_voice_muted(speaker) {
        return;
    }
    let from = session.voice_origin(speaker);

    for (owner, peer) in peers.iter() {
        if *owner == speaker || !routing.current_context(session, *owner) {
            continue;
        }
        let Some(table) = routing.sent.get(owner) else {
            continue;
        };
        let Some(route) = table.table.routes.get(&speaker) else {
            continue;
        };
        let position = if route.spatial {
            let Some(position) = from else {
                continue;
            };
            Some(position)
        } else {
            None
        };
        let bytes =
            crate::voice::encode_routed(speaker, position, sequence, payload, route.generation);
        if (!route.spatial
            || from
                .zip(session.viewpoint(*owner))
                .is_some_and(|(from, at)| crate::voice::audible(from, at, route.range)))
            && peer.connection.datagram_send_buffer_space() >= bytes.len() + 8 * 1024
            && peer.connection.send_datagram(bytes.clone().into()).is_ok()
        {
            traffic.add(Kind::Voice, bytes.len(), 1);
        }
    }
}
/// Relay speech activity only to listeners with an eligible audible route.
fn relay_voice_activity(
    routing: &VoiceRouting,
    session: &Session,
    peers: VoicePeers<'_>,
    traffic: &Traffic,
    speaker: OwnerId,
    active: bool,
) {
    for (owner, peer) in peers.iter() {
        let revision = routing
            .sent
            .get(owner)
            .and_then(|t| t.table.routes.get(&speaker))
            .map_or(0, |r| r.generation);
        let bytes = crate::voice::encode_routed_activity(speaker, active, revision);
        if *owner != speaker
            && routing.current_context(session, *owner)
            && routing
                .sent
                .get(owner)
                .is_some_and(|t| t.table.routes.contains_key(&speaker))
            && peer.connection.send_datagram(bytes.clone().into()).is_ok()
        {
            traffic.add(Kind::Voice, bytes.len(), 1);
        }
    }
}

/// Encode each state item once, then pack what each peer should get into as
/// few datagrams as fit.
fn send_state(
    peers: &BTreeMap<OwnerId, Peer>,
    traffic: &Traffic,
    items: Vec<(Datagram, crate::stream::Audience)>,
) {
    let encoded: Vec<_> = items
        .into_iter()
        .filter_map(|(item, audience)| {
            let kind = match item {
                Datagram::Pose(_) | Datagram::Remote(_) => Kind::Pose,
                Datagram::Vehicle(_) | Datagram::VehicleView(_) => Kind::Vehicle,
                Datagram::Orb(_) => Kind::Orb,
            };
            match codec::encode_datagram_item(&item) {
                Ok(bytes) => Some((kind, audience, bytes)),
                Err(error) => {
                    eprintln!("Server dropped a state datagram: {error:#}");
                    None
                }
            }
        })
        .collect();
    for (owner, peer) in peers {
        let mine = encoded
            .iter()
            .filter(|(_, audience, _)| audience.includes(*owner));
        for (kind, _, bytes) in mine.clone() {
            traffic.add(*kind, bytes.len(), 1);
        }
        for datagram in codec::pack_datagrams(mine.map(|(_, _, bytes)| bytes.as_slice())) {
            let _ = peer.connection.send_datagram(datagram.into());
        }
    }
}
fn broadcast_admin_snapshots(session: &Session, peers: &BTreeMap<OwnerId, Peer>) {
    for (owner, peer) in peers {
        peer.bulk
            .store(session.is_administrator(*owner), Ordering::Relaxed);
        match session.admin_state(*owner) {
            Ok(snapshot) => peer.send_message(Kind::Admin, &Message::AdminSnapshot(snapshot)),
            Err(error) => {
                eprintln!("Server could not build an admin snapshot: {error:#}");
                peer.connection
                    .close(2_u32.into(), b"Administration state unavailable");
            }
        }
    }
}
/// Let go the players the session asked to disconnect (kicks, bans, a map
/// that could not place them), telling each why.
/// The event runtime's notes (loop warnings, budgets reached, rows it had
/// to retain or reject) for the host's log: the first few of every ten
/// seconds, then a count, so a looping build cannot flood it.
#[derive(Default)]
struct EventNotes {
    window: Option<std::time::Instant>,
    logged: u32,
    suppressed: u64,
    /// Event phases over `EVENT_WATCHDOG` this window, logged once as it ends.
    slow: Option<bri_sim::session::SlowEventTicks>,
}
impl EventNotes {
    const PER_WINDOW: u32 = 8;
    const WINDOW: Duration = Duration::from_secs(10);
    fn log(
        &mut self,
        now: std::time::Instant,
        notes: Vec<String>,
        slow: Option<bri_sim::session::SlowEventTicks>,
    ) {
        if let Some(slow) = slow {
            let seen = self.slow.get_or_insert_with(Default::default);
            seen.count += slow.count;
            if seen.worst.elapsed_us < slow.worst.elapsed_us {
                seen.worst = slow.worst;
            }
        }
        if self
            .window
            .is_none_or(|at| now.duration_since(at) >= Self::WINDOW)
        {
            if self.suppressed > 0 {
                eprintln!(
                    "Events: {} more notes in the last 10 s were not logged",
                    self.suppressed
                );
            }
            if let Some(slow) = self.slow.take() {
                let w = &slow.worst;
                eprintln!(
                    "Events: {} ticks' event work ran over {} ms in the last 10 s; slowest {} us for {} rows (cost {}, {} waiting)",
                    slow.count,
                    bri_sim::session::EVENT_WATCHDOG.as_millis(),
                    w.elapsed_us,
                    w.steps,
                    w.cost,
                    w.pending
                );
            }
            *self = Self {
                window: Some(now),
                ..Self::default()
            };
        }
        for note in notes {
            if self.logged < Self::PER_WINDOW {
                eprintln!("Events: {note}");
                self.logged += 1;
            } else {
                self.suppressed += 1;
            }
        }
    }
}
/// Keep `new` Add-On problems for the game to take, the newest
/// [`MAX_HELD_PROBLEMS`] when it has not taken them for a while.
fn hold_package_problems(
    held: &Mutex<Vec<bri_package::diag::Diagnostic>>,
    new: Vec<bri_package::diag::Diagnostic>,
) {
    if new.is_empty() {
        return;
    }
    let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
    held.extend(new);
    let over = held.len().saturating_sub(MAX_HELD_PROBLEMS);
    held.drain(..over);
}
fn close_admin_disconnects(
    session: &mut Session,
    recorder: &mut Recorder,
    peers: &mut BTreeMap<OwnerId, Peer>,
    lobbies: &mut BTreeMap<OwnerId, Lobby>,
) {
    for target in recorder.take_admin_disconnects(session) {
        let message = recorder.take_admin_disconnect_message(session, target);
        if let Some(target_peer) = peers
            .remove(&target)
            .or_else(|| lobbies.remove(&target).map(|l| l.peer))
        {
            // The close frame must fit one packet; messages stay short.
            target_peer.connection.close(
                0_u32.into(),
                &message.as_bytes()[..message.floor_char_boundary(400)],
            );
            let _ = recorder.disconnect(session, target);
        }
    }
}

/// A bug (a panic) in one request, join or tick costs that request, join or
/// tick, not the game for everyone: the host answers the request with an
/// error, logs it (the crash hook also writes a report with its backtrace)
/// and keeps serving. A host that keeps panicking is broken, not unlucky, so
/// past [`PanicFuse::LIMIT`] faults in [`PanicFuse::WINDOW`] it stops with
/// the real error. Its final world is still in the report
/// ([`ServerHandle::finish`]) and in its recovery snapshot.
#[derive(Default)]
struct PanicFuse {
    recent: std::collections::VecDeque<std::time::Instant>,
    total: u64,
}
impl PanicFuse {
    const LIMIT: usize = 8;
    const WINDOW: Duration = Duration::from_secs(60);
    /// `Ok(Ok(value))` normally, `Ok(Err(fault))` when `work` panicked, and
    /// `Err` once the fuse has blown.
    fn guard<T>(
        &mut self,
        what: &str,
        work: impl FnOnce() -> T,
    ) -> Result<std::result::Result<T, String>> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
            Ok(value) => Ok(Ok(value)),
            Err(panic) => {
                let message = panic_message(&*panic);
                let now = std::time::Instant::now();
                self.total += 1;
                self.recent.push_back(now);
                while self
                    .recent
                    .front()
                    .is_some_and(|at| now.duration_since(*at) > Self::WINDOW)
                {
                    self.recent.pop_front();
                }
                eprintln!("Host fault {} in {what}: {message}", self.total);
                anyhow::ensure!(
                    self.recent.len() <= Self::LIMIT,
                    "The host kept failing ({} faults in a minute); last, in {what}: {message}",
                    self.recent.len()
                );
                Ok(Err(format!(
                    "The host hit an internal error in {what}; it was logged"
                )))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run(
    players: Arc<std::sync::atomic::AtomicU32>,
    perf: Arc<Mutex<ServerPerf>>,
    package_problems: Arc<Mutex<Vec<bri_package::diag::Diagnostic>>>,
    traffic: Arc<Traffic>,
    listing: Arc<std::sync::Mutex<Listing>>,
    endpoint: Endpoint,
    mut session: Session,
    options: ServerOptions,
    max_players: usize,
    host_key: [u8; 32],
    server_fingerprint: [u8; 32],
    require_identity: bool,
    mut admin_store: Option<AdminStore>,
    mut stop: oneshot::Receiver<()>,
    mut recovery: mpsc::Receiver<crate::recovery::Recovery>,
    step: fn(&mut Session) -> Result<()>,
    mut recorder: Recorder,
) -> ServerReport {
    // The tick and pose sends wake on a 1 ms clock while hosting.
    let _timers = crate::timer_resolution::Guard::acquire();
    let (events, mut incoming) = mpsc::channel(256);
    let handshakes = HandshakeGate::default();
    let downloads = HandshakeGate::new(MAX_DOWNLOADS, MAX_DOWNLOADS_PER_ADDRESS);
    let shelf = options.packages.clone();
    let bulk_budget = Arc::new(Semaphore::new(codec::BULK_REQUEST_BUDGET));
    let mut tasks = tokio::task::JoinSet::new();
    let mut peers = BTreeMap::<OwnerId, Peer>::new();
    // Speech activity is broadcast independently of the proximity audio
    // range so name tags and the talking pose can stay visible at a distance.
    let mut voice_active = BTreeMap::<OwnerId, std::time::Instant>::new();
    // Players accepted and still loading: chat only, until their game join.
    let mut lobbies = BTreeMap::<OwnerId, Lobby>::new();
    // Resume tokens are server-issued capabilities. Retain the host bit bound to
    // the ticket so a reconnect cannot claim a role through its Hello payload.
    let mut tickets = Tickets::default();
    let mut cursor = 0_u64;
    // Recent updates' brick changes, for players resuming over the bricks
    // they kept through a network drop.
    let mut backlog = crate::backlog::Backlog::new(cursor);
    let mut names = BTreeMap::new();
    let mut loading = BTreeMap::new();
    let mut avatars = BTreeMap::new();
    let mut tools = BTreeMap::new();
    let mut weapons = crate::stream::WeaponStream::default();
    weapons.reset(
        session.weapon_view(),
        session.simulation().state().tick,
        session.projectile_falls(),
    );
    let mut palette = session.simulation().state().palette.clone();
    let mut vitals = BTreeMap::new();
    let mut entities: BTreeMap<u64, _> = session
        .package_entities()
        .into_iter()
        .map(|e| (e.id, e))
        .collect();
    // Entities players who joined since the last update were handed.
    let mut joined_entities: Vec<Vec<bri_sim::session::EntityInfo>> = Vec::new();
    // What each client last received of package state (per viewer).
    let mut package_views = PackageViews::default();
    let mut minigames = Vec::new();
    let mut vehicles = Vec::new();
    let mut time_scale = session.time_scale();
    let mut voice_muted = session.voice_mute_set().clone();
    let mut voice_routing = VoiceRouting::default();
    let mut broken_shapes = session.broken_shapes();
    let mut targets = session.tutorial_targets();
    let mut map_lights = session.map_light_rules();
    let mut map_movers = session.map_mover_states();
    let mut world_shapes = (session.world_shapes_revision(), session.world_shapes());
    let mut environment = session.environment();
    let mut tuned_revision = session.tuned_revision();
    let mut weapon_settings = session.weapon_settings().clone();
    let mut last_chat = 0;
    let mut state_stream = crate::stream::StateStream::default();
    let mut sent_dropped_cues = session.dropped_cues();
    let mut step_errors = 0_u64;
    // Event explosions/projectiles refused over the per-tick limits, logged
    // at most every ten seconds so a runaway loop cannot flood the log.
    let mut event_overload = (0_u64, None::<std::time::Instant>);
    let mut event_notes = EventNotes::default();
    let mut spawn_points = options.spawn_points.clone();
    // A map Change Map loaded: who asked, which map, and its session with
    // the Add-On state it was set up with.
    let (map_tx, mut map_rx) =
        mpsc::channel::<(OwnerId, String, Result<(Session, Option<Vec<u8>>)>)>(1);
    let mut joins = 0;
    let mut resumes = 0;
    let mut kept_resumes = 0;
    let mut commands = 0;
    let mut rejected = 0;
    let mut ticker = tokio::time::interval(Duration::from_secs_f64(1.0 / 120.0));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut clock = crate::tick_clock::TickClock::default();
    let mut recorded_dropped = 0_u64;
    let mut previous = std::time::Instant::now();
    let mut perf_window = PerfWindow::default();
    let mut fuse = PanicFuse::default();
    let mut keeper = None::<crate::recovery::Keeper>;
    // A panic outside the guarded work ends the loop like an error does:
    // the session, owned out here, is still saved.
    let outcome:std::thread::Result<Result<()>>=CatchUnwind(Box::pin(async {loop {tokio::select!{
        _=&mut stop=>break,
        Some(slot)=recovery.recv()=>keeper=Some(crate::recovery::Keeper::new(slot,&session)),
        accepted=endpoint.accept()=>{
            // A closed endpoint (its driver dropped with the runtime) answers
            // `None` at once, every time, and never yields: looping on it held
            // a worker thread forever and hung the runtime's shutdown.
            if accepted.is_none(){break;}
            if let Some(accepted)=accepted {
                // Under load, make a source prove its address (a stateless
                // Retry round trip) before it may hold a pending slot, so
                // spoofed addresses cannot fill the per-address bounds.
                if !accepted.remote_address_validated() && accepted.may_retry() && handshakes.total()>=MAX_HANDSHAKES/2 {let _=accepted.retry();}
                else if let Some(slot)=handshakes.admit(accepted.remote_address().ip()){let events=events.clone();let bulk_budget=bulk_budget.clone();let downloads=(shelf.clone(),downloads.clone());let listing=current_listing(&listing,&players);tasks.spawn(async move{let deadline=tokio::time::Instant::now()+HANDSHAKE_DEADLINE;if let Ok(Ok(connection))=tokio::time::timeout_at(deadline,accepted).await {let _=connection_task(connection,events,bulk_budget,slot,deadline,server_fingerprint,require_identity,downloads,listing).await;}});}
                else{accepted.refuse();}
            }
        },
        Some(_)=tasks.join_next(),if !tasks.is_empty()=>{},
        Some((admin,map,loaded))=map_rx.recv()=>{
            match loaded {
                Ok((new,package_save))=>{
                    if let Some(host)=&options.map_loader{host.outgoing(&session);}
                    recorder.map_changed(&mut session,new,admin,&map,package_save)?;
                    // Preserve sent tables until refresh can explicitly revoke old grants,
                    // including for loading clients when the next map has no voice policy.
                    voice_routing.context.clear(); voice_routing.refreshed=None; voice_active.clear();
                    // Players the new map could not place are let go with the reason.
                    close_admin_disconnects(&mut session,&mut recorder,&mut peers,&mut lobbies);
                    if let Ok(mut listing)=listing.lock(){listing.map=session.simulation().state().map_id.clone();}
                    spawn_points=session.spawn_points().to_vec();
                    names=session.names();loading=session.arrivals();avatars=session.avatars();tools=session.tool_inventories();weapons.reset(session.weapon_view(),session.simulation().state().tick,session.projectile_falls());
                    palette=session.simulation().state().palette.clone();vitals=session.vitals();minigames=session.minigame_views();vehicles=session.vehicle_infos();broken_shapes=session.broken_shapes();targets=session.tutorial_targets();map_lights=session.map_light_rules();map_movers=session.map_mover_states();world_shapes=(session.world_shapes_revision(),session.world_shapes());environment=session.environment();tuned_revision=session.tuned_revision();weapon_settings=session.weapon_settings().clone();entities=session.package_entities().into_iter().map(|e|(e.id,e)).collect();joined_entities.clear();
                    backlog.reset(cursor);
                    let (checkpoint,bricks)=Checkpoint::from_session(&session,cursor);
                    let transfer=encode_transfer(WorldTransfer{head:Message::MapChanged(checkpoint),bricks,focus:None},traffic.clone(),peers.len());
                    for peer in peers.values(){peer.send(transfer.clone());}
                    package_views = PackageViews::default();send_package_views(&session,&peers,&mut package_views);
                    broadcast_admin_snapshots(&session,&peers);
                }
                Err(error)=>recorder.map_change_failed(&mut session,admin,&format!("{error:#}")),
            }
        },
        Some(event)=incoming.recv()=>{match event {
            Event::Join{hello,principal,connection,out,bulk,answer}=>{
                let join:Result<OwnerId>= match fuse.guard("a join",||(||{
                    ensure!(hello.version==VERSION,"Incompatible protocol version");let differences=check_packages(&options.environment,&hello.packages,hello.accept_differences)?;
                    let arriving=hello.arrival.as_ref().map(token_key);
                    // A loading player already holds their place.
                    ensure!(arriving.is_some()||peers.len()+lobbies.len()<max_players,"Server is full");
                    let supplied_host=if let Some(host)=&hello.host {ensure!(token_key(host)==host_key,"Invalid host credential");true}else{false};
                    let (owner,token,kept)=if let Some(ticket)=arriving {
                        // The player this host announced as connected has the
                        // map and the Add-Ons: they spawn now.
                        let owner=lobbies.iter().find(|(_,l)|l.ticket==ticket).map(|(o,_)|*o).context("This join's loading connection has ended")?;
                        ensure!(lobbies.get(&owner).is_some_and(|l|l.principal==principal),"Join identity does not match its loading connection");
                        let mut error=None;let mut found=false;for spawn in &spawn_points {match recorder.enter_arrival(&mut session,owner,*spawn){Ok(())=>{found=true;break},Err(e)=>error=Some(e)}}ensure!(found,"{}",error.context("No spawn points")?);
                        let mut bytes=[0;32];getrandom::fill(&mut bytes).map_err(|e|anyhow::anyhow!("OS randomness failed: {e}"))?;let token=ResumeToken(bytes);
                        if let Some(lobby)=lobbies.remove(&owner){lobby.peer.connection.close(0_u32.into(),b"Joined");}
                        if let Err(error)=tickets.insert(token_key(&token),Ticket{owner,host:supplied_host,principal,issued:0},|o|peers.contains_key(&o)){let _=recorder.disconnect(&mut session,owner);return Err(error)}
                        joins+=1;(owner,token,None)
                    }else if let Some(token)=hello.resume {
                        let Ticket{owner,host:ticket_host,principal:ticket_principal,..}=tickets.get(&token_key(&token)).context("Invalid resume credential")?;
                        ensure!(ticket_principal==principal,"Resume identity does not match authenticated ticket");
                        // The ticket's own connection is still here: the player's
                        // network dropped and came back before the host timed it out.
                        // Its ticket and identity prove it is them, so the new
                        // connection replaces the stale one and keeps their number.
                        if let Some(stale)=peers.remove(&owner){stale.connection.close(0_u32.into(),b"Replaced by a new connection");package_views.sent.remove(&owner);let _=recorder.disconnect(&mut session,owner);}
                        let administrator=ticket_host || supplied_host;
                        let mut error=None;let mut found=false;for spawn in &spawn_points {match recorder.resume_verified(&mut session,owner,*spawn,administrator,principal){Ok(())=>{found=true;break},Err(e)=>error=Some(e)}}ensure!(found,"{}",error.context("No spawn points")?);
                        tickets.insert(token_key(&token),Ticket{owner,host:administrator,principal,issued:0},|o|peers.contains_key(&o))?;
                        // The bricks they kept are current to a cursor the
                        // backlog still reaches: they get only the changes since.
                        let kept=hello.kept.as_ref().filter(|k|k.map_id==session.simulation().state().map_id).and_then(|k|backlog.changes_since(k.cursor,cursor));
                        if kept.is_some(){kept_resumes+=1;}
                        resumes+=1;(owner,token,kept)
                    }else{
                        let mut bytes=[0;32];getrandom::fill(&mut bytes).map_err(|e|anyhow::anyhow!("OS randomness failed: {e}"))?;let token=ResumeToken(bytes);
                        let administrator=supplied_host;
                        let mut owner=None;let mut error=None;for spawn in &spawn_points {match recorder.join_verified(&mut session,hello.name.clone(),*spawn,administrator,principal){Ok(id)=>{owner=Some(id);break},Err(e)=>error=Some(e)}}
                        let owner=owner.ok_or_else(||error.unwrap_or_else(||anyhow::anyhow!("No spawn points")))?;
                        if let Err(error)=tickets.insert(token_key(&token),Ticket{owner,host:administrator,principal,issued:0},|o|peers.contains_key(&o)){let _=recorder.disconnect(&mut session,owner);return Err(error)}
                        joins+=1;(owner,token,None)
                    };
                    // `onConnectRequest` takes the clan tags with the name.
                    if let Err(error)=recorder.set_clan(&mut session,owner,&hello.clan){eprintln!("Player {owner}: clan tags not taken: {error:#}");}
                    if !differences.unavailable.is_empty(){recorder.private_chat(&mut session,owner,crate::client::unavailable_notice(&differences.unavailable));}
                    if !differences.cosmetic.is_empty(){recorder.private_chat(&mut session,owner,format!("Some presentation packages differ from the server's, so things may look or sound different: {}",bri_package::environment::describe(&differences.cosmetic)));}
                    // O(1) on the loop; the world is chunked and encoded off it.
                    let (mut checkpoint,bricks)=Checkpoint::from_session(&session,cursor);
                    let bricks=match kept {Some(changes)=>checkpoint.keep_world(changes),None=>bricks};
                    let view=session.package_state_for(owner);checkpoint.package_state=view.clone();
                    // The next update brings the joiner in line with everyone else.
                    weapons.joined(&checkpoint.weapons);joined_entities.push(checkpoint.entities.clone());
                    // Bricks around the joiner first; they play while the rest arrive.
                    let focus=session.motion_states().into_iter().find(|(p,_)|p.owner==owner).map(|(p,_)|p.feet);
                    let welcome=encode_transfer(WorldTransfer{head:Message::Welcome{owner,administrator:session.is_administrator(owner),resume:token,checkpoint},bricks,focus},traffic.clone(),1);
                    if out.try_send(welcome).is_err(){let _=recorder.disconnect(&mut session,owner);anyhow::bail!("Join writer unavailable");}
                    bulk.store(session.is_administrator(owner),Ordering::Relaxed);
                    peers.insert(owner,Peer::new(connection,out,traffic.clone(),bulk));package_views.sent.insert(owner,view);Ok(owner)
                })())? {Ok(join)=>join,Err(fault)=>Err(anyhow::anyhow!("{fault}"))};
                if join.is_err(){rejected+=1;}else{broadcast_admin_snapshots(&session,&peers);}let _=answer.send(join.map_err(|e|match e.downcast::<crate::client::PackagesDiffer>(){Ok(d)=>Message::PackagesDiffer(d.0),Err(e)=>Message::Rejected(e.to_string())}));
            },
            Event::Arrive{hello,principal,connection,out,answer}=>{
                let arrived:Result<OwnerId>=match fuse.guard("a connection",||(||{
                    ensure!(hello.version==VERSION,"Incompatible protocol version");
                    ensure!(peers.len()+lobbies.len()<max_players,"Server is full");
                    let supplied_host=if let Some(host)=&hello.host {ensure!(token_key(host)==host_key,"Invalid host credential");true}else{false};
                    let owner=recorder.arrive(&mut session,hello.name.clone(),&hello.clan,supplied_host,principal)?;
                    let mut bytes=[0;32];getrandom::fill(&mut bytes).map_err(|e|anyhow::anyhow!("OS randomness failed: {e}"))?;let arrival=ResumeToken(bytes);
                    let name=session.arrivals().remove(&owner).unwrap_or_default();
                    let bytes=match codec::encode(&Message::Arrived{owner,name,arrival:arrival.clone(),chat_cursor:session.chat_cursor()}) {Ok(bytes)=>bytes,Err(error)=>{let _=recorder.disconnect(&mut session,owner);return Err(error)}};
                    if out.try_send(Frame::Ready(Arc::new(bytes))).is_err(){let _=recorder.disconnect(&mut session,owner);anyhow::bail!("Connection writer unavailable");}
                    lobbies.insert(owner,Lobby{peer:Peer::new(connection,out,traffic.clone(),Arc::new(AtomicBool::new(false))),ticket:token_key(&arrival),principal,shown_talking:None,shown_players:None});
                    Ok(owner)
                })())? {Ok(arrived)=>arrived,Err(fault)=>Err(anyhow::anyhow!("{fault}"))};
                if arrived.is_err(){rejected+=1;}else{broadcast_admin_snapshots(&session,&peers);}
                let _=answer.send(arrived.map_err(|e|Message::Rejected(e.to_string())));
            },
            Event::LobbyRequest{owner,generation,request}=>{
                if lobbies.get(&owner).is_some_and(|l|l.peer.generation==generation){
                    let command=match request{LobbyRequest::Chat(text)=>bri_sim::session::Command::Chat(text),LobbyRequest::Talking(talking)=>bri_sim::session::Command::Talking(talking)};
                    commands+=1;
                    // Loading controls use their accepted connection and remain
                    // recorded Session commands; gameplay is still refused.
                    let result=match fuse.guard("a loading player's chat control",||recorder.command(&mut session,owner,0,command,None,|_|anyhow::bail!("Loading players cannot administer")))? {Ok(result)=>result,Err(fault)=>Err(anyhow::anyhow!("{fault}"))};
                    if result.is_err(){rejected+=1;}
                }
            },
            Event::LobbyLost{owner,generation}=>{if lobbies.get(&owner).is_some_and(|l|l.peer.generation==generation){lobbies.remove(&owner);let _=recorder.disconnect(&mut session,owner);broadcast_admin_snapshots(&session,&peers);}},
            Event::Lost{owner,generation}=>{if peers.get(&owner).is_some_and(|p|p.generation==generation){peers.remove(&owner);package_views.sent.remove(&owner);let _=recorder.disconnect(&mut session,owner);broadcast_admin_snapshots(&session,&peers);}},
            Event::Command{owner,generation,request,_body_permit}=>{
                if let Some(peer)=peers.get(&owner).filter(|p|p.generation==generation){
                    commands+=1;
                    let old_admin_revision=session.admin_revision();
                    let result=match fuse.guard("a player's request",||recorder.command(&mut session,owner,request.sequence,request.command,request.aim,|state|match admin_store.as_mut(){Some(store)=>store.persist(state),None=>anyhow::bail!("Persistent administration storage is not configured")}))? {Ok(result)=>result,Err(fault)=>Err(anyhow::anyhow!("{fault}"))};
                    if result.is_err(){rejected+=1;}
                    if let Some(save)=session.take_deferred_save(){
                        // A save's strip, validation and encoding (hundreds of
                        // milliseconds on a big build) run off the tick; the
                        // pending frame keeps the reply in its place in the
                        // peer's stream.
                        peer.send(encode_save_reply(save,request.sequence,peer.traffic.clone()));
                    } else {
                    match codec::encode(&Message::Reply{sequence:request.sequence,result:result.map_err(|e|bri_sim::session::Rejection::from_error(&e))}) {
                        Ok(bytes)=>{traffic.add(Kind::Reply,bytes.len(),1);peer.send(Frame::Ready(Arc::new(bytes)))},
                        Err(error)=>peer.send_message(Kind::Reply,&Message::Reply{sequence:request.sequence,result:Err(bri_sim::session::Rejection::message(format!("Could not transfer reply: {error}")))}),
                    }
                    }
                    close_admin_disconnects(&mut session,&mut recorder,&mut peers,&mut lobbies);
                    if old_admin_revision!=session.admin_revision(){broadcast_admin_snapshots(&session,&peers);}
                    if let Some((admin,map))=recorder.take_map_change(&mut session){
                        match options.map_loader.clone() {
                            Some(loader)=>{let tx=map_tx.clone();tokio::task::spawn_blocking(move||{
                                // A loader that panics still answers the administrator.
                                let loaded=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||loader.load_with_save(&map).map(|(mut new,save)|{new.prepare_events();new.set_deferred_saves(true);(new,save)}))).unwrap_or_else(|panic|Err(anyhow::anyhow!("Loading the map failed: {}",panic_message(&*panic))));
                                let _=tx.blocking_send((admin,map,loaded));});}
                            None=>recorder.map_change_failed(&mut session,admin,"This host cannot change maps"),
                        }
                    }
                }
            },
            Event::Voice{owner,generation,sequence,source_epoch,payload,received}=>{if voice_routing.accepts_source(&session,owner,source_epoch)&&received.elapsed()<=std::time::Duration::from_millis(100)&&session.voice_chat()&&(VoicePeers {peers:&peers,lobbies:&lobbies}).get(&owner).is_some_and(|p|p.generation==generation){relay_voice(&voice_routing,&session,VoicePeers {peers:&peers,lobbies:&lobbies},&traffic,owner,sequence,&payload);}},
            Event::VoiceActivity{owner,generation,source_epoch,active}=>{if voice_routing.accepts_source(&session,owner,source_epoch)&&session.voice_chat()&&!session.is_voice_muted(owner)&&(VoicePeers {peers:&peers,lobbies:&lobbies}).get(&owner).is_some_and(|p|p.generation==generation){let changed=if active{voice_active.insert(owner,std::time::Instant::now()).is_none()}else{voice_active.remove(&owner).is_some()};if changed||active{relay_voice_activity(&voice_routing,&session,VoicePeers {peers:&peers,lobbies:&lobbies},&traffic,owner,active);}}},
            Event::Move{owner,generation,movement}=>{if peers.get(&owner).is_some_and(|p|p.generation==generation){let _=recorder.seat_report(&mut session,owner,movement.newest,movement.seat);for (sequence,input) in movement.sequenced(){let _=recorder.movement(&mut session,owner,sequence,input);}if let Some(camera)=movement.camera{let _=recorder.camera_report(&mut session,owner,camera);}}},
        }},
        _=ticker.tick()=>{
            players.store((peers.len()+lobbies.len()) as u32,std::sync::atomic::Ordering::Relaxed);
            let now=std::time::Instant::now();
            voice_routing.refresh(&mut session, VoicePeers {peers:&peers,lobbies:&lobbies}, now);
            // A lost final state packet or a wedged client must not leave a
            // permanent talking indicator. Active clients refresh every 500 ms.
            let stale_speakers: Vec<_> = voice_active.iter()
                .filter_map(|(owner, seen)| (session.is_voice_muted(*owner) || !(VoicePeers {peers:&peers,lobbies:&lobbies}).contains_key(owner) || now.saturating_duration_since(*seen) > Duration::from_millis(1_500)).then_some(*owner))
                .collect();
            for owner in stale_speakers {
                voice_active.remove(&owner);
                relay_voice_activity(&voice_routing,&session,VoicePeers {peers:&peers,lobbies:&lobbies}, &traffic, owner, false);
            }
            let steps=clock.advance(now.duration_since(previous).mul_f32(session.time_scale()));previous=now;
            // Ticks the clock dropped still passed for every client.
            let skipped=clock.dropped-recorded_dropped;if skipped>0{recorded_dropped=clock.dropped;recorder.skipped_ticks(&mut session,skipped);}
            for _ in 0..steps {
            let started=std::time::Instant::now();
            let stepped=match fuse.guard("a server tick",||recorder.step(&mut session,step))? {Ok(stepped)=>stepped,Err(fault)=>Err(anyhow::anyhow!("{fault}"))};
            perf_window.step(started.elapsed());
            // A failing gameplay adapter must not stop the host for everyone.
            if let Err(error)=stepped{step_errors+=1;if step_errors<=16||step_errors.is_power_of_two(){eprintln!("Server step error ({step_errors}): {error:#}");}}
            let tick=session.simulation().state().tick;
            if tick.is_multiple_of(BOT_WHY_TICKS) {
                let mut held=perf.lock().unwrap_or_else(|e|e.into_inner());
                if held.bots_wanted {
                    held.bots=session.bot_why();
                } else if !held.bots.is_empty() {
                    held.bots.clear();
                }
            }
            if tick.is_multiple_of(POSE_INTERVAL) {
                let viewers:Vec<_>=peers.keys().map(|owner|(*owner,session.viewpoint(*owner))).collect();
                state_stream.set_crews(vehicles.iter().map(|v|(v.id,v.occupants.iter().flatten().copied().collect())).collect());
                send_state(&peers,&traffic,state_stream.interval(tick,poses(&session),session.vehicle_poses(),session.camera_orbs(),&viewers,session.simulation().passages()));
            }
            if tick.is_multiple_of(UPDATE_INTERVAL) {
                let mut bricks=BTreeMap::new();for id in recorder.take_dirty(&mut session){bricks.insert(id,session.simulation().state().bricks.get(&id).map(public_brick));}
                let changed_avatars=crate::stream::changed_entries(&mut avatars,session.avatars());
                let changed_tools=crate::stream::changed_entries(&mut tools,session.tool_inventories());
                let changed_weapons=weapons.delta(&session.weapon_view(),tick);
                let current_palette=&session.simulation().state().palette;let changed_palette=if &palette!=current_palette{palette=current_palette.clone();Some(palette.clone())}else{None};
                let current_names=session.names();let changed_names=if names!=current_names{names=current_names;Some(names.clone())}else{None};
                let current_loading=session.arrivals();let changed_loading=if loading!=current_loading{loading=current_loading;Some(loading.clone())}else{None};
                let changed_vitals=crate::stream::changed_entries(&mut vitals,session.vitals());
                let changed_entities=EntityDelta::between_joined(&mut entities,&std::mem::take(&mut joined_entities),session.package_entities());
                let current_minigames=session.minigame_views();let changed_minigames=if minigames!=current_minigames{minigames=current_minigames;Some(minigames.clone())}else{None};
                let changed_time_scale=(time_scale!=session.time_scale()).then(||{time_scale=session.time_scale();time_scale});let current_voice_muted=session.voice_mute_set().clone();let changed_voice_muted=if voice_muted!=current_voice_muted{voice_muted=current_voice_muted;Some(voice_muted.clone())}else{None};let current_vehicles=session.vehicle_infos();let changed_vehicles=if vehicles!=current_vehicles{vehicles=current_vehicles;Some(vehicles.clone())}else{None};
                let current_broken=session.broken_shapes();let changed_broken=if broken_shapes!=current_broken{broken_shapes=current_broken;Some(broken_shapes.clone())}else{None};
                let current_targets=session.tutorial_targets();let changed_targets=if targets!=current_targets{targets=current_targets;Some(targets.clone())}else{None};
                let current_lights=session.map_light_rules();let changed_lights=if map_lights!=current_lights{map_lights=current_lights;Some(map_lights.clone())}else{None};let current_movers=session.map_mover_states();let changed_movers=if map_movers!=current_movers{map_movers=current_movers;Some(map_movers.clone())}else{None};
                let changed_shapes=if world_shapes.0!=session.world_shapes_revision(){world_shapes.0=session.world_shapes_revision();crate::protocol::changed_world_shapes(&mut world_shapes.1,session.world_shapes())}else{BTreeMap::new()};
                let current_environment=session.environment();let changed_environment=if environment!=current_environment{environment=current_environment;Some(environment.clone())}else{None};let changed_archetypes=(session.tuned_revision()!=tuned_revision).then(||{tuned_revision=session.tuned_revision();session.tuned_archetypes()});
                let changed_weapon_settings=if weapon_settings!=*session.weapon_settings(){weapon_settings=session.weapon_settings().clone();Some(weapon_settings.clone())}else{None};
                let chat=session.chat_after(last_chat);if let Some(line)=chat.last(){last_chat=line.id;}
                // Accepted loading connections have no body/vitals entry.
                // Their typing names still come from authoritative identities.
                if !lobbies.is_empty(){
                    let talking_names:Vec<_>=session.talking_names().into_values().collect();
                    let connected=session.connected_players();
                    for lobby in lobbies.values_mut(){if lobby.shown_talking.as_ref()!=Some(&talking_names){lobby.peer.send_message(Kind::Notice,&Message::LobbyTalking(talking_names.clone()));lobby.shown_talking=Some(talking_names.clone());}}
                    for lobby in lobbies.values_mut(){if lobby.shown_players.as_ref()!=Some(&connected){lobby.peer.send_message(Kind::Notice,&Message::LobbyPlayers(connected.clone()));lobby.shown_players=Some(connected.clone());}}
                }
                // Players still loading read and send chat (v20's loading screen).
                if !chat.is_empty()&&!lobbies.is_empty(){broadcast(lobbies.values().map(|l|&l.peer),Kind::Notice,&Message::LobbyChat(chat.clone()));}
                let next=cursor.checked_add(1).context("Replication sequence exhausted")?;
                let cues=recorder.take_cues(&mut session);let dropped_cues=session.dropped_cues();
                let delta=Delta{base:cursor,cursor:next,tick,bricks,names:changed_names,loading:changed_loading,avatars:changed_avatars,tools:changed_tools,weapons:changed_weapons,palette:changed_palette,chat,cues,dropped_cues,vitals:changed_vitals,minigames:changed_minigames,vehicles:changed_vehicles,time_scale:changed_time_scale,voice_muted:changed_voice_muted,broken_shapes:changed_broken,targets:changed_targets,map_lights:changed_lights,map_movers:changed_movers,environment:changed_environment,archetypes:changed_archetypes,weapon_settings:changed_weapon_settings,entities:changed_entities,world_shapes:changed_shapes};
                // Private notices go out before the update delta: a tick that
                // swapped worlds (a /nexttrack load) carries tens of thousands
                // of brick removals, and an announcement queued beside them -
                // "<name> changed the track" - must reach clients ahead of that
                // storm so it shows before the new track starts coming in.
                for (owner,notice) in recorder.take_private_notices(&mut session){if let Some(peer)=peers.get(&owner){peer.send_message(Kind::Notice,&Message::Notice(notice));}else if let Some(lobby)=lobbies.get(&owner)&&matches!(notice,bri_sim::session::Notice::Chat(_)|bri_sim::session::Notice::Sound(_)|bri_sim::session::Notice::Kill(_)){lobby.peer.send_message(Kind::Notice,&Message::Notice(notice));}}
                // An update with nothing in it only moves the clients' clock.
                // Clients coast projectiles on each update's tick, so they keep 20 Hz.
                if !delta.is_empty() || dropped_cues!=sent_dropped_cues || weapons.in_flight() || tick.is_multiple_of(HEARTBEAT_INTERVAL) {
                    sent_dropped_cues=dropped_cues;
                    backlog.record(next,&delta.bricks);
                    broadcast(peers.values(),Kind::Update,&Message::Update(delta));cursor=next;
                }
                send_package_views(&session,&peers,&mut package_views);
            }
            }
            event_overload.0+=session.take_event_overload();
            if event_overload.0>0 && event_overload.1.is_none_or(|at|now.duration_since(at)>=Duration::from_secs(10)) {
                eprintln!("Events: {} explosions/projectiles over the per-tick limit were dropped",event_overload.0);
                event_overload=(0,Some(now));
            }
            let (diagnostics,slow)=(session.take_event_diagnostics(),session.take_slow_event_ticks());
            event_notes.log(now,diagnostics,slow);
            hold_package_problems(&package_problems,session.take_package_problems());
            if let Some(keeper)=keeper.as_mut(){keeper.tick(now,&session);}
            if perf_window.started.is_none_or(|at|now.duration_since(at)>=PerfWindow::LENGTH)
                && let Some(summary)=perf_window.finish(now,session.take_package_script_time(),peers.len() as u32)
            {
                let mut held=perf.lock().unwrap_or_else(|e|e.into_inner());
                // The overlay's request and the bots' readout carry over.
                let bots=std::mem::take(&mut held.bots);
                *held=ServerPerf{bots_wanted:held.bots_wanted,bots,..summary};
            }
        },
    }}Ok(())})).await;
    endpoint.close(0_u32.into(), b"Server shutdown");
    recorder.finish();
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    let failure = match outcome {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(format!("{error:#}")),
        Err(panic) => Some(format!("The host failed: {}", panic_message(&*panic))),
    };
    if let Some(failure) = &failure {
        eprintln!("Host stopped by itself: {failure}");
    }
    if let Some(host) = &options.map_loader {
        host.outgoing(&session);
    }
    let recovery = match keeper {
        Some(keeper) => keeper.finish(failure.is_some(), &session).await,
        None => None,
    };
    let (native_world, minigame) = session.recovery_snapshot();
    ServerReport {
        failure,
        recovery,
        minigame,
        step_errors,
        weapon_adapter_gaps: session.weapon_adapter_gaps().clone(),
        ticks: session.simulation().state().tick,
        dropped_ticks: clock.dropped,
        dropped_cues: session.dropped_cues(),
        joins,
        resumes,
        kept_resumes,
        commands,
        rejected,
        final_world: {
            let world = session.simulation().state();
            PublicWorld {
                name: world.name.clone(),
                map_id: world.map_id.clone(),
                palette: world.palette.clone(),
                bricks: public_bricks(&world.bricks),
            }
        },
        native_world,
        notices: session.take_notices(),
        packages: session.package_save(),
        package_diagnostics: session.package_diagnostics(),
        package_stats: session.package_stats(),
    }
}

/// `future`, with a panic while polling it as its output.
struct CatchUnwind<F>(std::pin::Pin<Box<F>>);
impl<F: std::future::Future> std::future::Future for CatchUnwind<F> {
    type Output = std::thread::Result<F::Output>;
    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let future = self.0.as_mut();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| future.poll(cx))) {
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Ok(std::task::Poll::Ready(output)) => std::task::Poll::Ready(Ok(output)),
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A host whose every tick panics stops by itself once its fuse blows,
    /// and still hands over its final world: in the report, and in its
    /// recovery snapshot, which a clean stop would have deleted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_host_that_keeps_failing_keeps_its_world() -> Result<()> {
        let root = crate::testing::ScratchRoot::new()?;
        let set = bri_package::packages::PackageSet::load_root(root.path())?;
        let mut world =
            bri_world::World::new("Kept".into(), crate::testing::MAP.into(), vec![[1.0; 4]]);
        world.bricks.insert(
            1,
            bri_world::Brick::new(
                bri_world::ContentRef::Resolved(crate::testing::MENU_BRICKS[0].0.into()),
                [0.25, 5.1, 0.25],
                0,
            ),
        );
        world.next_brick_id = 2;
        let host = crate::dedicated::load_packages(root.path(), &set, world)?;
        assert_eq!(host.session.simulation().state().bricks.len(), 1);
        let options = ServerOptions {
            bind: "127.0.0.1:0".parse()?,
            environment: host.environment.clone(),
            spawn_points: host.spawn_points.clone(),
            certificate: None,
            map_loader: None,
            packages: None,
        };
        let server = start_stepping(
            host.session,
            options,
            4,
            None,
            false,
            |_| panic!("a bug in every tick"),
            None,
            None,
        )?;
        let slot = tempfile::tempdir()?;
        let path = slot.path().join("recovery.json");
        server.keep_recovery(Recovery::new(path.clone()))?;
        // About nine ticks blow the fuse.
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !server.is_finished() {
            anyhow::ensure!(std::time::Instant::now() < deadline, "the host kept going");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let report = server.finish().await?;
        let failure = report.failure.clone().context("no failure reported")?;
        assert!(failure.contains("a bug in every tick"), "{failure}");
        assert_eq!(report.native_world.bricks.len(), 1);
        assert_eq!(report.saved_build()?.world.bricks.len(), 1);
        assert_eq!(report.recovery.as_deref(), Some(path.as_path()));
        let kept = bri_world::build::decode(&std::fs::read(&path)?)?;
        assert_eq!(kept.world.bricks.len(), 1);
        assert_eq!(kept.world.name, "Kept");
        Ok(())
    }
    /// A host recording its match writes a file that replays tick for tick:
    /// a player joins over the network, walks, builds and chats, and the
    /// replay rebuilt from the same content folder plays out the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_recorded_match_replays_as_played() -> Result<()> {
        const WALKED: u64 = 60;
        let root = crate::testing::ScratchRoot::new()?;
        let set = bri_package::packages::PackageSet::load_root(root.path())?;
        // A 1x1 fixture brick is three plates (0.6) tall: the planted one
        // stands on this one.
        const BASE: [f32; 3] = [0.25, 5.1, 0.25];
        const ON_TOP: [f32; 3] = [0.25, 5.7, 0.25];
        let one_by_one =
            || bri_world::ContentRef::Resolved(crate::testing::MENU_BRICKS[0].0.into());
        let mut world = bri_world::World::new(
            "Recorded".into(),
            crate::testing::MAP.into(),
            vec![[1.0; 4]],
        );
        world
            .bricks
            .insert(1, bri_world::Brick::new(one_by_one(), BASE, 0));
        world.next_brick_id = 2;
        let host = crate::dedicated::load_packages(root.path(), &set, world)?;
        let slot = tempfile::tempdir()?;
        let recording = crate::replay::Recording {
            path: crate::replay::next_recording(slot.path())?,
            host: host.recipe()?,
        };
        let path = recording.path.clone();
        let options = ServerOptions {
            bind: "127.0.0.1:0".parse()?,
            environment: host.environment.clone(),
            spawn_points: host.spawn_points.clone(),
            certificate: None,
            map_loader: Some(host.setup.clone()),
            packages: None,
        };
        let server = start_with_admin_store_limit_and_recording(
            host.session,
            options,
            4,
            slot.path().join("administration.json"),
            Some(recording),
        )?;
        let identity =
            bri_identity::ClientIdentity::load_or_create(slot.path().join("client.identity"))?;
        let mut player = crate::client::Client::connect_with_identity(
            server.address,
            &server.certificate,
            "Recorder".into(),
            host.environment.packages.clone(),
            None,
            None,
            &identity,
        )
        .await?;
        let planted = player
            .command(bri_sim::session::Command::Plant {
                definition: crate::testing::MENU_BRICKS[0].0.into(),
                position: ON_TOP,
                quarter_turns: 0,
                color: 0,
            })
            .await?;
        assert!(
            matches!(planted, bri_sim::session::Reply::Planted(_)),
            "{planted:?}"
        );
        for newest in 1..=WALKED {
            let input = bri_sim::player::MoveInput {
                forward: 1.0,
                yaw: newest as f32 / WALKED as f32,
                ..Default::default()
            };
            player.movement(newest, &[input], None, None)?;
            tokio::time::sleep(Duration::from_millis(8)).await;
        }
        player
            .command(bri_sim::session::Command::Chat("on the record".into()))
            .await?;
        player.close();
        server.stop().await?;

        // The file as written, and as a replay of `bytes` ends: its report
        // and the session it played into. `tamper` changes how the host is
        // set up again.
        let replayed = |bytes: &[u8], tamper: &dyn Fn(&mut crate::replay::Header)| {
            let copy = slot.path().join("copy.brimatch");
            std::fs::write(&copy, bytes)?;
            let mut opened = crate::replay::open(&copy)?;
            tamper(&mut opened.header);
            let crate::replay::Rebuilt { mut session, setup } =
                crate::replay::rebuild(root.path(), &opened.header)?;
            let report =
                bri_sim::replay::replay(&mut session, &mut opened.frames, &mut |map, save| {
                    crate::replay::load_map(&setup, map, save)
                })?;
            anyhow::Ok((report, session))
        };
        let recorded = std::fs::read(&path)?;
        let (report, session) = replayed(&recorded, &|_| ())?;
        assert_eq!(report.divergence, None, "{report:?}");
        assert_eq!(report.cut_off, None);
        assert!(report.ticks > WALKED, "{report:?}");
        assert!(
            session
                .simulation()
                .state()
                .bricks
                .values()
                .any(|b| b.position == ON_TOP && b.definition == one_by_one()),
            "the replay builds what the player built"
        );
        // A host killed mid-write leaves a compressed stream cut short: it
        // matches as far as it goes, and says the file ends early.
        // (A short match is mostly its header, so cut its last byte.)
        let (cut, _) = replayed(&recorded[..recorded.len() - 1], &|_| ())?;
        assert_eq!(cut.divergence, None, "{cut:?}");
        assert!(cut.cut_off.is_some(), "{cut:?}");
        assert!(cut.ticks <= report.ticks, "{cut:?}");
        // Set up again without the brick it started with, it differs at
        // once, in the bricks.
        let (bare, _) = replayed(&recorded, &|header| header.host.world.bricks.clear())?;
        let divergence = bare.divergence.context("a missing brick is caught")?;
        let later = divergence.later.context("the start is a full check")?;
        assert_eq!(later.parts, ["bricks"], "{later:?}");
        Ok(())
    }
    /// A clean stop leaves no recovery snapshot behind.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_clean_stop_deletes_the_recovery_snapshot() -> Result<()> {
        let root = crate::testing::ScratchRoot::new()?;
        let set = bri_package::packages::PackageSet::load_root(root.path())?;
        let world =
            bri_world::World::new("Kept".into(), crate::testing::MAP.into(), vec![[1.0; 4]]);
        let host = crate::dedicated::load_packages(root.path(), &set, world)?;
        let options = ServerOptions {
            bind: "127.0.0.1:0".parse()?,
            environment: host.environment.clone(),
            spawn_points: host.spawn_points.clone(),
            certificate: None,
            map_loader: None,
            packages: None,
        };
        let server = start(host.session, options)?;
        let slot = tempfile::tempdir()?;
        let path = slot.path().join("recovery.json");
        // What a crashed earlier run would have left.
        std::fs::write(&path, b"old")?;
        server.keep_recovery(Recovery {
            path: path.clone(),
            every: Duration::from_millis(1),
        })?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let report = server.stop().await?;
        assert!(report.failure.is_none() && report.recovery.is_none());
        assert!(!path.exists(), "a clean stop kept the recovery snapshot");
        Ok(())
    }
    #[test]
    fn a_panicking_request_is_answered_and_the_host_keeps_going_until_the_fuse_blows() {
        let mut fuse = PanicFuse::default();
        assert_eq!(fuse.guard("a tick", || 7).unwrap(), Ok(7));
        for _ in 0..PanicFuse::LIMIT {
            let fault = fuse
                .guard("a player's request", || -> u32 {
                    panic!("bug in a handler")
                })
                .expect("one fault does not stop the host");
            assert_eq!(
                fault,
                Err("The host hit an internal error in a player's request; it was logged".into())
            );
        }
        let blown = fuse
            .guard("a player's request", || -> u32 {
                panic!("bug in a handler")
            })
            .expect_err("a host that keeps failing stops");
        assert!(
            format!("{blown:#}").contains("bug in a handler"),
            "{blown:#}"
        );
    }
    #[test]
    fn host_certificate_is_one_file_kept_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let first = HostCertificate::load_or_create(dir.path()).unwrap();
        let again = HostCertificate::load_or_create(dir.path()).unwrap();
        assert_eq!(
            (first.der.clone(), first.key.clone()),
            (again.der, again.key)
        );
        assert!(dir.path().join("host-identity.bin").is_file());
        // A damaged file is reported and left in place, never silently replaced.
        let path = dir.path().join("host-identity.bin");
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.truncate(bytes.len() - 3);
        std::fs::write(&path, &bytes).unwrap();
        let error = HostCertificate::load_or_create(dir.path()).err().unwrap();
        assert!(format!("{error:#}").contains("damaged"), "{error:#}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    fn ticket(owner: OwnerId) -> Ticket {
        Ticket {
            owner,
            host: false,
            principal: None,
            issued: 0,
        }
    }
    #[test]
    fn perf_window_summarises_a_second_of_steps() {
        let t0 = std::time::Instant::now();
        let mut w = PerfWindow::default();
        assert!(w.finish(t0, BTreeMap::new(), 0).is_none());
        for ms in [2, 4, 6, 8] {
            w.step(Duration::from_millis(ms));
        }
        let half = t0 + Duration::from_millis(500);
        assert!(w.finish(half, BTreeMap::new(), 0).is_none());
        let script = BTreeMap::from([
            ("quiet".to_string(), Duration::from_millis(1)),
            ("busy".to_string(), Duration::from_millis(8)),
        ]);
        let p = w.finish(t0 + Duration::from_secs(2), script, 3).unwrap();
        assert_eq!(p.ticks_per_second, 2.0);
        assert_eq!(p.tick_ms_mean, 5.0);
        assert_eq!(p.tick_ms_max, 8.0);
        assert_eq!(p.players, 3);
        assert_eq!(
            p.script_ms,
            vec![("busy".into(), 2.0), ("quiet".into(), 0.25)]
        );
        // The next window starts empty.
        assert_eq!(w.steps, 0);
    }
    #[test]
    fn full_ticket_table_forgets_the_oldest_disconnected_player() {
        let mut tickets = Tickets::default();
        for n in 0..Tickets::CAPACITY as u64 {
            let mut key = [0; 32];
            key[..8].copy_from_slice(&n.to_le_bytes());
            tickets.insert(key, ticket(n + 1), |_| false).unwrap();
        }
        // Owner 1 holds the oldest ticket but is still connected.
        tickets
            .insert([0xff; 32], ticket(9999), |o| o == 1)
            .unwrap();
        assert_eq!(tickets.entries.len(), Tickets::CAPACITY);
        assert!(tickets.get(&[0; 32]).is_some(), "connected owner kept");
        let mut second = [0; 32];
        second[0] = 1;
        assert!(
            tickets.get(&second).is_none(),
            "oldest disconnected evicted"
        );
        assert_eq!(tickets.get(&[0xff; 32]).unwrap().owner, 9999);
        // Refreshing an existing ticket never evicts.
        tickets.insert([0xff; 32], ticket(9999), |_| true).unwrap();
        assert!(tickets.insert([0xee; 32], ticket(1), |_| true).is_err());
    }
    #[test]
    fn handshake_gate_bounds_each_address_and_the_total() {
        let gate = HandshakeGate::default();
        let one: IpAddr = "10.0.0.1".parse().unwrap();
        let held: Vec<_> = (0..MAX_HANDSHAKES_PER_ADDRESS)
            .map(|_| gate.admit(one).unwrap())
            .collect();
        assert!(gate.admit(one).is_none(), "per-address bound");
        let mut others = Vec::new();
        for n in 0..=255_u8 {
            match gate.admit(IpAddr::from([10, 0, 1, n])) {
                Some(slot) => others.push(slot),
                None => break,
            }
        }
        assert_eq!(held.len() + others.len(), MAX_HANDSHAKES, "total bound");
        drop(held);
        assert!(gate.admit(one).is_some(), "slots return when dropped");
        drop(others);
        assert_eq!(gate.total(), 0);
    }
    #[test]
    fn movement_allowance_bounds_a_flood_but_not_a_catch_up_burst() {
        let start = tokio::time::Instant::now();
        let mut allowance = MovementAllowance::new(start);
        let burst = (0..1000).filter(|_| allowance.take(start)).count();
        assert_eq!(burst, MovementAllowance::BURST as usize);
        let later = start + Duration::from_millis(500);
        let refill = (0..1000).filter(|_| allowance.take(later)).count();
        assert_eq!(refill, MovementAllowance::BURST as usize, "capped refill");
        let tick = later + Duration::from_secs_f64(1.0 / 120.0);
        assert!(allowance.take(tick), "one datagram per tick always passes");
    }
}
