# Experimental bot objective declarations

An Add-On can describe a supported desired gameplay state through
`bot_objectives(p)`. The host's existing bounded planner combines ordinary
pickup, movement, boarding and driving actions. Your ordinary rules still
perform carriage, return, scoring and round completion. The query describes
what the rules accept. The planner owns the controls. This alpha API may change.

Bots must be actual MiniGame participants, alive, and have the `objective`
behavior enabled in their kind. The supplied Blockhead enables it. Immediate
combat can interrupt an approach. See [bot architecture](../architecture/bots.md)
for selection, evidence and control ownership, and [game rules](rules.md) for
package hooks, state, permissions and zones.

## Creator rules bots can plan with

Bots also plan from creator event rows, by what each output does. In a ball
game (the Ball goals recipe):

- A **Team Score** condition (`Team Score >= 5` on `winRound`) is a fact the
  planner can raise: a team's total is the sum of its members' scores, so
  `addTeamScore` and `addScore` count toward it.
- A delayed **`resetObject`** on the Object (the ball) is understood when the
  row's brick owner owns the ball's spawner: after the score, the ball is
  replaced by a new one. Bots treat the old ball vanishing as expected and
  take up the new one.
- Two sides may work the same ball. Claims on a loose body conflict only
  between teammates; an opponent contests it. The kind's `contest` numbers
  (`lead_seconds`, `max_lead`, `engage` in `bots.json`) say how a bot plays
  a body an opponent is working, and `objective_radius` how far it looks for
  objects.

An output the planner does not understand makes the plan unsupported (Explain
shows "no grounded objective plan"); it is never assumed to do nothing.

## Declare an existing pickup/return policy

These snippets extend an existing pickup/return policy; they are not a complete
Add-On. Merge these fields into your behavior file and retain its actual
`on_pickup`, `on_zone` and source-initialization callbacks:

```json
{
  "schema_version": 1,
  "script": "parcel.rhai",
  "bot_objectives": true,
  "on_pickup": true,
  "zones": [{"bricks": ["parcel:brick/desk"], "above": 0.4, "period_ms": 50}],
  "state": {
    "global": {"sources": {"default": {}, "persist": false}},
    "player": {
      "carrying": {"default": null, "persist": false},
      "returns": {"default": 0, "persist": false}
    }
  }
}
```

For example, ordinary source creation initializes `sources[brick-id].epoch`
to a nonnegative integer. Pickup records the exact source brick in `carrying`
and optionally mounts the declared image. A genuine return increments that
player's `returns`, clears carriage and restores the source. Those writes
belong in the real gameplay callbacks, never in this query:

```rhai
fn bot_objectives(p) {
    let me = player(p);
    if me == () || !me.bot || !me.alive || me.minigame == () { return []; }
    let sources = get("sources");
    let carried = get_player(p, "carrying");
    let destinations = [];
    for desk in bricks("parcel:brick/desk") {
        if desk.game == me.minigame {
            destinations.push(desk.id);
            if destinations.len() == 8 { break; }
        }
    }
    if destinations.is_empty() { return []; }
    let out = [];
    for home in bricks("parcel:brick/depot") {
        let key = `${home.id}`;
        if home.game != me.minigame || !(key in sources) { continue; }
        if carried != () && carried != 0 && carried != home.id { continue; }
        out.push(#{
            kind: "carry_return", id: `return:${home.id}`,
            source: #{kind: "brick", brick: home.id},
            item: "parcel:weapon/token",
            epoch: #{scope: "global", key: "sources", path: [key, "epoch"]},
            destinations: destinations,
            carriage: #{key: "carrying", worn: #{slot: 2, image: "parcel:image/token"}},
            completion: #{scope: "player", key: "returns", path: []}
        });
        if out.len() == 8 { break; }
    }
    out
}
```

Filter offers using the same eligibility as your real policy: teams, source
availability, game settings and return restrictions. This fragment assumes any
same-game desk accepts the parcel. It does not implement those callbacks or
grant their permissions. Items/images must be from the package or a declared
dependency; the live item and pickup source must match.

Your actual `on_pickup` return still determines native pickup: `()` permits the
usual inventory pickup, `"take"` consumes the item without inventory and starts
its spawner's respawn, and `false` declines native pickup. A callback that stores
worn carriage and removes its own source must avoid also granting an unintended
inventory copy. See the [pickup hook contract](rules.md).

## Work a place, or guard it

A team game's objective is often to stand at a place and hold a control until
the rules say it is done: a valve, a control panel, a capture point, a
terminal. Offer it as `work`; the side that does not progress it offers
`guard`. Nothing in the host knows what the place is.

```rhai
#{ kind: "work", id: "valve:primary",
   at: [x, y, z],            // where to stand (feet)
   radius: 1.5,              // how close counts as at it (0.25 to 16)
   command: #{ package: "your-id", name: "use", hold: true },
   seconds: 10.0,            // how long the rules need it held (0.1 to 600)
   open: #{ scope: "global", key: "valve_on", path: [] },   // optional
   completion: #{ scope: "player", key: "done", path: [] },
   claimants: 1,             // most bots working it at once (1 to 8)
   weight: 1.0 }             // the rules' priority (above 0, up to 100)
#{ kind: "guard", id: "valve:guard", at: [x, y, z], radius: 6.0,
   claimants: 2, weight: 1.0 }
```

The bot walks there by the ordinary routes (ladders and doors included),
then sends `command` as a player's key does: with `hold: true` the command
takes one `bool` and is sent `true` on arrival and `false` when the bot lets
go (it is released when it leaves, when a fight takes over, when the
offer ends or is done); with `hold: false` it takes no arguments and is sent
once. `package` is yours or a dependency's, and must declare the command
(not `admin`, not `tool_only`). `open`, when given, is a declared on/off
state (a `bool`, or an integer, nonzero is on): the offer is workable only
while it is on, and ends when it falls. `completion` is a declared counter
that must rise above its value when the bot started for the offer to count
as done; a job past 80% of `seconds` is not left for a fight. A hold that
moves nothing is given up on after `seconds` plus ten.

Bots choose among offers by `weight`, falling with the distance and, for
work, with `seconds`; a guard post is worth a quarter of work of the same
weight, and gives way to work offered since. At most `claimants` bots hold
an offer, so soldiers sharing an objective are spread over the offers
instead of crowding one; a bot that is refused takes the next offer or a
guard post. Give each offer an `id` unique to the query and stable across
calls. Offers count toward the same limit of eight as `carry_return`.

Guard offers are rediscovered on the same bounded, fair planning turns used
to find objectives. Removing a post, changing its declaration or filling its
claimant capacity releases that assignment; a guard does not wait for death or
an approach timeout to learn that its post is no longer available. A still-live
assignment remains useful while the bot fights threats around it.

## Drive a vehicle to a place

A mode can offer a destination to the driver of a particular wheeled
vehicle. Offer the next useful part of the road. A race with only a finish
line can use the bends in its road as guidance without making any of them
a scoring gate. The same declaration works for a delivery.

```rhai
fn bot_objectives(p) {
    if !get_player(p, "entered") { return []; }
    let car = get_player(p, "car");
    let road = get_player(p, "destination");
    [#{kind: "drive", id: "course", vehicle: car, at: road,
       completion: #{scope: "player", key: "progress"}}]
}
```

- Declare `bot_objectives: true` and the player state in the behaviour.
  Supply a live numeric vehicle ID and a finite destination in world
  coordinates. A mode that creates entrants can use `add_bot` in the
  MiniGame. Assign an actual car to each driver. `players()` lists humans,
  `bots()` lists bots and `player(id)` reads either.
- The driver approaches the control seat on foot. Normal boarding,
  permissions, seat occupancy and vehicle physics apply. Power the
  vehicle down during the countdown and restore power at the start.
  A driver may wait at the controls. Drivers can share the road.
- Use authoritative events or observations for progress. For example,
  track the vehicle's driver with `on_object`, verify the driver is
  in the race and observe their position along the course. A mounted
  passenger does not identify the driver. Publish the next destination
  and increment a monotonic player counter in the same update. A lap
  can wrap its road index while the counter keeps rising. At the finish,
  run the same rules for all entrants, increment progress and withdraw
  the offer. A point or an AI prediction never awards a win.
- For a continuous road, supply `exit` with the position of the following
  bend. It declares a direct drive to `at` and tells the driver which way
  the road continues. The driver can turn in early and carry speed through
  the bend. Use only on a clear stretch of road. Leave it out to let the
  driver find a path to a destination and brake on arrival. Each offer
  still needs its own observed progress before the next one takes over.
- Use optional `lookahead` for up to three more points in order **after**
  `exit`. The driver works back from the bends using the measured braking
  distances of this vehicle. A preview can slow the approach. It never
  skips a direction or earns progress. For example, use
  `at:[10,0,0], exit:[18,0,0], lookahead:[[18,0,10],[30,0,10]]`
  to show a pair of close turns before the driver reaches the first.
- When the leg from `at` to `exit` crosses a gap, set `next_launch` to
  that leg's takeoff. Set `launch` on the actual crossing offer once the
  mode observes progress. The preview helps the driver line up early and
  use extra throttle when behind the required pace. It cannot authorize
  crossing the edge. Both preview fields require an
  `exit`. See [drafting directions from a recording](drive-route.md).
- On these continuous stretches, the bot's existing surprise strength
  controls how much drivers vary. Faster cruisers brake earlier for bends.
  Others cruise more slowly and brake later. The variation is stable per
  bot and drops out on declared jumps. Zero strength gives the common
  pace. All drivers use the same handling limits for a given vehicle.
  Following distance and willingness to pass also vary with driving style.
  Drivers can pass slower moving vehicles on a clear, level straight with
  room for a supported lane change and a return before the next direction.
  The driver checks nearby traffic, dry ground and collision clearance.
  Passing is disabled on jump approaches.
- A blocked driver can back up when the rear is clear. If it abandons a
  stalled drive, the planner briefly excludes that same assignment. A
  new destination, takeoff, vehicle or progress can prompt a fresh attempt.
  Changing only the offer weight or advisory preview cannot reset a stall.
- For a straight jump, set `launch: [x, y, z]` at the actual lip. The
  approach can be an uphill ramp or a level road ending above a lower
  deck. The driver checks the incline across the wheelbase. For a level
  takeoff all three ground probes must agree that the road ends there.
  Wide roads can accommodate parallel drivers. The engine checks each
  driver's actual lane, including the projected sideways travel.
  A grounded driver still accelerating on the approach can count the
  remaining run-up using that vehicle's measured acceleration. The last
  chassis length requires enough actual speed to clear the gap. Traffic,
  steering and a blocked landing can still make the driver brake.
- Place `at` on the receiving road, with room to land and stop. A shallow
  incline can lead to that point. The driver follows connected ground
  back from `at` to the predicted landing and checks wheel support,
  liquid and full hull clearance. Keep the direction close enough to
  the landing to trace that road within 64 half-lengths of the vehicle.
  Give another direction after a bend. A single straight jump cannot
  describe a banked hairpin or an inverted loop.
- Advance the progress counter when handing off between consecutive
  jumps. A driver already braking for a drop can proceed while grounded
  if the next direction identifies a safe crossing. Give drivers a
  straight run-up. A last-minute turn can still leave too little speed.
  No objective supplies a launch speed, steering input, transform or force.

See [the headless race](../../crates/chaos/tests/bot_racing.rs) for
a small mode and [its raised course](../../crates/chaos/tests/support/ramp.rs)
for the geometry. A legacy finish brick by itself does not describe which
road, fork or gap a racer should take. Track authors own that information.

## What each binding means

| Field | Current meaning |
|---|---|
| `id` | Unique offer identity within one query result. |
| `source` | Exact live brick pickup, or `#{kind: "drop", drop: drop_id, spawner: brick_id}` for a live drop attributed to that spawner. New identities are not substituted. |
| `epoch` | Own declared global/player state plus optional map path identifying this source incarnation. Initialize it in real policy, retain it through pickup/drop, and change it when replacement should invalidate a journey. |
| `destinations` | Existing bricks matched by this package's declared zones in the bot's actual game. Their native overlap and zone callbacks determine entry; these are not arbitrary coordinates. |
| `carriage` | Own declared player key containing the exact source **spawner brick ID**. Null or integer zero means empty. Optional `worn` also requires the exact live image in slot **2 or 3**. |
| `completion` | Own declared global/player counter whose integer value must rise above the journey's original baseline. A missing map leaf means zero; a missing declared root/player state or invalid scalar is unavailable. |

Both counters must be nonnegative signed 64-bit integers. Epoch has no
missing-leaf fallback: its complete path must already exist. Keep epoch and
completion separate when replacement can happen without success. One binding
can serve both only if every such replacement truthfully means successful return.
Completion alone does not announce a round winner; your ordinary policy must
perform the canonical scoring/round operation.

The planner retains the completion baseline across pickup and replanning.
Actual carriage observes pickup even after the item disappears. Actor life,
game/round/team, source incarnation and source/zone edits invalidate assumptions.
A successful return can replace the source atomically: completion is checked
before rejecting that changed epoch. An already occupied destination can require
ordinary exit and reentry. Unknown or inaccessible offers produce bounded
failure/repair, not a simulated pickup or awarded score.

## Bounds and read-only rules

- At most **8 opted-in providers**, **8 total offers**, and **8 distinct
  destinations per offer**; a ninth unrelated opted-in provider also reaches
  the global provider cap. Returned offer IDs must not repeat.
- IDs are positive signed-64-bit-compatible integers. State keys are at most
  **64** lowercase ASCII letters/digits/underscores; text identifiers/path
  segments are nonempty, at most **128 UTF-8 bytes**, with no control characters.
  Counter paths have at most **4** segments; aggregate descriptor text is at most
  **8192 bytes**. Unknown kinds/fields and oversized arrays are rejected.
- Each query has a **20,000-operation** Rhai limit and charges the existing
  package/server work share even when rejected. Discovery uses the common fair
  objective turn and grounding/search limits. There is no per-bot query every tick.
- State/entity writes, operations and output are forbidden, including attempted
  writes caught by script code or followed by restoration. No query outcome is
  committed. Read-only does not make snapshot/state cloning free: these use
  existing package-store bounds and shared accounting, not the descriptor text
  cap. Keep queries and their state small. `bricks(kind)` returns at most
  **4096** bricks in native ID order; the query must filter their game/policy.
- Current shared search limits are **32 actions**, **256 nodes**, **12 steps**,
  **4096 candidate evaluations**, **128 facts**, **4096 model terms** and
  **65536 model-text bytes**. Grounding separately caps **128 targets** before
  expansion. Other providers consume the same budget; these are limits, not
  promises that every admitted offer yields a reachable plan.

Use Explain and bounded `objective.query` diagnostics to inspect selection and
rejection. Verified examples are the [unfamiliar-package tests](../../crates/chaos/tests/bot_carryable_objectives.rs)
and the [actual imported CTF journey](../../crates/chaos/tests/bot_carryable_ctf.rs).
The CTF [owner query](../../crates/addon-import/ports/gamemode_slayer_ctf/rules/ctf.rhai)
uses its own policy IDs; engine discovery has no CTF/content-name handler.

## A native physical-hold affordance

Physical-object delivery is separate from worn-item carriage. An image can
describe an existing native hold with this `bot` fragment:

```json
"bot": {
  "fire": "hold", "near": 2.5, "reach": 30,
  "manipulation": {"kind": "hold", "near": 2.5, "reach": 60, "force": 90000, "turn": true}
}
```

This matches the [Gravity Gun tool](../../packages/showcase/gravity-gun/content/assets/weapons.json)
and its [real hold/release policy](../../packages/showcase/gravity-gun/server/gravity.rhai).
The image must have command-backed mechanics, no projectile or melee, and
`fire: "hold"`; manipulation requires finite `0 < near < reach <= 2000` and
positive force. The descriptor must accurately match native acquisition,
maintenance and release. Declaration alone does not make an arbitrary script
tool work: live possession, permission, occupancy, reach, lift feasibility and
actual native grip are still checked. See [weapon commands](weapons.md)
and [the current pipeline limits](../audits/npc-pipeline-current.md).
