# Minecraft vanilla overworld generation: the actual numbers (data pack files)

**Version read:** Java Edition **26.3** (latest stable release; mcmeta tag `26.3-data-json`, commit `5f31293`, dated 2026-09-15). 26.4 is still at `26.4-rc-2` on the `data-json` branch, so it was not used. For comparison with the many 1.18–1.21 writeups I also read **1.21.11** (tag `1.21.11-data-json`, 2025-12-09).
**Primary source:** the vanilla data pack as mirrored by misode/mcmeta: `https://github.com/misode/mcmeta/tree/26.3-data-json/data/minecraft/worldgen/` (paths below are relative to that). Raw file URL pattern: `https://raw.githubusercontent.com/misode/mcmeta/26.3-data-json/data/minecraft/worldgen/<path>`.
**Code constants:** the "Constant Field Values" page of the NeoForge 1.21.x javadoc mirror, which uses Mojang names: [constant-values.html](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html). These are 1.21.x values, not 26.3.

Notation: C = continentalness (`overworld/continents`), E = erosion, W = weirdness (`overworld/ridges`), PV = peaks-and-valleys (`overworld/ridges_folded`), T = temperature, H = humidity (`vegetation`).

## Q1. Noise definitions (octaves, amplitudes) and feature scales in blocks

### Takeaway
All climate noises are sampled with `xz_scale = 0.25`, so the per-block frequency of octave *i* is `2^(base_octave+i) / 4`. That makes continentalness and erosion a **2048-block** lowest-octave lattice, temperature 4096, humidity 1024 and weirdness 512. These are 2 to 4 times larger than our 1/1024 and 1/512 settings (see Inferences). Starting with 26.3 the noise JSON format changed: `firstOctave`/`amplitudes` became `base_octave`/`amplitude_modifiers`, `base_amplitude`/`octave_count`/`normalize` were added, and noise is now evaluated as single-precision fBm. The octave patterns did not change.

### Cited findings
- **26.3 format change.** "Noises now define a fractal Brownian motion (fBm) configuration", with approximate normal-distributed output. `amplitudes` became `amplitude_modifiers` and `firstOctave` became `base_octave`. `base_amplitude`, `normalize` and `octave_count` were added. `normalize` defaults to `true`, in which case "`base_amplitude` is the expected output amplitude" (`false` means first-octave amplitude; `"legacy"` keeps the old behaviour). Since 26.3 snapshot 7, noise uses single precision. — [minecraft.wiki: Noise](https://minecraft.wiki/w/Noise)
- **Old vs new files.** 1.21.11 `noise/continentalness.json` = `{"firstOctave":-9,"amplitudes":[1,1,2,2,2,1,1,1,1]}`. 26.3 = `{"base_octave":-9,"octave_count":9,"amplitude_modifiers":[1,1,2,2,2,1,1,1,1],"base_amplitude":0.8880832896205223}`. The same correspondence holds for every noise I checked: erosion, ridge, temperature, vegetation, offset, jagged, cave_cheese, aquifer_barrier. — [26.3 noise/](https://github.com/misode/mcmeta/tree/26.3-data-json/data/minecraft/worldgen/noise), [1.21.11 noise/](https://github.com/misode/mcmeta/tree/1.21.11-data-json/data/minecraft/worldgen/noise)
- **Legacy NormalNoise constants (1.21.x).** `INPUT_FACTOR = 1.0181268882175227` (the second Perlin is sampled at x·1.018…). `TARGET_DEVIATION = 1/3`. `PerlinNoise.ROUND_OFF = 33554432`. — [javadoc constants](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)
- **Climate density functions (26.3).** `overworld/continents`, `erosion` and `ridges` are each `cache(noise(..., xz_scale 0.25, y_scale 0, shift_x: minecraft:shift_x, shift_z: minecraft:shift_z))`. `overworld/temperature` and `vegetation` are the same noise, uncached. — `density_function/overworld/*.json`
- **Domain warp.** `shift_x` = `cache(shift_a(noise minecraft:offset))` and `shift_z` = `cache(shift_b(offset))`. `shift_a` "samples a noise at (x/4, 0, z/4), then multiplies it by 4". The `offset` noise is `base_octave -3`, 4 octaves, modifiers `[1,1,1,0]`. — `density_function/shift_x.json`, [minecraft.wiki: Density function](https://minecraft.wiki/w/Density_function)

**Noise table (26.3 `noise/*.json` plus the `xz_scale`/`y_scale` used where it is sampled).** Lattice = 1/frequency of the **lowest** octave, in blocks. Octaves with modifier 0 are listed as "off".

| Noise | base_octave | octaves / modifiers | base_amplitude | sampled at xz / y | lowest-octave lattice (blocks) | active octaves → lattice |
|---|---|---|---|---|---|---|
| continentalness | −9 | 9: [1,1,2,2,2,1,1,1,1] | 0.88808 | 0.25 / 0 | **2048** | 2048, 1024, 512×2, 256×2, 128×2, 64, 32, 16 |
| continentalness_large | −11 | same | same | 0.25 / 0 | 8192 | (×4) |
| erosion | −9 | 5: [1,1,0,1,1] | 1.06318 | 0.25 / 0 | **2048** | 2048, 1024, (512 off), 256, 128 |
| erosion_large | −11 | same | | | 8192 | |
| ridge (weirdness) | −7 | 6: [1,2,1,0,0,0] | 0.91472 | 0.25 / 0 | **512** | 512, 256×2, 128 |
| temperature | −10 | 6: [1.5,0,1,0,0,0] | 1.24530 | 0.25 / 0 | **4096** | 4096×1.5, (2048 off), 1024 |
| temperature_large | −12 | same | | | 16384 | |
| vegetation (humidity) | −8 | 6: [1,1,0,0,0,0] | 0.94947 | 0.25 / 0 | **1024** | 1024, 512 |
| vegetation_large | −10 | | | | 4096 | |
| offset (warp) | −3 | 4: [1,1,1,0] | 0.93817 | via shift_a: x/4 | 32 | 32, 16, 8 |
| jagged | −16 | 16: all 1 | 1.03831 | **1500** / 0 | 43.7 | 43.7 down to ~0.0013 (sub-block, inferred aliasing) |
| cave_cheese | −8 | 9: [0.5,1,2,1,2,1,0,2,0] | 0.83613 | 1 / 0.6667 | 256 (y: 384) | |
| cave_layer | −8 | 1 | 0.95539 | 1 / **8** | 256 (y: 32) | |
| cave_entrance | −7 | 3: [0.4,0.5,1] | 0.85006 | 0.75 / 0.5 | 170.7 (y: 256) | |
| spaghetti_3d_1 / _2 | −7 | 1 | 0.95539 | 0.5…1.333 (selected by rarity) | 96…256 | |
| spaghetti_3d_rarity | −11 | 1 | | 2 / 1 | 1024 (y: 2048) | |
| spaghetti_3d_thickness | −8 | 1 | | 1 / 1 | 256 | |
| spaghetti_2d | −7 | 1 | | 0.333…2 (by modulator) | 64…384 | |
| spaghetti_2d_modulator | −11 | 1 | | 2 / 1 | 1024 | |
| spaghetti_2d_thickness | −11 | 1 | | 2 / 1 | 1024 | |
| spaghetti_2d_elevation | −8 | 1 | | 1 / 0 | 256 | |
| spaghetti_roughness / _modulator | −5 / −8 | 1 | | 1 / 1 | 32 / 256 | |
| noodle / noodle_thickness | −8 | 1 | | 1 / 1 | 256 | |
| noodle_ridge_a / _b | −7 | 1 | | 2.6667 / 2.6667 | 48 | |
| pillar | −7 | 2 | 0.94947 | **25** / 0.3 | 5.1 (y: 427) | |
| pillar_rareness / _thickness | −8 | 1 | | 1 / 1 | 256 | |
| ore_veininess | −8 | 1 | | 1.5 / 1.5 | 170.7 | |
| ore_vein_a / _b | −7 | 1 | | 4 / 4 | 32 | |
| ore_gap | −5 | 1 | | 1 / 1 | 32 | |
| aquifer_barrier | −3 | 1 | | 1 / 0.5 | 8 (y: 16) | |
| aquifer_fluid_level_floodedness | −7 | 1 | | 1 / 0.67 | 128 (y: 191) | |
| aquifer_fluid_level_spread | −5 | 1 | | 1 / 0.714 | 32 (y: 44.8) | |
| aquifer_lava | −1 | 1 | | 1 / 1 | 2 | |
| surface (surface rules) | −6 | 3 | 0.93817 | n/a (material rules) | 64 | |

(Sources: each row's `noise/<name>.json`, plus the sampling site in `density_function/overworld/**` or `noise_settings/overworld.json` → `aquifers`.)

### Inferences
- I use "lattice" = 1/frequency because Perlin gradients sit on an integer lattice, so this is the cell size. Visible blobs (one positive or negative lobe) are about half a lattice to one lattice across. **Continents and oceans therefore span roughly 1000–2000 blocks; temperature zones 2000–4000; humidity 500–1000; mountain ranges (weirdness/PV) 250–500.** This is inferred from the frequencies and was not measured in game.
- **Calibrating our generator:** our continentalness at 1/1024 is **2× finer** than vanilla (2048). Our erosion at 1/512 is **4× finer** (2048). Our temperature and humidity at 1/1024 are 4× finer and equal to vanilla, respectively. Our 3 octaves cover 2048→512 for C. Vanilla adds 6 more octaves down to 16 blocks, and gives octaves 2–4 (512, 256, 128) double weight. That is why vanilla coastlines are ragged and ours will be smooth. For an MMO with walkable distances, staying 2× finer than vanilla is reasonable. Just know it is a deliberate choice.
- The per-octave amplitude decay in 26.3's fBm (gain/persistence) is not given in the files. The legacy PerlinNoise halved the amplitude per octave (lowest octave strongest). I assume 26.3 keeps gain 0.5, but this is **unverified**.
- `jagged` at xz 1500 has its highest octaves far below block scale, so in practice it is per-block pseudo-random detail on peaks (inferred).
- Domain warp: `shift_a` returns `4·noise(x/4, z/4)`. In 26.3 the shift is added to the coordinate before `xz_scale`. My reading is that this displaces climate sampling by a few blocks up to ~16 blocks. **Unverified:** the order in which shift and `xz_scale` are applied is not documented on the wiki page I read.

### Gaps
- The exact 26.3 fBm formula (lacunarity, gain, how `base_amplitude` normalises) is not in the files. The wiki gives only field semantics. Decompiled 26.3 code is needed.
- `old_blended_noise` (the `base_3d_noise`) is not documented on the wiki beyond parameter ranges, so its frequency in blocks is not given here. See Q3.

## Q2. Terrain shaping: router, depth, offset/factor/jaggedness splines, final density

### Takeaway
In 26.3 the terrain splines are plain JSON in `density_function/overworld/{offset,factor,jaggedness}.json`. Their control points are **byte-for-byte identical to 1.21.11**; only the wrapping changed. Surface height comes from `depth = gradient(y: −64→1.5, 320→−1.5) + offset`, so an offset spline value *v* puts the surface at about **y ≈ 63.5 + 128·v**. `factor` (0.625 to 6.3) sets how strongly the vertical gradient dominates the 3D noise: low factor means wild terrain, high factor means flat terrain. Final density is evaluated on a **4×8×4 cell lattice** (the same as ours) and interpolated.

### Cited findings
- **`noise_settings/overworld.json` (26.3).**
  - `noise: {min_y: -64, height: 384}`, `sea_level: 63`, `default_block: stone`, `default_fluid: water`, `legacy_random_source: false`.
  - `noise_router` = {continents, erosion, ridges, temperature, vegetation, depth, final_density, chunk_surface_level}.
  - Aquifers: `barrier`, `fluid_level_floodedness`, `fluid_level_spread`, `lava` noises; `exclusion = min(−0.225 − erosion, max(depth − 0.9, 0))`; `surface_level = overworld/preliminary_surface_level`.
  - `spawn_target`: C ∈ [−0.11, 1], W ∈ [−1, −0.16] ∪ [0.16, 1].
  - In 1.21.11 the same file had `size_horizontal: 1, size_vertical: 2` (= 4×8 cells), and the ore vein functions sat in the router (`vein_toggle`, `vein_ridged`, `vein_gap`).
  - — `noise_settings/overworld.json` at both tags
- **`overworld/depth.json`** = `gradient(axis y, from −64 → 1.5, to 320 → −1.5) + overworld/offset`.
- **`overworld/offset.json`** = `cache(lerp(alpha: blend_alpha, first: blend_offset, second: −0.50375 + spline))`. Code constant `NoiseRouterData.GLOBAL_OFFSET = −0.50375f`. — file; [javadoc constants](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)
- **`overworld/sloped_cheese.json`** = `cache( 4 · quarter_negative( (depth + jaggedness · half_negative(noise jagged, xz 1500, y 0)) · factor ) + base_3d_noise )`.
  - `quarter_negative(x) = x<0 ? x/4 : x`. `half_negative(x) = x<0 ? x/2 : x`. — [wiki Density function](https://minecraft.wiki/w/Density_function)
- **`overworld/base_3d_noise.json`** = `old_blended_noise {xz_scale 0.25, y_scale 0.125, xz_factor 80, y_factor 160, smear_scale_multiplier 8}`.
- **`overworld/final_density.json`**:
  ```
  min( squeeze( interpolated(cell 4 xz × 8 y,
         0.64 * blend_density(
           lerp(gradient y −64→0 … −40→1, 0.1171875,            # bottom slide
             lerp(gradient y 240→1 … 256→0, −0.078125,          # top slide
               range_choice(sloped_cheese, [−1e6, 1.5625):
                  in:  min(sloped_cheese, 5·entrances)          # near surface
                  out: max( min( min( 4·cave_layer² + clamp(cave_cheese+0.27,−1,1)
                                          + clamp(1.5 − 0.64·sloped_cheese, 0, 0.5),
                                      entrances),
                                 spaghetti_2d + spaghetti_roughness_function),
                            pillars < 0.03 ? −1e6 : pillars ))))) ),
       noodle ) + beardifier
  ```
  - `squeeze`: clamp to [−1, 1], then x/2 − x³/24. — [wiki](https://minecraft.wiki/w/Density_function)
  - Constants: `SURFACE_DENSITY_THRESHOLD = 1.5625`, `CHEESE_NOISE_TARGET = −0.703125`. — [javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)
- **`overworld/preliminary_surface_level.json`** (used by aquifers and surface rules) = `find_top_surface(cell_height 8, lower_bound −64, upper_bound clamp(128 − 128·(0.2734375/factor − offset), −40, 320))`. The density it scans is `slides( clamp(4·quarter_negative(depth_noJag·factor) − 0.703125, −64, 64) ) − 0.390625`, i.e. the terrain without 3D noise or jaggedness. `chunk_surface_level` interpolates it on 16×1 cells. `SurfaceRules.Context.HOW_FAR_BELOW_PRELIMINARY_SURFACE_LEVEL_TO_BUILD_SURFACE = 8`, `SURFACE_CELL_SIZE = 16`. — files; [javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)

**Offset spline** (`overworld/offset.json`, value before the −0.50375 add). `d=` is a non-zero derivative; every other derivative is 0. Inner splines are on E, then PV.

```
C=-1.1 -> 0.044      (mushroom-island bump)
C=-1.02 -> -0.2222   C=-0.51 -> -0.2222    (deep ocean floor)
C=-0.44 -> -0.12     C=-0.18 -> -0.12      (ocean floor)
C=-0.16 and C=-0.15 (coast, identical):
  E=-0.85: PV=-1 -> -0.0888019, PV=1 -> 0.69   (both d=0.389401)
  E=-0.7 : PV=-1 -> -0.11576,   PV=1 -> 0.64   (d=0.37788)
  E=-0.4 : PV -1 -> -0.2222, -0.75 -> -0.2222, -0.65 -> 0, 0.595455 -> ~0, 0.605455 -> ~0 (d=.253456), 1 -> 0.1 (d=.253456)
  E=-0.35: PV -1 -> -0.3 (d=.5), -0.4 -> 0.05, 0 -> 0.05, 0.4 -> 0.05, 1 -> 0.06 (d=.007)
  E=-0.1 : PV -1 -> -0.15 (d=.5), -0.4 -> 0, 0 -> 0, 0.4 -> 0.05 (d=.1), 1 -> 0.06 (d=.007)
  E=0.2  : PV -1 -> -0.15 (d=.5), -0.4 -> 0, 0 -> 0, 0.4 -> 0, 1 -> 0
  E=0.7  : PV -1 -> -0.02, -0.4 -> -0.03, 0 -> -0.03, 0.4 -> 0 (d=.06), 1 -> 0
C=-0.1 (near inland): same as coast except
  E=-0.35: PV=-1 -> -0.25
  E=-0.1 : -1 -> -0.1 (d=.5), -0.4 -> 0.001 (d=.01), 0 -> 0.003 (d=.01), 0.4 -> 0.05 (d=.094), 1 -> 0.06 (d=.007)
  E=0.2  : -1 -> -0.1 (d=.5), -0.4 -> 0.01, 0 -> 0.01, 0.4 -> 0.03 (d=.04), 1 -> 0.1 (d=.049)
  E=0.7  : -1 -> -0.02, -0.4 -> -0.03, 0 -> -0.03, 0.4 -> 0.03 (d=.12), 1 -> 0.1 (d=.049)
C=0.25 (mid inland):
  E=-0.85: PV -1 -> 0.20235, 0 -> 0.716175 (d=.513825), 1 -> 1.23 (d=.513825)
  E=-0.7 : -1 -> 0.2, 0 -> 0.44682 (d=.43318), 1 -> 0.88 (d=.43318)
  E=-0.4 : -1 -> 0.2, 0 -> 0.308295 (d=.391705), 1 -> 0.7 (d=.391705)
  E=-0.35: -1 -> -0.25 (d=.5), -0.4 -> 0.35, 0 -> 0.35, 0.4 -> 0.35, 1 -> 0.42 (d=.049)
  E=-0.1 : -1 -> -0.1 (d=.5), -0.4 -> 0.007 (d=.07), 0 -> 0.021 (d=.07), 0.4 -> 0.35 (d=.658), 1 -> 0.42 (d=.049)
  E=0.2, E=0.4, E=0.58: -1 -> -0.1 (d=.5), -0.4 -> 0.01, 0 -> 0.01, 0.4 -> 0.03 (d=.04), 1 -> 0.1 (d=.049)
  E=0.45, E=0.55 (swamp/valley band): PV -1 -> -0.1, PV -0.4 -> [the E=0.2 sub-spline], PV 0 -> 0.17
  E=0.7  : -1 -> -0.02, -0.4 -> -0.03, 0 -> -0.03, 0.4 -> 0.03 (d=.12), 1 -> 0.1 (d=.049)
C=1 (far inland):
  E=-0.85: PV -1 -> 0.347926, 0 -> 0.923963 (d=.576037), 1 -> 1.5 (d=.576037)
  E=-0.7 and E=-0.4: -1 -> 0.2, 0 -> 0.53917 (d=.46083), 1 -> 1.0 (d=.46083)
  E=-0.35: -1 -> -0.2 (d=.5), -0.4 -> 0.5, 0 -> 0.5, 0.4 -> 0.5, 1 -> 0.6 (d=.07)
  E=-0.1 : -1 -> -0.05 (d=.5), -0.4 -> 0.01 (d=.1), 0 -> 0.03 (d=.1), 0.4 -> 0.5 (d=.94), 1 -> 0.6 (d=.07)
  E=0.2, 0.4, 0.58: -1 -> -0.05 (d=.5), -0.4 -> 0.01, 0 -> 0.01, 0.4 -> 0.03 (d=.04), 1 -> 0.1 (d=.049)
  E=0.45, 0.55: PV -1 -> -0.05, -0.4 -> [that sub-spline], 0 -> 0.17
  E=0.7  : -1 -> -0.02 (d=.015), -0.4 -> 0.01, 0 -> 0.01, 0.4 -> 0.03 (d=.04), 1 -> 0.1 (d=.049)
```

**Factor spline** (`overworld/factor.json`: `lerp(blend_alpha, 10.0, spline)`). Inner splines are on E, then W (raw weirdness) or PV.

```
C=-0.19 -> 3.95                                    (ocean)
C=-0.15 / -0.1 / 0.03 / 0.06, with base value B = 6.25 / 5.47 / 5.08 / 4.69:
  E=-0.6, -0.35, -0.25, 0.03: W=-0.2 -> 6.3, W=0.2 -> B
  E=-0.5 : W=-0.05 -> 6.3, W=0.05 -> 2.67
  E=-0.1 : W=-0.05 -> 2.67, W=0.05 -> 6.3
  for C=-0.15, -0.1, 0.03:
    E=0.35 -> B
    E=0.45, 0.55: PV=-0.9 -> B, PV=-0.69 -> (W=0 -> B, W=0.1 -> 0.625)   (swamp-like valleys)
    E=0.62 -> B
  for C=0.06 only:
    E=0.05, 0.4: PV=0.45 -> (W -0.2 -> 6.3, 0.2 -> 4.69), PV=0.7 -> 1.56
    E=0.45, 0.55: PV=-0.7 -> (same), PV=-0.15 -> 1.37
    E=0.58 -> 4.69
```

**Jaggedness spline** (`overworld/jaggedness.json`: `lerp(blend_alpha, 0, spline)`).

```
C=-0.11 -> 0
C=0.03:  E=-1    : PV 0.2 -> 0, 0.45 -> 0, 1 -> (W -0.01 -> 0.63,  0.01 -> 0.3)
         E=-0.78 : PV 0.2 -> 0, 0.45 -> 0, 1 -> (W -0.01 -> 0.315, 0.01 -> 0.15)
         E=-0.5775: same as E=-0.78
         E=-0.375 -> 0
C=0.65:  E=-1    : PV 0.2 -> 0, 0.45 -> (0.63 / 0.3), 1 -> (0.63 / 0.3)
         E=-0.78, -0.5775: PV 0.2 -> 0, 0.45 -> 0, 1 -> (0.63 / 0.3)
         E=-0.375 -> 0
```

- **Ridges folded (PV):** `overworld/ridges_folded.json` = `(|(|W| − 0.6667)| − 0.3333) · (−3)`, i.e. `PV = 1 − |3|W| − 2|`. This agrees with the wiki formula. — file; [minecraft.wiki: World generation](https://minecraft.wiki/w/World_generation)
- **Identical across versions:** I extracted every spline point from both 26.3 and 1.21.11 and diffed them; offset, factor and jaggedness points are identical. The only differences are the wrappers (1.21.11 used `flat_cache(cache_2d(blend math))`, 26.3 uses `cache(lerp(blend_alpha, …))`). — both tags, `density_function/overworld/`
- **26.x density function changes:** `y_clamped_gradient` became `gradient` (26.3-snap6). `cache_once` became `cache`, `flat_cache`/`cache_2d`/`shifted_noise` were removed, and `interpolated` gained `cell_size_xz`/`cell_size_y` (26.3-snap10). `weird_scale_sampler` became `interval_select` (26.2-snap5). In 26.4-snap5, `interpolated` is replaced by `upscale`. — [wiki Density function](https://minecraft.wiki/w/Density_function)

### Inferences
- **Height mapping.** Without 3D noise, the surface is where depth = 0: `1.5 − 3·(y+64)/384 + v − 0.50375 = 0` gives **y = 63.52 + 128·v**. That reads the offset spline as:

  | v | surface y | where |
  |---|---|---|
  | −0.2222 | ≈ 35 | deep ocean floor |
  | −0.12 | ≈ 48 | ocean floor |
  | 0 | ≈ 63.5 | sea level |
  | 0.044 | ≈ 69 | mushroom island |
  | 0.35–0.6 | ≈ 108–140 | inland plateaus |
  | 1.0 | ≈ 192 | |
  | 1.23 | ≈ 221 | |
  | 1.5 | ≈ 255 | highest peaks (C=1, E=−0.85, PV=1) |

  The jagged term adds up to `jaggedness` (0.63 → ~80 blocks of `128·0.63`, halved where negative) on top. Our "base height −48..48" therefore corresponds to vanilla v ≈ −0.375…+0.375, flatter than vanilla's −0.22…1.5 range.
- **Relief from factor (our "relief 72..3").** Above the surface, density = `4·depth·factor/4 + n` (quarter_negative), so noise *n* moves the surface by `128·n/factor` blocks upward and by `32·n/factor` downward. Per unit of 3D noise:

  | factor | upward displacement | where |
  |---|---|---|
  | 6.3 | ~20 blocks | flat |
  | 3.95 | ~32 blocks | ocean |
  | 1.37 | ~93 blocks | |
  | 0.625 | ~205 blocks | swampy valleys |

  The 4× asymmetry from quarter_negative is what makes overhangs and floating bits extend upward more than holes extend downward. It costs one `if` and is worth copying (inferred from the formula).
- **Interpolation.** Splines are cubic Hermite with explicit derivatives. With derivative 0 on both ends (most points) each segment reduces to a **smoothstep** between control values, so vanilla gets flat "terraces" at control points. Our monotone Hermite will give softer plateaus. This is math, not something I verified in code. Behaviour outside the first and last location (clamp or linear extrapolation with the end derivative) is not stated in the sources I read.
- **Slides.** The bottom slide pulls density towards +0.117 (solid) between y −64 and −40. The top slide pulls it towards −0.078 (air) between y 240 and 256. Final density is scaled by 0.64, then squeezed (soft clamp). Our 3D density band could use the same `x/2 − x³/24` soft clamp before interpolation.
- **Lattice.** Vanilla's `interpolated` cell is 4 (xz) × 8 (y), which matches our 4×8×4. The `find_top_surface` cell_height of 8 is a cheap way to get a heightmap estimate without full density.

### Gaps
- Exact `old_blended_noise` algorithm (legacy 1.17 "blended" main/limit noises, frequency per block, output range). The wiki documents parameter ranges only, and I did not find a reliable writeup within budget.
- Behaviour of the 26.3 `spline` outside the point range is not documented on the wiki.

## Q3. Caves, aquifers, ore veins: constants

### Takeaway
All cave carving (cheese, spaghetti 2D/3D, noodle, entrances, pillars) and, since 26.3, the ore veins are pure data. Near the surface (sloped_cheese < 1.5625) only "entrances" carve. Deeper, the cheese + layer + spaghetti + pillar stack applies. Noodles are min-ed over everything.

### Cited findings (26.3 `density_function/overworld/caves/*.json`)
- **entrances** = `cache(min( cave_entrance(xz .75, y .5) + 0.37 + gradient(y −10 → 0.3, 30 → 0), spaghetti_roughness_function + clamp( max(|s1|,|s2|) + (−0.0115·spaghetti_3d_thickness − 0.0765), −1, 1) ))`.
  - `s1`/`s2` = `interval_select` on `spaghetti_3d_rarity(xz 2, y 1)` with thresholds `[−0.5, 0, 0.5]`, choosing `spaghetti_3d_{1,2}` sampled at scale 1.333/1/0.667/0.5, multiplied by 0.75/1/1.5/2 respectively.
- **spaghetti_2d** = `clamp(max( |interval_select(spaghetti_2d_modulator(xz 2,y 1), thresholds [−0.75,−0.5,0.5,0.75]; spaghetti_2d at scales 2/1.333/1/0.5/0.333 × 0.5/0.75/1/2/3)| + 0.083·thick, cube(|8·spaghetti_2d_elevation(y 0) + gradient(y −64 → 8, 320 → −40)| + thick) ), −1, 1)`.
  - `thick` = `spaghetti_2d_thickness_modulator` = `−0.35·spaghetti_2d_thickness(xz 2, y 1) − 0.95`.
- **spaghetti_roughness_function** = `(−0.05·spaghetti_roughness_modulator − 0.05) · (|spaghetti_roughness| − 0.4)`.
- **noodle**:
  - Let `N` = `interpolated(4×8, y∈[−60,321) ? noodle : −1)`.
  - If N < 0, the result is **64** (no noodle).
  - Otherwise it is `interpolated(−0.025·noodle_thickness − 0.075) + 1.5·max(|interp noodle_ridge_a(2.667)|, |interp noodle_ridge_b(2.667)|)`.
  - `NOODLE_SPACING_AND_STRAIGHTNESS = 1.5` ([javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)).
- **pillars** = `cache((2·pillar(xz 25, y 0.3) − pillar_rareness − 1) · cube(0.55·pillar_thickness + 0.55))`. In final_density, a pillar exists only where pillars ≥ 0.03.
- **cheese** (inline in final_density) = `4·cave_layer(y_scale 8)² + clamp(cave_cheese(y 0.667) + 0.27, −1, 1) + clamp(1.5 − 0.64·sloped_cheese, 0, 0.5)`.
- **Ore veins (26.3, now data).**
  - `ore_vein/toggle` = `cache(interpolated(4×8, y∈[−64,57) ? ore_veininess(xz 1.5, y 1.5) : 0))`.
  - `ore_vein/mask` = `|toggle| < 0.4 ? −1 : 0.08 − max(|interp ore_vein_a(4)|, |interp ore_vein_b(4)|)` (y range [−64, 57), outside → 1).
  - `iron_density`: y ∈ [−60, −8), mask ≥ 0, and `(−toggle − 0.4) + 0.01·clamp(min(−8−y, y+60), 0, 20) − 0.2 ≥ 0` → 0.7, else −1.
  - `copper_density`: y ∈ [0, 50), with `+toggle` instead of `−toggle`.
  - `richness = clamp(|toggle|, 0.4, 0.6) − 0.3`.
  - `gap = −0.3 − ore_gap`.
  - `material_rule/overworld/iron_ore_vein.json`: type `ore_vein`, `filler_block: tuff`, `ore_block: deepslate_iron_ore`, `raw_ore_block: raw_iron_block`, `raw_ore_chance: 0.02`. Copper uses `granite`, `copper_ore`, `raw_copper_block`, 0.02.
- **Same constants in 1.21.x code (`OreVeinifier`).** `VEININESS_THRESHOLD = 0.4`, `EDGE_ROUNDOFF_BEGIN = 20`, `MAX_EDGE_ROUNDOFF = 0.2`, `VEIN_SOLIDNESS = 0.7`, `MIN_RICHNESS = 0.1`, `MAX_RICHNESS = 0.3`, `MAX_RICHNESS_THRESHOLD = 0.6`, `SKIP_ORE_IF_GAP_NOISE_IS_BELOW = −0.3`, `CHANCE_OF_RAW_ORE_BLOCK = 0.02`. `NoiseRouterData.ORE_THICKNESS = 0.08`, `VEININESS_FREQUENCY = 1.5`. In 1.21.11 the router's `vein_toggle` used y ∈ [−60, 51) and `vein_ridged = max(|a|,|b|) − 0.08`. — [javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html); `1.21.11 noise_settings/overworld.json`
- **Aquifer grid (1.21.x `Aquifer.NoiseBasedAquifer`).** `X_SPACING = 16, Y_SPACING = 12, Z_SPACING = 16`; `X_RANGE = 10, Y_RANGE = 9, Z_RANGE = 10`; `X/Y/Z_SEPARATION = 6/3/6`; `MAX_REASONABLE_DISTANCE_TO_AQUIFER_CENTER = 11`. — [javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)

### Inferences
- Vein shapes: `0.08 − max(|a|,|b|)` ≥ 0 is the intersection of two thin zero-isosurfaces of noises with a 32-block lattice. That produces ~1–2 block thick ribbons, gated by large (~170-block) |toggle| > 0.4 regions. Ore density thins over the last 20 blocks of each y range. This is the classic "ridged noise intersection" vein and is cheap to port.
- For our MMO without caves, the minimum worth porting is "entrances-only near surface + cheese deep". The 1.5625 switch on sloped_cheese gives you "deep = far below surface" for free.

### Gaps
- How the `ore_vein` material rule consumes `density` (0.7 vs −1) and `richness` per block is code. I am inferring "0.7 = solidness probability" from the 1.21 constant `VEIN_SOLIDNESS = 0.7`.

## Q4. Biome parameter boundaries (multi-noise overworld preset)

### Takeaway
`multi_noise_biome_source_parameter_list/overworld.json` contains only `{"preset": "minecraft:overworld"}`. The biome table is still generated in code (`OverworldBiomeBuilder`), so the band edges come from the wiki.

### Cited findings
- **Continentalness:**

  | Band | C range |
  |---|---|
  | mushroom fields | −1.2 … −1.05 |
  | deep ocean | −1.05 … −0.455 |
  | ocean | −0.455 … −0.19 |
  | coast | −0.19 … −0.11 |
  | near-inland | −0.11 … 0.03 |
  | mid-inland | 0.03 … 0.3 |
  | far-inland | 0.3 … 1.0 |

  — [minecraft.wiki: World generation](https://minecraft.wiki/w/World_generation)
- **Erosion E0–E6:** [−1, −0.78], [−0.78, −0.375], [−0.375, −0.2225], [−0.2225, 0.05], [0.05, 0.45], [0.45, 0.55], [0.55, 1]. — same
- **Temperature T0–T4:** [−1, −0.45], [−0.45, −0.15], [−0.15, 0.2], [0.2, 0.55], [0.55, 1]. — same
- **Humidity H0–H4:** [−1, −0.35], [−0.35, −0.1], [−0.1, 0.1], [0.1, 0.3], [0.3, 1]. — same
- **PV** = 1 − |3|W| − 2|. Bands: valleys [−1, −0.85], low [−0.85, −0.2], mid [−0.2, 0.2], high [0.2, 0.7], peaks [0.7, 1]. W > 0 selects "weird" variants. — same

### Inferences
- The spline knots line up with these bands: C knots at −0.19/−0.16/−0.15/−0.11/0.03; E knots at −0.78/−0.375/0.45/0.55; PV knots near ±0.2 and 0.7. Terrain shape and biome classification share the same partition. For our 3 biomes, reuse these cut points (or a coarser merge of them) so biome edges coincide with spline knees.

### Gaps
- I did not read the full biome lookup table (which biome per T/H/C/E/PV cell); it lives in code. The mcmeta `summary` branch did not contain a `biome_parameters` report for 26.3.

## Q5. Terrain adaptation (beardifier) and chunk blending

### Takeaway
Structures adapt terrain through the `beardifier` term added to final density, with a **24-block kernel (radius 12)**. Chunk blending only matters for upgrading pre-1.18 worlds. It works on 4×8 cells, with a density blending range of 2 cells and an old-chunk radius of 8.

### Cited findings
- **Adaptation modes:**

  | Mode | Effect |
  |---|---|
  | `none` | no adaptation |
  | `beard_thin` | terrain is generated under the structure and removed inside it (villages, pillager outposts) |
  | `beard_box` | a more advanced beard_thin (ancient cities) |
  | `bury` | terrain is generated around the structure so it is buried (strongholds) |
  | `encapsulate` | a more advanced bury (trial chambers) |

  `max_distance_from_center` (jigsaw) may be up to 128 with `none`, and up to 116 otherwise. — [minecraft.wiki: Structure/JSON format](https://minecraft.wiki/w/Structure/JSON_format)
- **Which 26.3 structures use which mode** (from `structure/*.json`):
  - `beard_box`: ancient_city
  - `beard_thin`: all villages, pillager_outpost, nether_fossil, and the new `abandoned_camp_*` family
  - `bury`: stronghold, trail_ruins
  - `encapsulate`: trial_chambers
- **Beardifier:** "Adds beards for structures"; the game adds its value to `final_density`. — [wiki Density function](https://minecraft.wiki/w/Density_function)
  - Constants: `BEARD_KERNEL_RADIUS = 12`, `BEARD_KERNEL_SIZE = 24`. — [javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)
  - Methods (1.21.x): `getBeardContribution(int,int,int,int)`, `getBuryContribution(double,double,double)`, `isInKernelRange(int)`. — [javadoc Beardifier](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/world/level/levelgen/Beardifier.html)
- **Blending scope:** added in 21w43a. It adjusts new chunks next to chunks saved before 1.18.1, and can add caves under old chunks. — [Windows Central on 21w43a](https://www.windowscentral.com/minecraft-java-edition-21w43a-snapshot); [Mojang MC-243089](https://bugs.mojang.com/browse/MC-243089)
- **Blending in the data:** blending enters through `blend_alpha`/`blend_offset` (offset falls back to the old chunk's height; factor lerps to 10.0; jaggedness lerps to 0) and `blend_density` around final density. — `density_function/overworld/{offset,factor,jaggedness,final_density}.json`
- **Blending constants:** `Blender.DENSITY_BLENDING_RANGE_CELLS = 2`, `OLD_CHUNK_XZ_RADIUS = 8.0`. `BlendingData`: `CELL_WIDTH = 4`, `CELL_HEIGHT = 8`, `CELL_RATIO = 2`, `SOLID_DENSITY = 1.0`, `AIR_DENSITY = −1.0`, `BLENDING_DENSITY_FACTOR = 0.1`. — [javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/constant-values.html)

### Inferences
- Beard_thin/box is in effect a 24³ falloff kernel around each structure piece. It is added to density, pushing solid below the piece's floor and air inside it. The bury mode raises density around the piece's volume. For an MMO with hand-placed towns, the cheap equivalent is a signed-distance "plinth" term added to our 3D density inside a 12-block radius.
- Blending: with no legacy chunks to blend, we can skip it. The pattern (lerp offset/factor toward stored values by a distance alpha) is the same as a "flatten zone around spawn/town" tool, which is useful for us.

### Gaps
- Kernel formula (the BEARD_KERNEL contents, the falloff shape) and the blend alpha distance curve: no reliable public writeup found within budget. `HEIGHT_BLENDING_RANGE_CELLS/CHUNKS` and `DENSITY_BLENDING_RANGE_CHUNKS` are not compile-time constants, so the javadoc does not show them.
- Structure sets were skipped as instructed.
