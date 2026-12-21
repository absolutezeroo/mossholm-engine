# Architecture

This document describes the project at a high level: it is the map of the country, not the atlas of each region. It only changes when the structure changes, which should happen once or twice a year.
Types are referred to **by name**, without links: use symbol search (rust-analyzer, `grep`).
Names marked *(planned)* do not exist yet. They are the names to use when they are created.

## Overview

A cartoon-style voxel survival sandbox with realistic mechanics (seasons, food, heat, crafting in steps), built for large servers: 100 players with ease, 1000 as the target (ADR 0029). The world is a grid of blocks split into 32³ chunks. It is edited by players and simulated by **an authoritative server**.

```
                 inputs (unreliable, numbered by tick)
   ┌──────────┐  intents (reliable: break block, use item)           ┌──────────────┐
   │  client  │ ───────────────────────────────────────────────────▶ │   server     │
   │ (Bevy)   │                                                      │ (Bevy        │
   │          │ ◀─────────────────────────────────────────────────── │  headless)   │
   └──────────┘  replicated state (deltas, AOI), pushed chunks and   └──────┬───────┘
     predicts the local player,  edits (`World` channel, ADR 0014)          │ tasks
     interpolates the others                                                 ▼
                                                              own pool: worldgen;
                                                              AsyncComputeTaskPool:
                                                              compression; tokio: DB
```

The cycle of a server tick (30 Hz proposed, ADR 0002):

1. Drain received messages. Each intent is validated; a rejection is counted.
2. Apply the inputs of tick N.
3. Run `SimPlugin` in `FixedUpdate`.
4. Run server-only logic (drops, block updates triggered by events, catch-up of the processes a player observes).
5. Compute each client's AOI.
6. Replicate visible changes and push chunks within the bandwidth budget.
7. Queue persistent writes for the world database's writer thread (`try_send` on a bounded queue), never waiting; its replies are drained once per tick.

On the client side, `game_sim` runs on the same ticks to **predict** the local player. When server state arrives, the client reconciles by replaying unacknowledged inputs. Other entities are **interpolated** in the past.

### Cost model (ADR 0029)

Every mechanic is designed so that the server's cost follows player activity, never the size of the loaded world:

1. No periodic sweep over loaded blocks (no "random ticks").
2. A process that lasts (crop growth, food spoilage, firing, cooling) stores its start time and is evaluated when someone observes it or when its chunk loads (catch-up), never stepped every tick while nobody looks. The catch-up itself is bounded (capped steps, capped elapsed time replayed).
3. Block updates (falling soil, collapses) are triggered by events (a neighbour changed), never by polling.
4. Climate and seasons are pure functions of position, seed and world time, not stored state advanced every tick.
5. Bandwidth per player stays within a budget (chunks, entities; ADR 0003, 0014).

The 1000-player target is checked by a load test with bots (tick duration, replication cost per client, memory, bytes per client), not assumed. Known limits on the way (ADR 0029): our `MAX_PLAYERS` ceiling (16), lightyear netcode's default client cap (256, configurable), and Replicon's change collection, which grows with entities × components × clients.

## Code map

The workspace is flat, with a virtual manifest; each `crates/<name>` folder bears the name of its crate (ADR 0001). Dependencies only go one way, checked by `cargo xtask deps-check`:

```
game_voxel ◀── game_protocol ◀── game_sim ◀── game_net ◀── game_server, game_client
     ▲               ▲                                          │
     └──────── game_persistence ◀───────────────────────────────┘ (server only)

game_voxel ◀── game_content ◀── game_sim, game_server, game_client      (ADR 0010)
game_voxel, game_content ◀── game_worldgen ◀── game_server (only)       (ADR 0015)
game_client, game_server ◀── game (only crate that depends on both)     (ADR 0018)
game_net, game_sim, game_protocol ◀── game_bots (load-test bots)       (ADR 0030)
```

### `crates/game_voxel`
Pure voxel data, without Bevy.
- Coordinates: `BlockPos`, `ChunkPos`, `LocalPos`. Blocks: `BlockId`.
- Block registry (ADR 0009): `BlockRegistry` (flat tables indexed by `BlockId`), `BlockDef`, `BlockFlags` (including `LIQUID` *(planned, ADR 0017)* for static water), `AIR_NAME` (`mossholm:air` = `BlockId::AIR`).
- Storage: `ChunkStorage` (Uniform / Paletted / Direct), its versioned codec (`encode` / `decode`, `CHUNK_FORMAT_VERSION`), and `ChunkRevision` (ADR 0005 and 0014).
- Meshing: `mesh_naive` takes a 34³ `PaddedChunk`, the registry and the `BlockAppearances` table (per block and face: texture array layer + `FaceFlags`, client-only data, ADR 0022) and produces one quad per visible face, with AO, tiling UVs (upright on side faces) and the face's layer and flags; `mesh_greedy` (`mesher/greedy.rs`, binary greedy meshing) draws the same visible surface with merged quads, proven face by face against `mesh_naive` (`mesher/unit_faces.rs`); the client meshes with `mesh_greedy` (fly benchmark: 39 % fewer vertices on screen, same pixels), `mesh_naive` stays the reference.
- Spatial: `SubBlockPos` and `Aabb` (1/4096 of a block, ADR 0007), `raycast` (client aiming), world bounds `is_in_world`.
- Format: ADR 0005.

### `crates/game_protocol`
Wire format, without Bevy or I/O.
- `ChunkData` will carry the biome ids of its column (`BiomeId` *(planned)*, paletted 32 × 32 plane, ADR 0019).
- `PROTOCOL_VERSION`, `MoveInput` (movement input for one tick: `yaw: u16`, `buttons: u8`), one message enum per (channel, direction): `WorldToClient` (`world.rs`, chunks and edits pushed by the server) and `ClientIntent` (`edit.rs`, `EditRequest`). Pre-game messages (`pre_game.rs`, protocol v9, step N8): `PreGameToClient` (`Announce`, `Snapshot`, `Refused`) and `PreGameToServer` (`RequestSnapshot`, `Ready`) on `PreGameChannel`.
- Positions on the wire: the simulation's `i32` in 1/4096 of a block, sent as is (ADR 0007). Network identifiers: `NetEntityId`, `PlayerId`, `ItemId` *(all planned)*.
- History: `crates/game_protocol/PROTOCOL_CHANGELOG.md`.

### `crates/game_content` (ADR 0010)
Pure content logic, without Bevy or I/O; depends on `game_voxel` only.
- RON parsing of `pack.ron` manifests and of definitions, one file per definition (`blocks/<name>.ron`, id `<pack>:<name>` from the path, ADR 0011 amendment), validation that collects all errors and names each bad file (ADR 0009, 0011).
- Pack load order; a world's ids from its persisted name table (`assign_block_ids(content, table)`, pure, ADR 0009: known names keep their id, new ones are appended after the largest, removed ones stay as named `UNKNOWN_BLOCK` placeholders, ids never reused, `mossholm:air` = 0); `content_hash` (ADR 0012: BLAKE3 of `CONTENT_HASH_VERSION` and the postcard encoding of the definitions in id order).
- `worldgen.ron` → `WorldgenSettings` (`load_worldgen`): plain data (sea level, terrain and shore blocks, surface depth, bedrock floor, noises, splines, density, biomes), validated against the registry; `game_worldgen` turns it into a generator.
- `characters/<name>.ron` → `SkinsDef` (`load_skins`, ADR 0043): body shapes (boxes on the bones, one skin layout each), skin layers by category, tint channels and palettes of ramps, geometry parts, the default look; `validate_layer_pixels` for a decoded layer, `validate_look` and `resolve_look` (a look declared by names resolved to the nearest valid one, never refused), `composite_texel` the reference the client's shader mirrors; paths confined to the pack.
- `assets/blocks/<name>.ron` → `ResolvedAppearances` (`load_core_appearances`, ADR 0022): per-face texture names (`all`, `top_bottom_side`, `faces`) and an optional tint, checked against the registry (every block but air needs one) and the names of `assets/textures/blocks/*.png`; the used textures, sorted, become array layers 1.. (layer 0 = missing texture), at most `MAX_TEXTURE_LAYERS` = 256.
- The binaries read the files and pass it `&str`s: for a folder of definitions, `(file name, contents)` pairs, dotfiles left out, sorted (`read_block_files` in `game_server::startup` and its twin in `game_client::content`). Feature `test-support`: the shipped `core` pack embedded with `include_str!`, for other crates' tests and benches.
- `config` module (ADR 0020): shared helpers of the layered configuration. `parse_layer` (RON file → all-`Option` layer, unknown keys refused with line and column), `env_override` (one allowlisted `VOXEL_*` variable, error naming it), `Sourced<T>` / `ConfigOrigin` and `Sourced::resolve` (default < file < env < CLI), `ConfigErrors` (every error at once), `check_range` / `check_ceiling`, `Template` (commented default file from field docs and defaults). The typed configurations live in the crates that own them (`game_server`, `game_client`).
- Biome tinting (ADR 0019): block fields `tint` / `tint_faces`, per-biome color table `tints.ron` *(planned)*, sent to the client in the registry snapshot.

### `crates/game_worldgen` (ADR 0015, 0016)
World generation, pure and seeded, without Bevy or I/O; depends on `game_voxel` and `game_content`. Only `game_server` uses it: the client never regenerates anything.
- `WorldGenerator::new(seed, &WorldgenSettings, &BlockRegistry)` then `generate_chunk(ChunkPos) -> ChunkStorage` and `column(x, z)`: same seed + same settings (the world's snapshot of `content/mossholm_survival/worldgen.ron`) + same registry (+ same global map, ADR 0016) = same bytes, whatever the generation order. `GENERATOR_VERSION` (recorded in each world's `world.ron`) is bumped with any intended change of the chunks generated; a build opens only worlds of `SUPPORTED_GENERATOR_VERSIONS`.
- Coarse global map (ADR 0016): `GlobalMap::compute` *(planned)*, pure code in the crate. Grid of one node per 64 blocks over the whole world, integer heights, priority-flood, D8 receivers, flow accumulation. Each chunk reads it read-only (`Arc<GlobalMap>`) for rivers, lakes and large landmarks; the crate neither reads nor writes it on disk.
- 2D climate per column → splines → 3D density in a surface band (4×8×4 lattice), `ColumnData` shared through `Arc` (bounded cache), early `Uniform` exit, features drawn by hashed cells (splitmix64, salts by name).
- Noise: `fastnoise-lite` behind an internal facade. Settings and biomes in `worldgen.ron` of the game pack (`mossholm_survival`, ADR 0039); a world keeps its own snapshot.
- Goldens of chunk hashes (`tests/generate.rs`), computed on a frozen copy of the settings (`tests/data/worldgen.ron`).
- Map tool: `cargo run --release -p game_worldgen --example worldmap -- --help` (one PNG per layer: biomes, shaded height, climate, vertical section; `image` as a dev dependency only).

### `crates/game_sim`
Shared deterministic simulation.
- Entry point: `SimPlugin` (a plugin group), which adds the systems in `FixedUpdate`, grouped in the `SimSet` sets.
- Resources: `Tick` (with networking, copied from lightyear's `LocalTimeline` by `game_net`, ADR 0002), `VoxelWorld` (`world.rs`: `BTreeMap<ChunkPos, Arc<ChunkStorage>>`; a missing chunk is unknown; `shared_chunk` hands a snapshot to off-thread work, edits copy a chunk still shared through `Arc::make_mut`), `Blocks`, `SimRng` *(planned)*.
- Player controller (ADR 0008): pure functions `move_aabb` (per-axis AABB sweep, `collision.rs`) and `step_player` (`player.rs`, per-tick constants), integer sine table (`trig.rs`); components `SimPos`, `PrevSimPos`, `SimVel`, `MoveState`, `MoveAbilities` (server-granted fly, ADR 0026), `PlayerInput` and systems in `SimSet::Movement` (`movement.rs`). Fly mode is a branch of `step_player` (`MoveInput::FLY` held and allowed), at the requested fly speed level capped by `MoveAbilities::max_fly_speed` (`FLY_SPEED_FACTORS`).
- Core of the code shared by client and server. Knows neither networking nor rendering.

### `crates/game_net`
Glue with the networking library.
- `NetClientPlugin` / `NetServerPlugin`: lightyear plugins at the `TICK_DURATION` step, then the protocol (`protocol.rs`): `WorldChannel` channel (`WorldToClient`), `SimPos`/`SimVel`/`MoveState` replicated and predicted, `MoveAction` input (wrapper of `MoveInput`), `authorize_controlled_targets`, `PROTOCOL_ID` for netcode. Intent channel `IntentChannel` (`ClientIntent`), then `MoveAbilities` replicated and predicted (v5). Pre-game *(planned)* with its messages.
- Copies `LocalTimeline` → `game_sim::Tick` in `FixedFirst` (`tick.rs`) and `ActionState<MoveAction>` → `PlayerInput` in `FixedPreUpdate` (`input.rs`, ADR 0002). `replicated_player`: replication components of a player (`ControlledBy`), to be inserted by the server.
- In-memory client + server tests: `tests/client_server.rs`.
- `DEFAULT_SERVER_PORT` and `DEV_PRIVATE_KEY` (development netcode key): shared by both binaries.
- It is the only crate that defines the lightyear protocol (or replicon, ADR 0003). The binaries import lightyear only for wiring: transport, netcode, link observers.

### `crates/game_persistence`
Database (ADR 0006 and its amendments, ADR 0024): SQLite, one file per world (`<world folder>/world.sqlite`), for solo, LAN and dedicated server; sqlx 0.9.1 (`sqlite-bundled`), no Bevy.
- `WorldDb::open(path, DbSettings)` (`writer.rs`): starts the `world-db` thread, which owns a current-thread tokio runtime and the `Database` (`database.rs`): one writer pool of one connection (every write a `BEGIN IMMEDIATE` transaction, and the start-up reads); chunk loads on their own bounded queue (`ChunkLoads::try_load` / `try_recv` on the tick side), served by `read_connections` reader tasks on the writer thread's runtime, each owning one read-only connection (`writer/load.rs`, step S4b-3), so a load never waits behind queued writes; PRAGMAs WAL, `synchronous` NORMAL (FULL as a setting), `foreign_keys`, `busy_timeout`, page size 4096, `journal_size_limit`, no mmap; `PRAGMA quick_check` and the embedded migrations (`migrations/`, reversible, `sqlx::migrate!`) on open; a passive WAL checkpoint every `checkpoint_interval`.
- `DbClient` (the tick's side): typed `Request`s queued with `try_send` on a bounded queue (full = `SendError::Full`, never a wait), `Reply`s drained with `try_recv`; `*_blocking` calls for start-up only. `WriterThread`: `shutdown` after the app returns (queued requests served, `wal_checkpoint(TRUNCATE)`, join).
- Tables today: `world_meta` (mutable world state by `MetaKey`: the content hash) and `block_names` (the world id table, append-only, checked at insert).
- Chunks (`chunk.rs`, step S4b-1 of `reports/Chunk persistence S4b.md`, ADR 0006 amendment of 2026-12-10 "chunk persistence design"): tables `chunk` (checkpoints, rowid keyed by `ChunkKey`) and `chunk_edits` (the journal since each checkpoint, `WITHOUT ROWID`, key `(chunk, seq)`); `ChunkKey` packs an in-world `ChunkPos` into a non-negative integer; `ChunkBlob` holds the stored bytes and their `ChunkCodec` (raw `encode()` for uniform chunks, zstd = the wire's `ChunkPayload::Encoded` bytes, never compressed twice) and decodes them bounded. `Request::CommitTick(TickBatch)` (`database/tick.rs`, its chunk rows in `database/chunks.rs`, S4b-2): one tick's journal rows then its checkpoints (upsert, then deletion of the chunk's journal rows) in one `BEGIN IMMEDIATE` transaction, answered with the `SavedChunk`s at their exact revision. `ChunkLoads` (S4b-3, per-request replies since S4b-5b: `load(key)` awaited by a task, `load_blocking` at start-up): a chunk's checkpoint and journal read in one transaction, `None` when never saved, `Corrupt` for journal rows without a checkpoint.
- Players (`player.rs`, step S4c-1 of `reports/Player persistence S4c.md`, ADR 0006 amendment "player persistence design"): tables `player` (append-only, `AUTOINCREMENT` as the never-reuse ledger), `player_identity` (`(provider, subject)` → player, `WITHOUT ROWID`) and `player_state` (feet in 1/4096 block, yaw, flying, a `session` fence); types `IdentityProvider`, `IdentityKey`, `PlayerSnapshot` and `game_protocol::PlayerId`, decoders answering `Corrupt`. Their writes ride the tick batch (`batch.rs`, step S4c-2: new players, joins, then the chunk rows, then player saves, each update behind the `session` fence, `StaleSession` halting the journal; `OpenInfo::next_player` is the allocator's floor); its reads ride the chunk readers' queue (`writer/load/player.rs`, step S4c-3: `PlayerLoads::try_load(identity)` never waits, its `PendingPlayerLoad` is polled by the tick; identity and state in one read transaction; `PlayerLookup::Absent` or `Found(StoredPlayer)`, `Corrupt` for an identity without state).
- *(planned)* transactional item journal and `item_events` (ADR 0023 to 0025).

### `crates/game_server`
Headless binary.
- Library + binary. `main.rs`: configuration, `LogPlugin` with the configured filter, UDP socket + netcode server; `--print-config-template` prints the default `server.ron`. `startup.rs`, shared with the integrated server of `game`: plugins without `LogPlugin` plus the configured limits as resources (`add_server_plugins`), content loading (`game_to_load`, `load_content`: the engine pack, the world's game pack and its dependencies, and the game's `worldgen.ron` with its text), world generation from the opened world, `start_netcode` on any transport. The rest is testable in memory (`tests/connection.rs`).
- Configuration (`config/`, ADR 0020): `ServerConfig` (each value `Sourced`), `ServerConfigLayer` (`server.ron`, unknown keys refused; the file-only settings are one table, `server_settings!` in `settings.rs`, which writes their fields, bound checks, template entries and log lines), `load` (pure: default < file < allowlisted `VOXEL_*`, every error at once, X1 exposure check on the merged bind address), `load_dedicated` / `load_integrated` (disk: `VOXEL_SERVER_CONFIG`, template written when missing on a dedicated server), netcode key from `VOXEL_NETCODE_KEY` / `VOXEL_NETCODE_KEY_FILE` (at most 256 bytes read) in a `secrecy::SecretBox`, `template()` (committed as `config/server.ron.example`, `cargo xtask config-template --check`).
- `ServerPlugin`: `NetServerPlugin`, `SimPlugin` without `LocalTickPlugin`, client lifecycle (`session.rs`): the pre-game handshake (`session/pre_game.rs`, step N8: `LinkPhase`, the `ContentSnapshot` inserted with `Blocks` by `insert_world_registry`; `ReplicationSender` only with the player), the link's identity (`session/identity.rs`, step S4c-4: `HostLink` → `local_host`, else `dev_client` from the netcode id, stored as `LinkIdentity`), player (its `MoveAbilities` from its link's `Rights`, step D5-5d: flight with the `mossholm.fly` capability, a cheat, at its role's `max_fly_speed` quota; the owner at every speed level; `allow_flight` gives `mossholm.fly` to the default role; kept in step with the rights by `session::follow_rights`) and its `ChunkStream` created at `Connected` (after `Ready` at step N7), player removed by lightyear on disconnect (`Lifetime::SessionBased`). The player is created only after the pre-game handshake (step N8-3, `session/pre_game.rs`, ADR 0012 amendments of 2026-12-07 and 2026-12-12): the link awaits content, the server announces its content hash, may send the registry snapshot once on request, and starts the join at the client's `Ready` with that hash; nothing is replicated or streamed before. With a world database the player comes from it (steps S4c-5 to S4c-8, `reports/Player persistence S4c.md`): the join (`session/join.rs`) admits one live session per identity, waits until the player's saves this run are confirmed, loads its row on the readers' queue without blocking the tick, and creates it (`NewPlayer`) or joins it again (`PlayerJoin`, next session) in the tick's own batch; placement (`session/placement.rs`) lifts a returning player out of blocks placed since, or sends it to the spawn point; its state is saved (`session/saves.rs`) on leave, on an interval and at shutdown, in the tick's batch behind the session fence; a player saved flying comes back flying if still granted. Covered end to end by `tests/connection.rs` (real database across restarts), the lifecycle proptest with players and the persistence kill tests with players.
- Acquire (`world/acquire.rs`, step S4b-5c): each generation task loads the chunk from the world database first (its own `ChunkLoads::load`, on the generation pool) and generates it only when it was never saved; a saved chunk comes back at its revision, an unreadable one is quarantined, a failed load retried, never generated over. The spawn area is loaded the same way at start-up (`ServerWorld::open`). `world/prefill.rs` and `examples/prefill_world.rs` write a saved `bench-N` world for the benchmarks (step S4b-5e).
- Chunk saves (`world/save.rs`, the scheduler in `world/save/schedule.rs`, its parts in `journal.rs`, `confirm.rs` and `first_save.rs`, steps S4b-4 and S4b-6a): the edit handler journals every accepted edit in `ChunkSaves`; `commit_chunk_saves` (`PostUpdate`) sends the tick's rows and the checkpoints due (a chunk's first one with its first edit, one at `chunk_checkpoint_edits` rows) as one `CommitTick`, plus up to `chunk_checkpoints_per_tick` optional checkpoints from the checkpoint scheduler (chunks the unload sweep waits for, the longest journals past `max_journal_rows`, journals older than `chunk_checkpoint_age_ticks`, first saves of explored chunks; none while stopping, nor while more than one commit is unanswered); an unconfirmed map (every chunk with a journal row or checkpoint not confirmed, keyed by the request carrying its latest save) cleared by that request's confirmation; an idle chunk is unloaded only once confirmed and saved, a modified one once its edits are on disk (never without a database nor after a halt; step S4b-6b) (`world/unload.rs`), except an explored one past `max_unload_waits` chunks held for their first save, which unloads unsaved; a full queue refuses edits until the writer catches up, a failed commit halts saves and edits.
- Tick loop (`shutdown.rs`, step S4b-7): `run(app, &stop, settings)` replaces `App::run` in both binaries (the stock runner is disabled): one update per `TICK_DURATION` until `AppExit` or the stop flag, then two `Stopping` frames (lightyear `Stop` inside the first, generation cancelled, edits, streaming, generation, unloading and new players off), then the `FinalSave` schedule, a `Flush` barrier and a poll of the database replies bounded by `shutdown_save_timeout_ms` minus `shutdown_close_reserve_ms`, then the app dropped before the world closes.
- Stop requests (`signals.rs`, step S4b-8): a `signals` thread (tokio, current-thread) turns Ctrl+C, Ctrl+Break, the console closed, logoff and shutdown (Windows) or `SIGINT`, `SIGTERM`, `SIGHUP` (Unix) into the stop flag of `run`; a second Ctrl+C quits at once (code 130). The `game` binary uses it too, through `game_client::stop`.
- Metrics (`metrics.rs`, step D4 of `reports/Debug tooling.md`): marker schedules around and inside `Main` time each server tick (one app update: receive, simulation, update, send phases) into the `ServerMetrics` resource with cheap counters (clients, chunks loaded, generating, generated, read from the world database, failed loads, quarantined, in flight, sent, edits; acquire histograms by database wait and by updates to integration); a tick over `slow_tick_ms` is counted and logged at `warn`, rate limited (`slow_tick_log_interval_ms`); `publish_metrics` hands each snapshot to a non-blocking sink (the `game` binary's client).
- World folder (`world/folder.rs`, ADR 0020 step C2, `reports/Persistence.md` S4a-1): `open_world` opens or creates `<worlds_dir>/<world_name>/` before anything reads the seed. `world.lock` locked first (`WorldLock`, held by the `WorldCloser` until the world's database is closed after the app); `world.ron` (`WorldMeta`, `folder/meta.rs`) written once at creation (temporary file then rename: seed, verbatim snapshot of the pack's `worldgen.ron` and its hash, `game_worldgen::GENERATOR_VERSION`, creation date), then checked at every open (`Mismatch`: format version, edited snapshot, unsupported algorithm, a set seed or pack settings other than the world's), every reason listed. Generation uses the world's snapshot, never the pack's file.
- World database (`world/database.rs`, S4a-2): `open_world_database(&config, opened, &content)` right after `open_world`, in both binaries: `world.sqlite` opened (`game_persistence::WorldDb`, settings `db_*` of `server.ron`), the world's registry resolved from its `block_names` table (`game_content::assign_block_ids`, new rows committed before use), the content hash compared with `world_meta`'s (a change is logged) and stored. Gives a `LoadedWorld` (settings, registry, the `WorldDatabase` resource, a report for `log_world`) and a `WorldCloser` (writer thread + lock: closed after the app returns, writer joined before the lock is released). A `First` system drains the database's replies each tick.
- World (`world.rs`, step S3; limits in `world/limits.rs`): `ServerWorld` (`world/spawn.rs`) = spawn point (top of the generated column at the world origin) and the spawn area generated synchronously at startup and pinned; `ChunkData` messages built once per revision, cached by `ChunkPos` (`ChunkMessages`). On-demand generation off the tick (`world/generation.rs`: chunks the clients' queues wait for, nearest to an interested player first, generated and encoded on the server's own generation pool (`generation_threads`, never Bevy's shared `AsyncComputeTaskPool`, where the client meshes), picked up with `check_ready`, per-tick and in-flight caps; a task whose chunk no stream retains any more is cancelled). Unloading (`world/unload.rs`): unmodified chunks no stream retains, after a delay.
- Streaming (`streaming.rs`, ADR 0014): interest cylinder with per-client hysteresis (`Interest`), `queued` / `in_flight` / `sent` state (`ClientChunks`, pure), the `ChunkStream` component on each link, recentred when the player changes chunk (`ChunkUnload` past `R + 2`), in-flight window freed by `ChunkAck` (a hint) and a per-link byte budget per tick (the real bound), throttling on abusive acks (step S2); a queued chunk not generated yet is waited for (step S3). Cached chunks are zstd-compressed once per revision in the generation tasks (protocol v8). Upcoming: shared `Arc` bytes.
- Edits (`edit.rs`): `EditRequest { seq }` validated (per-link token bucket, world bounds, chunk loaded, reach from the server-side eye, `try_edit`), chunk revision and cached `ChunkData` updated, `BlockChanged` to the connected clients holding the chunk, then `EditAck`. `intents.rs`: `handle_intents` is the single reader of `ClientIntent`: edit requests to the frame's `FrameEdits` (over an `EditContext`), `ChunkAck` and `SetViewDistance` to the link's `ChunkStream`.
- Content (ADR 0039): the engine pack, the world's game pack (`world.ron`'s `game_pack`, else `server.ron`'s `game_pack`, else the only game pack) and the packs it depends on are loaded from `content/` together (`startup::game_to_load`, `startup::load_content`, `game_content::load_packs`: ADR 0011's order, namespaces enforced) into a `BlockRegistry`, the content's registry; the server runs with the world's (its id table, above) and sends it to clients as the registry snapshot (ADR 0012). A world made before the engine/game split, or with another game, is refused with the reason.
- Global map *(planned, ADR 0016)*: at startup, before opening the socket, loads the world's persisted map or computes it (`game_worldgen`) then writes it; refuses to start if the key (seed, settings, version) differs. Never sent whole to the client.
- `mods` module *(planned, ADR 0013)*: Wasm scripts from packs on wasmtime, server side only; their commands are validated like intents.

### `crates/game_client`
Bevy library and thin network binary. Always plays through the network stack, the integrated server of `game` included. Library: `build_app(settings, textures, player_character, content_dir, stop_requests)` (no registry: the server's arrives with the pre-game handshake, step N8-6) (windowed app; `settings` from `client.ron`, inserted before the plugins; `textures` from `content::load_block_textures`; its asset server is rooted at the `content_dir` the content was read from) and `ClientCorePlugin` (network, prediction, chunks, meshing; headless-testable). Binary: UDP client (`cargo run -p game_client --features dev`, after `cargo run -p game_server`), which opens on the title, or joins `connect_addr` at once when it is configured, retrying with a capped backoff until the first success:
- `app_state` and `session` (ADR 0028, steps M0-1 to M0-3): `AppState { Title, Session, Leaving }` above the session's `ClientPhase` (a sub-state of `Session`); a session ends with `LeaveSession` or a lost connection (a `MenuNotice` says why, the first cause wins), then `SessionReset` restores every session resource and `DespawnOnExit(Session)` removes session entities, so the next session starts like a fresh app with a new lightyear client entity (despawned two frames into `Leaving`); `Leaving` waits for every `LeavingWork` entity (the `game` binary's server thread saving its world), polled, never joined on the main thread.
- `ui` and `menu` (steps M0-4 to M0-9): a small UI kit over Bevy 0.20's headless `bevy_ui_widgets` (`UiTheme`, named `UiButton`s activated by click, Enter or Space), and the screens: the title (`MenuScreen { Main, Solo, CreateWorld, Multiplayer }`, a sub-state of `Title`), the world list and creation form (the client only asks with `SoloRequest`; the binary answers), Multiplayer (address and Join, `dev` builds only until connect tokens), the loading screen (until the local player exists; Cancel), the leaving screen ("Saving world..."), and the pause menu (`Pause`, a sub-state of `ClientPhase::InGame`). `player::input_gate::player_controls_active` keeps every gameplay input off under the free camera, the pause or a focused text field.
- `net`: connection (`connection`: a `ServerConnection { auth, transport }` resource starts it, `Transport::Udp` or `Transport::InProcess(CrossbeamIo)`, then `spawn_client(auth, transport)`; `Authentication::Manual` with the dev key only under the `dev` feature, a per-session key in `game`), received chunks (`world_sync`: `WorldToClient` → checked and decoded → `VoxelWorld` → `MeshQueue`, one `ChunkAck` per frame, `ChunkUnload`), replicated players (`players`: `Character` marker, local player on `Add<Predicted>`).
- `coords` and `units` (quality pass of 2026-12-11): the client's coordinate conversions (`sub_block_to_vec3`, `block_min`, `chunk_origin`) and its unit conversions (sub-block units to blocks, blocks per second, the shared `top_speed` formula), used by the camera, aiming, meshing, characters and the overlay. `terrain/meshing` is split into `meshing/queue.rs` (`MeshQueue`, `ReadyQueue`), `meshing/pacing.rs` (`ViewPoint`, `UploadPacing`, `ArrivalPacing`) and its tests; the player's chunk for meshing order comes from its `SimPos`. `settings/layer.rs` lists every `client.ron` section once (`sections!` table).
- `character`: the blocky player characters of ADR 0043: the default body shape's glb per player via `WorldAssetRoot`, one shared `AnimationGraph` driven by `SimVel`/`MoveState`, facing the movement; one `SkinMaterial` for every player (`skin.wesl` composites each texel from the shape's skin layers and ramps, `skin_prepass.wesl` cuts depth and shadows to the look's coverage), each player's look a counted row of a shared storage buffer named by the high 16 bits of its `MeshTag` (`looks`: the `appearance` section of `client.ron` declared to the server, each replicated `PlayerAppearance` resolved against the local files); `material` (held items and equipment): `CharacterMaterial` (`StandardMaterial` + `ToonLook`, embedded `character.wesl`, lit through the shared toon function), one per source glTF material, cached and shared by every player. Models load through the asset server rooted at the content dir.
- `player`: input sampled into `MoveActionState` (`WriteMoveInput` set), camera, aiming, edits predicted then sent to the server.
- `terrain`: async meshing (a chunk only once its 26 neighbors are present, stale results discarded; tasks and uploads ranked by distance with a bonus in front of the camera, uploads paced by a main-thread time budget, `MeshingSettings`) and chunk mesh entities (`TerrainChunk`; `culling`: `NoCpuCulling` when the render world reports GPU culling); `textures` (PNGs checked 32×32, CPU mip chain averaged in linear light, one `texture_2d_array`, nearest + linear-mip sampler) and `material` (`TerrainMaterial` = `ExtendedMaterial<StandardMaterial, TerrainExtension>`, embedded `terrain.wesl`: `UV_0` tiling, `UV_1` = layer + flags, `COLOR.rgb` tint where flagged, `COLOR.a` AO, ADR 0022, lit through the shared toon function); no grass or plants yet (removed 2026-12-11 until plants are blocks: `reports/Grass as plant blocks.md`); biome tinting *(planned, ADR 0019)*: per-column biome plane, blended once per column into a 33 × 33 corner lattice, written into `COLOR.rgb`; `debug`: F3 modifier with swallowed chords, text overlay (including connection state and RTT), diagnostic graphs (embedded `graph.wesl` `UiMaterial`), gizmo views, `client/...` diagnostics, all tunables in `DebugSettings`; `server_metrics`: the integrated server's metrics in single player (one-sample latest-wins mailbox, `server/...` diagnostics, F3+2 tick graph, overlay and `game/status` server part); one status gathering (`status.rs`) shared by the overlay and the agent channel; `remote` (feature `debug_remote`, ADR 0027): Bevy Remote Protocol on 127.0.0.1 only through our checking transport (no Origin, strict Host, bearer token, JSON only), allowlisted methods (`game/status`, `game/screenshot`, `game/camera`, `game/key`, `game/look`, `game/menu`, `game/telemetry`, `game/toon` + read-only built-ins; `cargo xtask menu-check` plays the menu loop on the real game through `game/menu`), JSONL telemetry from a writer thread.
- `toon` (step P7): `ToonSettings` resource, whose `Default` is the one look the owner picked (soft bands, outlines on; the look-dev presets were removed on 2026-12-20, only the outlines stay switchable: F3+O, `toon.outlines`, `game/toon`); `lighting`: one WESL module (`lighting.wesl`, imported as `game_client::toon::lighting`) whose `toon_shade` lights the terrain and the characters from the `ToonLook` uniform (binding 110 of both materials): AO curve, quantized light bands with soft edges, tinted shadow, rim, no specular; `outline`: depth and normal post-process (`outline.wesl`, a render-world pass in `Core3d`'s post-process set) on the `ToonView` camera, which gets `DepthPrepass` and `NormalPrepass` only while outlines are on (F3+O).
- `settings` (ADR 0020, step C5): `ClientSettings` from `client.ron` in the user config folder (`dirs`), `VOXEL_CLIENT_CONFIG`, allowlisted `VOXEL_*` overrides; read as a `ron::Value` then field by field (`read.rs`, `section!` macro per resource section, `locate.rs` for the line and column of a key), so a faulty value is reset with a warning and the file rewritten atomically with a `.bak` (`disk.rs`); `ViewDistance` resource (`view.rs`); `template()` committed as `config/client.ron.example`.
- *(planned)*: in-game UI (inventory, chat), interpolation of remote players (today displayed at their replicated `SimPos`).

### `crates/game`
The player's binary (`cargo run -p game`): the only crate that depends on both `game_client` and `game_server`. `src/integrated.rs`:
- Client `App` on the main thread (built first: it sets the task pools and holds the only `LogPlugin`); it opens on the title (step M0-4). Solo's Play starts a server `App` built **inside** its own thread named `server` (`App` is not `Send`), which opens the world (lock, database), generates the spawn area, runs the dedicated server's plugins at one frame per `TICK_DURATION`, then saves and closes the world, whatever happened (ADR 0018 amendment of 2026-12-12); it is linked to the client by `CrossbeamIo` and reports `Started` or `Failed` on a one-message channel. The client connects once started; a failure returns to the title with the reason. The thread's handle is a client entity with `LeavingWork`: leaving raises its stop flag and polls `is_finished`, so the window never freezes; `main` keeps a `ServerSlot` to join a thread nothing collected. The netcode server is created LAN-ready (`max_clients` = host + `max_lan_guests`, a `HostOnly` request filter until LAN opens).
- `solo.rs`: the Solo screen's adapter: `SoloRequest`s answered with `game_server::world_store` (list, create, delete: blocking file I/O on `IoTaskPool`, one at a time, a Play only when none runs) in the player's data folder (`%APPDATA%\voxel-mmo\worlds` on Windows).
- Server metrics (step D4): the server app's `publish_metrics` sink converts each `ServerMetrics` into the client's `ServerMetricsSample` and publishes it into `game_client::server_metrics`' mailbox (never blocks either thread); the client shows it (F3+2, overlay, `game/status`, telemetry).
- The client gets no registry and receives the world's (its own block ids, ADR 0009) from the integrated server with the pre-game handshake, as any network client (step N8-6).
- Random netcode key per session (`try_generate_key`, never `DEV_PRIVATE_KEY`), kept in memory; `server_addr_check: false` (the key is this server's alone). *(planned, LAN-2)* tokens handed by the host to LAN players.
- *(planned)* "Open to LAN": `ServerUdpIo` bound to the LAN address on the same server entity, multicast announcement `239.255.86.79:45860` with TTL 1; simulation paused only in solo when no LAN player is connected.

### `crates/game_bots` (ADR 0030)
Load-test bots: headless lightyear clients, one minimal app each (lightyear 0.31 allows one connected client per app), that answer the pre-game handshake, acknowledge chunks by count without decoding them and send movement inputs, so that the dedicated server does a real player's work. No content, no world, no rendering; never depends on the server (only its tests do). Steps LT-4 to LT-7 of `docs/ROADMAP.md`.

### `crates/xtask`
Automation: `ci`, `check`, `deps-check`, `sync-skills`, `protocol-check`, `config-template [--check]` (runs `game_server --print-config-template` and `game_client --print-config-template`, so xtask stays std-only).

### Outside crates
- `docs/adr/`: decisions and their rationale.
- `config/`: committed default configuration files (`server.ron.example`, `client.ron.example`), generated from the code (ADR 0020).
- `content/`: content packs (ADR 0011), each in the folder named after its id. The **engine pack** `content/mossholm/` holds only the engine's built-ins (`pack.ron`, `blocks/air.ron`, the GUI textures); the **game pack** `content/mossholm_survival/` (`game: true`) holds the survival game: `blocks/<name>.ron`, `families/`, `worldgen.ron`, `characters/`, `models/`, `assets/` (looks and textures, ADR 0022). Engine code never names the game (ADR 0039, `cargo xtask engine-names`).
- `wit/` *(planned)*: the versioned WIT contract between the server and mods (ADR 0013).
- `.agents/skills/`: procedures for AI agents (copy in `.claude/skills/`).
- `fuzz/` *(planned, outside the workspace, nightly)*: cargo-fuzz targets for the decoders.

## Architecture invariants

Full list and how they are checked: `docs/INVARIANTS.md`. The most structural ones, often phrased as an **absence**:

- `game_sim` does **not** depend on networking, rendering, the wall clock or the DB.
- `game_server` does **not** depend on `wgpu`/`bevy_render`. `game_client` does **not** depend on `game_persistence` or `game_server`; only `game` depends on both (ADR 0018).
- `game_protocol`, `game_voxel` and `game_content` do **not** depend on Bevy; `game_content` does **not** do I/O.
- The server **never** sends code to the client; mod code does **not** run in `game_sim` or on the client.
- The client **never** writes authoritative state. The server **never** trusts a value supplied by the client without validation.
- No `bevy::Entity` leaves the process (network or disk).
- No blocking call in a system run during the tick.
- The client **never** names a chunk: the server chooses what it sends (INV-18). No decompression without a cap (INV-19).
- `game_worldgen` does **not** depend on Bevy, and `game_client` does **not** depend on `game_worldgen`: the client **never** receives the seed (INV-21). Test exception: `game_client` has `game_server` as a dev-dependency (in-memory end-to-end tests), never as a normal dependency (checked by `deps-check`).

## Cross-cutting concerns

- **Errors**:
  - `thiserror` in libraries, `anyhow` in binaries and `xtask`;
  - Bevy systems return `Result`;
  - the server installs an error handler that logs and counts, instead of crashing.
- **Logs and metrics**:
  - `tracing` with structured fields (`tick`, `player_id`, `chunk`);
  - `trace`/`debug` levels are compiled out in distribution builds;
  - server metrics: tick duration, bytes per client, rejections by type.
- **Time**:
  - the simulation only knows `Tick` and the fixed `dt`;
  - the wall clock is only used for "real" timers (auctions, resets), server side.
- **Identifiers**: newtypes everywhere (`PlayerId`, `ItemId`, `ChunkPos`, `Tick`), so that coordinate or identifier spaces cannot be mixed up.
- **Tests**: pyramid described in the `testing-strategy` skill.
  - unit tests and proptest in pure crates;
  - headless App for `game_sim` and the server;
  - client and server in the same process, over in-memory transport, for network tests;
  - bots and netem for load.
- **Configuration** (ADR 0020, INV-22): RON files per scope, loaded and validated once at startup (code default < file < allowlisted `VOXEL_*` variable < command line), safe defaults. Secrets in dedicated environment variables or files, never in a config file or a log.
- **Version upgrades**: Bevy ships a major version every 3 to 5 months. Bevy and its whole ecosystem are upgraded together, in a dedicated PR (`bevy-upgrade` skill).
