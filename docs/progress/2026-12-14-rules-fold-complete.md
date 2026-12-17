# 2026-12-14 The last split rules folded into their parents

"An Add-On must not have split rules" now holds tree-wide. A sweep found the
remaining 31 flat pairs: 27 in `content/extra-pack/` (`gamemode_trenchdigging`
and 26 `weapon_*` packs, all importer-shaped, receipts included), 2 in the
installed playground copy (`content/extra-pack/playground-pack/`) and 2 in the
git-tracked source world (`packages/playground/`, mirrored by the installed
copy). Each pair is now one co-located Add-On (`docs/modding/co-located-addons.
md`): an `addon.json` (`schema_version` 1, `content: "content"`,
`server: "server"`) beside the two component folders in the parent. The 31 flat
`-rules` folders are gone. The merges were moves, not copies: 1387 files,
byte-identical, plus one new `addon.json` per parent (hash-multiset verified per
pair). A follow-up sweep confirms no `-rules`/`_rules` directories remain under
`content/` or `packages/` — `crates/ue2-rules` is the Rust crate `bri-ue2-rules`,
not an Add-On, and stays.

The ids do not move (as with the npc and map merges): parents keep their shared
ids, the `-rules` ids stay the server component ids, and dependencies are
unchanged (`gamemode_trenchdigging-rules` still requires `gamemode_trenchdigging`
at `"=1.0.0"`). The 27 importer-shaped parents already listed their rules id in
`companions`. The two handwritten playground parents did not — the checker
requires the content manifest to name its server component — so
`"companions": ["playground-fizzer-rules"]` and `["playground-stomper-rules"]`
were added in all four copies (source + installed). `playground-mode/mode.json`
and `packages/default-addons.json` key on ids only and needed no edits.

The import records (`import-generation.json`, `import-report.json`,
`IMPORT-REPORT.md`) moved byte-identical into each parent's `content/`. Their
keys describe the importer's flat world and are stale against the new layout;
they were left un-rewritten as provenance, exactly as in the creek/forest merge.
The pinned importer (`crates/addon-import/src/ports.rs`) still writes flat
`{name}-rules` siblings beside imports, so a re-import would regenerate the
split layout; the deferral stands, as it did for the maps.

Manifest surgery: two `content/packages.json` entries now point at component
dirs (`extra-pack/playground-pack/playground-fizzer/content`,
`…/playground-stomper/content`). `content/packages-disabled.json` took 16
compact one-entry-per-line dir edits: the two playground rules entries now point
at their `server/` components; two stale entries the map merge left behind
(`map_forest` → `map_forest/content`, `map_forest_ambience_rules` →
`map_forest/server` — its old flat dir no longer exists and the loader silently
skips vanished dirs); and 12 brick-pack entries whose folders moved to
`extra-pack/` during the restructure but whose manifest rows never followed (the
same silent skip hid that drift). Every `addons/` and `extra-pack/` entry in the
disabled manifest now resolves to a `package.json`.

The code that assembles the playground tree follows the layout: six test tables
(`crates/sim/tests/playground.rs`, `crates/net/tests/playground.rs`,
`crates/net/tests/gate/mod.rs`, `crates/package-runtime/tests/left_out.rs`,
`crates/client/tests/body_attachments_render.rs`,
`crates/client/tests/hud_regions_render.rs`) now name the `content`/`server`
components; `crates/chaos/tests/bot_gauntlet.rs`'s `include_bytes!` and
`crates/net/tests/host_setup.rs`'s file paths follow. One real test failure came
out of it: `a_game_runs_only_the_bots_whose_bodies_it_has` built its synthetic
package set by mapping ids to dirs, which was only true while the folder was
flat; it now names `playground-stomper/content` explicitly.
`tools/make_playground_assets.py` writes the Fizzer's sounds and the Stomper's
`weapons.json` under the `content/` component. `packages/playground/README.md`
gives the two rules rows as `…/server` subfolders with a co-location note. The
source world and the installed copy stay in sync (the diff is only the known
deltas: README source-only; `sample-trooper` and `rule-workshop-toys`
installed-only).

Out of scope and untouched: three flat weapon packs with no rules sibling
(`weapon_butterflyknife`, `weapon_melee_extended`, `weapon_mini_nuke`) — there
are no split rules to fold; registry ids already ending in `-rules` that are
already co-located (`bot_shark-rules`, `gravity-gun-rules`, …) — nothing to
merge.

Evidence: `bri-addon-check` OK on all 34 roots touched or re-checked (29
`weapon_*` dirs, trenchdigging, four playground copies); `bri-client --check
content` exit 0 plain and with `BRI_INSTALL_DEFAULT_ADD_ONS=1` (the 120
fallback warnings are the pre-existing map-emitter adaptation gaps);
`cargo check --tests` clean across bri-net, bri-sim, bri-chaos, bri-client and
bri-package-runtime; `cargo test` passes: sim `playground` (19), net
`playground` (2), `host_setup` (5), `release_gate` (2/2), package-runtime
`left_out` (2), client `body_attachments_render` and `hud_regions_render` (1
each; the ignored generated-v20 variants stay ignored); `python3 -m unittest
discover -s tools` OK; `cargo fmt --check` clean; `python3 tools/check.py quick`
exit 0; `python3 tools/test_docs.py` 11 OK.

Left as before: pinned tooling (`imported_addons.py`, `addon_bundle.py`,
`crates/addon-import`, `tools/map_ambience/original_policy.py`) untouched, Speedkart
still deferred in `.research/speedkart-pack`, `tool_duplicator` not re-added,
dated records untouched. Everything is uncommitted on `content-restructure`
(209 entries, none staged); the fork syncs by hand.