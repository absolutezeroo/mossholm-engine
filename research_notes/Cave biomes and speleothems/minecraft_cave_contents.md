# Minecraft Java cave contents, cave biomes, cheese chambers and canyons (data version 5141, release 26.4.1)

Version read: misode/mcmeta `data` branch, `version.json` = release **26.4.1**, `data_version` **5141**, `data_pack_version` 129, built 2026-12-17 ([mcmeta version.json](https://raw.githubusercontent.com/misode/mcmeta/data/version.json)). All JSON below was downloaded from that commit. This is well past 1.18, and the format has changed since: `configured_feature` → `feature/`, `configured_carver` → `carver/`, the surface rule is now `material_rule/` + `material_condition/`, noises use `base_octave`/`base_amplitude`/`octave_count`/`amplitude_modifiers` (formerly `firstOctave`/`amplitudes`), and density functions became single precision in 26.3 snapshot 7 ([minecraft.wiki: Noise router](https://minecraft.wiki/w/Noise_router)). Two cave biomes that did not exist in 1.18 are in the data: **sulfur_caves** and **ice_caves**. Everything here is a summary of data and documentation, not code.

Notation: "lattice" = the first-octave Perlin lattice spacing in blocks = `2^(-base_octave) / scale`. That formula is my inference from the meaning of `base_octave` (frequency 2^base_octave) and of `xz_scale`/`y_scale` (coordinate multipliers).

## 1. Cave biome selection (multi_noise, `depth`, avoiding the surface)

### Takeaway
Cave biomes are ordinary entries of the overworld multi-noise table. They differ from surface biomes mainly through the **`depth`** parameter: `depth` is a linear Y gradient of −1/128 per block plus the terrain `offset`, so it is about 0 at the surface. Cave biomes target depth 0.2–0.9, about 26–115 blocks below the surface. Deep dark targets depth 1.1 (about 141 blocks down) with low erosion, i.e. under mountains. One extra climate range picks each cave biome: high continentalness for dripstone, high humidity for lush. The parameter table is not in the data pack (a Java preset), so the numbers come from the wiki.

### Cited Findings
- The overworld parameter list in data is only `{"preset": "minecraft:overworld"}`, and `dimension/overworld.json` points its multi_noise source at that preset. The biome points live in game code, not JSON — [mcmeta multi_noise_biome_source_parameter_list/overworld.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/multi_noise_biome_source_parameter_list/overworld.json), [mcmeta dimension/overworld.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/dimension/overworld.json)
- `overworld/depth` = `gradient(y: −64 → 1.5, 320 → −1.5) + overworld/offset`. The slope is −3/384 = **−0.0078125 (−1/128) per block** — [mcmeta density_function/overworld/depth.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/depth.json)
- The wiki agrees: depth is "roughly 0 at the surface and increases by 1/128 (0.0078125) for every 1 block down". It is "not based directly on noise" and corresponds "approximately to the terrain height" — [minecraft.wiki: World generation](https://minecraft.wiki/w/World_generation)
- The noise router feeds `depth`, `temperature`, `vegetation` (humidity), `continents`, `erosion` and `ridges` (weirdness) to the biome source. Per the wiki, these fields are used for biome placement only — [mcmeta noise_settings/overworld.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise_settings/overworld.json), [minecraft.wiki: Noise router](https://minecraft.wiki/w/Noise_router)
- Cave biome targets per the wiki:
  - **Dripstone caves:** depth 0.2–0.9, continentalness 0.8–1.0.
  - **Lush caves:** depth 0.2–0.9, humidity 0.7–1.0.
  - **Deep dark:** depth 1.1 (a point), erosion −1.0 to −0.375.
  - Surface biomes sit at depth 0.0 and 1.0.
  - No offset for overworld cave biomes.
  — [minecraft.wiki: World generation](https://minecraft.wiki/w/World_generation)
- **Ambiguous, from the same table:** one row reads depth 0.2–0.9, temperature −1.0 to −0.8, continentalness −1.05 to −0.19, humidity −1.0 to 0.7, weirdness 0.5 to 1.1, and was extracted as "Sulfur Caves". Another row has no biome name attached: depth 0.2–0.9, weirdness −1.1 to −0.85, continentalness −0.19 to 0.55, erosion 0.45 to 1. The table layout was lost in extraction (two fetches), so which row is ice caves and which is sulfur caves is **unverified** — [minecraft.wiki: World generation](https://minecraft.wiki/w/World_generation)
- Selection rule: a cave biome is chosen by "the overall closeness" of the position's noise values to each biome's target intervals. Outside all intervals, "the game uses the closest biome interval in the 6D space" — [minecraft.wiki: World generation](https://minecraft.wiki/w/World_generation)
- Placement descriptions:
  - Cave biomes "are mostly found underground but can sometimes leak out of cave entrances" — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
  - Dripstone caves are "far from oceans, in areas with high continentalness". Lush caves are below high-humidity biomes. Deep dark is "usually in mountainous areas with low erosion, and never below an ocean" — [minecraft.wiki: Cave](https://minecraft.wiki/w/Cave)
  - Ice caves "generate below snowy biomes". Sulfur springs at the surface indicate sulfur caves below — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- Deep dark is also kept dry: the 26.x aquifer `exclusion` function is `min(−0.225 − erosion, max(depth − 0.9, 0))`. The wiki states the rule as "No aquifers where erosion is below −0.225 and depth is above 0.9" — exactly the deep dark climate box — [mcmeta noise_settings/overworld.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise_settings/overworld.json), [minecraft.wiki: Cave](https://minecraft.wiki/w/Cave)
- Cave biome JSONs (climate only): dripstone_caves temp 0.8 / downfall 0.4; lush_caves 0.5 / 0.5; deep_dark 0.8 / 0.4; sulfur_caves 0.8 / 0.4; ice_caves 0.0 / 0.0. All five list the carvers `cave`, `cave_extra_underground` and `canyon` — [mcmeta biome/](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/biome)
- **Surface avoidance in the material rule.** The overworld material rule applies the biome surface sequence only under `above_preliminary_surface`. That condition is "a Y-level usually a few blocks below the main surface, ignoring noise caves", and the wiki says it exists "to prevent grass blocks from being placed in noise caves" — [mcmeta material_rule/overworld.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld.json), [minecraft.wiki: Surface rule](https://minecraft.wiki/w/Surface_rule)
- `preliminary_surface_level` is computed from density, without caves:
  - It is a `find_top_surface` over the terrain-only density (depth × factor, no cave terms), with `cell_height` 8 and `lower_bound` −64.
  - `chunk_surface_level` upscales it to 16×16 columns (interpolated).
  — [mcmeta density_function/overworld/preliminary_surface_level.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/preliminary_surface_level.json), [chunk_surface_level.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/chunk_surface_level.json)

### Inferences
- Depth range → blocks below the offset-surface: 0.2 ≈ 26 blocks, 0.9 ≈ 115 blocks, 1.1 ≈ 141 blocks. This assumes `offset` is constant locally; it varies with terrain, which is the point — depth follows the terrain, not absolute Y.
- The two depth points of surface biomes (0 and 1.0) bracket the cave band. A cave biome therefore wins only where its depth interval and its one extra climate range are both nearer than every surface biome. Elsewhere underground stays the surface biome, which is why most caves are "plains caves" etc. Biome contents (features, music) follow.
- The design reading for our engine is one **cave-biome lookup keyed on (depth below the local surface, 2–3 climate noises)**. "Depth below surface" can be computed exactly from our own surface height function, without Minecraft's offset trick. The cave biome then gates which decorators run in a column segment.
- The aquifer exclusion shows that climate parameters can also switch off subsystems (no fluids in the deep dark). That is a cheap way to give a biome a guaranteed "dry" property.

### Gaps
- **Not verified from primary data:**
  - The distance metric. Squared Euclidean distance over the 6–7 parameters, with zero distance inside an interval and the offset added, is my recollection of the Java `Climate` code and was not checked.
  - Biome sampling resolution. 4×4×4 "quart" cells is likewise unverified.
- The exact parameter boxes of ice_caves and sulfur_caves are ambiguous (see above). They need the Java `OverworldBiomeBuilder` or an in-game F3 check.
- Mojang's Caves & Cliffs Part II article timed out, so no intent quotes were collected.

## 2. Dripstone caves: features, configs, placements, pointed dripstone states

### Takeaway
In 26.x the dripstone generators are **generic, data-driven "speleothem" features**: `speleothem`, `speleothem_cluster` and `large_speleothem`, each with `base_block`/`pointed_block`. Sulfur spikes and icicles reuse them with other blocks. Dripstone caves run three placed features. All three spray candidate points through the whole column (bottom to y 256) and rely on scans, biome filters and the feature's own floor/ceiling search to discard points that are not in a cave.

### Cited Findings
- Dripstone caves feature steps:
  - step 2 (underground structures): `amethyst_geode`, `large_dripstone`
  - step 6 (ores): the usual list
  - step 7 (underground decoration): `dripstone_cluster`, `pointed_dripstone`
  - step 9 (vegetation): `glow_lichen`, …
  - Its material rule `biome_surface/dripstone_caves` is plain `stone`, so no grass or dirt cap.
  — [mcmeta biome/dripstone_caves.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/biome/dripstone_caves.json), [material_rule/overworld/biome_surface/dripstone_caves.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/biome_surface/dripstone_caves.json)
- **`dripstone_cluster`** (type `speleothem_cluster`) — [mcmeta feature/dripstone_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/dripstone_cluster.json):
  - blocks: `base_block` dripstone_block, `pointed_block` pointed_dripstone, `replaceable_blocks` `#dripstone_replaceable_blocks`
  - `floor_to_ceiling_search_range` 12
  - `radius` uniform 2–8
  - `height` uniform 3–6; `height_deviation` 3; `max_stalagmite_stalactite_height_diff` 1
  - `speleothem_block_layer_thickness` uniform 2–4
  - `density` uniform [0.3, 0.7)
  - `wetness` clamped_normal(mean 0.1, deviation 0.3, min 0.1, max 0.9)
  - `chance_of_speleothem_at_max_distance_from_center` 0.1
  - `max_distance_from_edge_affecting_chance_of_speleothem` 3
  - `max_distance_from_center_affecting_height_bias` 8
- Its placement: `count` uniform 48–96, `in_square`, `height_range` uniform(bottom … y 256), `biome` — [mcmeta placed_feature/dripstone_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/dripstone_cluster.json)
- `#dripstone_replaceable_blocks` = `#base_stone_overworld` — [mcmeta tags/block/dripstone_replaceable_blocks.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/tags/block/dripstone_replaceable_blocks.json)
- **`large_dripstone`** (type `large_speleothem`) — [mcmeta feature/large_dripstone.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/large_dripstone.json):
  - `column_radius` = clamped(uniform 3–19, 3–16)
  - `height_scale` uniform [0.4, 2.0)
  - `max_column_radius_to_cave_height_ratio` 0.33
  - `stalactite_bluntness` uniform [0.3, 0.9); `stalagmite_bluntness` uniform [0.4, 1.0)
  - `wind_speed` uniform [0, 0.3); `min_radius_for_wind` 4; `min_bluntness_for_wind` 0.6
  - base dripstone_block, replaceable `#dripstone_replaceable_blocks`
- Its placement: `count` uniform 10–48, `in_square`, `height_range` uniform(bottom … 256), `biome` — [mcmeta placed_feature/large_dripstone.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/large_dripstone.json)
- **`pointed_dripstone`** — [mcmeta feature/pointed_dripstone.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/pointed_dripstone.json):
  - It is a `simple_random_selector` between two inner placed `speleothem` features:
    - **Stalagmite:** `environment_scan` down, `max_steps` 12, through `#air` or water, `target_condition` = `solid`, then `offset` y +1.
    - **Stalactite:** `environment_scan` up, 12 steps, same allowed blocks, target `solid`, then `offset` y −1.
  - The inner `speleothem` config is only `base_block`, `pointed_block` and `replaceable_blocks`.
- Its placement — [mcmeta placed_feature/pointed_dripstone.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/pointed_dripstone.json):
  1. `count` uniform 192–256
  2. `in_square`
  3. `height_range` uniform(bottom … 256)
  4. a second `count` uniform 1–5
  5. `offset` x/z clamped_normal(0, sd 3, ±10), y clamped_normal(0, sd 0.6, ±2)
  6. `biome`
- Generalisation to other blocks:
  - `sulfur_spike` and `sulfur_spike_cluster` are byte-for-byte the dripstone configs with base `sulfur` and pointed `sulfur_spike`. The cluster has `height` 1–4 and `wetness` 0.0 — [mcmeta feature/sulfur_spike_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/sulfur_spike_cluster.json), [feature/sulfur_spike.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/sulfur_spike.json)
  - `icicle_cluster` (base packed_ice, pointed `icicle`, `radius` 6, `floor_to_ceiling_search_range` 32, height 3–5, layer 2–3) adds a `placement_options` object: `placement_mode` `ceiling_only`, `base_block_transformer` `set_attached`, `allow_water_placement` false — [mcmeta feature/icicle_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/icicle_cluster.json)
  - `large_icicle` = large_dripstone numbers with base packed_ice — [mcmeta feature/large_icicle.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/large_icicle.json)
- **Block states.** `pointed_dripstone` has `thickness` ∈ {tip_merge, tip, frustum, middle, base} (default tip), `vertical_direction` ∈ {up, down} (default up) and `waterlogged`. `sulfur_spike` has the identical state set — [mcmeta summary blocks/data.json](https://github.com/misode/mcmeta/blob/summary/blocks/data.json)
- Pointed dripstone behaviour per the wiki:
  - Placing one between a stalagmite and a stalactite connects them; grown columns "stop where they join".
  - Stalactites grow to a maximum of 8 blocks. Each random tick of the tip has a 64/5625 (1.138 %) chance of growth if there is a water source above the dripstone_block.
  - A stalagmite grows toward the tip if the floor is fewer than 11 blocks below.
  - Unsupported stalactites fall.
  - The wiki gives no hitbox sizes and no explicit thickness rules.
  — [minecraft.wiki: Pointed Dripstone](https://minecraft.wiki/w/Pointed_Dripstone)

### Inferences
- The field names of `speleothem_cluster` describe this per-column algorithm (inferred from names and values, not code):
  - Pick a centre and a radius (2–8).
  - For each column in the disc, search ≤12 blocks for a floor and a ceiling.
  - Turn 2–4 blocks of floor and ceiling rock into the base block.
  - With probability `density`, lowered linearly to 0.1 within 3 blocks of the edge, grow a stalactite and a stalagmite of height ≈ 3–6 ± 3. The height is biased taller near the centre (within 8 blocks), and the two heights differ by at most 1.
  - `wetness` is probably the chance of a water block in the floor (puddles); sulfur and icicles set it to 0.
- `large_speleothem`: a stalactite/stalagmite pair modelled as two cones that may meet. Radius 3–16 (values 16–19 clamp to 16, so radius 16 has 4/17 probability) is capped at 0.33 × the cave height measured at that spot. Height ≈ radius × height_scale (0.4–2.0). Bluntness flattens the tip. "Wind" shears the shape horizontally with height, but only for radius ≥ 4 and bluntness ≥ 0.6.
- Order-dependence: all three features read the already-generated world (scans for `solid`), so in Minecraft their result depends on what was placed before (the order of placement steps). The cluster also writes up to radius 8 from its anchor, so it reaches neighbouring chunks.
- Pointed dripstone stack shapes:
  - **Unverified recollection of the Java block class, not from a fetched source** — boxes in 1/16 units, x/z ranges centred, y within the cell: tip_merge 6×16×6; tip 6×11×6 (anchored on the attached side); frustum 8×16×8; middle 10×16×10; base 12×16×12.
  - **Unverified recollection** of the thickness rule along the stack, from the tip back toward the attachment: tip (or tip_merge when another tip of the opposite direction faces it) → frustum (the block behind a tip) → middle (repeated) → base (the block attached to the base block, or the last before a non-dripstone block). A stack of length 1 is just a tip, and a stack of 2 is frustum + tip.
  - For our engine this is a pure function of the stack length and of whether the opposite tip touches, so a stack can be emitted as a block list without neighbour updates.

### Gaps
- The exact algorithms behind `speleothem_cluster`/`large_speleothem` (how heights are distributed, what wetness does, how the cave height is measured, what the wind formula is) are only in Java code, which I did not read. The semantics above are name-based inferences.
- Pointed dripstone pixel boxes and thickness neighbour rules: no primary source fetched (the wiki page has none). Verify in-game (F3 block outline) or in decompiled code before relying on them.

## 3. Lush caves: vegetation patches, clay pools, cave vines, spore blossoms, azalea, light

### Takeaway
Lush caves are built almost entirely from **`vegetation_patch`** features (a disc of replaced ground with plants on top), placed at floors and ceilings found by `environment_scan`. Light comes mainly from glow berries on cave vines (level 14); glow lichen adds level 7. Azalea trees on the surface send rooted dirt down into the cave, which signals the biome from above.

### Cited Findings
- Lush caves feature steps: step 6 ores add `ore_clay`. Step 9 (vegetation): `glow_lichen`, `patch_tall_grass_2`, `lush_caves_ceiling_vegetation`, `cave_vines`, `lush_caves_clay`, `lush_caves_vegetation`, `rooted_azalea_tree`, `spore_blossom`, `classic_vines_cave_feature`. No step 7 — [mcmeta biome/lush_caves.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/biome/lush_caves.json)
- **`moss_patch`** (floor) — [mcmeta feature/moss_patch.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/moss_patch.json):
  - `vegetation_patch`, `surface` floor, `ground_state` moss_block, `replaceable` `#moss_replaceable`
  - `depth` 1, `vertical_range` 5, `extra_bottom_block_chance` 0.0, `extra_edge_column_chance` 0.3, `xz_radius` uniform 4–7
  - `vegetation_chance` 0.8, `vegetation_feature` = `moss_vegetation`: weighted flowering_azalea 4, azalea 7, moss_carpet 25, short_grass 50, tall_grass 10 — [mcmeta feature/moss_vegetation.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/moss_vegetation.json)
- **`moss_patch_ceiling`**: `surface` ceiling, `depth` uniform 1–2, `vertical_range` 5, radius 4–7, `extra_edge_column_chance` 0.3, `vegetation_chance` 0.08 with `cave_vine_in_moss` — [mcmeta feature/moss_patch_ceiling.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/moss_patch_ceiling.json)
- `#moss_replaceable` = base_stone_overworld, cave_vines, dirt, mud, moss_blocks, grass_blocks. `#lush_ground_replaceable` = moss_replaceable + clay, gravel, sand — [mcmeta tags/block/moss_replaceable.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/tags/block/moss_replaceable.json), [lush_ground_replaceable.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/tags/block/lush_ground_replaceable.json)
- **Clay pools**: `lush_caves_clay` = `random_boolean_selector` between two patch types — [mcmeta feature/lush_caves_clay.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/lush_caves_clay.json), [clay_pool_with_dripleaves.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/clay_pool_with_dripleaves.json), [clay_with_dripleaves.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/clay_with_dripleaves.json):
  - **`clay_pool_with_dripleaves`:** `waterlogged_vegetation_patch`, clay, depth 3, `extra_bottom_block_chance` 0.8, `extra_edge_column_chance` 0.7, `vertical_range` 5, radius 4–7, `vegetation_chance` 0.1 with `dripleaf`.
  - **`clay_with_dripleaves`:** `vegetation_patch`, same values except `vertical_range` 2 and `vegetation_chance` 0.05.
- `dripleaf` = `simple_random_selector` of — [mcmeta feature/dripleaf.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/dripleaf.json):
  - a small_dripleaf in one of 4 facings;
  - or a `block_column` up: big_dripleaf_stem of height (uniform 0–4 weight 2, or 0 weight 1), then 1 big_dripleaf, `prioritize_tip` true, allowed into air or water.
- **Cave vines** — [mcmeta feature/cave_vine.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/cave_vine.json), [feature/cave_vine_in_moss.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/cave_vine_in_moss.json), [block_state_provider/cave_vines_body.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/block_state_provider/cave_vines_body.json), [cave_vines_head.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/block_state_provider/cave_vines_head.json):
  - `cave_vine` = `block_column` down, into `#air` only.
  - Body height weighted: uniform 0–19 (w2), 0–2 (w3), 0–6 (w10). Then 1 head, `prioritize_tip` true.
  - `cave_vine_in_moss` body: uniform 0–3 (w5) or 1–7 (w1).
  - Body provider: cave_vines_plant 4 : with berries 1. Head: cave_vines 4 : berries 1, with `age` randomized 23–25 (max age 25).
- Placements per chunk. All of them use `in_square` and `height_range` uniform(bottom … 256), then `environment_scan` (max_steps 12, allowed `#air`), then the offset, then `biome`:
  - `lush_caves_vegetation` (moss_patch): count 125; scan down to `solid`; offset +1
  - `lush_caves_ceiling_vegetation`: count 125; scan up to `solid`; offset −1
  - `lush_caves_clay`: count 62; scan down; offset +1
  - `cave_vines`: count 188; scan up to `has_sturdy_face` direction down; offset −1
  - `spore_blossom`: count 25; scan up to `solid`; offset −1
  - `rooted_azalea_tree`: count uniform 1–2; scan up to `solid`; offset −1
  — [mcmeta placed_feature/](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/placed_feature)
- **`rooted_azalea_tree`** (`root_system`) — [mcmeta feature/rooted_azalea_tree.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/rooted_azalea_tree.json):
  - Grows an `azalea_tree` above where the position is air or `replaceable_by_trees` with `azalea_grows_on` below.
  - `required_vertical_space_for_tree` 3, `allowed_vertical_water_for_tree` 2, `root_column_max_height` 100.
  - Roots: `root_radius` 3, 20 placement attempts, `rooted_dirt`, replaceable `#azalea_root_replaceable`.
  - Hanging roots: radius 3, vertical span 2, 20 attempts.
  - The wiki: azalea trees generate in empty space above a lush cave and their roots reach down until they meet the cave — [minecraft.wiki: Lush Caves](https://minecraft.wiki/w/Lush_Caves)
- **`glow_lichen`** (all cave biomes):
  - Config: `multiface_growth`, `search_range` 20, on ceiling and wall (floor not set). Placeable on stone, andesite, diorite, granite, dripstone_block, calcite, tuff, deepslate, sulfur, cinnabar — [mcmeta feature/glow_lichen.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/glow_lichen.json)
  - Placement: count uniform 104–157, height_range, in_square, **`surface_relative_threshold_filter` heightmap `OCEAN_FLOOR_WG` max_inclusive −13**, biome — [mcmeta placed_feature/glow_lichen.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/glow_lichen.json)
- **Light levels (Java)**: cave vines with berries **14**; glow lichen **7**; sculk catalyst 6; amethyst cluster 5; magma block 3; sculk sensor 1. Spore blossom, azalea and dripleaf are not listed. Some band assignments were inferred from a flattened table — [minecraft.wiki: Light](https://minecraft.wiki/w/Light)
- **Deep dark**, for comparison — [mcmeta feature/sculk_patch_deep_dark.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/sculk_patch_deep_dark.json), [feature/sculk_vein.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/sculk_vein.json), [biome/deep_dark.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/biome/deep_dark.json):
  - Step 7 = `sculk_vein` (count 204–250, multiface, `chance_of_spreading` 1.0) and `sculk_patch_deep_dark` (count 256).
  - The sculk patch is `sculk_patch` with `charge_count` 10, `amount_per_charge` 32, `spread_attempts` 64, `spread_rounds` 1, `growth_rounds` 0, then a sculk_catalyst with 50 % chance on a sturdy floor.
  - Deep dark has no step-1 lava lakes, and its mob spawn lists are empty.

### Inferences
- A `vegetation_patch` is (inferred from field names):
  - For each column within `xz_radius` (edge columns kept with `extra_edge_column_chance`), find the `surface` (floor or ceiling) within `vertical_range` of the anchor.
  - Replace `depth` blocks of `replaceable` with `ground_state`, plus one more block with `extra_bottom_block_chance`.
  - With `vegetation_chance`, run `vegetation_feature` on top (or below, for ceilings).
  - The waterlogged variant also puts water in the patch and waterlogs the plants.
  - This one primitive covers moss floors, moss ceilings and clay ponds. It is the single most reusable piece for us.
- Rough per-chunk budget (16×16 columns, ~320 blocks of height): ~500 lush candidate points per chunk (125+125+62+188+25+1–2). Most fail the 12-step scan because they land inside rock. The number that matters is "attempts per cave-air volume", which Minecraft never states.
- The light sources are sparse and point-like (vines ≈ 1 in 5 berry blocks), which explains the "partly lit" look. For us, emissive blocks would come from the block light system (B4), not from generation.

### Gaps
- The exact `vegetation_patch` algorithm (how the surface is found in `vertical_range`, the order of edge tests) is not in JSON. The above is inferred.
- Spore blossom light: not listed on the Light page. I believe it emits none, but that is unverified.

## 4. `environment_scan`, `surface_relative_threshold_filter`, finding cave floors and ceilings, and order-independence

### Takeaway
Minecraft finds cave floors and ceilings with **per-candidate vertical scans**. A candidate point is sprayed somewhere in the column, then walked up or down at most `max_steps` (≤32) through allowed blocks (air, sometimes water) until a target predicate holds (`solid`, `has_sturdy_face`, a block). It then steps one block back with `offset`. The older `cave_surface` modifier no longer appears in this data. Surface avoidance is a separate filter that compares the point to a worldgen heightmap.

### Cited Findings
- `environment_scan` — [minecraft.wiki: Placed feature](https://minecraft.wiki/w/Placed_feature):
  - fields: `direction_of_search` up/down; `max_steps` 1–32; `target_condition` (block predicate); optional `allowed_search_condition`
  - if a block fails the allowed condition before the target is found, the result is empty
  - if no target is found within max_steps, the result is empty
  - the page does not say whether the start position is tested
- `surface_relative_threshold_filter` keeps a position only if its height relative to the given heightmap is within [min_inclusive, max_inclusive]. Both bounds are relative to the surface, not absolute — [minecraft.wiki: Placed feature](https://minecraft.wiki/w/Placed_feature)
- Other modifiers — [minecraft.wiki: Placed feature](https://minecraft.wiki/w/Placed_feature):
  - `count` (0–4096) returns copies, and stacked counts multiply
  - `in_square` adds 0–15 to x and z
  - `offset` (formerly `random_offset`, renamed in 26.3 snapshot 2) takes ints or int providers in −16..16
  - `height_range` sets y from a height provider
  - `biome` keeps the position only if that biome lists the feature
  - `block_predicate_filter`, `rarity_filter` (1/chance), `random_chance`
  - placed features "are applied in order"
- Scan uses in the data:
  - Dripstone: 12 steps through air or water to `solid`.
  - Lush: 12 steps through `#air` to `solid` or `has_sturdy_face down`.
  - `sulfur_pool`: `block_predicate_filter solid`, then scan up 32 steps to `#air`, offset −1, must be `sulfur`.
  - `ice_crystals` and `snow_layers`: 32 steps down to packed_ice or solid.
  - `ice_crevasse`: 8 steps down to `#ice_crevasse_replaceables`.
  — [mcmeta placed_feature/](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/placed_feature)
- In the 26.4.1 tree, no placed feature uses a `cave_surface` modifier. The cluster features carry their own `floor_to_ceiling_search_range` (12 for dripstone and sulfur, 32 for icicles) — [mcmeta feature/dripstone_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/dripstone_cluster.json), [feature/icicle_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/icicle_cluster.json)

### Inferences
- **Order-independent equivalent for our engine.** In Minecraft the scan reads the *decorated* world, so results depend on what ran earlier. If our scans read only the **base terrain function** (density + caves, a pure function of position), "first solid below p within N" is also a pure function. Any chunk can recompute it for any anchor, including anchors in neighbouring chunks. The rules this needs:
  1. Anchors come from a hashed per-cell RNG (cell = chunk column or a coarser grid), not from a shared stream.
  2. Each feature declares a maximum horizontal and vertical reach. A chunk replays every anchor whose reach box intersects it and writes only its own voxels.
  3. Feature-on-feature interactions are resolved by a fixed priority (for example clusters before single spikes, ties by anchor hash), not by execution order.
  4. Scans test the base predicate (`solid`, `air`) on the pure terrain, never on blocks placed by features.
- Scan cost is bounded: max_steps ≤ 32, and in practice 12, so a candidate costs ≤12 density lookups. Our 4×8×4 lattice could answer "air run length" per column segment once per chunk and share it with every decorator.
- The lichen filter (≥13 blocks below `OCEAN_FLOOR_WG`) is a cheap "not near the surface" gate. We can do the same with our column surface height.

### Gaps
- Whether `environment_scan` tests the start block, and whether `solid` means "blocks motion" or "full sturdy cube", is not stated on the wiki page fetched.
- The `cave_surface` placement modifier's history (when it was removed or renamed) was not checked.

## 5. Noise caves as density functions: cheese, spaghetti 2D/3D, noodles, pillars, entrances, aquifers

### Takeaway
Overworld final density in data version 5141 is: `min(squeeze(interpolate_4x8x4(0.64 × blend(gradient-clamped( S < 1.5625 ? min(S, 5·entrances) : max(min(min(cheese, entrances), spaghetti2d + roughness), pillars≥0.03) )))), noodle)`. Here S = `sloped_cheese`, the terrain density. Above the buried contour S = 1.5625 (near the surface), **only entrances carve**. Below it, cheese chambers, 2D spaghetti and entrances combine, and pillars add rock back. Noodles are applied last, outside the interpolation-squeeze.

### Cited Findings
- **final_density** structure — [mcmeta density_function/overworld/final_density.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/final_density.json):
  - The core is lerped toward 0.1171875 at y −64…−40 (solid floor) and toward −0.078125 above y 240…256 (air ceiling).
  - Then ×0.64, `blend_density`, `upscale` with cell 4×8×4 `interpolate_linear`, `squeeze`, `min` with noodle, `add` beardifier (structures).
  - The beardifier is now explicit, no longer implicit since 26.3 snapshot 4 — [minecraft.wiki: Noise router](https://minecraft.wiki/w/Noise_router)
- Positive final density = solid default block; otherwise air or fluid per aquifer — [minecraft.wiki: Noise router](https://minecraft.wiki/w/Noise_router)
- **Cheese term** (only where S ≥ 1.5625): `4·cave_layer(xz 1, y 8)² + clamp(cave_cheese(xz 1, y 0.667) + 0.27, −1, 1) + clamp(1.5 − 0.64·S, 0, 0.5)` — [mcmeta final_density.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/final_density.json)
- Noises (26.x format):
  - `cave_cheese`: base_octave −8, octave_count 9, amplitude_modifiers [0.5, 1, 2, 1, 2, 1, 0, 2, 0], base_amplitude 0.836
  - `cave_layer`: base_octave −8, 1 octave
  — [mcmeta noise/cave_cheese.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise/cave_cheese.json), [noise/cave_layer.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise/cave_layer.json)
- **Entrances** = cached `min(A, B)` — [mcmeta caves/entrances.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/entrances.json):
  - A = `cave_entrance(xz 0.75, y 0.5) + 0.37 + gradient(y −10 → 0.3, y 30 → 0.0)`
  - B = `spaghetti_roughness_function + clamp(max(|s3d_1|, |s3d_2|) + (−0.0765 − 0.0115·spaghetti_3d_thickness), −1, 1)`
  - Each `s3d_i` = `interval_select` on `spaghetti_3d_rarity(xz 2, y 1)` with thresholds [−0.5, 0, 0.5], choosing (scale 1.333, ×0.75), (1, ×1), (0.667, ×1.5) or (0.5, ×2).
  - Noises: `cave_entrance` base_octave −7, 3 octaves [0.4, 0.5, 1]; `spaghetti_3d_1/2` −7; `spaghetti_3d_rarity` −11; `spaghetti_3d_thickness` −8 — [mcmeta noise/](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/noise)
- **spaghetti_roughness_function** = `(−0.05 − 0.05·roughness_modulator) × (|spaghetti_roughness| − 0.4)`. Noises: roughness −5 (lattice 32), modulator −8 — [mcmeta caves/spaghetti_roughness_function.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/spaghetti_roughness_function.json)
- **spaghetti_2d** = `clamp(max(P, Q), −1, 1)` with tm = `−0.95 − 0.35·spaghetti_2d_thickness(xz 2, y 1)` — [mcmeta caves/spaghetti_2d.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/spaghetti_2d.json), [spaghetti_2d_thickness_modulator.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/spaghetti_2d_thickness_modulator.json):
  - P = `|interval_select(spaghetti_2d_modulator(xz 2, y 1); thresholds [−0.75, −0.5, 0.5, 0.75]; spaghetti_2d at scale 2/1.333/1/0.5/0.333 × 0.5/0.75/1/2/3)| + 0.083·tm`
  - Q = `(|8·spaghetti_2d_elevation(xz 1, y 0) + gradient(y −64 → 8, y 320 → −40)| + tm)³`
  - Noises: spaghetti_2d −7, elevation −8, modulator −11, thickness −11.
- **Pillars** = `(2·pillar(xz 25, y 0.3) − 1 − pillar_rareness) × (0.55 + 0.55·pillar_thickness)³`. Pillars count only where the value ≥ 0.03, otherwise −1e6 (ignored by `max`). Noises: `pillar` base_octave −7 with 2 octaves; rareness and thickness −8 — [mcmeta caves/pillars.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/pillars.json), [final_density.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/final_density.json)
- **Noodle** (y −60…320 only) — [mcmeta caves/noodle.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/noodle.json):
  - If interpolated `noodle` < 0 → 64 (no cave).
  - Otherwise `(−0.075 − 0.025·noodle_thickness) + 1.5·max(|ridge_a(xz 2.667, y 2.667)|, |ridge_b|)`.
  - Each input is interpolated 4×8×4 *before* `abs`/`max`.
  - The wiki gives noodle widths of "usually 1 to 5 blocks" — [minecraft.wiki: Cave](https://minecraft.wiki/w/Cave)
- **sloped_cheese** = `4·quarter_negative((depth + jaggedness·half_negative(jagged)) · factor) + base_3d_noise`. `base_3d_noise` = `old_blended_noise` (xz_scale 0.25, y_scale 0.125, xz_factor 80, y_factor 160, smear 8) — [mcmeta sloped_cheese.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/sloped_cheese.json), [base_3d_noise.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/base_3d_noise.json)
- Wiki descriptions — [minecraft.wiki: Cave](https://minecraft.wiki/w/Cave):
  - Caves reach "all the way to Y-level -59" and up to 256.
  - Cheese caves are the largest and often contain pillars "only a few blocks in diameter", which run vertically and are wider near the top and bottom.
  - Noise caves open gradually, while carver caves cut straight through the surface.
- **Aquifers** — [mcmeta noise_settings/overworld.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise_settings/overworld.json), [minecraft.wiki: Cave](https://minecraft.wiki/w/Cave):
  - 26.x `aquifers` object: barrier = `aquifer_barrier` (xz 1, y 0.5), floodedness (y 0.67), spread (y 0.714), lava (1, 1), `surface_level` = preliminary_surface_level, plus the `exclusion` from §1. Noises: barrier −3, floodedness −7, spread −5, lava −1.
  - Wiki mechanics: cells of 16×12×16 (shifted 5, 1, 5), with one centre per cell jittered 0–9 / 0–8 / 0–9.
  - Below min(−54, sea level) the fluid is lava up to y −54.
  - A flooded cell at or below y −10 becomes lava if |lava| > 0.3.
  - Partial flood levels are `40·floor(y/40) + 20 + spread` (spread −10…10 in steps of 3).
  - A stone barrier is placed where two nearly equidistant centres (squared distances within 25) have different states. Lids are up to ~5 blocks thick; floors and walls up to ~23. Water next to lava always gets a barrier.

### Inferences
Lattice spacings:

| Noise | Horizontal (blocks) | Vertical (blocks) |
|---|---|---|
| cave_cheese | 256 | 384 |
| cave_layer | 256 | 32 |
| cave_entrance | ≈171 | 256 |
| spaghetti_3d | 64–256, depending on the rarity band | same |
| spaghetti_2d | 64–384 | – |
| elevation | 256 (2D) | – |
| noodle ridges | 48 | 48 |
| pillar | ≈5 | ≈427 |
| aquifer barrier | 8 | 16 |

- **How cheese makes chambers.** Air needs `cave_cheese < −0.27 − 4·cave_layer² − surface_term`. Because `4·cave_layer²` grows fast away from the zero-sheets of a noise with a 32-block vertical lattice, chambers concentrate in sub-horizontal layers. The cheese noise is stretched vertically (384) and smooth (9 octaves, two of them zeroed), so the chambers are wide, tall and rounded. The 0.27 offset sets the air fraction.
- **Surface buffer.** `clamp(1.5 − 0.64·S, 0, 0.5)` adds up to +0.5 solidity while S is 1.5625–2.34. Together with the S < 1.5625 branch, this keeps a rock skin of terrain-dependent thickness above cheese chambers. Only entrances (and noodles, carvers) break through it. This is "how entrances reach the surface": near the surface, `min(S, 5·entrances)` makes the entrance tubes the only thing that can make S-solid terrain negative. The entrance gradient (+0.3 below y −10, fading to 0 at y 30) makes the entrance tubes rarer deep down.
- **Walkable floors.** No explicit floor rule exists. Floors come from:
  - vertical smoothness: 4×8×4 trilinear interpolation, and noises stretched in y;
  - spaghetti_2d being a *horizontal* tunnel family: its Q term is a vertical slab centred at y ≈ 64·elevation(x,z), from the gradient slope 0.125/block. Its half-thickness is |tm|/0.125 ≈ 4.8–10.4 blocks, where the ridge P term is also ≤ 0;
  - aquifer water levels flattening chamber bottoms.
  These are inferences from the formulas.
- **Pillars.** The horizontal lattice is ≈5 blocks and the vertical ≈427 blocks, and the result is gated by `max`. So pillars are thin vertical columns that reappear inside chambers, thinned by the cubed thickness term and made rarer by the rareness noise.
- Squeeze: `squeeze(x)` = `c/2 − c³/24` with `c = clamp(x, −1, 1)` is the wiki's documented formula as I recall it. **Unverified**: the Density function page was not fetched in this session.
- No trigonometry is involved anywhere. Everything is `abs`, `min`, `max`, `clamp`, `square`, `cube`, `+`, `×`, linear gradients and Perlin, which fits our float rules apart from `cube` and `square`, which are plain multiplications.

### Gaps
- The meaning of the new `base_amplitude` field (for example 0.9554 for one-octave noises) is not documented in what I read. It may be the old normalisation factor exposed as data. Treat noise magnitudes as roughly [−1, 1] (unverified).
- Whether `gradient` (the new name) clamps outside its two coordinates is inferred from the old `y_clamped_gradient`, not verified.

## 6. Canyons/ravines and carvers

### Takeaway
Canyons are a **carver** (an agent replayed from seed chunks), not a density function. The canyon carver JSON in 26.4.1 is: probability 0.01 per chunk, start y uniform 10–67, `vertical_rotation` uniform ±0.125, and a `shape` block (`distance_factor` 0.75–1, `thickness` trapezoid 0–6 plateau 2, `width_smoothness` 3, `horizontal_radius_factor` 0.75–1, `vertical_radius_default_factor` 1.0, `vertical_radius_center_factor` 0.0, `y_scale` 3.0). The wiki gives the results: 85–127 blocks long, usually <15 wide, up to 62 deep.

### Cited Findings
- `carver/canyon.json`: `probability` 0.01; `y` uniform absolute 10–67; `vertical_rotation` uniform [−0.125, 0.125); `shape`: `distance_factor` uniform [0.75, 1), `horizontal_radius_factor` uniform [0.75, 1), `thickness` trapezoid min 0, max 6, plateau 2, `vertical_radius_center_factor` 0.0, `vertical_radius_default_factor` 1.0, `width_smoothness` 3, `y_scale` 3.0 — [mcmeta carver/canyon.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/carver/canyon.json)
- `carver/cave.json` — [mcmeta carver/cave.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/carver/cave.json), [carver/cave_extra_underground.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/carver/cave_extra_underground.json):
  - `probability` 0.15; `count` very_biased_to_bottom 0–14; y uniform (bottom+8 … 180)
  - `thickness` trapezoid 0–3 plateau 1; `weird_thickness_bias` true
  - `horizontal_radius_multiplier` uniform 0.7–1.4; `vertical_radius_multiplier` uniform 0.8–1.3; `room_vertical_radius_multiplier` uniform 0.1–0.9
  - `floor_level` uniform [−1, −0.4)
  - `cave_extra_underground`: same, but probability 0.07 and y ≤ 47
- Field meanings — [minecraft.wiki: Carver definition](https://minecraft.wiki/w/Carver_definition):
  - `probability` = per-chunk chance of attempting the carver
  - `distance_factor` scales length; `thickness` scales breadth and height; `horizontal_radius_factor` scales breadth
  - `vertical_radius_default_factor` scales depth; `vertical_radius_center_factor` makes the centre deeper
  - `width_smoothness` (>0) smooths the walls along the vertical axis
  - `floor_level` 0 = ellipsoids, 1 = upper semi-ellipsoids (level floor)
  - `weird_thickness_bias` gives a 10 % chance of an extra thickness multiplier
  - `lava_level`, `replaceable` and `debug_settings` were removed and `yScale` renamed in 26.3 snapshot 2
- Canyon results: "around 85 to 127 blocks in length and typically less than 15 blocks wide", "up to 62 blocks in depth and can start at levels 10 to 72". A canyon reaching bedrock gets lava at the bottom, and lava lakes below −55 can floor it — [minecraft.wiki: Canyon](https://minecraft.wiki/w/Canyon)
- Carver caves: overworld Y −56 to 180, likelier −56 to 47; rooms 1–14 tall and 5–15 wide; trunks 2–38 × 1–36; branches 2–7; length 85–112; carvers cannot cut red sand or snow blocks — [minecraft.wiki: Cave](https://minecraft.wiki/w/Cave)
- Replay across chunks: `applyCarvers` "goes through every chunk in the 17x17 area" around the chunk being generated (range 8 chunks), as cited in the earlier report — [NeoForged docs: chunk generation](https://docs.neoforged.net/docs/worldgen/chunkgeneration)

### Inferences
- Expected canyons: 0.01 per 16×16 chunk ≈ 1 per 25,600 m², i.e. one canyon start per ~160×160 blocks.
- `y_scale` 3 with `vertical_radius_default_factor` 1 makes the cross-section tall and narrow (about 3× taller than wide). `width_smoothness` 3 presumably averages a per-y random width table over neighbouring y values, giving the ledged walls the wiki mentions. That is inferred from the field description.
- `vertical_rotation` ±0.125 keeps canyons nearly horizontal. The original algorithm steers with yaw/pitch angles (sin/cos). For our no-trig rule, a canyon would be a hashed polyline (direction vectors from hashed components normalised with `sqrt`) whose distance field every chunk can evaluate. The max reach (~127 blocks long plus radius) then bounds the anchor replay: about 9×9 of our 32-block chunk columns. This matches the earlier report's conclusion that carver replay is legal but costly.
- Our project should treat canyons as a separate, rare, surface-visible feature, and only once surface entrances and light exist.

### Gaps
- The exact canyon algorithm (step length, how width_smoothness is applied, the radius formula) is in Java code only, not read.
- The 26.x carver code range was not re-verified. The 17×17 figure comes from the NeoForged docs and may describe an earlier version.

## 7. Deepslate transition, ore blobs and veins (depth-based block replacement)

### Takeaway
Deepslate is a **material rule**: `vertical_gradient` with `true_at_and_below` y 0, `false_at_and_above` y 8 and `random_name` `minecraft:deepslate`, so the probability of deepslate falls linearly from 1 at y ≤ 0 to 0 at y ≥ 8. Ores pick their stone or deepslate variant by *what block they replace* (tags), not by y. Large ore veins are now also a material rule driven by density functions.

### Cited Findings
- `material_rule/overworld/underground.json` — [mcmeta material_rule/overworld/underground.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/underground.json):
  - in `sulfur_caves`: `sulfur_cave_bands`
  - in `ice_caves`: `ice_cave_bands`
  - else `vertical_gradient`(true ≤ 0, false ≥ 8, random_name `minecraft:deepslate`) → deepslate
  - the top-level overworld rule falls back to stone
- Gradient semantics: pass probability = `(false_at_and_above − Y) / (false_at_and_above − true_at_and_below)`, with `random_name` as the seed — [minecraft.wiki: Surface rule](https://minecraft.wiki/w/Surface_rule)
- The transition was moved to y 8 → 0 in 21w44a — [minecraft.wiki: Deepslate](https://minecraft.wiki/w/Deepslate)
- Cave-biome rock bands (26.x) — [mcmeta material_rule/overworld/sulfur_cave_bands.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/sulfur_cave_bands.json), [ice_cave_bands.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/ice_cave_bands.json), [noise/sulfur_cave_gradient.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise/sulfur_cave_gradient.json), [noise/ice_cave_gradient.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/noise/ice_cave_gradient.json):
  - **Sulfur bands:** 3D `noise_threshold` on `sulfur_cave_gradient` (base_octave −5, 3 octaves [1, 0, 1]): −0.4…−0.1 → cinnabar, 0…0.4 → sulfur, >0.4 → cinnabar.
  - **Ice bands:** `ice_cave_gradient` (−4, [1, 0, 1]): −0.6…−0.5 calcite, −0.5…0.2 packed_ice, 0.2…0.3 calcite, 0.3…0.5 packed_ice, 0.5…0.7 calcite.
  - Gaps between the bands fall through to the next rule.
- Ore blobs — [mcmeta feature/ore_diamond_small.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/ore_diamond_small.json), [placed_feature/ore_diamond.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/ore_diamond.json), [feature/ore_tuff.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/ore_tuff.json), [placed_feature/ore_tuff.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/ore_tuff.json), [placed_feature/ore_iron_upper.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/ore_iron_upper.json):
  - `ore_diamond_small`: `size` 4, `discard_chance_on_air_exposure` 0.5. Targets: diamond_ore on `#stone_ore_replaceables`; deepslate_diamond_ore on `#deepslate_ore_replaceables`; plus new `#height_specific_ore_replaceables` targets (stone variant if height 4–2031, else deepslate). Placement: count 7, trapezoid y −144…16 (above_bottom −80…80).
  - `ore_tuff`: size 64, count 2, y bottom…0.
  - `ore_iron_upper`: count 90, trapezoid y 80…384.
- Ore veins (26.x material rules) — [mcmeta material_rule/overworld/copper_ore_vein.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/copper_ore_vein.json), [iron_ore_vein.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/iron_ore_vein.json), [density_function/overworld/ore_vein/](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/density_function/overworld/ore_vein):
  - `copper_ore_vein`: density `ore_vein/copper_density` (y 0–50, toggle > 0.4, edge taper of 0.01/block over 20 blocks), filler granite, ore copper_ore, `raw_ore_chance` 0.02 raw_copper_block.
  - `iron_ore_vein`: y −60…−8, toggle < −0.4, filler tuff, ore deepslate_iron_ore.
  - `mask` = `0.08 − max(|vein_a|, |vein_b|)` (xz/y scale 4, 4×8×4 interpolated) where |toggle| ≥ 0.4.
  - `richness` = `clamp(|toggle|, 0.4, 0.6) − 0.3`.
  - The `ore_vein` material rule was added in 26.3 snapshot 10 — [minecraft.wiki: Surface rule](https://minecraft.wiki/w/Surface_rule)

### Inferences
- The deepslate gradient is a per-voxel hashed coin flip against a linear ramp. That maps directly to our salted position hash: `hash(pos, "deepslate") < (8 − y)/8`.
- Choosing ore variants by the host block's tag decouples ores from depth rules. Placing ores after the stone/deepslate pass gets the variant for free.
- `discard_chance_on_air_exposure` (0.5 for diamonds) is how ores thin out on cave walls. It is a scan of 6 neighbours of the *base terrain*, so it is order-independent if computed against pure terrain.
- Sulfur and ice bands show the 26.x pattern: **a cave biome restyles the host rock with 3D noise bands**, which is cheaper than features and purely positional.

### Gaps
- How `vertical_gradient`'s `random_name` is turned into a per-position random value is not documented on the page fetched.
- The purpose of the new `#height_specific_ore_replaceables` targets (height_match 4–2031) was not investigated.
