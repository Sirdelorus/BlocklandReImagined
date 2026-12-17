# 2026-12-15 NPC road planning and traffic

**Red Raceway remains the only recommended private race.** On the
[previous revision](2026-12-15-racing-approaches.md) Piper finished
Cavern Cross. In this pass all three stopped making progress at
direction 25 of 82. This is a driving regression. It also happened with
the original offers without the new preview fields. The result gives no
reason to conclude the map is broken.

## What changed

- Measured acceleration distances come from the existing vehicle handling
  runs. No extra physics runs are needed to measure them. The driver
  works back from up to four upcoming bends and can prepare for a declared
  takeoff on the next leg. Only the current crossing, verified against
  live surfaces, obstacles, support and braking room, can release an edge
  stop. Physics, steering authority and scoring are unchanged.
- Continuous road offers support following and overtaking on dry, level
  straights. Driving style affects pace, following distance and willingness
  to pass. The driver considers nearby vehicles, checks the shoulder and
  return, and keeps the ordinary rolling sweep. Probes are staggered across
  drivers. Cars alongside one another can converge without being classified
  as following each other.
- A stalled driver gets a checked retreat. Giving up briefly excludes the
  failed assignment from the shared planner. Priority changes cannot clear
  that failure. A changed destination or takeoff can. There is no persistent
  learning. Repeated attempts after a cooldown can still fail.
- [Author guide](../modding/bot-objectives.md#drive-a-vehicle-to-a-place)
  and [route tool](../modding/drive-route.md) describe optional directions
  and preparing a route from recorded positions. No automatic course
  discovery, recorded steering, game-specific branches or scoring gates.

## Evidence

The first pass at overtaking cleared a moving lead car but drifted 2.2
units across the return line. Looking through the merge and damping
sideways movement passed the same challenge, with both drivers mounted,
no vehicle contact and the body inside the road. A second challenge used
the same 12-unit gap twice. The car landed with a clear deck and stopped
before the edge with a car blocking the landing. The stalled-delivery
test verifies an unmounted interval and reconsideration of a changed route.

A preliminary private rotation with a short reversing limit recorded one
finish, 15 timeouts and two last-survivor wins in 18 races. The limit
trapped a driver on a tight bend and was removed. A later steering
experiment was excluded. No directions, lane coordinates or race rules
were tuned for this pass.

On the final driver the Red Raceway host probe with the existing private
overlay recorded Piper at 20,958 ticks after release. All three landed,
the rematch used fresh vehicles and the entrants left on the next track.
Supplying previews from the same route produced a finish at 20,985 ticks.
Cavern Cross timed out with and without the previews. One trial showed a
driver braking on the approach, slipping off the edge and getting stuck
below it. Linked slopes, traffic jams and recovery after missed jumps still
need work. Human competition and multiplayer feel remain unverified.

## Reproduction

Use the [same private inputs and host rules](2026-12-15-speedkart-rivals.md).
The optional preview adds up to three following points beyond the exit
and the next leg's marked takeoff when present. The rotation used the
same 18 sets of directions, bays 10 through 12, three active drivers, an
idle host, the test host's 64-bot setting and the original five minutes.
Only a mounted winner at the official finish with every direction complete
and the exact win tick counts. A last-survivor win fails the finish test.
The overlay, pack, saves and recordings remain private.

```powershell
cargo test --locked -p bri-package-runtime -p bri-sim --lib
cargo test --locked -p bri-chaos --test bot_racing -- --include-ignored
cargo test --locked -p bri-chaos --test bot_interactions --test bot_vehicle_routes --test bot_physical_objectives --test bot_physics_interactions --test bot_objectives --test bot_work_counts
cargo test --locked -p bri-sim --test bot_probe race_drivers -- --ignored --nocapture
cargo clippy --locked -p bri-package-runtime -p bri-sim -p bri-chaos --lib --test bot_racing --test bot_probe -- -D warnings
python -B -m unittest discover -s tools -p test_drive_route.py
python -B tools/check_docs.py
```

Set `BRI_KART_VEHICLES` to the original kart catalog and
`BRI_SPEEDKART_CONTENT` to the private Red Raceway content folder.
689 scoped Rust checks passed with six existing ignores, plus five Python
tests. Changed Rust files passed rustfmt. Review actual races separately
from these checks. The earlier Windows release folder is still pinned to
`9299ee403`.
