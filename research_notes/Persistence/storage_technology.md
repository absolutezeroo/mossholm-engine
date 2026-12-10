# Storage technology for world persistence (SQLite, sqlx, chunk blobs, crash consistency, backups)

Research note, 2026-12-09/10. Scope: the storage engine and its use for a Rust voxel MMO (Bevy 0.20.1 authoritative
server at 30 Hz, integrated server thread in single player, 32³ paletted chunks with a versioned codec). Read first:
ADR 0006 (+ amendment of 2026-12-08), ADR 0024, ADR 0005, `docs/INVARIANTS.md`, `crates/game_persistence/AGENTS.md`,
skill `persistence-change`, `crates/game_voxel/src/chunk/codec.rs`, root `Cargo.toml`. Builds on (and does not repeat in
full) `research_notes/Item system/inventory_persistence.md` §Q3.

Markers: **[primary]** official docs, source code, crates.io API; **[secondary]** blog/forum; **[inference]** my
reasoning; **[unverified]** not checked against a source in this session. No cargo command or build was run.

Numbering note: in `docs/INVARIANTS.md` "nothing blocking in the tick" is **INV-09** (INV-08 is the item transaction
rule); the brief's "INV-08 nothing blocking" refers to INV-09.

---

## 0. Recommendation in one page

**Confirm ADR 0006 (SQLite, one file per world, sqlx) and ADR 0024 (one writer, one `BEGIN IMMEDIATE` transaction per
tick). Amend ADR 0006 on these points:**

1. **One SQLite file holds everything durable**, chunks included (no region files, no redb/fjall side store). Reason:
   INV-24 needs chunk edits and item operations in *one* atomic commit, and only a single store gives that; this is the
   decisive argument, before any performance one. SQLite reads 10 KB blobs ~5× faster than individual files on Windows
   and writes them faster too ([sqlite.org/fasterthanfs](https://sqlite.org/fasterthanfs.html), [primary]).
2. **Chunk table**: `chunk_key INTEGER PRIMARY KEY` (packed `ChunkPos`, a rowid alias: one B-tree), a rowid table (not
   `WITHOUT ROWID`: rows carry multi-KB blobs), STRICT, with columns `format`, `codec`, `raw_len`, `revision`,
   `saved_tick`, `data BLOB`. The codec and format live in columns, not only in blob headers.
3. **Journal every player-caused block edit** in `chunk_edits` inside the tick transaction (not only item-granting
   ones), and treat chunk blobs as **checkpoints** that compact the journal. Then the whole world, not just items, is a
   consistent prefix of history after any crash, and blob write-behind loses nothing.
4. **Blob = `ChunkStorage::compact().encode()` + zstd level 1–3** (pending the S4 bench), decompressed into a buffer
   bounded by `MAX_ENCODED_CHUNK_LEN` (65 538 B) and then `decode()`d (the bytes on disk are untrusted, as `codec.rs`
   already states). Uniform chunks stored with `codec = none`. If the network codec chosen at S4 is the same, the server
   can serve disk bytes without recompressing.
5. **PRAGMAs** (validated config, INV-22): `journal_mode=WAL` (persistent, set at creation), `synchronous=NORMAL`
   default with `FULL` as an option, `foreign_keys=ON`, `busy_timeout` 5 s (sqlx default), `page_size` 4096 (set before
   the first table; bench 8192 at S4), `auto_vacuum=NONE`, `journal_size_limit` ~64 MiB, **a time-based
   `wal_checkpoint(PASSIVE)` every ~10 s** to bound the power-loss window under NORMAL, no `mmap`.
6. **sqlx 0.9.1** (2026-11-18, MIT OR Apache-2.0, MSRV 1.94) with `default-features = false` and features
   `runtime-tokio`, `macros`, `migrate`, **`sqlite-bundled`** (not the `sqlite` umbrella, which also enables the
   now-`unsafe` extension loading API). Writer = `SqlitePool` with `max_connections(1)` and `begin_with("BEGIN
   IMMEDIATE")`; readers = a separate read-only pool of 2–4. Both live on one dedicated `std::thread` running a tokio
   `current_thread` runtime; the tick talks to it with `async-channel` (already a workspace dependency) using `try_send`
   / `try_recv` only.
7. **Backups**: `VACUUM INTO` from a read connection (consistent snapshot, does not block the writer in WAL), on a
   timer, before every migration, and on world exit in single player; `PRAGMA quick_check` on open (configurable),
   `integrity_check` in an offline tool. Never copy the `.sqlite` file alone while the server runs.
8. **A world lock file** (`std::fs::File::try_lock`, stable since Rust 1.89) next to `world.sqlite` (not on the database
   file itself) so two server processes never open the same world.

Main risks: (a) read-your-writes hazard on chunk reload before the save is committed (§4.4); (b) the prefix property of
WAL under `NORMAL` is inferred from the file format, not stated by SQLite: confirm with a power-cut test; (c) commit
latency under `FULL` on Windows (`FlushFileBuffers`) is unmeasured; (d) sqlx is async and spawns one OS thread per
connection, which we do not need: rusqlite 0.43 remains a credible fallback.

---

## 1. SQLite as a voxel world store

### 1.1 What others do

**Luanti (formerly Minetest)** — `map.sqlite`, one table, 16³ mapblocks:

- Since 5.12.0: `CREATE TABLE blocks (x INTEGER, y INTEGER, z INTEGER, data BLOB NOT NULL, PRIMARY KEY (x, z, y))`;
  before 5.12.0: `CREATE TABLE blocks (pos INT NOT NULL PRIMARY KEY, data BLOB)` with
  `pos = (z << 24) + (y << 12) + x` (12 bits per axis, sequential along x). Comment in the source: "Putting XZ before
  Y matches our MapSector abstraction." — [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md),
  [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary]
- Writes: `REPLACE INTO blocks (x, y, z, data) VALUES (?, ?, ?, ?)`, grouped between `BEGIN;` / `COMMIT;`
  (`beginSave`/`endSave`). PRAGMAs: `synchronous = <sqlite_synchronous>` (setting default **2 = FULL**),
  `foreign_keys = ON`; no `journal_mode` pragma in that file (so rollback journal by default); a custom busy handler
  that gives up after 3000 ms. — same source; [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt) [primary]
- Save cadence: `server_map_save_interval` default **5.3 s**; unused mapblocks unloaded after 29 s. Blobs are
  **zstd**-compressed since map format version 29 ("the entire block is first serialized and then compressed"),
  level setting `map_compression_level_disk` (default −1 = library default). — same sources [primary]
- Lesson: Luanti moved from a packed integer key to three columns for readability/tooling; its table is a rowid table
  with a composite primary key, i.e. a table B-tree **plus** an automatic index B-tree [inference from SQLite
  semantics, see 1.2].

**Vintage Story** — savegame `.vcdbs` is SQLite with tables `chunk`, `gamedata`, `mapchunk`, `mapregion`,
`playerdata`:

- `CREATE TABLE chunk (position integer PRIMARY KEY, data BLOB);` — a single packed 64-bit key: "reserved | chunkY |
  dimension high | guard | chunkZ | dimension low | guard | chunkX" = 1 | 9 | 5 | 1 | 21 | 5 | 1 | 21 bits. "There are
  no database constraints and only one secondary index." Blobs are protobuf with `blocksCompressed`, `lightCompressed`…
  fields. — [VCDBS format wiki](https://wiki.vintagestory.at/Modding:VCDBS_format) [primary-ish: official wiki]
- Chunks are 32×32×32 data layers; compression is zstd at a hard-coded level 3 (for chunk data and network); a modder
  measured fast-lzma2 at ratio ~12 on chunk data vs 3.4 overall, informally. — [forum analysis](https://www.vintagestory.at/forums/topic/19778-understanding-and-improving-the-games-savefiles-serialization-and-compression/) [secondary]
- Corruption repair advice in the official wiki: `sqlite3 broken.vcdbs ".recover" | sqlite3 repaired.vcdbs`. —
  [Repairing a corrupt savegame](https://wiki.vintagestory.at/index.php/Repairing_a_corrupt_savegame) [primary-ish]

**Minecraft (contrast)** — Anvil region files (32×32 chunk columns per file). Server property
`region-file-compression` = `deflate` | `lz4` | `none` (PaperMC docs; added around 1.20.5 per a secondary guide,
version [unverified]). — [PaperMC server properties](https://docs.papermc.io/paper/reference/server-properties) [secondary]
Region files are a second store next to player data, which is precisely the "stores saved at different times" dupe
class ADR 0024 rules out.

**Veloren** stores characters/items in SQLite (rusqlite, one connection on a background thread, WAL,
`busy_timeout 250`, batch transactions every 10 s); see the Item-system note. It does not persist terrain edits the way
we must.

### 1.2 Key encoding and table shape

- SQLite docs on `WITHOUT ROWID`: helpful "for tables that have non-integer or composite (multi-column) PRIMARY KEYs"
  that do "not store large strings or BLOBs"; average row "less than about 1/20th the size of a database page"
  (~200 B with 4 KiB pages); "avoid creating WITHOUT ROWID tables with single-column PRIMARY KEYs of type INTEGER".
  WITHOUT ROWID tables cannot be opened with incremental blob I/O. — [withoutrowid](https://sqlite.org/withoutrowid.html),
  [blob_open](https://sqlite.org/c3ref/blob_open.html) [primary]
- So for multi-KB chunk blobs: **rowid table + `INTEGER PRIMARY KEY`** (rowid alias: the key *is* the B-tree key, no
  second index). A composite `(x, y, z)` key on a rowid table costs an extra index write per insert/update; on a
  WITHOUT ROWID table it puts big rows in the clustered B-tree, which the docs advise against. [inference]
- Packing: our world is X, Z ∈ [−32 768, 32 768) blocks (= [−1024, 1024) chunks, 11 bits) and Y ∈ [−512, 512)
  (= [−16, 16) chunks, 5 bits) (ADR 0005). Use generous widths, as Vintage Story does (21 bits per horizontal axis), so
  a future origin rebasing or larger world does not force a key migration: e.g. `key = (y + 2^20) << 42 | (z + 2^20)
  << 21 | (x + 2^20)` (offset-binary, never negative). Put it in a `ChunkKey` newtype in `game_persistence` with
  proptests (round trip, negative coordinates, bounds) — INV-10. Morton (Z-order) interleaving gives slightly better
  B-tree locality for neighbourhood loads but is harder to read in a DB browser; row-major is enough because the blob
  itself lives in overflow pages and point lookups dominate. [inference]
- Optionally add `x`, `y`, `z` as `GENERATED ALWAYS AS (...) VIRTUAL` columns for debugging queries without storing
  them [unverified: generated columns exist since SQLite 3.31; not re-checked here].

### 1.3 Blob sizes, page size, overflow, incremental BLOB I/O

- "For BLOBs smaller than 100KB, reads are faster when the BLOBs are stored directly in the database file"; "a database
  page size of 8192 or 16384 gives the best performance for large BLOB I/O" (2011 test, SQLite 3.7.8, Linux). —
  [intern-v-extern-blob](https://sqlite.org/intern-v-extern-blob.html) [primary]
- 35%-faster page: 100 000 random 10 KB blobs; on Windows 10, reads from SQLite ~5× faster than direct file reads; "SQLite
  is much faster than direct writes to disk on Windows when anti-virus protection is turned on"; writes 5–15× slower
  than reads on all systems. — [fasterthanfs](https://sqlite.org/fasterthanfs.html) [primary]
- Default `page_size` 4096 ("recommended for most applications"); sqlx also sets 4096 by default and notes it "cannot
  be changed in WAL mode". — [pragma](https://sqlite.org/pragma.html), [SqliteConnectOptions](https://docs.rs/sqlx/0.9.1/sqlx/sqlite/struct.SqliteConnectOptions.html) [primary]
- Our sizes: encoded chunk ≤ 65 538 B (Direct), Paletted ≤ 33 284 B, a 16-entry palette = 2 + 2 + 32 + 16 384 =
  16 420 B before compression (`codec.rs`, ADR 0005) [primary, project]. Compressed size of real chunks is unknown:
  plausibly 0.5–8 KB [unverified estimate]; **measure at S4** together with the network codec bench. With 4 KiB pages,
  any blob over ~4 KB spills into overflow pages; 8 KiB pages would keep more chunks in 1–2 pages but double the WAL
  bytes written for every small item-row change. Keep 4096 unless the S4 bench shows a real gain. [inference]
- Incremental BLOB I/O (`sqlite3_blob_open`) cannot change a blob's size ("Use the UPDATE SQL command"), expires when
  the row changes, refuses WITHOUT ROWID tables, and is **not exposed by sqlx** (rusqlite has a `blob` feature). Our
  blobs are rewritten whole after recompression, so it brings nothing. — [blob_open](https://sqlite.org/c3ref/blob_open.html) [primary]
- Limits are irrelevant at our scale: max database ~281 TB, max BLOB 1 000 000 000 bytes by default. —
  [limits](https://sqlite.org/limits.html) [primary]

### 1.4 Throughput

- "SQLite will easily do 50,000 or more INSERT statements per second on an average desktop computer. But it will only do
  a few dozen transactions per second" (on rotating disks with sync), so batch statements into transactions. —
  [FAQ #19](https://sqlite.org/faq.html) [primary, old numbers]
- One writer connection: 60 061 rows/s, P99 82 ms vs 2 586 rows/s with a 50-connection pool (sqlx + SQLite, Feb 2026).
  — [emschwartz.me PSA](https://emschwartz.me/psa-write-transactions-are-a-footgun-with-sqlx-and-sqlite/) [secondary,
  measured]
- Per-commit cost: ~1.79 ms FULL vs ~0.02 ms NORMAL on ext4 (unreviewed issue); ~442 vs ~33 135 autocommit inserts/s
  WAL+FULL vs WAL+NORMAL. — cited in the Item-system note [secondary]. **No Windows/NTFS figure found.**
- Budget [inference]: 30 tick commits/s is far below any of these limits. A chunk flush of 1 000 dirty chunks × ~8 KB =
  ~8 MB in one transaction would take tens to hundreds of ms and delay the following ticks' commits; so slice chunk
  flushes (e.g. ≤ 32–64 chunks per tick transaction, a config value) rather than one big flush. A 100 000-chunk modified
  world at ~8 KB is ~800 MB on disk: fine for SQLite.

### 1.5 WAL, synchronous, checkpoints, busy_timeout

From [pragma](https://sqlite.org/pragma.html) and [wal](https://sqlite.org/wal.html) [primary]:

- "Transactions are durable across application crashes regardless of the synchronous setting or journal mode."
- WAL + `FULL`: "atomic, consistent, isolated, and durable (ACID)"; "Writers sync the WAL on every transaction commit".
  `EXTRA` = `FULL` in WAL.
- WAL + `NORMAL`: "always consistent … but WAL mode does lose durability"; "A transaction committed in WAL mode with
  synchronous=NORMAL might roll back following a power loss or system crash"; "the checkpoint is the only operation to
  issue an I/O barrier or sync operation".
- Checkpoints: default at 1000 WAL pages; modes PASSIVE (does not wait), FULL/RESTART (block writers), TRUNCATE (WAL to
  0 bytes). **Checkpoint starvation**: if a reader is always active, "the WAL file will grow without bound".
  `journal_size_limit` default −1 (no limit). WAL "does not work over a network filesystem". `journal_mode=WAL` "is
  persistent". Readers and the writer do not block each other; one writer at a time.
- `howtocorrupt`: never delete a `-wal` file ("automatic recovery will not work"); copying an open database mid-
  transaction yields a corrupt copy; "most consumer-grade mass storage devices lie about syncing" — in WAL this costs
  durability rather than corruption, though a failed checkpoint can still corrupt; avoid mmap (stray pointer =
  corruption); linking two SQLite copies in one process breaks POSIX locks. — [howtocorrupt](https://sqlite.org/howtocorrupt.html) [primary]

**Prefix property (power loss under NORMAL).** WAL frame header: "Checksum-1: Cumulative checksum up through and
including this page"; "A frame is considered valid if and only if" its salts match and its checksum matches "the
checksum computed consecutively on … all frames up to and including the current frame"; "After a crash, the wal-index
is reconstructed from the original WAL file." — [fileformat2 §4](https://sqlite.org/fileformat2.html) [primary].
[inference] Because validity is cumulative, recovery stops at the first missing/torn frame, so it keeps a **prefix of
committed transactions** even if the OS persisted later frames out of order. SQLite never states this as a guarantee;
ADR 0024 already lists a power-cut test as an open point — keep it.

**Bounding the loss window [inference].** Under NORMAL, everything since the last checkpoint is at risk on power loss.
The 1000-page trigger is size-based: a quiet world writing ~2 pages per tick fills it in ~17 s, an idle one may take
minutes. Add a **time-based `PRAGMA wal_checkpoint(PASSIVE)`** run by the writer every N seconds (config, ~10 s); then
the worst-case power-loss window is ~N s and still a consistent prefix. Keep read transactions short (chunk loads,
backups) to avoid starvation; `journal_size_limit` truncates the WAL back after big flushes.

**busy_timeout.** With one writer in-process, `SQLITE_BUSY` comes only from an outside process (a DB browser, a backup
script). sqlx default 5 s is fine because the writer is off the tick; on timeout, the writer reports "database busy"
and the server applies backpressure (§4). Note SQLite returns BUSY immediately, without calling the busy handler, when
waiting could deadlock (deferred read-then-write) — which `BEGIN IMMEDIATE` avoids. — [busy_handler](https://sqlite.org/c3ref/busy_handler.html) [primary, via Item-system note]

### 1.6 Single writer + readers, file growth, VACUUM

- Pattern: one writer (owns all writes, `BEGIN IMMEDIATE`), a small read-only pool for chunk loads and logins. In WAL,
  readers see the last committed snapshot. [primary semantics; design inference]
- `auto_vacuum` default NONE; "must be turned on before any tables are created"; FULL moves free pages to the end at
  each commit; INCREMENTAL needs `PRAGMA incremental_vacuum`. — [pragma](https://sqlite.org/pragma.html) [primary]
- Our workload is append/update-mostly (chunk rows updated in place, `item_events` append-only), and freed pages are
  reused by later writes. Recommend `auto_vacuum=NONE`; `VACUUM INTO` backups are compact anyway. Plain `VACUUM` needs up
  to 2× the file size in free space and is a write: only from an offline maintenance command. — [lang_vacuum](https://sqlite.org/lang_vacuum.html) [primary]
- `PRAGMA optimize` "after a schema change" and before closing short-lived connections; sqlx has `optimize_on_close`
  (off by default). — [pragma](https://sqlite.org/pragma.html), sqlx docs [primary]
- `cache_size` default ~2 MB per connection; raise it on the read pool (config) if chunk loads miss. [primary default;
  tuning inference]

---

## 2. sqlx 0.9.1 with SQLite

### 2.1 Facts (verified)

- Versions (crates.io API, 2026-12-09): **sqlx 0.9.1, 2026-11-18**, MIT OR Apache-2.0, `rust_version` 1.94.0; 0.9.0 on
  2026-05-21; 0.8.6 on 2025-05-19. `sqlx-sqlite` 0.9.1 depends on `libsqlite3-sys >=0.30.1, <0.41.0` and `flume 0.12`.
  — [crates.io sqlx](https://crates.io/api/v1/crates/sqlx), [sqlx-sqlite 0.9.1 deps](https://crates.io/api/v1/crates/sqlx-sqlite/0.9.1/dependencies) [primary]
- `libsqlite3-sys` latest 0.40.0 (2026-11-11, MIT). Its master branch bundles **SQLite 3.55.0** (source id dated
  2026-12-07); the exact version bundled by the 0.40.0 release was not read [unverified]. —
  [crates.io](https://crates.io/api/v1/crates/libsqlite3-sys), [sqlite3.h on master](https://raw.githubusercontent.com/rusqlite/rusqlite/master/libsqlite3-sys/sqlite3/sqlite3.h) [primary]
- Features (0.9.1): `default = [any, macros, migrate, json]`; `sqlite = [sqlite-bundled, sqlite-deserialize,
  sqlite-load-extension, sqlite-unlock-notify]`; `sqlite-bundled` compiles SQLite; `sqlite-unbundled` links the system
  one; `runtime-tokio`; `macros` pulls the `offline` support. — [crates.io sqlx 0.9.1](https://crates.io/api/v1/crates/sqlx/0.9.1) [primary]
- 0.9.0 breaking notes: "SQLite extension loading … is now `unsafe`"; new non-default features per conditional SQLite
  API; `SqliteValue` is `!Sync`; `sqlx.toml` per-crate config (feature `sqlx-toml`; can rename `_sqlx_migrations`);
  `no_tx` migrations for SQLite; `async-std` runtime replaced by `runtime-smol`/`runtime-async-global-executor`;
  "Correctly `ROLLBACK` transaction when dropped during `BEGIN`". 0.9.1 adds a `thread_stack_size` option for the
  SQLite worker and "synchronize transaction depth when SQLite auto-rolls back". — [CHANGELOG](https://raw.githubusercontent.com/launchbadge/sqlx/main/CHANGELOG.md) [primary]
- Connection model: "Each SQLite connection has a dedicated thread" (`thread::Builder::new().name(...).spawn`), commands
  sent over a bounded flume channel. Custom `BEGIN` statements are supported by the worker (error if used while already
  in a transaction). Rollback on drop is **queued** (`start_rollback` sends `Rollback { tx: None }` without waiting). —
  [worker.rs](https://raw.githubusercontent.com/launchbadge/sqlx/main/sqlx-sqlite/src/connection/worker.rs) [primary]
- `Pool::begin_with(statement)`: "Retrieves a connection and immediately begins a new transaction using `statement`".
  `Transaction`: "If neither [commit nor rollback] are called before the transaction goes out-of-scope, rollback is
  called." — [Pool](https://docs.rs/sqlx/0.9.1/sqlx/struct.Pool.html), [Transaction](https://docs.rs/sqlx/0.9.1/sqlx/struct.Transaction.html) [primary]
- `SqliteConnectOptions` defaults: no journal mode set ("to avoid unintentionally changing a database into or out of WAL
  mode"), `synchronous` FULL, `busy_timeout` 5 s, `foreign_keys` on, statement cache 100, `locking_mode` NORMAL,
  `auto_vacuum` NONE, `page_size` 4096, `create_if_missing` off, `read_only`, `optimize_on_close`, `pragma(k, v)`. —
  [SqliteConnectOptions](https://docs.rs/sqlx/0.9.1/sqlx/sqlite/struct.SqliteConnectOptions.html) [primary]
- Compile-time checks: `DATABASE_URL` at build time **or** a `.sqlx` directory at the workspace root; `cargo sqlx
  prepare [--workspace]` writes it, `--check` in CI; `SQLX_OFFLINE=true` forces offline even if `DATABASE_URL` is set.
  SQLite nullability inference "is more fragile" (relies on `NOT NULL` and `EXPLAIN`): use `NOT NULL` everywhere and
  `col as "col!"` overrides; bind parameter type overrides are Postgres-only. — [query! docs](https://docs.rs/sqlx/0.9.1/sqlx/macro.query.html),
  [sqlx-cli README](https://raw.githubusercontent.com/launchbadge/sqlx/main/sqlx-cli/README.md) [primary]
- Migrations: `sqlx migrate add -r <name>` creates `.up.sql`/`.down.sql` (all later migrations then reversible);
  `migrate!()` embeds `./migrations` at compile time but Cargo does not rebuild when only migration files change: add a
  `build.rs` with `cargo:rerun-if-changed=migrations` (`sqlx migrate build-script` generates it). — [migrate!](https://docs.rs/sqlx/0.9.1/sqlx/macro.migrate.html),
  sqlx-cli README [primary]
- `#[sqlx::test]` works with SQLite (one file per test under `target/sqlx/test-dbs/`), migrations applied. — Item-system
  note [primary there]
- sqlx does **not** expose SQLite's online backup API or incremental BLOB I/O [inference from the API surface read;
  rusqlite exposes both via `backup` and `blob` features]. `VACUUM INTO` is plain SQL and works through sqlx.

### 2.2 How to run it beside Bevy

- Bevy's task pools are built on `async-executor`, not tokio; sqlx's `runtime-tokio` pool code (acquire timeouts, etc.)
  expects a tokio runtime context [inference: standard tokio behaviour, not re-verified for sqlx 0.9]. tokio 1.54.1 is
  already in `Cargo.lock` (pulled by lightyear's transports: `aeronet_tokio_runtime`, `quinn`) [primary, project], so
  adding it to `game_persistence` costs no new crate.
- Design [inference]: `game_persistence` owns a `std::thread` named e.g. `world-db` running
  `tokio::runtime::Builder::new_current_thread().enable_time().build()`. Inside: the writer pool
  (`max_connections(1)`, `min_connections(1)`) and a read pool (`read_only(true)`, 2–4 connections). Each sqlx SQLite
  connection adds its own worker thread, so this is ~4–6 OS threads in all; acceptable on a server, and worth knowing for
  the integrated server.
- Channels: tick → DB with `async-channel` (already a workspace dependency): the tick only calls `try_send` (bounded;
  full = backpressure policy, never block), the DB thread awaits `recv()`. DB → tick: results drained with `try_recv`
  once per tick. Never `block_on` in a system (INV-09). The integrated server's pause/exit save (ADR 0018) sends `Flush`
  and the *UI* waits for the acknowledgement, not the tick.
- Use `begin_with("BEGIN IMMEDIATE")` on the writer pool (verified API) rather than relying on a
  `Connection::begin_with` method [unverified on `Connection` for 0.9.1]. After an error, call `rollback().await`
  explicitly so the outcome is known (drop only queues it).
- Pin `foreign_keys`, `synchronous`, `busy_timeout`, `journal_mode` on **every** connection through
  `SqliteConnectOptions` (they are per-connection except `journal_mode`, which is persistent).
- Build-time `DATABASE_URL`: point it at a dev schema file (e.g. `sqlite:target/sqlx/dev.sqlite`) created by `sqlx
  migrate run`, or rely on `.sqlx` + `SQLX_OFFLINE=true` everywhere. It is a compile-time variable for the macros, not a
  runtime tunable, so INV-22 does not apply; the runtime world path comes from the config layer. Agents must not read
  `.env` (AGENTS.md); prefer `.sqlx` offline by default. [inference]

### 2.3 Known issues / caveats

- Pool + SQLite write contention ("database is locked", lock held across `.await`): solved by construction with one
  writer connection. — [emschwartz.me](https://emschwartz.me/psa-write-transactions-are-a-footgun-with-sqlx-and-sqlite/),
  sqlx issue [#853](https://github.com/launchbadge/sqlx/issues/853), cancel-safety PR [#2057](https://redirect.github.com/launchbadge/sqlx/issues/2057) [secondary]
- Several SQLite fixes landed in 0.9.0/0.9.1 (NULL decltype deref, transaction depth after auto-rollback, rollback when
  dropped during BEGIN) — use 0.9.1, not 0.8. — CHANGELOG [primary]
- The GitHub search API refused queries on `launchbadge/sqlx` from this session, so the open-issue list was not
  surveyed [gap].

### 2.4 Alternatives, briefly

| Option | Version (crates.io, 2026-12) | Verdict |
|---|---|---|
| **rusqlite** (sync) | 0.43.0, 2026-11-15, MIT, MSRV 1.89, `libsqlite3-sys ^0.40` | Fits a dedicated writer thread exactly (Veloren's design), exposes `backup`, `blob`, `TransactionBehavior::Immediate`, `prepare_cached`; no async runtime, one thread per connection only if we want it. Loses `query!` compile-time checking and `#[sqlx::test]`; migrations via `rusqlite_migration` 2.9.0 (Apache-2.0) or `refinery` 0.10.0 (MIT). **Fallback** if sqlx's async/thread model becomes a burden. Compatible `libsqlite3-sys` range with sqlx 0.9.1 (0.40), so an offline tool could use rusqlite's backup API alongside [inference: Cargo `links` allows one libsqlite3-sys version, both ranges include 0.40]. |
| **redb** | 5.0.1, 2026-12-02, MIT OR Apache-2.0 | Pure-Rust ACID KV, copy-on-write B+trees ([README](https://raw.githubusercontent.com/cberner/redb/master/README.md)). Good engine, but a **second store** beside SQLite breaks INV-24 atomicity; moving items into it loses SQL constraints and audit queries. Reject. |
| **fjall** | 3.1.13, 2026-10-25, MIT OR Apache-2.0 | LSM KV engine; same "second store" objection; LSM compaction adds background I/O. Reject. |
| **sled** | last stable 0.34.7 (2021-09-12); 1.0 only as alphas | Unmaintained stable line. Reject. |
| Region files (Anvil-like) | — | Second store, custom crash-safety code. Reject (ADR 0006 "region files if volume demands" can be dropped). |

---

## 3. Chunk blob compression for disk

- Crates (crates.io API): **`zstd` 0.14.5** (2026-11-24, BSD-3-Clause; wraps `zstd-sys 2.2.0+zstd.1.6.0`, i.e. libzstd
  1.6.0, licence `BSD-3-Clause AND BSD-2-Clause`; C library via FFI, built with `cc`); default features `legacy`,
  `arrays`, `zdict_builder`. **`lz4_flex` 0.14.2** (2026-11-15, MIT, MSRV 1.81, "no unsafe by default"; defaults
  `safe-encode`, `safe-decode`, `checked-decode`, `frame`). — [primary]
- Licences: both pass a usual `cargo deny` allow-list (MIT / BSD-3 / BSD-2) [inference; check `deny.toml`]. Disable
  zstd's `legacy` feature (decoders for pre-1.0 formats, needless attack surface) [inference].
- Evidence on voxel data: none public for 32³ paletted chunks (ADR 0005 note). Luanti uses zstd for map blobs since map
  format 29; Vintage Story uses zstd level 3 for chunks and network; Minecraft offers lz4 as a faster alternative to
  deflate. General benches: zstd −1 ratio 2.896 vs lz4 2.101 on Silesia (zstd README, cited by ADR 0005); LZ4 gains much
  less ratio than zstd as block size grows (Percona). — sources in §1.1, [Percona](https://www.percona.com/blog/evaluating-database-compression-methods/) [secondary]
- [inference] Disk favours ratio: blobs are written off the tick, read once per load, and file size matters for players'
  saves and backups. **zstd level 1–3** is the default candidate; lz4 only if the S4 bench shows decompression on the
  load path is the bottleneck. A zstd dictionary trained on our chunks helps most for small blobs ("dictionary gains are
  mostly effective in the first few KB", ADR 0005); if adopted, store the dictionary in the database
  (`zstd_dict(id INTEGER PRIMARY KEY, bytes BLOB)`) and reference it from the `codec` column so old rows stay readable.
- **Reuse the codec, version it separately**: the blob payload is exactly `ChunkStorage::compact().encode()` (carries
  `CHUNK_FORMAT_VERSION`), compressed. The *row* says how to read it: `codec` (0 none, 1 zstd, 2 zstd+dict…), `format`
  (copy of the chunk format version, so a migration can find old rows with `WHERE format < ?`), `raw_len` (checked
  `<= MAX_ENCODED_CHUNK_LEN` **before** allocating). Disk format is independent of `PROTOCOL_VERSION` (ADR 0005 already
  separates them). If S4 picks the same codec for the network, the server can cache/send disk bytes directly.
- Decompression bound: `zstd::bulk::decompress(data, capacity)` / `lz4_flex::block::decompress_into` with capacity
  65 538, then `ChunkStorage::decode` (validates everything, no panic) — a corrupted file is untrusted input; the fuzz
  target planned for the network chain covers disk too. (Signatures verified on docs.rs on 2026-12-07 per ADR 0005.)
- Never compress in the tick (INV-09 lists heavy compression): the tick hands an `Arc<ChunkStorage>` snapshot (or a
  clone) to the writer side; encode + compress on the DB thread or a compute task before the commit. [inference]

---

## 4. Crash consistency with per-tick batching

### 4.1 Model (ADR 0024 applied to chunks)

[inference, building on ADR 0024]

- Every tick T, the item system and the block-edit system append, in game order, to the tick's journal: `ItemOp`s,
  `chunk_edits` rows (`world_tick, chunk_key, local u16, old_block, new_block`), plus optional chunk checkpoints
  (`chunk_key, revision, compressed blob`) and write-behind snapshots (positions, stats).
- The writer commits each tick's journal in one `BEGIN IMMEDIATE` transaction, in tick order. If it falls behind, it may
  merge several consecutive ticks into one transaction (group commit, one savepoint per tick): the prefix property is
  kept because order is kept, and the fsync cost under FULL is amortised.
- **Recommendation: journal every player-caused block edit**, not only item-granting ones. A row is ~30 bytes; even 100
  edits/s is negligible. Then after any crash the database is a consistent prefix of the *whole* world history (blocks
  and items), and INV-24 holds trivially because item-granting edits are a subset.
- Chunk blobs become **checkpoints**: a blob saved with `saved_tick = T` replaces all edits of that chunk with
  `world_tick <= T`; the writer deletes those `chunk_edits` rows in the same transaction. Loading = blob (or worldgen if
  no row) + replay of that chunk's edits with `world_tick > saved_tick`, in order, checking `old_block` (mismatch =
  divergence bug: stop, log, never repair silently, as ADR 0024's failure policy). Index `chunk_edits(chunk_key,
  world_tick)`.
- Bulk simulation changes that are not player edits (future explosions, fluid, mod scripts) may be too large to
  journal per block; those mark the chunk dirty and force a checkpoint in the same tick's transaction (or are journaled
  as one compact "chunk replaced" record). Decide when such systems exist.

### 4.2 Write-behind of chunk checkpoints

- Dirty tracking by `ChunkRevision` (wrapping `u32`, compare with `wrapping_sub`): a chunk is dirty if its revision
  differs from the last *committed* checkpoint revision.
- Flush triggers (config values, INV-22): on unload; on a timer (e.g. every 60–120 s per chunk); when its pending
  `chunk_edits` exceed N rows; on shutdown/pause. Spread flushes over ticks (≤ K chunks per tick transaction) so no
  commit grows large.
- Since edits are journaled, the flush interval only bounds journal length and load-time replay, not data loss.

### 4.3 What is lost on a crash

| Event | `synchronous=NORMAL` (WAL) | `synchronous=FULL` (WAL) |
|---|---|---|
| Process crash / kill / panic (incl. Alt+F4 kill of the integrated server) | Only ticks not yet committed (normally the writer lag, 1–2 ticks ≈ 33–66 ms) plus write-behind state not yet sent (positions: up to its interval). Committed = durable "regardless of the synchronous setting". Never a partial tick. | Same. |
| OS crash / power loss, disk honours flushes | Additionally the commits since the last checkpoint sync: bounded by the time-based checkpoint (~10 s) or 1000 WAL pages. Database rolls back to an earlier **consistent prefix** [inferred from cumulative WAL checksums; to confirm by test]. No dupes: items and blocks roll back together. | Nothing committed is lost. |
| Power loss, disk lies about flushes (consumer SSD/USB) | Possible larger loss; corruption possible if a checkpoint was being written (howtocorrupt §3.1). Backups are the remedy. | Same risk (FULL cannot beat a lying disk). |
| Someone deletes `world.sqlite-wal` after a crash | Committed-but-not-checkpointed data lost, possible corruption. Document it; the launcher must never clean those files. | Same. |

Cost of FULL: one WAL fsync per commit, i.e. per tick (or per group commit). On Linux/ext4 ~2 ms per commit
(unreviewed figure); on Windows (`FlushFileBuffers`) **unmeasured** — ADR 0024 already asks to measure commit latency
on both. Recommendation stays: NORMAL default + time-based checkpoint, FULL as a validated option for dedicated servers.

### 4.4 Hazards specific to write-behind (risks)

- **Read-your-writes on reload**: a chunk unloaded with a checkpoint (or edits) still queued, then reloaded from the read
  pool before the commit, would come back stale (edit lost; an ore mined twice = a dupe). Mitigation: keep a
  "pending" map on the server side of `chunk_key → latest Arc<ChunkStorage> + revision` until the writer acknowledges the
  commit; chunk loads consult it before the DB. Test: unload → immediate reload with a stalled writer. [inference]
- **Ordering**: checkpoints must ride in the same ordered stream as edits and item ops (single channel, single writer),
  never on a side task, or a checkpoint of tick T could commit after the journal of tick T+k and break the prefix.
- **Backpressure**: if the channel is full (disk stalled, external lock), the server must stop accepting item operations
  and block edits (or pause the world) rather than drop journal entries; dropping = divergence. Expose queue depth and
  commit p95 as metrics (ADR 0006 re-evaluation trigger).
- **Worldgen drift**: "only modified chunks are stored, the rest regenerates from the seed" holds only if the generator
  is pinned per world (world.ron locked, ADR 0020); otherwise unmodified neighbours of saved chunks change after an
  update. Record the worldgen version in the world metadata.
- **Two processes on one world**: guard with an exclusive lock on a separate `world.lock` file via
  `std::fs::File::try_lock` (stable since 1.89; `LockFileEx` on Windows, `flock` on Unix; "may be advisory") —
  [std::fs::File](https://doc.rust-lang.org/std/fs/struct.File.html) [primary]. Do not lock or open/close the database
  file itself outside SQLite (POSIX `close()` drops SQLite's locks, howtocorrupt §2.2). Do not use
  `locking_mode=EXCLUSIVE` on the writer: in WAL it would lock out our own read pool [inference].
- **Cloud-synced folders** (OneDrive "Documents") copy files while open, the exact "copy mid-transaction" corruption
  case; store worlds under the per-user app data directory [inference from howtocorrupt §1.2].

---

## 5. Backups and corruption

- **`VACUUM INTO 'file'`**: leaves the source unchanged, produces "a consistent snapshot of the original database",
  is not a write operation, is presented for "generating backup copies of a live database"; output may be corrupt if
  interrupted (write to a temp name, then rename); the backup API "uses fewer CPU cycles and can be executed
  incrementally", while `VACUUM INTO` output is minimal in size. — [lang_vacuum](https://sqlite.org/lang_vacuum.html) [primary]
  [inference] In WAL it is a long read transaction: the writer keeps committing, but checkpoints cannot complete past it,
  so the WAL grows for its duration; fine for minutes, run it from a read connection off the tick.
- **Online backup API** (`sqlite3_backup_*`): incremental steps; a write from another connection makes it restart, which
  "may never return" under constant writes (the page predates WAL and does not discuss it). Not exposed by sqlx;
  available in rusqlite (`backup` feature). — [backup](https://sqlite.org/backup.html) [primary]. With a writer committing
  30×/s, `VACUUM INTO` (single snapshot) is the safer choice.
- **When**: on a configurable timer (dedicated servers), before every migration run (mandatory: migrations are not
  reversible in practice once data moved), on world exit in single player (optional, keep N), and before an engine/
  format upgrade. Rotate with a retention count (config). [inference]
- **Checks**: `PRAGMA quick_check` is O(N) and skips UNIQUE/index-content verification; `integrity_check` is
  O(N log N), stops after 100 errors by default. — [pragma](https://sqlite.org/pragma.html) [primary]. Run `quick_check`
  at world open (configurable, it reads the whole file: measure on a 1 GB world), `integrity_check` in an offline
  `xtask`/server subcommand and on each fresh backup copy (off the live file).
- **Recovery**: (1) restore the newest backup that passes `integrity_check`; (2) the sqlite3 CLI `.recover` command
  (used by Vintage Story's guide) salvages rows into a new file — it is a CLI/extension, not exposed by sqlx; (3) a chunk
  blob that fails decompression or `decode` is quarantined (logged, row kept, chunk not served), never silently
  regenerated, because regenerating can resurrect mined blocks (block-derived dupes) — make the "regenerate" choice an
  explicit admin action. Item tables have their `item_events` ledger for audits. [inference]
- `PRAGMA user_version` / `application_id` can tag the file as "our world format" so a wrong file is refused before
  migrations run [unverified detail; standard PRAGMAs].

---

## 6. Proposed schema sketch for chunks (first chunk migration)

```sql
-- page_size, auto_vacuum and journal_mode=WAL are set when the file is created, before any table.
CREATE TABLE chunk (
    chunk_key  INTEGER PRIMARY KEY,                -- packed ChunkPos (ChunkKey newtype)
    format     INTEGER NOT NULL,                   -- CHUNK_FORMAT_VERSION of the encoded payload
    codec      INTEGER NOT NULL,                   -- 0 none, 1 zstd, 2 zstd + dictionary, ...
    raw_len    INTEGER NOT NULL CHECK (raw_len BETWEEN 4 AND 65538),
    revision   INTEGER NOT NULL,                   -- ChunkRevision (wrapping u32)
    saved_tick INTEGER NOT NULL,                   -- world tick of this checkpoint
    data       BLOB    NOT NULL
) STRICT;

CREATE TABLE chunk_edits (                         -- ADR 0024 sketch, all player edits
    edit_id    INTEGER PRIMARY KEY,
    world_tick INTEGER NOT NULL,
    chunk_key  INTEGER NOT NULL,
    local      INTEGER NOT NULL CHECK (local BETWEEN 0 AND 32767),
    old_block  INTEGER NOT NULL,
    new_block  INTEGER NOT NULL
) STRICT;
CREATE INDEX chunk_edits_by_chunk ON chunk_edits (chunk_key, world_tick);
```

(Exact DDL with the first migration; `raw_len` lower bound = Uniform encoding, 4 bytes.)

---

## 7. Proposed amendments to ADR 0006 (for the owner to decide)

1. Container: **SQL table** in the world file (drop "region files if the volume demands"); reason INV-24 atomicity.
2. Chunk persistence = all player edits journaled per tick + blob checkpoints (replaces "dirty chunks written in the
   background" as the durability mechanism; the background write stays, as compaction).
3. Blob = codec column + format column + `encode()` bytes, zstd 1–3 by default, decompression bounded; final codec after
   the S4 bench.
4. PRAGMA set and the time-based checkpoint (§0 item 5), all in the validated config.
5. sqlx 0.9.1 feature set (§0 item 6), single writer pool + read pool on one dedicated thread with a current-thread
   tokio runtime; rusqlite 0.43 named as the fallback.
6. Backups via `VACUUM INTO` (answers ADR 0006's "online copy, to verify"), before migrations, `quick_check` on open.
7. World lock file. Update the `persistence-change` skill (still shows Postgres `FOR UPDATE` and "update ECS only after
   commit") and the workspace `Cargo.toml` comment (`sqlx = "0.8"` → 0.9.1, features above).

## 8. Gaps / to measure

- WAL+NORMAL prefix property after power loss: inferred from the format; test it (a VM hard reset, or a fault-injecting
  filesystem such as LazyFS [unverified tool]).
- Commit latency NORMAL vs FULL on Windows 11/NTFS and Linux, per tick and grouped.
- Compressed chunk sizes and zstd 1/3 vs lz4 speed on real worldgen + edited chunks (S4 bench); page_size 4096 vs 8192.
- `quick_check` duration on a large world; `VACUUM INTO` duration and WAL growth meanwhile.
- SQLite version bundled by `libsqlite3-sys` 0.40.0; `Connection::begin_with` on a bare `SqliteConnection` in 0.9.1.
- Open sqlx SQLite issues (GitHub search was refused from this session).
