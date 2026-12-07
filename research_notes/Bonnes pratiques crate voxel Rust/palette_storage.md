# Palette-based voxel chunk storage in production engines (state as of late 2026)

Target design being evaluated: `enum ChunkStorage { Uniform(BlockId), Paletted { palette: Vec<BlockId>, bits: u8 /*1,2,4,8*/, data: Vec<u64> }, Direct(Box<[BlockId; 32768]>) }`, 32^3 chunks, `BlockId(u16)`.

Method note: 19 tool calls. The primary sources were the minecraft.wiki protocol page, the Azalea and Valence Rust source (both reimplement vanilla Minecraft behaviour), Veloren source on GitLab, the zeux.io blog, the Vintage Story forum (with a team lead reply), and the Voxel Tools spec. I could not fetch the decompiled vanilla Java source, the Luanti `world_format.md` (404 on the mirror I tried) or the r/VoxelGameDev thread (403). Those points are marked as gaps.

## 1. Minecraft Java PalettedContainer (1.16+ / 1.18+): palette types, thresholds, u64 spanning, resize, shrink

### Takeaway
Minecraft has four palette tiers by bits per entry (BPE). For block states: 0 bits is single-value, 1 to 4 bits is Linear (always stored at 4 bits), 5 to 8 bits is HashMap, and above 8 bits it switches straight to Global/Direct (about 15 bits). Since 1.16, entries never span a u64: the leftover high bits are padding. On write, the container only grows by +1 bit. Nothing shrinks during gameplay writes.

### Cited Findings
- Network format table: Single valued = 0 BPE (one VarInt, empty data array); Indirect = 4 to 8 BPE for blocks and 1 to 3 for biomes; Direct = 15 BPE for blocks and 7 for biomes. The client computes the Direct value at runtime from the global palette size, and mods can raise it up to 31. — [minecraft.wiki, Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- A BPE value missing from the table is rounded up to the next listed value, or down to Direct if it is above the max. Such values "should not be used". If the Direct width is at or below the Indirect max, Direct is never used. — [minecraft.wiki Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- "Entries do not span long boundaries", and the padding sits in the most significant bits. This has been true since 1.16; earlier versions packed tightly across longs with no padding. — [minecraft.wiki Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Length formula: entries per long = floor(64 / BPE), and longs = ceil(entries / entries_per_long). The wiki warns that `entries*BPE/64` is wrong because of the padding. Since 1.21.5 the length is not sent on the wire; the receiver computes it. A section holds 4096 block entries and 64 biome entries. Order is x fastest, then z, then y. — [minecraft.wiki Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Mapping from BPE to palette kind, as reimplemented by Azalea (Rust Minecraft client). Blocks: `0 => SingleValue, 1..=4 => Linear, 5..=8 => Hashmap, _ => Global`. Biomes: `0 => SingleValue, 1..=3 => Linear, _ => Global`, with no HashMap tier. — [azalea_world palette/container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html)
- Resize: when a value is missing and `palette.len() < 1 << bits_per_entry`, it is appended. Otherwise `on_resize(bits_per_entry + 1, value)` re-encodes everything through `copy_from`. In practice blocks go Linear(4) → HashMap(5) → Global (bit width from the registry max state, `u32::BITS - leading_zeros(MAX_STATE)`). A SingleValue container that receives a different value resizes to 1 bit, which the strategy maps to Linear at 4 bits. — [azalea container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html)
- Shrink: in Azalea, `bits_per_entry` only increases through `on_resize`. "Nothing removes palette entries or lowers the bit width after a write." A container can only come back smaller when it is rebuilt from a packet (`new()`/`read()`). — [azalea container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html)
- Vanilla `PalettedContainer` has a `pack(IdMap, Strategy)` method that returns `PalettedContainerRO.PackedData` (the on-disk codec form), separate from `write(FriendlyByteBuf)` (network). — [NeoForge 1.19.3 javadoc PalettedContainer](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.19.3/net/minecraft/world/level/chunk/PalettedContainer.html); [NeoForge 1.20.6 javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.20.6-neoforge/net/minecraft/world/level/chunk/PalettedContainer.html)
- MC-239610: 1.17 derived bits per block from the size of the data array, while 1.18 derives it from the palette size, so some old saves were rejected. MC-238056 reports that the new 1.18 deserialization "eliminates duplicate palette entries". — [MC-239610](https://bugs.mojang.com/browse/MC-239610); [MC-238056](https://bugs-legacy.mojang.com/browse/MC-238056)

### Inferences
- Minecraft never uses 1, 2 or 3 bits for blocks. Linear starts at 4 bits even with 2 entries, so it trades a few KiB per section for fewer re-encodes. Its effective tiers are 0 / 4 / 5 to 8 / 15. The proposed 1/2/4/8 ladder is more memory-aggressive and needs more resizes.
- The no-spanning rule (1.16+) exists to simplify get/set: one u64 read per access, no two-word stitching. With power-of-two widths (1, 2, 4, 8) nothing is wasted, because each width divides 64.
- Vanilla having a distinct `pack()` codec path for disk suggests it rebuilds the palette at save time, so unused entries get pruned on save. I could not verify this from source (see Gaps).

### Gaps
- I could not read the vanilla Java body of `pack()` or `Strategy.getConfiguration`. Whether vanilla prunes unused palette entries on save (and whether it does on network send) is unconfirmed. The pre-1.18 hint (MC-239610) only shows that the formula changed.

## 2. Other engines: Roblox, Veloren, Vintage Story, Luanti, Voxel Tools, Rust crates

### Takeaway
Only Minecraft-derived engines and Vintage Story use a per-chunk palette with bit packing. Roblox stores rows: a row is either a single-material byte or raw data. Veloren stores sparse 4x4x4 groups over a "default" voxel, plus uniform `above`/`below` values per column. Voxel Tools (Godot) uses raw channels with a per-channel "uniform" mode. All of them have a strong uniform/default fast path. In Rust, Valence's `PalettedContainer { Single, Indirect, Direct }` is the closest match to the target enum.

### Cited Findings
**Roblox (zeux.io, 27 Mar 2017)**
- A voxel is a material byte plus an occupancy byte (2 bytes). The world is a sparse hash map of 32^3 chunks. Each chunk holds 1024 rows of 32 voxels. An unallocated row is one material byte with implicit default occupancy. An allocated row is a 2-byte header pointing into a linear array of raw row data. Reads are O(1). Writes use a "mark-then-write" pass that can repack the chunk. — [zeux.io Voxel terrain: storage](https://zeux.io/2017/03/27/voxel-terrain-storage/)
- Worst-case overhead is 2 KB per 64 KB chunk. A one-voxel layer shrinks from 64 KB to 2 KB. Over about 1 billion non-empty voxels, memory goes from 2973 MB unpacked to 488 MB row-packed (0.49 B/voxel). — [zeux.io](https://zeux.io/2017/03/27/voxel-terrain-storage/)
- The author accepts slower writes in exchange for fast reads, because every subsystem reads voxels. — [zeux.io](https://zeux.io/2017/03/27/voxel-terrain-storage/)

**Veloren (GitLab master, `common/src/terrain/chonk.rs`, `common/src/volumes/chunk.rs`)**
- `Chonk` is a vertical `Vec<SubChunk>` starting at `z_offset`, with `below: V` and `above: V` defaults. Positions outside the stored range return those defaults with no storage. `set` allocates sub-chunks only when the value differs from the default. — [veloren chonk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/chonk.rs)
- `defragment` compacts each sub-chunk, then truncates homogeneous sub-chunks at the top equal to `above` and drains those at the bottom equal to `below`. "Sub-chunks are only removed here, never during `set`." — [veloren chonk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/chonk.rs)
- `Chunk<V,S,M>`: "The volume is spatially subdivided into groups of 4*4*4 blocks." Storage is `indices: Vec<u8>` (one per group, 256 groups) plus `vox: Vec<V>` (materialized groups) plus a `default: V`. An index past the stored count means the whole group equals `default`. — [veloren chunk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/volumes/chunk.rs)
- `defragment` ("Compress this subchunk by frequency") finds the value that fills the most homogeneous groups, makes it the new `default`, and rebuilds `vox`. `homogeneous()` is only accurate right after a `defragment`. — [veloren chunk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/volumes/chunk.rs)

**Vintage Story (forum analysis by Ivelieu, Feb 2026, reply from the team lead)**
- Chunks are protobuf blobs in SQLite `.vcdbs`. A column is split into 32x256x32 `WorldChunk`s, which hold 32^3 `ChunkDataLayer`s for blocks, fluids and light. Each layer has an `int[]` palette plus bit planes `int[][] dataBits`: each bit of a palette index is stored in a separate integer array. The bit width grows with the palette size. — [Vintage Story forum topic 19778](https://www.vintagestory.at/forums/topic/19778-understanding-and-improving-the-games-savefiles-serialization-and-compression/)
- The author calls the bit-plane lookup slow and the always-full light layer "incredibly wasteful". Saves use zstd at level -3. Per-table fast-lzma2 gave about 12x on chunk data (3.4x overall) with no noticeable load/save cost. Tyron (team lead): "We will take a closer look at this likely for 1.23." — [VS forum](https://www.vintagestory.at/forums/topic/19778-understanding-and-improving-the-games-savefiles-serialization-and-compression/)

**Luanti / Minetest**
- A MapBlock is 16x16x16 nodes. After decompression, param0 (content id) is one byte per node when content_width = 1 and two bytes when it is 2, followed by param1/param2 arrays. A name-id mapping maps content ids to node names. — [docs.luanti.org Basic data structures](https://docs.luanti.org/engine/basic-data-structures); [world_format.md mirror](https://gogs.librecmc.org/OWEALs/minetest/src/5.8.0/doc/world_format.md)
- Since block serialization version 29, zstd replaces zlib. — [world_format.md mirror](https://gogs.librecmc.org/OWEALs/minetest/src/5.8.0/doc/world_format.md)

**Voxel Tools (Godot, Zylann) block format v2**
- There are 8 channels, each with a depth of 8, 16, 32 or 64 bits and a compression mode. Mode `COMPRESSION_UNIFORM` stores a single value, and "unused channels will always use this mode". The outer wrapper is none or LZ4 (the default). No palette. The page notes that it describes an old version of the format. — [Voxel Tools block format v2](https://voxel-tools.readthedocs.io/en/latest/specs/block_format_v2/)

**Rust crates**
- Valence (Rust Minecraft server): `enum PalettedContainer<T, LEN, HALF_LEN> { Single(T), Indirect(Box<Indirect>), Direct(Box<[T; LEN]>) }`, with `Indirect { palette: ArrayVec<T,16>, indices: [u8; HALF_LEN] }`, which is fixed nibble (4-bit) storage. Single → Indirect on the first different write. Indirect → Direct when the 16-entry palette is full. `shrink_to_fit()` (explicit, never during `set`) rebuilds the palette from the values in use and demotes to Single/Indirect, including Direct back to Indirect when there are 16 or fewer distinct values. Wire encoding packs `64 / bits` values per u64 with no spanning. — [valence paletted_container.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs)
- Azalea (Rust client) mirrors vanilla: SingleValue / Linear / Hashmap / Global, grows by +1 bit, never shrinks on write. — [azalea container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html)
- `palettevec` 0.4.0 (2 Jun 2025, MIT/Apache-2.0): generic palette-compressed vector, `HybridPalette` (array, then HashMap above a threshold), `AlignedIndexBuffer`. No published benchmarks. — [lib.rs palettevec](https://lib.rs/crates/palettevec)
- Other Minecraft-style Rust implementations exist: oxidized-mc/chunks (`PalettedContainer`, `BitStorage`), swarm-bot, mc-core (`PackedArray` + `Palette`). — [oxidized-mc/chunks](https://github.com/oxidized-mc/chunks); [swarm-bot chunk.rs](https://docs.rs/crate/swarm-bot/0.3.4/source/src/storage/chunk.rs); [mc-core chunk.rs](https://docs.rs/crate/mc-core/latest/source/src/world/chunk.rs)
- OgyrecDev "Palette-Based Voxel Chunk Storage" (D. Yenikeiev, 28 Jul 2025, updated Jul 2026) suggests an enum with `Uniform(BlockId)`, power-of-two widths (2→1 bit, 4→2, 16→4, 256→8), and warns that palette indices are storage details that may change on rebuild or compaction. Persistent references must use global IDs. — [ogyrecdev.github.io](https://ogyrecdev.github.io/posts/efficient-block-storage-palettes)

### Inferences
- The proposed three-variant enum matches Valence's design almost exactly (Single/Indirect/Direct, explicit `shrink_to_fit`). Valence picks one fixed 4-bit width for simplicity. Minecraft picks 4 to 8 bits.
- Veloren and Roblox show that a uniform/default fast path at a finer grain than the chunk (rows, 4^3 groups, sub-chunk columns) is a real alternative to palettes. That is out of scope here, but if profiling shows many "nearly uniform" chunks, it is the next step.
- Vintage Story's bit-plane layout is a cautionary example: their own community measures it as slow. Contiguous packed u64 (Minecraft/Valence style) is the mainstream choice.

### Gaps
- I did not find a bevy_voxel_world or block-mesh-rs paletted storage. block-mesh works on caller-provided flat arrays, so it is not a storage design (not verified this session).
- The Luanti in-memory representation (as opposed to the file format) was not checked.
- A secondhand figure attributed to a Vintage Story developer ("~32 KB indices + ~0.5 KB palette per chunk") appeared only in a search snippet. Unverified, not used.

## 3. Power-of-two widths (1,2,4,8) vs arbitrary widths (3,5,6,7)

### Takeaway
No published benchmark compares them directly. Minecraft accepts any width from 4 to 8 bits in its indirect tier with no spanning, so 3/5/6/7 waste a few bits per u64. For 32^3 = 32768 entries, the arithmetic below shows arbitrary widths save 12 to 25% over the next power of two. Power-of-two widths keep indexing to shifts and masks, and stay byte-aligned, which matters for compression (section 7).

### Cited Findings
- Minecraft uses every width from 4 to 8 (+1 bit per resize), with floor(64/BPE) entries per long and padding in the high bits. — [minecraft.wiki Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format); [azalea container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html)
- The OgyrecDev post recommends power-of-two widths and calls bit packing a memory-vs-complexity trade-off. It does not measure arbitrary widths. — [ogyrecdev](https://ogyrecdev.github.io/posts/efficient-block-storage-palettes)
- Valence uses one fixed 4-bit width (nibbles in `[u8]`) and goes straight to Direct beyond 16 entries. — [valence paletted_container.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs)

### Inferences (my own arithmetic, 32768 entries, no-span packing)
| bits | entries/u64 | u64 count | bytes |
|---|---|---|---|
| 1 | 64 | 512 | 4 096 |
| 2 | 32 | 1 024 | 8 192 |
| 3 | 21 | 1 561 | 12 488 |
| 4 | 16 | 2 048 | 16 384 |
| 5 | 12 | 2 731 | 21 848 |
| 6 | 10 | 3 277 | 26 216 |
| 7 | 9 | 3 641 | 29 128 |
| 8 | 8 | 4 096 | 32 768 |
| 9 (hypothetical) | 7 | 4 682 | 37 456 |
| Direct u16 | – | – | 65 536 |
- Compared with the next power of two: 3 bits saves 24% vs 4; 5 bits saves 33% vs 8; 6 saves 20%; 7 saves 11%. In absolute terms that is at most about 11 KiB per chunk.
- Cost of arbitrary widths: `word = i / per_word`, `shift = (i % per_word) * bits`. Since `per_word` is not a power of two, this is a division (the compiler turns it into a multiply only if the width is a compile-time constant, which a runtime `bits: u8` is not, unless you dispatch per width). Power-of-two widths give `word = i >> log2(64/bits)` and `shift = (i & mask) << log2(bits)`, with no division.
- Power-of-two widths of 8 bits or fewer never straddle a byte, so the packed stream keeps byte-level structure that LZ4/zstd can match. Widths 3/5/6/7 straddle bytes and mix neighbouring voxels within each byte.
- Recommendation: keep 1/2/4/8. If memory profiling later shows many chunks with 17 to 32 entries (5 bits, stored at 8), add 5/6 as a measured optimization rather than up front.

### Gaps
- I found no measured get/set throughput numbers comparing power-of-two and arbitrary widths in any engine.

## 4. Palette compaction / GC: refcounts vs periodic recompaction; when; demotion to Uniform

### Takeaway
Every production or engine-grade implementation I found compacts explicitly and out of band: Veloren `defragment`, Valence `shrink_to_fit`, Minecraft rebuilding on decode/pack. None compacts inside `set`. Refcounts per palette entry exist in the hobby/wiki design (free-slot reuse), but not in Minecraft, Valence or Veloren.

### Cited Findings
- Minecraft/Azalea: no palette shrink or width decrease on write. A smaller width only appears when the container is rebuilt from data. — [azalea container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html)
- Valence `shrink_to_fit()`: rebuilds the palette with only the values in use. One value left → `Single`. Direct with 16 or fewer distinct values → Indirect/Single. Its test calls it after every random write to check correctness. — [valence paletted_container.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs)
- Veloren: `defragment` is the only place where sub-chunks are removed ("never during `set`"). Chunk-level `defragment` re-chooses the default by frequency. `homogeneous()` is only accurate right after a defragment. — [veloren chonk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/chonk.rs); [veloren chunk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/volumes/chunk.rs)
- Voxel.Wiki/Reddit 2018 design ("Palette-based compression for chunked discrete voxel data"): each palette entry carries a refcount, incremented on reuse and decremented on overwrite. Entries at zero become free slots. The code shrinks the index width when the palette falls well below the next power of two. (Seen only via search excerpts; the page returned 403.) — [r/VoxelGameDev thread (redlib mirror)](https://redlib.hbubli.cc/r/VoxelGameDev/comments/9yu8qy/palettebased_compression_for_chunked_discrete)
- OgyrecDev: palette indices can change on rebuild/compaction/reorder, so they must never serve as persistent identities. — [ogyrecdev](https://ogyrecdev.github.io/posts/efficient-block-storage-palettes)

### Inferences
- Recommended policy for the MMO: no refcounts in the hot path. `set` only ever grows (append to the palette; widen on overflow). A `compact()` method rebuilds palette, width and variant from a full scan: it counts occurrences in a `[u32; palette.len()]`, drops zero-count entries, remaps, picks the smallest width, demotes to `Uniform` if one entry is left, and demotes Direct → Paletted if 256 or fewer distinct values remain. Call it:
  1. before serializing for disk save (the chunk is written anyway, so the scan is amortized),
  2. before the first send of a chunk to clients / building the cached wire blob,
  3. optionally when a dirty chunk has gone quiet (no edits for N ticks), so long-lived server memory doesn't keep stale entries.
- Free-slot reuse without refcounts: on `set`, before widening, you can check whether the overwritten value's index is now unused. That needs a count, so a lighter option is to always widen and let `compact()` fix it later. Worst case: a chunk that churns through many distinct blocks ratchets up to 8 bits or Direct until the next compaction. That is bounded (at most 64 KiB) and acceptable.
- A refcount array (`Vec<u16>` alongside the palette; u16 suffices because the max count is 32768, which fits in u16) is the alternative if exact live demotion matters, for example for a uniform test on every edit. It costs one extra read-modify-write per `set`. It also lets you detect "chunk became uniform" in O(1), but that is rarely needed outside the mesher or save paths.
- For determinism (game_sim invariant), the rebuilt palette order must be deterministic. Sort by first occurrence in index order, or by BlockId. Never use HashMap iteration order.

### Gaps
- Not found: how often vanilla Minecraft compacts in memory during play, or any measurement of memory saved by compaction in practice.

## 5. Threshold for switching to Direct (raw u16 array)

### Takeaway
Minecraft goes to Direct (Global) once more than 256 distinct states are needed in a 16^3 section (beyond 8 bits). Valence goes Direct beyond 16 entries. For `BlockId(u16)` with 1/2/4/8 widths, ">256 entries → Direct" is the natural and Minecraft-consistent cutoff.

### Cited Findings
- Minecraft block states: HashMap palette up to 8 BPE, then Global at the registry width (about 15 bits vanilla). — [azalea container.rs](https://azalea.rs/src/azalea_world/palette/container.rs.html); [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Valence: Indirect palette capacity is 16 (`ArrayVec<T,16>`), and a failed `try_push` expands to `Direct(Box<[T; LEN]>)`. — [valence](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs)
- OgyrecDev: u8 indices plus a 256-entry u16 palette is about 32.5 KiB (33 280 B) vs 64 KiB direct for 32^3. u16 indices would be 64 KiB, the same as direct, so palettes only help when the index is narrower than the BlockId. — [ogyrecdev](https://ogyrecdev.github.io/posts/efficient-block-storage-palettes)

### Inferences
- With u16 BlockId, a 9 to 15 bit paletted tier would save 37 to 60 KiB vs 64 KiB at best, while adding a palette lookup on every read. Skip it: Direct above 256 entries.
- A 32^3 chunk is 8 Minecraft sections in volume. More than 256 distinct blocks in one 32^3 chunk should be rare in natural terrain but possible in player builds. Expect Direct to show up mostly in heavily built areas.
- Rust note: `Box::new([BlockId(0); 32768])` can build the 64 KiB array on the stack first (risky in debug builds). Prefer `vec![b; 32768].into_boxed_slice().try_into()`, which yields `Box<[BlockId; 32768]>` with no stack copy. Since `try_into` returns a `Result`, map its error to a typed error so the code doesn't `unwrap` in crates that forbid it, or build the box through `Box<[T]>` and keep that type.

## 6. Uniform / single-value optimization and its prevalence

### Takeaway
Every engine studied has a uniform fast path: Minecraft (single-valued palette, 0 BPE, empty data array), Valence `Single`, Veloren `above`/`below` and the group default, Roblox unallocated rows, Voxel Tools `COMPRESSION_UNIFORM`. I found no published statistic on the share of all-air or all-stone chunks.

### Cited Findings
- Minecraft single-valued: BPE 0, one VarInt, data array empty. — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Veloren stores nothing above `max_z` or below `min_z` (implicit `above`/`below`), and `defragment` trims homogeneous sub-chunks at both ends. This is an explicit bet that whole vertical slabs are uniform. — [veloren chonk.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/chonk.rs)
- Roblox: a uniform all-solid or all-air chunk encodes in 256 bytes of RLE. Unallocated rows cost one byte. — [zeux.io](https://zeux.io/2017/03/27/voxel-terrain-storage/)
- Voxel Tools: unused channels always use uniform mode. — [Voxel Tools v2](https://voxel-tools.readthedocs.io/en/latest/specs/block_format_v2/)

### Inferences
- In a heightmap world with 32^3 cubic chunks, every chunk fully above the surface (air) or fully below it (stone, if no caves or ores) is uniform. In typical terrain that is likely the majority of loaded chunks, but this is unmeasured. Recommended: add a metric (counts per variant and bits) to the server and measure on real generation, as OgyrecDev advises.
- Ore and cave generation break "all-stone" uniformity. Underground chunks will mostly be 2 to 8 bit paletted, not Uniform.
- `Uniform` must be reachable both at generation (the generator emits Uniform directly, without filling 32768 entries) and via `compact()`.

### Gaps
- No source gives measured percentages of uniform chunks, for Minecraft or anyone else.

## 7. Serialization / wire layout and compression (lz4/zstd): packed bits vs raw indices

### Takeaway
Wire formats that persist palettes copy the in-memory layout: Minecraft sends `bits` + palette + packed u64s, and Valence encodes the same way. Engines that don't use palettes serialize byte-aligned data (RLE in Roblox, u8/u16 arrays in Luanti) and then apply LZ4/zstd. No source benchmarks zstd on packed vs byte indices for voxel chunks. The weak evidence available favours byte-aligned input.

### Cited Findings
- Minecraft network: `u8 bits_per_entry`, then the palette (VarInt length plus VarInt global IDs) for indirect or one VarInt for single, then the packed long array (length implicit since 1.21.5). — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Valence `encode_mc_format`: Single writes bits=0 + value; Indirect writes `max(min_indirect_bits, bit_width(len-1))` bits + palette + packed indices (or falls back to direct form); Direct writes all values. `encode_compact_u64s` puts value i at shift `i*bits` with no spanning. — [valence](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs)
- Roblox: on disk, byte-level RLE (lead byte: 6-bit material, occupancy flag, run flag; runs up to 256), optionally followed by LZ4/zstd. About 1 billion voxels: RLE 73 MB, RLE+LZ4 50 MB, RLE+zstd 38 MB. The network uses a bit-packed RLE at 59 MB. RLE gives 2x to 30x on real content. — [zeux.io](https://zeux.io/2017/03/27/voxel-terrain-storage/)
- Luanti: param0 as u8 or u16 per node (content_width), zstd since serialization version 29. — [world_format.md mirror](https://gogs.librecmc.org/OWEALs/minetest/src/5.8.0/doc/world_format.md); [docs.luanti.org](https://docs.luanti.org/engine/basic-data-structures)
- Vintage Story: protobuf blobs, zstd level -3. Switching to fast-lzma2 gave about 12x on chunk data. — [VS forum](https://www.vintagestory.at/forums/topic/19778-understanding-and-improving-the-games-savefiles-serialization-and-compression/)
- Voxel Tools: raw channels at 8/16/32/64-bit depth, uniform mode, outer LZ4 by default. — [Voxel Tools v2](https://voxel-tools.readthedocs.io/en/latest/specs/block_format_v2/)
- A Rust gist demo claims bit-packing before zstd can produce larger output than raw values, because it breaks byte-aligned patterns. The results appear only in code comments, so it is unverified. — [gist agavra](https://gist.github.com/agavra/f35157b04000dc611f167968f5cbc164)

### Inferences
- Recommended wire/disk layout for the MMO (mirrors memory, so there is no transcoding step):
  `u8 tag (0=Uniform,1=Paletted,2=Direct)` | Uniform: `u16 block` | Paletted: `u8 bits`, `u16 palette_len`, `palette_len × u16`, `data` as little-endian u64s (`ceil(32768*bits/64)` words, implicit length) | Direct: `32768 × u16 LE`. Compact before encoding.
- Compression: with power-of-two widths of 8 bits or fewer, the packed bytes are already byte-aligned, so LZ4/zstd still find repeats (a run of identical voxels gives repeating bytes). Unpacking to one u8 per voxel before compressing may compress better at 1/2/4 bits, but it costs a transcoding pass. This is the open question to benchmark: compress (a) packed u64 LE vs (b) u8 indices per voxel, with lz4_flex and zstd levels 1 and 3, on real generated chunks. Apply the same test to Direct: u16 LE vs byte-shuffled (all low bytes, then all high bytes).
- Uniform chunks should bypass the compressor: 3 bytes raw beats any framed compressed output.
- Validate on decode (network/disk = untrusted): `bits ∈ {1,2,4,8}`, `1 ≤ palette_len ≤ 1<<bits` (and ≥ 2 for Paletted), exact data length, every index < palette_len, every BlockId known to the registry. Decode errors must be typed, never panics (project invariant 3).

### Gaps
- I found no measured comparison of zstd/lz4 ratios on packed vs byte-aligned palette indices for voxel chunks. The only evidence is the unverified gist above and Roblox's choice of byte-aligned RLE.
- Minecraft's on-disk chunk sections (Anvil NBT, zlib per chunk) were not re-checked this session.
