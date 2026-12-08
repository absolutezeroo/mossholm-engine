# game_voxel: local rules

Pure voxel data, without Bevy: this is what enables fast tests and benches. The format is set by `docs/adr/0005-chunk-format.md`.

- **Coordinates**: `BlockPos` (i32, world), `ChunkPos` (i32, world / 32), `LocalPos` (0..32). Conversions **always** go through `div_euclid`/`rem_euclid` (or `>> 5` / `& 31`), never through `/` and `%`, which are wrong for negatives (-1 / 32 == 0). These conversions are confined to `BlockPos::split` and `ChunkPos::block` (`src/spatial/coords.rs`): elsewhere, call them. Every conversion has a test on negative coordinates. World bounds: `is_in_world` (ADR 0005).
- **Sub-block**: `SubBlockPos` (i32, 1/4096 of a block, `SUB_BLOCK_SHIFT = 12`) for simulation positions. Conversion to a block is `>> 12` (floor, correct for negatives), confined to `SubBlockPos::block`/`from_block` and `Aabb::cells` (`src/spatial/fixed.rs`). `Aabb` has exclusive max bounds: overlap is strict, and the last covered cell is `(max - 1) >> 12`.
- **Raycast** (`src/spatial/raycast.rs`): Amanatides & Woo DDA in `f32` (client-side aiming only), ties broken X then Y then Z. An unknown cell (`None`) stops the ray without a hit. The placement cell is computed in integers: `face.neighbor(hit.block)`. Each pitfall has its test, plus a proptest against a brute-force march.
- **Index order** in a chunk: `x + z * 32 + y * 32 * 32`, as `u16` (32³ = 32768 values). Do not change without an ADR (disk and network format).
- **Storage**: enum `ChunkStorage { Uniform, Paletted, Direct }`. The bit width follows the palette size. `set` only grows the representation; `compact()` shrinks it (sorted palette, minimal width, back to `Uniform`) and its result depends only on the blocks, not on the history. Calling crates run it before saving or sending, never on every `set`. Invariants are tested by proptest against a model array (`src/chunk/storage.rs`).
- **Encoding** (`src/chunk/codec.rs`): disk and network format, versioned by `CHUNK_FORMAT_VERSION` (distinct from `PROTOCOL_VERSION`). Any change to the bytes increments this version and updates the golden snapshots (human review). `decode` receives untrusted bytes: no panic, no indexing on the bytes, typed error.
- **Block properties**: they come from `BlockRegistry` (`src/registry.rs`, flags `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`), never from hard-coded ids or properties. Only `BlockId::AIR` (0) is fixed. An id absent from the registry behaves like `BlockFlags::UNKNOWN_BLOCK` (solid, opaque, untouchable).
- **Meshing**: `mesh_naive(&padded, &registry)` meshes every block that is not air; a face is hidden only by an `OPAQUE` neighbor, and only `OPAQUE` blocks darken the AO. The chunk is sampled with a one-voxel border (34³), so the neighbors must be loaded. AO follows the 0fps formula. The quad diagonal is flipped according to the AO. The future greedy mesher must produce the same visible surface, and merges only faces whose AO is identical at every vertex.
- An edit on a border also invalidates the meshes of the affected neighbors (up to 7 at a corner). Tested.
- Pure, deterministic functions: no RNG, no clock, no allocation in inner loops when it can be avoided.
- Every meshing or storage optimization comes with a before/after bench (`benches/`, divan), numbers in the PR.

Procedure: skill `voxel-chunk-work`.
