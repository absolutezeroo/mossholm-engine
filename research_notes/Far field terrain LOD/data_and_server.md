# Far-field terrain LOD: data representation and server-side production

Scope: which LOD data representation the server should produce, how it is produced and kept current, where it is cached, what it costs per player, and how to bound it against a hostile client. Mossholm facts used here: 32³ chunks, world 65,536² x 512 blocks, pure seeded generator, ADR 0016 global map of 1,024² nodes (one per 64 blocks), SQLite world file, ADR 0029 cost model.

Local facts (from the repository, 2026-12-21):
- ADR 0016's global map is "one node per 64 blocks (1,024² nodes) over the whole bounded world, computed once at server startup ... later the far view ... Never sent whole to the client" (`docs/GLOSSARY.md`, line 111). ROADMAP P8 already names the intended direction: "far-field LOD (ADR: server heightfield tiles)" (`docs/ROADMAP.md`, line 102).
- `perf/budgets.json`, `worldgen-surface-cold`: a cold surface chunk costs a 0.58 ms median (2026-12-21), with a 1.5 ms budget. `worldgen-surface-warm` (column samples already cached): 0.14 to 0.59 ms. These are the only measured generator costs; every LOD time below is derived from them and is an **estimate**.

Labels: **[est]** = my estimate or arithmetic, not measured. **[unverified]** = from memory or a secondary source I did not fetch in this session.

---

## 1. Representations: what each captures and what it costs

### Takeaway
Two shipping Minecraft LOD systems take opposite routes. Distant Horizons (DH) stores 2.5D "column data": per column, a top-to-bottom list of vertical runs packed in 64 bits. Voxy stores a 3D voxel pyramid: 32³ sections at every level, with a voxel of 2^L blocks at level L. A plain heightfield (Veloren's world map, geometry clipmaps) is the cheapest and leaks the least, but it cannot show overhangs, the ground under canopies, or cave mouths in cliffs. SVO/DAGs compress static geometry very well, but they dedupe globally and drop materials, so they do not suit incremental, per-tile network streaming.

### Cited Findings
**Distant Horizons: column runs**
- A DH "full data point" is a 64-bit long: block-state/biome ID (32 bits, bit 31 unused), height of the run (12 bits), bottom Y relative to the world minimum (12 bits), sky light (4 bits), block light (4 bits). The class doc calls it "the source of truth used when creating render data". — [DH core, FullDataPointUtil.java (main branch, fetched 2026-12-21)](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/util/FullDataPointUtil.java)
- `FullDataSourceV2` stores one section as a 64 x 64 grid of data columns. Each column holds a variable-length list of data points ordered top to bottom. Each source has its own ID mapping (a palette), and unused entries are dropped after each update. Each column records a generation step and the "world compression mode" that built it. If the mode is not "merge same blocks", hidden data points are culled after an update. — [DH core, FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- DH builds each parent column from a 2x2 group of child columns. It splits the Y range at every boundary where any child's run starts or ends, samples each slice's midpoint, and keeps the most common block ID, **ignoring air**. Light is averaged only over the children that match the winning ID. Adjacent identical slices are merged. Data coming down from a coarser level only fills empty columns and is flagged "downsampled", so it never overwrites finer data. — same source
- DH 2.0 moved from loose files to a SQLite database. Single-player data lives in `saves/WORLD/data/DistantHorizons.sqlite`, and multiplayer data in a per-server client folder. In 2.4.0, "adjacent data" moved from the main BLOB into 4 separate columns. — [DH 2.4.0 changelog on Modrinth](https://modrinth.com/mod/distanthorizons/version/2.4.0-b-1.20.4); [community answer on file locations](https://answeroverflow.com/m/1229111649105874954) (community source)

**Voxy: downsampled voxel pyramid**
- A Voxy `WorldSection` "holds a 32x32x32 region of detail" at an integer level, stored as 64-bit entries (32,768 longs, 256 KiB raw per section). Sections are keyed by level plus x, y, z. Each section keeps a one-byte mask of which of its 8 child octants contain anything, and an update reports none/minor/major, where major means the section went between empty and non-empty. — [Voxy dev branch, WorldSection.java](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/WorldSection.java)
- Voxy's mipper reduces 2x2x2 children to one parent by "most opaque wins". On a tie, the child with the higher position index (the top corner) wins, and air never beats a solid. Light is averaged only when all 8 children are air. TODOs in the code admit the top-corner rule is a placeholder and list "opacity-aware mipping like Distant Horizons" and "visible shape from above" as future work. — [Voxy Mipper.java](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/other/Mipper.java)
- A secondary, auto-generated wiki says Voxy uses pluggable storage backends (RocksDB by default, LMDB, Redis) with compression. **[unverified: DeepWiki summary seen in search; the page itself returned HTTP 429]** — [deepwiki.com/MCRcortex/voxy](https://deepwiki.com/MCRcortex/voxy)

**Veloren: heightfield map plus object instances**
- Veloren's world-map message sends the whole map in one piece: dimensions as log2 of the chunk counts, a 32-bit RGBA colour per column, and a 32-bit altitude word with 13 bits used (the rest reserved for a planned 7-bit water depth). It also sends "horizon" bytes (horizon angle plus occluder height) for soft shadows. Occluder height is stored instead of distance because it run-length-compresses well: "under 3 bits per column". The comments say the map could later be split into fragments to save bandwidth, and that rivers are prerendered on the server, which the authors call "not a great solution for LoD". — [Veloren common/net/src/msg/world_msg.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/common/net/src/msg/world_msg.rs)
- Veloren sends far objects (trees, houses, docks) as instances, not voxels. Zones are 32 x 32 chunks, and each entry holds a kind (u16), a position (3 x i16), flags (u8: snow, glow, rotation) and an RGB colour. That is about 12 bytes per object. — [Veloren common/src/lod.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/common/src/lod.rs)

**Heightfield / clipmap literature**
- Geometry clipmaps (Losasso & Hoppe, SIGGRAPH 2004) keep terrain in nested regular grids centred on the viewer and choose detail in world space by distance. Memory stays bounded because the grids are refilled incrementally as the viewer moves, with no pointer-based traversal and no refinement dependencies. The GPU follow-up (GPU Gems 2, ch. 2) flies over a 20-billion-sample US grid held in 355 MB. — [Hoppe project page](https://hhoppe.com/proj/geomclipmap/); [GPU Gems 2 ch. 2](https://developer.nvidia.com/gpugems/gpugems2/part-i-geometric-complexity/chapter-2-terrain-rendering-using-gpu-based-geometry)

**Sparse voxel DAG**
- Kämpe, Sintorn & Assarsson (ACM TOG 2013): EPICCITADEL at 128K³, about 19 billion voxels, fits in 945 MB as a DAG, against 5.1 GB for a pointerless SVO. The DAG is ray-traced directly. A follow-up notes that merging common subtrees works because the material data is removed, often "up to three orders of magnitude" better. — [Chalmers publication page](https://research.chalmers.se/en/publication/182658); [paper PDF](https://www.cse.chalmers.se/~uffe/HighResolutionSparseVoxelDAGs.pdf); search-snippet figures, paper tables not checked

### Inferences
What each representation captures **[est, reasoning]**:

| Representation | Overhangs | Cave openings | Canopies | Thin structures (1-block walls, poles) | Player builds | Water | Leaks hidden data (x-ray) |
|---|---|---|---|---|---|---|---|
| Heightfield, 1 layer (height + top block) | no | only as a dip seen from above | top of canopy only | kept if the reduction is "max height" or "solid wins"; lost with point sampling | yes, as a coloured raised footprint | needs a water field (surface + depth), as Veloren plans | no: surface only |
| Heightfield, 2 to 3 layers (top + ground under canopy or overhang + water) | one level | no | yes | as above | mostly | yes | small |
| Column runs (DH) | yes, any number | yes, as gaps in a column | yes | widened ("solid wins" ignores air) | yes | yes, as a run | **yes**, unless hidden runs are culled; DH culls them only in some compression modes |
| Voxel pyramid (Voxy) | yes | yes at L1-L2; closed by "solid wins" at coarse levels | yes, swollen | widened at each level | yes | yes, as a block | **yes**: the whole volume, including caves |
| SVO / DAG | yes | yes | yes | yes | yes | needs materials, which break dedup | yes |
| Instances (Veloren objects) | n/a | n/a | trees as models | n/a | no | n/a | no |

- Downsampling rule: "solid wins / ignore air" (DH, Voxy) keeps thin walls and canopies but closes windows, doors and small cave mouths. A majority vote that counts air erases thin structures at the first level. For far terrain, "solid wins + topmost" matches what a viewer sees from afar.
- Bytes per tile (32 x 32 columns per tile at every level, so 1,024 columns) **[est]**:
  - Heightfield: u16 height (9 bits needed for 512) + u8 tile-palette block index + u8 water depth = 4 B/column, about **4 KiB raw**. Delta-predicted heights plus zstd: about **0.8 to 1.5 KiB** (smooth terrain compresses well; Veloren reports < 3 bits/column for its run-length horizon data). A second layer (ground under canopy) adds about 3 B/column.
  - Column runs: a compact run (u8 palette index + 9-bit bottom + 9-bit length, about 4 B; DH uses 8 B) x 3 to 6 surface-visible runs per column = 12 to 24 KiB raw, about **3 to 6 KiB** zstd.
  - Voxel pyramid: per column footprint, 1 to 2 surface-bearing 32³ sections; 4-bit palette indices = 16 KiB raw per section; zstd with mostly-uniform air or solid gives about **1.5 to 4 KiB per section**, so about **2 to 6 KiB per footprint**.
- Nesting: a quadtree of tiles keyed `(level, tx, tz)`, each tile 32 x 32 cells, one cell = 2^L x 2^L blocks. A level-L tile then covers 32·2^L blocks, so L0 is 1 chunk column, L1 2x2 chunks, L3 8x8 chunks, and each parent tile is a 2x2 reduction of its children (as DH does). This lines up with the 32-block chunk grid and with the 1/64 global map, which is L6.
- SVO/DAG: dedup works across the whole world, so a single block edit rewrites shared nodes, and a tile cannot be sent on its own without the shared node pool. Better suited to client GPU memory than to a server pipeline. Not recommended for the server format.

### Gaps
- No measured compression ratios for DH or Voxy LOD blobs. Their on-disk serializers were not read (DH's `FullDataSourceV2DTO`, Voxy's storage codec).
- Chunked LOD (Ulrich 2002), CDLOD (Strugar 2009) and Transvoxel (Lengyel 2010) were not fetched in this session. They are rendering-side (mesh tiles, morphing, smooth-isosurface seams). Transvoxel targets smooth isosurfaces and does not apply to blocky voxels **[unverified]**.
- The bytes per tile above are estimates. They need a measurement on Mossholm terrain (forests, caves, mountains).

---

## 2. Producing LOD: generator vs downsampling saved chunks vs hybrid, and incremental updates

### Takeaway
Shipping systems downsample real chunks. DH and VoxyServer voxelize chunks as they load, and LSS needs a pre-generated world. That keeps the LOD truthful, but every far chunk must first be generated, which costs CPU and storage in proportion to the area seen, not to player activity. A pure seeded generator allows the hybrid. Pristine terrain is sampled from the generator at the tile's resolution, at a constant cost per tile at any level. Only chunks that hold edits (already saved in SQLite, proportional to player activity) are downsampled, and they override the samples. Edits update one cell per level and are debounced.

### Cited Findings
- VoxyServer voxelizes chunks into Voxy's format as they load (`generateOnChunkLoad = true`), stores them per world, and backfills existing worlds by reading `region/*.mca` files. With dirty tracking on (default), block changes such as builds and explosions mark sections. Affected LOD sections are revoxelized and pushed to clients in batches every `dirtyTrackingInterval = 40` ticks (2 s). — [VoxyServer README](https://github.com/poosmacker/voxyserver)
- LOD Server Support (LSS) does not generate distant terrain outside the world border, recommends pre-generating the world (Chunky), and keeps an optional on-disk store of processed columns "which can use disk space comparable to the world". — [LSS on Modrinth](https://modrinth.com/mod/lod-server-support); [LSS README](https://github.com/VoX/lod-server-support)
- DH tracks per column a "generation step". More complete data replaces less complete data, and downsampled input only replaces empty or downsampled columns. Three flags (apply-to-parent, apply-to-children, regenerate-leaf) drive update propagation within root and leaf level bounds. — [DH FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- Mossholm's generator: a cold surface chunk costs a 0.58 ms median; with column samples cached, 0.14 to 0.59 ms. — `perf/budgets.json` (repository, 2026-12-21)

### Inferences
- **Generator-only** **[est]**: a heightfield tile of 1,024 cells needs 1,024 surface-column samples at any level, because one sample stands for 2^L blocks. A cold chunk samples 1,024 columns and also fills 32³ blocks, so a tile should cost **≤ one cold chunk: about 0.3 to 1 ms**, plus tree footprints. Point sampling aliases: thin features and single trees flicker or vanish between levels. Trees come from placement, which the generator knows, so stamp canopy footprints into the tile (max height + leaf block) or send them as instances, Veloren style.
- **Downsample-only** **[est]**: an L4 tile (16 x 16 chunk columns at 512 blocks) needs about 256 chunk columns x about 1.5 surface chunks x 0.58 ms ≈ 220 ms. A 128-chunk ring needs about 65k chunk columns, so about **55 s of CPU per new location**, plus storing those chunks. That violates ADR 0029: the cost follows the area seen, not activity.
- **Hybrid (recommended)**:
  1. Pristine cells come from the generator, deterministic and recomputable, so they never need to be persisted.
  2. When the persistence journal (ADR 0024) saves a chunk whose blocks differ from the generator output, mark the L0/L1 cells covering its footprint dirty.
  3. Debounce: VoxyServer uses 2 s; a per-tile window of 1 to 5 s is reasonable **[est]**. Then recompute each dirty L1 cell from the loaded chunk, which is in memory because a player is editing it. Propagate up: an L(n+1) cell is reduced from its 4 L(n) children, so each level touches 1 cell. Cost per edit burst is O(levels) ≈ 5 cell reductions + about 5 tile re-encodes.
  4. Bump the tile's `revision` (u32 or u64).
  5. Push the new tile only to players whose ring contains it and whose sent revision is older.
- Pristine vs edited seam: a pristine L3 cell is a point sample, while an edited one is a reduction of finer cells. They can differ even where the edit is invisible. Mitigation: build pristine cells with the same reduction over a small sample set (for example 2x2 samples), or limit edited-cell overrides to columns whose surface really changed (height, top block or water). This needs a prototype.
- Caves and digging: a mine shaft is a hole of 1 to 3 cells. "Solid wins" closes it at L2 and above, which is fine at > 750 blocks **[est]**. Only sky-visible surface changes matter: if the generator's top equals the saved chunk's top, the column is not "edited" for LOD purposes. Most digging underground then triggers no LOD work.

### Gaps
- No published numbers found for DH's or VoxyServer's server-side cost per section or per edit.
- The cost of sampling one surface column in Mossholm's generator (with 3D density, caves and trees) is not isolated. A `surface_columns` bench is needed.

---

## 3. Caching and persistence

### Takeaway
SQLite is a sound store for tiles of 1 to 6 KiB: blobs under about 100 KiB read faster from the database than from separate files. DH itself uses SQLite. Persist only **edited** tiles (proportional to activity) plus a bounded LRU of pristine tiles. Key pristine data by generator version, so a generator change invalidates it with no scan.

### Cited Findings
- SQLite's own measurements: blobs under about 100 KB read faster from the database than from separate files. At 10 KB the database wins 1.5 to 2.4x depending on page size, with 8 to 16 KiB pages best. At 1 MB, files win. With 3.19.0, 10 KB blobs read and write about 35 % faster than direct file I/O. — [SQLite: Internal Versus External BLOBs](https://www.sqlite.org/intern-v-extern-blob.html)
- zstd 1.5.7 -1 gives ratio 2.896 at 510 MB/s compression and 1,550 MB/s decompression; lz4 1.10.0 gives 2.101 at 675 / 3,850 MB/s (Silesia corpus). Small data compresses poorly because "there is no past to build upon". A trained dictionary helps "dramatically" on records of about 1 KB, with the gains concentrated in the first few KB, one dictionary per data type. — [zstd README](https://github.com/facebook/zstd)
- DH stores its LOD in SQLite and migrates its format automatically (2.x). — [DH 2.4.0 changelog](https://modrinth.com/mod/distanthorizons/version/2.4.0-b-1.20.4)
- LSS caps its store with `storage.lod_store.max_size_mib` (uncapped by default) and pauses generation and store writes below 2 GiB free disk. — [LSS README](https://github.com/VoX/lod-server-support)
- VoxyServer's store "can be safely deleted to regenerate all LOD data": the LOD is a derived cache. — [VoxyServer README](https://github.com/poosmacker/voxyserver)

### Inferences
- Schema sketch **[est]**: `lod_tile(level, tx, tz, revision, gen_version, data BLOB, PRIMARY KEY(level, tx, tz))`, written through the existing single writer thread in batches, never from the tick (INV-09).
  - Pristine tiles are not stored, or are stored in a separate droppable table keyed with `gen_version`.
  - Edited tiles store the merged result plus the `gen_version` they were merged against. On a generator change, recompute them lazily from the saved chunks, which remain the truth.
  - The whole LOD is a cache: deleting it must never lose data (the VoxyServer property).
- Zstd with a dictionary trained on Mossholm tiles fits 1 to 4 KiB tiles, where plain zstd is weakest. Level 1 to 3 is enough: decompression at 1.5 GB/s is negligible.
- Whole-world disk size if every heightfield tile were precomputed (65,536² world, about 1.2 KiB per tile) **[est]**:

| Level | Cell (blocks) | Tile side (blocks) | Tiles | Size |
|---|---|---|---|---|
| L1 | 2 | 64 | 1,048,576 | about 1.2 GiB |
| L2 | 4 | 128 | 262,144 | about 0.3 GiB |
| L3 | 8 | 256 | 65,536 | about 77 MiB |
| L4 | 16 | 512 | 16,384 | about 19 MiB |
| L5 | 32 | 1,024 | 4,096 | about 5 MiB |
| Total | | | | **about 1.6 GiB** |

  Column runs would be about 4x, so about 6 to 9 GiB; a voxel pyramid about 3 to 5x. Precomputing is unnecessary: generation per tile is cheap, so a tile is generated on demand and kept in an LRU cache.
- Edited storage stays small **[est]**: 10,000 edited chunk columns → about 2,500 L1 tiles + about 800 higher → about 3,300 tiles x 1.2 to 5 KiB ≈ **4 to 16 MiB**.
- Coarse levels at startup: the ADR 0016 map is L6 (64-block cells), too coarse for 2 to 4 km (see §5). An L5 pass at startup would be 2,048² = 4.2M column samples. At about 0.5 µs per column, derived from 0.58 ms per 1,024-column chunk, that is about **2 s single-threaded** **[est]**. That would let L4/L5 tiles be served from memory (about 4.2M x 4 B = 16 MiB raw) and stays constant per world, like the global map.

### Gaps
- No measured zstd ratio on voxel heightfield tiles. Run it on generated Mossholm tiles, with and without a trained dictionary.

---

## 4. Cost model, bandwidth, prioritisation

### Takeaway
With the hybrid, server cost is (a) tile generation for areas that players' rings newly cover, shared through an LRU and bounded by a worker budget, plus (b) edit propagation proportional to edits. Both follow activity. A heightfield ring to 128 chunks is about 1,400 tiles ≈ 1.5 to 2 MiB per player on join, and a few KiB/s while walking **[est]**. Existing mods bound streaming per player and per tick.

### Cited Findings
- VoxyServer defaults: `lodStreamRadius = 256` chunks; `maxSectionsPerTickPerPlayer = 10`; `sectionsPerPacket = 50`; `tickInterval = 5` ticks; `workerThreads = 3`. Sections stream outward from the player in a spiral, and new sections are sent as the player moves. — [VoxyServer README](https://github.com/poosmacker/voxyserver)
- LSS defaults: LOD distance 512 chunks (Overworld/End) and 64 (Nether). Network caps are in MiB/s before compression (defaults not given). Serving from loaded chunks has a time budget of 3 ms per 50 ms tick per thread, shared by all players. Terrain is compressed by LSS and not compressed again by the game. — [LSS README](https://github.com/VoX/lod-server-support)
- DH: `maxDataTransferSpeed` reportedly defaults to 500 (units not confirmed in what I read), and must be raised on both the client and the server. `generationRequestRateLimit` is the number of LOD requests a client sends per second (a value of 20 seen); it also caps the server-side queue. — [Answer Overflow thread](https://www.answeroverflow.com/m/1373734909109342289) (community; page returned 429 when fetched, details from search snippets **[unverified]**)
- A failure case: on DH 3.3.3, after all players disconnected from a dedicated server, ten DH-IO threads kept reading and decoding LOD blobs for > 25 minutes (about 55 to 60 % CPU). The suspected cause is an unthrottled retry loop in the request handler. — [DH issue #1362](https://gitlab.com/distant-horizons-team/distant-horizons/-/work_items/1362) (cause unconfirmed; no maintainer reply seen)
- Clipmaps refill the grid incrementally as the viewer moves, which bounds the work per movement step. — [Hoppe, geometry clipmaps](https://hhoppe.com/proj/geomclipmap/)

### Inferences
- Tile counts per level follow from the clipmap rule. If level L covers the square ring from half-side R to 2R, with a tile side of R/6, every level holds (4R)² − (2R)² = 12R² of area / (R/6)² = **432 tiles**, whatever the level **[arithmetic]**.
- Movement cost **[est]**:
  - The ring at level L shifts when the player crosses one tile of that level: 64 blocks at L1, 128 at L2, 256 at L3.
  - Each shift brings about 24 new outer tiles, plus inner-edge swaps between levels.
  - Walking at about 5 blocks/s: L1 shifts every about 13 s → about 50 tiles x 1.2 KiB / 13 s ≈ **5 KiB/s**, and coarser levels add about half again. Total under about 10 KiB/s.
  - Fast flight at 30 blocks/s: about **50 KiB/s**.
  - Server egress for 1,000 walking players ≈ 10 MB/s (80 Mbit/s), so a server.ron cap per player and in total is needed.
- Sharing: players in one region share their outer rings almost entirely, because the L3/L4 tiles of two players 200 blocks apart are the same tiles. Keep an LRU of encoded tiles keyed by `(level, tx, tz, revision)`, encoded once and sent to many.
  - Worst case: 1,000 scattered players x 1,408 tiles x 1.2 KiB ≈ 1.7 GiB, so cap the LRU (for example 256 MiB) and regenerate, since generation is cheap.
- Generation budget **[est]**:
  - A fresh join in an untouched area is about 1,400 tiles x about 0.5 ms ≈ **0.7 s of one core**.
  - With a budget of N tiles/s per worker (for example a pool of 2 workers with a per-player share, near-first), the first visible ring (L1) arrives in < 0.3 s and the rest within seconds.
  - The bounded work queue is cancellable: drop jobs for players who left or moved, which avoids the DH #1362 runaway.
- Priority: distance first (inner levels first), then view direction (frustum or heading cone at the same distance); never block full-chunk streaming, which keeps precedence.
- Resend on movement: the server keeps a per-player set of `(tile, revision)` sent, like the chunk AOI. It sends only tiles entering the ring or with a newer revision, and sends "forget" for tiles leaving beyond a hysteresis margin (for example 1 tile) to avoid flapping at boundaries.
- Rejoin: the client may keep a disk cache (DH and LSS do, per server). The server can accept a bounded "I have `(tile, revision)`" summary, checked against the ring (see §5), to skip resends. Optional, as a later step.

### Gaps
- DH's defaults for bandwidth and request rate are not confirmed from primary docs (the DH wiki and settings reference were not fetched).
- No published numbers for bytes per player per second for DH, LSS or VoxyServer.

---

## 5. Security against a hostile client

### Takeaway
Existing Minecraft mods let the client drive requests. DH clients send LOD requests at a rate limit; LSS and VoxyServer cap client-requested radii at server maxima. For Mossholm, the server alone chooses tiles from the authoritative position (INV-01/02). Clients send at most a bounded cache summary. Only sky-visible surface data is sent, because a full column-run or voxel LOD is an x-ray of caves and hidden bases.

### Cited Findings
- VoxyServer: client preferences (radius, max sections per tick) "are capped at server maximums"; that is the only enforcement it describes. Its README mentions no authentication, no access control and no DoS protection beyond rate limits. — [VoxyServer README](https://github.com/poosmacker/voxyserver)
- LSS applies anti-x-ray masking to terrain before sending it and offers `service.require_permission` (`lss.use`). Far players are visible to 2,048 blocks by default, and a client can opt out of sharing its position. — [LSS README](https://github.com/VoX/lod-server-support); [LSS on Modrinth](https://modrinth.com/mod/lod-server-support)
- DH: clients send LOD generation requests limited per second (`generationRequestRateLimit`), which also caps the server queue. — [Answer Overflow thread](https://www.answeroverflow.com/m/1373734909109342289) **[unverified, community]**
- DH column data and Voxy sections both store the full vertical extent: runs anywhere in the column, and 32³ volumes. Culling of hidden data in DH depends on the compression mode. — [DH FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java); [Voxy WorldSection.java](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/WorldSection.java)

### Inferences
- Rules for Mossholm **[design proposal]**:
  - No client-chosen tile coordinates. The server computes the ring from the player's authoritative position and its own server.ron radius; a client "view distance" can only lower it.
  - Server-side caps per player: tiles/s, bytes/s, a queue length; plus a global generation budget per tick or per worker.
  - If a cache summary exists, it is bounded (≤ the ring's tile count, about 1,408 entries). Entries outside the ring are dropped, and the summary is rate-limited (one per join or teleport).
  - The LOD content contains only what is visible from the sky or the sides at that distance: heightfield, top block, water, canopy. It never contains underground runs.
- Gameplay or privacy leak to decide: far LOD reveals player bases up to 4 km away. That is acceptable in a sandbox and was raised by LSS's opt-out for far players, but it is an owner decision. A heightfield shows a base's roof footprint and colour, not its interior.
- The cost of a hostile client is bounded because it cannot ask for anything. Moving fast (teleport, flight) only triggers ring shifts, capped by the per-player tiles/s limit and the shared LRU. Movement speed is itself server-validated.

### Gaps
- None of the three mods documents a threat model. No source found on LOD-specific exploits, such as using LOD to locate bases in survival servers.

---

## 6. Worked numbers for Mossholm (all [est] unless stated)

### Takeaway
A heightfield clipmap of 32 x 32-cell tiles, with levels L1 to L4 from 12 to 128 chunks, is about 1,400 tiles, about 5.6 MiB raw and **about 1.2 to 2 MiB compressed** per player on join. It costs about 0.7 s of one core in a pristine area, and a few KiB/s while walking. Column runs or a voxel pyramid would be about 3 to 5x the bytes, and would leak underground data unless culled.

### Cited Findings
- Cold surface chunk: 0.58 ms median; warm 0.14 to 0.59 ms. — `perf/budgets.json` (repository, 2026-12-21)
- Global map: 1,024² nodes, one per 64 blocks. — `docs/GLOSSARY.md` (repository)
- Constant cells per nested ring (clipmap principle). — [Hoppe, geometry clipmaps](https://hhoppe.com/proj/geomclipmap/)

### Inferences
Ring layout:
- Full chunks to 12 chunks (384 blocks).
- L1 (2-block cells) 384 to 768 blocks.
- L2 (4) 768 to 1,536.
- L3 (8) 1,536 to 3,072 (96 chunks).
- L4 (16) 3,072 to 4,096 (128 chunks).

Screen error: on a 1920 px wide, 90° horizontal FOV screen, about 21 px per degree. A 2-block cell at 384 blocks subtends 0.30° ≈ **6 px**, and 3 px at 768. Each level keeps this 3 to 6 px band, and a 16-block cell at 3,072 blocks is again 6 px. The 1/64 global map (L6) would be about 19 px per cell at 4 km, too coarse as the only far data.

| Level | Cell | Tile side | Ring (blocks) | Tiles | Raw (4 B/cell) | Heightfield zstd (about 1.2 KiB) | Column runs (about 4.5 KiB) | Generation at about 0.5 ms/tile |
|---|---|---|---|---|---|---|---|---|
| L1 | 2 | 64 | 384 to 768 | 432 | 1.7 MiB | 0.5 MiB | 1.9 MiB | 0.22 s |
| L2 | 4 | 128 | 768 to 1,536 | 432 | 1.7 MiB | 0.5 MiB | 1.9 MiB | 0.22 s |
| L3 | 8 | 256 | 1,536 to 3,072 | 432 | 1.7 MiB | 0.5 MiB | 1.9 MiB | 0.22 s |
| L4 | 16 | 512 | 3,072 to 4,096 | 112 | 0.4 MiB | 0.13 MiB | 0.5 MiB | 0.06 s |
| **Total to 128 chunks** | | | | **1,408** | **5.5 MiB** | **about 1.65 MiB** | **about 6.2 MiB** | **about 0.7 s of one core** |
| (to 64 chunks, L1+L2+part of L3) | | | 384 to 2,048 | about 1,060 | 4.1 MiB | about 1.2 MiB | about 4.7 MiB | about 0.5 s |

- A 2-layer heightfield (canopy top + ground under it) adds about 3 B/cell: about 2.5 to 3 MiB total compressed.
- Join at a per-player LOD cap of 256 KiB/s: about 7 s for the full heightfield ring; the L1 ring alone (0.5 MiB) in about 2 s.
- Downsample-only alternative: about 55 s of CPU and about 100k chunks generated and saved per new location, ruled out by ADR 0029.
- Edit propagation: about 5 cell reductions and about 5 tile re-encodes (about 1.2 KiB each) per debounced edit burst. Pushed only to players whose ring holds the tile: microseconds of CPU, a few KiB of egress.
- Recommendation for the next stage's ADR:
  - Server heightfield tiles, as ROADMAP P8 already says, with per-cell height + top block palette index + water depth, and optionally a second layer.
  - Tree canopies stamped in from generator placement, or sent as instances.
  - Hybrid production: generator for pristine data, downsampled saved chunks for edited data.
  - Revisioned tiles; SQLite for edited tiles only; a bounded LRU for pristine tiles.
  - Server-chosen rings with per-player caps.
  - Measure first: the time to sample one surface column, and the zstd ratio of real tiles.

### Gaps
- Every per-tile byte and time figure above is an estimate. It needs a bench on generated Mossholm terrain before any ADR fixes budgets: tile encode size (plain zstd and with a dictionary), per-tile generation time, and an L1 to L4 visual check.
- Walking speed and the server egress budget for Mossholm are not taken from the repository; the 5 blocks/s figure is an assumption.
