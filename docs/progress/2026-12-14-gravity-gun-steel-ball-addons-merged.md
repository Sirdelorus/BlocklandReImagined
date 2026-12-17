# 2026-12-14 The Gravity Gun and the Steel Ball became one folder each

An Add-On must not have split rules. The showcase's two play things each
shipped as three folders — the Gravity Gun as `gravity-gun` (host rules),
`gravity-gun-tool` (the item, everyone) and `gravity-gun-fx` (each player's
beam and sounds); the Steel Ball as `steel-ball` (host rules),
`steel-ball-kit` (the ball and its art) and `steel-ball-fx` (its clank and
thud). Each trio is now one Add-On in the co-located layout
(`docs/modding/co-located-addons.md`, the `bot_hole` shape):
`packages/showcase/gravity-gun` and `packages/showcase/steel-ball`, each an
`addon.json` (`schema_version` 1, `content: "content"`, `server: "server"`)
beside the two component folders. The content component keeps the bare
package id (`gravity-gun`, "Gravity Gun"; `steel-ball`, "Steel Ball") and
carries everything the players download — the item, the ball, the shaders,
the sounds, the weapons/vehicles/looks data — with `companions` naming the
rules package beside it; the rules component is `<id>-rules` ("Gravity Gun
(host rules)"), depends on its content at `=1.0.0`, and holds the
`behaviour.json` and Rhai. Co-location never changes identity, but here the
ids had to move anyway: the content packages took the bare id the old rules
packages left, so every reference was rewritten — `weapons.json`'s item,
image and `commands` binds (now `gravity-gun-rules:grab|release|reel`),
`looks.json`, both behaviour defaults, `vehicles.json`'s definition id, the
two `main.wat` data segments (the gravity fx reads its state from
`gravity-gun-rules`, the steel ball's kind string is `steel-ball:vehicle/
steelball`) and the Rhai comments. The wasm was rebuilt through the test
(`BRI_BLESS=1 cargo test -p bri-client-sandbox --test showcase`) and is
stable under a second bless; the ball's `.glb` legitimately changed (its
embedded model id names the new package), while its detail texture was
restored to the committed bytes — the merge carries no art churn. The
generators (`tools/make_steel_ball_assets.py`, `make_showcase_icons.py`,
`make_showcase_sounds.py`) write the new folders.

Both ship **turned on**: the six `"enabled": false` trio entries in
`packages/default-addons.json` are two entries with no `enabled` (the
choice the restructure made for the play things the game's own tests lean
on). The showcase README documented the three-way split as intentional —
it demoed the platform splitting sides — and now documents the merged
form; that demo trade was accepted.

The engine change is in `crates/package/src/defaults.rs`: a path default
used to be expected flat at `addons/<id>` with its manifest at the folder
root. `installed_folder()` now finds a package where it actually is — flat
first, else the `content/` or `server/` entry a co-located Add-On's
`addon.json` names whose manifest names the id — and `install()` accepts an
`addon.json` source beside a manifest, so `replace_tree` copies the
co-located tree as-is, exactly the installed `bot_hole` shape. The lists
tests gained companion-aware expectations (`plan("gravity-gun", false)`
also turns off `gravity-gun-rules`; turning the rules on by itself is
refused as `library.companion`), and the showcase scan test reads a
co-located folder's content manifest.

Consumers followed the ids: the sim/net/chaos test catalogs list
`<id>/content` (shared) and `<id>/server` (server) with `gravity-gun`
command and `beam` state keys under `gravity-gun-rules`; the client's item
tests pass "Gravity Gun" and expect the cache key `gravity gun/icons/
gravity_gun.png`; the app's wheel claim is `gravity-gun-rules:reel`; the
chaos fixtures rewrite the merged manifests (binds to their invented grip
namespace, content ids to their invented tool namespace); the video
rehearsal's `TURN_ON` is back to the three Add-Ons that still ship off.
One artifact needed a re-bless: `saves/Slate/Soccer 2v2.world.json`'s
vehicle-spawn pad referenced the old ball id, so the shipped save stopped
spawning its ball (the match test failed with the ball lost 86.5 s);
`BRI_BLESS=1` rewrote it and the match plays cleanly again.

Re-materialized: the six stale flat `content/addons` folders are gone, the
stale registry entries went with them, and
`BRI_INSTALL_DEFAULT_ADD_ONS=1 bri-client --check content` (exit 0)
installed the two co-located folders and listed the four packages on —
`gravity-gun` and `steel-ball` shared at `addons/<id>/content`,
`gravity-gun-rules` and `steel-ball-rules` server at `addons/<id>/server`.

Evidence: `bri-addon-check` OK on both merged folders (content "Runs on:
everyone", rules "Runs on: the host only"); `cargo check --workspace
--all-targets` and `cargo fmt --check` clean; `cargo test -p bri-package`
72+6, `-p bri-client --lib` 849, `--test showcase_sounds` 1,
`-p bri-client-sandbox --test showcase` 9/9, `-p bri-sim` showcase 33,
portals 15, carry_rules 7, object_camera_and_zones 1, replay 11,
`-p bri-net --test showcase` 1, `-p bri-render --test metal` 3,
`-p bri-addon-import --test adventure_port` 10; chaos: bot_soccer_match 6
(after the save re-bless), bot_physics_interactions 11,
bot_physical_objectives 15, bot_creator_adversarial 5, bot_tactics'
native-hold test 1, acceptance_unfamiliar 2; `python3 tools/check.py
quick` exit 0 (36 steps). `bot_battle_perf`'s profile is `#[ignore]`d
diagnostic; it compiles and its loadout entry follows the passing tests'
pattern.

Left as before: the receipt and bundle tooling is untouched (changing
import sources would move `importer_hash()` and all 67 receipts), the
Speedkart pack stays in `.research/speedkart-pack`, and `tool_duplicator`
is not re-added. Everything is uncommitted on `content-restructure`; the
fork syncs by hand.
