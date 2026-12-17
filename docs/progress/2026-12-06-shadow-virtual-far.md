# 2026-12-06 Virtualized far shadows (VSM-style rewrite, two tiers)

The far map stops being one fitted box and becomes a **world-anchored grid of
cells**, each resident cell holding one page - a 256^2 tile packed inside the
existing single far layer. Rounds one-to-four (`2026-12-06-shadow-far-bounds.md`)
proved the box cannot be fixed per-map: the Bedroom log showed the fitted box
riding the eye on 1024-unit steps at ~2.5 world units per texel - coarse
enough that brick-sized casters fall below one texel and PCSS dilutes them to
lit. Two faults, one structure: an eye-influenced fit that is both *moving*
(the square) and *stretched* (the vanishing).

The first paged grid (one 128-unit grid for everything) then met the Bedroom
debug log (`shadow_debug.log`, 2026-12-07): the terrain selection runs to the
fog's end and wanted **436-836 fine cells** against a 64-page pool, so the
coverage frontier landed ~34 cells (~700 units) out and - being a pure
function of the eye's position - **the square boundary rode the eye inside
the view**. A budget cannot page an infinite selection at fine density, so
the grid became two tiers: static content stays fine, the ground - the one
contributor whose wanted set scales with view distance - pages coarse.

## Research basis

- UE5 Virtual Shadow Maps (dev.epicgames.com VSM docs; strayspark.studio UE5.7
  VSM tuning, 2026): the industry form of exactly this structure, and it
  validates every pinned decision - a pool of small pages (theirs 128^2) whose
  count scales with the quality tier; all pages invalidated when the light
  moves (theirs per-frame re-projection, ours one synchronous redraw burst);
  moving casters never enter the paged layers (theirs dynamic shadows come
  from separate mesh decals/clipmaps); unallocated distant detail degrading
  rather than ending coverage abruptly. UE splits its page hierarchy by
  content distance the same way: the coarse coverage exists so distant ground
  keeps receiving, while near-field fidelity is spent on what the eye is
  looking at. One deliberate difference: UE anchors its page pool to the
  camera's clipmap, ours is world-static - the eye then cannot move a page
  boundary even by a texel.
- Sakmary et al., *Virtual Shadow Maps* (graphics-programming.org, Oct 2026):
  page caching with dirty flags; **cached frames cost 320-459 us vs
  948-2373 us uncached (3-6x)** - the measured case for budgeted per-page
  redraws over monolithic ones. PCSS composes with VSM sampling (their
  section 2.3): the same blocker/ring/filter steps over a region of samples.
  Filtering near a page edge needs its sample region backed - solved here by
  exact light-space scene culling per page plus taps clamped inside the page's
  tile. Their sliding-window wraparound exists only because their virtual
  space moves with cascades - ours is world-static, so no wraparound. Sun
  quantization for dynamic time-of-day is a phase-B knob.
- Olsson et al., *More Efficient Virtual Shadow Maps for Many Lights* (TVCG):
  per-object/per-projection frustum fitting "reduces scalability and produces
  seams between shadow maps" - a world grid with uniform cells avoids
  per-content fitting entirely.
- FFXVI tiled deferred shadows: the other shipped precedent for coverage
  virtualization degrading in quality with distance rather than ending.

## Structure

- **Two grids, one pool**: cells of `FAR_CELL` (128) world units - the fine
  tier, static content - and `FAR_CELL_COARSE` (1024) - the coarse tier, the
  ground. Both are anchored at the world origin on XZ; a cell's level is part
  of its identity (`FarCell { x, z, level }`: the same `(x, z)` on the two
  grids is a different place). A receiver's cell is `floor(position.xz /
  edge)` per level - a pure function of world position, so page identity can
  never move with the eye or the sun. The box-edge fade machinery
  (`FAR_BOX_SCALE`, `FAR_EDGE_UV`) and the eye-relative fit (`FAR_FIT_SNAP`,
  `far_fit_bounds`) are deleted.
- **Pages**: not texture-array slices - each page is a `FAR_PAGE_TEXELS` (256)
  square tile packed into the single existing far layer by the same `tile_in`
  machinery the lamp faces use. A 2048^2 far layer holds 64 pages, a 1024^2
  one 16, so the tier's page capacity (`FarTiles::set_capacity`) scales with
  ShadowQuality and VRAM is identical to today's single layer (16 MB at the
  top tier); no new texture binding, `far_layers()` stays 1. Each resident
  cell gets one page fitted to the cell itself: its XZ square extruded through
  the cell's own Y range (what stands over it, and what shadows sweep across
  it), squared so texels are equal on both light axes, a margin of
  `FAR_PAGE_MARGIN_TEXELS` (4) page texels off every edge, and the depth
  range extended `CASTER_REACH` (400) toward the sun so casters standing
  beyond the cell's surfaces stay in range. A page's fit changes only with
  the sun and its neighbours' heights, never with what happens to stand on
  the cell.
- **Assignment (CPU)**: wanted cells carry a priority - 0 for shadow-casting
  static content (the caster and map scenes with world bounds or a shadow
  extent; unbounded extent-less scenes cast nothing), 1 for the terrain
  ground (each terrain instance's transformed extent, plus the whole finite
  field) - but the tiers assign separately. The coarse tier takes its
  **reservation** first: a quarter of the pool (`capacity / 4`: 16 at 2048,
  4 at 1024), never more than the ground wants - a map without terrain leaves
  the fine tier the whole pool. While under its reservation with no free
  slots, the ground **borrows the fine tier's farthest residents**: distant
  ground outranks a distant build. Its budget is the reservation **plus every
  page the statics leave idle** - what the buildings do not ask for, the
  ground may take, and gives back when the statics ask for it (the 2026-12-07
  orbit log showed 12 pages idling while the ground wanted 56 more cells).
  The fine tier then fills what remains, ranked by distance-to-eye with a
  hysteresis factor so eviction needs a clearly better candidate - pages stay
  put while the eye wanders. A wanted-cell flood (an extent wider than
  `FAR_WANTED_CAP` cells) is dropped rather than flooding the grid. Bedroom
  at ground level: ~30-36 static fine cells plus the terrain selection's
  coarse cells - total coverage, no fallback anywhere at the top tier.
- **Redraw**: per-cell content version - the XOR-fold of every contributor's
  identity (scene geometry/images, plus instance revisions) over the cell's
  footprint and the cells its shadow reaches downwind (`hi.y * slant`,
  capped at 1024 units so a horizon sun cannot flood the grid), folded into
  **both** grids: a coarse ground page redraws when a build over or upwind of
  it changes, even though the build wanted only fine cells. A page is due
  when unassigned-to-cell, newly assigned, or its version lags. Content
  changes redraw at most `FAR_REDRAW_BUDGET` (8) pages per frame, nearest
  first. A sun change invalidates every page's matrix: mixing matrices across
  neighbours would seam, so sun changes redraw all resident pages in one
  frame - today's behavior, no regression. A page mid-queue keeps answering
  lookups under the matrix its depth was actually rendered with (`mark_drawn`
  state), never a newer matrix with stale depth.
- **Receiver lookup (GPU)**: the far path computes the receiver's cell on
  **both** grids and scans the page buffer once - the table holds every fine
  page before every coarse one, so the first match on either grid is the page
  that answers (a fine page where statics stand, else the coarse ground
  cell; entries' `level` field tells the grids apart, since the same `(x, z)`
  on two grids is a different place). The scan stops at `far_params.x` pages,
  so entries past the count are never read. The matched tile is sampled with
  the page's own matrix/texel through the unchanged PCSS and 4-tap paths. All
  taps and gathers clamp inside the page's own tile (half-texel inset on the
  linear comparison filter, integer clamp on the ring taps), so no page can
  bleed a neighbour's texels. No page -> the baked/zone-light fallback.
- **Per-page scene culling**: the pages rasterize the map's and the static
  casters' scenes (chunks, fade models) - moving casters stay out, as UE's
  virtual shadow maps keep them out. Each bounded scene is tested against the
  page's own light-space frustum (`frustum_planes` + `aabb_visible` against
  `bounds.or(shadow_extent)`), exact, so every blocker whose light column
  lands in a page is drawn into it (the article's backed-filter-region
  requirement) and Bedroom's boundless chunks cull per page instead of
  drawing whole-map per page. A coarse ground page therefore still carries
  every nearby building's shadow - the fit's Y range and `CASTER_REACH`
  decide what is in reach. Each redrawn page then draws in two passes into
  its tile: the static casters first (clearing just the tile), the whole map
  unfiltered on top, loaded over that depth.
- **Uniforms and page buffer**: `far_matrix` is gone from the receiver
  uniform; `far_params` = [pages this frame, far layer, one map texel in map
  coordinates, one page texel in page coordinates]. The page table is a
  group-0 storage buffer (binding 16) of `FAR_PAGE_STRIDE` (96 B) entries -
  cell, tile origin, the matrix, the texel's world size, the cell's grid
  `level`, two pads - rewritten wholesale every frame from every drawn page
  (`FarTiles::drawn()`), fine tier first then coarse, so a lookup always sees
  a consistent (cell, matrix) pair: the drawn state answers correctly until
  its redraw lands.
- **Per-page caster slots**: each redrawn page writes its matrix into a caster
  slot of its own (`far_offset(slot)`; the caster buffer extends past the
  lamps by `CASTER_STRIDE * MAX_FAR_PAGES`). Two pages sharing one slot would
  leave the last submission-order write standing for both.
- **shadow_reach**: its far-box entry becomes the square light-space fit of
  the paged content's union extent (`far_reach_fit` - the same square fit
  with a page's margins) instead of the eye-riding box. Moving casters are
  not drawn into pages, but the box keeps their meshes built across the far
  coverage's reach so bodies do not pop at its edge.

## Honest limits (documented, not hidden)

- **Texel density differs by tier, and the square fit inflates both.** A page
  turns its cell into one light-space square of side `cell * sqrt(2) * 256/248`
  (the diagonal square fit plus the 4-texel margin), so u/texel is roughly
  `cell * sqrt(2) / 248` at a 45-degree sun: the fine tier's 128-unit cell is
  **~0.73 u/texel**, the coarse tier's 1024-unit cell **~5.84 u/texel** (not
  4.0 - the diagonal costs the extra). Coarse ground shadows are soft,
  building-sized shapes; brick-sized casters on distant ground fall below one
  coarse texel and dilute out, exactly as UE's distant VSM pages do. The fine
  tier is still ~3.4x finer than the ~2.5 u/texel the eye-riding box measured
  at in Bedroom, and uniform everywhere the grid reaches.
- **The coverage frontier rides the fog - until the fog runs out.** The
  ground's coarse coverage pages the nearest coarse cells out from the eye,
  up to its budget (reservation + the statics' idle slack): at ground level
  on Bedroom that spans past the fog's end and the transition hides in it.
  In **orbit mode** the selection runs far beyond the fog Bedroom uses at
  ground level (the 2026-12-07 log: 72 coarse wants), so the frontier - the
  budget's worth of nearest coarse cells, ~2700-3000 units out - sits inside
  the visible ground, and receivers past it take the smooth baked fallback.
  A map whose *visible static* cells exceed the fine budget grows a frontier
  for those statics too (UE5 VSM has the same property); the reservation
  keeps the ground - the visible surface - covered regardless. Phase B:
  importance-ordered frontier, optional soft edge.
- The per-pixel page scan replaces one uniform lookup for far pixels; worst
  case it walks the table twice (fine miss, then coarse hit) - at most 128
  storage loads, and the article's shading table shows sample-count costs are
  modest. A sorted or hashed buffer is the phase-B fix if a weak GPU shows it.

## Creek and the square — fix implemented, Creek re-test pending (2026-12-07)

Root cause, from the Creek-night `BRI_SHADOW_DEBUG=1` capture:

```
far pages: 976 wanted (896 fine, 80 coarse), 64 resident (49 fine, 15 coarse)
```

Creek's 113 `static_model` nodes produce 896 fine-cell wants, saturating the
fine tier. The coarse tier is pinned at its 16-page reservation (15 resident),
so live ground coverage extends only ~1-2 coarse cells from the eye. Past
that, receivers take the `baked` fallback — at night that's the map's
*daytime* lightmap shadows under moonlight, a stark visible edge: the square.
It had nothing to do with fog or repeating fields per se; those were red
herrings. The real bug: **all static content goes to the fine tier regardless
of distance**, even though the sun cascades already cover the near range
(0-320 units). Distatic statics beyond cascade reach fight for fine pages
they can't get, and they never fall back to coarse — they just vanish,
dragging the coverage frontier inside the view.

Fix: **five changes** (`crates/render/src/far_tiles.rs`, `crates/render/src/scene.rs`,
`crates/render/src/sun_shadows.wgsl`, `crates/render/src/scene.wgsl`,
`crates/render/src/scene_original.wgsl`), all verified with 106/106 lib tests:

1. **Distance-based tier assignment** (`FAR_FINE_DISTANCE = 512.0`, threaded
   through `scene.rs`'s `contribute`): static cells within 512 units of the
   eye take fine pages (sharp); beyond that, statics join the coarse tier
   with the ground (lower quality, but present — "never vanish"). On Creek
   this drops fine wants from 896 to ~50 near cells.

2. **Fine tier capped at one quarter of the pool** (`FAR_FINE_CAP_SHARE = 4`):
   fine takes at most `capacity / 4` pages (16 at BEST) first from free
   slots; coarse takes every remaining free slot (up to 48 at BEST). When no
   ground wants pages, fine takes the whole pool (unchanged for statics-only
   maps like Bedroom).

3. **Repeating-field ground disk** (`FAR_GROUND_DISTANCE = 2048.0`): repeating
   fields have no finite extent, so the eye-following tile selection only
   covers ~16 coarse cells around the eye. Want coarse cells in a square
   around the eye out to `FAR_GROUND_DISTANCE` (4096-unit disk, ~16 coarse
   pages), pushing the coverage boundary past visible distance into fog.

4. **No far_map inside cascades** (`sun_shadows.wgsl` line 44): `far_blend`
   is now `0.0` instead of blending from `0.75*last` to `last`. Far_map
   shadows are only used outside the cascade range (where `c.near.cascade < 0`
   returns early). This eliminates the cascade-edge edge where far_map fell
   back to baked (daytime) shadows at night.

5. **Night fallback is fully lit, not baked shadows** (`scene.wgsl` and
   `scene_original.wgsl` `relit_sun`): when `baked_sun_direction_kept() ==
   false` (night/environment changed), `fallback = 1.0` instead of `baked`
   (daytime lightmap shadows). Previously, where no far_map page covered a
   receiver at night, it drew daytime shadows under moonlight — a stark
   visible edge. Now it's fully lit, which is less wrong.

Bedroom is unchanged: fine gets 16 (was 36 — cascades cover near statics
within 320 units anyway), coarse gets 48 (was 28).

The debug beat's `terrain sel` line is kept as a cross-check. On Creek, coarse
resident should now read ~48 (was 25) and `redrawing` should hit 0 quickly.

Known follow-up, not the square: the ground contributor's identity includes
`instances.revision`, which bumps whenever the selection changes, so every
selection change dirties the ground's cells and everything downwind of them
- identical content, redrawn under the 8-per-frame budget. Pure waste while
moving; excluding the revision (terrain tiles never change content; the
periodic copies are identical) is the phase-B cleanup.

## Verification

- `cargo test -p bri-render --lib` (106 tests, incl. the two-tier allocator:
  reservation survival under a city of statics, borrowing from the fine
  tier, coordinate non-collision, per-tier hysteresis) and naga validation
  of both scene variants.
- `BRI_SHADOW_DEBUG=1 ./target/release/bri-client 2> shadow_debug.log` - the
  beat reports wanted/resident split per tier:
  `far pages: N wanted (F fine, C coarse), N resident (F fine, C coarse),
  N redrawing, versions N, culled X/Y static scenes`. Bedroom at ground
  level should read ~46 wanted (~30-36 fine, ~16 coarse) with all of them
  resident; in orbit the coarse wants run past the budget, and resident
  should read the full pool (36 fine + 28 coarse = 64) with nothing idle.
- GPU integration: `crates/render/tests/distant_shadow_reach.rs` (static-only
  scene - no terrain, so the reservation is empty and the fine tier behaves
  exactly as it did before the ground tier existed).

## Distant-ground density — the coarse tier halved (2026-12-07)

User report after the Creek/Slate square fixes: distant shadows clip and
disappear on the tutorial map, and read weak everywhere else. Not the
sky-exposure box — that field is ambient-only, never shadow — but the
coarse tier's density and budget, read against what the pre-virtualization
box gave.

### Density was the culprit

The diagonal square fit inflates every page's light-space square: u/texel
is roughly `cell * sqrt(2) / 248` (the honest-limits math above). At
`FAR_CELL_COARSE = 1024` that is **~5.84 u/texel** — coarser than the
~2.5 u/texel whole-map box already failed at in the Bedroom log, where
brick-sized casters fell below one texel and PCSS diluted them to lit.
And the box this tier replaced was map-size-scaled: on small maps it
measured ~0.5-1 u/texel, so distant shadows read fine against it before
virtualization — the paged grid made density fixed-coarse on every map,
and they vanished against the old look.

Fix: `FAR_CELL_COARSE` 1024 → 512, mirrored in both WGSL variants (the
receiver computes its cell from the constant; `sun_shadows.wgsl` shares
it). **~2.9 u/texel**: building-sized casters stay above one texel and
read as soft, present shadows; brick-sized ones still dilute at range —
the documented coarse-tier limit, unchanged in kind — but at half the old
texel footprint.

### Budget: the want set grew as the cells shrank

At 512-unit cells the repeating field's eye square (±`FAR_GROUND_DISTANCE`
2048, a whole number of cells) is always 9×9 = **81 wants**, well under
`FAR_WANTED_CAP`. Both coarse contributors — ground and distant statics
(beyond `FAR_FINE_DISTANCE`) — carry priority 1, so the tier ranks purely
by centre distance: the 48-page budget pages the nearest 48 cells, and
coverage rides as a **~2000-unit disc** around the eye. The square's
corners (to ~2900 out diagonally) fall to the fallback; the disc's edge
sits at or past the fog's end on most stock maps (Bedroom's ends
~1500-2000), so the boundary hides in it. Distant statics inside the
square dedupe into the ground's wants — one page per cell, carrying every
caster whose light column lands in it.

The budget only reaches 48 because `FAR_FINE_CAP_SHARE` goes back to the
Creek fix's own decision #2 (**4**: fine capped at a quarter, coarse keeps
the rest). The interim 2 had halved the ground's budget to 32 — a ~1600-
unit disc, inside the visible ground wherever the fog runs long. The
client defaults to `$pref::ShadowQuality = 0` = BEST (`graphics.rs`), so
the 2048² far layer's 64 pages are what ships; MEDIUM/LOW page 16 total
(4 fine + 12 coarse), the pre-existing tier scaling.

### What did not change

- `FAR_FINE_DISTANCE` (512): the fine/coarse split for statics; distant
  statics still join the coarse tier rather than vanishing.
- The night gate: wants clear at night and the fallback is fully lit
  (change #5), so the disc's edge cannot show under the moon. It still
  conflicts with "distant shadows never vanish" at night by design —
  revisited separately. (Revisited 2026-12-08: the gate came out - see
  the far-bounds doc's postscript. The disc answers the moon like the
  sun; the lit fallback stands where no page answers.)
- The frontier's class: it rides the budget, nearest-first. A map whose
  visible ground exceeds ~2000 units of radius still takes the fallback
  past the disc; phase-B importance ordering remains the fix, as above.

### Verification

- Allocator tests updated to the quarter-cap split (16 fine / 48 coarse)
  and the 512-cell boundaries; the extents test's cumulative count
  follows the coarse slab (4 + 49, pathological extents add nothing).
  `cargo test -p bri-render --lib` 106/106, incl. naga validation of both
  scene variants at `FAR_CELL_COARSE = 512.0`.
- Release binary rebuilt. Not committed until the user confirms distant
  shadows read on the tutorial map — alongside the round-nine sky-
  exposure region (`RADIUS` 384 / `SIZE` 1024, recorded in
  `2026-12-06-shadow-far-bounds.md`) confirming the interiors' blue tint
  gone from a distance.

## The hand off fades again — `far_blend` restored (2026-12-07)

User report after the density fix: distant shadows in Creek and the
tutorial still read lost, and the smooth cascade-to-far transition is
gone. Both trace to Creek fix's change #4, which zeroed `far_blend`
(`sun_shadows.wgsl`'s `shadow_coord`): the hand off into the far map
became a step at the last split — sharp cascade shadow inside, coarse
page or fallback outside, with nothing between. The farthest cascade's
quality drop now lands as one hard edge instead of a fade, which reads
as "distant shadows vanish at the boundary" even where the pages do
answer.

Restore the HEAD ramp verbatim — `far_blend = smoothstep(0.75*last,
last, view_depth)` — which `scene_sun_mode` already consumes
(`mix(lit, far_map_lit_mode(...), far_blend)`); no consumer changed.

Why the ramp is safe over the paged map now, where change #4 removed
it then:

- **The night square cannot return.** Change #4 removed the ramp
  because at night the uncovered far map fell back to *baked daytime*
  shadows — a tone mismatch under moonlight that drew a square at the
  cascade edge. Change #5 made the night fallback fully lit, and the
  night gate (`wanted.clear()`) rests the pages outright, so the ramp's
  far side is 1.0 at night: the cascade fades into light, smoothly,
  with no content to clash. `night_far_map_edge.rs` samples past the
  cascade range, where `far_blend` is not consumed — unaffected.
  (Updated 2026-12-08: the gate came out - see the far-bounds doc's
  postscript. At night the pages answer with the moon's shadows
  instead of resting; the band sits inside the ground disc, so the
  ramp's far side is page content under the same live light as the
  cascades. The mismatch change #4 feared was baked shadows under a
  live light - the relit fallback still stands where no page answers.)
- **Page presence inside the band is guaranteed by day.** Change #4
  also feared "broad dark patches at page boundaries": with Creek's
  saturation, coverage reached 1-2 coarse cells and the ramp band
  ([0.75·last, last] ≈ 240-320 at BEST) straddled the coverage
  frontier. The ground disc now runs to ~2000 units against a 320-unit
  cascade reach — every receiver in the band reads a resident page,
  fine where statics stand, coarse otherwise; the two-tier scan in
  `far_map_lit_mode` falls through a missing fine page to the coarse
  one. No frontier, no patches.
- **The daytime fallback stays consistent where it does answer.**
  Past the disc the fallback is the baked visibility (`vis.low.x`),
  daylight-consistent; the ramp only softens the approach to it.

What the ramp does not do: it does not add reach or density. Past
`last` the pages still run at ~2.9 u/texel (the density section's
documented coarse-tier limit); the ramp only makes the approach to
them gradual, which is the "degrade with distance, never vanish"
contract's missing half — the quality step was reading as a vanish.

One accepted cost: receivers inside the band now scan the page table
(the out-of-band path always did; HEAD's ramp did too, against the
single whole-map matrix). The scan breaks on first match and the band
is a thin shell of the view.

`cargo test -p bri-render --lib` 106/106, incl. naga validation of
both scene variants (the edit lives in `sun_shadows.wgsl`, which
`scene_shader_source` prepends to both). Release binary rebuilt. Not
committed until the user confirms the transition is smooth and distant
shadows read in Creek and the tutorial.
