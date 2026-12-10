# Biome tinting engineering for a networked voxel game (Rust / Bevy 0.20, late 2026)

Scope: how the client gets per-position tint data from an authoritative server and blends it cheaply. Project facts used below were read in the repository (paths given as sources). Minecraft facts come from minecraft.wiki, Yarn/NeoForge javadoc mirrors and the Sodium source; Bevy facts come from the Bevy 0.20.1 sources in the local cargo registry (`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`).

## 1. How Minecraft stores, samples and blends biome tints

### Takeaway
Minecraft has sent biomes as a coarse 4x4x4 paletted grid per 16^3 section (64 entries, 0 / 1-3 / 7 bits per entry) since 1.18, and the client blends tints per block over a square of (2r+1)^2 neighbour columns, caching the results per chunk. The 26.4 snapshots (Sept-Nov 2026) appear to move biomes to per-block resolution, which suggests that 4x4x4 grids, and the interpolation they force on the client, were judged too coarse. Sodium replaces the vanilla per-block averaging with a separable running-sum box blur over a per-Y-slice colour buffer.

### Cited Findings
**Storage on the wire and on disk**
- A chunk section in the network protocol holds a block-states paletted container of "4096 entries" and a biomes paletted container that "Consists of 64 entries, representing 4×4×4 biome regions in the chunk section" — [minecraft.wiki, Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Biome container bits per entry: 0 = single valued (palette is one VarInt, empty data array), 1–3 = indirect (prefixed VarInt palette), 7 = direct ("vanilla, no custom data packs"; direct BPE depends on the biome registry size). Block states: 0 / 4–8 / 15 — [same page](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Data arrays are big-endian longs. "An entry cannot span across multiple longs" (padding from 1.16 on). Entries per long = floor(64 / bpe), longs = ceil(entries / entries_per_long). Order: x fastest, then z, then y. Since 1.21.5 the array length is no longer sent — [same page](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Biome palette ids index the `minecraft:worldgen/biome` registry, which the server sends in a Registry Data packet during the Configuration phase — [same page](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- History: 19w36a (1.15) changed the per-chunk Biomes int array from 256 entries (one per column, 2D) to 1024 entries, "the biome for a 4x4x4 volume", which let biomes differ with altitude — [minecraft.wiki, Java Edition 19w36a](https://minecraft.wiki/w/Java_Edition_19w36a); [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- 21w39a (1.18): "Chunk's `Level.Biomes` are now paletted and live in a similar container structure in `Level.Sections[].biomes.palette` and `Level.Sections[].biomes.data`" — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- NBT biome palette: "will never contain more than 64 entries, and the indices in the data array will be at most 6 bits long". The page also says the data holds 64 indices before 26.4 and 4096 from 26.4 on, and that the 4×4×4 cell layout "ends in 26.4" — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- 26.4 Snapshot 1: `/fillbiome` "Will now fill biomes with block accuracy" — [minecraft.wiki, Java Edition 26.4 Snapshot 1](https://minecraft.wiki/w/Java_Edition_26.4_Snapshot_1). A third-party renderer issue says "Biomes are now per 1x1x1 blocks instead of 4x4x4" — [chunky-dev/chunky #1914](https://github.com/chunky-dev/chunky/issues/1914)
- Before that change, the client had to interpolate per-block biomes itself. "Since 1.15 the server only send biomes values for squares of 4x4 blocks", "the client has to interpolate to get the individual block biomes" (prismarine-rng reimplements the Voronoi zoom for this). The per-block biome then feeds the blend, and "the blending radius is usually larger than one block" — [PrismarineJS/prismarine-viewer #197](https://github.com/PrismarineJS/prismarine-viewer/issues/197)

**Blending in vanilla**
- Tint is affected by "the biome of the surrounding blocks at the same Y-level". In Java Edition the range "can be decreased with the biome blend radius in the options". Sky/fog colour uses a Gaussian blur over a 5×5×5 area around the camera — [minecraft.wiki, Biome](https://minecraft.wiki/w/Biome)
- Grass and foliage colours come from colormap images (`grass.png`, `foliage.png`, `dry_foliage.png`), indexed by the biome's base temperature and downfall. Some biomes have fixed overrides (swamp, dark forest, badlands, cherry grove, pale garden, sulfur caves). Water colour and water fog colour are separate per-biome table values — [minecraft.wiki, Biome](https://minecraft.wiki/w/Biome)
- Water blends like grass: the 1.1 (12w01a) history reads "Smoothed color transitions between biomes – swampland grass, foliage and water smoothly transition into other biomes" — [minecraft.wiki, Biome](https://minecraft.wiki/w/Biome)
- The Biome Blend option shows "3×3 (fast)" and "5×5 (normal)", and options.txt stores `biomeBlendRadius` 0–7, default 2, added in 18w15a — [minecraft.wiki, Options](https://minecraft.wiki/w/Options) (the 0–7 range and default come from a search snippet of the options.txt page, [wiki mirror](https://wiki.ronlab.site/content/minecraftwiki_en_all_maxi_2025-11/Options.txt), which I did not fetch in full)
- Client API (Mojang names, NeoForge 1.21.x): `ClientLevel` holds `Object2ObjectArrayMap<ColorResolver, BlockTintCache> tintCaches`, with `calculateBlockTint(BlockPos, ColorResolver)`, `getBlockTint(BlockPos, ColorResolver)`, `clearTintCaches()`, `onChunkLoaded(ChunkPos)` and `setSectionDirtyWithNeighbors(int,int,int)` — [NeoForge javadoc, ClientLevel](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/client/multiplayer/ClientLevel.html)
- `ColorResolver` is a functional interface `int getColor(Biome, double x, double z)`, i.e. tint = f(biome, x, z) with no y — [Yarn 1.20.4, ColorResolver](https://maven.fabricmc.net/docs/yarn-1.20.4+build.1/net/minecraft/world/biome/ColorResolver.html)
- `BlockTintCache` (Yarn name `BiomeColorCache`): `Long2ObjectLinkedOpenHashMap<CacheData>` keyed by chunk, a `ThreadLocal` "latest chunk" shortcut, a `ReentrantReadWriteLock`, `invalidateForChunk(chunkX, chunkZ)` and `invalidateAll()`, and `getColorArray(chunkX, chunkZ)` / `findOrCreateChunkCache` — [mappings.dev, BlockTintCache 1.21](https://mappings.dev/1.21/net/minecraft/client/color/block/BlockTintCache.html); [Yarn 1.16.5, BiomeColorCache](https://maven.fabricmc.net/docs/yarn-1.16.5+build.2/net/minecraft/client/world/BiomeColorCache.html)
- `MAX_CACHE_ENTRIES = 256`, an LRU bound on cached chunks — [Forge 1.18.2 constant values](https://lexxie.dev/forge/1.18.2/constant-values.html)

**Sodium (the de facto fast path)**
- `LevelColorCache` keeps one 2D `ColorBuffer` slice per Y row (`sizeY = 16 + NEIGHBOR_BLOCK_RADIUS*2` = 20) and per `ColorResolver`. Each slice is `sizeXZ = 16 + (NEIGHBOR_BLOCK_RADIUS + blendRadius) * 2` wide. It samples `biomeData.getBiome(x, y, z)` and `resolver.getColor(biome, x, z)` per block column, then calls `BoxBlur.blur(..., blendRadius)` when `blendRadius > 0`. Slices refresh lazily through a `populateStamp` — [Sodium LevelColorCache.java](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/world/biome/LevelColorCache.java)
- `BoxBlur` is separable: a horizontal pass src→tmp, then a vertical pass tmp→src, each writing transposed. It keeps running sums per channel (subtract the tail, add the head), so each texel costs O(1) whatever the radius. It averages raw sRGB-packed channels with integer math (`(sum * ceil(2^24/size)) >>> 24`, truncating), forces alpha opaque, and returns early on homogeneous buffers. Border texels (`radius` wide) are left unblurred — [Sodium BoxBlur.java](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/util/color/BoxBlur.java)
- Better Biome Blend (mod) blends "in 3 dimensions to correctly handle cave biomes", supports 2x the vanilla max radius, blends in OKLab for "prettier color transitions", and claims large speedups and fewer allocations, without figures — [Modrinth, Better Biome Blend](https://modrinth.com/mod/better-biome-blend)

### Inferences
- The NxN option label equals (2r+1)^2 with r = `biomeBlendRadius` (r=1 → 3×3, r=2 → 5×5 default, r=7 → 15×15). Naive per-block averaging therefore costs (2r+1)^2 biome lookups per block per resolver: 25 at the default, 225 at the max. This is consistent with the labels and default, but I did not read the vanilla loop.
- Minecraft's lesson for us: a coarse 3D grid forces the client to interpolate (Voronoi zoom with the seed hash) before it can blend. Mojang appears to be leaving this for per-block biomes in 26.4. We should send block-resolution data in the first place, which is cheap in 2D.
- The `ColorResolver(biome, x, z)` signature and Sodium's per-Y 2D slices both say that surface tint is a 2D (column) function in practice. 3D only matters for cave biomes.

### Gaps
- I could not fetch the vanilla `calculateBlockTint` body (decompiled source is not mirrored on the pages I reached), so the exact loop, the vertical handling and `BlockTintCache.MAX_ENTRY_SIZE` are unverified.
- It is unconfirmed whether the 26.4 network chunk packet carries 4096 biome entries per section (the wiki's NBT page says so for storage only), and what bits it uses.

## 2. Bandwidth and memory per option (32^3 chunks, 197 columns × 9 layers = 1773 chunks in view)

### Takeaway
Per-column 2D biome ids at block resolution (option b) cost 0–256 B per column when palette-packed. That is 0 to 50 KB for the whole view (197 columns), against up to 227 KB for a coarse 3D grid (a) sent with every chunk, and 0.6–1.8 MB for raw tint colours (c). A per-block 3D colour grid cannot even fit in one `ChunkData` message (294 912 B against the 65 538 B cap).

### Cited Findings
- View size: the default interest cylinder is "197 columns within radius 8, times 9 layers" = 1773 chunks. The world is 32 layers high (MAX_HALF_HEIGHT 16). Unload hysteresis is +2 chunks — `D:/Developpment/voxel-mmo/crates/game_server/src/streaming/interest.rs` (test `default_cylinder_size`, constants `HYSTERESIS`, `MAX_HALF_HEIGHT`)
- Chunk payload cap: `MAX_CHUNK_PAYLOAD_LEN = MAX_ENCODED_CHUNK_LEN = 2 + CHUNK_VOLUME * 2` = 65 538 B (Direct chunk) — `crates/game_protocol/src/world.rs`, `crates/game_voxel/src/chunk/codec.rs:30`
- `WorldToClient` is a postcard enum, where "Append new variants at the end only, and bump `PROTOCOL_VERSION`". `ChunkPayload::Uniform(BlockId) | Encoded(EncodedChunk)` — `crates/game_protocol/src/world.rs`
- Minecraft reference per 16^3 section (64 biome cells): bpe 0 → no data longs; bpe 1 → 1 long (8 B); bpe 2 → 2 longs (16 B); bpe 3 → floor(64/3)=21 per long → 4 longs (32 B); bpe 7 direct → 9 per long → 8 longs (64 B), all plus palette VarInts — computed from the formula on [minecraft.wiki protocol Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)

Computed sizes (my arithmetic; raw = 1 byte per cell, packed = palette index bits with no padding, palette entries and length prefix excluded, each a few bytes):

| Option | Cells | Per unit, packed 0/1/2 bits | Raw u8 | View total (packed 2-bit, worst plausible) | View total raw |
|---|---|---|---|---|---|
| (a) 3D 4×4×4 grid per chunk (MC style) | 8^3 = 512 / chunk | 0 / 64 / 128 B | 512 B | 1773 × 128 = 226 944 B | 1773 × 512 = 907 776 B |
| (a') 3D per-block grid per chunk (MC 26.4 style) | 32 768 / chunk | 0 / 4 096 / 8 192 B | 32 768 B | 1773 × 8 192 = 14.5 MB | 58.1 MB |
| (b) 2D per column, block resolution, sent once per column | 32×32 = 1024 / column | 0 / 128 / 256 B | 1 024 B | 197 × 256 = 50 432 B | 197 × 1024 = 201 728 B |
| (b-bis) same 2D grid re-sent inside every `ChunkData` | 1024 / chunk | 0 / 128 / 256 B | 1 024 B | 1773 × 256 = 453 888 B | 1 815 552 B |
| (b'') 2D per column at 4×4 resolution | 8×8 = 64 / column | 0 / 8 / 16 B | 64 B | 197 × 16 = 3 152 B | 12 608 B |
| (b-climate) 2 climate bytes per column cell | 1024 × 2 | n/a | 2 048 B | n/a | 197 × 2048 = 403 456 B |
| (c) tint colours, RGB8, 2D per column, 1 channel | 1024 × 3 B | n/a | 3 072 B | n/a | 605 184 B (×3 channels grass/foliage/water = 1 815 552 B) |
| (c') tint colours, RGB8, 3D per block | 32 768 × 3 B | n/a | 98 304 B / channel | exceeds 65 538 B cap | n/a |

- Synthetic compression check (my script, zlib level 9 on a 32×32 u8 Voronoi biome map; synthetic data, not our worldgen): uniform 17 B, 2 biomes 35 B, 3 biomes 64 B. A smooth 32×32 climate byte plane gave 157 B. Script: `C:/Users/Ctuto/AppData/Local/Temp/claude/s/215907618247/scratchpad/biome_sizes.py`
- Client memory for blended colour planes: a 33×33 corner lattice (see section 3) × RGBA8 = 4 356 B per channel per column. With 3 channels × 197 columns that is 2 574 396 B (≈2.5 MB). Raw biome-id planes cost 1024 B × 197 = 201 728 B. For the retained region (radius 10, Gauss circle N(10) = 317 columns) that is 324 608 B. (My arithmetic.)

### Inferences
- Biome data per column is tiny next to block data: even raw (1024 B) it is ≤1.6 % of a worst-case chunk payload (65 538 B). Most columns are single-biome, so the payload is "Uniform(biome)", mirroring `ChunkPayload::Uniform`.
- Sending column data once per column saves ×9 over re-sending it in each chunk (1773/197). In absolute terms (b-bis) is still < 0.5 MB for a full view, so re-sending the 2D grid with every chunk is affordable if it avoids new server state (column interest tracking).
- Option (c) sends server-computed colours: it costs 3× more than ids, couples the wire format to art (a palette tweak means a protocol-visible data change and resending), and prevents client-side blend settings. Ids plus a content-pack colour table keep the wire format art-agnostic.
- Option (e), a tint index in the block palette (e.g. `grass@plains`, `grass@desert` as distinct ids or palette entries), adds 0 bytes of biome data. It multiplies registry entries, raises bits per block in border chunks and makes edits ambiguous (placing grass: which variant?). It also gives only hard edges, with no blend, because a palette entry is per block, not per vertex.
- Option (d), the client recomputing climate, is excluded by the project rule: `game_worldgen` "n'est utilisé que par `game_server` : le client reçoit des chunks et ne régénère jamais rien", enforced by `cargo xtask deps-check` (`game_client` must not depend on `game_worldgen`) — `D:/Developpment/voxel-mmo/docs/adr/0015-crate-game-worldgen.md` lines 46–48, 81. Further reasons (inference): the client would need the seed (map and ore prediction for cheaters), worldgen data and code would have to stay in lock-step across versions and mods, and f32 noise would have to be bit-identical across platforms.

### Gaps
- No measurement of our real chunk payload sizes or of lz4/zstd on real biome grids. The zlib figures are synthetic.
- Typical bytes per real `ChunkData` (for the overhead ratio) were not measured.

## 3. Blending algorithms

### Takeaway
Blend once per column on the client: build a (32+2r)^2 biome-to-colour plane from the column and its 8 horizontal neighbours, then run a separable running-sum box blur in linear RGB (or OKLab). Store a 33×33 corner lattice so each vertex reads its own colour. This is the Sodium design, moved from per-section to per-column and done once per column instead of once per remesh.

### Cited Findings
- Separable two-pass box blur with running sums is O(1) per texel regardless of radius, and skips homogeneous buffers (Sodium) — [Sodium BoxBlur.java](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/util/color/BoxBlur.java)
- Sodium averages in gamma-encoded sRGB with integer math — [same](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/util/color/BoxBlur.java). Better Biome Blend blends in OKLab for nicer transitions — [Modrinth](https://modrinth.com/mod/better-biome-blend)
- Bevy 0.20 ships the colour spaces needed: `Mix` is "Linear interpolation of two colors within a given color space", implemented for `LinearRgba`, `Oklaba`, `Laba`, `Hsla`, etc. `oklaba.rs` cites Björn Ottosson's linear-sRGB→OKLab formulas — `bevy_color-0.20.1/src/color_ops.rs:33-34`, `bevy_color-0.20.1/src/oklaba.rs:244`
- The client already converts block colours with `Color::srgb_u8(r,g,b).to_linear()` before writing vertex colours — `D:/Developpment/voxel-mmo/crates/game_client/src/terrain/chunks.rs` (`to_bevy_mesh`, `block_color`)
- The client meshes a chunk only once its 26 neighbours are loaded — `crates/game_server/src/streaming/interest.rs` (doc of `Interest`), `crates/game_client/src/terrain/meshing.rs` (`neighbours_ready`, test `a_chunk_is_ready_only_with_its_26_neighbours`)

### Inferences
- Cost: naive per-block averaging for one 32×32 column at r = 7 is 1024 × 225 = 230 400 lookups per channel. A separable running sum over a 46×46 padded plane is about 2 × 46² ≈ 4 232 adds per channel. Either way it is microseconds and should run once per column, in the async meshing task pool, cached per column.
- Neighbour requirement: any r ≤ 32 needs only the 8 horizontal neighbour columns, which the 26-neighbour meshing gate already guarantees for chunk data (if biome data travels with chunks). A per-column message needs its own "8 neighbour columns present" gate.
- Corner lattice: our mesher emits quads with corners on integer block coordinates (`corners = [base, base+u, ...]`). Blurring onto a 33×33 lattice of block corners (the average of the 4 adjacent column centres, folded into the blur) gives each vertex a colour directly and seamless values on chunk borders, because both chunks compute the same corner from the same inputs.
- Linear RGB vs sRGB: averaging gamma-encoded values (Sodium, and likely vanilla) darkens midpoints between saturated colours. Averaging in `LinearRgba` matches what the GPU interpolates (vertex colours are linear) and costs nothing extra. OKLab is the "nicer" option if a hue-dependent muddy midpoint shows. Pick one and keep it in one function.
- Banding: with a box blur over integer biome ids, transitions are linear ramps 2r+1 blocks wide, and Gouraud interpolation across 1-block quads is already smooth. Banding only matters if colours are quantised to 8 bits after a long ramp. Optional cheap dithering is a hash(x,z)-based ±1/255 offset. Adding per-column noise (hash(x,z) → small brightness jitter) gives a cartoon "patchy grass" look. Both are deterministic on the client and need no network data.
- Vertical: Minecraft blends at "the same Y-level". For a surface-only tint (grass, leaves, water), 2D is enough. 3D (cave biomes) would need 3D data, which is option (a), at much higher cost. Defer it.

### Gaps
- No source found comparing the visual quality of linear vs sRGB vs OKLab specifically for biome blending (beyond the BBB claim).
- No benchmark of the blend in Rust. The numbers above are operation counts, not timings.

## 4. Where tint enters the pipeline (Bevy 0.20)

### Takeaway
The cheapest path is to multiply tint into the existing per-vertex `ATTRIBUTE_COLOR` (block colour × AO × tint) at meshing time. That adds 0 bytes per vertex and needs no shader change. The shader path (a per-column tint plane in a `ShaderBuffer` storage buffer indexed by `MeshTag`) exists in Bevy 0.20 and is the way to keep greedy meshing able to merge quads across a tint gradient. Leave it until greedy meshing lands.

### Cited Findings
- Current pipeline: `mesh_naive` emits per-vertex `positions`, `normals`, `ao`, `blocks`. The client builds `ATTRIBUTE_COLOR` as linear block colour × (0.55 + 0.45·ao/3) — `D:/Developpment/voxel-mmo/crates/game_voxel/src/mesher.rs` (`mesh_naive`), `crates/game_client/src/terrain/chunks.rs` (`to_bevy_mesh`)
- `Mesh::ATTRIBUTE_COLOR = MeshVertexAttribute::new("Vertex_Color", 5, VertexFormat::Float32x4)` (16 B/vertex). `MeshCompressionArgs::regular()` can quantise colour to `Unorm8` ("No change is needed in shaders") — `bevy_mesh-0.20.1/src/mesh.rs:388-389, 270-306`
- `VertexAttributeValues` includes `Unorm8x4(Vec<[u8;4]>)` and `Uint32(Vec<u32>)`, so a custom packed tint attribute is possible — `bevy_mesh-0.20.1/src/vertex.rs:339, 385`. The custom attribute example declares `MeshVertexAttribute::new("BlendColor", 988540917, VertexFormat::Float32x4)` and specialises the pipeline — `bevy-0.20.1/examples/shader_advanced/custom_vertex_attribute.rs:26-27`
- `ExtendedMaterial<B: Material, E: MaterialExtension>` with `MaterialExtension: Asset + AsBindGroup + Clone + Sized`, overridable `vertex_shader`, `fragment_shader`, `specialize`, and bindless support. The extension's bindings start at slot 100. Shaders are `.wesl` — `bevy_pbr-0.20.1/src/extended_material.rs:31-182`, `bevy-0.20.1/examples/shader/extended_material.rs`
- Storage buffers in 0.20 are `bevy::render::storage::ShaderBuffer` assets, bound with `#[storage(0, read_only)] colors: Handle<ShaderBuffer>`, updatable through `Assets<ShaderBuffer>::get_mut`. Per-entity selection uses `MeshTag::new(u32)` — `bevy-0.20.1/examples/shader/storage_buffer.rs`; `bevy_render-0.20.1/src/storage.rs:60`
- `MeshTag` is "an arbitrary index used to identify the mesh instance when rendering", read in the shader via `bevy_pbr::mesh_bindings::mesh` `tag`. It is free for app use unless a `GpuComponentArrayBuffer` manages it — `bevy_mesh-0.20.1/src/components.rs:182-205`
- `AsBindGroup` texture bindings accept `dimension = "2d_array"` and `"3d"` — `bevy_render_macros-0.20.1/src/as_bind_group.rs:1241, 1613-1614`
- The project mandates one shared bindless material for batching (toon-rendering skill, `AGENTS.md`) — `D:/Developpment/voxel-mmo/AGENTS.md` (skill list: "le matériau unique bindless pour le batching GPU")

### Inferences
- Option V (vertex, recommended now): add `tint: Vec<[u8;3]>` or a tint-slot id to `ChunkMesh`, or keep `blocks` and look up the column plane in `to_bevy_mesh`. Multiply into the colour already computed. Cost: one lattice lookup per vertex, 0 extra GPU bytes, no shader or material change. Only blocks whose definition has a tint source are affected.
- Option S (shader): one global `ShaderBuffer` holding 33×33 RGBA8 planes per loaded column (≈2.5 MB for 197 columns × 3 channels). Each chunk entity gets `MeshTag(slot)`, and the fragment shader indexes by `floor(world.xz) - column_origin`. This decouples tint from geometry (greedy quads can span gradients, and a biome update re-uploads one plane with no remesh). The cost is a shader extension, slot allocation, and `MeshTag` conflicts if `GpuComponentArrayBuffer` is used later.
- Greedy meshing with option V: two faces merge only if all per-vertex attributes match. In a 2r+1-wide gradient band nothing merges, while biome interiors (uniform tint) merge normally. A conservative rule is "merge only when the tint plane is homogeneous over the quad". That is the same constraint AO already imposes on greedy meshing.
- Remesh trigger: with V, a column's blended plane depends on the 8 neighbour columns. Late-arriving biome data for a neighbour means remeshing the dirty columns' surface chunks (the existing "reloading a neighbour discards older async results" path in `meshing.rs`). If biome data rides inside `ChunkData`, the existing 26-neighbour gate covers it with no new logic.

### Gaps
- I did not verify that `ExtendedMaterial` with a custom vertex attribute and `ShaderBuffer` stays bindless-compatible in 0.20 (`bindless_supported` requires both base and extension to support it).
- Whether `MeshTag` survives automatic batching / multi-draw-indirect paths in 0.20 is not checked beyond the doc comment.

## 5. Data model in content packs

### Takeaway
Keep the wire format id-only (biome ids from a synced registry, like Minecraft's Registry Data packet). Put a `tint` source on block definitions (`none | grass | foliage | water`, an index into a small fixed list of tint channels) and a per-biome colour table in the content pack. Colormap images can come later if climate values are ever sent.

### Cited Findings
- Minecraft: biome ids are global registry ids synced in the Configuration phase — [minecraft.wiki protocol Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format). Grass and foliage colours come from colormaps indexed by temperature/downfall, with per-biome overrides. Water colour is a direct per-biome value — [minecraft.wiki, Biome](https://minecraft.wiki/w/Biome)
- Modded tint providers: Fabric's `BlockTintSource` has `colorInWorld(...)` (position-dependent) and `color(BlockState)` (fixed), registered per block via `BlockColorRegistry` — [Fabric docs, Block Tinting 26.1.2](https://docs.fabricmc.net/26.1.2/develop/blocks/block-tinting)
- Our blocks are RON entries with a required `color: (r,g,b)`, e.g. `(name: "core:stone", color: (140, 145, 158))`, parsed with validation — `D:/Developpment/voxel-mmo/crates/game_content/src/blocks.rs`
- Biomes are a 3-entry const table (`Plains`, `Desert`, `Mountains`) with a climate point and surface block names. "W4 moves this table to `worldgen.ron`" — `D:/Developpment/voxel-mmo/crates/game_worldgen/src/biome.rs`
- ADR 0015 plans `worldgen.ron` in the `core` pack with `deny_unknown_fields` and error-collecting validation — `docs/adr/0015-crate-game-worldgen.md` line 67

### Inferences
- The client needs a biome registry (name → id, plus the colour table) but not the climate points or surface rules. The colour table belongs in a client-readable content file (e.g. `biomes.ron`: name, grass, foliage, water colours), separate from server-only worldgen parameters. Otherwise the client would load worldgen data it must not use.
- Block colour × biome tint: define the block `color` as the base and tint as a multiplier (Minecraft greyscale-texture style), or make tint replace the colour for tinted blocks. Multiplication keeps a single code path.
- Versioning: biome ids on the wire must resolve against the synced registry (ADR 0012 content sync). Unknown id → fallback colour (magenta, like `block_color`), never a panic. Adding a tint field to `ChunkData` or a new `WorldToClient` variant appended at the end means `PROTOCOL_VERSION` 2 → 3, a changelog entry and a new golden (AGENTS.md invariant 6). A new channel or semantic change also needs an ADR.

### Gaps
- No external survey of other voxel engines' tint data models (Luanti `palette`/`param2`, Veloren, Vintage Story climate colormaps) was done within this budget.
