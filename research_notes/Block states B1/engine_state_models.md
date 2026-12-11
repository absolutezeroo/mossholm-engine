# Block state models in established voxel engines, and what each costs at 32³ paletted u16 chunks (B1)

Research date: 2026-12-11. Builds on `reports/Block system.md` and `research_notes/Block system/block_data_model.md`
(not repeated here: the three-model taxonomy, NeoForge's "different name = different block" rule, Bedrock traits/permutations
basics, Luanti paramtype2 list, Veloren's 4-byte `Block`, the recommendation "one `BlockId` per state"). This note
verifies, fills gaps and quantifies. Our format, from `docs/adr/0005-chunk-format.md` (read 2026-12-11): `Uniform(BlockId)`
| `Paletted { palette: Vec<BlockId>, bits ∈ {1,2,4,8} }` (palette 2..=256 entries) | `Direct([u16; 32768])` when the palette
exceeds 256; encoding = 2 header bytes + (2 + 2n + 512 × bits × 8) bytes for Paletted, 65,538 bytes for Direct; zstd level 1
measured at 8,344 → 430 bytes on average for 403 generated surface chunks (ratio 19.4). Ids are per-world, persisted,
append-only, never reused (ADR 0009).

Method note: Minecraft state counts below were **computed by me** from the PrismarineJS `minecraft-data` `blocks.json` files
(community dataset with `minStateId`/`maxStateId`/`defaultState` per block; downloaded 2026-12-11 from
`raw.githubusercontent.com/PrismarineJS/minecraft-data/master/data/pc/<version>/blocks.json`). The dataset is not Mojang's,
but its 1.20.2 total (24,276 states, needs 15 bits) agrees with the Minecraft Wiki's statement that vanilla 1.20.2 needs
15 bits, and its default-state offsets reproduce the ordering rule (section 4). Our-format byte counts are computed from the
ADR 0005 encoding formula; compressed sizes for state-heavy chunks are **not measured** (no code was run on our codec).

## 1. Exact per-voxel data layout, real-world state/id counts, and limits hit, per engine

### Takeaway
Two engines store state *in the id* (Minecraft Java runtime ids, Bedrock runtime ids/permutations; Vintage Story variants
are ids too), two store it *beside the id* in fixed bits (Luanti `param1`/`param2`, Veloren's 3 data bytes), and Hytale
(community-documented, speculative) stores rotation and multi-block "filler" in separate per-section palettes next to the
block id. Every engine that started with small fixed fields ran out: Minecraft's 12-bit id + 4-bit metadata (1.13
Flattening), Bedrock's 8-bit id + 4-bit data ("we ran out of IDs in Update Aquatic"), Luanti's 8-bit content id (map format
24 widened it to u16).

### Cited Findings
**Minecraft Java (1.13+, "the Flattening")**
- Pre-1.13 storage: "12 bits for a base type and 4 bits for «metadata» (16 possible values per base type)"; logs had to be split across two base ids because wood type × direction exceeded 16 values. — [Sponge docs, block concepts](https://docs.spongepowered.org/6.0.0/no/plugin/blocks/concepts.html) (seen as search summary, not fetched in full); Yarn's `BlockStateFlattening` datafixer maps legacy ids written as `(id << 4) | metadata`. — [Yarn 1.21.4 BlockStateFlattening](https://maven.fabricmc.net/docs/yarn-1.21.4+build.5/net/minecraft/datafixer/fix/BlockStateFlattening.html) (search summary)
- Forge docs on the old metadata: "confusing and limited" because "it was stored as only a number alongside the block ID", and "no one could know what they represent unless they had access to the source code and comments"; "Only the most basic properties of a block should be put into a `BlockState`"; "if it has a different name, it should be a separate block". — [Forge docs 1.14.x, Block states](https://docs.minecraftforge.net/en/1.14.x/blocks/states/)
- The Flattening (Java 1.13) "modified the IDs of many blocks, items, …", "removed numeric IDs" and "added and removed some block states"; e.g. granite/diorite became separate names. — [Java Edition 1.13/Flattening, Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_1.13/Flattening)
- Wire layout (per 16³ section, 4096 entries): single-valued (0 bits), indirect (4–8 bits, indices into a section palette of global state ids), direct (15 bits of global state id); "encoding any of the IDs in the global block state palette as of vanilla 1.20.2 requires 15 bits"; with mods "this increase can go up to 31 bits per entry"; biomes 0 / 1–3 / 7 bits. — [Java Edition protocol/Chunk format, Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Disk layout: per-section palette of names + `properties`, at least 4 bits per index (already cited in `block_data_model.md` §1, [Chunk format](https://minecraft.wiki/w/Chunk_format)).
- Computed state counts (PrismarineJS data, see method note):

  | Version | Blocks | Block states | Bits for a global id | Single-state blocks |
  |---|---|---|---|---|
  | 1.13 | 593 | 8,582 | 14 | 255 |
  | 1.16.2 | 763 | 17,112 | 15 | 295 |
  | 1.17 / 1.18 | 898 | 20,342 | 15 | 347 |
  | 1.19 | 933 | 21,448 | 15 | 355 |
  | 1.20.2 | 1,003 | 24,276 | 15 | 360 |
  | 1.20.4 | 1,058 | 26,644 | 15 | 372 |
  | 1.21.1 | 1,060 | 26,684 | 15 | 372 |
  | 1.21.4 | 1,095 | 27,866 | 15 | 382 |
  | 1.21.11 | 1,166 | 29,671 | 15 | 389 |
  | 26.1 | 1,168 | 29,873 | 15 | 391 |

  Source data: [PrismarineJS minecraft-data](https://github.com/PrismarineJS/minecraft-data) (`data/pc/<v>/blocks.json`).
- A later vanilla release crosses 32,768: "26.3-rc-1's block report has 35,723 states, so the width becomes 16" (issue opened 2026-09-10). — [SteelMC issue #658](https://github.com/Steel-Foundation/SteelMC/issues/658) (third-party server project; UNVERIFIED against Mojang's report)
- Biggest vanilla blocks (1.21.11, computed): `redstone_wire` 1,296 (east/north/south/west ∈ {up,side,none} × power 0–15), `note_block` 1,150 (instrument 23 × note 25 × powered 2; 1,350 in 26.1), `fire` 512 (age 16 × 5 connection booleans), `calibrated_sculk_sensor` 384, each of 26 `*_wall` 324 (east/north/south/west ∈ {none,low,tall} × up × waterlogged), `chiseled_bookshelf` 256, `glow_lichen`/`tripwire`/`resin_clump` 128, each of 58 `*_stairs` 80 (facing 4 × half 2 × shape 5 × waterlogged 2), `*_door` and `*_trapdoor` 64, `*_fence`/`*_pane` 32, `oak_leaves` 28 (distance 7 × persistent × waterlogged), `chest` 24, `furnace` 8, `*_slab` 6, `*_log` 3, `torch` 1, `wall_torch` 4. — computed from [PrismarineJS minecraft-data 1.21.11](https://github.com/PrismarineJS/minecraft-data)
- Distribution (1.21.11, computed): median 4 states per block, mean 25.4; 389 blocks have 1 state, 853 of 1,166 have ≤ 16, 1,071 have ≤ 64, 1,136 have ≤ 256; 30 blocks exceed 256 (the walls, fire, note block, redstone wire). 410 blocks carry `waterlogged`. Walls alone are 8,424 states (28 % of all); stairs 4,640 (16 %). — computed, same source.

**Bedrock Edition**
- Before Beta 1.2.13 blocks were "8-bit ID and 4-bit data", "we can only represent 256 blocks and 16 variants for each block"; "we ran out of IDs in Update Aquatic"; replaced by block states with a PersistentID (NBT name + states) for storage and a per-session RuntimeID for the network; sub-chunk format v8 = several block storages, each paletted with `Paletted1, 2, 3, 4, 5, 6, 8, 16` (32, 16, 10, 8, 6, 5, 4, 2 indices per 32-bit word); "the second storage … is used only for water for now, but we made the format generic" (this is Bedrock's waterlogging layer). — [Tomcc, "Block Changes in Beta 1.2.13" gist](https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37) (author's Mojang affiliation not stated on the page; comments from March 2018)
- Hashed network ids (community): FNV-1a 32-bit (`0x811c9dc5`, prime `0x01000193`) over little-endian NBT `{name, states}` with states sorted by key; `minecraft:unknown` = −2. — [Alemiz112 gist](https://gist.github.com/Alemiz112/504d0f79feac7ef57eda174b668dd345) (community; the StartGame flag name and introduction version were not found: UNVERIFIED)
- Data-driven limits: a world cap of "65,536 permutations that all blocks on a map can generate … due to performance concerns" (warning, blocks marketplace ingestion; page updated 2025-03-05). — [Block States and Permutations, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations). Per block: "A block *cannot* have more than 65,536 permutations … because a block permutation must be representable by 16 bits"; over the limit "some states [are] absent … along with a content log error". — [bedrock.dev, Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations.html) (community). Per state: up to 16 values (community wiki search summary of [bedrock.dev Block States](https://wiki.bedrock.dev/blocks/block-states); not fetched: UNVERIFIED).
- Block traits (page updated 2026-06-11): "These traits let your custom blocks share certain Vanilla block states, so they can use the same functionality": `placement_direction` (`minecraft:cardinal_direction`, `minecraft:facing_direction`, `y_rotation_offset`), `placement_position` (`minecraft:block_face`, `minecraft:vertical_half`), `connection` (`minecraft:cardinal_connections`, requires 1.21.130 + experimental toggle), `multi_block` (`minecraft:multi_block_part`, excludes other traits except `placement_direction`/`cardinal_direction`). The trait only *sets* the state; the pack still writes one permutation per value (e.g. 4 permutations of `minecraft:transformation` rotation for a furnace-like block, 12 for an observer-like block). — [Using Block Traits, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits)

**Luanti (Minetest)**
- `struct alignas(u32) MapNode { u16 param0; u8 param1; u8 param2; }`; `typedef u16 content_t`; `CONTENT_MAX = UINT16_MAX`; `MAX_REGISTERED_CONTENT = CONTENT_MAX - CONTENT_MAX / 10` ("somewhat lower than the maximum content_t value"), i.e. **58,982** (computed); reserved `CONTENT_UNKNOWN 125`, `CONTENT_AIR 126`, `CONTENT_IGNORE 127`; liquid masks `LIQUID_LEVEL_MASK 0x07`, `LIQUID_FLOW_DOWN_MASK 0x08`, `LEVELED_MASK 0x7F`; `getDegRotate` "Rotation in range 0–239 (in 1.5° steps)". — [mapnode.h, Luanti master](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)
- Allocation failure logs "NodeDefManager: Absolute limit reached" and returns `CONTENT_IGNORE`. — [nodedef.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.cpp)
- Mapblock = 16³; node data = `u16[4096]` param0 then `u8[4096]` param1 then `u8[4096]` param2 (4 bytes per node, 16 KiB per mapblock uncompressed, no palette); per-mapblock id→name table; zstd since map format 29 (zlib before). **Before format 24, content ids were 8-bit, and ids with `param0 ≥ 0x80` were `(param0<<4) + (param2>>4)`**, i.e. the high nibble of param2 was borrowed as id bits. — [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- `param1` with `paramtype = "light"` holds two 4-bit light values (with/without sun); "For any `paramtype` other than 'none', param1 is reserved for the engine", same rule for `param2`. paramtype2 bit layouts: `facedir` 0–23 (`/4` axis, `%4` rotation), `4dir` 0–3, `wallmounted` 0–7, `leveled` 0–127, `degrotate` 0–239, `meshoptions` (bits 0–2 shape, 8/16/32 modifiers), `color` (256-pixel palette), `colorfacedir` (3 bits colour = 8 colours, 5 bits facedir), `color4dir` (6 bits = 64 colours, 2 bits dir), `colorwallmounted` (5 + 3), `colordegrotate` (3 + 5 bits, 15° steps), `glasslikeliquidlevel` (6 bits level + 2 connection-disable bits), `flowingliquid` (3 bits level + flow-down bit). — [Nodes, Luanti API](https://api.luanti.org/nodes/)
- Node-count pressure is real in mods: a moreblocks fork is "designed to reduce the number of registered nodes, to avoid the node ID limit"; stairsplus "allows the creation of 49 new shapes for registered nodes". — [moreblocks on ContentDB](https://content.luanti.org/packages/rheo/moreblocks/), [stairsplus API.md](https://cheapiesystems.com/git/dreambuilder_modpack/tree/moreblocks/stairsplus/API.md) (both via search summaries)

**Vintage Story**
- "The first time the game world discovers a block code, it is assigned a block id, which is an integer"; "The mapping of block ids to block codes is persistent for each game world, but the mapping can vary between game worlds"; "the game world stores the blocks as a big 3d dimensional array of integers (each integer is a block id)"; "Each block variant is also called a block type". (Page last edited 2024-01-04.) — [Modding:Block Cardinality, VS Wiki](https://wiki.vintagestory.at/index.php/Modding:Block_Cardinality)
- Variants: "Each *state* will result in a new object, with the state ID being added onto the end of the item's code"; default combine mode Multiply (cartesian), `SelectiveMultiply` with `onVariant`; `skipVariants` / `allowedVariants` (skip wins) to trim; the page has no warning on counts (verified for 1.19.8, edited 2026-05-11). — [Modding:Variants, VS Wiki](https://wiki.vintagestory.at/Modding:Variants)
- Storage (community analysis of the code): 32×32×32 `ChunkDataLayer`s each with an `int[] palette` of block ids and bit-sliced `int[][] dataBits` (`int[bits][1024]`), width growing with palette size (example: 13 entries → 4 bits; an example near-full palette at 15 bits); chunk data and packets compressed with zstd at a hard-coded level −3. — [Ivelieu, "Understanding and improving the game's savefiles" (VS forum, Feb 2026)](https://www.vintagestory.at/forums/topic/19778-understanding-and-improving-the-games-savefiles-serialization-and-compression/) (community, not official)
- The `log-oak-ud`-style code from the brief could not be confirmed on the wiki pages read: UNVERIFIED.

**Veloren**
- `pub struct Block { kind: BlockKind, data: [u8; 3] }`, `#[repr(u8)] BlockKind` (Air 0x00, Water 0x01, Rock 0x10 … Misc 0xFE), `assert!(size_of::<Block>() == 4)`; documented layout `"BBBBBBBB CCCCCCCC AAAAAIII IIIIIIII"`: kind, sprite category, attributes, sprite id; filled blocks store RGB in `data`; sprite attributes (e.g. `Ori`) read/written through the category; `sprite_z_rot` = π/4 × ori (so 8 yaw steps). — [block.rs, Veloren master](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)

**Hytale (speculative: community sources only)**
- Block-type JSON fields: `PlacementSettings.RotationMode` (`FacingPlayer`, `BlockNormal`, `StairFacingPlayer`, `Default`), `RandomRotation` (`None`, `YawPitchRollStep1`, `YawStep1`, `YawStep1XZ`, `YawStep90`), `VariantRotation` (`None`, `Wall`, `UpDown`, `Pipe`, `DoublePipe`, `NESW`, `UpDownNESW`, `Debug`, `All`), `RotationYawPlacementOffset`, `FlipType`, `State.Definitions` (state name → BlockType reference, i.e. a state points to another block type), `ConnectedBlockRuleSet` (`Stair` with `Straight`/`Corner_Left`/… shapes, `Roof`, `Patterned`, `CustomTemplate`), `Support`. — [Hytale Docs pre-release 0.9.0-pre.1, Blocks](https://pre-release.docs.hytale.com/assets/item/block/blocks/?from=release) (hosted on docs.hytale.com but authorship not stated)
- A community re-implementation's `BlockChunk`: "Block data within a 32x32x32 chunk. Stores block types, rotations and filler offsets", `SetBlock(BlockIndex, int block, BlockRotation rotation = default, BlockFiller filler = default)`. — [Shard API docs](https://docs.shard.hytalemodding.dev/api/Shard.Gameplay.Universe.World.Chunks.BlockChunk.html)
- Community format wikis (pages now 404, seen only as search summaries): per-section rotation and filler palettes (empty / half-byte / byte / short), "v5: Added rotation as separate palette", earlier versions encoded rotation in block key strings. — [hytale-formats-wiki](https://bjtmastermind.github.io/hytale-formats-wiki/wiki/Chunk_format) (UNVERIFIED)

### Inferences
- Model taxonomy refined: (A) state in the id (MC, Bedrock, VS); (B) id + fixed dense side bits (Luanti 4 B/node, Veloren 4 B/voxel); (B′) id + separately paletted side channels (Bedrock's second "water" storage; Hytale's rotation/filler palettes, speculative). B′ is the only variant of B that stays cheap on a paletted chunk: an all-default channel is one palette entry.
- Every "fixed few bits" layout was later outgrown (MC 4-bit meta, Bedrock 4-bit data, Luanti 8-bit id borrowing param2 bits, Luanti `colorfacedir` capped at 8 colours, which required a later `color4dir` mode). A layout whose meaning is fixed per block definition (paramtype2) also caps the *combination* of meanings a block may have: a block cannot be both `facedir` (5 bits) and 256-coloured.

### Gaps
- No primary Mojang document states the global state total; counts come from a community dataset (cross-checked).
- No official Vintage Story block-type count or id-width limit was found; VS uses `int` ids per the wiki, the maximum is unknown.
- Hytale chunk layout is community reverse engineering; the official docs page does not describe storage.
- Bedrock per-state "16 values" limit not fetched from a primary page.

## 2. Costs at 32³ paletted chunks storing u16: palette growth, bits, memory, wire, meshing, persistence

### Takeaway
In our format the state model barely changes chunk size for built-up chunks: any chunk with 17–256 distinct ids is 8 bits
per voxel (≈ 32.8 KB raw) whatever the model, so a decorated house (≈ 70–100 distinct states) costs the same as one with
≈ 40 stateless blocks. The sensitive thresholds are 16 → 17 distinct ids (raw 16.4 KB → 32.8 KB, because widths 5–7 do not
exist) and 256 → 257 (Direct, 65.5 KB). Storing derived states (connections, stair shape, leaf distance, waterlogging)
matters mainly for the **global id budget**, and only occasionally for a chunk's width. A dense Luanti-style `param2` array
would add 32 KiB raw per chunk in memory always.

### Cited Findings
- Encoding sizes from the ADR 0005 formula (computed): 1 id → Uniform (4 B); 2 → 4,104 B (1 bit); 3–4 → 8,202–8,204 B (2 bits); 5–16 → 16,398–16,420 B (4 bits); 17–256 → 32,806–33,284 B (8 bits); 257+ → 65,538 B (Direct). Measured average generated surface chunk: 8,344 B raw (i.e. 2-bit, 3–4 ids), 430 B after zstd-1. — formula and measurement from `docs/adr/0005-chunk-format.md` (notes of 2026-12-07 and 2026-12-10)
- Minecraft Java indirect width is 4–8 (any integer), Bedrock offers 1, 2, 3, 4, 5, 6, 8, 16 bits, so both avoid our 4 → 8 jump at 17 entries. — [Chunk format (protocol)](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format), [Tomcc gist](https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37)
- "Sections only reach the global palette past 256 distinct states, so resident memory doesn't change" when an 18-bit modded global palette is enabled; that implementation reports 36.0 KiB per chunk before and after. — [horizon PR #674](https://github.com/ludovic111/horizon/pull/674) (third-party)
- Luanti: 4 bytes per node always, 16 KiB per 16³ mapblock before zstd (128 KiB per 32³ equivalent). — [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Veloren: 4 bytes per voxel (`size_of::<Block>() == 4`). — [block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- Per-state cached fields: Java's `BlockStateBase` caches ~30 fields per state (already cited in `block_data_model.md` §5).
- A zstd frame of 65,539 zero bytes compresses to about 20 bytes (our own test). — `docs/adr/0005-chunk-format.md`, note of 2026-12-10

### Inferences
**Worked estimate 1: typical surface chunk** (inference, numbers from the table above).
- Today: air, stone, dirt, grass (+ water/sand near coasts) → 3–5 ids → 2 or 4 bits, 8.2–16.4 KB raw, ≈ 430 B compressed on average.
- Model A with terrain states: a forest chunk adds `log[axis=y]` (worldgen rarely places other axes) and leaves. Storing Minecraft-style `distance` 1–7 on leaves adds up to 7 ids; `waterlogged` copies on shore plants add a few; crop/plant `age` adds 1–8. A chunk that was 5–9 ids can reach 17+ and jump from 4 to 8 bits: raw 16.4 KB → 32.8 KB (×2 in memory). Compressed bytes grow much less (the extra ids are rare and spatially clustered), but this is UNMEASURED.
- Rule that follows: in worldgen-produced chunks, every *gratuitous* state variant (leaf distance, decorative `age`, random rotations stored as ids) risks the 16 → 17 jump. Random texture rotation must be a render-time hash of the position (MC `variants` weighted random, VS `randomDrawOffset`), never a stored state.
- Model B (dense u8 side array): +32,768 B raw per chunk (+100 % of a 4-bit chunk, +400 % of a 2-bit one) in memory for every loaded chunk; on the wire ≈ +20 B when all zero (compresses like the zero test) but real cost when non-zero. With 1,000 loaded chunks: +32 MB, against ADR 0005's ~16 MB voxel estimate.
- Model B′ (separately paletted state channel): terrain = Uniform(0) channel, ~4 B; but every reader (mesher, `game_sim` collision, raycast, light) does two lookups and the protocol/codec/fuzz surface doubles.

**Worked estimate 2: chunk holding a builder's decorated house** (illustrative inventory, Minecraft-like content; inference).

| Element | Distinct states if stored like MC | If connection/shape/distance are derived and waterlogging is not a state |
|---|---|---|
| Terrain around (air, grass, dirt, stone) | 4 | 4 |
| Planks ×2, stone bricks, cobblestone, glass | 5 | 5 |
| Logs (frame: axis x/y/z) + stripped log | 4 | 4 |
| Roof stairs (4 facings × bottom/top × straight/inner/outer corners) | ~16 | 8 (facing × half) |
| Slabs (bottom/top/double), stone steps (4 facings) | 7 | 7 |
| Glass panes, fence (post, straight, corner, T) | ~12 | 2 |
| Fence gate, door (halves × hinge × facing), trapdoor shutters | ~10 | ~10 |
| Torch, wall torches ×4, lantern | 6 | 6 |
| Furnace (2 facings, lit/unlit), chest, crafting table, bookshelf, barrel | ~8 | ~8 |
| Bed (head/foot), carpets ×3, wool ×2, potted plants ×3, ladder | ~11 | ~11 |
| Tree leaves (distance 1–7), flowers ×3, grass/tall grass | ~13 | ~7 |
| **Total** | **≈ 96** | **≈ 72** |

- Both columns are 8 bits per voxel: ≈ 32.96 KB vs ≈ 32.92 KB raw (palette 2 B per entry). Even a model where orientation does not exist at all (≈ 45 ids) is 8 bits. The state model's per-chunk cost is ~50 bytes of palette here.
- Direct is reached only above 256 distinct ids in one 32³ chunk, which needs e.g. a showroom of most stair/colour variants. Note Minecraft's own 16³ sections rarely leave indirect mode (per the horizon PR remark above).
- Compressed size of such a chunk: not measured. Bench recommendation: add a "decorated house" fixture to the codec bench before freezing B1 (the S4 bench only covered generated terrain).

**Meshing lookups.**
- Model A: one array read per voxel (`BlockId` → per-state record: shape id, per-face texture layers, rotation, flags) precomputed at load, exactly today's hot path; rotation is baked into the record (MC `variants` resolve state → model + x/y rotation, already cited). The mesher reads a 34³ = 39,304-voxel window per chunk.
- Model B: read id record + decode param2 per voxel (shift/mask, then a rotation table indexed by facedir 0–23), the per-face culling key then depends on (id, param2); greedy merging keys must include the decoded rotation.
- Table size under A: with a per-state render record of 16 B, 30,000 states = 480 KB, 65,536 = 1 MiB; split by consumer (flags 2 B/state = 60 KB for 30k) the hot tables stay cache-resident. Estimate, unmeasured.

**Persistence.** Under A the chunk blob is unchanged (same codec, zstd); the cost moves to the world id table: one row per state key (`core:oak_stairs[facing=north,half=top]`, ~40 B), i.e. ~400 KB for 10,000 states, written once. Minecraft instead repeats names + properties in each section palette on disk ([Chunk format](https://minecraft.wiki/w/Chunk_format)); our numeric palette + table is smaller per chunk.

### Gaps
- No measurement of zstd on state-rich or decorated chunks in our codec (none exists publicly either).
- No source quantifies the real distribution of distinct states per chunk in player builds (Minecraft or otherwise).

## 3. Is u16 (65,536 ids) enough when states are ids? How close Minecraft and modpacks come; what modders did on overflow

### Takeaway
Vanilla Minecraft fits comfortably (29,671 states in 1.21.11 = 45 % of u16; a reported 35,723 in 26.3 = 55 %), and with
derived properties not stored and waterlogging moved out it would be 9,989 (15 %). Large modpacks do not fit: 42 mods of
ATM10 already make 193,762 states (18 bits). Our lifetime, never-reused rule makes the budget tighter than Minecraft's
(which renumbers every version). u16 is enough for a curated MMO **only** with derived states excluded and per-block caps;
plan an escape hatch (u32 ids or B′ channels) via a future ADR rather than assume it is never needed.

### Cited Findings
- Vanilla counts per version: table in section 1 (computed from [PrismarineJS minecraft-data](https://github.com/PrismarineJS/minecraft-data)); 26.3-rc-1: 35,723, 16 bits ([SteelMC #658](https://github.com/Steel-Foundation/SteelMC/issues/658)).
- If properties named `north/south/east/west/up/down` and `shape` were derived rather than stored, 1.21.11 would need 13,622 states; also dropping `waterlogged`: 9,989; `waterlogged=true` states alone are 10,488. — computed from PrismarineJS 1.21.11 (caveat: rails' `shape` and mushroom-block faces are not purely neighbour-derived, so these are lower bounds of what an engine could derive, ±a few hundred).
- Modded Java: "ATM10's 42 data-tier mods (193,762 states, 18 bits)", global width `ceil_log2(states).max(16)` in that implementation (2026-10-17). — [horizon PR #674](https://github.com/ludovic111/horizon/pull/674) (third-party, UNVERIFIED against the modpack itself; the full ATM10 has many more mods)
- Protocol: the direct width grows with the registry ("can go up to 31 bits per entry"); Forge clients learn the count from the "Number of ids" field of its handshake. — [Chunk format (protocol)](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Pre-1.13 overflow: vanilla 1.12 capped block ids at 4096 (12 bits); NotEnoughIDs (coremod) extended the limit (65,535 per its page vs 32,000 per a comparison table, discrepancy unresolved); JustEnoughIDs "removed the block, item, biome … ID limits by using the 1.13 chunk format in 1.12", cannot load NEID worlds, "Removing JEID later will break your world"; Roughly Enough IDs and EndlessIDs (16,777,216 block ids claimed) followed. — search summaries of [JEID on CurseForge](https://www.curseforge.com/minecraft/mc-mods/jeid), [NotEnoughIDs](https://www.curseforge.com/minecraft/mc-mods/notenoughids), [Modrinth EndlessIDs comparison](https://modrinth.com/mod/qGHY4QGo) (pages not fetched directly: details UNVERIFIED)
- Bedrock: 65,536 custom permutations per world is a soft cap (warning), 65,536 per block is hard (16-bit permutation index). — sources in section 1.
- Luanti: at most 58,982 registered nodes (computed from `MAX_REGISTERED_CONTENT`), and mods restructure to avoid the limit. — sources in section 1.

### Inferences
- With our rule "never store derived states" (fences/panes/walls/stairs shape/fire faces/redstone connections computed by the mesher and `game_sim` from neighbours), Minecraft-scale content costs ~10–14k ids: 15–21 % of u16, leaving room for years of append-only growth.
- Waterlogging is the single largest multiplier after connections (10,488 states in vanilla). Bedrock's answer is a second storage layer for water; ours could be the same (a separate fluid channel, B′) once liquids exist (ADR 0017). Decide in B1 that `waterlogged` is **not** a block property, so it is never baked into ids.
- The per-world lifetime budget erodes through mod churn: every property value added later burns new ids; removed blocks leave holes forever. Per-pack and per-block caps (warn 64, error 256 from `block_data_model.md` §7) plus a content-report sorted by state count (Bedrock's debug-log practice) are the guard rails. Data point for caps: 1,071 of 1,166 vanilla blocks have ≤ 64 states; the only ones above 256 are those whose states are mostly derived.
- Note block (1,150) and redstone wire (1,296) show the remaining danger: per-voxel *configurable* data (pitch, power level). Pitch is player data → block entity or a property capped small; power is derived → computed.

### Gaps
- No primary count for a full large modpack (e.g. all ~400+ ATM10 mods); the 193,762 figure covers 42 mods.
- How Forge/NeoForge renumber block state ids at runtime for modded sync was not fetched (only the NeoForge registry `sync(true)` flag and Fabric community tools).

## 4. How Minecraft orders state ids, the default state, and how ids reach clients

### Takeaway
Global state ids are assigned in block-registry order (air = 0, stone = 1, …), each block's states contiguous; within a
block, the states are the cartesian product of its properties **sorted alphabetically by property name**, the last
(alphabetically) varying fastest, each property's values in their declared order (booleans `true` before `false`). The
default state is not necessarily first (oak stairs: offset 11 of 80). The block registry is built-in and never sent:
client and server must run the same version; data-driven registries are sent in the configuration phase, ids = order in
the packet.

### Cited Findings
- "The block state IDs belonging to a given block are always consecutive"; "the number of allocated states is the product of the number of values for each property"; the palette "is generated based on the `minecraft:block` registry, which is hardcoded … and can only be changed via modding"; "the ordering of block states is hardcoded, and somewhat arbitrary". — [Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Verified by arithmetic on 1.21.11 data: registry order has no gaps (air 0, stone 1, granite 2…); in all 1,166 blocks the property list is alphabetical. `redstone_wire` default (all sides `none`, power 0) is at offset **1160**, which matches alphabetical order (east, north, power, south, west: 2·432 + 2·144 + 0·9 + 2·3 + 2 = 1160) and not declaration order (north, east, south, west, power → 1280). `oak_stairs` default (north, bottom, straight, waterlogged=false) at offset 11 = 0·20 + 1·10 + 0·2 + 1 (values `[north,south,west,east]`, `[top,bottom]`, `[straight,inner_left,…]`, `[true,false]`); `cobblestone_wall` default at 3; `oak_fence` default at 31 (all false). — computed from [PrismarineJS minecraft-data 1.21.11](https://github.com/PrismarineJS/minecraft-data)
- Built-in registries: "The client and server implicitly agree on which numeric IDs correspond to which entries", "these IDs can and often do change between versions"; synchronized (data-driven) registries are sent in Registry Data packets in the configuration phase, ids "starting from 0 and counting upwards" in packet order; an entry not mentioned "will not exist in the game session". — [Java Edition protocol/Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Default state can be referred to by the bare block id (compact form); banners/signs changed their default `rotation` from 0 to 8 in a 26.1 snapshot. — [Block states, Minecraft Wiki](https://minecraft.wiki/w/Block_states)
- NeoForge custom registries opt into integer id syncing with `.sync(true)` ("for networking"); ids "should only be used in networking contexts"; `.maxId(256)` "Generally discouraged". — [Registries, NeoForge docs](https://docs.neoforged.net/docs/concepts/registries)
- Fabric's `fabric-registry-sync-v0` syncs modded registries on connect; mods exist to sync all block states and dump mismatches (Synchronised Blockstates, chunking threshold 32,768) or to bypass sync errors (RegSyncFix). — search summaries of [Synchronised Blockstates](https://www.curseforge.com/minecraft/mc-mods/synchronised-blockstates/files/7089971), [RegSyncFix](https://modrinth.com/mod/regsyncfix)
- Bedrock: RuntimeID per session for the network, PersistentID (name + states) on disk; community sources describe hashed runtime ids (FNV-1a of sorted NBT). — section 1 sources.

### Inferences
- For us: MC's rule (alphabetical properties, declared values, last fastest) is a good canonical expansion order for the *key* string and for the per-block stride table; but our ids cannot be "registry order × cartesian" arithmetic because ids are append-only per world: a later-added property value gets new ids at the end. Keep a per-block `Vec<BlockId>` indexed by the mixed-radix state index (computed with MC's ordering), so `with(id, prop, value)` = decode index from the per-id record, change one digit, look up the vector.
- Minecraft can afford renumbering because it persists names; we persist numbers, so our "registry sync" is ADR 0012's snapshot carrying, per block, the list of world ids in canonical state order. That is Bedrock's PersistentID/RuntimeID split with RuntimeID = our world id.
- A hash-based id (Bedrock-style) is not an option for u16 ids (collisions), confirming the world table.

### Gaps
- Mojang's `StateDefinition` source (the sorting implementation) was not read; the ordering is established empirically from data.
- Bedrock's switch to hashed network ids (version, flag name) not confirmed from a primary source.

## 5. Lessons and regrets in each engine, and what they imply for B1

### Takeaway
The recurring regret is a fixed, small, overloaded side field (MC 4-bit metadata, Bedrock 4-bit data, Luanti `param2`
with per-definition meaning and 8–64 colour caps); the recurring cost of the flattened alternative is id explosion from
connection and waterlogging properties (two thirds of vanilla Minecraft states), which every engine then patches with
derived computation, second layers or traits. Bedrock traits show the authoring fix: engine-provided state + placement
logic, while the pack only maps state values to visuals.

### Cited Findings
- Minecraft: metadata "confusing and limited", meaning only in source comments (Forge docs); logs split across two ids for lack of bits (Sponge docs); 1.13 Flattening removed numeric ids. — sources in section 1.
- Bedrock: "we ran out of IDs in Update Aquatic"; water moved to a second, generic storage layer. — [Tomcc gist](https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37)
- Bedrock traits exist so custom blocks "share certain Vanilla block states, so they can use the same functionality" (placement direction, slab/trapdoor position, fence connections, multi-block parts) instead of custom events. — [Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits)
- Luanti: param2's meaning is fixed by `paramtype2` and "reserved for the engine" unless `none`; colour and rotation must share 8 bits (`colorfacedir` 8 colours, `color4dir` 64, `colorwallmounted` 32); old map formats borrowed param2's high nibble for content ids. — [Nodes](https://api.luanti.org/nodes/), [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Luanti mods fight the node limit (moreblocks fork, 49 stairsplus shapes per material). — section 1 sources.
- Vintage Story: variants multiply by default; the engine provides `skipVariants`/`allowedVariants` precisely to trim combinations. — [Modding:Variants](https://wiki.vintagestory.at/Modding:Variants)
- Minecraft's per-block state counts are dominated by derived/neighbour data: walls 28 %, stairs 16 % of vanilla states; `waterlogged=true` halves 10,488 states. — computed (section 1).

### Inferences (implementation-ready for B1)
- **Model**: A (one `BlockId` per state), as already recommended, now quantified: no chunk-format change, same per-chunk width for built-up chunks, one lookup in the mesher.
- **Properties never stored as ids**: neighbour connections (fence, pane, wall, redstone-like), stair corner shape, fire faces, leaf distance-like bookkeeping, random visual rotation, and `waterlogged` (future fluid channel, Bedrock-style). Document the list in the ADR.
- **Engine-provided "traits"** (Bedrock lesson) for placement-filled properties: `facing4`, `facing6`, `axis`, `half` (vertical), `attach_face`; the pack declares the trait, the engine fills the value on place (predictable by `game_sim`), and appearance maps values to a rotation (`y`/`x` in 90° steps) without writing one entry per value.
- **Canonical expansion order**: properties sorted by name, values in declared order, last fastest (Minecraft rule), used for the key string and the per-block `Vec<BlockId>`; defaults explicit (`default: {...}`), not "first state".
- **Budget tooling**: per-block cap (warn 64, error 256; vanilla MC: 92 % of blocks ≤ 64), content report sorted by state count (Bedrock debug-log practice), warn at 50 % of the world table.
- **Bench before freezing**: add state-rich fixtures (decorated house, forest with oriented logs) to the codec bench; consider whether widths 3/5/6 (Bedrock) are worth it if 4 → 8 jumps show up in generated forests.

### Gaps
- No public post-mortem from Luanti core developers on param2 design was found (only API docs and mod workarounds).
- No Vintage Story statement about id counts or performance of variant explosion was found.
