# In-memory existence indexes and negative-lookup filters for the `chunk` table

Scope: should step S4b-5 ("load before generate") answer "is chunk C on disk?" from memory, and if so, with which
structure, which persisted source and which consistency rule. Context that is not repeated here:
`reports/Chunk persistence S4b.md` (pending-save map, lookup order memory → pending → acquiring → DB → generate),
`reports/Chunk loads and server shutdown.md`, and `research_notes/Chunk persistence S4b/sqlite_chunk_throughput.md`
§3–§4. §4 of that file recommended no existence set ("the load is the existence check"). These notes revisit the
question now that an index is proposed, and add numbers.

Tags: **[primary]** official docs, source code or paper; **[secondary]** a third party reporting; **[inference]** my
own derivation from the cited facts or from repo code; **[unverified]** recalled or not re-read this session.
Repo facts were read on 2026-12-11 from branch `voxel/foundation` (commit 45ed8b3).

Repo facts used throughout [primary, repo]:
- `ChunkKey` (`crates/game_persistence/src/chunk/key.rs`) packs x, z, y with 21 bits each and offset 2^20 (offset
  binary): `key = (x+2^20) << 42 | (z+2^20) << 21 | (y+2^20)`. For every in-world chunk the x field is about 2^20,
  so **every key is about 2^62**.
- The world is ±1,024 chunks on x and z (`world/tests.rs` checks that `(1023, 15, -1024)` is in and `(1024, …)` out)
  and 32 vertical levels (y in −16..=15). The universe is 2,048 × 2,048 × 32 = **2^27 = 134,217,728 positions**.
- Checkpoints are written with `INSERT INTO chunk … ON CONFLICT (key) DO UPDATE SET …`
  (`crates/game_persistence/src/database/chunks.rs:88`), in the tick's transaction (S4b-2/S4b-4).

---

## 1. Design options and their trade-offs

### Takeaway
Because the world is **bounded to 2^27 positions**, an exact in-memory bitmap costs at most **16 MiB** (exactly
2^24 bytes) whatever the number of saved chunks. That beats every probabilistic filter once a world holds more than
~14 M chunks, and it has no false positives. Below that it is still cheap, and it can be allocated per region. Filters
(Bloom, xor, binary fuse, Ribbon) are built for **unbounded** key spaces and for LSM trees, where a lookup would touch
many files. Neither applies here. The real choice is the **persisted source** of the bitmap and how it stays exact:
(e) a covering index on `chunk`, which the engine maintains, (a) a compact side table kept by a trigger, or (b)
region bitmap rows, which are fastest to read at start-up but maintained by the application. Option (f), no index,
remains viable: its cost is one read-queue hop of latency per miss, not I/O.

### Cited Findings

**SQLite storage facts (apply to a, b, e, f)**
- A varint is 1–9 bytes; the first eight bytes carry 7 bits each and the ninth carries 8. — [SQLite file format](https://sqlite.org/fileformat2.html) [primary]
- Table B-tree leaf cell = payload-size varint, **rowid varint**, payload, optional 4-byte overflow page number.
  Interior cell = 4-byte child page number + rowid varint. Page header: 8 bytes for a leaf, 12 for an interior page,
  then a 2-byte cell pointer per cell. — [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- An INTEGER PRIMARY KEY column "appears in the record as a NULL value" (serial type 0); its value is the B-tree key.
  — [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- Index leaf cell = key-payload-size varint + key record (indexed columns, then the rowid) + optional overflow
  pointer. — [fileformat2](https://sqlite.org/fileformat2.html) [primary]
- Every index entry ends with the rowid: "the indexed columns are added in front of the rowid". With a covering index,
  "SQLite never needs to consult the original table". — [SQLite query planner §1.6–1.7](https://sqlite.org/queryplanner.html) [primary]
- A rowid lookup costs time "proportional to logN". — [queryplanner §1.2](https://sqlite.org/queryplanner.html) [primary]
- WITHOUT ROWID: "avoid creating WITHOUT ROWID tables with single-column PRIMARY KEYs of type INTEGER", because
  "ordinary rowid tables will run faster in that case". The space gain (up to "about half") applies to non-integer or
  composite keys, with rows under ~1/20 of a page. — [WITHOUT ROWID](https://sqlite.org/withoutrowid.html) [primary]
- Full-scan throughput: on Windows 10 with an NVMe SSD and 4 KiB pages, `SELECT sum(1)` over a 132 GB table with
  ~1.2 KB rows read **~370 MB/s** (350–400 MB/s), CPU-bound on one thread at 3.9 GHz. `cache_size`, read-only and
  immutable mode made no difference; 64 KiB pages + VACUUM reached ~900 MB/s. Forum users, not SQLite developers,
  December 2021. — [SQLite forum thread](https://sqlite.org/forum/info/2ea98e5e6cffb52e) [secondary]

**Rust crates (versions read on docs.rs, 2026-12-11)**
- `xorf` **0.13.0**: Xor8/16/32 and BinaryFuse8/16/32 (Fuse8/16/32 deprecated), plus `HashProxy`. "It is highly
  recommended to use the `BinaryFuse` family". FPR ≈ 2^−N for an N-bit fingerprint. Filters "are immutable,
  serializable, and guarantee no false negatives". They take **u64 keys only, with no duplicates**: BinaryFuse "can
  fail to construct, but almost always only if they are constructed with duplicate keys". `no_std` with an allocator.
  Has a `DmaSerializable` trait. — [docs.rs/xorf](https://docs.rs/xorf/latest/xorf/) [primary]
- `fastbloom` **0.17.0**: mutable Bloom filter with `insert`, built with `with_false_pos(0.001).items(…)` or
  `with_num_bits(…)`. Also `AtomicBloomFilter` (`&self` methods). Default hasher SipHash-1-3, seeded from
  `thread_rng` under the default `rand` feature, otherwise from foldhash. Optional serde; "serialized filters are
  incompatible with prior versions". Claims "2-20 times faster and magnitudes more accurate" than other Rust Bloom
  crates (vendor claim, Ryzen 9 5900X). — [docs.rs/fastbloom](https://docs.rs/fastbloom/latest/fastbloom/) [primary for API, vendor claim for speed]
- `bloomfilter` **3.0.2**: `Bloom::new_for_fp_rate(n, fp)`, `set`, `check`; ISC licence. The docs page did not show
  its serialization or seeding API. — [docs.rs/bloomfilter](https://docs.rs/bloomfilter/latest/bloomfilter/) [primary, partial]
- `roaring` **0.12.0**: `RoaringBitmap` (u32) and `RoaringTreemap` (u64, "a `BTreeMap` of `RoaringBitmap`s").
  SIMD through `fearless_simd`; supports only the current stable Rust. — [docs.rs/roaring](https://docs.rs/roaring/latest/roaring/), [roaring-rs README](https://github.com/RoaringBitmap/roaring-rs) [primary]
- Roaring format: a 32-bit value splits into a 16-bit key and a 16-bit low part. **Array container** = sorted u16, up
  to 4,096 values (2 B each). **Bitset container** = 8,192 B for 65,536 positions. **Run container** = 2 + 4·runs
  bytes. roaring-rs is listed as a reference implementation of the 32-bit portable format. —
  [RoaringFormatSpec](https://github.com/RoaringBitmap/RoaringFormatSpec) [primary]
- Binary fuse filters use space within **13 %** of the lower bound (8 % with slightly slower queries), against
  **23 %** for xor filters and **44 %** for Bloom filters, and build "more than twice as fast" as xor filters. Graf and
  Lemire, *J. Exp. Algorithmics* 27 (2022). — [arXiv 2201.01174](https://arxiv.org/abs/2201.01174) [primary]

### Inferences

**Option (a): side table `chunk_exists(key INTEGER PRIMARY KEY)`, read fully at start-up** [inference, arithmetic from fileformat2]
- Bytes per row with today's packed key (~2^62, so a 9-byte varint): payload-size varint 1 + rowid 9 + record 2
  (header-size byte + serial type 0) + cell pointer 2 = **14 B**. That gives ~292 rows per 4 KiB leaf (4,088 usable
  bytes). For 1 M keys: ~3,400 full pages ≈ **13.4 MiB**, or ~19 MiB at the ~70 % fill typical of out-of-order inserts
  [inference; fill factor unverified].
- With a **dense side-table key** (x+1024: 11 bits, z+1024: 11 bits, y+16: 5 bits = 27 bits, a 4-byte varint):
  **9 B/row**, ~454 rows/page, 1 M keys ≈ 8.6 MiB (≈ 12 MiB at 70 % fill). The same 27-bit value is the bit index of
  the in-memory bitmap and a valid `u32` for `RoaringBitmap`, so one `region_key()`-style conversion serves all three.
- WITHOUT ROWID brings nothing here: a single INTEGER PRIMARY KEY is the case SQLite advises against, and the entry
  is not smaller (an 8-byte integer in the record instead of the rowid varint).
- Maintenance: one extra B-tree insert per **first** checkpoint, in the same transaction. Either the writer issues
  `INSERT OR IGNORE INTO chunk_exists` next to the upsert, or a trigger does it (§3).
- Start-up: the I/O is small (§4). The cost is the **per-row** path through sqlx: each row crosses the worker
  thread's bounded channel, per the sqlx worker design cited in `sqlite_chunk_throughput.md` §5 [inference;
  per-row cost unmeasured].

**Option (b): per-region bitmap rows in SQLite**
- Proposed region: 32 × 32 columns × 32 levels = 32,768 bits = 4,096 B. **Pitfall**: a 4,096-byte blob plus its record
  header exceeds the 4,061-byte maximum local payload of a 4 KiB leaf (the same limit the migration's comment cites
  for `chunk`). Each region row would therefore spill into an overflow page, so 2 pages per region [inference from
  the limit given in the repo's migration comment; the formula U−35 is unverified this session]. Fixes: 16 × 16
  columns × 32 levels = 1 KiB per row (≤ 16,384 rows, ≤ 16 MiB), or 32 × 32 × 16 levels = 2 KiB, or compress
  (roaring portable bytes or zstd; most regions are sparse vertically).
- Write path: the single writer keeps the authoritative copy of each region in memory, so a first checkpoint is not a
  read-modify-write against disk but `INSERT … ON CONFLICT (region) DO UPDATE SET bits = ?` with the new bytes. Batch
  this per tick transaction, one row per touched region. Core SQLite has no bitwise update of a blob, so a trigger
  cannot maintain these rows easily.
- Consistency burden: if the tick transaction rolls back, the writer's in-memory region copies are ahead of disk.
  They must be rolled back too, or reloaded. Bits that are ahead only cause false "present" answers, the safe
  direction (§3), but the writer must never persist bits computed from a **failed** transaction's state as if they
  were committed truth. Since they only add bits, the worst case is still false positives.
- Start-up: **fewest rows**: at most 4,096 rows of 4 KiB, or 16,384 of 1 KiB, whatever the chunk count. This is the
  only option whose start-up cost is bounded by the world's area rather than by the number of saved chunks.

**Option (c): Bloom / xor / binary fuse / Ribbon filter**
- Sizes per 1 M keys: optimal Bloom at 1 % = 1.44·log2(100) ≈ **9.6 bits/key ≈ 1.2 MB** (blocked Bloom slightly
  worse, see §2). BinaryFuse8 ≈ 8 × 1.13 ≈ **9.0 bits/key ≈ 1.13 MB at FPR 2^−8 ≈ 0.39 %**. Xor8 ≈ 8 × 1.23 ≈ 9.8
  bits/key. Ribbon ≈ 7 bits/key at 1 % (§2). For 10 M keys: ×10, so **~11–12 MB**. [inference from the cited
  overheads]
- xorf filters are **immutable**: new chunks saved during the session need a side structure, as in an LSM tree
  (an immutable filter for the keys present at start, plus a mutable set or bitmap for this session's inserts).
  `fastbloom` supports `insert` but cannot delete, so pruning tools could only add false positives.
- **Start-up is not cheaper**: building any filter needs every key, so the same key scan as (a) or (e). Persisting
  the filter as a blob just moves the staleness problem: a filter saved outside the chunk transaction is stale after
  a crash and gives **false negatives**, which means data loss (§3).
- Against the 16 MiB exact bitmap, a 1 % filter only saves memory below ~14 M keys (16 MiB ÷ 1.2 B), and adds false
  positives, hashing, seeding, and serialization-version concerns (fastbloom's format changes between versions).
  **Not recommended for a bounded world.** It becomes relevant only if the world ever becomes unbounded or
  per-shard key sets get huge.

**Option (d): roaring bitmap over a dense 27-bit key**
- Exact and mutable (insert and remove). Bounded memory: at most 2 B per key in sparse containers, and at most
  8 KiB per 65,536 positions in dense ones, so it never exceeds the 16 MiB dense bitmap by more than per-container
  overhead. With the key layout x|z|y (11|11|5 bits), each container covers one x row: 2,048 columns × 32 levels.
- Its portable serialization (an interoperable spec) makes it a candidate **storage format for (b)** rows. As the
  in-memory structure it offers little over a plain or region-allocated bitmap at our sizes, and it adds a
  dependency. Optional.

**Option (e): covering index on a narrow `chunk` column (e.g. `CREATE INDEX chunk_by_codec ON chunk(codec)`)**
- Each index entry holds the indexed column + the rowid. With `codec` = 0/1 (serial types 8/9 store 0 or 1 in zero
  bytes) and the 9-byte key: payload size 1 + record header 3 + body 8 (the rowid as a 64-bit integer, serial type 6) +
  pointer 2 ≈ **14 B/entry**, the same as (a). `SELECT key FROM chunk INDEXED BY chunk_by_codec` then walks only the
  index's ~14–20 MiB per million chunks, never the blob leaves [inference from fileformat2 and queryplanner].
- **Consistent by construction**: SQLite updates the index in the same B-tree transaction as the row, for any writer
  (server, tools, manual SQL). No trigger and no application code. The **migration for existing worlds** is just
  `CREATE INDEX`, one full scan when the migration runs.
- Costs: an index-entry insert per new chunk, plus a delete and an insert whenever an upsert changes `codec` (rare:
  only a codec switch such as raw → zstd, or adopting dictionaries). Pick a column that never changes after the first
  insert, or accept that. It cannot compact the key to 4 bytes the way (a) can.
- Whether the planner would choose this index for a bare `SELECT key FROM chunk` without `INDEXED BY` is
  **unverified**. Use `INDEXED BY` so a planner change fails loudly instead of silently scanning 0.5 GB.

**Option (f): no index, rely on the B-tree miss**
- As established in `sqlite_chunk_throughput.md` §3–4, a miss descends ~3 levels (1 M chunks). On a new world, the
  table is small and fully cached, so a miss costs a sqlx round trip plus a few cached page probes: order of
  10–30 µs of reader time [inference, to measure in S4b-10]. **The real cost of (f) is latency, not I/O**: each
  missing chunk waits one load-queue hop, plus a tick to drain the reply, before generation can start. Batching
  (`json_each`) amortizes the round trips but not the hop.
- So the index's benefit is "skip the read queue for virgin terrain". It is worth it if S4b-10 shows the hop
  delaying streaming on new worlds; otherwise it is optional, as the earlier note concluded.

**In-memory structure (common to a, b, e)**
- Dense `Box<[u64]>` over 2^27 bits = **16 MiB exactly**: one shift and mask per lookup, no hashing, no allocation
  after start. Or regions allocated lazily: 4,096 regions × 4 KiB (32 × 32 × 32). Only touched regions are
  allocated: a world of 1 M clustered chunks touches at least ~31 regions, realistically hundreds, so ~1–4 MiB.
- For comparison (from `sqlite_chunk_throughput.md` §4): `HashSet<u64>` ~19 MiB per 1 M (~150 MiB per 10 M), a
  sorted `Vec<u32>` of dense keys 4 MB per 1 M.
- If world bounds become configurable (`world.ron`), the dense size follows the bounds. Lazy regions in a
  `HashMap<RegionPos, Box<[u64; 512]>>` keep the same API for any bound. This is server code, so INV-05's rule
  against `HashMap` iteration does not apply, and the code only does point lookups anyway.

### Gaps
- No public measurement of sqlx's per-row cost when streaming a large `SELECT` on SQLite. Measure it in S4b-10:
  rows/s for `SELECT key` over 1 M rows, warm cache, `fetch` stream vs `fetch_all`.
- The exact maximum local payload formula (U−35 for table leaves) was not re-read this session. The 4,061-byte figure
  comes from the repo's own migration comment.
- No public numbers for SQLite index-only scan throughput (rows/s) on a narrow index.
- Whether SQLite's planner picks a covering index for an unfiltered `SELECT key FROM chunk` on its own: not verified.

---

## 2. How LSM stores use Bloom filters to avoid negative reads

### Takeaway
LSM engines attach an **immutable filter to each immutable sorted file** (SST/SSTable), built when the file is
written, because a point lookup may otherwise probe many files. The standard budget is **~10 bits per key for ~1 %
false positives**, which avoids ~99 % of the useless reads. Newer filter layouts trade bits for CPU or cache misses.
Our store is one B-tree whose miss costs one descent, so the LSM rationale (many files per lookup) does not carry
over directly.

### Cited Findings
- RocksDB: filters are **per SST file**, built for each new file. "Filters are not merged": when files are combined,
  a new filter is built from the new file's keys, to keep bits/key and FPR predictable. Filters are loaded on open
  (or held in the block cache with `cache_index_and_filter_blocks=true`). A 0 probe means "the key definitely does
  not exist" and the file is skipped. — [RocksDB Bloom Filter wiki](https://github.com/facebook/rocksdb/wiki/RocksDB-Bloom-Filter) [primary]
- RocksDB layouts: the old **block-based** filter (one per ~2 KB data block, not cache-aligned, extra cache misses).
  The **full** filter (one per SST, default, all probes in one CPU cache line, so ~1 cache miss per key per filter,
  but a hash of every key is held). The **partitioned** filter (a full filter split by key range: more CPU on average,
  bounded block-cache loading). — [RocksDB wiki](https://github.com/facebook/rocksdb/wiki/RocksDB-Bloom-Filter) [primary]
- RocksDB numbers: default example `NewBloomFilterPolicy(10, false)` (~10 bits/key). A cache-local filter at
  10 bits/key averages **0.95 % FPR vs 0.84 %** for a non-local one. `format_version=5` (6.6+) reaches "below 0.1 % FP
  rate with only 16 bits/key", while the original implementation could not beat ~0.1 % even at 100 bits/key. —
  [RocksDB wiki](https://github.com/facebook/rocksdb/wiki/RocksDB-Bloom-Filter) [primary]
- RocksDB **Ribbon** filter (since 6.15.0): `NewRibbonFilterPolicy(9.9)` gives the same 1 % FPR at **~7 bits/key**
  (~30 % smaller) for **~3–4× the CPU**, mostly at construction. Construction temporarily needs ~231 bits/key vs ~74
  for Bloom. — [RocksDB wiki](https://github.com/facebook/rocksdb/wiki/RocksDB-Bloom-Filter) [primary]
- `optimize_filters_for_hits` skips filters on the last level. — [RocksDB wiki](https://github.com/facebook/rocksdb/wiki/RocksDB-Bloom-Filter) [primary]
- LevelDB: `NewBloomFilterPolicy(10)` ("10 bits per key") "will reduce the number of unnecessary disk reads needed for
  Get() calls by a factor of approximately a 100". Recommended for working sets that do not fit in memory, with many
  random reads; the filter is opt-in (`options.filter_policy`). — [LevelDB docs](https://github.com/google/leveldb/blob/main/doc/index.md) [primary]
- Cassandra: `bloom_filter_fp_chance` defaults to **0.01**, and **0.1 for LeveledCompactionStrategy**; 0.01 needs
  ~3× the memory of 0.1. Filters live off-heap, one per SSTable. — [Cassandra 4.0 docs, Bloom filters](https://cassandra.apache.org/doc/4.0/operating/bloom_filters.html) [primary, via search summary]
- ScyllaDB: ~9.6 bits/element at 1 %, ~4.8 at 10 %. A table of 1 billion partitions needs ~1.2 GB of filter at 1 %. —
  [ScyllaDB glossary](https://www.scylladb.com/glossary/bloom-filter/) [secondary, via search summary]

### Inferences
- Rule of thumb [inference from the above]: **~1.2 B/key for 1 %, ~2 B/key for 0.1 %** (blocked layouts), or ~0.9 B/key
  at 1 % with Ribbon or binary fuse. At 1 M chunks that is about 1 MB; at 10 M, about 10–12 MB.
- LSM filters are immutable and rebuilt when their file is rewritten. That matches xorf's immutable filters, and
  explains why LSM engines never update a filter in place: the **file** is the unit of consistency. Our equivalent unit
  is the SQLite transaction. Whatever is persisted must change in the same transaction as the `chunk` row, or be
  rebuilt from it.
- LSM engines need filters because a negative point lookup would otherwise touch one file per level. In SQLite, a miss
  is a single B-tree descent with hot interior pages, so a filter here saves one cached descent plus a queue hop, not
  several disk reads. The exact bitmap (§1) gives that saving without false positives.

### Gaps
- Pebble (CockroachDB) filter defaults were not fetched this session. Pebble is commonly configured with a 10-bit
  Bloom policy [unverified].
- The Cassandra page itself was not fetched, only its search-result summary. The 0.01 / 0.1 defaults match several
  mirrors of that page in the results.

---

## 3. Consistency: never "absent" for a chunk that exists

### Takeaway
The rule is **one-sided**: the index may say "maybe present" wrongly (it costs a DB read, and the DB's `Absent` then
leads to generation), but it must never say "absent" for a committed chunk. Three things give that. The in-memory
index is **never persisted on its own**: it is rebuilt at start-up from a source that changes in the **same
transaction** as `chunk` (covering index, trigger-maintained side table, or region rows written in the tick
transaction). A bit is set **no later than the first save is enqueued**. And until the index is fully built, it
answers nothing. A crash between commit and the in-memory update is harmless because memory is rebuilt from the
database.

### Cited Findings
- WAL readers see one consistent snapshot fixed at the start of their read transaction. — [SQLite WAL](https://sqlite.org/wal.html) [primary, cited in `sqlite_chunk_throughput.md` §3]
- Real data-loss bugs came from an existence check during the window between "removed from the pending queue" and
  "written": `chunkExists` "so a chunk whose first save is in progress can be regenerated" (Minecraft 1.7.10
  `AnvilChunkLoader`, fixed October 2026). — [Hodgepodge #1018](https://github.com/GTNewHorizons/Hodgepodge/pull/1018) [primary, cited in `reports/Chunk persistence S4b.md`]
- An index B-tree holds every indexed row's rowid and is part of the same database file. — [queryplanner §1.6](https://sqlite.org/queryplanner.html) [primary]
- The UPSERT page does not say whether AFTER INSERT or UPDATE triggers fire on the DO UPDATE path. —
  [SQLite UPSERT](https://sqlite.org/lang_upsert.html) [primary, absence of statement]
- Ribbon, xor and binary fuse filters "guarantee no false negatives" only **for the key set they were built from**. —
  [docs.rs/xorf](https://docs.rs/xorf/latest/xorf/) [primary]

### Inferences

**The invariant** [inference]: `bit(C) == 0` ⇒ no committed `chunk` row for C **and** no save of C queued or in
flight. The tick consults the index only after memory, the pending-save map and the acquiring set (lookup order of
`reports/Chunk persistence S4b.md`). A chunk stays resident until the writer confirms its exact revision. So the
second half holds if the bit is set **before or when the chunk's first save is enqueued**, not when the
confirmation is drained. Setting it early is safe: if that transaction then fails, the bit is a false positive, the
DB read returns `Absent`, and generation follows, which matches what the database holds.

**Where false negatives could come from, and the guard for each** [inference]:
1. *An index persisted outside the chunk transaction* (a filter or bitmap snapshot written at shutdown or on a timer).
   After a crash, it misses chunks committed after the snapshot. Guard: never do this. If a snapshot is ever wanted
   for start-up speed, store with it a watermark that the tick transaction also bumps (e.g. `world_meta.chunk_epoch`
   or `max(chunk_edits.seq)`), and **rebuild** on mismatch.
2. *A side table updated by application code that a path forgets* (an import tool, a repair command, a future
   prune). Guard: let the engine do it, either with (e) a covering index (automatic) or with triggers on `chunk`:
   `AFTER INSERT … BEGIN INSERT OR IGNORE INTO chunk_exists(key) VALUES (NEW.key); END` and `AFTER DELETE …`.
   `OR IGNORE` makes the insert idempotent whatever the trigger behaviour on the upsert's DO UPDATE path, which is
   unverified. A first checkpoint is a genuine insert, so AFTER INSERT fires [inference].
3. *Building the index while the writer commits* (a lazy or background build). Guard: build from one read snapshot,
   **union** it with every bit set by the enqueue path since the build began (a superset of the truth is safe), and
   answer "unknown, ask the DB" until the build completes. Simplest: build before the server accepts streams, when no
   chunk writes exist yet (the S4b-7 start-up sequence already opens the database first).
4. *Power loss with `synchronous=NORMAL` in WAL mode* (the last commits roll back). The side table or index rolls back
   **with** the chunk rows because they share the transaction, and memory is rebuilt. No inconsistency.
5. *An external file swap or restore* (an older `world.sqlite` copied in). It is rebuilt at start-up, so the index is
   exact for the file actually opened.
6. *Option (b) region rows ahead of disk after a rollback.* The writer's region copies only gain bits, so the result
   is false positives, not negatives. Reload the touched regions from disk after a failed commit to keep them exact.

**Crash between commit and in-memory update**: harmless. The process is gone, the memory with it, and start-up
rebuilds from committed rows. The reverse (the in-memory bit set, the commit lost) is a false positive.

**Migration for existing worlds**: (e) `CREATE INDEX …` builds it from the existing rows in the migration. (a)
`INSERT INTO chunk_exists SELECT key FROM chunk` in the migration. (b) a one-time scan in Rust, since core SQL cannot
easily build bitmaps; or SQL `GROUP BY region` with `json_group_array(key)` parsed in Rust [inference]. All three are
one-time full scans (~1.4 s per million chunks on NVMe, §4). The ROADMAP marks worlds saved before S4b-5 as
throwaway, so this mostly matters for future schema changes.

**Startup self-check (optional)**: with (e), `SELECT count(*) FROM chunk INDEXED BY chunk_by_codec` is an
index-only count to compare with the bits set. With (a), the matching check against `chunk` needs the full 0.5 GB
scan, so keep it in a repair or `xtask` command, not at each start.

**Tests implied** [inference]: (1) a proptest of interleavings (enqueue, confirm, fail, crash and rebuild) checking
`bit(C)==0 ⇒ no row ∧ no pending save`; (2) a kill test (S4b-9): after recovery, the index rebuilt from disk equals
`SELECT key FROM chunk`; (3) a test that every path writing `chunk` (writer, migration, tools) keeps the side
structure in step. With (e) or triggers, this test holds by construction.

### Gaps
- Whether SQLite fires AFTER INSERT or UPDATE triggers on the DO UPDATE path of an upsert: not documented on the
  UPSERT page. Settle it with a unit test if triggers are chosen (the `OR IGNORE` design does not depend on it).
- No source found for a game server (Luanti, Minecraft forks, Vintage Story) keeping a persisted existence index.
  Luanti has none (see `sqlite_chunk_throughput.md` §4).

---

## 4. Memory and start-up time for 1 M and 10 M saved chunks

### Takeaway
Start-up is dominated either by bytes read (a full `chunk` scan reads ~0.5 GB per million chunks, about 1.4 s on a
Windows NVMe at the measured ~370 MB/s, or ~14 s for 10 M) or by rows crossing sqlx (side table or covering index:
1 M or 10 M rows, cost unmeasured). **Region bitmap rows** (b) are the only option whose start-up stays under ~16 MiB
and ~16 k rows at any chunk count. In memory, the exact bitmap is 16 MiB dense, or a few MiB lazily allocated, at
both scales.

### Cited Findings
- ~370 MB/s single-threaded SQLite table scan, Windows 10, NVMe, 4 KiB pages, CPU-bound (December 2021). —
  [SQLite forum](https://sqlite.org/forum/info/2ea98e5e6cffb52e) [secondary]
- ~0.5 GB of leaf pages per million chunks for `chunk` (inline blobs, ~430 B zstd per surface chunk). —
  `reports/Chunk persistence S4b.md`, `sqlite_chunk_throughput.md` §4 [primary, repo, with inference]
- Filter and roaring sizes: see §1 and §2 sources.

### Inferences
All [inference, arithmetic]. I/O times assume the ~370 MB/s scan rate above with a cold OS cache. A warm cache is
faster. An HDD is far slower for (f) and the full scan, but those are only migrations.

| Option | On-disk size, 1 M / 10 M | Start-up read, 1 M / 10 M | In-memory, 1 M / 10 M | Exact? |
|---|---|---|---|---|
| Full scan of `chunk` (no extra structure) | 0 extra | ~0.5 GB, ~1.4 s / ~5 GB, ~14 s; plus 1 M / 10 M rows through sqlx | as chosen below | yes |
| (a) side table, 9-byte key | ~13–19 MiB / ~130–190 MiB | ~40–50 ms / ~0.4–0.5 s of I/O **+ 1 M / 10 M rows through sqlx** | as chosen below | yes, if trigger-maintained |
| (a') side table, dense 27-bit key | ~9–12 MiB / ~86–120 MiB | ~25–35 ms / ~0.25–0.35 s I/O + rows | as chosen below | yes |
| (b) region rows, 1 KiB each | ≤ 16 MiB total, ≤ 16,384 rows; typically hundreds to a few thousand rows | **≤ ~45 ms, ≤ 16 k rows, at any chunk count** | as chosen below | yes, with writer discipline |
| (c) Bloom 1 % (rebuilt) | 0 | same as the key scan it is built from | ~1.2 MB / ~12 MB | **no**: FPs ~1 % |
| (c) BinaryFuse8 (rebuilt) | 0 | same key scan + build (needs dedup) | ~1.13 MB / ~11.3 MB | **no**: FPs ~0.39 %; immutable |
| (d) roaring (u32, dense key) | n/a, or as (b)'s row format | as its source | ≤ ~2 MB / ≤ ~16 MiB (bounded by dense) | yes |
| (e) covering index on `codec` | ~13–19 MiB / ~130–190 MiB (index B-tree) | like (a): small I/O + 1 M / 10 M rows through sqlx | as chosen below | **yes, by construction** |
| (f) no index | 0 | 0 | 0 | n/a (each miss = one queue hop + B-tree descent) |
| In-memory dense bitmap | n/a | n/a | **16 MiB / 16 MiB** | yes |
| In-memory lazy regions (4 KiB each) | n/a | n/a | ~1–4 MiB / ~4–16 MiB (by spread) | yes |
| `HashSet<u64>` (for comparison) | n/a | n/a | ~19 MiB / ~150 MiB | yes |

- **The row-count term is the unknown.** If sqlx streams ~1 M rows/s (1 µs/row), (a) and (e) cost ~1 s per million
  keys and ~10 s at 10 M, as slow as the full scan on a warm cache. If it reaches ~5–10 M rows/s, they cost 0.1–0.2 s
  per million. Two mitigations that keep (a) or (e): read key ranges in parallel on the reader connections
  (`WHERE key BETWEEN ? AND ?`, one task per region band), or aggregate in SQL
  (`SELECT key >> 20, json_group_array(key) FROM … GROUP BY 1`) so a few thousand rows cross sqlx. The latter adds
  JSON parsing, still cheap.
- **Suggested decision shape** (for the caller to weigh): in memory, lazy per-region bitmaps over the dense 27-bit key
  (16 MiB worst case, one bit test per lookup). Persisted source: either **(e) covering index**, the simplest correct
  option, kept by the engine, with migration = `CREATE INDEX` and start-up cost scaling with the chunk count; or
  **(b) 1–2 KiB region rows** written in the tick transaction, the fastest start-up at any size but maintained by the
  application and needing a rollback rule. Measure (f) first in S4b-10: if a miss through the load queue does not
  visibly delay generation on a new world, the index can wait. Filters (c) are not worth their false positives and
  extra machinery for a 2^27-position world.

### Gaps
- sqlx per-row streaming throughput on SQLite (the deciding number between (b) and (a)/(e) at 10 M): no published
  measurement found; measure it in S4b-10.
- The leaf fill factor of SQLite B-trees under out-of-order inserts (~70 % assumed): not sourced this session.
- The ~370 MB/s scan figure is from 2021 hardware on Windows 10, reported on a forum. Re-measure on the target
  machine.
