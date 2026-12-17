# 2026-12-12 Distinct spawn points: v21's occupied-spot scans replace the random draws

Respawn waves could stack players on top of each other:
`Session::spawn_choice` and `Session::map_spawn` picked spawn candidates
uniformly at random *with replacement*, and those paths serve every mode and
map. A Speedkart playtest wave made it concrete — its 20 garage spawn bricks
are owned by the server account, so with `use_spawn_bricks` every player drew
from the same 20 and a simultaneous wave of 8 players collided on a brick
roughly four times in five (birthday problem) — but the fix is engine-wide:
every mode that draws spawn bricks or map drop points benefits. v21 never did
this: `SimGroup::getBrickSpawnPoint` draws a start, walks forward for the
first brick no living player stands on, and only falls back to the map drop
points when nothing is eligible. The gap was engine-side, not Add-On policy —
v21's Speedkart carried no spawn override of its own — so the fix is a
faithful port of v21's scans into the engine, on branch
`sirdelorus/distinct-spawn-points`. BRI's two-branch structure is unchanged
(minigame bricks through the policy, the player's own bricks outside games,
map drop points last); only the selection mechanism inside each branch
changed.

## What v21 does (the ported semantics)

Verified verbatim against
`.research/reference/source code/v21/server/scripts/` during the analysis:

- `allGameScripts.cs:20834` `SimGroup::getBrickSpawnPoint` — random start
  index, forward wrap-around scan, first `!isBlocked()` brick wins; every
  brick blocked keeps the *last one scanned*; no spawn bricks at all falls
  through to `pickSpawnPoint()`.
- `allGameScripts.cs:17574` `fxDTSBrick::isBlocked` — a box search is only
  the broad phase; the binding test is the horizontal distance from the
  brick's centre to each player's feet against the player's spawn radius,
  with the vertical axis zeroed.
- `allGameScripts.cs:18306` `fireRelayUp` — proves `initContainerBoxSearch`
  takes *full* world-unit sizes (it passes `size = extent − 0.1` offset by
  `%sizeZ/2`), so v21's box `(brickSizeX/2, brickSizeY/2, brickSizeZ/5)` is
  the brick's exact world AABB, not twice it. The broad phase therefore
  cannot produce false negatives here, and the port skips it: the distance
  check alone decides (documented in the code).
- `allGameScripts.cs:23285` `MiniGameSO::pickSpawnPoint` — the map-drop
  retry: up to 1000 draws, uniform-disc jitter within the radius, a down ray
  for the floor, then a `containerBoxClear` box-clear test whose mask drops
  static geometry.
- `containerBoxClear`'s half-extents `(0.6, 0.6, 1.3)` at 1.6 above the
  drawn spot are a player-sized clearance volume (the v21 player datablock is
  1.25 × 1.25 × 2.65), not the spawn brick's.
- `game.cs:765` `spawnPlayer` deletes the old `Player` object *before*
  picking the new point, so a respawning player never blocks their own scan.
- `game.cs:771` `spawnPlayer` deletes the dead player's `Player` object and
  only then calls `getSpawnPoint`, while `allGameScripts.cs:9801`
  `Player::RemoveBody` times deletion out at `$CorpseTimeoutValue` (5 s):
  until then the corpse **is still a `Player` carrying `PlayerObjectType`**,
  and neither `isBlocked` nor `pickSpawnPoint`'s `containerBoxClear` mask
  filters the dead — a corpse blocks its spot. (An earlier reading of this
  document claimed corpses lived on a separate mask and were not occupants;
  line 264's `CorpseObjectType` bit is only for `ClearEventObjects` sweeps.
  See the addendum.)

Units and axes map 1:1 (STUD 0.5, PLATE 0.2; v21 Z-up ↔ BRI Y-up, v21 X/Y
horizontal ↔ BRI X/Z).

## What changed

`crates/minigames/src/policy.rs` — extracted the eligibility filter out of
`pick_spawn` into `eligible_spawn_bricks`: the same gates (in a game,
`use_spawn_bricks`, the owner rule), the same sort + dedup, the same capacity
error — just the candidate list without the choice. `pick_spawn` now delegates
to it; its behaviour is byte-identical, and the existing policy tests pass
untouched. The host reads the list and does the occupancy scan itself,
because only the host knows where the players stand.

`crates/sim/src/session/combat.rs` —

- `first_open_spawn(count, word, blocked)` (free function): v21's draw-a-start
  and walk-forward-wrap-around, shared by both scans.
- `spawn_brick_blocked(owner, id)` — the `isBlocked` port, strengthened by
  the second addendum: peers other than the respawning owner count as
  occupants while they live **or while their corpse still lies**
  (`combat.alive || !combat.corpse_cleared`; bots are peers either way — the
  addendum explains why the corpse half is there), and a brick is taken
  when such a peer's body overlaps the brick's world footprint — the brick
  box from `Simulation::brick_box` grown horizontally by `width / 2`. v21's
  original radius (`width × 0.375`, matching its
  `(boundingBox[0] / 8) * 0.75`) was narrower than the body itself; the
  second addendum explains the change. Only the horizontal component counts,
  as v21 zeroes Z.
- `drop_point_blocked(owner, point)` — the `containerBoxClear` port: the
  clearance box centred at `point + Y × 1.6` with half-extents
  `(0.6, 1.3, 0.6)` must not strictly overlap the player box
  `(width/2, stand_height/2, width/2)` centred at the feet plus half the
  stand height. The same occupant rule applies: v21's mask there is the
  same `PlayerObjectType`, corpses that still lie block too.
- `spawn_choice` — both branches now scan instead of drawing blindly. The
  minigame branch takes `eligible_spawn_bricks` and scans; the own-bricks
  branch keeps its ungated structure (matching v21's ungated
  `%client.brickGroup` path) and scans the owner's bricks. When every
  eligible brick is taken, the fallback is the last one scanned,
  `(start + n − 1) % n` — v21's literal behaviour.
- `map_spawn(owner)` — scans the pre-resolved candidate points the same way;
  when every point is taken the fallback is the drawn start point, because
  v21's exhausted retry loop ends wherever it last looked, ≈ the point it
  picked. Signature gained `owner` for the exclusion; the second call site in
  `session/packages/game_hooks.rs` passes its in-scope owner.

Boundary, documented in the code: v21's retry mask also clears static
geometry, but BRI's load-time candidate pass (`crates/sim/src/spawn.rs`)
already ground-snaps and statically clears every drop point at map load, so
the runtime retry only avoids *players* — static geometry never moves
between loads. No loader extension and no radius threading was needed.

No content changes are needed for any mode — v21's Speedkart, where the
stacking was observed, carried no spawn override either.

## Tests

Five new tests in the `combat.rs` test module (planting real bricks via
`Command::Plant`, real minigames via `Command::MiniGame`, positions via
`Player::teleport`, which writes feet immediately):

- `spawn_scans_skip_bricks_a_living_player_stands_on` — four bricks, a guest
  standing on one; eight consecutive spawns never land on the occupied brick.
- `a_full_spawn_scan_keeps_the_last_brick_v21_looked_at` — two bricks, both
  occupied, zeroed seed: the scan starts at the second, wraps past both, and
  keeps the first — v21's last-scanned fallback.
- `a_minigame_spawn_scan_skips_occupied_eligible_bricks` — a guest in the
  host's game walks past the brick the host stands on.
- `map_drop_retry_avoids_occupied_points_and_ends_where_it_picked` — occupied
  drop points are skipped on every draw; with every point taken the spawn
  ends at the drawn start.
- `the_same_seed_picks_the_same_spawn` — determinism: same seed, same world,
  same spawn.

## Commands run and evidence

- `cargo test -p bri-minigames` — 42 passed (30 + 12), the existing
  `pick_spawn` tests included, unchanged.
- `cargo test -p bri-sim --lib` — 537 passed, 5 ignored (532 + the 5 new).
- `cargo test -p bri-sim --test bot_probe` — 7/7 passed with the v0.4.8
  bundle's content tree symlinked in as `content/`, including
  `speedkart_track_bots_audit` (bots racing the real Speedkart tracks
  through the spawn path). The symlink was removed afterwards; the worktree
  is back to the three modified files.
- Without that content the same target fails 7/7 — verified identical on the
  clean tree via `git stash` — a pre-existing gap: the worktree has no
  generated `content/`, `tools/gate-known-failures.toml` already lists
  `bri-sim/bot_probe` as a `ci_skip_target`, and the main checkout's own
  generated tree is missing `speedkart-pack/` entirely (stale generation).
- `python3 tools/check.py focused --crates bri-minigames,bri-sim` — fmt,
  clippy (`-D warnings`) and all test targets: see the follow-up note below.

## Failures and notes

- The first scoped-check run failed only on `bot_probe` (no content in the
  worktree). Confirmed pre-existing by stashing the change and re-running;
  resolved for evidence purposes by the bundle-content symlink described
  above, not by any code change.
- `first_open_spawn` initially landed inside `impl Session` and the call
  sites could not see it; moved out as a module-level free function.
- Test hygiene: `Session::command` rejects stale per-owner sequences, so the
  minigame test continues the host's sequence past its planted bricks.

## What is next

Playtest a full lobby respawn wave in game — headless verification only so
far; Speedkart is where the stacking was seen — then open the PR from the
fork. The branch is pushed and PR-ready; the PR waits until the playtest
confirms it works.

## Follow-up note

`python3 tools/check.py focused --crates bri-minigames,bri-sim` with the
bundle content symlinked in — all five steps green in 402 s: fmt for both
crates, clippy (`-D warnings`, all targets), the integration targets of the
five light crates (298 s, `bot_probe` 7/7 included), and the lib units of
the two heavy dependents the closure pulled in (`bri-chaos`, `bri-client`:
830 passed, 0 failed, 87 ignored).

## Addendum — in-game playtest found a corpse gap; fixed

The first in-game test (7 spawn bricks, 6 bots in a minigame plus the host)
still showed entities spawning under the same brick. Tracing every respawn
path confirmed they all converge on `Effect::Spawn` → `respawn()` → the
scan, applied sequentially, so the scan itself saw consistent state. The
gap was in *who counted as an occupant*:

- The port filtered on `combat.alive`, so a dead peer never blocked. v21
  has no such filter: `isBlocked` and `pickSpawnPoint`'s `containerBoxClear`
  both search `$TypeMasks::PlayerObjectType`, and a dead player's object
  keeps that mask until `Player::RemoveBody` deletes it at
  `$CorpseTimeoutValue` — five seconds, which BRI's `CORPSE_SECONDS = 5.0`
  matches (`hold_pending_body` placeholders are `corpse_cleared` from the
  start, so they stay excluded, as v21's not-yet-spawned clients are).
- With respawn delays around a second, every corpse was still lying when
  the next entity scanned: bricks under corpses read as free, and the
  respawner landed on the corpse. In v21 those bricks were blocked.

Fix: both scans count a peer as an occupant while `alive || !corpse_cleared`
— players and bots alike, corpses included. Owner exclusion is unchanged and
re-confirmed against `game.cs:771` (the respawning player's own object is
deleted before the point is picked). Held placeholders and timed-out/removed
corpses stay excluded.

Three new tests: `a_corpse_still_lying_blocks_its_spawn_brick`,
`a_cleared_corpse_frees_the_brick_it_lay_on` (in a minigame, so the guest's
eligibility matches the real flow), and
`a_corpse_still_lying_blocks_a_map_drop_point`.

Verification: `cargo test -p bri-sim --lib` — 540 passed, 0 failed (537 +
the 3 new). `python3 tools/check.py focused --crates bri-sim` — fmt and
clippy green; the only failure is `bot_probe`, confirmed pre-existing by
stashing the change and re-running on the clean tree: this branch's
generated `content/` is stale (its `player_fluidity` Add-On uses
`on_climb_end`, a field this branch's schema does not know), and
`tools/gate-known-failures.toml` already lists `bri-sim/bot_probe` as a
`ci_skip_target`.

What the fix does *not* change, and why it is still v21: the scans are
snapshots of current positions. An entity that walks ~0.47 world units (≈1
stud, the spawn radius — *superseded by the next addendum*) away from a
brick's centre frees it for the next scan — v21 behaves identically when a
player respawns after an earlier one has moved off. Bot respawn stagger (0.3–1.75 s, seeded per bot) plus bots
that can stroll immediately after spawning (`next_wander` starts at 0)
makes that leakier for bot waves than for human ones; a settle-after-spawn
is a bot-behaviour change, deliberately not part of this fix. Tethered
brick bots also still respawn straight at their own brick (`bot_spawn_choice`
home, v21 hole-bot style) and never reach the scan — by design, one bot per
brick.

## Addendum 2 — second playtest: side-by-side sharing; point radius → footprint

An even smaller in-game test (7 bricks, rules bots in the minigame plus the
host) still showed two bots occupying one spawn brick side by side while a
third brick sat free. This time the scan's *geometry* was the problem:

- v21's `isBlocked` measures the horizontal distance from the brick's
  centre to the player's feet against `(boundingBox[0] / 8) * 0.75`. With
  its 4× datablock bounding box that is three quarters of the player's
  half-width: 0.46875 world units for the standard 1.25-wide body — a disc
  *narrower than the body standing on the brick*. Two players side by side
  on one brick can each sit ~0.5u from its centre, both outside the disc;
  neither blocks, and the next scan reads the brick as free. The port was
  faithful to the letter (the radius is verbatim `width × 0.375`) — for this
  use case the faithfulness is the bug.
- The playtest requirement is stronger than v21's literal algorithm:
  Speedkart races up to 20 players from garage spawn bricks, and two racers
  sharing one tile is a problem. The map drop-point path was already
  body-sized (`containerBoxClear` uses the player box); only the brick path
  used the thin point radius.

Fix: `spawn_brick_blocked` now takes a brick when any living or lying
peer's body overlaps the brick's world footprint — the brick box from
`Simulation::brick_box` (definition mesh, quarter-turn axes swapped) grown
horizontally by `tuning.width / 2`. Vertical stays ignored, as v21's
deciding check zeroes Z (its box search is only a loose broad phase), and
the rule adapts to brick size: a 2×2 tile is taken by any body within
1.125u of its centre, a wide platform by any body on it. Corpses, owner
exclusion, the random start draw and the last-scanned fallback are
unchanged. A reset or join wave spawns every member through
`Effect::Spawn` → `respawn()`, which picks the point and teleports within
the same call — members are scanned one after another in a single tick, so
each spawn sees where the previous one landed and distinct bricks hold as
long as bricks are available.

Two new tests: `a_body_leaning_off_the_brick_centre_still_takes_the_brick`
(a guest half a stud off centre — outside v21's 0.47 radius, on the tile —
and the host still spawns on the other brick) and
`a_corpse_leaning_off_the_brick_centre_still_takes_the_brick` (the same
arrangement, dead).

Verification: `cargo test -p bri-sim --lib` — 542 passed, 0 failed (540 +
the 2 new). The addendum-1 drift number moves with the rule: a body now has
to leave the brick's footprint (brick half-size + body half-width, 1.125u on
a 2×2 tile) before the next scan frees it, not 0.47u.

## Addendum 3 — third playtest: shuffled assignment at start/reset

A third in-game test (two rules bots added seconds apart, plus the host, with
free bricks left) still showed two entities at one spawn brick. Three scan-based
attempts (raw footprint, corpse occupancy, settle claim) each failed in-game,
so the approach changed to the one the user asked for: at minigame creation and
reset, assign every member a distinct spawn brick from a shuffled list, cycling
(re-shuffled) when there aren't enough bricks for everyone. This deviates from
v21's pure random draw, but the requirement is that start/reset waves give
everyone their own brick when bricks exist.

- On `Create` or `Reset`, `Session::assign_wave_spawns` gathers the game's
  members and eligible spawn bricks (same `eligible_spawn_bricks` filter the
  scan uses), Fisher-Yates-shuffles them with the engine's LCG, and stores
  `owner → brick` in `spawn_wave_assignments`. Each member gets a distinct
  brick; when the list is shorter than the member count, `i % len` cycles.
- `pick_spawn` consumes each owner's one-time assignment before falling
  through to the normal scan. Normal respawns (death, etc.) never consult it
  and keep the existing footprint scan. Assignments are set up after
  `minigames.execute()` collects the wave's effects but before
  `apply_minigame_effects()` applies them, so each `Effect::Spawn` →
  `respawn()` → `pick_spawn()` lands on its pre-assigned brick.
- Mid-game joins and bot adds after creation use the normal scan (they're not
  part of the initial wave), so the footprint rule keeps them distinct from
  members already landed.

Two new tests: `a_spawn_wave_gives_every_member_its_own_brick` (seven bricks,
seven members: create and same-tick reset waves each land everyone distinct)
and `a_spawn_wave_cycles_when_not_enough_bricks` (seven members on two bricks
all get spawned; nobody is left unspawned).

Verification: `cargo test -p bri-sim --lib` — 544 passed, 0 failed (542 +
the 2 new). `python3 tools/check.py focused --crates bri-sim` — fmt and
clippy green; the only failure is `bot_probe`, the known stale-`content/`
target already listed in `tools/gate-known-failures.toml`.
