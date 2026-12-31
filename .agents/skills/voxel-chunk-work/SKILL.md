---
name: voxel-chunk-work
description: Use when modifying crates/game_voxel, the chunk format, the mesher, AO, terrain generation, block editing, chunk loading or unloading, or fixing holes, seams or wrong AO at chunk edges. Covers BlockPos/ChunkPos/LocalPos (negative pitfalls), paletted 32^3 storage, greedy meshing, AO, neighbor remesh, async meshing, compression, streaming.
---

# Working on voxels and chunks

The format is set by `docs/adr/0005-chunk-format.md`, and the local rules are in `crates/game_voxel/AGENTS.md`. `game_voxel` is **Bevy-free**: write pure, testable functions; the conversion to a Bevy `Mesh` happens in `game_client`. AO and quad details are in `references/meshing-ao.md`.

## 1. Coordinates: bug source no. 1

| Type | Content | Conversion |
|---|---|---|
| `BlockPos` | world i32 | — |
| `ChunkPos` | i32, `BlockPos` divided by 32 | `b.div_euclid(32)` or `b >> 5` |
| `LocalPos` | 0..32 within the chunk | `b.rem_euclid(32)` or `b & 31` |
| index | `u16`, `x + z*32 + y*1024` | `LocalPos::index()` |

- **Never `/` or `%`** on coordinates: `-1 / 32 == 0` and `-1 % 32 == -1` in Rust. Block -1 belongs to chunk -1, at local position 31.
- Every new conversion has a test with negative values and bounds (-33, -32, -1, 0, 31, 32).
- Entity positions in `i32`, 1/4096 of a block (ADR 0007), `f32` only to draw; the world is limited to ±32,768 blocks horizontally (ADR 0005).

## 2. Storage

```text
ChunkStorage::Uniform(BlockId)                    // whole chunk = one block (air, stone…)
ChunkStorage::Paletted { palette, bits, data }    // bits ∈ {1,2,4,8}, data: bit-packed Vec<u64>
ChunkStorage::Direct(Box<[BlockId; 32768]>)       // > 256 distinct blocks
```

Procedure to modify `set(pos, block)` or the storage:
1. `Uniform(a)` and `block != a`: switch to `Paletted` with the palette `[a, block]` on 1 bit.
2. Block missing from the palette: add it. If the palette exceeds 2^bits, repack at the next width. Beyond 256 entries: `Direct`.
3. Palette entries become orphaned as edits accumulate. Compact (recompute the palette and repack) when it pays off, for example on save or on send, never on every `set`.
4. Go back to `Uniform` when only one block remains (typically during compaction).
5. Increment `ChunkRevision` on every effective change (not if the block is unchanged).

The bits of an index must not straddle two `u64`s: with power-of-two widths (1, 2, 4, 8), this is guaranteed.

## 3. Meshing

Pipeline for one chunk:
1. **Sample with a border**: build a 34³ `PaddedChunk` (the chunk plus one voxel from each neighbor, including diagonals for AO).
   - If a neighbor is not loaded, **do not mesh**. Requeue and retry later. Otherwise ghost faces appear at the border, then disappear.
2. **Face culling**: a face only exists if the neighbor in that direction is transparent or air (per-material-pair rules for water and glass).
3. **Per-vertex AO** (0fps formula, 4 levels, see `references/meshing-ao.md`).
   **Texture data** (ADR 0022): each face takes its `FaceTexture { layer, flags }` from the client's `BlockAppearances` (third argument of `mesh_naive`; an unknown id gets the missing texture, layer 0), and each vertex gets tiling UVs in blocks. UV axes per face are a fixed table (`FACES` in `appearance/axes.rs`): image right × image down points into the block (never mirrored), side faces have image down = world down (upright), the top has image right = east and image up = north. Changing a face's axes changes how every texture looks: the per-face test in `mesher/tests/texture.rs` must still pass. Faces listed in the appearance's `random_rotation` keep unrotated UVs and get `FaceFlags::RANDOM_ROTATION`: the terrain shader turns them per block cell by `random_quarter_turns(BlockPos)` (a rotation, never a mirror; ADR 0022, amendment of 2026-12-09), so the mesh never depends on the hash and a greedy mesher can merge such faces. Changing the hash means changing `block_uv.wesl` too (its `pinned:` table is tested against the Rust function). Only for textures without an up direction (no baked top light, no vertical grain).
4. **Greedy** (`mesh_greedy`, `src/mesher/greedy.rs`): merge adjacent coplanar faces **only if** they have the same texture layer and flags (`RANDOM_ROTATION` included), the same tint and the same AO and light at all four vertices; alike blocks merge even with different ids. This reproduces `mesh_naive` exactly: uneven AO only merges into 1-wide strips, and the diagonal flip changes nothing on a merged quad. UVs run `0..w` × `0..h` from where each texture axis enters the quad and the `Repeat` sampler tiles them. After any change to a mesher, the unit-face equality tests (`src/mesher/unit_faces.rs`, used by `greedy.rs`'s tests) must pass, and a new face attribute goes into both the merge key and `UnitFace`.
5. **Triangulation**: flip the quad diagonal according to AO × light (`quad_indices`), against anisotropy.
6. Output: one `ChunkMesh`; `mesh_greedy` emits its quads direction by direction, so a later split into six lists (skipping faces turned away from the camera) is cheap.

The in-house greedy mesher works on 34³ with per-column `u64` masks. The `binary-greedy-meshing` crate (0.6.4) accepts 32³ chunks since 0.5.0, but merges on a `u16` voxel value only (no per-face layers, tint or AO): at most a bench baseline, never a dependency of the game without an ADR (see ADR 0005).

## 4. Block edits and neighbor remeshing

When block `p` changes (server side: validated; client side: received or predicted):
1. Apply `set`, increment the revision.
2. Compute the chunks whose mesh depends on `p`:
   - always the chunk of `p`;
   - if `p.local.x == 0`, also the -X neighbor; if `== 31`, the +X neighbor. Same for Y and Z;
   - the combinations (edges and corners) are required because of AO: a corner touches 8 chunks (its own and 7 neighbors).
3. Mark these chunks "to remesh", with the expected revision.
4. Mandatory test: an edit at a corner invalidates exactly the 8 right chunks, an edit on a face 2, on an edge 4, in the center 1.

## 5. Asynchronous meshing (client)

- Jobs run on threads of their own (`meshing::MeshThreads`, `meshing.mesh_threads`), never on `AsyncComputeTaskPool`, which the far tiles and the rest of the background work use.
- Number of jobs in flight: `meshing.mesh_tasks_per_thread` per thread (default 8). Queue ranked by distance, chunks in front of the camera first.
- **Stale result**: if the chunk revision changed during the job, discard the result.
- **Upload budget**: a time budget per frame, with a least and a most number of uploads (`MeshingSettings`). The remainder moves to the next frame.
- A single material shared by all chunks, otherwise batching is lost (`voxel-shading` skill).

## 6. Network and disk

- Serialization: `ChunkStorage::encode` (`palette + data`, the bits are deduced from the palette size; exact layout in `src/chunk/codec.rs` and ADR 0005), after `compact()` for canonical bytes. A uniform chunk is sent as `ChunkPayload::Uniform`, without compression. Otherwise zstd level 1 (`ChunkPayload::Encoded`), without a codec byte (ADR 0005, note of 2026-12-10); decompression is always bounded to 65,538 bytes before allocating (INV-19).
- The server serializes and compresses **once** per `(ChunkPos, ChunkRevision)` and reuses the bytes for all clients. Generation encodes outside the tick; a changed chunk is encoded again when first needed, `MAX_ENCODES_PER_TICK` at most.
- The server **pushes** chunks (interest cylinder with hysteresis, in-flight window, cumulative `ChunkAck`): the client never names a chunk (INV-18, ADR 0014).
- Edits: `EditRequest { seq, tick, edit }` → `EditAck`, then `BlockChanged { pos, block, revision }` (`CellChanged` for a mixed cell) broadcast on the reliable ordered `World` channel, the same as chunks: an edit never arrives before its chunk. A revision gap signals a bug; the client logs it and marks the chunk stale (nothing resends it yet).
- The disk format has its own version, distinct from `PROTOCOL_VERSION`.

## 7. Tests and benches

```sh
cargo nextest run -p game_voxel
cargo nextest run -p game_voxel coords::        # conversions
cargo bench -p game_voxel                        # benches/ (divan)
cargo bench -p game_voxel --bench greedy         # greedy vs naive: time, quads, vertices
```

- proptest: `get(set(s, p, b), p) == b`; serialization round-trip; compaction changes no block; the world ↔ chunk ↔ local conversions are inverses of each other, including for negatives.
- Pinned mesh sizes (`MESH_SIZE_GOLDEN`) and unit-face equality with `mesh_naive`.
- Before/after bench for any optimization (meshing a typical terrain chunk, a full chunk, a worst-case checkerboard). Numbers in the commit message.

## Pitfalls

- `/` and `%` on negative coordinates (see section 1).
- AO computed without the diagonal neighbors: dark seams at chunk edges.
- Greedy merging faces with different AO: stretched, wrong gradients.
- Greedy merging faces with different texture layers or flags: one texture smeared over the other block.
- Block states (`axis`, `facing`, `half`) and box shapes exist: use the state's appearance, never a rotation by hand in the mesher.
- Remeshing only the edited chunk: hole or stale AO in the neighbor.
- Meshing before the neighbors are there: visible internal faces that "flicker".
- Allocating a `Vec` per voxel or per face in the inner loop: reuse buffers.
- Changing the index order or the chunk size: this is a disk and network format change, so it needs an ADR.
