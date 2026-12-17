# 2026-12-15 SpeedKart rivals on Red Raceway

The supplied host pack supersedes the missing-content limitation in
[the earlier driving pass](2026-12-15-living-world.md). The engine changes
apply to any declared road. The private LAN preview adds three entrants on
Red Raceway only. It stays outside Git with the copied pack and replays.

## Who owns what

- The mode reserves garage bays, activates the bay's selector from within
  reach, observes the actual driver and offers directions along 90 road
  points. Three approaches spread the karts across the jump. No scoring
  checkpoints were added. The mode includes its own entrants in the same
  race, elimination, finish and reset rules as people. The supplied finish
  checks the radius and fires the win pad for a mounted rider, with the
  mode's usual fallback. Its last-survivor result remains separate.
- The [driver](../../crates/sim/src/session/bots/interactions.rs) boards,
  waits for power and steers using ordinary controls. An optional
  [exit](../modding/bot-objectives.md#drive-a-vehicle-to-a-place) lets it
  anticipate the next bend. The existing per-bot seed and surprise strength
  trade faster straights against earlier braking. Equal equipment, launch
  checks, traction and collision rules remain in force. Style follows the
  session identity. The mode supplies no forces or steering inputs.
- A place action owns its progress fact. Skipping unrelated event chains
  keeps a new road leg from waiting on an irrelevant goal search. A drive
  only takes priority when it leads the package's ranked offers. Ordinary
  destinations still brake on arrival.

## Evidence and corrections

On the supplied Slate mission with 8,675 Red Raceway bricks, one idle LAN
host and the original kart definitions, the default grid repeated the
same 20,997-tick result at 120 Hz. The [race assertion](../../crates/sim/tests/bot_probe.rs)
requires three simultaneous powered-down starters, wheel contact lost over
the 16.5-unit gap and regained on the far deck by all three, the winning
driver still aboard after the full route, a matching finish tick, fresh
karts in round two, then removal of those entrants on Sandstorm with the
host retained. A survival win fails the assertion.

| Starting bays | Winner | Elapsed | Observations from 4 Hz samples |
| --- | --- | --- | --- |
| 10–12 | Piper | 2:54.975 | Riley took second around 2:48 and Sunny regained it around 2:50. All three reached the final straight. |
| 9–11 | Sunny | 2:52.533 | Sunny took the lead roughly five seconds in. |
| 11–13 | Piper | 2:55.142 | Riley held second down the last straight. |

Positions are estimates from completed sections and distance to the next
point. The mode awards only the winner. In the default run the last sample
before the win put Sunny about 71 units behind Piper and Riley about 114
back. Sampled peak speeds were 29.12 for Piper, 27.66 for Riley and 26.89
for Sunny in world units per second. These are races against each other
with a stationary host. Human difficulty and enjoyment remain open.

- A separate fault run invoked the mode's kart destruction on Riley eight
  seconds in. Riley stayed out, Piper won at the finish and all three
  boarded fresh karts for the rematch. The injection was removed before
  packaging. The clean preview kept the original survival rule throughout.
- A grazing wheel ray against a plate riser produced a peak height of 48.81
  over a 0.2-unit step. Use the existing mount velocity fallback when the
  projected plane rate would amplify normal speed more than twofold.
  The failing entry phase peaked at 0.84 after correction. The vehicle
  regression sweeps 16 offsets and requires forward progress.
- A shorter ramp exposed excess approach speed with the supplied kart.
  Earlier braking leaves room to stop after landing. Both cars clear the
  eight-unit test gap and stop before a 42-unit gap or a blocked landing.
- A driver missed the rematch after a temporary boarding claim expired.
  Retrying every seat claim then broke repeated native vehicle entry twice.
  Limit the short retry to walking to a seat. The original repeated-entry
  test passed unchanged. A driver already trying a delivery can still
  switch methods.

## Reproduce

Use a separate content root with the supplied pack installed. The original
server script SHA-256 starts with `9de7357f9c63174a`, Red Raceway with
`c2be69cb0b42b6bd` and the kart definitions with `f36b3712a33fa997`.
Run the placement and announcement probes there. For the race use a copy
with the private host overlay installed. Its defaults reserve bays 10–12.
Rotating the host's `sk_grid` by one slot moves the whole grid. The 90
road points stay unchanged.

```powershell
$env:BRI_SPEEDKART_CONTENT = $cleanContent
cargo test -p bri-sim --test bot_probe all_tracks_place_every_brick -- --nocapture
cargo test -p bri-sim --test bot_probe nexttrack_announces_the_changer -- --nocapture
$env:BRI_SPEEDKART_CONTENT = $previewContent
cargo test -p bri-sim --test bot_probe race_drivers -- --ignored --nocapture
$env:BRI_KART_VEHICLES = Join-Path $cleanContent 'speedkart-pack/speedkart-karts/assets/vehicles.json'
cargo test -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1
cargo test -p bri-vehicles --lib --test speedkart_traction --test handling --test body_contacts --test impacts
cargo test -p bri-package-runtime --lib
cargo test -p bri-sim --lib
cargo test -p bri-chaos --test bot_interactions --test bot_vehicle_routes --test bot_objectives --test bot_physical_objectives --test bot_work_counts --test bot_search_objectives --test bot_carryable_objectives --test bot_objective_rest --test bot_physics_interactions
cargo clippy -p bri-package-runtime -p bri-sim -p bri-vehicles -p bri-chaos --lib --test bot_probe --test bot_racing --test speedkart_traction -- -D warnings
```

Local builds used four jobs and disabled dev debug info. The pack probes
ran from copies of the test executable built with `--no-run`. The scoped
run passed 772 tests with 11 existing ignores. This includes three explicit
pack probes, with the other probes filtered out.
Changed Rust files passed rustfmt and the diff passed whitespace checks.

All 18 saves placed every declared brick. This says nothing about whether
a course is completable. Load diagnostics included unsupported door event
rows, Slate fallbacks and missing hand mounts. Short garage path warnings
also appeared before boarding. Dedicated hosting, live network play,
crowded starts, banked jumps and other race routes remain unverified.
Next, Maxwell can contest the first corner and landing in a small LAN race,
watch a crash and rematch, then use `/nexttrack`. Check whether the pace,
line choices and space left for a human feel fair before expanding coverage.
