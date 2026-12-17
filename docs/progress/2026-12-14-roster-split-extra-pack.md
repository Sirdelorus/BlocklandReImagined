# 2026-12-14 The Add-On roster split: community imports moved to extra-pack

Maxwell's call, measured against the true reference — the `Add-Ons/` folders
shipped in the decompiled sources (`.research/reference/source code/v20`: 81,
`v21`: 120): `content/addons/` is the v20/v21 default roster plus a few keeps;
everything else moves to `content/extra-pack/` (discovered but off, per
`docs/progress/2026-12-14-content-restructure.md`).

**Moved (40 folders, 4345 files, byte-identical — hash multiset verified per
folder):** the 29 community brick packs that are not reference Add-Ons
(`brick_1randompack`, `brick_default_fence_extras`, `brick_domes`,
`brick_extraarches`, `brick_extraprints`, `brick_fence`, `brick_glasspanes`,
`brick_halfrounds`, `brick_horizpoles`, `brick_invertedcorners`,
`brick_modter_4xpackz`, `brick_modter_siba`, `brick_morerounds`, `brick_plant`,
`brick_platehighramps`, `brick_pole`, `brick_poleadapters`,
`brick_printplatesceiling`, `brick_round_corners`, `brick_slanted`,
`brick_smallocto`, `brick_smallrampspack`, `brick_tileplates`, `brick_tiles`,
`brick_toplessramps`, `brick_verticalplatepack`, `brick_wedge`,
`brick_wedgeplus`, `brick_window`), plus `colorset_trueno`, `emote_critical`,
`event_addammott` (co-located, rules inside), `map_arcticchallenge3`,
`map_creek` (co-located), `map_emeraldisles4`, `map_forest` (co-located),
`map_paradise`, `vehicle_stunt_plane`, `weapon_hegrenade`,
`weapon_sniper_rifle`. No extra-pack collisions; ids do not move.

**Kept in `addons/` (27):** the 11 folders that match a v20/v21 reference
original (`bot_hole`, `bot_shark`, `bot_zombie`, `brick_christmas_tree`,
`brick_doors`, `brick_halloween`, `brick_large_cubes`, `brick_modter_4xpack`,
`brick_modter_basicpack`, `brick_modter_invertedpack`, `print_modter_default`);
the 11 native/generated ones (`bot_blockhead`, `brick-destruction-audio`,
`brick_mirror`, `brick_portal`, `brick_treasure_chest`, `voice_chat` — repo
`packages/`; `gravity-gun`, `ragdoll`, `steel-ball` — `packages/showcase/`;
`map_ambience`, `npc_popculture` — generated outside Git); and the keeps
Maxwell named: `tool_fill_can`, `tool_grapplerope`, `tool_newduplicator`,
`gamemode_slayer`, `gamemode_slayer_ctf`.

Manifests followed the folders, states untouched: `packages-disabled.json` took
36 dir edits (34 flat + `map_forest`'s two component dirs) and
`packages.json` 2 (`map_creek`'s components — still on, like before). The four
unlisted movers (`colorset_trueno`, `event_addammott`, `weapon_hegrenade`,
`weapon_sniper_rifle`) need no rows: discovered-but-off is what extra-pack
means. Every `addons/`/`extra-pack/` entry in both manifests resolves now
except the pre-existing `brick_demianscbfix` drift (registry says
`addons/brick_demianscbfix`, folder lives in extra-pack; reported in the
roster audit, left unfixed as out of scope — `bri-client` prints its "left
out" warning, exit still 0).

No code changed, and that is the finding, not an omission: every live-path
reference to a mover is a scratch world or provenance. The pinned
`crates/addon-import` tests read the importer's own flat scratch outputs
(`addons/emote_critical`, `addons/event_addammott-rules` beside imports it
writes) — pinned bytes, untouched. `tools/map_ambience/maps.json` and
`palette.json` `reference` strings still describe the pre-merge flat world
(they were already stale after the map merge) and nothing resolves them; the
recipe digest does not read them, so the `map_ambience` receipt stays valid
(`problems()` and the dispatch both `[]`). `prepare_map_ambience_playtest.py`
builds its own preview tree and re-imports creek/forest from the original
zips. `defaults.rs` and `night_qa.rs` assert on synthetic roots.

Consequence, stated plainly: `packages/default-addons.json` (git-tracked,
untouched) still lists the 40, but `installed_folder` resolves only
`addons/<id>`, so default installs from this checkout now silently skip them —
the same fate the 13 brick packs already had from extra-pack, and exactly the
"off, not shipped-on" semantics the move asks for. Release bundling is
unaffected: `tools/addon_bundle.py` carries the `original` classics from their
pinned copies and the release's own import lays them out at `addons/<id>` +
`addons/<id>-rules` (its deferred flat shape), regardless of where this
checkout keeps its copies.

Evidence: `bri-addon-check` OK on 39 of the 40 moved roots;
`brick_1randompack` fails `check.bricks.incomplete` (4 of 123 declared bricks
have no catalog binding) — pre-existing, recorded in the folder's own
`import-report.json`, and location cannot affect it (bytes identical).
`bri-client --check content` exit 0 plain and with
`BRI_INSTALL_DEFAULT_ADD_ONS=1`; the only "left out" is `brick_demianscbfix`
(pre-existing), fallbacks stay 120. `python3 -m unittest discover -s tools`
OK; `python3 tools/test_docs.py` OK. No Rust was touched, so no cargo gates
beyond the checks above.

Left as before: pinned tooling and `crates/addon-import` untouched, Speedkart
deferred in `.research/speedkart-pack`, `tool_duplicator` not re-added, dated
records untouched. Everything is uncommitted on `content-restructure`; the
fork syncs by hand.