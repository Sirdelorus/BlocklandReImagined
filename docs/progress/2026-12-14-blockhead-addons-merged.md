# 2026-12-14 The two Blockhead Add-Ons became one: `bot_blockhead`

The game listed two Blockhead Add-Ons side by side: the first-party
`blockhead_bot` (`packages/blockhead_bot`, the full-featured `bot.blockhead`
with its tuning dials, jets and vehicle crews) and the imported
`bot_blockhead` (Rotondo's *Bot_Blockhead*, titled "Hole Mod" — a
Blockhead-coloured variant of his Hole Bots plus its own 4x4 spawn brick).
Both were on in the same registry, which read as the same bot listed twice.
They were combined into one Add-On that keeps the id `bot_blockhead`;
`blockhead_bot` is retired.

The merged source lives at `packages/bot_blockhead/`. The first-party
`bots.json` keeps its name and its id `bot.blockhead` (engine-driven
appearance, tuning dials intact — every test fixture and code reference
reads that file), and the imported variant keeps its own assets and its
`bot_blockhead:*` ids: the archetype, the bricks and brick catalog, the
textures and `content.json` (its bot entry re-pointed at the renamed bot
file). The variant's `bots.json` became `assets/bots-blockheadhole.json`;
the package now carries two `bots` provides entries, which `Info::kinds()`
already counts multiplicities for. Its `dependencies` on `bot_hole` were
dropped: that was an import-time artifact of the original TorqueScript
inheritance — every asset is self-contained (the archetype's base is
`v20.player.playerstandardarmor`, and every `bot_hole` match in the assets
is a `bot_blockhead:`-namespaced id string) — and keeping it would have
gated the full Blockhead Bot on `bot_hole` being on. The `companions` entry
`bot_hole-rules` stays: it is what covers the variant's one unported piece.

The old import's `IMPORT-REPORT.md` does not survive the merge (the
installed tree is now a byte copy of the package); its record lives here.
Verdict: "converted with gaps", one item — `BrickBlockheadBot_HoleSpawnData`
flagged unsupported, because `BlockheadHoleBot::onAdd` (appearance setup)
needs native behaviour the importer did not port; the report notes it is
covered by the `bot_hole-rules` companion and gamemode appearance events.
The original zip's sha256 (`c5949968…948f581`, from the manifest entry
removed with the `original` block) is kept in the package's provenance
notes; no local copy of the zip exists, so that note is the record. The
licence field says `CC0-1.0 + proprietary (imported parts, see provenance)`
— the core is CC0, the imported parts' rights are unknown, and the merge
puts them in one tracked package deliberately.

The manifest entry became the single-line path form
(`{ "id": "bot_blockhead", "path": "bot_blockhead", "enabled": false }`)
and keeps its place after `bot_shark`; `blockhead_bot`'s line is gone, so
the list is 86. The runtime registry lost its
`blockhead_bot` line and keeps `bot_blockhead` byte-identical (same
dir, side `shared`, version), so `follow()` leaves the player's on-state
alone. The installed `content/addons/blockhead_bot` was deleted after it
was verified byte-identical to the moved source, and
`content/addons/bot_blockhead` was replaced with a copy of the package.
`playground-mode` — which depends on the Blockhead addon in both its
`add_ons` list and its `package.json` — was re-pointed in the repository
source (`packages/playground/`) and in the installed extra-pack copy.

The rename touched every consumer of the old id and path: 110 occurrences
across 55 crate files (fixture paths, registry expectations, the chaos
tuning note in `bot_tuning.json`), plus `docs/modding/README.md`,
`docs/modding/content-kinds.md` and `tools/npc_reactions/README.md` (its
`BRI_DRIVE_ADDONS` example). Dated records — `docs/history/`, `docs/plans/`,
`docs/audits/` — were left as they are.

Two tests failed on the way and both failures were real:

- `bri-net --test playground` panicked in `Catalog::load`: the repository's
  `packages/playground/playground-mode` still declared `blockhead_bot` as a
  dependency. The first rename pass had only covered the installed
  `content/` copy; the repo source needed the same edit.
- `bot_kinds_come_from_the_bot_blockhead_add_on_the_host_runs`
  (`bri-client --test add_on_join`) asserted the one-kind world
  (`["bot.blockhead"]`); the merged Add-On gives two kinds, the assertion
  and its doc comment now say both.

Validation: `cargo check --all-targets` over bri-chaos, bri-client, bri-sim,
bri-net, bri-addon-import and bri-package-runtime finished clean;
`cargo test -p bri-package` (72 + 6, the manifest compiles through
`include_str!`), `--lib -- lifecycle` in bri-sim (4), the bri-sim
`playground` integration tests (19, including `a_bot_blockhead_fights_the_runners`),
bri-chaos `bot_extras` (8), bri-addon-import `slayer` (51), bri-net
`playground` (2, after the fix) and `loopback` (35, 2 ignored), and
bri-client `add_on_join` (9 passed, 7 release-gate ignored, after the fix)
with `large_build_perf`'s bot-overlay staging test (1) all pass;
`cargo fmt --check` is clean; the Python tools suite passes
(176). `bri-client --check content` exits 0, and with
`BRI_INSTALL_DEFAULT_ADD_ONS=1` — the launch-time install path — it still
exits 0 with the installed tree identical to the package, the registry
unchanged at 55 entries with `bot_blockhead` on, and no new Add-On health
problems (the "Hole Mod" warnings are `bot_hole`'s own, pre-existing).

Nothing is committed: this rides the still-open `content-restructure`
branch. Next: the speedkart import remains deferred to `.research/`, and
further individual Add-On clean-ups can follow the same pattern.
