# Which algorithm for rivers and lakes that flow to the sea

Research of 2026-12-22. Challenges and completes ADR 0016 and `research_notes/Voxel procedural generation design/rivers_trees_kniberg.md` and `water_caves_erosion.md`; what they already cover is not repeated.

Marks: **[S]** read in the source linked, **[M]** measured by the prototype (section 1), **[R]** read in this repository, **[I]** inference, **[U]** unverified.

## 0. Answer

1. **Keep ADR 0016's principle**: one coarse global pass, integers, read-only for chunks. On a bounded world it costs about a second and it is the only family that gives joining, widening rivers by construction.
2. **Change its algorithm.** Not "fill, then D8 on the filled surface", but:
   **planning surface -> priority-flood that carves (Barnes 2014, algorithm 4) -> accumulation -> constrained breaching in two linear passes -> terrain shaped around the river graph.**
3. **The land must change first.** With the shipped `worldgen.ron` there is no ocean and no continent: half of the land is within 77 blocks of water at sea level, and the largest catchment is 0.4 km2. No algorithm can produce a long river that reaches the sea there. This is the main finding, and ADR 0016 does not see it.

## 1. Prototype: what was measured, and its limits

Scripts: `the session's temporary folder` (`lib.mjs`, `lib2.mjs`, `exp1` to `exp7.mjs`, `comp.mjs`, `cross.mjs`; temporary folder). Node.js 24, single thread, on the owner's machine while other work was running.

- The height field is the **real one**: OpenSimplex2 fBm ported from `fastnoise-lite` 1.1.1, with the salts, periods and splines of the shipped `worldgen.ron` (version 14), whole world of 65,536 x 65,536 blocks.
- Limits: `f64` instead of `f32`, never compared with the Rust output byte for byte, no 3D density, two world seeds only. The numbers are statistics, not goldens. Times are JavaScript times, not Rust.
- "Continent period P" means `continentalness.period = P`, all else unchanged.
- "River" means a node whose catchment exceeds a threshold: 0.16 km2 in 1.1 and 1.2, 0.4 km2 in 1.4, 0.5 km2 in 1.3 and 1.5.

### 1.1 The shipped land has no drainage scale [M]

| Seed 1 | Period 1024 (shipped) | 8192 | 16384 |
|---|---|---|---|
| Nodes at or under sea level | 41% | 41% | 41% |
| Largest body of water | 13.5 km2 | 161 km2 | 390 km2 |
| Bodies of water (most are inland pits) | 39,431 | 52,749 | 27,104 (coarser grid) |
| Largest land mass, share of the land | 98% | 94% | 94% |
| Distance from land to sea-level water: median / p90 / max | 77 / 213 / 571 blocks | 187 / 607 / 1,620 | 245 / 731 / 2,159 |

(Grid of 32 blocks for the first two columns, 64 for the last.)

So today's "sea" is about 40,000 ponds in one connected land. If every one of them is an outlet (today's rule, and ADR 0016's seeding "nodes below sea level"), the largest catchment is **0.38 km2** and the longest river **671 blocks** (seed 2: 0.44 km2, 1,007 blocks).

Wider continents alone do not cure the pits: the relief noise (period 128, up to 72 blocks of roughness) still digs below 0 inland. **The ocean must be a computed mask**: connected water of at least a minimum area, or touching the world's edge. Every other pit is land, a lake, or raised ground.

### 1.2 Filling against breaching on the raw terrain [M]

64-block grid, ocean = bodies of at least 5 km2 (period 1024) or 4 km2. "D" is the deepest allowed cut in blocks. D = 0 is pure filling, "none" is full breaching.

| Terrain, seed 1 | D = 0 | D = 4 | D = 8 | D = 16 | none |
|---|---|---|---|---|---|
| Period 1024: lakes, % of land | **42.3** | 37.8 | 37.0 | 36.8 | 36.7 |
| Period 1024: river nodes under a lake | 97% | 95% | 95% | 95% | 95% |
| Period 16384: lakes, % of land | **26.4** | 12.2 | 9.9 | 8.7 | 8.3 |
| Period 16384: largest lake, km2 | 7.2 | 5.1 | 5.1 | 5.1 | 5.1 |
| Period 16384: river nodes under a lake | 70% | 39% | 32% | 28% | 27% |

- The expectation "naive filling gives huge lakes everywhere" is **confirmed once a true ocean is required**, and false under today's rule (3% of land) only because every pit is already a sea.
- Breaching cannot remove what lies below sea level: that is the floor of 37% and 8%. Those pits need raised ground, not a cut.
- Full breaching at period 16384 cuts up to 39 blocks (p99 28): Lindsay's warning about deep, long trenches applies.

### 1.3 The recommended pipeline [M]

Order of flooding = `base + 0.5 x roughness + hash(0 to 4 blocks)`, without the relief noise. River level taken from `base`. Nodes jittered in their cell. Ocean of at least 1 km2. Period 16384, 64-block grid.

| | D = 0 | D = 4 | **D = 8** | D = 16 |
|---|---|---|---|---|
| Lakes, % of land (seed 1 / seed 2) | 37 / 37 | 4.3 / 5.4 | **0.75 / 1.45** | 0.05 / 0 |
| Largest lake, km2 | 13.1 / 21.8 | 9.6 / 15.2 | **2.5 / 9.2** | 1.1 / 0.06 |
| Number of lakes | 36,320 / 37,524 | 943 / 1,006 | **128 / 148** | 8 / 3 |
| Edges going uphill | 0 | 0 | **0** | 0 |

- D is therefore one readable knob for "how many lakes". A maximum lake area is still needed (9 km2 on seed 2).
- At D = 8 the real ground is above the river's level on 73% of the samples (median 2.5 blocks, p90 6.8, p99 10.6, max 31) and below it on the rest (median 1.1, p90 2.9, p99 8.4). **The terrain must be raised as well as cut**: a "carve only" profile (ADR 0016: "only lowers the terrain") would leave water hanging over 27% of the course.
- Whole-block drops per 64-block edge: none on 75%, one on 18%, three or more on 2.6%, at most 10.
- Using `base + 0.5 x roughness` as the level too (an upper envelope) puts the river above the real ground at 90% of the nodes. Ordering key and level must be two separate fields.

By continent period, same pipeline with the level taken from the ordering key, seeds 1 / 2:

| Period | Largest basin, km2 | Longest river, blocks | River length, km | Mouths |
|---|---|---|---|---|
| 1024 | 11.4 / 13.0 | 7,697 / 6,497 | 1,127 / 1,133 | 797 / 817 |
| 4096 | 7.2 / 6.8 | 4,190 / 5,905 | 977 / 1,007 | 967 / 948 |
| 8192 | 19.0 / 22.0 | 11,407 / 11,426 | 1,766 / 1,761 | 841 / 813 |
| 16384 | 65.2 / 75.0 | 19,008 / 24,052 | 2,439 / 2,538 | 525 / 489 |

Period 1024 works on paper, but 9% of the land becomes lake and the ground must be raised by a median of 21 blocks at 83% of the river nodes.

River length by minimum catchment (period 16384, seed 1): 0.16 km2: 4,658 km; 0.5: 2,627; 1: 1,755; 2: 1,161; 4: 702; 10: 256 km.

### 1.4 Straight rivers: cause and cure [M]

Share of river nodes that start at least 4 identical steps, and mean sinuosity over 8 edges:

| Routing, period 16384 | 64-block grid | 32-block grid |
|---|---|---|
| ADR 0016 as written (fill, steepest, whole blocks, ties by index), raw terrain | 3.5%, 1.38 | 5.9%, 1.35 |
| Carving, raw terrain | 3.3%, 1.37 | 5.2%, 1.33 |
| Carving, smooth planning surface | **33%**, 1.12 | **46%**, 1.07 |
| + jittered nodes | 22%, 1.18 | 30%, 1.14 |
| + hash of 0 to 4 blocks in the key | **3.8%**, 1.37 | **3.1%**, 1.40 |

The artefact comes from smooth ground, not from D8 itself. A hash in the ordering key removes it for free. D-infinity, MFD or a Voronoi mesh are not needed.

### 1.5 Erosion does not clean the pits cheaply [M]

Implicit stream power (n = 1, m = 1/2) without deposition, raw terrain, period 16384, pits below 0 first lifted to 1 block. Lakes by filling start at 23% of the land:

- moderate strength: 22% after 1 step, 17% after 10, 13% after 30;
- ten times stronger: 13% after 3 steps, 5.9% after 10, **0.5% after 30**, the land then lowered by a median of 9 blocks, p90 24, max 80.

About 0.4 s per step in JavaScript at 1 M nodes, reports included. Erosion is a **landscape style**, not a drainage fix. An optional later stage.

### 1.6 Time [M]

| Step | 1 M nodes (64) | 4 M nodes (32) |
|---|---|---|
| Carving flood, integer FIFO per level | 0.18 to 0.37 s | 1.25 to 1.43 s |
| Same flood with a binary heap on (height, index) | 0.76 s | 3.4 s |
| Accumulation | 0.03 to 0.07 s | not isolated |
| Constrained breaching, two passes | 0.08 to 0.13 s | not isolated |

Sampling the land: the bench `far-tile-estimated` has a median of 317.7 us for 32 x 32 samples (`perf/history`), or 0.31 us per column [R]. That is about **0.33 s for 1 M and 1.3 s for 4 M**, on one thread [I]. The planning surface needs only two of the five noises.

## 2. Depression handling: what the sources say

**Priority-flood** (Barnes, Lehman, Mulla 2014, [arXiv 1511.04463](https://arxiv.org/pdf/1511.04463)) [S]
- O(n) on integers, O(n log n) on floats. "Hierarchical queues" are O(1) per operation with very low overhead on integers.
- Works on 4-, 6-, 8-connected grids and on irregular meshes.
- For flow directions the queue needs a **total order**, and the paper builds it from **insertion order**: that is what guarantees shortest paths across flats. Lindsay says the same: without it, "very irregular and convoluted flow paths" on flats of integer models. **ADR 0016 orders by (height, node index)**, which is deterministic but follows the array's layout on flats.
- Algorithm 4 ("Priority-Flood+FlowDirs") lets each popped node become the receiver of its unvisited neighbours, with **unaltered** heights: "in effect, a depression-carving algorithm: rather than filling depressions, it drills through their walls". The paper reports (after Metz et al.) that the resulting rivers lie closer to real ones than after filling.

**A property we can use** [I, proof below; 0 crossings in all runs, M]. With algorithm 4, two river edges between cell centres never cross. When node `o` claims its diagonal neighbour `q`, the crossing edge would join the two nodes `u`, `v` adjacent to both. One of them would have been popped earlier, and it would have claimed `q` then. ADR 0016's "steepest lower neighbour" does not have this property.

**Linear depression routing** (Cordonnier, Bovy, Braun 2019, [ESurf 7, 549](https://esurf.copernicus.org/articles/7/549/2019/)) [S]
- Basin graph + minimum spanning tree, with a choice of carving or filling. Its strength is repeated use in erosion loops.
- The authors' own benchmark (16,384 x 16,384) shows Barnes' variant becoming **faster** than theirs when there are many local minima, and they call their algorithm "rather complex". For one pass over noise, priority-flood is the better choice [I].

**Breaching** (Lindsay 2016, [PDF](https://jblindsay.github.io/ghrg/pubs/2016_Lindsay_HP.pdf)) [S]
- Three modes: complete; selective (breach if under a depth or length limit, else fill); constrained (lower the outlet as far as allowed, fill the rest).
- Six real models: complete breaching takes 87% of the time of filling, selective 107 to 108%, constrained by depth 127%, by depth and length 203%.
- Smallest model: 7,201 x 7,201 cells filled in 35.4 s, so 0.7 us per cell. Extrapolated: 0.7 s for 1 M nodes, 2.9 s for 4 M [I].
- "Unusually deep and long breach channels" are the known failure of breaching alone.

**Constrained breaching in two linear passes** [I, used in 1.2 and 1.3]. With the flood order and receivers known:
1. upstream to downstream: `low[r] = min(low[r], low[n])`;
2. downstream to upstream: `level[n] = max(low[n], ground[n] - D, level[receiver], sea)`.

The level never rises downstream, by construction. `level > ground` is a lake, `level < ground` a cut of at most D. No depression needs to be identified.

**Other flow models** [S]. D-infinity and MFD split the flow among neighbours, and a 2025 paper finds single-direction schemes, stochastic ones included, insufficient for realistic flow paths ([ESurf 13, 239](https://esurf.copernicus.org/articles/13/239/2025/), read through search extracts only [U]). We need a **tree** (one bed, one level, joins and no splits), so single direction is right for us [I]. Cordonnier et al. 2016 prefer a Poisson/Delaunay graph because its edges "better represent possible directions for local streams" ([PDF](https://www.cs.purdue.edu/homes/bbenes/papers/Cordonier16CGF.pdf)). It needs a triangulation, hard to keep deterministic, for a gain that jitter + hash already gives.

**GPU** (FastFlow, Jain et al. 2024, [PDF](https://people.cs.uct.ac.za/~Jgain/wp-content/papercite-data/pdf/jain2024.pdf)): under 55 ms up to 4096 x 4096 [S]. Irrelevant for a headless server.

## 3. Alternatives without a whole-world pass

| System | Method | Descends? | Joins and widens? | For us |
|---|---|---|---|---|
| **Génevaux et al. 2013** ([PDF](https://www.cs.purdue.edu/homes/bbenes/papers/Genevaux13ToG.pdf)) [S] | Trees grown from mouths on the coast, each node higher than its parent; ridges = Voronoi edges, height `max(neighbours) + slope x distance`; terrain blended from primitives | Yes, by construction | Yes; flow = 0.42 x area^0.69 | The land is a product of the rivers: replaces our generator. 2.0 to 11.3 s for graph, cells and tree in C++ (sums of table 2); one example covers 3,368 km2 (ours: 4,295) |
| **Fischer et al. 2022** ([PDF](https://cgvr.cs.uni-bremen.de/papers/cgi22/CGI22.pdf)) [S] | Random spanning forest from outlets, then terrain grown from the water with a priority queue | Yes | Yes | Same pass as ours with a random key; deltas by reversing it locally. Vast landscapes "in under half a minute" |
| **Derzapf et al. 2011** ([abstract](https://diglib.eg.org/handle/10.1111/v30i7pp2031-2040)) | River network refined by subdivision, on the GPU | [U] | [U] | Full text not accessible (403) |
| **Plate-Local River Generation**, Davis, September 2026 ([arXiv 2610.00301](https://arxiv.org/pdf/2610.00301)) [S] | Per Voronoi plate: 100 x 100 grid of a flattened planning height, greedy descent from up to 50 sources, heights remapped, lazy cache | Yes, verified on every stored segment | **Hardly**: 222 paths give 11 confluences and 206 separate components, highest Strahler order 2 | Best recent idea for an infinite world. Rivers never cross a plate. Failed paths are discarded (44% accepted). 3.8 ms per plate, but 1.13 us per terrain sample against 0.27 without rivers |
| **TerraFirmaCraft 1.21.x** ([RiverNoise.java](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/1.21.x/src/main/java/net/dries007/tfc/world/river/RiverNoise.java)) [S] | Tree grown from the coast in a region | **No**: river beds are built at y 55 to 58, sea level is 63; the water is at sea level everywhere | Width 8 to 24 by position in the tree | Lesson: 11 named valley profiles chosen by biome |
| **Vintage Story, Rivers mod** ([source](https://github.com/glutzer/Rivers-Mod), pushed 2026-08) [S] | 32,768-block regions, grown from the coast by distance to the ocean, R-tree of segments, ocean cells cached on disk | No, carved around sea level | By growth per node | Nodes of 150 to 350 blocks, 14 to 50 wide |
| **Vintage Story, Watersheds** ([page](https://mods.vintagestory.at/show/mod/42299)) | Rainfall paths on the real slope, carved in two passes; coastal erosion adds a large slope toward the coast "to help" | Follows the slope | Yes | Same conclusion as ours: the land needs a large slope first. The author suggests waiting about 5 minutes. Author's page only |
| **Streams Reflowing**, Minecraft up to 26.3 ([page](https://www.curseforge.com/minecraft/mc-mods/streams-reflowing)) | Follows terrain, basins filled at various heights, a share left dry | Claimed | Claimed | Lets water flow over source blocks: a special fluid rule. Algorithm not published [U] |
| **mapgen_rivers v1.1.2**, 2026-04 ([rivermapper.lua](https://gitlab.com/gaelysam/mapgen_rivers/-/blob/master/terrainlib_lua/rivermapper.lua)) [S] | Whole map, 4 neighbours, receiver drawn at random in proportion to the drop "to be less biased", Borůvka basin graph; a lake's level = its outlet (filling) | Yes, except under a lake | Yes | Warns above 4 M nodes. **Added an ocean margin** in v1.1.0. Its random draw uses `math.random`: not for us |
| **ReTerraForged** | See the earlier note. Upstream still targets 1.20.2 (pushed 2026-07); several forks active in December 2026 (GitHub search, not read) | No | Yes | Nothing new |
| **Veloren** | `erosion.rs` has only had maintenance since a time estimate was added in March 2025 (GitLab history) [S] | Yes | Yes | Nothing new |

**Terrain first or rivers first?** Neither, in the end. Every system that guarantees descent routes on a **coarse, simplified** surface and then makes the real terrain agree near the river. Plate-Local does exactly that (relief x 0.35 in its planning height, then a blend by distance). The pipeline of section 0 is the same idea on a global grid [I].

**A tiled or lazy version** is not worth it: a bounded world is routed in about a second, whereas tiles forbid rivers from crossing a border or need overlapping basins of unknown size [I].

## 4. From the graph to blocks

1. **Subdivision.** 4 midpoint bisections as TerraFirmaCraft does (earlier note), offset drawn by position hash, so any chunk recomputes the same line. Natural meanders have a wavelength of 7 to 12 channel widths ([Leopold and Wolman 1957, PP 282-B](https://pubs.usgs.gov/pp/0282b/report.pdf)) [S]. A river 8 blocks wide meanders every 56 to 96 blocks: finer than the grid, so it belongs here, not in the routing. Offset ∝ width, less on steep edges [I].
2. **Width and depth.** Downstream, width ∝ Q^0.5, depth ∝ Q^0.4 and velocity ∝ Q^0.1 ([Leopold and Maddock 1953, PP 252](https://pubs.usgs.gov/publication/pp252)) [S]. Integer square root for the width. `Q^0.4` would need `powf`, which the crate forbids: let the pack give depth as a monotone spline of width.
3. **Level along the river.** Linear between node levels by arc length, so monotone and continuous. It depends only on the map: identical in every chunk. A confluence is a node, hence one shared level.
4. **Cross-section.** With `d` the distance to the bed line: bed (`d < w`), bank at `level + 1` or more, then a blend toward the natural ground over the valley's width. The blend **raises and lowers** (section 1.3). Widening the valley where the cut is deep avoids trenches.
5. **Several segments near one column.** Combine with `min` / `max` only (lowest bed, lowest water level), which is independent of order, like the crate's "larger key wins" rule.
6. **Spatial index.** Sorted cells (compressed rows) of 128 to 384 blocks holding edge numbers; no `HashMap` iteration. At a 0.5 km2 threshold there are about 29,000 edges in the world, so most chunk columns see none [M for the count].
7. **Sources**: width from 0 over the first edges. **Estuary**: multiply the width near the mouth. **Delta**: later, by a local reversed pass (Fischer et al.). **Islands**: later, a hash on wide, flat edges [I].

**Generated water must be still** (ADR 0047), and this rules out the obvious approach [R, reasoned from `crates/game_server/src/edit/flow.rs`, not run]:
- A one-block step in the water is not still: the upper source spreads over the lower one.
- On a front aligned with an axis, this settles as a single row of level-1 cells.
- On a **diagonal** front, each new cell touches two sources above a source, so it becomes a source itself (`renewable: sources: 2`) and the upper level creeps downstream.
- Safe rule: a column whose own level is higher than that of one of its 4 neighbours is **solid up to its level** (a sill). It is local, needs no other chunk, and works in any direction. Cost: a visible one-block step about every fourth edge of 64 blocks.
- Alternative: write the settled flow states at drops, on axis-aligned fronts only. Prettier (falls), but it changes the test `no_generated_fluid_can_flow`.

## 5. Persisting or recomputing

- **ADR 0016 persists the map so that float drift cannot move rivers.** But the chunks themselves are regenerated from the same floats: if those drift, the ground no longer matches a persisted river either. The file protects half of the result [I].
- At about one second, a file saves little, and costs a format, bounded reading, a version and the crash window the audit found (`our_generator_audit.md`, a crash between `world.ron` and the map).
- **Recommended**: recompute at each start, and store only a **fingerprint** of the graph in `world.ron` at creation. A different fingerprint refuses to open, with a clear message. Keep a cache file as an option if the 32-block grid is chosen.
- Memory: about 20 to 25 bytes per node during the pass (22 MB / 90 MB). Afterwards, keep only river edges, lakes and the ocean mask: about 1 MB [I].
- **A mod changes its data**: nothing happens to existing worlds, which generate from their own snapshot of the settings [R]. New worlds get new rivers. Only the fields that feed the planning surface invalidate the graph: hash those, so the map tool reruns only what changed.

## 6. Settings to expose

Engine words must stay neutral (`river` and `ocean` are refused by `cargo xtask engine-names`); `modular_architectures.md` proposes `channels`. Defaults come from section 1 and are to be judged on the map.

| Setting | Default | Effect |
|---|---|---|
| `grid` | 64 | Node spacing; 32 costs 4 times more |
| `order` | base + 0.5 x roughness | Field that decides where water goes |
| `level` | base | Field the water level comes from |
| `outlet_min_area` | 1 km2 | Smaller bodies below sea level are not sea |
| `edge_margin` | to choose | Sea imposed around the world |
| `wander` | 4 blocks | Hash in the order: 0 gives straight courses |
| `max_cut` | 8 blocks | Fewer lakes, deeper valleys when higher |
| `basin` | min and max area, max depth, share kept | Which hollows hold water; others are cut or raised |
| `min_catchment` | 0.5 to 1 km2 | Density of rivers |
| `source_weight` | field, default 1 | Rain: deserts feed fewer rivers |
| `width`, `depth` | splines, maximum | Size from the catchment |
| `meander` | amplitude, wavelength in widths | Shape between nodes |
| `profiles` | list, chosen by slope, size, biome | Bed, bank, valley width, blocks |
| `fluid`, `salt` | - | As for the sea |

All optional: without the section, not a byte changes.

## 7. What ADR 0016 should say instead

1. Precondition: a land with a continental scale, and the sea as a **mask** (area or edge), not "every node below 0".
2. Step 1: integer heights in **1/16 block**, not whole blocks; two fields (order, level).
3. Steps 2 and 3: carving flood (Barnes, algorithm 4) with one FIFO per level, order = (key, insertion), hash in the key. No filled surface, no steepest neighbour.
4. New step: constrained breaching with `max_cut`, then the choice between lake, cut and raised ground.
5. Per chunk: the profile raises **and** lowers; sills keep water still; water follows ADR 0047, no longer ADR 0017.
6. Persistence: a fingerprint, not the map.
7. Far view: ADR 0046 no longer waits for this map.
8. Its cost estimate (order of one second) is confirmed in magnitude.

## 8. Risks and what is not known

- **Changing the continents changes the whole world**: goldens, biomes, spawn, travel distances. Not a river setting.
- **Low relief**: the longest rivers drop some tens of blocks over 20 km. Most of the course is flat water. Mountain streams need higher inland ground.
- **Lakes at 64 blocks** are coarse. Their outline must come from the real ground, with a raised rim where it is lower than the level. Not prototyped.
- **Valley blending, sills and meanders were not prototyped**, nor their cost per chunk. `worldgen-surface-cold` is already in debt (budget 1.5 ms, debt 2.1 ms) [R].
- Meanders from neighbouring edges could touch after subdivision: the no-crossing property holds for edges between cell centres. With jittered nodes the prototype found 1 geometric crossing among 29,172 straight edges [M], and subdivision can add more. Needs a test and a rule (less jitter, or straighten that edge).
- Caves and cave entrances below a river need the same seal as the sea.
- Rust time and memory are not measured: a divan bench must be the first step.
- Not found or not read: full text of Derzapf et al.; the algorithm of Streams Reflowing; measured times for mapgen_rivers v1.1.2.
