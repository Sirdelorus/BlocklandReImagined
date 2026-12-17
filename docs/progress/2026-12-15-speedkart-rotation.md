# 2026-12-15 SpeedKart rotation audit

**One verified finish, ten timeouts and seven last-survivor wins in the
final 18 races.** The [private preview](2026-12-15-speedkart-rivals.md)
enables rivals only on Red Raceway. The other 17 routes remain experimental.
A failure in these headless sessions can come from routing,
driving or the map. It does not establish that a human cannot finish.

## What ran

The supplied SpeedKart host, saves and kart definitions are the same inputs
recorded in the [Red Raceway handoff](2026-12-15-speedkart-rivals.md).
All 360 standard bay selectors resolved and all 18 finish coordinates
matched enabled win pads in the saves. The sessions ran on Slate at 120 Hz,
with a stationary LAN host and Piper, Riley and Sunny assigned bays 10–12.
Each session started from a clean race on one course. The private adapter
adds entrants and candidate road directions using
[drive objectives](../modding/bot-objectives.md#drive-a-vehicle-to-a-place).
The original countdown, power, elimination, five-minute clock and finish
rules apply. No player drove these trials.

The first run on each course used the default 16-bot host limit. Track
inhabitants consumed the slots on Green Hills, leaving no racer, and left
just one place on Descent and Sierra Castle. Across the initial 18, one
finished, six ended by survival, ten timed out and one had no entrants.
For the final rotation I used the existing 64-bot host setting in the
test process. Server defaults are unchanged. All three rivals drove
simultaneously on every course. Six candidate routes also got geometry
corrections (After Dark, Cavern Cross, Glacial Run, Hydro Plant, Neolith
Cross and Sand Castle). Comparing the two rotations cannot isolate engine
performance.

Only a mounted winner with complete progress and a matching finish tick
from the supplied mode counts. A last survivor wins the round under the
normal rules but fails the driving check. The figures below give the
highest number of directions passed by any driver, including the finish
as the final step. Distances differ between steps. These are not fractions
of track length or extra scoring gates.

| Course | Round ended by | Best progress | Next item to inspect |
| --- | --- | ---: | --- |
| After Dark | Timeout | 37/52 | Jump approach |
| Cavern Cross | Survival | 14/73 | Jump approach |
| Cliffside Cruise | Survival | 14/82 | Climb and turn |
| Descent | Timeout | 8/26 | Jump approach |
| Eskimo Raceway | Timeout | 12/67 | Jump approach |
| Glacial Run | Survival | 9/81 | Jump approach |
| Green Hills | Survival | 25/88 | Bend onto lower road |
| Harbor | Timeout | 37/84 | Jump approach |
| Hydro Plant | Survival | 5/36 | Jump approach |
| Lighthouse | Timeout | 38/87 | Jump approach |
| Neolith Cross | Survival | 21/70 | Jump approach |
| North Pole | Timeout | 35/89 | Jump approach |
| Red Raceway | Finish (Piper) | 91/91 | All three on final straight |
| Sand Castle | Timeout | 31/108 | Jump approach |
| Sandstorm | Timeout | 26/73 | Jump approach |
| Sierra Castle | Survival | 16/72 | Jump approach |
| Volcano | Timeout | 13/71 | Jump approach |
| Voyage | Timeout | 6/64 | Jump approach |

The last column identifies the next declared section after the furthest
advance. It does not assign a root cause. In 15 of the 17 unfinished
trials the next section included a jump. Some of those lines put a tight
turn immediately before a lip, target a short ramp or assume a level
landing where the road is sloped. On After Dark, moving the line clear
of a narrow post progressed from 14 to 37 directions. Red Raceway
repeated Piper's finish in 20,997 ticks (2:54.975).

## Flat ledges

An uphill-only takeoff check rejected flat ledges over lower decks.
[The driver](../../crates/sim/src/session/bots/interactions/ramp.rs)
now checks the level surface across the chassis, its actual end at the
declared lip and the height of the receiving road. It still tests the
flight, swept hull, landing support and stopping path. No extra force
or vehicle physics changes. The initial flat-ledge test still failed
when the driver required exact equality between ray slopes on a flat
convex face. It now treats slopes below one part in a thousand as level.

In a separate controlled comparison with identical corrected Hydro Plant
directions and host settings, the old driver stopped around Z = −232
before the lip at −235. With the fix, Piper had no wheel contact at tick
4,080, was back on the lower deck by tick 4,140 and passed the next
direction by tick 4,260. She stopped at the second drop. The bounded
comparison measured that one crossing only.

## Verification and next work

The private offline kit runs one isolated host per map, collects samples
at 4 Hz and checks the authoritative result. It uses the same setup as
[bot_probe](../../crates/sim/tests/bot_probe.rs) and stages a copy of
the supplied content. Run this from the checkout after extracting the kit
separately and pointing `$cleanContent` at the original content root.

```powershell
python "$kit/audit.py" --content $cleanContent
```

Append `--track hydro-plant` to isolate a course. The kit returns a
nonzero exit for any unverified finish. The local runs used copies of
the compiled probe with separate staged content per worker. Only the
engine, tests and notes go into Git.

```powershell
$env:BRI_KART_VEHICLES = Join-Path $cleanContent 'speedkart-pack/speedkart-karts/assets/vehicles.json'
cargo test -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1
cargo test -p bri-chaos --test bot_interactions --test bot_vehicle_routes --test bot_physical_objectives --test bot_physics_interactions
cargo test -p bri-sim --lib
cargo test -p bri-package-runtime --lib
cargo clippy -p bri-package-runtime -p bri-sim -p bri-chaos --lib --test bot_racing --test bot_probe -- -D warnings
```

664 scoped tests passed with six existing ignores. The private kit also
reproduced the Red Raceway result from a clean content copy.
The separate rotation still has 17 failed finish checks.
The synthetic car and converted kart
both crossed an eight-unit gap from a ramp and a level ledge, then
stopped before a 42-unit gap or a parked car on each kind of approach.
Next isolate short ramps and sloped receiving decks against measured
wheel contact before extending support. Human fun and networked races
remain unverified.
