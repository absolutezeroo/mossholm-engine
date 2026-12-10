# Procedural world generation for a voxel MMO server in Rust (late 2026)

Scope: noise libraries, terrain techniques, cross-chunk features, data-driven worldgen, determinism, performance, stylized look. Networking and chunk streaming are out of scope. Research date: 2026-12-07. All crate data comes from the crates.io API, queried that day.

## 1. Noise libraries in Rust (versions, licences, SIMD, determinism)

### Takeaway
`fastnoise-lite` 1.1.1 (MIT) is a reasonable default. It is already in the workspace and is the most-downloaded of the FastNoiseLite-family crates. It has f32 or f64 inputs, domain warp, and no dependencies, but it has had no release since 2024-03. `noise` 0.9.0 is the most-downloaded crate overall. `noise-functions` 0.8.5 is the most actively maintained FNL-style alternative. FastNoise2 (SIMD, node graphs, editor) is only available through a young C++ binding that needs CMake. No crate documents a cross-platform determinism guarantee.

### Cited Findings
- crates.io snapshot (2026-12-07). Columns: crate, latest stable, last update, total / recent downloads, licence.
  - `fastnoise-lite` 1.1.1, 2024-03-05, 263k / 103k, MIT, repo Auburn/FastNoiseLite — [crates.io](https://crates.io/crates/fastnoise-lite)
  - `noise` (noise-rs) 0.9.0, 2024-03-23, 3.13M / 548k, Apache-2.0/MIT — [crates.io](https://crates.io/crates/noise)
  - `noise-functions` 0.8.5, 2026-04-18, 31.5k / 4.4k, MIT OR Apache-2.0 — [crates.io](https://crates.io/crates/noise-functions)
  - `libnoise` 1.2.0, 2025-04-29, 27.9k / 3.8k, MIT — [crates.io](https://crates.io/crates/libnoise)
  - `fastnoise2` 0.4.0 and `fastnoise2-sys` 0.2.0, 2026-01-21, about 8k / 0.8k, MIT — [crates.io](https://crates.io/crates/fastnoise2)
  - `simdnoise` 3.1.6, **2020-05-30** (dormant), Apache-2.0/MIT — [crates.io](https://crates.io/crates/simdnoise)
  - `bracket-noise` 0.8.7, **2022-10-04** (dormant), MIT, part of bracket-lib — [crates.io](https://crates.io/crates/bracket-noise)
  - `worldgen` 0.5.3, 2020-05-25 (dormant), Apache-2.0 — [crates.io](https://crates.io/crates/worldgen)
- The workspace `Cargo.toml` line 55 declares `fastnoise-lite = "1.1"`. That resolves to 1.1.1, the latest version, so the declared dependency is valid. Checked locally in `D:/Developpment/voxel-mmo/Cargo.toml`.
- `fastnoise-lite` 1.1.1 features:
  - `f64`: "Uses `f64`, instead of the default `f32`, X/Y coordinate sampling inputs."
  - `std`: used for `sqrt()`, `trunc()` and `abs()`. It is a default only when no feature is given, so `f64` requires `std` to be enabled explicitly.
  - `libm`: for `no_std`, via num-traits.
  - Noise types: OpenSimplex2, OpenSimplex2S, Cellular, Perlin, Value and ValueCubic, plus fractals.
  - Domain warp: OpenSimplex2-based and basic-grid, through `domain_warp_2d` / `domain_warp_3d`.
  - The docs say nothing about determinism.
  - Source: [docs.rs fastnoise_lite](https://docs.rs/fastnoise-lite/latest/fastnoise_lite/)
- `fastnoise2` (Rust wrapper):
  - Wraps the C++ FastNoise2 library ("node graphs and SIMD") on top of unsafe `fastnoise2-sys`.
  - Building from source needs **CMake and a C++17 compiler**. Prebuilt static libraries can be used instead through `FASTNOISE2_LIB_DIR`.
  - `SafeNode::from_encoded_node_tree` loads node trees exported from FastNoise2's Node Editor (web and desktop versions exist).
  - The repository has 69 commits and 16 stars, and the README makes no reproducibility guarantee.
  - Source: [GitHub Lemonzyy/fastnoise2-rs](https://github.com/Lemonzyy/fastnoise2-rs)
- `noise-functions`:
  - Noise types: OpenSimplex2(s), Perlin, Value, Cell* noises; Fbm, Ridged and PingPong fractals; domain-warped Fbm.
  - Uses f32 only.
  - The `nightly-simd` feature gives SIMD sampling for 2D/3D Perlin, Cell* and Value*. It is nightly-only and may break in minor releases.
  - It uses "static permutation tables or hashing" instead of building a permutation table per instance, which the README says `noise` and `libnoise` do.
  - It publishes no benchmarks.
  - Source: [GitHub bluurryy/noise-functions](https://github.com/bluurryy/noise-functions)

### Inferences
- Lowest-cost path: keep `fastnoise-lite`, enable `f64` (plus `std`) if coordinate precision matters, and wrap it behind a small internal trait so it can be swapped later.
  - f32 inputs near |x| = 32768 have a resolution of about 1/256 of a block. That is probably fine for noise sampled at frequencies of 1/64 or lower, but it argues for `f64` or for offsetting coordinates.
- `simdnoise` and `bracket-noise` look abandoned. `fastnoise2` adds a C++ toolchain (CMake) to the server build and links non-Rust code. The project forbids `unsafe`, but the unsafe code would live inside the -sys crate, which is probably acceptable. Still, it is a heavy choice for a solo developer at this stage. Keep it in mind if profiling shows noise dominates.
- The project's toolchain is pinned to stable 1.100, so the nightly-only SIMD in `noise-functions` is not usable.

### Gaps
- No independent, recent benchmark comparing these crates per 32³ chunk was found. The `noise-functions` README makes claims without numbers.
- None of the crates documents bit-exact cross-platform output. I did not read their source to confirm whether they use only IEEE-exact operations.
- The `noise` 0.9 API and performance were not examined in detail (no fetch).
- Not checked: whether `libnoise` (cookiephone) has SIMD or a published benchmark.

## 2. Terrain techniques (heightmap vs 3D density, climate biomes, caves, aquifers, ores)

### Takeaway
Since 1.18, Minecraft's model is the reference design. Six climate noises select biomes, and some of the same noises (continentalness, erosion, peaks-and-valleys) shape terrain through splines. Terrain itself is a 3D density field (solid where density > 0), with noise caves (cheese, spaghetti, noodle), aquifers and ore veins all expressed as density functions. Luanti's simpler model, Voronoi on heat and humidity with per-biome surface nodes, is a much smaller first step.

### Cited Findings
- **Minecraft biome climate parameters**
  - Overworld biomes come from six parameters: temperature, humidity, continentalness, erosion, weirdness and depth.
  - "Five are horizontal-only." Depth is the only one that varies vertically: about 0 at the surface, increasing by 1/128 per block down.
  - Peaks-and-valleys = 1−|(3|weirdness|)−2|.
  - When no biome interval matches, "the game uses the closest biome interval in the 6D space."
  - Source: [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Minecraft terrain**
  - 3D noise: density above 0 is solid, which allows overhangs.
  - Continentalness, erosion and peaks-and-valleys go through splines to give the terrain height offset and vertical stretch.
  - Source: [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Minecraft noise caves**
  - Cheese: large pockets of open space.
  - Spaghetti: long, narrow tunnels.
  - Noodle: thinner tunnels, usually 1 to 5 blocks wide.
  - Noise pillars can appear inside large cheese chambers.
  - Source: [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Minecraft aquifers**
  - Each empty position is Empty, Flooded or Local fluid level.
  - Below Y=-55 it is always lava; above Y=-10 it is always water; in between it is decided per noise cell.
  - Source: [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Minecraft ore veins** use toggle, ridge and gap noises. The ore-to-filler ratio is between 10% and 30%. [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Minecraft noise router**
  - "The noise router is a collection of density functions."
  - `final_density` decides solid or air.
  - temperature, vegetation, continents, erosion, depth and ridges are used for biome placement.
  - In the 26.3 snapshots, the barrier and fluid-level fields moved under `aquifers`, the vein fields became `ore_veins`, and `initial_density_without_jaggedness` became `preliminary_surface_level` and then `chunk_surface_level` (a 2D function used by aquifers and surface rules).
  - Source: [minecraft.wiki Noise router](https://minecraft.wiki/w/Noise_router)
- **Minecraft generation stages:** structure_starts → structure_references → biomes → terrain (noise, surface, carvers) → features → light → spawn → full. "Incomplete chunks that are temporarily frozen at a step are called proto-chunks." [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Luanti biomes**
  - `heat_point` and `humidity_point` "create 'biome points' on a voronoi diagram with heat and humidity as axes."
  - Heat and humidity average 50 and "vary mostly between 0.0 and 100.0".
  - `weight` scales a biome's Voronoi cell.
  - `vertical_blend` is a "vertical distance in nodes above 'y_max' over which the biome will blend with the biome above".
  - Biomes can be bounded by `y_min`/`y_max` or by xyz cuboids.
  - Source: [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Luanti ores:** the "stratum" ore type creates "a single undulating ore stratum that is continuous across mapchunk" borders. [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Hytale (2020, now marked outdated by Hypixel)**
  - Zones are formed by noisemaps. Thresholds on heightmap noise control features: tweaking them "can turn a winding waterway into river canyons".
  - Layers are noisemaps that set block depth and surface types.
  - Covers are grass, foliage and similar.
  - Prefabs are artist-built; larger prefabs and points of interest are placed with Voronoi noise (about 20% of space in the example).
  - Source: [hytale.com, 2020-06-29](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- **Veloren**
  - The "Geological stage" runs noise (altitude, rock strength, humidity, temperature) and then an erosion algorithm. It outputs an altitude map saved as a `.bin` asset.
  - A "Filling stage" at server start places lakes and rivers.
  - The "Reshaping stage" adds cliffs and caves. "Caves and paths are actually done using the same system, known as the 'way' system", which connects long features across chunks.
  - Source: [Veloren book, Worldgen (WIP)](https://book.veloren.net/internals/worldgen/worldgen.html)
  - Generating a new world "takes around 10-30 minutes". Source: Veloren wiki, as summarised by search ([wiki.veloren.net](https://wiki.veloren.net/wiki/Generating_a_Custom_World)); the page was not fetched directly.

### Inferences
- **Recommended MVP for this project**
  - 2D climate noises per column: continentalness, erosion, temperature, humidity, with optional weirdness.
  - Splines map them to a target surface height and a "squash" factor.
  - Use a 3D density only near the surface band for overhangs and cliffs, then subtract cave noise.
  - This is the Minecraft 1.18 architecture in a reduced form.
  - Y range [-512, 512) = 1024 blocks = 32 vertical chunks. Most vertical chunks will be uniform (all air or all stone), which the palette `Uniform` storage can make nearly free.
- **Biome selection:** use nearest point in an N-dimensional climate space. Luanti uses 2D (heat, humidity); Minecraft uses 6D with intervals.
  - Biome blending at borders: blend the *terrain-shaping* parameters (they come from continuous noise, so terrain is seamless by construction).
  - Only the discrete surface choice is picked per column.
- **Erosion:** a Veloren-style erosion simulation needs a whole-world pre-pass (minutes). A 65,536 × 65,536-block world is large; a coarse map, for example 1 cell per 32 blocks (2048² cells), would be feasible.
  - This conflicts with "pure per-chunk deterministic". It is best deferred, or approximated with noise tricks (ridged noise, erosion-parameter splines).

### Gaps
- Kniberg's "Minecraft terrain generation in a nutshell" (2022) was not fetched; the Minecraft details above come from minecraft.wiki instead.
- Red Blob Games articles were not fetched.
- No source fetched on Minecraft's horizontal biome blending or its 4×4×4 biome-cell (quart) resolution. Treat these as unverified.
- Vintage Story worldgen JSON was not researched (no source fetched).

## 3. Cross-chunk features (trees, structures) and order independence

### Takeaway
Minecraft is not order-independent. Its features "can spill over into neighboring chunks," and the generation order decides conflicts. Luanti generates 80³ mapchunks with an over-generated shell. For order-independent determinism on a sharded or parallel server, the standard technique is *pull-based* placement: each chunk computes which features from neighbouring cells could intersect it, using seeded per-cell hashes, and writes only its own blocks.

### Cited Findings
- **Minecraft features**
  - "Features ... are small decorators generated in each chunk after terrain generation."
  - "When features are generated, they can spill over into neighboring chunks that have been previously generated."
  - "The chunk generation order may determine which of two conflicting features overwrite or suppress the other."
  - Source: [minecraft.wiki Feature](https://minecraft.wiki/w/Feature)
- Minecraft computes structure starts first and records "nearby chunks with structure starts" (`structure_references`) before terrain. [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Luanti mapchunks**
  - A mapchunk is "usually 5x5x5 mapblocks (80x80x80 nodes) and is the volume of world generated in one operation by the map generator. The size in mapblocks has been chosen to optimize map generation."
  - Since 5.15.0, the `chunksize` setting can be a vector.
  - `core.register_on_generated(vmanip, minp, maxp, blockseed)` exposes a chunk area "smaller than the emerged area of the VoxelManip".
  - `blockseed` is a u32 "derived from the block position ... and the world seed ([u64])".
  - The schematic and dungeon docs mention structures that "generate in a neighbor mapchunk and extend out beyond the edge".
  - Source: [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Luanti decorations**
  - Types are "simple", "schematic" or "lsystem".
  - Fields: `place_on`, `sidelen` (noise-resolution division of the mapchunk), `fill_ratio` (decorations per surface node), `spawn_by`/`num_spawn_by`, `place_offset_y`.
  - Flags: `all_floors`, `all_ceilings`, `liquid_surface`, `force_placement`.
  - Source: [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Veloren** uses a world-level "way" system to connect long features such as caves and paths across chunks. [Veloren book](https://book.veloren.net/internals/worldgen/worldgen.html)
- **Hytale** places large prefabs and points of interest on Voronoi cells. [hytale.com 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)

### Inferences
- **Recommended approach (pull-based)**
  - For a feature type with maximum radius R, split the world into a grid of cells (for example 1 candidate per k×k columns).
  - Each cell derives `hash(seed, feature_id, cell_x, cell_z)` to decide the candidate position and its parameters.
  - When generating chunk C, iterate every cell whose candidate footprint (its position ± R) intersects C. Evaluate the candidate, which may need the neighbour's surface height recomputed from the pure column functions, not read from neighbour chunks. Then write only the voxels inside C.
  - Result: order-independent, embarrassingly parallel, and no cross-chunk locks.
  - Cost: some recomputation of neighbour columns. A per-column cache shared by the workers mitigates it.
- **Conflict resolution** must be deterministic: priority by feature id and then by hash, never by "who generated first".
- **Large structures (villages, dungeons):** use Minecraft's two-phase idea. Starts and layouts are computed from region-level hashes, and each chunk asks "which structure pieces intersect me?". Cap structure extent, for example 8 chunks, to bound the work.
- **The data-driven registry fits naturally:** each feature definition declares its max radius, which sets the neighbour search distance.

### Gaps
- No source fetched documents Minecraft's exact decoration-region size (often described as 3×3 chunks). The wiki page fetched did not state it.
- No fetched source documented an existing Rust crate implementing pull-based feature placement.

## 4. Data-driven worldgen: what others expose, and what to make data-driven first

### Takeaway
Minecraft makes almost everything data-driven (density functions, noise settings, biomes, configured and placed features, surface rules) through JSON in data packs. Its format has kept changing heavily in 2025-2026 snapshots, a warning about the cost of exposing a low-level graph DSL early. Luanti exposes biomes, decorations and ores as registration tables plus a threaded Lua mapgen environment for custom code. For a small team: biomes, surface layers, ores and decorations first (Luanti-level tables in RON); keep the density graph in Rust code.

### Cited Findings
- **Minecraft density functions**
  - Stored as JSON at `data/<namespace>/worldgen/density_function`, referenced from noise routers in noise settings.
  - Types include math (`add`, `mul`, `min`, `max`, `clamp`, `abs`, `square`, `cube`, and newer `log`/`pow`/`sqrt`), noise (`noise`, `shift_a`/`shift_b`, `old_blended_noise`), `spline`, `range_choice`, `interval_select`, `domain_warp`, `ore_vein`.
  - `cache`: "If this density function is referenced twice, it is only computed once per block position."
  - `interpolated` interpolates from cells of `cell_size_xz`/`cell_size_y`. It is replaced by `upscale` in 26.4 snapshot 5.
  - Splines have a `coordinate` (a density function) and `points` with `location`, `value` (which can be a nested spline) and `derivative`.
  - Source: [minecraft.wiki Density function](https://minecraft.wiki/w/Density_function)
- **Format churn**, according to the same page:
  - `shifted_noise`, `cache_2d` and `flat_cache` were removed in 26.3-snap10.
  - `y_clamped_gradient` became `gradient` (26.3-snap6).
  - `weird_scaled_sampler` was removed in 26.2-snap5.
  - `cache_once` was renamed `cache`.
  - Source: [minecraft.wiki Density function](https://minecraft.wiki/w/Density_function)
  - The wiki pages also carry merge/update tags. The snapshot naming (26.x) is as stated by the wiki; I have not cross-checked it against Mojang changelogs.
- **Other data-pack-customizable parts:** "custom world generation, noise settings, density functions, and surface rules". Ore vein block types are hardcoded. [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Luanti mapgen environment**
  - "The engine runs the map generator on separate threads, each of these also has a Lua environment."
  - Mods register scripts with `core.register_mapgen_script(path)`, which run in an isolated environment.
  - `register_on_generated` gets a VoxelManip of the chunk only: "Other parts of the map are not accessible."
  - Available classes include `ValueNoise`, `ValueNoiseMap`, `PcgRandom`, `PseudoRandom`, `VoxelManip`.
  - Source: [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Hytale**
  - 2020: systems would be "accessible to modders through extensively customizable configuration files". [hytale.com 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
  - Third-party summaries (not primary) say Hytale's early access ships the older "V1" generator for exploration, while a newer "V2" generator has a node-based editor for creators. [G2A news](https://www.g2a.com/news/game-spotlights/hytale-world-generation-explained-v1-vs-v2-orbis-and-the-future-of-procedural-worlds/), [GamesRadar headline](https://www.gamesradar.com/games/survival/this-new-approach-to-world-generation-will-redefine-the-block-game-genre-hytale-lead-declares-fundamental-shift-in-how-artists-and-game-designers-tackle-minecraft-style-worlds); article body not retrievable.
- **FastNoise2** offers a ready-made "noise graph as data" format: encoded node trees exported from its Node Editor, loadable at runtime. [fastnoise2-rs](https://github.com/Lemonzyy/fastnoise2-rs)

### Inferences
- **Proposed order for a solo developer (RON in packs, in line with ADRs 0009-0013):**
  1. **Biome table.** Climate point (temperature, humidity, plus continentalness/erosion ranges), surface layers (top block × depth, filler block × depth, underwater block), and vertical bounds plus `vertical_blend`, as in Luanti.
  2. **Ores.** Block, host block(s), Y range, count per chunk and vein size, or a "stratum" or blob noise.
  3. **Decorations and features.** Type (single block / schematic / procedural tree), `place_on`, density or noise, biome filter, `max_radius`.
  4. **World/noise settings.** Sea level, noise parameters (frequency, octaves, seed salt) and spline control points, as plain numbers.
  5. **Last:** a general density-function graph (Minecraft- or FastNoise2-like). Minecraft's 2025-2026 churn shows the maintenance cost of a public graph DSL.
- **Mods in wasmtime (server):** follow the Luanti model. A post-pass hook per chunk gets its own chunk buffer plus pure query functions (climate and height at x,z), not neighbour chunks. This keeps determinism and parallelism.
- **Determinism contract:** "same seed + same content = same world". The content hash (pack versions) must be part of the world identity, and changing a pack changes newly generated chunks only.

### Gaps
- Vintage Story worldgen JSON was not researched.
- The Veloren RON worldgen configs were not verified (the book page fetched does not mention them).
- No primary Hytale source on the V2 data format was retrieved.

## 5. Determinism: seeding, hashing, floats, golden tests

### Takeaway
Use integer position hashing (wyhash, xxhash or splitmix-style) with a per-feature salt, and seeded ChaCha for structures. Rust's own docs say transcendental float functions have non-deterministic precision across platforms and Rust versions. Because worldgen runs only on the server and chunks are persisted and streamed, cross-platform float drift matters less than in the predicted sim. It still matters for regenerating unmodified chunks after a toolchain or OS change, and for golden-hash tests in CI.

### Cited Findings
- **Rust std `f32` docs** on functions marked "Unspecified precision" (e.g. `powi`, `powf`, transcendental functions): "The precision of this function is non-deterministic. This means it varies by platform, Rust version, and can even differ within the same execution from one invocation to the next." The same page says "Algebraic operations are non-deterministic" (the `algebraic_*` methods), and that NaN sign and payload results can be non-deterministic. [doc.rust-lang.org f32](https://doc.rust-lang.org/std/primitive.f32.html)
- **`fastnoise-lite`** uses `sqrt()`, `trunc()` and `abs()` from std (or libm under `no_std`). [docs.rs fastnoise_lite](https://docs.rs/fastnoise-lite/latest/fastnoise_lite/)
- **Hash and RNG crates (crates.io, 2026-12-07)**
  - `rand_chacha` 0.10.0, MIT OR Apache-2.0, updated 2026-11-18 — [crates.io](https://crates.io/crates/rand_chacha)
  - `wyhash` 0.6.0, MIT OR Apache-2.0 — [crates.io](https://crates.io/crates/wyhash)
  - `xxhash-rust` 0.8.21, **BSL-1.0** — [crates.io](https://crates.io/crates/xxhash-rust)
- **Luanti** derives a u32 `blockseed` per chunk from block position and the u64 world seed "in a mapgen-specific way". It provides `PcgRandom` and `PseudoRandom` to mapgen scripts. [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)

### Inferences
- **Float use:** keep worldgen float math to +, −, ×, ÷, and probably `sqrt`. IEEE 754 requires these to be correctly rounded; this was not verified against a Rust source in this research.
  - Avoid `sin`/`cos`/`powf`/`exp` in the generator, or use a pure-Rust `libm` implementation consistently. This mirrors ADR 0007, though the constraint is softer here.
  - Spline evaluation (cubic Hermite) needs only basic arithmetic.
- **Per-position hashing:** derive with `hash(world_seed, salt_for(feature_id), x, y, z)` using a fixed algorithm, implemented in-crate (splitmix64 is about 10 lines and needs no dependency).
  - Do not use `std::hash::DefaultHasher`: its algorithm is not guaranteed stable across Rust releases. That property is well known but was not re-verified here.
  - Do not use `HashMap` iteration order, per the project invariant.
- **Salt identity:** salts should derive from the *string* id (`core:oak_tree`), not from runtime registry indices, so that adding a pack does not reshuffle every other feature.
- **Golden tests:** generate a fixed set of chunk positions (surface, deep, border, negative coordinates) with seed S and content C, hash the `ChunkStorage` bytes, and snapshot the hashes with insta. Run them in CI on Windows and Linux to detect float drift.
- **Worldgen does not need bit-exact cross-platform output for gameplay correctness**, because the server persists or streams results and clients never regenerate. Confirming this depends on the streaming design (another researcher's scope). If unmodified chunks are *not* persisted and are regenerated on demand, toolchain drift could cause visible seams between old and new chunks. Persisting generated chunks, or pinning the toolchain (already done), mitigates this.

### Gaps
- No source fetched on whether `fastnoise-lite`, `noise` or `noise-functions` produce identical output on x86_64 vs aarch64.
- No source fetched on the Rust guarantee for automatic FMA contraction. My understanding is that Rust does not fuse `a*b+c` implicitly, but this was not verified.

## 6. Performance: ms per chunk, threading, column caching

### Takeaway
I found no authoritative ms-per-chunk figure for a Rust 32³ generator. The proven patterns are:
- generate in large batches on worker threads (Luanti: 80³ mapchunks, dedicated mapgen threads);
- compute 2D column data once per column and share it across the 32 vertical chunks;
- evaluate expensive 3D density on a coarse grid and interpolate (Minecraft's `interpolated`/`upscale`, cell-based);
- cache repeated subexpressions (Minecraft's `cache`).

### Cited Findings
- **Luanti**
  - Mapchunk size "has been chosen to optimize map generation". [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
  - "The engine runs the map generator on separate threads." [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- **Minecraft performance-related density functions**
  - `interpolated` computes cell corners and interpolates per block. It is replaced by `upscale` in 26.4-snap5.
  - `cache` computes once per position.
  - The removed `flat_cache` computed "once per 4×4 column, at Y=0", and the removed `cache_2d` computed once per horizontal position.
  - Source: [minecraft.wiki Density function](https://minecraft.wiki/w/Density_function)
- **Minecraft proto-chunks:** generation can be paused at intermediate steps. [minecraft.wiki World generation](https://minecraft.wiki/w/World_generation)
- **Veloren:** the world pre-pass (erosion) takes "around 10-30 minutes" for a new world, and larger worlds scale up and are RAM-heavy. Source: Veloren wiki, via search summary ([wiki.veloren.net](https://wiki.veloren.net/wiki/Generating_a_Custom_World)).
- **FastNoise2** is a SIMD noise library with bulk grid generation (`gen_uniform_grid_2d`), as opposed to per-point sampling. [fastnoise2-rs](https://github.com/Lemonzyy/fastnoise2-rs)

### Inferences
- **Column cache**
  - Compute a `ColumnData` per 32×32 column: climate values, biome ids, surface height, plus a guard band for features.
  - Keep it in an LRU keyed by `(cx, cz)` and share it by `Arc` across vertical chunks. Of the 32 vertical chunks, most are trivially uniform (all stone below the min surface, all air above the max), so they skip 3D noise entirely.
  - The min and max surface heights of a column are the key early-out.
- **3D density:** sample on a 4×8×4 (or 8×8×8) lattice and interpolate trilinearly. That is 9×5×9 = 405 samples instead of 32,768 per chunk, about 80× fewer noise evaluations. This is the standard Minecraft trick.
- **Threading:**
  - Generation is CPU-bound and pure, so `rayon` or Bevy's `AsyncComputeTaskPool` fit. `tokio::spawn_blocking` is designed for blocking I/O and is a weaker fit.
  - Inside Bevy, `AsyncComputeTaskPool` plus polling tasks from a system keeps the 30 Hz tick non-blocking (invariant 8).
  - A dedicated rayon pool gives explicit thread-count control.
  - Either way, results must flow back into the ECS through a channel or the polled task.
- **Targets:** I found no source. A plausible engineering budget to measure against (with `divan`/`criterion` benches) is about 1–5 ms per non-uniform 32³ chunk on one core. Treat this as a hypothesis, not a cited figure.
- **Ordering:** generate only chunks requested by the streaming/AOI system, prioritised by distance. That is the streaming researcher's scope.

### Gaps
- No published Rust benchmark (ms per 32³ chunk) was found for any of the noise crates.
- No recent comparison of rayon vs Bevy task pools for worldgen workloads was found.

## 7. Cartoon / stylized look (Cube World, Veloren, Hytale)

### Takeaway
The sourced material is thin. Hytale's 2020 post stresses zones as large themed regions, threshold-based terrain features, artist-made prefabs placed on Voronoi cells, and "covers" for small detail. Its sources say nothing explicit about stylization.

### Cited Findings
- Hytale terrain comes from noisemaps plus thresholds.
  - Layers define surface material depth; covers add grass, foliage, mushrooms and crystals.
  - Hand-made prefabs give "a location's identity". POIs are placed on Voronoi cells, about 20% of space in the example.
  - Zones form the top-level structure.
  - Source: [hytale.com 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- Third-party guides describe Hytale zones as each having "its own biome mix, enemies, prefabs, and difficulty curve". Source: search summary of [allthings.how](https://allthings.how/hytale-zones-explained-ow-orbis-is-carved-up-into-themed-regions), not primary.
- Veloren derives its large-scale structure from an erosion simulation (rivers, lakes) rather than raw noise. [Veloren book](https://book.veloren.net/internals/worldgen/worldgen.html)

### Inferences
These are design heuristics, not sourced:
- Use lower noise frequencies and fewer octaves for smoother, larger forms.
- Use spline-shaped plateaus and terraces, which read well with toon banding and outlines.
- Use large, clearly separated biomes, with wider blend zones on terrain and sharp borders on surface colour.
- Add hand-authored prefabs (as palette-based `.vox` or RON schematics) for identity.
- Keep the noise palette small, which helps the toon renderer too.
- Use a zone layer (Hytale) above biomes as a natural MMO structure, mapping progression and level bands to distance from spawn or Voronoi regions.

### Gaps
- No primary source on Cube World's generation was fetched.
- No primary Hytale 2025-2026 technical blog on the V2 generator was retrieved.
- Nothing was found on stylized-terrain heuristics from an authoritative source.
