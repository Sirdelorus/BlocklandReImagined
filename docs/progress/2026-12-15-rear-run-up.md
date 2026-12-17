# 2026-12-15 Checking the road behind a failed launch

Follow-up to the [lip stall reproduction](2026-12-15-lip-stall-reproduction.md)
on PR #485. A failed flight does not prove that the runway is short.
The normal approach in the 20-unit test has enough road according to
the measured acceleration curve. The existing retreat still fails to
build the required speed there.

When a grounded driver lacks speed and has no viable flight, use the
same measured distance as entry-speed planning. Check support behind
the car along the launch axis for the missing distance, allowing one
body length for the final momentum check. Report `short-run-up` if that
road ends early. Unmeasured speeds and distances beyond the probe budget
stay unclassified. A viable flight still wins.

The braking horizon shrinks as the car stops. Preserve the last failed
flight on that approach so the planner can retire the exhausted attempt
even when the edge is out of view. A blocked landing or steering refusal
clears that evidence. Exploration previously reclaimed the abandoned car
after the planner gave up. It now respects the same bounded failure list.
A new leg or progress value can use the car again. Moving the car a body
length or changing the world revision also invalidates the old observation.

## Headless evidence

With `BRI_KART_VEHICLES` pointing at the private converted catalog, run
`cargo test -p bri-chaos --test bot_racing -- --include-ignored --test-threads=1`.
The lip fixtures use the standard test car. The suite also exercises the
converted kart.

- Starting 20 units from the lip, the driver stopped accelerating at the
  unsafe edge, rebuilt speed and finished the 16-unit gap mounted.
- On the 20-unit gap, both the 96-unit and 12-unit rear decks saw one
  stalled exit in 4,200 ticks. Neither car left the approach. Only the
  shorter deck produced `short-run-up`. Both drivers boarded again after
  the mode advanced their progress. The first reassignment fixture tried
  to address an empty seat and was corrected to update the bot directly.

This checks support along one line. It does not establish clearance for
a longer reverse maneuver. Keep the normal obstacle and edge checks.
The next step is to measure a safe retreat through traffic on a supported
approach. The private rotation and Cavern Cross were not rerun here.

All 19 racing tests passed. Also passed `cargo test -p bri-sim --lib`
(559 passed, five ignored), `cargo test -p bri-chaos --test bot_interactions --test bot_objectives --test bot_vehicle_routes`
(36 passed, one saved-world test ignored without `BRI_DRIVE_WORLD`),
`cargo clippy -p bri-sim -p bri-chaos --lib --test bot_racing -- -D warnings`,
changed-file rustfmt and `python tools/check_docs.py`.
