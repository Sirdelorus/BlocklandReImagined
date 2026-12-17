# content/base inventory — real names, attribution, duplicates

Audited 2026-12-14 on branch `content-restructure` (commit `4fbacaaa5` plus the uncommitted
reference-family extraction recorded in `docs/progress/2026-12-14-reference-family-extraction.md`).
Every file in `content/base/` is listed with the real Blockland name recorded in its pack manifest,
who references it, and whether a byte-identical copy already lives in a `content/addons/` folder.

## Why the file names are hashes

Almost every converted asset in `content/base/` is named `<sha256 of the converted file>.<ext>`.
This is a deliberate content-addressed scheme shared by the whole conversion/import pipeline:

- `weapons.json` resources keep the original path (`base/data/shapes/Hammer.dts`) beside the
  hashed `native_file` (`shapes/8abc52f0….glb`).
- `audio-pack-002/manifest.json` clips keep `id`/`sources[].virtual_path` beside the hashed `file`.
- `map-bundle-017/bundle.json` maps virtual paths (`v20/add-ons/map_bedroom/bedroom.dif`) to hashed
  `.interior.json`/`.terrain.json`/texture names.
- `maps-pass-008/manifest.json` records map each hashed output back to `Add-Ons/X.zip::file.ext`.

Renaming the files would not remove the hashes: every converter recreates them on regeneration, and
the same scheme is used inside the 55 Add-On folders (1,723 hashed files there, produced by the pinned
`addon-import`/`imported_addon` tooling). This report therefore **translates** the hashes using the
manifests instead of renaming anything. All 2,097 hashed files resolved to a real name or a provenance
label; **zero unmapped**.

## Method

- **Real names** — parsed from each pack's manifests (per-pack extractors plus a generic manifest
  walker). Sidecar/provenance copies (`.source.json`, `.source.dif`, `.source.bls`, `.source.txt`,
  world pictures) share the stem of the file they document and inherit its name.
- **refs** — filename-context mentions (`<hex>.<ext>` tokens) in `*.json`/`*.md`/`*.txt` under
  `content/`. References from a folder to its own byte-copy are not counted against the base file.
  `own-pack only` = the file appears solely in its own pack's manifest(s).
- **dup** — a byte-identical file (sha256 match) exists under `content/addons/`; the column lists up
  to two folder copies.
- **attribution** — family match on the normalized real name; otherwise by source path prefix.

### Attribution categories

| category | files | meaning |
|---|---:|---|
| `family` | 178 | Real name belongs to a reference Add-On family that already has a `content/addons/` folder. |
| `addon-no-folder` | 324 | Real name belongs to an `Add-Ons/…` source with **no** family folder yet. |
| `v20-vanilla` | 629 | From the v20 vanilla install (`base/…`, `recovered/…` sources). |
| `v20-derived` | 153 | Derived from v20 reference content (ids like `v20.…`, native copies, tutorial assets). |
| `bri-generated` | 708 | Baked/converted by our pipeline (e.g. lighting bakes) — no original Blockland file. |
| `bri-native` | 797 | Bri-original content with real names already (debris models, foley wavs, ui, docs). |
| `bri-derived` | 1 | Adapted from Bri-side inputs (e.g. weather-import). |
| `world-save` | 106 | Reference-install world saves (`.bls`), their pictures and provenance copies. |
| `orphan` | 7 | Provenance copy whose original name is not recorded anywhere in the pack. |
| **total** | **2903** | all files in `content/base/` |

## Per-pack summary

| pack | files | hashed | attribution mix |
|---|---:|---:|---|
| `audio-pack-002` | 116 | 112 | v20-derived 86, family 26, bri-native 4 |
| `avatar-pack-002` | 66 | 63 | addon-no-folder 53, v20-vanilla 10, bri-native 3 |
| `brick-materials-002` | 160 | 0 | bri-native 160 |
| `effects-pass-004` | 21 | 18 | v20-vanilla 16, bri-native 3, family 2 |
| `effects-runtime-pack-005` | 21 | 18 | v20-vanilla 16, bri-native 3, family 2 |
| `environments-001` | 110 | 109 | addon-no-folder 108, bri-native 1, v20-vanilla 1 |
| `events-pack-002` | 6 | 5 | addon-no-folder 2, family 2, v20-vanilla 1, bri-native 1 |
| `foliage-pack-003` | 3 | 2 | v20-derived 2, bri-native 1 |
| `item-presentation-pack-010` | 40 | 37 | v20-vanilla 37, bri-native 3 |
| `map-bundle-017` | 859 | 852 | bri-generated 708, addon-no-folder 67, v20-derived 43, v20-vanilla 39, bri-native 2 |
| `maps-pass-008` | 720 | 719 | v20-vanilla 488, family 146, addon-no-folder 85, bri-native 1 |
| `stock-catalog-004` | 3 | 0 | bri-native 3 |
| `tutorial-pack-003` | 17 | 15 | v20-derived 15, bri-native 2 |
| `ui-pack-005` | 590 | 0 | bri-native 590 |
| `vehicles-pack-012` | 1 | 0 | bri-native 1 |
| `weapon-debris-pack-004` | 7 | 0 | v20-derived 4, bri-native 3 |
| `weapons-pack-009` | 31 | 18 | v20-vanilla 18, bri-native 13 |
| `weather-pack-002` | 18 | 16 | addon-no-folder 9, v20-derived 3, v20-vanilla 3, bri-native 2, bri-derived 1 |
| `worlds-pass-006` | 114 | 113 | world-save 106, orphan 7, bri-native 1 |

## What in base belongs to an existing Add-On family

These are the move/dedup candidates: base files whose real name belongs to a family that already has
a folder. `dup` = a byte-identical copy already ships in the folder; `base-only` = the folder does not
contain that exact byte content (it may still be a shared native or a conversion sidecar — check the
per-file rows and refs before acting).

| family | folder | base files | already in folder | base-only |
|---|---|---:|---:|---:|
| Vehicle_Horse | `vehicle_horse` | 39 | 19 | 20 |
| Vehicle_Tank | `vehicle_tank` | 17 | 8 | 9 |
| Item_Sports | `item_sports` | 12 | 0 | 12 |
| Brick_Halloween | `brick_halloween` | 10 | 0 | 10 |
| Item_Skis | `item_skis` | 10 | 4 | 6 |
| Item_Key | `item_key` | 9 | 0 | 9 |
| Vehicle_Pirate_Cannon | `vehicle_pirate_cannon` | 9 | 4 | 5 |
| Projectile_Pong | `projectile_pong` | 7 | 2 | 5 |
| Weapon_Gun | `weapon_gun` | 7 | 0 | 7 |
| Weapon_Rocket_Launcher | `weapon_rocket_launcher` | 7 | 0 | 7 |
| Vehicle_Jeep | `vehicle_jeep` | 6 | 3 | 3 |
| Weapon_Bow | `weapon_bow` | 6 | 0 | 6 |
| Weapon_Spear | `weapon_spear` | 6 | 0 | 6 |
| brick_treasure_chest | `brick_treasure_chest` | 6 | 0 | 6 |
| Projectile_GravityRocket | `projectile_gravity_rocket` | 4 | 0 | 4 |
| Projectile_Radio_Wave | `projectile_radio_wave` | 4 | 2 | 2 |
| Weapon_Push_Broom | `weapon_push_broom` | 4 | 0 | 4 |
| Weapon_Sword | `weapon_sword` | 4 | 0 | 4 |
| Brick_Christmas_Tree | `brick_christmas_tree` | 2 | 0 | 2 |
| Projectile_Pinball | `projectile_pinball` | 2 | 0 | 2 |
| Vehicle_Ball | `vehicle_ball` | 2 | 1 | 1 |
| Vehicle_Magic_Carpet | `vehicle_magic_carpet` | 2 | 1 | 1 |
| Vehicle_Rowboat | `vehicle_rowboat` | 2 | 1 | 1 |
| Emote_Alarm | `emote_alarm` | 1 | 0 | 1 |

### Base-only rows per family (the actionable list)

<details><summary>Vehicle_Horse — 20 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/6b637ca781379a3bdae0045688e8a43c65dc6903d1440c622d587cfab7566d5e.wav` | v20/clip/add-ons/vehicle_horse/jumphorse.wav [Add-Ons/Vehicle_Horse/jumpHorse.wav] | own-pack only |
| `maps-pass-008/02362d55c8129a56b13d8d0ac88d6d964508d8f4d29bb307a3db432b6420fbf7.source.json` | Add-Ons/Vehicle_Horse/h_look.dsq (sidecar source.json) | — |
| `maps-pass-008/181beb79abaac097c0f0d7b5af9b7bbbc642f0abed72efd47001010b94b3ba4f.source.json` | Add-Ons/Vehicle_Horse/h_side.dsq (sidecar source.json) | — |
| `maps-pass-008/2d412ba4574fac7fc8098fbb82ad4ec89ab198adf980f0a74e246e8f0f77c9a5.source.json` | Add-Ons/Vehicle_Horse/horse.dts (sidecar source.json) | — |
| `maps-pass-008/3a1b7c6b958cd5a7f57697ba2f1b42bff60cb1d7c4317ecb2d11dc4dbdffbd8a.source.json` | Add-Ons/Vehicle_Horse/h_back.dsq (sidecar source.json) | — |
| `maps-pass-008/46e825116e5917641c028dec37ed119ec022c09c4b45da407a639c4ce2391a7e.source.json` | Add-Ons/Vehicle_Horse/h_rotcw.dsq (sidecar source.json) | — |
| `maps-pass-008/49bfb399b10ee911044bcc475fb34066d273d4cc5174a5cfaa98c5e62cdf7eec.source.json` | Add-Ons/Vehicle_Horse/h_shiftright.dsq (sidecar source.json) | — |
| `maps-pass-008/7de36d5bdc2ae5e605500dfee46130bd10946cf2305284f237a80b964b801fea.source.json` | Add-Ons/Vehicle_Horse/h_death1.dsq (sidecar source.json) | — |
| `maps-pass-008/8244f261f5cfd36f293e1394b38a3766638b957a42b17bee5be7be41be3c793d.source.json` | Add-Ons/Vehicle_Horse/h_plant.dsq (sidecar source.json) | — |
| `maps-pass-008/8af350dd43e7ede07908398ce5770435ed29488da33b4d97b7cd4aa05d6b79e0.source.json` | Add-Ons/Vehicle_Horse/h_shiftdown.dsq (sidecar source.json) | — |
| `maps-pass-008/9d7ccb680109b4c98dea1c3b9ae40fbf33293e119cd0dd44ceb8d60ad5bc1464.source.json` | Add-Ons/Vehicle_Horse/h_jump.dsq (sidecar source.json) | — |
| `maps-pass-008/ac88853e833a51796ed684222c9523bfcb9054b2e2ec0880100287f9d52695ad.source.json` | Add-Ons/Vehicle_Horse/h_shiftleft.dsq (sidecar source.json) | — |
| `maps-pass-008/b3524569394ff208eb53d8a4d6008cdd61cfbd8f1f951a4a1875b0eb1d8d229e.source.json` | Add-Ons/Vehicle_Horse/h_spearready.dsq (sidecar source.json) | — |
| `maps-pass-008/b52370c144ab71124dbafd74925628ce28d85ef537d0a3fd7997373f4899c99b.source.json` | Add-Ons/Vehicle_Horse/h_root.dsq (sidecar source.json) | — |
| `maps-pass-008/b6425254b0bcdd8d8de4655ed245ef8036a4323d4d0d192754deaded92307319.source.json` | Add-Ons/Vehicle_Horse/h_shiftup.dsq (sidecar source.json) | — |
| `maps-pass-008/cedae4d6c3465f6338ca32ee7911c91a1f3a0e4793bcfcadc38aaa9da9a51dbb.source.json` | Add-Ons/Vehicle_Horse/h_run.dsq (sidecar source.json) | — |
| `maps-pass-008/d1a67d984972a7e8e5d3befe0e6a18a96938731641fb2c025e8dbf231a20ee53.source.json` | Add-Ons/Vehicle_Horse/h_shiftto.dsq (sidecar source.json) | — |
| `maps-pass-008/d9194d1fed73147e803c0d772d5967778f8930de3333e7f7fec37adab38093fd.source.json` | Add-Ons/Vehicle_Horse/h_armattack.dsq (sidecar source.json) | — |
| `maps-pass-008/e6c523b045d17bce55a48e8d067b00996e2d98873fc6b1e2aa587f06f82a7a7e.source.json` | Add-Ons/Vehicle_Horse/h_shiftaway.dsq (sidecar source.json) | — |
| `maps-pass-008/fad18c54fa7beb2e5ff4cb0360b5cd9eb1e111d07ab0cd616ba32f1808eb6a0a.source.json` | Add-Ons/Vehicle_Horse/h_rotccw.dsq (sidecar source.json) | — |

</details>

<details><summary>Vehicle_Tank — 9 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/a97686d2c1ab4a2f20b59d9fcea23f8dd265fabe9021dbb8d779651defadf2c7.wav` | v20/clip/add-ons/vehicle_tank/shot.wav [Add-Ons/Vehicle_Tank/shot.wav] | own-pack only |
| `maps-pass-008/36d53163860647ba1ec59ac9f09ecc789ea0325337abe5ce881d08b62a0dc604.source.json` | Add-Ons/Vehicle_Tank/tank_turret.dts (sidecar source.json) | — |
| `maps-pass-008/550e5b98180d6ef1d7de2ed08ed3e701e729c06f2a1bd1b8cf7a207b986fce64.source.json` | Add-Ons/Vehicle_Tank/t_look.dsq (sidecar source.json) | — |
| `maps-pass-008/77a6bb669a8998e6232060b06f7023b8f2c41b631d7e4242ea0b5d5ed79d4e03.source.json` | Add-Ons/Vehicle_Tank/tankDebris.dts (sidecar source.json) | — |
| `maps-pass-008/881cd72fed0bd69f585a736ef863a196383d2c0c98dd9fa8e5061de1ff0fd4b0.source.json` | Add-Ons/Vehicle_Tank/tankbullet.dts (sidecar source.json) | — |
| `maps-pass-008/b18b844612b4c5c816a85b68759ea759a88e8d960ee17e1cd472ba4e82f5b1ab.source.json` | Add-Ons/Vehicle_Tank/t_root.dsq (sidecar source.json) | — |
| `maps-pass-008/c87e40fa49dd758197b407ca18d89618dbfe01100e66db9c1db4457685fd050b.source.json` | Add-Ons/Vehicle_Tank/emptywheel.dts (sidecar source.json) | — |
| `maps-pass-008/ded5d4af31c0977397cddd00065d921b550fd92c42a8215fa565bdb13cb2812f.source.json` | Add-Ons/Vehicle_Tank/tank.dts (sidecar source.json) | — |
| `maps-pass-008/f5ece2600df8854f3a3c0fbd71d5b6639adad6a8cf5b44843c56b54226e090fd.source.json` | Add-Ons/Vehicle_Tank/tank_turretDebris.dts (sidecar source.json) | — |

</details>

<details><summary>Item_Sports — 12 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/5dda869663e28cd26370caf242f0d24da7b22e8c88d0757a1cf60f6f908df338.wav` | v20/clip/add-ons/item_sports/ballbasketbounce.wav [Add-Ons/Item_Sports/ballBasketBounce.wav] | own-pack only |
| `audio-pack-002/clips/742a1208db4b74d975b21c799c4184e3c876b608e3e9617b950958b526dc09a7.wav` | v20/clip/add-ons/item_sports/ballsoccerbounce.wav [Add-Ons/Item_Sports/ballSoccerBounce.wav] | own-pack only |
| `audio-pack-002/clips/7a6ebcb46fe5e581ec2f8422e755013965c4b4fce2c988f83620fc9928d4b048.wav` | v20/clip/add-ons/item_sports/balldodgebounce.wav [Add-Ons/Item_Sports/ballDodgeBounce.wav] | own-pack only |
| `events-pack-002/9fc0c02b3412c8e37b2ed607534f955658687e3289beae3fb71f709c2270f7c4.source` | Add-Ons/Item_Sports/support.cs | own-pack only |
| `maps-pass-008/473908198191c1c8c94a189eb6e963f244d7595d5b4e4704517d98dc180e597f.glb` | Add-Ons/Item_Sports/basketball.dts | own-pack only |
| `maps-pass-008/473908198191c1c8c94a189eb6e963f244d7595d5b4e4704517d98dc180e597f.source.json` | Add-Ons/Item_Sports/basketball.dts (sidecar source.json) | — |
| `maps-pass-008/66992c661ec267eb4acdc9dbcb2325ca888d235fb81b52a57a3771bfe9183abe.glb` | Add-Ons/Item_Sports/dodgeball.dts | own-pack only |
| `maps-pass-008/66992c661ec267eb4acdc9dbcb2325ca888d235fb81b52a57a3771bfe9183abe.source.json` | Add-Ons/Item_Sports/dodgeball.dts (sidecar source.json) | — |
| `maps-pass-008/ca7c8faf433fe64c80cf2581d4af4355f735d1d2daa216c9fd741bfeab011b6b.glb` | Add-Ons/Item_Sports/soccerBall.dts | own-pack only |
| `maps-pass-008/ca7c8faf433fe64c80cf2581d4af4355f735d1d2daa216c9fd741bfeab011b6b.source.json` | Add-Ons/Item_Sports/soccerBall.dts (sidecar source.json) | — |
| `maps-pass-008/fb2c87684c3cc710ac12a63f9a40437f5b86b5cc04afe8cb7f09d028f2372cf1.glb` | Add-Ons/Item_Sports/football.dts | own-pack only |
| `maps-pass-008/fb2c87684c3cc710ac12a63f9a40437f5b86b5cc04afe8cb7f09d028f2372cf1.source.json` | Add-Ons/Item_Sports/football.dts (sidecar source.json) | — |

</details>

<details><summary>Brick_Halloween — 10 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/02d53afd8fbc78c775acc8af8b605f142d95a69c77b32977329b6efda9f1494c.brick.json` | Add-Ons/Brick_Halloween/pumpkin_base.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/02d53afd8fbc78c775acc8af8b605f142d95a69c77b32977329b6efda9f1494c.source.json` | Add-Ons/Brick_Halloween/pumpkin_base.blb (sidecar source.json) | — |
| `maps-pass-008/301b4ce41be5238efc9323d9c810c7c23ba73801f69fa5b181da234bc096d204.brick.json` | Add-Ons/Brick_Halloween/pumpkin_scared.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/301b4ce41be5238efc9323d9c810c7c23ba73801f69fa5b181da234bc096d204.source.json` | Add-Ons/Brick_Halloween/pumpkin_scared.blb (sidecar source.json) | — |
| `maps-pass-008/4a317f341730c8297e2d7cfbcf6ff1781ccfd83172f3de073c95463a5f87d7e9.brick.json` | Add-Ons/Brick_Halloween/pumpkin_ascii.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/4a317f341730c8297e2d7cfbcf6ff1781ccfd83172f3de073c95463a5f87d7e9.source.json` | Add-Ons/Brick_Halloween/pumpkin_ascii.blb (sidecar source.json) | — |
| `maps-pass-008/a33f696de055ab19370a967cf30c796e846833611fcace7bc681352f9be8268a.brick.json` | Add-Ons/Brick_Halloween/pumpkin_face.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/a33f696de055ab19370a967cf30c796e846833611fcace7bc681352f9be8268a.source.json` | Add-Ons/Brick_Halloween/pumpkin_face.blb (sidecar source.json) | — |
| `maps-pass-008/d091617f81437248591f28827fe93df6047deca744165868ae15b08049d05acf.brick.json` | Add-Ons/Brick_Halloween/gravestone.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/d091617f81437248591f28827fe93df6047deca744165868ae15b08049d05acf.source.json` | Add-Ons/Brick_Halloween/gravestone.blb (sidecar source.json) | — |

</details>

<details><summary>Item_Skis — 6 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/a55ad4d79a7be82355e729bd496e5e03fd10f4b9424a917b382d3b0028aa329b.wav` | v20/clip/base/data/sound/fastimpact.wav [Add-Ons/Item_Skis/impact1B.wav; base/data/sound/fastimpact.wav] | own-pack only |
| `audio-pack-002/clips/f30b58da86d90748d4b1235dbfe81a4ef1199d5ab2430be3105c4cc37415e930.wav` | v20/clip/base/data/sound/slowimpact.wav [Add-Ons/Item_Skis/impact1A.wav; base/data/sound/slowimpact.wav] | own-pack only |
| `maps-pass-008/09f9edd3699fcf42088d4835dff34a59860cb8a951cf6c0406ad774ec5106de4.source.json` | Add-Ons/Item_Skis/deathvehicle.dts (sidecar source.json) | — |
| `maps-pass-008/1f8f65720856096e54993b6916184263609457f798a6b29c2e9e910b2632cc66.source.json` | Add-Ons/Item_Skis/emptywheel.dts (sidecar source.json) | — |
| `maps-pass-008/1ffd65d8299f4985ade45d33393679c489ad2455b4a3c1f3881f698877760119.source.json` | Add-Ons/Item_Skis/skivehicle.dts (sidecar source.json) | — |
| `maps-pass-008/517dc92620fead86b2d583eedaef912a0a85b3990cd22778b648083d62714e7a.source.json` | Add-Ons/Item_Skis/ski.dts (sidecar source.json) | — |

</details>

<details><summary>Item_Key — 9 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `events-pack-002/46609a92c6cef0b741711105cf642eab0d5138e2477f566f2c3949b94232e514.source` | Add-Ons/Item_Key/server.cs | own-pack only |
| `maps-pass-008/6c1f1f247d020505ccb252d580dde4f80972da42dd877c1d85f61f54e529aec1.glb` | Add-Ons/Item_Key/keya.dts | own-pack only |
| `maps-pass-008/6c1f1f247d020505ccb252d580dde4f80972da42dd877c1d85f61f54e529aec1.source.json` | Add-Ons/Item_Key/keya.dts (sidecar source.json) | — |
| `maps-pass-008/7475db64a500b31cf6adac698ab8c7a7d7ea100f1b81dc3324f4374e3f5e7dae.glb` | Add-Ons/Item_Key/keyd.dts | own-pack only |
| `maps-pass-008/7475db64a500b31cf6adac698ab8c7a7d7ea100f1b81dc3324f4374e3f5e7dae.source.json` | Add-Ons/Item_Key/keyd.dts (sidecar source.json) | — |
| `maps-pass-008/d987df5e4df26ed4a7dd595b9112b9c61c2ce08f433fabdb80aa7d4d022d6231.glb` | Add-Ons/Item_Key/keyc.dts | own-pack only |
| `maps-pass-008/d987df5e4df26ed4a7dd595b9112b9c61c2ce08f433fabdb80aa7d4d022d6231.source.json` | Add-Ons/Item_Key/keyc.dts (sidecar source.json) | — |
| `maps-pass-008/f0a4f960c21500907045c3110caa583a76c220863f46508dcc29f868dc5f0e5a.glb` | Add-Ons/Item_Key/keyb.dts | own-pack only |
| `maps-pass-008/f0a4f960c21500907045c3110caa583a76c220863f46508dcc29f868dc5f0e5a.source.json` | Add-Ons/Item_Key/keyb.dts (sidecar source.json) | — |

</details>

<details><summary>Vehicle_Pirate_Cannon — 5 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/097aa1c55f2ce8aa132a801dff5e37890eb0acb87c1c1b2a60d5ac375f7b4559.wav` | v20/clip/add-ons/vehicle_pirate_cannon/whistle.wav [Add-Ons/Vehicle_Pirate_Cannon/whistle.wav] | own-pack only |
| `maps-pass-008/45faafaacffd74b1b1839483067e00eccfde1784aa503d7560ebbff9cd565d7e.source.json` | Add-Ons/Vehicle_Pirate_Cannon/CannonDebris.dts (sidecar source.json) | — |
| `maps-pass-008/9490387542e79294949fd8e7403e84269a5e3afac37b75ee0217d07f8d6e0096.source.json` | Add-Ons/Vehicle_Pirate_Cannon/Cannon.dts (sidecar source.json) | — |
| `maps-pass-008/e22ad20a1d19e7aebad6ab1d8bc3046fc43b276fe689d923ed3340a886c3335a.source.json` | Add-Ons/Vehicle_Pirate_Cannon/CannonBall.dts (sidecar source.json) | — |
| `maps-pass-008/f18a6172c225e329c62dd2dda9292564d6c0b57a08961f41d4f001fe1d922023.source.json` | Add-Ons/Vehicle_Pirate_Cannon/Cannon_look.dsq (sidecar source.json) | — |

</details>

<details><summary>Projectile_Pong — 5 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/b8ec76609768595f40d57c494ffd2ab398e3fc5b7ad21573d4cca792c3876eba.wav` | v20/clip/add-ons/projectile_pong/pongpaddlehit.wav [Add-Ons/Projectile_Pong/pongPaddleHit.wav] | own-pack only |
| `audio-pack-002/clips/ba3748b6850d32031f36099aa2fef6949a8a8a1d3374319cdfe96fbb70957920.wav` | v20/clip/add-ons/projectile_pong/pongscore.wav [Add-Ons/Projectile_Pong/pongScore.wav] | own-pack only |
| `audio-pack-002/clips/cb7f0f105bb6f519edc5adbc55b07886a4dd97e8a549eb09e249f980d38e8289.wav` | v20/clip/add-ons/projectile_pong/pongwallhit.wav [Add-Ons/Projectile_Pong/pongWallHit.wav] | own-pack only |
| `maps-pass-008/dbe9de6fb39bf26e5adae0db3ffb9777537e73b6255b2fdc211c74c0e2b22744.glb` | Add-Ons/Projectile_Pong/pongprojectile.dts | own-pack only |
| `maps-pass-008/dbe9de6fb39bf26e5adae0db3ffb9777537e73b6255b2fdc211c74c0e2b22744.source.json` | Add-Ons/Projectile_Pong/pongprojectile.dts (sidecar source.json) | — |

</details>

<details><summary>Weapon_Gun — 7 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/0cbcc9e9c6aa1e0cbd9f352fdcc55713a952ea052fe90414a7d01e9538c00a8c.wav` | v20/clip/add-ons/weapon_gun/gunshot1.wav [Add-Ons/Weapon_Gun/gunShot1.wav] | own-pack only |
| `maps-pass-008/96d9e6694a74b88e05d35337c7a8363573f76d1587373215c5568f2731539818.glb` | Add-Ons/Weapon_Gun/gunshell.dts | own-pack only |
| `maps-pass-008/96d9e6694a74b88e05d35337c7a8363573f76d1587373215c5568f2731539818.source.json` | Add-Ons/Weapon_Gun/gunshell.dts (sidecar source.json) | — |
| `maps-pass-008/e1618a4afdc22afa02f26dc68e67098c8b925c7e43ddcad295266b422dcdc513.glb` | Add-Ons/Weapon_Gun/pistol.dts | own-pack only |
| `maps-pass-008/e1618a4afdc22afa02f26dc68e67098c8b925c7e43ddcad295266b422dcdc513.source.json` | Add-Ons/Weapon_Gun/pistol.dts (sidecar source.json) | — |
| `maps-pass-008/f6924938cdba679cb63f242f4014df790907b8e6027ab353daad4674bfcab888.glb` | Add-Ons/Weapon_Gun/bullet.dts | own-pack only |
| `maps-pass-008/f6924938cdba679cb63f242f4014df790907b8e6027ab353daad4674bfcab888.source.json` | Add-Ons/Weapon_Gun/bullet.dts (sidecar source.json) | — |

</details>

<details><summary>Weapon_Rocket_Launcher — 7 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/a7bb8f9054c06f1119ab2e341ffa4e653c4fd3cb0afdaf972b1490108d14d698.wav` | v20/clip/add-ons/weapon_rocket_launcher/rocketfire.wav [Add-Ons/Weapon_Rocket_Launcher/rocketFire.wav] | own-pack only |
| `maps-pass-008/458ebbb3151afa68a03ca4c3171a735cdc811b718520261f54b9ff9b95896a45.glb` | Add-Ons/Weapon_Rocket_Launcher/explosionsphere1.dts | own-pack only |
| `maps-pass-008/458ebbb3151afa68a03ca4c3171a735cdc811b718520261f54b9ff9b95896a45.source.json` | Add-Ons/Weapon_Rocket_Launcher/explosionsphere1.dts (sidecar source.json) | — |
| `maps-pass-008/6e94a9e0d72277e0982a18500465d1f0ef057ff050b98d2f9023ee8687fc88f1.glb` | Add-Ons/Weapon_Rocket_Launcher/rocketprojectile.dts | own-pack only |
| `maps-pass-008/6e94a9e0d72277e0982a18500465d1f0ef057ff050b98d2f9023ee8687fc88f1.source.json` | Add-Ons/Weapon_Rocket_Launcher/rocketprojectile.dts (sidecar source.json) | — |
| `maps-pass-008/9ddbdad957103f299ab9c98d40ae215d014d866a02bef8d29c23f6a5087dc3de.glb` | Add-Ons/Weapon_Rocket_Launcher/rocketlauncher.dts | own-pack only |
| `maps-pass-008/9ddbdad957103f299ab9c98d40ae215d014d866a02bef8d29c23f6a5087dc3de.source.json` | Add-Ons/Weapon_Rocket_Launcher/rocketlauncher.dts (sidecar source.json) | — |

</details>

<details><summary>Vehicle_Jeep — 3 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/34b1b2f777750302d931cf7f55e6c6f73223f5ce3f2a3be5a561eb5cb6826478.source.json` | Add-Ons/Vehicle_Jeep/jeepwreckage.dts (sidecar source.json) | — |
| `maps-pass-008/bf921185a1f365a038195e06ad710528bffdc99f569180f6d4829244cb8a9371.source.json` | Add-Ons/Vehicle_Jeep/jeep.dts (sidecar source.json) | — |
| `maps-pass-008/c5e4b0bf60a244f2d32a9f891dc8b1cd646784444c2c978b755bec790a7fb39e.source.json` | Add-Ons/Vehicle_Jeep/jeeptire.dts (sidecar source.json) | — |

</details>

<details><summary>Weapon_Bow — 6 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/10c55dea0683754afad0f151cd31bf2ed1f9bc7dcab0877739d11ec29782fb24.wav` | v20/clip/add-ons/weapon_bow/bowfire.wav [Add-Ons/Weapon_Bow/bowFire.wav] | own-pack only |
| `audio-pack-002/clips/f31d1fc62ee06970fe35d10d97fed8921e8a700137d062f0895af86b19e15359.wav` | v20/clip/add-ons/weapon_bow/arrowhit.wav [Add-Ons/Weapon_Bow/arrowHit.wav; Add-Ons/Weapon_Gun/bulletHit.wav] | own-pack only |
| `maps-pass-008/116d1ca8dd494375ca92900f83a244bd3c4adcfea8b00714edc011d27a00cab2.glb` | Add-Ons/Weapon_Bow/bow.dts | own-pack only |
| `maps-pass-008/116d1ca8dd494375ca92900f83a244bd3c4adcfea8b00714edc011d27a00cab2.source.json` | Add-Ons/Weapon_Bow/bow.dts (sidecar source.json) | — |
| `maps-pass-008/f68341a84e81afd53cfb3beddd0f934714405b5e79b8879ce32d8e7c975b824e.glb` | Add-Ons/Weapon_Bow/arrow.dts | own-pack only |
| `maps-pass-008/f68341a84e81afd53cfb3beddd0f934714405b5e79b8879ce32d8e7c975b824e.source.json` | Add-Ons/Weapon_Bow/arrow.dts (sidecar source.json) | — |

</details>

<details><summary>Weapon_Spear — 6 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/6ba4b2146f7c07b65d04930a9cbd5dc89967e628e98db3bedbc2cdbbd185cd19.wav` | v20/clip/add-ons/weapon_spear/spearfire.wav [Add-Ons/Weapon_Spear/spearFire.wav] | own-pack only |
| `audio-pack-002/clips/90920baf46e0934b3972ed9ebc345bb54dffe51ae5f2e4f30b4cddf2be5d6ad6.wav` | v20/clip/add-ons/weapon_spear/spearhit.wav [Add-Ons/Weapon_Spear/spearHit.wav] | own-pack only |
| `maps-pass-008/59ce509efb30ce407b6eb569080c3d33a4a4b9f95580fd7559a21931d01bf87d.glb` | Add-Ons/Weapon_Spear/spearprojectile.dts | own-pack only |
| `maps-pass-008/59ce509efb30ce407b6eb569080c3d33a4a4b9f95580fd7559a21931d01bf87d.source.json` | Add-Ons/Weapon_Spear/spearprojectile.dts (sidecar source.json) | — |
| `maps-pass-008/dac1eab9d506debe650fc5d3b3692edec1bc58c08dc7cc138f6cf3d3a7671e34.glb` | Add-Ons/Weapon_Spear/spear.dts | own-pack only |
| `maps-pass-008/dac1eab9d506debe650fc5d3b3692edec1bc58c08dc7cc138f6cf3d3a7671e34.source.json` | Add-Ons/Weapon_Spear/spear.dts (sidecar source.json) | — |

</details>

<details><summary>brick_treasure_chest — 6 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/338d4310612e666f2737ea4283cdbe287371749a3dfbf9f43dcf89b15db9a1a0.brick.json` | Add-Ons/Brick_Treasure_Chest/chestOpen.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/338d4310612e666f2737ea4283cdbe287371749a3dfbf9f43dcf89b15db9a1a0.source.json` | Add-Ons/Brick_Treasure_Chest/chestOpen.blb (sidecar source.json) | — |
| `maps-pass-008/6a440d288b1bbfb361291dc65035f7141e43ce6b11f835a69fcd84195dcf427e.brick.json` | Add-Ons/Brick_Treasure_Chest/chest.blb | base/stock-catalog-004/catalog-audit.json×1 |
| `maps-pass-008/6a440d288b1bbfb361291dc65035f7141e43ce6b11f835a69fcd84195dcf427e.source.json` | Add-Ons/Brick_Treasure_Chest/chest.blb (sidecar source.json) | — |
| `maps-pass-008/b70e3e283fbf06ba356e95ed6f24cf54f96760bae952db1adcc4a2bfae1eab03.brick.json` | Add-Ons/Brick_Treasure_Chest/treasureChest.blb | own-pack only |
| `maps-pass-008/b70e3e283fbf06ba356e95ed6f24cf54f96760bae952db1adcc4a2bfae1eab03.source.json` | Add-Ons/Brick_Treasure_Chest/treasureChest.blb (sidecar source.json) | — |

</details>

<details><summary>Projectile_GravityRocket — 4 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/0f8daa6b60884d80a7de2821b1c291fd2bb61e9e70cd130d8d6a3f97fa379bb4.wav` | v20/clip/add-ons/projectile_gravityrocket/rocketloop.wav [Add-Ons/Projectile_GravityRocket/rocketLoop.wav; Add-Ons/Weapon_Rocket_Launcher/rocketLoop.wav] | own-pack only |
| `audio-pack-002/clips/5fc6a99ffce1ba1c9f7c0b790deee6eb5971301ed5406af8f647a28a2f1f3ddd.wav` | v20/clip/add-ons/projectile_gravityrocket/tntexplode.wav [Add-Ons/Projectile_GravityRocket/tntExplode.wav; Add-Ons/Weapon_Rocket_Launcher/tntExplode.wav] | own-pack only |
| `maps-pass-008/65c79d4fae50fd5b1be80e7fab911be912b1d5fead1be2a4a01fa93183e9fa61.glb` | Add-Ons/Projectile_GravityRocket/rocketgravityprojectile.dts | own-pack only |
| `maps-pass-008/65c79d4fae50fd5b1be80e7fab911be912b1d5fead1be2a4a01fa93183e9fa61.source.json` | Add-Ons/Projectile_GravityRocket/rocketgravityprojectile.dts (sidecar source.json) | — |

</details>

<details><summary>Projectile_Radio_Wave — 2 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/30b7908026c8194171a261739315723d3b58898dac5aa3c92acf08cae27c111e.wav` | v20/clip/add-ons/projectile_radio_wave/radiowavetravel.wav [Add-Ons/Projectile_Radio_Wave/radioWaveTravel.wav] | own-pack only |
| `audio-pack-002/clips/4718385fec5dc61b5937e6a551be5553c92424f648e492272c948fb9e2ba5496.wav` | v20/clip/add-ons/projectile_radio_wave/radiowaveexplosion.wav [Add-Ons/Projectile_Radio_Wave/radioWaveExplosion.wav] | own-pack only |

</details>

<details><summary>Weapon_Push_Broom — 4 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/e237f253d302d4bd0fd4935f098d0fd600be204bcd4f41829e3b3b3cd7a3204f.wav` | v20/clip/add-ons/item_skis/impact2a.wav [Add-Ons/Item_Skis/impact2A.wav; Add-Ons/Weapon_Push_Broom/pushBroomHit.wav] | own-pack only |
| `audio-pack-002/clips/e4d58ebc3dd1b2adb87e6b8057170ab7e99f17a4cc5d1e42c916b43729d29946.wav` | v20/clip/add-ons/weapon_push_broom/pushbroomswing.wav [Add-Ons/Weapon_Push_Broom/pushBroomSwing.wav] | own-pack only |
| `maps-pass-008/79b9d63fe4fd5e183a9a13380481ab01ed9b0bdbb2f1e346b11ad206e3f9ea64.glb` | Add-Ons/Weapon_Push_Broom/pushbroom.dts | own-pack only |
| `maps-pass-008/79b9d63fe4fd5e183a9a13380481ab01ed9b0bdbb2f1e346b11ad206e3f9ea64.source.json` | Add-Ons/Weapon_Push_Broom/pushbroom.dts (sidecar source.json) | — |

</details>

<details><summary>Weapon_Sword — 4 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/14ffce07ffc046f35e5df05ad8c8540ea5a2b2bf1ca0051f2702f79c2c09cfb6.wav` | v20/clip/add-ons/weapon_sword/sworddraw.wav [Add-Ons/Weapon_Sword/swordDraw.wav] | own-pack only |
| `audio-pack-002/clips/7a132c308a2c36eab61e785e58dcdc26db7d440a7d3198c0246785e2ded65794.wav` | v20/clip/add-ons/weapon_sword/swordhit.wav [Add-Ons/Weapon_Sword/swordHit.wav] | own-pack only |
| `maps-pass-008/15e2f12bab84ebcfb1388f592afc47ebdac3965e170b4b8d6c9aeeeac381ba8a.glb` | Add-Ons/Weapon_Sword/sword.dts | own-pack only |
| `maps-pass-008/15e2f12bab84ebcfb1388f592afc47ebdac3965e170b4b8d6c9aeeeac381ba8a.source.json` | Add-Ons/Weapon_Sword/sword.dts (sidecar source.json) | — |

</details>

<details><summary>Brick_Christmas_Tree — 2 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/2ebea91870aed147b6135a15566323a98eaa0dc4e81c8071d07c9057c9bbd6d0.brick.json` | Add-Ons/Brick_Christmas_Tree/christmasTree.blb | own-pack only |
| `maps-pass-008/2ebea91870aed147b6135a15566323a98eaa0dc4e81c8071d07c9057c9bbd6d0.source.json` | Add-Ons/Brick_Christmas_Tree/christmasTree.blb (sidecar source.json) | — |

</details>

<details><summary>Projectile_Pinball — 2 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/04f407a1dba6e928dd310f5a96166af408f77d0e3328ac988913b1c4813d544f.glb` | Add-Ons/Projectile_Pinball/pinballprojectile.dts | own-pack only |
| `maps-pass-008/04f407a1dba6e928dd310f5a96166af408f77d0e3328ac988913b1c4813d544f.source.json` | Add-Ons/Projectile_Pinball/pinballprojectile.dts (sidecar source.json) | — |

</details>

<details><summary>Vehicle_Ball — 1 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/0cf1da59d83b61914900ab2bab43a08dd7d7f56f354a6688cbb2478bac1bed33.source.json` | Add-Ons/Vehicle_Ball/ball.dts (sidecar source.json) | — |

</details>

<details><summary>Vehicle_Magic_Carpet — 1 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/70af492dec929b05b30ab501cf1d126cf6881291715df18d328642f928d40de4.source.json` | Add-Ons/Vehicle_Magic_Carpet/carpet.dts (sidecar source.json) | — |

</details>

<details><summary>Vehicle_Rowboat — 1 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `maps-pass-008/7b98d771fdab7bf755f2b6d6ed661a21f9dbbe53f0ba46cd9101531320523f81.source.json` | Add-Ons/Vehicle_Rowboat/rowboat.dts (sidecar source.json) | — |

</details>

<details><summary>Emote_Alarm — 1 base-only file(s)</summary>

| pack / file | real name | refs |
|---|---|---|
| `audio-pack-002/clips/ced6ef011e95505311e34829e78224dc1d3692cddc4ff57be22c9f6dd923722a.wav` | v20/clip/add-ons/emote_alarm/alarm.wav [Add-Ons/Emote_Alarm/alarm.wav] | own-pack only |

</details>

## Add-On sources in base without a family folder

Reference-install Add-Ons whose converted content still lives in base and has no folder in
`content/addons/`. These are candidates for a future extraction pass (maps, skies, grounds, waters,
faces, decals and misc brick packs were out of scope for the 26-family extraction).

| Add-On | base files | byte-copies exist in some folder |
|---|---:|---:|
| Map_Bedroom | 26 | 0 |
| Map_Tutorial | 26 | 0 |
| Map_Kitchen | 22 | 0 |
| face_default | 19 | 1 |
| Brick_Large_Cubes | 18 | 0 |
| decal_default | 16 | 0 |
| ground_bedroom | 14 | 0 |
| Map_Slate_Storm_Revised | 13 | 0 |
| ground_tt | 10 | 0 |
| Map_Slate_Desert | 9 | 0 |
| Map_Slopes | 9 | 0 |
| decal_jirue | 8 | 0 |
| Map_Halloween_Slate | 8 | 0 |
| Map_Skylands | 8 | 0 |
| Sky_Blue2 | 8 | 0 |
| Sky_Heat2 | 8 | 0 |
| Sky_Slate_Desert | 8 | 0 |
| Sky_Spooky1 | 8 | 0 |
| Sky_Spooky3 | 8 | 0 |
| Sky_Sunset | 8 | 0 |
| sky_halloween | 7 | 0 |
| sky_skylands | 7 | 0 |
| Sky_Slate_Storm | 7 | 0 |
| face_jirue | 5 | 0 |
| Map_Slate | 5 | 0 |
| Map_BedroomDark | 4 | 0 |
| Map_KitchenDark | 4 | 0 |
| Brick_Teledoor | 3 | 0 |
| sky_blank | 3 | 0 |
| Brick_Checkpoint | 2 | 0 |
| decal_worm | 2 | 0 |
| face_mythbusters | 2 | 0 |
| ground_lava | 2 | 0 |
| ground_plate | 2 | 0 |
| Map_Construct | 2 | 0 |
| Map_Destruct | 2 | 0 |
| Map_Slate_Sea_Revised | 2 | 0 |
| Water_Default | 2 | 0 |
| Water_Lava | 2 | 0 |
| decal_hoodie | 1 | 0 |
| ground_white | 1 | 0 |
| sky_limbo | 1 | 0 |
| water_brick | 1 | 0 |
| Water_White | 1 | 0 |

<details><summary>All no-folder rows</summary>

| Add-On | pack / file | real name | dup |
|---|---|---|---|
| Map_Bedroom | `map-bundle-017/0065f567802faec25973b02c372baba600cb1eded97d21abf5c1d36333c20abb.jpg` | Add-Ons/Map_Bedroom/WOOD01; Add-Ons/Map_Kitchen/WOOD01; Add-Ons/Map_Tutorial/WOOD01; Add-Ons/Map_Bedroom/WOOD01.jpg; Add-Ons/Map_Kitchen/WOOD01.jpg; Add-Ons/Map_Tutorial/WOOD01.jpg |  |
| Map_Bedroom | `map-bundle-017/0b6be6589a5ae63c741f1b6f93138d66ca2cf211da396fdaaf5a673d4952074b.jpg` | Add-Ons/Map_Bedroom/PARTICLEBOARD; Add-Ons/Map_Kitchen/PARTICLEBOARD; Add-Ons/Map_Bedroom/PARTICLEBOARD.jpg; Add-Ons/Map_Kitchen/PARTICLEBOARD.jpg |  |
| Map_Bedroom | `map-bundle-017/139711efb785285fb3174faf52dcb436f7fc86fc7cd658fb52a098d66b48b28b.jpg` | Add-Ons/Map_Bedroom/TTdirt01; Add-Ons/Map_Kitchen/TTdirt01; Add-Ons/Map_Slopes/TTdirt01; Add-Ons/Map_Bedroom/TTdirt01.jpg; Add-Ons/Map_Kitchen/TTdirt01.jpg; Add-Ons/Map_Slopes/TTdirt01.jpg; Add-Ons/Map_bedroom/TTdirt01.jpg |  |
| Map_Bedroom | `map-bundle-017/239774c0b148d3401f391da7b1f21e04488928635b17466626714f30d8bee327.jpg` | Add-Ons/Map_Bedroom/PAPER05; Add-Ons/Map_Tutorial/PAPER05; add-ons/map_tutorial/paper05.jpg; Add-Ons/Map_Bedroom/PAPER05.jpg; Add-Ons/Map_Tutorial/PAPER05.jpg |  |
| Map_Bedroom | `map-bundle-017/24463ea41c01b402c128b5eae1b369e7c628c5c0ec95d9365d73ee64a379ab41.jpg` | Add-Ons/Map_Bedroom/STOVETOP; Add-Ons/Map_Kitchen/STOVETOP; Add-Ons/Map_Tutorial/STOVETOP; Add-Ons/Map_Bedroom/STOVETOP.jpg; Add-Ons/Map_Kitchen/STOVETOP.jpg; Add-Ons/Map_Tutorial/STOVETOP.jpg |  |
| Map_Bedroom | `map-bundle-017/2e91048418255e9f0c21911fe540c515e7f9624a3efc28a7e228cfa21599f1ea.jpg` | Add-Ons/Map_Bedroom/SHIRT1; Add-Ons/Map_Bedroom/SHIRT1.jpg |  |
| Map_Bedroom | `map-bundle-017/434d800aaa1dba5a55f1a9b93999d094e1ba22f0d0645ea2b57f6d1270a21ea4.jpg` | Add-Ons/Map_Bedroom/BLPOSTER1; Add-Ons/Map_Bedroom/BLPOSTER1.jpg |  |
| Map_Bedroom | `map-bundle-017/49151ae193879bfc1ff69c3d8867adb71a24674990728769e74e026d7d84d0d5.jpg` | Add-Ons/Map_Bedroom/TTASPHALT01; Add-Ons/Map_Kitchen/TTASPHALT01; Add-Ons/Map_Bedroom/TTASPHALT01.jpg; Add-Ons/Map_Kitchen/TTASPHALT01.jpg |  |
| Map_Bedroom | `map-bundle-017/4cb9aaf2d5333adb0730146e25b0c68659d080cd5785162d29e3d1c8bc77030f.jpg` | Add-Ons/Map_Bedroom/ZINC03; Add-Ons/Map_Kitchen/ZINC03; Add-Ons/Map_Tutorial/ZINC03; Add-Ons/Map_Bedroom/ZINC03.jpg; Add-Ons/Map_Kitchen/ZINC03.jpg; Add-Ons/Map_Tutorial/ZINC03.jpg |  |
| Map_Bedroom | `map-bundle-017/671b1f3752f1846165c2e0f89b711fb76b1c38bd8e83a55b027d55ff64d91fd4.jpg` | Add-Ons/Map_Bedroom/CARPET1; Add-Ons/Map_Bedroom/CARPET1.jpg |  |
| Map_Bedroom | `map-bundle-017/6951808caee88bc0d89b519dedebceb90232d74ad5bf677b26fbecb1d96718a2.jpg` | Add-Ons/Map_Bedroom/PLAST09; Add-Ons/Map_Kitchen/PLAST09; Add-Ons/Map_Bedroom/PLAST09.jpg; Add-Ons/Map_Kitchen/PLAST09.jpg |  |
| Map_Bedroom | `map-bundle-017/6e1e99dcf415a9c1b273e0f1af0ee25467a4a0ad0a8b0b41717f0ec4e09a1caf.jpg` | Add-Ons/Map_Bedroom/TTgrass01; Add-Ons/Map_Kitchen/TTgrass01; add-ons/map_bedroom/ttgrass01.jpg; Add-Ons/Map_Bedroom/TTgrass01.jpg; Add-Ons/Map_Kitchen/TTgrass01.jpg |  |
| Map_Bedroom | `map-bundle-017/92625dc9f9a4dfe8e67e16f091e8f3caeff194e44720c100e7cded96cc04a6bf.jpg` | Add-Ons/Map_Bedroom/GXWOOD02WHITE; Add-Ons/Map_Kitchen/GXWOOD02WHITE; Add-Ons/Map_Bedroom/GXWOOD02WHITE.jpg; Add-Ons/Map_Kitchen/GXWOOD02WHITE.jpg |  |
| Map_Bedroom | `map-bundle-017/b0889e90d36f29bf240bfc8363020179c438589324c05cae22bf197bf6aa4a14.jpg` | Add-Ons/Map_Bedroom/LAMPSHADE; Add-Ons/Map_Bedroom/LAMPSHADE.jpg |  |
| Map_Bedroom | `map-bundle-017/b45546e691c59b370351b4d0c18b97dc2695124a5856a77a21d582b6af424f91.jpg` | Add-Ons/Map_Bedroom/TTCEMENTSAND01; Add-Ons/Map_Kitchen/TTCEMENTSAND01; Add-Ons/Map_Tutorial/TTCEMENTSAND01; Add-Ons/Map_Bedroom/TTCEMENTSAND01.jpg; Add-Ons/Map_Kitchen/TTCEMENTSAND01.jpg; Add-Ons/Map_Tutorial/TTCEMENTSAND01.jpg |  |
| Map_Bedroom | `map-bundle-017/c90e1dff05d96052a6fe63bc179d7686dc503e530d724c08e96851e47ac616d9.jpg` | Add-Ons/Map_Bedroom/GOLD; Add-Ons/Map_Kitchen/GOLD; Add-Ons/Map_Bedroom/GOLD.jpg; Add-Ons/Map_Kitchen/GOLD.jpg |  |
| Map_Bedroom | `map-bundle-017/cd644b22945111cf11e6ac65789360e2a4e346f1c48252087887052d85e1cc2b.jpg` | Add-Ons/Map_Bedroom/BRICKS1; Add-Ons/Map_Bedroom/BRICKS1.jpg |  |
| Map_Bedroom | `map-bundle-017/ed92055f0eb20201b77c07262e9107cf2938e8460cdde72c405500e8f1d732e9.jpg` | Add-Ons/Map_Bedroom/SHIRT2; Add-Ons/Map_Bedroom/SHIRT2.jpg |  |
| Map_Bedroom | `map-bundle-017/eff01e5d0f98435f6cfcf4729baf1b61ab911aee5952e7b3e9bd7f074b5caddb.jpg` | Add-Ons/Map_Bedroom/TTCEMENTBLUE01; Add-Ons/Map_Kitchen/TTCEMENTBLUE01; Add-Ons/Map_Tutorial/TTCEMENTBLUE01; Add-Ons/Map_Bedroom/TTCEMENTBLUE01.jpg; Add-Ons/Map_Kitchen/TTCEMENTBLUE01.jpg; Add-Ons/Map_Tutorial/TTCEMENTBLUE01.jpg |  |
| Map_Bedroom | `maps-pass-008/62086cdfd84587e2f77eb993e1f776e86e9514adc92fc7609570d192029612eb.source.json` | Add-Ons/Map_Bedroom/bedroom.ter (sidecar source.json) |  |
| Map_Bedroom | `maps-pass-008/62086cdfd84587e2f77eb993e1f776e86e9514adc92fc7609570d192029612eb.terrain.json` | Add-Ons/Map_Bedroom/bedroom.ter |  |
| Map_Bedroom | `maps-pass-008/9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.interior.json` | Add-Ons/Map_Bedroom/bedroom.dif |  |
| Map_Bedroom | `maps-pass-008/9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.source.dif` | Add-Ons/Map_Bedroom/bedroom.dif (sidecar source.dif) |  |
| Map_Bedroom | `maps-pass-008/9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.source.json` | Add-Ons/Map_Bedroom/bedroom.dif (sidecar source.json) |  |
| Map_Bedroom | `maps-pass-008/de2b3763cc76daa7fff1df9da8aa75b76c332d45b3f692007505c88b4b8b394e.scene.json` | Add-Ons/Map_Bedroom/bedroom.mis |  |
| Map_Bedroom | `maps-pass-008/de2b3763cc76daa7fff1df9da8aa75b76c332d45b3f692007505c88b4b8b394e.source.json` | Add-Ons/Map_Bedroom/bedroom.mis (sidecar source.json) |  |
| Map_Tutorial | `events-pack-002/cb067e190ddbb42480f1d62f83b285a2752a4ab8a192d97449a5248bc9ab97ff.source` | Add-Ons/Map_Tutorial/tutorial.cs |  |
| Map_Tutorial | `map-bundle-017/2074d9bad2a0b5b57596de21bce69c3eca0329685a76234641211879dd51abdc.jpg` | Add-Ons/Map_Tutorial/SECRET2; Add-Ons/Map_Tutorial/SECRET2.jpg |  |
| Map_Tutorial | `map-bundle-017/2ede1aa62454410102cf1d5bf98159e92291a435d5ad7358a2e7279de9f9904e.jpg` | Add-Ons/Map_Tutorial/SECRET1; Add-Ons/Map_Tutorial/SECRET1.jpg |  |
| Map_Tutorial | `map-bundle-017/79c28a87515c96734d261f0af5471d2f16f43d838357d4aa870107f6d317e8bd.jpg` | Add-Ons/Map_Tutorial/TUTORIALPOSTER2; Add-Ons/Map_Tutorial/TUTORIALPOSTER2.jpg |  |
| Map_Tutorial | `map-bundle-017/9a1d9c3bcf4bee4e1b80bab682f4b2942618d32bd3870ac9c5cfb70b9bcbf67f.jpg` | Add-Ons/Map_Tutorial/TUTORIALPOSTER1; Add-Ons/Map_Tutorial/TUTORIALPOSTER1.jpg |  |
| Map_Tutorial | `map-bundle-017/b32840ee3d06eb55c1f64bd0a824ae695697070b9346fa7bca498c23e7ef2a19.jpg` | Add-Ons/Map_Tutorial/TUTORIALPOSTER3; Add-Ons/Map_Tutorial/TUTORIALPOSTER3.jpg |  |
| Map_Tutorial | `map-bundle-017/ee6b5a565540b7f040968e3203991f172d31e76d96e21155a2902642bf620782.jpg` | Add-Ons/Map_Tutorial/SAND; Add-Ons/Map_Tutorial/SAND.jpg |  |
| Map_Tutorial | `map-bundle-017/f8f390c61295f44443a9f90c6e7a712fc6005675604e48448b526e833c466268.jpg` | Add-Ons/Map_Tutorial/SECRET3; Add-Ons/Map_Tutorial/SECRET3.jpg |  |
| Map_Tutorial | `maps-pass-008/0469faaa0bbdc8673e28c64ad894675d150fc8a164ff110aaa1cbca30621cd9f.glb` | Add-Ons/Map_Tutorial/targetM.dts |  |
| Map_Tutorial | `maps-pass-008/0469faaa0bbdc8673e28c64ad894675d150fc8a164ff110aaa1cbca30621cd9f.source.json` | Add-Ons/Map_Tutorial/targetM.dts (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/3b350d3e895e79709293608bf5b09bf6d7e095b01ad114676aebb1b53d316c8f.scene.json` | Add-Ons/Map_Tutorial/tutorial.mis |  |
| Map_Tutorial | `maps-pass-008/3b350d3e895e79709293608bf5b09bf6d7e095b01ad114676aebb1b53d316c8f.source.json` | Add-Ons/Map_Tutorial/tutorial.mis (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.interior.json` | Add-Ons/Map_Tutorial/tutorial.dif |  |
| Map_Tutorial | `maps-pass-008/4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.source.dif` | Add-Ons/Map_Tutorial/tutorial.dif (sidecar source.dif) |  |
| Map_Tutorial | `maps-pass-008/4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.source.json` | Add-Ons/Map_Tutorial/tutorial.dif (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/762e64b6e406ac251ed972900b5cfe95fce5de5cc290582dece3408215514594.glb` | Add-Ons/Map_Tutorial/target.dts |  |
| Map_Tutorial | `maps-pass-008/762e64b6e406ac251ed972900b5cfe95fce5de5cc290582dece3408215514594.source.json` | Add-Ons/Map_Tutorial/target.dts (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.interior.json` | Add-Ons/Map_Tutorial/buildPlatform.dif |  |
| Map_Tutorial | `maps-pass-008/9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.source.dif` | Add-Ons/Map_Tutorial/buildPlatform.dif (sidecar source.dif) |  |
| Map_Tutorial | `maps-pass-008/9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.source.json` | Add-Ons/Map_Tutorial/buildPlatform.dif (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/c9115c4871b879bc8eb7b3107386796593309ba46e112becd7ab1b491f035d0d.glb` | Add-Ons/Map_Tutorial/targetMHit.dts |  |
| Map_Tutorial | `maps-pass-008/c9115c4871b879bc8eb7b3107386796593309ba46e112becd7ab1b491f035d0d.source.json` | Add-Ons/Map_Tutorial/targetMHit.dts (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/cab627af0d68f7b935ec740012f370d45f744985c5f861f1bba40ea1ff9e0b26.source.json` | Add-Ons/Map_Tutorial/tutorial.ter (sidecar source.json) |  |
| Map_Tutorial | `maps-pass-008/cab627af0d68f7b935ec740012f370d45f744985c5f861f1bba40ea1ff9e0b26.terrain.json` | Add-Ons/Map_Tutorial/tutorial.ter |  |
| Map_Tutorial | `maps-pass-008/ee8d8cae3d12525630b7a12aa873c20bf6fcee045d8aa8bec4068111546b3957.glb` | Add-Ons/Map_Tutorial/targetHit.dts |  |
| Map_Tutorial | `maps-pass-008/ee8d8cae3d12525630b7a12aa873c20bf6fcee045d8aa8bec4068111546b3957.source.json` | Add-Ons/Map_Tutorial/targetHit.dts (sidecar source.json) |  |
| Map_Kitchen | `map-bundle-017/1455edbf6698535018f7a31d7d52923bc6c693dbcda0ccdb5bdda4fa0227a10d.jpg` | Add-Ons/Map_Kitchen/TTSTUCCOSMEARY; Add-Ons/Map_Kitchen/TTSTUCCOSMEARY.jpg |  |
| Map_Kitchen | `map-bundle-017/1a014a635d2044028d782d46919c53d7d44d99d92b829105c7a3c1badd8eddfa.jpg` | Add-Ons/Map_Kitchen/PAPERTOWELEND; Add-Ons/Map_Kitchen/PAPERTOWELEND.jpg |  |
| Map_Kitchen | `map-bundle-017/33e62e4939cf12379d22a90cbe1872a659802e7c59b087ff7ff6db32764c8a62.jpg` | Add-Ons/Map_Kitchen/ART2; Add-Ons/Map_Kitchen/ART2.jpg |  |
| Map_Kitchen | `map-bundle-017/36996d14ec088e195ee10019a7d4de1dfe13b1e22ce0352bdb7afbccc63c31ea.jpg` | Add-Ons/Map_Kitchen/GXWOOD02; Add-Ons/Map_Tutorial/GXWOOD02; Add-Ons/Map_Kitchen/GXWOOD02.jpg; Add-Ons/Map_Tutorial/GXWOOD02.jpg |  |
| Map_Kitchen | `map-bundle-017/445db47a780ff570ff2af41e9214e07e94e72ca1ded6deb1797f206af9a82a34.jpg` | Add-Ons/Map_Kitchen/FRIDGE1; Add-Ons/Map_Kitchen/FRIDGE1.jpg |  |
| Map_Kitchen | `map-bundle-017/4f744ef421cdfc72752d6faa7bb81744c206bf290bd7f044afbf404528230892.jpg` | Add-Ons/Map_Kitchen/COUNTERBLACK1; Add-Ons/Map_Kitchen/COUNTERBLACK1.jpg |  |
| Map_Kitchen | `map-bundle-017/6d95d2c6e9f62e603a76d1a282569e2e6e46afc98192015f5cb4b46623669731.jpg` | Add-Ons/Map_Kitchen/sand1; Add-Ons/Map_Slopes/sand1; add-ons/map_kitchen/sand1.jpg; Add-Ons/Map_Kitchen/sand1.jpg; Add-Ons/Map_Slopes/sand1.jpg |  |
| Map_Kitchen | `map-bundle-017/9879550d029941ca55dd839fb99808fbebc5b1168aba207bfd8123c8fdc70b28.jpg` | Add-Ons/Map_Kitchen/PARTY; Add-Ons/Map_Kitchen/PARTY.jpg |  |
| Map_Kitchen | `map-bundle-017/a25978bd1f86771883bb79c37c55f83bdcc8c13b85695f8b991dc59da4b425d1.jpg` | Add-Ons/Map_Kitchen/FABRI14; Add-Ons/Map_Kitchen/FABRI14.jpg |  |
| Map_Kitchen | `map-bundle-017/b752c183adb6ecd7c6ca17cbb3a8a9a6410d03872e84e9432a49c66c50cea9cf.jpg` | Add-Ons/Map_Kitchen/NINJAS; Add-Ons/Map_Kitchen/NINJAS.jpg |  |
| Map_Kitchen | `map-bundle-017/bc179853283cbd3adf55cef162d5fe42860c91353bc01e9860492336e9657817.jpg` | Add-Ons/Map_Kitchen/TILE1; Add-Ons/Map_Kitchen/TILE1.jpg |  |
| Map_Kitchen | `map-bundle-017/c836c3cfed48bb52f644c5b0a9d728e320494ff73ee9628209a159f1116c9236.jpg` | Add-Ons/Map_Kitchen/PAPERTOWEL; Add-Ons/Map_Kitchen/PAPERTOWEL.jpg |  |
| Map_Kitchen | `map-bundle-017/d2c14b256ded1fa0845a031a252ee6c1d36344d29a31a8739a0511f60bc73a58.jpg` | Add-Ons/Map_Kitchen/METAL1; Add-Ons/Map_Kitchen/METAL1.jpg |  |
| Map_Kitchen | `map-bundle-017/d5c8dc924de29a87ccaa6f3e78d4cba6cb2ce1892fba0be327e07a56d2967d19.jpg` | Add-Ons/Map_Kitchen/ART1; Add-Ons/Map_Kitchen/ART1.jpg |  |
| Map_Kitchen | `map-bundle-017/e7a0601c6a53bd4a1d624d107450fd7e98c2c86c55e48e3c5e906e4825a104ac.jpg` | Add-Ons/Map_Kitchen/CARDBOARD; Add-Ons/Map_Kitchen/CARDBOARD.jpg |  |
| Map_Kitchen | `maps-pass-008/3a46e9f3e5b2bd6a65e7ab23f198b24241a74519deb25a44d260847e7bd23427.source.json` | Add-Ons/Map_Kitchen/kitchen.ter (sidecar source.json) |  |
| Map_Kitchen | `maps-pass-008/3a46e9f3e5b2bd6a65e7ab23f198b24241a74519deb25a44d260847e7bd23427.terrain.json` | Add-Ons/Map_Kitchen/kitchen.ter |  |
| Map_Kitchen | `maps-pass-008/625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.interior.json` | Add-Ons/Map_Kitchen/kitchen.dif |  |
| Map_Kitchen | `maps-pass-008/625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.source.dif` | Add-Ons/Map_Kitchen/kitchen.dif (sidecar source.dif) |  |
| Map_Kitchen | `maps-pass-008/625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.source.json` | Add-Ons/Map_Kitchen/kitchen.dif (sidecar source.json) |  |
| Map_Kitchen | `maps-pass-008/6975ef52e149d3ccc81c88b221af81e930f20094cf151ad8b534eb110539f57a.scene.json` | Add-Ons/Map_Kitchen/kitchen.mis |  |
| Map_Kitchen | `maps-pass-008/6975ef52e149d3ccc81c88b221af81e930f20094cf151ad8b534eb110539f57a.source.json` | Add-Ons/Map_Kitchen/kitchen.mis (sidecar source.json) |  |
| face_default | `avatar-pack-002/0249fb23f82bfb387ef80a049221464b09e7a5e6d5a93ba09663fde3f121f9c0.png` | add-ons/face_default/smileycreepy [Add-Ons/face_default.zip::smileycreepy.png] |  |
| face_default | `avatar-pack-002/060e6d56eb90f3d2b7346967ceb624b8621d6913d6f6b7b258d3d6d9685abdcc.png` | add-ons/face_default/smileyevil1 [Add-Ons/face_default.zip::smileyevil1.png] |  |
| face_default | `avatar-pack-002/1a6ad5a74e4b9a06cef24cac7035ff9322228e7f7ac0d149a6a0b091725cfadc.png` | add-ons/face_default/smileyblonde [Add-Ons/face_default.zip::smileyblonde.png] |  |
| face_default | `avatar-pack-002/3c94cb1b65f96b64d385e5a992d583a30573a59fb0a9377697f8bd3074a700a7.png` | add-ons/face_default/memecats [Add-Ons/face_default.zip::memecats.png] |  |
| face_default | `avatar-pack-002/40330f414e3cdf1568b3fc7eb24503bc2f8b2002773002eb78e4b4e4b5808c20.png` | add-ons/face_default/asciiterror [Add-Ons/face_default.zip::asciiterror.png] | yes |
| face_default | `avatar-pack-002/5a032ac96c267dc6fda8aef9371315316bb9bdb477293c6c7ec86fd10376ba3c.png` | add-ons/face_default/memeyaranika [Add-Ons/face_default.zip::memeyaranika.png] |  |
| face_default | `avatar-pack-002/67cc2c077e3ae3f075e99aaa3d392af5f8521d57c9caebee9d58d0c067f55c7c.png` | add-ons/face_default/smileypirate2 [Add-Ons/face_default.zip::smileypirate2.png] |  |
| face_default | `avatar-pack-002/77e567db339249ca9c35d7be5e2ff2e65e15d9366e031ed5ad321deb304c5541.png` | add-ons/face_default/smileyold [Add-Ons/face_default.zip::smileyold.png] |  |
| face_default | `avatar-pack-002/79cf01af722748bd7815ee67edb6d2d8de1415a425ed27dfca026cf51b88a712.png` | add-ons/face_default/memedesu [Add-Ons/face_default.zip::memedesu.png] |  |
| face_default | `avatar-pack-002/7ae0219523bac58b29c62bbd94f6689629b75924f37f58d6ea6242767400988b.png` | add-ons/face_default/memeblockmongler [Add-Ons/face_default.zip::memeblockmongler.png] |  |
| face_default | `avatar-pack-002/891add483eefecf22b917809f3b58577616f2f8e8ea871677b0dc058d0033971.png` | add-ons/face_default/memegrinman [Add-Ons/face_default.zip::memegrinman.png] |  |
| face_default | `avatar-pack-002/95d2977e9a9ba54cd3c258f620f6b570eb0e347bb9dcd206aad8e1c014d656c8.png` | add-ons/face_default/smileypirate3 [Add-Ons/face_default.zip::smileypirate3.png] |  |
| face_default | `avatar-pack-002/c76ac6626a50c7a425ab3fddf8e5eb6fdf8401f5d01676cae01e28194fd9b344.png` | add-ons/face_default/memepbear [Add-Ons/face_default.zip::memepbear.png] |  |
| face_default | `avatar-pack-002/c9cfe091767e58a43bfbde14c6382197e31fc14c0cb91f74204e5a562f42000c.png` | add-ons/face_default/smileyredbeard [Add-Ons/face_default.zip::smileyredbeard.png] |  |
| face_default | `avatar-pack-002/d0390860e6956d37786d60ce2b4006860ccf4106ed217b5a92585db8d49b16ea.png` | add-ons/face_default/memehappy [Add-Ons/face_default.zip::memehappy.png] |  |
| face_default | `avatar-pack-002/ddbd55cd831807685d4362d7f4c4f22be8a9c7297b8a214042f279755d0cd84d.png` | add-ons/face_default/smileyevil2 [Add-Ons/face_default.zip::smileyevil2.png] |  |
| face_default | `avatar-pack-002/e587fb0d79e957bb1fe15480eecb654e46954a5838c94b80bc202bff44a34b72.png` | add-ons/face_default/smileypirate1 [Add-Ons/face_default.zip::smileypirate1.png] |  |
| face_default | `avatar-pack-002/e8bbb1a64bf97ca78ab07478041f8f51615f6c1577c1f16ee42d20e105d680fb.png` | add-ons/face_default/smileyfemale1 [Add-Ons/face_default.zip::smileyfemale1.png] |  |
| face_default | `avatar-pack-002/fcb248cb02bf1d371567eeec3eca763c3b4a668e48e615fc861bd46d05476c56.png` | add-ons/face_default/smileyredbeard2 [Add-Ons/face_default.zip::smileyredbeard2.png] |  |
| Brick_Large_Cubes | `maps-pass-008/060a6006b092fe7633fdf9ddafc18da7bd278ddc57aafce35af97895a95fdc42.brick.json` | Add-Ons/Brick_Large_Cubes/8x River.blb |  |
| Brick_Large_Cubes | `maps-pass-008/060a6006b092fe7633fdf9ddafc18da7bd278ddc57aafce35af97895a95fdc42.source.json` | Add-Ons/Brick_Large_Cubes/8x River.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/42e6dbfa6c40dc373abb4d9856a092321ecf901bffe95b53d182785beefbdb2f.brick.json` | Add-Ons/Brick_Large_Cubes/16x Cube.blb |  |
| Brick_Large_Cubes | `maps-pass-008/42e6dbfa6c40dc373abb4d9856a092321ecf901bffe95b53d182785beefbdb2f.source.json` | Add-Ons/Brick_Large_Cubes/16x Cube.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/56a1618d56f64bd2b94b95d7862e3a2fb1252a48d12ff09d01f97380031d50d1.brick.json` | Add-Ons/Brick_Large_Cubes/8x Water.blb |  |
| Brick_Large_Cubes | `maps-pass-008/56a1618d56f64bd2b94b95d7862e3a2fb1252a48d12ff09d01f97380031d50d1.source.json` | Add-Ons/Brick_Large_Cubes/8x Water.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/5a940bf562c8edbb5463dcb54a865c5a5271f78281b2298d05cbe215975c1886.brick.json` | Add-Ons/Brick_Large_Cubes/8x Rapids.blb |  |
| Brick_Large_Cubes | `maps-pass-008/5a940bf562c8edbb5463dcb54a865c5a5271f78281b2298d05cbe215975c1886.source.json` | Add-Ons/Brick_Large_Cubes/8x Rapids.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/5f0d0384b8bf36842372d4fa64b095a9cce83d379de860963422a428966fe4ca.brick.json` | Add-Ons/Brick_Large_Cubes/64x Cube.blb |  |
| Brick_Large_Cubes | `maps-pass-008/5f0d0384b8bf36842372d4fa64b095a9cce83d379de860963422a428966fe4ca.source.json` | Add-Ons/Brick_Large_Cubes/64x Cube.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/95519eac18caa7484e97280f46040a3163dac633b325b58522e2a1109175aafa.brick.json` | Add-Ons/Brick_Large_Cubes/32x Water.blb |  |
| Brick_Large_Cubes | `maps-pass-008/95519eac18caa7484e97280f46040a3163dac633b325b58522e2a1109175aafa.source.json` | Add-Ons/Brick_Large_Cubes/32x Water.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/ac28a92ef75728cb049674d642a3d490b275edfb6f6d690074a3a9fe83dc3ae8.brick.json` | Add-Ons/Brick_Large_Cubes/4x Cube.blb |  |
| Brick_Large_Cubes | `maps-pass-008/ac28a92ef75728cb049674d642a3d490b275edfb6f6d690074a3a9fe83dc3ae8.source.json` | Add-Ons/Brick_Large_Cubes/4x Cube.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/bb92864d21ded4939a7267da98e467ee963fbbe2121629d526e67a6189246511.brick.json` | Add-Ons/Brick_Large_Cubes/8x Cube.blb |  |
| Brick_Large_Cubes | `maps-pass-008/bb92864d21ded4939a7267da98e467ee963fbbe2121629d526e67a6189246511.source.json` | Add-Ons/Brick_Large_Cubes/8x Cube.blb (sidecar source.json) |  |
| Brick_Large_Cubes | `maps-pass-008/d759bae5d76a498c8baf17efeaad99068f234e2ac9f39be2e6d01e2fd08a2c73.brick.json` | Add-Ons/Brick_Large_Cubes/32x Cube.blb |  |
| Brick_Large_Cubes | `maps-pass-008/d759bae5d76a498c8baf17efeaad99068f234e2ac9f39be2e6d01e2fd08a2c73.source.json` | Add-Ons/Brick_Large_Cubes/32x Cube.blb (sidecar source.json) |  |
| decal_default | `avatar-pack-002/06fad6bf0eb5106be8be799cf1f272991dc9653f10918ae4b6cd62a2082f58bb.png` | add-ons/decal_default/space-new [Add-Ons/decal_default.zip::space-new.png] |  |
| decal_default | `avatar-pack-002/19719ec733981874d97a479f5c96c41b4d8f268193aa9c60763e45f12a47d6fb.png` | add-ons/decal_default/meme-mongler [Add-Ons/decal_default.zip::meme-mongler.png] |  |
| decal_default | `avatar-pack-002/2c8fd63c93ebe4ef6efd6c82d857b12c6db6e08bec6a7df581e74f8d634b0ee1.png` | add-ons/decal_default/space-nasa [Add-Ons/decal_default.zip::space-nasa.png] |  |
| decal_default | `avatar-pack-002/3819083490bd6f7f7265bc400ff9edb4b3b4c81f2cbd1940fc72894798a0fcf1.png` | add-ons/decal_default/mod-army [Add-Ons/decal_default.zip::mod-army.png] |  |
| decal_default | `avatar-pack-002/3a8acf6fd309970d0502caf0dd89dbe7455dbfb36a05803fcc15f4d4794ad47c.png` | add-ons/decal_default/medieval-lion [Add-Ons/decal_default.zip::medieval-lion.png] |  |
| decal_default | `avatar-pack-002/3d557edde26f05914ac3945eb62a7459822db0367a42f7a23ff846f0b9236e6a.png` | add-ons/decal_default/mod-suit [Add-Ons/decal_default.zip::mod-suit.png] |  |
| decal_default | `avatar-pack-002/4ca7ce2af133b2beac8bf07aaf4fda24d70fae5e7d7dad21a10d5d047a99989f.png` | add-ons/decal_default/medieval-tunic [Add-Ons/decal_default.zip::medieval-tunic.png] |  |
| decal_default | `avatar-pack-002/6844e4ada1e06799d50ced062d3c63ae87219db44e3930be7efdb7c084b940b9.png` | add-ons/decal_default/medieval-orly [Add-Ons/decal_default.zip::medieval-orly.png] |  |
| decal_default | `avatar-pack-002/6d70403eecda57e9030085af8ea940d60f1fabab225363ef0aa7bedb3c1782fe.png` | add-ons/decal_default/mod-daredevil [Add-Ons/decal_default.zip::mod-daredevil.png] |  |
| decal_default | `avatar-pack-002/9107eef50e12e54abce88ecec40411fc978aba5da31cfdd19181e0b598e783eb.png` | add-ons/decal_default/space-old [Add-Ons/decal_default.zip::space-old.png] |  |
| decal_default | `avatar-pack-002/9f7bc285888f3b455223d7d73c9e6a80378bbac07c676216067d8d56be73908a.png` | add-ons/decal_default/mod-pilot [Add-Ons/decal_default.zip::mod-pilot.png] |  |
| decal_default | `avatar-pack-002/bd8707a48e82611b5046b712c187d9d7f5844f0ff1d016916556b0ce958c243f.png` | add-ons/decal_default/mod-prisoner [Add-Ons/decal_default.zip::mod-prisoner.png] |  |
| decal_default | `avatar-pack-002/d5b3861a353b5b2fca874b907a5949849aab4c80229d89c9387bc7aeb0c56e34.png` | add-ons/decal_default/medieval-eagle [Add-Ons/decal_default.zip::medieval-eagle.png] |  |
| decal_default | `avatar-pack-002/e1de4d4648c0b55a034fcfb997c355b7981800b5c13598ad3e2bdce07b4051d3.png` | add-ons/decal_default/mod-police [Add-Ons/decal_default.zip::mod-police.png] |  |
| decal_default | `avatar-pack-002/e2eaf1fff232b3d12e9828e02a878fdc1b9eb45ffb0dfa82aa7ae542666c6e9e.png` | add-ons/decal_default/medieval-yarly [Add-Ons/decal_default.zip::medieval-yarly.png] |  |
| decal_default | `avatar-pack-002/e689637ecb7b1fa15713cabd86473c75dba6d8130c72593acdf4064383e03626.png` | add-ons/decal_default/medieval-rider [Add-Ons/decal_default.zip::medieval-rider.png] |  |
| ground_bedroom | `environments-001/0065f567802faec25973b02c372baba600cb1eded97d21abf5c1d36333c20abb.jpg` | add-ons/ground_bedroom/wood01.ground texture [Add-Ons/Ground_Bedroom/wood01.jpg] |  |
| ground_bedroom | `environments-001/0b6be6589a5ae63c741f1b6f93138d66ca2cf211da396fdaaf5a673d4952074b.jpg` | add-ons/ground_bedroom/particleboard.ground texture [Add-Ons/Ground_Bedroom/particleBoard.jpg] |  |
| ground_bedroom | `environments-001/361ae9fd2b689724c26967eaf08befc352e02ac2736355cd57747978fe415b20.jpg` | add-ons/ground_bedroom/zinc03.ground thumbnail [Add-Ons/Ground_Bedroom/zinc03-thumb.jpg] |  |
| ground_bedroom | `environments-001/49151ae193879bfc1ff69c3d8867adb71a24674990728769e74e026d7d84d0d5.jpg` | add-ons/ground_bedroom/ttasphalt01.ground texture [Add-Ons/Ground_Bedroom/TTasphalt01.jpg] |  |
| ground_bedroom | `environments-001/4ad5720abcd1f775dc2a453fd75d071de38f43ef8a7bcc11109995e4e90e2d9e.jpg` | add-ons/ground_bedroom/ttasphalt01.ground thumbnail [Add-Ons/Ground_Bedroom/TTasphalt01-thumb.jpg] |  |
| ground_bedroom | `environments-001/4cb9aaf2d5333adb0730146e25b0c68659d080cd5785162d29e3d1c8bc77030f.jpg` | add-ons/ground_bedroom/zinc03.ground texture [Add-Ons/Ground_Bedroom/zinc03.jpg] |  |
| ground_bedroom | `environments-001/671b1f3752f1846165c2e0f89b711fb76b1c38bd8e83a55b027d55ff64d91fd4.jpg` | add-ons/ground_bedroom/carpet1.ground texture [Add-Ons/Ground_Bedroom/carpet1.jpg] |  |
| ground_bedroom | `environments-001/79068da8226eb435070decc0620f5d24331fb8db03c8f77322ba5a320b96ae6b.jpg` | add-ons/ground_bedroom/ttcementblue01.ground thumbnail [Add-Ons/Ground_Bedroom/TTcementBlue01-thumb.jpg] |  |
| ground_bedroom | `environments-001/a98e15226c2aba1e10df950699dcc489afda6d5a93823f18516c4b950c40bd98.jpg` | add-ons/ground_bedroom/ttcementsand01.ground thumbnail [Add-Ons/Ground_Bedroom/TTcementSand01-thumb.jpg] |  |
| ground_bedroom | `environments-001/b45546e691c59b370351b4d0c18b97dc2695124a5856a77a21d582b6af424f91.jpg` | add-ons/ground_bedroom/ttcementsand01.ground texture [Add-Ons/Ground_Bedroom/TTcementSand01.jpg] |  |
| ground_bedroom | `environments-001/e367db55daf2b4a492c692974bd20fba562902277725a59d888923c14a51c311.jpg` | add-ons/ground_bedroom/carpet1.ground thumbnail [Add-Ons/Ground_Bedroom/carpet1-thumb.jpg] |  |
| ground_bedroom | `environments-001/e82421993d4544183b54a2a94a2956d5543b1e5db7d4b43489bda82787d4dad6.jpg` | add-ons/ground_bedroom/particleboard.ground thumbnail [Add-Ons/Ground_Bedroom/particleBoard-thumb.jpg] |  |
| ground_bedroom | `environments-001/eff01e5d0f98435f6cfcf4729baf1b61ab911aee5952e7b3e9bd7f074b5caddb.jpg` | add-ons/ground_bedroom/ttcementblue01.ground texture [Add-Ons/Ground_Bedroom/TTcementBlue01.jpg] |  |
| ground_bedroom | `environments-001/ff9318ad3463a76b0b0edb15b35dd48c4120cd8b9588e14150a3da715f0326b3.jpg` | add-ons/ground_bedroom/wood01.ground thumbnail [Add-Ons/Ground_Bedroom/wood01-thumb.jpg] |  |
| Map_Slate_Storm_Revised | `map-bundle-017/2feb784bf0284689c6a13257869af78863f01497c22f288f3f408c9ff84ed792.png` | Add-Ons/Map_Slate_Storm_Revised/clouds1.png |  |
| Map_Slate_Storm_Revised | `map-bundle-017/a37c3b0266b934638b1596584554d8c8d633b2802caed3428bbebd4e6e639a96.png` | Add-Ons/Map_Slate_Storm_Revised/clouds3.png |  |
| Map_Slate_Storm_Revised | `map-bundle-017/fde30cee6fd32116fa715e770aa079800452671a96d564cc290c35a1f1b36958.png` | Add-Ons/Map_Slate_Storm_Revised/clouds2.png |  |
| Map_Slate_Storm_Revised | `maps-pass-008/0dd869de91fafc9d5d044e924f2d502a483e2d193c610f17e64a1df45dc7a0c7.scene.json` | Add-Ons/Map_Slate_Storm_Revised/slateStormRevised.mis |  |
| Map_Slate_Storm_Revised | `maps-pass-008/0dd869de91fafc9d5d044e924f2d502a483e2d193c610f17e64a1df45dc7a0c7.source.json` | Add-Ons/Map_Slate_Storm_Revised/slateStormRevised.mis (sidecar source.json) |  |
| Map_Slate_Storm_Revised | `weather-pack-002/0f84f59789605c0a70a95fd62ab52ceff4637ef19805d9fcd0b77e442d738c7f.source` | Add-Ons/Map_Slate_Storm_Revised/water_splash.jpg |  |
| Map_Slate_Storm_Revised | `weather-pack-002/1717d2fcb376199b2890f456c1f890e373c86e23089069d1e8119a3738750bb5.source` | add-ons/map_slate_storm_revised/slatestormrevised.mis |  |
| Map_Slate_Storm_Revised | `weather-pack-002/41dba2b496e51a946abfa3e9ada2ac696df7682e101a6756cd1792ca6c63014e.source` | Add-Ons/Map_Slate_Storm_Revised/rain.jpg |  |
| Map_Slate_Storm_Revised | `weather-pack-002/818c37157b7323958072a6e626d78f7e85d4f9b84dec73ecb8fc637a1abfc6b5.source` | Add-Ons/Map_Slate_Storm_Revised/rain.alpha.jpg |  |
| Map_Slate_Storm_Revised | `weather-pack-002/bb5ba323848bba0d52998e6d99fce4f6c5d2888dbb0163fd9d4bf16509fffd7e.png` | add-ons/map_slate_storm_revised/rain |  |
| Map_Slate_Storm_Revised | `weather-pack-002/c328fec9e22e3d85648e720689d44888cf22e9b85c4618ab294d497f4068f786.source` | Add-Ons/Map_Slate_Storm_Revised/water_splash.alpha.jpg |  |
| Map_Slate_Storm_Revised | `weather-pack-002/e749ffdc5c9ccc506345ef147ce3d5b5f43ca657f767b181a7e171529e4cd4db.png` | add-ons/map_slate_storm_revised/water_splash |  |
| Map_Slate_Storm_Revised | `weather-pack-002/fa433b69568aef141d235aad6cc06858f182ef17823b5c5acf6dd7c5feb03fca.source` | Add-Ons/Map_Slate_Storm_Revised/rain.cs |  |
| ground_tt | `environments-001/1d38d1e5b06b93f84cd1f9d32ead93a0cecdcdc2c635c65f98ce928a77aea98a.jpg` | add-ons/ground_tt/grass.ground texture [Add-Ons/Ground_TT/grass.jpg] |  |
| ground_tt | `environments-001/3412e9d141ee2ebbb684ea75974ae6ce63f5fad2ecc7f832080f96b7334c19ab.jpg` | add-ons/ground_tt/grass.ground thumbnail [Add-Ons/Ground_TT/grass-thumb.jpg] |  |
| ground_tt | `environments-001/365bfeb0e3fdf436d1d5abe392cfd7f84875e423a1092116cc283291e60a72b9.jpg` | add-ons/ground_tt/gravelly-walk.ground thumbnail [Add-Ons/Ground_TT/gravelly-walk-thumb.jpg] |  |
| ground_tt | `environments-001/5037b66d26a1a32fb1a863d46b1eba4dabfce65478026c1452783027c9b50f19.jpg` | add-ons/ground_tt/cement-pebbled.ground thumbnail [Add-Ons/Ground_TT/cement-pebbled-thumb.jpg] |  |
| ground_tt | `environments-001/529d18c9458dbe1b95ba58dfcf52cc81940363321e962b628006caa5cc035bd3.jpg` | add-ons/ground_tt/cement-pebbled.ground texture [Add-Ons/Ground_TT/cement-pebbled.jpg] |  |
| ground_tt | `environments-001/b8d899b1e9073365789f27166dc5cdc78141e703c83e7a557ffc2fafee0cd82a.jpg` | add-ons/ground_tt/gravelly-walk.ground texture [Add-Ons/Ground_TT/gravelly-walk.jpg] |  |
| ground_tt | `environments-001/d7e5fb7b71ed7e61987e2ec77b5fa436062a596c81d3a0e544acce9fde99a202.jpg` | add-ons/ground_tt/dirt.ground thumbnail [Add-Ons/Ground_TT/dirt-thumb.jpg] |  |
| ground_tt | `environments-001/e72c37294d709f5939b86c8f6a8414ae3d7d2240b27e42e8368197596d6a259a.jpg` | add-ons/ground_tt/marble-tile.ground texture [Add-Ons/Ground_TT/marble-tile.jpg] |  |
| ground_tt | `environments-001/f55b206753a633ddb6ab5a90108ec793201d302b34258d1be4fbf08d5df79a41.jpg` | add-ons/ground_tt/marble-tile.ground thumbnail [Add-Ons/Ground_TT/marble-tile-thumb.jpg] |  |
| ground_tt | `environments-001/ffa6ae003a6760e0889c8ea42fce97c0b0c63cd84702adf8e03617f6d450d8fa.jpg` | add-ons/ground_tt/dirt.ground texture [Add-Ons/Ground_TT/dirt.jpg] |  |
| Map_Slate_Desert | `map-bundle-017/4277a766f566295dc78717a26f0be7099b335355e4357ffac29817f31569ba3a.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_1.jpg |  |
| Map_Slate_Desert | `map-bundle-017/7966704539e52e5e50967131f17023eb045179a7b96f006bda5502584b81e62e.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_3.jpg |  |
| Map_Slate_Desert | `map-bundle-017/b324164932f0af7d9366bc4370440ec79e67f4e1712db99e436cca59e4435b26.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_5.jpg |  |
| Map_Slate_Desert | `map-bundle-017/b543de3430c7eb03da20d17277bab9a55206bea5a50fccd28cfeefbd314a54d7.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_7.jpg |  |
| Map_Slate_Desert | `map-bundle-017/b7f2d789fa46a6e658dd247371c0c62cca376256bc6b262803aaa34df16c1b46.jpg` | Add-Ons/Map_Slate_Desert/2.jpg; Add-Ons/Map_Slate_Storm_Revised/2.jpg |  |
| Map_Slate_Desert | `map-bundle-017/ecad02b99b38e7511f5bb04384f2c88bdedf9df36b848f798cfffca8aa1569d3.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_4.jpg |  |
| Map_Slate_Desert | `map-bundle-017/fc33b0855d54d1c139cd4ec3fa73a39332b01ac7f4cbdae46c8f7243e9d96508.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_2.jpg |  |
| Map_Slate_Desert | `maps-pass-008/4e7812bb84b61c5fe51052b92050590e077ed98604125b00cba33be5f63a3012.scene.json` | Add-Ons/Map_Slate_Desert/slateDesert.mis |  |
| Map_Slate_Desert | `maps-pass-008/4e7812bb84b61c5fe51052b92050590e077ed98604125b00cba33be5f63a3012.source.json` | Add-Ons/Map_Slate_Desert/slateDesert.mis (sidecar source.json) |  |
| Map_Slopes | `map-bundle-017/19ec61a1c944251f0db72f16df07d178a6d253160d95f050c73d8325be32d072.jpg` | Add-Ons/Map_Slopes/TTgrass01snow; Add-Ons/Map_Slopes/TTgrass01snow.jpg |  |
| Map_Slopes | `map-bundle-017/29a15abfcede53a1eb86168002001e39bf21de08d0fe9434a7adbd3ea610c419.png` | Add-Ons/Map_Slopes/detail1; Add-Ons/Map_Slopes/detail1.png |  |
| Map_Slopes | `map-bundle-017/5cdd8c5c86a3da35aed4d40b8608ad676d4cdb90442018dbd229bb14b7db8ed3.jpg` | Add-Ons/Map_Slopes/TTicefrosty1; add-ons/map_slopes/tticefrosty1.jpg; Add-Ons/Map_Slopes/TTicefrosty1.jpg |  |
| Map_Slopes | `map-bundle-017/6362472b8cc2f0e879bcca0e19c0a753b05ff3d9a20b440263e1e19fee0ade73.jpg` | Add-Ons/Map_Slopes/TTdirt01rock; Add-Ons/Map_Slopes/TTdirt01rock.jpg |  |
| Map_Slopes | `maps-pass-008/39a9eb27ce005f8182da337cec8a09917c84954d83ce00eb0962bf5ef3777e0f.source.json` | Add-Ons/Map_Slopes/slopes.ter (sidecar source.json) |  |
| Map_Slopes | `maps-pass-008/39a9eb27ce005f8182da337cec8a09917c84954d83ce00eb0962bf5ef3777e0f.terrain.json` | Add-Ons/Map_Slopes/slopes.ter |  |
| Map_Slopes | `maps-pass-008/6617fd57b56337a02e57f10b0f3aa5e664e41770cbf3388b741f6c530d5727f3.scene.json` | Add-Ons/Map_Slopes/slopes.mis |  |
| Map_Slopes | `maps-pass-008/6617fd57b56337a02e57f10b0f3aa5e664e41770cbf3388b741f6c530d5727f3.source.json` | Add-Ons/Map_Slopes/slopes.mis (sidecar source.json) |  |
| Map_Slopes | `weather-pack-002/deaef72e8c572132a495a0f66d7e32327f2280c9da690f58a224f1632db45a23.source` | add-ons/map_slopes/slopes.mis |  |
| decal_jirue | `avatar-pack-002/00a1d19e2515ae4deb967be5e098f3c189d43120abfb0b6b96902bb13f224665.png` | add-ons/decal_jirue/hczombie [Add-Ons/decal_jirue.zip::hczombie.png] |  |
| decal_jirue | `avatar-pack-002/6a20ae792a2c1b27dd4099c6f1eea0213c5b6b7d182b6fa9e094390fb9eb5a6c.png` | add-ons/decal_jirue/alyx [Add-Ons/decal_jirue.zip::alyx.png] |  |
| decal_jirue | `avatar-pack-002/9328c46e92cf63ef6e27b56ef1de7dad68a4d814657e642c0538b345d7d52ad7.png` | add-ons/decal_jirue/dknight [Add-Ons/decal_jirue.zip::dknight.png] |  |
| decal_jirue | `avatar-pack-002/a9cfd96bd68fa26f1ffc9119cb6a7794e7d80a8c7c8f8fb3cf6cb409952e645c.png` | add-ons/decal_jirue/linktunic [Add-Ons/decal_jirue.zip::linktunic.png] |  |
| decal_jirue | `avatar-pack-002/ab6ffbdb7399f0372feb809d002870aa2a873606c159a6f3c6a9af23d1b3c7dc.png` | add-ons/decal_jirue/chef [Add-Ons/decal_jirue.zip::chef.png] |  |
| decal_jirue | `avatar-pack-002/c3ea98a3291a5cc2ba6ba5932b882db42e22b02dab5fbaf18bc3127239693d42.png` | add-ons/decal_jirue/archer [Add-Ons/decal_jirue.zip::archer.png] |  |
| decal_jirue | `avatar-pack-002/d4686b2a19aee451771b9b9e9b74ae4f4ada32b99e6594158598f3b3588b2dd0.png` | add-ons/decal_jirue/knight [Add-Ons/decal_jirue.zip::knight.png] |  |
| decal_jirue | `avatar-pack-002/f2aa5b4ea6fd236547f4dadcd279386f060af330249b62fef893a7b0b9145d11.png` | add-ons/decal_jirue/drkleiner [Add-Ons/decal_jirue.zip::drkleiner.png] |  |
| Map_Halloween_Slate | `map-bundle-017/09c90f361a3b7253e6a220dfc8469a7aa6a33fa49416a1966c4b0d4098fdc9b6.png` | Add-Ons/Map_Halloween_Slate/4.png |  |
| Map_Halloween_Slate | `map-bundle-017/636aab1a6f9f9bbf9db7a39fa01986ca416cadd8e0963a53ddebbe7763436789.png` | Add-Ons/Map_Halloween_Slate/5.png |  |
| Map_Halloween_Slate | `map-bundle-017/715f5ec7efde5d4f24827bb9ca6092dda35ee33ba4b8a75302778c8a30f7986c.png` | Add-Ons/Map_Halloween_Slate/2.png |  |
| Map_Halloween_Slate | `map-bundle-017/7c032a0ad1beea319a58d4d8c446b38a62e21128403cc1dd34077f52a0b0575c.png` | Add-Ons/Map_Halloween_Slate/3.png |  |
| Map_Halloween_Slate | `map-bundle-017/dd882a8441f99a7e18f57e5d5e8aace6f71cbdae33daac8b5c9f91431110c869.png` | Add-Ons/Map_Halloween_Slate/6.png |  |
| Map_Halloween_Slate | `map-bundle-017/e981f8f05bdcf722177d26e50b50194f285d00ecc49b832648ea96d5f3925f73.png` | Add-Ons/Map_Halloween_Slate/1.png |  |
| Map_Halloween_Slate | `maps-pass-008/50b4e3beb3df07393d015ebd688ece0621841660711eb3e94fcbc43735fe7ca7.scene.json` | Add-Ons/Map_Halloween_Slate/HalloweenSlate.mis |  |
| Map_Halloween_Slate | `maps-pass-008/50b4e3beb3df07393d015ebd688ece0621841660711eb3e94fcbc43735fe7ca7.source.json` | Add-Ons/Map_Halloween_Slate/HalloweenSlate.mis (sidecar source.json) |  |
| Map_Skylands | `map-bundle-017/2775e38476c7ca5cd2f4dab1888d5cb50210e59f208a35077bca6db0c21b3253.jpg` | Add-Ons/Map_Skylands/4_5.jpg |  |
| Map_Skylands | `map-bundle-017/573a4c8a80c32b2c7156271252f0bd82643e1494d3fa5794a2e6c637f2a95d59.jpg` | Add-Ons/Map_Skylands/4_4.jpg |  |
| Map_Skylands | `map-bundle-017/6efe32d4ecef5b4bbb56dbd6c9f7e43fc778253a51c8842f0000cc9b450ec1d6.jpg` | Add-Ons/Map_Skylands/4_6.jpg |  |
| Map_Skylands | `map-bundle-017/b847d7527916c80af2778c3904f21b63aafd0709de5c99e31e2b86e4022cfb2d.jpg` | Add-Ons/Map_Skylands/4_2.jpg |  |
| Map_Skylands | `map-bundle-017/df4787e6988cb1ba1475aa831be463109bf7a4c4e3a084fad575740c99023259.jpg` | Add-Ons/Map_Skylands/4_3.jpg |  |
| Map_Skylands | `map-bundle-017/fcce173c4bf4c7c3f86c7e47c35b55eae34006ae834876eb5dcdb01c5c208f18.jpg` | Add-Ons/Map_Skylands/4_1.jpg |  |
| Map_Skylands | `maps-pass-008/a2dfe8ad86250563339e2027edc4d24cf72bea982314e586f0db43f1486ef444.scene.json` | Add-Ons/Map_Skylands/skylands.mis |  |
| Map_Skylands | `maps-pass-008/a2dfe8ad86250563339e2027edc4d24cf72bea982314e586f0db43f1486ef444.source.json` | Add-Ons/Map_Skylands/skylands.mis (sidecar source.json) |  |
| Sky_Blue2 | `environments-001/06ba3d206b913c9dc695cf69aec92f857c6b42d5ded8701b44bafa2ccffef7a1.jpg` | add-ons/sky_blue2/blue2.dml face 2 [Add-Ons/Sky_Blue2/3.jpg] |  |
| Sky_Blue2 | `environments-001/4bdb849caaec236d74d8b779ade5701b98d7e8ee799fab7fbb3e8dee3e284a37.jpg` | Add-Ons/Sky_Blue2/7.jpg; Add-Ons/Sky_Skylands/7.jpg |  |
| Sky_Blue2 | `environments-001/53ea67f740e849ef6a76f56b952383863a64838358c132e20bbc38f215b4c973.jpg` | add-ons/sky_blue2/blue2.dml face 1 [Add-Ons/Sky_Blue2/2.jpg] |  |
| Sky_Blue2 | `environments-001/74d11b0fb277ede8be7701001a4a95a2e8eaea95cf4182264e6efef4af3e52b0.jpg` | add-ons/sky_blue2/blue2.dml thumbnail [Add-Ons/Sky_Blue2/Blue2-thumb.jpg] |  |
| Sky_Blue2 | `environments-001/78f00af88a8d3ba2894cfe10e39c59083ef6f7f51e634638cb7f45e2cf5b5bc0.jpg` | add-ons/sky_blue2/blue2.dml face 3 [Add-Ons/Sky_Blue2/4.jpg] |  |
| Sky_Blue2 | `environments-001/b31dda1a0011d33ae50f20290cd5780edacdd1ecd655cb3833de30c6c4822915.jpg` | add-ons/sky_blue2/blue2.dml face 5 [Add-Ons/Sky_Blue2/6.jpg] |  |
| Sky_Blue2 | `environments-001/df085818a54e9f870cbd6e320f9ec71560d1c2f98ca253ebd77f5f60e60f8bcf.jpg` | add-ons/sky_blue2/blue2.dml face 4 [Add-Ons/Sky_Blue2/5.jpg] |  |
| Sky_Blue2 | `environments-001/dfd05b3b7fff72669f94d961eb287be36a02afa24671ef934102f1d984133f7c.jpg` | add-ons/sky_blue2/blue2.dml face 0 [Add-Ons/Sky_Blue2/1.jpg] |  |
| Sky_Heat2 | `environments-001/01c216550f655059bf7259a882a4a434591bca9f0e2688386ce109f4358c564a.jpg` | add-ons/sky_heat2/heat2.dml face 3 [Add-Ons/Sky_Heat2/4.jpg] |  |
| Sky_Heat2 | `environments-001/177567a5965f586c5b70aa1fc56e0b2b58cbdd4808b2dca4e45195877e872ab2.jpg` | Add-Ons/Sky_Heat2/7.jpg |  |
| Sky_Heat2 | `environments-001/622f31112882d846684a8a64c46465ffa3872e984c3767e852911e02f23ff0b3.jpg` | add-ons/sky_heat2/heat2.dml thumbnail [Add-Ons/Sky_Heat2/heat2-thumb.jpg] |  |
| Sky_Heat2 | `environments-001/708ee61a698ada093a495dac06121ed97f9d670922d26ba72ba2bd3138b19f8b.jpg` | add-ons/sky_heat2/heat2.dml face 1 [Add-Ons/Sky_Heat2/2.jpg] |  |
| Sky_Heat2 | `environments-001/b614de79a163e5e969830b9d5fdf198a758f5cd5033a4c2cbd554de38844027c.jpg` | add-ons/sky_heat2/heat2.dml face 2 [Add-Ons/Sky_Heat2/3.jpg] |  |
| Sky_Heat2 | `environments-001/b6ec9b40c5a9c36c67798b58bf46d59dd6346eebf445e6627ea2b13eaa76046d.jpg` | add-ons/sky_heat2/heat2.dml face 5 [Add-Ons/Sky_Heat2/6.jpg] |  |
| Sky_Heat2 | `environments-001/d3dcc7c5b4870fc03f62ca80b124e7f8e889b43358bda346d74e14e0d20ea9de.jpg` | add-ons/sky_heat2/heat2.dml face 0 [Add-Ons/Sky_Heat2/1.jpg] |  |
| Sky_Heat2 | `environments-001/d44c1a43b480297a631b684bf256a09f3aed3a439277030f92c2e3dea3d7d947.jpg` | add-ons/sky_heat2/heat2.dml face 4 [Add-Ons/Sky_Heat2/5.jpg] |  |
| Sky_Slate_Desert | `environments-001/21a13259848f924fc02a23cd973cc791694327aff7634442bfb4196b31a7e2cb.png` | add-ons/sky_slate_desert/slate_desert.dml face 5 [Add-Ons/Sky_Slate_Desert/cloudy02_6.png] |  |
| Sky_Slate_Desert | `environments-001/4277a766f566295dc78717a26f0be7099b335355e4357ffac29817f31569ba3a.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 0 [Add-Ons/Sky_Slate_Desert/cloudy02_1.jpg] |  |
| Sky_Slate_Desert | `environments-001/7966704539e52e5e50967131f17023eb045179a7b96f006bda5502584b81e62e.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 2 [Add-Ons/Sky_Slate_Desert/cloudy02_3.jpg] |  |
| Sky_Slate_Desert | `environments-001/b324164932f0af7d9366bc4370440ec79e67f4e1712db99e436cca59e4435b26.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 4 [Add-Ons/Sky_Slate_Desert/cloudy02_5.jpg] |  |
| Sky_Slate_Desert | `environments-001/b543de3430c7eb03da20d17277bab9a55206bea5a50fccd28cfeefbd314a54d7.jpg` | Add-Ons/Sky_Slate_Desert/cloudy02_7.jpg |  |
| Sky_Slate_Desert | `environments-001/b90d2a287357fa724bfd223fedf8824fc3935a6e81f6f3b86ed15c867ba4762d.jpg` | add-ons/sky_slate_desert/slate_desert.dml thumbnail [Add-Ons/Sky_Slate_Desert/Slate_Desert-thumb.jpg] |  |
| Sky_Slate_Desert | `environments-001/ecad02b99b38e7511f5bb04384f2c88bdedf9df36b848f798cfffca8aa1569d3.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 3 [Add-Ons/Sky_Slate_Desert/cloudy02_4.jpg] |  |
| Sky_Slate_Desert | `environments-001/fc33b0855d54d1c139cd4ec3fa73a39332b01ac7f4cbdae46c8f7243e9d96508.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 1 [Add-Ons/Sky_Slate_Desert/cloudy02_2.jpg] |  |
| Sky_Spooky1 | `environments-001/053b510ac86d417eb448d65f5c05e0a6f06d0f2128d5ede008b9ccfa77108af4.jpg` | add-ons/sky_spooky1/spooky1.dml thumbnail [Add-Ons/Sky_Spooky1/Spooky1-thumb.jpg] |  |
| Sky_Spooky1 | `environments-001/188230f82cd29a31ec22f15a88a31e9ecc5911869d7c1c0a13dd28eb4a71e265.jpg` | Add-Ons/Sky_Spooky1/7.jpg |  |
| Sky_Spooky1 | `environments-001/1d90b43faa93b4a86aaf9dda88342fdf470a95c5e82560108b7c091f53507402.jpg` | add-ons/sky_spooky1/spooky1.dml face 4 [Add-Ons/Sky_Spooky1/5.jpg] |  |
| Sky_Spooky1 | `environments-001/945953fa96aaadf44b2140ad2359ff7a3c08e9910c6c328cb19076a5c9aa8287.jpg` | add-ons/sky_spooky1/spooky1.dml face 0 [Add-Ons/Sky_Spooky1/2.jpg] |  |
| Sky_Spooky1 | `environments-001/a188c14fff25dff54c738b5305042e87d34fc818ac98c9c3fb9aca039c4d8e9a.jpg` | add-ons/sky_spooky1/spooky1.dml face 3 [Add-Ons/Sky_Spooky1/1.jpg] |  |
| Sky_Spooky1 | `environments-001/a537800da79406cc302fd52f0a010085992df5de40a9c1e6c80436316d1f8eca.jpg` | add-ons/sky_spooky1/spooky1.dml face 1 [Add-Ons/Sky_Spooky1/3.jpg] |  |
| Sky_Spooky1 | `environments-001/dc61f61b9edcd47b8d17fd0c8ab9f883bd30ca50498fd19ec1181b8943eea923.jpg` | add-ons/sky_spooky1/spooky1.dml face 5 [Add-Ons/Sky_Spooky1/6.jpg] |  |
| Sky_Spooky1 | `environments-001/f9d85602853545a76a46f4424f039c2456036b170e4d35b297d5e3dc8d5104ce.jpg` | add-ons/sky_spooky1/spooky1.dml face 2 [Add-Ons/Sky_Spooky1/4.jpg] |  |
| Sky_Spooky3 | `environments-001/2d9e4449b663a27e8e4f516f1323d2cb3f4c2f990c610f3df65b0e52710ae1a5.jpg` | add-ons/sky_spooky3/spooky3.dml face 1 [Add-Ons/Sky_Spooky3/2.jpg] |  |
| Sky_Spooky3 | `environments-001/3c50fe26e368c416ee4b0b7ee600fc236a1bf38d2ec7b9e3a610eca0a0bf5a3d.jpg` | add-ons/sky_spooky3/spooky3.dml face 3 [Add-Ons/Sky_Spooky3/4.jpg] |  |
| Sky_Spooky3 | `environments-001/89293cdcccd980322d899809edad7f7ff6049979bb2cd7cb96879964864be295.jpg` | add-ons/sky_spooky3/spooky3.dml face 0 [Add-Ons/Sky_Spooky3/1.jpg] |  |
| Sky_Spooky3 | `environments-001/a3d3d9b1871756adb3b9906481bf98ced680d3253e522dd0994a0d1ac2c520c4.jpg` | add-ons/sky_spooky3/spooky3.dml face 2 [Add-Ons/Sky_Spooky3/3.jpg] |  |
| Sky_Spooky3 | `environments-001/c0a680981f8aef6eae48c6da7ad8590d51bcb05c62661b5d74f4bbc688c77c75.jpg` | add-ons/sky_spooky3/spooky3.dml face 4 [Add-Ons/Sky_Spooky3/5.jpg] |  |
| Sky_Spooky3 | `environments-001/c8d4aa1e4fedb84f647f9375aea0efca04c18a0ba877601b636aeaeb1cba5071.jpg` | add-ons/sky_spooky3/spooky3snow.dml thumbnail [Add-Ons/Sky_Spooky3/Spooky3Snow-thumb.jpg] |  |
| Sky_Spooky3 | `environments-001/ef78d1481f91794e6b3d6ee97017bd8a0e06fc54f89627bf22b42317f91cb1f2.jpg` | add-ons/sky_spooky3/spooky3.dml thumbnail [Add-Ons/Sky_Spooky3/Spooky3-thumb.jpg] |  |
| Sky_Spooky3 | `environments-001/f914cec6bfeaa00e1bc3e093feed62e1860024f869ea9fb32d3097f18cc0c84d.jpg` | Add-Ons/Sky_Spooky3/7.jpg |  |
| Sky_Sunset | `environments-001/281bba0b4c50939b1db9f446074a6276c2cbb76ae66fc338682abdca519d210d.jpg` | add-ons/sky_sunset/sunset.dml face 4 [Add-Ons/Sky_Sunset/sunset5.jpg] |  |
| Sky_Sunset | `environments-001/2e10c022ca97d03e31b9efa4e9b70f2c02f340dd7f8963577a0e048d39939471.jpg` | add-ons/sky_sunset/sunset.dml face 2 [Add-Ons/Sky_Sunset/sunset1.jpg] |  |
| Sky_Sunset | `environments-001/4ce1e72d968fd7d53a7f532351bacacfaa6a8a258d4467d335b1bce6d6168692.jpg` | Add-Ons/Sky_Sunset/sunset6.jpg |  |
| Sky_Sunset | `environments-001/504c0e10d520a31b17cf31f994f1011be0e485ee81aa0b33a807df842c74a836.jpg` | add-ons/sky_sunset/sunset.dml face 0 [Add-Ons/Sky_Sunset/sunset3.jpg] |  |
| Sky_Sunset | `environments-001/83fcf1163bfd197d96ba02c323087d11574d7210a0e945d071d398a1d5b5a24e.jpg` | add-ons/sky_sunset/sunset.dml thumbnail [Add-Ons/Sky_Sunset/Sunset-thumb.jpg] |  |
| Sky_Sunset | `environments-001/bad49207df5b7c2202f5548667ad3346ffbf14c256a2c69a1aef732a8db5cc15.jpg` | add-ons/sky_sunset/sunset.dml face 3 [Add-Ons/Sky_Sunset/sunset4.jpg] |  |
| Sky_Sunset | `environments-001/ef5ee7a9736dc2c4b22303a129cfa3943219e401705d4358cd7fcba60d56f329.jpg` | add-ons/sky_sunset/sunset.dml face 5 [Add-Ons/Sky_Sunset/default.jpg] |  |
| Sky_Sunset | `environments-001/f00abe46fbd41a758c9648874071d1e6c93f875e53683bd47bdd6d600b73d235.jpg` | add-ons/sky_sunset/sunset.dml face 1 [Add-Ons/Sky_Sunset/sunset2.jpg] |  |
| sky_halloween | `environments-001/09c90f361a3b7253e6a220dfc8469a7aa6a33fa49416a1966c4b0d4098fdc9b6.png` | add-ons/sky_halloween/halloween.dml face 3 [Add-Ons/Sky_Halloween/4.png] |  |
| sky_halloween | `environments-001/636aab1a6f9f9bbf9db7a39fa01986ca416cadd8e0963a53ddebbe7763436789.png` | add-ons/sky_halloween/halloween.dml face 4 [Add-Ons/Sky_Halloween/5.png] |  |
| sky_halloween | `environments-001/715f5ec7efde5d4f24827bb9ca6092dda35ee33ba4b8a75302778c8a30f7986c.png` | add-ons/sky_halloween/halloween.dml face 1 [Add-Ons/Sky_Halloween/2.png] |  |
| sky_halloween | `environments-001/7c032a0ad1beea319a58d4d8c446b38a62e21128403cc1dd34077f52a0b0575c.png` | add-ons/sky_halloween/halloween.dml face 2 [Add-Ons/Sky_Halloween/3.png] |  |
| sky_halloween | `environments-001/b51c238ef0b5f2866349d656f3973a5036b099f33cffeaba796ecaaf7f4976e6.jpg` | add-ons/sky_halloween/halloween.dml thumbnail [Add-Ons/Sky_Halloween/halloween-thumb.jpg] |  |
| sky_halloween | `environments-001/dd882a8441f99a7e18f57e5d5e8aace6f71cbdae33daac8b5c9f91431110c869.png` | add-ons/sky_halloween/halloween.dml face 5 [Add-Ons/Sky_Halloween/6.png] |  |
| sky_halloween | `environments-001/e981f8f05bdcf722177d26e50b50194f285d00ecc49b832648ea96d5f3925f73.png` | add-ons/sky_halloween/halloween.dml face 0 [Add-Ons/Sky_Halloween/1.png] |  |
| sky_skylands | `environments-001/2775e38476c7ca5cd2f4dab1888d5cb50210e59f208a35077bca6db0c21b3253.jpg` | add-ons/sky_skylands/skylands.dml face 0 [Add-Ons/Sky_Skylands/4_5.jpg] |  |
| sky_skylands | `environments-001/573a4c8a80c32b2c7156271252f0bd82643e1494d3fa5794a2e6c637f2a95d59.jpg` | add-ons/sky_skylands/skylands.dml face 1 [Add-Ons/Sky_Skylands/4_4.jpg] |  |
| sky_skylands | `environments-001/6efe32d4ecef5b4bbb56dbd6c9f7e43fc778253a51c8842f0000cc9b450ec1d6.jpg` | add-ons/sky_skylands/skylands.dml face 5 [Add-Ons/Sky_Skylands/4_6.jpg] |  |
| sky_skylands | `environments-001/a003d8acded5b64ade42d3f690a7827b4912ee5b58751a8062ef389d6295788a.jpg` | add-ons/sky_skylands/skylands.dml thumbnail [Add-Ons/Sky_Skylands/Skylands-thumb.jpg] |  |
| sky_skylands | `environments-001/b847d7527916c80af2778c3904f21b63aafd0709de5c99e31e2b86e4022cfb2d.jpg` | add-ons/sky_skylands/skylands.dml face 3 [Add-Ons/Sky_Skylands/4_2.jpg] |  |
| sky_skylands | `environments-001/df4787e6988cb1ba1475aa831be463109bf7a4c4e3a084fad575740c99023259.jpg` | add-ons/sky_skylands/skylands.dml face 2 [Add-Ons/Sky_Skylands/4_3.jpg] |  |
| sky_skylands | `environments-001/fcce173c4bf4c7c3f86c7e47c35b55eae34006ae834876eb5dcdb01c5c208f18.jpg` | add-ons/sky_skylands/skylands.dml face 4 [Add-Ons/Sky_Skylands/4_1.jpg] |  |
| Sky_Slate_Storm | `environments-001/2feb784bf0284689c6a13257869af78863f01497c22f288f3f408c9ff84ed792.png` | Add-Ons/Sky_Slate_Storm/clouds1.png |  |
| Sky_Slate_Storm | `environments-001/70b1a50f03fd5b856f657380a11220f16ece139c2eb0a84e305e6a422d2e6bba.jpg` | add-ons/sky_slate_storm/slate_storm.dml thumbnail [Add-Ons/Sky_Slate_Storm/Slate_Storm-thumb.jpg] |  |
| Sky_Slate_Storm | `environments-001/9fe527950686043d4e71d5c6bb01fedf9bd9ac1a2c80202f5eaadba2b2234f8c.png` | Add-Ons/Sky_Slate_Storm/water_splash.png |  |
| Sky_Slate_Storm | `environments-001/a37c3b0266b934638b1596584554d8c8d633b2802caed3428bbebd4e6e639a96.png` | Add-Ons/Sky_Slate_Storm/clouds3.png |  |
| Sky_Slate_Storm | `environments-001/b7f2d789fa46a6e658dd247371c0c62cca376256bc6b262803aaa34df16c1b46.jpg` | add-ons/sky_slate_storm/slate_storm.dml face 0 [Add-Ons/Sky_Slate_Storm/2.jpg] |  |
| Sky_Slate_Storm | `environments-001/f44f4764d4727c0d3fe61f1cfc74a080d187d57af9b6b132ba4b8554767f5271.png` | Add-Ons/Sky_Slate_Storm/rain.png |  |
| Sky_Slate_Storm | `environments-001/fde30cee6fd32116fa715e770aa079800452671a96d564cc290c35a1f1b36958.png` | Add-Ons/Sky_Slate_Storm/clouds2.png |  |
| face_jirue | `avatar-pack-002/368b403aa746e96d816b1df3c2defcd6479afbab45c6cfa12e6db8d3e93849d0.png` | add-ons/face_jirue/chefsmiley [Add-Ons/face_jirue.zip::chefsmiley.png] |  |
| face_jirue | `avatar-pack-002/6e9188ed4b4df17edfe41103948142a0d7833026b71a0c87dcad53a7d6d3c637.png` | add-ons/face_jirue/brownsmiley [Add-Ons/face_jirue.zip::brownsmiley.png] |  |
| face_jirue | `avatar-pack-002/8832f5758a0197ccb1675a00bbc6227dd192ba779bf50b551604cc0123e76a63.png` | add-ons/face_jirue/orc [Add-Ons/face_jirue.zip::orc.png] |  |
| face_jirue | `avatar-pack-002/c88ce79be952f6835fb504d631413ea9f8cc3fa6ad0e2d2c4722fcbb9a193d8e.png` | add-ons/face_jirue/kleinersmiley [Add-Ons/face_jirue.zip::kleinersmiley.png] |  |
| face_jirue | `avatar-pack-002/f853c61ba2dc161413befbeb10a88eb6624ca7edab795af7788b306505dfb5e4.png` | add-ons/face_jirue/male07smiley [Add-Ons/face_jirue.zip::male07smiley.png] |  |
| Map_Slate | `maps-pass-008/880337b955955b4a7fd6d2c86849aa5edeffc0db74b3dc81380d981c177b0881.scene.json` | Add-Ons/Map_Slate/slate.mis |  |
| Map_Slate | `maps-pass-008/880337b955955b4a7fd6d2c86849aa5edeffc0db74b3dc81380d981c177b0881.source.json` | Add-Ons/Map_Slate/slate.mis (sidecar source.json) |  |
| Map_Slate | `maps-pass-008/d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.interior.json` | Add-Ons/Map_Slate/slate.dif |  |
| Map_Slate | `maps-pass-008/d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.source.dif` | Add-Ons/Map_Slate/slate.dif (sidecar source.dif) |  |
| Map_Slate | `maps-pass-008/d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.source.json` | Add-Ons/Map_Slate/slate.dif (sidecar source.json) |  |
| Map_BedroomDark | `maps-pass-008/35d71857a49c072e365652c63a905669b9c7df6fb64815b94d4649a7b4b1f0bd.scene.json` | Add-Ons/Map_BedroomDark/bedroomDark.mis |  |
| Map_BedroomDark | `maps-pass-008/35d71857a49c072e365652c63a905669b9c7df6fb64815b94d4649a7b4b1f0bd.source.json` | Add-Ons/Map_BedroomDark/bedroomDark.mis (sidecar source.json) |  |
| Map_BedroomDark | `maps-pass-008/fa96bbe1946bee63e0ec72a1b8010e9a336bc2f51ddbd0d1421c9a985fcf213e.source.json` | Add-Ons/Map_BedroomDark/bedroomDark.ter (sidecar source.json) |  |
| Map_BedroomDark | `maps-pass-008/fa96bbe1946bee63e0ec72a1b8010e9a336bc2f51ddbd0d1421c9a985fcf213e.terrain.json` | Add-Ons/Map_BedroomDark/bedroomDark.ter |  |
| Map_KitchenDark | `maps-pass-008/15560c2aadee77093866b04ff56f2ddc0e94d3a42d766fae53c10038d24f1e70.source.json` | Add-Ons/Map_KitchenDark/kitchenDark.ter (sidecar source.json) |  |
| Map_KitchenDark | `maps-pass-008/15560c2aadee77093866b04ff56f2ddc0e94d3a42d766fae53c10038d24f1e70.terrain.json` | Add-Ons/Map_KitchenDark/kitchenDark.ter |  |
| Map_KitchenDark | `maps-pass-008/521a687a3935c4a7259434c2dc9402bdb3773e996a0ec01083be134e76ece23d.scene.json` | Add-Ons/Map_KitchenDark/kitchenDark.mis |  |
| Map_KitchenDark | `maps-pass-008/521a687a3935c4a7259434c2dc9402bdb3773e996a0ec01083be134e76ece23d.source.json` | Add-Ons/Map_KitchenDark/kitchenDark.mis (sidecar source.json) |  |
| Brick_Teledoor | `events-pack-002/25b96cec999db74bb0b02bcee2bd34b4225c40d89a6474124704aedd9423a52d.source` | Add-Ons/Brick_Teledoor/server.cs |  |
| Brick_Teledoor | `maps-pass-008/85f3d87d9b36a868f5de920b68a03be327621d3cd66639061b22add64be48cbc.brick.json` | Add-Ons/Brick_Teledoor/teledoor.blb |  |
| Brick_Teledoor | `maps-pass-008/85f3d87d9b36a868f5de920b68a03be327621d3cd66639061b22add64be48cbc.source.json` | Add-Ons/Brick_Teledoor/teledoor.blb (sidecar source.json) |  |
| sky_blank | `environments-001/1d579c3c694d45c8d63e7cf652614ecf8b3db7cf675296d5de3e89fcc6b93a3a.jpg` | add-ons/sky_blank/white.dml thumbnail [Add-Ons/Sky_Blank/white-thumb.jpg] |  |
| sky_blank | `environments-001/9d8f692183ee8d07dd5f83e8131180100af07239856537872afa1439fff80776.jpg` | add-ons/sky_blank/defaultdaycycle.dml thumbnail [Add-Ons/Sky_Blank/defaultDayCycle-thumb.jpg] |  |
| sky_blank | `environments-001/b68de61392c506377e0d673fa36e239a47b67e603bdcb9cbf61d4ddbcd9722ff.png` | add-ons/sky_blank/defaultdaycycle.dml face 0 [Add-Ons/Sky_Blank/white.png] |  |
| Brick_Checkpoint | `maps-pass-008/86a9054877bbffdecf20593ac8f5fc761b9ab535dc1a43d62d54c05597f277dd.brick.json` | Add-Ons/Brick_Checkpoint/checkpoint.blb |  |
| Brick_Checkpoint | `maps-pass-008/86a9054877bbffdecf20593ac8f5fc761b9ab535dc1a43d62d54c05597f277dd.source.json` | Add-Ons/Brick_Checkpoint/checkpoint.blb (sidecar source.json) |  |
| decal_worm | `avatar-pack-002/47030df178ab21ae23dd93f32d7ad30f7f527d187c4ee731dfe59745fc86f370.png` | add-ons/decal_worm/worm-sweater [Add-Ons/decal_worm.zip::worm-sweater.png] |  |
| decal_worm | `avatar-pack-002/7f9a549c383bd5272f6d9f92f12133ebfe2afb249d058c1e77da48c8e12aeaca.png` | add-ons/decal_worm/worm_engineer [Add-Ons/decal_worm.zip::worm_engineer.png] |  |
| face_mythbusters | `avatar-pack-002/501e67fc9f0d480ac52effe158e05421365371fbc21f6d8b1c91f8036155d807.png` | add-ons/face_mythbusters/jamie [Add-Ons/face_mythbusters.zip::jamie.png] |  |
| face_mythbusters | `avatar-pack-002/da6d3063d2afbff05f8a2f8bf31b74e782d59c9b02f85cffbaa9a44840c4a603.png` | add-ons/face_mythbusters/adamsavage [Add-Ons/face_mythbusters.zip::adamsavage.png] |  |
| ground_lava | `environments-001/8fcef1f330fe19f5d0f5244dee0582f50dcc943d08412fdef3c76026d9e0d497.png` | add-ons/ground_lava/groundlava.ground texture [Add-Ons/Ground_Lava/groundLava.png] |  |
| ground_lava | `environments-001/d0e13a622640b655e32bf17877ecab0bec10432e1ef76f23c095ea93fcba75c2.jpg` | add-ons/ground_lava/groundlava.ground thumbnail [Add-Ons/Ground_Lava/groundLava-thumb.jpg] |  |
| ground_plate | `environments-001/0977901e649325fc98a2760381f1fc68fa185d71a25c806df1e8d09f61b2319e.png` | add-ons/ground_plate/plate.ground texture [Add-Ons/Ground_Plate/plate.png] |  |
| ground_plate | `environments-001/1837110b61f79c37c43ae8b243623be723376bfab963b46fe39fe2f36bae912f.jpg` | add-ons/ground_plate/plate.ground thumbnail [Add-Ons/Ground_Plate/plate-thumb.jpg] |  |
| Map_Construct | `maps-pass-008/7febf448c6f92ce13e91d34d31e70ecb443598bfc0e98f6c02e230db4c45fe1c.scene.json` | Add-Ons/Map_Construct/construct.mis |  |
| Map_Construct | `maps-pass-008/7febf448c6f92ce13e91d34d31e70ecb443598bfc0e98f6c02e230db4c45fe1c.source.json` | Add-Ons/Map_Construct/construct.mis (sidecar source.json) |  |
| Map_Destruct | `maps-pass-008/2ae682701af76a4ab7f0f990a64109a15aa7337691819d9b1ade7e5c24200e82.scene.json` | Add-Ons/Map_Destruct/destruct.mis |  |
| Map_Destruct | `maps-pass-008/2ae682701af76a4ab7f0f990a64109a15aa7337691819d9b1ade7e5c24200e82.source.json` | Add-Ons/Map_Destruct/destruct.mis (sidecar source.json) |  |
| Map_Slate_Sea_Revised | `maps-pass-008/6779b740bfb59338e816a1cc5a83bdcc40cd1dc8fbae480fe5ee200d6d850592.scene.json` | Add-Ons/Map_Slate_Sea_Revised/slateSeaRevised.mis |  |
| Map_Slate_Sea_Revised | `maps-pass-008/6779b740bfb59338e816a1cc5a83bdcc40cd1dc8fbae480fe5ee200d6d850592.source.json` | Add-Ons/Map_Slate_Sea_Revised/slateSeaRevised.mis (sidecar source.json) |  |
| Water_Default | `environments-001/3561ebd5ec0fb1295ed24688b8aabda6799a9faf8e9664296e957624834a9c84.jpg` | Add-Ons/Water_Default/TSwater1.jpg |  |
| Water_Default | `environments-001/a159e5159df5ddf17a610c3db6c547fb60d0e14763f6f2f2868668b5e2264498.jpg` | add-ons/water_default/default.water thumbnail [Add-Ons/Water_Default/default-thumb.jpg] |  |
| Water_Lava | `environments-001/bb37cabf06423b3e720ba35538bc27681530f7d1588278f5ea7a7c55548c2fec.jpg` | add-ons/water_lava/lava.water thumbnail [Add-Ons/Water_Lava/lava-thumb.jpg] |  |
| Water_Lava | `environments-001/d76bd999c5d66ac28bb4c7457c937d9e12d5a2fbc471a0add8639d7cb32977e6.png` | Add-Ons/Water_Lava/Lava.png |  |
| decal_hoodie | `avatar-pack-002/10cb189671587cbc5827a3efd5dba329eb40cfa5f9983c8b741f79110c7cef65.png` | add-ons/decal_hoodie/hoodie [Add-Ons/decal_hoodie.zip::hoodie.png] |  |
| ground_white | `environments-001/5ec359b71f6f420f38809896117688be8d13dde433a5a9715bc13afb8c7056fa.png` | add-ons/ground_white/white.ground texture [Add-Ons/Ground_White/white.png] |  |
| sky_limbo | `environments-001/581c35ff9129c086c9bc307d77516392ad6c7bbf599d9a34bc5359aff35c3ffe.jpg` | add-ons/sky_limbo/limbo.dml thumbnail [Add-Ons/Sky_Limbo/limbo-thumb.jpg] |  |
| water_brick | `environments-001/eccef689ba9f713baeef7d773e271e753712f2c52fba0b0951ccb8bee7bf4a1f.jpg` | add-ons/water_brick/brick.water thumbnail [Add-Ons/Water_Brick/brick-thumb.jpg] |  |
| Water_White | `environments-001/4997b91a1e87de894a0b77d6d38d2dad3e94fd3399e1a4201f6d21c63bc78b7b.png` | Add-Ons/Water_White/white.png |  |

</details>

## Notable findings

- **7 orphan `.bls` provenance copies** in `worlds-pass-006/provenance/` whose stems match no world
  save or bundled world; they are content-addressed copies of original `.bls` files whose names are
  not recorded anywhere in the pack.
- **`fadd1963….world.json`** (the bundled `Slate/Soccer 2v2` world) is not valid UTF-8 (byte `0xb5`
  at offset 15); tooling that reads it as UTF-8 will fail. Everything else in the pack parses.
- **`events-pack-002`** keeps script-source copies for Add-On scripts, including
  `Add-Ons/Item_Key/server.cs` — family content in base attributed to `family`.
- **`weather-pack-002`** keeps `.source` copies of `native/map-bundle/…` inputs (its own provenance,
  not live references).
- **map-bundle lighting bakes** (~708 files) are Bri-generated lightmap textures named by
  `<map.mis>/<section> node<n> slot<m>`; they have no original Blockland file and are not move
  candidates.
- **Cross-pack entanglement**: addon folders reference their own byte-copies by the same hashed
  basename as base files (e.g. `vehicle_horse/assets/models/<stem>.clips.json` vs the
  `maps-pass-008` original), so a base-side rename would desynchronize names between base and
  folders without any functional gain.

## Per-pack full inventory

All 2,903 files. `real name` is `—` for files that already carry a real name.

<details><summary>`audio-pack-002` — 116 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `README.md` | — | bri-native | — |  |
| `clips/01a2b7bf9b50050f64143110bfdcd5758bb339c4931d00333c60072f250ee105.wav` | v20/clip/base/data/sound/clickplant.wav [base/data/sound/clickPlant.wav] | v20-derived | own-pack only |  |
| `clips/01d083e36b36de046205d190ffbf98e876565ed3a4b1182b272c2aba6e747b7f.wav` | v20/clip/base/data/sound/clickmove.wav [base/data/sound/clickMove.wav] | v20-derived | own-pack only |  |
| `clips/050977583edcf2c37690e1ee3c2c522a48a49b55ab812b2e3ca167017cd3acc2.wav` | v20/clip/base/data/sound/clicksupermove.wav [base/data/sound/clickSuperMove.wav] | v20-derived | own-pack only |  |
| `clips/097aa1c55f2ce8aa132a801dff5e37890eb0acb87c1c1b2a60d5ac375f7b4559.wav` | v20/clip/add-ons/vehicle_pirate_cannon/whistle.wav [Add-Ons/Vehicle_Pirate_Cannon/whistle.wav] | family: Vehicle_Pirate_Cannon | own-pack only |  |
| `clips/0cbcc9e9c6aa1e0cbd9f352fdcc55713a952ea052fe90414a7d01e9538c00a8c.wav` | v20/clip/add-ons/weapon_gun/gunshot1.wav [Add-Ons/Weapon_Gun/gunShot1.wav] | family: Weapon_Gun | own-pack only |  |
| `clips/0f61ac81a7b93da8c43286716388cb3e6783551eaef8e6a0a0f91403c12710ec.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_10.wav [base/data/sound/notes/Synth 4/Synth4_10.WAV] | v20-derived | own-pack only |  |
| `clips/0f8daa6b60884d80a7de2821b1c291fd2bb61e9e70cd130d8d6a3f97fa379bb4.wav` | v20/clip/add-ons/projectile_gravityrocket/rocketloop.wav [Add-Ons/Projectile_GravityRocket/rocketLoop.wav; Add-Ons/Weapon_Rocket_Launcher/rocketLoop.wav] | family: Projectile_GravityRocket | own-pack only |  |
| `clips/10c55dea0683754afad0f151cd31bf2ed1f9bc7dcab0877739d11ec29782fb24.wav` | v20/clip/add-ons/weapon_bow/bowfire.wav [Add-Ons/Weapon_Bow/bowFire.wav] | family: Weapon_Bow | own-pack only |  |
| `clips/1209efda156ccc912c3c857a05c6792e295f9c68ebf86b270a90a4a302353187.wav` | v20/clip/add-ons/sound_beeps/beep_no.wav [Add-Ons/Sound_Beeps/Beep_No.wav] | v20-derived | own-pack only |  |
| `clips/128a8125a3783c52d0373315abf19da9764d51cea66eb2a71dfda86e3f2a3efa.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_02.wav [base/data/sound/notes/Synth 4/Synth4_02.WAV] | v20-derived | own-pack only |  |
| `clips/14ffce07ffc046f35e5df05ad8c8540ea5a2b2bf1ca0051f2702f79c2c09cfb6.wav` | v20/clip/add-ons/weapon_sword/sworddraw.wav [Add-Ons/Weapon_Sword/swordDraw.wav] | family: Weapon_Sword | own-pack only |  |
| `clips/190bfe1d71c2252494afb2bcbd36ae8c45aaa1f3263977855f659584eda0308a.wav` | v20/clip/add-ons/sound_phone/phone_tone_1.wav [Add-Ons/Sound_Phone/Phone_Tone_1.wav] | v20-derived | own-pack only |  |
| `clips/1b26245634dd4f1176c0e5b5bd9925583465ff29331aaefe3696327386d20e7d.ogg` | v20/clip/add-ons/music/icy.ogg [Add-Ons/Music/Icy.ogg] | v20-derived | own-pack only |  |
| `clips/1b73406b72eb574fb88e38c652f670584125084601bf7c52f1b73eb8f4be6eb7.wav` | v20/clip/base/data/sound/weaponswitch.wav [base/data/sound/weaponSwitch.wav] | v20-derived | own-pack only |  |
| `clips/1e3982962c106ccc5f4e127aa6101a821429416975b02fc5261031f3d76fe944.ogg` | v20/clip/add-ons/music/bass_3.ogg [Add-Ons/Music/Bass_3.ogg] | v20-derived | own-pack only |  |
| `clips/1e3e22b46956fec605480870171b4452505c5e88f321a4576481df06d66c693a.wav` | v20/clip/base/data/sound/wandhit.wav [base/data/sound/wandhit.wav] | v20-derived | own-pack only |  |
| `clips/202d3212f81282351cf5a42711154fe9a5eac7d981f13a5637a437d1f523e033.wav` | v20/clip/add-ons/sound_phone/phone_tone_4.wav [Add-Ons/Sound_Phone/Phone_Tone_4.wav] | v20-derived | own-pack only |  |
| `clips/254ea46bf0dbcec1cf1989da3742f95131965a039d24db6e08c44a5f04bd6bfb.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_08.wav [base/data/sound/notes/Synth 4/Synth4_08.WAV] | v20-derived | own-pack only |  |
| `clips/2ebac9bf5c642415ddf2315af000acff9025dd5cc087c8172b397ee39c3dd3e7.wav` | v20/clip/add-ons/sound_beeps/beep_denied.wav [Add-Ons/Sound_Beeps/Beep_Denied.wav] | v20-derived | own-pack only |  |
| `clips/30b7908026c8194171a261739315723d3b58898dac5aa3c92acf08cae27c111e.wav` | v20/clip/add-ons/projectile_radio_wave/radiowavetravel.wav [Add-Ons/Projectile_Radio_Wave/radioWaveTravel.wav] | family: Projectile_Radio_Wave | own-pack only |  |
| `clips/31ff4fb07aba717e3e7f9e502203f1ff024d19ad01ee662b86cedd2beb258592.wav` | v20/clip/add-ons/system_returntoblockland/sounds/beep1.wav [Add-Ons/System_ReturnToBlockland/sounds/RTB_ircPM.wav; Add-Ons/System_ReturnToBlockland/sounds/beep1.wav] | v20-derived | own-pack only |  |
| `clips/33304cd7d745f6b96f9a503284dbf63f05af3b68f876007edd5b8f976e6c40ba.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_03.wav [base/data/sound/notes/Synth 4/Synth4_03.WAV] | v20-derived | own-pack only |  |
| `clips/344a0316433ed134a439144586e90b61749c23864be178176d72338f4266f09d.wav` | v20/clip/base/data/sound/uploadend.wav [base/data/sound/uploadEnd.wav] | v20-derived | own-pack only |  |
| `clips/35dc4a4f156761eb9c889d9fb995cfe1b43743be05addcd8dabd8dae30dd31e0.wav` | v20/clip/base/data/sound/exitwater.wav [base/data/sound/exitWater.wav] | v20-derived | own-pack only |  |
| `clips/37dc7d405eee66850d5ff3a2d41dfb8dfca24a235cd82afb90025a0123a66ab4.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_05.wav [base/data/sound/notes/Synth 4/Synth4_05.WAV] | v20-derived | own-pack only |  |
| `clips/38a0b581f5e0678bc3bacfee20749b077b6bba50eefff449276910667479cd48.wav` | v20/clip/add-ons/sound_phone/phone_ring_2.wav [Add-Ons/Sound_Phone/Phone_Ring_2.wav] | v20-derived | own-pack only |  |
| `clips/3d756cc6c2820fb9b704e3f944972b5935c18d9f2a41bf8ecb462d772db927b6.wav` | v20/clip/base/data/sound/clickrotate.wav [base/data/sound/clickRotate.wav] | v20-derived | own-pack only |  |
| `clips/3e6d4a984f0a9ee57c1e12300f12696a0c828645c519c95dc5b31a4e3804f9d7.wav` | v20/clip/add-ons/sound_phone/phone_ring_bell.wav [Add-Ons/Sound_Phone/Phone_Ring_Bell.wav] | v20-derived | own-pack only |  |
| `clips/426b01641c79d45cf221084efc775e28aa7599bc4d7e3d365c416236a8d1e2e5.wav` | v20/clip/base/data/sound/playerconnect.wav [base/data/sound/playerConnect.wav] | v20-derived | own-pack only |  |
| `clips/4463537d707c90a0697f60e930338e5e16243b76d228a16d5125df6db9140b28.ogg` | v20/clip/add-ons/music/bass_1.ogg [Add-Ons/Music/Bass_1.ogg] | v20-derived | own-pack only |  |
| `clips/4718385fec5dc61b5937e6a551be5553c92424f648e492272c948fb9e2ba5496.wav` | v20/clip/add-ons/projectile_radio_wave/radiowaveexplosion.wav [Add-Ons/Projectile_Radio_Wave/radioWaveExplosion.wav] | family: Projectile_Radio_Wave | own-pack only |  |
| `clips/4f024d8786fea4ed356b128e0a902381878d990de229de87a29d6ed3f250a0c2.ogg` | v20/clip/add-ons/music/factory.ogg [Add-Ons/Music/Factory.ogg] | v20-derived | own-pack only |  |
| `clips/509b00f21e1d6e526bbc9e96962079e49b2edc3c0ea8fe721ff2453d6f7eeda6.wav` | v20/clip/add-ons/sound_beeps/beep_noway.wav [Add-Ons/Sound_Beeps/Beep_NoWay.wav] | v20-derived | own-pack only |  |
| `clips/5473eab0d059ee7fab6e5a34461b51ea0889f59db8c88629621481e15668a280.wav` | v20/clip/add-ons/system_returntoblockland/sounds/beep2.wav [Add-Ons/System_ReturnToBlockland/sounds/beep2.wav] | v20-derived | own-pack only |  |
| `clips/55d2bfbe57d5e9f2c296928ddfe6f0c06a4c20b5674336ab3e3d80753d626212.ogg` | v20/clip/add-ons/music/after_school_special.ogg [Add-Ons/Music/After_School_Special.ogg] | v20-derived | own-pack only |  |
| `clips/5dda869663e28cd26370caf242f0d24da7b22e8c88d0757a1cf60f6f908df338.wav` | v20/clip/add-ons/item_sports/ballbasketbounce.wav [Add-Ons/Item_Sports/ballBasketBounce.wav] | family: Item_Sports | own-pack only |  |
| `clips/5e0a44d9e5e6f3da28f5c78bf515b4f2797f2e7313ea5668f77fc61641f762dd.wav` | v20/clip/add-ons/sound_beeps/beep_siren.wav [Add-Ons/Sound_Beeps/Beep_Siren.wav] | v20-derived | own-pack only |  |
| `clips/5fc6a99ffce1ba1c9f7c0b790deee6eb5971301ed5406af8f647a28a2f1f3ddd.wav` | v20/clip/add-ons/projectile_gravityrocket/tntexplode.wav [Add-Ons/Projectile_GravityRocket/tntExplode.wav; Add-Ons/Weapon_Rocket_Launcher/tntExplode.wav] | family: Projectile_GravityRocket | own-pack only |  |
| `clips/6084b67db6470ff7031a716702d4dfcad7da3d9956e4f46d24c7f309ca2243e8.wav` | v20/clip/base/data/sound/processcomplete.wav [base/data/sound/processComplete.wav] | v20-derived | own-pack only |  |
| `clips/618ba3b7b2b64ba06601b33ec7a4c7184314b646d21a36455fb3ac0e9fbe9bf6.wav` | v20/clip/base/data/sound/wrenchmiss.wav [base/data/sound/wrenchMiss.wav] | v20-derived | own-pack only |  |
| `clips/63ea4a97f0759aa247d60e0957359be020f53de837630afd13da2fa3d43b7011.ogg` | v20/clip/add-ons/music/jungle.ogg [Add-Ons/Music/Jungle.ogg] | v20-derived | own-pack only |  |
| `clips/66fdf1d70ba13aab446d149e9797eb480cfc440077e667403b0430f97e6c6207.wav` | v20/clip/add-ons/sound_beeps/beep_tryagain.wav [Add-Ons/Sound_Beeps/Beep_TryAgain.wav] | v20-derived | own-pack only |  |
| `clips/6a5bfde52a0811878d8e2929cfc489a9f0ae4a70e14e8c2361a56d0bac64a808.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_11.wav [base/data/sound/notes/Synth 4/Synth4_11.WAV] | v20-derived | own-pack only |  |
| `clips/6b637ca781379a3bdae0045688e8a43c65dc6903d1440c622d587cfab7566d5e.wav` | v20/clip/add-ons/vehicle_horse/jumphorse.wav [Add-Ons/Vehicle_Horse/jumpHorse.wav] | family: Vehicle_Horse | own-pack only |  |
| `clips/6ba4b2146f7c07b65d04930a9cbd5dc89967e628e98db3bedbc2cdbbd185cd19.wav` | v20/clip/add-ons/weapon_spear/spearfire.wav [Add-Ons/Weapon_Spear/spearFire.wav] | family: Weapon_Spear | own-pack only |  |
| `clips/6cb8595b85da893480ab49f4260abf1fda921276d3da8abaae066c4cf284ce8c.wav` | v20/clip/base/data/sound/bodyremove.wav [base/data/sound/bodyRemove.wav] | v20-derived | own-pack only |  |
| `clips/6ff05eeef622d7a10dca7b5f54a8fcdda30eaea1af213a736c97f541805e57f5.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_06.wav [base/data/sound/notes/Synth 4/Synth4_06.WAV] | v20-derived | own-pack only |  |
| `clips/71a50eefe3dd73e8ddaed5f73c6b5ca7364a286c4c5b3748b7d3e366beee8c85.wav` | v20/clip/base/data/sound/orchhith.wav [base/data/sound/orchhith.wav] | v20-derived | own-pack only |  |
| `clips/7359d982cd3bbd27f2305431e6fd884d07bacf5bd87444b7008b86ecdf2575f9.wav` | v20/clip/add-ons/sound_phone/phone_ring_1.wav [Add-Ons/Sound_Phone/Phone_Ring_1.wav] | v20-derived | own-pack only |  |
| `clips/742a1208db4b74d975b21c799c4184e3c876b608e3e9617b950958b526dc09a7.wav` | v20/clip/add-ons/item_sports/ballsoccerbounce.wav [Add-Ons/Item_Sports/ballSoccerBounce.wav] | family: Item_Sports | own-pack only |  |
| `clips/756dd8a578212377d1d9cf4f1617c6fdac23ad871476d189818b1d9621907820.ogg` | v20/clip/add-ons/music/bass_2.ogg [Add-Ons/Music/Bass_2.ogg] | v20-derived | own-pack only |  |
| `clips/756ee10a2ed929a1d735e77fd56f9500a809765839b09832ec571a6302869599.wav` | v20/clip/add-ons/system_returntoblockland/sounds/tick.wav [Add-Ons/System_ReturnToBlockland/sounds/tick.wav] | v20-derived | own-pack only |  |
| `clips/777a6542c8a689a60689eab7a1c22d743b43d51b30b26eacf9e507a04013d419.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_09.wav [base/data/sound/notes/Synth 4/Synth4_09.WAV] | v20-derived | own-pack only |  |
| `clips/7832767e233d124f618378b17e8810eacfee15d2c3aeea0106bc5467a88edd41.wav` | v20/clip/base/data/sound/hammerhit.wav [base/data/sound/hammerHit.WAV] | v20-derived | own-pack only |  |
| `clips/7a132c308a2c36eab61e785e58dcdc26db7d440a7d3198c0246785e2ded65794.wav` | v20/clip/add-ons/weapon_sword/swordhit.wav [Add-Ons/Weapon_Sword/swordHit.wav] | family: Weapon_Sword | own-pack only |  |
| `clips/7a6ebcb46fe5e581ec2f8422e755013965c4b4fce2c988f83620fc9928d4b048.wav` | v20/clip/add-ons/item_sports/balldodgebounce.wav [Add-Ons/Item_Sports/ballDodgeBounce.wav] | family: Item_Sports | own-pack only |  |
| `clips/7bc7c5d3ebd40c46d180a2c6b27bbab8b6d74f967d86fbf575d760d36d9ef89d.wav` | v20/clip/base/data/sound/banned.wav [base/data/sound/banned.wav] | v20-derived | own-pack only |  |
| `clips/7bf409d3b9b5aa7bfb4ce3753d31eaf66865cc8c0c06fc89c85d64a46cde6ca8.wav` | v20/clip/base/data/sound/breakbrick.wav [base/data/sound/breakBrick.wav] | v20-derived | own-pack only |  |
| `clips/808ec8e2457fab356e77e6aabc2ca2f6d6c271408606a5420f3c956868872779.wav` | v20/clip/base/data/sound/death.wav [base/data/sound/death.wav] | v20-derived | own-pack only |  |
| `clips/8be6b2a482a235e539fe946afc9ee633a21c693ce8d7fb999d56313e3ec1a2d4.wav` | v20/clip/base/data/sound/printfire.wav [base/data/sound/printFire.wav] | v20-derived | own-pack only |  |
| `clips/90920baf46e0934b3972ed9ebc345bb54dffe51ae5f2e4f30b4cddf2be5d6ad6.wav` | v20/clip/add-ons/weapon_spear/spearhit.wav [Add-Ons/Weapon_Spear/spearHit.wav] | family: Weapon_Spear | own-pack only |  |
| `clips/96efd59b527d8c0a4e72960e3b7a5f8e4afd0393516c6548fd8426fbf0a0f9b4.wav` | v20/clip/add-ons/sound_phone/phone_tone_3.wav [Add-Ons/Sound_Phone/Phone_Tone_3.wav] | v20-derived | own-pack only |  |
| `clips/97e57cd1a038a5bc069baefc9b2ed22be7b84f886c2fd281f34fe41cb30608e9.wav` | v20/clip/base/data/sound/lightoff.wav [base/data/sound/lightOff.wav] | v20-derived | own-pack only |  |
| `clips/a11ece01bdc36a2696b2168b604b1aee2b63053e7160f025361e3459d7b2a135.wav` | v20/clip/base/data/sound/uploadstart.wav [base/data/sound/uploadStart.wav] | v20-derived | own-pack only |  |
| `clips/a2d7f2817f4af9a98b15010b9ed6ed25360f74d01e6366d0ac19ac588d635f25.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_00.wav [base/data/sound/notes/Synth 4/Synth4_00.WAV] | v20-derived | own-pack only |  |
| `clips/a4324278486835663294d671dc3bf1b2d6a3649a8aedeb11406c471000213669.wav` | v20/clip/base/data/sound/splash1.wav [base/data/sound/splash1.wav] | v20-derived | own-pack only |  |
| `clips/a55ad4d79a7be82355e729bd496e5e03fd10f4b9424a917b382d3b0028aa329b.wav` | v20/clip/base/data/sound/fastimpact.wav [Add-Ons/Item_Skis/impact1B.wav; base/data/sound/fastimpact.wav] | family: Item_Skis | own-pack only |  |
| `clips/a7bb8f9054c06f1119ab2e341ffa4e653c4fd3cb0afdaf972b1490108d14d698.wav` | v20/clip/add-ons/weapon_rocket_launcher/rocketfire.wav [Add-Ons/Weapon_Rocket_Launcher/rocketFire.wav] | family: Weapon_Rocket_Launcher | own-pack only |  |
| `clips/a8583c48eb502a7dd683874f573ec37e7e4cc4b4a8d73dbf88d8fd2ab52be028.wav` | v20/clip/add-ons/sound_phone/phone_tone_2.wav [Add-Ons/Sound_Phone/Phone_Tone_2.wav] | v20-derived | own-pack only |  |
| `clips/a97686d2c1ab4a2f20b59d9fcea23f8dd265fabe9021dbb8d779651defadf2c7.wav` | v20/clip/add-ons/vehicle_tank/shot.wav [Add-Ons/Vehicle_Tank/shot.wav] | family: Vehicle_Tank | own-pack only |  |
| `clips/aad5dd89a2d5da5aead883c36c7fd05f38654552e4a93ae4e1e8197e53a8624a.wav` | v20/clip/base/data/sound/clickchange.wav [base/data/sound/clickChange.wav] | v20-derived | own-pack only |  |
| `clips/abda21f6e18a19a558a810e81b295e33143021b028d1f6d585fc94ef1a85087f.wav` | v20/clip/add-ons/sound_phone/phone_ring_harsh.wav [Add-Ons/Sound_Phone/Phone_Ring_Harsh.wav] | v20-derived | own-pack only |  |
| `clips/b04a6f1df80956892cca6384d2f96131c8da39b868d2a18b72003904988214c0.wav` | v20/clip/add-ons/sound_beeps/beep_ekg.wav [Add-Ons/Sound_Beeps/Beep_EKG.wav] | v20-derived | own-pack only |  |
| `clips/b172ecdb7500842e0f066fa6b56c6f2c2a02ccc43a7d9cd49a1f20c2593a3fc3.ogg` | v20/clip/add-ons/music/creepy.ogg [Add-Ons/Music/Creepy.ogg] | v20-derived | own-pack only |  |
| `clips/b225ce05699e872d9f83667c7f081317886e2db01627bcc59b3832a5f97ded91.wav` | v20/clip/base/data/sound/sprayactivate.wav [base/data/sound/sprayActivate.wav] | v20-derived | own-pack only |  |
| `clips/b44c6ac3f0f5b42e8941a3a2a07438153192d176d4e63a384ddb835221da5317.ogg` | v20/clip/add-ons/music/ambient_deep.ogg [Add-Ons/Music/Ambient_Deep.ogg] | v20-derived | own-pack only |  |
| `clips/b45538bea605e2819104c4c6ce9edf1d968e9895fb6a18e5fd73e0ab616ffa0c.ogg` | v20/clip/add-ons/music/distort.ogg [Add-Ons/Music/Distort.ogg] | v20-derived | own-pack only |  |
| `clips/b784ba653c89c89f92f0afde94a2cba50ce12eef2a516f247671bb4bf5518a24.wav` | v20/clip/base/data/sound/playerleave.wav [base/data/sound/playerLeave.wav] | v20-derived | own-pack only |  |
| `clips/b88899835a8d44d62904cd76bfe798319cd6a4d66eed65762273c8ffd21aedf1.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_01.wav [base/data/sound/notes/Synth 4/Synth4_01.WAV] | v20-derived | own-pack only |  |
| `clips/b8ec76609768595f40d57c494ffd2ab398e3fc5b7ad21573d4cca792c3876eba.wav` | v20/clip/add-ons/projectile_pong/pongpaddlehit.wav [Add-Ons/Projectile_Pong/pongPaddleHit.wav] | family: Projectile_Pong | own-pack only |  |
| `clips/b9615e9d0a13a721cd9a011fa106b12114d4bc83f6bb9b76d4c63e57bac5fdf1.wav` | v20/clip/add-ons/system_returntoblockland/sounds/boop1.wav [Add-Ons/System_ReturnToBlockland/sounds/boop1.wav] | v20-derived | own-pack only |  |
| `clips/b9a892f1879125670d5051fa1871dc64daf507960fd87ded223b47cff91727f1.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_07.wav [base/data/sound/notes/Synth 4/Synth4_07.WAV] | v20-derived | own-pack only |  |
| `clips/ba3748b6850d32031f36099aa2fef6949a8a8a1d3374319cdfe96fbb70957920.wav` | v20/clip/add-ons/projectile_pong/pongscore.wav [Add-Ons/Projectile_Pong/pongScore.wav] | family: Projectile_Pong | own-pack only |  |
| `clips/bb6666f2229a735bec09c1f27e5066deb0a68c6772f18fd2367b2dc6c556410f.ogg` | v20/clip/add-ons/music/piano_bass.ogg [Add-Ons/Music/Piano_Bass.ogg] | v20-derived | own-pack only |  |
| `clips/c0c6ab9d8f98c11f1e0b19aa5a2975f205d2d4e32be344d206c9024c0adf1009.wav` | v20/clip/base/data/sound/underwater1.wav [base/data/sound/underWater1.wav] | v20-derived | own-pack only |  |
| `clips/c1fcd1252899015de8b1dde67f4ee7bc49882cb81003637119421daf0ce79bc7.wav` | v20/clip/add-ons/system_returntoblockland/sounds/synth4_12.wav [Add-Ons/System_ReturnToBlockland/sounds/Synth4_12.wav] | v20-derived | own-pack only |  |
| `clips/c38cb3e9add71ba96f9b707b115ebc3fc47f4a0f86a06744485252575a95e782.ogg` | v20/clip/add-ons/music/peaceful.ogg [Add-Ons/Music/Peaceful.ogg] | v20-derived | own-pack only |  |
| `clips/c4f4634847e06d61092420402d23484d688592c2c11a262fe2d1be6768ff6a50.wav` | v20/clip/base/data/sound/glassbreak.wav [base/data/sound/glassBreak.wav] | v20-derived | own-pack only |  |
| `clips/c6fa3e5a30d585867e6da640d2c077dcf130bbadc04ce83b7f55e787ad6c792e.ogg` | v20/clip/add-ons/music/drums.ogg [Add-Ons/Music/Drums.ogg] | v20-derived | own-pack only |  |
| `clips/cb7f0f105bb6f519edc5adbc55b07886a4dd97e8a549eb09e249f980d38e8289.wav` | v20/clip/add-ons/projectile_pong/pongwallhit.wav [Add-Ons/Projectile_Pong/pongWallHit.wav] | family: Projectile_Pong | own-pack only |  |
| `clips/ced6ef011e95505311e34829e78224dc1d3692cddc4ff57be22c9f6dd923722a.wav` | v20/clip/add-ons/emote_alarm/alarm.wav [Add-Ons/Emote_Alarm/alarm.wav] | family: Emote_Alarm | own-pack only |  |
| `clips/cf9c592a67c1eb35e42802a0e8de5d44cc490c2d1aa52491485f839cf1b354b9.wav` | v20/clip/base/data/sound/brickclear.wav [base/data/sound/brickClear.wav] | v20-derived | own-pack only |  |
| `clips/d29cfc5c4a1b9e9f6b20d637973d2c8d66648cc4b736aafaad9b3788b997c9f5.wav` | v20/clip/base/data/sound/pain.wav [base/data/sound/pain.wav] | v20-derived | own-pack only |  |
| `clips/da3bc1af4162588e131e61dfa31fb80025109eba5c1fa1827942ed69ce5cd604.wav` | v20/clip/add-ons/sound_beeps/beep_key.wav [Add-Ons/Sound_Beeps/Beep_Key.wav] | v20-derived | own-pack only |  |
| `clips/dea01ad4700f45e036c5856f6a81c6f5f958d2073e26ee5698cd9836096ddbf2.wav` | v20/clip/base/data/sound/jump.wav [base/data/sound/jump.wav] | v20-derived | own-pack only |  |
| `clips/dfb8849236457f27c4cd1e3b003aa04be454abaf668357be5add371872a8168b.wav` | v20/clip/base/data/sound/error.wav [base/data/sound/error.wav] | v20-derived | own-pack only |  |
| `clips/e237f253d302d4bd0fd4935f098d0fd600be204bcd4f41829e3b3b3cd7a3204f.wav` | v20/clip/add-ons/item_skis/impact2a.wav [Add-Ons/Item_Skis/impact2A.wav; Add-Ons/Weapon_Push_Broom/pushBroomHit.wav] | family: Weapon_Push_Broom | own-pack only |  |
| `clips/e2921161f2525afc38c8182b5f34e6c3de3cfd9b432e77170a3e5f1a3be0c54e.wav` | v20/clip/base/data/sound/vehicleexplosion.wav [base/data/sound/vehicleExplosion.wav] | v20-derived | own-pack only |  |
| `clips/e4d58ebc3dd1b2adb87e6b8057170ab7e99f17a4cc5d1e42c916b43729d29946.wav` | v20/clip/add-ons/weapon_push_broom/pushbroomswing.wav [Add-Ons/Weapon_Push_Broom/pushBroomSwing.wav] | family: Weapon_Push_Broom | own-pack only |  |
| `clips/e68730e920063cc4353903ce537d76a58984cdfce6c432b804ef2bdddf655deb.wav` | v20/clip/base/data/sound/wrenchhit.wav [base/data/sound/wrenchHit.wav] | v20-derived | own-pack only |  |
| `clips/e858204bd0d030f5af9e494384278aaa2f89b2ff306bfe4273dda99b01a32498.wav` | v20/clip/add-ons/sound_beeps/beep_checkout.wav [Add-Ons/Sound_Beeps/Beep_Checkout.wav] | v20-derived | own-pack only |  |
| `clips/ee74d5613a3f439edf2fb72af7a560f4beed9260a200b0798fe73f92a639dd79.wav` | v20/clip/base/data/sound/spawn.wav [base/data/sound/spawn.wav] | v20-derived | own-pack only |  |
| `clips/f017a7697b705bdb324026ea769667f74fd7818e3f58d2d10862748e42166254.wav` | v20/clip/base/data/sound/lighton.wav [base/data/sound/lightOn.wav] | v20-derived | own-pack only |  |
| `clips/f06ddcdaa86ffa115bfd22e8efdfa6efef99536b8c286aaf5ac93569b1858cf8.wav` | v20/clip/base/data/sound/admin.wav [base/data/sound/admin.wav] | v20-derived | own-pack only |  |
| `clips/f30b58da86d90748d4b1235dbfe81a4ef1199d5ab2430be3105c4cc37415e930.wav` | v20/clip/base/data/sound/slowimpact.wav [Add-Ons/Item_Skis/impact1A.wav; base/data/sound/slowimpact.wav] | family: Item_Skis | own-pack only |  |
| `clips/f3152aa74a94c1610afe178e86c0310b0d1adf560f15547c952bee14442635fe.ogg` | v20/clip/add-ons/music/stress_.ogg [Add-Ons/Music/Stress_.ogg] | v20-derived | own-pack only |  |
| `clips/f31d1fc62ee06970fe35d10d97fed8921e8a700137d062f0895af86b19e15359.wav` | v20/clip/add-ons/weapon_bow/arrowhit.wav [Add-Ons/Weapon_Bow/arrowHit.wav; Add-Ons/Weapon_Gun/bulletHit.wav] | family: Weapon_Bow | own-pack only |  |
| `clips/fa20149d394ced179e428db758fba2c685cb26f18f0047ffb28d575973cec4ac.wav` | v20/clip/base/data/sound/notes/synth 4/synth4_04.wav [base/data/sound/notes/Synth 4/Synth4_04.WAV] | v20-derived | own-pack only |  |
| `clips/fae689b63dd32e51e345435f8a98955408b512a55b93179ebe197b87c4f3127f.wav` | v20/clip/base/data/sound/sprayloop.wav [base/data/sound/sprayLoop.wav] | v20-derived | own-pack only |  |
| `clips/fc73594b4b233d07c947933e503bb7f975fa389cfc0d0ebf696a3f43947bddde.wav` | v20/clip/add-ons/sound_beeps/beep_popup.wav [Add-Ons/Sound_Beeps/Beep_Popup.wav] | v20-derived | own-pack only |  |
| `clips/fd557efd12b201c7b6742c52a5cb9f22d1f9a803ac0cde66a90c6f3910ad9aad.ogg` | v20/clip/add-ons/music/rock.ogg [Add-Ons/Music/Rock.ogg] | v20-derived | own-pack only |  |
| `clips/fe07cd65a87fc1983068d686c6fd7e451a9085d0b74c5ee62788ba5c43c811b0.wav` | v20/clip/base/data/sound/playermount.wav [base/data/sound/playerMount.wav] | v20-derived | own-pack only |  |
| `coverage.md` | — | bri-native | — |  |
| `inventory.json` | — | bri-native | — |  |
| `manifest.json` | — | bri-native | — |  |

</details>

<details><summary>`avatar-pack-002` — 66 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `00a1d19e2515ae4deb967be5e098f3c189d43120abfb0b6b96902bb13f224665.png` | add-ons/decal_jirue/hczombie [Add-Ons/decal_jirue.zip::hczombie.png] | no folder: decal_jirue | own-pack only |  |
| `0249fb23f82bfb387ef80a049221464b09e7a5e6d5a93ba09663fde3f121f9c0.png` | add-ons/face_default/smileycreepy [Add-Ons/face_default.zip::smileycreepy.png] | no folder: face_default | own-pack only |  |
| `060e6d56eb90f3d2b7346967ceb624b8621d6913d6f6b7b258d3d6d9685abdcc.png` | add-ons/face_default/smileyevil1 [Add-Ons/face_default.zip::smileyevil1.png] | no folder: face_default | own-pack only |  |
| `06fad6bf0eb5106be8be799cf1f272991dc9653f10918ae4b6cd62a2082f58bb.png` | add-ons/decal_default/space-new [Add-Ons/decal_default.zip::space-new.png] | no folder: decal_default | own-pack only |  |
| `108f30e3cb8497e3e8006edc6515d8bf4db6433d669607559be45c867901e270.png` | base/data/shapes/brickbottomloop [base/data/shapes/brickbottomloop.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 | tool_newduplicator/content/assets/textures/108f30e3cb8497e3e8006edc.png |
| `10cb189671587cbc5827a3efd5dba329eb40cfa5f9983c8b741f79110c7cef65.png` | add-ons/decal_hoodie/hoodie [Add-Ons/decal_hoodie.zip::hoodie.png] | no folder: decal_hoodie | own-pack only |  |
| `19719ec733981874d97a479f5c96c41b4d8f268193aa9c60763e45f12a47d6fb.png` | add-ons/decal_default/meme-mongler [Add-Ons/decal_default.zip::meme-mongler.png] | no folder: decal_default | own-pack only |  |
| `1a6ad5a74e4b9a06cef24cac7035ff9322228e7f7ac0d149a6a0b091725cfadc.png` | add-ons/face_default/smileyblonde [Add-Ons/face_default.zip::smileyblonde.png] | no folder: face_default | own-pack only |  |
| `24f48bfeac5776d77f6c79ad7449cb375ac05736d2faef9f427e8b1a5cc5d011.png` | base/data/shapes/black25 [base/data/shapes/black25.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 | weapon_push_broom/assets/textures/24f48bfeac5776d77f6c79ad.png, weapon_push_broom/assets/textures/24f48bfeac5776d77f6c79ad7449cb375ac05736d2faef9f427e8b1a5cc5d011.png… |
| `2c8fd63c93ebe4ef6efd6c82d857b12c6db6e08bec6a7df581e74f8d634b0ee1.png` | add-ons/decal_default/space-nasa [Add-Ons/decal_default.zip::space-nasa.png] | no folder: decal_default | own-pack only |  |
| `2f80bfb64fcc45c90c9709e0ba0ded7bf9e7fed211f4209d54c51f5f362d0736.png` | base/data/shapes/player/decals/aaa-none [base/data/shapes/player/decals/aaa-none.png] | v20-vanilla | own-pack only |  |
| `368b403aa746e96d816b1df3c2defcd6479afbab45c6cfa12e6db8d3e93849d0.png` | add-ons/face_jirue/chefsmiley [Add-Ons/face_jirue.zip::chefsmiley.png] | no folder: face_jirue | own-pack only |  |
| `3819083490bd6f7f7265bc400ff9edb4b3b4c81f2cbd1940fc72894798a0fcf1.png` | add-ons/decal_default/mod-army [Add-Ons/decal_default.zip::mod-army.png] | no folder: decal_default | own-pack only |  |
| `3a8acf6fd309970d0502caf0dd89dbe7455dbfb36a05803fcc15f4d4794ad47c.png` | add-ons/decal_default/medieval-lion [Add-Ons/decal_default.zip::medieval-lion.png] | no folder: decal_default | own-pack only |  |
| `3c7ba2b3eb26225f8dc729adc32319760a3c7b203eaed8d1497428ee4bad2564.png` | base/data/shapes/brickramp [base/data/shapes/brickramp.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 |  |
| `3c94cb1b65f96b64d385e5a992d583a30573a59fb0a9377697f8bd3074a700a7.png` | add-ons/face_default/memecats [Add-Ons/face_default.zip::memecats.png] | no folder: face_default | own-pack only |  |
| `3d557edde26f05914ac3945eb62a7459822db0367a42f7a23ff846f0b9236e6a.png` | add-ons/decal_default/mod-suit [Add-Ons/decal_default.zip::mod-suit.png] | no folder: decal_default | own-pack only |  |
| `40330f414e3cdf1568b3fc7eb24503bc2f8b2002773002eb78e4b4e4b5808c20.png` | add-ons/face_default/asciiterror [Add-Ons/face_default.zip::asciiterror.png] | no folder: face_default | own-pack only | brick_halloween/assets/textures/40330f414e3cdf1568b3fc7e.png |
| `47030df178ab21ae23dd93f32d7ad30f7f527d187c4ee731dfe59745fc86f370.png` | add-ons/decal_worm/worm-sweater [Add-Ons/decal_worm.zip::worm-sweater.png] | no folder: decal_worm | own-pack only |  |
| `4ca7ce2af133b2beac8bf07aaf4fda24d70fae5e7d7dad21a10d5d047a99989f.png` | add-ons/decal_default/medieval-tunic [Add-Ons/decal_default.zip::medieval-tunic.png] | no folder: decal_default | own-pack only |  |
| `501e67fc9f0d480ac52effe158e05421365371fbc21f6d8b1c91f8036155d807.png` | add-ons/face_mythbusters/jamie [Add-Ons/face_mythbusters.zip::jamie.png] | no folder: face_mythbusters | own-pack only |  |
| `5a032ac96c267dc6fda8aef9371315316bb9bdb477293c6c7ec86fd10376ba3c.png` | add-ons/face_default/memeyaranika [Add-Ons/face_default.zip::memeyaranika.png] | no folder: face_default | own-pack only |  |
| `67cc2c077e3ae3f075e99aaa3d392af5f8521d57c9caebee9d58d0c067f55c7c.png` | add-ons/face_default/smileypirate2 [Add-Ons/face_default.zip::smileypirate2.png] | no folder: face_default | own-pack only |  |
| `6844e4ada1e06799d50ced062d3c63ae87219db44e3930be7efdb7c084b940b9.png` | add-ons/decal_default/medieval-orly [Add-Ons/decal_default.zip::medieval-orly.png] | no folder: decal_default | own-pack only |  |
| `6a20ae792a2c1b27dd4099c6f1eea0213c5b6b7d182b6fa9e094390fb9eb5a6c.png` | add-ons/decal_jirue/alyx [Add-Ons/decal_jirue.zip::alyx.png] | no folder: decal_jirue | own-pack only |  |
| `6a5d2f604822d9a4f300f21efecf5b2e2e7de4df24ef7573bf6e8682981f1b40.png` | base/data/shapes/brickbottomedge [base/data/shapes/brickbottomedge.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 | tool_newduplicator/content/assets/textures/6a5d2f604822d9a4f300f21e.png |
| `6a61fbd963af473dd902c4ec893028883da3c5f98ae5799dca67fa9f4e07f71f.png` | base/data/shapes/megaphoneridge [base/data/shapes/megaphoneridge.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 |  |
| `6d70403eecda57e9030085af8ea940d60f1fabab225363ef0aa7bedb3c1782fe.png` | add-ons/decal_default/mod-daredevil [Add-Ons/decal_default.zip::mod-daredevil.png] | no folder: decal_default | own-pack only |  |
| `6e9188ed4b4df17edfe41103948142a0d7833026b71a0c87dcad53a7d6d3c637.png` | add-ons/face_jirue/brownsmiley [Add-Ons/face_jirue.zip::brownsmiley.png] | no folder: face_jirue | own-pack only |  |
| `7130d432600d09e7b888abc5681964d68b90b778129d95497ab12d1e56228141.png` | base/data/shapes/black50 [base/data/shapes/black50.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 | weapon_bow/assets/textures/7130d432600d09e7b888abc5.png, weapon_bow/assets/textures/7130d432600d09e7b888abc5681964d68b90b778129d95497ab12d1e56228141.png… |
| `77e567db339249ca9c35d7be5e2ff2e65e15d9366e031ed5ad321deb304c5541.png` | add-ons/face_default/smileyold [Add-Ons/face_default.zip::smileyold.png] | no folder: face_default | own-pack only |  |
| `79cf01af722748bd7815ee67edb6d2d8de1415a425ed27dfca026cf51b88a712.png` | add-ons/face_default/memedesu [Add-Ons/face_default.zip::memedesu.png] | no folder: face_default | own-pack only |  |
| `7ae0219523bac58b29c62bbd94f6689629b75924f37f58d6ea6242767400988b.png` | add-ons/face_default/memeblockmongler [Add-Ons/face_default.zip::memeblockmongler.png] | no folder: face_default | own-pack only |  |
| `7f9a549c383bd5272f6d9f92f12133ebfe2afb249d058c1e77da48c8e12aeaca.png` | add-ons/decal_worm/worm_engineer [Add-Ons/decal_worm.zip::worm_engineer.png] | no folder: decal_worm | own-pack only |  |
| `8832f5758a0197ccb1675a00bbc6227dd192ba779bf50b551604cc0123e76a63.png` | add-ons/face_jirue/orc [Add-Ons/face_jirue.zip::orc.png] | no folder: face_jirue | own-pack only |  |
| `891add483eefecf22b917809f3b58577616f2f8e8ea871677b0dc058d0033971.png` | add-ons/face_default/memegrinman [Add-Ons/face_default.zip::memegrinman.png] | no folder: face_default | own-pack only |  |
| `8e830ecb1a4563718309347f06f040f99c7ab3071bbb2df0588147a9ac39d2ea.png` | base/data/shapes/player/faces/smiley [base/data/shapes/player/faces/smiley.png] | v20-vanilla | own-pack only |  |
| `9107eef50e12e54abce88ecec40411fc978aba5da31cfdd19181e0b598e783eb.png` | add-ons/decal_default/space-old [Add-Ons/decal_default.zip::space-old.png] | no folder: decal_default | own-pack only |  |
| `9328c46e92cf63ef6e27b56ef1de7dad68a4d814657e642c0538b345d7d52ad7.png` | add-ons/decal_jirue/dknight [Add-Ons/decal_jirue.zip::dknight.png] | no folder: decal_jirue | own-pack only |  |
| `95d2977e9a9ba54cd3c258f620f6b570eb0e347bb9dcd206aad8e1c014d656c8.png` | add-ons/face_default/smileypirate3 [Add-Ons/face_default.zip::smileypirate3.png] | no folder: face_default | own-pack only |  |
| `9f7bc285888f3b455223d7d73c9e6a80378bbac07c676216067d8d56be73908a.png` | add-ons/decal_default/mod-pilot [Add-Ons/decal_default.zip::mod-pilot.png] | no folder: decal_default | own-pack only |  |
| `a9cfd96bd68fa26f1ffc9119cb6a7794e7d80a8c7c8f8fb3cf6cb409952e645c.png` | add-ons/decal_jirue/linktunic [Add-Ons/decal_jirue.zip::linktunic.png] | no folder: decal_jirue | own-pack only |  |
| `ab6ffbdb7399f0372feb809d002870aa2a873606c159a6f3c6a9af23d1b3c7dc.png` | add-ons/decal_jirue/chef [Add-Ons/decal_jirue.zip::chef.png] | no folder: decal_jirue | own-pack only |  |
| `avatar.json` | — | bri-native | — |  |
| `bd8707a48e82611b5046b712c187d9d7f5844f0ff1d016916556b0ce958c243f.png` | add-ons/decal_default/mod-prisoner [Add-Ons/decal_default.zip::mod-prisoner.png] | no folder: decal_default | own-pack only |  |
| `c3ea98a3291a5cc2ba6ba5932b882db42e22b02dab5fbaf18bc3127239693d42.png` | add-ons/decal_jirue/archer [Add-Ons/decal_jirue.zip::archer.png] | no folder: decal_jirue | own-pack only |  |
| `c76ac6626a50c7a425ab3fddf8e5eb6fdf8401f5d01676cae01e28194fd9b344.png` | add-ons/face_default/memepbear [Add-Ons/face_default.zip::memepbear.png] | no folder: face_default | own-pack only |  |
| `c88ce79be952f6835fb504d631413ea9f8cc3fa6ad0e2d2c4722fcbb9a193d8e.png` | add-ons/face_jirue/kleinersmiley [Add-Ons/face_jirue.zip::kleinersmiley.png] | no folder: face_jirue | own-pack only |  |
| `c9cfe091767e58a43bfbde14c6382197e31fc14c0cb91f74204e5a562f42000c.png` | add-ons/face_default/smileyredbeard [Add-Ons/face_default.zip::smileyredbeard.png] | no folder: face_default | own-pack only |  |
| `ca60a37f9aab40d15b1a601d96f380acd2a324a07bc42f9557ebdef3b90846d0.png` | base/data/shapes/brickside [base/data/shapes/brickside.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 |  |
| `conversion-report.json` | — | bri-native | — |  |
| `d0390860e6956d37786d60ce2b4006860ccf4106ed217b5a92585db8d49b16ea.png` | add-ons/face_default/memehappy [Add-Ons/face_default.zip::memehappy.png] | no folder: face_default | own-pack only |  |
| `d4686b2a19aee451771b9b9e9b74ae4f4ada32b99e6594158598f3b3588b2dd0.png` | add-ons/decal_jirue/knight [Add-Ons/decal_jirue.zip::knight.png] | no folder: decal_jirue | own-pack only |  |
| `d5b3861a353b5b2fca874b907a5949849aab4c80229d89c9387bc7aeb0c56e34.png` | add-ons/decal_default/medieval-eagle [Add-Ons/decal_default.zip::medieval-eagle.png] | no folder: decal_default | own-pack only |  |
| `da6d3063d2afbff05f8a2f8bf31b74e782d59c9b02f85cffbaa9a44840c4a603.png` | add-ons/face_mythbusters/adamsavage [Add-Ons/face_mythbusters.zip::adamsavage.png] | no folder: face_mythbusters | own-pack only |  |
| `ddbd55cd831807685d4362d7f4c4f22be8a9c7297b8a214042f279755d0cd84d.png` | add-ons/face_default/smileyevil2 [Add-Ons/face_default.zip::smileyevil2.png] | no folder: face_default | own-pack only |  |
| `e1de4d4648c0b55a034fcfb997c355b7981800b5c13598ad3e2bdce07b4051d3.png` | add-ons/decal_default/mod-police [Add-Ons/decal_default.zip::mod-police.png] | no folder: decal_default | own-pack only |  |
| `e2eaf1fff232b3d12e9828e02a878fdc1b9eb45ffb0dfa82aa7ae542666c6e9e.png` | add-ons/decal_default/medieval-yarly [Add-Ons/decal_default.zip::medieval-yarly.png] | no folder: decal_default | own-pack only |  |
| `e587fb0d79e957bb1fe15480eecb654e46954a5838c94b80bc202bff44a34b72.png` | add-ons/face_default/smileypirate1 [Add-Ons/face_default.zip::smileypirate1.png] | no folder: face_default | own-pack only |  |
| `e689637ecb7b1fa15713cabd86473c75dba6d8130c72593acdf4064383e03626.png` | add-ons/decal_default/medieval-rider [Add-Ons/decal_default.zip::medieval-rider.png] | no folder: decal_default | own-pack only |  |
| `e8bbb1a64bf97ca78ab07478041f8f51615f6c1577c1f16ee42d20e105d680fb.png` | add-ons/face_default/smileyfemale1 [Add-Ons/face_default.zip::smileyfemale1.png] | no folder: face_default | own-pack only |  |
| `f2aa5b4ea6fd236547f4dadcd279386f060af330249b62fef893a7b0b9145d11.png` | add-ons/decal_jirue/drkleiner [Add-Ons/decal_jirue.zip::drkleiner.png] | no folder: decal_jirue | own-pack only |  |
| `f853c61ba2dc161413befbeb10a88eb6624ca7edab795af7788b306505dfb5e4.png` | add-ons/face_jirue/male07smiley [Add-Ons/face_jirue.zip::male07smiley.png] | no folder: face_jirue | own-pack only |  |
| `f953fefc62ac75b9c15631c5ffbe4e234fc4e36d3bc98b972a971fb8fb1b5875.png` | base/data/shapes/black [base/data/shapes/black.png] | v20-vanilla | base/item-presentation-pack-010/presentation.json×1 | bot_shark/content/assets/textures/f953fefc62ac75b9c15631c5.png, weapon_push_broom/assets/textures/f953fefc62ac75b9c15631c5.png… |
| `fcb248cb02bf1d371567eeec3eca763c3b4a668e48e615fc861bd46d05476c56.png` | add-ons/face_default/smileyredbeard2 [Add-Ons/face_default.zip::smileyredbeard2.png] | no folder: face_default | own-pack only |  |
| `rig.json` | — | bri-native | — |  |

</details>

<details><summary>`brick-materials-002` — 160 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `brick-materials.json` | — | bri-native | — |  |
| `prints/print_1x2f_blpremote/blp-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_blpremote/blp.png` | — | bri-native | — |  |
| `prints/print_1x2f_blpremote/tvremote-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_blpremote/tvremote.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/blank-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/blank.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/caution1-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/caution1.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/chip1-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/chip1.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/computer1-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/computer1.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/controller-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/controller.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/keyboard-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/keyboard.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/letter1-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/letter1.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/vent-icon.png` | — | bri-native | — |  |
| `prints/print_1x2f_default/vent.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/arrow-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/arrow.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/blank-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/blank.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/cautiontriangle-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/cautiontriangle.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/circle-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/circle.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/handicap-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/handicap.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/square-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/square.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/vent-icon.png` | — | bri-native | — |  |
| `prints/print_2x2f_default/vent.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/medical1-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/medical1.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/monitor1-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/monitor1.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/monitor2-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/monitor2.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/phone-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/phone.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/radar1-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/radar1.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/vent-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_default/vent.png` | — | bri-native | — |  |
| `prints/print_2x2r_monitor3/monitor3-icon.png` | — | bri-native | — |  |
| `prints/print_2x2r_monitor3/monitor3.png` | — | bri-native | — |  |
| `prints/print_letters_default/-and-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-and.png` | — | bri-native | — |  |
| `prints/print_letters_default/-apostrophe-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-apostrophe.png` | — | bri-native | — |  |
| `prints/print_letters_default/-asterisk-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-asterisk.png` | — | bri-native | — |  |
| `prints/print_letters_default/-at-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-at.png` | — | bri-native | — |  |
| `prints/print_letters_default/-bang-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-bang.png` | — | bri-native | — |  |
| `prints/print_letters_default/-caret-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-caret.png` | — | bri-native | — |  |
| `prints/print_letters_default/-dollar-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-dollar.png` | — | bri-native | — |  |
| `prints/print_letters_default/-equals-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-equals.png` | — | bri-native | — |  |
| `prints/print_letters_default/-greater_than-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-greater_than.png` | — | bri-native | — |  |
| `prints/print_letters_default/-less_than-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-less_than.png` | — | bri-native | — |  |
| `prints/print_letters_default/-minus-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-minus.png` | — | bri-native | — |  |
| `prints/print_letters_default/-percent-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-percent.png` | — | bri-native | — |  |
| `prints/print_letters_default/-period-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-period.png` | — | bri-native | — |  |
| `prints/print_letters_default/-plus-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-plus.png` | — | bri-native | — |  |
| `prints/print_letters_default/-pound-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-pound.png` | — | bri-native | — |  |
| `prints/print_letters_default/-qmark-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-qmark.png` | — | bri-native | — |  |
| `prints/print_letters_default/-space-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/-space.png` | — | bri-native | — |  |
| `prints/print_letters_default/0-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/0.png` | — | bri-native | — |  |
| `prints/print_letters_default/1-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/1.png` | — | bri-native | — |  |
| `prints/print_letters_default/2-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/2.png` | — | bri-native | — |  |
| `prints/print_letters_default/3-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/3.png` | — | bri-native | — |  |
| `prints/print_letters_default/4-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/4.png` | — | bri-native | — |  |
| `prints/print_letters_default/5-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/5.png` | — | bri-native | — |  |
| `prints/print_letters_default/6-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/6.png` | — | bri-native | — |  |
| `prints/print_letters_default/7-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/7.png` | — | bri-native | — |  |
| `prints/print_letters_default/8-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/8.png` | — | bri-native | — |  |
| `prints/print_letters_default/9-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/9.png` | — | bri-native | — |  |
| `prints/print_letters_default/a-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/a.png` | — | bri-native | — |  |
| `prints/print_letters_default/b-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/b.png` | — | bri-native | — |  |
| `prints/print_letters_default/c-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/c.png` | — | bri-native | — |  |
| `prints/print_letters_default/d-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/d.png` | — | bri-native | — |  |
| `prints/print_letters_default/e-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/e.png` | — | bri-native | — |  |
| `prints/print_letters_default/f-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/f.png` | — | bri-native | — |  |
| `prints/print_letters_default/g-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/g.png` | — | bri-native | — |  |
| `prints/print_letters_default/h-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/h.png` | — | bri-native | — |  |
| `prints/print_letters_default/i-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/i.png` | — | bri-native | — |  |
| `prints/print_letters_default/j-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/j.png` | — | bri-native | — |  |
| `prints/print_letters_default/k-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/k.png` | — | bri-native | — |  |
| `prints/print_letters_default/l-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/l.png` | — | bri-native | — |  |
| `prints/print_letters_default/m-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/m.png` | — | bri-native | — |  |
| `prints/print_letters_default/n-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/n.png` | — | bri-native | — |  |
| `prints/print_letters_default/o-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/o.png` | — | bri-native | — |  |
| `prints/print_letters_default/p-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/p.png` | — | bri-native | — |  |
| `prints/print_letters_default/q-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/q.png` | — | bri-native | — |  |
| `prints/print_letters_default/r-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/r.png` | — | bri-native | — |  |
| `prints/print_letters_default/s-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/s.png` | — | bri-native | — |  |
| `prints/print_letters_default/t-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/t.png` | — | bri-native | — |  |
| `prints/print_letters_default/u-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/u.png` | — | bri-native | — |  |
| `prints/print_letters_default/v-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/v.png` | — | bri-native | — |  |
| `prints/print_letters_default/w-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/w.png` | — | bri-native | — |  |
| `prints/print_letters_default/x-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/x.png` | — | bri-native | — |  |
| `prints/print_letters_default/y-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/y.png` | — | bri-native | — |  |
| `prints/print_letters_default/z-icon.png` | — | bri-native | — |  |
| `prints/print_letters_default/z.png` | — | bri-native | — |  |
| `surfaces/bottom_edge.png` | — | bri-native | — | tool_newduplicator/content/assets/textures/6a5d2f604822d9a4f300f21e.png |
| `surfaces/bottom_loop.png` | — | bri-native | — | tool_newduplicator/content/assets/textures/108f30e3cb8497e3e8006edc.png |
| `surfaces/ramp.png` | — | bri-native | — |  |
| `surfaces/side.png` | — | bri-native | — |  |
| `surfaces/top.png` | — | bri-native | — | tool_newduplicator/content/assets/textures/7a6932e912ebca4eae8280c8.png |

</details>

<details><summary>`effects-pass-004` — 21 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `077cc5013af98d02fd3c35aa429f67d3569081d105890a4fcf23da4ed9f16926.png` | base/data/particles/bubble | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `140aee7fe9965108b72a9103b76abe9d06c08e1a23ff355de6149b12c0ecd88f.png` | base/data/particles/nut | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `2552a7e26f30706924cda411f4c00f59394594a2a9dff688a73792c417108a0a.png` | base/data/particles/bricks | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `344e6caa22b8b155b88f6a011ffda99bf896df18f48e557650fd03613416632e.png` | base/data/particles/dot | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `347592341ee4138eec497a62e49f3d37ea7ff8754f8d4d4ecc51be603a531200.png` | add-ons/projectile_radio_wave/bolt | family: Projectile_Radio_Wave | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 | projectile_radio_wave/assets/textures/347592341ee4138eec497a62.png |
| `3df74c5a9ec89ecaea639c4ee71d5dd7b67fbe2261691ea538df233c56f197c2.png` | base/data/particles/heart | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `415d0c5c78393950bb3bd26e414dc406b7dacad3c2b798605c0ca5ddba338aa1.png` | base/data/particles/pain | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `47e8329feaeb83fe324444b510dddde4da21e6156cf667fa55a20f2a3485b103.png` | base/data/particles/exclamation | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `49e02994a93b2dc364153f9c48c73f75f1cd99c081ab7cc2027beb94168aa1c7.png` | base/data/particles/ring | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `596ee298c9a0a88518fc4d75865c586a9303e4366b4d6ba56afb8440bf51e64b.png` | base/data/foliage/beargrass | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1, base/foliage-pack-003/foliage.json×1 |  |
| `82d08dbd217dcc52d310e9ae6d5f56d4a0b548a6234921304a8516cf2a8c4cf6.jpg` | base/lighting/flare | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `9d4b22dbcf0248fd95167ecdafca0888d2d02e1a251c243235403e174359c66f.png` | base/data/particles/chunk | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `a877cfed2af34d8ab775c35d92c83befc19d45fecae1fce965fa8b6e10615cf8.png` | add-ons/projectile_pong/square | family: Projectile_Pong | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 | projectile_pong/assets/textures/a877cfed2af34d8ab775c35d.png, projectile_pong/assets/textures/a877cfed2af34d8ab775c35d92c83befc19d45fecae1fce965fa8b6e10615cf8.png |
| `bab02d9cd4226decea95ab693d06513ef736670ddd175d142ca56ad502d6fc44.png` | base/data/particles/star1 | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `bb26361ba0147837dc2d37ca5a5ad3307c7a5d517bf7a8ab8fa9154784faa9f0.png` | base/data/particles/qmark | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `bce09397c3e44ea34ef544c8e520f27a5b5e98658a7f5b77d6c9c2bdf201e9ad.png` | base/data/particles/cloud | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `cc3a22eb48d3ab6646ebd9416ba57e507ab9d3a3453622b357ccaa3f895cdeec.png` | base/data/particles/thinring | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `d1d2d333c28f4c88187842d002c8ff0c953c5deee7f26a1d9860cb7723cd33b1.png` | base/lighting/corona | v20-vanilla | base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `effects.json` | — | bri-native | — |  |
| `provenance/effective-declarations.json` | — | bri-native | — |  |
| `report.json` | — | bri-native | — |  |

</details>

<details><summary>`effects-runtime-pack-005` — 21 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `077cc5013af98d02fd3c35aa429f67d3569081d105890a4fcf23da4ed9f16926.png` | base/data/particles/bubble | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `140aee7fe9965108b72a9103b76abe9d06c08e1a23ff355de6149b12c0ecd88f.png` | base/data/particles/nut | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `2552a7e26f30706924cda411f4c00f59394594a2a9dff688a73792c417108a0a.png` | base/data/particles/bricks | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `344e6caa22b8b155b88f6a011ffda99bf896df18f48e557650fd03613416632e.png` | base/data/particles/dot | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `347592341ee4138eec497a62e49f3d37ea7ff8754f8d4d4ecc51be603a531200.png` | add-ons/projectile_radio_wave/bolt | family: Projectile_Radio_Wave | base/effects-pass-004/effects.json×1 | projectile_radio_wave/assets/textures/347592341ee4138eec497a62.png |
| `3df74c5a9ec89ecaea639c4ee71d5dd7b67fbe2261691ea538df233c56f197c2.png` | base/data/particles/heart | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `415d0c5c78393950bb3bd26e414dc406b7dacad3c2b798605c0ca5ddba338aa1.png` | base/data/particles/pain | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `47e8329feaeb83fe324444b510dddde4da21e6156cf667fa55a20f2a3485b103.png` | base/data/particles/exclamation | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `49e02994a93b2dc364153f9c48c73f75f1cd99c081ab7cc2027beb94168aa1c7.png` | base/data/particles/ring | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `596ee298c9a0a88518fc4d75865c586a9303e4366b4d6ba56afb8440bf51e64b.png` | base/data/foliage/beargrass | v20-vanilla | base/effects-pass-004/effects.json×1, base/foliage-pack-003/foliage.json×1 |  |
| `82d08dbd217dcc52d310e9ae6d5f56d4a0b548a6234921304a8516cf2a8c4cf6.jpg` | base/lighting/flare | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `9d4b22dbcf0248fd95167ecdafca0888d2d02e1a251c243235403e174359c66f.png` | base/data/particles/chunk | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `a877cfed2af34d8ab775c35d92c83befc19d45fecae1fce965fa8b6e10615cf8.png` | add-ons/projectile_pong/square | family: Projectile_Pong | base/effects-pass-004/effects.json×1 | projectile_pong/assets/textures/a877cfed2af34d8ab775c35d.png, projectile_pong/assets/textures/a877cfed2af34d8ab775c35d92c83befc19d45fecae1fce965fa8b6e10615cf8.png |
| `bab02d9cd4226decea95ab693d06513ef736670ddd175d142ca56ad502d6fc44.png` | base/data/particles/star1 | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `bb26361ba0147837dc2d37ca5a5ad3307c7a5d517bf7a8ab8fa9154784faa9f0.png` | base/data/particles/qmark | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `bce09397c3e44ea34ef544c8e520f27a5b5e98658a7f5b77d6c9c2bdf201e9ad.png` | base/data/particles/cloud | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `cc3a22eb48d3ab6646ebd9416ba57e507ab9d3a3453622b357ccaa3f895cdeec.png` | base/data/particles/thinring | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `d1d2d333c28f4c88187842d002c8ff0c953c5deee7f26a1d9860cb7723cd33b1.png` | base/lighting/corona | v20-vanilla | base/effects-pass-004/effects.json×1 |  |
| `effects.json` | — | bri-native | — |  |
| `manifest.json` | — | bri-native | — |  |
| `weapon-source-proof.json` | — | bri-native | — |  |

</details>

<details><summary>`environments-001` — 110 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `0065f567802faec25973b02c372baba600cb1eded97d21abf5c1d36333c20abb.jpg` | add-ons/ground_bedroom/wood01.ground texture [Add-Ons/Ground_Bedroom/wood01.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×6 |  |
| `01c216550f655059bf7259a882a4a434591bca9f0e2688386ce109f4358c564a.jpg` | add-ons/sky_heat2/heat2.dml face 3 [Add-Ons/Sky_Heat2/4.jpg] | no folder: sky_heat2 | own-pack only |  |
| `053b510ac86d417eb448d65f5c05e0a6f06d0f2128d5ede008b9ccfa77108af4.jpg` | add-ons/sky_spooky1/spooky1.dml thumbnail [Add-Ons/Sky_Spooky1/Spooky1-thumb.jpg] | no folder: sky_spooky1 | own-pack only |  |
| `06ba3d206b913c9dc695cf69aec92f857c6b42d5ded8701b44bafa2ccffef7a1.jpg` | add-ons/sky_blue2/blue2.dml face 2 [Add-Ons/Sky_Blue2/3.jpg] | no folder: sky_blue2 | base/map-bundle-017/bundle.json×2 |  |
| `0977901e649325fc98a2760381f1fc68fa185d71a25c806df1e8d09f61b2319e.png` | add-ons/ground_plate/plate.ground texture [Add-Ons/Ground_Plate/plate.png] | no folder: ground_plate | own-pack only |  |
| `09c90f361a3b7253e6a220dfc8469a7aa6a33fa49416a1966c4b0d4098fdc9b6.png` | add-ons/sky_halloween/halloween.dml face 3 [Add-Ons/Sky_Halloween/4.png] | no folder: sky_halloween | base/map-bundle-017/bundle.json×1 |  |
| `0b6be6589a5ae63c741f1b6f93138d66ca2cf211da396fdaaf5a673d4952074b.jpg` | add-ons/ground_bedroom/particleboard.ground texture [Add-Ons/Ground_Bedroom/particleBoard.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×4 |  |
| `177567a5965f586c5b70aa1fc56e0b2b58cbdd4808b2dca4e45195877e872ab2.jpg` | Add-Ons/Sky_Heat2/7.jpg | no folder: Sky_Heat2 | own-pack only |  |
| `1837110b61f79c37c43ae8b243623be723376bfab963b46fe39fe2f36bae912f.jpg` | add-ons/ground_plate/plate.ground thumbnail [Add-Ons/Ground_Plate/plate-thumb.jpg] | no folder: ground_plate | own-pack only |  |
| `188230f82cd29a31ec22f15a88a31e9ecc5911869d7c1c0a13dd28eb4a71e265.jpg` | Add-Ons/Sky_Spooky1/7.jpg | no folder: Sky_Spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `1d38d1e5b06b93f84cd1f9d32ead93a0cecdcdc2c635c65f98ce928a77aea98a.jpg` | add-ons/ground_tt/grass.ground texture [Add-Ons/Ground_TT/grass.jpg] | no folder: ground_tt | own-pack only |  |
| `1d579c3c694d45c8d63e7cf652614ecf8b3db7cf675296d5de3e89fcc6b93a3a.jpg` | add-ons/sky_blank/white.dml thumbnail [Add-Ons/Sky_Blank/white-thumb.jpg] | no folder: sky_blank | own-pack only |  |
| `1d90b43faa93b4a86aaf9dda88342fdf470a95c5e82560108b7c091f53507402.jpg` | add-ons/sky_spooky1/spooky1.dml face 4 [Add-Ons/Sky_Spooky1/5.jpg] | no folder: sky_spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `21a13259848f924fc02a23cd973cc791694327aff7634442bfb4196b31a7e2cb.png` | add-ons/sky_slate_desert/slate_desert.dml face 5 [Add-Ons/Sky_Slate_Desert/cloudy02_6.png] | no folder: sky_slate_desert | own-pack only |  |
| `2775e38476c7ca5cd2f4dab1888d5cb50210e59f208a35077bca6db0c21b3253.jpg` | add-ons/sky_skylands/skylands.dml face 0 [Add-Ons/Sky_Skylands/4_5.jpg] | no folder: sky_skylands | base/map-bundle-017/bundle.json×1 |  |
| `281bba0b4c50939b1db9f446074a6276c2cbb76ae66fc338682abdca519d210d.jpg` | add-ons/sky_sunset/sunset.dml face 4 [Add-Ons/Sky_Sunset/sunset5.jpg] | no folder: sky_sunset | base/map-bundle-017/bundle.json×3 |  |
| `2d9e4449b663a27e8e4f516f1323d2cb3f4c2f990c610f3df65b0e52710ae1a5.jpg` | add-ons/sky_spooky3/spooky3.dml face 1 [Add-Ons/Sky_Spooky3/2.jpg] | no folder: sky_spooky3 | base/map-bundle-017/bundle.json×1 |  |
| `2e10c022ca97d03e31b9efa4e9b70f2c02f340dd7f8963577a0e048d39939471.jpg` | add-ons/sky_sunset/sunset.dml face 2 [Add-Ons/Sky_Sunset/sunset1.jpg] | no folder: sky_sunset | base/map-bundle-017/bundle.json×3 |  |
| `2feb784bf0284689c6a13257869af78863f01497c22f288f3f408c9ff84ed792.png` | Add-Ons/Sky_Slate_Storm/clouds1.png | no folder: Sky_Slate_Storm | base/map-bundle-017/bundle.json×1 |  |
| `3412e9d141ee2ebbb684ea75974ae6ce63f5fad2ecc7f832080f96b7334c19ab.jpg` | add-ons/ground_tt/grass.ground thumbnail [Add-Ons/Ground_TT/grass-thumb.jpg] | no folder: ground_tt | own-pack only |  |
| `3561ebd5ec0fb1295ed24688b8aabda6799a9faf8e9664296e957624834a9c84.jpg` | Add-Ons/Water_Default/TSwater1.jpg | no folder: Water_Default | base/map-bundle-017/bundle.json×12 |  |
| `361ae9fd2b689724c26967eaf08befc352e02ac2736355cd57747978fe415b20.jpg` | add-ons/ground_bedroom/zinc03.ground thumbnail [Add-Ons/Ground_Bedroom/zinc03-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `365bfeb0e3fdf436d1d5abe392cfd7f84875e423a1092116cc283291e60a72b9.jpg` | add-ons/ground_tt/gravelly-walk.ground thumbnail [Add-Ons/Ground_TT/gravelly-walk-thumb.jpg] | no folder: ground_tt | own-pack only |  |
| `3c50fe26e368c416ee4b0b7ee600fc236a1bf38d2ec7b9e3a610eca0a0bf5a3d.jpg` | add-ons/sky_spooky3/spooky3.dml face 3 [Add-Ons/Sky_Spooky3/4.jpg] | no folder: sky_spooky3 | base/map-bundle-017/bundle.json×1 |  |
| `4277a766f566295dc78717a26f0be7099b335355e4357ffac29817f31569ba3a.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 0 [Add-Ons/Sky_Slate_Desert/cloudy02_1.jpg] | no folder: sky_slate_desert | base/map-bundle-017/bundle.json×1 |  |
| `49151ae193879bfc1ff69c3d8867adb71a24674990728769e74e026d7d84d0d5.jpg` | add-ons/ground_bedroom/ttasphalt01.ground texture [Add-Ons/Ground_Bedroom/TTasphalt01.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×4 |  |
| `4997b91a1e87de894a0b77d6d38d2dad3e94fd3399e1a4201f6d21c63bc78b7b.png` | Add-Ons/Water_White/white.png | no folder: Water_White | own-pack only |  |
| `4ad5720abcd1f775dc2a453fd75d071de38f43ef8a7bcc11109995e4e90e2d9e.jpg` | add-ons/ground_bedroom/ttasphalt01.ground thumbnail [Add-Ons/Ground_Bedroom/TTasphalt01-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `4bdb849caaec236d74d8b779ade5701b98d7e8ee799fab7fbb3e8dee3e284a37.jpg` | Add-Ons/Sky_Blue2/7.jpg; Add-Ons/Sky_Skylands/7.jpg | no folder: Sky_Blue2 | base/map-bundle-017/bundle.json×3 |  |
| `4cb9aaf2d5333adb0730146e25b0c68659d080cd5785162d29e3d1c8bc77030f.jpg` | add-ons/ground_bedroom/zinc03.ground texture [Add-Ons/Ground_Bedroom/zinc03.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×6 |  |
| `4ce1e72d968fd7d53a7f532351bacacfaa6a8a258d4467d335b1bce6d6168692.jpg` | Add-Ons/Sky_Sunset/sunset6.jpg | no folder: Sky_Sunset | base/map-bundle-017/bundle.json×3 |  |
| `5037b66d26a1a32fb1a863d46b1eba4dabfce65478026c1452783027c9b50f19.jpg` | add-ons/ground_tt/cement-pebbled.ground thumbnail [Add-Ons/Ground_TT/cement-pebbled-thumb.jpg] | no folder: ground_tt | own-pack only |  |
| `504c0e10d520a31b17cf31f994f1011be0e485ee81aa0b33a807df842c74a836.jpg` | add-ons/sky_sunset/sunset.dml face 0 [Add-Ons/Sky_Sunset/sunset3.jpg] | no folder: sky_sunset | base/map-bundle-017/bundle.json×3 |  |
| `529d18c9458dbe1b95ba58dfcf52cc81940363321e962b628006caa5cc035bd3.jpg` | add-ons/ground_tt/cement-pebbled.ground texture [Add-Ons/Ground_TT/cement-pebbled.jpg] | no folder: ground_tt | own-pack only |  |
| `53ea67f740e849ef6a76f56b952383863a64838358c132e20bbc38f215b4c973.jpg` | add-ons/sky_blue2/blue2.dml face 1 [Add-Ons/Sky_Blue2/2.jpg] | no folder: sky_blue2 | base/map-bundle-017/bundle.json×2 |  |
| `573a4c8a80c32b2c7156271252f0bd82643e1494d3fa5794a2e6c637f2a95d59.jpg` | add-ons/sky_skylands/skylands.dml face 1 [Add-Ons/Sky_Skylands/4_4.jpg] | no folder: sky_skylands | base/map-bundle-017/bundle.json×1 |  |
| `581c35ff9129c086c9bc307d77516392ad6c7bbf599d9a34bc5359aff35c3ffe.jpg` | add-ons/sky_limbo/limbo.dml thumbnail [Add-Ons/Sky_Limbo/limbo-thumb.jpg] | no folder: sky_limbo | own-pack only |  |
| `5ec359b71f6f420f38809896117688be8d13dde433a5a9715bc13afb8c7056fa.png` | add-ons/ground_white/white.ground texture [Add-Ons/Ground_White/white.png] | no folder: ground_white | own-pack only |  |
| `622f31112882d846684a8a64c46465ffa3872e984c3767e852911e02f23ff0b3.jpg` | add-ons/sky_heat2/heat2.dml thumbnail [Add-Ons/Sky_Heat2/heat2-thumb.jpg] | no folder: sky_heat2 | own-pack only |  |
| `636aab1a6f9f9bbf9db7a39fa01986ca416cadd8e0963a53ddebbe7763436789.png` | add-ons/sky_halloween/halloween.dml face 4 [Add-Ons/Sky_Halloween/5.png] | no folder: sky_halloween | base/map-bundle-017/bundle.json×1 |  |
| `671b1f3752f1846165c2e0f89b711fb76b1c38bd8e83a55b027d55ff64d91fd4.jpg` | add-ons/ground_bedroom/carpet1.ground texture [Add-Ons/Ground_Bedroom/carpet1.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×2 |  |
| `6efe32d4ecef5b4bbb56dbd6c9f7e43fc778253a51c8842f0000cc9b450ec1d6.jpg` | add-ons/sky_skylands/skylands.dml face 5 [Add-Ons/Sky_Skylands/4_6.jpg] | no folder: sky_skylands | base/map-bundle-017/bundle.json×1 |  |
| `708ee61a698ada093a495dac06121ed97f9d670922d26ba72ba2bd3138b19f8b.jpg` | add-ons/sky_heat2/heat2.dml face 1 [Add-Ons/Sky_Heat2/2.jpg] | no folder: sky_heat2 | own-pack only |  |
| `70b1a50f03fd5b856f657380a11220f16ece139c2eb0a84e305e6a422d2e6bba.jpg` | add-ons/sky_slate_storm/slate_storm.dml thumbnail [Add-Ons/Sky_Slate_Storm/Slate_Storm-thumb.jpg] | no folder: sky_slate_storm | own-pack only |  |
| `715f5ec7efde5d4f24827bb9ca6092dda35ee33ba4b8a75302778c8a30f7986c.png` | add-ons/sky_halloween/halloween.dml face 1 [Add-Ons/Sky_Halloween/2.png] | no folder: sky_halloween | base/map-bundle-017/bundle.json×1 |  |
| `74d11b0fb277ede8be7701001a4a95a2e8eaea95cf4182264e6efef4af3e52b0.jpg` | add-ons/sky_blue2/blue2.dml thumbnail [Add-Ons/Sky_Blue2/Blue2-thumb.jpg] | no folder: sky_blue2 | own-pack only |  |
| `78f00af88a8d3ba2894cfe10e39c59083ef6f7f51e634638cb7f45e2cf5b5bc0.jpg` | add-ons/sky_blue2/blue2.dml face 3 [Add-Ons/Sky_Blue2/4.jpg] | no folder: sky_blue2 | base/map-bundle-017/bundle.json×2 |  |
| `79068da8226eb435070decc0620f5d24331fb8db03c8f77322ba5a320b96ae6b.jpg` | add-ons/ground_bedroom/ttcementblue01.ground thumbnail [Add-Ons/Ground_Bedroom/TTcementBlue01-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `7966704539e52e5e50967131f17023eb045179a7b96f006bda5502584b81e62e.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 2 [Add-Ons/Sky_Slate_Desert/cloudy02_3.jpg] | no folder: sky_slate_desert | base/map-bundle-017/bundle.json×1 |  |
| `7c032a0ad1beea319a58d4d8c446b38a62e21128403cc1dd34077f52a0b0575c.png` | add-ons/sky_halloween/halloween.dml face 2 [Add-Ons/Sky_Halloween/3.png] | no folder: sky_halloween | base/map-bundle-017/bundle.json×1 |  |
| `83fcf1163bfd197d96ba02c323087d11574d7210a0e945d071d398a1d5b5a24e.jpg` | add-ons/sky_sunset/sunset.dml thumbnail [Add-Ons/Sky_Sunset/Sunset-thumb.jpg] | no folder: sky_sunset | own-pack only |  |
| `89293cdcccd980322d899809edad7f7ff6049979bb2cd7cb96879964864be295.jpg` | add-ons/sky_spooky3/spooky3.dml face 0 [Add-Ons/Sky_Spooky3/1.jpg] | no folder: sky_spooky3 | base/map-bundle-017/bundle.json×1 |  |
| `8fcef1f330fe19f5d0f5244dee0582f50dcc943d08412fdef3c76026d9e0d497.png` | add-ons/ground_lava/groundlava.ground texture [Add-Ons/Ground_Lava/groundLava.png] | no folder: ground_lava | own-pack only |  |
| `945953fa96aaadf44b2140ad2359ff7a3c08e9910c6c328cb19076a5c9aa8287.jpg` | add-ons/sky_spooky1/spooky1.dml face 0 [Add-Ons/Sky_Spooky1/2.jpg] | no folder: sky_spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `9d8f692183ee8d07dd5f83e8131180100af07239856537872afa1439fff80776.jpg` | add-ons/sky_blank/defaultdaycycle.dml thumbnail [Add-Ons/Sky_Blank/defaultDayCycle-thumb.jpg] | no folder: sky_blank | own-pack only |  |
| `9fe527950686043d4e71d5c6bb01fedf9bd9ac1a2c80202f5eaadba2b2234f8c.png` | Add-Ons/Sky_Slate_Storm/water_splash.png | no folder: Sky_Slate_Storm | own-pack only |  |
| `a003d8acded5b64ade42d3f690a7827b4912ee5b58751a8062ef389d6295788a.jpg` | add-ons/sky_skylands/skylands.dml thumbnail [Add-Ons/Sky_Skylands/Skylands-thumb.jpg] | no folder: sky_skylands | own-pack only |  |
| `a159e5159df5ddf17a610c3db6c547fb60d0e14763f6f2f2868668b5e2264498.jpg` | add-ons/water_default/default.water thumbnail [Add-Ons/Water_Default/default-thumb.jpg] | no folder: water_default | own-pack only |  |
| `a188c14fff25dff54c738b5305042e87d34fc818ac98c9c3fb9aca039c4d8e9a.jpg` | add-ons/sky_spooky1/spooky1.dml face 3 [Add-Ons/Sky_Spooky1/1.jpg] | no folder: sky_spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `a37c3b0266b934638b1596584554d8c8d633b2802caed3428bbebd4e6e639a96.png` | Add-Ons/Sky_Slate_Storm/clouds3.png | no folder: Sky_Slate_Storm | base/map-bundle-017/bundle.json×1 |  |
| `a3d3d9b1871756adb3b9906481bf98ced680d3253e522dd0994a0d1ac2c520c4.jpg` | add-ons/sky_spooky3/spooky3.dml face 2 [Add-Ons/Sky_Spooky3/3.jpg] | no folder: sky_spooky3 | base/map-bundle-017/bundle.json×1 |  |
| `a537800da79406cc302fd52f0a010085992df5de40a9c1e6c80436316d1f8eca.jpg` | add-ons/sky_spooky1/spooky1.dml face 1 [Add-Ons/Sky_Spooky1/3.jpg] | no folder: sky_spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `a98e15226c2aba1e10df950699dcc489afda6d5a93823f18516c4b950c40bd98.jpg` | add-ons/ground_bedroom/ttcementsand01.ground thumbnail [Add-Ons/Ground_Bedroom/TTcementSand01-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `b31dda1a0011d33ae50f20290cd5780edacdd1ecd655cb3833de30c6c4822915.jpg` | add-ons/sky_blue2/blue2.dml face 5 [Add-Ons/Sky_Blue2/6.jpg] | no folder: sky_blue2 | base/map-bundle-017/bundle.json×2 |  |
| `b324164932f0af7d9366bc4370440ec79e67f4e1712db99e436cca59e4435b26.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 4 [Add-Ons/Sky_Slate_Desert/cloudy02_5.jpg] | no folder: sky_slate_desert | base/map-bundle-017/bundle.json×1 |  |
| `b45546e691c59b370351b4d0c18b97dc2695124a5856a77a21d582b6af424f91.jpg` | add-ons/ground_bedroom/ttcementsand01.ground texture [Add-Ons/Ground_Bedroom/TTcementSand01.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×7 |  |
| `b51c238ef0b5f2866349d656f3973a5036b099f33cffeaba796ecaaf7f4976e6.jpg` | add-ons/sky_halloween/halloween.dml thumbnail [Add-Ons/Sky_Halloween/halloween-thumb.jpg] | no folder: sky_halloween | own-pack only |  |
| `b543de3430c7eb03da20d17277bab9a55206bea5a50fccd28cfeefbd314a54d7.jpg` | Add-Ons/Sky_Slate_Desert/cloudy02_7.jpg | no folder: Sky_Slate_Desert | base/map-bundle-017/bundle.json×1 |  |
| `b614de79a163e5e969830b9d5fdf198a758f5cd5033a4c2cbd554de38844027c.jpg` | add-ons/sky_heat2/heat2.dml face 2 [Add-Ons/Sky_Heat2/3.jpg] | no folder: sky_heat2 | own-pack only |  |
| `b68de61392c506377e0d673fa36e239a47b67e603bdcb9cbf61d4ddbcd9722ff.png` | add-ons/sky_blank/defaultdaycycle.dml face 0 [Add-Ons/Sky_Blank/white.png] | no folder: sky_blank | own-pack only |  |
| `b6ec9b40c5a9c36c67798b58bf46d59dd6346eebf445e6627ea2b13eaa76046d.jpg` | add-ons/sky_heat2/heat2.dml face 5 [Add-Ons/Sky_Heat2/6.jpg] | no folder: sky_heat2 | base/map-bundle-017/bundle.json×1 |  |
| `b7f2d789fa46a6e658dd247371c0c62cca376256bc6b262803aaa34df16c1b46.jpg` | add-ons/sky_slate_storm/slate_storm.dml face 0 [Add-Ons/Sky_Slate_Storm/2.jpg] | no folder: sky_slate_storm | base/map-bundle-017/bundle.json×8 |  |
| `b847d7527916c80af2778c3904f21b63aafd0709de5c99e31e2b86e4022cfb2d.jpg` | add-ons/sky_skylands/skylands.dml face 3 [Add-Ons/Sky_Skylands/4_2.jpg] | no folder: sky_skylands | base/map-bundle-017/bundle.json×1 |  |
| `b8d899b1e9073365789f27166dc5cdc78141e703c83e7a557ffc2fafee0cd82a.jpg` | add-ons/ground_tt/gravelly-walk.ground texture [Add-Ons/Ground_TT/gravelly-walk.jpg] | no folder: ground_tt | own-pack only |  |
| `b90d2a287357fa724bfd223fedf8824fc3935a6e81f6f3b86ed15c867ba4762d.jpg` | add-ons/sky_slate_desert/slate_desert.dml thumbnail [Add-Ons/Sky_Slate_Desert/Slate_Desert-thumb.jpg] | no folder: sky_slate_desert | own-pack only |  |
| `bad49207df5b7c2202f5548667ad3346ffbf14c256a2c69a1aef732a8db5cc15.jpg` | add-ons/sky_sunset/sunset.dml face 3 [Add-Ons/Sky_Sunset/sunset4.jpg] | no folder: sky_sunset | base/map-bundle-017/bundle.json×3 |  |
| `bb37cabf06423b3e720ba35538bc27681530f7d1588278f5ea7a7c55548c2fec.jpg` | add-ons/water_lava/lava.water thumbnail [Add-Ons/Water_Lava/lava-thumb.jpg] | no folder: water_lava | own-pack only |  |
| `c0a680981f8aef6eae48c6da7ad8590d51bcb05c62661b5d74f4bbc688c77c75.jpg` | add-ons/sky_spooky3/spooky3.dml face 4 [Add-Ons/Sky_Spooky3/5.jpg] | no folder: sky_spooky3 | base/map-bundle-017/bundle.json×1 |  |
| `c8d4aa1e4fedb84f647f9375aea0efca04c18a0ba877601b636aeaeb1cba5071.jpg` | add-ons/sky_spooky3/spooky3snow.dml thumbnail [Add-Ons/Sky_Spooky3/Spooky3Snow-thumb.jpg] | no folder: sky_spooky3 | own-pack only |  |
| `d0e13a622640b655e32bf17877ecab0bec10432e1ef76f23c095ea93fcba75c2.jpg` | add-ons/ground_lava/groundlava.ground thumbnail [Add-Ons/Ground_Lava/groundLava-thumb.jpg] | no folder: ground_lava | own-pack only |  |
| `d3dcc7c5b4870fc03f62ca80b124e7f8e889b43358bda346d74e14e0d20ea9de.jpg` | add-ons/sky_heat2/heat2.dml face 0 [Add-Ons/Sky_Heat2/1.jpg] | no folder: sky_heat2 | own-pack only |  |
| `d44c1a43b480297a631b684bf256a09f3aed3a439277030f92c2e3dea3d7d947.jpg` | add-ons/sky_heat2/heat2.dml face 4 [Add-Ons/Sky_Heat2/5.jpg] | no folder: sky_heat2 | own-pack only |  |
| `d76bd999c5d66ac28bb4c7457c937d9e12d5a2fbc471a0add8639d7cb32977e6.png` | Add-Ons/Water_Lava/Lava.png | no folder: Water_Lava | own-pack only |  |
| `d7e5fb7b71ed7e61987e2ec77b5fa436062a596c81d3a0e544acce9fde99a202.jpg` | add-ons/ground_tt/dirt.ground thumbnail [Add-Ons/Ground_TT/dirt-thumb.jpg] | no folder: ground_tt | own-pack only |  |
| `dc61f61b9edcd47b8d17fd0c8ab9f883bd30ca50498fd19ec1181b8943eea923.jpg` | add-ons/sky_spooky1/spooky1.dml face 5 [Add-Ons/Sky_Spooky1/6.jpg] | no folder: sky_spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `dd882a8441f99a7e18f57e5d5e8aace6f71cbdae33daac8b5c9f91431110c869.png` | add-ons/sky_halloween/halloween.dml face 5 [Add-Ons/Sky_Halloween/6.png] | no folder: sky_halloween | base/map-bundle-017/bundle.json×2 |  |
| `df085818a54e9f870cbd6e320f9ec71560d1c2f98ca253ebd77f5f60e60f8bcf.jpg` | add-ons/sky_blue2/blue2.dml face 4 [Add-Ons/Sky_Blue2/5.jpg] | no folder: sky_blue2 | base/map-bundle-017/bundle.json×2 |  |
| `df4787e6988cb1ba1475aa831be463109bf7a4c4e3a084fad575740c99023259.jpg` | add-ons/sky_skylands/skylands.dml face 2 [Add-Ons/Sky_Skylands/4_3.jpg] | no folder: sky_skylands | base/map-bundle-017/bundle.json×1 |  |
| `dfd05b3b7fff72669f94d961eb287be36a02afa24671ef934102f1d984133f7c.jpg` | add-ons/sky_blue2/blue2.dml face 0 [Add-Ons/Sky_Blue2/1.jpg] | no folder: sky_blue2 | base/map-bundle-017/bundle.json×2 |  |
| `e367db55daf2b4a492c692974bd20fba562902277725a59d888923c14a51c311.jpg` | add-ons/ground_bedroom/carpet1.ground thumbnail [Add-Ons/Ground_Bedroom/carpet1-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `e72c37294d709f5939b86c8f6a8414ae3d7d2240b27e42e8368197596d6a259a.jpg` | add-ons/ground_tt/marble-tile.ground texture [Add-Ons/Ground_TT/marble-tile.jpg] | no folder: ground_tt | own-pack only |  |
| `e82421993d4544183b54a2a94a2956d5543b1e5db7d4b43489bda82787d4dad6.jpg` | add-ons/ground_bedroom/particleboard.ground thumbnail [Add-Ons/Ground_Bedroom/particleBoard-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `e981f8f05bdcf722177d26e50b50194f285d00ecc49b832648ea96d5f3925f73.png` | add-ons/sky_halloween/halloween.dml face 0 [Add-Ons/Sky_Halloween/1.png] | no folder: sky_halloween | base/map-bundle-017/bundle.json×1 |  |
| `ecad02b99b38e7511f5bb04384f2c88bdedf9df36b848f798cfffca8aa1569d3.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 3 [Add-Ons/Sky_Slate_Desert/cloudy02_4.jpg] | no folder: sky_slate_desert | base/map-bundle-017/bundle.json×1 |  |
| `eccef689ba9f713baeef7d773e271e753712f2c52fba0b0951ccb8bee7bf4a1f.jpg` | add-ons/water_brick/brick.water thumbnail [Add-Ons/Water_Brick/brick-thumb.jpg] | no folder: water_brick | own-pack only |  |
| `ef5ee7a9736dc2c4b22303a129cfa3943219e401705d4358cd7fcba60d56f329.jpg` | add-ons/sky_sunset/sunset.dml face 5 [Add-Ons/Sky_Sunset/default.jpg] | no folder: sky_sunset | base/map-bundle-017/bundle.json×3 |  |
| `ef78d1481f91794e6b3d6ee97017bd8a0e06fc54f89627bf22b42317f91cb1f2.jpg` | add-ons/sky_spooky3/spooky3.dml thumbnail [Add-Ons/Sky_Spooky3/Spooky3-thumb.jpg] | no folder: sky_spooky3 | own-pack only |  |
| `eff01e5d0f98435f6cfcf4729baf1b61ab911aee5952e7b3e9bd7f074b5caddb.jpg` | add-ons/ground_bedroom/ttcementblue01.ground texture [Add-Ons/Ground_Bedroom/TTcementBlue01.jpg] | no folder: ground_bedroom | base/map-bundle-017/bundle.json×6 |  |
| `environments.json` | — | bri-native | — |  |
| `f00abe46fbd41a758c9648874071d1e6c93f875e53683bd47bdd6d600b73d235.jpg` | add-ons/sky_sunset/sunset.dml face 1 [Add-Ons/Sky_Sunset/sunset2.jpg] | no folder: sky_sunset | base/map-bundle-017/bundle.json×3 |  |
| `f44f4764d4727c0d3fe61f1cfc74a080d187d57af9b6b132ba4b8554767f5271.png` | Add-Ons/Sky_Slate_Storm/rain.png | no folder: Sky_Slate_Storm | own-pack only |  |
| `f55b206753a633ddb6ab5a90108ec793201d302b34258d1be4fbf08d5df79a41.jpg` | add-ons/ground_tt/marble-tile.ground thumbnail [Add-Ons/Ground_TT/marble-tile-thumb.jpg] | no folder: ground_tt | own-pack only |  |
| `f914cec6bfeaa00e1bc3e093feed62e1860024f869ea9fb32d3097f18cc0c84d.jpg` | Add-Ons/Sky_Spooky3/7.jpg | no folder: Sky_Spooky3 | base/map-bundle-017/bundle.json×2 |  |
| `f9d85602853545a76a46f4424f039c2456036b170e4d35b297d5e3dc8d5104ce.jpg` | add-ons/sky_spooky1/spooky1.dml face 2 [Add-Ons/Sky_Spooky1/4.jpg] | no folder: sky_spooky1 | base/map-bundle-017/bundle.json×3 |  |
| `fc33b0855d54d1c139cd4ec3fa73a39332b01ac7f4cbdae46c8f7243e9d96508.jpg` | add-ons/sky_slate_desert/slate_desert.dml face 1 [Add-Ons/Sky_Slate_Desert/cloudy02_2.jpg] | no folder: sky_slate_desert | base/map-bundle-017/bundle.json×1 |  |
| `fc705c8d5d434dd3f9efd538bff884c64ac145a72c78559fce64bed63adf4958.png` | base/data/specialfx/snow.png | v20-vanilla | own-pack only |  |
| `fcce173c4bf4c7c3f86c7e47c35b55eae34006ae834876eb5dcdb01c5c208f18.jpg` | add-ons/sky_skylands/skylands.dml face 4 [Add-Ons/Sky_Skylands/4_1.jpg] | no folder: sky_skylands | base/map-bundle-017/bundle.json×1 |  |
| `fde30cee6fd32116fa715e770aa079800452671a96d564cc290c35a1f1b36958.png` | Add-Ons/Sky_Slate_Storm/clouds2.png | no folder: Sky_Slate_Storm | base/map-bundle-017/bundle.json×1 |  |
| `ff9318ad3463a76b0b0edb15b35dd48c4120cd8b9588e14150a3da715f0326b3.jpg` | add-ons/ground_bedroom/wood01.ground thumbnail [Add-Ons/Ground_Bedroom/wood01-thumb.jpg] | no folder: ground_bedroom | own-pack only |  |
| `ffa6ae003a6760e0889c8ea42fce97c0b0c63cd84702adf8e03617f6d450d8fa.jpg` | add-ons/ground_tt/dirt.ground texture [Add-Ons/Ground_TT/dirt.jpg] | no folder: ground_tt | own-pack only |  |

</details>

<details><summary>`events-pack-002` — 6 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `25b96cec999db74bb0b02bcee2bd34b4225c40d89a6474124704aedd9423a52d.source` | Add-Ons/Brick_Teledoor/server.cs | no folder: Brick_Teledoor | own-pack only |  |
| `46609a92c6cef0b741711105cf642eab0d5138e2477f566f2c3949b94232e514.source` | Add-Ons/Item_Key/server.cs | family: Item_Key | own-pack only |  |
| `9fc0c02b3412c8e37b2ed607534f955658687e3289beae3fb71f709c2270f7c4.source` | Add-Ons/Item_Sports/support.cs | family: Item_Sports | own-pack only |  |
| `a720f7a188a615276befa34409eda68585ec9abbc629b7a8107f37dcf7b33a9b.source` | recovered/core/allGameScripts-Vanilla.cs | v20-vanilla | base/weather-pack-002/weather.json×1 |  |
| `catalog.json` | — | bri-native | — |  |
| `cb067e190ddbb42480f1d62f83b285a2752a4ab8a192d97449a5248bc9ab97ff.source` | Add-Ons/Map_Tutorial/tutorial.cs | no folder: Map_Tutorial | own-pack only |  |

</details>

<details><summary>`foliage-pack-003` — 3 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `2e3bce4287d220027e4bb1c80f67075b4b486a0f6fb28d2e78fea277ef836ea1.png` | v20.foliage.texture.grass [base/data/foliage/grassComp.png] | v20-derived | own-pack only |  |
| `596ee298c9a0a88518fc4d75865c586a9303e4366b4d6ba56afb8440bf51e64b.png` | v20.foliage.texture.foliage [base/data/foliage/beargrass.png] | v20-derived | base/effects-pass-004/effects.json×1, base/effects-runtime-pack-005/effects.json×1, base/effects-runtime-pack-005/manifest.json×1 |  |
| `foliage.json` | — | bri-native | — |  |

</details>

<details><summary>`item-presentation-pack-010` — 40 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `bounds-evidence.json` | — | bri-native | — |  |
| `item-physics.json` | — | bri-native | — |  |
| `models/1b449102fe3b156700f001938a76ad3e499fb9a612ff74ca1ba4b52ab2513218.glb` | base/data/shapes/empty.dts | v20-vanilla | own-pack only |  |
| `models/4a28aa8b1c2c0973b7316dc2c11f9f74014ac177a6ec96f4757395e2cfd24c77.glb` | base/data/shapes/wrench.dts | v20-vanilla | own-pack only |  |
| `models/60a64a21a6e2eb27e17fbb3b555bcb45de2172b81d7018f40d0d73a1f157537e.glb` | base/data/shapes/wand.dts | v20-vanilla | own-pack only |  |
| `models/6920fcd14aa886be19852cd0fd12b68ae096ad507c3bb999c4c28278b5ef3629.glb` | base/data/shapes/spraycan.dts | v20-vanilla | own-pack only |  |
| `models/69cd32e890dab503522400aa76b12b6485ba46a28c68ca960719f39321f096fa.glb` | base/data/shapes/brickWeapon.dts | v20-vanilla | own-pack only |  |
| `models/a2792b4188b5dd91b6f1367171f0291365e1c14dc3cd9170b040c75b6a131af2.glb` | base/data/shapes/Hammer.dts | v20-vanilla | own-pack only |  |
| `models/a63905fa3179fb2a5b1fa34ec543f8337f1daefcd0791756f83a44a1ca9356bf.glb` | base/data/shapes/transspraycan.dts | v20-vanilla | own-pack only |  |
| `models/b8bb16e53ecf0ac3a2c191a3c9003339128bab7eeaa0b82e6d55703144955c2b.glb` | base/data/shapes/printGun.dts | v20-vanilla | own-pack only |  |
| `presentation.json` | — | bri-native | — |  |
| `textures/108f30e3cb8497e3e8006edc6515d8bf4db6433d669607559be45c867901e270.png` | base/data/shapes/brickbottomloop.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 | tool_newduplicator/content/assets/textures/108f30e3cb8497e3e8006edc.png |
| `textures/1a368a0a4040914551e0a4e07870cb0b257a5a848668df3b51c54b2fc097b96b.png` | base/data/shapes/gray25.png | v20-vanilla | own-pack only | weapon_rocket_launcher/assets/textures/1a368a0a4040914551e0a4e0.png, weapon_rocket_launcher/assets/textures/1a368a0a4040914551e0a4e07870cb0b257a5a848668df3b51c54b2fc097b96b.png… |
| `textures/1ef8d616663aa70080fad21d5975e3573eb1a1bdc25252c2e7c5ed7bfb68aa94.png` | base/data/shapes/red.png | v20-vanilla | own-pack only |  |
| `textures/24f48bfeac5776d77f6c79ad7449cb375ac05736d2faef9f427e8b1a5cc5d011.png` | base/data/shapes/black25.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 | weapon_push_broom/assets/textures/24f48bfeac5776d77f6c79ad.png, weapon_push_broom/assets/textures/24f48bfeac5776d77f6c79ad7449cb375ac05736d2faef9f427e8b1a5cc5d011.png… |
| `textures/2952b59aff9ca6fa0ac15dc7f16a6f47257c91c4ff243f9c954610820ec7473d.png` | base/data/shapes/darkred.png | v20-vanilla | own-pack only |  |
| `textures/2d58a8b2c74a1820205deed289378131ff321a2b456a4805f4d78d3546c62882.png` | base/client/ui/itemicons/printer.png | v20-vanilla | own-pack only |  |
| `textures/319a7295adf95fa9a7f2dc60bb61664cf107137388f83edcab4d8e80a5396684.png` | base/data/shapes/spraycanlabel.png | v20-vanilla | own-pack only |  |
| `textures/3c7ba2b3eb26225f8dc729adc32319760a3c7b203eaed8d1497428ee4bad2564.png` | base/data/shapes/brickramp.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 |  |
| `textures/47ada53dd67c3221cb40fac31a8689a386414109f83906c5f3f561ca889b783a.png` | base/data/shapes/palegreen.png | v20-vanilla | own-pack only |  |
| `textures/493f6947d6c1bd9b767ea06c7896d44188d730202ef91cd1a0439609d1fa8534.png` | base/client/ui/itemicons/wand.png | v20-vanilla | own-pack only |  |
| `textures/56b3c2b662f756905ff34d1e38a32ee062e34b7a4444e45dbe717eb76a6e27e6.png` | base/data/shapes/gray75.png | v20-vanilla | own-pack only |  |
| `textures/66a2ad28964904a96d3b6854dbd76ea23e3f0dfb16fab80ad17532ab4641d330.png` | base/data/shapes/lightblue.png | v20-vanilla | own-pack only |  |
| `textures/6a5d2f604822d9a4f300f21efecf5b2e2e7de4df24ef7573bf6e8682981f1b40.png` | base/data/shapes/brickbottomedge.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 | tool_newduplicator/content/assets/textures/6a5d2f604822d9a4f300f21e.png |
| `textures/6a61fbd963af473dd902c4ec893028883da3c5f98ae5799dca67fa9f4e07f71f.png` | base/data/shapes/megaphoneridge.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 |  |
| `textures/7130d432600d09e7b888abc5681964d68b90b778129d95497ab12d1e56228141.png` | base/data/shapes/black50.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 | weapon_bow/assets/textures/7130d432600d09e7b888abc5.png, weapon_bow/assets/textures/7130d432600d09e7b888abc5681964d68b90b778129d95497ab12d1e56228141.png… |
| `textures/7a6932e912ebca4eae8280c870161e509c1408705deae72d8bdeb785d815490a.png` | base/data/shapes/bricktop.png | v20-vanilla | own-pack only | tool_newduplicator/content/assets/textures/7a6932e912ebca4eae8280c8.png |
| `textures/814b88a56f189b43de540e77a2275864a9d713717b005283215a0dc8e435a3e0.png` | base/data/shapes/white.png | v20-vanilla | own-pack only | bot_shark/content/assets/textures/814b88a56f189b43de540e77.png, tool_newduplicator/content/assets/textures/814b88a56f189b43de540e77.png… |
| `textures/835741a345540513f9216c7c0bc93d18647e96dc4bf4fda8fd614dd263354963.png` | base/data/shapes/gray50.png | v20-vanilla | base/tutorial-pack-003/report.json×1, base/tutorial-pack-003/tutorial.json×1 |  |
| `textures/9035705340f75ec94db64c7bf971328d016a5db99a0b1698300378ec37f2ebd7.png` | base/data/shapes/black75.png | v20-vanilla | own-pack only | bot_shark/content/assets/textures/9035705340f75ec94db64c7b.png, weapon_bow/assets/textures/9035705340f75ec94db64c7b.png… |
| `textures/94cac380828e6e81a1704beb168ae5d9c28dc1b728402b58d592523f3a6fd050.png` | base/client/ui/itemicons/hammer.png | v20-vanilla | own-pack only |  |
| `textures/9b2376b166050a20acdff35f832aaec5fdc76eff678138fc36fddf6eaecfbea7.png` | base/data/shapes/yellow.png | v20-vanilla | own-pack only | weapon_gun/assets/textures/9b2376b166050a20acdff35f.png, weapon_gun/assets/textures/9b2376b166050a20acdff35f832aaec5fdc76eff678138fc36fddf6eaecfbea7.png… |
| `textures/a4df2a8f3753602aa8636056cd6096506be9a2046bfd8ebf598c137f95e7b09a.png` | base/data/shapes/whitecheck.png | v20-vanilla | own-pack only | weapon_gun/assets/textures/a4df2a8f3753602aa8636056.png, weapon_gun/assets/textures/a4df2a8f3753602aa8636056cd6096506be9a2046bfd8ebf598c137f95e7b09a.png… |
| `textures/ca60a37f9aab40d15b1a601d96f380acd2a324a07bc42f9557ebdef3b90846d0.png` | base/data/shapes/brickside.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 |  |
| `textures/cdcccb474219bcde405de4887b5b509bd82b52eb4b101cd1ddc1082ce9a4326b.png` | base/data/shapes/lightyellow.png | v20-vanilla | own-pack only |  |
| `textures/d1145fea5d5c7236287376b37518bbb61307583f58e3a126f473e49f67d32966.png` | base/client/ui/itemicons/wrench.png | v20-vanilla | own-pack only |  |
| `textures/d2543bbe8ad6c7c3adf916540b5cab51c1a47a4707438f1e1cf8d9ab11a4433f.png` | base/data/shapes/blue.png | v20-vanilla | own-pack only | tool_newduplicator/content/assets/textures/d2543bbe8ad6c7c3adf91654.png |
| `textures/d73b39f4eae9e009af49f96fbfb05069f6ae3344e1f837adaab663c1a0bd8e56.png` | base/data/shapes/green.png | v20-vanilla | own-pack only |  |
| `textures/d781980879d206ed12f801e2bcb5aa22824677788b1103e479e954926eb119e8.png` | base/data/shapes/blank.png | v20-vanilla | own-pack only | bot_shark/content/assets/textures/d781980879d206ed12f801e2.png, tool_newduplicator/content/assets/textures/d781980879d206ed12f801e2.png… |
| `textures/f953fefc62ac75b9c15631c5ffbe4e234fc4e36d3bc98b972a971fb8fb1b5875.png` | base/data/shapes/black.png | v20-vanilla | base/avatar-pack-002/avatar.json×1 | bot_shark/content/assets/textures/f953fefc62ac75b9c15631c5.png, weapon_push_broom/assets/textures/f953fefc62ac75b9c15631c5.png… |

</details>

<details><summary>`map-bundle-017` — 859 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `0065f567802faec25973b02c372baba600cb1eded97d21abf5c1d36333c20abb.jpg` | Add-Ons/Map_Bedroom/WOOD01; Add-Ons/Map_Kitchen/WOOD01; Add-Ons/Map_Tutorial/WOOD01; Add-Ons/Map_Bedroom/WOOD01.jpg; Add-Ons/Map_Kitchen/WOOD01.jpg; Add-Ons/Map_Tutorial/WOOD01.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `014e18cf1511f1709d4652a4fd980616841f0317d71cb1316a0f5f537ec409f7.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot88 (baked) | bri-generated | own-pack only |  |
| `0178d0b8654e6e62c06d8009b247a8ab93c113796f44f3cff1480e7881fe9bef.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot194 (baked) | bri-generated | own-pack only |  |
| `01c203144cf491f5b636777b3ba5c8a47827d3522e4312477afbaacf2fd9c7ba.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot51 (baked) | bri-generated | own-pack only |  |
| `0268bf292245c4b130624baeecf8883cc639f552d017981f77fb5751359e565c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot190 (baked) | bri-generated | own-pack only |  |
| `030ac640b6d0438011eef6a285960be55b40249801346b7f26bb15b1cb919279.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot14 (baked) | bri-generated | own-pack only |  |
| `03314b32a024342ffb40ce282104655cf238dc312c3d40ff6063bf56c499947e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot140 (baked) | bri-generated | own-pack only |  |
| `038e0efd77c614e33edc1507f7dc7f4b666579fd762cdd160d1e5afb0190d23e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot166 (baked) | bri-generated | own-pack only |  |
| `0419f0ae506c8c91e45ea99b5758771ae6ffbfd6d334dfe3bb70624e93587ad9.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot48 (baked) | bri-generated | own-pack only |  |
| `04d3b497a5b14bae20465f4dee81d69bffa1617541069d7e97fdaea2a0d042e4.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot5 (baked) | bri-generated | own-pack only |  |
| `04e8ae4723c4b69034fb8b4436f67355778baf505b6adae48ba555494b2000aa.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot133 (baked) | bri-generated | own-pack only |  |
| `04eff983c14e648acf9151e90b91eea8f11dc4de2b5d81ea2de4bbe142823e3e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot169 (baked) | bri-generated | own-pack only |  |
| `052af156954c1c997d1122c1076238933c11f64d2abc697f969aecd107be12e4.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot16 (baked) | bri-generated | own-pack only |  |
| `057aef330805220084b3ff7d626e817fc2ee22c7c3ecb5cde0c83edebac563e5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot87 (baked) | bri-generated | own-pack only |  |
| `05852a8bf597f945c700a37178f19db36eef0e3aa1cf99284c7b4fa4f14d434b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot53 (baked) | bri-generated | own-pack only |  |
| `05c60d7d07e38d172ae7052846c10fa945509247e634f1b54fe563241df47bf8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot42 (baked) | bri-generated | own-pack only |  |
| `05fb2f42334536a6e1d0cfb6667b0e9c3db809a9d581504ddd1c727807afc0b4.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot24 (baked) | bri-generated | own-pack only |  |
| `062a0de209f073d8f0a337901da3966d22f63b827900528318346ee8e8de83d8.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot70 (baked) | bri-generated | own-pack only |  |
| `06452f9dd9c863e09d32957fe62ca8d231daef5e3ff1d66acf2dbbc08ed9bf1f.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot143 (baked) | bri-generated | own-pack only |  |
| `06629cb5749d44a056b0b62e1a79fac4fb73ff2306561dd3f923ad03664c13d6.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot76 (baked) | bri-generated | own-pack only |  |
| `06ba3d206b913c9dc695cf69aec92f857c6b42d5ded8701b44bafa2ccffef7a1.jpg` | base/data/skies/Sky_Blue2/3.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `06cd98d6b726c6abb4f72035d03bc1ee71bfe09a1080c9aa228905c466e13514.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot66 (baked) | bri-generated | own-pack only |  |
| `0757836071054ad2328e12e8c4ce36cf98397724ec5c65b18795106c831b3cab.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot103 (baked) | bri-generated | own-pack only |  |
| `076a1391be214e19eb380f7fa8052815c741ef5635be8260025c6342d4ab560a.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot151 (baked) | bri-generated | own-pack only |  |
| `07cb46c0d5514f789e7324b02cdbd1d5f2871104989634b12029a07d7be54dd2.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot199 (baked) | bri-generated | own-pack only |  |
| `083ca12a5a060669d3832c6d6f97811692e75a72f955a0b2e77940314a6a699d.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot54 (baked) | bri-generated | own-pack only |  |
| `08c192087043fb78143cdbe693b212dd8a838ae12bd17d74e35c143a2f48e751.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot68 (baked) | bri-generated | own-pack only |  |
| `08db23f34b73f63552393d6831ff12d30680fb0969a177eae0534c7a940c9df9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot103 (baked) | bri-generated | own-pack only |  |
| `093469d04af8ed62f39d24f23b1e324ab59e2eb6c40013b8abce774c1e3bfc52.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot131 (baked) | bri-generated | own-pack only |  |
| `09c90f361a3b7253e6a220dfc8469a7aa6a33fa49416a1966c4b0d4098fdc9b6.png` | Add-Ons/Map_Halloween_Slate/4.png | no folder: Map_Halloween_Slate | base/environments-001/environments.json×1 |  |
| `0a6d17fa7611b1b5e9b53df7dc6811f4353efc09b636e8befa67ee700feadd9c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot66 (baked) | bri-generated | own-pack only |  |
| `0aa96691265726b3b0c64fb240d578843d43594a4d418f29d8a624ded81caec8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot91 (baked) | bri-generated | own-pack only |  |
| `0acf717081129f27091ef06aa8f0476df66dfbd015edaab996e6913cbbd8ac71.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot8 (baked) | bri-generated | own-pack only |  |
| `0ade0d53fee0e5d626ff633275bf698b1b5dec84dfca9a9cc03e13fc9041eabf.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot93 (baked) | bri-generated | own-pack only |  |
| `0afb4d2efa619b22d4ef5d45d6780495e18f64adcc62cf0968bcfc84ae3ae54d.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot35 (baked) | bri-generated | own-pack only |  |
| `0b6590871bfbea055137250527e6d575ff072d742c5ce7dcaa368ea76bab8897.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot45 (baked) | bri-generated | own-pack only |  |
| `0b6be6589a5ae63c741f1b6f93138d66ca2cf211da396fdaaf5a673d4952074b.jpg` | Add-Ons/Map_Bedroom/PARTICLEBOARD; Add-Ons/Map_Kitchen/PARTICLEBOARD; Add-Ons/Map_Bedroom/PARTICLEBOARD.jpg; Add-Ons/Map_Kitchen/PARTICLEBOARD.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `0ba079042db5616aa0601733b9a72c06bfdbd36f123354882fcea84a79029af0.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot174 (baked) | bri-generated | own-pack only |  |
| `0bd0806e990a9c3f38e9016ecf66423e9b3e1f34d6e9d7a85bf265a0e5e6edb2.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot92 (baked) | bri-generated | own-pack only |  |
| `0c698d1a19e09e7dc5ec07a14d4d2564787072ea575bb04164ca91c349928120.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot176 (baked) | bri-generated | own-pack only |  |
| `0c7458be5f3614c1ad2b7959318433ad7c95049f40f63d72b617880d729222d2.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot75 (baked) | bri-generated | own-pack only |  |
| `0cb4c3b8f162720a8136e4b09794d902503a66e2ea92e3ba7c064d5efcc4c8d9.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot59 (baked) | bri-generated | own-pack only |  |
| `0cbc7eae882c686947da4051bcb36aa40725cc02354c6c4c69fcebd3ae09f6f6.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot9 (baked) | bri-generated | own-pack only |  |
| `0ccecc7ba2c2f71ca50096e540a19c444880daa6990bfc6032c1c04e4636eadb.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot199 (baked) | bri-generated | own-pack only |  |
| `0dd869de91fafc9d5d044e924f2d502a483e2d193c610f17e64a1df45dc7a0c7.scene.json` | v20/add-ons/map_slate_storm_revised/slatestormrevised.mis | v20-derived | base/maps-pass-008/manifest.json×1, base/weather-pack-002/weather.json×1 |  |
| `0e11704cb09b1cda5819ba616c4876735bde7cfa27685ffa30ae3a9c557bba2e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot110 (baked) | bri-generated | own-pack only |  |
| `0e5457418faef9d5a60817b6886277d983e09711011607c4dc3e6ea4849c251f.png` | base/data/shapes/Sharp_Trees/Trees/Main_Maple; base/data/shapes/Sharp_Trees/Trees/Main_Maple.png | v20-vanilla | own-pack only |  |
| `0ecf5e07d60f7dd4082b424a882e28ceeba0d956c7728d6707546729f41a634c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot121 (baked) | bri-generated | own-pack only |  |
| `0edbbf18c4f9ac5d4c0d6769d811278ad452d4e1dfd49135c2064f86e1c2378e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot70 (baked) | bri-generated | own-pack only |  |
| `0f12d9814addeefbbcada178b6e36c2d99e6d916d123c670466be0520e70bcb4.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot61 (baked) | bri-generated | own-pack only |  |
| `0f4c9625f25acdf0519859242f256dbe537766772aa8219221fe33bb670835ef.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot52 (baked) | bri-generated | own-pack only |  |
| `0fedf17aeefaa433d6e73dcf11bdb2a5f1d71275a0d3e470a1b6fe9f6f95dfe5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot56 (baked) | bri-generated | own-pack only |  |
| `1004bcc5512ffa1cc4e7b7412323552ab14115a4bd27504d2ecb3ed770a16f47.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot27 (baked) | bri-generated | own-pack only |  |
| `1130993c577b29c23dba26d65a380ab0a9a2fad5a529a63b97372fad8ff18b33.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot116 (baked) | bri-generated | own-pack only |  |
| `11351f3be832ff5f7cc7c92c69110268a48743fa19db01698ee15c5af8b1fad7.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot62 (baked) | bri-generated | own-pack only |  |
| `122b1e48b37104cf0a50f004d32dd37cb763abf788a64e1a81f9ee5f40fbb865.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot88 (baked) | bri-generated | own-pack only |  |
| `127c38b069a2d337e5c92d119648f455afde0b1ac63d40dd4e0ab96c143270a7.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot65 (baked) | bri-generated | own-pack only |  |
| `12a568cee1fad069371380e0e1e2aee7d4847945adeb749332d803071e047f65.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot29 (baked) | bri-generated | own-pack only |  |
| `12f5dc60c36ced948dd8854ba246eff29c430e3917a1451543d10cc74c03d098.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot102 (baked) | bri-generated | own-pack only |  |
| `133099d468a78d62cfe531259594ebcd9d87a2e80b27564708126694bf591cb2.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot6 (baked) | bri-generated | own-pack only |  |
| `139711efb785285fb3174faf52dcb436f7fc86fc7cd658fb52a098d66b48b28b.jpg` | Add-Ons/Map_Bedroom/TTdirt01; Add-Ons/Map_Kitchen/TTdirt01; Add-Ons/Map_Slopes/TTdirt01; Add-Ons/Map_Bedroom/TTdirt01.jpg; Add-Ons/Map_Kitchen/TTdirt01.jpg; Add-Ons/Map_Slopes/TTdirt01.jpg; Add-Ons/Map_bedroom/TTdirt01.jpg | no folder: Map_Bedroom | own-pack only |  |
| `13b3369125974dbbaf277de3f55c77b09450cf9ad4501d5cf04e3f40a736d4fd.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot141 (baked) | bri-generated | own-pack only |  |
| `13c61ad46188a8543d90c63b12bdc31ea24a07ab21085182740655a7f61cb58a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot50 (baked) | bri-generated | own-pack only |  |
| `13cc5423462cda486dd1fc7c495cfb070ef88ce73edf6caf6442dcf5a09c92ad.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot69 (baked) | bri-generated | own-pack only |  |
| `13cdcd2d6e0055ae77d5e36989c158af6044d5042d4fcca00eab0f359da1883c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot8 (baked) | bri-generated | own-pack only |  |
| `143bf7d41648593f3d564794d29fd42d7946181cc139ee54d6e63994c1cdf043.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot86 (baked) | bri-generated | own-pack only |  |
| `1455edbf6698535018f7a31d7d52923bc6c693dbcda0ccdb5bdda4fa0227a10d.jpg` | Add-Ons/Map_Kitchen/TTSTUCCOSMEARY; Add-Ons/Map_Kitchen/TTSTUCCOSMEARY.jpg | no folder: Map_Kitchen | own-pack only |  |
| `14cb83c2b910e937a78bbe552ba605717676110b5bb4814b0e3d5a7db8a37867.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot58 (baked) | bri-generated | own-pack only |  |
| `14f3dfc6b3d43ad836decb641cc774c0354a7475b9551d95123adc5e00abd769.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot163 (baked) | bri-generated | own-pack only |  |
| `15007aa48b94357188a161be604f178f3c999098854cfe67c6a4da1dbd3a3d39.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot176 (baked) | bri-generated | own-pack only |  |
| `1516d2478daa857f4f2f1aa00f358893d2cfe5c9014aba072c2f10266e771f5a.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot87 (baked) | bri-generated | own-pack only |  |
| `15560c2aadee77093866b04ff56f2ddc0e94d3a42d766fae53c10038d24f1e70.terrain.json` | v20/add-ons/map_kitchendark/kitchendark.ter | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `15bb6868288d14c4d2a2b0df58a8b7bfdb98c0b60049748bb2b3e98acb62359d.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot103 (baked) | bri-generated | own-pack only |  |
| `1658fbd8ea64f4829dae79385152f18c5d8cca29a9eb2df9725115f2757f7660.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot57 (baked) | bri-generated | own-pack only |  |
| `16631e23fa2b15c173dab920df165ff923579169131ef29386d3d46383ba660b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot118 (baked) | bri-generated | own-pack only |  |
| `16a6aafea177f68a5901cce4ce6ed9b31d731c6c12cd61028acc83e190584627.glb` | v20/base/data/shapes/environment/lcdcolon.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `16ba067b5847a712abe011a2a8eac2dfa553e25dd6191a1a6a2f826d14ae54b6.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot114 (baked) | bri-generated | own-pack only |  |
| `1747e202e390d7b3fd0d986f72a5b5d7f5cf0122f120c3e3762fe9e38850bd96.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot64 (baked) | bri-generated | own-pack only |  |
| `177c7c0c20c8a02edceeb9361a852de9b1849e639dc73fae9cce5e54128f3fdb.glb` | v20/base/data/shapes/environment/lcd.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `17d9249ae30771356343633e359d50787d40a4df085ea3bcaa9e06374449d838.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot78 (baked) | bri-generated | own-pack only |  |
| `1845d3cd1631f92f0bd57298832ebf438f7874897a60818509dd9b0e04cba77f.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot98 (baked) | bri-generated | own-pack only |  |
| `187ff5bdebea2f1baeeda095403a30e37b951e2726e45fdba74682f09e3a94a7.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot119 (baked) | bri-generated | own-pack only |  |
| `188230f82cd29a31ec22f15a88a31e9ecc5911869d7c1c0a13dd28eb4a71e265.jpg` | base/data/skies/Sky_Spooky1/7.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `188fef027b709976068d98b37a6453d245e4581c4e7d20e2bce1392941f24101.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot27 (baked) | bri-generated | own-pack only |  |
| `18e09b899c74d38843e41dc9beb53317c8dda1bccd69484160f84d09f7b7f7fd.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot35 (baked) | bri-generated | own-pack only |  |
| `1905914a30f2d52bf1fb5da65b24e54c313a0db1fc614657d9817b543d023399.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot103 (baked) | bri-generated | own-pack only |  |
| `1913cd6ad765abbcc166a7e5d29205909e19b8cdef4674afa3b146006eb0c092.png` | base/data/shapes/Sharp_Trees/Trees/Oak_Main; base/data/shapes/Sharp_Trees/Trees/Oak_Main.png | v20-vanilla | own-pack only |  |
| `192808445f2aed43088b6fbc5dcba01fcc674cfbbd4fc4a0f129f913332a8623.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot92 (baked) | bri-generated | own-pack only |  |
| `1952faf10aa67cbf46923a9fb293191b83e6bd61858b22b28a29ea29735c8907.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot31 (baked) | bri-generated | own-pack only |  |
| `19699bf0e8a02875e1f9867dbbf073e2d1c0d49aadc6f6a68f5ade70fbf66ba4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot73 (baked) | bri-generated | own-pack only |  |
| `19851193d7c11118cfb90a269f82f05e06a993af2fa1c18046c5fcdaf72ba17d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot91 (baked) | bri-generated | own-pack only |  |
| `19ec61a1c944251f0db72f16df07d178a6d253160d95f050c73d8325be32d072.jpg` | Add-Ons/Map_Slopes/TTgrass01snow; Add-Ons/Map_Slopes/TTgrass01snow.jpg | no folder: Map_Slopes | own-pack only |  |
| `1a014a635d2044028d782d46919c53d7d44d99d92b829105c7a3c1badd8eddfa.jpg` | Add-Ons/Map_Kitchen/PAPERTOWELEND; Add-Ons/Map_Kitchen/PAPERTOWELEND.jpg | no folder: Map_Kitchen | own-pack only |  |
| `1a87bb1027c1d8de590616201ebb08fb302db5602e7fd622a136645f557fb7ca.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot81 (baked) | bri-generated | own-pack only |  |
| `1aa54aff4c99aebe8ab45ae2fa2035a90329ca5ecb22a63eb656fdaeffa1c221.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot41 (baked) | bri-generated | own-pack only |  |
| `1b2603d770f9d4f8a8fef734cb2d53a5a2e638d483894b848435546725fd9d2f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot77 (baked) | bri-generated | own-pack only |  |
| `1b6b06388242e2fe22cf886e947c31810f13e1cd421dc0a88acd80b8191783a9.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot79 (baked) | bri-generated | own-pack only |  |
| `1bf44a8d0a567fc78c8795e00c8414c5ea0e679137a7396cdbd0358e3c67e859.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot33 (baked) | bri-generated | own-pack only |  |
| `1c0f3d219031d4bdac6815b3ef8b45c76c1bc1d74edc8866f349e03f582e556d.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot45 (baked) | bri-generated | own-pack only |  |
| `1c7eda65c42ccb8344b81ac6f36e1061a785a0ed346d0b9fb3572510706380c3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot39 (baked) | bri-generated | own-pack only |  |
| `1cc112ee45a2505bb8e7fe2129b384cb9cfc133a0f258b83bb9a0e0816f25f6c.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot44 (baked) | bri-generated | own-pack only |  |
| `1d1d50e9a747c9052b7487f9e149bb9c4fa7883e46af2d33218b255f41fa3a3a.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot7 (baked) | bri-generated | own-pack only |  |
| `1d89aba663eca95522d4cfc07ff61a5f618262a0754c83f865f6c2372f95362a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot23 (baked) | bri-generated | own-pack only |  |
| `1d90b43faa93b4a86aaf9dda88342fdf470a95c5e82560108b7c091f53507402.jpg` | base/data/skies/Sky_Spooky1/5.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `1e3271acff2de4f87b1e8c354ff13bddc0bf4416ab5edc34bafd294d3bec286e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot67 (baked) | bri-generated | own-pack only |  |
| `1e4b4e78f30353d524ee4c3026e7b7bee58037197f202b14f01f68322d12fba4.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot23 (baked) | bri-generated | own-pack only |  |
| `1f300afe4736fc8adc9f3611b4b327b32ab5587c79ee07c3f022adeee973cee1.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot61 (baked) | bri-generated | own-pack only |  |
| `1fb369a10feb04953b1793901e68a92e53df65146f3c3edcb3b59ade299920c0.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot180 (baked) | bri-generated | own-pack only |  |
| `1fb7f8737092164159531bb68f3da07e58a972fb98a8352ccfb443a38cdc4c8c.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot77 (baked) | bri-generated | own-pack only |  |
| `1fbbaee3664d1b3eacbc3913d996d699a42c7f4f5c9f633a7afe680c0911016e.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot27 (baked) | bri-generated | own-pack only |  |
| `206e4f1132ca44891cd4c53288156fc1df81e73f1a2cb910aa136970e010d8c5.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot51 (baked) | bri-generated | own-pack only |  |
| `2074d9bad2a0b5b57596de21bce69c3eca0329685a76234641211879dd51abdc.jpg` | Add-Ons/Map_Tutorial/SECRET2; Add-Ons/Map_Tutorial/SECRET2.jpg | no folder: Map_Tutorial | own-pack only |  |
| `20b6cf885522b479d12c7fa0be2b23fe427fcf89daae06293fa9dda7d0a2b3c3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot81 (baked) | bri-generated | own-pack only |  |
| `210dc61e80054c97e9c75fd6abb83d1a0e86cfc9b13df9400619c29156c89a14.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot55 (baked) | bri-generated | own-pack only |  |
| `214ac40519bfd413f3284bf8d3464aa59286755480104435abd514bcd9c32657.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot100 (baked) | bri-generated | own-pack only |  |
| `21b56e3e09f98949ea6df99a1f4725cfa5b9879f5acb6ce8e996d928d179fca3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot18 (baked) | bri-generated | own-pack only |  |
| `2221292295ee97ad840e476a4481a5c63861bafb2caee350eb26256df13b9260.glb` | v20/base/data/shapes/sharp_trees/trees/palm/sharp_palm04.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `239774c0b148d3401f391da7b1f21e04488928635b17466626714f30d8bee327.jpg` | Add-Ons/Map_Bedroom/PAPER05; Add-Ons/Map_Tutorial/PAPER05; add-ons/map_tutorial/paper05.jpg; Add-Ons/Map_Bedroom/PAPER05.jpg; Add-Ons/Map_Tutorial/PAPER05.jpg | no folder: Map_Bedroom | own-pack only |  |
| `241e4b94d4a7f844e394d240f10d1f64ddf925613450d25924186376c34108b4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot22 (baked) | bri-generated | own-pack only |  |
| `24463ea41c01b402c128b5eae1b369e7c628c5c0ec95d9365d73ee64a379ab41.jpg` | Add-Ons/Map_Bedroom/STOVETOP; Add-Ons/Map_Kitchen/STOVETOP; Add-Ons/Map_Tutorial/STOVETOP; Add-Ons/Map_Bedroom/STOVETOP.jpg; Add-Ons/Map_Kitchen/STOVETOP.jpg; Add-Ons/Map_Tutorial/STOVETOP.jpg | no folder: Map_Bedroom | own-pack only |  |
| `249c1c43c9f46d30a2ba4dc5f139df144d0ea412a1ab0a40b081f1e3e5233065.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot45 (baked) | bri-generated | own-pack only |  |
| `2506f33330d89bbfc3f34dc5fcf0a476c763821adff03ca1681cc1c2a7ed80ba.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot45 (baked) | bri-generated | own-pack only |  |
| `2532248206c5abbba16d9a6be77558184df37c16d57ae32a353835c5040bf305.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot60 (baked) | bri-generated | own-pack only |  |
| `272813bfabfe789a0126ec1fcd47dc08c0623457ad1e07fa4a1b54a7f7c03cee.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot37 (baked) | bri-generated | own-pack only |  |
| `2775e38476c7ca5cd2f4dab1888d5cb50210e59f208a35077bca6db0c21b3253.jpg` | Add-Ons/Map_Skylands/4_5.jpg | no folder: Map_Skylands | base/environments-001/environments.json×1 |  |
| `27c2b88886624e3df6aa077f04fa319bbd62009b1edc7b842ea5aea1ef150b97.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot80 (baked) | bri-generated | own-pack only |  |
| `281bba0b4c50939b1db9f446074a6276c2cbb76ae66fc338682abdca519d210d.jpg` | base/data/skies/sunset/sunset5.jpg; Base/data/skies/sunset/sunset5.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `28f9213b8fb80a0e702e5e768a42126604d6d52cdb5c988b7c31fa3edd8c72fd.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot191 (baked) | bri-generated | own-pack only |  |
| `2951acc192fd13a9dacb53897cf673856f71e79fb074c6fe40f72840832d0293.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot56 (baked) | bri-generated | own-pack only |  |
| `2990369124071e617bd7132b8c1d4f1b78c5ee3f29955c11fd182c3fa8f7b3b8.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot120 (baked) | bri-generated | own-pack only |  |
| `29a15abfcede53a1eb86168002001e39bf21de08d0fe9434a7adbd3ea610c419.png` | Add-Ons/Map_Slopes/detail1; Add-Ons/Map_Slopes/detail1.png | no folder: Map_Slopes | own-pack only |  |
| `29b970f3e86762cfcaacaac7932798753c1b0b5a0ace6b5c48b8c9cbea36e019.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot161 (baked) | bri-generated | own-pack only |  |
| `29e4d01e9122967e364405bc16eda93cc0b54b78d54095fbbf2b46a08c68be9f.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot96 (baked) | bri-generated | own-pack only |  |
| `2a7144b1857261de7556fa263c095159a76797305c8f56a5fd2124a6c35e6483.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot36 (baked) | bri-generated | own-pack only |  |
| `2ae682701af76a4ab7f0f990a64109a15aa7337691819d9b1ade7e5c24200e82.scene.json` | v20/add-ons/map_destruct/destruct.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `2b112ea8f0711e3e7a1568bf214a12f84351fde0aadbd822277783c53d3568e2.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot182 (baked) | bri-generated | own-pack only |  |
| `2b1af778b16c373bdf6eb705c0630a7d0ae6c629fcf17687770806382b822470.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot182 (baked) | bri-generated | own-pack only |  |
| `2cb9bd5631fc6fc39cba25d1b922aa334f6cb80a9e3b62e399f57cc227dfbbd8.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot107 (baked) | bri-generated | own-pack only |  |
| `2cdda1453f4b82b930d3714d6d7c1712e85c54429140d675279eec7d67d4b0f3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot150 (baked) | bri-generated | own-pack only |  |
| `2ce9a92ea3b47afaff095cdc79d2d12c185d3634aab9d8e993e266983b732b85.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot153 (baked) | bri-generated | own-pack only |  |
| `2d00a4028f63521f6f3b77ea71faa274650448985117d276f58318e1e7604288.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot19 (baked) | bri-generated | own-pack only |  |
| `2d8bfa8f2a27c7a47124c002ea3afd050c4544f0ffe034f3a07fc49554d7aa3f.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot89 (baked) | bri-generated | own-pack only |  |
| `2d9705b639a6c91c168300e18f8fde64f709667ff94ce96d644dc667dd07cd20.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot192 (baked) | bri-generated | own-pack only |  |
| `2d9e4449b663a27e8e4f516f1323d2cb3f4c2f990c610f3df65b0e52710ae1a5.jpg` | base/data/skies/sky_spooky3/2.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `2e10c022ca97d03e31b9efa4e9b70f2c02f340dd7f8963577a0e048d39939471.jpg` | base/data/skies/sunset/sunset1.jpg; Base/data/skies/sunset/sunset1.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `2e3bce9c304707533a8df718c687ea4ac7567e859c1e81e50a0b4f2281d107ae.png` | base/data/shapes/environment/stoveBurner; base/data/shapes/environment/stoveBurner.png | v20-vanilla | own-pack only |  |
| `2e3e2d8edcc9a90141752fc504397b6c2fe8b5453faa579635f82fb3f0fb5ec9.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot76 (baked) | bri-generated | own-pack only |  |
| `2e4594df6ef7d6c96b4e106a71ad1dffbcc7b4ae8e03987fbb73b66e1be6b3cb.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot11 (baked) | bri-generated | own-pack only |  |
| `2e90a4783cab856d0089989f00042b1ead96430713100c6613a270c3e42e27bb.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot93 (baked) | bri-generated | own-pack only |  |
| `2e91048418255e9f0c21911fe540c515e7f9624a3efc28a7e228cfa21599f1ea.jpg` | Add-Ons/Map_Bedroom/SHIRT1; Add-Ons/Map_Bedroom/SHIRT1.jpg | no folder: Map_Bedroom | own-pack only |  |
| `2e9e1d896e3c8d4f54d93f98341b7e0194305146fbb5a7a3a6a5d1a5ae80f4b5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot123 (baked) | bri-generated | own-pack only |  |
| `2ec0221b1838f65c8098bca0fe6e3cbba67e680fce7589e7f71c10a3a432ba9e.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot38 (baked) | bri-generated | own-pack only |  |
| `2ede1aa62454410102cf1d5bf98159e92291a435d5ad7358a2e7279de9f9904e.jpg` | Add-Ons/Map_Tutorial/SECRET1; Add-Ons/Map_Tutorial/SECRET1.jpg | no folder: Map_Tutorial | own-pack only |  |
| `2feb784bf0284689c6a13257869af78863f01497c22f288f3f408c9ff84ed792.png` | Add-Ons/Map_Slate_Storm_Revised/clouds1.png | no folder: Map_Slate_Storm_Revised | base/environments-001/environments.json×1 |  |
| `3028a77da54a9fc3221901a9b0dac60c46710355189f021c316e918628238503.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot53 (baked) | bri-generated | own-pack only |  |
| `304218ad938d6940df1be4c1d2ee28d2f8cbdb8713e6d3072625ca066c438d18.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot10 (baked) | bri-generated | own-pack only |  |
| `30dc08ea1246573f78dfc5be6bffc5ad8537313ad6f5c9485e8621146056d2d3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot124 (baked) | bri-generated | own-pack only |  |
| `3104a0dc1c40e2ade579360e865250844be3963482bd827bc12ba30f400b7b76.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot65 (baked) | bri-generated | own-pack only |  |
| `3106139e19553fb91432dbd6c179ae13295aff8d9312b816352c2aad7d039642.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot64 (baked) | bri-generated | own-pack only |  |
| `3166bd0920cf9c419328705bcb85cec9f886353c390358b6a2a162b37a4b2d55.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot71 (baked) | bri-generated | own-pack only |  |
| `3173d3f1851d3e5e689797935f2ba676b4eaf0653aa16ff8c1c8b431ed76d7e5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot165 (baked) | bri-generated | own-pack only |  |
| `31a2571ec697f344976754e71bba27c9a1f72b66248bb4ac7261b6905b787427.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot56 (baked) | bri-generated | own-pack only |  |
| `31f190c09dbd1347cd02696ad9df6b11798ba5cb5ea8a6d3c00f7c4652889c33.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot165 (baked) | bri-generated | own-pack only |  |
| `321038ba37dea661f13655a148ca0884dff75c970bc12b0b55eef7a896999229.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot117 (baked) | bri-generated | own-pack only |  |
| `3210a6c6cc38f2095b46ff107a4d6f7984a106833e94c52dda529139931a53e3.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot88 (baked) | bri-generated | own-pack only |  |
| `326c0b4a4146c1a002d15f51b0645c68137b43e902f1abbbb88953b276de278c.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot195 (baked) | bri-generated | own-pack only |  |
| `32ec51ef06f60fc6b829669ae54b0d04c12c3b5678aa9b2ec9241c1d5ffa940c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot20 (baked) | bri-generated | own-pack only |  |
| `33162e48735628e81cd6414f4ad3450184aac3dbdcad7265b363ef57377088b9.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot1 (baked) | bri-generated | own-pack only |  |
| `331a60b4cab9cc7a3584b3e5e3dadf4eb879336db64b64ed8863ede6b39e6d6f.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot154 (baked) | bri-generated | own-pack only |  |
| `331d719e848b05d794ab510d6e03f2c38926cc98e4abc3cfd0d3583be2bf2d2d.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot120 (baked) | bri-generated | own-pack only |  |
| `33e62e4939cf12379d22a90cbe1872a659802e7c59b087ff7ff6db32764c8a62.jpg` | Add-Ons/Map_Kitchen/ART2; Add-Ons/Map_Kitchen/ART2.jpg | no folder: Map_Kitchen | own-pack only |  |
| `3421af4641475c826cc422e706df1b829d9782eb61691d84d2a066a4ccef56bd.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot101 (baked) | bri-generated | own-pack only |  |
| `3465c1cc6f85fa2ae29d6cc4575abd38057cce5a1f809b4756672f10d484e5ed.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot118 (baked) | bri-generated | own-pack only |  |
| `34989e541e30048d7651453e760ba1f4877e8e70d68e500f33d83c0bd5487150.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot72 (baked) | bri-generated | own-pack only |  |
| `354b12f5ad432d222c22ebb04765bec602ae74c9ce43cd15ae17661cc29796bf.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot152 (baked) | bri-generated | own-pack only |  |
| `356064c6a5ed5ddf0866cfcf4a84a310e672f6fd5ec8472247852b9b6d85f4bb.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot111 (baked) | bri-generated | own-pack only |  |
| `3561ebd5ec0fb1295ed24688b8aabda6799a9faf8e9664296e957624834a9c84.jpg` | base/data/water/TSwater1.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `35d71857a49c072e365652c63a905669b9c7df6fb64815b94d4649a7b4b1f0bd.scene.json` | v20/add-ons/map_bedroomdark/bedroomdark.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `35fb12b6e8fb33dff2d477a061f540216ee794adc5fc042be984b92f43fa07ef.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot70 (baked) | bri-generated | own-pack only |  |
| `36996d14ec088e195ee10019a7d4de1dfe13b1e22ce0352bdb7afbccc63c31ea.jpg` | Add-Ons/Map_Kitchen/GXWOOD02; Add-Ons/Map_Tutorial/GXWOOD02; Add-Ons/Map_Kitchen/GXWOOD02.jpg; Add-Ons/Map_Tutorial/GXWOOD02.jpg | no folder: Map_Kitchen | own-pack only |  |
| `36a4d6238f29f52ecac55ec5dddc594dc0cb4620f996ff16a4d68415cdd373c5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot49 (baked) | bri-generated | own-pack only |  |
| `36b6cac8be5f6f01d9f7065e8395b5ddcc993e83c73d7e5a05d6dca7cac0e0bc.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot80 (baked) | bri-generated | own-pack only |  |
| `37001240289dfbdfc64e882e7db871584256617a80e09331ea5fabbe29074374.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot90 (baked) | bri-generated | own-pack only |  |
| `38139792976e9f9097d5a578d97c98ed97ce51754767158aaafe5145f73de9fe.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot196 (baked) | bri-generated | own-pack only |  |
| `387f6af1ab4c6abcad1dd3b4cfa631d43d0fa079911e9303007646dd3a707ae9.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot40 (baked) | bri-generated | own-pack only |  |
| `38bf2680ef884d14b4de705a544868ac9c2f5d038fc915e065f04aa3326a731c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot102 (baked) | bri-generated | own-pack only |  |
| `392b877c453b6a21177623043f48be9c6a94a129e76ed78415ed127be2ae7920.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot144 (baked) | bri-generated | own-pack only |  |
| `3950325edda70a72a202b0e0e6f5c3e8684cc915858db1d8242e2cf7481a36ca.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot72 (baked) | bri-generated | own-pack only |  |
| `3955d535cb17de396a3db7a18cd1e99ae6202fbd4a536647cd0d5773523bc3fe.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot149 (baked) | bri-generated | own-pack only |  |
| `395cfb64a01463c776c54a90cfbdecafa38d546592e389397b7e2f8c4b15462c.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot6 (baked) | bri-generated | own-pack only |  |
| `3977bc9bc1c4cdf93edb79c45e158540fcd5f123f337a3a2ce806b4855ff936f.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot97 (baked) | bri-generated | own-pack only |  |
| `39a9eb27ce005f8182da337cec8a09917c84954d83ce00eb0962bf5ef3777e0f.terrain.json` | v20/add-ons/map_slopes/slopes.ter | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `3a2a330a0262ff673872bed96b527ae09b09258b0162eb2081f83f9d4c313f76.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot34 (baked) | bri-generated | own-pack only |  |
| `3a3341af1d0469157aedf14dc4126fb1f264c5dd0aa70d22607e50f8064bc465.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot81 (baked) | bri-generated | own-pack only |  |
| `3a3a95920f9f78b44e6de338f387609bea8442f789dc9bb683ad94301d83155a.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot73 (baked) | bri-generated | own-pack only |  |
| `3a46e9f3e5b2bd6a65e7ab23f198b24241a74519deb25a44d260847e7bd23427.terrain.json` | v20/add-ons/map_kitchen/kitchen.ter | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `3a57ea396827c3f475b512f4a53a473c2d02d3a7a684cb00e07e7d7f503dcf1e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot49 (baked) | bri-generated | own-pack only |  |
| `3add0eb56fa81fa702d145294936b4be498287fafa85253a34a09edbecbd5322.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot135 (baked) | bri-generated | own-pack only |  |
| `3b350d3e895e79709293608bf5b09bf6d7e095b01ad114676aebb1b53d316c8f.scene.json` | v20/add-ons/map_tutorial/tutorial.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `3bb0935b907deca5f64d9d07a5d6e1c69a893e5e1c4db41b893c69f0235f6c0e.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot20 (baked) | bri-generated | own-pack only |  |
| `3c50fe26e368c416ee4b0b7ee600fc236a1bf38d2ec7b9e3a610eca0a0bf5a3d.jpg` | base/data/skies/sky_spooky3/4.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `3c5851cb66744083349c069dc5da8454d33afc8bdba38871399255b191a7ad65.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot63 (baked) | bri-generated | own-pack only |  |
| `3c677ebbfbe37b97047784fb179a3a6b1905cbf0f9d167efc3bf6df593e23ddc.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot104 (baked) | bri-generated | own-pack only |  |
| `3caf4e991cbc13c6d627b7ea865ac468faa2004df62013756fc033c6ce3779f0.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot106 (baked) | bri-generated | own-pack only |  |
| `3ce0bda011dd6922082f1acfb32beea27483d4297ef0fcbffc34d41c73678ff1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot101 (baked) | bri-generated | own-pack only |  |
| `3d1510b9e94c8dcbfac48c58ea4ce2c70e7b42d904bb1fd61ceada57a0b20e54.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot59 (baked) | bri-generated | own-pack only |  |
| `3df91cea0739eb6f03a1b27f6cab101f4caea16ede22358675c1ba2cac33cf3a.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot181 (baked) | bri-generated | own-pack only |  |
| `3e2079b88d29ba26012e9e639f28be782599e6b63aeb2c99d0e995eb2dfcb863.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot188 (baked) | bri-generated | own-pack only |  |
| `3e3ad846998e651189e6a56e4d42c876a9093e8cb3d1e9380d5746e5437d55ac.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot48 (baked) | bri-generated | own-pack only |  |
| `3e86591f1e947461aa90eec704599547a2c11eafa4f9f671097e2fb196ef2d57.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot194 (baked) | bri-generated | own-pack only |  |
| `3ee8820a9a50deb6f5250066fa4502661a486a29222e53121fb364a24ef967fc.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot90 (baked) | bri-generated | own-pack only |  |
| `3f3562229acfbb50af3ea60286e862ec6bd8be8f7ee2c3e31066403e00223976.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot15 (baked) | bri-generated | own-pack only |  |
| `3f4d78ab30457b6839895483564d188cbb24906e30f7bf1cfce20e59c1532699.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot137 (baked) | bri-generated | own-pack only |  |
| `3fa9595edc04baa0cf6cd5b2e84f2bcc72ae396634bef222a8080d3a551c7824.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot42 (baked) | bri-generated | own-pack only |  |
| `3fc2201b4ff343404b70e81588472e0c6642113fa2bbc475bcf5cb9e50d3b29a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot64 (baked) | bri-generated | own-pack only |  |
| `3fd1a2a94dbe3d3873ab2d39938cf9066c806515d4439c07507c8d9caedec15f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot31 (baked) | bri-generated | own-pack only |  |
| `4017d20b6fffef7f69b5af65f0f4a5dd35bb550421c35434a2015d0d957f3c7e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot92 (baked) | bri-generated | own-pack only |  |
| `406b0210547bbbf0528587cacf834712236528d1b52eee708d2cfac1072faf81.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot63 (baked) | bri-generated | own-pack only |  |
| `41394bfe397d8acf65c2a2dba4ef0ab3b14a022319b4ed0bb4050246a0e88f51.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot65 (baked) | bri-generated | own-pack only |  |
| `41556484cc9cd75c9944a17ca951006b41c0e621ae8f1e708731606ca33955b4.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot67 (baked) | bri-generated | own-pack only |  |
| `41622b6eea27c3c16f7e3968fe0ae68583929c4a3681d606fbeedb899041849d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot67 (baked); v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot68 (baked) | bri-generated | own-pack only |  |
| `4189e61e4adf38c5b54b1eb6291020e683e02886c495a4ae1009028b4deddc60.png` | v20/add-ons/map_slopes/slopes.mis/terrain node5 (baked) | bri-generated | own-pack only |  |
| `4277a766f566295dc78717a26f0be7099b335355e4357ffac29817f31569ba3a.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_1.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×1 |  |
| `42ab02df36edca79ced7b9a846aca6d85377daacf02fc8959c50568c8c8e38cf.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot11 (baked) | bri-generated | own-pack only |  |
| `42bba9931cb75613a9dde526d984e65cd8f6f63bc6b7c24df143b241fc1cb0db.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot98 (baked) | bri-generated | own-pack only |  |
| `42d383596ca016e96f651693c3a150002492fdf780734e2313bedbdbb567be7d.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot159 (baked) | bri-generated | own-pack only |  |
| `434d800aaa1dba5a55f1a9b93999d094e1ba22f0d0645ea2b57f6d1270a21ea4.jpg` | Add-Ons/Map_Bedroom/BLPOSTER1; Add-Ons/Map_Bedroom/BLPOSTER1.jpg | no folder: Map_Bedroom | own-pack only |  |
| `435dce7b1b8be2ccd04a6b768c40475ce4af8177773dff5f6a130553c8d08730.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot74 (baked) | bri-generated | own-pack only |  |
| `43829b745e7d4f0ad0cb3254c2f72a35d63f0284ba45b803c33c1a8ae4552dcb.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot35 (baked) | bri-generated | own-pack only |  |
| `442cdb39027da7d718af9e40af10363a2e07e54833446ba147e58e95389a223d.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot46 (baked) | bri-generated | own-pack only |  |
| `445db47a780ff570ff2af41e9214e07e94e72ca1ded6deb1797f206af9a82a34.jpg` | Add-Ons/Map_Kitchen/FRIDGE1; Add-Ons/Map_Kitchen/FRIDGE1.jpg | no folder: Map_Kitchen | own-pack only |  |
| `447c71a0926157f75f76c37030cda13580b0a9c48631dd7175fb46bfdd19d350.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot185 (baked) | bri-generated | own-pack only |  |
| `4685234288b6951433810bda2d04d6d2002a31176ea3759d915919bbfcc598d6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot17 (baked) | bri-generated | own-pack only |  |
| `470fdbe6ee3be8f0886abab7c6a08462f32bc3839d44a294e86692c92203cf35.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot39 (baked) | bri-generated | own-pack only |  |
| `471ed93bc3970edc28fc2c52c592f78cfcfbbbd2b621d77b162d610109490d26.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot126 (baked) | bri-generated | own-pack only |  |
| `478c792c4d890f98cc247e6ba132401a03f879990f9fb0b75295b46d7b0033d4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot158 (baked) | bri-generated | own-pack only |  |
| `4799b6f1bca1d3c3f6f852c47a57bcdb56bb8a3dabf28547d98be925e97421f7.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot33 (baked) | bri-generated | own-pack only |  |
| `47c453c7a30e3b5372d8faf253cc74edb87eccdcd161479c2a4da3ee70d20868.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot82 (baked) | bri-generated | own-pack only |  |
| `47e41c753eab6f200cafd96646ca5f218b32ccfe3ba765cb48cb98ed83192ee1.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot183 (baked) | bri-generated | own-pack only |  |
| `47f4845a0a28c56bac64010fbd047ae4cf9d73734fa0387d43e1a102e9f086d5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot52 (baked) | bri-generated | own-pack only |  |
| `47f841564de4f503fad7be8b06985d9e3a4e204aff101c8e7df84f95299091a8.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot181 (baked) | bri-generated | own-pack only |  |
| `4812ae7986ea86a4b5240accded9ff1a5264b16c76b7cb97c033b9060fa4a6da.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot54 (baked) | bri-generated | own-pack only |  |
| `4854303ac93d2ec1e9668371abb685627df0f19fa233d2003e7e0387b2511270.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot173 (baked) | bri-generated | own-pack only |  |
| `489633b056474a388375da9ac586a389d2e12ea49ea5b4bb7f18adaabb370985.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot14 (baked) | bri-generated | own-pack only |  |
| `489b157ed8eee5841c12b4ef64a873c26054d28047e9853098553f6223f75ede.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot12 (baked) | bri-generated | own-pack only |  |
| `48a251470bb09000e5e6cd445c0dafeb9fac034af9bc4825feb4efe936bc7074.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot112 (baked) | bri-generated | own-pack only |  |
| `48b32a1c2a221e73655160852f34a54858457367070a0bc5cd28a46a560d21c4.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot102 (baked) | bri-generated | own-pack only |  |
| `48c790738ab81a3f4e52268ed73827659194ca27f33c8eb865b2a1ee69eed124.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot89 (baked) | bri-generated | own-pack only |  |
| `48c921efd29209a6d91f7e497c2475e1acbc688cb70e2443645d63cf73e95864.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot91 (baked) | bri-generated | own-pack only |  |
| `48c9d0aaeadba20015c6d3bfdda63ef7fa33af53a37e7c9014a535d400c5920a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot133 (baked) | bri-generated | own-pack only |  |
| `49151ae193879bfc1ff69c3d8867adb71a24674990728769e74e026d7d84d0d5.jpg` | Add-Ons/Map_Bedroom/TTASPHALT01; Add-Ons/Map_Kitchen/TTASPHALT01; Add-Ons/Map_Bedroom/TTASPHALT01.jpg; Add-Ons/Map_Kitchen/TTASPHALT01.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `4978a721946cc505682b0faff9a113bfc6ba67ace7e85b3c9d9a892c03bc2634.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot58 (baked) | bri-generated | own-pack only |  |
| `49840a99c9e68a3d2b71e8b276699def8ac44942a872246a2a15469ccb9ffd17.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot37 (baked) | bri-generated | own-pack only |  |
| `49e1332cbd7f3ddf1c51639929afaae0c868e5282758479885ee6f6bbeade7f0.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot44 (baked) | bri-generated | own-pack only |  |
| `4a4ff538932f71bccd1147bc243e059d224bed6576d3a53b15cf28cfde60cc8e.png` | base/data/shapes/environment/white; base/data/shapes/environment/white.png | v20-vanilla | own-pack only |  |
| `4a930bf0a3caff048875bc36b786b0ca205a7dde2ba1de2103ce825cc3b81284.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot17 (baked) | bri-generated | own-pack only |  |
| `4b5f66274c298f86e4ca49ae2081bb748ed16450abe8c8a90ad3a6c272672134.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot99 (baked) | bri-generated | own-pack only |  |
| `4b97fd531b3d5cb884b2aa62be494974b00f9501953af397a2614f730d43d849.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot168 (baked) | bri-generated | own-pack only |  |
| `4bc22c58e65d2fec662e2be9a53996500ac1574db57639267463dbae77da7e9b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot193 (baked) | bri-generated | own-pack only |  |
| `4bdb849caaec236d74d8b779ade5701b98d7e8ee799fab7fbb3e8dee3e284a37.jpg` | base/data/skies/Sky_Blue2/7.jpg; Add-Ons/Map_Skylands/7.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `4c0f66d91b91a185941bf1de578963c7717e7ab066b47c042eb7d6cc6596d3df.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot101 (baked) | bri-generated | own-pack only |  |
| `4c250d92477509b48ecc99f48c291aa4ebee1afcc9a7420571f613fe4c2f6774.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot57 (baked) | bri-generated | own-pack only |  |
| `4cb9aaf2d5333adb0730146e25b0c68659d080cd5785162d29e3d1c8bc77030f.jpg` | Add-Ons/Map_Bedroom/ZINC03; Add-Ons/Map_Kitchen/ZINC03; Add-Ons/Map_Tutorial/ZINC03; Add-Ons/Map_Bedroom/ZINC03.jpg; Add-Ons/Map_Kitchen/ZINC03.jpg; Add-Ons/Map_Tutorial/ZINC03.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `4ccd90c03fa215d2b56a5f53100b3a8d97f0b41d9f0f8e39e9dec59c6d3dabf4.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot61 (baked) | bri-generated | own-pack only |  |
| `4ce1e72d968fd7d53a7f532351bacacfaa6a8a258d4467d335b1bce6d6168692.jpg` | base/data/skies/sunset/sunset6.jpg; Base/data/skies/sunset/sunset6.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.interior.json` | v20/add-ons/map_tutorial/tutorial.dif | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `4d8ce5c39c892bf1a79054bc410659c4a13c9f9423737bcad64aa719be7ddeb6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot122 (baked) | bri-generated | own-pack only |  |
| `4dd3717b74150f928dd756193b8cfc4133e71ac7d83a6ca58d43d8792a4434ea.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot30 (baked) | bri-generated | own-pack only |  |
| `4e4f99883d319fbea0371b7135cef89f6dbb29ef310748e63399006875ac3989.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot26 (baked) | bri-generated | own-pack only |  |
| `4e7812bb84b61c5fe51052b92050590e077ed98604125b00cba33be5f63a3012.scene.json` | v20/add-ons/map_slate_desert/slatedesert.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `4eb484e639afac647aefa6a9543748faa5eb28200758c3cbfccd43c958e5d5e6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot168 (baked) | bri-generated | own-pack only |  |
| `4ec73b90967b75de2ba150cb6a049acacdfde010fbcdb4701949ed70d60e61b2.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot40 (baked) | bri-generated | own-pack only |  |
| `4f0db471f27556695e29f3165904cbff4e6f3977b52e0eb1477fc9c58902c259.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot63 (baked) | bri-generated | own-pack only |  |
| `4f16389e59799349a83b1a302017528600f9576aeeaffc9f04077b44d3a9661d.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot112 (baked) | bri-generated | own-pack only |  |
| `4f44b198f96752dbc09485588b5911e9edfe71d12c4b61ba0ea50ba400b65a69.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot19 (baked) | bri-generated | own-pack only |  |
| `4f744ef421cdfc72752d6faa7bb81744c206bf290bd7f044afbf404528230892.jpg` | Add-Ons/Map_Kitchen/COUNTERBLACK1; Add-Ons/Map_Kitchen/COUNTERBLACK1.jpg | no folder: Map_Kitchen | own-pack only |  |
| `4f9c32ada226e85568e27f117be26705976d233e2519b7725637130486705858.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot95 (baked) | bri-generated | own-pack only |  |
| `4fdbad828083f4bfb400e7d05f25ad3a186e3b8a52d9e5e0e45f3461def8746b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot166 (baked) | bri-generated | own-pack only |  |
| `4ffd24f917cab65e91b5ed980d717ed6ff626f4aecb7fceaaa3998e377c4b7fa.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot172 (baked) | bri-generated | own-pack only |  |
| `501e89da1634101dfcf4f3097f88a678e8c8de62c7360da7f8cc9f407c471196.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot46 (baked) | bri-generated | own-pack only |  |
| `502f02795f387fb7e255d583008fc0235b93fb9327592118b1555024d639c63f.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot113 (baked) | bri-generated | own-pack only |  |
| `504791c64d57e517a63cb67fc634c7b6f4fb1a892aff5d0804834a568630a7d4.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot198 (baked) | bri-generated | own-pack only |  |
| `504c0e10d520a31b17cf31f994f1011be0e485ee81aa0b33a807df842c74a836.jpg` | base/data/skies/sunset/sunset3.jpg; Base/data/skies/sunset/sunset3.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `506dfdcdf5ec0e70efd99ad8ade853bc8b8ae63e6544c6045224f02c36cbf40b.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot80 (baked) | bri-generated | own-pack only |  |
| `50b4e3beb3df07393d015ebd688ece0621841660711eb3e94fcbc43735fe7ca7.scene.json` | v20/add-ons/map_halloween_slate/halloweenslate.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `510e7555499063449cbf8f63e8fbbe53c5b5f7e34ab9a08cabc833fbb623a3fd.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot48 (baked) | bri-generated | own-pack only |  |
| `511b2091d547c76ea1a7bd02f1ffd76015d3c61cfbf0a011b66619f599b0965d.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot69 (baked); v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot71 (baked) | bri-generated | own-pack only |  |
| `5179b770b06c7a7f2a85417146cac2066e6619f389bbab64ea3a63f193bb642f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot92 (baked) | bri-generated | own-pack only |  |
| `520ffa9130740163a339dfd43ab21968f2266fc37eac462c8ee339327b670e1c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot102 (baked) | bri-generated | own-pack only |  |
| `5218d2ec3fc5e0e09957ee309578ac4a5fed0caf4c557ea0214c92c7712a5a88.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot15 (baked) | bri-generated | own-pack only |  |
| `521a687a3935c4a7259434c2dc9402bdb3773e996a0ec01083be134e76ece23d.scene.json` | v20/add-ons/map_kitchendark/kitchendark.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `52e0b38f5533b6a579e704a9ae70c43e9da579b77e5e788094608eb2d4fce7e1.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot130 (baked) | bri-generated | own-pack only |  |
| `53380cfc8e7dcded966ecd394843af4a3dcacdeaf7a07d448455d0fbde407734.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot95 (baked) | bri-generated | own-pack only |  |
| `53ea67f740e849ef6a76f56b952383863a64838358c132e20bbc38f215b4c973.jpg` | base/data/skies/Sky_Blue2/2.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `55b1e7708cffeda61f10c1eb7dac147b810e158bc864bf0c82d3293292546eb5.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot54 (baked) | bri-generated | own-pack only |  |
| `55e06255c4131ee60d798cd73018df95f359e830c3d772536d215f7daa2471c8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot39 (baked) | bri-generated | own-pack only |  |
| `563b610a552ddf88fba86017ed3d59c9001408c6e290a8e604c0c9d66f27f6a6.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot90 (baked) | bri-generated | own-pack only |  |
| `5671fd7b7e1b4d3050184491e94571139ab7047d58233a450210b1af954bcc77.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot47 (baked) | bri-generated | own-pack only |  |
| `56e6205bc05d2689085ada80f041830433a54d6efed1c232e4793585be156634.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot129 (baked) | bri-generated | own-pack only |  |
| `56f5dc87cade7986838be6c9b463be4bea3ac0925ab8b917a8becc5897efebc6.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot4 (baked) | bri-generated | own-pack only |  |
| `571ab2fa75561e3c2956270dbaecc9f4d1522d67f8b24bc3b4881232fc922fb0.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot89 (baked) | bri-generated | own-pack only |  |
| `5721bc26ecc7780ca028963edb901f2d070c3eab58dc98c8f2a14a89c16365ec.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot146 (baked) | bri-generated | own-pack only |  |
| `572c0e0b5ae12589b9a1b488ff8a396b966b9ebf4fe2470847e8f1d71c481ddf.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot66 (baked) | bri-generated | own-pack only |  |
| `573a4c8a80c32b2c7156271252f0bd82643e1494d3fa5794a2e6c637f2a95d59.jpg` | Add-Ons/Map_Skylands/4_4.jpg | no folder: Map_Skylands | base/environments-001/environments.json×1 |  |
| `576ecb125598a0b752614d7c676d7b38d666ff386d3fe021889773d55752f962.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot49 (baked) | bri-generated | own-pack only |  |
| `5777b6b0f2ca97bdb32f75b83b562add83649d82fae5e8a29115bc248fa2772a.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot83 (baked) | bri-generated | own-pack only |  |
| `57f324bbab5118d2da50ed19604695b4774e4e18d38c520ea3c6df169c5d21c7.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot134 (baked) | bri-generated | own-pack only |  |
| `5830d6d16bfb8f074c9ebb2b68f3587bb89db1b3a05c7bf24bfcc4cd591d5717.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot148 (baked) | bri-generated | own-pack only |  |
| `584b5b1d6216b0f1963e9c783b5aec0d7fca12ded1e4827f7b86754a4b8822e6.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot61 (baked) | bri-generated | own-pack only |  |
| `595e8ce27d5773395e9276fd6f41c5c7b2eca226b1942030847992b3293568af.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot43 (baked) | bri-generated | own-pack only |  |
| `596dd08b7fedb064b24e27aa3218dbd6a3f98c1837ea744b0908ab35918fdccd.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot24 (baked) | bri-generated | own-pack only |  |
| `59b86582ba88c026f6764579a9b7c72ecbe3089f4b1b30d93b53ebb7e96f8204.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot26 (baked) | bri-generated | own-pack only |  |
| `5acf48a36371ba67d1c4d1d9ecefff2b871fdbb6b05b73d90ad332ecec700213.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot39 (baked) | bri-generated | own-pack only |  |
| `5af06f9d8e546b30550081519fbb4d0ef522cfdd1086b14edf324026f0436dc7.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot89 (baked) | bri-generated | own-pack only |  |
| `5b4a6b545e0f4bc0b554ce04957d8e5995f791564c092b982e0310e334baae17.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot80 (baked) | bri-generated | own-pack only |  |
| `5bb8611cc3f41a6f2e70f545247c7375334f4c37b2b72c00931130a628b69450.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot81 (baked) | bri-generated | own-pack only |  |
| `5bd1c5b93de53c019ff2a1a70c4ed3a36a70d641d3cb0105f75820e5a5dbf74f.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot41 (baked) | bri-generated | own-pack only |  |
| `5bfd1d976d1ba6321f873705bc5b766ef2d5693c7804085b6990824d9ba6fbe3.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot117 (baked) | bri-generated | own-pack only |  |
| `5c4f86301d6be16d65f631f04e7d39bb9891995e63ec6deb1ec49fc9529215ef.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot18 (baked) | bri-generated | own-pack only |  |
| `5c788f1f38ca6c2b22380c411624537f804f25d08c885087d3e88d40f378aeba.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot31 (baked) | bri-generated | own-pack only |  |
| `5cdd8c5c86a3da35aed4d40b8608ad676d4cdb90442018dbd229bb14b7db8ed3.jpg` | Add-Ons/Map_Slopes/TTicefrosty1; add-ons/map_slopes/tticefrosty1.jpg; Add-Ons/Map_Slopes/TTicefrosty1.jpg | no folder: Map_Slopes | own-pack only |  |
| `5e2a8347d1d886dbf01b9c61e72633bd4d84c7922d871ba73502da31c3fa840c.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot33 (baked) | bri-generated | own-pack only |  |
| `5e8b52a5dca2303ab94a22d23a07d467d9209cd173d773b449762ba9de1211af.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot49 (baked) | bri-generated | own-pack only |  |
| `5ed6b4247079fda79b2ef5212001ee072cdda56ace560f64d81e181108d2c5e8.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot49 (baked) | bri-generated | own-pack only |  |
| `5f24c296bcde1a8c5a31bbf9f3325a9ec0136cca18898bde263b9a978a5a1e9b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot62 (baked) | bri-generated | own-pack only |  |
| `5f717a61aee9a8aaf603957499c3c1a0d2892476416d03073bae4f696dc3675f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot32 (baked) | bri-generated | own-pack only |  |
| `5f79662866a2eaa9c29f165898b4f027dc8c5da4c10c8c0c506482933b870eff.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot5 (baked) | bri-generated | own-pack only |  |
| `60555d4d3b587916d5ccda1733b25503401530e167fa5aacadf6eb950b206980.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot179 (baked) | bri-generated | own-pack only |  |
| `60b011d369453e5ccd73afc8eff609ac2468e4fb8f6ed0fb817d318bb4a0213e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot125 (baked) | bri-generated | own-pack only |  |
| `61135ffd5f1ffdf2ec1f6a0066568a80b26f471a769f3660afb0205b3b3a853f.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot177 (baked) | bri-generated | own-pack only |  |
| `614d5719b3a117e665cbd53fed9ee639f3e7f43ed5e536bdd7445927ef9d874e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot161 (baked) | bri-generated | own-pack only |  |
| `615e9d0f580212355204b244de6a0aca9885c7caaa90f41afb0c7d53a9f8c359.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot16 (baked) | bri-generated | own-pack only |  |
| `61867edef9483bb04f353b82d4de1ac9e553845bb949751ffa94224c14f58f06.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot24 (baked) | bri-generated | own-pack only |  |
| `61ffa57994dbbeae35cb14d1c88255ac6b2d7d2756c8d1379077d1192a2375ae.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot190 (baked) | bri-generated | own-pack only |  |
| `6204c1182ec24cb6a3839a02e33d21c2be422e7fe7d69f04c51470f9afe74f7e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot96 (baked) | bri-generated | own-pack only |  |
| `62086cdfd84587e2f77eb993e1f776e86e9514adc92fc7609570d192029612eb.terrain.json` | v20/add-ons/map_bedroom/bedroom.ter | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `621142f7bf6e6918e97ab91bb8f22d8e8c30dabdff10d8ac2aa9535e3f1c6690.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot28 (baked) | bri-generated | own-pack only |  |
| `622ae0f3b803fa8806518ad4be2b9d1000104b4e8defcaaafc2fb7b54c1e7968.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot10 (baked) | bri-generated | own-pack only |  |
| `625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.interior.json` | v20/add-ons/map_kitchen/kitchen.dif | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `6282a9a5c2d4e3e2692664ece1c95add6a1abcb2df3b4c9726580ff766ce57e6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot16 (baked) | bri-generated | own-pack only |  |
| `6285393c73789d5985af1f15365af12260ed7a626104f81d78d522542f8e1481.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node9 slot0 (baked) | bri-generated | own-pack only |  |
| `62bca8d094e2e4f200ceb0b78fd38486d61c751e009b142fdb40d5b8c26c5145.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot67 (baked) | bri-generated | own-pack only |  |
| `6362472b8cc2f0e879bcca0e19c0a753b05ff3d9a20b440263e1e19fee0ade73.jpg` | Add-Ons/Map_Slopes/TTdirt01rock; Add-Ons/Map_Slopes/TTdirt01rock.jpg | no folder: Map_Slopes | own-pack only |  |
| `636aab1a6f9f9bbf9db7a39fa01986ca416cadd8e0963a53ddebbe7763436789.png` | Add-Ons/Map_Halloween_Slate/5.png | no folder: Map_Halloween_Slate | base/environments-001/environments.json×1 |  |
| `644933aaf85b86614455e77c7219072bd1f3ea638bc05861eba305919a3c33a0.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot109 (baked) | bri-generated | own-pack only |  |
| `64562170835c4064c1efd012a7bca94af00dc117fa4675078ad08ef80b643c40.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot42 (baked) | bri-generated | own-pack only |  |
| `64a6ab8c1c6b17c3cf783b818e30804e55086606ce7712eca9cc6fa67b1589bc.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot37 (baked) | bri-generated | own-pack only |  |
| `659054c66f5885a8062da2abc597652c38a9081eb8860f1a003174d21269265a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot32 (baked) | bri-generated | own-pack only |  |
| `6617fd57b56337a02e57f10b0f3aa5e664e41770cbf3388b741f6c530d5727f3.scene.json` | v20/add-ons/map_slopes/slopes.mis | v20-derived | base/maps-pass-008/manifest.json×1, base/weather-pack-002/weather.json×1 |  |
| `671b1f3752f1846165c2e0f89b711fb76b1c38bd8e83a55b027d55ff64d91fd4.jpg` | Add-Ons/Map_Bedroom/CARPET1; Add-Ons/Map_Bedroom/CARPET1.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `6779b740bfb59338e816a1cc5a83bdcc40cd1dc8fbae480fe5ee200d6d850592.scene.json` | v20/add-ons/map_slate_sea_revised/slatesearevised.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `67b69fb10f495d092167ddb462d40ec3de07f736e4c9b0097e96ab49b314ce4e.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot54 (baked) | bri-generated | own-pack only |  |
| `683cd759b9337434986125c2d989d8c14e9156f79117ce91575a3081b8f426ec.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot85 (baked) | bri-generated | own-pack only |  |
| `6880ffcc0540cf1bcc771fb4fb43614bb9e17e21c2384fc5337e49f1124e8b26.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot69 (baked) | bri-generated | own-pack only |  |
| `68a299344fd79294cfa01a0071db5e162a30bc4f4014ae086464f78f5f7f15d8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot156 (baked) | bri-generated | own-pack only |  |
| `6921c6a42a7507b0c0a42f0bce5d842b2b8fe3cafd03a0265c47a69b55e80e68.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot19 (baked) | bri-generated | own-pack only |  |
| `692edf1bbeb1898d52b3adf3c00ffb3f99dc90dd5a3e833b46f2e11913e12bf8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot100 (baked) | bri-generated | own-pack only |  |
| `694c6675113cdcef93de9d300d192308e93d84da78ea186fa8ceb8c71796fe2e.glb` | v20/base/data/shapes/environment/fluorescentlight.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `6951808caee88bc0d89b519dedebceb90232d74ad5bf677b26fbecb1d96718a2.jpg` | Add-Ons/Map_Bedroom/PLAST09; Add-Ons/Map_Kitchen/PLAST09; Add-Ons/Map_Bedroom/PLAST09.jpg; Add-Ons/Map_Kitchen/PLAST09.jpg | no folder: Map_Bedroom | own-pack only |  |
| `6975ef52e149d3ccc81c88b221af81e930f20094cf151ad8b534eb110539f57a.scene.json` | v20/add-ons/map_kitchen/kitchen.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `69ac0e55f4cde295aebe0aab3e8c70d51c2c51b588f329d9c1ad7ba99ee90bba.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot134 (baked) | bri-generated | own-pack only |  |
| `6a9b3b9f319dc5737203f5c154b44c26ddefb8a8c54716f91f15939ea7f7c6c7.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot84 (baked) | bri-generated | own-pack only |  |
| `6bcc105c3ccaf29d1fb15b5f7e23f960cc876a47021d9ab1a0228a4e0437bef0.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot58 (baked) | bri-generated | own-pack only |  |
| `6c01d02e655b7b23d03ed2e44c73f4a7b943ee653d56efa5e1cfe6053b63d7e6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot140 (baked) | bri-generated | own-pack only |  |
| `6c25878984a72955c60b8cdb4cf3a8c6b8caccb4073357e375c884276ab3c60f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot37 (baked) | bri-generated | own-pack only |  |
| `6c77e58350408f1b540706b4aec4ddffa41a2fa27d4cf010d9abcd2cd61ce2f4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot121 (baked) | bri-generated | own-pack only |  |
| `6cd4c2a133cb1d3aeb8f1e57c981cb4f377f91addb4d4857498c6813cb9e1c88.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot75 (baked) | bri-generated | own-pack only |  |
| `6d95d2c6e9f62e603a76d1a282569e2e6e46afc98192015f5cb4b46623669731.jpg` | Add-Ons/Map_Kitchen/sand1; Add-Ons/Map_Slopes/sand1; add-ons/map_kitchen/sand1.jpg; Add-Ons/Map_Kitchen/sand1.jpg; Add-Ons/Map_Slopes/sand1.jpg | no folder: Map_Kitchen | own-pack only |  |
| `6e166b5b2a5d9548123aae28cbb0a3606894b9a2278bf48fedeaded07dc08b57.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot36 (baked) | bri-generated | own-pack only |  |
| `6e1c025df649e139fd8ea6a4bbad71537956283210435eb18ab6895ce4c5bb66.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot113 (baked) | bri-generated | own-pack only |  |
| `6e1e99dcf415a9c1b273e0f1af0ee25467a4a0ad0a8b0b41717f0ec4e09a1caf.jpg` | Add-Ons/Map_Bedroom/TTgrass01; Add-Ons/Map_Kitchen/TTgrass01; add-ons/map_bedroom/ttgrass01.jpg; Add-Ons/Map_Bedroom/TTgrass01.jpg; Add-Ons/Map_Kitchen/TTgrass01.jpg | no folder: Map_Bedroom | own-pack only |  |
| `6e26ec157607e9caced0669ff0bd43b56399a3acc0ba70570269c966d898b87c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot57 (baked) | bri-generated | own-pack only |  |
| `6e2807359de8b644196373e43540472ed56bbfb70d908af81db8835ff9cacc67.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot136 (baked) | bri-generated | own-pack only |  |
| `6e32724112556acd0ad221cd63735e9ce52dde548e33b0730769296c05d943e1.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot155 (baked) | bri-generated | own-pack only |  |
| `6ecf5ada2aedc8e432b05907aa32ad3837d870fa7870c299bd552c11c5dcb7b8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot50 (baked) | bri-generated | own-pack only |  |
| `6ef16104723353e3837a052a785d61113bb1ec190965920a6512d403d4824155.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot43 (baked) | bri-generated | own-pack only |  |
| `6efe32d4ecef5b4bbb56dbd6c9f7e43fc778253a51c8842f0000cc9b450ec1d6.jpg` | Add-Ons/Map_Skylands/4_6.jpg | no folder: Map_Skylands | base/environments-001/environments.json×1 |  |
| `6f2f73b8cf5926c198db9efe4ea4e9a2fe47ff553eb9f82e8002656903b37d4c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot29 (baked) | bri-generated | own-pack only |  |
| `6f54a7397f877d65338ab7b040e7d7fbe023e248731658cb9974afeb146d7b6e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot157 (baked) | bri-generated | own-pack only |  |
| `6fa4d5b4d4d152bcf014ea89ff3e0e560ff80fd6e1d03bd4dd7b7a0c34709494.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot155 (baked) | bri-generated | own-pack only |  |
| `6fc4fc822705422941a30f180c16e63e9334c8b55ece08528650f892fe7d0e8f.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot138 (baked) | bri-generated | own-pack only |  |
| `70efd208cfef7def6be4cbd5a0007435eeaa85af3605d4eed8b90cb86778eeb0.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot85 (baked) | bri-generated | own-pack only |  |
| `7146bc896da781eeb1fd1d95777a926cba6ca5ce048e4e8c9ed9551e2930a375.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot88 (baked) | bri-generated | own-pack only |  |
| `715f5ec7efde5d4f24827bb9ca6092dda35ee33ba4b8a75302778c8a30f7986c.png` | Add-Ons/Map_Halloween_Slate/2.png | no folder: Map_Halloween_Slate | base/environments-001/environments.json×1 |  |
| `71a0651c407ab969763f34b7e5127c6366e6e8afd9af9fbfd32cab5d044bfa17.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot170 (baked) | bri-generated | own-pack only |  |
| `71a9c10440f7548e8ec75ab5514badb8fca391a44229934d68a5149bf5461764.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot112 (baked) | bri-generated | own-pack only |  |
| `7348d7e75c81344dcfa8a55a4a765138ad11b6b8f4d483e53c8a5f76f46a27f3.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot38 (baked) | bri-generated | own-pack only |  |
| `73e77dc448397385963be316cd6297c0c2b11c88714e183c1d17520ab37fb962.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot23 (baked) | bri-generated | own-pack only |  |
| `75c9b173b4d74329dfd8f70ea7bc0cebe721f0d501618449d5a0357e91400918.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot57 (baked) | bri-generated | own-pack only |  |
| `76292bc05f7cbab375b9058b9b50c4d11cb1f3ceb4219eb25b6492ad33fa51e3.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot162 (baked) | bri-generated | own-pack only |  |
| `77231cfd7968bac05723ff54b402bcc5253cc309e12d4a6f6d15d344d8811361.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot141 (baked) | bri-generated | own-pack only |  |
| `772b3457966b2c01a9fa1a9bd2c7671fffcb87cbccc23b19ad49ef065a1ee10f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot13 (baked) | bri-generated | own-pack only |  |
| `77c4ce2b6fac1851cff084007724cf013b17c2170e98981ab5711d0be177e853.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot89 (baked) | bri-generated | own-pack only |  |
| `77f0c116ced9ea78c383c5fc49320f5c39d3b58fa4296d589283ad838fc815bf.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot187 (baked) | bri-generated | own-pack only |  |
| `7896418f64b3365594636c8157a1c7dd5f10fba95897a5b430151457a4338810.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot99 (baked) | bri-generated | own-pack only |  |
| `78f00af88a8d3ba2894cfe10e39c59083ef6f7f51e634638cb7f45e2cf5b5bc0.jpg` | base/data/skies/Sky_Blue2/4.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `7966704539e52e5e50967131f17023eb045179a7b96f006bda5502584b81e62e.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_3.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×1 |  |
| `79a19d3b1c391c2e664a219b100138da2e459a6376c744630b21c10a9c907ba8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot55 (baked) | bri-generated | own-pack only |  |
| `79c28a87515c96734d261f0af5471d2f16f43d838357d4aa870107f6d317e8bd.jpg` | Add-Ons/Map_Tutorial/TUTORIALPOSTER2; Add-Ons/Map_Tutorial/TUTORIALPOSTER2.jpg | no folder: Map_Tutorial | own-pack only |  |
| `7b358cbcc67828ef2ace621037cdf4da8e68f95957c616e7bc7abdfe625750a1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot71 (baked) | bri-generated | own-pack only |  |
| `7c032a0ad1beea319a58d4d8c446b38a62e21128403cc1dd34077f52a0b0575c.png` | Add-Ons/Map_Halloween_Slate/3.png | no folder: Map_Halloween_Slate | base/environments-001/environments.json×1 |  |
| `7c5f194084c7fbb62bfd30c3b8fc2d6db22e57e500b48a34a6183a033b8df720.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot97 (baked) | bri-generated | own-pack only |  |
| `7d5b08ba784366e61d24cd06013f5328e60cdf66d304f86c82eb3fc728deccd4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot82 (baked) | bri-generated | own-pack only |  |
| `7d6585d715c47007f18f396442933320a45e0b2f73a017c8dd585e0c49718068.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot110 (baked) | bri-generated | own-pack only |  |
| `7d7445304d775dce149dc0825414d553e40523f683f056ecc176019533c688b9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot33 (baked) | bri-generated | own-pack only |  |
| `7ddc91d556f0a590a811c6cbc0615a261cb989503c39bd680b0b3509aeeceb50.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot38 (baked) | bri-generated | own-pack only |  |
| `7eaa5005c528b3eac5c63a35b3c861c73a8e0e544678392d43c1b5fcdf9c6726.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot102 (baked) | bri-generated | own-pack only |  |
| `7ecfa05b3a3ff71a492cf6d52fc28a3e64461f9baab8332d96d82ff2b2062e3a.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot4 (baked) | bri-generated | own-pack only |  |
| `7ed1b7812c15c7dadbf6c5d74d5e628fc889e5733e20c64541ec1cd820ad5ac4.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot3 (baked) | bri-generated | own-pack only |  |
| `7ef0fd7428ea59a36510f4d51bcb938befedccda5d642b5058bf35a957d284a3.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot8 (baked) | bri-generated | own-pack only |  |
| `7ef5edaf4c8941d0f9e8e970423987ed191c265c97de2e4cef1510b9d59b0611.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot15 (baked) | bri-generated | own-pack only |  |
| `7f2034422aaf8c40b499617b3b7a7acc7f37047f5bc2e5b626157bd451b57a33.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot15 (baked) | bri-generated | own-pack only |  |
| `7f50e295ba58d0a9a414397943d0747bb26091927a410800857040a3eb01b5b0.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot11 (baked) | bri-generated | own-pack only |  |
| `7f51215d85dd28463041261c810a2e4038450d5e78c7f2a66a5ab5072b01c071.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot137 (baked) | bri-generated | own-pack only |  |
| `7f581535246462875aa91c77ccb74686688c104b881ac2e4d13563fddd237c99.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot97 (baked) | bri-generated | own-pack only |  |
| `7fb51170edd7e0feb838526fb66a9a59dc17546c364f5a6f12a859f1c6dd252a.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot188 (baked) | bri-generated | own-pack only |  |
| `7fba86059238bb202e1064e82dfc86589a0c266a2f732f37ac8b0327ee6562ea.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot127 (baked) | bri-generated | own-pack only |  |
| `7febf448c6f92ce13e91d34d31e70ecb443598bfc0e98f6c02e230db4c45fe1c.scene.json` | v20/add-ons/map_construct/construct.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `80589c2a40f88a3118ffb97d407c42886673283f73f02abc8ec4b7f461e1f928.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot94 (baked) | bri-generated | own-pack only |  |
| `808ee46886d9cdc233291629fc943a8a5c01dfd49d15e6902105d28a596ecf64.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot52 (baked) | bri-generated | own-pack only |  |
| `80955936d8321adc3bdd10613eaa45acc5fd77af46c02d3fa3792b27c1187cf9.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot65 (baked) | bri-generated | own-pack only |  |
| `80fc94c2b7167f2c4b4378cfcbfdd0ba9328e6a955135bd69bffed61ae14d17a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot55 (baked) | bri-generated | own-pack only |  |
| `819c338c2830e7fe5a515032f077599b3ff4a24f3253c75f845db45dd51db193.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot44 (baked) | bri-generated | own-pack only |  |
| `81f46bab0ca49875966cb93daf49741773b1dc33022f06f18fb43e149914d16e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot32 (baked) | bri-generated | own-pack only |  |
| `823278604bdfc2d4f398186249f058d06e40d9cab0d0a34acb6e3afed5407117.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot21 (baked) | bri-generated | own-pack only |  |
| `823fa63a9b5461fc8090dd8e15f14f9f3a502a907cc773459e0c0c5ea82b9970.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot186 (baked) | bri-generated | own-pack only |  |
| `827b4c9fa382eac5564aea8b566bad5d2fd3d3881fd06921dc516c217d41f12d.glb` | v20/base/data/shapes/environment/stoveburner.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `830c390cefc3f6604d7ddb0ca29c2daef27cad941d08f98f6013978463499ff1.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot96 (baked) | bri-generated | own-pack only |  |
| `831395843cf65f6485c15367f57020ad7e694fa8cb6e1e860e2c93cae56a7ebd.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot113 (baked) | bri-generated | own-pack only |  |
| `83c7ddf3f97a4b6c014a8900ae0e92a6417b0081c4303d5075a9b16fd49c07e6.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot138 (baked) | bri-generated | own-pack only |  |
| `83f54abc35c402d63229ddf3b8d74763919835ec5a64dd2aa0c06100ef1d213a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot101 (baked) | bri-generated | own-pack only |  |
| `8444d0d7d740913f9f884f816d96c72203d84c2f8963c9293c2a5f3adcb8145e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot34 (baked) | bri-generated | own-pack only |  |
| `84943e62c6420fa24e1715ed9b70241aa9a7d1fd0a5bb30bebb5e4459d11c1c8.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot70 (baked) | bri-generated | own-pack only |  |
| `8565dacbf0b9792781f40a50563ef1a6351feff4027d784fd7c4a0c236335fc9.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot77 (baked) | bri-generated | own-pack only |  |
| `8593fa017bffb982dddd2d96866a455f71460f8c888f4d852f52e3b486344e38.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot3 (baked) | bri-generated | own-pack only |  |
| `85aa56a3cae424647a61565d76fa39edc9830c4a6f79f95df1c31e267b783d1a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot2 (baked) | bri-generated | own-pack only |  |
| `8606055e3c3319cd9c838aec96133df48ad77da9cb023f6e4e408d22dedc1d0c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot158 (baked) | bri-generated | own-pack only |  |
| `8617d57b28f1d01e1292b9ad4f548741a2a2a0d5149bd94bc2e031736799cf3c.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot25 (baked) | bri-generated | own-pack only |  |
| `865686c31a69cc6068a3ae34118ca0f676cb17537128285b30aad77d81be1768.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot197 (baked) | bri-generated | own-pack only |  |
| `86a65763c98d8081e2d6ff5c8b2be0b3ad90a6a5288e9b73531bac4cc0695b59.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot124 (baked) | bri-generated | own-pack only |  |
| `876e3c6c1c73213b91dedfe97cb01339665d8e009dd23e78f0a04a1e14ff96fa.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot31 (baked) | bri-generated | own-pack only |  |
| `879cca5dafdc2c89c2001dc398f13efad515ad078cbbec95d469d3a6add5b5e7.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot34 (baked) | bri-generated | own-pack only |  |
| `87fdbc924d700e8f3bc0cda06fce254ea02cc46958c7eb76115b7ffedb27bedd.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot35 (baked) | bri-generated | own-pack only |  |
| `8802e6c38a8ae30312b24305c7a60dac1ef35323a1be4f04da1269c88a352e45.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot157 (baked) | bri-generated | own-pack only |  |
| `880337b955955b4a7fd6d2c86849aa5edeffc0db74b3dc81380d981c177b0881.scene.json` | v20/add-ons/map_slate/slate.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `89293cdcccd980322d899809edad7f7ff6049979bb2cd7cb96879964864be295.jpg` | base/data/skies/sky_spooky3/1.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `89340f00ef05abdb8589deb702486a147bb04b8dfd0d0462f1edd0bf349e8033.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot98 (baked) | bri-generated | own-pack only |  |
| `897423cda9e4f69288530d890d1f830be4a95d2394883f06b68caf74220108c4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot58 (baked) | bri-generated | own-pack only |  |
| `89944456c0738e671529c502ec12bf8d8437fa346f8d119a0319f53dafc1b9cd.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot67 (baked); v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot68 (baked) | bri-generated | own-pack only |  |
| `8a04bf9a2052f9df952cb0ec083de5f8297b84e1cc525df7774895412f851a2d.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot84 (baked) | bri-generated | own-pack only |  |
| `8b38655fca9a2da00da3ea6aabf29527ee843f151017a5c8db225548f5c07393.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot108 (baked) | bri-generated | own-pack only |  |
| `8bedeb76251273f6a5cde8c3abc64447b75887a5d9555f4c08d475dceb3fc85a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot115 (baked) | bri-generated | own-pack only |  |
| `8c03311a40f2eeeb056acfba886e444b09a7b512bc38a5f699895d63a20d3333.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot28 (baked) | bri-generated | own-pack only |  |
| `8c2bb078cb265100b067308185f5d2629f4534127fd4c95b5f5ba07513d6f8f4.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot74 (baked) | bri-generated | own-pack only |  |
| `8d0c3942a68951141c16115280d999c5bf4ae6f49445a8c9ba434e5a6bf58191.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot50 (baked) | bri-generated | own-pack only |  |
| `8dd657e726d6dc73774e47aef9985a49509c96ffb9cec1f1e9435fb6e5af119d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot78 (baked) | bri-generated | own-pack only |  |
| `8de8a1a902deb85a3d3f4ee832130934714311cb1edd3e3d702a4339d2f01126.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot83 (baked) | bri-generated | own-pack only |  |
| `8e06734a6ef6ff61205c52eb28570f4336e71d3331159c4d8fb4895b9926f772.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot21 (baked) | bri-generated | own-pack only |  |
| `8e22543193f201821e7e8d276d7a27ea907ee398b8ca1913c6b9f00a1e4a349b.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot88 (baked) | bri-generated | own-pack only |  |
| `8e4d119ea0617866c337142da0c7881c8d74e088ba1604a8e9066680391d14f2.png` | base/data/shapes/environment/glass05; base/data/shapes/environment/glass05.png | v20-vanilla | own-pack only |  |
| `8e5836f9608a62e86c011d60815c2878012069fbe60357906acd7319452df8e0.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot2 (baked) | bri-generated | own-pack only |  |
| `8e7ba123ad4ab491a573ff843d0b0b1af07580d4f7d6a1e33917bc638040e6f7.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot18 (baked) | bri-generated | own-pack only |  |
| `8f670a7072ae687cb586f89b78d958afcc06973f6f4e544a2eedb27184da8ccc.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot139 (baked) | bri-generated | own-pack only |  |
| `8f76e93e2dcee4230351a6ca4beec53759a321b170c0faf9865c1202f248f4b1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot114 (baked) | bri-generated | own-pack only |  |
| `8f987a396b432a2ba68f7b3afd3b1daa3ba71fd47f61531c74a132050c437759.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot22 (baked) | bri-generated | own-pack only |  |
| `8fc5aba1a34d6d70f3a98bbacfb6f3963282d8c4bb608698e8f28767bb6aa379.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot115 (baked) | bri-generated | own-pack only |  |
| `909bd82b0a30e87e667e40fa0b572e52a3f2124455102ee5279a0288a814a317.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot14 (baked) | bri-generated | own-pack only |  |
| `913a8ab559bb31ccf5fc4236725ca255fddbb99d6fc72b1ba0c7239bc7184f93.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot184 (baked) | bri-generated | own-pack only |  |
| `914a445d509848ad486a901bf70679c3680eaacbdea19285994ac4dd3e0591e9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot25 (baked) | bri-generated | own-pack only |  |
| `91b6d4094bca665dc8ccc72dee758ba5891917ed97392717af06b5397269be9d.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot100 (baked) | bri-generated | own-pack only |  |
| `92625dc9f9a4dfe8e67e16f091e8f3caeff194e44720c100e7cded96cc04a6bf.jpg` | Add-Ons/Map_Bedroom/GXWOOD02WHITE; Add-Ons/Map_Kitchen/GXWOOD02WHITE; Add-Ons/Map_Bedroom/GXWOOD02WHITE.jpg; Add-Ons/Map_Kitchen/GXWOOD02WHITE.jpg | no folder: Map_Bedroom | own-pack only |  |
| `9275a746ff14601b8a563983c16dce75827aa20acc2e495034c297e01db57b61.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot78 (baked) | bri-generated | own-pack only |  |
| `9313c3182ad61f7907e44da5cf53b98c468b63b40aa5b30354fb2b476c5012d2.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot48 (baked) | bri-generated | own-pack only |  |
| `9329def045e32b0d32e2b40467dc973ad628d421e57af2316fe600f3f0fc656f.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot59 (baked) | bri-generated | own-pack only |  |
| `93ae940493fa40153467acdc5e2c0328ab9c7eb9d48fe1794ee963e98f05a24d.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot83 (baked) | bri-generated | own-pack only |  |
| `945953fa96aaadf44b2140ad2359ff7a3c08e9910c6c328cb19076a5c9aa8287.jpg` | base/data/skies/Sky_Spooky1/2.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `94683191eea4525dc73dba77d27c295e644114b7eb725b83b50ac6b20f0fb7d0.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot147 (baked) | bri-generated | own-pack only |  |
| `95146e5c0fc2e3669e22657f458223b77fd86b64e801759f73c3f01f1f929065.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot104 (baked) | bri-generated | own-pack only |  |
| `95ad1b4cec9cc69c393f079962ab34447c485ab30a019fc2ee55ea8c6055b859.png` | v20/add-ons/map_bedroom/bedroom.mis/terrain node5 (baked) | bri-generated | own-pack only |  |
| `961f5f1d45a52704493a4277ee26cc7f3f231f87fb72be72c5ea74a7ae5a216c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot55 (baked) | bri-generated | own-pack only |  |
| `96bf14c66e9d5a68f8c388829bd851ca6bd390d1a04dd815f0dac1f9698b9b45.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot75 (baked) | bri-generated | own-pack only |  |
| `9721f8c1f767c3fdbacc502903a6f1f8b1e743dd38c6cbf44e7c1c00e4d87b42.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot193 (baked) | bri-generated | own-pack only |  |
| `9876b4df23c4f497f0fe9f28a2fdc005dbd6502cc650c812879a83a0d774ad7f.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot87 (baked) | bri-generated | own-pack only |  |
| `9879550d029941ca55dd839fb99808fbebc5b1168aba207bfd8123c8fdc70b28.jpg` | Add-Ons/Map_Kitchen/PARTY; Add-Ons/Map_Kitchen/PARTY.jpg | no folder: Map_Kitchen | own-pack only |  |
| `98fccf45bbd759a218c6972eb84a39954556e3e83e0596ec1cdb8df0613356b5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot160 (baked) | bri-generated | own-pack only |  |
| `99252f1dea178f2794292bd7dfe58aef3e56007d8d256dfee160d15885918a37.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot27 (baked) | bri-generated | own-pack only |  |
| `99dc380df3893c834fbf43ab9ec5bd328ef99f59d7c4b1f65d180559fe3a1a08.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot47 (baked) | bri-generated | own-pack only |  |
| `99fe9f0a39239224bf358bc4fe07defb4b11642b34855c4e391f221f5ea4bcc1.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot43 (baked) | bri-generated | own-pack only |  |
| `9a1d9c3bcf4bee4e1b80bab682f4b2942618d32bd3870ac9c5cfb70b9bcbf67f.jpg` | Add-Ons/Map_Tutorial/TUTORIALPOSTER1; Add-Ons/Map_Tutorial/TUTORIALPOSTER1.jpg | no folder: Map_Tutorial | own-pack only |  |
| `9a4bed7a12a1b4466f8dee00b7d2da9e2ffbbcd3664eec28c67f60a0086e9bef.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot149 (baked) | bri-generated | own-pack only |  |
| `9a5aa2c23dfc650f72c5b899a4ea5e6038df7766781de1b78b7f3210079ff234.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot114 (baked) | bri-generated | own-pack only |  |
| `9aab74aa686b64f891e1e81df0962d18b4451c68f204bad8fcff1f01418741cf.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot177 (baked) | bri-generated | own-pack only |  |
| `9ae39019715d24f1695b3d7ce3a4ee327a8abe7b38adad8e6b4b4c5b462e09f1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot37 (baked) | bri-generated | own-pack only |  |
| `9b01292d7012cb76c6449e5a90b06f3a9cefe8e0ecef4998fdfe3bcd20533dc5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot119 (baked) | bri-generated | own-pack only |  |
| `9b94ecedb44583d9986e2e8807812e141e259c59a1ae959225ae4ca91aba01b6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot151 (baked) | bri-generated | own-pack only |  |
| `9b96ea8771971da84843f7ad63df3723d91fb81e5a8be70e203184f1cf4fe108.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot28 (baked) | bri-generated | own-pack only |  |
| `9b9f5309329b7a7f128773674e0cc13ef1bf5ad3d2daad87d4eb8cb37fa1d0a3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot154 (baked) | bri-generated | own-pack only |  |
| `9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.interior.json` | v20/add-ons/map_tutorial/buildplatform.dif | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `9cdbad84b03e8b8aa7560c669fb8a020f18d37f30b4256a20e5a784bcab52c13.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot18 (baked) | bri-generated | own-pack only |  |
| `9d166ac4d21cc6f92dd53d189d99653e5ea298a45a3efe2ede61ff597e0f5d11.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot12 (baked) | bri-generated | own-pack only |  |
| `9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.interior.json` | v20/add-ons/map_bedroom/bedroom.dif | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `9d7390ccfb07cc9ac99b5ccfcc46f2bc08f9062a5a061e667f7384a54e89f619.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot52 (baked) | bri-generated | own-pack only |  |
| `9da79c4add50c998edcf56ebd296f8095697f87c6bfd77b4967fdb5f11cd43ea.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot30 (baked) | bri-generated | own-pack only |  |
| `9de92654586821ce2966c031f149094566e2fe518204cd5cc440a43e0aa8cb25.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot116 (baked) | bri-generated | own-pack only |  |
| `9e4342d4f25c2fcd5912f1cfc7262b4cb935daeacb01db1ec6f462b0f6ade6f3.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot21 (baked) | bri-generated | own-pack only |  |
| `9e654dc416758e6a06e8c5ab1cd7882c4b55b9d18562d0504cc016013eec3b5f.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot156 (baked) | bri-generated | own-pack only |  |
| `9e8ad7b0b353dc14132de51bcb12909236d8324aa0150e1bdb95feb4191b8115.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot47 (baked) | bri-generated | own-pack only |  |
| `9ebed97c293350764e4f0e0fcdd3912e72163982c76e0554f9da156dad05976b.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot60 (baked) | bri-generated | own-pack only |  |
| `9f751b216d6af83466175cfd1ff34d749fb1e64d1bf2e68ee180fdb893fb5301.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot13 (baked) | bri-generated | own-pack only |  |
| `9f9685ca28c2f72f8495926ce22e96e70e602d6b655a54af1da958e4df52d175.png` | base/data/shapes/environment/base.LCD; base/data/shapes/environment/base.LCD.png | v20-vanilla | own-pack only |  |
| `9fe0070bac9cbb4c0e8723f147d12e6255efd59817e1a99c9d635c9157feeeb3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot70 (baked) | bri-generated | own-pack only |  |
| `a00a25c3e37be31f84213d25ae6d7cac7d18900603199c55e974754cb06470a4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot174 (baked) | bri-generated | own-pack only |  |
| `a0420e41da667c2f1a38a9b515d04e66c935292aa1d4eb579b2e1d31daf48551.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot136 (baked) | bri-generated | own-pack only |  |
| `a077fbcd4d47e633d593cc17613ea82e27f91bbd3159f054f9c0ff6efa3f7a5a.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot60 (baked) | bri-generated | own-pack only |  |
| `a08a747b257d8ae01e44b2ca857070a90f894464963f96706c1094bdbdc79f76.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot164 (baked) | bri-generated | own-pack only |  |
| `a0909c5756e7503172898de351af35cb3db85c85b151bb2ac83cd211b31e3b36.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot36 (baked) | bri-generated | own-pack only |  |
| `a0f85f8c1aad78faa8b752559c96839545c4e81eb3e53abcfb58f393a6748799.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot5 (baked) | bri-generated | own-pack only |  |
| `a106d77adc8951aee364fca05394998578a0bf5876582e1948c1f4dbb0fcd302.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot72 (baked) | bri-generated | own-pack only |  |
| `a188c14fff25dff54c738b5305042e87d34fc818ac98c9c3fb9aca039c4d8e9a.jpg` | base/data/skies/Sky_Spooky1/1.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `a192b7010e16557f470125fd0f86d13a6887aeefed69e9ccb3658fd0fb3895f4.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot160 (baked) | bri-generated | own-pack only |  |
| `a215fe20d93e84842b70e143d1e9ab4b8f0562867ade043988a7a6e6cfd4b6e9.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot111 (baked) | bri-generated | own-pack only |  |
| `a23bbcb2c8d033352d902c982bc15ca6e3b44c825fbaccc7b68b10535a29c0be.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot64 (baked) | bri-generated | own-pack only |  |
| `a24294c68152a2a6f60f1a05a98f77f4fc3a88ef837ac959fb9b9b9574c8d447.glb` | v20/base/data/shapes/sharp_trees/trees/palm/sharp_palm05.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `a25978bd1f86771883bb79c37c55f83bdcc8c13b85695f8b991dc59da4b425d1.jpg` | Add-Ons/Map_Kitchen/FABRI14; Add-Ons/Map_Kitchen/FABRI14.jpg | no folder: Map_Kitchen | own-pack only |  |
| `a2dfe8ad86250563339e2027edc4d24cf72bea982314e586f0db43f1486ef444.scene.json` | v20/add-ons/map_skylands/skylands.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `a3291ec0e18e95671a22e199b081b0fe82b4a3f5695d148a70d71074f3973f3e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot159 (baked) | bri-generated | own-pack only |  |
| `a3292ba0201de59ccd4c99e48698b5edce16926cd9a84bd7db75bcaecfbf8992.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/terrain node5 (baked); v20/add-ons/map_kitchendark/kitchendark.mis/terrain node5 (baked) | bri-generated | own-pack only |  |
| `a37c3b0266b934638b1596584554d8c8d633b2802caed3428bbebd4e6e639a96.png` | Add-Ons/Map_Slate_Storm_Revised/clouds3.png | no folder: Map_Slate_Storm_Revised | base/environments-001/environments.json×1 |  |
| `a3a94f3f98612b2b85e8becce0d309927301dada827d4fd0d7c4004f9e85d933.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot59 (baked) | bri-generated | own-pack only |  |
| `a3d3d9b1871756adb3b9906481bf98ced680d3253e522dd0994a0d1ac2c520c4.jpg` | base/data/skies/sky_spooky3/3.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `a42eb67556fd79e617b5268abfa238ff2d24edcaad8a84b8f38631401e318843.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot97 (baked) | bri-generated | own-pack only |  |
| `a45ad53e81030912519b3d32c240602ac18a41f5aa1d0316a4fe99f02cdba6fb.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot65 (baked) | bri-generated | own-pack only |  |
| `a4b5c0e0a112b2b882f89175615a4707aafdf6d39fe6c27878f53e2dfa55a104.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot25 (baked) | bri-generated | own-pack only |  |
| `a4eea148380681856b2c9cdd5d0d63064a128597a3516027a84f184d54b08f25.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot103 (baked) | bri-generated | own-pack only |  |
| `a537800da79406cc302fd52f0a010085992df5de40a9c1e6c80436316d1f8eca.jpg` | base/data/skies/Sky_Spooky1/3.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `a6fbf75a617cb1af2cd099ee606c3a05ca0f2f44eba3077e8070c655c2017e61.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot1 (baked) | bri-generated | own-pack only |  |
| `a73804fe779d19315521f8ce91960eb85779f4ed2d6d6433f161820d1381560c.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot95 (baked) | bri-generated | own-pack only |  |
| `a7848e39e78a59759af18f775810fa83f679a85a7111ffa4cee8c6a943037c74.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot131 (baked) | bri-generated | own-pack only |  |
| `a7e767a5f9883a1ee5f2a6fe9dc29840250034b623c0444a8a3e565db57232f9.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot10 (baked) | bri-generated | own-pack only |  |
| `a85a1a8b630c6e7b3f3c8d2f47f1eaa0739dc8f227f1a5a849a09e9d56c04260.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot22 (baked) | bri-generated | own-pack only |  |
| `a8a414ec219a41e486deb02dd821e861f337abaad488cbb1fd40947741108700.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot187 (baked) | bri-generated | own-pack only |  |
| `a8de9b40334242a5e18ef24f929999ccdcda94de54d19114d50803fb94b24fa3.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot169 (baked) | bri-generated | own-pack only |  |
| `a909276b16b6af57ec378c4470df48cebb75e7f2b0fc87578cb9ef279adf1ca3.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot66 (baked) | bri-generated | own-pack only |  |
| `a96b26a473d0fbae7cfdb4a3a16c277444d189a45ba2123bfabe9f2193993292.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot147 (baked) | bri-generated | own-pack only |  |
| `a9c36bf06cb8ae8a89bc6e7fe049c4b7429d63f80a86fb3148951e9984ee58d0.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot12 (baked) | bri-generated | own-pack only |  |
| `aa263c80fab9e7c3556504ff2b5dc0ae52511197363da99b9c7dca86312e35fb.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot75 (baked) | bri-generated | own-pack only |  |
| `aabf3742e1b701da11f8aadb14be1a95fa68bf9550554b20600b7c1861430722.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot29 (baked) | bri-generated | own-pack only |  |
| `abe7d3c9ac0508d62b8fc7e7bd0fa22671036001b964b0943871b5e3a0d0acca.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot51 (baked) | bri-generated | own-pack only |  |
| `ac2997197ccb03df17b9d8d459ed6cd68ea91805ad05bba5e449858e2a0d9701.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot22 (baked) | bri-generated | own-pack only |  |
| `ac660bbabdd5f2b62d618a36416c003847598306a55d8fc9323bbb6d983607be.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot23 (baked) | bri-generated | own-pack only |  |
| `ac76d9199a573c2326719872cecf3b058ea8c0a8ab391e21643d974043fdd1a8.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot76 (baked) | bri-generated | own-pack only |  |
| `ac9432ef87c4190155f643e12f8b2203e8dce29d5ae4397e2703aefcc37ca950.glb` | v20/base/data/shapes/environment/bulb1.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `acc027e0c3bcf07a556e22006181befb500b32752526ad3da9e63aec92c5f013.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot77 (baked) | bri-generated | own-pack only |  |
| `acd459f9e0d49f84f7b93fd40c3ea30c9dc966eda70a69847d1af9514bb13da9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot173 (baked) | bri-generated | own-pack only |  |
| `ad2ca06f8186fa53f67707c5d5eb4f82d1d61a36f503b33f95cbfea07c30f5ea.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot81 (baked) | bri-generated | own-pack only |  |
| `ad3b36839cce2074f974c8e492f103e2f3dbb68c793841ada08239cdd9d79979.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot167 (baked) | bri-generated | own-pack only |  |
| `ad5c397fa19f11c129b0384024d8d8004682496b9fdd8eecf872dd4e59bd7a6e.glb` | v20/base/data/shapes/sharp_trees/trees/palm/sharp_palm02.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `adecc3e57563329f961ef3ef3a5a17e48c6f166fb6222731065b4c66693bbdf3.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot153 (baked) | bri-generated | own-pack only |  |
| `ae37afa072f51d24924213e1d6824728749ecb300f478120d9e5e49cd67976a7.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot27 (baked) | bri-generated | own-pack only |  |
| `ae6cde1c7e588009e3d0b1d771fad4bafa39714e31fa8ded9651746fc4301ef1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot25 (baked) | bri-generated | own-pack only |  |
| `ae739a1d7573069eae78cdc2657a6eefa50260f8936ab5e7ec1438099df36e55.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot50 (baked) | bri-generated | own-pack only |  |
| `ae8786e3c194dec8b70536ada99bd8f56ddc459e4d79320cc6c60305791f2a65.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot108 (baked) | bri-generated | own-pack only |  |
| `aecc2ec2cd9ff012c3d677c6c147a65541d8f35e9e0549471d0b1983c6d6aa96.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot26 (baked) | bri-generated | own-pack only |  |
| `aefdb8f391eff06f925194363cfe1607688cb61f06d56e76529769b6580f085b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot130 (baked) | bri-generated | own-pack only |  |
| `af754f5850e1b45219f0571be5e4b08bb63a24c00328d68d3b19810b5b3b5755.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot73 (baked) | bri-generated | own-pack only |  |
| `af8624ee67165b639b048a6042a31d4880feb370061d9d6fce273fc842df03d6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot35 (baked) | bri-generated | own-pack only |  |
| `b0350d7567778842097e489ecfea68991e58fc2d4800ddd730aa6887a456fda7.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot6 (baked) | bri-generated | own-pack only |  |
| `b039b9197a4c4436265fe4ec7ad90933dacff52e8247a9d157c66ef9e2b8ba07.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot163 (baked) | bri-generated | own-pack only |  |
| `b0611acc14efff24ef342e7d4c6f656422745ae51e9c834c52b4072a7292be7b.glb` | v20/base/data/shapes/sharp_trees/trees/oaks/sharp_oak02.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `b0889e90d36f29bf240bfc8363020179c438589324c05cae22bf197bf6aa4a14.jpg` | Add-Ons/Map_Bedroom/LAMPSHADE; Add-Ons/Map_Bedroom/LAMPSHADE.jpg | no folder: Map_Bedroom | own-pack only |  |
| `b0cbd83a1d10ba60bf47c9489337da64ed1e028328d24ccc21b7fad926ee5794.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot26 (baked) | bri-generated | own-pack only |  |
| `b0f4296ce3d5ae38ed774ce7aed8cd01209f3d406a0642d7b2a9d3d7880c39f9.png` | base/data/shapes/Sharp_Trees/Trees/ScrubBrush; base/data/shapes/Sharp_Trees/Trees/ScrubBrush.png | v20-vanilla | own-pack only |  |
| `b12033303e19d5b8175dc5fa4cb7d4d2dcaf13a3684c58adf43e521eb5d23a33.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot53 (baked) | bri-generated | own-pack only |  |
| `b174961cdaf6f05a26b14eaeea3dda334d4e90d593a7206e02693b927e1432c8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot127 (baked) | bri-generated | own-pack only |  |
| `b17a1abaaecdda8f3ec2f7a98d6d09ff0f473fa88f92cf28406a30c3422eece6.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot7 (baked) | bri-generated | own-pack only |  |
| `b1ef8757dc4f22420f59eaaf04732bdf4b7dcd6c2ce23c3ef240f855ab83bdb9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot104 (baked) | bri-generated | own-pack only |  |
| `b1f13b8ccc4ed6c7cf6ef00ddcd5db0f5dc3a33d51a14f018bc34b790bef31bd.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot77 (baked) | bri-generated | own-pack only |  |
| `b20e9f117b9e6a151d1e71c928ef35984943df84e19f6d1f9e78a7a8db230180.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot84 (baked) | bri-generated | own-pack only |  |
| `b31dda1a0011d33ae50f20290cd5780edacdd1ecd655cb3833de30c6c4822915.jpg` | base/data/skies/Sky_Blue2/6.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `b324164932f0af7d9366bc4370440ec79e67f4e1712db99e436cca59e4435b26.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_5.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×1 |  |
| `b32840ee3d06eb55c1f64bd0a824ae695697070b9346fa7bca498c23e7ef2a19.jpg` | Add-Ons/Map_Tutorial/TUTORIALPOSTER3; Add-Ons/Map_Tutorial/TUTORIALPOSTER3.jpg | no folder: Map_Tutorial | own-pack only |  |
| `b33a2960da8e5e395c94adaded8da06b1f31d2e95fa5cdefbbb428e3d74f9fc4.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot28 (baked) | bri-generated | own-pack only |  |
| `b34e40d873aa2e6afa99fa1daeca718b7deddf2bb0458ce9f8a43403dddeb05c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot13 (baked) | bri-generated | own-pack only |  |
| `b34ea93b3348489126bd34c683172bf60026f616968759fcb0bc3c6102262e73.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot16 (baked) | bri-generated | own-pack only |  |
| `b36e0e5bef91accc637e6f4968a80d0d5249cce29ca218e8def4d63d4ac59d6a.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot76 (baked) | bri-generated | own-pack only |  |
| `b3ae287fbb47a6cd0ed6b76c79a866b4a0850e4e9d1514cad005ff869cb5c856.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot109 (baked) | bri-generated | own-pack only |  |
| `b3cabc823ce5b5e0efc411836631354ffc78e36c911738a69882eab1d13af554.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot116 (baked) | bri-generated | own-pack only |  |
| `b3cc3500f218dd695b3d4d5697474dc1c46c71e5183bf1619a75e4c5a4bfb20c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot68 (baked) | bri-generated | own-pack only |  |
| `b45546e691c59b370351b4d0c18b97dc2695124a5856a77a21d582b6af424f91.jpg` | Add-Ons/Map_Bedroom/TTCEMENTSAND01; Add-Ons/Map_Kitchen/TTCEMENTSAND01; Add-Ons/Map_Tutorial/TTCEMENTSAND01; Add-Ons/Map_Bedroom/TTCEMENTSAND01.jpg; Add-Ons/Map_Kitchen/TTCEMENTSAND01.jpg; Add-Ons/Map_Tutorial/TTCEMENTSAND01.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `b4c19cd6c9ccaa082c760dbfdcf9d87a490455ea7e79e230121cdbbbe268d1bb.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot175 (baked) | bri-generated | own-pack only |  |
| `b543de3430c7eb03da20d17277bab9a55206bea5a50fccd28cfeefbd314a54d7.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_7.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×1 |  |
| `b5be5dff16e2d161a42b16da5ee52daf6207b40179e11ca64f74daaeb4eb688a.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot123 (baked) | bri-generated | own-pack only |  |
| `b679963e3daafaed5fdac9048719478a29c608874a8629b17124c2cb2e1857f1.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot46 (baked) | bri-generated | own-pack only |  |
| `b67d7ca8eba78ddf9b8327fe0266b97646d7413384bd3e42f92cc15dc32e984d.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot9 (baked) | bri-generated | own-pack only |  |
| `b6ec9b40c5a9c36c67798b58bf46d59dd6346eebf445e6627ea2b13eaa76046d.jpg` | base/data/skies/sky_spooky3/6.jpg | v20-vanilla | base/environments-001/environments.json×3 |  |
| `b6fdd0581669e0fb1abcd3edc88bbd80e5667f82f030f1c86315e8c1fca0dac3.png` | v20/add-ons/map_tutorial/tutorial.mis/terrain node5 (baked) | bri-generated | own-pack only |  |
| `b752c183adb6ecd7c6ca17cbb3a8a9a6410d03872e84e9432a49c66c50cea9cf.jpg` | Add-Ons/Map_Kitchen/NINJAS; Add-Ons/Map_Kitchen/NINJAS.jpg | no folder: Map_Kitchen | own-pack only |  |
| `b7550f7c9b4aa5ea7409fb837702fc8d9aceb2fb9db88e9e18019255431e826c.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot44 (baked) | bri-generated | own-pack only |  |
| `b7bcacc545d3b044523c457510b449d0ae87c1dca69787e673148bc07a47c3c0.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot98 (baked) | bri-generated | own-pack only |  |
| `b7f2d789fa46a6e658dd247371c0c62cca376256bc6b262803aaa34df16c1b46.jpg` | Add-Ons/Map_Slate_Desert/2.jpg; Add-Ons/Map_Slate_Storm_Revised/2.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×7 |  |
| `b847d7527916c80af2778c3904f21b63aafd0709de5c99e31e2b86e4022cfb2d.jpg` | Add-Ons/Map_Skylands/4_2.jpg | no folder: Map_Skylands | base/environments-001/environments.json×1 |  |
| `b8a5212a62b2fbbab341bfda856ee606547be13062f2ef7a1a2755abd2220263.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot183 (baked) | bri-generated | own-pack only |  |
| `b92c04029ecd87ec44b0b43d0a8a1033e1e8c2a5eaf1def7d2b5ebf06ee7fc83.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot64 (baked) | bri-generated | own-pack only |  |
| `b94dd20cdf46572da5d3d72a6d9722e92a5a2c4fcb3882f6c741d170a326c84b.glb` | v20/base/data/shapes/sharp_trees/trees/maples/sharp_maple09.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `ba1dce37c41cf604d201d5b43e2728d0e8600db4e30876d4c70260732f5f839c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot52 (baked) | bri-generated | own-pack only |  |
| `ba2ece64515e01fb2538d5afd1900d809f3c6dab89a350fe8b9d8d02fe20c09e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot179 (baked) | bri-generated | own-pack only |  |
| `bad49207df5b7c2202f5548667ad3346ffbf14c256a2c69a1aef732a8db5cc15.jpg` | base/data/skies/sunset/sunset4.jpg; Base/data/skies/sunset/sunset4.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `bae2eb8dd145a6677d2955fd559ab7a4434a8673842d619037d04f1150643a6c.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot105 (baked) | bri-generated | own-pack only |  |
| `bb6682147c4507d27769f088d0fc33502dfda14530f94d32c6c389e39715e0e5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot97 (baked) | bri-generated | own-pack only |  |
| `bba6b2d9cf4007715785d47e1f3e92039c55091939c053143e737d66e7fdf17e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot132 (baked) | bri-generated | own-pack only |  |
| `bbf67603bc138b2154c9974a0117f1cccdada376c790e9a6d576495cae3bc468.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot198 (baked) | bri-generated | own-pack only |  |
| `bc1680d6f936abfd6c8fd56b23f9d731aad0d3f408d0117d7b9304e8f732cae6.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot175 (baked) | bri-generated | own-pack only |  |
| `bc179853283cbd3adf55cef162d5fe42860c91353bc01e9860492336e9657817.jpg` | Add-Ons/Map_Kitchen/TILE1; Add-Ons/Map_Kitchen/TILE1.jpg | no folder: Map_Kitchen | own-pack only |  |
| `bcaa96ac6edf16a2433da8156757f708f9058f1c3fe1a71a01fd3d010af49377.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot105 (baked) | bri-generated | own-pack only |  |
| `bcc921f90e8e389c2b0fb4857a4e8c4c0c71eb7266dfa674b21c460e1eae642f.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot13 (baked) | bri-generated | own-pack only |  |
| `bccf87fab218a4c231e67418e1e61e5d02576d60ee8293c90fdaa6eacfcbc297.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot62 (baked) | bri-generated | own-pack only |  |
| `bd29b5fe03ab6bccd70c5ce99839442be7f1088316ce18bb7e3ab548f87ec9fe.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot122 (baked) | bri-generated | own-pack only |  |
| `bd5f84026e93ea0640633d42dd3911e5ed5411ea8946739337b9be0af35a706d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot84 (baked) | bri-generated | own-pack only |  |
| `be1678a140019822dd361c43e67b8db437292e78699ad5d8ce9dd7ddcb2af1da.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot91 (baked) | bri-generated | own-pack only |  |
| `be2d2dad856089a7fe3adad44cf5dcd9c55986af97fadeb5e9ead7476308e4c0.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot3 (baked) | bri-generated | own-pack only |  |
| `be490026bc685eccf83711b915cf69940deaee70634b5f19629508447dc4e57b.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot28 (baked) | bri-generated | own-pack only |  |
| `be81a0326f9457fa4955d7a7f167590350050096929755108bca18dd47d1ee29.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot162 (baked) | bri-generated | own-pack only |  |
| `bef246f762a0e0963a51838d36ddafe0f77dba21e441f01c6247671f7636f95b.png` | base/data/shapes/environment/green.LCD; base/data/shapes/environment/green.LCD.png | v20-vanilla | own-pack only |  |
| `befdbd1701650583779bfa1742e0264aa8959616f47a7bbfbbf3f483bdcf3ff5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot30 (baked) | bri-generated | own-pack only |  |
| `bf140829bade832626759960ceac4f006d556a6a74b69c1a66f1fea5d2f901cb.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot10 (baked) | bri-generated | own-pack only |  |
| `bf3af6d28e8a2078e86d9594110da1bb33b4c441dda22282af64354e44253604.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot29 (baked) | bri-generated | own-pack only |  |
| `bff3cb3544320745abe17ae22a82c81118c1be690e54ab39b8ab7dc7dc6bfd9e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot192 (baked) | bri-generated | own-pack only |  |
| `bffb8e777f58e7669ac35feb02be368cbc82ace9d5d8bb836280db5de9bcab0d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot17 (baked) | bri-generated | own-pack only |  |
| `bundle.json` | — | bri-native | — |  |
| `c0366035af1386cba64ba5c64cc0a1e361871a028791e9e745324ac3115b701e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot92 (baked) | bri-generated | own-pack only |  |
| `c0a680981f8aef6eae48c6da7ad8590d51bcb05c62661b5d74f4bbc688c77c75.jpg` | base/data/skies/sky_spooky3/5.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `c1004474e3900c1b0ddb3223235e4da71bb4d5eca03861996479aaee3fe29e4b.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot90 (baked) | bri-generated | own-pack only |  |
| `c1e35fe1c0df9c94aa05f0b4517096f224921f7bbc927c8f8e408451bc82701b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot63 (baked) | bri-generated | own-pack only |  |
| `c26205252b40e28e6cf2f72474931975fc01442bd3204deed5539d8639caab70.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot62 (baked) | bri-generated | own-pack only |  |
| `c26dd59709487bca5c4e8a8fb13aed3e2f2e89add8456a88032c58a98667909e.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot33 (baked) | bri-generated | own-pack only |  |
| `c26de8efea84a63346ebe898d67edb95d7f1912e625effe2e4470ea6e4eae5c8.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot4 (baked) | bri-generated | own-pack only |  |
| `c286a009f275565afe55f8ee68be16e96fad73e23a0ff03997c80508c50cdf86.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot41 (baked) | bri-generated | own-pack only |  |
| `c2e214448df73b2e842459aa7164da4af8e71d309a666802103b6043a4286b55.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot139 (baked) | bri-generated | own-pack only |  |
| `c303363aae89a7cd93d10ea85e04afc91326cae1d7450df66d267d00d06f2fe8.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot60 (baked) | bri-generated | own-pack only |  |
| `c313ed5af651ffab30f24ba1dc7378881994fedf80dc104cf384286dc3f3a5a8.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot21 (baked) | bri-generated | own-pack only |  |
| `c324803a4bd8bd09c169cfde4f4103dcd57dfa31941c9af4be3238867b658b39.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot74 (baked) | bri-generated | own-pack only |  |
| `c3665140459f11b3d282858721ba4958fce17cc4d3a91eb73ae8d9a3e7ce1e2a.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot44 (baked) | bri-generated | own-pack only |  |
| `c492e98de6c7018eabf62d47206a36be12eb2f5b673df4538043c28d7b510140.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot34 (baked) | bri-generated | own-pack only |  |
| `c540c90ece9882a49fd29a3d5fa5c8afe078a4a844d6c06233e84f835cd904e1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot78 (baked) | bri-generated | own-pack only |  |
| `c5c581b7084d61d64d25785983b6bcf90772d26c04b02e7cee7d0c992f895b10.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot69 (baked); v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot71 (baked) | bri-generated | own-pack only |  |
| `c5d1b76eeef8a5bde9bb2322ccbd56c9f8e557cde1262f4bc4838f4868f1ea3c.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot7 (baked) | bri-generated | own-pack only |  |
| `c5d588f1fa41867cbd149976262ad1642a7f6da8fea85077f291cb53d7277053.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot80 (baked) | bri-generated | own-pack only |  |
| `c717497d349a1f72154182d76ed4917f501c2fcdece9236c74a407b8a7a2607e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot72 (baked) | bri-generated | own-pack only |  |
| `c71d0f084826e4264cbab05505a9db377a01f2d8da40d1ec0554677cd8777c66.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot45 (baked) | bri-generated | own-pack only |  |
| `c784abdd131228358e5e770b447cd7c9ecb01cbf11417710840a909fa219556e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot57 (baked) | bri-generated | own-pack only |  |
| `c7897d9390b3657190c94b580c3cb5d959c1c31deb9481f04833defc36538185.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot150 (baked) | bri-generated | own-pack only |  |
| `c78d6d4aa99d2c64d3adf1713a41c56fc84d55fe59f2ae4c66257eef9abd2f24.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot53 (baked) | bri-generated | own-pack only |  |
| `c7be4e119f2bad973fe1b5a2255742b888b23a86828ce1805d001b512138c993.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot79 (baked) | bri-generated | own-pack only |  |
| `c7df79e2824518c82d941e42f14c8749957f3127686e89a2e92b80cace8f104b.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot56 (baked) | bri-generated | own-pack only |  |
| `c7f7184b77e994ea688d05a75271dd0f22e70e5eb4fde3afa229ea2c08c6077d.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot129 (baked) | bri-generated | own-pack only |  |
| `c836c3cfed48bb52f644c5b0a9d728e320494ff73ee9628209a159f1116c9236.jpg` | Add-Ons/Map_Kitchen/PAPERTOWEL; Add-Ons/Map_Kitchen/PAPERTOWEL.jpg | no folder: Map_Kitchen | own-pack only |  |
| `c84c56135a572634bf06b6a7f16060ce27d77c94c4ceb3c098f593ca08221006.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot43 (baked) | bri-generated | own-pack only |  |
| `c8516ebf9055def811bad58dc732060d86b7fb40b3f1e8b05fe06815826df7fe.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot55 (baked) | bri-generated | own-pack only |  |
| `c899c800a65059ca95b40d88d99399483725098cbf285bfde5f8bb1babc3834c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot145 (baked) | bri-generated | own-pack only |  |
| `c8fd1d921325526eff68ea3f60ab33be908a1eb430f5b749c884dd57c453f507.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot107 (baked) | bri-generated | own-pack only |  |
| `c90e1dff05d96052a6fe63bc179d7686dc503e530d724c08e96851e47ac616d9.jpg` | Add-Ons/Map_Bedroom/GOLD; Add-Ons/Map_Kitchen/GOLD; Add-Ons/Map_Bedroom/GOLD.jpg; Add-Ons/Map_Kitchen/GOLD.jpg | no folder: Map_Bedroom | own-pack only |  |
| `ca3250669411354981b3eb3c863a800b15ddc9305da54b3c8e257e4d4b28b2a8.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot96 (baked) | bri-generated | own-pack only |  |
| `ca5e33a2a120d02b6a7061243b13141e4c530d8fe92362802feb12035a6d09b0.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot105 (baked) | bri-generated | own-pack only |  |
| `ca897698e8ea75b8b23c41c9a3c33a56d97af01aad765bece06abf0cddf7e6a6.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot50 (baked) | bri-generated | own-pack only |  |
| `ca9476055ee8c5d82aec86e81983457472a22ed20cbbde868b666304f0f6b283.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot184 (baked) | bri-generated | own-pack only |  |
| `cab627af0d68f7b935ec740012f370d45f744985c5f861f1bba40ea1ff9e0b26.terrain.json` | v20/add-ons/map_tutorial/tutorial.ter | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `cb0a66b40cfa4371ee82cbbf86e04f80df06277bb81f57f3626c2d724eed5a3d.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot111 (baked) | bri-generated | own-pack only |  |
| `cb57540f7207bd2b35465ee4774e4d554d57657479bbbf8de624df156c306690.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot94 (baked) | bri-generated | own-pack only |  |
| `cb5e67fb32b429ea0d96002cb5b1a904de9b88d653f59d774821610159ea76f0.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot98 (baked) | bri-generated | own-pack only |  |
| `cbb191068c2f185980386022d64e86047c7f04443840bdd3e7a38fe079c4ebe5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot171 (baked) | bri-generated | own-pack only |  |
| `cc26838a354c2ec51b1577743ce1d3e578e6b11d3e1c637b474086c30cdb7fb9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot83 (baked) | bri-generated | own-pack only |  |
| `cc53064e94282bf44dddba2ffb957ddd79c0f69baf496a8e04819f06759363f8.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot87 (baked) | bri-generated | own-pack only |  |
| `ccde0e6740af69f44568bf789bbfc09f4dff13a63c5dc1178dcffdd184a496e6.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot87 (baked) | bri-generated | own-pack only |  |
| `cd27795a3ad1b185fd55bcbba4fd047ec22ebe2acb062be587ce425b0b1a3127.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot12 (baked) | bri-generated | own-pack only |  |
| `cd644b22945111cf11e6ac65789360e2a4e346f1c48252087887052d85e1cc2b.jpg` | Add-Ons/Map_Bedroom/BRICKS1; Add-Ons/Map_Bedroom/BRICKS1.jpg | no folder: Map_Bedroom | own-pack only |  |
| `cdf6d5fdbef2a178336d13da23e4b14f2b02ca93c71ba1ec21bb293095ce9a88.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot22 (baked) | bri-generated | own-pack only |  |
| `ce0e59ec6a8c25bff6cf46460995eb57807de1b71f34819f5bdec907254d66b0.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot94 (baked) | bri-generated | own-pack only |  |
| `ce1997feca63fd721e6ca46a10cc45583696833363c98cad827e5931d006ef86.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot38 (baked) | bri-generated | own-pack only |  |
| `ce589c128f46e29b00aca81091435d2c8368d699d85e0c8a63bfa69e1afda5a9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot128 (baked) | bri-generated | own-pack only |  |
| `ce92a6350a125d4b6db4f5dff06b37d087ff2ac5538c32e69c1b70ca67f5ba4a.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot17 (baked) | bri-generated | own-pack only |  |
| `cec12dbadf9b8879ba28c569c8cd6b4adb93806787e1c4b39efb2fdd1aad8bee.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot30 (baked) | bri-generated | own-pack only |  |
| `cf09413560c9e199b0ceec4404f1a744c6822e88bdf5a70e0398accfe9fdba38.png` | base/data/shapes/Sharp_Trees/Trees/Palm_Main; base/data/shapes/Sharp_Trees/Trees/Palm_Main.png | v20-vanilla | own-pack only |  |
| `cf262a7b1e7004c59fd8481a79c9b441cb393fef465de2dcc6fd8344f43cefc4.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot48 (baked) | bri-generated | own-pack only |  |
| `cf318ea92c009432848ddad9c42f914745c6eb0e52e8d11757ad4ab42c271884.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot104 (baked) | bri-generated | own-pack only |  |
| `cf8da1b70476efb16d0c89548c0e55418360437141a9b9ebba0260faebb4af89.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot40 (baked) | bri-generated | own-pack only |  |
| `cf942957c9fc074b20698b6bc732dce8dd6cefcfadab048cc366f0321a297ffa.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot99 (baked) | bri-generated | own-pack only |  |
| `cfc2cfd56c83cbb7ada48923781192155b3face5369233987ef54486807b63b2.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot100 (baked) | bri-generated | own-pack only |  |
| `d04dc81bdedfa738270bfa6f4accbee93306ab5b6efc263dd1ce109683e03b8c.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot86 (baked) | bri-generated | own-pack only |  |
| `d084170e99a340a347890c561d2c5a79c022082ed3f1fc966b054e16b8543a2e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot195 (baked) | bri-generated | own-pack only |  |
| `d0df6da50e682ddd66f8cc2b7405fb6b84ca107603f299129bd39d1f1697a30d.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot61 (baked) | bri-generated | own-pack only |  |
| `d19971211dc284a2f3eee215546b12594273264b550e71b8e63f58fd34676d5b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot110 (baked) | bri-generated | own-pack only |  |
| `d25c97c70dfa777dfa54f323f705d299f17ade0feebd6af3d35589c5b3c9ceb2.glb` | v20/base/data/shapes/sharp_trees/trees/scrub_pines/sharp_scrubpine04.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `d2c14b256ded1fa0845a031a252ee6c1d36344d29a31a8739a0511f60bc73a58.jpg` | Add-Ons/Map_Kitchen/METAL1; Add-Ons/Map_Kitchen/METAL1.jpg | no folder: Map_Kitchen | own-pack only |  |
| `d2d7238e1012df5197c7f2105a80e598bad258cf1fdda4da5ed89586e7a891f7.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot145 (baked) | bri-generated | own-pack only |  |
| `d3208c24d1ce1a4e9e3ba40ff0bc15704e68a7e2b22d7b410e5ec12df8afd1ce.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot172 (baked) | bri-generated | own-pack only |  |
| `d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.interior.json` | v20/add-ons/map_slate/slate.dif | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `d38eaee0bc90bad05323231be4aa3560bf73208b44615a6c551738581241bd33.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot180 (baked) | bri-generated | own-pack only |  |
| `d3bd48a6820d560b80930840054df17354e6b3276564d732a9115871dfb6bdce.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot20 (baked) | bri-generated | own-pack only |  |
| `d3cdb9d5546e5a53f819c0a4fcbd4c4548145bce6467e972484c9aba3447ed50.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot142 (baked) | bri-generated | own-pack only |  |
| `d3f93b5a77f12ea198856fa47957ecd65d92b4764e1522a5893c908247d3533a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot189 (baked) | bri-generated | own-pack only |  |
| `d4a8b15caf5870834a6115701ae7d53a7b597f0bb4ae291ca3c1b1df255170e5.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot142 (baked) | bri-generated | own-pack only |  |
| `d4bc99eb73d203677ffb370edc82f50db2ef02d836adcc04fc9bf9e9ece7e08d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot29 (baked) | bri-generated | own-pack only |  |
| `d5865b2df23cda97bf76ce3046b30e748e4167cb42af428371eb27f0ce1f293a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot46 (baked) | bri-generated | own-pack only |  |
| `d59e0f1143cd4a5b86edbe1921b5b710ec5fe5fd169f80e3542c31d4dd549c73.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot85 (baked) | bri-generated | own-pack only |  |
| `d5c8dc924de29a87ccaa6f3e78d4cba6cb2ce1892fba0be327e07a56d2967d19.jpg` | Add-Ons/Map_Kitchen/ART1; Add-Ons/Map_Kitchen/ART1.jpg | no folder: Map_Kitchen | own-pack only |  |
| `d6a9e87d9a91c04430be3405904090ffe17f5d5728d5bbea697faa4dba58e4f0.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot117 (baked) | bri-generated | own-pack only |  |
| `d6c1b0f7202a5d8d3c8a6be1337b24975b6e96b7c9e88e0225dd0cfe769437db.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot90 (baked) | bri-generated | own-pack only |  |
| `d733cb9d75299bd057bc3e5ff9495c28792e53df62f675fdb0fcc8cf960d4495.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot164 (baked) | bri-generated | own-pack only |  |
| `d7d8546506baac80a73d4023c093f2b47b8037e9b834dd9493970e9d85ffea83.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot59 (baked) | bri-generated | own-pack only |  |
| `d82be2bd450e9cf2acfdc2d607048bacc97df9078fbbbb8577f24f5cd0511bbe.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot32 (baked) | bri-generated | own-pack only |  |
| `d8eadaa56dc8f365cba0dfd595373ed068644dfa66297528d13f2108ca39d496.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot36 (baked) | bri-generated | own-pack only |  |
| `d904ce6dbe625eb08797999834b516732308b8d0fd3124f8601e39c11c609041.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot186 (baked) | bri-generated | own-pack only |  |
| `d90d99248273e28d3bce1f0d14bcbf428fda2792b19f4199109dd35e4967e864.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot36 (baked) | bri-generated | own-pack only |  |
| `d90f0ef9dc18ebe3b302ab8280b8e70d9c5354a04b0e9fe22bd140f98e32bfa7.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot84 (baked) | bri-generated | own-pack only |  |
| `d976e7a3db84dabd66963e116856a6cdb43475bea2c416ff6d571585c1fb3708.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot85 (baked) | bri-generated | own-pack only |  |
| `d9a4ba3eed20b9b24626ab31e7c06420b5cbd68223f93ee58771d5b8bf0cc231.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot189 (baked) | bri-generated | own-pack only |  |
| `d9a8f5559b3bda46e68978041a83f17315006dff1c279596d3506426a4eee7f3.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot86 (baked) | bri-generated | own-pack only |  |
| `db2ee52a932514a368237ff4e60a5f3fc8ce6d76515bedaa964ea39977a74f93.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot99 (baked) | bri-generated | own-pack only |  |
| `db52bce10beafb90881c48fa810515f41e65f3a7a29a806e6be8c3d038e0add1.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot24 (baked) | bri-generated | own-pack only |  |
| `db55ee596952287db56e302e8666f0b3481156ca24ce17e746dc6b9e28b628e0.glb` | v20/base/data/shapes/environment/glassa.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `dbbd5ab4dcca8826dc3ba6014e92b95dcc0bdcc921eff60676a7b723c4e602cf.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot9 (baked) | bri-generated | own-pack only |  |
| `dc5e883dab84246904ea82e1ed88a3cbf137bdcc819cb2264d0e715e32b4cd87.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot19 (baked) | bri-generated | own-pack only |  |
| `dc61f61b9edcd47b8d17fd0c8ab9f883bd30ca50498fd19ec1181b8943eea923.jpg` | base/data/skies/Sky_Spooky1/6.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `dc82259c14057d96c2bd8928c376e484c8617067202e18c12fcfb182480870e9.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot51 (baked) | bri-generated | own-pack only |  |
| `dc9125808816329f1746f09965ba325824501b799f8fa6309361f28bf18377ae.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot10 (baked) | bri-generated | own-pack only |  |
| `dcad7a4d63657ba267fd66a2784ca32c20f6126d1052db2a33c6ceb94b3871d2.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot60 (baked) | bri-generated | own-pack only |  |
| `dcfd819ecf602e1ecd07b8e5120f6623b6e56fb8165b3998ceacb280accc2444.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot43 (baked) | bri-generated | own-pack only |  |
| `dd882a8441f99a7e18f57e5d5e8aace6f71cbdae33daac8b5c9f91431110c869.png` | Add-Ons/Map_Halloween_Slate/6.png | no folder: Map_Halloween_Slate | base/environments-001/environments.json×2 |  |
| `ddcb6beec778e5604b282bf67362535bfada0f9c5b6b7b9ca5d1fc60249a8a75.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot93 (baked) | bri-generated | own-pack only |  |
| `de2b3763cc76daa7fff1df9da8aa75b76c332d45b3f692007505c88b4b8b394e.scene.json` | v20/add-ons/map_bedroom/bedroom.mis | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `de36c8c1b9fa551e5cdb48c3ef0d9211c4040e98c051efa6941e60adb85de06e.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot167 (baked) | bri-generated | own-pack only |  |
| `de3f276bef61ff04cd4e1cfe9704f7410fa43f95b10f7c113c3dead64e056e1f.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot79 (baked) | bri-generated | own-pack only |  |
| `de632ab0f664ed94f303e3a3f5da0818f3121284e3734f488cc840541dc36a2b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot41 (baked) | bri-generated | own-pack only |  |
| `de727da3e6bf27f65f48b53d6934ebd93c3a0d3c30f84c9f09642227ba4fea34.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot83 (baked) | bri-generated | own-pack only |  |
| `de9b2e8f716b1bc15347276ad315da264a343754090cbef53dca6c6bfa919d42.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot96 (baked) | bri-generated | own-pack only |  |
| `dea543cc31f1b6c6bb5adde5e2713972e610fa22a81299d3c84579c010afc3aa.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot125 (baked) | bri-generated | own-pack only |  |
| `ded15a6fe2322948d6f0db821dc4fa7302a9e5ac5e8e12ceaf71a35f4d243d6c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot107 (baked) | bri-generated | own-pack only |  |
| `df085818a54e9f870cbd6e320f9ec71560d1c2f98ca253ebd77f5f60e60f8bcf.jpg` | base/data/skies/Sky_Blue2/5.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `df4787e6988cb1ba1475aa831be463109bf7a4c4e3a084fad575740c99023259.jpg` | Add-Ons/Map_Skylands/4_3.jpg | no folder: Map_Skylands | base/environments-001/environments.json×1 |  |
| `df58704b1f3fa7e5626d5130be611f50f6f43621e5950686853461806bfeddcb.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot106 (baked) | bri-generated | own-pack only |  |
| `df75f7b3c78d9d2f94751e67820c8e03c9dc9ca001a5e8d966a483ef360c9314.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot196 (baked) | bri-generated | own-pack only |  |
| `df7a21b7a79c3e1d84739241d32fd012818ffa2265ded8bbf4a9fc4a85bbed01.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot86 (baked) | bri-generated | own-pack only |  |
| `df803a0e5e764b3be9f790126b48c58917719dd6eb16f272573fd4933a96710a.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot94 (baked) | bri-generated | own-pack only |  |
| `dfca613617427bc4013452c6a71a650b54458f5b50792dd6de2fc774b27df1f1.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot38 (baked) | bri-generated | own-pack only |  |
| `dfd05b3b7fff72669f94d961eb287be36a02afa24671ef934102f1d984133f7c.jpg` | base/data/skies/Sky_Blue2/1.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `e0aa1bd2bfa6b6cfc1147878df8d41092ab3f9debc6a5deba6e409d55ae4b32a.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot85 (baked) | bri-generated | own-pack only |  |
| `e0fe91dd9f1ed494b0c6fe51a29aacd69a4ad06ccf18adbe792f526b7799f721.glb` | v20/base/data/shapes/sharp_trees/trees/scrub_pines/sharp_scrubpine09.dts | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `e148809355506796a9cc1f06223dc9edbbfbc4004cd80b2acde783728624d944.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot66 (baked) | bri-generated | own-pack only |  |
| `e1ca08935750e29777f20171ec875a57da3a9127a3326ad007c419a13933066b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot82 (baked) | bri-generated | own-pack only |  |
| `e1efdd5da687e41fea1957ffa733cb3a41e7ffacf0111be4442054a61855dfd6.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot185 (baked) | bri-generated | own-pack only |  |
| `e23440d1aeaf002bde6b731d2ff2202f932850f388b079b005184a7d2dbd9947.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot32 (baked) | bri-generated | own-pack only |  |
| `e38dc46b1538e300c7bd674dbf65112752a5cd7989a5811678b70cf6424cc339.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot58 (baked) | bri-generated | own-pack only |  |
| `e3d5ada817cd81fe1db03dc19d9a18df046fe34014ac8497e7e2e04a21303111.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot40 (baked) | bri-generated | own-pack only |  |
| `e3e564d6565fcf02f2f8c47d25a1dd82a04637997b482b30d568be88f7863798.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot144 (baked) | bri-generated | own-pack only |  |
| `e4c65d9a84d343067191c3ec98ab523ec5b27a0dd64e2f921cecce0beebb87fd.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot104 (baked) | bri-generated | own-pack only |  |
| `e53ced947a9d2f64efca452b6fd820e194b3fa95c0151113b9c94a91bc1ff9f9.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot91 (baked) | bri-generated | own-pack only |  |
| `e57fbf27c9ab50f04846a2f7aa4328472797e6f431ee6e629c19c57b0e6219fa.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot19 (baked) | bri-generated | own-pack only |  |
| `e5d2d0e466a3dbda4b352cbc20025125e4947596167c35978715bec4bbeb7fbd.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot94 (baked) | bri-generated | own-pack only |  |
| `e631ba081e7ce85df497c4fcbee360d0dd33a8fb4ada393361a0f188072a5941.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot15 (baked) | bri-generated | own-pack only |  |
| `e65d57e55ff55f3d9bdca5261d57035012ec8ef442c67b7e0870cca739bcf538.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot74 (baked) | bri-generated | own-pack only |  |
| `e6f536879cd2242626be0318b61d2d991c359be2d9d86195f92e7a2f1480b8c2.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot17 (baked) | bri-generated | own-pack only |  |
| `e7a0601c6a53bd4a1d624d107450fd7e98c2c86c55e48e3c5e906e4825a104ac.jpg` | Add-Ons/Map_Kitchen/CARDBOARD; Add-Ons/Map_Kitchen/CARDBOARD.jpg | no folder: Map_Kitchen | own-pack only |  |
| `e7e0367258dce414bbb2e67211587c9f65b2bfe02ad4ee2ab9c750723cb9f8e5.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot82 (baked) | bri-generated | own-pack only |  |
| `e7f2e643c20daec4b3ce4950e31832db09f615149d7255dff5eadf420f275381.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot105 (baked) | bri-generated | own-pack only |  |
| `e83f872cc901c740184d4c7b959d1bafd44f559e1aa08877427958c2a1bec38c.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot82 (baked) | bri-generated | own-pack only |  |
| `e86a44efb92f785b44c4a334f18026d16617b989d538a550c50e9b9dd7ab2653.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot14 (baked) | bri-generated | own-pack only |  |
| `e9043d54259d04b843f98c541edfba4fe42f3d1d87ee26e9df5f39fb973996df.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot18 (baked) | bri-generated | own-pack only |  |
| `e91acdf05355390e0b02e20fb67f49351ea89df7df1a6d3638524ba8e5d9615a.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot24 (baked) | bri-generated | own-pack only |  |
| `e9329f0764c166aa7af028c8c8c3c02e0f66edc1cbca0ba4302e8a2f15cb0d80.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot71 (baked) | bri-generated | own-pack only |  |
| `e97d2f0ef4c9d5f41361ebb8b47ea2857d6f80a428ee2b9dbb17740254bf7626.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot143 (baked) | bri-generated | own-pack only |  |
| `e981f8f05bdcf722177d26e50b50194f285d00ecc49b832648ea96d5f3925f73.png` | Add-Ons/Map_Halloween_Slate/1.png | no folder: Map_Halloween_Slate | base/environments-001/environments.json×1 |  |
| `e9cc3e65157057e97829b534cfeea96a4648944971b3528bed60bb1b00752647.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot93 (baked) | bri-generated | own-pack only |  |
| `ea2f356dd78d3eb8c948adfb27020622dc27e675fa3836f96807912098ca5d4d.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot93 (baked) | bri-generated | own-pack only |  |
| `ea398e171a6e43bb163cbaace79ea611d480b2299a31dde58a958f9793d2451a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot16 (baked) | bri-generated | own-pack only |  |
| `ea8494cfb58af8a491a5fe85c1fe85c281351ebc678079a16cf1c0c42849976e.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot95 (baked) | bri-generated | own-pack only |  |
| `eb0952b7573e15d3fc6600136690ff7386dfe090c053f1807d6abb5e136d7dab.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot101 (baked) | bri-generated | own-pack only |  |
| `eb2d4a0e96fc09edd4dbdcb021ef2dac94fd25bf7aa012bac9614bcef80a2a71.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot73 (baked) | bri-generated | own-pack only |  |
| `eb6605d280febee6452cbd8838ac627a3db80dbb3f92b2c3bf9edc97d14bffa3.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot26 (baked) | bri-generated | own-pack only |  |
| `eb9336647ffd491404337a6a0c6d9f527ecd76f263bb3bb04e37cd41d2fb90d0.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot100 (baked) | bri-generated | own-pack only |  |
| `ec46ad2f04603adfee7d53a9c65cec98bc404deee10024b0dc8fcedc6ea85a06.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot109 (baked) | bri-generated | own-pack only |  |
| `ec676fa156eb45968f2ad586237f3433d6cad19ae297baf344c9c70d7c760a43.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot42 (baked) | bri-generated | own-pack only |  |
| `ec9156bc660c7a60c397c40201c19a5b7d018895e40bf77ed9e03c704df41f0a.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot72 (baked) | bri-generated | own-pack only |  |
| `ecad02b99b38e7511f5bb04384f2c88bdedf9df36b848f798cfffca8aa1569d3.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_4.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×1 |  |
| `eccc7f6ec5b6b1d89f316aec2bc757e22859ad781534d56a5826d98b6a4af7f9.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot106 (baked) | bri-generated | own-pack only |  |
| `ecfdac4910865fa07273469ebc0392219bede8946eebe41abe49671c9bfbf2d5.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot62 (baked) | bri-generated | own-pack only |  |
| `ed2dc00fd5972ac12940bf267867935f7e31d7f3d3ec3cbf29ee87d5e7aff6a5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot128 (baked) | bri-generated | own-pack only |  |
| `ed92055f0eb20201b77c07262e9107cf2938e8460cdde72c405500e8f1d732e9.jpg` | Add-Ons/Map_Bedroom/SHIRT2; Add-Ons/Map_Bedroom/SHIRT2.jpg | no folder: Map_Bedroom | own-pack only |  |
| `edad538a6c0d8c96dafb6bd68cc88a43b18a71359d6fc4da81f869edc9aff03f.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot42 (baked) | bri-generated | own-pack only |  |
| `ee6385ce3fa16969e1aa233bb85417f021235b91901319b27a76ad38eeb89b1b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot25 (baked) | bri-generated | own-pack only |  |
| `ee6b5a565540b7f040968e3203991f172d31e76d96e21155a2902642bf620782.jpg` | Add-Ons/Map_Tutorial/SAND; Add-Ons/Map_Tutorial/SAND.jpg | no folder: Map_Tutorial | own-pack only |  |
| `ee7091404a6daeaf94064b92008b03d564a2a9a72dc7a6e28e0108b24566521a.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot14 (baked) | bri-generated | own-pack only |  |
| `ef5ee7a9736dc2c4b22303a129cfa3943219e401705d4358cd7fcba60d56f329.jpg` | base/data/skies/sunset/default.jpg; Base/data/skies/sunset/default.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `eff01e5d0f98435f6cfcf4729baf1b61ab911aee5952e7b3e9bd7f074b5caddb.jpg` | Add-Ons/Map_Bedroom/TTCEMENTBLUE01; Add-Ons/Map_Kitchen/TTCEMENTBLUE01; Add-Ons/Map_Tutorial/TTCEMENTBLUE01; Add-Ons/Map_Bedroom/TTCEMENTBLUE01.jpg; Add-Ons/Map_Kitchen/TTCEMENTBLUE01.jpg; Add-Ons/Map_Tutorial/TTCEMENTBLUE01.jpg | no folder: Map_Bedroom | base/environments-001/environments.json×1 |  |
| `f00abe46fbd41a758c9648874071d1e6c93f875e53683bd47bdd6d600b73d235.jpg` | base/data/skies/sunset/sunset2.jpg; Base/data/skies/sunset/sunset2.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `f00cf80159e922171dac96d8eb16b9e298158de685ca0a37667bf380dd7fc332.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot12 (baked) | bri-generated | own-pack only |  |
| `f05394b285f2f81810e466c14d4a87ebd651bca84565b141f6536b880a931eba.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot78 (baked) | bri-generated | own-pack only |  |
| `f116930317cbf027a5957e8496f216cf73ceabca31aaecbebb7498d37c42b305.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot171 (baked) | bri-generated | own-pack only |  |
| `f148da5ae39325ff80b9df979df63ef76c87de352e96cdbce258476d4c8b35f7.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot108 (baked) | bri-generated | own-pack only |  |
| `f149d41a04e1ca87dcbb33dcfa3aadf77e8bd49e711b4e657321f695861fb7ca.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot126 (baked) | bri-generated | own-pack only |  |
| `f15840ff67edaccd5661926073902fbb11cb253f98254dd3dfb6797a211c11ac.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot115 (baked) | bri-generated | own-pack only |  |
| `f18dcd72ce2c9144b8d8db9677135ee76621efe155ab15458e3b471497cbec93.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot105 (baked) | bri-generated | own-pack only |  |
| `f1a6aded26046b19ac9ecfec7e21e1fac81cc201ee4b83e7c21218bf289e121e.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot11 (baked) | bri-generated | own-pack only |  |
| `f260f3df7550dc1c28ce784d68a27a170c33cc6e925263e0f356aca3c63b28d7.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot132 (baked) | bri-generated | own-pack only |  |
| `f28b5b978893af3ff3d92608e5205602f79313c3dc8f16390f7f7d468f143d8c.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot197 (baked) | bri-generated | own-pack only |  |
| `f29d46530dcd3b44fbb75000fed247db96bc8adb02a0f0dfc568e2d64e380907.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot146 (baked) | bri-generated | own-pack only |  |
| `f2faa70790208ca05cbfb1f352b720f0046c3db61f3c981bb8353b71323bf767.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot23 (baked) | bri-generated | own-pack only |  |
| `f33b5887217d5661454162fe3aea1308fdfed0bbf595cca6b9018e47834da339.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot178 (baked) | bri-generated | own-pack only |  |
| `f37ba9548f700c7e0abd2a23cba90540901fa537e4abc538b2d32ef8c00af00d.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot170 (baked) | bri-generated | own-pack only |  |
| `f3d0509cd90c851330b4925f7fee20d244fb184b683b68323318852718a6d18a.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot47 (baked) | bri-generated | own-pack only |  |
| `f3f9fecd0368b0b5419c018676921f54fe472c40f07543ddb58613ff0c3a1e8c.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot68 (baked) | bri-generated | own-pack only |  |
| `f406e7314d41878325a10b41731aa618dc3ccb963d87ec4e3269439f995f0ab8.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot54 (baked) | bri-generated | own-pack only |  |
| `f4d26fad690faeb91ea10806fccd0e9046504e9d74964c9a3db5c73230235412.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot31 (baked) | bri-generated | own-pack only |  |
| `f503b2f0c3265c3f7b5454e0a3a65b490e4f09096c487e6212475ae79198851c.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot75 (baked) | bri-generated | own-pack only |  |
| `f56b4c19fb0c15078dba00ad5243ad9f40bb214e3972bce6518302217aaad8b9.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot21 (baked) | bri-generated | own-pack only |  |
| `f5ce406a4584c3125c5a01abd8eb7c9094e177fc05423b639e248b402e939a4b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot79 (baked) | bri-generated | own-pack only |  |
| `f6dc7822ce01fca0eacd12612df4a5bbef3c18881d72f584b2efbcbc5732e68e.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot56 (baked) | bri-generated | own-pack only |  |
| `f731af9d80f9fd581f6ffa03946af5854a9840f89a9868f3714be2f84d038429.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot13 (baked) | bri-generated | own-pack only |  |
| `f75c430711a901c77381a83d5e0aa2a480cd854c3bda0d1a5a0d088c83bc7153.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot20 (baked) | bri-generated | own-pack only |  |
| `f770d5fbedd9f8a4b6dfd09153ebe6acc2b33583bf856b5926da9e4d4782620e.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot99 (baked) | bri-generated | own-pack only |  |
| `f7e76ba804ee47018112a0d34c82a8684c026c5cbf58aae81576fefbfe35795f.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot41 (baked) | bri-generated | own-pack only |  |
| `f83e6e6557e6aab338e05435e697a5911faf0b9cac08f4a069c9bc51cedb274b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot152 (baked) | bri-generated | own-pack only |  |
| `f86299744978173f1a04fac31682a6c42c123c1d151d0a665335f39f15a1e525.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot2 (baked) | bri-generated | own-pack only |  |
| `f893d4307d36b86d6060a8fca762eff70c55a0d41cdf85f555cda63f237ed744.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot11 (baked) | bri-generated | own-pack only |  |
| `f896326e737d40be2af5c00a918bcbbbdb9fa04d274ff284dd668bd42ce099a2.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot74 (baked) | bri-generated | own-pack only |  |
| `f8de10cde26327790a7d535d2686c3bdbe5d665329e19745be15972f207aa54e.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot95 (baked) | bri-generated | own-pack only |  |
| `f8f1f3fc9975c789954a42df1715880d06f8d9a5d5fb482a2c94eea23fd50bff.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot47 (baked) | bri-generated | own-pack only |  |
| `f8f390c61295f44443a9f90c6e7a712fc6005675604e48448b526e833c466268.jpg` | Add-Ons/Map_Tutorial/SECRET3; Add-Ons/Map_Tutorial/SECRET3.jpg | no folder: Map_Tutorial | own-pack only |  |
| `f914cec6bfeaa00e1bc3e093feed62e1860024f869ea9fb32d3097f18cc0c84d.jpg` | base/data/skies/sky_spooky3/7.jpg | v20-vanilla | base/environments-001/environments.json×2 |  |
| `f9a86382cfd13bb902c9017b78e326c5dc442988eddce6b575dfde6625c0dbde.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot79 (baked) | bri-generated | own-pack only |  |
| `f9d85602853545a76a46f4424f039c2456036b170e4d35b297d5e3dc8d5104ce.jpg` | base/data/skies/Sky_Spooky1/4.jpg | v20-vanilla | base/environments-001/environments.json×1 |  |
| `fa3767436e22dfeb77f08bdb8a4b746af37a4e0e69500e9225fc47b44a606b70.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot30 (baked) | bri-generated | own-pack only |  |
| `fa412715a1997e708fcd4bd46216fa7e4d88fd215d642eccc9432fa9406f4add.png` | v20/add-ons/map_tutorial/tutorial.mis/interiors node8 slot53 (baked) | bri-generated | own-pack only |  |
| `fa96bbe1946bee63e0ec72a1b8010e9a336bc2f51ddbd0d1421c9a985fcf213e.terrain.json` | v20/add-ons/map_bedroomdark/bedroomdark.ter | v20-derived | base/maps-pass-008/manifest.json×1 |  |
| `fb185314b7eecdc6af9adff586a0a5363bf6cb5763d60f447a38c296bbceebc5.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot20 (baked) | bri-generated | own-pack only |  |
| `fb6796c2e3922cb2da0fb293b7cc8ecf656fde08f2cb3c3a8e55af0e0ff73495.png` | v20/add-ons/map_bedroom/bedroom.mis/interiors node8 slot63 (baked) | bri-generated | own-pack only |  |
| `fbda642929e10c0b8efab7a9cfbba94e77958f1f32bbcc45ebc333d76536c601.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot69 (baked) | bri-generated | own-pack only |  |
| `fbecb75e7aeb1ee90232f64804f9404d81734762f4679f43d6b622d9a2580ca4.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot34 (baked) | bri-generated | own-pack only |  |
| `fc33b0855d54d1c139cd4ec3fa73a39332b01ac7f4cbdae46c8f7243e9d96508.jpg` | Add-Ons/Map_Slate_Desert/cloudy02_2.jpg | no folder: Map_Slate_Desert | base/environments-001/environments.json×1 |  |
| `fc455c2981531b1cf42d4d240aeb0ea17f684017630926588af6c9262d89b6da.png` | base/data/shapes/environment/black; base/data/shapes/environment/black.png | v20-vanilla | own-pack only |  |
| `fc68d70875e4ebf339cb182e78e50a8807b2006393f8aed583237697bc7d18ce.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot148 (baked) | bri-generated | own-pack only |  |
| `fc739419c6c1a9038d6a28b63a8f289498db1c64906da98eaadbd4d5d4275236.png` | v20/add-ons/map_bedroomdark/bedroomdark.mis/interiors node8 slot39 (baked) | bri-generated | own-pack only |  |
| `fc83df594af1f44f74beb99c6dd3b49b8a0b34f58fe4d1438261a2e1b77076cf.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot178 (baked) | bri-generated | own-pack only |  |
| `fcce173c4bf4c7c3f86c7e47c35b55eae34006ae834876eb5dcdb01c5c208f18.jpg` | Add-Ons/Map_Skylands/4_1.jpg | no folder: Map_Skylands | base/environments-001/environments.json×1 |  |
| `fd4c94f65762afa85f4c587a160920d1aa529a62d1e30b23cd027609383c870b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot40 (baked) | bri-generated | own-pack only |  |
| `fde30cee6fd32116fa715e770aa079800452671a96d564cc290c35a1f1b36958.png` | Add-Ons/Map_Slate_Storm_Revised/clouds2.png | no folder: Map_Slate_Storm_Revised | base/environments-001/environments.json×1 |  |
| `fde4dad6518901bb4ab4e0d5b78edc96e3c5b5008a547de3cb7afcf5a88ce874.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot46 (baked) | bri-generated | own-pack only |  |
| `fdf042bac751be029a49ad0a2b16cf965d63879f5fb0f4b9bd91ecdcdf23c739.png` | v20/add-ons/map_kitchen/kitchen.mis/terrain node5 (baked) | bri-generated | own-pack only |  |
| `fe834998a151f6a4eb9f7fd1c692c9b9a439ab9ae95f2a7fa8f27e5dcc21509b.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot135 (baked) | bri-generated | own-pack only |  |
| `febc1f14075ebf6863d807a9bd98f2557e2b4b3f876802af7b8a5fb00dee73ff.png` | v20/add-ons/map_kitchen/kitchen.mis/interiors node11 slot191 (baked) | bri-generated | own-pack only |  |
| `ffc00abe97ce8f54702c70d90fe8b7101b8485bff847fbb63a64f3adaf7885e7.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot86 (baked) | bri-generated | own-pack only |  |
| `ffcb38ec65d2f40faf410f3a35452002bd1fd3e134459dd5e0da6dc01349e214.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot76 (baked) | bri-generated | own-pack only |  |
| `ffeae324ed349aeba10a82c4a17e41ced5da822cd22e03d1aabf1236cd608a31.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot51 (baked) | bri-generated | own-pack only |  |
| `fff244f7147407917887145470498979f1781f6d24087321534f52b5367b596b.png` | v20/add-ons/map_kitchendark/kitchendark.mis/interiors node11 slot73 (baked) | bri-generated | own-pack only |  |
| `lighting-parameters.json` | — | bri-native | — |  |
| `lighting-volume-v20~2fadd-ons~2fmap_bedroomdark~2fbedroomdark~2emis.bin` | — | v20-derived | — |  |
| `lighting-volume-v20~2fadd-ons~2fmap_bedroom~2fbedroom~2emis.bin` | — | v20-derived | — |  |
| `lighting-volume-v20~2fadd-ons~2fmap_kitchendark~2fkitchendark~2emis.bin` | — | v20-derived | — |  |
| `lighting-volume-v20~2fadd-ons~2fmap_kitchen~2fkitchen~2emis.bin` | — | v20-derived | — |  |
| `lighting-volume-v20~2fadd-ons~2fmap_tutorial~2ftutorial~2emis.bin` | — | v20-derived | — |  |

</details>

<details><summary>`maps-pass-008` — 720 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `02362d55c8129a56b13d8d0ac88d6d964508d8f4d29bb307a3db432b6420fbf7.clips.json` | Add-Ons/Vehicle_Horse/h_look.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/02362d55c8129a56b13d8d0ac88d6d964508d8f4d29bb307a3db432b6420fbf7.clips.json |
| `02362d55c8129a56b13d8d0ac88d6d964508d8f4d29bb307a3db432b6420fbf7.source.json` | Add-Ons/Vehicle_Horse/h_look.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `02d53afd8fbc78c775acc8af8b605f142d95a69c77b32977329b6efda9f1494c.brick.json` | Add-Ons/Brick_Halloween/pumpkin_base.blb | family: Brick_Halloween | base/stock-catalog-004/catalog-audit.json×1 |  |
| `02d53afd8fbc78c775acc8af8b605f142d95a69c77b32977329b6efda9f1494c.source.json` | Add-Ons/Brick_Halloween/pumpkin_base.blb (sidecar source.json) | family: Brick_Halloween | — |  |
| `0421b703751af87864ebfff36d9dd5f266a11b3f5ffc0d20e84a9ca3aa354d25.glb` | base/data/shapes/bricks/2x2x2cone.dts | v20-vanilla | own-pack only |  |
| `0421b703751af87864ebfff36d9dd5f266a11b3f5ffc0d20e84a9ca3aa354d25.source.json` | base/data/shapes/bricks/2x2x2cone.dts (sidecar source.json) | v20-vanilla | — |  |
| `0436bc0f81f7fdcf927ac1ce09c32de217daac834a3da4e850f8befe183bfc81.brick.json` | base/data/bricks/bricks/12x24.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `0436bc0f81f7fdcf927ac1ce09c32de217daac834a3da4e850f8befe183bfc81.source.json` | base/data/bricks/bricks/12x24.blb (sidecar source.json) | v20-vanilla | — |  |
| `0469faaa0bbdc8673e28c64ad894675d150fc8a164ff110aaa1cbca30621cd9f.glb` | Add-Ons/Map_Tutorial/targetM.dts | no folder: Map_Tutorial | own-pack only |  |
| `0469faaa0bbdc8673e28c64ad894675d150fc8a164ff110aaa1cbca30621cd9f.source.json` | Add-Ons/Map_Tutorial/targetM.dts (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `04f407a1dba6e928dd310f5a96166af408f77d0e3328ac988913b1c4813d544f.glb` | Add-Ons/Projectile_Pinball/pinballprojectile.dts | family: Projectile_Pinball | own-pack only |  |
| `04f407a1dba6e928dd310f5a96166af408f77d0e3328ac988913b1c4813d544f.source.json` | Add-Ons/Projectile_Pinball/pinballprojectile.dts (sidecar source.json) | family: Projectile_Pinball | — |  |
| `060a6006b092fe7633fdf9ddafc18da7bd278ddc57aafce35af97895a95fdc42.brick.json` | Add-Ons/Brick_Large_Cubes/8x River.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `060a6006b092fe7633fdf9ddafc18da7bd278ddc57aafce35af97895a95fdc42.source.json` | Add-Ons/Brick_Large_Cubes/8x River.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `0657b1d1862566f62ac3401c1bbf6bdfc867e4531bcec0616107e1b98544bd98.brick.json` | base/data/bricks/ramps/2x2crestHigh.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `0657b1d1862566f62ac3401c1bbf6bdfc867e4531bcec0616107e1b98544bd98.source.json` | base/data/bricks/ramps/2x2crestHigh.blb (sidecar source.json) | v20-vanilla | — |  |
| `083b8899e1a5f19e552fdc613e13037d82a9702456c4f19b3580bb4d0394e9a5.glb` | base/data/shapes/bricks/1x1fround.dts | v20-vanilla | own-pack only |  |
| `083b8899e1a5f19e552fdc613e13037d82a9702456c4f19b3580bb4d0394e9a5.source.json` | base/data/shapes/bricks/1x1fround.dts (sidecar source.json) | v20-vanilla | — |  |
| `08b7a7751b13da58ab79dff96b29ff97acfd995b7c3703d11b05fb3a2852b792.brick.json` | base/data/bricks/ramps/2x2x5ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `08b7a7751b13da58ab79dff96b29ff97acfd995b7c3703d11b05fb3a2852b792.source.json` | base/data/bricks/ramps/2x2x5ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `091bcfcb33755cabff040d78499450483a88e72fc6ea8fd08af21e356198b23a.glb` | base/data/shapes/bricks/1x2cresthigh.dts | v20-vanilla | own-pack only |  |
| `091bcfcb33755cabff040d78499450483a88e72fc6ea8fd08af21e356198b23a.source.json` | base/data/shapes/bricks/1x2cresthigh.dts (sidecar source.json) | v20-vanilla | — |  |
| `09f50bddad763090cb6f086dd61b4d5159de8c35d777995905eb8f3b37dbf743.glb` | base/data/shapes/bricks/1x3ramp.dts | v20-vanilla | own-pack only |  |
| `09f50bddad763090cb6f086dd61b4d5159de8c35d777995905eb8f3b37dbf743.source.json` | base/data/shapes/bricks/1x3ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `09f9edd3699fcf42088d4835dff34a59860cb8a951cf6c0406ad774ec5106de4.glb` | Add-Ons/Item_Skis/deathvehicle.dts | family: Item_Skis | own-pack only | item_skis/assets/models/09f9edd3699fcf42088d4835dff34a59860cb8a951cf6c0406ad774ec5106de4.glb |
| `09f9edd3699fcf42088d4835dff34a59860cb8a951cf6c0406ad774ec5106de4.source.json` | Add-Ons/Item_Skis/deathvehicle.dts (sidecar source.json) | family: Item_Skis | — |  |
| `0b0acca7ce801800126e80fc57f129828465238243d4c0e5b88aceab44dd97cc.brick.json` | base/data/bricks/ramps/4x3ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `0b0acca7ce801800126e80fc57f129828465238243d4c0e5b88aceab44dd97cc.source.json` | base/data/bricks/ramps/4x3ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `0cef9a00a10838b796182e5c0c96366377143f10b351e599e81db248925ac5e5.brick.json` | base/data/bricks/ramps/2x2x3rampUpCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `0cef9a00a10838b796182e5c0c96366377143f10b351e599e81db248925ac5e5.source.json` | base/data/bricks/ramps/2x2x3rampUpCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `0cf1da59d83b61914900ab2bab43a08dd7d7f56f354a6688cbb2478bac1bed33.glb` | Add-Ons/Vehicle_Ball/ball.dts | family: Vehicle_Ball | own-pack only | vehicle_ball/assets/models/0cf1da59d83b61914900ab2bab43a08dd7d7f56f354a6688cbb2478bac1bed33.glb |
| `0cf1da59d83b61914900ab2bab43a08dd7d7f56f354a6688cbb2478bac1bed33.source.json` | Add-Ons/Vehicle_Ball/ball.dts (sidecar source.json) | family: Vehicle_Ball | — |  |
| `0dd869de91fafc9d5d044e924f2d502a483e2d193c610f17e64a1df45dc7a0c7.scene.json` | Add-Ons/Map_Slate_Storm_Revised/slateStormRevised.mis | no folder: Map_Slate_Storm_Revised | base/map-bundle-017/bundle.json×1, base/weather-pack-002/weather.json×1 |  |
| `0dd869de91fafc9d5d044e924f2d502a483e2d193c610f17e64a1df45dc7a0c7.source.json` | Add-Ons/Map_Slate_Storm_Revised/slateStormRevised.mis (sidecar source.json) | no folder: Map_Slate_Storm_Revised | — |  |
| `0ea2b064d04c6b4c9f17bdfed76f450eb1794e5f132f2920a0dd9fdac6599c8e.glb` | base/data/shapes/bricks/1x2crestlowend.dts | v20-vanilla | own-pack only |  |
| `0ea2b064d04c6b4c9f17bdfed76f450eb1794e5f132f2920a0dd9fdac6599c8e.source.json` | base/data/shapes/bricks/1x2crestlowend.dts (sidecar source.json) | v20-vanilla | — |  |
| `0ee91f3232b9a5e550c923dc3b107b34373063dd5dda8e2dad68b263010ba7a6.brick.json` | base/data/bricks/bricks/2x8.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `0ee91f3232b9a5e550c923dc3b107b34373063dd5dda8e2dad68b263010ba7a6.source.json` | base/data/bricks/bricks/2x8.blb (sidecar source.json) | v20-vanilla | — |  |
| `0f42ff351f4cbad73051619d916aed8a7a9aa38ccfd833c3380337192b90b9f1.brick.json` | base/data/bricks/bricks/1x3.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `0f42ff351f4cbad73051619d916aed8a7a9aa38ccfd833c3380337192b90b9f1.source.json` | base/data/bricks/bricks/1x3.blb (sidecar source.json) | v20-vanilla | — |  |
| `102e7e6839fff358bb93515d682ff907af6cd73468f7f8b095764b2704a48a73.brick.json` | base/data/bricks/flats/4x6F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `102e7e6839fff358bb93515d682ff907af6cd73468f7f8b095764b2704a48a73.source.json` | base/data/bricks/flats/4x6F.blb (sidecar source.json) | v20-vanilla | — |  |
| `10fb7386352f231332c1e94ca5680206bb18b3f50d61f8fc48fbd154f54b41d7.brick.json` | base/data/bricks/baseplates/32x32F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `10fb7386352f231332c1e94ca5680206bb18b3f50d61f8fc48fbd154f54b41d7.source.json` | base/data/bricks/baseplates/32x32F.blb (sidecar source.json) | v20-vanilla | — |  |
| `116d1ca8dd494375ca92900f83a244bd3c4adcfea8b00714edc011d27a00cab2.glb` | Add-Ons/Weapon_Bow/bow.dts | family: Weapon_Bow | own-pack only |  |
| `116d1ca8dd494375ca92900f83a244bd3c4adcfea8b00714edc011d27a00cab2.source.json` | Add-Ons/Weapon_Bow/bow.dts (sidecar source.json) | family: Weapon_Bow | — |  |
| `12297a2e510e03169341675befe6bcd1d28e13c701add11b458d54a530c9d6cd.glb` | base/data/shapes/bricks/2x2x5rampup.dts | v20-vanilla | own-pack only |  |
| `12297a2e510e03169341675befe6bcd1d28e13c701add11b458d54a530c9d6cd.source.json` | base/data/shapes/bricks/2x2x5rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `125b1601850fa261f5bed58c60758626d3eb68e315cf62651763cfaf33cb78fa.brick.json` | base/data/bricks/ramps/2x2x5rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `125b1601850fa261f5bed58c60758626d3eb68e315cf62651763cfaf33cb78fa.source.json` | base/data/bricks/ramps/2x2x5rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `13957afcbfeaf4bb7a7ab8c1dc20dca238cc45b25de28759346b24cbcb2b1c76.brick.json` | base/data/bricks/bricks/2x3.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `13957afcbfeaf4bb7a7ab8c1dc20dca238cc45b25de28759346b24cbcb2b1c76.source.json` | base/data/bricks/bricks/2x3.blb (sidecar source.json) | v20-vanilla | — |  |
| `13fb9cecb4ab4c789e2d06ea0034239227860b1d9eaaa780dc48d0dfa8afcd2d.clips.json` | base/data/shapes/player/m_activate.dsq | v20-vanilla | own-pack only |  |
| `13fb9cecb4ab4c789e2d06ea0034239227860b1d9eaaa780dc48d0dfa8afcd2d.source.json` | base/data/shapes/player/m_activate.dsq (sidecar source.json) | v20-vanilla | — |  |
| `148a297832b7a5755849fc7285306b0ec6c0d3e85474eca1e44056c467cd839e.clips.json` | base/data/shapes/player/m_shiftdown.dsq | v20-vanilla | own-pack only |  |
| `148a297832b7a5755849fc7285306b0ec6c0d3e85474eca1e44056c467cd839e.source.json` | base/data/shapes/player/m_shiftdown.dsq (sidecar source.json) | v20-vanilla | — |  |
| `15560c2aadee77093866b04ff56f2ddc0e94d3a42d766fae53c10038d24f1e70.source.json` | Add-Ons/Map_KitchenDark/kitchenDark.ter (sidecar source.json) | no folder: Map_KitchenDark | — |  |
| `15560c2aadee77093866b04ff56f2ddc0e94d3a42d766fae53c10038d24f1e70.terrain.json` | Add-Ons/Map_KitchenDark/kitchenDark.ter | no folder: Map_KitchenDark | base/map-bundle-017/bundle.json×1 |  |
| `159ba6012c1990589ec925fc4b4b35fd8c025b373e08db342960b78a23dff617.brick.json` | base/data/bricks/ramps/1x2crestLowEnd.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `159ba6012c1990589ec925fc4b4b35fd8c025b373e08db342960b78a23dff617.source.json` | base/data/bricks/ramps/1x2crestLowEnd.blb (sidecar source.json) | v20-vanilla | — |  |
| `15b7cd5b558d78e07678f928a8fad5e5b9e5b3f2f2941543de558b0deaa1baee.brick.json` | base/data/bricks/bricks/4x8.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `15b7cd5b558d78e07678f928a8fad5e5b9e5b3f2f2941543de558b0deaa1baee.source.json` | base/data/bricks/bricks/4x8.blb (sidecar source.json) | v20-vanilla | — |  |
| `15e2f12bab84ebcfb1388f592afc47ebdac3965e170b4b8d6c9aeeeac381ba8a.glb` | Add-Ons/Weapon_Sword/sword.dts | family: Weapon_Sword | own-pack only |  |
| `15e2f12bab84ebcfb1388f592afc47ebdac3965e170b4b8d6c9aeeeac381ba8a.source.json` | Add-Ons/Weapon_Sword/sword.dts (sidecar source.json) | family: Weapon_Sword | — |  |
| `16a6aafea177f68a5901cce4ce6ed9b31d731c6c12cd61028acc83e190584627.glb` | base/data/shapes/environment/lcdcolon.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `16a6aafea177f68a5901cce4ce6ed9b31d731c6c12cd61028acc83e190584627.source.json` | base/data/shapes/environment/lcdcolon.dts (sidecar source.json) | v20-vanilla | — |  |
| `16e303998ac1f3c991ce8615933d1f760f3c9c9ae82ababf5d9259d5b3379b3f.brick.json` | base/data/bricks/bricks/1x3x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `16e303998ac1f3c991ce8615933d1f760f3c9c9ae82ababf5d9259d5b3379b3f.source.json` | base/data/bricks/bricks/1x3x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `177c7c0c20c8a02edceeb9361a852de9b1849e639dc73fae9cce5e54128f3fdb.glb` | base/data/shapes/environment/lcd.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `177c7c0c20c8a02edceeb9361a852de9b1849e639dc73fae9cce5e54128f3fdb.source.json` | base/data/shapes/environment/lcd.dts (sidecar source.json) | v20-vanilla | — |  |
| `181beb79abaac097c0f0d7b5af9b7bbbc642f0abed72efd47001010b94b3ba4f.clips.json` | Add-Ons/Vehicle_Horse/h_side.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/181beb79abaac097c0f0d7b5af9b7bbbc642f0abed72efd47001010b94b3ba4f.clips.json |
| `181beb79abaac097c0f0d7b5af9b7bbbc642f0abed72efd47001010b94b3ba4f.source.json` | Add-Ons/Vehicle_Horse/h_side.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `18900c90713ac0be5cb161ed89f0e9e0f55f13bb91c5f51b046c1263abcf5241.brick.json` | base/data/bricks/flats/1x6F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `18900c90713ac0be5cb161ed89f0e9e0f55f13bb91c5f51b046c1263abcf5241.source.json` | base/data/bricks/flats/1x6F.blb (sidecar source.json) | v20-vanilla | — |  |
| `19f8df3cb8a13ec334d7eb82b615115c0598d46f197e350ef715e7ae740dff15.brick.json` | base/data/bricks/special/2x2x5girder.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `19f8df3cb8a13ec334d7eb82b615115c0598d46f197e350ef715e7ae740dff15.source.json` | base/data/bricks/special/2x2x5girder.blb (sidecar source.json) | v20-vanilla | — |  |
| `1bf51001898e35dc9c931195c3c265f460f8917d5c62452987881f7e397b857b.glb` | base/data/shapes/bricks/2x2crestlow.dts | v20-vanilla | own-pack only |  |
| `1bf51001898e35dc9c931195c3c265f460f8917d5c62452987881f7e397b857b.source.json` | base/data/shapes/bricks/2x2crestlow.dts (sidecar source.json) | v20-vanilla | — |  |
| `1c4f13cd4acc393e8e8f0e4fea54b11467aa63527054f109fa0422c9b5c05460.brick.json` | base/data/bricks/flats/6x16F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `1c4f13cd4acc393e8e8f0e4fea54b11467aa63527054f109fa0422c9b5c05460.source.json` | base/data/bricks/flats/6x16F.blb (sidecar source.json) | v20-vanilla | — |  |
| `1e0bc51a182fffd948ce73ac71f047c36626f739454229e83339d10b34547c0a.brick.json` | base/data/bricks/bricks/2x2.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `1e0bc51a182fffd948ce73ac71f047c36626f739454229e83339d10b34547c0a.source.json` | base/data/bricks/bricks/2x2.blb (sidecar source.json) | v20-vanilla | — |  |
| `1f8f65720856096e54993b6916184263609457f798a6b29c2e9e910b2632cc66.glb` | Add-Ons/Item_Skis/emptywheel.dts | family: Item_Skis | own-pack only | item_skis/assets/models/1f8f65720856096e54993b6916184263609457f798a6b29c2e9e910b2632cc66.glb |
| `1f8f65720856096e54993b6916184263609457f798a6b29c2e9e910b2632cc66.source.json` | Add-Ons/Item_Skis/emptywheel.dts (sidecar source.json) | family: Item_Skis | — |  |
| `1ffd65d8299f4985ade45d33393679c489ad2455b4a3c1f3881f698877760119.glb` | Add-Ons/Item_Skis/skivehicle.dts | family: Item_Skis | own-pack only | item_skis/assets/models/1ffd65d8299f4985ade45d33393679c489ad2455b4a3c1f3881f698877760119.glb |
| `1ffd65d8299f4985ade45d33393679c489ad2455b4a3c1f3881f698877760119.source.json` | Add-Ons/Item_Skis/skivehicle.dts (sidecar source.json) | family: Item_Skis | — |  |
| `2221292295ee97ad840e476a4481a5c63861bafb2caee350eb26256df13b9260.glb` | base/data/shapes/Sharp_Trees/Trees/Palm/Sharp_Palm04.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `2221292295ee97ad840e476a4481a5c63861bafb2caee350eb26256df13b9260.source.json` | base/data/shapes/Sharp_Trees/Trees/Palm/Sharp_Palm04.dts (sidecar source.json) | v20-vanilla | — |  |
| `224e47508bdfed70e84041bae9fe284d7b126b9695c92d68b3a22019471a4097.brick.json` | base/data/bricks/ramps/1x2x3rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `224e47508bdfed70e84041bae9fe284d7b126b9695c92d68b3a22019471a4097.source.json` | base/data/bricks/ramps/1x2x3rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `22c7473375bf5cd0fc5920ea72ba5a85eb93bb4b8c5ea2c64d924d9212388b5b.glb` | base/data/shapes/bricks/4x2crestlow.dts | v20-vanilla | own-pack only |  |
| `22c7473375bf5cd0fc5920ea72ba5a85eb93bb4b8c5ea2c64d924d9212388b5b.source.json` | base/data/shapes/bricks/4x2crestlow.dts (sidecar source.json) | v20-vanilla | — |  |
| `24b8184725ecc6a1d74822c4a361e714043ff8ac66aaf16223d3ef7161aacff4.clips.json` | base/data/shapes/player/m_spearready.dsq | v20-vanilla | own-pack only |  |
| `24b8184725ecc6a1d74822c4a361e714043ff8ac66aaf16223d3ef7161aacff4.source.json` | base/data/shapes/player/m_spearready.dsq (sidecar source.json) | v20-vanilla | — |  |
| `2559ce2072fd0b5f4583f6365114293fa161806d5afa7db4b8e4b74187dfdf53.brick.json` | base/data/bricks/bricks/2x4.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `2559ce2072fd0b5f4583f6365114293fa161806d5afa7db4b8e4b74187dfdf53.source.json` | base/data/bricks/bricks/2x4.blb (sidecar source.json) | v20-vanilla | — |  |
| `269c2e385002e90b76263f46b600b310d52fcc2cb0da37b37b6f2ab687c08b09.brick.json` | base/data/bricks/bricks/1x1.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `269c2e385002e90b76263f46b600b310d52fcc2cb0da37b37b6f2ab687c08b09.source.json` | base/data/bricks/bricks/1x1.blb (sidecar source.json) | v20-vanilla | — |  |
| `2841d4fe6311d52d86a8c6643e9024a7cbf89c7279c1466c4d1096e33c3f247d.clips.json` | base/data/shapes/player/m_shiftaway.dsq | v20-vanilla | own-pack only |  |
| `2841d4fe6311d52d86a8c6643e9024a7cbf89c7279c1466c4d1096e33c3f247d.source.json` | base/data/shapes/player/m_shiftaway.dsq (sidecar source.json) | v20-vanilla | — |  |
| `29ca06c9c060e68d481609bee3d57fd94a1c38d21cf4798f3dca230fdd6f2704.brick.json` | base/data/bricks/special/4x1x2Fence.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `29ca06c9c060e68d481609bee3d57fd94a1c38d21cf4798f3dca230fdd6f2704.source.json` | base/data/bricks/special/4x1x2Fence.blb (sidecar source.json) | v20-vanilla | — |  |
| `2ae682701af76a4ab7f0f990a64109a15aa7337691819d9b1ade7e5c24200e82.scene.json` | Add-Ons/Map_Destruct/destruct.mis | no folder: Map_Destruct | base/map-bundle-017/bundle.json×1 |  |
| `2ae682701af76a4ab7f0f990a64109a15aa7337691819d9b1ade7e5c24200e82.source.json` | Add-Ons/Map_Destruct/destruct.mis (sidecar source.json) | no folder: Map_Destruct | — |  |
| `2b15acbb7e13a4b6d42c6242a9b7190efa137ff2754a0aa5927a078d6ddd8387.brick.json` | base/data/bricks/special/spawnPoint.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `2b15acbb7e13a4b6d42c6242a9b7190efa137ff2754a0aa5927a078d6ddd8387.source.json` | base/data/bricks/special/spawnPoint.blb (sidecar source.json) | v20-vanilla | — |  |
| `2bfb4b59ace422f473542176e3dbf050f42d2f84e3a88dd3ed381fa31ef052b3.brick.json` | base/data/bricks/flats/1x2FPrint.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `2bfb4b59ace422f473542176e3dbf050f42d2f84e3a88dd3ed381fa31ef052b3.source.json` | base/data/bricks/flats/1x2FPrint.blb (sidecar source.json) | v20-vanilla | — |  |
| `2c18decc591b2e486cda7ea90eab4197bd7ae120ece47604bb3e05a6bb7e64df.glb` | base/data/shapes/bricks/2x2x3ramp.dts | v20-vanilla | own-pack only |  |
| `2c18decc591b2e486cda7ea90eab4197bd7ae120ece47604bb3e05a6bb7e64df.source.json` | base/data/shapes/bricks/2x2x3ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `2c69e09361aba1872c2550d8cdea9b1767bf6f2fc830dac512c64d0fcd81645e.brick.json` | base/data/bricks/flats/8x16F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `2c69e09361aba1872c2550d8cdea9b1767bf6f2fc830dac512c64d0fcd81645e.source.json` | base/data/bricks/flats/8x16F.blb (sidecar source.json) | v20-vanilla | — |  |
| `2d412ba4574fac7fc8098fbb82ad4ec89ab198adf980f0a74e246e8f0f77c9a5.glb` | Add-Ons/Vehicle_Horse/horse.dts | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/2d412ba4574fac7fc8098fbb82ad4ec89ab198adf980f0a74e246e8f0f77c9a5.glb |
| `2d412ba4574fac7fc8098fbb82ad4ec89ab198adf980f0a74e246e8f0f77c9a5.source.json` | Add-Ons/Vehicle_Horse/horse.dts (sidecar source.json) | family: Vehicle_Horse | — |  |
| `2ebea91870aed147b6135a15566323a98eaa0dc4e81c8071d07c9057c9bbd6d0.brick.json` | Add-Ons/Brick_Christmas_Tree/christmasTree.blb | family: Brick_Christmas_Tree | own-pack only |  |
| `2ebea91870aed147b6135a15566323a98eaa0dc4e81c8071d07c9057c9bbd6d0.source.json` | Add-Ons/Brick_Christmas_Tree/christmasTree.blb (sidecar source.json) | family: Brick_Christmas_Tree | — |  |
| `2f43ed06fd63d3fe7dbad286b970ce4055b2a42b7a11c1d62e7c5558ededef54.brick.json` | base/data/bricks/bricks/8x8.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `2f43ed06fd63d3fe7dbad286b970ce4055b2a42b7a11c1d62e7c5558ededef54.source.json` | base/data/bricks/bricks/8x8.blb (sidecar source.json) | v20-vanilla | — |  |
| `301b4ce41be5238efc9323d9c810c7c23ba73801f69fa5b181da234bc096d204.brick.json` | Add-Ons/Brick_Halloween/pumpkin_scared.blb | family: Brick_Halloween | base/stock-catalog-004/catalog-audit.json×1 |  |
| `301b4ce41be5238efc9323d9c810c7c23ba73801f69fa5b181da234bc096d204.source.json` | Add-Ons/Brick_Halloween/pumpkin_scared.blb (sidecar source.json) | family: Brick_Halloween | — |  |
| `311dc4e6971cd82fdf490f6aafc4a0af0c4ff8d2e4afc723eba01698b3d34e0a.brick.json` | base/data/bricks/rounds/2x2x2cone.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `311dc4e6971cd82fdf490f6aafc4a0af0c4ff8d2e4afc723eba01698b3d34e0a.source.json` | base/data/bricks/rounds/2x2x2cone.blb (sidecar source.json) | v20-vanilla | — |  |
| `31d9e61b921c79f17f8d62acd2bf6084e67ef40c54e915abfa1eb77579593ffc.brick.json` | base/data/bricks/ramps/2x2crestHighCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `31d9e61b921c79f17f8d62acd2bf6084e67ef40c54e915abfa1eb77579593ffc.source.json` | base/data/bricks/ramps/2x2crestHighCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `338d4310612e666f2737ea4283cdbe287371749a3dfbf9f43dcf89b15db9a1a0.brick.json` | Add-Ons/Brick_Treasure_Chest/chestOpen.blb | family: brick_treasure_chest | base/stock-catalog-004/catalog-audit.json×1 |  |
| `338d4310612e666f2737ea4283cdbe287371749a3dfbf9f43dcf89b15db9a1a0.source.json` | Add-Ons/Brick_Treasure_Chest/chestOpen.blb (sidecar source.json) | family: brick_treasure_chest | — |  |
| `344da6151a4f3e93ef7bc3643e006d23c468da99a535b0e2cbae3e8771142fb7.clips.json` | base/data/shapes/player/m_boot.dsq | v20-vanilla | own-pack only |  |
| `344da6151a4f3e93ef7bc3643e006d23c468da99a535b0e2cbae3e8771142fb7.source.json` | base/data/shapes/player/m_boot.dsq (sidecar source.json) | v20-vanilla | — |  |
| `34b1b2f777750302d931cf7f55e6c6f73223f5ce3f2a3be5a561eb5cb6826478.glb` | Add-Ons/Vehicle_Jeep/jeepwreckage.dts | family: Vehicle_Jeep | own-pack only | vehicle_jeep/assets/models/34b1b2f777750302d931cf7f55e6c6f73223f5ce3f2a3be5a561eb5cb6826478.glb |
| `34b1b2f777750302d931cf7f55e6c6f73223f5ce3f2a3be5a561eb5cb6826478.source.json` | Add-Ons/Vehicle_Jeep/jeepwreckage.dts (sidecar source.json) | family: Vehicle_Jeep | — |  |
| `34d3b6f2e43094fe65f10d0351ec8549334b8ff9dd1b22e29d2c20a198d88fc8.glb` | base/data/shapes/bricks/3x3rampcorner.dts | v20-vanilla | own-pack only |  |
| `34d3b6f2e43094fe65f10d0351ec8549334b8ff9dd1b22e29d2c20a198d88fc8.source.json` | base/data/shapes/bricks/3x3rampcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `35d71857a49c072e365652c63a905669b9c7df6fb64815b94d4649a7b4b1f0bd.scene.json` | Add-Ons/Map_BedroomDark/bedroomDark.mis | no folder: Map_BedroomDark | base/map-bundle-017/bundle.json×1 |  |
| `35d71857a49c072e365652c63a905669b9c7df6fb64815b94d4649a7b4b1f0bd.source.json` | Add-Ons/Map_BedroomDark/bedroomDark.mis (sidecar source.json) | no folder: Map_BedroomDark | — |  |
| `367c24957a20722ccd68f73cb0752f1a047af90ea425ec022c4a8402167fb24d.clips.json` | base/data/shapes/player/m_spearthrow.dsq | v20-vanilla | own-pack only |  |
| `367c24957a20722ccd68f73cb0752f1a047af90ea425ec022c4a8402167fb24d.source.json` | base/data/shapes/player/m_spearthrow.dsq (sidecar source.json) | v20-vanilla | — |  |
| `36d53163860647ba1ec59ac9f09ecc789ea0325337abe5ce881d08b62a0dc604.glb` | Add-Ons/Vehicle_Tank/tank_turret.dts | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/36d53163860647ba1ec59ac9f09ecc789ea0325337abe5ce881d08b62a0dc604.glb |
| `36d53163860647ba1ec59ac9f09ecc789ea0325337abe5ce881d08b62a0dc604.source.json` | Add-Ons/Vehicle_Tank/tank_turret.dts (sidecar source.json) | family: Vehicle_Tank | — |  |
| `38aec2d899e448eaa079607d2e268591430b96842eac14d8f82293203b34ed66.brick.json` | base/data/bricks/special/4x1x5window.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `38aec2d899e448eaa079607d2e268591430b96842eac14d8f82293203b34ed66.source.json` | base/data/bricks/special/4x1x5window.blb (sidecar source.json) | v20-vanilla | — |  |
| `38bd2c7acfc1cdd9ed07c9a5fdbdb348436c3a7995a608126f89c30fbcb8238e.brick.json` | base/data/bricks/flats/1x1FPrint.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `38bd2c7acfc1cdd9ed07c9a5fdbdb348436c3a7995a608126f89c30fbcb8238e.source.json` | base/data/bricks/flats/1x1FPrint.blb (sidecar source.json) | v20-vanilla | — |  |
| `39a9eb27ce005f8182da337cec8a09917c84954d83ce00eb0962bf5ef3777e0f.source.json` | Add-Ons/Map_Slopes/slopes.ter (sidecar source.json) | no folder: Map_Slopes | — |  |
| `39a9eb27ce005f8182da337cec8a09917c84954d83ce00eb0962bf5ef3777e0f.terrain.json` | Add-Ons/Map_Slopes/slopes.ter | no folder: Map_Slopes | base/map-bundle-017/bundle.json×1 |  |
| `3a1b7c6b958cd5a7f57697ba2f1b42bff60cb1d7c4317ecb2d11dc4dbdffbd8a.clips.json` | Add-Ons/Vehicle_Horse/h_back.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/3a1b7c6b958cd5a7f57697ba2f1b42bff60cb1d7c4317ecb2d11dc4dbdffbd8a.clips.json |
| `3a1b7c6b958cd5a7f57697ba2f1b42bff60cb1d7c4317ecb2d11dc4dbdffbd8a.source.json` | Add-Ons/Vehicle_Horse/h_back.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `3a46e9f3e5b2bd6a65e7ab23f198b24241a74519deb25a44d260847e7bd23427.source.json` | Add-Ons/Map_Kitchen/kitchen.ter (sidecar source.json) | no folder: Map_Kitchen | — |  |
| `3a46e9f3e5b2bd6a65e7ab23f198b24241a74519deb25a44d260847e7bd23427.terrain.json` | Add-Ons/Map_Kitchen/kitchen.ter | no folder: Map_Kitchen | base/map-bundle-017/bundle.json×1 |  |
| `3b0ef2bcaad38eaf62d97ccc8193f89a753f9e9ebcb92745b6f842b16dafb478.brick.json` | base/data/bricks/ramps/1x3ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `3b0ef2bcaad38eaf62d97ccc8193f89a753f9e9ebcb92745b6f842b16dafb478.source.json` | base/data/bricks/ramps/1x3ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `3b32bb7a3acc2016b7d04391814df7433349389e9f982d3dc5376fa5a73205f0.brick.json` | base/data/bricks/bricks/1x6.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `3b32bb7a3acc2016b7d04391814df7433349389e9f982d3dc5376fa5a73205f0.source.json` | base/data/bricks/bricks/1x6.blb (sidecar source.json) | v20-vanilla | — |  |
| `3b350d3e895e79709293608bf5b09bf6d7e095b01ad114676aebb1b53d316c8f.scene.json` | Add-Ons/Map_Tutorial/tutorial.mis | no folder: Map_Tutorial | base/map-bundle-017/bundle.json×1 |  |
| `3b350d3e895e79709293608bf5b09bf6d7e095b01ad114676aebb1b53d316c8f.source.json` | Add-Ons/Map_Tutorial/tutorial.mis (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `3bf0bd3c54dcb9e3c9b3c3754219e9dd31bce48b1821773aeb88b3e99b65c064.glb` | base/data/shapes/transspraycan.dts | v20-vanilla | own-pack only |  |
| `3bf0bd3c54dcb9e3c9b3c3754219e9dd31bce48b1821773aeb88b3e99b65c064.source.json` | base/data/shapes/transspraycan.dts (sidecar source.json) | v20-vanilla | — |  |
| `3c325046133bcf1b5ec8700298f1368e2323d7f30fae229b44a9dc966a43e1bb.brick.json` | base/data/bricks/flats/6x12F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `3c325046133bcf1b5ec8700298f1368e2323d7f30fae229b44a9dc966a43e1bb.source.json` | base/data/bricks/flats/6x12F.blb (sidecar source.json) | v20-vanilla | — |  |
| `3c5481e905237d8c65af4d1e9e696045d4824b7b9034f8757a9bf1747d02aa6d.clips.json` | base/data/shapes/player/m_sit.dsq | v20-vanilla | own-pack only |  |
| `3c5481e905237d8c65af4d1e9e696045d4824b7b9034f8757a9bf1747d02aa6d.source.json` | base/data/shapes/player/m_sit.dsq (sidecar source.json) | v20-vanilla | — |  |
| `3d1b8f62fb70fbd274948ccc090cde780888f8dcc1c67c2d7bb5b1ae80fcb7c8.brick.json` | base/data/bricks/flats/1x3F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `3d1b8f62fb70fbd274948ccc090cde780888f8dcc1c67c2d7bb5b1ae80fcb7c8.source.json` | base/data/bricks/flats/1x3F.blb (sidecar source.json) | v20-vanilla | — |  |
| `3db65eebaed7e2bd5ee9186f7469c22e70234f8cee761450ae1bd889a962a72a.clips.json` | base/data/shapes/player/m_armreadyright.dsq | v20-vanilla | own-pack only |  |
| `3db65eebaed7e2bd5ee9186f7469c22e70234f8cee761450ae1bd889a962a72a.source.json` | base/data/shapes/player/m_armreadyright.dsq (sidecar source.json) | v20-vanilla | — |  |
| `3ed3fd167dc4c634f8f5fe0b9bc0a5f3cf70092976839ab9ec2ef1d40f723008.glb` | base/data/shapes/bricks/2x2x5ramp.dts | v20-vanilla | own-pack only |  |
| `3ed3fd167dc4c634f8f5fe0b9bc0a5f3cf70092976839ab9ec2ef1d40f723008.source.json` | base/data/shapes/bricks/2x2x5ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `41837b697dd44bbba21bba664f4ea8f9ad63ca2c03ea63c36268039173a10d99.brick.json` | base/data/bricks/flats/2x3F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `41837b697dd44bbba21bba664f4ea8f9ad63ca2c03ea63c36268039173a10d99.source.json` | base/data/bricks/flats/2x3F.blb (sidecar source.json) | v20-vanilla | — |  |
| `41d641395582e2386fad1a2e16f5dc7b5063cfebb93918a7a2cb74d89dde78dc.brick.json` | base/data/bricks/flats/6x8F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `41d641395582e2386fad1a2e16f5dc7b5063cfebb93918a7a2cb74d89dde78dc.source.json` | base/data/bricks/flats/6x8F.blb (sidecar source.json) | v20-vanilla | — |  |
| `42e6dbfa6c40dc373abb4d9856a092321ecf901bffe95b53d182785beefbdb2f.brick.json` | Add-Ons/Brick_Large_Cubes/16x Cube.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `42e6dbfa6c40dc373abb4d9856a092321ecf901bffe95b53d182785beefbdb2f.source.json` | Add-Ons/Brick_Large_Cubes/16x Cube.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `42ef76c4472464cf86092543eada0938fed3c027577efba90c78d86aa559bc6f.clips.json` | base/data/shapes/player/m_root.dsq | v20-vanilla | own-pack only |  |
| `42ef76c4472464cf86092543eada0938fed3c027577efba90c78d86aa559bc6f.source.json` | base/data/shapes/player/m_root.dsq (sidecar source.json) | v20-vanilla | — |  |
| `4307a52c481a0b33238c3c2553e2112567c9a913b67405a347767946c17279f0.glb` | base/data/shapes/wand.dts | v20-vanilla | own-pack only |  |
| `4307a52c481a0b33238c3c2553e2112567c9a913b67405a347767946c17279f0.source.json` | base/data/shapes/wand.dts (sidecar source.json) | v20-vanilla | — |  |
| `4351757e61b703d9fdc6d52dcd7e0dc1c09680b80381eedc7df089597b0d7dd1.brick.json` | base/data/bricks/flats/1x4F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `4351757e61b703d9fdc6d52dcd7e0dc1c09680b80381eedc7df089597b0d7dd1.source.json` | base/data/bricks/flats/1x4F.blb (sidecar source.json) | v20-vanilla | — |  |
| `458ebbb3151afa68a03ca4c3171a735cdc811b718520261f54b9ff9b95896a45.glb` | Add-Ons/Weapon_Rocket_Launcher/explosionsphere1.dts | family: Weapon_Rocket_Launcher | own-pack only |  |
| `458ebbb3151afa68a03ca4c3171a735cdc811b718520261f54b9ff9b95896a45.source.json` | Add-Ons/Weapon_Rocket_Launcher/explosionsphere1.dts (sidecar source.json) | family: Weapon_Rocket_Launcher | — |  |
| `45faafaacffd74b1b1839483067e00eccfde1784aa503d7560ebbff9cd565d7e.glb` | Add-Ons/Vehicle_Pirate_Cannon/CannonDebris.dts | family: Vehicle_Pirate_Cannon | own-pack only | vehicle_pirate_cannon/assets/models/45faafaacffd74b1b1839483067e00eccfde1784aa503d7560ebbff9cd565d7e.glb |
| `45faafaacffd74b1b1839483067e00eccfde1784aa503d7560ebbff9cd565d7e.source.json` | Add-Ons/Vehicle_Pirate_Cannon/CannonDebris.dts (sidecar source.json) | family: Vehicle_Pirate_Cannon | — |  |
| `46bf308525de513ff8b91fbfddaffefe1896c112b667654af4d70c72440cd222.brick.json` | base/data/bricks/bricks/2x12x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `46bf308525de513ff8b91fbfddaffefe1896c112b667654af4d70c72440cd222.source.json` | base/data/bricks/bricks/2x12x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `46e825116e5917641c028dec37ed119ec022c09c4b45da407a639c4ce2391a7e.clips.json` | Add-Ons/Vehicle_Horse/h_rotcw.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/46e825116e5917641c028dec37ed119ec022c09c4b45da407a639c4ce2391a7e.clips.json |
| `46e825116e5917641c028dec37ed119ec022c09c4b45da407a639c4ce2391a7e.source.json` | Add-Ons/Vehicle_Horse/h_rotcw.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `473908198191c1c8c94a189eb6e963f244d7595d5b4e4704517d98dc180e597f.glb` | Add-Ons/Item_Sports/basketball.dts | family: Item_Sports | own-pack only |  |
| `473908198191c1c8c94a189eb6e963f244d7595d5b4e4704517d98dc180e597f.source.json` | Add-Ons/Item_Sports/basketball.dts (sidecar source.json) | family: Item_Sports | — |  |
| `47be6213f3fcd9ea406e80657421fbfae312e88b4310adf8b7d8af6675530cec.brick.json` | base/data/bricks/bricks/2x3x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `47be6213f3fcd9ea406e80657421fbfae312e88b4310adf8b7d8af6675530cec.source.json` | base/data/bricks/bricks/2x3x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `494fcd67619ea4312e536d275b398e123853c61e846e1b634aa1c381ceb090cf.brick.json` | base/data/bricks/baseplates/64x64F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `494fcd67619ea4312e536d275b398e123853c61e846e1b634aa1c381ceb090cf.source.json` | base/data/bricks/baseplates/64x64F.blb (sidecar source.json) | v20-vanilla | — |  |
| `497769b4cd1108f163b32dc28abce32b4058199e6c029bc958869a9766bc0c45.brick.json` | base/data/bricks/baseplates/16x32F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `497769b4cd1108f163b32dc28abce32b4058199e6c029bc958869a9766bc0c45.source.json` | base/data/bricks/baseplates/16x32F.blb (sidecar source.json) | v20-vanilla | — |  |
| `49bfb399b10ee911044bcc475fb34066d273d4cc5174a5cfaa98c5e62cdf7eec.clips.json` | Add-Ons/Vehicle_Horse/h_shiftright.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/49bfb399b10ee911044bcc475fb34066d273d4cc5174a5cfaa98c5e62cdf7eec.clips.json |
| `49bfb399b10ee911044bcc475fb34066d273d4cc5174a5cfaa98c5e62cdf7eec.source.json` | Add-Ons/Vehicle_Horse/h_shiftright.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `49fb75a9ca54f535e7ede6412c90edc693144a065c7791349638447a468b69cc.brick.json` | base/data/bricks/ramps/2x2rampCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `49fb75a9ca54f535e7ede6412c90edc693144a065c7791349638447a468b69cc.source.json` | base/data/bricks/ramps/2x2rampCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `4a317f341730c8297e2d7cfbcf6ff1781ccfd83172f3de073c95463a5f87d7e9.brick.json` | Add-Ons/Brick_Halloween/pumpkin_ascii.blb | family: Brick_Halloween | base/stock-catalog-004/catalog-audit.json×1 |  |
| `4a317f341730c8297e2d7cfbcf6ff1781ccfd83172f3de073c95463a5f87d7e9.source.json` | Add-Ons/Brick_Halloween/pumpkin_ascii.blb (sidecar source.json) | family: Brick_Halloween | — |  |
| `4be33abe554ea82b9939ab83413f9c75b6b92a7e1fd92adfffbf656ed8398177.clips.json` | base/data/shapes/player/m_armattack.dsq | v20-vanilla | own-pack only |  |
| `4be33abe554ea82b9939ab83413f9c75b6b92a7e1fd92adfffbf656ed8398177.source.json` | base/data/shapes/player/m_armattack.dsq (sidecar source.json) | v20-vanilla | — |  |
| `4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.interior.json` | Add-Ons/Map_Tutorial/tutorial.dif | no folder: Map_Tutorial | base/map-bundle-017/bundle.json×1 |  |
| `4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.source.dif` | Add-Ons/Map_Tutorial/tutorial.dif (sidecar source.dif) | no folder: Map_Tutorial | — |  |
| `4d2a2f2bf166954de153fcded7265dc651f3c706edc8040692c85aebdcabf226.source.json` | Add-Ons/Map_Tutorial/tutorial.dif (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `4d89da5e131b99785c910937fcf9d081313e249c8004707fd4e9f06c12b05f24.brick.json` | base/data/bricks/flats/1x8F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `4d89da5e131b99785c910937fcf9d081313e249c8004707fd4e9f06c12b05f24.source.json` | base/data/bricks/flats/1x8F.blb (sidecar source.json) | v20-vanilla | — |  |
| `4e7812bb84b61c5fe51052b92050590e077ed98604125b00cba33be5f63a3012.scene.json` | Add-Ons/Map_Slate_Desert/slateDesert.mis | no folder: Map_Slate_Desert | base/map-bundle-017/bundle.json×1 |  |
| `4e7812bb84b61c5fe51052b92050590e077ed98604125b00cba33be5f63a3012.source.json` | Add-Ons/Map_Slate_Desert/slateDesert.mis (sidecar source.json) | no folder: Map_Slate_Desert | — |  |
| `4f68518945b1f753e3d4800736a6ada548ae3821cd9647626bf8e0cbb20ef248.glb` | base/data/shapes/bricks/2x2x5rampcorner.dts | v20-vanilla | own-pack only |  |
| `4f68518945b1f753e3d4800736a6ada548ae3821cd9647626bf8e0cbb20ef248.source.json` | base/data/shapes/bricks/2x2x5rampcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `50b4e3beb3df07393d015ebd688ece0621841660711eb3e94fcbc43735fe7ca7.scene.json` | Add-Ons/Map_Halloween_Slate/HalloweenSlate.mis | no folder: Map_Halloween_Slate | base/map-bundle-017/bundle.json×1 |  |
| `50b4e3beb3df07393d015ebd688ece0621841660711eb3e94fcbc43735fe7ca7.source.json` | Add-Ons/Map_Halloween_Slate/HalloweenSlate.mis (sidecar source.json) | no folder: Map_Halloween_Slate | — |  |
| `50b6e371216dca26f52c8b7445d3eaf9f4f906701806c5e1998a875308a72116.clips.json` | base/data/shapes/player/m_side.dsq | v20-vanilla | own-pack only |  |
| `50b6e371216dca26f52c8b7445d3eaf9f4f906701806c5e1998a875308a72116.source.json` | base/data/shapes/player/m_side.dsq (sidecar source.json) | v20-vanilla | — |  |
| `517dc92620fead86b2d583eedaef912a0a85b3990cd22778b648083d62714e7a.glb` | Add-Ons/Item_Skis/ski.dts | family: Item_Skis | own-pack only | item_skis/assets/models/517dc92620fead86b2d583eedaef912a0a85b3990cd22778b648083d62714e7a.glb |
| `517dc92620fead86b2d583eedaef912a0a85b3990cd22778b648083d62714e7a.source.json` | Add-Ons/Item_Skis/ski.dts (sidecar source.json) | family: Item_Skis | — |  |
| `51993462779c75d2f9ccdce0ad3eb61a2550a1a42f596f8a099608eaae99ae47.glb` | base/data/shapes/bricks/2x2ramp.dts | v20-vanilla | own-pack only |  |
| `51993462779c75d2f9ccdce0ad3eb61a2550a1a42f596f8a099608eaae99ae47.source.json` | base/data/shapes/bricks/2x2ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `51b5b246c46eb8819d6d7949f04f0ac273b0d3c04dcc3dbc90d98ed9f97bd022.brick.json` | base/data/bricks/flats/1x2F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `51b5b246c46eb8819d6d7949f04f0ac273b0d3c04dcc3dbc90d98ed9f97bd022.source.json` | base/data/bricks/flats/1x2F.blb (sidecar source.json) | v20-vanilla | — |  |
| `521a687a3935c4a7259434c2dc9402bdb3773e996a0ec01083be134e76ece23d.scene.json` | Add-Ons/Map_KitchenDark/kitchenDark.mis | no folder: Map_KitchenDark | base/map-bundle-017/bundle.json×1 |  |
| `521a687a3935c4a7259434c2dc9402bdb3773e996a0ec01083be134e76ece23d.source.json` | Add-Ons/Map_KitchenDark/kitchenDark.mis (sidecar source.json) | no folder: Map_KitchenDark | — |  |
| `5376c820151aa5fa2009210156aa8934a05a00b9ee8b313983be9769760b94af.glb` | base/data/shapes/bricks/2x3rampup.dts | v20-vanilla | own-pack only |  |
| `5376c820151aa5fa2009210156aa8934a05a00b9ee8b313983be9769760b94af.source.json` | base/data/shapes/bricks/2x3rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `5502e539672c9b21acee65b26c6ef5de5966c024d2ae38078b51f77ce49876a8.brick.json` | base/data/bricks/flats/6x10F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `5502e539672c9b21acee65b26c6ef5de5966c024d2ae38078b51f77ce49876a8.source.json` | base/data/bricks/flats/6x10F.blb (sidecar source.json) | v20-vanilla | — |  |
| `550e5b98180d6ef1d7de2ed08ed3e701e729c06f2a1bd1b8cf7a207b986fce64.clips.json` | Add-Ons/Vehicle_Tank/t_look.dsq | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/550e5b98180d6ef1d7de2ed08ed3e701e729c06f2a1bd1b8cf7a207b986fce64.clips.json |
| `550e5b98180d6ef1d7de2ed08ed3e701e729c06f2a1bd1b8cf7a207b986fce64.source.json` | Add-Ons/Vehicle_Tank/t_look.dsq (sidecar source.json) | family: Vehicle_Tank | — |  |
| `567a47232d1c6703ab16cc5e87460a19f0992aebc45adf768bdcbf436c665f10.brick.json` | base/data/bricks/flats/6x24F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `567a47232d1c6703ab16cc5e87460a19f0992aebc45adf768bdcbf436c665f10.source.json` | base/data/bricks/flats/6x24F.blb (sidecar source.json) | v20-vanilla | — |  |
| `56923301a2f2592c0061a7db680b91480367b74d48d6221aefb4872f34b4e26d.clips.json` | base/data/shapes/player/m_look.dsq | v20-vanilla | own-pack only |  |
| `56923301a2f2592c0061a7db680b91480367b74d48d6221aefb4872f34b4e26d.source.json` | base/data/shapes/player/m_look.dsq (sidecar source.json) | v20-vanilla | — |  |
| `56a1618d56f64bd2b94b95d7862e3a2fb1252a48d12ff09d01f97380031d50d1.brick.json` | Add-Ons/Brick_Large_Cubes/8x Water.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `56a1618d56f64bd2b94b95d7862e3a2fb1252a48d12ff09d01f97380031d50d1.source.json` | Add-Ons/Brick_Large_Cubes/8x Water.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `598e2748545128d9342353091b3b1739cc15c248fd5e7b5d63797e6d1b407549.scene.json` | base/client/editor/newMission.mis | v20-vanilla | own-pack only |  |
| `598e2748545128d9342353091b3b1739cc15c248fd5e7b5d63797e6d1b407549.source.json` | base/client/editor/newMission.mis (sidecar source.json) | v20-vanilla | — |  |
| `59ce509efb30ce407b6eb569080c3d33a4a4b9f95580fd7559a21931d01bf87d.glb` | Add-Ons/Weapon_Spear/spearprojectile.dts | family: Weapon_Spear | own-pack only |  |
| `59ce509efb30ce407b6eb569080c3d33a4a4b9f95580fd7559a21931d01bf87d.source.json` | Add-Ons/Weapon_Spear/spearprojectile.dts (sidecar source.json) | family: Weapon_Spear | — |  |
| `59f471a645c5db24811c5a6dc2386919c979839277a1fb17639a2e63c2fba232.clips.json` | base/data/shapes/player/m_shiftleft.dsq | v20-vanilla | own-pack only |  |
| `59f471a645c5db24811c5a6dc2386919c979839277a1fb17639a2e63c2fba232.source.json` | base/data/shapes/player/m_shiftleft.dsq (sidecar source.json) | v20-vanilla | — |  |
| `5a3838dc900d56086f8da8a5c298efd1d9da38db40807b4a6525aeb5aba6a636.brick.json` | base/data/bricks/ramps/2x2ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `5a3838dc900d56086f8da8a5c298efd1d9da38db40807b4a6525aeb5aba6a636.source.json` | base/data/bricks/ramps/2x2ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `5a940bf562c8edbb5463dcb54a865c5a5271f78281b2298d05cbe215975c1886.brick.json` | Add-Ons/Brick_Large_Cubes/8x Rapids.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `5a940bf562c8edbb5463dcb54a865c5a5271f78281b2298d05cbe215975c1886.source.json` | Add-Ons/Brick_Large_Cubes/8x Rapids.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `5dc38e724d1e5bb4c5f1d6ca6c762389aee95b408d72a5de193ba8f1b49a97fe.brick.json` | base/data/bricks/flats/2x4F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `5dc38e724d1e5bb4c5f1d6ca6c762389aee95b408d72a5de193ba8f1b49a97fe.source.json` | base/data/bricks/flats/2x4F.blb (sidecar source.json) | v20-vanilla | — |  |
| `5f0d0384b8bf36842372d4fa64b095a9cce83d379de860963422a428966fe4ca.brick.json` | Add-Ons/Brick_Large_Cubes/64x Cube.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `5f0d0384b8bf36842372d4fa64b095a9cce83d379de860963422a428966fe4ca.source.json` | Add-Ons/Brick_Large_Cubes/64x Cube.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `5f32140319fcddc18f76d68bb57e52de49a541f49a5c088f04dccf64836e8f4b.brick.json` | base/data/bricks/bricks/4x6.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `5f32140319fcddc18f76d68bb57e52de49a541f49a5c088f04dccf64836e8f4b.source.json` | base/data/bricks/bricks/4x6.blb (sidecar source.json) | v20-vanilla | — |  |
| `5fa485fcc6d56742d61d89410c48a3f29fe4524625809651d6ce709a1902fbe9.glb` | base/data/shapes/wrench.dts | v20-vanilla | own-pack only |  |
| `5fa485fcc6d56742d61d89410c48a3f29fe4524625809651d6ce709a1902fbe9.source.json` | base/data/shapes/wrench.dts (sidecar source.json) | v20-vanilla | — |  |
| `6149d9aa8101e54ee063ba1f6ebd374232822ec22e742456fca88540c81be81e.clips.json` | base/data/shapes/player/m_headside.dsq | v20-vanilla | own-pack only |  |
| `6149d9aa8101e54ee063ba1f6ebd374232822ec22e742456fca88540c81be81e.source.json` | base/data/shapes/player/m_headside.dsq (sidecar source.json) | v20-vanilla | — |  |
| `6155a3862ee27703eb40982dad0ed7c9e3604c79a47c50e156038bfd52f725eb.glb` | base/data/shapes/bricks/1x2x5rampup.dts | v20-vanilla | own-pack only |  |
| `6155a3862ee27703eb40982dad0ed7c9e3604c79a47c50e156038bfd52f725eb.source.json` | base/data/shapes/bricks/1x2x5rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `61e49dd9e2f78fe56beb9bdc368d7ab392dfb215ea0cd9859a1e25baecd88bc1.clips.json` | base/data/shapes/player/m_shiftto.dsq | v20-vanilla | own-pack only |  |
| `61e49dd9e2f78fe56beb9bdc368d7ab392dfb215ea0cd9859a1e25baecd88bc1.source.json` | base/data/shapes/player/m_shiftto.dsq (sidecar source.json) | v20-vanilla | — |  |
| `62086cdfd84587e2f77eb993e1f776e86e9514adc92fc7609570d192029612eb.source.json` | Add-Ons/Map_Bedroom/bedroom.ter (sidecar source.json) | no folder: Map_Bedroom | — |  |
| `62086cdfd84587e2f77eb993e1f776e86e9514adc92fc7609570d192029612eb.terrain.json` | Add-Ons/Map_Bedroom/bedroom.ter | no folder: Map_Bedroom | base/map-bundle-017/bundle.json×1 |  |
| `625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.interior.json` | Add-Ons/Map_Kitchen/kitchen.dif | no folder: Map_Kitchen | base/map-bundle-017/bundle.json×1 |  |
| `625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.source.dif` | Add-Ons/Map_Kitchen/kitchen.dif (sidecar source.dif) | no folder: Map_Kitchen | — |  |
| `625e64311a419a77997ca2259822ed988ff96235521ca0d8712c3be9e7dae70f.source.json` | Add-Ons/Map_Kitchen/kitchen.dif (sidecar source.json) | no folder: Map_Kitchen | — |  |
| `632b7ba6a0848c350bbf7116af539243e1d4352413fa2eadd56af9f5155bad27.brick.json` | base/data/bricks/flats/4x4F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `632b7ba6a0848c350bbf7116af539243e1d4352413fa2eadd56af9f5155bad27.source.json` | base/data/bricks/flats/4x4F.blb (sidecar source.json) | v20-vanilla | — |  |
| `6593bd6319119483c557cc7a36e2a339e70e8f60a568b620c3279c06b337c0a0.glb` | base/data/shapes/player/m.dts | v20-vanilla | own-pack only |  |
| `6593bd6319119483c557cc7a36e2a339e70e8f60a568b620c3279c06b337c0a0.source.json` | base/data/shapes/player/m.dts (sidecar source.json) | v20-vanilla | — |  |
| `65c79d4fae50fd5b1be80e7fab911be912b1d5fead1be2a4a01fa93183e9fa61.glb` | Add-Ons/Projectile_GravityRocket/rocketgravityprojectile.dts | family: Projectile_GravityRocket | own-pack only |  |
| `65c79d4fae50fd5b1be80e7fab911be912b1d5fead1be2a4a01fa93183e9fa61.source.json` | Add-Ons/Projectile_GravityRocket/rocketgravityprojectile.dts (sidecar source.json) | family: Projectile_GravityRocket | — |  |
| `6617fd57b56337a02e57f10b0f3aa5e664e41770cbf3388b741f6c530d5727f3.scene.json` | Add-Ons/Map_Slopes/slopes.mis | no folder: Map_Slopes | base/map-bundle-017/bundle.json×1, base/weather-pack-002/weather.json×1 |  |
| `6617fd57b56337a02e57f10b0f3aa5e664e41770cbf3388b741f6c530d5727f3.source.json` | Add-Ons/Map_Slopes/slopes.mis (sidecar source.json) | no folder: Map_Slopes | — |  |
| `664554a28eb99c41e000ebf038e518a86a414366f6e55b5523b047815a601b10.clips.json` | base/data/shapes/player/m_fall.dsq | v20-vanilla | own-pack only |  |
| `664554a28eb99c41e000ebf038e518a86a414366f6e55b5523b047815a601b10.source.json` | base/data/shapes/player/m_fall.dsq (sidecar source.json) | v20-vanilla | — |  |
| `66992c661ec267eb4acdc9dbcb2325ca888d235fb81b52a57a3771bfe9183abe.glb` | Add-Ons/Item_Sports/dodgeball.dts | family: Item_Sports | own-pack only |  |
| `66992c661ec267eb4acdc9dbcb2325ca888d235fb81b52a57a3771bfe9183abe.source.json` | Add-Ons/Item_Sports/dodgeball.dts (sidecar source.json) | family: Item_Sports | — |  |
| `67202bb85ab2d7480f7957f8bc20c5193ec458b39e514664c7393bc1175008bc.clips.json` | base/data/shapes/player/m_headup.dsq | v20-vanilla | own-pack only |  |
| `67202bb85ab2d7480f7957f8bc20c5193ec458b39e514664c7393bc1175008bc.source.json` | base/data/shapes/player/m_headup.dsq (sidecar source.json) | v20-vanilla | — |  |
| `672e8cc78217edc721eebe97f172c9b08823d66ec890430f59ccd0af7b67f5dc.source.json` | base/client/editor/newMission.ter (sidecar source.json) | v20-vanilla | — |  |
| `672e8cc78217edc721eebe97f172c9b08823d66ec890430f59ccd0af7b67f5dc.terrain.json` | base/client/editor/newMission.ter | v20-vanilla | own-pack only |  |
| `6779b740bfb59338e816a1cc5a83bdcc40cd1dc8fbae480fe5ee200d6d850592.scene.json` | Add-Ons/Map_Slate_Sea_Revised/slateSeaRevised.mis | no folder: Map_Slate_Sea_Revised | base/map-bundle-017/bundle.json×1 |  |
| `6779b740bfb59338e816a1cc5a83bdcc40cd1dc8fbae480fe5ee200d6d850592.source.json` | Add-Ons/Map_Slate_Sea_Revised/slateSeaRevised.mis (sidecar source.json) | no folder: Map_Slate_Sea_Revised | — |  |
| `68de1dff48d7e439546581a22d57802294f18818405948064393c6725a81c642.brick.json` | base/data/bricks/ramps/2x2x3rampCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `68de1dff48d7e439546581a22d57802294f18818405948064393c6725a81c642.source.json` | base/data/bricks/ramps/2x2x3rampCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `6903c7d8bea32a67acf078fb41ea5541576ef8da36eedb6623a39b2289467e34.glb` | base/data/shapes/bricks/3x3rampupcorner.dts | v20-vanilla | own-pack only |  |
| `6903c7d8bea32a67acf078fb41ea5541576ef8da36eedb6623a39b2289467e34.source.json` | base/data/shapes/bricks/3x3rampupcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `694c6675113cdcef93de9d300d192308e93d84da78ea186fa8ceb8c71796fe2e.glb` | base/data/shapes/environment/fluorescentlight.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `694c6675113cdcef93de9d300d192308e93d84da78ea186fa8ceb8c71796fe2e.source.json` | base/data/shapes/environment/fluorescentlight.dts (sidecar source.json) | v20-vanilla | — |  |
| `6975ef52e149d3ccc81c88b221af81e930f20094cf151ad8b534eb110539f57a.scene.json` | Add-Ons/Map_Kitchen/kitchen.mis | no folder: Map_Kitchen | base/map-bundle-017/bundle.json×1 |  |
| `6975ef52e149d3ccc81c88b221af81e930f20094cf151ad8b534eb110539f57a.source.json` | Add-Ons/Map_Kitchen/kitchen.mis (sidecar source.json) | no folder: Map_Kitchen | — |  |
| `69fddd5d6ef500840f6e86eac9a175e490d266a0c3f9cc1086f06b174f89e612.brick.json` | base/data/bricks/flats/1x10F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `69fddd5d6ef500840f6e86eac9a175e490d266a0c3f9cc1086f06b174f89e612.source.json` | base/data/bricks/flats/1x10F.blb (sidecar source.json) | v20-vanilla | — |  |
| `6a440d288b1bbfb361291dc65035f7141e43ce6b11f835a69fcd84195dcf427e.brick.json` | Add-Ons/Brick_Treasure_Chest/chest.blb | family: brick_treasure_chest | base/stock-catalog-004/catalog-audit.json×1 |  |
| `6a440d288b1bbfb361291dc65035f7141e43ce6b11f835a69fcd84195dcf427e.source.json` | Add-Ons/Brick_Treasure_Chest/chest.blb (sidecar source.json) | family: brick_treasure_chest | — |  |
| `6c19f921a973cda84283c2a590b87afe81e4db76c9e9a60b47247dbc99d9e943.brick.json` | base/data/bricks/bricks/1x2.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `6c19f921a973cda84283c2a590b87afe81e4db76c9e9a60b47247dbc99d9e943.source.json` | base/data/bricks/bricks/1x2.blb (sidecar source.json) | v20-vanilla | — |  |
| `6c1f1f247d020505ccb252d580dde4f80972da42dd877c1d85f61f54e529aec1.glb` | Add-Ons/Item_Key/keya.dts | family: Item_Key | own-pack only |  |
| `6c1f1f247d020505ccb252d580dde4f80972da42dd877c1d85f61f54e529aec1.source.json` | Add-Ons/Item_Key/keya.dts (sidecar source.json) | family: Item_Key | — |  |
| `6c9f224311b114e1fba61363d65c74c497f569ca88bdf596a8af6a3784ccdfa2.glb` | base/data/shapes/bricks/1x2x3rampup.dts | v20-vanilla | own-pack only |  |
| `6c9f224311b114e1fba61363d65c74c497f569ca88bdf596a8af6a3784ccdfa2.source.json` | base/data/shapes/bricks/1x2x3rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `6e94a9e0d72277e0982a18500465d1f0ef057ff050b98d2f9023ee8687fc88f1.glb` | Add-Ons/Weapon_Rocket_Launcher/rocketprojectile.dts | family: Weapon_Rocket_Launcher | own-pack only |  |
| `6e94a9e0d72277e0982a18500465d1f0ef057ff050b98d2f9023ee8687fc88f1.source.json` | Add-Ons/Weapon_Rocket_Launcher/rocketprojectile.dts (sidecar source.json) | family: Weapon_Rocket_Launcher | — |  |
| `6f7f33ed30d4809c53fd44069a539f7cf0dd6e26d14e70be4c0bd37e3f88b813.brick.json` | base/data/bricks/bricks/4x12.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `6f7f33ed30d4809c53fd44069a539f7cf0dd6e26d14e70be4c0bd37e3f88b813.source.json` | base/data/bricks/bricks/4x12.blb (sidecar source.json) | v20-vanilla | — |  |
| `70a1955f399f666e633f294117bf429a7c6784a29a90620d754ee084ffc3516f.clips.json` | base/data/shapes/player/m_standjump.dsq | v20-vanilla | own-pack only |  |
| `70a1955f399f666e633f294117bf429a7c6784a29a90620d754ee084ffc3516f.source.json` | base/data/shapes/player/m_standjump.dsq (sidecar source.json) | v20-vanilla | — |  |
| `70af492dec929b05b30ab501cf1d126cf6881291715df18d328642f928d40de4.glb` | Add-Ons/Vehicle_Magic_Carpet/carpet.dts | family: Vehicle_Magic_Carpet | own-pack only | vehicle_magic_carpet/assets/models/70af492dec929b05b30ab501cf1d126cf6881291715df18d328642f928d40de4.glb |
| `70af492dec929b05b30ab501cf1d126cf6881291715df18d328642f928d40de4.source.json` | Add-Ons/Vehicle_Magic_Carpet/carpet.dts (sidecar source.json) | family: Vehicle_Magic_Carpet | — |  |
| `7117b37cbe109110a8a78e06c020aa47e33e281fce92ef908b5f0afc42f1e429.brick.json` | base/data/bricks/bricks/2x2x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `7117b37cbe109110a8a78e06c020aa47e33e281fce92ef908b5f0afc42f1e429.source.json` | base/data/bricks/bricks/2x2x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `7475db64a500b31cf6adac698ab8c7a7d7ea100f1b81dc3324f4374e3f5e7dae.glb` | Add-Ons/Item_Key/keyd.dts | family: Item_Key | own-pack only |  |
| `7475db64a500b31cf6adac698ab8c7a7d7ea100f1b81dc3324f4374e3f5e7dae.source.json` | Add-Ons/Item_Key/keyd.dts (sidecar source.json) | family: Item_Key | — |  |
| `752dc11ae76e66c08adb96e920cc83feec4b2563edd57c4d92b1f43a2acca167.brick.json` | base/data/bricks/baseplates/32x32FRoadS.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `752dc11ae76e66c08adb96e920cc83feec4b2563edd57c4d92b1f43a2acca167.source.json` | base/data/bricks/baseplates/32x32FRoadS.blb (sidecar source.json) | v20-vanilla | — |  |
| `756e395aa1d2abc9546922ec382876d6ee188447bd66e8a9c0af5a8b69ffdfa7.glb` | base/data/shapes/printGun.dts | v20-vanilla | own-pack only |  |
| `756e395aa1d2abc9546922ec382876d6ee188447bd66e8a9c0af5a8b69ffdfa7.source.json` | base/data/shapes/printGun.dts (sidecar source.json) | v20-vanilla | — |  |
| `75a108830bd864748c79601f7d2bd17f337f30c0af089dd015fddf9a7107be15.brick.json` | base/data/bricks/bricks/1x4.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `75a108830bd864748c79601f7d2bd17f337f30c0af089dd015fddf9a7107be15.source.json` | base/data/bricks/bricks/1x4.blb (sidecar source.json) | v20-vanilla | — |  |
| `762e64b6e406ac251ed972900b5cfe95fce5de5cc290582dece3408215514594.glb` | Add-Ons/Map_Tutorial/target.dts | no folder: Map_Tutorial | own-pack only |  |
| `762e64b6e406ac251ed972900b5cfe95fce5de5cc290582dece3408215514594.source.json` | Add-Ons/Map_Tutorial/target.dts (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `76ab16e0d9e7b0bde31ae72b4fb25901a412675133ee91982927936c8cae8fa2.glb` | base/data/shapes/bricks/1x1cone.dts | v20-vanilla | own-pack only |  |
| `76ab16e0d9e7b0bde31ae72b4fb25901a412675133ee91982927936c8cae8fa2.source.json` | base/data/shapes/bricks/1x1cone.dts (sidecar source.json) | v20-vanilla | — |  |
| `77976ce3b9f3cf55977de66632b35fdeee3bd3effeecdcf10cae75faa0da107a.brick.json` | base/data/bricks/ramps/2x2x3ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `77976ce3b9f3cf55977de66632b35fdeee3bd3effeecdcf10cae75faa0da107a.source.json` | base/data/bricks/ramps/2x2x3ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `77a6bb669a8998e6232060b06f7023b8f2c41b631d7e4242ea0b5d5ed79d4e03.glb` | Add-Ons/Vehicle_Tank/tankDebris.dts | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/77a6bb669a8998e6232060b06f7023b8f2c41b631d7e4242ea0b5d5ed79d4e03.glb |
| `77a6bb669a8998e6232060b06f7023b8f2c41b631d7e4242ea0b5d5ed79d4e03.source.json` | Add-Ons/Vehicle_Tank/tankDebris.dts (sidecar source.json) | family: Vehicle_Tank | — |  |
| `79b9d63fe4fd5e183a9a13380481ab01ed9b0bdbb2f1e346b11ad206e3f9ea64.glb` | Add-Ons/Weapon_Push_Broom/pushbroom.dts | family: Weapon_Push_Broom | own-pack only |  |
| `79b9d63fe4fd5e183a9a13380481ab01ed9b0bdbb2f1e346b11ad206e3f9ea64.source.json` | Add-Ons/Weapon_Push_Broom/pushbroom.dts (sidecar source.json) | family: Weapon_Push_Broom | — |  |
| `7ab6e66bb1b65ff0588f70881935a0c26a61a0601fb3a65aef125f96ee0a9668.brick.json` | base/data/bricks/bricks/10x20.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `7ab6e66bb1b65ff0588f70881935a0c26a61a0601fb3a65aef125f96ee0a9668.source.json` | base/data/bricks/bricks/10x20.blb (sidecar source.json) | v20-vanilla | — |  |
| `7ade220dfaf4cb2ee22dd6e168a495c6c6ff871bf131bf3bf4842d64139e0caa.clips.json` | base/data/shapes/player/m_crouch.dsq | v20-vanilla | own-pack only |  |
| `7ade220dfaf4cb2ee22dd6e168a495c6c6ff871bf131bf3bf4842d64139e0caa.source.json` | base/data/shapes/player/m_crouch.dsq (sidecar source.json) | v20-vanilla | — |  |
| `7b98d771fdab7bf755f2b6d6ed661a21f9dbbe53f0ba46cd9101531320523f81.glb` | Add-Ons/Vehicle_Rowboat/rowboat.dts | family: Vehicle_Rowboat | own-pack only | vehicle_rowboat/assets/models/7b98d771fdab7bf755f2b6d6ed661a21f9dbbe53f0ba46cd9101531320523f81.glb |
| `7b98d771fdab7bf755f2b6d6ed661a21f9dbbe53f0ba46cd9101531320523f81.source.json` | Add-Ons/Vehicle_Rowboat/rowboat.dts (sidecar source.json) | family: Vehicle_Rowboat | — |  |
| `7bd23568b98c7e01b5cdf4302575d08368da7c09d811f30fb7d525f0cb4e235f.brick.json` | base/data/bricks/flats/4x12F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `7bd23568b98c7e01b5cdf4302575d08368da7c09d811f30fb7d525f0cb4e235f.source.json` | base/data/bricks/flats/4x12F.blb (sidecar source.json) | v20-vanilla | — |  |
| `7c8f4eb2dfb3d3d490b26226359f00c373858ae4f3922415a904ff9a3f31643a.brick.json` | base/data/bricks/ramps/3x3rampUpCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `7c8f4eb2dfb3d3d490b26226359f00c373858ae4f3922415a904ff9a3f31643a.source.json` | base/data/bricks/ramps/3x3rampUpCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `7d034dcde66b67894174c052f051e6b4fd21c0913f03c28a107519542ef21e24.brick.json` | base/data/bricks/ramps/2x3rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `7d034dcde66b67894174c052f051e6b4fd21c0913f03c28a107519542ef21e24.source.json` | base/data/bricks/ramps/2x3rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `7de36d5bdc2ae5e605500dfee46130bd10946cf2305284f237a80b964b801fea.clips.json` | Add-Ons/Vehicle_Horse/h_death1.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/7de36d5bdc2ae5e605500dfee46130bd10946cf2305284f237a80b964b801fea.clips.json |
| `7de36d5bdc2ae5e605500dfee46130bd10946cf2305284f237a80b964b801fea.source.json` | Add-Ons/Vehicle_Horse/h_death1.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `7ef349a29290d538fdb1fb1b2917e7db703e128f70de093b809dfee390bdb533.brick.json` | base/data/bricks/ramps/2x2crestLow.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `7ef349a29290d538fdb1fb1b2917e7db703e128f70de093b809dfee390bdb533.source.json` | base/data/bricks/ramps/2x2crestLow.blb (sidecar source.json) | v20-vanilla | — |  |
| `7f732600b8f24eea285e14b7ce05878ec62c326568cba5fd90c122190455fa8a.clips.json` | base/data/shapes/player/m_shiftright.dsq | v20-vanilla | own-pack only |  |
| `7f732600b8f24eea285e14b7ce05878ec62c326568cba5fd90c122190455fa8a.source.json` | base/data/shapes/player/m_shiftright.dsq (sidecar source.json) | v20-vanilla | — |  |
| `7febf448c6f92ce13e91d34d31e70ecb443598bfc0e98f6c02e230db4c45fe1c.scene.json` | Add-Ons/Map_Construct/construct.mis | no folder: Map_Construct | base/map-bundle-017/bundle.json×1 |  |
| `7febf448c6f92ce13e91d34d31e70ecb443598bfc0e98f6c02e230db4c45fe1c.source.json` | Add-Ons/Map_Construct/construct.mis (sidecar source.json) | no folder: Map_Construct | — |  |
| `80cd993a39aba8717e5e84d04776aaf58a4429741952dfd5dd1ac6ad2ee28ae9.brick.json` | base/data/bricks/ramps/2x2crestHighX.blb | v20-vanilla | own-pack only |  |
| `80cd993a39aba8717e5e84d04776aaf58a4429741952dfd5dd1ac6ad2ee28ae9.source.json` | base/data/bricks/ramps/2x2crestHighX.blb (sidecar source.json) | v20-vanilla | — |  |
| `810941572b39c8b5b8ea8e7d90acba6abb8c236e362efa1e0ac9aa9611e895ba.brick.json` | base/data/bricks/rounds/1x1cone.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `810941572b39c8b5b8ea8e7d90acba6abb8c236e362efa1e0ac9aa9611e895ba.source.json` | base/data/bricks/rounds/1x1cone.blb (sidecar source.json) | v20-vanilla | — |  |
| `81c5f5bfd3ce20f183e33bd59b42e1d59be4ac690e2cedda7ebdd8748773998a.brick.json` | base/data/bricks/bricks/1x12x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `81c5f5bfd3ce20f183e33bd59b42e1d59be4ac690e2cedda7ebdd8748773998a.source.json` | base/data/bricks/bricks/1x12x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `8244f261f5cfd36f293e1394b38a3766638b957a42b17bee5be7be41be3c793d.clips.json` | Add-Ons/Vehicle_Horse/h_plant.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/8244f261f5cfd36f293e1394b38a3766638b957a42b17bee5be7be41be3c793d.clips.json |
| `8244f261f5cfd36f293e1394b38a3766638b957a42b17bee5be7be41be3c793d.source.json` | Add-Ons/Vehicle_Horse/h_plant.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `827b4c9fa382eac5564aea8b566bad5d2fd3d3881fd06921dc516c217d41f12d.glb` | base/data/shapes/environment/stoveburner.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `827b4c9fa382eac5564aea8b566bad5d2fd3d3881fd06921dc516c217d41f12d.source.json` | base/data/shapes/environment/stoveburner.dts (sidecar source.json) | v20-vanilla | — |  |
| `83c9c1fa719c4f227304a60799e1b1b07dd38bff9e405ef2518a35561ac21821.brick.json` | base/data/bricks/ramps/2x2x3rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `83c9c1fa719c4f227304a60799e1b1b07dd38bff9e405ef2518a35561ac21821.source.json` | base/data/bricks/ramps/2x2x3rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `84a89123c105490bcb62e1315100dad353b9d97471ad0b2f36cb4fbf8b71d963.brick.json` | base/data/bricks/flats/2x6F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `84a89123c105490bcb62e1315100dad353b9d97471ad0b2f36cb4fbf8b71d963.source.json` | base/data/bricks/flats/2x6F.blb (sidecar source.json) | v20-vanilla | — |  |
| `84d1e2fa370ed732cbf95042293b75c2b16cb192a7c6e89bc60c90a2c7011d90.brick.json` | base/data/bricks/flats/4x10F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `84d1e2fa370ed732cbf95042293b75c2b16cb192a7c6e89bc60c90a2c7011d90.source.json` | base/data/bricks/flats/4x10F.blb (sidecar source.json) | v20-vanilla | — |  |
| `85f3d87d9b36a868f5de920b68a03be327621d3cd66639061b22add64be48cbc.brick.json` | Add-Ons/Brick_Teledoor/teledoor.blb | no folder: Brick_Teledoor | base/stock-catalog-004/catalog-audit.json×1 |  |
| `85f3d87d9b36a868f5de920b68a03be327621d3cd66639061b22add64be48cbc.source.json` | Add-Ons/Brick_Teledoor/teledoor.blb (sidecar source.json) | no folder: Brick_Teledoor | — |  |
| `86a9054877bbffdecf20593ac8f5fc761b9ab535dc1a43d62d54c05597f277dd.brick.json` | Add-Ons/Brick_Checkpoint/checkpoint.blb | no folder: Brick_Checkpoint | base/stock-catalog-004/catalog-audit.json×1 |  |
| `86a9054877bbffdecf20593ac8f5fc761b9ab535dc1a43d62d54c05597f277dd.source.json` | Add-Ons/Brick_Checkpoint/checkpoint.blb (sidecar source.json) | no folder: Brick_Checkpoint | — |  |
| `87a8522ce67440bbe80e32e12b0f87b748e3cedbafb2062e2189d5ada761db55.brick.json` | base/data/bricks/bricks/4x4.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `87a8522ce67440bbe80e32e12b0f87b748e3cedbafb2062e2189d5ada761db55.source.json` | base/data/bricks/bricks/4x4.blb (sidecar source.json) | v20-vanilla | — |  |
| `87a9f0804fafb3ee8d15c4bb00746e31ec2853cf171ba05c5721576ad2945ebc.brick.json` | base/data/bricks/flats/4x16F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `87a9f0804fafb3ee8d15c4bb00746e31ec2853cf171ba05c5721576ad2945ebc.source.json` | base/data/bricks/flats/4x16F.blb (sidecar source.json) | v20-vanilla | — |  |
| `880337b955955b4a7fd6d2c86849aa5edeffc0db74b3dc81380d981c177b0881.scene.json` | Add-Ons/Map_Slate/slate.mis | no folder: Map_Slate | base/map-bundle-017/bundle.json×1 |  |
| `880337b955955b4a7fd6d2c86849aa5edeffc0db74b3dc81380d981c177b0881.source.json` | Add-Ons/Map_Slate/slate.mis (sidecar source.json) | no folder: Map_Slate | — |  |
| `881cd72fed0bd69f585a736ef863a196383d2c0c98dd9fa8e5061de1ff0fd4b0.glb` | Add-Ons/Vehicle_Tank/tankbullet.dts | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/881cd72fed0bd69f585a736ef863a196383d2c0c98dd9fa8e5061de1ff0fd4b0.glb |
| `881cd72fed0bd69f585a736ef863a196383d2c0c98dd9fa8e5061de1ff0fd4b0.source.json` | Add-Ons/Vehicle_Tank/tankbullet.dts (sidecar source.json) | family: Vehicle_Tank | — |  |
| `8ab95c45180b066624adebd5fa61ae1fc7bb77a6ce48f8b4bb3dd9a712e494ba.glb` | base/data/shapes/bricks/1x2cresthighend.dts | v20-vanilla | own-pack only |  |
| `8ab95c45180b066624adebd5fa61ae1fc7bb77a6ce48f8b4bb3dd9a712e494ba.source.json` | base/data/shapes/bricks/1x2cresthighend.dts (sidecar source.json) | v20-vanilla | — |  |
| `8af350dd43e7ede07908398ce5770435ed29488da33b4d97b7cd4aa05d6b79e0.clips.json` | Add-Ons/Vehicle_Horse/h_shiftdown.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/8af350dd43e7ede07908398ce5770435ed29488da33b4d97b7cd4aa05d6b79e0.clips.json |
| `8af350dd43e7ede07908398ce5770435ed29488da33b4d97b7cd4aa05d6b79e0.source.json` | Add-Ons/Vehicle_Horse/h_shiftdown.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `8b62d5aab75025788fd33a94b8df9ba2e3c7c7d16de70652ccf1ec71fa6ec2c9.brick.json` | base/data/bricks/rounds/2x2disc.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `8b62d5aab75025788fd33a94b8df9ba2e3c7c7d16de70652ccf1ec71fa6ec2c9.source.json` | base/data/bricks/rounds/2x2disc.blb (sidecar source.json) | v20-vanilla | — |  |
| `8d34a876a83e16b9388e6f6a9f9b3bc54912b01727986de62fd06229c612f967.clips.json` | base/data/shapes/player/m_armready.dsq | v20-vanilla | own-pack only |  |
| `8d34a876a83e16b9388e6f6a9f9b3bc54912b01727986de62fd06229c612f967.source.json` | base/data/shapes/player/m_armready.dsq (sidecar source.json) | v20-vanilla | — |  |
| `8df0b7232b157791388d5df7163d1faf0f656de7a914ef9c0bff2a9ea57c40d3.brick.json` | base/data/bricks/bricks/2x6.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `8df0b7232b157791388d5df7163d1faf0f656de7a914ef9c0bff2a9ea57c40d3.source.json` | base/data/bricks/bricks/2x6.blb (sidecar source.json) | v20-vanilla | — |  |
| `8eb7a7faa22a71a36ad7fdaa80f74b29d6039d141f8227416d1f0d269eab203c.clips.json` | base/data/shapes/player/m_visorup.dsq | v20-vanilla | own-pack only |  |
| `8eb7a7faa22a71a36ad7fdaa80f74b29d6039d141f8227416d1f0d269eab203c.source.json` | base/data/shapes/player/m_visorup.dsq (sidecar source.json) | v20-vanilla | — |  |
| `8f41b0914f01657b4a5904dac8cdf5bc6d916982de9f9fc95253c0fb894b16ae.glb` | base/data/shapes/bricks/2x2fround.dts | v20-vanilla | own-pack only |  |
| `8f41b0914f01657b4a5904dac8cdf5bc6d916982de9f9fc95253c0fb894b16ae.source.json` | base/data/shapes/bricks/2x2fround.dts (sidecar source.json) | v20-vanilla | — |  |
| `8f87ed4bfd989a54baa0c2d3edb8412dace07052fc2f1b3327205e0c10cefdb0.brick.json` | base/data/bricks/flats/2x10F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `8f87ed4bfd989a54baa0c2d3edb8412dace07052fc2f1b3327205e0c10cefdb0.source.json` | base/data/bricks/flats/2x10F.blb (sidecar source.json) | v20-vanilla | — |  |
| `8fba1e1710f61ba628503571fa05e56b4b903670a16872cff467ff0c606d6e14.brick.json` | base/data/bricks/special/3x1x7wall.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `8fba1e1710f61ba628503571fa05e56b4b903670a16872cff467ff0c606d6e14.source.json` | base/data/bricks/special/3x1x7wall.blb (sidecar source.json) | v20-vanilla | — |  |
| `936e75b2cbea33bb6bbaf302484d767e56e4a0783e0ee2830574fc435993bede.glb` | base/data/shapes/bricks/2x3ramp.dts | v20-vanilla | own-pack only |  |
| `936e75b2cbea33bb6bbaf302484d767e56e4a0783e0ee2830574fc435993bede.source.json` | base/data/shapes/bricks/2x3ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `93be51da2c578b68af11d66522abc00babc0e2c67ae13210db295c0d5c8c205d.glb` | base/data/shapes/bricks/2x2x5rampupcorner.dts | v20-vanilla | own-pack only |  |
| `93be51da2c578b68af11d66522abc00babc0e2c67ae13210db295c0d5c8c205d.source.json` | base/data/shapes/bricks/2x2x5rampupcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `9490387542e79294949fd8e7403e84269a5e3afac37b75ee0217d07f8d6e0096.glb` | Add-Ons/Vehicle_Pirate_Cannon/Cannon.dts | family: Vehicle_Pirate_Cannon | own-pack only | vehicle_pirate_cannon/assets/models/9490387542e79294949fd8e7403e84269a5e3afac37b75ee0217d07f8d6e0096.glb |
| `9490387542e79294949fd8e7403e84269a5e3afac37b75ee0217d07f8d6e0096.source.json` | Add-Ons/Vehicle_Pirate_Cannon/Cannon.dts (sidecar source.json) | family: Vehicle_Pirate_Cannon | — |  |
| `95414e0f3f04dab88e6d856c4ee4a1f3fc008a53b9ff01b628f6f4c3e8c67256.glb` | base/data/shapes/bricks/1x2x3ramp.dts | v20-vanilla | own-pack only |  |
| `95414e0f3f04dab88e6d856c4ee4a1f3fc008a53b9ff01b628f6f4c3e8c67256.source.json` | base/data/shapes/bricks/1x2x3ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `95519eac18caa7484e97280f46040a3163dac633b325b58522e2a1109175aafa.brick.json` | Add-Ons/Brick_Large_Cubes/32x Water.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `95519eac18caa7484e97280f46040a3163dac633b325b58522e2a1109175aafa.source.json` | Add-Ons/Brick_Large_Cubes/32x Water.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `9594fa2507ec804c1c0bea58400d47ac6d3fa0fad112f2a757e1eb86ebc35b11.brick.json` | base/data/bricks/bricks/4x10.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `9594fa2507ec804c1c0bea58400d47ac6d3fa0fad112f2a757e1eb86ebc35b11.source.json` | base/data/bricks/bricks/4x10.blb (sidecar source.json) | v20-vanilla | — |  |
| `96d9e6694a74b88e05d35337c7a8363573f76d1587373215c5568f2731539818.glb` | Add-Ons/Weapon_Gun/gunshell.dts | family: Weapon_Gun | own-pack only |  |
| `96d9e6694a74b88e05d35337c7a8363573f76d1587373215c5568f2731539818.source.json` | Add-Ons/Weapon_Gun/gunshell.dts (sidecar source.json) | family: Weapon_Gun | — |  |
| `98226740631461bc07e42f53abf7f4c79c93c3425a2edba1c56eae039fae6748.brick.json` | base/data/bricks/bricks/2x4x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `98226740631461bc07e42f53abf7f4c79c93c3425a2edba1c56eae039fae6748.source.json` | base/data/bricks/bricks/2x4x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `98933e5b89412ca482a46042ad537384dd5e8ff1c9bb259952921a5cdf4d5fcc.brick.json` | base/data/bricks/baseplates/32x32FRoadX.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `98933e5b89412ca482a46042ad537384dd5e8ff1c9bb259952921a5cdf4d5fcc.source.json` | base/data/bricks/baseplates/32x32FRoadX.blb (sidecar source.json) | v20-vanilla | — |  |
| `9c1d083e46717b1e42b3e17fceee8078a1d4466419e1ea5c265ebe2d7a777805.clips.json` | base/data/shapes/player/m_crouchside.dsq | v20-vanilla | own-pack only |  |
| `9c1d083e46717b1e42b3e17fceee8078a1d4466419e1ea5c265ebe2d7a777805.source.json` | base/data/shapes/player/m_crouchside.dsq (sidecar source.json) | v20-vanilla | — |  |
| `9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.interior.json` | Add-Ons/Map_Tutorial/buildPlatform.dif | no folder: Map_Tutorial | base/map-bundle-017/bundle.json×1 |  |
| `9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.source.dif` | Add-Ons/Map_Tutorial/buildPlatform.dif (sidecar source.dif) | no folder: Map_Tutorial | — |  |
| `9c4708124b6508675caa9925dde7330e64ef6679f4a69383eddc14f1dafa721e.source.json` | Add-Ons/Map_Tutorial/buildPlatform.dif (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `9c4c08f3e8c7d990379e5c233a8d49e9e0ab5fe5ff581788e1a88338c61ce915.glb` | base/data/shapes/spraycan.dts | v20-vanilla | own-pack only |  |
| `9c4c08f3e8c7d990379e5c233a8d49e9e0ab5fe5ff581788e1a88338c61ce915.source.json` | base/data/shapes/spraycan.dts (sidecar source.json) | v20-vanilla | — |  |
| `9ca21556455ede72b101ffc7043e085b7d26c8eedea3f324fc9fbb74100585cf.brick.json` | base/data/bricks/flats/1x12F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `9ca21556455ede72b101ffc7043e085b7d26c8eedea3f324fc9fbb74100585cf.source.json` | base/data/bricks/flats/1x12F.blb (sidecar source.json) | v20-vanilla | — |  |
| `9cc107e39841a840048ee60cbcfa5530cd0207580313a0a2f713ab7ac6cb5952.brick.json` | base/data/bricks/bricks/1x2x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `9cc107e39841a840048ee60cbcfa5530cd0207580313a0a2f713ab7ac6cb5952.source.json` | base/data/bricks/bricks/1x2x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.interior.json` | Add-Ons/Map_Bedroom/bedroom.dif | no folder: Map_Bedroom | base/map-bundle-017/bundle.json×1 |  |
| `9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.source.dif` | Add-Ons/Map_Bedroom/bedroom.dif (sidecar source.dif) | no folder: Map_Bedroom | — |  |
| `9d54e704fc5bc834248d371d6db903670355f562da08cfa0a7ed309359bf5061.source.json` | Add-Ons/Map_Bedroom/bedroom.dif (sidecar source.json) | no folder: Map_Bedroom | — |  |
| `9d7ccb680109b4c98dea1c3b9ae40fbf33293e119cd0dd44ceb8d60ad5bc1464.clips.json` | Add-Ons/Vehicle_Horse/h_jump.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/9d7ccb680109b4c98dea1c3b9ae40fbf33293e119cd0dd44ceb8d60ad5bc1464.clips.json |
| `9d7ccb680109b4c98dea1c3b9ae40fbf33293e119cd0dd44ceb8d60ad5bc1464.source.json` | Add-Ons/Vehicle_Horse/h_jump.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `9ddbdad957103f299ab9c98d40ae215d014d866a02bef8d29c23f6a5087dc3de.glb` | Add-Ons/Weapon_Rocket_Launcher/rocketlauncher.dts | family: Weapon_Rocket_Launcher | own-pack only |  |
| `9ddbdad957103f299ab9c98d40ae215d014d866a02bef8d29c23f6a5087dc3de.source.json` | Add-Ons/Weapon_Rocket_Launcher/rocketlauncher.dts (sidecar source.json) | family: Weapon_Rocket_Launcher | — |  |
| `9e99b151332fd41304c7f31adb5b931f7e6f4f42c56dcd5482cd95d510ee42b5.glb` | base/data/shapes/brickweapon.dts | v20-vanilla | own-pack only |  |
| `9e99b151332fd41304c7f31adb5b931f7e6f4f42c56dcd5482cd95d510ee42b5.source.json` | base/data/shapes/brickweapon.dts (sidecar source.json) | v20-vanilla | — |  |
| `9e9f39932e925fb554c40544aa3fdacc8af36300dd886562325bdad9241c0042.brick.json` | base/data/bricks/rounds/1x1FRound.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `9e9f39932e925fb554c40544aa3fdacc8af36300dd886562325bdad9241c0042.source.json` | base/data/bricks/rounds/1x1FRound.blb (sidecar source.json) | v20-vanilla | — |  |
| `9efe3d23c87600f008546e4ad02d30eed1afde953a346de196cf726d42960219.brick.json` | base/data/bricks/bricks/1x6x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `9efe3d23c87600f008546e4ad02d30eed1afde953a346de196cf726d42960219.source.json` | base/data/bricks/bricks/1x6x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `a1a3470b4afdecc934ae07c09f04ca7167d674bce67e365ced302066a8d5082e.brick.json` | base/data/bricks/flats/1x16F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a1a3470b4afdecc934ae07c09f04ca7167d674bce67e365ced302066a8d5082e.source.json` | base/data/bricks/flats/1x16F.blb (sidecar source.json) | v20-vanilla | — |  |
| `a24294c68152a2a6f60f1a05a98f77f4fc3a88ef837ac959fb9b9b9574c8d447.glb` | base/data/shapes/Sharp_Trees/Trees/Palm/Sharp_Palm05.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `a24294c68152a2a6f60f1a05a98f77f4fc3a88ef837ac959fb9b9b9574c8d447.source.json` | base/data/shapes/Sharp_Trees/Trees/Palm/Sharp_Palm05.dts (sidecar source.json) | v20-vanilla | — |  |
| `a28d20901a967a5d4a762e307c95695c91342e6452d3773e8ea0d070a41d2412.brick.json` | base/data/bricks/bricks/1x1Print.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a28d20901a967a5d4a762e307c95695c91342e6452d3773e8ea0d070a41d2412.source.json` | base/data/bricks/bricks/1x1Print.blb (sidecar source.json) | v20-vanilla | — |  |
| `a2c30a8324ad79375b845b9b14c6a84d32672beaa6ada8c92be8d9c34bc8748c.brick.json` | base/data/bricks/bricks/2x4x3.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a2c30a8324ad79375b845b9b14c6a84d32672beaa6ada8c92be8d9c34bc8748c.source.json` | base/data/bricks/bricks/2x4x3.blb (sidecar source.json) | v20-vanilla | — |  |
| `a2dfe8ad86250563339e2027edc4d24cf72bea982314e586f0db43f1486ef444.scene.json` | Add-Ons/Map_Skylands/skylands.mis | no folder: Map_Skylands | base/map-bundle-017/bundle.json×1 |  |
| `a2dfe8ad86250563339e2027edc4d24cf72bea982314e586f0db43f1486ef444.source.json` | Add-Ons/Map_Skylands/skylands.mis (sidecar source.json) | no folder: Map_Skylands | — |  |
| `a2e40ed536a1f4a5214f2a32c556179dc78efd78d9710b2f44abd345d5941b8e.brick.json` | base/data/bricks/flats/1x1F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a2e40ed536a1f4a5214f2a32c556179dc78efd78d9710b2f44abd345d5941b8e.source.json` | base/data/bricks/flats/1x1F.blb (sidecar source.json) | v20-vanilla | — |  |
| `a33f696de055ab19370a967cf30c796e846833611fcace7bc681352f9be8268a.brick.json` | Add-Ons/Brick_Halloween/pumpkin_face.blb | family: Brick_Halloween | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a33f696de055ab19370a967cf30c796e846833611fcace7bc681352f9be8268a.source.json` | Add-Ons/Brick_Halloween/pumpkin_face.blb (sidecar source.json) | family: Brick_Halloween | — |  |
| `a3dfcb9d35e006aab5bab51ca2465c68839926bfc80e05a622bcb7c97278edb6.brick.json` | base/data/bricks/ramps/1x2crestLow.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a3dfcb9d35e006aab5bab51ca2465c68839926bfc80e05a622bcb7c97278edb6.source.json` | base/data/bricks/ramps/1x2crestLow.blb (sidecar source.json) | v20-vanilla | — |  |
| `a8b92b59bc45b5242644ead2c457dce3f77a42bfe5855adb1698fdb36db7bd97.brick.json` | base/data/bricks/baseplates/32x32FRoadC.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a8b92b59bc45b5242644ead2c457dce3f77a42bfe5855adb1698fdb36db7bd97.source.json` | base/data/bricks/baseplates/32x32FRoadC.blb (sidecar source.json) | v20-vanilla | — |  |
| `a92dab2c09cea6116e986c2ddd9b42da688536ea18b18d2b046953e281bca04d.brick.json` | base/data/bricks/bricks/10x10.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `a92dab2c09cea6116e986c2ddd9b42da688536ea18b18d2b046953e281bca04d.source.json` | base/data/bricks/bricks/10x10.blb (sidecar source.json) | v20-vanilla | — |  |
| `ab055c29ec0b583c93abe26a3381f334ea861570223c2191901064d01cdcfb77.clips.json` | base/data/shapes/player/m_undo.dsq | v20-vanilla | own-pack only |  |
| `ab055c29ec0b583c93abe26a3381f334ea861570223c2191901064d01cdcfb77.source.json` | base/data/shapes/player/m_undo.dsq (sidecar source.json) | v20-vanilla | — |  |
| `abe882740abed519091cd1731c73b9ca6e7908feef2f39ced341e0813ec9ad17.brick.json` | base/data/bricks/ramps/1x2ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `abe882740abed519091cd1731c73b9ca6e7908feef2f39ced341e0813ec9ad17.source.json` | base/data/bricks/ramps/1x2ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `ac28a92ef75728cb049674d642a3d490b275edfb6f6d690074a3a9fe83dc3ae8.brick.json` | Add-Ons/Brick_Large_Cubes/4x Cube.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `ac28a92ef75728cb049674d642a3d490b275edfb6f6d690074a3a9fe83dc3ae8.source.json` | Add-Ons/Brick_Large_Cubes/4x Cube.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `ac88853e833a51796ed684222c9523bfcb9054b2e2ec0880100287f9d52695ad.clips.json` | Add-Ons/Vehicle_Horse/h_shiftleft.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/ac88853e833a51796ed684222c9523bfcb9054b2e2ec0880100287f9d52695ad.clips.json |
| `ac88853e833a51796ed684222c9523bfcb9054b2e2ec0880100287f9d52695ad.source.json` | Add-Ons/Vehicle_Horse/h_shiftleft.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `ac8bef9643498f07f7d2d951dcb59746f65c142b088b825a5311b190bc3bf173.brick.json` | base/data/bricks/flats/2x2F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `ac8bef9643498f07f7d2d951dcb59746f65c142b088b825a5311b190bc3bf173.source.json` | base/data/bricks/flats/2x2F.blb (sidecar source.json) | v20-vanilla | — |  |
| `ac9432ef87c4190155f643e12f8b2203e8dce29d5ae4397e2703aefcc37ca950.glb` | base/data/shapes/environment/bulb1.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `ac9432ef87c4190155f643e12f8b2203e8dce29d5ae4397e2703aefcc37ca950.source.json` | base/data/shapes/environment/bulb1.dts (sidecar source.json) | v20-vanilla | — |  |
| `ace9d8d16fc175a909d49b84903004e57ace9a871054e93138ea63953da91237.glb` | base/data/shapes/bricks/4x2cresthigh.dts | v20-vanilla | own-pack only |  |
| `ace9d8d16fc175a909d49b84903004e57ace9a871054e93138ea63953da91237.source.json` | base/data/shapes/bricks/4x2cresthigh.dts (sidecar source.json) | v20-vanilla | — |  |
| `ad5c397fa19f11c129b0384024d8d8004682496b9fdd8eecf872dd4e59bd7a6e.glb` | base/data/shapes/Sharp_Trees/Trees/Palm/Sharp_Palm02.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `ad5c397fa19f11c129b0384024d8d8004682496b9fdd8eecf872dd4e59bd7a6e.source.json` | base/data/shapes/Sharp_Trees/Trees/Palm/Sharp_Palm02.dts (sidecar source.json) | v20-vanilla | — |  |
| `b02f78f2efbdba71b34a31da28ee29c9c17a695034fa4e29c72903033d651ca7.glb` | base/data/shapes/bricks/2x2round.dts | v20-vanilla | own-pack only |  |
| `b02f78f2efbdba71b34a31da28ee29c9c17a695034fa4e29c72903033d651ca7.source.json` | base/data/shapes/bricks/2x2round.dts (sidecar source.json) | v20-vanilla | — |  |
| `b0611acc14efff24ef342e7d4c6f656422745ae51e9c834c52b4072a7292be7b.glb` | base/data/shapes/Sharp_Trees/Trees/Oaks/Sharp_Oak02.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `b0611acc14efff24ef342e7d4c6f656422745ae51e9c834c52b4072a7292be7b.source.json` | base/data/shapes/Sharp_Trees/Trees/Oaks/Sharp_Oak02.dts (sidecar source.json) | v20-vanilla | — |  |
| `b158e9f36f7766defa59dbc992598bddd18fc6388adcbf66d7d4084c31aa58f2.glb` | base/data/shapes/bricks/2x2cresthighcorner.dts | v20-vanilla | own-pack only |  |
| `b158e9f36f7766defa59dbc992598bddd18fc6388adcbf66d7d4084c31aa58f2.source.json` | base/data/shapes/bricks/2x2cresthighcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `b18b844612b4c5c816a85b68759ea759a88e8d960ee17e1cd472ba4e82f5b1ab.clips.json` | Add-Ons/Vehicle_Tank/t_root.dsq | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/b18b844612b4c5c816a85b68759ea759a88e8d960ee17e1cd472ba4e82f5b1ab.clips.json |
| `b18b844612b4c5c816a85b68759ea759a88e8d960ee17e1cd472ba4e82f5b1ab.source.json` | Add-Ons/Vehicle_Tank/t_root.dsq (sidecar source.json) | family: Vehicle_Tank | — |  |
| `b3524569394ff208eb53d8a4d6008cdd61cfbd8f1f951a4a1875b0eb1d8d229e.clips.json` | Add-Ons/Vehicle_Horse/h_spearready.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/b3524569394ff208eb53d8a4d6008cdd61cfbd8f1f951a4a1875b0eb1d8d229e.clips.json |
| `b3524569394ff208eb53d8a4d6008cdd61cfbd8f1f951a4a1875b0eb1d8d229e.source.json` | Add-Ons/Vehicle_Horse/h_spearready.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `b38358fc73f6194659fbd6fb5ef251e09312591e127195675110b2ae98129ba3.brick.json` | base/data/bricks/ramps/1x2rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b38358fc73f6194659fbd6fb5ef251e09312591e127195675110b2ae98129ba3.source.json` | base/data/bricks/ramps/1x2rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `b38f5f227eb84bd4e76d3695146f7f0eea88ca6cb62cb25ba47e2adcc67612c8.glb` | base/data/shapes/bricks/2x2rampcorner.dts | v20-vanilla | own-pack only |  |
| `b38f5f227eb84bd4e76d3695146f7f0eea88ca6cb62cb25ba47e2adcc67612c8.source.json` | base/data/shapes/bricks/2x2rampcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `b39ed46a417dc463947884a77edb8a6d6b90a9124220726319c080a207332649.brick.json` | base/data/bricks/ramps/1x2crestHighEnd.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b39ed46a417dc463947884a77edb8a6d6b90a9124220726319c080a207332649.source.json` | base/data/bricks/ramps/1x2crestHighEnd.blb (sidecar source.json) | v20-vanilla | — |  |
| `b52370c144ab71124dbafd74925628ce28d85ef537d0a3fd7997373f4899c99b.clips.json` | Add-Ons/Vehicle_Horse/h_root.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/b52370c144ab71124dbafd74925628ce28d85ef537d0a3fd7997373f4899c99b.clips.json |
| `b52370c144ab71124dbafd74925628ce28d85ef537d0a3fd7997373f4899c99b.source.json` | Add-Ons/Vehicle_Horse/h_root.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `b5514eaa4029fbef8e404d1732edfcc9740b76a7de1c5b642baa102f8cf1c11f.brick.json` | base/data/bricks/ramps/3x3rampCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b5514eaa4029fbef8e404d1732edfcc9740b76a7de1c5b642baa102f8cf1c11f.source.json` | base/data/bricks/ramps/3x3rampCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `b627bcbe82dc975ae80a6423e5d96fc986534f3ada11a35c9a43e21941b4061f.glb` | base/data/shapes/bricks/pinetree.dts | v20-vanilla | own-pack only |  |
| `b627bcbe82dc975ae80a6423e5d96fc986534f3ada11a35c9a43e21941b4061f.source.json` | base/data/shapes/bricks/pinetree.dts (sidecar source.json) | v20-vanilla | — |  |
| `b6425254b0bcdd8d8de4655ed245ef8036a4323d4d0d192754deaded92307319.clips.json` | Add-Ons/Vehicle_Horse/h_shiftup.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/b6425254b0bcdd8d8de4655ed245ef8036a4323d4d0d192754deaded92307319.clips.json |
| `b6425254b0bcdd8d8de4655ed245ef8036a4323d4d0d192754deaded92307319.source.json` | Add-Ons/Vehicle_Horse/h_shiftup.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `b67d534f37a5f1c4dcb8662264eab2ca37e3f9fddc19a2a867236f2e462609ab.clips.json` | base/data/shapes/player/m_wrench.dsq | v20-vanilla | own-pack only |  |
| `b67d534f37a5f1c4dcb8662264eab2ca37e3f9fddc19a2a867236f2e462609ab.source.json` | base/data/shapes/player/m_wrench.dsq (sidecar source.json) | v20-vanilla | — |  |
| `b699d41d5d4fc1b2c4c61face9649e3c9d65f62100b73a8e56ccfa76dc60d9b4.brick.json` | base/data/bricks/bricks/1x8.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b699d41d5d4fc1b2c4c61face9649e3c9d65f62100b73a8e56ccfa76dc60d9b4.source.json` | base/data/bricks/bricks/1x8.blb (sidecar source.json) | v20-vanilla | — |  |
| `b70e3e283fbf06ba356e95ed6f24cf54f96760bae952db1adcc4a2bfae1eab03.brick.json` | Add-Ons/Brick_Treasure_Chest/treasureChest.blb | family: brick_treasure_chest | own-pack only |  |
| `b70e3e283fbf06ba356e95ed6f24cf54f96760bae952db1adcc4a2bfae1eab03.source.json` | Add-Ons/Brick_Treasure_Chest/treasureChest.blb (sidecar source.json) | family: brick_treasure_chest | — |  |
| `b711a509b48d7959daaf88e67e8bcac5d43ce9cd405e65e4da36e30fa9e92c01.glb` | base/data/shapes/empty.dts | v20-vanilla | own-pack only |  |
| `b711a509b48d7959daaf88e67e8bcac5d43ce9cd405e65e4da36e30fa9e92c01.source.json` | base/data/shapes/empty.dts (sidecar source.json) | v20-vanilla | — |  |
| `b85f71b0037d273e04b0caaea3fbac3abbf162fdb212d6e24137fd5a52647bd0.brick.json` | base/data/bricks/ramps/1x2crestHigh.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b85f71b0037d273e04b0caaea3fbac3abbf162fdb212d6e24137fd5a52647bd0.source.json` | base/data/bricks/ramps/1x2crestHigh.blb (sidecar source.json) | v20-vanilla | — |  |
| `b93f715bc7b1051c28c402d56c464b48db0b832ce94429c708e1fdb78bc409ed.glb` | base/data/shapes/bricks/4x3ramp.dts | v20-vanilla | own-pack only |  |
| `b93f715bc7b1051c28c402d56c464b48db0b832ce94429c708e1fdb78bc409ed.source.json` | base/data/shapes/bricks/4x3ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `b94dd20cdf46572da5d3d72a6d9722e92a5a2c4fcb3882f6c741d170a326c84b.glb` | base/data/shapes/Sharp_Trees/Trees/Maples/Sharp_Maple09.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `b94dd20cdf46572da5d3d72a6d9722e92a5a2c4fcb3882f6c741d170a326c84b.source.json` | base/data/shapes/Sharp_Trees/Trees/Maples/Sharp_Maple09.dts (sidecar source.json) | v20-vanilla | — |  |
| `b9ad4224acbffa5fde5a6de50c7c10dfd59fa7f225e59fb179601af3220bc826.brick.json` | base/data/bricks/ramps/2x2rampPrint.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b9ad4224acbffa5fde5a6de50c7c10dfd59fa7f225e59fb179601af3220bc826.source.json` | base/data/bricks/ramps/2x2rampPrint.blb (sidecar source.json) | v20-vanilla | — |  |
| `b9dc1b8e5a060253ad57f4c41265e269a503ad0a00b575dbc71d11c4a716e08e.brick.json` | base/data/bricks/flats/2x2FPrint.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `b9dc1b8e5a060253ad57f4c41265e269a503ad0a00b575dbc71d11c4a716e08e.source.json` | base/data/bricks/flats/2x2FPrint.blb (sidecar source.json) | v20-vanilla | — |  |
| `bb92864d21ded4939a7267da98e467ee963fbbe2121629d526e67a6189246511.brick.json` | Add-Ons/Brick_Large_Cubes/8x Cube.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `bb92864d21ded4939a7267da98e467ee963fbbe2121629d526e67a6189246511.source.json` | Add-Ons/Brick_Large_Cubes/8x Cube.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `bbc102928050288ac3e9dafb28b142acfd3258eb1ce6f60b6f1ded3edc674e3c.brick.json` | base/data/bricks/ramps/2x2x5rampCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `bbc102928050288ac3e9dafb28b142acfd3258eb1ce6f60b6f1ded3edc674e3c.source.json` | base/data/bricks/ramps/2x2x5rampCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `bc80ebeab53142a324d394947d345150e4d74e806285b4338b2d1f9bdc9faff3.brick.json` | base/data/bricks/bricks/1x16.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `bc80ebeab53142a324d394947d345150e4d74e806285b4338b2d1f9bdc9faff3.source.json` | base/data/bricks/bricks/1x16.blb (sidecar source.json) | v20-vanilla | — |  |
| `bdda696485d5a2952fc27c9d399088fd8e954affbf60beac3f3188618d7ca9ae.brick.json` | base/data/bricks/bricks/1x12.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `bdda696485d5a2952fc27c9d399088fd8e954affbf60beac3f3188618d7ca9ae.source.json` | base/data/bricks/bricks/1x12.blb (sidecar source.json) | v20-vanilla | — |  |
| `bef6577325a0b8bf26bdbc19377deed9270b9d0b93fd42cc084316aecd6e0167.glb` | base/data/shapes/bricks/2x2cresthigh.dts | v20-vanilla | own-pack only |  |
| `bef6577325a0b8bf26bdbc19377deed9270b9d0b93fd42cc084316aecd6e0167.source.json` | base/data/shapes/bricks/2x2cresthigh.dts (sidecar source.json) | v20-vanilla | — |  |
| `bf921185a1f365a038195e06ad710528bffdc99f569180f6d4829244cb8a9371.glb` | Add-Ons/Vehicle_Jeep/jeep.dts | family: Vehicle_Jeep | own-pack only | vehicle_jeep/assets/models/bf921185a1f365a038195e06ad710528bffdc99f569180f6d4829244cb8a9371.glb |
| `bf921185a1f365a038195e06ad710528bffdc99f569180f6d4829244cb8a9371.source.json` | Add-Ons/Vehicle_Jeep/jeep.dts (sidecar source.json) | family: Vehicle_Jeep | — |  |
| `c166f431b56f2a9c5d713ef1acdba4bd1f0a8285969f378012c65b671fe4d65d.brick.json` | base/data/bricks/rounds/2x2round.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c166f431b56f2a9c5d713ef1acdba4bd1f0a8285969f378012c65b671fe4d65d.source.json` | base/data/bricks/rounds/2x2round.blb (sidecar source.json) | v20-vanilla | — |  |
| `c32442736b73f9b23043fc808ad9211265b7aa21759276dbef45489f0cc84943.brick.json` | base/data/bricks/ramps/4x2crestHigh.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c32442736b73f9b23043fc808ad9211265b7aa21759276dbef45489f0cc84943.source.json` | base/data/bricks/ramps/4x2crestHigh.blb (sidecar source.json) | v20-vanilla | — |  |
| `c3d83fa4fa62e9a17183b104d39d9d28b5e270afceb72c47d1e8d38e02db15fd.glb` | base/data/shapes/bricks/1x3rampup.dts | v20-vanilla | own-pack only |  |
| `c3d83fa4fa62e9a17183b104d39d9d28b5e270afceb72c47d1e8d38e02db15fd.source.json` | base/data/shapes/bricks/1x3rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `c4a9de002f58c91b22ff22dd667d74668909ca724570508cdbc4285b95a48b99.brick.json` | base/data/bricks/ramps/2x3ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c4a9de002f58c91b22ff22dd667d74668909ca724570508cdbc4285b95a48b99.source.json` | base/data/bricks/ramps/2x3ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `c4f2643195d1c8ec7a8db8177472d5befc080fa1725bba4a4a142bf580455364.clips.json` | base/data/shapes/player/m_crouchrun.dsq | v20-vanilla | own-pack only |  |
| `c4f2643195d1c8ec7a8db8177472d5befc080fa1725bba4a4a142bf580455364.source.json` | base/data/shapes/player/m_crouchrun.dsq (sidecar source.json) | v20-vanilla | — |  |
| `c5361d1d9099bb27a9a38cc605b06f50c67be74056828dd4dccb4b46d16b2442.brick.json` | base/data/bricks/bricks/4x16.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c5361d1d9099bb27a9a38cc605b06f50c67be74056828dd4dccb4b46d16b2442.source.json` | base/data/bricks/bricks/4x16.blb (sidecar source.json) | v20-vanilla | — |  |
| `c55936af7ed0795391e5c54391b2e8f390251a1860395866c641770b46e7e47c.brick.json` | base/data/bricks/baseplates/48x48F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c55936af7ed0795391e5c54391b2e8f390251a1860395866c641770b46e7e47c.source.json` | base/data/bricks/baseplates/48x48F.blb (sidecar source.json) | v20-vanilla | — |  |
| `c57d7bbb7685887005e54d5708b7932660c6a76f97cd1757d7ac23564327d279.brick.json` | base/data/bricks/flats/8x8F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c57d7bbb7685887005e54d5708b7932660c6a76f97cd1757d7ac23564327d279.source.json` | base/data/bricks/flats/8x8F.blb (sidecar source.json) | v20-vanilla | — |  |
| `c5e4b0bf60a244f2d32a9f891dc8b1cd646784444c2c978b755bec790a7fb39e.glb` | Add-Ons/Vehicle_Jeep/jeeptire.dts | family: Vehicle_Jeep | own-pack only | vehicle_jeep/assets/models/c5e4b0bf60a244f2d32a9f891dc8b1cd646784444c2c978b755bec790a7fb39e.glb |
| `c5e4b0bf60a244f2d32a9f891dc8b1cd646784444c2c978b755bec790a7fb39e.source.json` | Add-Ons/Vehicle_Jeep/jeeptire.dts (sidecar source.json) | family: Vehicle_Jeep | — |  |
| `c61dbe8f3b4667f030b4a7d1ecb02c51806c48698a4bfdddd3ea817ffaaa3d5c.brick.json` | base/data/bricks/ramps/2x2rampUpCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c61dbe8f3b4667f030b4a7d1ecb02c51806c48698a4bfdddd3ea817ffaaa3d5c.source.json` | base/data/bricks/ramps/2x2rampUpCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `c69c0ca808e8867511164050eed2912315e1cb2c5d82a7f9fc86833e169ff58c.glb` | base/data/shapes/bricks/2x2x3rampup.dts | v20-vanilla | own-pack only |  |
| `c69c0ca808e8867511164050eed2912315e1cb2c5d82a7f9fc86833e169ff58c.source.json` | base/data/shapes/bricks/2x2x3rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `c73e81ec0aa79ae9e568d17ea04c89e932521b96ba4edd95c959e9eab6491f1b.brick.json` | base/data/bricks/ramps/4x2crestLow.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `c73e81ec0aa79ae9e568d17ea04c89e932521b96ba4edd95c959e9eab6491f1b.source.json` | base/data/bricks/ramps/4x2crestLow.blb (sidecar source.json) | v20-vanilla | — |  |
| `c7feb8feb202011af66bbd42792d0d9e245ca32b2cfaefd59630764ea7154230.clips.json` | base/data/shapes/player/m_leftrecoil.dsq | v20-vanilla | own-pack only |  |
| `c7feb8feb202011af66bbd42792d0d9e245ca32b2cfaefd59630764ea7154230.source.json` | base/data/shapes/player/m_leftrecoil.dsq (sidecar source.json) | v20-vanilla | — |  |
| `c841977fd417567383b1548cf02e9aa7ae62ddb58a36bedd347d8347fdb219e1.glb` | base/data/shapes/bricks/1x2ramp.dts | v20-vanilla | own-pack only |  |
| `c841977fd417567383b1548cf02e9aa7ae62ddb58a36bedd347d8347fdb219e1.source.json` | base/data/shapes/bricks/1x2ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `c87e40fa49dd758197b407ca18d89618dbfe01100e66db9c1db4457685fd050b.glb` | Add-Ons/Vehicle_Tank/emptywheel.dts | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/c87e40fa49dd758197b407ca18d89618dbfe01100e66db9c1db4457685fd050b.glb |
| `c87e40fa49dd758197b407ca18d89618dbfe01100e66db9c1db4457685fd050b.source.json` | Add-Ons/Vehicle_Tank/emptywheel.dts (sidecar source.json) | family: Vehicle_Tank | — |  |
| `c8c55990b46ac0a93d23de84ca064f9d3f77cc3b5663a6daf6af6408b3d15ac4.clips.json` | base/data/shapes/player/m_shiftup.dsq | v20-vanilla | own-pack only |  |
| `c8c55990b46ac0a93d23de84ca064f9d3f77cc3b5663a6daf6af6408b3d15ac4.source.json` | base/data/shapes/player/m_shiftup.dsq (sidecar source.json) | v20-vanilla | — |  |
| `c9115c4871b879bc8eb7b3107386796593309ba46e112becd7ab1b491f035d0d.glb` | Add-Ons/Map_Tutorial/targetMHit.dts | no folder: Map_Tutorial | own-pack only |  |
| `c9115c4871b879bc8eb7b3107386796593309ba46e112becd7ab1b491f035d0d.source.json` | Add-Ons/Map_Tutorial/targetMHit.dts (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `c98b2827e3ae35ba79da25978cc9b65f10b16d089f703184e1a141bf1145e770.clips.json` | base/data/shapes/player/m_crouchback.dsq | v20-vanilla | own-pack only |  |
| `c98b2827e3ae35ba79da25978cc9b65f10b16d089f703184e1a141bf1145e770.source.json` | base/data/shapes/player/m_crouchback.dsq (sidecar source.json) | v20-vanilla | — |  |
| `ca3a650859cfda7ced65fcb2f6174a57e92f7da4d4e0698b94960f208de4d200.clips.json` | base/data/shapes/player/m_rotccw.dsq | v20-vanilla | own-pack only |  |
| `ca3a650859cfda7ced65fcb2f6174a57e92f7da4d4e0698b94960f208de4d200.source.json` | base/data/shapes/player/m_rotccw.dsq (sidecar source.json) | v20-vanilla | — |  |
| `ca7c8faf433fe64c80cf2581d4af4355f735d1d2daa216c9fd741bfeab011b6b.glb` | Add-Ons/Item_Sports/soccerBall.dts | family: Item_Sports | own-pack only |  |
| `ca7c8faf433fe64c80cf2581d4af4355f735d1d2daa216c9fd741bfeab011b6b.source.json` | Add-Ons/Item_Sports/soccerBall.dts (sidecar source.json) | family: Item_Sports | — |  |
| `cab627af0d68f7b935ec740012f370d45f744985c5f861f1bba40ea1ff9e0b26.source.json` | Add-Ons/Map_Tutorial/tutorial.ter (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `cab627af0d68f7b935ec740012f370d45f744985c5f861f1bba40ea1ff9e0b26.terrain.json` | Add-Ons/Map_Tutorial/tutorial.ter | no folder: Map_Tutorial | base/map-bundle-017/bundle.json×1 |  |
| `ccd184141677434653051b502c8eea373a089878aa44c4468f13ba6faae94a73.glb` | base/data/shapes/bricks/4x2ramp.dts | v20-vanilla | own-pack only |  |
| `ccd184141677434653051b502c8eea373a089878aa44c4468f13ba6faae94a73.source.json` | base/data/shapes/bricks/4x2ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `cded2c86457356899294d596a0013df3ca97582f851fcfb908b6e8ac27f3db91.brick.json` | base/data/bricks/bricks/2x10.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `cded2c86457356899294d596a0013df3ca97582f851fcfb908b6e8ac27f3db91.source.json` | base/data/bricks/bricks/2x10.blb (sidecar source.json) | v20-vanilla | — |  |
| `cedae4d6c3465f6338ca32ee7911c91a1f3a0e4793bcfcadc38aaa9da9a51dbb.clips.json` | Add-Ons/Vehicle_Horse/h_run.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/cedae4d6c3465f6338ca32ee7911c91a1f3a0e4793bcfcadc38aaa9da9a51dbb.clips.json |
| `cedae4d6c3465f6338ca32ee7911c91a1f3a0e4793bcfcadc38aaa9da9a51dbb.source.json` | Add-Ons/Vehicle_Horse/h_run.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `cf3d4324aef1ff7dc4a40c41158790f683bf49d157ca8eddf70d50fb292e2443.brick.json` | base/data/bricks/ramps/1x3rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `cf3d4324aef1ff7dc4a40c41158790f683bf49d157ca8eddf70d50fb292e2443.source.json` | base/data/bricks/ramps/1x3rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `cf74de320dab004588e549325dc25631909d97659d163cdd712d46d2d1f30b90.brick.json` | base/data/bricks/baseplates/16x16F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `cf74de320dab004588e549325dc25631909d97659d163cdd712d46d2d1f30b90.source.json` | base/data/bricks/baseplates/16x16F.blb (sidecar source.json) | v20-vanilla | — |  |
| `d091617f81437248591f28827fe93df6047deca744165868ae15b08049d05acf.brick.json` | Add-Ons/Brick_Halloween/gravestone.blb | family: Brick_Halloween | base/stock-catalog-004/catalog-audit.json×1 |  |
| `d091617f81437248591f28827fe93df6047deca744165868ae15b08049d05acf.source.json` | Add-Ons/Brick_Halloween/gravestone.blb (sidecar source.json) | family: Brick_Halloween | — |  |
| `d0d03d0c3e1b224b33a0f2c3204d0c42a5667570624f6960ae60c885aaa36589.brick.json` | base/data/bricks/rounds/1x1round.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `d0d03d0c3e1b224b33a0f2c3204d0c42a5667570624f6960ae60c885aaa36589.source.json` | base/data/bricks/rounds/1x1round.blb (sidecar source.json) | v20-vanilla | — |  |
| `d17aced100cf94ef5b477c0912f5a230d984cefdbf7b1f9f7530ee0037ffab0c.clips.json` | base/data/shapes/player/m_death1.dsq | v20-vanilla | own-pack only |  |
| `d17aced100cf94ef5b477c0912f5a230d984cefdbf7b1f9f7530ee0037ffab0c.source.json` | base/data/shapes/player/m_death1.dsq (sidecar source.json) | v20-vanilla | — |  |
| `d1a67d984972a7e8e5d3befe0e6a18a96938731641fb2c025e8dbf231a20ee53.clips.json` | Add-Ons/Vehicle_Horse/h_shiftto.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/d1a67d984972a7e8e5d3befe0e6a18a96938731641fb2c025e8dbf231a20ee53.clips.json |
| `d1a67d984972a7e8e5d3befe0e6a18a96938731641fb2c025e8dbf231a20ee53.source.json` | Add-Ons/Vehicle_Horse/h_shiftto.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `d1c91a246ac3d53836db3d4bd49ae0133f9b395a40eb72b5f59e187c6ef1f001.glb` | base/data/shapes/bricks/1x1round.dts | v20-vanilla | own-pack only |  |
| `d1c91a246ac3d53836db3d4bd49ae0133f9b395a40eb72b5f59e187c6ef1f001.source.json` | base/data/shapes/bricks/1x1round.dts (sidecar source.json) | v20-vanilla | — |  |
| `d25c97c70dfa777dfa54f323f705d299f17ade0feebd6af3d35589c5b3c9ceb2.glb` | base/data/shapes/Sharp_Trees/Trees/Scrub_Pines/Sharp_ScrubPine04.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `d25c97c70dfa777dfa54f323f705d299f17ade0feebd6af3d35589c5b3c9ceb2.source.json` | base/data/shapes/Sharp_Trees/Trees/Scrub_Pines/Sharp_ScrubPine04.dts (sidecar source.json) | v20-vanilla | — |  |
| `d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.interior.json` | Add-Ons/Map_Slate/slate.dif | no folder: Map_Slate | base/map-bundle-017/bundle.json×1 |  |
| `d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.source.dif` | Add-Ons/Map_Slate/slate.dif (sidecar source.dif) | no folder: Map_Slate | — |  |
| `d3751c3c7e8a77f0dabb761983a519c34ce37b0b360cd2562ca7864c376b9458.source.json` | Add-Ons/Map_Slate/slate.dif (sidecar source.json) | no folder: Map_Slate | — |  |
| `d3b73227f50a6483b283042e8a67a858229cd3fa6cbb4ed32214f9e23519abb2.brick.json` | base/data/bricks/bricks/1x4x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `d3b73227f50a6483b283042e8a67a858229cd3fa6cbb4ed32214f9e23519abb2.source.json` | base/data/bricks/bricks/1x4x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `d60e7be3b48d70d5b4c8205837518dad7770db10cb3a38ca98b721c87a46fb1f.brick.json` | base/data/bricks/special/pineTree.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `d60e7be3b48d70d5b4c8205837518dad7770db10cb3a38ca98b721c87a46fb1f.source.json` | base/data/bricks/special/pineTree.blb (sidecar source.json) | v20-vanilla | — |  |
| `d68b20884b895a524a46027d530467a89a16ee91b441abf9baf55f725c1aa992.glb` | base/data/shapes/bricks/2x2rampup.dts | v20-vanilla | own-pack only |  |
| `d68b20884b895a524a46027d530467a89a16ee91b441abf9baf55f725c1aa992.source.json` | base/data/shapes/bricks/2x2rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `d759bae5d76a498c8baf17efeaad99068f234e2ac9f39be2e6d01e2fd08a2c73.brick.json` | Add-Ons/Brick_Large_Cubes/32x Cube.blb | no folder: Brick_Large_Cubes | base/stock-catalog-004/catalog-audit.json×1 |  |
| `d759bae5d76a498c8baf17efeaad99068f234e2ac9f39be2e6d01e2fd08a2c73.source.json` | Add-Ons/Brick_Large_Cubes/32x Cube.blb (sidecar source.json) | no folder: Brick_Large_Cubes | — |  |
| `d7a39e6d4d1edc82afef7b5714258b8e0f56482a3d115159c83d0b428c60133e.clips.json` | base/data/shapes/player/m_plant.dsq | v20-vanilla | own-pack only |  |
| `d7a39e6d4d1edc82afef7b5714258b8e0f56482a3d115159c83d0b428c60133e.source.json` | base/data/shapes/player/m_plant.dsq (sidecar source.json) | v20-vanilla | — |  |
| `d8811b867d05cc752691629c3ab18233545ef0fc621b8e41eba0eaf8f8171d83.glb` | base/data/shapes/bricks/2x2crestlowcorner.dts | v20-vanilla | own-pack only |  |
| `d8811b867d05cc752691629c3ab18233545ef0fc621b8e41eba0eaf8f8171d83.source.json` | base/data/shapes/bricks/2x2crestlowcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `d8b0949e508191e994e61f11853ff05dd45c23ffc11e5cfb44a614ef1442b704.brick.json` | base/data/bricks/flats/6x6F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `d8b0949e508191e994e61f11853ff05dd45c23ffc11e5cfb44a614ef1442b704.source.json` | base/data/bricks/flats/6x6F.blb (sidecar source.json) | v20-vanilla | — |  |
| `d9194d1fed73147e803c0d772d5967778f8930de3333e7f7fec37adab38093fd.clips.json` | Add-Ons/Vehicle_Horse/h_armattack.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/d9194d1fed73147e803c0d772d5967778f8930de3333e7f7fec37adab38093fd.clips.json |
| `d9194d1fed73147e803c0d772d5967778f8930de3333e7f7fec37adab38093fd.source.json` | Add-Ons/Vehicle_Horse/h_armattack.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `d987df5e4df26ed4a7dd595b9112b9c61c2ce08f433fabdb80aa7d4d022d6231.glb` | Add-Ons/Item_Key/keyc.dts | family: Item_Key | own-pack only |  |
| `d987df5e4df26ed4a7dd595b9112b9c61c2ce08f433fabdb80aa7d4d022d6231.source.json` | Add-Ons/Item_Key/keyc.dts (sidecar source.json) | family: Item_Key | — |  |
| `d9a701acd1215fbdb752660297163c923ccfe67658cd4568585bfe34537dbea4.glb` | base/data/shapes/bricks/1x2crestlow.dts | v20-vanilla | own-pack only |  |
| `d9a701acd1215fbdb752660297163c923ccfe67658cd4568585bfe34537dbea4.source.json` | base/data/shapes/bricks/1x2crestlow.dts (sidecar source.json) | v20-vanilla | — |  |
| `dac1eab9d506debe650fc5d3b3692edec1bc58c08dc7cc138f6cf3d3a7671e34.glb` | Add-Ons/Weapon_Spear/spear.dts | family: Weapon_Spear | own-pack only |  |
| `dac1eab9d506debe650fc5d3b3692edec1bc58c08dc7cc138f6cf3d3a7671e34.source.json` | Add-Ons/Weapon_Spear/spear.dts (sidecar source.json) | family: Weapon_Spear | — |  |
| `db55ee596952287db56e302e8666f0b3481156ca24ce17e746dc6b9e28b628e0.glb` | base/data/shapes/environment/glassa.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `db55ee596952287db56e302e8666f0b3481156ca24ce17e746dc6b9e28b628e0.source.json` | base/data/shapes/environment/glassa.dts (sidecar source.json) | v20-vanilla | — |  |
| `dbe9de6fb39bf26e5adae0db3ffb9777537e73b6255b2fdc211c74c0e2b22744.glb` | Add-Ons/Projectile_Pong/pongprojectile.dts | family: Projectile_Pong | own-pack only |  |
| `dbe9de6fb39bf26e5adae0db3ffb9777537e73b6255b2fdc211c74c0e2b22744.source.json` | Add-Ons/Projectile_Pong/pongprojectile.dts (sidecar source.json) | family: Projectile_Pong | — |  |
| `de2b3763cc76daa7fff1df9da8aa75b76c332d45b3f692007505c88b4b8b394e.scene.json` | Add-Ons/Map_Bedroom/bedroom.mis | no folder: Map_Bedroom | base/map-bundle-017/bundle.json×1 |  |
| `de2b3763cc76daa7fff1df9da8aa75b76c332d45b3f692007505c88b4b8b394e.source.json` | Add-Ons/Map_Bedroom/bedroom.mis (sidecar source.json) | no folder: Map_Bedroom | — |  |
| `ded5d4af31c0977397cddd00065d921b550fd92c42a8215fa565bdb13cb2812f.glb` | Add-Ons/Vehicle_Tank/tank.dts | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/ded5d4af31c0977397cddd00065d921b550fd92c42a8215fa565bdb13cb2812f.glb |
| `ded5d4af31c0977397cddd00065d921b550fd92c42a8215fa565bdb13cb2812f.source.json` | Add-Ons/Vehicle_Tank/tank.dts (sidecar source.json) | family: Vehicle_Tank | — |  |
| `df4e9e5bcce7502496c2c6a28994eec97358c05ec23d1358cebdd602c0de310e.glb` | base/data/shapes/bricks/2x2x3rampcorner.dts | v20-vanilla | own-pack only |  |
| `df4e9e5bcce7502496c2c6a28994eec97358c05ec23d1358cebdd602c0de310e.source.json` | base/data/shapes/bricks/2x2x3rampcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `e0864262dec328c9f583cfdc0d762badbce174efd5e59492cea1bb893fdef835.brick.json` | base/data/bricks/bricks/2x6x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `e0864262dec328c9f583cfdc0d762badbce174efd5e59492cea1bb893fdef835.source.json` | base/data/bricks/bricks/2x6x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `e0fe91dd9f1ed494b0c6fe51a29aacd69a4ad06ccf18adbe792f526b7799f721.glb` | base/data/shapes/Sharp_Trees/Trees/Scrub_Pines/Sharp_ScrubPine09.dts | v20-vanilla | base/map-bundle-017/bundle.json×1 |  |
| `e0fe91dd9f1ed494b0c6fe51a29aacd69a4ad06ccf18adbe792f526b7799f721.source.json` | base/data/shapes/Sharp_Trees/Trees/Scrub_Pines/Sharp_ScrubPine09.dts (sidecar source.json) | v20-vanilla | — |  |
| `e0fee4dbd0381c7a478a750aa5d50bec732124b2294e88eb914b93151340cae1.glb` | base/data/shapes/bricks/2x2x3rampupcorner.dts | v20-vanilla | own-pack only |  |
| `e0fee4dbd0381c7a478a750aa5d50bec732124b2294e88eb914b93151340cae1.source.json` | base/data/shapes/bricks/2x2x3rampupcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `e1618a4afdc22afa02f26dc68e67098c8b925c7e43ddcad295266b422dcdc513.glb` | Add-Ons/Weapon_Gun/pistol.dts | family: Weapon_Gun | own-pack only |  |
| `e1618a4afdc22afa02f26dc68e67098c8b925c7e43ddcad295266b422dcdc513.source.json` | Add-Ons/Weapon_Gun/pistol.dts (sidecar source.json) | family: Weapon_Gun | — |  |
| `e22ad20a1d19e7aebad6ab1d8bc3046fc43b276fe689d923ed3340a886c3335a.glb` | Add-Ons/Vehicle_Pirate_Cannon/CannonBall.dts | family: Vehicle_Pirate_Cannon | own-pack only | vehicle_pirate_cannon/assets/models/e22ad20a1d19e7aebad6ab1d8bc3046fc43b276fe689d923ed3340a886c3335a.glb |
| `e22ad20a1d19e7aebad6ab1d8bc3046fc43b276fe689d923ed3340a886c3335a.source.json` | Add-Ons/Vehicle_Pirate_Cannon/CannonBall.dts (sidecar source.json) | family: Vehicle_Pirate_Cannon | — |  |
| `e259e45e8a2bb34cc210779c304dce0b657101c089b9d6a5baa5b5e375965005.glb` | base/data/shapes/Hammer.dts | v20-vanilla | own-pack only |  |
| `e259e45e8a2bb34cc210779c304dce0b657101c089b9d6a5baa5b5e375965005.source.json` | base/data/shapes/Hammer.dts (sidecar source.json) | v20-vanilla | — |  |
| `e3e84994876e21d5a9c10b390bc464bf3219a994fa27e239a5d28a527adfc21b.glb` | base/data/shapes/bricks/1x2x5ramp.dts | v20-vanilla | own-pack only |  |
| `e3e84994876e21d5a9c10b390bc464bf3219a994fa27e239a5d28a527adfc21b.source.json` | base/data/shapes/bricks/1x2x5ramp.dts (sidecar source.json) | v20-vanilla | — |  |
| `e436fc6def423e8cc06cb2355a20953fb7f32ba0b24d6bef65d60fd581b339fd.brick.json` | base/data/bricks/bricks/8x16.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `e436fc6def423e8cc06cb2355a20953fb7f32ba0b24d6bef65d60fd581b339fd.source.json` | base/data/bricks/bricks/8x16.blb (sidecar source.json) | v20-vanilla | — |  |
| `e52cbb8c32f31227b26eb54c2c9dd64e31074e82fc1e3d212ae6fcca9fdc02f6.clips.json` | base/data/shapes/player/m_armreadyboth.dsq | v20-vanilla | own-pack only |  |
| `e52cbb8c32f31227b26eb54c2c9dd64e31074e82fc1e3d212ae6fcca9fdc02f6.source.json` | base/data/shapes/player/m_armreadyboth.dsq (sidecar source.json) | v20-vanilla | — |  |
| `e6c523b045d17bce55a48e8d067b00996e2d98873fc6b1e2aa587f06f82a7a7e.clips.json` | Add-Ons/Vehicle_Horse/h_shiftaway.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/e6c523b045d17bce55a48e8d067b00996e2d98873fc6b1e2aa587f06f82a7a7e.clips.json |
| `e6c523b045d17bce55a48e8d067b00996e2d98873fc6b1e2aa587f06f82a7a7e.source.json` | Add-Ons/Vehicle_Horse/h_shiftaway.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `e831d574d6c57a279b21b72ddf699395a6b0eea55d7b3b795a630723d237c128.clips.json` | base/data/shapes/player/m_jump.dsq | v20-vanilla | own-pack only |  |
| `e831d574d6c57a279b21b72ddf699395a6b0eea55d7b3b795a630723d237c128.source.json` | base/data/shapes/player/m_jump.dsq (sidecar source.json) | v20-vanilla | — |  |
| `e864621f292ea66f9a7049587848a7942c53a68a8c0ddd939be0a6d47e11647a.brick.json` | base/data/bricks/flats/4x8F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `e864621f292ea66f9a7049587848a7942c53a68a8c0ddd939be0a6d47e11647a.source.json` | base/data/bricks/flats/4x8F.blb (sidecar source.json) | v20-vanilla | — |  |
| `ea0a6d80acc78d3845526ea7f0376ad5eed28d5548547740b9f2628a748c6678.brick.json` | base/data/bricks/special/vehicleSpawn.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `ea0a6d80acc78d3845526ea7f0376ad5eed28d5548547740b9f2628a748c6678.source.json` | base/data/bricks/special/vehicleSpawn.blb (sidecar source.json) | v20-vanilla | — |  |
| `ea560ede582362474ed5abf42bedc498d21049270cfb98e6b2dec83bc78004de.brick.json` | base/data/bricks/ramps/2x2rampUpPrint.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `ea560ede582362474ed5abf42bedc498d21049270cfb98e6b2dec83bc78004de.source.json` | base/data/bricks/ramps/2x2rampUpPrint.blb (sidecar source.json) | v20-vanilla | — |  |
| `eb7fb8fedce7263537a459e9caa59e92bac8a5865858a4382191eea5a40c9a52.brick.json` | base/data/bricks/rounds/2x2Fround.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `eb7fb8fedce7263537a459e9caa59e92bac8a5865858a4382191eea5a40c9a52.source.json` | base/data/bricks/rounds/2x2Fround.blb (sidecar source.json) | v20-vanilla | — |  |
| `ec8784cb58003de88d33ca976ed42c9767aeae7e52f333066c58d65769d6c89c.brick.json` | base/data/bricks/bricks/1x10.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `ec8784cb58003de88d33ca976ed42c9767aeae7e52f333066c58d65769d6c89c.source.json` | base/data/bricks/bricks/1x10.blb (sidecar source.json) | v20-vanilla | — |  |
| `ed94fb23ccf010834fc9e75b79c463ea80f4f9121d54932990a2c7303f73310f.glb` | base/data/shapes/bricks/2x2rampupcorner.dts | v20-vanilla | own-pack only |  |
| `ed94fb23ccf010834fc9e75b79c463ea80f4f9121d54932990a2c7303f73310f.source.json` | base/data/shapes/bricks/2x2rampupcorner.dts (sidecar source.json) | v20-vanilla | — |  |
| `ee8d8cae3d12525630b7a12aa873c20bf6fcee045d8aa8bec4068111546b3957.glb` | Add-Ons/Map_Tutorial/targetHit.dts | no folder: Map_Tutorial | own-pack only |  |
| `ee8d8cae3d12525630b7a12aa873c20bf6fcee045d8aa8bec4068111546b3957.source.json` | Add-Ons/Map_Tutorial/targetHit.dts (sidecar source.json) | no folder: Map_Tutorial | — |  |
| `f0952f34e5b2b191fd1b6c31fac495d6c54da359f434485b6603cb19b3b5b336.clips.json` | base/data/shapes/player/m_talk.dsq | v20-vanilla | own-pack only |  |
| `f0952f34e5b2b191fd1b6c31fac495d6c54da359f434485b6603cb19b3b5b336.source.json` | base/data/shapes/player/m_talk.dsq (sidecar source.json) | v20-vanilla | — |  |
| `f0a4f960c21500907045c3110caa583a76c220863f46508dcc29f868dc5f0e5a.glb` | Add-Ons/Item_Key/keyb.dts | family: Item_Key | own-pack only |  |
| `f0a4f960c21500907045c3110caa583a76c220863f46508dcc29f868dc5f0e5a.source.json` | Add-Ons/Item_Key/keyb.dts (sidecar source.json) | family: Item_Key | — |  |
| `f1504fe18d590b7a36a9552c51f63e9abbbc8f300d91cb8a9f8f064165938aea.brick.json` | base/data/bricks/flats/2x8F.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f1504fe18d590b7a36a9552c51f63e9abbbc8f300d91cb8a9f8f064165938aea.source.json` | base/data/bricks/flats/2x8F.blb (sidecar source.json) | v20-vanilla | — |  |
| `f159b71a09ce365a30ea47e177a93698f10118574044676451af9d90a5ea23d8.clips.json` | base/data/shapes/player/m_rotcw.dsq | v20-vanilla | own-pack only |  |
| `f159b71a09ce365a30ea47e177a93698f10118574044676451af9d90a5ea23d8.source.json` | base/data/shapes/player/m_rotcw.dsq (sidecar source.json) | v20-vanilla | — |  |
| `f18a6172c225e329c62dd2dda9292564d6c0b57a08961f41d4f001fe1d922023.clips.json` | Add-Ons/Vehicle_Pirate_Cannon/Cannon_look.dsq | family: Vehicle_Pirate_Cannon | own-pack only | vehicle_pirate_cannon/assets/models/f18a6172c225e329c62dd2dda9292564d6c0b57a08961f41d4f001fe1d922023.clips.json |
| `f18a6172c225e329c62dd2dda9292564d6c0b57a08961f41d4f001fe1d922023.source.json` | Add-Ons/Vehicle_Pirate_Cannon/Cannon_look.dsq (sidecar source.json) | family: Vehicle_Pirate_Cannon | — |  |
| `f1ce3ac4299c40cb74dba0fb775d0448f49cf4ad326e5d66b6d5609e0a5d6e1e.brick.json` | base/data/bricks/bricks/2x6x3.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f1ce3ac4299c40cb74dba0fb775d0448f49cf4ad326e5d66b6d5609e0a5d6e1e.source.json` | base/data/bricks/bricks/2x6x3.blb (sidecar source.json) | v20-vanilla | — |  |
| `f1f1ef90b55844836ec2e233f57172e6efa6e209188963f22a909d15319a2540.brick.json` | base/data/bricks/bricks/2x2x3.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f1f1ef90b55844836ec2e233f57172e6efa6e209188963f22a909d15319a2540.source.json` | base/data/bricks/bricks/2x2x3.blb (sidecar source.json) | v20-vanilla | — |  |
| `f2ad3bf4864f156021424bd6b14ba86c7841130680fc257e12fc144a5c96c2ff.brick.json` | base/data/bricks/ramps/1x2x3ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f2ad3bf4864f156021424bd6b14ba86c7841130680fc257e12fc144a5c96c2ff.source.json` | base/data/bricks/ramps/1x2x3ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `f330f0687396093a06d6340057aa197dede75f9c58f91d099a31db505ea3e3d9.clips.json` | base/data/shapes/player/m_activate2.dsq | v20-vanilla | own-pack only |  |
| `f330f0687396093a06d6340057aa197dede75f9c58f91d099a31db505ea3e3d9.source.json` | base/data/shapes/player/m_activate2.dsq (sidecar source.json) | v20-vanilla | — |  |
| `f54233f22361e09896d16a4759cc16214980e94aada1ec1ba4d6d15eefce83c3.glb` | base/data/shapes/bricks/1x2rampup.dts | v20-vanilla | own-pack only |  |
| `f54233f22361e09896d16a4759cc16214980e94aada1ec1ba4d6d15eefce83c3.source.json` | base/data/shapes/bricks/1x2rampup.dts (sidecar source.json) | v20-vanilla | — |  |
| `f5756700e86df757724af20686334d4942823d8470a1e9f50e9587bc362a2942.brick.json` | base/data/bricks/ramps/1x2x5ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f5756700e86df757724af20686334d4942823d8470a1e9f50e9587bc362a2942.source.json` | base/data/bricks/ramps/1x2x5ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `f5ece2600df8854f3a3c0fbd71d5b6639adad6a8cf5b44843c56b54226e090fd.glb` | Add-Ons/Vehicle_Tank/tank_turretDebris.dts | family: Vehicle_Tank | own-pack only | vehicle_tank/assets/models/f5ece2600df8854f3a3c0fbd71d5b6639adad6a8cf5b44843c56b54226e090fd.glb |
| `f5ece2600df8854f3a3c0fbd71d5b6639adad6a8cf5b44843c56b54226e090fd.source.json` | Add-Ons/Vehicle_Tank/tank_turretDebris.dts (sidecar source.json) | family: Vehicle_Tank | — |  |
| `f68341a84e81afd53cfb3beddd0f934714405b5e79b8879ce32d8e7c975b824e.glb` | Add-Ons/Weapon_Bow/arrow.dts | family: Weapon_Bow | own-pack only |  |
| `f68341a84e81afd53cfb3beddd0f934714405b5e79b8879ce32d8e7c975b824e.source.json` | Add-Ons/Weapon_Bow/arrow.dts (sidecar source.json) | family: Weapon_Bow | — |  |
| `f6924938cdba679cb63f242f4014df790907b8e6027ab353daad4674bfcab888.glb` | Add-Ons/Weapon_Gun/bullet.dts | family: Weapon_Gun | own-pack only |  |
| `f6924938cdba679cb63f242f4014df790907b8e6027ab353daad4674bfcab888.source.json` | Add-Ons/Weapon_Gun/bullet.dts (sidecar source.json) | family: Weapon_Gun | — |  |
| `f73c1b0b44c2a1ee1cfaf0290ddc1c3a0c712d5d27ab9b64b1c60ee3dc67d771.brick.json` | base/data/bricks/baseplates/32x32FRoadT.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f73c1b0b44c2a1ee1cfaf0290ddc1c3a0c712d5d27ab9b64b1c60ee3dc67d771.source.json` | base/data/bricks/baseplates/32x32FRoadT.blb (sidecar source.json) | v20-vanilla | — |  |
| `f7724c036144d00fc11766b7ad89930626ef27f62fd12c0951ad916545133492.brick.json` | base/data/bricks/ramps/2x2x5rampUpCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f7724c036144d00fc11766b7ad89930626ef27f62fd12c0951ad916545133492.source.json` | base/data/bricks/ramps/2x2x5rampUpCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `f81935294b178d9489cec8b4b15312535cf8e0753b8d02ef4301ba5bd7fe8ea9.brick.json` | base/data/bricks/ramps/2x2crestLowCorner.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f81935294b178d9489cec8b4b15312535cf8e0753b8d02ef4301ba5bd7fe8ea9.source.json` | base/data/bricks/ramps/2x2crestLowCorner.blb (sidecar source.json) | v20-vanilla | — |  |
| `f8371918bd4630c8a6e49dbf171504e574489a7672a9e88efc3a199cf27abe9c.clips.json` | base/data/shapes/player/m_back.dsq | v20-vanilla | own-pack only |  |
| `f8371918bd4630c8a6e49dbf171504e574489a7672a9e88efc3a199cf27abe9c.source.json` | base/data/shapes/player/m_back.dsq (sidecar source.json) | v20-vanilla | — |  |
| `f85d144d938823ecda14f86a2c20d241b0fd9560877157aadeecf4d6ab9ede6f.brick.json` | base/data/bricks/ramps/1x2x5rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f85d144d938823ecda14f86a2c20d241b0fd9560877157aadeecf4d6ab9ede6f.source.json` | base/data/bricks/ramps/1x2x5rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `f91ed20800a1a4d75fa3bea1064c7c8193d2631606cb0946741ee112a788b273.brick.json` | base/data/bricks/bricks/1x4x4Print.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f91ed20800a1a4d75fa3bea1064c7c8193d2631606cb0946741ee112a788b273.source.json` | base/data/bricks/bricks/1x4x4Print.blb (sidecar source.json) | v20-vanilla | — |  |
| `f9e0636df1f88eb8d0781d18e0ecab89e3e4a004b788f0f93bf9fac69f35991b.brick.json` | base/data/bricks/ramps/2x2rampUp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f9e0636df1f88eb8d0781d18e0ecab89e3e4a004b788f0f93bf9fac69f35991b.source.json` | base/data/bricks/ramps/2x2rampUp.blb (sidecar source.json) | v20-vanilla | — |  |
| `f9f009eb0c66c920d8390cb537a242bb784730d654c01e7f7bf207e6368b58cf.brick.json` | base/data/bricks/special/1x1music.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `f9f009eb0c66c920d8390cb537a242bb784730d654c01e7f7bf207e6368b58cf.source.json` | base/data/bricks/special/1x1music.blb (sidecar source.json) | v20-vanilla | — |  |
| `fa96bbe1946bee63e0ec72a1b8010e9a336bc2f51ddbd0d1421c9a985fcf213e.source.json` | Add-Ons/Map_BedroomDark/bedroomDark.ter (sidecar source.json) | no folder: Map_BedroomDark | — |  |
| `fa96bbe1946bee63e0ec72a1b8010e9a336bc2f51ddbd0d1421c9a985fcf213e.terrain.json` | Add-Ons/Map_BedroomDark/bedroomDark.ter | no folder: Map_BedroomDark | base/map-bundle-017/bundle.json×1 |  |
| `fad18c54fa7beb2e5ff4cb0360b5cd9eb1e111d07ab0cd616ba32f1808eb6a0a.clips.json` | Add-Ons/Vehicle_Horse/h_rotccw.dsq | family: Vehicle_Horse | own-pack only | vehicle_horse/assets/models/fad18c54fa7beb2e5ff4cb0360b5cd9eb1e111d07ab0cd616ba32f1808eb6a0a.clips.json |
| `fad18c54fa7beb2e5ff4cb0360b5cd9eb1e111d07ab0cd616ba32f1808eb6a0a.source.json` | Add-Ons/Vehicle_Horse/h_rotccw.dsq (sidecar source.json) | family: Vehicle_Horse | — |  |
| `fb2c87684c3cc710ac12a63f9a40437f5b86b5cc04afe8cb7f09d028f2372cf1.glb` | Add-Ons/Item_Sports/football.dts | family: Item_Sports | own-pack only |  |
| `fb2c87684c3cc710ac12a63f9a40437f5b86b5cc04afe8cb7f09d028f2372cf1.source.json` | Add-Ons/Item_Sports/football.dts (sidecar source.json) | family: Item_Sports | — |  |
| `fc5456149b43d4fa44922756dfe3db8437f4da4a545745b14bc63fb5a56c4c33.clips.json` | base/data/shapes/player/m_run.dsq | v20-vanilla | own-pack only |  |
| `fc5456149b43d4fa44922756dfe3db8437f4da4a545745b14bc63fb5a56c4c33.source.json` | base/data/shapes/player/m_run.dsq (sidecar source.json) | v20-vanilla | — |  |
| `fd5704ffb847e2a2f65602b7da2d48477af6986b3140b9d5ea73e4cae04734a5.clips.json` | base/data/shapes/player/m_armreadyleft.dsq | v20-vanilla | own-pack only |  |
| `fd5704ffb847e2a2f65602b7da2d48477af6986b3140b9d5ea73e4cae04734a5.source.json` | base/data/shapes/player/m_armreadyleft.dsq (sidecar source.json) | v20-vanilla | — |  |
| `fe09634b45490bd05c51dd0755904bb6171b3e5bc1d7de1e73f1b8715693f894.brick.json` | base/data/bricks/bricks/1x1x5.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `fe09634b45490bd05c51dd0755904bb6171b3e5bc1d7de1e73f1b8715693f894.source.json` | base/data/bricks/bricks/1x1x5.blb (sidecar source.json) | v20-vanilla | — |  |
| `fe3a13e5f14233edc68fb772049bc7f175b5a986e38e06b9b9e5626162048f6e.brick.json` | base/data/bricks/ramps/4x2ramp.blb | v20-vanilla | base/stock-catalog-004/catalog-audit.json×1 |  |
| `fe3a13e5f14233edc68fb772049bc7f175b5a986e38e06b9b9e5626162048f6e.source.json` | base/data/bricks/ramps/4x2ramp.blb (sidecar source.json) | v20-vanilla | — |  |
| `manifest.json` | — | bri-native | — |  |

</details>

<details><summary>`stock-catalog-004` — 3 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `catalog-audit.json` | — | bri-native | — |  |
| `native-collisions.json` | — | bri-native | — |  |
| `stock-catalog.json` | — | bri-native | — |  |

</details>

<details><summary>`tutorial-pack-003` — 17 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `0ece85fb408de66e7952026aaabd39326977bef7fb296ccc7749d5ddde0527ae.png` | red.png | v20-derived | own-pack only |  |
| `1378fdc51cbec1c57c2dd680e70bc6b030d27c645eb00650d34e0b198db4269d.world.json` | part1 | v20-derived | own-pack only |  |
| `1d4a0711cf0e0ceaeb195f778f614c3961b6ac0ae21b9996cb7fac376a7f3fc2.png` | m1.target.png | v20-derived | own-pack only |  |
| `3aa09d55b33956a4451a415d3af66f4efeca14e25654abc11a3b4d5c803b6762.world.json` | part2 | v20-derived | own-pack only |  |
| `70d358c7ca4bffb70fdf343773b0903fac962116f0bf100716405a972c1a182b.glb` | v20/add-ons/map_tutorial/targetmhit.dts | v20-derived | own-pack only |  |
| `74828d9c6fb4b7a4f5eec7bb7624b032174245b5e5cbb5303c47073deaee8555.png` | base.target.png | v20-derived | own-pack only |  |
| `80a14ba3473d5c4678c4c1b9e055d257e590a469889fdbb4653ff4961e0ae3be.png` | m3.target.png | v20-derived | own-pack only |  |
| `835741a345540513f9216c7c0bc93d18647e96dc4bf4fda8fd614dd263354963.png` | gray50.png | v20-derived | base/item-presentation-pack-010/presentation.json×1 |  |
| `a85ba066c2ec95580a1719311e679d6d5c9044fca094fba2fe7ca627c5508787.png` | m2.target.png | v20-derived | own-pack only |  |
| `af3575f36b191020feb6dafaef6c3166cf3fadbf8be87878eb54fd77b5b4d531.glb` | v20/add-ons/map_tutorial/target.dts | v20-derived | own-pack only |  |
| `b3719855cdc4cb6d7ea55e7b65860ddf41aeb48e78ddb733fd0b3a5e8d7ac9a1.glb` | v20/add-ons/map_tutorial/targetm.dts | v20-derived | own-pack only |  |
| `cbff88214ab4c41fd9b7d8188c191b7bb2c165a45bbd8540e238973ba493733d.glb` | v20/add-ons/map_tutorial/targethit.dts | v20-derived | own-pack only |  |
| `d78c33d7dd867a529717fdd421309517c9420c8bd02fd1b718a1057f92c51e3c.png` | white.png | v20-derived | own-pack only |  |
| `f9e7b6c5074d5821f66c622249394b3ec9daa522cd975460a04b054c862781b6.jpg` | brown.jpg | v20-derived | own-pack only |  |
| `provenance/da168944ee26573d8382477e1dfc5c0870c7252b54db2409e40a140b06b3c312.source.txt` | tutorial target-setup source (copy) | v20-derived | — |  |
| `report.json` | — | bri-native | — |  |
| `tutorial.json` | — | bri-native | — |  |

</details>

<details><summary>`ui-pack-005` — 590 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `conversion-manifest.json` | — | bri-native | — |  |
| `fonts/arial_12_0.png` | — | bri-native | — |  |
| `fonts/arial_13_0.png` | — | bri-native | — |  |
| `fonts/arial_14_0.png` | — | bri-native | — |  |
| `fonts/arial_16_0.png` | — | bri-native | — |  |
| `fonts/arial_18_0.png` | — | bri-native | — |  |
| `fonts/arial_24_0.png` | — | bri-native | — |  |
| `fonts/arial_28_0.png` | — | bri-native | — |  |
| `fonts/arial_32_0.png` | — | bri-native | — |  |
| `fonts/arial_34_0.png` | — | bri-native | — |  |
| `fonts/arial_34_1.png` | — | bri-native | — |  |
| `fonts/arial_36_0.png` | — | bri-native | — |  |
| `fonts/arial_36_1.png` | — | bri-native | — |  |
| `fonts/arial_bold_14_0.png` | — | bri-native | — |  |
| `fonts/arial_bold_16_0.png` | — | bri-native | — |  |
| `fonts/arial_bold_18_0.png` | — | bri-native | — |  |
| `fonts/arial_bold_20_0.png` | — | bri-native | — |  |
| `fonts/arial_bold_26_0.png` | — | bri-native | — |  |
| `fonts/arial_bold_italic_16_0.png` | — | bri-native | — |  |
| `fonts/book_antiqua_22_0.png` | — | bri-native | — |  |
| `fonts/impact_18_0.png` | — | bri-native | — |  |
| `fonts/lucida_console_12_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_16_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_18_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_20_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_22_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_24_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_26_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_28_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_30_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_32_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_34_0.png` | — | bri-native | — |  |
| `fonts/palatino_linotype_36_0.png` | — | bri-native | — |  |
| `fonts/verdana_12_0.png` | — | bri-native | — |  |
| `fonts/verdana_13_0.png` | — | bri-native | — |  |
| `fonts/verdana_bold_10_0.png` | — | bri-native | — |  |
| `fonts/verdana_bold_12_0.png` | — | bri-native | — |  |
| `fonts/verdana_bold_13_0.png` | — | bri-native | — |  |
| `fonts/verdana_bold_14_0.png` | — | bri-native | — |  |
| `fonts/verdana_bold_15_0.png` | — | bri-native | — |  |
| `fonts/verdana_bold_18_0.png` | — | bri-native | — |  |
| `fonts/verdana_italic_12_0.png` | — | bri-native | — |  |
| `images/add-ons/brick_arch/1x3 arch up.png` | — | bri-native | — | brick_arch/assets/textures/1x3 arch up.png, brick_arch/assets/brick-catalog/icons/1x3 arch up.png |
| `images/add-ons/brick_arch/1x3 arch.png` | — | bri-native | — | brick_arch/assets/textures/1x3 arch.png, brick_arch/assets/brick-catalog/icons/1x3 arch.png |
| `images/add-ons/brick_arch/1x4 arch up.png` | — | bri-native | — | brick_arch/assets/textures/1x4 arch up.png, brick_arch/assets/brick-catalog/icons/1x4 arch up.png |
| `images/add-ons/brick_arch/1x4 arch.png` | — | bri-native | — | brick_arch/assets/textures/1x4 arch.png, brick_arch/assets/brick-catalog/icons/1x4 arch.png |
| `images/add-ons/brick_arch/1x5 arch up.png` | — | bri-native | — | brick_arch/assets/textures/1x5 arch up.png, brick_arch/assets/brick-catalog/icons/1x5 arch up.png |
| `images/add-ons/brick_arch/1x5 arch.png` | — | bri-native | — | brick_arch/assets/textures/1x5 arch.png, brick_arch/assets/brick-catalog/icons/1x5 arch.png |
| `images/add-ons/brick_arch/1x6x1 arch up.png` | — | bri-native | — | brick_arch/assets/textures/1x6x1 arch up.png, brick_arch/assets/brick-catalog/icons/1x6x1 arch up.png |
| `images/add-ons/brick_arch/1x6x1 arch.png` | — | bri-native | — | brick_arch/assets/textures/1x6x1 arch.png, brick_arch/assets/brick-catalog/icons/1x6x1 arch.png |
| `images/add-ons/brick_arch/1x6x2 arch up.png` | — | bri-native | — | brick_arch/assets/textures/1x6x2 arch up.png, brick_arch/assets/brick-catalog/icons/1x6x2 arch up.png |
| `images/add-ons/brick_arch/1x6x2 arch.png` | — | bri-native | — | brick_arch/assets/textures/1x6x2 arch.png, brick_arch/assets/brick-catalog/icons/1x6x2 arch.png |
| `images/add-ons/brick_arch/1x8 arch up.png` | — | bri-native | — | brick_arch/assets/textures/1x8 arch up.png, brick_arch/assets/brick-catalog/icons/1x8 arch up.png |
| `images/add-ons/brick_arch/1x8 arch.png` | — | bri-native | — | brick_arch/assets/textures/1x8 arch.png, brick_arch/assets/brick-catalog/icons/1x8 arch.png |
| `images/add-ons/brick_checkpoint/checkpoint.png` | — | bri-native | — |  |
| `images/add-ons/brick_halloween/gravestone.png` | — | bri-native | — | brick_halloween/assets/textures/2d494171be420b7b3195b019.png |
| `images/add-ons/brick_halloween/pumpkin.png` | — | bri-native | — | brick_halloween/assets/textures/83a978323ec0153b1fb68874.png |
| `images/add-ons/brick_large_cubes/16x cube.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/32x cube.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/32x water.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/4x cube.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/64x cube.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/8x cube.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/8x rapids.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/8x river.png` | — | bri-native | — |  |
| `images/add-ons/brick_large_cubes/8x water.png` | — | bri-native | — |  |
| `images/add-ons/brick_teledoor/teledoor.png` | — | bri-native | — |  |
| `images/add-ons/brick_treasure_chest/treasure chest.png` | — | bri-native | — |  |
| `images/add-ons/brick_v15/1x4x2 bars.png` | — | bri-native | — | brick_v15/assets/textures/1x4x2 bars.png, brick_v15/assets/brick-catalog/icons/1x4x2 bars.png |
| `images/add-ons/brick_v15/1x4x2 picket.png` | — | bri-native | — | brick_v15/assets/textures/1x4x2 picket.png, brick_v15/assets/brick-catalog/icons/1x4x2 picket.png |
| `images/add-ons/brick_v15/2x2 corner.png` | — | bri-native | — | brick_v15/assets/textures/2x2 corner.png, brick_v15/assets/brick-catalog/icons/2x2 corner.png |
| `images/add-ons/brick_v15/8x8 grill.png` | — | bri-native | — | brick_v15/assets/textures/8x8 grill.png, brick_v15/assets/brick-catalog/icons/8x8 grill.png |
| `images/add-ons/decal_default/thumbs/medieval-eagle.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/medieval-lion.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/medieval-orly.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/medieval-rider.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/medieval-tunic.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/medieval-yarly.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/meme-mongler.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/mod-army.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/mod-daredevil.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/mod-pilot.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/mod-police.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/mod-prisoner.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/mod-suit.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/space-nasa.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/space-new.png` | — | bri-native | — |  |
| `images/add-ons/decal_default/thumbs/space-old.png` | — | bri-native | — |  |
| `images/add-ons/decal_hoodie/thumbs/hoodie.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/alyx.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/archer.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/chef.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/dknight.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/drkleiner.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/hczombie.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/knight.png` | — | bri-native | — |  |
| `images/add-ons/decal_jirue/thumbs/linktunic.png` | — | bri-native | — |  |
| `images/add-ons/decal_worm/thumbs/worm-sweater.png` | — | bri-native | — |  |
| `images/add-ons/decal_worm/thumbs/worm_engineer.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/asciiterror.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memeblockmongler.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memecats.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memedesu.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memegrinman.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memehappy.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memepbear.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/memeyaranika.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyblonde.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileycreepy.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyevil1.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyevil2.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyfemale1.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyold.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileypirate1.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileypirate2.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileypirate3.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyredbeard.png` | — | bri-native | — |  |
| `images/add-ons/face_default/thumbs/smileyredbeard2.png` | — | bri-native | — |  |
| `images/add-ons/face_jirue/thumbs/brownsmiley.png` | — | bri-native | — |  |
| `images/add-ons/face_jirue/thumbs/chefsmiley.png` | — | bri-native | — |  |
| `images/add-ons/face_jirue/thumbs/kleinersmiley.png` | — | bri-native | — |  |
| `images/add-ons/face_jirue/thumbs/male07smiley.png` | — | bri-native | — |  |
| `images/add-ons/face_jirue/thumbs/orc.png` | — | bri-native | — |  |
| `images/add-ons/face_mythbusters/thumbs/adamsavage.png` | — | bri-native | — |  |
| `images/add-ons/face_mythbusters/thumbs/jamie.png` | — | bri-native | — |  |
| `images/add-ons/map_bedroom/bedroom.jpg` | — | bri-native | — |  |
| `images/add-ons/map_bedroomdark/bedroomdark.jpg` | — | bri-native | — |  |
| `images/add-ons/map_construct/construct.jpg` | — | bri-native | — |  |
| `images/add-ons/map_destruct/destruct.jpg` | — | bri-native | — |  |
| `images/add-ons/map_halloween_slate/halloweenslate.jpg` | — | bri-native | — |  |
| `images/add-ons/map_kitchen/kitchen.jpg` | — | bri-native | — |  |
| `images/add-ons/map_kitchendark/kitchendark.jpg` | — | bri-native | — |  |
| `images/add-ons/map_skylands/skylands.jpg` | — | bri-native | — |  |
| `images/add-ons/map_slate/slate.jpg` | — | bri-native | — |  |
| `images/add-ons/map_slate_desert/slatedesert.jpg` | — | bri-native | — |  |
| `images/add-ons/map_slate_sea_revised/slatesearevised.jpg` | — | bri-native | — |  |
| `images/add-ons/map_slate_storm_revised/slatestormrevised.jpg` | — | bri-native | — |  |
| `images/add-ons/map_slopes/slopes.jpg` | — | bri-native | — |  |
| `images/add-ons/map_tutorial/tutorial.jpg` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_blpremote/icons/blp.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_blpremote/icons/tvremote.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/blank.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/caution1.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/chip1.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/computer1.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/controller.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/keyboard.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/letter1.png` | — | bri-native | — |  |
| `images/add-ons/print_1x2f_default/icons/vent.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/arrow.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/blank.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/cautiontriangle.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/circle.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/handicap.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/square.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2f_default/icons/vent.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_default/icons/medical1.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_default/icons/monitor1.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_default/icons/monitor2.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_default/icons/phone.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_default/icons/radar1.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_default/icons/vent.png` | — | bri-native | — |  |
| `images/add-ons/print_2x2r_monitor3/icons/monitor3.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-and.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-apostrophe.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-asterisk.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-at.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-bang.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-caret.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-dollar.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-equals.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-greater_than.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-less_than.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-minus.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-percent.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-period.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-plus.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-pound.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-qmark.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/-space.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/0.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/1.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/2.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/3.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/4.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/5.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/6.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/7.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/8.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/9.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/a.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/b.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/c.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/d.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/e.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/f.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/g.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/h.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/i.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/j.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/k.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/l.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/m.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/n.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/o.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/p.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/q.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/r.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/s.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/t.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/u.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/v.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/w.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/x.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/y.png` | — | bri-native | — |  |
| `images/add-ons/print_letters_default/icons/z.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowleft_d.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowleft_h.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowleft_i.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowleft_n.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowright_d.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowright_h.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowright_i.png` | — | bri-native | — |  |
| `images/base/client/ui/arrowright_n.png` | — | bri-native | — |  |
| `images/base/client/ui/authbar.png` | — | bri-native | — |  |
| `images/base/client/ui/authbarfail.png` | — | bri-native | — |  |
| `images/base/client/ui/authbarwin.png` | — | bri-native | — |  |
| `images/base/client/ui/avatarbg.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/accent/plume.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/accent/septplume.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/accent/triplume.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/accent/visor.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/chest/chest.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/chest/femchest.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/bicorn.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/cophat.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/flarehelmet.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/helmet.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/knithat.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/pointyhelmet.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hat/scouthat.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hip/pants.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/hip/skirthip.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/larm/larm.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/larm/larmslim.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/lhand/lhand.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/lhand/lhook.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/lleg/lpeg.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/lleg/lshoe.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/none.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/pack/armor.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/pack/bucket.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/pack/cape.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/pack/pack.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/pack/quiver.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/pack/tank.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/rarm/rarm.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/rarm/rarmslim.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/rhand/rhand.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/rhand/rhook.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/rleg/rpeg.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/rleg/rshoe.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/secondpack/epaulets.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/secondpack/epauletsranka.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/secondpack/epauletsrankb.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/secondpack/epauletsrankc.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/secondpack/epauletsrankd.png` | — | bri-native | — |  |
| `images/base/client/ui/avataricons/secondpack/shoulderpads.png` | — | bri-native | — |  |
| `images/base/client/ui/bar1.png` | — | bri-native | — |  |
| `images/base/client/ui/blockscroll.png` | — | bri-native | — |  |
| `images/base/client/ui/blockwindow.png` | — | bri-native | — |  |
| `images/base/client/ui/bluehudleftcorner.png` | — | bri-native | — |  |
| `images/base/client/ui/bluehudrightcorner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickactive.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-25 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-25 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-25 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-45 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-45 ramp 2x print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-45 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-45 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-72 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-72 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-72 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-80 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-80 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/-80 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/10x10.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/10x20.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/12x24.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/16x16 base.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/16x32 base.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1 cone.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1 print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1 round.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x10.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x10f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x12.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x12f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x12x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x16.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x16f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1f print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1f round.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x1x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x2.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x2f print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x2f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x2x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x3.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x3f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x3x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x4.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x4f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x4x2 fence.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x4x4 print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x4x5 window.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x4x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x6.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x6f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x6x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x8.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/1x8f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 crest 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 crest 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 crest 4x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 crest corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 crest end.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 ramp 4x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/25 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x10.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x10f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x12x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2 disc.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2 round.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2f print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2f round.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2x2 cone.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2x3.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2x5 lattice.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x2x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x3.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x3f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x3x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x4.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x4f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x4x3.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x4x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x6.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x6f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x6x3.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x6x5.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x8.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/2x8f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/32x32 base.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/32x32 road c.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/32x32 road t.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/32x32 road x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/32x32 road.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 crest 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 crest 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 crest 4x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 crest corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 crest end.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 ramp 2x print.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 ramp 4x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/45 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/48x48 base.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x10.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x10f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x12.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x12f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x16.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x16f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x4.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x4f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x6.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x6f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x8.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/4x8f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/64x64 base.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/6x10f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/6x12f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/6x16f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/6x24f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/6x6f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/6x8f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/72 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/72 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/72 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/80 ramp 1x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/80 ramp 2x.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/80 ramp corner.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/8x16.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/8x16f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/8x8.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/8x8f.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/brickiconactive.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/brickiconbg.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/brickiconbtn_d.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/brickiconbtn_h.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/brickiconbtn_i.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/brickiconbtn_n.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/castle wall.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/music brick.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/pine tree.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/spawn point.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/unknown.png` | — | bri-native | — |  |
| `images/base/client/ui/brickicons/vehicle spawn.png` | — | bri-native | — |  |
| `images/base/client/ui/btnabout_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnabout_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnabout_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnabout_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btncolor_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btncolor_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btncolor_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btncolor_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btncredits_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btncredits_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btncredits_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btncredits_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecal_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecal_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecal_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecal_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecala_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecala_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecala_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecala_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btndecalbg.png` | — | bri-native | — |  |
| `images/base/client/ui/btndemos_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btndemos_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btndemos_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btndemos_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnjoingame_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnjoingame_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnjoingame_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnjoingame_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnoptions_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnoptions_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnoptions_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnoptions_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnpartcolor_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnpartcolor_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnpartcolor_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnpartcolor_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnplayer_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnplayer_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnplayer_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnplayer_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnprint_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnprint_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnprint_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnprint_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnquit_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnquit_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnquit_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnquit_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btnstartserver_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btnstartserver_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btnstartserver_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btnstartserver_n.png` | — | bri-native | — |  |
| `images/base/client/ui/btntutorial_d.png` | — | bri-native | — |  |
| `images/base/client/ui/btntutorial_h.png` | — | bri-native | — |  |
| `images/base/client/ui/btntutorial_i.png` | — | bri-native | — |  |
| `images/base/client/ui/btntutorial_n.png` | — | bri-native | — |  |
| `images/base/client/ui/button1_d.png` | — | bri-native | — |  |
| `images/base/client/ui/button1_h.png` | — | bri-native | — |  |
| `images/base/client/ui/button1_i.png` | — | bri-native | — |  |
| `images/base/client/ui/button1_n.png` | — | bri-native | — |  |
| `images/base/client/ui/button2_d.png` | — | bri-native | — |  |
| `images/base/client/ui/button2_h.png` | — | bri-native | — |  |
| `images/base/client/ui/button2_i.png` | — | bri-native | — |  |
| `images/base/client/ui/button2_n.png` | — | bri-native | — |  |
| `images/base/client/ui/buynowb_d.png` | — | bri-native | — |  |
| `images/base/client/ui/buynowb_h.png` | — | bri-native | — |  |
| `images/base/client/ui/buynowb_i.png` | — | bri-native | — |  |
| `images/base/client/ui/buynowb_n.png` | — | bri-native | — |  |
| `images/base/client/ui/buynoww_d.png` | — | bri-native | — |  |
| `images/base/client/ui/buynoww_h.png` | — | bri-native | — |  |
| `images/base/client/ui/buynoww_i.png` | — | bri-native | — |  |
| `images/base/client/ui/buynoww_n.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/blueribbon.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/bomb.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/car.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/carexplosion.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/crater.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/generic.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/hammer.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/skull.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/splat.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/star.png` | — | bri-native | — |  |
| `images/base/client/ui/ci/trophy.png` | — | bri-native | — |  |
| `images/base/client/ui/colorframe.png` | — | bri-native | — |  |
| `images/base/client/ui/crosshair.png` | — | bri-native | — |  |
| `images/base/client/ui/cur_3darrow.png` | — | bri-native | — |  |
| `images/base/client/ui/decalframe.png` | — | bri-native | — |  |
| `images/base/client/ui/decalradio.png` | — | bri-native | — |  |
| `images/base/client/ui/demobanner.png` | — | bri-native | — |  |
| `images/base/client/ui/fxblink.png` | — | bri-native | — |  |
| `images/base/client/ui/fxchrome.png` | — | bri-native | — |  |
| `images/base/client/ui/fxglow.png` | — | bri-native | — |  |
| `images/base/client/ui/fxjello.png` | — | bri-native | — |  |
| `images/base/client/ui/fxpearl.png` | — | bri-native | — |  |
| `images/base/client/ui/fxrainbow.png` | — | bri-native | — |  |
| `images/base/client/ui/fxstable.png` | — | bri-native | — |  |
| `images/base/client/ui/fxswirl.png` | — | bri-native | — |  |
| `images/base/client/ui/gglogo150.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_00.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_01.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_02.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_03.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_04.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_05.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_06.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_07.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_08.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_09.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_10.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_11.png` | — | bri-native | — |  |
| `images/base/client/ui/ghosting_12.png` | — | bri-native | — |  |
| `images/base/client/ui/halfscroll.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/hammer.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/itemactive.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/printer.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/toolbg.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/toollabelbg.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/wand.png` | — | bri-native | — |  |
| `images/base/client/ui/itemicons/wrench.png` | — | bri-native | — |  |
| `images/base/client/ui/lagicon.png` | — | bri-native | — |  |
| `images/base/client/ui/paintactive.png` | — | bri-native | — |  |
| `images/base/client/ui/paintlabel.png` | — | bri-native | — |  |
| `images/base/client/ui/paintlabelbg.png` | — | bri-native | — |  |
| `images/base/client/ui/paintlabelbgloop.png` | — | bri-native | — |  |
| `images/base/client/ui/paintlabeltop.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_buried.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_float.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_flood.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_limit.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_overlap.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_stuck.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_toofar.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_tooloud.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors/planterror_unstable.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_buried.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_float.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_flood.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_limit.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_overlap.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_stuck.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_teams.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_toofar.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_tooloud.png` | — | bri-native | — |  |
| `images/base/client/ui/planterrors_small/planterror_unstable.png` | — | bri-native | — |  |
| `images/base/client/ui/supershift.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1_d.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1_h.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1_i.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1_n.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1use_d.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1use_h.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1use_i.png` | — | bri-native | — |  |
| `images/base/client/ui/tab1use_n.png` | — | bri-native | — |  |
| `images/base/client/ui/title.png` | — | bri-native | — |  |
| `images/base/client/ui/torquecheck.png` | — | bri-native | — |  |
| `images/base/client/ui/torquemenu.png` | — | bri-native | — |  |
| `images/base/client/ui/torqueradio.png` | — | bri-native | — |  |
| `images/base/data/missions/default.jpg` | — | bri-native | — |  |
| `images/base/data/missions/detail1.png` | — | bri-native | — |  |
| `images/base/data/shapes/player/decals/thumbs/aaa-none.png` | — | bri-native | — |  |
| `images/base/data/shapes/player/faces/thumbs/smiley.png` | — | bri-native | — |  |
| `images/screenshots/acmcity.jpg` | — | bri-native | — |  |
| `images/screenshots/artilleryattack.jpg` | — | bri-native | — |  |
| `images/screenshots/blpetrol.jpg` | — | bri-native | — |  |
| `images/screenshots/firestation.jpg` | — | bri-native | — |  |
| `images/screenshots/glasselevators.jpg` | — | bri-native | — |  |
| `images/screenshots/icepalace.jpg` | — | bri-native | — |  |
| `images/screenshots/island.jpg` | — | bri-native | — |  |
| `images/screenshots/maze.jpg` | — | bri-native | — |  |
| `images/screenshots/nighttitanic.jpg` | — | bri-native | — |  |
| `images/screenshots/parthenon.jpg` | — | bri-native | — |  |
| `ui-pack.json` | — | bri-native | — |  |

</details>

<details><summary>`vehicles-pack-012` — 1 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `vehicles.json` | — | bri-native | — |  |

</details>

<details><summary>`weapon-debris-pack-004` — 7 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `models/v20.weapon_debris.gun_shell.glb` | — | v20-derived | — |  |
| `models/v20.weapon_debris.gun_shell.source.json` | — | v20-derived | — |  |
| `models/v20.weapon_debris.rocket_explosion_sphere.glb` | — | v20-derived | — |  |
| `models/v20.weapon_debris.rocket_explosion_sphere.source.json` | — | v20-derived | — |  |
| `pack.json` | — | bri-native | — |  |
| `textures/gun_black50.png` | — | bri-native | — | weapon_bow/assets/textures/7130d432600d09e7b888abc5.png, weapon_bow/assets/textures/7130d432600d09e7b888abc5681964d68b90b778129d95497ab12d1e56228141.png… |
| `textures/gun_yellow.png` | — | bri-native | — | weapon_gun/assets/textures/9b2376b166050a20acdff35f.png, weapon_gun/assets/textures/9b2376b166050a20acdff35f832aaec5fdc76eff678138fc36fddf6eaecfbea7.png… |

</details>

<details><summary>`weapons-pack-009` — 31 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `jet-audio-attribution.txt` | — | bri-native | — |  |
| `shapes/0b8bee753b2d2b5c7e031cdf.glb` | base/data/shapes/wand.dts | v20-vanilla | own-pack only |  |
| `shapes/65d6be95e4021f13c7f35d38.glb` | base/data/shapes/brickWeapon.dts | v20-vanilla | own-pack only |  |
| `shapes/6c5f796c1fe9ca9b2ac7c366.glb` | base/data/shapes/empty.dts | v20-vanilla | own-pack only |  |
| `shapes/86adadd56bcc64907c730eea.glb` | base/data/shapes/spraycan.dts | v20-vanilla | own-pack only |  |
| `shapes/8abc52f0044fe201e34bcaac.glb` | base/data/shapes/Hammer.dts | v20-vanilla | own-pack only |  |
| `shapes/95fdb7203a5134972f3c7b81.glb` | base/data/shapes/transspraycan.dts | v20-vanilla | own-pack only |  |
| `shapes/9b74b7bfbbbba10b17e7a793.glb` | base/data/shapes/printGun.dts | v20-vanilla | own-pack only |  |
| `shapes/d97c76e0b5e65ed8f6f987ab.glb` | base/data/shapes/wrench.dts | v20-vanilla | own-pack only |  |
| `sounds/blockhead/jet.wav` | — | bri-native | — |  |
| `sounds/blockhead/land_01.wav` | — | bri-native | — |  |
| `sounds/blockhead/step_01.wav` | — | bri-native | — |  |
| `sounds/blockhead/step_02.wav` | — | bri-native | — |  |
| `sounds/blockhead/step_03.wav` | — | bri-native | — |  |
| `sounds/blockhead/step_04.wav` | — | bri-native | — |  |
| `sounds/tool-swishes/ATTRIBUTION.txt` | — | bri-native | — |  |
| `sounds/tool-swishes/tool-swish-a.wav` | — | bri-native | — |  |
| `sounds/tool-swishes/tool-swish-b.wav` | — | bri-native | — |  |
| `sounds/tool-swishes/tool-swish-c.wav` | — | bri-native | — |  |
| `sounds/tool-swishes/tool-swishes-generated.json` | — | bri-native | — |  |
| `textures/2d58a8b2c74a1820205deed2.png` | base/client/ui/itemIcons/Printer.png | v20-vanilla | own-pack only |  |
| `textures/319a7295adf95fa9a7f2dc60.png` | base/data/shapes/spraycanLabel.png | v20-vanilla | own-pack only |  |
| `textures/493f6947d6c1bd9b767ea06c.png` | base/client/ui/itemIcons/wand.png | v20-vanilla | own-pack only |  |
| `textures/6a61fbd963af473dd902c4ec.png` | base/data/shapes/megaPhoneRidge.png | v20-vanilla | own-pack only |  |
| `textures/9035705340f75ec94db64c7b.png` | base/data/shapes/black75.png | v20-vanilla | own-pack only | bot_shark/content/assets/textures/9035705340f75ec94db64c7b.png, weapon_bow/assets/textures/9035705340f75ec94db64c7b.png… |
| `textures/94cac380828e6e81a1704beb.png` | base/client/ui/itemIcons/Hammer.png | v20-vanilla | own-pack only |  |
| `textures/a4df2a8f3753602aa8636056.png` | base/data/shapes/whiteCheck.png | v20-vanilla | own-pack only | weapon_gun/assets/textures/a4df2a8f3753602aa8636056.png, weapon_gun/assets/textures/a4df2a8f3753602aa8636056cd6096506be9a2046bfd8ebf598c137f95e7b09a.png… |
| `textures/d1145fea5d5c7236287376b3.png` | base/client/ui/itemIcons/wrench.png | v20-vanilla | own-pack only |  |
| `textures/d781980879d206ed12f801e2.png` | base/data/shapes/blank.png | v20-vanilla | own-pack only | bot_shark/content/assets/textures/d781980879d206ed12f801e2.png, tool_newduplicator/content/assets/textures/d781980879d206ed12f801e2.png… |
| `textures/f953fefc62ac75b9c15631c5.png` | base/data/shapes/black.png | v20-vanilla | own-pack only | bot_shark/content/assets/textures/f953fefc62ac75b9c15631c5.png, weapon_push_broom/assets/textures/f953fefc62ac75b9c15631c5.png… |
| `weapons.json` | — | bri-native | — |  |

</details>

<details><summary>`weather-pack-002` — 18 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `0f84f59789605c0a70a95fd62ab52ceff4637ef19805d9fcd0b77e442d738c7f.source` | Add-Ons/Map_Slate_Storm_Revised/water_splash.jpg | no folder: Map_Slate_Storm_Revised | own-pack only |  |
| `1717d2fcb376199b2890f456c1f890e373c86e23089069d1e8119a3738750bb5.source` | add-ons/map_slate_storm_revised/slatestormrevised.mis | no folder: map_slate_storm_revised | own-pack only |  |
| `41dba2b496e51a946abfa3e9ada2ac696df7682e101a6756cd1792ca6c63014e.source` | Add-Ons/Map_Slate_Storm_Revised/rain.jpg | no folder: Map_Slate_Storm_Revised | own-pack only |  |
| `6173627f77aa2a93062d903c19a5417314727040874f7f630f10ea2b4cb3401b.source` | native/map-bundle/0dd869de91fafc9d5d044e924f2d502a483e2d193c610f17e64a1df45dc7a0c7.scene.json | v20-derived | own-pack only |  |
| `818c37157b7323958072a6e626d78f7e85d4f9b84dec73ecb8fc637a1abfc6b5.source` | Add-Ons/Map_Slate_Storm_Revised/rain.alpha.jpg | no folder: Map_Slate_Storm_Revised | own-pack only |  |
| `9b1eee968e73331e91dddbd30d01cf84886ce7b9c42a2daf8828d19f2869f21c.png` | base/data/specialfx/snow | v20-vanilla | own-pack only |  |
| `9cf3cccce55bd4c4890d276ae84994bea1278253e3dbded02382d9efa2379c32.source` | native/map-bundle/6617fd57b56337a02e57f10b0f3aa5e664e41770cbf3388b741f6c530d5727f3.scene.json | v20-derived | own-pack only |  |
| `a720f7a188a615276befa34409eda68585ec9abbc629b7a8107f37dcf7b33a9b.source` | recovered/core/allGameScripts-Vanilla.cs | v20-vanilla | base/events-pack-002/catalog.json×1 |  |
| `b24837c35258a67aa08bd8132e80bd7c0b17b172c9d01f9a7d06ebac172e4ff6.source` | native/map-bundle/bundle.json | v20-derived | own-pack only |  |
| `bb5ba323848bba0d52998e6d99fce4f6c5d2888dbb0163fd9d4bf16509fffd7e.png` | add-ons/map_slate_storm_revised/rain | no folder: map_slate_storm_revised | own-pack only |  |
| `bc9fe495a7cf4e3c2cd760900ab76b8b2a97ec09b98946744d28c59704192b9a.source` | weather-import/atlas-adaptations.json | bri-derived | own-pack only |  |
| `c328fec9e22e3d85648e720689d44888cf22e9b85c4618ab294d497f4068f786.source` | Add-Ons/Map_Slate_Storm_Revised/water_splash.alpha.jpg | no folder: Map_Slate_Storm_Revised | own-pack only |  |
| `datatype-fields.json` | — | bri-native | — |  |
| `deaef72e8c572132a495a0f66d7e32327f2280c9da690f58a224f1632db45a23.source` | add-ons/map_slopes/slopes.mis | no folder: map_slopes | own-pack only |  |
| `e749ffdc5c9ccc506345ef147ce3d5b5f43ca657f767b181a7e171529e4cd4db.png` | add-ons/map_slate_storm_revised/water_splash | no folder: map_slate_storm_revised | own-pack only |  |
| `fa433b69568aef141d235aad6cc06858f182ef17823b5c5acf6dd7c5feb03fca.source` | Add-Ons/Map_Slate_Storm_Revised/rain.cs | no folder: Map_Slate_Storm_Revised | own-pack only |  |
| `fc705c8d5d434dd3f9efd538bff884c64ac145a72c78559fce64bed63adf4958.source` | base/data/specialfx/snow.png | v20-vanilla | own-pack only |  |
| `weather.json` | — | bri-native | — |  |

</details>

<details><summary>`worlds-pass-006` — 114 files</summary>

| file | real name | attribution | refs | dup |
|---|---|---|---|---|
| `0250caa444ad68155e9912f8b2cf44d8721a7cf99b923dc91f7dc7d67a226b89.jpg` | Slate/Ice Palace.bls (picture) | world-save | — |  |
| `0250caa444ad68155e9912f8b2cf44d8721a7cf99b923dc91f7dc7d67a226b89.world.json` | Slate/Ice Palace.bls | world-save | own-pack only |  |
| `03bdc144b1387a08d8dde4514a9387be4077da62cdec3dab4ba064a5c1e9450a.jpg` | Bedroom/Facechild's House.bls (picture) | world-save | — |  |
| `03bdc144b1387a08d8dde4514a9387be4077da62cdec3dab4ba064a5c1e9450a.world.json` | Bedroom/Facechild's House.bls | world-save | own-pack only |  |
| `05b9b3cb4c3b26d0d956cd698a753003e6b420ece3d758a24d4ea040fadb703b.jpg` | Bedroom/Jetpuff's Towers.bls (picture) | world-save | — |  |
| `05b9b3cb4c3b26d0d956cd698a753003e6b420ece3d758a24d4ea040fadb703b.world.json` | Bedroom/Jetpuff's Towers.bls | world-save | own-pack only |  |
| `09182e6331fcff66443c691f41cfe76b708383afcfe51febe9553a61fc4ca1ca.jpg` | Kitchen/Haunted House.bls (picture) | world-save | — |  |
| `09182e6331fcff66443c691f41cfe76b708383afcfe51febe9553a61fc4ca1ca.world.json` | Kitchen/Haunted House.bls | world-save | own-pack only |  |
| `09af0fa2a058492cf21f227c766cb9f244ea6da25f9d132550220a50678d1c05.jpg` | Slate/The Bedroom.bls (picture) | world-save | — |  |
| `09af0fa2a058492cf21f227c766cb9f244ea6da25f9d132550220a50678d1c05.world.json` | Slate/The Bedroom.bls | world-save | own-pack only |  |
| `0a885afb52ad3e873315d260a0a19e94630a1c61bde8c0e6a62d3bd4721aee5c.jpg` | Slate/Mr.Block's Slides.bls (picture) | world-save | — |  |
| `0a885afb52ad3e873315d260a0a19e94630a1c61bde8c0e6a62d3bd4721aee5c.world.json` | Slate/Mr.Block's Slides.bls | world-save | own-pack only |  |
| `150e1b253a53e086c4ef3365a9db794aeb98a3514dd60ff7a238112450a9fa2e.jpg` | Bedroom/Fort Papa.bls (picture) | world-save | — |  |
| `150e1b253a53e086c4ef3365a9db794aeb98a3514dd60ff7a238112450a9fa2e.world.json` | Bedroom/Fort Papa.bls | world-save | own-pack only |  |
| `1d1679fca49fa09325f55b8ac77c35ddc7c4131d6ff2e4ae96096c1af54dfca8.jpg` | Bedroom/Demo House.bls (picture) | world-save | — |  |
| `1d1679fca49fa09325f55b8ac77c35ddc7c4131d6ff2e4ae96096c1af54dfca8.world.json` | Bedroom/Demo House.bls | world-save | own-pack only |  |
| `20912c269a0f9b58446f0da8a39b86ba54e1b7120c01cf487321b12b20329d91.jpg` | Bedroom/Kaje's Castle.bls (picture) | world-save | — |  |
| `20912c269a0f9b58446f0da8a39b86ba54e1b7120c01cf487321b12b20329d91.world.json` | Bedroom/Kaje's Castle.bls | world-save | own-pack only |  |
| `2187d53c46cff7c50af3924a7fb6e5de9742663b34e84cb7c71909937f3f6319.jpg` | Slate/Pyramid.bls (picture) | world-save | — |  |
| `2187d53c46cff7c50af3924a7fb6e5de9742663b34e84cb7c71909937f3f6319.world.json` | Slate/Pyramid.bls | world-save | own-pack only |  |
| `250aff92a06e06e44ec1159c4ad321d4dbc2c5a5f5a19459e23f7430cca95b37.jpg` | Slate/Building 6.bls (picture) | world-save | — |  |
| `250aff92a06e06e44ec1159c4ad321d4dbc2c5a5f5a19459e23f7430cca95b37.world.json` | Slate/Building 6.bls | world-save | own-pack only |  |
| `2792213feabfcc043e9fddfbebae3368d8e110090d5abf34eeaab5181a637276.jpg` | Bedroom/Cottage.bls (picture) | world-save | — |  |
| `2792213feabfcc043e9fddfbebae3368d8e110090d5abf34eeaab5181a637276.world.json` | Bedroom/Cottage.bls | world-save | own-pack only |  |
| `39b6b721f9fcd0f5b4f7ff895ed8e71a1c369a90148710f00483f37a9004f214.jpg` | Slate/Gazebo Garden.bls (picture) | world-save | — |  |
| `39b6b721f9fcd0f5b4f7ff895ed8e71a1c369a90148710f00483f37a9004f214.world.json` | Slate/Gazebo Garden.bls | world-save | own-pack only |  |
| `3caf961cb172c266ebc98b651525e6f8f1d1ca2935ba6a7806d46242037a4eaf.jpg` | Slate/Afghanistan DM .bls (picture) | world-save | — |  |
| `3caf961cb172c266ebc98b651525e6f8f1d1ca2935ba6a7806d46242037a4eaf.world.json` | Slate/Afghanistan DM .bls | world-save | own-pack only |  |
| `3ee5411a5dad254435b638dff4c2faea81ce40ab937035b14570cff4ccc032fe.jpg` | Slate/Golden Gate Bridge.bls (picture) | world-save | — |  |
| `3ee5411a5dad254435b638dff4c2faea81ce40ab937035b14570cff4ccc032fe.world.json` | Slate/Golden Gate Bridge.bls | world-save | own-pack only |  |
| `4561ec34b15e3006a958c492c6ecfc2ec76f7924ffd9e0779fd7b947812fcb6e.jpg` | Slate/Festung der Schwarzung.bls (picture) | world-save | — |  |
| `4561ec34b15e3006a958c492c6ecfc2ec76f7924ffd9e0779fd7b947812fcb6e.world.json` | Slate/Festung der Schwarzung.bls | world-save | own-pack only |  |
| `48f73bad7f2a0391eab98dfc8e79af4eef8d11f1c77e33bfc3acce7daa527849.jpg` | Bedroom/Beta City 16.bls (picture) | world-save | — |  |
| `48f73bad7f2a0391eab98dfc8e79af4eef8d11f1c77e33bfc3acce7daa527849.world.json` | Bedroom/Beta City 16.bls | world-save | own-pack only |  |
| `4bc21ce5b5f9786a8b022736100ca0f6cb1c03d00d16605c6df79f07f284264b.jpg` | Bedroom/Demo Midi Sequencer.bls (picture) | world-save | — |  |
| `4bc21ce5b5f9786a8b022736100ca0f6cb1c03d00d16605c6df79f07f284264b.world.json` | Bedroom/Demo Midi Sequencer.bls | world-save | own-pack only |  |
| `4e571a43c17652dba76d4775b1a9f5441c8d155c08f3558f162bf0f62dd3e514.jpg` | Bedroom/ACM City.bls (picture) | world-save | — |  |
| `4e571a43c17652dba76d4775b1a9f5441c8d155c08f3558f162bf0f62dd3e514.world.json` | Bedroom/ACM City.bls | world-save | own-pack only |  |
| `51579d41456dded6209720cdb64a0c68fc0b23b173bfdd3b1650d2532f125cc5.jpg` | Slate/Sirrus Military Compound.bls (picture) | world-save | — |  |
| `51579d41456dded6209720cdb64a0c68fc0b23b173bfdd3b1650d2532f125cc5.world.json` | Slate/Sirrus Military Compound.bls | world-save | own-pack only |  |
| `51c41550fa3701b20bdd246b9b7f0f19b1219cdf9dac14ba25b4d426c79d5c32.jpg` | Bedroom/BLOKO Blupo.bls (picture) | world-save | — |  |
| `51c41550fa3701b20bdd246b9b7f0f19b1219cdf9dac14ba25b4d426c79d5c32.world.json` | Bedroom/BLOKO Blupo.bls | world-save | own-pack only |  |
| `5697e0cd0c18db1289d10467d39ccf15f283d09488d2ba193646164159fbea12.jpg` | Slate/Demo Blockland Sign.bls (picture) | world-save | — |  |
| `5697e0cd0c18db1289d10467d39ccf15f283d09488d2ba193646164159fbea12.world.json` | Slate/Demo Blockland Sign.bls | world-save | own-pack only |  |
| `65f308a565955e89b6633d81e37ea10aee5a12f756099d25cfb0256f2e6628a7.jpg` | Bedroom/Arch of Constantine.bls (picture) | world-save | — |  |
| `65f308a565955e89b6633d81e37ea10aee5a12f756099d25cfb0256f2e6628a7.world.json` | Bedroom/Arch of Constantine.bls | world-save | own-pack only |  |
| `8842e5a7bb42fb394564968da53e299cef7377131479e9686ec99cb2578643eb.jpg` | Slate/Maze.bls (picture) | world-save | — |  |
| `8842e5a7bb42fb394564968da53e299cef7377131479e9686ec99cb2578643eb.world.json` | Slate/Maze.bls | world-save | own-pack only |  |
| `8a3130ab3cd542e8cac5dbabdee87e80f6eec7f7ba041d995610aee47156d50c.jpg` | Bedroom/Demo Pong.bls (picture) | world-save | — |  |
| `8a3130ab3cd542e8cac5dbabdee87e80f6eec7f7ba041d995610aee47156d50c.world.json` | Bedroom/Demo Pong.bls | world-save | own-pack only |  |
| `abcd70cda8a5c008f8d2053dcf4b558925247a896fb7b63d133220fc2af69f7e.jpg` | Kitchen/Pirate World.bls (picture) | world-save | — |  |
| `abcd70cda8a5c008f8d2053dcf4b558925247a896fb7b63d133220fc2af69f7e.world.json` | Kitchen/Pirate World.bls | world-save | own-pack only |  |
| `afb2a967bc15a76807529d9d5d328272b0e45b7a3e36745fefa9e27e3749bcac.jpg` | Kitchen/Town.bls (picture) | world-save | — |  |
| `afb2a967bc15a76807529d9d5d328272b0e45b7a3e36745fefa9e27e3749bcac.world.json` | Kitchen/Town.bls | world-save | own-pack only |  |
| `b3a31cab2e763877fec57195d8421d70a2694124954659e8405db6a2d050f02e.jpg` | Bedroom/A.T.C. Fort.bls (picture) | world-save | — |  |
| `b3a31cab2e763877fec57195d8421d70a2694124954659e8405db6a2d050f02e.world.json` | Bedroom/A.T.C. Fort.bls | world-save | own-pack only |  |
| `ba3c175d01b4d1ac21d959d473ca7d2842c3bfd26db931e4c4f936a0818f8b9c.jpg` | Kitchen/Horse Race.bls (picture) | world-save | — |  |
| `ba3c175d01b4d1ac21d959d473ca7d2842c3bfd26db931e4c4f936a0818f8b9c.world.json` | Kitchen/Horse Race.bls | world-save | own-pack only |  |
| `bc256a53abe134fb6d5c465c6a60994454ca16da0ca3ab471500098bbfa7b599.jpg` | Slate/Crysta Castle.bls (picture) | world-save | — |  |
| `bc256a53abe134fb6d5c465c6a60994454ca16da0ca3ab471500098bbfa7b599.world.json` | Slate/Crysta Castle.bls | world-save | own-pack only |  |
| `cbe2362f7d40cc4f9c0d587cd71b7810614f05bb69a24dfb9c5250d1c268bbb4.jpg` | Slate/Apartment.bls (picture) | world-save | — |  |
| `cbe2362f7d40cc4f9c0d587cd71b7810614f05bb69a24dfb9c5250d1c268bbb4.world.json` | Slate/Apartment.bls | world-save | own-pack only |  |
| `d5e533f4bcf060a53a7421500a969d07a9e1ed0cdcd03957cdd90dcb139696a9.jpg` | Slate/C.T.F. Battle Grounds.bls (picture) | world-save | — |  |
| `d5e533f4bcf060a53a7421500a969d07a9e1ed0cdcd03957cdd90dcb139696a9.world.json` | Slate/C.T.F. Battle Grounds.bls | world-save | own-pack only |  |
| `e45dbde558782d5573a3e6c66c6cea4afbc2e2e9115a0cf2571506b6810f12c4.jpg` | Slate/Two Ships.bls (picture) | world-save | — |  |
| `e45dbde558782d5573a3e6c66c6cea4afbc2e2e9115a0cf2571506b6810f12c4.world.json` | Slate/Two Ships.bls | world-save | own-pack only |  |
| `f5f9b6b018802cf57da69c6489b57ea3497ccd784d7f145c6c4af0410d4788ec.jpg` | Kitchen/Demo Fort.bls (picture) | world-save | — |  |
| `f5f9b6b018802cf57da69c6489b57ea3497ccd784d7f145c6c4af0410d4788ec.world.json` | Kitchen/Demo Fort.bls | world-save | own-pack only |  |
| `f77517644658befce5029710cb128e6a9a76019e5f08da6d6addb00c6513f58b.jpg` | Bedroom/Mansion.bls (picture) | world-save | — |  |
| `f77517644658befce5029710cb128e6a9a76019e5f08da6d6addb00c6513f58b.world.json` | Bedroom/Mansion.bls | world-save | own-pack only |  |
| `fadd1963f31cb5b189ce3aaec836cc22175b6be4163153282d8018812b22b107.world.json` | Slate/Soccer 2v2.world.json | world-save | own-pack only |  |
| `provenance/013a6b7033b27eedf7faaf56e10a84d4a10a01ecefa43f079cdd40158d361742.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/0250caa444ad68155e9912f8b2cf44d8721a7cf99b923dc91f7dc7d67a226b89.source.bls` | Slate/Ice Palace.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/03bdc144b1387a08d8dde4514a9387be4077da62cdec3dab4ba064a5c1e9450a.source.bls` | Bedroom/Facechild's House.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/05b9b3cb4c3b26d0d956cd698a753003e6b420ece3d758a24d4ea040fadb703b.source.bls` | Bedroom/Jetpuff's Towers.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/09182e6331fcff66443c691f41cfe76b708383afcfe51febe9553a61fc4ca1ca.source.bls` | Kitchen/Haunted House.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/09af0fa2a058492cf21f227c766cb9f244ea6da25f9d132550220a50678d1c05.source.bls` | Slate/The Bedroom.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/0a885afb52ad3e873315d260a0a19e94630a1c61bde8c0e6a62d3bd4721aee5c.source.bls` | Slate/Mr.Block's Slides.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/150e1b253a53e086c4ef3365a9db794aeb98a3514dd60ff7a238112450a9fa2e.source.bls` | Bedroom/Fort Papa.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/164b9b889d5f9da271cd4fe8ef8118fbd66548c76ac32a0443cd787155577b30.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/1d1679fca49fa09325f55b8ac77c35ddc7c4131d6ff2e4ae96096c1af54dfca8.source.bls` | Bedroom/Demo House.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/206b35df63f16c9c307face6542ebb4a27be1f3b60e40365d2406a473eb43ad0.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/20912c269a0f9b58446f0da8a39b86ba54e1b7120c01cf487321b12b20329d91.source.bls` | Bedroom/Kaje's Castle.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/2187d53c46cff7c50af3924a7fb6e5de9742663b34e84cb7c71909937f3f6319.source.bls` | Slate/Pyramid.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/250aff92a06e06e44ec1159c4ad321d4dbc2c5a5f5a19459e23f7430cca95b37.source.bls` | Slate/Building 6.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/2792213feabfcc043e9fddfbebae3368d8e110090d5abf34eeaab5181a637276.source.bls` | Bedroom/Cottage.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/38d911b555b512b3f369cfa5def22dd8ec3fa42aa35d6d458b4f1c567ed23af7.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/39b6b721f9fcd0f5b4f7ff895ed8e71a1c369a90148710f00483f37a9004f214.source.bls` | Slate/Gazebo Garden.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/3caf961cb172c266ebc98b651525e6f8f1d1ca2935ba6a7806d46242037a4eaf.source.bls` | Slate/Afghanistan DM .bls (original .bls provenance copy) | world-save | — |  |
| `provenance/3ee5411a5dad254435b638dff4c2faea81ce40ab937035b14570cff4ccc032fe.source.bls` | Slate/Golden Gate Bridge.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/4561ec34b15e3006a958c492c6ecfc2ec76f7924ffd9e0779fd7b947812fcb6e.source.bls` | Slate/Festung der Schwarzung.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/48f73bad7f2a0391eab98dfc8e79af4eef8d11f1c77e33bfc3acce7daa527849.source.bls` | Bedroom/Beta City 16.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/4bc21ce5b5f9786a8b022736100ca0f6cb1c03d00d16605c6df79f07f284264b.source.bls` | Bedroom/Demo Midi Sequencer.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/4e571a43c17652dba76d4775b1a9f5441c8d155c08f3558f162bf0f62dd3e514.source.bls` | Bedroom/ACM City.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/51579d41456dded6209720cdb64a0c68fc0b23b173bfdd3b1650d2532f125cc5.source.bls` | Slate/Sirrus Military Compound.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/51c41550fa3701b20bdd246b9b7f0f19b1219cdf9dac14ba25b4d426c79d5c32.source.bls` | Bedroom/BLOKO Blupo.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/5697e0cd0c18db1289d10467d39ccf15f283d09488d2ba193646164159fbea12.source.bls` | Slate/Demo Blockland Sign.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/65f308a565955e89b6633d81e37ea10aee5a12f756099d25cfb0256f2e6628a7.source.bls` | Bedroom/Arch of Constantine.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/6aa01404c2f93163b3f88835af77cf5f8a0346e0f36da9d0fc70938d5ac44ea2.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/7576ca5de49d8fda33a44cea6bb28f7b2e0a018aeeaf154db88c5fba753bb95b.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/8842e5a7bb42fb394564968da53e299cef7377131479e9686ec99cb2578643eb.source.bls` | Slate/Maze.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/8a3130ab3cd542e8cac5dbabdee87e80f6eec7f7ba041d995610aee47156d50c.source.bls` | Bedroom/Demo Pong.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/9019c8a1bf7b084c475b3976f193a82f623ee29284cefd75e40401fb655ff749.source.bls` | <unknown original .bls (orphan provenance copy)> | orphan | — |  |
| `provenance/abcd70cda8a5c008f8d2053dcf4b558925247a896fb7b63d133220fc2af69f7e.source.bls` | Kitchen/Pirate World.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/afb2a967bc15a76807529d9d5d328272b0e45b7a3e36745fefa9e27e3749bcac.source.bls` | Kitchen/Town.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/b3a31cab2e763877fec57195d8421d70a2694124954659e8405db6a2d050f02e.source.bls` | Bedroom/A.T.C. Fort.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/ba3c175d01b4d1ac21d959d473ca7d2842c3bfd26db931e4c4f936a0818f8b9c.source.bls` | Kitchen/Horse Race.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/bc256a53abe134fb6d5c465c6a60994454ca16da0ca3ab471500098bbfa7b599.source.bls` | Slate/Crysta Castle.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/cbe2362f7d40cc4f9c0d587cd71b7810614f05bb69a24dfb9c5250d1c268bbb4.source.bls` | Slate/Apartment.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/d5e533f4bcf060a53a7421500a969d07a9e1ed0cdcd03957cdd90dcb139696a9.source.bls` | Slate/C.T.F. Battle Grounds.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/e45dbde558782d5573a3e6c66c6cea4afbc2e2e9115a0cf2571506b6810f12c4.source.bls` | Slate/Two Ships.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/f5f9b6b018802cf57da69c6489b57ea3497ccd784d7f145c6c4af0410d4788ec.source.bls` | Kitchen/Demo Fort.bls (original .bls provenance copy) | world-save | — |  |
| `provenance/f77517644658befce5029710cb128e6a9a76019e5f08da6d6addb00c6513f58b.source.bls` | Bedroom/Mansion.bls (original .bls provenance copy) | world-save | — |  |
| `report.json` | — | bri-native | — |  |

</details>

