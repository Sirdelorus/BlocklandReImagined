//! Hosting and joining with Add-Ons: a host requires and offers only the
//! Add-Ons it has on, toggles apply to the next game without a restart, and
//! a joiner who lacks an Add-On the host runs downloads it and joins.
//!
//! Every test runs on one content root (the made-up one; ignored, the
//! generated one: BRI_CONTENT, else the checkout's `content/`), hosts on a
//! system-picked loopback port, and stages the repository's Add-Ons it needs in a
//! hidden folder of that root for its length. Host and guest load their
//! Add-On lists without writing the root's.
use anyhow::{Context, Result, ensure};
use bri_client::{app::App, platform::PlatformApp};
use bri_ui::{api::*, screens::ScreenId};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[macro_use]
mod support;
use support::{content_root::ContentRoot, files, wait};

synthetic_and_release_content!(
    ContentRoot: add_ons_the_host_turns_off_are_not_required_and_ones_it_runs_download,
    a_guest_joins_a_host_running_every_repository_add_on,
    a_guest_without_a_vehicle_add_on_downloads_it_and_can_spawn_it,
    a_host_with_the_bot_blockhead_on_spawns_bots_and_one_without_offers_none,
    a_guest_downloads_an_imported_body_and_sees_the_host_as_it,
    a_guest_hears_an_add_ons_own_jump_sound_it_downloaded,
    a_guest_downloads_a_map_add_on_and_plays_on_it,
);

const SIZE: (u32, u32) = (960, 720);
const SLATE: &str = "v20/add-ons/map_slate/slate.mis";

fn step(app: &mut App, elapsed: Duration) -> Result<()> {
    app.tick(elapsed)?;
    app.ui.update(elapsed.as_millis() as u64);
    let commands = app.pump()?;
    ensure!(
        commands.is_empty(),
        "Unexpected window command {commands:?}"
    );
    Ok(())
}

fn request(app: &mut App, action: UiAction) -> Result<()> {
    app.ui.core.request(action);
    let commands = app.pump()?;
    ensure!(
        commands.is_empty(),
        "Unexpected window command {commands:?}"
    );
    app.ui.update(0);
    Ok(())
}

fn in_game(app: &App) -> bool {
    matches!(app.ui.core.conn, ConnectionState::InGame { .. })
        && app
            .network_view()
            .is_some_and(|v| v.poses.contains_key(&v.owner))
}

/// The newest server tick every app has seen; None until all are in game.
fn seen_tick(apps: &[&mut App]) -> Option<u64> {
    apps.iter()
        .map(|a| a.network_view().map(|v| v.tick))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .min()
}

/// Server ticks in `secs` of game time.
fn ticks(secs: u64) -> u64 {
    wait::ticks(Duration::from_secs(secs))
}

/// Step every app, by the wall time each frame took, until `ready`, with
/// `secs` of game time once every app is in game ([`wait::until`]).
fn until(
    apps: &mut [&mut App],
    what: &str,
    secs: u64,
    ready: impl Fn(&[&mut App]) -> bool,
) -> Result<()> {
    wait::until(
        apps,
        what,
        Duration::from_secs(secs),
        |apps, elapsed| {
            for app in apps.iter_mut() {
                step(app, elapsed)?;
            }
            Ok(())
        },
        |apps| Ok(ready(apps)),
    )
}

fn app(root: &Path, name: &str) -> Result<Box<App>> {
    app_in(root, name, &files::state_dir(name)?)
}

fn app_in(root: &Path, name: &str, state: &Path) -> Result<Box<App>> {
    let mut app = App::load(root, state, SIZE)?;
    app.ui.core.pop(ScreenId::DefaultControls);
    app.ui.core.settings.avatar.lan_name = name.into();
    Ok(app)
}

/// Host on a port the system picks as it binds, so tests running side by
/// side never take the same one; `join` reads it from the host.
fn host(app: &mut App) -> Result<()> {
    app.host_on_any_port();
    request(
        app,
        UiAction::HostGame {
            map: SLATE.into(),
            mode: ServerMode::Lan,
            game_mode: None,
            max_players: 4,
            server_name: "Add-On join".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )
}

fn host_mode(app: &mut App, mode: &GameModeInfo) -> Result<()> {
    app.host_on_any_port();
    request(
        app,
        UiAction::HostGame {
            map: mode.map.clone().unwrap_or_else(|| SLATE.into()),
            mode: ServerMode::Lan,
            game_mode: Some(mode.id.clone()),
            max_players: 4,
            server_name: "Add-On join".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )
}

/// Join the game `host` runs.
fn join(app: &mut App, host: &App) -> Result<()> {
    let port = host.hosted_port().context("the host has no server")?;
    request(
        app,
        UiAction::JoinServer {
            address: format!("127.0.0.1:{port}"),
            password: String::new(),
        },
    )
}

/// Everyone leaves. Each game hosts on its own system-picked port, so the
/// next one never waits for this one's to come free.
fn leave(apps: &mut [&mut App]) -> Result<()> {
    for app in apps.iter_mut() {
        request(app, UiAction::Disconnect)?;
        app.ui.core.pop(ScreenId::MessageBox);
    }
    until(apps, "the hosted game to stop", 60, |a| {
        a.iter().all(|app| app.network_view().is_none())
    })
}

fn host_panels(app: &App) -> Vec<String> {
    app.ui
        .core
        .package_panels
        .iter()
        .map(|p| p.title.clone())
        .collect()
}

/// The host's list decides what a game runs. Add-Ons the host turned on and
/// off again are not required; ones it runs download, a HUD only in the game
/// mode that shows it; bricks reach the guest's menu; and client code (the
/// Ragdoll) runs for a guest who never turned it on, without asking, and for
/// no one when the host has it off. Uses the repository's Add-Ons, staged
/// in the content root for the test's length.
fn add_ons_the_host_turns_off_are_not_required_and_ones_it_runs_download(
    f: &ContentRoot,
) -> Result<()> {
    const BRICKS: &str = "brick_portal";
    const RAGDOLL: &str = "ragdoll";
    let content = f.root.clone();
    let repo = RepoAddOns::install(&content)?;
    // Everyone starts from the base game with no Add-On on.
    let mut base = bri_package::packages::PackageSet::load_root(&content)?;
    base.packages.retain(|p| p.role.is_some());
    let with = |ids: &[&str]| -> Result<bri_package::packages::PackageSet> {
        let mut set = base.clone();
        set.packages.extend(repo.with(ids)?);
        Ok(set)
    };
    // The Ragdoll installed but off, as a release ships it: the content's
    // own copy, else the repository's staged where the Add-Ons screen finds
    // it (not hidden). The host runs that same copy, so the guest has
    // exactly the host's code.
    let installed_ragdoll = || -> Result<Option<bri_package::packages::PackageEntry>> {
        Ok(bri_package::library::Library::scan(&content)?
            .get(RAGDOLL)
            .map(|e| e.package.clone())
            .filter(|p| !p.dir.starts_with('.')))
    };
    let _staged_ragdoll = match installed_ragdoll()? {
        Some(_) => None,
        None => Some(Staged::visible(&content, RAGDOLL)?),
    };
    let installed = installed_ragdoll()?.context("the staged Ragdoll is not found")?;
    let mut host_app = app(&content, "Hoster")?;
    let mut guest = app(&content, "Joiner")?;
    let round = |host_app: &mut App,
                 guest: &mut App,
                 host_set: &bri_package::packages::PackageSet,
                 guest_set: &bri_package::packages::PackageSet,
                 mode: bool,
                 what: &str|
     -> Result<()> {
        host_app
            .apply_packages(host_set)
            .context("the host's Add-Ons")?;
        guest
            .apply_packages(guest_set)
            .context("the guest's Add-Ons")?;
        if mode {
            let mode = host_app
                .ui
                .core
                .game_modes
                .first()
                .cloned()
                .context("no game mode")?;
            host_mode(host_app, &mode)?;
        } else {
            host(host_app)?;
        }
        until(&mut [&mut *host_app], "host in game", 180, |a| {
            in_game(a[0])
        })?;
        join(guest, host_app)?;
        until(&mut [&mut *host_app, &mut *guest], what, 300, |a| {
            in_game(a[1])
        })?;
        Ok(())
    };

    // 1. Turned on, then off again in the same session (no restart): the
    //    host neither requires the Add-Ons nor shows the HUD.
    host_app.apply_packages(&with(&["stresslab-hud", BRICKS])?)?;
    round(
        &mut host_app,
        &mut guest,
        &base,
        &base,
        false,
        "guest in game (Add-Ons off)",
    )?;
    ensure!(
        host_panels(&host_app).is_empty(),
        "HUD of a disabled Add-On: {:?}",
        host_panels(&host_app)
    );
    println!("off: guest joined, no HUD");
    leave(&mut [&mut guest, &mut host_app])?;

    // 2. A HUD Add-On on: on Slate nobody sees it; in its game mode the
    //    guest downloads it and sees it.
    let hud = with(&["stresslab-hud", "stresslab-mode"])?;
    round(
        &mut host_app,
        &mut guest,
        &hud,
        &base,
        false,
        "guest in game (HUD on)",
    )?;
    ensure!(
        host_panels(&host_app).is_empty(),
        "HUD shown on Slate: {:?}",
        host_panels(&host_app)
    );
    leave(&mut [&mut guest, &mut host_app])?;
    round(
        &mut host_app,
        &mut guest,
        &hud,
        &base,
        true,
        "guest in the game mode",
    )?;
    until(
        &mut [&mut host_app, &mut guest],
        "guest sees the mode's panel",
        120,
        |a| !host_panels(a[1]).is_empty(),
    )?;
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|c| c == "stresslab-hud"),
        "HUD not downloaded: {cache:?}"
    );
    println!(
        "HUD: guest downloaded it and sees {:?}",
        host_panels(&guest)
    );
    leave(&mut [&mut guest, &mut host_app])?;

    // 3. A brick Add-On on: the guest downloads it, joins, and can use it.
    round(
        &mut host_app,
        &mut guest,
        &with(&[BRICKS])?,
        &base,
        false,
        "guest in game (bricks on)",
    )?;
    let has_bricks = |app: &App| {
        app.ui
            .core
            .bricks
            .iter()
            .any(|b| b.id.starts_with(&format!("{BRICKS}:")))
    };
    ensure!(
        has_bricks(&host_app),
        "the host's brick menu lacks {BRICKS}"
    );
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|c| c == BRICKS),
        "{BRICKS} not downloaded: {cache:?}"
    );
    ensure!(
        has_bricks(&guest),
        "the guest's brick menu lacks the downloaded {BRICKS}"
    );
    println!("bricks: guest joined with {BRICKS}");
    leave(&mut [&mut guest, &mut host_app])?;

    // 4. Client code follows the host. The host runs the Ragdoll and the
    //    guest, who has it off, runs it too without being asked (asked
    //    code waits for an answer before it runs); with the host's off and
    //    the guest's on, nobody runs it.
    let mut ragdoll = base.clone();
    ragdoll.packages.push(installed);
    round(
        &mut host_app,
        &mut guest,
        &ragdoll,
        &base,
        false,
        "guest in game (Ragdoll on)",
    )?;
    ensure!(
        guest.add_on_code_running() == ["Ragdoll"],
        "the host's Ragdoll does not run for the guest: {:?}",
        guest.add_on_code_running()
    );
    leave(&mut [&mut guest, &mut host_app])?;
    round(
        &mut host_app,
        &mut guest,
        &base,
        &ragdoll,
        false,
        "guest in game (Ragdoll off)",
    )?;
    ensure!(
        guest.add_on_code_running().is_empty(),
        "the guest runs the Ragdoll the host turned off: {:?}",
        guest.add_on_code_running()
    );
    println!("code: the guest runs the host's Ragdoll, and only the host's");
    leave(&mut [&mut guest, &mut host_app])?;
    Ok(())
}

/// The packages installed in `app`'s download cache, by hash.
fn installed_packages(app: &App) -> std::collections::BTreeSet<String> {
    let dir = app.content.paths.root.join(".downloads").join("packages");
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

fn guest_cache_ids(app: &App) -> Vec<String> {
    walk(&app.content.paths.root.join(".downloads"))
}

fn walk(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.join("package.json").is_file() {
            if let Ok(text) = std::fs::read_to_string(p.join("package.json"))
                && let Some(id) = text
                    .split("\"id\"")
                    .nth(1)
                    .and_then(|r| r.split('"').nth(1))
            {
                out.push(id.to_string());
            }
        } else if p.is_dir() {
            out.extend(walk(&p));
        }
    }
    out
}

/// Every Add-On in the repository (`packages/`: the default Add-Ons, the
/// samples, the showcase and the Stress Lab) and the test stand-ins
/// ([`STAND_INS`]), copied into a hidden folder of the content root for
/// the test's length, in dependency order.
/// Test-only Add-Ons the repository keeps beside the tests that use them,
/// standing in for third-party originals it never holds.
const STAND_INS: &[&str] = &[
    "crates/vehicles/tests/fixtures/stand-in-plane",
    "crates/client/tests/fixtures/stand-in-wahoo",
];

struct RepoAddOns {
    dir: PathBuf,
    entries: Vec<bri_package::packages::PackageEntry>,
}
impl RepoAddOns {
    fn install(content: &Path) -> Result<Self> {
        // Tests run in parallel: each call stages its own copy.
        let folder = format!(".repo-add-ons-{}-{}", std::process::id(), next_stage());
        let dir = content.join(&folder);
        let _ = std::fs::remove_dir_all(&dir);
        let mut found = Vec::new();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sources = manifests(&repo.join("packages"))
            .into_iter()
            .chain(STAND_INS.iter().map(|dir| repo.join(dir)));
        for source in sources {
            let info: bri_package::library::PackageInfo =
                serde_json::from_slice(&std::fs::read(source.join("package.json"))?)?;
            copy_dir(&source, &dir.join(&info.id))?;
            found.push(info);
        }
        ensure!(
            found.len() >= 10,
            "the repository's Add-Ons: {}",
            found.len()
        );
        // Dependencies load first, as the Add-Ons screen orders them.
        let mut entries: Vec<bri_package::packages::PackageEntry> = Vec::new();
        while entries.len() < found.len() {
            let before = entries.len();
            for info in &found {
                let listed = |id: &String| entries.iter().any(|e| &e.id == id);
                if listed(&info.id)
                    || !info
                        .dependencies
                        .keys()
                        .all(|d| listed(d) || !found.iter().any(|f| &f.id == d))
                {
                    continue;
                }
                entries.push(bri_package::packages::PackageEntry {
                    id: info.id.clone(),
                    version: info.version.clone(),
                    side: info.side().unwrap_or(bri_package::packages::Side::Shared),
                    dir: format!("{folder}/{}", info.id),
                    role: None,
                });
            }
            ensure!(
                entries.len() > before,
                "a dependency cycle among the repository's Add-Ons"
            );
        }
        Ok(Self { dir, entries })
    }
}
impl RepoAddOns {
    /// The entries of `ids` and every repository Add-On they need,
    /// dependencies first.
    fn with(&self, ids: &[&str]) -> Result<Vec<bri_package::packages::PackageEntry>> {
        let mut wanted: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        let mut i = 0;
        while i < wanted.len() {
            let entry = self
                .entries
                .iter()
                .find(|e| e.id == wanted[i])
                .with_context(|| format!("the repository has no {}", wanted[i]))?;
            let info: bri_package::library::PackageInfo = serde_json::from_slice(&std::fs::read(
                self.dir.join(&entry.id).join("package.json"),
            )?)?;
            // Base game packages (`v20-bricks`) come from the content root.
            for dependency in info.dependencies.keys() {
                if !wanted.contains(dependency) && self.entries.iter().any(|e| &e.id == dependency)
                {
                    wanted.push(dependency.clone());
                }
            }
            i += 1;
        }
        Ok(self
            .entries
            .iter()
            .filter(|e| wanted.contains(&e.id))
            .cloned()
            .collect())
    }
}
/// Staging needs no content: what the host-off test turns on resolves to
/// repository Add-Ons, dependencies first, leaving base packages to the
/// content root, and each staging has its own folder.
#[test]
fn staging_resolves_repository_add_ons_and_leaves_the_base_game_to_content() -> Result<()> {
    let content = std::env::temp_dir().join(format!(
        "bri-add-on-join-staging-{}-{}",
        std::process::id(),
        next_stage()
    ));
    std::fs::create_dir_all(&content)?;
    let (a, b) = (
        RepoAddOns::install(&content)?,
        RepoAddOns::install(&content)?,
    );
    ensure!(a.dir != b.dir, "two stagings share {}", a.dir.display());
    for ids in [
        &["stresslab-hud", "brick_portal"][..],
        &["stresslab-hud", "stresslab-mode"],
        &["brick_portal"],
    ] {
        let entries = a.with(ids)?;
        let listed: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        for id in ids {
            ensure!(listed.contains(id), "{id} missing from {listed:?}");
        }
        ensure!(
            !listed.contains(&"v20-bricks"),
            "a base package staged: {listed:?}"
        );
        for (i, e) in entries.iter().enumerate() {
            ensure!(
                a.dir.join(&e.id).join("package.json").is_file(),
                "{} not staged",
                e.id
            );
            let info: bri_package::library::PackageInfo =
                serde_json::from_slice(&std::fs::read(a.dir.join(&e.id).join("package.json"))?)?;
            for dependency in info.dependencies.keys() {
                ensure!(
                    !listed.contains(&dependency.as_str())
                        || listed[..i].contains(&dependency.as_str()),
                    "{} listed before its dependency {dependency}",
                    e.id
                );
            }
        }
    }
    let ragdoll = Staged::visible(&content, "ragdoll")?;
    let found = bri_package::library::Library::scan(&content)?
        .get("ragdoll")
        .map(|e| e.package.dir.clone());
    ensure!(
        found.as_deref().is_some_and(|d| !d.starts_with('.')),
        "the staged Ragdoll is not installed where the Add-Ons screen looks: {found:?}"
    );
    drop((a, b, ragdoll));
    let left: Vec<_> = std::fs::read_dir(&content)?
        .flatten()
        .map(|e| e.file_name())
        .collect();
    std::fs::remove_dir_all(&content)?;
    ensure!(left.is_empty(), "staging left {left:?}");
    Ok(())
}

/// A distinct number for each staged folder in this test process.
fn next_stage() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A repository Add-On copied into a visible folder of the content root,
/// where the Add-Ons screen finds it installed but off, for the test's
/// length.
struct Staged(PathBuf);
impl Staged {
    fn visible(content: &Path, id: &str) -> Result<Self> {
        let dir = content.join(format!(
            "test-add-ons-{}-{}",
            std::process::id(),
            next_stage()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let source = manifests(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages"))
            .into_iter()
            .find(|m| {
                std::fs::read(m.join("package.json"))
                    .ok()
                    .and_then(|b| {
                        serde_json::from_slice::<bri_package::library::PackageInfo>(&b).ok()
                    })
                    .is_some_and(|info| info.id == id)
            })
            .with_context(|| format!("the repository has no {id}"))?;
        let staged = Self(dir);
        copy_dir(&source, &staged.0.join(id))?;
        Ok(staged)
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Drop for RepoAddOns {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn manifests(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries.into_iter().filter(|p| p.is_dir()) {
        if path.join("package.json").is_file() {
            out.push(path);
        } else {
            out.extend(manifests(&path));
        }
    }
    out
}
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The a17 join failure: a host with the Duplicator on, a guest who has it
/// too, and the guest's item HUD refusing the Duplicator's wand ("Item HUD
/// catalog coverage mismatch"). The gate never enabled an Add-On, so it
/// never saw that. Here a host turns on every Add-On in the repository and
/// a guest with only the base game downloads them, loads them and joins.
fn a_guest_joins_a_host_running_every_repository_add_on(f: &ContentRoot) -> Result<()> {
    let content = f.root.clone();
    let add_ons = RepoAddOns::install(&content)?;
    let mut set = bri_package::packages::PackageSet::load_root(&content)?;
    // The content may already list Add-Ons turned on (a release's or a
    // checkout's default Add-Ons, a Stress Lab release's); add only the
    // rest, and expect the guest to download one of those.
    let added: Vec<_> = add_ons
        .entries
        .iter()
        .filter(|e| !set.packages.iter().any(|listed| listed.id == e.id))
        .cloned()
        .collect();
    let downloaded = ["sample-bubble-blaster"]
        .into_iter()
        .find(|id| added.iter().any(|e| e.id == *id))
        .context("every repository weapon Add-On is already listed")?;
    set.packages.extend(added);
    let mut host_app = app(&content, "RepoHost")?;
    // What turning them on in the Add-Ons screen loads, without writing the
    // content root's lists.
    host_app
        .apply_packages(&set)
        .context("the host loads every repository Add-On")?;
    let mut guest = app(&content, "RepoGuest")?;
    host(&mut host_app)?;
    until(&mut [&mut host_app], "host in game", 180, |a| in_game(a[0]))?;
    join(&mut guest, &host_app)?;
    // Nothing asks about the download; the guest agrees to the samples'
    // client code, the one question a join may ask.
    wait::until(
        &mut [&mut host_app, &mut guest],
        "the guest to join",
        Duration::from_secs(300),
        |apps, elapsed| {
            for app in apps.iter_mut() {
                step(app, elapsed)?;
            }
            request(apps[1], UiAction::TrustAddOnCode)
        },
        |a| Ok(in_game(a[1])),
    )?;
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|id| id == downloaded),
        "{downloaded} was not downloaded: {cache:?}"
    );
    leave(&mut [&mut guest, &mut host_app])?;
    Ok(())
}

/// A vehicle Add-On (the stand-in plane, in place of the bundled Stunt
/// Plane a release ships on): a host that runs it lists it among its
/// spawnable vehicles, and a guest who has it off downloads it, joins and
/// can pick it too.
fn a_guest_without_a_vehicle_add_on_downloads_it_and_can_spawn_it(f: &ContentRoot) -> Result<()> {
    const PLANE: &str = "test_plane";
    const VEHICLE: &str = "test_plane:vehicle/standinplane";
    let content = f.root.clone();
    let listed = bri_package::packages::PackageSet::load_root(&content)?;
    let staged = RepoAddOns::install(&content)?;
    let mut set = listed.clone();
    set.packages.extend(staged.with(&[PLANE])?);
    // The guest has it off, as after turning it off in the Add-Ons screen.
    let without = listed;
    let spawnable = |app: &App| {
        app.ui
            .core
            .datablocks
            .get("Vehicle")
            .is_some_and(|list| list.iter().any(|c| c.id == VEHICLE))
    };
    let mut host_app = app(&content, "PlaneHost")?;
    host_app
        .apply_packages(&set)
        .context("the host loads the plane")?;
    let mut guest = app(&content, "PlaneGuest")?;
    guest
        .apply_packages(&without)
        .context("the guest turns the plane off")?;
    ensure!(!spawnable(&guest), "the guest has the plane before joining");
    host(&mut host_app)?;
    until(&mut [&mut host_app], "host in game", 180, |a| in_game(a[0]))?;
    ensure!(
        spawnable(&host_app),
        "the host's vehicle list lacks {VEHICLE}"
    );
    // The download cache lives in the content folder, so with the real
    // content an earlier run may have left the plane installed there.
    let installed_before = installed_packages(&guest);
    join(&mut guest, &host_app)?;
    let screens = std::cell::RefCell::new(vec![screen(&guest.ui.core.conn)]);
    until(
        &mut [&mut host_app, &mut guest],
        "guest in game",
        300,
        |a| {
            let now = screen(&a[1].ui.core.conn);
            let mut seen = screens.borrow_mut();
            if seen.last() != Some(&now) {
                seen.push(now);
            }
            in_game(a[1])
        },
    )?;
    let installed = installed_packages(&guest)
        .difference(&installed_before)
        .next()
        .is_some();
    join_screens_are_honest(&screens.into_inner(), &host_app, PLANE, installed)?;
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|id| id == PLANE),
        "{PLANE} was not downloaded: {cache:?}"
    );
    ensure!(
        spawnable(&guest),
        "the guest's vehicle list lacks {VEHICLE}"
    );
    leave(&mut [&mut guest, &mut host_app])?;
    Ok(())
}

/// Max's v0.3.0 plan: friends join a host who plays Mario. A body imported
/// from glTF (`bri-import-addon gltf --kind body`; a made-up figure here) is
/// the host's player type through a mode. A guest without the Add-On
/// downloads it, body and textures, and draws the host as it, not as a
/// Blockhead. The import once listed only its player type, which made the
/// Add-On host-only: guests never got the body.
fn a_guest_downloads_an_imported_body_and_sees_the_host_as_it(f: &ContentRoot) -> Result<()> {
    use bri_addon_import::gltf;
    const FIGURE: &str = "test_figure";
    const MODEL: &str = "test_figure:body/test_figure";
    let content = f.root.clone();
    let folder = format!(".imported-body-{}-{}", std::process::id(), next_stage());
    let staged = Staged(content.join(&folder));
    let _ = std::fs::remove_dir_all(&staged.0);
    std::fs::create_dir_all(&staged.0)?;
    let source = staged.0.join(format!("{FIGURE}.glb"));
    std::fs::write(&source, gltf::testing::character(true).glb)?;
    let mut opts = gltf::Options::new(&source, staged.0.join(FIGURE), gltf::Kind::Body);
    opts.height = Some(1.6);
    ensure!(gltf::import(&opts)?.model == MODEL);
    std::fs::remove_file(&source)?;
    // The mode that makes everyone the figure, as a mode Add-On would.
    let mode = staged.0.join("test_figure_mode");
    std::fs::create_dir_all(&mode)?;
    std::fs::write(
        mode.join("mode.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "name": "Figures",
            "description": "Everyone plays the imported figure.",
            "add_ons": [FIGURE],
            "minigame": { "title": "Figures", "player_type": "test_figure:archetype/test_figure" }
        }))?,
    )?;
    std::fs::write(
        mode.join("package.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "id": "test_figure_mode", "version": "1.0.0", "api": 1,
            "name": "Figures", "description": "Everyone plays the imported figure.",
            "authors": [], "license": "CC0-1.0", "provenance": { "source": "original" },
            "dependencies": { FIGURE: "^1.0.0" }, "capabilities": [],
            "provides": [{ "kind": "mode", "id": "test_figure_mode:mode/figures", "file": "mode.json" }]
        }))?,
    )?;
    let listed = bri_package::packages::PackageSet::load_root(&content)?;
    let mut set = listed.clone();
    for id in [FIGURE, "test_figure_mode"] {
        let info: bri_package::library::PackageInfo =
            serde_json::from_slice(&std::fs::read(staged.0.join(id).join("package.json"))?)?;
        let side = info.side().context("a side")?;
        if id == FIGURE {
            ensure!(
                side == bri_package::packages::Side::Shared,
                "the imported body is {side:?}, so guests never download it"
            );
        }
        set.packages.push(bri_package::packages::PackageEntry {
            id: id.into(),
            version: info.version,
            side,
            dir: format!("{folder}/{id}"),
            role: None,
        });
    }
    let mut host_app = app(&content, "FigureHost")?;
    host_app
        .apply_packages(&set)
        .context("the host loads the figure")?;
    let mut guest = app(&content, "FigureGuest")?;
    guest
        .apply_packages(&listed)
        .context("the guest has no figure")?;
    let mode = host_app
        .ui
        .core
        .game_modes
        .iter()
        .find(|m| m.id == "test_figure_mode:mode/figures")
        .cloned()
        .context("the figure mode is not listed")?;
    host_mode(&mut host_app, &mode)?;
    until(&mut [&mut host_app], "host in game", 180, |a| in_game(a[0]))?;
    let host_owner = host_app.network_view().context("view")?.owner;
    until(&mut [&mut host_app], "the host as the figure", 30, |a| {
        a[0].avatar_model(host_owner) == Some(Some(MODEL))
    })?;
    join(&mut guest, &host_app)?;
    until(
        &mut [&mut host_app, &mut guest],
        "guest in game",
        300,
        |a| in_game(a[1]),
    )?;
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|id| id == FIGURE),
        "{FIGURE} was not downloaded: {cache:?}"
    );
    until(
        &mut [&mut host_app, &mut guest],
        "the guest to draw the host as the figure",
        30,
        |a| a[1].avatar_model(host_owner) == Some(Some(MODEL)),
    )?;
    leave(&mut [&mut guest, &mut host_app])?;
    Ok(())
}

/// A map Add-On (docs/architecture/map-packages.md): its map is offered in
/// Start Game beside the base maps, the host plays on it, and a guest who
/// lacks the Add-On downloads it with the host's other Add-Ons and loads
/// the map from the download.
fn a_guest_downloads_a_map_add_on_and_plays_on_it(f: &ContentRoot) -> Result<()> {
    const ADD_ON: &str = "test_hall";
    const MAP: &str = "test_hall:map/hall";
    let content = f.root.clone();
    let folder = format!(".map-add-on-{}-{}", std::process::id(), next_stage());
    let staged = Staged(content.join(&folder));
    let _ = std::fs::remove_dir_all(&staged.0);
    let dir = staged.0.join(ADD_ON);
    let mut room = bri_content::testing::map_bundle::rooms_for(&[MAP]).remove(0);
    room.name = "Test Hall".into();
    bri_content::testing::map_bundle::write_bundle(&dir.join("map"), &[room])?;
    std::fs::write(
        dir.join("package.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "id": ADD_ON, "version": "1.0.0", "api": 1,
            "name": "Test Hall", "description": "A room to build in.",
            "authors": [], "license": "CC0-1.0", "provenance": { "source": "original" },
            "dependencies": {}, "capabilities": [],
            "provides": [{ "kind": "map", "id": MAP, "file": "map/bundle.json" }]
        }))?,
    )?;
    let info: bri_package::library::PackageInfo =
        serde_json::from_slice(&std::fs::read(dir.join("package.json"))?)?;
    let side = info.side().context("a side")?;
    ensure!(
        side == bri_package::packages::Side::Shared,
        "a map Add-On is {side:?}, so guests never download it"
    );
    let listed = bri_package::packages::PackageSet::load_root(&content)?;
    let mut set = listed.clone();
    set.packages.push(bri_package::packages::PackageEntry {
        id: ADD_ON.into(),
        version: info.version,
        side,
        dir: format!("{folder}/{ADD_ON}"),
        role: None,
    });
    let mut host_app = app(&content, "MapHost")?;
    host_app
        .apply_packages(&set)
        .context("the host loads the map Add-On")?;
    let offered: Vec<_> = host_app
        .ui
        .core
        .maps
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    ensure!(
        offered.contains(&MAP) && offered.contains(&SLATE),
        "Start Game offers {offered:?}; the map catalog holds {:?}",
        host_app
            .content
            .paths
            .maps
            .iter()
            .map(|m| &m.id)
            .collect::<Vec<_>>()
    );
    let mut guest = app(&content, "MapGuest")?;
    guest
        .apply_packages(&listed)
        .context("the guest has no map Add-On")?;
    ensure!(
        !guest.ui.core.maps.iter().any(|m| m.id == MAP),
        "the guest offers a map it does not have"
    );
    host_app.host_on_any_port();
    request(
        &mut host_app,
        UiAction::HostGame {
            map: MAP.into(),
            mode: ServerMode::Lan,
            game_mode: None,
            max_players: 4,
            server_name: "Map Add-On".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )?;
    until(&mut [&mut host_app], "host in game", 180, |a| in_game(a[0]))?;
    ensure!(host_app.network_view().context("view")?.world.map_id == MAP);
    join(&mut guest, &host_app)?;
    until(
        &mut [&mut host_app, &mut guest],
        "guest in game",
        300,
        |a| in_game(a[1]),
    )?;
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|id| id == ADD_ON),
        "{ADD_ON} was not downloaded: {cache:?}"
    );
    ensure!(guest.network_view().context("view")?.world.map_id == MAP);
    leave(&mut [&mut guest, &mut host_app])?;
    Ok(())
}

/// What a joining player sees, one line per change: the Connecting
/// dialog's text, or the loading screen's map and bar text.
fn screen(conn: &ConnectionState) -> String {
    match conn {
        ConnectionState::Connecting { text } => format!("dialog: {text}"),
        ConnectionState::Loading { map, status, .. } => format!("loading {map}: {status}"),
        ConnectionState::InGame { .. } => "in game".into(),
        other => format!("{other:?}"),
    }
}

/// v0.2.8: a friend sat 20 s on "Connecting to ..." while the host's
/// Add-Ons downloaded. A join that downloads and loads Add-Ons shows each
/// of those steps on the loading screen, naming the host's map, and never
/// goes back to the Connecting dialog once there. Verifying runs only when
/// the join `installed` a package; one already installed from an earlier
/// join has nothing to verify.
fn join_screens_are_honest(
    screens: &[String],
    host: &App,
    add_on: &str,
    installed: bool,
) -> Result<()> {
    eprintln!("Join screens:\n  {}", screens.join("\n  "));
    let first_loading = screens
        .iter()
        .position(|s| s.starts_with("loading "))
        .context("the join never showed the loading screen")?;
    ensure!(
        screens[..first_loading]
            .iter()
            .all(|s| s.starts_with("dialog: Connecting to ")
                || s == "dialog: Checking your game content…"
                || s.starts_with("Idle")),
        "the dialog showed more than connecting: {screens:?}"
    );
    ensure!(
        !screens[first_loading..]
            .iter()
            .any(|s| s.starts_with("dialog: ")),
        "the join went back to the Connecting dialog: {screens:?}"
    );
    let map = host
        .ui
        .core
        .maps
        .iter()
        .find(|m| m.id == SLATE)
        .context("the host's map")?;
    // Over loopback a test Add-On downloads and installs faster than a
    // frame, so a step may be over before a frame looks; the session log
    // names every step either way, as the screen showed it or as having
    // passed between frames. Over the internet each is on screen.
    let log: Vec<String> = bri_console::log::lines()
        .into_iter()
        .map(|l| l.text)
        .collect();
    let stages: &[&str] = if !installed {
        &["DOWNLOADING ADD-ONS", "LOADING ADD-ONS"]
    } else {
        &[
            "DOWNLOADING ADD-ONS",
            "VERIFYING ADD-ONS",
            "LOADING ADD-ONS",
        ]
    };
    for stage in stages {
        let line = format!("Loading {}: {stage}", map.name);
        ensure!(
            log.iter().any(|l| l.starts_with(&line)),
            "no {line} in the session log (the join installed a package: \
             {installed}); screens: {screens:?}"
        );
    }
    // The join lists each of the host's Add-Ons as downloaded or cached.
    let listed = |l: &String| {
        l.starts_with(&format!("Downloaded Add-On {add_on} "))
            || (l.starts_with(&format!("Add-On {add_on} "))
                && l.ends_with("was already downloaded"))
    };
    ensure!(
        log.iter().any(listed),
        "the session log does not list {add_on} as downloaded or cached"
    );
    Ok(())
}

/// Max, v0.1.10: a Vehicle Spawn brick set to Blockhead Bot made no bot.
/// The game's own host never gave its session the bot kinds the Add-On
/// provides (only the dedicated server did). With the Add-On on, the list
/// offers the bot and a loaded spawn brick makes one; with it off, the
/// list does not offer it, so no choice silently does nothing.
fn a_host_with_the_bot_blockhead_on_spawns_bots_and_one_without_offers_none(
    f: &ContentRoot,
) -> Result<()> {
    const BOTS: &str = "bot_blockhead";
    const BOT: &str = "bot.blockhead";
    let content = f.root.clone();
    let listed = bri_package::packages::PackageSet::load_root(&content)?;
    let mut with = listed.clone();
    let _staged = if with.packages.iter().any(|p| p.id == BOTS) {
        None
    } else {
        let staged = RepoAddOns::install(&content)?;
        with.packages.push(
            staged
                .entries
                .iter()
                .find(|e| e.id == BOTS)
                .context("the repository has no Blockhead Bot")?
                .clone(),
        );
        Some(staged)
    };
    let mut without = listed;
    without.packages.retain(|p| p.id != BOTS);
    let offered = |app: &App| {
        app.ui
            .core
            .datablocks
            .get("Vehicle")
            .is_some_and(|list| list.iter().any(|c| c.id == BOT))
    };
    let players = |app: &App| app.network_view().map_or(0, |v| v.poses.len());
    // Server ticks from loading the spawn brick to the bot, with it on.
    let mut bot_ticks = 0;
    for (name, set, on) in [("BotsOn", &with, true), ("BotsOff", &without, false)] {
        let state = files::state_dir(name)?;
        let mut host_app = app_in(&content, name, &state)?;
        host_app.apply_packages(set)?;
        host(&mut host_app)?;
        until(&mut [&mut host_app], "host in game", 180, |a| in_game(a[0]))?;
        ensure!(
            offered(&host_app) == on,
            "{name}: the Vehicle list offers {BOT}: {}",
            offered(&host_app)
        );
        // A saved build: a Vehicle Spawn brick set to the bot, beside the host.
        let (player, _) = host_app.local_motion().context("local player")?;
        let view = host_app.network_view().context("view")?;
        let map_id = view.world.map_id.clone();
        let mut world =
            bri_world::World::new("Bots".into(), map_id.clone(), view.world.palette.clone());
        let mut brick = bri_world::Brick::new(
            bri_world::ContentRef::Resolved(f.vehicle_spawn.clone()),
            [
                (player.feet[0] * 2.0).round() / 2.0 + 6.0,
                (player.feet[1] / 0.2).ceil() * 0.2 + 0.1,
                (player.feet[2] * 2.0).round() / 2.0,
            ],
            view.owner,
        );
        brick.vehicle = Some(Box::new(bri_world::VehicleSpawn {
            vehicle: bri_world::ContentRef::Resolved(BOT.into()),
            recolor: false,
            team: None,
        }));
        world.bricks.insert(1, brick);
        world.next_brick_id = 2;
        use sha2::Digest;
        let folder = state
            .join("saves")
            .join(format!("map-{:x}", sha2::Sha256::digest(map_id.as_bytes())));
        std::fs::create_dir_all(&folder)?;
        std::fs::write(
            folder.join("bot.world.json"),
            serde_json::to_vec(&bri_world::build::SavedBuild::new(world))?,
        )?;
        // The save list names maps by their display name.
        let map = bri_client::saves::Store::new(&state, &host_app.content, None).map_name(&map_id);
        request(
            &mut host_app,
            UiAction::LoadBricks {
                map,
                name: "bot.world.json".into(),
                ownership: true,
            },
        )?;
        let loaded = |a: &[&mut App]| {
            a[0].network_view()
                .is_some_and(|v| v.world.bricks.len() == 1)
        };
        until(&mut [&mut host_app], "the spawn brick loads", 60, loaded)?;
        let loaded_at = seen_tick(&[&mut host_app]).context("out of game")?;
        if on {
            until(&mut [&mut host_app], "a Blockhead Bot", 60, |a| {
                players(a[0]) == 2
            })?;
            let spawned_at = seen_tick(&[&mut host_app]).context("out of game")?;
            bot_ticks = spawned_at - loaded_at;
        } else {
            // Twice the game time the bot took with the Add-On on, and at
            // least 3 s (this once stepped 180 frames of 16 ms, unpaced).
            let wait = (2 * bot_ticks).max(ticks(3));
            let end = loaded_at + wait;
            until(
                &mut [&mut host_app],
                "the time a bot takes",
                wait / 120 + 5,
                |a| players(a[0]) != 1 || seen_tick(a).is_some_and(|t| t >= end),
            )?;
            ensure!(players(&host_app) == 1, "{name}: a bot without the Add-On");
        }
        leave(&mut [&mut host_app])?;
    }
    Ok(())
}

/// Bot kinds come from the Add-Ons a host runs, read as a host reads them:
/// the repository's Blockhead Bot staged in a content root gives its two
/// kinds — the Blockhead Bot itself and the imported Hole Bot variant;
/// without it there is none. No generated content needed.
#[test]
fn bot_kinds_come_from_the_bot_blockhead_add_on_the_host_runs() -> Result<()> {
    let content = std::env::temp_dir().join(format!(
        "bri-add-on-join-bots-{}-{}",
        std::process::id(),
        next_stage()
    ));
    std::fs::create_dir_all(&content)?;
    let staged = RepoAddOns::install(&content)?;
    let on = bri_package::packages::PackageSet {
        schema_version: bri_package::packages::PACKAGES_SCHEMA,
        packages: staged.with(&["bot_blockhead"])?,
    };
    let kinds = bri_net::content_identity::bot_kinds(&content, &on)?;
    let ids: Vec<&str> = kinds.iter().map(|k| k.id.as_str()).collect();
    ensure!(
        ids == ["bot.blockhead", "bot_blockhead:bot/blockheadholebot"],
        "{ids:?}"
    );
    let off = bri_package::packages::PackageSet {
        schema_version: bri_package::packages::PACKAGES_SCHEMA,
        packages: staged.with(&["brick_portal"])?,
    };
    ensure!(bri_net::content_identity::bot_kinds(&content, &off)?.is_empty());
    drop(staged);
    let _ = std::fs::remove_dir_all(&content);
    Ok(())
}

/// An Add-On's own sound file for a player type (a Mario body's "wahoo"):
/// a guest who has the Add-On off downloads it with the Add-On, and when
/// they jump, they hear the Add-On's file, not the standard jump.
fn a_guest_hears_an_add_ons_own_jump_sound_it_downloaded(f: &ContentRoot) -> Result<()> {
    const WAHOO: &str = "test_wahoo";
    const SOUND: &str = "test_wahoo:sound/wahoo";
    let content = f.root.clone();
    let listed = bri_package::packages::PackageSet::load_root(&content)?;
    let staged = RepoAddOns::install(&content)?;
    let mut set = listed.clone();
    set.packages.extend(staged.with(&[WAHOO])?);
    let mut host_app = app(&content, "WahooHost")?;
    host_app
        .apply_packages(&set)
        .context("the host loads the wahoo")?;
    let mut guest = app(&content, "WahooGuest")?;
    guest
        .apply_packages(&listed)
        .context("the guest has the wahoo off")?;
    // The content root's own map has a floor to jump from.
    host_app.host_on_any_port();
    request(
        &mut host_app,
        UiAction::HostGame {
            map: f.map.0.clone(),
            mode: ServerMode::Lan,
            game_mode: None,
            max_players: 4,
            server_name: "Add-On join".into(),
            password: String::new(),
            admin_password: String::new(),
            super_admin_password: String::new(),
        },
    )?;
    until(&mut [&mut host_app], "host in game", 180, |a| in_game(a[0]))?;
    join(&mut guest, &host_app)?;
    until(
        &mut [&mut host_app, &mut guest],
        "guest standing in game",
        300,
        |a| {
            in_game(a[1])
                && a[1].local_motion().is_some_and(|(p, _)| {
                    p.grounded && glam::Vec3::from(p.velocity).length() < 0.001
                })
        },
    )?;
    let cache = guest_cache_ids(&guest);
    ensure!(
        cache.iter().any(|id| id == WAHOO),
        "{WAHOO} was not downloaded: {cache:?}"
    );
    ensure!(
        guest.audio_has_sound(SOUND),
        "the guest did not load the downloaded wahoo"
    );
    let heard = |app: &App| app.audio_requests().get(SOUND).copied().unwrap_or(0);
    ensure!(heard(&guest) == 0, "a wahoo before anyone jumped");
    let jump = |app: &mut App, down: bool| {
        request(
            app,
            UiAction::Game(GameAction::Held {
                control: HeldControl::Jump,
                down,
            }),
        )
    };
    // Tap jump until it lands on the ground: a press while still falling
    // in after spawning is no jump.
    for _ in 0..30 {
        jump(&mut guest, true)?;
        let _ = until(&mut [&mut host_app, &mut guest], "a jump", 1, |a| {
            heard(a[1]) > 0
        });
        jump(&mut guest, false)?;
        if heard(&guest) > 0 {
            break;
        }
        let _ = until(&mut [&mut host_app, &mut guest], "a release", 1, |_| false);
    }
    ensure!(
        heard(&guest) > 0,
        "the guest never heard their wahoo: {:?}",
        guest.audio_requests()
    );
    // It played from the downloaded file: no start failed, and the
    // standard jump never sounded.
    let warnings: Vec<_> = guest
        .audio_warnings()
        .iter()
        .filter(|w| w.contains("wahoo"))
        .collect();
    ensure!(warnings.is_empty(), "{warnings:?}");
    ensure!(
        !guest.audio_requests().contains_key("player.jump"),
        "the standard jump played: {:?}",
        guest.audio_requests()
    );
    // The host hears it once the guest's jump reaches it and comes back
    // as a cue, a step or more behind the guest's own.
    until(
        &mut [&mut host_app, &mut guest],
        "the host hearing the wahoo",
        10,
        |a| heard(a[0]) > 0,
    )?;
    leave(&mut [&mut guest, &mut host_app])?;
    Ok(())
}
