# No-folder Add-Ons: engine extraction plan

Status: active (2026-12-14). Scope: the 44 no-folder Add-Ons (324 files) listed in
`content-base-inventory.md`. Directive: v20/v21 shipped these as Add-Ons, so they become
Add-On folders — the engine changes to make that safe. Pinned tooling
(`tools/imported_addons.py`, `tools/addon_bundle.py`, `crates/addon-import`,
`tools/map_ambience/original_policy.py`) is not modified; parallel threads owning
`packages/` and parts of `crates/` are not reverted — overlap is documented per group.

## Why these files are in base today

| Group | Files | Lock |
|---|---|---|
| 14 vanilla maps (Map_Bedroom…Map_Tutorial) | 140 | `LOADABLE_MAPS` (14 hardcoded ids, `crates/sim/src/map.rs:17`); client `ensure!`s all 14 present in the base bundle ("Required integrated map missing", `crates/client/src/content.rs:676`); world saves and `map_for_save_folder` reference v20 ids |
| Sky/ground/water packs | 108 | Single `role_dir(content_root, "environments")` (`crates/net/src/map_content.rs`), no multi-provider, no `Kind` |
| Faces/decals | 53 | Single `avatar` role; `avatar.json` `textures` maps v20 paths (`add-ons/face_default/memecats`) to hashed PNGs inside the pack; no face/decal kind |
| 3 stock brick packs (Large_Cubes, Teledoor, Checkpoint) | 23 | `stock-catalog-004` (role=brick_catalog) defines the `v20/brick/*` catalog ids; geometry served from `maps-pass-008` (role=geometry); worlds reference those catalog ids |

The 45 no-ref provenance sidecars (`.source`, `.source.json`, `.source.dif`, raw
`server.cs` dumps) stay in base per established policy. Extraction moves the 279
referenced files' content into folders.

Test conversions already prove the folder pipeline works: `bri-import-addon map
Map_Slate.zip` and `bri-import-addon native Brick_Large_Cubes.zip` both pass
`bri-addon-check`. Folder map bundles are self-contained (slate's sky faces are hashed
jpgs inside the folder; `source:` fields are provenance only).

## Compatibility surfaces (measured)

- **World saves** (36 native `.world.json`): `map_id` usage — `map_slate` 16,
  `map_bedroom` 14, `map_kitchen` 5, all as `v20/add-ons/<map>/<mission>.mis`. One
  binary-format save (`fadd1963….world.json`, BRI-BUILD magic) not JSON-scanned.
- **Brick ids in saves**: 88 references across 3 ids (`brick8xcubedata` 62,
  `brick16xcubedata` 24, `brick32xcubedata` 2) — catalog ids, which must not change.
- **`mesh_id` is internal** (catalog→geometry binding only; saves never store it) —
  safe to repoint.
- **`ContentId` names allow no spaces** (`crates/package/src/id.rs`): folder geometry
  ids are `brick_large_cubes:brick_geometry/64x_cube.blb` (underscores), while the
  base catalog's `mesh_id` is `v20/add-ons/brick_large_cubes/64x cube.blb` (spaces)
  and `Definitions::load_with_geometry` enforces `mesh.id == entry.mesh_id` exactly.
  `brick_geometry_assets` (`crates/net/src/content_identity.rs:671`) already aliases
  `<ns>:brick_geometry/<member>` to `v20/add-ons/<ns>/<member>` — but with underscores,
  so the alias alone cannot match the space-form catalog ids.
- **Tutorial** compares `world.map_id == tutorial::MAP_ID`
  (`v20/add-ons/map_tutorial/tutorial.mis`) in three places.
- **`map_bundle` role consumers** (production): `ContentPaths`
  (`crates/client/src/content.rs:353`), `load_bundle` (:642), `MapCatalog::new`
  (`crates/net/src/map_content.rs:268`). Test-only: `weather.rs` Sea fixture,
  `testing/content_root.rs`. The pinned `v20_map.rs` importer guards on
  `any(role == map_bundle)` and tolerates the role's absence.
- **Environment settings ids** are v20 Add-On file paths
  (`add-ons/sky_blue2/blue2.dml`) — where they persist (settings/session saves) must be
  checked before C2 moves anything.

## C1 — Maps (first: clearest path, biggest win)

Target shape per `docs/architecture/map-packages.md`: "LOADABLE_MAPS goes away when
vanilla moves onto the kind"; each map Add-On's bundle holds exactly one map, id
`<package>:map/<name>`; `MapCatalog` already merges base bundle + `map_providers`.

Engine changes (each keeps the tree green **before** content moves):

1. Make the `map_bundle` role optional: `ContentPaths.map_bundle` and
   `MapCatalog::new` accept its absence (empty/missing base bundle = no base maps).
2. Delete the `LOADABLE_MAPS` filter and the `ensure!` loop in
   `crates/client/src/content.rs:652,676`; the base-bundle loop becomes a no-op on an
   empty bundle. Add-On map handling (:682+) already works.
3. Legacy id aliasing: resolve `v20/add-ons/<pkg>/<mission>.mis` to
   `<pkg>:map/<name>` at the catalog lookup chokepoint, and normalize `map_id` when
   old saves load (`old_saves.rs`) so tutorial comparisons and new saves use catalog
   ids. `tutorial::MAP_ID` becomes the namespaced id. Verify stem-vs-name matching
   against the actual scratch imports (e.g. `halloweenslate.mis`).
4. `map_for_save_folder` keeps returning v20 ids (alias resolves them) or switches to
   catalog lookup — decide at implementation.
5. Retire `LOADABLE_MAPS` after the content move: fix `lighting_probe.rs`,
   `testing/content_root.rs`, the `pub use` re-export, and the `loadable:` index flag
   (:1648).

Content move (after scratch imports verify):

6. Verify all 14 folder imports: `bri-addon-check` each, and compare bundle sections
   against the base bundle — especially **terrain `bindings`** (base has 101 entries
   for bedroom/kitchen `.ter` files; the slate folder had zero because slate has no
   terrain — a map with terrain must not lose its bindings), lighting, and
   environments.
7. Copy verified folders to `content/addons/` (layout A), remove `map-bundle-017` and
   its `packages.json` role row, repoint the weather test fixture at a folder map root.
8. Flag (do not decide): pinning the 14 folders in `packages/default-addons.json`.

UX note (product-visible): the Add-On map loop describes maps as "Add-On <package>"
and skips the UI schema's descriptions/previews. Plan: for vanilla-derived folders,
still look up the UI schema by legacy mission name so Bedroom keeps its description
and preview; folder-import previews exist regardless.

Overlap watch: a parallel thread is editing `crates/client/src/content.rs` in the
death-icon area (:637-640, :1147-1210). Map territory (:353, :642-706, :1519) does not
overlap; edits stay surgical.

## C2 — Environments (108 files): design needed

> **Done (2026-12-15)** — executed with the design below resolved differently:
> no environments-kind merge was needed. `environments.json` stays the single
> index; a new optional `package` field on each picture entry tells the loader
> which Add-On folder under the content root it resolves from, and the
> pictures moved into twenty V21-style family folders. No settings ids,
> labels or source strings changed, so the preserve-vs-migrate question never
> arose. See the Status record at the end of this document.

Multi-provider environments: `environments()` merges the base role pack with Add-On
folders providing an environments kind. Open question first: environment settings ids
(`add-ons/sky_blue2/blue2.dml`) are stable IDs — find every persistence point
(settings files, session/world saves, `atmosphere::Settings`) and decide preserve-vs-
migrate. After C1, ~20 sky/ground jpgs are embedded per-map-folder (self-contained,
as v20 map zips were); environments-001 keeps its copies for the Environment window.
Duplication across packages is by design; duplication *within base* is what this
project removes.

## C3 — Faces/decals (53 files): needs a new kind

> **Done (2026-12-15)** — executed ahead of C4/C2 at the user's pull, with a
> lighter design than sketched below: no new kind was needed (the package
> runtime already has a `texture` kind), and no UI or net code changed (the
> v20-path keys and the faces/decals id lists are preserved). See the Status
> record at the end of this document.

No face/decal kind exists. Plan: provider-merge for avatar content (base avatar role +
Add-On folders), preserving the v20-path ids the UI lists (`faces/smiley`, …) or
migrating them. Touches `crates/client/src/avatar.rs`, `crates/ui/src/screens/avatar.rs`,
`crates/net/src/dedicated.rs`, `avatar.json`'s textures map.

## C4 — Bricks (23 files, 11 catalog entries)

Chosen approach: keep the 11 catalog entries in `stock-catalog-004` (their
`v20/brick/*` ids must survive 88 save references; `extend_catalog` likely rejects
`v20/` ids from Add-Ons), repoint their `mesh_id` to the folder geometry ids
(`<pkg>:brick_geometry/<member>`, underscore form), and move the geometry out of
`maps-pass-008` into the three brick folders. `brick_geometry_assets` already feeds
folder geometry into `Definitions::load_with_geometry`. Open before implementing: how
base catalog entries bind `native_mesh` (the stock-catalog bindings layout), whether
the shared-geometry path satisfies the binding, and where the 11 `icon_source`s
resolve (UI pack images stay unless folders carry their own). Teledoor/Checkpoint
entries: same treatment; Checkpoint's `special_kind` and Teledoor behavior scripts
must keep working from folder geometry.

## Order and gates

C1 → C4 → C2 → C3 (clearest first; C2/C3 need design answers). Gates after each step:
`bri-addon-check` on moved folders, `unittest discover -s tools` (176), `--check
content` (baseline: 115 map_creek fallbacks), per-crate cargo tests in isolation
(GPU contention makes parallel runs flaky). Rollback material in `/tmp/opencode`
(`pre-weapons/`, `pre-surgery-backup.tar.gz`, `phase-c-scratch/`) stays until the user
confirms.

## Status

- **All 14 scratch map folders imported and verified** (2026-12-14) →
  `/tmp/opencode/phase-c-scratch/maps/`. Verification gates per folder:
  - Scene file hash **identical** to the base bundle's entry for the same map
    (the converter is deterministic) — 14/14.
  - `bri-addon-check` OK — 14/14.
  - Terrain `bindings`: exact for slopes/tutorial; bedroom/bedroomdark/kitchen/
    kitchendark are **supersets** of base (base-only ∅). The extras are DTS shape
    material bindings (tree/prop textures) that the base bundle tracked under
    global `v20/base/data/shapes/*` entries shared across maps; the current
    converter attributes them per-map. Every binding texture exists as a file in
    its folder. bedroomdark's folder bindings equal bedroom's (it reuses the
    terrain) — correct for a self-contained Add-On. Superset direction is what
    extraction needs: the base bundle (and its global shape rows) go away with the
    move, and each folder keeps its own.
  - Containment: every `file` reference in bundle/interior/terrain JSONs resolves
    inside the folder; zero cross-map path references. Skylands (borrows
    `map_slate`'s DIF) and Slate_Storm_Revised (borrows `Map_bedroom`'s
    TTdirt01 water image) got their borrowed assets **embedded**, not linked.
- Cross-reference gotcha (for reproducibility): v20 missions reference other
  Add-Ons with mixed casing (`map_slate`, `~/Map_bedroom/...`) while the install's
  zips are `Map_Slate.zip`/`Map_Bedroom.zip`; on case-sensitive filesystems the
  importer's `borrowed` search misses them. Workaround without touching pinned
  tooling: stage a case-corrected copy **beside** the input zip (the importer's
  second search location) — `/tmp/opencode/phase-c-scratch/retry-maps.sh` does this.
- **Engine changes applied** (2026-12-14, Batch A/B — uncommitted on
  `content-restructure`; tree green **before** any content move):
  - `MapCatalog` (`crates/sim/src/map_catalog.rs`): `get` resolves a legacy
    `v20/add-ons/<pkg>/<mission>.mis` to the `MapSource` whose `package` is `<pkg>`
    (exact catalog ids win first); new `canonical_id` + `legacy_add_on_package`.
    Constructor: `new(&Path, …)` kept for the pinned `addon-import` test's call
    shape; absence goes through `without_base(…)` → private `over(Option<&Path>, …)`.
    Base maps still list only when in `LOADABLE_MAPS`; folder maps always list.
  - `tutorial` (`crates/sim/src/tutorial.rs`): `MAP_ID` stays the v20 id (saves and
    rules keep naming it — step 3's "becomes the namespaced id" rejected); new
    `MAP_PACKAGE` + `is_map` (legacy id **or** `map_tutorial:map/<name>`), used at
    every comparison site: sim `set_tutorial`, tutorial pack world validation ×2,
    `change_map_list`, `MapContent::load`, net_events' tutorial flag.
  - Normalization at the two boundaries the loaders' exact-id matching forces:
    `ContentPaths::start_world` canonicalizes the requested map and rewrites
    `world.map_id` of loaded saves ("normalize on old-save load"); `session::host()`
    canonicalizes `hosted.map`/`hosted.base_map` (ids outside the catalog — a
    package world's own — pass through; `save_key` is unused there).
    `map_for_save_folder` and the world-index `loadable:` flag keep v20 ids during
    the transition (step 4 decision: the alias resolves them).
  - `ContentPaths.map_bundle: Option<PathBuf>` (follows `environments`):
    `load_packages` guards the base-bundle loop, the `LOADABLE_MAPS` filter, the
    "Required integrated map missing" `ensure!`, and the unresolved-textures warning
    behind `if let Some(map_bundle)` (retire at the move — steps 2/5 deferred, not
    deleted); `environment_choices::Choices::load` and scenery's `load` take
    `Option<&Path>` roots; `--check`'s lighting validation skips without the bundle;
    `lighting_probe`/`perf_probe` error clearly; `scene_snapshot` passes `Some(…)`;
    console `version` lists present packs only; the addons `rename_map` test helper
    contexts the absence.
  - `blank_world` additionally matches a folder map's menu name ("The Slopes") and
    its package's `map_`-stripped short ("slopes"), so console/new-world flows keep
    working on namespaced ids.
- **Verification** (2026-12-14, isolated runs): `cargo check --workspace
  --all-targets` clean — the pinned `bri-addon-import` compiles unchanged. Tests:
  bri-sim lib 548 ✓ (new: alias-first listing, `without_base`, duplicate/namespace
  refusals, `is_map`); bri-client lib 849 ✓; bri-render lib 112 ✓; bri-net lib 100 ✓
  + 1 failure below; net `map_content` 2 ✓ (fixture gained two folder providers:
  the "slopes" short and the "The Slopes" name); client `content::` 10 ✓;
  integration: `addon_map_change` 2 ✓ (stock + folder providers through HostSetup),
  `addon_interop` 13 ✓, `start_game_list` synthetic ✓, `content_root` synthetic ✓;
  `old_saves` and the release-gate variants ignore without a window (environment,
  not regression).
  - **Parallel-thread breakage (documented, not fixed)**: bri-net
    `content_identity::tests::bot_kinds_follow_the_manifest_file` fails — the test
    copies bot manifests from repo `packages/`, which a parallel thread restructured
    (`blockhead_bot`→`bot_blockhead`; `playground-stomper`/`playground-fizzer` moved
    to an `addon.json`+`content`+`server` layout, leaving no `package.json`/
    `bots.json` to copy → "missing its directory"). Its expectations are mid-edit in
    the working tree; unrelated to maps.
- **Move-time gaps (flag — do not decide)**:
  - **Lighting**: base `map-bundle-017` (61M, 859 files) carries
    `lighting-parameters.json` — keyed by the **legacy** mission ids and bound to the
    base bundle via `bundle_sha256` — plus 5 slug-named `lighting-volume-*.bin`
    (bedroom, bedroomdark, kitchen, kitchendark, tutorial). The 14 folders carry
    none, and `scene_loader` reads parameters/volumes from the **map root**, so after
    the move every folder map draws Dynamic with live sun/ambient only (runtime
    warning) and the 5 interiors lose their room lights. Copying the base file
    across does not work (sha binding + legacy keys). Sanctioned fix:
    `prepare_lighting` (`crates/render/src/bin/prepare_lighting.rs`,
    `cargo run -p bri-render --bin prepare_lighting -- <bundle-dir>`) per folder —
    decide at the move whether to bake before/after copying, or defer (functionally
    safe: `--check` skips parameter validation without a base bundle).
  - **Rollback**: `pre-surgery-backup.tar.gz` (2.5M) covers the weapons surgery
    only — it does **not** include `map-bundle-017`. Snapshot the bundle into
    `/tmp/opencode` before the move deletes it.
  - **Pinning** (step 8): rows for the 14 folders in `packages/default-addons.json`
    remain a product decision — flag, do not decide.
- The 14 scratch folders remain the verified source for the content move (step 7);
  engine steps 1-3 have landed, so the move is unblocked pending the flags above.

## Move prep audit — folder-bundle fidelity vs base (2026-12-14)

Probe-baking `map_bedroom` before the move surfaced two importer gaps and settled
the lighting question. All work below is scratch-level post-processing of the
imported folders; pinned tooling (`crates/addon-import`, `tools/*`) untouched.

### Evidence

- **Base sidecars are reproducible**: re-baking a copy of `map-bundle-017` with the
  current toolchain (`prepare_lighting --force`) regenerates the original
  `lighting-parameters.json` (14/14 maps) and all 5 volumes **byte-identical**.
  No toolchain drift; the bake path is sound.
- **Folder bake differed from base** (bedroom: 24 lights both, positions slightly
  off, volume differs from byte 1). Cause: `Bake::new` consumes the *loaded*
  `SceneData`, and the folder scene drops every `datablock_model` node
  (occluder geometry missing → seeded optimizer converges differently).
  Interior/terrain JSONs are byte-identical base↔folder; scoped `lighting`,
  `environments`, `waters` sections are equal per map. Lightmap selection
  (mission replacement vs embedded) is legacy-independent, so enrichment should
  restore bake parity — verify per map at the move.
- **Scene parity**: 10/14 folder scenes differ from base **only in `$.id`**
  (namespacing). The 4 datablock maps differ only in id / `asset`-null /
  behavior-props (bedroom family 26 entries, kitchen family 38).

### Gap 1 — datablock models unresolved (4 maps: bedroom, bedroomdark, kitchen, kitchendark)

Base pipeline (`crates/convert/src/map_bundle.rs:164-224`) parses `StaticShapeData`
declarations from v20 `server/scripts/allGameScripts.cs` (all 6 confirmed:
dummyPlayer, glassA, fluorescentLight, lightBulbA, LCD, LCDColon), resolves each
`datablock_model` node's `shapefile` (`~/…` → `base/…`, lowercased, `v20/` prefix)
into `node.asset`, and stamps `native_initial_sequence`/`native_behavior_pending`
(LCD→`time0`+clock, LCDColon→`blink`+colon, else damage/destruction/repair).
The pinned folder importer (`v20_map.rs`) has no datablock handling: nodes keep
`asset: null` + raw `datablock` property → `scene_loader` drops them
(`dropped_item` "not drawn"). In folders the bedroom glass panes, 5 clock parts,
bulb and colon would not draw, and `sim/map.rs` glass breakage metadata would be
lost (folder `static_datablocks` empty vs base's 6 entries).
Usage: bedroom/bedroomdark glassA×4, LCD×4, lightBulbA×1, LCDColon×1;
kitchen/kitchendark glassA×7, fluorescentLight×4, LCD×4, LCDColon×1.
Needed env shapes: glassa/lcd/lcdcolon/bulb1 (bedroom family),
glassa/fluorescentlight/lcd/lcdcolon (kitchen family) — 5-20 KB glbs each,
already content-addressed identically in `maps-pass-008`'s conversion store
(same pattern as the tree glbs the importer already copies per folder).
`stoveburner.dts` is **not** orphaned by the bundle removal: kitchen and
kitchendark folders already carry it (imported as a `static_model` asset).

### Gap 2 — terrain bump/detail texture records unlinked (4 maps: bedroom, kitchen, slopes, tutorial)

Folder terrains records carry `"bump.texture": null` / `"detail": null` plus
diagnostics like "Terrain detailtexture ./TTgrass01 is not packaged" — the
extension-less/case-differing reference (`./TTgrass01` vs `ttgrass01.jpg`) failed
to link. The hashed jpg files **are present in the folders**; base records are
ground truth (e.g. bedroom bump+detail → `add-ons/map_bedroom/ttgrass01.jpg` →
`6e1e99dc….jpg`; kitchen bump → `add-ons/map_kitchen/sand1.jpg` → `6d95d2c6….jpg`).
Verified per map: base-vs-folder terrain diffs are limited to the texture records
+ diagnostics, and every base-referenced file exists in the folder. Kitchen's base
record carries one authentic diagnostic ("RepeatTerrain is not authored…") that
must survive the replacement.

### Enrichment spec (scratch pipeline, pre-move)

1. 4 folders: resolve `datablock_model` assets + behavior properties per Gap 1
   (declarations read from the base bundle's own `static_datablocks` — no .cs
   parsing needed); copy the needed env glbs + `assets` entries; add base's 6
   `static_datablocks` entries + `static_script_sha256`.
2. 4 folders: replace `terrains[folder_id]` with base's `terrains[legacy_id]`
   (Gap 2 ground truth).
3. Re-bake lighting for all 14 folders (edit first: `bundle_sha256` fingerprints
   `bundle.json` bytes); compare parameters/volumes against base per map.
4. Note: python JSON round-trips differ from serde output by 1-30 bytes per
   edited file (float repr) — semantics preserved, formatting-only drift on the
   touched files.

### Upstream follow-up (flag for the thread owning `crates/addon-import`)

Both gaps are importer defects relative to the base conversion pipeline:
datablock resolution (`v20_map.rs` never reads StaticShapeData declarations) and
terrain texture linking (extension-less/case-differing refs). Pinned here — do
not fix in this thread; recorded for whoever owns the importer.

### Rollback material (verified)

- `/tmp/opencode/map-bundle-017-snapshot.tar.gz` — 17.4 MB, 860 entries (859
  files + dir), taken before any deletion.
- `/tmp/opencode/pre-move/packages.json` + `packages-disabled.json` — role-row
  edits are recoverable.
- Pre-existing: `pre-surgery-backup.tar.gz`, `pre-weapons/`, `phase-c-scratch/`.

### Enrichment execution (2026-12-14) — done, verified pre-move

- The first bake attempt failed on the 4 datablock folders: `Missing/ambiguous
  static material binding v20/base/data/shapes/environment/glassa.dts/0`
  (`scene_loader.rs:1146`). The importer had also skipped the **material
  bindings** and **texture records** for the assets the `datablock_model`
  nodes name — spec item 1 was incomplete: beyond the glbs + `assets` entries
  the folders need base's binding records (glassa ×1, lcd ×2, lcdcolon ×2,
  bulb1 ×2, fluorescentlight ×2), the 5 texture records (`glass05`, `base.LCD`,
  `green.LCD`, `white`, `black`; `textures` keys carry the file extension while
  binding `source`s do not) and the 5 png files. The kitchen-family scenes use
  `skinname: "green"`, so every base binding for a needed asset was copied, not
  only the skins the scenes happen to use. `scene_loader` reads the binding's
  hashed `texture` file straight from the map root; the `textures` map feeds
  `package-runtime` checks.
- `enrich-maps.py` extended (idempotent re-run): 7 bindings + 5 textures + 5
  pngs per folder; post-write verification confirms scene == base modulo id,
  binding coverage for every resolved asset, and texture-file presence.
- Re-baked all 14 folders: **parameters equal to base for all 14 maps** (folder
  sidecars keyed by folder ids); the 5 volumes have **byte-identical payloads**
  to base — the 64-byte header is the bundle's own `bundle_sha256` fingerprint,
  so headers differ by design (the base re-bake reproduced the originals).
- `bri-addon-check`: 14/14 pass on the enriched folders (its map check validates
  `StaticModel` nodes only; the datablock bindings are runtime requirements via
  `scene_loader`, enforced by the bake + the parity comparison above).

### Batch A completion (2026-12-15) — LOADABLE_MAPS fully retired

- `crates/sim/src/map.rs`: the `LOADABLE_MAPS` const deleted; `map_catalog.rs`:
  bundle maps list (`listed: true` — the real bundle held exactly the 14), the
  listing test redesigned as `lists_base_maps_then_add_on_maps`, the stale
  "not integrated yet" catalog error corrected.
- Client: test-only literal list `V20_MAP_IDS` (14 v20 mission ids, same
  order/values as the old const) in `testing/content_root.rs`; the Add-On map
  loop's description lookup matches `schema.maps[].mission` against the
  folder's `add-ons/<package>/` prefix; `map_for_save_folder` literal v20 ids;
  `loadable: !map_id.is_empty()`; the ignored native test builds its `vanilla`
  set by resolving `V20_MAP_IDS` through `canonical_id`.
- `save_host.rs`: local `SLATE` const; the loose-save fallback asks
  `maps.contains` (catalog-aware). `net/dedicated.rs` and the
  `foliage_scene`/`vehicle_first_person`/`night_qa` integration tests take the
  literals or `V20_MAP_IDS`.
- `main.rs`: per-source sidecar gate — every listed map root under
  `<root>/addons` must ship a valid `lighting-parameters.json` covering its
  map; any other root that ships one must be valid (covers the base bundle
  pre-move); a root outside `addons/` that ships nothing (map_creek) draws
  live sun. Yields "14 maps validated" in both pre- and post-move states.
- `lighting_probe`: `BRI_MAP` resolves off `paths.maps.listed()` (shortest
  containing id, exact legacy ids still answer `contains`), then
  `canonical_id` + `maps.root()`; `tests/content_root.rs` resolves each
  `V20_MAP_IDS` entry through `canonical_id`.
- Gates: `cargo check --workspace --all-targets` clean; sim lib 548 ✓
  (catalog 6 ✓); client lib 849 ✓; net dedicated 2 ✓; content_root
  synthetic ✓; pre-move `--check` → 15 maps / 14 validated / 115 fallbacks ✓.
- Parallel-thread breakage continues (documented, not fixed): bri-sim
  `body_switching` 3 failures — the other thread's `packages/playground/`
  restructure deleted content the playground mini-game settings reference
  (`UnknownContent`); same category as `bot_kinds_follow_the_manifest_file`.

### Move execution (2026-12-15) — done, all gates green

- One-shot `/tmp/opencode/c1-map-move.py`: snapshots all 9 touched files into
  `/tmp/opencode/pre-move/c1/` before the first write; refuses to run unless
  every precondition holds.
- Copied the 14 enriched folders → `content/addons/`; deleted
  `content/base/map-bundle-017/` (859 files, 61M); removed the
  `v20-map-bundle` row from `content/packages.json`.
- Boundary re-keys (lockstep, every count asserted): foliage bedroom
  `scene`+composite `id` ×4; weather storm+slopes `map_id`+composite `id` ×4;
  ambience tool data ×39 (palette 14, maps 14, priority-slots 11 — the latter
  feeds only the review exporter, not the recipe hash) + `selection()`
  literals ×3 (Storm rain bed, kitchen/kitchendark fridge); `palette.rhai`
  regenerated from `policy()`; receipt `maps`/`rules_files`/`recipe_sha256`
  refreshed — `problems()` clean.
- **Manifest discovery**: `PackageSet::load_root` auto-discovers installed
  Add-Ons only when `packages.json` is absent; when present, declared rows
  are authoritative. Added 14 rows (`side: shared`, `dir: addons/<pkg>`,
  1.0.0) beside the map_creek rows — the shape bootstrap would generate; the
  manifests' `provides` (`kind: map`, `<pkg>:map/<pkg>`) drive
  `content_identity::map_providers`. The first post-copy gate run showed
  1 map / 0 validated until the rows went in.
- Pinning decision resolution: no rows in `packages/default-addons.json`
  (as decided — not repo defaults); the generated `content/packages.json`
  rows are the installed state, like the other 55 Add-Ons.
- Post-move gates: `--check content` → 15 maps, 455 brick definitions,
  "Modern light parameters: 14 maps validated" (creek skips by design),
  115 fallbacks; `unittest discover -s tools` → 176 OK; `bri-addon-check`
  → 15/15 (14 folders + map_ambience).
- Fallback verification beyond the headline count: the pre- and post-move
  `fallbacks.json` rows are **identical item-for-item after the owner
  rename** `v20/add-ons/map_x/x.mis` → `map_x:map/map_x` (tutorial 77,
  creek 20, the rest 1-3 each) — nothing lost, nothing gained. The
  **CI-side allow list needs the owner renames**; no allow-list file lives
  in this repo.
- `crates/package/base-packages.json` deliberately untouched: it still
  declares `v20-map-bundle` for roots without a `packages.json` (the
  fallback manifest `publish_release.py` and the pinned addon-import tests
  read). The regeneration pipeline owns it — `docs/content-regeneration.md`
  now carries a status note that bootstrap must be re-wired (folder import +
  per-folder bake + manifest rows) before its next v20 run or it resurrects
  the bundle.
- Rollback: `/tmp/opencode/pre-move/c1/` (9 files) +
  `map-bundle-017-snapshot.tar.gz` + `pre-surgery-backup.tar.gz` — kept
  until the user confirms.
- Remaining: repoint batch B (content-dependent `#[ignore]` tests),
  cosmetic doc references (`tools/test_publish_release.py`,
  `docs/architecture/map-packages.md`), then C4 bricks.

### Bedroom-pair combine question (2026-12-15) — declined, keep V20 parity

- Observation: `map_bedroom` + `map_bedroomdark` look duplicative (two ~14 MB
  folders, same room). Measured: 9.4 MB byte-identical (8 glb meshes, 34
  textures, the 2.77 MB `interior.json`); the ~110 unique pngs per folder are
  **per-map baked lighting textures** (`bri-generated`, genuinely different).
  The kitchen pair has the same shape with a bigger shared core (18.3 MB).
- Decision: keep separate. The V20 reference install shipped them as two
  addons (`Add-Ons/Map_Bedroom`, `Add-Ons/Map_BedroomDark` — provenance
  strings, inventory audit, and the pinned `addon-import` reference data all
  agree); self-contained folders mean standalone installability; combining
  would break the legacy-id alias (`package == map_bedroomdark`, consumed by
  `render/tests/light_volume.rs` + save migration) and require bundle/sidecar
  merge + re-bake work. User confirmed: "keep V20 parity".

### C3 — Faces/decals moved into Add-On folders (2026-12-15) — done, verified

- **Move** (`/tmp/opencode/avatar-c3-move.py`): the 53 community-zip textures
  left their hashed names in `content/base/avatar-pack-002` for seven new
  family folders under `content/addons/` — face_default 19, decal_default 16,
  decal_jirue 8, face_jirue 5, decal_worm 2, face_mythbusters 2, decal_hoodie 1
  — as `textures/<source-name>.png` with C1-shaped `package.json` manifests
  (kind `texture`, ids `<pkg>:texture/<name>`, provenance notes). The ten
  remaining vanilla pack textures were renamed to readable paths mirroring
  their v20 sources (`shapes/…`). Every file sha256-verified before and after
  the move; catalog keys, the faces/decals id lists, checksums, dimensions and
  source strings are untouched — the UI's `AvatarData` is id-only and saves
  store ids, so nothing migrates.
- **Engine**: `bri_content::avatar::Texture` gained an optional `package`
  field (name grammar checked in `validate()`); `AvatarAssets::load` skips
  packaged entries; new `AvatarAssets::load_addon_textures(root, packages)`
  follows the `load_bodies` pattern — a missing package or folder is a
  `fallback::report`, a checksum/dimension mismatch an `add_on_fault`, and the
  avatar simply draws without the dropped image. Wired before `load_bodies` at
  both production call sites (`app/load.rs`, `app/addons.rs`); the
  `Avatar::content()` test fixture resolves the real package set like the game
  does. `avatar_material_bundle` gained `package: None` (its layout is
  unchanged — divergence documented in `docs/content-regeneration.md`).
- **Listing**: seven `content/packages.json` rows (`side: shared` — `texture`
  is in neither `CLIENT_KINDS` nor `SERVER_KINDS`, so the manifest rule gives
  shared, and `bri-addon-check` confirms "Runs on: everyone"); no
  `default-addons.json` rows (C1 precedent: installed state, not repo
  defaults). Picker thumbs in `ui-pack-005` are unaffected.
- **Gates** (2026-12-15, isolated runs): `cargo check --workspace
  --all-targets` clean; bri-client lib 850 ✓, bri-content lib 188 ✓, including
  the new `an_add_on_s_face_and_decal_textures_load_from_its_folder`; ignored
  content-variant avatar tests 32 of 34 ✓ — both texture-binding tests pass
  against the real moved pack once the fixture resolved the Add-On textures;
  `--check content` → 15 maps, 455 brick definitions, 14 maps lit,
  `Fallbacks: 115`, exit 0; `bri-addon-check` OK 7/7 on the new folders;
  `unittest discover -s tools` → 176 OK.
- **Pre-existing failures (documented, not fixed)**: the ignored
  content-variant tests `crouching_does_not_restart_when_a_crouched_player_lands`
  and `an_accepted_jump_is_additive_over_the_root_stance` fail on gait-timing
  assertions that never touch images. An A/B run — engine and content reverted
  to the pre-C3 snapshots, tests re-run — reproduces both failures identically,
  so they predate C3 (other uncommitted tree changes, or stale push-gate-only
  tests). The parallel-thread breakage (`content_identity` bot-kinds test,
  `body_switching`) is unchanged.
- **Rollback**: `/tmp/opencode/avatar-c3/` — the pre-move pack, `packages.json`
  and the five engine files — plus the move script; kept until the user
  confirms.
- **Remaining**: repoint batch B tests, then C4 bricks → C2 environments
  (C3 was pulled forward at the user's request).

### C2 — Environments moved into Add-On folders (2026-12-15) — done, verified

- **Move** (`/tmp/opencode/env-c2/c2_move.py`): the 108 hash-named Steam
  textures left `content/base/environments-001` for twenty family folders
  under `content/addons/` — 11 `sky_*`, 5 `ground_*`, 4 `water_*` — as
  V21-flat lowercase basenames (`cloudy02.jpg`, `lava-thumb.jpg`), each
  folder self-contained beside its `package.json` (C3 manifest shape,
  provenance notes). The five cross-family shared pictures are duplicated
  per family as V21 does (108 unique files → 114 family copies). The one
  vanilla picture left its hash for a readable `snow.png` in the pack.
  Every byte sha256-verified against the catalog before, during and after;
  entry ids, labels, source strings, checksums and dimensions untouched, so
  the preserve-vs-migrate question never arose.
- **Catalog**: `environments.json` stays the single index — all 32 entries.
  A new optional `package` field on picture entries names the Add-On folder
  the picture resolves from; 148 of the 150 entries carry it (snow stays in
  the base pack, referenced twice as drop and splash).
- **Engine**: `bri_content::environment::Image` gained `package` (grammar
  checked by the new `package_ok` in `Environment::validate`,
  `LensFlare::validate` and `environment_pack`'s image validator);
  `bri_render::environment_choices` gained `Addons { root, set }` with
  `dir(id)`, `Choices::load(root, pack, addons)`, and `image()`/
  `append_sky()` resolve packaged pictures from their folders while
  unpackaged ones stay beside whatever names them — a packaged picture with
  no content root is an error, never a fallback. The client scenery worker
  builds `Addons` from the content paths; the `scene_snapshot` binary reads
  a new `BRI_CONTENT_ROOT`. Map-bundle skies and the bundle loader pass no
  Add-Ons (theirs are never packaged). Compile-forced `package: None`
  additions reached the pinned `addon-import` constructors (user-approved
  collateral) and test fixtures across content/convert/render/sim/client.
- **Manifest kind — deviation from the C3 shape**: provides use
  `kind: "image"` with `<pkg>:image/<name>` ids, not `texture`. The package
  runtime PNG-validates every `texture` provide, and 94 of the 114 V21
  files are JPEGs — `bri-addon-check` failed the folders and `--check`
  warned per file. `image` kind is "decoded by the client that draws it"
  (the environment catalog decodes through the image crate), and the side
  rule still gives shared: neither list holds it.
- **Listing**: twenty `content/packages.json` rows (`side: shared`); no
  `default-addons.json` rows (C1/C3 precedent: installed state, not repo
  defaults).
- **Gates** (2026-12-15): `cargo check --workspace --all-targets` clean;
  bri-client lib 850 ✓, bri-content lib 189 ✓ (new
  `sky_images_name_addon_folders_the_packages_way_or_none`, plus the lens
  flare's package line), bri-render lib 113 ✓ (new
  `packaged_pictures_resolve_from_the_content_root`); `--check content` →
  15 maps, 455 brick definitions, 35/35 save pictures, 14 maps validated,
  `Fallbacks: 115`, exit 0, no texture warnings; `bri-addon-check` OK 20/20
  on the new folders; `unittest discover -s tools` → 176 OK.
- **Pre-existing / parallel (documented, not fixed)**: `--check content`
  still warns about `brick_demianscbfix` (a `packages.json` row whose
  folder is not on disk — pre-existing local state, far above the C2 rows)
  and the Fluidity/Creek/Halloween port gaps (parallel-thread territory).
- **Rollback**: `/tmp/opencode/env-c2/` — the pre-move pack,
  `environments.json`, `packages.json`, the pre-move engine files and the
  move script; the engine edits are tracked-file changes on
  `content-restructure`, so `git checkout` restores them too. Kept until
  the user confirms.
- **Remaining**: repoint batch B tests, then C4 bricks.

### C4 — Prints moved into Add-On folders (2026-12-15) — done, verified

- **Move** (`/tmp/opencode/prints-c4/c4_prints_move.py`): the 77 stock
  prints / 154 files left the base `brick-materials.json` for six family
  folders under `content/addons/` — `print_1x2f_blpremote` 2,
  `print_1x2f_default` 8, `print_2x2f_default` 7, `print_2x2r_default` 6,
  `print_2x2r_monitor3` 1, `print_letters_default` 53 — each a
  self-contained `assets/prints.json` + `assets/prints/` images with a
  C1-shaped manifest (single `prints` provide). The pre-existing
  `print_modter_default` (22 prints) already followed this shape, so the
  merged client scope is 99 prints. The base bundle keeps its five
  surfaces and evidence; every file sha256-verified before and after.
- **Listing**: seven print rows in `content/packages.json` (129 rows
  total); no `default-addons.json` rows (C1/C2/C3 precedent: installed
  state, not repo defaults).
- **Repoint**: consumers reading the base bundle directly now merge the
  providers: sim `tests/common::merged_materials` (mirrors
  `bri_net::content_identity::brick_materials_with` — sim cannot depend
  on net) feeds `events_native` + `pong`; `tool_catalog`'s native-inputs
  test merges inline with its pins moved 77→99; client `brick_fixture`
  loads via `BrickMaterials::load_with` + `print_providers`,
  `print_selector` + `default_add_ons` via `brick_materials_with`, and
  the gallery pins 99. `tool_ui` needed nothing (synthetic tests).
- **Regeneration caveat** (`docs/content-regeneration.md`): the
  `brick_material_bundle` step still writes every converted print into
  the base bundle — a rerun recreates the duplication, so re-split after
  regenerating. `tools/verify_brick_materials.py` audits the pre-move
  conversion output (documented, not fixed).
- **Gates** (2026-12-15): `cargo check -p bri-sim -p bri-client
  -p bri-vehicles --tests` clean; bri-sim green except the documented
  `body_switching`; the ignored `native_dedicated` tool-catalog pins ✓;
  `events_native` ignored ✓; bri-client lib 850 ✓; `unittest discover
  -s tools` → 176 OK; `--check content` with the release binary →
  15 maps, 455 brick definitions, 35/35 save pictures,
  `Fallbacks: 115`, exit 0, no print/material warnings. Pong's seven ignored tests fail on
  `v20.projectile.pongprojectile` binding validation — an A/B run with
  the pre-repoint file reproduces them identically, and the projectile
  now lives in `addons/projectile_pong` (weapons-thread territory).
- **Rollback**: `/tmp/opencode/prints-c4/` — the pre-move
  `brick-materials.json`, `packages.json` and the move script; kept
  until the user confirms.

### Vehicles stub removal (2026-12-15) — done, verified

- **Removal**: the hollowed `content/base/vehicles-pack-012` stub is
  deleted, with its rows from `content/packages.json` and
  `crates/package/base-packages.json` (the base pin in
  `crates/package/src/packages.rs` moved 19→18). The runtime merges the
  providers' `assets/vehicles.json` in `packages.json` order instead:
  nine packages provide vehicles — the eight reference families plus
  `steel-ball`'s own Ball definition (12 merged definitions, 39
  animation aliases, no duplicate ids).
- **Engine**: `ContentPaths.vehicles` is an `Option` (`role().ok()`);
  `load_with`/`load_horse` take an optional base; `Pack::empty()` merges
  with the provider parts; net's testing `package()` invents an entry
  when the base role is missing; `old_saves` falls back to
  `{"definitions": []}` (the pre-existing addon-alias gap, documented);
  `perf_probe` uses `paths.vehicle_pack()`; stale `v20-vehicles` deps
  dropped from six manifests, `defaults.rs` and the stand-in-plane
  fixture.
- **Probes repointed**: `crates/vehicles/src/merge.rs` gained a
  `#[cfg(test)] load_native` the ignored probes (`muzzle`, `tires`,
  `world`) load through; `tests/common` exposes `content_root` /
  `content_parts` / `content_pack`, and `native.rs` verifies each part
  against its own folder (`verify_assets` is not stamp-aware) with the
  definition pin moved 11→12 for `steel-ball`; client `tire_spray` and
  `v20_fidelity` merge via `bri_client::testing::vehicle_parts`.
- **Pinned crates (documented, not fixed)**: `addon-import`'s
  `reference.rs` still maps the `"vehicle"` family to the reserved id
  `v20-vehicles`; `audio-import`'s `("vehicle_", "vehicles")` pair is a
  folder-family label, not a package reference.
- **Gates** (2026-12-15): `cargo check` clean (above); bri-vehicles
  fully green including every ignored probe; bri-sim green except the
  documented `body_switching`; `unittest discover -s tools` → 176 OK.
  The client integration suite was stopped mid-run by decision (the
  user's testing artifact is `target/release/bri-client`, built
  separately): its lib suite (850 ✓) and the completed targets showed
  only the pre-existing synthetic gait/respawn failures;
  `horse_riding_render`/`multiplayer` errored without assertion output
  under parallel load and were not re-run. `--check content` with that
  release binary → exit 0 and no vehicle-related warnings (only the
  documented pre-existing Add-On gaps).
- **Rollback**: `/tmp/opencode/vehicles-removal/` — the pre-move pack,
  the package rows and `base-packages.json`; kept until the user
  confirms.

### Geometry pack unhash (2026-12-15) — done, verified

- **What**: the user asked for readable names in
  `content/base/maps-pass-008` (the base geometry pack: 359 converter
  records, 719 hash-named files + `manifest.json`). All 719 files were
  renamed stem-by-stem: the lowercase slug of the record's `virtual_path`
  basename, a parent-directory prefix on collision (`ramps-4x2ramp`), a
  grandparent prefix after that; zero numeric suffixes were needed. The
  five `.interior.json` + `.source.dif` pairs and every `.source.json`
  sidecar follow their stem. File bytes untouched.
- **Rewritten in lockstep**: the manifest's 357 `output` fields and the
  154 `native_mesh` bindings in
  `content/base/stock-catalog-004/catalog-audit.json`
  (`Definitions::load_on` joins those bare filenames into the geometry
  directory). Exact filename-string replacement, so both files keep their
  formatting and re-parse clean. `stock-catalog.json` and
  `native-collisions.json` carry no pack stems.
- **Left alone by design**: all 21 map/vehicle bundles — their 67
  pack-stem references all resolve to local copies inside their own
  folders (verified, 0 unresolved), and the 106 hash-named local copies
  in the Add-On/extra-pack folders keep their names; the weather pack's
  `sources[]` and its fourteen `.source` files are import-time provenance
  (`WeatherPack::load` reads only `weather.json` and textures —
  `crates/weather/src/content.rs`); `map_forest`'s
  `import-generation.json`/`import-report.json` have no runtime reader.
- **Guards**: no crate or test references a pack stem (the 64-hex
  literals in `crates/` are a comment, sha256 test vectors, and the
  ignored foliage native tests, which read the `map_bundle` role's local
  scene copy); nothing validates filename shape.
- **Gates**: content sha256 identical old→new for all 719 files; 720
  files in the pack, none hash-named; `--check content` with
  `target/release/bri-client` → 15 maps, 455 brick definitions, 35/35
  save pictures, 14 maps lit, `Fallbacks: 115`, exit 0 — full baseline.
- **Regeneration**: `bri-convert` still emits hash names; the rename does
  not survive a geometry rerun (noted in `docs/content-regeneration.md`).
- **Rollback**: `/tmp/opencode/unhash-maps-pass-008/` — the pre-rename
  pack copy, the pre-rename `catalog-audit.json`, and `rename-map.json`
  (old stem → new stem + virtual path); kept until the user confirms.

### Brick-provider move + ui-pack icon cleanup (2026-12-15) — done, verified

- **What**: the user asked to finish the base/Add-On split for bricks and
  prune dead Add-On icons ("steps 1–3"). The last 16 movable
  Add-On-sourced bricks left `content/base/`: the 9 Large Cubes (4x/8x/16x/
  32x/64x cube + 8x/32x water, 8x river, 8x rapids), Checkpoint, Teledoor,
  and the five `Brick_Halloween` root bricks (4 pumpkins + gravestone).
  Three new provider folders were created (`brick_large_cubes`,
  `brick_checkpoint`, `brick_teledoor` — each a complete
  `assets/brick-catalog/` with `stock-catalog.json`, `catalog-audit.json`,
  `native-collisions.json`, `brick-icons.json`, `icons/`, the moved
  `.brick.json` + `.source.json` and a `package.json`), and the existing
  `brick_halloween` provider grew from 16 to 21 bricks. All 32 geometry
  files moved out of `maps-pass-008` (manifest 359→343 records,
  `converted` 357→341). **Brick ids kept verbatim** (`v20/brick/...`) so
  `worlds-pass-006` (8x/16x/32x cube refs) and the treasure scripts still
  resolve; `Definitions::load_with_geometry` merges the extras into every
  world/session, so placement is unchanged.
- **Exception kept**: the 2 `Brick_Treasure_Chest` bricks stay in base —
  `brick_treasure_chest` sits in `content/packages-disabled.json`, and
  `kind_providers` (`crates/net/src/content_identity.rs`) only scans
  *enabled* `packages.json` rows, so a provider there would never load.
- **Base trims**: stock catalog 154→138 bricks; `catalog-audit.json`
  `resolved_meshes` 154→138 with `brick_count`/`native_collision_bodies`
  138 and `hidden_definitions` 4→1 (only the chest-open entry remains —
  the three pumpkin-face entries moved with their bricks);
  `native-collisions.json` 154→138 bodies. The moved bricks' hiddenness
  travels inside the entry fields (`selectable()` is display/category driven).
- **ui-pack cleanup**: 106 `add-ons/*` image keys deleted from
  `ui-pack.json` (547→441 images, 174→68 Add-On keys) — the 13
  brick-bound icons moved into the four providers' `brick-icons.json`,
  and 93 dead duplicates went with their files: 12 `brick_arch`, 4
  `brick_v15`, 74 `print_*` letters. Every deleted print/arch/v15 key is
  covered by an **enabled** folder merge (`brick-icons.json` /
  `prints.json` via `print_icon_key`), and the merges overwrite the same
  schema keys at load, so the base copies were shadowed duplicates. Kept:
  67 internally live keys (ui-pack `layouts`/`maps` sections: decals,
  faces, map thumbs — incl. the two crates-hardcoded
  `print_letters_default/icons/b` and `decal_default/thumbs/medieval-tunic`
  contexts) + the treasure-chest key. Empty leftover family dirs pruned.
- **Guards**: mesh identity (`mesh.id` == catalog `mesh_id`) re-checked per
  brick; moved files sha256-verified against the snapshot; icon sha256s
  checked pre-move; dead-set recomputed as Add-On keys − internal-live −
  catalog-bound (93) with family assertions; `packages.json` is not
  sorted, rows inserted after the `brick_halloween` anchor.
- **Gates**: `--check content` (`target/release/bri-client`) → exit 0,
  15 maps, **455 brick definitions (unchanged** — the 16 now load via
  providers), 35/35 save pictures, 14 maps lit, `Fallbacks: 115`, Add-On
  health 11 problems (known noise) — full baseline. `unittest discover -s
  tools` → 176 OK (1 skipped). `verify_menu_images` only checks screenshot
  keys — untouched.
- **Regeneration**: `bri-convert` re-emits these 16 bricks into the base
  catalog + hash-named `maps-pass-008` geometry and rebuilds the full
  ui-pack icon set; the moves are manual post-processing (noted in
  `docs/content-regeneration.md`).
- **Rollback**: `/tmp/opencode/bricks-addon-move/` — pre-move manifest,
  the 32 moved geometry files, pre-edit base JSONs, pre-edit
  `packages.json`, the pre-merge halloween `brick-catalog/` tree, and the
  full pre-trim `ui-pack images/add-ons` tree; kept until the user
  confirms. (Three earlier snapshots also pending: `prints-c4/`,
  `vehicles-removal/`, `unhash-maps-pass-008/`.)
  (Those four snapshots were deleted 2026-12-15 after user confirmation.)

### Base type tree + full unhash (2026-12-15) — done, verified

- **What**: the last 17 pack directories in `content/base/` moved into a
  V20-style type tree — `bricks/{catalog,geometry,materials}`,
  `client/{ui,avatar}`, `effects/{library,runtime,weather,foliage,environments}`,
  `weapons/{pack,items,debris}`, `worlds/{saves,tutorial}`,
  `data/{audio,events}` — and every remaining hash-named file in base
  (224 across 11 directories) got a readable name. Role→dir is purely
  config-driven (`role_dir` reads `dir` from the package rows), so the move
  needed no engine changes: 17+17 `dir` rewrites in `content/packages.json`
  and `crates/package/base-packages.json`, then 130 token replacements across
  53 files (crates code/tests/READMEs, `tools/map_ambience/maps.json`,
  pack-internal docs, the three brick-provider migration notes).
  `base/map-bundle-017` is listed in `base-packages.json` but exists nowhere
  — flagged, not renamed (nothing to point at).
- **Naming rules** (mirroring the v20 sources, as in the audio/avatar/
  environments/geometry passes): worlds saves take their stem from
  `report.json`'s `source` (`Bedroom/Demo Pong.bls` → `Demo Pong.world.json`,
  `.jpg`, `provenance/Demo Pong.source.bls`; 36 stems, zero collisions);
  effects textures take their id's last two segments (`particles-dot.png`,
  `lighting-flare.jpg` — bare basenames would lose the category); items take
  the binding key's basename (`models/brickweapon.glb`,
  `textures/hammer.png`, no collisions); weather textures `rain.png` /
  `water_splash.png` / `snow.png`; tutorial textures reuse their material
  keys verbatim (`gray50.png`) — the 8 textures were reverted to
  `<sha>.<ext>` names on 2026-12-15 because the runtime verifies a
  texture against the sha its filename encodes (see the speedkart
  record below), shapes `target.glb`-family, worlds
  `Tutorial_Part1/2.world.json`, provenance `target-setup.source.txt` (its
  sha is the report's `target_setup_sha256`); `.source` sidecars get
  `<folder>_<basename>.source` (events `Brick_Teledoor_server.cs.source`;
  weather's two `native/map-bundle/<hash>.scene.json` sources identified via
  `docs/audits/content-base-inventory.md` + the addons' `bundle.json` →
  `map-bundle_map_slate_storm_revised.scene.json.source`,
  `map-bundle_map_slopes.scene.json.source`); the 7 provenance `.bls` the
  inventory audit already recorded as "<unknown original .bls (orphan
  provenance copy)>" became `orphan-<hash12>.source.bls`.
- **Lockstep rewrites** (10 JSONs; every replacement occurrence-count
  asserted, every rename sha256-verified old→new): worlds `report.json`
  (36 `file` fields + 35 `event_binding.worlds[].file`), tutorial
  `tutorial.json` + `report.json` (14 tokens each), both `effects.json`
  (18 each), runtime `manifest.json` (18 `file` fields + `library_sha256`
  recomputed over the rewritten effects.json — `EffectsPack::load` verifies
  it), items `presentation.json` (37), `weather.json` (16), events
  `catalog.json` (5), `foliage.json` (2). Untouched on purpose: bare-sha
  provenance fields, world-json `source_sha256`, `bounds-evidence.json`
  (bare shas only, no consumers), `weapon-source-proof.json`'s
  `base_library_sha256` (historical — matches neither live effects.json),
  weather `sources[].path` strings (historical source paths, 2 still
  hash-named), the addons'/extra-pack's own identical-content hash-named
  files (their copies, not base references — every external hit of a
  224-name sweep classified), and all dated records.
- **Code edits** (ignored generated-content tests only; not runnable under
  the no-build policy, edits are name-swap minimal): `crates/sim/tests/pong.rs`
  `PONG` → `"Demo Pong.world.json"`, `slides.rs` `SLIDES` →
  `"Mr.Block's Slides.world.json"`, `crates/client/tests/old_saves.rs` two
  provenance lookups `{sha}.source.bls` → source-stem names. `pong.rs` also
  carries the parallel C4 thread's `merged_materials` change — untouched.
  `tools/test_gate.py`'s stamp fixture needed one fix in the move phase:
  `stamp_path()` uses `PurePosixPath(dir).name`, so the nested
  `worlds/saves` stamp is `catalog.json`-style single-segment — the fixture
  token rewrite had produced a nested path and was corrected.
- **Gates**: `--check content` (`target/release/bri-client`) → exit 0,
  15 maps, 455 brick definitions, 35/35 save pictures (jpg stems follow the
  renamed worlds via `world_picture()`), 14 maps lit, `Fallbacks: 115`,
  Add-On health 11 problems (known noise) — full baseline, twice (after the
  move and after the unhash). `unittest discover -s tools` → 176 OK
  (1 skipped), twice. Post-unhash census: 0 hash-named files in base,
  1591 files unchanged.
- **Regeneration**: every generator (`bri-convert`, `import_saves`,
  `tutorial_pack`, `fx-import`, `weather-import`, events tooling) still
  emits flat hash-named packs, and `regenerate_content.py` resolves dirs
  from `base-packages.json` — noted in `docs/content-regeneration.md`;
  re-wire before the next v20 run.
- **Rollback**: `/tmp/opencode/base-restructure/` — `base/` + both package
  listings as they were before the move, and `post-move/base/` as it was
  before the renames; scripts `/tmp/opencode/base-restructure-move.py` and
  `/tmp/opencode/base-restructure-unhash.py`. (Deleted 2026-12-15 after
  user confirmation — gates green at baseline and the `content/addons`
  audit below came back clean.)

### `content/addons` audit + branch cleanup (2026-12-15) — done

- **Audit** (read-only, at the user's pull): all 104 `content/addons`
  folders classified against the references (`.research/reference/source
  code/{v20,v21}/Add-Ons/` — 81 + 120 zips) and `docs/vanilla-reference-
  files.json`. 38 folders carry sha256 receipts and **all 38 re-verified
  against the reference zips this session — every match** (30 in both
  references, 8 v21-only: `bot_hole`, `bot_shark`, `bot_zombie`,
  `brick_doors`, `brick_modter_*` ×3, `print_modter_default`;
  `weapon_gun`'s receipt names the v20 zip — the v20/v21 zips differ and
  the receipt is correct). 29 further folders are name-traceable v20
  imports without sha receipts (14 maps, `brick_checkpoint`/
  `brick_large_cubes`/`brick_teledoor`, decals, faces, prints — all covered
  by the 81-entry vanilla-reference manifest). 20 ground/sky/water folders
  cite "Blockland (Steam) Add-Ons/X" — names match the v21 zips but no sha
  receipts exist (the weakest provenance point; noted, not acted on).
  5 community zips sit outside both references (`gamemode_slayer(_ctf)`,
  `tool_fill_can`, `tool_grapplerope`, `tool_newduplicator`; import
  receipts pin the zip shas, the zips are not kept in the checkout).
  11 are original/generated/adapted — including `bot_blockhead`, whose
  absorbed `Bot_Blockhead` import receipt ✓ matches the v21 zip, and
  `map_ambience`/`npc_popculture` with generated receipts. The 17 v20 +
  26 v21-only reference Add-Ons **not** imported are correctly absent
  (SpeedKart family deferred as planned). `rule-workshop-toys` now lives
  in `content/extra-pack/` (moved in an earlier pass, per the dedup
  progress doc). Nothing in `content/addons` needed deleting.
- **Cleanup** (user decision): `crates/client/tests/old_saves.rs` deleted
  — all 3 of its tests were `#[ignore]`d generated-content tests.
  `pong.rs`/`slides.rs` **kept**: each mixes ignored `content()` tests
  with active `synthetic()` tests (2 + 3) that run under `cargo test` and
  never touch renamed content, and `pong.rs` carries the parallel C4
  thread's uncommitted `merged_materials` work. The deleted file's diff
  (plus both kept files' current diffs) is preserved in
  `/tmp/opencode/deleted-generated-content-tests.patch` for recovery.
  `/tmp/opencode/base-restructure/` (464M), the move/unhash scripts and
  this session's census lists deleted after confirmation; older scratch
  from earlier passes left in place. Gates after cleanup: `unittest
  discover -s tools` → 176 OK (1 skipped).

### speedkart-pack registration + release build + tutorial-texture fix (2026-12-15) — done

- **speedkart-pack**: arrived via sync with **all 172 files carrying a
  conflict suffix** (`.sync-conflict-20261215-002924-DO3XN32`, single
  generation; `.research/speedkart-pack` is an empty skeleton). Stripped
  the suffix from every filename (no target collisions) and registered
  4 rows in `content/packages.json` (132→136, ids/versions from the
  manifests, co-located convention): `gamemode_speedkart` (shared),
  `gamemode_speedkart-rules` (server), `speedkart-karts` (shared),
  `server_servermusic` (server). Two stale deps dropped from the rules
  manifest per the precedents above: `v20-vehicles` (reserved id, the
  base vehicles pack is gone) and `blockhead_bot` (renamed to
  `bot_blockhead`, already listed). All remaining deps, the companion
  and the report's 7 track files verified against the registry/tree.
- **Build**: `cargo build --release -p bri-client --bin bri-client`
  clean in 2m21s despite the parallel threads' ~193 modified crate
  files; `target/release/bri-client` refreshed.
- **`--check content`** (with the pack live): exit 0 — 15 maps, 455
  brick definitions, 35/35 save pictures, 14 maps lit, Fallbacks 115,
  all identical to the post-unhash baseline. Add-On health 11→12: the
  new entry is `gamemode_speedkart-rules` needing `brick_demianscbfix`,
  a genuine dep on the add-on whose folder is missing from this
  checkout (already baseline noise). Left as-is: the rules/HUD/modes
  stay out until that pack is restored; karts, tracks and music load.
- **Tutorial-texture regression found + fixed**: the unhash had renamed
  the 8 tutorial pack textures to their material keys, but
  `crates/client/src/tutorial_targets.rs::texture` verifies each
  texture against the SHA-256 **its filename encodes** — startup
  warned "Tutorial targets will not be drawn: Invalid native SHA256"
  (invisible to the gate's counts; the practice still runs, targets
  just go undrawn). Fix: the 8 textures reverted to `<sha>.<ext>`
  names (content sha256-verified before/after) and the 16 identity
  tokens rewritten in `tutorial.json` + `report.json` (one occurrence
  each, asserted). The warning is gone and every other output line is
  byte-identical. Shapes (`target.glb` family) and worlds stay
  descriptively named — both load by path with no filename-sha
  contract. So base now keeps 8 deliberate hash-named files.
- **Gates after the fix**: `--check content` exit 0 (metrics above);
  `unittest discover -s tools` → 176 OK (1 skipped).

### First-real-launch sweep bricked both machines; stopgap + restore (2026-12-15) — done

- **Incident**: the first real `--run` (00:35:25,
  `session-20261215-083525.log`) executed `add_on_choices::restore()`;
  the machine-local choices file carries `"defaults": true`, so
  `add_ons::defaults()` turned **off every enabled pack that is not
  reserved (`v20-*`), a named default, or a companion** — registry
  136→57 rows, ~79 packs moved to `packages-disabled.json`. Two swept
  packs are hard startup requirements: `print_letters_default` (the
  only provider of `Letters/A`, `tool_catalog.rs`) and `vehicle_horse`
  (the only provider of `v20.vehicle.horsearmor`, `avatar.rs::load_horse`
  via `app/load.rs`) → "Native tool catalog requires the original
  Letters/A default", then "Vehicle pack has no HorseArmor".
  Chicken-and-egg: startup fails before the Add-On menu exists, so the
  packs cannot be re-enabled in-game. `--check` never runs `restore()`,
  which is why every gate stayed green through the brick. The laptop
  inherited the rewritten registries via sync and failed identically
  (00:40:59) — not a sync divergence.
- **Stopgap** (no rebuild, reversible): both rows re-inserted into
  `content/packages.json` (after `print_modter_default`), removed from
  `packages-disabled.json`, and pinned `"print_letters_default": true` /
  `"vehicle_horse": true` in the machine-local `add-on-choices.json` —
  the true choices replay right after the defaults sweep, so both
  survive every future `--run`.
- **Restore pass** (user's decision: the minimal set): the 14 swept map
  packs (`map_tutorial`, `map_bedroom`, `map_bedroomdark`, `map_construct`,
  `map_destruct`, `map_halloween_slate`, `map_kitchen`, `map_kitchendark`,
  `map_skylands`, `map_slate`, `map_slate_desert`, `map_slate_sea_revised`,
  `map_slate_storm_revised`, `map_slopes`) plus `brick_arch`/`brick_v15`
  (the 18-brick count delta), then `brick_checkpoint`/`brick_teledoor`
  (1 brick each — the remaining 2-brick delta; teledoor is referenced by
  speedkart's `harbor.world.json`, and both ids are engine Special roles,
  `definitions.rs:403-404`). All 20 pinned `true` in choices. Registries
  final: **77 enabled / 125 disabled / 127 choices**. The other ~59
  swept packs (explicit `false` choices included) stay off, per the
  user's scope.
- **Gate**: `--check content` exit 0 — **15 maps, 455 brick definitions,
  35/35 save pictures, 14 maps lit, Add-On health 12**: byte-for-byte the
  pre-incident baseline. Fallbacks 168 vs the baseline 115: the delta is
  exactly 53 "its Add-On `X` is not in the package list" dropped_items
  (face_default 19, decal_default 16, decal_jirue 8, face_jirue 5,
  decal_worm 2, face_mythbusters 2, decal_hoodie 1) — still-on worlds
  referencing swept-off cosmetic packs. Benign drop notices; they vanish
  if those packs are re-enabled in-game. The other 115 entries (52
  unadapted-drawn, 48 no-collision, 15 no-surface) match the baseline.
- **Process note**: the first `vehicle_horse` surgery validated an
  in-memory string and printed success **without ever writing the file**;
  caught by registry mtime + on-disk grep, redone with write + read-back
  verification. Every registry/choice write in this record was
  read-back-verified the same way.
- **Laptop**: sync `content/packages.json` + `content/packages-disabled.json`,
  then patch its machine-local choices file (the 20 `true` entries;
  snippet given in chat) and `--check`. A laptop with no choices file at
  all runs no sweep, so the synced registries are final there as-is.
  **Verified 00:53:58** (`session-20261215-085358.log`): `--check` passed
  with numbers identical to the desktop (15 maps, 455 bricks, 35/35,
  14 lit, health 12, Fallbacks 168). Notably the laptop's choices file
  already held all 20 pins (127 total, patch was a no-op) — the user's
  sync carries `~/.local/share/blockland-reimagined/` too, so a real
  launch there is sweep-safe. The laptop shell is **fish**: bash
  here-documents fail (`Expected a string, but found a redirection`);
  the patch was delivered as a `python3 -c '...'` single-quoted block.
- **Permanent fix** (parallel-thread territory; their WIP untouched):
  add the two required packs to `packages/default-addons.json`
  (`include_str!` forces a rebuild; `listed()` demands exactly one of
  `path`/`original`/`generated` per entry; both packs live in
  `content/addons`, not `packages/`), or soften the hard bails in
  `tool_catalog.rs`/`avatar.rs`, or reserve ids for packs supplying
  required definitions. The sweep itself — `defaults:true` turning off
  every pack the registry doesn't name — is the design flaw that bricked
  both machines.

### Avatar-mesh panic on the first drawn frame; guarded face/decal fallback (2026-12-15) — done

- **Crash**: the first real playtest after the restore died on the
  laptop (08:56:02, `crash-20261215-085602.txt`): Rust panic "no entry
  found for key" at `crates/client/src/avatar.rs:958` inside `mesh()`,
  called from `advance_world_presentation` (`app/frame.rs:1257`) — the
  first frame that draws the player. The desktop binary carries the same
  bug; `--check` never draws a frame, so every gate stayed green.
- **Mechanism**: the machine-local `settings.json` keeps
  `$pref::Avatar::DecalName: "hoodie"`. `appearance_from_prefs` feeds it
  to `Package::resolve`, which validates face/decal only against
  `avatar.json`'s `faces`/`decals` lists — those still name every Add-On
  entry regardless of pack state, and bare leaf names are accepted, so
  "hoodie" resolves to `add-ons/decal_hoodie/hoodie`. But
  `load_addon_textures` drops the 53 Add-On textures whose packs are off
  (exactly the "not in the package list" fallbacks above), so the id is
  absent from `self.images` and the raw index panicked. The base defaults
  (`smiley`, `AAA-None`) carry no `package` field and are always loaded;
  only a customized face/decal pref (or a replicated remote look) could
  reach the panic.
- **Fix** (user-directed; `crates/client/src/avatar.rs` is
  parallel-thread WIP, so the edit is minimal and surgical): `mesh()` now
  guards the lookup — a missing image falls back to the package default
  for that slot (face → `defaults.face`, decal → `defaults.decal`,
  matched full-or-leaf case-insensitively like `resolve`'s own matcher),
  reports a `dropped_item` fallback naming the pack ("its Add-On is not
  enabled, so the default decal stands in"), and errors with context
  instead of panicking if even the default were missing. The saved pref
  is untouched: re-enabling `decal_hoodie` in-game restores the hoodie
  decal with no settings edit. The `body_mesh`/horse path was checked
  and is safe (its outfit carries empty face/decal; it only indexes the
  body's own material images). `mesh()` runs only when an appearance
  changes (frame.rs caches per owner), and the fallback store dedupes by
  key, so the report fires once per unique drop, not per frame.
- **Verification**: `cargo check -p bri-client` clean; release rebuild
  done on the user's go-ahead (01:05:51, 6m15s, only `avatar.rs`
  differs from the 00:32 binary — no other crate/package file changed
  since). `--check content` with the new binary: **exit 0**.
- **Numbers moved, attributed**: the new gate reports 725 brick
  definitions (was 455) and health 11 (was 12). Cause is not the fix:
  at 00:55:46 the parallel thread's restructure rewrote both registry
  files (same 77/125 row counts, all 20 pinned ids intact) and
  re-pointed the `brick_demianscbfix` row from `addons/` (folder
  missing) to `extra-pack/brick_demianscbfix` (exists). The pack now
  resolves: +270 bricks load (the import report notes 270 repeated
  `brick2x2x10data` findings — recorded, not fatal), the SpeedKart
  host-rules dependency warning disappears, and the demians health
  entry becomes the catalog-reader finding. Their WIP state; documented,
  not touched.
- **Laptop**: needs the new binary via sync (its backtrace carries
  desktop compile paths, so it runs desktop-built binaries). Its saved
  decal pref trips the same fallback; re-enabling `decal_hoodie` in-game
  restores the hoodie with no settings edit.

### Face/decal picker selections drew nothing; restored the 7 cosmetic packs (2026-12-15) — done

- **Report**: after the crash fix, the user changed face and decal in the
  Player Appearance screen and the character did not change (preview kept
  the default smiley).
- **Mechanism**: the picker lists the whole `avatar.json` library (27
  faces / 28 decals — the UI test asserts ≥27/≥28), but every non-base
  option is supplied by one of 7 packs the 00:35 sweep turned off
  (`face_default`, `decal_default`, `face_jirue`, `decal_jirue`,
  `decal_worm`, `face_mythbusters`, `decal_hoodie` — the 53 textures).
  The pick *was* applied to the draft and the preview *was* rebuilt
  (`UiAction::PreviewAvatar` → `from_prefs` → `mesh()`), but the id's
  texture was never loaded, so the new `mesh()` guard drew the package
  default — the preview looked unchanged. The pre-fix binary panicked on
  this exact action. `settings.json` still held the old `smiley`/`hoodie`
  values: Done (`SetAvatar`) had not been clicked, and none of the 7 ids
  had a choices entry, so re-adding registry rows alone would have been
  swept again on the next launch.
- **Fix** (no rebuild; same stopgap pattern as the restore pass): the 7
  rows moved verbatim from `packages-disabled.json` to `packages.json`
  (one atomic read-modify-write; 77→84 enabled / 125→118 disabled), and
  all 7 pinned `true` in the machine-local choices (127→134; the 20
  earlier pins verified intact). Read-back verified.
- **Gate**: `--check content` exit 0 — **Fallbacks 168→115**, exactly the
  pre-sweep baseline: every "not in the package list" drop resolved (zero
  such lines in the output). 15 maps, 725 bricks (the parallel thread's
  `brick_demianscbfix` re-point, unchanged by this), 35/35 pictures,
  14 lit, health 11.
- **Flux caveat**: the parallel thread is actively rewriting the
  registries (the 00:55:46 rewrite; concurrent reads during diagnosis
  showed different end-of-list states). The choices pins are the stable
  part; if a future rewrite drops these 7 rows, re-apply the rows — a
  choice alone cannot re-add a registry row.
- **Permanent-fix recommendation** (parallel-thread territory): the avatar
  UI should list only faces/decals whose textures are actually loaded (or
  mark unavailable ones) — `options()` in `crates/ui/src/screens/avatar.rs`
  serves the static full lists. The `mesh()` fallback is the safety net;
  the picker gap is what made this look like a dead UI.

### Speedkart "Content this server does not have" dialog; restored the 2 print packs (2026-12-15) — done

- **Report**: the user played a Speedkart track and got the missing-content
  dialog: 1 brick not loaded (`brick_large_cubes`, an 8x cube, x1 instance)
  and 12 prints not found (`print1x2f/chip1`), with advice to install or
  enable `brick_large_cubes`.
- **Played track identified**: tracks store each reference twice (structured
  `{"namespace":"print","name":"1x2f/chip1"}` plus a raw row), so file
  counts are 2x the dialog's unique counts. `green-hills` is the only track
  matching the dialog exactly: chip1 x24 → 12 unique, `brick8xcubedata` x2
  → 1 unique, and zero `brick4xcubedata` uses (hydro-plant has x242 and
  would have been flagged too). The screenshot's apparent "brick8x8cubedata"
  is a misread — that string exists nowhere in the repo or data dir.
- **Mechanism**: `missing_content()` (`crates/sim/src/simulation.rs:430`)
  groups bricks whose `ContentRef` stayed `Unresolved{namespace, name}` at
  world load — a reference only binds when the owning pack's content loads.
  The startup sweep had turned off: `brick_large_cubes` (row was among the
  enabled 77 but not in the 20-pin set; the plain `brickNxcubedata` cubes
  exist *only* in its migrated catalog — the base catalog has none of them;
  the tracks' `cube1-5` colour variants come from base geometry, always
  loaded, hence exactly one brick type flagged), `print_1x2f_default`
  (chip1, caution1, blank, letter1, vent, computer1, controller, keyboard)
  and `print_2x2f_default` (blank, vent, arrow, ...). `Letters/*` →
  `print_letters_default` and `ModTer/*` → `print_modter_default` were on.
- **Fix**: moved the 2 print rows verbatim disabled→enabled (84→86 /
  118→116) and pinned both `true` in choices (136 entries, 64 trues; every
  earlier true verified intact, read-back verified). `brick_large_cubes`
  needed no surgery: choices were rewritten at 01:09:29 with a resolved
  62-true set (in-game enabling or a resolved-set flush — not determined
  which) that already included it, and the 01:10:06 launch replay played
  those pins.
- **Gate**: `--check content` exit 0 — 15 maps / 725 bricks / 35/35 /
  14 lit / health 11 / fallbacks 115, unchanged (print textures are not in
  the gate's fallback count).
- **Caveat**: the pack's `package.json` migration note (2026-12-15,
  parallel thread) claims "brick ids preserved", yet catalog ids carry a
  `v20/brick/` prefix while worlds reference bare names bound by
  namespace+name. The catalog data itself is sound (9 bricks, per-brick
  `.brick.json` native meshes with rows = plates x footprint consistent,
  `catalog-audit.json` maps ids to meshes). If the brick half of this
  dialog ever recurs with the pack verifiably on at world load, it is an
  engine-side binding question, not a registry one.
- **Laptop**: sync carries the registry rows and the choices data dir; the
  fix propagates the same way.

### Speedkart track id drift: rewrote 1,576 refs across 10 tracks; full resolution audit (2026-12-15) — done

- **Report 2**: after the print-pack restoration the user replayed and got a
  brick-only dialog: 1 x `brick_large_cubes:brick/brick8xcubedata`. The colon
  form is exactly what `content_source()` splits on (source `brick_large_cubes`),
  and exactly one repo file holds that ref: **descent** (1 stale-format ref
  plus 177 `v20/` refs). Pack verifiably on (registry + pin asserted), so the
  earlier caveat scenario had materialized.
- **Root cause (bricks)**: the 2026-12-15 `brick_large_cubes` catalog
  migration (parallel thread) re-ids from the standard `<pack>:brick/<name>`
  form to `v20/brick/<name>`, orphaning **1,065** stale-format value refs in 7
  tracks. `Definitions::by_id()` (`crates/sim/src/definitions.rs`) is a strict
  map lookup with no compat shim. Every other pack's catalog registers
  colon-form ids (~93k colon refs across modter/demians/halloween/doors/bots —
  all legitimate); `brick_large_cubes` was the lone exception, despite its
  `package.json` migration note claiming "brick ids preserved".
- **Fix 1**: rewrote exactly 1,065 `"value":"brick_large_cubes:..."` ->
  `"value":"v20/..."` (descent 1, eskimo-raceway 8, glacial-run 111,
  red-raceway 363, sandstorm 33, volcano 39, voyage 510). Every mapping
  target asserted present in the migrated catalog before writing. Backup +
  sha256 manifest: `/tmp/opencode/track-ref-backup-20261215-011759`.
- **Discovery — full resolution audit**: simulated engine ref binding — every
  `"value"` ref in all 61 world JSONs (content + data-dir saves) vs the union
  of all 62 brick catalogs plus the effects registry. Surfaced a second drift
  family: arch/corner/grill bricks referenced as `v20/brick/...` but actually
  registered as `brick_arch:brick/...` (6 ids) and `brick_v15:brick/...`
  (`brick2x2cornerdata`, `brick8x8grilldata`) — tracks stamped the
  base-catalog prefix onto addon bricks. `brick_arch` + `brick_v15` both
  enabled + pinned (asserted before writing).
- **Fix 2**: rewrote 497 refs (after-dark 52, hydro-plant 44, red-raceway 76,
  volcano 36, voyage 289) from the 8 ids to pack colon ids
  (backup `/tmp/opencode/track-arch-backup-20261215-011918`), then 14 more
  refs (after-dark 8, harbor 6) for `brick1x3archdata`/`brick1x3archupdata` —
  missed by the first pass because those tracks were outside its initial
  union-check scope (backup `/tmp/opencode/track-arch2-backup-20261215-011930`).
  Each pass verified: JSON parses, zero stale values, sha change set == the
  target files only.
- **Audit result (post-fix)**: 18 tracks — all 408 distinct ref values
  resolve, zero unresolved. All 61 worlds — only 6 distinct values remain
  outside the brick catalog: `v20.vehicle.{jeepvehicle,tankvehicle,horsearmor}`
  and `v20.music.{peaceful,creepy,icy}` in 5 base saves; all have exact id
  matches in their dedicated registries (`vehicle_jeep`/`vehicle_tank`/
  `vehicle_horse` `assets/vehicles.json`, `content/base/data/audio/
  {inventory,manifest}.json`) — different content systems, out of brick-catalog
  scope; the gate passes those saves and no dialog names them. Documented,
  not touched (base saves = parallel-thread territory).
- **Gate**: `--check content` exit 0 — 15 maps / 725 bricks / 35/35 / 14 lit /
  health 11 / fallbacks 115, unchanged (tracks are gamemode assets, not gated
  maps; the resolution audit is the proof for them).
- **Engine notes for the parallel thread**: (1) strict `by_id()` with no id
  alias/shim means any future re-id silently orphans worlds still referencing
  the old ids; (2) the large_cubes migration note claimed ids preserved — they
  were not. Migrations should preserve ids or rewrite referencing worlds in
  the same pass. These surgeries fixed the worlds side; catalogs left untouched.
- **Laptop**: sync carries the 10 repaired track files; nothing machine-local.

### Environment families (Sky_/Ground_/Water_) restored always-on; V21 mechanism verified in source (2026-12-15) — done

- **Report**: the user played Speedkart (slate map) and the environment looked
  missing — flat sky, blank ground — while the Environment window showed
  `Sky: Blue2, Ground: Plate, Water: Default` and every Sky picker preview was
  blank. The add-On list showed `Sky_*`/`Water_*` rows unchecked and not
  seeming selectable. The user asked how V21 handles these families.
- **V21 mechanism (source-verified, `.research/reference/source code/v21/`)**:
  environment packs are *not managed Add-Ons at all*.
  - Absent from `server/defaultAddOnList.cs` (the default-enabled list).
  - The add-On list is a glob of `Add-Ons/*/server.cs`
    (`CustomGameGui::populateAddOnList`, allClientScripts.cs:22946-22970) —
    env packs have no `server.cs`, so they never appear in the list. User's
    claim confirmed at source level.
  - The Environment GUI enumerates by folder glob: `buildSkyBoxList` /
    `buildGroundList` / `buildWaterList` scan `Add-Ons/Sky_*/*.dml`,
    `Ground_*/*.ground`, `Water_*/*.water`, each offered only with a sibling
    `-thumb.jpg` (allGameScripts.cs:26031-26080).
  - `EnvGuiServer::PopulateEnvResourceList` force-syncs every
    `Sky_*/Ground_*/Water_*` png/jpg/dml to clients regardless of add-On
    state (allGameScripts.cs:27387-27397).
  - The server's default environment is literally Sky_Blue2 + Ground_Plate
    (mainServer.cs:754-755) — BRI's dialog was reproducing V21's defaults.
- **BRI root cause**: the converted packs (11 `sky_*`, 5 `ground_*`,
  4 `water_*`) are ordinary managed packages and none is in
  `packages/default-addons.json`, so the startup sweep
  (`add_ons::defaults()`, crates/client/src/add_ons.rs:183 — turns off
  everything not required / `is_default` / a companion) disabled all 20 every
  launch. The picker still lists every sky from base `environments.json`
  (BRI's analogue of V21's glob), but pictures resolve through
  `Addons::dir()` via `packages.json` rows (crates/render/src/
  environment_choices.rs) — disabled pack means unresolvable pictures: blank
  previews, and the picked Blue2/Plate/Default falls back to flat/plate
  rendering ("environment missing"). `required` is base-game-only
  (crates/package/src/library.rs:149), so the defaults list is the data-side
  lever.
- **Fix (three layers, one script)**:
  1. `packages/default-addons.json`: appended 20 path-only entries
     (`{"id": ..., "path": ...}`), 81 -> 101. The parallel thread's in-flight
     restructure of the same file (showcase/tool_duplicator churn, -523 lines
     uncommitted) was preserved untouched; schema 3 and the
     "exactly one of path/original/generated" rule re-asserted in Python
     (`listed()` panics at runtime otherwise). The file is `include_str!`
     baked — the entries take effect at the next build.
  2. Registries: 20 rows moved verbatim disabled -> enabled (86 -> 106 /
     116 -> 96) — immediate effect on the current binary, carries by sync.
  3. Choices: all 20 pinned `true` (trues 64 -> 84). Note: the game's
     01:14/01:15 playtest launch had rewritten choices 136 -> 156 entries,
     recording the sweep-off state as `false`; the pins flipped those. Every
     earlier true verified intact; all four files read back from disk.
  - Backup: `/tmp/opencode/envpacks-backup-20261215-012630`.
- **Gate**: `--check content` exit 0 — 15 maps / 725 bricks / 35/35 / 14 lit /
  health 11 / fallbacks 115, unchanged; the 20 packs added no health
  findings; the gate changed nothing on disk.
- **Engine notes for the parallel thread (true V21 parity)**: (1) the add-On
  list should hide the environment family the way V21's `server.cs` glob does
  — `rows()` currently hides only companions and palette-only colorset packs,
  and env packs provide images so they show as toggleable rows; (2) if a
  family pack can ever be toggled off, filter the picker's choices to loaded
  packs (same lineage as the faces/decals recommendation) — with always-on
  defaults the blank-preview gap disappears, but a manual off still blanks;
  (3) the most faithful analogue is a V21-style always-loaded environment
  class (folder-glob discovery + force resource sync); the defaults-list
  approach approximates it at the data level.
- **Laptop**: sync carries the defaults list + registry rows; the choices data
  dir carries the pins. No rebuild needed for the immediate fix (pin replay
  works on the current binary); the defaults-list layer lands with the next
  build.

### Approach change: env packs stay ordinary Add-Ons; Speedkart force-enables them via its mode list (2026-12-15) — done

- **Decision (user)**: the V21-parity direction from the record above is
  dropped — the player saw the 20 env rows in the Add-On list and preferred
  them as ordinary enable/disable Add-Ons ("what if people don't want all
  these environment assets for every gamemode?"). Instead: Speedkart
  force-enables them through its existing mode-list mechanism. No engine code
  was touched; the row-hiding filter below was never implemented.
- **Mechanism, verified in committed code**:
  - `mode.add_ons` (mode JSON) + owner → `Catalog::for_mode` closure over the
    **enabled** set (package.rs:1097) is what the session runs;
    `mode_add_ons` (package.rs:1113) feeds the same closure to the screen.
  - `show_add_ons` (app/addons.rs:574-624, committed): while a mode is
    chosen, rows it names show **on and locked** ("cannot be turned off under
    the mode while every other Add-On stays selectable"); the optional set
    comes from the owner's `optional_dependencies` (voice_chat's case).
    A named pack disabled *before* the mode is chosen is not silently
    re-enabled — it just is not in the closure.
  - **Discipline check** (package.rs:998-1017, `set.mode.add_on`): every
    `mode.add_ons` entry must be in the owner's `dependencies` or
    `optional_dependencies`; the hint states the semantics — `dependencies`:
    "turning the mode on turns it on", `optional_dependencies`: "run it while
    it is on". Force-enable ⇒ `dependencies`.
  - `for_base_map` excludes mode-claimed packs from Custom-mode base-map
    catalogs (package.rs:1143-1157) — harmless here: env packs are image-only
    with no dependents, and env pictures resolve through enabled registry
    rows (`Addons::dir()`), not the session catalog.
  - Speedkart's `behaviour.json` references `add-ons/ground_bedroom/*.ground`
    in 3 tracks — unresolvable while the pack was disabled, part of the
    original missing-environment symptom.
- **Edits (both runtime content; no rebuild)**:
  1. `content/speedkart-pack/gamemode_speedkart/server/mode-speedkart.json`:
     `add_ons` 6 → 26 (+ the 20 env ids, sorted). Backup
     `/tmp/opencode/speedkart-mode-backup-20261215-013309`.
  2. `content/speedkart-pack/gamemode_speedkart/server/package.json`
     (`gamemode_speedkart-rules`): `dependencies` 20 → 40 (+ the 20 env ids
     at `"*"`). Backup `/tmp/opencode/speedkart-deps-backup-20261215-013350`.
     Required by the discipline check: the first gate run after edit 1 alone
     raised `set.mode.add_on` ("mode runs `ground_bedroom`, which
     `gamemode_speedkart-rules` does not depend on; its rules, HUD and modes
     are left out", health 11 → 12); edit 2 cleared it (back to 11).
  - Both verified by read-back: JSON parses, only the intended lists grew,
    every other key byte-identical in value; every mode-list entry is now
    covered by a dependency.
- **Resulting behavior**: env packs are ordinary rows — shipped on (registry
  rows + `true` choices from the surgery above, all 20/20 verified) and
  toggleable in any mode. Choosing Speedkart locks them on; while
  `gamemode_speedkart-rules` is enabled its dependencies pull all 20 on
  automatically, so a player who turned them off gets them back with Speedkart
  and cannot turn them off under the mode. Outside Speedkart they stay off if
  the player turned them off.
- **Gate**: `--check content` exit 0 — 15 maps / 725 bricks / 35/35 / 14 lit /
  health 11 / fallbacks 115: baseline unchanged, zero new findings.
- **Carried over, flagged for the user**: the 20 `default-addons.json`
  entries from the previous record remain (official default-on status,
  baked at next build). Under this approach they are optional — the pins +
  Speedkart dependencies already deliver the behavior; say the word and they
  come back out.
- **Laptop**: sync carries both edited files (content/); no machine-local
  pieces. Test by relaunching: choose Speedkart → env rows locked on;
  deselect → toggleable.

### Residual-file cleanup after the restructure (2026-12-15) — done

- **Scope (user)**: remove irrelevant residual files from the project
  folder; **nothing inside `content/` may be deleted**. Pinned tooling,
  parallel-thread WIP, and dated docs untouched.
- **Surveyed and kept (not residual)**:
  - 36 unlisted pack dirs in `content/addons/` + `content/extra-pack/`
    (no registry rows): **shipped-but-off Add-Ons by design** — discovery
    reads unlisted folders (`crates/package/src/library.rs:457`), the
    roster-split record calls it "discovered-but-off is what extra-pack
    means", and `tools/ci_content.py` ships every folder listed or not so
    players can enable them. Deleting would be content loss.
  - `artifacts/` (evidence cited by six audit docs), `saves/Slate/`,
    `vendor/winit/Cargo.toml.orig`, `.claude/settings.json`,
    `.cargo/config.toml` (tracked or functional), and
    `content/_regeneration/addon-search.txt` (read by gate/bundle tools
    and `crates/weapons-import/tests/stock_parity.rs`).
- **Deleted (user-approved; all gitignored and regenerable, ~161 MB)**:
  `dist/ci-content.zip` (Dec 9 CI snapshot, stale after the day's content
  surgery; CI fetches from the GitHub draft release, regenerable via
  `python3 tools/ci_content.py pack`), the `.cargo/registry/` empty-dir
  skeleton (zero files, verified), `tools/__pycache__/` +
  `tools/map_ambience/__pycache__/` (bytecode caches only; regenerates on
  next run — no tool source touched). The two empty `brick-catalog/icons`
  dirs under `content/` were candidates but stayed: content/ is off-limits.
- **Verification**: `git status` byte-identical before/after (310 entries —
  nothing tracked touched); no `content/` file modified; gate
  `--check content` exit 0 at baseline — 15 maps / 725 bricks / 35/35 /
  14 lit / health 11 / fallbacks 115.

### content/addons bundled into family folders; import bundles returned to top level (2026-12-15) — done
- **Situation**: the user moved `extra-pack/` and `speedkart-pack/` under
  `content/addons/` (~01:45) without updating the registries — 72 rows still
  carried top-level dir prefixes, and the gate failed with "Content packages
  missing" (all 72) plus a cascade "Native tool catalog requires the original
  Letters/A default". The user wanted similar packs gathered into bundle
  folders instead of a flat "sea of addon files".
- **Bundles created** — 103 dirs → 10 bundles under `content/addons/`:
  `default-pack` (5: the enabled system leftovers — brick-destruction-audio,
  gamemode_slayer(+ctf), ragdoll, voice_chat), `environment-pack` (20
  sky_/ground_/water_), `maps-pack` (15 map_*), `brick-pack` (14 brick_*),
  `print-pack` (7 print_*), `cosmetics-pack` (11 face/decal/emote),
  `weapon-pack` (12 weapon_/projectile_), `vehicle-pack` (10 vehicle_/item_),
  `bot-pack` (5 bot_*/npc_popculture), `tool-pack` (4 tools + gravity-gun/
  steel-ball). `extra-pack/` and `speedkart-pack/` remain the user's own
  bundles.
- **Registry surgery**: dir fields rewritten line-by-line (compact
  one-row-per-line format preserved; never re-serialized). The first pass
  dropped the pack name from nested component dirs (`addons/npc_popculture/
  content` → `addons/bot-pack/content`); the read-back verification
  (dir-exists + duplicate-dir asserts) caught it, both registries were
  restored from the pre-rewrite backup and the mapping re-applied with
  sample-checked conversions. Final: 202 rows, ids/order/all non-dir fields
  byte-identical to baseline, every dir exists on disk, no duplicate dirs.
  93 bundled rows matched the plan line-for-line; the 20 env rows (moved
  enabled after the 01:26 baseline) verified via the environment-pack row
  count (20 dirs / 20 rows) plus the disk-existence check on every row.
- **`tool_grapplerope` stays flat**: unlisted and component-layout (no
  top-level `package.json`; its manifests sit in `content/`+`server/`).
  Discovery (`MAX_SCAN_DEPTH = 3`) finds flat manifests at level 2; bundled,
  they would sit at level 4 and vanish — content loss. All 103 bundled dirs
  verified to carry registry rows, so discovery depth never gates them. If
  it is ever bundled too: one row in `packages-disabled.json` (ordinary
  off-by-default Add-On) makes depth irrelevant — cleaner than raising the
  constant (engine change while a parallel thread is active in crates/, and
  it weakens the "don't look inside packages" guard for every drop-in).
- **Creek lighting rule**: after the dir rewrite the gate failed on
  map_creek — `crates/client/src/main.rs:150-171` (in via 6027cc5dc)
  requires every map root under `addons/` to ship `lighting-parameters.json`;
  roots outside `addons/` that ship nothing (extra-pack maps) draw with the
  live sun and ambient by design. Creek has no authored lights, and the
  sidecar schema demands real geometry-validated light descriptors plus the
  actual `bundle.json` sha256 — faking one would either change the map's
  look or launder exactly the silent sun/ambient fallback the rule forbids.
  **User chose option A**: `extra-pack/` and `speedkart-pack/` returned to
  `content/` top level (72 dir prefixes reverted from backup); the 10 family
  bundles stay under `addons/`.
- **Final layout**: `content/` = `addons/` (10 bundles + tool_grapplerope) +
  `base/` + `extra-pack/` + `speedkart-pack/` + both registries +
  `_regeneration/`.
- **Verification**: gate exit 0 at baseline — 15 maps / 725 bricks / 35/35
  pictures / 14 lit / health 11 (parallel-thread attribution) / fallbacks
  115. Companion grouping preserved (`bot_hole-rules` →
  `addons/bot-pack/bot_hole/server`; the same-folder `Beside` logic intact).
  Choices file unaffected (id-keyed: 156 entries / 84 trues, all 20 env pins
  still True). Speedkart track env refs (`add-ons/<pack>/<file>.ground`)
  resolve through the package list by id → registry `dir`
  (`crates/render/src/environment_choices.rs:78-86`), never a literal
  `addons/<pack>` filesystem path — dir moves cannot break them (verified in
  source). The `addons/<id>` joins elsewhere in `add_ons.rs` are
  `#[cfg(test)]` fixtures; import/drop paths (`IMPORT_DIR`) are unaffected.
- **Follow-ups (not done)**: `tools/release_credits.py` looks for
  `content/addons/<id>` flat and would silently miss bundled packs — needs a
  bundle-aware patch (not pinned). Laptop sync must carry the new `content/`
  layout. Backups: `/tmp/opencode/addon-bundles-*/` (pre-rewrite registries +
  plan) and `/tmp/opencode/imports-out-*/` (pre-revert state).

### Import bundles returned under addons/; lighting rule learned the exemption (2026-12-15) — done
- **Situation**: the user reversed the earlier decision — `extra-pack/` and
  `speedkart-pack/` went back under `content/addons/` (user's own move,
  ~01:54). The move briefly left empty directory skeletons at the `content/`
  top level — zero files, not duplicated data (the data existed exactly
  once: extra-pack 9,242 files / 209 MB, speedkart-pack 172 files / 213 MB,
  all five packs the skeletons referenced verified populated on the
  addons side). The skeletons were gone before any surgery ran (the `rmdir`
  attempt refused them — not ours; user cleanup or the move tool finishing).
- **Registry**: 72 rows re-prefixed to `addons/extra-pack/…` /
  `addons/speedkart-pack/…` (15 enabled + 57 disabled), line surgery,
  backup `/tmp/opencode/imports-reprefix-20261215-015614/`. Verified: 202
  rows, ids/order/all non-dir fields intact, every dir on disk, no
  duplicate dirs.
- **Engine**: `crates/client/src/main.rs` — map roots under
  `addons/extra-pack/` keep the live-sun/ambient exemption from the
  vanilla-map lighting rule wherever they live (comment updated to record
  why). The 14 repo maps still must ship `lighting-parameters.json`; an
  extra-pack map that ships a sidecar is still validated. Incremental
  release rebuild (2m14s; binary 01:57).
- **Gate**: exit 0 at baseline — 15 maps / 725 bricks / 35/35 pictures /
  14 lit (Creek exempted) / health 11 (parallel-thread attribution) /
  fallbacks 115. Creek loads and races under `addons/`.
- **Final layout**: `content/` = `addons/` (10 family bundles +
  `extra-pack/` + `speedkart-pack/` + `tool_grapplerope`) + `base/` + both
  registries + `_regeneration/`.
- **Dirty tree**: `main.rs` (uncommitted — commits stay with the user) +
  this doc. Laptop note: `content/` travels by sync; the engine change
  travels by git.

### Speedkart race start: track path hardcoded the pre-move layout; one-line rhai fix (2026-12-15) — done
- **Symptom**: racing after the import bundles moved under `addons/` failed:
  "Add-On gamemode_speedkart-rules: No such save in the host's content:
  speedkart-pack/gamemode_speedkart/server/assets/tracks/descent.world.json:
  No such file or directory (os error 2)".
- **Diagnosis**: no data was missing — all 18 track world files exist under
  `addons/speedkart-pack/…/server/assets/tracks/` (descent 10.4 MB, mtime
  01:17, pre-move). The path string is built by `track_file()` in
  `speedkart.rhai:66` — its own comment says "relative to the content root"
  — and `LoadWorldSave` (crates/sim/src/session/packages/perform/build.rs:489)
  joins it onto `world_save_root`, which is the content root
  (crates/client/src/app/session.rs:607). The string predates the move under
  `addons/`. `speedkart.rhai` is the only content that calls
  `load_world_save`; no engine change needed.
- **Fix**: prepended `addons/` in the one rhai line (content-side; rhai is
  read at runtime, no rebuild). Verified: diff vs backup is exactly one
  line; all 18 slugs from the rhai track list resolve to files on disk.
  Backup: `/tmp/opencode/rhai-trackpath-backup-20261215-020015/`.
- **Unaffected**: the behaviour.json env refs (`add-ons/<pack>/<file>.ground`)
  stay id-based through the package list (`environment_choices.rs`) — dir
  moves cannot break them (verified in source earlier today).

### Start Game showed the wrong map under a mode: mode.map never canonicalized (2026-12-15) — done
- **Symptom**: with Speedkart selected, the game still loads Slate, but the
  Start Game screen shows Bedroom selected (and every map row greyed out).
- **Diagnosis**: pure display bug, latent since the base restructure. The
  mode's `map` field is `v20/add-ons/map_slate/slate.mis` — the v20 mission
  id, a supported form (`GameMode.map`: "a base game map id"; the hosting
  path canonicalizes it via `MapCatalog::canonical_id`,
  `crates/client/src/app/session.rs`). The catalog's id for Slate is
  `map_slate:map/map_slate` (from `maps-pack/map_slate/map/bundle.json`).
  `menus.rs show_game_mode()` matched the raw mode string against the
  canonical `map_ids`: no match → no row selected (stayed on row 0, Bedroom
  alphabetically) and `set_disabled_items` greyed out every row since none
  equalled `fixed_id`. Before the restructure the catalog id *was* the
  mission id, so the match held.
- **Fix** (`crates/client/src/packages.rs`): `modes()` now takes
  `&bri_sim::map_catalog::MapCatalog` and resolves each mode's map through
  the new `mode_map()` helper — `canonical_id()` with pass-through for ids
  outside the catalog (package worlds' own), mirroring the host path. Three
  call sites updated (load.rs, addons.rs ×2). New test
  `a_modes_vanilla_map_resolves_to_its_catalog_id` (legacy id → catalog id;
  catalog id, world id, None pass through). `GameModeInfo.map` doc in
  `crates/ui/src/api.rs` records the resolved-id contract. Side benefit:
  the mode's "Plays on:" details panel now shows the map's name instead of
  the raw id.
- **No content change needed**: the mode file's v20 id stays as authored —
  a supported form the client now resolves like the host does.
- **Verification**: `cargo test -p bri-client --lib packages::` 7/7 ok;
  release rebuild 1m33s; gate exit 0 at baseline — 15 maps / 725 bricks /
  35/35 pictures / 14 lit / health 11 / fallbacks 115.
- **Dirty tree adds**: `packages.rs`, `app/load.rs`, `app/addons.rs`,
  `crates/ui/src/api.rs` (uncommitted; `main.rs` lighting exemption from
  the earlier record is also still uncommitted). Laptop: engine change
  travels by git.

### Raw save provenance deleted from the worlds pack (2026-12-15) — done
- **Ask**: `content/base/worlds/saves/provenance/` (42 raw v20 `.source.bls`
  copies, ~18 MB) has no point once the saves are converted; user said delete.
- **Why nothing breaks**: the engine never reads provenance —
  `world_providers` (`crates/client/src/content.rs`) takes the `worlds` pack
  dir, reads its `report.json` and only the `.world.json` files those records
  name. No checksum pin covers the saves dir (`v20-worlds` is referenced only
  by the two package lists). The only writer was `import_saves.rs`, which
  copied each original bls beside the conversion as `{sha}.source.bls`.
- **What was there** (recorded before the `rm -rf`): 35 named
  `{sha}.source.bls` whose sha set is identical to the 35 `report.json` save
  records — every original's sha256 stays documented in the report — plus 7
  `orphan-*.source.bls` (unconverted extras), shas:
  `013a6b7033b27eedf7faaf56e10a84d4a10a01ecefa43f079cdd40158d361742`,
  `164b9b889d5f9da271cd4fe8ef8118fbd66548c76ac32a0443cd787155577b30`,
  `206b35df63f16c9c307face6542ebb4a27be1f3b60e40365d2406a473eb43ad0`,
  `38d911b555b512b3f369cfa5def22dd8ec3fa42aa35d6d458b4f1c567ed23af7`,
  `6aa01404c2f93163b3f88835af77cf5f8a0346e0f36da9d0fc70938d5ac44ea2`,
  `7576ca5de49d8fda33a44cea6bb28f7b2e0a018aeeaf154db88c5fba753bb95b`,
  `9019c8a1bf7b084c475b3976f193a82f623ee29284cefd75e40401fb655ff749`.
  The v20 originals themselves live in the v20 tree and were never touched.
- **Code followed the tree**: `import_saves.rs` no longer writes `provenance/`
  (a regen rerun reproduces the slim pack instead of recreating it);
  `tools/verify_world_conversion.py` dropped its now-redundant provenance-copy
  assert (the `saved["sha256"] == sha256(original)` check still ties the
  report to each original bls). `tools/verify_effect_bindings.py` is a
  historical one-shot migration checker that compares before/after provenance
  trees; left as-is, it is no longer rerunnable against `content/`.
- **Side finding**: `Soccer 2v2.world.json` is not a bls conversion — it is a
  `BRI-BUILD` zstd bundle copied from `Slate/Soccer 2v2.world.json` and listed
  under `report.json`'s `bundled`. That explains 36 world files against 35
  report saves and 35 named provenance originals.
- **Verified after**: saves dir holds exactly 72 files (36 `.world.json` +
  35 `.jpg` + `report.json`); `cargo check -p bri-convert --bins` and fmt
  clean; `verify_world_conversion.py` compiles. Left uncommitted for the user.

### Tutorial provenance copy deleted (2026-12-15) — done
- **Ask**: what is `content/base/worlds/tutorial/provenance/` for, can it go?
- **What it was**: one 350-byte file, `target-setup.source.txt` — a raw copy
  of the v20 add-on's `targetSetup.txt` (the target launch schedule), sha
  `da168944ee26573d8382477e1dfc5c0870c7252b54db2409e40a140b06b3c312`, which
  `report.json` already records as `target_setup_sha256`. Pure archive copy:
  no loader reads it (the schedule is parsed into `tutorial.json`'s
  `targets`/`targets_end_ms`), the generator takes `targetSetup.txt` as an
  input argument from the v20 tree, and no pin covers the tutorial pack.
- **Done**: deleted, and `tutorial_pack` no longer writes `provenance/` on
  regeneration (the report's sha record is unchanged, so regen reproduces
  the slim pack). The pack now holds 16 files, all readable names.
  `cargo check -p bri-convert --bin tutorial_pack` + fmt clean. Uncommitted.

### Tutorial textures unhashified (schema 3) + weapons flatten ported to regen (2026-12-15) — done
- **Tutorial schema 2→3**: `tutorial.json` keeps the logical material names
  (`m1.target.png`, `brown.jpg`, `gray50.png`, …) as texture file names and
  gains a parallel `texture_sha256` map pinning each file's stored bytes;
  schema 2 had embedded the sha in the file name, which forced hash names.
  `PackIndex::validate` requires the two maps' keys to match and every value
  to be 64-hex; `tutorial_targets.rs::texture` reads the checksum from the
  map instead of deriving it from the stem; the client fixture
  (`testing::tutorial::write_targets`) writes logical names too.
- **Generator aligned with the tree**: `tutorial_pack` now stores shapes
  under their DTS stems (`target.glb` etc. — already the on-disk convention)
  and textures under their material names, with checksums in the index and
  report (`target_texture_sha256`); it no longer writes `provenance/` (see
  the record above).
- **Content surgery**: the 8 hash-named texture files were renamed to their
  logical names (each file name had been the sha256 of its bytes — verified);
  `tutorial.json`/`report.json` rewritten to schema 3 with the checksum maps.
  Pre/post sha manifests prove only those two files changed and every other
  file is byte-identical.
- **Weapons flatten ported into the pipeline**: `tools/regenerate_content.py`
  gains `flatten_weapon_resources` (weapons step, after the presentation
  merge): a `shapes|textures/{24-hex}` resource with a byte-identical
  readable twin (`models|textures/<stem>.<ext>`) is repointed at the twin
  and the hashed copy dropped; twinless resources keep their hash name; an
  emptied `shapes/` is removed; `presentation.json`'s `weapons_sha256` pin
  is refreshed. Recipes bumped: weapons 3→4, tutorial 2→3. Synthetic test
  covers every branch (repoint, twinless-keep, self-twin guard, rmdir,
  re-pin, provenance sha kept).
- **Verified**: release build + `bri-client --check content` gate **exit 0**
  — 15 maps / 725 brick definitions / 35-of-35 save pictures / 14 maps lit /
  115 fallbacks, identical to the pre-surgery baseline. Suites:
  bri-content/sim/net/audio libs all green (189/548/101/49), bri-convert 58
  green, bri-client 850 passed with the one pre-existing failure
  (`a_driven_vehicle_is_drawn_smoothly_through_corrections` — machine-local
  add-on selection in `content/packages.json`, fails at baseline too).
  `cargo fmt --check` clean across all edited crates. Left uncommitted.
- **Backups**: `/tmp/opencode/weapons-dedup-backup/`,
  `/tmp/opencode/weapons-pre-move.sha256`,
  `/tmp/opencode/tutorial-pre-move.sha256`.

### Add-ons unhashified (2026-12-15) — done
- **Scope**: every hash-named file under `content/addons/` got its readable
  name back. Plan/apply ran from `/tmp/opencode/unhashify_addons.py`:
  194 families considered, 11,033 hash-named files on disk, **11,032
  renames** (`unhashify-renames.json`), **536 files rewritten** to repoint
  references at the new names (candidate tags across the renames: report
  4,901, bundle 2,633, sha 1,952, sidecar 1,357, content 53, weapons 132,
  audio 4). One file was left in place: the `bot_hole` duplicate
  `7b2a67c54da5386848cb8fc1.png`, byte-identical to the readable
  `ci_melee.png` (dup-of-readable; deleting inside `content/` needs an
  explicit word from the user).
- **Byte integrity**: 0 byte-identity violations across all renames; the
  14/14 map lighting pins still match; residual hash-path tokens in live
  JSON: 0. The apply log's `PROBLEM` lines triage to known-benign classes:
  34 missing-ref lines are virtual `v20/…` native paths the bundle walker
  reports but that never existed on disk; 3 `json parse fail` lines are the
  pre-existing malformed `bots.json` files (byte-unchanged); the sha
  multiset lost/gained pair is `gamemode_slayer`'s own
  `import-generation.json`/`import-report.json`/`content.json`, whose bytes
  legitimately changed when their references were rewritten.
- **Pin fallout, found by the gate**: rewriting references inside add-on
  `weapons.json` files changed their bytes, so **60 add-on
  `presentation.json` `weapons_sha256` pins went stale** (of 68 packs that
  carry item physics; `item_physics_sha256` pins all still matched). The
  gate's `load_leaving_out_broken` then could not fix the load by leaving
  out any single Add-On — another stale pack always failed next — so it
  left out *every* Add-On, print pack included, and
  `ToolCatalog::from_native` died on the missing `Letters/A` default.
  **Fix**: refreshed the 60 pins in place — hex-only in-place replacement
  (formatting untouched), originals backed up to
  `/tmp/opencode/pin-fix-backup/`, post-write verify (parses, both pins
  match the files, key set unchanged). Same convention as the weapons
  flatten's `weapons_sha256` refresh. Rescan: 0 stale. Base pack pins
  (`presentation.json`, `pack.json` vs `weapons.json` `bd1327c3…`) match.
- **Also**: the stray `addon-search.txt` is deleted — `remembered_search`
  in `tools/addon_bundle.py` treats it as optional memory, so its absence
  is safe (verified before deleting).

### Debris merged into the weapons pack; `vehicles` regen step dropped (2026-12-15) — done
- **Content**: the `v20-weapon-debris` entry is gone from
  `crates/package/base-packages.json` (17→**16**) and `content/packages.json`
  (105→**104**; pre-merge copy at `/tmp/opencode/packages.json.pre-debris-merge`).
  Its 7 files (4 `.glb` + 2 `.source.json` sidecars + manifest inputs;
  shas in `/tmp/opencode/debris-pre-move.sha256`) moved flat into
  `content/base/weapons/`, the user placing both
  `v20.weapon_debris.*.source.json` sidecars there themselves "to keep the
  main folder clean" — verified byte-intact and convention-correct.
- **`pack.json` collision**: the debris manifest and the weapons manifest
  both wanted the weapons-pack root; the debris manifest folded into
  `content/base/weapons/pack.json` — its `shell` physics block and the
  `v20.weapon_debris.*` model entries now sit beside the weapons entries,
  `weapons_sha256` refreshed to `bd1327c3…` (== `weapons.json` sha ==
  `presentation.json` pin).
- **Engine**: the `weapon_debris` role resolves via fallback to the
  weapons dir (`crates/client/src/content.rs`, mirroring the
  `item_presentation` precedent — clone-before-move so the closure can
  borrow); `crates/net/src/dedicated.rs` never reads a debris role, so it
  needs no fallback. Test fallbacks follow
  (`crates/client/tests/support/debris_fixture.rs`).
- **Regen** (`tools/regenerate_content.py`): the debris importer folded
  into the weapons recipe (4→5 steps, running last so `pack.json`'s pin
  reads the final `weapons.json`); the `weapon_debris` step deleted; the
  `vehicles` step and its dep entries dropped to match the committed
  hollowed-stub removal (no package fills that role). `packages.rs`
  assert 17→16. Python-side checks green: `py_compile`,
  `test_regenerate_content.py` 3 OK, `PACK_STEPS` == roles == 16.

### Tutorial pack sorted into `models/` + `textures/` (2026-12-15) — done
- **Layout accepted, loader relaxed**: the user moved the tutorial's 4
  `.glb` into `models/` and 8 textures into `textures/` under
  `content/base/worlds/tutorial/`. Rather than revert,
  `crates/content/src/tutorial.rs` gained `packed_file()`: an index value
  is a bare name or a name under exactly `models/`/`textures/`; `..`,
  path separators beyond that one level, and dotfiles are still rejected,
  and bare names keep regeneration output valid. New unit test
  `packed_files_allow_one_subfolder_and_stay_traversal_safe` — passes.
- **Index rewritten**: the 12 path values in `tutorial.json` now carry
  their subfolder (`models/…` ×4, `textures/…` ×8); backup
  `/tmp/opencode/tutorial.json.pre-organize` (sha `28c02945…`). JSON
  round-trip asserts: keys, sha maps, and the schedule untouched; 8/8
  texture sha pins match the moved files; 4/4 `.glb` present with glTF
  magic; pack root holds exactly the 4 JSONs + 2 subdirs. `report.json`
  stays flat — it is the import-time provenance record and nothing reads
  it at runtime.
- **Docs**: `docs/content-regeneration.md` gained the tutorial paragraph
  after the debris one; the engine-follows-content pattern per commit
  `6027cc5dc`.

### `import_saves` output directory restored (2026-12-15) — done
- The provenance-strip change (`create_dir_all(output/provenance)` + the
  `.source.bls` writes removed from `crates/convert/src/bin/import_saves.rs`)
  took the output-directory creation with it, so the binary died with a
  bare `No such file or directory (os error 2)` and
  `bundled_builds.rs::the_repository_builds_ship_unchanged_in_the_worlds_pack`
  failed on the stderr assert (its message *is* the binary's stderr).
  **Fix**: explicit `std::fs::create_dir_all(&output)?` after the
  new-output-dir guard. Manual repro green (exit 0, soccer field bundled,
  `report.json` written); `cargo check -p bri-convert --bins` clean.

### Pinned importers still write the old conventions (standing warning)
- `tools/imported_addons.py`, `tools/addon_bundle.py`, `crates/addon-import`,
  and `tools/map_ambience/original_policy.py` are pinned and untouched.
  The add-on importers write hash-named files by convention and
  `tutorial_pack` writes the flat tutorial layout: any future reimport or
  regeneration run reintroduces both. Editing `tools/regenerate_content.py`
  only changes what a *run* would do — the runs themselves were not
  performed, and the surgery above is not reproducible by re-running them
  as-is.

### Verification (2026-12-15, post-surgery)
- Release build exit 0 after the `content.rs` E0382 fix (clone-before-move
  for the `weapon_debris` fallback) and the `import_saves.rs` E0382 fix
  (`&output`).
- **Gate**: `./target/release/bri-client --check content` **exit 0** —
  15 maps / 725 brick definitions / 35-of-35 save pictures / 14 maps lit /
  115 fallbacks, identical to the baseline; **no Add-On left out** and no
  `Letters/A` failure (the 60-pin refresh cleared both); `map_tutorial`
  loads through the new `models/`/`textures/` index. The 11 Add-On
  health problems (unported scripts, unknown rules fields, repeated
  datablocks) are import diagnostics that do not affect the exit status.
- New tutorial validation unit test passes in the bri-content round;
  `cargo fmt --check` clean across all edited crates.
- Suite results (core re-run, client, foliage, bundled_builds): see the
  session record — appended below as they land.

### Research-phase SpeedKart probe file deleted (2026-12-15) — done
- **The failure**: the core rerun's one red was `bri-sim`'s
  `descent_load_pipeline_probe` (`crates/sim/tests/bot_probe.rs`), a
  `NotFound` on `.research/speedkart-pack/...`. The SpeedKart pack had
  been promoted into `content/addons/speedkart-pack` before the unhashify
  began (172 files in the pre-manifest, 172 now, **0 renames** in that
  family — the surgery never touched it); the test still pointed at the
  research location, and no recent core round had exercised bri-sim's
  integration tests (the prior one cut off at 17 binaries), so the
  staleness went unnoticed until this rerun.
- **Deleted, per the user's call**: the whole `crates/sim/tests/bot_probe.rs`
  — it was research-phase SpeedKart V21-parity tooling end to end: six
  `#[ignore]`d probes citing "speedkart pack lives in .research until its
  V21 import is finished" (hole-bot audits, shark-fountain and track-load
  checks) plus the one active test, `descent_load_pipeline_probe`, which
  asserts nothing (it only prints `MAPPING FAIL`/`GRID FAIL` diagnostics)
  and failed solely on the stale path. Nothing outside the file referenced
  it (`rallypack_p90.rs`'s "bot_probe" is an unrelated fixture package
  id). It is git-tracked and was unmodified at HEAD, so
  `git checkout -- crates/sim/tests/bot_probe.rs` restores it.
- **Kept, refreshed**: `crates/sim/tests/bls_diff.rs`'s ignored
  `bls_vs_world_json` diagnostic — its `SK_WORLD` default now points at
  `content/addons/speedkart-pack/gamemode_speedkart/server/assets/tracks/`
  (the pack ships in the default content tree); the test still skips
  without `SK_BLS`. `cargo fmt --check` clean.

### Remaining SpeedKart paths repointed; shipped-kart regression tests restored (2026-12-15) — done
- **`crates/vehicles/tests/speedkart_pack.rs`**: 12 `Pack::load` paths
  `.research/speedkart-pack/speedkart-karts/assets/vehicles.json` →
  `content/addons/speedkart-pack/speedkart-karts/assets/vehicles.json`.
  These are the shipped-kart regression tests (V21 controls, suspension
  rebound, brakes, skids, drift, chase cameras) — genuine content guards,
  not research probes. The kart subpack ships under
  `content/addons/speedkart-pack/speedkart-karts/` (promoted before the
  unhashify began; 0 renames in that family).
- **How it rotted**: `6027cc5dc` ("the engine follows the restructured
  packs") repointed these 12 lines from `content/speedkart-pack/…` to
  `.research/speedkart-pack/…` — the research location at that time — and
  the pack later moved again into `content/addons/` without the tests
  following. The paths are runtime strings, so CI's
  `cargo clippy --workspace --all-targets` type-checks them fine, and CI
  only ever *runs* `cargo test -p bri-client --test x11_wheel` (plus
  python unittests) — no CI job exercised bri-vehicles tests, and no local
  verification round included `-p bri-vehicles` until this session.
- **`crates/sim/tests/bls_restore.rs`**: same `SK_WORLD` default repoint
  as `bls_diff.rs` (kart pack now cited as living in the default content
  tree); still ignores without `SK_BLS`.
- **Checked, untouched**: `speedkart_traction.rs` builds karts
  programmatically (no file reads); `handling.rs` reads
  `packages/playground/` (unrelated). Residual `.research` mentions in
  `crates/` are all inert: fixture string in `addon-import/tests/import.rs`
  (a Windows desktop path inside test data), doc-comment example labels
  (`.research/v20-dso`) in `audio-import`/`audio`, and the historical
  comments above. No stale `weapons/debris` references remain in `crates/`.
- **Verification**: the three repointed binaries green in isolation (50
  passed, 0 failed — 12 of them `speedkart_pack`); full
  `cargo test -p bri-vehicles` round exit 0 with no failed results
  (160 passed / 64 ignored, 0 failed results, across its result lines); `cargo fmt --check` clean.

### Final verification, all rounds (2026-12-15) — done
- **Gate**: `./target/release/bri-client --check content` exit 0 —
  15 maps / 725 brick definitions / 35-of-35 save pictures / 14 maps lit /
  115 fallbacks, identical to the baseline; no Add-On left out. Release
  build exit 0; `cargo fmt --check` clean; tutorial validation unit test
  passes.
- **Core** (`-p bri-content -p bri-sim -p bri-net -p bri-audio
  -p bri-convert -p bri-package`, no-fail-fast): exit 0 — 155 `ok`
  result lines, zero failures (post-`bot_probe` deletion; the earlier
  round's single red was the stale-path probe the user retired).
- **Vehicles** (`-p bri-vehicles`, full): exit 0 — 160 passed / 64
  ignored / 0 failed, after the `speedkart_pack.rs` repoint.
- **Foliage**: 7 passed / 8 ignored. **`bundled_builds`**: 2/2 pass
  (the `import_saves` output-dir fix confirmed in the test harness).
- **Client** (`-p bri-client`, clean post-pin-fix rerun): exit 101 with
  6 failures out of 1297 tests (1069 passed,
  222 ignored). The failure set is byte-identical to the
  pre-pin-fix run and every one is pre-existing — no surgery regression:
  1. `a_driven_vehicle_is_drawn_smoothly_through_corrections` — the
     known baseline vehicle-motion failure.
  2. `brick_respawn::rocketed_free_build…`, `tool_kill_feel::tool_kills_fall…`,
     `transport::ui_transport_pipelines…` — "no ready event" at 0.01 s:
     the deterministic test-side bug documented in
     `docs/progress/2026-12-14-reference-family-extraction.md`
     ("Pre-existing failures, not ours"): commit `a52205392` made
     `Worker::start` emit `Event::StreamSource` before `Event::Ready`
     while these tests take one `events.recv()` expecting `Ready`. All
     involved files untouched at HEAD; the synthetic variants never read
     `content/`; reproduces identically in isolated runs. Left as found.
  3. `avatar_animation_render::turning_footfalls…::synthetic` — "directional
     transitions were not exercised: 0"; same doc: "fails at clean HEAD";
     reproduced in isolation here.
  4. `first_person_view::ordinary_local_view…` — visibility camera-matrix
     assertion (`first_person_view.rs:355`); same doc: a timing flake
     under parallel load (the doc saw it pass with the target alone;
     here the two-test binary still failed it — untouched code either
     way, synthetic fixture room, no live content).
  Isolation reruns of all five binaries reproduced every failure
  deterministically; the 12-14 doc's GPU-contention failures
  (`vehicle_first_person` OOM, `app_item_render` SIGSEGV class) did not
  appear in either run.
- **Conclusion**: gate at baseline, core/vehicles/foliage/bundled green,
  and the client suite's only reds are the six pre-existing failures
  above — the content surgery (unhashify, debris merge, tutorial
  sorting, 60-pin refresh) introduced no test regressions.

## Audio clip distribution — Add-On sounds to their own folders (2026-12-15)

`content/base/audio/clips/` mirrored V20's two-root nesting
(`add-ons/<Name>/` vs `base/data/sound/`) inside a single flat pack — layout
bag the engine never needed. The reorg distributes clips by ownership: a
clip owned by one Add-On that has a folder in the reorganized packs lives in
that folder's `assets/sounds/`; everything else stays in the base pack,
flat. Clip **ids** (`v20/clip/...`) are untouched — they are what all 131
sounds and 250 triggers reference — only `clips[].file` storage paths and
the new optional `addon_dir` change.

### Engine mechanism

- `crates/audio/src/schema.rs`: new optional `ClipEntry.addon_dir`
  (content-root-relative dir, e.g. `addons/weapon-pack/weapon_gun`;
  `skip_serializing_if` so non-addon entries serialize exactly as before).
  Validation rejects empty, `..`, absolute, and backslash paths; new
  `ClipEntry::path_in(root)` resolver joins pack-relative or root-relative.
- `crates/audio/src/bank.rs`: `BankOptions.content_root: Option<PathBuf>`
  (default `None` = old behavior). A clip with `addon_dir` and no root — or
  one that resolves outside the root — fails loading with a clean
  `AudioError::Manifest` naming the Add-On dir.
- `crates/client/src/audio.rs`: `ClientAudio::load` keeps its signature
  (delegates with no root); new `load_with_root` threads the content root.
  `crates/client/src/app/load.rs` production path calls
  `load_with_root(&content.paths.audio, Some(&content.paths.root), ...)`.
- Call sites updated: `v20_fidelity.rs` (+`content_root()` helper),
  `tool_swishes.rs`, `crates/audio/tests/real_pack.rs`, `audio_evidence`
  (optional `--content-root`); the pinned-importer-side generators
  (`convert.rs`, `tests/common/mod.rs`) emit `addon_dir: None`.
- New mechanism test `crates/audio/tests/bank.rs::addon_stored_clips_resolve_under_the_content_root`:
  temp-dir tree with one addon-stored clip loads with a root, fails clean
  without one, and an escaping `../` addon_dir never reaches the filesystem.

### File surgery

Backup: `/tmp/opencode/audio-pre-flatten/` (whole pack, 6.4 MB) + shas in
`/tmp/opencode/audio-flatten-shas-pre.json`; plan/apply/fix records in
`/tmp/opencode/audio-flatten-{plan,apply,fix}.json`.

- **20 movers** → `<content>/addons/<pack>/<addon>/assets/sounds/<basename>`:
  cosmetics emote_alarm ×1; vehicle item_sports ×3, vehicle_horse, tank,
  pirate_cannon ×1 each; weapon projectile_pong ×3, projectile_radio_wave
  ×2, bow, gun, push_broom, rocket_launcher, spear ×2, sword ×2 (13
  destination folders, established `assets/sounds/` convention).
- **92 stayers** → flat `clips/<basename>`: 51 base-origin, 41 orphan-addon
  (Music, Sound_Beeps, Sound_Phone, System_ReturnToBlockland owners) incl.
  the 4 multi-owner clips that cannot live in one addon folder (rocketloop,
  tntexplode, fastimpact, impact2a). Zero basename collisions at any
  destination; zero nested dirs remain under `clips/`.
- `manifest.json` rewritten line-wise (serde 2-space style, no trailing
  newline; no JSON round-trip): 112 `file` line edits + 20 `addon_dir`
  insertions, nothing else touched. Diff classification: added lines are
  only `file`/`addon_dir`, removed lines only old `file` lines; top-level
  keys, clip-id order, every sha256, and the `sounds`/`triggers` arrays are
  identical.
- 26 newly-empty dirs pruned with `rmdir` only.
- **Bug caught mid-surgery**: the apply script's destination builder dropped
  the `addons/` level, placing 20 files at `content/<pack>/...`. All 20
  relocated with re-verified shas, the 42 stray dirs rmdir'd, `content/`
  top level restored (`audio-flatten-fix.json`).
- **Byte identity**: pre-surgery clip multiset == post-surgery multiset
  (112 = 112, zero missing, symmetric difference 0).
- Docs: `content/base/audio/README.md` divergence note rewritten;
  `clips-map.md` regenerated from manifest sources (112 rows, sorted by
  stored path); `crates/audio/README.md` leftover `data/audio` → `audio`
  path fixes ×3.

### Verification

- Gate `./target/release/bri-client --check content`: exit 0 at the exact
  baseline — 15 maps / 725 brick definitions / 35-of-35 save pictures /
  14 maps lit / 115 fallbacks / 11 import-health warnings (none audio).
  The gate loads the bank with `verify_hashes: true`, so addon-stored clip
  resolution is proven end-to-end through the production path. Final-source
  re-run after the clippy fix: exit 0, the same baseline numbers, the same 11
  import-health warnings.
- `cargo test -p bri-audio`: 111 passed / 0 failed incl. the new mechanism
  test; final-source re-run: 111 passed / 0 failed / 0 ignored.
- Core round (`bri-content sim net audio convert package`): exit 0, 155 ok
  result lines, 0 failures.
- Client suite (run before the final source; not rerun per the new no-GPU
  testing policy): 8 failures = the six documented pre-existing failures
  (identical names) + 2 `vehicle_first_person` wgpu "Out of Memory" panics —
  the GPU-contention class documented in
  `docs/progress/2026-12-14-reference-family-extraction.md`; isolated
  single-thread rerun passes 4/0/3, exit 0. Zero surgery regressions.
- Workspace clippy `-D warnings`: first pass flagged my own `collapsible_if`
  in the new schema validation — collapsed to a let-chain. Final-source
  reruns: workspace clippy exit 0, release rebuild exit 0.

### Caveats

- Pinned importers/generators untouched: a fresh `bri-audio-import` run
  recreates a numbered pack with hash-named pack-relative clips and
  `addon_dir: None` — the distribution is local divergence, documented in
  the pack README, not something to feed back into the generator.
- `content/` is gitignored: no git safety net; the backup and sha records
  stay in `/tmp/opencode/`.

## Tutorial launch fix — folder map ids reach the rules (2026-12-15)

Playing the Tutorial from the main menu failed with *Connection Failed:
The tutorial rules belong to the Tutorial map*.

### Cause

The reorg moved the Tutorial map out of the base bundle into
`content/addons/maps-pack/map_tutorial/`. The catalog serves it under the
folder's namespaced id `map_tutorial:map/map_tutorial`; `StartTutorial`
hosts with the v20 mission id `v20/add-ons/map_tutorial/tutorial.mis`
(`bri_sim::tutorial::MAP_ID`), which `MapCatalog::get` resolves to the
folder and `app/session.rs` canonicalises before the world is built. The
id plumbing was already dual-aware — `is_map` accepts both ids, unit-tested
as "the tutorial map answers to both its ids" — but `TutorialMap::new`
still compared the loaded scene's id to `MAP_ID` by strict equality, so
the folder scene tripped the guard whose purpose is keeping the tutorial
rules off other maps. The walkthrough test that plays the Tutorial through
the real App is `#[ignore]`d (needs converted content + loopback QUIC),
and the synthetic sim tests build sessions with the legacy id directly, so
no verification round could catch this.

### Fix

- `crates/sim/src/tutorial.rs`: the `TutorialMap::new` guard is now
  `is_map(&scene.id)` — the same predicate `Session::set_tutorial` and
  `MapContent::load` already use. The guard's meaning is unchanged; the
  legacy mission id and the folder id both answer.
- `crates/client/tests/tutorial_walkthrough.rs`: the "Play Tutorial
  started …" assertion uses `is_map` instead of strict equality against
  `MAP_ID`.

Pre-existing bug exposed by the reorg — `crates/sim/src/tutorial.rs` and
`crates/net/src/map_content.rs` were untouched by every surgery round.

Static cross-checks while fixing: the folder scene keeps all 33 trigger
nodes (`source_class` + `datablock`) and the `TutorialLookTarget` marker;
its 17 distinct trigger datablocks are exactly the set
`ZoneKind::from_datablock` maps; the tutorial pack's `Tutorial_Part1/2`
worlds carry the legacy `MAP_ID`, which `load_pack`'s `is_map` guard
accepts.

### Walkthrough follow-ups (found by the first real run of the ignored test)

The launch fix put the headless playthrough into the game for the first
time; it then surfaced two further pre-existing gaps in lessons the test
had never reached. Neither is caused by the reorg — the base and folder
Tutorial scenes are node-identical (51/51, zero transform differences).

- **Ride — horse jump trigger (test tuning).** The scripted player ran at
  the horse's centre with a 0.3 reach and jumped under 1.8, but the
  horse's body stops the player capsule ~1.89 out, so the trigger never
  fired and the walk stalled. v20 boarding (`session/vehicles.rs`) is
  contact + the player's own move hitting the mount + feet above the
  mount's origin + a free seat — untouched engine code. The test now
  jumps under 2.6, which is how a person plays it: jump early, fly into
  the body.
- **Diving — pool exit was frame-luck (test tuning).** The win zone can
  fire while the player is mid-jump at the rim, so the old trailing
  `settle()` sometimes dropped them back into the second pool (feet
  y 92.05 vs 94.4 ground) and the next lesson's `walk` — which does not
  jump — stalled against the pool wall 3.6 out. The test now climbs out
  the way the lesson's own tip says ("Press spacebar to get out of the
  water"): jump held, heading for the range north of the pools, until
  the player is dry (feet ≥ 93.8) and past the pool's north rim (z ≤
  88.0), 8 s bounded.
- **Shooting — the Gun item was not installed (content row).** Tutorial
  world part 2, brick 19, spawns `item_ui:Gun`, which
  `WeaponContent::resolve_world_items` binds through the merged pack's
  display-name aliases. The installed set had no "Gun": the base pack
  carries Hammer / Printer / Wand / wrench, and the only enabled
  weapon-addon items are the Slayer flags. The receipt-backed
  `weapon_gun` Add-On (`content/addons/weapon-pack/weapon_gun`, v20 zip
  sha256 `5a5f3176…`, audited 2026-12-15) sat among the 162 staged but
  uninstalled folders — never listed in `content/packages.json`, before
  or after any surgery round. One row installed it:
  `{"id":"weapon_gun","version":"1.0.0","side":"shared","dir":"addons/weapon-pack/weapon_gun"}`
  (backup of the pre-row file: `/tmp/opencode/packages.json.pre-gun-install`).
  No id, weapon, or sound collisions with the base pack; gate at exact
  baseline with the row in.

### Verification

- `cargo fmt --check`: clean.
- `cargo test -p bri-sim`: exit 0.
- Clippy (`bri-sim` + `bri-client`, all targets, `-D warnings`): exit 0
  (the first run's single hit was my own `redundant_closure` on the new
  assertion — fixed the same session).
- Release rebuild: exit 0; gate `--check content` at baseline (15 maps /
  725 brick definitions / 35-of-35 save pictures / 14 maps lit / 115
  fallbacks / 11 import-health warnings) — twice, before and after the
  `weapon_gun` row.
- `tutorial_walkthrough --ignored` — headless, real `content/`, loopback
  QUIC, no window/GPU per its own docs: exit 0, 1 passed / 0 failed,
  172.7 s — every lesson through Target Practice. (First green run after
  the three follow-ups above; earlier runs: sim 0, clippy 0, build 0.)

## Tutorial force-enables its Add-Ons when the game starts (2026-12-15)

The Tutorial's lessons hand out content from Add-Ons a player may have
turned off — the walkthrough then soft-locks where a lesson waits on an
item or vehicle that never arrives. A host now forces the Tutorial's
Add-Ons on for its game, mirroring how a chosen game mode force-enables
and locks its own (`crates/client/src/app/addons.rs` rows locked by
`mode.add_ons`, optional dependencies left toggleable): the forced Add-Ons
run for the hosted game only, and the saved lists keep whatever they say.

### What the Tutorial needs beyond the base game

- **`weapon_gun`** — part 2, brick 19, spawns `item_ui:Gun`, whose alias
  only the `weapon_gun` pack provides (the base pack carries Hammer /
  Printer / Wand / wrench).
- **`vehicle_horse`** — the Ride lesson's horse (`v20.vehicle.horsearmor`,
  `content/addons/vehicle-pack/vehicle_horse`).
- **`projectile_gravity_rocket`** — part 2, brick 87 (runtime 131), the
  print-room door's `spawnExplosion` names `v20.projectile.gravityrocketprojectile`.
  Event datablock parameters validate against bindings built from the
  merged weapon pack's projectiles (`crates/sim/src/session/events.rs`),
  so with the Add-On off the door logged "Invalid typed event parameter"
  and no explosion; forcing it on binds the projectile and clears the
  warning. The set lives in `bri_sim::tutorial::REQUIRED_ADD_ONS`.

### Implementation

- **`crate::packages::forced_rows`** (`crates/client/src/packages.rs`):
  appends installed Add-Ons the list does not hold yet — discovered
  through `Library::scan`, so a disabled one is found — sides normalised
  by `follow_manifest_sides` + `follow_companions` exactly as
  `PackageSet::load_root` does, and reports ids the library does not hold
  instead of forcing them (a host cannot turn on what is not installed;
  the host warns "The Tutorial needs Add-On {id}, which is not
  installed"). Unit-tested: appended rows keep manifest sides, a second
  force is a no-op.
- **`App::force_tutorial_add_ons` / `App::host_addon_set`**
  (`crates/client/src/app/session.rs`): the saved list plus the forced
  rows when the hosted map `is_map`s the Tutorial (v20 mission id or
  `map_tutorial` folder id alike); the bool says whether the list
  changed, so a host whose loaded content already holds them need not
  reload.
- **Three entry points, one list.** `host()`'s `!packages_from_tools`
  branch applies `host_addon_set`; the UI dispatcher's queue path
  (`crates/client/src/app/actions.rs`) computes it for the action's map
  (`HostGame.map`, `StartTutorial` → `MAP_ID`); `resume_after_sync`
  (`crates/client/src/app/addons.rs`) does the same for the action a
  conversion wait resumes. A `Downloaded` join is left alone: its
  loading-screen map is display text, not necessarily an id, and a join
  loads what the host sent.
- **The first-host trap.** `App::load` sets `packages_from_tools = true`
  when nothing was left out (`crates/client/src/app/load.rs`), so the
  first host reuses the startup load instead of redoing it — which
  skipped every forcing point above. `host()` therefore also forces on
  the reuse path, applying the set only when forcing actually added a
  row: a normal Tutorial start (Add-Ons on) keeps its instant first host,
  a start with an Add-On off reloads once, as any list change does.
- **A missing horse must not stop the game.** `AvatarAssets::load_horse`
  was fatal at startup (`load.rs`) and in the reload worker
  (`PreparedPackages::load`): with the horse Add-On off the client could
  not boot at all — the feature was unreachable, and disabling the
  Add-On in the UI could not apply. Both sites now report "The horse body
  will not be drawn" and continue, as tutorial targets already do; the
  Tutorial's own host forces the Add-On on, and any game whose content
  has the horse gets its body.

### Verification

- Disabled-state end-to-end: `weapon_gun` and `vehicle_horse` moved to
  `packages-disabled.json` (rocket already off; backups + sha256 in
  `/tmp/opencode/force-disable-test/`), `tutorial_walkthrough --ignored`
  exit 0 — 1 passed / 0 failed, 183.9 s, all lessons through Target
  Practice. The two failed attempts before it are the findings above:
  the fatal startup horse load, then the first-host trap (log showed
  "Content hashes: 104 packages" — the saved list — and the rocket
  event warning still firing).
- Enabled state (restored, sha256-verified): walkthrough exit 0, 182.4 s;
  gate `--check content` at baseline (15 maps / 725 brick definitions /
  35-of-35 save pictures / 115 fallbacks / the 11 import-health
  warnings), exit 0.
- `cargo fmt --check`, Clippy (`bri-sim` + `bri-client`, all targets,
  `-D warnings`), `cargo test -p bri-sim` (1308 passed / 0 failed),
  release build: all exit 0. The 21 `app::addons` + `packages` unit
  tests, including the reload-flow ones, pass. No GPU test binaries run.

## Default keeps the core Add-Ons on, and the Letters/A bail reports (2026-12-15)

The Add-Ons screen's Default button swept the original game's own stock
off. `add_ons::defaults()` turns off every enabled package that is not
required (`v20-*` base) and not a shipped-on entry of
`packages/default-addons.json` — but this engine packages all of v20's
stock as ordinary Add-Ons, and the default list names only the 82 engine
entries, so the 14 stock maps, the decals, faces, grounds, skies and
waters, and the 36 GUI stock packs v20 ships on were swept off like any
community Add-On. With `print_letters_default` among them, the sim's
hard bail — `Native tool catalog requires the original Letters/A
default` — made `--check content` and the game itself fail to boot.
Found on this machine during the force-disable test above: the Defaults
press moved the registry from 106 on / 94 off to 85 / 115, sweeping 74
packs and flipping 53.

### What v20 does

`ClickDefaults` in `defaultAddOnList.cs` deletes every `$AddOn__*`
choice, re-execs the list, and unchecks the GUI boxes the list does not
set to 1: the 55 stock Add-Ons it names are turned back on, and the GUI
is built solely from `Add-Ons/*/server.cs`. The stock the list never
names as a choice — the `Map_*`, `Decal_*` and `Face_*` zips (no
`server.cs`, so never Add-Ons list entries at all) and the grounds,
skies and waters the base data carries — is simply always there. The
engine's Default button had no equivalent of either half.

### The fix

- **`packages/core-addons.json`** (new, committed): the 77 core ids —
  14 maps, 7 decals/faces, 20 grounds/skies/waters, and the 36 GUI
  stock packs v20's list turns on that the default list does not carry
  (`brick_arch` … `weapon_sword`). Every id is an installed engine id;
  none overlaps `default-addons.json`, none is a reserved `v20-*`, and
  the packs declare no dependencies or companions, so a core turn-on
  drags nothing in and no core pack goes with a swept dependent.
  `Server_ServerMusic` is *not* core: its provenance is Zapk's
  community script, and v20's `Add-Ons` folder has no such Add-On.
- **`bri_package::core_addons`** (new module): bakes the file in with
  `include_str!` like `defaults`, validates ids and schema on first
  use, and pins the whole list in a test — adding, removing or
  reordering an id is a deliberate edit made against v20's stock.
- **`add_ons::defaults()`**: core ids are kept out of the off-sweep,
  and one found off is turned back on — v20's Defaults re-turns its
  stock on, and its non-choice stock is always on. The notice counts
  both directions. New test `defaults_keep_the_core_add_ons_on`: a
  core map and weapon stay on, an off core vehicle comes back, and a
  community pack (`speedkart-karts`) is swept.
- **`tool_catalog.rs`**: the Letters/A hard bail is now a report —
  "The original Letters/A default is not in the content; planted
  bricks will carry no default print." and `default_print: None` — the
  way the tutorial targets and the horse body were softened above: the
  session names missing prints per brick, so a missing default degrades
  one feature instead of bricking the boot. The test now asserts the
  catalog builds without it, and the ignored native test's artifact
  field reads `missing_default_not_fatal`.

### This machine's state

- Registry restored to the exact pre-click state — 106 on / 94 off,
  verified identical to the `/tmp/opencode/force-disable-test/`
  backup: the 74 swept packs on, the 53 flipped off. The swept state
  was backed up first (`/tmp/opencode/swept-state-2026-12-15/`, shas
  included).
- `add-on-choices.json` now reads `defaults: false` (old file kept in
  the same backup). With `defaults: true`, `restore()` re-runs
  `defaults()` at every launch — which would sweep the 23 non-core
  packs that were on pre-click and are not list entries (community
  Add-Ons and their rules packs — `gamemode_speedkart`,
  `player_fluidity`, the `playground-*` family, `speedkart-karts`,
  `server_servermusic`, …) off again. `defaults: false` with an empty
  `packages` replays nothing, and `--check` never replays or writes
  anyway.
- The 26 core packs the force-disable test turned off stay off in the
  registry. Pressing Defaults in the game now turns them back on — the
  v20 mirror — which is the one behavior change to expect from this
  fix.
- The in-list entries shipped off (`bot_blockhead`, `bot_hole`,
  `bot_shark`, `bot_zombie`, `gamemode_slayer`, `gamemode_slayer_ctf`,
  `ragdoll`) were swept *correctly* by the old code — Defaults
  unchecks what the list does not turn on. The restore puts them back
  because the restore is the pre-click state, not because Defaults
  should keep them.

### Verification

- `cargo test -p bri-package core_addons`: 2 passed.
- `cargo test -p bri-sim --lib tool_catalog`: 3 passed, 1 ignored
  (requires generated v20 content).
- `cargo test -p bri-client --lib add_ons`: 19 passed, including
  `rows_group_explain_and_toggle` (synthetic ids, untouched by the
  core list) and the new core test.
- Clippy (`bri-package` + `bri-sim` + `bri-client`, all targets,
  `-D warnings`): exit 0. `cargo fmt`: the run touched only the files
  this change edits; the tree's other uncommitted WIP diffs are
  content, not formatting.
- Release build: exit 0 (12m 39s — the WIP tree's crates recompiling
  under the optimized profile). Gate `--check content`: exit 0 at
  baseline — 15 maps / 725 brick definitions / 35-of-35 save pictures /
  14 maps validated / 115 fallbacks / the 11 import-health warnings —
  with no Letters/A bail: the restored registry's `print_letters_default`
  is on, and the softened catalog would report rather than fail even if
  it were not. No GPU test binaries run.

## Ground/sky/water Add-Ons get their own Environment category (2026-12-15)

The Add-Ons screen grouped every ground, sky and water pack under "Other"
because they each provide only the `image` kind, which no heading matched.
The image packs were: Ground Bedroom/Lava/Plate/TT/White, Sky
Blank/Blue2/Halloween/Heat2/Limbo/Skylands/Slate Desert/Slate Storm/
Spooky1/Spooky3/Sunset, and Water Brick/Default/Lava/White.

`CATEGORIES` in `crates/client/src/add_ons.rs` now has an `Environment`
heading matching `image`, placed after `Weapons & Items`/`Bricks`. That
order matters: `gamemode_slayer` also provides images but its `weapons`
and `bricks` match an earlier heading first, so it stays in Weapons &
Items while the 19 pure-image scenery packs move to Environment.

### Verification

- New unit test `environment_packs_group_under_environment`: ground_bedroom,
  sky_blank and water_default land in "Environment"; gamemode_slayer stays
  "Weapons & Items". Passes.
- All 19 existing `add_ons` unit tests still pass; `cargo fmt --check`
  and clippy `-D warnings` clean.

## SpeedKart move-back verified; the bot probe adapted to the restructured layout (2026-12-15)

The SpeedKart pack moved back into `content/addons/speedkart-pack/`
(`gamemode_speedkart` content+server, `server_servermusic`,
`speedkart-karts`, and `brick_demianscbfix`, restored there as the rules
pack's missing dependency). The registry lost all five entries in the
sweep: re-added from the pre-removal backup, whose dirs already match the
new location. `bot_shark` + `bot_shark-rules` were installed but off, and
SpeedKart rules hard-require them (an unmet dep excludes the whole rules
pack); they were on before the sweep, so they were enabled again.
Registry: 128 on / 8 off, no missing dirs, no orphans.

### Verification

- `bri-client --check content`: exit 0 — 14 maps / 721 brick definitions /
  35-of-35 save pictures / 14 maps validated / 95 fallbacks. The one
  remaining problem is the Demian pack's own import report (a repeated
  datablock finding); its 270 bricks are in the catalog and no track
  references the two bricks the reader refused.
- `bri-vehicles`: `speedkart_pack` 12/12 and `speedkart_traction` pass
  against the new location unchanged.
- `crates/sim/tests/bot_probe.rs` (written pre-restructure) adapted:
  - The `map_bundle` role no longer exists. A test-side `map_providers`
    mirror of the host's builds `MapCatalog::without_base`, and the legacy
    `v20/add-ons/map_slate/slate.mis` id canonicalises through it to the
    `map_slate` Add-On's own directory.
  - The `vehicles` role is optional now: the dedicated host falls back to
    an empty base pack, and the test mirrors that.
  - Bot kinds are read from every `bots` file a manifest declares
    (`bri_net::content_identity::bot_providers`' rule), not just
    `assets/bots.json`: Blockhead carries a second file for its hole bot.
    Reading only the first is why green-hills spawned 1 bot from 22 holes.
  - Two hardcoded pack paths gained their `addons/` prefix.
- `bot_probe`: 7 passed / 0 failed / 1 ignored (`race_drivers` needs
  `BRI_SPEEDKART_CONTENT` with the Red Raceway host preview). `cargo fmt`
  and clippy clean. The `bri-sim/bot_probe` CI skip stays (content-bound).
