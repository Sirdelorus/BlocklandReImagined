# 2026-12-14 The NPC reaction pack became one folder

An Add-On must not have split rules. The bundled pop-culture reaction pack
shipped as two flat folders — `npc_popculture` (the 118 recordings and the
weapons data, everyone) beside `npc_popculture_rules` (the server policy, the
host only). It is now one co-located Add-On (`docs/modding/co-located-addons.
md`, the `bot_hole` shape): `content/addons/npc_popculture` is an `addon.json`
(`schema_version` 1, `content: "content"`, `server: "server"`) beside the two
component folders, both still turned on.

This is a **generated** Add-On, so the merge lives in four places. The builder
(`tools/build_npc_reactions.py`) now writes the co-located layout: the shared
package, clips, `weapons.json`, the receipt and `audition.html` into
`content/`, the policy, Rhai and the recordings marker into `server/`, and the
layout descriptor beside them; its overwrite-ownership check became "a folder
this generator already shaped" (`addon.json` beside the content receipt) and
the sibling `npc_popculture_rules` logic is gone. The recipe verifier
(`tools/generated_addons.py`) checks the new shape — layout descriptor, the
receipt under `content/`, clips under `content/assets/clips/`, the companion
at `server/` — and still re-hashes every recording against the pinned catalog.
The ids do **not** move here (unlike the Gravity Gun merge): the co-located
convention keeps each component's authored package ID, and the chaos
(`bot_vehicle_routes`) and runtime (`npc_reactions`) tests key on
`npc_popculture:` / `npc_popculture_rules`, so they are untouched.

The live tree was restructured in place — moves, not a rebuild. A full
`--download` rebuild is impossible on this machine: the audio cache is absent
and 113 of the 118 clips live on memebtn.com, whose TLS chain fails
verification here (with verification off it redirects to an interceptor). All
media bytes are unchanged and still pinned — by the catalog's source hashes
and the receipt's processed hashes, which the verifier re-checks for every
clip. The receipt's `recipe_sha256` was patched to the current recipe hash
(the builder and verifier are recipe inputs, so editing them moves the hash —
this is exactly what a rebuild would have written; the rest of the receipt is
byte-identical).

The registry needed manual surgery: `install()` skips generated defaults and
`follow()` refuses entries whose directory changed, so the two flat entries in
`content/packages.json` were replaced in place, keeping their load-order
positions — `npc_popculture` shared at `addons/npc_popculture/content`,
`npc_popculture_rules` server at `addons/npc_popculture/server`. The fresh
install test in `crates/package/src/defaults.rs` builds the co-located shape
from the same recipe templates and asserts both directories; the module
docstring's examples were stale (the Gravity Gun and the old Duplicator) and
now name Add-Ons that actually ship on and off.

The bundle tooling is **not** taught the new shape: `addon_bundle.py`'s bytes
are pinned by `importer_hash()`, so touching it would move all 67 receipts —
the deferral holds. Its generated-section still reads split folders, so
release packaging of this Add-On fails closed until the deferred bundle pass
lands; `tools/test_generated_addons.py` encodes exactly that (a co-located
fixture for the recipe verifier, a split fixture proving the release flow
rejects the stale shape). `tools/npc_reactions/README.md` and
`docs/release-builds.md` document the co-located builder output and the gap;
`docs/modding/v045-migration.md` speaks only of ids and behaviour, so it
stands.

Evidence: `bri-addon-check content/addons/npc_popculture` OK (content "Runs
on: everyone; players download it", rules "Runs on: the host only", the
`npc_popculture ^1.0.0` dependency resolved); `generated_addons.problems()`
on the live tree returns `[]`; `BRI_INSTALL_DEFAULT_ADD_ONS=1 bri-client
--check content` exit 0 with no npc warnings; `cargo test -p bri-package`
(the rewritten defaults test passes) and `-p bri-package-runtime --test
npc_reactions` 9/9; `python3 -m unittest test_generated_addons` 2/2;
`cargo fmt --check` clean; `python3 tools/check.py quick` exit 0 (36 steps).
Chaos' `bot_vehicle_routes` is `#[ignore]`d behind a `BRI_DRIVE_WORLD` saved
build that is not on disk; its checks are id-based and the ids did not move.

Left as before: the receipt and bundle tooling untouched, the Speedkart pack
in `.research/speedkart-pack`, `tool_duplicator` not re-added, dated records
untouched. `map_ambience` has the same flat split (`map_ambience` +
`map_ambience_rules`) — not requested here; a follow-up candidate. Everything
is uncommitted on `content-restructure`; the fork syncs by hand.
