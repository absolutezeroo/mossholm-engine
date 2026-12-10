# Chunk streaming and interest management for an authoritative voxel MMO server

Scope: how reference voxel games stream terrain, the shape of a 3D interest region, compression, edit replication, async meshing on the client, the server chunk lifecycle, and abuse resistance. Research date: 2026-12-07. lightyear API and world generation are out of scope.

Project context the reader needs: 32^3 paletted chunks, 3D stacked, world Y in [-512, 512) = 32 chunk layers, X/Z in [-32768, 32768) = 2048 x 2048 chunk columns. Server tick 30 Hz. ADR 0005 plans lz4 for near chunks, zstd for far chunks and disk, a server cache of compressed bytes per (ChunkPos, ChunkRevision), and small reliable edit messages that carry the revision.

## Q1. How do Minecraft, Luanti, Veloren, Vintage Story and Hytale stream chunks (order, budget, backpressure, resend, unload)?

### Takeaway
Three working models exist. Minecraft is server-push with client-paced flow control: since 1.20.2, batches are sent and the client acknowledges each one with its desired chunks-per-tick. Luanti is server-push with a fixed cap of in-flight blocks per client, nearest-first cube shells, view-cone and occlusion culling, and a client "got block" ack. Veloren is client-pull: the client requests chunks, and the server validates distance, serializes each chunk once for all recipients, and batches the work off the main loop. For an authoritative MMO, the Minecraft and Luanti push model with an ack-gated window matches "the server decides" best.

### Cited Findings
**Minecraft Java (protocol 777, version 26.3, per minecraft.wiki)**
- The current page documents "the Java Edition protocol for 26.3, protocol 777". The packets are Chunk Batch Start (0x0C), Chunk Batch Finished (0x0B), Chunk Data and Update Light (0x2E), Unload Chunk / `forget_level_chunk` (0x26), Set Center Chunk / `set_chunk_cache_center` (0x60), Set Render Distance (0x61), Set Simulation Distance (0x71), Acknowledge Block Change (0x04), Block Update (0x08), Update Section Blocks (0x56), and serverbound Chunk Batch Received (0x0B) — [minecraft.wiki Java protocol](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Chunk Batch Start: "Marks the start of a chunk batch. The vanilla client marks and stores the time it receives this packet." It has no fields. Chunk Batch Finished carries `Batch size` (VarInt, number of chunks) — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Client pacing: the client computes milliseconds per chunk from batch size and elapsed time, then "the desired number of chunks per tick through the formula `25 / millisPerChunk`". The 25 (instead of 50 ms per tick) is described as likely meant to use only half the client's capacity. "The vanilla client uses the samples from the latest 15 batches to estimate the milliseconds per chunk number." — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Chunk Batch Received (serverbound) has one field, `Chunks per tick` (Float, "Desired chunks per tick"). "The vanilla server will stop sending further chunk data until the client acknowledges the sent chunk batch." "After the first acknowledgement, the server adjusts this number to allow up to 10 unacknowledged batches." — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Batching was introduced in 23w31a (1.20.2). It lets the server adapt the chunk send rate to how fast the client receives — [azalea-client chunks.rs](https://docs.rs/crate/azalea-client/latest/source/src/plugins/chunks.rs) (an open-source Rust client that implements the same pacing)
- Chunk Data is "Sent when a chunk comes into the client's view distance". "The chunk must be within the view area previously specified with Set Center Chunk". Block entities may follow later in separate packets — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Set Center Chunk: "The vanilla server sends this packet whenever the player moves across a chunk border horizontally". The client "never renders or simulates chunks located outside the loading area, but keeps them in memory", and "only automatically unloads a chunk when another chunk is loaded at coordinates congruent to the old chunk's". It works as a ring-buffer cache — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Unload Chunk "Tells the client to unload a chunk column". "It is legal to send this packet even if the given chunk is not currently loaded." — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Render distance is in the range 2-32 (Set Render Distance). Simulation distance is a separate, smaller radius — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

**Luanti (formerly Minetest), `src/server/clientiface.cpp` and `builtin/settingtypes.txt` on master**
- Order: the server walks outward in cube-shaped shells of distance `d` around the player's block (`FacePositionCache::getFacePositions(d)`). It is not a true spiral. `m_nearest_unsent_d` remembers where the scan stopped so it can resume. The center is the predicted position: the player's position plus one block in the direction of travel, applied when speed exceeds `1.0f * BS` — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- View-cone priority: a block is sent if it is inside the camera cone (`isBlockInSightEx`) or, while the player is moving, inside a narrow cone along the movement direction. A large camera rotation, beyond `cos(camera_fov * 0.1)`, resets `m_nearest_unsent_d = 0`. So does a change of `m_last_center` — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Budget and backpressure: `if (m_blocks_sending.size() >= m_max_simul_sends) return;` caps blocks in flight (sent but not acknowledged). Shells within `BLOCK_ALWAYS_SEND_MAX_D` always get the full limit. The limit is reduced by `LIMITED_BLOCK_SENDS_FACTOR` just after the player builds — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Ack: `SentBlock(p)` inserts into `m_blocks_sending`. `GotBlock(p)` moves the block to `m_blocks_sent`, or else increments `m_excess_gotblocks` — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- All-air skip: `if (d >= d_opt && block->isAir()) continue;`. Beyond `block_send_optimize_distance`, blocks that contain only air are not sent. Server-side occlusion culling (`isBlockOccluded`) skips blocks hidden from the eye, and the results are cached in `m_blocks_occ` — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Idle: after a complete pass, `m_nothing_to_send_pause_timer = 2.0f`. If a full pass takes longer than `server_unload_unused_data_timeout * 0.8`, the pass restarts so that visible blocks are not unloaded — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Defaults: `max_block_send_distance` 13 mapblocks, `block_send_optimize_distance` 4, `server_side_occlusion_culling` true, `max_simultaneous_block_sends_per_client` 50, `full_block_send_enable_min_time_from_building` 2.0 s, `max_packets_per_iteration` 1024, `max_block_generate_distance` 10, `active_block_range` 4 (radius in mapblocks where objects and ABMs run), `active_object_send_range_blocks` 8, `viewing_range` 200 nodes, `client_mapblock_limit` 9300, `client_unload_unused_data_timeout` 600 s, `server_unload_unused_data_timeout` 29 s, `map_compression_level_net` -1 (range 0-9) — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)

**Veloren (server, master)**
- Client-pull: the client sends `ClientGeneral::TerrainChunkRequest`. The server drops the request if the client has no `Presence`, or if the chunk center is farther in XY than `(terrain_view_distance.current() - 1.0 + 2.5 * sqrt(2)) * TerrainChunkSize::RECT_SIZE.x`, squared. It increments `chunks_request_dropped`. A loaded chunk goes on `ChunkSendEntry` (`chunks_served_from_memory`). A chunk that is not loaded becomes a `ChunkRequest` that triggers generation — [server/src/sys/msg/terrain.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/msg/terrain.rs)
- Per-client message intake is `try_recv_all(client, 5, ...)`. The exact meaning of the 5 was not confirmed. Any unexpected message type from an in-game client disconnects it (`DisconnectReason::NetworkError`). Each tick, the server also preloads a minimum spiral of `(MIN_VD + 1)^2` chunks around each player — [terrain.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/msg/terrain.rs)
- Serialization runs every 15th tick (`tick.0.rem_euclid(15)`, "twice per second"). Requests are grouped by `chunk_key` with a list of `recipients`, so each chunk is encoded once and sent to every requester. Work is split into SlowJobs of `const CHUNK_SIZE: usize = 10` chunks. The message is `ServerGeneral::TerrainChunkUpdate { key, chunk: Ok(SerializedTerrainChunk::via_heuristic(&chunk, lossy)) }`. Lossy compression is used "ONLY ... If all clients want those" — [server/src/sys/chunk_serialize.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/chunk_serialize.rs)
- Results come back over a `crossbeam_channel`. The main-loop `chunk_send` system drains it with `try_iter()` and calls `client.send_prepared(&sc.msg)` for each recipient, with no per-tick cap in that system — [server/src/sys/chunk_send.rs](https://github.com/veloren/veloren/blob/master/server/src/sys/chunk_send.rs)

**Hytale and Vintage Story**
- Hytale: I found only hosting-provider guides, no official documentation. They say view distance drives bandwidth and CPU. Their defaults and maximums conflict: max 12 chunks (= 384 blocks, which implies 32-block chunks) versus a default of 8 and max of 10. One host tested 192 blocks. They also mention an option to stop clients from overriding the server's distance — [iTechGuides](https://www.itechguides.com/how-to-fix-a-hytale-server-not-loading-chunks/), [Apex Hosting](https://apexminecrafthosting.com/guides/hytale/how-to-change-the-max-view-distance-on-a-hytale-server/), [Supercraft](https://www.supercraft.host/wiki/hytale/best_hytale_server_settings_multiplayer/), [Nodecraft](https://nodecraft.com/support/games/hytale/game-information/hytale-system-requirements-and-recommend-specs)

**General UDP technique for large reliable blobs**
- Glenn Fiedler's design: split a block into slices of about 1 KiB (1200-byte MTU target), at most 256 slices (256 KiB). Keep one block in flight. The receiver acks with a full bitfield, the sender resends unacked slices after about RTT × 1.25 or 100 ms, and a byte accumulator limits bandwidth (for example 256 kbps = 32,000 B/s) — [Gaffer On Games, Sending Large Blocks of Data](https://www.gafferongames.com/post/sending_large_blocks_of_data/)

### Inferences
- Recommended model, server-push: each client has a `sent: HashSet<ChunkPos>` and an `in_flight` window, and the server picks the next chunks itself. A simple first version is a fixed window (Luanti: 50 in flight) gated by an app-level `ChunkAck`. Minecraft-style adaptive pacing (`25 / msPerChunk`, average over 15 batches, at most 10 unacked batches) can come later. With lightyear's reliable channel, loss and resend are handled by the transport, so the app ack is only flow control. It does not handle retransmission.
- Send order: nearest-first shells around a center predicted slightly ahead along the velocity, with a camera-cone or movement-cone tiebreak. Reset the scan cursor when the center chunk changes (Minecraft sends Set Center Chunk at each horizontal border crossing; Luanti resets on `m_last_center` change).
- Encode once per (ChunkPos, revision) and fan out the same `Bytes` to all recipients (Veloren dedupes recipients per chunk). This matches the ADR 0005 cache.
- An explicit `ChunkUnload` message is cheap and idempotent (Minecraft allows unloading a chunk that is not loaded). The client can also keep a ring cache like Minecraft.

### Gaps
- Vintage Story: no primary source found on its chunk-sending algorithm in this session.
- Hytale: only third-party hosting guides. No protocol or official documentation was found, and the numbers conflict.
- Minecraft's server-side `PlayerChunkSender` internals (initial batch size, how the float rate is turned into a batch size) were not found in a citable source. Only the wiki's description of the client side and the 10-batch rule.
- Luanti's `TOSERVER_GOTBLOCKS` and `TOSERVER_DELETEDBLOCKS` handlers live in another file and were not read. The value of `MAP_BLOCKSIZE` (16 nodes) and of `BLOCK_ALWAYS_SEND_MAX_D` and `LIMITED_BLOCK_SENDS_FACTOR` was not checked in this session. The defaults line up (13 mapblocks × 16 = 208, close to `viewing_range` 200), but that is an inference.

## Q2. 3D chunks: shape of the interest region, vertical range, chunk counts, memory per client

### Takeaway
Luanti, the closest production 3D-chunk reference, uses cube shells (Chebyshev distance) for ordering, then trims with view cone, occlusion and all-air skip. Cubic Chunks for Minecraft uses a separate, smaller vertical load distance (default 6). For this project, a cylinder (horizontal radius R, vertical half-height H < R), clipped to the 32-layer world, is the right default.

### Cited Findings
- Luanti orders by cube shells (`FacePositionCache::getFacePositions(d)`) over 3D mapblocks and filters by view cone, occlusion and `isAir()` beyond `d_opt` — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Luanti caps client memory with `client_mapblock_limit` (default 9300 mapblocks, -1 = unlimited) and unloads unused data after 600 s on the client — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Cubic Chunks (Forge 1.12) has `verticalCubeLoadDistance`, default 6, separate from horizontal view distance, controlled by a vertical slider. It affects which cubes are sent. Later releases made it affect rendering too, and it can go up to 64 with OptiFine. Some of these details come from a community gist and release notes, so they are moderately reliable — [gist](https://gist.github.com/Agrrox/afa9d634f12f7bceb029cd7f464ebcda), [Modrinth 1.12.2-0.0.970.0](https://modrinth.com/mod/cubicchunks/version/1.12.2-0.0.970.0), [Modrinth 1.11.2-0.0.993.0](https://modrinth.com/mod/cubicchunks/version/1.11.2-0.0.993.0)
- Veloren's check uses XY distance only, because it streams 2D columns — [terrain.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/msg/terrain.rs)

### Inferences (my arithmetic, not sourced)
- Chunk counts for radius R in 32^3 chunks:
  - cube (2R+1)^3: R=8 gives 4,913; R=12 gives 15,625.
  - sphere ≈ 4.19 R^3: R=8 gives about 2,145.
  - cylinder π R^2 (2H+1): R=8, H=4 gives about 1,810; R=12, H=4 gives about 4,070. A cylinder with H=4 is about 0.37× the cube at R=8.
- R=8 is 256 blocks horizontally, H=4 is ±128 blocks vertically. The world is only 32 chunk layers tall (1,024 blocks), so clipping to the world reduces the count further near the top and bottom.
- Client memory: a 32^3 chunk is 32,768 blocks. Paletted at 4 bits per block, that is about 16 KiB; at a direct u16, 64 KiB. Uniform or all-air chunks cost almost nothing. 2,000 non-uniform chunks at 4 bits take about 32 MiB of voxel data, before meshes. Most chunks in a terrain world are uniform air or uniform stone.
- Server memory per client is small: a set of sent ChunkPos (around 2-5k entries) plus the in-flight window. The shared chunk store and compressed cache dominate.
- Hysteresis: load at R, unload at R+1 or R+2 (both horizontally and vertically). This gives Minecraft's "keep in memory but don't render" behaviour without its ring buffer.

### Gaps
- No published measurement of typical chunk counts or bandwidth per player for a 3D-chunk game was found.
- Hytale's vertical streaming policy is unknown.

## Q3. Compression: lz4_flex vs zstd, small payloads, dictionaries, caching, uniform fast path

### Takeaway
lz4_flex 0.14.2 (safe by default, block format for small buffers) has about 2× zstd's decompression speed at a lower ratio. zstd 0.14.5 (C libzstd, with an experimental pure-Rust backend) compresses better, and trained dictionaries help most on payloads of a few KB, which is the size of a paletted 32^3 chunk. Uniform and all-air chunks should bypass compression entirely: Luanti does not even send all-air blocks at a distance.

### Cited Findings
- lz4_flex latest is 0.14.2, released 2026-11-15. It is pure Rust, and the default features `safe-encode` and `safe-decode` contain no unsafe code. The block format suits small in-memory data, and the frame format suits large streams (it needs `std::io`). The project is fuzzed on corrupt input — [docs.rs lz4_flex](https://docs.rs/crate/lz4_flex/latest)
- lz4_flex README benchmarks (Ryzen 7 5900HX, rustc 1.69, version not stated). On 66 KB JSON, safe mode compresses at 1,272 MiB/s and decompresses at 4,540 MiB/s, ratio 0.2284. The C lz4 1.9.3 reference does 1,469 / 5,313 MiB/s — [docs.rs lz4_flex](https://docs.rs/crate/lz4_flex/latest)
- zstd crate latest is 0.14.5, released 2026-11-24. It depends on `zstd-safe ^8.4.0`. The `zdict_builder` feature trains dictionaries ("Using a dictionary always works"). A `rust-backend` feature swaps in libzstd-rs-sys, a Rust port that is experimental (0.0.1 prerelease, Rust ≥ 1.89). `bulk::Compressor` is reusable — [docs.rs zstd](https://docs.rs/crate/zstd/latest)
- lzbench on Silesia (i7-9700K): zstd 1.5.7 -1 has ratio 2.896, 510 MB/s compression, 1,550 MB/s decompression. zstd --fast=4 has 2.146, 665, 2,050. lz4 1.10.0 has 2.101, 675, 3,850 — [facebook/zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- Small data: "The smaller the amount of data to compress, the more difficult it is to compress." With a trained dictionary, "the compression ratio achievable on small data improves dramatically", and "Dictionary gains are mostly effective in the first few KB", with faster compression and decompression too. Training: `zstd --train samples/* -o dict` — [facebook/zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- Veloren today: `CompressedData<T>` uses bincode + DEFLATE (flate2) at a caller-chosen level. It stores raw below `if uncompressed.len() >= 32`. Some terrain channels use PNG (`CompressionType::Fast`) wrapped in DEFLATE level 4. Decompression uses `read_to_end` with no size cap — [common/net/src/msg/compression.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/net/src/msg/compression.rs)
- Luanti exposes `map_compression_level_net` (-1 = default, 0-9) for network map blocks — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)

### Inferences
- A paletted 32^3 chunk is already dense: about 16 KiB at 4 bits, often much less after `compact()`. lz4 on such data mostly squeezes runs. zstd -1 to -3 will be noticeably smaller, and a zstd dictionary trained on real chunk encodings is the best fit for 1-16 KiB payloads.
- Simplest viable choice: a single codec for both network and disk, zstd level 1-3, compressed once per (ChunkPos, revision) and shared across clients. lz4 only pays off if profiling shows server compression CPU matters. Two codecs double the test and fuzz surface, so ADR 0005's split should be revisited with measurements.
- Fast path: `ChunkStorage::Uniform` (all air or all stone) should be sent as a tiny message (ChunkPos + BlockId + revision), never compressed. Luanti goes further and skips all-air blocks beyond `d_opt` entirely. The client then needs "absent = air" semantics, which is risky for meshing borders, or an explicit uniform message.
- Version the dictionary (a dictionary id in the payload or in `CHUNK_FORMAT_VERSION`), because the client must hold the same dictionary. That is a protocol-versioning concern.

### Gaps
- No public benchmark of lz4 vs zstd vs zstd+dictionary on paletted 32^3 voxel chunks was found. This must be measured on our `encode()` output, for example with a divan bench over a generated region.
- The zstd page did not state the bundled libzstd version for 0.14.5. The README says libzstd 1.5.7 is current upstream.
- lz4_flex docs do not document output-size limits for untrusted input. See Q7.

## Q4. Edit replication: revisions, prediction acks, broadcast, edits to chunks not yet received

### Takeaway
Minecraft pairs each client-initiated block action with a sequence number. The server replies with `Acknowledge Block Change(seq)`, and only then does the client drop its prediction and show the server state. Edits are broadcast as single-block or per-section multi-block updates to clients that have the chunk in range. Luanti instead marks the whole block "not sent" so it is resent.

### Cited Findings
- Acknowledge Block Change: "Acknowledges a user-initiated block change. After receiving this packet, the client will display the block state sent by the server instead of the one predicted by the client." It has one field, `Sequence ID` (VarInt) — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Player Action and Use Item On carry a `Sequence` VarInt, the "Block change sequence number". The glossary defines it as "The action number counter for local block changes", which "handles latency to avoid applying outdated block changes to the local world" — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Block Update is "Fired whenever a block is changed within the render distance" (position + block state id). Update Section Blocks is "Fired whenever 2 or more blocks are changed within the same chunk section on the same tick". Its entries pack `state_id << 12 | local position` — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Luanti: `SetBlockNotSent` removes the block from both the sent and in-flight sets and pulls `m_nearest_unsent_d` back so the block is rescanned soon. Low-priority far changes wait for the next full pass. `ClientInterface::markBlocksNotSent` applies this to every active client — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Luanti delays full block sends for `full_block_send_enable_min_time_from_building` (2.0 s) after the player builds, to save bandwidth — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)

### Inferences
- Use two numbers:
  - a client-local `edit_seq` (u32) in the `BreakBlock`/`PlaceBlock` intent, which the server echoes in an ack (accepted or rejected) so the editor can drop or roll back its prediction;
  - the per-chunk `ChunkRevision` on every broadcast `BlockEdit { pos, block, revision }`.
- Client rule: apply an edit only if `edit.revision == local_revision + 1`. If the revision jumps, request or await a full resend (the "full resend on desync" in ADR 0005). Never request directly: the server can mark the chunk not-sent, as Luanti does.
- Edit to a chunk not yet received (still queued or in flight): send nothing for it. The queued send always reads the latest (ChunkPos, revision) from the cache, so the edit is included. If the chunk is in flight at an older revision, either buffer edits client-side keyed by revision or broadcast normally and let the revision check fix it. Simplest: the server sends edits only for chunks in the client's `sent` set (acked or in flight), and the client buffers edits for in-flight chunks until the chunk arrives, then applies those with revision > chunk.revision.
- Batch several edits to the same chunk in one tick into one message (the Minecraft section-update pattern). Re-encode the cached compressed bytes lazily, on the next full send, not on each edit.

### Gaps
- How Minecraft orders a Chunk Data packet against in-flight Block Updates was not covered by the sources. Minecraft relies on TCP ordering, which lightyear channels may not provide across channels. That is to be checked against lightyear (out of scope here).

## Q5. Client side: async meshing in Bevy 0.20, neighbour gating, upload budget, unloading, stale results

### Takeaway
Bevy 0.20 (bevy_tasks 0.20.1) provides `AsyncComputeTaskPool::get().spawn(async move { ... })` returning a `Task<T>`, polled each frame with `bevy::tasks::futures::check_ready(&mut task)`. The official example warns against `block_on(poll_once)`. Luanti bounds client meshing with `mesh_generation_threads` and a client mapblock limit.

### Cited Findings
- `pub fn check_ready<F: Future + Unpin>(future: &mut F) -> Option<F::Output>`: "Polls a future once, and returns the output if ready or returns `None` if it wasn't ready yet." Checked on docs.rs at bevy_tasks 0.20.1 — [docs.rs bevy_tasks](https://docs.rs/bevy_tasks/latest/bevy_tasks/futures/fn.check_ready.html)
- The `async_compute` example spawns with `AsyncComputeTaskPool::get()` and `thread_pool.spawn(async move { ... })`, and stores `#[derive(Component)] struct ComputeTransform(Task<CommandQueue>)`. It polls with `check_ready(&mut task.0)` and warns: "Don't use `future::block_on(poll_once)` to check if tasks are completed, as it is expensive". Imports are `bevy::tasks::{futures::check_ready, AsyncComputeTaskPool, Task}`. This was read on the `main` branch, not the v0.20 tag — [bevy examples/async_tasks/async_compute.rs](https://raw.githubusercontent.com/bevyengine/bevy/main/examples/async_tasks/async_compute.rs)
- Luanti client: `mesh_generation_threads` (0 = auto, max 8), `mesh_generation_interval` (ms delay between mesh updates, reduces jitter), `client_mapblock_limit` 9300 — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)

### Inferences
- Mesh task input: a snapshot of the chunk and its 26 neighbours. Copy them, or use `Arc` clones if the storage is `Arc`, because the task cannot borrow the ECS. Spawn only when all 26 neighbours are present, or treat neighbours outside the world as known. Otherwise, faces at the borders and AO are wrong.
- Stale results: tag each task with the chunk's revision (or a mesh generation counter). When the result arrives, discard it if the revision changed or the chunk entity was despawned.
- Use `Task<MeshData>` (plain vertex arrays) rather than `CommandQueue`. Build the `Mesh` on the main thread under a per-frame budget (N uploads or X µs) to avoid hitches. Cap concurrent mesh tasks at about the number of threads in the compute pool.
- Unload: despawn the entity, drop the storage and cancel pending tasks. Dropping a `Task` cancels it, per general bevy_tasks/async-task semantics (not verified in this session).

### Gaps
- I did not confirm that the example file on `main` is identical to the v0.20.x tag. The `check_ready` API itself is confirmed at 0.20.1.
- No official Bevy guidance on GPU mesh upload budgets was found.

## Q6. Server side: chunk lifecycle, disk vs generation, threading without blocking the tick, AOI and hysteresis

### Takeaway
Both Luanti and Veloren separate "want" from "have". Luanti has an emerge queue with per-player limits for disk loads and for generation. Veloren has `ChunkRequest` → generator → terrain grid → `ChunkSendEntry` → batched SlowJob serialization → crossbeam channel → send on the main loop. Neither blocks its main loop on generation, disk or compression.

### Cited Findings
- Luanti emerge limits: `emergequeue_limit_total` 1200, `emergequeue_limit_diskonly` 150 per player, `emergequeue_limit_generate` 150 per player, `num_emerge_threads` 0 = auto. The doc warns of mapgen bugs with more than one thread — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Luanti's send loop queues missing or ungenerated blocks with `emerge->enqueueBlockEmerge(peer_id, p, generate)` instead of sending them, and stops the scan when the queue is full (`goto queue_full_break`). Generation is only allowed up to `max_block_generate_distance` (10) — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Luanti unloads unused server mapblocks after `server_unload_unused_data_timeout` (29 s; "Higher is smoother but uses more RAM") — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- Veloren: requests for loaded chunks are served from memory, and others push `ChunkRequest` to a shared vector. Clients are processed in parallel with `par_bridge()` — [terrain.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/msg/terrain.rs)
- Veloren serializes off-tick in SlowJobs of 10 chunks, every 15 ticks, and returns results over `crossbeam_channel` to a main-loop sender — [chunk_serialize.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/chunk_serialize.rs), [chunk_send.rs](https://github.com/veloren/veloren/blob/master/server/src/sys/chunk_send.rs)
- Minecraft's server re-centers the client's view area at each horizontal chunk-border crossing (Set Center Chunk) — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

### Inferences
- Lifecycle as an enum per ChunkPos on the server: `Requested → Loading{disk} | Generating → Ready{storage, revision} (+ compressed cache entry per revision) → Dirty → Saving → Ready`. Sending is per client, not a chunk state: the client view holds `queued` / `in_flight` / `sent`. Ref-count interest per chunk, from all players' AOI plus a simulation radius, and unload after a grace period (Luanti uses 29 s).
- Threading: use Bevy's `AsyncComputeTaskPool` for generation, compression and meshing (CPU-bound), polled with `check_ready` in a system. Reserve tokio for sqlx I/O inside game_persistence. Do not run CPU work on tokio. Per-player and global caps on queued jobs, like Luanti's 150/150/1200, prevent one fast-moving player from starving others.
- AOI and hysteresis: recompute the wanted set only when the player's chunk changes. Load at radius R, unload at R+2. Predict the center one chunk ahead when moving fast (Luanti offsets by velocity). This avoids thrashing on a border.

### Gaps
- No source compared tokio, rayon and Bevy pools specifically for voxel servers. The recommendation above is an inference.
- Veloren's `ChunkGenerator` and pending-request handling were not read.

## Q7. Abuse resistance: who decides what is sent, rate limits, bounded decompression

### Takeaway
Luanti explicitly ignores client-reported zoom FOV "to prevent hacked clients from requesting distant terrain", and Veloren validates every chunk request against the view distance and drops it otherwise. The safest design is server-push, where clients never name chunks. Decompression on the client must be bounded: Veloren's `read_to_end` has no cap, which is a counter-example.

### Cited Findings
- Luanti takes the zoom FOV from the server-side object property, not from the client, to prevent hacked clients from requesting distant terrain. The client's wanted range is capped by the server's `max_block_send_distance` — [clientiface.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/clientiface.cpp)
- Veloren drops `TerrainChunkRequest` when the client is not present or the chunk is out of range (`chunks_request_dropped`), and disconnects clients that send unexpected message types — [terrain.rs](https://raw.githubusercontent.com/veloren/veloren/master/server/src/sys/msg/terrain.rs)
- Veloren's DEFLATE decompression uses `read_to_end` without a size cap, and its PNG decode allocates from the header size (`decoder.total_bytes()`) without a cap — [compression.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/net/src/msg/compression.rs)
- lz4_flex is fuzzed against corrupt block and frame input, but its docs page does not describe output-size limits — [docs.rs lz4_flex](https://docs.rs/crate/lz4_flex/latest)
- Minecraft's server-side view distance (Set Render Distance, 2-32) bounds what is sent, whatever the client asks for — [minecraft.wiki](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

### Inferences
- Do not add a `RequestChunk` client message. The only client inputs to streaming are the position (already validated by movement) and an optional `ChunkAck` / `ChunkBatchReceived { desired_rate }`. Clamp the rate server-side to [min, max], ignore acks for chunks that are not in flight (Luanti counts `m_excess_gotblocks`), and rate-limit acks.
- If a client-chosen view distance is allowed, clamp it to the server maximum (Hytale hosts recommend disabling client override; see Q1).
- Client-side decode: the maximum uncompressed size of a chunk is known (32,768 blocks × max bytes per block, plus palette). Decompress into a buffer of fixed capacity: lz4_flex `block::decompress_into` with a preallocated slice, or `zstd::bulk::decompress(data, MAX)`. Reject a size prefix larger than MAX before allocating, then run the existing validated `ChunkStorage::decode`. These exact function signatures were not verified in this session; check them on docs.rs. Fuzz the full path (`cargo fuzz` target on decompress + decode).

### Gaps
- No source quantified chunk-ack abuse (ack floods, fake rates) for Minecraft or Luanti.
- lz4_flex and zstd function signatures for bounded decompression were not read directly in this session.
