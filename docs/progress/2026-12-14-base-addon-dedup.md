# 2026-12-14 Brick base/Add-On dedup: trio reconstruction, halloween recovery, quarantine

Continues the co-located roster work
([2026-12-14-roster-split-extra-pack.md](2026-12-14-roster-split-extra-pack.md)
moved the community packs out of `content/addons/`); this entry removes the
brick duplication between `content/base/` and the brick Add-On folders.
Rule: no brick lives in both places, no content loss. Branch
`content-restructure`, everything uncommitted; Maxwell syncs the fork
manually.

## The split

32 catalog records split 16 keep / 16 drop (split confirmed record by record):

- **Keep in base (16):** large cubes 9, checkpoint 1, halloween roots 5,
  teledoor 1.
- **Drop from base (16 catalog entries = 28 manifest records):** arch 12 +
  v15 4 — 16 `.brick.json` records plus the 12 arch `.dts`→`.glb` records.
  `content/addons/{brick_arch,brick_v15}` are their only home.

Writes:

- `stock-catalog-004/stock-catalog.json` 170 → 154 entries. Order: 0–135
  base, 136–144 large cubes (9), 145 checkpoint, 146–147 treasure chest,
  148–152 halloween roots (5), 153 teledoor — i.e. Dec-09 order minus the
  drops.
- `native-collisions.json` 154 bodies (value-verified; ryu floats are not
  python-round-trippable, so no byte-exactness claim there).
- `catalog-audit.json`: brick_count/nc_bodies/resolved = 154; addon_sources
  5 = LC(9), CP(1), TC(2), HW(5), TD(1) in that order; hidden_definitions
  untouched (chestOpen + pumpkin face/scared/ascii).
- `maps-pass-008/manifest.json` 387 → 359 records (converted 357, failed 2:
  `1x1x5spike.blb`, `octahedron.dts` — the known geometry rejects). Pass
  dir: gone 56 files == exactly the 28 drop outputs + 28 sidecars, new 0,
  and all 719 remaining non-manifest files byte-identical to Dec-09.
- `content/packages.json` 61 → 58 entries: removed `brick_checkpoint`,
  `brick_large_cubes`, `brick_teledoor`; kept `brick_arch`,
  `brick_halloween`, `brick_v15`; one-line-per-entry style preserved.
  `packages/default-addons.json` was left untouched at write time; its
  `brick_large_cubes` pin was dropped later the same day (decision below).

## Ground truth, and the over-drop corrections

The `/tmp/opencode` scratch wipe lost the 88-file quarantine, the rollback
snapshots and the reconstruction scripts. Ground truth was recovered from
`dist/ci-content.zip` (the Dec-09 CI bundle, pre-`base/` layout): catalog
170, nc 170, manifest 387, audit. Comparing the reconstructed trio against
that baseline found exactly two deviations — both over-drops from the first
pass, both corrected against Dec-09 rather than by editing repo files:

- **terrain:** the five plain large-cube entries (64x/32x/16x/8x/4x) DO carry
  `terrain: true` in the base catalog, between `indestructible` and
  `special_kind`. The earlier "base convention omits terrain" claim was
  wrong; water/river/rapids and every other entry omit it.
- **manifest sources:** the 16 keep records' `source` fields lost their
  `.zip` component; restored to Dec-09 values (e.g.
  `Add-Ons/Brick_Checkpoint.zip::checkpoint.blb`).

Final verification (scratch verifier, since cleaned): catalog == Dec-09 minus
drops on order, values and the terrain set; manifest == Dec-09 minus drops on
order and values; byte-exact round-trips for catalog (insertion order) and
audit/manifest (`sort_keys`, `indent=2`, `ensure_ascii=False`, no trailing
newline). ALL VERIFICATIONS PASSED. Two verifier bugs surfaced en route
(missing `terrain` key order, `.zip` not stripped when deriving expected
addon dirs) — verifier fixed, repo state was already correct.

## Halloween recovery

The fresh `bri-import-addon` v21 import of `brick_halloween` (21 entries,
including root geometries) conflicted with the base-only roots. The old
theme-only folder was recovered from `dist/ci-content.zip`: 56 files —
coffin×6 + skull×10 = 16 catalog entries under the
`brick_halloween:brick_geometry/2012/` namespace, 21 `assets/bricks/`
geometries (5 inert root geometries with no catalog entries), 3 icons.
Receipt-verified before the move (55 files match the sha map, zero
extras/missing, keys `brick_halloween/<relpath>`, provenance sha `e1c311c5…`
equals the `default-addons.json` pin); the fresh import went to
`/tmp/opencode/quarantine/brick_halloween-fresh-import`. The restored folder
re-passed the receipt check in its new placement (disk set == receipt set).

## Quarantine

`content/addons/{brick_checkpoint,brick_teledoor,brick_large_cubes}` moved to
`/tmp/opencode/quarantine/` and their `packages.json` rows removed — their
bricks are base-catalog entries now, so the folders would duplicate them.
The quarantine is scratch and is deleted at session end; if a folder is ever
wanted back, reinstall it from the pinned original archives.

## Gates

- `bri-addon-check` OK on `brick_halloween`, `brick_arch`, `brick_v15`.
- `bri-client --check content` (absolute `BRI_CONTENT`): exit 0 plain;
  fallbacks stay 120; the only "left out" is the pre-existing
  `brick_demianscbfix`; no warning for the restored halloween folder.
- `BRI_INSTALL_DEFAULT_ADD_ONS=1`: exit 1 on a PRE-EXISTING gap —
  `packages/showcase/gravity-gun-tool` is missing because a parallel
  thread's `packages/` restructure deleted that source (`git status
  packages/` shows the churn; this surgery touched no `packages/` file).
  Before/after snapshots around the run: halloween intact (56 files, 16
  entries), and no checkpoint/teledoor/large-cubes folder recreated — a
  listed-but-missing add-on is tolerated, and `installed_with_companions`
  returns empty for absent folders. The gate had already copied the
  legitimate `rule-workshop-toys` server-side default pack into gitignored
  `content/addons/` before failing; it stays.
- `python3 -m unittest discover -s tools`: 176 tests, OK (the one earlier
  failure was this entry's own forward link from
  `docs/content-regeneration.md`, now resolved).
- `python3 tools/test_docs.py`: OK.

No Rust was touched, so no cargo gates beyond the checks above.

## Docs and pipeline notes

- `tools/regenerate_content.py`: comments only — `BRICK_ADDONS` (re-running
  the list verbatim would recreate arch/v15 base entries and duplicate their
  folders; drop the two names before regenerating) and `CORE` (this checkout
  has no `.research/v20-dso`, so the `stock_catalog` step cannot re-run
  here; the committed catalog state stands). Verified the comment edits
  cannot stale any receipt: `imported_addons.recipe_hash` hashes the
  importer's cargo sources, `Cargo.toml`/lock, `addon_bundle.py`, the
  map-ambience policy files and `imported_addons.py` itself — not
  `regenerate_content.py`'s bytes.
- `docs/content-regeneration.md`: new "Base catalog and add-on folders"
  section with the two regeneration caveats and the large-cubes pin note.

## Decision: the large-cubes pin is dropped

Maxwell's call (2026-12-14, after this entry was first written): drop the
`brick_large_cubes` pin rather than keep duplicates.
`packages/default-addons.json` went 82 → 81 pins by removing exactly that
one 14-line object; `brick_halloween` stays pinned — its folder is the only
home of the 16 theme bricks and duplicates nothing. No new folders were
added to `default-addons.json`. The file carries heavier concurrent-thread
churn from the `packages/` restructure; the removal was verified surgical:
JSON valid, exactly that block gone, every other pin untouched.

## Untouched

`tool_duplicator` stays out. Speedkart deferred (`.research/speedkart-pack`).
Pinned tooling untouched: `tools/imported_addons.py`,
`tools/addon_bundle.py`, `crates/addon-import`,
`tools/map_ambience/original_policy.py`. Dated records (`docs/history/`,
`docs/audits/`, `docs/plans/`) untouched.
