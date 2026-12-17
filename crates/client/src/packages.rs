//! Client presentation of the server's mod packages: HUD panels filled from
//! replicated package state, their keys, and entity box models. All of it is
//! data from client-side packages; the client never runs package code.
use anyhow::{Context, Result};
use bri_console::Clamp;
use bri_net::protocol::PublicWorld;
use bri_package::diag::Diagnostic;
use bri_package_runtime::{Catalog, content};
use bri_render::scene::{GpuInstances, GpuScene, SceneRenderer, SceneTransform};
use bri_sim::session::{EntityInfo, PackageStateView};
use bri_ui::api::{PackageBind, PackageKey, PackagePanel, PanelAnchor};
use bri_world::{ContentRef, OwnerId};
use glam::{Mat4, Quat, Vec3};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// The client-side packages listed in the content root's `packages.json`.
/// Problems are reported, not fatal: the base game still runs.
pub fn load(root: &Path) -> (Option<Arc<Catalog>>, Vec<Diagnostic>) {
    load_side(root, false)
}
/// Every package a host would run, server-side ones included.
pub fn load_server(root: &Path) -> (Option<Arc<Catalog>>, Vec<Diagnostic>) {
    load_side(root, true)
}
fn load_side(root: &Path, server: bool) -> (Option<Arc<Catalog>>, Vec<Diagnostic>) {
    let set = match bri_package::packages::PackageSet::load_root(root) {
        Ok(set) => set,
        Err(error) => {
            return (
                None,
                vec![Diagnostic::error("set.read", format!("{error:#}"))],
            );
        }
    };
    load_set(root, &set, server)
}
/// Mod packages of `set` whose directories are under `root`, and the
/// problems of each Add-On left out (`crate::add_on_health::rules_problem`).
pub fn load_set(
    root: &Path,
    set: &bri_package::packages::PackageSet,
    server: bool,
) -> (Option<Arc<Catalog>>, Vec<Diagnostic>) {
    // One broken Add-On is left out (and reported) rather than turning off
    // every other Add-On's HUD, rules and modes.
    let (catalog, problems) = Catalog::load_skipping(root, set, server);
    if catalog.packages.is_empty() {
        (None, problems)
    } else {
        (Some(Arc::new(catalog)), problems)
    }
}

/// Turn `ids` on for the game being hosted without touching the saved
/// lists: every installed Add-On they name that `set` does not list yet,
/// appended after the list's own, sides following their manifests. The
/// Tutorial's lessons hand out content from Add-Ons a player may have
/// turned off (`bri_sim::tutorial::REQUIRED_ADD_ONS`); a lesson whose
/// Add-On stays off would soft-lock the walkthrough, and a game mode's
/// Add-Ons run the same way while the mode is chosen. An id the library
/// does not hold is reported, not forced — a host cannot turn on what is
/// not installed.
pub fn forced_rows(
    set: &mut bri_package::packages::PackageSet,
    root: &Path,
    ids: &[&str],
) -> Result<Vec<String>> {
    let library = bri_package::library::Library::scan(root)?;
    let mut added = Vec::new();
    let mut missing = Vec::new();
    for id in ids {
        if set.packages.iter().any(|p| p.id == *id) {
            continue;
        }
        match library.get(id) {
            Some(entry) => added.push(entry.package.clone()),
            None => missing.push((*id).to_string()),
        }
    }
    if !added.is_empty() {
        set.packages.extend(added);
        bri_package::library::follow_manifest_sides(root, set);
        bri_package::library::follow_companions(root, set);
    }
    Ok(missing)
}

fn rgba(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamped(0.0, 1.0) * 255.0).round() as u8)
}
fn show(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => "-".into(),
        Some(serde_json::Value::Bool(b)) => if *b { "yes" } else { "no" }.into(),
        Some(serde_json::Value::Number(n)) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => format!("{:.1}", n.as_f64().unwrap_or(0.0)),
        },
        Some(serde_json::Value::String(s)) => s.chars().take(24).collect(),
        Some(other) => other.to_string().chars().take(24).collect(),
    }
}
pub use bri_net::host_setup::{Hosted, hosted};
/// The map a mode names, as the catalog knows it. A mode may name a
/// vanilla map by its v20 mission id; hosting resolves those, so the mode
/// list resolves them the same way - Start Game matches map rows by the
/// catalog's id, and an unresolved row would grey out the mode's own map
/// and leave another selected. An id outside the catalog (a package
/// world's own) passes through unchanged.
fn mode_map(map: Option<&String>, maps: &bri_sim::map_catalog::MapCatalog) -> Option<String> {
    map.and_then(|map| maps.canonical_id(map))
        .map(str::to_owned)
        .or_else(|| map.cloned())
}
/// Start Game's game modes: every mode an enabled Add-On declares.
pub fn modes(
    server: Option<&Arc<Catalog>>,
    maps: &bri_sim::map_catalog::MapCatalog,
) -> Vec<bri_ui::api::GameModeInfo> {
    let Some(server) = server else {
        return Vec::new();
    };
    let mut out: Vec<_> = server
        .modes()
        .map(|(id, m)| bri_ui::api::GameModeInfo {
            id: id.clone(),
            name: m.name.clone(),
            description: m.description.clone(),
            map: mode_map(m.map.as_ref(), maps),
            // What hosting the mode would run, so the Add-Ons screen can
            // show those rows on and locked while the mode is chosen.
            add_ons: server.mode_add_ons(id),
        })
        .collect();
    out.sort_by_key(|m| m.name.to_ascii_lowercase());
    out
}
/// Start Game entries for the world providers a host can run, standing on
/// their environment map (whose preview they borrow).
pub fn world_maps(catalog: &Catalog, maps: &[bri_ui::api::MapInfo]) -> Vec<bri_ui::api::MapInfo> {
    catalog
        .packages
        .values()
        .flat_map(|p| p.worlds.iter().map(move |(id, w)| (p, id, w)))
        .filter_map(|(p, id, w)| {
            let base = maps.iter().find(|m| m.id == w.environment)?;
            Some(bri_ui::api::MapInfo {
                id: id.clone(),
                name: p.manifest.name.clone(),
                // Player-facing: "Add-On", never "package".
                description: format!(
                    "{} (Add-On {} {})",
                    p.manifest.description,
                    p.id(),
                    p.manifest.version
                ),
                preview: base.preview.clone(),
            })
        })
        .collect()
}

/// HUD panels and keys for `viewer`, values read from replicated state.
/// `held` is the image in the viewer's hand (`""` for none), for panels
/// that show only while holding something. `taken` says whether the base
/// game already binds a letter; such keys are dropped (the base game's
/// binds win).
/// The binds of the packages this server runs, for Options → Controls,
/// with each default key for this platform (`mac`).
pub fn binds(catalog: &Catalog, state: &PackageStateView, mac: bool) -> Vec<PackageBind> {
    let mut out: Vec<PackageBind> = Vec::new();
    for (_, binds) in catalog.binds() {
        for bind in &binds.binds {
            // Only a package the server runs takes the command; a screen
            // bind needs only its package loaded here.
            let running = if bind.screen.is_some() {
                catalog.packages.contains_key(&bind.package)
            } else {
                state.packages.contains_key(&bind.package)
            };
            if !running {
                continue;
            }
            // A screen bind goes by its screen, as no command of the
            // package can be named so.
            let name = bind
                .screen
                .as_ref()
                .map_or_else(|| bind.command.clone(), |s| format!("screen:{s}"));
            let command = bind
                .stock
                .clone()
                .unwrap_or_else(|| format!("package:{}:{}", bind.package, name));
            let layer = bind.layer.clone().unwrap_or_default();
            if out
                .iter()
                .any(|b| b.bind_command() == command && b.layer == layer)
            {
                continue;
            }
            out.push(PackageBind {
                division: binds.division.clone(),
                name: bind.name.clone(),
                package: bind.package.clone(),
                command: name,
                screen: bind.screen.clone(),
                key: if mac {
                    bind.mac_key.clone().or_else(|| bind.key.clone())
                } else {
                    bind.key.clone()
                },
                hold: bind.hold,
                alt_key: bind.alt_key.clone(),
                mouse: bind.mouse.clone(),
                layer,
                stock: bind.stock.clone(),
                profile: binds
                    .profile
                    .clone()
                    .filter(|p| p != bri_content::controls::DEFAULT_PROFILE)
                    .unwrap_or_default(),
            });
        }
    }
    out
}
/// The control profiles declared by files of binds whose package this
/// server runs, the first declaration of an id winning.
pub fn profiles(
    catalog: &Catalog,
    state: &PackageStateView,
) -> Vec<bri_content::controls::ProfileDef> {
    let mut out: Vec<bri_content::controls::ProfileDef> = Vec::new();
    for (_, binds) in catalog.binds() {
        if !binds
            .binds
            .iter()
            .any(|b| state.packages.contains_key(&b.package))
        {
            continue;
        }
        for profile in &binds.profiles {
            if !out.iter().any(|p| p.id == profile.id) {
                out.push(profile.clone());
            }
        }
    }
    out
}
/// What each control profile leaves out of Blockland's Controls list,
/// from declarations the game already makes: a `building` HUD claim that
/// applies to the profile's bodies whatever they hold or ride, and bodies
/// that cannot jet (`can_jet`, `None` for a body this session lacks).
pub fn profile_hides(
    catalog: &Catalog,
    state: &PackageStateView,
    profiles: &[bri_content::controls::ProfileDef],
    can_jet: impl Fn(&str) -> Option<bool>,
) -> BTreeMap<String, bri_ui::profiles::Hides> {
    use bri_content::hud::Region;
    let claims: Vec<&bri_content::hud::Layout> = catalog
        .hud_regions()
        .filter(|(package, ..)| state.packages.contains_key(*package))
        .map(|(.., layout)| layout)
        .filter(|l| l.region == Region::Building)
        .filter(|l| {
            let w = &l.when;
            !w.body.is_empty()
                && w.holding.is_empty()
                && w.vehicle.is_empty()
                && w.seat.is_empty()
                && w.minigame.is_none()
        })
        .collect();
    profiles
        .iter()
        .map(|p| {
            let building = claims.iter().any(|l| {
                l.when
                    .body
                    .iter()
                    .any(|b| p.player_types.iter().any(|t| t.eq_ignore_ascii_case(b)))
            });
            let jets: Vec<bool> = p.player_types.iter().filter_map(|t| can_jet(t)).collect();
            let jet = !jets.is_empty() && jets.iter().all(|j| !j);
            (p.id.clone(), bri_ui::profiles::Hides { building, jet })
        })
        .collect()
}
/// The help pages of the packages this server runs, for the Help dialog.
pub fn help(catalog: &Catalog, state: &PackageStateView) -> Vec<bri_ui::api::AddOnHelpPage> {
    let mut out = Vec::new();
    for (id, pages) in catalog.help() {
        if !state.packages.contains_key(id) {
            continue;
        }
        for page in &pages.pages {
            out.push(bri_ui::api::AddOnHelpPage {
                package: id.clone(),
                name: page.title.clone(),
                text: page.text.clone(),
                welcome: page.welcome,
            });
        }
    }
    out
}
pub fn panels(
    catalog: &Catalog,
    state: &PackageStateView,
    viewer: OwnerId,
    held: &str,
    taken: impl Fn(char) -> bool,
) -> (Vec<PackagePanel>, Vec<PackageKey>) {
    let mut panels = Vec::new();
    let mut keys = Vec::new();
    for (_, hud) in catalog.huds() {
        if !hud.shows_holding(held) {
            continue;
        }
        // A panel shows the state and commands of server packages; a server
        // not running one of them (another map, the Add-On turned off) has
        // nothing for it, so the panel stays hidden. The server names every
        // package it runs in its state, even while empty.
        let serves = |package: &str| state.packages.contains_key(package);
        let binds = hud
            .rows
            .iter()
            .filter_map(|row| content::Binding::parse(&row.bind));
        if !binds.map(|b| b.package).all(|p| serves(&p))
            || !hud.keys.iter().all(|k| serves(&k.package))
        {
            continue;
        }
        let text = rgba(hud.text);
        let rows = hud
            .rows
            .iter()
            .map(|row| {
                let value = content::Binding::parse(&row.bind).and_then(|b| state.get(&b, viewer));
                (row.label.clone(), show(value), row.color.map_or(text, rgba))
            })
            .collect();
        let mut hints = Vec::new();
        for k in &hud.keys {
            let letter = k.key.chars().next().unwrap_or('?').to_ascii_lowercase();
            if taken(letter)
                || keys
                    .iter()
                    .any(|existing: &PackageKey| existing.key == letter)
            {
                continue;
            }
            hints.push((letter, k.label.clone()));
            keys.push(PackageKey {
                key: letter,
                package: k.package.clone(),
                command: k.command.clone(),
            });
        }
        panels.push(PackagePanel {
            anchor: match hud.anchor {
                content::Anchor::TopLeft => PanelAnchor::TopLeft,
                content::Anchor::TopRight => PanelAnchor::TopRight,
                content::Anchor::BottomLeft => PanelAnchor::BottomLeft,
                content::Anchor::BottomRight => PanelAnchor::BottomRight,
            },
            title: hud.title.clone(),
            background: rgba(hud.background),
            accent: rgba(hud.accent),
            text,
            rows,
            keys: hints,
        });
    }
    (panels, keys)
}

/// One package box model to draw: feet at `position`, facing `yaw`, colours
/// following `label`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement<'a> {
    pub model: &'a str,
    pub position: [f32; 3],
    pub yaw: f32,
    /// Size relative to a player: the model's boxes scale about its feet.
    pub scale: f32,
    pub label: &'a str,
    /// A player's box body as its stand-in mesh poses it (seat tilt, sit),
    /// in place of `position`, `yaw` and `scale`.
    pub pose: Option<BoxPose>,
}
/// How a player's box body is posed: its model frame (feet, rotation with
/// any seat's tilt, scale, lowered as it sits) and, seated, the boxes
/// below the hip folded forward about it by `fold` radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxPose {
    pub frame: Mat4,
    pub hip: Option<Vec3>,
    pub fold: f32,
}
impl BoxPose {
    /// A box's transform in the model frame, folded if it hangs below the
    /// hip (its centre lower than the hip: a leg).
    fn place(&self, center: Vec3) -> Mat4 {
        match self.hip {
            Some(hip) if center.y < hip.y && self.fold != 0.0 => {
                Mat4::from_translation(hip)
                    * Mat4::from_rotation_x(self.fold)
                    * Mat4::from_translation(center - hip)
            }
            _ => Mat4::from_translation(center),
        }
    }
}
/// Every entity where it stands.
pub fn entity_placements(
    entities: &BTreeMap<u64, EntityInfo>,
) -> impl Iterator<Item = Placement<'_>> {
    entities.values().map(|e| Placement {
        model: &e.model,
        position: e.position,
        yaw: e.yaw,
        scale: e.scale,
        label: &e.label,
        pose: None,
    })
}
/// Players whose archetype's look replaces the Blockhead: a package model
/// (`Some`: draw it in place), or no body at all (`None`, for an Add-On's
/// client code to draw its own way).
pub fn body_placements<'a>(
    catalog: &Catalog,
    archetypes: &'a bri_sim::archetype::Archetypes,
    players: &BTreeMap<OwnerId, bri_sim::player::PlayerState>,
) -> Vec<(OwnerId, Option<Placement<'a>>)> {
    players
        .iter()
        .filter_map(|(owner, p)| {
            let look = &archetypes.get(p.archetype)?.look;
            if look.hides_body() {
                return Some((*owner, None));
            }
            catalog.model(&look.model)?;
            let placement = Placement {
                model: &look.model,
                position: p.feet,
                yaw: p.body_yaw(),
                scale: p.scale,
                label: "",
                pose: None,
            };
            Some((*owner, Some(placement)))
        })
        .collect()
}
/// Each entity's model as box instances.
pub fn box_instances(
    catalog: &Catalog,
    entities: &BTreeMap<u64, EntityInfo>,
    cube: f32,
) -> Vec<SceneTransform> {
    place_boxes(catalog, entity_placements(entities), cube)
}
/// Each placed model as box instances.
pub fn place_boxes<'a>(
    catalog: &Catalog,
    placements: impl IntoIterator<Item = Placement<'a>>,
    cube: f32,
) -> Vec<SceneTransform> {
    let mut out = Vec::new();
    for e in placements {
        let Some(model) = catalog.model(e.model) else {
            continue;
        };
        let scale = if e.scale.is_finite() && e.scale > 0.0 {
            e.scale
        } else {
            1.0
        };
        let frame = e.pose.map_or_else(
            || {
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(scale),
                    Quat::from_rotation_y(-e.yaw),
                    Vec3::from(e.position),
                )
            },
            |pose| pose.frame,
        );
        for b in &model.boxes {
            let color = b.label_colors.get(e.label).copied().unwrap_or(b.color);
            let scale = Vec3::from(b.size) / cube;
            let at = e.pose.map_or_else(
                || Mat4::from_translation(Vec3::from(b.center)),
                |pose| pose.place(Vec3::from(b.center)),
            );
            out.push(SceneTransform {
                transform: frame * at * Mat4::from_scale(scale),
                tint: color.map(|v| v.clamped(0.0, 1.0)),
            });
        }
    }
    out
}

/// One white cube drawn as a brick, instanced once per model box.
pub const MODEL_CUBE: &str = "v20/brick/brick4xcubedata";
const MAX_BOXES: usize = 4096;
#[derive(Default)]
pub struct PackageModels {
    gpu: Option<GpuScene>,
    instances: Option<GpuInstances>,
    count: usize,
    /// The first-person player's own package body, which only other views
    /// (mirrors, portals, the probe) and shadows draw.
    own: Option<GpuInstances>,
    own_count: usize,
}
impl PackageModels {
    pub fn clear(&mut self) {
        self.instances = None;
        self.count = 0;
        self.own = None;
        self.own_count = 0;
    }
    #[allow(clippy::too_many_arguments)]
    pub fn upload(
        &mut self,
        catalog: Option<&Catalog>,
        placements: Vec<Placement<'_>>,
        own: Option<Placement<'_>>,
        renderer: &SceneRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: &BTreeMap<String, bri_content::brick::Brick>,
        materials: &crate::materials::BrickMaterials,
    ) -> Result<()> {
        let (Some(catalog), Some(mesh)) = (catalog, meshes.get(MODEL_CUBE)) else {
            self.count = 0;
            self.own_count = 0;
            return Ok(());
        };
        let cube = mesh.footprint_studs[0] as f32 * 0.5;
        let mut transforms = place_boxes(catalog, placements, cube);
        transforms.truncate(MAX_BOXES);
        let mut own = place_boxes(catalog, own, cube);
        own.truncate(MAX_BOXES);
        if self.gpu.is_none() && !(transforms.is_empty() && own.is_empty()) {
            let world = PublicWorld {
                name: "Package models".into(),
                map_id: "package-models".into(),
                palette: vec![[1.0; 4]],
                bricks: bri_world::Bricks::unit(
                    0,
                    bri_world::Brick::new(ContentRef::Resolved(MODEL_CUBE.into()), [0.0; 3], 0),
                ),
            };
            let data = crate::world_scene::build_world_scene_materials(
                &world,
                meshes,
                200_000,
                Some(materials),
            )?;
            self.gpu = Some(
                renderer
                    .upload(device, queue, &data)
                    .context("Package model cube")?,
            );
        }
        if self.instances.is_none() && !transforms.is_empty() {
            self.instances = Some(GpuInstances::new(device, MAX_BOXES)?);
        }
        if let Some(instances) = &mut self.instances {
            instances.update(queue, &transforms)?;
        }
        self.count = transforms.len();
        if self.own.is_none() && !own.is_empty() {
            self.own = Some(GpuInstances::new(device, MAX_BOXES)?);
        }
        if let Some(instances) = &mut self.own {
            instances.update(queue, &own)?;
        }
        self.own_count = own.len();
        Ok(())
    }
    /// Every placed model but the first-person player's own body.
    pub fn draws(&self) -> Vec<(&GpuScene, &GpuInstances)> {
        match (&self.gpu, &self.instances) {
            (Some(gpu), Some(instances)) if self.count > 0 => vec![(gpu, instances)],
            _ => Vec::new(),
        }
    }
    /// The first-person player's own body: for every view but their eye's.
    pub fn own_draws(&self) -> Vec<(&GpuScene, &GpuInstances)> {
        match (&self.gpu, &self.own) {
            (Some(gpu), Some(own)) if self.own_count > 0 => vec![(gpu, own)],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bri_package::packages::{PackageEntry, PackageSet, Side};
    use bri_sim::map_catalog::{MapCatalog, MapProvider};

    fn catalog() -> Catalog {
        load(false)
    }
    fn load(server: bool) -> Catalog {
        let root =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/stresslab");
        let bricks = PackageEntry {
            id: "v20-bricks".into(),
            version: "4.0.0".into(),
            side: Side::Shared,
            dir: "unused".into(),
            role: Some("brick_catalog".into()),
        };
        let packages = [
            ("stresslab-world", Side::Server),
            ("stresslab-creeper", Side::Server),
            ("stresslab-creeper-model", Side::Client),
            ("stresslab-economy", Side::Server),
            ("stresslab-hud", Side::Client),
            ("stresslab-mode", Side::Server),
        ]
        .into_iter()
        .map(|(id, side)| PackageEntry {
            id: id.into(),
            version: "1.0.0".into(),
            side,
            dir: id.into(),
            role: None,
        })
        .chain([bricks])
        .collect();
        Catalog::load(
            &root,
            &PackageSet {
                schema_version: 1,
                packages,
            },
            server,
        )
        .unwrap()
    }

    #[test]
    fn hosting_runs_the_chosen_mode_or_the_plain_base_game() {
        let server = Arc::new(load(true));
        let strata = "stresslab-world:world/strata";
        let infos = modes(Some(&server), &MapCatalog::default());
        assert_eq!(infos.len(), 1);
        assert_eq!(
            (infos[0].name.as_str(), infos[0].map.as_deref()),
            ("Stress Lab", Some(strata))
        );
        // The mode picks its own world, whatever map Start Game had selected.
        let mode = hosted(Some(&server), "Slate", Some(&infos[0].id)).unwrap();
        assert_eq!(mode.map, strata);
        assert_ne!(mode.base_map, strata, "stands on the world's environment");
        assert_eq!(mode.save_key, format!("{}-{strata}", infos[0].id));
        assert!(mode.catalog.as_ref().is_some_and(|c| c.world().is_some()));
        // Custom on the package world runs the Add-Ons made for it.
        let world = hosted(Some(&server), strata, None).unwrap();
        assert!(
            world
                .catalog
                .is_some_and(|c| c.packages.contains_key("stresslab-creeper"))
        );
        // Custom on a base map runs no Add-On a game mode claims.
        let base = hosted(Some(&server), "Slate", None).unwrap();
        assert!(base.catalog.is_none());
        assert_eq!(
            (base.map.as_str(), base.save_key.as_str()),
            ("Slate", "Slate")
        );
        let off = hosted(None, "Slate", Some(&infos[0].id))
            .unwrap_err()
            .to_string();
        assert!(off.contains("not turned on in Add-Ons"), "{off}");
    }

    #[test]
    fn a_modes_vanilla_map_resolves_to_its_catalog_id() {
        // Speedkart names Slate by its v20 mission id; Start Game matches
        // map rows by the catalog's id, so the mode list resolves it the
        // way hosting does instead of greying out every row.
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(
            temp.path().join("bundle.json"),
            r#"{"schema_version": 1, "maps": [{"id": "map_slate:map/map_slate", "name": "Slate"}]}"#,
        )
        .unwrap();
        let maps = MapCatalog::without_base(&[MapProvider {
            package: "map_slate".into(),
            id: "map_slate:map/map_slate".into(),
            bundle: temp.path().join("bundle.json"),
        }])
        .unwrap();
        let owned = |map: &str| map.to_string();
        assert_eq!(
            mode_map(Some(&owned("v20/add-ons/map_slate/slate.mis")), &maps).as_deref(),
            Some("map_slate:map/map_slate")
        );
        // The catalog's own id matches as-is.
        assert_eq!(
            mode_map(Some(&owned("map_slate:map/map_slate")), &maps).as_deref(),
            Some("map_slate:map/map_slate")
        );
        // An id outside the catalog passes through unchanged.
        assert_eq!(
            mode_map(Some(&owned("speedkart:world/descent")), &maps).as_deref(),
            Some("speedkart:world/descent")
        );
        assert_eq!(mode_map(None, &maps), None);
    }

    #[test]
    fn forced_rows_append_installed_add_ons_and_report_what_is_missing() {
        // A host forces the Tutorial's Add-Ons on for one game without
        // touching the saved lists: an installed Add-On joins the set even
        // when it is off, an unlisted one is discovered, an uninstalled id
        // is reported instead of forced.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let addon = |dir: &str, id: &str| {
            let path = root.join(dir);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(
                path.join("package.json"),
                serde_json::json!({
                    "schema_version": 1, "id": id, "version": "1.0.0", "api": 1,
                    "name": format!("The {id}"), "license": "CC0-1.0",
                    "provenance": { "source": "original" },
                    "dependencies": {}, "capabilities": [],
                    "provides": [{ "kind": "weapons", "id": format!("{id}:weapons/main"), "file": "x.json" }],
                })
                .to_string(),
            )
            .unwrap();
        };
        addon("addons/alpha", "alpha");
        addon("addons/gamma", "gamma");
        addon("addons/beta", "beta");
        std::fs::write(
            root.join("packages.json"),
            serde_json::json!({"schema_version": 1, "packages": [
                {"id": "alpha", "version": "1.0.0", "side": "shared", "dir": "addons/alpha"},
            ]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("packages-disabled.json"),
            serde_json::json!({"schema_version": 1, "packages": [
                {"id": "gamma", "version": "1.0.0", "side": "shared", "dir": "addons/gamma"},
            ]})
            .to_string(),
        )
        .unwrap();
        let mut set = PackageSet::load_root(root).unwrap();
        let missing = forced_rows(&mut set, root, &["beta", "gamma", "delta"]).unwrap();
        let ids: Vec<&str> = set.packages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["alpha", "beta", "gamma"]);
        assert_eq!(missing, ["delta"]);
        // The appended rows' sides follow their manifests, like listed rows'.
        assert_eq!(
            set.packages.iter().find(|p| p.id == "beta").map(|p| p.side),
            Some(Side::Shared)
        );
        // Forcing again changes nothing: no duplicate, no new missing.
        let again = forced_rows(&mut set, root, &["beta", "gamma"]).unwrap();
        assert!(again.is_empty());
        assert_eq!(set.packages.len(), 3);
    }

    #[test]
    fn miner_panel_shows_the_viewers_server_state() {
        let catalog = catalog();
        let mut state = PackageStateView::default();
        let ns = state
            .packages
            .entry("stresslab-economy".into())
            .or_default();
        ns.players.insert(
            4,
            [
                ("bits".to_string(), serde_json::json!(125)),
                ("copper".to_string(), serde_json::json!(3)),
            ]
            .into(),
        );
        ns.players
            .insert(5, [("bits".to_string(), serde_json::json!(9))].into());
        state
            .packages
            .entry("stresslab-creeper".into())
            .or_default();
        let (panels, keys) = panels(&catalog, &state, 4, "", |c| c == 'g');
        assert_eq!(panels.len(), 1);
        let p = &panels[0];
        assert_eq!(p.title, "STRESS LAB MINER");
        assert_eq!(
            p.rows[0],
            ("Bits".into(), "125".into(), [252, 209, 77, 255])
        );
        assert_eq!(p.rows[2].1, "3");
        assert_eq!(p.rows[1].1, "-", "no coal value yet");
        // G is taken by a base-game bind here, so only H and J are offered.
        assert_eq!(keys.iter().map(|k| k.key).collect::<Vec<_>>(), ['h', 'j']);
        assert_eq!(p.keys[0], ('h', "Mine".to_string()));
    }

    #[test]
    fn miner_panel_hides_where_the_server_does_not_run_its_packages() {
        let catalog = catalog();
        // Slate with the base game: the server runs no package at all.
        let (panels, keys) = panels(&catalog, &PackageStateView::default(), 4, "", |_| false);
        assert!(panels.is_empty() && keys.is_empty());
        // The economy runs but the creeper Add-On (the J key) is off.
        let mut state = PackageStateView::default();
        state
            .packages
            .entry("stresslab-economy".into())
            .or_default();
        assert!(panels_of(&catalog, &state).is_empty());
        state
            .packages
            .entry("stresslab-creeper".into())
            .or_default();
        assert_eq!(panels_of(&catalog, &state).len(), 1);
    }
    fn panels_of(catalog: &Catalog, state: &PackageStateView) -> Vec<PackagePanel> {
        panels(catalog, state, 4, "", |_| false).0
    }

    #[test]
    fn creeper_boxes_follow_the_entity_and_its_fuse_label() {
        let catalog = catalog();
        let mut entity = EntityInfo {
            id: 1,
            kind: "stresslab-creeper:entity/creeper".into(),
            model: "stresslab-creeper-model:model/creeper".into(),
            position: [10.0, 4.0, -3.0],
            yaw: 0.0,
            scale: 1.0,
            label: "chase".into(),
        };
        let boxes = box_instances(&catalog, &[(1, entity.clone())].into(), 2.0);
        assert_eq!(boxes.len(), 9);
        let body = boxes[0].transform.transform_point3(Vec3::ZERO);
        assert!((body - Vec3::new(10.0, 5.35, -3.0)).length() < 1e-4);
        assert!(boxes[0].tint[1] > boxes[0].tint[0], "green");
        entity.label = "fuse_a".into();
        let lit = box_instances(&catalog, &[(1, entity)].into(), 2.0);
        assert!(
            lit[0].tint.iter().take(3).all(|c| *c > 0.9),
            "flashes white"
        );
    }

    #[test]
    fn a_player_whose_archetype_looks_like_a_package_model_draws_as_it() {
        let catalog = catalog();
        let mut archetypes = bri_sim::archetype::Archetypes::default();
        let mut creeper = archetypes.resolve(Default::default()).clone();
        creeper.id = "stresslab-creeper:archetype/creeper".into();
        creeper.look.model = "stresslab-creeper-model:model/creeper".into();
        let id = archetypes.add(creeper).unwrap();
        let player = |archetype, x| bri_sim::player::PlayerState {
            owner: 0,
            feet: [x, 0.0, 0.0],
            velocity: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            head_yaw: 0.0,
            grounded: true,
            crouched: false,
            jetting: false,
            jump: Default::default(),
            archetype,
            scale: 1.0,
            energy: 100.0,
            speed_scale: 1.0,
            walking: false,
            jump_locked: false,
            tick: Default::default(),
            tether: None,
            controller: None,
            pass_group: 0,
            posture: Default::default(),
        };
        let players = BTreeMap::from([(1, player(Default::default(), 0.0)), (2, player(id, 7.0))]);
        let bodies = body_placements(&catalog, &archetypes, &players);
        assert_eq!(bodies.len(), 1, "the Blockhead stays a Blockhead");
        assert_eq!(bodies[0].0, 2);
        let boxes = place_boxes(&catalog, bodies.into_iter().filter_map(|(_, p)| p), 2.0);
        assert_eq!(boxes.len(), 9);
        assert!((boxes[0].transform.transform_point3(Vec3::ZERO).x - 7.0).abs() < 1e-4);
        // A giant draws its model twice the size, about its feet.
        let mut giant = players[&2].clone();
        giant.scale = 2.0;
        let big = body_placements(&catalog, &archetypes, &BTreeMap::from([(2, giant)]));
        let big = place_boxes(&catalog, big.into_iter().filter_map(|(_, p)| p), 2.0);
        let (small, large) = (
            boxes[0].transform.transform_point3(Vec3::ZERO),
            big[0].transform.transform_point3(Vec3::ZERO),
        );
        assert!((large.y - small.y * 2.0).abs() < 1e-4, "{small} {large}");
    }

    #[test]
    fn an_archetype_with_no_body_hides_the_blockhead_and_draws_nothing() {
        let catalog = catalog();
        let mut archetypes = bri_sim::archetype::Archetypes::default();
        let mut ghost = archetypes.resolve(Default::default()).clone();
        ghost.id = "sample:archetype/ghost".into();
        ghost.look.model = bri_sim::archetype::NO_BODY.into();
        let id = archetypes.add(ghost).unwrap();
        let player = bri_sim::player::PlayerState {
            owner: 3,
            feet: [0.0; 3],
            velocity: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            head_yaw: 0.0,
            grounded: true,
            crouched: false,
            jetting: false,
            jump: Default::default(),
            archetype: id,
            scale: 1.0,
            energy: 100.0,
            speed_scale: 1.0,
            walking: false,
            jump_locked: false,
            tick: Default::default(),
            tether: None,
            controller: None,
            pass_group: 0,
            posture: Default::default(),
        };
        let bodies = body_placements(&catalog, &archetypes, &BTreeMap::from([(3, player)]));
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0].1.is_none());
    }
}
