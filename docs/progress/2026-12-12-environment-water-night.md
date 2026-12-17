# 2026-12-12 Environment picker water takes live light

On a flat map, the Environment water picker replaces the map's WaterBlocks
with two textured planes. Both picker pigment modes bypassed live lighting,
so lowering the sun and ambient did not darken ordinary picker water.
The existing native-WaterBlock test does not exercise these planes.

Use the corresponding lit multiply or lit overlay material for ordinary
picker water. This keeps the texture, tint, alpha blend and geometry. The
stock Lava preset keeps its existing unlit material; there are no changes
to native water, water height, or liquid behavior.

On Windows, an offscreen Vulkan check on AMD Radeon integrated graphics
used the installed Brick, White and Lava preset metadata with a neutral
white test texel, the same camera, and fixed noon/night light:

| Preset | Lighting | Before day/night | After day/night |
| --- | --- | --- | --- |
| Brick | Classic | 534 / 534 | 483 / 22 |
| Brick | Dynamic | 534 / 534 | 534 / 25 |
| White | Classic | 381 / 381 | 345 / 16 |
| White | Dynamic | 381 / 381 | 384 / 17 |
| Lava | Both | 765 / 765 | 765 / 765 |

Numbers are sums of the center pixel's RGB channels (0–765), not map averages.
The Windows software GPU hit an access violation before producing pixels;
the comparison above used hardware.

Targeted checks:
- `cargo test --locked -p bri-render --test lighting_environment picked_water_darkens_at_night_except_lava -- --exact`
- `cargo test --locked -p bri-render --test lighting_environment water_follows_the_live_day_night_environment -- --exact`
- `cargo test --locked -p bri-render --lib environment_planes::tests::planes_cover_the_plate_and_strip_cleanly -- --exact`

This proves the picker-rendering defect, not that a particular previously
reported map used it. Interactive acceptance: on a flat map keep the camera
fixed, turn off Day Cycle, and compare noon to midnight for Brick or White,
then check Map's own and Lava as controls. No interactive playtest or v21
lighting parity comparison was performed.
