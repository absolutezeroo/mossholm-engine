# Tunables inventory and where each belongs (configuration system design input)

Scope: every tunable value in `crates/` (non-test code), `content/core/*.ron`, the ADRs that fix numbers (0002, 0003, 0007, 0008, 0012, 0014, 0015, 0016, 0018), `docs/INVARIANTS.md` and the per-crate `AGENTS.md`. The code was read at commit `c1b75cb` (branch `voxel/foundation`). Code citations are `path:line`, relative to the repo root. External citations are web URLs.

Category legend used throughout:
- **(a)** gameplay/simulation value that must be identical on client and server (prediction)
- **(b)** server config (server-wide, operator-tunable)
- **(c)** per-world config, locked at world creation
- **(d)** content/worldgen data (pack)
- **(e)** client player setting
- **(f)** must stay a code constant

Flags: **SEC** = security-relevant (DoS, auth, exposure, rate limit). **DET** = determinism constraint (integer fixed-point, must be bit-identical both sides).

## Q1. What tunables exist today, with value and location?

### Takeaway
About 90 tunable values in total. Env vars are read in only three places: server `ServerConfig::from_env`, client `ServerTarget::from_env`, and `VOXEL_CONTENT_DIR` on both sides. Everything else is a `const` or a literal. The big groups are: player physics (13 `i32` per-tick constants in `game_sim`), streaming (interest cylinder, hysteresis, window), net/security caps, worldgen structure constants that are still in code, and client camera, render and keybinding literals.

### Cited Findings

#### Environment variables read today
| Var | Default | Where | Notes |
|---|---|---|---|
| `VOXEL_SERVER_ADDR` (server: bind) | `127.0.0.1:5000` | `crates/game_server/src/config.rs:19,102` | Checked by `check_exposure` (X1/INV-20) **SEC** |
| `VOXEL_ALLOW_LAN` | unset (only `"1"` counts) | `crates/game_server/src/config.rs:21,122` | Gate for private LAN binds **SEC** |
| `VOXEL_SEED` | `DEFAULT_SEED = 0x564F_584D_0000_0001` | `crates/game_server/src/config.rs:9,23,106` | World seed |
| `VOXEL_WORLD_RADIUS` | `DEFAULT_RADIUS = 4`, range `1..=MAX_RADIUS (16)` | `crates/game_server/src/config.rs:11,14,25,107-113` | Pre-S1 pregenerated island |
| `VOXEL_NETCODE_KEY` | `DEV_PRIVATE_KEY = [0;32]` | `crates/game_server/src/config.rs:27,114-121`; `crates/game_net/src/connection.rs:11` | 64 hex digits, redacted in errors **SEC** |
| `VOXEL_CONTENT_DIR` | `<repo>/content` | `crates/game_server/src/main.rs:115`; `crates/game_client/src/content.rs:13` | Pack root |
| `VOXEL_SERVER_ADDR` (client: target) | `127.0.0.1:5000` | `crates/game_client/src/net/connection.rs:20,36-41` | **Same name as the server's bind var, with a different meaning** |
| `VOXEL_CLIENT_ID` | random (`RandomState`) | `crates/game_client/src/net/connection.rs:22,42-49` | dev only (no token backend yet) |

The env readers already enforce "a set but invalid or non-Unicode value is an error, never a silent default" (`crates/game_server/src/main.rs:39-42`, `crates/game_client/src/main.rs:20-26`).

#### Simulation (`game_sim`): shared by prediction and server
| Constant | Value | Where | Unit / meaning |
|---|---|---|---|
| `TICK_HZ` | 30 | `crates/game_sim/src/lib.rs:31` | ADR 0002; everything per tick derives from it |
| `TICK_DURATION` | 1e9/30 ns | `crates/game_sim/src/lib.rs:36` | Used by lightyear `tick_duration` (`crates/game_net/src/lib.rs:41,64`) and the server runner (`crates/game_server/src/main.rs:32`) |
| `PLAYER_HALF_WIDTH` | 1229 | `crates/game_sim/src/physics/player.rs:23` | 1/4096 block (0.3 block) |
| `PLAYER_HEIGHT` | 7373 | `crates/game_sim/src/physics/player.rs:25` | 1.8 block |
| `GROUND_MOMENTUM` | 43 780 | `crates/game_sim/src/physics/player.rs:28` | Q16, 0.668/tick |
| `AIR_MOMENTUM` | 61 542 | `crates/game_sim/src/physics/player.rs:30` | Q16 |
| `VERTICAL_DRAG` | 64 659 | `crates/game_sim/src/physics/player.rs:32` | Q16 |
| `WALK_ACCEL` / `SPRINT_ACCEL` / `SNEAK_ACCEL` / `AIR_ACCEL` | 196 / 254 / 59 / 36 | `crates/game_sim/src/physics/player.rs:35,37,39,42` | units/tick² (≈4.31 / 5.59 / 1.28 m/s top speed) |
| `GRAVITY` | 126 | `crates/game_sim/src/physics/player.rs:45` | units/tick² |
| `JUMP_VELOCITY` | 1138 | `crates/game_sim/src/physics/player.rs:48` | units/tick (apex ≈1.29 block) |
| `TERMINAL_FALL_SPEED` | 8192 (2 blocks/tick) | `crates/game_sim/src/physics/player.rs:51` | Doc: "Bounds the swept volume of `move_aabb` and keeps every product far from overflow" |
| `VELOCITY_EPSILON` | 8 | `crates/game_sim/src/physics/player.rs:54` | Zero-snap threshold (integer-drag artefact, ADR 0007) |
| `COYOTE_TICKS` / `JUMP_BUFFER_TICKS` | 3 / 4 | `crates/game_sim/src/physics/player.rs:56,58` | `u8`, stored in the replicated `MoveState` |
| `INV_SQRT_2` | 46 341 | `crates/game_sim/src/physics/player.rs:60` | Math constant |
| `Q16_ONE`, `STEPS_PER_QUARTER` | 65 536, 1024 | `crates/game_sim/src/physics/trig.rs:8,11` | Integer sine table |
| `EDIT_COOLDOWN_TICKS` | 6 (200 ms) | `crates/game_sim/src/edit.rs:15` | Used by `try_edit`, which runs on both sides |

#### Voxel / format (`game_voxel`, `game_protocol`, `game_net`)
| Constant | Value | Where |
|---|---|---|
| `CHUNK_SIZE`, `CHUNK_SHIFT`, `CHUNK_MASK`, `CHUNK_VOLUME` | 32, 5, 31, 32 768 | `crates/game_voxel/src/spatial/coords.rs:11-15` |
| `WORLD_HALF_EXTENT`, `WORLD_MIN_Y`, `WORLD_MAX_Y` | 32 768, −512, 512 | `crates/game_voxel/src/spatial/coords.rs:19-23` |
| `SUB_BLOCK_SHIFT` / `SUB_BLOCK_UNITS` | 12 / 4096 | `crates/game_voxel/src/spatial/fixed.rs:15,17` |
| `CHUNK_FORMAT_VERSION`, tags | 1; 0/1/2 | `crates/game_voxel/src/chunk/codec.rs:25,32-34` |
| `MAX_ENCODED_CHUNK_LEN` → `MAX_CHUNK_PAYLOAD_LEN` | 65 538 | `crates/game_voxel/src/chunk/codec.rs:30`; `crates/game_protocol/src/world.rs:15` |
| `MAX_PALETTE` | 256 | `crates/game_voxel/src/chunk/storage.rs:30` |
| `PADDED` (mesher) | 34 | `crates/game_voxel/src/mesher.rs:11` |
| raycast `MAX_ORIGIN` | 2^24 | `crates/game_voxel/src/spatial/raycast.rs:62` |
| `AIR_NAME` / `BlockId::AIR` | `"core:air"` / 0 | `crates/game_voxel/src/registry.rs:11`; `crates/game_voxel/src/chunk/storage.rs:18` |
| `PROTOCOL_VERSION` | 2 | `crates/game_protocol/src/lib.rs:18` |
| `MoveInput` button bits, `ALL_BUTTONS` | bits 0-6 | `crates/game_protocol/src/input.rs:33-49` |
| `PROTOCOL_ID_TAG` / `PROTOCOL_ID` | `0x564F_584D` << 32 \| version | `crates/game_net/src/protocol.rs:18,29` |
| `WORLD_CHANNEL_PRIORITY` | 0.5 | `crates/game_net/src/protocol.rs:37` |
| World channel reliability | `ReliableSettings::default()` | `crates/game_net/src/protocol.rs:48` |
| `MAX_INPUT_MESSAGES_PER_FRAME` | 16 | `crates/game_net/src/input.rs:75` **SEC** |
| `DEFAULT_SERVER_PORT` | 5000 | `crates/game_net/src/connection.rs:5` |
| `DEV_PRIVATE_KEY` | `[0;32]` | `crates/game_net/src/connection.rs:11` **SEC** |
| lightyear `PredictionManager::default()` (`max_rollback_ticks = 20` ≈ 667 ms at 30 Hz) | implicit | `crates/game_net/src/lib.rs:47`; `lightyear_prediction-0.31.0/src/manager.rs:54` |
| lightyear input redundancy ("each send repeats the last 5") | implicit | `crates/game_net/src/protocol.rs:66` (comment) |
| netcode server defaults: `client_timeout_secs = 3`, `keep_alive_send_rate = 0.1 s`, `num_disconnect_packets = 10`, `max_clients = 256` (overridden) | implicit | `lightyear_netcode-0.31.0/src/server_plugin.rs:82-95` |
| netcode client defaults (`NetcodeClient::new(auth, default())`): `client_timeout_secs = 3`, `token_expire_secs = 30` | implicit | `crates/game_client/src/net/connection.rs:114`; `lightyear_netcode-0.31.0/src/client_plugin.rs:67-75` |

#### Server (`game_server`)
| Constant | Value | Where |
|---|---|---|
| `MAX_CLIENTS` | 16 (lightyear default 256) | `crates/game_server/src/main.rs:24,86`; comment: "every connection queues the whole world… the cap bounds that memory" **SEC** |
| `SPAWN_COLUMN` | (0, 0) | `crates/game_server/src/world.rs:14` |
| `BELOW_SURFACE_LAYERS` | 3 | `crates/game_server/src/world.rs:16` (tied to the density band, 2×26 blocks) |
| `Interest::DEFAULT` | R = 8, H = 4 (1 773 chunks) | `crates/game_server/src/streaming/interest.rs:51-54` |
| `HYSTERESIS` | 2 | `crates/game_server/src/streaming/interest.rs:7` |
| streaming `MAX_RADIUS` / `MAX_HALF_HEIGHT` | 32 / 16 | `crates/game_server/src/streaming/interest.rs:10,12` **SEC** (bounds per-client work and memory) |
| `Interest::new` lower bounds | R ≥ 2, H ≥ 1 | `crates/game_server/src/streaming/interest.rs:58-59` (keeps `drawn()` non-empty) |
| `DEFAULT_WINDOW` | 32 chunks in flight (clamped ≥ 1) | `crates/game_server/src/streaming/client_state.rs:10,46` **SEC** |

#### Worldgen (`game_worldgen`, `game_content`, `content/core/worldgen.ron`)
| Constant | Value | Where |
|---|---|---|
| `SURFACE_DEPTH` | 4 | `crates/game_worldgen/src/lib.rs:40` |
| `BEDROCK_LAYERS` / `BEDROCK_TOP` | 3 / `WORLD_MIN_Y + 2` | `crates/game_worldgen/src/lib.rs:42-43` |
| `BEDROCK_SALT` | `salt("core:bedrock")` | `crates/game_worldgen/src/lib.rs:46` |
| Required block names `core:stone`, `core:sand`, optional `core:bedrock` | literals | `crates/game_worldgen/src/lib.rs` (`WorldGenerator::new`, ~l.103-115) |
| Lattice `CELL_XZ` × `CELL_Y` | 4 × 8 | `crates/game_worldgen/src/density.rs:41-42` (worldgen.ron comment: "One octave: the 4x8x4 lattice cannot follow a second") |
| `CACHE_CAPACITY` (column cache) | 1024 chunk columns ≈ 32 MiB | `crates/game_worldgen/src/column.rs:23` ("ponytail: fixed guess; ADR 0015 leaves the size to be measured") |
| Noise seed truncation | `(seed >> 34) as i32` | `crates/game_worldgen/src/noise.rs:23` |
| `MAX_BIOMES` / `MAX_OCTAVES` | 256 / 16 | `crates/game_content/src/worldgen.rs:13,15` **SEC** (validation bounds on pack data) |
| `worldgen.ron`: `version: 1`, `sea_level: 0`, 6 noises (salt, period, octaves, gain, lacunarity), 2 splines, `density: (amplitude_scale: 0.005, y_scale: 0.5)`, 3 biomes | data | `content/core/worldgen.ron` (already validated with `deny_unknown_fields` and range checks in `crates/game_content/src/worldgen.rs`) |
| Pack manifest `api_version: 1`, `version: "0.1.0"` | data | `content/core/pack.ron` |
| Blocks: flags plus colour | data | `content/core/blocks.ron` |

#### Client (`game_client`)
| Constant | Value | Where |
|---|---|---|
| `REACH` | 5.0 blocks (f32); ray length `REACH + 2.0` | `crates/game_client/src/player/aim.rs:14,72` |
| `EYE_HEIGHT` | 1.62 (f32) | `crates/game_client/src/player/camera.rs:22` |
| `MOUSE_SENSITIVITY` | 0.003 rad/count | `crates/game_client/src/player/camera.rs:24` |
| `PITCH_MIN` / `PITCH_MAX` | −80° / +60° | `crates/game_client/src/player/camera.rs:26-27` |
| `ZOOM_MIN` / `ZOOM_MAX` / `ZOOM_PER_LINE`; default zoom/pitch | 2 / 15 / 1; 6.0 / −0.35 | `crates/game_client/src/player/camera.rs:28-30,60-62` |
| `DISTANCE_LAMBDA`, `COLLISION_MARGIN`, `COLLISION_SPREAD`, `HIDE_TARGET_DISTANCE` | 5.0, 0.2, 0.25, 0.7 | `crates/game_client/src/player/camera.rs:32-38` |
| Keybindings: Space (jump), W/S/A/D, ShiftLeft (sprint), ControlLeft (sneak) | literals | `crates/game_client/src/player/control.rs:88,107-115` |
| Hotbar Digit1-9 | literals | `crates/game_client/src/player/control.rs:144-153` |
| Mouse Left = break, Right = place | literals | `crates/game_client/src/player/control.rs:198-200` |
| Escape = release cursor, Left click = grab | literals | `crates/game_client/src/player/camera.rs:104,107` |
| F3 = debug overlay | literal | `crates/game_client/src/debug/overlay.rs:79` |
| `UPLOAD_BUDGET` | 8 meshes/frame | `crates/game_client/src/terrain/meshing.rs:22` |
| Mesh tasks in flight | `available_parallelism − 1` (min 1) | `crates/game_client/src/terrain/meshing.rs:38-42` |
| Fog linear start/end | 90 / 250 blocks | `crates/game_client/src/main.rs:62-63` |
| `SKY`, ambient brightness, sun illuminance, direction, shadows on | (0.55,0.78,0.95), 600, 8000 lx, (−0.4,−1,−0.6), true | `crates/game_client/src/main.rs:17,46,70-74` |
| Terrain material roughness/reflectance; AO light curve `0.55 + 0.45·ao/3` | 1.0 / 0.1 | `crates/game_client/src/terrain/chunks.rs:50-51,159` |
| Player colours, placeholder capsule (0.3, 1.2), +0.9 offset | literals | `crates/game_client/src/net/players.rs:13-14,40-42` |
| Overlay `FONT_SIZE`, `BACKGROUND` | 14, α 0.55 | `crates/game_client/src/debug/overlay.rs:24-25` |

#### Planned tunables fixed (or left open) by ADRs, not yet in code
| Tunable | Value in ADR | Where |
|---|---|---|
| Server reach check | eye **server** + 1 block tolerance | `docs/adr/0014-chunks-pousses-par-le-serveur.md` (Éditions) |
| Edit rate limit | token bucket (no numbers) | ADR 0014; `crates/game_server/AGENTS.md:14` ("token bucket per connection and per message type") |
| `ChunkAck` rate limit, excess counter | unspecified | ADR 0014; INV-18 |
| Window alternative | "32 chunks or 256 KiB in flight, to measure" | ADR 0014 |
| Unmodified chunk unload grace | Luanti 29 s | ADR 0014 |
| Per-player and global worldgen task caps | unspecified | ADR 0014 |
| Pre-game (`AwaitingContent`) timeout | "délai à fixer" | ADR 0012 amendment |
| `RegistrySnapshot` caps (entries ≤ 65 536, name length, decompressed size) | step C3 | ADR 0012 |
| lightyear fragment cap | 16 MiB default once #1808 lands (not in 0.31.0) | ADR 0003 amendment table |
| Bandwidth budget per client | "for example 256 kbit/s" | ADR 0003 Confirmation |
| Tick budget | p99 < 50 % of 33 ms | ADR 0002 Confirmation |
| Global map resolution | 1 node / 64 blocks (1024²), maybe 1/32 later; "part of the settings, hence of the map key" | ADR 0016 (l.41-42) |
| River `min_catchment`, width `W = a·√A` | settings | ADR 0016 (l.49) |
| LAN discovery group/port `239.255.86.79:45860`, announce every 1.5 s, TTL 1, ≤ 32 entries, 1 announce/s/source, 5 s expiry | constants | ADR 0018 |
| Solo pause vs `client_timeout_secs` (3 s) | interaction | ADR 0018 |
| ColumnData cache size, max feature radius | "to measure" | ADR 0015 (l.119) |

### Inferences
- **Two different `MAX_RADIUS` constants** exist in `game_server`: `config::MAX_RADIUS = 16` (pregenerated world radius, re-exported at `crates/game_server/src/lib.rs:15-17`) and `streaming::MAX_RADIUS = 32` (interest radius, `crates/game_server/src/streaming.rs:15`). A config system should give them distinct names (`world_radius` vs `max_view_radius`). The first disappears with step S1.
- **`VOXEL_SERVER_ADDR` means "bind" on the server and "connect to" on the client.** In the integrated `game` binary (ADR 0018), both read env in one process, so the names should split, for example `VOXEL_BIND_ADDR` and `VOXEL_CONNECT_ADDR`.
- **`REACH` and `EYE_HEIGHT` are client-only `f32` today**, but ADR 0014 makes the server re-check reach "from the server eye + 1 block". Both must move into shared, fixed-point simulation data (for example eye = 6636 units ≈ 1.62 × 4096) so client prediction and server validation agree.
- **Fog vs streaming mismatch:** the client draws `Interest::drawn()` = R − 2 = 6 chunks = 192 blocks at the default R = 8, but fog ends at 250 blocks (`crates/game_client/src/main.rs:63`). The edge of the meshed world will be visible before the fog hides it. Fog should be derived from the effective view distance, not tuned separately.
- **The placeholder capsule** (`crates/game_client/src/net/players.rs:40`) duplicates the sim AABB (0.6 × 1.8) by hand. It should derive from the shared body profile.
- `crates/game_worldgen/AGENTS.md:3` currently says "the code keeps the structure (lattice, surface layers, bedrock, `core:stone`/`core:sand` blocks)". Moving `SURFACE_DEPTH`, `BEDROCK_LAYERS` and the required block names into `worldgen.ron` (recommended below) is a rule change and needs that AGENTS.md updated.

### Gaps
- Nothing in the code yet for edit, ack or chat rate limits, the pre-game timeout, or snapshot caps. These are only named in ADRs, so their current values are "undefined", not "configurable".
- I did not inventory `content/core/characters/humanoid.ron` and `content/core/models/` (character art data, already data-driven and not engine tunables).

## Q2. Where should each tunable belong (categories a–f)?

### Takeaway
Split by **who must agree on the value**:
- prediction-affecting values: both peers, so (a) shared data that is synced or compiled in;
- operator caps: the server only, so (b);
- the world's identity: frozen at creation, so (c);
- terrain shape: pack data, so (d);
- comfort and graphics: the client only, so (e);
- formats, math and hard security ceilings: (f) code.

Most of today's `const`s are correctly (f) or (a). The misplaced ones are:
- `REACH` and `EYE_HEIGHT`: client-only, should be (a);
- `SURFACE_DEPTH`, `BEDROCK_LAYERS` and the worldgen block names: code, should be (d);
- the seed: env on every start, should be (c), locked;
- the keybindings, sensitivity and render values: literals, should be (e).

### Cited Findings (recommendation table; sources are the code locations in Q1 and the ADRs named)

| Tunable | Cat. | Recommendation | Flags |
|---|---|---|---|
| `TICK_HZ`, `TICK_DURATION` | **f** | Code. Every per-tick constant, `Tick` comparisons, lightyear `tick_duration` and the server runner derive from it; "changing this value means re-deriving all of them" (`crates/game_sim/src/lib.rs:29-31`, ADR 0002). Changing it is an ADR, not a setting. | DET |
| Player body + movement (`PLAYER_HALF_WIDTH`, `PLAYER_HEIGHT`, 3 momenta, 4 accels, `GRAVITY`, `JUMP_VELOCITY`, `COYOTE_TICKS`, `JUMP_BUFFER_TICKS`) | **a** | Now: group them into a `MovementParams` struct with `const DEFAULT`, passed to `step_player` (still pure). Later (with ADR 0012's snapshot): optional pack file (for example `content/core/movement.ron`, per body profile) carried **as integers** in `RegistrySnapshot` and included in `content_hash`. Never in server-only config: the server would simulate values the client does not predict, so permanent rubber-banding. See Q4. | DET |
| `TERMINAL_FALL_SPEED` | **a** + **f** ceiling | Data value (a) validated against a **code ceiling** (2 blocks/tick today). It bounds the `move_aabb` sweep and i64 overflow (`crates/game_sim/src/physics/player.rs:49-51`), so a pack must not raise it. | DET, SEC (CPU per tick) |
| `VELOCITY_EPSILON`, `INV_SQRT_2`, `Q16_ONE`, sine table | **f** | Integer-arithmetic artefacts and math (ADR 0007 drag rounding), not design knobs. | DET |
| `EDIT_COOLDOWN_TICKS` | **a** | Shared rule, because `try_edit` runs in client prediction and on the server (`crates/game_sim/src/edit.rs:1-8`). Same treatment as movement. The **server rate limit** (token bucket) is separate and (b). | DET |
| `REACH` (+ server tolerance +1 block) | **a** (reach) / **f** (tolerance) | Move to `game_sim` as fixed-point, part of a player/interaction profile like Minecraft's `block_interaction_range` (Q4). The server tolerance (+1 block, ADR 0014) stays a code constant. | SEC (server validation), DET |
| `EYE_HEIGHT` | **a** | Part of the body profile; the server needs it for reach from the server eye. The camera pivot then reads the shared value. | DET |
| `SUB_BLOCK_*`, `CHUNK_*`, `WORLD_*` bounds | **f** | Wire/disk format (ADR 0005, 0007), `is_in_world`, global-map size (ADR 0016: 1024² nodes assumes ±32 768). Possible future (c) "world border" is a *smaller* playable area inside these bounds, not a change of them. | DET |
| `CHUNK_FORMAT_VERSION`, tags, `MAX_PALETTE`, `PADDED`, raycast `MAX_ORIGIN`, `BlockId::AIR` | **f** | Format and INV-16. | — |
| `MAX_ENCODED_CHUNK_LEN` / `MAX_CHUNK_PAYLOAD_LEN` (65 538) | **f** | Must **not** be configurable: INV-19 "bounded before allocating… 65,538 bytes for a chunk". It is a property of the format, not a policy. | SEC |
| `PROTOCOL_VERSION`, `PROTOCOL_ID_TAG`, `MoveInput` bits, channel registration order, `ReliableSettings` | **f** | INV-06. | — |
| `WORLD_CHANNEL_PRIORITY` | **f** now, maybe **b** later | Only ratios matter; revisit with the bandwidth budget (ADR 0003). | — |
| `MAX_INPUT_MESSAGES_PER_FRAME` (16) | **b** with **f** ceiling | Server config, validated within a code range (for example 4..=64). Raising it only lets a fast-framerate client keep more redundant messages; lowering it below the client's fps/30 ratio drops honest inputs. | SEC |
| Future token buckets (edits, `ChunkAck`, chat) | **b** with **f** ceilings | Rate and burst as server config. Defaults and hard maxima in code; rejection tests use the code defaults. | SEC |
| `DEFAULT_SERVER_PORT` | **b** (bind) / **e** (target) | Default stays in `game_net`; the actual port is server config, and client server-list entries. | — |
| `DEV_PRIVATE_KEY` | **f** | Never selectable in a non-`dev` build (`crates/game_client/AGENTS.md:15`). | SEC |
| `VOXEL_NETCODE_KEY` | **b-secret** | Env var or a path to a key file under `secrets/`; never in the committed or templated config file; never logged (already redacted, `crates/game_server/src/config.rs:115-119`). | SEC (INV-13) |
| Bind addr + `allow_lan` | **b** | Can appear in the server file **and** env, but `check_exposure` runs **once on the final merged value** (`crates/game_server/src/config.rs:83-96`). The barrier logic itself (refuse public and `0.0.0.0` until X1) is **f**: no config key may disable it. | SEC (INV-20, X1) |
| `MAX_CLIENTS` (16) | **b** with **f** ceiling | Server config, clamped by a code maximum while X1 stands (every connection can exhaust memory in lightyear 0.31.0, and today every connection queues the whole world). | SEC |
| netcode `client_timeout_secs` (3), keep-alive, `token_expire_secs` (30) | **b** (timeout, token expiry once tokens exist) / **f** (keep-alive) | Set explicitly in `game_net`/server code instead of relying on `default()`. Expose the timeout because ADR 0018's solo pause and ADR 0012's pre-game timeout depend on it. | SEC (slot squatting) |
| `max_rollback_ticks` (20), input redundancy (5) | **f** | Set explicitly in `game_net`; ADR 0002 asks that every lightyear tick setting be re-read for 30 Hz. Client-only, and changing it changes prediction behaviour, not agreement. | — |
| lightyear fragment cap (16 MiB after #1808) | **f** | Set explicitly in code when X1 is lifted, sized from the largest legitimate message (chunk 65 538 B, snapshot cap), not exposed. | SEC (X1) |
| Pre-game timeout, snapshot caps | **b** (timeout) / **f** (caps) | Size caps are format/security bounds (INV-19); the timeout is operator policy with a code range. | SEC |
| Seed (`VOXEL_SEED`, `DEFAULT_SEED`) | **c** | Chosen at world creation (env, CLI or creation UI), then stored in the world's metadata (SQLite, ADR 0006/0018). On later starts the stored seed wins; a different `VOXEL_SEED` for an existing world is an **error**, never a silent regeneration. Never sent to the client (INV-21). Note: `crates/game_server/src/main.rs` logs `seed` at `info`; consider `debug` for hosted servers whose logs players may see. | SEC (INV-21) |
| `worldgen.ron` `version` + content hash, worldgen algorithm version, global map resolution (ADR 0016) | **c** (recorded) + **d** (source) | The pack is the source; the world records at creation: seed, worldgen settings version + hash, algorithm version, map resolution (ADR 0016's map key). A start with a different hash fails (or needs an explicit "upgrade" flag), because persisted chunks are never regenerated (`crates/game_content/src/worldgen.rs:41-44`). | DET (server-only determinism, goldens) |
| `SPAWN_COLUMN` | **c** | World metadata (initial value from worldgen), later changeable by an admin command, like Minecraft's world spawn. | — |
| `VOXEL_WORLD_RADIUS` / `DEFAULT_RADIUS` / config `MAX_RADIUS` | temporary | Goes away with S1 streaming. If a "world border" is wanted later, it is (c). | — |
| `BELOW_SURFACE_LAYERS` | **f** (temporary) | Derived from the density band; disappears with S1. | — |
| Interest R, H (`Interest::DEFAULT` 8/4) | **b** cap + **e** request | Server config `max_view_radius` / `max_view_half_height`. The client sends a desired view distance (player setting), which the server clamps (Minecraft `view-distance`, Veloren `max_view_distance` + `SetViewDistance`, Q4). Needs a protocol message (INV-06), and remains INV-18-compliant because the client names a distance, not chunks. | SEC |
| streaming `MAX_RADIUS` 32 / `MAX_HALF_HEIGHT` 16, `Interest::new` lower bounds | **f** | Hard ceilings on per-client work and memory (INV-18); the config is validated against them. | SEC |
| `HYSTERESIS` (2) | **f** | Proptests (`retained_contains_sent`) rely on it; no operator value in tuning it. | — |
| `DEFAULT_WINDOW` (32) | **b** with **f** range | ADR 0014 says to measure; operator-tunable within e.g. 1..=256 (memory and bandwidth per client). | SEC |
| Chunk unload grace, worldgen task caps (per player, global) | **b** with **f** ceilings | Performance policy; global cap bounds CPU (anti-starvation, ADR 0014). | SEC (DoS) |
| `SURFACE_DEPTH` (4), `BEDROCK_LAYERS` (3), `BEDROCK_SALT`, required `core:stone`/`core:sand`/`core:bedrock` names | **d** | Move into `worldgen.ron`: per-biome `surface_depth` (or global), a `floor: (block, max_layers, salt)` entry, and `default_block` / `shore_block` names, following the project's own rule "A terrain setting goes in that file, not in a constant" (`crates/game_worldgen/AGENTS.md:3`) and INV-16. Changing them bumps `version` and the frozen goldens copy. | DET (goldens) |
| Lattice `CELL_XZ`/`CELL_Y` (4×8×4) | **f** | Algorithm structure: coupled with the density octave count, seam-free border nodes, measured interpolation tolerance (`crates/game_worldgen/src/density.rs:1-40`, `TOLERANCE` test). Part of the "algorithm version", not a knob. | DET |
| Column `CACHE_CAPACITY` (1024) | **b** | Pure memo, so it does not change output. Safe server memory setting, with a validated range. | — |
| `MAX_BIOMES` (256), `MAX_OCTAVES` (16), noise seed truncation | **f** | Validation bounds and representation (u8 biome index, fastnoise i32 overflow). They protect the server from an expensive or invalid pack. | SEC (pack-induced cost) |
| Noise/spline/density/biome values in `worldgen.ron` | **d** | Already data, validated. Keep. | DET |
| `MOUSE_SENSITIVITY`, invert-Y, `ZOOM_PER_LINE`, default zoom | **e** | Player settings. | — |
| `PITCH_MIN/MAX`, `ZOOM_MIN/MAX`, camera smoothing/collision constants | **f** | Presentation design (could go to a dev-only tweak file later). | — |
| All keybindings (movement, jump, sprint, sneak, hotbar 1-9, break/place, cursor release, F3) | **e** | `keybindings` section of client settings, validated (known key names, conflicts reported). | — |
| `UPLOAD_BUDGET` (8), mesh tasks in flight (cores − 1) | **e** (advanced, auto default) | Graphics/performance settings with ranges; default stays automatic. | — |
| Fog start/end | **e** (derived) | Derive from the effective view distance (server-clamped drawn radius), not a separate setting. | — |
| Shadows on/off | **e** | Graphics quality. | — |
| Sky colour, ambient, sun, material, AO curve, player colours | **f** now → **d** later | Art direction (toon-rendering skill); belongs in client-side visual data (a "theme" or biome tints, ADR 0019), not player settings. | — |
| Overlay font size / UI scale | **e** | UI scale setting. | — |
| `VOXEL_CONTENT_DIR` | **b** (server) / dev-only (client) | Server: packs root + enabled pack list in server config. Client: only until the snapshot (ADR 0012 step N8); then the client never reads packs in network play. | — |
| `VOXEL_CLIENT_ID` | dev-only | Real ids come from connect tokens (ADR 0003, 0018). | SEC |

### Inferences
- **The (a) set is small and coherent**: one body/movement/interaction profile (about 15 integers) plus the edit cooldown. That makes a single `SimRules` struct, hashed and synced, cheap to introduce.
- **Every (b) security value should have three numbers**: a default, a validated range, and a hard ceiling in code. The config may only move the value inside the range. Rejection tests should run against the defaults and the ceilings.
- Category (c) needs persistent world metadata, which does not exist yet (no persistence code: `crates/game_persistence/src/lib.rs` is 7 lines). The seed-lock behaviour should be designed together with ADR 0006/0018's world storage.

### Gaps
- Whether lightyear 0.31 channel priority must match on both peers (or is sender-local) was not checked in source. It only matters if `WORLD_CHANNEL_PRIORITY` ever becomes (b).
- Exact numeric ranges for the (b) settings (window, rate limits, timeouts) are proposals; ADRs 0002/0014 say to measure with bots.

## Q3. Which tunables are security-relevant or determinism-constrained?

### Takeaway
Security-relevant tunables must be validated **after all layers are merged**, clamped by code ceilings, and some must never be configurable (chunk payload cap, the X1 barrier logic, the dev key in release). Determinism-relevant tunables are the `game_sim` integers: if configurable at all, they must be integers, delivered to the client byte-identically (snapshot + hash), never re-derived from floats on the client.

### Cited Findings
- INV-19: decompression and decoding bounded before allocating, "65,538 bytes for a chunk"; so `MAX_CHUNK_PAYLOAD_LEN` stays code — `docs/INVARIANTS.md` (INV-19).
- INV-20 / X1: "No server is reachable beyond the local machine or the local network until the X1 gate is lifted"; `check_exposure` refuses public and unspecified addresses even with `VOXEL_ALLOW_LAN=1` — `docs/INVARIANTS.md`; `crates/game_server/src/config.rs:83-96,209-233`.
- lightyear 0.31.0 issues: unbounded fragment allocation (#1808, fix merged on main with a 16 MiB default cap), #1815 residual, #1812 cannot kick one client — `docs/adr/0003-networking-stack.md` (amendment table).
- `MAX_CLIENTS = 16` exists because "every connection queues the whole world" — `crates/game_server/src/main.rs:84-86`.
- INV-18: `ChunkAck` "bounded by the number of chunks in flight and rate-limited"; streaming caps `MAX_RADIUS 32`, `MAX_HALF_HEIGHT 16` — `docs/INVARIANTS.md`; `crates/game_server/src/streaming/interest.rs:10-12`.
- Input rate limit: 16 messages per client per server frame, excess counted in `RejectedInputs` — `crates/game_net/src/input.rs:71-75`; `crates/game_net/AGENTS.md:19`.
- INV-13: no secrets in repo or logs; the netcode key is never echoed — `docs/INVARIANTS.md`; `crates/game_server/src/config.rs:115-119`.
- INV-21: the client never receives the seed — `docs/INVARIANTS.md`.
- INV-05 / ADR 0007: `game_sim` uses `i32` positions in 1/4096 block, Q16 factors, no transcendental floats; `TERMINAL_FALL_SPEED` bounds overflow — `docs/INVARIANTS.md`; `crates/game_sim/src/physics/player.rs:1-11,49-51`.
- ADR 0012: the client must have "exactly the same block flags as the server" because `game_sim` runs on both sides; the solution is a registry snapshot verified by a BLAKE3 `content_hash`, and the registry is immutable for the server process lifetime — `docs/adr/0012-synchronisation-du-contenu.md`.
- ADR 0002 amendment: lightyear tick settings assume 60 Hz and double in real time at 30 Hz (`max_rollback_ticks = 20` ≈ 667 ms) — `docs/adr/0002-authoritative-server-tick-rate.md`.

### Inferences
- **Security list (validate post-merge, code ceilings):**
  - bind address and `allow_lan` (X1);
  - netcode key (secret source only);
  - `max_clients`;
  - input messages per frame;
  - future token buckets (edit, ack, chat, LAN token service);
  - interest R/H (ceilings 32/16);
  - in-flight window;
  - worldgen task caps;
  - client timeout and pre-game timeout;
  - snapshot caps and fragment cap (code only);
  - `MAX_BIOMES`/`MAX_OCTAVES` and the other pack validation bounds (code only);
  - `TERMINAL_FALL_SPEED` ceiling (code).
- **Never configurable:** `MAX_CHUNK_PAYLOAD_LEN`, the public/unspecified-bind refusal, `DEV_PRIVATE_KEY` usage outside `dev`, protocol/format constants.
- **Determinism rules for any configurable (a) value:**
  1. Integers in sim units (or human units converted once **on the server** with a fixed rounding rule, then shipped as integers).
  2. Included in the hashed snapshot, so a mismatched client is refused at handshake rather than mispredicting.
  3. Immutable for the session (like the registry, ADR 0012), so a rollback never replays a tick with different rules.
  4. Validated so no product can overflow `i64` and the sweep stays bounded.
  5. `TICK_HZ` stays fixed, so per-tick units remain meaningful.
- Env overrides for security keys must go through the same validator as the file. Today's `from_env` pattern (typed errors, no silent fallback) is the right base for a layered loader.

### Gaps
- No measurement exists yet for safe ranges of the window, rate limits and caps; the ranges above are proposals.

## Q4. How do Minecraft and Veloren handle physics constants vs config, and how is the client informed?

### Takeaway
Minecraft moved movement physics out of hard-coded values into **per-entity attributes**. Their defaults come from data and admins change them with commands; they are **synced to the client** by a dedicated packet. They are not `server.properties` settings. Veloren keeps physics as **compile-time constants** in its shared `common` crate, and its server config (`settings.ron`) holds only operator settings (max players, seed, max view distance, timeout). It handles cheating with a per-player switch between client- and server-authoritative physics. In both games the client's view distance is the player's choice, capped by the server.

### Cited Findings
- Minecraft Java has player-relevant attributes with defaults, among them `movement_speed` (player base 0.1), `gravity` 0.08, `jump_strength` 0.42, `step_height` 0.6, `block_interaction_range` 4.5, `entity_interaction_range` 3, `safe_fall_distance` 3, `sneaking_speed` 0.3 — [Minecraft Wiki: Attribute](https://minecraft.wiki/w/Attribute)
- These were added recently: `step_height`, `block_interaction_range`, `entity_interaction_range` in 23w51a (1.20.5); `gravity`, `safe_fall_distance`, and `jump_strength` made generic in 24w06a (1.20.5); `sneaking_speed` and `movement_efficiency` in 24w18a (1.21) — [Minecraft Wiki: Attribute (History)](https://minecraft.wiki/w/Attribute)
- "The `/attribute` command can add or remove specific modifiers, including custom ones" — [Minecraft Wiki: Attribute](https://minecraft.wiki/w/Attribute)
- The client is informed by the clientbound `update_attributes` packet (Play, ID 0x86 in the current table) — [Minecraft Wiki: Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets). Its structure is `entity_id` plus a list of `AttributeSnapshot { attribute, base: f64, modifiers }` — [azalea_protocol source, c_update_attributes.rs](https://azalea.rs/src/azalea_protocol/packets/game/c_update_attributes.rs.html)
- `server.properties` (Java) has **no** movement-speed, gravity or jump settings. The closest is `allow-flight` (default false; players airborne about 5 s are kicked). Operator settings there include `view-distance` 10, `simulation-distance` 10, `max-players` 20, `rate-limit` 0, `network-compression-threshold` 256, `player-idle-timeout` 0, `max-tick-time` 60000 — [Minecraft Wiki: Server.properties](https://minecraft.wiki/w/Server.properties)
- The client's render distance can be customised "so long as it's under the server's setting" (`view-distance` is a ceiling) — [Minecraft Wiki: Server.properties](https://minecraft.wiki/w/Server.properties)
- Veloren physics constants are compile-time: `pub const GRAVITY: f32 = 25.0;` in `veloren_common::consts`, alongside `FRIC_GROUND`, `MAX_PICKUP_RANGE`, `MAX_INTERACT_RANGE`, `MAX_TRADE_RANGE` and others — [docs.veloren.net: GRAVITY](https://docs.veloren.net/veloren_common/consts/constant.GRAVITY.html); [docs.veloren.net: consts index](https://docs.veloren.net/veloren_common/consts/index.html)
- Veloren server `Settings` fields include `max_players: u16`, `world_seed: u32`, `day_length`, `map_file`, `max_view_distance: Option<u32>`, `max_player_group_size`, `client_timeout: Duration`, `experimental_terrain_persistence`, `gameplay: GameplaySettings`, `moderation`, `world: WorldSettings`. None are movement physics — [docs.veloren.net: veloren_server::settings::Settings](https://docs.veloren.net/veloren_server/settings/struct.Settings.html)
- Veloren's server config lives in `settings.ron`, plus separate `admins.ron`, `banlist.ron`, `description.ron`, `whitelist.ron`; the example values are `max_players: 100`, `world_seed: 25269`, `max_view_distance: Some(65)`, `client_timeout` 40 s — [Veloren Book: Configuring the Server](https://book.veloren.net/players/server-hosting/configuration.html)
- Search snippets report that on a malformed `settings.ron` Veloren warns, writes a `settings.template.ron` with defaults and starts with defaults — [Veloren wiki: Userdata Folder Structure](https://wiki.veloren.net/wiki/Userdata_Folder_Structure) (seen in a search snippet, not in a full page read). The default `max_view_distance` differs between sources (Some(65) in the Book vs Some(30) on the wiki snippet).
- The Veloren client sends `ClientGeneral::SetViewDistance(ViewDistances)` (view distance is a client request); it also has `PlayerPhysics { pos, vel, ori, force_counter }` (client-sent physics state) and `RequestPlayerPhysics { server_authoritative: bool }` — [docs.veloren.net: ClientGeneral](https://docs.veloren.net/veloren_common_net/msg/client/enum.ClientGeneral.html)
- "I added a per-player setting to switch between server-authoritative and client-authoritative physics. With client-authoritative physics, which was previously the default, anyone could set their position and velocity… This isn't possible with server-authoritative physics… (which admins can force with the /server_physics command)" — [This Week In Veloren 116 (19 April 2021)](https://veloren.net/devblog-116)

### Inferences
- **For this project's prediction model**, Minecraft's approach is the relevant precedent: physics parameters as server-owned **data that the client receives**, so prediction uses the server's numbers. Our equivalent is putting a movement/interaction profile in pack data carried by the ADR 0012 `RegistrySnapshot` and covered by `content_hash`. That gives Minecraft's flexibility with a stronger guarantee: the hash check at handshake, versus Minecraft's per-entity runtime packets.
- Unlike Minecraft (doubles, `f64` base values), ours must ship **integers** (sub-block units, Q16) to keep INV-05. And unlike Minecraft's runtime `/attribute` changes, values should be immutable per server process (ADR 0012's immutable registry), at least until a design for synced runtime modifiers (buffs, ADR needed) exists.
- Veloren's model (compile-time `GRAVITY` + operator-only `settings.ron`) is the right **first step**: keep `game_sim` constants as code, versioned by the build (a mismatch is impossible because `PROTOCOL_ID` already ties client and server builds). Its client-authoritative default is explicitly what our ADR 0002 rejects, so we should not copy its physics authority model.
- Both games cap view distance on the server while letting the client choose a lower value. That supports (b) cap + (e) request for the interest R/H.
- Veloren's "start with defaults on a malformed file" behaviour conflicts with this repo's rule "never a silent fallback to a default" (`crates/game_server/src/main.rs:37-38`). Recommend fail-fast with all errors collected (like `validate_worldgen`), optionally writing a template only when the file is **absent**.

### Gaps
- I did not verify in Minecraft source how the client applies movement attributes to its own prediction (Minecraft Java is client-authoritative for movement with server sanity checks, so the analogy is about data flow, not authority).
- Veloren's exact defaults (`max_view_distance` 65 vs 30) conflict between the Book and the wiki snippet; not resolved.
- I did not confirm from a primary source what happens server-side when a Veloren client requests a view distance above `max_view_distance` (clamp vs refuse). Clamping is inferred from the setting's name and the Minecraft analogy.

## Q5. What configuration layering fits these findings (files validated, env as override)?

### Takeaway
Five sources, merged in a fixed order and validated once into typed structs:
1. code defaults;
2. a validated file per scope: `server.ron`, world metadata, pack data, client `settings.ron`;
3. `VOXEL_*` env vars as per-key overrides;
4. CLI flags if added;
5. secrets from env or a secret file only.

After the merge, a single validator applies ranges, code ceilings, `check_exposure` and the seed lock.

### Cited Findings
- RON is already a workspace dependency (`ron = "0.12.3"`, `Cargo.toml:49`) and content files use `#[serde(deny_unknown_fields)]` with collected validation errors (`crates/game_content/src/worldgen.rs:38-40`, `validate_worldgen`).
- The existing env loaders are injectable (`from_env(var: impl Fn(&str) -> Option<String>)`) and unit-tested with a fake map (`crates/game_server/src/config.rs:98-133,167-173`).
- New dependencies must go through `[workspace.dependencies]` (INV-14, `AGENTS.md`).
- ADR 0012: registry immutable for the server process lifetime; content change means restart.
- ADR 0018: the integrated server receives its configuration as a `Send` value built on the client thread, with a per-session netcode key that is never the dev key.

### Inferences
- **Proposed files:**
  - **`server.ron`** (server data dir), category (b):
    - `bind`, `allow_lan`, `max_clients`;
    - `view: (max_radius, max_half_height, default_radius, default_half_height)`;
    - `streaming: (window, unload_grace_secs, gen_tasks_per_player, gen_tasks_total)`;
    - `limits: (input_messages_per_frame, edit_bucket, ack_bucket, chat_bucket)`;
    - `net: (client_timeout_secs, pregame_timeout_secs)`;
    - `content: (dir, packs)`;
    - `worldgen: (column_cache_chunks)`.
    - No secrets.
  - **World metadata** (category (c), stored in the world's SQLite or a `world.ron` next to it, written once): `seed`, `worldgen_version`, `worldgen_hash`, `algorithm_version`, `global_map_resolution`, `spawn`, `created_by_build`. `VOXEL_SEED` is honoured only when creating a world.
  - **Pack data** (category (d), plus (a) when it affects prediction): `worldgen.ron` gains surface depth, bedrock floor and required block names. A future `movement.ron`/`rules.ron` holds the body/movement/interaction profile as integers, synced via the snapshot and hashed.
  - **Client `settings.ron`** (category (e), user config dir): mouse sensitivity, invert-Y, zoom step, requested view distance, graphics (shadows, upload budget, mesh tasks), UI scale, keybindings. Env overrides on the client only in `dev` (server address, client id).
- **Layer rules:**
  - Every key has a documented env name (`VOXEL_<SECTION>_<KEY>`).
  - An env var that is set but invalid is an error (already the rule).
  - An unknown key in a file is an error (`deny_unknown_fields`).
  - All errors are collected and reported together.
  - Effective config is logged at startup with secrets redacted.
- **Validation order:** parse each layer into an all-`Option` "raw" struct, merge, then one `validate()` produces the typed `ServerConfig`. This is where ranges, code ceilings, `check_exposure`, the secret-source rule and the world lock run, so an env override can never skip a check.
- **Rename for the integrated binary:** split `VOXEL_SERVER_ADDR` into bind vs connect names.
- **Integrated server (ADR 0018):** the `game` binary builds the server config in code (loopback or crossbeam, per-session key, LAN toggle from the UI), with no env parsing on the server thread. The same validator still runs, so "Open to LAN" goes through `check_exposure`.
- Determinism: nothing from `server.ron` may reach `game_sim`. Only snapshot-delivered pack rules may. This can be enforced by keeping `game_sim` APIs taking a `SimRules` resource that is only ever inserted from the content snapshot (client) or the loaded packs (server).

### Gaps
- An OS user-config directory helper (`dirs`/`directories`) is not in `[workspace.dependencies]`; choosing one (or hand-rolling with `std::env::var_os("APPDATA")` etc.) is open.
- Whether `server.ron` (RON, consistent with packs) or TOML (more familiar to server operators, a new dependency) is preferable is a product choice; RON is the zero-new-dependency option.
- Hot reload of (b) settings (rate limits without restart) was not researched; ADR 0012's immutability only covers content.
