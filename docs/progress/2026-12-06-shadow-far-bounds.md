# 2026-12-06 Shadow far bounds and coverage edge

Two shadow faults on this branch, one root and one edge:

- Distant shadows vanished after an environment (sky) change instead of only
  dropping in quality.
- Issue #459: square shadow-coverage boundaries across world surfaces.

## Round one: the extent the fit measures

`GpuScene` now carries a second extent next to `extent`: `shadow_extent`,
the bounds of only the vertices its sun-shadow passes can draw
(`shadow_vertex_extent`), plus `batch_shadow_extents` for per-batch narrowing
(`batch_view`). The caster passes skip blended and sky/cloud batches, so the
sky box (centred on the world origin, ±0.548·fog.end per axis) and the
blended sea quads (plate ± `SEA_MARGIN` 1000) no longer stretch the bounds.
`world_bounds` - which feeds the far map's fit (`far_fit`), `shadow_reach`
and the sky-exposure plan - uses the shadow extent. The sky-exposure depth
pass filters batches exactly like the caster passes (`blend != 0 ||
background`), so all three consumers agree on what geometry counts.

The old extent let an environment change rebuild the far box around sky and
sea: a Slate-sized map ended up spanning ~2500 units, its far texels grew to
2.5-5 units, and `PCSS_FAR_MAX_TEXELS` smearing erased every distant shadow
the moment the far layer redrew. With the extent fixed the box hugs the
geometry that actually shades, at any fog end or sea margin.

The far layer rasterizes the static casters (the replicated bricks' chunks)
as well as the map, so its fit unions the map's bounds with the caster
scenes' bounds. Fitting the map alone would clip brick shadows at the static
geometry's extent - a square edge of its own. Moving casters stay out: their
transforms change every frame and the cached map's box must hold still. With
`BrickShadows` off the chunks are occluders, `casters.scenes` is empty and
the union changes nothing.

`GpuScene::extent` is untouched: it still feeds frustum culling, lamp bounds
and `Footprints`.

## Round two: why the user saw no change

Retested in a city map (nyc-map-nycday), both faults persisted - "like
nothing changed". Code analysis found three concrete defects the first round
left in place:

- **The coverage fade measured the wrong edge.** `far_map_lit_mode` faded
  over `FAR_EDGE_UV` past the *layer's* uv edges (0 and 1), but the fit
  places the box in the layer's central `1/FAR_TEXEL_SCALE` sub-region (uv
  0.25-0.75). The fade therefore never fired where the box's depth actually
  ends: coverage ran at full strength past the box edge into the margin,
  then cut hard to the fallback at the layer edge - the square of #459,
  untouched. The fade now measures past the box's own edges (`FAR_BOX_SCALE`
  mirrors `FAR_TEXEL_SCALE`): full coverage to the edge, fading over
  `FAR_EDGE_UV` beyond it, zero past that.
- **`union_bounds` erased the fit when either side was empty.** It returned
  `None` unless *both* boxes were present, and `None` bounds zero the far
  fields entirely (`far_params.x = 0` → shader fallback → no distant shadows
  anywhere). A map scene of nothing but sky (bricks living in chunks, not
  the scene) or a lighting mode without terrain instances therefore wiped the
  whole far fit - the disappearance fault. It now keeps whichever side is
  present; only "nothing casts at all" yields `None`.
- **Dynamic's terrain selection made the fit view-dependent.** The terrain
  tiles sit on a world grid, but *which* copies are selected follows the
  eye, and the selection revises as it crosses tile edges. Its extent fed
  `world_bounds(map)` directly, so the fitted box stepped with the eye and
  the far layer's signature (which hashed the selection's revisions) went
  stale on every tile crossing. The instanced scenes' extent now snaps
  outward to a `FAR_FIT_SNAP` (1024) grid (`far_fit_bounds`/`snap_bounds`),
  and `far_map_signature` hashes scene identities and the fitted box's bits
  but not the selection's revisions: the layer redraws when the box crosses
  a grid line, the sun turns, or content changes - not on every step of the
  selection. A tile entering or leaving inside one grid cell keeps stale
  depth until the next redraw; it stands at the selection's radius, past the
  fog, where nothing reads it. Moving casters still redraw the layer through
  `casters_signature` (their revisions), so their distant shadows stay fresh.

## Round three: the square that moves with the camera

Retested in the city map on the round-two build: the square persisted and
moved with the camera. Code analysis closed out the remaining candidates:

- **Chunk extents cannot drag the box.** There is no chunk streaming: the
  client keeps every server-sent chunk resident (`cpu_chunks` is only
  cleared on session reset; a chunk is removed only on a server event,
  `net_events.rs`), so the static casters' extent is whole-map and static.
- **The eye-relative survivor is the terrain selection.** Dynamic's terrain
  tiles sit on an eye-centred XZ square (radius = fog end, grid-quantised).
  Round two snapped it to a 1024 grid, but where static geometry is small
  or sparse the selection still dominates the union: the box - and the
  square its coverage fades at - rides with the eye.
- **The static/dynamic asymmetry is per-scene culling.** The far pass's
  draw loop culls each target's scenes by their own `bounds` against the
  target's frustum planes (`aabb_visible`). Static chunks outside the
  fitted box are never rasterised into it, so static geometry loses its
  distant shadows entirely at range; moving scenes (`bounds` None) and
  instanced draws are never culled, so dynamic objects keep theirs. That
  is the asymmetry the report described.
- The eye-centred `sky_exposure` volume (96 units, ambient only) never
  touches sun shadows - ruled out.

The fix makes the far box view-independent by construction:

- `TerrainScene::field_extent` (via `GpuTerrain::shadow_extent`) exposes a
  terrain field's whole-world extent - the primary block (`origin` + one
  period, world-space `height_range`) - and `None` for a repeating field,
  whose copies continue forever.
- `render_view_shadows` takes the fields' `field_extents`; `far_fit_bounds`
  anchors the box to the statics unioned with a finite field's extent and
  drops the selection entirely: a finite field only ever places primary-
  block tiles, and those stand inside that extent, so the extent covers
  every tile any eye can select. Only when no finite field exists (a
  repeating field or no instanced map) does the fit fall back to round
  two's grid-snapped selection.
- The client's `map_shadow_geometry` returns the union of the fields'
  extents (`terrain_field_extents`) alongside the map geometry.

Consequences:

- The box - and the square its coverage fades at (`FAR_EDGE_UV` past the
  box edges) - holds still wherever the eye is; the fade edge sits at the
  world's edge, past the fog.
- Every static chunk lies inside the fitted union, so chunk culling never
  clips it from the far pass: distant static shadows rasterise at the far
  layer's coarse texel density - the same lower-quality treatment dynamic
  objects already get - instead of vanishing.
- The box's bits are constant as the eye walks (finite field), so
  `far_map_signature` keeps the layer from redrawing on selection steps;
  moving casters still redraw it through `casters_signature`, and the sun
  or map changes still refit it.

## Round four: diagnostics, because the square still moves

Retested on the round-three build: both faults persisted and the square
still moves with the camera ("felt like nothing changed"; the user is sure
the release binary was the one run). Terrain presence in the test map is
unconfirmed, so the leading hypotheses remain:

- the fit fell back to the snapped eye-relative selection (no static
  caster scenes and no finite field in that session), or
- a scene has `bounds` but no `shadow_extent` (the draw loop culls by
  `bounds`; the fit measures `shadow_extent`), leaving geometry the fit
  never sees yet the far pass drops, or
- the square is not the far box at all (kept-layer seams, zone lighting).

Rather than guess, `BRI_SHADOW_DEBUG=1` now turns on pure-information
diagnostics in `render_view_shadows` (no fit or draw behaviour changes),
beating every 180 player frames (~3 s):

- the fit's four source extents (`static_map`, `static_casters`,
  `instanced`, `fields`), which one anchors the box (`statics` /
  `fields` / `snap(instanced)`), the eye position, and `hole` - the count
  of scenes with `bounds` but no `shadow_extent`;
- the far pass's would-be cull: how many static chunks of `casters` and
  `map` fall outside the fitted box's frustum (the distant-statics
  fault, counted);
- the kept cascades' plan: kept / redrawing / direct counts.

Run with `BRI_SHADOW_DEBUG=1 target/release/bri-client`, walk toward and
away from the square for ~10 s, and the log settles which hypothesis
holds: anchor `snap(instanced)` confirms the fallback; `hole` > 0 confirms
the extent blind spot; cull counts > 0 with a world-static box means the
far pass still drops statics; all-zero culls with a moving square shift
suspicion to the kept layers or zone lighting.

Research corroborates the direction: shipped engines with no visible
boundary either world-anchor their fit (CSM texel snapping - Unity's
"stable fit" fixes wobble only, not coverage), virtualise coverage (UE5
Virtual Shadow Maps, FFXVI's tiled deferred shadows), or drop shadow maps
for the sun entirely (distance-field soft shadows - quality degrades with
distance, coverage never ends). The common CSM practice for "distant
shadows" is to keep the casters in the map and fade receivers to lit by
distance - a fade only works if nothing is culled out of the map first,
which is exactly what the far pass's per-target culling prevents.

## Decisions

- Water quads are `AlphaMode::Blend` and never write shadow depth in any
  pass; sky and cloud are `background` and the caster pass skips them. Both
  are excluded from the far bounds. The ground quad (opaque, `VertexLit`)
  is a caster and stays in.
- The finite field's extent anchors the box rather than the statics alone:
  statics can be smaller than the terrain field (an open map's builds), and
  a statics-only box would clip terrain shadows at the statics' extent - a
  square edge of its own. The union covers both, and the field extent is
  view-independent, so the box holds still either way.
- The box may grow well past the eye-centred region (the whole field): its
  texels coarsen, which is the deliberate lower-quality-at-range treatment
  - not a hard edge. A receiver sees no shadow only past the world's own
  edge, where fog already hides the surfaces.
- Terrain stays mode-dependent as before: Dynamic includes the terrain tile
  instances (they read the far path), Unified's non-relit terrain reads
  cascades only and stays out of the bounds.
- The one-frame far-field zeroing while a map is genuinely absent
  (`bounds=None`) is kept: holding stale matrices for a dead map's bounds
  would shade the new map with the old one's fit. With the `union_bounds`
  fix, `None` now means truly nothing casts, not "one side was empty".
- The snap grid is large against a terrain tile and small against the maps'
  extent: where the map's own bounds dominate (a city), the slack the snap
  adds is invisible; where terrain dominates (an open map), the box coarsens
  only slightly and steps rarely.
- The far layer's two-pass structure is unchanged and was verified sound:
  the first pass clears and draws the casters, the second *loads* (never
  re-clears - the `cleared` view set at the target loop keeps the first
  pass's depth), and per-target frustum planes come from each target's own
  matrix, not the camera's.

## Commands and evidence

- `cargo test -p bri-render --lib` - 93 passed, including
  `the_scene_shaders_validate` (naga validates both scene variants through
  the edited sun_shadows.wgsl). Round two added:
  `union_bounds_keeps_the_side_that_is_there`,
  `snap_bounds_expands_to_whole_grid_steps`,
  `hash_bounds_separates_absent_boxes_from_present_ones`; round two's
  `the_far_fit_holds_the_static_extents_and_snaps_the_selection` was
  replaced this round by
  `the_far_fit_anchors_to_the_fields_and_snaps_only_the_selection` (a
  moving selection no longer moves the box when a finite field exists),
  and `terrain_scene::tests::the_field_extent_covers_the_whole_primary_block`
  pins the field extent (origin + period, world-space heights; primary-
  block tiles stand at identity; repeating fields yield `None`).
  Round one's `union_bounds_holds_both_boxes_and_needs_both` was replaced
  by the first (its old assertions encoded the bug).
- `cargo clippy -p bri-render --tests` - no warnings.
- `cargo check -p bri-client` - clean; `cargo build --release -p bri-client`
  finished, binary at `target/release/bri-client`.
- Round four: `cargo test -p bri-render --lib` - 93 passed with the
  diagnostics in tree; `cargo clippy -p bri-render --tests` clean;
  `cargo build --release -p bri-client` rebuilt (23:19), binary at
  `target/release/bri-client`. The diagnostics are print-only: no fit or
  draw behaviour changes.
- No GPU runs: the machine's GPU serves Basalt. The integration tests
  (`crates/render/tests/distant_shadow_reach.rs` and friends) compile but
  were not executed.

## Failures

- Issue #459's screenshots were never persisted (the repo now 404s for an
  unauthenticated `gh`, and the pictures were not saved to disk), so the
  edge mechanisms come from code analysis: the fade measuring the layer's
  edges instead of the box's (fixed), the `None`-propagating union (fixed),
  and - the round-three find - the eye-following terrain selection
  dominating the fit (box anchored to the fields' extents) plus the far
  pass's per-scene culling dropping static chunks outside the box (the box
  now covers every static extent, so nothing is culled).

## What is next

- A GPU pass on the branch should confirm: no square boundary moving with
  the camera (the fade edge is world-static, at the world's edge), distant
  static shadows degrading to coarse texels instead of vanishing, and the
  far layer no longer redrawing on terrain-selection steps (moving casters
  still redraw it - that is deliberate, for their freshness).
- If a square persists after this build, it cannot come from the far fit's
  box any more (view-independent for finite fields); the next suspects are
  zone-lit boundaries or kept-layer seams, and a screenshot showing whether
  the square moves with the camera or stays fixed in world space would
  settle it.

## Round four: the night gate (2026-12-07)

The square survived round three's build, so the coverage boundary itself -
not the fit - is the fault: inside the covered cells the far map answers
with real (darker) tile content, outside it answers the lit fallback
(1.0), and under moonlight that step reads as a square on the ground.
Static analysis could not prove the interior darkening illegitimate (the
fit, bias, offset and receiver math all check out), so instead of chasing
the difference away the round removes it: at night the far layer stands
down entirely.

- `bri_content::atmosphere::Live` gains `night: bool`, set in `resolve`
  exactly where the direct light does - the day cycle's `height < -0.05`
  branch, where the sun's share has faded out and the moon's not faded
  in, so the flag cannot pop. Maps without a day cycle are never night.
- `SceneRenderer::render_view_shadows` gains `night: bool`. The client
  passes `live.is_some_and(|l| l.night)`. While night holds, the wants
  list is emptied before `plan_far_pages` runs - it still runs, because
  the table upload and `set_far_params` live inside it: `assign` evicts
  every resident, `due` owes nothing, `drawn()` is empty, the table
  uploads empty (wgpu treats a zero-length write as a validated no-op),
  `far_params.x = 0`, and every receiver takes its lit fallback. The
  night ground is uniform by construction, whatever the tile content
  was doing.
- The day path is byte-identical: no WGSL changed, the cascades keep
  casting the moon's near shadows, and dawn re-fills at the redraw
  budget (8 frames, graceful) - a sun move at night bumps `sun_version`
  so everything redraws at once instead.
- Rejected en route: elevation or direction-sign triggers (moonlight
  travels downward too - the night direction is the exact negation of
  the day's); a light-luminance threshold (night MOON ~0.19 overlaps
  heavy-overcast day, and it would wrongly suppress distant shadows on
  dim authored day maps); `relit()` (true nearly all day on cycle maps).

Verification (CPU-only, the GPU serves Basalt): `cargo test -p bri-content`
189+8 pass including the new `the_night_flag_follows_the_moon`; `cargo
test -p bri-render --lib` 106/106 (incl. `the_scene_shaders_validate`);
`cargo clippy -p bri-content -p bri-render -p bri-client --all-targets`
zero warnings; `cargo check --workspace --all-targets` clean. Release
binary rebuilt at `target/release/bri-client`. Not committed until the
square is confirmed gone in-game.

## Round five: the sky-exposure box (2026-12-07)

The night gate proved the square is not far-map coverage (it survives with
0 wanted / 0 resident far pages), and the cascade paint proved it is not
sun-driven (the square interior stays `lit == 1.0`; plant shadows on the
same ground paint, the square does not). Round three's dismissal of the
sky exposure - "the eye-centred `sky_exposure` volume (96 units, ambient
only) never touches sun shadows - ruled out" - only held under the
shadow-driven assumption. The square is a *tonal* step, and the sky
exposure is ambient-only: it tints, it never shadows. With every sun term
painted out, `sky_exposure_at` (scene.wgsl) is the last camera-relative,
box-shaped term left in the terrain's fragment path.

Its geometry is exactly a camera-riding square: the field's centre is the
eye snapped to an 8-unit grid (`sky_exposure.rs`: `(eye / STEP).floor() *
STEP`, RADIUS 96), the receiver fade is
`1 - smoothstep(96*0.65, 96*0.85, chebyshev_distance(position, centre))` -
a world-axis-aligned box shell, 62.4 to 81.6 units out - and
`hemisphere()` tints the ambient by the sky's colour inside the box and
leaves it plain outside (`shading = [1.0, colour/peak]`, full strength).
On flat ground that reads as a ~125-165-unit square centred on the eye,
re-centring as it walks; at night the sky tint diverges most from neutral,
so the step is strongest under the moon. The receiver uniform and the nine
matrices swap only when all nine directions redraw (one a frame by
default), so the box lags the eye briefly while moving.

The Soft Shading toggle should gate it (`set_sky_ambient(false)` zeroes
`camera.shading`, `hemisphere()` early-returns, and `sky_on` in
`update_view` stops the pass), yet the toggle test showed no change. That
test is not decisive: the options dialog stages checkbox toggles in a
draft that `cancel` discards, so an unconfirmed toggle never reaches
`self.graphics`. The diagnostic run's log shows `soft shading true` and
`sky exposure 0.29` ms per pass - the field was live when the square was
observed.

Diagnostic (not a fix, do not commit): the cascade paint is reverted
(`/tmp/opencode/cascade-diag/REVERT.md`, `grep -c 'TEMPORARY DIAGNOSTIC'`
0 in sun_shadows.wgsl) and the terrain branch of `shade_surface` now
paints the field itself - cyan where the fade band meets the ground
(`0.01 < e.y < 0.99`), red where the field never ran (`params.z < 0.5`).
One run settles it: a cyan ring exactly at the square's old edge confirms
the box; the fix then belongs to the field's region (world-anchor or widen
the fade past the fog, or fade to open instead of closed), not to shadows.
Recipe: `/tmp/opencode/cascade-diag/REVERT-2.md`. `cargo test -p
bri-render --lib` 106/106 with the paint in tree; release binary rebuilt
14:04 at `target/release/bri-client`.

## Round six: the fix - tint stands beyond the measured region (2026-12-07)

The diagnostic run settled it: the cyan ring sat exactly where the tonal
boundary square was. The sky-exposure box IS issue #459's square.

The paint was reverted per `/tmp/opencode/cascade-diag/REVERT-2.md`
(`grep -c 'TEMPORARY DIAGNOSTIC'` 0 in both scene.wgsl and sun_shadows.wgsl).

Root cause, precisely: `sky_visibility` returned `e.x*e.y` - measured
visibility times fade. Where the field never measured (outside the box)
that is 0, so `hemisphere()` fell back to plain ambient; where it measured
open ground, `e.x` is 1 and the sky tint stands at full strength. The fade
band (62.4-81.6 units, Chebyshev) therefore drew a hard tonal square: full
tint inside met plain outside, riding the camera. The mirror path in the
same shader (`covered_sky_along`) already had the right semantics -
unmeasured stands as open sky, occlusion applies only where measured -
`sky_visibility` was the outlier.

Fix (scene.wgsl, `sky_visibility`): beyond the measured region the tint
stands as authored, unoccluded; inside it, measured visibility stands,
blended to open across the fade band:

```wgsl
fn sky_visibility(position:vec3<f32>,normal:vec3<f32>)->f32 {
    if sky_exposure.params.z<0.5 {return 0.0;}
    let e=sky_exposure_at(position,normal);
    return mix(1.0,e.x,e.y);
}
```

- Field off (`params.z < 0.5`): 0.0 as before - plain ambient, the soft
  shading toggle and Classic still gate everything.
- Measured open ground: `e.x` ~ 1 -> tint stands; unmeasured: 1 -> tint
  stands. No step anywhere on open ground, day or night, and none during
  the rebuild lag either (the old field's edge no longer meets plain).
- Measured enclosed: `e.x` ~ 0 -> tint gone, as the roof tests require
  (`roofs_block_sky_tint...` centre pixel: `mix(1, 0, 1) = 0`, identical
  to the old `0*1`; `indoor_reflection` likewise unchanged - both check
  pixels the field measures, where old and new agree).
- Enclosed geometry straddling the fade band (interiors beyond ~62-82
  units) now ramps gradually from measured shade to open instead of
  holding plain - a soft gradient, not a square; the field re-measures it
  as the eye approaches.

`cargo test -p bri-render --lib` 106/106 (incl. `the_scene_shaders_validate`);
release binary rebuilt at `target/release/bri-client`. Not committed until
the square is confirmed gone in-game. Still pending after that: the night
gate's conflict with "distant shadows never vanish".

## Round seven: Bedroom's blue far ground - the fade cut the measured region short (2026-12-07)

Creek and Slate lost their square with round six's open-sky fallback, but
Bedroom grew the opposite artifact: the far floor turned blue with an edge
riding it. Bedroom's floor is static brick (`other:` path, no terrain, so
the diagnostic paint never touched it), and the mechanism is the fallback's
other side: the room interior is measured and suppresses the blue sky tint
(`e.x` low), but everything past the 62.4-81.6-unit Chebyshev fade band
assumed open and took the tint at full strength.

The fade band was the real culprit on both maps: it cut the measured region
two thirds inside the coverage the maps hold. The nine projectors are
orthographic at +-`RADIUS*sqrt(3)` ~ +-166 units laterally (`sky_exposure.rs`
`fit`), so every direction sees a receiver while its *Euclidean* distance
from the centre stays inside that span - yet the receiver faded at Chebyshev
0.65/0.85 of RADIUS (62.4-81.6), a conservative box that left whole rooms
unmeasured. Creek's square rode that box's edge; Bedroom's blue rode its
far side.

Fix (scene.wgsl, `sky_exposure_at`): fade on the metric the frustums obey -
Euclidean distance from the centre - across the last stretch where taps
would clamp at the map edges:
`1 - smoothstep(centre.w*1.4722, centre.w*1.7321, distance)` (141.3 to
166.3 = 0.85..1.0 of the 166.25 span). Measured region now reaches ~141
units: Bedroom's room is measured and suppressed (no blue), Creek/Slate
stay measured-open out to the fog line, and past the maps the round-six
fallback (tint stands as authored, open) is continuous with measured open -
no square at any distance on open ground. `enclosed_ambient` and the
mirror's `covered_sky_along` ride the same `e.y`, so room occlusion and
mirror reflections now cover the room instead of a 62-unit box.

Residual, noted not fixed: enclosed geometry more than ~141 units from the
eye (a room seen across an open field on a fogless map) fades toward open
instead of holding plain - a soft tonal ramp at range, not a box edge, and
the field re-measures it as the eye approaches.

`cargo test -p bri-render --lib` 106/106; release binary rebuilt. Not
committed until the square and the blue are both confirmed gone in-game.
## Round eight: the interior band - the tint belongs to open sky, cube the openness (2026-12-07)

Round seven widened the measured region to Euclidean 141-166 units, but
Bedroom's far floor and Kitchen still carried a cool tint band, so the
band is not "geometry past a short measured region". With the square and
the fallback semantics settled, what remains for interiors is the shape
of the openness curve: `e.x` counts a window wall's or doorway's few open
directions linearly, and the fixed 30-degree taps of the field land on a
window band rather than the wall below it from farther points, so
interiors pick up the sky tint through their openings - on a blue-sky
tint that reads as a cool cast away from the window wall.

Fix (scene.wgsl, `sky_visibility`): cube the openness before the fade
mix - `mix(1.0, e.x*e.x*e.x, e.y)`. The tint belongs to surfaces under
open sky: a room's two or three open directions cube away to nothing,
while open ground (every direction open, `e.x` ~ 1) keeps its full tint
and Creek/Slate's round-six-seven fix is untouched, the beyond-the-map
fallback (`e.y` 0 -> 1) unchanged. Semi-open cover (a patio roof, a
tree) loses tint in proportion to its cover, which is the intent.

Checked against the tree's contracts: the roof tests' centres measure
`e.x` 0 or 1 exactly, where the cube equals the old value; "nothing
brightens" holds because `e.x^3 <= e.x <= 1`; Classic and field-off
early-return unchanged.

The round-eight diagnostic paint (red = visibility, green = fade on
ordinary surfaces) was reverted before this build; the CPU log added
alongside it stays as a production debug aid: `Camera::set_sky_ambient`
now logs its computed `shading` colours and the map's `enclosed` flag on
change under `BRI_SHADOW_DEBUG` (scene.rs), which will confirm or deny
hemisphere involvement if a cool band ever persists. Recipe notes:
`/tmp/opencode/cascade-diag/REVERT-3.md` (paint block reverted; the log
wrapper is kept).

`cargo test -p bri-render --lib` 106/106; release binary rebuilt. Not
committed until the interiors are confirmed clean in-game.

## Round nine: the blue tint's range - the measured region ended where the view begins (2026-12-07)

Round seven's residual note predicted the user report exactly: enclosed
geometry more than the measured region from the eye fades toward open.
Bedroom and Kitchen seen from past the cascades' edge (~240 units and
out) are that residual: round six's fallback reads every unmeasured point
as open sky (`mix(1.0, e.x*e.x*e.x, e.y)` with `e.y` 0 -> tint 1.0), and
round seven's measured region ended at Euclidean 141 units (RADIUS 96).
Every room surface past 141 units from the eye took the full sky tint
through `hemisphere`/`enclosed_ambient` - the blue cast, on interiors, at
range.

A fallback value cannot separate open from enclosed without data; the only
global fix is a measured region that covers the span interiors are seen
from. Fix (`sky_exposure.rs`): scale the region, keeping the texel density
near one world unit per texel -

- `RADIUS` 96 -> 384: the Euclidean fade (1.4722..1.7321 of RADIUS, in
  `sky_exposure_at`) moves from 141-166 to 565-665 units.
- `SIZE` 512 -> 1024: density stays ~1.3 u/texel (2 * RADIUS * sqrt(3) /
  SIZE; the old field measured at 0.65). The projector's draw cost is
  fixed at SIZE^2 per direction either way and the staged rebuild keeps
  its one-direction-a-frame cadence; the three depth textures grow from
  ~28 MB to ~113 MB, negligible on the target GPU.

No WGSL change: SIZE and RADIUS ride `params.x` and `centre.w`, and the
fade constants are ratios. Open ground keeps round six's continuity -
measured open (`e.x^3` ~ 1) out to 565 units, blending to the fallback's
1.0 across the band, no step at any distance. Interiors within 565 units
of the eye are measured and the cube suppresses their tint; the small
maps' interiors seen from the cascades' edge all sit inside that.

Residual, noted not fixed: interiors beyond 665 units from the eye still
take the open fallback's tint - a soft ramp at extreme range on fogless
maps, the same class as round seven's note, pushed 4x out. Fixing it
entirely would need per-position enclosed/open data the field does not
have; the measured region is the lever, and it now covers the reported
viewing spans.

`cargo test -p bri-render --lib` 106/106; release binary rebuilt. Not
committed until the interiors are confirmed clean in-game.

## Postscript: the gate comes out (2026-12-08)

The laptop play-test (RTX 5060) found what round four's gate had been
costing from the start: night's distant shadows are gone. The gate was
never about the moon's shadows - it was round four's answer to #459's
square, built on the coverage-boundary hypothesis round five disproved
the same day (the square survived the gate at 0 wanted / 0 resident
pages), and rounds six and seven then fixed what it actually was: the
sky-exposure box. What the gate kept doing was erase every distant
moon shadow, against the branch's standing promise - the virtual-far
doc recorded the conflict when the gate went in - that distant shadows
drop to their lowest tier and never vanish.

The revisit that promise asked for: the gate is out. Night pages the
far layer exactly like day. The atmosphere already resolves the live
`sun_direction` to the moon below the horizon, so the shadow passes
and the page fits read the moon's direction with no new machinery, and
the redraw budget and the two-degree sun latch bound the moon's motion
the same as the sun's. v0.4.7 had no gate - its whole-map fit answered
the moon like the sun - so this is parity with the tag's behaviour
class, not a new cost: night pays what day pays on the far layer.

The square stays fixed by its own fix, not by an absence of coverage.
The shader-side relit fallback is untouched - where no page answers, a
receiver takes the fully-lit value instead of the baked daytime
shadow - and round seven's enlarged sky-exposure region is unchanged.
The cascade-to-far fade lands on resident page content under the same
live light on both sides, day or night.

`Live.night` and `the_night_flag_follows_the_moon` come out with the
gate - the flag existed only to drive it - and the two test `Live`
literals (`lighting_environment`, `lightmap_sky_share`) lose the
field.

Verification: `cargo test -p bri-content` pass, `cargo test -p
bri-render --lib` 112/112, clippy clean (`bri-content`, `bri-render`
all targets, `bri-client`), and `night_far_map_edge` on the Intel
iGPU: the classic variant passes - its fallback under the moon is the
shader-side relit flag, which the gate never drove
(`render_shadows_with_geometry` always passed `false`) - and the
unified variant fails at the recorded pre-change number (51 at the
same far point), the branch's pre-existing sun-filtering collision,
untouched by this.
