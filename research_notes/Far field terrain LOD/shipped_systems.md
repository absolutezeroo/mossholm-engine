# Far-field terrain LOD in shipped and open voxel games (multiplayer and server involvement)

Scope: how existing voxel games and mods let players see terrain kilometres away: data format, LOD levels, where LOD data comes from (generator, saved chunks, or both), updates after building or digging, storage, transport to clients, and measured costs. Mossholm context: 32^3 chunks, a 65,536^2 world, 512 high, an authoritative server for 100-1000 players, full chunks to ~10-12 chunks and LOD to ~2-4 km.

Licence note: Distant Horizons is LGPL and Voxy is ARR ("All Rights Reserved", [Modrinth](https://modrinth.com/mod/voxy)). Everything below describes ideas in prose and copies no code.

Research date: 2026-12-21. Mod-page claims are marked "(self-description)".

---

## 1. Distant Horizons (Minecraft mod): format, generation, storage, server support, costs

### Takeaway
DH stores far terrain as a quadtree of 64x64-column sections. Each column is a top-to-bottom list of 64-bit "data points" (an id for the block plus biome pair, bottom Y, height, sky and block light). Coarser levels merge 2x2 columns. Everything lives in one SQLite file per dimension. Since 2.3.0 (2025) a server-side install generates LODs (by running the real world generator), sends them on request, pushes "real-time updates" after chunk changes, and on join resyncs LODs whose timestamps changed. The default per-player cap is 500 KB/s, and a global cap exists but is off by default.

### Cited Findings
**Data format**
- A full data point is one 64-bit value. From the low bit up: an id of 32 bits (only 31 used, since negative ids are rejected), height of 12 bits ("how many blocks tall the data point is"), bottom Y of 12 bits (an unsigned offset from the level's minimum height), sky light of 4 bits and block light of 4 bits. There is no flags field. The class calls itself the point that "contains the most information and is the source of truth used when creating render data" — [DH core, FullDataPointUtil.java (main)](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/util/FullDataPointUtil.java)
- One `FullDataSourceV2` section is `WIDTH = 64` columns per side, so 4,096 columns. Each column is a list of packed data points ordered top to bottom (index 0 is the highest). The id indexes a per-section `FullDataPointIdMap` of (biome, block state) pairs, and the map is compacted after each update (`removeUnusedIdsAndRemap`) so it cannot grow without bound — [DH core, FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- Since each column is a run-length list of vertical spans, one column can describe several solid spans with air between them. So overhangs, floating terrain and caves can be represented at full detail. Hidden points may be culled, depending on a per-column "world compression mode" (`MERGE_SAME_BLOCKS` or not) — [FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- **Downsampling (fine to coarse):** four finer columns merge into one coarse column. The Y boundaries of all four are collected, the midpoint of each resulting slice is sampled, and the most common non-air id wins. Light is averaged only over the sub-columns that hold the winning id (this avoids water-surface light bleeding downward), and adjacent identical slices are combined — [FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- **Coarse to fine:** a coarse column can fill an empty finer column, which is then marked `DOWN_SAMPLED` so real data can replace it later. Each column carries a "world generation step" byte, and an incoming column replaces the stored one only if its step is at least as complete. A coarse column takes the minimum step of its four children, so completeness is never overstated. Same-level merges detect real changes (size, then point by point) and regenerate a hash — [FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- **Update propagation:** sections carry nullable `applyToParent`, `applyToChildren` and `regenerateLeaf` flags, which are persisted. An external `UpdatePropagator` walks them to rebuild parent levels after a leaf changes — [FullDataSourceV2.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)
- **Detail levels (third-party writer):** a tool that writes DH databases offline writes levels 0-3 ("64 to 512 blocks per section"), 64/16/4/1 rows per region for levels 0-3, and sets `ApplyToParent` on level-3 rows so that DH's propagator builds levels 4-6. Coarser levels use a port of DH's 2x2 column merge. Its rows follow `FullDataSourceV2DTO`. "Edge blobs" were added in DH 2.4.0b (November 2025), and the format is byte-identical from 2.4.0b to 3.3.4. The schema follows DH's update scripts from 3.3.0, with applied scripts recorded in a `Schema` table and a newer `Regenerate` column — [arnis PR #1440](https://github.com/louis-e/arnis/pull/1440) (third party; describes DH's format, not DH's own docs)
- **Size data point (third party):** Munich at 9 km^2 took 2,965 rows and 72 MB — [arnis PR #1440](https://github.com/louis-e/arnis/pull/1440)

**Storage**
- One SQLite file per dimension: `<world>/data/DistantHorizons.sqlite` on Minecraft 1.21.x, `<world>/dimensions/minecraft/overworld/data/DistantHorizons.sqlite` on 26.1+ — [arnis PR #1440](https://github.com/louis-e/arnis/pull/1440). For multiplayer clients the data goes under `.minecraft/Distant_Horizons_server_data/SERVER_NAME/` — [community FAQ gist](https://gist.github.com/Imajo24I/4d3c6eb064dd069e19602ae20ebd9cc7) (community, unofficial)
- History of the format: 2.0 alpha switched the journal mode from DELETE to WAL and made LZMA the default compression; 2.1.0 brought a "Massive database file size decrease" (old databases migrate but must be vacuumed by hand); 2.4.0 brought "Decreased new database size by about 40%" — as quoted in search results from [Modrinth 2.1.0-a](https://modrinth.com/mod/distanthorizons/version/2.1.0-a-1.20.1) and [Modrinth 2.4.0-b](https://modrinth.com/mod/distanthorizons/version/2.4.0-b-1.20.4) (changelog text seen only through search snippets)
- A user reported a ~50 GB database for "a very large render radius" on 2.0.x (anecdote, not a benchmark) — [Answer Overflow thread](https://www.answeroverflow.com/m/1276755245191532637) (community)
- Copies must include the `-wal` and `-shm` files to avoid corruption — [DH wiki, Server Owners](https://gitlab.com/api/v4/projects/distant-horizons-team%2Fdistant-horizons/wikis/1-user-guide%2F1-frequently-asked-questions%2F5-server-owners%2FServer-Owners)

**Generation modes**
- `generation.plan` (the "Distant Generator Plan") must not be `DISABLED` on either side. To pregenerate real chunks alongside LODs, set `generation.plan = CHUNKS_ONLY` and `generation.chunkMode = INTERNAL_SERVER`, ideally with C2ME for multithreading. The server command is `/dh pregen start <dimension> <x> <z> <radius in chunks>`. Pregeneration is "strongly recommended". Chunky (bulk chunk loading) also updates LODs, but is discouraged because fast loading can leave holes — [DH wiki, Server Owners](https://gitlab.com/api/v4/projects/distant-horizons-team%2Fdistant-horizons/wikis/1-user-guide%2F1-frequently-asked-questions%2F5-server-owners%2FServer-Owners)
- The 2.3.0-b changelog says "INTERNAL_SERVER" generation is back: the Minecraft server generates the real chunks, which is "more accurate" but costs world size and server-thread lag. It also added `assumePreExistingChunksAreFinished` — [Modrinth 2.3.0-b changelog](https://modrinth.com/mod/distanthorizons/version/2.3.0-b-1.21.1)
- Community reports on the other modes (unverified): "Features" mode builds far chunks in 3x3 windows, and in TerraFirmaCraft that left far terrain without trees until the real chunks loaded; "Surface" mode skips trees; "pre-existing chunks" only converts chunks that already exist — [tfg-dh mod page](https://www.curseforge.com/minecraft/mc-mods/tfg-dh), [DH issue #1060](https://gitlab.com/distant-horizons-team/distant-horizons/-/issues/1060). A third-party add-on, "Turbo for Distant Horizons", claims to build distant terrain from world noise without generating chunks — [CurseForge](https://www.curseforge.com/minecraft/mc-mods/turbo-for-distant-horizons) (self-description)

**Server support (2.3.0+, 2025)**
- Server support arrived in 2.3.0-b: dedicated and LAN servers, server LOD generation, and Multiverse handling — [Modrinth 2.3.0-b](https://modrinth.com/mod/distanthorizons/version/2.3.0-b-1.21.1). Paper, Spigot and Folia need a separate plugin. Server and clients should run the same DH version. The mod is optional on both sides — [DH wiki, Server Owners](https://gitlab.com/api/v4/projects/distant-horizons-team%2Fdistant-horizons/wikis/1-user-guide%2F1-frequently-asked-questions%2F5-server-owners%2FServer-Owners)
- **Protocol model** — [DH wiki, Server Owners](https://gitlab.com/api/v4/projects/distant-horizons-team%2Fdistant-horizons/wikis/1-user-guide%2F1-frequently-asked-questions%2F5-server-owners%2FServer-Owners):
  - On connect, the client asks the server for its config. If the server does not answer, the client falls back to converting the chunks it has loaded into LODs locally.
  - "Normal generation": the client *requests* an LOD, and the server loads a stored one or generates it, then sends it. **Clients cannot generate** on a DH server.
  - "Real-time updates": the server watches chunk changes, converts them to LODs in the background, and sends them to clients within a set distance (`realTimeUpdates.playerDistance`). No latency figure is given.
  - "Sync on load": the client sends the timestamps of the LODs it already holds, and the server returns those that changed.
- **Limits** (same source):
  - `common.playerBandwidthLimit` defaults to 500 KB/s (4 Mbit/s) per player (0 disables the cap).
  - `common.globalBandwidthLimit` caps the total across players but is off (0) by default.
  - "Adaptive transfer speed" is off by default.
  - `generation.requestRateLimit` and `syncOnLoad.rateLimit` cap requests per second and the number queued.
  - `generation.maxRequestDistance`, `realTimeUpdates.playerDistance` and `syncOnLoad.maxRequestDistance` bound each player's radius.
  - An optional global bound is `generation.bounds.radiusInChunks` around a centre chunk.
  - `levelKeyPrefix` separates the worlds of several servers behind a proxy (it defaults to the seed hash).
  - Too much LOD traffic causes "Timed out" kicks, and the fix is to lower the bandwidth.
- The wiki's 500 KB/s default is said to equal roughly 5-10 LODs per second in vanilla worlds — the official wiki as summarised by search results ([wiki page](https://gitlab.com/distant-horizons-team/distant-horizons/-/wikis/1-user-guide/1-frequently-asked-questions/5-server-owners/Server-Owners)). My direct fetch of the wiki did not reproduce this sentence, so treat it as lightly verified. A host reports its own cap of "8 megabit per player" — [VE server doc](https://ve-mc.com/doc/posts/distanthorizons/) (server-specific)
- **Client costs:** the 2.3.0-b changelog says memory was reduced so DH runs in about 2-4 GB depending on the CPU preset, the default render distance went from 128 to 256 chunks, and DH now fades between DH and vanilla rendering — [Modrinth 2.3.0-b](https://modrinth.com/mod/distanthorizons/version/2.3.0-b-1.21.1)

### Inferences
- Level L appears to mean a column width of 2^L blocks inside a 64-column section. Level 0 sections are 64 blocks wide, and level 6 sections are 4,096 blocks wide with one 64-block column each. This matches the "64 to 512 blocks per section" for levels 0-3.
- DH's wire unit seems to be a whole section (likely the same DTO as the database row, compressed). If 500 KB/s is about 5-10 LODs/s, one section costs roughly 50-100 KB on the wire. For Mossholm this means 1,000 players at DH defaults would be 500 MB/s (4 Gbit/s) of uplink. A global budget, priority by distance and change, and client-side caching with timestamp/hash resync are mandatory, not optional.
- DH's split between generator output (generation-step byte, `DOWN_SAMPLED`) and saved-chunk truth is the key idea for "player builds visible in LOD". Generated data is a placeholder that any more complete source replaces, and leaf edits propagate upward through dirty flags.
- Scaling the arnis figure (8 MB/km^2 for dense city data at levels 0-3) to Mossholm's 4,295 km^2 gives a few tens of GB if every leaf were stored. Storing only leaves for modified or visited areas, and generating the rest on demand, is the way out. (Rough, single data point.)

### Gaps
- No official DH figure for bytes per section on the wire, the compression codec used on the network, or the latency of real-time updates.
- No official DH database size per km^2. I did not read DH's network message classes (the repository was not explored beyond two files).
- The official meaning of each generation mode (Biome only, Surface, Features, Internal server) was not documented in what I could fetch; the community reports conflict.

---

## 2. Voxy (Cortex) and the third-party server bridges

### Takeaway
Voxy is a client-only, ARR-licensed, OpenGL 4.6 LOD renderer. It stores a 3D octree-like pyramid: 32^3 sections of 64-bit voxels (light, biome, block state), up to 5 levels, with child-existence masks, in a key-value store (RocksDB, later LMDB in forks). It has **no official server support**. The developers cite bandwidth as the reason. Third-party mods (VoxyServer, LOD Server Support, VSS) fill the gap.

### Cited Findings
- Self-description: "An LoD rendering mod for minecraft"; client-side; targets "opengl 4.6"; converts terrain into LODs "as you explore"; existing worlds can be imported with `/voxy import world "<name>"`; licence ARR; versions for 1.20.4 to 26.3 — [Modrinth](https://modrinth.com/mod/voxy), [GitHub repo](https://github.com/MCRcortex/voxy)
- `WorldSection` is a 32x32x32 cube (32,768 voxels) of 64-bit values, keyed by LOD level and x/y/z. It has an 8-bit child-existence mask (one bit per child in the finer 2x2x2 group), a count of non-empty blocks at level 0, dirty and save-queued flags, and a pool of up to 400 reused arrays — [WorldSection.java (dev)](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/WorldSection.java)
- `WorldEngine` defines a maximum LOD-layer constant of 4. `markDirty` forwards changes (a block-change flag and a child-existence flag, plus a neighbour mask) to a dirty callback and schedules a save. The section cache holds 2,048 sections with a heap of about 4 GB or more, else 1,024 — [WorldEngine.java (dev)](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/WorldEngine.java). (Whether the levels are 0..4, meaning 5 levels, or 0..3 is not settled by the excerpt.)
- The voxel id packs light into bits 56-63, a 9-bit biome into bits 47-55 and a 20-bit block state into bits 27-46. Air keeps only light ("air can mean void, cave or normal air"). Block states and biomes are mapped to compact sequential ids in persisted registries, migrated with the game's data fixer when versions change — [Mapper.java (dev)](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/other/Mapper.java)
- Storage is RocksDB with two column families and big-endian keys, with the LOD level in key bits 63-60 (0 = full resolution) — third-party converter notes summarised in [search results](https://github.com/ruzgarmc/Voxy-Recovery) (unverified). Some forks default to LMDB and migrate RocksDB and "SQLiteShared" saves — [EvModder fork](https://github.com/EvModder/voxy) (fork, unverified). One user reports the database growing about 500 MB/minute during pregeneration — [zalith-voxy](https://github.com/LXK-98/zalith-voxy) (anecdote)
- **No official server streaming.** In feature request #188 (13 Dec 2025), a collaborator said it was "not a planned feature" and proposed copying LOD files by hand. On 28 Feb 2026 the collaborator xirreal warned that streaming full LOD data could overload a server's bandwidth with several players, and said the `.voxy` folder can reach several GB. Users reported that hand-copied LODs went stale after fire or TNT, and asked for a per-world id behind proxies. Others proposed surface-only data and an anti-xray material blocklist. The thread was locked on 10 Mar 2026 — [voxy issue #188](https://github.com/MCRcortex/voxy/issues/188)
- **VoxyServer (GPL-3.0, Fabric, MC 1.21.11), self-description** — [GitHub](https://github.com/poosmacker/voxyserver):
  - Chunks are voxelized to Voxy's format on server chunk load (`generateOnChunkLoad = true`) and stored at `<world>/voxyserver/`.
  - Sections are streamed in a spiral outward from the player.
  - Defaults: `lodStreamRadius` 256 chunks, `maxSectionsPerTickPerPlayer` 10, `sectionsPerPacket` 50, `tickInterval` 5 ticks, `workerThreads` 3.
  - Block changes, including explosions, mark sections dirty. Dirty chunks are flushed every 40 ticks (2 s), revoxelized and pushed.
  - Existing worlds can be imported from region `.mca` files.
  - Clients may lower the radius and rate; the server caps them.
- A VoxyServer fork groups sections into 16x16-region units, and clients send region hashes on join so the server skips regions that are already current — [pohsblzisgwc/VoxyServer](https://github.com/pohsblzisgwc/VoxyServer) (self-description)
- **LOD Server Support (LSS, MIT, v0.24.1, 2026), self-description** — [GitHub](https://github.com/VoX/lod-server-support):
  - Bandwidth limits in MiB/s "before compression", with queues, pacing, and yielding to vanilla traffic.
  - Loaded-chunk serving has a time budget of 3 ms per 50 ms tick per thread, shared by all players (`lss.loadedServeBudgetMicros` = 3000).
  - Already-compressed data is not recompressed.
  - The server-side store of processed columns "can be comparable to the world itself", is uncapped by default (`max_size_mib`), and generation pauses below 2 GiB of free disk.
  - Anti-xray masking policy.
  - Changed tiles are rechecked after a 20-minute load interval on the DH path.
  - Critics say LSS streams full chunk sections rather than compact LODs — [voxy issue #188, PooSmacker, 9 Mar 2026](https://github.com/MCRcortex/voxy/issues/188)
- ASMP-Voxy fork: one LOD file per region with a spatial index; each existing section stores a compressed 32^3 payload of block, biome and light; empty sections have index entries without a payload; a Rust backend on the server — [ASMP-Voxy](https://github.com/Aero-SMP/ASMP-Voxy) (self-description)

### Inferences
- Voxy's model (a 3D pyramid of 32^3 sections, each coarser voxel covering 2^L blocks) maps directly onto Mossholm's 32^3 chunks. A level-L LOD section would cover 32*2^L blocks, so level 5 is 1,024 blocks. Unlike DH's column spans, it keeps caves and overhangs at every level, but it costs more bytes per area than a heightmap.
- The third-party servers agree on a few mechanics: per-player section rate caps (around 10 sections per tick), dirty-flush intervals of about 2 s, spiral ordering, region hashes on join, and server-side caps on a client's radius. These are cheap, proven patterns for Mossholm.
- The bandwidth warning from Voxy's own team and LSS's 3 ms/tick serving budget show that LOD serving must have an explicit CPU and bandwidth budget per tick, independent of player count (ADR 0029).

### Gaps
- I found no published Voxy figures for bytes per section, compression codec, or rendering cost. I could not fetch DeepWiki (HTTP 429) for the rendering pipeline, so the GPU-driven traversal and meshing details are unverified here.
- No measured bandwidth numbers from VoxyServer or LSS.

---

## 3. Bobby, vanilla render distance, and other server-side Minecraft mods

### Takeaway
Bobby is not an LOD system: the client caches the full chunks the server once sent and redraws them beyond the server's view distance. It shows real, but stale, terrain. "Bobby Share" adds a server side that streams chunks and invalidates edited ones.

### Cited Findings
- Bobby saves all chunks the server sends into `.minecraft/.bobby` and displays them when they are beyond the server's view distance. Cached chunks are display-only (not ticked). Normally you must have visited a chunk to see it, but an existing single-player world can seed the cache. Bobby is incompatible with other render-distance mods — [Bobby on GitHub](https://github.com/Johni0702/bobby), [CurseForge](https://www.curseforge.com/minecraft/mc-mods/bobby) (as summarised by search)
- Bobby Share (installed on both sides) streams chunk data from the server into the client cache and invalidates a chunk in real time when a player breaks or places a block or blows up terrain — [Modrinth bobby-share](https://modrinth.com/mod/bobby-share) (self-description, via search)

### Inferences
- Bobby's approach costs full-chunk bandwidth and disk on the client for every visited chunk. It does not scale to 2-4 km for new players, which is why DH and Voxy moved to compact LOD formats.

### Gaps
- Vanilla Java and Bedrock render- and simulation-distance mechanics (the server `view-distance` and `simulation-distance` keys, the 32-chunk client cap, Bedrock's own LOD for distant chunks) were not researched with sources in this pass. Treat any figures from memory as unverified.
- No source checked for "Far Horizons" or a "ServerSide LOD" mod by those names.

---

## 4. Veloren (Rust, open source)

### Takeaway
Veloren separates **terrain LOD** from **object LOD**. Terrain LOD is a per-chunk heightmap of the *whole world*: one RGBA colour, one altitude and east/west horizon angles per chunk. The server sends it once at login in `WorldMapMsg`, and the client renders it as a large grid mesh whose detail is set by `lod_detail`. Object LOD (trees, houses, airship docks) comes in "zones" of 32x32 chunks, built once from the world generator at server start and requested by the client one zone at a time. Neither reflects player edits.

### Cited Findings
- `WorldMapMsg` carries:
  - `dimensions_lg`, the log2 of the map size in chunks;
  - `rgba`, a u32 per chunk (RGB plus an alpha "reserved for future use");
  - `alt`, a u32 per chunk, with the altitude in bits 3-15 and the high bits reserved (a plan to store water depth in 7 bits);
  - `max_height`, a float used to scale the altitudes;
  - a `default_chunk` that stands in for the ocean outside the map, whose lower bound gives sea level;
  - `horizons` for west- and east-facing light: per chunk, a one-byte horizon angle and the approximate height of the tallest occluder, laid out to compress well, for soft shadows;
  - sites and POIs.
- The doc comment says the whole map is currently sent in one go, but the structure is meant to be local enough to be split into fragments later. Rivers are pre-rendered by the server into the map — [common/net/src/msg/world_msg.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/common/net/src/msg/world_msg.rs)
- The client converts `WorldMapMsg` (inside the `GameSync` init message) into `lod_base` (colour), `lod_alt` (altitude) and `lod_horizon` (packed horizon angles and heights) on a blocking task at connect — [client/src/lib.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/client/src/lib.rs)
- **LOD zones:**
  - Each zone is 32 terrain chunks wide (a constant) and holds a flat list of objects: a `u16` kind (26 kinds, including tree varieties, houses, desert, savannah, coastal and terracotta structures, and airship docks), an `i16` 3D position relative to the zone, `u8` flags (snow-covered, glow, 90 and 180 degree rotations) and an RGB colour — [common/src/lod.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/common/src/lod.rs)
  - Server side, `Lod::from_world` builds every zone of the world in parallel on rayon from `world.get_lod_zone` and keeps them in a `HashMap`. Missing zones return an empty zone. There is no update or invalidation method — [server/src/lod.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/server/src/lod.rs)
  - Client side, `tick_terrain` sends at most one `LodZoneRequest` every 5 seconds, for the nearest unloaded zone inside `lod_distance` (default 4.0, in zone units after clamping). Requests go out on the terrain stream. Zones beyond the distance are dropped each tick — [client/src/lib.rs](https://gitlab.com/veloren/veloren/-/raw/master/client/src/lib.rs)
- **Renderer:**
  - `voxygen/src/scene/lod.rs` builds a square terrain grid of `detail + 1` cells per side, with a hole in the centre where real terrain is drawn, walked in spiral order and with quads rotated per quadrant for consistent triangulation. It samples the `lod_base`, `lod_alt` and `lod_horizon` textures and a weather texture updated every frame.
  - `lod_detail` is clamped to 100-2500 at construction, but `set_detail` clamps it to 100-500, an inconsistency in the source.
  - Objects are instanced per `ObjectKind` from 26 `.obj` models (per-instance colour, glow), frustum-culled per zone group, and hidden when the camera is underground — [voxygen/src/scene/lod.rs (master)](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/lod.rs)
- **History:** terrain LOD shipped in 0.8 ("see all the world's terrain at any view distance"). Sprite and figure LOD came in TWiV 65. LoD objects (trees "visible far beyond the view distance") came in 0.13 (released 2022-07-23). TWiV 219 (22 Oct 2023) shows "The new LoD transition by @zesterer". New LoD tree types are in TWiV 226 — [TWiV 219](https://veloren.net/blog/devblog-219), [GamingOnLinux on 0.13](https://www.gamingonlinux.com/2022/07/free-and-open-source-multiplayer-voxel-rpg-veloren-version-013-is-out), [Veloren devblog index via search](https://veloren.net/blog/devblog-19)

### Inferences
- Veloren's terrain LOD costs the server nothing per player after login: it is a fixed array computed once from worldgen. It cannot show caves, overhangs or player builds, and water is shown only through the altitude, colour and sea-level fields.
- Splitting far data into (a) a 2.5D per-chunk heightmap and colour and (b) instanced objects per zone is cheap and fits ADR 0029. A Mossholm world of 2,048^2 columns of 32 blocks at about 8-12 bytes per column is roughly 32-48 MB uncompressed, too big to send at login as Veloren does. It would have to be split into tiles that are requested as needed, as the Veloren doc comment anticipates.
- The rate of one zone request every 5 s is very conservative and shows that Veloren treats object LOD as a slow background trickle.

### Gaps
- I did not confirm Veloren's chunk size (believed to be 32x32 columns) or the default world size from source here, and I did not read the shader that samples the heightmap. These are unverified.
- No figure for the bytes of `WorldMapMsg` or for LOD memory.

---

## 5. Vintage Story, Luanti, Hytale, and others

### Takeaway
None of these ships a built-in far-terrain LOD comparable to DH:
- **Vintage Story** relies on mods: Farseer is a static server-built heightmap, and Distant Vistas is a client cache of walked terrain.
- **Luanti** has had far-view proposals since 2015, none merged.
- **Hytale** (unverified, from host documentation) has a server `MaxViewRadius` of chunks, default 12, and no documented LOD.

### Cited Findings
- **Vintage Story, base game:**
  - The view distance slider moves in steps of 32 blocks, and "over 512 blocks may lead to a crash due to running out of VRAM" (page verified for 1.19.7) — [VS wiki Settings](https://wiki.vintagestory.at/Settings).
  - A 2024 forum post says up to 1,536 blocks of real, fully simulated view distance is possible — [VS forum](https://www.vintagestory.at/forums/topic/13311-what-about-view-range/).
  - The server cap is `MaxChunkRadius`, and chunks are 32x32 — [VS Server Config](https://wiki.vintagestory.at/index.php/Server_Config).
  - Forum developers said terrain that changes by itself makes static LOD hard to keep accurate — [VS forum "lods"](https://www.vintagestory.at/forums/topic/11210-lods) (as summarised by search; the developer attribution is unverified)
- **Farseer (VS mod by badgerson, 1.4.0, created 2025-04-05), self-description** — [mod page](https://mods.vintagestory.at/show/mod/22371):
  - A 2D heightmap rendered to look like atmospheric fog, about 4,000 blocks by default, with no trees or buildings.
  - Heightmaps are built from chunk data, partly by generating far chunks around players that are not saved.
  - They are stored in a server database and sent to players as needed, and are "100% static": they never update after edits.
  - `HeightmapGridSize` defaults to 128 (a power of two up to 512; higher values raise file size and bandwidth "exponentially"). `MaxClientViewDistance` defaults to 4096. `GenRealChunks` defaults to false.
  - Users report lag, stutter and memory growth.
- **Distant Vistas (VS mod by IllLeroySquad, 1.1.12, MIT lineage via Vintage Horizons and Farseer), self-description** — [mod page](https://mods.vintagestory.at/show/mod/65544):
  - Client-side; draws far land from ground the player has walked, cached in ModData.
  - Optional Farseer fill out to 16,384 blocks. `.dvdetail` (default 320 blocks) sets the range of full detail.
  - An optional server assist (`.dvgen`) pregenerates the cache from the seed.
  - The author reports about 0.3 ms per frame, with spikes to about 13 ms.
  - Users report +10 to 30 GB of RAM, and earlier builds grew ModData to about 50 GB before eviction was added.
- **Luanti:**
  - celeron55's "Far map" PR #3502 (opened 30 Dec 2015, closed unmerged 10 Jun 2019) used "FarBlocks" showing one representative node per group. It had `far_map_allow_generate` for server-side generation and a client-requested send rate.
  - Testers ran far ranges of 2,000 and 1,024 (about 2 GB of RAM at 23 FPS).
  - Reported problems: far blocks fully lit at night, memory leaks — [PR #3502](https://github.com/luanti-org/luanti/pull/3502)
  - Issue #14502 (Mar 2024, closed as duplicate): contributor lhofhansl said past neglect came from slow server-to-client block transfer, that a viewing range of 1,000 already runs at 30-60 FPS on medium hardware, and that the project is "ready to finally tackle LOD" — [issue #14502](https://github.com/luanti-org/luanti/issues/14502)
  - Issue #16093 (Apr 2025, open) has a fork with a client-only mesh LOD (blocky and slanted modes). Reported artefacts: gaps between faces, logs drawn as big cubes, slow updates when moving fast, see-through leaves. The issue lists three options: client mesh LOD, a client cache, or server-generated LODs — [issue #16093](https://github.com/luanti-org/luanti/issues/16093)
  - MapBlock compression moved to zstd on the wire — [PR #10788](https://github.com/luanti-org/luanti/pull/10788)
- **Hytale (unverified, host documentation only):** `MaxViewRadius` in `config.json` defaults to 12 chunks, which hosts describe as about 384 blocks, and hosts describe the cost as quadratic in view distance — [Apex Hosting](https://apexminecrafthosting.com/guides/hytale/how-to-change-the-max-view-distance-on-a-hytale-server/), [Bloom docs](https://docs.bloom.host/games/hytale/performance), [itechguides](https://www.itechguides.com/how-to-fix-a-hytale-server-not-loading-chunks/). The server mod "QuantumHy" adds per-client render budgets and entity LOD culling — [CurseForge](https://www.curseforge.com/hytale/mods/quantumhy) (self-description). I found no official Hytale statement on terrain LOD.

### Inferences
- Systems that are "static, from the generator" (Farseer, Veloren terrain) are cheap but never show builds. Systems that are "client cache of what you visited" (Bobby, Distant Vistas) show builds but go stale and grow without bound. Only a server-side store that is versioned and updated from chunk edits (DH server, VoxyServer) gives both, and it is exactly the part that costs bandwidth.

### Gaps
- Cube World, Teardown, Minecraft Bedrock and Space Engineers were not researched in this pass. I found no sources and attempted no claims.
- No official Hytale engine documentation on LOD exists, or none was found.

---

## 6. Cross-cutting: what each system captures, and transitions

### Takeaway
DH captures overhangs and caves (spans per column) and player builds (server real-time updates), with fading between DH and real chunks. Voxy captures full 3D at every level. Veloren and Farseer are 2.5D heightmaps that miss caves, overhangs and builds; Veloren compensates with instanced object LOD for trees and buildings.

### Cited Findings

| System | Overhangs / caves | Trees / canopies | Water | Player builds | Transition |
|---|---|---|---|---|---|
| DH | Yes, multiple vertical spans per column ([FullDataSourceV2](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/fullData/sources/FullDataSourceV2.java)) | Depends on the generator mode; "Surface" lacks trees (community) | Light-averaging rule avoids water-surface bleed (same source) | Yes, with the server's real-time updates; client-only DH converts loaded chunks ([wiki](https://gitlab.com/api/v4/projects/distant-horizons-team%2Fdistant-horizons/wikis/1-user-guide%2F1-frequently-asked-questions%2F5-server-owners%2FServer-Owners)) | Fade between DH and vanilla since 2.3.0 ([changelog](https://modrinth.com/mod/distanthorizons/version/2.3.0-b-1.21.1)) |
| Voxy | Full 3D voxels at every level ([WorldSection](https://raw.githubusercontent.com/MCRcortex/voxy/dev/src/main/java/me/cortex/voxy/common/world/WorldSection.java)) | Yes, as voxels | As a block state | Only what the client loaded; third-party servers push dirty sections every 2 s ([VoxyServer](https://github.com/poosmacker/voxyserver)) | Not documented |
| Veloren | No, heightmap only ([world_msg.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/net/src/msg/world_msg.rs)) | Instanced LoD tree models per zone ([lod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/lod.rs)) | Sea level from `default_chunk`; water depth bits planned | No, zones never update ([server lod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/lod.rs)) | "New LoD transition" (2023, [TWiV 219](https://veloren.net/blog/devblog-219)) |
| Farseer (VS) | No, a 2D heightmap | No | Not stated | No, "100% static" ([mod page](https://mods.vintagestory.at/show/mod/22371)) | Fog-like silhouettes |
| Bobby | Yes, real chunks | Yes | Yes | Stale unless Bobby Share invalidates ([Modrinth](https://modrinth.com/mod/bobby-share)) | None; same renderer |

- Popping and holes: Chunky-style fast loading can leave holes in DH LODs ([wiki](https://gitlab.com/api/v4/projects/distant-horizons-team%2Fdistant-horizons/wikis/1-user-guide%2F1-frequently-asked-questions%2F5-server-owners%2FServer-Owners)). A Luanti LOD prototype showed gaps between faces and slow LOD updates when moving fast ([issue #16093](https://github.com/luanti-org/luanti/issues/16093)). Farseer's partial generation is slow at first ([mod page](https://mods.vintagestory.at/show/mod/22371)).

### Inferences for Mossholm (labelled as inference, not findings)
- **Format:** DH-like column spans (id, bottom, height, light in 64 bits) are compact for a 512-high world with caves and overhangs. A Voxy-like 3D pyramid of 32^3 sections aligns with our chunk size and keeps 3D shape at every level. Either works. The DH "most common non-air id per slice, light from the winners" downsampling rule and the generation-step and `DOWN_SAMPLED` precedence rules are worth reusing as ideas.
- **Sources:** DH and VoxyServer both combine (a) LODs from saved or loaded chunks with (b) generator output for areas never visited, and mark generator data as lower precedence. With ADR 0029, building LOD for an unvisited area should be a pure function of the seed (cacheable, never ticked). Only edited regions need stored leaves and dirty propagation, bounded by edit activity, which follows players.
- **Network:** every server-capable system uses pull plus timestamp/hash resync on join, per-player rate and bandwidth caps, distance caps, and spiral or nearest-first ordering. For 1,000 players, a *global* budget (which DH leaves off by default) and serving from a cache without regenerating per player are essential. The Voxy team's own bandwidth warning confirms the risk.
- **Security:** anti-xray masking of far LOD (from LSS and the Voxy issue thread) matters because a 3D LOD exposes caves and ores far away. A surface-only or masked LOD for far levels is a design choice to make explicitly.

### Gaps
- No public, measured comparison of popping or transition quality between systems.
- No measured per-player server CPU cost for DH's real-time updates or for LOD generation time per section, from any project.
