# game_voxel: local rules

Pure voxel data, without Bevy: this is what enables fast tests and benches. The chunk format is
set by `docs/adr/0005-chunk-format.md`. This file holds the crate's **rules**. How each module
works, and the tests and benches that pin it, is in its `//!` doc and in [`DESIGN.md`](DESIGN.md):
read the section of the module you change first (it is not loaded automatically), and update it
in the same commit when the behaviour changes.

Tests: `cargo nextest run -p game_voxel`. Benches (divan, `benches/`): `cargo bench -p game_voxel
--bench mesher` (also `greedy`, `compact`, `light`, `columns`); the chunk codec's is
`cargo bench -p game_worldgen --bench chunk_codec`. Procedure: skill `voxel-chunk-work`.

## Purity and performance

- No Bevy. Pure, deterministic functions: no RNG, no clock, no allocation in inner loops when it
  can be avoided. `clippy.toml` refuses what would make client and server disagree (hash maps, the
  float functions of the platform's libm, `game_sim`'s lists): only what is drawn may `#[expect]`
  it.
- Every meshing or storage optimization comes with a before/after bench (`benches/`, divan),
  numbers in the commit message. Changing the chunk codec or its zstd level is measured first (the
  `chunk_codec` bench above).
- Hot loops keep non-generic entry points (`PaddedChunk::from_neighbourhood`, `mesh_greedy`,
  `LightWorld`'s `arrive`, `change`, `leave`): generic code compiles at the opt-level of the crate
  that instantiates it, and the dev profile optimises only `game_voxel` and `game_worldgen`.
- Mesh sizes are pinned (`MESH_SIZE_GOLDEN`): a change of the GPU's load per chunk is intended,
  with its reason in the commit, or a regression.

## Exports

- A public name is reached through its module (`game_voxel::chunk::...`), exported there by name. The root
  holds only what nearly every file uses: ids, coordinates, `Cell`, `BlockRegistry`, `ChunkStorage`. No `pub use module::*`: the
  compiler then names what nobody uses.
- The top-level modules have an order, `crates/xtask/src/deps_check/domain_order.txt`: one uses only those
  before it (`cargo xtask deps-check`), and none goes up. A new one gets its line there. What a block's
  definition holds (`emission`, `fluid`, `mining`...) sits below `registry`; what reads whole chunks above it.

## Coordinates

- Block/chunk/local conversions **always** go through `div_euclid`/`rem_euclid` (or `>> 5` /
  `& 31`), never `/` and `%` (wrong for negatives: -1 / 32 == 0). They are confined to
  `BlockPos::split` and `ChunkPos::block` (`src/spatial/coords.rs`): elsewhere, call them. Every
  conversion has a test on negative coordinates.
- Nearby chunks: `ChunkPos::offset(dx, dy, dz)`, `adjacent(face)` and `neighbourhood()`, never a
  hand-written `ChunkPos::new(c.x + dx, ...)` or 3×3×3 loop.
- Sub-block to block is `>> 12` (floor), confined to `SubBlockPos::block`/`from_block` and
  `Aabb::cells` (`src/spatial/fixed.rs`). `Aabb` max bounds are exclusive.
- The `f32` raycast is for client-side aiming only; the placement cell is computed in integers
  (`face.neighbor(hit.block)`). An unknown cell (`None`) stops the ray without a hit.

## Chunk format and untrusted bytes (ADR 0005, INV-19)

- Index order in a chunk `x + z * 32 + y * 32 * 32`, as `u16`: never change it without an ADR
  (disk and network format).
- Any change to the encoded bytes increments `CHUNK_FORMAT_VERSION`, and `PROTOCOL_VERSION` too
  (the same bytes go over the network, INV-06), and updates the golden snapshots (human review)
  and their pins (`cargo xtask protocol-check --pin`, which refuses the bytes otherwise). The far
  tile the same: `TILE_FORMAT_VERSION`, golden `tests/far_golden.rs`.
- `decode` (chunks and far-view tiles) receives untrusted bytes: no panic, no indexing on the
  bytes, a typed error. Decompression caps the size (`MAX_ENCODED_CHUNK_LEN`,
  `MAX_ENCODED_TILE_LEN`) before allocating.
- `compact()`'s result depends only on the blocks, never on the history. Calling crates run it
  before saving or sending, never on every `set`. A chunk written whole is built with
  `ChunkStorage::from_fn`, never `set` voxel by voxel then `compact`.

## Blocks as data

- Whether a block holds in its place, on its support or beside the other parts of its block (ADR
  0056), is `BlockRegistry::held_by` (`held_faces` for the sides): never compare parts elsewhere.
- Block properties come from `BlockRegistry`, never from hard-coded ids or properties. Only
  `BlockId::AIR` (0) is fixed. An id absent from the registry behaves like
  `BlockFlags::UNKNOWN_BLOCK` (solid, opaque, untouchable; a full solid opaque cube to shapes).
- A new flag joins `BlockFlags::KNOWN` and bumps `CONTENT_HASH_VERSION`.
- Mechanisms are generic: the engine never names game content (branching blocks never name
  trees).
- A `Ramp` keeps the box it is cut from: a reader of `Shape::boxes` that must be exact reads
  `Shape::ramp` too.
- `Shape::collision` and `Shape::selection` are the only constructors from boxes (an invalid shape
  cannot exist); shapes and supports stay in one form, so equal meanings are equal values. The
  registry's shape tables are interned in a deterministic order, so a client's registry from the
  snapshot has the same tables.
- A branch's shape is computed on read, never tabulated.
- `BlockRegistry::normalize_cell` is the one rule of which two-part cells exist; a mixed cell is
  to its neighbours the union of its parts.
- Removing missing content never removes air, and never rewrites a chunk that holds none of the
  removed blocks.

## Light (ADR 0042, INV-31)

- Light is derived, never stored on disk nor sent (only the open sky is).
- The propagation rule is `sent` (`src/light/region.rs`), shared by the oracle and the engine:
  change it there only, and keep the engine equal to the oracle.
- Call `LightWorld::leave` while the chunk's blocks are still readable.

## Appearance and meshing

- Appearance is plain numbers only: images and layer assignment belong to `game_content` and the
  client. `FaceFlags` are mirrored in `game_client`'s terrain shader (`src/terrain/terrain.wesl`,
  `block_uv.wesl`); `random_quarter_turns` is a fixed hash pinned on a table of positions that
  the shader ports bit for bit with the same table: changing it changes how every world looks.
- `mesh_naive` stays the reference: `mesh_greedy` must produce exactly its unit faces. Any
  change to either mesher keeps that test passing.
- The chunk is sampled with a one-voxel border (34³), so the neighbours must be loaded. An edit
  on a border also invalidates the meshes of the affected neighbours (up to 7 at a corner).
  Tested.
- `mesh_known_empty` is conservative and tested against `mesh_greedy`: keep it so when the
  meshing rules change.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Coordinates, faces, sub-block positions, raycast | `src/spatial/`, `src/raycast.rs` | Coordinates and geometry |
| Paletted storage, codec, compression, changed columns | `src/chunk/storage.rs`, `codec.rs`, `compression.rs`, `columns.rs` | Chunk storage and encoding |
| Mixed cells, content removal, support scans, face connectivity | `src/cell.rs`, `src/registry/cells.rs`, `src/chunk/removal.rs`, `supports.rs`, `connectivity.rs` | Cells of two parts and chunk scans |
| Flags, shapes, corners, connected and branching blocks | `src/registry.rs`, `src/registry/`, `src/shape.rs` | Block registry and shapes |
| Appearances, connected textures, naive and greedy meshers, unit faces | `src/appearance.rs`, `src/tiles.rs`, `src/mesher.rs`, `src/mesher/` | Appearance and meshing |
| Fluids, surfaces and motion of a body, mining and tools (their `//!`) | `src/fluid.rs`, `src/surface.rs`, `src/motion.rs`, `src/mining.rs` | - |
| What a block emits, light regions, per-chunk engine, sky | `src/emission.rs`, `src/light.rs`, `src/light/` | Light |
| Far-view tiles and their mesh | `src/far.rs`, `src/mesher/surface.rs` | Far view |
