# Player state lifecycle for S4c: when and how to load and save it, ordering against chunk saves, crash behaviour

Scope: step S4c of `docs/ROADMAP.md` ("`PlayerId`, identity table, position / look / abilities loaded without blocking the tick, saved on leave and on an interval"). The notes mirror the chunk persistence already built in S4b. Repository sources were read on 2026-12-11 from the working tree of branch `voxel/foundation`, at commit 62bd7b6 plus uncommitted S4b-9b work. External sources were fetched the same day. Tags: [repo] is our own code or docs, [primary] is upstream source or official docs, [inference] is a reasoned conclusion that no source states, and [unverified] is a claim that was not checked.

## 1. When and how to load a player (connect, off-tick read, pre-game, waiting for chunks, failures, cancellation)

### Takeaway
Start the load when lightyear reports `Connected`. Run it off the tick, as a request whose reply comes back on a channel, and keep a `PendingSpawn` state on the link meanwhile. Spawn the player entity only once three things hold: (a) the row is loaded, or the memory snapshot is used (section 3); (b) the chunks under the saved box are integrated and the position has been checked against them; (c) in N7, the session is `Ready`. A failed or timed-out load **refuses the login**. It never spawns the player at `SpawnPoint`, because a later save would then overwrite the saved row (the player equivalent of "never regenerate over a saved chunk"). A load whose link vanished is discarded when it answers, as late chunk loads are.

### Cited Findings
- Today the player is spawned synchronously in the `spawn_player` observer on `Add<Connected>`, always at `SpawnPoint`. It gets `MoveAbilities` from `FlightPolicy::abilities(remote.0)` and its link gets `EditLimiter` + `ChunkStream`. A `ponytail` comment says "`Connected` stands in for `Ready` until the pre-game handshake (ADR 0012, step N7)" — [session.rs](../../crates/game_server/src/session.rs) [repo].
- ADR 0012 amendment of 2026-12-07: lightyear has no pre-game phase. Our own `Session` state goes to `AwaitingContent` on `Add<Connected>`. "Only then [after `Ready`] does the server create the player entity … and start streaming chunks". "A client that stays in pre-game beyond a bounded delay is disconnected (delay to be set)" — [ADR 0012](../../docs/adr/0012-content-synchronisation.md) [repo].
- The earlier codebase map recommended "(a) async request + `PendingSpawn` state on the link, spawn when the reply is drained (fits the future pre-game `AwaitingContent` → `Ready` session state of ADR 0012)" over "(b) preload all player rows at startup", with a timeout. It also recommended a write-back cache for reconnect-before-commit — [codebase_map.md §2.5](../Persistence/codebase_map.md) [repo].
- INV-09: no blocking call in a tick system. The world database is reached only through `DbClient` (`try_send` on a bounded queue, `try_recv`) — [INVARIANTS.md](../../docs/INVARIANTS.md) [repo].
- Chunk loads already have their own lane. Reader tasks each own a read-only connection on the `world-db` runtime and answer per request. `ChunkLoads::load(key)` is "for a task on a pool, never in a system", and a load whose caller gave up is skipped or its answer dropped — [writer/load.rs](../../crates/game_persistence/src/writer/load.rs) [repo]. The S4b report said: "The read-path fix (loads off the serial writer loop) is a prerequisite for S4c's player loads as well" — [Chunk persistence S4b.md](../../reports/Chunk%20persistence%20S4b.md) [repo].
- A load that needs two statements must run them in **one deferred read transaction**. Otherwise they see two snapshots, and a commit in between yields an inconsistent read — [Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md) [repo].
- A player whose move touches an unloaded chunk **freezes**: "position and movement state" unchanged; "an unloaded chunk … the box does not move at all" — [game_sim physics/player.rs, collision.rs](../../crates/game_sim/src/physics/player.rs) [repo]. A player spawned before its chunk arrives therefore does not fall through the world. Its client would still see nothing to stand on.
- Luanti `ServerEnvironment::loadPlayer`: if the database has no row, `playersao->setNewPlayer()` and `setBasePosition(m_server->findSpawnPos())`, then `player->setModified(true)` so the new player is saved. A stored position over the limit (`objectpos_over_limit`) is also reset to `findSpawnPos()` — [serverenvironment.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary, read through a fetch summary].
- Luanti refuses a second login of a name already in memory: `DenyAccess(peer_id, SERVER_ACCESSDENIED_ALREADY_CONNECTED)` in `StageTwoClientInit` — [server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp) [primary].
- Minecraft (26.1 decompiled mirror): `PlayerList.loadPlayerData` is a direct synchronous `this.playerIo.load(nameAndId)` returning `Optional<CompoundTag>`. `disconnectAllPlayersWithProfile(UUID)` kicks every online player with the same profile ("duplicate login") — [PlayerList.java](https://raw.githubusercontent.com/extremeheat/extracted_minecraft_data/client26.1/client/net/minecraft/server/players/PlayerList.java) [primary mirror]. Vanilla loads player files synchronously. That is fine for a small file on a dedicated server thread, but INV-09 forbids it here.
- Veloren: on character select, the server first checks `character_updater.has_pending_database_action(character_id)`. It then calls `character_loader.load_character_data(entity, …)`, described as "a request to load the character's component data from the DB. Once loaded, persisted components such as stats and inventory will be inserted for the entity" — [character_screen.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/msg/character_screen.rs) [primary].
- netcode refuses a second connection with the same client id while the first is connected. The dev client id is random per process unless `VOXEL_CLIENT_ID` is set. In solo it is the constant `LOCAL_CLIENT_ID = 1` — [codebase_map.md §3](../Persistence/codebase_map.md), [integrated.rs](../../crates/game/src/integrated.rs) [repo].
- Spawn-area chunks are pinned and generated or loaded at start-up (`ServerWorld::open`, `load_blocking`). Any other chunk is acquired on demand. An acquire is load, else generate, off the tick. A failed load is retried and never generated over — [game_server AGENTS.md](../../crates/game_server/AGENTS.md) [repo].

### Inferences
- **Load lane.** There are two workable shapes, and both stay off the tick:
  - (A) A reader-lane `LoadPlayer { auth_kind, auth_subject }`. A reader task reads the identity row and the player row in one deferred transaction. The tick consults its unconfirmed map first (section 3), so the lane only ever needs committed data. This matches S4b's direction: loads never queue behind writes.
  - (B) A writer-lane request. It is FIFO, so a load queued after a leave-save sees that save. It can also insert a new identity row in the same transaction. But it waits behind up to `db_queue_capacity` (default 1,024) queued writes when the writer is behind, and it still needs the memory map for a save that a full queue kept in `carry`.
  - **Recommended: (A)**. Generalise `LoadRequest` into an enum, or add a sibling `PlayerLoads` handle with the same per-request reply channel. Answers are drained by the tick or awaited by a task. Player loads are rare (a connect each), so the existing readers suffice.
- **Identity creation** (first login): the reader answers `Absent`. The tick then allocates a `PlayerId` from a counter read at open (`max(player_id) + 1`, the same pattern as `chunk_edits.seq`'s `next_seq` [repo AGENTS.md]). It journals the identity row **in the next tick batch**, together with the player's first snapshot.
  - Nothing durable can refer to the new id before that transaction commits (prefix property). An id allocated then lost to a crash is therefore harmless.
  - `UNIQUE(auth_kind, auth_subject)` in the schema is the backstop.
  - Keep a run-lifetime map `AuthKey → PlayerId` for every player seen this run. A rejoin before the first commit then reuses the id instead of allocating a second one.
- **States on the link**:
  - `Connected` → `LoadingPlayer { since: Tick, request }`, which runs in parallel with N7's `AwaitingContent`.
  - → `AwaitingChunks { snapshot }`: acquire the chunks that the saved player box touches (one to four chunks, plus the one below the feet).
  - → validate the snapshot against those chunks: inside the world (`is_in_world`); not intersecting a solid block, otherwise nudge up within a bounded number of blocks, else fall back to `SpawnPoint` and log.
  - → `Ready` (N7) **and** validated → spawn with `SimPos = PrevSimPos = saved`, then start the `ChunkStream`.
  - Before N7 exists, "loaded + chunks ready" alone gates the spawn.
- **What the client sees.** Today the client simply has no player entity yet, so its pre-game or loading screen is the same as waiting for `Ready`. No protocol change is needed if the client already waits for its own replicated player. A progress message ("loading your character…") would be a new message: `PROTOCOL_VERSION` + 1, per INV-06.
- **Bring the chunks in early.** The `ChunkStream` could be created centred on the *saved* position while the entity does not exist yet. That needs `ChunkStream` to accept a centre that is not the player's `SimPos`. The simpler path is to add the saved chunks to the acquire set the way a stream would, and to start the real stream at spawn. The sim's freeze in unloaded chunks is the safety net if the spawn ever races a chunk.
- **Failure policy:**
  - `Corrupt` row → refuse the login with a typed error and an operator alert. Quarantine the row; never overwrite it.
  - Transient error → retry with back-off up to `player_load_timeout`.
  - Timeout → disconnect with a reason ("world database busy").
  - Never spawn a saved player at `SpawnPoint` on error: the next leave or interval save would destroy the real row. This mirrors "never regenerate over a chunk whose load failed" [repo load.rs].
- **Timeouts.** Use a setting `player_load_timeout_ticks`, or ms, in `server.ron` under INV-22. A provisional value is about 10 s, matching or below the N7 pre-game bound. Chunk acquisition for the spawn box shares this deadline.
- **Disconnect during load or chunk wait.** lightyear despawns the link. When the answer arrives, the tick finds no link in `LoadingPlayer` for that request and drops it, the same "discard late results" rule as chunk loads [repo report]. A read has no side effect to undo. A planned first-login identity allocation was not journaled yet, so nothing leaks. Keep the in-run `AuthKey → PlayerId` entry so a quick retry reuses it.
- **Duplicate login of one identity.** netcode prevents it per client id. Once auth subjects come from tokens (ADR 0003, X1), two client ids may map to one subject. The policy must then be either Minecraft's (kick the old session) or Luanti's (refuse the new one). Kicking the old session runs its leave-save first, which section 3 covers.

### Gaps
- Whether modern Minecraft makes the server wait for spawn chunks before placing the player, or only shows a client-side "Loading terrain" screen, was not checked [unverified].
- The exact N7 pre-game timeout value is not set anywhere yet (ADR 0012 says "delay to be set").
- Whether `ChunkStream` can be centred before a player entity exists needs a code read of `streaming/stream.rs`. It was not read here.

## 2. When to save, and in which transaction (leave, interval, FinalSave; tick batch versus separate requests; writer ordering)

### Takeaway
Save on leave, on an interval, and (indirectly) at shutdown. Put player rows **inside the tick's `CommitTick` transaction**, for example as a `players` vector in `TickBatch`, not as separate writer requests. Three reasons:
- One transaction makes "player at tick T + chunks at tick T" atomic.
- It inherits the journal halt. Today a failed `CommitTick` halts only later `CommitTick`s, and other request kinds still commit, so a separate player request could commit **after** a failed chunk tick.
- I2 already requires item ops in that same transaction (INV-24).

The leave snapshot must be taken when lightyear disconnects the link, during a normal frame, not in `FinalSave`.

### Cited Findings
- The writer serves requests "one at a time, in the order they were sent: a request sees everything committed by the requests before it" — [request.rs](../../crates/game_persistence/src/request.rs) [repo].
- A `CommitTick` is one `BEGIN IMMEDIATE` transaction: "after a crash the database holds every tick up to some tick, whole, and none after it" — [chunk/batch.rs](../../crates/game_persistence/src/chunk/batch.rs) [repo].
- "Any failure rolls the whole tick back **and halts the journal**: every later `CommitTick` is `DbError::JournalHalted` … **other requests still work**" — [game_persistence AGENTS.md](../../crates/game_persistence/AGENTS.md) [repo]. A player save sent as a different `Request` variant would therefore still commit after a halted chunk journal.
- On the server, `ChunkSaves` builds one batch per tick in `PostUpdate` (`commit_chunk_saves`). If the queue is full, the batch is kept in `carry` and sent first next tick, and edits are refused meanwhile. A failed commit halts saves for the run (an operator alert) — [world/save.rs](../../crates/game_server/src/world/save.rs) [repo].
- ADR 0024 (ordered journal): item operations of a tick are committed together with that tick's chunk edits, in game order, by the single writer. "Player position and other non-item state keep ADR 0006's write-behind" — [ADR 0024](../../docs/adr/0024-inventory-persistence-ordered-journal.md) [repo]. INV-24: a chunk edit that grants or consumes items is journaled in the **same** transaction as the item op. "A chunk and an inventory saved at different times is the most common duplication" — [INVARIANTS.md](../../docs/INVARIANTS.md) [repo].
- The earlier save design proposed: on logout, mark the entity `Leaving` (INV-27), "enqueue its final snapshot in the tick stream (after that tick's item journal), then despawn"; write-behind "every `player_save_interval` (ADR 0006: 30–120 s, 60 s target), batched for all players in one transaction"; and "Pause / autosave / shutdown: all players" — [save_design.md §4.2](../Persistence/save_design.md) [repo].
- lightyear 0.31 despawns `SessionBased` players **during a normal frame**, both under a UDP `Stop` and when a crossbeam peer is dropped. "Player persistence in S4c must therefore enqueue its write on `Disconnected`, not wait for `FinalSave`" — [Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md), citing [lightyear_replication 0.31.0 control.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/control.rs) [repo + primary]. The code already says the players "are already gone [in `FinalSave`] (lightyear despawned them with their links in the first stopping frame): their state is queued on `Disconnected` (step S4c), or in `stop_server` before the `Stop`" — [shutdown.rs](../../crates/game_server/src/shutdown.rs) [repo].
- `commit_chunk_saves` runs in `PostUpdate` and is **not** among the systems gated off while `Stopping` (`handle_intents`, `stream_chunks`, `collect_generated`, `spawn_generation`, `unload_idle_chunks`). It is also in `FinalSave`, which repeats until its batch is queued — [game_server AGENTS.md](../../crates/game_server/AGENTS.md), [save.rs](../../crates/game_server/src/world/save.rs) [repo]. Rows recorded during the two stopping frames are therefore committed.
- Bevy 0.20.1 lifecycle: on despawn, "`Despawn` hooks are evaluated first, followed by `Discard` and then `Remove` hooks". The `Remove` observer "runs before the component is removed, so you can still access the component data" — [bevy_ecs 0.20.1 lifecycle](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/lifecycle/index.html) [primary]. The page lists Add, Insert, Discard, Remove and Despawn; no `Replace` event appears in 0.20.1.
- **Minecraft**:
  - `PlayerList.remove(player)` calls `this.save(player)` first. `saveAll()` saves every online player. `save()` writes the player file plus stats and advancements — [PlayerList.java 26.1](https://raw.githubusercontent.com/extremeheat/extracted_minecraft_data/client26.1/client/net/minecraft/server/players/PlayerList.java) [primary mirror].
  - The Java game loop lists "Autosave every 6000 ticks" (5 min at 20 Hz) — [minecraft.wiki Tick](https://minecraft.wiki/w/Tick) [primary wiki].
  - `/save-all` "Saves player data immediately" — [Commands/save](https://minecraft.wiki/w/Commands/save), via [save_design.md](../Persistence/save_design.md) [repo note of a primary].
- **Paper**: `player-auto-save.rate` (default -1: "will use ticks-per.autosave in bukkit.yml") and `player-auto-save.max-per-tick` (default -1: "a recommended value … of either 10 or 20"): "How many players should be saved at most in a single tick" — [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/) [primary]. bukkit.yml's `ticks-per.autosave` default value was not checked [unverified].
- **Luanti**:
  - A leaving player is saved by `PlayerSAO::removingFromEnvironment()` → `unlinkPlayerSessionAndSave()` = `m_env->savePlayer(m_player); m_env->removePlayer(m_player);` — [player_sao.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server/player_sao.cpp) [primary].
  - Periodic save: `AsyncRunStep` on `m_savemap_timer` reaching `server_map_save_interval` calls `m_env->saveLoadedPlayers()` — [server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp) [primary]. That function saves only if `force || player->checkModified()` or the metadata was modified — [serverenvironment.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary].
  - `server_map_save_interval` defaults to **5.3 s** — [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt), via [save_design.md](../Persistence/save_design.md) [repo note of a primary].
- **Veloren**:
  - `sys::PersistenceScheduler::every(Duration::from_secs(10))` in `Server::new` — [server/src/lib.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/lib.rs) [primary]. The persistence system calls `updater.batch_update` with skill set, inventory, pets, waypoint, active abilities and map marker for every character in presence — [sys/persistence.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/persistence.rs) [primary].
  - `add_pending_logout_update`: "Adds a character to the list of characters that have recently logged out and will be persisted in the next batch update" — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs) [primary].
  - On a failed batch: "Error during character batch update, disconnecting all clients to avoid loss of data integrity". The worker sets `disconnect_all_clients_requested` and skips persistence until everyone is disconnected — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs) [primary].
- Player-related dupes listed by the earlier notes: "Same Player Twice", "Donkey Inventory Oversight" (inventory loaded as part of a disconnecting rider's data), "Alt + F4". All are "two durable stores written at different times" or "identity/entity in transition" — [save_design.md](../Persistence/save_design.md) citing [minecraft.wiki outdated duplication methods](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods) [repo note of a primary].

### Inferences
- **Why the player row goes in the tick transaction (atomicity argument):**
  - Within one tick T, the snapshot taken in `PostUpdate` sees the world at the end of T. Committing it with T's journal rows means the database never holds "player at T" without "chunks at T". A player can never be saved standing on a block placed at T that is not saved, or embedded in a block removed at T that is not saved.
  - Separate requests sent after `CommitTick(T)` in the same tick would also be ordered after it by FIFO. But they would commit **even if `CommitTick(T)` failed**, because the halt applies to `CommitTick` only [repo AGENTS.md]. That breaks the prefix property. The fix would be to halt player requests too, which amounts to putting them in the same stream anyway.
  - With I2, a leaving player's last inventory changes and their final snapshot must also share the transaction, or the "Alt+F4" and "Donkey" classes return. ADR 0024 already puts `ItemOp`s there.
  - Cost: a player row is about 50–100 bytes, and at most `max_players` (≤ 16 today) rows per batch. Holding the writer lock longer is negligible next to the 64-checkpoint cap measured for chunks [inference from the S4b report numbers].
- **Shape:** `TickBatch { edits, checkpoints, players: Vec<PlayerSave> }` (plus `identities: Vec<NewIdentity>` for first logins). Each `PlayerSave` is an upsert `ON CONFLICT(player_id) DO UPDATE`, never `REPLACE`, the same rule as chunk rows [repo AGENTS.md]. The batch is validated first: two saves of one player in one batch is `InvalidBatch`. Keep the newest snapshot per player on the tick side so this never happens.
- **Even a later snapshot is not fully safe.** A player saved at T, with a later edit at T+k by someone else filling their saved cell, loads embedded after a crash or even after a clean restart. `try_edit` checks *present* players' boxes, not absent ones. Load-time validation (section 1) is therefore mandatory whatever the transaction placement.
- **When each save happens:**
  - **Leave:** record the snapshot in the frame where the entity goes. The best hook is an observer `On<Remove, PlayerIdentity>`: in 0.20.1, `Remove` runs before the data goes, and a despawn triggers `Remove` for every component. The observer can read `SimPos`, `MoveState` and the yaw from `PlayerInput` on the same entity [inference from the lifecycle doc; needs a headless test that the sibling components are still readable during a despawn's `Remove` of `PlayerIdentity`]. Alternative: observe lightyear's `Add<Disconnected>` on the link and query the controlled player. The codebase map warns this "races lightyear's own despawn observer (order unspecified)". The snapshot is recorded into the save resource, the same `PostUpdate` commit sends it, and the player's entry goes into the unconfirmed map (section 3).
  - **Interval:** setting `player_save_interval_ticks`, with a code ceiling. Each tick, save only the players whose phase is due (Paper's `max-per-tick` idea, here simply `PlayerId` modulo the interval) and only if their snapshot differs from the last one sent (section 4).
  - **Default interval:** the references range from 5.3 s (Luanti) through 10 s (Veloren) to 5 min (Minecraft). Our per-tick commits exist anyway, rows are tiny and `max_players` ≤ 16, so a short interval costs almost nothing. **30 s (900 ticks)** is a reasonable provisional default, with a range of about 1 s to 10 min. The trade-off is only position lost on crash, never history consistency. The earlier design's 60 s target is also defensible.
  - **Shutdown:** the stopping frame's lightyear `Stop` despawns every player, so the leave path covers them, and `FinalSave`'s existing `commit_chunk_saves` flushes any `carry`. As a belt-and-braces measure, a `FinalSave` system can snapshot any player entity still present, idempotent by `PlayerId` and deduplicated against the leave snapshots [inference].
  - **Pause in solo (ADR 0018):** no extra save is needed while the sim is paused, because nothing moves.
- **Halted journal:** with players in the tick batch, a halt also stops player saves. Options:
  - (a) Veloren's rule: disconnect everyone and refuse logins until restart.
  - (b) Keep playing, refuse edits (today's behaviour) and **refuse new logins**, which cannot be saved. Keep leavers' snapshots in memory so a rejoin within the run sees them.
  - (b) matches today's chunk rule; say so to the owner.
- **Abilities:** `MoveAbilities` is policy-derived at spawn today (`FlightPolicy`) [repo session.rs]. Persist the **state** (`flying`, from `MoveState::flying()`), not the grant, and re-derive grants from policy at load: Minecraft stores `mayfly` and `flying` separately (save_design §4.1). Otherwise a revoked `allow_flight` would survive in rows. Persist per-player grants only when D5 (commands and roles) creates them.

### Gaps
- Whether lightyear 0.31's despawn of the controlled player happens in the same frame as `Disconnected` for a UDP timeout (not only for `Stop` or a dropped crossbeam peer) was not re-read. A headless test should pin it.
- bukkit.yml's default `ticks-per.autosave` was not verified. Minecraft's own wiki "6000 ticks" is the only verified vanilla figure. A forum claim of 900 ticks stays unverified (save_design.md §1.2).

## 3. Read-your-writes: the unconfirmed map for players, rejoin during an in-flight save

### Takeaway
Mirror `ChunkSaves::unconfirmed` exactly with a map keyed by `PlayerId`. Each entry holds the latest snapshot and `Option<RequestId>`: `None` while the batch is unsent or carried, then the `CommitTick` id that carries the player's **latest** save. An entry is cleared only by the confirmation of that exact request. A connecting player whose `PlayerId` (or auth key) is in the map is restored **from memory**, with no database read, not from the stale row. Veloren instead refuses the login ("You have recently logged out, please wait a few seconds"). Serving from memory is the better UX here, and it is the same pattern every engine that splits loads from writes uses for chunks.

### Cited Findings
- `ChunkSaves.unconfirmed: BTreeMap<ChunkPos, Option<RequestId>>` holds "chunks with a journal row or a checkpoint the writer has not confirmed: `None` until the batch holding it is sent, then the `CommitTick` carrying its latest save". `on_reply` removes an entry only `if self.unconfirmed.get(&pos) == Some(&Some(reply.id))`, because "a later request may carry a newer save". A chunk is "never loaded from the database while unconfirmed (a load would read older bytes)" — [world/save.rs](../../crates/game_server/src/world/save.rs) [repo].
- "Every engine that splits loads from writes resolves read-your-writes above the storage layer, with a map of not-yet-durable data keyed by position that is consulted first and cleared only when that exact write is durable." Moonrise clears only `if (valueInMap.inProgressWrite == written)`. Pumpkin re-inserts with `or_insert` on a failed save — [Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md) [repo, citing primary sources].
- The documented bug shape: Minecraft 1.7.10's `AnvilChunkLoader` let a load in the write window read "the **previous** version from disk". The fix keeps data "visible as in flight until their write has finished" — [Hodgepodge #1018](https://github.com/GTNewHorizons/Hodgepodge/pull/1018), via [Chunk persistence S4b.md](../../reports/Chunk%20persistence%20S4b.md) [repo, citing primary].
- Veloren refuses login while `has_pending_database_action(character_id)` holds: `"You have recently logged out, please wait a few seconds and try again"`. During a global persistence failure it sends `"The server is currently recovering from an error, please wait a few seconds and try again"` — [character_screen.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/msg/character_screen.rs) [primary]. `add_pending_logout_update` ignores a new update while a delete is pending for the character — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs) [primary].
- The earlier save design recommended that a reconnect of the same `PlayerId` **wait** until the leave snapshot commits (Veloren). It cited the MU Online dupe where the "server saves the account data after a connection closes" — [save_design.md §4.2](../Persistence/save_design.md) [repo]. The codebase map instead recommended a "write-back cache so a player who reconnects before the save of its disconnect is committed gets the in-memory latest record (the 'double load' dupe class of ADR 0024)" — [codebase_map.md](../Persistence/codebase_map.md) [repo]. The two earlier notes disagree. This note sides with the cache, for the reasons below.
- SQLite WAL: a reader's snapshot is fixed at the start of its read transaction — [sqlite.org/wal.html](https://www.sqlite.org/wal.html), via the S4b report [repo, citing primary]. A load started after the tick drained a confirmation therefore sees that commit.

### Inferences
- **Map:** `PlayerSaves.unconfirmed: BTreeMap<PlayerId, (PlayerSnapshot, Option<RequestId>)>`, plus `PlayerSaves.identities: BTreeMap<AuthKey, PlayerId>` for the run. A `BTreeMap` keeps iteration deterministic, as the server code does elsewhere.
  - Insert or overwrite on every snapshot recorded (interval or leave).
  - Set `Some(id)` when the batch is sent.
  - Clear on `TickCommitted` of exactly that id. Because the writer is FIFO, every earlier request is then confirmed too.
  - Entries stay forever after a halt (never confirmed), which is correct: the memory copy is the only truth.
- **Connect lookup order** (the same discipline as chunk acquire):
  1. online already → duplicate-login policy;
  2. in `unconfirmed` → restore from the snapshot, no database read;
  3. a load in flight for this identity → wait for it;
  4. otherwise start a reader load.
  
  The map must be checked **again** when a load answers. If the identity entered the map meanwhile (impossible while it is not online, but cheap to assert), the memory copy wins and the answer is dropped.
- **Why serve from memory rather than refuse (Veloren):**
  - In solo, the host relaunching quickly is common, and a refusal is a bad experience.
  - Correctness is equal: the memory snapshot is exactly what will commit.
  - It also covers the `carry` case (queue full, batch not even sent), which a writer-lane FIFO load would overtake.
  - Prerequisite: at most one live entity per `PlayerId`. Enforce it before restoring.
- **Items (I2) caveat:** for inventories the memory-snapshot approach must restore **the same ECS state the journal will commit**. That holds if every item change is an `ItemOp` journaled in the tick (INV-23) and the in-memory inventory of a leaver is kept with the snapshot. INV-27 still applies: no item op on a leaving entity.
- **Reconnection while the save fails:** if the carrying commit fails, the journal halts and the entry stays `Some(failed_id)` forever. A rejoin is served from memory, and section 2's halt policy then decides whether logins are accepted at all.
- **Map size:** entries disappear on confirmation, about one tick of writer latency, so the map holds at most the players who left in the last few ticks plus every player while halted. The bound is the number of distinct identities seen in a run. Optionally cap it and refuse logins past the cap.

### Gaps
- No public source was found for an engine that serves a rejoining *player* (not a chunk) from an in-flight save cache. The recommendation is an inference from the chunk precedent.
- MU Online's dupe is cited only through the earlier note's secondary sourcing. It was not re-checked.

## 4. Dirty tracking: which players to save, Bevy 0.20 change detection, quantisation

### Takeaway
Do not use `Changed<SimPos>` as the dirtiness signal. Bevy flags any mutable dereference as a change ("Bevy does not compare components to their previous values"), and the fixed-step simulation writes positions every step. Keep a `last_sent: PlayerSnapshot` per online player and save at its interval phase only if `snapshot != last_sent`. The values are already integers, so equality is exact and no float quantisation is needed. Optional thresholds such as "moved at least 1/16 block" only reduce writes that are already negligible.

### Cited Findings
- bevy_ecs **0.20.1** `Changed<T>`: "simply mutably dereferencing a component is considered a change", and "Bevy does not compare components to their previous values". "This includes changes that happened before the first time this Query was run". `Changed<T>` still iterates every matching entity, so it is not a cheap pre-filter. "To retain all results without filtering but still check whether they were changed after the system last ran, use `Ref<T>`" — [docs.rs Changed](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/query/struct.Changed.html) [primary].
- bevy_ecs 0.20.1 `DetectChangesMut` provides `set_if_neq` ("Overwrites this smart pointer with the given value, if and only if `*self != value`"), `replace_if_neq`, `clone_from_if_neq` and `bypass_change_detection` — [docs.rs DetectChangesMut](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/change_detection/trait.DetectChangesMut.html) [primary].
- Positions are `SimPos(SubBlockPos)`, `i32` in 1/4096 of a block (ADR 0007, INV-05). `MoveState { on_ground, coyote_ticks, jump_buffer_ticks, prev_buttons }`, with `flying()` read from `prev_buttons & MoveInput::FLY`. `MoveAbilities { fly, max_fly_speed }`. The look exists on the server only as `MoveInput::yaw: u16` inside `PlayerInput` (the last input); pitch is client-side — [game_sim physics](../../crates/game_sim/src/physics/player.rs), [codebase_map.md §1.4](../Persistence/codebase_map.md) [repo].
- Luanti saves only modified players (`force || player->checkModified() || …`) — [serverenvironment.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary].

### Inferences
- **Snapshot:** `PlayerSnapshot { pos: SubBlockPos, yaw: u16, flying: bool }`, plus a `data_version` column in the row. Derive `PartialEq`. Compare it to `last_sent` at the player's phase tick. With at most 16 players, the comparison costs nothing, so a `Changed` pre-filter is unnecessary. If one is wanted later, have the sim write positions with `set_if_neq`. That touches `game_sim` and prediction, so it is not worth it for S4c.
- **Velocity and coyote/jump buffers:** do not persist them. On load, set `SimVel = 0` and `MoveState::default()` except the flying bit, so a flyer does not fall on login (codebase_map §1.4).
- **Restoring the yaw** needs the client to accept a server-set heading, a protocol change under INV-06. Persist it now, since it is cheap, and restore it once a message exists. Until then the client starts at its own default heading.
- **Spreading writes:** with an interval of `I` ticks, save player `p` on ticks where `(tick + hash(p)) % I == 0`. The tick counter restarts at 0 each run, which is harmless for phasing. This keeps per-tick player rows near `max_players / I` and avoids Minecraft-style autosave spikes (Paper's `max-per-tick`).

### Gaps
- That the simulation's movement system mutably dereferences `SimPos` every fixed step was inferred from the shape of the code, not traced line by line.

## 5. Crash behaviour and durability; how the project already tests kills

### Takeaway
With player rows in the tick transaction:
- A **process** crash loses at most the player movement since that player's last saved snapshot (≤ the interval), and never desynchronises players from chunks: the database stays one whole-tick prefix of the history.
- A **power cut** under `synchronous=NORMAL` may additionally roll back the last commits, but still leaves a consistent prefix.
- Under `FULL`, every commit is durable.

The existing `tests/kill.rs` re-exec harness and the failpoints feature extend naturally: add player rows to the seeded workload, and require that players and chunks equal the model at the **same** N.

### Cited Findings
- SQLite: "WAL mode is always consistent with synchronous=NORMAL, but WAL mode does lose durability. A transaction committed in WAL mode with synchronous=NORMAL might roll back following a power loss or system crash. Transactions are durable across application crashes regardless of the synchronous setting or journal mode." FULL "is atomic, consistent, isolated, and durable (ACID) in WAL mode" — [sqlite.org PRAGMA synchronous](https://www.sqlite.org/pragma.html#pragma_synchronous) [primary].
- Our `Durability::Normal` doc says a power cut "may lose the commits since the last checkpoint (at most about `checkpoint_interval`), never leaving a partial one". `Durability::Full` makes "every commit … flushed to the disk". The passive checkpoint runs every 10 s by default (`db_checkpoint_interval_secs`), and `db_full_sync` selects FULL — [settings.rs](../../crates/game_persistence/src/settings.rs), [game_server AGENTS.md](../../crates/game_server/AGENTS.md) [repo]. SQLite's own page does not bound the loss by the checkpoint interval. Our doc's "at most about `checkpoint_interval`" is an inference that sqlite.org does not state, so treat it as [unverified].
- Kill harness, step S4b-9a, `crates/game_persistence/tests/kill.rs`:
  - The test binary re-executes itself as the ignored test `kill_child`, which reads its seed on stdin (no environment variable, so INV-22 is untouched).
  - It prints `sent N` and `acked N`.
  - The parent calls `Child::kill` (`TerminateProcess` / `SIGKILL`) after a seeded number of acks, then checks that `integrity_check` is ok, that every chunk loads, and that the database equals the model after N whole ticks with `acked <= N <= sent`.
  - It runs 20 seeds by default and 300 behind `--run-ignored only kills_at_many` — [kill.rs](../../crates/game_persistence/tests/kill.rs) [repo].
- Failpoints, step S4b-9b, uncommitted in the working tree: `failpoints::point(name)` calls a test-installed hook at `tick.edits_written`, `tick.before_commit` and `tick.committed`. It compiles to an empty inline function without the `failpoints` feature, and "nothing in the crate panics or exits here (INV-03)" — [failpoints.rs](../../crates/game_persistence/src/failpoints.rs) [repo].
- A lifecycle proptest against a fake writer (full queue, carried batches, failures with the journal halt, unloads, reloads with the real `restore`) exists in `src/world/tests/lifecycle.rs` (S4b-6c) — [ROADMAP.md](../../docs/ROADMAP.md), [game_server AGENTS.md](../../crates/game_server/AGENTS.md) [repo].
- The earlier design's kill-test oracle included "no player both logged-out-saved and with a later in-memory state" — [save_design.md §6](../Persistence/save_design.md) [repo].
- A server-thread panic in the integrated server skips the epilogue ("must not be wrapped in `catch_unwind`"). With unwinding, a *client* panic still drops `IntegratedServer`, which joins and saves. On Windows logoff or shutdown, `game.exe` gets no event and no save — [Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md) [repo].

### Inferences
- **What each event loses:**

  | Event | Chunks | Players |
  |---|---|---|
  | Process kill, panic of the server thread, or Windows logoff on `game.exe` | nothing committed | movement since each player's last sent snapshot (≤ interval) plus whatever was unsent or carried |
  | Power cut under NORMAL | plus the last commits, same prefix | same as chunks |
  | Clean stop | — | nothing, as long as the leave snapshots are queued before the deadline; the journal tail goes first |

- **Extensions to `kill.rs`:**
  - Add 2–4 model players whose positions change each tick and are saved at seeded phases, with a "leave" at seeded ticks.
  - Oracle: every saved player row equals the model's last saved snapshot **as of the same N** as the chunks.
  - A failpoint test at `tick.edits_written`, killing between the chunk rows and the player rows, must show neither (rollback). This is the test that would fail if players were a separate request [inference].

### Gaps
- No measurement exists of power-cut behaviour on Windows NTFS with NORMAL. It cannot be tested in CI (ADR 0024 lists it as open).

## 6. Integrated server: the host leaving is the shutdown

### Takeaway
In solo, closing the window ends the client app, the crossbeam link fails, and `IntegratedServer::stop` raises the stop flag and joins the server thread, which runs `game_server::run`'s epilogue. The host's player row must already be in the batch that `FinalSave` flushes. The leave path covers it only if the host's entity is despawned in a frame that still runs `commit_chunk_saves`, which holds for both the link failure and the stopping frames. Add a `FinalSave` snapshot of any surviving player entity as a guard, and test that the host's row is on disk after `IntegratedServer::stop`. The host's identity must be an ordinary `players` row (`auth_kind = 'local_host'`), never "netcode id 1".

### Cited Findings
- `IntegratedServer::stop` "already raises the stop flag, joins the thread and then closes the writer, so the ordering is correct by construction". When the game window closes, bevy_winit clears the client World inside `client.run()`, "the server's crossbeam link then fails, and `run_server` calls the same `game_server::run`". "A relaunch in that window fails at `world.lock`" — [Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md) [repo].
- Solo uses `LOCAL_CLIENT_ID = 1` ("The host picks ids (LAN players will get others)"), and `FlightPolicy.host = Some(PeerId::Netcode(LOCAL_CLIENT_ID))` — [integrated.rs](../../crates/game/src/integrated.rs) [repo]. ADR 0018's open point: before LAN opens, identify the host "by the server-side entity of its in-memory link, or require host-issued connect tokens … so a LAN player cannot claim id 1" — [ADR 0018](../../docs/adr/0018-integrated-server-solo-and-lan.md) [repo].
- Minecraft moved from a special `Player` tag in `level.dat` to `singleplayer_uuid` pointing at an ordinary player file. Bedrock stores the host as `~local_player` in the world database. The recommendation was "the host is an ordinary `player` row" — [save_design.md §4.3](../Persistence/save_design.md), citing [minecraft.wiki level format](https://minecraft.wiki/w/Java_Edition_level_format) [repo note of a primary].
- `shutdown_save_timeout_ms` defaults to 4,000 ms, under Windows' 5 s console-close limit, and the journal tail is queued first — [shutdown.rs](../../crates/game_server/src/shutdown.rs) [repo].

### Inferences
- **Host identity:** `auth_kind = 'local_host'` with a constant subject now. Later, a per-profile id created once in the user data folder and passed in process, never over the network (save_design §4.3). The world may also record `host_player_id` in `world_meta` (a new `MetaKey` variant, appended).
- **Order at solo exit:** the window closes → the link fails → the player despawns in a server frame (leave snapshot recorded, sent in `PostUpdate`) → the stop flag → two stopping frames → `FinalSave` (any carry, then the guard snapshot) → `Flush` barrier → drain → close. If the link failure is only noticed after `Stopping`, lightyear's `Stop` despawns the host in stopping frame 1, and `commit_chunk_saves` still runs there.
- Because the host's leave and the server's shutdown coincide, the integrated test is the cheapest end-to-end proof that the leave path works under the deadline.

### Gaps
- No test today asserts which frame despawns the host's player when the crossbeam peer drops versus at `Stop`. The S4b report names the two-frame disconnect as needing a headless test.

## 7. Test plan (headless, proptest, end-to-end, kill)

### Takeaway
Reuse the four S4b layers. Each test below fails on a specific wrong design, which is the project's "failed before" rule.

### Cited Findings
- Existing layers and their files:
  - headless lifecycle tests with a fake writer whose confirmations are released one by one ("the Hodgepodge technique of pausing IO mid-write");
  - a proptest model;
  - in-memory client and server tests in `tests/connection.rs`: `disconnect_despawns_the_player`, `edits_survive_restarts_in_the_spawn_area_and_beyond` (three sessions on one file), `an_edited_chunk_left_behind_unloads_and_comes_back_edited`;
  - process kill tests.

  Sources: [Chunk persistence S4b.md](../../reports/Chunk%20persistence%20S4b.md), [connection.rs](../../crates/game_server/tests/connection.rs), [game_server AGENTS.md](../../crates/game_server/AGENTS.md) [repo].
- Persistence tests use real files in a `TempDir` with `block_on` on a current-thread runtime, "never `#[sqlx::test]`" — [game_persistence AGENTS.md](../../crates/game_persistence/AGENTS.md) [repo].
- The earlier S4c test list: connect, move, disconnect, reconnect ⇒ same position; restart ⇒ same; reconnect while the disconnect save is in flight ⇒ latest position; two dev clients ⇒ two rows; quota follows the player; slow DB ⇒ spawn waits and the tick goes on; a saved position inside a now-solid block ⇒ safe spawn — [codebase_map.md S4c](../Persistence/codebase_map.md) [repo].

### Inferences
- **`game_persistence` unit tests (TempDir):**
  - The migration goes down and up.
  - A `CommitTick` with players commits rows and chunks together.
  - A failure injected after the chunk rows rolls back the player rows.
  - Two saves of one player in a batch are `InvalidBatch`.
  - An identity insert conflicts on `UNIQUE(auth_kind, auth_subject)`.
  - A player load reads identity and row in one snapshot (gate a commit between the two statements, like chunk test B).
  - A corrupt row (out of world, unknown `data_version`) is `Corrupt`.
- **Headless `game_server` tests (fake writer, gated confirmations):**
  1. A rejoin before the leave-save's confirmation restores the in-memory snapshot. With a database row holding an older position, this fails without the unconfirmed map.
  2. Two snapshots in flight, confirmed out of order (request ids): the older confirmation does not clear the newer entry.
  3. A leave while the queue is full (carry): a rejoin restores from memory, and the row commits once the queue drains.
  4. A disconnect during `LoadingPlayer`: the late answer is dropped and no entity is spawned.
  5. A load timeout disconnects with a reason and never spawns at `SpawnPoint` (assert the row is unchanged after a later restart).
  6. A transient load error is retried, and a `Corrupt` one refuses the login.
  7. The spawn waits for the chunks of the saved box while ticks keep running (tick count advances, no entity).
  8. A saved position inside a solid block is nudged up, or falls back to spawn, and is logged.
  9. Interval saves happen only for changed players and are spread by phase: a still player writes nothing; a moving one writes once per interval.
  10. While halted, logins are refused (or the chosen policy) and leavers stay in memory.
  11. While `Stopping`, every connected player's row is in a batch sent before the barrier.
  12. A `Remove`-observer test that `SimPos` is readable while lightyear despawns the player.
- **Proptest:** generate sequences of `Connect(p)`, `Move(p, Δ)`, `Edit`, `Leave(p)`, `Confirm(k)`, `FailCommit`, `QueueFull`, `Tick` and `CrashAndReload`, run against the fake writer plus the real row encoding. Invariants:
  - an online player's state equals the model;
  - after `CrashAndReload`, every player row and every chunk equals the model at the same committed tick N;
  - a connect never restores a state older than the player's last leave snapshot within the same run;
  - at most one entity per `PlayerId`.
- **End to end** (`tests/connection.rs` harness, real `WorldDb` on a TempDir):
  - Connect, fly to a position, disconnect, reconnect: same position and flying state.
  - Restart the server between sessions: same.
  - Reconnect within one tick of leaving: same, served from memory.
  - Two client ids give two rows.
  - Integrated: `IntegratedServer::stop`, reopen, the host's row is present.
- **Kill tests** (`game_persistence/tests/kill.rs`, extended): seeded player rows in the workload; the oracle compares players and chunks at the same N; a failpoint kill at `tick.edits_written` and at `tick.before_commit` proves atomicity. Keep 20 seeds in CI and many more behind `--run-ignored`.

### Gaps
- Whether the `tests/connection.rs` harness can host two sequential server apps on one database file with a client reconnecting is assumed from `edits_survive_restarts_in_the_spawn_area_and_beyond` (three sessions on one file). Its exact mechanics were not read.
- Not covered by any source: how to test the Windows logoff case for `game.exe`. The S4b report states that it gets no save at all, so only the journal and the interval bound the loss.
