# Support check catch-up (audit V4-2): how the code works today, design options, costs and pitfalls

Scope: read-only study of branch `voxel/foundation` (HEAD `4c1c0eb`). Nothing compiled or run.
Paths are relative to the repository root; line numbers are those of the files read on 2026-12-19.
"Source" links point at files in the repository, not web pages.

## 1. How support checks work today, and exactly which situations lose a check

### Takeaway
A support check is event-driven: every applied change queues the face neighbours whose needed face touches it, the
direct ones are judged at the end of the frame, and the cascade goes through an in-memory FIFO under a per-tick
budget. A check is never repeated, so a block stays floating whenever its one check is skipped: the needed
neighbour is unknown, the cell's own chunk is unloaded, the queue is full, the modified-chunk cap is reached, the
saves halt, or the process stops or crashes. Queued cells whose chunk unloads are dropped silently, without a
counter.

### Cited Findings
- The rule: `unsupported(world, registry, pos)` reads the **first part** only (`world.block(pos)`), takes
  `registry.required_support(block)`, and breaks only when the cell across the needed face is in the world **and**
  loaded **and** `!stands_on_cell(block, neighbour)`. An unloaded or out-of-world neighbour returns `false` ("never a
  reason to break"). — [crates/game_server/src/edit/updates.rs:114-130](crates/game_server/src/edit/updates.rs)
- `dependents(world, registry, pos)`: for each of the six faces, the neighbour cell whose block needs a support on
  the face looking back at `pos` (`need.face == face.opposite()`); it reads `world.block(cell)?`, so a dependent in
  an **unloaded** chunk is never found. — [crates/game_server/src/edit/updates.rs:98-112](crates/game_server/src/edit/updates.rs)
- `BlockUpdates`: `VecDeque<BlockPos>` plus a `BTreeSet` to keep each cell once; counters `broken`, `dropped`,
  `capped`. `MAX_QUEUED_BLOCK_UPDATES` = 65,536: past it `push` drops the cell, counts it and warns once. Defaults:
  `DEFAULT_BLOCK_UPDATES_PER_TICK` = 256, ceiling `MAX_BLOCK_UPDATES_PER_TICK` = 4,096. — [crates/game_server/src/edit/updates.rs:28-96](crates/game_server/src/edit/updates.rs)
- `FrameEdits::settle`: (1) collects `direct` = the `dependents` of every record of the frame (a `BTreeSet`, so
  ascending `BlockPos`), judged on the frame's final world whatever the budget (audit D03); (2) when `not_saving`,
  pushes the dependents of the records into the queue and returns (nothing is judged); (3) then at most `budget`
  cells popped from the queue. — [crates/game_server/src/edit.rs:503-548](crates/game_server/src/edit.rs)
- `break_if_unsupported`: returns if not `unsupported`; refuses (counts `capped`, cell dropped, not re-queued) a break
  that would modify a new chunk past `caps.global`; refuses if the chunk has no cached message; else
  `world.set_block(pos, AIR)` (the whole cell, second part included), `residency.mark_modified_by(chunk, None)`,
  `self.record(...)` (revision bump, journal record, later `BlockChanged`) and `updates.changed(...)` queues its
  dependents. — [crates/game_server/src/edit.rs:550-594](crates/game_server/src/edit.rs)
- `settle` is called once per tick from `handle_intents` after every client intent, with
  `world_limits.block_updates_per_tick()`, then `encode` and `journal`; `FrameEdits::new(!saves.accepts_edits())`
  makes `not_saving` true while saves are halted **or** a batch is carried by a full writer queue. — [crates/game_server/src/intents.rs:77](crates/game_server/src/intents.rs), [crates/game_server/src/intents.rs:164-177](crates/game_server/src/intents.rs), [crates/game_server/src/world/save.rs:118-122](crates/game_server/src/world/save.rs)
- The module doc already lists the losses: a cell whose chunk, or the cell it stands on, is not loaded at the check,
  a full queue, a break past `max_modified_chunks`, or the queue itself at a stop or a crash; catching those up on
  chunk load (spawn area included) is "a later step (ADR 0029)". — [crates/game_server/src/edit/updates.rs:15-20](crates/game_server/src/edit/updates.rs), [crates/game_server/AGENTS.md:56](crates/game_server/AGENTS.md)
- Unloading removes the chunk from `VoxelWorld` and `ChunkMessages` and never looks at `BlockUpdates`; a queued cell of
  that chunk is later popped, `world.block(pos)` is `None`, `unsupported` returns `false`, and the cell disappears
  without any counter. — [crates/game_server/src/world/unload.rs:224-264](crates/game_server/src/world/unload.rs), [crates/game_server/src/edit/updates.rs:118-121](crates/game_server/src/edit/updates.rs)
- An unload needs `chunk_unload_delay_ticks` of idleness (default `30 * TICK_HZ`) and everything on disk
  (`may_unload`: not unconfirmed; a modified chunk also needs a checkpoint and no halt). — [crates/game_server/src/world/unload.rs:49](crates/game_server/src/world/unload.rs), [crates/game_server/src/world/unload.rs:195-217](crates/game_server/src/world/unload.rs)
- While stopping, `handle_intents` does not run (`run_if(shutdown::running)`), and `FinalSave` saves journal rows and
  checkpoints only: the queue is never saved. — [crates/game_server/AGENTS.md:79](crates/game_server/AGENTS.md)
- Placement already refuses a support-needing state whose needed neighbour is not loaded
  (`loaded_block(world, across)?` then `EditError::NotLoaded`), so a player never places a block against an unknown
  support. — [crates/game_sim/src/edit/resolve.rs:127-131](crates/game_sim/src/edit/resolve.rs)
- The roadmap and the audit tables record the same gap: B1's leftover "catch-up of unsupported blocks whose check was
  lost", F03-B "Planned with the catch-up on load: a stop between cause and consequence", V4-2 "index per chunk,
  cursor under budget, the same blocks standing after a restart with budgets 1, 8, 64". — [docs/ROADMAP.md:92](docs/ROADMAP.md), [docs/ROADMAP.md:162](docs/ROADMAP.md), [docs/ROADMAP.md:186](docs/ROADMAP.md)

### Inferences
- Full list of the ways a check is lost today:
  1. **Unknown dependent at the cause**: a support broken in chunk X while the dependent's chunk Y is unloaded.
     `dependents` cannot see it, so nothing is queued. This includes a chunk Y generated **for the first time** next to
     an X that was edited and saved earlier (the generator is pure per column, so a fresh flower can stand over a
     cell a player emptied).
  2. **Unknown support at the check**: a queued cascade cell whose needed neighbour's chunk unloaded before the check.
     `unsupported` returns false and the cell leaves the queue.
  3. **Own chunk unloaded while queued**: dropped silently (no counter).
  4. **Full queue**: dropped, counted in `dropped`, one `warn`.
  5. **Modified-chunk cap**: dropped, counted in `capped`. The chunk is by definition unmodified, so it may later unload
     and come back unchanged.
  6. **Stop or crash**: the whole queue is lost. The journal and checkpoints are a consistent per-tick prefix (ADR
     0024), so the saved world can hold blocks whose cascade was still queued.
  7. **Saves halted**: the queue waits forever, and the run never saves again.
  8. **Content changes outside the tick**: ADR 0037's `apply_removal` turns removed blocks to air at start-up (before
     the app runs, through checkpoints). A support-needing block standing on a removed block loses its support and
     nothing judges it. A pack update that changes a support rule (for example stairs gaining `corners`, which narrows
     their offered support, ADR 0034 line 162) also leaves blocks that "fall at their support's next change". This is
     inferred: nothing in `missing_content.rs` or ADR 0037 mentions supports (grep found nothing).
- Outside the support predicate the breaking rule is **monotone**: a break only turns a cell to air, and air offers
  no support. The support a cell offers depends only on that cell. Corners and connected blocks narrow it to what
  every variant shares (ADR 0034 line 162; `game_content` AGENTS "a connected state offers on each face what every
  variant offers"). So, with no concurrent player edit and no cap reached, the set of blocks that end up broken is
  one fixpoint, whatever the order and the budget. This is what makes the audit's "same final state with budgets 1,
  8, 64" achievable. See section 5.

### Gaps
- `BlockUpdates`' counters (`broken`, `dropped`, `capped`) appear in no metrics file (grep of `src/metrics*` found
  none), so a lost check is visible only through its one `warn`. Whether that is deliberate could not be determined.
- How often case 3 or 2 happens in practice was not measured. It needs a backlog that lasts as long as the unload delay.

## 2. Chunk acquisition: where a per-chunk index can be built, and what it costs

### Takeaway
Every chunk except the spawn area enters the world through one acquire task on the server's generation pool
(load, else generate), then through one integration point in the tick (`collect_generated` → `integrate`). The
spawn area goes through `ServerWorld::build` at start-up, where blocking work is allowed. Both places already hold
the chunk's storage and, in production, the world's `Arc<BlockRegistry>`. A support scan can therefore run off the
tick, inside the task, filtered by the palette first. Whether its acquire-time cost is acceptable has to be measured,
as the audit asks.

### Cited Findings
- `acquire(pos, loads, generator, saved)` runs on the generation pool, awaits `ChunkLoads::load`, then `finish`:
  `Next::Generate` → `generate`, `Next::Decode` → `restore`. — [crates/game_server/src/world/acquire.rs:146-203](crates/game_server/src/world/acquire.rs)
- `restore` already scans the palette (`unknown_block`: palette, else 32,768 reads for a direct chunk) and, only when
  a second layer exists, every cell (`is_normal_cell`), "off the tick". — [crates/game_server/src/world/acquire.rs:205-250](crates/game_server/src/world/acquire.rs), [crates/game_server/src/world/acquire.rs:295-304](crates/game_server/src/world/acquire.rs)
- `replay` (shared with ADR 0037's removal) decodes the checkpoint and its second layer, replays the journal rows on
  both layers, compacts them, and drops a second layer that is all air. — [crates/game_server/src/world/acquire.rs:259-293](crates/game_server/src/world/acquire.rs)
- `SavedBlocks::Of(Arc<BlockRegistry>)` is the world's registry, shared with the tasks; it is `Any` in tests (no
  registry). `AcquireSources::saved()` hands it to each task. — [crates/game_server/src/world/acquire.rs:73-95](crates/game_server/src/world/acquire.rs), [crates/game_server/src/world/generation.rs:425-450](crates/game_server/src/world/generation.rs)
- `collect_generated` (Update, after `stop_server`, **before** `handle_intents` and `stream_chunks`; `run_if(running)`)
  takes at most `generation_results_per_tick` results (default 128, ceiling 1,024), refuses a result for a chunk
  already loaded, then `integrate` inserts `ChunkMessages` and `VoxelWorld` together.
  `Generated` → `mark_explored`, `Loaded` → `mark_on_disk`. — [crates/game_server/src/world/generation.rs:403-421](crates/game_server/src/world/generation.rs), [crates/game_server/src/world/generation.rs:540-683](crates/game_server/src/world/generation.rs), [crates/game_server/src/world/generation.rs:79-81](crates/game_server/src/world/generation.rs)
- The spawn area: `ServerWorld::build` calls `acquire_blocking` for each chunk of the cylinder, synchronously, before
  the app runs; `insert_into` inserts `VoxelWorld`, `ChunkMessages`, the pinned residency, and marks
  `on_disk`/`explored`. `ServerWorld::new` (tests) uses `SavedBlocks::Any`. — [crates/game_server/src/world/spawn.rs:88-183](crates/game_server/src/world/spawn.rs)
- `ChunkStorage::palette()`: `Some` for `Uniform` (1 entry) and `Paletted` (≤ 256 entries, possibly unused ones
  included: "at least as strict as checking every voxel"), `None` for `Direct` (32,768 reads). — [crates/game_voxel/src/chunk/storage.rs:29-70](crates/game_voxel/src/chunk/storage.rs)
- A ready-made palette-first filter exists: `ChunkStorage::may_hold(matches)`, used by ADR 0037's `remove_blocks`
  to skip chunks without a removed id. — [crates/game_voxel/src/chunk/removal.rs:30-36](crates/game_voxel/src/chunk/removal.rs), [crates/game_voxel/src/chunk/removal.rs:44-52](crates/game_voxel/src/chunk/removal.rs)
- `VoxelWorld::shared_chunk(pos)` hands an `Arc<ChunkStorage>` snapshot for a reference count (copy-on-write on a
  later edit), the documented way to give a chunk to off-thread work. — [crates/game_sim/src/world.rs:116-121](crates/game_sim/src/world.rs)
- A slab may not `requires_support` (content error), and a mixed cell holds only slab halves, so a second layer
  never holds a support-needing block. Only the **first** layer needs scanning for dependents. The second layer
  matters only when a candidate's supporter is read (`stands_on_cell` reads both parts). — [crates/game_content/src/blocks/components.rs:520-530](crates/game_content/src/blocks/components.rs), [crates/game_voxel/src/cell.rs:205-223](crates/game_voxel/src/cell.rs)

### Inferences
- **Where**: add a scan step in `acquire::finish` after `generate`/`restore`, carried on `Acquired::Generated` and
  `Acquired::Loaded` as a small `SupportScan`. The same function runs in `ServerWorld::build` for the spawn area
  (blocking is fine there). The integration step (`collect_generated`) hands the scan to a catch-up resource.
- **What the scan can decide off the tick**: for each support-needing cell, either (a) its needed cell lies **inside
  the same chunk**, so the task can judge it completely against the chunk's own two layers. A chunk is never changed
  between task completion and integration: `collect_generated` never replaces a loaded chunk, and the task's storage
  is exactly what is inserted. So the task can return only the interior cells that are **already unsupported**,
  usually none. Or (b) its needed cell lies in a face neighbour chunk, so it goes in a per-face border list (local
  indices, `u16`) that the tick judges against the live neighbour.
- **Cost model** (not measured):
  - Palette filter: one table lookup per palette entry (≤ 256). Most chunks (air, stone, underground) hold no
    support-needing id and stop there.
  - A paletted chunk with a support-needing id: 32,768 bit-unpacked index reads plus a `bool` per palette slot.
    Restricting the scan to the palette indices that need support turns it into an integer compare per cell.
  - A direct chunk: 32,768 `u16` reads plus a table lookup each.
  - Interior judgement: one or two extra reads per candidate, plus the second layer when it exists.
  - All of it runs on the generation pool, never on the tick. The tick's share is O(border candidates of the
    integrated chunk + pending border lists of its up to six loaded neighbours).
  - Tools to measure acquire time with and without the scan, as the audit demands: the `fill_radius_32` measurement
    (`#[ignore]`, release, `src/world/tests/fill.rs`) and the `acquire_updates`/`lookup_waits` histograms already in
    `ChunkGeneration` ([crates/game_server/AGENTS.md:57](crates/game_server/AGENTS.md)).
- G4 (plants as blocks, `requires_support`) will make surface chunks dense in support-needing cells, often thousands
  per surface chunk. So the "usually empty" interior list matters more than the raw candidate count: never bring every
  candidate to the tick, only the cells already unsupported and the border ones.
- The audit's own wording ("pendant une passe de décodage") would fold the scan into `restore`'s loops. `restore`
  scans every cell only when a second layer exists, so in most cases the support scan is a separate pass anyway.

### Gaps
- No measurement of the scan's cost exists. The real per-chunk density of support-needing blocks after G4 is unknown.
- Whether the generator (G4) will itself produce support-needing blocks across chunk borders (a plant at local
  y = 0 over the chunk below) is not decided in the code read.

## 3. How the code knows which block types need support (a per-id filter)

### Takeaway
`BlockRegistry::required_support(id)` is a per-id lookup through the shape-set index (`shape_set_of[id]` → set →
`needs` byte → `Need`). It is cheap but not a bitset. A per-id `Option<Need>` table, or a bitset of "needs
support", built once per registry would make the palette filter trivial. It can live in `game_voxel` or as a server
resource shared with the tasks by `Arc`.

### Cited Findings
- `required_support(id)` = `self.shape_tables.need(self.shape_set(id)?)`, and `shape_set(id)` is
  `shape_set_of.get(id)` then `sets().get(set)`. `None` "for most blocks, an untyped or unknown id". — [crates/game_voxel/src/registry.rs:595-600](crates/game_voxel/src/registry.rs), [crates/game_voxel/src/registry.rs:655-659](crates/game_voxel/src/registry.rs)
- `ShapeTables::need(set)`: the face from `set.needs - 1` (0 = no need), the area from `needs_area`. — [crates/game_voxel/src/registry/shapes.rs:158-165](crates/game_voxel/src/registry/shapes.rs)
- `stands_on(id, neighbour)`: the neighbour's `support_offered` on the touching face `covers` the need, **and**
  `may_stand_on` (the type's `on:` list; a placeholder or unknown id counts as named). `stands_on_cell` combines a
  mixed cell's parts. — [crates/game_voxel/src/registry.rs:602-628](crates/game_voxel/src/registry.rs), [crates/game_voxel/src/cell.rs:205-223](crates/game_voxel/src/cell.rs)
- The need is per **state**, turned with it (`StateShapes::needs`, a `Need { face, area }` in world axes), so two
  states of one type can need different faces. — [crates/game_voxel/src/shape.rs:385-404](crates/game_voxel/src/shape.rs)
- A placeholder keeps its flags' shape set, so it needs nothing; removing a pack never makes its blocks fall
  (test `a_missing_packs_block_still_holds_what_stands_on_it`). — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) ("a placeholder keeps its flags'"), [crates/game_server/src/edit/updates/tests.rs:456-476](crates/game_server/src/edit/updates/tests.rs)

### Inferences
- The table must be keyed by id, not by type, because the need's **face** varies per state: a border scan needs the
  face to decide which neighbour chunk a cell depends on.
- Cheapest form for the scan: `needs: Vec<u8>` (0 = none, 1 to 6 = face + 1, the same encoding as
  `ShapeSet::needs`), built once from the registry (≤ 65,536 ids, 64 KiB at most). A world's registry never changes
  during a run, so building it in `insert_world_registry` beside `WorldBlocks` and sharing it by `Arc` with the tasks
  is safe.
- Tests run with `SavedBlocks::Any` (no registry). The scan therefore needs its own registry handle (for example
  `Option<Arc<…>>`) rather than reusing `SavedBlocks`, or the tests that build `ServerWorld::new` would scan nothing.

### Gaps
- Whether the owner prefers the table in `game_voxel` (`BlockRegistry` method, snapshot-independent) or in
  `game_server` was not determined. It is not part of the hash or the snapshot either way: it is derived.

## 4. Border completion: which cells become judgeable when a chunk loads, and doing it deterministically

### Takeaway
A needed support is always across one of six faces, so a cell's support lies in a face-adjacent cell, and a chunk's
dependence on other chunks crosses only its six faces, never edges or corners. When chunk X is integrated, three
sets become judgeable: X's interior cells, X's border cells facing a loaded neighbour, and each loaded neighbour's
border cells facing X that were left pending. Keeping a pending list per (chunk, face) in `BTreeMap`s and walking
the faces in `Face::ALL` order gives a deterministic, event-driven "both sides" rule.

### Cited Findings
- `Need.face` is one `Face`; `stands_on` reads exactly the cell `need.face.neighbor(pos)`. — [crates/game_voxel/src/shape.rs:396-404](crates/game_voxel/src/shape.rs), [crates/game_server/src/edit/updates.rs:125-129](crates/game_server/src/edit/updates.rs)
- Side, above and below needs all exist: `requires_support(side: below | behind | above)` (flower, wall-mounted
  sconce, hanging lantern), so every face can cross a chunk border. — [crates/game_content/AGENTS.md](crates/game_content/AGENTS.md) (Support and connections), [crates/game_server/src/edit/updates/tests.rs:12-46](crates/game_server/src/edit/updates/tests.rs)
- Chunk helpers: `ChunkPos::adjacent(face)` and `neighbourhood()`; the crate rules forbid hand-written chunk offsets.
  — [crates/game_voxel/src/spatial/coords.rs:123-140](crates/game_voxel/src/spatial/coords.rs), [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) (Coordinates)
- `VoxelWorld` keeps chunks in a `BTreeMap` "for deterministic iteration order (INV-05)". The server's sweeps use
  `round_robin` over sorted keys with a cursor. — [crates/game_sim/src/world.rs:17-36](crates/game_sim/src/world.rs), [crates/game_server/src/world.rs:212-220](crates/game_server/src/world.rs)
- Out-of-world neighbours never break anything (`across.is_in_world()`), and a chunk the server will never have
  (`ChunkGeneration::missing`: quarantined, failed) stays unknown for the run. — [crates/game_server/src/edit/updates.rs:125-129](crates/game_server/src/edit/updates.rs), [crates/game_server/src/world/generation.rs:281](crates/game_server/src/world/generation.rs)
- The audit's minimal solution: index at acquire; re-evaluate cells whose neighbour is known; when a border becomes
  complete, process both sides, start-up included; keep a cursor when the budget runs out; mark a zone to resume when
  an insertion is lost while it stays loaded; rebuild at the next load, which also covers a stop without a written
  marker; go through the normal break path. It warns that a border-only resume misses a cascade interrupted inside a
  chunk. — [docs/MOSSHOLM_V4/V4_SEULE.md:97-105](docs/MOSSHOLM_V4/V4_SEULE.md)

### Inferences
- **Rule at integration of X** (in `collect_generated`, deterministic because it runs per integrated chunk in the
  order `done` is processed):
  1. Interior: the task's list of already unsupported interior cells → catch-up candidates.
  2. For each `face` in `Face::ALL`, with `Y = X.adjacent(face)`:
     - Y loaded: X's border list for `face` → candidates, and Y's pending list for `face.opposite()` → candidates
       (removed from pending).
     - Y not loaded but in the world and not `missing`: X's list for `face` → pending `(X, face)`.
     - Y outside the world: drop the list. Such cells can never be judged, and pending them would keep entries forever.
- **The "unknown support at the check" loss (case 2) must feed the same structure**: `unsupported` becomes a
  three-way answer (`Supported`, `Unsupported`, `Unknown(face)`), and a check that meets an unknown neighbour parks
  the cell in pending `(chunk, face)` instead of forgetting it.
- **Unload hygiene**: when X unloads, drop X's pending entries (at most six lookups) and X's candidates; X's next load
  rebuilds them from disk. Neighbours' pending entries toward X stay. They become judgeable again when X loads.
- **Why border lists need no update for later placements**: a support-needing block can only be placed when its
  needed cell is loaded (resolve.rs 127-131) and is judged at once. An unloaded chunk cannot change. A crash loses
  ticks for both sides consistently (one transaction per tick). So the border lists computed at acquire, plus the
  "unknown at the check" parking, cover every route found. This argument is inferred, not tested: a stale entry is
  harmless anyway, because each candidate is judged on the current cell.
- Determinism: the outcome per candidate does not depend on order (section 5). The order of breaks still has to be
  reproducible for the revision and journal sequences. Use `BTreeMap<ChunkPos, …>` and `BTreeMap<(ChunkPos, Face),
  Vec<u16>>`, sorted local indices, `Face::ALL` order, and never `HashMap` iteration. The order in which acquire tasks
  finish is not deterministic (thread timing), so the tick on which a chunk integrates can vary between runs. Only the
  final state is order-independent.
- **Start-up spawn area**: every spawn chunk is integrated at once in `ServerWorld::insert_into`. Its inner borders are
  all complete, and its outer faces go pending until the streamed neighbours load. A break must go through the
  tick's `FrameEdits` (journal, revision), so the start-up can only seed the candidates. The first ticks process them
  under budget, possibly while a player already sees the spawn chunks. Their later breaks reach the player as
  `BlockChanged`.

### Gaps
- Whether a chunk at the world's top or bottom bound (`is_in_world` on `ChunkPos`) can hold a support-needing border
  cell facing out of the world was not checked in detail. The rule above drops such lists.

## 5. Budget, cursor, starvation, and determinism across budgets 1, 8 and 64

### Takeaway
Keep the three priorities explicit. The direct consequences of the frame stay unbudgeted (owner's D03 decision). The
cascade queue keeps `block_updates_per_tick`. Catch-up gets its own budget and cursor, so a burst of loads never
delays a player's cascade and a long cascade never stops catch-up. Each candidate is judged on the current world
when checked, and breaking is monotone, so the final state after every queue drains is the same for any budget and
any load order, provided the modified-chunk cap is not hit and no player edits in between.

### Cited Findings
- The direct set is judged "whatever the budget", "bounded by the rate-limited edits". `budget` bounds only the
  queue loop. The audit notes that 256 therefore does not bound the frame's total work, and asks to keep the
  priority of direct consequences and measure their cost separately. — [crates/game_server/src/edit.rs:503-548](crates/game_server/src/edit.rs), [docs/MOSSHOLM_V4/V4_SEULE.md:101](docs/MOSSHOLM_V4/V4_SEULE.md)
- Existing budget tests: `digging_out_a_support_breaks_the_column_it_held` (budgets 16, 1, 0) and
  `a_direct_consequence_is_judged_at_the_end_of_its_frame_whatever_the_load`. — [crates/game_server/src/edit/updates/tests.rs:225-293](crates/game_server/src/edit/updates/tests.rs)
- A queued cell replaced before its check is judged as its new block (`a_block_replaced_before_its_check_is_judged_as_itself`),
  i.e. no occupant token is needed while every delayed check reads current validity (roadmap D03 row). — [crates/game_server/src/edit/updates/tests.rs:437-454](crates/game_server/src/edit/updates/tests.rs), [docs/ROADMAP.md:114](docs/ROADMAP.md)
- INV-30: "block updates come from events through a bounded queue with a per-tick budget… Bookkeeping sweeps stay
  bounded per tick"; confirmation includes "catch-up equivalence proptests per process (one evaluation after N
  ticks equals N steps)". — [docs/INVARIANTS.md:38](docs/INVARIANTS.md)
- ADR 0029 rule 2: a catch-up's own cost is bounded (capped steps). Rule 3: block updates are triggered by events,
  never by polling. — [docs/adr/0029-realistic-survival-sandbox-on-large-servers.md:46-50](docs/adr/0029-realistic-survival-sandbox-on-large-servers.md)
- A new tunable must be a validated setting: one row of `server_settings!` with a range and a code ceiling (INV-22).
  `block_updates_per_tick` is such a row. — [crates/game_server/AGENTS.md:5](crates/game_server/AGENTS.md), [crates/game_server/src/config/settings.rs:623](crates/game_server/src/config/settings.rs), [crates/game_server/src/world/limits.rs:64-65](crates/game_server/src/world/limits.rs)

### Inferences
- **Recommended order inside `settle`**: direct (unbudgeted) → queue (`block_updates_per_tick`) → catch-up candidates
  (`support_catch_up_per_tick`, new setting, ceiling like `MAX_BLOCK_UPDATES_PER_TICK`). A catch-up break calls
  `updates.changed`, so its own cascade joins the normal queue.
- **Cursor**: candidates in `BTreeMap<ChunkPos, Vec<u16>>`, walked chunk by chunk from a cursor (the existing
  `round_robin` helper), each judged when checked. Leftovers stay for the next tick. The structure must not be bounded
  by "drop when full" the way the queue is: its size is bounded by the loaded chunks' border and interior candidates,
  and an unload drops a chunk's entries.
- **Starvation**: with separate budgets neither the cascade nor catch-up can starve the other. A shared FIFO (pushing
  catch-up cells into `BlockUpdates`) would put a G4 meadow load (thousands of cells) ahead of a player's cascade and
  could reach `MAX_QUEUED_BLOCK_UPDATES`, where cells are dropped, which is the loss being fixed.
- **Why the final state does not depend on the budget**:
  - A break only writes air.
  - Air offers no support, and a cell's offered support depends on that cell alone (corners and connected variants
    are narrowed to what every variant shares, ADR 0034 line 162).
  - `stands_on` reads only the needed cell.
  - So "unsupported" never turns back to "supported" without a player edit, and the set of blocks broken once all
    queues drain is the closure from the initially unsupported cells, the same whatever the order. Revisions per
    chunk equal the number of real breaks in it, the same in every order.
  - Exceptions to state in the test and the ADR: the modified-chunk cap (which chunk takes the last place depends on
    order), interleaved player edits (they change the input), and any future non-monotone rule (falling blocks that
    land somewhere, or a mod's rule reading two neighbours).
- **"Zero periodic visits once stable"**: every catch-up visit is triggered by an integration, by an "unknown at the
  check" parking, or by a lost insertion. Count checks (a `catch_up_checks` counter) and assert that it stays flat over
  idle ticks.
- **Lost insertions while loaded** (full queue, cap): mark the chunk (a `BTreeSet<ChunkPos>` of chunks to rescan).
  Rescan it off the tick with a `shared_chunk` snapshot on the generation pool, the same scan as at acquire. Retry the
  cap case when the modified count drops (the unload sweep already rearms the full alert, `rearm_full_alert`,
  unload.rs:266). Otherwise the chunk, unmodified by definition, unloads and the next load catches it.

### Gaps
- The cost of the direct set per frame is not measured separately today (the audit asks for it).
- A good default for a catch-up budget has no measurement behind it. The load-test tooling (ADR 0030) would be the
  place to measure it.

## 6. Interaction with saves, caps and the client

### Takeaway
A catch-up break must be exactly a block-update break: chunk marked modified, revision bumped, journal row,
`BlockChanged`, cascade queued, cap respected, nothing while `!accepts_edits()`. The existing `break_if_unsupported`
already does all of that, so catch-up should call it rather than duplicate it. Unconfirmed chunks may be edited (only
loads and unloads wait for confirmation). The client predicts nothing here; it only receives the changes.

### Cited Findings
- Breaks go through `FrameEdits::record` (revision bump through `ChunkMessages::bump_revision`), `touched` (one
  re-encode per chunk in `encode`), then `journal` → `ChunkSaves::record`. The first edit of a chunk with nothing on
  disk, or one reaching `chunk_checkpoint_edits`, makes a checkpoint due in the same tick. — [crates/game_server/src/edit.rs:478-501](crates/game_server/src/edit.rs), [crates/game_server/src/edit.rs:596-619](crates/game_server/src/edit.rs), [crates/game_server/src/world/save.rs:305-345](crates/game_server/src/world/save.rs)
- `accepts_edits()` = `!halted && carry.is_none()`. A halt is for the run, and edits are then refused for good. — [crates/game_server/src/world/save.rs:118-127](crates/game_server/src/world/save.rs), [crates/game_server/src/world/save.rs:509-517](crates/game_server/src/world/save.rs)
- A generated chunk integrates as `explored`, and its first edit makes its checkpoint due (`!on_disk`). A loaded one
  integrates `on_disk` with its journal row count. — [crates/game_server/src/world/generation.rs:616-640](crates/game_server/src/world/generation.rs), [crates/game_server/src/world/save.rs:222-240](crates/game_server/src/world/save.rs)
- Unconfirmed chunks are never unloaded nor loaded back. Edits on them are allowed: the unconfirmed map only gates
  `may_unload` and `spawn_generation`. — [crates/game_server/AGENTS.md:58](crates/game_server/AGENTS.md), [crates/game_server/src/world/unload.rs:201-217](crates/game_server/src/world/unload.rs)
- Breaks count toward no player's quota (`mark_modified_by(chunk, None)`), but toward the global cap. — [crates/game_server/src/edit.rs:570-591](crates/game_server/src/edit.rs)
- Schedule: `collect_generated` → `advance_joins` → `handle_intents` (settle, encode, journal, `BlockChanged`) →
  `stream_chunks`. A chunk caught up in the tick it integrates is therefore streamed at its post-break revision. — [crates/game_server/AGENTS.md:81](crates/game_server/AGENTS.md)
- `BlockChanged` goes only to streams that hold the chunk (`changes_for`). A queued chunk "goes out later at its latest
  revision". — [crates/game_server/src/edit.rs:632-643](crates/game_server/src/edit.rs)
- The client never judges supports: no `unsupported`, `required_support` or `stands_on` call in `crates/game_client/src`
  (grep). Prediction runs only `try_edit` (placement's `stands_on`). — [crates/game_sim/AGENTS.md](crates/game_sim/AGENTS.md) (Block edits)

### Inferences
- Catch-up while `!accepts_edits()`: keep candidates (as the queue does). When halted, nothing will ever be saved, so
  candidates can be dropped. The next run rebuilds them.
- While `Stopping`, nothing runs (`handle_intents` gated). Candidates are lost at a stop, and that is by design: the
  next load rebuilds them.
- Items (I1): once a break yields a drop, a catch-up break becomes an item operation journaled in the same transaction
  (ADR 0024 INV-24). Reusing `break_if_unsupported` keeps one place to add that.

### Gaps
- Whether catch-up breaks should be distinguishable in the journal or logs (an "update" origin) was not determined.
  The journal row has no origin field today (`EditRecord`: pos, revision, block, second).

## 7. Persisting the pending queue versus rebuilding it at load

### Takeaway
Rebuilding at load is necessary in any case, because persistence cannot recover checks that were never queued (an
unknown dependent at the cause, a fresh generation next to an edited chunk, a content removal at start-up). Since
breaking is monotone, rebuilding is also sufficient to reach the same final state. Persisting the queue would add a
migration, a table written every tick, and kill-test cases, for no added correctness. It would only preserve the
intermediate order.

### Cited Findings
- ADR 0024: one ordered journal per tick by one writer, the database always "a consistent prefix of server history".
  Chunk blobs are checkpoints, and journal rows are ordered by autoincrement, never by tick. — [docs/adr/0024-inventory-persistence-ordered-journal.md:24-36](docs/adr/0024-inventory-persistence-ordered-journal.md), [docs/adr/0024-inventory-persistence-ordered-journal.md:75-82](docs/adr/0024-inventory-persistence-ordered-journal.md)
- `game_persistence`: every write is a `BEGIN IMMEDIATE` transaction through `Request::CommitTick(TickBatch)` (new
  players, joins, journal rows, checkpoints, player saves, permissions, in that order). A committed migration is never
  modified; every migration's `down` is tested; a new step of a commit that a crash could split gets its own kill
  point and a case in `tests/kill.rs`. — [crates/game_persistence/AGENTS.md:9-24](crates/game_persistence/AGENTS.md)
- Current migrations (7 pairs, the latest `20261218120000_mixed_cells`). — `crates/game_persistence/migrations/` (directory listing)
- The audit itself prefers rebuilding: "Reconstruire cet index au prochain chargement couvre aussi un arrêt sans
  marqueur écrit". — [docs/MOSSHOLM_V4/V4_SEULE.md:103](docs/MOSSHOLM_V4/V4_SEULE.md)

### Inferences
- **Persisting, costs**:
  - a `block_updates` table (cell, order) added to `TickBatch`, inserted and deleted every tick a cascade runs;
  - an ordering rule between those rows and a chunk's unload or quarantine (a row for a cell in a chunk that is
    never loaded again this run stays until it is);
  - a migration with a tested `down`;
  - kill points in `tests/kill.rs`;
  - loading it at start-up for chunks not loaded yet, which needs the same "neighbour unknown" handling anyway.
- **Persisting, benefits**: the exact resume order. It is not needed for the acceptance ("compare once the queues are
  drained").
- **Rebuild, costs**: the acquire-time scan (section 2) and the integration-time border bookkeeping (section 4). The
  crash consistency comes free: the scan reads exactly the committed prefix that was loaded.
- One subtle point for rebuilding: the scan must run on the **replayed** chunk (checkpoint plus journal), never on
  the checkpoint alone, since the journal holds the breaks that already happened. `restore` gives exactly that.

### Gaps
- Nothing in the ADRs or invariants forbids a new per-tick table; the decision is a design one for the owner.

## 8. Existing tests to extend, and making F03-B an executable headless test

### Takeaway
`edit/updates/tests.rs` already has a pure harness (`Scene`: two chunks stacked at y = 31/32, `frame(edits,
budget)`, the real `FrameEdits`) that can be extended into the F03-B acceptance without an app or a database. A
second, slower variant in `world/tests/` or `tests/connection.rs` can prove the restart path on a real file.

### Cited Findings
- `Scene` holds a `VoxelWorld` with `CHUNK` (0,0,0) and `ABOVE` (0,1,0), cached messages, residency, `BlockUpdates`;
  `frame()` runs `request` for each edit, then `settle(budget)` and `encode`, and returns the records. Test registry:
  flower (`below`), lantern (`half`, `below`), sconce (`behind`, area), two slabs, stairs, stone. — [crates/game_server/src/edit/updates/tests.rs:1-58](crates/game_server/src/edit/updates/tests.rs), [crates/game_server/src/edit/updates/tests.rs:112-210](crates/game_server/src/edit/updates/tests.rs)
- Border test F03-A: `a_support_across_a_chunk_border_holds_and_drops_its_block`. Others: saves off, the cap, a
  replaced block, a missing pack's block, a slab support, lantern, wall mount, a mixed cell. — [crates/game_server/src/edit/updates/tests.rs:344-594](crates/game_server/src/edit/updates/tests.rs)
- World tests with a real database across two "sessions" (open, tick until saved, drop, `writer.shutdown()`, reopen)
  — `explored_chunks_are_saved_and_load_back_without_the_generator`; their `app()` holds the world plugins only (no
  `handle_intents`). — [crates/game_server/src/world/tests/persistence.rs:86-151](crates/game_server/src/world/tests/persistence.rs), [crates/game_server/src/world/tests.rs:83-92](crates/game_server/src/world/tests.rs)
- End-to-end restarts with edits on one file: `edits_survive_restarts_in_the_spawn_area_and_beyond` (`Net::with_database`,
  `break_and_save`, `hold_in`). — [crates/game_server/tests/connection.rs:1669-1710](crates/game_server/tests/connection.rs)
- A proptest model of chunks' lives (explore, edit, tick, commit, failures, unload, crash) exists in
  `src/world/tests/lifecycle.rs`. — [crates/game_server/AGENTS.md:58](crates/game_server/AGENTS.md)
- PITFALLS rule 1: list the failure modes (twice, half way, concurrently, interrupted), write each as a test before the
  code, and mutate the rule once. — [docs/PITFALLS.md:7-27](docs/PITFALLS.md)

### Inferences
- **F03-B as a pure test** (extending `Scene` with "unload", "load" and "restart"):
  1. Build two dependent columns: an interior one (flowers stacked in `CHUNK`) and one crossing y = 31/32 (support at
     y = 31 in `CHUNK`, column from y = 32 in `ABOVE`).
  2. Dig both supports in one frame with budget 0, so only the direct consequences break.
  3. "Save the cause": snapshot the world's storages, which equal the committed journal, since `records` are what
     `journal` hands over.
  4. "Interrupt": drop `BlockUpdates`, the candidates and the world.
  5. "Resume": a fresh `Scene` that integrates the snapshot chunk by chunk through the new catch-up entry point, in
     both orders (`CHUNK` then `ABOVE`, and the reverse), with frames at budgets 1, 8 and 64 until every structure
     drains.
  6. Assert:
     - the final state is equal across all six runs;
     - per-chunk revisions equal the number of cells actually broken;
     - with only `ABOVE` loaded nothing breaks (zero breaks on an unknown neighbour), and its border cells are pending;
     - a stone written into a waiting cell between two checks survives (the new occupant judged as itself);
     - N idle frames afterwards do zero checks (the counter stays flat).
  - Mutation checks: drop the "both sides" step, or the interior list, and the test must fail.
- **Restart variant on a real file**: `tests/connection.rs`-style (`Net::with_database`), stopping the server after the
  cause is committed with a cascade still queued (budget 1, a long column), then reopening. Assert the column is gone
  after the queues drain, and that the spawn area is caught up at start-up.
- **Proptest**: random columns and supports across random chunks, random load orders and budgets. Property: the final
  state equals a brute-force fixpoint computed on the fully loaded world (the "catch-up equivalence" INV-30 asks for).

### Gaps
- The harness has no notion of "integration" yet; the entry point to test does not exist. The test shape above is a
  proposal.

## 9. Future users (mod support rules, dropped items, light): generic or support-specific?

### Takeaway
The reusable part is the event, not the index: "chunk integrated" and "border between X and Y became complete". ADR
0033 already names "its chunk loaded" and "a neighbour changed" as the wake-up events for mods' block entities. A
generic per-chunk "derived checks" index would be speculative now. A small generic border-completion event, with the
support index as its first consumer, fits ADR 0029, 0033 and the roadmap's later users (B4 light, B5 block entities,
I1 drops).

### Cited Findings
- ADR 0033: mods' technical blocks "work when there is work": woken by a scheduled tick or an event ("a neighbour
  changed, its chunk loaded, an input arrived"), caught up from stored start and rate in between. Networks are kept
  by events "placed, broken, loaded or unloaded, through a bounded, budgeted queue". — [docs/adr/0033-block-states-and-components.md:53-58](docs/adr/0033-block-states-and-components.md)
- `requires_support` is a data component of the closed engine set (B1), so a mod pack's block types use it with no
  code. Scripts are parsed only, and their server table comes with the Wasm host (ADR 0013). — [docs/adr/0033-block-states-and-components.md:38](docs/adr/0033-block-states-and-components.md), [crates/game_content/AGENTS.md](crates/game_content/AGENTS.md) (Components)
- `game_sim` rule: a lasting process is a pure catch-up function, called by the server "when the process is observed or
  its chunk loads". — [crates/game_sim/AGENTS.md](crates/game_sim/AGENTS.md) (Cost model)
- The roadmap lists light (B4), mining and drops (I1), and block entities (B5) as later steps; D03 plans "an occupant
  token only when a decision outlives its check (B5, mods)". — [docs/ROADMAP.md:114-115](docs/ROADMAP.md)

### Inferences
- **Support-specific index, generic event**: `SupportScan` (interior list, six border lists) is specific. Light will
  need different per-face data (edge light values), and block entities a list of entities, not cells. What they share
  is "on integration of X, for each loaded face neighbour Y: X↔Y complete", plus "on unload of X: forget X's pending
  state". A `BorderComplete { chunk, face }` message or observer, emitted by `collect_generated` and by the spawn-area
  insertion in a fixed order, lets each consumer keep its own pending state.
- **Drops**: once I1 exists, a catch-up break creates an item in the same transaction (ADR 0024). Catch-up at load can
  then create items for a player who is not there. That is acceptable but must be bounded by the same budget.
- **Content changes as producers of lost checks**: a pack update that changes a support rule, or ADR 0037's removal,
  will now take effect at the next load: blocks fall when their chunk loads, not at their support's next change as
  ADR 0034 says today. This is a behaviour change the owner should decide explicitly. It is the same "a world
  silently changes after a pack edit" class ADR 0037 guards with consent. Options: accept it; or count and report the
  falls at start-up and in `world-check`.

### Gaps
- No ADR yet decides whether catch-up results caused by a content change need consent or a report. ADR 0034's
  "fall at their support's next change" wording would need an amendment either way.
