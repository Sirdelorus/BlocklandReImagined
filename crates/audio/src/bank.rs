//! Loading a native audio pack into playable, shareable assets.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::decode::{PcmClip, decode_all};
use crate::error::AudioError;
use crate::schema::{Bus, ClipEntry, ClipFormat, MixDefaults, PackManifest, Playback, SoundEntry};

/// Decoded or streamable audio data for one clip.
#[derive(Debug, Clone)]
pub enum ClipData {
    /// Preloaded PCM shared by every voice using it.
    Pcm(Arc<PcmClip>),
    /// Compressed original bytes decoded incrementally while playing.
    Stream(Arc<StreamingClip>),
    /// A music track the host streams while it plays (see [`crate::live`]):
    /// the pump decodes arriving bytes into a ring the mixer drains.
    Live(Arc<crate::live::LiveClip>),
}

#[derive(Debug)]
pub struct StreamingClip {
    pub bytes: Arc<[u8]>,
    pub extension: &'static str,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
}

impl ClipData {
    pub fn sample_rate(&self) -> u32 {
        match self {
            ClipData::Pcm(p) => p.sample_rate,
            ClipData::Stream(s) => s.sample_rate,
            ClipData::Live(l) => l.pump.sample_rate(),
        }
    }
    pub fn channels(&self) -> u16 {
        match self {
            ClipData::Pcm(p) => p.channels,
            ClipData::Stream(s) => s.channels,
            ClipData::Live(l) => l.pump.channels(),
        }
    }
}

/// Everything the mixer needs to play one sound; resolved on the game side so
/// the audio thread never performs lookups, file I/O or preloading.
#[derive(Debug)]
pub struct SoundAsset {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub playback: Playback,
    pub data: ClipData,
    /// Optional intro followed by a held PCM loop and a cancellable release.
    pub sustain: Option<Sustain>,
    /// Only an explicit native profile opts into preserving its distances
    /// during ambient conversion. Ordinary bank/default ranges stay legacy.
    pub authored_spatial: Option<crate::schema::Spatial>,
}

#[derive(Debug, Clone, Copy)]
pub struct Sustain {
    pub loop_start_frame: usize,
    pub attack_seconds: f32,
    pub release_seconds: f32,
}

/// Most bytes one clip from outside the bank may have (an Add-On's sound).
pub const MAX_DECODED_CLIP_BYTES: usize = 8 * 1024 * 1024;
/// Longest an Add-On's music track may play, in seconds (its sounds: 30).
pub const MAX_MUSIC_SECONDS: f64 = 600.0;

impl SoundAsset {
    /// A world sound from a WAV or Ogg Vorbis clip that is not in the bank
    /// (an Add-On's own), fully decoded: heard at full volume within
    /// `reference_distance` and fading out by `max_distance`, on the
    /// effects channel.
    pub fn decoded(
        id: &str,
        bytes: &[u8],
        extension: &str,
        reference_distance: f32,
        max_distance: f32,
    ) -> Result<Self, String> {
        if bytes.len() > MAX_DECODED_CLIP_BYTES {
            return Err(format!(
                "{} bytes is more than a sound may have ({MAX_DECODED_CLIP_BYTES})",
                bytes.len()
            ));
        }
        let extension = match extension.to_ascii_lowercase().as_str() {
            "wav" => "wav",
            "ogg" => "ogg",
            other => return Err(format!("`.{other}` is not a WAV or Ogg Vorbis sound")),
        };
        let (clip, _) = crate::decode::decode_all(bytes, Some(extension))?;
        if clip.frames() == 0 || clip.duration_seconds() > 30.0 {
            return Err("a sound must last between a moment and 30 seconds".into());
        }
        Ok(Self::world(
            id,
            ClipData::Pcm(Arc::new(clip)),
            reference_distance,
            max_distance,
        ))
    }
    /// [`SoundAsset::decoded`] for the sound file at `path`, read no
    /// further than a sound may be long. Both the game and the Add-On
    /// checker load Add-On sounds through this, so a file the checker
    /// passes is one the game can play.
    pub fn decoded_file(
        id: &str,
        path: &std::path::Path,
        reference_distance: f32,
        max_distance: f32,
    ) -> Result<Self, String> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| {
                f.take(MAX_DECODED_CLIP_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|e| e.to_string())?;
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        Self::decoded(id, &bytes, extension, reference_distance, max_distance)
    }
    /// An Add-On's music track from a WAV or Ogg Vorbis file at `path`:
    /// heard at the ears on the music bus, streamed while it plays, so it
    /// may run up to [`MAX_MUSIC_SECONDS`] rather than a sound's 30. The
    /// whole file is decoded once here, so a track that loads plays.
    pub fn music_file(id: &str, path: &std::path::Path) -> Result<Self, String> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| {
                f.take(MAX_DECODED_CLIP_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|e| e.to_string())?;
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        Self::music(id, bytes, &extension)
    }
    /// An Add-On's music track from its bytes, `extension` naming its
    /// format: the same checks [`Self::music_file`] makes, for a track a
    /// host streams on demand (a `stream_only` sound) instead of shipping
    /// it at join.
    pub fn music(id: &str, bytes: Vec<u8>, extension: &str) -> Result<Self, String> {
        if bytes.len() > MAX_DECODED_CLIP_BYTES {
            return Err(format!(
                "more than the {MAX_DECODED_CLIP_BYTES} bytes a music track may have"
            ));
        }
        let extension = match extension.to_ascii_lowercase().as_str() {
            "wav" => "wav",
            "ogg" => "ogg",
            other => return Err(format!("`.{other}` is not a WAV or Ogg Vorbis sound")),
        };
        let (clip, _) = crate::decode::decode_all(&bytes, Some(extension))?;
        if clip.frames() == 0 || clip.duration_seconds() > MAX_MUSIC_SECONDS {
            return Err(format!(
                "a music track must last between a moment and {MAX_MUSIC_SECONDS} seconds"
            ));
        }
        let data = ClipData::Stream(Arc::new(StreamingClip {
            bytes: Arc::from(bytes.into_boxed_slice()),
            extension,
            sample_rate: clip.sample_rate,
            channels: clip.channels,
            frames: clip.frames() as u64,
        }));
        let mut asset = Self::world(id, data, 1.0, 2.0);
        asset.playback.spatial = None;
        asset.playback.bus = Bus::Music;
        Ok(asset)
    }
    /// A music track the host streams while it plays (see [`crate::live`]):
    /// nothing is decoded up front, the pump learns the format as bytes
    /// arrive, and the mixer drains what lands.
    pub fn live(id: &str, pump: Arc<crate::live::Pump>) -> Self {
        let data = ClipData::Live(Arc::new(crate::live::LiveClip { pump }));
        let mut asset = Self::world(id, data, 1.0, 2.0);
        asset.playback.spatial = None;
        asset.playback.bus = Bus::Music;
        asset
    }
    /// This sound as rule music plays it: at the ears, on the music bus,
    /// looping or not; the clip is shared, not copied.
    /// This sound as a looping ambient bed on the effects bus: at the ears,
    /// or placed in the world heard out to `range` units.
    /// This sound as a looping source placed in the world: at full volume within `reference_distance`, fading by `falloff` out to
    /// `max_distance`, played at `pitch`, on the effects bus. Long sounds stream; the clip is shared, not copied.
    pub fn placed(
        &self,
        reference_distance: f32,
        max_distance: f32,
        pitch: f32,
        falloff: crate::schema::Falloff,
    ) -> Self {
        let mut playback = self.playback.clone();
        playback.spatial = Some(crate::schema::Spatial {
            reference_distance: reference_distance.max(0.01),
            max_distance: max_distance.max(reference_distance.max(0.01)),
            falloff,
        });
        playback.bus = Bus::Effects;
        playback.looping = true;
        playback.pitch = pitch;
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            playback,
            data: self.data.clone(),
            sustain: self.sustain,
            authored_spatial: self.authored_spatial,
        }
    }
    /// This sound played at `pitch` times its own, heard out to `radius`
    /// (the distance beyond which it is silent; 0 keeps its own reach).
    pub fn shaped(&self, pitch: f32, radius: f32) -> Self {
        let mut playback = self.playback.clone();
        playback.pitch *= pitch;
        if radius > 0.0
            && let Some(spatial) = &mut playback.spatial
        {
            let share = spatial.reference_distance / spatial.max_distance.max(0.01);
            spatial.max_distance = radius;
            spatial.reference_distance = (radius * share).max(0.01);
        }
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            playback,
            data: self.data.clone(),
            sustain: self.sustain,
            authored_spatial: self.authored_spatial,
        }
    }
    pub fn as_ambient(&self, range: Option<f32>) -> Self {
        let mut playback = self.playback.clone();
        playback.spatial = range.map(|range| {
            self.authored_spatial.unwrap_or(crate::schema::Spatial {
                reference_distance: (range * 0.25).max(1.0),
                max_distance: range.max(1.0),
                falloff: crate::schema::Falloff::Linear,
            })
        });
        playback.bus = Bus::Bed;
        playback.looping = true;
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            playback,
            data: self.data.clone(),
            sustain: self.sustain,
            authored_spatial: self.authored_spatial,
        }
    }
    pub fn as_music(&self, looping: bool) -> Self {
        let mut playback = self.playback.clone();
        playback.spatial = None;
        playback.bus = Bus::Music;
        playback.looping = looping;
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            playback,
            data: self.data.clone(),
            sustain: self.sustain,
            authored_spatial: self.authored_spatial,
        }
    }
    /// A world sound `id` playing `data` (a decoded clip, or one of the
    /// bank's), heard as [`SoundAsset::decoded`] describes.
    pub fn world(id: &str, data: ClipData, reference_distance: f32, max_distance: f32) -> Self {
        Self {
            id: Arc::from(id),
            name: Arc::from(id),
            playback: crate::schema::Playback {
                gain: 1.0,
                pitch: 1.0,
                looping: false,
                spatial: Some(crate::schema::Spatial {
                    reference_distance,
                    max_distance,
                    falloff: crate::schema::Falloff::Linear,
                }),
                channel: 2,
                bus: crate::schema::Bus::Effects,
            },
            data,
            sustain: None,
            authored_spatial: None,
        }
    }
}

/// Options for [`SoundBank::load`].
#[derive(Debug, Clone)]
pub struct BankOptions {
    /// Recompute SHA-256 of each clip file and compare with the manifest.
    pub verify_hashes: bool,
    /// Upper bound for resident decoded PCM (bytes). Loading fails cleanly if
    /// preloaded clips would exceed it.
    pub max_resident_bytes: u64,
    /// Honour the manifest's `stream` flag (music). If false everything is preloaded.
    pub allow_streaming: bool,
    /// Content root (the `content/` directory) Add-On-stored clips resolve
    /// against: a clip whose manifest entry carries `addon_dir` is read from
    /// `<content_root>/<addon_dir>/<file>` instead of the pack directory.
    /// Loading a pack with such clips and leaving this unset fails cleanly.
    pub content_root: Option<PathBuf>,
}

impl Default for BankOptions {
    fn default() -> Self {
        Self {
            verify_hashes: true,
            max_resident_bytes: 64 * 1024 * 1024,
            allow_streaming: true,
            content_root: None,
        }
    }
}

/// Loaded pack. Cheap to share (`Arc<SoundBank>`), immutable after load.
#[derive(Debug)]
pub struct SoundBank {
    manifest: PackManifest,
    ready: HashMap<String, Arc<SoundAsset>>,
    unavailable: HashMap<String, String>,
    /// lower-case datablock name / id -> canonical id
    aliases: HashMap<String, String>,
    /// Loaded clips by lower-case v20 path (`base/data/sound/x.wav`).
    sources: HashMap<String, ClipData>,
    resident_bytes: u64,
    streamed_clips: usize,
}

impl SoundBank {
    /// Load `manifest.json` and clip files from a pack directory.
    pub fn load(pack_dir: impl AsRef<Path>, options: &BankOptions) -> Result<Self, AudioError> {
        let dir = pack_dir.as_ref().to_path_buf();
        let manifest_path = dir.join("manifest.json");
        let text = std::fs::read_to_string(&manifest_path).map_err(|e| AudioError::Io {
            path: manifest_path.display().to_string(),
            message: e.to_string(),
        })?;
        let manifest: PackManifest =
            serde_json::from_str(&text).map_err(|e| AudioError::Manifest {
                path: manifest_path.display().to_string(),
                message: e.to_string(),
            })?;
        let pack_id = manifest.pack_id.clone();
        Self::from_manifest(manifest, options, |clip| {
            let p: PathBuf = match clip.path_in(&dir, options.content_root.as_deref()) {
                Some(p) => p,
                None => {
                    return Err(AudioError::Manifest {
                        path: pack_id.clone(),
                        message: format!(
                            "clip {} is stored in Add-On {} but no content root was given",
                            clip.id,
                            clip.addon_dir.as_deref().unwrap_or("?")
                        ),
                    });
                }
            };
            std::fs::read(&p).map_err(|e| AudioError::Io {
                path: p.display().to_string(),
                message: e.to_string(),
            })
        })
    }

    /// Build a bank from a manifest and a byte loader (used by tests/tools).
    pub fn from_manifest(
        manifest: PackManifest,
        options: &BankOptions,
        mut read_clip: impl FnMut(&ClipEntry) -> Result<Vec<u8>, AudioError>,
    ) -> Result<Self, AudioError> {
        manifest
            .validate()
            .map_err(|message| AudioError::Manifest {
                path: manifest.pack_id.clone(),
                message,
            })?;

        // Only clips referenced by a ready sound are loaded.
        let mut needed: HashMap<&str, &ClipEntry> = HashMap::new();
        let clips: HashMap<&str, &ClipEntry> =
            manifest.clips.iter().map(|c| (c.id.as_str(), c)).collect();
        for s in manifest.sounds.iter().filter(|s| s.is_ready()) {
            if let Some(c) = s.clip.as_deref().and_then(|id| clips.get(id)) {
                needed.insert(c.id.as_str(), c);
            }
        }
        let mut loaded: HashMap<String, ClipData> = HashMap::new();
        let mut resident = 0u64;
        let mut streamed = 0usize;
        let mut ids: Vec<&str> = needed.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let clip = needed[id];
            let bytes = read_clip(clip)?;
            if options.verify_hashes {
                let actual = hex(&Sha256::digest(&bytes));
                if actual != clip.sha256 {
                    return Err(AudioError::Integrity {
                        clip: clip.id.clone(),
                        expected: clip.sha256.clone(),
                        actual,
                    });
                }
            }
            let ext = match clip.format {
                ClipFormat::Wav => "wav",
                ClipFormat::OggVorbis => "ogg",
            };
            let data = if clip.stream && options.allow_streaming {
                streamed += 1;
                resident += bytes.len() as u64;
                ClipData::Stream(Arc::new(StreamingClip {
                    bytes: Arc::from(bytes.into_boxed_slice()),
                    extension: ext,
                    sample_rate: clip.sample_rate,
                    channels: clip.channels,
                    frames: clip.frames,
                }))
            } else {
                let (pcm, _) =
                    decode_all(&bytes, Some(ext)).map_err(|message| AudioError::Decode {
                        clip: clip.id.clone(),
                        message,
                    })?;
                if pcm.sample_rate != clip.sample_rate || pcm.channels != clip.channels {
                    return Err(AudioError::Decode {
                        clip: clip.id.clone(),
                        message: format!(
                            "decoded {} Hz/{} ch, manifest says {} Hz/{} ch",
                            pcm.sample_rate, pcm.channels, clip.sample_rate, clip.channels
                        ),
                    });
                }
                resident += pcm.resident_bytes();
                ClipData::Pcm(Arc::new(pcm))
            };
            if resident > options.max_resident_bytes {
                return Err(AudioError::MemoryBudget {
                    needed: resident,
                    budget: options.max_resident_bytes,
                });
            }
            loaded.insert(clip.id.clone(), data);
        }

        let mut ready = HashMap::new();
        let mut unavailable = HashMap::new();
        let mut aliases = HashMap::new();
        for s in &manifest.sounds {
            aliases.insert(s.id.to_ascii_lowercase(), s.id.clone());
            // Datablock names are unique case-insensitively in Torque; the first
            // (canonical) entry wins if a generated name ever collided.
            aliases
                .entry(s.name.to_ascii_lowercase())
                .or_insert_with(|| s.id.clone());
            match s
                .clip
                .as_deref()
                .and_then(|c| loaded.get(c))
                .filter(|_| s.is_ready())
            {
                Some(data) => {
                    ready.insert(
                        s.id.clone(),
                        Arc::new(SoundAsset {
                            id: Arc::from(s.id.as_str()),
                            name: Arc::from(s.name.as_str()),
                            playback: s.playback.clone(),
                            data: data.clone(),
                            sustain: None,
                            authored_spatial: None,
                        }),
                    );
                }
                None => {
                    unavailable.insert(s.id.clone(), describe_status(s));
                }
            }
        }
        let sources = manifest
            .clips
            .iter()
            .filter_map(|c| Some((c, loaded.get(&c.id)?)))
            .flat_map(|(c, data)| {
                c.sources.iter().map(move |s| {
                    (
                        s.virtual_path.replace('\\', "/").to_ascii_lowercase(),
                        data.clone(),
                    )
                })
            })
            .collect();
        Ok(Self {
            manifest,
            ready,
            unavailable,
            aliases,
            sources,
            resident_bytes: resident,
            streamed_clips: streamed,
        })
    }

    /// Resolve by stable id (`v20/sound/jumpsound`) or vanilla datablock name
    /// (`JumpSound`), case-insensitively.
    pub fn resolve(&self, id_or_name: &str) -> Result<&Arc<SoundAsset>, AudioError> {
        let key = id_or_name.to_ascii_lowercase();
        let id = self
            .aliases
            .get(&key)
            .ok_or_else(|| AudioError::UnknownSound(id_or_name.to_string()))?;
        match self.ready.get(id) {
            Some(a) => Ok(a),
            None => Err(AudioError::SoundUnavailable {
                sound: id.clone(),
                reason: self
                    .unavailable
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| "not loaded".into()),
            }),
        }
    }

    /// The loaded clip of the game's file at `virtual_path`
    /// (`base/data/sound/vehicleExplosion.wav`), case-insensitively: what
    /// an Add-On's `AudioProfile` naming that file plays.
    pub fn clip_at(&self, virtual_path: &str) -> Option<&ClipData> {
        self.sources
            .get(&virtual_path.replace('\\', "/").to_ascii_lowercase())
    }
    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }
    pub fn defaults(&self) -> &MixDefaults {
        &self.manifest.defaults
    }
    pub fn ready_count(&self) -> usize {
        self.ready.len()
    }
    pub fn unavailable(&self) -> impl Iterator<Item = (&str, &str)> {
        self.unavailable
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }
    /// Decoded PCM plus retained compressed stream bytes.
    pub fn resident_bytes(&self) -> u64 {
        self.resident_bytes
    }
    pub fn streamed_clips(&self) -> usize {
        self.streamed_clips
    }
    /// Native sound id bound to a vanilla trigger key, if any.
    pub fn trigger(&self, key: &str) -> Option<&str> {
        self.manifest
            .triggers
            .iter()
            .find(|t| t.key == key)
            .map(|t| t.sound.as_str())
    }
    /// Is this a music-bus sound?
    pub fn is_music(&self, id: &str) -> bool {
        self.ready
            .get(id)
            .is_some_and(|a| a.playback.bus == Bus::Music)
    }
}

fn describe_status(s: &SoundEntry) -> String {
    use crate::schema::SoundStatus::*;
    match &s.status {
        Ready => "clip not loaded".into(),
        MissingClip { requested, .. } => {
            format!("authored file {requested:?} is missing from the reference installation")
        }
        MissingDescription { requested } => format!("description {requested:?} is undefined"),
        Undecodable { file } => format!("{file} exists but cannot be decoded"),
        RejectedByVanilla { reason } => format!("vanilla rejects this profile: {reason}"),
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}
