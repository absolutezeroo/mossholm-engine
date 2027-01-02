# Credits

Third-party work in the `mossholm_survival` pack, with its licence.

## Universal Animation Library 1 and 2

Motions of the player by **Quaternius**: <https://quaternius.com/packs/universalanimationlibrary.html>,
<https://quaternius.com/packs/universalanimationlibrary2.html>. Licence: CC0 1.0 (public domain),
<https://creativecommons.org/publicdomain/zero/1.0/>.

Fitted to our body and changed (`tools/character_models/mocap.py`, `clips.py`), in
`assets/models/player/slim.glb`: `idle`, `walk`, `run`, `jump_start`, `jump_loop`, `land`, `swim`, `tread`, `dance`
and `break`, from `Idle_Loop`, `Jog_Fwd_Loop`, `Sprint_Loop`, `Jump_Start`, `Jump_Loop`, `Jump_Land`,
`Swim_Fwd_Loop`, `Swim_Idle_Loop`, `Dance_Loop` and `TreeChopping_Loop`.

## Menus and HUD

Our own, no third-party pixels: every picture of `assets/textures/gui/`, drawn by the project's owner. Those of the preview
screen (`panel.png`, `button*.png`, `arrow*.png`) and the icons of the statuses (`status_*.png`) are painted by
`tools/screen_textures/build.py`.

## Sounds

The recordings of `assets/audio/` (`mhx_*`, `wild_*`, `grove_*`) came on 2026-12-28 from a sound pack made for this
game alone: generated with ChatGPT (OpenAI) at the project owner's request, then edited and mixed. Licence: CC0 1.0 (public domain),
<https://creativecommons.org/publicdomain/zero/1.0/>, chosen by the owner on 2026-12-29.
`cockcrow_*`, `yap_*`, `yowl_*`, `neigh_*`, `snort_*`, `bray_*`, `whistle_*`, `squeak_*`, `chitter_*`, `hoot_*`, `caw_*`, `croak_*`, `scream_*`,
`drum_*`, `pik_*`, `twitter_*`, `buzz_*`, `flap_*`, `quack_*`, `arf_*`, `chirp_*`, `slap_*`, `chatter_*`, `hiss_*`, `whoop_*`, `giggle_*` and `rattle_*` are ours: computed by `tools/sounds/creatures.py`, from no recording.

## Plants

Our own, no third-party pixels: the sheets the plants of the land share, painted by `tools/plants/to_pack.py` from the
models of `tools/plants/flora.py`:
`plants_01.png`, `plants_02.png`, `plants_03.png`, `plants_04.png`, `plants_05.png`, `plants_06.png`,
`plants_07.png`, `plants_08.png`, `plants_09.png`, `plants_10.png`, `plants_11.png`, `plants_12.png`,
`plants_13.png`, `plants_14.png`, `plants_15.png`, `plants_16.png`, `plants_17.png`, `plants_18.png`,
`plants_19.png`, `plants_20.png`, `plants_21.png`, `plants_22.png`, `plants_23.png`, `plants_24.png`,
`plants_25.png`, `plants_26.png`, `plants_27.png`, `plants_28.png`, `plants_29.png`, `plants_30.png`,
`plants_31.png`.

## Items

Our own, no third-party pixels, in `assets/textures/items/`, all of them: the `pickaxe`, `axe`, `shovel`, `hoe` and `sword` of `wooden_`, `stone_`, `copper_`, `iron_` and
`golden_`, and `wooden_hammer.png` (`tools/pixel_art/art/forge.py`),
`raw_copper.png`, `raw_iron.png`, `raw_gold.png`, `coal.png`, `charcoal.png` (`tools/pixel_art/art/metals.py`), `copper_ingot.png`, `iron_ingot.png`, `gold_ingot.png`
(`tools/pixel_art/art/smelter.py`), `apple.png`, `golden_apple.png`, `bread.png`, `bowl.png`, `mushroom_stew.png` (`tools/pixel_art/art/food.py`), `egg.png`, `dried_kelp.png`, and `beef.png`,
`pork.png`, `mutton.png`, `chicken.png`, `rabbit_meat.png`, `venison.png`, `salmon.png`, `trout.png`, `sardine.png` and their `cooked_` ones (`tools/pixel_art/art/larder.py`),
`bucket.png`, `water_bucket.png`, `lava_bucket.png`, `milk_bucket.png`, `glass_bottle.png`, `honey_bottle.png`, each `potion_of_*.png`, `stick.png`, `feather.png`, `quill.png`, `shears.png`,
`hay.png`, `seeds.png` (`tools/pixel_art/art/stores.py`), `leather.png` (`tools/pixel_art/art/supplies.py`), the bow, the bow of antler, their pulled pictures and `arrow.png`
(`tools/pixel_art/art/archery.py`), `antler.png` (`tools/pixel_art/art/antler.py`).

## Blocks

Our own, no third-party pixels, in `assets/textures/blocks/`, drawn by `tools/pixel_art/art/woods.py`, each by its name, which
`cargo xtask dist --check` looks for:
- `acacia_planks.png`, `acacia_log_side.png`, `acacia_log_top.png`
- `birch_planks.png`, `birch_log_side.png`, `birch_log_top.png`
- `cherry_planks.png`, `cherry_log_side.png`, `cherry_log_top.png`
- `dark_oak_planks.png`, `dark_oak_log_side.png`, `dark_oak_log_top.png`
- `jungle_planks.png`, `jungle_log_side.png`, `jungle_log_top.png`
- `mangrove_planks.png`, `mangrove_log_side.png`, `mangrove_log_top.png`
- `oak_planks.png`, `oak_log_side.png`, `oak_log_top.png`
- `spruce_planks.png`, `spruce_log_side.png`, `spruce_log_top.png`

And by `tools/pixel_art/art/rocks.py`:
- `stone.png`, `andesite.png`, `diorite.png`, `granite.png`, `calcite.png`, `tuff.png`

And by `tools/pixel_art/art/masonry.py`, what masons make of the six rocks (stone's own cobblestone is with the machines, its mossy one with the quarry):
- `polished_stone.png`, `chiseled_stone.png`, `stone_bricks.png`, `cracked_stone_bricks.png`, `mossy_stone_bricks.png`
- `cobbled_andesite.png`, `mossy_cobbled_andesite.png`, `polished_andesite.png`, `chiseled_andesite.png`, `andesite_bricks.png`, `cracked_andesite_bricks.png`, `mossy_andesite_bricks.png`
- `cobbled_diorite.png`, `mossy_cobbled_diorite.png`, `polished_diorite.png`, `chiseled_diorite.png`, `diorite_bricks.png`, `cracked_diorite_bricks.png`, `mossy_diorite_bricks.png`
- `cobbled_granite.png`, `mossy_cobbled_granite.png`, `polished_granite.png`, `chiseled_granite.png`, `granite_bricks.png`, `cracked_granite_bricks.png`, `mossy_granite_bricks.png`
- `cobbled_calcite.png`, `mossy_cobbled_calcite.png`, `polished_calcite.png`, `chiseled_calcite.png`, `calcite_bricks.png`, `cracked_calcite_bricks.png`, `mossy_calcite_bricks.png`
- `cobbled_tuff.png`, `mossy_cobbled_tuff.png`, `polished_tuff.png`, `chiseled_tuff.png`, `tuff_bricks.png`, `cracked_tuff_bricks.png`, `mossy_tuff_bricks.png`

And by `tools/pixel_art/art/lodes.py`, the four ores in each rock (the iron, copper and gold of the five others than stone wait for their blocks, out of the pack):
- `coal_ore.png`, `iron_ore.png`, `copper_ore.png`, `gold_ore.png`
- `andesite_coal_ore.png`, `andesite_iron_ore.png`, `andesite_copper_ore.png`, `andesite_gold_ore.png`
- `diorite_coal_ore.png`, `diorite_iron_ore.png`, `diorite_copper_ore.png`, `diorite_gold_ore.png`
- `granite_coal_ore.png`, `granite_iron_ore.png`, `granite_copper_ore.png`, `granite_gold_ore.png`
- `calcite_coal_ore.png`, `calcite_iron_ore.png`, `calcite_copper_ore.png`, `calcite_gold_ore.png`
- `tuff_coal_ore.png`, `tuff_iron_ore.png`, `tuff_copper_ore.png`, `tuff_gold_ore.png`

And by `tools/pixel_art/art/soils.py`:
- `dirt.png`, `coarse_dirt.png`, `podzol_top.png`, `podzol_side.png`, `grass_block_top.png`, `grass_block_side_overlay.png`, `sand.png`, `gravel.png`

And by `tools/pixel_art/art/cold.py`:
- `snow.png`, `clay.png`, `mud.png`, `ice.png`, `packed_ice.png`, `blue_ice.png`

And by `tools/pixel_art/art/leaves.py`:
- `oak_leaves.png`, `dark_oak_leaves.png`, `birch_leaves.png`, `acacia_leaves.png`, `jungle_leaves.png`, `mangrove_leaves.png`, `spruce_leaves.png`, `cherry_leaves.png`, `moss_block.png`

And by `tools/pixel_art/art/wetland.py`:
- `peat.png`, `reeds.png`, `reeds_stem.png`

And by `tools/pixel_art/art/machines.py`:
- `cobblestone.png`, `smooth_stone.png`, `furnace_front.png`, `furnace_front_on.png`, `furnace_side.png`, `furnace_top.png`
- `piston_top.png`, `piston_top_sticky.png`, `piston_bottom.png`, `piston_inner.png`
- `piston_side.png`, `piston_side_down.png`, `piston_side_left.png`, `piston_side_right.png`
- `piston_arm.png`, `piston_arm_down.png`, `piston_arm_left.png`, `piston_arm_right.png`
- `observer_front.png`, `observer_back.png`, `observer_back_on.png`, `observer_side.png`, `observer_top.png`
- `dropper_front.png`, `hopper_outside.png`, `hopper_top_filled.png`, `lever.png`
- `redstone_block.png`, `redstone_lamp.png`, `redstone_lamp_on.png`, `redstone_torch.png`, `redstone_torch_off.png`
- `redstone_dust_dot.png`, `redstone_dust_line0.png`, `redstone_dust_line1.png`
- `repeater.png`, `repeater_on.png`, `comparator.png`, `comparator_on.png`

And by `tools/pixel_art/art/home.py`:
- `crafting_table_front.png`, `crafting_table_side.png`, `crafting_table_top.png`, `barrel_side.png`, `barrel_top.png`, `barrel_bottom.png`
- `oak_door_top.png`, `oak_door_bottom.png`, `oak_door_top_back.png`, `oak_door_bottom_back.png`
- `ladder.png`, `torch.png`, `wool.png`, `cobweb.png`, `bookshelf.png`, `glass.png`

And by `tools/pixel_art/art/quarry.py`:
- `mossy_cobblestone.png`, `obsidian.png`, `crying_obsidian.png`, `bedrock.png`, `magma_block.png`, `slime_block.png`
- `sandstone.png`, `sandstone_top.png`, `sandstone_bottom.png`, `red_sandstone.png`, `red_sandstone_top.png`, `red_sandstone_bottom.png`
- `dripstone_block.png`, `dripstone_spike_base.png`, `dripstone_spike_middle.png`, `dripstone_spike_tip.png`
- `stone_spike_base.png`, `stone_spike_middle.png`, `stone_spike_tip.png`
- `iron_block.png`, `gold_block.png`, `copper_block.png`, `coal_block.png`, `amethyst_block.png`

And by `tools/pixel_art/art/sea.py`:
- `brain_coral.png`, `brain_coral_fan.png`, `brain_coral_block.png`, `tube_coral.png`, `tube_coral_fan.png`, `tube_coral_block.png`
- `bubble_coral.png`, `bubble_coral_fan.png`, `bubble_coral_block.png`, `fire_coral.png`, `fire_coral_fan.png`, `fire_coral_block.png`
- `horn_coral.png`, `horn_coral_fan.png`, `horn_coral_block.png`
- `kelp.png`, `kelp_plant.png`, `seagrass.png`, `tall_seagrass_top.png`, `tall_seagrass_bottom.png`
- `water_still.png`, `water_flow.png`, `lava_still.png`, `lava_flow.png`

And by `tools/pixel_art/art/movers.py`:
- `conveyor_belt_top.png`, `conveyor_belt_top_bend.png`, `conveyor_belt_side.png`
- `fan_front.png`, `fan_side.png`
- `amber_block.png`, `amber_block_glow.png`

## Creatures

Our own, no third-party shape, pixel or clip: `assets/models/creatures/`, written by
`tools/creature_models/` (`gallery.py`, `insects.py`), their coats laid by `tools/pixel_art/`.

## PrimitiveTools (purchased)

A purchased pack of held tool models, not in this repository: its licence forbids redistribution
and public repositories. Its files and the models derived from them were removed from the whole
history before the source was published; `.gitignore` keeps local copies out.
