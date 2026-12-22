# F1a: climate census of the shipped generator (2026-12-21)

Step F1a of `docs/specs/forests.md`. Measured with the new `worldmap --climate N` (each column's
2D noises only, `WorldGenerator::estimate`), on the shipped `worldgen.ron` (version 6: two
octaves at period 1024 for temperature and humidity), 1024 × 1024 columns 16 blocks apart
(16,384 blocks across) around the origin.

## Seed 42

```
climate census: 1024 x 1024 columns 16 blocks apart around (0, 0) (16384 blocks across), sea level 0
land 608232 of 1048576 columns (58.0%)

value            over      p1     p5    p10    p25    p50    p75    p90    p95    p99
temperature      land  -0.802 -0.652 -0.539 -0.307  0.005  0.309  0.538  0.653  0.801
temperature      all   -0.802 -0.657 -0.547 -0.315  0.001  0.313  0.545  0.660  0.812
humidity         land  -0.802 -0.658 -0.544 -0.310  0.003  0.311  0.554  0.668  0.808
humidity         all   -0.808 -0.662 -0.549 -0.315  0.002  0.314  0.553  0.665  0.808
erosion          land  -0.716 -0.562 -0.456 -0.245  0.017  0.279  0.480  0.578  0.725
erosion          all   -0.724 -0.575 -0.474 -0.269 -0.000  0.271  0.477  0.577  0.723
continentalness  land  -0.217 -0.101 -0.055  0.049  0.217  0.401  0.557  0.638  0.768
continentalness  all   -0.727 -0.582 -0.478 -0.266  0.006  0.269  0.474  0.576  0.731

biome                                    share of land
core:plains                                50.0%
core:mountains                             29.3%
core:desert                                20.6%

biomes that touch                                          share of neighbour pairs
core:mountains / core:plains                                 4.583%
core:desert / core:plains                                    1.527%
core:desert / core:mountains                                 1.076%
```

Seed 7 gives the same quantiles within 0.01 on every value (land 57.7 %).

## What it says for the biome table

- **The climate values are nearly uniform over about -0.8 to 0.8** (p10 about ±0.54, p25 about
  ±0.31, median 0), on land as on the whole map: the two octaves do not pile values around 0
  as much as the report feared. Minecraft's temperature band edges (-0.45, -0.15, 0.2, 0.55)
  fall here near the quantiles p16, p38, p66 and p91, and its humidity edges (-0.35, -0.1, 0.1,
  0.3) near p22, p42, p58 and p74: Minecraft-like points give each band a share of land close
  to what the numbers suggest, so the report's table can be used as written, then tuned on the
  map.
- **Erosion** is narrower (p10 -0.46, p90 0.48): the report's upland point -0.25 is about p25,
  and "the flattest ground" 0.7 is about p98 (2 % of the land): a biome placed there would
  be rare. Mangroves wait anyway.
- **Land is 58 %** of the map; continentalness above about -0.1 is land.
- **Biome scale**: with three biomes, plains and mountains share 4.6 % of neighbour pairs
  16 blocks apart, a border every few hundred blocks. With eleven nearest points the regions
  shrink; the temperature period (1024) gives about 1 km between the cold and the hot side.
  Whether taiga touches jungle is to be read from this census again once F3 and F4 add them
  (the `biomes that touch` table): the period is raised only if it does.
