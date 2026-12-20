# Carve pure noise caves, then decorate by rule

Mossholm should build its whole cave system as **pure functions of position, carved after stratification and decorated only from the pure field**. Shapes come from a closed set of engine cave kinds evaluated on the existing 4×8×4 lattice (chambers, tunnels, noodles, pillars; controlled entrances and canyons later). Cave biomes are chosen in 3D from depth below the local surface plus the existing climate noises. Decorations (covers, scattered blocks, stalactite and stalagmite stacks, large formations) read only the carved field, never blocks another decoration placed. Every number lives in a new optional `caves` section of the game pack's `worldgen.ron`, validated with every error listed and bounded in work. Every system studied separates shape from contents, but none does both purely. Minecraft 26.4 carves with density terms and then decorates with scans that read the already-decorated world, so its result depends on feature order. Veloren is pure, but it carves column by column, so it has no overhangs inside a tunnel. Hytale's V2 and Luanti decorate floors and ceilings by pattern. Mossholm can take Minecraft's shape vocabulary, Veloren's column-pure decoration rules and Hytale's one-model-per-size speleothems, and still keep its byte-for-byte order test. The first cave step needs no light work: the client's light engine (ADR 0042) already makes caves dark. A band kept strictly below each column's own surface also leaves `Column::height`, the server's sky prediction, tree anchors and the spawn untouched. The real cost is still the loss of uniform chunks. Today **87.6 % of saved chunks are 4-byte uniform blobs**, so the plan is gated by measurements: a harness first, then exact corner-hull proofs and a region mask, then content. Glowing cave blocks cost the client up to 48 KiB of light storage per chunk and need an emitter budget. This report proposes twelve steps (C0 to C11) and splits the open choices into those the agent can take with a stated default and the twelve that wait for the owner, mostly about look, density budget and old worlds.

## Three engines, three ways to keep shape and contents apart

**Minecraft Java 26.4.1** (data version 5141, read from the vanilla data dump on 2026-12-17) is the richest reference for cave *shapes* ([mcmeta version.json](https://raw.githubusercontent.com/misode/mcmeta/data/version.json)). Its overworld final density carves inside the terrain function itself, on the same 4×8×4 cell lattice Mossholm uses. Let S be `sloped_cheese`, the terrain density. Near the surface (S < 1.5625), **only the "entrances" term may carve**, as `min(S, 5·entrances)`. Deeper, three terms combine: cheese chambers, 2D spaghetti and entrances are merged with `min`, and noise pillars add rock back with `max`. Noodles are applied last, outside the interpolation ([mcmeta final_density.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/final_density.json)).

The cheese term is `4·cave_layer² + clamp(cave_cheese + 0.27, −1, 1) + clamp(1.5 − 0.64·S, 0, 0.5)`. The last part is a solidity bias that keeps a rock skin above chambers. The squared `cave_layer` noise has a fast vertical lattice (about 32 blocks), so it confines chambers to sub-horizontal layers; that is where cheese caves get their broad, stratified look. Tunnels use the "two ridged sheets" trick, `max(|a|, |b|) < t`. Noodles interpolate each input noise *before* `abs`/`max`, which is how 1-to-5-block tubes survive a coarse lattice ([mcmeta caves/noodle.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/noodle.json), [Minecraft Wiki: Cave](https://minecraft.wiki/w/Cave)). Pillars are a vertically stretched noise (about 5 blocks across, about 427 tall) counted only above 0.03 ([mcmeta caves/pillars.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/pillars.json)). Nothing in this vocabulary needs trigonometry: it is `abs`, `min`, `max`, `clamp`, squares, cubes and linear gradients, all within Mossholm's float rule.

Canyons are the exception. They remain a **carver**, an agent replayed from seed chunks: probability 0.01 per 16×16 chunk, start y 10 to 67, a tall narrow cross-section (`y_scale` 3) ([mcmeta carver/canyon.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/carver/canyon.json)). The results are 85 to 127 blocks long, usually under 15 wide and up to 62 deep ([Minecraft Wiki: Canyon](https://minecraft.wiki/w/Canyon)). Carvers are replayed over the 17×17 chunks around the chunk being generated ([NeoForged docs](https://docs.neoforged.net/docs/worldgen/chunkgeneration)).

Minecraft's *contents* are where its model stops fitting ours. Cave biomes are ordinary multi-noise entries keyed on `depth`, a gradient of −1/128 per block plus the terrain offset, so about 0 at the surface ([mcmeta depth.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/depth.json)). Dripstone and lush caves target depth 0.2 to 0.9, roughly 26 to 115 blocks below the surface. Each adds one climate range: continentalness 0.8 to 1.0 for dripstone, humidity 0.7 to 1.0 for lush. The deep dark targets depth 1.1 under low erosion ([Minecraft Wiki: World generation](https://minecraft.wiki/w/World_generation)). Two cave biomes newer than 1.18, **sulfur caves and ice caves**, restyle their host rock with 3D noise bands rather than features ([mcmeta sulfur_cave_bands.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/sulfur_cave_bands.json)). Surface layers are kept out of caves by computing a `preliminary_surface_level` from the terrain density without cave terms, which exists "to prevent grass blocks from being placed in noise caves" ([Minecraft Wiki: Surface rule](https://minecraft.wiki/w/Surface_rule)).

Decorations are sprayed through the whole column and then found by **`environment_scan`**: a candidate walks up or down at most `max_steps` (≤ 32, usually 12) through air until it meets a solid block, then steps back one ([Minecraft Wiki: Placed feature](https://minecraft.wiki/w/Placed_feature)). Lush caves place 125 floor moss patches, 125 ceiling patches, 188 cave vines and 62 clay pools per chunk this way ([mcmeta placed_feature/](https://github.com/misode/mcmeta/tree/data/data/minecraft/worldgen/placed_feature)). Those scans read the world as decorated so far, so a feature's result depends on what ran before it.

The 26.x dripstone generators are now **generic "speleothem" features** with a `base_block` and a `pointed_block`, reused unchanged for sulfur spikes and icicles. There are three of them ([mcmeta feature/dripstone_cluster.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/dripstone_cluster.json), [feature/large_dripstone.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/large_dripstone.json)):

| Feature | What it makes | Key numbers |
|---|---|---|
| `speleothem_cluster` | patches of stalactites and stalagmites around a centre | radius 2 to 8, floor-to-ceiling search 12, heights 3 to 6 |
| `large_speleothem` | a cone pair | radius 3 to 16, capped at 0.33 × the local cave height |
| `pointed_dripstone` | single stacks | 192 to 256 candidates per chunk |

**Veloren** (v0.18.0) takes the opposite trade. Each tunnel gives every (x, y) column one vertical air range. The cave biome is computed per column at the tunnel floor from depth plus three 2D noises (humidity, temperature, "mineral"): nine continuous weights, divided by the largest and cubed so one biome dominates. Every decoration is a **per-column height offset** of the floor or ceiling: stalactites, ceiling cover thickening toward the walls, capped floor bumps, basalt steps, hanging glowing drips ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Floating fragments are impossible by construction, and so are overhangs inside one tunnel. Larger props (giant mushrooms, crystal clusters 8 to 48 blocks long) sit on a jittered 24-block point grid and are cancelled where another tunnel cuts their base (same source).

**Hytale**'s official V2 generator decorates through Positions + Scanner + Pattern, with explicit `Floor`, `Ceiling`, `Wall`, `Surface` and `Gap` patterns ([hytalemodding.dev mirror of the official docs](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/patterns)). Its docs warn that the horizontal size of the largest prop largely sets a runtime's performance ([hytalemodding.dev props, search snippet](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/props)). Hytale also marks caves from the surface: ash trees "sample for empty blocks beneath the ground when placed" ([Hytale blog, Jan 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)).

**Luanti** places any decoration "on all floor and/or ceiling surfaces" with the `all_floors`/`all_ceilings` flags. When both flags are set, the two placements are aligned vertically, so stalactite and stalagmite pairs read as one formation ([lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)). Its cave mods (Subterrane, caverealms_lite) still draw decisions from `math.random`, which ties output to generation order ([caverealms_lite functions.lua](https://github.com/Ezhh/caverealms_lite/blob/master/functions.lua)).

| Engine | Shapes | Cave biome input | Floor/ceiling finding | Order-independent? |
|---|---|---|---|---|
| Minecraft 26.4 | density terms on 4×8×4 + carvers | depth (−1/128 per block) + one climate range | `environment_scan` on the decorated world | shapes yes; features no |
| Veloren 0.18 | analytic tunnels, column air ranges | depth + three 2D noises, cubed weights | column offsets inside the air range | yes; no in-tunnel overhangs |
| Hytale V2 | node graph (official), V1 node trees (unofficial docs) | not documented | Floor/Ceiling/Wall/Gap patterns | unverified |
| Luanti + mods | noise tunnels, caverns, random walks | biome `y_min`/`y_max` | `all_floors`/`all_ceilings` | engine decorations by noise; mods no |

**Mossholm can have both properties.** It can carve with Minecraft-style density terms (overhangs, chambers, real 3D) and decorate with Veloren-style rules that read only the pure carved field. Mossholm's generator already guarantees that a chunk is byte-identical whatever the generation order or thread (`generation_order_does_not_matter`, `concurrent_generation_gives_the_same_chunks` in [tests/generate.rs](../crates/game_worldgen/tests/generate.rs)). That rules out Minecraft's scan-the-decorated-world model, Luanti's random streams and any carver that writes into neighbours. It does not rule out Minecraft's shapes, which are already pure.

## Carving fits as a subtraction below each column's own surface

The pipeline today makes the insertion point clear. `fill_chunk` walks each block column top-down with a depth counter that resets on any air, assigning the biome's `top`, then `filler`, then `default_block`. It pastes tree features into the buffer and builds the storage once ([lib.rs](../crates/game_worldgen/src/lib.rs)). Two choices follow, and both are what the owner's design audit (D07) asked for: carve *after stratification*, and test that subtraction first ([MOSSHOLM_AUDIT_CONCEPTION_V4.md, D07](../docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V4.md)).

First, **carve after stratification**. Keep the depth counter driven by the terrain predicate exactly as now, compute the block as now, then write air where the cave predicate holds. Cave floors then expose `default_block` instead of grass. Minecraft solves the same problem with its cave-free `preliminary_surface_level`, and here it costs one extra branch.

Second, **bound the cave band per column** at `band_bottom − 1 − clearance`, where `band_bottom` is the bottom of that column's 3D density band ([density.rs](../crates/game_worldgen/src/density.rs)). Every cave voxel then lies below its own column's top, and five things stay exactly as they are:

- `Column::height`;
- `column_tops` and `feature_tops`;
- the soil a tree anchor reads;
- the server's open-sky prediction;
- the spawn.

This is a **sealed-from-above** guarantee, not a sealed cave. A neighbouring column a few blocks away with a much lower surface can still open the cave in its side. Neighbouring steps of up to 36 blocks are measured today, against `MAX_STEP = 60` ([tests/generate.rs](../crates/game_worldgen/tests/generate.rs)). Now that sky light exists, such cliff mouths are lit at the opening and fade inward, which is the desired look rather than a defect.

**Only two early exits break, and both can stay proofs.** Carving only removes blocks, so the three "uniform air" exits stay exact. The two "uniform `default_block`" exits do not: the global `y_max + depth <= min_height` and the per-column `y_max + depth <= solid_up_to` ([lib.rs](../crates/game_worldgen/src/lib.rs)). The crate already warns that a cave pass must widen them ([game_worldgen AGENTS.md](../crates/game_worldgen/AGENTS.md)). A chunk may then return `Uniform(default_block)` only when it is below the terrain's solid level as today *and* provably cave-free, at one of three levels:

- **cave band**: the chunk lies outside the band;
- **region mask**: its chunk column is masked off (a low-frequency 2D noise);
- **corner-hull proof**: every lattice cell is proved solid.

The proof rests on one fact: trilinear interpolation is a convex combination of the eight corners, so every interpolated value lies within the corners' range. For per-voxel tunnel terms, interval bounds on `|a|` and `|b|` give the same guarantee: a cell can hold tunnel air only if the lower bounds of both are below the threshold. The proof must use **the same stored node values the fill uses**, never re-sampled values, and keep a margin, as the density band keeps 0.5 block today. `solid_up_to` should stay the terrain-only value, with a separate cave-free proof beside it: the field also feeds `lattice_matches_the_per_voxel_density_almost_everywhere` ([column.rs](../crates/game_worldgen/src/column.rs)).

### The lattice choice decides what each kind can draw

Mossholm samples density every 4 blocks in x/z and 8 in y, at world-aligned nodes, so neighbouring chunks share bit-identical border nodes ([density.rs](../crates/game_worldgen/src/density.rs)). The shipped density noise keeps one octave because "the 4x8x4 lattice cannot follow a second" at period 48 ([worldgen.ron](../content/mossholm_survival/worldgen.ron)). Two evaluation modes follow:

- **Node-combined kinds** combine noises at the nodes and interpolate the result. They are cheapest, exactly provable, and blurred to the cell: nothing thinner than about 4 blocks across or 8 tall. They suit chambers, pillars and the region mask.
- **Per-voxel kinds** interpolate each input and combine per voxel. They suit tunnels and noodles, the Minecraft noodle pattern that keeps thin tubes alive.

The per-voxel mode has an invariant of its own. Any other code that evaluates the field at a point (a decoration test, a proof, a spawn check) must call the same interpolation function in the same operation order. Otherwise a decoration anchor can disagree with the filled chunk by one ulp at a threshold. The test-only `Lattice::sample`, which goes "through `column`, so bit-identical", is the pattern to follow ([density.rs](../crates/game_worldgen/src/density.rs)).

Reuse here means reusing the code and the node grid, not the values. `Lattice` should be generalised from the terrain's `DensityNoise` to any salted `(Noise3d, y_scale)` and instantiated per cave noise. Two layouts are possible:

| Layout | Size | Memory | Vertical decorations |
|---|---|---|---|
| Per-chunk lattice | 9×9×5 = 405 nodes per noise, plus one 81-node layer per 8 blocks of vertical margin | no cache | pay for the margin |
| Per-chunk-column lattice, cached beside `ColumnData` | about 4.2k nodes per noise over a 400-block band | about 50 MB for 1,024 cached columns with three noises | free |

That arithmetic comes from the integration notes. For noise cost, FastNoise Lite's 3D OpenSimplex runs at **36.8 million samples per second**, about 27 ns each ([FastNoise2 README](https://github.com/Auburn/FastNoise2)). That is the C++ figure; the Rust port's speed is unverified. At that rate one noise over a per-chunk lattice costs about 11 µs, so lattice sampling is never the bottleneck. **The per-chunk lattice should come first**, with one extra node ring in x/z so wall tests at chunk borders can read x = −1 and x = 32. It matches the "one chunk, one pure function" style and avoids a second 50 MB cache. The per-column cache is worth adding only if a bench shows vertical decoration margins dominating.

### Five shape kinds, each with its own proof

From the techniques studied, five engine kinds cover large cavities, connected tunnels, noodles, pillars and openings. Each has a cheap exact bound, so the early-exit proof stays per kind:

**Chambers ("cheese").** A node-combined term made of a long-period chamber noise plus a squared layer noise with a short vertical period, plus a skin bias near the band top. This is Minecraft's structure, which concentrates chambers into broad horizontal storeys. Luanti's caverns add the second idea: `|n| × min((limit − y)/taper, 1) > threshold` grows chambers to full size over a depth taper ([Luanti cavegen.cpp](https://github.com/luanti-org/luanti/blob/master/src/mapgen/cavegen.cpp)). With a chamber period of 128 blocks or more, two or three octaves stay above the lattice's resolution. That is an inference from the shipped one-octave limit at period 48, and validation should enforce it as a minimum octave wavelength.

**Tunnels ("spaghetti").** Per-voxel `max(|a|, |b|) < t` on two independent salted noises, with Minecraft's rarity trick as an option: sampling a noise at 1/k the frequency while multiplying it by k changes tube spacing without changing tube thickness ([mcmeta caves/entrances.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/entrances.json)).

**Noodles.** The same per-voxel kind with a thin threshold and shorter periods, gated by a third noise so they come in patches. Minecraft's noodles are "usually 1 to 5 blocks" wide ([Minecraft Wiki: Cave](https://minecraft.wiki/w/Cave)).

**Pillars.** A node-combined `max` term that adds rock back inside chambers only, from a noise stretched vertically. Subterrane's warning about formations "going lower" than radius 4, which "can increase the likelihood of 'intermittent' columns with floating sections", gives the validation floor: **pillar cross-sections must not fall below the lattice cell** ([Subterrane README](https://github.com/minetest-mods/subterrane/blob/master/README.md)).

**Region mask.** A 2D low-frequency gate per chunk column with a known output bound. It is the main uniformity dial: clustering caves into regions that are provably empty elsewhere preserves uniform chunks far better than spreading the same volume evenly.

Readability comes from shape rules more than from tuning. Veloren gets flat floors and tall vaults from an asymmetric cross-section (−0.3h to +1.35h) and caps floor bumps at 4 blocks and 20 % of the cavern height ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Minecraft's 2D spaghetti is a horizontal slab whose vertical centre follows a 2D elevation noise ([mcmeta caves/spaghetti_2d.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/density_function/overworld/caves/spaghetti_2d.json)). For Mossholm the equivalent is an optional `floor` on the chamber kind: a slow 2D elevation noise sets a per-column floor plane inside each storey, and cells below it stay solid. The result is a walkable, gently rolling floor under an irregular vault, using only `min`/`max`. A rounded vault comes free from the squared layer term.

Domain warping, `f(p + h(p))`, gives the most organic shapes for two or three extra noise samples per point ([Inigo Quilez, Domain Warping](https://iquilezles.org/articles/warp/)). On the lattice that is affordable: per node, not per voxel. It should be an optional `warp` on node-combined kinds, and its proof must bound the warped noise by its own range, not by the corner hull of an unwarped field.

### Slivers and floating stone are avoided by construction

No shipped engine runs a connectivity cleanup, because removing a floating fragment needs a search that is not chunk-local. Veloren avoids fragments entirely by clamping each decoration inside the column's air range ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Mossholm should do the same with three bounds:

- minimum octave wavelengths for every kind;
- a minimum pillar thickness;
- decorations that write only into cave air, or into solid cells adjacent to it.

Blocks have no gravity in this engine (only blocks with `requires_support` fall), so a rare floating lump is aesthetic rather than a hazard ([game_server AGENTS.md](../crates/game_server/AGENTS.md)). A pure, reach-1 smoothing rule remains possible as a later opt-in kind if worldmap slices show pinholes, for example "a solid cell with five of its six neighbours in cave air becomes air". It is evaluated from the field, so it is order-independent, and the proof dilates by one cell.

### Entrances and canyons come after sealed caves

**Controlled entrances** are a separate later kind because they change what `Column::height` means. Once a cave reaches a column's own top, five things must change together:

- `Column::height` becomes the post-carve top, with a `breached` flag;
- `column_tops` must remain the highest generated *sky blocker* after carving and decoration (a non-occluding stalagmite on a breached floor is solid but not a blocker, [light/sky.rs](../crates/game_voxel/src/light/sky.rs));
- trees must reject breached anchors;
- the spawn must exclude breached columns;
- the server's sky tests must extend into the cave band.

The safest form is a pulled, sited feature rather than a noise breach. One candidate per coarse grid cell is kept by site tests: slope, surface above sea level plus a margin while no water block exists ([ADR 0017](../docs/adr/0017-static-water.md) is still Proposed), and distance from the spawn. Each kept site gets an analytic sloped tube from the surface down to the band, with its direction built from hashed components normalised with `sqrt`. Veloren adds two rules worth taking: no stalactites or ceiling cover within 32 blocks below the surface, and no floor sprites under open sky ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Hytale's ash trees show a cheap landmark: a tree species placed only where a downward probe finds a cave.

**Canyons** fit the same pull model as a Veloren-style graph: jittered nodes on a coarse grid, hashed edges between neighbouring nodes, and a tall narrow distance field around each edge (Minecraft's canyon `y_scale` 3). Each chunk evaluates only the edges whose bounding box meets it. They are rare and visible from the surface, so they belong after entrances.

## Cave biomes and decorations read only the pure field

**Cave biomes should be chosen per cell from depth below the local surface plus the existing 2D climate.** Mossholm's surface biomes already pick "nearest climate point wins (ties: first listed)" over temperature, humidity and erosion, and "a biome only picks surface blocks" ([worldgen.ron](../content/mossholm_survival/worldgen.ron)). Cave biomes should extend exactly that rule:

- each cave biome declares a climate point (temperature, humidity, optionally erosion or a new slow "mineral" noise, Veloren's third axis);
- it also declares a depth point and a **hard depth window** (min, max blocks below `Column::height`);
- the nearest point among biomes whose window contains the cell wins;
- otherwise the cell belongs to the default "plain cave": `default_block` walls, no decoration.

The hard window does the job of Veloren's `underground` factor (zero in the first 80 blocks) and Minecraft's lichen filter (at least 13 blocks below the surface heightmap, [mcmeta placed_feature/glow_lichen.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/placed_feature/glow_lichen.json)): a lush cave never shows up five blocks under the grass. Because depth follows `Column::height`, biome layers follow the terrain, as Minecraft's offset trick intends. Mossholm gets this exactly from its own column data.

A flat horizontal border between two cave biomes would look artificial. A hashed per-cell jitter of the depth by a few blocks dithers it, the trick Minecraft uses for its deepslate transition, a hashed coin flip against a linear ramp between y 0 and 8 ([mcmeta material_rule/overworld/underground.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/material_rule/overworld/underground.json)). Cost stays proportional to cave *surface*, not volume: the biome is evaluated only at cells a decoration might touch (floors, ceilings, walls), a few hundred per mixed chunk, never for the bulk of solid or air.

**A biome chooses materials and decorations, never shapes.** This keeps cave shapes seamless across biome borders and matches the surface rule. A cave biome sets three things:

- `floor`, `ceiling` and `wall` covers: a block and a depth that replace solid cells next to cave air;
- optional rock bands: 3D noise thresholds that restyle the host rock, as sulfur and ice caves do;
- a list of decorations.

The covers replace Minecraft's anchored `vegetation_patch` discs, its most reused cave primitive ([mcmeta feature/moss_patch.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/moss_patch.json)), with a pure per-cell equivalent: "a floor cell is moss where a 2D patch noise exceeds t". That gives the same soft-edged patches with no anchors and no merge.

### Floors, ceilings and walls are pure predicates

Let `solid_t` be the terrain predicate and `cave` the carving predicate:

- a **floor cell** is `solid_t(y) && !cave(y)` with `cave(y+1)`, and the air above it hosts floor decorations;
- a **ceiling cell** is the mirror case, with hanging decorations in the air below it;
- a **wall cell** is a solid cell with cave air in a horizontal neighbour.

Every predicate reads the field one cell away at most, so any decoration test that reads only these predicates and position hashes is order-independent automatically. This replaces `environment_scan` with something strictly better for Mossholm. A scan over the *pure* field ("first floor below p within N") is itself a pure function, so any chunk can recompute it for anchors in neighbouring chunks. Minecraft's scan length (12 steps) becomes Mossholm's vertical reach bound.

Decorations fall into three classes with different reach, which sets both their cost and their place in the plan:

| Class | Examples | Reach | Mechanism | Proof impact |
|---|---|---|---|---|
| Per-cell rules | moss/clay/glow covers, scattered glow blocks, single-cell plants | ±1 cell | decided cell by cell like surface layers | covers that replace solid dilate the cave-free proof by the cover depth |
| Vertical columns | stalactites, stalagmites, hanging vines and drips | one block column, ±L vertically (L ≤ 16 by default, ≤ 32 hard cap) | anchor per floor/ceiling in the column, length = min(hash length, measured air run, L) | the chunk needs the field over `[y_min − L, y_max + L]`; writes only into air |
| Lateral features | large stepped formations, crystal clusters, giant mushrooms | ≤ 32 blocks sideways | the trees' 3×3 pull: grid cells dividing 32, a commutative per-cell maximum by priority then hash | anchors read the field of neighbouring chunk columns |

The second class is the important new idea: **stalactites and stalagmites need no horizontal neighbour at all**. A chunk evaluates the ceilings of its own block columns in `[y_min, y_max + L]` (stalactites hanging into it) and the floors in `[y_min − L, y_max]`. That avoids a `FeatureView` and a 3×3 draw. The per-voxel evaluation then covers 32 + 2L cells per column instead of 32 (about twice the cost at L = 16, by arithmetic), and only in chunks that are not proved cave-free. Conflicts in one gap get a fixed rule. Lengths shrink so a stalactite and a stalagmite leave the gap minus one open, or meet as one column when the gap is shorter than a validated "join" length. Veloren uses the same trick when it scales stalactites by cave width "to prevent stalactites from blocking cave" ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Luanti's aligned floor and ceiling flags make pairs read as one formation ([lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)). Mossholm gets the same effect by deriving the stalagmite under a stalactite from the same column hash.

The third class reuses the trees' machinery unchanged. Its rule, written into ADR 0015, is that "a chunk walks the cells whose footprint (position ± R) overlaps it … then writes only its own voxels. Conflicts are settled by feature priority then by hash, never by 'who generated first'" ([ADR 0015](../docs/adr/0015-crate-game-worldgen.md)). Two things change for caves. A candidate's keep test must read the cave field at its anchor in a *neighbouring* chunk column, so it evaluates a few points straight from node samples through the shared interpolation code. And cave features need a vertical extent beside their horizontal reach. Trees also matter here. If caves are carved before the trees' `paste`, a crown beside a cliff could fill a side cave mouth with leaves ([features.rs](../crates/game_worldgen/src/features.rs)). The default should be "features write only into terrain air", passing the terrain-air mask to `paste`.

### Glowing cave blocks are pure data, and their cost lands on the client

Every engine studied lights caves sparsely. Minecraft's glow berries on cave vines emit 14 and glow lichen 7 ([Minecraft Wiki: Light](https://minecraft.wiki/w/Light)). Veloren turns only 0.5 % to 10 % of speleothem voxels into glowing rock, depending on the biome ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Minecraft keeps even full darkness at about 5 % brightness ([Minecraft Wiki: Light](https://minecraft.wiki/w/Light)). In Mossholm a glowing block is already data. The `light(level, color)` component is per state and coloured, and the shipped `amber_lamp` is exactly a full glowing cube ([amber_lamp.ron](../content/mossholm_survival/blocks/amber_lamp.ron), [game_content AGENTS.md](../crates/game_content/AGENTS.md)). Since ADR 0042 shipped **coloured RGB block light**, each cave biome can own a light colour, such as teal moss glow, amber dripstone lamps or violet crystal, which is the cheapest identity tool a toon look has.

The cost is on the client, so it needs a bound. A chunk whose palette holds an emitting id loses the light engine's "no emitter" fast path. It gets up to three 16 KiB nibble arrays, one per lit channel (**48 KiB**, against "a few bytes" for a dark deep chunk). Arrival costs between 1.1 ms (caves with 100 torches) and the lamp-chunk worst case of 17.1 ms, on the main thread under a frame budget ([ADR 0042](../docs/adr/0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md), [game_voxel AGENTS.md](../crates/game_voxel/AGENTS.md), [ROADMAP B4 row](../docs/ROADMAP.md)). Validation should therefore bound the expected emitters per chunk (chance × candidate cells per biome), and a bench fixture built from *generated* glowing caves should gate any glowing biome. Today's `caves_*` fixtures are synthetic.

Full glowing cubes (crystal blocks, glow-moss blocks) need nothing new. Glowing *plants* (cave mushrooms, hanging vines) depend on G4's plant-rendering ADR, which is still open with its own fourteen decisions ([ROADMAP G4 row](../docs/ROADMAP.md)).

## Speleothems are one block type, flipped, in four tapering parts

Shipped stylised games converge on a small, reusable speleothem model:

- **Hytale** ships `Rock_<Rock>_Stalactite_<Small|Large>` per rock type. Each reuses the parent rock's ordinary block texture, takes a random 90° yaw, needs a full supporting face and flips with `VariantRotation: UpDown`, so one asset serves floor and ceiling ([hytale.isaacguru.com, third-party item database](https://hytale.isaacguru.com/wiki/hytale/Rock_Slate_Stalactite_Large), [Ocean Clay Small](https://hytale.isaacguru.com/wiki/hytale/Soil_Clay_Ocean_Stalactite_Small); unofficial, unverified).
- **Subterrane** registers four nodebox thicknesses, full-height square posts 12, 8, 4 and 2 sixteenths wide, with a random rotation. It writes them only into air, makes stalagmites "blunter than stalactites", and adds fall damage on the two thinnest ([Subterrane features.lua](https://github.com/minetest-mods/subterrane/blob/master/features.lua)).
- **Minecraft**'s `pointed_dripstone` carries `thickness` ∈ {tip_merge, tip, frustum, middle, base}, `vertical_direction` up/down and `waterlogged` ([mcmeta blocks/data.json](https://github.com/misode/mcmeta/blob/summary/blocks/data.json)). Its exact hitboxes were not verified from a primary source.

Vintage Story and Hytale both build speleothems in the parent rock, and a Vintage Story mod exists only to change that to limestone ([VS mod DB](https://mods.vintagestory.at/limestonespeleothems)).

**Mossholm's block system already supports a single-type design with no engine change for shape and support.** One block type per material carries `half` (bottom = stalagmite, top = stalactite) and a 1/16-grid `shape` per state. Three verified behaviours make the flip work:

- `half=top` flips a state top to bottom ([shapes.rs](../crates/game_content/src/blocks/shapes.rs));
- the `requires_support` need turns with the state, so `side: below` on the root becomes a need on the upper face for a hanging state (step B3-5a in the same file);
- placement picks `top` when the player clicks a bottom face, so clicking a ceiling hangs it ([placement.rs](../crates/game_sim/src/placement.rs)).

The support need should be a centred 4×4 area, `requires_support(side: below, area: area([(6, 6, 10, 10)]))`. Every segment at least 4/16 wide offers that area on its end faces, so a thin stack stands on itself, and the attached segment stands on the rock's full face. The existing event-driven cascade then gives Minecraft-like behaviour with no new code: breaking a segment makes everything beyond it lose support and break in turn, "one check at a time" ([game_server AGENTS.md](../crates/game_server/AGENTS.md)). The shipped `oak_shelf` already uses a partial support area, which proves the path ([oak_shelf.ron](../content/mossholm_survival/blocks/oak_shelf.ron)).

| Part | Footprint (1/16) | Height | Role |
|---|---|---|---|
| base | 12×12 | 16 | attached to the rock; reads as part of the wall |
| middle | 8×8 | 16 | repeated along long stacks |
| frustum | 6×6 | 16 | the step before the tip |
| tip | 4×4 (collision); a pointed model for appearance | 12 to 16 | the silhouette's point; a "merged" variant where two tips meet |

These proportions are a proposal in Subterrane's spirit, tapered in four clear steps to suit the faceted low-poly look, not a copy of any game's numbers. A collision box narrower than the selection keeps thin tips from snagging players, while the appearance model carries the point. Long stacks then read as tapering cones: base, middles, frustum, tip.

### Large formations are stepped cones of ordinary rock

Two independent Luanti mods use the same profile for anything taller than about four blocks: a radius-3 disc foundation sunk two nodes into the floor, radius 2 up to 1/5 of the height, radius 1 (a plus shape) up to 3/5, then a one-node shaft ([Subterrane features.lua](https://github.com/minetest-mods/subterrane/blob/master/features.lua), [caverealms_lite init.lua](https://github.com/Ezhh/caverealms_lite/blob/master/init.lua)). Veloren scales stalactites with the chamber, 8 + 0.4 × cavern height, and stalagmites at 0.4 times that ([Veloren cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)). Minecraft caps its large cones at radius 0.33 × the local cave height ([mcmeta feature/large_dripstone.json](https://github.com/misode/mcmeta/blob/data/data/minecraft/worldgen/feature/large_dripstone.json)).

For Mossholm, large formations should be a lateral-class feature that writes full blocks of the biome's rock into cave air as a stepped cone, scaled by the measured floor-to-ceiling gap and capped by a validated radius-to-gap ratio, and topped by a speleothem tip block. Against a 1.8-block player, a one-block piece reads as decoration, a two-to-three-block stack starts to read as an obstacle, and anything taller should be such a cone. This guidance is inferred from the profiles above. Few large formations scaled to the chamber read better than many small spikes. That is the main "beautiful" lever after the chamber shapes themselves.

### Derived thickness keeps the D04-2 rule, stored thickness works today

The one real engine question is where thickness comes from:

- **Stored thickness** (a `thickness` enum property with a shape permutation per value) works today. The generator writes each segment's part, since it knows the whole stack. After edits a stored value can go stale, for example a "middle" shape left as the new bottom, which is cosmetic. It also contradicts the audit rule in force, D04-2: "connections derived, never stored" ([ROADMAP audit table](../docs/ROADMAP.md)).
- **Derived thickness** needs a vertical analogue of `connected`. Today `connected` reads only the four horizontal neighbours ("nothing past y 16", [game_content AGENTS.md](../crates/game_content/AGENTS.md)). The new component would derive base, middle, frustum, tip or merged-tip when read, from the ±Y neighbours of the same group. The mesher's padded sample, `game_sim` collision and support derivation would all have to read ±Y. That is an engine step with an amendment to [ADR 0034](../docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md).

The derived form matches the project's own rule and removes the stale-state class of bug entirely. The stored form is a defensible interim only if the owner wants speleothems before that engine step.

Two smaller choices follow from the invariants and from art direction:

- **Growth.** Minecraft grows dripstone by random ticks, a 1.138 % chance per tick of the tip under a water source ([Minecraft Wiki: Pointed Dripstone](https://minecraft.wiki/w/Pointed_Dripstone)). INV-30 forbids that as a sweep ([INVARIANTS.md](../docs/INVARIANTS.md)). Growth, if ever wanted, must be a bounded catch-up when a chunk is observed or loaded.
- **Material.** The engine does not care. The content default should be a dedicated dripstone material in the dripstone biome and speleothems of the host rock elsewhere, painted to the owner's Hytale-soft rules: low contrast, a slightly lighter wet tip, saturation and emission reserved for crystal and glow variants.

## The configuration should be closed engine kinds with bounded parameters

**Recommendation: a closed set of engine cave kinds with bounded parameters, not a density-function graph in data.** ADR 0015 already weighed the alternative and chose "data first, density graph in Rust". It rejected a public density graph because "Minecraft's format moved a lot in 2025-2026 (`shifted_noise`, `cache_2d`, `flat_cache` removed, `y_clamped_gradient` renamed): that is the cost of a public DSL" ([ADR 0015](../docs/adr/0015-crate-game-worldgen.md)). The research confirms the churn continued:

- 26.x renamed `configured_feature` to `feature/` and `configured_carver` to `carver/`;
- it rewrote surface rules as `material_rule/`;
- it changed the noise fields;
- it moved density functions to single precision in 26.3 snapshot 7 ([Minecraft Wiki: Noise router](https://minecraft.wiki/w/Noise_router)).

A density graph would also weaken the two guarantees this engine depends on most:

- **Proofs.** Early exits would need generic interval arithmetic over arbitrary graphs, which is looser, so fewer chunks would be proved uniform.
- **Work bounds.** They would need node counts and a cost model, and a hostile pack could still pick the worst graph under the caps.

The trees step set the precedent the caves should follow. Species are combinations of engine shape kinds with bounded integer ranges, the engine implements the kinds, the pack supplies the data, and validation lists every error ([ADR 0015 W5 amendment](../docs/adr/0015-crate-game-worldgen.md)). Truly new generation stays with the planned Wasm post-pass, which must then declare a y-range and may not change column tops.

The section would look like this in `worldgen.ron`. Names and ranges are proposals to be fixed by the C1 step and tuned on C0's slices:

```ron
caves: (
    // Caves stay `clearance` blocks below each column's own density band (sealed from above)
    // and above `bottom`; bottom must clear the bedrock layers.
    band: (bottom: -256, clearance: 8),
    region: Some((noise: (salt: "mossholm_survival:cave_region", period: 512.0, octaves: 2, gain: 0.5, lacunarity: 2.0), threshold: -0.2)),
    terms: [
        chambers(noise: (...), layer: (...), threshold: 0.35, taper: 64, floor: Some((noise: (...), depth: 3))),
        tunnels(a: (...), b: (...), width: 0.06, rarity: None),
        noodles(a: (...), b: (...), gate: (...), width: 0.03),
        pillars(noise: (...), threshold: 0.4, min_cells: 1),
    ],
    biomes: [
        (
            name: "mossholm_survival:mossy_caves",
            climate: (temperature: 0.1, humidity: 0.6), depth: (point: 40, min: 16, max: 120),
            floor: Some((block: "mossholm_survival:moss_block", depth: 1, patches: Some((noise: (...), threshold: 0.1)))),
            ceiling: None, wall: None, bands: [],
            decorations: [
                scatter(block: "mossholm_survival:glow_moss", on: floor, chance: 0.02),
                column(block: "mossholm_survival:dripstone", from: ceiling, length: (min: 1, max: 5), chance: 0.03, pair: 0.5),
            ],
        ),
    ],
),
```

Following the W5 pattern, validation runs in two passes. Serde comes first, with `deny_unknown_fields` and positions. `validate_worldgen` then collects every error at paths such as `caves.terms[1].tunnels.width`, with bounds as named constants tied to their messages by `const _: () = assert!(...)` ([worldgen.rs](../crates/game_content/src/worldgen.rs), [worldgen/features.rs](../crates/game_content/src/worldgen/features.rs)). Validation must refuse:

- non-finite numbers, and thresholds or chances outside their ranges (a NaN chance keeps nothing, as in trees: `unit(roll) < chance`);
- node-combined kinds whose shortest octave wavelength falls under the lattice's resolution;
- a `bottom` that does not clear `WORLD_MIN_Y + bedrock.max_layers`;
- a band outside the world;
- salts that collide with any other salt in the file, terrain, bedrock and trees included;
- unknown block names, canonicalised by `with_canonical_blocks`;
- decorations writing a block that does not stand by its own `requires_support`;
- more biomes or terms than the caps;
- vertical lengths over the reach cap;
- **a work budget per chunk column**, the analogue of the trees' `MAX_FEATURE_CELLS` = 65,536, which "bounds the generator's work and memory per chunk column whatever a pack writes" ([worldgen/features.rs](../crates/game_content/src/worldgen/features.rs));
- an expected emitter count per chunk over the client's budget.

Proposed constants are `MAX_CAVE_TERMS` (8), `MAX_CAVE_BIOMES` (16), `MAX_CAVE_DECORATIONS` per biome (16), `MAX_COLUMN_LENGTH` (16, hard cap 32) and `MAX_CAVE_DECORATION_CELLS`. Engine code names no content (INV-16, [ADR 0039](../docs/adr/0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md)): which blocks are moss, dripstone or crystal appears only in the pack's block files and `worldgen.ron`.

**Versioning reuses the W5 recipe:**

1. `caves` is `#[serde(default)]`. Settings without it generate byte-identical chunks, so `GENERATOR_VERSION` stays 1 and both frozen golden sets (`GOLDEN`, `TREE_GOLDEN`) become the regression proof that the refactored `fill_chunk` changed nothing ([tests/generate.rs](../crates/game_worldgen/tests/generate.rs)).
2. A third frozen file, `tests/data/worldgen_caves.ron` (terrain + caves + trees, to test their interaction), carries `CAVE_GOLDEN`. Each chunk is asserted to hold cave air, as tree goldens assert a log.
3. Adding a kind later is additive. Changing an existing kind's code is a `GENERATOR_VERSION` bump.
4. Shipping caves in the game pack's `worldgen.ron` bumps its `version` and makes every existing world refuse to open (`Mismatch::Worldgen`). W5 already took that path for trees ([ADR 0015](../docs/adr/0015-crate-game-worldgen.md)), and the release policy for existing worlds is the owner's open audit item D09 ([ROADMAP](../docs/ROADMAP.md)).

## Light, spawn and supports barely move; streaming and meshing pay the bill

**Light needs no cave code for sealed-from-above caves.** ADR 0042 makes sky light fall without loss through cells that let it pass, then spread like block light. Sky light also scales the toon model's ambient and sun terms ("a cave is dark"). The server sends only an open-sky mask predicted from `column_tops`, "exact for generated terrain" as long as every generated solid is a blocker or is counted ([ADR 0042](../docs/adr/0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md), [sky.rs](../crates/game_server/src/world/sky.rs)). Cave air below every column's own top changes none of that.

Light does create two obligations. The sky tests currently compare predictions with generated blockers only from two layers below the surface to three above ([sky/tests.rs](../crates/game_server/src/world/sky/tests.rs)); they must extend into the cave band once entrances can breach a column. And non-occluding decorations (speleothems, plants) on a breached floor must never enter `column_tops`. The earlier report's plan to wait for B4 before entrances, and its interim camera-based darkening, are now moot: B4 is done.

**Spawn and supports are unchanged by sealed caves and need tests rather than code.** The spawn picks the nearest column whose feature tops equal its terrain top and stands on `Column::height` ([spawn.rs](../crates/game_server/src/world/spawn.rs)), which sealed caves never carve. Entrances add a "not breached" predicate and a spawn test beside `spawn_avoids_the_trees_and_takes_the_nearest_clear_column`. Supports follow ADR 0038: the generator never writes a block that does not stand, and a generated chunk's interior is not judged when it loads ([ADR 0038](../docs/adr/0038-lost-support-checks-are-rebuilt-when-chunks-load.md), [game_worldgen AGENTS.md](../crates/game_worldgen/AGENTS.md)). The existing `tests/supports.rs` covers only the three chunk layers around the spawn column's surface ([tests/supports.rs](../crates/game_worldgen/tests/supports.rs)). A speleothem defect would pass it, so it needs a sibling over the cave band of the cave fixture, borders judged against generated neighbours.

**Streaming and persistence are where caves cost.** The measured world holds 47,125 chunks in 4.6 MB, about 1 MiB per 10,000 chunks. Of its compressed blobs, **87.6 % are 4-byte uniform chunks**, the mean non-uniform blob is 436 B, and none exceeds 1,686 B ([s4b10_measurements.md](../research_notes/Chunk%20persistence%20S4b/s4b10_measurements.md)). Every chunk sent is also saved, and the interest cylinder (R = 8, H = 4, 1,773 chunks) streams four layers below a player on the plains ([game_server AGENTS.md](../crates/game_server/AGENTS.md)). Caves therefore multiply generation time, wire bytes and disk bytes together.

One external benchmark of 32³ chunks found a median underground chunk of 3,454 B gzipped, against 1,960 B for a surface chunk ([cstsolution](https://cstsolution.com/blog/storing-a-voxel-world/)). That is a different encoding, so Mossholm must measure its own. It does suggest noisy cave walls with covers, ores and decorations can approach the **4,062 B SQLite overflow threshold** flagged by the persistence study ([Chunk persistence S4b](Chunk%20persistence%20S4b.md)). The geometry is unforgiving: the non-uniform share is the cave volume dilated by the chunk size, so the region mask, not the threshold, is the dial that keeps uniform chunks. Generation itself runs off the tick on the server's own pool (`generation_threads`), so INV-09 and INV-30 are not at risk. Only the fill rate at the edge of explored land drops. Today's reference is `forest_cold` at 3.2 to 4.1 ms against `surface_cold` at 0.43 to 0.66 ms ([game_worldgen AGENTS.md](../crates/game_worldgen/AGENTS.md)).

**Meshing needs cave culling as soon as caves exist.** A cave chunk and its face neighbours lose `mesh_known_empty`, the uniform-storage shortcut ([game_voxel AGENTS.md](../crates/game_voxel/AGENTS.md)). Speleothems and plants add per-block shaped geometry that greedy cube faces never had. Mojang's Pocket Edition fix still applies: store per chunk which pairs of its six faces connect through open space ("just 15 bits in each chunk"), and walk them by BFS from the camera. That culls **50 % to 99 %** of geometry ([Checchi, Advanced Cave Culling](https://tomcc.github.io/2014/08/31/visibility-1.html)). Mossholm can compute the connectivity on the client inside the mesher task, chunk-locally, with no protocol change. That is roadmap item P8, which depends on Caves ([ROADMAP](../docs/ROADMAP.md)).

Underground fog and the darkness floor are art direction, not engine work, and the underground `DistanceFog` colour is specified nowhere. A per-cave-biome fog tint has a hidden cost: the client never receives the seed nor generates terrain (INV-21), so it cannot know a cell's cave biome without a protocol change, or a guess from blocks and light. It belongs after the owner has seen caves in the game.

## Twelve steps from harness to glowing grottoes

Each step is one branch of about 400 lines with its tests, its K0 measurements before and after, and its documentation updates (ADR 0015 amendment, GLOSSARY entries such as "cave band", "region mask", "cave biome" and "carve after stratification", the crate `AGENTS.md` early-exit bullet, ROADMAP). The order follows the dependencies: measure before carving, prove before content, sealed before open.

| Step | What | Key tests (written first, seen failing) | Measurements |
|---|---|---|---|
| **C0** Harness and preview | `game_worldgen` example or bench counting uniform/paletted chunks per layer over 32×32 chunk columns, a compressed-size histogram, a horizontal-slice `worldmap` layer (audit O07's preview); no generation change | counts on a tiny fixed area | baseline uniform share per layer, sizes |
| **C1** Settings | `CaveSettings` and kinds in `game_content`, validation with every error listed, the frozen `worldgen_caves.ron`; no chunk change | one test per validation error and path; missing `caves` parses to empty; snapshot round-trip; NaN refused; salt collisions with trees refused | none |
| **C2** Carve pass | generalised `Lattice`, per-chunk cave lattice with a node ring, carve after stratification, per-column sealed band, narrowed deep exits, `tunnels` kind | `GOLDEN`/`TREE_GOLDEN` unchanged; `early_exits_agree_with_the_full_fill` over the cave band with the real `feature_view`; layers test with a cave arm; `column_tops`, surface continuity, order and concurrency tests on cave chunks; cave air only inside the band | ns per chunk: band-rejected, sparse, dense |
| **C3** Proofs and region mask | corner-hull proof per kind, whole-chunk `Uniform`, region mask in `ColumnData` | proptest "no cell proved solid holds cave air in the reference fill"; agreement test asserts band-rejected, masked, proved and mixed chunks all occur; mutation check (a broken proof fails the suite) | uniform share before/after |
| **C4** Chambers, noodles, pillars | node-combined chambers with layer term, taper and floor option; `noodles`; `pillars`; owner reviews slices and a flight | same suite; pillar minimum enforced; F07-A border triplets −33/−32, −1/0, 31/32 against a no-shortcut reference | uniform share, bytes per streamed cylinder, `cave_cold` |
| **C5** Cave culling (P8a, P8b) | 15-bit face connectivity in `game_voxel`, client BFS in the mesher task | proptest against brute-force flood fill; headless sealed/opening/ravine cases | `fly-bench` above and below ground, visible chunks |
| **C6** Cave biomes and covers | depth-window biome selection, floor/ceiling/wall covers, rock bands, `scatter` of full-cube blocks (glow moss block, crystal block) | proof dilated by cover depth (a cover under a cave-air chunk above); biome border dithering is pure; supports test over the cave band | emitters per chunk; client arrival on a generated glowing fixture |
| **C7** Speleothems | the derived vertical thickness component (ADR 0034 amendment) or the stored interim, the speleothem block family, the `column` decoration with gap rules | anchor above/below the chunk (vertical pull); stalactite meets stalagmite in one gap; a stack crossing a chunk border vertically; breaking a segment drops the rest (server) | ns per chunk at L = 16 |
| **C8** Lateral formations | stepped cones and crystal clusters through the trees' 3×3 pull with vertical extent | priority-then-hash merge is commutative; anchor tests read neighbour fields bit-identically | `cave_cold` vs `forest_cold` |
| **C9** Glowing plants | cave mushrooms, hanging vines, after G4's plant ADR | per G4 | per G4 |
| **C10** Controlled entrances | sited sloped tubes, `breached` columns, `column_tops` after carving, trees and spawn exclude breached columns, Veloren-style decoration fade near the surface | sky prediction equals generated blockers in the cave band; never a spawn in a breached column; no entrance below sea level plus margin | uniform share near the surface; owner's visual check |
| **C11** Canyons, then later layers | graph-style canyons; flooded caves with water (ADR 0017); ores with I1; graph caves with the global map (ADR 0016) | per feature | per feature |

The test plan follows PITFALLS: write the failure modes first, give every new rule a mutation check, and remember that "a property test must check something its generator does not already guarantee" ([PITFALLS.md](../docs/PITFALLS.md)). The failure modes specific to caves are these:

- a chunk proved uniform that holds cave air;
- a cover replacing rock in a chunk with no cave air of its own;
- a decoration whose anchor lies in the chunk above or below;
- two decorations sharing one gap;
- a stack crossing a vertical chunk border;
- a cave touching bedrock (refused by validation);
- a pack with a huge decoration budget (refused);
- a NaN threshold;
- a decoration test that re-samples instead of reusing the fill's nodes, so one ulp flips a threshold;
- generation order and thread count.

Goldens move only through the new frozen file, and every snapshot change is flagged for human review (INV-15).

**Performance targets** are proposals anchored on today's measurements. The owner should confirm them once C0's baseline exists:

| Metric | Today | Target |
|---|---|---|
| Chunk outside the band or masked | uniform exit, tens of ns (`uniform` bench) | unchanged |
| Chunk inside the band, proved cave-free | n/a | ≤ 50 µs (lattice + proof; about 33 µs for three noises at 27 ns per sample, unverified for the Rust port) |
| Mixed cave chunk, warm | `surface` 0.13 ms | ≤ 0.5 ms |
| Cold chunk with caves and decorations | `forest_cold` 3.2 to 4.1 ms | ≤ 6 ms |
| p95 compressed cave chunk | max 1,686 B today | < 4,062 B (SQLite overflow) |
| Disk and wire bytes per explored chunk | about 100 B | owner's budget after C0 (proposal: ≤ 3×) |
| Client arrival of a generated glowing chunk | 1.1 ms (100 torches) to 17.1 ms (lamp chunk) | ≤ 1.1 ms typical; validated emitter cap |
| Geometry culled underground | none | ≥ 50 %, the low end of Checchi's 50 to 99 % |

## Decisions the agent takes by default, and those that wait for the owner

The owner delegated the cave step. These defaults follow the documents already accepted (ADR 0015, ADR 0042, the D07 audit choice, INV-16/22/30), and the agent will apply them unless told otherwise:

| # | Decision | Default the agent applies |
|---|---|---|
| A1 | Technique set | noise kinds on the lattice (chambers, tunnels, noodles, pillars, region mask); no worms or carvers; canyons later as a pulled graph |
| A2 | Configuration model | closed engine kinds with bounded parameters in an optional `caves` section; ADR 0015 amendment written as Proposed |
| A3 | Surface layers | carve after stratification; cave floors `default_block` until cave biomes cover them |
| A4 | Band | sealed from above at `band_bottom − 1 − clearance` (clearance 8); bottom −256, keeping −256 to −512 for a later deep layer |
| A5 | Cliff-side openings | accepted: they are dark by sky light and need no code |
| A6 | Lattice | per-chunk cave lattice with a one-node ring; a per-column cache only if a bench demands it |
| A7 | Versioning | `GENERATOR_VERSION` unchanged; third frozen file; existing goldens as the regression proof |
| A8 | Decoration model | three reach classes; reads only the pure field; priority then hash; features write only into terrain air |
| A9 | Cave biome selection | nearest point over (depth, temperature, humidity) within hard depth windows, default "plain cave", hashed border dithering |
| A10 | Covers into solid | allowed, with the cave-free proof dilated by cover depth |
| A11 | Speleothem block | one type per material with `half`, four parts on the 1/16 grid, centred 4×4 support need |
| A12 | Bounds and work budget | the constants above, the work budget per chunk column, an emitter cap set from the generated-glow bench |
| A13 | Culling | client-side chunk connectivity (P8), no protocol change; GPU occlusion measured, not assumed |
| A14 | Growth and hazards | no speleothem growth, no tip fall damage |

These wait for the owner, because they are look, gameplay, budget or durability promises, or because an ADR needs the owner's acceptance:

| # | Decision | Options | Recommendation |
|---|---|---|---|
| O1 | Density budget | tune by eye; numeric acceptance | set after C0: minimum uniform share in the top underground layers and maximum bytes per streamed cylinder |
| O2 | The look of chambers and tunnels | approve slices and a flight before the pack enables caves | review at C4 on `worldmap` slices and in the real game |
| O3 | When the shipped pack enables caves | after C4 (shapes only); after C6 (with biomes) | after C6, so caves ship with something to see; this refuses existing worlds, so it needs the D09 policy |
| O4 | Speleothem thickness | derived (ADR 0034 amendment, D04-2 compliant); stored interim | derived; the agent drafts the amendment |
| O5 | Cave biome roster | mossy/lush, dripstone, crystal first; flooded, icy, fiery later | the first three, flooded with water (ADR 0017) |
| O6 | Speleothem material | host rock everywhere; dedicated dripstone in its biome | dedicated dripstone in the dripstone biome, host rock elsewhere |
| O7 | Textures, glow colours and light levels | owner paints or approves | provisional soft textures until the owner paints, like `amber_lamp` |
| O8 | Darkness floor and underground fog | shader tunables; per-biome fog (needs a protocol path) | decide after seeing caves in game; per-biome fog later |
| O9 | Vertical entrances | none; sparse sited tubes; with surface markers | sparse sited tubes in C10, with a marker tree species |
| O10 | Canyons | none; rare graph canyons | rare, after entrances |
| O11 | Speleothem growth | none; catch-up on observation (INV-30) | none |
| O12 | Glowing plants and cave flora | wait for G4's ADR | wait for G4 |

## Conclusion

The research changes where the hard part of a "full" cave system lies. Shapes are solved: Minecraft's vocabulary ports almost directly onto Mossholm's lattice and float rule. The light system that once blocked caves is already done. The new difficulty is **decorating without reading the decorated world**, which every mainstream engine does and which Mossholm's order test forbids. The answer is that floors, ceilings, walls and measured gaps are pure predicates of the carved field. That turns Minecraft's scans into recomputable functions. It lets stalactites and stalagmites live entirely inside one block column, with no 3×3 draw. It reserves the trees' pull machinery for the few decorations that genuinely spread sideways.

The other lesson is that "configurable" and "provable" pull in the same direction here. A closed set of kinds is less expressive than a density graph, but each kind brings an exact bound, a work budget a validator can check and a golden that means something. Those three properties keep caves within a cost model where a server's bill follows players, not the size of the world underground.
