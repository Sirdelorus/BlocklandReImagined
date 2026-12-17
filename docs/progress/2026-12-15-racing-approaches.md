# 2026-12-15 Vehicle approaches and sloped landings

**Two of 18 courses had a verified finish. Only Red Raceway had all
three rivals on the final straight.** Keep the private playable preview
limited to Red. The other courses are development tests. The
[original rotation](2026-12-15-speedkart-rotation.md) had one finish.

## What changed

The [driver](../../crates/sim/src/session/bots/interactions/ramp.rs)
uses axle spacing to recognize short inclines and sweeps the entire
vehicle for obstructions. It follows the connected receiving road back
to the descending flight path, then checks support, water and hull
clearance through braking. The search is bounded to 64 half-lengths.
A new drive objective can release an edge stop while a wheel is still
grounded if the driver verifies the crossing. Ordinary unmarked edges
still prompt a stop. No changes to vehicle physics or server defaults.

A blanket throttle increase carried a test vehicle over the edge with
a parked car on the landing. I dropped that change. Comparing absolute
heights also rejected a nose meeting an uphill road above the projected
centre. The driver now checks the plane at the point of contact and
excludes moving objects as landing surfaces.

The private host provides [directions](../modding/bot-objectives.md#drive-a-vehicle-to-a-place)
and optional lane offsets. No steering recordings or course identifiers
enter the driving algorithm. The finish pad alone does not describe a
route. Seven sets of directions changed since the original rotation,
so differences in progress cannot be attributed solely to the engine.

## Headless rotation

Each course used the supplied host rules on Slate, a stationary human
slot, three simultaneous drivers in bays 10 through 12, the 64-bot host
option for existing inhabitants, and the original five-minute race clock.
A finish requires the mode's winner in the driver seat, a matching finish
tick and all directions completed. Progress only advances while driving.
Numbers are the furthest direction reached, including the finish as the
last step. They measure neither distance nor score.

| Course | Round result | Piper | Riley | Sunny | Total |
| --- | --- | ---: | ---: | ---: | ---: |
| After Dark | Timeout | 37 | 37 | 37 | 52 |
| Cavern Cross | Piper 3:45.442 | 82 | 25 | 25 | 82 |
| Cliffside Cruise | Survival | 16 | 11 | 10 | 80 |
| Descent | Timeout | 29 | 29 | 29 | 96 |
| Eskimo Raceway | Timeout | 12 | 12 | 12 | 67 |
| Glacial Run | Timeout | 27 | 9 | 9 | 61 |
| Green Hills | Timeout | 47 | 47 | 47 | 92 |
| Harbor | Timeout | 37 | 37 | 37 | 84 |
| Hydro Plant | Survival | 16 | 13 | 4 | 82 |
| Lighthouse | Survival | 38 | 38 | 45 | 87 |
| Neolith Cross | Timeout | 54 | 21 | 18 | 70 |
| North Pole | Timeout | 35 | 26 | 26 | 89 |
| Red Raceway | Piper 2:54.208 | 91 | 89 | 90 | 91 |
| Sand Castle | Timeout | 31 | 44 | 31 | 108 |
| Sandstorm | Timeout | 26 | 26 | 26 | 73 |
| Sierra Castle | Timeout | 18 | 17 | 16 | 72 |
| Volcano | Timeout | 13 | 13 | 13 | 71 |
| Voyage | Timeout | 6 | 6 | 6 | 64 |

All three karts cleared the Red Raceway gap. Piper won at tick 23,753,
20,905 ticks after release at 120 Hz. No driver was on foot in the
4 Hz racing samples. On Cavern Cross all three cleared the first jump
on separate lines. Sunny briefly led by direction count. Only Piper
cleared the second jump and finished, 27,053 ticks after release.
Piper was on foot in 129 samples before remounting and completing
the course. The extracted kit reproduced her win at tick 29,905.
In a separate run with a narrower lane spread and more rollout, Riley
also crossed the second gap but the race timed out at 81/46/25.
The table keeps the original trial.

Thirteen rounds timed out. Three ended with a last survivor. Fourteen
of those 16 unfinished courses next requested a jump. That identifies
where to look, without assigning fault to the save. Next measure
available run-up and stopping room across linked jumps and turns,
and investigate stalled drivers repeatedly leaving and boarding.
Banked turns, inversions, automatic course discovery and competitive
racing across the rotation remain open. Maxwell owns human acceptance.

## Reproduction

Use the [same private inputs](2026-12-15-speedkart-rivals.md). Extract
the private driver kit outside a clean content folder. The kit stages a
copy and returns a failure for any unverified race. Omit the track flag
for all 18. The second content path below is the Red Raceway preview.

```powershell
python "$kit/audit.py" --content $cleanContent --track cavern-cross
$env:BRI_KART_VEHICLES = Join-Path $cleanContent 'speedkart-pack/speedkart-karts/assets/vehicles.json'
cargo test -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1
cargo test -p bri-chaos --test bot_interactions --test bot_vehicle_routes --test bot_physical_objectives --test bot_physics_interactions
cargo test -p bri-sim --lib
$env:BRI_SPEEDKART_CONTENT = $previewContent
cargo test -p bri-sim --test bot_probe race_drivers -- --ignored --test-threads=1
cargo clippy -p bri-sim -p bri-chaos --lib --test bot_racing --test bot_probe -- -D warnings
cargo fmt -p bri-sim -p bri-chaos -- --check
```

618 scoped checks passed with six existing ignores, separate from the
rotation. The Red host test covers launch, landing, rematch and a track
change. [Public tests](../../crates/chaos/tests/bot_racing.rs) challenge
a short ramp with an offset marker, sloped touchdown, a late objective,
an unreachable deck and a parked car in the actual lane. All 18 private
test configurations matched the staged host data. No pack, overlay,
route coordinates or telemetry files are included in Git.
