# Showcase Add-Ons

Add-Ons built only from what any Add-On maker gets: data, Rhai rules,
WebAssembly and WGSL shaders. The Gravity Gun and the Steel Ball are each one
co-located Add-On — a `content/` folder (the tool or the ball, and every
player's effects) beside a `server/` folder (the host rules), in one
`addon.json`-marked folder — the way [the modding guide](../../docs/modding/co-located-addons.md)
lays an Add-On out:

| Add-On | What it is |
|---|---|
| `gravity-gun` | the tool in your hand, the stock Printer by reference; its image runs the rule's commands on pressing and letting go of the trigger and on the mouse wheel; the beam from its muzzle, the grip glow, bubble, sparks, shockwave and sounds, drawn from the rule's public `beam` state; with the Ragdoll Add-On, a held corpse dangles from the limb the beam grabbed. Its host rule (`server/`): grab what you point at, drag and swing it, reel it with the wheel, drop or fling it (`physics` operations; the engine's `hold` does the moving) |
| `steel-ball` | the ball (a seatless `Ball` vehicle: in minigames only it punches through bricks, kills the players it hits and wrecks vehicles), placed from a vehicle spawn brick, three per player (`per_player`), and its bare-metal model and textures. Its host rule (`server/`): /clearballs puts a player's balls away |
| `ragdoll` | a dead Blockhead goes floppy instead of the death animation (`physics.local`, `avatar.pose`); other Add-Ons can grab and throw the body |

The Gravity Gun and the Steel Ball ship turned on in
`packages/default-addons.json`; the Ragdoll ships turned off
(`"enabled": false`), so a host turns it on in Add-Ons. The Ragdoll is only
on that player's screen and changes nothing in the game.

Read them alongside [the modding guide](../../docs/modding/README.md).
Generated files come from `tools/make_steel_ball_assets.py` (the ball's
model, steel and detail textures and vehicle entry),
`tools/make_showcase_icons.py` (the Gravity Gun's icon) and
`tools/make_showcase_sounds.py` (the sounds); each `content/client/main.wasm`
is built from the `main.wat` beside it
(`BRI_BLESS=1 cargo test -p bri-client-sandbox --test showcase`, and
`--test ragdoll` for the Ragdoll).

Tests: `cargo test -p bri-sim --test showcase`
(gameplay; `--test tether` for the engine's rope),
`cargo test -p bri-net --test showcase` (a second player sees a lift and drop),
`cargo test -p bri-client-sandbox --test showcase -- --include-ignored`
(the effects, rendered offscreen with a GPU).
