# How voxel game servers structure asynchronous chunk disk I/O so loads never wait behind writes

Scope: the load path only (queue structure, priorities, deduplication, cancellation, backpressure, read/write
ordering, interleaving with generation). Research date 2026-12-10. Sources were read as raw source files where
possible (downloaded with curl, not built or run). This file does not repeat what is already in
`reports/Chunk persistence S4b.md` and `research_notes/Chunk persistence S4b/*.md`: the Luanti "memory → DB →
generate" order and its queue limits, Hodgepodge #1018, the pending-save map rule, `json_each` batching,
`cache_size`/mmap, and WAL checkpoint starvation. It adds the engine internals those notes did not read: vanilla
`IOWorker`, Paper/Moonrise, Luanti's thread and save side, Pumpkin, Valence, Veloren and Stratum (Vintage Story).

Tags: **[primary]** = source code or official docs read in this session; **[primary, decompiled]** = Mojang code
read through a public decompiled mirror (names from official mappings); **[secondary]** = third-party write-up;
**[inference]** = my reasoning from cited facts; **[unverified]** = plausible but not confirmed in this session.

---

## Q1. Minecraft Java (vanilla, 26.1): IOWorker, RegionFileStorage, ChunkMap, ChunkTaskPriorityQueue

### Takeaway
Vanilla makes a store cheap and a load fast with a **two-level priority inside one serial executor per storage
type**. `store()` only puts the NBT into a `pendingWrites` map (a later store of the same chunk replaces the data)
at FOREGROUND priority. The real disk write is a separate BACKGROUND task that writes **one chunk per task** and then
re-schedules itself. `loadAsync()` runs at FOREGROUND, so it overtakes every queued write and waits for at most the
single write in progress. It answers from `pendingWrites` first. Distance priority and cancellation are not in the
IO worker: the load is the first step (`EMPTY`) of the generation pipeline, which is ordered by ticket level.

### Cited Findings
- `IOWorker` owns one `PriorityConsecutiveExecutor` with `IOWorker.Priority.values().length` levels (enum
  `FOREGROUND, BACKGROUND, SHUTDOWN`), running on `Util.ioPool()`, plus `SequencedMap<ChunkPos, PendingStore>
  pendingWrites = new LinkedHashMap()`. There is one `IOWorker` per `RegionStorageInfo` (per storage type: chunks,
  POI, entities). — [IOWorker.java, MC 26.1 decompiled](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/world/level/chunk/storage/IOWorker.java) [primary, decompiled]
- `store(pos, supplier)` is submitted at `FOREGROUND` and only does `pendingWrites.computeIfAbsent(pos, …)` then
  `pendingStore.data = data`. A second store of the same chunk before the write **overwrites the data and shares
  the same `result` future**, so writes are coalesced per chunk. — same source [primary, decompiled]
- After every foreground task, `tellStorePending()` schedules a `BACKGROUND` task `storePendingChunk()`. That task
  `pollFirstEntry()`s **one** entry, writes it with `storage.write(pos, data)`, completes its future, then schedules
  itself again. Writes are therefore interleaved one chunk at a time with foreground work, in insertion order
  (`LinkedHashMap`). — same source [primary, decompiled]
- `loadAsync(pos)` runs at `FOREGROUND`: `PendingStore pendingStore = pendingWrites.get(pos); if (pendingStore !=
  null) return Optional.ofNullable(pendingStore.copyData()); else … storage.read(pos)`. A load always answers from a
  pending (not yet written) store first, with a copy. `scanChunk` does the same. — same source [primary, decompiled]
- `PriorityConsecutiveExecutor` is an `AbstractConsecutiveExecutor` over a `StrictQueue.FixedPriorityQueue(priorityCount)`.
  It runs one task at a time (consecutive), and a lower ordinal runs first. — [PriorityConsecutiveExecutor.java 26.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/util/thread/PriorityConsecutiveExecutor.java) [primary, decompiled]
- `Util.ioPool()` is `Executors.newCachedThreadPool` with threads named `IO-Worker-N`. The pool is unbounded, but
  each `IOWorker` is serial (consecutive executor), so there is at most one disk operation per storage type at a
  time. — [Util.java 26.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/util/Util.java) [primary, decompiled]
- `synchronize(flush)` waits for the futures of all `pendingWrites` and then optionally `storage.flush()`.
  `close()` sets `shutdownRequested` and waits on a `SHUTDOWN`-priority task, so shutdown runs after all foreground
  and background work. — IOWorker.java [primary, decompiled]
- **Load = generation step `EMPTY`**: `ChunkMap.applyStep(...)`: `if (step.targetStatus() == ChunkStatus.EMPTY)
  return this.scheduleChunkLoad(pos);`. Otherwise the step generates. `scheduleChunkLoad` calls `readChunk(pos)`
  (IOWorker read, then DataFixer upgrade on `Util.backgroundExecutor()` "upgradeChunk"), parses on "parseChunk", and
  combines with `poiManager.prefetch(pos)`. A missing chunk becomes an empty `ProtoChunk` that later generation
  steps fill. — [ChunkMap.java 26.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/server/level/ChunkMap.java) [primary, decompiled]
- **Distance priority lives in the worldgen dispatcher**: `ChunkTaskPriorityQueue` has `PRIORITY_LEVEL_COUNT =
  ChunkLevel.MAX_LEVEL + 2` buckets, each a `Long2ObjectLinkedOpenHashMap<List<Runnable>>` keyed by chunk. `pop()`
  takes all tasks of the first chunk in the lowest non-empty level. `resortChunkTasks(old, pos, new)` moves a
  chunk's queued tasks when its ticket level changes. `release(pos, unschedule=true)` **clears the chunk's queued
  tasks** (cancellation of work not yet started). — [ChunkTaskPriorityQueue.java 26.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/server/level/ChunkTaskPriorityQueue.java) [primary, decompiled]
- `ChunkTaskDispatcher` serialises its own bookkeeping on a 4-priority consecutive executor (0 level change, 1
  release, 2 submit, 3 poll). It runs **one chunk's task list at a time** and polls the next when those complete.
  `ChunkMap` has a `worldgenTaskDispatcher` and a `lightTaskDispatcher`. — [ChunkTaskDispatcher.java 26.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/server/level/ChunkTaskDispatcher.java), ChunkMap.java [primary, decompiled]
- A 2026 mod PR (already in the S4b notes) states "Later Minecraft versions solve it the same way" (chunk stays in
  the save map until written). This matches the `pendingWrites` lookup seen here. — [Hodgepodge #1018](https://github.com/GTNewHorizons/Hodgepodge/pull/1018) [primary, PR text]

### Inferences
- The vanilla answer to "loads stuck behind writes" is **priority, not concurrency**: a load overtakes all queued
  writes but still shares the single disk lane with the one write in progress. Writes are queued as data, not as
  disk work, until a background slot frees up. The equivalent for us is to keep pending saves as an in-memory map
  that the tick consults (already planned) and to make the DB worker prefer load batches over write batches when
  both are ready. A separate read lane removes even the "one write in progress" wait.
- Vanilla **coalesces repeated saves of one chunk** before they hit disk (map keyed by position, latest data wins).
  Our pending-save map keyed by `ChunkPos` gives the same coalescing on the tick side. The writer queue can then
  carry "newest revision" rather than every revision.
- Vanilla has no per-load cancellation inside `IOWorker`: a started read completes. Cancellation is at the
  dispatcher (unscheduling queued steps when the ticket drops). That is the same split we have: the acquire task in
  `generation.rs` may be dropped before it starts, and a read that already started is harmless (S4b notes).

### Gaps
- The decompiled mirror is a third-party GitHub repo of Mojang's 26.1 client jar; code is read with official
  mappings, but I did not cross-check against another decompiler. Line-level details (e.g. `copyData()` on load)
  are consistent with the 2024 Spigot changelog cited in the S4b notes.
- I did not trace how `GenerationChunkHolder` routes the `EMPTY` step through `worldgenTaskDispatcher` (it is
  consistent with `runGenerationTask` submitting to it, but the call path was not read end to end).

---

## Q2. Paper / Moonrise ("new chunk system", Spottedleaf): RegionFile I/O design

### Takeaway
Moonrise (shared code of Paper, Folia and the Moonrise mod; branch `mc/26.4`, pushed 2026-12-08) keeps **one
`ChunkIOTask` per chunk** in a concurrent hash map. That task holds an in-progress read with a list of callbacks
(deduplication) and an in-progress write. **A read that arrives while a write is pending attaches to the write's
data** and never touches disk. Disk work runs on a dedicated I/O pool (**1 thread by default**, "HDDs scale
negatively"). Compression and decompression run on the general worker pool. Tasks carry one of 10 priority levels,
which can be raised or lowered after queueing, and tasks of the same region file are serialised. Cancelling a load
removes its callback, and a read with no callbacks left is skipped when it reaches the I/O thread. Above the I/O
layer, each player has its own distance-sorted load queue and generate queue, each with its own rate limiter and
concurrency limit, so disk loads are never starved by generation.

### Cited Findings
- **Per-chunk task map / read-your-writes**: `loadDataAsync(...)` does `taskController.chunkTasks.compute(key, …)`.
  If no task exists it creates `new ChunkIOTask(..., priority, new InProgressRead())` and schedules a read. If a task
  exists with no pending write it **adds the callback to the in-progress read** (dedup). If a pending write exists:
  "at this stage we have to use the in progress write's data to avoid an order issue", so the callback is added to
  `pendingWrite`'s waiters or completed immediately with `pendingWrite.value`. When it waits on a task it did not
  schedule, it calls `ret.raisePriority(priority)`. — [MoonriseRegionFileIO.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/io/MoonriseRegionFileIO.java) [primary]
- **Cancellation**: `loadDataAsync` returns a `Cancellable` (`CancellableRead`). `cancel()` removes the callback from
  the read's or write's waiter queue. In `performReadIO()`: `if (read.hasNoWaiters()) { // cancelled read? go to
  task controller to confirm … canRead[0] = false; … if no write pending return null }`. A cancelled read is
  dropped **without any disk access** when it reaches the I/O thread. If a write is pending it proceeds to the write
  instead. — same source [primary]
- **Pipeline split**: read is `scheduleReadIO()` on the region I/O queue, then `scheduleReadDecompress()` on
  `compressionExecutor`. Write is `scheduleWriteCompress()` on `compressionExecutor`, then `scheduleWriteIO()` on the
  region I/O queue. The I/O thread only does raw file access. — same source [primary]
- **Write retry / no lost update**: `tryCompleteWrite(written, failedWrite)` removes the task only `if
  (valueInMap.inProgressWrite == written)`. If newer data arrived meanwhile it re-runs compression and writes again.
  On a failed write "keep the data in map if we failed the write so we can try to prevent data loss". —
  same source [primary]
- **Priority propagation**: `ChunkIOTask.updatePriority` sets the priority on `currentTask` and on **every pending
  write task** of that chunk. Raising a load's priority therefore also raises the write it depends on. Public API:
  `setPriority/raisePriority/lowerPriority(world, x, z, [type,] Priority)`. Blocking calls use
  `getIOBlockingPriorityForCurrentThread()`, which is `Priority.BLOCKING` on a tick thread and `HIGHEST` otherwise
  ("avoid dumb plugins from taking away priority from threads we consider crucial"). Default `scheduleSave` priority
  is `Priority.NORMAL`. — same source [primary]
- **Priority levels**: `COMPLETING(-1)` (not schedulable), `BLOCKING` ("only … when a task is blocking a
  time-critical thread"), `HIGHEST`, `HIGHER`, `HIGH`, `NORMAL` (default), `LOW`, `LOWER`, `LOWEST`, `IDLE` ("can be
  delayed indefinitely"). — [Priority.java (concurrentutil, LeafPile repo)](https://github.com/Tuinity/LeafPile/blob/master/concurrentutil/src/main/java/ca/spottedleaf/concurrentutil/util/Priority.java) [primary]
- **Region serialisation**: `RegionDataController` builds `regionIoQueue = new AreaDependentQueue(ioExecutor, 5);
  // same as regionfile shift` and creates I/O tasks with `createTask(chunkX >> 5, chunkZ >> 5, 0, run, priority)`.
  `AreaDependentQueue` queues a task "behind another task" that covers the same area. Different regions can run in
  parallel when more than one I/O thread exists. — MoonriseRegionFileIO.java; [AreaDependentQueue.java](https://github.com/Tuinity/LeafPile/blob/master/concurrentutil/src/main/java/ca/spottedleaf/concurrentutil/executor/queue/AreaDependentQueue.java) [primary]
- **Thread counts**: `IO_POOL` is a `BalancedPrioritisedThreadPool` with `IO_QUEUE_HOLD_TIME = 25 ms`, threads "I/O
  Worker #N", `ioThreads = Math.max(1, configIoThreads)`. The default worker pool is half the cores, minus more on
  big machines, 1 or 2 on small ones. — [MoonriseCommon.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/common/util/MoonriseCommon.java) [primary]
- Config comment: "Set the number of threads dedicated to RegionFile I/O operations. If the value is <= 0, then the
  number of threads used is 1. Configuring a higher value than 1 is only recommended on SSDs (**HDDs scale
  negatively**) and when you have determined that I/O is the bottleneck for chunk loading/saving." —
  [MoonriseConfig.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/common/config/moonrise/MoonriseConfig.java) [primary].
  Paper docs: `chunk-system.io-threads` default `-1`, "If any value below zero is set, only one thread will be used". —
  [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/) [primary]
- **Per-player load pipeline** (`RegionizedPlayerChunkLoader.PlayerChunkLoaderData`): separate `LongHeapPriorityQueue`s
  `loadQueue → loadingQueue → genQueue → generatingQueue → tickingQueue → sendQueue`. All are ordered by a comparator
  on **squared distance to the player's last chunk** (`diffX*diffX + diffZ*diffZ`). Ticket stages are `NONE, LOADING,
  LOADED, GENERATING, GENERATED, TICK`. A chunk moves to `genQueue` only **after its load completes** ("chunk has
  loaded, so we can take it out of the queue … try to move to generate queue"). The load ticket is at
  `LOADED_TICKET_LEVEL = getTicketLevel(ChunkStatus.EMPTY)` and loads are started with
  `scheduleChunkLoad(x, z, ChunkStatus.EMPTY, false, Priority.NORMAL, null)`. — [RegionizedPlayerChunkLoader.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/player/RegionizedPlayerChunkLoader.java) [primary]
- **Separate rate and concurrency limits for load vs generate vs send**: three `StaggeredRateLimiter`s (load ticket,
  generate ticket, send), each built as `.add(100 ms, 4.0).add(500 ms, 2.0).add(1 000 ms, 1.25).add(3 000 ms, 1.0)`
  ("allow bursts over small intervals but keep it in check over the long interval"). Concurrency:
  `getMaxChunkLoads()` / `getMaxChunkGenerates()` default to `max(5, (2·loadDistance+1)² / 5)` ("only allow 1/5th of
  the chunks in the view distance to be concurrently active") **minus the size of the in-flight queue**. The cap is
  `MAX_RATE = 10 000`. Per tick: `maxLoads = min(MAX_RATE, loadQueue.size(), getMaxChunkLoads())`, then
  `chunkLoadTicketLimiter.takeAllocation(maxLoads)`. — same source [primary]
- Paper defaults: `player-max-chunk-load-rate: 100` ("this setting also affects chunk generations, since a chunk load
  is always first issued to test if a chunk is already generated"), `player-max-chunk-generate-rate: -1`,
  `player-max-chunk-send-rate: 75`, `player-max-concurrent-chunk-loads: 0` and `…-generates: 0` (0 = automatic per
  player, -1 = unlimited). — [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/) [primary]
- `ChunkLoadTask.cancel()` sets `cancelled = true` first ("just in case the chunk load task attempts to complete with
  a non-null value"), then cancels the entity and POI sub-loads and `loadTask.cancel()`. A result that completes after
  cancellation is replaced by `null`. Priority changes are forwarded to all sub-loads. — [ChunkLoadTask.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/scheduling/task/ChunkLoadTask.java) [primary]
- `ChunkTaskScheduler` takes `ioExecutor` from `SERVER_IO_GROUP` and `compressionExecutor` from `SERVER_GROUP` (the
  worker pool). Synchronous chunk loads from the tick use `Priority.BLOCKING`. — [ChunkTaskScheduler.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/scheduling/ChunkTaskScheduler.java) [primary]

### Inferences
- Moonrise's design answers "loads stuck behind writes" three ways. (1) A load of a chunk with a pending write
  **never waits for the disk**: it is served from the write's data. (2) Loads and writes share one priority-ordered
  I/O lane, and a write runs at its chunk's priority (NORMAL by default), so with player loads also at NORMAL a burst
  of saves still competes [inference: no code gives reads precedence over writes of equal priority]. (3) Expensive
  CPU work (zlib or LZ4 compression) is kept off the I/O thread, so each disk job is short.
- The **concurrency limit equal to the view area / 5, minus in-flight** is the backpressure. The per-player queue
  holds the whole wanted set sorted by distance, but only a bounded number of tasks is ever issued. Unissued entries
  cost nothing to "cancel": they are dropped from the heap when the player moves. At our view distance 32 (65² ≈ 4 225
  columns, our chunks are 3D so more), 1/5 would be ~850 loads in flight per player. That suits a region-file
  engine. For a DB with 2 reader connections, a small fixed in-flight cap plus batching fits better [inference].
- Load and generate are **separate stages with separate budgets**: a chunk goes to the generate queue only after its
  load returns "absent". A slow generator therefore never delays disk loads for other chunks, and a fast disk never
  floods the generator. This is the structure to copy: the acquire task's DB read and its generation fallback should
  use separate counters and caps in `generation.rs`.

### Gaps
- I did not read `BalancedPrioritisedThreadPool`'s scheduling algorithm beyond its constants (15 ms group time slice,
  25 ms I/O hold time). How it balances SERVER_IO_GROUP and CLIENT_IO_GROUP was not verified.
- No primary source found for Moonrise behaviour **when I/O falls behind** beyond the rate and concurrency caps
  (e.g. whether saves are throttled during heavy loading). Autosave pacing (`max-auto-save-chunks-per-tick`) lives in
  Paper's world config and was not re-read here.

---

## Q3. Luanti (master, December 2026): emerge threads and database access

### Takeaway
Luanti has **no separate database thread**. One database object is shared behind one mutex. Emerge threads (1 to 4
by default) take it to read a block. The server thread takes it to save, block by block, inside a lazy
`beginSave()/endSave()` transaction run every `server_map_save_interval` (5.3 s). A load therefore waits at most
for one `saveBlock` (the mutex is taken per call), but serialisation also happens under that mutex ("FIXME"). There is
no distance-ordered queue in the emerge manager: priority comes from each client's **nearest-first scan**, which
stops at the first refused enqueue (queue full) and resumes from the nearest unsent distance next time. Disk-only and
generate requests have separate per-player limits.

### Cited Findings
- Threads: `num_emerge_threads` default 0 = automatic: `concurrency = min(cores, RAM_GB)`, `nthreads = concurrency > 2
  ? concurrency - 2 : 1`, then `min(4, nthreads)`, because "Testing has shown that more than 4 threads don't become
  any faster" (PR #16634). The settings warn of "known bugs in the default map generators … when using more than 1
  thread". — [emerge.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/emerge.cpp), [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt) [primary]
- Queue limits (defaults): `emergequeue_limit_total` 1200, `emergequeue_limit_diskonly` 150 per player,
  `emergequeue_limit_generate` 150 per player. The code forces `total >= max(diskonly, generate)`. — settingtypes.txt,
  emerge.cpp [primary]
- Dispatch: each `EmergeThread` has its own FIFO `std::queue m_block_queue`. `getOptimalThread()` picks the thread
  with the **fewest queued items**. There is no reordering after enqueue. — emerge.cpp [primary]
- Run loop: `getBlockOrStartGen(pos, allow_gen, nullptr, …)`. If `EMERGE_FROM_DISK`, `MutexAutoLock
  dblock(m_db.mutex); m_db.loadBlock(pos, databuf);` then `getBlockOrStartGen` again with the data ("actually load
  it, then decide again"). Generation (`makeChunk`, Lua `on_generated`) runs only if still needed. — emerge.cpp [primary]
- Save side: `ServerMap::save` walks all loaded blocks. On the first modified one it calls `beginSave()` (mutex
  held only for that call), then `saveBlock(block)` per block, each `MutexAutoLock dblock(m_db.mutex)` with the
  comment "// FIXME: serialization happens under mutex", then `endSave()`. — [servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp) [primary]
- `MapDatabaseAccessor::loadBlock` reads `dbase`, then falls back to an optional read-only `dbase_ro` backend. —
  servermap.cpp [primary]
- Request side (`RemoteClient::GetNextBlocks`): scans distances `d` from `m_nearest_unsent_d` outward (at most +2 or
  +1 rings per call). For a block that is missing or not generated, `emerge->enqueueBlockEmerge(peer_id, p,
  generate)`. **If that returns false, `goto queue_full_break`**: the scan stops and `m_nearest_unsent_d` is set to
  the nearest distance that needed an emerge. Blocks beyond `max_block_generate_distance` (default 10 mapblocks)
  are requested disk-only. `max_simultaneous_block_sends_per_client` default 50. — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp), settingtypes.txt [primary]
- `server_map_save_interval` default 5.3 s. — settingtypes.txt [primary]

### Inferences
- Luanti avoids starving loads by keeping the emerge queue **short and refilled nearest-first**. The bounded queue is
  the backpressure, and refusal makes the producer stop and retry next step, never buffer. This is the pattern for
  our tick: the load queue to the DB is bounded, the tick does a `try_send`, and on `Full` it stops issuing for this
  tick and keeps the rest in its own distance-sorted wanted set.
- Luanti's single-mutex design is the opposite of what we want: one SQLite connection shared by loads and saves, so
  a load waits for the save in progress. It stays tolerable only because each critical section is one block. Our
  WAL reader connections already avoid that. The Luanti lesson is only "keep each write unit small if loads share a
  lane with it".
- Separate per-player limits for disk-only and generate requests is the same idea as Moonrise's separate
  load/generate caps.

### Gaps
- Whether Luanti's SQLite backend keeps one read transaction open during `beginSave/endSave` (which would also
  block emerge reads at the SQLite level) was not re-read in `database-sqlite3.cpp` this session.

---

## Q4. Vintage Story + Stratum; Rust servers (Pumpkin, Valence, Veloren, Feather)

### Takeaway
The current Rust Minecraft server **Pumpkin** (master, commits of 2026-12-09/10) has converged on the same shape as
Moonrise. It has **4 read workers**, **1 write worker**, and a per-position "being written" lock that makes a load
of that one chunk wait (not all loads). A per-region pending map serves loads from staged data. Separate caps
bound generation tasks and total in-flight tasks. Disk work runs on a fixed-size I/O pool (replacing tokio's
blocking pool, which had grown to "hundreds of threads"). **Valence** is a negative example: one loader thread, an
unbounded channel, priority only within one tick's batch, and no cancellation once sent. **Veloren** persists only
player edits, in per-chunk files read synchronously on first access, with an LRU of recently unloaded chunks.
**Stratum**, a patched Vintage Story server, adds a read-only SQLite connection pool for chunk reads plus
incremental, budgeted autosave, and tracks who still wants each chunk request so stale ones can be cancelled.

### Cited Findings
- **Pumpkin scheduler** (`GenerationSchedule::create(io_read_thread_count, …)`, called with `4` in `level.rs`): read
  channel `tokio::sync::mpsc::channel(io_read_thread_count + 5)` of `Vec<ChunkPos>` batches, shared by
  `io_read_thread_count` `io_read_work` tasks through `Arc<Mutex<Receiver>>`. Write channel `channel(500)` to **one**
  `io_write_work` task. Generation pool `gen_threads = (cpus/2).clamp(2, 16)`, `max_in_flight = gen_threads * 2`. —
  [schedule.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk_system/schedule.rs), [level.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/level.rs) [primary, master 2026-12-10]
- **Pumpkin per-position write lock**: before sending chunks to the write channel, the scheduler increments a
  refcount per position in `io_lock: (Mutex<HashMap<ChunkPos, count>>, Notify)`. `io_read_work`, for each position
  of a batch, loops `if !lock.contains_key(pos) break; notified.await`. The writer decrements after
  `save_chunks(...)` and `notify_waiters()`. A load waits only if **its own chunk** is being written. —
  schedule.rs, [worker_logic.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk_system/worker_logic.rs) [primary]
- **Pumpkin pending map served to loads**: each `RegionEntry` has `pending: Mutex<FxHashMap<usize, Arc<D>>>` and a
  `save_lock: tokio::sync::Mutex<()>`. `fetch_chunks` groups positions by region, takes that region's `save_lock`,
  serves positions found in `pending` from that data (`read_pending`), and reads the rest from disk under the
  region's `RwLock` read guard on the I/O pool. Decoding runs on the CPU pool and streams results through a bounded
  `mpsc`. On a failed save, chunks are put back in `pending` with `entry(index).or_insert(chunk)` ("A later save may
  already have queued a newer chunk at this position"). Unchanged chunks are skipped by an xxh64 of the NBT. —
  [file_manager.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk/io/file_manager.rs) [primary]
- **Pumpkin I/O pool** (PR #4827, 2026-12-09): "Tokio's blocking pool starts a thread whenever none counts as idle
  … so bursts of short region reads grew it to hundreds of threads". Disk work now runs on a Rayon `ChunkIO` pool
  "sized past the core count since its threads mostly wait" (`MIN_IO_THREADS = 16`). (De)serialisation runs on the
  global pool "so a slow disk never holds up decoding". — [pool.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk/io/pool.rs) [primary]
- **Pumpkin priority and cancellation**: one `BinaryHeap<TaskHeapNode(TaskPriority{eff_level, rev_stage, x, z})>`
  ordered by ticket level (distance) minus a stage radius, with a −100 boost for chunks near "high priority"
  positions. Dispatch stops when `running_task_count >= max_in_flight + 64` ("Cap total in-flight (CPU + IO) tasks so
  IO reads remain bounded while not starving the CPU generation pool"). Non-`Empty` (generation) stages stop at
  `running_gen_count >= max_in_flight`. Cancelled nodes are removed from the graph and their heap entries purged
  ("a saturated queue is never drained, so without this the heap keeps every cancelled task of every chunk the
  player has flown past"). — schedule.rs [primary]
- **Valence** (`valence_anvil`, repo last pushed 2026-06-15): tick-side `pending: HashMap<ChunkPos,
  Option<Priority>>` with priority = `distance_squared` (min over viewers). Each tick, unsent entries are sorted
  ascending and `try_send` to **one** `anvil_worker` thread over `flume::unbounded()`. Results come back on
  `flume::bounded(4096)` and are drained each tick. Once sent (`None` priority), a request is neither re-prioritised
  nor cancelled. Valence only loads (no save path in the plugin). — [valence_anvil/src/bevy.rs](https://github.com/valence-rs/valence/blob/main/crates/valence_anvil/src/bevy.rs) [primary]
- **Veloren** `TerrainPersistence`: `chunks: HashMap<Vec2<i32>, LoadedChunk>` plus `cached_chunks: LruMap<…,
  ByBlockLimiter>` ("A cache of recently unloaded chunks"). `load_chunk` first takes from the LRU ("dont read it
  from disk"), otherwise `File::open(path)` and reads synchronously. Saving uses `AtomicFile`. Only modified
  blocks are stored and applied over regenerated terrain (`apply_changes`). — [terrain_persistence.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/terrain_persistence.rs) [primary]
- **Stratum** (patched Vintage Story server; wiki marked unmaintained, feature pages "may be out of date", last edit
  2026-10-15): "incremental dirty-chunk flushing and optional chunk DB read pooling". At startup
  `chunkthread.stratumReadPool = new StratumChunkReadPool(dbFile, ioCfg.WorkerThreads,
  server.Config.CorruptionProtection)`, a **read-only chunk DB connection pool**. Incremental flushes run "on
  off-thread ticks where a full save is not running", budgeted by `MaxLoadedChunksPerFlush`/`MaxLoadedChunkScansPerFlush`.
  On failure "the patch restores dirty flags". — [Stratum wiki: Incremental Autosave and Chunk IO Read Pool](https://github.com/StratumServer/Stratum/wiki/Feature-Incremental-Autosave-and-Chunk-IO-Read-Pool) [primary, project wiki]
- Stratum docs: `AutoSave.IncrementalFlushIntervalSeconds` 10, `AutoSave.MaxLoadedChunksPerFlush` 256,
  `AutoSave.MaxDelaySeconds` 120 ("the longest a save can wait while chunk pressure is high");
  `ChunkSending.MaxChunksPerServerTick` 384. — [Stratum performance tuning](https://stratumvs.dev/docs/configuration/performance-tuning) [primary, project docs]
- Stratum request management: tracked requests keep "first requested time, last wanted time, requesting client ids,
  approximate distance ring per requester, state such as deferred, queued, worker-owned, loaded/sent, or cancelled".
  Periodic cleanup cancels requests older than `MinimumPendingAgeSeconds` that are no longer within view +
  `MaxDistanceBeyondViewChunks` of any player, capped by `MaxCancelledRequestsPerCleanup`. Candidates can be sorted
  toward the player's projected movement (`ForwardPredictionBlocks`). Generation budgets scale down when the average
  tick exceeds `OverloadTickMs` = 45. — [Stratum wiki: Chunk Send and Request Management](https://github.com/StratumServer/Stratum/wiki/Feature-Chunk-Send-and-Request-Management) [primary, project wiki]

### Inferences
- That Vintage Story **vanilla** serves chunk reads and saves on its single chunk thread and one SQLite connection
  is an inference from Stratum's patch (it adds a read pool to `chunkthread` and runs incremental flushes "where a
  full save is not running"). [inference, unverified against VS source]
- Pumpkin and Moonrise agree on what matters: (1) loads consult the pending-write data first; (2) waiting on a write
  is **per chunk** (Pumpkin) or avoided entirely (Moonrise), never global; (3) reads have more lanes than writes
  (4:1 in Pumpkin); (4) in-flight work is capped separately for generation and for total, and cancelled heap
  entries are purged.
- A pitfall in Pumpkin: on `running_gen_count >= max_in_flight` the dispatch loop **breaks** instead of skipping, so a
  generation task at the head of the heap blocks the disk loads behind it until a slot frees up [inference from the
  `break 'out2`]. To avoid this, keep two queues (load and generate) as Moonrise does, or skip and continue.
- Valence shows what to avoid at our scale: an unbounded channel to one thread means a player who flies past 4 000
  chunks leaves 4 000 stale reads ahead of the next nearby request.
- Feather: no current source read. The project is believed inactive [unverified].

### Gaps
- Vintage Story's own server code (VintagestoryLib) is closed source. I did not read `StratumChunkReadPool` or
  vanilla's `ServerSystemLoadAndSaveGame`, so vanilla's thread or lock structure is not confirmed.
- No Rust voxel server **with an SQL chunk DB** and a documented concurrent read path was found. Pumpkin and Valence
  use region files, Veloren uses per-chunk files. The SQLite-specific design stays in the S4b notes.

---

## Q5. Generic: read-your-writes across connections, SQLite WAL readers vs one writer, useful reader count

### Takeaway
Every engine studied that splits loads from writes resolves read-your-writes **before** the storage layer, with a
map of not-yet-durable data keyed by position: vanilla `pendingWrites`, Moonrise `inProgressWrite`, Pumpkin
`pending` and `io_lock`, Veloren's LRU. That map is consulted first and an entry is cleared only when **that exact
write** is durable. SQLite WAL readers see a snapshot fixed at the start of their transaction and run in parallel
with the single writer, so for us the map lives on the tick (already planned), and DB readers only ever need
committed data. On reader count, the only first-party guidance found is Moonrise's: 1 I/O thread by default, more
"only … on SSDs (HDDs scale negatively)". Pumpkin uses 4 readers and a 16+ thread I/O pool on region files.

### Cited Findings
- SQLite: "readers do not block writers and a writer does not block readers"; "there can only be one writer at a
  time"; a reader's "end mark" is fixed "for the duration of the transaction". "if a database has many concurrent
  overlapping readers and there is always at least one active reader, then no checkpoints will be able to complete"
  (mitigation: "reader gaps"). — [SQLite WAL](https://www.sqlite.org/wal.html) [primary]
- Pattern instances: vanilla `loadAsync` checks `pendingWrites` before `storage.read` (decompiled 26.1); Moonrise
  attaches the read to `inProgressWrite` "to avoid an order issue" and clears the task only if `inProgressWrite ==
  written`; Pumpkin serves from `pending` and waits on `io_lock` per position, and on failure re-inserts with
  `or_insert` so a newer pending save wins. — sources in Q1, Q2, Q4 [primary]
- Reader count: Moonrise default 1 I/O thread, "HDDs scale negatively"; Paper docs the same. Pumpkin: 4 read
  workers, `MIN_IO_THREADS = 16`. Luanti: more than 4 emerge threads "don't become any faster" (generation-bound,
  single DB mutex). — sources above [primary]

### Inferences
- **Ordering rule for us** (consistent with all three engines): writer confirmations are the only thing that removes a
  pending-save entry, and the tick never starts a DB read for a chunk that has one. That makes a reader on another
  connection safe without any cross-connection coordination: any read transaction that starts after the tick
  drained a confirmation starts after that commit, so its end mark includes it.
- **Reader count**: with SQLite on one file, 2 reader connections (current pool) is a sound default on SSD.
  Batching (`json_each`) matters more than connection count: one batch statement per reader keeps read
  transactions short, which also leaves the "reader gaps" checkpoints need. Make the count a setting (INV-22) and
  document "1 on HDD" following Moonrise's guidance; do not go above ~4 without a benchmark (Luanti's and Moonrise's
  experience that more threads stop helping) [inference].
- **Queue structure that combines the findings** [inference]:
  1. Tick side: a per-world **wanted set** sorted by distance to the nearest interested player (Moonrise/Valence
     comparator: squared distance; Stratum: optionally biased toward movement). Dedup is by `ChunkPos` through the
     existing "acquiring" set. Entries not yet issued are simply dropped when no client retains them (free
     cancellation, Moonrise/Luanti).
  2. A **bounded load channel** to the DB side of batches (`Vec<ChunkPos>`, Pumpkin style). The tick issues by
     `try_send` up to an in-flight cap (Moonrise's "minus in-flight" accounting). On `Full` it stops for this tick
     (Luanti's `queue_full_break`). No priority queue is needed on the DB side if batches are small and issued
     nearest-first, because priority is applied at issue time.
  3. **Separate caps** for disk loads in flight and generation tasks in flight (Moonrise load vs generate limiters,
     Luanti disk-only vs generate limits, Pumpkin `max_in_flight` vs `max_in_flight + 64`). Never let a full
     generation queue block the issue of disk loads (Pumpkin's `break` pitfall).
  4. A rate limiter with burst allowance (Moonrise's staggered 100 ms ×4 … 3 s ×1) only if measurements show load
     bursts hurting the tick. The bounded channel plus in-flight cap may be enough at first.
  5. Cancellation of an **issued** load is best effort: a read is cheap and harmless (S4b notes). Like Moonrise,
     only the result's consumer is dropped (the tick ignores a result whose chunk is no longer acquiring), not the
     SQL.
  6. Writes keep their own queue and connection. Coalescing per chunk (vanilla) comes from the pending-save map
     (latest revision only).
- "When IO falls behind", the engines studied degrade in one of two ways. Moonrise and Luanti hold the wanted set and
  issue at the rate the lane completes. Stratum delays saves up to `MaxDelaySeconds` under "chunk pressure" and
  scales generation down when ticks exceed 45 ms. For us, loads backing up is harmless (the wanted set waits). Writes
  backing up must not drop data (S4b report: stop accepting edits).

### Gaps
- No measured data found on SQLite read throughput as a function of reader-connection count on SSD vs HDD. The
  HDD claim rests on Moonrise's region-file comment, not on SQLite measurements. A local benchmark is needed.
- No engine found that prioritises loads over writes **inside SQLite** (e.g. by pausing the writer). None needs to,
  since WAL readers do not wait for the writer.
