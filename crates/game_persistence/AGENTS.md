# game_persistence: local rules

The world's database: one SQLite file per world (`<world folder>/world.sqlite`, ADR 0006), written
in the order of the game's history by one writer (ADR 0024). A mistake here corrupts worlds,
duplicates or loses items, permanently. No Bevy (the server wraps `DbClient` in a resource). This
file holds the crate's **rules**. How each module works, and the tests that pin it, is in its `//!`
doc and in [`DESIGN.md`](DESIGN.md): read the section you change first (it is not loaded
automatically), and update it in the same commit when the behaviour changes.

Procedure: skill `persistence-change`. Benches: `cargo bench -p game_persistence --bench
chunk_loads` and `--bench chunk_commits`.

## The writer thread and the tick (INV-09)

- Only the `world-db` thread (`WorldDb::open`) touches the database. Tick side: `DbClient`
  `try_send` on a bounded queue; a full queue is `SendError::Full` with the request given back,
  never a wait. Replies are drained with `try_recv` once per tick.
- The `*_blocking` calls are for start-up only, before the app runs. `WriterThread::shutdown`
  runs only after the app has returned, never in a system. A chunk load is awaited by the
  server's acquire task on its pool, never in a system; `PlayerLoads::try_load` never waits.
  `peek_meta` and `WorldProbe` block: never in a system, refused inside an async runtime.
- A reader never decodes (zstd belongs to the caller's task pool) and never holds a transaction
  across loads (it would starve WAL checkpoints). Never query through a pool there.

## Connections and queries

- One writer connection; every write is a `BEGIN IMMEDIATE` transaction, rolled back
  **explicitly** on error (a dropped transaction only queues its rollback). Never
  `locking_mode = EXCLUSIVE` (it locks out the readers), never a file copy of a live database:
  backups are `VACUUM INTO` through a `WorldProbe`.
- `quick_check` failing is `OpenError::Corrupt`, never a repair. A database with a migration this
  build does not know is `OpenError::NewerSchema`, never touched. `peek_meta`, `WorldProbe` and
  `set_meta_before_open` never create the file and run no migration.
- Runtime `sqlx::query` / `query_as` / `query_scalar` with `&'static str` SQL and bound parameters
  (`?1`, a path included); never SQL built by `format!`, and `AssertSqlSafe` is forbidden. When
  `query!` arrives, commit the `.sqlx/` cache and keep `SQLX_OFFLINE=true` builds working.
- A write that expects a state checks it in SQL and fails if `rows_affected` differs. Upserts use
  `ON CONFLICT DO UPDATE`, never `REPLACE`.
- Values read from the database are untrusted: blob reads are length-bounded in SQL before the
  blob is fetched; a bad value is `DbError::Corrupt` (`DbError::corrupt(table, detail)`); decoders
  are `pub(crate)` and at least as strict as their column's `CHECK`s. Typed errors (`OpenError`,
  `DbError`, `SendError`); no `unwrap`/`expect`/`panic!` outside tests (INV-03).
- Reads that must agree (a chunk's blob and journal rows; a player's identity, state and grants)
  happen in **one** read transaction.

## Migrations and stored formats (INV-12)

- Reversible: `<YYYYMMDDHHMMSS>_<name>.up.sql` and `.down.sql`; every migration's `down` is tested.
  `STRICT` tables, `NOT NULL`, `CHECK`s and keys in the schema, not only in code.
- A committed migration is never modified, not even a comment (its checksum is stored in every
  world): add a new one.
- Stored numbers and names are append-only: chunk codec numbers are never renumbered (2 is reserved
  for a dictionary); `MetaKey::as_str` never changes once shipped; `IdentityProvider` values are
  appended by migration only. A new chunk `format` or `codec` value ships with a migration (even an
  empty one), so an older build refuses the file at open.

## Tick commits and the journal (INV-28, INV-29)

- Chunk, sky, surface, timed-cell, player and permission rows are written only through
  `Request::CommitTick(TickBatch)` (and, before the app runs, `Request::Rewrite`, ADR 0037, and `Request::Rename` for the names
  that packs gave up, ADR 0023: a new column that holds a name of a pack gets its line there): one
  transaction per tick, the batch checked first
  (`DbError::InvalidBatch`). Any failure rolls the whole tick back; one of the disk or of a lock is
  tried again, the same batch, for `commit_retry` (never after a failed sync); any other, or one
  that lasted, **halts the journal** (`DbError::JournalHalted` for every later `CommitTick`): the
  server must stop editing the world. Never a silent overwrite or repair: a stale session is `StaleSession`, a missing grant
  row `NotGranted`, both halting.
- The world's clock (`world_clock`, ADR 0052) is written by `TickBatch::clock` alone, in the
  transaction of the times that count from it, and never goes back (`ClockBack`, halting). An
  unreadable one is `Corrupt`, never 0: every stored time would be in the future. What is counted
  from it (`day_anchor`, ADR 0080; `weather`, ADR 0081) goes in the same transaction, through `TickBatch::meta`, which
  takes those keys, `players_harm_players` (ADR 0101) and `danger` (ADR 0108) alone.
- Chunk keys only through `ChunkKey` (the main realm's layout never changes, ADR 0109), chunk bytes only through `ChunkBlob` (`from_payload` keeps
  the wire's bytes: no second compression). A row that cannot be read is quarantined by the
  caller, never regenerated over; journal rows that do not fit are `Corrupt`, never "absent". A
  corrupt player load refuses the login, never spawns afresh. A damaged sky or timed-cell row
  never quarantines its chunk.
- `PlayerId`s are never reused (`AUTOINCREMENT`) nor deleted by the code. A player row holds the
  modes only, never a grant nor anything transferable. Identities come from the link, never from a
  message; a `lan_device` identity is stored as a hash, never the id. Never log an identity's
  subject (only its provider); `IdentityKey`'s `Debug` must stay safe.
- A new step of a commit that a crash could split gets its own kill point (`src/failpoints.rs`)
  and a case in `tests/kill.rs`; never a `panic!` or an exit in the crate for it (INV-03).

## Items (ADR 0024, INV-08, INV-23 to INV-27)

- Every item operation is an `ItemOp` journaled by the single item system and committed with the
  tick's chunk edits in one `BEGIN IMMEDIATE` transaction by this writer. Those of a realm that
  ends are this writer's own (`database/endings.rs`), once the server has it closed. Each statement
  re-checks its expected state (`rows_affected == 1`) and appends to `item_events`; a failed
  expectation stops item operations (divergence), never a silent repair. Items are stored by type
  name, never in chunk blobs.
- A stack's `item_events` deltas add up to what it holds; an id comes from a block reserved by a
  committed transaction and is given once.

## Tests

- Real files in a temporary folder per test, async code run with `block_on` on a current-thread
  runtime; never `#[sqlx::test]` with a `DATABASE_URL`. Shared helpers live in
  `src/test_support.rs`: add one there rather than a copy in a test module. The `failpoints`
  and `test-support` features come only through dev-dependencies, never in a shipped build;
  only a kill test's child installs a kill-point hook (`src/kill_harness.rs`).
- A new migration adds its checksum, and its table's first rows, to
  `src/database/upgrade_tests.rs`.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Writer thread, queues, connections, opening | `src/writer.rs`, `src/database.rs` | Writer and connections |
| Migrations, requests, `world_meta`, errors | `migrations/`, `src/request.rs`, `src/error.rs`, `src/peek.rs` | Schema, requests and errors |
| Chunk rows, sky, surface, timed cells, tick commit, kill points | `src/chunk.rs`, `src/chunk/`, `src/database/chunks.rs`, `src/database/tick.rs`, `src/batch.rs`, `src/failpoints.rs`, `tests/kill.rs`, `tests/kill/` | Chunks |
| Chunk and player loads | `src/writer/load.rs`, `src/writer/load/` | Chunks; Players and permissions |
| Realms: their rows, how they end, what was brought there (ADR 0109) | `src/realm.rs`, `src/realm/ends.rs`, `src/database/realms.rs`, `endings.rs`, `shares.rs` | Chunks, "Realms" |
| Items: operations, ledger, id blocks | `src/item.rs`, `src/item/`, `src/database/items.rs` | Items |
| Players, identities, roles, grants | `src/player.rs`, `src/permission.rs`, `src/database/players.rs`, `src/database/permissions.rs` | Players and permissions |
| Probe, backups, content-removal rewrites, renames | `src/probe.rs`, `src/probe/backup.rs`, `src/database/rewrite.rs`, `src/database/rename.rs` | Probe, backups and rewrites |
