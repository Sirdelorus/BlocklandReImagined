# 2026-12-10 Mantle seams merged from PR #286, Player_Fluidity imported

## What changed and why

PR #286 (`claude/mantle`, Max's ledge seams: `ledge_at`, `fits`,
`start_climb` with `on_climb_end`) sat open since Oct 22, conflicting with
main and never run in a game. Its functionality never landed another way.
The plan is a parkour-capable player whose first consumer is the 2015 V21
Add-On Player_Fluidity, ported onto Max's seams instead of its TorqueScript
hacks.

Branch `sirdelorus/mantle`, cut off main `28c50e2b0`, merged
`upstream/claude/mantle` (`0751a220a`; merge-base `4c5c6feab`, so ~6 weeks
of upstream churn). Six hundred fifteen added lines across 14 files.

## Conflict decisions

Upstream main is the base everywhere; Max's design is kept as designed.

- `crates/motor/src/player.rs` (2): `Posture` keeps main's `held_crouch`
  and `drive` beside Max's `mantle`; the `Drive` and `Mantle` structs and
  their `valid()` bounds sit side by side. The lean-less posture rebuild
  keeps all three fields. Max's step block (set back, rise, set down,
  `mantle_end`) landed after the ladder block untouched; `climb_velocity`
  still exists on main, so a mantle simply takes it over.
- `crates/net/src/protocol.rs`: main propagates `climbing` from the wire
  pose now; kept that, plus `held_crouch: false, drive: None`, and added
  Max's `mantle: None` — the wire `RemotePosture` carries no mantle.
- `crates/package-runtime/src/ops/player.rs`, `script.rs`,
  `sim/.../perform/player.rs`: main's `SetDrive` op/binding/perform kept
  before Max's `StartClimb` in each spot; the `World` trait keeps main's
  `map_region_at` before Max's `ledge`/`fits` defaults.
- `crates/sim/src/session.rs`: `Peer` keeps main's `taps` (double-tap)
  beside Max's `climbing_ledge`; the constructor auto-merged.
- `docs/modding/rules.md`: main's newer `volumes_at` ordering wording kept;
  Max's `ledge_at`/`fits`/`start_climb` table row and the "Ledges and
  climbing" section added after main's newest sections.
- Auto-merged and reviewed: `climb_hooks.rs` (new), `ledges.rs` (new),
  `packages.rs` mod + `deliver_climb_ends()` call, `content.rs`
  `on_climb_end` flag (its capability check in `script.rs` came through
  too), `ops/list.rs` `StartClimb = player`, `script_world.rs` `ledge`/
  `fits` impls (main's `raycast` signature unchanged since the merge-base),
  `protocol-changes/player-mantle.md`.

## Findings for the playtest

- The wire pose carries no mantle, so the client's predicted body does not
  mantle; it sees the climb through pose corrections. Max's "prediction
  climbs as the host does" holds only in that sense — watch for rubber-
  banding on a climb in playtest.
- A mantle and main's `drive` (combat roll) can both be set on one body;
  rules should not do both, but nothing refuses it.
- BRI has no hang state: `crate::climb` is volume-based ladders. Fluidity's
  hang-from-a-ledge needs either a new seam or rule-driven movement; that
  is the next design question.

## Player_Fluidity import

`bri-import-addon .research/Player_Fluidity.zip content/addons/player_fluidity`
(local content, gitignored): verdict *converted with gaps* — 6/7 datablocks
converted (the Fluidity Player item is "approximate": `canfluid`,
`canphysroll`, `minimpactspeed` have no native equivalent), `cube_col.dts`
converted, 4 postures' archetypes across, 8 unsupported (brick events, RTB
prefs), 48 behaviours needing port, 0 ported. Enabled via its `packages.json`
line (`addons/player_fluidity`, shared). The full TorqueScript mechanics
were read for the port: the 5 ms loop, twin-ray ledge search with grid snap,
hang state with mouse-look movement, wall jumps, SmartDrop, step-up, fall
mitigation.

## Commands and evidence

- `cargo check --workspace --all-targets` — clean (32.6 s).
- `cargo fmt --check` — clean.
- `cargo clippy -p bri-motor -p bri-net -p bri-package-runtime -p bri-sim
  --all-targets` — no errors, no warnings.
- `cargo test -p bri-motor -p bri-net -p bri-package-runtime -p bri-sim` —
  every suite `ok`, 0 failed (a handful ignored, the same as on main).
- The seams had no tests anywhere (PR #286 shipped none and was never run
  in a game), so `crates/sim/tests/climb_seams.rs` now drives the whole
  seam on a session with a ledge: `ledge_at` returns the wall's top edge
  with its normal towards the player, and none when the view turns away;
  `fits` sees room above the ledge and the solid under it; `start_climb`
  carries the body up so it stands on the ledge; `on_climb_end` is heard
  exactly once. All three pass (`cargo test -p bri-sim --test climb_seams`).

## What is next

1. Playtest the seams in a game before wiring anything onto them: the
   session test above proves the seams; a game proves the feel — the
   rubber-band question above first.
2. Design the Fluidity port on the seams: hang state (engine seam or
   rule-driven), look-driven climb by chained mantles, wall jump, descent,
   step-up, fall mitigation; RTB prefs become Add-On settings; the
   `onLedgeGrab`/`onLedgeMove` brick events map onto `on_climb_end` or the
   brick-event system.
3. Keep the port in local `content/` — engine changes, if any, go upstream
   as their own PR.