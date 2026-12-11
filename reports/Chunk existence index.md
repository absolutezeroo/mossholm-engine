# Fold the disk lookup into generation tasks

S4b-5 does not need an in-memory existence index to stay as fast as today. On this machine, one chunk lookup through the S4b-3 load lane takes **0.10 to 0.14 ms at p50 and at most 0.26 ms at p99, and a miss costs the same as a hit**. With 64 lookups in flight, two readers serve **11,700 to 15,000 per second**, six to eight times the **~1,920 chunks/s** that bound today's 14.1 s fill at radius 32 ([bench_results.md](../research_notes/Chunk%20existence%20index/bench_results.md), measured). The database is therefore not the cost. The cost is where the answer lands. The tick reads results once per 33 ms tick, so a lookup stage placed on the tick, in front of generation, delays every chunk by one tick. That does not lower the fill *rate* when the window is sized right, but it is a full tick of latency that no index, cache or faster query removes. The recommended design avoids that tick entirely. Each generation task becomes a **load-or-generate "acquire" task**: it sends its own lookup to the reader lane, awaits the answer without holding a thread, and then decodes the saved chunk or generates a new one. This is Luanti's shape, and it keeps today's one-tick latency, today's caps and today's fill rate, with no negative cache and no second structure to keep consistent. The existence index is deferred behind five measured triggers. If it is ever built, it should be an exact bitmap rebuilt at start-up from a SQLite covering index, never a Bloom or xor filter. S4b-5 must also fix two gaps the earlier plan did not name: the start-up spawn area is still generated without any lookup, and a chunk loaded from disk must bring back its revision and its "on disk" mark. It is accepted when a new world fills within one tick of today in the headless test and within 3 % in `fly-bench` (14.1 s, so at most ~14.5 s), a saved world fills no slower and generates nothing, and frame p95/p99 stay within run-to-run noise.

## A lookup costs a tenth of a millisecond; waiting for the next tick costs 33

The bench drives the public API (`ChunkLoads::try_load`, then a spin on `try_recv`) against a real world file holding 10,000 realistic zstd checkpoints, on the owner's Windows 11 SSD machine, with a warm page cache ([chunk_loads.rs](../crates/game_persistence/benches/chunk_loads.rs), [bench_results.md](../research_notes/Chunk%20existence%20index/bench_results.md); measured, primary):

| Readers | Hit, one at a time, p50 / p99 | Miss, one at a time, p50 / p99 | Hits, 64 in flight | Misses, 64 in flight |
|---|---|---|---|---|
| 1 | 115 / 198 µs | 103 / 168 µs | 8,217 /s | 7,896 /s |
| 2 (default) | 138 / 219 µs | 131 / 257 µs | 11,689 /s | 15,065 /s |
| 4 | 136 / 225 µs | 130 / 217 µs | 25,825 /s | 27,478 /s |

Two readings matter. First, **a miss is not cheaper than a hit**. The time goes into the ~11 cross-thread hand-offs of one load: the tick's queue, then sqlx's `BEGIN` and `COMMIT` rendezvous, in which the worker thread waits for the async side to acknowledge, then the two selects ([sqlx-sqlite 0.9.1 worker.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs), primary; hop count is an inference from [load.rs](../crates/game_persistence/src/writer/load.rs)). The B-tree descent is not where the time goes. A structure that answers "absent" from memory therefore saves about 0.1 ms of reader time per miss, not a disk read. Second, the **throughput headroom is large**: even one reader serves four times the generation rate. The only outliers are single maxima (2.5 ms once with one reader), which the p99 column shows are rare.

The fill itself is bounded by the generation start cap, not by CPU. `spawn_generation` starts at most `generation_tasks_per_tick = 64` tasks per 30 Hz tick, which is 1,920 chunks/s. A task costs 0.1 to 0.5 ms in release on four threads ([generation.rs](../crates/game_server/src/world/generation.rs), repo), so the pool's CPU capacity is roughly 8,000 to 40,000 chunks/s [inference]. The radius-32, half-height-4 cylinder holds 28,881 chunks, which the cap fills in ~15.0 s. That matches the measured 14.1 s once the pre-generated spawn area is subtracted [inference; the exact "filled" criterion of the 14.1 s run is an open point]. The streaming window (128 per acknowledgement round trip, about 3,840/s) and the 1 MiB/tick byte budget sit above that cap ([lookup_latency_budget.md](../research_notes/Chunk%20existence%20index/lookup_latency_budget.md) §1, repo numbers).

Where the lookup's answer arrives decides everything. Results of work handed off the tick are read once per tick (INV-09), so anything the tick waits for costs **one tick of latency, whether the database takes 30 µs or 30 ms**, as long as it answers within the tick. Little's law then gives the rate: a stage with W requests in flight and one tick of latency serves at most W × 30 per second ([lookup_latency_budget.md](../research_notes/Chunk%20existence%20index/lookup_latency_budget.md) §3, inference). The four possible placements compare like this:

| Placement of the lookup | Time from "wanted" to "in `VoxelWorld`" | Fill rate at radius 32 |
|---|---|---|
| Today, no lookup | 1 tick | 64/tick (cap-bound, 14.1 s measured) |
| Tick-side lookup stage, W ≥ 64, drain *before* `spawn_generation` | 2 ticks | 64/tick; fill +1 tick once, +0.2 % |
| Same, drain *after* `spawn_generation` | 3 ticks | 64/tick; fill +2 ticks |
| Tick-side stage with W = 16 | 2 ticks | 16/tick: **~60 s fill** |
| **Lookup awaited inside the task that would generate** | **1 tick** | **64/tick, unchanged** |

The table answers the owner's worry directly. A correctly sized tick-side lookup does **not** slow the fill: it adds 33 to 67 ms once to a 14 to 15 s fill, and 33 ms to the first chunk after a teleport. An undersized window or a misplaced system does slow it, by large factors. Only the in-task placement removes the extra tick altogether. It also makes the window question disappear, because the lookup rides in a slot the generation caps already bound.

Three things were not measured, and they bound how far these numbers carry: a cold OS cache or a hard disk, where a page miss costs 5 to 10 ms and two serial readers would fall to ~200 to 400 loads/s, below the generation rate [inference, generic device figures]; loads while the writer commits S4b-6's explored saves at 30 Hz; and the server's real fill with lookups enabled.

## Every engine pays for the lookup, and none keeps a world-wide index

The engines the notes read agree on one pattern: **load first, generate only on "absent", and make the miss cheap rather than skip it**. Paper's documentation states it plainly: "a chunk load is always first issued to test if a chunk is already generated" ([Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/), primary). Its `isChunkGenerated` API is itself a load at status `EMPTY` ([CraftWorld.java](https://github.com/PaperMC/Paper/blob/main/paper-server/src/main/java/org/bukkit/craftbukkit/CraftWorld.java), primary). Vanilla Minecraft answers "absent" from the 4 KiB location table that each open region file keeps in memory, with a 256-region LRU. Since 26.3-snapshot-10 it also caches "this region file does not exist" ([RegionFileStorage.java 26.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.4/client/net/minecraft/world/level/chunk/storage/RegionFileStorage.java), primary, decompiled). Moonrise keeps missing regions in a separate 4,096-entry set, so that exploring virgin land never evicts the headers of explored land ([RegionFileStorageMixin.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/mixin/chunk_system/RegionFileStorageMixin.java), primary). Pumpkin checks its pending writes, then whether the region file exists, then the in-memory header ([file_manager.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk/io/file_manager.rs), primary). Valence marks a missing region `Vacant` ([valence_anvil](https://github.com/valence-rs/valence/blob/main/crates/valence_anvil/src/lib.rs), primary). **None of them builds an index of every saved chunk at start-up, and every miss still costs a task on the I/O executor.** Moonrise even defines a no-I/O probe, `doesRegionFileNotExistNoIO`, yet its own scheduler never calls it to skip the load stage ([engine_existence_checks.md](../research_notes/Chunk%20existence%20index/engine_existence_checks.md) Q2, primary with a caller search).

The closest architecture to ours, Luanti, goes further. It has **no negative cache at all**. Every emerge returns `EMERGE_FROM_DISK`, runs one SQLite point query, and generates only if nothing valid came back. All of this happens **on the same emerge thread** that then generates ([emerge.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/emerge.cpp), primary). Its `initBlockMake` even probes the database synchronously for all 343 mapblocks of a chunk plus border, every time it generates 125 of them ([servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp), primary; the ratio is arithmetic). Luanti can afford this because a SQLite point miss on a warm file is cheap. Our bench says the same about our file. What Luanti gets right, and what a tick-side lookup stage would get wrong, is **where the miss runs**: on the thread that will generate, so no hop separates "absent" from "start generating". Vintage Story, the other SQLite engine, stores 32³ chunks as `chunk (position integer PRIMARY KEY, data BLOB)` and loads by column through `loadOrGenerateChunkColumn` ([VCDBS format](https://wiki.vintagestory.at/Modding:VCDBS_format), primary; [forum stack trace](https://www.vintagestory.at/forums/topic/11013-issue-cursed-chunk-any-insight-server-shutting-down-exception-during-process-resolved/), secondary). Its server is closed source, so whether it keeps an in-memory set is unknown.

For us, the analogue of Anvil's in-memory header already exists: SQLite's cached interior pages of the `chunk` B-tree. There is no file to open, so the gain that motivated vanilla's missing-region cache (no longer creating an empty `.mca` file on a read) has no counterpart here [inference].

## Run the lookup inside the task that would generate

Five shapes answer "load before generate", and the bench numbers rank them clearly:

| Shape | Latency per chunk | Fill rate | New state to keep correct | Changes accepted decisions |
|---|---|---|---|---|
| A. In-memory existence index (bitmap) consulted on the tick | 1 tick for misses, 2 for hits | unchanged | a second copy of "what is saved", whose false "absent" answer regenerates over saved data | adds start-up build, a migration and a consistency invariant |
| B. Tick-side lookup window (W = 128, 64/tick, drain before generation) | 2 ticks | unchanged if sized right | load caps, a drain, a hit-decode path, ordering of results | none (this is the accepted plan) |
| B+. B plus look-ahead and a bounded "absent" buffer (negative cache) | 1 tick in steady state, 2 after each stream restart | unchanged | B, plus a cache whose entries must be invalidated correctly | none |
| **C. Load-or-generate acquire task on the generation pool** | **1 tick** | **unchanged** | **one outcome enum; nothing outlives its task** | **reply shape of S4b-3, and one set of caps instead of two** |
| D. Speculative generation in parallel with the lookup | 1 tick | lower on saved worlds (wasted generation) | "integrate only after `Absent`" rule | none |

**Recommendation: shape C** [inference from the measured lane and the repo code]. The tick keeps exactly today's flow. `spawn_generation` picks wanted chunks nearest-first within the existing caps and starts one task per chunk. Each task first sends `(key, reply sender)` to the load queue and awaits a per-request reply. An await is not a block: while the task waits, the pool thread runs other tasks. On `Absent`, the task generates and encodes exactly as today. On `Found`, it decodes the blob, replays the journal and builds the chunk's message. On any error, it returns the error and **never generates**. `collect_generated` integrates the outcome one tick later, as it does now, so a chunk is still ready one tick after it is wanted. A new world (all misses) adds about 0.1 to 5 ms of lookup inside a 33 ms tick: the bench answers 64 lookups in ~5.5 ms with two readers. A saved world (all hits) replaces 0.1 to 0.5 ms of generation with a 6.4 µs zstd decode plus a palette decode ([compression.rs](../crates/game_voxel/src/chunk/compression.rs), repo bench). A hit with no journal rows can even reuse the stored bytes as its network message, because the codec-1 blob *is* the wire payload. Only chunks with journal rows need re-encoding after replay.

The consistency argument is short because no answer outlives the task that asked for it. A chunk enters the acquiring set (the task map) only if it is not resident, not already being acquired, not quarantined, and not pending a save. Nothing else can create it: edits never load or generate, and only acquisition inserts into `VoxelWorld`. While its task runs, the server cannot write that chunk, because every write comes from a resident chunk. Its lookup therefore reads committed truth. A chunk unloaded under S4b-6 leaves only after the tick has drained the writer's confirmation of its exact revision, so a read transaction that starts later sees that commit under WAL's snapshot rule ([SQLite WAL](https://sqlite.org/wal.html), primary). This is the rule that the Minecraft 1.7.10 data-loss bug broke ([Hodgepodge #1018](https://github.com/GTNewHorizons/Hodgepodge/pull/1018), primary). Shape B+'s negative cache would need the same argument plus an invalidation rule for answers held across ticks. Shape C needs neither, which is why it beats B+ even though both reach one tick in steady state.

Shape C has costs, and the owner should see them. It changes S4b-3's reply shape from one shared results channel drained by the tick to one small reply channel per load. The reader must then `continue` when a reply's receiver is gone (a cancelled task), where today `serve_loads` `break`s and would silently retire a reader ([load.rs](../crates/game_persistence/src/writer/load.rs) l.148, repo). Hits and misses share the generation caps, so a saved world fills at today's 64 per tick and no faster. A hit's continuation can wait behind up to 128 queued tasks in the pool's FIFO, about 3 to 16 ms today [inference], which is still inside the tick. If worldgen grows to 5 to 10 ms per task, that wait grows too, but generation is then the bottleneck anyway. One allocation per load (a bounded(1) channel) is negligible at 1,920 per second. Shape D is rejected: on a saved world it wastes one full generation per hit, 5 to 24 % of four threads today, and no studied engine speculates ([lookup_latency_budget.md](../research_notes/Chunk%20existence%20index/lookup_latency_budget.md) §4).

The strongest case for shape B is that it keeps S4b-3's API and makes every state visible to the tick: queued, answered, absent waiting for a slot. That helps metrics and tests. It costs one tick per chunk, a second set of caps (`chunk_loads_in_flight` 128, `chunk_loads_per_tick` 64, `chunk_load_results_per_tick` 128), and more tick code. It also brings the Pumpkin pitfall, where a full generation queue must never block loads ([Pumpkin schedule.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk_system/schedule.rs), primary). It stays the fallback if shape C runs into a problem in review.

Two consequences hold for either shape, and the earlier plan missed both. First, **the start-up spawn area is generated synchronously, with no lookup at all** (`generate_world` → `ServerWorld::new`, [startup.rs](../crates/game_server/src/startup.rs), repo). Edits near spawn would therefore still be lost across restarts after S4b-5. Start-up must load or generate the pinned spawn chunks through the same decision. Blocking is allowed there, before the app runs, and ~343 serial lookups cost ~40 to 50 ms at the measured latency [inference; the spawn area's exact count depends on `spawn_area`'s shape]. Second, **a chunk loaded from disk must come back with its revision and its "on disk" mark**. The revision is the last journal row's revision, or the blob's when there are no rows. If it is not restored, the next edit journals a revision that breaks the loader's sequence check, and the chunk is quarantined at the following load. `ChunkSaves::on_disk` must contain loaded chunks. Otherwise the first edit forces a redundant full checkpoint: correct, but a write the design means to avoid ([save.rs](../crates/game_server/src/world/save.rs) l.49-51, repo).

## An existence index waits for a measured reason

Under shape C, an index would save only the in-task wait (0.1 to 5 ms, inside a tick) and the reader CPU per miss. It saves nothing on fill time and nothing on per-chunk latency. Its value is therefore **reader capacity on new worlds**, and the bench shows two readers at six to eight times today's need. Its costs are concrete: a start-up build that scales with the number of saved chunks, up to 16 MiB of memory, a migration, and above all a second record of "what is saved" whose one forbidden failure, a false "absent", **regenerates over saved and possibly edited data**. That is the worst outcome S4b exists to prevent. Moonrise, which does maintain derived region headers, had to add header recalculation and retry paths for when they disagree with the data ([engine_existence_checks.md](../research_notes/Chunk%20existence%20index/engine_existence_checks.md) Q2, primary).

If a trigger below fires, the design is already settled by the notes:

| Choice | Recommended | Why |
|---|---|---|
| In-memory structure | Exact bitmap over a dense 27-bit index (x + 1,024: 11 bits, z + 1,024: 11 bits, y + 16: 5 bits), allocated lazily per region | The world is bounded to 2^27 = 134 M positions, so a dense bitmap is **16 MiB at most** whatever the chunk count, with no false positives. A `HashSet<u64>` costs ~19 MiB per million keys ([storage_existence_indexes.md](../research_notes/Chunk%20existence%20index/storage_existence_indexes.md) §1, inference from the repo's world bounds) |
| Not a filter | No Bloom, xor or binary fuse filter | Filters need ~1.1 to 1.2 MB per million keys at 0.4 to 1 % false positives ([RocksDB Bloom filter wiki](https://github.com/facebook/rocksdb/wiki/RocksDB-Bloom-Filter), [Graf and Lemire 2022](https://arxiv.org/abs/2201.01174), primary), so they only beat the exact bitmap above ~14 M chunks. `xorf` filters are immutable ([docs.rs/xorf](https://docs.rs/xorf/latest/xorf/), primary), and a persisted filter goes stale after a crash, which gives false negatives |
| Persisted source | A covering index such as `CREATE INDEX chunk_by_codec ON chunk(codec)`, read with `INDEXED BY` at start-up | SQLite updates an index in the same transaction as its row, for every writer, tools included ([SQLite query planner](https://sqlite.org/queryplanner.html), primary). The migration is one `CREATE INDEX`. Region bitmap rows are the fallback if start-up row streaming is too slow at 10 M chunks. A 4,096-byte region row overflows a 4 KiB leaf, so use 1 to 2 KiB rows ([SQLite file format](https://sqlite.org/fileformat2.html), primary; arithmetic in the note) |
| Never | A bitmap persisted on its own (snapshot at shutdown or on a timer) | After a crash it misses chunks committed after the snapshot |

The consistency rule is one-sided. A **clear bit must imply no committed row and no queued save**. A wrong "maybe present" only costs a lookup that answers `Absent`. The bit is set when the chunk's first checkpoint is **enqueued**, not when it is confirmed. It is consulted only after the resident, pending and acquiring checks. It answers nothing until it is fully built, and it is built before streams start. Memory is always rebuilt from the database, so a crash between commit and the in-memory update is harmless. Under shape C, a clear bit would only let the acquire task skip its lookup. A set bit, or an unbuilt index, falls back to the normal lookup. The start-up cost is the one real unknown. A full scan of `chunk` reads ~0.5 GB per million chunks, about 1.4 s at the ~370 MB/s single-thread scan reported on a Windows NVMe machine ([SQLite forum](https://sqlite.org/forum/info/2ea98e5e6cffb52e), secondary). An index-only scan reads ~14 to 20 MiB per million, but each row crosses sqlx's worker channel at a per-row cost nobody has published. Measure that before choosing between the covering index and region rows.

Note that `ChunkSaves::on_disk` is **not** an existence index and must not be used as one. It is session-local: it holds only chunks loaded or checkpointed in this run, so a clear entry says nothing about earlier sessions ([save.rs](../crates/game_server/src/world/save.rs), repo).

## What this report changes in the accepted S4b design

| Topic | Accepted before | Now |
|---|---|---|
| Where the lookup runs | The database answers `Found`/`Absent` on a shared reply channel; the tick drains it and spawns a decode task or a generation task | The acquire task sends its own lookup and acts on the answer itself (Luanti's order, asynchronous). The tick never drains load results |
| Load window and caps | S4b-5 owns `chunk_loads_in_flight`, `chunk_loads_per_tick` and `chunk_load_results_per_tick`, separate from the generation caps | No new caps: the `generation_*` caps count acquire tasks (lookup, then load or generate). Shape B's three settings are the documented fallback |
| Result ordering | Drained load results applied sorted by `ChunkPos` | `collect_generated`'s existing `ChunkPos` round-robin covers every outcome |
| S4b-3 reply shape | One bounded results channel; the reader `break`s when a send fails | One reply channel per load; the reader `continue`s when that reply's receiver is gone |
| Existence set | "No in-memory set of saved positions: the load is the existence check" | Confirmed by measurement. An index is deferred behind explicit triggers, with its design fixed in advance (exact bitmap, covering index, one-sided rule) |
| Spawn area | Not covered | Start-up loads or generates the pinned spawn chunks through the same decision |
| `ChunkSaves::on_disk` | Loaded chunks with a checkpoint committed or queued | Also every chunk acquired from disk; the revision is restored from blob plus journal |
| S4b-10 bench | Measures load latency later | Partly done: `chunk_loads` bench numbers recorded. Cold cache, HDD and writer concurrency remain for S4b-6/S4b-10 |

## Conclusion

The research turned an index question into a scheduling question. The database answers a lookup about 300 times faster than the tick reads the answer, so the only thing worth optimising is the quantum of the tick drain, and the cheapest way to remove a quantum is not to cross it. Engines that look heavily optimised on paper (Moonrise, vanilla since 26.3) spend their effort making misses cheap and overlapped, never on skipping them. The one engine built on SQLite like ours, Luanti, simply runs the miss where generation runs. Shape C copies that, and in doing so it also removes the reason to hold answers across ticks, which is where negative caches and indexes acquire their correctness risk.

What this changes for later steps is the threshold for adding machinery. With shape C, an index can only buy reader CPU, so the triggers for it are capacity triggers, measured as reader saturation, cold-disk misses and frame contention. Latency is no longer one of them. This also means the next thing likely to slow the fill is not persistence at all, but worldgen growing past ~5 ms per chunk once features and structures arrive. The caps were tuned at 0.1 to 0.5 ms, and the acquire metrics added here will show that shift first.

## Decisions for the owner

| # | Decision | Options | Recommended |
|---|---|---|---|
| 1 | Shape of load-before-generate | (a) acquire task per chunk on the generation pool, awaiting a per-request reply (shape C); (b) tick-side lookup window, W = 128, 64/tick, 128 results/tick, drained before `spawn_generation` (shape B); (c) B plus look-ahead and an "absent" buffer (B+) | **(a)**: one-tick latency, no new caps, nothing held across ticks. (b) is the fallback if review finds a problem with tasks awaiting the lane |
| 2 | Existence index | (a) none in S4b-5, revisit on the triggers below; (b) build it now (covering index + bitmap) | **(a)**: no measured need, and its failure mode is the worst one S4b has |
| 3 | Caps for hits | (a) hits and misses share the `generation_*` caps (a saved world fills at today's rate); (b) a separate, higher cap for hits so saved worlds fill faster | **(a)** now; (b) later if players notice. The next ceiling is the streaming window, about 3,840/s in single player |
| 4 | Names of the caps | (a) keep `generation_tasks_per_tick`, `generation_max_tasks` and `generation_results_per_tick`, and document that they count acquires; (b) rename to `chunk_acquire_*` with deprecated aliases | **(a)**: no churn in existing `server.ron` files; rename when a broader config cleanup happens |
| 5 | Transient load failure (lock held past `busy_timeout`, I/O error) | (a) retry after `chunk_load_retry_ticks`, never generate, a metric and a rate-limited `warn`; (b) give up after N tries and mark the chunk missing | **(a)**: giving up hides a saved chunk for the rest of the run |
| 6 | Saved-world fixture for `fly-bench` before S4b-6 | (a) a small `prefill_world` example in `game_server` that writes the radius-34 cylinder of a `bench-N` world as checkpoints; (b) wait for S4b-6's explored saves | **(a)**: the saved-world measurement is part of S4b-5's acceptance |
| 7 | Frame-time tolerance | (a) S4b-5's median p95 and p99 within the min–max range of three baseline runs, or ≤ +5 % of the baseline median when that range is narrower; (b) a fixed ±0.5 ms | **(a)** |

## S4b-5 implementation plan

Each branch stays under ~400 changed lines with its tests. Each updates `docs/ROADMAP.md` and, where they change, `ARCHITECTURE.md`, `GLOSSARY.md` ("acquire"), `crates/game_server/AGENTS.md`, `crates/game_persistence/AGENTS.md` and the `persistence-change` skill. No branch changes the network format. Per project memory, subagents do not compile: build one branch at a time with `CARGO_BUILD_JOBS=4`.

| Branch | Content | Files | Tests |
|---|---|---|---|
| S4b-5a Bench | Commit the existing `chunk_loads` bench and its `[[bench]]` entry; record the table above in the bench's doc comment | `crates/game_persistence/benches/chunk_loads.rs`, `crates/game_persistence/Cargo.toml` | `cargo bench -p game_persistence --bench chunk_loads` output in the PR |
| S4b-5b Per-request replies | `ChunkLoads` becomes `Clone` and holds only the request sender. `ChunkLoads::load(key) -> impl Future<Output = Result<Option<StoredChunk>, DbError>>` sends `LoadRequest { chunk, reply }`, where `reply` is an `async_channel::bounded(1)` sender. `load_blocking(key)` serves start-up. The shared results channel is removed. `serve_loads` `continue`s when a reply's receiver is gone. Shutdown closes the load queue; an in-flight `load` resolves to `DbError::Closed`. The bench moves to the new API | `crates/game_persistence/src/writer/load.rs`, `writer/load/tests.rs`, `writer.rs`, `lib.rs`, `benches/chunk_loads.rs` | **Failed before**: a load whose receiver was dropped does not stop its reader (with one reader, the next load still answers). Hit, miss, corrupt and closed answers; shutdown with loads in flight returns within its deadline; bench rerun within noise of 5a |
| S4b-5c Acquire task | The generation task becomes `acquire(pos, loads: Option<ChunkLoads>, generator)`. A pure `decide(lookup) -> Next` gives `Generate`, `Decode(stored)`, `Quarantine(err)` or `Retry(err)`. `Acquired` holds `Generated`, `Loaded { storage, message, revision }`, `Quarantined` or `Retry`. `collect_generated` integrates `Loaded` with its revision, calls `ChunkSaves::mark_on_disk`, adds quarantined chunks to the `missing` set, and puts retries in a `retry_after` map (`chunk_load_retry_ticks`). The skip predicate gains `saves.is_pending(pos)` and the retry map. No `ChunkLoads` resource (tests) means today's generate-only path. The start-up spawn area uses `load_blocking` with the same `decide` | `crates/game_server/src/world/generation.rs` (or a new `world/acquire.rs` if it passes ~400 lines), `world/save.rs`, `world/database.rs` (keep `loads`, insert the resource), `world.rs` / `startup.rs` (spawn area), `config/settings.rs` | **Failed before**: an edit survives a restart (`tests/connection.rs`: edit, stop, reopen, same block; today the chunk is regenerated). An edit near spawn survives a restart. A saved chunk is never generated (a generator stub that records its calls). A load → edit → reload sequence passes the journal check (revision restored). `decide(Err)` never generates. A corrupt row is quarantined and the streams skip it. A cancelled acquire leaves the readers serving. Stopping with acquires in flight generates nothing after the readers close |
| S4b-5d Metrics and fill tests | The counters below in `Counters`/`TickWork`/`ServerMetrics`; the deterministic fill test; the ignored, paced radius-32 fill test | `crates/game_server/src/metrics.rs`, `metrics/tests.rs`, `world/tests.rs` | See acceptance B |
| S4b-5e Saved-world fixture and docs | `examples/prefill_world.rs`: opens world `bench-N` through `open_world` and `open_world_database`, generates the radius-34, half-height-6 cylinder around the spawn chunk, and commits it as checkpoint-only `CommitTick` batches of 64 through `call_blocking`. It writes where the `game` binary looks for worlds. Plus the ROADMAP row and the ADR 0006 amendment noting decisions 1 to 4 | `crates/game_server/examples/prefill_world.rs`, `docs/ROADMAP.md`, `docs/adr/0006-*.md`, `docs/ARCHITECTURE.md`, `docs/GLOSSARY.md` | Example runs and reopens cleanly; acceptance C |

**System order within one server frame** (unchanged phases; constraints that the tests pin):

| Schedule | Systems, in order | Rule |
|---|---|---|
| `First` | `drain_replies` (writer confirmations, `ChunkSaves::on_reply`) | Confirmations clear the pending-save map before anything chooses what to acquire |
| `PreUpdate` / `FixedMain` | lightyear receive, simulation | unchanged |
| `Update` | `handle_intents` → `collect_generated` (integrates generated, loaded, quarantined and retry outcomes) → `stream_chunks` (recentre, unload messages, send) → `spawn_generation` (cancel unwanted acquires, then start new ones: not resident, not acquiring, not missing or quarantined, not pending, not in retry backoff) → `unload_idle_chunks` | `collect` before `stream` before `spawn`, all with `run_if(shutdown::running)`, exactly as today |
| `PostUpdate` | `commit_chunk_saves`, lightyear send | unchanged |

**Settings in `server.ron`** (file-only, INV-22, validated by the config layer; template regenerated with `cargo xtask config-template`):

| Setting | Default | Range | Change |
|---|---|---|---|
| `generation_tasks_per_tick` | 64 | 1–256 | Now counts acquire tasks started per tick (lookup, then load or generate) |
| `generation_max_tasks` | 128 | 1–1,024 | Acquire tasks in flight |
| `generation_results_per_tick` | 128 | 1–1,024 | Acquire outcomes integrated per tick |
| `generation_threads` | 0 (a quarter of the cores) | 0–32 | Unchanged |
| `db_read_connections` | 2 | 1–8 | Unchanged; document 1 for an HDD |
| `db_queue_capacity` | 1,024 | 16–65,536 | Also bounds the load queue; new cross-field check: must be ≥ `generation_max_tasks` |
| `chunk_load_retry_ticks` | 30 (1 s) | 1–3,600 | **New**: wait before retrying a chunk whose load failed transiently |

**Metrics to add** (server `ServerMetrics`, visible in `status.server` telemetry):

| Metric | Kind | Purpose |
|---|---|---|
| `chunks_loaded_from_disk` | counter, and per tick in `TickWork` | Hits integrated. `chunks_generated` now counts misses only |
| `chunk_loads_failed` | counter | Transient failures (retried) |
| `chunks_quarantined` | gauge | Size of the quarantine set; should stay 0 |
| `acquire_lookup_wait` | per-tick histogram: < 1 ms, 1–5, 5–33, ≥ 33 ms | Wall time from task start to the database's answer (server code, not `game_sim`, so `Instant` is allowed). Trigger T1 reads it |
| `acquire_ticks` | per-tick histogram: 1, 2, ≥ 3 ticks | Ticks from start to integration. The acceptance oracle for "no added tick" |
| burst log line | existing `chunk generation burst` | Adds the `loaded` and `generated` split |

## Acceptance criteria

All runs use a release-class build on the owner's machine with nothing else heavy running. Show each command and its output in the PR, per AGENTS.md.

**A. Load lane** (`cargo bench -p game_persistence --bench chunk_loads`, after S4b-5b). Hit and miss p99 one at a time must stay **< 1 ms** (measured 0.17 to 0.26 ms). Throughput with 64 in flight and 2 readers must stay **≥ 10,000 loads/s** (measured 11,689 hits and 15,065 misses). A result outside either bound blocks the branch until it is explained.

**B. Headless fill in ticks** (`crates/game_server/src/world/tests.rs`). The deterministic test runs one stream at radius 8, half-height 4 (1,773 chunks) on a real temporary world database, with a stub generator. After each `app.update()`, a test-only helper waits until every task started in that update is ready. That makes "every lookup answers within its tick" true by construction, so the test checks the scheduling logic, not the machine. It runs three variants in one binary: no database (today's path), a new world, and a fully saved world written by the fixture code. It asserts:

| ID | Variant | Must hold |
|---|---|---|
| B1 | No database | Ticks to fill = ⌈(N − pinned) / 64⌉ + 1, exactly (the reference) |
| B2 | New world, all misses | Ticks = B1's, exactly (shape C adds no tick); `acquire_ticks` 100 % in the 1-tick bucket |
| B3 | Saved world, all hits | Ticks ≤ B1's; **zero generator calls**; every chunk equals its saved bytes and revision |
| B4 | Half the columns saved | Zero generator calls for saved columns; ticks ≤ B1's |

The paced radius-32 variant is `#[ignore]` and paces each update at `TICK_DURATION`, with the real generator: `cargo nextest run -p game_server --release --run-ignored only fill_radius_32`. It reports ticks and wall time for B1 to B3, and must give **B2 ≤ B1 + 1 tick** and **B3 ≤ B1**, with ≥ 99 % of `acquire_ticks` in the 1-tick bucket.

**C. End to end with `fly-bench`** (single player, client view distance 32 as in the 14.1 s run). Build the baseline (the commit before S4b-5b) and S4b-5 one after the other with `cargo build -p game --profile profiling --features debug_remote`, copying each `target/profiling/game.exe` to its own name. Then run them alternately, three times each, with a fresh seed per run so that no run reopens another's world:

| ID | Run | Command |
|---|---|---|
| C1 | Baseline, new world | `cargo xtask fly-bench target/fly-bench/bin/game-base.exe --seed 301 --label base` (then 302, 303) |
| C2 | S4b-5, new world | `cargo xtask fly-bench target/fly-bench/bin/game-s4b5.exe --seed 311 --label new` (then 312, 313) |
| C3 | S4b-5, saved world | `cargo run -p game_server --release --example prefill_world -- --seed 321` (then 322, 323), then `cargo xtask fly-bench target/fly-bench/bin/game-s4b5.exe --seed 321 --label saved` |
| Compare | — | `cargo xtask fly-bench --compare target/fly-bench/fly-base-*.jsonl target/fly-bench/fly-new-*.jsonl target/fly-bench/fly-saved-*.jsonl` |

C passes when all of these hold. The C2 median fill is **≤ the C1 median + 3 %** (14.1 s gives ≤ ~14.5 s). The C3 median fill is **≤ the C1 median**, with no generation during the fill phase (`chunks_generated` unchanged until the flight leaves the prefilled cylinder). The flight-phase frame-time p95 and p99 of C2 and C3 meet decision 7's tolerance. `slow_ticks` does not rise above the baseline's, and the server's `update` phase mean is within +10 % of the baseline's. `chunks_quarantined` and `chunk_loads_failed` stay at 0.

**When to add the existence index later.** Add it only if a measurement, not an estimate, shows one of these after system order and caps have been ruled out:

| Trigger | Measured condition |
|---|---|
| T1 Lookups slow the fill | B2 > B1 + 1 tick in the paced test, or C2 > C1 + 3 %, **and** `acquire_lookup_wait` p99 > 10 ms (a third of a tick) on SSD |
| T2 Readers near saturation | The configured acquire rate (`generation_tasks_per_tick` × 30) exceeds 50 % of the bench's throughput for the configured readers, for example caps raised past ~6,000/s with 2 readers |
| T3 Cold storage | On the slowest supported disk (HDD, or cold cache after a reboot), a new-world fill is slower than the generation cap, and reader time is mostly misses |
| T4 Frame contention | Integrated `game` frame p99 regresses on new worlds, a trace attributes it to the `world-db` reader threads, and `db_read_connections: 1` does not fix it |
| T5 Another use | A feature needs "was this chunk ever saved" without loading it: map overview, pruning tool, pregeneration audit |

Before building it, measure sqlx's per-row streaming rate for `SELECT key FROM chunk INDEXED BY …` at 1 M rows. That number decides between the covering index and region rows.

## Open points

- **Fill definition.** Which event ends the 14.1 s fill (all 28,881 chunks in `VoxelWorld`, or `fly-bench`'s "mesh queue empty")? Read it from the run that produced it. If they differ, B is the authoritative server measure and C the player-facing one. A `fill_ms` field in the `fly-bench` summary would remove the ambiguity.
- **View distance in `fly-bench`.** The tool has no radius flag, so radius 32 comes from the client's settings. Pin it in the runs, or add `--view-distance`.
- **Where `game` keeps its worlds.** The `game` binary passes its own default `worlds_dir`. `prefill_world` must write there.
- **Not measured yet:** a cold cache and an HDD (A5 in the notes); loads while S4b-6's explored saves commit 64 checkpoints per tick; Windows thread-wake costs beyond what the bench already includes. Measure these in S4b-6 and S4b-10.
- **Pool FIFO wait** for a hit's continuation (estimated 3 to 16 ms) is an inference. `acquire_lookup_wait` and `acquire_ticks` will show it.
- **Spawn point on an edited spawn area.** The spawn point comes from the generated surface. If players edited the spawn column, the spawn could land inside or above a changed block. Decide whether start-up recomputes it from the loaded chunks.
- **Reader-side batching** (`json_each` over several queued keys) stays compatible with shape C, because the reader can group the requests it drains. It matters only for T3, and the S4b-10 bench sets the batch size.
- **Telemetry plumbing.** Check that new `ServerMetrics` fields reach `status.server` without changes on the client side.
