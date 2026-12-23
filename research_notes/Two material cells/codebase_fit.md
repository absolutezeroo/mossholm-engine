# Two materials per cell: how it fits the codebase, and the rules it must keep

Scope: read-only study of the repository at `3e9c1be` (branch `voxel/foundation`, 2026-12-17). Nothing compiled.
Sources are repository paths (relative to the repo root) with line numbers where useful; one external
primary source (SQLite docs) checks a migration claim. Numbers marked "estimate" are computed here
from the code's layouts, not measured.

## Q1. What exactly did the owner decide, and what does today's slab do?

### Takeaway
The owner wants (a) two half-blocks of different materials in one cell, each breakable alone, (b) a slab
or stair placed against a slab's empty half to go into that cell, (c) a full block placed on a bottom
slab's top to fill the upper half as a half-block of its own material (every material gets an automatic
half), (d) stair corners (already done, B3-6). Today's `slab` trait only merges two halves of the **same**
type into its own `double` state; different materials never merge, by ADR 0035's explicit rule.

### Cited Findings
- Owner decisions of 2026-12-17: mixed slabs in one cell, each half breakable alone ("Même case, cassables à part"), unlike Minecraft; fill the empty half; a full block on a bottom slab fills the upper half as a half of its own material, "every material gets an automatic half-block version", never Minecraft's gap; to be done as "research and an ADR first, a storage change" — [memory note multi-part-cells-decision.md](C:/Users/Ctuto/.claude/projects/D--Developpment-voxel-mmo/memory/multi-part-cells-decision.md); [docs/ROADMAP.md row B3, line 93](docs/ROADMAP.md).
- ADR 0035's composition rule: "a `slab` trait with values `bottom`, `top`, `double` (default `bottom`); placing a slab into a cell holding the other half of the **same** slab type writes `double`; different materials never merge" — [docs/adr/0035-placement-resolved-from-the-aimed-cell.md](docs/adr/0035-placement-resolved-from-the-aimed-cell.md) (Decision, "Composition in B3").
- ADR 0035 amendment B3-2b: "The `slab` trait is written for the bottom half: `top` is it flipped, `double` both halves (the full cube when they fill the cell); `half` and `slab` on one block are refused"; a slab's shape must have every box within y 0..8 — [ADR 0035 amendment](docs/adr/0035-placement-resolved-from-the-aimed-cell.md); enforced in [crates/game_content/src/blocks/shapes.rs:515-535](crates/game_content/src/blocks/shapes.rs) (lower-half check, `doubled` must be `is_full()`), [crates/game_content/src/blocks/components.rs:458-480](crates/game_content/src/blocks/components.rs) (`half`+`slab` refused; `slab` without `shape` refused), property values `["bottom","top","double"]` default `bottom` at [components.rs:255](crates/game_content/src/blocks/components.rs).
- The merge is in the shared resolver: `completed_by_click` (aimed block same type as the incoming default, clicked on the open face: bottom→`PosY`, top→`NegY`) and `completed_by` (neighbour holds the other half of the same type), both returning `doubled(..)` via the reserved `slab` property; both start with `registry.block_type(a)? != registry.block_type(b)? → None` — [crates/game_sim/src/edit/resolve.rs:80-97, 204-260](crates/game_sim/src/edit/resolve.rs).
- `placement_state` sets `half` and `slab` from the clicked face, else the hit point's half, "never `double`" — [crates/game_sim/src/placement.rs:72](crates/game_sim/src/placement.rs); [crates/game_sim/AGENTS.md](crates/game_sim/AGENTS.md).
- A second click on a completed slab is refused because the aim's hit must lie on a face of the aimed state's selection boxes within `HIT_TOLERANCE` = 4/256 (`EditError::TargetChanged`) — [resolve.rs:42-45, 76-78, 184-202](crates/game_sim/src/edit/resolve.rs).
- The shipped pack has one slab type and one stair type: `cobblestone_slab` = `slab` + `shape(collision: boxes([(0,0,0,16,8,16)]))`; `cobblestone_stairs` = `orientable(horizontal)`, `half`, `corners`, two boxes — [content/mossholm/blocks/cobblestone_slab.ron](content/mossholm/blocks/cobblestone_slab.ron), [cobblestone_stairs.ron](content/mossholm/blocks/cobblestone_stairs.ron).
- Per-state shape compile order: "`half=top` flips it, then `facing` turns it about the vertical ... and `axis` lays its up along x or z" — [ADR 0034 amendment B3-1b](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md); the flip test also reads `slab=top` at [shapes.rs:296](crates/game_content/src/blocks/shapes.rs).

### Inferences
- "Automatic half for every material" cannot simply be "add the `slab` trait to every type": `placement_state` always picks `bottom`/`top` for `slab` (never `double`), so placing a plain stone block would place a stone slab. The full block must stay the placeable default and halves must be produced only by the resolver's fill rule (a new trait or engine rule, not today's `slab`).
- An `axis`-oriented material (oak_log) given a half through today's turn order would have its half box turned by `axis` after the flip: an `axis=x` log's "bottom half" would compile to a side (x) half, i.e. a vertical slab. Needs an explicit rule and test (the components check refuses `half`+`slab`, but nothing visible refuses `orientable(axis)`+`slab`).
- "A stair placed against a slab's empty half goes into that same cell" is geometrically underspecified: a top-half stair is the top half plus a lower quarter (flip of `(0,0,0,16,8,16)+(0,8,8,16,16,16)`), whose lower quarter intersects a bottom slab's box. Either the stair is refused there, or only shapes whose boxes do not intersect may share a cell. `Shape::intersection` (B3-6a) is the natural test.
- Two half-types of one material (the pack's `cobblestone_slab` and an automatic cobblestone half) would be two ids for the same thing; `cobblestone_slab[slab=double]` is already a full cube that is not `mossholm:cobblestone` (different id, so different drop and different merge partner). Automatic halves make the hand-written slab type redundant; ADR 0033 aliases are per type and `value_aliases` per property, so mapping `cobblestone_slab[slab=double]` to `cobblestone` is not expressible today (gap to settle in the ADR).

### Gaps
- Whether "fill the empty half" also applies to top slabs' empty lower half for a full block clicked from below, and what happens when the incoming material has no half (plant, stairs, glass if added): fall back to the neighbour cell (Minecraft) or refuse. Owner question.
- Whether vertical (side) halves are in scope: they multiply every count below by up to 3.

## Q2. Where does "one BlockId per cell" live? (the blast-radius map)

### Takeaway
Everything from storage to wire to disk to meshing stores and reads exactly one `u16` per cell; most consumers
then go through `BlockRegistry` lookups keyed by that id (shapes, flags, support, occlusion, corners). So a design
that keeps one id per cell (a combined id) touches only the registry/content/resolver/mesher-appearance layer; a
design that stores a second value per cell touches storage, codec, persistence schema, wire, `VoxelWorld`, the
padded mesher sample and ~30 files of call sites.

### Cited Findings
Storage and codec (`game_voxel`):
- `BlockId(pub u16)`, `AIR = 0`; `MAX_PALETTE = 256`; `ChunkStorage { Uniform, Paletted, Direct(Box<[BlockId; 32768]>) }`; `get(LocalPos) -> BlockId`, `set(LocalPos, BlockId) -> BlockId`, `compact`, `from_fn(Fn(LocalPos)->BlockId)` — [crates/game_voxel/src/chunk/storage.rs:15-148](crates/game_voxel/src/chunk/storage.rs).
- Codec: `CHUNK_FORMAT_VERSION = 1`; `MAX_ENCODED_CHUNK_LEN = 2 + 32768*2` (65,538); tags Uniform/Paletted/Direct; decode validates everything — [crates/game_voxel/src/chunk/codec.rs:25-34, 62-92](crates/game_voxel/src/chunk/codec.rs); ADR 0005 layout (Paletted max 33,284 bytes) — [docs/adr/0005-chunk-format.md](docs/adr/0005-chunk-format.md).
- Compression bound `MAX_COMPRESSED_CHUNK_LEN = zstd_compress_bound(MAX_ENCODED_CHUNK_LEN)` (65,825) — [chunk/compression.rs:19-28](crates/game_voxel/src/chunk/compression.rs); wire `MAX_CHUNK_PAYLOAD_LEN = MAX_COMPRESSED_CHUNK_LEN` — [crates/game_protocol/src/world.rs:15-17](crates/game_protocol/src/world.rs).

Registry (one compiled shape set per id):
- `BlockRegistry { names, flags, colors, index, types, type_index, state_of, shape_tables, shape_set_of: Vec<u16> }` — [crates/game_voxel/src/registry.rs:162-178](crates/game_voxel/src/registry.rs); per-id lookups `collision`, `selection`, `support_offered`, `occludes`, `occluded_faces`, `required_support`, `stands_on`, `collision_at`/`selection_at`/`corner_at` — [registry.rs:581-790](crates/game_voxel/src/registry.rs). `ShapeSet { collision, selection, support: [u16;6], occludes: u8, needs, needs_area }` — [registry/shapes.rs:30-41](crates/game_voxel/src/registry/shapes.rs).
- The registry is "Built once at load; immutable afterwards" — [registry.rs:159-161](crates/game_voxel/src/registry.rs); `with_states` requires every state of every type to have a row — [registry.rs:337-346](crates/game_voxel/src/registry.rs); `MAX_STATES_PER_BLOCK = 64` — [registry/state.rs:18](crates/game_voxel/src/registry/state.rs); `MAX_PROPERTIES = 16`, values `[a-z0-9_]+` via `is_valid_name_part` — [registry/state_key.rs:16, 82-94](crates/game_voxel/src/registry/state_key.rs); `MAX_BLOCK_NAME_LEN = 96`, `MAX_SNAPSHOT_LEN = MAX_SNAPSHOT_COMPRESSED_LEN = 4 MiB` — [registry.rs:44-53](crates/game_voxel/src/registry.rs).

Simulation (`game_sim`):
- `VoxelWorld { chunks: BTreeMap<ChunkPos, Arc<ChunkStorage>> }`, `block(pos) -> Option<BlockId>`, `set_block(pos, BlockId) -> Option<BlockId>` — [crates/game_sim/src/world.rs:28-54](crates/game_sim/src/world.rs).
- `try_edit`: `Edit::Break { block }` breaks the whole cell to `AIR` (checks `BREAKABLE`, `neighbours_obstruct`), then one `set_block(pos, new)`; `Applied { pos, old, new }` — [crates/game_sim/src/edit.rs:97-139](crates/game_sim/src/edit.rs); `edit_cell` returns one `BlockPos` — [edit.rs:144-159](crates/game_sim/src/edit.rs).
- Resolver writes one `(pos, state)` `Resolution` — [resolve.rs:47-118](crates/game_sim/src/edit/resolve.rs).
- Collision per cell: `block_collides`, `collision_in(world, registry, block, cell)` — [crates/game_sim/src/physics/collision.rs:151-184, 222](crates/game_sim/src/physics/collision.rs).

Wire (`game_protocol`, `PROTOCOL_VERSION = 14` at [lib.rs:47](crates/game_protocol/src/lib.rs)):
- `Edit::Break { block: BlockPos }` (no aim, no part), `Edit::Place { against, face, block, aim: PlaceAim { hit: [u8;3], yaw, pitch } }`; `EditResult::Rejected { pos, actual: BlockId }` — [crates/game_protocol/src/edit.rs:19-145](crates/game_protocol/src/edit.rs).
- `WorldToClient::ChunkData { pos, revision, payload }`, `BlockChanged { pos, block: BlockId, revision }`, `EditAck { seq, result }`; `ChunkPayload::Uniform(BlockId) | Encoded(EncodedChunk)` — [crates/game_protocol/src/world.rs:25-48, 76-84](crates/game_protocol/src/world.rs).

Persistence (`game_persistence`):
- `chunk.data BLOB NOT NULL CHECK (length(data) BETWEEN 1 AND 65825)`; `chunk_edits(chunk, seq, revision, local CHECK 0..32767, block CHECK 0..65535, PRIMARY KEY (chunk, seq)) WITHOUT ROWID` — [crates/game_persistence/migrations/20261210180000_chunks.up.sql](crates/game_persistence/migrations/20261210180000_chunks.up.sql).
- `JournalEdit { chunk, revision, local, block }` — [crates/game_persistence/src/chunk/batch.rs:8-16](crates/game_persistence/src/chunk/batch.rs).
- Restore = decode blob, `chunk.set(edit.local, edit.block)` per journal row, `compact`, check every id `< block_count` — [crates/game_server/src/world/acquire.rs:164-186](crates/game_server/src/world/acquire.rs).

Server:
- `FrameEdits::record(messages, pos, block)`, `settle`, `break_if_unsupported` (`set_block(pos, AIR)`), `encode`, `journal`, `block_changed(record)` — [crates/game_server/src/edit.rs:360-684](crates/game_server/src/edit.rs).
- Block updates: `changed(world, registry, pos)` queues `dependents` (cells whose needed face touches `pos`), budgeted `block_updates_per_tick` — [crates/game_server/src/edit/updates.rs:1-20, 53-98](crates/game_server/src/edit/updates.rs).

Client:
- Aim: `raycast_cells` with `chunks::ray_cell` → `RayCell::{Unknown, Empty, Full, Boxes(&[Box16])}` from `game_sim::selection_in`; `RayHit { block, face, point, distance }` (no box index) — [crates/game_voxel/src/spatial/raycast.rs:76-103](crates/game_voxel/src/spatial/raycast.rs), [crates/game_client/src/terrain/chunks.rs:344-359](crates/game_client/src/terrain/chunks.rs); outline draws every selection box of the cell — [crates/game_client/src/player/aim.rs:59-80](crates/game_client/src/player/aim.rs).
- Prediction bookkeeping is per cell: `PendingEdits::predict(Applied)`, `server_changed(pos, block)`, `acknowledge(seq, result)` restores `actual` at `pos` — [crates/game_client/src/net/edits.rs:27-90](crates/game_client/src/net/edits.rs); revisions per chunk — [net/world_sync.rs:127-153](crates/game_client/src/net/world_sync.rs).

Meshing:
- `PaddedChunk { blocks: Vec<BlockId> }` (34³) — [crates/game_voxel/src/mesher.rs:84-85](crates/game_voxel/src/mesher.rs); `drawn_as_boxes` = non-air whose selection is not full; `push_boxes` takes **one** `appearances.get(block)` for all of the cell's boxes — [mesher.rs:298-370](crates/game_voxel/src/mesher.rs); greedy builds bit columns from `occluded_faces(block)` and `appearances.get(block)` per cell — [mesher/greedy.rs:122, 255](crates/game_voxel/src/mesher/greedy.rs). `BlockAppearances(Vec<BlockAppearance>)` indexed by `BlockId` — [appearance.rs:99-109](crates/game_voxel/src/appearance.rs); client appearance files require one per block but air — [docs/ARCHITECTURE.md:86](docs/ARCHITECTURE.md).

Content (`game_content`):
- Hash preimage: per id the full state-key name + flags + colour; per type name, properties, default, connects, support_on, shape sets, corner shapes; per id its (type, state index); then the shape tables — [crates/game_content/src/content_hash.rs:56-150](crates/game_content/src/content_hash.rs); `CONTENT_HASH_VERSION = 2` — [content_hash.rs:22](crates/game_content/src/content_hash.rs). The preimage **is** the snapshot payload; a layout change bumps `CONTENT_HASH_VERSION` and `PROTOCOL_VERSION` — [docs/adr/0012-content-synchronisation.md:92-94](docs/adr/0012-content-synchronisation.md).
- Id assignment: rows appended, never rewritten, every state no row reaches gets a new row at open — [crates/game_content/src/blocks/ids.rs:1-12](crates/game_content/src/blocks/ids.rs).

Call-site counts of per-cell reads/writes (`.block(`, `set_block(`, `padded.get(`), non-test files, by grep: `game_sim/src/world.rs` 20, `game_sim/src/edit.rs` 16, `game_voxel/src/mesher.rs` 13, `spatial/fixed.rs` 7, `mesher/greedy.rs` 6, `physics/collision.rs` 6, `game_server/src/session/placement.rs` 5, `game_client/src/player/aim.rs` 5, `game_worldgen/src/lib.rs` 4, plus ~20 more files with 1-3 each (updates.rs, edit.rs, chunks.rs, world_sync.rs, player_interest.rs, spawn.rs, prefill.rs, stream.rs, meshing.rs, debug views, `game_bots/src/behaviour.rs`) — grep over `crates/` (this study).

### Inferences
- Every consumer below "the id" already asks the registry, never the id itself. That is the leverage point: a combined id whose shapes are compiled as the union of its parts makes collision, support, occlusion, ray hit and corner logic work unchanged. What does not survive a combined id: (1) per-part appearance in the mesher (`push_boxes` has one appearance per cell), (2) part targeting (`RayHit` has no box index; a bottom-slab + top-half pair of cubes has a *full* union, so `ray_cell` returns `RayCell::Full` and the outline is the whole cell), (3) breaking one part (`Edit::Break` carries no hit), (4) drops (which part left).
- A second value per cell instead changes `ChunkStorage`, `CHUNK_FORMAT_VERSION`, the size caps chain (`MAX_ENCODED_CHUNK_LEN` → `MAX_COMPRESSED_CHUNK_LEN` → `MAX_CHUNK_PAYLOAD_LEN` → `chunk.data` CHECK), `JournalEdit`/`chunk_edits`, `BlockChanged`, `EditResult::Rejected`, `VoxelWorld::block`'s return type, `PaddedChunk`, `PendingEdits`, plus every caller in the grep list.

### Gaps
- `game_server/src/session/placement.rs`, `player_interest.rs`, worldgen and bots call sites were counted, not read line by line.

## Q3. The candidate designs: what each changes, layer by layer

### Takeaway
(B) a combined state id per material pair keeps storage, wire bytes, journal and checkpoints unchanged but costs
M·(M−1) permanent world ids, collides with the 64-state cap, the 96-byte name cap and (for ~200 materials) the 4 MiB
snapshot cap, and "lazy" generation contradicts an immutable, hash-verified registry. (A) a second per-cell layer
costs a chunk-format, protocol and schema change but zero ids per pair and scales to any pack; ADR 0017 and ADR 0033
already anticipate a separate per-voxel layer for fluids, which A could share. (C) a side table / block entity is A
with worse hot-path access and a dependency on unbuilt B5. (D) the automatic half trait is not an alternative: every
design needs it (or an equivalent "material + part" derivation) for the halves themselves.

### Cited Findings
- ADR 0033 decision 4: "No `waterlogged` property: the name `contains_fluid` is reserved and the fluids ADR decides a separate layer" — [docs/adr/0033-block-states-and-components.md](docs/adr/0033-block-states-and-components.md); ADR 0017 option 4 "Separate fluid layer per voxel ... changes the chunk format (ADR 0005)", pro "water and block in the same cell" — [docs/adr/0017-static-water.md:30, 96-97](docs/adr/0017-static-water.md); ADR 0034 open point "Liquids sharing a cell with a block (ADR 0017): not in B3" — [ADR 0034](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md).
- ADR 0033 rejected side bits/side channels for *states*: "side bits or a side channel change the chunk format and the mesher for no budget gain at 32³ paletted chunks" — [ADR 0033, Pros and cons](docs/adr/0033-block-states-and-components.md). For pairs the budget gain is real (Q4), so that argument does not carry over.
- ADR 0033 decision 6: start-up log "ids used N / 65,536", a warning past 32,768; "Called into question if the id budget passes half on real content"; "Names in chunk palettes stay the escape hatch past half the budget" — [ADR 0033](docs/adr/0033-block-states-and-components.md).
- ADR 0009: ids are append-only, "never reuses an id", 65,536 over the whole life of the world; table loaded and new names inserted "in a single transaction, on startup, outside the tick"; "No hot reload of gameplay data: it would change the `BlockId`s and the prediction under the client's feet" — [docs/adr/0009-data-driven-content.md](docs/adr/0009-data-driven-content.md).
- ADR 0012: the snapshot is built once at server start-up, verified by BLAKE3 before use; the server checks its own snapshot against the 4 MiB caps at start-up and "refuses to start, pointing to a chunked transfer" — [docs/adr/0012-content-synchronisation.md:94, 100](docs/adr/0012-content-synchronisation.md).
- Shape primitives that already exist: `Shape::union` (disjoint boxes, the full cube when they fill the cell, `TooManyBoxes` past 8), `Shape::intersection`, `Box16::minus`, `Shape::covers_cell`, `MAX_BOXES_PER_SHAPE = 8` — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) (Shapes, steps B3-2b and B3-6a).
- Corners are derived at read time from neighbours' `facing`/`half` by `corner_at`, never stored; occlusion and offered support of a corner block are narrowed to what all variants share so "nothing a neighbour reads depends on a cell two away" — [ADR 0034 amendment B3-6a](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md); [registry.rs:700-755](crates/game_voxel/src/registry.rs).
- Block entities (B5) are not built; ADR 0033 places "everything unbounded or server-only" in them; INV-26 forbids item data in chunk or mod blobs — [ADR 0033](docs/adr/0033-block-states-and-components.md), [docs/INVARIANTS.md INV-26](docs/INVARIANTS.md).
- SQLite: `ALTER TABLE ADD COLUMN` may carry a CHECK constraint, tested against existing rows since 3.37.0; changing or adding a CHECK on an existing column needs the 12-step table rebuild — [sqlite.org, ALTER TABLE](https://www.sqlite.org/lang_altertable.html). Committed migrations are never modified (INV-12) — [docs/INVARIANTS.md](docs/INVARIANTS.md).

### Inferences (per design, per layer)

**D — automatic half per material (needed by all designs).** Content: a new trait (e.g. `halvable`, or an engine default for every full-cube type with `solid`+`opaque`) generating `bottom`/`top` part states whose default stays the full block; the full block itself is the "both halves of one material" (no separate `double`). Registry: +2 states per material (or +2 × orientation states); state-cap risk: a type with >21 states cannot triple under the 64-state cap. Resolver: the fill rule (incoming full block clicked on a half's open face → the incoming material's complementary half in the aimed cell). Appearances: a half reuses its material's faces (the mesher already shows "the texture's lower half" on a slab's side). Hash/snapshot: new trait in type defs → `CONTENT_HASH_VERSION` 3 + protocol bump. Alternative with zero ids: halves are not states at all but "material id + part" in a second layer (design A) — the half's shape is derived from the part, its appearance from the material.

**B — combined state id per pair.** Storage, codec, chunk blob, `chunk_edits`, `BlockChanged`, `ChunkData`, `Rejected.actual`: unchanged bytes (a pair is a `u16`). Registry: a pair table `parts(id) -> [BlockId; 2]` and a reverse `pair_of(bottom, top) -> BlockId` (`Vec`/`BTreeMap`, deterministic for INV-05); pair shapes compiled as unions at load (`Shape::union`); occlusion/support from the union. Mesher: pairs must always be drawn as boxes per part with each part's appearance (`drawn_as_boxes` must be true even when the union is full; `push_boxes` loops over parts). Ray/aim: part from the hit point, or `RayHit` extended with the hit box. Protocol: `Edit::Break` gains a hit (new appended variant `BreakPart` or a v15 field change) and the snapshot carries the pair table. Ids: eager generation of every pair is forced by `with_states` ("every state of every type must be named") and by the immutable, hash-verified registry; truly lazy generation would mean growing the registry mid-session: a new `block_names` row committed before the `chunk_edits` row that uses it, a registry delta and a new hash sent to every client, and the client unable to predict a placement that mints an id. Naming: a pair key must be a valid state key ≤ 96 bytes in one namespace; two mod materials from different packs have no common namespace, and a numbered name (`pair:123`) would not resolve stably at the next open (ADR 0033 resolves rows by key). Pair rows outlive the materials (placeholders forever).

**A — a second per-cell layer.** Variant A1, dense: a second `ChunkStorage` per chunk (Uniform(AIR) for almost all chunks: one tag + 2 bytes). Variant A2, cell values: the palette maps an index to a `(BlockId, BlockId)` cell value (palette entries 4 bytes), keeping one index array. Variant A3, sparse list `(local, id)` per chunk. All: `CHUNK_FORMAT_VERSION` 2 and new goldens; worst-case encoded size grows (A1 roughly doubles to ~131 KB; A3's worst case is 32,768 × 4 bytes extra) so `MAX_ENCODED_CHUNK_LEN`, `MAX_COMPRESSED_CHUNK_LEN`, `MAX_CHUNK_PAYLOAD_LEN` and INV-19's pre-allocation cap rise, and the committed `chunk.data` CHECK (≤ 65,825) needs a new migration with a 12-step rebuild (or a format whose worst case still fits). `chunk_edits` needs a part/layer column (a new migration with `ADD COLUMN part INTEGER NOT NULL DEFAULT 0 CHECK (...)` is possible) or rows writing the whole cell value. Wire: `BlockChanged` gets a part (append a `CellChanged` variant), `EditResult::Rejected.actual` becomes a cell value, protocol bump. `VoxelWorld::block` returns a cell (or a new `cell()` next to `block()` for the primary layer), `PaddedChunk` samples both layers, consumers combine shapes at read time (union per pair, cacheable per (id, id) in a `BTreeMap` or computed: the full-cube fast path stays when layer 2 is air). No ids per pair; fluids could use the same layer mechanism later (ADR 0017/0033), though whether one layer can serve both halves and fluids is an ADR question.

**C — per-cell side table / block entity.** Same blast radius as A for every consumer that must see both parts (collision, prediction, meshing, ray are all client-side too, so the table must be replicated and hashed into the chunk's revision); hot paths pay a map lookup per cell unless a marker in the main layer flags "has a second part"; depends on B5's unbuilt block-entity storage, whose purpose (ADR 0033) is unbounded server-only data. Weakest fit.

### Gaps
- No measurement of how many chunks would hold mixed cells in practice; the A1 "uniform air second layer" cost estimate (3 bytes per chunk) follows from the codec layout, not a bench.
- Whether one generic "second layer" can serve both half-blocks and the future fluid layer is not answered by any existing ADR.

## Q4. Budgets: ids, palettes, snapshot

### Takeaway
Current pack: about 26 states; automatic halves add ~26, all mixed pairs ~156 more (fine). A modded pack of ~200
material states: halves +400, mixed pairs +39,800 ids (61 % of the 65,536 lifetime budget, past ADR 0033's
"half the budget" trigger at about 181 materials, and over the whole budget at about 255). The snapshot preimage
for 40,200 pair rows+types lands at roughly 3.5 to 4.5 MB against the 4 MiB cap. Pairs also inflate chunk palettes;
design A spends no ids.

### Cited Findings
- Pack files: air, bedrock, coal_ore, cobblestone, cobblestone_slab (3 states), cobblestone_stairs (`orientable(horizontal)` × `half` = 8), copper_ore, dirt, gold_ore, grass, gravel, iron_ore, oak_log (`orientable(family: axis)` = 3), sand, stone — [content/mossholm/blocks/](content/mossholm/blocks/) (15 files; the four read show no other properties).
- Budget rules: 65,536 ids for the world's life, append-only (ADR 0009); warning past 32,768, decision questioned past half (ADR 0033 decision 6) — [ADR 0009](docs/adr/0009-data-driven-content.md), [ADR 0033](docs/adr/0033-block-states-and-components.md).
- Palette: up to 256 distinct ids per chunk at 1/2/4/8 bits, then `Direct` (32,768 × u16) — [storage.rs:29-39](crates/game_voxel/src/chunk/storage.rs); Paletted encodes at most 33,284 bytes, Direct 65,538 — [ADR 0005](docs/adr/0005-chunk-format.md). Typical generated chunk: 8,344 bytes encoded, 430 bytes zstd — [ADR 0005 note of 2026-12-10](docs/adr/0005-chunk-format.md).
- Preimage layout per id: varint length + state-key bytes + 1 flag byte + 3 colour bytes; per id again: `1, varint(type), varint(index)`; per type: name, property lists, default, connects option, support_on list, shape-set list, corner list — [content_hash.rs:56-125](crates/game_content/src/content_hash.rs). Every preimage byte is attributed by the content report (`cargo xtask content-report`), "a long prefix can reach that cap long before the 65,536 ids" — [crates/game_content/src/report.rs:6-13](crates/game_content/src/report.rs).

### Inferences (estimates from the layouts above)
- Current pack ids: 1+1+1+1+3+8+1+1+1+1+1+1+3+1+1 = **26**. Half-capable "material states" (full cubes except air and bedrock; oak_log counted per axis): 10 + 3 = **13**.
- Design D (halves as states): +2 per material state → +26 (current), +400 (200 materials).
- Design B (ordered (bottom, top) pairs of different materials; same-material pairs are the full block): M·(M−1) → 13·12 = **156** (total ≈ 208 ids with D); 200·199 = **39,800** (+400 halves = 40,200). M² + M crosses 32,768 at M ≈ 181 and 65,536 at M ≈ 255. Side halves (x and z) would multiply pairs by up to 3 (≈120,000 for 200 materials: impossible). Pairs involving stairs or other partial shapes add more.
- Modelling pairs as properties of one type is impossible: M × M states break `MAX_STATES_PER_BLOCK` (64) past M = 8, and property values cannot hold `ns:name`.
- Snapshot per pair modelled as its own one-state type: row ≈ L + 10 bytes, type def ≈ L + 11 bytes (L = key length) → ≈ 2L + 21. For L = 35..45: 91..111 bytes × 40,200 ≈ 3.7..4.5 MB vs 4,194,304 bytes; the server would refuse to start near the top of that range (ADR 0012 rule). Pair shapes deduplicate (a slab-pair union is the full cube), so shape tables do not grow much.
- Palettes under B: each distinct pair in a chunk is a palette entry; a builder's chunk with many combinations can push the 8-bit palette toward `Direct` (32 KiB → 64 KiB in memory per chunk), but 256 distinct ids in one 32³ chunk is unlikely in practice (unmeasured). Under A1 the main palette is untouched and the second layer has its own small palette.

### Gaps
- The real preimage size of the current pack was not computed (no run); `cargo xtask content-report` would give it.
- No data on how many materials real mod packs ship; "200" is the brief's hypothesis.

## Q5. Correctness rules each layer must keep, and the failure modes to test

### Takeaway
The rules are the ones B3 already enforces per cell, generalized to parts: the server derives the part and the
destination from the aimed cell, face and hit (never from a client-sent part id or pair id); prediction runs the same
pure resolver; parts never overlap; a part change is a change of the cell for revisions, updates, journal and broadcast;
consumers read compiled unions, so nothing reads a cell two away; each format change bumps its version with goldens.

### Cited Findings
- Server authority: the client sends intents only; `Edit::Place.block` must be a `PLACEABLE` default state (aliases and non-default states are refused by that check) — [docs/INVARIANTS.md INV-01, INV-02](docs/INVARIANTS.md), [ADR 0033 decision 5](docs/adr/0033-block-states-and-components.md).
- Same pure function for client and server: `try_edit`/`resolve_place`; reach and line of sight measured by the caller from the server eye to the aimed cell; caps applied to the destination's chunk; a refusal names the destination only once decided (review of B3-2b: naming it earlier leaked whether a far cell was free) — [crates/game_sim/AGENTS.md](crates/game_sim/AGENTS.md), [ADR 0035 amendment](docs/adr/0035-placement-resolved-from-the-aimed-cell.md).
- Target-changed rule: the hit must lie on a selection box face of the aimed state; refusals never redirect — [resolve.rs:22-26, 76-78](crates/game_sim/src/edit/resolve.rs).
- Player overlap is tested against the collision boxes of the state written, and against neighbours whose corner would change (`neighbours_obstruct`), for placing and breaking — [resolve.rs:106-163](crates/game_sim/src/edit/resolve.rs), [edit.rs:109-122](crates/game_sim/src/edit.rs).
- Support: one rule for placing and breaking (`stands_on`: neighbour's offered support covers the needed area); the server re-checks only cells whose needed face touches a change, budgeted (INV-30) — [registry.rs:578-612](crates/game_voxel/src/registry.rs), [updates.rs:1-20](crates/game_server/src/edit/updates.rs).
- Occlusion: a face is hidden only by a neighbour that occludes the face it touches; only blocks occluding all six faces darken AO; partial occlusion masks deferred — [crates/game_voxel/AGENTS.md (Meshing)](crates/game_voxel/AGENTS.md), [ADR 0034 Open points](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md). Light is B4's ADR (not built) — [ROADMAP B4](docs/ROADMAP.md).
- Journal: every block edit is a `chunk_edits` row in the tick's transaction; checkpoints compact it; a chunk unloads only after its latest revision is confirmed; INV-24: an edit granting or consuming items is journaled in the same transaction as the item op — [docs/adr/0024-inventory-persistence-ordered-journal.md (amendment 2026-12-10)](docs/adr/0024-inventory-persistence-ordered-journal.md), [docs/INVARIANTS.md INV-24](docs/INVARIANTS.md). Items and drops are not built yet ("drops" listed as server-only logic) — [docs/ARCHITECTURE.md:30](docs/ARCHITECTURE.md).
- Broadcast: F02-A, an edit is accepted only when its change can be broadcast; revision +1 per change; one encoding per changed chunk per frame — [ROADMAP B1 row](docs/ROADMAP.md), [reports/Slab placement study.md](reports/Slab%20placement%20study.md).
- Versioning: wire change → `PROTOCOL_VERSION` + 1, changelog, goldens; variants appended at the end; semantics change needs an ADR (INV-06); chunk bytes → `CHUNK_FORMAT_VERSION` + golden review; preimage layout → `CONTENT_HASH_VERSION` + protocol bump; snapshots accepted by a human only (INV-15) — [docs/INVARIANTS.md](docs/INVARIANTS.md), [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md), [content_hash.rs:10-13](crates/game_content/src/content_hash.rs). ADR 0035 foresaw "A new `Edit` variant only if a future block has two gestures on the same (cell, face, hit)" — [ADR 0035](docs/adr/0035-placement-resolved-from-the-aimed-cell.md).
- Determinism: no std `HashMap`/`HashSet` iteration in `game_sim` (clippy `disallowed-types`), integer shapes only — [docs/INVARIANTS.md INV-05](docs/INVARIANTS.md), [crates/game_sim/AGENTS.md](crates/game_sim/AGENTS.md).
- Unknown neighbours: corners read an unloaded neighbour as none, "a short prediction difference until it arrives"; a move touching an unknown cell freezes — [ADR 0034 amendment B3-6a](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md), [crates/game_sim/AGENTS.md](crates/game_sim/AGENTS.md).

### Inferences: rules per concern, and the tests to write first
- **Ray targeting of a part.** The part is chosen from the quantized hit (`PlaceAim.hit`, 1/256): top face → upper part, bottom face → lower part, side face → by `hit[1]` against the part boundary, with a fixed integer tie rule at exactly half height. The client outline must show the part, not the cell (today it draws all of the cell's selection boxes). Tests: side hit at y = 127/128/129 picks the expected part on client and server; a ray through a mixed cell's boundary never selects the hidden part.
- **Breaking one part.** `Edit::Break` must carry a hit (new appended variant or v15 change) and the server must check the hit lies on a box of the part named (else `TargetChanged`), so a client cannot break the hidden or the far part through the near one. The remaining part is written (pair → single half), never air. Tests: break the lower part of oak-below/stone-above leaves stone top half; two players breaking different parts in one frame give air with both acks consistent; both breaking the same part: the second refused `TargetChanged` with `actual` = the remaining half; a predicted break of the wrong part reconciles.
- **Fill rules.** Incoming half/full block into a half's open part: written only if the incoming part's collision and selection do not intersect the existing parts (`Shape::intersection` empty) and the union fits 8 boxes; same material on both halves canonicalizes to the full block (never a "stone/stone" pair); oak slab + oak slab still gives today's result. Tests: full block on bottom slab top → mixed cell, not the cell above; second click on the now-full cell → `TargetChanged`, not a third part; a stair against a slab's empty half (refused or defined); a material with no half → neighbour or refusal as the ADR decides; a player standing inside the empty half → `ObstructedByPlayer`.
- **Support and updates.** A pair's offered support per face is the union of its parts' (bottom slab + top half offers a full top face; breaking the top half removes it), so a part change must queue `dependents` like any cell change. Whether a lone top half needs support is a content decision (today a top slab floats). Test: a flower on a mixed cell falls when its top part is broken, through the budgeted queue, journaled and broadcast.
- **Occlusion and AO.** Union occlusion: oak bottom + stone top (both opaque) hides all six neighbour faces; the interior face between the two parts must not be drawn (or is overdraw only, as between two boxes of one shape today); AO: decide whether a full union of two opaque halves darkens AO like a cube (today boxes carry none). Light waits for B4; the ADR must say how a mixed cell transmits light.
- **Meshing.** Each part drawn with its own appearance; the greedy mesher never merges mixed cells (already true for box-drawn cells); the `unit_faces` oracle must cover mixed cells; chunk borders sample both parts of neighbour cells (34³ padding).
- **Prediction.** Client and server share the resolver and the part-selection rule; prediction equality tests over the in-memory link, as ADR 0035 required for slabs.
- **Persistence.** B: a pair row is a `BlockId` like any other; tests: restart restores a mixed cell; removing a material's pack leaves its pairs as placeholders (and what the placeholder looks like: a full magenta cube in a half cell?). A: journal row per part change with a part column; checkpoint round trip of both layers; crash between the two parts' rows of one tick (same transaction, so whole or nothing); an old world (format 1) loads with an empty second layer.
- **Drops (with I1).** The item granted is the removed part's material, computed by the server from (old cell, new cell), journaled with the chunk edit in one transaction (INV-24); test no duplication when one part is broken and the cell is checkpointed in the same tick.
- **Hostile peer.** A `BlockChanged`/`ChunkData` naming a pair id unknown to the snapshot disconnects (today's rule for ids past the registry); a second-layer payload larger than the new cap is refused before allocation (INV-19); a client sending a pair id or a half state as `Place.block` is refused (`NotPlaceable`).
- **Corners.** A mixed cell is not a corner block (no `facing`); a stair beside it reads it as "none". Test that adding a part next to stairs never changes their corner around a player (`neighbours_obstruct`).

### Gaps
- No existing code decides how light, AO or the interior face of a mixed cell should look; B4 and the owner's visual check decide.
- Item/drop rules do not exist yet (I1/I2), so drop tests can only be specified.

## Q6. Which design keeps the invariants (INV) and ADR 0009's append-only ids?

### Takeaway
All designs can keep INV-01/02 (part derived by the server from the hit), INV-05 (pure integer lookups, `BTreeMap`/`Vec`
only) and INV-30 (no sweeps: part changes are ordinary events). The decisive differences are INV-16/ADR 0009 (B burns
M² permanent ids and needs eager generation; lazy generation breaks the immutable, hash-verified registry and
prediction) versus INV-12/INV-19/INV-06 (A needs new migrations, larger decode caps and format bumps, all routine
procedures with existing skills).

### Cited Findings
- INV-16: ids never changed or reused; a client's ids are the server's, an id outside the snapshot disconnects — [docs/INVARIANTS.md INV-16](docs/INVARIANTS.md).
- INV-30: cost follows player activity; block updates from events through a bounded queue — [docs/INVARIANTS.md INV-30](docs/INVARIANTS.md), [updates.rs:1-20](crates/game_server/src/edit/updates.rs).
- INV-12 (committed migrations never modified), INV-19 (bounded decode before allocation, 65,538-byte chunk cap), INV-06 (wire versioning) — [docs/INVARIANTS.md](docs/INVARIANTS.md).
- INV-17: the snapshot is data only, verified by hash before use — [docs/INVARIANTS.md INV-17](docs/INVARIANTS.md).

### Inferences
- **B (combined ids)**: keeps INV-12/19 and the chunk/journal formats; strains INV-16's budget (M² ids, forever, placeholders after a pack removal), ADR 0033's 64-state cap and name rules, and ADR 0012's 4 MiB cap at mod scale. "Lazy" B is incompatible with ADR 0009 ("inserting new names ... on startup, outside the tick"; "no hot reload ... would change the BlockIds and the prediction"), ADR 0012 (hash verified once at join) and `with_states` (every state named), and the client could not predict a placement that creates a pair. Fits the current small pack; does not fit the "modded pack of ~200 materials" goal.
- **A (second layer)**: keeps INV-16 untouched (zero ids per pair; halves either 2 states per material or derived from material + part), INV-05 and INV-30; costs a chunk format v2, a protocol bump, two new migrations (`chunk_edits` part column via `ADD COLUMN ... CHECK`; `chunk.data` CHECK widened via 12-step rebuild unless the worst case stays ≤ 65,825 bytes compressed), raised INV-19 caps with new bounded-decode tests, and a wider `VoxelWorld`/`PaddedChunk` API. It also aligns with the fluid layer ADR 0017/0033 anticipate.
- **C**: no invariant advantage over A, plus a dependency on unbuilt B5 and per-cell map lookups on hot paths.
- **D**: required by A and B alike; its own risks are the placement default (must stay the full block), the 64-state cap for types with many states, the orientation turn order for `axis` blocks, and the duplicate `cobblestone_slab` type.
- A hybrid worth naming in the ADR: B for the halves themselves (2 states per material, through D) and A2-style per-chunk "cell values" for pairs (the palette maps an index to up to two ids): pairs cost palette entries, never world ids, and most code reading `ChunkStorage::get` could keep a `primary()` accessor while shape consumers ask the registry for the union of a cell value.

### Gaps
- No existing ADR text weighs a per-chunk palette of cell values; it is this study's suggestion, to be researched against external engines (other researchers' scope).
- Not verified: lightyear's handling of a `ChunkData` message near a doubled size cap (fragmentation limits, ADR 0003/X1).
