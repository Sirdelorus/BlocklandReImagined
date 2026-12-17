# 2026-12-14 Reference Add-On family extraction: weapons, vehicles and presentation out of base

Phase B of the base/Add-On dedup, continuing
[2026-12-14-base-addon-dedup.md](2026-12-14-base-addon-dedup.md) (bricks).
This entry removes the content duplication between `content/base/` and the
27 reference Add-On families whose definitions had been absorbed into the
base weapons, vehicles and item-presentation packs. Same rule as the brick
split: no content lives in both places, no content loss. Branch
`content-restructure`, everything uncommitted; Maxwell syncs the fork
manually.

## Scope and decisions

- All 27 reference families extracted: 8 weapons, 8 vehicles, 3 items,
  4 projectiles, 4 emotes. "Horse Gun" is `Weapon_Horse_Ray`.
  `Vehicle_Flying_Wheeled_Jeep` merges into the `vehicle_jeep` folder
  (its 1 weapon def, 1 vehicle def and evidence join Vehicle_Jeep's
  slices; FWJ has no natives and no presentation slice), leaving **26
  folders**.
- Folder layout A (the `hegrenade`/`brick_arch` precedent):
  `content/addons/<folder>/package.json` plus `assets/` directly inside.
  New-folder JSON conventions follow `brick_arch`: sorted keys, indent 2,
  LF, no trailing newline.
- Every family ships `assets/weapons.json` and, beside it,
  `assets/presentation.json` + `assets/item-physics.json` (discovery is
  conventional, not `provides`-driven), including empty pairs for the four
  families with no presentation content (`vehicle_ball`, `vehicle_horse`,
  `vehicle_magic_carpet`, `vehicle_rowboat`). The 8 vehicle-bearing
  folders (`vehicle_ball`, `vehicle_jeep`, `vehicle_horse`,
  `vehicle_magic_carpet`, `vehicle_pirate_cannon`, `vehicle_rowboat`,
  `vehicle_tank`, `item_skis`) also ship `assets/vehicles.json`.
- `package.json`: provenance `source` = `Blockland Add-On <Family> (zip),
  sha256 <zip hash>` (ground-truthed against the zips in
  `.research/reference/source code/v20/Add-Ons/`), notes record the
  extraction date and that no licence file ships (redistribution rights
  unknown; `license: proprietary` flags it). Merged `vehicle_jeep` uses
  the namesake family as primary and notes the FWJ merge.
- `content/packages.json`: 26 compact rows appended after the last data
  row (`steel-ball-rules`), 58 → 84 rows, brick_arch row shape (no
  `role`, no `provides` — `kind_providers` autodiscovers). The folders
  are **not** added to `packages/default-addons.json`: pinning is a
  product decision, flagged and left open. Unpinned folders still load.
- Ids: base keeps its `v20.*` ids; each slice's `id` is the folder name
  (the merged jeep slice forces `vehicle_jeep`); def names stay bare;
  presentation id `<folder>:item-presentation/main`. `damage_types` and
  `explosions` need no `depends_on` — bare names survive the merged-map
  fallback.
- Attribution was data-driven (def `source.path` prefixes, resource/asset/
  evidence paths, presentation ids); cross-family virtual-path references
  stay faithful (akimbo → gun's `pistol.dts`, horseray → base
  `printGun.dts`, cannon → base `empty.dts`) through the merged resource
  map. Virtual refs never resolve to family-folder natives.
- Hex-named shared natives get per-folder byte copies: 13 multi-family
  weapon textures + 4 base-shared, 7 vehicle assets, 11 presentation
  textures + 9 base-shared. Base keeps the original whenever its shrunk
  JSON still references the file.
- Stays in base: the whole `sounds` section (10 `bri:*` foley sounds +
  their wavs), `bounds-evidence.json`, `jet-audio-attribution.txt`, and
  the 14 weapon natives the base's own 30 resources reference (26
  untouched weapons-pack files total).
- The base vehicles pack becomes an empty stub keeping its 3 `unresolved`
  prose strings; the base presentation pack shrinks to the 4 vanilla
  items (28 untouched vanilla model/texture files + the 9 shared ones);
  the debris pack stays with `weapons_sha256` refreshed
  (`3996fdb4b034…` → `66b148349a5c…`, the new base weapons.json hash).

## The surgery, in numbers

| | base before | base after | family folders |
|---|---|---|---|
| weapons defs | 474 | 218 | 256 |
| weapons resources | 164 | 30 | 134 |
| weapons sounds | 10 | 10 | — |
| vehicles defs | 11 | 0 (stub) | 11 |
| vehicles assets / evidence / aliases | 77 / 80 / 39 | 0 | all moved |
| presentation items | 21 | 4 | 17 |
| item-physics items | 21 | 4 | 17 |

Per folder (wdefs = weapon defs, vdefs = vehicle defs):

```text
weapon_bow 13            weapon_gun 15           weapon_guns_akimbo 4
weapon_horse_ray 12      weapon_push_broom 10    weapon_rocket_launcher 17
weapon_spear 12          weapon_sword 8          vehicle_ball 1 + 1v
vehicle_jeep 14 + 2v     vehicle_horse 4 + 1v    vehicle_magic_carpet 1 + 1v
vehicle_pirate_cannon 19 + 1v                    vehicle_rowboat 2 + 1v
vehicle_tank 20 + 2v     item_key 8              item_skis 19 + 2v
item_sports 31           projectile_gravity_rocket 12
projectile_pinball 3     projectile_pong 9       projectile_radio_wave 8
emote_alarm 5            emote_confusion 3       emote_hate 3
emote_love 3
```

## Preservation gates

The surgery script (dry-run default, tar backup before `--apply`) proved
no content loss before and after writing:

- dict-section union gates: base + all 27 slices reproduce every original
  section of weapons.json, presentation.json and item-physics.json
  exactly (canonical-JSON equality, no duplicate claims);
- list multiset gates: definitions, resources, vehicles
  defs/assets/evidence and diagnostics are Counter-equal to the
  originals; animation aliases union exactly;
- every slice's zip sha256 re-checked against the reference zip on disk;
- the vehicles float formatter round-trips the untouched vehicles.json
  byte-exactly (ryu-style exponents) before any write;
- post-apply: per-folder stamps (`weapons_sha256`, `item_physics_sha256`),
  ids, `provides` vs files, every native-looking reference resolving under
  the folder's `assets/`, alias clips present, exact base leftover file
  sets, 84 unique package rows, debris stamp fresh. Zero errors.

## Engine fix: horse rig loads from the merged pack

`Avatar::load_horse` read the base vehicles pack directory raw and
required `v20.vehicle.horsearmor` in it — which the stub no longer has
(`--check content` failed with "Vehicle pack has no HorseArmor"). It now
takes the merged pack (`ClientContent::vehicles`, built by
`merged_vehicles()`) plus the content root and base pack dir, and reads
each asset against the root of the package that declared it
(`bri_vehicles::asset_root`, the `Asset::package` stamp). Callers updated:
`app/load.rs`, `app/addons.rs`. `cargo check -p bri-client` clean.

## Gates

- `bri-addon-check` on all 26 new folders: every one "the game can load
  this Add-On."
- `BRI_CONTENT=<abs> bri-client --check content`: exit 0; the 115
  pre-existing map_creek fallbacks unchanged; no fallback touches a
  surgery pack. The `brick_demianscbfix` missing-folder and Fluidity
  rules-field warnings are pre-existing and tolerated (see
  [2026-12-14-roster-split-extra-pack.md](2026-12-14-roster-split-extra-pack.md)).
- `python3 -m unittest discover -s tools`: 176 tests, OK (skipped=1).
- `python3 tools/test_docs.py`: 11 tests, OK.
- `cargo test -p bri-client -p bri-weapons -p bri-vehicles -p bri-package-runtime
  --no-fail-fast`: bri-weapons, bri-vehicles and bri-package-runtime all
  green. The bri-client lib suite is fully green (849 passed, 0 failed)
  after the `motion.rs` `pack_for` fix below. The client integration
  targets carry the pre-existing failures listed next; none is
  content-dependent.
- `motion.rs`'s test helper `pack_for` had the same base-dir assumption
  the engine fix removed (`a_driven_vehicle_is_drawn_smoothly_through_corrections`
  failed with "unknown v20.vehicle.magiccarpetvehicle" once the base
  vehicles pack became a stub). It now merges the base pack with every
  `vehicles.json` provider, tolerating listed-but-missing folders (the
  `brick_demianscbfix` drift) as `load_leaving_out_broken` does.

## Pre-existing failures, not ours

- `avatar_animation_render::turning_footfalls_follow_the_gait_through_movement_states::synthetic`
  fails at clean HEAD.
- `brick_respawn`, `tool_kill_feel` and `transport` synthetic screens
  bail "no ready event": `Worker::start` emits `Event::StreamSource`
  before `Event::Ready` (commit `a52205392`, "Stream stream_only music
  from the host instead of at join") while these tests take one
  `events.recv()` expecting `Ready` first. All the involved files are
  untouched at HEAD, so this is a deterministic test-side bug from that
  commit, unrelated to content (the synthetic variants never read
  `content/`); it reproduces identically in an isolated run. Left as
  found for their owner.
- GPU contention under the parallel harness, not content:
  `vehicle_first_person`'s two wgpu "Out of Memory" failures and the
  `app_item_render` / `held_items_render` exit-time SIGSEGVs all
  disappear (or, for `app_item_render`, reduce to a teardown-only
  segfault after every test passes) when each target runs alone; all
  four targets' tests pass in isolation. `app_item_render` still
  SIGSEGVs at process exit in isolation — an exit-time driver/teardown
  crash outside anything this surgery touched; left as found.
- `first_person_view::ordinary_local_view_has_real_projection_pixels_effects_and_lifecycle`
  fails a visibility-comparison camera-matrix assertion (~7 cm in y)
  only under parallel load; it passes in isolation. Timing flake.
- `content_identity::tests::bot_kinds_follow_the_manifest_file` is broken
  by the parallel thread's in-flight `packages/` restructure (bot kinds
  rename). Left as found; documented, not fixed.

## Caveats

- `tools/audit_v20_poses.py` keeps its `base/...` default prefixes
  (left untouched by design). Auditing a family's poses needs
  `--weapons content/addons/<folder>/assets`.
- `#[ignore]`-gated native-content fixtures still read the base role
  dirs directly (`app/tests.rs`'s `content()`, `vehicle_camera.rs`,
  `vehicles.rs`, `items.rs`, `tests/v20_fidelity.rs`,
  `tests/support/vehicle_fixture.rs`, sim's `reach/handling.rs`,
  `events_native.rs` and `bot_probe.rs`). No gate runs them, but if they
  are ever re-enabled they need the merge-aware loading `motion.rs`'s
  `pack_for` now does: the base vehicles pack is a stub and the base
  weapons pack shrank to vanilla.
- Regeneration does not reproduce this split: the `weapons`, `vehicles`
  and `item_presentation` steps rebuild the pre-split full packs from the
  v20 originals. This checkout cannot run the weapons step at all (no
  `.research/v20-dso`, so no `allGameScripts-Vanilla.cs` CORE); the
  committed shrunk packs stand. Notes added to
  [docs/content-regeneration.md](../content-regeneration.md).

## Follow-up: base audit

Follow-up to the surgery: [docs/audits/content-base-inventory.md](../audits/content-base-inventory.md)
inventories all 2,903 files remaining in `content/base/` — real Blockland
name (translated from the pack manifests; the hashed filenames are sha256
content addresses, verified, and stay), referencing pack/file, attribution
category, and whether a byte-identical copy already ships in a
`content/addons/` folder. Zero unmapped files. It also lists what is left
that belongs to families without folders (maps, skies, grounds, faces,
decals, misc brick packs) as candidates for a future extraction pass.

## Untouched

Pinned tooling (`tools/imported_addons.py`, `tools/addon_bundle.py`,
`crates/addon-import`, `tools/map_ambience/original_policy.py`),
`tool_duplicator` (stays out), Speedkart (deferred,
`.research/speedkart-pack`), `packages/default-addons.json`, dated records
(`docs/history/`, `docs/audits/`, `docs/plans/`, other threads'
`docs/progress/`). Rollback material stays in `/tmp/opencode/`
(`pre-weapons/` per-file snapshots, `pre-surgery-backup.tar.gz`) until
Maxwell confirms.
