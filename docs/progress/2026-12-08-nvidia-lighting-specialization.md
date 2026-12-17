# 2026-12-08 World-pass specialization: NVIDIA-only lighting-mode pipelines

The branch's play-test report was "slower than the v0.4.7 tag". This round
bisects that report to the world pass, tries two fixes that measure worse,
and ships the third: per-lighting-mode pipeline specialization gated on the
adapter vendor. Commit `93d979433`, on top of `dc1029966`.

## The regression and the bisect

The far-page round (`2026-12-08-shadow-far-perf.md`) fixed the receiver-side
lookup the first comparison against v0.4.7 surfaced, but the world pass stayed
slow. A probe bisect harness (`lighting_probe` on City_Collab14, Intel ICD
pin, 24 frames per stop) put the regression at `64bd14449`. The mechanism the
final fix points at: every scene pipeline compiled all lighting modes'
branches at once, so each family carried the other modes' code and its
registers.

The verdict came from paired game captures on the RTX 5060 Laptop, max
settings, one map, 1536x960, all three runs within a few minutes of each
other:

| Build | GPU med | World pass | Frame med | fps |
|---|---|---|---|---|
| branch as-is (`dc1029966`) | 12.45 ms | 11.08 ms | 18.11 ms | 51.1 |
| v0.4.7 (`728520aaa`) | 9.53 ms | 7.95 ms | 16.67 ms | 60.0 |
| specialized (`93d979433`) | 9.12 ms | 7.93 ms | 16.75 ms | 59.0 |

The branch's whole delta was the world pass, and at 18.1 ms a frame it fell
under the 16.7 ms budget - the only one of the three that dropped frames.
The specialized build's world pass is back at v0.4.7's level and its total is
below v0.4.7's, with the run order (as-is first, spec last) working against
the spec build on thermal state.

## Two approaches that measured worse

- **Register-pressure edits** - hand-trimming live values in the shader to
  cut the compiled register count: reverted. The NVIDIA total went 10.25 ->
  13.21 ms. Driver codegen is a lottery; hand-editing that lottery lost.
- **One specialized file for everyone** - the `LIGHTING_MODE` override added
  to `scene.wgsl` itself, so every vendor compiled the specialized source.
  NVIDIA liked it, but Intel's compiler took the same constants
  catastrophically: 155-586 ms world passes on two iGPUs. Reverted; the
  single-file backup stash was dropped with the rest of this round's stashes.
- A lens experiment (`LENS_RAMP` gate + lens pipeline families) measured a
  regression too (Intel unified +1.3 ms, NVIDIA +0.35 ms) and is not
  shipping.

## What shipped

`scene.rs` now compiles two new copies - `scene_specialized.wgsl` and
`scene_original_specialized.wgsl` (the pristine sources plus an
`override LIGHTING_MODE:i32=-1` and the gated `lighting_mode()`) - only when
`adapter_info().vendor == 0x10DE`. Each mode (0 classic, 2 unified, 3
dynamic) gets its own pipeline family, the branches on `lighting_mode()` fold
to constants, and the other modes' code dies in DCE. Legacy mode 1
(Unified without highlights) normalizes to 2 where a view picks its family,
drawing as the shader's branches always did.

Every other vendor draws the pristine `scene.wgsl` / `scene_original.wgsl`,
which stay byte-identical to `dc1029966`: one shared modern set, the mode
read from the runtime uniform, the same compile workload the branch had.
The occlusion-mask pipelines use the pristine source for all vendors.
`the_scene_shaders_validate` parses all four files.

## The evidence

- The NVIDIA table above: the clean 3-way at max settings. (An earlier
  3-way ran the spec build in a taller window; the re-run settled it.)
- Intel iGPU (ICD pin, Mesa): steady state (frames 60-239 of a 240-frame
  capture) 14.51 ms against `dc1029966`'s 14.64 - no regression. The first
  ~60 frames are warm-up (the iGPU's ~48 s scene-pipeline compile), and the
  non-NVIDIA compile workload is unchanged, so `dc1029966` would pay the
  same warm-up. Summary averages across the warm-up are not a verdict;
  the steady-state medians are.
- Render tests on the Intel pin: `mirrors` 12/12, `persistent_scene` 23/23,
  `tint_mask`, `plasma_shell`, `modern_lighting`, `multiplicative_surface`
  pass. `unified_lighting` (PCSS edge) and `lighting_environment` (noon
  shade) fail identically at the `dc1029966` baseline - pre-existing, not
  from this change. `cargo check --tests`, `cargo fmt`: clean.

## Outcome and what is next

PR #463 merged as `487c3cd03` after the reporter confirmed on the laptop -
the max-settings 3-way above - and the full run on `f3356a5b7` (run
`48211739967`) ended with all seven jobs successful: `check`, `binaries`,
`linux-wheel`, and all four `test-linux` shards. The iGPU performance thread
is closed - the gating costs it nothing in steady state. Other cross-vendor
performance research (register pressure and friends) stays queued as a
separate PR. This record commit changes no code.
