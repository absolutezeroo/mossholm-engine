---
name: persistence-change
description: Describes step by step any change to the MMO's persistence on SQLite (one world.sqlite per world, sqlx 0.9, a single writer thread), including new reversible migrations (never modify a committed migration), requests to the writer thread and how the tick reaches it without blocking, the block id table, the ordered per-tick journal of ADR 0024 for chunk edits and item operations (BEGIN IMMEDIATE, expectation checks, item_events audit, no dupes), write-behind of positions, chunk checkpoints, shutdown flushing, and the tests to write. Use when touching crates/game_persistence, the SQL schema, a table, a query, a world_meta key, chunk or player saving or loading, the inventory in the database, a trade, or when investigating item duplication, loss, or a world that does not reopen.
---

# Changing persistence

References: ADR 0006 (SQLite, one file per world) and its amendments of 2026-12-08 and 2026-12-10, **ADR 0024** (ECS authoritative, one ordered journal committed per tick by a single writer, chunk edits journaled), ADR 0009 (the world's block id table), `reports/Persistence.md` (plan S4a to S4c, then items I0 to I3). Local rules: `crates/game_persistence/AGENTS.md`. Invariants: INV-03, INV-08, INV-09, INV-12, INV-16, INV-23 to INV-27 (`docs/INVARIANTS.md`).

## 0. The model in five lines

- One SQLite file per world: `<worlds_dir>/<world_name>/world.sqlite`, next to `world.ron` (written once, never mutable state) and `world.lock`. Everything durable lives in it (one store: no dupes between stores saved at different times).
- One **writer thread** (`world-db`, `game_persistence::WorldDb`) owns the database: one write connection (`BEGIN IMMEDIATE`, also used for start-up reads) and reader tasks that each own a read-only connection for chunk and player loads (`ChunkLoads`, `PlayerLoads`: one queue of their own, the reader lane), on a current-thread tokio runtime. It serves requests one at a time, in order; loads run beside it.
- The tick reaches it only through `DbClient` (resource `game_server::WorldDatabase`): `try_send` on a bounded queue, replies drained with `try_recv` once per tick. Never `block_on`, never a `*_blocking` call in a system (INV-09).
- The ECS is authoritative while running (ADR 0024). The database is a **consistent prefix** of the game's history: what a tick changed is committed together, in order, or not at all. The ECS is **not** updated "after commit".
- Shutdown: the app returns first, then `WorldCloser::close` (queued requests served, WAL checkpointed, writer joined, then the lock released).

## 1. Classify the data

| Data | When it is written | How |
|---|---|---|
| Block edits (every one, ADR 0024 amendment) | the tick that made them | `chunk_edits` rows in the tick's transaction *(S4b)* |
| Item or currency operation (move, split, craft, pick up, trade, tool broken) | the tick that made it | `ItemOp` journaled by the single item system, same transaction as that tick's chunk edits, `item_events` row *(I2)* |
| Chunk contents | checkpoint: on unload, on a timer, at shutdown; every chunk once sent to a player is saved (ADR 0006 amendment of 2026-12-10) | compressed blob replacing the journal rows it covers, same transaction *(S4b)* |
| Position, look, durability, stats | write-behind: every 30 to 120 s, on disconnect | snapshot in the ordered stream *(S4c)* |
| World ids and state (`block_names`, `world_meta`) | at start-up, before anything uses them | blocking calls before the app runs |
| NPCs, mobs, regenerable state | never | regenerated |

Items are never stored in chunk blobs (INV-26): an item on the ground is a row. Item types are stored by name, never by numeric id (INV-16).

## 2. Adding a migration

1. `crates/game_persistence/migrations/<YYYYMMDDHHMMSS>_<verb_object>.up.sql` and `.down.sql` (`sqlx migrate add -r <name>` creates both; by hand, use a timestamp later than every existing one). `build.rs` makes Cargo rebuild the crate when the folder changes.
2. **Never modify a committed migration**, not even a comment: its checksum is stored in every world, and a changed file refuses to open them (`VersionMismatch`). The `protect-files` hook blocks it; other agents follow the same rule.
3. `STRICT` tables, `NOT NULL` everywhere, `CHECK` constraints, foreign keys (on for every connection). Integer keys as `INTEGER PRIMARY KEY` (rowid alias). No `WITHOUT ROWID` for tables with blobs.
4. The `down` exactly undoes the `up`; `the_migrations_go_down_and_up_again` (`src/database/tests.rs`) runs every migration down and up: extend its table list.
5. A destructive change (drop, rename, retype) in two migrations: add and copy first, drop in a later one. A migration runs at world open, inside a transaction; a world from a newer build is refused (`OpenError::NewerSchema`), never "fixed". A backup before a world is written is `WorldProbe::back_up` (`VACUUM INTO` on a read-only connection, verified, ADR 0037).
6. Mutable world state goes in a table or a `world_meta` key, **never** in `world.ron`. A new `world_meta` key is a new `MetaKey` variant whose `as_str` never changes once shipped.

## 3. Adding a request

1. A variant of `Request` (`src/request.rs`) and, if it answers something new, of `Outcome` (+ its `name`). Plain data: no closure, no `Entity`, no Bevy type; identifiers are our newtypes (INV-10).
2. Serve it in `Database::handle` (`src/database.rs`): start-up reads and writes on `self.writer` (writes in `self.writer.begin_with("BEGIN IMMEDIATE")`); chunk and player loads only through `src/writer/load.rs`'s readers (a new kind of load is a `LoadRequest` variant, read in one read transaction), never a new read pool, committed, or rolled back **explicitly** on error (`rollback(tx)`: a dropped transaction only queues it).
3. Queries: `sqlx::query` / `query_as::<_, (..)>` / `query_scalar::<_, T>` with `&'static str` SQL and bound parameters (`?1`, `?2`); never `format!` SQL, never `AssertSqlSafe`. A value read back is untrusted: convert with `try_from` and return `DbError::Corrupt` (no `unwrap`, no `as`, INV-03).
4. A write that expects a state says so in SQL and checks `rows_affected` (see `append_block_names`: insert only at the next free id, else `DbError::NotAppended`). A failed expectation is a divergence: an error, never a silent repair.
5. Tick side: `world_database.0.try_send(request)` in a system; on `SendError::Full` the writer is behind: refuse the action or keep it for the next tick, never wait and never drop a journal entry silently. Match the `Reply` by its `RequestId` when draining (`world/database.rs` `drain_replies` logs failures until a system of its own reads them).
6. Start-up only: the typed `*_blocking` helpers (`block_names_blocking`, ...), before any `try_send` (they refuse with `DbError::Busy` otherwise).

## 4. The per-tick journal (ADR 0024; S4b and I2)

- Every tick, the systems that change durable state append to the tick's journal in game order: chunk edits (all of them), item operations, checkpoints and snapshots. Sent as **one** request; the writer commits it in **one** `BEGIN IMMEDIATE` transaction, one savepoint per operation, then replies. Ticks are committed in order; a writer behind may group several ticks, keeping their order.
- Each item statement re-checks what the operation expects (`WHERE item_id = ?1 AND location = ?2 AND quantity = ?3`, then `rows_affected == 1`) and appends an `item_events` row. A failed expectation stops item operations and is logged: the ECS and the database diverged, a bug.
- Journals are ordered by an autoincrement, never by the tick (it restarts at 0 on every start).
- A chunk unloads only once nothing of it is unconfirmed: `ChunkSaves::is_unconfirmed` covers its journal rows and its checkpoints, from the moment they are recorded (a batch a full queue refused included) until the writer confirms the request that carries the last of them (the writer is FIFO); an explored chunk also waits for its first save (`needs_first_save`), and a modified one for a checkpoint (`is_on_disk`; never after a halt). A chunk is never reloaded while it is unconfirmed: an older row would bring mined blocks back. Checkpoints beyond the due ones (first edit, `chunk_checkpoint_edits`) come from the scheduler (`world/save/schedule.rs`), within `chunk_checkpoints_per_tick`.
- Item ids: hi/lo blocks reserved by a committed transaction, never reused after a crash (INV-25). An entity that is despawning or disconnecting accepts no item operation (INV-27).

## 5. Durability and settings

- `synchronous=NORMAL` by default (`db_full_sync` for `FULL`): a crash of the process loses nothing committed; a power cut may lose the commits since the last checkpoint (a passive one every `db_checkpoint_interval_secs`), always a consistent prefix. Never `synchronous=OFF`, never `locking_mode=EXCLUSIVE`, never a memory map.
- Every tunable is a `db_*` field of `server.ron` (`ServerConfig::database_settings`, ADR 0020, INV-22) with its default in `game_persistence::settings`; a new one goes in `DbSettings`, the layer, `validate`, the template and `Display`, then `cargo xtask config-template`.
- Never copy, move or delete `world.sqlite`, `-wal` or `-shm` while a world is open; backups are `VACUUM INTO` from a read connection (`WorldProbe::back_up`).

## 6. Tests (mandatory)

- Real files in a temporary folder per test (`TempDir` and the other shared helpers of `src/test_support.rs`: `block_on` on a current-thread runtime, `open`, `commit`, `execute`...; `game_server` has its own `src/test_support.rs` with `TempDir` and `WriteLock`, a write lock held from outside the writer), no `DATABASE_URL`, no `#[sqlx::test]`.
- For a schema change: migrations down and up; reopening an existing file keeps its rows.
- For a request: nominal case, every refusal (bad state, missing row, reused id), atomicity (a failing row leaves nothing of the request written), the round trip through the writer thread (`writer/tests.rs`) and the tick side (`a_full_queue_refuses_without_waiting`).
- For a world-level change: open, close (`WorldCloser::close`), reopen, compare (`game_server/src/world/database/tests.rs`).
- For a change of what a tick commits (`TickBatch`, the commit's statements): extend the kill tests (`game_persistence/tests/kill.rs`): the test binary re-runs itself as a child (parameters on stdin, never an environment variable: INV-22) that commits a seeded workload and prints `sent N` / `acked N`; the parent kills it, reopens, and requires `integrity_check` ok, every chunk loadable and the database equal to the model after `N` ticks with `acked <= N <= sent`. Make the workload produce the new shape, and check the oracle still fails when the child lies (acks before the commit).
- Items (I2): conservation proptest over random operation sequences, ECS-versus-database differential after each tick, kill-the-process tests at every step of a commit, the five dupe scenarios of ADR 0024.

```sh
cargo nextest run -p game_persistence
cargo nextest run -p game_server world::database
cargo nextest run -p game integrated::
```

## Pitfalls

- Editing a committed migration "because it is only in dev": every existing world then refuses to open.
- A blocking call in a system (`call_blocking`, `recv_blocking`, `block_on`): the whole server stops with the disk.
- Saving two stores at different times (a chunk blob without the item it granted, or the reverse): the main dupe class. One stream, one writer, one transaction per tick.
- Updating the database from anywhere but the writer thread, or opening a second connection that writes.
- Renumbering blocks: ids come from the world's table (`assign_block_ids`), never from the content's order; a removed block keeps its id as a placeholder.
- Joining the writer or releasing `world.lock` before the app has returned; releasing the lock before the writer is joined.
- Logging a password, a token or a seed at `info`.
