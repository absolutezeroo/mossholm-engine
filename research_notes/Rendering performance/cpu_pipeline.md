# CPU side of the chunk pipeline (client and server) and performance practice

Scope: what the CPU does between "a chunk exists on the server" and "a chunk mesh is handed to the renderer", on both sides, in the dedicated server and in the `game` binary (client + integrated server thread, ADR 0018). GPU-side rendering (draw calls, mesh allocator, culling) is out of scope.

Method: the repository code was read at commit `283ca0b` (branch `voxel/foundation`). Bevy facts come from the vendored sources in `~/.cargo/registry/src/index.crates.io-*/bevy_*-0.20.1` (file and line cited). Other engines come from their source or official docs, with the URL inline. Nothing was built or run for this note: every duration below is either quoted from the repo (`reports/Debug tooling.md`, code comments) or marked **estimate**. Claims I could not check against a source are marked **(unverified)**.

## 0. Summary

1. **The biggest remaining risk is not on the main thread. It is a shared FIFO thread pool in `game`.** The client's mesh tasks and the integrated server's generation tasks go to the same global `AsyncComputeTaskPool`. On this 16-thread machine that pool has 4 threads. Its queue is a plain FIFO with no priority (async-executor 1.14.1). The server keeps up to 128 generation tasks in flight, so a mesh task can wait behind all of them. Shader pipeline compilation also uses this pool. The fix is a dedicated generation pool owned by the server (section 3).
2. **Edits still use the hot path that was just fixed for streaming.** `ChunkMeshes::remesh_now` samples 34³ blocks through `VoxelWorld::block`, one `BTreeMap` lookup per block, on the main thread, for up to 8 chunks per edit. This is the same pattern that cost ~190 ms per frame in dev while flying. Every predicted edit and every `BlockChanged` pays it.
3. **Cheap main-thread wins, by expected value:**
   - build the Bevy `Mesh` inside the task (today `to_bevy_mesh` runs on the main thread with 3 `powf` per vertex);
   - share chunks as `Arc<ChunkStorage>` (today `Neighbourhood::collect` deep-copies up to 27 chunks per mesh job);
   - skip uniform-air and buried uniform chunks without a task;
   - check the palette, not 32,768 voxels, in `decode_chunk`;
   - turn the fixed `UPLOAD_BUDGET = 8` into a time budget.
4. **Dev builds:** give `game_voxel` and `game_worldgen` `opt-level = 3` in `[profile.dev.package.<name>]`. Make the hot sampling loops non-generic, because closures are compiled at the *calling* crate's opt-level.
5. **Method:** a reproducible fly run needs a duration in time or ticks. `game/key` counts frames, so a slower build flies a shorter distance. Keep timing thresholds out of shared CI. Add deterministic "work counter" tests instead, and optionally instruction-count benchmarks on Linux.

## 1. Client: main-thread cost per received chunk

Hot path: `world_sync::apply_world_messages` (Update, before meshing) → `MeshQueue` → `meshing::run_meshing` (Update) → `ChunkMeshes::apply`. Sizes:

- a chunk is 32³ = 32,768 voxels;
- the padded sample is 34³ = 39,304;
- a `Paletted` chunk is 4 KiB at 1 bit, 8 KiB at 2 bits, 16 KiB at 4 bits and 32 KiB at 8 bits of index data;
- a `Direct` chunk is 64 KiB (`storage.rs`, `codec.rs`).

| # | Step (file) | Thread | Cost per chunk | Notes |
|---|---|---|---|---|
| 1 | lightyear receive, reassembly and postcard deserialize of `WorldToClient::ChunkData` | main (lightyear systems) | O(bytes), ≤ 33 KiB Paletted, 64 KiB Direct; at least one copy into a `Vec` (`EncodedChunkVisitor` does `v.to_vec()`, `game_protocol/src/world.rs:121`) | Single player too: the crossbeam link carries `Bytes` packets (`lightyear_crossbeam-0.31.0/src/lib.rs:76`), so in-process messages are still serialized, fragmented and reassembled. |
| 2 | `decode_chunk` → `ChunkStorage::decode` (`codec.rs`) | main | Paletted: palette sort and dedup (≤ 256), word copy (≤ 4,096 `u64`), then a scan of **32,768 `read()`** for `IndexOutOfPalette`. Direct: 32,768 reads. | The scan is only needed when the palette length is not a power of two. With 2 or 4 entries every index is valid by construction. |
| 3 | known-block check in `decode_chunk` (`world_sync.rs:58`) | main | **32,768 `chunk.get()`** | The `ponytail` comment already estimates ~0.1 ms in release. For `Paletted`, checking the ≤ 256 palette entries is equivalent. Only `Direct` needs the scan. |
| 4 | `insert_chunk` (BTreeMap), `revisions.held` (HashMap), `predicted.chunk_replaced`, `queue.chunk_loaded` | main | O(log n), plus 27 `BTreeSet` inserts and 54 `HashMap` removes | Cheap. |
| 5 | `MeshQueue::next_ready` | main | **O(pending) scan per pop** (`min_by_key` over the `BTreeSet`), plus `neighbours_ready` = 27 `VoxelWorld::block` lookups | Every chunk arrival re-queues 27 chunks, and a not-ready chunk is dropped and re-queued by the next neighbour. So a chunk is evaluated up to ~27 times before it is ready: **~27 × 27 = 729 lookups per chunk amortized**, plus pending × pops distance computations per frame. Fine in release, multiplied in dev. |
| 6 | `Neighbourhood::collect` (`mesher.rs:27`) | main | 27 lookups + **27 deep `ChunkStorage::clone()`**: 0 B for Uniform, 4–32 KiB Paletted, 64 KiB Direct, plus a `Vec` allocation each | With ~15 tasks per frame (cores − 1) on 4-bit terrain: about 15 × 27 × 16 KiB ≈ 6.5 MiB copied and ~800 allocations per frame (**estimate**). Arc removes all of it. |
| 7 | task: `PaddedChunk::sample` (39,304 × `Neighbourhood::block`) + `mesh_naive` (32,768 voxels × 6 faces × AO) | async pool | off the main thread | But see section 3: the queue in front of it is shared with the server. |
| 8 | `take_uploads` | main | collects and sorts **all** finished meshes, O(F log F) per frame | Fine. |
| 9 | `neighbours_ready` again, then `to_bevy_mesh` (`chunks.rs:161`) | main | per vertex: `Color::srgb_u8(..).to_linear()` = **3 `powf`** (`bevy_color-0.20.1/src/srgba.rs:212`), plus 2 new `Vec`s and moves of 7 arrays | A surface chunk has thousands to tens of thousands of vertices (**estimate**). The tint depends only on `BlockId`, so a 256-entry linear-tint table or building the `Mesh` in the task removes it. |
| 10 | `Assets<Mesh>::add` / `insert`, `commands.spawn((Mesh3d, Transform, MeshMaterial3d))` | main | O(1) plus an entity spawn | `RenderAssetUsages::RENDER_WORLD` makes extraction **move** the data, not clone it (`bevy_render-0.20.1/src/render_asset.rs:349-364`, `take_gpu_data`). Already correct. |
| 11 | `ChunkUnload` → `remove_chunk` + despawn | main | O(log n) | Fine. |
| 12 | **edit path**: `remesh_now` (`chunks.rs:69`), called for each of up to 8 chunks from `chunks_to_remesh` by `player/control.rs:325` (prediction) and `world_sync.rs:230` (`BlockChanged` / `EditAck`) | main, synchronous | per chunk: **39,304 `BTreeMap` lookups** (`PaddedChunk::sample(pos, \|p\| block_or_air(world, p))`) + `mesh_naive` + `to_bevy_mesh` | This is the lookup pattern that cost ~190 ms per frame in dev in the "First finding" trace (`reports/Debug tooling.md`). An edit at a chunk corner pays it 8 times in one frame. Expect a visible hitch per edit in dev, and a smaller one in release (**estimate**, not measured). |

Doc drift to fix when this is touched: ADR 0014, consequences (line 67), still says the main thread copies the 34³ sample. Since `283ca0b` it copies 27 chunks and the task samples.

## 2. Server: main-thread cost per chunk

| Step (file) | Thread | Cost | Notes |
|---|---|---|---|
| `spawn_generation` (`world/generation.rs`) | server main | ≤ `SCAN_PER_STREAM` (1,024) queue entries per stream × 3 lookups, sort and dedup of the wanted set, then a task spawn | Bounded. |
| generate + `compact` + `encode` (+ compression at S4) | async pool | off the tick | The worldgen bench says 0.1–0.5 ms per task in release (code comment). |
| `collect_generated` | server main | `round_robin` collects **all** task keys into a `Vec` every tick (≤ 128), then 2 `BTreeMap` inserts per result | Fine. |
| `stream_chunks` → `ClientChunks::set_centre` (`client_state.rs:123`) | server main | on every chunk crossing per player: `Interest::wanted` **builds and sorts the whole cylinder**, O(N log N), plus `retain` over the client map | Default N = 1,773: negligible. At the config ceilings (`MAX_STREAMING_RADIUS = 32`, `MAX_HALF_HEIGHT = 16`), N ≈ π·32²·33 ≈ 106,000 positions sorted per crossing per player: milliseconds (**estimate**). See the precomputed offset table in section 6. |
| `next_messages` | server main | `message.clone()` per send: ≤ 33 KiB (64 KiB Direct) `memcpy` plus an allocation, per recipient | Already listed as an S3 deviation in ADR 0014 (`Arc<[u8]>` planned). Bounded by the byte budget: 256 KiB per tick by default. |
| lightyear send (serialize, fragment, reliable bookkeeping) | server main | O(bytes) | Internals not measured **(unverified cost)**. |
| edit: re-encode the cached `ChunkData` (`edit.rs:246`) | server main | ≤ 33 KiB per accepted edit | Rate-limited by `EditLimits`. Fine. |
| stale generation tasks | async pool | a task keeps running after its chunk stops being wanted (ADR 0014 S3 deviation) | When flying, these tasks burn pool time. In `game` that is the client's pool too (section 3). |

Server conclusion: per-chunk main-thread work is small and bounded. The server's real cost on the client is pool contention.

## 3. Thread pools in one process (`game` binary)

### Verified facts (Bevy 0.20.1 sources)

- The three pools are **process-global `OnceLock` statics** (`bevy_tasks-0.20.1/src/usages.rs:2-30`, `get_or_init`). `TaskPoolPlugin::build` calls `TaskPoolOptions::create_default_pools`, which calls `get_or_init` (`bevy_app-0.20.1/src/task_pool_plugin.rs:33-40, 160-255`). So **the first app built decides the sizes.** In `game` the client app is built first (`integrated.rs`: "Build the client app first (logging, task pools)"). The server's `MinimalPlugins` (`startup.rs:35`) then contains a `TaskPoolPlugin` whose options are silently ignored.
- Default sizing (`task_pool_plugin.rs:114-145` and the `get_number_of_threads` formula at lines 71-91):
  - IO: 25 % of cores, clamped to 1..=4;
  - AsyncCompute: 25 % of cores, clamped to 1..=4;
  - Compute: the rest, at least 1.

  `available_parallelism` here is 16 (`nproc`), which gives **IO 4, AsyncCompute 4, Compute 8**. Add the client main thread, the render thread (pipelined rendering spawns its own thread, `bevy_render-0.20.1/src/pipelined_rendering.rs:181`) and the integrated server thread: 19 runnable threads on 16 logical CPUs.
- **Both apps' system executors share `ComputeTaskPool`** (`bevy_ecs-0.20.1/src/schedule/executor/multi_threaded.rs:274`), so client and server systems compete for its 8 threads.
- The pool executor is `async_executor::Executor` (`bevy_tasks-0.20.1/src/executor.rs`). Every scheduled task is pushed to **one global FIFO `ConcurrentQueue`** (`async-executor-1.14.1/src/lib.rs:352-360`), with work stealing between workers but **no priority**.
- Shader pipeline creation also runs on `AsyncComputeTaskPool` (`bevy_render-0.20.1/src/render_resource/pipeline_cache.rs:1068`), as does the debug screenshot PNG encode.

### Consequences for our code

- `MeshQueue::default` allows "cores − 1" = 15 mesh tasks in flight, but only 4 threads run them. The order "nearest first" is decided when a task is **spawned**. After that, the FIFO decides, so a burst of 15 queued tasks cannot be re-prioritised when the player turns or moves.
- In `game`, `spawn_generation` can have `DEFAULT_GENERATION_MAX_TASKS = 128` tasks queued in the **same** FIFO. A mesh task spawned after them waits for all of them to finish. In release at 0.1–0.5 ms each over 4 threads, that is roughly 3–16 ms of extra latency. In dev, where `game_worldgen` is at opt-level 0, it can be much more (**estimate**). This adds terrain pop-in latency rather than main-thread frame time, but it scales badly with flight speed.

### Options

1. **A dedicated generation pool (recommended).**
   - The server owns a `GenerationPool(TaskPool)` resource, built with `bevy::tasks::TaskPoolBuilder::new().num_threads(n).thread_name("worldgen".into()).build()`. The API is public: `bevy_tasks-0.20.1/src/lib.rs:98` and `task_pool.rs:54-76`; `thread_num()` is at line 232.
   - Spawn generation there instead of on `AsyncComputeTaskPool::get_or_init`.
   - `n` is a server setting (INV-22), for example `generation_threads`, with a default of about `available_parallelism / 4`, at least 1.
   - Same code in the dedicated server and in `game`, as ADR 0018 wants. Each pool then has its own FIFO, so client meshing never waits behind generation.
   - Thread count is the only knob. Lowering OS thread priority would need a third-party crate in `on_thread_spawn` **(unverified, not needed now)**.

   Veloren does the equivalent with named job classes over one rayon pool. `SlowJobPool::configure("CHUNK_GENERATOR", |n| n / 2)` caps a job name to a share of the threads, and "At least 1 job of a configuration is allowed to run if global limit isn't hit" (https://docs.veloren.net/veloren_common/slowjob/struct.SlowJobPool.html). Luanti uses separate thread groups: emerge threads for generation (`num_emerge_threads`) and mesh threads on the client (`mesh_generation_threads`, automatic = `min(3, cores / 4)`) (https://raw.githubusercontent.com/luanti-org/luanti/master/src/client/mesh_generator_thread.cpp, https://raw.githubusercontent.com/luanti-org/luanti/master/minetest.conf.example).
2. **Size the client's in-flight cap from the pool, not from the cores:** `AsyncComputeTaskPool::get().thread_num()` (+1 or 2 so a thread never idles). Then priority is decided at pop time, where it can follow the player.
3. **`TaskPoolOptions` for `game`:** pass a custom `TaskPoolPlugin` in the client's `DefaultPlugins` (for example AsyncCompute `percent` 0.375 and `max_threads` 6, Compute the rest). This works only because the client app is built first, so document that ordering where it is set. It does not fix the shared FIFO, so it complements option 1 rather than replacing it.
4. **Cancel stale generation:** when a centre change drops a chunk from every stream's queue, drop its `Task`. Dropping an `async_task::Task` cancels it; the repo already relies on this in `MeshQueue`. A task that is already running finishes its current poll, and our tasks are a single synchronous poll, so only queued tasks are saved. That is still the bulk under a 128-deep queue.

## 4. Techniques used elsewhere (verified in sources)

| Engine | What it does | Source |
|---|---|---|
| Veloren (client) | Mesh jobs on the shared slow-job pool (`"TERRAIN_MESHING"`). The in-flight cap depends on cores: `n < 4 → 1`, `n < 8 → n − 3`, else `n − 4`. The next job is picked as the nearest to the focus position, ties by `started_tick`. Stale results are discarded on arrival (`response.started_tick <= todo.started_tick`); running jobs are not cancelled. **Uploads are time-scaled**: `CHUNKS_PER_SECOND = 240.0`, `recv_count = dt * 240 + overflow`. Jobs receive `Arc<TerrainChunk>`. | https://docs.veloren.net/src/veloren_voxygen/scene/terrain/mod.rs.html (lines ~1040-1165, 250) |
| Veloren (server) | Chunk serialization runs as a SlowJob outside the tick and is picked up by `chunk_send` on a later tick. | https://docs.veloren.net/veloren_server/chunk_serialize/index.html |
| Luanti (client) | The mesh queue is FIFO with an "urgent" lane: if any urgent entry exists, non-urgent ones are skipped. Duplicate requests are **merged** into the existing queue entry (`q->urgent \|= urgent; q->retrieveBlocks(...)`). Neighbour-triggered updates of air blocks are skipped (`checkSkip`). Workers get a **copy** of the voxels (`block->copyTo(data->m_vmanip)`) while ref-counting the source blocks. `client_mesh_chunk = 2` meshes 2³ map blocks together. `mesh_generation_interval` throttles updates "to reduce jitter". | https://raw.githubusercontent.com/luanti-org/luanti/master/src/client/mesh_generator_thread.cpp, https://raw.githubusercontent.com/luanti-org/luanti/master/minetest.conf.example |
| Luanti (server) | `max_simultaneous_block_sends_per_client = 50`. `block_send_optimize_distance = 4` ("aggressively optimize which blocks are sent"). `server_side_occlusion_culling = true` ("can reduce the number of blocks sent to the client by 50-80%"). Per-player emerge queue caps `emergequeue_limit_generate = 150`, total 1,200. | same `minetest.conf.example` |
| Sodium (Minecraft) | **Time budgets, not counts.** The build collector gets `builder.getTotalRemainingDuration(averageFrameDuration)`. The upload budget is `max(averageFrameDuration * 0.3, MIN_UPLOAD_DURATION_BUDGET)`, capped by staging-buffer size. Per-task cost comes from online estimators (`jobDurationEstimator`, `meshTaskSizeEstimator`, `jobUploadDurationEstimator`) fed with measured durations. The average frame time is an EMA (0.05). Rebuilds within 16 blocks are flagged `IMPORTANT` and may be built blocking (a defer-mode setting), and only visible sections are taken from the important lists. Note that the source has `MIN_UPLOAD_DURATION_BUDGET = 10_000_000L; // 2ms`: the value is 10 ms in ns and the comment says 2 ms. | https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/RenderSectionManager.java |
| Vintage Story | Official "Chunk upload rate limiter" slider (0–8) that "Limits rate at which world rendering data is sent to the GPU". Dirty chunks are retessellated on a background thread. | https://wiki.vintagestory.at/Settings, https://wiki.vintagestory.at/index.php/Framerate_and_Performance |
| C2ME | "Concurrent chunk management engine": parallel generation, I/O and loading. The README gives no scheduling details, so it is not useful to us beyond the principle. | https://github.com/RelativityMC/C2ME-fabric |
| Bevy 0.20.1 | `RenderAssetBytesPerFrame::new(max_bytes)`: a soft per-frame cap on CPU→GPU asset bytes. Whole assets only; it stops after the first asset that exceeds the cap. `RenderMesh` implements `byte_len`, so meshes take part. | `bevy_render-0.20.1/src/render_asset.rs:505-560`, `src/mesh/mod.rs:223` |

How these map to our code:

- **Time-sliced budgets:** measure the main-thread time of integration (upload, apply, spawn) with `Instant` (allowed in `game_client`, not in `game_sim`). Stop at a budget in ms, and keep a per-item EMA estimate so the last item fits (Sodium). Use Veloren's "per second × dt" as a floor so a slow frame still makes progress. The budget is a client setting (INV-22).
- **Priority:** distance first (we do this). Add the **view direction** as a cheap bonus, for example a penalty for chunks behind the camera's forward vector. Sodium only promotes *visible* sections. The server could do the same with the validated yaw: the server still chooses (INV-18). **(Design proposal, not measured.)**
- **Stale work:** we already cancel by dropping the `Task` (better than Veloren). The server side is missing (section 3, option 4).
- **Merging duplicate requests:** the `BTreeSet` already deduplicates (as Luanti does).

## 5. Data structures

### `BTreeMap<ChunkPos, ChunkStorage>` (`game_sim::VoxelWorld`)

- std documents B − 1 to 2B − 1 keys per node with **linear search** inside nodes: "searching for a random element is expected to take B * log(n) comparisons … In practice, however, performance is excellent" (https://doc.rust-lang.org/std/collections/struct.BTreeMap.html). Iteration is in key order, which is what INV-05 needs.
- The hot cost was never the map itself. It was calling it 39,304 times per chunk on the main thread at opt-level 0. With sampling off the main thread, only `remesh_now` (section 1, row 12), `neighbours_ready` and collision still do per-block lookups.
- **Recommendation: keep `BTreeMap` in `VoxelWorld`** and remove the per-block uses:
  - `remesh_now` goes through `Neighbourhood`;
  - collision and raycast can memoize the last `(ChunkPos, &ChunkStorage)` (**design proposal**).
- A hashed map is blocked in `game_sim` by `clippy.toml` (`disallowed-types`). Keeping it legal would need a fixed hasher plus a rule never to iterate it. That is not worth an INV-05 exception without a profile showing the map.
- Client-only alternative if profiles ever show lookups: a **ring array (clipmap)** of `Option<Arc<ChunkStorage>>` indexed by `rem_euclid(pos, size)`. Azalea's Minecraft client uses one for its render-distance-limited storage (`index_from_chunk_pos` uses `rem_euclid(.., view_range)`, storage `Box<[Option<Arc<RwLock<Chunk>>>]>`, https://docs.rs/azalea-world/latest/src/azalea_world/chunk/partial.rs.html). It is O(1) and its iteration order (by index) is deterministic. It does not fit the server, whose world has many centres.

### `Arc` for shared storage

Store `Arc<ChunkStorage>` in `VoxelWorld`:

- `Neighbourhood::collect` becomes 27 refcount increments instead of up to 27 × 64 KiB copies;
- edits use `Arc::make_mut`, which clones only if another `Arc` (a running mesh task) still holds the chunk. That is exactly the "snapshot for the task, fresh copy for the edit" semantics we need ("If there are other Arc pointers to the same allocation, then make_mut will clone the inner value … clone-on-write", https://doc.rust-lang.org/std/sync/struct.Arc.html#method.make_mut);
- on the server, the same `Arc` can feed a later persistence or compression task without a copy. Veloren hands `Arc<TerrainChunk>` to mesh jobs (row above).

Equality and `Clone` of `VoxelWorld` stay deterministic. The `pub` API changes only in signatures (`chunk()` returns `&ChunkStorage` through `Deref`, `insert_chunk` takes `Arc` or wraps it).

### Palette access speed

`ChunkStorage::get` costs a `match`, a variable shift and mask, and a palette index per voxel. That is fine for sparse access. For meshing, add a **bulk unpack** in `game_voxel`, for example `ChunkStorage::unpack_into(&mut [BlockId; CHUNK_VOLUME])`, which walks the `u64` words sequentially with `64 / bits` indices per word and fills Uniform with `fill()`. Then build `PaddedChunk` from the centre's unpacked array plus the 26 neighbours' border planes, instead of 39,304 `Neighbourhood::block` calls. Expected to be several times faster (**estimate**: needs the divan bench the `game_voxel` AGENTS.md asks for).

### Fast paths for empty or buried chunks

`game_worldgen` returns `ChunkStorage::Uniform(AIR)` and `Uniform(stone)` early for sky and deep chunks (`game_worldgen/src/lib.rs:188-219`). Today each still costs:

- a `chunk_loaded` with 27 queue entries;
- a wait for 26 neighbours;
- 27 copies;
- a task that loops over 32,768 voxels to find nothing.

Two rules give the same result as `mesh_naive`:

- **Uniform(AIR)** produces an empty mesh whatever the neighbours are, because `mesh_naive` skips air blocks. Do not spawn a task and do not wait for neighbours; just make sure no mesh entity exists. Only `AIR` qualifies: a uniform water or glass chunk shows faces against its neighbours.
- **Uniform(b) with b `OPAQUE`, and all 6 face neighbours Uniform `OPAQUE`** produces an empty mesh, because faces are emitted only where the front block is not opaque. It is conservative: other buried chunks still go through the mesher and come out empty.

Count them with a diagnostic (`client/mesh/skipped`) before and after. The share of uniform chunks in a default R = 8, H = 4 cylinder is probably large, but **unmeasured**.

### Server AOI ordering without sorting

The `Interest::wanted` order key `(distance_squared(centre, pos), pos)` is **translation invariant**. The distance depends only on `offset = pos − centre`. Lexicographic order is preserved when the same vector is added to both sides, given no overflow, which the world bounds already guarantee. So sort the cylinder's **offsets** once per `Interest` (at startup or on a config change). Each recentre then becomes an O(N) `map(|o| centre + o).filter(is_in_world)` with the exact same deterministic order. Proptest it against the current `wanted`.

## 6. Dev-build performance

Verified:

- Cargo precedence, first match wins: `[profile.dev.package.<name>]` > `[profile.dev.package."*"]` (**non-workspace members only**) > `build-override` > `[profile.dev]`. `panic`, `lto` and `rpath` cannot be overridden per package (https://doc.rust-lang.org/cargo/reference/profiles.html). Our root `Cargo.toml` sets only `package."*" = 3`, so every workspace crate is at opt-level 0.
- Bevy's official setup recommends `[profile.dev] opt-level = 1` for your own code and `package."*"` at 3: "Enable a small amount of optimization in the dev profile". It also recommends `bevy/dynamic_linking` as "the most impactful compilation time decrease", and Cranelift for your own code on nightly only (https://bevy.org/learn/quick-start/getting-started/setup/). We are on a pinned stable toolchain (1.100), so Cranelift is out.
- Generic code is compiled in the crate that **instantiates** it: "all monomorphized (specialized) functions from Crate A appear within a single codegen unit for Crate B" (https://rustc-dev-guide.rust-lang.org/backend/monomorph.html). So `PaddedChunk::sample(pos, |p| hood.block(p))` and `Neighbourhood::collect(pos, |p| ..)` are compiled at **`game_client`'s** opt-level, whatever `game_voxel` uses. Non-generic functions (`mesh_naive`, `ChunkStorage::get`, `Neighbourhood::block`) use `game_voxel`'s level.

Recommendation:

```toml
# Hot, pure, rarely edited crates: fast in dev, still with debug assertions and overflow checks.
[profile.dev.package.game_voxel]
opt-level = 3
[profile.dev.package.game_worldgen]
opt-level = 3
```

- Add non-generic entry points in `game_voxel` for the hot loops, for example `PaddedChunk::from_neighbourhood(&Neighbourhood)` and `mesh_neighbourhood(..)`, so all of meshing runs at `game_voxel`'s level.
- `game_sim` (physics on a handful of blocks per tick) does not need it now. Consider `opt-level = 1` workspace-wide (Bevy's advice) only if other hot spots appear: it slows every incremental build and degrades stepping in a debugger.
- Trade-off: optimizing a crate makes its own rebuild slower, and dependents rebuild anyway when it changes. Measure before and after with `cargo build --timings` (report in `target/cargo-timings/cargo-timing.html`, https://doc.rust-lang.org/cargo/reference/timings.html) and put both numbers in the PR. The repo's own rule still holds: judge frame pacing in release or `profiling`, and use dev to find hot spots.

## 7. Performance methodology

### Budgets (extend the `performance-profiling` skill)

- Client frame: 16.6 ms, p99 < 20 ms (already in the skill).
- **Chunk integration on the main thread** (apply world messages, mesh upload, spawns): a time budget per frame, a client setting. Starting point: 2 ms. Sodium uses 30 % of the average frame for uploads; Veloren uses 240 chunks/s.
- Mesh job latency (spawn → task start) and chunk latency (received → mesh visible): report p95. These expose the FIFO contention from section 3, which frame time alone hides.
- Server tick: p99 < 16 ms (skill). Generation queue wait.

### Metrics to add (Bevy diagnostics, so they flow into the `game/telemetry` JSONL for free)

- `client/chunks/apply_ms`;
- `client/mesh/main_ms` (`run_meshing` main-thread part);
- `client/mesh/wait_ms` (task spawn → first poll: wrap the future to stamp its start);
- `client/mesh/skipped`;
- `client/decode_ms`.

Server, step D4: `server/tick_ms`, `server/gen/in_flight`, `server/gen/wait_ms`.

### A reproducible fly benchmark

- **Pitfall:** `game/key {frames}` holds keys for N **frames** (skill `debug-running-game`), and movement integrates per **tick** (30 Hz). A build at 120 FPS flies half as far as a build at 60 FPS for the same request, so A/B runs would load different terrain. Add a `ms` or `ticks` duration to `game/key`, or a scripted path. `game/teleport` is planned at D4, server side.
- **Procedure:**
  1. Fixed `VOXEL_SEED`, fresh world.
  2. `cargo run -p game --profile profiling --features debug_remote`. `profiling` = release + symbols; never `--features dev`.
  3. Start telemetry at 100 ms. Double-tap Space to fly, wait 1 s.
  4. Hold `KeyW` + `ShiftLeft` for a fixed time.
  5. Stop telemetry and compute offline: mean, p50, p95 and p99 of frame time; worst frame; chunks meshed per second; the `client/mesh/wait_ms` p95.
- Script it once, std-only, as `cargo xtask fly-bench --runs 3` (xtask is std only: the debug channel is plain HTTP/1.1 over `TcpStream`). It prints one JSON summary per run.
- **Comparing builds:** run alternately (A B A B A B) on an idle machine. Report the median of the 3 runs and the spread, and keep a change only if the gain exceeds the spread (the skill's "3 measurements" rule).
- Also run the two-process setup (`game_server` + `game_client`) once. The difference from `game` isolates the cost of sharing the CPU in single player.
- For a hot spot, one Chrome trace per run (`bevy/trace_chrome`, viewable in Perfetto). Tracy's Compare view diffs two traces ("you can compare the spans between both of them by clicking the Compare button", https://raw.githubusercontent.com/bevyengine/bevy/v0.17.0/docs/profiling.md; that file is from 0.17, check the 0.20 feature names before use).
- **Headless variant for CI:** the in-memory client + server tests (`game_server/tests/connection.rs`, `game` end-to-end test) can drive a scripted player path without a window and assert **work counts**, not times: tasks spawned, chunks skipped, bytes cloned per frame.

### What to put in CI

- **No wall-clock thresholds on shared runners.** The `performance-profiling` skill already says benches are noisy there.
- Keep compiling the benches: `cargo clippy --workspace --all-targets` already covers `benches/`. Add the `game_voxel` divan benches that the crate's AGENTS.md requires for any meshing or storage change: decode, unpack, `PaddedChunk` build, `mesh_naive` on typical, full and checkerboard chunks.
- **Deterministic structural tests** (cheap, never flaky), for example:
  - a uniform-air chunk spawns no task;
  - `Neighbourhood::collect` does not deep-copy (`Arc::strong_count`);
  - `Interest::wanted` from the offset table equals the sorted version (proptest).
- **Optional:** instruction-count benchmarks with Gungraun, formerly iai-callgrind, version 0.20.1. It uses Valgrind or Linux perf and is "suitable to run in environments like a CI", but "cannot be run on Windows" (https://docs.rs/crate/gungraun/), so it would only run in the ubuntu CI job, not on the developer's machine. compiler-builtins runs such benches in CI with a `--callgrind-limits=ir=5.0%` threshold (https://github.com/rust-lang/compiler-builtins/pull/1033/files, seen through a search snippet only, **(unverified detail)**). CodSpeed supports divan but is an external SaaS with a token: out unless the developer wants it.
- divan options useful locally: `threads` (contention benches), `counters` (bytes or items per second), `sample_count`, `min_time` (https://docs.rs/divan/latest/divan/attr.bench.html). divan does not document saving or comparing baselines, so compare by running both builds alternately.

## 8. Prioritized recommendations for our code

Each item is one small PR, in this order. Before/after numbers come from the fly benchmark (in release or `profiling`) or from a divan bench.

1. **Dedicated generation `TaskPool` on the server** (setting `generation_threads`), plus a client in-flight cap from `AsyncComputeTaskPool::get().thread_num()`. Removes the shared FIFO in `game` (section 3). Low risk, small diff. Test: a blocking generator does not delay a mesh task (headless).
2. **`remesh_now` through `Neighbourhood`**, and the edited chunks meshed in parallel within the frame. For example `ComputeTaskPool::get().scope(..)` over the ≤ 8 chunks, which keeps "chunk and neighbours change in the same frame" while using all cores: Sodium's blocking build of `IMPORTANT` nearby rebuilds. This removes the per-edit hitch (section 1, row 12).
3. **Build the Bevy `Mesh` in the task.** `Mesh` is an `Asset`, so `Send + Sync`; precompute linear tints per `BlockId` once when appearances load. The main thread then only does `Assets::add` or `insert` and spawns.
4. **Uniform fast paths:** air → no task and no neighbour wait; buried opaque → empty. Add a `client/mesh/skipped` diagnostic.
5. **`Arc<ChunkStorage>` in `VoxelWorld`** with `make_mut` for edits. `Neighbourhood::collect` stops copying. Touches `game_sim`, `game_client` and `game_server`: one focused PR, determinism unchanged.
6. **Dev profile:** `opt-level = 3` for `game_voxel` and `game_worldgen`, and non-generic meshing entry points in `game_voxel`. Measure compile time with `--timings`.
7. **`decode_chunk`:** check palette entries instead of 32,768 voxels (Paletted), and skip the index scan for power-of-two palettes. Needs a `game_voxel` accessor, already planned in the `ponytail`.
8. **Time-budgeted upload** (ms budget plus EMA per-item estimate, with a chunks-per-second floor) replacing `UPLOAD_BUDGET = 8`. Optionally `RenderAssetBytesPerFrame` as a GPU-side safety net. Add a view-direction bonus in `next_ready` and replace its O(pending) scan with a heap rebuilt on chunk change.
9. **Server:**
   - cancel stale generation tasks on recentre;
   - `wanted` from a precomputed offset table;
   - `Arc<[u8]>` or `bytes::Bytes` payloads (already planned at S4).

   Only (a) matters at the default settings.
10. **Methodology:** a duration in ms or ticks for `game/key`, `cargo xtask fly-bench`, the new diagnostics, and the divan benches in `game_voxel`. Gungraun later, if regressions slip through.

## 9. Open questions and unverified points

- Real share of uniform chunks in a streamed cylinder, vertex counts per chunk, and the actual `to_bevy_mesh` time: not measured (no build allowed for this note).
- lightyear 0.31's per-message CPU cost (serialize, fragment, reliable resend bookkeeping) for 33 KiB messages: not read.
- Whether Bevy 0.20's `MeshAllocator` copy on the render thread becomes the next bottleneck once the main thread is clean: left to the GPU-side research.
- The Sodium `MIN_UPLOAD_DURATION_BUDGET` comment and value disagree (2 ms vs 10 ms in ns): the code as written is what runs.
- Thread priority control for generation threads: not researched.
