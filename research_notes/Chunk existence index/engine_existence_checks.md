# How voxel engines know whether a chunk exists on disk before choosing load or generate

Research date 2026-12-11. Scope: existence checks only ("was chunk X ever saved?"), the cost of a miss, negative
caches, and whether a whole missing region acts as a negative answer. This file does not repeat
`reports/Chunk persistence S4b.md`, `reports/Chunk loads and server shutdown.md`,
`research_notes/Chunk persistence S4b/*.md` or `research_notes/Chunk loads and server shutdown/engine_chunk_io.md`
(IOWorker priorities, Moonrise per-chunk tasks and queues, Pumpkin pending map, Luanti emerge threads, Hodgepodge
#1018, the earlier "the load is the existence check" conclusion). Sources were read as raw source files downloaded with
curl (nothing built or run).

Tags: **[primary]** = source code or official docs read in this session; **[primary, decompiled]** = Mojang code read
through the public `extremeheat/extracted_minecraft_data` mirror (official mappings); **[secondary]** = third-party
write-up or search snippet; **[inference]** = my reasoning from cited facts; **[unverified]** = not confirmed this
session.

---

## Q1. Minecraft Java (vanilla 26.1 to 26.4): region header, existence methods, caches, cost of a miss

### Takeaway
Vanilla has **no per-world set of saved chunks**. The answer "does chunk X exist" is the **4 KiB location table in the
header of its region file** (1,024 entries for 32×32 chunk columns, 0 = absent). Each open `RegionFile` keeps its
whole 8 KiB header (locations and timestamps) in memory, read once when the file is opened. Up to 256 region files are
open in an LRU. A load of an absent chunk costs one task on the storage's `IOWorker` and an in-memory header lookup
(`offset == 0` → `null`), with no disk read if the region is already open. Since **26.3-snapshot-10** vanilla also
caches **"this region file does not exist"** in the same LRU (`Optional.empty()`) and no longer creates an empty `.mca`
when it reads. Before that, a read opened the file with `CREATE`. `RegionFile.hasChunk` / `doesChunkExist` exist but
the load path does not call them: the load itself answers "absent".

### Cited Findings
- Format: the header is "two 4 KiB tables", each a "1024 element list" of big-endian 32-bit integers. The first
  holds locations (3-byte sector offset plus 1-byte sector count), the second "timestamps for the last update of said
  chunks". A region is "a group of 32×32 chunks", named `r.x.z.mca`. Data over 255 sectors goes to `c.x.z.mcc`. —
  [Minecraft Wiki, Region file format](https://minecraft.wiki/w/Region_file_format) [secondary, community wiki].
  The wiki does not state that location 0 means "absent". The code does (next items).
- `RegionFile` constructor (26.1 and 26.4): `this.header = ByteBuffer.allocateDirect(8192)`, `offsets` = first 1,024
  ints, `timestamps` = the next 1,024. The file is opened with `StandardOpenOption.CREATE, READ, WRITE` (+`DSYNC` if
  `sync`), the header is read once (`this.file.read(this.header, 0L)`), and every non-zero entry is validated.
  Entries whose sector overlaps the header, have size 0, or point past the end of the file are **zeroed in memory**
  (`this.offsets.put(i, 0)` with a warning), so a corrupt entry reads as "absent". Used sectors go into a
  `RegionBitmap`. — [RegionFile.java 26.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.4/client/net/minecraft/world/level/chunk/storage/RegionFile.java) [primary, decompiled]
- Existence methods on `RegionFile`: `hasChunk(pos)` = `getOffset(pos) != 0` (pure in-memory header lookup).
  `doesChunkExist(pos)` additionally reads the 5-byte chunk stream header from disk and checks the compression version,
  the length, and that the external `.mcc` file exists. `getChunkDataInputStream(pos)` returns `null` immediately when
  `offset == 0`, **without any disk access**. — same source [primary, decompiled]
- `RegionFileStorage` (26.1): `MAX_CACHE_SIZE = 256`, `Long2ObjectLinkedOpenHashMap<RegionFile> regionCache` (LRU via
  `getAndMoveToFirst` / `removeLast().close()`). `getRegionFile(pos)` always creates the directory and constructs a
  `RegionFile` (which opens with `CREATE`), **even for a read**, so reading a chunk in a region that never existed
  creates that region file. — [RegionFileStorage.java 26.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.1/client/net/minecraft/world/level/chunk/storage/RegionFileStorage.java) [primary, decompiled]
- `RegionFileStorage` (26.4): `regionCache` became `Long2ObjectLinkedOpenHashMap<Optional<RegionFile>>`, and the
  method became `getRegionFile(pos, boolean create)`. On a read (`create == false`), a cached `Optional.empty()`
  returns `null`. Otherwise `if (!create && !Files.isRegularFile(path)) { this.cache(key, Optional.empty()); return
  null; }`. `read()` and `scanChunk()` return `null` / nothing when the region is null. The negative entries share the
  256-entry LRU with open files. — [RegionFileStorage.java 26.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.4/client/net/minecraft/world/level/chunk/storage/RegionFileStorage.java) [primary, decompiled]
- When it changed: the `Optional<RegionFile>` cache is **absent** in 26.2, 26.3-snapshot-1, -2, -3 and -9 and
  **present** in 26.3-snapshot-10, 26.3-rc-2, 26.3, 26.4-snapshot-1 and 26.4 (grep of `RegionFileStorage.java` in each
  branch of the mirror, e.g. [26.3-snapshot-9](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.3-snapshot-9/client/net/minecraft/world/level/chunk/storage/RegionFileStorage.java)
  vs [26.3-snapshot-10](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.3-snapshot-10/client/net/minecraft/world/level/chunk/storage/RegionFileStorage.java)) [primary, decompiled].
  I found no changelog or bug report for this change ([26.3 snapshot notes](https://feedback.minecraft.net/hc/en-us/articles/48195693403661-Minecraft-Java-Edition-26-3-Snapshot-9) list none) [gap].
- Load path: `IOWorker.loadAsync(pos)` (FOREGROUND task on the storage's serial executor) first checks
  `pendingWrites`, then calls `storage.read(pos)`. A `null` becomes `Optional.empty()`, and `ChunkMap.scheduleChunkLoad`
  turns an empty result into `createEmptyChunk(pos)`, a fresh `ProtoChunk` that generation then fills. —
  [IOWorker.java 26.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.4/client/net/minecraft/world/level/chunk/storage/IOWorker.java),
  [ChunkMap.java 26.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client26.4/client/net/minecraft/server/level/ChunkMap.java) [primary, decompiled]
- `ChunkMap.chunkTypeCache` is a `Long2ByteOpenHashMap` per position: 1 = full `LEVELCHUNK`, -1 = proto or absent
  ("replaceable"), 0 = unknown. It is written on every load (`markPosition`), on an empty or failed load
  (`markPositionReplaceable`), and on every save. It is **only read by `isExistingChunkFull`**, during `save()`, so that
  a proto chunk never overwrites a full chunk on disk. On a cache miss, `isExistingChunkFull` does a **blocking**
  `readChunk(pos).join()`. The class has no `remove`/`clear` of this map (only `put`/`get` appear), so it grows for
  the session. It is not consulted before a load. — ChunkMap.java 26.1 and 26.4 [primary, decompiled]
- `IOWorker.isOldChunkAround(pos, range)` is the only vanilla per-region bitmap. It is a `BitSet` per region (index
  `z*32 + x`) built lazily by **scanning every chunk of the region** (`scanChunk` with a `CollectFields` selector on
  `DataVersion` and `blending_data`) and kept in an LRU `regionCacheForBlender` of `REGION_CACHE_SIZE = 1024` regions.
  It answers "is there an old-version chunk nearby" for terrain blending, not existence. — IOWorker.java 26.1/26.4
  [primary, decompiled]
- No caller of `RegionFile.hasChunk` or `doesChunkExist` appears in `IOWorker`, `RegionFileStorage`, `ChunkMap` or
  `WorldUpgrader` (26.4) [primary, decompiled; I did not grep the whole jar].

### Inferences
- In vanilla the "existence index" is a side effect of the storage layout: 4 KiB of locations per 1,024 columns. It is
  loaded **lazily per region on first access** and bounded by an LRU of 256 regions (2 MiB of headers), not built
  for the whole world at start-up. The proposed per-region bitmap (32×32 columns, ~4 KB) is the same shape and size
  as an Anvil location table, so the proposal mirrors the established design. The differences: Anvil gets it for
  free because the header *is* the index, while we would maintain it as a second structure in the same transaction.
- The vanilla miss is **not free of the I/O round trip**. Every load, hit or miss, is a task on the `IOWorker` serial
  executor. Only the disk access is avoided (in-memory header, cached missing region). Vanilla therefore pays exactly
  the "round trip to a reader thread before generation" that worries S4b-5, and hides it by pipelining many loads,
  not by answering on the main thread.
- The 26.3 change shows that the cheap whole-region negative answer was worth adding even with in-memory headers,
  because the costly part of a miss in an unexplored region was **opening, and creating, a file**. For SQLite the
  analogue of "open the region file" is nothing: the B-tree is already open. So the gain of a whole-region negative
  cache is smaller for us [inference].

### Gaps
- The exact motivation for the 26.3-snapshot-10 change (bug ID, performance report) was not found.
- Line-level reading used one decompiled mirror. It was not cross-checked with another decompiler.

---

## Q2. Paper / Moonrise (mc/26.4, Paper main as of 2026-12-11): existence cache, skipping I/O for never-generated chunks, load vs generate

### Takeaway
Moonrise rewrites `RegionFileStorage.getRegionFile(pos, create)` to be thread-safe and to keep missing regions in a
**separate LRU set of up to 4,096 region keys** (`nonExistingRegionFiles`), so a read miss never evicts a live open
region. A load of a chunk in an unexplored region therefore costs one I/O-thread task, a hash-set lookup, and at most
one `Files.isRegularFile` per region. A miss in an existing region costs one in-memory header lookup. There is still
**no per-chunk existence set**. Paper's own API `isChunkGenerated` is implemented as a **load at status EMPTY**, and
Paper's docs say a load is "always first issued to test if a chunk is already generated". Moonrise also exposes a
no-I/O probe (`moonrise$doesRegionFileNotExistNoIO`), but nothing in Moonrise's chunk system calls it.

### Cited Findings
- `RegionFileStorageMixin`: `MAX_NON_EXISTING_CACHE = 1024 * 4`, `LongLinkedOpenHashSet nonExistingRegionFiles`
  (LRU: `addAndMoveToFirst`, `removeLastLong` beyond the cap). `@Overwrite getRegionFile(chunkPos, create)`:
  `synchronized (this)`. A cached `Optional` is returned. Then `if (!create && !doesRegionFilePossiblyExist(key))
  return null;`, then `if (!create && !Files.isRegularFile(regionPath)) { this.markNonExisting(key); return null; }`,
  with the comment "unlike vanilla, do not cache Optional.empty() here: missing regions are tracked in
  nonExistingRegionFiles so that a read miss cannot evict a live RegionFile from the cache". Creating a region removes
  its key from the set (`createRegionFile`). —
  [RegionFileStorageMixin.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/mixin/chunk_system/RegionFileStorageMixin.java) [primary]
- `moonrise$readData(chunkX, chunkZ)` uses `moonrise$getRegionFileIfExists` (= `getRegionFile(pos, false)`). A
  `null` region gives `ReadResult.NO_DATA` without opening anything. Otherwise `getChunkDataInputStream` runs under the
  region's lock (header lookup, `null` when absent). A delete of a chunk in a non-existing region is a no-op ("else:
  didn't exist"). — same source [primary]
- `moonrise$doesRegionFileNotExistNoIO(chunkX, chunkZ)` returns `!doesRegionFilePossiblyExist(regionKey)`, a pure
  in-memory check, and is declared in `ChunkSystemRegionFileStorage`. A grep of all 149 `chunk_system`/`common`
  sources of Moonrise mc/26.4 finds **no caller** besides its definition. —
  [ChunkSystemRegionFileStorage.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/io/ChunkSystemRegionFileStorage.java) [primary; caller search inference over downloaded files]
- `MoonriseRegionFileIO.loadData` doc: "a `null` result means the chunk or RegionFile does not exist on disk". The read
  runs on the region I/O queue (`createRegionIoTask(... this::performReadIO ...)`), so a miss still goes through the
  I/O executor. — [MoonriseRegionFileIO.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/io/MoonriseRegionFileIO.java) [primary]
- `RegionFileMixin` (jpenilla): `hasChunk` and `doesChunkExist` are wrapped in `synchronized (this)` "to avoid reading
  the header during header recalculation". `doesChunkExist`'s read position is fixed to a `long` because "Vanilla
  computes the sector position as an int, which overflows for regionfiles larger than 2GiB". Moonrise can
  **recalculate a region header** from the data sectors when it holds "invalid or overlapping entries", and it retries
  a read after recalculation (`recalculateAndRetry`, `recalculateCount`). —
  [RegionFileMixin.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/mixin/chunk_system/RegionFileMixin.java) [primary]
- Paper `CraftWorld.isChunkGenerated(x, z)`: if the chunk is in memory, it is generated iff it is an
  `ImposterProtoChunk` or `LevelChunk`. Otherwise it calls `scheduleChunkLoad(world, x, z, false, ChunkStatus.EMPTY,
  true, Priority.BLOCKING, ...)`, `managedBlock`s on it, and answers `c.getPersistedStatus() == ChunkStatus.FULL`. —
  [CraftWorld.java (Paper main, pushed 2026-12-11)](https://github.com/PaperMC/Paper/blob/main/paper-server/src/main/java/org/bukkit/craftbukkit/CraftWorld.java) [primary]
- Paper: `misc.region-file-cache-size` "The maximum size of the region file cache", default `256`
  (`regionFileCacheSize`), applied through a patch to vanilla's `cache()`. —
  [GlobalConfiguration.java](https://github.com/PaperMC/Paper/blob/main/paper-server/src/main/java/io/papermc/paper/configuration/GlobalConfiguration.java),
  [RegionFileStorage.java.patch](https://github.com/PaperMC/Paper/blob/main/paper-server/patches/sources/net/minecraft/world/level/chunk/storage/RegionFileStorage.java.patch) [primary]
- Paper doc for `player-max-chunk-load-rate`: "this setting also affects chunk generations, since a chunk load is
  always first issued to test if a chunk is already generated". — [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/) [primary; already cited in engine_chunk_io.md, repeated here because it is the key existence fact]

### Inferences
- The most heavily optimised Minecraft chunk system (Moonrise) kept "load = existence check". It invested in making a
  miss cheap (negative region cache, header in memory, no file creation) and in **overlapping** misses (a per-player
  load queue with many loads in flight, about 1/5 of the view area, see engine_chunk_io.md), not in an index that
  skips the I/O hop. Its no-I/O probe exists, yet its own scheduler does not use it to bypass the load stage.
- Moonrise's two sizes are a useful calibration: 256 open regions (file handles and 8 KiB headers) but 4,096
  remembered missing regions. Negative entries are cheap, so they get a larger budget and a separate structure, so
  that exploring virgin land cannot evict the headers of the explored land.
- Moonrise's header recalculation is a warning for any second index: an index that disagrees with the data must
  have a repair or a verification path. For our bitmap, "absent" when a row exists would regenerate over a saved
  chunk, the worst failure, so a bitmap must be trusted only if it is updated in the **same transaction** as the
  chunk row, which the proposal does [inference].

### Gaps
- Paper-only code outside Moonrise (e.g. plugins API helpers) may call `moonrise$doesRegionFileNotExistNoIO`. Paper's
  full tree could not be listed (GitHub API timed out), so this was not checked.

---

## Q3. Luanti (master, December 2026): any cache of "block not on disk"?

### Takeaway
No. Luanti has **no negative cache at all**: no `m_blocks_not_on_disk`, no in-memory set, and no per-sector
existence summary. Every emerge first returns `EMERGE_FROM_DISK`, runs one SQLite point query, and generates only if
nothing valid came back. Worse for misses, `initBlockMake` (generation of one 5×5×5 mapblock "chunk") calls
`emergeBlock(p, false)` for **every block of the chunk plus a one-block border (7×7×7 = 343 blocks)**. Each block not
in memory does a **synchronous** `loadBlock` under the DB mutex. In new land that is ~343 DB misses per 125 generated
blocks, and Luanti tolerates it because a SQLite miss on the calling thread is cheap. The only "negative" shortcuts are
geometric: `blockpos_over_mapgen_limit` / `blockpos_over_max_limit` refuse positions outside the world without a DB
read. `isBlockUnderground` is only a lighting heuristic (`Y·17 <= water_level`) for blocks created blank during
generation, not an existence check.

### Cited Findings
- `EmergeThread::getBlockOrStartGen`: "1). Attempt to fetch block from memory". If not in memory and `!from_db`:
  "2). We should attempt loading it" → `return EMERGE_FROM_DISK`. On the second call with the data: `if
  (!from_db->empty()) { *block = m_map->loadBlock(...); if (block_ok(*block)) return EMERGE_FROM_DISK; }`, then "3).
  Attempt to start generation" (`initBlockMake`). — [emerge.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/emerge.cpp) [primary]
- `MapDatabaseSQLite3::loadBlock`: binds the position, `if (!SQLSTEP(m_stmt_read, ...)) { block->clear();
  sqlite3_reset(m_stmt_read); return; }`. A miss is an empty string, with no error and no caching. —
  [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary]
- `ServerMap::initBlockMake`: `bpmin = getContainingChunk(blockpos, csize)`, `full_bpmin = bpmin -
  EMERGE_EXTRA_BORDER` (`{1,1,1}`), and for every `p` in `full_bpmin..full_bpmax`: `MapBlock *block = emergeBlock(p,
  false); if (!block) { block = createBlock(p); ... setIsUnderground(m_emerge->isBlockUnderground(p)); }`. —
  [servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp),
  [servermap.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.h) [primary]
- `ServerMap::emergeBlock(p, create_blank)`: `getBlockNoCreateNoEx(p)`, then `loadBlock(p)`, which does `MutexAutoLock
  dblock(m_db.mutex); m_db.loadBlock(blockpos, data);` (profiled as "ServerMap: load block - sync (sum)"), and on
  empty data falls back to memory. — servermap.cpp [primary]
- `chunksize` default 5 mapblocks ("Chunk size", world creation setting, range 1 to 10). —
  [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt) [primary]
- `EmergeManager::isBlockUnderground(blockpos)`: "Use a simple heuristic": `return blockpos.Y * (MAP_BLOCKSIZE + 1)
  <= mgparams->water_level;`. — emerge.cpp [primary]
- `listAllLoadableBlocks` (DB `SELECT` of all positions) exists for tools and `/clearobjects`-style passes, not for
  the emerge path. — servermap.cpp, [database.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database.h) [primary]
- `MapSector` (`m_sectors`, a `std::unordered_map<v2s16, MapSector*>` of 2D columns) holds loaded blocks only. No
  "not on disk" flag was found in `map.h`, `servermap.h` or `emerge.h` (grep for not_on_disk, exists, negative). —
  [map.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/map.h) [primary]

### Inferences
- Luanti is the closest architecture to ours (SQLite key → blob, generate on miss). It shows that a SQLite point
  miss is cheap enough to do **synchronously, ~2.7 times per generated block**, on the generating thread. The cost
  that matters is not the miss itself but **where it runs**. Luanti runs it on the thread that will generate, so no
  hop separates "absent" from "start generating".
- This suggests an alternative to the bitmap for S4b-5: let the **generation task itself** (on the compute pool) do
  the existence query, or let the reader that answers `Absent` start generation directly. Either removes the extra
  tick round trip between miss and generation without a new structure. This is constrained by our crate rules
  (`game_persistence` cannot depend on `game_worldgen`), so the tick would hand the reader a callback or channel to
  the generation pool [inference].

### Gaps
- No Luanti measurement of DB-miss time within `initBlockMake` was found (the profiler key exists, but no published
  numbers).

---

## Q4. Vintage Story, Hytale, Veloren, and Rust Minecraft servers (Pumpkin, Valence, Feather)

### Takeaway
**Vintage Story** is the closest data model to ours: a SQLite `.vcdbs` with `chunk (position integer PRIMARY KEY,
data BLOB)` for 32³ chunks. It also has a `mapchunk` table keyed by the column (`ChunkPos` with Y = 0) and a
`mapregion` table per 16×16 chunk columns. Stack traces show the server loads by **column**: `loadOrGenerateChunkColumn`
→ `GetOrCreateMapChunk` → `TryLoadMapChunk`. The per-column row is therefore a natural first probe that answers for a
whole vertical stack [inference, closed source]. **Hytale** stores 32×32 chunk regions in an `IndexedStorageFile`
whose blob index table is **memory-mapped** (same idea as the Anvil header). **Pumpkin** answers
`is_chunk_generated` from the pending map, then "region file does not exist", then the in-memory location table. Its
load path treats a missing region file as an **empty header** that stays cached (64 regions, 60 s idle). **Valence**
caches missing regions explicitly (`RegionEntry::Vacant`, LRU 256). **Veloren**: per-chunk files, so existence is
the file open (already in engine_chunk_io.md). **Feather**: not examined (believed inactive).

### Cited Findings
- Vintage Story `.vcdbs` tables: `chunk`, `gamedata`, `mapchunk`, `mapregion`, `playerdata`. `CREATE TABLE chunk
  (position integer PRIMARY KEY, data BLOB);` "no database constraints and only one secondary index". `mapchunk`:
  position = "ChunkPos with Y set to 0", "2D data for a column of chunks" (e.g. `RainHeightMap` 32×32). `mapregion`:
  "2D data for a 16x16 region of chunks", keyed by the north-west chunk. `ChunkPos` packing (MSB first): 1 reserved, 9
  chunkY, 5 dimension high, 1 guard, 21 chunkZ, 5 dimension low, 1 guard, 21 chunkX. Page verified for 1.19.8, last
  edited 2025-01-26. — [Modding:VCDBS format](https://wiki.vintagestory.at/Modding:VCDBS_format) [primary, official wiki]
- Vintage Story server call chain (v1.18.6-rc.1 crash, 2023-06-28):
  `Vintagestory.Server.ServerSystemSupplyChunks.loadOrGenerateChunkColumn ()` →
  `ServerSystemSupplyChunks.GetOrCreateMapChunk (ChunkColumnLoadRequest …)` →
  `ServerSystemSupplyChunks.TryLoadMapChunk (Int32 chunkX, Int32 chunkZ, …)`. —
  [VS forum topic 11013](https://www.vintagestory.at/forums/topic/11013-issue-cursed-chunk-any-insight-server-shutting-down-exception-during-process-resolved/) [secondary, user-posted stack trace]
- Vintage Story's server is closed source. Whether it keeps any in-memory set of saved positions was not found (also
  noted as a gap in the S4b notes). [gap]
- Hytale: `IndexedStorageFile_v0` fields include `blobCount`, `segmentSize`, `mappedBlobIndexes (MappedByteBuffer)`,
  `indexLocks`/`segmentLocks (StampedLock[])`. Methods include `readBlob(int blobIndex)`, `readBlobLength`,
  `writeBlob`, `removeBlob`, `keys(): IntList`, `memoryMapBlobIndexes()`, `readHeader()`. —
  [HytaleDoc javadoc (community-generated)](https://chrommob.github.io/HytaleDoc/com/hypixel/hytale/storage/IndexedStorageFile_v0.html) [secondary, decompiled signatures, no bodies, no version stated]
- Hytale region files: magic "HytaleIndexedStorage", one blob slot per chunk column of a 32×32 region, path
  `chunks/<regionX>.<regionZ>.region.bin`, each chunk a Zstd-compressed BSON document (format dated to Early Access
  build 2026.01.13). — search snippets of [hytale-formats-wiki Region file format](https://bjtmastermind.github.io/hytale-formats-wiki/wiki/Region_file_format)
  and [player.games world storage](https://www.player.games/learn/hytale/hytale-world-storage-persistence-serialization)
  [secondary, **unverified**: both pages returned 404 when fetched on 2026-12-11]
- Pumpkin `ChunkFileManager::is_chunk_generated`: if the region entry is cached and its `pending` map contains the
  index → `true`. If the entry is not open and `!path.exists()` → `false`. If uncached and the file does not exist →
  `false` **without creating an entry**. Otherwise it takes `save_lock`, re-checks `pending`, opens the region, and
  returns `state.file.has_chunk(index)`. — [file_manager.rs (master, 2026-12)](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk/io/file_manager.rs) [primary]
- Pumpkin Anvil `has_chunk(index)` = `self.staged.contains_key(&index) || self.locations[index] != 0` (in-memory
  locations array, read once at open). `open()` on a `NotFound` file returns an empty region (`return Ok(this)` with
  all locations 0). `CACHE_CAPACITY = 64` regions, and regions idle for `REGION_IDLE_TIMEOUT = 60 s` are evicted unless
  they hold staged data. `fetch_chunks` (the load path) calls `self.entry(region, path)` unconditionally, then `open()`,
  so a missing region is answered from the empty cached header (`LoadedData::Missing`). —
  [anvil.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk/format/anvil.rs), file_manager.rs [primary]
- Pumpkin's existence check consults **pending writes first**, matching the Hodgepodge #1018 rule. —
  file_manager.rs [primary]
- Valence `valence_anvil`: `LRU_CACHE_SIZE = 256`, `regions: LruCache<RegionPos, RegionEntry>`. `enum RegionEntry {
  Occupied(Box<Region>), /// There is no region file at this position. Don't try to read it from the filesystem
  again. Vacant }`. `ErrorKind::NotFound` → `regions.put(pos, RegionEntry::Vacant)`. `struct Region` holds
  `locations: [Location; 1024]` and `timestamps: [u32; 1024]` in memory. —
  [valence_anvil/src/lib.rs](https://github.com/valence-rs/valence/blob/main/crates/valence_anvil/src/lib.rs) [primary]

### Inferences
- Across Anvil readers (vanilla 26.3+, Moonrise, Pumpkin, Valence) the pattern is identical: a **per-region
  1,024-entry location table in memory, loaded lazily, LRU-bounded**, plus a **negative entry for a missing region**.
  Nobody builds an index for the whole world at start-up. The proposal's eager start-up load is the one departure.
  With ~4 KB per region it is affordable (1,000 explored regions ≈ 4 MB, about 1 M columns), but a lazy per-region
  load on first touch would match the engines and cap start-up cost [inference].
- Vintage Story suggests a different granularity: one row per **column** (`mapchunk`) that must exist before any
  chunk of the column can. With 3D chunks, a column-level "explored" marker answers for the whole vertical stack in
  one probe. Our proposed bitmaps are already per column (32×32 columns per region), which matches this [inference].
- Hytale memory-maps its index rather than copying it. For us the equivalent is simply that SQLite's page cache
  holds the bitmap table's pages. The bitmap rows could be read on demand per region with a tiny query instead of
  being mirrored in Rust [inference].

### Gaps
- Hytale `readBlob` behaviour for an empty slot, its region cache size, and its chunk-provider class could not be
  verified (javadoc shows signatures only, wiki pages 404, Gitea mirror requires sign-in).
- Feather was not examined (believed inactive) [unverified].

---

## Q5. How often lookups miss, whole-region negative caches, and what this means for the proposal

### Takeaway
No engine publishes a measured miss ratio. Structurally it is **~100 % misses on a new world or at the edge of
explored land and ~0 % inside explored land**, and every engine studied accepts paying a full load attempt per
generated chunk (Paper: "a chunk load is always first issued"). Engines make the miss cheap (in-memory header, cached
missing region) and **overlap** misses with many loads in flight. None removes the hop to the I/O thread. "Region
file missing" is treated as a whole-region negative by vanilla 26.3-snapshot-10+, Moonrise (separate 4,096-key LRU),
Valence (`Vacant`) and Pumpkin (empty cached header). For our SQLite design, the bitmap would be the analogue of the
Anvil header. It is justified if the round trip, not the SQLite lookup, limits fill rate, and it is safe only if
written in the chunk's commit and consulted **after** the pending-save map.

### Cited Findings
- Paper: "a chunk load is always first issued to test if a chunk is already generated". —
  [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/) [primary]
- Vanilla: an empty load result → `createEmptyChunk` → generation. A miss is answered from the in-memory header or
  from the cached missing region, but always inside an `IOWorker` task. — Q1 sources [primary, decompiled]
- Luanti: ~343 synchronous DB misses per 125 generated mapblocks in virgin land (7³ border-included area of a 5³
  chunk), with no negative cache. — Q3 sources [primary; the ratio is arithmetic]
- Whole-region negatives: vanilla `cache(key, Optional.empty())` (26.3-snapshot-10+), Moonrise
  `nonExistingRegionFiles` (`MAX_NON_EXISTING_CACHE = 4096`), Valence `RegionEntry::Vacant`, Pumpkin `open()` →
  empty region on `NotFound`. — Q1, Q2, Q4 sources [primary]
- Our schema: `chunk(key INTEGER PRIMARY KEY CHECK (key >= 0), format, codec, dict_id, revision, data BLOB …) STRICT`.
  The key is `ChunkKey`, "the ChunkPos packed offset-binary". —
  [repo migration 20261210180000_chunks.up.sql](../../crates/game_persistence/migrations/20261210180000_chunks.up.sql) [primary, repo]

### Inferences
- **Size of the problem** [inference, arithmetic]: radius 32 → 65² = 4,225 columns times the number of vertical chunks
  streamed per column. Every one of them misses on a new world. If each miss were a serial tick → reader → tick round
  trip of one tick, the fill would be latency-bound. With batches (`json_each`, see S4b notes) of N keys and K in
  flight, the miss traffic is ⌈chunks / N⌉ statements, each answering N misses from a hot B-tree edge (µs per key).
  For a few tens of thousands of chunks that is well under a second of reader time, against 14.1 s of generation
  today. A miss only hurts if the **issue policy serialises it** (a small in-flight cap, or one tick of latency before
  generation can start, repeated per wave). Measure "time from wanted to generation start" before adding the index.
- **If the index is built**, the engine evidence shapes it:
  1. Granularity: per 32×32-column region bitmap, matching Anvil's location table and Vintage Story's per-column
     `mapchunk`. A column bit can mean "some chunk of this column was saved". A set bit then triggers a normal load (a
     load of a non-saved chunk in that column just misses), and only a clear bit skips the reader.
  2. Correctness order (Hodgepodge #1018, Pumpkin `is_chunk_generated`): resident → pending-save map → acquiring →
     **bitmap clear ⇒ generate directly**, bit set ⇒ load. The bit must be set in the **same transaction** as the
     chunk's first checkpoint (the proposal does this). The tick must never set or trust a bit for a save that is
     only enqueued: the pending-save map covers that window.
  3. Loading: lazy per region on first touch (vanilla, Moonrise, Pumpkin, Valence all load headers lazily and
     LRU-bound them) or eager at start-up (proposal). Eager is simpler and avoids a second round trip for the bitmap
     itself. A lazy design would need the bitmap read to happen on the reader anyway, which brings back the hop.
     With ~4 KB per explored region, eager loading is the better fit for SQLite, unlike Anvil where reading 1,000
     headers means opening 1,000 files [inference].
  4. Failure mode: a clear bit for a saved chunk means **regeneration over saved data**, the one outcome S4b forbids.
     Engines that index separately repair it (Moonrise's header recalculation). For us, a start-up check comparing
     the bitmap table against `SELECT key FROM chunk` would cost a full leaf scan (the reason the S4b notes rejected
     a key scan), so rely on the transaction and add a debug/test-time consistency check plus a repair command
     instead [inference].
- **Cheaper alternatives that also remove the hop** [inference]: (a) have the reader that answers `Absent` hand the
  position straight to generation (Luanti runs miss and generation on the same thread); (b) a whole-region negative
  answer like vanilla 26.3 / Moonrise, which only needs to know "this region has no row". That is a
  `SELECT 1 … WHERE key BETWEEN lo AND hi LIMIT 1` only if `ChunkKey` packing makes a region a contiguous key range,
  which offset-binary packing of (x, y, z) generally does not [unverified against `chunk/key.rs`]. So a region
  bitmap table is the practical form of (b) anyway.

### Gaps
- No engine reports a measured hit/miss ratio or the latency of a negative lookup.
- No source compares "existence index" against "batched loads with many in flight" for fill time. Only a local
  benchmark (time to fill radius 32 on a new world, with and without the index) can settle whether the proposal pays
  for its extra write per first checkpoint and its start-up load.
