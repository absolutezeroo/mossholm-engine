# Backing up a SQLite world database and rewriting it safely (sqlx 0.9, WAL, one writer)

Context checked locally on 2026-12-19: the workspace pins `sqlx 0.9.1` (`Cargo.toml` line 98), `sqlx-sqlite 0.9.1` and `libsqlite3-sys 0.40.0` (`Cargo.lock`). The bundled SQLite is **3.54.1** (`#define SQLITE_VERSION "3.54.1"` in `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/libsqlite3-sys-0.40.0/sqlite3/sqlite3.h`). `game_persistence` uses `sqlite-bundled`, WAL, `page_size`/`auto_vacuum NONE` set at creation, `synchronous` from `Durability` on the writer, and already runs `PRAGMA wal_checkpoint(PASSIVE|TRUNCATE)` (`crates/game_persistence/src/database.rs`). Tables that hold `BlockId`s: `chunk.data` (codec 0 raw / 1 zstd, ≤ 65,825 bytes), `chunk.parts` (mixed cells, `parts_codec`), `chunk_edits.block` and `chunk_edits.second` (migrations `20261210180000_chunks.up.sql`, `20261218120000_mixed_cells.up.sql`). docs.rs failed to build `sqlx-sqlite 0.9.1`, so the sqlx facts below come from the crate source in the local cargo registry, not docs.rs.

## 1. `VACUUM INTO` — consistency, WAL, open writer, target rules, calling it from sqlx

### Takeaway
`VACUUM INTO` is the best fit. It is pure SQL (no `unsafe`) and produces a consistent snapshot as one self-contained file. In SQLite 3.54.1 it takes only a *read* transaction on the source, so in WAL mode it does not block the writer. It works on a read-only connection (since 2019, very likely 3.28.0). It fsyncs the output according to the *source connection's* `synchronous` level. Its target must not exist or must be empty, and a crash mid-run leaves a partial, corrupt file. So write to a `*.tmp` name, verify it, then rename.

### Cited Findings
- Added in SQLite **3.27.0 (2019-02-07)**: "Added the VACUUM INTO command" — [SQLite release log 3.27.1](https://www.sqlite.org/releaselog/3_27_1.html)
- "the original database file is unchanged and a new database is created in a file named by the argument to the INTO clause. The argument is a scalar expression… The new database will contain the same logical content as the original database, fully vacuumed." — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html)
- Consistency: "The VACUUM INTO command is transactional in the sense that the generated output database is a consistent snapshot of the original database. However, if the VACUUM INTO command is interrupted by an unplanned shutdown or power loss, then the generated output database might be incomplete and corrupt." — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html)
- Durability: "if the PRAGMA synchronous setting of the original database is NORMAL or FULL, then SQLite invokes fsync() or FileFlushBuffers() to sync the output database to disk after it has been written." — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html). In the 3.54.1 source, the output's pager flags are copied from the source schema: `pgflags = db->aDb[iDb].safety_level | (db->flags & PAGER_FLAGS_MASK);` with the comment "For a VACUUM INTO, the pager-flags are set to the same values as they are for the database being vacuumed, except that PAGER_CACHESPILL is always set" — local `libsqlite3-sys-0.40.0/sqlite3/sqlite3.c` (around line 162417; `sqlite3RunVacuum`, upstream file `src/vacuum.c`)
- Target rules: "The file named by the INTO clause must not previously exist, or else it must be an empty file, or the VACUUM INTO command will fail with an error." — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html). In the source, the check is "file size > 0", and the error text is `"output file already exists"` — local `sqlite3.c` (`sqlite3RunVacuum`)
- No open transaction: "A VACUUM will fail if there is an open transaction on the database connection that is attempting to run the VACUUM. Unfinalized SQL statements typically hold a read transaction open, so the VACUUM might fail…" — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html). In the source, the errors are `"cannot VACUUM from within a transaction"` (`!db->autoCommit`) and `"cannot VACUUM - SQL statements in progress"` (`db->nVdbeActive>1`) — local `sqlite3.c`
- Write lock: "VACUUM (but not VACUUM INTO) is a write operation and so if another database connection is holding a lock that prevents writes, then the VACUUM will fail." — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html). In the source: `sqlite3BtreeBeginTrans(pMain, pOut==0 ? 2 : 0, 0)`. A plain VACUUM opens an exclusive write transaction (2). VACUUM INTO opens a read transaction (0) on the main database — local `sqlite3.c`
- WAL readers see a fixed snapshot: "readers do not block writers and a writer does not block readers… a single read transaction only sees the database content as it existed at a single point in time" — [wal.html](https://www.sqlite.org/wal.html)
- Read-only connection: check-in 55be6d0a9f (2019-03-19, trunk): "Enhance the VACUUM INTO command so that it works on read-only databases." — [sqlite.org/src/info/55be6d0a9fa8a64b](https://sqlite.org/src/info/55be6d0a9fa8a64b). In 3.54.1 the INTO path temporarily does `db->openFlags &= ~SQLITE_OPEN_READONLY; db->openFlags |= SQLITE_OPEN_CREATE|SQLITE_OPEN_READWRITE;` before attaching the output — local `sqlite3.c`
- Preserved header values: the schema cookie (+1), the default cache size, the text encoding, `user_version` and `application_id` are copied into the output (array `aCopy[]` in `sqlite3RunVacuum`) — local `sqlite3.c`. The page size is taken from the source (`sqlite3BtreeSetPageSize(pTemp, sqlite3BtreeGetPageSize(pMain), nRes, 0)`) and auto_vacuum from the source — local `sqlite3.c`. A forum request notes that VACUUM INTO historically would not change page size for WAL databases — [forum 924c0a71e2](https://sqlite.org/forum/forumpost/924c0a71e2) (snippet only)
- VACUUM INTO compared with the backup API: "the resulting backup database is minimal in size and hence the amount of filesystem I/O may be reduced. Also, all deleted content is purged… On the other hand, the backup API uses fewer CPU cycles and can be executed incrementally." — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html)
- `howtocorrupt.html` lists `VACUUM INTO 'backup.db';` among the safe ways to back up a live database — [howtocorrupt.html §1.2](https://www.sqlite.org/howtocorrupt.html)
- Plain VACUUM needs "as much as twice the size of the original database file" of free space. VACUUM INTO "omits the step of copying the vacuumed database back" — [lang_vacuum.html](https://www.sqlite.org/lang_vacuum.html)
- sqlx 0.9.1: `SqliteConnectOptions` leaves `synchronous` unset ("The `synchronous` pragma defaults to FULL"), and `.synchronous(...)` / `.read_only(true)` exist — local `sqlx-sqlite-0.9.1/src/options/mod.rs` lines 190-192, 332, 366-371

### Inferences
- **Calling it from sqlx 0.9:** `sqlx::query("VACUUM INTO ?").bind(tmp_path_str).execute(&mut conn)` on a dedicated `SqliteConnection` (not inside `conn.begin()`, and with no live row stream on it). The INTO argument is "a scalar expression", so a bound parameter should be accepted. This beats string-formatting the path, because a path holding `'` would break the SQL. *Unverified for sqlx 0.9.1 specifically: cover it with a test that uses a path containing an apostrophe and non-ASCII characters (Windows user folders).*
- On a read-only connection (`.read_only(true)`) the source is never written. In WAL mode the connection still needs the `-shm`/`-wal` files to exist or the folder to be writable ([wal.html](https://www.sqlite.org/wal.html), "Read-only and immutable databases"). That is always true for a world folder.
- **Set `synchronous` explicitly** (FULL or NORMAL) on the connection that runs VACUUM INTO. The fsync of the output depends on it, and `PRAGMA synchronous` is per connection. A connection opened with `synchronous=OFF` would produce a backup that is not fsynced.
- **Output journal mode:** in the 3.54.1 source, only a plain VACUUM calls `sqlite3BtreeSetVersion` to keep WAL. The INTO path attaches a fresh file and never switches it to WAL. So the backup is most likely a **rollback-journal (DELETE) file**: one file, and opening it read-only creates no `-wal`/`-shm`. *Inferred from the source, not tested: assert `PRAGMA journal_mode` = `delete` on the backup in a test.* Restoring it means the next writer open sets WAL again. The project's writer already sets `journal_mode(Wal)`, and WAL persists once set ([wal.html](https://www.sqlite.org/wal.html)).
- A crash during VACUUM INTO leaves a non-empty partial file, plus possibly its `-journal` (the output is attached as an ordinary rollback-mode database). Before retrying, delete both `world.sqlite.tmp` and `world.sqlite.tmp-journal`. Otherwise the retry fails with "output file already exists".
- Cost: VACUUM INTO rebuilds every b-tree and index (CPU), but writes only live pages. The output is at most about `(page_count - freelist_count) * page_size` (inference from [pragma.html](https://www.sqlite.org/pragma.html) `page_count`/`freelist_count`; a rebuilt b-tree is usually tighter). This project has no secondary indexes on the big tables (rowid `chunk`, WITHOUT ROWID `chunk_edits`), so the rebuild is roughly linear.

### Gaps
- No official number for VACUUM INTO throughput (MB/s) was found. Measure it on a generated world (for example 10k and 100k chunks) before choosing the UX (progress bar or not).
- The exact release that shipped the read-only enhancement was not confirmed. The check-in date (2019-03-19) points to 3.28.0 (released 2019-04-16). Irrelevant for 3.54.1.
- Not verified: whether `VACUUM INTO ?` binding works through sqlx's prepare path. It is believed to work, since it is a standard expression; test it.

## 2. Online backup API (`sqlite3_backup_*`) from sqlx 0.9

### Takeaway
It is reachable only through `SqliteConnection::lock_handle().await?.as_raw_handle()`, which returns a raw `NonNull<sqlite3>`, and then `unsafe` `libsqlite3_sys::sqlite3_backup_*` calls. That violates the workspace's `unsafe_code = "forbid"` unless a dedicated crate is created through an ADR. sqlx has no safe backup wrapper. VACUUM INTO covers the need with pure SQL, so do not use the backup API.

### Cited Findings
- `lock_handle`: "Lock the SQLite database handle out from the worker thread so direct SQLite API calls can be made safely." `LockedSqliteHandle::as_raw_handle(&mut self) -> NonNull<sqlite3>`: "The `sqlite3` type is semver-exempt… if you are making direct calls via `libsqlite3-sys` you should pin the version of SQLx" — local `sqlx-sqlite-0.9.1/src/connection/mod.rs` lines 199-207 and 361-377
- The other safe methods of `LockedSqliteHandle` in 0.9.1 are `create_collation`, `set_progress_handler`, `set_update_hook`, `set_preupdate_hook`, `set_commit_hook`, `set_rollback_hook`, their `remove_*` counterparts and `last_error`. None does a backup — local `sqlx-sqlite-0.9.1/src/connection/mod.rs`
- sqlx does offer safe `SqliteConnection::serialize(schema) -> SqliteOwnedBuf` / `deserialize(...)` (`sqlite3_serialize`), behind the `sqlite-deserialize` feature. `deserialize` errors on a WAL database — local `sqlx-sqlite-0.9.1/src/connection/deserialize.rs` lines 16-74
- How the backup API behaves: each `sqlite3_backup_step()` "obtains a shared lock on the source database that lasts for the duration of the sqlite3_backup_step() call". A modification by another connection makes "the backup… automatically restarted". The destination holds "a write transaction… for the duration", and `step` may return `SQLITE_READONLY` if "the destination database is using write-ahead-log journaling and the destination and source page sizes differ" — [c3ref/backup_finish.html](https://www.sqlite.org/c3ref/backup_finish.html)
- "if the backup process is restarted frequently enough it may never run to completion" — [backup.html](https://www.sqlite.org/backup.html)
- The result is "a bit-wise identical copy of the source database as it was when the copying commenced" — [backup.html](https://www.sqlite.org/backup.html)
- rusqlite exposes it safely (`rusqlite::backup::Backup::step`, `run_to_completion(pages_per_step, pause, progress)`, `Progress { remaining, pagecount }`) behind its `backup` feature — [docs.rs rusqlite 0.40.1 backup](https://docs.rs/rusqlite/0.40.1/rusqlite/backup/)
- No sqlx issue or PR for a backup wrapper was found ([search result: none on launchbadge/sqlx]). The closest material is an sqlx serialize/deserialize tutorial against 0.9.0-alpha — [rust.code-maven.com](https://rust.code-maven.com/sqlx/sqlx-sqlite-snapshot.html)

### Inferences
- Adding `rusqlite` just to get a safe backup is a poor trade. Both crates link `libsqlite3-sys` (`links = "sqlite3"`), so their versions must match or Cargo refuses the graph. It also brings a second SQLite API into the persistence crate. *The libsqlite3-sys version that rusqlite 0.40 needs was not checked.*
- `serialize()` is safe Rust and pure sqlx, but it puts the **whole database in memory** (a copy of the file). A large world could hold hundreds of MB. It is acceptable only as a fallback for small worlds, so not recommended. *Unverified: whether `sqlite3_serialize` of a WAL disk database includes uncheckpointed WAL frames (believed yes, since it reads through the pager).*
- The backup API's advantages (incremental, cheaper on CPU, a progress callback) matter for *online* backups of a busy database. At world open, before the game runs, there is no concurrent writer, so they bring nothing here.

### Gaps
- No primary source confirms that a backup wrapper is planned or absent in sqlx 0.9.x beyond the 0.9.1 source read here.

## 3. Copying `world.sqlite` / `-wal` / `-shm` as files: closed vs open; checkpoint first

### Takeaway
A raw copy is safe only when no connection (in any process) has the database open and the database is quiescent. Even then, a leftover `-wal` from an unclean shutdown holds committed transactions and must travel with the file, or be recovered first by opening and closing. While a connection is open, a file copy can mix old and new pages. `PRAGMA wal_checkpoint(TRUNCATE)` before copying narrows the risk but does not make an open-file copy safe. Prefer VACUUM INTO.

### Cited Findings
- "Systems that run automatic backups… might try to make a backup copy of an SQLite database file while it is in the middle of a transaction. The backup copy then might contain some old and some new content, and thus be corrupt." "It is also safe to make a copy of an SQLite database file as long as there are no transactions in progress while the copy is taking place. If the previous write transaction failed, then it is important that any rollback journal… or write-ahead log (the *-wal file) be copied together with the database file itself." — [howtocorrupt.html §1.2](https://www.sqlite.org/howtocorrupt.html)
- Likely corruptions: "Copying a database file without also copying its journal", "Overwriting a database file with another without also deleting any hot journal associated with the original database" — [howtocorrupt.html §1.4](https://www.sqlite.org/howtocorrupt.html)
- "The WAL file is part of the persistent state of the database and should be kept with the database if the database is copied or moved. If a database file is separated from its WAL file, then transactions that were previously committed to the database might be lost, or the database file might become corrupted." — [wal.html](https://www.sqlite.org/wal.html)
- "Usually, the WAL file is deleted automatically when the last connection to the database closes." It may remain if a process "exits without cleanly shutting down". "The only safe way to remove a WAL file is to open the database file… then immediately close the database." The `-shm` file "is never synced" and "is deleted when the last database connection disconnects." — [wal.html](https://www.sqlite.org/wal.html)
- TRUNCATE: "works the same way as RESTART with the addition that the WAL file is truncated to zero bytes upon successful completion" — [pragma.html](https://www.sqlite.org/pragma.html). A checkpoint "must stop when it reaches a page in the WAL that is past the end mark of any current reader" — [wal.html](https://www.sqlite.org/wal.html)
- The backup page lists the shortcomings of the historic file copy: writers wait on the shared lock, and a power or OS failure during the copy can leave the copy corrupt — [backup.html](https://www.sqlite.org/backup.html)

### Inferences
- File copy is an acceptable *fallback* only with all connections closed (writer thread not started, peek connections closed), under `world.lock`. Copy `world.sqlite` and, if present, `world.sqlite-wal` together. Never copy `-shm`, which is a rebuildable index, unsynced, and recreated on open. After an unclean shutdown, prefer opening and closing one connection first, so that recovery checkpoints and deletes the WAL.
- When restoring a backup over `world.sqlite`, first delete any `world.sqlite-wal` and `world.sqlite-shm` that belong to the old file (§1.4: a hot journal of a different database corrupts it), with no connection open.
- VACUUM INTO avoids all of this: it reads through the pager, so committed WAL frames are included automatically, and its output is one file.

### Gaps
- None material.

## 4. Where and how to store backups; disk space; atomic finish; verification

### Takeaway
Write the backup under a temporary name in the destination folder: VACUUM INTO `…/backups/<stamp>.tmp/world.sqlite`, then copy `world.ron` and write a small manifest. Verify it (`PRAGMA quick_check` or `integrity_check`, plus row counts), then `rename` the folder to its final name. Prune old backups only after the new one is final. Check free space first against `(page_count - freelist_count) * page_size` + `-wal` size + a margin.

### Cited Findings
- `integrity_check` looks for out-of-order entries, misformatted records, missing pages, missing or surplus index entries, "UNIQUE, CHECK, and NOT NULL constraint errors", freelist integrity and pages used twice or never; it returns a single row `ok`, at most N errors (default 100), and "does not find FOREIGN KEY errors" (use `foreign_key_check`) — [pragma.html](https://www.sqlite.org/pragma.html)
- `quick_check` "does not verify UNIQUE constraints and does not verify that index content matches table content", and "runs in O(N) time whereas PRAGMA integrity_check requires O(NlogN)" — [pragma.html](https://www.sqlite.org/pragma.html)
- `page_count` = "total number of pages in the database file". `freelist_count` = "number of unused pages" — [pragma.html](https://www.sqlite.org/pragma.html)
- `std::fs::rename`: on Windows it uses `MoveFileExW` with a fallback to `SetFileInformationByHandle`. "If `to` does not exist, `from` can be anything." On Windows 10 1607+ with `FileRenameInfoEx` it behaves like Unix (a directory may replace only an *empty* directory); otherwise on Windows "`to` must not be a directory". It errors if "`from` and `to` are on separate filesystems" — [std::fs::rename](https://doc.rust-lang.org/std/fs/fn.rename.html)
- The Windows VFS in SQLite opens database files with `dwShareMode = FILE_SHARE_READ | FILE_SHARE_WRITE` (no `FILE_SHARE_DELETE`, or 0 with `exclusive=1`) — local `sqlite3.c` around line 53698 (`winOpen`). "unlinking or renaming an open database file results in behavior that is undefined… (Windows does not allow this to occur.)" — [howtocorrupt.html §2.5](https://www.sqlite.org/howtocorrupt.html)
- SQLite's own Windows VFS retries reads, writes and deletes "up to 10 times, with a delay of 25 milliseconds before the first retry and with the delay increasing by an additional 25 milliseconds with each subsequent retry", "to provide robustness in the presence of anti-virus programs" — local `sqlite3.c` lines 1280-1290 (`SQLITE_FCNTL_WIN32_AV_RETRY`)
- Free-space crates: `fs4` 1.1.0 on Windows calls `GetDiskFreeSpaceExW` and maps the caller-scoped figure (honours per-user quotas) to `available_space`. 1.0.0 returned the same value for both — [fs4 1.1.0 windows.rs](https://docs.rs/crate/fs4/1.1.0/source/src/windows.rs) (search snippet; not read in full). `sysinfo` uses the same API — [sysinfo windows/disk.rs](https://docs.rs/crate/sysinfo/0.30.1/source/src/windows/disk.rs)

### Inferences
- **Location.** Use `<world>/backups/` inside the world folder. It travels with the world, it sits on the same filesystem as the database (so `rename` is atomic and never cross-device), and deleting a world deletes its backups. The costs: the world folder's size includes backups, and anything that lists or copies worlds must skip `backups/`. A sibling `<saves>/backups/<world-id>/` avoids that, but then deleting or renaming a world can orphan backups. *No primary source settles this; it is a product choice.* Use the same volume either way, so that the final step is a `rename`.
- **Naming.** `backups/<UTC yyyyMMdd-HHmmss>-<reason>/` (for example `20261219-142530-missing-content/`), containing `world.sqlite` (from VACUUM INTO), `world.ron` (byte copy) and `backup.ron` (reason, removed block names and ids, counts of chunks and journal rows, SQLite version, `PROTOCOL_VERSION`/`CHUNK_FORMAT_VERSION`). Never copy `world.lock`. Sort and prune by the parsed name, not by mtime. Never prune the backup just made, nor the one a pending removal marker points to (section 5).
- **Atomic finish.** Steps:
  1. Remove a stale `<stamp>.tmp/` left by a crash.
  2. Create `<stamp>.tmp/`.
  3. Run VACUUM INTO `<stamp>.tmp/world.sqlite`.
  4. Copy `world.ron`, write the manifest, fsync the files.
  5. Open `world.sqlite` read-only, run `PRAGMA quick_check` (or `integrity_check` if the cost is acceptable; this schema has no secondary indexes, so `quick_check` loses little), and compare `count(*)` of `chunk`, `chunk_edits` and `block_names` with the source, plus the `_sqlx_migrations` max version.
  6. Close it.
  7. `rename(<stamp>.tmp, <stamp>)`.

  A folder without `.tmp` is therefore always a complete, verified backup. On Windows, renaming a directory to a *new* name is fine. Wrap our own `rename` and `remove_*` calls in a short retry (a few attempts, 25-100 ms) for `ERROR_SHARING_VIOLATION`/`ACCESS_DENIED` caused by antivirus or the indexer, as SQLite does internally.
- **Directory durability.** On Unix, fsync the parent directory after the rename for durability of the name. On Windows, std cannot open a directory handle for flushing without platform flags (`FILE_FLAG_BACKUP_SEMANTICS`). Accept that. The data files themselves are fsynced. *Unverified detail; low impact.*
- **Disk check.** `need ≈ (page_count - freelist_count) * page_size` (upper bound of the vacuumed copy) `+ size(world.ron) + size(world.sqlite-wal) + margin` (for example max(10%, 64 MiB)). Add headroom for the rewrite's WAL growth of **one batch** (section 5). Compare with `available_space` (quota-aware). Refuse with a typed error and a clear message, and do not run the destructive step without a backup. The workspace's dependency rules mean `fs4` (or `sysinfo`) must enter through `[workspace.dependencies]`. *No stable std API for free disk space was found in this research (not verified).*
- The backup is a rollback-mode file (inference, §1), so opening it read-only to verify creates no `-wal`/`-shm` sidecars.

### Gaps
- No authoritative guidance was found on retention counts (N). Choose by config (ADR 0020: a validated tunable, for example `server.ron` `backups.keep = 5`).

## 5. The rewrite: one transaction vs batches with a resume marker; crash safety; cost; memory; progress

### Takeaway
Use **keyset-paginated batches**, each in its own `BEGIN IMMEDIATE` transaction, driven by a `world_meta` marker written *after* the backup is verified and *before* any chunk is touched. The marker holds the removal set, the backup path and a cursor (`last chunk key done`). The cursor advances in the same transaction as each batch, and the marker is deleted in the final transaction. Replacing removed ids with air is **idempotent**, so a rerun after a crash is always correct. The cursor only saves work. Keep each transaction well under ~100 MB of changed pages: WAL grows by the size of the open transaction and is reset only between transactions.

### Cited Findings
- "A checkpoint can only complete when no other transactions are running, which means the WAL file cannot be reset in the middle of a write transaction. So a large change to a large database might result in a large WAL file." Since 3.11.0, "the WAL file for a single transaction should be proportional in size to the transaction itself" — [wal.html §6](https://www.sqlite.org/wal.html#avoiding_excessively_large_wal_files)
- "WAL works best with smaller transactions… For transactions larger than about 100 megabytes, traditional rollback journal modes will likely be faster. For transactions in excess of a gigabyte, WAL mode may fail with an I/O or disk-full error." Since 3.11.0 "WAL mode works as efficiently with large transactions as does rollback mode" — [wal.html §1](https://www.sqlite.org/wal.html) (the page states both; the second sentence softens the first for modern versions)
- "a cache spill has the side-effect of acquiring an EXCLUSIVE lock on the database file" — [pragma.html cache_spill](https://www.sqlite.org/pragma.html)
- "In WAL mode, the only time that a failed sync operation can cause database corruption is during a checkpoint operation. A sync failure during a COMMIT might result in loss of durability but not in a corrupt database file." — [howtocorrupt.html §3.1](https://www.sqlite.org/howtocorrupt.html)
- "For maximum reliability… SQLite should always be run with its default synchronous setting of FULL." — [howtocorrupt.html §3.2](https://www.sqlite.org/howtocorrupt.html)
- Project schema facts: `chunk` is a rowid table keyed by `key INTEGER PRIMARY KEY`; `chunk_edits` is `WITHOUT ROWID` with PK `(chunk, seq)` and columns `block` and `second` (0-65535). `block_names` is append-only: "a row is never updated nor deleted, an id never reused (a block whose pack is gone keeps its row and becomes a named placeholder)" — local migrations `20261210120000_world.up.sql`, `20261210180000_chunks.up.sql`, `20261218120000_mixed_cells.up.sql`

### Inferences
- **Order of operations at world open.** All of it runs under `world.lock`, before the tick starts and before any client connects:
  1. Open the world. Read `world_meta`.
  2. **If a `pending_content_removal` marker exists**, check that the backup it names exists, skip to step 6 and resume from its cursor. Do not take a new backup: the world is now partly rewritten, and the meaningful backup is the one from before.
  3. Compute the removal set: ids in `block_names` whose names no pack defines. Empty means done, with no backup and no rewrite.
  4. Take the backup and verify it (§4). Ask for confirmation in the UI if the product wants it.
  5. Write the marker in one transaction: `{ removed_ids, removed_names, backup_dir, cursor: -1, started_at }`. Durable from here on.
  6. Run the batches: `SELECT key, format, codec, data, parts_codec, parts FROM chunk WHERE key > :cursor ORDER BY key LIMIT :n`. Decode, edit and re-encode **outside** any transaction. Then `BEGIN IMMEDIATE`, update the changed rows, set `cursor = last key of batch` in the marker, `COMMIT`.
  7. Final transaction: `UPDATE chunk_edits SET block = 0 WHERE block IN (…)`, the same for `second` (the mixed cell's second material), then delete the marker. Alternatively run the `chunk_edits` update in step 5's transaction: it is idempotent and small.
  8. Run `PRAGMA wal_checkpoint(TRUNCATE)` to shrink the WAL that the batches grew. Optionally run `PRAGMA quick_check` on the live database.
- **Why batches rather than one transaction.** A single transaction is atomic, needs no cursor, and is correct on crash (rollback, rerun). But its WAL grows to roughly the total of changed pages. A world with 100k chunks of about 4 KB each would put about 400 MB in the WAL, near the "> 100 MB slower, > 1 GB may fail" zone. Its memory and spill behaviour is also less predictable. Batches bound the WAL, the memory and the lost work on a crash. The marker is needed anyway to remember "backup taken, removal pending" across a crash. Without it, a crash between backup and commit makes the next open take a second backup and rescan everything: harmless but wasteful.
- **Idempotence argument.** The edit is "every cell whose id ∈ R becomes air (and every mixed-cell half ∈ R becomes air or empty, per the multi-part rules)". Applying it to an already rewritten chunk changes nothing. So even if the cursor lagged behind committed work (it cannot, since both are in one transaction), a rerun is safe. R must be **frozen in the marker**. If the packs change again before the resume, the resume must still use the stored R, then start a fresh removal for any new missing ids afterwards (or union them, with its own backup decision).
- **Skip unchanged chunks.** For paletted storage, test whether the palette contains any id ∈ R before decoding the block array. Uniform chunks are one comparison. Only write rows that changed. Most chunks in a world are untouched by a removed decorative block, so the write volume, the WAL growth and the time all drop sharply.
- **Batch size.** Size by bytes, not count, for example "stop the batch at ~8-16 MB of changed blobs or 512 chunks". Bound memory per batch: compressed blob ≤ 65,825 B, plus decoded storage (32³ cells; per the format, a few tens of KiB), plus parts. A few hundred chunks per batch therefore stays at tens of MB peak. Decode and encode can run on a rayon pool while the writer thread stays the only writer. *The numbers are illustrative; take them from a bench and put them in config (ADR 0020).*
- **Revision and caches.** Decide whether a rewritten chunk's `revision` must advance, if clients or caches key on `(ChunkPos, revision)`. A changed body under an unchanged revision could be served stale from a cache. This is project-specific and needs checking against the chunk streaming and cache code (not researched here).
- **Progress.** `total = SELECT count(*) FROM chunk` once, at the start (or store it in the marker). `done` comes from the batches, and the fraction is `done/total`. Keyset order by `key` makes the cursor monotonic. Send progress through the existing channel to the UI. The tick is not running, so the writer thread blocking is fine, but the UI thread must not block (INV-09 spirit).
- **Crash between the last batch and the checkpoint.** Harmless: committed WAL frames are recovered on the next open.
- **Never `VACUUM` the live world as part of this.** It needs up to 2x the disk space and rewrites the whole file. That is not needed.
- **Failure policy.** Any decode error on a chunk (corrupt blob): abort the batch, keep the marker, and report the chunk key. Do not skip silently: the backup exists, and the user must decide.

### Gaps
- No primary benchmark was found for zstd level-1 decode and encode throughput on 32³ voxel chunks inside this flow. Measure it with the existing mesher or chunk benches (`cargo bench -p game_voxel`).
- Not verified: whether rewriting a chunk requires bumping `chunk.revision` for client cache correctness. Check the chunk streaming and cache code.

## 6. Windows specifics

### Takeaway
On Windows an open SQLite file cannot be renamed or deleted: SQLite opens it without `FILE_SHARE_DELETE`. So every rename or restore of `world.sqlite` must happen with all connections closed. Antivirus and indexers cause transient sharing violations, so retry briefly. `std::fs::rename` replaces an existing *file* atomically, but a non-empty *directory* cannot be replaced: rename backup folders to fresh names.

### Cited Findings
- `dwShareMode = FILE_SHARE_READ | FILE_SHARE_WRITE` in `winOpen` (or 0 with the `exclusive` URI flag) — local `sqlite3.c` around line 53698
- Renaming or unlinking an open database file is undefined; "Windows does not allow this to occur" — [howtocorrupt.html §2.5](https://www.sqlite.org/howtocorrupt.html)
- SQLite's Windows VFS retries I/O "up to 10 times" with increasing 25 ms delays because of antivirus programs — local `sqlite3.c` (`SQLITE_FCNTL_WIN32_AV_RETRY` doc comment)
- A Windows-only recovery race (two processes opening a database needing recovery) was fixed in 3.7.16.2 — [howtocorrupt.html §8.8](https://www.sqlite.org/howtocorrupt.html)
- `std::fs::rename` uses `MoveFileExW`, then `SetFileInformationByHandle`. With `FileRenameInfoEx` (Windows 10 1607+) it has Unix semantics; otherwise "`to` must not be a directory" — [std::fs::rename](https://doc.rust-lang.org/std/fs/fn.rename.html)
- WAL needs shared memory, so "all readers must exist on the same machine" (no network folders) — [wal.html](https://www.sqlite.org/wal.html)

### Inferences
- A restore flow (outside this task, but the counterpart of the backup) must close the writer and all peek connections. Then it deletes `world.sqlite-wal` and `world.sqlite-shm`, renames the current `world.sqlite` aside, copies the backup into place, and reopens.
- A world folder on a network share or a cloud-synced folder (OneDrive) risks file locks during the backup and rename. Detecting it is out of scope; document it. *Unverified for OneDrive specifically.*

### Gaps
- Not verified: whether `MoveFileExW` replace-existing over a file currently opened by another process (for example the indexer) fails or succeeds on current Windows 11. Assume it can fail, and retry.

---

### Recommendation summary (for the report writer)
1. **Backup method: `VACUUM INTO ?`** on a dedicated read-only `SqliteConnection` (sqlx 0.9.1), with `synchronous` set explicitly, outside any transaction, into `<world>/backups/<stamp>.tmp/world.sqlite`. Then copy `world.ron`, write the manifest, run `quick_check` and count checks, and rename to `<stamp>/`. Pure SQL, no `unsafe`, consistent under WAL, does not block the writer.
2. **Rejected:** the backup API (needs `unsafe` FFI through `lock_handle().as_raw_handle()`, or a second SQLite crate). File copy while open (corrupting). `serialize()` (whole DB in RAM; only for small worlds).
3. **Rewrite:** a `world_meta` marker with a frozen removal set, the backup path and a cursor. Byte-sized keyset batches, each `BEGIN IMMEDIATE … COMMIT` advancing the cursor. Palette pre-check and writing only changed rows. `chunk_edits.block/second` fixed by one idempotent `UPDATE`. Marker deleted last. `wal_checkpoint(TRUNCATE)` at the end. A rerun after a crash resumes and never re-backs-up.
4. **Guards:** free-space check before (vacuumed size + WAL + margin + one batch of WAL), all under `world.lock` before the tick, prune old backups only after success, keep N in config, retry renames on Windows sharing violations.
5. **Tests to write first:**
   - a crash after the backup but before the marker (next open takes a fresh backup; the stale `.tmp` is cleaned up);
   - a crash mid-batch (the resume gives a result identical to an uninterrupted run);
   - a crash after the last batch but before the marker is deleted;
   - a target `.tmp` that already exists;
   - a path with an apostrophe;
   - the backup's `journal_mode` is `delete` and `quick_check` returns `ok`;
   - insufficient space is refused;
   - an unchanged chunk is not rewritten;
   - the removal set is frozen across a pack change between crash and resume.
