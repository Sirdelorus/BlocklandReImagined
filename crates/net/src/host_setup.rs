//! How a host sets up the session for each map it plays: the one recipe
//! Start Game, Change Map and the dedicated server share, so no host path
//! can leave out content (the Blockhead Bot's kinds, the Add-On scripts) that
//! another path installs.
use anyhow::{Context, Result};
use bri_package_runtime::Catalog;
use bri_sim::{
    bot_kind::BotKind,
    map::Breakable,
    session::{CopyStore, MapListing, PackageSave, Session, ToolCatalog},
    simulation::Simulation,
    tutorial::TutorialMap,
};
use glam::Vec3;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

/// The content every session of a host is built from, whatever the map.
/// Every field is required: a new kind of content is added here once and
/// the compiler then asks every host for it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionContent {
    pub animation_assets: bri_sim::session::AnimationAssets,
    pub body_pose_bindings: bri_sim::session::BodyPoseBindings,
    pub tool_catalog: ToolCatalog,
    pub weapon_pack: bri_weapons::Pack,
    pub item_bounds: BTreeMap<String, bri_weapons::ItemBounds>,
    pub avatar_catalog: bri_content::avatar::Package,
    /// The Blockhead's mount points (`mountObject`), from its rig.
    pub body_mounts: Vec<bri_sim::archetype::MountPoint>,
    /// The Blockhead's hand nodes in its aim pose (`shape_grips`), so its
    /// shots leave the muzzle in its hand.
    pub body_grips: BTreeMap<String, [f32; 16]>,
    /// Each Add-On player model's hand nodes in its aim pose, by model
    /// (`content_identity::package_body_grips`), so an imported body's shots
    /// leave the muzzle in its hand too.
    pub package_body_grips: BTreeMap<(String, bool), BTreeMap<String, [f32; 16]>>,
    /// Each image's muzzle in the frame of the hand holding it
    /// (`bri_weapons::muzzle::barrel`).
    pub image_barrels: BTreeMap<String, [f32; 3]>,
    pub vehicle_pack: bri_vehicles::Pack,
    pub bot_kinds: Vec<BotKind>,
    pub event_catalog: bri_events::Catalog,
    pub event_sounds: Vec<String>,
}

/// The Blockhead's model id (`m.dts`).
pub const BLOCKHEAD_MODEL: &str = "v20.shape.m";

/// One map loaded for play: its simulation and the rules its scene brings.
pub struct MapSession {
    pub simulation: Simulation,
    pub spawn_points: Vec<Vec3>,
    pub breakables: Vec<Breakable>,
    pub teleporters: Vec<bri_content::scene::Teleporter>,
    /// Named boxes rules look up by point.
    pub volumes: Vec<bri_content::scene::Volume>,
    /// The map's keyed movers (doors).
    pub movers: Vec<bri_sim::map::MapMover>,
    pub tutorial: Option<TutorialMap>,
}

/// Loads the map with the given id (its native bundle) for a new session.
pub type LoadMap = Arc<dyn Fn(&str) -> Result<MapSession> + Send + Sync>;

/// What a hosted game runs: the packages, the map players see chosen, the
/// base map it stands on and the key its package state is saved under.
#[derive(Debug)]
pub struct Hosted {
    pub catalog: Option<Arc<Catalog>>,
    pub map: String,
    pub base_map: String,
    pub save_key: String,
}

/// An Add-On's `map` content (`<package>:map/<name>`): played like a base
/// map, its files found by the map catalog when it loads.
fn is_add_on_map(map: &str) -> bool {
    map.split_once(':')
        .is_some_and(|(_, rest)| rest.starts_with("map/"))
}

/// Resolve Start Game's choice of `map` and game `mode` (None: Custom).
/// Custom on a package world runs every enabled Add-On except those needing
/// another world; Custom on a base map runs the enabled Add-Ons that need
/// no package world and belong to no game mode (the Duplicator, say), as
/// v20 ran its enabled Add-Ons in every game. A mode runs its own Add-Ons,
/// on its own map when it names one.
pub fn hosted(server: Option<&Arc<Catalog>>, map: &str, mode: Option<&str>) -> Result<Hosted> {
    let problems = |p: Vec<bri_package::diag::Diagnostic>| {
        anyhow::anyhow!(
            p.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    let (catalog, map, save_key) = match (server, mode) {
        (None, Some(mode)) => anyhow::bail!("The game mode {mode} is not turned on in Add-Ons"),
        (None, None) => (None, map.to_owned(), map.to_owned()),
        (Some(server), Some(mode)) => {
            let def = server
                .modes()
                .find(|(id, _)| id.as_str() == mode)
                .map(|(_, m)| m.clone())
                .with_context(|| format!("The game mode {mode} is not turned on in Add-Ons"))?;
            let catalog = server.for_mode(mode).map_err(problems)?;
            let map = def.map.clone().unwrap_or_else(|| map.to_owned());
            if let Some((_, world, _)) = catalog.world() {
                anyhow::ensure!(*world == map, "{} plays on its own world", def.name);
            } else {
                anyhow::ensure!(
                    !map.contains(':') || is_add_on_map(&map),
                    "{} does not bring that world; pick a map",
                    def.name
                );
            }
            let key = format!("{mode}-{map}");
            (Some(catalog), map, key)
        }
        (Some(server), None) if server.packages.values().any(|p| p.worlds.contains_key(map)) => (
            Some(server.for_world(map).map_err(problems)?),
            map.to_owned(),
            map.to_owned(),
        ),
        (Some(_), None) if map.contains(':') && !is_add_on_map(map) => {
            anyhow::bail!("No Add-On that is turned on provides {map}")
        }
        (Some(server), None) => (
            Some(server.for_base_map().map_err(problems)?),
            map.to_owned(),
            map.to_owned(),
        ),
    };
    // Nothing to run: host the plain base game. A chosen mode always runs:
    // its mini-game, bodies and loadout need no rules (the Playground's).
    // So do bodies alone: an imported player type, or an Add-On changing
    // v20's (`adjusts`), means nothing unless the session installs it.
    let catalog = catalog.filter(|c| {
        mode.is_some()
            || c.world().is_some()
            || c.behaviours().next().is_some()
            || c.archetypes().next().is_some()
    });
    let base_map = catalog
        .as_ref()
        .and_then(|c| c.world().map(|(_, _, w)| w.environment.clone()))
        .unwrap_or_else(|| map.clone());
    Ok(Hosted {
        catalog: catalog.map(Arc::new),
        map,
        base_map,
        save_key,
    })
}

/// The host's Add-On choice, applied to every map it plays.
#[derive(Clone)]
pub struct HostedAddOns {
    /// Every server-side package the host runs.
    pub server: Arc<Catalog>,
    /// Start Game's game mode; None is Custom.
    pub mode: Option<String>,
    /// Where each map's package state is kept between games; None keeps
    /// nothing.
    pub saves: Option<PathBuf>,
}

impl HostedAddOns {
    fn save_path(&self, save_key: &str) -> Option<PathBuf> {
        self.saves
            .as_ref()
            .map(|dir| dir.join(format!("{}.save.json", save_key.replace([':', '/'], "-"))))
    }
}

/// Everything a host installs in each map's session.
#[derive(Clone)]
pub struct HostSetup {
    /// v20 `$Server::LAN`: single-player and LAN hosts keep the looser
    /// brick-damage rule; internet hosts use miniGameCanDamage.
    pub lan: bool,
    pub content: SessionContent,
    /// Admin Change Map choices; empty offers none.
    pub maps: Vec<MapListing>,
    /// Start Game's Advanced Config (v20's `$Pref::Server::*`).
    pub settings: Option<bri_admin::ServerSettings>,
    /// Administrator and super administrator passwords.
    pub passwords: Option<(bri_admin::Secret, bri_admin::Secret)>,
    pub add_ons: Option<HostedAddOns>,
    /// Loads another map for Change Map; None cannot change maps.
    pub load_map: Option<LoadMap>,
    /// Where duplicators' saved copies are kept; None keeps none.
    pub copies: Option<Arc<dyn CopyStore>>,
    /// Where Add-Ons' rules keep data between games and restarts
    /// (`set_host_data`); None keeps it only while the host runs.
    pub addon_data: Option<Arc<dyn bri_sim::session::AddOnData>>,
    /// The game version players are told (the New Duplicator's
    /// `/DupVersion`); None leaves the session's own.
    pub game_version: Option<String>,
    /// Where `/botreload` reads bot kinds again and the user's bot dial
    /// overrides are kept (`/botset`, `/botsave`); applied as each session
    /// starts. None: the shipped kinds only.
    pub bot_tuning: Option<bri_sim::session::BotTuning>,
    /// The override dials each session starts with, in place of reading
    /// `bot_tuning`'s file: a replay's, as its recording started. None
    /// reads the file.
    pub bot_overrides: Option<bri_sim::bot_kind::tuning::Overrides>,
    /// Where Add-On rules' `load_world_save` reads saved builds from (the
    /// host's content root); None leaves them unable to load any.
    pub world_saves: Option<std::path::PathBuf>,
}

impl HostSetup {
    /// What runs when `map` (a base map or a package world) is played.
    pub fn hosted(&self, map: &str) -> Result<Hosted> {
        match &self.add_ons {
            Some(add_ons) => hosted(Some(&add_ons.server), map, add_ons.mode.as_deref()),
            None => hosted(None, map, None),
        }
    }

    /// The session for `map` (resolved by [`Self::hosted`]) on its loaded
    /// base map, with everything this host runs: content, rules, Add-On
    /// scripts and their saved state. Also the spawn points: a package world
    /// generates its own ground.
    pub fn session(&self, hosted: &Hosted, map: MapSession) -> Result<(Session, Vec<Vec3>)> {
        let save = self.package_save(hosted)?;
        self.session_with(hosted, map, save.as_deref())
    }

    /// The Add-On state kept for `hosted`'s map from the last game on it
    /// (the encoded [`PackageSave`]), if it runs Add-Ons and one was kept.
    pub fn package_save(&self, hosted: &Hosted) -> Result<Option<Vec<u8>>> {
        if hosted.catalog.is_none() {
            return Ok(None);
        }
        let path = self
            .add_ons
            .as_ref()
            .and_then(|a| a.save_path(&hosted.save_key));
        Ok(path.and_then(|path| std::fs::read(path).ok()))
    }

    /// [`Self::session`] with the Add-On state `save` (see
    /// [`Self::package_save`]) instead of reading it.
    pub fn session_with(
        &self,
        hosted: &Hosted,
        map: MapSession,
        save: Option<&[u8]>,
    ) -> Result<(Session, Vec<Vec3>)> {
        let content = &self.content;
        let mut session = Session::new(map.simulation);
        session.set_lan_host(self.lan);
        if let Some(root) = &self.world_saves {
            session.set_world_save_root(root.clone());
        }
        session.set_tool_catalog(content.tool_catalog.clone())?;
        session.set_weapon_pack(content.weapon_pack.clone())?;
        session.set_item_bounds(content.item_bounds.clone())?;
        session.set_avatar_catalog(content.avatar_catalog.clone())?;
        session.set_body_mount_points(BLOCKHEAD_MODEL, content.body_mounts.clone())?;
        session.set_body_grips(BLOCKHEAD_MODEL, content.body_grips.clone())?;
        for ((model, preserve), grips) in &content.package_body_grips {
            if let Err(error) = session.set_body_grips_policy(model, *preserve, grips.clone()) {
                bri_console::warn(format!("{model}: {error:#}; its shots leave the eye"));
            }
        }
        session.set_image_barrels(content.image_barrels.clone())?;
        session.set_vehicle_pack(
            content.vehicle_pack.clone(),
            playable_bot_kinds(&content.bot_kinds, &session, hosted.catalog.as_deref()),
        )?;
        if let Some(tuning) = &self.bot_tuning {
            // `/botreload` reads every enabled Add-On's bots again: keep
            // the ones this game can run, as above.
            let mut tuning = tuning.clone();
            if let Some(reload) = tuning.reload.take() {
                let archetypes = session.archetypes().clone();
                let catalog = hosted.catalog.clone();
                tuning.reload = Some(Arc::new(move || {
                    Ok(playable_with(&reload()?, &archetypes, catalog.as_deref()))
                }));
            }
            let problems = match &self.bot_overrides {
                Some(overrides) => session.set_bot_tuning_with(tuning, overrides.clone())?,
                None => session.set_bot_tuning(tuning)?,
            };
            for problem in problems {
                bri_console::warn(format!("Bot override left out: {problem}"));
            }
        }
        session.set_event_catalog(content.event_catalog.clone(), content.event_sounds.clone())?;
        session.set_spawn_points(map.spawn_points.clone())?;
        session.set_breakables(map.breakables)?;
        session.set_teleporters(map.teleporters)?;
        session.set_volumes(map.volumes)?;
        session.set_map_movers(map.movers)?;
        session.set_map_list(self.maps.clone())?;
        if let Some(copies) = &self.copies {
            session.set_copy_store(copies.clone());
        }
        if let Some(data) = &self.addon_data {
            session.set_addon_data(data.clone());
        }
        session.set_map_id(hosted.map.clone());
        if let Some(version) = &self.game_version {
            session.set_game_version(version.clone());
        }
        if let Some(tutorial) = map.tutorial {
            session.set_tutorial(tutorial)?;
        }
        if let Some(settings) = &self.settings {
            session.set_server_settings(settings.clone())?;
        }
        if let Some((admin, super_admin)) = &self.passwords {
            session.set_admin_passwords(admin.clone(), super_admin.clone())?;
        }
        let mut spawn_points = map.spawn_points;
        if let Some(catalog) = &hosted.catalog {
            let save = save.map(PackageSave::decode).transpose()?;
            let world = catalog.world().is_some();
            let generated = session.install_packages(catalog.clone(), save)?;
            if world {
                anyhow::ensure!(
                    !generated.is_empty(),
                    "The package world generated no ground to stand on"
                );
                spawn_points = generated;
            }
        }
        if let Some(add_ons) = &self.add_ons {
            session.set_absent_bodies(absent_bodies(
                &add_ons.server,
                add_ons.mode.as_deref(),
                &hosted.map,
            ));
        }
        session.set_body_pose_assets(
            content.animation_assets.clone(),
            content.body_pose_bindings.clone(),
        )?;
        Ok((session, spawn_points))
    }

    /// Keep the package state `session` ends with under its map's key, for
    /// the next game on that map.
    pub fn keep(&self, session: &Session) -> Result<()> {
        let (Some(add_ons), Some(save)) = (&self.add_ons, session.package_save()) else {
            return Ok(());
        };
        // A package world's provider is the map players chose; otherwise the
        // session stands on the chosen base map.
        let map = save.world.as_ref().map_or_else(
            || session.simulation().state().map_id.clone(),
            |w| w.provider.clone(),
        );
        let hosted = hosted(Some(&add_ons.server), &map, add_ons.mode.as_deref())?;
        let Some(path) = add_ons.save_path(&hosted.save_key) else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        bri_files::replace(&path, &save.encode()?)?;
        Ok(())
    }
}

impl HostSetup {
    /// The session for `map` (Change Map), set up with the Add-On state
    /// `save` (for a replay) or the one kept for it.
    pub fn load_map(
        &self,
        map: &str,
        save: Option<Option<&[u8]>>,
    ) -> Result<(Session, Option<Vec<u8>>)> {
        let load_map = self
            .load_map
            .as_ref()
            .context("This host cannot change maps")?;
        let hosted = self.hosted(map)?;
        let save = match save {
            Some(save) => save.map(<[u8]>::to_vec),
            None => self.package_save(&hosted)?,
        };
        let (session, _) =
            self.session_with(&hosted, load_map(&hosted.base_map)?, save.as_deref())?;
        Ok((session, save))
    }
}

impl crate::server::MapHost for HostSetup {
    fn load(&self, map: &str) -> Result<Session> {
        Ok(self.load_map(map, None)?.0)
    }
    fn load_with_save(&self, map: &str) -> Result<(Session, Option<Vec<u8>>)> {
        self.load_map(map, None)
    }
    fn outgoing(&self, session: &Session) {
        if let Err(error) = self.keep(session) {
            eprintln!("Could not save the Add-Ons' state: {error:#}");
        }
    }
}

/// The bodies of the host's enabled Add-Ons that a game of `mode` (None:
/// Custom) on `map` leaves out, each with why ([`Catalog::left_out`]).
pub fn absent_bodies(
    server: &Catalog,
    mode: Option<&str>,
    map: &str,
) -> Vec<bri_sim::session::AbsentBody> {
    server
        .left_out(mode, map)
        .into_iter()
        .flat_map(|(package, why)| {
            server.packages[&package]
                .archetypes
                .iter()
                .filter(|(_, def)| def.adjusts.is_none())
                .map(move |(id, def)| bri_sim::session::AbsentBody {
                    id: id.clone(),
                    name: def.name.clone(),
                    why: why.clone(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The bot kinds a game can run: each enabled Add-On's, less those whose
/// body neither the base game nor this game's Add-Ons provide. A game on a
/// base map leaves out the Add-Ons a game mode claims, the Stomper's body
/// with them when the Playground mode is on, and its bot goes too (said
/// once) rather than refusing to host.
pub fn playable_bot_kinds(
    kinds: &[BotKind],
    session: &Session,
    catalog: Option<&Catalog>,
) -> Vec<BotKind> {
    playable_with(kinds, session.archetypes(), catalog)
}
fn playable_with(
    kinds: &[BotKind],
    archetypes: &bri_sim::archetype::Archetypes,
    catalog: Option<&Catalog>,
) -> Vec<BotKind> {
    kinds
        .iter()
        .filter(|kind| {
            let Some(body) = kind.body.as_deref() else {
                return true;
            };
            let found = archetypes.find(body).is_some()
                || catalog.is_some_and(|c| c.archetypes().any(|(id, _)| id == body));
            if !found {
                bri_console::warn(format!(
                    "Bot {} left out: its body {body} belongs to an Add-On this game does not run \
                     (a game mode or map leaves it out) or is not installed",
                    kind.id
                ));
            }
            found
        })
        .cloned()
        .collect()
}
