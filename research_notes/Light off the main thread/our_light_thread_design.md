# Moving Mossholm's client light engine to a dedicated thread: design note for our code

Scope: the client's terrain light (ADR 0042 and its amendments), as the code stands on branch
`voxel/foundation` (commit 81806ec, 2026-12-21). Read-only study: nothing was compiled or run.
The owner's decision taken as input: a dedicated light thread, no light work on the frame, the
light of a placed block may land a frame or two after the block. Every claim about our code
cites `path:line`; the few external facts cite their page. Paths are relative to the repository
root `D:\Developpment\voxel-mmo`.

Important precondition found while reading: **ADR 0042 currently says the opposite**
("Who runs it: the client's main thread ... the edited chunk's light is updated in the frame of
the edit", `docs/adr/0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md:125-131`),
and the ROADMAP's B4 row records that the move "first needs the owner's choice of whether a
player's own edit may show its light a frame late, or stays instant with the main thread
computing it and the engine's thread confirming" (`docs/ROADMAP.md:95`). The owner's choice now
exists, so this work starts with an ADR 0042 amendment (skill `write-adr`), then the
`game_client` AGENTS.md "Terrain light" rule (`crates/game_client/AGENTS.md:11`) is rewritten.

## 1. Ownership: a dedicated OS thread or Bevy's AsyncComputeTaskPool? What must cross?

### Takeaway
A single long-lived `std::thread` that **owns** the `LightWorld`, plus its **own replica of the
blocks** (a `game_sim::VoxelWorld` sharing the main world's `Arc<ChunkStorage>`s) and the
registry `Arc`, fed by one FIFO channel from the main thread and answering on a second one. Not
per-event tasks on `AsyncComputeTaskPool`: the engine is one mutable state with one writer, and
the pool is the meshing pool, saturated while streaming.

### Cited Findings
- `LightWorld` is plain data: `BTreeMap<ChunkPos, Arc<ChunkLight>>` for the light, `BTreeMap`s
  of sky masks and shields, and two `BTreeSet`s (`touched`, `changed`); it derives `Clone,
  Default` — [crates/game_voxel/src/light/world.rs:343-360](crates/game_voxel/src/light/world.rs).
  `ChunkLight` holds `[Channel; 4]`, each `Uniform(u8)` or `Nibbles(Box<[u8; 16384]>)` —
  [world.rs:229-233, 309-313](crates/game_voxel/src/light/world.rs).
- It is already proven `Send + Sync` by the compiler: it lives inside the Bevy resource
  `TerrainLight(pub LightWorld)` (`#[derive(Resource, Default)]`), and Bevy resources must be
  `Send + Sync` — [crates/game_client/src/terrain/light.rs:16-24](crates/game_client/src/terrain/light.rs).
  So it can be moved into a thread as is; no `Rc`/`RefCell` anywhere in it (searched).
- The engine's entry points are **not generic** on purpose (`arrive`, `change`, `leave`,
  `set_sky` take `&dyn ChunkSource` and `&BlockRegistry`) so the hot loops run at
  `game_voxel`'s optimisation level whatever the caller's —
  [world.rs:615-663](crates/game_voxel/src/light/world.rs); the reason (a generic entry ran
  unoptimised in the dev profile, tens of ms per arrival) is recorded in
  [crates/game_voxel/AGENTS.md:19](crates/game_voxel/AGENTS.md). A worker in `game_client`
  calling these entries keeps that property.
- The engine reads cells through `ChunkSource::chunk(pos) -> Option<ChunkCells>` (a chunk's first
  layer and optional second layer, borrowed) — [world.rs:92-103](crates/game_voxel/src/light/world.rs);
  the client's implementation is `WorldChunks(&VoxelWorld)` —
  [terrain/light.rs:26-37](crates/game_client/src/terrain/light.rs).
- `VoxelWorld` keeps every chunk and second layer as `Arc<ChunkStorage>`, writes through
  `Arc::make_mut` (copy-on-write while a snapshot is shared), and `insert_chunk` accepts an
  already shared `Arc` — [crates/game_sim/src/world.rs:21-36, 63-103, 123-146](crates/game_sim/src/world.rs).
  `set_cell` carries the second-layer rule (layer created with the first mixed cell) —
  [game_sim/src/world.rs:63-76](crates/game_sim/src/world.rs).
- What the engine needs per event today, as called by the client: `arrive(pos, sky mask,
  &WorldChunks(&world), registry)` after the chunk is inserted; `change(pos, old LightCell, ..)`
  after `set_cell`; `leave(pos, ..)` **before** `remove_chunk`; `set_sky(pos, mask, ..)` —
  [crates/game_client/src/net/world_sync.rs:469-531, 392-394, 649-661](crates/game_client/src/net/world_sync.rs),
  [crates/game_client/src/player/control.rs:610-616](crates/game_client/src/player/control.rs).
- The registry is installed once per session as the `Blocks` resource (the server's registry,
  from the handshake); `run_meshing` already keeps an `Arc<BlockRegistry>` rebuilt only when
  `Blocks` changes — [crates/game_client/src/terrain/meshing.rs:207-211](crates/game_client/src/terrain/meshing.rs);
  `Blocks` is removed whenever the phase is not `InGame` ([crates/game_client/AGENTS.md:30](crates/game_client/AGENTS.md)).
- Bevy 0.20.1 describes `AsyncComputeTaskPool` as "a task pool for CPU-intensive work that may
  span across multiple frames", and `ComputeTaskPool` as the one to use "if the work must be
  complete before advancing to the next frame" —
  [docs.rs bevy_tasks 0.20.1 AsyncComputeTaskPool](https://docs.rs/bevy_tasks/0.20.1/bevy_tasks/struct.AsyncComputeTaskPool.html).
  Our meshing keeps at most two tasks in flight per thread of that pool
  (`MeshQueue::default`, [crates/game_client/AGENTS.md:7](crates/game_client/AGENTS.md)), so the
  pool is kept busy while streaming.
- Precedent in the repo for dedicated threads fed by channels: the telemetry writer
  (`std::thread::Builder` + `crossbeam_channel::bounded`) —
  [crates/game_client/src/debug/remote/telemetry.rs:196, 308](crates/game_client/src/debug/remote/telemetry.rs);
  the integrated server thread polled with `JoinHandle::is_finished` and never joined blocking on
  the main thread — [crates/game/src/integrated.rs:1-22, 126-170](crates/game/src/integrated.rs);
  the server metrics file writer (`mpsc::sync_channel` + thread) —
  [crates/game_server/src/metrics/file.rs:114-115](crates/game_server/src/metrics/file.rs).

### Inferences
- **Why one writer**: every event mutates shared state (the light of up to 27 chunks, the
  `changed` set, sky masks, shields). Per-event tasks would need a `Mutex<LightWorld>`; they
  would serialize on it anyway, block pool threads while waiting, and could run out of order
  (task B taking the lock before task A), which breaks the replica's block order (a `Cell`
  event before its chunk's `Arrive`). A single thread gives FIFO order for free.
- **Why not one long-lived async task on the pool**: it would avoid blocking (async `recv`), but
  its latency would depend on the meshing queue (the executor is cooperative: an edit's light
  would wait behind up to two mesh jobs per thread of 1-3 ms each). A dedicated OS thread is
  scheduled by the OS independently of the pool; one extra thread on top of Bevy's pools is a
  small oversubscription.
- **What crosses per event**: `ChunkPos`, `ColumnMask` (`Copy`), `Cell` (`Copy`), and for an
  arrival two `Arc<ChunkStorage>` clones (`shared_chunk(pos).cloned()`,
  `second_layer(pos).cloned()`): reference counts, no copy. The registry crosses once per session
  as an `Arc<BlockRegistry>` (built from `Blocks` like `run_meshing` does).
- **The worker's `ChunkSource`**: its own `game_sim::VoxelWorld` replica, updated by the events,
  read through the existing `WorldChunks(&replica)`. Reusing `VoxelWorld` reuses `set_cell`'s
  second-layer rule instead of re-implementing it. The worker never reads the main
  `VoxelWorld`. This is allowed by the dependency rules (`game_client` may depend on `game_sim`).
- **Copy-on-write cost**: after an arrival both sides hold the same chunk `Arc`. The main
  thread's first edit of that chunk copies it (as today whenever a mesh task holds it), the
  worker's first application of that edit copies its side; later edits are in place on both
  sides. Memory: one extra copy per edited chunk (4 to 64 KiB), never per loaded chunk.
- Sending the new chunk `Arc` after each edit (instead of the cell) was considered and set
  aside: it re-shares the chunk, so every following main-thread edit of it copies again.

### Gaps
- `ChunkStorage`'s exact heap size per representation was not measured here (only the
  "up to 64 KiB" of the `VoxelWorld` doc comment, game_sim/src/world.rs:21-24).

## 2. The event stream: messages, ordering, the worker's world

### Takeaway
One FIFO stream of four world events plus nothing else, each sent at the exact place the main
thread writes `VoxelWorld` today, numbered by a sequence counter on the main side. The worker
applies the event to its replica and to `LightWorld` in the same order, so the
"leave before `remove_chunk`" rule moves inside the worker and the main thread may remove at once.

### Cited Findings
- Today's write sites and their light calls, all on the main thread:
  - chunk arrival: decode, "same blocks" check, `leave` of the old light if replaced, insert,
    then `set_sky` (same blocks) or `arrive`, then `MeshQueue::chunk_loaded` —
    [world_sync.rs:469-524](crates/game_client/src/net/world_sync.rs);
  - `SkyChanged`: `set_sky` — [world_sync.rs:526-531](crates/game_client/src/net/world_sync.rs);
  - a server cell change or an ack's rollback: `write_cell` reads the old cell, `set_cell`,
    then `change(pos, light_cell(old))`, and records the chunks to remesh —
    [world_sync.rs:649-661](crates/game_client/src/net/world_sync.rs);
  - deferred unloads: `leave` then `VoxelWorld::remove_chunk` —
    [world_sync.rs:387-403](crates/game_client/src/net/world_sync.rs);
  - a predicted edit: `try_edit_by` writes the world, then `change(applied.pos,
    light_cell(applied.old))` — [control.rs:569-616](crates/game_client/src/player/control.rs);
    `Applied` carries `pos`, `old` and `new` cells — [crates/game_sim/src/edit.rs:52-56](crates/game_sim/src/edit.rs).
- Frame order: `predict_edit` runs in `RunFixedMainLoop` (`BeforeFixedMainLoop`) —
  [control.rs:238-252](crates/game_client/src/player/control.rs); `apply_world_messages` in
  `Update`, `.before(meshing::run_meshing)` — [world_sync.rs:39-54](crates/game_client/src/net/world_sync.rs);
  `light_characters` in `PostUpdate` — [crates/game_client/src/character/light.rs:44-46](crates/game_client/src/character/light.rs).
- World messages are applied strictly in order, never out of order —
  [crates/game_client/AGENTS.md:34](crates/game_client/AGENTS.md).
- `arrive` on a held chunk does nothing ("Already held: nothing") —
  [world.rs:615-617](crates/game_voxel/src/light/world.rs); `leave_cells` removes the chunk's
  light first, then clears what its neighbours got through it —
  [world.rs:1081-1088](crates/game_voxel/src/light/world.rs).
- ADR 0042: light "depends only on the blocks loaded, never on the order of the events" (proptest
  over random sequences) — [ADR 0042:115-119](docs/adr/0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md).
- `std::sync::mpsc` has been implemented on top of crossbeam-channel since Rust 1.67, with no API
  change — [Rust 1.67.0 release notes](https://blog.rust-lang.org/2023/01/26/Rust-1.67.0/).
  crossbeam-channel: a full `bounded` channel blocks `send`; "When all senders or all receivers
  associated with a channel get dropped, the channel becomes disconnected" —
  [docs.rs crossbeam-channel 0.5.17](https://docs.rs/crossbeam-channel/0.5/crossbeam_channel/).
- Channel crates already in the workspace: `crossbeam-channel = "0.5"` and
  `async-channel = "2"` — [Cargo.toml:46, 90](Cargo.toml); in `game_client` both are optional,
  behind `debug_remote` only — [crates/game_client/Cargo.toml:23-28, 70-73](crates/game_client/Cargo.toml).

### Inferences
- **Messages** (new file `crates/game_client/src/terrain/light/worker.rs`, or `engine.rs` for the
  pure part):
  ```rust
  pub enum LightEvent {
      /// A chunk stored (new, or replacing one with other blocks).
      Arrive { pos: ChunkPos, blocks: Arc<ChunkStorage>, seconds: Option<Arc<ChunkStorage>>, sky: ColumnMask },
      /// The same blocks again under another mask, or `SkyChanged`.
      SetSky { pos: ChunkPos, sky: ColumnMask },
      /// A cell written (server change, rollback, prediction): the new cell only.
      Cell { pos: BlockPos, cell: Cell },
      /// A chunk removed.
      Leave { pos: ChunkPos },
  }
  ```
  Worker semantics, in order: `Arrive`: if the engine holds `pos`, `leave(pos, replica)` first
  (reading the old blocks still in the replica), then `replica.insert_chunk[_with_parts]` with
  the shared `Arc`s, then `arrive`. `SetSky`: `set_sky` (a chunk not held is ignored by the
  engine, world.rs:1060-1063). `Cell`: `old = replica.cell(pos)`; `replica.set_cell(pos, cell)`;
  `change(pos, light_cell(registry, old), ..)` (skip if the chunk is not in the replica, as
  `write_cell` does today). `Leave`: `leave(pos, replica)` then `replica.remove_chunk(pos)`.
- **The "same blocks" shortcut stays on the main thread** (it compares against the main
  `VoxelWorld`, which is never behind the worker): it chooses `SetSky` or `Arrive`. Its condition
  must change from `self.light.contains(pos)` (world_sync.rs:483, 487) to "`VoxelWorld` holds
  `pos`", since the main side will only have a lagging mirror.
- **Ordering guarantee**: one producer (the main thread: `predict_edit` and `world_sync` run on
  it, in schedule order), one FIFO channel, each event sent right after its `VoxelWorld` write.
  The replica therefore passes through exactly the main world's states, in order. No reordering
  is needed for correctness. (Optional later refinement, only if measured necessary: let `Cell`
  events overtake queued `Arrive`s of *other* chunks, which the order-independence of ADR 0042
  allows; never reorder events of one chunk.)
- **Sequence numbers**: the main side counts events sent (`sent: u64`); each result says the
  last sequence it covers (`through: u64`). That gives the backlog (`sent - through`) and lets
  an edit know when its light has landed (section 4).
- **Channel choice**: both ends must never block the frame and no event may ever be dropped
  (a dropped event desynchronises light for the rest of the session). That rules out a bounded
  channel at this level (full = block or drop). Use an **unbounded** channel and put the bound
  upstream, on the inbox (section 5). `std::sync::mpsc::channel` is enough (crossbeam inside,
  zero new dependency); making `crossbeam-channel` a normal dependency of `game_client` is also
  free (already in `Cargo.lock`) and matches the telemetry writer; pick one and say why in the PR.

### Gaps
- Whether lightyear can hand the client a `ChunkData` whose decode the client then refuses but
  whose slot was already counted is unchanged by this design (acks stay on the main thread).

## 3. Results, the main thread's mirror, and stale meshes

### Takeaway
After each batch, the worker sends one `LightResult`: the new `Arc<ChunkLight>` (or `None`) of
every chunk whose light it changed, added or dropped, the meshes to rebuild (`take_changed`), and
the arrivals it lit. The main thread keeps a read-only **mirror** (`BTreeMap<ChunkPos,
Arc<ChunkLight>>`) that `LightHood::collect`, `remesh_now` and characters read. No mesh epoch is
needed: today's "requeue cancels the stale task" mechanism already acts as one, provided the
mirror update and the requeues happen in the same main-thread system.

### Cited Findings
- `take_changed` returns "the chunks whose mesh reads a cell whose light changed since the last
  call ... held or not" — [world.rs:470-474](crates/game_voxel/src/light/world.rs); `set_level`
  records the cell's chunk and the chunks across each border it lies on —
  [world.rs:544-573](crates/game_voxel/src/light/world.rs); an arrival records the whole
  neighbourhood (`changed_whole`) — [world.rs:575-579](crates/game_voxel/src/light/world.rs).
- `shared_chunk(pos) -> Option<&Arc<ChunkLight>>` exists for mesh tasks —
  [world.rs:452-456](crates/game_voxel/src/light/world.rs); `set_level` reads before
  `Arc::make_mut`, so a chunk someone else holds is copied only for a real change —
  [world.rs:544-557](crates/game_voxel/src/light/world.rs).
- `LightHood::collect(&LightWorld, center)` clones the 27 `Arc`s; a chunk not held reads dark
  inside the world and open sky above it — [terrain/light.rs:39-81](crates/game_client/src/terrain/light.rs).
  It is called by `run_meshing` for async tasks — [meshing.rs:227-243](crates/game_client/src/terrain/meshing.rs)
  — and inside `remesh_now`'s scope — [crates/game_client/src/terrain/chunks.rs:253-292](crates/game_client/src/terrain/chunks.rs).
- Characters read `light.0.light(cell)` once per character per frame in `PostUpdate` —
  [character/light.rs:48-80](crates/game_client/src/character/light.rs).
- `MeshQueue::light_changed(pos)` requeues a loaded chunk; `requeue` drops its in-flight task
  (`in_flight.remove`, dropping a `Task` cancels it) and its unuploaded result —
  [crates/game_client/src/terrain/meshing/queue.rs:247-271](crates/game_client/src/terrain/meshing/queue.rs);
  `start` replaces older work — [queue.rs:326-330](crates/game_client/src/terrain/meshing/queue.rs).
- A chunk is meshed only once its 26 neighbours are loaded, through a per-chunk counter fed by
  `chunk_loaded` / `chunk_unloaded` — [queue.rs:201-245](crates/game_client/src/terrain/meshing/queue.rs),
  [crates/game_client/AGENTS.md:7-9](crates/game_client/AGENTS.md). ADR 0042 requires "A chunk
  is meshed only once its light is current" — [ADR 0042:127](docs/adr/0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md).
- `leave_cells` does not add the leaving chunk itself to `changed` (only cells whose level
  changes do, via `set_level`) — [world.rs:1081-1130](crates/game_voxel/src/light/world.rs).

### Inferences
- **Result type**:
  ```rust
  pub struct LightResult {
      pub through: u64,                                   // last event sequence covered
      pub chunks: Vec<(ChunkPos, Option<Arc<ChunkLight>>)>, // mirror delta: Some = insert, None = remove
      pub remesh: BTreeSet<ChunkPos>,                     // LightWorld::take_changed()
      pub arrived: Vec<ChunkPos>,                          // Arrive events lit in this batch
      pub busy: Duration,                                  // worker time, for diagnostics
  }
  ```
  The delta covers `remesh ∪ arrived ∪ left`: for each position, `light.shared_chunk(pos).cloned()`.
  Departures must be listed explicitly (leave does not mark the chunk itself changed). Cost on
  the worker: one `Arc` clone per position; the next write on the worker to a chunk the mirror
  holds copies it there (`Arc::make_mut`), off the frame.
- **Mirror** (`TerrainLight` keeps its name, its content changes): `chunks: BTreeMap<ChunkPos,
  Arc<ChunkLight>>`, `light(BlockPos) -> Option<Light>`, `shared_chunk(ChunkPos)`.
  `LightHood::collect` and `remesh_now` take the mirror instead of `&LightWorld`
  (chunks.rs:258, terrain/light.rs:48). Memory: the mirror shares the worker's `Arc`s, so it
  costs a map of pointers, not a second copy of the light.
- **Applying a result** (one new system, `apply_light_results`, `Update`, after
  `apply_world_messages`, before `run_meshing`, `run_if(resource_exists::<Blocks>)`): drain
  every ready result with `try_recv` (never `recv`); for each, apply the delta to the mirror,
  then `MeshQueue::chunk_loaded(pos)` for each `arrived` position **still held by `VoxelWorld`**,
  then the urgent synchronous remesh (section 4), then `light_changed` for the rest of `remesh`.
  Because a requeue drops any task started from older light, the last mesh of a chunk always
  reads the last light: no version numbers on meshes.
- **"A chunk is meshed only once its light is current"**: move the `MeshQueue::chunk_loaded`
  call from `Arrivals::chunk_data` (world_sync.rs:513) to the result's `arrived` list. The
  readiness counter then means "blocks and light held", and the first mesh of a chunk never
  reads a neighbour as dark because its light was still in flight. A replaced chunk keeps its
  old mesh until its new light lands (no mixed mesh of new blocks and old light). The guard
  "still held by `VoxelWorld`" covers an arrival followed by an unload in the same backlog
  (the unload already ran `chunk_unloaded`, which is idempotent for a chunk the queue never saw,
  queue.rs:232-236).
- **Lag of the mirror is harmless elsewhere**: a mirror entry for a chunk the main thread just
  unloaded is dropped when the `Leave` result lands; a character in it reads slightly old
  light meanwhile.
- **Where to drain**: one drain point keeps ordering simple. Because `predict_edit` runs before
  the fixed loop and the drain after it in `Update`, a cheap edit (8 µs in caves, 0.9 ms in
  open air, [crates/game_voxel/AGENTS.md:19](crates/game_voxel/AGENTS.md)) will often be lit in
  the same frame; otherwise the next.

### Gaps
- How long one batch should be (events per result) is unmeasured; suggested start: drain the
  channel, process until empty or `light.max_batch_ms` (a new `client.ron` tunable, INV-22),
  then publish, so a burst of arrivals does not hold every result back.

## 4. Predicted edits and rollbacks: what changes, and the tests that assume synchronous light

### Takeaway
An edit's block still shows in its frame (`remesh_now` with the mirror's old light); its light
shows when the result covering the edit's sequence lands, at which point the edited chunks whose
light changed are remeshed synchronously together (no seam), the others asynchronously as today.
Three tests assert synchronous light and need an explicit "let the light land" step.

### Cited Findings
- `predict_edit` today: `light.change`, `take_changed`, `remesh_now(chunks_to_remesh)` with the
  new light, `light_changed` for the rest — [control.rs:610-631](crates/game_client/src/player/control.rs).
  `apply_world_messages` does the same at the end of the frame for server changes and rollbacks
  (`remesh` collected by `write_cell`) — [world_sync.rs:411-417, 649-661](crates/game_client/src/net/world_sync.rs).
- `remesh_now` meshes the edited chunks in parallel in a `ComputeTaskPool::scope` that the frame
  waits for, borrowing `VoxelWorld` — [chunks.rs:244-292](crates/game_client/src/terrain/chunks.rs).
- The owner's earlier choice: the neighbour chunks of a lit edit may relight "a frame or two
  late" — [ADR 0042:15, 57](docs/adr/0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md).
- Tests asserting the light synchronously:
  - `net::tests::edits::a_refused_lamps_light_goes_with_its_rollback` asserts the light **right
    after** `game.edit` (a `run_system_once` of `predict_edit`, no frame) — "lit while predicted"
    — [crates/game_client/src/net/tests/edits.rs:975-1021](crates/game_client/src/net/tests/edits.rs)
    (assert at line 1013; `Game::edit` at edits.rs:273-279);
  - `a_lamps_light_follows_it_on_every_client` reads `TerrainLight.0.light(above)` after
    `step_until` on the block only — [edits.rs:920-969](crates/game_client/src/net/tests/edits.rs);
  - `a_roof_above_the_held_chunks_darkens_them_through_the_servers_sky` reads the sky level —
    [edits.rs:1027](crates/game_client/src/net/tests/edits.rs);
  - `terrain::light::tests::the_light_hood_reads_across_borders` drives a `LightWorld` directly
    (engine-level, unaffected except for the `collect` signature) —
    [terrain/light.rs:89-120](crates/game_client/src/terrain/light.rs);
  - meshing tests read `TerrainLight` through `LightHood::collect` and call `remesh_now(..,
    &light.0)` — [crates/game_client/src/terrain/meshing/tests.rs:611-618, 656-672, 734-742](crates/game_client/src/terrain/meshing/tests.rs);
    they never feed light (empty `TerrainLight`), so only signatures change;
  - `character::light::tests::a_characters_meshes_carry_the_light_at_its_eyes` uses no light
    (open sky) — [character/light.rs:118-142](crates/game_client/src/character/light.rs).

### Inferences
- **New edit flow** (`predict_edit`, and `Arrivals::write_cell` for server changes and
  rollbacks):
  1. write `VoxelWorld` (unchanged);
  2. `seq = light.send(LightEvent::Cell { pos, cell: applied.new })`;
  3. `remesh_now(chunks_to_remesh(pos), &world, &blocks, &light.mirror)`: the block shows now,
     lit by the old light (a lamp placed shows dark for a frame or two; a broken lamp's glow
     lingers as long);
  4. record `light.urgent.insert(chunk, seq)` for each of those chunks (keep the largest seq).
  When `apply_light_results` sees `through >= seq` for an urgent chunk, it remeshes
  `urgent ∩ remesh` with one `remesh_now` (synchronous, the edited chunks together, so no seam)
  and drops them from `urgent`; the other chunks of `remesh` go to `light_changed` as today.
- **Avoid the second remesh when light cannot change**: the engine already returns at once when
  `light_cell(old) == light_cell(new)` (stone for dirt) and then reports nothing in `remesh`, so
  the urgent remesh does not happen; only lit edits pay two remeshes (one per frame, never two in
  one frame).
- **Rollbacks** are just `Cell` events in stream order after the prediction's `Cell`: the worker
  sees prediction then rollback; the final light equals the oracle's. A prediction and its
  rollback in the same batch cost one batch and possibly no visible light at all (correct).
- **`remesh_now` on a chunk whose light is not held yet** (an edit in a chunk whose `Arrive` is
  still in the backlog): it would mesh it dark. Gate: in `remesh_now`, a chunk not yet counted
  loaded by the queue (`!queue.neighbours_loaded(pos)`) is requeued instead of meshed now; the
  arrival result then meshes it with its light.
- **Test adaptations**: `Game::edit` keeps calling `predict_edit`; tests that assert light add
  `game.settle_light(i)` (run the drain once in inline mode, section 6) or one `game.step()`.
  `a_refused_lamps_light_goes_with_its_rollback` becomes: edit, **assert the block is there and
  the light not yet** (new: proves the frame does no light work), settle, assert "lit while
  predicted", step until acked, settle, assert dark. The two other lamp/roof tests wait on the
  light itself (`step_until(|g| light(g, i) == Some(..))`) instead of the block.

### Gaps
- Whether a frame-late light on the player's own lamp is noticeable at 60+ fps is the owner's
  call (already made: acceptable); no measurement exists of the worker's actual latency.

## 5. Lifecycle: session reset, unload in flight, back-pressure, shutdown, panics

### Takeaway
One worker per session, started when `Blocks` is installed and dropped in `SessionReset` (a stop
flag makes it abandon its backlog). Never block the frame: unbounded event channel, back-pressure
applied by pausing the world inbox when the light backlog exceeds a tunable bound (acks then
wait, which throttles the server through its existing in-flight window). A dead worker ends the
session with a notice; no silent restart.

### Cited Findings
- `TerrainLight` is reset with the session by `reset_on_leave` — [terrain/light.rs:21-24](crates/game_client/src/terrain/light.rs);
  the session rule "A new resource a session fills must be reset there" —
  [crates/game_client/AGENTS.md:29](crates/game_client/AGENTS.md).
- `Blocks` exists only between the handshake and the end of `InGame`; systems reading it run
  `run_if(resource_exists::<Blocks>)` — [crates/game_client/AGENTS.md:30](crates/game_client/AGENTS.md).
- Arrival pacing: `arrival_budget_ms` 2.0, `min_arrivals_per_frame` 8, `max_unloads_per_frame`
  64 by default — [meshing.rs:106-110](crates/game_client/src/terrain/meshing.rs); the loop
  `while pacing.allows(applied, started.elapsed())` — [world_sync.rs:294-297](crates/game_client/src/net/world_sync.rs).
  Every `ChunkData` is acknowledged when applied, and "the window also bounds the inbox" —
  [crates/game_client/AGENTS.md:34](crates/game_client/AGENTS.md).
- PITFALLS: "a blocking `send` could freeze the server thread once the client stopped reading
  (M0-3a)"; list failure modes "twice, half way (a dead thread), concurrently, interrupted,
  hostile peer" first — [docs/PITFALLS.md:7-27](docs/PITFALLS.md).
- The integrated server's handle: stop flag, `is_finished` polled each frame, join only when
  finished, `Drop` joins as a last resort, a panic turned into an error and a notice —
  [crates/game/src/integrated.rs:1-22, 120-200](crates/game/src/integrated.rs).
- A chunk made only of lamps costs 17-19 ms to arrive ("the worst a hostile server can send") —
  [reports/Performance baseline.md:29-32](reports/Performance%20baseline.md),
  [crates/game_voxel/AGENTS.md:19](crates/game_voxel/AGENTS.md) ("the engine on its own thread is
  the remedy if it matters, before X1 at the latest").
- crossbeam: a disconnected channel's operations never block —
  [docs.rs crossbeam-channel](https://docs.rs/crossbeam-channel/0.5/crossbeam_channel/).

### Inferences
- **Start**: a system `start_light_worker`, `run_if(resource_added::<Blocks>)`, builds
  `Arc<BlockRegistry>` and spawns `std::thread::Builder::new().name("light".into())`. `VoxelWorld`
  is empty then (world messages are applied only with `Blocks`), so the worker starts empty.
- **Session reset**: `TerrainLight::default()` drops the `LightWorker`; its `Drop` sets
  `stop: Arc<AtomicBool>` and drops the event `Sender`. The worker checks `stop` between events
  (otherwise crossbeam/std deliver the whole backlog before `Disconnected`: up to seconds of
  wasted CPU after a session with a hostile backlog) and exits. Never join on the main thread;
  keep the `JoinHandle` in a small `RetiredLightWorkers` list polled with `is_finished` (as
  `collect_servers` does) or detach it. Results of the old worker cannot reach the next session:
  its channels die with it, so no session epoch is needed.
- **Unload while in flight**: the main thread removes the chunk at once and sends `Leave`; the
  worker leaves it reading its replica. An `Arrive` result for a chunk unloaded since is filtered
  by the "still held by `VoxelWorld`" guard (section 3). A mesh task holding the chunk's blocks or
  light `Arc`s is unaffected (existing upload check `neighbours_loaded`, meshing.rs:197-200).
- **Back-pressure**: backlog = `sent - through` (events), or better a weighted count
  (arrivals only). `ArrivalPacing::allows` also requires `backlog <= light.max_backlog` (new
  tunable, e.g. 64 arrivals, `client.ron`). While over the bound the inbox waits (in order, as
  the rule requires), acks are delayed, the server's window fills and it stops sending. Edits are
  never refused for light (bounded by `PredictedEdits::is_full` and the cooldown). Nothing is
  ever dropped. This also caps the latency an edit's light can suffer behind arrivals
  (max_backlog x cost per arrival: 64 x 0.23 ms ≈ 15 ms on the surface; hostile lamp chunks
  64 x 18 ms ≈ 1.2 s, which only delays light, never the frame).
  Note: `min_arrivals_per_frame` ("so the inbox always drains") must yield to the light bound, or
  the bound is not one; the worker always progresses while alive.
- **Worker death** (a panic in the engine is a bug; the oracle proptests make it unlikely): the
  unwinding thread drops its result `Sender`; `apply_light_results` sees `Disconnected` (or
  `is_finished`), joins the finished thread (does not wait), logs the panic payload at `error`,
  `session::notify("the light engine stopped: ...")` and triggers `LeaveSession`. Light frozen
  for the rest of a session would be a silent failure; restarting needs the sky masks, which
  only the engine keeps (`LightWorld::skies`, world.rs:349-350), so a restart would also require
  the main thread to keep every chunk's mask and replay `Arrive` for every loaded chunk
  (tens of thousands at view distance 32): left as a later option.
- **App exit**: the process ends; a detached worker dies with it; nothing on disk to save.

### Gaps
- Whether lightyear keeps its connection healthy while the client deliberately delays acks for
  seconds (hostile backlog) was not verified; the ack window is ours (`ChunkAck`), so it should
  only slow the stream.

## 6. Headless tests: a synchronous mode and the test API

### Takeaway
Split the worker into a pure `LightEngine` (replica + `LightWorld` + registry; `apply(event)`,
`finish(through) -> LightResult`) and a transport (`LightWorker`) with two modes: `Thread`
(the game) and `Inline` (tests: events queued, processed by the drain system in the same
`app.update()`). Inline is deterministic and exercises exactly the same main-thread code paths.

### Cited Findings
- The `Game` harness steps server and clients with manual time (`TimeUpdateStrategy::ManualInstant`)
  and asserts on resources between steps — [crates/game_client/src/net/tests.rs:182-198](crates/game_client/src/net/tests.rs);
  `Game::edit` runs `predict_edit` with `run_system_once_with` — [edits.rs:273-279](crates/game_client/src/net/tests/edits.rs).
- Policy: no flaky tests, no reruns until green, never assert an exact step count where timing
  is not controlled — [AGENTS.md "Do not"](AGENTS.md), [crates/game_client/AGENTS.md:42](crates/game_client/AGENTS.md).
- The engine itself is already covered by oracle proptests (`the_engine_always_equals_the_oracle`,
  `the_engine_with_the_sky_always_equals_the_oracle`) —
  [crates/game_voxel/src/light/world/tests.rs:241, 842](crates/game_voxel/src/light/world/tests.rs).

### Inferences
- **API sketch** (`crates/game_client/src/terrain/light/`):
  ```rust
  /// The light engine as the worker runs it: no thread, no Bevy. Unit-testable.
  pub struct LightEngine { blocks: VoxelWorld, light: LightWorld, registry: Arc<BlockRegistry>, arrived: Vec<ChunkPos>, left: Vec<ChunkPos> }
  impl LightEngine {
      pub fn new(registry: Arc<BlockRegistry>) -> Self;
      pub fn apply(&mut self, event: LightEvent);
      pub fn finish(&mut self, through: u64) -> LightResult;
  }

  /// How the engine runs: its own thread (the game), or in the drain system (tests).
  #[derive(Resource, Clone, Copy, Default)]
  pub enum LightMode { #[default] Thread, Inline }

  pub struct LightWorker { /* Thread { events, results, stop, handle } | Inline { engine, queue } */ sent: u64, through: u64 }
  impl LightWorker {
      pub fn start(mode: LightMode, registry: Arc<BlockRegistry>) -> io::Result<Self>;
      pub fn send(&mut self, event: LightEvent) -> u64;          // never blocks; returns its sequence
      pub fn drain(&mut self) -> Result<Vec<LightResult>, LightWorkerDied>; // never blocks; Inline: processes the queue
      pub fn backlog(&self) -> u64;
      #[cfg(test)] pub fn settle(&mut self, timeout: Duration) -> Vec<LightResult>; // Thread: recv_timeout until through == sent
  }
  ```
  `LightMode` is a test seam, not a tunable; `Game::new` and the headless meshing apps insert
  `LightMode::Inline`. If the owner wants an A/B switch for `fly-bench`, it becomes a field of the
  `debug` section of `client.ron` (INV-22), never an env read.
- **Test plan** (each written before the code, seen failing; mutation-check the rule it guards):
  1. `LightEngine` unit tests, no thread: (a) a replayed sequence of arrive/cell/leave/set_sky
     events gives the same light as calling `LightWorld` directly on a `VoxelWorld` (proptest over
     random sequences, reusing the oracle generators of `light/world/tests.rs`); (b) a `Leave`
     reads the replica's blocks (mutation: remove before leave); (c) `Arrive` of a held chunk
     with other blocks leaves first; (d) the result's delta lists departed chunks as `None`
     (mutation: forget `left`); (e) `arrived` lists each lit arrival once.
  2. Main-side unit tests of `apply_light_results` in a headless app (Inline): the mirror equals
     the engine after the drain; a chunk becomes meshable only after its arrival result
     (mutation: call `chunk_loaded` on insert again); an arrival followed by an unload before the
     drain never queues the chunk; a result requeues and cancels an in-flight task started from
     older light.
  3. Edits (Inline, `Game` harness): the block shows in the frame of the edit and its light only
     after the drain (`a_lamp_shows_at_once_and_its_light_after_the_drain`, the frame-work
     guarantee); the urgent chunks are remeshed synchronously when their sequence lands (all
     edited chunks in one `remesh_now`; mutation: send them async); a light-invisible edit
     (stone for dirt) remeshes once only.
  4. Adapted existing tests: `a_refused_lamps_light_goes_with_its_rollback` (settle before each
     light assert, plus the new "not yet" assert), `a_lamps_light_follows_it_on_every_client`
     and the roof test (wait on the light), `the_light_hood_reads_across_borders` (mirror
     signature), meshing tests (`remesh_now` signature).
  5. Back-pressure: with `max_backlog` 2 and a test worker that does not drain, the inbox stops
     applying world messages and acks; it resumes after a drain (mutation: ignore the backlog).
  6. Thread mode, a few real-thread tests with timeouts only as failure bounds (never as
     pacing): a sent event produces a result within `settle`; dropping the worker stops a long
     backlog without processing it (stop flag; mutation: no flag check); a worker panic (a
     `#[cfg(test)]` fault event) is detected by the drain, the session ends with the notice.
  7. Session: leave and join again in the same app (`a_client_leaves_then_joins_again_in_the_same_app`
     extended): the second session's mirror starts empty and no result of the first reaches it.
  8. Real binary (owner rule "prove it on the real binary"): `cargo xtask menu-check` and a
     `fly-bench` A/B (threaded vs inline through the debug switch, if added) on p95/p99 frame time
     and frames over 33 ms; place and break `amber_lamp` through `game/key` with screenshots.

### Gaps
- None for the API itself; the bench numbers in the PR must come from the owner's machine
  (agents do not compile here).

## 7. Where the cost goes today, what the main thread keeps

### Takeaway
All of the engine's work leaves the frame: the light part of every arrival (0.23 ms surface,
0.7 ms canopy, 3.4 ms torches, 18.8 ms lamp chunk), of every unload, of every edit (up to 0.9 ms)
and of every sky change. The main thread keeps `Arc` clones, a channel send per write and a map
update per changed chunk per result: microseconds.

### Cited Findings
- Release benches (2026-12-20/21): arrival of a surface chunk 0.23 ms, canopy 0.70-0.71 ms,
  100 torches 3.2-3.4 ms, a chunk of lamps 17.1-18.8 ms; flying arrive 2.4-2.7 µs and flying
  leave 23 µs (terrain without lamps, the common streaming path); an edit 9.5 µs in caves to
  0.9 ms in open air — [crates/game_voxel/AGENTS.md:19](crates/game_voxel/AGENTS.md),
  [reports/Performance baseline.md:21-32](reports/Performance%20baseline.md).
- The arrival budget is 2.0 ms with at least 8 arrivals per frame and at most 64 unloads per
  frame — [meshing.rs:106-110](crates/game_client/src/terrain/meshing.rs); the budget is
  measured around the whole apply loop, light included — [world_sync.rs:294-297](crates/game_client/src/net/world_sync.rs).
  So today: 8 forced lamp-chunk arrivals can cost about 8 x 18.8 ≈ 150 ms in one frame; 8 torch
  chunks about 27 ms; streaming surface chunks use most of the 2 ms budget for light
  (8 x 0.23 ≈ 1.8 ms); 64 unloads up to about 64 x 23 µs ≈ 1.5 ms.
- The baseline lists "Light arrivals with many emitters on the main thread: off the thread, or
  budgeted, if a trace shows them" as item 5 — [reports/Performance baseline.md:87](reports/Performance%20baseline.md);
  the frames at view distance 32 are CPU-bound on the main world (10-16 ms) —
  [reports/Performance baseline.md:36-44](reports/Performance%20baseline.md).

### Inferences
- **Saved per frame**: worst case (hostile or lamp-dense content) tens to 150 ms; typical surface
  streaming about 1.5-2 ms of the 2 ms arrival budget, which then admits more chunks per frame
  (the decode and insert remain); unload bursts up to about 1.5 ms; a lit edit up to 0.9 ms.
  These are arithmetic from benches, not a measured frame: the PR must measure with `fly-bench`.
- **Still on the main thread**: the decode and "same blocks" comparison (unchanged); per arrival
  two `Arc` clones and a send; per edit a send (the `Cell` is `Copy`); per result one `BTreeMap`
  insert or remove per changed chunk (up to 27 per arrival) and the requeues already done today;
  `LightHood::collect` (27 clones, unchanged); the urgent `remesh_now` of an edit's chunks when
  its light lands (mesh work, not light work, at most once per lit edit).
- **New costs elsewhere**: one more busy core while streaming (it competes with the integrated
  server's thread and the mesh pool on the same CPU, measure it); one extra chunk copy per first
  edit of a chunk on each side (section 1); for each changed chunk the mirror holds, the worker's
  next write to it copies 16-64 KiB once (copy-on-write).

### Gaps
- No trace yet says how much of today's frame is light; the numbers above are per-event bench
  medians multiplied by the pacing limits.

## 8. What moves, what stays (file-and-function summary), and the risks

### Takeaway
New: `terrain/light/engine.rs` (pure engine with replica), `terrain/light/worker.rs` (thread,
channels, inline mode), `apply_light_results`. Changed: every `LightWorld` call site becomes a
`send`, `TerrainLight` becomes the mirror plus the worker, `chunk_loaded` moves to the arrival's
result. `game_voxel` does not change. ADR 0042 amendment first.

### Cited Findings
- Call sites to change: `world_sync.rs:14-16, 264, 286, 392-394, 411-417, 451-452, 481-506,
  528-531, 649-661`; `control.rs:547, 610-631`; `chunks.rs:7, 253-292`; `meshing.rs:165, 231`;
  `terrain/light.rs:16-81`; `character/light.rs:52-77`; tests in `edits.rs:938, 993, 1037`,
  `meshing/tests.rs:663-667, 734-742` (all read above).
- No server code uses `LightWorld` (searched `crates/` for `LightWorld|TerrainLight|take_changed`:
  only `game_client` and `game_voxel`'s own benches).

### Inferences
- **Moves to the worker**: `LightWorld` itself; every `arrive`/`change`/`leave`/`set_sky`;
  `take_changed`; the "leave while the blocks are readable" ordering; `light_cell(old)` for
  edits (computed from the replica).
- **Stays on the main thread**: decoding and validating chunks, the "same blocks" test (now on
  `VoxelWorld`), `VoxelWorld` writes, acks, predictions and rollback logic, `remesh_now` of the
  edit's chunks, the mesh queue, the mirror, character tags, the held light (unrelated to the
  engine).
- **Docs to update with the change**: ADR 0042 amendment ("Who runs it"), `crates/game_client/AGENTS.md`
  Terrain light rule (leave-before-remove moves to the worker; `chunk_loaded` called on the
  arrival's light result; the backlog bound; inline mode for tests), `crates/game_voxel/AGENTS.md`
  "Known limit" sentence, `docs/GLOSSARY.md` (light worker, mirror), `docs/ROADMAP.md` B4 row,
  `cargo xtask codemap`, the new `light` section of `client.ron` (`max_backlog`, `max_batch_ms`)
  with `cargo xtask config-template`.
- **Risks**:
  1. *Dark first meshes* if `chunk_loaded` stays on block insert: the neighbour's light would be
     read as "not held, dark" — fixed by moving it to the arrival result.
  2. *Lost or duplicated events*: any write path that forgets to send (a future world write)
     desynchronises light silently. Mitigation: make `Arrivals` and `predict_edit` write through
     one helper that writes `VoxelWorld` and sends together; a debug-only consistency check in
     inline tests (replica == `VoxelWorld` after each drain).
  3. *Backlog growth* under a hostile or lamp-heavy stream: bounded by the inbox gate; without
     it, memory and edit latency grow without bound.
  4. *Copy-on-write churn* if the worker sends chunks the mirror holds and then writes them every
     batch (a lamp flickering by edits): each write copies 16-64 KiB on the worker; acceptable
     off-frame, but measure.
  5. *CPU contention*: one more busy thread beside the integrated server and the mesh pool; the
     frame may not improve on a 4-core machine if the pool shrinks; measure with `fly-bench`.
  6. *Visible lag*: an edit's own light one frame late (accepted by the owner); under a backlog,
     more (bounded by `max_backlog`).
  7. *Panic handling* ends the session: correct but harsh; the alternative (restart) needs the
     sky masks kept on the main side.
  8. *Thread lifetime*: a worker left processing after session end (no stop flag) wastes CPU into
     the next session; the stop flag test guards it.

### Gaps
- Whether to coalesce several results into one per frame on the main side (fewer requeues) or to
  let edits overtake arrivals: decide after the first `fly-bench` measurement, not before.
