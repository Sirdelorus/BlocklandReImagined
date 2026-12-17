//! The bundled originals as a player gets them, end to end: the release's
//! bundle (`tools/addon_bundle.py build`, then `install`) laid into a game
//! folder, turned on by a `packages.json` written before their host rules
//! were installed (a player who turned them on in an earlier build), hosted
//! the way the game hosts (`bri_net::dedicated`) and played by a real
//! client over loopback QUIC.
//!
//! Every original the release bundles whose CC0 stand-in is in
//! `tests/fixtures/ports` goes through it; each one's host rules must load
//! right after it, and the ones whose rules make them work at all (the
//! Hookshot's pull, the Grapple Rope's rope, the Fill Can's fill) must do
//! it through the client. Made-up base game (`bri_net::testing`), no
//! original game assets.
#[path = "common/python.rs"]
mod python;

use anyhow::{Context, Result, bail};
use bri_net::{
    client::{Client, ClientEvent},
    dedicated, server,
};
use bri_package::{library::Library, packages::PackageSet};
use bri_sim::{
    player::{MoveInput, PlayerState, PlayerTuning},
    session::{Command, InspectMode, Notice, PackageCommand, Reply, ToolAction, ToolInventory},
};
use bri_world::{ContentRef, authority::WrenchProperties};
use glam::Vec3;
use serde_json::{Value, json};
use std::f32::consts::PI;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const MAP: &str = bri_net::testing::MAP;
const HOOKSHOT: &str = "weapon_loz_hookshot";
const ROPE: &str = "tool_grapplerope";
const FILL_CAN: &str = "tool_fill_can";
const TIER1: &str = "weapon_package_tier1";
const WRENCH: &str = "v20.weapon.wrenchitem";
const WRENCH_SLOT: usize = 2;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn stand_ins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ports")
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(
        &std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .unwrap()
}

/// Every original the release bundles that has a stand-in here, as
/// (classic name, package id); and fails when an original whose port has
/// host rules has none, so no ported original goes untested.
fn bundled_originals() -> Vec<(String, String)> {
    let list = read(&repo().join("packages/default-addons.json"));
    let ports: Vec<Value> = port_entries(&repo()).iter().map(|p| read(p)).collect();
    let mut out = Vec::new();
    for addon in list["addons"].as_array().unwrap() {
        let Some(original) = addon.get("original") else {
            continue;
        };
        let name = original["addon"].as_str().unwrap();
        let id = addon["id"].as_str().unwrap();
        if stand_ins().join(name).is_dir() {
            out.push((name.to_owned(), id.to_owned()));
            continue;
        }
        let port = ports.iter().find(|p| p["addon"].as_str() == Some(name));
        let rules = port.is_some_and(|p| {
            let dir = repo()
                .join("crates/addon-import/ports")
                .join(p["port"].as_str().unwrap());
            read(&dir.join("port.json")).get("rules").is_some()
        });
        assert!(
            !rules,
            "{name} ships with host rules but has no stand-in in tests/fixtures/ports to test them"
        );
    }
    // The Hookshot left the default list, but its port playtest stays:
    // bundle it explicitly so the rules-through-client checks still run.
    if !out.iter().any(|(_, id)| id == HOOKSHOT) {
        out.push(("Weapon_Loz_Hookshot".to_owned(), HOOKSHOT.to_owned()));
    }
    // AddAmmo's port depends on Tier1, which left the default list for the
    // extra packs: bundle it explicitly so turning AddAmmo on is allowed.
    if !out.iter().any(|(_, id)| id == TIER1) {
        out.push(("Weapon_Package_Tier1".to_owned(), TIER1.to_owned()));
    }
    out
}

/// The release's path for the originals: a stand-in checkout whose default
/// list pins each stand-in, `addon_bundle.py build` against this game's
/// content, and `install` into it, where a release holds its Add-Ons.
fn install_bundle(root: &Path, originals: &[(String, String)]) {
    let checkout = root.with_extension("checkout");
    let _ = std::fs::remove_dir_all(&checkout);
    let addons: Vec<Value> = originals
        .iter()
        .map(|(name, id)| {
            let sha = bri_addon_import::import(&bri_addon_import::Options {
                input: stand_ins().join(name),
                out: checkout.join("sha").join(id),
                ..Default::default()
            })
            .unwrap()
            .source
            .sha256;
            json!({ "id": id, "enabled": false, "original": {
                "addon": name, "title": name, "authors": ["Tester"],
                "version": "1.0.0", "sha256": [sha] } })
        })
        .collect();
    let _ = std::fs::remove_dir_all(checkout.join("sha"));
    std::fs::create_dir_all(checkout.join("packages")).unwrap();
    std::fs::write(
        checkout.join("packages/default-addons.json"),
        serde_json::to_vec_pretty(
            &json!({ "schema_version": bri_package::defaults::LIST_SCHEMA, "addons": addons }),
        )
        .unwrap(),
    )
    .unwrap();
    copy_port_entries(&repo(), &checkout);
    let base = "crates/package/base-packages.json";
    std::fs::create_dir_all(checkout.join(base).parent().unwrap()).unwrap();
    std::fs::copy(repo().join(base), checkout.join(base)).unwrap();
    std::fs::write(checkout.join("core.cs"), "").unwrap();
    std::fs::create_dir_all(checkout.join("v20/base")).unwrap();
    std::fs::create_dir_all(checkout.join("v20/Add-Ons")).unwrap();
    let path = |p: &Path| p.to_str().unwrap().to_owned();
    let run = |args: &[&str]| {
        let out = std::process::Command::new(python::supported())
            .arg(repo().join("tools/addon_bundle.py"))
            .args(args)
            .arg("--repo")
            .arg(&checkout)
            .env_remove("BRI_ADDON_SEARCH")
            .env_remove("BRI_V20")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "addon_bundle.py {args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&[
        "build",
        "--search",
        &path(&stand_ins()),
        "--v20",
        &path(&checkout.join("v20")),
        "--core",
        &path(&checkout.join("core.cs")),
        "--importer",
        env!("CARGO_BIN_EXE_bri-import-addon"),
        "--out",
        &path(&checkout.join("bundle")),
        "--content-root",
        &path(root),
    ]);
    run(&[
        "install",
        "--bundle",
        &path(&checkout.join("bundle")),
        "--content-root",
        &path(root),
    ]);
    std::fs::remove_dir_all(&checkout).unwrap();
}

/// The companions (host rules) the installed original `id` names.
fn companions(root: &Path, id: &str) -> Vec<String> {
    read(&root.join("addons").join(id).join("package.json"))["companions"]
        .as_array()
        .map(|c| c.iter().map(|v| v.as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

/// The first item the installed original `id` adds.
fn item_of(root: &Path, id: &str) -> String {
    let weapons = read(&root.join("addons").join(id).join("assets/weapons.json"));
    weapons["items"]
        .as_object()
        .and_then(|items| items.keys().next().cloned())
        .unwrap_or_else(|| panic!("{id} adds no item"))
}

/// The game folder: the made-up base game with the bundle installed and
/// `packages.json` turning every original on, in one of two ways.
struct Game {
    _scratch: bri_content::testing::ScratchDir,
    root: PathBuf,
    originals: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug)]
enum TurnedOn {
    /// By a list written before their host rules were installed: each
    /// original, nothing after it (a player who turned them on in an
    /// earlier build).
    ByAnOldList,
    /// In the Add-Ons screen, one after another.
    InTheAddOnsScreen,
}

impl Game {
    fn new(how: TurnedOn) -> Self {
        // Import every pinned stand-in once per binary. Each scenario still
        // gets an independent installed folder and its own enabled list.
        static INSTALLED: std::sync::OnceLock<Game> = std::sync::OnceLock::new();
        let installed = INSTALLED.get_or_init(|| {
            let scratch = bri_content::testing::ScratchDir::new("bundled-base").unwrap();
            let root = scratch.path().to_path_buf();
            bri_net::testing::write_root(&root, &[MAP]).unwrap();
            let originals = bundled_originals();
            install_bundle(&root, &originals);
            Game {
                _scratch: scratch,
                root,
                originals,
            }
        });
        let scratch = bri_content::testing::ScratchDir::new("bundled-in-game").unwrap();
        let root = scratch.path().to_path_buf();
        copy_fixture(&installed.root, &root);
        let originals = installed.originals.clone();
        match how {
            TurnedOn::ByAnOldList => {
                let library = Library::scan(&root).unwrap();
                let mut set = PackageSet::load(&root.join("packages.json")).unwrap();
                set.packages.extend(originals.iter().map(|(_, id)| {
                    library
                        .get(id)
                        .unwrap_or_else(|| panic!("{id} is not installed"))
                        .package
                        .clone()
                }));
                std::fs::write(
                    root.join("packages.json"),
                    serde_json::to_vec_pretty(&set).unwrap(),
                )
                .unwrap();
            }
            TurnedOn::InTheAddOnsScreen => {
                for (_, id) in &originals {
                    let mut library = Library::scan(&root).unwrap();
                    let plan = library.plan(id, true);
                    assert!(plan.allowed(), "{id}: {:?}", plan.refused);
                    library.apply(&plan).unwrap();
                }
            }
        }
        Self {
            _scratch: scratch,
            root,
            originals,
        }
    }

    /// What the game loads: each original, then its host rules right
    /// after it. Returns the rules ids.
    fn check_list(&self, how: TurnedOn) -> Vec<String> {
        let set = PackageSet::load_root(&self.root).unwrap();
        let ids: Vec<&str> = set.packages.iter().map(|p| p.id.as_str()).collect();
        let mut rules = Vec::new();
        for (_, id) in &self.originals {
            let at = ids
                .iter()
                .position(|p| p == id)
                .unwrap_or_else(|| panic!("{how:?}: {id} is not on: {ids:?}"));
            for (n, companion) in companions(&self.root, id).iter().enumerate() {
                assert_eq!(
                    ids.get(at + 1 + n),
                    Some(&companion.as_str()),
                    "{how:?}: {id}'s host rules {companion} do not load right after it: {ids:?}"
                );
                rules.push(companion.clone());
            }
        }
        rules
    }
}

fn copy_fixture(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_fixture(&entry.path(), &target);
        } else {
            assert!(
                kind.is_file(),
                "unexpected fixture entry {}",
                entry.path().display()
            );
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn bundled_originals_load_their_host_rules_however_they_were_turned_on() {
    for how in [TurnedOn::ByAnOldList, TurnedOn::InTheAddOnsScreen] {
        let game = Game::new(how);
        let rules = game.check_list(how);
        for name in [HOOKSHOT, ROPE, FILL_CAN] {
            assert!(
                rules.contains(&format!("{name}-rules")),
                "{name} has host rules: {rules:?}"
            );
        }
        // In the Add-Ons screen's library each is part of its original: no
        // switch of its own, on and off with it.
        let library = Library::scan(&game.root).unwrap();
        for (_, id) in &game.originals {
            for rules in companions(&game.root, id) {
                assert_eq!(library.companion_of(&rules), Some(id.as_str()));
                for on in [false, true] {
                    let plan = library.plan(&rules, on);
                    assert!(
                        !plan.allowed(),
                        "{how:?}: {rules} can be turned {} by itself",
                        if on { "on" } else { "off" }
                    );
                }
                assert!(
                    library.plan(id, false).also.contains(&rules),
                    "{how:?}: turning {id} off leaves {rules} on"
                );
            }
        }
        // The host loads every one of them.
        let host = dedicated::load(
            &game.root,
            bri_world::World::new("Bundled".into(), MAP.into(), vec![[1.0; 4]; 4]),
        )
        .unwrap_or_else(|e| panic!("{how:?}: {e:#}"));
        let loaded: Vec<&str> = host
            .environment
            .packages
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        for id in &rules {
            assert!(
                loaded.contains(&id.as_str()),
                "{how:?}: the host did not load {id}: {loaded:?}"
            );
        }
        assert!(
            host.session.package_diagnostics().is_empty(),
            "{how:?}: {:?}",
            host.session.package_diagnostics()
        );
    }
}

/// Over loopback QUIC, in a game hosted from the folder an old list turned
/// the originals on in: the Hookshot pulls its shooter, the Grapple Rope
/// holds its holder on the rope, and `/fillcan` gives the Fill Can, which
/// fills a brick with the colour picked. Each works only when its host
/// rules run.
#[test]
fn bundled_originals_work_for_a_client_in_a_hosted_game() -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(played(Game::new(TurnedOn::ByAnOldList)))
}

async fn played(game: Game) -> Result<()> {
    let root = &game.root;
    let set = PackageSet::load_root(root)?;
    let host = dedicated::load(
        root,
        bri_world::World::new("Bundled".into(), MAP.into(), vec![[1.0; 4]; 4]),
    )?;
    let mut session = host.session;
    let mut loadout = ToolInventory::default();
    for (slot, id) in [HOOKSHOT, ROPE].into_iter().enumerate() {
        loadout.slots[slot] = Some(item_of(root, id));
    }
    loadout.slots[WRENCH_SLOT] = Some(WRENCH.into());
    session.set_spawn_loadout(loadout)?;
    let shelf = bri_net::packages::PackageShelf::new(root, &set, &host.environment)?;
    let server = server::start(
        session,
        server::ServerOptions {
            bind: "127.0.0.1:0".parse()?,
            environment: host.environment.clone(),
            spawn_points: host.spawn_points.clone(),
            certificate: None,
            map_loader: Some(host.setup.clone()),
            packages: Some(std::sync::Arc::new(shelf)),
        },
    )?;
    let mut client = Client::connect(
        server.address,
        &server.certificate,
        "Player".into(),
        host.environment.client_packages(),
        None,
    )
    .await?;
    let mut result = play(&mut client).await.context("bundled tool gameplay");
    if result.is_ok() {
        result = wrench_an_add_on_brick(&mut client, root, &set)
            .await
            .context("bundled brick wrench");
    }
    if result.is_ok() {
        result = a_hole_brick_brings_its_bot(&mut client, root, &set)
            .await
            .context("bundled bot hole");
    }
    client.close();
    let stopped = tokio::time::timeout(Duration::from_secs(30), server.stop())
        .await
        .context("timed out stopping bundled Add-On server")?;
    result?;
    stopped?;
    Ok(())
}

struct Player<'a> {
    client: &'a mut Client,
    moves: u64,
}

impl Player<'_> {
    fn me(&self) -> Option<PlayerState> {
        self.client
            .replica
            .poses
            .get(&self.client.owner)
            .map(|p| p.player.clone())
    }
    fn feet(&self) -> Vec3 {
        Vec3::from(self.me().expect("in the game").feet)
    }
    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Result<()> {
        let waited = tokio::time::timeout(Duration::from_secs(15), async {
            while !done(self) {
                if let ClientEvent::Notice(notice) = self.client.receive().await? {
                    println!("notice: {notice:?}");
                }
            }
            Result::<()>::Ok(())
        })
        .await;
        waited.with_context(|| format!("timed out waiting for {what}"))?
    }
    async fn command(&mut self, command: Command) -> Result<Reply> {
        self.client.command(command).await
    }
    /// Face `yaw`, `pitch` (radians) until the host has the look.
    async fn look(&mut self, yaw: f32, pitch: f32) -> Result<()> {
        self.moves += 1;
        let sequence = self.moves;
        self.client.movement(
            sequence,
            &[MoveInput {
                yaw,
                pitch,
                ..Default::default()
            }],
            None,
            None,
        )?;
        self.until("the look", |p| {
            p.client
                .replica
                .poses
                .get(&p.client.owner)
                .is_some_and(|pose| pose.acknowledged_input >= sequence)
        })
        .await
    }
    /// Hold the tool in `slot`, ready to use, standing.
    async fn equip(&mut self, slot: usize) -> Result<()> {
        self.command(Command::EquipTool { slot: Some(slot) })
            .await?;
        self.ready().await
    }
    /// The item in hand ready to use, standing.
    async fn ready(&mut self) -> Result<()> {
        let owner = self.client.owner;
        self.until("the tool ready", |p| {
            p.me().is_some_and(|m| m.grounded)
                && p.client
                    .replica
                    .weapons
                    .images
                    .get(&owner)
                    .is_some_and(|images| images.iter().any(|i| i.state == "Ready"))
        })
        .await
    }
    /// Walk with `forward` (-1 backs away) facing `yaw`, `pitch`, sending
    /// one input a tick as a client does, for `time`.
    async fn walk(&mut self, yaw: f32, pitch: f32, forward: f32, time: Duration) -> Result<()> {
        let end = tokio::time::Instant::now() + time;
        let mut tick = tokio::time::interval(Duration::from_millis(32));
        while tokio::time::Instant::now() < end {
            tick.tick().await;
            self.moves += 1;
            self.client.movement(
                self.moves,
                &[MoveInput {
                    yaw,
                    pitch,
                    forward,
                    ..Default::default()
                }],
                None,
                None,
            )?;
            while self.client.queued() > 0 {
                self.client.receive().await?;
            }
        }
        let sequence = self.moves;
        self.until("the walk", |p| {
            p.client
                .replica
                .poses
                .get(&p.client.owner)
                .is_some_and(|pose| pose.acknowledged_input >= sequence)
        })
        .await
    }
    async fn click(&mut self) -> Result<()> {
        for down in [true, false] {
            self.command(Command::WeaponTrigger { down }).await?;
        }
        Ok(())
    }
}

async fn play(client: &mut Client) -> Result<()> {
    let mut p = Player { client, moves: 0 };
    p.until("standing in the game", |p| {
        p.me().is_some_and(|m| m.grounded)
    })
    .await?;

    // The Hookshot, aimed at the floor ahead, pulls its shooter there.
    p.equip(0).await?;
    let start = p.feet();
    p.look(0.0, -0.25).await?;
    p.click().await?;
    p.until("the Hookshot to pull its shooter", |p| {
        let moved = p.feet() - start;
        Vec3::new(moved.x, 0.0, moved.z).length() > 3.0
    })
    .await?;

    // The Grapple Rope catches at the struck spot. Slack permits travel
    // before it is taut, so check its actual span rather than comparing
    // total travel to an arbitrary fraction of the unroped walk.
    p.equip(1).await?;
    p.look(0.0, -0.25).await?;
    p.command(Command::WeaponTrigger { down: true }).await?;
    p.until("the Grapple Rope to catch", |p| {
        p.me().is_some_and(|m| m.tether.is_some())
    })
    .await?;
    let rope = p.me().unwrap().tether.unwrap();
    p.walk(0.0, -0.25, 0.0, Duration::from_millis(1500)).await?;
    p.walk(PI, 0.0, 1.0, Duration::from_secs(2)).await?;
    let held = p.me().unwrap().tether.expect("still roped while held");
    assert_eq!(
        held.anchor, rope.anchor,
        "the rope stays at the struck spot"
    );
    assert_eq!(held.length, rope.length, "it neither reels in nor out");
    let span = |feet| {
        bri_sim::player::Tether::grip(feet, &PlayerTuning::default())
            .distance(Vec3::from(rope.anchor))
    };
    assert!(
        span(p.feet()) <= rope.length + 0.6,
        "the Grapple Rope did not leash its holder: span {}, length {}",
        span(p.feet()),
        rope.length
    );
    p.command(Command::WeaponTrigger { down: false }).await?;

    // Let go, the same walk carries them beyond that rope's reach.
    p.until("release and landing", |p| {
        p.me().is_some_and(|m| m.tether.is_none() && m.grounded)
    })
    .await?;
    p.walk(PI, 0.0, 1.0, Duration::from_secs(2)).await?;
    assert!(
        span(p.feet()) > rope.length + 1.0,
        "the released holder stayed leashed: span {}, length {}",
        span(p.feet()),
        rope.length
    );

    // The Fill Can fills a brick planted ahead of it.
    p.until("standing again", |p| p.me().is_some_and(|m| m.grounded))
        .await?;
    let feet = p.feet();
    // On the stud and plate grid, its bottom at the floor's grid line.
    let at = Vec3::new(
        (feet.x * 2.0).round() / 2.0,
        (feet.y / 0.2).floor() * 0.2 + 0.3,
        ((feet.z - 3.0) * 2.0).round() / 2.0,
    );
    const PAINTED: u8 = 3;
    let brick = match p
        .command(Command::Plant {
            definition: bri_net::testing::MENU_BRICKS[2].0.into(),
            position: at.to_array(),
            quarter_turns: 0,
            color: PAINTED,
        })
        .await?
    {
        Reply::Planted(id) => id,
        other => bail!("expected a plant, got {other:?}"),
    };
    // `/fillcan` (its host rules) puts it in hand; picking a colour keeps
    // it there with that colour.
    const COLOR: u8 = 1;
    p.command(Command::EquipTool { slot: None }).await?;
    let reply = p
        .command(Command::Package(PackageCommand {
            package: format!("{FILL_CAN}-rules"),
            command: "fillcan".into(),
            args: vec![],
        }))
        .await?;
    anyhow::ensure!(reply == Reply::Accepted, "/fillcan: {reply:?}");
    p.command(Command::UseSprayCan { color: COLOR }).await?;
    let owner = p.client.owner;
    p.until("the Fill Can in hand", |p| {
        p.client
            .replica
            .weapons
            .images
            .get(&owner)
            .is_some_and(|images| {
                images
                    .iter()
                    .any(|i| i.image.starts_with(FILL_CAN) && i.state == "Ready")
            })
    })
    .await?;
    let me = p.me().unwrap();
    let flat = at - Vec3::from(me.feet);
    let yaw = flat.x.atan2(-flat.z);
    let eye = PlayerState { yaw, ..me }.eye(&PlayerTuning::default());
    let d = at - eye;
    p.look(yaw, d.y.atan2(Vec3::new(d.x, 0.0, d.z).length()))
        .await?;
    p.click().await?;
    p.until("the Fill Can to fill the brick", |p| {
        p.client
            .replica
            .world
            .bricks
            .get(&brick)
            .is_some_and(|b| b.color == COLOR)
    })
    .await?;
    Ok(())
}

/// The first brick an installed original adds to the brick menu, and the
/// brick catalog the player's game reads: the base game's, then each
/// Add-On's, as the wrench window does.
fn add_on_brick(
    root: &Path,
    set: &PackageSet,
) -> Result<(
    String,
    bri_content::brick::Brick,
    bri_content::brick::Catalog,
)> {
    let extras = bri_net::content_identity::brick_catalog_providers(root, set)?;
    let base = set.role_dir(root, "brick_catalog")?;
    let catalog = bri_sim::definitions::catalog_with(&base, &extras)?;
    let mut ids = Vec::new();
    for (_, dir) in &extras {
        let own: bri_content::brick::Catalog =
            serde_json::from_value(read(&dir.join("stock-catalog.json")))?;
        ids.extend(
            own.bricks
                .into_iter()
                .filter(|b| b.selectable())
                .map(|b| b.id),
        );
    }
    let id = ids
        .into_iter()
        .next()
        .context("no bundled original adds a brick to test the wrench on")?;
    let definitions = bri_sim::definitions::Definitions::load_with(
        &base,
        &set.role_dir(root, "geometry")?,
        &extras,
    )?;
    let mesh = definitions.entries[&id].mesh.clone();
    Ok((id, mesh, catalog))
}

/// Max, b5d99c948: the wrench said "Inspected brick definition is
/// unavailable" on every Add-On brick (Portals, Trench dirt), so none could
/// be named or set up. Here a player plants an original's brick, swings the
/// wrench at it, and the brick it opens is one the wrench window knows;
/// naming it there reaches every player.
async fn wrench_an_add_on_brick(client: &mut Client, root: &Path, set: &PackageSet) -> Result<()> {
    let (definition, mesh, catalog) = add_on_brick(root, set)?;
    let mut p = Player {
        client,
        moves: 1000,
    };
    p.until("standing", |p| p.me().is_some_and(|m| m.grounded))
        .await?;
    let feet = p.feet();
    // Its lowest corner on the stud and plate grid, at the floor.
    let [w, d] = mesh.footprint_studs.map(|v| v as f32);
    let at = Vec3::new(
        ((feet.x + 3.0) * 2.0).round() / 2.0 + w * 0.25,
        (feet.y / 0.2).floor() * 0.2 + mesh.height_plates as f32 * 0.1,
        ((feet.z + 3.0) * 2.0).round() / 2.0 + d * 0.25,
    );
    let brick = match p
        .command(Command::Plant {
            definition: definition.clone(),
            position: at.to_array(),
            quarter_turns: 0,
            color: 0,
        })
        .await?
    {
        Reply::Planted(id) => id,
        other => bail!("expected a plant of {definition}, got {other:?}"),
    };
    p.equip(WRENCH_SLOT).await?;
    let me = p.me().unwrap();
    let flat = at - Vec3::from(me.feet);
    let yaw = flat.x.atan2(-flat.z);
    let eye = PlayerState { yaw, ..me }.eye(&PlayerTuning::default());
    let d = at - eye;
    p.look(yaw, d.y.atan2(Vec3::new(d.x, 0.0, d.z).length()))
        .await?;
    p.click().await?;
    let opened = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let ClientEvent::Notice(Notice::Inspected {
                brick_id,
                brick,
                mode: InspectMode::Wrench,
            }) = p.client.receive().await?
            {
                return Result::<_>::Ok((brick_id, brick));
            }
        }
    })
    .await
    .context("timed out waiting for the wrench to open the brick")??;
    anyhow::ensure!(
        opened.0 == brick,
        "the wrench opened {} not {brick}",
        opened.0
    );
    let ContentRef::Resolved(opened_definition) = &opened.1.definition else {
        bail!("the wrench opened an unresolved brick")
    };
    anyhow::ensure!(
        catalog.bricks.iter().any(|b| &b.id == opened_definition),
        "the wrench window does not know {opened_definition}"
    );
    let reply = p
        .command(Command::Tool(ToolAction::SetWrench {
            brick,
            properties: WrenchProperties {
                name: Some("paired".into()),
                raycast: true,
                colliding: true,
                visible: true,
                ..Default::default()
            },
        }))
        .await?;
    anyhow::ensure!(reply == Reply::Accepted, "wrench: {reply:?}");
    p.until("the wrenched name", |p| {
        p.client
            .replica
            .world
            .bricks
            .get(&brick)
            .is_some_and(|b| b.name.as_deref() == Some("paired"))
    })
    .await
}

/// A bundled hole brick (the Zombie Hole) planted in the game brings its
/// bot, named as its kind, with nothing chosen in a wrench.
async fn a_hole_brick_brings_its_bot(
    client: &mut Client,
    root: &Path,
    set: &PackageSet,
) -> Result<()> {
    let extras = bri_net::content_identity::brick_catalog_providers(root, set)?;
    let mut hole = None;
    for (_, dir) in &extras {
        let own: bri_content::brick::Catalog =
            serde_json::from_value(read(&dir.join("stock-catalog.json")))?;
        hole = hole.or(own.bricks.into_iter().find(|b| b.bot.is_some()));
    }
    let Some(hole) = hole else {
        bail!("no bundled original adds a hole brick")
    };
    let kind = hole.bot.clone().unwrap();
    let name = std::fs::read_dir(root.join("addons"))?
        .flatten()
        .map(|e| e.path().join("assets/bots.json"))
        .filter(|p| p.is_file())
        .flat_map(|p| read(&p)["bots"].as_array().cloned().unwrap_or_default())
        .find(|k| k["id"] == kind.as_str())
        .and_then(|k| k["name"].as_str().map(str::to_owned))
        .with_context(|| format!("no installed bots.json has {kind}"))?;
    let definitions = bri_sim::definitions::Definitions::load_with(
        &set.role_dir(root, "brick_catalog")?,
        &set.role_dir(root, "geometry")?,
        &extras,
    )?;
    let mesh = &definitions.entries[&hole.id].mesh;
    let mut p = Player {
        client,
        moves: 2000,
    };
    let feet = p.feet();
    let [w, d] = mesh.footprint_studs.map(|v| v as f32);
    let at = Vec3::new(
        ((feet.x - 6.0) * 2.0).round() / 2.0 + w * 0.25,
        (feet.y / 0.2).floor() * 0.2 + mesh.height_plates as f32 * 0.1,
        ((feet.z - 6.0) * 2.0).round() / 2.0 + d * 0.25,
    );
    match p
        .command(Command::Plant {
            definition: hole.id.clone(),
            position: at.to_array(),
            quarter_turns: 0,
            color: 0,
        })
        .await?
    {
        Reply::Planted(_) => {}
        other => bail!("expected a plant of {}, got {other:?}", hole.id),
    }
    p.until(&format!("{name} from its hole"), |p| {
        p.client.replica.names.values().any(|n| *n == name)
    })
    .await
}

/// Each port's `entry.json`, as the importer finds them.
fn port_entries(repo: &Path) -> Vec<PathBuf> {
    let mut out: Vec<_> = std::fs::read_dir(repo.join("crates/addon-import/ports"))
        .unwrap()
        .flatten()
        .map(|e| e.path().join("entry.json"))
        .filter(|p| p.is_file())
        .collect();
    out.sort();
    out
}

/// Copy every port's `entry.json` into a checkout at `root`.
fn copy_port_entries(repo: &Path, root: &Path) {
    for entry in port_entries(repo) {
        let to = root.join(entry.strip_prefix(repo).unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&entry, to).unwrap();
    }
}
