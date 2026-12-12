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
- `allGameScripts.cs:264` — corpses live on a separate collision mask, i.e.
  dead players are not occupants.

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
- `spawn_brick_blocked(owner, id)` — the `isBlocked` port: living peers other
  than the respawning owner count as occupants (bots are peers; `AIPlayer`
  inherits `Player` in Torque, and `combat.alive` excludes corpses exactly
  where v21's corpse mask does); the radius is `peer.player.tuning().width ×
  0.375` — 0.46875 at the default width 1.25, matching v21's
  `(boundingBox[0] / 8) * 0.75` with its 4× datablock bounding box — and only
  the horizontal component counts, as v21 zeroes Z.
- `drop_point_blocked(owner, point)` — the `containerBoxClear` port: the
  clearance box centred at `point + Y × 1.6` with half-extents
  `(0.6, 1.3, 0.6)` must not strictly overlap the player box
  `(width/2, stand_height/2, width/2)` centred at the feet plus half the
  stand height.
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
the runtime retry only avoids *living players* — static geometry never moves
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