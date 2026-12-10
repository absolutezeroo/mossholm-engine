# zstd dictionary compression for chunk blobs in SQLite (S4b), December 2026

Scope: should the on-disk chunk blob (one SQLite file per world, step S4b) use a trained zstd
dictionary, and if so how to train, store and version it. Baseline in the repo (read, not run):
`crates/game_voxel/src/chunk/compression.rs` says that on 403 generated surface chunks
(2026-12-10) `encode()` averages 8,344 B. zstd level 1 gives 430 B (ratio 19.4, 13 µs to compress,
6.4 µs to decompress), level 3 gives 428 B (21 µs), and lz4 gives 861 B. The format
(`codec.rs`, `CHUNK_FORMAT_VERSION = 1`) is a version byte, a tag, then either Uniform (u16, so
4 B in total), or Paletted (u16 n, n × u16 block ids, bit-packed u64 indices), or Direct
(32768 × u16). The same compressed bytes are the wire's `ChunkPayload::Encoded` (protocol v8).
The earlier note `research_notes/Persistence/storage_technology.md` §1 already proposes a
`codec` column (0 none, 1 zstd, 2 zstd+dict) and a `zstd_dict(id, bytes)` table. This file does
not repeat that note; it adds evidence for and against.

Tags: **[primary]** official docs, source or author's own measurement; **[secondary]**
third-party write-up; **[inference]** my reasoning; **[unverified]** not checked in this session.

## Q1. How much do dictionaries gain on ~0.3–10 KB blobs, and how does the gain depend on blob size, level and data type? Any game-world measurements?

### Takeaway
Every published number comes from text-like data with a low baseline ratio (JSON ~1 KB:
2.8× → 6.9×; Meta production: "50 percent better" on average). The gain is concentrated in the
first few KB and fades by about 16 KB (RocksDB) to 30–50 KB (sqlite-zstd). I found **no**
published measurement of a dictionary on voxel or game-world chunks. Our chunks already compress
19.4× without one, so the gain cannot be transferred from these sources: it has to be measured.

### Cited Findings
- zstd README (dev branch, 2026): "Using this dictionary, the compression ratio achievable on small data improves dramatically". It also says "Dictionary gains are mostly effective in the first few KB. Then, the compression algorithm will gradually use previously decoded content to better compress the rest of the file." The demo set is `github-users`, "roughly 10K records weighing about 1KB each". The README says the gains come "while simultaneously providing faster compression and decompression speeds", but its charts carry no numeric values in text. **[primary]** — [facebook/zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- Same README: dictionaries only work "if there is some correlation in a family of small data samples"; "The more data-specific a dictionary is, the more efficient it is (there is no universal dictionary)". **[primary]** — [facebook/zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- Meta's 2016 launch post measured 1,000 GitHub user JSON records ("a bit under 1 KB" each, ~850 KB in total). Each file compressed alone with gzip or zstd gives "just over 300 KB" (2.8×). With a 65,599-byte trained dictionary it gives 122 KB, "taking the original compression ratio from 2.8x to 6.9". On other data sets small-data compression "can range anywhere from 2x to 5x better than compression without dictionaries". **[primary, 2016-08-31]** — [engineering.fb.com 2016](https://engineering.fb.com/2016/08/31/core-infra/smaller-and-faster-data-compression-with-zstandard/)
- Meta 2018 ("managed compression"): dictionary compression "halved" a messaging service's storage footprint and "quartered" its write rate; caches "can store up to 40 percent more data using the same hardware"; across hundreds of use cases it is on average "50 percent better than the regular compression methods it replaced". A dictionary is effective "even when presented with just a few hundred bytes". **[primary, 2018-12-19]** — [engineering.fb.com 2018](https://engineering.fb.com/2018/12/19/core-infra/zstandard/)
- RocksDB (2021-05-31) deployed dictionary presetting "in multiple RocksDB use cases with data block size 8KB or smaller", with measured benefit on blocks "up to 16KB". A typical `max_dict_bytes` is 16 KB. One use case cut both CPU and space by shrinking blocks and enabling dictionaries together. The post gives no percentages. **[primary]** — [RocksDB blog: dictionary compression](https://rocksdb.org/blog/2021/05/31/dictionary-compression.html)
- RocksDB wiki: dictionaries improve the ratio "when there are repetitions across blocks". No numbers. **[primary, page edited 2021-10-08]** — [RocksDB wiki: Dictionary Compression](https://github.com/facebook/rocksdb/wiki/Dictionary-Compression)
- sqlite-zstd (phiresky) maintenance log, one dictionary per row group. dictid 109: 6,730 rows, 163.77 MB → 2.12 MB (average 24.33 kB → 315 B). dictid 110: 15.38 kB → 355 B. dictid 111: 17.59 kB → 268 B. There is **no no-dictionary baseline** in the log. **[primary, README, undated]** — [phiresky/sqlite-zstd](https://github.com/phiresky/sqlite-zstd)
- phiresky's blog: dictionaries help less on large rows ("rows over roughly 30-50kB gain little"), and compression "only really works if the average row size is at least 15-20 bytes". Database size cut "by 50 to 95%". Again no dictionary-versus-no-dictionary comparison. **[primary, 2022-07-31]** — [phiresky blog](https://phiresky.github.io/blog/2022/sqlite-zstd/)
- zdict.h FAQ: dictionaries are "generally less useful past about 100KB" of data per sample (the WebFetch summary paraphrased this; I did not get the exact quote). **[primary, paraphrase]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h)
- zdict.h: "You should pass the compression level you expect to use in production. The statistics for each compression level differ, so tuning the dictionary for the compression level" helps. So the gain does depend on the level, and a dictionary is tuned for one level. **[primary]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h)
- Game data:
  - The Minecraft mod "zstd Compresser" offers "automatic dictionary training" for **network packets** (vendor claim, no numbers). **[secondary]** — [Modrinth: zstd compresser](https://modrinth.com/plugin/zstd-compresser)
  - The Cesium mod (LMDB chunk storage, zstd-jni) lists an "experimental setting for enabling zstd compression using a dictionary" in a changelog. Its main page shows no numbers or design. **[secondary/unverified]** — [Modrinth: Cesium](https://modrinth.com/mod/cesium), [Cesium 0.1.5](https://modrinth.com:2053/mod/cesium/version/0.1.5)
  - The Linear region format compresses a whole 32×32-chunk region as one stream instead of per-chunk zlib. That gets cross-chunk redundancy without a dictionary. **[secondary]** — [GZIPLinearConverter](https://github.com/DonutNetwork/GZIPLinearConverter)
  - Vintage Story hard-codes zstd at level **−3** for chunk data and packets, with no dictionary. A modder's proof of concept (fast-lzma2, 4 MB blocks) reached ratio ~12 on chunk data and 3.4 overall; the team lead replied "likely for 1.23". **[secondary, forum, February, year not shown]** — [Vintage Story forum](https://www.vintagestory.at/forums/topic/19778-understanding-and-improving-the-games-savefiles-serialization-and-compression/)
  - Luanti serialises a 16³ MapBlock and then compresses it as a whole (zstd since map format 29, per the earlier note). I found no dictionary use. **[primary]** — [Luanti world_format](https://gogs.librecmc.org/OWEALs/minetest/raw/f99a1a7c7c1a3d96332169978b63ffb10c56dbb9/doc/world_format.md)

### Inferences
- The published gains (2.8→6.9×, "2x–5x better", "50 percent better") come from JSON and cache values. Their baseline ratio is 2–3: the data has redundancy that a lone small record cannot exploit. Our chunks are already at 19.4× and 430 B. Most of the cross-chunk redundancy (air layers, stone mass) is already removed inside each chunk by the palette and zstd's own matches. A dictionary would mainly save (a) the Huffman/FSE table descriptions that each small frame must otherwise carry, and (b) recurring byte sequences: palette lists of common block ids (stone, dirt, grass, air in sorted order) and bit-packed patterns of common surface shapes. So I expect a smaller relative gain than the JSON cases, perhaps tens of percent rather than 2×. **This is a guess, not a number: it has to be benched.**
- Absolute stakes: with 430 B per chunk, 100,000 explored chunks take ~43 MB of blobs. A 30% gain saves ~13 MB per world. SQLite row overhead (key columns, codec/format/revision columns, cell header) and page slack are then a noticeable share of each row, so the bench should measure **file size after inserts**, not just blob bytes.
- Uniform chunks encode to 4 B. A zstd frame (magic 4 B + header + block header) makes them bigger, so the disk format should store tiny encodings with codec 0 (raw), dictionary or not.
- At ~8 KB of input, our chunks sit in the range where every source says dictionaries matter (below the 16 KB RocksDB bound). So the question is not "too big for a dictionary" but "already too regular for it to matter".

### Gaps
- No public measurement of zstd dictionaries on Minecraft-like, Luanti, Vintage Story or Hytale chunk data (searched; none found). Hytale's storage format was not researched.
- No source gives gain as a function of compression level for a fixed dictionary; only the zdict.h statement that statistics differ per level.
- The README's github-users charts (ratio and speed, with and without dictionary) are images; their values were not extractable.

## Q2. Speed and API: cost of creating CDict/DDict, prepared-dictionary reuse, Rust `zstd` 0.14.5 API

### Takeaway
With a dictionary prepared once and reused (CDict/DDict), each call has "very limited startup
cost", and the README says compression and decompression get *faster*. Loading raw dictionary
bytes per call has a "significant startup delay" and must be avoided. The Rust `zstd` 0.14.5
crate has this through `bulk::Compressor::with_prepared_dictionary(&EncoderDictionary)` and
`bulk::Decompressor::with_prepared_dictionary(&DecoderDictionary)`. Training (`dict::from_samples`)
is behind the `zdict_builder` feature.

### Cited Findings
- zstd.h, `ZSTD_createCDict`: "it's recommended to digest the dictionary only once, since it's a costly operation"; "The resulting state can be used for future compression operations with very limited startup cost". **[primary, zstd dev]** — [zstd.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zstd.h)
- zstd.h, `ZSTD_compress_usingDict`: "This function loads the dictionary, resulting in significant startup delay. It's intended for a dictionary used only once." Also "When `dict == NULL || dictSize < 8` no dictionary is used". **[primary]** — [zstd.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zstd.h)
- zstd.h, `ZSTD_compress_usingCDict`: "compression level is _decided at dictionary creation time_", and the frame parameters are "hardcoded (dictID=yes, contentSize=yes, checksum=no)". `ZSTD_CCtx_refCDict`: "compression parameters are enforced from within CDict, and supersede any compression parameter previously set within CCtx". `ZSTD_createDDict`: "ready to start decompression operation without startup delay". **[primary]** — [zstd.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zstd.h)
- README: the dictionary gains come "while simultaneously providing faster compression and decompression speeds" (github-users set). **[primary]** — [facebook/zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- RocksDB: the digested dictionary (`ZSTD_DDict`) can be held in the block cache instead of raw bytes, and "In some cases we have seen decompression CPU decrease overall". The digested form is larger in memory than on disk. **[primary]** — [RocksDB blog](https://rocksdb.org/blog/2021/05/31/dictionary-compression.html), [RocksDB wiki](https://github.com/facebook/rocksdb/wiki/Dictionary-Compression)
- Rust `zstd` **0.14.5** (docs.rs), `bulk::Compressor<'a>`:
  - `with_dictionary(level: i32, dictionary: &[u8]) -> io::Result<Self>` (in `impl Compressor<'static>`).
  - `with_prepared_dictionary<'b>(dictionary: &EncoderDictionary<'b>) -> io::Result<Self> where 'b: 'a`: "The compression level is the one set when the dictionary was created".
  - `set_dictionary(level, &[u8])` and `set_prepared_dictionary(&EncoderDictionary<'b>)`.
  - `set_compression_level`, which **clears any registered dictionary**.
  - `compress(&[u8]) -> io::Result<Vec<u8>>` and `compress_to_buffer`.
  - `include_dictid(bool)` (default true; "If disabled, decoding with the wrong dictionary is undefined"), `include_checksum(bool)`, `include_contentsize(bool)`, `long_distance_matching(bool)`, `window_log(u32)`, `include_magicbytes(bool)` (feature `experimental`).
  - **[primary]** — [docs.rs zstd 0.14.5 bulk::Compressor](https://docs.rs/zstd/0.14.5/zstd/bulk/struct.Compressor.html)
- Rust `zstd` 0.14.5, `bulk::Decompressor<'a>`:
  - `with_dictionary(&[u8])`.
  - `with_prepared_dictionary<'b>(dictionary: &'a DecoderDictionary<'b>) where 'b: 'a`, which **borrows** the dictionary for `'a`.
  - `set_prepared_dictionary`.
  - `decompress(data, capacity) -> io::Result<Vec<u8>>`: "should be at most `capacity` bytes, or an error will be returned", so our `MAX_ENCODED_CHUNK_LEN` bound keeps working.
  - `decompress_to_buffer`, `window_log_max`, `upper_bound`.
  - **[primary]** — [docs.rs zstd 0.14.5 bulk::Decompressor](https://docs.rs/zstd/0.14.5/zstd/bulk/struct.Decompressor.html)
- Rust `zstd` 0.14.5, `dict` module: `EncoderDictionary` ("Prepared dictionary for compression"), `DecoderDictionary`, `CDict`, `DDict`; training functions `from_samples`, `from_continuous`, `from_files`, `from_sample_iterator`, all "Available on crate feature `zdict_builder` only".
  - `from_samples<S: AsRef<[u8]>>(samples: &[S], max_size: usize) -> io::Result<Vec<u8>>`. Samples "will internally be copied to a single continuous buffer", and a `max_size` buffer is allocated up front. The page does not say which trainer (COVER, fastCOVER, legacy) is used.
  - "Dictionaries made with the C library, the `zstd` CLI, this crate, or the provided `train` binary should be fully compatible."
  - **[primary]** — [docs.rs zstd::dict](https://docs.rs/zstd/latest/zstd/dict/index.html), [from_samples](https://docs.rs/zstd/0.14.5/zstd/dict/fn.from_samples.html)
- Constructors of `EncoderDictionary`/`DecoderDictionary`: I believe `EncoderDictionary::copy(dictionary: &[u8], level: i32)` and `DecoderDictionary::copy(dictionary: &[u8])` exist, with borrowing `new` variants behind `experimental`. **[unverified: struct pages not fetched]**

### Inferences
- Shape on the S4b writer thread: build one `EncoderDictionary` per active dictionary at world open, and keep one `bulk::Compressor` built with `with_prepared_dictionary` (its level then comes from the dictionary, not from `CHUNK_ZSTD_LEVEL`). On the load path, keep a map from `dict_id` to `DecoderDictionary` (the decompressor borrows it, so the decoder dictionaries must outlive the decompressor: own them in the store struct, or build a `Decompressor` per dictionary).
- Because `set_compression_level` clears the dictionary, code that changes the level after setting a dictionary silently loses it. Worth a test (round-trip with the dictionary, and a check that `ZSTD_getDictID_fromFrame` is non-zero).
- `zdict_builder` (training) is only needed in whatever trains: the server at world creation, or an xtask/bench. The client needs no training code. Today the workspace `zstd` features are not checked here **[unverified]**.
- At 13 µs / 6.4 µs per chunk without a dictionary, speed is not the issue: even a 2× slowdown would not matter on the writer thread. The README suggests a dictionary makes it faster anyway.

### Gaps
- No published µs numbers for CDict creation time as a function of dictionary size and level, nor for DDict memory size. These need measuring (expect milliseconds at most for 16–112 KB; **[inference]**).
- Whether `Compressor::with_dictionary` (bytes) re-digests per frame or keeps an internal CDict was not confirmed. Use the prepared API regardless.

## Q3. Training: sample count, dictionary size, cover/fastcover, and drift from generated terrain to player-built and modded content

### Takeaway
Defaults: dictionary ~100 KB (CLI `--maxdict` 112,640 B), ~100× the dictionary size in samples
("a few thousand should suffice"), fastCOVER `d=8,steps=4`, and the level used in production
passed at training time. RocksDB runs well on 16 KB dictionaries. Drift is the real risk: zstd's
own FAQ says to retrain when the gain declines. Our dictionary would contain **world-specific
`BlockId` numbers**, so a dictionary from one world, or from before a content pack changed id
assignments, may match poorly.

### Cited Findings
- zdict.h: "A reasonable dictionary size, the `dictBufferCapacity`, is about 100KB"; smaller ones can work well. "We generally recommend passing ~100x the size of the dictionary" in samples; "A few thousand should suffice". If training fails, the data probably won't benefit. Retrain when the gains decline as the data changes. **[primary]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h)
- zstd CLI man (`programs/zstd.1.md`, dev):
  - `--maxdict=#` "default: 112640 bytes".
  - "Default `--train` is equivalent to `--train-fastcover=d=8,steps=4`".
  - `--train-cover`: d ∈ {6, 8} tried if unset; steps default 40; split default 100; shrink regression default 1.
  - `--train-fastcover`: split 75, f 20, accel 1, d = 6 or 8.
  - `--train-legacy` selectivity 9.
  - `-#` "Use # compression level during training".
  - **[primary]** — [zstd.1.md](https://raw.githubusercontent.com/facebook/zstd/dev/programs/zstd.1.md)
- zdict.h on COVER/fastCOVER parameters:
  - "k and d are the only required parameters".
  - `f`: "log of size of frequency array" (0 < f ≤ 31).
  - `accel` 0 < accel ≤ 10, "higher means faster and less accurate".
  - `splitPoint`: "the first nbSamples * splitPoint samples will be used to training" (the rest test).
  - `shrinkDict`: "Train dictionaries to shrink in size starting from the minimum size".
  - **[primary]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h)
- zdict.h: a "raw content dictionary is just bytes" and is always valid; `ZDICT_finalizeDictionary()` adds a header and entropy statistics to make a full zstd dictionary. **[primary]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h)
- RocksDB: training on an adjacent file "yielded substantially worse ratios" than training on the file being compressed, so the dictionary scope was moved to per-SST-file. The zstd team suggested `zstd_max_train_bytes` = "100x `CompressionOptions::max_dict_bytes`". It offers a "raw samples" mode (dictionary = concatenated samples) as an alternative to the trainer. **[primary]** — [RocksDB blog](https://rocksdb.org/blog/2021/05/31/dictionary-compression.html)
- phiresky: the dictionary defaults to "1% of the total data size", trained on "the recommended 100x dictionary size amount of data". **[primary]** — [phiresky blog](https://phiresky.github.io/blog/2022/sqlite-zstd/), [sqlite-zstd README](https://github.com/phiresky/sqlite-zstd)
- Meta's managed compression: dictionaries are built "presuming that the rest of the data to compress will be similar". Offline jobs train candidate dictionaries, "compare them with production dictionaries", and ship a candidate only if it is better. Changing data patterns raise "push safety and versioning concerns". **[primary]** — [engineering.fb.com 2018](https://engineering.fb.com/2018/12/19/core-infra/zstandard/)

### Inferences
- Sizing for us: 100× a 112 KB dictionary is ~11 MB of samples, about 1,350 encoded surface chunks of 8.3 KB. A 16 KB dictionary (RocksDB's typical size) needs ~1.6 MB, about 200 chunks. Our "family" is narrow, so a small dictionary (8–32 KB) may capture almost everything. The size is a bench parameter, not a default to copy.
- World-specific ids: blocks come from packs and ids are assigned per world and never reused (AGENTS.md invariant 10). Palette entries are raw `u16` ids, so the most reusable bytes in a dictionary (sorted palette lists) are *world-specific*. This points to **a dictionary per world, trained at world creation from that world's own generator output** (pure and seeded, ADR 0015: the server can generate a few hundred sample chunks deterministically without a player exploring). A dictionary shipped in the binary would only match worlds whose id assignment matches the training world. Check that against `game_content` id assignment before deciding **[inference; id-assignment details not re-read here]**.
- Edited chunks and new blocks: a dictionary only adds optional match sources and starting entropy tables, and zstd still compresses data that matches nothing in it. The likely worst case for a player-built chunk is that it ends up close to the no-dictionary size plus the dictID bytes, not much worse. This is consistent with the FAQ's "retrain when gains decline" (gains decline; data stays readable) **[inference; to confirm with the edited-chunk set of the bench]**. Larger palettes (more bits per index) or Direct layout change the packed byte patterns completely, so expect little gain on those.
- Training at the production level (1) matters: zdict.h says statistics differ per level, and the CDict fixes the level.

### Gaps
- Training time for `from_samples` / fastCOVER on ~1–11 MB of samples was not found in sources (expect well under a second for fastCOVER; **[inference]**).
- No source studies the degradation curve of a dictionary on drifting data (how fast the gain decays).

## Q4. Versioning and storage of the dictionary; migration on retraining; failure modes

### Takeaway
Every system that persists dictionary-compressed data stores the dictionary **next to the data
it decodes**: the RocksDB dictionary in the same SST file's meta-block, the sqlite-zstd
dictionaries in a `_zstd_dicts` table of the same database with a per-row `_data_dict`
reference. For us that means a `chunk_dict` table in `world.sqlite`, referenced by a column of
each chunk row, never deleted while referenced. The zstd frame can also carry a dictionary ID
the decoder checks: 1 B for ids < 256, 2 B for ids < 65,536, 4 B for the default random id.
Retraining = add a new row; old blobs stay readable and migrate lazily when rewritten.

### Cited Findings
- RocksDB: the dictionary "is stored in the SST file's meta-block so it's available during decompression". It is pinned or cached like index and filter blocks (prefetched and pinned since 6.4). Buffered training samples are charged to the block cache since 6.25. **[primary]** — [RocksDB wiki](https://github.com/facebook/rocksdb/wiki/Dictionary-Compression)
- sqlite-zstd: each row has `_data_dict integer default null references _zstd_dicts(id)`, with NULL meaning uncompressed. Dictionaries live in `_zstd_dicts` and config in `_zstd_config`, and dictionaries are cached in memory after first parse. "Decompression uses only the integer primary key of the dictionary, so changing the chooser expression is safe". Several dictionaries may coexist (`dict_chooser` such as `rowid/100000` or monthly). A "compact" mode drops the magic header, checksums and dictids. The author says "I wouldn't trust it with my data (yet)" and does not guarantee backward compatibility. **[primary]** — [phiresky/sqlite-zstd](https://github.com/phiresky/sqlite-zstd), [phiresky blog](https://phiresky.github.io/blog/2022/sqlite-zstd/)
- zstd CLI:
  - "A dictionary ID is a locally unique ID. The decoder will use this value to verify it is using the right dictionary". "By default, zstd will create a 4-bytes random number ID".
  - "an ID < 256 will only need 1 byte in the compressed frame header" and "an ID < 65536 will only need 2 bytes".
  - "RFC8878 reserves IDs less than 32768 and greater than or equal to 2^31, so they should not be used in public".
  - With `--no-dictID` the decoder "will have to rely on implicit knowledge about which dictionary to use".
  - **[primary]** — [zstd.1.md](https://raw.githubusercontent.com/facebook/zstd/dev/programs/zstd.1.md)
- zdict.h: ids at or below 32767 "may be used by zstd in a public dictionary registry in the future"; "You may use them in private settings". **[primary]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h). RFC 8878 is the format spec **[primary, not fetched this session]** — [RFC 8878](https://datatracker.ietf.org/doc/html/rfc8878)
- zstd.h: `ZSTD_getDictID_fromFrame` returns 0 when the frame needs no dictionary or the dictID was removed. `ZSTD_getDictID_fromDict` returns 0 for a non-conformant (raw-content) dictionary. **[primary]** — [zstd.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zstd.h)
- Rust crate: `include_dictid(false)` means "decoding with the wrong dictionary is undefined". **[primary]** — [docs.rs Compressor](https://docs.rs/zstd/0.14.5/zstd/bulk/struct.Compressor.html)
- Meta: dictionaries are "explicit state" that must be stored and distributed everywhere decompression happens. On failure the online side "can fall back to an older dictionary or to no dictionary". Running the system became a full-time job, and the first ad hoc integration did not scale. **[primary]** — [engineering.fb.com 2018](https://engineering.fb.com/2018/12/19/core-infra/zstandard/)
- zdict.h security note (paraphrased by the fetch): zstd should not crash on a malicious dictionary, but an attacker who controls the dictionary can influence the decompressed output. **[primary, paraphrase]** — [zdict.h](https://raw.githubusercontent.com/facebook/zstd/dev/lib/zdict.h)
- MySQL, Postgres, ClickHouse and Kafka dictionary support: not researched in this session. **[unverified]**

### Inferences
Proposed layout (extends `storage_technology.md` §1):

- Table `chunk_dict(id INTEGER PRIMARY KEY, zstd_dict_id INTEGER NOT NULL UNIQUE, level INTEGER NOT NULL, bytes BLOB NOT NULL, trained_at, sample_count, chunk_format_version INTEGER NOT NULL)`.
- Chunk row: `codec INTEGER` (0 raw, 1 zstd, 2 zstd + dictionary), `dict_id INTEGER NULL REFERENCES chunk_dict(id) ON DELETE RESTRICT`, `format INTEGER` (`CHUNK_FORMAT_VERSION`), blob.
- Because the dictionary is in the same SQLite file, it is copied by every backup and every `VACUUM INTO`, and it is covered by the same transactions. That removes the "lost dictionary = unreadable world" failure mode that an external `.dict` file next to the database would create.
- Frame dictID: keep it (default `include_dictid(true)`) and assign it ourselves at training time (`ZDICT_params_t.dictID`, or the CLI's `--dictID`). A per-world counter starting at 32,768 costs 2 B per frame (< 0.5% of 430 B) and lets the loader cross-check the row's `dict_id` against the frame, turning a mix-up into a typed error instead of "undefined" output. `ChunkStorage::decode` still validates afterwards. Dropping it with the `experimental` magicless + no-dictID mode would save ~6 B per chunk (~1.4%), not worth the risk.
- Retraining: insert a new `chunk_dict` row and switch the writer's `Compressor` to it. Existing rows keep their `dict_id`, and chunks migrate lazily on their next save (every save rewrites the whole blob anyway). Delete an old dictionary only when `SELECT count(*) FROM chunk WHERE dict_id = ?` is 0 (or rely on `RESTRICT`). Accept a candidate only if it beats the current one on a held-out set (Meta's rule).
- Decode safety: a dictionary read from disk is as untrusted as the blob, given the zdict.h security note. Bounded decompression (`capacity`) and codec validation still apply. Build a `DecoderDictionary` only for ids present in the table, and never panic on a missing id.
- Network coupling, an important design point: today the disk blob and the wire's `ChunkPayload::Encoded` are planned to be the **same bytes** ("chunk blobs on disk will too", `compression.rs` line 2). A disk-only dictionary breaks that. Either the server compresses twice (once per revision for the wire without a dictionary, once on the writer thread with it: cheap at 13 µs, but no longer one buffer shared through an `Arc`), or the dictionary also goes on the wire. That second option sends it to clients at join through content sync (ADR 0012) and needs a protocol change, ADR and `PROTOCOL_VERSION` bump, because the decoder must have it. Any dictionary decision has to say which of the two it picks.

### Gaps
- No primary source for how MySQL InnoDB, Postgres TOAST, ClickHouse or Kafka handle (or do not support) zstd dictionaries. Not searched for lack of budget, and not essential: RocksDB and sqlite-zstd cover the "dictionary stored beside the data" pattern.
- No game was found that persists dictionary-compressed world data with a documented versioning scheme.

## Q5. Is a dictionary worth it versus a higher level or long-distance matching? Minimal bench plan

### Takeaway
A higher level is already ruled out by our own bench (level 3: 428 B vs 430 B at level 1).
Long-distance matching cannot help ~8 KB inputs. A dictionary is the only per-chunk lever left,
but its gain on already 19×-compressed paletted chunks is unknown and probably modest. It also
costs a table, a per-world training step, and a split between disk and wire bytes. Decide on a
bench: adopt only if the gain on *held-out and edited* chunks is large (say ≥ 25% of total
`world.sqlite` size). Either way, reserve the `codec` and `dict_id` columns now, so a dictionary
can be added later without a format break.

### Cited Findings
- Our bench (repo, 2026-12-10): zstd 1 = 430 B, zstd 3 = 428 B, lz4 = 861 B on 403 generated surface chunks. **[primary, repo]** — `crates/game_voxel/src/chunk/compression.rs` lines 4–8
- Gains are concentrated in "the first few KB"; for larger inputs zstd "will gradually use previously decoded content". **[primary]** — [facebook/zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- The CLI benchmark mode can compare with and without a dictionary directly: `zstd -b# -D dict samples/*`. The training set should contain "a lot of small files (> 100)". **[primary/secondary mirror]** — [zstd.1 man page (Arch)](https://man.archlinux.org/man/zstd.1.en.txt), [zstd README](https://github.com/facebook/zstd/blob/dev/README.md)
- `--patch-from` "is effectively dictionary compression with some convenient parameter" selection (for diffs against a reference file). **[primary]** — [zstd.1.md](https://raw.githubusercontent.com/facebook/zstd/dev/programs/zstd.1.md)
- Compressing many chunks as one stream (Linear region format) is the other way to get cross-chunk redundancy, at the cost of per-chunk random access. **[secondary]** — [GZIPLinearConverter](https://github.com/DonutNetwork/GZIPLinearConverter)

### Inferences
- Long-distance matching: LDM targets matches far beyond the normal window (the window log is already ≥ 10 bits at level 1). Our whole input is ≤ 8–33 KB, so every match is already within the window, and LDM adds nothing **[inference; not benched]**.
- Higher levels: equal ratio at levels 1 and 3 suggests the data's per-chunk redundancy is used up. A level-19 run in the bench is cheap to include, to close the question for good.
- Cost and benefit: the benefit is bounded by bytes on a local disk (tens of MB per world), and our blob already beats Vintage Story's ratio (~12 in the proof of concept). Costs:
  - a dictionary table and its foreign key;
  - training at world creation (generation of ~200–1,350 sample chunks plus training time);
  - decoder setup on load;
  - a decision about the wire (two compressions, or a protocol change);
  - more test surface (lost or mismatched dictionary paths).
  
  This is worth it only if the bench shows a clear gain.
- The cheap insurance is to freeze the S4b row schema with `codec` and a nullable `dict_id` now. Then "no dictionary" in S4b and "dictionary" later are both valid states of the same format.

Minimal bench plan (extends `crates/game_worldgen/benches/chunk_codec.rs`, divan; run by the main agent):
1. **Corpora**, all `compact().encode()` bytes, Uniform chunks excluded and counted separately:
   - **T (train)**: ~1,500 surface and underground chunks from seed A.
   - **H (held-out)**: ~500 chunks from seed B, plus a far-away region of seed A, covering every biome.
   - **E (edited)**: H chunks after synthetic edits: 10, 100 and 1,000 random `set` calls with registry ids; cuboid "builds" (walls and floors of 2–3 block types); caves dug out (air); and at least one set using ids absent from T (simulating a new pack).
   - **U (underground)**: stone or ore chunks.
2. **Codecs**: no dictionary at levels 1, 3 and 19, with an LDM row at level 1 for completeness. Dictionaries of 4, 16, 32, 64 and 112 KB, trained at level 1 by `dict::from_samples` (fastCOVER default), and one raw-content dictionary (concatenated T chunks, RocksDB "raw samples" mode). All dictionary rows use a prepared `EncoderDictionary`/`DecoderDictionary`.
3. **Metrics** per corpus: mean, p50 and p95 compressed bytes and ratio relative to no dictionary; compress and decompress µs per chunk; training time; `EncoderDictionary` creation time; `world.sqlite` file size after inserting 10,000 rows of each variant (page_size 4096, the S4b schema), since row overhead may dominate at ~300–400 B.
4. **Decision rule** (proposal): adopt if the dictionary cuts total file size by ≥ 25% on H ∪ E, with no category more than 5% worse than no dictionary; otherwise ship codec 1 (zstd level 1, no dictionary) with the reserved `dict_id` column. Record the numbers in ADR 0005/0006 and the `compression.rs` doc comment.
5. A quick pre-check without writing Rust: dump T, H and E to files once, then `zstd --train -1 --maxdict=16384 T/* -o d16`, `zstd -b1 H/*` versus `zstd -b1 -D d16 H/*`. This gives a ballpark before investing in the divan bench (the CLI's `-b` reports ratio and speed).

### Gaps
- No source quantifies LDM on sub-64 KB inputs; the LDM inference rests on how matching windows work.
- The real numbers for our chunks do not exist yet: this is exactly what the bench must produce.
