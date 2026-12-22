# Forest biome layout in climate space and tree species blending

Scope: where forest-type biomes sit in climate space (Minecraft Java 1.18+ multi-noise as the main reference, Veloren as the per-species climate reference), their tree density and species mix, how biome size and borders are handled, how to vary density inside a forest, and real-world sanity ranges. Target engine: Mossholm (`game_worldgen`), nearest climate point per biome on (temperature, humidity, erosion) each in about -1..1, trees on a jittered grid per biome placement (`cell` 4/8/16/32, `spread`, `chance`, `groves` noise, weighted species). The earlier report `reports/Trees as world generation features.md` already covers the pull/merge algorithm, reach rule, leaves and light; these notes do not repeat it.

Version note: the biome table code below was read from the decompiled `OverworldBiomeBuilder` of Java 1.21.10 (extremeheat/extracted_minecraft_data, branch `client1.21.10`); the feature and biome JSON was read from misode/mcmeta branch `data`, whose head commit is "Update data for 26.4.1" (in that version the folder `configured_feature` is named `feature`). The two versions are close but not identical; I did not check the 26.4.1 builder.

## 1. Minecraft Java 1.18+ multi-noise: parameter ranges and the 5x5 tables

### Takeaway
Minecraft never stores a climate point per biome: `OverworldBiomeBuilder` cuts temperature into 5 bands, humidity ("vegetation") into 5 bands, continentalness into 6 zones, erosion into 7 bands and weirdness into 13 slices, and fills every cell of that grid from a handful of 5x5 (temperature x humidity) lookup tables; forests occupy the middle of temperature and the upper half of humidity, savanna/jungle the warm row, desert the hottest row, and swamps/mangroves are selected by erosion (flattest band) rather than humidity.

### Cited Findings

**Selection rule.** Each biome entry is a hyper-box of 7 values (temperature, humidity, continentalness, erosion, depth, weirdness, offset); the fitness of an entry for a sampled point is the sum of squared distances to each interval (zero inside the interval) plus offset², and the smallest fitness wins (searched with an R-tree). Parameters are quantized by 10000 — [Climate.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/biome/Climate.java) (`fitness()`: `square(temperature.distance) + square(humidity.distance) + ... + square(offset)`; `QUANTIZATION_FACTOR = 10000.0F`).

**Band boundaries (exact, from the builder)** — [OverworldBiomeBuilder.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/biome/OverworldBiomeBuilder.java):

| Axis | Index 0 | 1 | 2 | 3 | 4 | 5 | 6 |
|---|---|---|---|---|---|---|---|
| Temperature | -1.0..-0.45 | -0.45..-0.15 | -0.15..0.2 | 0.2..0.55 | 0.55..1.0 | | |
| Humidity (vegetation) | -1.0..-0.35 | -0.35..-0.1 | -0.1..0.1 | 0.1..0.3 | 0.3..1.0 | | |
| Erosion | -1.0..-0.78 | -0.78..-0.375 | -0.375..-0.2225 | -0.2225..0.05 | 0.05..0.45 | 0.45..0.55 | 0.55..1.0 |

Continentalness zones: mushroom fields -1.2..-1.05, deep ocean -1.05..-0.455, ocean -0.455..-0.19, coast -0.19..-0.11, near inland -0.11..0.03, mid inland 0.03..0.3, far inland 0.3..1.0 (inland = -0.11..0.55 in one place). `FROZEN_RANGE` = temperature index 0, `UNFROZEN_RANGE` = indices 1..4 — same source.

Weirdness slices (the "peaks and valleys" folding), from `addInlandBiomes`: mid -1..-0.9333, high -0.9333..-0.7667, peaks -0.7667..-0.5667, high -0.5667..-0.4, mid -0.4..-0.2667, low -0.2667..-0.05, valleys -0.05..0.05, low 0.05..0.2667, mid 0.2667..0.4, high 0.4..0.5667, peaks 0.5667..0.7667, high 0.7667..0.9333, mid 0.9333..1.0. The "variant" tables are used when the weirdness interval's max is >= 0 (`pickMiddleBiome`: `var3.max() < 0 ? MIDDLE_BIOMES : MIDDLE_BIOMES_VARIANT ?? MIDDLE_BIOMES`) — same source.

Surface biomes are added twice, at depth 0.0 and depth 1.0 (`addSurfaceBiome`); cave biomes use depth 0.2..0.9 (lush caves: humidity 0.7..1.0; dripstone: continentalness 0.8..1.0) — same source.

**MIDDLE_BIOMES (rows = temperature index 0..4, columns = humidity index 0..4), quoted:**

```
T0: SNOWY_PLAINS,  SNOWY_PLAINS, SNOWY_PLAINS, SNOWY_TAIGA,   TAIGA
T1: PLAINS,        PLAINS,       FOREST,       TAIGA,         OLD_GROWTH_SPRUCE_TAIGA
T2: FLOWER_FOREST, PLAINS,       FOREST,       BIRCH_FOREST,  DARK_FOREST
T3: SAVANNA,       SAVANNA,      FOREST,       JUNGLE,        JUNGLE
T4: DESERT,        DESERT,       DESERT,       DESERT,        DESERT
```

**MIDDLE_BIOMES_VARIANT (used when weirdness >= 0; null = fall back to the table above), quoted:**

```
T0: ICE_SPIKES,       null, SNOWY_TAIGA, null,                    null
T1: null,             null, null,        null,                    OLD_GROWTH_PINE_TAIGA
T2: SUNFLOWER_PLAINS, null, null,        OLD_GROWTH_BIRCH_FOREST, null
T3: null,             null, PLAINS,      SPARSE_JUNGLE,           BAMBOO_JUNGLE
T4: null,             null, null,        null,                    null
```

**PLATEAU_BIOMES, quoted:**

```
T0: SNOWY_PLAINS,    SNOWY_PLAINS,    SNOWY_PLAINS, SNOWY_TAIGA,     SNOWY_TAIGA
T1: MEADOW,          MEADOW,          FOREST,       TAIGA,           OLD_GROWTH_SPRUCE_TAIGA
T2: MEADOW,          MEADOW,          MEADOW,       MEADOW,          PALE_GARDEN
T3: SAVANNA_PLATEAU, SAVANNA_PLATEAU, FOREST,       FOREST,          JUNGLE
T4: BADLANDS,        BADLANDS,        BADLANDS,     WOODED_BADLANDS, WOODED_BADLANDS
```

**PLATEAU_BIOMES_VARIANT (weirdness >= 0), quoted:**

```
T0: ICE_SPIKES,     null,          null,    null,         null
T1: CHERRY_GROVE,   null,          MEADOW,  MEADOW,       OLD_GROWTH_PINE_TAIGA
T2: CHERRY_GROVE,   CHERRY_GROVE,  FOREST,  BIRCH_FOREST, null
T3: null, null, null, null, null
T4: ERODED_BADLANDS, ERODED_BADLANDS, null, null, null
```

**SHATTERED_BIOMES** (windswept): T0/T1: gravelly hills, gravelly hills, windswept hills, windswept forest, windswept forest; T2: windswept hills x3, windswept forest x2; T3/T4: null — same source.

**Where the plateau table applies.** In the "high" weirdness slice the plateau table is used at mid/far-inland continentalness with erosion index 2, and at far inland with erosion index 3; in the "mid" slice at far inland with erosion 1 or 2. The middle table covers the rest of the low-relief land (erosion 2–4 and 6 in most slices). So cherry grove and meadow are "flat tops of uplands" (low erosion = high relief, inland), never lowland — same source (`addHighSlice`, `addMidSlice`).

**Swamp and mangrove swamp do not come from humidity.** In the mid and low slices and in valleys: `SWAMP` = temperature indices 1..2 (-0.45..0.2), any humidity, continentalness near..far inland, erosion index 6 (0.55..1.0); `MANGROVE_SWAMP` = temperature indices 3..4 (0.2..1.0), same humidity/continentalness/erosion — same source (`addMidSlice`, `addLowSlice`, `addValleys`).

**Windswept savanna**: `maybePickWindsweptSavannaBiome` returns WINDSWEPT_SAVANNA when temperature index > 1, humidity index < 4 and weirdness >= 0 (used at erosion index 5) — same source.

**Summary of target biomes as Minecraft climate cells** (derived by reading the tables above; T/H = band index):

| Biome | Temperature band(s) | Humidity band(s) | Erosion / other |
|---|---|---|---|
| plains | T1 H0–H1, T2 H1, (T3 H2 variant) | dry–mid | middle table |
| forest | T1 H2, T2 H2, T3 H2; plateau T1 H2, T3 H2–H3 | mid (-0.1..0.1) | everywhere |
| flower forest | T2 H0 (weirdness < 0) | driest | middle |
| birch forest | T2 H3; plateau-variant T2 H3 | 0.1..0.3 | |
| old growth birch forest | T2 H3, weirdness >= 0 | | |
| dark forest | T2 H4 (weirdness < 0 in variant=null → always) | 0.3..1.0 | middle; plateau T2 H4 is pale garden |
| taiga | T0 H4, T1 H3 | wet | |
| old growth spruce taiga | T1 H4 | wettest | |
| old growth pine taiga | T1 H4, weirdness >= 0 | | |
| snowy taiga | T0 H3; T0 H2 variant | | frozen |
| savanna | T3 H0–H1 | dry | middle |
| savanna plateau | T3 H0–H1 | dry | plateau |
| jungle | T3 H3–H4 | wet | |
| sparse jungle | T3 H3, weirdness >= 0 | | |
| bamboo jungle | T3 H4, weirdness >= 0 | | |
| cherry grove | T1 H0, T2 H0–H1, weirdness >= 0 | dry–mid | plateau only |
| meadow | T1 H0–H1, T2 H0–H3 (+ T1 H2–H3 variant) | | plateau only |
| swamp | T1–T2 | any | erosion 0.55..1.0, inland |
| mangrove swamp | T3–T4 | any | erosion 0.55..1.0, inland |
| desert | T4 | all | middle |

**Biome "temperature"/"downfall" (colour and precipitation values, not placement)**, from the 26.4.1 biome JSON — [mcmeta biome folder](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/biome): plains 0.8/0.4; forest 0.7/0.8; flower forest 0.7/0.8; birch forest 0.6/0.6; old growth birch 0.6/0.6; dark forest 0.7/0.8; pale garden 0.7/0.8; taiga 0.25/0.8; old growth spruce taiga 0.25/0.8; old growth pine taiga 0.3/0.8; snowy taiga -0.5/0.4; savanna and savanna plateau 2.0/0.0 (no precipitation); jungle 0.95/0.9; sparse jungle 0.95/0.8; bamboo jungle 0.95/0.9; cherry grove 0.5/0.8; mangrove swamp 0.8/0.9; swamp 0.8/0.9; desert 2.0/0.0; meadow 0.5/0.8. The wiki says these "base temperature and downfall values are used when determining the biome color to select from the colormap" and temperature < 0.15 means snow — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome).

**Coverage**: Forest is the most common overworld surface biome at 12.168%, plains 10.212% — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome).

### Inferences
- The band widths are uneven on purpose: the outer bands (-1..-0.45, 0.55..1, humidity -1..-0.35, 0.3..1) are wide and the central ones narrow (humidity -0.1..0.1 is 0.2 wide). Since summed-octave noise concentrates values near 0, narrow central bands and wide tail bands plausibly give the five bands comparable areas. I found no source stating the design intent; treat as inference.
- For Mossholm, a nearest-point classifier reproduces this grid if each biome gets the centre of its cell. Band centres: temperature -0.725, -0.3, 0.025, 0.375, 0.775; humidity -0.675, -0.225, 0.0, 0.2, 0.65. But because Mossholm's noise histogram differs (2 octaves, period 1024), the points should be placed at the quantiles of Mossholm's measured temperature/humidity distribution, not copied from these numbers.
- Minecraft's ordering along humidity at fixed temperature is the transferable structure: at temperate T2: flower forest / plains → forest → birch forest → dark forest; at cool T1: plains → forest → taiga → old growth taiga; at warm T3: savanna → forest → jungle; hottest: desert. Each step up in humidity means denser and/or taller trees.
- Swamps keyed on erosion (flatness) rather than humidity is worth copying: Mossholm already has erosion as an axis, so mangrove swamp = warm + very high erosion (flat lowland), swamp = cool/temperate + very high erosion.

### Gaps
- Exact distribution (histogram) of Minecraft's climate noises, which would justify the band widths numerically: not found.
- Whether 26.x changed `OverworldBiomeBuilder` tables (I read 1.21.10).

## 2. Tree density and species mixes per biome in Minecraft

### Takeaway
Dense forests use about 10 attempts per 16x16 chunk (forest, birch, taiga, old-growth taigas, cherry), dark forest 16, mangrove 25, bamboo jungle 30, jungle 50 (half of them bushes), while open biomes use 1–2 (savanna, sparse jungle, swamp) or near zero (plains 0.05, meadow 0.01); species are chosen per attempt by an ordered "random selector", so the listed chances compound.

### Cited Findings

**Placed features (count per chunk, then `in_square`, water-depth filter, heightmap, biome check)** — [mcmeta placed_feature folder](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/placed_feature) (files named below). Mean counts computed from the weighted lists.

| Biome | Placed feature | Count per chunk (weights) | Mean attempts / chunk | Per 100 blocks² | Extra filters |
|---|---|---|---|---|---|
| forest | `trees_birch_and_oak_leaf_litter` | 10 (w9) / 11 (w1) | 10.1 | 3.95 | max water depth 0 |
| flower forest | `trees_flower_forest` | 6 (w9) / 7 (w1) | 6.1 | 2.38 | |
| birch forest | `trees_birch` | 10/11 | 10.1 | 3.95 | would_survive birch sapling |
| old growth birch | `birch_tall` | 10/11 | 10.1 | 3.95 | |
| dark forest | `dark_forest_vegetation` | 16 | 16 | 6.25 | |
| taiga, snowy taiga | `trees_taiga` | 10/11 | 10.1 | 3.95 | |
| old growth spruce / pine taiga | `trees_old_growth_*_taiga` | 10/11 | 10.1 | 3.95 | |
| savanna, savanna plateau | `trees_savanna` | 1 (w9) / 2 (w1) | 1.1 | 0.43 | |
| jungle | `trees_jungle` | 50 (w9) / 51 (w1) | 50.1 | 19.6 | |
| sparse jungle | `trees_sparse_jungle` | 2 (w9) / 3 (w1) | 2.1 | 0.82 | |
| bamboo jungle | `bamboo_vegetation` | 30 (w9) / 31 (w1) | 30.1 | 11.8 | |
| cherry grove | `trees_cherry` (feature `cherry_bees_005`) | 10/11 | 10.1 | 3.95 | would_survive cherry sapling |
| mangrove swamp | `trees_mangrove` | 25 | 25 | 9.8 | max water depth 5 |
| swamp | `trees_swamp` (`swamp_oak`) | 2 (w9) / 3 (w1) | 2.1 | 0.82 | max water depth 2 |
| plains | `trees_plains` | 0 (w19) / 1 (w1) | 0.05 | 0.02 | would_survive oak sapling |
| meadow | `trees_meadow` | `rarity_filter` chance 100 | 0.01 | 0.004 | |
| snowy plains | `trees_snowy` | 0 (w9) / 1 (w1) | 0.1 | 0.04 | |
| windswept forest | `trees_windswept_forest` | 3 (w9) / 4 (w1) | 3.1 | 1.2 | |

Biome → feature links from the biome JSON feature lists (e.g. forest lists `trees_birch_and_oak_leaf_litter`, jungle `trees_jungle`, mangrove swamp `trees_mangrove`, cherry grove `trees_cherry`, meadow `trees_meadow`) — [mcmeta biome folder](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/biome).

**Species selection semantics.** `RandomSelectorFeature.place` iterates its entries in order and places the first one for which `random.nextFloat() < chance`; otherwise it places the default — [RandomSelectorFeature.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/feature/RandomSelectorFeature.java). So effective shares compound (computed below from the configured features in [mcmeta feature folder](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/feature)).

| Biome | Raw list (in order) | Effective share per attempt |
|---|---|---|
| forest | fallen birch 0.0025, birch 0.2, fancy oak 0.1, fallen oak 0.0125, default oak | oak 70.9%, birch 20.0%, fancy oak 8.0%, fallen logs 1.1% |
| flower forest | fallen birch 0.0025, birch 0.2, fancy oak 0.1, default oak | oak 71.8%, birch 20.0%, fancy oak 8.0% |
| birch forest | fallen birch 0.0125, default birch | birch 98.8%, fallen 1.2% |
| old growth birch | fallen super birch 0.00625, super birch 0.5, fallen birch 0.0125, default birch | tall ("super") birch 49.7%, birch 49.1%, fallen 1.2% |
| dark forest | huge brown mushroom 0.025, huge red mushroom 0.05, dark oak 0.667, fallen birch 0.0025, birch 0.2, fallen oak 0.0125, fancy oak 0.1, default oak | dark oak 61.8%, oak 21.9%, birch 6.2%, huge mushrooms 7.4%, fancy oak 2.4% |
| taiga / snowy taiga | pine 1/3, fallen spruce 0.0125, default spruce | spruce 65.8%, pine 33.3% |
| old growth spruce taiga | mega spruce 1/3, pine 1/3, fallen spruce 0.0125, default spruce | spruce 43.9%, mega spruce 33.3%, pine 22.2% |
| old growth pine taiga | mega spruce 0.0256, mega pine 0.3077, pine 1/3, fallen spruce 0.0125, default spruce | spruce 44.4%, mega pine 30.0%, pine 22.5%, mega spruce 2.6% |
| savanna | acacia 0.8, fallen oak 0.0125, default oak | acacia 80.0%, oak 19.7% |
| jungle | fancy oak 0.1, jungle bush 0.5, mega jungle 1/3, fallen jungle 0.0125, default jungle tree | jungle bush 45.0%, jungle tree 29.6%, mega jungle 15.0%, fancy oak 10.0% |
| sparse jungle | fancy oak 0.1, jungle bush 0.5, fallen 0.0125, default jungle tree | jungle bush 45.0%, jungle tree 44.4%, fancy oak 10.0% (no mega) |
| bamboo jungle | fancy oak 0.05, jungle bush 0.15, mega jungle 0.7, default jungle grass patch | mega jungle 56.5%, jungle bush 14.2%, fancy oak 5.0%, grass 24.2% |
| plains | fancy oak 1/3, fallen oak 0.0125, default oak | oak 65.8%, fancy oak 33.3% |
| meadow | fancy oak 0.5, default super birch | 50/50 |
| mangrove swamp | tall mangrove 0.85, default mangrove | tall 85%, normal 15% |
| swamp | single `swamp_oak` (blob radius 3, trunk 5–8, vines 0.25) | 100% |
| cherry grove | single `cherry_bees_005` (cherry trunk placer base height 7, 1–3 branches of length 2–4; cherry foliage radius 4, height 5) | 100% |
| windswept forest | fallen spruce 0.0083, spruce 0.666, fancy oak 0.1, fallen oak 0.0125, default oak | spruce 66.0%, oak 29.4%, fancy oak 3.3% |

The brief's example mix "forest: birch 20% / fancy oak 10% / oak" is the raw list; the effective shares are birch 20%, fancy oak 8%, oak 71% — computed from [trees_birch_and_oak_leaf_litter.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/trees_birch_and_oak_leaf_litter.json) with the selector rule above.

Big 2x2-trunk trees (dark oak, mega spruce/pine, mega jungle) are reserved for specific biomes; ordinary oak, birch, spruce and jungle trees have 1x1 trunks; mega variants reach up to about 31 blocks — [minecraft.wiki: Tree](https://minecraft.wiki/w/Tree) (as quoted in the earlier Mossholm report).

### Inferences
- Attempts are not trees: an attempt fails when the sapling would not survive, the spot is under water or the trunk lacks room, so realized density is below the counts (no source quantifies the failure rate).
- Converting to Mossholm's grid: expected trees per block² = `chance / cell²`. Minecraft forest (0.0395/block²) needs `cell 4, chance ≈ 0.6` (cell 8 tops out at 1/64 = 0.0156, about 40% of vanilla forest density). Jungle (0.196/block²) cannot be reached by one tree per 4x4 cell (max 0.0625): its 45% bushes would have to be a separate, denser placement (or a ground-cover plant pass). Savanna (0.0043) ≈ `cell 16, chance 1.0` or `cell 8, chance 0.28`; sparse jungle ≈ `cell 8, chance 0.5`; swamp ≈ `cell 8, chance 0.5`; dark forest (0.0625) = `cell 4, chance 1.0`; plains (0.0002) ≈ `cell 32, chance 0.2`.
- Minecraft's look of "closed canopy" in dark forest comes from 2x2 dark oaks with wide crowns at one attempt per 16 blocks², not from more trees than the jungle.

### Gaps
- Realized trees per chunk (after placement failures) per biome: not found.

## 3. Biome size and transitions; how other games blend vegetation

### Takeaway
Minecraft makes biomes large by sampling very low-frequency climate noise (temperature's lowest octave has a 4096-block wavelength, humidity 1024) and blends only cosmetics (grass/foliage colour, fog) at borders; decoration uses a hard biome check per feature position. Veloren, by contrast, has no hard border for trees at all: each species has a temperature/humidity/near-water suitability curve, and the species of each tree candidate is drawn from a lottery weighted by those curves times a 48-block cluster noise per species, so mixed forests and gradual transitions emerge on their own.

### Cited Findings

**Minecraft climate noise scale.** Temperature: `base_octave -10`, 6 octaves with amplitudes [1.5, 0, 1.0, 0, 0, 0]; vegetation: `base_octave -8`, amplitudes [1, 1, 0, 0, 0, 0]; continentalness -9 (9 octaves); erosion -9 (5); ridge (weirdness) -7 (6). Large Biomes variants: temperature_large -12, vegetation_large -10 — [mcmeta noise folder](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/noise). The router samples these with `xz_scale 0.25` and a domain shift (`shift_x`/`shift_z` from the `offset` noise) — [overworld/temperature.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/temperature.json). `Noise.compute` evaluates at `blockX * xzScale`, and the climate sampler converts quart coordinates to block coordinates before sampling — [DensityFunctions.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/levelgen/DensityFunctions.java), [Climate.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/biome/Climate.java) (`QuartPos.toBlock`).
- Arithmetic from those values (my computation): octave frequency 2^-10 at block×0.25 gives a 4096-block wavelength for temperature's main octave and 1024 for its second non-zero octave; vegetation 1024 and 512 blocks; Large Biomes is 4× larger.

**Biome resolution and jitter.** Biomes are stored per quart (4x4x4 blocks): `BiomeManager` has `ZOOM_BITS = 2`, `ZOOM = 4`, and chooses among the 8 surrounding quart samples by a seeded "fiddled distance" (a jittered Voronoi lookup), which roughens borders at block scale — [BiomeManager.java](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.10/client/net/minecraft/world/level/biome/BiomeManager.java).

**Size history.** 1.18 snapshot 21w40a "Increased biome sizes to better match pre-1.18 sizes"; 13w36a separated biomes by temperature so that "Biomes avoid getting placed next to a biome that is too different from itself, temperature-wise" — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome).

**Minecraft blends only visuals.** Grass/foliage/water colour "is affected by the biome of the surrounding blocks at the same Y-level" and the game "calculates their average value", radius set by the "biome blend" option; sky and fog use a "Gaussian blur from colors of the biomes at each block in the range of 5×5×5" — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome). Tree placed features end with a `minecraft:biome` placement filter (the feature only places if the biome at the attempt position lists it) — [mcmeta placed_feature](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/placed_feature), so tree species change abruptly at a biome edge.

**Veloren per-species climate envelopes** — [veloren world/src/all.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/all.rs):

| ForestKind | humid_range | temp_range | ideal_proclivity | near water |
|---|---|---|---|---|
| Palm | 0.25..1.4 | 0.4..1.6 | 0.4 | 0.35..1.8 |
| Acacia | 0.05..0.55 | 0.3..1.6 | 0.6 | |
| Baobab | 0.2..0.6 | 0.4..0.9 | 0.2 | |
| Oak | 0.35..1.5 | -0.35..0.45 | 1.0 | |
| Chestnut | 0.35..1.5 | -0.35..0.45 | 0.3 | |
| Cedar | 0.275..1.45 | -0.65..0.15 | 0.3 | |
| Pine | 0.2..1.4 | -0.85..-0.2 | 1.0 | |
| Redwood | 0.6..1.0 | -0.5..-0.3 | 2.5 | |
| Frostpine | 0.2..1.4 | -1.8..-0.8 | 1.0 | |
| Birch | 0.0..0.6 | -0.7..0.25 | 0.65 | |
| Mangrove | 0.5..1.3 | 0.35..1.6 | 2.0 | |
| Swamp | 0.5..1.1 | -0.6..0.8 | 1.0 | 0.5..1.8 |
| Dead | 0.0..1.5 | -1.5..1.0 | 0.01 | |
| Mapletree | 0.65..1.25 | -0.15..0.25 | 0.65 | |
| Cherry | 0.45..0.75 | -0.10..0.15 | 12.0 | |
| AutumnTree | 0.25..0.65 | -0.45..0.05 | 125.0 | |

- Suitability: `proclivity = ideal_proclivity × close(humid, humid_range) × close(temp, temp_range) × close(near_water, range)?`, where `close(x, range) = (1 − clamp((x − mean)/half_width, −1, 1)²)²` — a smooth bump, 1 at the centre, 0 at the range edges — [all.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/all.rs), [util/math.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/util/math.rs).
- Lottery per candidate: for every ForestKind, weight = `proclivity(env) × nz`, where `nz = (FastNoise2d(i·37)(wpos / 48) + 1)/2` (`CLUSTER_SIZE = 48.0`), plus a `None` entry of weight 0.001; the candidate's species is `lottery.choose_seeded(seed)` — [sim/mod.rs `make_forest_lottery`](https://gitlab.com/veloren/veloren/-/blob/master/world/src/sim/mod.rs).
- Tree candidates come from `StructureGen2d::new(seed, 24, 10)` (cell 24, spread 10); a candidate is rejected under water, within 8 blocks of water, within 12 of a path, over a tunnel, or when `((seed·13) & 0xFF)/256 > col.tree_density` — [layer/tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs), [sim/mod.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/sim/mod.rs).
- Density is a separate continuous field: a 1024-block-scale `tree_nz` noise lerped to −1.5..2.5 and clamped, multiplied by `(humidity − 0.15).max(0)·1.15 / temp.max(0.75)` and by `0.25 + flux·0.05`, capped at 1 ("Tree density increases exponentially with humidity ... but is ultimately limited by available sunlight") — [sim/mod.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/sim/mod.rs).
- Density also shapes trees: `crowding = col.tree_density` is passed to oak and chestnut configs, where `straightness = 0.3 + crowding·0.3` (oak) — denser stands grow straighter trees — [layer/tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs).

**Vintage Story.** The wiki describes regions forming "from temperature, rocks, tree density, and water density rather than discrete biomes" and greener areas indicating more rainfall; trees have "varying densities across the landscape" — [Vintage Story wiki: World generation](https://wiki.vintagestory.at/World_Generation). Tree generators in `worldgen/treengenproperties.json` carry `MinTemp/MaxTemp`, `MinRain/MaxRain`, `MinForest/MaxForest` and a `Weight` per entry (seen in mod error logs and patches; forest values on a 0–255 scale, e.g. a larch entry 230–255) — reported via search results on [mods.vintagestory.at](https://mods.vintagestory.at/show/mod/45264) and [Modding: Simple Worldgen](https://wiki.vintagestory.at/index.php/Modding:Content_Tutorial_Simple_Worldgen) (same Min/Max criteria for block patches). I could not read the vanilla file or the generator source (the open `vssurvivalmod` repository contains only `TreeGenTool.cs` under the vegetation folder).

### Inferences
- Two families exist: (a) biome-first (Minecraft): the biome owns a fixed species list and density, borders are abrupt for trees, softened only by colour blending and by table design keeping neighbours similar; (b) climate-first (Veloren, Vintage Story): species and density are functions of continuous climate, "biomes" are emergent. Mossholm's nearest-point biomes plus per-biome placements are family (a); adding per-species climate weights inside a placement moves it toward (b) without giving up named biomes.
- Veloren's 48-block per-species cluster noise is what creates monospecific patches inside a mixed forest (stands of birch within oak); it is cheap (one 2D noise per species per candidate).

### Gaps
- Valheim, No Man's Sky, Terraria-likes: I found no primary sources on their vegetation blending within the call budget; not covered.
- Vintage Story's exact climate-to-tree rules and value scales: closed or unread source.

## 4. Forest density patterns: groves, clearings, spacing

### Takeaway
Jittered grids are cheap and order-independent but always trade clumps against regularity (no jitter value gives both isotropy and no outliers); Poisson-disc gives the best spacing but needs sequential or tiled generation. Player studies find clustered layouts look most realistic from above while random/medium density plays best first-person; real forests run from clumped open savanna to closed canopy, so density must vary inside a biome (groves and clearings) and big trees need their own coarser grid.

### Cited Findings
- Red Blob Games measured jittered grids: isotropic angles need `jitter ≥ 0.9` of the cell, avoiding too-close pairs and big gaps needs `jitter ≤ 0.6`; "There's no jitter value that gives me an even distribution of angles while avoiding distance outliers"; Poisson-disc avoids both clumps and gaps, default `tries` 30 (5 is 2–4× faster), default slack max = 2×min — [Red Blob Games: Jittered grid vs Poisson disc](https://redblobgames.com/x/1830-jittered-grid).
- Williams, Ritsos and Headleand (2020) compared naive uniform random, a plant-competition propagation model and clustering with 86 and 71 respondents: clustering was rated most realistic in 2D aerial views, naive random most playable; medium density was strongest (e.g. 46 "most playable" votes for medium 2D aerial vs 2 "least"); propagation was rated least believable in 3D aerial (χ²(2) = 14.73, p < 0.005); from first person, naive random at medium/high density was rated most realistic and playable — [Williams et al., Computers 9(1):20](https://www.mdpi.com/2073-431X/9/1/20). (The paper's conclusion praising propagation is not clearly supported by its own tables.)
- Veloren uses cell 24 with spread 10 for all trees and gets density variation from a keep probability field rather than from the grid — [sim/mod.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/sim/mod.rs), [layer/tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs).
- Real taiga has two structures: southern closed-canopy forest with closely spaced trees and mossy ground, and northern lichen woodland with widely spaced, often stunted trees — [Wikipedia: Taiga](https://en.wikipedia.org/wiki/Taiga).
- Savanna tree cover is defined with lower limits 5–10% and upper limits 25–80%; woodland and savanna mostly 25–60% cover — [Wikipedia: Savanna](https://en.wikipedia.org/wiki/Savanna).

### Inferences
- With Mossholm's `spread` semantics (anchor offset `cell/2 − spread` to `cell/2 + spread − 1`), the minimum anchor distance between neighbouring cells is `cell − 2·spread + 1` per axis, and the jitter fraction is about `2·spread / cell`. Red Blob's ≤ 0.6 bound suggests `spread ≈ 0.3·cell` (cell 8 → spread 2–3; cell 16 → spread 5; cell 4 → spread 1) to avoid touching trunks; the shipped plains placement (cell 8, spread 3, fraction 0.75) slightly favours natural-looking angles over spacing.
- Big trees: a 2x2 trunk with a crown radius 4–5 needs at least ~6–8 blocks between trunks to keep crowns readable; put them on their own placement with `cell 16` (spread ≤ 5) and let small trees use `cell 4` or `8`. Since the merge is commutative (log > leaves > air), overlapping crowns are safe, only readability suffers.
- Clearings and groves: Mossholm's `groves` (noise with low/high ramp) is the equivalent of Veloren's density field. For forests use a lower-frequency, inverted use: high base chance and noise only to cut clearings (e.g. period 96–160, ramp so 15–25% of the area drops below half density); for savanna use the noise to make clumps (Williams et al.'s clustering reads as most realistic from above).
- Poisson-disc is not needed: the commutative merge and pure-function requirement favour the grid, and the grid's clumps can be read as natural.

### Gaps
- No measured comparison of tree spacing in shipped voxel games beyond Minecraft's counts and Veloren's grid.

## 5. Real-world ecology as sanity reference

### Takeaway
The Whittaker scheme orders biomes by mean annual temperature and precipitation; mapped onto a game's two axes it puts taiga cold and moderately wet, temperate deciduous forest mild and wet, savanna warm with seasonal moderate rain, rainforest hot and very wet, and mangroves on warm, flat, tidal coasts. Minecraft's tables agree with this ordering except that its taiga sits at high humidity (real taiga precipitation is modest but evaporation is low).

### Cited Findings
- The Whittaker diagram plots biomes by "mean annual temperature (MAT) along one axis and mean annual precipitation (MAP) along the other"; it does not separate climates defined by seasonality (e.g. Mediterranean) — [Stocker et al., Land Ecosystems, ch. 2 Biogeography](https://geco-bern.github.io/les/biogeography.html). Several variants of the diagram exist with different boundaries — [Marietta College biome page](https://academic.marietta.edu/departments/biology/biomes/biome_main.htm) (via search snippet).
- Taiga: about 50°N–70°N; annual mean −5 to 5 °C (to −10 °C in eastern Siberia); precipitation generally 200–750 mm, up to 1,000 mm; dominated by spruce, fir, pine, larch with birch and aspen; tree growth fails where the warmest month averages 10 °C or less (forest–tundra ecotone) — [Wikipedia: Taiga](https://en.wikipedia.org/wiki/Taiga).
- Temperate deciduous forest: about 750–1,500 mm precipitation spread through the year, average annual temperature around 10 °C; oaks, beech, maples, ash, basswood, hickory, chestnut, elm; some pines in the northern part — [Wikipedia: Temperate deciduous forest](https://en.wikipedia.org/wiki/Temperate_deciduous_forest). Temperate forests occupy regions with 5–20 °C and >1,000 mm — [EBSCO Research Starters: Biomes](https://www.ebsco.com/research-starters/earth-and-atmospheric-sciences/biomes-definitions-and-determinants) (search snippet).
- Savanna: 500–1,270 mm per year with rain concentrated in 6–8 months then drought; warm to hot; acacias, Combretum, baobabs; tree cover lower limit 5–10%, upper 25–80%; "the dominant biome (forest, savanna or grassland) can not be predicted only by the climate" (fire history), multiple stable states possible — [Wikipedia: Savanna](https://en.wikipedia.org/wiki/Savanna).
- Tropical rainforest: at least 1,680 mm, typically 1,750–3,000 mm; every month's mean above 18 °C; all months ≥ 60 mm; within about 10° of the equator; emergents 45–55 m (up to 70–80), canopy 30–45 m, understory plants seldom above 3 m — [Wikipedia: Tropical rainforest](https://en.wikipedia.org/wiki/Tropical_rainforest). Another source gives 2,500–4,500 mm and 20–30 °C — [EBSCO Research Starters](https://www.ebsco.com/research-starters/earth-and-atmospheric-sciences/biomes-definitions-and-determinants) (search snippet).
- Mangroves: generally limited by winter sea-surface isotherms around 20 °C (Duke et al. 1998), with measured winter SST at range limits from 22 °C (southern Japan) down to 12.5 °C (eastern Australia); in humid regions they persist at winter air temperatures below 8 °C, at arid limits only above 20 °C; frost events cause mass mortality (Florida 1977–1989) — [Quisthoudt et al. 2012, Trees](https://link.springer.com/article/10.1007/s00468-012-0760-1), [USGS: climatic controls on mangrove distribution](https://www.usgs.gov/publications/climatic-controls-global-distribution-abundance-and-species-richness-mangrove-forests).

### Inferences
- Mapping to Mossholm's (temperature, humidity) in −1..1, with humidity read as "effective moisture": taiga T −0.7..−0.25 at H ≥ 0 (closed) and H < 0 (open lichen woodland → sparse); temperate deciduous (forest, birch, dark forest) T −0.2..0.3 with H rising from 0 to 1; cherry grove a mild, moderately humid upland (T −0.1..0.2, H 0.0..0.4, low erosion = relief), matching both Minecraft's plateau placement and Veloren's Cherry envelope (temp −0.10..0.15, humid 0.45..0.75); savanna T ≥ 0.35, H −0.6..−0.1 (seasonal rain, between desert and jungle); jungle T ≥ 0.45, H ≥ 0.35; mangrove T ≥ 0.4, any H ≥ 0, flattest erosion and next to sea level (Mossholm needs a "near water/coast" test, like Veloren's `near_water_range`).
- The real savanna–forest–grassland ambiguity (fire, multiple stable states) justifies a noise term that flips savanna patches between open grass and clumped woodland independent of climate.

### Gaps
- A numeric Whittaker table from a primary textbook (Ricklefs, Whittaker 1975) could not be extracted (the diagram is an image in the sources read).

### Inferences: proposed Mossholm biome table and engine additions (synthesis of all sections; proposals, not findings)

#### Proposed biome table (climate points; to be re-placed at measured quantiles of Mossholm's noises)

Climate points use Minecraft band centres as the starting point (T: −0.725, −0.3, 0.025, 0.375, 0.775; H: −0.675, −0.225, 0, 0.2, 0.65); erosion 0.2 = ordinary lowland, −0.5 = mountains (shipped), ~0.7 = flattest (swamps), −0.3 = upland plateau.

| Biome | T | H | E | Placements (cell, spread, chance) | Species mix (weights) | Notes |
|---|---|---|---|---|---|---|
| plains (shipped) | 0.0 | 0.1 → move to −0.225 | 0.2 | cell 8 sp 3 ch 0.6 × groves (shipped); MC is far sparser | oak 2, fancy/large oak 1 | MC plains: 0.05 attempts/chunk |
| forest | −0.1 | 0.0 | 0.2 | cell 4 sp 1 ch 0.55; clearings noise | oak 70, birch 20, large oak 8 | MC 10.1/chunk |
| birch forest | 0.025 | 0.2 | 0.2 | cell 4 sp 1 ch 0.55 | birch 99 (+ tall birch variant later) | |
| dark forest | 0.025 | 0.65 | 0.2 | big: cell 8 sp 2 ch 0.8 (2x2 dark oak); small: cell 4 ch 0.35 | dark oak 62, oak 22, birch 6, huge mushroom 7 | closed canopy, darkest floor |
| taiga | −0.4 | 0.3 | 0.2 | cell 4 sp 1 ch 0.55 | spruce 66, pine 33 | open lichen variant at lower H |
| old-growth taiga (later) | −0.3 | 0.65 | 0.2 | big cell 8–16 + small cell 4 | spruce 44, mega spruce 33, pine 22 | 2x2 trunks |
| snowy taiga | −0.725 | 0.3 | 0.2 | cell 8 sp 2 ch 0.6 | spruce 66, pine 33 | |
| savanna | 0.45 | −0.4 | 0.2 | cell 16 sp 5 ch 0.9 × clump noise | acacia 80, oak 20 | MC 1.1/chunk |
| jungle | 0.55 | 0.65 | 0.2 | trees cell 4 sp 1 ch 0.5; bushes separate cell 4 ch 0.7; giants cell 16 | jungle tree 30, giant 15, large oak 10; bushes 45 | MC 50/chunk incl. bushes |
| cherry grove | 0.0 | 0.0..0.3 | −0.3 | cell 8 sp 2 ch 0.7 | cherry 100 | upland flats only |
| mangrove swamp | 0.6 | 0.4 | 0.75 | cell 4 sp 1 ch 0.6, water depth ≤ 5 | tall mangrove 85, mangrove 15 | needs a near-sea-level / coast test |
| (swamp, later) | −0.1 | 0.4 | 0.75 | cell 8 sp 2 ch 0.5, water ≤ 2 | swamp oak | |
| desert (shipped) | 0.45 → 0.775 | −0.4 | 0.2 | none | — | move hotter so savanna fits between |

#### Features worth adding to the engine model
1. **Species weights as functions of climate** (Veloren `close()` bump): optional `temperature`/`humidity` ranges per species entry in a placement; weight = base × close(T) × close(H). Gives ecotones (oak fading into spruce toward the cold side of a forest) without new biomes. Pure function of column climate, so it respects the pull model.
2. **Per-species cluster noise** (Veloren `CLUSTER_SIZE = 48`): multiply each species weight by `(noise_i(pos/48)+1)/2` for monospecific stands inside mixed forests.
3. **Density as a function of climate**: `chance × f(humidity)` (Veloren: grows with humidity above 0.15, damped by heat), so forest edges thin out toward drier neighbours instead of stopping at the border.
4. **Border blending for trees**: Mossholm picks the nearest climate point; the margin `d2 − d1` between the nearest and second-nearest biome is a cheap border-distance proxy. Inside a band (e.g. margin < 0.05), draw each tree candidate's placement from the neighbour biome with probability falling from 0.5 to 0 across the band, or dither the climate sample per candidate (the per-block analogue of Minecraft's `BiomeManager` fiddle). Surface blocks keep the hard border; trees and plants interleave.
5. **Several placements per biome with different cells**: big trees (2x2) on cell 16, ordinary on cell 4–8, bushes on cell 4; already expressible if a biome may list several placements.
6. **Crowding feedback on shape**: pass local density to the shape (Veloren: straighter oaks in dense stands); e.g. taller trunks and narrower crowns where `chance × groves` is high.
7. **Biome size**: Mossholm's temperature and humidity both use period 1024 with 2 octaves; Minecraft's temperature main octave is 4096 blocks and humidity 1024/512. Consider temperature period 2048–4096 (keeps cold/warm zones large and avoids taiga touching jungle) and humidity 1024, plus Minecraft's rule of thumb that only neighbours in the table touch (no temperature jumps of more than one band).
