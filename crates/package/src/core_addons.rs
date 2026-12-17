//! Core Add-Ons: the stock the original game keeps on, one list,
//! `packages/core-addons.json`.
//!
//! v20 keeps its stock content on and out of the Add-Ons list: its
//! `defaultAddOnList.cs` turns the 55 stock Add-Ons it ships on, and the
//! stock that list never names as a choice — the `Map_*`, `Decal_*` and
//! `Face_*` Add-Ons, which carry no `server.cs` and so never appear in the
//! Add-Ons list at all — is simply always there, as are the grounds,
//! skies and waters the base data carries. The Default button resets the
//! stock Add-Ons to that list; it never offers the rest as a choice.
//!
//! This engine packages all of that stock as ordinary Add-Ons, so its
//! Default button would sweep them off like any other. This list names
//! the ones that are not choices: Default never turns them off, and turns
//! one back on when it finds one off. A community Add-On that only looks
//! stock — a decal pack, a music script — is not named here and stays a
//! choice like any other.
//!
//! Each id is a package id as its `package.json` names it; an id no
//! installation holds is never consulted. The base game's own packages
//! (`v20-*`) are required and never listed here, and the stock Add-Ons
//! the default list already carries (`packages/default-addons.json`) are
//! not repeated here.

use serde::Deserialize;
use std::sync::OnceLock;

/// The list's name in the repository's `packages/` folder.
pub const LIST_FILE: &str = "core-addons.json";
/// The list's schema: 1 is a plain array of ids.
pub const LIST_SCHEMA: u32 = 1;
const LIST: &str = include_str!("../../../packages/core-addons.json");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    schema_version: u32,
    addons: Vec<String>,
}

/// Every core Add-On id, as written, in file order.
pub fn list() -> &'static [String] {
    static PARSED: OnceLock<Vec<String>> = OnceLock::new();
    PARSED.get_or_init(|| {
        let list: List = serde_json::from_str(LIST).expect("packages/core-addons.json is valid");
        assert_eq!(
            list.schema_version, LIST_SCHEMA,
            "packages/core-addons.json schema"
        );
        let mut seen = std::collections::BTreeSet::new();
        for id in &list.addons {
            assert!(
                crate::id::namespace_problem(id).is_none(),
                "{id}: a core Add-On is named by a valid package id"
            );
            assert!(seen.insert(id), "{id} is listed twice");
        }
        list.addons
    })
}

/// Whether `id` is a core Add-On: stock the original game keeps on, which
/// Default neither turns off nor leaves off.
pub fn is_core(id: &str) -> bool {
    list().iter().any(|core| core == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list is pinned whole: adding, removing or reordering an id is a
    /// deliberate edit, made against v20's stock Add-Ons and its
    /// `defaultAddOnList.cs`.
    #[test]
    fn the_core_list_is_pinned() {
        assert_eq!(
            list(),
            [
                // The stock Add-Ons v20's default list turns on, in that
                // list's order, which this engine's default list does not
                // carry. (Brick_Large_Cubes, Brick_Treasure_Chest and
                // Vehicle_Flying_Wheeled_Jeep's v20 names Light_, Particle_,
                // Player_, Sound_ and System_ stock have no package here.)
                "brick_arch",
                "brick_checkpoint",
                "brick_teledoor",
                "brick_v15",
                "emote_alarm",
                "emote_confusion",
                "emote_hate",
                "emote_love",
                "item_key",
                "item_skis",
                "item_sports",
                "print_1x2f_blpremote",
                "print_1x2f_default",
                "print_2x2f_default",
                "print_2x2r_default",
                "print_2x2r_monitor3",
                "print_letters_default",
                "projectile_gravity_rocket",
                "projectile_pinball",
                "projectile_pong",
                "projectile_radio_wave",
                "vehicle_ball",
                "vehicle_horse",
                "vehicle_jeep",
                "vehicle_magic_carpet",
                "vehicle_pirate_cannon",
                "vehicle_rowboat",
                "vehicle_tank",
                "weapon_bow",
                "weapon_gun",
                "weapon_guns_akimbo",
                "weapon_horse_ray",
                "weapon_push_broom",
                "weapon_rocket_launcher",
                "weapon_spear",
                "weapon_sword",
                // The stock with no `server.cs`, which never appears in
                // v20's Add-Ons list: decals, faces, then the maps.
                "decal_default",
                "decal_hoodie",
                "decal_jirue",
                "decal_worm",
                "face_default",
                "face_jirue",
                "face_mythbusters",
                "map_bedroom",
                "map_bedroomdark",
                "map_construct",
                "map_destruct",
                "map_halloween_slate",
                "map_kitchen",
                "map_kitchendark",
                "map_skylands",
                "map_slate",
                "map_slate_desert",
                "map_slate_sea_revised",
                "map_slate_storm_revised",
                "map_slopes",
                "map_tutorial",
                // The grounds, skies and waters v20's base data carries.
                "ground_bedroom",
                "ground_lava",
                "ground_plate",
                "ground_tt",
                "ground_white",
                "sky_blank",
                "sky_blue2",
                "sky_halloween",
                "sky_heat2",
                "sky_limbo",
                "sky_skylands",
                "sky_slate_desert",
                "sky_slate_storm",
                "sky_spooky1",
                "sky_spooky3",
                "sky_sunset",
                "water_brick",
                "water_default",
                "water_lava",
                "water_white",
            ]
        );
    }

    #[test]
    fn is_core_names_only_the_list() {
        for id in list() {
            assert!(is_core(id), "{id}");
        }
        // Not core: the base game (required, never a choice), stock the
        // default list already carries, and community Add-Ons — among
        // them a music script that only looks stock — which Default
        // sweeps like any other.
        for id in [
            "v20-bricks",
            "brick_large_cubes",
            "brick_treasure_chest",
            "vehicle_stunt_plane",
            "server_servermusic",
            "speedkart-karts",
            "player_fluidity",
        ] {
            assert!(!is_core(id), "{id}");
        }
    }
}
