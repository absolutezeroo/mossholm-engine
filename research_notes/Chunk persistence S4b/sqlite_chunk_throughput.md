# SQLite (sqlx 0.9.1) schema and throughput for many small compressed chunk blobs

Scope: the `chunk` and `chunk_edits` tables and the read/write paths of `world.sqlite` (step S4b), so that saving every
explored chunk and loading chunks on demand keep up without ever blocking the tick. Extends
`research_notes/Persistence/storage_technology.md` (PRAGMA set, WAL/NORMAL semantics, Luanti/Vintage Story schemas,
sqlx facts): those conclusions are not repeated, only referenced. Research date 2026-12-10. Tags: [primary] official
docs/source, [secondary] third-party write-up, [inference] my reasoning from cited facts, [unverified] not checked this
session.

Project facts read in the repo (2026-12-10, branch `voxel/foundation`) [primary, project]:

- `crates/game_persistence/src/database.rs`: writer pool `max_connections(1)`, never recycled; read-only pool
  (`DEFAULT_READ_CONNECTIONS = 2`); `PAGE_SIZE = 4096`; `auto_vacuum NONE`; WAL; `synchronous` from `Durability`
  (NORMAL default); `mmap_size = 0`; `journal_size_limit` 64 MiB; writes are `begin_with("BEGIN IMMEDIATE")`; close does
  `wal_checkpoint(TRUNCATE)` + `PRAGMA optimize`. `MIN_SQLITE_VERSION = 3.51.3` (WAL-reset fix).
- `crates/game_persistence/src/writer.rs`: one `world-db` thread with a current-thread tokio runtime; `serve()` takes
  one request, **awaits `database.handle(request)` to completion, then the next**; passive checkpoint every 10 s.
  **Consequence [inference]: today a read sent through this queue (even one served by the read pool) waits behind every
  write request queued before it — the read pool brings no concurrency yet.**
- `migrations/20261210120000_world.up.sql`: only `world_meta` and `block_names`, both `STRICT`. No chunk tables yet.

---

## 1. Schema: rowid vs WITHOUT ROWID vs composite key; blob storage vs page size; STRICT; metadata columns; chunk_edits index

### Takeaway
Use a **rowid table with a packed, non-negative `INTEGER PRIMARY KEY`** for `chunk`, metadata columns **before** the
blob column, `STRICT`; with 4 KiB pages a row stays entirely on its leaf page up to ~4 061 bytes of record payload
(≈ 8–9 typical 430 B chunks per page), and a WITHOUT ROWID table would spill every row over ~1 002 bytes to overflow
pages. Use **`WITHOUT ROWID` with `PRIMARY KEY (chunk, seq)`** for `chunk_edits` (tiny rows, composite key: exactly the
documented use case), which makes "all edits of a chunk, in order" one contiguous range scan and a cheap range delete.

### Cited Findings
- Table B-tree leaf cell = varint payload size, varint rowid, local payload, optional 4-byte first-overflow-page
  number. U = usable page size (4096 here, no reserved bytes). Table leaf: **X = U − 35** (max local payload),
  **M = ((U − 12)·32/255) − 23** (min local), **K = M + ((P − M) mod (U − 4))**; if P ≤ X the whole payload is local;
  otherwise K bytes stay local if K ≤ X, else M; "never less than M". — [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- Index B-tree pages (used by WITHOUT ROWID tables): **X = ((U − 12)·64/255) − 23**, M and K as above; WITHOUT ROWID
  tables use "an index b-tree rather than a table b-tree for storage". — [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- Freeblocks need ≥ 4 bytes; fragments on a well-formed page total ≤ 60 bytes; SQLite may defragment a page. —
  [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- WITHOUT ROWID guidance (rows < ~1/20 page, composite/non-integer keys, avoid single INTEGER PK, no large BLOBs) is
  already quoted in `storage_technology.md` §1.2 — [withoutrowid](https://sqlite.org/withoutrowid.html) [primary]
- Luanti current schema: `blocks (x, y, z, data BLOB NOT NULL, PRIMARY KEY (x, z, y))` on a rowid table, read with
  `SELECT data FROM blocks WHERE x = ? AND y = ? AND z = ? LIMIT 1`, written with `REPLACE INTO`; statements prepared
  once and reset after each use. — [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary]
- Vintage Story: `chunk (position integer PRIMARY KEY, data BLOB)`, single packed 64-bit key — quoted in
  `storage_technology.md` §1.1 — [VCDBS wiki](https://wiki.vintagestory.at/Modding:VCDBS_format) [primary-ish]

### Inferences
- **Worked numbers for U = 4096** [inference, arithmetic on the fileformat2 formulas]:
  - Table leaf: X = 4 061, M = 489 (4084·32/255 = 512.5 → 512 − 23). Overflow pages carry U − 4 = 4 092 bytes.
  - A ~430 B compressed chunk + a few small metadata columns ≈ 445–460 B record → whole row on the leaf page. Cell ≈
    record + 1–3 B size varint + rowid varint + 2 B cell pointer ⇒ **~8 rows per full leaf page** (4 088 usable bytes
    after the 8-byte leaf header).
  - A 5 000 B record: K = 489 + (4 511 mod 4 092) = 908 ≤ X → 908 B local + exactly one full overflow page. SQLite's K
    rule sizes the local part so overflow pages are full: a large blob costs ⌈(P − local)/4 092⌉ overflow pages + its
    share of a leaf.
  - Worst case 65 825 B blob (record ≈ 65 840 B): K = 489 + (65 351 mod 4 092) = 4 460 > X → local M = 489 B,
    overflow 65 351 B = **16 overflow pages** (≈ 17 pages, ~68 KiB, per worst-case chunk).
  - Rows between 4 062 and ~4 500 B are the least efficient: a few hundred bytes local, then one almost-full overflow
    page, i.e. 1 leaf slot + 1 page.
  - **WITHOUT ROWID with blobs**: index-page X = 1 002 (4084·64/255 = 1025.0 → 1025 − 23). Any row over ~1 002 B
    spills; e.g. a 1 500 B row keeps M = 489 B local and puts 1 011 B on a whole 4 KiB overflow page (~3 KiB wasted).
    This is a quantitative reason, beyond the doc's advice, to keep `chunk` a rowid table.
- **Key packing**: SQLite varints are 1–9 bytes, 7 bits per byte, and negative integers always take 9 bytes
  [unverified this session; standard varint rule in fileformat2 §"varint"]. Keep the packed key **non-negative**
  (offset-binary, as `storage_technology.md` §1.2 proposes). The generous 21-bit-per-axis layout yields ~63-bit values
  (9-byte varint in every leaf and interior cell); a tight layout (x, z: 12 bits each for ±2 048 chunks; y: 8 bits) fits
  in 32 bits (5-byte varint). The saving (~4 B per cell, ~1 % of a 430 B row) is too small to justify losing headroom;
  keep generous widths unless the S4b bench says otherwise.
- **Key order and locality**: with `x` in the low bits, consecutive x-chunks at the same (y, z) are adjacent in the
  B-tree, so one 4 KiB leaf holds ~8 horizontally adjacent chunks — a view-distance sweep reads each leaf once for ~8
  chunks. Morton interleaving would cluster 2×2×2 cubes instead; row-major is good enough for point loads, and a
  bench can compare both on a recorded flight path.
- **Composite (x, y, z) key** on a rowid table = table B-tree + automatic index B-tree, two B-tree writes per insert
  and one extra B-tree descent per lookup (index then rowid) — Luanti's choice for tooling readability, not speed.
  Optional `x`, `y`, `z` `GENERATED ALWAYS AS (...) VIRTUAL` columns give the readability without the index
  [unverified: generated columns since 3.31.0, not re-read].
- **Column order**: the record stores column values in declaration order, and the local prefix holds the first bytes
  of the record. Put `format`, `codec`, `raw_len`, `revision`, `saved_tick` **before** `data BLOB`: reading metadata
  (or checking existence) of a large chunk then never touches its overflow pages. Small integers are cheap: 0 and 1
  use zero-byte serial types, values < 128 one byte [unverified detail of serial types 8/9, from fileformat2 record
  format, not re-quoted]. Keeping the codec/format in columns (decided earlier) costs ~3–6 B per row.
- **STRICT**: the project already uses `STRICT`; it only adds type checks on write (no storage change) [unverified
  this session: stricttables.html not re-read]. Use `data BLOB NOT NULL`, `INTEGER NOT NULL` elsewhere (also helps
  sqlx nullability inference, see `storage_technology.md` §2.1).
- **Proposed `chunk`** [inference]:
  ```sql
  CREATE TABLE chunk (
      key        INTEGER PRIMARY KEY,          -- packed ChunkPos, offset-binary, >= 0
      format     INTEGER NOT NULL,             -- chunk encoding version
      codec      INTEGER NOT NULL,             -- 0 = none, 1 = zstd, ...
      raw_len    INTEGER NOT NULL,             -- decompressed length, bound before decompression
      saved_tick INTEGER NOT NULL,             -- edits with tick <= saved_tick are folded in
      data       BLOB    NOT NULL              -- last column: metadata stays in the local prefix
  ) STRICT;
  ```
- **Proposed `chunk_edits`** [inference]:
  ```sql
  CREATE TABLE chunk_edits (
      chunk  INTEGER NOT NULL,                 -- same packed key as chunk.key, no FOREIGN KEY
      seq    INTEGER NOT NULL,                 -- monotonic per world (or tick << k | index in tick)
      tick   INTEGER NOT NULL,
      local  INTEGER NOT NULL,                 -- packed LocalPos
      block  INTEGER NOT NULL,                 -- BlockId
      PRIMARY KEY (chunk, seq)
  ) STRICT, WITHOUT ROWID;
  ```
  Rows are ~20–30 B (≪ 1/20 page) with a composite key: the documented sweet spot. Load = `SELECT ... WHERE chunk = ?
  ORDER BY seq` (contiguous range, no extra index); checkpoint = `DELETE FROM chunk_edits WHERE chunk = ?1 AND seq <=
  ?2` in the same transaction as the blob upsert. The alternative (rowid table keyed by a global `seq`, appended at the
  right edge, plus an index on `(chunk, seq)`) writes two B-trees per edit; with dozens of edits per tick either is
  cheap, but the WITHOUT ROWID form reads better on load. **No FOREIGN KEY to `chunk`**: a generated chunk may be edited
  before its first blob is saved, so an edit row legitimately exists without a `chunk` row.

### Gaps
- No public measurement of SQLite page fill for random-key inserts of ~450 B rows; the ~8 rows/page figure is arithmetic,
  real fill after random inserts is lower (see §6). `sqlite3_analyzer` on a bench database would give the exact figure.
- Whether the bundled libsqlite3-sys 0.40.0 build enables `SQLITE_ENABLE_DBSTAT_VTAB` (for an in-app fill report) was
  not checked.

---

## 2. Write throughput: batching, NORMAL vs FULL, UPSERT vs REPLACE, sqlx statements, WAL growth

### Takeaway
At hundreds to ~2 000 chunk saves/s the limits are not SQLite's insert rate (tens of thousands of small-row inserts/s
per connection) but **commits/s under `synchronous=FULL` on slow storage** and **writer-lock hold time** for the tick's
edit batches. Batch chunk saves into transactions of a bounded size (e.g. ≤ 64 chunks or ≤ 256 KiB, config), use one
cached `INSERT ... ON CONFLICT(key) DO UPDATE` per chunk (not `REPLACE`, not variable-arity multi-row inserts), and fold
the edit-journal delete into the same transaction.

### Cited Findings
- Single-row commits in a tight loop, one writer, 200 000-row table: **~63 849 commits/s WAL+NORMAL, ~7 742 WAL+FULL,
  ~992 rollback-journal default** (hardware not given in the snippet). — [levelup.gitconnected.com, "SQLite in default
  mode starved my readers…"](https://levelup.gitconnected.com/sqlite-in-default-mode-starved-my-readers-and-wal-mode-had-its-own-trap-2f02d8b3dc82)
  [secondary; read through a search summary only, member-only article, numbers not re-read in full]
- Another 10 000 autocommitted inserts: ~442 inserts/s WAL+FULL vs ~33 135 WAL+NORMAL, no hardware/version given —
  already cited in `storage_technology.md` §1.4 [secondary].
- Rotating disk ceiling ≈ 60 transactions/s ("2 rotations per transaction" at 7 200 rpm); ~10 000 TPS for a single
  modern SSD — an SQLite forum regular's estimate, not a measurement (2020-04). — [SQLite forum: WAL mode speed vs
  normal](https://sqlite.org/forum/forumpost/c294a22f06) [secondary, estimate]
- fsync on SSDs ~200–300 calls/s in one 2014 report; `FlushFileBuffers` is the Windows equivalent; Windows sync timings
  are described as erratic. — [Ayende, Some notes about fsync](https://www.ayende.com/blog/164482/some-notes-about-fsync),
  [OpenLDAP list](https://lists.openldap.org/hyperkitty/list/openldap-bugs@openldap.org/thread/CDA5BC6JRROJU4DKRWOOHTJSB5RK3XX7/) [secondary, old]
- 100 M small rows (MacBook Pro 2019, i5, SSD, `journal_mode=OFF`, `synchronous=0`, 2021): **rusqlite per-row
  ~3 min; rusqlite with a reused prepared statement ~1 min (~0.6 µs/row); prepared + batches of 50 ~34 s; sqlx (async)
  per-row ~14 min (~8.4 µs/row)**; `:memory:` saved only ~2 s, i.e. CPU per statement dominated. — [avi.im, Towards
  inserting 1B rows in SQLite](https://avi.im/blag/2021/fast-sqlite-inserts/) [secondary, measured; sqlx version of 2021,
  i.e. before the current worker-thread driver]
- fasterthanfs write test: 10 000 random 10 KB blobs overwritten in place, by default all in **one transaction**;
  writes are 5–15× slower than reads on all systems; SQLite much faster than direct file writes on Windows with
  anti-virus on; SQLite 3.19/3.20, 2017, 4 KiB pages. — [fasterthanfs](https://sqlite.org/fasterthanfs.html) [primary]
- UPSERT: `ON CONFLICT ... DO UPDATE` makes the INSERT "behave as an UPDATE or a no-op"; `excluded.` refers to the
  would-be-inserted row; `INSERT ... SELECT` needs a `WHERE` (e.g. `WHERE true`) to disambiguate `ON`; added in 3.24.0
  (2018-06-04), multiple `ON CONFLICT` clauses since 3.35.0. — [lang_upsert](https://sqlite.org/lang_upsert.html) [primary]
- `REPLACE`: "deletes pre-existing rows that are causing the constraint violation" before inserting; delete triggers
  fire only if recursive triggers are enabled; the update hook is not invoked for rows it deletes and the change counter
  is not incremented ("might change in a future release"). — [lang_conflict](https://sqlite.org/lang_conflict.html) [primary]
- sqlx `Query::persistent`: default `true`, "the statement will get prepared once and cached to the connection's
  statement cache"; `false` closes it after execution. — [Query docs 0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/query/struct.Query.html) [primary]
- sqlx `statement_cache_capacity`: LRU, "The default cache capacity is 100 statements". —
  [SqliteConnectOptions 0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/sqlite/struct.SqliteConnectOptions.html) [primary]
- sqlx `QueryBuilder::push_values`: "you may want to call `.persistent(false)` after `.build()` to avoid filling up the
  connection's prepared statement cache"; SQLite bind limit "32766 (configurable by `SQLITE_LIMIT_VARIABLE_NUMBER`)",
  999 before 3.32.0; exceeding it "may panic … or trigger a database error". —
  [QueryBuilder 0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/query_builder/struct.QueryBuilder.html) [primary]
- WAL growth: default checkpoint at 1 000 pages; checkpoints "slower than write transactions"; the WAL grows without
  bound if auto-checkpoint is disabled, under **checkpoint starvation** (always at least one active reader), or with
  very large write transactions (cannot reset mid-transaction). — [wal](https://sqlite.org/wal.html) [primary]

### Inferences
- **Per-chunk write cost** [inference, to be measured in the S4b bench]: one upsert = one sqlx command round trip to
  the writer's worker thread (single-digit µs; the 2021 sqlx figure of ~8 µs/row is an upper bound from an older
  driver) + B-tree descent and leaf insert (~µs, interior pages cached) + copying ~460 B into a dirty page. Even at
  2 000 chunks/s that is ≲ 20–40 ms of writer time per second (2–4 % busy). **SQLite and sqlx are not the bottleneck
  at this rate; I/O and commit policy are.**
- **WAL bytes per saved chunk**: a WAL frame is a whole page. Explored chunks arrive in spatially clustered but not
  sorted key order; within one transaction each touched leaf page is written once, so a batch of 64 chunks from one
  area dirties roughly 64/8 to 64 leaf pages (8–64 × 4 KiB = 32–256 KiB). Worst case 1 page per chunk: 2 000
  chunks/s ⇒ ~8 MB/s into the WAL and the same again at checkpoint into the DB file — fine on any SSD, significant on
  an HDD (checkpoint writes are in page order, which helps). Sorting each batch by key before inserting maximizes the
  number of chunks per dirtied leaf.
- **Auto-checkpoint cadence** at that rate: 1 000 pages ≈ 4 MiB ⇒ an auto-checkpoint every ~0.5–2 s, run by the
  committing (writer) connection on its sqlx worker thread: it delays the next write request by the checkpoint's
  duration (tens of ms with an fsync under NORMAL), never the tick, as long as the request queue has room. Keep the
  existing 10 s passive checkpoint for quiet periods; `wal_autocheckpoint` can stay at 1 000 (raising it only helps
  when the same pages are rewritten, not for fresh chunks).
- **NORMAL vs FULL**: in WAL+NORMAL a commit does no fsync, so commits/s are not the limit (tens of thousands/s). In
  WAL+FULL every commit fsyncs: ~0.1–2 ms on SSDs, ~16 ms on a 7 200 rpm HDD. With 30 tick transactions/s **plus**
  separate chunk-batch transactions, FULL on an HDD (≈ 60 TPS ceiling) is at saturation. Policy: count commits, not
  rows — on `Durability::Full`, merge chunk saves into the tick's transaction or cap chunk-batch commits to a few per
  second (config).
- **Batch size**: bounded both ways. Too small = more commits (matters under FULL, and per-commit WAL header/frame
  overhead). Too large = the writer lock (and therefore the next tick's edit transaction) waits for the whole batch,
  and the WAL cannot reset while it runs. A batch of 64 × ~460 B at ~10–30 µs per row holds the lock ~1–2 ms; 1 000
  chunks ~10–30 ms (≈ one tick). Proposed config: `chunk_save_batch_max_chunks` 64, `chunk_save_batch_max_bytes`
  256 KiB, plus "flush now" for shutdown/pause.
- **UPSERT, not REPLACE**: `INSERT INTO chunk (...) VALUES (...) ON CONFLICT(key) DO UPDATE SET format = excluded.format,
  ..., data = excluded.data` updates the row in place. `REPLACE` (Luanti's choice) deletes then re-inserts: two B-tree
  operations, freed overflow chains re-allocated, and FK/trigger side effects that differ from a plain update. A
  stale-write guard is free with UPSERT: `... DO UPDATE SET ... WHERE excluded.saved_tick >= chunk.saved_tick` (the
  single writer already orders requests, but the guard makes a reordered or duplicated save harmless). For the first
  save of a freshly generated chunk the same statement serves.
- **One statement per row vs multi-row `QueryBuilder`**: a variable row count produces a distinct SQL text per count, i.e.
  cache churn in the 100-entry LRU (or re-preparing with `persistent(false)` every time). Multi-row VALUES only saves
  command round trips (~µs each), not B-tree work, and the blob bytes are copied either way. Recommendation: one cached
  upsert per chunk inside the batch transaction; if profiling ever shows round trips matter, use a **fixed** arity (e.g.
  16 rows) for full chunks of the batch and the single-row statement for the remainder — at most two cached
  statements. 6 columns × 16 rows = 96 binds, far below 32 766.
- **Per tick edit journal**: one `BEGIN IMMEDIATE` transaction per tick with one cached `INSERT INTO chunk_edits` per
  edit; edits are tens per tick, i.e. sub-millisecond. Keep tick-edit transactions separate from chunk batches unless
  running under FULL on slow disks (see above), so a big chunk batch never delays a tick's edits by more than its
  bounded duration.

### Gaps
- **No measured Windows/NTFS numbers** for WAL commits or for small-blob batched inserts were found; and no batched
  (e.g. 64 rows/transaction) blob benchmark on current SQLite. The S4b bench must measure: chunks/s and p99 transaction
  time for batch sizes 1/16/64/256 under NORMAL and FULL, on the dev machine's SSD (and an HDD if available).
- The levelup.gitconnected numbers could not be read beyond the search summary (paywalled).
- No current (sqlx 0.9) per-statement overhead figure for the SQLite worker thread was found; the 2021 avi.im number
  predates the current driver.

---

## 3. Read throughput: point lookups, batching, mmap, cache_size, coexistence with the writer

### Takeaway
Point lookups by rowid are cheap (B-tree depth ~3 for a million chunks, interior pages always cached); thousands per
second are well within reach of 2 read connections on an SSD **once loads stop going through the writer's serial
request loop**. Batch keys per round trip with `json_each` (or a fixed-arity `IN`), sorted by key; `carray` is not
usable from sqlx. Raise `cache_size` on the read connections rather than enabling mmap; keep read transactions to a
single short statement so checkpoints are never starved.

### Cited Findings
- WAL readers record an "end mark" (last valid commit in the WAL) at the start of a read transaction; it is fixed for
  the transaction, so each read sees one consistent snapshot; a checkpoint cannot advance past the end mark of any
  active reader. — [wal](https://sqlite.org/wal.html) [primary]
- "read performance deteriorates as the WAL file grows in size"; the wal-index helps but does not remove the cost. —
  [wal](https://sqlite.org/wal.html) [primary]
- mmap: can be faster (no kernel→user copy) and may use less RAM; "Performance does not always increase"; mostly
  a benefit for queries, not writes; an I/O error on a mapped file "cannot be caught"; default `mmap_size` 0;
  **"Windows is unable to truncate a memory-mapped file"** (VACUUM/auto_vacuum shrink silently fail; space reused
  later). — [mmap](https://sqlite.org/mmap.html) [primary]
- `carray` is built into the amalgamation since 3.51.0 but "disabled by default and does not function unless SQLite is
  compiled with -DSQLITE_ENABLE_CARRAY"; binding needs `sqlite3_carray_bind()` or `sqlite3_bind_pointer()` (a C
  pointer), which sqlx's bind API does not offer. — [carray](https://sqlite.org/carray.html) [primary]; sqlx binding
  surface [inference]
- Luanti reads one block per statement (`SELECT data FROM blocks WHERE … LIMIT 1`) with a statement prepared once and
  reset after each use; no batching. — [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary]
- fasterthanfs: reading 100 000 random 10 KB blobs from SQLite is ~35 % faster than files on Linux and ~5× on Windows
  10 (2017, SSD, 4 KiB pages) — already in `storage_technology.md` §1.3 — [fasterthanfs](https://sqlite.org/fasterthanfs.html) [primary]
- sqlx executes a query by sending one command to the connection's worker thread over a bounded flume channel; rows
  stream back on a per-query bounded channel; no further command round trips per row. —
  [worker.rs (main)](https://raw.githubusercontent.com/launchbadge/sqlx/main/sqlx-sqlite/src/connection/worker.rs) [primary]

### Inferences
- **Lookup cost**: 1 M chunks at ~8/leaf ≈ 125 000 leaf pages; table interior cells are ~8–14 B (4-byte child + rowid
  varint + pointer) so fanout ≈ 300–500 ⇒ depth 3 (root, one interior level, leaf). Interior pages total ~250–400
  pages (~1–1.6 MiB) and stay in every connection's page cache. A cached hit is: one sqlx round trip + 3 page lookups
  + copying ~430 B out (plus overflow pages for big chunks) — order of 10–30 µs [inference, to measure]. 2 000
  lookups/s ≈ 20–60 ms of worker time per second across the pool.
- **Cold reads**: a miss in both SQLite's and the OS page cache costs one random 4 KiB read: ~10–100 µs on NVMe,
  ~100 µs SATA SSD, **5–10 ms on an HDD** [inference, generic device figures, not sourced here]. HDD ⇒ ~100–200 cold
  chunk loads/s per connection at best, mitigated by ~8 chunks per leaf and spatial key order. Document "SSD
  recommended for large view distances" rather than engineering for HDD.
- **Batching**: one statement for many keys,
  `SELECT key, format, codec, raw_len, saved_tick, data FROM chunk WHERE key IN (SELECT value FROM json_each(?1))`
  with `?1` a JSON array text of keys — a single cached statement text whatever the count, one round trip. SQLite
  turns `rowid IN (subquery)` into a seek per key [inference from SQLite's IN optimization, not re-read]; `json_each`
  is built in since JSON became default in 3.38.0 [unverified this session]. Alternative: a fixed-arity
  `key IN (?1, …, ?32)` padded with an impossible key (e.g. −1, never stored since keys are ≥ 0), cached once.
  Sort the batch by key so leaf pages are visited in order. Batching mainly saves round trips and read transactions
  (each statement in autocommit = one WAL read transaction / end-mark acquisition), which also helps checkpoints.
- **Concurrency fix (most important for S4b)** [inference from `writer.rs`]: chunk loads must not go through the
  serial `serve()` loop. Options: (a) a separate bounded **load queue** served by `read_connections` concurrent tasks
  (`tokio::spawn` / `JoinSet` on the same current-thread runtime: the SQLite work itself runs on sqlx's per-connection
  worker threads, so two readers really run in parallel with the writer); (b) a second thread for loads. Either way,
  replies go back on a bounded queue drained once per tick, never awaited by the tick (INV-09).
- **Read-your-writes hazard**: a read-pool connection sees only committed data. A chunk unloaded with a save still
  queued (or in an uncommitted batch) and then reloaded would come back stale or missing. The server must keep
  "save pending" chunks in memory (write-behind map keyed by `ChunkPos`, removed when the save's reply arrives) and
  serve reloads from it before asking the DB. Same for edits journaled but whose tick transaction has not committed.
- **Page cache**: SQLite's default cache is ~2 MiB per connection (`cache_size = -2000`) [primary default, cited in
  `storage_technology.md` §1.6]. With `mmap_size = 0`, every page not in that cache is a `ReadFile` syscall served by the
  OS cache (µs). Proposed config: `cache_size` for read connections, e.g. 32–64 MiB each (2 readers ⇒ ≤ 128 MiB),
  writer default or ~16 MiB; measure hit rate in the bench before raising further.
- **mmap**: keep 0 (project decision for corruption safety). If the bench shows syscalls dominating reads, the only
  candidate is mmap on the **read-only** connections (stray writes through a read-only mapping are impossible) — but
  the I/O-error-crash and Windows-truncation caveats remain; low priority.
- **Checkpoint starvation**: point lookups are microsecond transactions, so the 10 s PASSIVE checkpoint normally
  completes. Under continuous overlapping loads from 2 readers there may be no instant without an active reader; the
  passive checkpoint still copies frames up to the oldest end mark, but the WAL cannot restart from the beginning.
  Mitigations: batch loads (fewer, shorter read transactions), never hold a read transaction across an `.await` on
  anything but the query itself (`fetch_optional`/`fetch_all`, not a long `fetch` stream or explicit `BEGIN` on a reader),
  log WAL size after each periodic checkpoint (`PRAGMA wal_checkpoint` returns log/checkpointed frame counts), and keep
  `journal_size_limit`.

### Gaps
- No measured numbers found for SQLite point-lookup rates of ~0.5 KB blobs through sqlx (or rusqlite) on Windows; the
  bench must produce them (hits/s and p99 per batch size, warm vs cold cache).
- `json_each` vs fixed-arity `IN` vs individual lookups: no public comparison found.

---

## 4. "Does this chunk exist on disk?": in-memory set vs querying

### Takeaway
Don't keep a separate existence set: **make "load" the existence check** — one lookup that returns the blob or nothing,
then generate on nothing (Luanti's design). A miss costs about the same B-tree descent as a hit, and a startup key scan
of a rowid table reads every leaf page (≈ the whole small-chunk dataset). If an existence answer without a load is ever
needed (e.g. a map tool), keep a compact per-region summary instead.

### Cited Findings
- Luanti's map database has no in-memory set of existing blocks and no "block exists" query; `loadBlock` runs the read
  statement and, when no row comes back, clears the output and returns (no error); the caller then generates. A
  `SELECT x, y, z FROM blocks` list statement exists for whole-map tools. —
  [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary];
  older emerge code: check memory, then "load from disk", then generate —
  [Minetest mirror commit](https://code.moparisthebest.com/moparisthebest/minetest/commit/6d4e7f223a8d79d820546ad750448ee4ecbb1e55) [secondary, old code]
- Rowid table leaf cells hold the rowid **and** the local payload together; there is no separate structure with only
  keys. — [fileformat2](https://sqlite.org/fileformat2.html) [primary]

### Inferences
- **Memory for 1 M keys** [inference, arithmetic]: `HashSet<u64>` (hashbrown, 8 B + 1 control byte per bucket, max load
  7/8, power-of-two capacity) needs 2^21 buckets for 1 M entries ⇒ ~19 MiB; a sorted `Vec<u64>` ~8 MiB; a fixed bitmap
  over the whole world (2 048 × 2 048 columns × 32 vertical chunks = 134 M bits) ~16 MiB whatever the count. All are
  affordable on a server; memory is not the argument.
- **Startup cost is**: `SELECT key FROM chunk` on a rowid table walks all leaf pages, which here contain the inline
  blobs: 1 M chunks ≈ 0.5–0.6 GB read (overflow pages skipped) — seconds on SSD, much longer on HDD, every start.
  A covering index on `key` alone is impossible for the rowid itself [inference].
- **Query-on-demand cost**: a miss descends to the leaf where the key would be; that leaf usually holds the explored
  neighbours and is likely cached; for virgin terrain far from anything saved, the leaf is at the B-tree edge, also hot.
  So misses are as cheap as hits and need no extra machinery. With batching (§3), one round trip answers "these 32
  keys: here are the 20 that exist".
- **Ordering hazard**: deciding "absent ⇒ generate" from the read pool is only correct if no save of that chunk is
  pending (see the write-behind map in §3): check memory (loaded + save-pending) first, then the DB, then generate.
- If a cheap existence map is wanted later (world map UI, pruning tools): a `chunk_region` table with one row per
  16×16-column region and a bitmask blob, updated in the same transaction as the chunk upsert, loads in milliseconds.
  Not needed for S4b.

### Gaps
- Vintage Story's load path (whether it keeps a set of saved chunk positions) is not public; not found.
- No measurement of SQLite miss-lookup latency vs hit latency; inferred from the B-tree structure.

---

## 5. sqlx 0.9 specifics: worker threads, overhead, options, when rusqlite would be faster

### Takeaway
sqlx 0.9.1 runs **each SQLite connection on its own OS thread**, talking over bounded flume channels: every
query/execute is one channel round trip, begin/commit/rollback a two-step handshake. That overhead (µs per statement) is
irrelevant at our ~thousands of statements/s; rusqlite on a plain thread would be ~5–10× cheaper per statement in old
measurements, which only matters beyond ~50 000 statements/s. Stay on sqlx; set the few options below.

### Cited Findings
- "Each SQLite connection has a dedicated thread"; commands go over `flume::bounded(params.command_channel_size)`;
  `execute` opens a per-query bounded channel and streams rows back; `prepare`/`ping`/`clear_cache` are one-shot
  commands; `begin`/`commit`/`rollback` use `oneshot_cmd_with_ack` (reply released only after the caller acks);
  `start_rollback` (drop) is fire-and-forget; `Command::Execute` carries `persistent: bool` and `limit`; a TODO proposes
  a thread pool per pool of connections (no shared pool today). —
  [worker.rs (main)](https://raw.githubusercontent.com/launchbadge/sqlx/main/sqlx-sqlite/src/connection/worker.rs) [primary]
- `SqliteConnectOptions` 0.9.1: `statement_cache_capacity` (LRU, default 100); `optimize_on_close` ("Not enabled by
  default", takes an analysis limit); `analysis_limit` (no default, SQLite recommends 400); `command_buffer_size`
  (commands buffered before backpressure); `row_buffer_size` (rows buffered for the caller; worker throttled when the
  caller falls behind); `thread_stack_size` ("advanced", default std ~2 MB); `thread_name`; `serialized` default
  `false` = `OPEN_NOMUTEX` ("significant performance penalty" if true); `shared_cache` off by default; `pragma(k, v)`;
  `journal_mode` unset by default; `locking_mode` NORMAL default. —
  [SqliteConnectOptions 0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/sqlite/struct.SqliteConnectOptions.html) [primary]
- CHANGELOG 0.9.0/0.9.1: no SQLite performance or worker-thread entries; 0.9.1 adds `thread_stack_size` (#4080);
  0.8.4 "stop sending rows after first error" (#3700). —
  [CHANGELOG](https://raw.githubusercontent.com/launchbadge/sqlx/main/CHANGELOG.md) [primary; first 100 000 characters read]
- Issue #833 "Sqlite backend status" (2020-11): maintainer abonander (2021-11-10): poor performance is "likely the high
  overhead involved in communicating with the backend worker thread"; the reporter moved to PostgreSQL; a driver
  rearchitecture was announced; issue closed 2021-11-10. — [sqlx #833](https://github.com/launchbadge/sqlx/issues/833) [primary, old]
- 2021 measurement: sqlx per-row inserts ~4.7× slower than rusqlite per-row and ~14× slower than rusqlite with a reused
  prepared statement (100 M rows, PRAGMAs off). — [avi.im](https://avi.im/blag/2021/fast-sqlite-inserts/) [secondary]
- Pool contention footgun (many writer connections) and the 60 061 rows/s single-writer figure are in
  `storage_technology.md` §1.4/§2.3 — [emschwartz.me](https://emschwartz.me/psa-write-transactions-are-a-footgun-with-sqlx-and-sqlite/) [secondary]
- The sql-middleware project has criterion harnesses comparing rusqlite and sqlx single-row lookups, but its docs page
  carries no numbers (results live in separate files not read). —
  [sql-middleware Benchmarks.md](https://docs.rs/crate/sql-middleware/0.8.1/source/docs/Benchmarks.md) [secondary, no data]

### Inferences
- **Thread model in practice**: today = `world-db` thread + 1 writer worker + 2 reader workers (+ any pool
  reconnects). Real parallelism comes from the worker threads, so a current-thread tokio runtime is enough as long as
  several queries are in flight at once (spawned tasks), which the current serial `serve()` loop does not do (§3).
- **Per-statement overhead budget**: even at 10 µs per round trip, 2 000 saves + 2 000 loads per second ≈ 40 ms of
  thread time per second spread over 3 workers. Not worth leaving sqlx (and losing `migrate!`, `#[sqlx::test]`,
  compile-time checks) unless the bench shows > ~20 % of a core in channel overhead.
- **Options to set** [inference]:
  - Leave `statement_cache_capacity` at 100 (we will have < 30 distinct statements); keep every hot statement
    `persistent(true)` (default) and constant-text (no variable-arity SQL, see §2).
  - Keep `serialized(false)`, `shared_cache` off.
  - `row_buffer_size`: irrelevant for point lookups; for batched `json_each` loads of up to ~64 rows the default is
    fine [default value not documented on the page — unverified].
  - `optimize_on_close` with `analysis_limit(400)` on the writer only — or keep the explicit `PRAGMA optimize` already
    in `Database::close` (same effect; do not do both).
  - Per-connection `cache_size` via `.pragma("cache_size", "-65536")` on readers (config).
  - Decode the blob as `Vec<u8>` (owned); `&[u8]` borrows from the row and still needs the row alive. sqlx copies the
    column value out of SQLite into its row object [unverified: implementation detail], so a load costs ~2 copies of
    ~430 B: negligible.
- **When rusqlite would be faster**: synchronous calls without channel hops, `prepare_cached`, borrowed blob access
  (`get_ref`) and incremental blob I/O; worth it only for bulk tools (world import/export, offline recompression of
  millions of chunks) where per-statement cost dominates. Such a tool could use rusqlite in a separate binary
  (libsqlite3-sys version ranges overlap, per `storage_technology.md` §2.4).

### Gaps
- No current benchmark of sqlx 0.9 SQLite per-query latency vs rusqlite was found (searched: GitHub issues, diesel
  metrics README — numbers only as SVG/CSV on its `results` branch, not read; sql-middleware docs — no numbers).
- The default values of `command_buffer_size` and `row_buffer_size` are not stated on docs.rs.

---

## 6. Disk size: page fill, fragmentation, VACUUM/auto_vacuum, expected size per 10 000 chunks

### Takeaway
At ~430 B per chunk, expect **~5–7 MB per 10 000 generated chunks** (≈ 0.5–0.7 GB per million) including B-tree slack;
large edited chunks cost whole overflow pages (a 65 KB worst case ≈ 17 pages ≈ 68 KiB). With `auto_vacuum = NONE`, freed
pages are reused; offline `VACUUM INTO` gives compact backups.

### Cited Findings
- Overflow and local-payload rules, freeblocks, ≤ 60 fragment bytes per page — [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- On Windows a memory-mapped file cannot be truncated, so VACUUM/auto_vacuum shrinking silently fails with mmap on;
  space is reused later. — [mmap](https://sqlite.org/mmap.html) [primary]
- `auto_vacuum` NONE vs FULL/INCREMENTAL, `VACUUM` needs up to 2× free space, `VACUUM INTO` — already in
  `storage_technology.md` §1.6 — [pragma](https://sqlite.org/pragma.html), [lang_vacuum](https://sqlite.org/lang_vacuum.html) [primary]

### Inferences
- **Size per 10 000 chunks at 430 B average** [inference, arithmetic]: ~460 B per cell incl. pointer and metadata ⇒
  4.6 MB at 100 % page fill; B-trees filled by keys in random order typically settle near ~70 % fill (classic B-tree
  result, not SQLite-specific — unverified for SQLite's balancer, which packs pages fully for strictly increasing
  keys) ⇒ ~6.6 MB. Exploration order is partly sequential (x-runs along a flight path), so real fill is likely between
  the two. Plus interior pages (< 1 %) and `chunk_edits` (~30 B per pending edit, deleted at each checkpoint).
- **Distribution matters more than the mean**: if, say, 5 % of chunks are > 4 061 B (edited, complex surface), each
  costs 1 + ⌈overflow/4 092⌉ pages; 500 chunks × ~3 pages ≈ 6 MB, as much as the other 9 500. The bench should report
  the compressed-size histogram, not only the mean.
- **Page size 8 KiB?** Local limit would become 8 157 B (X = U − 35), so chunks up to ~8 KB stay on one page, but
  every small row change (items, meta, edits) and every WAL frame doubles. With a 430 B mean, 4 KiB stays the right
  choice (consistent with the `PAGE_SIZE` doc comment); revisit only if the size histogram has a heavy 4–8 KB tail.
- **Fragmentation**: chunk rewrites change blob size; a grown row that no longer fits splits its leaf, a shrunk one
  leaves a freeblock; overflow chains are freed and reallocated on update. Freed pages go on the freelist and are reused
  (no file shrink with `auto_vacuum = NONE`). Expose `PRAGMA page_count` / `freelist_count` in server metrics; an
  offline maintenance command (`VACUUM INTO` a new file, then swap) restores locality and fill. Since chunks are
  almost never deleted, freelist growth should stay small [inference].
- **Compression interplay**: a shared zstd dictionary (noted in `storage_technology.md` §3) shrinks small blobs most
  — at a 430 B mean, a 20–40 % gain would move ~2 more chunks into each leaf page; measure before adopting
  [inference].

### Gaps
- No public measurement of SQLite B-tree fill factor for random-order inserts of ~450 B rows; `sqlite3_analyzer` on the
  bench database would give the exact "average fanout"/"bytes of unused space" per table.
- Expected share of chunks over 4 KB in real play is unknown until edited worlds exist.

---

### Sources consulted that yielded no usable data
- [pascalporedda/sqlite-sqlx-rs-benchmark](https://github.com/pascalporedda/sqlite-sqlx-rs-benchmark): targets only, no
  measurements.
- [diesel-rs/metrics](https://github.com/diesel-rs/metrics): results only as plots/CSV on a `results` branch (not read).
- bnm3k.github.io "750 to 25 000 writes per second": 404 at fetch time.
