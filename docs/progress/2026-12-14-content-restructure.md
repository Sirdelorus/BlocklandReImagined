# 2026-12-14 The content tree follows v20/v21: base, addons and extra-pack

The content tree was flat: every generated pack sat directly under `content/`,
and every imported addon sat under `content/addons` whether it was a default
or personal. It now mirrors the v20/v21 layout: generated packs under
`content/base/`, default Add-Ons under `content/addons/`, and personal or
non-default Add-Ons under `content/extra-pack/`. The move happened on disk
only — nothing was re-imported — and every registry and path consumer was
re-pointed to match.

`crates/package/base-packages.json` prefixes the 19 generated pack dirs with
`base/`. `content/packages.json` and `content/packages-disabled.json` keep
content-root-relative dirs (`base/<pack>`, `addons/<id>`, `extra-pack/<id>`),
because the loader resolves `root.join(&package.dir)` — no loader change.
Stamp files keep their flat basenames: `regenerate_content.py` derives a
stamp path from `PurePosixPath(dir).name`. The four stale speedkart entries
left `packages.json`; the pack lives in `.research/speedkart-pack` (git
ignored) until its V21 import is finished.

`packages/default-addons.json` is the default list, and `defaults::install`
re-copies anything it names that is missing at launch, so moving a folder is
not enough to take an Add-On out of the defaults: the split had to drop the
manifest entries too, or the next launch would recreate them. The list went
from 132 entries to 87. Out: the weapon and gamemode imports (they stay in
`extra-pack/`, discovered but off), the playground and workshop set (14
folders moved into `extra-pack/playground-pack/`), `tool_duplicator` (the old
version; `tool_newduplicator` supersedes it and stays), `sample-trooper` and
`rule-workshop-toys`. The `-rules` siblings stay with their manifest parents.
`extra-pack` remains discoverable — `discover()` walks the whole content
root — so the player can still turn those Add-Ons on from the Add-Ons screen;
they are just no longer defaults.

Every path consumer followed: the audio, fx, events, foliage, weather and
vehicles crates and their READMEs, the probe binaries and the UI defaults in
`bri-ui`, the wrench's default pack, `sound_carry.rs`, the map tooling,
`publish_release.py` (its base-pack file matching now takes whole `base/`
prefixes, with a test that `base/map-bundle-017` must not sweep in
`base/map-bundle-017-extra`), the docs, and the tests. The speedkart-dependent
tests were re-pointed to `.research/speedkart-pack`, and the ones that need
the speedkart mode carry `#[ignore]` with that reason.

Failures found along the way:

- `bundled_in_game` broke: `event_addammott` (a default, off) depends on
  `weapon_package_tier1`, which left the manifest for `extra-pack/`, so the
  synthetic bundle no longer installed the dependency and turning AddAmmo on
  was refused. The test now bundles Tier1 explicitly, the way it already kept
  the Hookshot.
- The defaults tests leaned on `tool_duplicator` as their example original;
  they now use `vehicle_stunt_plane`.
- The first manifest pass left `playground-fizzer-rules` and
  `playground-stomper-rules` behind — orphaned companions of dropped parents
  — and briefly re-added `playground-stomper-look`; all three are gone, and
  the final list was verified: 87 entries, no duplicates, no orphaned
  `-rules`.
- `tools/check.py quick` ran `--lib` for every changed crate and failed on
  the bin-only `*-import` crates: any change to one of them would fail the
  gate. `check.py` now derives the library-target set from `cargo metadata`
  and tests bin-only crates with `--bins`, with a test for it.

Validation: `cargo test -p bri-package` (78 tests), `cargo test -p bri-sim
--test bot_probe` (1 passed, 6 ignored until the speedkart import lands),
`cargo test -p bri-addon-import --test bundled_in_game` (2), the 12 speedkart
pack and traction tests, `cargo check --all-targets` over the touched crates,
the Python tools suite (176 tests), `python3 tools/check.py quick` (28 steps)
and `target/release/bri-client --check content` (exit 0) all pass.

Next: the speedkart V21 import is the reporter's to finish; its pack stays in
`.research/`. The branch is work in progress: nothing is committed or pushed
yet.