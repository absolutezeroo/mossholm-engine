# View distance 32: what scales with the chunk count, and why it hitches

Scope: the owner reports that at a view distance of 32 chunks (F3+F, single player = client + integrated server in one process) the game is "full of micro-freezes", while 8 chunks is smooth (release: ~6 ms frames, worst ~7 ms). This note lists every piece of work whose cost grows with the number of loaded, streamed, queued or drawn chunks, says when it runs (per client frame, per server tick, per chunk crossing), estimates it at R = 8 and R = 32, ranks the likely hitch causes, and proposes a staged fix plan. A second part (section 5) answers the owner's addendum on view-direction techniques, occlusion and LOD.

**Status (2026-12-10): stages 1, 2, 3, 4 and 6 of §4 implemented** (commits after `c6a8eee`; summary and measurement plan in `reports/Rendering performance.md`, section "View distance scaling"), not built nor measured yet. Stage 2's unloads for a one-chunk move look at the ring left behind (the full sweep only for teleports and new cylinders); stage 1 decodes on the main thread but checks the palette instead of the voxels (no off-thread decode); stage 6 caps table builds (one per tick, 16 MiB in all) after a security review. Stages 5 and 7 remain.

Method: code read on branch `voxel/foundation` (after `3674301`). Bevy facts from the vendored `bevy_*-0.20.1` sources in the local cargo registry. **Nothing was built or run**: every duration is an **estimate** unless quoted from `reports/Rendering performance.md` or a code comment. Unverified claims are marked **(unverified)**. Read together with `cpu_pipeline.md` and `render_pipeline.md` in this folder, which this note does not repeat.

## 0. Summary

- The hitches are most likely **bursts of main-thread work in single frames**, not a higher steady cost. At R = 32 the client is streaming almost all the time while it moves, and each server tick delivers up to a window of 32 chunks in **one** client frame. Each chunk then costs a full decode scan, a full known-block scan and a 27-neighbour readiness re-check that is redone up to 27 times. Each chunk crossing also delivers ~620 `ChunkUnload`s in **one** frame.
- At R = 8 the same bursts exist, but they stop about 0.2 s after a crossing (153 new chunks). At R = 32 a crossing brings 585 new chunks, so ~0.6 s of bursts per crossing at best. When flying, or after a turn, the bursts never stop. The steady per-frame O(N) work (diagnostics, map walks) adds 0.5–1 ms on top.
- The server's per-crossing O(N log N) rebuild (~38 k cells visited, ~29 k sorted, ~29 k map lookups: **~5–10 ms estimate**) runs on the server thread. It does not stall the client frame directly, but it shares the global task pools and delays that tick's sends.
- Throughput at R = 32 is bounded by the window (32 chunks per ack round trip, ~960 chunks/s at best) and the byte budget (256 KiB per tick, 7.5 MiB/s). Filling the 28,881-chunk cylinder takes **~30 s at best, ~60 s if mostly paletted**. Meshing (8 tasks in flight) and uploads (≤ 32 per frame) are not the limit in release.
- **Fix order**: (1) spread and shrink the client's arrival and unload work (inbox with a time budget, decode off-thread, incremental neighbour counters, a heap instead of a full sort); (2) make the server's recentre incremental (precomputed offset table, cursor); (3) remove the per-frame O(N) diagnostics; (4) tune the mesh allocator; then (5) raise the window and byte budget, which is safe only after (1); (6) view-direction ordering; (7) a far-field LOD, the real long-term fix for R = 32.

## 1. Sizes at R = 8 and R = 32

H = 4 (9 layers) in both cases. Disc column counts are exact Gauss circle values (N(8) = 197 is confirmed by `interest.rs` test `default_cylinder_size`). The others are rounded from πr² **(estimate ±0.3 %)**.

| Quantity | Formula | R = 8 | R = 32 | Ratio |
|---|---|---|---|---|
| Sent cylinder (`Interest::wanted`) | N(R) × 9 | 1,773 | ~28,900 | 16× |
| Cells visited by `wanted()` | (2R+1)² × 9 | 2,601 | 38,025 | 15× |
| Retained cylinder (unload bound) | N(R+2) × 13 | ~4,100 | ~47,100 | 11× |
| Chunks the client holds (walking on flat ground, 9 layers) | ≈ N(R+2) × 9 | ~2,850 | ~32,600 | 11× |
| Drawn region (`Interest::drawn`, R−2, 7 layers) | N(R−2) × 7 | 791 | ~19,750 | 25× |
| Chunk mesh entities (non-empty, ~1.5–2.5 per drawn column, **estimate**) | | ~170–280 | ~4,200–7,000 | 25× |
| New chunks per axis crossing | ≈ (2R+1) × 9 | 153 | 585 | 3.8× |
| `ChunkUnload` per axis crossing (ring of R+2) | ≈ (2R+5) × 9 | 189 | 621 | 3.3× |
| Terrain vertices (measured ~0.8–1 M at R = 8, P1/G0 reports; × drawn ratio) | | ~1 M | ~20–25 M **(estimate)** | 25× |
| GPU vertex + index bytes (24 B/vertex + 1.5 × 4 B indices) | | ~30 MB | ~600–750 MB **(estimate)** | 25× |
| Fill time at ~960 chunks/s (window bound) | | ~1.9 s | ~30 s | 16× |

A diagonal crossing (x and z in the same tick, or close together) is ~1.4× the axis numbers.

## 2. Inventory: work that grows with chunk count

Legend for "Hitch?": **B** = a burst in one frame or tick (a likely hitch), **S** = a steady per-frame cost (lowers the frame rate, no spike), **F** = only during the initial fill or a radius change.

### 2.1 Client main thread

| # | Where | When | Cost R = 8 → R = 32 | Hitch? | Notes and fix |
|---|---|---|---|---|---|
| C1 | `net/world_sync.rs:44` `decode_chunk`: `ChunkStorage::decode` (palette check, then **32,768 reads** for `IndexOutOfPalette` when the palette is not a power of two), then `:60` **32,768 `chunk.get()`** known-block scan | per `ChunkData`, all of a tick's chunks in **one frame** (`receiver.receive()` drains everything) | ~50–100 µs per paletted chunk (`ponytail` comment: ~0.1 ms for the scan alone). A window of 32 per tick → up to **~2–3 ms in one frame** if most are paletted. Uniform chunks cost ~0 | **B**, and its frequency grows with R: bursts last ~4× longer per crossing and ~16× longer for the fill | Check the palette, not the voxels (≤ 256 entries). Decode on the `AsyncComputeTaskPool` and insert the next frame. Cap decoding per frame with an inbox and a time budget. The ack can still count chunks *received* (see §4.1) |
| C2 | `MeshQueue::chunk_loaded` (`meshing.rs:227`) re-pends the 27 neighbours; `take_ready` (`:255`) evaluates them with `known_empty` (≤ 7 lookups) + `neighbours_ready` (`:359`, 27 `VoxelWorld::block` = 27 `BTreeMap` lookups) and **drops** a chunk whose neighbours are missing, so the next neighbour's arrival re-adds it | per arrival, then the next `run_meshing` | Each chunk is re-checked up to ~27 times before it is ready: up to ~729 lookups per arrival (`cpu_pipeline.md` §1 #5). The map holds ~2.9 k entries at R = 8 and ~33 k at R = 32 (deeper, cache-missing): ~40 → ~100+ ns per lookup **(estimate)**, so **~30 µs → ~70–110 µs per arrival**, ~1–3.5 ms per 32-chunk frame | **B** (same frame as C1) | **Incremental readiness**: a `missing_neighbours: u8` per pending chunk (in-world neighbours not loaded), decremented on load and incremented on unload, so a chunk enters a *ready* set when it reaches 0. 27 counter updates per arrival, no lookups in `take_ready` |
| C3 | `take_ready` (`meshing.rs:263-265`): copies **all** pending chunks into a `Vec` and `sort_by_cached_key(rank)` **every frame** (the `ponytail:` comment already flags it) | every frame while pending is non-empty | O(P log P). P is a few hundred when meshing keeps up, but thousands when it lags (dev build, a slow frame, a turn that ranks a backlog first). Up to ~29 k entries at R = 32 after a radius change: **~2–4 ms per frame (estimate)** | **S** during streaming, **F** after F3+F | A `BinaryHeap` or distance buckets (`Vec<Vec<ChunkPos>>` by `rank >> k`), rebuilt only when the player's chunk or the camera's yaw sector changes (§5) |
| C4 | `ChunkUnload` (`world_sync.rs:165`): `remove_chunk` (B-tree), `revisions` (HashMap), `predicted.chunk_replaced` (two `retain`s over the pending edits, usually empty), `ChunkMeshes::unload` (`chunks.rs:192`: queue removes, entity despawn, mesh handle drop → `AssetEvent::Removed` → render world frees the slab range and removes the instance) | **all of a crossing's unloads in one server tick, so one client frame** (`stream.rs:395-398` sends them together) | ~189 → **~621 messages in one frame**, of which ~¼ have an entity **(estimate)**. ~2–5 µs each including lightyear receive, command application and render-world removal **(estimate, unverified for the lightyear part)**: **~0.5 ms → ~2–3 ms** | **B**, once per chunk crossing: the clearest periodic hitch while walking | Nothing is urgent about an unload (the chunk is beyond the fog). Defer: a client inbox applying at most N or T ms of unloads per frame (a later `ChunkData` for the same position cancels the pending unload). Or have the server pace them (§2.2 S3) |
| C5 | `run_meshing` upload loop (`meshing.rs:427`): `upload_order` sorts all finished meshes; `neighbours_ready` again per upload | per frame | ≤ 32 uploads × 27 lookups; finished set small in release | S, small | Fine. The rank sort of `finished` goes with C3's structure |
| C6 | `debug/diagnostics.rs:114` `world.chunk_positions().count()` | **every frame, in every build** (`debug::plugin` adds `diagnostics::plugin` unconditionally) | walks the whole `BTreeMap`: ~2.9 k → ~33 k entries, **~0.02 → ~0.2 ms** | S | Keep a count in `VoxelWorld` (`len()` on the map is O(1): `BTreeMap::len`), or sample it every N frames |
| C7 | `diagnostics.rs:181-213` `measure_chunk_meshes`: iterates **every terrain entity**, a `HashMap` lookup for its size, then `Frustum::intersects_obb` | every frame, in every build | ~250 → ~5–7 k entities × ~60–100 ns: **~0.02 → ~0.4–0.7 ms** | S | Keep running vertex/triangle totals updated from the asset events (already read there). Compute `visible` only while the overlay, graph or telemetry needs it, or every N frames |
| C8 | `ChunkRevisions` (`HashMap`), `PredictedEdits` | per message | O(1) | — | Fine |
| C9 | `VoxelWorld` `BTreeMap` (`game_sim/src/world.rs:29`) | every lookup above | O(log n): depth grows by ~1 level from 2.9 k to 33 k entries, but the working set leaves the cache | multiplies C2 and C5 | Fine once C2 stops doing 729 lookups per arrival. A `HashMap` is forbidden in `game_sim` (INV-05); the client could keep a side index if ever needed. Not first |
| C10 | Grass field (`terrain/grass/field.rs:431`) | per frame | bounded by `GrassSettings::radius` (48 blocks, `grass.rs:256`), **independent of R** | — | Nothing to do. It already ranks by distance to the camera |
| C11 | Fog (`toon/fog.rs:47`) | on change | O(1); the end is 960 blocks at R = 32 | — | Bevy's perspective `far` is 1000, but the frustum far plane is not used for culling (`diagnostics.rs:220` notes that Bevy's test ignores it) and the projection is infinite reverse-Z **(unverified for the projection)**. Nothing to do |
| C12 | `mark_3d_meshes_as_changed_if_their_assets_changed` (`bevy_mesh-0.20.1/src/components.rs:160`): on any `AssetEvent::Modified`, `par_iter_mut` over **every** `Mesh3d` | frames with a `Modified` mesh (remesh in place; possibly extraction's `take_gpu_data` too, **unverified**) | ~5–7 k entities in parallel: ~0.05 ms | S, small | Nothing for now |
| C13 | Memory, client CPU side | — | `Arc<ChunkStorage>` per held chunk: Uniform ≈ 0, Paletted 4-bit ≈ 16 KiB. With ~⅓ paletted **(estimate)**: ~15 MB → **~150–200 MB** | — | Paletted storage is already compact. LOD (§5.5) is the lever |

### 2.2 Server (integrated: its own thread, same process, shares Bevy's global `ComputeTaskPool`/`AsyncComputeTaskPool`; generation has its own pool)

| # | Where | When | Cost R = 8 → R = 32 | Hitch? | Notes and fix |
|---|---|---|---|---|---|
| S1 | `ClientChunks::recentre` (`client_state.rs:149`): `chunks.retain` over the whole per-client map, then `Interest::wanted` (`interest.rs:97`: visits (2R+1)²(2H+1) cells, `contains` each, **sorts** N by `(d², pos)` at `:115`), then a `BTreeMap::entry` per wanted chunk | **every chunk crossing** of every player (`stream.rs:395`), and every applied view distance change (`set_interest`) | 2.6 k visits + 1.8 k sort + 1.8 k lookups (**~0.3 ms**) → 38 k visits + 28.9 k sort (~430 k comparisons) + 28.9 k lookups in a ~30–47 k map + retain over the same (**~5–10 ms, estimate**) | **B** on the server tick (budget 33 ms). Indirect on the client: it delays that tick's sends and replication | **Precomputed offset table**: the order `(d², ChunkPos)` of `centre + offset` equals the order `(d², offset)`, because a translation preserves the lexicographic order of `ChunkPos`. So one sorted `Vec<[i8; 3]>` per `(R, H)`, computed once (~29 k × 3 bytes), gives the exact same queue for any centre. Then make the queue lazy: a cursor into the table, skipping chunks already `InFlight`/`Sent` with a bounded scan per tick (like `SCAN_PER_STREAM`), reset to 0 on recentre. Unloads: the ring that leaves for a one-chunk move can be enumerated directly (columns at distance in `(R+2)² < d² ≤ ...` of the new centre and inside the old one), with the full sweep only as a fallback for teleports |
| S2 | `ChunkStream::next_messages` (`stream.rs:302`): `message.clone()` (`:338`) of the cached encoded chunk per send | per tick | bounded by window and bytes: ≤ 32 × ≤ 33 KiB ≈ 1 MB memcpy per tick at both radii | S, bounded | Already planned (`Arc<[u8]>`, ADR 0014 S3 deviation) |
| S3 | `ChunkUnload` messages for a crossing, sent in one tick (`stream.rs:396-398`) | per crossing | 189 → 621 reliable messages in one tick; lightyear per-message bookkeeping **(unverified cost)** | B (server side small, client side C4) | Pace them: queue them in `ChunkStream` and send ≤ K per tick (unloads are hints; the retained hysteresis already tolerates lag). Ordering rule to keep: an unload must go out before any later `ChunkData` for the same position (drop the pending unload when the chunk is re-queued) |
| S4 | `spawn_generation` (`generation.rs:282`): `to_generate` scans ≤ `SCAN_PER_STREAM` = 1,024 entries per stream per tick from a cursor; sort and dedup of ≤ 64 picks; `cancel_unwanted` over ≤ 128 tasks | per tick | bounded, the same at both radii; a fresh 28.9 k queue is scanned 1,024 per tick | — | Fine. Under §5 ordering it follows the queue order for free |
| S5 | `collect_generated`: `round_robin` over ≤ 128 tasks | per tick | bounded | — | Fine |
| S6 | `unload_idle_chunks` (`world/unload.rs:129`): 1,024 loaded chunks per tick against every stream's retained cylinder | per tick | bounded per tick. A full sweep of ~4 k → ~47 k+ loaded chunks takes ~4 → ~50 ticks | — | Fine. Memory: with the 30 s `chunk_unload_delay_ticks`, flying at 2 crossings/s keeps ~60 trailing rings (~37 k chunks) loaded on top of the cylinder, twice (storage + encoded message). Hundreds of MB in the same process **(estimate)**. A shorter delay for unmodified chunks far from every player, or delay ∝ 1/R, keeps it in check |
| S7 | Throughput: window `DEFAULT_WINDOW = 32` (`client_state.rs:10`), byte budget `DEFAULT_BYTES_PER_TICK = 256 KiB` (`stream.rs:37`), burst 2 MiB; generation 64 tasks/tick, 128 in flight, threads = cores/4 | — | Ack round trip ≈ 1 tick in process → ≤ 32 chunks/tick ≈ 960/s; bytes: 7.5 MiB/s ≈ 480 paletted 16 KiB chunks/s. **Fill: ~2 s → ~30–60 s.** Moving faster than ~1.6 crossings/s (≈ 50 blocks/s) outruns 585 chunks per crossing | not a hitch: pop-in, and a ring that never finishes while flying | Raise window and bytes for the integrated server only **after** the client's per-frame arrival work is time-boxed (§4.1): today a bigger window means a bigger burst per frame. Generation (≤ 1,920 starts/s, 0.1–0.5 ms per task on 4 threads) is not the limit in release |

### 2.3 Render world and GPU

| # | Item | Cost R = 8 → R = 32 | Hitch? | Notes |
|---|---|---|---|---|
| G1 | Mesh slabs (`bevy_render-0.20.1/src/slab_allocator.rs:1133` `grow_if_necessary`, `:855` `reallocate_slab`): a slab grows ×1.5 from 1 MiB to 512 MiB; each growth **allocates a new buffer and copies the whole old one** (`:902`) | ~30 MB in 1–2 slabs → **~600–750 MB**: several 512 MiB slabs, each grown through ~16 steps, the last copies 150–340 MiB | **B during the fill and after big radius steps**: a new 512 MiB buffer (wgpu zero-initializes what the copy does not cover) plus a GPU copy | `MeshAllocatorSettings` is a render-world resource (`mesh/allocator.rs:67`): raise `min_slab_size` (e.g. 64–128 MiB) and/or `growth_factor` to 2 so fewer, earlier growths happen. Measure with `MeshAllocatorDiagnosticPlugin` (`render_pipeline.md` §1.2) |
| G2 | Instances and draws: one material and one layout, so multi-draw indirect per slab (`render_pipeline.md` §1.1). With `NoCpuCulling` the GPU preprocessing culls every instance for every view (camera, prepass, 4 cascades) | ~250 → ~5–7 k instances × ~6 views of GPU culling: trivial on the GPU. CPU side: per-view batch preparation over binned items **(unverified whether O(instances × views) per frame in 0.20)** | S | Measure with `render/*/elapsed_cpu` (`RenderDiagnosticsPlugin`, on with `debug_remote`). If the shadow phases carry all instances, consider `NotShadowCaster` beyond the cascade range (150 blocks) |
| G3 | Vertices through the passes: depth+normal prepass (outlines on) + main; shadows limited to the cascades' 150 blocks (`bevy_light-0.20.1/src/cascade.rs:154`, default, not R-dependent) | ~1 M → ~20–25 M vertices in the frustum-culled share (~25–35 % visible) | **S** (a lower frame rate, not spikes) | Lever: LOD (§5.5), GPU occlusion culling (§5.4) |
| G4 | Shadow cascades | independent of R (150 blocks) | — | Nothing to change for R; the fog at 960 blocks is far past the shadows |

## 3. Ranked hitch causes (most likely first)

1. **C1 + C2 + C3: the per-tick chunk-arrival burst on the client main thread.** Up to 32 chunks land in one frame every ~33 ms. Each paletted one costs two 32 k scans, plus up to 27 readiness re-checks of 27 lookups each in a ~33 k-entry map. **~3–6 ms extra on those frames (estimate)**, about one frame in five at 160 fps, for as long as streaming lasts. At R = 32 that is ~0.6 s per crossing, continuously while flying, and ~30 s after F3+F. It matches "full of micro-freezes" better than anything else. Cheap to confirm: `RUST_LOG=game_client::net::world_sync=debug` already logs `loaded, unloaded, changed` per frame (`world_sync.rs:247`); correlate it with `frame_times_ms` from `game/telemetry`.
2. **C4 (+ S3): the unload burst at each chunk crossing.** ~620 unloads, ~150 entity despawns and slab frees in one frame. **~2–3 ms (estimate)**, exactly once per crossing: a regular hitch even while walking.
3. **S1: the server's full recentre per crossing** (~5–10 ms on the server thread). Indirect: it lengthens one server tick per crossing and makes the next send burst coincide with C4. It also contends with the client on the shared global task pools (the server's `MinimalPlugins` app uses Bevy's process-wide pools).
4. **G1: slab growth copies during the fill and radius steps.** Rare but large. Likely visible as a few long frames in the first ~30 s after switching to 32.
5. **C6 + C7: steady O(N) diagnostics** (~0.5–1 ms per frame at R = 32, in every build). They raise the baseline that every burst adds to.
6. **C3 alone when meshing lags** (dev builds, or after a turn): a full sort of thousands of pending chunks per frame.
7. **G2/G3: GPU and render-thread steady cost.** These lower the frame rate rather than make spikes. Measure them before acting.

Not causes: grass (radius-capped), fog, shadow range, generation scheduling, the unload sweep, `ChunkMessages` cloning (all bounded per tick).

## 4. Staged fix plan

Each step is a small PR with a work-counter test (deterministic: lookups, scans and entries visited, never a timing threshold in CI, `cpu_pipeline.md` §5). Measure with `cargo xtask fly-bench` at R = 32 before and after (the `ViewDistance` setting in `client.ron`). Compare worst frame and p99, not only the mean.

### Stage 1: time-box the client's arrival work (ranks 1, 2, 6)

- **Inbox.** `apply_world_messages` keeps draining lightyear (lightyear drops unread messages in `Last`) and acks what it *received* (the server's window is flow control for the transport, not for our processing). But it pushes `ChunkData`/`ChunkUnload` into a `VecDeque` resource. Order is preserved: `BlockChanged`/`EditAck` for a chunk still in the inbox must wait behind it, so process the inbox strictly in order, and stop at the time budget only between messages. A new client tunable (`MeshingSettings`-style section, `client.ron`): e.g. `apply_budget_ms` with a floor of messages per frame. Before that, check whether lightyear's receive or our processing dominates (Tracy, or `info_span!` around the loop).
- **Decode off-thread.** `decode_chunk` on the `AsyncComputeTaskPool`, results applied in arrival order (a sequence number). Or, simpler first: check the **palette** instead of 32,768 voxels in `decode_chunk` (a `game_voxel` accessor; only `Direct` needs the scan) and skip `decode`'s `IndexOutOfPalette` scan when the palette length is a power of two (`cpu_pipeline.md` §1 #2–3).
- **Incremental readiness in `MeshQueue`.** A `missing: HashMap<ChunkPos, u8>` (client-only, so `HashMap` is allowed; iteration order never observed) for chunks that are loaded or pending and not ready. `chunk_loaded(pos)` decrements its 26 neighbours' counters and sets its own from 26 lookups once. `chunk_unloaded` increments them. A chunk at 0 moves to a ready structure. `take_ready` no longer calls `neighbours_ready`. Test: the work counter per arrival is ≤ 27 + 26, and the meshed set is identical to today's (the existing headless test `headless_app_meshes_exactly_the_chunks_with_loaded_neighbours`).
- **Ready queue without a full sort per frame.** Distance buckets keyed by the `ViewPoint::rank` integer (or a `BinaryHeap<Reverse<(rank, d², pos)>>`), rebuilt only when `ViewPoint` changes chunk or yaw sector (§5.3). The `ponytail:` at `meshing.rs:261` asks for exactly this.
- **Deferred unloads.** `ChunkUnload` goes to the inbox and is applied under the budget. A later `ChunkData` for the same position supersedes it.

### Stage 2: incremental server streaming (rank 3, prerequisite for §5.1)

- `Interest` gains a cached, sorted offset table (`Arc<[[i8; 3]]>`, ≤ 106 k entries at the code ceilings R = 32, H = 16; `i8` fits ±34). `wanted()` becomes a filter over it (no sort), and the existing proptests (`wanted_is_exactly_the_cylinder`, `wanted_is_nearest_first`) still hold unchanged.
- `ClientChunks` keeps the table and a cursor instead of materializing `queue`. `take_next` and `to_generate` walk from the cursor with a per-tick scan cap, skipping positions whose state is already `InFlight`/`Sent` or out of world. Recentre: reset the cursor, compute the unloads from the ring difference for a one-chunk move, and use the full `retain` only for teleports. Cost per crossing: O(ring) instead of O(N log N). Keep the "strictly nearest first, stop at the first Pending" rule.
- Pace `ChunkUnload` (S3): ≤ K per tick from a per-link queue. Not needed if stage 1's client inbox is done. Do one or the other, the client side first (it also covers a dedicated server).

### Stage 3: cheap steady wins (rank 5)

- `VoxelWorld::len()` (the `BTreeMap` length, O(1)) for `client/chunks/loaded`.
- Running vertex and triangle totals updated from asset events. `client/chunks/visible` computed only when the overlay, graph or telemetry is on, or every 10 frames.

### Stage 4: render-world settings (rank 4)

- Insert `MeshAllocatorSettings` with a larger `min_slab_size` and `growth_factor` (values from measurement: `MeshAllocatorDiagnosticPlugin` slab bytes at R = 32). A client tunable in `client.ron` (INV-22), not a `const`.

### Stage 5: throughput (fill time, ring keeping up)

- Only after stage 1: a larger integrated-server window and byte budget (server settings `streaming_window`, `streaming_bytes_per_tick`, `streaming_burst_bytes` already exist, with ceilings 256, 2 MiB, 16 MiB). Target at least ~2,000 chunks/s so a 585-chunk ring takes 0.3 s and the R = 32 fill ~15 s. Consider a per-link "integrated" default rather than raising the dedicated server's.

### Stage 6: view-direction ordering (§5): perceived pop-in, not hitches

### Stage 7: far-field LOD (§5.5): the structural fix

ADR-level: protocol, a new message or channel, server LOD generation, client LOD meshes.

## 5. Owner's addendum: view direction, occlusion, LOD

### 5.1 (a) Server streaming order favouring the view direction

- **Where the yaw is.** `MoveInput::yaw: u16` (`game_protocol/src/input.rs:24`) is the camera heading for the tick: the full `u16` range is one turn, 0 faces −Z, counter-clockwise seen from above. The server applies it into the player's `game_sim::PlayerInput` component (`game_sim/src/physics/movement.rs:31`), so `stream_chunks` (`stream.rs:364`, today `Query<(&SimPos, &ControlledBy)>`) can add `&PlayerInput` and read `.0.yaw`. The forward vector is `(-sin, -cos)` in Q16 from `game_sim`'s integer tables `sin_q16`/`cos_q16` (`physics/trig.rs:41,54`), as `wish_direction` does (`physics/player.rs:334`). No float, so the order is deterministic.
- Caveat: the yaw is the orbit camera's heading. With the F4 free camera the sent input keeps the orbit heading, so the server would favour where the player faces, not where the free camera looks (acceptable: a debug tool). No pitch is sent, so the bonus is horizontal only.
- **Rank.** Like `meshing::ViewPoint::rank`, in integers: `key = (d²_scaled, d², offset)` with `d²_scaled = d² × (1 − b·max(0, cos θ))²`. `cos θ` needs |d| (`isqrt` of the horizontal d² is exact and allowed), or use **yaw sectors**: quantize the yaw into 16 sectors (22.5°) and precompute one sorted offset table per sector for the current `(R, H)`, lazily, then cached. Ties by `(d², offset)`, then by position as today, so the order stays total and independent of map iteration. Switch sector only with hysteresis (e.g. ±4° past the boundary), so a player wiggling the mouse does not reset the cursor every tick.
- **Bookkeeping.** With stage 2's cursor, a sector change = swap the table pointer and reset the cursor: O(1), plus the bounded scan per tick. **Without stage 2, the view order would make things worse**: every turn would trigger a 29 k-entry re-sort (S1's cost) on top of every crossing. So (a) depends on stage 2.
- **Never unload early.** The order changes, never the set: `Interest::retained` stays isotropic, so turning around reloads nothing. What is behind is still sent, only later. A 180° turn shows the backlog, but at R = 32 the backlog is far chunks (the near ones are sent first anyway, since `(1 − b·cos)` ≥ 1 − b scales distance by at most 2 at b = 0.5).
- **Authority.** The yaw is client-controlled but harmless here: it only reorders the client's own cylinder (same chunks, same bounds, same budgets). No information leak, no new unbounded work as long as sector changes are O(1) and rate-limited by the hysteresis. Record it in the `server-authority-review` checklist when implemented.
- **Expected effect.** No fewer hitches (the same chunks are sent). The visible cone (~80° horizontal at 16:9, ~22 % of the disc) fills to R = 32 in roughly half the time of the whole disc at b = 0.5 **(estimate)**: ~15 s instead of ~30 s at today's throughput. A meaningful perceived gain.

### 5.2 (b) The same order for generation

`spawn_generation` (`generation.rs:310-331`) merges each stream's picks by `distance_squared(centre, pos)`. Use the same key as 5.1 (the key at the nearest interested player, ties by `ChunkPos`). `to_generate` already scans the stream's queue in queue order, so with stage 2 it follows the view order for free. Generation is not the bottleneck in release, so the gain is small: it only matters when generation lags (dev builds, many players).

### 5.3 (c) Client work that could skip or defer chunks behind the camera

| Work | Today | Change | Effect on hitches |
|---|---|---|---|
| Mesh task order | `ViewPoint` with `view_bonus` 0.5 (`meshing.rs:109`) | Keep; make the ready structure (stage 1) re-rank only on a sector change | none by itself; the sort removal (C3) is what helps |
| Uploads | ranked the same way, ≤ 32/frame, 1 ms budget | Fine as is | — |
| Deferring meshing of chunks behind | — | **Not recommended near the player**: chunks behind within the 150-block shadow range cast shadows into view, and a turn would expose a hole and then a burst. Possible for chunks behind **and** beyond ~150 blocks: mesh them only when the ready queue has nothing in front (idle fill) | spreads the work; total unchanged |
| Grass builds | radius 48 blocks, nearest-to-camera order, ≤ `max_builds_in_flight` | Could rank by view too; small (bounded radius) | none measurable |
| Visibility diagnostics (C7) | full frustum test every frame | compute only when displayed or every N frames | removes ~0.5 ms/frame at R = 32 |
| Decode and validate (C1) | in arrival order, all at once | stays in arrival order (the ordered channel) but time-boxed (stage 1) | high |

### 5.4 (d) Occlusion

- **Cave culling (Checchi 2014 for Minecraft 1.8; Sodium's `OcclusionCuller`, `render_pipeline.md` §2.2).** Each chunk stores a 15-bit face-to-face connectivity set (flood fill of non-opaque cells, computable in the mesh task), and each frame (or each camera chunk change) a BFS from the camera's chunk walks only through connected faces, away from the camera. **At R = 32 today it would cut almost nothing above ground**: the worldgen has no caves (no cave or carver code in `game_worldgen`), and on an open heightfield every surface chunk is air-connected to the camera. It pays off underground (mines, future caves) and in dense mountains seen from inside valleys. Bookkeeping: the BFS visits up to ~20 k drawn chunks per camera-chunk change (~0.5–1 ms, **estimate**, a new O(N) burst at each crossing). Hiding chunks through `Visibility` would churn `InheritedVisibility` and re-extract them, so the culled set must instead feed the GPU (a per-instance flag) or a visibility range. **Rank: low now; revisit with caves.**
- **Bevy's GPU two-phase occlusion culling** (`render_pipeline.md` §1.4): add `OcclusionCulling` to the camera; it needs `DepthPrepass`, **which the camera already has while the toon outlines are on** (`toon/outline.rs` `sync_outline`), and the `Culling` preprocessing mode that `terrain/culling.rs` already detects. Zero CPU bookkeeping in our code. It cuts GPU vertex work for chunks behind hills and ridges: from ~0 on flat plains or a high camera to maybe 30–50 % in hilly terrain at eye level **(estimate, unverified)**. It reduces the steady GPU cost (G3), not the CPU spikes. Bevy's own advice applies: "only enable it if you measure it to be a speedup". Try it behind a client setting and compare `render/*/elapsed_gpu`. `DirectionalLight::occlusion_culling` exists for the cascades, but the cascades are not R-dependent, so that is low value.

### 5.5 (e) LOD: what far chunks could skip

The work in this note is proportional to the number of **full-detail** chunks. A far field at full 32³ detail is what makes R = 32 cost 16–25× R = 8. Options, cheapest first:

- **Already free beyond range**: grass (48 blocks), shadows (150 blocks of cascades; add `NotShadowCaster` beyond if G2 shows per-cascade CPU cost).
- **Client-side LOD meshes** from the same data: beyond ~12 chunks, mesh at 2:1 or 4:1 (majority or top-surface block per 2³/4³ cell), no AO, no random rotation. That gives ~¼ to ~1/16 of the quads, so GPU memory and vertex work drop most of the 25×. Needs stitching at LOD borders (skirts) and keeps the full network and decode cost.
- **Server-side far field** (the Distant Horizons / Voxy approach, `render_pipeline.md` §2): full chunks only to R_full ≈ 10–12, and beyond, compact LOD tiles (per 32×32 column, or per 2×2 or 4×4 columns: heights + top block ids at reduced resolution, a few hundred bytes) generated by the server from the generator (`game_worldgen` is pure and seeded, ADR 0015) or downsampled from loaded chunks. At R_full = 12 the full cylinder is ~4.1 k chunks instead of 28.9 k (**÷7** for network, decode, readiness, memory, entities), and the far field adds ~2.8 k columns of small tiles. This is the structural fix for R = 32. It needs an ADR (new message type and protocol bump, INV-6), server LOD generation off the tick, and a client LOD mesher.

### 5.6 Ranking of the addendum items against the bookkeeping fixes

| Rank | Item | Effect on hitches | Bookkeeping it adds | Prerequisite |
|---|---|---|---|---|
| 1 | Stage 1: client inbox + palette check / off-thread decode + incremental readiness + heap | **high** (removes the ~3–6 ms bursts) | small (one counter map, one queue) | — |
| 2 | Deferred or paced unloads | **high** for the per-crossing hitch | trivial | — |
| 3 | Stage 2: server offset table + cursor | medium (server tick, indirect) | removes an O(N log N) rebuild | — |
| 4 | Steady diagnostics (C6, C7) | low–medium | none | — |
| 5 | Slab settings | medium during fill, none after | none | measurement |
| 6 | Far-field LOD | **highest long-term** (all costs ÷5–7) | large (ADR, protocol, two meshers) | stages 1–2 |
| 7 | (a)+(b) view-direction order on the server | none on hitches; ~2× faster *visible* fill | O(1) per sector change **with** stage 2; an O(N log N) re-sort per turn without it (worse) | stage 2 |
| 8 | GPU occlusion culling | none on CPU hitches; GPU steady cost −0–50 % | none (a component) | `DepthPrepass` (present with outlines) |
| 9 | (c) deferring behind-camera meshing | none (spreads the same work) | small | stage 1 |
| 10 | Cave culling | ~0 today (no caves) | a BFS per camera-chunk change | caves in worldgen |

## 6. How to confirm before fixing

1. `cargo build -p game --profile profiling --features debug_remote`, ViewDistance 32 in `client.ron`, `cargo xtask fly-bench` with a long run, telemetry on. Look for periodic spikes about 33 ms apart (server ticks) during streaming, and one spike per chunk crossing.
2. `RUST_LOG=game_client::net::world_sync=debug`: the per-frame `loaded/unloaded` counts. Spikes should line up with frames holding about 32 loads (rank 1) or hundreds of unloads (rank 2).
3. Tracy or `trace_chrome` (skill `debug-running-game`): `info_span!` around `apply_world_messages`, `take_ready`, `measure_chunk_meshes`, and the server's `stream_chunks`.
4. `MeshAllocatorDiagnosticPlugin`: slab count and bytes during the R = 32 fill, for G1.
