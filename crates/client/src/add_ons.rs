//! The Add-Ons screen's host side: reads the package library under the
//! content root, turns it into display rows, and applies the player's
//! changes. Players only ever see "Add-Ons"; "package" is the code's word.
//! The mechanism (lists, dependencies, refusals) is `bri_package::library`;
//! the words and grouping here are presentation only.
use anyhow::{Context, Result};
use bri_package::classic::{self, Record, State, Step};
use bri_package::core_addons;
use bri_package::defaults;
use bri_package::diag::Severity;
use bri_package::library::{Library, LibraryEntry};
use bri_package::packages::Side;
use bri_ui::api::{AddOnRow, AddOnsView};
use std::io::Read;
use std::path::Path;

/// The one row standing for every base game package.
pub const BASE_ROW: &str = "base";
const BASE_CATEGORY: &str = "Base Game";

/// Group headings by provided kind, first match wins; anything else is
/// "Other". Kinds are open-ended, so unknown ones still show.
const CATEGORIES: &[(&str, &[&str])] = &[
    (
        "Game Modes & Worlds",
        &["world", "gamemode", "mode", "map", "minigame"],
    ),
    (
        "Weapons & Items",
        &["weapons", "weapon", "item", "items", "tool"],
    ),
    ("Bricks", &["bricks", "brick", "print", "prints"]),
    ("Vehicles & Bots", &["vehicles", "vehicle", "bots", "bot"]),
    (
        "Gameplay",
        &["behaviour", "script", "entity", "event", "events"],
    ),
    (
        "Looks, Sounds & HUD",
        &[
            "hud", "ui", "model", "sound", "sounds", "texture", "avatar", "effects", "music",
        ],
    ),
    // Grounds, skies and waters are the scenery of a world: they only
    // provide images, so give them their own heading instead of leaving
    // them under "Other". gamemode_slayer also provides images, but its
    // weapons and bricks match an earlier heading first, so it stays put.
    ("Environment", &["image"]),
];

pub fn view(root: &Path) -> AddOnsView {
    match Library::scan(root) {
        Ok(library) => AddOnsView {
            rows: rows(&library, &State::load(root)),
            notice: library
                .problems
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join(" "),
        },
        Err(error) => AddOnsView {
            rows: vec![],
            notice: format!("The add-on list could not be read: {error:#}"),
        },
    }
}

/// List under each row the problems [`crate::add_on_health`] found with
/// that Add-On when the game last loaded, and sum them up in the notice.
pub fn with_health(view: &mut AddOnsView, health: &crate::add_on_health::AddOnHealth) {
    for row in &mut view.rows {
        for line in health.lines_for(&row.id, &row.name) {
            if !row.problems.contains(&line) {
                row.problems.push(line);
            }
        }
    }
    if let Some(summary) = health.summary() {
        view.notice = if view.notice.is_empty() {
            summary
        } else {
            format!("{summary} {}", view.notice)
        };
    }
}

/// Say under each enabled row whose rules or bodies a Custom game leaves
/// out which games play it ([`bri_package_runtime::Catalog::plays_only`]),
/// from `server`, every enabled package as hosting loads them.
pub fn with_plays_only(view: &mut AddOnsView, server: Option<&bri_package_runtime::Catalog>) {
    let Some(server) = server else {
        return;
    };
    for row in &mut view.rows {
        row.plays_only = server.plays_only(&row.id).unwrap_or_default();
    }
}

/// The Can't Join rows for a join refused over differing add-ons, named as
/// the player's own list names them. `None` for any other failure.
pub fn mismatch(root: &Path, reason: &str) -> Option<bri_ui::api::AddOnMismatch> {
    let refused = bri_package::environment::parse_refusal(reason)?;
    let library = Library::scan(root).ok();
    let name = |id: &str| {
        library
            .as_ref()
            .and_then(|l| l.get(id))
            .map_or(id.to_string(), |e| e.name().to_string())
    };
    let base: Vec<String> = bri_package::packages::PackageSet::base()
        .packages
        .into_iter()
        .map(|p| p.id)
        .collect();
    let is_base = |id: &str| base.iter().any(|b| b == id);
    // Equal version numbers explain nothing: say what differs instead.
    let same: Vec<&bri_package::environment::RefusedPackage> = refused
        .iter()
        .filter(|r| r.server.is_some() && r.server == r.client)
        .collect();
    let explanation = match same.as_slice() {
        [] => String::new(),
        [r, ..] if is_base(&r.id) => format!(
            "{} has the same version on both computers but different files.              The base game is imported from each computer's own Blockland v20 folder,              so one copy came from an older build of this game or was changed after              importing. Install both computers from the same game package.",
            name(&r.id)
        ),
        [r, ..] => format!(
            "{} has the same version on both computers but different files:              one copy was edited or rebuilt without a new version number.              Use the same copy as the host.",
            name(&r.id)
        ),
    };
    Some(bri_ui::api::AddOnMismatch {
        base_game: refused.iter().any(|r| is_base(&r.id)),
        explanation,
        rows: refused
            .into_iter()
            .map(|r| bri_ui::api::MismatchRow {
                name: name(&r.id),
                server: r.server.unwrap_or_default(),
                yours: r.client.unwrap_or_default(),
            })
            .collect(),
    })
}

/// Turn one add-on on or off, with what it needs or what needs it.
pub fn set_enabled(root: &Path, id: &str, enabled: bool) -> Result<AddOnsView> {
    let mut library = Library::scan(root)?;
    anyhow::ensure!(id != BASE_ROW, "The base game stays on.");
    let plan = library.plan(id, enabled);
    if !plan.allowed() {
        anyhow::bail!(
            "{}",
            plan.refused
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    let also: Vec<String> = plan
        .also
        .iter()
        .map(|i| library.get(i).map_or(i.clone(), |e| e.name().to_string()))
        .collect();
    let name = library
        .get(id)
        .map_or(id.to_string(), |e| e.name().to_string());
    library.apply(&plan)?;
    let mut out = AddOnsView {
        rows: rows(&library, &State::load(root)),
        notice: format!("{name} is {}.", if enabled { "on" } else { "off" }),
    };
    if !also.is_empty() {
        out.notice.push_str(&format!(
            " Also turned {}: {}.",
            if enabled { "on" } else { "off" },
            also.join(", ")
        ));
    }
    out.notice
        .push_str(" Changes apply the next time you start a game.");
    Ok(out)
}

/// Back to the defaults (v20's "Default"): the base game, the core
/// Add-Ons (`packages/core-addons.json`) and the default Add-Ons
/// (`packages/default-addons.json`) on, every other add-on off.
pub fn defaults(root: &Path) -> Result<AddOnsView> {
    let mut library = Library::scan(root)?;
    let (mut off, mut on) = (0, 0);
    // Dependents go with the package they need, so one pass settles it.
    // Defaults need only the base game and each other, so none goes.
    while let Some(id) = library
        .entries
        .iter()
        .find(|e| {
            e.enabled
                && !e.required
                && !defaults::is_default(e.id())
                && !core_addons::is_core(e.id())
                && library.companion_of(e.id()).is_none()
        })
        .map(|e| e.id().to_string())
    {
        let plan = library.plan(&id, false);
        off += 1 + plan.also.len();
        library.apply(&plan)?;
    }
    for addon in defaults::list().iter().filter(|a| a.enabled) {
        if library.get(&addon.id).is_some_and(|e| !e.enabled) {
            let plan = library.plan(&addon.id, true);
            if plan.allowed() {
                on += 1 + plan.also.len();
                library.apply(&plan)?;
            }
        }
    }
    // Core Add-Ons are the stock the original game keeps on: v20's
    // Default turns its stock Add-Ons back on, and its stock maps,
    // decals, faces and the grounds, skies and waters are not choices
    // at all. One found off comes back; none of them depends on another
    // pack, so turning one on drags nothing in.
    for id in core_addons::list() {
        if library.get(id).is_some_and(|e| !e.enabled) {
            let plan = library.plan(id, true);
            if plan.allowed() {
                on += 1 + plan.also.len();
                library.apply(&plan)?;
            }
        }
    }
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let notice = match (off, on) {
        (0, 0) => "Only the base game, the core Add-Ons and the default Add-Ons are on.".into(),
        (off, 0) => format!("Turned off {off} add-on{}.", plural(off)),
        (0, on) => format!("Turned on {on} add-on{}.", plural(on)),
        (off, on) => format!(
            "Turned off {off} add-on{} and turned on {on} add-on{}.",
            plural(off),
            plural(on)
        ),
    };
    Ok(AddOnsView {
        rows: rows(&library, &State::load(root)),
        notice: match (off, on) {
            (0, 0) => notice,
            _ => format!("{notice} Changes apply the next time you start a game."),
        },
    })
}

pub fn rows(library: &Library, state: &State) -> Vec<AddOnRow> {
    let base: Vec<&LibraryEntry> = library.entries.iter().filter(|e| e.required).collect();
    let mut out = Vec::new();
    if !base.is_empty() {
        let problems: Vec<String> = base
            .iter()
            .flat_map(|e| {
                e.problems
                    .iter()
                    .map(move |d| format!("{}: {}", e.id(), d.message))
            })
            .collect();
        out.push(AddOnRow {
            id: BASE_ROW.into(),
            name: "Blockland v20".into(),
            version: String::new(),
            category: BASE_CATEGORY.into(),
            enabled: true,
            locked: true,
            runs: "Everyone. Every server and player has it.".into(),
            description: "The original game's bricks, maps, weapons, vehicles, sounds and interface, converted to run natively.".into(),
            // Player-facing text never says "package".
            provides: vec![format!("{} parts of the original game", base.len())],
            broken: base.iter().any(|e| e.has_errors()),
            problems,
            ..Default::default()
        });
    }
    // A companion (an import's host rules) is part of its Add-On's row,
    // never a row of its own: it turns on and off with it.
    for e in library.entries.iter().filter(|e| {
        !e.required && library.companion_of(e.id()).is_none() && !palette_only(library, e)
    }) {
        let mut row = row(library, e);
        if let Some(copy) = library
            .legacy
            .iter()
            .find(|l| l.included.as_deref() == Some(e.id()))
        {
            let already = format!(
                "It comes with the game, so the copy of it in your Add-Ons folder ({}) is not needed and is not converted.",
                copy.name
            );
            row.description = if row.description.is_empty() {
                already
            } else {
                format!("{} {already}", row.description)
            };
        }
        out.push(row);
    }
    // Base first, then categories in table order, then Other; the library's
    // order (load order, then name) inside each.
    let rank = |c: &str| {
        if c == BASE_CATEGORY {
            0
        } else {
            CATEGORIES
                .iter()
                .position(|(n, _)| *n == c)
                .map_or(usize::MAX, |i| i + 1)
        }
    };
    out.sort_by_key(|r| rank(&r.category));
    // Add-Ons dropped in the Add-Ons folder and not converted or installed
    // yet come last: in progress, or why they could not be. A ported
    // Add-On's ZIP is installed as it is, so it never says converting.
    // A copy of one the game ships is not converted: the shipped one's row
    // says so.
    for l in library.legacy.iter().filter(|l| {
        l.imported_as.is_none() && l.included.is_none() && state.installed_as(l, library).is_none()
    }) {
        let failed = state.failed(l);
        let native = classic::is_native(&l.path);
        out.push(AddOnRow {
            id: format!("{LEGACY}{}", l.name),
            name: l.name.clone(),
            category: match (native, failed.is_some()) {
                (true, true) => NATIVE_FAILED_CATEGORY,
                (true, false) => NATIVE_CATEGORY,
                (false, true) => FAILED_CATEGORY,
                (false, false) => LEGACY_CATEGORY,
            }
            .into(),
            description: match failed {
                Some(_) if native => "An Add-On ported for this game, in your Add-Ons folder, that could not be installed. Replace it with a working copy and it installs by itself, or press Retry.".into(),
                None if native => "An Add-On ported for this game, in your Add-Ons folder, being installed as it is. It starts off; players who join you download it from you.".into(),
                Some(_) => "This classic Add-On could not be converted. The error above names the cause. Some Add-Ons need missing source assets or a native port of their scripts; Retry cannot add that support. Retry after updating the game or supplying the required files.".into(),
                None => "A classic Blockland Add-On in your Add-Ons folder, being converted into an Add-On this game can load. It starts off; players who join you download it from you. Its scripts are never run: the game's own rewrites of them come with it, and its report lists anything still missing.".into(),
            },
            problems: failed.map(|e| vec![e.to_string()]).unwrap_or_default(),
            broken: failed.is_some(),
            importable: failed.is_some(),
            importing: failed.is_none(),
            ported: native,
            ..Default::default()
        });
    }
    out
}

/// Imported palette-only content is selected in Colorsets, independently of
/// Add-On switches. Keep mixed content and damaged imports visible here.
fn palette_only(library: &Library, entry: &LibraryEntry) -> bool {
    let Some(info) = &entry.info else {
        return false;
    };
    if entry.has_errors()
        || entry.package.role.is_some()
        || !info.provides.is_empty()
        || !info.capabilities.is_empty()
        || !info.companions.is_empty()
        || !info.dependencies.is_empty()
        || !info.optional_dependencies.is_empty()
        || info.client.is_some()
    {
        return false;
    }
    let Ok(dir) = bri_package::packages::package_dir(library.root(), &entry.package) else {
        return false;
    };
    // The chooser discovers direct folders in addons, not arbitrary library
    // locations. Never hide a palette it cannot discover there.
    let Ok(addons) = library.root().join("addons").canonicalize() else {
        return false;
    };
    if dir.parent() != Some(addons.as_path()) {
        return false;
    }
    if crate::colorsets::read(&dir.join("colorSet.txt")).is_err() {
        return false;
    }
    let Ok(file) = std::fs::File::open(dir.join("assets/content.json")) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(65_537).read_to_end(&mut bytes).is_err() || bytes.len() > 65_536 {
        return false;
    }
    let Ok(index) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    let Some(content) = index.get("content").and_then(|c| c.as_array()) else {
        return false;
    };
    index.get("schema_version").and_then(|v| v.as_u64()) == Some(1)
        && content.len() == 1
        && content[0].get("kind").and_then(|v| v.as_str()) == Some("asset")
        && content[0]
            .get("file")
            .and_then(|v| v.as_str())
            .is_some_and(|file| file.eq_ignore_ascii_case("colorSet.txt"))
}

/// Row ids of classic Add-Ons in the drop folder not converted yet.
pub const LEGACY: &str = "legacy:";
const LEGACY_CATEGORY: &str = "Converting";
const FAILED_CATEGORY: &str = "Could Not Convert";
const NATIVE_CATEGORY: &str = "Installing";
const NATIVE_FAILED_CATEGORY: &str = "Could Not Install";

/// The importer ships next to the game (`bri-import-addon`). It is a
/// separate program so conversion tooling stays out of the game itself.
pub fn importer() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    let path = exe.with_file_name(format!("bri-import-addon{}", std::env::consts::EXE_SUFFIX));
    anyhow::ensure!(
        path.is_file(),
        "The add-on importer is not installed next to the game ({}).",
        path.display()
    );
    Ok(path)
}

/// What the importer in this game reads and writes, recorded with each
/// Add-On it converts: one converted by a game with other pack schemas, or
/// an earlier importer revision, is converted again ([`classic::plan`]).
fn reads() -> String {
    format!(
        "weapons {}, vehicles {}, importer {IMPORTER_REVISION}",
        bri_weapons::SCHEMA,
        bri_vehicles::schema::SCHEMA_VERSION
    )
}

/// Counts the importer's changes to what it makes from the same Add-On
/// (not to the schemas): a conversion made before one is out of date. Bump
/// it with any such fix, or players keep the old conversion (a zombie
/// converted before it stopped using guns kept its gun).
const IMPORTER_REVISION: u32 = 4;

/// Progress of [`start_sync`]: a notice for the Add-Ons screen, the last
/// one with `finished`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncNote {
    pub notice: String,
    pub finished: bool,
}

/// Bring the conversions in line with the Add-Ons folder on a worker
/// thread ([`classic::plan`]): convert what was dropped or changed, remove
/// what was taken out. While a game runs (`in_game`), changes to Add-Ons
/// that are on wait ([`outside_a_game`]). The receiver yields its progress.
pub fn start_sync(
    root: &Path,
    importer: &Path,
    in_game: bool,
) -> Result<std::sync::mpsc::Receiver<SyncNote>> {
    let library = Library::scan(root)?;
    let mut steps = classic::plan(&library, &State::load(root), &reads());
    let mut waiting = vec![];
    if in_game {
        (steps, waiting) = outside_a_game(&library, steps);
    }
    let (send, receive) = std::sync::mpsc::channel();
    let (root, importer) = (root.to_path_buf(), importer.to_path_buf());
    std::thread::spawn(move || {
        let run = |input: &Path, out: &Path, reference: &Path| {
            run_importer(&importer, input, out, reference)
        };
        let mut notice = sync(&root, &run, steps, &send);
        if !waiting.is_empty() {
            let wait = match waiting.as_slice() {
                [one] => format!(
                    "{one} is on in this game, so the change to it in your Add-Ons folder waits until you leave the game and open Add-Ons again."
                ),
                many => format!(
                    "{} are on in this game, so the changes to them in your Add-Ons folder wait until you leave the game and open Add-Ons again.",
                    many.join(", ")
                ),
            };
            notice = if notice.is_empty() {
                wait
            } else {
                format!("{notice} {wait}")
            };
        }
        let _ = send.send(SyncNote {
            notice,
            finished: true,
        });
    });
    Ok(receive)
}

/// The steps that leave the Add-Ons that are on as they are, and the
/// dropped names of those that would not: a new copy of one that is on, or
/// one taken out of the folder while on. A running game's host serves the
/// Add-Ons it started with and refuses joining players once their files
/// change, so those wait until no game is running.
pub fn outside_a_game(library: &Library, steps: Vec<Step>) -> (Vec<Step>, Vec<String>) {
    let on = |id: &str| library.get(id).is_some_and(|e| e.enabled);
    let mut now = vec![];
    let mut waiting = vec![];
    for step in steps {
        match &step {
            Step::Import {
                name,
                replaces: Some(old),
                ..
            } if on(old) => waiting.push(name.clone()),
            Step::Remove { name, id, .. } if !id.is_empty() && on(id) => waiting.push(name.clone()),
            _ => now.push(step),
        }
    }
    (now, waiting)
}

fn run_importer(importer: &Path, input: &Path, out: &Path, reference: &Path) -> Result<()> {
    // A zip already in this game's own format (a ported Add-On, from
    // `tools/port_addon.py` or another player) is unpacked, not converted.
    if input.is_dir() && input.join(bri_package::addon::FILE).is_file() {
        return bri_package::addon::stage(input, out);
    }
    if classic::is_native(input) {
        return classic::unpack_native_zip(input, out);
    }
    let output = legacy_import_command(importer, input, out, reference)
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| format!("Running {}", importer.display()))?;
    if !output.status.success() {
        anyhow::bail!(
            "{}",
            conversion_error(&String::from_utf8_lossy(&output.stderr))
        );
    }
    Ok(())
}

fn legacy_import_command(
    importer: &Path,
    input: &Path,
    out: &Path,
    content: &Path,
) -> std::process::Command {
    let mut command = std::process::Command::new(importer);
    command
        .arg(input)
        .arg(out)
        .arg("--json")
        // This is writable installed content, not a protected v20 source
        // installation. The importer already reads required legacy Add-Ons
        // beside the input ZIP, including transitive dependencies.
        .arg("--installed")
        .arg(content);
    command
}

fn conversion_error(stderr: &str) -> String {
    // Keep anyhow's context and cause chain instead of only the last line.
    let error = stderr.lines().position(|line| line.starts_with("Error:"));
    let lines: Vec<_> = stderr
        .lines()
        .skip(error.unwrap_or(0))
        .filter(|line| !line.trim().is_empty())
        .take(12)
        .collect();
    if lines.is_empty() {
        "Conversion failed without details. See the game log.".into()
    } else {
        lines.join("\n")
    }
}

/// Convert `name` again: forget that it failed.
pub fn retry(root: &Path, id: &str) -> Result<()> {
    let name = id
        .strip_prefix(LEGACY)
        .context("That add-on is already converted.")?;
    let mut state = State::load(root);
    state.forget(name);
    state.save(root)
}

/// Runs the importer: the dropped Add-On, the package folder to make, and
/// the folder whose `Add-Ons/` it may build on.
type Run<'a> = dyn Fn(&Path, &Path, &Path) -> Result<()> + 'a;

fn sync(
    root: &Path,
    run: &Run,
    steps: Vec<Step>,
    send: &std::sync::mpsc::Sender<SyncNote>,
) -> String {
    let (mut converted, mut failed, mut removed, mut included) = (vec![], vec![], vec![], vec![]);
    // Dropped zips that were already in the game's own format.
    let mut installed = vec![];
    // Converted again only because an older game made them: they keep
    // their place, on or off.
    let mut updated = vec![];
    let mut state = State::load(root);
    for step in steps {
        match step {
            Step::Adopt { name, id, stamp } => {
                let dir = Library::scan(root)
                    .ok()
                    .and_then(|l| Some(l.get(&id)?.package.dir.clone()));
                state.set(Record {
                    name,
                    stamp,
                    id: Some(id),
                    dir,
                    error: None,
                    included: None,
                    importer: None,
                });
            }
            Step::Included { name, id, stamp } => {
                let title = Library::scan(root)
                    .ok()
                    .and_then(|l| Some(l.get(&id)?.name().to_string()))
                    .unwrap_or_else(|| id.clone());
                included.push((name.clone(), title));
                state.set(Record {
                    name,
                    stamp,
                    id: None,
                    dir: None,
                    error: None,
                    included: Some(id),
                    importer: None,
                });
            }
            Step::Remove { name, id, .. } => {
                if !id.is_empty()
                    && let Err(error) = Library::scan(root).and_then(|mut l| l.uninstall(&id))
                {
                    bri_console::warn(format!("Removing {name}'s conversion: {error:#}"));
                    continue;
                }
                // A copy of one the game ships had nothing to remove.
                let converted = state.get(&name).is_none_or(|r| r.included.is_none());
                state.forget(&name);
                if converted {
                    removed.push(name);
                }
            }
            Step::Import {
                name,
                path,
                stamp,
                replaces,
            } => {
                let native = classic::is_native(&path);
                let _ = send.send(SyncNote {
                    notice: format!(
                        "{} {name}...",
                        if native { "Installing" } else { "Converting" }
                    ),
                    finished: false,
                });
                let for_this_version = replaces.is_some()
                    && state.get(&name).is_some_and(|r| {
                        r.stamp == stamp && r.importer.as_deref() != Some(&reads())
                    });
                let mut record = Record {
                    name: name.clone(),
                    stamp,
                    id: None,
                    dir: None,
                    error: None,
                    included: None,
                    importer: Some(reads()),
                };
                match convert(root, run, &name, &path, replaces.as_deref()) {
                    Ok((id, dir)) => {
                        record.id = Some(id);
                        record.dir = Some(dir);
                        if for_this_version {
                            updated.push(name);
                        } else if native {
                            installed.push(name);
                        } else {
                            converted.push(name);
                        }
                    }
                    Err(error) => {
                        record.error = Some(format!("{error:#}"));
                        // The earlier conversion is kept, and still goes
                        // when its zip is taken out.
                        if let Some(old) = &replaces {
                            record.dir = Library::scan(root)
                                .ok()
                                .and_then(|l| Some(l.get(old)?.package.dir.clone()));
                            record.id = record.dir.as_ref().map(|_| old.clone());
                        }
                        failed.push(name);
                    }
                }
                state.set(record);
            }
        }
        // Saved after every step, so a game closed midway redoes nothing.
        if let Err(error) = state.save(root) {
            bri_console::warn(format!(
                "Saving the Add-Ons folder's conversions: {error:#}"
            ));
        }
    }
    let list = |names: &[String]| names.join(", ");
    let mut notice = vec![];
    match converted.len() {
        0 => {}
        1 => notice.push(format!("Converted {}. It starts off.", converted[0])),
        n => notice.push(format!(
            "Converted {n} classic Add-Ons: {}. They start off.",
            list(&converted)
        )),
    }
    match installed.len() {
        0 => {}
        1 => notice.push(format!("Installed {}. It starts off.", installed[0])),
        n => notice.push(format!(
            "Installed {n} Add-Ons: {}. They start off.",
            list(&installed)
        )),
    }
    match updated.len() {
        0 => {}
        1 => notice.push(format!("Updated {} for this version.", updated[0])),
        n => notice.push(format!(
            "Updated {n} Add-Ons for this version: {}.",
            list(&updated)
        )),
    }
    if !failed.is_empty() {
        notice.push(format!("Could not convert {}.", list(&failed)));
    }
    if !removed.is_empty() {
        notice.push(format!(
            "Removed {}, no longer in the Add-Ons folder.",
            list(&removed)
        ));
    }
    match included.as_slice() {
        [] => {}
        [(name, title)] => notice.push(format!(
            "{name} is already included: {title} comes with the game, so the copy in your Add-Ons folder is not needed."
        )),
        many => notice.push(format!(
            "Already included with the game, so the copies in your Add-Ons folder are not needed: {}.",
            many.iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
    notice.join(" ")
}

/// Convert the dropped Add-On `name` at `input` with the importer into a
/// staging folder, then move it in ([`Library::install_staged`]) in place
/// of `replaces`, its earlier conversion: what was on stays on, Add-Ons
/// needing it included, and a conversion that fails leaves the earlier one
/// as it was. The other Add-Ons in the folder are its reference, so one it
/// requires (`ForceRequiredAddOn`) is found. Its id and folder.
fn convert(
    root: &Path,
    run: &Run,
    name: &str,
    input: &Path,
    replaces: Option<&str>,
) -> Result<(String, String)> {
    let mut library = Library::scan(root)?;
    let staged = library.staging_dir(name)?;
    if let Err(error) = run(input, &root.join(&staged), root) {
        // Leave no half-written package behind.
        for dir in [staged.clone(), format!("{staged}-rules")] {
            let _ = std::fs::remove_dir_all(root.join(dir));
        }
        return Err(error);
    }
    library.install_staged(name, &staged, replaces)
}

fn row(library: &Library, e: &LibraryEntry) -> AddOnRow {
    let info = e.info.clone().unwrap_or_default();
    let kinds = info.kinds();
    let category = CATEGORIES
        .iter()
        .find(|(_, members)| kinds.iter().any(|(k, _)| members.contains(&k.as_str())))
        .map_or("Other", |(name, _)| name);
    let name_of = |id: &str| {
        library
            .get(id)
            .map_or(id.to_string(), |d| d.name().to_string())
    };
    let toggle = library.plan(e.id(), !e.enabled);
    AddOnRow {
        id: e.id().into(),
        name: e.name().into(),
        version: e.package.version.clone(),
        category: category.into(),
        enabled: e.enabled,
        locked: false,
        lock_note: String::new(),
        category_blocked: !toggle.allowed(),
        runs: match e.package.side {
            Side::Server => "Only on the server you host. Players never download it.",
            Side::Shared => "Everyone in the game. Players download it when they join.",
            Side::Client => "Just you. Other players don't need it.",
        }
        .into(),
        description: info.description.clone(),
        authors: info.authors.join(", "),
        license: info.license.clone(),
        source: match info.source() {
            Some("original") | None => String::new(),
            Some(s) => format!("From {}", s.split(", sha256").next().unwrap_or(s)),
        },
        provides: kinds
            .iter()
            .map(|(k, n)| {
                if *n == 1 {
                    format!("1 {k}")
                } else {
                    format!("{n} {k}s")
                }
            })
            .collect(),
        needs: info
            .dependencies
            .iter()
            .map(|(id, requirement)| format!("{} {requirement}", name_of(id)))
            .collect(),
        needed_by: if e.enabled {
            toggle
                .also
                .iter()
                .filter(|i| library.companion_of(i) != Some(e.id()))
                .map(|i| name_of(i))
                .collect()
        } else {
            vec![]
        },
        allowed: info
            .capabilities
            .iter()
            .map(|c| bri_package::capability::describe(c).map_or(c.clone(), str::to_string))
            .collect(),
        // Its companions' problems are its own.
        problems: std::iter::once(e)
            .chain(info.companions.iter().filter_map(|c| library.get(c)))
            .flat_map(|e| &e.problems)
            .map(|d| match &d.hint {
                Some(h) if d.severity == Severity::Error => format!("{} ({h})", d.message),
                _ => d.message.clone(),
            })
            .collect(),
        broken: std::iter::once(e)
            .chain(info.companions.iter().filter_map(|c| library.get(c)))
            .any(LibraryEntry::has_errors),
        importable: false,
        importing: false,
        ported: false,
        plays_only: String::new(),
        changed_in_game: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn palette_only_imports_belong_to_colorsets_but_mixed_content_stays_visible() {
        let root = std::env::temp_dir().join(format!("bri-palette-rows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("packages.json"),
            json!({"schema_version": 1, "packages": []}).to_string(),
        )
        .unwrap();
        for (id, extra_asset, client_code, palette) in [
            ("unfamiliar_palette", false, false, "255 0 0 255"),
            ("mixed_assets", true, false, "0 255 0 255"),
            ("with_client", false, true, "0 0 255 255"),
            ("broken_palette", false, false, "not a palette"),
            ("external_palette", false, false, "255 255 0 255"),
        ] {
            let dir = root
                .join(if id == "external_palette" {
                    "mods"
                } else {
                    "addons"
                })
                .join(id);
            std::fs::create_dir_all(dir.join("assets")).unwrap();
            let mut info = json!({"schema_version": 1, "id": id, "version": "1.0.0",
                "api": 1, "name": id, "provides": [], "capabilities": []});
            if client_code {
                info["client"] = json!({"module": "ui.wasm"});
            }
            std::fs::write(dir.join("package.json"), info.to_string()).unwrap();
            std::fs::write(dir.join("colorSet.txt"), palette).unwrap();
            let mut content = vec![json!({"file": "colorSet.txt", "kind": "asset"})];
            if extra_asset {
                content.push(json!({"file": "model.dts", "kind": "asset"}));
            }
            std::fs::write(
                dir.join("assets/content.json"),
                json!({"schema_version": 1, "content": content}).to_string(),
            )
            .unwrap();
        }
        // Nonstandard library locations can be listed but are not discovered
        // by the Colorsets chooser, so their Add-On row must remain visible.
        std::fs::write(
            root.join("packages.json"),
            json!({"schema_version": 1, "packages": [{"id": "external_palette",
                "version": "1.0.0", "side": "shared", "dir": "mods/external_palette"}]})
            .to_string(),
        )
        .unwrap();
        let rows = view(&root).rows;
        assert!(!rows.iter().any(|r| r.id == "unfamiliar_palette"));
        for id in [
            "mixed_assets",
            "with_client",
            "broken_palette",
            "external_palette",
        ] {
            assert!(rows.iter().any(|r| r.id == id), "missing {id}");
        }
        let choices = crate::colorsets::discover(&root, &root.join("player"));
        assert!(choices.iter().any(|c| c.id == "addon:unfamiliar_palette"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// An import's host rules (its companion) are part of its row: no row
    /// or switch of their own, their problems shown on it, on and off with
    /// it, and refused when asked for alone.
    #[test]
    fn host_rules_are_part_of_their_add_ons_row() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("packages.json"),
            json!({ "schema_version": 1, "packages": [] }).to_string(),
        )
        .unwrap();
        for (id, extra) in [
            ("tool_hook", json!({ "companions": ["tool_hook-rules"] })),
            (
                "tool_hook-rules",
                json!({ "dependencies": { "tool_hook": "=1.0.0" } }),
            ),
        ] {
            let dir = root.join("addons").join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let kind = if id.ends_with("-rules") {
                "behaviour"
            } else {
                "weapons"
            };
            let mut manifest = json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                "name": format!("The {id}"), "license": "CC0-1.0", "authors": ["Lab"],
                "capabilities": [], "dependencies": {},
                "provides": [{ "kind": kind, "id": format!("{id}:{kind}/a"), "file": "a.json" }] });
            for (k, v) in extra.as_object().unwrap() {
                manifest[k] = v.clone();
            }
            std::fs::write(dir.join("package.json"), manifest.to_string()).unwrap();
        }
        let ids = |v: &AddOnsView| -> Vec<(String, bool)> {
            v.rows
                .iter()
                .filter(|r| r.id != BASE_ROW)
                .map(|r| (r.id.clone(), r.enabled))
                .collect()
        };
        let hook = |v: &AddOnsView| v.rows.iter().find(|r| r.id == "tool_hook").unwrap().clone();
        let v = view(&root);
        assert_eq!(ids(&v), [("tool_hook".to_string(), false)]);
        let v = set_enabled(&root, "tool_hook", true).unwrap();
        assert_eq!(ids(&v), [("tool_hook".to_string(), true)]);
        // The notice speaks of the Add-On alone; the rules are part of it.
        let library = Library::scan(&root).unwrap();
        assert!(library.get("tool_hook-rules").unwrap().enabled);
        assert!(hook(&v).needed_by.is_empty(), "{:?}", hook(&v).needed_by);
        let refused = set_enabled(&root, "tool_hook-rules", false).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("is part of The tool_hook and turns on and off with it"),
            "{refused}"
        );
        let v = set_enabled(&root, "tool_hook", false).unwrap();
        assert_eq!(ids(&v), [("tool_hook".to_string(), false)]);
        assert!(
            !Library::scan(&root)
                .unwrap()
                .get("tool_hook-rules")
                .unwrap()
                .enabled
        );
        // A problem with the rules shows on its Add-On's row.
        std::fs::write(
            root.join("addons/tool_hook-rules/package.json"),
            json!({ "schema_version": 1, "id": "tool_hook-rules", "version": "1.0.0", "api": 1,
                "dependencies": { "tool_hook": "=1.0.0", "not_installed": "*" }, "capabilities": [],
                "provides": [{ "kind": "behaviour", "id": "tool_hook-rules:behaviour/a", "file": "a.json" }] })
            .to_string(),
        )
        .unwrap();
        let v = view(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(ids(&v), [("tool_hook".to_string(), false)]);
        assert!(
            hook(&v)
                .problems
                .iter()
                .any(|p| p.contains("not_installed")),
            "{:?}",
            hook(&v)
        );
    }

    #[test]
    fn rows_group_explain_and_toggle() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui-pack-004")).unwrap();
        std::fs::write(
            root.join("packages.json"),
            json!({ "schema_version": 1, "packages": [
                { "id": "v20-ui", "version": "3.0.0", "side": "client", "dir": "ui-pack-004", "role": "ui_pack" }
            ]})
            .to_string(),
        )
        .unwrap();
        for (dir, id, deps, kind, caps) in [
            ("mods/world", "lab-world", json!({}), "world", json!([])),
            (
                "mods/creeper",
                "creeper",
                json!({ "lab-world": "^1.0" }),
                "entity",
                json!(["entity", "damage"]),
            ),
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(
                root.join(dir).join("package.json"),
                json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                    "name": format!("The {id}"), "license": "CC0-1.0", "authors": ["Lab"],
                    "dependencies": deps, "capabilities": caps,
                    "provides": [{ "kind": kind, "id": format!("{id}:{kind}/a"), "file": "a.json" }] })
                .to_string(),
            )
            .unwrap();
        }
        let v = view(&root);
        let names: Vec<_> = v
            .rows
            .iter()
            .map(|r| (r.category.as_str(), r.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Base Game", "Blockland v20"),
                ("Game Modes & Worlds", "The lab-world"),
                ("Gameplay", "The creeper"),
            ]
        );
        let creeper = &v.rows[2];
        assert_eq!(
            creeper.allowed,
            [
                "spawn and move its own creatures and objects",
                "hurt and heal players and break bricks"
            ]
        );
        assert_eq!(creeper.needs, ["The lab-world ^1.0"]);
        assert!(creeper.runs.starts_with("Only on the server"));

        let v = set_enabled(&root, "creeper", true).unwrap();
        assert_eq!(
            v.notice,
            "The creeper is on. Also turned on: The lab-world. Changes apply the next time you start a game."
        );
        assert_eq!(v.rows[1].needed_by, ["The creeper"]);
        assert!(set_enabled(&root, BASE_ROW, false).is_err());
        let v = defaults(&root).unwrap();
        assert!(v.rows.iter().all(|r| r.locked || !r.enabled), "{v:?}");
        assert!(v.notice.starts_with("Turned off 2 add-ons"), "{}", v.notice);
        // A refused join names add-ons as the player's list does.
        let m = mismatch(
            &root,
            "Joining: Your content does not match the server: server has lab-world 1.0.0 (aaaa), you do not",
        )
        .unwrap();
        assert_eq!(m.rows[0].name, "The lab-world");
        assert_eq!(
            (m.rows[0].server.as_str(), m.rows[0].yours.as_str()),
            ("1.0.0", "")
        );
        assert!(m.explanation.is_empty() && !m.base_game);
        // The same version with different files is said in words.
        let hash = |c: char| c.to_string().repeat(64);
        let m = mismatch(
            &root,
            &format!(
                "Your content does not match the server: server has v20-map-bundle 16.0.0 ({}), you have v20-map-bundle 16.0.0 ({})",
                hash('a'),
                hash('b')
            ),
        )
        .unwrap();
        assert!(m.base_game);
        assert!(
            m.explanation.starts_with(
                "v20-map-bundle has the same version on both computers but different files."
            ),
            "{}",
            m.explanation
        );
        assert!(mismatch(&root, "Timed out").is_none());
        // A classic Add-On dropped in Add-Ons shows as converting, last.
        std::fs::create_dir_all(root.join("Add-Ons")).unwrap();
        std::fs::write(root.join("Add-Ons/Weapon_Shotgun.zip"), b"PK").unwrap();
        let v = view(&root);
        let last = v.rows.last().unwrap();
        assert_eq!(
            (last.id.as_str(), last.category.as_str(), last.importing),
            ("legacy:Weapon_Shotgun", "Converting", true)
        );
        // A ported Add-On's ZIP says it is being installed, not converted.
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(
                std::fs::File::create(root.join("Add-Ons/Ported.zip")).unwrap(),
            );
            w.start_file(
                "ported/package.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(br#"{"schema_version":1,"id":"ported","version":"1.0.0","api":1}"#)
                .unwrap();
            w.finish().unwrap();
        }
        let v = view(&root);
        let ported = v.rows.iter().find(|r| r.id == "legacy:Ported").unwrap();
        assert_eq!(
            (ported.category.as_str(), ported.importing, ported.ported),
            ("Installing", true, true)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Default keeps the core Add-Ons: the stock the original game keeps
    /// on is never swept off, one found off comes back, and a community
    /// Add-On is swept like any other.
    #[test]
    fn defaults_keep_the_core_add_ons_on() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-core-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui-pack")).unwrap();
        std::fs::write(
            root.join("packages.json"),
            json!({ "schema_version": 1, "packages": [
                { "id": "v20-ui", "version": "3.0.0", "side": "client", "dir": "ui-pack", "role": "ui_pack" }
            ]})
            .to_string(),
        )
        .unwrap();
        // Core stock on and off, and a community Add-On on.
        for (dir, id, kind) in [
            ("mods/map_bedroom", "map_bedroom", "map"),
            ("mods/weapon_gun", "weapon_gun", "weapon"),
            ("mods/vehicle_horse", "vehicle_horse", "vehicle"),
            ("mods/speedkart-karts", "speedkart-karts", "vehicle"),
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(
                root.join(dir).join("package.json"),
                json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                    "name": format!("The {id}"), "license": "CC0-1.0", "authors": ["Lab"],
                    "dependencies": {}, "capabilities": [],
                    "provides": [{ "kind": kind, "id": format!("{id}:{kind}/a"), "file": "a.json" }] })
                .to_string(),
            )
            .unwrap();
        }
        for id in ["map_bedroom", "weapon_gun", "speedkart-karts"] {
            set_enabled(&root, id, true).unwrap();
        }
        let v = defaults(&root).unwrap();
        let enabled = |id: &str| v.rows.iter().find(|r| r.id == id).map(|r| r.enabled);
        // The core stock stays on; the core stock turned off comes back;
        // the community Add-On goes.
        assert_eq!(enabled("map_bedroom"), Some(true));
        assert_eq!(enabled("weapon_gun"), Some(true));
        assert_eq!(enabled("vehicle_horse"), Some(true));
        assert_eq!(enabled("speedkart-karts"), Some(false));
        assert_eq!(
            v.notice,
            "Turned off 1 add-on and turned on 1 add-on. Changes apply the next time you start a game."
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Grounds, skies and waters provide only images, so they group under
    /// their own "Environment" heading instead of "Other". A pack that
    /// also provides weapons (gamemode_slayer's images) matches an earlier
    /// heading first and stays out of Environment.
    #[test]
    fn environment_packs_group_under_environment() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui-pack")).unwrap();
        std::fs::write(
            root.join("packages.json"),
            json!({ "schema_version": 1, "packages": [
                { "id": "v20-ui", "version": "3.0.0", "side": "client", "dir": "ui-pack", "role": "ui_pack" }
            ]})
            .to_string(),
        )
        .unwrap();
        for (dir, id, kinds) in [
            (
                "mods/ground_bedroom",
                "ground_bedroom",
                &["image"] as &[&str],
            ),
            ("mods/sky_blank", "sky_blank", &["image"]),
            ("mods/water_default", "water_default", &["image"]),
            (
                "mods/gamemode_slayer",
                "gamemode_slayer",
                &["weapons", "image"],
            ),
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(
                root.join(dir).join("package.json"),
                json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                    "name": format!("The {id}"), "license": "CC0-1.0", "authors": ["Lab"],
                    "dependencies": {}, "capabilities": [],
                    "provides": kinds.iter().map(|k| json!({ "kind": k, "id": format!("{id}:{k}/a"), "file": "a.json" })).collect::<Vec<_>>() })
                .to_string(),
            )
            .unwrap();
        }
        let v = view(&root);
        let category = |id: &str| {
            v.rows
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.category.as_str())
        };
        assert_eq!(category("ground_bedroom"), Some("Environment"));
        assert_eq!(category("sky_blank"), Some("Environment"));
        assert_eq!(category("water_default"), Some("Environment"));
        assert_eq!(category("gamemode_slayer"), Some("Weapons & Items"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A stand-in importer: a weapons package named for the dropped file,
    /// or a refusal for one whose bytes say `bad`.
    fn fake_import(input: &Path, out: &Path, reference: &Path) -> Result<()> {
        assert!(
            reference.join("Add-Ons").is_dir(),
            "the drop folder is the reference"
        );
        anyhow::ensure!(std::fs::read(input)? != b"bad", "not a zip file");
        let name = input.file_stem().unwrap().to_string_lossy().to_string();
        let id = name.to_ascii_lowercase();
        std::fs::create_dir_all(out)?;
        std::fs::write(
            out.join("package.json"),
            json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                "provides": [{ "kind": "weapons", "id": format!("{id}:weapons/w"), "file": "w.json" }],
                "provenance": { "source": format!("Blockland Add-On {name} (zip), sha256 00") } })
            .to_string(),
        )?;
        Ok(())
    }

    #[test]
    fn automatic_import_does_not_protect_its_own_content_output_as_a_source_install() {
        let command = legacy_import_command(
            Path::new("bri-import-addon"),
            Path::new("content/Add-Ons/Example.zip"),
            Path::new("content/addons/staged"),
            Path::new("content"),
        );
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(
            args,
            [
                "content/Add-Ons/Example.zip",
                "content/addons/staged",
                "--json",
                "--installed",
                "content"
            ]
        );
    }

    #[test]
    fn a_failed_conversion_keeps_the_missing_asset_and_its_context() {
        let error = conversion_error(
            "warning: unrelated file\nError: packaging Add-Ons/Map_Test/test.mis\n\nCaused by:\n    Missing sky material list Add-Ons/data/skies/Blue/resource.dml\n",
        );
        assert!(error.contains("packaging Add-Ons/Map_Test/test.mis"));
        assert!(error.contains("Missing sky material list Add-Ons/data/skies/Blue/resource.dml"));
        assert!(!error.contains("unrelated"));
        assert!(conversion_error("").contains("without details"));
    }

    #[test]
    fn updating_the_import_recipe_retries_an_unchanged_previously_failed_zip() {
        let root =
            std::env::temp_dir().join(format!("bri-add-ons-retry-recipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(classic::folder(&root)).unwrap();
        std::fs::write(classic::folder(&root).join("Example.zip"), b"bad").unwrap();
        sync_now(&root);
        let mut state = State::load(&root);
        let mut failed = state.get("Example").unwrap().clone();
        assert!(failed.error.is_some());
        failed.importer = Some("previous import recipe".into());
        state.set(failed);
        state.save(&root).unwrap();
        let steps = classic::plan(
            &Library::scan(&root).unwrap(),
            &State::load(&root),
            &reads(),
        );
        assert!(matches!(steps.as_slice(), [Step::Import { name, .. }] if name == "Example"));
        std::fs::remove_dir_all(root).unwrap();
    }

    fn sync_now(root: &Path) -> Vec<SyncNote> {
        let steps = classic::plan(&Library::scan(root).unwrap(), &State::load(root), &reads());
        let (send, receive) = std::sync::mpsc::channel();
        let notice = sync(root, &fake_import, steps, &send);
        drop(send);
        let mut notes: Vec<SyncNote> = receive.iter().collect();
        notes.push(SyncNote {
            notice,
            finished: true,
        });
        notes
    }

    /// An Add-On converted by an older game, its zip unchanged, is
    /// converted again for this one, stays on, and loads.
    #[test]
    fn an_older_games_conversion_is_made_again_and_loads() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-older-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let drop = classic::folder(&root);
        std::fs::create_dir_all(&drop).unwrap();
        std::fs::write(drop.join("Weapon_Gun.zip"), b"PK one").unwrap();
        sync_now(&root);
        set_enabled(&root, "weapon_gun", true).unwrap();
        let mut state = State::load(&root);
        let mut record = state.get("Weapon_Gun").unwrap().clone();
        assert_eq!(record.importer, Some(reads()));
        record.importer = Some("weapons 4, vehicles 7".into());
        state.set(record);
        state.save(&root).unwrap();
        assert_eq!(
            sync_now(&root).last().unwrap().notice,
            "Updated Weapon_Gun for this version."
        );
        assert_eq!(
            State::load(&root).get("Weapon_Gun").unwrap().importer,
            Some(reads())
        );
        let library = Library::scan(&root).unwrap();
        let gun = library.get("weapon_gun").unwrap();
        assert!(gun.enabled);
        assert_eq!(sync_now(&root).last().unwrap().notice, "");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A ported Add-On zip (the game's own format, with host rules beside
    /// it) dropped in the folder is installed without the importer, starts
    /// off, is left alone by the next sync, and goes when the zip does.
    #[test]
    fn a_dropped_native_zip_installs_with_its_rules_and_goes_with_its_zip() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("bri-add-ons-native-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let drop = classic::folder(&root);
        std::fs::create_dir_all(&drop).unwrap();
        let manifest = |id: &str| {
            json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                "provides": [], "provenance": { "source": "original" } })
            .to_string()
        };
        let mut w = zip::ZipWriter::new(std::fs::File::create(drop.join("Ported.zip")).unwrap());
        for (name, body) in [
            ("ported/package.json", manifest("ported")),
            ("ported-rules/package.json", manifest("ported-rules")),
        ] {
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        let run =
            |i: &Path, o: &Path, r: &Path| run_importer(Path::new("no-such-importer"), i, o, r);
        let go = |root: &Path| {
            let steps = classic::plan(&Library::scan(root).unwrap(), &State::load(root), &reads());
            let (send, _receive) = std::sync::mpsc::channel();
            sync(root, &run, steps, &send)
        };
        assert_eq!(go(&root), "Installed Ported. It starts off.");
        assert!(
            !view(&root).rows.iter().any(|r| r.id.starts_with(LEGACY)),
            "an installed zip leaves no row behind"
        );
        let library = Library::scan(&root).unwrap();
        assert!(library.get("ported").is_some_and(|e| !e.enabled));
        assert!(library.get("ported-rules").is_some());
        assert_eq!(go(&root), "", "a settled zip is not installed again");
        std::fs::remove_file(drop.join("Ported.zip")).unwrap();
        assert!(go(&root).starts_with("Removed Ported"));
        assert!(Library::scan(&root).unwrap().get("ported").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_add_ons_folder_converts_reconverts_and_removes_by_itself() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let drop = classic::folder(&root);
        std::fs::create_dir_all(&drop).unwrap();
        std::fs::write(drop.join("Weapon_Gun.zip"), b"PK one").unwrap();
        std::fs::write(drop.join("Weapon_Bad.zip"), b"bad").unwrap();
        let notes = sync_now(&root);
        assert_eq!(
            notes.last().unwrap().notice,
            "Converted Weapon_Gun. It starts off. Could not convert Weapon_Bad."
        );
        assert!(notes.iter().any(|n| n.notice == "Converting Weapon_Gun..."));
        let v = view(&root);
        let gun = v.rows.iter().find(|r| r.id == "weapon_gun").unwrap();
        assert!(!gun.enabled);
        let bad = v.rows.iter().find(|r| r.id == "legacy:Weapon_Bad").unwrap();
        assert_eq!(
            (bad.category.as_str(), bad.importable, bad.importing),
            ("Could Not Convert", true, false)
        );
        assert_eq!(bad.problems, ["not a zip file"]);
        // Nothing changed: nothing to do, and the failure is not retried.
        assert_eq!(sync_now(&root).last().unwrap().notice, "");
        // Retry, after fixing it.
        std::fs::write(drop.join("Weapon_Bad.zip"), b"PK fixed").unwrap();
        retry(&root, "legacy:Weapon_Bad").unwrap();
        assert_eq!(
            sync_now(&root).last().unwrap().notice,
            "Converted Weapon_Bad. It starts off."
        );
        // A changed zip converts again and stays on if it was on.
        set_enabled(&root, "weapon_gun", true).unwrap();
        std::fs::write(drop.join("Weapon_Gun.zip"), b"PK two, longer").unwrap();
        assert_eq!(
            sync_now(&root).last().unwrap().notice,
            "Converted Weapon_Gun. It starts off."
        );
        let library = Library::scan(&root).unwrap();
        let gun = library.get("weapon_gun").unwrap();
        assert!(gun.enabled);
        assert_eq!(gun.package.dir, "addons/weapon_gun");
        // Taken out of the folder, its conversion goes.
        std::fs::remove_file(drop.join("Weapon_Gun.zip")).unwrap();
        assert_eq!(
            sync_now(&root).last().unwrap().notice,
            "Removed Weapon_Gun, no longer in the Add-Ons folder."
        );
        let library = Library::scan(&root).unwrap();
        assert!(library.get("weapon_gun").is_none());
        assert!(!root.join("addons/weapon_gun").exists());
        assert!(library.get("weapon_bad").is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod reconvert_tests {
    use super::*;
    use serde_json::json;

    /// A stand-in importer for two bots: Bot_Zombie needs Bot_Hole, whose
    /// port brings host rules beside it. Each copy keeps the dropped bytes,
    /// and one whose bytes say `bad` is refused.
    fn fake_bots(input: &Path, out: &Path, _reference: &Path) -> Result<()> {
        let bytes = std::fs::read(input)?;
        anyhow::ensure!(bytes != b"bad", "not a zip file");
        let name = input.file_stem().unwrap().to_string_lossy().to_string();
        let id = name.to_ascii_lowercase();
        std::fs::create_dir_all(out)?;
        std::fs::write(out.join("copy.txt"), &bytes)?;
        let mut info = json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
            "provides": [{ "kind": "bots", "id": format!("{id}:bots/b"), "file": "b.json" }],
            "provenance": { "source": format!("Blockland Add-On {name} (zip), sha256 00") } });
        if id == "bot_zombie" {
            info["dependencies"] = json!({ "bot_hole": "^1.0" });
        }
        if id == "bot_hole" && !bytes.ends_with(b"no rules") {
            info["companions"] = json!(["bot_hole-rules"]);
            let mut rules = out.as_os_str().to_owned();
            rules.push("-rules");
            let rules = std::path::PathBuf::from(rules);
            std::fs::create_dir_all(&rules)?;
            std::fs::write(
                rules.join("package.json"),
                json!({ "schema_version": 1, "id": "bot_hole-rules", "version": "1.0.0", "api": 1,
                    "dependencies": { "bot_hole": "^1.0" },
                    "provides": [{ "kind": "behaviour", "id": "bot_hole-rules:behaviour/b", "file": "b.json" }] })
                .to_string(),
            )?;
        }
        std::fs::write(out.join("package.json"), info.to_string())?;
        Ok(())
    }

    fn sync_bots(root: &Path) -> String {
        let steps = classic::plan(&Library::scan(root).unwrap(), &State::load(root), &reads());
        let (send, _receive) = std::sync::mpsc::channel();
        sync(root, &fake_bots, steps, &send)
    }

    fn on(root: &Path, id: &str) -> bool {
        Library::scan(root)
            .unwrap()
            .get(id)
            .is_some_and(|e| e.enabled)
    }

    #[test]
    fn a_new_copy_of_an_add_on_others_need_keeps_them_on_and_a_failed_one_keeps_it() {
        reconvert(true);
    }

    #[test]
    fn a_new_copy_of_an_add_on_without_host_rules_keeps_what_needs_it_on() {
        reconvert(false);
    }

    fn reconvert(rules: bool) {
        let tag: &[u8] = if rules { b"" } else { b" no rules" };
        let copy = |text: &str| [text.as_bytes(), tag].concat();
        let root = std::env::temp_dir().join(format!(
            "bri-add-ons-reconvert-{rules}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let drop = classic::folder(&root);
        std::fs::create_dir_all(&drop).unwrap();
        std::fs::write(drop.join("Bot_Hole.zip"), copy("PK one")).unwrap();
        std::fs::write(drop.join("Bot_Zombie.zip"), b"PK zombie").unwrap();
        sync_bots(&root);
        set_enabled(&root, "bot_zombie", true).unwrap();
        let ids: &[&str] = if rules {
            &["bot_hole", "bot_hole-rules", "bot_zombie"]
        } else {
            &["bot_hole", "bot_zombie"]
        };
        for id in ids {
            assert!(on(&root, id), "{id} is on");
        }
        // A new copy of the Add-On the Zombie needs: both stay on.
        std::fs::write(drop.join("Bot_Hole.zip"), copy("PK two, longer")).unwrap();
        sync_bots(&root);
        assert_eq!(
            std::fs::read(root.join("addons/bot_hole/copy.txt")).unwrap(),
            copy("PK two, longer")
        );
        for id in ids {
            assert!(on(&root, id), "{id} is still on");
        }
        // A copy that does not convert leaves the working one as it was.
        std::fs::write(drop.join("Bot_Hole.zip"), b"bad").unwrap();
        let notice = sync_bots(&root);
        assert!(notice.contains("Could not convert Bot_Hole"), "{notice}");
        assert_eq!(
            std::fs::read(root.join("addons/bot_hole/copy.txt")).unwrap(),
            copy("PK two, longer")
        );
        assert_eq!(
            root.join("addons/bot_hole-rules/package.json").is_file(),
            rules
        );
        for id in ids {
            assert!(on(&root, id), "{id} is on after a failed copy");
        }
        // Taken out, the copy kept goes with it as any conversion does.
        std::fs::remove_file(drop.join("Bot_Hole.zip")).unwrap();
        sync_bots(&root);
        assert!(!root.join("addons/bot_hole").exists());
        assert!(!root.join("addons/bot_hole-rules").exists());
        assert!(!on(&root, "bot_zombie"));
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod in_game_tests {
    use super::*;
    use serde_json::json;

    fn package(root: &Path, id: &str, name: &str, extra: serde_json::Value) {
        let dir = root.join("addons").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let mut info = json!({ "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
            "provides": [{ "kind": "bots", "id": format!("{id}:bots/b"), "file": "b.json" }],
            "provenance": { "source": format!("Blockland Add-On {name} (zip), sha256 00") } });
        for (k, v) in extra.as_object().unwrap() {
            info[k] = v.clone();
        }
        std::fs::write(dir.join("package.json"), info.to_string()).unwrap();
    }

    #[test]
    fn during_a_game_only_changes_to_add_ons_that_are_off_are_made() {
        let root = std::env::temp_dir().join(format!("bri-add-ons-in-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let drop = classic::folder(&root);
        std::fs::create_dir_all(&drop).unwrap();
        for (id, name) in [
            ("bot_on", "Bot_On"),
            ("bot_off", "Bot_Off"),
            ("bot_gone", "Bot_Gone"),
        ] {
            package(&root, id, name, json!({}));
            std::fs::write(drop.join(format!("{name}.zip")), b"PK one").unwrap();
        }
        set_enabled(&root, "bot_on", true).unwrap();
        set_enabled(&root, "bot_gone", true).unwrap();
        let steps = classic::plan(
            &Library::scan(&root).unwrap(),
            &State::load(&root),
            &reads(),
        );
        let (send, _receive) = std::sync::mpsc::channel();
        sync(&root, &|_: &Path, _: &Path, _: &Path| Ok(()), steps, &send);
        // Two changed, one taken out, one new.
        for name in ["Bot_On", "Bot_Off"] {
            std::fs::write(drop.join(format!("{name}.zip")), b"PK two, longer").unwrap();
        }
        std::fs::remove_file(drop.join("Bot_Gone.zip")).unwrap();
        std::fs::write(drop.join("Bot_New.zip"), b"PK").unwrap();
        let library = Library::scan(&root).unwrap();
        let steps = classic::plan(&library, &State::load(&root), &reads());
        let (now, waiting) = outside_a_game(&library, steps);
        assert_eq!(waiting, ["Bot_Gone", "Bot_On"]);
        let names: Vec<&str> = now
            .iter()
            .map(|s| match s {
                Step::Import { name, .. }
                | Step::Remove { name, .. }
                | Step::Adopt { name, .. }
                | Step::Included { name, .. } => name.as_str(),
            })
            .collect();
        assert_eq!(names, ["Bot_New", "Bot_Off"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_dropped_copy_of_a_bundled_add_on_is_already_included() {
        let root =
            std::env::temp_dir().join(format!("bri-add-ons-included-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let drop = classic::folder(&root);
        std::fs::create_dir_all(&drop).unwrap();
        package(
            &root,
            "bot_shark",
            "Bot_Shark",
            json!({ "name": "Shark Bot", "provenance": {
                "source": "Blockland Add-On Bot_Shark (zip), sha256 aa",
                "bundled": "The authors' original Add-On, bundled with credit to them." } }),
        );
        set_enabled(&root, "bot_shark", true).unwrap();
        std::fs::write(drop.join("Bot_Shark.zip"), b"PK").unwrap();
        let steps = classic::plan(
            &Library::scan(&root).unwrap(),
            &State::load(&root),
            &reads(),
        );
        let (send, _receive) = std::sync::mpsc::channel();
        let never = |_: &Path, _: &Path, _: &Path| -> Result<()> { panic!("never converted") };
        assert_eq!(
            sync(&root, &never, steps, &send),
            "Bot_Shark is already included: Shark Bot comes with the game, so the copy in your Add-Ons folder is not needed."
        );
        let rows = view(&root).rows;
        assert!(!rows.iter().any(|r| r.id.starts_with(LEGACY)));
        let shark = rows.iter().find(|r| r.id == "bot_shark").unwrap();
        assert!(shark.enabled);
        assert!(
            shark.description.contains("(Bot_Shark) is not needed"),
            "{}",
            shark.description
        );
        // Taken out again: nothing is removed, nothing said.
        std::fs::remove_file(drop.join("Bot_Shark.zip")).unwrap();
        let steps = classic::plan(
            &Library::scan(&root).unwrap(),
            &State::load(&root),
            &reads(),
        );
        assert_eq!(sync(&root, &never, steps, &send), "");
        assert!(root.join("addons/bot_shark/package.json").is_file());
        assert!(
            Library::scan(&root)
                .unwrap()
                .get("bot_shark")
                .is_some_and(|e| e.enabled)
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
