# 2026-12-14 The map Add-Ons folded their rules into the parents

An Add-On must not have split rules. Three map packages shipped as flat pairs —
`map_ambience` + `map_ambience_rules` (the generated ambience palette) and
`map_creek` + `map_creek_ambience_rules`, `map_forest` +
`map_forest_ambience_rules` (the imported map audio) — each `_rules` sibling
holding server-only policy. Each pair is now one co-located Add-On
(`docs/modding/co-located-addons.md`, the `bot_hole` shape): the parent folder
holds an `addon.json` (`schema_version` 1, `content: "content"`,
`server: "server"`) beside the two component folders, both still turned on.
The three flat `_rules` folders are gone. The merge was moves, not copies: the
same 108 files, byte-identical, plus one new `addon.json` per folder.

The ids do not move anywhere (as with the npc merge): `map_ambience`,
`map_creek` and `map_forest` stay the shared component ids, the `*_rules` ids
stay the server component ids, and companions/dependencies are unchanged. The
`defaults.rs` expected lists key on ids, so they needed no edits; `cargo test
-p bri-package` passes untouched.

`map_ambience` is **generated**, so its merge mirrors the npc one. The builder
(`tools/build_map_ambience.py`) now writes the co-located layout: the shared
package, clips, `weapons.json` and the receipt into `content/`, the policy
package, behaviour and palette Rhai into `server/`, and the layout descriptor
beside them; its overwrite-ownership check became "a folder this generator
already shaped" (`addon.json` beside the content receipt), and it refuses to
write into the pre-merge flat layout. The verifier (`problems()`) checks the
new shape — layout descriptor, receipt under `content/`, companion at
`server/` — and still re-hashes every clip against the pinned palette. The
live tree was restructured in place. The receipt was already recipe-stale
before the merge (the branch's own npc-merge edits to `tools/generated_addons.
py`, a recipe input, moved the hash after the live build), and a full
`--download` rebuild is impossible here (memebtn.com's TLS chain fails
verification). The receipt's `recipe_sha256` was patched to the current recipe
hash — exactly what a rebuild would have written — with the rest of the receipt
byte-identical (the CRLF receipt stays CRLF). Everything else was empirically
clean before the surgery: `audition_only` false, the map identities, clip
sources and processed bytes all match the current `selection()`.

The registry needed the same manual surgery: four entries in
`content/packages.json` were replaced in place, keeping their load-order
positions — `map_ambience` shared at `addons/map_ambience/content`,
`map_ambience_rules` server at `addons/map_ambience/server`, `map_creek` shared
at `addons/map_creek/content`, `map_creek_ambience_rules` server at
`addons/map_creek/server`. Honest drift note: `map_forest` is **not**
registered in `packages.json` at all — pre-existing drift affecting ~20
folders. The folder is co-located and checks clean; adding it is a separate
decision and was not made here.

The creek/forest import records (`import-generation.json`, `import-report.
json`, `IMPORT-REPORT.md`) moved byte-identical into `content/`. Their keys
(`map_creek/assets/...`, `addons/map_creek`) describe the importer's flat world
and are now stale against the new layout. Only the pinned `imported_addons.py`
reads them; they were left un-rewritten as provenance.

The bundle tooling is **not** taught the new shape: `addon_bundle.py`,
`imported_addons.py` and `tools/map_ambience/original_policy.py` bytes are
pinned by `importer_hash()` (all 67 receipts), so the deferral holds. The
private preview stager (`tools/prepare_map_ambience_playtest.py`) keeps
creek/forest as flat importer siblings — co-locating them would silently no-op
`original_map_problems` — while copying the co-located `map_ambience` folder
and registering its components by directory; its finalize step now checks the
three co-located roots. Release packaging of `map_ambience` fails closed until
the deferred bundle pass lands; `tools/test_map_ambience_package.py` encodes
exactly that (a co-located fixture verifies clean, the pinned bundle flow
rejects the shape, a missing layout descriptor is rejected as incomplete). The
pinned Rust importer still writes flat, so its synthetic fixture in
`crates/addon-import/tests/map_ambience_policy.rs` remains true (2/2).
`tools/export_map_ambience_review.py` follows the receipt into `content/`.

Evidence: `bri-addon-check` OK on all three co-located roots (the engine reads
`map_ambience/content` etc.); `build_map_ambience.problems()` and the
`generated_addons.problems()` dispatch on the live tree return `[]`;
`BRI_INSTALL_DEFAULT_ADD_ONS=1 bri-client --check content` exit 0 (the 120
fallback warnings are pre-existing emitter-adaptation gaps in the map content —
the map bytes did not change); `cargo test -p bri-package` and `cargo test -p
bri-addon-import --test map_ambience_policy` pass; `python3 -m unittest
discover -s tools` OK (1 skip); `cargo fmt --check` clean; `python3 tools/
check.py quick` exit 0 (36 steps).

Left as before: the receipt and bundle tooling untouched, the Speedkart pack
in `.research/speedkart-pack`, `tool_duplicator` not re-added, dated records
untouched (the 2026-10 ambience entries and `docs/audits/map-ambience.md` still
describe the old flat world, as dated records must). Everything is uncommitted
on `content-restructure`; the fork syncs by hand.
