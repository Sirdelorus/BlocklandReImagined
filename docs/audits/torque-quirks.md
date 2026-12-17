# Torque and Blockland v20 player quirks

Audit date: 2026-09-27. The question is which Torque Game Engine (TGE 1.x)
player behaviours shaped how v20 feels, how each one works, whether this engine
has it, and whether it can be recreated faithfully.

## Evidence

- **TGE 1.x source.** `.research/openmbu-reference/mbg-player.cc` is the Marble
  Blast Gold `player.cc`, which is stock TGE 1.x. It covers `updateMove`,
  `updatePos`, `findContact`, `canJump`, `setActionThread`,
  `updateActionThread` and `pickActionAnimation`.
- **Blockland's own changes.** These come from a read-only `objdump` disassembly
  of `E:\...\Blockland v20\blocklandv20.exe`. Addresses below are image virtual
  addresses. Nothing was run, patched or copied into the repository.
  - `Player` vtable: 0x7335f4
  - `setActionThread`: 0x5a2e40 (slot 0x1dc)
  - `pickActionAnimation`: 0x5a2fe0 (slot 0x1e4)
  - `updateActionThread` tail: 0x5a6900
  - `canJump`: 0x5a2aa0
  - `updateMove`: crouch near 0x5ae2ea, jump near 0x5af765, jet near 0x5afb07
  - Action table: 0x775c20
- **Datablock values.** `PlayerStandardArmor` in
  `.research/v20-dso/server/scripts/allGameScripts-Vanilla.cs:8738`.
- **Sequence data.** The converted `m.dts` sequences in
  `content/avatar-rig-001/rig.json`.

Field meanings come from matching the disassembly against the TGE source. Where
a meaning is inferred, the entry says so.

### Key facts from the binary

- **Action table.** `root, run, back, side, crouchRun, crouchBack, crouchSide,
  fall, jump, standjump, land`. The table directions are run (0,1,0), back
  (0,-1,0) and side (-1,0,0). The crouch entries have zero direction.
- **No ground transforms.** None of the `m.dts` movement sequences carry a
  ground transform. So `getGroundInfo` falls back to the table: run, back and
  side get speed 1 with `velocityScale=false`, and the crouch clips get speed
  0. **Every locomotion clip plays at time scale 1**, and nothing is matched to
  movement speed.
- **Re-picked every frame.** `updateActionThread` still decrements
  `delayTicks` but no longer tests it. The move action is therefore re-picked
  every client frame, not every 4 ticks as in TGE.
- **Early return on the same action.** `setActionThread` returns early when
  the action index is unchanged. It does not compare the forward flag. A new
  action transitions over 0.25 s (0.15 s for jump actions) from position 0, or
  from position 1 when reversed.

## Quirks

Status key:
- **Has**: already matches v20.
- **Added**: implemented by this audit.
- **Partial**: we have something close, but not exact.
- **Missing**: not in our engine.
- **Routed**: owned by another thread and reported to it.

### 1. The humping bug: crouch pose thread re-entry snap. Partial; snap intentionally suppressed.

**Mechanism.** Blockland keeps a dedicated shape thread on the `crouch`
sequence (`Player+0x890`). Its rules:

- Starting to crouch, or holding crouch while the thread's time scale is not
  +1, calls `setSequence(crouch, 0)` and sets the time scale to +1 (0x5ae906).
  The body starts again from the standing frame and sinks over the 0.2 s
  clip.
- Releasing crouch only sets the time scale to -1 (0x5ae80c and 0x5ae894). The
  pose rises from wherever it currently is.
- When a reversed thread reaches position 0, `advanceTime` parks it on
  sequence 0, the empty root (0x5a6b10).
- Ghosts apply the same rules from the network crouch flag (0x5b2435).

So stock v20 pressing crouch again while the pose is still rising snaps the
body back to standing, then sinks it again. Tapping crouch pumps the hips. The
clip pitches the torso forward about 60 degrees and drops the Hip from 0.69 to
0.24, so the pumping reads as a hip thrust. This is now treated as a legacy
compatibility quirk, not a desirable controller behavior: the reconstructed
controller reverses the existing thread in place instead of reproducing the
standing-frame snap.

The Eye node is on the same clip (2.16 to 0.63), so the first-person view
dips and snaps along with the body.

Max described crouching, moving backwards, then tapping. Moving backwards
while crouched flips the action between `back` and `crouchBack` on every crouch
toggle, and each flip restarts that clip from frame 0 (see quirk 2). The two
restarts stack. Nothing in the binary makes the wobble continue with no input,
so I read "stuck" as describing the repeated tapping.

**Before this audit.** The avatar sampled `crouch` at its last frame whenever
the player was crouched. The camera eased the eye height exponentially. Both
snapped straight down and could not produce the snap back up.

**Now.** `crates/motor/src/crouch.rs` models the thread. The avatar samples
the crouch layer at the thread's position. The local first-person eye follows
the thread through the authored Eye keys. A player who is already crouched
when first seen starts fully crouched, as a new v20 thread does.

**Verification.**
- Unit tests are in `crates/motor/src/crouch.rs`.
- The capture test is `crates/client/tests/crouch_capture.rs`
  (`cargo test -p bri-client --test crouch_capture -- --ignored`). It poses
  the original rig and renders an offscreen sheet to
  `artifacts/torque-quirks/crouch-tap.png`. The sampled hip heights go to
  `crouch-tap-hip.tsv`. Its re-press assertion now checks a small continuous
  step in the crouch direction, followed by further sinking, rather than the
  old snap-to-standing.
- The earlier hip values below document the historical implementation, not
  the new behavior: sinking reached 0.2445, releasing for 0.1 s rose to 0.5434,
  and re-pressing jumped to 0.6660 before sinking again. The current regression
  is also covered by `recrouching_while_rising_reverses_without_a_pose_pop` in
  `crates/motor/src/crouch.rs`.

**Stand-up tail.** Releasing crouch while running had a second pop of its own:
the reversed thread parks on the root at position 0, and the hard cut exposed
the base gait mid-stride — the hip snapped down about 0.16 in one frame at the
end of the rise, which read as the sink replaying (the capture test is
`crates/client/tests/crouch_release_capture.rs`, `--ignored` for the content
variant; pre-existing on HEAD, not a regression of this branch). The overlay
layer now fades its weight across the clip's last 30% while the thread rises
(`CrouchThread::layer_weight`), handing the pose over continuously; sinking and
held poses stay fully weighted so pressing crouch is still immediate. The eye
follows `eye_fraction`, which is untouched, so the view rise keeps its speed.

The fade alone only spread the pop into a smooth multi-frame descent: the deeper
cause was the locomotion mode switch itself. Releasing crouch moves the base
clip from the crouch gait (`crouchrun`) to the run clip, and the action-change
path froze the current — deeply sunk — channels and blended back over 0.25 s
(`TRANSITION_TIME`). That frozen-crouch blend dragged the hip to ~0.47, below
the run clip's own floor (0.5156), right after the rise completed: the sink
replaying under the stand-up. Standing out of a crouch gait now skips the
frozen-pose transition entirely (`standing_out_of_crouch` in `avatar.rs`): the
stand-up overlay owns the body across the switch and its fade lands the pose on
the run clip directly. Measured trace after both fixes: rise 0.2445 → 0.6047
peak, then only the stride's own trough (~0.557) before the plateau — no dip
below the gait floor; the capture test gates any return of it.

### 2. Animation state flicker. Partial, routed to the diagonal walk thread.

**Mechanism.** Blockland's `pickActionAnimation` (0x5a2fe0):

- Root is chosen if the object-space velocity's full 3D length is below 0.4,
  including vertical speed.
- Otherwise it compares run, back and side using `vel . dir`. The starting
  maximum is 0.1, comparisons are strict, and the first match wins ties.
- Only side can play reversed. Exactly 45 degrees resolves to run or back,
  never side.
- The choice is made every frame. Any change of action restarts the new clip
  with a 0.25 s blend. Keeping the same action never restarts it, even when
  its reverse flag is stale.
- Near a boundary, noise in velocity flips the action frame to frame, and each
  flip restarts a clip. That is the v20 flicker.
- When the player is crouched, the chosen run, back or side maps to
  crouchRun, crouchBack or crouchSide.

**Ours at the original audit.** `locomotion()` in `avatar.rs` uses a per-axis 0.1 root threshold. It
restarts on any mode change, with no blend. It is owned by the diagonal walk
animation thread, and I sent them the details.

**Faithful?** Yes. It needs the 0.4 3D gate, the first-wins comparison order,
the reverse-only-for-side rule and a 0.25 s transition blend.

**2026-10-27 correction candidate.** The picker now lives in `sim::gait` and
already has the 0.4 gate and first-wins comparisons. Maxwell's diagonal-turn
playtest exposed repeated action restarts with both visible freezing and
zero-time footstep marker spam. A ten-second client regression reproduced 600
restarts. Looping ground direction changes within one posture now transfer
normalized progress and advance it that frame; an active ground blend finishes
without repeatedly resetting its start time. Host and client share the transfer.
This intentionally corrects the original restart/flicker quirk; it is not a claim
that v20 used phase continuity. Idle, airborne, non-looping and posture changes
retain their action starts. See
[the F correction handoff](../progress/2026-10-27-footstep-turning-f.md) for
validation and remaining playtest acceptance.

**2026-12-04 corrections.** Two playtest regressions after the animation-controller
patch integration were fixed before release:

- *Walk in the air.* The patch kept choosing the directional gait on every airborne
  frame, so an accepted jump played (and held) a walk cycle under the additive jump.
  v20's contact timer roots the body whenever contact is lost; only a ramp seam —
  brief contact loss with no jump impulse — keeps the gait. An accepted jump flight
  (`jump_flight` provenance) now poses the root stance for its whole duration, on
  the client and in the host's footstep pacing, with the additive jump composited
  over it; a real fall below -10 still plays `fall` — unless the body is
  crouched, in which case v20's dedicated crouch thread carries across the
  whole descent and the gait never switches to `fall`. A crouched body whose
  overlay thread already holds it sunk enters the stance clip at that held pose
  instead of re-entering at phase 0 — otherwise a fast fall (below -10) landed
  by replaying the non-looping begin-crouch sink under an already-sunk body,
  which read as a broken landing animation (`a_crouched_jump_holds_the_sunk_pose_instead_of_replaying_the_sink`,
  `a_crouch_pressed_in_a_fall_holds_its_sunk_pose_at_landing`).
- *The walk/strafe struggle.* Holding W+A while easing the view keeps the
  object-space velocity on the 45 degree run/side boundary, where real mouse
  steps swing the forward/side margin through zero many times a second — at full
  speed a single mouse step moves it by ~0.1–0.6 m/s, far past any tie band the
  picker could hold (a first attempt widening `PICK_TIE` to 0.01 measured against
  smooth synthetic yaw did not survive playtest; the band stays at v20's ulp-level
  1e-4). The fix is presentation-layer commit hysteresis in the client avatar:
  once a directional gait (run/back/side, or their crouch family) is playing, a
  switch commits only when the candidate's dominant object-space component beats
  the held one by 12% of horizontal speed — about four degrees past the diagonal
  at full run. Genuine direction changes sweep tens of degrees in a fraction of a
  second and still commit promptly; stopping (the picker's 0.4 root gate),
  posture changes and non-directional picks pass through untouched. The host's
  `Gaits` pacing is unchanged — it only paces footstep sounds bots hear.

### 3. Gates on the animation picker. Partial, routed.

- **Jetting forces root.** Flag `Player+0xa00` is set from move trigger 4 when
  `canJet` is set and energy is at least `minJetEnergy`. We have this.
- **Contact timer.** Contact means `mContactTimer < 2` ticks (TGE uses 30).
  Standing on a moving object also counts. Without contact, the root pose is
  used unless falling.
- **Falling** selects `fall`.
- **Water.** Coverage above 0.6, or above 0.01 without contact, forces root.
  Partial coverage while sinking faster than 0.1 also forces root.
- **First person.** For a controlling client in first person, side is replaced
  by run. Only that client ever sees it.
- **Held script animations.** A held script animation suppresses root and fall
  until movement cancels it. In `updateMove`, any movement input clears script
  actions and `land`. This is how emotes end when you move.

### 4. Jump rules. Added (except the 70 to 80 degree case; see below).

**Mechanism.** From TGE `updateMove` and `canJump`, and Blockland's `canJump`
at 0x5a2aa0:

- **Held jump rehops.** Jumping is level-triggered: it happens whenever
  trigger 2 is held and `canJump` passes. `jumpDelay = 3` ticks is set on each
  jump and counts down every tick, in the air too (corrected 2026-09-30:
  0x5AFAC3). A floor hit reopens the jump at once, so holding space hops on
  the first tick after landing.
- **Late jumps.** `mJumpSurfaceLastContact` must be below
  `JumpSkipContactsMax` (8). A jump is still allowed for 7 ticks (224 ms)
  after walking off a ledge.
- **Steep surfaces.** A surface is jumpable when its normal is within
  `jumpSurfaceAngle = 80` degrees of up, which is steeper than the 70 degree
  run surface. You can jump off slopes you cannot walk up.
- **Impulse.** The jump adds `jumpForce / mass = 12` along the surface
  normal's up component to the current velocity. When the move direction
  points away from the surface, it also adds `12 * dot` along the move. So
  jumping while running uphill carries the climb, and jumping downhill or off
  a steep face is weaker.
- **Fade at speed.** The impulse fades between upward speeds of 20 and 30
  (`minJumpSpeed` and `maxJumpSpeed`). There is no jump above 30.
- **Rising guard.** Blockland's `canJump` also refuses while rising faster
  than 3, unless the horizontal speed is above 4 (the getter's z is zeroed,
  0x5A2AC1; corrected 2026-09-30, see `docs/player-simulation.md`).

**Before this audit.** Jumps were edge-triggered, allowed only while
grounded, and set vertical speed to 12.

**Now.** `Player::step` finds jumpable contact with a 0.035 downward cast (TGE
`sTractionDistance` plus our skin), then applies all of the rules above.
Converted to 120 Hz: jumpDelay is 12 ticks and the late-jump window is 27
ticks.

`PlayerState` carries `jump: JumpState` (delay, ticks since contact, last
normal), so prediction replays exactly. It replaces `jump_held`. This needed
net `VERSION` 16, which Max approved on 2026-09-27.

**Verification.** `crates/sim/tests/player.rs` covers:
- A held rehop on the landing tick plus 12.
- A late jump 20 ticks after walking off a ledge.
- A 25 degree ramp jump that adds `7 sin a + 12 cos a` upward.
- The lintel test, which now releases jump after the first hop.

- A jump off a 69.7 degree face (the stock Pine Tree's cone is 69.57,
  just inside the 70 degree run angle): facing away it launches about 11
  u/s along the move, well past run speed; facing in it is a weak hop
  (`jumping_away_from_a_steep_face_launches_along_the_move`). Simulated on
  the converted pine cone itself, every face from tip to base gives the same
  +11.5 u/s launch.

### 5. Crouch jets. Added.

**Mechanism.** Near 0x5afbcf: while jetting and crouched, the thrust is the
body's horizontal forward axis times `2000 / mass` per second (for mass of 90
or more). There is no lift, no move direction and no falling boost, so
crouch-jetting is a flat forward dash that still falls. Standing jets
normalise the move vector plus 0.7 up, or thrust straight up with no move,
which matches what we already had.

**Now.** `Player::step` thrusts along the facing when crouched. This is covered
by `crouched_jets_push_flat_along_the_facing_without_lift`.

### 6. Crouch speeds. Has.

**Mechanism.** Crouched speed is the larger of `maxSideCrouchSpeed * |x|` and
`maxForward` or `maxBackwardCrouchSpeed * |y|`, times the player's scale
(0x5aed92). Blockland drops TGE's underwater speed branch here. We use the
same crouch speeds.

### 7. Standing up under a ceiling. Has (head collision thread).

**Mechanism.** Releasing crouch builds the standing box and tests it (0x5ae315
onward). The box is extended further when moving up or holding jump. It
stands only if the box is clear. Ours checks standing clearance. The ceiling
work belongs to the head collision thread.

### 8. Collision response jitter. Partial.

**Mechanism.** TGE `updatePos`:

- It backs off 0.01 / |v| from each hit.
- It removes velocity along the hit normal plus `sNormalElasticity = 0.01`, a
  tiny bounce.
- On the second hit it re-aims velocity along the crease between the two
  normals.
- After 5 failed retries it cancels the move and zeroes velocity. This is the
  "stuck in a corner" stop.

On a run surface, `updateMove` pushes 0.002 along the contact normal each tick
so the player can rest. The box also steps up to `maxStepHeight`.

**Ours.** Rapier's kinematic controller, with explicit velocity removal. It
behaves similarly without the elasticity bounce or the retry-failure stop.

**Faithful?** Only by replacing the controller with a TGE-style swept box. The
visible differences are small. I recommend not doing it before the playtest.

### 9. Air control and falling. Has.

Air control, the horizontal and vertical resistance caps, and the fall
animation below -10 were matched by the jets and air-control work
(`player.rs`, `air_control_direction`).

### 10. Ghost prediction of remote players. Different by design.

**Mechanism.** TGE client ghosts replay the last received move for up to 30
ticks (`sMaxPredictionTicks`), then warp over up to 3 ticks toward server
corrections. Remote players visibly overrun and rubber-band after a brief tap.

**Ours.** Remote players are interpolated behind server poses, with bounded
extrapolation. Recreating the overrun would take the ghost path for remote
players. It is a netcode trait, not a feel choice, so I recommend not
recreating it.

## Follow-up

- **Diagonal walk animation thread:** items 2 and 3. Sent through the
  coordinator.
