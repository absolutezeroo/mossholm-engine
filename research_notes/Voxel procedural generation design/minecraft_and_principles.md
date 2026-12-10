# Design of good voxel terrain generation: Minecraft 1.18+ and general principles

Scope note: research done 2026-12-07 with about 18 tool calls. Primary video content (Kniberg's talks) could NOT be read: YouTube pages return no description or transcript to the fetcher, and the transcript site returned 403. The Minecraft material below therefore comes from the community wiki, which documents the shipped system, plus secondary summaries of the talks. Treat any "why" attributed to Mojang as weakly sourced unless it is quoted from minecraft.wiki.

## 1. Minecraft 1.18+ (Caves & Cliffs): parameters, splines, biome-follows-terrain, iteration

### Takeaway
1.18 replaced "biome decides terrain" with a multi-noise climate space. Three horizontal noises (continentalness, erosion, and peaks-and-valleys folded from weirdness) go through splines that output a height **offset** and a vertical **factor**. A 3D density field then adds overhangs. Biomes are then *looked up* from the same climate values (plus temperature, humidity and depth), so biomes follow the terrain. The documented thresholds below can be adapted almost directly. The designers' account of how they tuned it (tools, iterations, rejected ideas) could not be read from primary sources.

### Cited Findings
**Primary talk sources (exist, but content not retrieved)**
- Henrik Kniberg (Mojang) published "Minecraft terrain generation in a nutshell" (YouTube `CSa5O6knuwI`), announced on X in Feb 2022 as covering "the tech behind the new terrain/mountain/cave generation of Caves & Cliffs" — [X post](https://x.com/henrikkniberg/status/1490449049002123265); [devtrackers copy](https://devtrackers.gg/minecraft/p/98db56d4-tweets-by-henrikkniberg-on-06-feb)
- A second talk, "Reinventing Minecraft world generation" (YouTube `ob3VwY4JyzE`). Per a third-party summary, it runs from random noise to Perlin with octaves, then to spline-based shaping with three noise fields (continentalness, erosion, peaks & valleys), then 3D noise for overhangs, two cave methods, and biome placement over five noise dimensions. Kniberg argues the techniques generalise to game development. The event and date are not given — [daily.dev summary](https://daily.dev/posts/jy0unh9ml)
- Kniberg was "working on the update to terrain generation for The Caves & Cliffs Update Part 2" and shared the process on Twitter. A podcast (Aug 2021) covered "the team effort", "gameplay and technical challenges" and "how resourceful, and sometimes surprising, community feedback can be". The show notes link SlicedLime's community tutorial on the Multi-Noise Biome Source, which suggests the datapack community was part of the iteration loop — [The Spawn Chunks 152](https://thespawnchunks.com/2021/08/02/the-spawn-chunks-152-the-hills-are-alive-with-henrik-kniberg/)

**The shipped system (minecraft.wiki, World generation page)**
- Six climate parameters: temperature, humidity, continentalness, erosion, weirdness, depth. All except depth are horizontal-only (2D) — [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- Temperature and humidity "affect biomes only, not terrain". Temperature has 5 levels (-1..-0.45, -0.45..-0.15, -0.15..0.2, 0.2..0.55, 0.55..1). Humidity has 5 levels (-1..-0.35, -0.35..-0.1, -0.1..0.1, 0.1..0.3, 0.3..1) — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Continentalness bands: -1.2..-1.05 mushroom fields, -1.05..-0.455 deep ocean, -0.455..-0.19 ocean, -0.19..-0.11 coast, -0.11..0.03 near-inland, 0.03..0.3 mid-inland, 0.3..1.0 far-inland. Ocean takes up roughly the lower half of the value range. The coast band is narrow (0.08 wide) — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Erosion has 7 levels (-1..-0.78, -0.78..-0.375, -0.375..-0.2225, -0.2225..0.05, 0.05..0.45, 0.45..0.55, 0.55..1). Low erosion produces meadows, snowy slopes and peaks — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Weirdness controls biome variants and "shattered" terrain. Peaks-and-valleys is derived as **PV = 1 − |3·|weirdness| − 2|**, with bands Valleys (-1..-0.85), Low (-0.85..-0.2), Mid (-0.2..0.2), High (0.2..0.7), Peaks (0.7..1). Folding one noise this way turns its zero-crossings into valleys, which gives long connected valley and river lines instead of round blobs — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Low continentalness, or high erosion together with the "Valleys" PV range, produces rivers — [minecraft.wiki](https://minecraft.wiki/w/World_generation), as summarised in a search result. Not re-verified against the page text.
- Terrain shaping: three 2D noise maps (continentalness, erosion, PV) go through splines to give a height **offset** and a vertical stretch **factor**. 3D density above 0 is solid. The "height bias" squeezes terrain. Amplified worlds use a lower height bias so terrain stretches vertically. The page gives no numeric spline control points — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Biome lookup: non-inland biomes (ocean, mushroom) depend only on continentalness and temperature. Inland biomes depend on continentalness, erosion and PV, then are refined by temperature, humidity and weirdness. Outside every interval, the game picks "the closest biome interval in the 6D space" — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Depth is about 0 at the surface and grows by 1/128 per block downward. Cave biomes target D=0.2..0.9. Deep Dark targets D=1.1 with erosion -1..-0.375. This makes biomes 3D, which is how lush caves are placed — [minecraft.wiki](https://minecraft.wiki/w/World_generation); [Alan Zucconi](https://www.alanzucconi.com/?p=13702)
- Climate is sampled per quarter-chunk (4×4×4 blocks). Each biome has ideal parameter values (e.g. desert: high temperature, continentalness and erosion; low humidity and weirdness). 1.18 uses "over 50 noise maps just for terrain". World height grew from 128 to 320 blocks so mountains could be proportionate — [Alan Zucconi, The World Generation of Minecraft](https://www.alanzucconi.com/?p=13702)
- Caves: noise caves are thresholded 3D Perlin noise. **Cheese** caves are large chambers, with size set by "hollowness" and noise pillars inside. **Spaghetti** caves are long and winding, with width set by "thickness". **Noodle** caves are thinner and squigglier, 1–5 blocks wide. Perlin-worm carvers are kept alongside them — [minecraft.wiki](https://minecraft.wiki/w/World_generation); [Alan Zucconi](https://www.alanzucconi.com/?p=13702)
- Aquifers: without them, every cave below sea level would flood. Each position is Empty, Flooded, or set to a Local fluid level. Local water level uses 16×40×16 cells and the water-or-lava choice uses 64×40×64 cells. Above Y=-10 the fluid is always water. A fourth noise sets barrier height so fluids "occasionally spill over". Erosion below -0.22 combined with depth above 0.9 forces Empty — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- In the data-driven noise router, `temperature`, `vegetation`, `continents`, `erosion`, `depth` and `ridges` only feed biome placement. Terrain shape comes from `final_density`, which is separate. Recent versions (26.x snapshots) moved density functions to single-precision floats — [minecraft.wiki Noise router](https://minecraft.wiki/w/Noise_router)

**Design intent (secondary sources only)**
- Spline mapping exists because smooth Perlin alone cannot produce steep elevation changes. Splines "allow us to add steep changes in elevation" — [dawnosaur (based on Kniberg's talks)](https://dawnosaur.substack.com/p/how-minecraft-generates-worlds-you)
- The noise names "are hints about their influence, not explicit gameplay mechanics". Terrain near spawn needs variety so any player finds a suitable area, balancing "drama" and consistency. The quote is not attributed to a named designer — [dawnosaur](https://dawnosaur.substack.com/p/how-minecraft-generates-worlds-you)

### Inferences
- Our generator already has the right skeleton (climate noises, monotone splines, 3D density band, nearest-climate-point biomes). Three Minecraft ideas are missing:
  1. A **ridges/weirdness noise folded into PV**, which creates linear valleys and peaks independent of erosion. Our current two shaping noises can only make blobs.
  2. **Splines keyed on several inputs at once** (offset is a spline of continentalness whose control values are themselves splines of erosion, then PV). Our current setup maps each noise independently.
  3. Biomes chosen from terrain parameters (continentalness, erosion, PV) and only *refined* by temperature and humidity. Our nearest-point lookup over four noises risks biomes contradicting the terrain (a desert on a peak).
- The PV fold also gives a natural hook for **rivers** (Valleys band) without a hydrology simulation. This fits deterministic per-chunk generation.
- Minecraft's bands spend a lot of continentalness range on ocean. Without water, we should decide whether low continentalness becomes basins or lakes, or whether to remap the range.
- Depth as a biome axis (1/128 per block) is a cheap way to get 3D cave biomes later, and fits our Y range of [-512, 512).
- Our relief amplitude (72..3) and base height (-48..48) are small next to a 1024-block vertical range. Minecraft enlarged its world height specifically so mountains look proportionate (Zucconi).

### Gaps
- **Kniberg's actual explanations were not retrieved**: how the splines were tuned, internal visualisation tools (I recall a spline editor and a slice viewer, but this is unverified), the "noise soup" problem, rejected approaches, and seed-exploration workflow. Next step: watch `youtube.com/watch?v=CSa5O6knuwI` and `ob3VwY4JyzE` directly, or pull captions by hand.
- The minecraft.net 1.18 experimental snapshot article timed out (`minecraft.net/en-us/article/minecraft-1-18-experimental-snapshot-1`). Mojang's stated goals and the feedback requested in that post remain unverified.
- I found no numeric spline control points, `firstOctave` values, or octave amplitudes for vanilla noises from a citable page. They live in the vanilla datapack (`worldgen/noise/*.json`, `worldgen/density_function/overworld/*.json`), which the wiki "Density function" pages may document. I did not verify them, so the blocks-per-feature scale of continentalness etc. stays unsourced here.
- The "jaggedness" term (extra peak noise on high PV) is not mentioned on the fetched page.

## 2. General principles of good procedural terrain (Red Blob, Quilez, NMS, PCG book…)

### Takeaway
The respected sources agree on a few points. Build terrain from a mix of scales (large landforms plus fine detail). Reshape the noise distribution (redistribution curves, ridges, terraces) rather than using raw noise. Use at least two independent fields for biomes. Let the game's needs dictate the map rather than realism. Pure per-point noise has no global constraints, such as connected rivers or a set number of lakes.

### Cited Findings
**Amit Patel, Red Blob Games — "Making maps with noise functions"**
- Octaves: `e = 1·noise(1x) + 0.5·noise(2x) + 0.25·noise(4x)`, then divide by the sum of amplitudes. Halving is only a default. He also uses amplitudes `[1, 1/2, 1/3, 1/4, 1/5]` to bring out finer detail — [redblobgames terrain-from-noise](https://www.redblobgames.com/maps/terrain-from-noise/)
- Decorrelate octaves with separate seeds or coordinate offsets. Rotating octaves or using Simplex noise reduces directional artifacts — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- **Redistribution**: `pow(e·fudge, exponent)`. An exponent above 1 pushes mid-elevations down into flat valleys and sharpens peaks (fudge of 1.2 in one demo). A curves-style reshaping works as well. This is the same idea Minecraft's splines generalise — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- **Ridged noise**: `ridge = 2·(0.5 − |0.5 − n|)`. Weight higher octaves by the lower ones so only mountains get extra detail: `e1 = 0.5·ridge(2x)·e0`, `e2 = 0.25·ridge(4x)·(e0+e1)`. The author says he has limited experience with it — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- **Terraces**: `round(e·n)/n` with n from 2 to about 15. A smooth non-step function gives rounder terraces or limits them to some elevations — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- **Biomes**: elevation alone gives "obvious horizontal bands". Elevation plus moisture (Whittaker-style table, moisture relative to max) "gives good diversity". The two fields must use different seeds, or the maps come out identical and dull — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- Shape functions (island masks) should be applied only to low-frequency octaves, so high-frequency detail stays evenly distributed — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- Object placement: blue noise / Poisson disc / jittered grid, with radius R varied per biome for density — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- Stated limits: there are no global constraints ("3 to 5 lakes") and no connected rivers, so "consider a custom generator once the game design is clearer" — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- In mapgen2, Patel "intentionally makes unrealistic terrain that was designed for the needs of our game". Each choice answers a stated need ("coastlines to be interesting island shapes", "mountains to be in the center of the island") — [redblobgames mapgen2](https://www.redblobgames.com/maps/mapgen2/)

**Inigo Quilez — fBm and domain warping**
- Gain G = 2^-H. **H=1 (G=0.5) "produce realistic (isotropic) fractal terrain shapes"**, and G=0.5 is the most common value. Measured mountain profiles fall at about −9 dB/octave, consistent with H=1. H≈0.6 is rougher, closer to stock-market curves — [iquilezles fbm](https://iquilezles.org/articles/fbm/)
- Self-similarity: zooming horizontally by U needs vertical scaling by U^-H ("a mountain that is higher is also wider at its base by the same amount") — [iquilezles fbm](https://iquilezles.org/articles/fbm/)
- Lacunarity 2 is standard, but detune it (1.99 / 2.01) and rotate octaves so waves don't align into "unrealistic patterns". The spectral tests use 10 octaves. "24 octaves" cover the whole Earth down to about 2 m — [iquilezles fbm](https://iquilezles.org/articles/fbm/)
- Domain warping: `fbm(p + 4·q)` with `q = (fbm(p), fbm(p + (5.2,1.3)))`. A second level adds `r` with offsets (1.7,9.2) and (8.3,2.8). The warp multiplier is 4.0 in fbm-input units. The article gives no terrain-specific settings — [iquilezles warp](https://iquilezles.org/articles/warp/)

**No Man's Sky (GDC 2017)**
- Innes McKendrick (Hello Games), "Continuous World Generation in No Man's Sky", GDC 2017 Programming track. It is a step-by-step pipeline talk: voxel generation, polygonisation, texturing, population, simulation, all continuous and real-time — [GDC Vault](https://gdcvault.com/play/1024265/); [Game Developer](https://gamedeveloper.com/programming/video-how-continuous-world-generation-works-in-i-no-man-s-sky-i-)
- Sean Murray's separate GDC 2017 talk "Building Worlds Using Math(s)" covers the terrain maths — [GDC Vault](https://gdcvault.com/play/1024514/). A secondary blog says domain warping is a core NMS technique ([DEV Community](https://dev.to/dubeykartikay/how-no-mans-sky-creates-18-quintillion-planets-with-just-math-3fgf)). Unverified, low-quality source.

### Inferences
- Concrete defaults for our fBm: gain 0.5, lacunarity about 2.0 detuned (e.g. 1.99–2.03 per octave) with per-octave rotation or offset, and different seeds per climate noise. Use fewer octaves for climate noises (they should be smooth) and more for detail/density.
- Our monotone Hermite splines are a generalised "redistribution" (Patel) and are the right tool. Making splines **non-monotone** (plateaus, cliffs, step-like segments) is how Minecraft gets cliffs and plateaus. Monotonicity may be over-constraining for design.
- For a cartoon style: use mild terracing (Patel's smooth-step terraces) on mid-elevations, plus ridged noise gated by a "mountainness" field (the PV fold). This gives readable, stylised silhouettes. This is a design inference, not sourced.
- Domain warping the *climate inputs* (warp before sampling continentalness and erosion) breaks up blob-shaped continents and biome borders. Quilez's 4.0 factor is relative to the noise's own frequency, so a warp of about 0.25–1 wavelength is a reasonable starting range. This is inferred, not sourced.

### Gaps
- Not covered in this pass (budget): the PCG book (Short & Adams) terrain chapters, Sebastian Lague's videos, Ghost Recon Wildlands and Horizon Zero Dawn GDC talks, r/proceduralgeneration and r/VoxelGameDev designer threads. Other researchers may cover these, or a follow-up is needed.
- Readability and memorability principles (macro/meso/micro scales, landmarks, negative space, variety vs coherence, avoiding repetition): no primary source was read in this pass. Unsourced here.

## 3. Concrete parameter guidance (feature scales, flat:rough ratio, biome frequency)

### Takeaway
Little hard, citable numeric guidance was found. The best sourced numbers are Minecraft's parameter thresholds (which give *proportions* of land types, because noise values are roughly centred), Quilez's gain and lacunarity, and Patel's terrace and exponent ranges. Real block scales for continents and ranges must come from the vanilla datapack or from our own tuning.

### Cited Findings
- Minecraft samples climate every 4 blocks horizontally (quarter-chunk), so biomes can't vary below 4-block resolution — [Alan Zucconi](https://www.alanzucconi.com/?p=13702)
- Proportions implied by the bands (assuming a roughly symmetric distribution of noise values; a fraction of value range is not a fraction of area): erosion's top band (0.55..1, flattest) and bottom band (-1..-0.78, most mountainous) are the extremes. Peaks are PV ≥ 0.7. Valleys are PV ≤ -0.85, a thin band, which makes rivers thin lines — [minecraft.wiki](https://minecraft.wiki/w/World_generation)
- Terracing n = 2..15 levels. Redistribution exponent above 1, with a 1.2 fudge in a demo — [redblobgames](https://www.redblobgames.com/maps/terrain-from-noise/)
- Gain 0.5, lacunarity about 2 (detuned) — [iquilezles fbm](https://iquilezles.org/articles/fbm/)
- Aquifer cells of 16×40×16 (level) and 64×40×64 (fluid type) — [minecraft.wiki](https://minecraft.wiki/w/World_generation)

### Inferences
- Our continentalness wavelength of 1/1024 and erosion of 1/512 are plausible starting points for a 65,536-block world, giving about 64 continent-scale features per axis. Validate this with a top-down map render at several zooms rather than in-game. The scale and render recommendation is an inference.
- A seed-exploration tool (top-down colour map of biome, height and PV over about 8k×8k blocks for N seeds, plus a vertical slice viewer) is how to tune "how often a player meets a new biome". Measure it as the mean distance walked before the biome changes and set a target. Minecraft's thresholds suggest designing in *parameter space*, then checking area percentages empirically.

### Gaps
- No sourced figures for: the ideal ratio of flat to rough land, the target distance between biomes, Minecraft's actual noise wavelengths in blocks, recommended domain-warp amounts in blocks, or mountain-range lengths. These need either the vanilla `worldgen/noise` JSON (`firstOctave` and amplitudes), Kniberg's talks, or our own measurement.
