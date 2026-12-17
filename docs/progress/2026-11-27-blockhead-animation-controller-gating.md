# Blockhead animation controller gating

The avatar controller previously inferred a jump from upward velocity. That
made a short loss of run-surface contact on a ramp select `jump` even when the
motor had not accepted a jump. The motor now records accepted ordinary-jump
provenance separately from jet-flight history, and `RemoteController::jump_flight` carries that
signal inside the existing optional trailing `RemotePose::controller` record,
so remote avatars make the same choice without shifting positional fields. The native additive jump clip
is layered over the directional locomotion base; bodies whose jump clip is
not additive retain full-body jump selection. Ramp contact gaps keep the
horizontal gait clock moving, while footfall events remain grounded-only.

The crouch thread now reverses in place when crouch is re-pressed during
stand-up, instead of resetting to frame zero. The avatar samples crouch and
prone gating from the same simulation tick state as locomotion, not the
interpolated render pose, avoiding a false crouch transition at a landing.

Regression coverage was added for ramp contact loss, accepted additive jumps,
remote jump-history encoding, recrouching during stand-up, and crouched landing.
The old offscreen crouch capture was changed from expecting the legacy snap to
asserting a continuous in-place reversal; the Torque-quirks audit now labels
the snap as historical v20 behavior that this controller intentionally does
not reproduce. The repository archive was the source snapshot. Interactive playtesting is
still required to confirm the visible result on real ramps and Blockhead
models.

Validation attempted: checked the touched Rust call sites and protocol field
construction by source search. `cargo`, `rustc`, and `rustfmt` are not present
in this environment, so no Rust build, formatter, or test suite could be run.
