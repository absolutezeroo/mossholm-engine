---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Network server and procedural generation.md`, notes `research_notes/Network server and procedural generation/worldgen.md`)
---

# ADR-0015: Pure `game_worldgen` crate, without Bevy, deterministic from the seed

> Direction approved by the owner on 2026-12-07: they asked for the server, the networking and procedural generation, and trust the research. Accepted on 2026-12-23.

> Amendment of 2026-12-22 (ADR 0047, step W4): the generator writes still fluid. With a `sea` in its settings, terrain air at or below `sea_level` holds sources of its fluid in a layer beside the blocks, and nothing generated can flow (caves are sealed from it). Without one, worlds are unchanged.

## Context and problem statement

The demo terrain is currently coded in the client. With an authoritative server (ADR 0002) that pushes chunks (ADR 0014), a server-side world generator is needed: where does it live, what does it depend on, which reproducibility guarantees does it give, which noise library does it use and what is open to packs (ADR 0009)? Creating a crate and fixing its dependencies requires an ADR (`write-adr` skill).

## Decision drivers

- Testability: a pure function `(seed, content, ChunkPos) → ChunkStorage`, testable without a Bevy App or networking.
- Reproducibility: same seed + same content = same world, whatever the order or the parallelism of generation.
- Cost: most of the 32 vertical layers are uniform; the rest must fit in a measured budget.
- Openness to packs, without freezing a public DSL too early.
- Build simplicity: pinned stable toolchain, no C++.

## Considered options

Location:
1. **New `game_worldgen` crate, pure, without Bevy or I/O.**
2. Module of `game_server`.
3. Module of `game_voxel`.

Noise library (versions verified on crates.io on 2026-12-07):
- a. **`fastnoise-lite` 1.1.1** (MIT, no dependencies, last release 2024-03-05), already in `[workspace.dependencies]`: OpenSimplex2, Perlin, cellular, fractals, domain warp, `f64` feature.
- b. `noise-functions` 0.8.5: more active, but its SIMD requires nightly.
- c. `fastnoise2` 0.4.0: SIMD and node graphs, but CMake and a C++17 compiler in the server build.

Openness to packs:
- i. **Data first** (`worldgen.ron`: biomes, settings, spline points), density graph in Rust.
- ii. Public density function graph, Minecraft style.

## Decision

Chosen options: **1, a, i**.

**The crate.**
- `crates/game_worldgen`, pure library: no Bevy, no I/O, no clock, no networking.
- It depends on `game_voxel` (`ChunkPos`, `ChunkStorage`, `BlockId`) and on `game_content` (generation data read from packs). It is used **only by `game_server`**: the client receives chunks and never regenerates anything.
- Planned entry point: a generator built from the seed and the data (`WorldGen` *(planned)*), then `generate_chunk(&WorldGen, ChunkPos) -> ChunkStorage` *(planned)*. The server calls it in `AsyncComputeTaskPool`, never in the tick (INV-09, ADR 0014).
- `cargo xtask deps-check`: `game_worldgen` does not depend on `bevy`/`bevy_ecs`/`bevy_app`, and `game_client` does not depend on `game_worldgen`. These `FORBIDDEN_DEPS` entries arrive with the PR that creates the crate.

**Determinism.**
- Contract: **same seed + same content = same chunk bytes**, whatever the generation order. The identity of a world therefore includes the seed and the pack versions; changing a pack only modifies the chunks generated afterwards.
  - Amended by ADR 0016 (2026-12-07): a chunk is a pure function of (seed, position, content, **global map**). The coarse global map is itself a pure function of the seed and the settings, computed at server start, persisted and read read-only.
- Floats are allowed (only the server generates), but only `+ − × ÷` and `sqrt`: no transcendental functions (`sin`, `cos`, `powf`, `exp`…), whose precision "*varies by platform, Rust version, and can even differ within the same execution*" (`f32` docs). Splines are cubic Hermite (basic arithmetic).
- Position hash: a splitmix64 written in the crate (about ten lines, no dependency). `std::hash::DefaultHasher` is excluded (algorithm not guaranteed stable from one Rust version to the next; known fact, **not re-verified**). No `HashMap` iteration.
- Hash salts come from the feature's **name** (`core:oak_tree`), never from a registry index: adding a pack does not reshuffle the other features.
- `fastnoise-lite` stays behind a small internal facade (a trait of a few lines) so that the library can be changed if profiling requires it. None of these libraries guarantees identical output from one platform to another: the multi-OS goldens are the real check.

**Pipeline: Minecraft 1.18 in miniature.**
- Per 32×32 column: four 2D noises (continentalness, erosion, temperature, humidity) go through **splines** that give a target height and a squash factor.
- The **biome** is the nearest climate point (Voronoi, Luanti style) and only chooses the surface layers; the terrain shape comes from continuous noises, hence no seams at biome borders.
- A 3D **density**, limited to the band near the surface, adds overhangs and cliffs (solid if density > 0). It is evaluated on a coarse 4×8×4 lattice then trilinearly interpolated (405 samples instead of 32,768).
- One `ColumnData` *(planned)* per column (climate, biome, min/max height) is computed once and shared through `Arc` between the vertical chunks, with an LRU cache keyed by `(cx, cz)`.
- **Early exit**: `Uniform(air)` if the chunk is entirely above the column's maximum plus the 3D amplitude, `Uniform(stone)` if it is entirely below, without evaluating any 3D noise.
- Out of the first draft: caves, aquifers, ores, simulated erosion (a global pre-pass would contradict "one chunk = one pure function").
  - Lifted by ADR 0016 (2026-12-07) for the global pre-pass: it becomes a read-only input of each chunk, which stays independent of the generation order.

**Features pulled, never pushed.** For a feature of maximum radius `R`, the world is split into cells; each cell's candidate derives from `hash(seed, salt(name), cx, cz)`. Chunk C walks the cells whose footprint (position ± `R`) overlaps it, recomputes the neighbouring surface height if needed with the pure column functions (never by reading neighbouring chunks), then **writes only its own voxels**. Conflicts are settled by feature priority then by hash, never by "who generated first".

**Data first.** A `worldgen.ron` in the `core` pack, with `deny_unknown_fields` and a validation that collects all errors, like `blocks.ron`: biome table (climate point, surface layers by block **name**, vertical bounds), world settings (sea level, noise parameters, spline points, as plain numbers), later ores and decorations. The density graph stays in Rust. The mod hook will come later, on Luanti's model: a Wasm post-pass per chunk that receives only its own buffer and pure queries (climate, height), never the neighbours (future amendment of ADR 0013).

**Amendment (2026-12-08, step W4 of the "Voxel procedural generation design" report, status Proposed): format and versioning of `worldgen.ron`.**
- File `content/<pack>/worldgen.ron`, parsed by `game_content` (`load_worldgen`) into plain data types (`WorldgenSettings`), without generation logic. `WorldGenerator::new(seed, &settings, &registry)` consumes them and replays the validation.
- Fields: `version` (u32), `sea_level`, `noises` (continentalness, erosion, temperature, humidity, detail, density: `salt` by name, `period` in blocks with frequency = 1/period, `octaves` from 1 to 16, `gain`, `lacunarity`), `splines` (`base_height`, `roughness`: `input` = climate value, `points` = `(x, y)` with strictly increasing x), `density` (`amplitude_scale`, `y_scale`), `biomes` (`name`, climate point, `top`/`filler` by block name). Octave weights, ores, features: added when a step uses them.
- Minecraft-style spline schema (`{coordinate, points}`): nesting (step C2) will widen `y` to "number or spline" without breaking existing files.
- Validation that collects all errors: finite periods > 0, octaves, finite gains and lacunarities, unique and valid salts and biome names, non-empty splines with strictly increasing x, roughness ≥ 0, non-empty biome table (256 at most), blocks known to the registry. `new` also refuses terrain that would go beyond the world's height (a rule of the validation itself since 2026-12-23, audit A76).
- **Amendment (2026-12-08, step C3, ADR 0020)**: the terrain values still in code moved into the file, so the field list above gains four fields: `default_block` (solid terrain below the surface layers, by block name), `shore_block` (top and filler of columns whose top block is at most `sea_level + 1`, by name), `surface_depth` (biome `top` plus `surface_depth - 1` blocks of `filler`, 1 to `MAX_SURFACE_DEPTH` = 32) and `bedrock` (`Option` of `block` by name, `max_layers` 1 to `MAX_BEDROCK_LAYERS` = 32, and the `salt` name hashed into the seed to pick each column's count; `None` = no floor, the floor is then `default_block`). The validation checks these bounds, that the blocks are known to the registry and that the bedrock salt differs from every noise salt. The goldens did not move (the frozen copy received the values the code used to hard-code). Reference: `WorldgenSettings` in `crates/game_content/src/worldgen.rs`.
- **Versioning**: `version` is incremented on every change to the file that changes the generated chunks. A persisted chunk is never regenerated; the version will be recorded with the world when world persistence exists. The goldens run on a **frozen copy** (`crates/game_worldgen/tests/data/worldgen.ron`): tuning the shipped file does not move them, an intended generation change updates the copy and the goldens together, under human review.

**Amendment (2026-12-20, step W5, research `reports/Trees as world generation features.md`, accepted by the owner on 2026-12-20): placed features (trees).**
- **Format**: an optional `features` section of the game pack's `worldgen.ron` (`#[serde(default)]`): a species table (an engine shape kind with bounded integer ranges: a straight trunk, a crown of kind `blob` (layers of shrinking radius, outer corners skipped by a position hash) first; ellipsoid, layered cone and none later; the log and leaves blocks by full state key, `mossholm_survival:oak_log[axis=y]`) and a placement list per biome (species weights, grid cell dividing 32, spread, keep probability, a density noise salted by name for groves, maximum slope, soil block). The engine implements the shape kinds; species and placements are the pack's data (ADR 0039). Validation lists every error: each species' worst-case box at most 32 blocks horizontally from its anchor and below `WORLD_MAX_Y`, cells dividing 32, spacing above the trunk width, probabilities in 0..1, known blocks, unique salts.
- **Pull, never push**: a chunk draws the anchors of the 3×3 chunk columns around its own (one anchor per grid cell, inside its cell, so a 32-block reach is always seen) and writes only its own cells. Every keep or reject test reads only the candidate column's cached `ColumnData` (biome, `Column::height`, slope from neighbouring heights, not on the shore band) and the noises, never another tree. Overlaps merge per cell by priority (log over leaves over air, ties by the candidates' hashes): commutative, so the result is independent of the order chunks and candidates are visited. Trees write only into air (the chunk's terrain is already in its buffer), at or above `Column::height + 1`; plants (G4) come after trees and write only into air.
- **Cache**: a chunk column's own anchors live in its `ColumnData` (level one); the merged view of the 3×3 anchors that reach a chunk column (the trees by vertical extent, and per block column the highest generated sky blocker) is cached beside it (level two), never recomputed per chunk.
- **Early exits and tops**: the global "air above" exit widens by the species' highest reach (`new` refuses a pack whose trees would reach `WORLD_MAX_Y`); the per-column exit reads the merged top. `Column::height` stays the terrain top; `column_tops` returns the highest generated **sky blocker** of each column (ADR 0042: trunks count, leaves that let light through do not), so the server's sky prediction stays exact.
- **Versioning**: with no `features`, the generator's output is unchanged (the frozen copy's goldens do not move, so `GENERATOR_VERSION` does not change); feature goldens run on a second frozen file. Adding trees to the shipped `worldgen.ron` changes its snapshot, so existing worlds are refused at open (`Mismatch::Worldgen`): accepted by the owner on 2026-12-20 while the game is unpublished; the policy for existing worlds is to be decided before any release.

**Amendment (2026-12-20, the caves step, research `reports/Cave biomes and speleothems.md` building on `reports/Voxel cave generation.md`; status Proposed, written by the agent the owner delegated the step to, for the owner's review): caves.**
- **Format**: an optional `caves` section of the game pack's `worldgen.ron` (`#[serde(default)]`), a closed set of engine kinds with bounded parameters, never a density graph in data (this ADR's choice, confirmed: Minecraft's format kept changing through 26.x): a band (`bottom`, `clearance`), an optional region mask (a 2D noise and threshold), shape terms (`tunnels` and `noodles` combined per voxel from two interpolated noises, `chambers` and `pillars` one interpolated noise each, compared per voxel), cave biomes (a climate point, a depth point and a hard depth window below `Column::height`; floor, ceiling and wall covers; decorations) and their decorations (`scatter`, vertical `column`s for speleothems, later lateral formations through the trees' pull). Validation lists every error: finite numbers, ranges, a minimum octave wavelength for node-combined kinds, a band inside the world clearing the bedrock (and the world's lowest layer), a clearance of at least 1, octaves growing finer, at most 32 octaves over all the terms, salts unique with every other salt of the file, known blocks, caps on terms, biomes and decorations, vertical reach at most 32, a work budget per chunk column and an emitter budget per chunk.
- **Carve after stratification**: the surface layers are decided on the terrain alone, then cave air is written; cave floors show `default_block` until a cave biome covers them.
- **Sealed from above**: a column's caves stay below its own density band minus `clearance`, so `Column::height`, `column_tops`, `feature_tops`, the trees' anchors, the spawn and the server's sky prediction do not change. Openings in a lower neighbour's cliff are accepted (sky light lights them); vertical entrances are a later, sited kind that changes the column top explicitly.
- **Early exits stay proofs**: the uniform-air exits are untouched (carving only removes blocks); a uniform-`default_block` exit also needs the chunk to be cave-free: outside the band, masked off, or every lattice cell proved solid from the corner hull of the same stored node values the fill uses.
- **Decorations read only the carved field**: floors, ceilings, walls and gaps are pure predicates of position, so per-cell covers and vertical speleothem stacks need no neighbour chunk (a chunk evaluates its own columns over `[y_min − L, y_max + L]`); lateral formations use the trees' 3×3 pull and commutative merge. Trees and other features write only into terrain air, never into a cave mouth.
- **Versioning**: without `caves` the output is unchanged (`GOLDEN`, `TREE_GOLDEN` hold, `GENERATOR_VERSION` stays); cave goldens run on a third frozen file. Shipping caves in the game pack refuses existing worlds, as trees did; the release policy is audit item D09.

- **Entrances** (step C10, same status): the seal above is opened only by sited entrances (`caves.entrances`): one candidate per grid cell of 32 to 256 blocks, in a chunk column chosen by a hash, kept when its mouth's column is high and gentle enough and its descent finds cave air within `search` blocks below its aim. A descent is a chain of cones between hashed points **inside its chunk column** (no chunk draws its neighbours' entrances), carving only at or below each column's terrain top; it joins the cave field, so decorations see it (they never plug it: a stack stops where it passes, a cone skips its cells; a ceiling above a column's top is open sky, never hung from). A column whose top cell it carves is **breached**: trees never anchor there, and its tops (`column_tops`, `feature_tops`, what the server's sky predicts and the spawn reads) are found in the generated chunks, down from its terrain top, so a breached column never equals its terrain top and the spawn never stands in one. `Column::height` keeps its meaning (the terrain's top): the band, the biomes and the trees read it unchanged.

**Amendment (2026-12-21, the forests step, research `reports/Forest biomes and tree shapes.md` building on `reports/Trees as world generation features.md`; status Proposed, the owner's choices of 2026-12-21 included, for the owner's review): tree shape kinds and forest biomes.** Plan: `docs/specs/forests.md`. *Its shape kinds are superseded (2026-12-21): the owner chose Dynamic-Trees-like branch trees (`reports/Dynamic trees and felling.md`); stage B0 rewrites this amendment for tree programs. Its biomes, the prerequisites measured first and the versioning rule stand.*
- **A closed set of integer shape kinds** grows from W5's `straight` and `blob`, each a pure function of its parameters and a seed: trunks `straight { height, width: 1 | 2 }` and `leaning { height, lean, fork }` (acacia); branches `limbs` (logs leaving the trunk at heights, along one of 8 compass directions, rising by integer steps, each carrying a sub-crown) and `stubs` (short side logs, dark oak); crowns `blob`, `ellipsoid { radius_x, radius_y }` (birch narrow, acacia flat), `cone { radius, height, step }` (spruce, the radius sequence growing by layers), `none`, and a `hang` modifier (leaves hanging under a crown's rim, cherry); roots `none`, `buttress` (jungle giant) and `prop` (mangrove, written only into air and, later, water). A species may also declare a size skew (`base + r^k · range`: most trees ordinary, a few large) and the log's axis states its limbs use. No floats, no trigonometry: directions from a compass table, ellipsoids and cones by integer comparisons (ADR 0007's rules, though the generator may use floats elsewhere).
- **Seeding by counter**: every random choice of a tree is `hash(world seed, species salt, anchor, choice index)`, the index fixed per parameter, so adding a parameter never moves the other draws, and every chunk the tree reaches rebuilds it identically from its anchor.
- **Bounds per kind**: each kind's horizontal reach, height above and below the anchor and cell count are computed at load from the parameters' maxima; the existing caps hold (reach ≤ 32, `MAX_FEATURE_CELLS` per chunk column). Height is no longer bounded by one chunk: a tall tree crosses vertical chunk borders and each chunk draws its own slice from the cached view; the global "air above" exit widens by the tallest species. A 2×2 trunk needs `spread ≤ cell / 2 − 2` so two trunks of one grid never touch.
- **Every leaf within 6 leaf steps of a log** (checked at load on every species' worst case), so leaf decay can later be one bounded search per felled log (N = 6) instead of a stored distance per leaf.
- **Biomes**: forest, birch forest, dark forest, taiga, cherry grove (uplands, by erosion), savanna and jungle join plains (moved drier), desert (moved hotter) and mountains (bare). Mangrove swamp waits for water and mud (owner, 2026-12-21). Giants: dark oak and the jungle giant (owner); the giant spruce later, with podzol. New soil blocks: podzol, snow and coarse dirt (owner). Climate points and noise periods are set from a census of the generator's own climate distribution, not copied numbers. Surface borders stay hard; trees are dithered across them and their species weighted by climate later (the plan's F6).
- **Prerequisites measured first**: cold surface generation became about seven times slower with the oak (the 3×3 view builds full terrain where heights, biomes and tops suffice): fixed before forests cover the land. The mesher draws both faces between two touching leaves: faces between two leaves of the same block are culled, keeping one interior layer (owner, 2026-12-21), measured on a dense-canopy fixture before dark forest and jungle ship.
- **Versioning**: as W5: each stage that changes generated chunks moves the shipped `worldgen.ron` and existing worlds are refused while the game is unpublished; new kinds get goldens on a frozen file that uses each of them.

**Amendment (2026-12-21, forests stage B0, research `reports/Dynamic trees and felling.md`; status Proposed, the owner's choices of 2026-12-21 included): trees are pre-grown programs.** It replaces the shape kinds of the forests amendment above (its biomes, prerequisites and versioning stand).
- **Programs, grown offline.** A species ships in pack data a library of short path programs (a step in one of six directions, a fork, a return: Dynamic Trees' JoCode idea, our own format), grouped by size class, made by an offline grower tool (a signal simulation with seeded hashes and integer arithmetic; its growth logic kits and their parameters are the tool's data, never the game's). Starting size: 8 programs per size class.
- **Pure stamping at generation.** A candidate draws from counter-based hashes of its anchor a size class, a program and one of four rotations; the generator decodes it, thickens it bottom-up by the pipe model (a cell's radius from the integer square root of its children's summed squared radii plus a fixed-point taper), widens the trunk to 2×2 where the species says, stamps its leaf cluster around every twig, and pastes through the existing commutative merge (tree wood above leaves, then radius, then the tree's hash). Every step is a function of (seed, anchor): the pull model holds.
- **Exact bounds.** The validator decodes every program at load, in its four rotations with the cluster stamp, and refuses one past `MAX_FEATURE_REACH`, `MAX_FEATURE_HEIGHT` or the `MAX_FEATURE_CELLS` budget; it checks the topology invariant inside each tree (ADR 0034 amendment) and that every leaf lies within 6 leaf steps of wood.
- **Trees of one wood yield by priority** (the owner's choice): each tree has a priority from its anchor hash; a tree drops the subtree beyond any wood cell that would touch a higher-priority tree's *unpruned* wood of the same wood, then is thickened and leafed again. Deciding against unpruned neighbours avoids chains, so every chunk decides alike. Exact when the species' wood reach R satisfies 3R + 1 ≤ 32 (R ≤ 10), checked by a proptest across chunk borders; this rule is our own derivation. (Corrected on 2026-12-23, audit A82: it forgot the leaves. A chunk may meet a tree by its leaves alone, L blocks past its wood, so 2R + L + 1 + 10 ≤ 32 too, checked at load. No shipped species comes near: the widest is 6 and 3.)
- **The grid stays**: the jittered pull grid of W5, never Dynamic Trees' order-dependent discs; a placement's density may pick the size class.
- **Static trees.** Generated trees are mature and never grow; saplings (after items) grow through stage snapshots of their own program, evaluated when observed (ADR 0029).
- **Engine names are mechanisms** (the owner's rule of 2026-12-21, AGENTS.md invariant 10): the feature format and its generator never say tree, trunk, crown, log, leaves, soil or species. The programs' format and Rust code use the mechanism's words (a feature, its program, a stem and its branching cells, its cover blocks, the ground it stands on, a size class); a tree is the survival pack's use of them, named only in its files. The current schema's tree words (`TreeSpecies`, `TreePlacement`, `Trunk`, `Crown`, `log`, `leaves`, `soil`) are listed as debt in `crates/xtask/src/engine_names/allowed_words.txt` and go when the programs replace it.
- **The oak migrates** to its branching blocks (`oak_branch`) at stage G2; the shipped `worldgen.ron` changes, existing worlds are refused (the owner's policy while unpublished).
- **As built at G2 (2026-12-21).** The libraries live inside `worldgen.ron` (`features.programs`, written by `cargo xtask grow` between its markers): a world keeps the verbatim `worldgen.ron` it was made with, so it keeps its programs and regenerates alike whatever the pack grows later. A kind names its library, a `stem` (a branching block type), a `taper` (the pipe model's area per cell), a `limb_radius` and an optional `cover` (a disc stamped around thin stem cells). Exact bounds come from the decoded programs (`MAX_STEM_REACH` 10). Features yield to each other whatever their stem: a lower feature drops what would touch or take a cell of a higher one's raw stem. The 2×2 widening waits for the kinds that need it (stage F3).

> Summary: in the context of an authoritative server that must generate a large voxel world on several threads, facing the risk of a world that is not reproducible or that depends on the generation order, we choose a pure `game_worldgen` crate, on `fastnoise-lite` behind a facade, with a climate → splines → density pipeline, pulled features and chunk hashes frozen as goldens, to get a generator that is testable, parallelisable and open to packs through data, accepting not to expose the density graph right away.

**Amendment (2026-12-22, water step W10d; status Proposed, for the owner's review): features on roots, along a shore.**
- **A kind may stand on roots**: with a `lift` (0 to 8), its anchor is that many cells above the ground or the sea level, whichever is higher, and its programs may go below their origin (24 cells at most). Roots are ordinary program cells: they yield, thicken and connect as the rest does. Chosen over roots drawn by a rule of the generator, which would need the ground's height in other chunk columns to know where to stop.
- **Roots end at the terrain top of the column they are in**, cell by cell, so the pull rule holds: no chunk asks another where the ground is. They bear no cover.
- **`above_sea`**: a placement may keep only ground heights in a band counted from the sea level. A `lift` requires one, so the highest a feature reaches stays a bound known at load.
- **`shore`**: a biome may have its own shore block, down to a depth under the sea. The shipped mangroves are the jungle's coasts, not a biome of their own: a biome follows the climate alone, which does not know where the sea is.
- **Versioning**: all optional, so the frozen files generate as before; the shipped `worldgen.ron` moves to version 14 and existing worlds are refused.

**Amendment (2026-12-23, `docs/specs/worldgen.md` step M1; status Proposed, the owner asked for an entirely modular generation and found the plan good): the land is made of public 2D fields.** It revisits option ii, refused above, for its 2D half only.
- **Fields.** `worldgen.ron` names 2D functions of the block column in `fields`, built from a closed set of nodes: `const`, `field` (another one, by name), `x`, `z`, `distance`, `noise` (salt, period, octaves, fold, basis, an optional warp), `sum`, `product`, `min`, `max`, `abs`, `clamp`, `spline`, `mix`. They replace `noises`, `splines` and `density`. No script, no cycle, no node that evaluates another field elsewhere.
- **Slots.** The generator reads three climate axes (`climate`) and the shape (`shape`): `height` and `amplitude`, each kept within a declared `range`, and one 3D noise, `overhang`. The 3D stage stays engine code.
- **Why the reasons against a public graph do not hold here.** The proofs that skip uniform chunks need bounds: each node's are computed at load, and a slot is clamped. The cost is known at load: the octaves of the distinct noises behind the slots, 48 at most (the shipped land has 15). Minecraft's format broke on its caching and interpolation nodes: here caching, batches and the lattice stay the engine's own business and never appear in data.
- **Determinism.** Same operations as before (ADR 0007's rules). The smallest and largest of two values are comparisons, since `f32::min` leaves the sign of a zero open. A batch of columns and a single column run the same operations: same bits.
- **Bounds on noises, for every noise of the file.** Period 1 to 1,000,000 blocks, gain 0 to 2, lacunarity 1 to 4, last octave at least 1 block: past these the library's grid coordinates overflow, a panic in a debug build.
- **Versioning.** The shipped land was rewritten with no block changed (the frozen files' goldens hold, `GENERATOR_VERSION` stays). The old sections are not read any more: existing worlds are refused, the owner's policy while unpublished.
- **Other packs (step M2).** A fragment adds fields, replaces one by name, and changes a slot by a list of operations (`scale`, `add`, `raise`, `lower`, each with an optional mask) applied in a fixed order: packs combine without knowing each other and the load order never changes a world. A `biome` node lets a biome shape its land, faded across its border. Of two climate boxes holding a climate, the smaller wins, so a biome added inside another shows.
- **A changed pack no longer refuses a world** (ADR 0020 amended the same day): it keeps generating from its own copy.
- **Surface rules (step M3).** A list of rules decides a column's two surface blocks before its biome and the shore, by biome, height, slope and field. The highest priority wins, then the first name, never the load order. A closed list of conditions and not Minecraft's nested ones: each rule stands alone, so a pack adds or replaces one without rewriting a tree.
- **Every shape in the file (step M4, 2026-12-24; the owner's rule: everything goes through the `.ron` files).** The shapes still in the code (the courses' beds, banks, shores and pools, the outline of cave formations, the turns of the entrances) are settings whose defaults are what the code did: no block changed, no version moved. The code keeps only sizes of chunks and caches, caps on the work, and the rules that keep fluid at rest.
- **Packs change the sea, the courses and the caves (step M4).** Each value by one pack, lists by name, whole parts taken away (`without`); a conflict is refused naming both files, never settled by load order.

**Amendment (2026-12-24, `docs/specs/worldgen.md` step R5; status Proposed, the owner asked for real biomes of the seas): biomes by depth, and scatters.**
- **A biome may say how deep under the sea it lies** (`depth`). A column under the sea takes the nearest climate among those that hold its depth. The land's biomes, chosen as before, never change. Chosen over a fourth climate axis, which would let a sea biome reach the land and the reverse.
- **The relief of the sea floor is made of fields**, never of biomes: a biome of the sea depends on the height, so the height cannot depend on it (`biome` fields refuse one).
- **Scatters**: at most one short stack of blocks per column, decided by the column alone. A feature per plant would cost an anchor, a program and a pruning each, for thousands of plants per chunk column; and a grid of features leaves regular gaps in a meadow. Scatters yield to features and never write where a course runs.
- **Nothing dries, nothing flows**: a block strewn under the sea holds the fluid or is a full cube, checked at load, so the still sea of ADR 0047 holds by construction.
- **Versioning**: all optional, so the frozen files generate as before and `GENERATOR_VERSION` stays; the shipped `worldgen.ron` moves to version 20, and existing worlds keep their own copy.

**Amendment (2026-12-27, `docs/specs/veins.md`; status Proposed, the owner asked for the survival loop to close without commands): veins.**
- **Veins are data** (`veins`): a list of kinds, each a block laid in others, with its heights or depths, size, shape, regions and biomes. Packs add, replace and disable them by salt.
- **Pulled from cubes.** Each cube of space tries one vein per kind, drawn from a hash; a chunk asks the cubes that may reach it (32 blocks at most). Chosen over a 3D noise per ore, which costs every cell of every deep chunk and gives blobs without a size to set, and over veins walked from chunk to chunk, whose result depends on the order.
- **A full cube in the place of a full cube, never the top one**, after the caves: supports, pools, tops and the far view hold by construction.
- **A deep chunk with a vein is no longer uniform**: more memory, more bytes sent, more to mesh. Those without stay so. What it costs is to be measured (`cargo xtask perf gate`).
- **Versioning**: optional, so `GENERATOR_VERSION` stays; the shipped `worldgen.ron` moves to version 21, and existing worlds keep their own copy, without ore.

**Amendment (2027-01-01, `docs/specs/geography.md`, delivery 1; status Proposed, the owner approved the design and the plan): a climate that reads the land, groups of biomes, layers under the top block.**
- **The climate reads the general height of the land**, the one without its hills, and how far the sea is. Height so makes the cold, and a region stays in one piece where each hill would have cut it. No new node: the slots of the climate read other fields. A biome asked alone costs more for it (14 octaves, 6 before); the gates of the plan say how much is accepted.
- **Two reliefs, one way.** The general relief gives the climate, the climate gives the biome, the biome may weigh a local relief of its own. None reads one that comes after it, and the climate may not read a biome (refused at load), so no circle can be written.
- **A biome says the groups it is in** (`tags`), and every list of biomes on the server takes `"#ns:tag"`. A region of another pack gets what was made for its kind by one word. No file of a tag, as blocks and items have: a world keeps the settings its land was made with, and a tag exists once a biome says it. What names biomes from outside the land (creatures, what is given) reads an old world's biomes with the tags of today.
- **Layers under the top block** (`layers`), of a biome or of a surface rule, in place of one filler at one depth for the whole world. At most 31 blocks, so that the air that decides a block is never further than the 32 blocks the generator looked at already.
- **Ruled out**: foothills as a wide band of erosion, which would take 27 % of the land, since a box wins over the points of climate well outside itself; foothills by distance belong to what places find around them (delivery 2). The game's land cut in several files of its own pack: what is in a fragment cannot be changed by another pack's.
- **Versioning**: all optional, so the frozen files generate as before and `GENERATOR_VERSION` stays; the shipped `worldgen.ron` moves to version 24, and existing worlds keep their own copy.

**Amendment (2027-01-01, `docs/specs/geography.md`, delivery 2; status Proposed, the owner approved the design and the plan): fields that read the water, local places, the relief after the water.**
- **A field has a rank**: 0 reads the place alone, 1 a biome, 2 the courses (`course(distance|level|width|mouth)`). A node has the highest rank of those it reads. What the courses are found with must be under 2, the climate at 0, and the load refuses what is not, by name: a circle cannot be written, so none has to be detected while the world is made.
- **A place is a biome without a climate** (`place: (within, where, priority)`): it takes over the part of the regions it is within where its field is above 0. It is a biome in all else, so plants, creatures, skies and sounds needed nothing new. The choice is by priority then by name, never by load order.
- **`course_relief` is a second list of changes of the shape**, asked once the courses are known. The height the courses are found on stays as it was (`height`), and every block is made on the changed one (`land_height`). A `lower` or a `raise` keeps the better of two heights, so the half-way line between two rivers, where `level` and `width` jump, makes no step as long as both are far enough to change nothing.
- **Fields of places cost apart**: 96 octaves in all of them, where the surface rules have 48. A column only asks those of its own region.
- **Ruled out**: places drawn by climate boxes, which cannot follow a river; a place that reads the finished height, which the slot of the height cannot give without a circle: valleys are judged by the ceiling they are given instead.
- **Versioning**: all optional, so the frozen files generate as before and `GENERATOR_VERSION` stays; the shipped `worldgen.ron` moves to version 30, and existing worlds keep their own copy.

### Consequences

- Positive: parallel generation with no lock and no dependency on the order; unit tests and goldens without a Bevy App.
- Positive: uniform chunks, the majority, cost almost nothing; the server can regenerate an untouched chunk instead of storing it (persistence decision to come).
- Negative: one more crate; floating-point drift between platforms remains possible and is only detected by the goldens.
- Negative: `fastnoise-lite` has had no release since 2024-03 (the API of a noise changes little).
- Code and agents: `game_worldgen` row in the map of `AGENTS.md` and in `docs/ARCHITECTURE.md`; `FORBIDDEN_DEPS` of `crates/xtask` extended by the PR that creates the crate; a `crates/game_worldgen/AGENTS.md` to write with the crate (floating-point rules, splitmix64, salts by name); terms added to `docs/GLOSSARY.md` (density, splines, climate, pulled feature, early exit).

### Confirmation

- `cargo xtask deps-check`: no Bevy in `game_worldgen`, no `game_worldgen` in `game_client`.
- insta goldens of chunk hashes on a fixed list of positions (surface, depth, borders, negative coordinates), accepted by a human (INV-15), run under Linux **and** Windows in CI.
- Order-independence test: a chunk generated alone = the same chunk generated after its neighbours in a shuffled order, byte for byte.
- Height continuity across a biome border; equivalence of the coarse lattice to the full computation within a tolerance.
- divan bench: the target of 1 to 5 ms per non-uniform chunk on one core is **a hypothesis** to be confronted with measurement. To be called into question (SIMD noise, `fastnoise2`) if generation dominates the server CPU.

## Pros and cons of the options

### 2. Module of `game_server`
- Pro: no extra crate.
- Con: tests tied to the binary, temptation to use the ECS or I/O, impossible to reuse (preview tool, isolated bench).

### 3. Module of `game_voxel`
- Pro: close to `ChunkStorage`.
- Con: weighs down the lowest crate of the stack with noise and content reading; `game_voxel` does not depend on `game_content`.

### b. `noise-functions` / c. `fastnoise2`
- Pro: SIMD.
- Con: nightly (incompatible with the pinned stable toolchain) / CMake and C++17 in the build, young binding.

### ii. Public density graph
- Pro: maximum power for packs.
- Con: Minecraft's format moved a lot in 2025-2026 (`shifted_noise`, `cache_2d`, `flat_cache` removed, `y_clamped_gradient` renamed): that is the cost of a public DSL.

## Open points and references

- **Windows CI**: the current CI only runs under `ubuntu-latest`. Adding a Windows job for the goldens touches `.github/workflows/`, which requires the owner's explicit agreement.
- **Not verified**: `fastnoise-lite` produces the same output on x86_64 and aarch64; Rust does not contract `a*b+c` into FMA. The multi-OS goldens will settle it.
- `f64` feature of `fastnoise-lite` (requires enabling `std` explicitly): useful if `f32` precision near |x| = 32,768 (about 1/256 of a block) is a problem; otherwise shift the coordinates.
- Size of the `ColumnData` LRU cache, maximum radius of features: to be measured.
- Sources (consulted on 2026-12-07): crates.io (`fastnoise-lite`, `noise-functions`, `fastnoise2`); docs.rs `fastnoise_lite`; Rust `f32` docs; minecraft.wiki *World generation*, *Density function*, *Feature*, *Noise router*; Luanti `doc/lua_api.md`.
