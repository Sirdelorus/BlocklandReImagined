# 2026-12-07 Gameplay parity branch merge prep

Branch `bionic/gameplay-parity` → PR
[MaxHastings/BlocklandReImagined#462](https://github.com/MaxHastings/BlocklandReImagined/pull/462)
("Gameplay parity with Blockland V20/V21"). This entry records the branch's
validation state and the cleanup decisions taken while getting it
merge-ready. The animation-controller patch carried by the branch has its
own entry: [2026-11-27-blockhead-animation-controller-gating.md](2026-11-27-blockhead-animation-controller-gating.md).

## What changed and why

The branch carries the engine-side minigame/world-loading, vehicle, bot,
build-gating and audio parity work described in the PR, plus the Add-On-side
artifacts that work needed: the `bot_hole` import port in
`crates/addon-import/ports/`, the `bot_blockhead` and `brick_large_cubes`
staging entries in `packages/default-addons.json`, and the bundled
`brick_treasure_chest` rules package. Merge cleanup on the branch: retired
the porting-era `speedkart_rounds` test (b565e0a53) and deleted the two
debug probes whose own headers said to delete them after use (a36c7b99e).

## Decisions

- `speedkart_rounds` was a relic of SpeedKart's porting development: its
  assertions were welded to the gitignored Descent bay layout, CI skipped
  the target from the start (the content tree GitHub runners never have),
  and it went red when the pack layout drifted under it. Deleted together
  with its `ci_skip_target` entry, per that file's owner-removal rule; the
  gate flags skip entries matching no target. The powered-off steering
  regression guard it carried did not die with it: the headless test in
  the follow-up below pins that behaviour on synthetic content, which
  the CI runners can run.
- The `bot_hole` port and the `default-addons.json` entries follow patterns
  main already establishes (the `ports/` directory, hash-referenced import
  manifests). The proprietary Add-On content itself stays outside Git —
  `content/` and `.research/` are gitignored; the merged co-located
  `bot_hole`/`bot_shark` folders in the local content tree keep their
  package ids, so mode dependencies still resolve.
- Kept the lens/lamp/package probe binaries (`lamp_probe`, `lens_debug`,
  `lens_pixel`, `pkg_resolve`): they follow the repository's probe culture
  (main already carries `debris_probe`, `lighting_probe`, `soccer_probe`,
  ...). Removed only `descent_load_probe` and `decode_build`, which each
  labelled themselves temporary and had no references anywhere.
- The PR description was corrected to match the branch: it previously
  claimed "engine only" while carrying the port/staging/package work, and
  its Testing section still cited the deleted `speedkart_rounds` coverage.

## Commands run and evidence (2026-12-07)

- `cargo test -p bri-sim` — 1287 passed / 0 failed across 92 result lines
  (after the `speedkart_rounds` retirement).
- `cargo test -p bri-sim --test bot_probe` — 7/7 on the merged Add-On
  layout.
- `bri-addon-check` on the installed and staged `bot_hole`/`bot_shark`
  wrappers — all pass.
- `python3 tools/check_format.py` and `python3 tools/test_gate.py` — clean
  and OK.
- `cargo check -p bri-net -p bri-world` after the probe deletion — clean.
- `git merge-base --is-ancestor upstream/main HEAD` — the branch contains
  the latest main, so the gate's rebase precondition holds.
- PR #462 CI at the time of writing: `check` and `binaries` (both
  windows-latest), `linux-wheel` pass; the `test-linux` shards were still
  running. The full Windows `test` job is skipped on pull requests by its
  own `if:` and runs on the push to main.

## Failures and limits

- The treasure-chest regression test and the SpeedKart audits need the
  local gitignored `content/` tree; GitHub runners cannot run them, which
  is why `bot_probe` and `bri-vehicles/speedkart_pack` stay listed in
  `tools/gate-known-failures.toml` as CI-skipped targets.
- The Hole Bots port does not reproduce the Add-On's own
  `registerInputEvent`/`registerOutputEvent` calls: the engine registers
  the brick events natively and the ported rules declare the wrench
  outputs (recorded in `ports/bot_hole/port.json`).

## Follow-up (2026-12-08)

- `crates/sim/tests/vehicle_power.rs` (fd75820b0): a headless guard for
  the powered-off steering parity fix, replacing the one the retired
  `speedkart_rounds` test carried. A synthetic session boards the
  made-up test car; a script Add-On the test writes to a temp dir
  toggles its engine through the real `set_vehicle_power` operation;
  the driver's strafe-steering prefs go in as their client sends them;
  and the session steps their mounted moves. Powered off, full
  throttle moves the car nowhere while a held turn key still turns the
  wheels; powered back on, the same throttle drives it. Needs no
  gitignored content, so the CI runners execute it.
- The `SetVehiclePower` doc comment and the `rules.md` operations table
  still described the pre-fix behaviour (drivers could not accelerate,
  reverse *or strafe*); both now say what the engine does, in the same
  commit.
- Evidence: `cargo test -p bri-sim --test vehicle_power` passes, and
  mutation-checked — restoring the pre-fix strafe gate in
  `driver_controls` fails it with the wheels frozen (max steer 0), so
  it pins the behaviour rather than merely passing. Clippy clean on
  `bri-sim --test vehicle_power` and `bri-package-runtime`;
  `check_format.py` (after `cargo fmt`) and `check_docs.py` clean. The
  full bri-sim suite re-runs on the branch's next CI push.

## Next

- Land PR #462 once its required CI checks are green. Main's history merges
  pull requests with merge commits, and the branch's 30 commits already
  follow the repository's commit style; a direct local push to main must go
  through `python tools/gate.py --push` per STATUS.md, while the GitHub-side
  merge is covered by the CI history check.
- No release cutting yet. Per-version notes (`docs/releases/`) and the
  release record follow at release time per `docs/release-builds.md`.
