---
status: Proposed
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Network server and procedural generation.md`, notes `research_notes/Network server and procedural generation/chunk_streaming.md` and `lightyear.md`)
---

# ADR-0014: Chunks pushed by the server on a reliable ordered `World` channel, edits acknowledged by `seq` and checked by revision

> Direction approved by the owner on 2026-12-07: they asked for the server, the networking and procedural generation, and trust the research. Status left at "Proposed": to move to "Accepted" after review.

## Context and problem statement

The network loop (steps N4 to N6 of the plan, then S1 to S5) requires the server to send the world to the client and to broadcast block edits. ADRs 0003 and 0005 only gave a sketch of it ("separate reliable channel for chunks", "small reliable messages that carry the revision"). It remains to decide who chooses the chunks sent, in which order and at which rate, how an edit is ordered relative to the chunk it touches, how the client confirms or rolls back its predicted edits, and how the client meshes without blocking. It is a new channel with new semantics: an ADR is mandatory (INV-06).

Chunks are **not** replicated entities: going through bevy_replicon's replication would send a component of tens of KiB per chunk and would bypass the compressed bytes cache of ADR 0005. They go through our messages (`game_protocol`) and through **our** AOI; lightyear only provides reliability, fragmentation and priority.

## Decision drivers

- Authority (INV-01, INV-02): a client must never be able to make the server work on a chunk of its choice.
- Bounded work and memory on the server side, tick never blocked (INV-09).
- Correct ordering between a chunk and the edits that touch it, without a complicated buffer on the client side.
- Bandwidth: most chunks of a 32-layer world are uniform (air or stone).
- Simplicity for a solo developer: a single queue to reason about, rules testable through pure functions.

## Considered options

1. **Pushed by the server, a single reliable ordered `World` channel** (chunk data, unloads, block changes, edit acknowledgements), window of in-flight chunks regulated by a cumulative `ChunkAck`.
2. Pushed by the server, two channels (chunk data on one side, edits on the other, as in the sketch of ADR 0003), the client buffering edits that arrive before their chunk, according to the revision.
3. Pulled by the client (Veloren model: `TerrainChunkRequest`), the server checking the distance then dropping out-of-range requests.
4. Chunks as entities replicated by lightyear/replicon.

## Decision

Chosen option: **1**.

**Who chooses: the server, always.**
- There is **no** `RequestChunk` message. The only client inputs to streaming are the player's position, already validated by the simulation, and `ChunkAck { count: u16 }`.
- Since the channel is ordered, a cumulative counter is enough: "I have received `count` more chunks". The server caps `count` to the number of chunks actually in flight, counts the excess (like Luanti's `m_excess_gotblocks`) and rate limits the acks. The ack only serves **flow control**: retransmission is lightyear's job.

**Area of interest: a cylinder with hysteresis.**
- Wanted set: cylinder of horizontal radius `R` and half-height `H < R` (in chunks) around the player's chunk, clipped to the world bounds (Y ∈ [−512, 512), i.e. 32 layers). Proposed starting values: `R = 8`, `H = 4`, about 1,810 chunks against 4,913 for the equivalent cube (agent's calculation, not sourced). To be tuned by measurement.
- We load inside the cylinder `(R, H)` and unload outside the cylinder `(R + 2, H + 2)`, so that a player walking along a border does not cause back-and-forth.
- The wanted set is recomputed **only when the player changes chunk**.
- Send order: nearest to farthest by squared distance; ties are broken by `ChunkPos` order. The order is therefore deterministic and testable.
- Unloading: explicit and idempotent `ChunkUnload { pos }` message (unloading an absent chunk is not an error).
- Per-client state on the server side: `queued` / `in_flight` / `sent`.

**In-flight window.** The server sends a new chunk only if the window is not full. Start: fixed window, Luanti style (for example 32 chunks or 256 KiB in flight, values to be measured). Minecraft-style adaptive control (rate requested by the client) will only come if measurements call for it.

**Uniform chunks sent almost for free.** In our case, an absent chunk means "unknown" and the controller freezes the player in it (ADR 0008): we must therefore also send air chunks. `ChunkStorage::Uniform(id)` goes out as `ChunkPayload::Uniform(BlockId)` (position, revision, two bytes), **without compression**. The others go out as `ChunkPayload::Encoded(..)`, bounded (size and codec: ADR 0005, amendment of 2026-12-07).

**A single `World` channel, server → client, `OrderedReliable`, low priority.** It carries `ChunkData { pos, revision, payload }`, `ChunkUnload { pos }`, `BlockChanged { pos, block, revision }` and `EditAck { seq, result }`, in an enum dedicated to this (channel, direction) pair. The client therefore never sees an edit before its chunk. We accept head-of-line blocking: an edit ack may wait behind the chunks in flight; the window bounds this delay and the channel's low priority lets movement go first. The channels will only be split if a measurement shows a bothersome edit latency (a new ADR, then).
  - Supplemented by ADR 0019 (2026-12-08): `ChunkData` will also carry the biome map (paletted 32 × 32 ids) of its column, for the client-side tint.

**Edits: `seq` per player, revision per chunk.**
- The client sends `EditRequest { seq: u32, edit }` on the client intent channel (reliable ordered, ADR 0003). `seq` is local to the client and increasing.
- The server validates (token bucket, `is_in_world`, chunk loaded, reach measured from the **server** eye + 1 block, `try_edit` with all players, `BlockId` checked against the registry), applies, then answers `EditAck { seq, result }`. On refusal, the ack carries the **actual block**, which the client puts back.
- Each chunk carries a `ChunkRevision(u32)` (planned by ADR 0005, type added to `game_voxel` at step N2), incremented on each modification. Each `BlockChanged` carries the new revision.
- The server sends a `BlockChanged` only to clients whose `sent` set contains the chunk. A chunk still queued will be read at its latest revision when it is sent.
- On the client side, a received revision must equal `local + 1`. Thanks to the single channel, a gap is a bug: it is logged and causes a disconnection (the client reconnects and reloads cleanly).
- The client's edit prediction (pending edits until the `EditAck`) lives **outside `FixedMain`**, because lightyear's rollback replays all of `FixedMain` (ADR 0002, amendment of 2026-12-07).

**Server: nothing heavy in the tick.** Generation, encoding and compression run in `AsyncComputeTaskPool`; the `Task`s are picked up without waiting by `bevy::tasks::futures::check_ready`. Per-player caps and a global task cap prevent a fast player from starving the others. The compressed bytes are cached by `(ChunkPos, ChunkRevision)` and shared through `Arc<[u8]>` among all recipients. tokio stays reserved for the I/O of `game_persistence`. As long as persistence does not exist: a revision 0 chunk is unloaded after a grace delay (Luanti: 29 s), since it can be regenerated; a modified chunk stays in memory.

**Client: meshing off the main thread.**
- The main thread copies the chunk and its 26 neighbours (27 chunks) into a `game_voxel::Neighbourhood`, then starts a meshing task that samples the 34³ padded chunk from it (`PaddedChunk::from_neighbourhood`), meshes it and builds the Bevy `Mesh`; the main thread only inserts the asset and spawns the entity, under a budget of N uploads per frame. A chunk known empty from its uniform storages (all air, buried opaque) gets no task and no neighbour wait. (Corrected 2026-12-09: sampling the 34³ blocks on the main thread cost up to ~190 ms a frame in dev builds, commit 283ca0b; the `Mesh` build and the empty-chunk shortcut moved off the main thread at step P1 of `reports/Rendering performance.md`. Amended 2026-12-09, step P3: `VoxelWorld` holds `Arc<ChunkStorage>`, so the 27 chunks are shared snapshots, not copies (an edit copies a chunk a task still holds, `Arc::make_mut`); the upload budget is main-thread time with a floor and a ceiling of uploads per frame, and both queues favour chunks in front of the camera.)
- A task starts only when **all 26 neighbours are present or outside the world** (otherwise AO and border faces are wrong). The outer ring of the AOI therefore serves as data without ever being meshed.
- Each task carries the revision of its chunk; a stale result, or one meant for an unloaded chunk, is dropped.
- Remeshing triggered by an edit stays synchronous, on at most 8 chunks (`ChunkPos::chunks_to_remesh`), so that the chunk and its neighbours change in the same frame. (Clarified 2026-12-09, step P1: these chunks are meshed in parallel in a `ComputeTaskPool` scope that the frame waits for, each reading its 27 chunks borrowed from the world, never 34³ `VoxelWorld::block` calls on the main thread.)

> Summary: in the context of an authoritative server that broadcasts an editable voxel world, facing the risk that a client makes the server work or sees an edit before its chunk, we choose to push chunks within an interest cylinder with hysteresis, on a single reliable ordered channel regulated by a window and a cumulative ack, with edits acknowledged by `seq` and checked by revision, to get bounded, deterministic streaming without a reordering buffer, accepting head-of-line blocking between chunks and edits.

### Consequences

- Positive: no client message names a chunk; server work depends on the validated position, not on the client's requests.
- Positive: the client never has to reorder chunks and edits; the revision only serves to check and to index the cache.
- Positive: uniform chunks, the majority, cost a few bytes.
- Negative: head-of-line blocking on the `World` channel (edit latency under heavy streaming), to be measured.
- Negative: per-client state (`queued` / `in_flight` / `sent`) to maintain on the server side, and window rules to test.
- Code and agents:
  - new messages in `game_protocol` (`WorldToClient`, `ChunkPayload`, `ChunkAck`, `EditRequest`, `EditAck`, `BlockChanged`), each with `PROTOCOL_VERSION` + 1, changelog entry, golden, proptest and fuzz target (INV-06);
  - `ChunkRevision`: added to `game_voxel` (step N2);
  - new invariant INV-18 (the client never names a chunk) in `docs/INVARIANTS.md`;
  - `crates/game_server/AGENTS.md` and `crates/game_net/AGENTS.md` updated;
  - terms added to `docs/GLOSSARY.md` (interest cylinder, hysteresis, in-flight window, `ChunkAck`, edit `seq`, `EditAck`).

### Confirmation

- Pure functions tested by proptest (step S1): no chunk outside the world; no back-and-forth when walking along a border; deterministic order.
- Step S2: the window is never exceeded; an excess ack is ignored and counted; the flow of acks is limited.
- Step N6: one rejection test per edit validation rule; accepted edit seen by a second client; refusal ⇒ block restored; review by the `reviewer` subagent.
- Step S3: headless App where the tick does not block during generation; cache invalidated by an edit; caps respected.
- Step S5: pure test of the "neighbours ready" rule; visual check with no hole and no wrong AO at borders.
- To be called into question if the latency of an `EditAck` under streaming exceeds a bothersome threshold (to be set, for example 200 ms at p95 on a local network), which would justify a separate channel for edits.

## Pros and cons of the options

### 2. Two channels
- Pro: an edit never waits behind chunks.
- Con: an edit can arrive before its chunk; the client must buffer by revision, more code and more cases to test, for an unmeasured gain.

### 3. Pulled by the client
- Pro: the client regulates its own rate.
- Con: the client names chunks; each request must be validated and limited, and a modified client can target distant terrain (Luanti even ignores the zoom FOV declared by the client for this reason).

### 4. Chunks as replicated entities
- Pro: no protocol to write.
- Con: components of tens of KiB, no shared compressed bytes cache, no control over the order or the window.

## Open points and references

- Values of `R`, `H`, the window and the upload budget: to be measured (bots, `LinkConditionerConfig`).
- **Verified (step S5)**: dropping a bevy_tasks `Task` cancels it (`impl Drop for Task` calls `set_canceled` in async-task 4.8.0, re-exported by bevy_tasks 0.20.1).
- Persisting all generated chunks or regenerating untouched chunks: future persistence ADR (the `game_worldgen` crate, ADR 0015, makes regeneration possible).
- **Step N6 (2026-12-08), deviations accepted**: `BlockChanged` goes to all connected clients, since each one still receives the whole world (the `sent` set arrives with S1/S2). A revision gap on the client side is logged and the chunk marked stale, **without** disconnection: lightyear 0.31.0 does not reliably disconnect a single client (#1812), to be revisited with S2 or X1. Intents go through `IntentChannel` (`ClientIntent`), revisions live in the server's cached `ChunkData`, and a request beyond 8 per frame is dropped without an answer (the client settles it with the next ack). Line of sight not verified.
- **Step S2 (2026-12-08), deviations accepted**: the window counts chunks only (`streaming_window`, default 32, no byte bound yet). At most a window of `ChunkAck` is read per link and server frame (an honest ack covers at least one chunk sent in an earlier frame), the rest dropped and counted; an empty ack counts as excess. No disconnection past an excess threshold yet (#1812, X1). The world is still finite: a wanted chunk the server does not hold is skipped and forgotten until the player changes chunk (S3 adds the "generating" state). A refused edit's `EditAck.actual` is air when the editor does not hold the chunk. The cached `ChunkData` is cloned per recipient (no `Arc<[u8]>` before S3). `ChunkAck` rides the existing `IntentChannel` (protocol v4), no new channel.
- **Amendment (2026-12-08, step S2 security review): the window is a flow-control hint, a server-side byte budget is the real bound.** `ChunkAck` frees window slots on the client's word alone: a modified client can acknowledge what it never received and make the server queue chunks faster than the transport delivers them. Every `ChunkData` is therefore also gated by a per-link byte token bucket that depends on nothing the client says (`streaming_bytes_per_tick`, default 256 KiB per tick, ceiling 2 MiB; `streaming_burst_bytes`, default 2 MiB, ceiling 16 MiB; a chunk is never split, so a tick may overdraw by one message). What lightyear holds for a link thus grows at most at that rate, and stops at the interest cylinder. Excess plus dropped acks past `streaming_ack_abuse_threshold` (default 64; an honest client has none) log one `warn` and throttle the link to an eighth of its budget, without burst; disconnection waits for #1812 (X1). The throttle is a heuristic that only catches sloppy cheaters: a client that acknowledges exactly what is in flight, early, is not detectable this way, and only the budget is a guarantee. lightyear 0.31.0 does not expose the unacknowledged bytes of a reliable channel (`Transport::senders` and `ReliableSendState` are crate-private), so the budget cannot follow the real delivery yet.
- **Step S3 (2026-12-08), as implemented**: the world is generated on demand (`crates/game_server/src/world/`). Only the spawn area (`spawn_pregen_radius`, default 3, around the top of the generated column at the world origin) is generated synchronously at startup, and it is pinned. The chunks to generate come from the clients' own send queues (the interest cylinder around the validated position, INV-18), merged by distance to the nearest interested player; generation and encoding run in `AsyncComputeTaskPool`, finished tasks are picked up with `check_ready`; per-tick and in-flight caps (`generation_tasks_per_tick`, `generation_max_tasks`, `generation_results_per_tick`) are global rather than per player: the merge by distance already serves the nearest needs first, whoever they belong to. A queued chunk not generated yet blocks its client's queue (strictly nearest first) instead of being skipped. Unloading: an unmodified chunk outside every stream's retained cylinder for `chunk_unload_delay_ticks` (default 900, 30 s) is dropped; a modified chunk stays in memory until chunk persistence (ADR 0006). Since edits now reach an endless world, that memory is capped (security reviews of S3), with the existing `EditAck` refusal (no protocol change): each connection may modify at most `max_modified_chunks_per_client` new chunks (default 1,024; `EditRejection::ModifiedChunkQuota`, one `warn` per connection), so one client cannot use up the room of the others, and the server holds at most `max_modified_chunks` (default 4,096, code ceiling 16,384, about 128 KiB each at worst; `EditRejection::ModifiedChunksFull` for everyone, one `warn` per server as an operator alert). Edits inside chunks already modified, by anyone, keep working. The quota lives on the connection: a reconnecting player starts afresh (never blocked for good), so one player's simultaneous or successive connections (4 at the defaults) can still fill the global cap, never exceed it; a quota following the player (`PlayerId`) needs accounts. An unset quota follows a lowered global cap. Chunk persistence lifts the pinning and both caps. A panic of the generator is caught in its task and fails only that chunk. Deviations: the cache still holds one `ChunkData` per chunk, cloned per recipient (no `Arc<[u8]>`, no compression: step S4); a task is not cancelled when its chunk stops being wanted (it finishes, then the chunk is unloaded after the delay).
- Sources (consulted on 2026-12-07): minecraft.wiki *Java Edition protocol/Packets* (Chunk Batch Received, Acknowledge Block Change, Unload Chunk, Set Center Chunk); Luanti `src/server/clientiface.cpp` and `builtin/settingtypes.txt` (50 blocks in flight per client, `m_excess_gotblocks`, 29 s); Veloren `server/src/sys/msg/terrain.rs`, `chunk_serialize.rs`, `chunk_send.rs`; docs.rs `bevy_tasks::futures::check_ready` (0.20.1).
- **Amendment (2026-12-10): the client requests its view distance; the server caps it, rate limits it and answers with what it grants.** Owner's request (Minecraft's render distance, C5 line of `docs/specs/0020-configuration.md`). Protocol v7.
  - Messages: `ClientIntent::SetViewDistance { chunks: u8 }` on `IntentChannel`, `WorldToClient::ViewDistance { chunks: u8 }` on `World` (both appended at the end, no new channel). The request names a **radius** around the player's server-validated position, never a chunk: INV-18 holds, and the server's work stays bounded by its own cap.
  - A request, never trusted: every byte decodes; the server clamps it to `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX` (2 to 32: below 2 the client draws nothing, 32 is `MAX_STREAMING_RADIUS`), counting out-of-range values (`clamped_view_requests`; clamping rather than rejecting, because a larger value only means "as far as allowed" and the cap applies anyway), then caps it: effective radius = min(request, cap). A dedicated server's cap is `streaming_radius`, which is also the radius of a client that never asked (unchanged behaviour for old or minimal clients). The integrated server's cap is the code ceiling unless `streaming_radius` was set explicitly (any configuration origin but the code default), so the single player's setting is not held back by the dedicated default (Minecraft's single player); its default before the first request is still `streaming_radius`.
  - Rate limit: recording a request is constant work (the latest value replaces the pending one, each replaced request counted in `superseded_view_requests`); at most one is applied per `view_distance_cooldown_ticks` (new server setting, default 15 ticks = 0.5 s, ceiling 300) per link, and every applied request is answered. A flood costs one cylinder rebuild per cooldown, the cost of a chunk change.
  - Effect, per link only: the cylinder's radius changes (`ClientChunks::set_interest`, the half-height stays the server's `streaming_half_height`), recomputed around the same centre exactly like a chunk change: growing queues only the missing chunks, nearest first, within the unchanged window, byte budget and generation caps; shrinking drops the queued chunks outside and sends `ChunkUnload` for those outside the new retained cylinder (`R + 2`), before the `ViewDistance` answer on the same ordered channel. Generation and unloading follow each stream's own retained cylinder (`Retained` in `world.rs`), so they need no change.
  - Fog: the cap can be below the request, so the client fits its fog to the server's answer (and to its own request until it arrives): opaque at `(R − 2) × 32` blocks, where the drawn region (`Interest::drawn`) may end, starting at a fraction of it (`toon::fog::FogSettings`).
  - Tests: `streaming/stream.rs` (cap, clamp, rate limit, same radius, shrink), `client_state.rs` (`set_interest`), `tests/connection.rs` (`a_view_distance_request_is_capped_clamped_answered_and_streamed`, `view_distance_requests_are_rate_limited_and_the_latest_wins`), `game_client` `net/tests/streaming.rs` (`each_client_streams_its_own_view_distance`: two links, two chunk sets), `game` (`the_integrated_server_grants_the_requested_view_distance`), `config/tests.rs` (integrated cap).
- **Amendment (2026-12-09, step P2 of `reports/Rendering performance.md`): a dedicated generation pool, and stale generation cancelled.** Generation and encoding no longer run on Bevy's `AsyncComputeTaskPool`: that pool is process-wide, and in the `game` binary (ADR 0018) the client meshes on it, behind one FIFO without priority, so a mesh task waited behind up to `generation_max_tasks` queued generation tasks. The server owns its own `bevy::tasks::TaskPool` (`TaskPoolBuilder`, threads named `worldgen (i)`), built at the first task with `generation_threads` threads (server setting, ADR 0020; 0, the default, is a quarter of the logical cores, at least 1; ceiling 32), and joined when the server's world is dropped, after its tasks are cancelled. Compression (S4) and the database keep `AsyncComputeTaskPool` and tokio. The S3 deviation "a task is not cancelled when its chunk stops being wanted" is lifted: each tick, before starting tasks, the server drops the task of every chunk outside all streams' retained cylinders and not pinned, the same rule as unloading, so a task is cancelled exactly when its result would be due for unloading. A queued task never runs; a running one finishes its chunk and the result is discarded. The freed slots serve the chunks now wanted at once. The check is bounded: at most `generation_max_tasks` tasks against each stream, per tick.
- **Amendment (2026-12-10, stages 2 and 6 of `research_notes/Rendering performance/view_distance_scaling.md`): the send order is precomputed, and view-aware.** Status: Proposed, like the ADR.
  - Incremental queue (no semantic change): "the queue is rebuilt when the player changes chunk" becomes "the queue restarts from its first chunk". Each cylinder shape has one offset table sorted once and shared by every client (`streaming/order.rs`); a client's queue is that table walked from a cursor, skipping the chunks it holds. The order around any centre is the former `(d², ChunkPos)` sort, entry for entry (translation invariance, tested against the full sort for several radii and centres). A chunk crossing no longer sorts ~29,000 entries at view distance 32; for a move to an adjacent chunk only the part of the retained cylinder left behind is examined for unloads.
  - Send order: "nearest first by squared distance, ties by `ChunkPos`" becomes "by squared distance scaled by `(1 − b × max(0, cos θ))²`, θ the angle between the player's horizontal heading and the direction to the chunk, then squared distance, then `ChunkPos`", like the client's meshing order (`meshing::ViewPoint`). `b` is a new server setting, `streaming_view_bonus` (percent, 0 to 90, default 50; 0 restores the plain order). Integers only (Q16 trig tables of `game_sim`, `isqrt`): deterministic and testable. The heading is the yaw of the player's last applied `MoveInput` (no new message, no protocol change), quantized into 16 sectors with hysteresis, one shared table per sector; a sector change is applied at most once per `view_distance_cooldown_ticks`. Generation follows the same key. The same chunks are sent: the retained cylinder stays isotropic, nothing behind the player is unloaded or skipped, only sent later. The yaw comes from the client but only reorders its own cylinder (no new data, bounds or budgets: INV-18 holds); a client spinning its yaw costs one walk restart per cooldown.
  - Bounds (INV-02, security review): clients pick two parts of a table's key (view distance, heading sector), so table work and memory are capped whatever they send. The nearest-first tables of every reachable radius are built at start-up (about 30 sorts, once). View-aware tables are built at most `MAX_VIEW_TABLE_BUILDS_PER_TICK` (1) per tick for all clients together and held within `MAX_VIEW_TABLE_BYTES` (16 MiB, tables in use included, least recently used unused ones evicted first); past either cap a link keeps its current order (nearest first after a view distance change) and retries later. Per link: sector hysteresis and at most one order switch per `view_distance_cooldown_ticks`.
  - Expected effect: no fewer chunks sent, but the visible part of the cylinder fills about twice as fast as the whole (estimate in the note, §5.1). The F4 free camera keeps the orbit camera's heading in the input, so the order follows the player, not the free camera.
