# 2026-12-14 NPC routes, character contact and light in changing builds

The reference for these corrections is the engine's own collision geometry,
authored mover keys, navigation evidence and renderer contracts at
`4fbacaaa5`. The original installation and content are unchanged. These are
modern engine improvements. No new v20 equivalence or alpha acceptance is
claimed.

## Decisions

- A world edit can invalidate a route, a retained search, or a conclusion
  that no route exists. Check the actual route segments and the explored
  search bounds before choosing movement. Keep decisions, observation dates
  and stall history independent. Real edits can clear learned failures and
  change ladder endpoints. Resampling after a stall preserves those failures.
  Repeated failures now expire even on a small grid and share a bounded
  index. Search bounds are conservative, so a nearby edit can still cause
  extra replanning.
- Objective approaches use the ordinary engagement band's distance and
  vertical reach, including the requirement for actual body contact. Each
  reassessment counts allied commitments once, preserving same-tick intent
  order and crew exclusions. Side steps and stall checks only consult nearby
  bodies when needed. A tilted chassis overhead no longer diverts a walker.
- Round bodies require real support inside their footprint. The original
  box and step-height rules remain. Solid movers check the path from their
  accepted pose before committing a change. Linear and single-axis keys use
  rigid sweeps. Changes of rotation axis use short arcs through the authored
  rotation vectors. Above 128 segments a conservative enclosing sphere
  bounds work, so extreme keys can stop early. Hidden and disabled geometry
  does not block. The walk grid observes both vacated and occupied bounds.
- The scene variants share sun visibility and modern sky shading. Tint
  changes keep valid baked visibility. A changed sun direction discards
  stale daytime shadow coverage on distant objects. Detailed caster shadows
  hand off to paged shadows without darkening the same edge twice. The
  distant filter limits its world radius. A fixed 16-sample final disc left
  a seven-level step against eight with plain filtering on a far window,
  failing the existing 20% improvement check. Partial shadows use 32 taps
  there. Fully blocked and fully open pixels still exit before that loop.
  The sky pass reuses the same nine projectors for tint and enclosed light.
  The depth comparison follows the receiver plane at each sample centre.
  Substituting a neutral sky for an explicit black tint masked the slope
  problem and displaced the midpoint on a bright edge. That approach was
  discarded.
- Far shadow requests are deduplicated once per changed list. The camera
  still affects ranking, and content and sun versions still trigger redraws.
  Unchanged page tables stay on the GPU. Point lights reuse their spatial
  grid for colour and cone animation. Identical frames skip uploads. Grid
  construction counts horizontal spans and fills the final lists in input
  order.

## Verification

The starting revision failed seven offscreen cases across distant reach,
environment relighting, Unified night fallback, three soft-shadow profiles
and the dynamic window edge. The added round-corner, fast mover and hidden
mover cases also failed before correction. The night test now binds a real
occluded volume, samples only points on screen and checks the opposite
outcome with the same direction at a different magnitude.

These scoped Windows checks used `CARGO_PROFILE_DEV_DEBUG=0` and the existing
checkout's target directory.

```sh
cargo fmt --check -p bri-motor -p bri-render -p bri-sim
cargo fmt --check -p bri-chaos -p bri-render
cargo clippy -j 3 -p bri-motor -p bri-render -p bri-sim --all-targets -- -D warnings
cargo clippy -j 3 -p bri-chaos --test bot_navigation_spike -- -D warnings
cargo clippy -j 3 -p bri-render --tests -- -D warnings
cargo test -j 3 -p bri-chaos --lib
cargo test -j 3 --no-fail-fast -p bri-sim -p bri-motor -p bri-render --lib --test round_body --test nav_invalidation --test map_movers --test prediction --test npc_profiles --test movement_controller
cargo test -j 3 --no-fail-fast -p bri-chaos --test bot_team --test bot_work_counts --test bot_navigation_spike --test bot_objectives -- --test-threads=2
cargo test -j 3 -p bri-render --test pcss_sun_shadows -- --test-threads=1 --nocapture
cargo test -j 3 --lib --no-fail-fast -p bri-render --test unified_lighting --test night_far_map_edge --test distant_shadow_reach --test lighting_environment --test shader_validation --test shadow_occluders --test point_light_cone --test dynamic_lighting --test modern_lighting --test map_lighting -- --test-threads=1
cargo test -p bri-render --test lighting_environment -- --test-threads=1
cargo test -j 3 -p bri-render --no-fail-fast --test lighting_environment --test point_light_cone -- --test-threads=1
```

The combined unit and integration run passed 723 tests with seven existing
ignores. All 25 direct bot consumer tests passed. The mixed-axis fixture
initially tried a nonzero placement key, which the map validator rejected.
It now moves from placement to key one and tests the path to key two.
The first lint run caught an ordinary clamp where this repository requires
the checked clamp. A partial shader extraction temporarily omitted a shared
declaration and a concurrent Windows link found a running test executable
locked. Both were corrected before the final checks.

The first full renderer run with plane-correct sky sampling exposed a
saturated comparison. With 0.7 ambient and 0.7 direct on the white floor,
both readbacks were identical. The fixture keeps the full-sun no-brightening
check and repeats it at 0.2 direct, where tint must reduce red by more than
five byte values while preserving blue. All ten environment tests then
passed. The three PCSS cases passed. At 50 degrees on the Unified ramp the
transition widened from 8 to 35 pixels with a lit-side minimum and mean
of 142. The 12-unit caster's midpoint remained at zero in both modes.

The [gate test](../../crates/chaos/tests/bot_navigation_spike.rs) runs
ordinary session ticks. The first attempt expected a complete approach
within 120 ticks. Diagnostics showed a growing frontier at that point and a
complete route after about 150 ticks. The fixture now waits for the actual
waypoint across the doorway within five simulated seconds. The gate closes
mid-approach. The bot reconsiders before physical contact, stays on the near
side, crosses when the gate reopens and earns the region's 17 points.

The retained-renderer checks cover cancelling an unfinished sky update,
publishing the replacement after nine directions, single-frame refresh and
moving cover. Both scene paths also reuse one renderer through unchanged
light frames, cone and colour edits, removal, restoration and movement
beyond range. GPU readbacks verify the resulting illumination.

Across the final scoped runs, 609 motor and simulation tests, 25 bot
consumer tests, one chaos library test and 155 renderer tests passed.
The 155 include 115 library
tests and 40 integration cases, counting the corrected environment run
once. Nine pre-existing ignored cases were outside this run. Formatting,
Clippy with warnings denied and the diff whitespace check passed. These
were headless technical checks, including offscreen pixel readbacks.

## CPU measurements

Build the same [lighting example](../../crates/render/examples/lighting_cost.rs)
on each revision with `cargo build -j 3 -p bri-render --example lighting_cost`.
For the baseline, use the example unchanged with the old renderer. The
development profile optimizes the renderer at level 2. On this Windows
machine, after other tests ended, the saved baseline and revised executables
ran in the order A B B A A B. Each value is the median of three process
medians. Each process times five batches of 1,000 iterations (64 for dense).
The workload checksums matched in all six processes.

| CPU workload | 4fbacaaa5, µs/iteration | e6a6b1e7b, µs/iteration | Time saved |
| --- | ---: | ---: | ---: |
| 81 coarse shadow requests, moving eye | 7.43 | 5.75 | 22.6% |
| 1,024 cells, eight requests each, moving eye | 1,119.53 | 59.46 | 94.7% |
| Grid for 256 lights, one moving per iteration | 208.44 | 117.76 | 43.5% |

The dense case deliberately stresses repeated, overlapping static requests.
It excludes scene submission, GPU time and the rest of the frame. The light
case rebuilds every iteration, so it does not measure the extra savings from
skipping an unchanged upload. No integrated frame-rate claim follows.

## Maxwell's playtest

1. Watch a bot approach a stationary destination, close its corridor, then
   reopen it without moving the destination. Try removing and restoring a
   ladder landing. Check that an edit far away does not stall the approach.
2. Cross below traffic on a bridge, approach a swinging door and walk off a
   corner with a round body. Check for unnecessary detours, visible overlap,
   hovering and disagreement between host and observer.
3. Compare a sloped floor and a distant wall with soft shadows on and off.
   Move the camera slowly through the cascade boundary. Change brightness
   with the sun stationary, then change direction and inspect the same wall.
   Check a moving roof and nearby animated lamps in Unified and Dynamic.
4. Capture client frame times and server tick times in a busy build on the
   same hardware and settings. Integrated latency, visual acceptance, and
   comparison to the original reference remain open.
