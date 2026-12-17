# 2026-12-15 Lip stall reproduced, recorded and fixed

The [run-up pass](2026-12-15-vehicle-run-ups.md) left racers stalled at
Cavern Cross direction 25, the second gap: a driver braking on the
approach, slipping off the edge and sticking below it, or never completing
the direction. This pass reproduces that pattern headlessly in
`bot_racing`, records the `edge_stop`/`can_land` verdicts at the lip, and
fixes the interruption that produced it.

## What changed

- `can_land` now returns `(bool, &'static str)`: every refusal carries a
  short reason (`no-speed`, `no-touchdown`, `short-flight`, `off-line`,
  `out-of-window`, and the rest; `land` or `airborne` when admitted). The
  driver records the committed stop (`BotDriving::edge_stop`) and the lip
  verdict (`BotDriving::crossing`) as diagnostic evidence.
- The stall give-up no longer dismounts a driver still rolling toward a
  declared crossing (forward, faster than rest, not retreating). A verified
  crossing completes mounted; a crossing that cannot launch ends with the
  car at rest at the lip and the give-up following there. The car is never
  abandoned to the drop while moving. Physics, steering and scoring are
  unchanged; the existing retreat, stall clock and retry flow are unchanged.

## Reproduction and evidence

The two new `bot_racing` tests start the driver 20 units from the lip —
too close to launch — on the standard ramp course:

- Reachable gap (Ramp 16): before the fix the driver oscillated at the lip
  (edge stop, `no-touchdown` then `no-speed`), backed off, turned and
  re-ran, but the 720-tick give-up dismounted it one tick before the
  successful run-up; the unattended car rolled over the lip and the driver
  reboarded to finish at tick 3765. After the fix the driver stays mounted
  through the deferred give-up, the lip admits the crossing (`land`), and
  the race finishes at tick 1305. The test asserts the mounted run, the
  recorded edge stop, the recorded refusal and the admitted crossing.
- Unreachable gap (Ramp 20): before the fix the same give-up abandoned the
  moving car; it rolled past the lip, fell short and stuck on the arena
  floor under the receiving deck (z about -25, y about 0.5) — the recorded
  direction-25 failure. After the fix the car never crosses the lip: it
  rests at z about 4 on the ramp, the stalled leave is recorded at tick
  1057, and the car stays on the approach. The test asserts the car never
  enters the gap below deck level and that the driver gives up.

Commands run, all passing:

```powershell
cargo test -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1
cargo test -p bri-sim --lib
cargo test -p bri-chaos --test bot_interactions --test bot_objectives --test bot_vehicle_routes
cargo clippy -p bri-sim -p bri-chaos --lib --test bot_racing -- -D warnings
```

The racing suite needs `BRI_KART_VEHICLES` pointing at a converted
SpeedKart `vehicles.json`; this run used the catalog shipped in
`dist/BlocklandReImagined-2026-12-15-preview.speedkart-55f6da689-windows`
under `content/speedkart-pack/speedkart-karts/assets`. Results: 18 racing
tests passed including the two ignored external-kart tests, 559 `bri-sim`
lib tests, 24 `bot_interactions`, 12 `bot_objectives` (`bot_vehicle_routes`
ignored without its saved build). Changed files passed rustfmt in check
mode and warning-free Clippy.

## Limits and follow-up

- The Cavern Cross race itself is private; this reproduces the lip-stall
  pattern, not the map. The direction-25 race remains unverified headlessly.
- An unattended car (empty seat, idle controls) kept accelerating toward
  the lip after dismount (17.2 to 19.9 u/s on flat ground) — residual wheel
  spin driving the hull is suspected. The fix no longer abandons a moving
  car, so the stall does not depend on it, but the empty-vehicle behavior
  deserves its own check in `bri-vehicles`.
- A truly unreachable gap still cycles give-up and retry (three stalled
  leaves in 4200 ticks) without completing the direction. Detecting when
  too little road remains to regain speed, and checking traffic and
  continuous rear support before a longer run-up, stay recorded as open
  work in the run-up pass.