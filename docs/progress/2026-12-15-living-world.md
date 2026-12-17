# 2026-12-15 A changing build under load

This continues [the changing-world review](2026-12-14-changing-worlds.md) in
[draft PR #485](https://github.com/MaxHastings/BlocklandReImagined/pull/485).
The earlier entry covers character footing, the gate approach, initial
lighting corrections and CPU measurements. This pass exercises those
systems with more moving objects and follows damaged bricks from replicated
membership through recovery, drawing and collision.

## Decisions

- The server still steps at 120 Hz. Keep the existing bot, collision, draw
  quality, shadow and physical body limits. Time distributions are
  observations. Acceptance depends on what happens in the simulation.
- Use one symmetric ally decision per pair and keep permission checks
  directional. Reset knowledge and reservations when context changes.
  Distinguish a blocked view from a deferred scan. A sighting requires
  current evidence. A deliberate diversion does not count as a stuck walk.
- Keep saved IDs in order while consuming a load. Check IDs before moving
  unknown definitions aside, then validate all bricks before constructing
  geometry. Refresh the collision world once after a batch of accepted
  mover poses. Sweeps only query unchanged player bodies during that batch.
- Keep section seeds and release or retirement messages through queue
  pressure. Update the query mirror's tick even when no brick changed.
  Wait for the final active appearances before release. Retired material
  leaves the membership proxies and airborne contact samples. Keep using
  confirmed travel while the next probe waits. Under body pressure, an
  empty swept volume in both the fixed and moving geometry indexes avoids
  expensive shape casts. Potential contacts still use the collision path.
  This is client debris presentation. Brick removal, damage permissions
  and restoration remain authoritative. No new structural fracture rules.
- Share depth draw ranges across shadow passes. A tint change need not
  invalidate depth. Pose, clip, opacity class and geometry changes do.
  Include visible map movers in the same model submission used for shade.
  No new content, save format or wire changes.

## Evidence and limits

Windows, Ryzen 7 7800X3D, 128 GB, RTX 4070 SUPER, Vulkan 616.92.
Set `$env:CARGO_PROFILE_DEV_DEBUG='0'` and use the workspace dev profile.
Simulation and rendering crates use the workspace's optimization overrides.
The first comparison in the earlier entry is against the PR base.
The following comparisons isolate this second pass against `b582e4114`.
Simulation was remeasured at `74628ff98` after the final gameplay changes.
The baseline uses the same scene and crew setup with the earlier counters.
Copy the examples and shared crew fixture into the old tree to reproduce.
The revised example reports more outcomes outside the timer. Run in
A B B A A B order with no game or builds running. Values are medians
of the three per-process percentiles. Keep the machine idle for comparisons.
The working set was sampled via Windows PeakWorkingSet64 every 100 ms.

### Simulation

```powershell
cargo run -p bri-chaos --example living_world -- 64 100000 480
cargo run -p bri-chaos --example living_world -- 64 1000000 480
```

| Bricks | Step p50 / p95 / p99 ms before | After | Through Session::new ms | Peak working set MiB |
| ---: | ---: | ---: | ---: | ---: |
| 100,000 | 9.207 / 13.259 / 14.680 | 4.863 / 8.221 / 9.023 | 152.02 → 123.96 | 120.4 → 118.7 |
| 1,000,000 | 8.986 / 12.986 / 14.444 | 4.994 / 8.141 / 8.930 | 1689.76 → 1386.65 | 868.2 → 865.9 |

The largest single steps at 100k were 18.67 → 13.46 ms and at 1M
20.72 → 12.29 ms. An earlier pass before the racing and landing changes had
worse spikes despite faster median times (23.60 → 27.35 ms at 1M). The
100k revised p99 varied from 8.91 to 11.45 ms. Investigate longer captures before claiming smooth pacing.
Earlier single scale checks at 100k with
16 and 32 bots gave 1.245 / 2.185 / 2.449 and 2.825 / 4.901 / 5.853 ms.
Both smaller groups moved and saw opponents. All 16 gates closed and opened.

64 real Blockhead brains in two teams on two decks exercise moving gates and
ordinary perception and movement. All 64 moved, saw an opponent and read
allies. 61 retained a memory and saw an opponent again. 62 showed nonzero
team terms. The counters alone cannot establish coordinated play. Relation
requests fell from 5,930,565 to 4,260,875 and evaluations from 1,956,562 to
974,773. Both performed 2,560 looks. Ground samples changed from 55,709 to
54,132 and arc checks from 17,797 to 17,583. Trajectories changed. The
minigame fixture waits between team assignment batches to respect the
ordinary rate limit. Two missing-hand notices are expected from the synthetic
model. The participants carry no equipment.

The existing limit is 64 full bots. No player or bot cap changed. Moving
toward 500 independent agents still needs work on scheduling and scale.
Most of the million bricks are static plates under the active decks. The
brick count includes the 64 bot pads added after session construction.
Load timing starts with the other bricks already in memory and ends at
session construction, before game setup, spawning and warmup. This excludes disk, downloads, the renderer and map selection.

### Offscreen rendering

Run `cargo run -p bri-render --example crowd_lighting` on the same adapter.
500 six-box actors share a model across five terraces with 200 lights,
1280 × 720 Unified Medium. Each frame waits for one submission. Timing
excludes fixture animation and readback. Values include the CPU-side update.

| Change | Submit p50 ms | Completed p50 / p95 / p99 ms before | After |
| --- | ---: | ---: | ---: |
| Stable | 0.228 → 0.105 | 0.518 / 0.882 / 1.131 | 0.338 / 0.565 / 0.646 |
| Colour | 0.742 → 0.118 | 2.189 / 3.080 / 3.220 | 0.311 / 0.513 / 0.676 |
| Pose | 0.694 → 0.226 | 2.029 / 2.657 / 2.806 | 1.552 / 2.090 / 2.259 |
| Pose and fade | 0.820 → 0.281 | 2.248 / 2.956 / 3.158 | 1.520 / 2.167 / 2.208 |

The stable ranges overlap. Last-frame SHA-256 values matched for each
case in all six runs and a final repeat on the integrated build. Changing colour retained seven shadow layers with
zero sun draws instead of six. Moving with 25 translucent draws reduced
sun draws from 1,428 to 81 for the same 102,780 shadow triangles.
Real avatars may have separate buffers. This measures an isolated renderer
workload. The agents and million bricks were measured separately.

### Racing

The host Add-On and track worlds were absent. A v0.4.8 guest cache supplied
the converted `speedkart-karts` vehicle pack. I read only its `vehicles.json`
(base `speedkart-karts:vehicle/speedkartvehicle`). The production code
knows no kart name, track layout or scoring rule. The
[Add-On guide](../modding/bot-objectives.md#drive-a-vehicle-to-a-place)
describes the new `drive` offer. It shares the ordinary control seat
requirements, driver and objective planner. Lookahead can retire short
passed legs only after checking hull clearance and the ground ahead.
A destination starts a fresh distance measurement on boarding. Fair
rediscovery preserves a live step's deadline and drops withdrawn offers.

The [mode fixture](../../crates/chaos/tests/bot_racing.rs) creates a
teamless bot through `add_bot`. It boards, stays on an unpowered grid
for eight seconds, then drives either a route around walls with two
bends or a straight over a raised brick ramp. Only the finish scores.
Both the synthetic test car and the base SpeedKart completed both routes.
Both lost all wheel contact above the eight-unit gap and regained contact
on the raised deck before the finish. Both braked short with a 42-unit
gap and with a second vehicle parked in the stopping area.
Reproduce with a local pack and no private files in the repo.

```powershell
$env:BRI_KART_VEHICLES = 'path\to\speedkart-karts\assets\vehicles.json'
cargo test -j 4 -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1
```

Early runs exposed boarding leases expiring at the grid, an observation
loop over humans alone, a raised bay in the low chassis's path, road
guidance through a fixture wall and steering back to passed corners.
A horizontal hull sweep mistook the ramp for a wall. A pitched chassis
could touch the landing before the centre of the vehicle. The new sweep
follows the slope and allows descending contact with the expected road.
A launch still depends on measured speed, a rising surface under the
projected tracks, a clear path and support with braking room. The arc
is an estimate. Actual movement, contact and gravity remain with physics.

This covers straight launches to level receiving decks. It cannot infer
a complicated track from a single win brick. Banked jumps, narrow landings,
multiple moving racers, bay selection, alternate paths, overtaking, flips
and actual mode registration and scoring need the host package and
separate verification. No claim of original-track parity.

### Regression checks

A base snapshot at `4fbacaaa5` passed four bot scenarios that first
failed together here. Traces showed a completed crawl followed by an
unrelated diversion, a driver cornering too close to a wall, repeated
trips under an elevated flag and a fast goal followed by an illegal
host reset. Keep the crawl and flight assertions. Let the host wait out
its normal reset cooldown while the test keeps watching every tick.
A search that waited at the start for a full route passed the capture
assertion but spent too long idle. A first cut stopped a stair too early.

A walking penalty for partial footholds made the roof test choose a
landing short of the far edge. That failed on three standalone runs.
Scanning farther for central support fixed the roof but led to repeated
falls on diagonal stairwell shortcuts. A walking exposure cost and a larger leap
penalty both failed to fix those falls. I removed both experiments.
The bot now reconsiders the route at the landing, with the original
takeoff and touchdown rules. The final traced run
recorded one capture for side zero and two for side one. No change to
either test.

Three client cases failed before the debris changes. A 513-piece section
stalled in clear air under collision pressure, an appearance waited for
retired material, and confirmed travel paused while another probe waited.
A first correction still kept stale floor witnesses. Rebuilding them for
active members fixed the landing case. The pressure test checks each
unsupported piece for continuous descent after staging, then checks the
whole section, work bounds and absence of hovering after 120 frames.

The scoped runs below, including the external kart tests, passed 1,252
test executions with 37 existing ignores. Counts by run were 656 simulation,
185 bot integrations, nine in the racing target (including three shared
harness tests), 84 client, 50 package runtime, 124 network and 144 renderer.
The 24 simulation, ten bot and three network ignores stayed at their default.
These counts include reused fixtures across binaries. Do not add the
overlapping counts in the earlier entry. Formatting, whitespace and the
listed warning-denied Clippy targets passed. This was a scoped run.

### Reproduction

Use the same dev profile as above. The race target and examples are
listed separately alongside their inputs.

```powershell
foreach ($crate in @('bri-client','bri-sim','bri-net','bri-package-runtime','bri-chaos','bri-render')) {
    cargo fmt --check -p $crate
    if ($LASTEXITCODE){exit $LASTEXITCODE}
}
cargo clippy -j 4 -p bri-client -p bri-sim -p bri-render -p bri-net -p bri-package-runtime `
    --all-targets -- -D warnings
cargo clippy -j 4 -p bri-chaos --example living_world --test bot_team --test bot_routes `
    --test bot_racing -- -D warnings
cargo test -j 4 --no-fail-fast -p bri-sim --lib --test map_movers --test nav_invalidation `
    --test prediction --test npc_profiles --test session --test brick_damage
cargo test -j 4 --no-fail-fast -p bri-chaos --test bot_work_counts --test bot_team `
    --test bot_knowledge --test bot_brain --test bot_perception --test bot_navigation_spike `
    --test bot_objective_rest --test bot_objectives --test bot_interactions `
    --test bot_physics_interactions --test bot_gauntlet --test bot_routes `
    --test bot_vehicle_routes --test bot_tactics --test bot_guard_offers --test bot_physical_objectives `
    --test bot_carryable_objectives -- --test-threads=3
cargo test -j 4 -p bri-client --lib -- brick_debris local_physics network:: app::render app::fx app::net_events map_movers
cargo test -j 4 -p bri-package-runtime --lib
cargo test -j 4 -p bri-net --lib --test replication --no-fail-fast
cargo test -j 4 -p bri-render --lib --no-fail-fast --test shadow_occluders `
    --test dynamic_lighting --test unified_lighting --test lighting_environment `
    --test point_light_cone --test brick_fx_instances --test distant_shadow_reach `
    --test clip_planes --test map_light_budget --test pcss_sun_shadows -- `
    --test-threads=1
git diff --check origin/main...HEAD
```

## Playtest handoff for Maxwell

1. In a multi-storey build, watch a patrol cross floors and two teams
   approach the same corridor. Shut a door, change a distant wall, then
   reopen the door. Look for lost movement, repeated turns and tracking a
   hidden player through a wall. Change teams and respawn mid-pursuit.
2. Break a large, multicolour supported assembly. While part is still in
   flight restore one source, walk into loose material, drop and raise the
   debris quality, and remove a support under resting pieces. Compare the
   host with a second client during a burst of edits. Check for hanging,
   missing or duplicated material, surprise launches and contact audio.
3. Watch a moving door and a roof in daylight and with lamps at night.
   Fade an object, switch lighting modes, then move and remove a wall.
   Look for old silhouettes or a bright flash on a shaded surface.
4. With the race mode installed, compare one human and one bot starting
   on the grid. Verify no early start, no score from passing a bend, and
   one win from the real finish. Watch a missed jump, a blocked landing
   and a round reset while a driver is mounted.
5. Capture actual map selection to playable input, repeat on the same map,
   and compare integrated frame pacing on identical hardware and settings.
   The five-second first load, three-second repeat and 240/120/60 fps
   hardware-tier aspirations remain unverified. Interactive acceptance,
   original-reference comparison, release packaging and merge remain open.
