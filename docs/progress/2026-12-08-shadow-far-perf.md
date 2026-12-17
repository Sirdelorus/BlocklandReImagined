# 2026-12-08 Far-page perf round: self-cell invalidation, the sun latch, ground identity, the lookup index

Four changes to the paged far layer, made after `upstream/main` was merged
into the branch (the sync gives CI a meaningful head and a proper
"main + shadow work" baseline for the perf review), from review and the
research behind `2026-12-06-shadow-virtual-far.md` (UE5 VSM; Sakmary et al.,
*Virtual Shadow Maps*). One is a correctness fix the review surfaced,
demonstrated by a pre-existing test that had never actually run against the
paged code; the last is the receiver-side lookup the comparison against
`v0.4.7` surfaced (the branch's play-test report: slower than the tag).

## A changed caster's own pages stayed stale (correctness)

The per-cell content version is the XOR-fold of contributor identities -
"folded into every cell it stands over and every cell its shadow reaches
downwind". The implementation folded each identity into the footprint pass's
cells *and* the swept pass's cells, and the swept box (the footprint
extended downwind by the shadow reach, capped) always contains the
footprint. Every contributor therefore XOR-ed its own identity twice into
every cell it covered and cancelled itself out: a changed caster dirtied
only the downwind-only cells, never the pages under itself - and under a
noon sun (zero reach) nothing dirtied at all.

The pre-existing `distant_shadow_reach.rs` test demonstrates it: its wall
and its distant receiver share one 512-unit coarse cell, so adding the wall
left that cell's version unchanged, the page kept its pre-wall depth, and
the receiver read fully lit - `[255, 255, 255]` at the test's first shadow
assertion. The test was written 2026-11-23, two weeks before the 2026-12-07
paging rewrite, and its comments still describe the old whole-map far layer;
the branch's two most recent CI runs were both cancelled, so it never ran
against the paged code. Downwind-only invalidation - the case the removal
assertions exercise - does work, which is why nothing else caught this.

The fix folds the version over the swept pass's cells only; the footprint
passes keep owning wants and Y ranges. The sweep covers the footprint
exactly once, so every cell a caster's shadow lands on - itself included -
dirties when the caster changes, and the comments now describe what the code
does.

## The day cycle emptied the far cache every frame (perf)

`atmosphere.rs` resolves the sun every frame on a cycle map (the default day
is 300 s, so the sun turns ~1.2°/s), and `ShadowMaps::update` bumped
`sun_version` on any bit-exact change. `FarTiles::due` treats a version
change as redraw-everything (pages drawn under different suns would seam
where they meet) and bypasses the 8-per-frame budget - so on a cycle map
*every resident page redrawn every frame*, exactly when the cache should pay
off. Sakmary et al. measure cached pages at 320-459 us against 948-2373 us
uncached (3-6x); `kept_shadows.rs` already acknowledged the same problem for
the brick layers by degrading to direct drawing while the sun turns.

The far grid now latches instead of tracking: `far_tiles::latch_far_sun`
holds the fitted sun and steps to the live one only once it has moved a
whole `FAR_SUN_LATCH_DEGREES` (2°) away, and `sun_version` bumps only on a
step. On the default day that lands a redraw-all burst every ~1.7 s instead
of every frame - at 16 resident pages (LOW), ~10 page rasterizations per
second against ~960, while content-driven redraws keep their budget. The
cascades and the kept brick layers keep the live sun (they refit per frame
and degrade on their own terms); `far_sun` feeds everything the pages
themselves use - `far_page_fit`, the want-collection sweep's slant and
downwind, and `shadow_reach`'s far box - so the version folds always mark
the cells the fitted sun actually reaches.

The trade, honestly: the far shadows' direction lags the live sun by up to
the step. At the coarse tier's ~2.9 world units per texel a 2° step moves a
shadow edge under one texel for casters up to ~80 units tall; the fine tier
(~0.7 units per texel) can show a tall caster's edge stepping a few texels
at each burst. `FAR_SUN_LATCH_DEGREES` is the knob - the burst rate scales
with it - if playtesting shows the stepping. A paused or static time of day
never steps at all.

## Ground identity no longer follows the selection (perf)

The ground contributor's identity folded `instances.revision`, which bumps
whenever the eye moves the terrain selection - so every selection change
dirtied every ground cell and redrew identical pages under the budget, for
as long as the player walks. The selection only translates the field's own
mesh (the periodic copies are identical), so a cell's ground content is that
same mesh wherever the copies stand: the identity is now the scene's alone
(unique id, sky revision, geometry shape), which still distinguishes scenes
and would catch a geometry change. This is the phase-B cleanup the
virtual-far doc's "Known follow-up" named. It stays safe across maps because
`ShadowMaps` is per-renderer and `forget_map_faces()` resets the tiles on a
new map; within one, terrain geometry never changes.

## The receiver's far lookup: an index instead of a scan (perf)

The comparison against `v0.4.7` put the far layer's receiver side under the
microscope. v0.4.7 fitted the whole map once and answered every distant
fragment with one uniform matrix read - O(1). The paged layer answers each
fragment by scanning the page table: up to 64 entries of 96 bytes of
storage reads per distant fragment, worst case on a full 2048^2 tier
(BEST/HIGH), and the not-found case - a position no resident page covers -
always pays the whole scan. Paging bought cache hits on the CPU side and
paid for them per fragment on the GPU side.

The receiver now probes a lookup index instead: 128 slots of 16-byte
entries (cell, level, table slot), an open-addressing hash built beside
the page table every planning frame (`far_tiles::far_index_build`; 64 keys
at most - half the table, so short probes). A fragment probes its fine
cell, then its coarse one - the same fine-before-coarse preference the
scan's fine-first table order gave - and reads the 96-byte page record only
on a match: at most two probes of at most eight 16-byte entries instead of
a scan of up to 64 x 96 bytes. The WGSL probe mirrors `far_index_slot` /
`far_index_lookup` in `far_tiles.rs` exactly; both sides are pinned by
`the_index_slot_is_pinned_against_the_shader_mirror` (fixed outputs) and
`the_shader_mirror_keeps_the_index_constants` (the WGSL literals), and
`the_scene_shaders_validate` naga-validates both assembled variants.

The answers are identical to the scan's: the index keys carry the grid
level, so a fine and a coarse cell with the same `(x, z)` answer
independently, and the fallback stands in exactly where the scan found
nothing. CPU cost per planning frame: one 2 KB index upload beside the
table it mirrors.

## Five red test binaries on the branch - inventory and attribution

The full `cargo test -p bri-render --no-fail-fast` suite (Intel iGPU, this
machine) was run on the branch **before and after** this round's edits. It
fails five binaries in both runs, and all five were checked against
`upstream/main` in a separate worktree on the same GPU: **main passes every
comparable one**, so these are branch-side breaks, not stale tests - except
the last row's file, which main does not have.

| Test | main | branch, before this round | branch, after this round |
|---|---|---|---|
| `distant_shadow_reach` | pass | fail line 103: no wall shadow at all (the parity bug; both PCSS modes) | pcss=false passes the whole test incl. the removal assertions; pcss=true reaches line 108 and the wall's penumbra spreads 12 past the <=8 tolerance on the slab band |
| `pcss_sun_shadows` (3 tests) | pass | fail | fail, identical numbers |
| `unified_lighting::map_walls_shade_objects_from_the_sun_with_a_filtered_edge` | pass | fail (51 250) - the same parity bug: the wall never dirtied the cells under itself | **passes** - the parity fix's second witness |
| `unified_lighting::dynamic_window_shadow_softens_when_pcss_is_enabled` | pass | fail | fail, identical numbers |
| `lighting_environment::a_changed_environment_relights_the_maps_lightmaps` | pass (9/9) | fail (230 77) | fail, identical numbers |
| `night_far_map_edge::night_far_map_fallback_unified` | n/a - the file is born in `9ab867a85` (the paging commit) | fail (got 51) | fail, identical numbers |

Why CI never caught any of them: the test gate skips the ones that need
generated content on CI (`[gate] skipping bri-render/distant_shadow_reach
(needs generated content)` - same for `pcss_sun_shadows` and
`unified_lighting` in the run logs), and the branch's last two CI runs were
both cancelled. These tests only run where content exists - a local machine.

What the numbers say about the causes (all branch-side; the before/after
runs prove this round's edits are not involved - the four unchanged
failures report bit-identical numbers, and the two that changed changed
because of the parity fix, not despite it):

- `pcss_sun_shadows` / `unified_lighting`: the branch's sun-filtering rework
  (branch-only commits `861f37544`, `8cae8af3c`, `4b86e4106`, `fe87db2fe`,
  `8fd8be960`, ~292 changed lines in `sun_shadows.wgsl`) changed unified
  (mode 2) filtering: the ordinary 3x3 filter's world width now grows with
  occluder height (0.05 at 0.3u, 0.42 at 4u+ - it should be one width),
  tilted-receiver edges went 8px -> 114px and darker (lit 142 -> 104), and
  PCSS widths roughly doubled (0.16/0.35 -> 0.61/0.71). The far-map PCSS
  tap cut (`PCSS_FAR_FILTER_TAPS` 32 -> 16, whose comment claims "16 taps
  cover it as well as 32 did") measures as *more* grain in
  `unified_lighting` (soft step 19 vs hard 8; main passes). Note the
  parallel history: the branch's "Keep distant shadows dark through the
  hand off" (Nov 23) and main's "Share sun filtering and preserve distant
  caster shadows" (Nov 23, `2036130f3`) attacked the same area the same
  day; the Dec 8 merge combined them with zero textual conflicts, which is
  exactly how semantic overlap survives a clean merge.
- `lighting_environment`: main relights correctly (the baked-shaded half
  stays shaded under a moved sun); on the branch it relights fully (230).
  The branch already needed a one-line adaptation here (`night: false` in
  the test's authored `Live`), so its relight/night semantics were being
  reworked; the failure says the rework (or its merge with main's version)
  let live sun reach texels the bake left closed. The far layer is idle in
  this test (no map scenes, all points ~22u out - cascades only).
- `night_far_map_edge` (unified): born in the paging commit, so it has only
  ever existed on the branch; the classic variant passes and the unified
  one leaks baked daytime shadow at a far point. Whether it ever passed for
  its author is unknown - CI skips nothing here that would prove it, and
  the branch's runs were cancelled.

The parity fix's remaining gap is the honest summary of this round's scope:
`distant_shadow_reach` pcss=true now gets the wall shadow (line 103 passes -
it could not before) but the per-cell page fit under paging spreads the
penumbra ~12 at the slab band where the test's <=8 tolerance was tuned
against main's single whole-map fit. Whether to retune the tolerance to the
paged design or chase the spread is the PR author's call, with the playtest
as the referee.

## Verification

- Full `cargo test -p bri-render --no-fail-fast` on this machine's Intel
  iGPU (the NVIDIA GPU serves Basalt; `VK_ICD_FILENAMES` pins the tests to
  Intel - no lavapipe here, CI's software-Vulkan shards cover that ground),
  run once on the merge-only branch and once with this round's edits:
  - Merge-only (baseline): 5 binaries fail - `distant_shadow_reach` (line
    103, wall shadow missing in both PCSS modes), `lighting_environment`
    (230 77), `night_far_map_edge` (got 51), `pcss_sun_shadows` (3 tests),
    `unified_lighting` (2 tests: `map_walls...` 51 250 and `dynamic_window...`
    19 vs 8). Every other binary passes.
  - With this round's edits: the same 5 binaries, but `distant_shadow_reach`
    advances past the wall-shadow assertion (pcss=false fully green),
    `unified_lighting::map_walls...` passes, and the remaining failures
    report bit-identical numbers to the baseline. No previously-passing test
    regressed.
  - `far_tiles` unit tests pass, including the new
    `the_far_sun_latches_within_its_step_and_follows_beyond_it`.
- The lookup index (same machine): the full `bri-render` lib suite
  112/112, including the five index tests -
  `the_index_slot_is_pinned_against_the_shader_mirror`,
  `the_shader_mirror_keeps_the_index_constants`,
  `the_index_answers_every_page_it_is_built_from`,
  `the_index_probes_past_a_shared_start_slot`,
  `the_index_lookup_ends_at_an_empty_slot_and_at_its_cap` - and
  `the_scene_shaders_validate` naga-validates both assembled variants
  with the index probe in them. The index tests earned their keep
  immediately: the first build of them hung in `far_index_build`'s
  probe loop, because the entry's derived `Default` zeroed `slot` while
  the empty marker is `u32::MAX` - every unused slot read as an
  occupant. The hand-written `Default` is the fix, and it never left
  the machine.
- `upstream/main` comparison worktree, same GPU: `pcss_sun_shadows`,
  `unified_lighting`, `lighting_environment`, `distant_shadow_reach` all
  pass on main (the table above).
- `cargo clippy -p bri-render --all-targets` and `cargo fmt --check`: clean.
- CI on the pushed head: green. Full run `48046278213` on code head
  `3da032d31` finished with all seven jobs successful — `check`,
  `binaries`, `linux-wheel`, and all four `test-linux` shards. Shard 0
  completed cleanly here; the same job on the merge-only baseline tree
  took an external runner kill (exit 143) mid-`bri-client/lib` after every
  test it logged had passed, which this run confirms was infrastructure,
  not code. This record commit changes no code.
- In-game: the perf review and the latch's visual trade are the playtester's
  on the second machine; the debug beat (`BRI_SHADOW_DEBUG=1`) still reports
  wanted/resident/redrawing counts for comparison.

## Phase B: the frontier still waits

The hashed page table arrived with the receiver-side index above - the
comparison against v0.4.7 made it necessary, not optional. The
importance-ordered frontier stays deferred until the second machine's
profile: this round's want-collection still folds versions into every
swept cell (~1.5k HashMap entries in the 16-page test scene, per the debug
beat) - cheap against rasterization, but the first place to look if the
profile says otherwise.