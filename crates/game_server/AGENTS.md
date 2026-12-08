# game_server: local rules

Run: `cargo run -p game_server` (listens on `127.0.0.1:5000`; writes `server.ron` in the working directory on first start). `game_server --print-config-template` prints the default file.

Configuration (`src/config/`, ADR 0020, INV-22): code default < `server.ron` < allowlisted variable, validated once with every error listed (unknown key with its line and column), then the X1 exposure check (INV-20) on the **merged** bind address. All fields and ranges are in `config/server.ron.example` (generated, checked by `cargo xtask config-template --check`); a ceiling setting may lower the code constant, never raise it. Environment variables:

| Variable | Field | Notes |
|---|---|---|
| `VOXEL_SERVER_CONFIG` | — | path of the file; must exist when set (only the default `server.ron` is created from the template; solo: optional) |
| `VOXEL_BIND_ADDR` | `bind_addr` | default `127.0.0.1:5000`; `0.0.0.0`, `::` and public addresses always refused before X1 |
| `VOXEL_SERVER_ADDR` | `bind_addr` | deprecated alias, read with a warning; `VOXEL_BIND_ADDR` wins; ignored by the integrated server (it is the client's "connect to") |
| `VOXEL_ALLOW_LAN` | `allow_lan` | `1` or `0` (anything else is an error); allows an explicit private LAN address |
| `VOXEL_SEED` | `seed` | logged at `debug` only; used when the world is created (C2 moves it to `world.ron`) |
| `VOXEL_SPAWN_PREGEN_RADIUS` | `spawn_pregen_radius` | 0 to `MAX_SPAWN_PREGEN_RADIUS` (8), default 3: the spawn area generated at startup and pinned |
| `VOXEL_WORLD_RADIUS` | `spawn_pregen_radius` | deprecated alias (the finite world's radius before S3), read with a warning; the new name wins. The file key `world_radius` likewise |
| `VOXEL_CONTENT_DIR` | `content_dir` | default: the repository's `content/` of the build |
| `VOXEL_NETCODE_KEY` / `VOXEL_NETCODE_KEY_FILE` | netcode key | 64 hex digits, or a file holding them; never in `server.ron`; held in `secrecy::SecretBox` (`Debug` redacted), default `game_net::DEV_PRIVATE_KEY` |

File-only fields: `max_players` (≤ `MAX_PLAYERS` = 16), `streaming_radius`/`streaming_half_height`/`streaming_window`/`streaming_bytes_per_tick`/`streaming_burst_bytes` (≤ `MAX_STREAMING_RADIUS`, `MAX_HALF_HEIGHT`, `MAX_WINDOW`, `MAX_BYTES_PER_TICK`, `MAX_BURST_BYTES`), `streaming_ack_abuse_threshold` (all read through `ServerConfig::streaming_limits`), `max_input_messages_per_frame`, `edit_burst`, `edit_refill_ticks`, `max_edit_requests_per_frame`, `worldgen_column_cache`, `generation_tasks_per_tick`/`generation_max_tasks`/`generation_results_per_tick`/`chunk_unload_delay_ticks` (≤ the `MAX_*` of `world/generation.rs` and `world/unload.rs`, read through `ServerConfig::world_limits`), `log_filter` (`RUST_LOG` adds on top). `ServerConfig` is not a resource (it holds the key): systems read the narrow resources `add_server_plugins` inserts (`EditLimits`, `game_net::InputLimits`, `streaming::StreamingLimits`, `WorldLimits`). Never a new `std::env::var` outside `src/config/`.

Structure: library (`ServerPlugin`, `ServerWorld`, config, `startup.rs`) + `main.rs` (configuration, UDP socket, `LogPlugin`). `startup.rs` is shared with the integrated server of the `game` binary (ADR 0018): `add_server_plugins(app, &config)` (error handler, `MinimalPlugins` at one frame per tick, `ServerPlugin`, the config's limits; **no** `LogPlugin`, the integrated server logs through the client's), `load_core_pack(content_dir)`, `generate_world(&config, …)` (spawn point and spawn area, synchronous), `start_netcode(app, config, transport)`. Keep both binaries on these functions so the integrated server runs exactly the dedicated server's code. Never depend on `game_client`. In-memory client + server tests: `tests/connection.rs`.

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
- Streaming (`src/streaming.rs`; `interest.rs` and `client_state.rs` are pure logic, no Bevy; `stream.rs` is the Bevy side):
  - `Interest` is the **sent** region: cylinder `dx² + dz² <= R²`, `|dy| <= H`, clipped to the world bounds (default R = 8, H = 4, i.e. 1,773 chunks);
  - the client draws only `Interest::drawn()` (R − 2, H − 1), because it needs the 26 neighbors; unload only outside `retained()` (R + 2, H + 2);
  - order: squared distance then `ChunkPos`, never `HashMap` iteration;
  - `ClientChunks`: the queue is rebuilt (not extended) on every chunk change, and the in-flight window is never exceeded;
  - `ChunkStream` (component on each connected link, inserted at `Connected` with the player): `stream_chunks` recentres it when the player's `SimPos` changes chunk (`ChunkUnload` for what leaves `retained()`), then sends from the `ChunkMessages` cache (`BTreeMap<ChunkPos, _>`), nearest first, while **both** the window has room and the link's byte budget is positive. The window is only a flow-control hint (a modified client can ack what it never received); the byte budget (token bucket refilled every tick, capped by a burst, `message_cost` per message) depends on nothing the client says and is the real bound (ADR 0014 amendment). Strictly nearest first: sending stops at the first queued chunk not generated yet (`Availability::Pending`, it stays queued); a chunk the server will never have (`ChunkGeneration::missing`: out of the world, failed generation) is dropped and forgotten until the next centre change;
  - `ChunkAck` (read by `edit::handle_intents`, the single `ClientIntent` reader): at most a window of acks read per link and frame (an honest ack covers at least one chunk sent earlier), never frees more than the chunks in flight; excess and empty acks counted in `excess_acks`, acks over the cap in `dropped_acks`, `debug` log per ack; past `streaming_ack_abuse_threshold` (excess + dropped), one `warn` and the link is throttled to `1/THROTTLE_DIVISOR` of its budget, no burst (no disconnection: #1812).
- World (`src/world.rs`, step S3): only the spawn area (`spawn_area`, `spawn_pregen_radius`, around the top of the generated column at the world origin) is generated at startup, and pinned. The rest is generated on demand **off the tick** (`world/generation.rs`): `spawn_generation` takes from each stream's queue the chunks neither loaded nor in progress (`ClientChunks::to_generate`, a cursor skips the handled prefix, at most `SCAN_PER_STREAM` entries per tick), merges them by distance to the nearest interested client (ties by `ChunkPos`), and runs `WorldGenerator::generate_chunk` + encoding in `AsyncComputeTaskPool` tasks (`generation_tasks_per_tick`, `generation_max_tasks`); `collect_generated` polls them with `check_ready` (never blocks) and loads at most `generation_results_per_tick` into `VoxelWorld` + `ChunkMessages` (always together), never over a loaded chunk. Unloading (`world/unload.rs`): a bounded sweep per tick; a chunk outside every stream's retained cylinder and not pinned is dropped after `chunk_unload_delay_ticks` **only at revision 0** (regenerated identically); a modified chunk stays in memory until chunk persistence (`ponytail:`). An edit never loads nor generates a chunk.
- Edits (`src/edit.rs`, ADR 0014): `check_and_apply` is the whole rule, pure and tested rule by rule (`src/edit/tests.rs`): per-connection token bucket (`EditLimits`, defaults `EDIT_BURST` = 10, one token every `EDIT_REFILL_TICKS` = 6 ticks), the connection's player, `is_in_world`, chunk loaded, reach from the **server-side** eye (`EDIT_REACH` + `REACH_SLACK` = 6 blocks, to the closest point of the target block), then `game_sim::try_edit` with all players' boxes and the connection's cooldown. At most `max_edit_requests_per_frame` (ceiling `MAX_EDIT_REQUESTS_PER_FRAME` = 8) requests read per connection per frame (the rest is dropped without a reply and counted). Accepted: revision and cached `ChunkData` updated, `BlockChanged` to the connected clients whose stream holds the chunk (in flight or sent; a queued chunk goes out later at its latest revision), **then** `EditAck` to the editor (same ordered channel). Rejected: `EditAck` `Rejected` with the actual block (air if the editor does not hold the chunk), counter in `EditLimiter`, `debug` log. No line of sight nor disconnection on a threshold yet (`ponytail:` in the code, #1812).
- Pre-game (ADR 0012, planned step N7; today the player is created at `Connected`): the player entity is created only after `Ready`; before that, any message outside pre-game is rejected and counted.
- No server reachable outside the machine or the local network before the X1 gate (INV-20).
- The tick (30 Hz proposed, ADR 0002) never blocks:
  - the DB, chunk compression and world generation go through `AsyncComputeTaskPool` or tokio tasks, polled without waiting (`check_ready`) or with channels drained once per tick (generation: `world/generation.rs`, tested by `ticks_go_on_while_generation_is_pending_and_caps_hold`);
  - each chunk is serialized once per revision, then the result is reused for all clients.
- No rendering dependency (`cargo xtask deps-check`). Bevy without default features.
- Provide an explicit Bevy error handler (log with context + metric): a panic in a system must not kill the server.
- Logs via `tracing` with structured fields (`player_id`, `tick`). Never a password, token or plain-text IP in `info` logs.
