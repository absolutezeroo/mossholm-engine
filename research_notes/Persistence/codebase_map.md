# Persistence: codebase map (state, hooks, identity, gaps, staged plan)

Branch `voxel/foundation`, read on 2026-12-09/10. Code read only, nothing compiled or run.
All paths relative to the repo root; `file:line` refers to the code as read.

Sources read: `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/INVARIANTS.md`, ADR 0005, 0006 (+ SQLite
amendment), 0009, 0012, 0014 (+ S3 and P2 amendments), 0016, 0018, 0020, 0023, 0024,
`docs/specs/0020-configuration.md`, `crates/game_persistence/*`, `crates/game_server/src/**`,
`crates/game/src/{main,integrated}.rs`, `crates/game_sim/src/{world,edit,lib}.rs` and
`physics/{movement,player}.rs`, `crates/game_voxel/src/chunk/{codec,storage}.rs` and
`registry.rs`, `crates/game_content/src/{lib,blocks,worldgen}.rs`, `crates/game_worldgen/src/lib.rs`,
`crates/game_client/src/net/{connection,world_sync}.rs`, `.agents/skills/persistence-change/SKILL.md`,
`Cargo.toml` (workspace deps).

**Numbering warning.** `AGENTS.md` numbers its invariant list 1–11; `docs/INVARIANTS.md` uses
INV-xx IDs that differ: items/currency in one transaction is **INV-08** (AGENTS item 7), nothing
blocking in the tick is **INV-09** (AGENTS item 8), INV-07 is the `unsafe` exception. Step names
also collide: "S4" in ADR 0005/0014 and `reports/Serveur réseau et génération procédurale.md:154`
is the **chunk compression codec bench** (lz4 vs zstd), and "C1" in ADR 0009 is the world name
table, while C1 in `docs/specs/0020-configuration.md` is the server file. The plan below uses
S4a/S4b/S4c as the caller asked and says where the compression step fits.

---

## 0. What exists in `game_persistence` today

Nothing but a placeholder.

- `crates/game_persistence/src/lib.rs:1-7`: doc comment + `use game_protocol as _; use game_voxel as _;`.
- `crates/game_persistence/Cargo.toml`: depends on `game_protocol`, `game_voxel`; `sqlx`, `tokio`,
  `thiserror`, `zstd` are commented out ("+ postgres or sqlite feature").
- `crates/game_persistence/migrations/.gitkeep`: empty migrations folder (so nothing is "committed"
  yet: the first migration can still be designed freely; INV-12 applies from its first commit).
- `crates/game_persistence/AGENTS.md`: rules (migrations with `down`, single write connection or
  `BEGIN IMMEDIATE`, `.sqlx` offline cache, no string-built SQL, concurrency tests, called via
  channels never from a tick system).
- `crates/game_server/src/lib.rs:34-35`: `use game_persistence as _;` placeholder.
- Workspace `Cargo.toml:61-64,87-91`: `zstd`, `lz4_flex`, `tokio`, `flume`, `sqlx = 0.8` all
  **commented out**. ADR 0024 says sqlx **0.9.1** (verified 2026-11-18) with `sqlite` and
  `begin_with("BEGIN IMMEDIATE")`; the workspace pin comment still says 0.8 "VERIFY". No
  `blake3` (content hash, ADR 0012) and no `uuid`.
- The `persistence-change` skill (`.agents/skills/persistence-change/SKILL.md`) is **stale**: it
  still says "PostgreSQL proposed, check which one was accepted" (l.8), uses `FOR UPDATE` (l.57)
  and "update the ECS only after commit" (l.76), which ADR 0024 explicitly removed. ADR 0024 says
  the skill is rewritten by the first persistence step.

---

## 1. State inventory

Legend for "lost today": everything is lost at restart; the column says what that means.

### 1.1 World identity and generation settings

| State | Where today | Created / changed | Lost today on restart |
|---|---|---|---|
| Seed | `ServerConfig::seed` `crates/game_server/src/config/settings.rs:109-111` (ponytail: "the world is regenerated at every start until C2 moves it into the world's world.ron"), default `DEFAULT_SEED` `settings.rs:45`, env `VOXEL_SEED` `config.rs:38` (line in `config.rs`'s `env` module) | Read every start from server.ron / env | Nothing lost because nothing is kept: a changed seed silently gives a different world (forbidden by ADR 0020 once worlds persist) |
| Worldgen settings | `content/core/worldgen.ron` → `WorldgenSettings` `crates/game_content/src/worldgen.rs:52-54` (has `version: u32` l.58; derives `Deserialize` only, **not `Serialize`**, so no snapshot can be written back as is) | Loaded by `load_core_pack` `crates/game_server/src/startup.rs:49-64` (`load_worldgen` l.61) | Tuning the pack file changes an existing world (C2 test "tuning worldgen.ron does not change an existing world" fails today) |
| Worldgen algorithm version | **does not exist** (no `GENERATOR_VERSION` const in `crates/game_worldgen/src/lib.rs`; only golden hashes in `crates/game_worldgen/tests/generate.rs:109`) | — | — |
| Spawn point | `SPAWN_COLUMN = (0, 0)` const `crates/game_server/src/world.rs:39-42` (ponytail: world.ron will hold it), placed by `ServerWorld::new` `world.rs:172-178` from the generator's column height | Recomputed every start | Recomputed; fine while worldgen is fixed |
| Spawn pregen radius | `spawn_pregen_radius` server setting `settings.rs:112-113` | server.ron | Not world state (server tunable) |
| Global map (ADR 0016) | *planned*: file in the world dir, keyed by (seed, worldgen hash, algorithm version) | — | — |
| World directory / name | **does not exist**: no `worlds/<name>/`, no `VOXEL_WORLD` (spec C2) | — | — |

### 1.2 Content: block name→id table and content hash

| State | Where today | Notes |
|---|---|---|
| Block ids | `build_core_registry` `crates/game_content/src/blocks.rs:116-149`: `core:air` = 0, others **sorted by name**, dense `BlockId(i)` = `defs[i]` (`BlockRegistry::new` `crates/game_voxel/src/registry.rs:79-110`). Doc l.118-120: "Until the world's persisted name table exists (step C1), adding a block may shift the ids after it." | Adding `core:aaa` today renumbers every later block: any persisted chunk would be corrupted. The **persisted table is a hard prerequisite for persisted chunks** (INV-16, ADR 0009). |
| Unknown ids | `BlockFlags::UNKNOWN`/`UNKNOWN_BLOCK` `registry.rs:27-32`; `flags(id)` of an id past the end is `UNKNOWN_BLOCK` (l.122-127); `name(id)` is `None` | ADR 0009: a name with no definition "becomes an unknown block that keeps its name and id". The registry cannot hold a *named* unknown entry with a hole yet: `new` takes dense defs, so a removed block needs a placeholder `BlockDef { name, flags: UNKNOWN_BLOCK, color }`. |
| Assignment function `assign_ids` | **does not exist** (INV-16 "tests and proptest of id assignment (`assign_ids`) *(planned)*") | ADR 0009 l.40: keep existing ids, append new names at the end (pack load order, then name), never reuse. |
| Persisted table | **does not exist**. ADR 0009 l.48: `block_names(id integer PRIMARY KEY CHECK (id BETWEEN 0 AND 65535), name text UNIQUE NOT NULL)` + `world_packs(pack_id, version, hash)`, loaded/extended in one transaction at startup, off tick. | Lives in the world's SQLite file (ADR 0006 amendment: "the `block_names` table of ADR 0009 is written as is in SQLite"). |
| Content hash | **does not exist** (no `content_hash`, no `blake3` dep). ADR 0012 l.34: BLAKE3 of `CONTENT_HASH_VERSION` + postcard of defs in id order, in `game_content`. ADR 0020 puts "content pack list and hash" in `world.ron`. | Also needed by handshake N7. |
| Who builds the registry | Dedicated: `crates/game_server/src/main.rs:77` (`load_core_pack`). Solo: `crates/game/src/main.rs:16` builds it **once for both apps**, then `game_client::content::load_block_textures(&content_dir, &registry)` (l.19) and `build_app(registry.clone(), …)` (l.21) **before** the server thread starts (l.26). Network client: `crates/game_client/src/content.rs:17` builds its own from local files. | With a persisted table, ids depend on the world, so in solo the world must be opened (table resolved) **before** the client app is built; the network dev client keeps building sorted-order ids until the registry snapshot (ADR 0012 N8) → **mismatch risk** (see §4). |

### 1.3 Chunks

| State | Where today | Created / changed | Lost today |
|---|---|---|---|
| Blocks of loaded chunks | `VoxelWorld { chunks: BTreeMap<ChunkPos, Arc<ChunkStorage>> }` `crates/game_sim/src/world.rs:27-30` (resource, shared sim type; `Arc` per chunk for copy-on-write snapshots, doc l.21-26 already anticipates "a server save or compression task") | Startup spawn area `world.rs:180-187`; on-demand generation `world/generation.rs:378-382`; edits `game_sim/src/edit.rs:131` (`set_block`) | All edits |
| Revision | **Only in the cached message** `ChunkMessages(BTreeMap<ChunkPos, WorldToClient>)` `world.rs:56-57`, read by `ChunkMessages::revision` l.61-67; bumped by `bump_cached_chunk` `crates/game_server/src/edit.rs:248-264` (`wrapping_add(1)`, l.262). `ChunkRevision(pub u32)` `crates/game_voxel/src/chunk/storage.rs:21-27` (wraps; compare with `wrapping_sub`). Every newly loaded chunk is built at revision 0: `chunk_data` `world.rs:279-285` (l.282). | Edit only | Revisions |
| Modified set (the de-facto dirty set) | `ChunkResidency::modified: BTreeSet<ChunkPos>` `crates/game_server/src/world/unload.rs:66-80` (field l.71), `mark_modified` l.97-99, set **first** by the edit handler `edit.rs:413-416` | Edit only | — (memory only; never cleared) |
| Pinned spawn area | `ChunkResidency::pinned` `unload.rs:68`, from `ServerWorld::insert_into` `world.rs:197-203` | Startup | — |
| Modified caps | `max_modified_chunks` (default 4,096, ceiling 16,384) and `max_modified_chunks_per_client` (1,024) `unload.rs:47-53`; `WorldLimits::modified_caps` `world.rs:142-149`; enforced in `check_and_apply` `edit.rs:222-230`; per-connection counter `EditLimiter::modified_chunks` `edit.rs:119-121` | Edit | Caps exist **only because there is no persistence** (`unload.rs:23-25` ponytail, ADR 0014 S3 amendment "Chunk persistence lifts the pinning and both caps") |
| Failed generations | `ChunkGeneration::failed` `world/generation.rs:163` | Generator panic | Fine to lose |
| Cached encoded bytes | `ChunkMessages` payload: uncompressed `encode()` bytes or `Uniform(id)` (`chunk_payload` `world.rs:288-293`) | Built per revision | Rebuildable |

Codec for blobs: `ChunkStorage::encode/decode` `crates/game_voxel/src/chunk/codec.rs:57,84`, versioned
`CHUNK_FORMAT_VERSION = 1` (l.25, "keep decoding the old versions stored on disk"), max
`MAX_ENCODED_CHUNK_LEN` = 65,538 (l.30), `decode` validates everything and never panics
("bytes may come from a client or a corrupted file", l.17-18) but does **not** check ids against the
registry (l.82: caller's job). Run `compact()` before encoding for canonical bytes (l.55-56).
Compression (zstd/lz4) is **not chosen yet** (ADR 0005 l.62-64: bench at step S4; INV-19
decompression-bomb tests are "planned, with chunk compression, step S4").

### 1.4 Players

| State | Where today | Notes |
|---|---|---|
| Identity | None of our own. The server knows only lightyear's `RemoteId(PeerId::Netcode(u64))` of the link (`crates/game_server/src/session.rs:101,111-114`). `PlayerId` is *planned* (`docs/ARCHITECTURE.md` "Network identifiers: `NetEntityId`, `PlayerId`, `ItemId` *(all planned)*"). See §3. |
| Position | `SimPos(SubBlockPos)` `crates/game_sim/src/physics/movement.rs:17`, plus `PrevSimPos` l.22 (set equal on teleport/respawn, l.19-20) | Spawned at `SpawnPoint` every connection: `session.rs:117-118` `player_bundle(spawn.0)` (`movement.rs:35-44`) |
| Velocity, movement state | `SimVel` `movement.rs:26`; `MoveState { on_ground, coyote_ticks, jump_buffer_ticks, prev_buttons }` `crates/game_sim/src/physics/player.rs:160-172` (flying is derived from `prev_buttons`, l.177-179) | Transient; persisting `flying` (and maybe `vel`) is the only part worth keeping, so a flyer does not fall on login |
| Look / heading | **No server component.** Only `MoveInput::yaw: u16` (`crates/game_protocol/src/input.rs:19-24`) inside `PlayerInput` (`movement.rs:31`), i.e. the last input. The camera (pitch, yaw) is client-side. | Restoring the look after login would need a server→client message (protocol change, INV-06). Recommend: persist the last `yaw` only if cheap, restore later. |
| Abilities | `MoveAbilities { fly, max_fly_speed }` `player.rs:148-155`; **derived at spawn** from `FlightPolicy::abilities(peer)` `session.rs:65-79`, inserted l.119 (ponytail l.36-37: until server commands and roles exist) | Policy-derived, not player state today. Persist only once commands/roles can grant per-player abilities. |
| Per-connection limiters | `EditLimiter` `edit.rs:105-125` (tokens, cooldown, counters, `modified_chunks` quota), `ChunkStream` | Connection state; the modified-chunk quota should move to the persisted player (INV-20 text) |
| Inventories | **do not exist** (ADR 0023 items, ADR 0024 journal, ADR 0025 protocol; plan steps I0–I3 `reports/Item system.md:43-46`) | — |

### 1.5 Clocks

- `Tick(pub u32)` `crates/game_sim/src/lib.rs:48`, copied from lightyear's `LocalTimeline` (game_net `tick.rs`): **restarts at 0 on every start**. ADR 0024's `chunk_edits(world_tick, …)` and `item_events(tick, …)` need a world-lifetime order: either persist a tick offset (`world_tick = base + Tick`) or order by an autoincrement event id. No world time/day exists yet.
- `ChunkResidency::idle_since` uses `Tick` with `wrapping_sub` (`unload.rs:153-154`): fine, in memory only.

---

## 2. Hooks

### 2.1 Every write path to a chunk on the server (dirty tracking)

Only three systems take `ResMut<VoxelWorld>` on the server (grep `crates/game_server/src`,
`game_sim/src`, `game_net/src`, tests excluded):

1. **Edits**: `handle_intents` `crates/game_server/src/edit.rs:276-371` → `FrameEdits::request`
   l.389-448 → `check_and_apply` l.196-239 → `game_sim::try_edit` → `VoxelWorld::set_block`
   `crates/game_sim/src/edit.rs:131` (`Applied { pos, old, new }` returned: exactly the
   `chunk_edits` row of ADR 0024). Then `mark_modified` `edit.rs:414` and
   `bump_cached_chunk` via `block_changed` `edit.rs:491-505`.
   **Hook:** at `edit.rs:413-417`, record `(tick, pos, old, new, new_revision)` in a per-tick
   `WorldJournal` resource and mark the chunk dirty (revision > saved revision).
2. **Generation results**: `collect_generated` `world/generation.rs:343-390`, insert at l.380-381
   (`messages.0.insert`, `world.insert_chunk`). Pure regeneration from the seed → **not dirty**.
   This is also the **load hook** (§2.2). Startup spawn area `world.rs:180-187`: same, not dirty.
3. **Unloading**: `unload_idle_chunks` `world/unload.rs:129-170`, removal at l.155-157.

No other writer today (no mods, block entities, fluids, falling blocks, explosions). Future writers
(ADR 0013 mod commands, ADR 0017 water, block entities B5) must go through **one server funnel**
that bumps the revision and marks dirty; recommend making that funnel explicit now
(e.g. `ServerWorldWrite`/`apply_block_change(world, messages, residency, journal, change)`) with a
test "every revision bump marks the chunk dirty", so a later writer cannot skip persistence.

Dirty rule recommendation: no new boolean. Keep per chunk `saved: Option<ChunkRevision>` (revision
last committed). Dirty ⇔ current revision ≠ saved (current from `ChunkMessages::revision`). A
generated chunk starts clean with `saved = None` and revision 0 meaning "not on disk, regenerable".

### 2.2 Load before generate

- Chunk selection: `spawn_generation` `world/generation.rs:282-337`; the per-stream predicate
  "already handled" is at l.317-319 (`world.chunk(pos).is_some() || generation.in_progress(pos)
  || generation.missing(pos)`); tasks start in `ChunkGeneration::start` l.205-222 on the server's
  own `TaskPool`; cancellation `cancel_unwanted` l.227-235 (rule shared with unload, `Retained`
  `world.rs:239-260`).
- Result: `collect_generated` l.343-390, never over a loaded chunk (l.372-377).
- **Hook:** keep an in-memory index `PersistedChunks: BTreeSet<ChunkPos>` (loaded at startup with
  one `SELECT pos FROM chunks`, blocking allowed before the tick; updated on each commit ack). In
  `spawn_generation`, a wanted chunk in the index gets a **load request** to the persistence
  reader (channel) instead of a generation task; pending loads count as `in_progress` (so streams
  wait, ADR 0014 S3 semantics) and are cancelled by the same `Retained` rule. A sibling
  `collect_loaded` (or the same collect with a `Loaded` outcome) decodes off tick, validates ids
  against the registry (unknown id → `UNKNOWN_BLOCK`, never a panic; INV-19 bounded decompression),
  and inserts with the **persisted revision** (needs `chunk_data_at(pos, chunk, revision)` next to
  `chunk_data` `world.rs:279`). Load failure (corrupt blob): typed error, log, and **never** silently
  regenerate over a saved chunk (that would erase player builds): mark failed + operator alert.
- Alternative (do the read inside the generation task: `read(pos).unwrap_or_else(generate)`) is
  simpler but puts DB reads on the worldgen pool and needs a sync read connection per thread;
  ADR 0006 asks for "requests by channel to the persistence task". Keep the channel design.

### 2.3 Unload paths

- Only `unload_idle_chunks` `world/unload.rs:145-157`. Keep-condition l.149:
  `wanted || residency.is_modified(pos)`. With persistence: keep when `wanted || dirty ||
  save_in_flight`; an idle chunk whose latest revision is committed can be dropped. Unloading
  **after the commit ack** removes the reload race (a reload reads what was committed; WAL readers
  see committed data only). Optionally request a save when a dirty chunk goes idle (ADR 0006
  "written periodically and on unload").
- Generation cancellation `generation.rs:290-301` (no state lost).
- Drop of the whole world (`ChunkGeneration` field order `generation.rs:151-159`: tasks then pool).

### 2.4 Shutdown paths

- **Dedicated**: `crates/game_server/src/main.rs:108` `app.run()` then `Ok(())`. There is **no
  Ctrl+C / SIGTERM handling** (grep finds none; `MinimalPlugins` is used, `startup.rs:35`). Today a
  Ctrl+C kills the process: with persistence that loses up to one save interval (acceptable by
  ADR 0006's write-behind window, zero for the journal once committed) but should become a clean
  stop: a signal handler that raises the same kind of stop flag as the integrated server.
- **Integrated**: `IntegratedServer::stop` `crates/game/src/integrated.rs:59-65` (flag + `join`),
  called by `crates/game/src/main.rs:36` after `client.run()`; server side `exit_when_stopped`
  `integrated.rs:136-140` writes `AppExit::Success`, `app.run()` returns at l.196. Window closed
  during spawn-area generation: server finishes generation then exits at its first frame (test
  `stop_during_world_generation_joins_the_thread`, `crates/game/src/integrated/tests.rs:99`).
  ADR 0018 l.54, l.74: "the server saves before exiting, off tick (INV-09)", also at pause.
- **Important Bevy detail (to verify in bevy_app 0.20.1 source):** `App::run(&mut self)` moves the
  app into the runner (`mem::replace(self, App::empty())`), so **the ECS world is gone when `run()`
  returns**. The final snapshot must therefore be *collected inside the app*, e.g. a system in
  `Last` that reads `AppExit` messages (same frame as `exit_when_stopped`) and sends "save all dirty
  chunks + all players + flush" to the writer (non-blocking send), and only the **join of the writer
  thread** happens after `run()` returns (blocking is fine there: no tick). Same shape for the
  dedicated binary.
- Thread panic: `stop()` maps a server-thread panic to an error (`integrated.rs:63`): the writer
  thread must still finish its current transaction (it is a separate thread owning the
  connection), so a panic loses at most the not-yet-sent tick.

### 2.5 Player connect / disconnect

- Connect: `spawn_player` observer on `Add<Connected>` `crates/game_server/src/session.rs:99-132`
  (ponytail l.97-98: `Connected` stands in for `Ready` until the pre-game handshake N7). It spawns
  `player_bundle(spawn.0)` + `replicated_player(link, remote.0)` + `MoveAbilities` (l.117-120) and
  inserts `EditLimiter`, `ChunkStream` on the link (l.121-124). **Hook:** resolve identity
  (`RemoteId` → `PlayerId`), then spawn at the saved position. Loading a player record is I/O:
  never in the observer. Options: (a) async request + `PendingSpawn` state on the link, spawn when
  the reply is drained (fits the future pre-game `AwaitingContent` → `Ready` session state of ADR
  0012); (b) preload all player rows at startup (fine for solo and small worlds, not an MMO).
  Recommend (a) with a timeout, and a write-back cache so a player who reconnects before the save
  of its disconnect is committed gets the in-memory latest record (the "double load" dupe class of
  ADR 0024).
- Disconnect: **no code** (`session.rs:94-95`): lightyear despawns the player because
  `ControlledBy { lifetime: SessionBased }` (`crates/game_net/src/input.rs:60-69`). **Hook:** an
  observer `On<Remove, PlayerIdentity>` (or `On<Despawn>`) on the player entity, which in Bevy runs
  before the components are dropped (verify for 0.20), snapshots `SimPos`/`MoveState`/etc. and
  queues the write. Observing `Add<Disconnected>` on the link instead races lightyear's own despawn
  observer (order unspecified). INV-27 later: a leaving entity accepts no item operation.
- Tests to reuse: `disconnect_despawns_the_player` `crates/game_server/tests/connection.rs:726`.

---

## 3. Identity

Today:
- The server identifies a connection by lightyear's `RemoteId(PeerId::Netcode(client_id))`, set by
  netcode from the connect token (`session.rs:88-92`, "never a value from a game packet"). There is
  no `PlayerId` type anywhere (grep: no match in `crates/**/*.rs`).
- Solo: the client id is the constant `LOCAL_CLIENT_ID = 1` `crates/game/src/integrated.rs:34-35`
  (also used for the host's flight grant, l.162-165): **stable across restarts**, so a single-player
  identity exists de facto.
- Dev network client: `client_id` is **random per process** unless `VOXEL_CLIENT_ID` is set
  (`crates/game_client/src/net/connection.rs:45-51`), and under `Authentication::Manual` a client
  picks its own id (`connection.rs:66-77`, dev key): **neither stable nor trustworthy**.
- Netcode refuses a second connection with the same client id while the first is connected
  (comment `connection.rs:46-47`), which prevents a simultaneous double login per id but not a
  reconnect during the disconnect save.
- ADR 0003 l.90: production connect tokens carry 256 bytes of user data that will hold the account
  identity, converted to `PlayerId` (INV-10). ADR 0018 l.58 and l.129: LAN players get host-issued
  tokens with host-chosen ids; before "open to LAN", the host must not be identified by id 1 alone.

Missing for a stable identity:
1. A `PlayerId` newtype (persisted + possibly on the wire): put it in `game_protocol` next to the
   other wire ids (`game_persistence` may depend on `game_protocol`), never `Entity` (INV-10).
2. A server-side mapping **auth subject → `PlayerId`**, allocated by the server, so `PlayerId` is
   decoupled from the netcode client id (which becomes per-session with real tokens):
   `players(player_id INTEGER PRIMARY KEY, auth_kind TEXT, auth_subject TEXT, UNIQUE(auth_kind,
   auth_subject), created_at, last_seen)`. Solo: `auth_kind = 'local_host'`, subject constant. Dev:
   `'dev_client_id'`, subject = client id (insecure, dev only, documented). Accounts later:
   `'account'`, subject from the token user data.
3. A `PlayerIdentity(PlayerId)` component on the player entity, set at spawn, read by the save
   observers and by the edit quota.
4. The per-player modified-chunk quota keyed on `PlayerId` (INV-20 requires it before X1).
5. Name/display name: none today; out of scope until accounts.

---

## 4. Gaps and risks vs ADR 0006/0024, INV-08/09/16/19/20/22/23–27

1. **Block id stability (INV-16) is the first blocker**: sorted-by-name ids (`blocks.rs:116-149`)
   make any persisted chunk wrong after a content change. No `assign_ids`, no `block_names`, no
   named-unknown registry entry.
2. **Client/server id mismatch** once the table diverges from sorted order: solo is safe only if
   `crates/game/src/main.rs` builds the client registry from the world's table (reorder l.16-21 so
   the world is opened first). The network dev client (`game_client/src/content.rs:17`) builds
   sorted ids until ADR 0012 N8 (registry snapshot); until then a world whose table is not the
   sorted order would mis-render/mis-predict on that client. Mitigation for S4a: compute
   `content_hash` on both sides and refuse/log a mismatch (N7's temporary "compare local pack hash"
   deviation, ADR 0012 l.80), or block dedicated worlds whose table ≠ sorted order until N8.
3. **Generator depends on ids**: `WorldGenerator::new(seed, settings, registry)` resolves block
   names to ids (`crates/game_worldgen/src/lib.rs:119-163`); the table must be fixed before the
   generator is built (startup order: open world → table → registry → generator).
4. **World locking (INV-22, ADR 0020, spec C2) not implemented**: seed from server.ron each start
   (`settings.rs:109-111`), no `world.ron`, no worldgen snapshot/hash (`WorldgenSettings` is not
   `Serialize`: snapshot the **file text** verbatim and hash it, which is exact and avoids a float
   round-trip), no algorithm version constant, spawn point constant.
5. **Revision not persisted**: lives only in `ChunkMessages`; reloads restart at 0. Today harmless
   (a client gets a full `ChunkData` again and resets its held revision,
   `crates/game_client/src/net/world_sync.rs:146-152`), but ADR 0014 caches by `(ChunkPos,
   ChunkRevision)` and ADR 0024 journal replay needs a per-chunk order: persist it.
6. **Dupe class "stores saved at different times" (ADR 0024, INV-24)**: if S4b saves only periodic
   chunk snapshots, I2 cannot add item-granting edits without a replay path (an item committed with
   its `chunk_edits` row while the chunk blob is older would re-grant on the next break). Therefore
   **journal every edit as `chunk_edits` rows from S4b**, in tick order through the single writer,
   and treat blobs as compaction: load = blob at revision r + replay rows with revision > r. Then I2
   only adds item rows to the same per-tick transaction. Add a `revision` column to ADR 0024's
   sketch `chunk_edits(world_tick, chunk, local, old_block, new_block)`.
7. **Async bridge (INV-09)**: nothing exists. Design constraints: SQLite is blocking I/O even behind
   sqlx; one writer connection (ADR 0006 amendment, ADR 0024 "single writer thread"), reads through
   a small pool; bounded channels; the tick only `try_send`s and drains replies; a full channel is
   backpressure (refuse edits in new chunks, reuse `EditRejection::ModifiedChunksFull`, no protocol
   change) never an unbounded queue. sqlx needs a tokio runtime: the persistence crate owns a
   dedicated thread with a current-thread runtime (the integrated server has none). Compression of
   blobs: off tick (writer thread or `AsyncComputeTaskPool`; in solo that pool is shared with client
   meshing, ADR 0014 P2 amendment, so prefer the writer thread).
8. **Shutdown flush** must be collected inside the app (see §2.4, `App::run` consumes the app) and
   the writer joined after; dedicated has no signal handling.
9. **Integrated server specifics**: the world directory must be chosen before the client app is
   built (registry); no tokio runtime exists; pause-save (ADR 0018 l.74) needs the same "save all"
   request; one SQLite file per world and one server per file (ADR 0006 "one writer, one process"):
   lock the world dir (lock file or SQLite `locking_mode`) so a dedicated server and a solo game can
   never open the same world at once.
10. **Caps semantics change**: `max_modified_chunks` today bounds memory of never-unloadable chunks;
    with persistence it should bound **dirty, unsaved** chunks (writer lag), and the disk side needs
    a per-`PlayerId` quota (disk DoS: a griefer modifying chunks everywhere). Docs to update:
    `crates/game_server/AGENTS.md:42-43`, ADR 0014, `docs/ARCHITECTURE.md`.
11. **INV-19**: decoding a blob read from disk = data from a peer-like source: bound the declared
    decompressed size (≤ `MAX_ENCODED_CHUNK_LEN`) before allocating, then `ChunkStorage::decode`.
    The decompression-bomb tests are still "planned, step S4" (compression).
12. **INV-23–27 (items)**: nothing to break yet, but S4b must already use the **one ordered stream /
    one writer / one transaction per tick** shape so I2 slots in: `WorldJournal { tick, chunk_edits,
    chunk_snapshots, player_snapshots, (later) item_ops }`. INV-26: chunk blob schema must have no
    item field; INV-27: player save observer is also where item ops get refused later.
13. **Failure policy**: ADR 0024 says divergence stops item ops; for chunks, define: a failed
    commit keeps the chunks dirty and retries with backoff, an operator alert, and refusal of new
    modified chunks when the dirty cap is hit. Never drop an unsaved dirty chunk.
14. **sqlx version / `BEGIN IMMEDIATE` / `#[sqlx::test]` under SQLite / `synchronous` level** are
    marked unverified in ADR 0006; ADR 0024 records sqlx 0.9.1 verified; re-verify on crates.io and
    docs.rs before the first PR (memory rule: never code from memory). `cargo deny` for libsqlite3
    bundled build licence.
15. **Ticks restart at 0**: persist a world tick base in `world_meta` (or order by autoincrement)
    for journals.

---

## 5. Staged plan proposal

Each step is one focused PR (< ~400 lines where possible), merged and verified before the next.
Compression (old "S4" codec bench) can run in parallel with S4a; S4b needs its decision (or
starts with uncompressed blobs + a codec byte, then adds zstd).

### S4a-1. World directory + `world.ron` (spec C2), no SQL

- `crates/game_server/src/config/settings.rs` (+ layer, template, `config/server.ron.example`):
  `world_name` (`VOXEL_WORLD`), `worlds_dir`; `seed` becomes "world creation only".
- New `crates/game_server/src/world/meta.rs` (world/ folder exists): `WorldMeta` / `WorldMetaLayer`
  (version, seed, world radius if any, worldgen **file text** snapshot + hash, worldgen algorithm
  version, pack list (+ content hash once it exists), spawn point, opened-by history); create
  (atomic temp + rename, `.bak` before a migration rewrite), open, compare (a different seed /
  worldgen hash requested → error naming both values). Pure parse/validate in `game_content::config`
  helpers; disk side in `game_server` (startup only).
- `crates/game_worldgen/src/lib.rs`: `pub const GENERATOR_VERSION: u32`.
- `crates/game_server/src/startup.rs` (`generate_world` l.99-119) and `world.rs:39-42,172-178`:
  generation from the stored snapshot; spawn from `world.ron` (computed once at creation).
- `crates/game_server/src/main.rs`, `crates/game/src/main.rs` + `integrated.rs` (`WorldSettings`
  l.40-46): open the world before building apps; solo world dir under the user data dir (research
  the crate: `directories`/`etcetera`, spec C5) or `worlds/solo` for now.
- A world-dir lock (one process per world).
- Tests: create then reopen gives identical chunks (golden of a few chunk hashes); reopening with
  another seed fails with both values in the message; editing `content/core/worldgen.ron` does not
  change an existing world; corrupt/unknown-key `world.ron` refused with position; a second open of
  a locked world fails; integrated test: two successive `start`/`stop` on the same dir keep the seed.

### S4a-2. `game_persistence` skeleton + block name table + content hash

- `Cargo.toml` workspace: `sqlx` (verified version, `sqlite`, `runtime-tokio`, `macros`,
  `migrate`), `tokio` (rt, sync), `blake3`; `cargo deny check`.
- `crates/game_persistence/`: `WorldDb::open(path)` (WAL, `busy_timeout`, `foreign_keys`,
  `synchronous` setting), `migrations/0001_world.sql` (STRICT tables: `world_meta(key, value)`,
  `block_names`, `world_packs`), `.sqlx/` cache; startup-only sync API (run on the persistence
  thread, blocking allowed before the tick); writer thread skeleton with a bounded command channel
  and a `Shutdown` that flushes then exits (`PersistenceHandle`).
- `crates/game_content/src/`: `assign_ids(existing: &[(u16, String)], packs) -> NameTable` (keep,
  append new at the end in pack order then name, never reuse, air = 0) and a registry builder in
  table order with named-unknown placeholders (`BlockFlags::UNKNOWN_BLOCK`, name kept);
  `content_hash` (ADR 0012 encoding). `crates/game_voxel/src/registry.rs`: accept placeholder defs
  (flags already exist); doc comment `blocks.rs:118-120` updated.
- `crates/game/src/main.rs:12-21`: registry from the world table, then textures and client app.
- Docs: rewrite `.agents/skills/persistence-change/SKILL.md` for SQLite + ADR 0024 (then
  `cargo xtask sync-skills`), `crates/game_persistence/AGENTS.md`, `docs/ARCHITECTURE.md`,
  INV-16 check marked done, `docs/GLOSSARY.md` (world name table, world directory).
- Tests: proptest of `assign_ids` (existing ids never change, no reuse, air stays 0, same input ⇒
  same table, removed name keeps its id as unknown); `#[sqlx::test]` (or temp file) "world file
  created, migrated, reopened" (ADR 0006 confirmation); migration `down` tested; content hash
  determinism; startup refuses a table with id 0 ≠ `core:air`; solo integrated test still passes.

### S4b. Modified chunks: journal + blobs, load before generate, unload when clean

- Migration `0002_chunks.sql`: `chunks(x, y, z, revision, format, codec, blob, PRIMARY KEY(x,y,z))`
  and `chunk_edits(seq INTEGER PRIMARY KEY, world_tick, x, y, z, local, old_block, new_block,
  revision)`; `world_meta.world_tick_base`.
- `crates/game_persistence/src/chunks.rs`: per-tick `commit_tick(journal)` in one `BEGIN IMMEDIATE`
  transaction on the writer connection; `save_snapshots` (compaction: write blob at revision r,
  delete `chunk_edits` ≤ r for that chunk, same transaction); `load(pos)` on a read connection
  (blob + replay edits > r); bounded decode (INV-19); `list_positions()` at startup.
- `crates/game_server/src/world/persist.rs` (new plugin): `WorldJournal` resource filled at
  `edit.rs:413-417` (through the single write funnel), `send_journal` system each tick (`try_send`,
  never wait), `collect_persistence_replies` (commit acks → `saved` revisions, load results),
  periodic snapshot of dirty chunks (`save_interval_ticks` server setting, ADR 0020) using
  `VoxelWorld::shared_chunk` (`game_sim/src/world.rs:61-63`) so encoding/compression happens off
  tick; final "save all + flush" on `AppExit` in `Last`.
- `world/generation.rs`: pending loads alongside tasks (l.150-171, l.282-337, l.343-390); 
  `world.rs`: `chunk_data_at(pos, chunk, revision)`; `world/unload.rs`: `ChunkResidency` gains
  `saved`/`in_flight`, keep-condition l.149 → dirty or in flight; caps reinterpreted (dirty cap,
  per-player quota pending S4c); pinning of the spawn area can stay (spawn speed) but is no longer
  needed for correctness.
- `crates/game_server/src/main.rs:108` and `crates/game/src/integrated.rs:196`: join the writer
  after `run()`; dedicated Ctrl+C → stop flag.
- Docs: ADR 0014 amendment (unloading, caps), ADR 0006/0024 pointer (edits journaled from S4b,
  `revision` column), `crates/game_server/AGENTS.md:42-48`, `ARCHITECTURE.md`.
- Tests: edit → restart (drop app, reopen) → same block and revision; modified chunk unloaded only
  after its commit ack, then reloaded identical (no regeneration); unmodified chunk still
  regenerated; a gated/slow writer never blocks the tick (pattern of
  `ticks_go_on_while_generation_is_pending_and_caps_hold`, `world/tests.rs:218`) and full channel
  refuses new modified chunks instead of growing; kill-between-steps: journal committed without
  snapshot replays correctly, snapshot without later edits loses only uncommitted ticks; corrupt
  blob → typed error, chunk not regenerated over; oversize declared length rejected before
  allocation; proptest "random edits, random save/unload/restart points ⇒ world equals in-memory
  model"; integrated: edit, `stop`, `start` again, block still there.

### S4c. Players: identity, position write-behind

- `crates/game_protocol/src/`: `PlayerId` newtype (no wire use yet, so no protocol bump unless sent).
- Migration `0003_players.sql`: `players(player_id, auth_kind, auth_subject, UNIQUE(...), pos_x,
  pos_y, pos_z, flying, yaw, last_seen_tick)`.
- `crates/game_server/src/session.rs`: identity resolution (`RemoteId` → auth subject → `PlayerId`
  via async request, `PendingSpawn` on the link, spawn at saved position with `PrevSimPos` = `SimPos`;
  first login at `SpawnPoint`); `PlayerIdentity` component; `On<Remove, PlayerIdentity>` save
  observer; periodic write-behind (30–120 s, ADR 0006) in the same per-tick journal stream;
  write-back cache for reconnect-before-commit; modified-chunk quota moved from `EditLimiter`
  (`edit.rs:119-121`) to the player record. Saved position validated on load (in world, chunk
  loaded or wait for it; never trust a stale position inside a block that was since filled: nudge
  up or fall back to spawn).
- `crates/game/src/integrated.rs`: solo identity = `local_host` (not "client id 1", ADR 0018
  l.129).
- Tests: connect, move, disconnect, reconnect ⇒ same position (in-memory client/server test,
  `tests/connection.rs` harness); server restart ⇒ same; reconnect while the disconnect save is in
  flight ⇒ latest position, not the older row; two dev clients with different ids ⇒ two rows; quota
  follows the player across reconnections (INV-20 note becomes checkable); slow DB ⇒ spawn waits,
  tick goes on; saved position inside a now-solid block ⇒ safe spawn.

### Then items (I0 → I1 → I2 → I3, `reports/Item system.md:43-46`)

I2 adds `item`, `item_events`, `id_blocks` tables and `ItemOp` journal rows to the **same per-tick
transaction** as `chunk_edits` (INV-23/24), hi/lo `ItemId` allocation (INV-25), no item data in
chunk blobs (INV-26), item ops refused on despawning/disconnecting entities using the S4c observer
(INV-27), plus the ADR 0024 confirmation tests (conservation proptest, ECS-vs-DB differential, kill
tests at every commit step, the five dupe scenarios).
