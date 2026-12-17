# Data-structure designs for two-material cells and auto-generated half-block variants

Context assumed: paletted 32^3 chunks (32,768 cells), one u16 id per cell (one id per block state, at most 65,536 ids), per-world append-only id table in SQLite, greedy meshing, authoritative server + client prediction. Numbers marked "computed" are arithmetic done for this engine, not taken from a source.

## Design A: a second layer per chunk (Bedrock layers, Vintage Story fluid layer, Luanti param2, Java properties)

### Takeaway
Two shipped engines store a second per-position layer as a parallel paletted array: Bedrock (any number of "storage layers" per 16^3 SubChunk, used for water and snow) and Vintage Story 1.17+ (a separate fluid layer). In both, the secondary layer is restricted (liquids or snow, no collision on Bedrock's secondary layer), not a general second solid. A paletted second layer costs almost nothing where it is empty and keeps every lookup O(1), but every system (collision, meshing, lighting, raycast, network, persistence) must learn to read two arrays.

### Cited Findings
- Bedrock SubChunk version 8 header: "Version byte and one-byte storage-layer count"; version 9 adds a signed one-byte subchunk Y index. Each layer starts with a byte whose upper seven bits are bits per palette index, and "Bit 0 distinguishes persistent palettes from runtime palettes". Indices are packed in little-endian 32-bit words, floor(32 / bits) per word, "remaining bits are padding", 4,096 indices in XZY order, then a 4-byte palette count and the palette's NBT compounds. "Disk block palettes use little-endian NBT rather than network runtime IDs." "Multiple layers allow blocks and fluids to occupy the same position." — [minecraft.wiki, Bedrock Edition level format](https://minecraft.wiki/w/Bedrock_Edition_level_format)
- The same page does not say which layer index holds liquids; it does not list allowed bit widths. (Unverified beyond that page.) — [minecraft.wiki, Bedrock Edition level format](https://minecraft.wiki/w/Bedrock_Edition_level_format)
- Bedrock block co-location: "each block location in the world is stored as two separate 'layers' of blocks". Primary is the block "that can be accessed by most APIs"; the secondary is "generally inaccessible using APIs" (except the block placement filter). A waterlogged block holds water in the secondary layer. Snowlogging inverts it: the snow layer becomes primary and the original block moves to the secondary layer. A snowloggable block needs `"minecraft:collision_box": false` because the secondary layer "does not support collision". The `onPlace()` hook fires each time a block moves between layers. — [Bedrock Wiki, Block co-location](https://wiki.bedrock.dev/blocks/block-colocation)
- Bedrock bug tracker shows layer-specific bugs, e.g. ghost water when retracting waterlogged blocks with pistons and snow layers placeable in water via setblock/fill (titles only seen in search, not read). — [MCPE-97547](https://bugs-legacy.mojang.com/browse/MCPE-97547), [MCPE-96617](https://bugs-legacy.mojang.com/browse/MCPE-96617)
- Vintage Story 1.17+: "The game engine supports different block layers in 1.17+. Both layers can contain a block at the same position." `BlockLayersAccess` values include Default, Fluid, FluidOrSolid, MostSolid; Default "If the solid blocks layer is completely empty, returns the value from the fluid layer instead. Keep in mind, the fluid layer might contain ice!" Placement goes to the fluid layer only if the block's `ForFluidsLayer` is true; `IChunkBlocks.SetFluid` writes it. — [VS API, BlockLayersAccess](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockLayersAccess.html), [VS API, IChunkBlocks](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.IChunkBlocks.html)
- Vintage Story 1.17.0 moved chunk storage to palettised storage "which uses less memory", and renamed `IWorldChunk.Blocks` to `IWorldChunk.Data` when the liquid API was refactored (rc.4). (Seen in search summaries of the changelog; changelog page not read in full.) — [VS wiki 1.17.0](https://wiki.vintagestory.at/1.17.0), [VS wiki 1.17.0-rc.4](https://wiki.vintagestory.at/index.php/1.17.0-rc.4)
- Luanti: 16x16x16 MapBlocks; since format 24, `u16[4096]` param0 (content id), `u8[4096]` param1, `u8[4096]` param2 (4 bytes per node, derived). Each MapBlock carries its own name-id mapping (`u16` count, then `u16` id + name). Since format 29 the whole block is zstd-compressed. Node metadata: per-node `u16` position, key/value strings, `is_private`, plus a serialized inventory. — [Luanti doc/world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Luanti `MapNode`: `u16 param0` (content), `u8 param1` ("misc parameters such as light"), `u8 param2` ("second parameter, such as direction"). — [Luanti src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)
- Java Edition: sections store a `block_states` palette of full block states (`id` + `properties`; renamed from `Name`/`Properties` in 26.3 snapshot 7) and a packed long array of indices, minimum 4 bits, "The indices are not packed across multiple elements of the array." The palette holds whole states, so a flag like waterlogging is a state property that multiplies states, not a second layer. The chunk page itself does not name `waterlogged`. — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)

### Inferences
- Computed memory for a second paletted layer on a 32^3 chunk: all-empty layer = 1 palette entry, 0 bits per index (a few bytes; or simply `Option::None`). If used: 1 bit = 4 KiB, 4 bits = 16 KiB, 8 bits = 32 KiB, u16 direct = 64 KiB. The cost appears only in chunks that contain mixed cells, and grows with the number of distinct secondary materials in the chunk, not with the number of mixed cells, once past bit-width steps.
- Computed sparse alternative: a sorted `Vec<(u16 local index, u16 id)>` is 4 bytes per mixed cell; break-even against a 4-bit dense layer (16 KiB) at 4,096 mixed cells (12.5% of the chunk); a hash map with ~8-16 bytes per entry breaks even around 1,000-2,000 entries. A builder's house may hit a few hundred mixed cells per chunk; worldgen-placed mixed cells (if any) could go much higher. A per-chunk switch (sparse list below a threshold, dense palette above) mirrors how the primary palette already adapts.
- Network: the layer can be serialized as "flag byte + optional palette section", so chunks without mixed cells pay 1 byte. Bedrock already uses this structure on the wire (runtime-id palettes) — verified only to the extent of the "runtime palette" bit above.
- Semantics are the real cost, not bytes: the Bedrock evidence (secondary layer invisible to most APIs, no collision, ghost-water bugs, `onPlace` firing when blocks move between layers) shows what happens when a second layer is bolted on with restricted semantics. For a cell with two breakable solid halves, both layers need full first-class treatment (collision, raycast/break target, drops, lighting, meshing, prediction), or the "primary/secondary" asymmetry leaks into gameplay.
- An important variant of A for this engine: the primary id encodes "half-block of material X in shape S" (it already exists as a normal state), and the secondary layer holds only the second half's material (or second half-state). A cell with no second half is just a normal half-block; existing systems keep working on layer 0, and only code that must see both halves reads layer 1.

### Gaps
- Which Bedrock storage layer index is used for water vs snow on disk and whether more than 2 layers ever occur: not stated in the pages read.
- Vintage Story fluid layer on-disk encoding and memory numbers: not found in primary docs this session. VS chunk size (32^3, believed) not re-verified this session.
- No published memory/CPU numbers for Bedrock's second layer were found.

## Design B: one combined state id per material pair, eager or lazy

### Takeaway
Combined ids keep a single u16 per cell and make every existing system work unchanged (one id → one model, one collision shape, one set of properties), but the id count grows as N(N-1) per split axis. A Fabric mod already ships this design with ~9,900 eager combo blocks. Eager generation exhausts a 65,536-id budget at about 256 materials for one split axis, or about 148 materials for three split axes; lazy allocation at first use bounds the table by what players actually build but makes the id table and content hash world-dependent and attackable.

### Cited Findings
- Better Slabs (Fabric, MC 1.21.11 / 26.2 / 26.3): "any ordered pair of distinct slabs from the mod's supported list becomes its own block"; order matters (bottom A + top B differs from the reverse); "on the order of 9,900 different combo blocks". It must be installed on the server and every client. No performance or registry-size notes. — [Modrinth, Better Slabs](https://modrinth.com/mod/better-slabs)
- Bedrock caps custom content at "65,536 permutations that all blocks on a map can generate ... due to performance concerns"; exceeding it yields "Worlds with over 65536 block permutations may degrade performance" and "This warning will block marketplace ingestion." Permutations are the cartesian product of a block's states (example: a lamp with `is_lit` true/false = 2 permutations). — [Microsoft Learn, Block States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations)
- Luanti: `typedef u16 content_t`, `CONTENT_MAX UINT16_MAX`, `MAX_REGISTERED_CONTENT = CONTENT_MAX - CONTENT_MAX / 10` (computed: 58,982), leaving room for "dummy node IDs". — [Luanti src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)
- Java chunk palettes store only states used in the section ("Unused entries are never written"), so combined ids cost only palette entries in sections where they appear. — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)

### Inferences
- Computed combinatorics (distinct ordered pairs; same-material pairs are just the full block): N(N-1) per split axis. N=50 → 2,450; N=100 → 9,900 (matches Better Slabs, so it supports ~100 slab types); N=200 → 39,800; N=256 → 65,280 (the u16 ceiling for one axis alone). With three split axes (horizontal, and two vertical orientations) it is 3N(N-1): N=100 → 29,700; N≈148 → 65,268 (ceiling). Any extra state per pair (waterlogged, wetness, damage) multiplies again. Cross-shape pairs (slab + stair) multiply further.
- Eager B is therefore incompatible with "a mod adding a material gets its half-block free" at realistic pack sizes: each new material adds 2(N-1) ids per axis, so the 100th material costs ~200-600 ids by itself, and the base content plus mods quickly crowd the 65,536 table that also holds every other block state.
- Lazy B (allocate the pair id the first time a player builds it) fits this engine's per-world append-only id table: the table only holds pairs that exist(ed) in the world. Risks: (1) ids are never reclaimed (append-only), so the table is bounded by distinct pairs ever built, at worst the eager count; a hostile or bored player can deliberately enumerate pairs, so allocation must be rate-limited/capped per world, with a defined failure ("cannot merge these two") when the budget is reached. (2) The id table becomes runtime-mutable: clients need a "new id" message before or with the first chunk/edit using it, which touches prediction (a client cannot predict a merge whose id it does not have yet, unless the client can derive the pair deterministically and the server confirms the number). (3) A content hash computed over the registry no longer describes the world's id table; the hash must cover the pack (rules that generate pairs) and the table must be shipped/synced as data. (4) Allocation from the tick must not block on SQLite (append through the writer thread, id reserved in memory first).
- Palette effect: each distinct pair in a chunk is one palette entry; a chunk of mixed walls in 20 pair kinds adds 20 entries, which can push bits-per-index from 4 to 5 or 6. That is a per-chunk cost comparable to Design A's second layer, but paid in the primary array.
- Lookup speed is the best of all designs (one array read, then a table lookup to get two half-definitions); meshing/collision get a precomputed per-id model. Persistence and network carry nothing new except possibly the dynamic id-table sync.
- Found no engine that documents lazily allocated block-state ids at runtime; I could not cite a precedent (gap).

### Gaps
- No primary source found for an engine that allocates state ids lazily at first use (Minecraft, Bedrock, Luanti, VS all register states at load time as far as the sources read show).
- Better Slabs gives no measurements (registry load time, memory, model baking cost for ~9,900 blocks).

## Design C: block entities / per-cell side tables

### Takeaway
Storing the two parts in a per-cell side record (block entity / node metadata) is how most mixed-slab mods do it and how Luanti stores per-node data, but every mixed cell then pays an object, a hash lookup, a separate serialization path and a separate sync path. It is cheap for rare cells and expensive for building material that players place by the thousand.

### Cited Findings
- Better Slab (Fabric 1.21.1): merged slabs are "Stored persistently in a BlockEntity with NBT"; "you only break the half you're looking at", the other half stays and drops its own item; "Each half renders with its correct texture". No performance notes. — [Modrinth, Better Slab](https://modrinth.com/mod/better-slab)
- Double Slabs (Forge/Fabric, ~8.1M CurseForge downloads per search summary) and Full Slabs also offer mixed slabs with per-half breaking; internal storage not documented on the pages surfaced. — [CurseForge, Double Slabs](https://www.curseforge.com/minecraft/mc-mods/double-slabs), [CurseForge, Full Slabs](https://www.curseforge.com/minecraft/mc-mods/full-slabs)
- Java: block entities are a per-chunk list of compounds, separate from the paletted block array ("Each Compound in this list defines a block entity in the chunk"). — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- Bedrock: block entities use their own per-chunk record (`BlockEntity`, tag 0x31, list of little-endian NBT roots): "Block entities use their separate chunk record." — [minecraft.wiki, Bedrock Edition level format](https://minecraft.wiki/w/Bedrock_Edition_level_format)
- Luanti node metadata: per node `u16` position, `u32` var count, per var `u16` key length + key + `u32` value length + value + `u8` is_private, then a serialized inventory. — [Luanti doc/world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)

### Inferences
- Computed per-instance cost for a minimal Rust side table: key (local index u16) + two material ids (2 x u16) = 6 bytes payload; in a `HashMap<u16, (u16,u16)>` realistically ~12-16 bytes with overhead; in an ECS-entity-per-cell design, far more (entity, archetype row, change ticks). Java/Bedrock-style NBT entries carry string keys per instance on disk.
- The cell's primary id still has to say "this is a composite cell" (a marker state per shape), so C is really "A stored sparsely, keyed by position" with the added cost of a second code path for save/sync. For two halves, a dedicated sparse layer (Design A, sparse form) gives the same bytes without the generic block-entity machinery.
- Meshing cannot be precomputed per id: the mesher must look up the side table for marker cells, which breaks the "id → cached model" fast path. Greedy merging across marker cells needs the side-table content in the merge key.
- Prediction: the client must predict the side-table change and the id change together; two separate replicated structures make partial updates (id arrived, side table not yet) a real failure mode.

### Gaps
- No published numbers for per-block-entity memory or save cost in Minecraft/Bedrock found this session.
- The three slab mods' internals (beyond Better Slab's "BlockEntity with NBT") were not read.

## Design D: microblock / sub-voxel grids

### Takeaway
Sub-voxel grids (Chisels & Bits, Vintage Story chiseling) store per-cell bit volumes or cuboid lists plus a material list, always in a per-cell side record. They solve arbitrary shapes; for "exactly two halves" they spend orders of magnitude more bytes and CPU than needed.

### Cited Findings
- Luanti's moreblocks/stairsplus "microblock" and "panel" shapes are ordinary registered nodes (no sub-voxel grid): `register_micro`, `register_panel` sit next to `register_stair`, `register_slab`, `register_slope`. — [moreblocks stairsplus API.md](https://raw.githubusercontent.com/minetest-mods/moreblocks/master/stairsplus/API.md)
- Godot Voxel (Zylann) block format v4 stores each channel of a 16^3 block as a fixed number of bytes per voxel (16*16*16*4 bytes for a 32-bit channel), illustrating the dense cost of per-voxel channels. — [voxel-tools block format v4](https://voxel-tools.readthedocs.io/en/latest/specs/block_format_v4/)

### Inferences
- Computed: a 16^3 binary bit grid is 4,096 bits = 512 bytes per cell before materials; with a 2-material index per bit it is still 512 bytes (1 bit selects material A/B) plus the two ids. A two-half cell needs about 1 split-axis field + 2 ids (~5 bytes). Ratio ~100x.
- Sub-voxel designs make collision (per-voxel or per-cuboid boxes), lighting (partial occlusion) and meshing (per-cell custom meshes that do not greedy-merge with neighbors) much more complex. Overkill unless arbitrary carving is a stated feature.

### Gaps
- Chisels & Bits storage format and Vintage Story `BlockEntityMicroBlock` fields (believed: list of encoded cuboids + material id list at 16^3 resolution) could not be verified: the API page returned 404 and no primary C&B doc was found. Treat as unverified.
- No Teardown volume format source was read.

## Generating a half-block variant for every material automatically

### Takeaway
Engines generate shape variants per material through declarative cartesian products (Vintage Story variant groups, Bedrock permutations) or per-material registration calls (Luanti stairsplus). All of them pay one registered id per (material x shape x state), and both Luanti and Bedrock document id-budget pressure from it (moreblocks' node-count reduction, Bedrock's 65,536-permutation warning).

### Cited Findings
- Vintage Story variant groups default to "Multiply", which "produces the full cartesian product across all groups" (seashell: 7 types x 6 colors = 42). "SelectiveMultiply" with `onVariant` multiplies a child group only across one parent's states. States can be listed or loaded with `loadFromProperties` from a world-properties file (vanilla mossystonebricks uses `block/rock`; stonebricks adds suevite and travertine to it); `loadFromPropertiesCombine` merges several. `skipVariants` / `allowedVariants` filter codes with wildcards, "skipVariants takes precedence". Any string property can use `{code}` substitution, e.g. textures `"block/creature/seashell/{color}"`, and `{rock}` resolves inside `texturesByType` / `shapeByType`. The page states no id limits. — [VS wiki, Modding:Variants](https://wiki.vintagestory.at/Modding:Variants)
- Luanti stairsplus: `stairsplus:register_all(modname, subname, recipeitem, fields)` "Registers a stair, slab, panel, microblock, and any other types of nodes to be added in the future" and registers with the circular saw; `register_custom_subset` registers a chosen subset; the example subset table lists 49 shapes (7 micro, 7 panel, 10 slab, 16 slope, 9 stair). Variants are named by suffixes (`_half`, `_inner`, `_quarter`, `_two_sides`...). Tiles are passed in `fields` (the page does not say variants inherit textures automatically). — [moreblocks stairsplus API.md](https://raw.githubusercontent.com/minetest-mods/moreblocks/master/stairsplus/API.md)
- The moreblocks fork "is designed to reduce the number of registered nodes, to avoid the node ID limit"; its 2023-02-01 "legacy" mode (on by default) is "meant to allow new servers to not commit to creating as many nodes as older versions"; the stairs mod is overridden to use stairsplus "to avoid duplication of nodes". — [ContentDB, moreblocks](https://content.luanti.org/packages/rheo/moreblocks/)
- Bedrock permutations are per-block cartesian products of states, world-wide cap 65,536 with a debug log listing "blocks with permutations, sorted with the largest amount at the top". — [Microsoft Learn, Block States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations)

### Inferences
- Computed: with 49 shapes per material (stairsplus example), 1,000 materials would need 49,000 ids, i.e. 75% of a u16 table, before orientation states. Even a single half-block shape with orientation (e.g. 6 facings) costs 6 ids per material; 1,000 materials → 6,000 ids. A per-material half-block is affordable; combining it with Design B pairs is not.
- For "a mod adding a material gets its half-block free", the half-block should be generated by the content compiler from the full block's definition (textures reused with UVs cropped to the half), recorded as ordinary states in the append-only id table at load, and appear in the content report so id growth is visible. The pair (two halves in one cell) should not be a generated id (see Design B numbers) but a data combination (Design A).
- A `skipVariants`/`allowedVariants`-style opt-out per material (glass, liquids, plants, multi-part models) is needed; VS and stairsplus both expose subset control.

### Gaps
- No primary source found on how Minecraft Java data generators or Bedrock tooling generate slab textures/UVs from full-block textures; Java slab models reference the full block's textures with half-height elements (believed, not verified this session).

## Meshing, occlusion, lighting and collision of mixed cells

### Takeaway
Greedy meshing merges only faces with equal type (and orientation); mixed cells therefore need a per-face merge key that includes the material of the half that owns that face. Sources found do not describe lighting or collision for two-material cells; the rules below are inferences.

### Cited Findings
- 0fps "Meshing in a Minecraft Game": the post treats the world as "just a binary 0-1 voxel map"; in a comment the author extends it to types by storing a type per block in the mask and "only group blocks which are the same type together", and notes faces were merged "without regard to the normal direction" (fix: group by normal). Numbers: 8x8x8 solid cube = 3,072 naive quads, 384 with culling, 6 with greedy; demo 690 vs 22 quads; sphere 4,770 vs 2,100; noise 2,198 vs 1,670; greedy is "asymptotically the same amount of time" as naive. — [0fps.net, Meshing in a Minecraft Game](https://0fps.net/2012/06/30/meshing-in-a-minecraft-game/)
- Bedrock's secondary layer "does not support collision" (snowlogged blocks must have no collision box). — [Bedrock Wiki, Block co-location](https://wiki.bedrock.dev/blocks/block-colocation)
- Luanti uses `param1` for light ("misc parameters such as light"), i.e. one light value per node regardless of shape. — [Luanti src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)

### Inferences
- Meshing: a mixed cell split on Y exposes, on each of its four side faces, two half-height faces of different materials, and a full top face of the top material and full bottom face of the bottom material. Greedy merging can still work if the mesher emits per-half faces and merges by (material, normal, half-height position, AO); a row of identical mixed cells merges into two long strips per side. The outer faces of a cell whose two halves are both opaque fully occlude the neighbor's face, same as a full block.
- Lighting: if both halves are opaque, the union fills the cell, so it can be treated as a full opaque block for light propagation and skylight; if either half is transparent, treat it like a half-block (per-face partial occlusion). No source documents this choice.
- Collision: the union of two half boxes equals a full cube when both halves are solid; collide with the union shape (one AABB) but keep per-part shapes for raycasting so the break target is the half under the crosshair. For prediction, the client must compute the same union shape deterministically from the two ids.
- With Design B the mesher/collider read one precomputed model per pair id; with Design A they compose two half models at runtime (or cache the composition per (id0,id1) pair in a small LRU).

### Gaps
- No primary source found on lighting rules for mixed-material cells (Minecraft double slabs of one material are full blocks; mixed-slab mods' light behavior not documented).
- No published numbers for meshing cost of two-layer chunks.

## Published engine notes with numbers

### Takeaway
Few engine notes give numbers for multi-layer or multi-material cells. The quantitative anchors found are: Bedrock's 65,536 permutation cap, Luanti's 58,982 registrable content ids, Better Slabs' ~9,900 combo blocks, stairsplus' 49-shape example table, and 0fps' quad counts.

### Cited Findings
- See the cited findings above: [Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations), [Luanti mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h), [Better Slabs](https://modrinth.com/mod/better-slabs), [stairsplus API](https://raw.githubusercontent.com/minetest-mods/moreblocks/master/stairsplus/API.md), [0fps](https://0fps.net/2012/06/30/meshing-in-a-minecraft-game/).

### Inferences
- Comparison summary for this engine (computed/inferred):
  - A (paletted or sparse second layer, primary id = half-block of material X): memory 0 when unused, 4 bytes/mixed cell sparse or 4-64 KiB dense per chunk; network +1 byte per chunk when unused; persistence one optional blob per chunk; id budget +1 half-block family per material, no pairs; lookup two array reads where needed; every system must read both layers (main risk).
  - B (pair ids): memory/network/persistence unchanged; lookup fastest; id budget N(N-1) per axis, exhausts u16 at ~256 materials (1 axis) or ~148 (3 axes); lazy allocation possible but makes the id table runtime-mutable, attackable and harder to predict client-side; no engine precedent found.
  - C (side table / block entity): bytes similar to sparse A but a separate generic save/sync/prediction path and no per-id model cache; good only for rare cells.
  - D (sub-voxel grid): ~512 bytes+ per cell, custom meshes, no greedy merge; overkill for two halves.

### Gaps
- No Veloren or Vintage Story devblog with numbers on layers/variants was read this session (time budget); Veloren's terrain model was not investigated.
