# Evaluating data-defined terrain, and the tools to judge it

Research date: 2026-12-22. Read with `our_generator_audit.md` (same folder: what is fixed in code today) and
`research_notes/Voxel procedural generation design/tooling_and_quality.md` (general tooling, not repeated here).

Marks: **[M]** measured in this repository, **[S]** stated by the linked source, **[I]** inference or arithmetic made here,
**[U]** unverified. No code was compiled or benchmarked for this note: every timing about *our* future design is [I].
`WG` = `crates/game_worldgen`. Third-party sources were read in shallow clones of 2026-12-22 (commit in the link). C2ME is
LGPL-3.0 and fidget MPL-2.0: ideas only, no code copied.

## Summary

1. **Evaluate a flat program over batches of points, not a tree per point.** One loop per node over an array of about 1,024
   values. Factorio, C2ME, fidget's interpreter, FastNoise2 and current Minecraft all evaluate many points per call.
2. **Interpretation is not the risk; noise count is.** Today's 2D stage is 13 noise octaves per block column. 50 extra arithmetic
   nodes should cost a few percent of it when batched [I].
3. **A likely large cost is already visible in the code**: a cold chunk asks for the full 2D stage about 2,520 more times just to
   read a *biome* for feature candidates (section A1). By arithmetic that is about 0.75 ms of a cold chunk, more than twice the
   terrain columns themselves. Confirm it before any design work.
4. **Interval analysis at load** gives the height bounds, proves the absence of NaN and division by zero, and prunes branches.
   It must replace `height_bounds` before packs may define shapes.
5. **First tool: a headless world report**: fixed seeds and views, baseline beside candidate, one contact sheet and one metrics file,
   running the same generator code as the game.

---

# A. Speed and safety

## A1. What the generator costs today

| Fact | Source |
|---|---|
| 2D noises per block column: continentalness 3 octaves, erosion 2, temperature 2, humidity 2, detail 4 = **13 octaves**, for 1,024 columns = 13,312 octave samples per chunk column | `content/mossholm_survival/worldgen.ron:28-33`; `WG/src/column.rs:124-135, 188-194` |
| One 3D octave on a 4x8x4 lattice: 81 nodes per layer | `worldgen.ron:35`; `WG/src/density.rs:41-44, 141-165` |
| `far-tile-estimated`: 1,024 full 2D samples + biome search + top block = **317.7 us** [M], so about **0.31 us per column**, at most **24 ns per octave** [I] | `perf/history/4606c13732bfe3ef.jsonl` line 5; `WG/benches/generate.rs`, `far_tile_estimated` |
| `worldgen-surface-cold`: budget 1.5 ms, debt 2.1 ms, 1.72 ms at stage F3; the history file's runs show 3.16 to 3.28 ms (older commits); the task states 2.4 to 3.5 ms today | `perf/budgets.json:44-51`; history file |
| `worldgen-surface-warm` 0.14 to 0.29 ms; `worldgen-caves` 1.08 to 1.11 ms [M] | history file |

**The biome lookups of feature candidates [I, to be profiled first].**

- `Features::anchors` tests every grid cell of every placement (`WG/src/features.rs:367-393`). Its first test is
  `surface.biome(bx, bz)` (`features.rs:441`), which calls `ColumnSampler::estimate` (`WG/src/lib.rs:746-748`), the **whole** 2D
  stage: all 13 octaves, both splines and the biome search.
- The shipped pack has 13 placements: nine with `cell: 8`, two with `cell: 4`, two with `cell: 16`
  (`worldgen.ron:667-858`). That is 9x16 + 2x64 + 2x4 = **280 candidates per chunk column**, and a cold chunk draws 9 chunk columns
  (`WG/tests/generate.rs:668`): **2,520 calls**, about **0.75 ms** at 0.3 us each. The chunk column's own 1,024 columns cost about 0.3 ms.
- The biome reads only temperature, humidity and erosion (`WG/src/biome.rs:131`): 6 octaves of the 13.
- When streaming, neighbours share the anchors: about 280 calls (0.09 ms) per new chunk column.
- `GenerationWork` has no counter for these calls (`WG/src/work.rs:15-47`), so `WORK_GOLDEN` cannot show them.
- The budget note blames "the anchors' exact columns (about 2.6 us each, their 2D climate...)". 2.6 us does not match 0.31 us for the same
  2D stage: it may be per anchor (five columns) or include the 3D nodes. Only a profile can settle it.

Consequences:

- A biome-only path that skips the unused noises keeps every byte identical and needs no graph. It is a good step before the redesign.
- In a node graph this becomes automatic: ask for the field `biome` and only its ancestors are evaluated (dead-node elimination).
- The global map of ADR 0016 needs one 2D sample per node: 1,048,576 x 0.31 us = **about 0.33 s** on one thread at 1 node per 64 blocks, 1.3 s at
  1 per 32 [I]. The ADR lists this cost as not estimated.

## A2. How others evaluate data-defined terrain

### Minecraft
- Pack authors used to place cache markers by hand. `flat_cache` (once per 4x4 column), `cache_2d` and `cache_all_in_cell` were **removed in 26.3
  snapshot 10**, `cache_once` became `cache`, and `interpolated` became `upscale` in 26.4 snapshot 5, with a mode per axis and a cell size of 1 to
  64. Functions moved from double to **single precision** in 26.3 snapshot 7 [S] —
  [Density function (minecraft.wiki)](https://minecraft.wiki/w/Density_function)
- C2ME's compiled sampler implements the game's `Sampler` interface, which has a batch method
  `fill(context, SampleBuffer, SamplingRegion)` beside the single-point `sample(context, x, y, z)` —
  [CompiledSampler.java](https://github.com/RelativityMC/C2ME-fabric/blob/f8ff37722bbf33b8b1f29347c15b2d0835b08561/c2me-opts-dfc/src/main/java/com/ishland/c2me/opts/dfc/common/gen/jvm/CompiledSampler.java)
- `domain_warp` truncates its offsets to integers, and the wiki warns that large, quickly changing offsets degrade performance [S] (same wiki page).
- Lesson [I]: caching by hand is a burden the engine should remove. The author should state one thing only: "this field is smooth, sample it every N blocks".

### Mods that speed Minecraft up

| Mod | What it does | Published gain (each by its own author) |
|---|---|---|
| C2ME density function compiler, v0 (0.3.0) | datapack functions to JVM bytecode | "up to 30%" on datapacks, then **disabled by default** — [0.3.0](https://modrinth.com/mod/c2me-fabric/version/0.3.0.0.0+1.21.3) |
| Same, rewritten (0.4.0 beta) | optimisation passes, batch and single code, OpenCL and Graphviz back ends | default Tectonic on 26.1.2 "90% faster than without DFC" — [0.4.0-beta.1.0](https://modrinth.com/mod/c2me-fabric/version/0.4.0-beta.1.0+26.1.2). Still off by default in the source read ([ModuleEntryPoint.java](https://github.com/RelativityMC/C2ME-fabric/blob/f8ff37722bbf33b8b1f29347c15b2d0835b08561/c2me-opts-dfc/src/main/java/com/ishland/c2me/opts/dfc/ModuleEntryPoint.java)) |
| Noisium | block and biome storage, not the functions | 20 to 30% on 1.20.1 — [Modrinth](https://modrinth.com/mod/noisium) (search extract) |
| Fast Noise | storage, palette, fewer allocations | noise stage 1.31x, surface 1.42x in the Overworld on 26.2; 10 to 18% overall on 1.21.11 — [CurseForge](https://www.curseforge.com/minecraft/mc-mods/zfastnoise) |

- C2ME's passes: mask merging, tree normalisation, constant folding, spline specialisation, branch elimination
  ([OptoPasses.java](https://github.com/RelativityMC/C2ME-fabric/blob/f8ff37722bbf33b8b1f29347c15b2d0835b08561/c2me-opts-dfc/src/main/java/com/ishland/c2me/opts/dfc/common/ast/opto/OptoPasses.java)).
  Each node reports the **axes it varies on** (`getVariantAxes` in
  [AstNode.java](https://github.com/RelativityMC/C2ME-fabric/blob/f8ff37722bbf33b8b1f29347c15b2d0835b08561/c2me-opts-dfc/src/main/java/com/ishland/c2me/opts/dfc/common/ast/AstNode.java)).
  That is the information needed to decide that a node is computed once per column.
- Its native maths keeps AVX-512 off by default because it is "generally slower than AVX2" there
  ([ModuleEntryPoint.java, natives-math](https://github.com/RelativityMC/C2ME-fabric/blob/f8ff37722bbf33b8b1f29347c15b2d0835b08561/c2me-opts-natives-math/src/main/java/com/ishland/c2me/opts/natives_math/ModuleEntryPoint.java)).
- Two of these three mods gain by *storage* and allocation work, not by evaluating the functions faster. Ours already writes a flat array and builds storage once (`WG/src/lib.rs`, `fill_chunk`).

### Factorio: the closest precedent
- Expressions from mods are "compiled to a noise program": one inlined sequence of operations whose intermediate memory is reused. 2.0 merged constant
  folding into compilation and deduplicated equal expressions through a cache keyed by hash. Results: Nauvis 4.8 to 3.58 ms per chunk, Vulcanus 18.35 to 2.83 ms;
  operations 6,016 to 2,233. Basis noise is about **5x faster on a plain grid** (x = x, y = y), because values are reused across the tile [S] —
  [FFF-390](https://factorio.com/blog/post/fff-390)
- No short-circuit: `if` evaluates every branch. Verbose logs give the number of expressions, operations, registers and an **estimated complexity** [S] —
  [Noise expressions](https://lua-api.factorio.com/latest/auxiliary/noise-expressions.html)
- They tried to extract shared subexpressions automatically across separate procedures and gave up on cost; they inlined everything instead [S] (FFF-390).

### Terra
- Paralithic turns expressions into JVM bytecode: 5.5 ns per call against 5.3 for the best hand-written version and 97 to 332 ns for two interpreters [S] —
  [README](https://github.com/PolyhedralDev/Paralithic). One expression, one point at a time, author's machine. The hand-written version differs because
  Paralithic also simplifies and uses `fma`, which our float rule forbids.
- Terra samples a 4-block lattice and interpolates; its `CacheSampler` is a per-thread general-purpose cache, marked experimental —
  [ChunkInterpolator.java](https://github.com/PolyhedralDev/Terra/blob/05ddc8b8a66e17412670647cce78ef837b091256/common/addons/chunk-generator-noise-3d/src/main/java/com/dfsek/terra/addons/chunkgenerator/generation/math/interpolation/ChunkInterpolator.java),
  [CacheSampler.java](https://github.com/PolyhedralDev/Terra/blob/05ddc8b8a66e17412670647cce78ef837b091256/common/addons/config-noise-function/src/main/java/com/dfsek/terra/addons/noise/config/sampler/CacheSampler.java)

### FastNoise2
- A node tree in which values stay in SIMD registers. 2D simplex: 466 M points/s with AVX2 against 71 for FastNoise Lite (C++, 7820X at 4.9 GHz): **6.5x** [S].
  Each batch returns its min and max [S] — [README](https://github.com/Auburn/FastNoise2),
  [Generator.h](https://github.com/Auburn/FastNoise2/blob/c35d6041ce7efc05bc84e26d762f6a38d2dcc71e/include/FastNoise/Generators/Generator.h)
- **Not usable as is.** Unless `FASTNOISE2_STRICT_FP` is set, it builds with `-ffast-math` or `/fp:fast` —
  [src/CMakeLists.txt](https://github.com/Auburn/FastNoise2/blob/c35d6041ce7efc05bc84e26d762f6a38d2dcc71e/src/CMakeLists.txt). It is also C++ (FFI means `unsafe`). Whether strict mode
  gives equal bits at every SIMD level is [U]. The 14 ns per octave of FastNoise Lite there agrees with our 24 ns upper bound.

### fidget (Matt Keeter)
- Expression graph, deduplicated, then a register "tape". Its batch interpreter is literally `for op in tape { match op { ... for i in 0..size ... } }` —
  [vm/mod.rs](https://github.com/mkeeter/fidget/blob/8ed56fabfd1cc81832832201617622914d36362a/fidget-core/src/vm/mod.rs) (`VmFloatSliceEval`).
- Interval evaluation of a region proves it full or empty, and shortens the tape for its sub-regions: 254 operations to an average of 73 at 32x32 pixels, then 20 at 8x8 [S].
- **Pruning matters more than native code** [S]: brute force on 7,867 expressions, 5.8 s interpreted against 182 ms with the JIT; with intervals and shortening, **6 ms
  interpreted against 4.6 ms** — [Fidget](https://www.mattkeeter.com/projects/fidget/)
- Limits for us [I]: a closed-form expression has no hash-based noise primitive, and a noise's interval is only [-1, 1]. Pruning helps with branches, masks and vertical
  terms, not with noise. Our graphs have tens of nodes, not thousands. Take the ideas, not the dependency.

### Rust crates
- `noiz` 0.4 (built for Bevy) is generic and inlined; its documentation claims platform consistency behind a feature flag and gives no benchmark on the page read —
  [docs.rs](https://docs.rs/crate/noiz/latest). `noise-functions` and `libnoise` also combine noises through types. Types are fixed at compile time, so none of them loads a graph
  from a pack [I]. No maintained Rust crate was found that evaluates a *data-defined* noise graph in batches (one search: weak evidence).

### Databases reached the same answer
- Vector-at-a-time execution divides interpretation overhead by the vector size, usually about 1,024 values so that they fit in L1
  ([Sompolski, Zukowski, Boncz 2011](https://cse.hkust.edu.hk/damon2011/proceedings/p5-sompolski.pdf)). Compiled and vectorised engines end up close to each other
  ([Kersten et al. 2018, as summarised by search; the PDF was not opened](https://ir.cwi.nl/pub/28470/28470.pdf)).
- One of our 32x32 grids is exactly 1,024 `f32` = 4 KiB [I]: a handful of registers fit in a 32 KiB L1 data cache.

## A3. Options compared

For a graph of about 50 arithmetic nodes plus today's 13 octaves, over one chunk column. The 2D stage today is about 0.3 ms. All added costs are [I].

| Option | Added cost | For | Against |
|---|---|---|---|
| Boxed tree, one point at a time | 50 x 1,024 x 2 to 5 ns = 0.10 to 0.26 ms (**+35 to 85%**) | simplest | blocks SIMD; shared nodes need caches |
| Flat program, one point at a time | about half of that | good for single points | same dispatch per point |
| **Flat program, one batch per node** | 50 x 0.1 to 0.4 us = 5 to 20 us (**+2 to 7%**) | dispatch paid 50 times, not 51,200; loops can vectorise; sharing is free | single points need care (A4); both branches of a choice run unless pruned |
| Native code (Cranelift) | near 0 | fastest arithmetic | `unsafe` (forbidden workspace-wide, `Cargo.toml:168`), compile time, a second source of float behaviour; noise dominates anyway |
| Generated Rust | 0 | current speed | not pack data |

## A4. Recommended design

**Compile once, at load.** RON fields, then a typed graph, then checks, constant folding, sharing of equal nodes (hash-consing), removal of nodes nothing reads,
a topological order, register reuse, and finally a `Program`: a flat list of operations.

**The grid belongs to the node, not to a cache.** Each node has a domain, derived from its inputs:

| Domain | Points per chunk column | For |
|---|---|---|
| constant | 1 | settings |
| `coarse2d(n)`, multiples of n in the world | 81 at n = 4, 25 at n = 8 | climate, continents, anything with a long period |
| `block2d` | 1,024 (plus a margin where slopes are needed) | detail, surface, river carving |
| `lattice3d` (4x8x4) | 81 x layers | density, caves |

- An explicit `upscale` node goes from coarse to fine. Nodes sit at world multiples of the cell, as in `density.rs:29-31`, so no seam can appear. Cell sizes divide 32.
- Refuse a coarse node whose shortest octave is under about 8 cells, or warn; the exact factor needs a measurement.
- **Gain [I]**: moving the four climate noises (9 octaves) to a 4-block grid leaves 9 x 81 + 4 x 1,024 = 4,825 octave samples instead of 13,312 (**-64%**). It changes the terrain slightly, so it needs a
  `GENERATOR_VERSION` bump. The first version must keep `block2d` everywhere and reproduce the goldens.
- Cache the coarse grids per chunk column, with a margin for `dither` (up to 16 blocks, `MAX_DITHER`, `crates/game_content/src/worldgen/features.rs:215`): candidate lookups then become interpolations.

**One evaluator for every caller.** Batches take lists of coordinates, not only grids. The chunk column, all 280 feature candidates, far tiles, the map tool and the global map each become one batch.
Single points use the same kernels with a batch of one, so they are equal bit for bit by construction. Today's tests for this stay: `a_column_alone_is_the_lattices_column`, `an_estimate_agrees_with_its_column`.
A coarse node read at scattered points computes its four corners in the same interpolation order, as `Lattice::column_alone` does (`density.rs:199-224`).

**Keep the density contract in the engine.** Packs define named fields (`surface`, `amplitude`, a bounded 3D term, climate values, masks). The engine keeps `(surface - y + 0.5) + amplitude x noise` and its band
(`density.rs:4-25`), on which the exits, seals, features and caves rely. A free 3D density comes later, only with interval-proved bounds.

**Branches.** `select` and `mix` evaluate both sides by default. Skip a side when the batch's actual min and max prove it unused. This is cheap because the values already exist, and tighter than an interval computed from the noise's [-1, 1].

**River fields are inputs.** `river_distance`, `river_level`, `river_width` and `lake_level` come from `Arc<GlobalMap>` as source nodes, filled per batch. The program never searches for rivers itself.
The global map may only read fields that do not depend on river nodes: a cycle check across the two phases, at load.

## A5. Intervals and bounds

Each operation gets an interval version. Uses, in order of value:

1. **Global height bounds at load**, instead of the hand-written `height_bounds` (`column.rs:175-184`). The audit's defect 3 (extreme values wrap the `i32` bounds in release) must be fixed here: finite, bounded intervals, checked
   before the cast.
2. **No NaN or infinity by proof**: `sqrt` needs an input >= 0, `div` a divisor whose interval excludes 0, and every interval must be finite. Otherwise it is a load error naming the node.
3. **Uniform chunks**: min and max of the computed 2D batch, plus the band, as `ColumnData` does today.

Soundness [I]: IEEE rounding is monotone, so evaluating the bounds with the *same operations in the same order* bounds the rounded results too. `column.rs:174` already uses this argument. It holds per operation only: a rewrite
such as `a*b + a*c` to `a*(b+c)` changes the bytes and must never be applied. Correlated inputs (`x - x`) make intervals wide, never wrong; let the author add a `clamp`.

A spline's interval is its end values plus the control values inside, because ours are monotone between points (`spline.rs:5-7`). Smooth minimum, distance and similar shapes need their own rule.

## A6. Determinism

- `+ - * /` and `sqrt` are correctly rounded; `floor`, `ceil`, `round`, `trunc` are exact. `sin`, `exp`, `powf` and others vary by platform, version and even call [S] — [f32](https://doc.rust-lang.org/std/primitive.f32.html)
- Rust specifies the basic operations as IEEE 754 results — [RFC 3514](https://rust-lang.github.io/rfcs/3514-float-semantics.html). So the optimiser may vectorise an elementwise loop but not fuse or reorder it [I]: the results
  would differ. No source read states this about vectorisation explicitly. A summing loop is not vectorised for the same reason.
- **Trap: `f32::min`, `max` and `clamp`.** On +0.0 and -0.0 "either input may be returned non-deterministically" [S] (same page). It matters only where the sign of zero can be seen (division, bit comparison, a persisted
  float). Define the node as `if a < b { a } else { b }`: fully specified, and it is the x86 `minps` rule, so it should still vectorise [I]. `maximum`/`minimum` are nightly-only.
- NaN bits are not deterministic [S]. Point 2 of A5 removes NaN instead of handling it.
- Never `algebraic_*` operations (documented as non-deterministic) nor `mul_add` (exact, but forbidden here and slow without the instruction).
- **Build baseline.** `.cargo/config.toml` sets no `target-cpu`, so x86-64 code uses SSE2: 4 lanes, no gather, no `roundps`. `f32::floor` is then probably a library call that blocks vectorisation [U]; prefer a floor by integer cast. FastNoise Lite looks
  gradients up in a table, which SSE2 cannot vectorise well [I].
- SIMD noise is a separate, later step. AVX2 behind runtime detection needs `unsafe` at the call, which the workspace forbids; a crate such as [pulp](https://docs.rs/pulp/latest/pulp/) wraps it safely. A new noise must give the same bits in
  every width, tested by comparing them, and it changes every world.

## A7. Cost model at load

Count, before generating anything, in **octave-equivalents per block column** (one unit = one 2D octave, about 24 ns [M, upper bound]):

`cost = sum over live nodes of (points in its domain / 1,024) x weight`

First weights, to calibrate: 2D octave 1; 3D octave 2; arithmetic 0.01; spline 0.3; biome search 0.05 per biome. Feature candidates count too: 280 biome lookups per chunk column are 280 / 1,024 x 13 = 3.6 units today.

- Today's terrain: 13 units plus the lattice (under 2).
- Proposed: **warn above 24, refuse above 96**, overridable in `server.ron`. Placeholders: 24 units are about 0.6 ms.
- Hard limits independent of cost: 512 nodes, depth 64, 64 registers, 16 octaves per noise (exists, `game_content/src/worldgen.rs:41`), 64 octaves in total (none today, see the audit).
- Print it as Factorio does: nodes, live nodes, registers, units, and the **five most expensive fields**. Put it in `cargo xtask content-report`.
- Pin the unit count of the shipped pack like `WORK_GOLDEN`: exact, machine-independent, no timing noise.

## A8. What to benchmark first

**Step 0, a profile, half a day.** Add a counter for 2D evaluations by caller (columns, candidates, `beside`, far tiles) and split the cold chunk. If candidates cost about 0.75 ms, add the biome-only path first.

**Step 1, the deciding benchmark** (divan, in `WG/benches`), same 1,024 columns and settings, all outputs compared bit for bit:

| Case | Accept |
|---|---|
| a. `ColumnSampler::sample` as today | reference |
| b. the same formula as a batched program | **<= 1.10 x a** |
| c. the same as a boxed tree per point | expected loser; confirms the choice |
| d. b with 50 more arithmetic nodes | <= 1.10 x b |
| e. batches of 1, 5 and 280 points | per point: 280 <= 1.1 x b, 1 <= 2 x a |
| f. climate on the 4-block grid | <= 0.5 x a |

If b fails, the cause will most likely be allocation or register size, not dispatch. Step 2 is the global map's sampling at 1,024 squared nodes; step 3 the full `worldgen-surface-cold`.

**What this will not fix.** The terrain's 2D stage is about 0.3 ms of a cold chunk. Even at zero cost it would not bring 2.4 to 3.5 ms under 1.5 ms. Candidates, exact anchor columns and entrance descents have to be treated as well.

---

# B. Authoring tools and quality measures

## B1. What others offer

| Tool | Useful idea | Limit |
|---|---|---|
| **Factorio** | The game runs headless: `--generate-map-preview PATH`, `--map-gen-seed-max` for a range of seeds, `--map-preview-size`, `--report-quantities` for counts — [wiki](https://wiki.factorio.com/Command_line_parameters). The Noise Tools mod draws any chosen expression on the preview — [FFF-390](https://factorio.com/blog/post/fff-390) | In 2020 a developer said the command-line preview "uses a bunch of special different logic compared to what the game actually uses" — [forum](https://forums.factorio.com/viewtopic.php?p=505376) |
| **Hytale** | In-game node editor; `/viewport --radius 5` regenerates an area at each edit — [tutorial](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/README). Fields are reused by name (`Exported`/`Imported`) — [density nodes](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/density) | "does not support noise visualization" in the editor — [concepts](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/density-generation-concepts). Authors tune `Cache` capacity and order multiplier inputs by hand (same density page) |
| **misode** | Any density function drawn from the side, from above or in 3D, with a colour map, value under the cursor, new seed; redrawn at each edit; errors shown in place — [DensityFunctionPreview.tsx](https://github.com/misode/misode.github.io/blob/b016d7be5ad61035ae2a8f9cbdee6830eda949b5/src/app/components/previews/DensityFunctionPreview.tsx) | Uses a reimplementation (`deepslate`), which can differ from the game. It has a `range()` for each function, which its min and max use to skip work — [DensityFunction.ts](https://github.com/misode/deepslate/blob/3801402a0ed275cc76ee9095e22bc1c749e331ba/src/worldgen/DensityFunction.ts) |
| **Worldgen Devtools** (mod) | `/reload` of generation data, `/resetchunks`, `/getDensity` at a position, `/chunkprofiling` per step — [Modrinth](https://modrinth.com/mod/worldgen-devtools) | "can probably still corrupt your worlds" |
| **Vintage Story** | `/wgen regen [radius]`, `regenr` (random seed), `pos`, `testmap` as PNG — [wiki](https://wiki.vintagestory.at/List_of_server_commands/wgen) | nothing for rivers on that page |
| **Terra** | profiler commands, pack reload — [command-profiler](https://github.com/PolyhedralDev/Terra/tree/05ddc8b8a66e17412670647cce78ef837b091256/common/addons/command-profiler); [BiomeTool](https://github.com/PolyhedralDev/BiomeTool) shows biomes outside the game | BiomeTool looked dormant (last push 2023-12, from a directory listing) |
| **C2ME** | exports the graph to Graphviz DOT (0.4.0 notes, above) | for developers |
| **Gaea** | Rivers node with few, visual parameters: headwaters (count or **mask**), water, width, depth, downcutting, seed; optional water surface — [Rivers](https://docs.quadspinner.com/Reference/Water/Rivers.html) | documentation for 1.3; offline terrain |
| **World Machine** | Hand-placed rivers and automatic water are complementary; water is its own data type, shown separately — [River device](https://help.world-machine.com/?p=101) (search extract) | same |
| **Houdini** | Flow field gives `flow` (accumulation) and `flowdir` layers to reuse — [Flow fields](https://www.sidefx.com/docs/houdini/heightfields/flowfields.html) (search extract) | same |

What to keep [I]:

- **The preview must be the generator itself**, never a copy. `worldmap` already links the crate.
- **Every named field can be drawn.** The step from "the hills look wrong" to "which field" is where tuning time goes.
- **River settings in the terms an author sees**: how much land feeds a river, width, depth, valley width, meander, a source mask. Not routing internals.
- **Accumulation and water level are layers**, for drawing and for other fields to read.
- Node editor: not now. Text plus a fast preview covers one developer; Hytale's editor still lacks field pictures.

## B2. Build first: the headless world report

**`cargo xtask world-report [--against REV_OR_FILE]`**, on top of the `worldmap` example. One command, no window, one folder in `target/world-report/`:

1. `sheet.png`: 4 seeds in rows, fixed views in columns, **baseline beside candidate**. About 2,000 px wide so an agent reads it in one look.
2. `metrics.json` and a short text table: baseline, candidate, change, band, verdict.
3. `cost`: the units of A7 and the measured time.
4. A non-zero exit when a hard check fails.

Views, all with a scale bar, sea, lakes and rivers in distinct colours:

| View | Scale | Judges |
|---|---|---|
| Whole world, or 32,768 blocks | 32 to 64 blocks/px | continents, basins, where rivers go |
| Region with relief shading | 8 blocks/px | network shape, valleys, lakes |
| Close view, real blocks from above | 1 block/px | banks, width, bends, gaps |
| Cross-sections at three automatically chosen river points | 1 block/px, x4 enlarged | bed, water level, banks, caves below |
| Longitudinal profile of the longest river: bed, water, original ground | 1 px per 4 blocks | falls, water flowing upwards, canyons |
| Oblique shaded view (simple ray march of heights) | - | closest to what a player sees |

The close view and sections must come from `generate`, so they show fluids and carving. The whole-world views use the global map and `estimate`.
Views must be **chosen by rule** (longest river, largest lake, steepest reach, one plain reach), otherwise a sheet shows whatever sits at (0, 0).

`worldmap` lacks today (audit, section G): water level, accumulation, lakes, distance to river, whole-world view, the internal fields, a comparison of two settings, and pack fragments. Fragments matter: a modder's file must be previewed
**merged as the server merges it**.

**Build it before the node graph.** On today's generator it gives the baseline sheet and metrics. The graph's first step must then show *no change at all*, and rivers a change in the river rows only.

Then, in this order:

1. `worldmap --layer field:<name>` for any named field, with min, max and quantiles printed, and `--graph` for a DOT file.
2. `worldmap --watch`: polls the file, redraws at each save, prints errors and keeps the last good picture.
3. F3 lines or a command giving the fields at the player's column (values, biome, distance to river, water level). Server data: rights-checked and bounded like any client request.
4. In-game regeneration, last.

## B3. Hot reload in game

- `world.ron` locks a world's settings at creation (INV-22) and refuses changed ones. Reloading therefore belongs to a **disposable preview world**: a flag set at creation, never on a normal world.
- On a valid change [I]: build the new generator off the tick; swap the `Arc`; clear all caches with it (they live inside `WorldGenerator`, `lib.rs`); drop and resend chunks around the player. Nothing in such a world is saved.
- An invalid file keeps the old generator and reports the error in chat.
- A change upstream of the river network recomputes the global map: 0.33 s of sampling plus routing (not measured) [I]. Hash the fields it reads and recompute only when that hash changes.
- The far view has its own generator (audit, section E): both must swap together.
- Cost: network, light and far tiles are all involved. The report and `--watch` give most of the benefit for far less.

## B4. Error messages

`validate_worldgen` already collects every error and rejects unknown fields with a position (`game_content/src/worldgen.rs`, tests `reports_every_error_at_once`, `unknown_field_is_rejected_with_position`). A graph needs, each with file, field name and path:

| Mistake | Message |
|---|---|
| unknown field | ``field `surface`: input `hils` is not defined; did you mean `hills`?`` |
| cycle | ``fields depend on each other: surface -> valley -> surface`` |
| wrong domain | ``field `surface` is 2D but reads `overhang`, which depends on y`` |
| river cycle | ``field `continent` feeds the river map and reads `river_distance`: `continent` -> `river_distance` -> river map -> `continent` `` |
| possible bad value | ``field `ratio`: the divisor `slope` ranges over -0.2..1.4 and can be 0; clamp it`` |
| too high | ``field `surface` ranges over -80..620, above the world's top 511: `peaks` contributes up to 540`` |
| never used | warning: ``field `old_hills` is not read by any output`` |
| too slow | ``terrain costs 131 units per column (limit 96): `detail` 48, `warp_x` 32, ...`` |
| too fine for its grid | ``field `climate` is sampled every 8 blocks but its last octave is 12 blocks wide`` |

The numbers are examples. Name the largest contributor every time: a range without its cause does not help. Never accept a file that generates flat land silently.

## B5. Automatic checks

No source was found in which a shipped game checks rivers automatically. Hydrology gives the vocabulary: drainage density is stream length over area, and Horton-Strahler ratios are roughly constant in natural basins
([Tarboton et al.](https://hydrology.usu.edu/dtarb/hp91.pdf), search extract). GRASS computes them with
[r.stream.stats](https://wgbis.ces.iisc.ac.in/grass/grass8/manuals/addons/r.stream.stats.html). One review reports that the bifurcation ratio hardly varies between environments, so it catches broken networks, not dull ones
([Smart 1978](https://pdodds.w3.uvm.edu/files/papers/others/1978/smart1978a.pdf), search extract).

**Hard checks: any failure is a bug.** On the map:

1. Every river node reaches the sea, a lake with an outlet, or a declared endless basin. **Dead ends = 0.** No cycles.
2. The water level never rises downstream; a lake has one level; the bed is below the water.
3. Two rivers meet only at a node (no crossing without a confluence). Width does not shrink downstream, except by a declared rule.

On generated blocks, around chosen reaches:

4. Water along a reach is connected (flood fill from source to mouth). This catches gaps at chunk borders and where the 3D density rises above the bed.
5. No generated fluid can flow (`no_generated_fluid_can_flow`, extended to levels above the sea).
6. No cave, entrance or feature opens the bed; tops match `column_tops`; the result does not depend on chunk order.

**Bands: outside means "look at it".** These starting values are design guesses, not sourced. Set the real ones from the first sheets the owner accepts, over at least 8 seeds:

| Metric | Computation | Start |
|---|---|---|
| Land within 256 blocks of fresh water | distance transform on the map | 30 to 60% |
| Median distance from land to fresh water | same | 200 to 500 blocks |
| Drainage density | river length / land area | 1 to 2 blocks per 1,000 blocks² |
| River length, source to mouth | per main stem: median, p90, longest | median > 800, longest > 4,000 |
| Very short rivers | share under 200 blocks | < 10% |
| Lakes | share of land; count; largest | 1 to 4%; largest < 25% of lake area |
| Bed slope | drop per 100 blocks: p50, p95; falls over 3 blocks per km | p50 < 1 |
| Valley depth | original ground minus water: p50, p95 | p95 < 40 |
| Sinuosity | length / straight distance, per reach | 1.1 to 1.8 |
| **Direction bias** | histogram of reach directions; share at multiples of 45° | no peak above 2x the mean |
| Distance between crossings | along a river, gaps between fordable points (depth <= 1, or width a player can jump) | p90 < 600 |
| Confluences | per 1,000 blocks of river | > 0.3 |

- Direction bias deserves its own row: ADR 0016 routes to 8 neighbours, which draws straight diagonals. It is the artefact an eye notices first and other metrics miss [I].
- Textbook relation: mean distance to a stream is about 1 / (2 x drainage density) [not re-read]. The first three rows are thus linked, mostly set by the minimum catchment. Tune that one setting first.
- If the owner wants rivers as obstacles, the crossing distance is the metric that decides, not the count of rivers.

**Terrain variety**: use the existing note's metrics (biome shares, region sizes, height and slope histograms, walkable area). Add three [I]:

- Difference between windows: height range, mean slope and main biome over 512-block windows. The share of windows close to the median window measures monotony.
- What a walk meets: along straight 2,000-block lines, the number of changes (biome, slope class, water, summit). It is nearest to what a player feels.
- Repetition: autocorrelation of height; a peak away from zero reveals a visible period.

**Where they run.** Hard checks on a small map in the normal tests. Bands in `world-report`, on demand, before a settings commit. Do not put bands in CI at first: they would fail on taste. Metrics cannot say that a landscape is beautiful; the sheet is for that, and the
owner still decides in game.

---

# C. Order, risks, open questions

**Order**
1. Counter and profile of 2D evaluations; biome-only path if confirmed (same bytes).
2. `world-report` on today's generator: baseline sheet and metrics.
3. Benchmark of A8, step 1.
4. Graph compiler and batch evaluator reproducing today's formula: goldens unchanged, `block2d` everywhere.
5. Interval bounds, cost model, error messages, `field:<name>`.
6. Global map with river layers and hard checks in the report, before any carving.
7. Carving and water as fields; coarse climate grid (version bump).

**Risks**
- *Two evaluators drift apart* (batch and single point): shared kernels, and tests over random programs.
- *Optimisations change bytes*: only fold constants, share equal nodes and drop unused ones. Fold with the run-time operations.
- *The node set grows into a language*: closed set, no loops, no user functions; a new node needs its interval rule, its cost weight and a test.
- *Old worlds*: settings are stored as text, but a node's meaning is code. Changing one node's behaviour is a `GENERATOR_VERSION` bump.
- *Metrics become the goal*: keep bands wide and look at the sheet.
- *Naming*: engine code may not say "river" (`docs/specs/water.md:25`; `crates/xtask/src/engine_names/game_words.txt:105`); "lake" is not in that list today but is the same kind of word. Pick engine words early, such as `channel`, `basin` and `drainage`.

**Open questions for the owner**
- May the first graph version change terrain slightly for speed (coarse climate), or must it match today's worlds first? Recommended: match first.
- Should rivers be mostly crossed or mostly obstacles? It sets widths, depths and the crossing metric.
- Must a slow pack be refused, or only warned about, on the owner's own server?
- Is a disposable preview world acceptable as the only place for in-game reload?

**Not verified**
- Every estimate of our future costs; the profile claim of A1 above all.
- Whether SSE2 code calls a library for `floor`; whether the compiler vectorises our kernels.
- FastNoise2 strict mode; `pulp` on our toolchain and licence list.
- Gains published by mod authors: self-reported, different versions and machines.
- World Machine, Houdini, Noisium, BiomeTool and the hydrology papers were read only as search extracts.
