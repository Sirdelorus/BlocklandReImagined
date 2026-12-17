# 2026-12-15 Vehicle run-ups and landing checks

The earlier [traffic pass](2026-12-15-driver-traffic.md) left all three
Cavern Cross racers at the second gap. I used the private rotating host
from the previous Windows handoff, the original track saves and normal
controls. No changes to vehicle physics, course scoring or player inputs.

## What changed

The driver can look half a second toward a previewed takeoff if that
line still passes within one chassis length of the current waypoint.
A lip behind the car no longer masks the following approach. When the
car falls behind the speed needed for the jump it can use the throttle
above its normal 80% limit. Steering, bends, traffic and brakes still
take priority.

At full stopping distance the kart may still have an uphill run ahead
of it. A grounded driver applying at least the measured throttle can
count the remaining acceleration only when the current speed meets the
vehicle's measured entry curve and the planned speed fits the road
limits. The driver checks the projected flight, wheels, clearance and
stopping space again each tick. In the final chassis length it must
already have enough speed. Unmarked edges keep the usual stop.

On After Dark the previous driver braked about 28 units before the
first lip. More throttle alone still failed the crossing check. With
the run-up accounted for, Piper was travelling at 26.8 at tick 12300,
had no wheel contact at 12360 and 12420 and was back on the receiving
deck at 12480. She reached direction 45 of 52. On Cavern Cross Riley
had no wheel contact over the second gap at 10140 and 10200 and was
back on the deck at 10320. Two drivers reached the final approach.

## Finish verification

The private host originally aimed off-centre toward raised studs in
the finish area. Both leaders stopped before the pad and timed out at
81/82. On a separate copy of the Add-On, I aligned the last two road
directions and the point beyond the pad with its centre. All 14,001
package inputs were compared. Those values in one behaviour file are
the only content changes. The map, finish radius and rule that awards
the win are unchanged. These private route edits stay outside Git.

Riley finished Cavern Cross in 29,794 ticks (4:08.283). Piper reached
81/82 and Sunny stalled at the second gap. In a separate two-rival run,
Piper finished Cavern Cross in 23,472 ticks (3:15.600) while Riley
stalled at 25/82. Piper finished Red Raceway
in 21,025 ticks (2:55.208). These are individual runs. The [PR results](https://github.com/MaxHastings/BlocklandReImagined/pull/485)
separate finishes from timeouts and last-survivor wins.

Each main trial used the normal host with the supplied converted
content, an idle human host, three rivals, the default 16-bot limit
and five minutes of racing. The private harness follows
[bot_probe](../../crates/sim/tests/bot_probe.rs). It sets up the field,
steps the simulation and observes a sample every 30 ticks. A pass
requires the winner in a driver seat at the mode's official finish
tick with the final direction complete. The initial staged route
export exceeded the 128 KiB behaviour limit when pretty printed.
Compact JSON fits within that limit (120,493 bytes).

To repeat in the private build, enable SpeedKart, start a game and use
`/kartbots 3` then `/settrack 9`. Leave space in the garage for the
rivals. Watch the second jump, the approach to the pad and the result.
On After Dark the next steep jump still stops the leader.

## Reproduction and limits

```powershell
$env:BRI_KART_VEHICLES = (Resolve-Path "$cleanContent/speedkart-pack/speedkart-karts/assets/vehicles.json").Path
cargo test --locked -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1
cargo test --locked -p bri-chaos --test bot_vehicle_routes --test bot_physical_objectives --test bot_interactions --test bot_physics_interactions
cargo test --locked -p bri-sim --lib
cargo clippy --locked -p bri-sim -p bri-chaos --lib --test bot_racing -- -D warnings
```

625 scoped passes, six existing ignores. Changed-file rustfmt, whitespace
and scoped Clippy passed. The slow-accelerating synthetic car cleared
24 units and the supplied kart cleared 28. Both stopped on the approach
when another car blocked the landing. Before this change the supplied
kart stopped about ten units before the same 28-unit gap. The synthetic
car check also passed without the private pack.

The acceleration curve is measured on flat ground. Steep climbs, short
approaches, lateral drift, traffic and recovery after a miss still matter.
In a separate exploratory sweep, some higher-powered test car variants
caught the edge or fell short at 28 units. A speed estimate cannot guarantee
a clean landing. Next, detect when too little road remains
to regain speed. Check for traffic and continuous rear support before
attempting a longer run-up. Compare repeat finishes across starting
positions. Human racing, multiplayer feel and source-game comparison
remain open.
