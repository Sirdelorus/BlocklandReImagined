# Regenerating native content from a v20 install

**Status note (2026-12-15):** the 14 reference maps no longer live in a
`content/base/map-bundle-017` pack. They are self-contained Add-On folders
under `content/addons/map_*` (each shipping its own asset index, lighting
sidecar and baked volumes), and the generated `content/packages.json` lists
them as Add-On rows instead of the bundle's `map_bundle` role. The
regeneration path this document describes (`crates/package/base-packages.json`,
`tools/regenerate_content.py`, `tools/bootstrap.py`) still targets the bundle
world and must be re-wired — import the maps as Add-Ons (`bri-import-addon
map`), enrich and bake lighting per folder, list the folders in the generated
manifest — before it runs against a v20 install again. Until then, do not run
bootstrap over the current tree; it would resurrect the bundle.

Also (2026-12-15): the existing `content/base/data/audio` was renamed
in place for browsability — clip files mirror their v20 clip ids under
`clips/` instead of `clips/<sha256>.<ext>`, with `manifest.json`
`clips[].file` updated in lockstep (bytes and hashes untouched, so
hash-verified loading passes) and `clips-map.md` added for Add-On
provenance. `bri-audio-import` still emits hash names; a regenerated pack
will not carry the rename or the map.

Also (2026-12-15): the avatar pack's texture catalog was restructured in
place — the 53 community-zip face/decal PNGs moved out of hashed names in
`content/base/client/avatar` into seven Add-On folders under
`content/addons/` (`face_default`, `face_jirue`, `face_mythbusters`,
`decal_default`, `decal_jirue`, `decal_worm`, `decal_hoodie`) with a
`package` field on their catalog entries, and the ten vanilla textures
renamed to readable paths mirroring their v20 sources (bytes and hashes
untouched, so hash-verified loading passes; keys and ids unchanged).
`avatar_material_bundle` still emits the single-pack hash-name layout with
no `package` fields, and the seven `packages.json` Add-On rows are
repo-authored — regenerating the avatar pack loses the restructure; re-wire
before the next v20 run (same caveat as the map bundle above).

Also (2026-12-15): the environments pack's catalog was restructured in
place — the Steam Add-On pictures (108 hash-named textures from its
`Sky_*`, `Ground_*` and `Water_*` Add-Ons) moved out of
`content/base/effects/environments` into twenty Add-On folders under
`content/addons/` (`sky_*`, `ground_*`, `water_*`) with V21-style flat
lowercase filenames and a `package` field on their catalog entries; the one
remaining vanilla picture was renamed from its hash to `snow.png` (bytes and
hashes untouched, so hash-verified loading passes; entry ids, labels and
source strings unchanged). `environment_pack` still emits the single-pack
hash-name layout with no `package` fields, and the twenty `packages.json`
Add-On rows are repo-authored — regenerating the environments pack loses the
restructure; re-wire before the next `--steam` run (same caveat as the map
bundle and avatar pack above).

Also (2026-12-15): the geometry pack was unhashed in place for
browsability — all 719 hash-named files in `content/base/bricks/geometry`
carry readable slugs of their v20 sources (`pumpkin-base.brick.json` for
`Add-Ons/Brick_Halloween/pumpkin_base.blb`, `2x2x2cone.glb` for
`base/data/shapes/bricks/2x2x2cone.dts`), with the manifest's `output`
fields and the stock catalog audit's 154 `native_mesh` bindings rewritten
in lockstep (file bytes untouched; `--check content` passes at baseline).
The `geometry` step (`bri-convert`) still emits hash names and hash-derived
stems, so a regenerated pack will not carry the rename. The hash-named
local copies inside the Add-On and extra-pack folders (map and vehicle
bundles reference those copies, not the pack) and the import-time
provenance records (the weather pack's `sources[]` and `.source` files,
`map_forest`'s `import-generation.json` and `import-report.json`) were
deliberately left alone.

Also (2026-12-15): `content/base/` was restructured into a V20-style type
tree — the 17 pack directories now sit under six semantic parents
(`bricks/{catalog,geometry,materials}`, `client/{ui,avatar}`,
`effects/{library,runtime,weather,foliage,environments}`,
`weapons/{pack,items,debris}`, `worlds/{saves,tutorial}`,
`data/{audio,events}`). Role→dir resolution is config-driven, so only the
`dir` strings in `content/packages.json` and `crates/package/base-packages.json`
plus the hardcoded path literals in crates/tools/docs moved; no engine code
changed. Every remaining hash-named file in `content/base` (224 across the
worlds saves/tutorial, both effects packs, items, weather, events and
foliage, provenance sidecars included) was then renamed to readable names
mirroring their v20 sources, with every referencing manifest field rewritten
in lockstep and each rename sha256-verified (bytes and bare-sha provenance
fields untouched, so hash-verified loading passes). Generators diverge on
both counts: `bri-convert`, `import_saves`, `tutorial_pack`, `fx-import`,
`weather-import` and the events tooling still emit flat hash-named packs,
and `regenerate_content.py` resolves dirs from `base-packages.json` — a
regenerated tree will not carry the type tree or the renames. The ignored
generated-content tests that hardcoded hash names were updated to the new
names but not run (no-build policy this session) — `crates/client/tests/
old_saves.rs` was later deleted outright (user decision, 2026-12-15; all
of its tests were `#[ignore]`d), while `pong.rs`/`slides.rs` stay because
they also carry active synthetic tests unrelated to content names. `base-packages.json` still
lists a `base/map-bundle-017` row whose directory exists nowhere — flagged,
not invented (see the status note above).

Also (2026-12-15): the type tree was slimmed further, same day. The effects
source library merged into the runtime pack — `content/base/effects/library`
(21 files) moved to `content/base/effects/runtime/source` (checksum-verified
move; `library/` removed empty), with the `v20-effects` role's `dir` updated
in `crates/package/base-packages.json` and `content/packages.json`;
`bri-fx-import`'s usage text, its README and `ui_runtime_probe`'s literal
path now read `runtime/source`. `content/base/data` was folded away:
`data/audio` → `base/audio` and `data/events` → `base/events`, the
`v20-audio`/`v20-events` `dir` strings updated in both lists, and the
audio `client_integration` example's default pack path plus the audio/
audio-import/events doc examples retargeted. The audio manifests'
`pack_id` still reads `data/audio` as a diagnostic label — it is not a
resolution path (`SoundBank::load` resolves clips relative to its pack
directory argument), and the bytes are untouched. `base/` now holds seven
parents and `effects/` four (`runtime` — which carries `source/` inside it —
`weather`, `foliage`, `environments`). Generators need no re-wiring for
either move: `regenerate_content.py` resolves dirs from `base-packages.json`,
and `fx-import` takes its library directory as an argument.

The native v20 packs under `content/base/` are generated from an unmodified Blockland
v20 folder and are never committed. Repository-authored Add-Ons are copied in
separately. The game ships for Windows x86-64, Apple silicon
macOS and Linux x86-64. From a fresh clone:

First-party Blockhead Foley lives separately in `assets/blockhead-footsteps/`.
The weapon/resource importer includes its four WAVs in the native sound catalog;
bootstrap tracks that authored folder as an input. The original v20 sound bytes
and definitions are not replaced. An existing generated weapons catalog can be
refreshed without reimporting v20 using
`bri-weapons-import --refresh-base-foley <weapons-pack-directory>`.
This updates only that catalog; its dependent item-presentation fingerprint must
also be regenerated. Bootstrap is the full game regeneration path.

```sh
python tools/bootstrap.py --v20 "/path/to/Blockland v20"
```

`bootstrap.py` checks the toolchain first and prints the exact install command
for anything missing, then runs `tools/regenerate_content.py`, which rebuilds
every pack the client loads in dependency order and ends with
`bri-client --check` (it validates every pack without opening a window or
audio device). The v20 path is remembered in `content/_regeneration/`, so later
runs need no arguments; `BRI_V20` also works.

Model converters publish compiled GLBs and calculate manifest digests over
the bytes they write. The map, weapon and vehicle builders consume the
same geometry as the game. Rebuilding content runs these producers
directly from the v20 inputs.

The pack names come from the base package list,
`crates/package/base-packages.json`, so the output always matches what the
client loads. When the client's `--check` reports missing packs, rerunning bootstrap
builds exactly those.

The Windows regeneration path has fresh-clone evidence. Non-Windows script
recovery builds dso-sharp using a .NET SDK. Published platform startup/package
checks do not establish a fresh source-content bootstrap on every platform.
Use `python3` where that names your Python installation.

## Requirements

`bootstrap.py --prerequisites` checks these without building anything.

- Rust (stable, 1.93 or newer, from rustup) and git.
- Python 3.11+ for the full development workflow, with Pillow
  (`python -m pip install pillow`) for item presentation. Bootstrap itself
  supports 3.9+, but gate/tool tests use `tomllib` from 3.11.
- Linux: a C compiler, pkg-config and the ALSA and udev headers
  (`apt install build-essential pkg-config libasound2-dev libudev-dev`, `pacman
  -S base-devel alsa-lib`).
- The v20 install: the folder with `base/`, `Add-Ons/` and `saves/`. It is only
  read. The designated reference is the B4v21 launcher's `versions/Blockland v20`.
- To decompile the v20 scripts (once per checkout):
  - Windows: nothing extra. The script downloads the pinned `dso-sharp.exe`
    2.1.0 release and checks its SHA-256.
  - Linux/macOS: any .NET 8 or newer SDK (Linux examples: `apt install dotnet-sdk-8.0`, `pacman -S
    dotnet-sdk`). The script fetches
    dso-sharp at the 2.1.0 commit and builds it framework-dependent with
    `dotnet build -p:PublishAot=false -p:RollForward=Major`, so no native AOT
    toolchain is needed and a newer SDK runs it. Do not run `dso-sharp --help`
    by hand: outside `-X` command-line mode it waits for a key press.
- Network access for the two pinned downloads below and for cargo.

## What it does, in order

| Step | Output | Tool |
|---|---|---|
| `decompile` | `.research/v20-dso/` | dso-sharp 2.1.0 `-g blv20 -X` over copies of `base/**/*.dso` |
| | `.research/bl-decompiled/` | [bl-decompiled](https://github.com/Elletra/bl-decompiled) at `b519133` |
| `build_tools` | `target/release/` | `cargo build --release --locked` for every workspace converter and `bri-client` |
| `geometry` | maps-pass | `bri-convert` (terrain, bricks, shapes, animation, interiors, missions) |
| `brick_catalog` | stock-catalog | `stock_catalog` with the seven stock brick add-ons |
| `map_bundle` | map-bundle | `map_bundle` over every `Add-Ons/Map_*/*.mis`, lighting baked |
| `ui_pack` | ui-pack | `bri-ui-import` (needs the brick catalog for build-menu icons) |
| `brick_materials` | brick-materials | `brick_material_bundle` |
| `avatar` | avatar-pack | `avatar_bundle` (rig) then `avatar_material_bundle` |
| `effects` | effects-pass | `effect_bundle` |
| `weapons` | weapons-pack | `bri-weapons-import`, then `docs/research/item-rendering/build_presentation.py` and `bri-weapon-debris-import` into the same pack |
| `effects_runtime` | effects-runtime-pack | `bri-fx-import` (base) then `bri-weapon-effects-import` |
| `audio` | audio-pack | `bri-audio-import` |
| `events` | events-pack | `crates/events-import/import_events.py` |
| `weather` | weather-pack | `bri-weather-import` (reads the map bundle) |
| `foliage` | foliage-pack | `bri-foliage-import` (reads the map bundle) |
| `worlds` | worlds-pass | `import_saves` over v20's `saves/` and, with `--bundled`, the repository's own `saves/<Map>/` builds (copied in unchanged; Load Bricks lists them as "Bundled build"), then `bind_world_events` |
| `tutorial` | tutorial-pack | Map_Tutorial's saves through `import_saves` and `bind_world_events`, then `tutorial_pack` |
| `environments` | environments | `environment_pack` over the Steam release's `Sky_*`, `Ground_*` and `Water_*` Add-Ons (empty without `--steam`) |
| `check` | | `bri-client --check content` |

The held-item presentation also reads the UI and avatar packs, and the
weapon-debris and weapon-effects importers live outside the workspace with
their own `Cargo.lock`, built with `--locked`. Intermediate outputs (the avatar
rig, the base effects pack, unbound worlds) go to `content/_regeneration/`.

## Steam skies, grounds and waters

The Environment window's Sky, Ground and Water pickers offer what Blockland's
Steam release ships: its 13 `Sky_*` (each with its `.atmosphere` look, Slate
Storm's rain and Spooky3 Snow's snow), 15 `Ground_*` and 4 `Water_*`
Add-Ons. Give that release's folder once:

```sh
python tools/bootstrap.py --steam "S:/SteamLibrary/steamapps/common/Blockland"
```

It is remembered beside the v20 path (`BRI_STEAM` also works) and only read.
The pack is generated content like the rest: never committed, and shipped in
the release zip, so players need no Steam copy. Without `--steam` the pack is
built empty and the Sky picker offers the v20 maps' own skies; rebuild with
it before `python tools/ci_content.py upload`, so release builds carry it.
`ci_content.py pack` (and so `upload`) refuses an empty environments pack.

## Default Add-Ons

`packages/default-addons.json` declares the bundled Add-Ons, their order and
which start enabled. The Duplicator, Stunt Plane, Mirror and Workshop Toys are
among the enabled defaults; many optional Add-Ons ship disabled. Entries with
`path` use repository-authored content under `packages/<path>`. Entries with
`original` require a pinned original archive and native import/port; original
and converted game assets are never committed.

A checkout's `content/` gets repository-authored defaults when the game starts: each
is copied to `content/addons/<id>` when missing or different from the
checkout's copy. `bri-client --check` (bootstrap's last step) and `bri-server` change
nothing unless `BRI_INSTALL_DEFAULT_ADD_ONS=1` is set
(`bri_package::defaults::install_when_asked`). The push gate's content check
sets it, so each gate run refreshes the default Add-Ons in the shared main
checkout's `content/addons` from the build it is gating. A release's content already
has them.
With no `content/packages.json`, the game loads the base game's list and the
default Add-Ons installed there, the list a release ships; nothing is
written to `packages.json`, so the checkout keeps following
`crates/package/base-packages.json`. A `packages.json` of your own (the
Add-Ons screen writes one) keeps your choices: a default you turned off stays
off, and one it does not mention is turned on.

The bundled originals, classic Add-Ons such as the Stunt Plane and the
Duplicator, are never committed. Bootstrap ends by importing the copies this
machine has (`python tools/addon_bundle.py build --missing-ok`, then
`install`) into `content/addons`; a machine without them runs the game
without those Add-Ons. Rerun those two commands after pulling a change to
`packages/default-addons.json` or to a port. See
[release-builds.md](release-builds.md#the-add-ons-a-release-carries).

## Base catalog and add-on folders

Since the 2026-12-14 dedup split no brick lives in both `content/base/` and
an add-on folder. Since 2026-12-15 the stock catalog keeps only
`Brick_Treasure_Chest` of the v20 Add-On families (that package is disabled,
so its bricks cannot move to a provider — see the dated record in
`docs/audits/no-folder-addons-engine-plan.md`): Large Cubes (9), Checkpoint,
Teledoor and the five `Brick_Halloween` root bricks (pumpkins + gravestone)
moved into the add-on provider folders `brick_large_cubes`,
`brick_checkpoint`, `brick_teledoor` and the existing `brick_halloween`
(21 bricks: 16 theme bricks — coffins and skulls — plus the five roots).
`brick_arch` and `brick_v15` exist only as add-on folders.

Two regeneration caveats:

- The `brick_catalog` step merges `BRICK_ADDONS` from
  `tools/regenerate_content.py` into the stock catalog. Re-running that list
  verbatim would recreate base entries for `Brick_Arch` and `Brick_V15` and
  duplicate their add-on folders; drop those two names first (or delete the
  folders and regenerate as before).
- The step reads the decompiled `CORE` script (`.research/v20-dso/`) and the
  v20 `Add-Ons` zips. A checkout without them cannot re-run the step; the
  committed catalog stands until such a regeneration happens.
- Since 2026-12-15 a rerun would also recreate base entries for
  `Brick_Large_Cubes`, `Brick_Checkpoint`, `Brick_Teledoor` and the five
  `Brick_Halloween` root bricks (ids verbatim `v20/brick/...`) and re-emit
  their 32 geometry files into `bricks/geometry` under hash names —
  duplicating the four provider folders. Drop those families from the
  step's inputs or re-split the move afterwards.

`packages/default-addons.json` pinned `brick_large_cubes` until 2026-12-14,
when the pin was dropped (Maxwell's call — no duplicates). Since 2026-12-15
the cubes live in `content/addons/brick_large_cubes` as an unpinned provider
folder (not in `default-addons.json`), and installing the pinned original
archive under `BRI_INSTALL_DEFAULT_ADD_ONS=1` would collide with that
folder. The `brick_halloween` pin stays; that folder is the home of the 16
theme bricks and the five root bricks and duplicates nothing (see
[2026-12-14-base-addon-dedup.md](progress/2026-12-14-base-addon-dedup.md)).

The same rule extends to the 27 reference Add-On families since 2026-12-14:
their weapons, vehicles and presentation content lives only in the 26
folders under `content/addons/` (`Vehicle_Flying_Wheeled_Jeep` merged into
`vehicle_jeep`). The base weapons pack keeps the 218 vanilla defs, the
hollowed base vehicles stub was removed on 2026-12-15 (the runtime merges
the providers' `assets/vehicles.json` instead), and the base item
presentation keeps the 4 vanilla items. The 26 folders are listed in `content/packages.json` and
found by convention; they are **not** in `packages/default-addons.json` —
pinning them is an open product decision (see
[2026-12-14-reference-family-extraction.md](progress/2026-12-14-reference-family-extraction.md)).

Regeneration does not reproduce that split: the `weapons` step (its
held-item presentation merged in) rebuilds the pre-split full pack from the
v20 originals (`bri-weapons-import` reads the decompiled CORE script and the
`Add-Ons` zips; a checkout without `.research/v20-dso` cannot run that step
at all, and the committed shrunk packs stand). Re-running those steps in a
full checkout would duplicate every family back into base; drop the 26
folders and regenerate as before, or re-split afterwards.

The 2026-12-15 print split carries the same caveat: the `brick_materials`
step (`brick_material_bundle`) still writes every converted print into the
base `brick-materials.json`, while the 77 stock prints now live in six
`print_*` folders under `content/addons/` (`print_modter_default` predates
the split; the base bundle keeps only its five surfaces and evidence). A
regeneration rebuilds the base prints — `tools/verify_brick_materials.py`
audits that pre-move conversion output — so after a rerun, re-split the
prints into the folders or re-run the split move.

The same holds for the ui-pack's Add-On icons: on 2026-12-15, 106
`add-ons/*` entries were dropped from `content/base/client/ui/ui-pack.json`
— 13 moved with their bricks into the four brick providers'
`brick-icons.json`, and 93 dead duplicates (`brick_arch`, `brick_v15`,
`print_*`) whose keys are supplied by the enabled folders' own
`brick-icons.json`/`prints.json` merges (which overwrite the same schema
keys at load, so the base copies were shadowed). A ui-pack regeneration
from the v20 GUI restores all 106 entries and files; drop them again
afterwards, or leave them — the folder merges keep the keys correct.

## Reruns, stale packs and flags

Every pack the script builds gets a stamp in `content/_regeneration/stamps/`
hashing its inputs: the importer's sources and their local path dependencies,
the stamps of the packs it reads, the pinned decompiler and the v20 file
listing (paths and sizes, ignoring `.ml` lighting caches and `config/`). A rerun
prints a plan and then:

- builds packs that are missing;
- rebuilds packs whose run was interrupted (the stamp is written as unfinished
  first, and completed only when the importer succeeds);
- rebuilds packs whose inputs changed, and everything built from them;
- keeps current packs, and keeps packs that have no stamp (copied from a
  playtest package or an older checkout) untouched;
- moves a `content/packages.json` override (which pins older pack names) aside
  to `packages.json.disabled`, so the client loads the packs built here.

Flags (`regenerate_content.py`; `bootstrap.py` takes the ones marked *):

| Flag | Effect |
|---|---|
| `--v20 DIR` * | the v20 install |
| `--content DIR` * | fill another content directory instead of `<repo>/content` |
| `--plan` | print the plan and stop |
| `--rebuild STEP` * | rebuild one pack even if it is current (repeatable) |
| `--keep-stale` * | keep packs whose inputs changed |
| `--from STEP`, `--only STEP` | narrow the steps |
| `--redecompile` | redo the decompile step |

The workspace converters and `bri-client` are always built together as one
package set (a no-op when nothing changed; a narrower set would change cargo's
feature unification and recompile the client). A stale-input rebuild can be large after a
`bri-convert` change, because most packs depend on it. When an importer's
command line changes, bump its recipe number in `STEP_INPUTS` so existing
stamped packs rebuild.

The geometry pass always rejects two stock files on purpose (a brick fragment
that is not a standalone BLB, and a DTS v18 editor marker). The script accepts
those, reports and skips failures in add-ons v20 does not ship, and stops on any
other stock conversion failure.

## Mission lighting

Map lighting is baked by `map_bundle` from the originals, a port of v20's
own sun lighting pass. It does not read `.ml` lighting caches, so the output
does not depend on which maps someone has played. Accuracy against the engine's
own caches is recorded in content-conversion.md ("Mission lighting bake").

Classic and Unified retain those baked inputs. Dynamic uses a separate
`lighting-parameters.json` sidecar containing lamp positions, colors and radii;
its illumination and shadows come from the current scene. Bootstrap runs
`prepare_lighting` after map generation and before the startup check, including
when the map pack was copied in without regeneration stamps. Valid sidecars
are kept; missing or stale ones are recovered offline from the converted source.
Recovery cannot reconstruct light metadata that the original map never retained.

For an existing map pack, without reimporting the original installation:

```sh
cargo run --release --locked -p bri-render --bin prepare_lighting -- content/base/map-bundle-017
cargo run --release --locked -p bri-render --bin prepare_lighting -- content/base/map-bundle-017 --check
```

The sidecar is checked against the bundle identity and travels in the private
CI content archive. Packaged startup validation rejects missing or stale
parameters. Interactive Dynamic rendering announces a live sun/ambient fallback
if the sidecar is unavailable; it never silently reuses baked shadows.

`prepare_lighting` also bakes each map's room light (`lighting-volume-<map id>.bin`,
the bundle's fingerprint then a `LightVolume`), because Dynamic reads no
lightmaps and bodies standing in a lit room take their ambient from it. A
bundle prepared before this keeps its valid sidecar and gets only the volumes
baked on the next run; `--check` lists the missing ones without failing. In
Dynamic a missing or stale volume leaves bodies on the zone or scene ambient
and is announced when the map loads.

## Reproducibility

On 2026-09-27 a run from an empty checkout against the reference install
produced these packs byte-for-byte identical to the shipped ones: map bundle,
stock catalog, effects, weapons, item presentation, vehicles, events and
tutorial. The re-decompiled scripts are identical to the existing
`.research/v20-dso`. Most remaining differences are provenance records
(recorded paths, source labels). The stock saves keep a "awaiting catalog
binding" diagnostic on a few raw event rows that the shipped pack cleared, and
the shipped geometry pass also holds conversions of extra add-ons from an older
secondary install, which the client does not need. The regenerated set passes
`bri-client --check`.

Also (2026-12-15): `import_saves` no longer emits a `provenance/` directory
of raw `.source.bls` copies (user decision: the saves are converted and the
originals live in the v20 tree, so the copies had no point; the existing
copies were deleted from `content/base/worlds/saves/`). Regeneration now
reproduces the slim saves pack as-is. `tools/verify_world_conversion.py`
dropped its provenance-copy assertion with it; the report-sha-vs-original
check is unchanged. See the audits doc for the deleted files' record.

Also (2026-12-15): `tutorial_pack` likewise stopped emitting a
`provenance/target-setup.source.txt` copy (user decision, same rationale as
the saves provenance above; the report's `target_setup_sha256` record is
unchanged). The tutorial pack on disk was slimmed to match.

Also (2026-12-15): the tutorial recipe is now 3 — `tutorial_pack` writes
schema-3 packs with logical texture file names and a `texture_sha256`
checksum map instead of hash-named files (recipe 2→3). The weapons recipe
is now 4: after `bri-weapons-import` and the presentation merge,
`flatten_weapon_resources` repoints the importer's hash-named resources at
byte-identical readable twins, drops the hashed copies, and refreshes
`presentation.json`'s `weapons_sha256` pin, so a regenerated pack matches
the flattened tree.

Also (2026-12-15): the weapon-debris pack merged into the weapons pack, and
the dead `vehicles` step left. The debris folder's contents moved flat into
`content/base/weapons/` (user decision: the `.glb` under `models/`, with
their `.source.json` provenance sidecars beside them after a follow-up move
to keep the pack root clean, the `.png` under `textures/`, the debris
manifest `pack.json` at the pack root), `content/base/debris/` was
removed, and the `v20-weapon-debris` entry left both package lists —
`base-packages.json` now has 16 packages. The client resolves the
`weapon_debris` role with a fallback to the weapons directory (the pattern
`item_presentation` already used), and the test-side debris fixtures follow
the same fallback. Regeneration folds `bri-weapon-debris-import` into the
`weapons` step, run last so its `pack.json` pins the final `weapons.json`
hash; the weapons recipe is now 5. The `vehicles` step went with the
hollowed base stub (committed earlier the same day): no package fills that
role, the runtime merges the Add-Ons' `assets/vehicles.json`, and the
`worlds`/`tutorial` steps no longer list it upstream. Nothing reads the two
debris `.source.json` sidecars (the loader reads `pack.json` and the files
it lists).

Also (2026-12-15): the tutorial pack sorts its assets into subfolders — the
four target `.glb` under `models/`, the eight target textures under
`textures/` (user decision, mirroring the weapons pack). The pack index
(`tutorial.json`, schema 3) records the new pack-relative paths, and the
index validation accepts either form: a shape or texture value is a bare
name (what regeneration writes) or the same name under `models/` or
`textures/`, with `..`, separators and dotfiles still rejected. The import
report (`report.json`) keeps its flat import-time record — nothing reads it
at runtime — so a regenerated tutorial stays flat and valid beside the
sorted one.
