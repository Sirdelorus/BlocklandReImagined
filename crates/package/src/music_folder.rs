//! Drop-in personal music: the content root's [`addons/music`](FOLDER)
//! folder, where v20 kept its `Add-Ons/Music/`, scanned at startup and on
//! demand so
//! every playable file in it becomes a track the host offers and rules play,
//! with no Add-On authoring. The folder belongs to no package: its files
//! enter no package's hash, so dropping or editing a track can never change
//! a package identity or refuse a join. Files the audio pack manages (its
//! manifest stores clips under the folder) are left to the pack, which
//! registers their ids and names already; everything else is a drop-in
//! track, named by its path so the same folder on two machines names the
//! same track. A scan never fails the game: a missing folder is empty, and
//! a file that cannot be used is passed over with its reason named.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The folder under the content root drop-in music is discovered from:
/// the add-ons tree's music folder, where v20's `Add-Ons/Music/` sat.
pub const FOLDER: &str = "addons/music";

/// The most bytes one drop-in track may occupy: the game's own decoded
/// music bound, which [`FOLDER`]'s loaders enforce; a larger file is
/// skipped here, named, so the scan need not decode it.
pub const MAX_TRACK_BYTES: u64 = 8 * 1024 * 1024;

/// How many tracks one scan keeps, past which the rest are skipped, named.
pub const MAX_TRACKS: usize = 512;

/// One drop-in track: what the music folder yielded, named by its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// The track's id — `music:` followed by its path's slug, lower case.
    /// Rules and bricks name tracks by this, and the same path on another
    /// machine yields the same id.
    pub id: String,
    /// The display name: the path's words with separators as spaces, as the
    /// Music Files screen lists tracks and their prefs key them
    /// (`$Music__<Name>`).
    pub name: String,
    /// The file's path under the content root, with forward slashes.
    pub relative: String,
    /// Where the file is on disk.
    pub path: PathBuf,
}

/// A file the scan passed over or renamed, with the plain-words reason the
/// log carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The file's path under the content root, with forward slashes.
    pub relative: String,
    /// Why it was skipped or renamed.
    pub reason: String,
}

/// What one scan of the music folder found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// Every usable track, sorted by relative path; ids are assigned in
    /// that order, so two machines holding the same folder agree on them.
    pub tracks: Vec<Track>,
    /// Every file passed over or renamed, sorted by relative path.
    pub problems: Vec<Problem>,
}

/// The clip paths the audio pack's manifest stores under [`FOLDER`], as its
/// `clips` entries give them (`<addon_dir>/<file>`). The scan leaves those
/// to the pack.
pub fn pack_managed(manifest: &serde_json::Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(clips) = manifest["clips"].as_array() {
        for clip in clips {
            if let (Some(dir), Some(file)) = (clip["addon_dir"].as_str(), clip["file"].as_str()) {
                out.insert(format!("{dir}/{file}"));
            }
        }
    }
    out
}

/// Scan `<content_root>/[addons/music]` recursively, albums and all. Audio files
/// become tracks named by their path; the audio pack's own clips stored
/// under the folder are left to it; links, oversize files and anything
/// unreadable are passed over with their reason named; everything else a
/// folder may hold is silent, because a note beside the songs is not a
/// broken song.
pub fn scan(content_root: &Path, pack_managed: &BTreeSet<String>) -> Scan {
    let folder = content_root.join(FOLDER);
    let mut problems = Vec::new();
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    if folder.symlink_metadata().is_ok() {
        if folder.is_dir() {
            // The walk is iterative and never follows a link: a folder of
            // one's own music is not a way into the rest of the disk.
            let mut pending = vec![folder.clone()];
            while let Some(dir) = pending.pop() {
                match fs::read_dir(&dir) {
                    Ok(entries) => {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            let relative = relative_of(content_root, &path);
                            let Ok(kind) = entry.file_type() else {
                                problems.push(Problem {
                                    relative,
                                    reason: "its type could not be read".to_string(),
                                });
                                continue;
                            };
                            if kind.is_symlink() {
                                problems.push(Problem {
                                    relative,
                                    reason: "is a link, which the music folder does not follow"
                                        .to_string(),
                                });
                            } else if kind.is_dir() {
                                // Dot-folders are not albums (the Add-Ons
                                // scan passes them over the same way).
                                if !entry.file_name().to_string_lossy().starts_with('.') {
                                    pending.push(path);
                                }
                            } else if is_track_extension(&path) {
                                found.push((relative, path));
                            }
                        }
                    }
                    Err(error) => problems.push(Problem {
                        relative: relative_of(content_root, &dir),
                        reason: format!("could not be read: {error}"),
                    }),
                }
            }
        } else {
            problems.push(Problem {
                relative: relative_of(content_root, &folder),
                reason: "is not a folder".to_string(),
            });
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Scan::default();
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for (relative, path) in found {
        if pack_managed.contains(&relative) {
            // The audio pack stores this clip under the folder and
            // registers its id and name; a second registration would only
            // list the same song twice.
            continue;
        }
        if let Some(problem) = crate::path::problem(&relative) {
            problems.push(Problem {
                relative,
                reason: problem,
            });
            continue;
        }
        match fs::metadata(&path) {
            Err(error) => problems.push(Problem {
                relative,
                reason: format!("could not be read: {error}"),
            }),
            Ok(meta) if meta.len() > MAX_TRACK_BYTES => problems.push(Problem {
                relative,
                reason: format!("it exceeds {MAX_TRACK_BYTES} bytes"),
            }),
            Ok(_) => {
                if out.tracks.len() >= MAX_TRACKS {
                    problems.push(Problem {
                        relative,
                        reason: format!("the folder holds more than {MAX_TRACKS} tracks"),
                    });
                    continue;
                }
                let stem = stem_of(&relative);
                let slug = slug_of(stem);
                if slug.is_empty() {
                    problems.push(Problem {
                        relative,
                        reason: "its name has no letters or digits to go by".to_string(),
                    });
                    continue;
                }
                let mut id = format!("music:{slug}");
                let mut suffix = 2;
                while ids.contains(&id) {
                    id = format!("music:{slug}_{suffix}");
                    suffix += 1;
                }
                if id != format!("music:{slug}") {
                    problems.push(Problem {
                        relative: relative.clone(),
                        reason: format!("its name was taken by another track, so it is {id}"),
                    });
                }
                ids.insert(id.clone());
                out.tracks.push(Track {
                    id,
                    name: display_of(stem),
                    relative,
                    path,
                });
            }
        }
    }
    problems.sort_by(|a, b| a.relative.cmp(&b.relative));
    out.problems = problems;
    out
}

/// Whether a file is audio the game decodes: PCM WAV or Ogg Vorbis, in any
/// case of the extension. Anything else is not music and passes in silence.
fn is_track_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("ogg"))
}

/// The path under the content root with forward slashes, for reports and
/// for the audio pack's managed-clip comparison.
fn relative_of(content_root: &Path, path: &Path) -> String {
    path.strip_prefix(content_root)
        .map(|rest| rest.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"))
}

/// The file's path without the music folder's prefix or its extension:
/// `addons/music/My Album/track1.ogg` gives `My Album/track1`.
fn stem_of(relative: &str) -> &str {
    let stem = relative
        .strip_prefix(&format!("{FOLDER}/"))
        .unwrap_or(relative);
    match stem.rsplit_once('.') {
        Some((before, _)) if !before.is_empty() => before,
        _ => stem,
    }
}

/// The stem as one lower-case slug: separators and anything not a letter or
/// digit become `_`, runs collapse, and edges trim — `My Album/track1`
/// gives `my_album_track1`, the id's tail.
fn slug_of(stem: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push('_');
            }
            pending = false;
            out.extend(ch.to_lowercase());
        } else {
            pending = true;
        }
    }
    out
}

/// The stem as a display name: its words with separators as spaces, casing
/// kept — `My Album/track1` gives "My Album track1", `stress_` gives
/// "Stress", as v20's Music Files listed them.
fn display_of(stem: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for ch in stem.chars() {
        if ch.is_alphanumeric() {
            if pending && !out.is_empty() {
                out.push(' ');
            }
            pending = false;
            out.push(ch);
        } else {
            pending = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bri-music-folder-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(FOLDER)).unwrap();
        dir
    }

    fn put(root: &Path, relative: &str, len: u64) {
        let path = root.join(FOLDER).join(relative);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        if len == 0 {
            fs::write(&path, b"x").unwrap();
        } else {
            let file = fs::File::create(&path).unwrap();
            file.set_len(len).unwrap();
        }
    }

    fn managed(entries: &[(&str, &str)]) -> BTreeSet<String> {
        let clips: Vec<serde_json::Value> = entries
            .iter()
            .map(|(dir, file)| serde_json::json!({ "addon_dir": dir, "file": file }))
            .collect();
        pack_managed(&serde_json::json!({ "clips": clips }))
    }

    #[test]
    fn an_absent_folder_is_empty_and_silent() {
        let dir =
            std::env::temp_dir().join(format!("bri-music-folder-absent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let scan = scan(&dir, &BTreeSet::new());
        assert_eq!(scan, Scan::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_is_not_a_folder_is_one_problem() {
        let dir =
            std::env::temp_dir().join(format!("bri-music-folder-notdir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(dir.join(FOLDER).parent().unwrap()).unwrap();
        fs::write(dir.join(FOLDER), b"not a folder").unwrap();
        let scan = scan(&dir, &BTreeSet::new());
        assert!(scan.tracks.is_empty());
        assert_eq!(scan.problems.len(), 1);
        assert_eq!(scan.problems[0].relative, "addons/music");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_files_become_tracks_and_the_rest_pass_in_silence() {
        let dir = root("flat");
        put(&dir, "song.ogg", 0);
        put(&dir, "tone.wav", 0);
        put(&dir, "SONG2.OGG", 0);
        put(&dir, "notes.txt", 0);
        put(&dir, "art.png", 0);
        put(&dir, ".hidden/track.ogg", 0);
        let scan = scan(&dir, &BTreeSet::new());
        assert!(scan.problems.is_empty(), "{:?}", scan.problems);
        // Paths sort byte-wise, so `SONG2.OGG` precedes `song.ogg`: the
        // order is deterministic (and casing is kept in the names) even
        // though ids lower-case.
        let ids: Vec<&str> = scan.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["music:song2", "music:song", "music:tone"]);
        let names: Vec<&str> = scan.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["SONG2", "song", "tone"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn albums_scan_recursively_and_paths_keep_tracks_apart() {
        let dir = root("albums");
        put(&dir, "My Album/track1.ogg", 0);
        put(&dir, "My Album/track2.ogg", 0);
        put(&dir, "Other/track1.ogg", 0);
        let scan = scan(&dir, &BTreeSet::new());
        assert!(scan.problems.is_empty(), "{:?}", scan.problems);
        let ids: Vec<&str> = scan.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "music:my_album_track1",
                "music:my_album_track2",
                "music:other_track1"
            ]
        );
        assert_eq!(scan.tracks[0].name, "My Album track1");
        assert_eq!(scan.tracks[0].relative, "addons/music/My Album/track1.ogg");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_packs_own_clips_are_left_to_the_pack() {
        let dir = root("managed");
        put(&dir, "peaceful.ogg", 0);
        put(&dir, "rock.ogg", 0);
        let set = managed(&[("addons/music", "peaceful.ogg")]);
        let scan = scan(&dir, &set);
        assert!(scan.problems.is_empty());
        assert_eq!(scan.tracks.len(), 1);
        assert_eq!(scan.tracks[0].id, "music:rock");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_oversize_track_is_skipped_by_name() {
        let dir = root("oversize");
        put(&dir, "huge.ogg", MAX_TRACK_BYTES + 1);
        put(&dir, "fine.ogg", MAX_TRACK_BYTES);
        let scan = scan(&dir, &BTreeSet::new());
        assert_eq!(scan.tracks.len(), 1);
        assert_eq!(scan.tracks[0].id, "music:fine");
        assert_eq!(scan.problems.len(), 1);
        assert_eq!(scan.problems[0].relative, "addons/music/huge.ogg");
        assert!(scan.problems[0].reason.contains("exceeds"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_colliding_name_gets_a_suffix_and_a_note() {
        let dir = root("collision");
        put(&dir, "a/b.ogg", 0);
        put(&dir, "a_b.ogg", 0);
        let scan = scan(&dir, &BTreeSet::new());
        // Sorted by path: "a/b.ogg" precedes "a_b.ogg", so the album's
        // track keeps the plain id and the flat one is suffixed.
        let ids: Vec<&str> = scan.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["music:a_b", "music:a_b_2"]);
        assert_eq!(scan.problems.len(), 1);
        assert!(scan.problems[0].reason.contains("music:a_b"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_without_letters_or_digits_is_skipped() {
        let dir = root("noname");
        put(&dir, "___ .ogg", 0);
        let scan = scan(&dir, &BTreeSet::new());
        assert!(scan.tracks.is_empty());
        assert_eq!(scan.problems.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_passed_over_not_followed() {
        let dir = root("links");
        std::os::unix::fs::symlink(
            dir.join(FOLDER).join("song.ogg"),
            dir.join(FOLDER).join("link.ogg"),
        )
        .unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join(FOLDER).join("album")).unwrap();
        let scan = scan(&dir, &BTreeSet::new());
        assert!(scan.tracks.is_empty());
        assert_eq!(scan.problems.len(), 2);
        assert!(scan.problems.iter().all(|p| p.reason.contains("link")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn more_tracks_than_the_cap_are_named() {
        let dir = root("cap");
        for i in 0..=(MAX_TRACKS as u32) {
            put(&dir, &format!("song{i}.ogg"), 0);
        }
        let scan = scan(&dir, &BTreeSet::new());
        assert_eq!(scan.tracks.len(), MAX_TRACKS);
        assert_eq!(scan.problems.len(), 1);
        assert!(scan.problems[0].reason.contains(&MAX_TRACKS.to_string()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_same_folder_yields_the_same_scan_twice() {
        let dir = root("stable");
        put(&dir, "z.ogg", 0);
        put(&dir, "a/second.ogg", 0);
        put(&dir, "b.ogg", 0);
        let first = scan(&dir, &BTreeSet::new());
        let second = scan(&dir, &BTreeSet::new());
        assert_eq!(first, second);
        assert!(!first.tracks.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pack_managed_reads_addon_dir_clips_only() {
        let manifest = serde_json::json!({
            "clips": [
                { "id": "a", "file": "clips/x.ogg" },
                { "id": "b", "file": "Peaceful.ogg", "addon_dir": "addons/music" },
                { "id": "c", "file": "sub/tone.wav", "addon_dir": "addons/pack" }
            ]
        });
        assert_eq!(
            pack_managed(&manifest),
            ["addons/music/Peaceful.ogg", "addons/pack/sub/tone.wav"]
                .into_iter()
                .map(str::to_string)
                .collect()
        );
        assert!(pack_managed(&serde_json::json!({})).is_empty());
    }
}
