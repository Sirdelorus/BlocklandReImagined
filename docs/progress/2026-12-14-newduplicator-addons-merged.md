# 2026-12-14 Split rules became one folder: `tool_newduplicator`, and the six that followed

An Add-On must not have split rules. `tool_newduplicator` (Zeblote's New
Duplicator, imported) shipped as two folders side by side in
`content/addons`: the client package and `tool_newduplicator-rules`, its
host-rules companion, exactly the shape Import leaves and the shape
`docs/modding/porting.md` documents. They are now one Add-On in the
co-located layout the engine already sanctions (`docs/modding/
co-located-addons.md`, `packages/samples/sample-co-located`, and the
`bot_hole`/`bot_shark` trees): a single `content/addons/tool_newduplicator`
folder with an `addon.json` (`schema_version` 1, `content: "content"`,
`server: "server"`) beside the two component folders. `content/` holds the
package manifest, `binds.json` and `assets/`; `server/` holds the rules
manifest, `behaviour.json` and `newduplicator.rhai`. Every file was moved
byte-identical — spot-checked against the import receipt's sha256 pins —
and the old `tool_newduplicator-rules` folder was removed once empty.
Package ids, the `companions` declaration, the 13 binds' `"package"`
values and the weapons' `{rules}:` references are unchanged; co-location
never changes identity. The import's `import-generation.json`,
`IMPORT-REPORT.md` and `import-report.json` stay at the folder root: they
describe the whole Add-On, and the receipt tooling only ever excludes the
receipt at a folder's root.

The split was also the reproducible warning for this Add-On:
`bri-addon-check content/addons/tool_newduplicator` exited 1 with thirteen
`set.binds.package` errors — every bind "sends to
`tool_newduplicator-rules`, which is not enabled" — because the check
built its set from dependencies only, and a companion is not a dependency.
Co-location alone did not clear it (a co-located copy still failed the
same thirteen): the check's closure never followed companions. The fix is
in `crates/package-runtime/src/check.rs`: the closure now also queues a
manifest's `companions` when one is found beside it (or in its co-located
components), which is what the game itself does — the UI chains a
companion's problems into its Add-On's row, `declare_host_references`
treats companion commands as host-only targets of the binds, and the
Add-Ons list toggles a companion with its Add-On. A named companion
nothing carries is simply missing, and said so. The standalone check
passes on the sibling layout with the fix and on the co-located tree
without it; `tool_fill_can`, `bot_hole` and the rest are unaffected.

The registry follows the `bot_hole`/`bot_shark` convention — two entries
pointing at the component folders: `content/packages-disabled.json` now
lists `tool_newduplicator` at `addons/tool_newduplicator/content` and
`tool_newduplicator-rules` at `addons/tool_newduplicator/server`, ids,
sides and off-state unchanged. The ignored
`BRI_CONTENT=... downloaded_newduplicator_controls_resolve_the_actual_server_companion`
test (`crates/net/tests/package_sync.rs`) reads the repository tree and
was re-pointed at the `content/` component; with `BRI_CONTENT` set it
passes and validates all 13 companion bindings resolve to the host.

One test failed on the way that was not this merge's:
`bot_kinds_follow_the_manifest_file` (`crates/net/src/content_identity.rs`)
copies a fixed file list per package into a scratch tree, and the earlier
Blockhead merge gave `packages/bot_blockhead` a second `bots` provides
entry (`assets/bots-blockheadhole.json`) the list never copied, so
`bot_providers` refused the missing native resource. The copy list and
the expected provider labels now carry both Blockhead bots files. This
failure predates the New Duplicator merge and rode along on the branch.

The receipt story, honestly: the receipt is stale by design and stays
that way. Its recipe (`bce52ff5…`) already predates the current importer
recipe (`ab2f4fe5…`) before this merge — drift from earlier importer work
on this branch — and the compatibility lock
(`packages/imported-addon-compatibility.json`) reviewed an even older
recipe (`f41644dd…`) whose receipt bytes no longer match either. The
bundle tooling (`tools/imported_addons.py`, `tools/addon_bundle.py`)
assumes the sibling layout throughout (`inventory()` looks for each
companion beside the folder; `verify_defaults`/`companions()` resolve
`addons/<id>-rules`), so `verify-release` cannot read any co-located
original — it already could not read `bot_hole` or `bot_shark`, which the
v20/v21 mirror delivered co-located without receipts. Teaching the tools
the co-located layout would change `importer_hash()` (it hashes
`imported_addons.py` itself), which touches the receipt story of all 67
imported Add-Ons, and re-importing from the source is impossible: no
local copy of the original zip exists, only its sha256 pin in
`packages/default-addons.json`. That is a decision for the owner, not a
silent rewrite; nothing here changes the tools.

Validation: `bri-addon-check content/addons/tool_newduplicator` exits 0
(co-located, and on the pre-merge sibling layout with the check fix);
`bri-client --check content` exits 0, and with
`BRI_INSTALL_DEFAULT_ADD_ONS=1` it still exits 0 with the registry
untouched and no New Duplicator among the 43 pre-existing Add-On health
problems (the "Hole Mod"/"Shark" warnings are `bot_hole`/`bot_shark`'s
own). `cargo test -p bri-package-runtime` (all suites), `-p bri-package`
(72 + 6), `-p bri-net --test package_sync` (18 passed, 1 ignored) and the
fixed `content_identity` test all pass, with the ignored New Duplicator
test green under `BRI_CONTENT`; `cargo fmt --check` is clean;
`python3 tools/check.py quick` passes all 32 steps. The co-located
scratch copy used to isolate the bind behaviour (`/tmp/opencode/
nd-colocated-test`) is removed.

The owner's rule — an Add-On must not have split rules — reaches every
Add-On, not just this one, so the other six carrying a sibling `-rules`
folder followed the same pattern: `event_addammott`, `gamemode_slayer`,
`gamemode_slayer_ctf`, `script_playerthrowing`, `tool_fill_can` and
`tool_grapplerope`. Each is now a co-located folder (`addon.json`,
`content/`, `server/`), every file moved byte-identical — all 142 receipt
pins across the six were re-verified against their receipts after the
moves — and each old `-rules` folder removed once empty. The registry
follows the same convention: `gamemode_slayer` (4.1.5) and
`gamemode_slayer_ctf` (1.0.0) in `content/packages.json`, `tool_fill_can`
in `content/packages-disabled.json`, each pair pointing at the component
folders; `event_addammott`, `script_playerthrowing` and
`tool_grapplerope` are unlisted, so discovery finds both components and
their off-by-default state is unchanged. The importer tests that verify
the sibling output (`ports.rs`, `grapples.rs`, `slayer.rs`, `tier_port.rs`,
`bundle.rs`) build synthetic trees and are untouched; the chaos tests
name Add-On ids, not paths.

Five of the six pass their standalone check after the merge.
`event_addammott` does not, and did not before: its content manifest
hard-depends on `weapon_package_tier1`, which is installed nowhere in
`content/` (the extra-pack carries explosive1/2 and medic1, no tier1) —
a rebuild of the pre-merge sibling layout fails with the identical
`check.dependency.not_found`. It is unlisted, so the game never loads it;
the gap is the Add-On's port's, not the merge's. Post-sweep validation:
`bri-addon-check` is OK for all seven merged Add-Ons but for that
pre-existing dependency gap; `bri-client --check content` exits 0 with
and without `BRI_INSTALL_DEFAULT_ADD_ONS=1` and no merged Add-On appears
in any warning; `cargo test -p bri-package-runtime -p bri-package` and
`-p bri-net --test package_sync` (18 passed, plus the ignored New
Duplicator test green under `BRI_CONTENT`) all pass;
`python3 tools/check.py quick` passes all 32 steps; `cargo fmt --check`
is clean.

Nothing is committed: this rides the still-open `content-restructure`
branch. No Add-On in `content/addons` keeps split rules any more. The
bundle/receipt tooling stays as it is by the owner's decision: its
sibling assumption and the stale recipes already failed before this work
(`bot_hole`/`bot_shark` are co-located without receipts; the compatibility
lock reviews an older recipe than the receipts carry), teaching the tools
the co-located layout would move `importer_hash()` under all 67 receipts,
and no original zip exists to re-import from.
