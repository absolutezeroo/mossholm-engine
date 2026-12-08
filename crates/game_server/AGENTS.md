# game_server: local rules

Run: `cargo run -p game_server` (listens on `127.0.0.1:5000`). Settings via environment variables (`src/config.rs`): `VOXEL_SERVER_ADDR`, `VOXEL_SEED`, `VOXEL_WORLD_RADIUS` (1 to 16, default 4), `VOXEL_NETCODE_KEY` (64 hex digits, default `game_net::DEV_PRIVATE_KEY`), `VOXEL_CONTENT_DIR`, `VOXEL_ALLOW_LAN=1` (explicit private LAN address; `0.0.0.0`, `::` and public addresses are always refused before the X1 gate). At most 16 simultaneous clients.
Structure: library (`ServerPlugin`, `ServerWorld`, config, `startup.rs`) + `main.rs` (settings, UDP socket, `LogPlugin`). `startup.rs` is shared with the integrated server of the `game` binary (ADR 0018): `add_server_plugins` (error handler, `MinimalPlugins` at one frame per tick, `ServerPlugin`; **no** `LogPlugin`, the integrated server logs through the client's), `load_core_pack`, `generate_world`, `start_netcode(app, config, transport)`. Keep both binaries on these functions so the integrated server runs exactly the dedicated server's code. Never depend on `game_client`. In-memory client + server tests: `tests/connection.rs`.

Headless binary exposed to the Internet. It is authoritative over the entire world state.

- **Every client message goes through validation** before touching the state. You must check:
  - the session bound to the connection (never an identifier supplied by the client);
  - ownership;
  - range and line of sight;
  - cooldowns, measured on the server;
  - state (dead, trading…);
  - rate (token bucket per connection and per message type).
  - Checklist: skill `server-authority-review`.
- An invalid message leads to a typed rejection, a counter and a `debug` log (no `warn` log on every packet: that is a DoS vector). Beyond a threshold, the client is disconnected. Never a panic.
- No unbounded work triggered by a client: the client **never** requests a chunk, the server pushes them within the interest cylinder (INV-18, ADR 0014); `ChunkAck` bounded by the number of chunks in flight and rate limited; per-client queues bounded (drop or disconnect on overflow).
- Streaming (`src/streaming.rs`, pure logic, no Bevy):
  - `Interest` is the **sent** region: cylinder `dx² + dz² <= R²`, `|dy| <= H`, clipped to the world bounds (default R = 8, H = 4, i.e. 1,773 chunks);
  - the client draws only `Interest::drawn()` (R − 2, H − 1), because it needs the 26 neighbors; unload only outside `retained()` (R + 2, H + 2);
  - order: squared distance then `ChunkPos`, never `HashMap` iteration;
  - `ClientChunks`: the queue is rebuilt (not extended) on every chunk change, and the in-flight window is never exceeded.
- Edits (`src/edit.rs`, ADR 0014): `check_and_apply` is the whole rule, pure and tested rule by rule (`src/edit/tests.rs`): per-connection token bucket (`EDIT_BURST` = 10, one token every `EDIT_REFILL_TICKS` = 6 ticks), the connection's player, `is_in_world`, chunk loaded, reach from the **server-side** eye (`EDIT_REACH` + `REACH_SLACK` = 6 blocks, to the closest point of the target block), then `game_sim::try_edit` with all players' boxes and the connection's cooldown. At most `MAX_EDIT_REQUESTS_PER_FRAME` = 8 requests read per connection per frame (the rest is dropped without a reply and counted). Accepted: revision and cached `ChunkData` updated, `BlockChanged` to all connected clients, **then** `EditAck` to the editor (same ordered channel). Rejected: `EditAck` `Rejected` with the actual block, counter in `EditLimiter`, `debug` log. No line of sight nor disconnection on a threshold yet (`ponytail:` in the code, #1812).
- Pre-game (ADR 0012): the player entity is created only after `Ready`; before that, any message outside pre-game is rejected and counted.
- No server reachable outside the machine or the local network before the X1 gate (INV-20).
- The tick (30 Hz proposed, ADR 0002) never blocks:
  - the DB, chunk compression and world generation go through `AsyncComputeTaskPool` or tokio tasks, with channels drained once per tick;
  - each chunk is serialized once per revision, then the result is reused for all clients.
- No rendering dependency (`cargo xtask deps-check`). Bevy without default features.
- Provide an explicit Bevy error handler (log with context + metric): a panic in a system must not kill the server.
- Logs via `tracing` with structured fields (`player_id`, `tick`). Never a password, token or plain-text IP in `info` logs.
