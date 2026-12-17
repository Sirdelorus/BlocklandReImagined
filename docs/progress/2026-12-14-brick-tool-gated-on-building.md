# 2026-12-14 The brick tool stays away in building-disabled minigames, and the minigames' cancel_building takes effect

A playtest found that a player in a minigame with building disabled could still
pull out the brick building tool. v21's `updateEnableBuilding` sends
`SetBuildingDisabled` to every member and the client stows the brick bar; in
BRI the replicated flag reached the HUD but nothing gated the brick entry
paths, so the slot keys and the arrows still selected bricks inside the game.

The fix gates the entry paths on the flag: `HudModel::set_building_disabled`
stows a brick bar that is already out, mirroring v21's
`clientCmdSetBuildingDisabled`, and the slot-key and arrow entry paths refuse
while building is disabled. The stow paths stay reachable. Joining an
already-disabled game does not clear the cart: v21's `addMember` only sends
the flag, and the cart empties on a settings change only. A blanket
server-side `EquipTool` gate was rejected because the tool inventory is
shared by core tools and minigame weapons.

Researching the fix showed the gap it uncovered: the minigames crate emits
`cancel_building` and `unmount_paint` on its `ApplyEquipment` effect and the
sim dropped both behind a `..`. v21's `updateEnableBuilding` deletes the
member's ghost brick (`%player.tempBrick`), zeroes the hand's brick state and
reaches the client to empty the cart; `updateEnablePainting` unmounts a held
spray can whose mounted image's name contains "SprayCan". The sim now
consumes both. `cancel_building` clears the ghost mirror, zeroes the
`BrickHand` — which unmounts the brick image — and notifies the client with
the new `Notice::BuildingCancelled`, which empties its cart and deletes its
ghost. `unmount_paint` is a targeted unmount: v21 checks the datablock first,
so a tool or another player's brick in hand stays, and nothing is sent
because the client's paint bar stows on the replicated flag. The UI gained
`set_painting_disabled`, mirroring the brick bar: a paint box that is out
when painting turns off stows at once, as v21's
`clientCmdSetPaintingDisabled` does. One quirk of v21 was not copied: its
settings-change handler zeroes the dynamically-scoped `%client.inventory`,
which is the settings-changer's server cart only; BRI implements the intended
per-member semantics, so every member with `cancel_building` gets the
cart-clear notice.

The new notice is a wire change, so
`crates/net/protocol-changes/building-cancelled-notice.md` takes the next
protocol version.

Validation: `cargo test -p bri-ui` (270 lib tests and every integration
suite), `cargo test -p bri-client --lib` (849 tests), `cargo test -p
bri-sim -p bri-minigames` (every suite), `cargo clippy --workspace
--all-targets` and `cargo fmt --check` all pass, and
`python3 tools/check.py quick` is green. Two sim tests cover the toggles:
building off cleans the members' ghosts, brick images and carts and spares
players outside the game, and painting off unmounts only the held can. Two
test-draft failures along the way: the test pack carries no rocket launcher,
so the default loadout failed catalog validation and the tests now create
their games with an empty loadout, and a first ghost-check helper read a
field the replica does not carry, fixed to read `Session::vitals()`. The
reporter playtested `target/release/bri-client` built from this branch on
2026-12-14 and confirmed both fixes.

Next: gating the paint tool's own entry paths on `painting_disabled` is a
separate concern and is not part of this change; only the stow of an open
paint bar on the flag flip is. Nothing else is pending on this branch.
