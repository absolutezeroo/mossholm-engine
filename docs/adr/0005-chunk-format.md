---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
---

# ADR-0005: Paletted 32³ chunks (Uniform / Paletted / Direct)

## Context and problem statement

The size and representation of chunks determine memory, bandwidth, remesh cost and the disk format. Once worlds have been saved, they can no longer be changed easily.

## Decision drivers

- Memory per loaded chunk, bytes per sent chunk.
- Cost of an edit (local remesh).
- Compatibility with a fast mesher.
- Simplicity.

## Considered options

1. 16³: many chunks, a lot of metadata.
2. **32³**: 32,768 voxels, 64 KiB as raw `u16`. This is Roblox's size, and Veloren's in width.
3. 62³ usable (64³ with border): imposed by the `binary-greedy-meshing` 0.6 crate (about 0.6 ms per chunk with transparency, roughly 7 times faster than block-mesh). *Out of date: see the note of 2026-12-09 below.*
4. Octree / DAG (SVO): suited to ray-marching, more complex for a rasterised editable world.

## Decision

**32³ for storage, network and persistence**, with the representation:

```text
enum ChunkStorage {
    Uniform(BlockId),                                   // chunk filled with a single block
    Paletted { palette: Vec<BlockId>, bits: u8, data: Vec<u64> }, // bits ∈ {1,2,4,8}
    Direct(Box<[BlockId; 32768]>),                      // palette > 256 entries
}
```

- `BlockId(u16)`: global registry, `BlockId(0)` = air (`BlockId::AIR`).
  - Clarified by ADR 0009 (2026-12-07): "global registry" means the block's id in the **world's name→id table**, persisted and append-only (an id is never reused, `core:air` = 0). The codec and the palettes do not change.
- Compaction: `set` only grows the representation; `compact()` rebuilds the minimal, canonical form (palette sorted by `BlockId`, minimal width, `Uniform` if there is a single block). Called before saving and before sending, never on every edit. Local index as `u16`, order `x + z*32 + y*32*32`.
- `ChunkRevision(u32)`: incremented on every change.
- Encoding (`ChunkStorage::encode`/`decode`, `crates/game_voxel/src/chunk/codec.rs`), little-endian integers: `u8 CHUNK_FORMAT_VERSION`, `u8` tag (0 Uniform, 1 Paletted, 2 Direct), then a `u16` block (Uniform), or a `u16` palette length n ∈ 2..=256 + n × `u16` + 512 × bits × `u64` (bits derived from n, not sent), or 32,768 × `u16` (Direct). Decoding validates everything (version, tag, exact length, palette duplicates, index < n) and returns a typed error, never a panic. After `compact()`, the encoding is canonical: same blocks, same bytes. Golden: insta snapshots of `chunk/codec.rs`.
- Network: encoded chunk, compressed with lz4 for the near ring and with zstd for the far one. The server caches the compressed bytes per `(ChunkPos, ChunkRevision)`. Edits go through small reliable messages that carry the revision. On desynchronisation, the full chunk is resent.
  - Called into question by the note of 2026-12-07 below (a single codec chosen by a bench).
- Disk: same encoding + zstd, with its own save format version. Container: Anvil-style region file (32×32 chunks) or a `(x, y, z) -> blob` table (ADR 0006).
- Meshing: the chunk is sampled with a one-voxel border (34³). We start with an in-house greedy mesher (`u64` masks) on 34³, because `binary-greedy-meshing` accepts **only** 62³. The crate will be evaluated later by meshing blocks of 2×2×2 chunks, if a bench justifies it.
  - *Corrected by the note of 2026-12-09 below: the crate accepts 32³ since 0.5.0; the in-house mesher stays, for its merge key.*

> Summary: in the context of an editable, replicated world, facing memory and network constraints, we choose paletted 32³ chunks for a fine editing and sending granularity, accepting that we cannot use the fastest binary mesher as it is.

### Consequences

- Memory: about 0.5 byte per voxel when paletted. 1000 loaded chunks represent about 16 MB of voxels. Meshes dominate. (Extrapolated from Roblox's figures, to be measured.)
- An edit on a border forces remeshing up to 8 chunks (its own and 7 neighbours, in a corner). An edit in the middle, only 1.
- Negative coordinates require `div_euclid`/`rem_euclid` everywhere.
- **Position precision**: Bevy uses `f32`. At 32,768 blocks from the centre, the precision is about 0.004 block. The v1 world is bounded to X, Z ∈ [−32768, 32768) and Y ∈ [−512, 512) (32 chunks high), constants `WORLD_HALF_EXTENT`, `WORLD_MIN_Y`, `WORLD_MAX_Y` of `game_voxel` (decided on 2026-12-07; ±65,536 was right at the recommended ceiling for `f32`, with no margin). Every position coming from the network or the disk is checked by `is_in_world`. Beyond that, origin rebasing will be needed, through a new ADR.
  - Qualified by ADR 0007 (2026-12-07): the simulation is in integers (1/4096 of a block), so this `f32` justification now only holds for **rendering**. The world bound is unchanged.

### Note of 2026-12-07: a single codec, chosen by measurement; bounded decompression

> Report `reports/Network server and procedural generation.md`; direction approved by the owner on 2026-12-07 (they asked for the server, networking and procedural generation, and trust the research). The choice of codec stays open until the bench of step S4, which will amend this ADR again.

- **A single codec, no lz4 (near) / zstd (far) split.** The server compresses once per `(ChunkPos, ChunkRevision)` and shares the same bytes between all recipients: the ratio matters more than the CPU cost, and two codecs double the test and fuzz surface for an unproven gain. No public benchmark covers paletted 32³ chunks. The choice will be made by a **divan bench (step S4)** on the real output of `encode()`: lz4 (`lz4_flex` 0.14.2, pure Rust), zstd (`zstd` 0.14.5, libzstd in C), zstd with a dictionary (versions verified on crates.io on 2026-12-07). zstd level 1 to 3 is the likely default (on Silesia, zstd −1 has a ratio of 2.896 against 2.101 for lz4, according to the zstd README; "*dictionary gains are mostly effective in the first few KB*").
- **Codec byte** at the start of `ChunkPayload::Encoded` *(planned; dropped by the note of 2026-12-10)*: it keeps the door open to another codec or to a dictionary. A dictionary, if chosen, is versioned like a format.
- **Uniform chunks never compressed**: `ChunkPayload::Uniform(BlockId)` (ADR 0014).
- **Decompression always bounded.** The maximum size of an encoded chunk follows from the codec: **65,538 bytes** for `Direct` (version, tag, 32,768 × `u16`), which bounds `Paletted` from above (2 + 2 + 256 × 2 + 512 × 8 × 8 = 33,284). The client refuses any larger declared size **before allocating**, decompresses into a buffer of that capacity (`zstd::bulk::decompress(data, capacity)` or `lz4_flex::block::decompress_into(input, output)`, signatures verified on docs.rs on 2026-12-07; exact behaviour beyond the capacity to be confirmed by a test), then goes through `ChunkStorage::decode`, which already validates everything. A fuzz target covers the whole chain (decompression then decoding).
- **`ChunkRevision`** has existed since step N2 (`game_voxel::ChunkRevision`, without `Ord` because it wraps around: compare with `wrapping_sub`); its increment comes with the edit protocol (ADR 0014, step N6).
- lightyear's built-in compression stays disabled (ADR 0003, amendment of the same day).

### Note of 2026-12-09: `binary-greedy-meshing` accepts 32³; the in-house greedy mesher exists

> Research note `research_notes/Rendering performance/meshing.md` (section 4), step P5 of `reports/Rendering performance.md`. Corrects facts, not the decision.

- `binary-greedy-meshing` has been generic over the chunk size (`Mesher<const CS: usize>`) since 0.5.0, so it accepts 32³ chunks; its README's "62³ only" and the remarks above are out of date. It is still not used: it merges faces on a `u16` voxel value only, while our merge key is per face (texture layer, flags, tint, 4-corner AO, ADR 0022). At most a bench baseline (dev-dependency, with its own `[workspace.dependencies]` entry if ever added).
- The in-house binary greedy mesher on 34³ is `game_voxel::mesh_greedy` (`crates/game_voxel/src/mesher/greedy.rs`), proven face by face against `mesh_naive` and benched in `crates/game_voxel/benches/greedy.rs`. Meshing 2×2×2 chunk blocks is no longer needed to use a fast mesher.

### Note of 2026-12-10: zstd level 1, chosen by the bench; on the wire since protocol v8

> Bench `cargo bench -p game_worldgen --bench chunk_codec` (step S4, as the note of 2026-12-07 planned), run on 2026-12-10 after a Chrome trace at view distance 32 showed chunk streaming spending most of its time fragmenting, encrypting and reassembling lightyear packets of uncompressed chunks. Settles the codec left open above.

- **Measured** on 403 generated non-uniform surface chunks (seed 42, the core worldgen, 16×16 columns × 6 heights around the origin), `encode()` averages 8,344 bytes:

  | Codec | Bytes per chunk | Ratio | Compress | Decompress |
  |---|---|---|---|---|
  | lz4 (`lz4_flex` 0.14.2, block) | 861 | 9.7 | 4.7 µs | 3.1 µs |
  | **zstd level 1** (`zstd` 0.14.5, libzstd 1.6.0) | **430** | **19.4** | 13 µs | 6.4 µs |
  | zstd level 3 | 428 | 19.5 | 21 µs | 6.4 µs |

- **Decision: zstd level 1** (`game_voxel::CHUNK_ZSTD_LEVEL`), `ChunkStorage::encode_compressed` / `decode_compressed` in `crates/game_voxel/src/chunk/compression.rs`. Half lz4's bytes for a cost the server pays once per chunk revision, in its generation tasks (the message is cached in `ChunkMessages`), and the client pays 6.4 µs per chunk received. Level 3 gains nothing on chunks. A dictionary is not tried yet: at 430 bytes a chunk, it may still gain (the zstd README's remark above); bench it before the disk format of S4b is frozen.
- **No codec byte on the wire** (the "planned" item above is dropped): a zstd frame starts with its own magic number and records a dictionary id if one is used, and changing the wire codec is a protocol change anyway (`PROTOCOL_VERSION` + 1). The disk rows keep their own `codec` column (ADR 0006 amendment of 2026-12-10).
- **Bounds**: decompression is capped at `MAX_ENCODED_CHUNK_LEN` (65,538 bytes) through `zstd::bulk::decompress(data, capacity)`, which refuses a frame that declares more before allocating and stops at the capacity otherwise (tested with a frame of 65,539 zeros, about 20 bytes compressed). The wire bound `MAX_CHUNK_PAYLOAD_LEN` becomes `MAX_COMPRESSED_CHUNK_LEN`, zstd's worst case for the largest encoded chunk (`ZSTD_COMPRESSBOUND`, 65,825 bytes; a `const fn` copy checked against libzstd by a test). The fuzz target of the whole chain stays planned.
- **lightyear's own compression** stays off (ADR 0003): chunks are compressed once and shared by every recipient, and other messages are tiny.
- `lz4_flex` stays a dev-dependency of the bench only, so the comparison can be rerun.

### Note of 2026-12-23: each frame carries zstd's content checksum

- **Why**: a world's stored chunks had no checksum. On a paletted chunk, flipping each bit of its frame in turn gave a valid chunk of other blocks for 204 bits of 928, without an error (audit A53). SQLite's `quick_check` does not see such damage.
- **What**: `encode_compressed` turns on `ZSTD_c_checksumFlag`: 4 bytes at the end of the frame, checked by every zstd decoder. No format change: a frame says itself whether it has one, so the rows already stored are read as before, a client of the same protocol version too, and `PROTOCOL_VERSION` stays.
- **On the wire too**: the disk and the wire share one buffer (ADR 0006), and those 4 bytes are about 1 % of an average chunk (430 bytes); a second compression per save would cost more.
- **Not covered**: a uniform chunk's row (4 raw bytes: version, layout, block id), the journal rows. A damaged chunk is quarantined like any unreadable one.

### Confirmation

- Storage proptests (round trip, `get(set(p, b), p) == b`, palette compaction).
- Divan bench of meshing (target: under 1 ms per typical 32³ chunk in release).
- Measurement of the share of uniform chunks and of the average number of distinct blocks per chunk on a real worldgen.

## Pros and cons of the options

### 32³
- Pro: good proven compromise, fine granularity for networking and edits.
- Con: incompatible as is with `binary-greedy-meshing`. *(Out of date since its 0.5.0: see the note of 2026-12-09.)*

### 62³ / 64³
- Pro: fastest mesher available, ready to use.
- Con: chunks eight times larger (remesh and sending more expensive), non-power-of-two size for coordinates.

## Open points and references

- World height: 3D chunks (stacked 32³) or columns? Proposal: 3D, for unlimited caves and floating islands.
- In-house mesher or 64³ crate: decide after a bench. *(Settled by the note of 2026-12-09: in-house mesher at 32³.)*
- zeux.io, *Voxel terrain: storage* (Roblox); OgyrecDev, *Efficient block storage: palettes*; lib.rs `binary-greedy-meshing`; 0fps, *Ambient occlusion for Minecraft-like worlds*; Veloren's code (`voxygen` terrain).
