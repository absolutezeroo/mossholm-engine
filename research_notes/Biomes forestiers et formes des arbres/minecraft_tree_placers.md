# Minecraft Java tree generation: configured features, placer algorithms, sizes and biome placement (1.20 to 1.21.10)

Method. Everything below is read from primary data, not from wiki paraphrase:

- Decompiled 1.21.10 client sources in `extremeheat/extracted_minecraft_data`, branch `client1.21.10` (the same mirror the earlier report used). Short names used below, all under `https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/`:
  - TreeFeatures = `data/worldgen/features/TreeFeatures.java`, VegetationFeatures = `data/worldgen/features/VegetationFeatures.java`, VegetationPlacements = `data/worldgen/placement/VegetationPlacements.java`, TreePlacements = `data/worldgen/placement/TreePlacements.java`, BiomeDefaultFeatures = `data/worldgen/BiomeDefaultFeatures.java`, OverworldBiomes = `data/worldgen/biome/OverworldBiomes.java`
  - placers under `world/level/levelgen/feature/{trunkplacers,foliageplacers,rootplacers,treedecorators,featuresize}/`, plus `world/level/levelgen/feature/TreeFeature.java` and `RandomSelectorFeature.java`.
- The vanilla data-generator JSON in `misode/mcmeta`, tags `1.20.1-data` and `1.21.1-data` (`data/minecraft/worldgen/configured_feature/*.json`, `placed_feature/*.json`, `tags/block/*.json`).

Notation used in the pseudo-code: `H` = sampled trunk height, `fh` = foliage height, `R` = foliage radius, `off` = foliage offset. An *attachment* is `(pos, radiusOffset, doubleTrunk)`, returned by the trunk placer and consumed by the foliage placer once per attachment. `nextInt(n)` is in `[0, n)`. Heights are relative to the sapling or ground position, with y = 0 the lowest log.

## Q1. Exact parameters of each configured tree feature, with versions

### Takeaway
Every vanilla tree is one `minecraft:tree` configuration: a trunk placer (`base_height + nextInt(a+1) + nextInt(b+1)`), a foliage placer (`radius`, `offset` and a type-specific height), an optional root placer (mangrove only), a `minimum_size` clearance profile, `ignore_vines` and a list of decorators. Between 1.20.1 and 1.21.1 the shape numbers are byte-identical; only the IntProvider JSON format changed. 1.21.4 to 1.21.10 add pale oak, leaf-litter variants and fallen trees, but they do not change the shapes.

### Cited Findings

**Shared trunk/foliage parameter rules**
- Trunk height is `baseHeight + nextInt(heightRandA + 1) + nextInt(heightRandB + 1)`. The codec caps are `MAX_BASE_HEIGHT = 32`, `MAX_RAND = 24` and `MAX_HEIGHT = 80` — [TrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/TrunkPlacer.java)
- Foliage `radius` and `offset` are IntProviders whose codec range is 0..16. The blob family adds an int `height` (codec range 0..16) — [FoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/FoliagePlacer.java), [BlobFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/BlobFoliagePlacer.java)
- `FeatureSize` has `MAX_WIDTH = 16` and an optional `min_clipped_height` (0..80). `two_layers_feature_size(limit, lower_size, upper_size)` gives a clearance half-width of `lower_size` below `limit` and `upper_size` above it. `three_layers_feature_size(limit, upper_limit, lower_size, middle_size, upper_size)` gives `lower` below `limit`, `upper` when `y >= H - upper_limit`, and `middle` otherwise — [FeatureSize.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/featuresize/FeatureSize.java), [TwoLayersFeatureSize.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/featuresize/TwoLayersFeatureSize.java), [ThreeLayersFeatureSize.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/featuresize/ThreeLayersFeatureSize.java)

**Per tree (1.21.10 code; the 1.21.1 JSON agrees wherever it was fetched)** — [TreeFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/TreeFeatures.java)

| configured feature | trunk placer (base, rand_a, rand_b, extras) | foliage placer (radius, offset, extras) | minimum_size | ignore_vines | decorators |
|---|---|---|---|---|---|
| `oak` (helper `createStraightBlobTree`) | straight (4, 2, 0) | blob (R 2, off 0, height 3) | two_layers(1, 0, 1) | true | none; `oak_bees_0002/002/005` add beehive 0.002/0.02/0.05 |
| `birch` | straight (5, 2, 0) | blob (2, 0, 3) | two_layers(1, 0, 1) | true | `birch_bees_0002/002/005` |
| `super_birch_bees_0002` (tall birch) | straight (5, 2, **6**) | blob (2, 0, 3) | two_layers(1, 0, 1) | true | beehive 0.002 (`super_birch_bees`: beehive 1.0) |
| `fancy_oak` | fancy (3, 11, 0) | fancy (R 2, off 4, height 4) | two_layers(0, 0, 0, **min_clipped_height 4**) | true | `fancy_oak_bees_0002/002/005` and `fancy_oak_bees` (1.0) |
| `swamp_oak` | straight (5, 3, 0) | blob (R **3**, 0, 3) | two_layers(1, 0, 1) | false | leave_vine 0.25 |
| `spruce` | straight (5, 2, 1) | spruce (R uniform 2..3, off uniform 0..2, trunk_height uniform 1..2) | two_layers(2, 0, 2) | true | none |
| `pine` | straight (6, 4, 0) | pine (R 1, off 1, height uniform 3..4) | two_layers(2, 0, 2) | true | none |
| `mega_spruce` | giant (13, 2, 14) | mega_pine (R 0, off 0, crown_height uniform **13..17**) | two_layers(1, 1, 2) | false | alter_ground → podzol |
| `mega_pine` | giant (13, 2, 14) | mega_pine (R 0, off 0, crown_height uniform **3..7**) | two_layers(1, 1, 2) | false | alter_ground → podzol |
| `dark_oak` | dark_oak (6, 2, 1) | dark_oak (R 0, off 0) | three_layers(limit 1, upper_limit 1, lower 0, middle 1, upper 2) | true | none (1.21.5+: `dark_oak_leaf_litter` variant) |
| `jungle_tree` | straight (4, 8, 0) | blob (2, 0, 3) | two_layers(1, 0, 1) | true | cocoa 0.2, trunk_vine, leave_vine 0.25 (`jungle_tree_no_vine`: none) |
| `mega_jungle_tree` | mega_jungle (10, 2, 19) | mega_jungle (R 2, off 0, height 2) | two_layers(1, 1, 2) | false | trunk_vine, leave_vine 0.25 |
| `jungle_bush` | straight (1, 0, 0), jungle log | bush (R 2, off 1, height 2), **oak leaves** | two_layers(0, 0, 0) | false | none |
| `acacia` | forking (5, 2, 2) | acacia (R 2, off 0) | two_layers(1, 0, 2) | true | none |
| `cherry` | cherry (7, 1, 0; branch_count weighted {1, 2, 3} equal weights; branch_horizontal_length uniform 2..4; branch_start_offset_from_top uniform −4..−3; branch_end_offset_from_top uniform −1..0) | cherry (R 4, off 0, height 5, wide_bottom_layer_hole_chance 0.25, corner_hole_chance 0.25 in the JSON (0.5 in the decompiled code, see the note), hanging_leaves_chance 0.16666667, hanging_leaves_extension_chance 0.33333334) | two_layers(1, 0, 2) | true | none; `cherry_bees_005`: beehive 0.05 |
| `mangrove` | upwards_branching (2, 1, 4; extra_branch_steps uniform 1..4; place_branch_per_log_probability 0.5; extra_branch_length uniform 0..1; can_grow_through `#mangrove_logs_can_grow_through`) | random_spread (R 3, off 0, foliage_height 2, leaf_placement_attempts 70) | two_layers(2, 0, 2) | true | leave_vine 0.125; attached_to_leaves (propagule); beehive 0.01 |
| `tall_mangrove` | upwards_branching (**4, 1, 9**; extra_branch_steps uniform **1..6**; same others) | random_spread (3, 0, 2, 70) | two_layers(**3**, 0, 2) | true | same as mangrove |

- **Cherry corner_hole_chance, a conflict to settle.** The 1.21.10 code builds `CherryFoliagePlacer(ConstantInt 4, ConstantInt 0, ConstantInt 5, 0.25F, 0.5F, 0.16666667F, 0.33333334F)` — [TreeFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/TreeFeatures.java). The constructor order is `(radius, offset, height, wideBottomLayerHoleChance, cornerHoleChance, hangingLeavesChance, hangingLeavesExtensionChance)` — [CherryFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/CherryFoliagePlacer.java). That gives corner_hole_chance **0.5**. The data-generator JSON instead reads `"corner_hole_chance": 0.25, "wide_bottom_layer_hole_chance": 0.25, "hanging_leaves_chance": 0.16666667, "hanging_leaves_extension_chance": 0.33333334`, and it does so in all three versions fetched: [cherry.json 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/cherry.json), [1.21.1](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/cherry.json) and [1.21.10](https://github.com/misode/mcmeta/blob/1.21.10-data/data/minecraft/worldgen/configured_feature/cherry.json). The two primary sources conflict even at the same version, and I could not explain it from the decompiled text. The JSON is what the game loads from its vanilla data pack, so **use 0.25** and treat 0.5 as unexplained.
- **Cherry JSON (1.21.1), verbatim key values:** `cherry_trunk_placer` `base_height 7, height_rand_a 1, height_rand_b 0, branch_count weighted_list [1:1, 2:1, 3:1], branch_horizontal_length uniform 2..4, branch_start_offset_from_top {min −4, max −3}, branch_end_offset_from_top uniform −1..0`. Foliage `cherry_foliage_placer radius 4, offset 0, height 5`. `minimum_size two_layers limit 1, lower 0, upper 2`. `ignore_vines true` — [cherry.json 1.21.1](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/cherry.json)
- **Mangrove root placer (1.21.1 JSON):**
  - `mangrove_root_placer`: `trunk_offset_y` uniform 1..3; `root_provider` mangrove_roots; `above_root_placement` {moss_carpet, chance 0.5}.
  - `mangrove_root_placement`: `can_grow_through #mangrove_roots_can_grow_through`, `muddy_roots_in [mud, muddy_mangrove_roots]`, `muddy_roots_provider muddy_mangrove_roots`, `max_root_width 8`, `max_root_length 15`, `random_skew_chance 0.2`.
  - Decorators: `leave_vine 0.125`; `attached_to_leaves {probability 0.14, exclusion_radius_xz 1, exclusion_radius_y 0, required_empty_blocks 2, directions [down], block_provider randomized_int_state_provider(mangrove_propagule hanging=true, property age, uniform 0..4)}`; `beehive 0.01`.
  - Source: [mangrove.json 1.21.1](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/mangrove.json)
- `tall_mangrove` differs only in its root `trunk_offset_y` uniform 3..7, trunk (4, 1, 9), `extra_branch_steps` 1..6 and `minimum_size limit 3` — [TreeFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/TreeFeatures.java)
- **Tag contents (1.21.1):**
  - `mangrove_roots_can_grow_through` = mud, muddy_mangrove_roots, mangrove_roots, moss_carpet, vine, mangrove_propagule, snow — [tag](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/tags/block/mangrove_roots_can_grow_through.json)
  - `mangrove_logs_can_grow_through` = mud, muddy_mangrove_roots, mangrove_roots, mangrove_leaves, mangrove_log, mangrove_propagule, moss_carpet, vine — [tag](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/tags/block/mangrove_logs_can_grow_through.json)
- JSON field names as the data generator writes them (1.21.1):
  - `spruce`: `foliage_placer {type spruce_foliage_placer, radius uniform 2..3, offset uniform 0..2, trunk_height uniform 1..2}`.
  - `pine`: `{pine_foliage_placer, radius 1, offset 1, height uniform 3..4}`.
  - `mega_pine`: `{mega_pine_foliage_placer, radius 0, offset 0, crown_height uniform 3..7}` with `alter_ground provider podzol` and `ignore_vines false`.
  - `dark_oak`: `{three_layers_feature_size limit 1, lower_size 0, middle_size 1, upper_limit 1, upper_size 2}`.
  - `fancy_oak`: `{two_layers_feature_size limit 0, lower_size 0, upper_size 0, min_clipped_height 4}`, foliage `{fancy_foliage_placer height 4, offset 4, radius 2}`.
  - `jungle_bush`: `{bush_foliage_placer height 2, offset 1, radius 2}`.
  - Source: mcmeta 1.21.1-data, e.g. [spruce.json](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/spruce.json), [mega_pine.json](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/mega_pine.json), [dark_oak.json](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/dark_oak.json), [fancy_oak.json](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/fancy_oak.json), [jungle_bush.json](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/jungle_bush.json)
- **Version differences, measured:**
  - `acacia` and `mega_jungle_tree` JSON are byte-identical between 1.20.1 and 1.21.1.
  - `cherry` and `mangrove` differ only in serialization: 1.20.1 wraps uniform bounds in `"value": {min_inclusive, max_inclusive}`, while 1.21.1 writes them flat. The numbers are identical.
  - Sources: [cherry 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/cherry.json) vs [cherry 1.21.1](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/cherry.json); [mangrove 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/mangrove.json) vs [mangrove 1.21.1](https://github.com/misode/mcmeta/blob/1.21.1-data/data/minecraft/worldgen/configured_feature/mangrove.json)
- 1.21.10 has features that 1.21.1 lacks:
  - `pale_oak` / `pale_oak_creaking`: same dark_oak trunk (6, 2, 1) and foliage, plus `PaleMossDecorator(0.15, 0.4, 0.8)` and `CreakingHeartDecorator(1.0)`.
  - `*_leaf_litter` variants, which add `PlaceOnGroundDecorator(96 tries, 4 radius, 2 height, leaf litter 1..3)` and `(150, 2, 2, 1..4)`.
  - `fallen_{oak,birch,super_birch,jungle,spruce}_tree`, with log lengths uniform 4..7, 5..8, 5..15, 4..11 and 6..10.
  - Source: [TreeFeatures.java 1.21.10](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/TreeFeatures.java)
- Beehive decorator instances used: 0.002, 0.01, 0.02, 0.05, 1.0 — [TreeFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/TreeFeatures.java)

### Inferences
- Vanilla needs only **10 trunk shapes** (straight, forking, giant, mega_jungle, dark_oak, fancy, bending, cherry, upwards_branching; pale oak reuses dark_oak), **12 crown shapes** and **1 root shape** to cover every overworld tree. Species are parameter combinations, which matches the "closed set of engine shape kinds + species as data" direction of the earlier report.
- Most species differ only by a handful of ints. Oak, birch, super birch, jungle and swamp oak are the same `straight + blob` pair with different `(base, a, b, R)`. A small data schema covers them all.
- The codec caps (trunk ≤ 80, foliage radius/offset ≤ 16, clearance half-width ≤ 16) are a ready-made pattern for a "reach bound checked at load" validation.

### Gaps
- Apart from `cherry.json`, the 1.21.10 values come from decompiled code, not from the 1.21.10 JSON. The cherry `corner_hole_chance` conflict (code 0.5, JSON 0.25 in 1.20.1, 1.21.1 and 1.21.10) is unexplained.
- I did not open `bending_trunk_placer` (azalea) or `PaleMossDecorator` in detail; they are out of scope.

## Q2. Algorithms of each trunk, foliage and root placer, step by step

### Takeaway
Each placer is a short deterministic walk driven by one RNG:
- Straight trunks stack logs.
- Forking (acacia), dark-oak and cherry trunks walk diagonally or in L-steps toward a target.
- Giant and mega-jungle trunks are 2×2 columns; mega jungle adds diagonal branches.
- Upwards-branching (mangrove) spawns 50%-chance diagonal side shoots, and the mangrove root placer recursively simulates arching roots down to ground.

Crowns are stacks of square "leaf rows", trimmed by a per-type `shouldSkipLocation` corner rule, except random_spread (mangrove, azalea), which scatters leaves.

### Cited Findings

**TreeFeature driver** — [TreeFeature.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/TreeFeature.java)

```
H   = trunkPlacer.getTreeHeight(rng)
fh  = foliagePlacer.foliageHeight(rng, H, cfg)
R   = foliagePlacer.foliageRadius(rng, H - fh)        // only pine uses the argument
origin' = rootPlacer ? origin.above(trunk_offset_y.sample) : origin
reject if the tree would leave the world's min/max Y
free = getMaxFreeTreeHeight(...)   // for y in 0..H+1: check the square of half-width
                                   // minimum_size.getSizeAtHeight(H, y) around the trunk;
                                   // first blocked y -> return y-2
if free >= H or (min_clipped_height set and free >= it):
    if rootPlacer and !placeRoots(...): fail
    attachments = trunkPlacer.placeTrunk(..., height = free, origin')
    for a in attachments: foliagePlacer.createFoliage(..., H, a, fh, R, offset.sample)
    run decorators (logs, leaves and roots lists, each sorted by Y ascending)
    recompute leaf DISTANCE (BFS from logs, up to 6) within the tree's bounding box
```

- A block counts as "free" when it is air or `#replaceable_by_trees` (`validTreePos`). `isFree` also accepts existing logs. Unless `ignore_vines` is set, vines block the clearance check — [TreeFeature.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/TreeFeature.java), [TrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/TrunkPlacer.java)
- Leaves are placed only on air or replaceable blocks that are not persistent leaves. They become waterlogged when they replace a water source — [FoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/FoliagePlacer.java)
- `setDirtAt` turns the block under each trunk column into dirt unless it already is dirt (grass and mycelium are converted too). Giant and dark-oak trunks do this under all four columns — [TrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/TrunkPlacer.java)
- Decorator context lists (logs, leaves, roots) are sorted by Y ascending — [TreeDecorator.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/treedecorators/TreeDecorator.java)

**Leaf row primitive** — [FoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/FoliagePlacer.java)

```
placeLeavesRow(center, r, y, double):
  for dx in -r..r+(double?1:0), dz likewise:          // a 2-wide trunk gives an even (2r+2) row
     ax = double ? min(|dx|, |dx-1|) : |dx|; az likewise   // distance from the 2x2 core
     if !shouldSkipLocation(rng, ax, y, az, r, double): tryPlaceLeaf(center + (dx, y, dz))
```

`placeLeavesRowWithHangingLeavesBelow(..., chance, extChance)` places the row, then walks its perimeter. Under each perimeter leaf it adds one leaf with probability `chance`, and if that succeeds a second one below with `extChance`. A hanging leaf is refused at Manhattan distance ≥ 7 from the point below the centre.

**Trunk placers**
- **straight**: dirt under the origin; logs at y = 0..H−1; one attachment at y = H (r +0, single) — [StraightTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/StraightTrunkPlacer.java)
- **forking (acacia)** — [ForkingTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/ForkingTrunkPlacer.java)

  ```
  d = random horizontal dir
  bendStart = H - nextInt(4) - 1          // H-1 .. H-4
  bendSteps = 3 - nextInt(3)              // 1..3
  x, z = origin
  for i in 0..H-1:
      if i >= bendStart and bendSteps > 0: x += d.x; z += d.z; bendSteps--   // diagonal lean
      place log at (x, i, z)   -> top = i+1
  attachment (x, top, z), radiusOffset +1
  d2 = random horizontal dir; if d2 != d:                 // ~3/4 of acacias get a second arm
      i = bendStart - nextInt(2) - 1; len = 1 + nextInt(3)   // 1..3
      x, z = origin                       // the second arm starts from the trunk column
      while i < H and len > 0: if i >= 1: x += d2.x; z += d2.z; place log (x, i, z); top = i+1
                               i++; len--
      attachment (x, top, z), radiusOffset 0
  ```

- **giant (mega spruce/pine)**: dirt under the 2×2. For y in 0..H−1, a log at (0, y, 0); while y < H−1, also logs at (1,y,0), (1,y,1) and (0,y,1). Each log is placed only if `isFree`. One attachment at (0, H, 0), double trunk — [GiantTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/GiantTrunkPlacer.java)
- **mega_jungle**: the giant trunk, then branches — [MegaJungleTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/MegaJungleTrunkPlacer.java)

  ```
  for (y = H-2-nextInt(4); y > H/2; y -= 2 + nextInt(4)):
      a = nextFloat() * 2π
      for i in 0..4: dx = (int)(1.5 + cos(a)*i); dz = (int)(1.5 + sin(a)*i)
                     place log at (dx, y-3+i/2, dz)        // 5 logs, rising 2 over a reach of 4
      attachment (dx, y, dz), radiusOffset -2, single
  ```

- **dark_oak** — [DarkOakTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/DarkOakTrunkPlacer.java)

  ```
  dirt under 2x2; d = random dir; bendStart = H - nextInt(4); bendSteps = 2 - nextInt(3)   // 0..2
  for i in 0..H-1: if i >= bendStart and bendSteps > 0: shift (x, z) by d; bendSteps--
                   if (x, i, z) is air or leaves: logs at (x,i,z), (x+1,i,z), (x,i,z+1), (x+1,i,z+1)
  attachment (x, H-1, z), r+0, double                        // the crown sits ON the top log layer
  for dx in -1..2, dz in -1..2, outside the inner 2x2 (12 ring cells):
      if nextInt(3) == 0:                                     // 1/3 chance each
          len = 2 + nextInt(3)                                // 2..4
          logs at (dx, H-2 .. H-1-len, dz)                    // a stub hanging down from the canopy
          attachment (dx, H-1, dz), r+0, single
  ```

  The ring offsets are taken from the *original* origin, not from the leaned trunk.
- **fancy (large oak)**: constants 0.618, 1.382, 0.381 and 0.328 — [FancyTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/FancyTrunkPlacer.java)

  ```
  h = H + 2; trunkTop = floor(h * 0.618); dirt under origin
  clusters = [ (pos (0, h-5, 0), branchBase = trunkTop) ]
  for y from h-5 down to 0:
      s = treeShape(h, y)       // -1 if y < 0.3h; else 0.5*sqrt((h/2)^2 - (h/2 - y)^2)
      if s >= 0 (1 cluster per layer):
          len = s * (nextFloat() + 0.328); a = nextFloat()*2π
          c = (floor(len*sin a + 0.5), y-1, floor(len*cos a + 0.5))
          if line c -> c+5 up is free:
              base = min(trunkTop, c.y - sqrt(dx²+dz²) * 0.381)   // the branch slopes up 0.381 per block
              if line (0, base, 0) -> c is free: clusters += (c, base)
  draw the trunk line (0,0,0) -> (0, trunkTop, 0) with logs
  for each cluster whose (base - origin.y) >= 0.2*h: draw a log line base -> c
      (logs get axis X/Z/Y from the dominant delta)
  attachments = the clusters passing the same 0.2*h trim
  ```

  `makeLimb` is a DDA line: steps = max(|dx|, |dy|, |dz|), with each point at `floor(0.5 + i*delta/steps)`.
- **cherry** — [CherryTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/CherryTrunkPlacer.java)

  ```
  s1 = max(0, H-1 + branch_start_offset_from_top.sample)      // H-5 or H-4
  s2 = max(0, H-1 + uniform(min, max-1).sample)               // = H-5; if s2 >= s1: s2++   -> adjacent heights
  n = branch_count.sample (1, 2 or 3)
  trunkLen = (n == 3) ? H : (n == 2) ? max(s1, s2) + 1 : s1 + 1
  logs (0, 0..trunkLen-1, 0); if n == 3: attachment (0, H, 0)  // the central crown exists only when n = 3
  d = random dir
  branch(d, s1); if n >= 2: branch(opposite(d), s2)
  branch(dir, start):
      p = (0, start, 0); endY = H-1 + branch_end_offset_from_top.sample   // H-2 or H-1
      long = (start < trunkLen-1) or (endY < start)
      len = branch_horizontal_length.sample + (long ? 1 : 0)             // 2..5
      target = dir*len + (0, endY, 0)
      move p 1 (or 2 if long) along dir, placing horizontal logs (axis = dir)
      while manhattan(p, target) > 0:
          vertical = nextFloat() < |target.y - p.y| / manhattan(p, target)
          step p vertically (toward target.y) if vertical, else along dir; place a log (Y axis if vertical)
      return attachment (target + 1 up), r+0
  ```

- **upwards_branching (mangrove)** — [UpwardsBranchingTrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/UpwardsBranchingTrunkPlacer.java)

  ```
  for i in 0..H-1 at the trunk column (origin' raised by the root placer):
      if log placed and i < H-1 and nextFloat() < 0.5:
          d = random dir
          startOff = max(0, L1 - L2 - 1)   // L = extra_branch_length.sample, 0..1 -> always 0 in vanilla
          steps = extra_branch_steps.sample                    // 1..4 (tall: 1..6)
          for (j = startOff; j < H and steps > 0; steps--, j++):
              if j >= 1: x,z += d; place log (x, logY + j, z); attachment AT that log position
          if final height - logY > 1: attachments at (x, endY, z) and (x, endY-2, z)
      if i == H-1: attachment (0, top+1, 0)
  ```

  Because `j` starts at 0 and step 0 places nothing, a branch has `steps − 1` diagonal logs. Logs may grow through `#mangrove_logs_can_grow_through` (mud, roots, mangrove leaves and logs, propagules, moss carpet, vine).

**Root placer (mangrove)** — [MangroveRootPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/rootplacers/MangroveRootPlacer.java), [RootPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/rootplacers/RootPlacer.java)

```
trunk origin T = ground origin + trunk_offset_y (1..3; tall 3..7)
every cell from ground to T-1 must be placeable, else fail the whole tree
roots = [T-1]
for each horizontal dir: simulate(T+dir, dir, depth 0, list) or fail; roots += list + (T+dir)
simulate(p, dir, depth, list):
    if depth == 15 or list.size > 15: return false     // never reached ground -> the tree fails
    for q in candidates(p): if placeable(q): list += q; if !simulate(q, dir, depth+1, list): return false
    return true                                          // stops when it hits non-placeable ground
candidates(p): m = manhattan(p, T)
    5 < m <= 8 : 20% -> [down, side-down] else [down]
    m > 8      : [down]
    else       : 20% -> [down]; else 50/50 [side (dir)] or [down]
place each root: in mud or muddy roots -> muddy_mangrove_roots; else mangrove_roots (waterlogged in water);
                 then 50% moss_carpet on top if the cell above is air
```

`placeable` means air, `#replaceable_by_trees`, or `#mangrove_roots_can_grow_through` (mud, muddy roots, roots, moss carpet, vine, propagule, snow).

**Foliage placers** — files under [foliageplacers/](https://github.com/extremeheat/extracted_minecraft_data/tree/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers)
- **blob** (oak, birch, jungle, swamp): rows y = off .. off−fh. Each row's radius is `max(R + rOff − 1 − y/2, 0)`, with Java integer division toward zero. For R = 2, fh = 3 that gives y = 0: 1, y = −1: 1, y = −2: 2, y = −3: 2. Skip rule: a corner `|dx| == |dz| == r` is skipped when `nextInt(2) == 0 || y == 0`, so the top row is always a plus shape and the other corners have a 50% chance — [BlobFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/BlobFoliagePlacer.java)
- **fancy**: rows y = off .. off−fh (4 .. 0 for the large oak). Radius R at the top and bottom rows, R+1 in between. Skip rule: skip if `(|dx|+0.5)² + (|dz|+0.5)² > r²`. So r = 3 gives a 5×5 minus its corners (21 cells) and r = 2 gives a plus of 5 cells. Each cluster is therefore a 5-row ball of 5 + 3×21 + 5 = 73 leaves before obstruction — [FancyFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/FancyFoliagePlacer.java)
- **bush** (jungle bush): rows y = off .. off−fh, radius `R + rOff − 1 − y` (y = 1: 0, y = 0: 1, y = −1: 2). Corners have a 50% skip chance — [BushFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/BushFoliagePlacer.java)
- **spruce**: `fh = max(4, H − trunk_height.sample)`. The alternating cone — [SpruceFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/SpruceFoliagePlacer.java)

  ```
  r = nextInt(2); cap = 1; reset = 0
  for y = off down to -fh: row(r, y)
      if r >= cap: r = reset; reset = 1; cap = min(cap+1, R + rOff)
      else: r++
  // starting at 0, the sequence is 0,1, 0,1,2, 1,2,3, 1,2,3, ...: rings that widen downward and
  // snap back to 1, which is the layered look
  ```

  Skip rule: corners `|dx| == |dz| == r` are skipped when r > 0.
- **pine**: `fh = height.sample` (3..4); `R = radius + nextInt(max(H − fh + 1, 1))`. Rows y = off .. off−fh, starting at r = 0. After each row: if r ≥ 1 and y == off−fh+1, then r−− (the second-to-last row shrinks the last one); else if r < R, r++. So fh = 3 gives radii 0, 1, 2, 1 and fh = 4 gives 0, 1, 2, 3, 2 (capped by R). Corners are skipped when r > 0 — [PineFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/PineFoliagePlacer.java)
- **mega_pine** (mega spruce/pine): `fh = crown_height.sample`. For each y from top−fh to top, with d = top − y: `r = R + rOff + floor(d / fh * 3.5)`. If d > 0, r equals the previous row's r and y is even, place r+1 instead (ragged "shelves"). Rows are 2×2-centred. Skip rule: skip if `ax + az >= 7` or `ax² + az² > r²`. The radius grows from 0 at the tip to 3 (4 with the bump) at the crown base — [MegaPineFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/MegaPineFoliagePlacer.java)
- **mega_jungle**: number of rows − 1 = fh (2) for the double-trunk top, else `1 + nextInt(2)` for branch attachments. Rows y = off .. off−n with radius `R + rOff + 1 − y`. The main crown (rOff 0, R 2) gets radii 3, 4, 5, 2×2-centred. Branch crowns (rOff −2) get 1, 2 (, 3). Skip rule as mega_pine (`ax+az >= 7` or outside circle r) — [MegaJungleFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/MegaJungleFoliagePlacer.java)
- **dark_oak** (fh fixed 4, unused): centre = attachment + off — [DarkOakFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/DarkOakFoliagePlacer.java)
  - Double trunk: rows at y = −1 (R+2), 0 (R+3) and 1 (R+2), plus y = 2 (R) with 50% chance. Since R = 0, that is a 6×6 / 8×8 / 6×6 stack plus a 2×2 tuft.
  - Single (side stubs): y = −1 (R+2 = 5×5 without corners), y = 0 (R+1 = 3×3).
  - Skips: at y = 0 on a double trunk, the four extreme corners of the 8×8; at y = −1 single, the corners; at y = 1, `ax + az > 2r − 2`.
- **acacia** (fh 0): centre = attachment + off — [AcaciaFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/AcaciaFoliagePlacer.java)

  ```
  row(R + rOff, y = -1)        // level with the top log: radius 3 (main) / 2 (second arm), corners cut
  row(R - 1,    y = 0)         // radius 1
  row(R + rOff - 1, y = 0)     // radius 2 (main) / 1 (arm)
  y == 0 skip: (ax > 1 or az > 1) and ax != 0 and az != 0  -> 3x3 plus 4 arms reaching 2
  ```

  The result is the flat two-layer umbrella.
- **cherry** (R 4, fh 5): `r' = R + rOff − 1 = 3`. Rows: y = fh−3 = 2 at r'−2 = 1; y = 1 at r'−1 = 2; y = 0 at 3; y = −1 at 3 with hanging leaves; y = −2 at 2 with hanging leaves — [CherryFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/CherryFoliagePlacer.java)
  - Skips: at y = −1, edge cells (ax == r or az == r) with `wide_bottom_layer_hole_chance`.
  - If r > 2: the exact corners are always skipped, and cells with ax + az > 2r − 2 are skipped with `corner_hole_chance`.
  - If r ≤ 2: corners are skipped with `corner_hole_chance`.
  - Hanging leaves: 1/6 chance under perimeter leaves, then 1/3 for a second one below.
- **random_spread** (mangrove, azalea): for each of `leaf_placement_attempts` (70) tries, offset = `(nextInt(R) − nextInt(R), nextInt(fh) − nextInt(fh), nextInt(R) − nextInt(R))`. With R = 3 and fh = 2 that is a triangular distribution over x, z ∈ [−2, 2], y ∈ [−1, 1]: a 5×3×5 puff, densest at the centre. There is no skip rule — [RandomSpreadFoliagePlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/foliageplacers/RandomSpreadFoliagePlacer.java)

**Decorators** — files under [treedecorators/](https://github.com/extremeheat/extracted_minecraft_data/tree/client1.21.10/client/net/minecraft/world/level/levelgen/feature/treedecorators)
- **beehive(p)**: once per tree with probability p.
  - Height: `max(lowestLeafY − 1, lowestLogY + 1)`, or without leaves `min(lowestLog + 1 + nextInt(3), topLog)`.
  - Position: next to a log at that height, on the S, E or W side (never N), where that cell and the cell south of it are air.
  - The nest faces south and holds 2–3 bees.
- **trunk_vine**: for every log, each of the 4 sides independently gets a vine with chance 2/3 when air.
- **leave_vine(p)**: for every leaf, each side independently gets a vine with chance p when air, hanging down up to 4 more blocks while there is air.
- **cocoa(p)**: once per tree with probability p. Then, on logs at most 2 above the lowest log, each horizontal side gets a pod with 25% chance (random age 0..2, facing the log).
- **alter_ground(provider)** (podzol): for each lowest trunk or root cell:
  - a "circle" (5×5 minus corners) centred at (−1, −1), (2, −1), (−1, 2) and (2, 2);
  - plus 5 random tries on the border of an 8×8 square (offsets −3..4);
  - each circle cell searches y +2..−3 for grass or dirt and replaces it with podzol.
- **attached_to_leaves** (propagules): iterate the leaves in shuffled order; for each, pick a direction from the list (down). With probability p, and if the `required_empty_blocks` (2) cells in that direction are air and the target is not inside an exclusion box (xz ±1, y ±0) of an earlier propagule, place the block.

### Inferences
- Every algorithm is integer-friendly except four uses of floats: `nextFloat` chance tests, fancy oak's sqrt/sin/cos, mega jungle's cos/sin and mega_pine's `/fh*3.5`. For a deterministic integer-only engine (ADR 0007-style rules):
  - the fancy oak branch angle can be a lookup of N directions;
  - mega jungle's 5-step branch is a Bresenham line toward one of 8–16 headings;
  - the `floor(d/fh*3.5)` ramp is `(d*7)/(2*fh)` in integers.
- The 2×2 trunks are expressed purely through `doubleTrunk`: the row primitive widens to 2r+2 and measures distance from the nearest core column. One flag reuses all the crown shapes.
- In vanilla, the mangrove "fail the tree if the roots never reach ground within 15" check is what keeps mangroves out of deep water (together with water depth ≤ 5 at placement).

### Gaps
- The `#replaceable_by_trees` tag contents were not fetched.
- `nextFloat`-based selection order details (exact RNG call order) matter only for bit-exact replication and were not analysed further.

## Q3. Maximum height and horizontal extent, and typical block counts

### Takeaway
Small trees (oak, birch, jungle small, jungle bush, acacia, pine, spruce, cherry, mangrove) stay within about 13 blocks high and 5–17 blocks wide. The giants (mega spruce/pine up to 30 high, mega jungle up to 32 high and about 15 wide, fancy oak up to 16 high and about 15 wide) are the ones that cross chunk borders and need a large "reach bound".

### Cited Findings
All bounds below are derived arithmetically from the parameters in Q1 and the algorithms in Q2: [TreeFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/TreeFeatures.java) and the placer sources cited in Q2. Each is a computation, not a measured in-game value. y = 0 is the lowest log; "height" counts blocks from the lowest log to the topmost leaf.

| tree | trunk H | height (blocks) | horizontal footprint (max) | notes |
|---|---|---|---|---|
| oak | 4–6 | 5–7 | 5×5 | 4 leaf rows (r 1, 1, 2, 2) |
| birch | 5–7 | 6–8 | 5×5 | |
| super (tall) birch | 5–13 | 6–14 | 5×5 | |
| swamp oak | 5–8 | 6–9 | 7×7 | blob R 3: rows r 2, 2, 3, 3 |
| jungle (small) | 4–12 | 5–13 | 5×5 (+ vines hanging up to 5) | |
| jungle bush | 1 | 3 | 5×5 | 1 jungle log, oak leaves r 0/1/2 |
| fancy oak | 3–14 (h = H+2 = 5–16; log trunk floor(0.618h) = 3–9) | up to H+2 = 16 (top cluster at h−5, leaves +4) | branch reach ≤ ~5 (`h/4 * 1.328`, h ≤ 16) + 2 crown → ≈ 15×15 | clusters 5×5×5 balls |
| spruce | 5–8 | 6–11 (top leaf at H+off, off ≤ 2) | 7×7 minus corners (r ≤ 3) | bare trunk 1–2 blocks at the base (fh = H−1 or H−2, min 4) |
| pine | 6–10 | 8–12 (top leaf at H+1) | ≤ 7×7 minus corners (r ≤ fh−1 ≤ 3) | crown only 4–5 rows at the top |
| mega spruce | 13–29 (2×2) | 14–30 (top leaf at H) | ≈ 10×10 (r ≤ 4 around the 2×2 core, `ax+az<7`) | crown 13–17 rows deep, podzol out to about ±5 |
| mega pine | 13–29 (2×2) | 14–30 | ≈ 10×10 | crown only 3–7 rows: long bare trunk |
| dark oak | 6–9 (2×2, may lean ≤ 2) | 8–11 (leaves up to H+1) | main 8×8 + lean 2 + ring stubs at −1..2 with r 2 → ≈ 10×10 | 0–12 hanging side stubs, 2–4 logs each |
| mega jungle | 10–31 (2×2) | 11–32 | main crown r 5 (2×2-centred, `ax+az<7`) ≈ 12; branches reach 4 + crown 2–3 → ≈ 15×15 | branches every 2–5 blocks in the upper half |
| acacia | 5–9 | 6–10 | main canopy r 3 shifted ≤ 3, second arm r 2 at ≤ 3 → ≈ 12–13 wide | flat 2-layer canopies |
| cherry | 7–8 | ≈ 9–11 (attachment ≤ H, leaves +2) | along the branch axis 2×(5 + 3) + 1 ≈ 17; across ≈ 7 | 1–3 crowns of r 3, hanging leaves below |
| mangrove | trunk 2–7, raised 1–3 by roots | ≈ 5–12 above ground | branches ≤ 3 logs + puff ±2; roots out to Manhattan 8 | |
| tall mangrove | trunk 4–14, raised 3–7 | ≈ 9–23 above ground | branches ≤ 5 logs + puff ±2; roots out to Manhattan 8 | |

- The engine-wide caps that bound any data-defined tree are the trunk codec maxima (`MAX_HEIGHT 80`), foliage radius ≤ 16 and clearance half-width ≤ 16 (`FeatureSize.MAX_WIDTH`) — [TrunkPlacer.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/trunkplacers/TrunkPlacer.java), [FeatureSize.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/featuresize/FeatureSize.java)
- Minecraft's own writes are limited to the 3×3 chunks around the decorating chunk, so a tree reaching more than about 16 blocks from its origin is silently cut. This is the context of the earlier report — [WorldGenRegion.java via the earlier report](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/server/level/WorldGenRegion.java)

### Inferences
Block counts are approximate, computed from the row shapes before any obstruction:
- **oak**: 4–6 logs and about 55 leaves (5 + ~6 + ~22 + ~22).
- **birch**: 5–7 logs and about 55 leaves.
- **jungle bush**: 1 log and about 1 + 8 + 22 ≈ 31 leaves.
- **spruce**: 5–8 logs and about 40–90 leaves (rings of 1–25 cells, 7–11 rows).
- **pine**: 6–10 logs and about 20–45 leaves.
- **acacia**: 6–12 logs and about 45 + 20 leaves for main + arm (row y = −1 r3 ≈ 45, y = 0 ≈ 13).
- **dark oak**: about 30–40 logs (4 per layer × H, plus 0–12 stubs × 2–4) and about 36 + 60 + 32 + ~2 ≈ 130 leaves for the main crown, plus side puffs.
- **fancy oak**: 10–40 logs and 1–10 clusters of ≤ 73 leaves (overlapping), so roughly 100–400 leaves.
- **cherry**: 7–20 logs and 1–3 crowns of about 9 + 21 + 37 + 37 + 21 ≈ 120 leaves each before holes, so about 100–300.
- **mangrove**: roots about 15–60, logs 5–20, leaves 45-ish per attachment (70 tries into 75 cells, with collisions), and 2–8 attachments.
- **mega spruce**: 4×H ≈ 50–116 logs and a crown of about 13–17 rows × ~30–60 cells ≈ 500–900 leaves.
- **mega jungle**: 40–124 trunk logs + 5 per branch, a top crown of about 150 leaves, and branch puffs of ~10–30 each.

These magnitudes matter for generation budgets: a single giant tree is one to two orders of magnitude more blocks than an oak.

### Gaps
- No primary source gives measured in-game averages of block counts per tree. The numbers above are my arithmetic and should be validated by generating samples.
- Mega jungle branch counts per tree (a geometric-like loop over the upper half) were not simulated.

## Q4. Which features are placed in which biomes, and their density per chunk

### Takeaway
A biome adds one "trees_*" placed feature. Its placement is `count` (often `countExtra(base, 0.1, 1)`, i.e. base attempts with a 10% chance of one more) per 16×16 chunk, then `in_square`, water depth ≤ 0, the `OCEAN_FLOOR` heightmap and the biome filter. That placed feature points to a `random_selector` that walks an ordered list and, for each entry, takes it if `nextFloat() < chance`, otherwise falls through to a default. Typical forests attempt 10–11 trees per chunk, jungles 50–51, dark forest 16, mangrove swamps 25, savanna 1–2 and plains 0–1.

### Cited Findings
- **Selector semantics**: `for entry in features: if rng.nextFloat() < entry.chance: return entry.place(); return default.place()`. Chances are therefore conditional on all earlier entries failing — [RandomSelectorFeature.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/RandomSelectorFeature.java)
- **countExtra(10, 0.1, 1)** serializes as `count: weighted_list [{data 10, weight 9}, {data 11, weight 1}]`. The full 1.20.1 placement for `trees_birch_and_oak` is `count(10:9, 11:1)`, `in_square`, `surface_water_depth_filter max_water_depth 0`, `heightmap OCEAN_FLOOR`, `biome` — [trees_birch_and_oak placed 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/placed_feature/trees_birch_and_oak.json)
- `treePlacement(count[, sapling])` = count, `InSquarePlacement.spread()`, `SurfaceWaterDepthFilter.forMaxDepth(0)` (TREE_THRESHOLD), `HEIGHTMAP_OCEAN_FLOOR`, `BiomeFilter`, and optionally a `would_survive(sapling)` block predicate. Each referenced `*_checked` tree placed feature additionally has `filteredByBlockSurvival(<sapling>)` — [VegetationPlacements.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/placement/VegetationPlacements.java), [TreePlacements.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/placement/TreePlacements.java)

**Per-chunk attempts and selector contents (1.21.10)** — [VegetationPlacements.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/placement/VegetationPlacements.java), [VegetationFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/features/VegetationFeatures.java), biome wiring in [OverworldBiomes.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/biome/OverworldBiomes.java) and [BiomeDefaultFeatures.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/BiomeDefaultFeatures.java)

| placed feature (biome) | attempts / chunk | ordered selector entries (chance) → default | effective share (computed) |
|---|---|---|---|
| `trees_birch_and_oak_leaf_litter` (forest; named `trees_birch_and_oak` in ≤ 1.21.1) | 10 (+1 at 10%) | fallen_birch 0.0025, birch_bees_0002_leaf_litter 0.2, fancy_oak_bees_0002_leaf_litter 0.1, fallen_oak 0.0125 → oak_bees_0002_leaf_litter | birch ≈ 20%, fancy ≈ 8%, oak ≈ 70%, fallen ≈ 1% |
| `trees_birch` (birch forest) | 10 (+1 at 10%), birch-sapling survival | fallen_birch 0.0125 → birch_bees_0002 | birch ≈ 98.75% |
| `birch_tall` (old growth birch forest) | 10 (+1 at 10%) | fallen_super_birch 0.00625, super_birch_bees_0002 0.5, fallen_birch 0.0125 → birch_bees_0002 | super birch ≈ 50%, birch ≈ 49% |
| `trees_flower_forest` | 6 (+1 at 10%) | fallen_birch 0.0025, birch_bees_002 0.2, fancy_oak_bees_002 0.1 → oak_bees_002 | |
| `dark_forest_vegetation` (dark forest) | **16 fixed**, water depth 0, no sapling predicate at this level | huge_brown_mushroom 0.025, huge_red_mushroom 0.05, dark_oak_leaf_litter 0.6666667, fallen_birch 0.0025, birch_leaf_litter 0.2, fallen_oak 0.0125, fancy_oak_leaf_litter 0.1 → oak_leaf_litter | dark oak ≈ 62%, oak ≈ 22%, birch ≈ 6%, mushrooms ≈ 7%, fancy ≈ 2.4% |
| `trees_taiga` (taiga, snowy taiga) | 10 (+1 at 10%) | pine_checked 1/3, fallen_spruce 0.0125 → spruce_checked | pine 33%, spruce ≈ 66% |
| `trees_old_growth_spruce_taiga` | 10 (+1 at 10%) | mega_spruce 1/3, pine 1/3, fallen_spruce 0.0125 → spruce | mega spruce 33%, pine 22%, spruce ≈ 44% |
| `trees_old_growth_pine_taiga` | 10 (+1 at 10%) | mega_spruce 0.025641026, mega_pine 0.30769232, pine 1/3, fallen_spruce 0.0125 → spruce | mega spruce 2.6%, mega pine 30%, pine 22.5%, spruce ≈ 44% |
| `trees_grove` | 10 (+1 at 10%) | pine_on_snow 1/3 → spruce_on_snow | |
| `trees_snowy` (snowy plains) | 0 (+1 at 10%), spruce sapling | fallen_spruce 0.0125 → spruce | |
| `trees_jungle` (jungle) | **50 (+1 at 10%)** | fancy_oak 0.1, jungle_bush 0.5, mega_jungle 1/3, fallen_jungle 0.0125 → jungle_tree | fancy 10%, bush 45%, mega 15%, small jungle ≈ 30% |
| `trees_sparse_jungle` | 2 (+1 at 10%) | fancy_oak 0.1, jungle_bush 0.5, fallen_jungle 0.0125 → jungle_tree | fancy 10%, bush 45%, jungle ≈ 44% |
| `bamboo_vegetation` (bamboo jungle) | 30 (+1 at 10%) | fancy_oak 0.05, jungle_bush 0.15, mega_jungle 0.7 → patch_grass_jungle | mega jungle ≈ 56.5%, bush ≈ 14%, grass ≈ 24% |
| `trees_savanna` (savanna) | 1 (+1 at 10%) | acacia 0.8, fallen_oak 0.0125 → oak | acacia 80%, oak ≈ 20% |
| `trees_windswept_savanna` | 2 (+1 at 10%) | same selector as savanna | |
| `trees_cherry` (cherry grove) | 10 (+1 at 10%), cherry-sapling survival | cherry_bees_005 directly (no selector) | 100% cherry, 5% with a beehive |
| `trees_mangrove` (mangrove swamp) | **25 fixed**, `surface_water_depth_filter max 5` | tall_mangrove 0.85 → mangrove | tall 85%, short 15% |
| `trees_swamp` (swamp) | 2 (+1 at 10%), water depth ≤ 2, oak-sapling survival | swamp_oak directly | |
| `trees_plains` (plains) | 0 (+1 at **5%**), oak survival | fancy_oak_bees_005 1/3, fallen_oak 0.0125 → oak_bees_005 | |
| `trees_meadow` (meadow) | rarity once every 100 chunks | fancy_oak_bees 0.5 → super_birch_bees (both with beehive 1.0) | |
| `trees_windswept_hills` / `_forest` | 0 / 3 (+1 at 10%) | fallen_spruce 0.008325, spruce 0.666, fancy_oak 0.1, fallen_oak 0.0125 → oak | |
| `trees_water` (rivers, oceans) | 0 (+1 at 10%) | fancy_oak 0.1 → oak | |
| `trees_badlands` (wooded badlands) | 5 (+1 at 10%), oak survival | fallen_oak 0.0125 → oak_leaf_litter | |

- **Biome wiring**:
  - `forest(birch, oldGrowth, flower)`: flower → `TREES_FLOWER_FOREST`; birch + old growth → `addTallBirchTrees`; birch → `addBirchTrees`; plain forest → `addOtherBirchTrees` (`trees_birch_and_oak_leaf_litter`).
  - `oldGrowthTaiga(spruce?)` → `TREES_OLD_GROWTH_SPRUCE_TAIGA` / `_PINE_TAIGA`.
  - `darkForest(pale?)` → `PALE_GARDEN_VEGETATION` / `DARK_FOREST_VEGETATION`.
  - `meadowOrCherryGrove(cherry?)` → cherry grove / meadow vegetation.
  - The jungle variants choose bamboo, sparse or normal.
  - Source: [OverworldBiomes.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/data/worldgen/biome/OverworldBiomes.java)
- **1.20.1 / 1.21.1 selectors**, which lack the fallen and leaf-litter entries:
  - `dark_forest_vegetation`: huge_brown_mushroom 0.025, huge_red_mushroom 0.05, dark_oak_checked 0.6666667, birch_checked 0.2, fancy_oak_checked 0.1 → oak_checked.
  - `trees_birch_and_oak`: birch_bees_0002 0.2, fancy_oak_bees_0002 0.1 → oak_bees_0002.
  - `trees_jungle`: fancy_oak_checked 0.1, jungle_bush 0.5, mega_jungle_tree_checked 0.33333334 → jungle_tree.
  - `trees_old_growth_pine_taiga`: mega_spruce 0.025641026, mega_pine 0.30769232, pine 0.33333334 → spruce.
  - The 1.20.1 and 1.21.1 files are identical for dark_forest_vegetation and trees_jungle.
  - Sources: [dark_forest_vegetation 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/dark_forest_vegetation.json), [trees_birch_and_oak 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/trees_birch_and_oak.json), [trees_jungle 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/trees_jungle.json), [trees_old_growth_pine_taiga 1.20.1](https://github.com/misode/mcmeta/blob/1.20.1-data/data/minecraft/worldgen/configured_feature/trees_old_growth_pine_taiga.json)

### Inferences
- The "effective share" column is my own arithmetic from the ordered conditional chances. For example, in jungles mega_jungle = 0.9 × 0.5 × 1/3 = 0.15.
- The attempt counts are upper bounds on trees per chunk. Attempts fail on water, on unsuitable ground (sapling survival), on obstruction (`minimum_size` clearance) and on overlap with earlier trees. So the visible density is lower and is order-dependent in Minecraft, which is the problem the earlier report addressed.
- Density classes useful as a reference scale for a data-driven biome table:
  - sparse: plains 0.05/chunk, meadow 0.01/chunk, snowy plains, rivers 0.1/chunk, savanna ~1.1;
  - wooded: swamp ~2.1, sparse jungle ~2.1, windswept forest ~3.1, flower forest ~6.1;
  - forest: ~10.1 (forest, birch, taiga, old growth, cherry, grove);
  - dense: dark forest 16, mangrove 25, bamboo 30.1, jungle 50.1.
- The dark forest reaches a closed canopy with only 16 attempts because each dark oak covers about 8–10 blocks across (256 / 16 = 16 cells per tree ≈ a 4×4 spacing for crowns of 8×8). Jungle uses 50 attempts because almost half are 5×5 bushes.

### Gaps
- I did not check whether `in_square` spreading uses a uniform 0..15 offset (it does in my knowledge of the code, but the source file was not fetched here).
- Pale garden vegetation and azalea trees (lush caves, via rooted dirt) were out of scope and not detailed.
- No primary source lists in-game measured tree densities per biome; all densities are the configured attempts.
