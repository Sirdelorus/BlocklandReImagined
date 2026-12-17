//! Client audio adapter. Tests construct Null; only the explicit executable --run
//! path selects Device. Sound failures remain diagnostic, never gameplay failures.
use anyhow::Result;
use bri_audio::*;
use bri_console::Clamp;
use bri_sim::presentation::{Cue, CueKind};
use bri_ui::screens::options::{MUSIC_VOLUME, MUTE_IN_BACKGROUND, volume};
use bri_ui::{api::Settings, prefs::Prefs};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a rule's music start waits after the client receives the
/// request: a streamed feed needs a moment to open and probe its header, so
/// holding every client to the same wait starts the room on the song at the
/// same instant instead of as each feed happens to be ready.
pub(crate) const MUSIC_ALIGN_LEAD: Duration = Duration::from_secs(1);

/// Decoded pack sounds can be prepared without the audio device.
pub(crate) struct PreparedSounds {
    bank: Arc<SoundBank>,
    section_audio: bool,
    sounds: BTreeMap<String, (Arc<SoundAsset>, f32)>,
    variants: BTreeMap<String, Vec<SoundChoice>>,
    environments: BTreeMap<String, bri_weapons::SoundEnvironment>,
    /// Why each pack sound that did not load failed, by lowercase profile.
    failed: BTreeMap<String, String>,
    /// Music tracks marked `stream_only` whose file is not on disk, by
    /// lowercase profile: what the host streams when a rule asks for one.
    streaming: BTreeMap<String, StreamSpec>,
    warnings: BTreeSet<String>,
}

/// A music track a pack marks `stream_only` and this client does not hold:
/// the host streams it on demand when a rule asks for it. `package` is the
/// package's folder as the merged pack names it (`<dir>/assets`), `file`
/// the track's path inside the weapons folder, `volume` its authored gain.
#[derive(Clone, Debug)]
pub struct StreamSpec {
    pub package: String,
    pub file: String,
    pub volume: f32,
}

/// A `stream_only` music track this client is streaming from the host: the
/// pump decodes the bytes the feeder writes as they arrive, and once its
/// header is probed the track plays like any other — the rest of the file
/// streams in during playback. The track stays until the session ends or
/// its feed fails, so a replay rewinds the pump instead of fetching again.
pub(crate) struct StreamedTrack {
    pump: Arc<bri_audio::live::Pump>,
    /// Whether the pump has probed the header (the track can play).
    ready: bool,
    /// Whether the track has played once (a replay restarts from the top).
    played: bool,
    /// The rule request waiting for the header; None once played.
    pending: Option<bri_sim::session::MusicPlay>,
}

/// How an Add-On asked for one sound to be played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    /// Times the profile's own volume.
    pub volume: f32,
    /// Times its own pitch.
    pub pitch: f32,
    /// The distance it is heard out to; 0 keeps its own.
    pub radius: f32,
}
impl Voice {
    pub const AS_AUTHORED: Self = Self {
        volume: 1.0,
        pitch: 1.0,
        radius: 0.0,
    };
}
struct SoundChoice {
    asset: Arc<SoundAsset>,
    volume: f32,
    weight: f32,
}

fn choose_sound(choices: &[SoundChoice], unit: f32) -> &SoundChoice {
    let mut at = unit * choices.iter().map(|c| c.weight).sum::<f32>();
    for choice in choices {
        if at < choice.weight {
            return choice;
        }
        at -= choice.weight;
    }
    choices.last().expect("nonempty prepared sound choices")
}

/// Local cosmetic randomness; no world-state or network dependency.
pub(crate) fn sound_choice_unit(counter: u64) -> f32 {
    let mut z = counter.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 40) as f32 / 16777216.
}

pub trait SoundLookup {
    fn has_sound(&self, profile: &str) -> bool;
    /// Why `profile`, an Add-On's own sound, could not be played (its file
    /// is missing or does not decode), when it was tried.
    fn why_missing(&self, _profile: &str) -> Option<String> {
        None
    }
}
impl SoundLookup for ClientAudio {
    fn has_sound(&self, profile: &str) -> bool {
        ClientAudio::has_sound(self, profile)
    }
    fn why_missing(&self, profile: &str) -> Option<String> {
        self.pack_sound_failures
            .get(&profile.to_ascii_lowercase())
            .cloned()
    }
}
impl SoundLookup for PreparedSounds {
    fn has_sound(&self, profile: &str) -> bool {
        self.sounds.contains_key(&profile.to_ascii_lowercase())
            || self.bank.resolve(profile).is_ok()
    }
    fn why_missing(&self, profile: &str) -> Option<String> {
        self.failed.get(&profile.to_ascii_lowercase()).cloned()
    }
}
impl PreparedSounds {
    /// `content_root` is the content directory the merged packages' stamped
    /// `dir`s are relative to; `root` is the base weapons pack's own
    /// directory.
    pub(crate) fn load(
        bank: Arc<SoundBank>,
        content_root: &Path,
        pack: &bri_weapons::Pack,
        root: &Path,
    ) -> Self {
        let mut prepared = Self {
            bank: bank.clone(),
            section_audio: pack.effects.brick_debris_audio.is_some(),
            sounds: BTreeMap::new(),
            variants: BTreeMap::new(),
            environments: pack
                .sounds
                .iter()
                .filter_map(|(id, def)| def.environment.map(|intent| (id.clone(), intent)))
                .collect(),
            failed: BTreeMap::new(),
            streaming: BTreeMap::new(),
            warnings: BTreeSet::new(),
        };
        for (profile, def) in &pack.sounds {
            if def.variants.is_empty() {
                prepared.load_clip(profile, def, content_root, root);
            }
        }
        for (profile, def) in &pack.sounds {
            let choices: Vec<_> = def
                .variants
                .iter()
                .filter_map(|variant| {
                    let leaf = pack.sounds.get(&variant.profile)?;
                    if !leaf.variants.is_empty()
                        || !variant.weight.is_finite()
                        || variant.weight <= 0.
                    {
                        return None;
                    }
                    let (asset, volume) = prepared.sounds.get(&variant.profile)?;
                    Some(SoundChoice {
                        asset: asset.clone(),
                        volume: *volume * def.volume,
                        weight: variant.weight,
                    })
                })
                .collect();
            if let Some(first) = choices.first() {
                prepared
                    .sounds
                    .insert(profile.clone(), (first.asset.clone(), first.volume));
                prepared.failed.remove(profile);
                prepared.variants.insert(profile.clone(), choices);
            } else if !def.variants.is_empty() {
                prepared.load_clip(profile, def, content_root, root);
            }
        }
        prepared
    }
    fn load_clip(
        &mut self,
        profile: &str,
        def: &bri_weapons::SoundDef,
        content_root: &Path,
        root: &Path,
    ) {
        let (near, far) = PACK_SOUND_RANGE;
        // The game's own file, played from the bank's copy.
        let stock = def.stock.then(|| {
            self.bank
                .clip_at(&def.file)
                .map(|clip| SoundAsset::world(profile, clip.clone(), near, far))
                .ok_or_else(|| format!("the game has no sound {}", def.file))
        });
        let dir = bri_weapons::sound_root(content_root, root, def);
        // A music track marked `stream_only` whose file is not on disk:
        // the host streams it when a rule asks, so remember what to fetch
        // instead of failing the sound here. A track whose file is here
        // (a host, or a client that kept it) loads as usual.
        if def.music
            && def.stream_only
            && !def.stock
            && let (Some(package), Ok(path)) =
                (&def.package, bri_package::path::inside(&dir, &def.file))
            && !path.exists()
        {
            // Live streaming decodes bytes as they arrive; only ogg can
            // be stripped incrementally (a WAV header needs the whole
            // file), so anything else fails here, loudly.
            let ogg = Path::new(&def.file)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ogg"));
            if !ogg {
                let error = format!("a streamed track must be an ogg file, not {}", def.file);
                if self.failed.len() < 512 {
                    self.failed
                        .insert(profile.to_ascii_lowercase(), error.clone());
                }
                if self.warnings.len() < 64 {
                    self.warnings
                        .insert(format!("Weapon sound {profile}: {error}"));
                }
                return;
            }
            self.streaming.insert(
                profile.to_ascii_lowercase(),
                StreamSpec {
                    package: package.clone(),
                    file: def.file.clone(),
                    volume: def.volume,
                },
            );
            return;
        }
        let loaded = stock.unwrap_or_else(|| {
            bri_package::path::inside(&dir, &def.file).and_then(|path| {
                if def.music {
                    SoundAsset::music_file(profile, &path)
                } else {
                    SoundAsset::decoded_file(profile, &path, near, far)
                }
            })
        });
        match loaded {
            Ok(mut asset) => {
                asset.playback.looping = def.looping;
                if let Some(spatial) = def.spatial {
                    let spatial = bri_audio::schema::Spatial {
                        reference_distance: spatial.reference_distance,
                        max_distance: spatial.max_distance,
                        falloff: bri_audio::schema::Falloff::Linear,
                    };
                    asset.playback.spatial = Some(spatial);
                    asset.authored_spatial = Some(spatial);
                }
                if let Some(s) = def.sustain {
                    let frames = match &asset.data {
                        ClipData::Pcm(p) => p.frames(),
                        _ => 0,
                    };
                    let start =
                        (s.loop_start_seconds * asset.data.sample_rate() as f32).round() as usize;
                    if !def.looping || start >= frames {
                        self.failed.insert(
                            profile.to_ascii_lowercase(),
                            "held loop start must be inside a PCM clip".into(),
                        );
                        return;
                    }
                    asset.sustain = Some(Sustain {
                        loop_start_frame: start,
                        attack_seconds: s.attack_seconds,
                        release_seconds: s.release_seconds,
                    });
                }
                self.sounds
                    .insert(profile.to_string(), (Arc::new(asset), def.volume));
            }
            Err(error) => {
                if self.failed.len() < 512 {
                    self.failed
                        .insert(profile.to_ascii_lowercase(), error.to_string());
                }
                if self.warnings.len() < 64 {
                    self.warnings
                        .insert(format!("Weapon sound {profile}: {error}"));
                }
            }
        }
    }
}

/// A sound that cannot play is a counted fallback (`fallbacks.json`), not
/// only a log line: the game carries on silent.
fn report_fallback(error: &AudioError) {
    use bri_console::fallback::{kind, report};
    match error {
        AudioError::UnknownSound(sound) => report(
            kind::MISSING_SOUND,
            "",
            sound,
            "plays silently (no such sound)",
        ),
        AudioError::SoundUnavailable { sound, reason } => report(
            kind::MISSING_SOUND,
            "",
            sound,
            &format!("plays silently ({reason})"),
        ),
        AudioError::Decode { clip, message } => report(
            kind::MISSING_SOUND,
            "",
            clip,
            &format!("plays silently (cannot decode: {message})"),
        ),
        AudioError::Integrity { clip, .. } => report(
            kind::MISSING_SOUND,
            "",
            clip,
            "plays silently (the file does not match its manifest)",
        ),
        other => report(
            kind::OTHER,
            "",
            &other.to_string(),
            "the audio request is skipped",
        ),
    }
}

/// A vehicle's engine sound this frame ([`bri_vehicles::EngineSound`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EngineLoop {
    pub sound: String,
    pub position: [f32; 3],
    /// Multiples of the sound's own volume and pitch.
    pub volume: f32,
    pub pitch: f32,
}

/// Per-vehicle effective RPM state, tracked client-side only for the
/// engine sound's simulated transmission. Nothing rides on the wire.
#[derive(Clone, Debug, Default)]
pub(crate) struct EngineRpm {
    /// Normalized revs, 0 idle to 1 redline (can briefly exceed 1 before a
    /// shift).
    pub rpm: f32,
    /// Current gear, 0-indexed.
    pub gear: u32,
}
/// The engine loop vehicle `info` plays this frame, if its definition has
/// one and it is running: someone is in the seat that drives it (any
/// seat, when none does), it is not destroyed, and its power is on - a
/// powered-off engine (`setVehiclePowered`) plays no sound at all. Its pitch and volume
/// follow the vehicle's presented speed, so every client hears every
/// vehicle the same way, the driver included.
pub fn engine_loop(
    d: &bri_vehicles::Definition,
    info: &bri_sim::session::VehicleInfo,
    frame: &crate::vehicles::VehicleFrame,
    rpm: Option<f32>,
) -> Option<EngineLoop> {
    engine_loops(d, info, frame, rpm).into_iter().next()
}
/// Every loop of vehicle `info`'s engine this frame: its `engine_sound`
/// first, then each of its `engine_layers` that is audible, with the layer's
/// number (0 for the first). When `rpm` is `Some`, the loop's pitch follows
/// the effective RPM instead of raw speed — a simulated transmission's
/// rev-and-shift — while volume still tracks actual speed.
pub fn engine_loops(
    d: &bri_vehicles::Definition,
    info: &bri_sim::session::VehicleInfo,
    frame: &crate::vehicles::VehicleFrame,
    rpm: Option<f32>,
) -> Vec<EngineLoop> {
    let Some(engine) = d.engine_sound.as_ref() else {
        return Vec::new();
    };
    let running = match d.control_seat() {
        Some(seat) => info.occupants.get(seat).is_some_and(Option::is_some),
        None => info.occupants.iter().any(Option::is_some),
    };
    // A powered-off engine is silent even with a driver in it: no loop
    // plays until its power comes back on (sync_engines fades the last one
    // out, so the cutoff follows the power switch instead of cutting).
    if !running || info.destroyed || info.powered_off || !frame.position.is_finite() {
        return Vec::new();
    }
    let speed = frame.velocity.length();
    // Pitch source: RPM when provided (simulated transmission), else raw speed.
    let pitch_source = rpm.map_or(speed, |rpm| rpm * engine.full_speed(d.max_speed));
    std::iter::once(engine)
        .chain(&d.engine_layers)
        .enumerate()
        .filter_map(|(layer, engine)| {
            let volume = engine.at(speed, d.max_speed).0;
            let pitch = engine.at(pitch_source, d.max_speed).1;
            // The first loop always plays: it is what marks the engine on.
            (layer == 0 || volume > 0.001).then(|| EngineLoop {
                sound: engine.sound.clone(),
                position: frame.position.to_array(),
                volume,
                pitch,
            })
        })
        .collect()
}

/// Update vehicle `id`'s effective RPM this frame and return it. The RPM
/// climbs with speed, hits redline, shifts up (pitch drops), and climbs
/// again — a gearbox feel from the same looping sound. With one gear
/// (`EngineSound::gears == 1`, the default) there is no shifting and RPM
/// tracks speed exactly as before.
pub(crate) fn engine_rpm(
    state: &mut EngineRpm,
    d: &bri_vehicles::Definition,
    speed: f32,
    dt: f32,
) -> f32 {
    let max_gears: u32 = d.engine_sound.as_ref().map_or(1, |e| e.gears.max(1)) as u32;
    let full_speed = d
        .engine_sound
        .as_ref()
        .map_or(d.max_speed, |e| e.full_speed(d.max_speed))
        .max(1.0);

    // Target RPM: speed fraction scaled so each gear's redline hits at
    // full_speed / (max_gears - gear). Low gear revs fast, high gear
    // revs slow — a real gearbox. In top gear RPM reaches 1.0 at top
    // speed, matching the old behaviour's full pitch.
    let gear_div = (max_gears - state.gear) as f32;
    let target = Clamp::clamped((speed / full_speed) * gear_div.max(1.0), 0., 1.5);

    // Smooth rev lag: RPM chases the target instead of snapping.
    let rate = Clamp::clamped(4.0 * dt, 0., 1.0);
    state.rpm += (target - state.rpm) * rate;

    // Shift up at redline: the RPM drops sharply so the next gear starts
    // low and climbs again as you accelerate — an audible rev-and-shift
    // from the same looping sound.
    if state.rpm >= 1.0 && state.gear < max_gears - 1 {
        state.rpm *= 0.4;
        state.gear += 1;
    }

    Clamp::clamped(state.rpm, 0., 2.0)
}

/// The squeal of vehicle `info`'s sliding tyres this frame, if its
/// definition has a skid sound and a wheel skids
/// ([`crate::actor_effects::tire_skids`]): louder the harder it slides,
/// its pitch riding the slide too — a light skid rumbles low, a hard
/// one screams high. The volume rides 15% under the slide's raw
/// strength: the playtest asked for the squeal quieter at the same
/// slide, and the pitch curve stays untouched.
pub fn skid_loop(
    d: &bri_vehicles::Definition,
    info: &bri_sim::session::VehicleInfo,
    frame: &crate::vehicles::VehicleFrame,
) -> Option<EngineLoop> {
    let sound = d.skid.as_ref()?.sound.as_ref()?;
    if info.destroyed || !frame.position.is_finite() {
        return None;
    }
    let (_, strength) = crate::actor_effects::tire_skids(0, d, frame);
    (strength > 0.0).then(|| EngineLoop {
        sound: sound.clone(),
        position: frame.position.to_array(),
        volume: SKID_VOLUME * strength,
        pitch: 0.75 + 0.5 * strength,
    })
}

/// The squeal's share of the slide's raw strength: the playtest heard
/// the skid at full strength and asked for it 15% quieter.
const SKID_VOLUME: f32 = 0.85;

/// The world's music bricks (a resolved `sound`), kept in step with each
/// replica revision from what changed in it (`Bricks::diff` skips the
/// shared tree), so a world change costs its changed bricks, not a pass
/// over every brick with a copy of every sound name.
#[derive(Clone, Debug, PartialEq)]
pub struct MusicSource {
    sound: String,
    position: [f32; 3],
    parent: u64,
    destroyed: bool,
}
#[derive(Default)]
pub struct MusicBricks {
    bricks: Option<bri_world::Bricks>,
    wanted: BTreeMap<u64, MusicSource>,
    /// Sparse reverse index; multiple sources can safely share a carrier.
    carriers: BTreeMap<u64, usize>,
    pub full_scans: u64,
    pub visited: u64,
}
impl MusicBricks {
    fn music(id: u64, brick: &bri_world::Brick) -> Option<MusicSource> {
        match &brick.sound {
            Some(bri_world::ContentRef::Resolved(sound)) => Some(MusicSource {
                sound: sound.clone(),
                position: brick.position,
                parent: brick.damage_attachment.as_deref().copied().unwrap_or(id),
                destroyed: brick.damage_hidden,
            }),
            _ => None,
        }
    }
    fn change(&mut self, id: u64, next: Option<MusicSource>) -> bool {
        if self.wanted.get(&id) == next.as_ref() {
            return false;
        }
        if let Some(old) = self.wanted.remove(&id)
            && old.parent != id
        {
            let count = self
                .carriers
                .get_mut(&old.parent)
                .expect("indexed music carrier");
            *count -= 1;
            if *count == 0 {
                self.carriers.remove(&old.parent);
            }
        }
        if let Some(next) = next {
            if next.parent != id {
                *self.carriers.entry(next.parent).or_default() += 1;
            }
            self.wanted.insert(id, next);
        }
        true
    }
    /// Keep the authored index incremental; motion never rescans the world.
    pub fn update(&mut self, bricks: &bri_world::Bricks) -> bool {
        if self.bricks.as_ref().is_some_and(|old| old.ptr_eq(bricks)) {
            return false;
        }
        let mut changed = false;
        match self.bricks.replace(bricks.clone()) {
            Some(old) => {
                for change in old.diff(bricks) {
                    self.visited += 1;
                    match change {
                        imbl::ordmap::DiffItem::Remove(id, _) => {
                            changed |= self.carriers.contains_key(id);
                            changed |= self.change(*id, None);
                        }
                        imbl::ordmap::DiffItem::Add(id, b)
                        | imbl::ordmap::DiffItem::Update { new: (id, b), .. } => {
                            changed |= self.carriers.contains_key(id);
                            changed |= self.change(*id, Self::music(*id, b));
                        }
                    }
                }
            }
            None => {
                self.full_scans += 1;
                self.visited += bricks.len() as u64;
                for (id, brick) in bricks {
                    self.change(*id, Self::music(*id, brick));
                }
                changed = true;
            }
        }
        changed
    }
    pub fn wanted(&self) -> &BTreeMap<u64, MusicSource> {
        &self.wanted
    }
}
struct BrickMusicVoice {
    source: MusicSource,
    position: [f32; 3],
    handle: SoundHandle,
    death: Option<u64>,
}

pub struct ClientAudio {
    runtime: AudioRuntime,
    pending: VecDeque<(String, Placement, Voice)>,
    contact_pending: VecDeque<(String, [f32; 3], u64, Voice)>,
    speech_pending: VecDeque<(u64, String, [f32; 3], Voice)>,
    speech: BTreeMap<u64, SpeechPlayback>,
    speech_positions: BTreeMap<u64, [f32; 3]>,
    speech_muted: BTreeSet<u64>,
    section_audio: bool,
    pub warnings: BTreeSet<String>,
    pub dropped: u64,
    pub server_dropped: u64,
    pub requested: BTreeMap<String, u64>,
    prefs: Prefs,
    /// Bounded playback owns removed-source metadata until visible debris retires.
    music: BTreeMap<u64, BrickMusicVoice>,
    music_dirty: bool,
    /// The music bricks the world has.
    pub music_bricks: MusicBricks,
    /// Looping image state sounds (spray hiss, push broom) keyed by
    /// (player, hand); they play only while that state lasts.
    image_loops: BTreeMap<(u64, u8), (String, SoundHandle)>,
    /// Vehicle engine loops keyed by vehicle id; see [`engine_loop`].
    engines: BTreeMap<u64, (String, SoundHandle)>,
    /// Effective RPM per vehicle for the simulated transmission
    /// ([`EngineRpm`]). Presentational only.
    pub(crate) engine_rpms: BTreeMap<u64, EngineRpm>,
    /// Held actor sounds, including voices completing a cancellable release.
    held: BTreeMap<u64, HeldVoice>,
    /// Projectile `sound` loops keyed by projectile id.
    projectiles: BTreeSet<u64>,
    /// The player's master volume, before any background mute.
    master: f32,
    mute_in_background: bool,
    focused: bool,
    /// Tick of the last brick break heard; see [`BREAK_SOUND_GAP_MS`].
    last_break: Option<u64>,
    /// Sounds Add-On weapons packs ship, by lower-case profile, with their
    /// volume: played in place of a bank sound of the same name.
    pack_sounds: BTreeMap<String, (Arc<SoundAsset>, f32)>,
    pack_sound_variants: BTreeMap<String, Vec<SoundChoice>>,
    pack_environments: BTreeMap<String, bri_weapons::SoundEnvironment>,
    /// Music tracks marked `stream_only` that are not on disk yet, by
    /// lower-case profile: what the host streams when a rule asks.
    pack_sounds_streaming: BTreeMap<String, StreamSpec>,
    /// The streamed tracks whose feed is open, by lower-case profile: the
    /// pump decodes as the host serves, and a replay rewinds it.
    streamed: BTreeMap<String, StreamedTrack>,
    acoustic_voices: BTreeMap<SoundHandle, AcousticVoice>,
    enclosure_probe: crate::sound_carry::EnclosureProbe,
    exposure: crate::sound_carry::Exposure,
    sound_choice_counter: u64,
    /// [`PreparedSounds`]' reasons for the pack sounds that did not load.
    pack_sound_failures: BTreeMap<String, String>,
    /// Drop-in music tracks of the content root's `addons/music` folder, by
    /// lower-case id: files no package owns, decoded when first asked for.
    dropin_music: BTreeMap<String, PathBuf>,
    /// Drop-in tracks already decoded, by lower-case id, so a replay does
    /// not decode the file again; at most 32 stay.
    dropin_cache: BTreeMap<String, Arc<SoundAsset>>,
    /// Drop-in tracks whose file failed to decode once, by lower-case id:
    /// warned about once, then skipped in silence, as v20 skipped a
    /// joiner's missing track.
    dropin_failed: BTreeSet<String>,
    /// The portals the listener hears through, as last sent.
    windows: Vec<bri_audio::Window>,
    /// The track an Add-On rule plays ([`ClientAudio::play_music`]).
    rule_music: Option<RuleMusic>,
    /// A rule's music held until its aligned start moment
    /// ([`ClientAudio::schedule_music`]): the wait that lets the room start
    /// streamed and disk tracks together.
    scheduled_music: Option<(bri_sim::session::MusicPlay, Instant)>,
    /// How long [`ClientAudio::schedule_music`] waits before the start
    /// ([`MUSIC_ALIGN_LEAD`]); tests shrink it to observe the wait.
    music_align_lead: Duration,
    /// The ambient beds Add-On rules play, by key
    /// ([`ClientAudio::play_ambient`]).
    rule_ambient: BTreeMap<String, RuleMusic>,
    /// One-shot sounds an Add-On rule started for this client, by the profile
    /// as issued; `stop_sound` cuts every handle under a name.
    rule_sounds: BTreeMap<String, Vec<SoundHandle>>,
    /// The world turned down by a rule ([`ClientAudio::set_world_volume`]).
    world_volume: Option<WorldVolume>,
    /// The looping positional sources a game mode asked for, by key ([`ClientAudio::sync_positional_sources`]).
    positional: BTreeMap<u64, PlayingSource>,
    /// Sounds placed in the world that have not yet had their way to the listener judged ([`ClientAudio::hear_world`]).
    fresh_world: Vec<(SoundHandle, [f32; 3])>,
    /// The reverb room last set, to send only changes.
    room: Room,
}
/// A looping sound a game mode places in the world and keeps current ([`ClientAudio::sync_positional_sources`]). Distances are in world
/// units; the sound fades by inverse distance, full inside `reference_distance` and silent beyond `max_distance`.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionalSource {
    /// Identifies the source across ticks (the emitting actor).
    pub key: u64,
    pub sound: String,
    pub position: [f32; 3],
    /// Linear volume multiple of the sound's own.
    pub volume: f32,
    /// Playback rate multiple.
    pub pitch: f32,
    pub reference_distance: f32,
    pub max_distance: f32,
}
impl PositionalSource {
    /// Whether `other` can be the same playing voice, moved and re-volumed, rather than a restart.
    fn same_voice(&self, other: &Self) -> bool {
        self.sound == other.sound
            && self.pitch == other.pitch
            && self.reference_distance == other.reference_distance
            && self.max_distance == other.max_distance
    }
}
struct PlayingSource {
    handle: SoundHandle,
    pack_volume: f32,
    source: PositionalSource,
}
/// Completion events normally end speech. The decoded clip's duration is a
/// finite fallback if an overloaded audio event ring loses that terminal event.
struct SpeechPlayback {
    handle: SoundHandle,
    remaining: f64,
    offset: [f32; 3],
}

struct HeldVoice {
    sound: String,
    handle: SoundHandle,
    active: bool,
    position: [f32; 3],
}
/// A rule's music track as it plays, fading in over `fade` seconds.
struct RuleMusic {
    handle: SoundHandle,
    volume: f32,
    fade: f32,
    elapsed: f32,
}
struct AcousticVoice {
    at: Option<[f32; 3]>,
    intent: Option<bri_weapons::SoundEnvironment>,
    sent: Option<bri_audio::Acoustics>,
    remaining: Option<f64>,
}
/// How near an Add-On weapon sound plays at full volume, and how far it
/// carries, in world units: v20's `AudioClose3d`/`AudioDefault3d` range.
/// Most world sounds waiting to have their way to the listener judged; past it they play as authored.
const FRESH_WORLD_LIMIT: usize = 256;
const PACK_SOUND_RANGE: (f32, f32) = (10.0, 60.0);
/// v20's client schedules a `BrickBreakSoundEvent` for a dying brick only
/// when its death time is at least 80 ms from the last one scheduled, for
/// any brick (`blocklandv20.exe` 0x539c10-0x539c57, last time at 0x81ac44).
/// A chain kill or blast of many bricks is therefore one break sound, heard
/// at the first brick.
pub const BREAK_SOUND_GAP_MS: u64 = 80;
/// Attached-sound entity keys for projectiles, apart from other entities.
fn projectile_entity(id: u64) -> EntityKey {
    EntityKey(id | 1 << 63)
}

impl ClientAudio {
    /// Load the native audio pack. Add-On-stored clips (a manifest entry
    /// with `addon_dir`) need [`ClientAudio::load_with_root`] instead.
    pub fn load(path: &Path, settings: &mut Settings, output: OutputKind) -> Result<Self> {
        Self::load_with_root(path, None, settings, output)
    }

    /// Like [`ClientAudio::load`], plus the content root Add-On-stored clips
    /// resolve against. Production passes `ContentPaths::root`; synthetic
    /// packs never carry `addon_dir` entries and need no root.
    pub fn load_with_root(
        path: &Path,
        content_root: Option<&Path>,
        settings: &mut Settings,
        output: OutputKind,
    ) -> Result<Self> {
        let bank = Arc::new(SoundBank::load(
            path,
            &BankOptions {
                content_root: content_root.map(Path::to_path_buf),
                ..BankOptions::default()
            },
        )?);
        let d = bank.defaults();
        let values = [
            ("$pref::Audio::masterVolume", d.master_volume.to_string()),
            (
                "$pref::Audio::channelVolume1",
                d.channel_volumes[1].to_string(),
            ),
            (
                "$pref::Audio::channelVolume2",
                d.channel_volumes[2].to_string(),
            ),
            (
                "$pref::Audio::PlayMusic",
                u8::from(d.play_music).to_string(),
            ),
            (
                "$pref::Audio::MenuSounds",
                u8::from(d.menu_sounds).to_string(),
            ),
            (
                "$pref::Audio::PlayBrickMoveSound",
                u8::from(d.play_brick_move_sound).to_string(),
            ),
            (
                "$pref::Audio::PlayBrickPlantSound",
                u8::from(d.play_brick_plant_sound).to_string(),
            ),
            (
                "$pref::Audio::PlantErrorSound",
                u8::from(d.plant_error_sound).to_string(),
            ),
        ];
        for (key, value) in values {
            if !settings.prefs.keys().any(|k| k.eq_ignore_ascii_case(key)) {
                settings.prefs.insert(key.into(), value);
            }
        }
        let mut warnings = BTreeSet::new();
        // Soft voice budget (bionic/audio-budget): the loudest 16 voices — the
        // vanilla full-mix budget — keep their authored gain and stereo pan, so
        // loud, close sounds stay as legible as ever instead of muddying.
        // Voices ranked past that budget up to the hard cap of 48 are demoted
        // rather than ignored: attenuated per rank (-3 dB each) and folded to a
        // centred pan, so distant, quiet sounds drop out of the stereo field
        // before they are dropped. Past the hard cap the vanilla culling rules
        // still apply. Tuning per
        // docs/progress/2026-11-15-audio-soft-voice-budget.md; see VoicePolicy
        // in crates/audio/src/engine.rs.
        let mut config = RuntimeConfig::default();
        config.engine.voices.max_real_voices = 16;
        config.engine.voices.max_mixed_voices = 48;
        config.engine.voices.demotion_gain_per_rank = 0.708;
        let runtime = if output == OutputKind::Device {
            let (runtime, error) = AudioRuntime::open_or_null(bank, config.clone());
            if let Some(error) = error {
                warnings.insert(format!("Audio device unavailable: {error}"));
            }
            runtime
        } else {
            AudioRuntime::new(bank, config, output)?
        };
        let mut audio = Self {
            runtime,
            pending: VecDeque::new(),
            contact_pending: VecDeque::new(),
            speech_pending: VecDeque::new(),
            speech: BTreeMap::new(),
            speech_positions: BTreeMap::new(),
            speech_muted: BTreeSet::new(),
            section_audio: false,
            warnings,
            dropped: 0,
            server_dropped: 0,
            requested: BTreeMap::new(),
            prefs: Prefs::default(),
            music: BTreeMap::new(),
            music_dirty: false,
            music_bricks: MusicBricks::default(),
            rule_music: None,
            scheduled_music: None,
            music_align_lead: MUSIC_ALIGN_LEAD,
            rule_ambient: BTreeMap::new(),
            rule_sounds: BTreeMap::new(),
            world_volume: None,
            positional: BTreeMap::new(),
            fresh_world: Vec::new(),
            room: Room::DRY,
            projectiles: BTreeSet::new(),
            image_loops: BTreeMap::new(),
            engines: BTreeMap::new(),
            engine_rpms: BTreeMap::new(),
            held: BTreeMap::new(),
            master: 1.,
            mute_in_background: false,
            focused: true,
            last_break: None,
            pack_sounds: BTreeMap::new(),
            pack_sound_variants: BTreeMap::new(),
            pack_environments: BTreeMap::new(),
            pack_sounds_streaming: BTreeMap::new(),
            streamed: BTreeMap::new(),
            acoustic_voices: BTreeMap::new(),
            enclosure_probe: Default::default(),
            exposure: Default::default(),
            sound_choice_counter: 0,
            pack_sound_failures: BTreeMap::new(),
            dropin_music: BTreeMap::new(),
            dropin_cache: BTreeMap::new(),
            dropin_failed: BTreeSet::new(),
            windows: Vec::new(),
        };
        audio.apply_settings(settings);
        Ok(audio)
    }
    fn record(&mut self, result: std::result::Result<(), AudioError>) {
        if let Err(error) = result {
            report_fallback(&error);
            // Keep diagnostics bounded even for a malformed remote catalog.
            if self.warnings.len() < 64 {
                self.warnings.insert(error.to_string());
            }
        }
    }
    pub fn apply_settings(&mut self, settings: &Settings) {
        self.prefs = Prefs::new(&BTreeMap::new(), &settings.prefs);
        self.master = volume(&self.prefs, "$pref::Audio::masterVolume");
        self.mute_in_background = self.prefs.bool_or(MUTE_IN_BACKGROUND, false);
        self.apply_master();
        for (key, channel) in [
            ("$pref::Audio::channelVolume1", "shell"),
            ("$pref::Audio::channelVolume2", "sim"),
            (MUSIC_VOLUME, "music"),
        ] {
            let result = self
                .runtime
                .apply_ui_volume(channel, volume(&self.prefs, key))
                .map(|_| ());
            self.record(result);
        }
        let result = self
            .runtime
            .set_music_enabled(self.prefs.bool_or("$pref::Audio::PlayMusic", true));
        self.record(result);
    }
    /// The master gain the player chose, silenced while the game is in the
    /// background when they asked for that.
    fn apply_master(&mut self) {
        let muted = self.mute_in_background && !self.focused;
        let value = if muted { 0. } else { self.master };
        let result = self.runtime.apply_ui_volume("master", value).map(|_| ());
        self.record(result);
    }
    /// The game window gained or lost focus.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        self.apply_master();
    }
    pub fn set_volume(&mut self, channel: &str, value: f32) -> Result<()> {
        anyhow::ensure!(
            value.is_finite() && (0.0..=1.).contains(&value),
            "Invalid audio volume"
        );
        if channel == "master" {
            self.master = value;
            self.apply_master();
            return Ok(());
        }
        anyhow::ensure!(
            self.runtime.apply_ui_volume(channel, value)?,
            "Unknown audio channel"
        );
        Ok(())
    }
    pub fn trigger(&mut self, key: &str, placement: Placement) {
        let permitted = match key {
            "brick.plant" => self
                .prefs
                .bool_or("$pref::Audio::PlayBrickPlantSound", true),
            "brick.move" | "brick.rotate" => {
                self.prefs.bool_or("$pref::Audio::PlayBrickMoveSound", true)
            }
            key if key.starts_with("ui.menu_note.") => {
                self.prefs.bool_or("$pref::Audio::MenuSounds", true)
            }
            _ => true,
        };
        if !permitted {
            return;
        }
        if let Some(id) = self.runtime.bank().trigger(key).map(str::to_string) {
            self.enqueue(id, placement, key, Voice::AS_AUTHORED);
        } else if self.warnings.len() < 64 {
            self.warnings
                .insert(format!("Unbound audio trigger: {key}"));
        }
    }
    /// Play a sound from outside the pack (an Add-On's own clip).
    pub fn play_asset(
        &mut self,
        asset: Arc<bri_audio::SoundAsset>,
        placement: Placement,
        gain: f32,
    ) {
        if self.runtime.play_asset(asset, placement, gain).is_err() {
            self.dropped = self.dropped.saturating_add(1);
        }
    }
    pub fn profile(&mut self, profile: &str, placement: Placement) {
        self.enqueue(profile.into(), placement, profile, Voice::AS_AUTHORED);
    }
    /// `profile` at `volume` times its own, an Add-On's choice.
    pub fn profile_scaled(&mut self, profile: &str, placement: Placement, volume: f32) {
        let voice = Voice {
            volume,
            ..Voice::AS_AUTHORED
        };
        self.enqueue(profile.into(), placement, profile, voice);
    }
    /// `profile` as an Add-On asked for it.
    pub fn profile_shaped(&mut self, profile: &str, placement: Placement, voice: Voice) {
        self.enqueue(profile.into(), placement, profile, voice);
    }
    /// `stop_sound`: cut every instance of a rule-started profile playing
    /// here, with a short fade so the cut doesn't click; matching queued cues are cancelled and
    /// other profiles are untouched.
    pub fn stop_profile(&mut self, profile: &str) {
        self.pending.retain(|(id, _, _)| id != profile);
        let Some(handles) = self.rule_sounds.remove(profile) else {
            return;
        };
        for handle in handles {
            // 50 ms: imperceptible as "still playing", no click on the cut.
            let result = self.runtime.stop_with_fade(handle, 0.05);
            self.record(result);
        }
    }
    /// Bounded local cosmetic starts. No backlog survives a tick or session reset.
    /// Unknown profiles are silent; this path never guesses a bank fallback.
    pub fn contact_profile(&mut self, profile: &str, point: [f32; 3], seed: u64) {
        self.contact_shaped(profile, point, seed, Voice::AS_AUTHORED);
    }
    /// Same shared local-start budget, with bounded presentation variation.
    pub fn contact_shaped(&mut self, profile: &str, point: [f32; 3], seed: u64, voice: Voice) {
        if self.contact_pending.len() >= 16
            || !voice.volume.is_finite()
            || !(0.0..=1.0).contains(&voice.volume)
            || !voice.pitch.is_finite()
            || !(0.8..=1.25).contains(&voice.pitch)
            || !voice.radius.is_finite()
            || !(0.0..=100.0).contains(&voice.radius)
            || profile.is_empty()
            || profile.len() > 256
            || !point.iter().all(|v| v.is_finite())
        {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        self.contact_pending
            .push_back((profile.to_owned(), point, seed, voice));
    }
    fn enqueue(&mut self, id: String, placement: Placement, label: &str, voice: Voice) {
        if self.pending.len() == bri_sim::presentation::MAX_CUES {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        // Only native host-bound IDs reach here; counts are diagnostic rather than a replay log.
        if self.requested.len() < 512 || self.requested.contains_key(label) {
            *self.requested.entry(label.into()).or_default() += 1;
        }
        self.pending.push_back((id, placement, voice));
    }
    pub fn cue(&mut self, cue: &Cue) {
        let key = match &cue.kind {
            CueKind::BrickSectionRetired { .. }
            | CueKind::BrickSectionReady { .. }
            | CueKind::WeaponEffect { .. }
            | CueKind::WeaponAnimation { .. }
            | CueKind::WeaponShell { .. }
            | CueKind::ScreenFlash { .. }
            | CueKind::Beam { .. }
            | CueKind::Tracer { .. }
            | CueKind::Decal { .. }
            | CueKind::MoverDecal { .. }
            | CueKind::BodyFlash { .. }
            | CueKind::BodyShell { .. } => return,
            CueKind::SoundShaped {
                speaker,
                profile,
                volume,
                pitch,
                radius,
            } => {
                let voice = Voice {
                    volume: *volume,
                    pitch: *pitch,
                    radius: *radius,
                };
                if let Some(actor) = speaker {
                    if !self.speech_muted.contains(actor)
                        && !self.is_looping(profile)
                        && self.speech_pending.len() < 64
                    {
                        self.speech_pending.push_back((
                            *actor,
                            profile.clone(),
                            cue.position,
                            voice,
                        ));
                    }
                } else {
                    self.profile_shaped(profile, Placement::World(cue.position), voice);
                }
                return;
            }
            CueKind::WeaponSound { profile } => {
                // A looping state sound belongs to the state, not to its
                // entry; `sync_image_loops` owns it.
                if !self.is_looping(profile) {
                    self.profile(profile, Placement::World(cue.position));
                }
                return;
            }
            CueKind::Jump { sound } => {
                self.body_sound(sound.as_deref(), "player.jump", cue.position);
                return;
            }
            CueKind::Plant => "brick.plant",
            // One break sound per `BREAK_SOUND_GAP_MS`, at the brick
            // (the event plays at the ghost brick's own transform).
            CueKind::BrickKill { death, .. } => {
                // Replaced material makes no break sound. A section's coherent
                // local start owns its snap, not each streamed delivery batch.
                if self.section_audio
                    && matches!(
                        death,
                        bri_sim::presentation::BrickDeath::Section { .. }
                            | bri_sim::presentation::BrickDeath::Partition
                    )
                {
                    return;
                }
                let gap = BREAK_SOUND_GAP_MS * u64::from(bri_weapons::TICK_HZ);
                if self
                    .last_break
                    .is_some_and(|last| cue.tick.abs_diff(last) * 1000 < gap)
                {
                    return;
                }
                self.last_break = Some(cue.tick);
                self.trigger("brick.break", Placement::World(cue.position));
                return;
            }
            CueKind::Pain {
                cry: true, sound, ..
            } => {
                self.body_sound(sound.as_deref(), "player.pain_cry", cue.position);
                return;
            }
            CueKind::Death { sound, .. } => {
                self.body_sound(sound.as_deref(), "player.death_cry", cue.position);
                return;
            }
            // `mediumSplashSoundVelocity` 10, `hardSplashSoundVelocity` 20.
            CueKind::Water {
                entered: true,
                speed,
                ..
            } => match *speed {
                s if s >= 20.0 => "player.water.impact_hard",
                s if s >= 10.0 => "player.water.impact_medium",
                _ => "player.water.impact_easy",
            },
            // The server sends an exit only past `exitSplashSoundVelocity`.
            CueKind::Water { .. } => "player.water.exit",
            // Emote, spawn and corpse sounds belong to their explosions.
            CueKind::Pain { .. }
            | CueKind::Burn { .. }
            | CueKind::Emote { .. }
            | CueKind::VehicleEffect { .. } => return,
            // The engine explosion operation sounds like v20's rocket.
            CueKind::Explosion { .. } => {
                self.profile("rocketExplodeSound", Placement::World(cue.position));
                return;
            }
            // PlayerTeleportExplosion has no `soundProfile`.
            CueKind::Teleport { .. } => return,
            CueKind::VehicleSound { sound, .. } => {
                if sound.contains('.') {
                    self.trigger(sound, Placement::World(cue.position));
                } else {
                    self.profile(sound, Placement::World(cue.position));
                }
                return;
            }
        };
        self.trigger(key, Placement::World(cue.position));
    }
    /// A player's jump or cry: its archetype's own `sound`, an empty one
    /// none, else the standard player's `standard` trigger.
    fn body_sound(&mut self, sound: Option<&str>, standard: &str, at: [f32; 3]) {
        match sound {
            Some("") => {}
            Some(profile) => self.profile(profile, Placement::World(at)),
            None => self.trigger(standard, Placement::World(at)),
        }
    }
    /// Keep one positional loop per music brick in step with the world.
    pub(crate) fn observe_music_deaths(&mut self, cues: &[bri_sim::presentation::Cue]) {
        for cue in cues {
            if let bri_sim::presentation::CueKind::BrickKill { brick, .. } = cue.kind {
                self.music_dirty = true;
                if let Some(voice) = self.music.get_mut(&brick) {
                    voice.death = Some(cue.id);
                }
            }
        }
    }
    pub(crate) fn sync_music_with_debris(
        &mut self,
        bricks: &bri_world::Bricks,
        debris: &crate::brick_debris::BrickDebris,
    ) {
        let changed = self.music_bricks.update(bricks);
        if self.music.is_empty() && self.music_bricks.wanted.is_empty() {
            self.music_dirty = false;
            return;
        }
        let frames = debris.attachment_frames(|id| {
            self.music.contains_key(&id)
                || self.music_bricks.wanted.contains_key(&id)
                || self.music_bricks.carriers.contains_key(&id)
        });
        self.sync_music_frames(bricks, &frames, |id| debris.is_dead(id), changed);
    }
    fn sync_music_frames(
        &mut self,
        bricks: &bri_world::Bricks,
        frames: &BTreeMap<u64, crate::brick_debris::AttachmentFrame>,
        dead: impl Fn(u64) -> bool,
        changed: bool,
    ) {
        let dirty = std::mem::take(&mut self.music_dirty);
        let mut refresh = changed || dirty;
        let mut stale = Vec::new();
        let mut updates = Vec::new();
        for (&id, voice) in &mut self.music {
            if let Some(source) = self.music_bricks.wanted.get(&id) {
                if source.sound != voice.source.sound {
                    stale.push(id);
                    continue;
                }
                if &voice.source != source {
                    voice.source.clone_from(source);
                }
                if bricks
                    .get(&id)
                    .is_some_and(|b| !b.damage_hidden && !dead(id))
                {
                    voice.death = None;
                }
            } else if bricks.contains_key(&id) {
                // A live authored source explicitly had its sound removed.
                stale.push(id);
                continue;
            }
            let delta = crate::brick_debris::attachment_delta(
                id,
                voice.source.parent,
                bricks,
                frames,
                voice.death,
                &dead,
            );
            if let Some(delta) = delta {
                let position = delta
                    .transform_point3(voice.source.position.into())
                    .to_array();
                if position != voice.position {
                    updates.push((id, voice.handle, position));
                }
            } else {
                stale.push(id);
            }
        }
        for (id, handle, position) in updates {
            let result = self.runtime.set_source_position(handle, position);
            if result.is_ok() {
                self.music.get_mut(&id).unwrap().position = position;
            }
            self.record(result);
        }
        for id in stale {
            let result = self.runtime.stop_with_fade(self.music[&id].handle, 0.2);
            if result.is_ok() {
                self.music.remove(&id);
                refresh = true;
            }
            self.record(result);
        }
        // Stable static playback or moving existing sources cost at most 64
        // voices. Refill only after an authored/cue/eligibility change.
        if !refresh {
            return;
        }
        let wanted: Vec<_> = self
            .music_bricks
            .wanted
            .iter()
            .filter(|(id, _)| !self.music.contains_key(id))
            .filter_map(|(&id, source)| {
                let delta = crate::brick_debris::attachment_delta(
                    id,
                    source.parent,
                    bricks,
                    frames,
                    None,
                    &dead,
                )?;
                Some((
                    id,
                    source.clone(),
                    delta.transform_point3(source.position.into()).to_array(),
                ))
            })
            .take(64 - self.music.len())
            .collect();
        for (id, source, position) in wanted {
            let result = self.runtime.play(&source.sound, Placement::World(position));
            // The bank holds only the audio pack's clips: a track from the
            // music folder decodes from its file now and plays at the brick.
            let result = match result {
                Err(AudioError::UnknownSound(track))
                    if self.dropin_music.contains_key(&track.to_ascii_lowercase()) =>
                {
                    self.brick_dropin(&track, position)
                }
                other => other,
            };
            match result {
                Ok(handle) => {
                    self.music.insert(
                        id,
                        BrickMusicVoice {
                            source,
                            position,
                            handle,
                            death: None,
                        },
                    );
                }
                Err(error) => {
                    self.music_dirty |= matches!(&error, AudioError::QueueFull);
                    self.record(Err(error));
                }
            }
        }
    }
    /// A drop-in track of the music folder at a music brick: its clip
    /// decoded from the folder, shaped like the bank's music-brick loops —
    /// looping, on the music bus, out to the 10-to-30 unit reach every v20
    /// music loop carries. A file that does not decode plays nothing: its
    /// one warning came from [`Self::dropin_asset`], and the recorded error
    /// is the bank's, as the rule music paths record it.
    fn brick_dropin(&mut self, track: &str, position: [f32; 3]) -> Result<SoundHandle, AudioError> {
        let (asset, volume) = self
            .dropin_asset(track)
            .ok_or_else(|| AudioError::UnknownSound(track.to_string()))?;
        let asset = Arc::new({
            let mut shaped = asset.as_music(true);
            shaped.playback.spatial = Some(bri_audio::schema::Spatial {
                reference_distance: 10.0,
                max_distance: 30.0,
                falloff: bri_audio::schema::Falloff::Linear,
            });
            shaped
        });
        self.runtime
            .play_asset(asset, Placement::World(position), volume)
    }
    /// Hold a rule's music request until its aligned start moment: every
    /// client waits the same lead ([`MUSIC_ALIGN_LEAD`]) after the request
    /// arrives, so streamed feeds and on-disk tracks alike begin the song at
    /// the same instant instead of as each feed happens to be ready. A later
    /// request replaces the waiting one; a stop passes through at once and
    /// forgets anything waiting.
    pub fn schedule_music(&mut self, play: bri_sim::session::MusicPlay) {
        if play.track.is_none() {
            self.scheduled_music = None;
            self.play_music(&play);
            return;
        }
        self.scheduled_music = Some((play, Instant::now() + self.music_align_lead));
    }
    /// Play an Add-On rule's music track at the ears on the music bus,
    /// replacing the one before, or stop it (`track` none); either fades
    /// over `fade` seconds. The track is a pack sound or the bank's.
    pub fn play_music(&mut self, play: &bri_sim::session::MusicPlay) {
        if let Some(old) = self.rule_music.take() {
            let result = self.runtime.stop_with_fade(old.handle, play.fade);
            self.record(result);
        }
        let Some(track) = &play.track else {
            return;
        };
        let key = track.to_ascii_lowercase();
        // A track whose feed is open plays from its pump: while the header
        // is arriving the request waits in the track; once it has played
        // once, a replay rewinds the pump so it starts over from the top.
        if self.streamed.contains_key(&key) {
            let start = {
                let live = self.streamed.get_mut(&key).expect("checked above");
                live.pump.set_looping(play.looping);
                if !live.ready {
                    live.pending = Some(play.clone());
                    return;
                }
                if live.played && !live.pump.rewind() {
                    false
                } else {
                    live.played = true;
                    true
                }
            };
            if !start {
                // The pump is gone: evict the track so the next request
                // fetches it fresh. This one fails like a missing sound.
                self.evict_stream(&key, "it could not restart");
            }
        }
        let found = match self.pack_asset(track) {
            Some(asset) => Ok(asset),
            None => {
                let banked = self.runtime.bank().resolve(track).map(|a| (a.clone(), 1.0));
                match banked {
                    Ok(found) => Ok(found),
                    // A drop-in track of the music folder decodes now.
                    Err(error) => self.dropin_asset(track).ok_or(error),
                }
            }
        };
        let (asset, volume) = match found {
            Ok(found) => found,
            Err(error) => return self.record(Err(error)),
        };
        let volume = volume
            * if play.volume.is_finite() {
                play.volume.clamped(0.0, 1.0)
            } else {
                0.0
            };
        let fade = play.fade.max(0.0);
        // Music is an explicit track, including quiet one-shots: fade from
        // silence without an initial burst to satisfy effects-voice culling.
        let start = if fade == 0.0 { 1.0 } else { 0.0 };
        let asset = Arc::new(asset.as_music(play.looping));
        match self
            .runtime
            .play_asset(asset, Placement::Listener, volume * start)
        {
            Ok(handle) => {
                self.rule_music = Some(RuleMusic {
                    handle,
                    volume,
                    fade,
                    elapsed: 0.0,
                });
            }
            Err(error) => self.record(Err(error)),
        }
    }
    /// Turn the world's sounds down as an Add-On rule asks, replacing any
    /// before; the ramp runs in [`ClientAudio::update`].
    pub fn set_world_volume(&mut self, set: bri_sim::session::WorldVolumeSet) {
        self.world_volume = Some(WorldVolume { set, elapsed: 0.0 });
    }
    /// Play an Add-On rule's ambient bed under its key on the effects bus,
    /// looping at the ears or at a point in the world, replacing the bed
    /// under that key, or stop it (`track` none); either fades over
    /// `fade` seconds.
    pub fn play_ambient(&mut self, play: &bri_sim::session::AmbientPlay) {
        if let Some(old) = self.rule_ambient.remove(&play.key) {
            if let Some(voice) = self.acoustic_voices.get_mut(&old.handle) {
                voice.remaining = Some(f64::from(play.fade.max(0.0)) + 1.0);
            }
            let result = self.runtime.stop_with_fade(old.handle, play.fade);
            self.record(result);
        }
        let Some(track) = &play.track else {
            return;
        };
        let found = match self.pack_asset(track) {
            Some(asset) => Ok(asset),
            None => {
                let banked = self.runtime.bank().resolve(track).map(|a| (a.clone(), 1.0));
                match banked {
                    Ok(found) => Ok(found),
                    // A drop-in track of the music folder decodes now.
                    Err(error) => self.dropin_asset(track).ok_or(error),
                }
            }
        };
        let (asset, volume) = match found {
            Ok(found) => found,
            Err(error) => return self.record(Err(error)),
        };
        let volume = volume * play.volume.clamped(0.0, 1.0);
        let fade = play.fade.max(0.0);
        let start = if fade == 0.0 { 1.0 } else { 0.0 };
        let (placement, range) = match play.at {
            Some(at) => (Placement::World(at), Some(play.range)),
            None => (Placement::Listener, None),
        };
        let asset = Arc::new(asset.as_ambient(range));
        let profile = asset.id.to_string();
        match self.runtime.play_asset(asset, placement, volume * start) {
            Ok(handle) => {
                self.track_acoustics(handle, &profile, play.at, None);
                self.rule_ambient.insert(
                    play.key.clone(),
                    RuleMusic {
                        handle,
                        volume,
                        fade,
                        elapsed: 0.0,
                    },
                );
            }
            Err(error) => self.record(Err(error)),
        }
    }
    /// Make the looping positional sources playing match `sources`: a key not yet playing starts, one still wanted is moved and
    /// re-volumed, one no longer listed stops. A game mode calls this each tick with whatever its actors currently emit, so a
    /// source follows its actor and ends when the actor does. A sound no package offers is a counted fallback, not an error.
    pub fn sync_positional_sources(&mut self, sources: &[PositionalSource]) {
        let wanted: BTreeSet<u64> = sources.iter().map(|s| s.key).collect();
        let gone: Vec<u64> = self
            .positional
            .keys()
            .copied()
            .filter(|key| !wanted.contains(key))
            .collect();
        for key in gone {
            if let Some(old) = self.positional.remove(&key) {
                let result = self.runtime.stop(old.handle);
                self.record(result);
            }
        }
        for source in sources {
            if let Some(playing) = self.positional.get(&source.key) {
                if playing.source.same_voice(source) {
                    let (handle, scale) = (playing.handle, playing.pack_volume);
                    let moved = self
                        .runtime
                        .set_source_position(handle, source.position)
                        .and_then(|()| {
                            self.runtime
                                .set_voice_params(handle, scale * source.volume, 1.0)
                        });
                    self.record(moved);
                    if let Some(playing) = self.positional.get_mut(&source.key) {
                        playing.source = source.clone();
                    }
                    continue;
                }
                if let Some(old) = self.positional.remove(&source.key) {
                    let result = self.runtime.stop(old.handle);
                    self.record(result);
                }
            }
            let found = match self.pack_asset(&source.sound) {
                Some(found) => Ok(found),
                None => self
                    .runtime
                    .bank()
                    .resolve(&source.sound)
                    .map(|asset| (asset.clone(), 1.0)),
            };
            let (asset, pack_volume) = match found {
                Ok(found) => found,
                Err(error) => {
                    self.record(Err(error));
                    continue;
                }
            };
            let asset = Arc::new(asset.placed(
                source.reference_distance,
                source.max_distance,
                source.pitch,
                bri_audio::schema::Falloff::InverseClamped,
            ));
            match self.runtime.play_asset(
                asset,
                Placement::World(source.position),
                pack_volume * source.volume,
            ) {
                Ok(handle) => {
                    self.positional.insert(
                        source.key,
                        PlayingSource {
                            handle,
                            pack_volume,
                            source: source.clone(),
                        },
                    );
                }
                Err(error) => self.record(Err(error)),
            }
        }
    }
    /// Whether `profile` names a sound this client can play: an Add-On
    /// pack's own that loaded, else the bank's ([`Self::start`]).
    pub fn has_sound(&self, profile: &str) -> bool {
        self.pack_sounds.contains_key(&profile.to_ascii_lowercase())
            || self.runtime.bank().resolve(profile).is_ok()
    }
    pub fn is_looping(&self, profile: &str) -> bool {
        match self.pack_sounds.get(&profile.to_ascii_lowercase()) {
            Some((asset, _)) => asset.playback.looping,
            None => self
                .runtime
                .bank()
                .resolve(profile)
                .is_ok_and(|asset| asset.playback.looping),
        }
    }
    /// Decode the sounds `pack` ships (Add-On weapons): each from the
    /// directory of the package that declares it — an Add-On's from
    /// `content_root` joined with its stamped `dir`, the base game's from
    /// `root` (the base weapons folder). A sound that fails to load is a
    /// warning, never an error: its weapon plays silently.
    pub fn set_pack_sounds(&mut self, content_root: &Path, pack: &bri_weapons::Pack, root: &Path) {
        self.install_pack_sounds(PreparedSounds::load(
            self.sound_bank(),
            content_root,
            pack,
            root,
        ));
    }
    /// Install the drop-in tracks of the content root's `addons/music` folder: a
    /// rule or a music brick may name any of them and [`Self::play_music`]
    /// decodes the file when it first plays. Replacing the set (the Music
    /// Files screen's Rescan): a track no longer in the folder stops
    /// playing, and the decode cache and failure marks clear so a replaced
    /// or repaired file is read afresh; tracks playing keep their asset.
    pub fn install_music_folder(&mut self, tracks: &[bri_package::music_folder::Track]) {
        self.dropin_music = tracks
            .iter()
            .map(|t| (t.id.to_ascii_lowercase(), t.path.clone()))
            .collect();
        self.dropin_cache.clear();
        self.dropin_failed.clear();
    }
    pub(crate) fn sound_bank(&self) -> Arc<SoundBank> {
        self.runtime.bank().clone()
    }
    pub(crate) fn install_pack_sounds(&mut self, prepared: PreparedSounds) {
        self.contact_pending.clear();
        self.section_audio = prepared.section_audio;
        self.pack_sounds = prepared.sounds;
        self.pack_sound_variants = prepared.variants;
        self.pack_environments = prepared.environments;
        self.pack_sounds_streaming = prepared.streaming;
        self.pack_sound_failures = prepared.failed;
        self.warnings.extend(
            prepared
                .warnings
                .into_iter()
                .take(64usize.saturating_sub(self.warnings.len())),
        );
    }
    /// The music track a rule asked for that this client does not hold but
    /// the host streams on demand (`stream_only`), or None: it plays from
    /// disk or not at all.
    pub fn stream_spec(&self, profile: &str) -> Option<&StreamSpec> {
        self.pack_sounds_streaming
            .get(&profile.to_ascii_lowercase())
    }
    /// Whether a streamed track's feed is open (first fetch or replay).
    pub fn has_stream(&self, profile: &str) -> bool {
        self.streamed.contains_key(&profile.to_ascii_lowercase())
    }
    /// Open a streamed track's feed: the pump starts decoding the bytes the
    /// host is about to send, and the track becomes a pack sound so playing
    /// it finds it like any other. The rule request itself waits in
    /// [`ClientAudio::schedule_music`] until its aligned moment, then
    /// [`ClientAudio::play_music`] finds the feed open (or its header on its
    /// way) like any request. Returns the pipe for the network feeder to
    /// fill; None when the feed is already open.
    pub fn begin_stream(
        &mut self,
        profile: &str,
        spec: &StreamSpec,
    ) -> Option<bri_audio::live::BytePipe> {
        let key = profile.to_ascii_lowercase();
        if self.streamed.contains_key(&key) {
            return None;
        }
        let pipe = bri_audio::live::BytePipe::new(bri_audio::live::MAX_STREAM_BYTES);
        let pump = bri_audio::live::Pump::start(pipe.clone(), "ogg");
        let asset = Arc::new(SoundAsset::live(profile, pump.clone()));
        self.pack_sounds.insert(key.clone(), (asset, spec.volume));
        self.streamed.insert(
            key,
            StreamedTrack {
                pump,
                ready: false,
                played: false,
                pending: None,
            },
        );
        Some(pipe)
    }
    /// Poll every open feed once: a header that arrived starts the request
    /// waiting on it, and a feed that failed evicts its track — the next
    /// request fetches it fresh.
    pub fn drain_streams(&mut self) {
        let mut started = Vec::new();
        let mut evicted = Vec::new();
        for (key, live) in self.streamed.iter_mut() {
            if !live.ready {
                match live.pump.ready_take() {
                    Some(Ok(_)) => live.ready = true,
                    Some(Err(reason)) => {
                        evicted.push((key.clone(), reason));
                        continue;
                    }
                    None => continue,
                }
            }
            // A failed feed ends the track here and now, whether or not its
            // voice started yet.
            match live.pump.state() {
                bri_audio::live::RingStatus::Failed(reason) => {
                    evicted.push((key.clone(), reason));
                }
                bri_audio::live::RingStatus::Stopped => {
                    evicted.push((key.clone(), "the stream ended".to_string()));
                }
                bri_audio::live::RingStatus::Running | bri_audio::live::RingStatus::Finished => {
                    if live.pending.is_some() {
                        started.push(key.clone());
                    }
                }
            }
        }
        for (key, reason) in evicted {
            self.evict_stream(&key, &reason);
        }
        for key in started {
            // The request waits in the track; play it like any other.
            let Some(play) = self
                .streamed
                .get_mut(&key)
                .and_then(|live| live.pending.take())
            else {
                continue;
            };
            self.play_music(&play);
        }
    }
    /// End one streamed track: its pump stops with the track, the live
    /// asset leaves the pack sounds, and the spec stays so the next request
    /// fetches the track fresh.
    fn evict_stream(&mut self, key: &str, reason: &str) {
        if let Some(live) = self.streamed.remove(key) {
            self.pack_sounds.remove(key);
            live.pump.stop();
            bri_console::warn(format!("Streamed music {key} stopped: {reason}"));
        }
    }
    /// End every open stream: the session is over. A fresh session refetches
    /// whatever its rules ask.
    pub fn drop_streams(&mut self) {
        for (key, live) in std::mem::take(&mut self.streamed) {
            self.pack_sounds.remove(&key);
            live.pump.stop();
        }
    }
    /// Start `profile`: an Add-On pack's own sound, else the bank's.
    fn start(
        &mut self,
        profile: &str,
        placement: Placement,
        voice: Voice,
    ) -> Result<SoundHandle, AudioError> {
        self.start_with_duration(profile, placement, voice)
            .map(|(handle, _)| handle)
    }
    fn start_with_duration(
        &mut self,
        profile: &str,
        placement: Placement,
        voice: Voice,
    ) -> Result<(SoundHandle, f64), AudioError> {
        let shaped = |asset: Arc<SoundAsset>| {
            if voice.pitch == 1.0 && voice.radius == 0.0 {
                asset
            } else {
                Arc::new(asset.shaped(voice.pitch, voice.radius))
            }
        };
        let (asset, volume) = match self.pack_asset(profile) {
            Some((asset, volume)) => (shaped(asset), volume * voice.volume),
            None => (
                shaped(self.runtime.bank().resolve(profile)?.clone()),
                voice.volume,
            ),
        };
        // A live track's length is unknown until its stream plays; the
        // engine holds silence when its ring runs dry, so nothing here
        // needs a length from it.
        let duration = match &asset.data {
            bri_audio::ClipData::Live(_) => f64::INFINITY,
            _ => {
                let frames = match &asset.data {
                    bri_audio::ClipData::Pcm(pcm) => pcm.frames() as u64,
                    bri_audio::ClipData::Stream(stream) => stream.frames,
                    bri_audio::ClipData::Live(_) => 0,
                };
                frames as f64
                    / f64::from(asset.data.sample_rate())
                    / f64::from(asset.playback.pitch)
            }
        };
        let profile_id = asset.id.to_string();
        let looping = asset.playback.looping;
        let handle = self.runtime.play_asset(asset, placement, volume)?;
        if self.pack_environments.contains_key(&profile_id) {
            let at = match placement {
                Placement::World(at) => Some(at),
                _ => None,
            };
            self.track_acoustics(
                handle,
                &profile_id,
                at,
                (!looping).then_some(duration + 0.1),
            );
        }
        if let Placement::World(at) = placement
            && self.fresh_world.len() < FRESH_WORLD_LIMIT
        {
            self.fresh_world.push((handle, at));
        }
        Ok((handle, duration))
    }
    fn track_acoustics(
        &mut self,
        handle: SoundHandle,
        profile: &str,
        at: Option<[f32; 3]>,
        remaining: Option<f64>,
    ) {
        let intent = self.pack_environments.get(profile).copied();
        if (at.is_some() || intent.is_some()) && self.acoustic_voices.len() < 512 {
            self.acoustic_voices.insert(
                handle,
                AcousticVoice {
                    at,
                    intent,
                    sent: None,
                    remaining,
                },
            );
        }
    }

    pub fn needs_exposure(&self) -> bool {
        self.acoustic_voices
            .values()
            .any(|voice| voice.intent.is_some())
    }

    pub fn needs_map_interior_context(&self) -> bool {
        self.acoustic_voices
            .values()
            .any(|voice| voice.intent == Some(bri_weapons::SoundEnvironment::Interior))
    }

    pub fn probe_exposure(
        &mut self,
        listener: [f32; 3],
        revision: u64,
        map_interior: bool,
        blocked: impl FnMut([f32; 3]) -> bool,
    ) {
        self.exposure = self
            .enclosure_probe
            .sample(listener, revision, map_interior, blocked);
    }
    /// Judge the way each world sound takes to the listener ([`bri_audio::Hearing`]) and cut its range to match: every looping
    /// source, and a sound just started once, where it began. `hearing_at` is asked for a point in the world. `room` is the
    /// reverb of the space the listener is in.
    pub fn hear_world(
        &mut self,
        mut hearing_at: impl FnMut([f32; 3]) -> bri_audio::Hearing,
        room: Room,
    ) {
        if room != self.room {
            self.room = room;
            let result = self.runtime.set_reverb(room);
            self.record(result);
        }
        let judged: Vec<(SoundHandle, bri_audio::Hearing)> = self
            .positional
            .values()
            .map(|playing| (playing.handle, playing.source.position))
            .chain(self.held.values().map(|v| (v.handle, v.position)))
            .chain(self.fresh_world.drain(..))
            .map(|(handle, at)| (handle, hearing_at(at)))
            .collect();
        for (handle, hearing) in judged {
            let result = self.runtime.set_voice_hearing(handle, hearing);
            self.record(result);
        }
        let mut commands = Vec::new();
        for (&handle, voice) in &mut self.acoustic_voices {
            let hearing = voice.at.map(&mut hearing_at);
            if let Some(hearing) = hearing {
                commands.push((handle, Some(hearing), None));
            }
            let acoustic = self.exposure.acoustics(
                voice.intent,
                hearing.is_some_and(|hearing| hearing != bri_audio::Hearing::CLEAR),
            );
            if voice.sent != Some(acoustic) {
                commands.push((handle, None, Some(acoustic)));
            }
        }
        for (handle, hearing, acoustic) in commands {
            if let Some(hearing) = hearing {
                let result = self.runtime.set_voice_hearing(handle, hearing);
                self.record(result);
            }
            if let Some(acoustic) = acoustic {
                match self.runtime.set_voice_acoustics(handle, acoustic) {
                    Ok(()) => {
                        if let Some(voice) = self.acoustic_voices.get_mut(&handle) {
                            voice.sent = Some(acoustic);
                        }
                    }
                    Err(error) => self.record(Err(error)),
                }
            }
        }
    }
    fn pack_asset(&mut self, profile: &str) -> Option<(Arc<SoundAsset>, f32)> {
        let seed = self.sound_choice_counter;
        if self
            .pack_sound_variants
            .contains_key(&profile.to_ascii_lowercase())
        {
            self.sound_choice_counter = self.sound_choice_counter.wrapping_add(1);
        }
        self.seeded_pack_asset(profile, seed)
    }
    /// A drop-in music track by id, decoded once and cached: `None` when
    /// the id is no drop-in track, or its file failed to decode — warned
    /// about the first time, then skipped in silence.
    fn dropin_asset(&mut self, track: &str) -> Option<(Arc<SoundAsset>, f32)> {
        let key = track.to_ascii_lowercase();
        let path = self.dropin_music.get(&key)?.clone();
        if let Some(asset) = self.dropin_cache.get(&key) {
            return Some((asset.clone(), 1.0));
        }
        match SoundAsset::music_file(track, &path) {
            Ok(asset) => {
                let asset = Arc::new(asset);
                if self.dropin_cache.len() < 32 {
                    self.dropin_cache.insert(key, asset.clone());
                }
                Some((asset, 1.0))
            }
            Err(error) => {
                if self.dropin_failed.insert(key) {
                    bri_console::warn(format!("Music track {track}: {error}"));
                }
                None
            }
        }
    }
    fn seeded_pack_asset(&self, profile: &str, seed: u64) -> Option<(Arc<SoundAsset>, f32)> {
        let key = profile.to_ascii_lowercase();
        if let Some(choices) = self.pack_sound_variants.get(&key) {
            let unit = sound_choice_unit(seed);
            let choice = choose_sound(choices, unit);
            Some((choice.asset.clone(), choice.volume))
        } else {
            self.pack_sounds.get(&key).cloned()
        }
    }
    /// Keep one loop per mounted image whose current state has a looping
    /// sound, following its player, and stop it when the state ends.
    pub fn sync_image_loops(&mut self, wanted: &BTreeMap<(u64, u8), (String, [f32; 3])>) {
        let stale: Vec<_> = self
            .image_loops
            .iter()
            .filter(|(key, (sound, _))| wanted.get(key).is_none_or(|(want, _)| want != sound))
            .map(|(key, _)| *key)
            .collect();
        for key in stale {
            if let Some((_, handle)) = self.image_loops.remove(&key) {
                let result = self.runtime.stop_with_fade(handle, 0.05);
                self.record(result);
            }
        }
        for (key, (sound, position)) in wanted {
            if let Some((_, handle)) = self.image_loops.get(key) {
                let result = self.runtime.set_source_position(*handle, *position);
                self.record(result);
            } else if self.image_loops.len() < 64 {
                match self.start(sound, Placement::World(*position), Voice::AS_AUTHORED) {
                    Ok(handle) => {
                        self.image_loops.insert(*key, (sound.clone(), handle));
                    }
                    Err(error) => self.record(Err(error)),
                }
            }
        }
    }
    /// Keep one engine loop per vehicle in `wanted` (see [`engine_loop`]),
    /// following it with its pitch and volume, and fade out the rest.
    pub fn sync_engines(&mut self, wanted: &BTreeMap<u64, EngineLoop>) {
        let stale: Vec<_> = self
            .engines
            .iter()
            .filter(|(id, (sound, _))| wanted.get(id).is_none_or(|want| &want.sound != sound))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some((_, handle)) = self.engines.remove(&id) {
                let result = self.runtime.stop_with_fade(handle, 0.15);
                self.record(result);
            }
        }
        for (id, engine) in wanted {
            // The volume the pack declares the sound at, scaled.
            let volume = engine.volume
                * self
                    .pack_sounds
                    .get(&engine.sound.to_ascii_lowercase())
                    .map_or(1.0, |(_, v)| *v);
            let handle = match self.engines.get(id) {
                Some((_, handle)) => {
                    let handle = *handle;
                    let result = self.runtime.set_source_position(handle, engine.position);
                    self.record(result);
                    handle
                }
                None if self.engines.len() < 64 => {
                    match self.start(
                        &engine.sound,
                        Placement::World(engine.position),
                        Voice::AS_AUTHORED,
                    ) {
                        Ok(handle) => {
                            self.engines.insert(*id, (engine.sound.clone(), handle));
                            handle
                        }
                        Err(error) => {
                            self.record(Err(error));
                            continue;
                        }
                    }
                }
                None => continue,
            };
            let result = self.runtime.set_voice_params(handle, volume, engine.pitch);
            self.record(result);
        }
    }
    /// One intro/held-loop voice per actor. A short off/on gap resumes its
    /// sample-clock envelope and phase; only a completed release restarts.
    pub fn sync_held(&mut self, wanted: &BTreeMap<u64, (String, [f32; 3], bool)>) {
        let keys: Vec<_> = self.held.keys().copied().collect();
        for key in keys {
            let old = &self.held[&key];
            if wanted
                .get(&key)
                .is_some_and(|(sound, _, _)| sound != &old.sound)
            {
                let handle = old.handle;
                let result = self.runtime.stop(handle);
                if result.is_ok() {
                    self.held.remove(&key);
                }
                self.record(result);
                continue;
            }
            let active = wanted.get(&key).is_some_and(|(_, _, active)| *active);
            if old.active != active {
                let handle = old.handle;
                let result = self.runtime.set_sustain_gate(handle, active);
                if result.is_ok() {
                    self.held.get_mut(&key).unwrap().active = active;
                }
                self.record(result);
            }
        }
        for (key, (sound, position, active)) in wanted {
            if let Some(old) = self.held.get(key) {
                let result = self.runtime.set_source_position(old.handle, *position);
                self.record(result);
                self.held.get_mut(key).unwrap().position = *position;
            } else if *active && self.held.len() < 64 {
                if self
                    .pack_sounds
                    .get(&sound.to_ascii_lowercase())
                    .is_none_or(|(asset, _)| asset.sustain.is_none())
                {
                    continue;
                }
                match self.start(sound, Placement::World(*position), Voice::AS_AUTHORED) {
                    Ok(handle) => {
                        self.held.insert(
                            *key,
                            HeldVoice {
                                sound: sound.clone(),
                                handle,
                                active: true,
                                position: *position,
                            },
                        );
                    }
                    Err(error) => self.record(Err(error)),
                }
            }
        }
    }
    /// `ProjectileData.sound`: a loop that flies with each projectile and
    /// stops when it explodes or expires.
    pub fn sync_projectiles(
        &mut self,
        projectiles: &[bri_weapons::Projectile],
        pack: &bri_weapons::Pack,
    ) {
        let live: BTreeSet<u64> = projectiles.iter().map(|p| p.id).collect();
        for id in self
            .projectiles
            .difference(&live)
            .copied()
            .collect::<Vec<_>>()
        {
            self.projectiles.remove(&id);
            let result = self.runtime.despawn(projectile_entity(id));
            self.record(result);
        }
        for p in projectiles {
            let position = p.position.to_array();
            if self.projectiles.contains(&p.id) {
                let result = self
                    .runtime
                    .update_entity(projectile_entity(p.id), position);
                self.record(result);
                continue;
            }
            let Some(sound) = pack
                .projectiles
                .get(&p.definition)
                .map(|d| d.sound.as_str())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if self.projectiles.len() >= 64 {
                break;
            }
            self.projectiles.insert(p.id);
            let placement = Placement::Attached {
                entity: projectile_entity(p.id),
                position,
            };
            let result = self.start(sound, placement, Voice::AS_AUTHORED).map(|_| ());
            self.record(result);
        }
    }
    /// The portals the listener hears through this frame
    /// (`portal_view::hearing`), sent when they change.
    pub fn hear_through(&mut self, windows: Vec<bri_audio::Window>) {
        if windows != self.windows {
            let result = self.runtime.set_windows(&windows);
            self.record(result);
            self.windows = windows;
        }
    }
    pub fn clear(&mut self) {
        self.hear_through(Vec::new());
        self.music.clear();
        self.music_dirty = false;
        self.music_bricks = MusicBricks::default();
        self.rule_music = None;
        self.scheduled_music = None;
        self.rule_ambient.clear();
        self.rule_sounds.clear();
        self.acoustic_voices.clear();
        self.enclosure_probe = Default::default();
        self.exposure = Default::default();
        self.world_volume = None;
        let result = self
            .runtime
            .set_volume(bri_audio::VolumeControl::World, 1.0);
        self.record(result);
        for (_, old) in std::mem::take(&mut self.positional) {
            let result = self.runtime.stop(old.handle);
            self.record(result);
        }
        self.projectiles.clear();
        self.image_loops.clear();
        self.engines.clear();
        self.held.clear();
        self.pending.clear();
        self.contact_pending.clear();
        self.speech_pending.clear();
        self.speech.clear();
        self.speech_positions.clear();
        self.speech_muted.clear();
        let result = self.runtime.stop_all();
        self.record(result);
        // Flush stop even if another session is started before the next normal frame.
        self.runtime.update(1. / 48000.);
    }
    /// V20/V21 parity: `setTimeScale` bent the game's audio with the world -
    /// pitch and tempo together. Sent whenever the server's scale changes.
    pub fn set_time_scale(&mut self, scale: f32) {
        let result = self.runtime.set_time_scale(scale);
        self.record(result);
    }
    pub fn tick(&mut self, seconds: f32, listener: Listener) {
        let result = self.runtime.set_listener(listener);
        self.record(result);
        // A rule's music whose aligned moment has arrived starts now, so the
        // room begins the song together (see [`ClientAudio::schedule_music`]).
        if self
            .scheduled_music
            .as_ref()
            .is_some_and(|(_, due)| Instant::now() >= *due)
            && let Some((play, _)) = self.scheduled_music.take()
        {
            self.play_music(&play);
        }
        // Listener precedes starts so distance culling cannot use last session's pose.
        for speech in self.speech.values_mut() {
            speech.remaining -= f64::from(seconds);
        }
        self.speech.retain(|_, speech| speech.remaining > 0.0);
        while let Some((actor, profile, at, voice)) = self.speech_pending.pop_front() {
            if self.speech_muted.contains(&actor) {
                continue;
            }
            if let Some(previous) = self.speech.remove(&actor) {
                let result = self.runtime.stop(previous.handle);
                self.record(result);
            }
            match self.start_with_duration(&profile, Placement::World(at), voice) {
                Ok((handle, duration)) => {
                    let feet = self.speech_positions.get(&actor).copied().unwrap_or(at);
                    self.speech.insert(
                        actor,
                        SpeechPlayback {
                            handle,
                            remaining: duration + 0.1,
                            offset: std::array::from_fn(|axis| at[axis] - feet[axis]),
                        },
                    );
                }
                Err(error) => self.record(Err(error)),
            }
        }
        while let Some((id, placement, voice)) = self.pending.pop_front() {
            match self.start(&id, placement, voice) {
                Ok(handle) => {
                    // A rule's sound: `stop_sound` may cut it by the profile
                    // as issued. Bounded like the other handle maps.
                    if self.rule_sounds.len() < 128 || self.rule_sounds.contains_key(&id) {
                        self.rule_sounds.entry(id.clone()).or_default().push(handle);
                    }
                }
                Err(error) => self.record(Err(error)),
            }
        }
        while let Some((id, point, seed, voice)) = self.contact_pending.pop_front() {
            let asset = self
                .seeded_pack_asset(&id, seed)
                .or_else(|| {
                    self.runtime
                        .bank()
                        .resolve(&id)
                        .ok()
                        .map(|asset| (asset.clone(), 1.0))
                })
                .filter(|(asset, _)| !asset.playback.looping);
            if let Some((asset, volume)) = asset {
                let asset = if voice.pitch != 1.0 || voice.radius != 0.0 {
                    Arc::new(asset.shaped(voice.pitch, voice.radius))
                } else {
                    asset
                };
                match self
                    .runtime
                    .play_asset(asset, Placement::World(point), volume * voice.volume)
                {
                    Ok(handle) => self.fresh_world.push((handle, point)),
                    Err(error) => self.record(Err(error)),
                }
            } else {
                self.dropped = self.dropped.saturating_add(1);
            }
        }
        if let Some(w) = self.world_volume.as_mut() {
            w.elapsed += seconds;
            let (gain, over) = (w.gain(), w.elapsed >= w.set.seconds);
            if over {
                self.world_volume = None;
            }
            let result = self
                .runtime
                .set_volume(bri_audio::VolumeControl::World, gain);
            self.record(result);
        }
        let fading: Vec<(SoundHandle, f32)> = self
            .rule_music
            .iter_mut()
            .chain(self.rule_ambient.values_mut())
            .filter(|m| m.elapsed < m.fade)
            .map(|m| {
                m.elapsed += seconds;
                (m.handle, m.volume * (m.elapsed / m.fade).min(1.0))
            })
            .collect();
        for (handle, gain) in fading {
            let result = self.runtime.set_voice_params(handle, gain, 1.0);
            self.record(result);
        }
        self.runtime.update(seconds);
        for voice in self.acoustic_voices.values_mut() {
            if let Some(remaining) = &mut voice.remaining {
                *remaining -= f64::from(seconds);
            }
        }
        self.acoustic_voices
            .retain(|_, voice| voice.remaining.is_none_or(|remaining| remaining > 0.0));
        for event in self.runtime.drain_events() {
            let ended = match event {
                AudioEvent::Stopped { handle }
                | AudioEvent::Finished { handle }
                | AudioEvent::Culled { handle, .. } => Some(handle),
                _ => None,
            };
            if let Some(handle) = ended {
                self.acoustic_voices.remove(&handle);
                self.held.retain(|_, v| v.handle != handle);
                self.speech.retain(|_, speech| speech.handle != handle);
                for handles in self.rule_sounds.values_mut() {
                    handles.retain(|h| *h != handle);
                }
                self.rule_sounds.retain(|_, handles| !handles.is_empty());
            }
        }
    }
    /// Authored dialogue is active only while its actual audio handle lives.
    /// Finished, stopped and culled voices all clear it in the same update.
    pub fn speaking_owners(&self) -> impl Iterator<Item = u64> + '_ {
        self.speech.keys().copied()
    }
    pub fn sync_speech_mutes(
        &mut self,
        muted: BTreeSet<u64>,
        actors: &BTreeMap<u64, bri_sim::player::PlayerState>,
    ) {
        let stop: Vec<_> = self
            .speech
            .iter()
            .filter(|(actor, _)| muted.contains(actor) || !actors.contains_key(actor))
            .map(|(actor, speech)| (*actor, speech.handle))
            .collect();
        for (actor, handle) in stop {
            self.speech.remove(&actor);
            let result = self.runtime.stop(handle);
            self.record(result);
        }
        self.speech_positions = actors
            .iter()
            .map(|(actor, state)| (*actor, state.feet))
            .collect();
        for (actor, speech) in &self.speech {
            if let Some(feet) = self.speech_positions.get(actor) {
                let at = std::array::from_fn(|axis| feet[axis] + speech.offset[axis]);
                let _ = self.runtime.set_source_position(speech.handle, at);
            }
        }
        self.speech_muted = muted;
    }
    pub fn stats(&self) -> AudioStats {
        self.runtime.stats()
    }
    pub fn take_capture(&mut self) -> Vec<f32> {
        self.runtime.take_capture()
    }
}

/// A rule's `world_volume` as it plays out.
struct WorldVolume {
    set: bri_sim::session::WorldVolumeSet,
    elapsed: f32,
}
impl WorldVolume {
    /// The world's volume now: easing down over `fade`, held, and easing
    /// back up over the last `fade` seconds.
    fn gain(&self) -> f32 {
        let bri_sim::session::WorldVolumeSet {
            scale,
            seconds,
            fade,
        } = self.set;
        let into = if fade > 0.0 {
            (self.elapsed / fade).min(1.0)
        } else {
            1.0
        };
        let out = if fade > 0.0 {
            ((seconds - self.elapsed) / fade).clamped(0.0, 1.0)
        } else {
            1.0
        };
        1.0 - (1.0 - scale) * into.min(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_a_profile_cancels_queued_and_active_instances_but_keeps_other_profiles()
    -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let profile = crate::testing::audio::EVENT_SOUND;
        audio.profile(profile, Placement::Listener);
        audio.stop_profile(profile); // Same-frame play then stop must not start later.
        audio.tick(0.01, Listener::default());
        assert_eq!(audio.stats().started, 0);
        audio.profile(profile, Placement::Listener);
        audio.profile(crate::testing::audio::MUSIC_SOUND, Placement::Listener);
        audio.tick(0.01, Listener::default());
        assert!(audio.rule_sounds.contains_key(profile));
        let before = audio.stats().started;
        audio.stop_profile(profile);
        audio.tick(0.1, Listener::default());
        assert!(!audio.rule_sounds.contains_key(profile));
        assert!(
            audio
                .rule_sounds
                .contains_key(crate::testing::audio::MUSIC_SOUND)
        );
        assert_eq!(audio.stats().started, before);
        Ok(())
    }

    #[test]
    fn stream_only_music_waits_for_the_host_until_it_arrives() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let scratch = crate::testing::ScratchDir::new("client-audio-stream")?;
        // The base weapons folder and the content root, with the sound's
        // package under it as the merged pack names it:
        // `<content_root>/pack/content/assets`, where a file this client
        // holds would be.
        let root = scratch.path().join("weapons");
        let held = scratch.path().join("pack/content/assets");
        std::fs::create_dir_all(&root)?;
        std::fs::create_dir_all(&held)?;
        // A real clip on disk, for the track this client holds.
        let rate = 22_050;
        let pcm: Vec<f32> = (0..rate / 4)
            .map(|i| (i as f32 / rate as f32 * 330.0 * std::f32::consts::TAU).sin() * 0.4)
            .collect();
        let bytes = bri_audio::wav::encode_pcm16(rate, 1, &pcm);
        crate::testing::write_file(&held, "tone.wav", &bytes)?;
        let mut pack = bri_weapons::Pack::default();
        let def = |file: &str| bri_weapons::SoundDef {
            file: file.to_string(),
            spatial: None,
            environment: None,
            variants: Vec::new(),
            volume: 0.8,
            looping: true,
            sustain: None,
            local: false,
            music: true,
            stream_only: true,
            package: Some("pack/content/assets".to_string()),
            stock: false,
            seconds: None,
        };
        // The same mark on a track whose file is here (a host, or a client
        // that kept it) loads as any other music: nothing to stream.
        pack.sounds.insert("pack:held-tune".into(), def("tone.wav"));
        // The mark on a track this client does not hold: what to stream.
        pack.sounds
            .insert("pack:racing-tune".into(), def("stream/music/racing.ogg"));
        // A streamed track must be an ogg file: one that is not fails here,
        // loudly, instead of failing mid-play.
        pack.sounds
            .insert("pack:nope-tune".into(), def("stream/music/nope.wav"));
        audio.set_pack_sounds(scratch.path(), &pack, &root);
        assert!(audio.stream_spec("pack:held-tune").is_none());
        assert!(audio.has_sound("pack:held-tune"));
        let spec = audio
            .stream_spec("pack:racing-tune")
            .expect("the missing track streams")
            .clone();
        assert_eq!(spec.package, "pack/content/assets");
        assert_eq!(spec.file, "stream/music/racing.ogg");
        assert_eq!(spec.volume, 0.8);
        assert!(audio.stream_spec("pack:nope-tune").is_none());
        assert!(!audio.has_sound("pack:nope-tune"));
        assert!(audio.pack_sound_failures.contains_key("pack:nope-tune"));
        // Opening the feed starts the pump and holds the track as a pack
        // sound; the bytes arrive later, from the host's feeder.
        let pipe = audio
            .begin_stream("pack:racing-tune", &spec)
            .expect("the feed opens");
        assert_eq!(pipe.cap(), bri_audio::live::MAX_STREAM_BYTES);
        assert!(audio.has_stream("pack:racing-tune"));
        assert!(audio.has_sound("pack:racing-tune"));
        // A second request for the same track finds the feed already open.
        assert!(audio.begin_stream("pack:racing-tune", &spec).is_none());
        // The session ending ends every feed; the next request streams the
        // track fresh (its spec stays).
        audio.drop_streams();
        assert!(!audio.has_stream("pack:racing-tune"));
        assert!(!audio.has_sound("pack:racing-tune"));
        assert!(audio.stream_spec("pack:racing-tune").is_some());
        Ok(())
    }

    #[test]
    fn scheduled_music_waits_its_aligned_moment_then_starts() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let play = |track: Option<&str>| bri_sim::session::MusicPlay {
            track: track.map(str::to_string),
            looping: true,
            fade: 0.0,
            volume: 1.0,
        };
        // While the lead is still to come, the request waits: nothing starts.
        audio.schedule_music(play(Some(crate::testing::audio::MUSIC_SOUND)));
        audio.tick(0.01, Listener::default());
        assert!(
            audio.rule_music.is_none(),
            "the aligned moment has not come"
        );
        // A later request replaces the waiting one.
        audio.schedule_music(play(Some("pack:other")));
        assert_eq!(
            audio
                .scheduled_music
                .as_ref()
                .and_then(|(scheduled, _)| scheduled.track.as_deref()),
            Some("pack:other")
        );
        // Once the lead is spent, the next frame starts it.
        audio.music_align_lead = Duration::ZERO;
        audio.schedule_music(play(Some(crate::testing::audio::MUSIC_SOUND)));
        audio.tick(0.01, Listener::default());
        assert!(audio.rule_music.is_some(), "the aligned moment starts it");
        assert!(audio.scheduled_music.is_none());
        // A stop passes through at once and forgets anything waiting.
        audio.music_align_lead = Duration::from_secs(3600);
        audio.schedule_music(play(Some(crate::testing::audio::MUSIC_SOUND)));
        assert!(audio.scheduled_music.is_some());
        audio.schedule_music(play(None));
        assert!(audio.scheduled_music.is_none(), "a stop forgets the wait");
        assert!(audio.rule_music.is_none(), "and stops what plays");
        Ok(())
    }

    #[test]
    fn dropin_music_plays_from_its_folder_and_fails_once_then_quietly() -> Result<()> {
        // The same ogg the engine's streaming tests feed: the drop-in
        // folder decodes it from its file the same way.
        const TONE: &[u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../audio/tests/fixtures/live_tone.ogg"
        ));
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let scratch = crate::testing::ScratchDir::new("client-audio-dropin")?;
        std::fs::write(scratch.path().join("song.ogg"), TONE)?;
        std::fs::write(scratch.path().join("broken.ogg"), b"not an ogg")?;
        let track = |name: &str, file: &str| bri_package::music_folder::Track {
            id: format!("music:{name}"),
            name: name.to_string(),
            relative: format!("addons/music/{file}"),
            path: scratch.path().join(file),
        };
        audio.install_music_folder(&[track("song", "song.ogg"), track("broken", "broken.ogg")]);
        let play = |id: &str| bri_sim::session::MusicPlay {
            track: Some(id.to_string()),
            looping: true,
            fade: 0.0,
            volume: 1.0,
        };
        // The folder's track plays by its id, decoded from its file.
        audio.play_music(&play("music:song"));
        audio.tick(0.01, Listener::default());
        assert!(audio.rule_music.is_some(), "the drop-in track plays");
        // A file that does not decode plays nothing: skipped in silence
        // after its one warning, as v20 skipped a joiner's missing track.
        audio.play_music(&play("music:broken"));
        audio.tick(0.01, Listener::default());
        assert!(audio.rule_music.is_none(), "the broken track plays nothing");
        assert!(audio.dropin_failed.contains("music:broken"));
        // An id the folder does not list is nobody's drop-in track.
        audio.play_music(&play("music:absent"));
        audio.tick(0.01, Listener::default());
        assert!(audio.rule_music.is_none());
        Ok(())
    }

    /// A music brick plays a drop-in track of the music folder from its
    /// file, heard at the brick; a file that does not decode plays nothing,
    /// as the rule music paths play it.
    #[test]
    fn music_bricks_play_dropin_tracks_at_the_brick() -> Result<()> {
        // The same ogg the rule path's drop-in test feeds: the folder's
        // file decodes the same way at the brick.
        const TONE: &[u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../audio/tests/fixtures/live_tone.ogg"
        ));
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let scratch = crate::testing::ScratchDir::new("client-audio-brick-dropin")?;
        std::fs::write(scratch.path().join("song.ogg"), TONE)?;
        std::fs::write(scratch.path().join("broken.ogg"), b"not an ogg")?;
        let track = |name: &str, file: &str| bri_package::music_folder::Track {
            id: format!("music:{name}"),
            name: name.to_string(),
            relative: format!("addons/music/{file}"),
            path: scratch.path().join(file),
        };
        audio.install_music_folder(&[track("song", "song.ogg"), track("broken", "broken.ogg")]);
        let brick = |sound: &str| {
            let mut brick = bri_world::Brick::new(
                bri_world::ContentRef::Resolved("brick".into()),
                [1., 1., 0.],
                1,
            );
            brick.sound = Some(bri_world::ContentRef::Resolved(sound.to_string()));
            brick.visible = false;
            brick
        };
        let bricks: bri_world::Bricks =
            [(1u64, brick("music:song")), (2u64, brick("music:broken"))]
                .into_iter()
                .collect();
        let frames: BTreeMap<u64, crate::brick_debris::AttachmentFrame> = BTreeMap::new();
        let changed = audio.music_bricks.update(&bricks);
        audio.sync_music_frames(&bricks, &frames, |_| false, changed);
        assert!(
            audio.music.contains_key(&1),
            "the drop-in track plays at its brick"
        );
        assert!(
            !audio.music.contains_key(&2),
            "the broken track plays nothing"
        );
        assert!(audio.dropin_failed.contains("music:broken"));
        audio.tick(0.05, Listener::default());
        let samples = audio.take_capture();
        assert!(
            samples.iter().any(|s| s.abs() > 0.001),
            "the drop-in track is heard at the brick"
        );
        Ok(())
    }

    #[test]
    fn a_streamed_track_holds_its_request_until_the_aligned_header_lands() -> Result<()> {
        // The same ogg the engine's streaming tests feed their pump: a real
        // header the client's pump can probe as the host's bytes land.
        const TONE: &[u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../audio/tests/fixtures/live_tone.ogg"
        ));
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let scratch = crate::testing::ScratchDir::new("client-audio-align")?;
        let root = scratch.path().join("weapons");
        std::fs::create_dir_all(&root)?;
        let mut pack = bri_weapons::Pack::default();
        pack.sounds.insert(
            "pack:racing-tune".into(),
            bri_weapons::SoundDef {
                file: "stream/music/racing.ogg".to_string(),
                spatial: None,
                environment: None,
                variants: Vec::new(),
                volume: 0.8,
                looping: true,
                sustain: None,
                local: false,
                music: true,
                stream_only: true,
                package: Some("pack/content/assets".to_string()),
                stock: false,
                seconds: None,
            },
        );
        audio.set_pack_sounds(scratch.path(), &pack, &root);
        let spec = audio
            .stream_spec("pack:racing-tune")
            .expect("the missing track streams")
            .clone();
        let pipe = audio
            .begin_stream("pack:racing-tune", &spec)
            .expect("the feed opens");
        // The aligned moment comes while the header is still on the wire: the
        // request waits in the track instead of starting.
        audio.music_align_lead = Duration::ZERO;
        audio.schedule_music(bri_sim::session::MusicPlay {
            track: Some("pack:racing-tune".into()),
            looping: true,
            fade: 0.0,
            volume: 1.0,
        });
        audio.tick(0.01, Listener::default());
        assert!(audio.rule_music.is_none(), "the header has not landed");
        assert!(
            audio
                .streamed
                .get("pack:racing-tune")
                .expect("feed open")
                .pending
                .is_some(),
            "the request waits in the track"
        );
        // The host's bytes land; the track starts at once.
        for chunk in TONE.chunks(4096) {
            pipe.append(chunk).expect("the pipe takes the chunk");
        }
        pipe.finish();
        let deadline = Instant::now() + Duration::from_secs(5);
        while audio.rule_music.is_none() {
            audio.drain_streams();
            assert!(Instant::now() < deadline, "the track never started");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(audio.scheduled_music.is_none());
        Ok(())
    }

    #[test]
    fn authored_speech_ends_on_completion_replacement_mute_and_session_exit() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let cue = bri_sim::presentation::Cue {
            id: 1,
            tick: 1,
            position: [0., 0., -2.],
            kind: CueKind::SoundShaped {
                speaker: Some(7),
                profile: crate::testing::audio::EVENT_SOUND.into(),
                volume: 1.0,
                pitch: 1.0,
                radius: 40.0,
            },
        };
        audio.cue(&cue);
        audio.tick(0.01, Listener::default());
        assert_eq!(audio.speaking_owners().collect::<Vec<_>>(), vec![7]);
        let first = audio.speech[&7].handle;
        audio.cue(&cue);
        audio.tick(0.01, Listener::default());
        assert_ne!(
            audio.speech[&7].handle, first,
            "new speech replaces its previous handle"
        );
        for _ in 0..40 {
            audio.tick(0.01, Listener::default());
        }
        assert!(
            audio.speech.is_empty(),
            "actual 250 ms one-shot completion clears speech"
        );
        audio.cue(&cue);
        audio.tick(0.01, Listener::default());
        audio.sync_speech_mutes(BTreeSet::from([7]), &BTreeMap::new());
        assert!(audio.speech.is_empty(), "mute purges speaking immediately");
        audio.cue(&cue);
        audio.tick(0.01, Listener::default());
        assert!(
            audio.speech.is_empty(),
            "muted speech cannot queue a new start"
        );
        audio.speech_muted.clear();
        audio.cue(&cue);
        audio.tick(0.01, Listener::default());
        audio.clear();
        assert!(audio.speech.is_empty() && audio.speech_pending.is_empty());
        Ok(())
    }

    #[test]
    fn held_actor_audio_keeps_one_voice_across_frames_and_short_releases() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let mut pack: bri_weapons::Pack =
            serde_json::from_str(r#"{"schema_version":1,"id":"held-test"}"#)?;
        let profile = "test:held";
        pack.sounds.insert(
            profile.into(),
            serde_json::from_value(serde_json::json!({
                "file":crate::testing::audio::TONE_PATH,"stock":true,"looping":true,
                "sustain":{"loop_start_seconds":0.1,"attack_seconds":0.05,"release_seconds":0.15}
            }))?,
        );
        audio.set_pack_sounds(&fx.root, &pack, &fx.root);
        assert!(audio.warnings.is_empty(), "{:?}", audio.warnings);
        let wanted = BTreeMap::from([(1, (profile.into(), [0., 0., -2.], true))]);
        for _ in 0..60 {
            audio.sync_held(&wanted);
            audio.tick(1. / 60., Listener::default());
        }
        assert_eq!(audio.stats().started, 1);
        let handle = audio.held[&1].handle;
        audio.sync_held(&BTreeMap::from([(
            1,
            (profile.into(), [2., 0., -2.], false),
        )]));
        audio.tick(0.05, Listener::default());
        assert_eq!(audio.held[&1].position, [2., 0., -2.]);
        audio.sync_held(&wanted);
        audio.tick(0.1, Listener::default());
        assert_eq!(audio.held[&1].handle, handle);
        assert_eq!(audio.stats().started, 1);
        // A full command queue must not consume the release edge. Keep the
        // previous gate state so next frame retries rather than leaking a loop.
        while audio
            .runtime
            .set_source_position(handle, [0., 0., -2.])
            .is_ok()
        {}
        audio.sync_held(&BTreeMap::new());
        assert!(audio.held[&1].active);
        audio.runtime.update(0.01);
        audio.sync_held(&BTreeMap::new());
        audio.tick(0.16, Listener::default());
        assert!(audio.held.is_empty());
        audio.sync_held(&wanted);
        audio.tick(0.1, Listener::default());
        assert_eq!(audio.stats().started, 2);
        audio.clear();
        assert!(audio.held.is_empty());
        // Session clear uses the ordinary5ms declick, rather than an abrupt cut.
        audio.tick(0.01, Listener::default());
        assert_eq!(audio.stats().real_voices + audio.stats().virtual_voices, 0);
        Ok(())
    }

    /// The world eases down over the fade, holds, and eases back up over
    /// the last fade seconds.
    #[test]
    fn a_world_volume_eases_in_holds_and_eases_out() {
        let at = |elapsed| {
            WorldVolume {
                set: bri_sim::session::WorldVolumeSet {
                    scale: 0.2,
                    seconds: 10.0,
                    fade: 2.0,
                },
                elapsed,
            }
            .gain()
        };
        assert_eq!(at(0.0), 1.0);
        assert!((at(1.0) - 0.6).abs() < 1e-6);
        assert!((at(2.0) - 0.2).abs() < 1e-6);
        assert!((at(5.0) - 0.2).abs() < 1e-6);
        assert!((at(9.0) - 0.6).abs() < 1e-6);
        assert!((at(10.0) - 1.0).abs() < 1e-6);
    }

    /// The engine runs while its driver's seat is taken, louder and higher
    /// with speed, and stops when the driver gets out or it is destroyed.
    #[test]
    fn an_engine_runs_with_its_driver_and_rises_with_speed() {
        let mut d = bri_vehicles::testing::car();
        d.engine_sound =
            Some(serde_json::from_value(serde_json::json!({ "sound": "buggy:engine" })).unwrap());
        let mut info = bri_sim::session::VehicleInfo {
            id: 1,
            definition: d.id.clone(),
            color: None,
            occupants: vec![None, Some(9), None, None],
            destroyed: false,
            turret_broken: false,
            scale: 1.0,
            lights: false,
            powered_off: false,
            stereo: None,
        };
        let frame = |speed: f32| crate::vehicles::VehicleFrame {
            position: glam::Vec3::new(1.0, 2.0, 3.0),
            rotation: glam::Quat::IDENTITY,
            velocity: glam::Vec3::new(speed, 0.0, 0.0),
            steering: 0.0,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: vec![],
            wheel_contact: vec![],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
            turret_aim: [0.0; 2],
        };
        // Only a passenger: the engine is off.
        assert_eq!(engine_loop(&d, &info, &frame(0.0), None), None);
        info.occupants[0] = Some(7);
        let idle = engine_loop(&d, &info, &frame(0.0), None).unwrap();
        assert_eq!(idle.sound, "buggy:engine");
        assert_eq!(idle.position, [1.0, 2.0, 3.0]);
        assert_eq!((idle.volume, idle.pitch), (0.6, 0.8));
        // Half the car's top speed (30) is half way; past it holds.
        let half = engine_loop(&d, &info, &frame(15.0), None).unwrap();
        assert!((half.volume - 0.8).abs() < 1e-5 && (half.pitch - 1.2).abs() < 1e-5);
        let flat_out = engine_loop(&d, &info, &frame(90.0), None).unwrap();
        assert_eq!((flat_out.volume, flat_out.pitch), (1.0, 1.6));
        info.destroyed = true;
        assert_eq!(engine_loop(&d, &info, &frame(15.0), None), None);
        // Power off: the driver can sit in it, but the engine is silent -
        // and back on with its power.
        info.destroyed = false;
        info.powered_off = true;
        assert_eq!(engine_loop(&d, &info, &frame(15.0), None), None);
        info.powered_off = false;
        let back_on = engine_loop(&d, &info, &frame(15.0), None).unwrap();
        assert!((back_on.volume - 0.8).abs() < 1e-5 && (back_on.pitch - 1.2).abs() < 1e-5);
        // A vehicle without an engine sound plays none.
        info.destroyed = false;
        d.engine_sound = None;
        assert_eq!(engine_loop(&d, &info, &frame(15.0), None), None);
    }

    /// A layered engine plays its main loop and every layer whose curve has
    /// volume at this speed, and none that has gone quiet.
    #[test]
    fn engine_layers_play_only_while_audible_and_follow_their_curves() {
        let mut d = bri_vehicles::testing::car();
        d.max_speed = 30.0;
        let sound = |name: &str, curve: serde_json::Value| -> bri_vehicles::schema::EngineSound {
            serde_json::from_value(serde_json::json!({ "sound": name, "curve": curve })).unwrap()
        };
        d.engine_sound = Some(sound(
            "buggy:low",
            serde_json::json!([[0.0, 0.5, 1.0], [0.5, 0.5, 1.5], [0.6, 0.0, 1.6]]),
        ));
        d.engine_layers = vec![sound(
            "buggy:high",
            serde_json::json!([
                [0.0, 0.0, 1.0],
                [0.5, 0.0, 1.4],
                [0.6, 0.8, 1.5],
                [1.0, 0.8, 2.0]
            ]),
        )];
        let info = bri_sim::session::VehicleInfo {
            id: 1,
            definition: d.id.clone(),
            color: None,
            occupants: vec![Some(7), None, None, None],
            destroyed: false,
            turret_broken: false,
            scale: 1.0,
            lights: false,
            powered_off: false,
            stereo: None,
        };
        let frame = |speed: f32| crate::vehicles::VehicleFrame {
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            velocity: glam::Vec3::new(speed, 0.0, 0.0),
            steering: 0.0,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: vec![],
            wheel_contact: vec![],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
            turret_aim: [0.0; 2],
        };
        let at = |speed: f32| engine_loops(&d, &info, &frame(speed), None);
        // Parked: only the main loop, at its first key.
        let idle = at(0.0);
        assert_eq!(idle.len(), 1);
        assert_eq!(
            (idle[0].sound.as_str(), idle[0].volume, idle[0].pitch),
            ("buggy:low", 0.5, 1.0)
        );
        // Half way along the first segment: pitch is half way up.
        assert!((at(7.5)[0].pitch - 1.25).abs() < 1e-5);
        // Past the crossover both are heard, then only the high layer sounds
        // but the main loop is kept as the engine's marker.
        let fast = at(27.0);
        assert_eq!(fast.len(), 2);
        assert_eq!(fast[0].volume, 0.0);
        assert!((fast[1].volume - 0.8).abs() < 1e-5 && fast[1].sound == "buggy:high");
        // Past the last key the curve holds.
        assert_eq!(at(300.0)[1].pitch, 2.0);
    }

    /// A car sliding sideways skids at its grounded wheels, harder and
    /// louder the faster it slides; rolling straight or airborne it does not.
    #[test]
    fn sliding_tyres_skid_and_squeal_with_the_slide() {
        let mut d = bri_vehicles::testing::car();
        d.skid = Some(
            serde_json::from_value(serde_json::json!({
                "emitter": "car:skid", "sound": "car:squeal"
            }))
            .unwrap(),
        );
        d.skid.as_ref().unwrap().validate().unwrap();
        let info = bri_sim::session::VehicleInfo {
            id: 1,
            definition: d.id.clone(),
            color: None,
            occupants: vec![None; 4],
            destroyed: false,
            lights: false,
            turret_broken: false,
            scale: 1.0,
            powered_off: false,
            stereo: None,
        };
        let wheels = d.wheels.len();
        let frame = |velocity: glam::Vec3, grounded: bool| crate::vehicles::VehicleFrame {
            position: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            velocity,
            steering: 0.0,
            wheel_suspension: vec![],
            wheel_rotation: vec![],
            wheel_spin: vec![],
            wheel_contact: vec![grounded; wheels],
            driver_jump_held: false,
            driver_reversing: false,
            driver_braking: false,
            turret_aim: [0.0; 2],
        };
        let straight = frame(glam::Vec3::new(0.0, 0.0, 25.0), true);
        assert!(
            crate::actor_effects::tire_skids(1, &d, &straight)
                .0
                .is_empty()
        );
        assert_eq!(skid_loop(&d, &info, &straight), None);
        let drift = frame(glam::Vec3::new(7.5, 0.0, 20.0), true);
        let (sprays, hardest) = crate::actor_effects::tire_skids(1, &d, &drift);
        assert_eq!(sprays.len(), wheels);
        assert!(
            sprays
                .iter()
                .all(|s| s.emitter == "car:skid" && s.wheel >= wheels)
        );
        assert!((hardest - 0.5).abs() < 1e-4, "{hardest}");
        let squeal = skid_loop(&d, &info, &drift).unwrap();
        assert_eq!(squeal.sound, "car:squeal");
        // Half a slide (4.5 of the 9-unit slip ramp) rides mid-pitch;
        // the pitch rides the slide: low for a light skid, high for a
        // hard one. The volume rides 15% under the slide's raw
        // strength: half a slide is 0.425, a full one 0.85.
        assert!((squeal.pitch - 1.0).abs() < 1e-4, "{}", squeal.pitch);
        assert!((squeal.volume - 0.425).abs() < 1e-4, "{}", squeal.volume);
        let hard = skid_loop(&d, &info, &frame(glam::Vec3::new(30.0, 0.0, 0.0), true)).unwrap();
        assert!(hard.volume > squeal.volume, "{}", hard.volume);
        assert!((hard.volume - 0.85).abs() < 1e-4, "{}", hard.volume);
        assert!((hard.pitch - 1.25).abs() < 1e-4, "{}", hard.pitch);
        let airborne = frame(glam::Vec3::new(30.0, 0.0, 0.0), false);
        assert!(
            crate::actor_effects::tire_skids(1, &d, &airborne)
                .0
                .is_empty()
        );
        assert_eq!(skid_loop(&d, &info, &airborne), None);
    }

    /// A world change costs the bricks it changed: only the first replica
    /// is read whole, however many revisions follow.
    #[test]
    fn brick_music_follows_carriers_without_restarting_or_leaving_orphans() -> Result<()> {
        use crate::brick_debris::AttachmentFrame;
        use bri_sim::presentation::{BrickDeath, Cue, CueKind};
        use glam::{Mat4, Quat, Vec3};
        let pack = Pack::synthetic()?;
        let path = pack.root.join("manifest.json");
        let mut manifest: bri_audio::schema::PackManifest =
            serde_json::from_slice(&std::fs::read(&path)?)?;
        manifest
            .sounds
            .iter_mut()
            .find(|s| s.id == crate::testing::audio::MUSIC_SOUND)
            .unwrap()
            .playback
            .spatial = Some(bri_audio::schema::Spatial {
            reference_distance: 2.,
            max_distance: 12.,
            falloff: Default::default(),
        });
        std::fs::write(path, serde_json::to_vec(&manifest)?)?;
        let mut audio =
            ClientAudio::load(&pack.root, &mut Settings::default(), OutputKind::Offline)?;
        let mut source = bri_world::Brick::new(
            bri_world::ContentRef::Resolved("brick".into()),
            [1., 1., 0.],
            1,
        );
        source.sound = Some(bri_world::ContentRef::Resolved(
            crate::testing::audio::MUSIC_SOUND.into(),
        ));
        source.visible = false;
        let mut bricks: bri_world::Bricks = [(1u64, source.clone())].into_iter().collect();
        let mut frames = BTreeMap::new();
        let sync = |audio: &mut ClientAudio,
                    bricks: &bri_world::Bricks,
                    frames: &BTreeMap<u64, AttachmentFrame>,
                    dead: &[u64]| {
            let changed = audio.music_bricks.update(bricks);
            audio.sync_music_frames(bricks, frames, |id| dead.contains(&id), changed);
        };
        let cue = |id, brick| Cue {
            id,
            tick: id,
            position: source.position,
            kind: CueKind::BrickKill {
                brick,
                death: BrickDeath::Blast,
                definition: source.definition.clone(),
                quarter_turns: 0,
                color: 0,
                color_effect: 0,
                shape_effect: 0,
                print: None,
                origin: [0.; 3],
                force: 1.,
                radius: 1.,
            },
        };
        sync(&mut audio, &bricks, &frames, &[]);
        let handle = audio.music[&1].handle;
        audio.tick(0.1, Listener::default());
        let rms = |samples: &[f32]| {
            assert!(!samples.is_empty() && samples.iter().all(|s| s.is_finite()));
            (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
        };
        let near = rms(&audio.take_capture());
        assert!(near > 0.001);
        audio.observe_music_deaths(&[cue(1, 1)]);
        let delta = Mat4::from_rotation_translation(Quat::from_rotation_y(0.7), Vec3::X * 100.);
        frames.insert(1, AttachmentFrame { cue: 1, delta });
        // Cue first, hidden/removal deltas later: keep one existing voice.
        sync(&mut audio, &bricks, &frames, &[1]);
        assert_eq!(audio.music[&1].handle, handle);
        assert_eq!(
            audio.music[&1].position,
            delta.transform_point3(source.position.into()).to_array()
        );
        audio.tick(0.2, Listener::default());
        audio.take_capture();
        audio.tick(0.1, Listener::default());
        let far = rms(&audio.take_capture());
        assert!(
            far < near * 0.05,
            "a moved source must stop sounding from its old position: {near} vs {far}"
        );
        bricks.get_mut(&1).unwrap().damage_hidden = true;
        sync(&mut audio, &bricks, &frames, &[1]);
        bricks.remove(&1);
        sync(&mut audio, &bricks, &frames, &[1]);
        for i in 0..50 {
            let delta = Mat4::from_translation(Vec3::X * (i as f32 + 3.));
            frames.insert(1, AttachmentFrame { cue: 1, delta });
            sync(&mut audio, &bricks, &frames, &[1]);
            assert_eq!(audio.music[&1].handle, handle);
            assert_eq!(
                audio.music[&1].position,
                delta.transform_point3(source.position.into()).to_array()
            );
        }
        assert_eq!(audio.stats().started, 1, "motion must not restart the loop");
        assert_eq!(audio.music_bricks.full_scans, 1);
        frames.clear();
        sync(&mut audio, &bricks, &frames, &[1]);
        assert!(audio.music.is_empty());
        audio.tick(0.3, Listener::default());
        // A late observer has no historical debris; restored source wins over old frames.
        let mut hidden = source.clone();
        hidden.damage_hidden = true;
        bricks.insert(1, hidden);
        sync(&mut audio, &bricks, &frames, &[1]);
        assert!(audio.music.is_empty());
        bricks.insert(1, source.clone());
        frames.insert(1, AttachmentFrame { cue: 1, delta });
        sync(&mut audio, &bricks, &frames, &[]);
        let restored = audio.music[&1].handle;
        assert_ne!(restored, handle);
        assert_eq!(audio.music[&1].position, source.position);
        // Partition carrier survives, then is destroyed under a different ID.
        bricks.insert(
            2,
            bri_world::Brick::new(source.definition.clone(), [0.; 3], 1),
        );
        let original = bricks.get_mut(&1).unwrap();
        original.damage_hidden = true;
        original.damage_attachment = Some(Box::new(2));
        frames.clear();
        sync(&mut audio, &bricks, &frames, &[1]);
        assert_eq!(audio.music[&1].handle, restored);
        audio.observe_music_deaths(&[cue(3, 2)]);
        bricks.remove(&2);
        frames.insert(2, AttachmentFrame { cue: 3, delta });
        sync(&mut audio, &bricks, &frames, &[1, 2]);
        assert_eq!(audio.music[&1].handle, restored);
        assert_eq!(
            audio.music[&1].position,
            delta.transform_point3(source.position.into()).to_array()
        );
        audio.observe_music_deaths(&[cue(4, 1)]);
        let latest = Mat4::from_translation(Vec3::Z * 6.);
        frames.insert(
            1,
            AttachmentFrame {
                cue: 4,
                delta: latest,
            },
        );
        sync(&mut audio, &bricks, &frames, &[1, 2]);
        assert_eq!(
            audio.music[&1].position,
            latest.transform_point3(source.position.into()).to_array()
        );
        bricks.remove(&1);
        sync(&mut audio, &bricks, &frames, &[1, 2]);
        assert_eq!(audio.music[&1].handle, restored);
        bricks.insert(1, source);
        sync(&mut audio, &bricks, &frames, &[]);
        bricks.get_mut(&1).unwrap().sound = None;
        sync(&mut audio, &bricks, &frames, &[]);
        assert!(
            audio.music.is_empty(),
            "explicit sound removal must stop the old loop"
        );
        audio.clear();
        audio.tick(0.3, Listener::default());
        assert_eq!(audio.stats().real_voices, 0);
        // An inactive hidden source becomes eligible when its carrier restores,
        // even though the carrier has no sound and the source itself is unchanged.
        let mut waiting = bricks[&1].clone();
        waiting.sound = Some(bri_world::ContentRef::Resolved(
            crate::testing::audio::MUSIC_SOUND.into(),
        ));
        waiting.damage_hidden = true;
        waiting.damage_attachment = Some(Box::new(2));
        bricks.insert(1, waiting);
        let mut carrier = bri_world::Brick::new(bricks[&1].definition.clone(), [0.; 3], 1);
        carrier.damage_hidden = true;
        bricks.insert(2, carrier);
        frames.clear();
        sync(&mut audio, &bricks, &frames, &[1, 2]);
        assert!(audio.music.is_empty());
        bricks.get_mut(&2).unwrap().damage_hidden = false;
        sync(&mut audio, &bricks, &frames, &[1]);
        assert_eq!(audio.music.len(), 1);
        assert_eq!(audio.music_bricks.carriers.get(&2), Some(&1));
        audio.clear();
        Ok(())
    }

    #[test]
    fn brick_music_retries_full_audio_queue_without_losing_its_voice() -> Result<()> {
        use crate::brick_debris::AttachmentFrame;
        let pack = Pack::synthetic()?;
        let mut audio =
            ClientAudio::load(&pack.root, &mut Settings::default(), OutputKind::Offline)?;
        let mut source = bri_world::Brick::new(
            bri_world::ContentRef::Resolved("brick".into()),
            [1., 1., 0.],
            1,
        );
        source.sound = Some(bri_world::ContentRef::Resolved(
            crate::testing::audio::MUSIC_SOUND.into(),
        ));
        let mut bricks: bri_world::Bricks = [(1u64, source.clone())].into_iter().collect();
        let mut frames = BTreeMap::new();
        let sync = |audio: &mut ClientAudio,
                    bricks: &bri_world::Bricks,
                    frames: &BTreeMap<u64, AttachmentFrame>| {
            let changed = audio.music_bricks.update(bricks);
            audio.sync_music_frames(bricks, frames, |_| false, changed);
        };
        let fill = |audio: &mut ClientAudio, handle| {
            for _ in 0..8192 {
                if let Err(error) = audio.runtime.set_source_position(handle, [0.; 3]) {
                    assert!(matches!(error, AudioError::QueueFull));
                    return;
                }
            }
            panic!("the offline command queue must be bounded");
        };
        sync(&mut audio, &bricks, &frames);
        let handle = audio.music[&1].handle;
        audio.tick(0.01, Listener::default());
        fill(&mut audio, handle);
        bricks.get_mut(&1).unwrap().damage_hidden = true;
        frames.insert(
            1,
            AttachmentFrame {
                cue: 1,
                delta: glam::Mat4::from_translation(glam::Vec3::X * 3.),
            },
        );
        sync(&mut audio, &bricks, &frames);
        assert_eq!(
            audio.music[&1].position, source.position,
            "a refused position must remain retryable"
        );
        audio.tick(0.01, Listener::default());
        sync(&mut audio, &bricks, &frames);
        assert_eq!(audio.music[&1].position, [4., 1., 0.]);
        audio.tick(0.01, Listener::default());
        fill(&mut audio, handle);
        bricks.clear();
        frames.clear();
        sync(&mut audio, &bricks, &frames);
        assert_eq!(
            audio.music[&1].handle, handle,
            "retain ownership until the stop is admitted"
        );
        audio.tick(0.01, Listener::default());
        sync(&mut audio, &bricks, &frames);
        assert!(audio.music.is_empty());
        audio.tick(0.3, Listener::default());
        assert_eq!(audio.stats().real_voices, 0);
        fill(&mut audio, handle);
        bricks.insert(1, source);
        sync(&mut audio, &bricks, &frames);
        assert!(audio.music.is_empty());
        audio.tick(0.01, Listener::default());
        sync(&mut audio, &bricks, &frames);
        assert_eq!(
            audio.music.len(),
            1,
            "retry a temporarily refused start without another world edit"
        );
        audio.clear();
        Ok(())
    }

    #[test]
    fn brick_music_tracks_real_debris_through_culling_and_restore() -> Result<()> {
        use crate::brick_debris::{
            BrickDebris,
            tests::{building, kill, tool_kill},
        };
        let pack = Pack::synthetic()?;
        for permanent in [false, true] {
            for tool in [false, true] {
                let at = [0., 0.3, 0.];
                let (mut building, mut replica) = building(&[(1, at)]);
                replica.bricks.get_mut(&1).unwrap().sound = Some(bri_world::ContentRef::Resolved(
                    crate::testing::audio::MUSIC_SOUND.into(),
                ));
                building.sync_world(&replica)?;
                let original = replica.bricks[&1].clone();
                let mut audio =
                    ClientAudio::load(&pack.root, &mut Settings::default(), OutputKind::Offline)?;
                let mut debris = BrickDebris::new();
                audio.sync_music_with_debris(&replica.bricks, &debris);
                let handle = audio.music[&1].handle;
                let cue = if tool {
                    tool_kill(1, 1, at)
                } else {
                    kill(1, 1, at, [0., -1., 0.], 12., 1.)
                };
                audio.observe_music_deaths(std::slice::from_ref(&cue));
                debris.cues(std::slice::from_ref(&cue), &building)?;
                // Exercise a cue-first frame before hiding/removing its source.
                audio.sync_music_with_debris(&replica.bricks, &debris);
                assert_eq!(audio.music[&1].handle, handle);
                if permanent {
                    replica.bricks.remove(&1);
                } else {
                    let b = replica.bricks.get_mut(&1).unwrap();
                    b.damage_hidden = true;
                    b.visible = false;
                    b.colliding = false;
                    b.raycast = false;
                }
                building.sync_world(&replica)?;
                debris.sync_world(&replica);
                for _ in 0..3 {
                    debris.advance(0.1, &building)?;
                    audio.sync_music_with_debris(&replica.bricks, &debris);
                    let frame = debris.attachment_frames(|id| id == 1)[&1];
                    let expected = frame.delta.transform_point3(at.into());
                    assert!(expected.distance(at.into()) > 0.01);
                    assert_eq!(audio.music[&1].handle, handle);
                    assert!(glam::Vec3::from(audio.music[&1].position).distance(expected) < 1e-5);
                    audio.tick(0.01, Listener::default());
                }
                assert_eq!(audio.stats().started, 1);
                debris.set_limit(0);
                if tool {
                    // Physics Quality caps blast bodies. A tool-kill animation
                    // is still visibly present, so its source ends at its fade.
                    audio.sync_music_with_debris(&replica.bricks, &debris);
                    assert_eq!(audio.music[&1].handle, handle);
                    for _ in 0..300 {
                        debris.advance(1.0 / 60.0, &building)?;
                    }
                }
                audio.sync_music_with_debris(&replica.bricks, &debris);
                assert!(
                    audio.music.is_empty(),
                    "an expired/culled parent cannot leave its source behind"
                );
                replica.bricks.insert(1, original);
                building.sync_world(&replica)?;
                debris.sync_world(&replica);
                audio.sync_music_with_debris(&replica.bricks, &debris);
                assert_eq!(audio.music.len(), 1);
                assert_eq!(audio.music[&1].position, at);
                assert_ne!(audio.music[&1].handle, handle);
                audio.clear();
                audio.tick(0.3, Listener::default());
                assert_eq!(audio.stats().real_voices, 0);
            }
        }
        Ok(())
    }

    #[test]
    fn music_bricks_follow_world_changes_without_rereading_the_world() {
        let brick = |x: f32, sound: Option<&str>| {
            let mut b = bri_world::Brick::new(
                bri_world::ContentRef::Resolved("brick".into()),
                [x, 0.0, 0.0],
                1,
            );
            b.sound = sound.map(|s| bri_world::ContentRef::Resolved(s.into()));
            b
        };
        let mut bricks: bri_world::Bricks = (0..5000u64)
            .map(|id| (id, brick(id as f32, (id == 7).then_some("music.loop"))))
            .collect();
        let mut index = MusicBricks::default();
        assert!(index.update(&bricks));
        assert_eq!(index.wanted().len(), 1);
        let after_first = index.visited;
        assert!(!index.update(&bricks.clone()), "the same replica");
        for revision in 0..50u64 {
            // A brick knocked out and back, a repaint: no music changes.
            let id = 100 + revision;
            let mut b = bricks[&id].clone();
            b.visible = !b.visible;
            bricks.insert(id, b);
            assert!(!index.update(&bricks));
        }
        bricks.insert(9000, brick(9.0, Some("music.other")));
        assert!(index.update(&bricks));
        bricks.remove(&7);
        assert!(index.update(&bricks));
        assert_eq!(
            index.wanted().keys().copied().collect::<Vec<_>>(),
            vec![9000]
        );
        assert_eq!(index.full_scans, 1, "the world was read whole again");
        assert!(
            index.visited - after_first < 200,
            "{} bricks examined for 52 changed",
            index.visited - after_first
        );
    }
    /// An audio pack folder and the interface sound it plays as a profile.
    struct Pack {
        root: std::path::PathBuf,
        note: String,
        _scratch: Option<crate::testing::ScratchDir>,
    }
    impl Pack {
        fn synthetic() -> Result<Self> {
            let scratch = crate::testing::ScratchDir::new("client-audio")?;
            crate::testing::audio::write_pack(scratch.path())?;
            Ok(Self {
                root: scratch.path().to_path_buf(),
                note: crate::testing::audio::NOTE.into(),
                _scratch: Some(scratch),
            })
        }
        fn content() -> Result<Self> {
            Ok(Self {
                root: bri_package::testing::pack_dir(
                    &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
                    "audio",
                ),
                note: "Note3Sound".into(),
                _scratch: None,
            })
        }
    }
    crate::testing::synthetic_and_content!(
        Pack: original_audio_defaults_listener_before_culling_preferences_and_teardown
    );
    fn original_audio_defaults_listener_before_culling_preferences_and_teardown(
        fx: &Pack,
    ) -> Result<()> {
        let root = &fx.root;
        let mut settings = Settings::default();
        settings
            .prefs
            .insert("$PREF::AUDIO::MasterVolume".into(), "0.8".into());
        let mut audio = ClientAudio::load(root, &mut settings, OutputKind::Offline)?;
        let defaults = audio.runtime.bank().defaults().clone();
        assert_eq!(
            settings
                .prefs
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("$pref::Audio::masterVolume"))
                .count(),
            1
        );
        assert_eq!(audio.prefs.f32_or("$pref::Audio::masterVolume", 0.), 0.8);
        // Prefs the player has not set take the pack's defaults.
        assert_eq!(
            audio
                .prefs
                .bool_or("$pref::Audio::MenuSounds", !defaults.menu_sounds),
            defaults.menu_sounds
        );
        assert_eq!(
            audio.prefs.bool_or(
                "$pref::Audio::PlayBrickPlantSound",
                !defaults.play_brick_plant_sound
            ),
            defaults.play_brick_plant_sound
        );
        let position = [1000., 1., 0.];
        audio.trigger("brick.plant", Placement::World(position));
        audio.tick(
            0.2,
            Listener {
                position,
                ..Default::default()
            },
        );
        let samples = audio.take_capture();
        assert!(samples.iter().all(|v| v.is_finite()));
        assert!(samples.iter().any(|v| v.abs() > 0.00001));
        assert_eq!(audio.stats().started, 1);
        assert_eq!(audio.stats().culled, 0);
        settings
            .prefs
            .insert("$pref::Audio::PlayBrickPlantSound".into(), "0".into());
        audio.apply_settings(&settings);
        audio.trigger("brick.plant", Placement::World(position));
        audio.tick(
            0.2,
            Listener {
                position,
                ..Default::default()
            },
        );
        assert_eq!(audio.stats().started, 1);
        audio.profile(&fx.note, Placement::Listener);
        audio.tick(0.2, Listener::default());
        assert_eq!(audio.stats().started, 2);
        audio.clear();
        audio.tick(0.1, Listener::default());
        assert_eq!(audio.stats().real_voices, 0);
        assert_eq!(audio.stats().non_finite_samples, 0);
        assert!(audio.warnings.is_empty());
        // A Destructo Wand chain kill pops every brick from its own spot;
        // like a blast, it makes one break sound, heard at the first brick.
        let kill = |id: u64, tick: u64, brick: u64| Cue {
            id,
            tick,
            position: [1000., 1., brick as f32],
            kind: CueKind::BrickKill {
                brick,
                death: bri_sim::presentation::BrickDeath::Kill,
                definition: bri_world::ContentRef::Resolved("brick".into()),
                quarter_turns: 0,
                color: 0,
                color_effect: 0,
                shape_effect: 0,
                print: None,
                origin: [1000., 0., brick as f32],
                force: 12.,
                radius: 0.,
            },
        };
        let breaks = |audio: &ClientAudio| audio.requested.get("brick.break").copied();
        for brick in 1..=30 {
            audio.cue(&kill(brick, 50, brick));
        }
        assert_eq!(breaks(&audio), Some(1));
        assert_eq!(
            audio.pending.back().map(|(_, p, _)| *p),
            Some(Placement::World([1000., 1., 1.]))
        );
        // 80 ms is 9.6 ticks at 120 Hz: a death 9 ticks on is silent, the
        // next one 10 ticks on is heard.
        audio.cue(&kill(31, 59, 1));
        assert_eq!(breaks(&audio), Some(1), "within 80 ms of the last");
        audio.cue(&kill(32, 60, 1));
        assert_eq!(breaks(&audio), Some(2), "80 ms later");
        // A 250-brick blast arrives as three of v20's 100-brick explosion
        // messages in one tick; the client gate makes it one sound.
        for brick in 1..=250 {
            audio.cue(&kill(100 + brick, 120, brick));
        }
        assert_eq!(breaks(&audio), Some(3));
        assert!(audio.set_volume("master", f32::NAN).is_err());
        assert!(audio.set_volume("unknown", 0.5).is_err());
        Ok(())
    }

    /// A map's placed sounds loop where they are put: heard when the listener is within their range, silent beyond it, and still
    /// looping when it returns; a sound nothing offers is skipped.
    #[test]
    fn positional_sources_follow_their_key_and_are_heard_only_within_their_range() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let source = |key: u64, sound: &str, position: [f32; 3]| PositionalSource {
            key,
            sound: sound.into(),
            position,
            volume: 1.0,
            pitch: 1.0,
            reference_distance: 5.0,
            max_distance: 40.0,
        };
        audio.sync_positional_sources(&[
            source(1, &fx.note, [1000., 1., 0.]),
            source(2, "nothing:offers_this", [1000., 1., 0.]),
        ]);
        assert_eq!(audio.positional.len(), 1, "the unknown sound is skipped");
        let near = Listener {
            position: [1000., 1., 0.],
            ..Default::default()
        };
        audio.tick(0.3, near);
        let samples = audio.take_capture();
        assert!(
            samples.iter().any(|v| v.abs() > 0.00001),
            "heard at its place"
        );
        // Moving the source far from the listener silences it; it keeps looping and does not restart.
        let handle = audio.positional[&1].handle;
        audio.sync_positional_sources(&[source(1, &fx.note, [2000., 1., 0.])]);
        assert_eq!(audio.positional[&1].handle, handle, "moved, not restarted");
        audio.tick(0.3, near);
        audio.tick(0.3, near);
        let silent = audio.take_capture();
        assert!(silent.iter().rev().take(2048).all(|v| v.abs() < 0.00001));
        assert_eq!(audio.stats().finished, 0, "a loop does not end");
        // A source no longer listed stops.
        audio.sync_positional_sources(&[]);
        assert!(audio.positional.is_empty());
        Ok(())
    }

    /// A wall between a placed sound and the listener cuts the distance it is heard at; with the way clear it is heard as authored.
    #[test]
    fn a_blocked_way_cuts_a_placed_sound_and_a_clear_one_restores_it() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        audio.sync_positional_sources(&[PositionalSource {
            key: 1,
            sound: fx.note.clone(),
            position: [1030., 1., 0.],
            volume: 1.0,
            pitch: 1.0,
            reference_distance: 5.0,
            max_distance: 40.0,
        }]);
        let listener = Listener {
            position: [1000., 1., 0.],
            ..Default::default()
        };
        let loud = |audio: &mut ClientAudio| {
            audio.tick(0.3, listener);
            audio.tick(0.3, listener);
            audio
                .take_capture()
                .iter()
                .rev()
                .take(2048)
                .any(|v| v.abs() > 0.00001)
        };
        audio.hear_world(|_| bri_audio::Hearing::CLEAR, Room::DRY);
        assert!(loud(&mut audio), "30 away is inside 40");
        // Behind a wall the way carries a third as far: 30 is now beyond it.
        let wall = bri_audio::Hearing {
            reach: 0.3,
            reference: 0.35,
        };
        audio.hear_world(|_| wall, Room::DRY);
        assert!(!loud(&mut audio), "cut to 12");
        audio.hear_world(|_| bri_audio::Hearing::CLEAR, Room::DRY);
        assert!(loud(&mut audio));
        Ok(())
    }

    /// A player type's own jump and cries play in place of the standard
    /// player's (the horse's `HorseJumpSound`), and an empty one plays
    /// nothing (a Bot_Hole bot's `jumpSound = ""`).
    #[test]
    fn a_player_types_own_sounds_replace_the_standard_ones() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let cue = |id: u64, kind: CueKind| Cue {
            id,
            tick: id,
            position: [1000., 1., 0.],
            kind,
        };
        let own = Some(fx.note.clone());
        audio.cue(&cue(1, CueKind::Jump { sound: own.clone() }));
        audio.cue(&cue(
            2,
            CueKind::Pain {
                actor: 1,
                level: 20.,
                cry: true,
                sound: own.clone(),
            },
        ));
        audio.cue(&cue(
            3,
            CueKind::Death {
                actor: 1,
                sound: own,
            },
        ));
        assert_eq!(audio.requested.get(&fx.note).copied(), Some(3));
        assert_eq!(audio.pending.len(), 3);
        let silent = Some(String::new());
        audio.cue(&cue(
            4,
            CueKind::Jump {
                sound: silent.clone(),
            },
        ));
        audio.cue(&cue(
            5,
            CueKind::Death {
                actor: 1,
                sound: silent,
            },
        ));
        assert_eq!(audio.pending.len(), 3, "an empty sound plays nothing");
        // The standard player's jump is the `player.jump` trigger, which
        // this pack leaves unbound.
        audio.cue(&cue(6, CueKind::Jump { sound: None }));
        assert_eq!(audio.pending.len(), 3);
        assert!(
            audio
                .warnings
                .contains("Unbound audio trigger: player.jump")
        );
        let position = [1000., 1., 0.];
        audio.tick(
            0.2,
            Listener {
                position,
                ..Default::default()
            },
        );
        assert_eq!(audio.stats().started, 3);
        Ok(())
    }

    /// An Add-On's `AudioProfile` naming a file of the game itself (the HE
    /// Grenade's explosion is `base/data/sound/vehicleExplosion.wav`) plays
    /// the bank's copy of that file, at the Add-On's volume.
    #[test]
    fn an_add_on_sound_naming_the_games_own_file_plays_the_banks_copy() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let mut pack: bri_weapons::Pack =
            serde_json::from_str(r#"{ "schema_version": 1, "id": "addon" }"#)?;
        let def = |file: &str| bri_weapons::SoundDef {
            variants: Vec::new(),
            sustain: None,
            file: file.into(),
            spatial: None,
            environment: None,
            volume: 0.5,
            looping: false,
            local: false,
            music: false,
            stream_only: false,
            package: None,
            stock: true,
            seconds: None,
        };
        let boom = "addon:sound/boomsound";
        pack.sounds.insert(
            boom.into(),
            def(&crate::testing::audio::TONE_PATH.to_ascii_uppercase()),
        );
        pack.sounds.insert(
            "addon:sound/gone".into(),
            def("base/data/sound/missing.wav"),
        );
        audio.set_pack_sounds(&fx.root, &pack, &fx.root);
        let (asset, volume) = &audio.pack_sounds[boom];
        assert_eq!(*volume, 0.5);
        assert_eq!(
            asset.data.sample_rate(),
            audio
                .runtime
                .bank()
                .resolve(crate::testing::audio::NOTE)?
                .data
                .sample_rate()
        );
        assert!(asset.playback.spatial.is_some(), "heard where it goes off");
        // A file the game does not have is a warning; its sound is silent.
        assert!(!audio.pack_sounds.contains_key("addon:sound/gone"));
        assert!(
            audio.warnings.iter().any(|w| w.contains("missing.wav")),
            "{:?}",
            audio.warnings
        );
        let position = [1000., 1., 0.];
        audio.profile(boom, Placement::World(position));
        audio.tick(
            0.2,
            Listener {
                position,
                ..Default::default()
            },
        );
        assert_eq!(audio.stats().started, 1);
        assert!(audio.take_capture().iter().any(|v| v.abs() > 0.00001));
        Ok(())
    }

    #[test]
    fn contact_audio_has_seeded_choices_bounded_starts_and_no_session_backlog() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let data = audio
            .runtime
            .bank()
            .resolve(crate::testing::audio::NOTE)?
            .data
            .clone();
        let asset = Arc::new(SoundAsset::world("contact_a", data.clone(), 1., 10.));
        let other = Arc::new(SoundAsset::world("contact_b", data.clone(), 1., 10.));
        audio.pack_sound_variants.insert(
            "impact".into(),
            vec![
                SoundChoice {
                    asset: asset.clone(),
                    volume: 0.4,
                    weight: 1.,
                },
                SoundChoice {
                    asset: other,
                    volume: 0.2,
                    weight: 3.,
                },
            ],
        );
        for seed in 0..100 {
            let (before, gain) = audio.seeded_pack_asset("impact", seed).unwrap();
            audio.pack_asset("impact");
            let (after, later_gain) = audio.seeded_pack_asset("impact", seed).unwrap();
            assert!(Arc::ptr_eq(&before, &after));
            assert_eq!(gain, later_gain);
            assert_eq!(
                gain,
                if Arc::ptr_eq(&before, &asset) {
                    0.4
                } else {
                    0.2
                }
            );
        }
        let counter = audio.sound_choice_counter;
        for _ in 0..1000 {
            audio.contact_profile("impact", [1000., 1., 0.], 12);
        }
        assert_eq!(audio.contact_pending.len(), 16);
        assert_eq!(audio.dropped, 984);
        audio.tick(
            0.05,
            Listener {
                position: [1000., 1., 0.],
                ..Default::default()
            },
        );
        assert_eq!(audio.sound_choice_counter, counter);
        assert!(audio.contact_pending.is_empty());
        assert_eq!(
            audio.stats().started,
            16,
            "listener must precede local starts"
        );
        assert!(audio.take_capture().iter().any(|v| v.abs() > 1e-5));
        let started = audio.stats().started;
        audio.tick(0.05, Listener::default());
        assert_eq!(audio.stats().started, started);
        audio.contact_profile("missing", [0.; 3], 0);
        let mut looping = SoundAsset::world("contact_loop", data, 1., 10.);
        looping.playback.looping = true;
        audio
            .pack_sounds
            .insert("loop".into(), (Arc::new(looping), 1.));
        audio.contact_profile("loop", [0.; 3], 0);
        audio.tick(0.01, Listener::default());
        assert_eq!(audio.stats().started, started);
        audio.contact_profile("impact", [0.; 3], 1);
        audio.clear();
        assert!(audio.contact_pending.is_empty());
        audio.tick(0.01, Listener::default());
        assert_eq!(audio.stats().started, started);
        Ok(())
    }

    #[test]
    fn one_shot_variants_choose_shared_clips_keep_gains_and_reload_cleanly() -> Result<()> {
        let fx = Pack::synthetic()?;
        let dir = tempfile::tempdir()?;
        for (file, frequency) in [("a.wav", 220.), ("b.wav", 660.)] {
            let pcm: Vec<_> = (0..2205)
                .map(|i| (i as f32 / 22050. * frequency * std::f32::consts::TAU).sin() * 0.25)
                .collect();
            std::fs::write(
                dir.path().join(file),
                bri_audio::wav::encode_pcm16(22050, 1, &pcm),
            )?;
        }
        let mut value: serde_json::Value = serde_json::from_str(
            r#"{"id":"test","sounds":{
            "a":{"file":"a.wav","volume":0.8},
            "b":{"file":"b.wav","volume":0.4},
            "hit":{"file":"a.wav","volume":0.5,"variants":[
                {"profile":"a","weight":1.0},{"profile":"b","weight":3.0}]}
        }}"#,
        )?;
        value["schema_version"] = bri_weapons::SCHEMA.into();
        let mut pack: bri_weapons::Pack = serde_json::from_value(value)?;
        pack.validate()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        audio.set_pack_sounds(dir.path(), &pack, dir.path());
        let a = audio.pack_sounds["a"].0.clone();
        let b = audio.pack_sounds["b"].0.clone();
        let choices = &audio.pack_sound_variants["hit"];
        assert!(Arc::ptr_eq(&choose_sound(choices, 0.).asset, &a));
        assert!(Arc::ptr_eq(&choose_sound(choices, 0.249).asset, &a));
        assert!(Arc::ptr_eq(&choose_sound(choices, 0.25).asset, &b));
        assert!(Arc::ptr_eq(&choose_sound(choices, 0.999).asset, &b));
        let mut selected = [0; 2];
        for _ in 0..128 {
            let (asset, gain) = audio.pack_asset("HIT").unwrap();
            if Arc::ptr_eq(&asset, &a) {
                assert!((gain - 0.4).abs() < 1e-6);
                selected[0] += 1;
            } else {
                assert!(Arc::ptr_eq(&asset, &b));
                assert!((gain - 0.2).abs() < 1e-6);
                selected[1] += 1;
            }
        }
        assert!(selected[0] > 0 && selected[1] > selected[0]);
        audio.profile("hit", Placement::World([0.; 3]));
        audio.tick(0.05, Listener::default());
        assert_eq!(audio.stats().started, 1);
        assert!(audio.take_capture().iter().any(|v| v.abs() > 1e-5));
        let mut invalid = pack.clone();
        invalid.sounds.get_mut("a").unwrap().variants = invalid.sounds["hit"].variants.clone();
        assert!(
            invalid.validate().is_err(),
            "recursive variant references rejected"
        );
        invalid = pack.clone();
        invalid.sounds.get_mut("hit").unwrap().looping = true;
        assert!(
            invalid.validate().is_err(),
            "loop contents must remain stable"
        );
        invalid = pack.clone();
        invalid.sounds.get_mut("b").unwrap().local = true;
        assert!(
            invalid.validate().is_err(),
            "variant placement cannot change per choice"
        );
        let mut missing = pack.clone();
        missing.sounds.get_mut("b").unwrap().file = "missing.wav".into();
        audio.set_pack_sounds(dir.path(), &missing, dir.path());
        assert!(audio.has_sound("hit"));
        assert_eq!(audio.pack_sound_variants["hit"].len(), 1);
        assert!(Arc::ptr_eq(
            &audio.pack_asset("hit").unwrap().0,
            &audio.pack_sounds["a"].0
        ));
        assert!(audio.pack_sound_failures.contains_key("b"));
        pack.sounds.get_mut("hit").unwrap().variants.clear();
        audio.set_pack_sounds(dir.path(), &pack, dir.path());
        assert!(!audio.pack_sound_variants.contains_key("hit"));
        assert!((audio.pack_asset("hit").unwrap().1 - 0.5).abs() < 1e-6);
        Ok(())
    }

    /// An Add-On weapon's own stereo sounds (the Mini-Nuke's launch and
    /// blast are 44.1 kHz stereo `.wav`s with 3D descriptions) are heard
    /// where they go off and fade with distance, like every other weapon's,
    /// rather than at full volume in both ears wherever the player is.
    #[test]
    fn an_add_on_weapons_stereo_sounds_fade_with_distance() -> Result<()> {
        let fx = Pack::synthetic()?;
        let dir = tempfile::tempdir()?;
        let rate = 44_100;
        let samples: Vec<f32> = (0..rate / 2)
            .flat_map(|i| {
                let s = (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
                [s, s]
            })
            .collect();
        std::fs::write(
            dir.path().join("blast.wav"),
            bri_audio::wav::encode_pcm16(rate, 2, &samples),
        )?;
        let mut pack: bri_weapons::Pack =
            serde_json::from_str(r#"{ "schema_version": 1, "id": "addon" }"#)?;
        let blast = "addon:sound/mininukeexplodesound";
        pack.sounds.insert(
            blast.into(),
            bri_weapons::SoundDef {
                variants: Vec::new(),
                sustain: None,
                file: "blast.wav".into(),
                spatial: None,
                environment: None,
                volume: 1.0,
                looping: false,
                local: false,
                music: false,
                stream_only: false,
                package: None,
                stock: false,
                seconds: None,
            },
        );
        let heard = |distance: f32| -> Result<f32> {
            let mut audio =
                ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
            audio.set_pack_sounds(dir.path(), &pack, dir.path());
            assert!(audio.warnings.is_empty(), "{:?}", audio.warnings);
            audio.profile(blast, Placement::World([0.0, 0.0, -distance]));
            audio.tick(0.2, Listener::default());
            let capture = audio.take_capture();
            Ok((capture.iter().map(|v| v * v).sum::<f32>() / capture.len().max(1) as f32).sqrt())
        };
        let (near, mid, far) = (heard(5.0)?, heard(35.0)?, heard(100.0)?);
        assert!(near > 0.01, "heard up close: {near}");
        assert!(
            mid > 0.0 && mid < near * 0.8,
            "fainter further off: {near} then {mid}"
        );
        assert_eq!(far, 0.0, "out of earshot");
        Ok(())
    }

    #[test]
    fn a_sound_that_cannot_play_is_a_counted_fallback_of_kind_sound() {
        report_fallback(&AudioError::UnknownSound(
            "audio-fallback-test-track".into(),
        ));
        report_fallback(&AudioError::UnknownSound(
            "audio-fallback-test-track".into(),
        ));
        let mine: Vec<_> = bri_console::fallback::snapshot()
            .into_iter()
            .filter(|e| e.item == "audio-fallback-test-track")
            .collect();
        assert_eq!(mine.len(), 1, "{mine:?}");
        assert_eq!(mine[0].kind, "sound");
        assert_eq!(mine[0].count, 2);
    }
    #[test]
    fn rule_music_volume_and_fade_apply_to_looping_and_one_shot_tracks() -> Result<()> {
        let fx = Pack::synthetic()?;
        for looping in [false, true] {
            let mut levels = Vec::new();
            for volume in [0.0, 0.01, 0.25, 1.0] {
                let mut audio =
                    ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
                audio.play_music(&bri_sim::session::MusicPlay {
                    track: Some(crate::testing::audio::MUSIC_SOUND.into()),
                    looping,
                    fade: 0.05,
                    volume,
                });
                // Before any fade update, the track must really start silent.
                let first = audio.runtime.render_offline(480);
                assert!(first.iter().all(|s| *s == 0.0));
                for _ in 0..10 {
                    audio.tick(0.01, Listener::default());
                }
                let pcm = audio.take_capture();
                assert!(pcm.len() >= 960 && pcm.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
                let tail = &pcm[pcm.len() - 960..];
                levels.push(
                    (tail.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / tail.len() as f64)
                        .sqrt(),
                );
                assert_eq!(
                    audio.stats().rejected,
                    0,
                    "quiet music must not be culled: {:?}",
                    audio.warnings
                );
                audio
                    .runtime
                    .set_volume(bri_audio::VolumeControl::Music, 0.0)?;
                audio.tick(0.05, Listener::default());
                let muted = audio.take_capture();
                assert!(muted[muted.len() / 2..].iter().all(|s| *s == 0.0));
            }
            assert_eq!(levels[0], 0.0);
            assert!(
                levels.windows(2).all(|w| w[0] < w[1]),
                "volumes: {levels:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn streamed_local_ambience_keeps_authored_range_and_handle_when_listener_returns() -> Result<()>
    {
        let fx = Pack::synthetic()?;
        let source = tempfile::tempdir()?;
        let rate = 48_000;
        let samples: Vec<f32> = (0..rate / 2)
            .map(|i| (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.2)
            .collect();
        std::fs::write(
            source.path().join("loop.wav"),
            bri_audio::wav::encode_pcm16(rate, 1, &samples),
        )?;
        for (reference, maximum) in [(45., 270.), (40., 200.)] {
            let mut audio =
                ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
            let pack: bri_weapons::Pack = serde_json::from_value(serde_json::json!({
                "schema_version":5,"id":"local-loop-probe","sounds":{
                    "test:local":{"file":"loop.wav","looping":true,"music":true,
                        "spatial":{"reference_distance":reference,"max_distance":maximum}}
                }
            }))?;
            audio.set_pack_sounds(source.path(), &pack, source.path());
            assert!(
                audio.pack_sound_failures.is_empty(),
                "{:?}",
                audio.pack_sound_failures
            );
            audio.play_ambient(&bri_sim::session::AmbientPlay {
                key: "local".into(),
                track: Some("test:local".into()),
                volume: 1.,
                fade: 0.,
                at: Some([0.; 3]),
                range: 100.,
            });
            let handle = audio.rule_ambient["local"].handle;
            let measure = |audio: &mut ClientAudio, distance| {
                audio.hear_world(|_| Hearing::CLEAR, Room::DRY);
                audio.tick(
                    0.4,
                    Listener {
                        position: [0., 0., distance],
                        ..Default::default()
                    },
                );
                let pcm = audio.take_capture();
                assert!(pcm.len() >= 9600 && pcm.iter().all(|v| v.is_finite()));
                (pcm[pcm.len() - 9600..]
                    .iter()
                    .map(|v| f64::from(*v).powi(2))
                    .sum::<f64>()
                    / 9600.)
                    .sqrt()
            };
            let near = measure(&mut audio, 0.);
            let middle = measure(&mut audio, (reference + maximum) * 0.5);
            let far = measure(&mut audio, maximum + 1.);
            let returned = measure(&mut audio, 0.);
            assert!(
                near > 0.001 && middle > 0. && middle < near * 0.9,
                "near{near}, middle{middle}"
            );
            assert!(far < 1e-8, "source audible beyond authored maximum: {far}");
            assert!(
                (returned - near).abs() < near * 0.02,
                "return changed level: {near} then{returned}"
            );
            assert_eq!(audio.rule_ambient["local"].handle, handle);
            assert_eq!(
                audio.stats().started,
                1,
                "moving out of range must not restart the loop"
            );
        }
        Ok(())
    }

    #[test]
    fn fresh_map_and_a_b_a_replay_keep_actual_pcm_level_and_clear_context() -> Result<()> {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let pack: bri_weapons::Pack = serde_json::from_value(serde_json::json!({
            "schema_version":5,"id":"context-test","sounds":{
                "test:outside":{"file":crate::testing::audio::TONE_PATH,"stock":true,"looping":true,"music":true,"environment":"exterior"},
                "test:inside":{"file":crate::testing::audio::TONE_PATH,"stock":true,"looping":true,"music":true,"environment":"interior"}
            }
        }))?;
        audio.set_pack_sounds(&fx.root, &pack, &fx.root);
        let measure =
            |audio: &mut ClientAudio, track: &str, exposure: crate::sound_carry::Exposure, room| {
                audio.play_ambient(&bri_sim::session::AmbientPlay {
                    key: "context".into(),
                    track: Some(track.into()),
                    volume: 1.,
                    fade: 0.,
                    at: None,
                    range: 100.,
                });
                audio.exposure = exposure;
                audio.hear_world(|_| Hearing::CLEAR, room);
                audio.tick(0.7, Listener::default());
                let pcm = audio.take_capture();
                assert!(pcm.len() >= 9600 && pcm.iter().all(|v| v.is_finite()));
                let rms = (pcm[pcm.len() - 9600..]
                    .iter()
                    .map(|v| f64::from(*v).powi(2))
                    .sum::<f64>()
                    / 9600.)
                    .sqrt();
                (rms, audio.rule_ambient["context"].handle)
            };
        let (fresh, first) = measure(&mut audio, "test:outside", Default::default(), Room::DRY);
        assert!(fresh > 1e-5);
        assert!(!audio.needs_map_interior_context());
        audio.clear();
        audio.take_capture();
        measure(
            &mut audio,
            "test:inside",
            crate::sound_carry::Exposure {
                cover: 1.,
                enclosure: 1.,
            },
            Room {
                wet: 0.4,
                decay_seconds: 0.3,
            },
        );
        assert!(audio.needs_map_interior_context());
        audio.clear();
        audio.take_capture();
        assert_eq!(audio.exposure.enclosure, 0.0);
        assert!(!audio.needs_map_interior_context());
        let (replayed, last) = measure(&mut audio, "test:outside", Default::default(), Room::DRY);
        assert!(
            (replayed - fresh).abs() < fresh * 0.02,
            "fresh{fresh}, afterA-B-A{replayed}"
        );
        assert_ne!(first, last);
        assert_eq!(audio.rule_ambient.len(), 1);
        assert_eq!(audio.acoustic_voices.len(), 1);
        assert_eq!(
            audio.stats().started,
            3,
            "no duplicate starts during map transitions"
        );
        Ok(())
    }

    #[test]
    fn authored_ambient_profile_reaches_existing_handles_and_queue_pressure_retries() -> Result<()>
    {
        let fx = Pack::synthetic()?;
        let mut audio = ClientAudio::load(&fx.root, &mut Settings::default(), OutputKind::Offline)?;
        let pack: bri_weapons::Pack = serde_json::from_value(serde_json::json!({
            "schema_version":1, "id":"ambience-probe", "sounds": {
                "test:exterior": {"file":crate::testing::audio::TONE_PATH,"stock":true,"looping":true,
                    "spatial":{"reference_distance":80.0,"max_distance":300.0},"environment":"exterior"},
                "test:neutral": {"file":crate::testing::audio::TONE_PATH,"stock":true,"looping":true}
            }
        }))?;
        audio.set_pack_sounds(&fx.root, &pack, &fx.root);
        assert_eq!(
            audio.pack_sounds["test:exterior"]
                .0
                .authored_spatial
                .unwrap()
                .reference_distance,
            80.0
        );
        for (key, track) in [("outside", "test:exterior"), ("unaffected", "test:neutral")] {
            audio.play_ambient(&bri_sim::session::AmbientPlay {
                key: key.into(),
                track: Some(track.into()),
                volume: 1.0,
                fade: 0.0,
                at: None,
                range: 100.0,
            });
        }
        audio.tick(0.05, Listener::default());
        let h = audio.rule_ambient["outside"].handle;
        assert_eq!(audio.acoustic_voices.len(), 1);
        audio.hear_world(|_| Hearing::CLEAR, Room::DRY);
        audio.tick(0.01, Listener::default());
        audio.exposure = crate::sound_carry::Exposure {
            cover: 1.0,
            enclosure: 1.0,
        };
        while audio.runtime.set_listener(Listener::default()).is_ok() {}
        audio.hear_world(|_| Hearing::CLEAR, Room::DRY);
        assert_eq!(audio.acoustic_voices[&h].sent, Some(Acoustics::CLEAR));
        audio.tick(0.01, Listener::default());
        audio.hear_world(|_| Hearing::CLEAR, Room::DRY);
        let sheltered = audio.acoustic_voices[&h].sent.unwrap();
        assert!(sheltered.gain < 0.2 && sheltered.muffle > 0.9);
        assert_eq!(audio.rule_ambient["outside"].handle, h);
        assert_eq!(audio.stats().started, 2);
        audio.clear();
        assert!(audio.acoustic_voices.is_empty());
        assert_eq!(
            audio
                .enclosure_probe
                .sample([0.; 3], 0, false, |_| false)
                .enclosure,
            0.0
        );
        Ok(())
    }
}

#[cfg(test)]
mod recorded_brick_tests {
    use super::*;
    #[test]
    fn recorded_profiles_decode_share_data_and_play_through_the_offline_spatial_mixer() -> Result<()>
    {
        let scratch = crate::testing::ScratchDir::new("recorded-brick-audio")?;
        crate::testing::audio::write_pack(scratch.path())?;
        let pack = bri_weapons::Pack::from_json(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packages/brick-destruction-audio/assets/weapons.json"
        )))?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/brick-destruction-audio/assets");
        let mut audio = ClientAudio::load(
            scratch.path(),
            &mut Settings::default(),
            OutputKind::Offline,
        )?;
        // A single loaded pack carries no package stamps: its own directory
        // serves as both roots.
        audio.set_pack_sounds(&root, &pack, &root);
        assert!(
            audio.pack_sound_failures.is_empty(),
            "{:?}",
            audio.pack_sound_failures
        );
        let profile = "brick-destruction-audio:impact";
        let (first, _) = audio.seeded_pack_asset(profile, 12).unwrap();
        let shaped = first.shaped(1.03, 18.);
        match (&first.data, &shaped.data) {
            (ClipData::Pcm(a), ClipData::Pcm(b)) => assert!(Arc::ptr_eq(a, b)),
            _ => panic!("short brick recordings must preload shared PCM"),
        }
        audio.contact_shaped(
            profile,
            [0., 0., -1.],
            12,
            Voice {
                volume: 0.8,
                pitch: 1.03,
                radius: 18.,
            },
        );
        audio.tick(0.3, Listener::default());
        let pcm = audio.take_capture();
        assert!(pcm.iter().any(|s| s.abs() > 1e-5));
        assert!(pcm.iter().all(|s| s.is_finite() && s.abs() < 1.));
        audio.clear();
        audio.contact_shaped(
            profile,
            [1000., 0., 0.],
            12,
            Voice {
                volume: 0.8,
                pitch: 1.03,
                radius: 18.,
            },
        );
        audio.tick(0.3, Listener::default());
        assert!(audio.take_capture().iter().all(|s| s.abs() < 1e-5));
        Ok(())
    }
}
