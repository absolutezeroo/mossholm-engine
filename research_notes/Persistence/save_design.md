# World and player save design: what to save, when, and how it is organised

Scope: persistence of an authoritative-server voxel MMO whose terrain is generated on demand from a seed (only modified chunks need saving), played in single player through the integrated server (ADR 0018) and later in multiplayer. Inputs read first: ADR 0006 (SQLite amendment), ADR 0024 (ordered item journal), ADR 0020 and spec step C2 (`world.ron` locked at creation), ADR 0018, `reports/Configuration system.md`, `docs/INVARIANTS.md`, and the current code (`crates/game_server/src/world.rs`, `world/unload.rs`, `crates/game_persistence/src/lib.rs`). SQLite durability and duplication root causes are already covered in `research_notes/Item system/inventory_persistence.md` (Q2, Q3) and are not repeated here, only referenced.

Conventions: **[src]** = read in the linked source during this research (2026-12-09/10); **[secondary]** = hosting guide, forum or search snippet, weaker; **[unverified]** = not confirmed in a source, from reasoning or memory; **[inference]** = my recommendation derived from the sources. Nothing was compiled or run.

---

## 0. Where the project stands today

- `game_persistence` is an empty placeholder (`lib.rs` only silences unused dependencies; `migrations/` is empty; `sqlx`, `tokio`, `zstd` are commented out in its `Cargo.toml`; the workspace pin still says `sqlx = "0.8"` with a "VERIFY" comment, while ADR 0024 chose sqlx 0.9.1).
- `game_server` already tracks modified chunks: `ChunkResidency::mark_modified` (`world/unload.rs`) marks a chunk **before** the edit is applied, and a modified chunk is never unloaded. A `ponytail` comment says chunk persistence will lift this and let the per-client quota (`max_modified_chunks_per_client`) follow the `PlayerId` instead of the connection (INV-20 also asks for that before X1).
- `ChunkMessages` already holds, per loaded chunk, the encoded `ChunkData` payload at its latest `ChunkRevision` (uniform block id, or `encode()` bytes). That is exactly the bytes a save needs: **no second encode** is required to persist a chunk [inference].
- The spawn point is a `const SPAWN_COLUMN` with a `ponytail` comment pointing to `world.ron` (C2).
- ADR 0018: the integrated server runs on its own thread; the client raises an `Arc<AtomicBool>` stop flag and `join()`s the server thread; "the server saves before exiting, off the tick (INV-09)"; it also saves on pause.

---

## 1. Minecraft (Java and Bedrock)

### 1.1 World folder (Java)

- `level.dat` "Stores global information about the world"; `level.dat_old` is "A backup of the previous level.dat file", and "When a world is loaded, the current `level.dat` is backed up to `level.dat_old`". `session.lock` is "Used to give write access to the last program to modify this file" (content: a snowman). Terrain in Anvil `region/r.<x>.<z>.mca`, entities in `entities/`, points of interest in `poi/`, per-player files in `playerdata/`, world-wide data (game rules, scoreboards) in `data/`, per-player `stats/` and `advancements/`, `datapacks/`. The 26.1 snapshot 6 restructure moved dimensions under `dimensions/minecraft/<dim>/…`, players under `players/data`, `players/stats`, `players/advancements`, and moved `WorldGenSettings` out of `level.dat` into `data/minecraft/world_gen_settings.dat`. [src: [Java Edition level format](https://minecraft.wiki/w/Java_Edition_level_format)]
- `level.dat` holds `DataVersion`, a `Version` compound (id, name, series, snapshot flag) and `LastPlayed` (Unix ms). The single player's data used to be the `Player` tag of `level.dat` ("That data overrides any `<player>.dat` file with the same player name", [Player.dat format](https://minecraft.wiki/w/Player.dat_format)); 26.1 snapshot 6 replaced it with a `singleplayer_uuid` int array "referencing the player data file to use". [src: level format page] → Mojang moved **away** from a special-case host player stored in the world header towards "the host is just a player with an id".
- Player data fields: `Dimension` + `Pos` (last location), abilities `flying`, `mayfly`, `instabuild`, `invulnerable`, `mayBuild`, `flySpeed`, `walkSpeed`; `Inventory`, `EnderItems`, `SelectedItemSlot`; hunger, XP, game mode, `respawn`, `LastDeathLocation`, `RootVehicle`. Server files are named by UUID since 1.7.6-pre1. [src: [Player.dat format](https://minecraft.wiki/w/Player.dat_format)]. The page does not say when player files are written [gap].

### 1.2 Region (Anvil) container

- One file per 32×32 chunks; an 8 KiB header of two tables (1024 location entries: 3-byte sector offset + 1-byte sector count; 1024 last-update timestamps), 4 KiB sectors, each chunk = 4-byte length + 1 compression byte + payload. Compression ids 1 GZip, 2 Zlib, 3 none, 4 LZ4 (24w04a), 127 custom namespaced (24w05a). A chunk over 255 sectors is stored outside in `c.<x>.<z>.mcc`. [src: [Region file format](https://minecraft.wiki/w/Region_file_format)]
- `server.properties`: `region-file-compression` (`deflate` default, `lz4`, `none`; existing chunks "aren't automatically recompressed"); `sync-chunk-writes` default `true`: "This prevents data loss and corruption after a crash", but "can slow down the server due to I/O slowdowns". [src: [Server.properties](https://minecraft.wiki/w/Server.properties)] → the region container overwrites sectors in place, so without synchronous writes a crash can tear it. A transactional store avoids that class entirely [inference].

### 1.3 Every generated chunk is saved, with its generation status

- The chunk NBT has `Status` ("The chunk's world generation status", from `minecraft:empty` to `minecraft:full`; all others are *proto-chunks*), `DataVersion` ("Version of the chunk NBT structure"), `LastUpdate` ("Tick when the chunk was last saved"), `InhabitedTime`, and since 21w43a `blending_data` ("data to support blending new world generation with existing chunks"). [src: [Chunk format](https://minecraft.wiki/w/Chunk_format)]
- So Minecraft stores **every** generated chunk, even unmodified and even half-generated ones [inference from `Status` covering proto-chunks; the wiki does not say it in one sentence]. This is what lets it change the generator between versions: old chunks stay as saved, and 1.18 **blends** new terrain against them ("The biomes and terrain from old and new chunks now seamlessly blend, preventing the hard cut borders from before"; new terrain below y=0 is only added under non-air columns). [src: [Java Edition 1.18](https://minecraft.wiki/w/Java_Edition_1.18)]

### 1.4 Data versions and upgrades

- `DataVersion` is "a positive integer used in a world saved data to denote a specific version"; it is stored **per chunk** in region files, twice in `level.dat` (`Data.DataVersion`, `Data.Version.Id`), in player data and in every `.dat`/`.nbt` root compound. Opening an older world prompts for a backup; opening a newer one warns it "may become corrupted". [src: [Data version](https://minecraft.wiki/w/Data_version)]
- DataFixerUpper: "A set of utilities designed for incremental building, merging, and optimization of data transformations", built for "converting the game data for Minecraft: Java Edition between different versions"; one `Schema` per data version and `DataFix` rewrite rules between consecutive versions, composed by `DataFixerBuilder`. [src: [Mojang/DataFixerUpper README](https://github.com/Mojang/DataFixerUpper)]. That it runs lazily when each chunk is loaded, and the "Optimize world" / `--forceUpgrade` offline full upgrade, are [unverified] here (common knowledge, not found in the pages read).

### 1.5 When Minecraft saves

- Autosave: the tick process list says "Autosave every 6000 ticks" (5 minutes at 20 Hz). [src: [C-tick](https://minecraft.wiki/w/C-tick)]. A forum post claims vanilla uses 900 ticks and Bukkit 6000 [secondary, unverified: [PaperMC forum](https://forums.papermc.io/threads/autosave.477/)].
- `/save-all`: "Saves player data immediately", "Marks all chunks as needing to be saved", "They get saved over time"; `/save-all flush`: "All the players and chunks are saved to the data storage device immediately, freezing the server for a short time"; `/save-off` "Disables the server writing to the level files" so backups can be copied, "All level changes are temporarily queued", reset at restart. [src: [Commands/save](https://minecraft.wiki/w/Commands/save)] → three distinct policies: dirty-marking + gradual flush, synchronous flush, and a write freeze for external backup.
- Saving is spread over time to avoid spikes: a 1.18 pre-release note says chunks are saved "when there is spare time"; Paper's "incremental chunk saving" patch queues chunks for autosave with a per-chunk `lastAutoSaveTime`. [secondary: search snippets of [MC-248163](https://bugs.mojang.com/browse/MC-248163) and [Paper patch mirror](https://ayakael.net/mirrors/papermc/src/commit/16030c824f53487fe5497b1a73d091c91d91abc2/patches/server/incremental-chunk-saving.patch), not opened]
- Save on chunk unload and full save at shutdown: [unverified] (vanilla source not read).

### 1.6 Locking

- `SessionLock` (Yarn 1.16–1.19) holds a `FileChannel` and a `FileLock`, with `create(Path)`, `isLocked(Path)`, `isValid()`, `close()`. [src: [Yarn SessionLock](https://maven.fabricmc.net/docs/yarn-1.19+build.1/net/minecraft/world/level/storage/SessionLock.html)] → an OS file lock, released by the OS when the process dies, not "the file exists" (which goes stale after a crash). Hosting guides still tell users to delete `session.lock` after a crash [secondary: [xgamingserver](https://xgamingserver.com/docs/minecraft/fix-session-lock)]; MC-199522 reports a false "locked by another running instance" [secondary: search snippet].

### 1.7 Duplication through saves (complements the Item system notes)

From the wiki's [outdated duplication methods](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods) [src]: "Alt + F4 Method" (drop items, save and quit, reload, pick up, force-close: duplicated; patched 1.15); "Chunk memory overflow" (an overloaded chunk is frozen, its changes are not saved; patched 1.15); "Dropped Items" (relog at the instant of the drop; patched 1.13); "Same Player Twice" (two clients as one player); "Donkey Inventory Oversight" (inventory loaded as part of a disconnecting rider's data; 20w16a); Bedrock "Dirt Chest" (force-close during a block break: duplication or loss). All are "two durable stores written at different times" or "identity/entity in transition", the classes ADR 0024 already closes for items. **What remains for this note: the chunk side and the player side must obey the same ordering.**

### 1.8 Bedrock: one LevelDB per world

`db/` ("the database containing terrain, entities, and other world data"), `level.dat` (little-endian NBT with an 8-byte header), `levelname.txt`, `world_icon.jpeg`. Chunk keys = x, z (i32 LE), optional dimension, a record tag byte, and for `SubChunkPrefix` (47) a signed sub-chunk y index; a `Version` record (tag 44) "identifies the chunk storage version". Players are keys in the same database: `~local_player` for the host, `player_…` for others. [src: [Bedrock Edition level format](https://minecraft.wiki/w/Bedrock_Edition_level_format)] → Bedrock already did what we plan: **one embedded database per world**, chunk records keyed by position with a per-chunk version, the host player as a row.

---

## 2. Luanti, Vintage Story, Veloren, Valheim

### 2.1 Luanti (Minetest)

- World directory: `world.mt` (backends and game), `map_meta.txt` (mapgen parameters), `env_meta.txt` (global environment, e.g. `game_time`, `time_of_day`), `map.sqlite`, `auth.sqlite` or `auth.txt`, `players/` (or a players database), `ipban.txt`. `world.mt` keys `backend` (sqlite3, dummy, leveldb, redis, postgresql), `player_backend`, `auth_backend`, `mod_storage_backend`. MapBlocks (16³) start with a `u8` format version (e.g. 29 switched to zstd); `map.sqlite` keys blocks by `x, y, z` columns since 5.12.0, previously a packed `pos = (z << 24) + (y << 12) + x`. [src: [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)]
- Settings: `server_map_save_interval` default **5.3 s** ("Interval of saving important changes in the world"); `server_unload_unused_data_timeout` default **29 s**. [src: [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)]
- Periodic save (`Server::AsyncRunStep`): when the timer reaches the interval, under the environment lock: ban file if modified, `getMap().save(MOD_STATE_WRITE_NEEDED)` ("Save changed parts of map"), `saveLoadedPlayers()`, `saveMeta()`; mod storage has its own timer. Shutdown (`Server::~Server`): shutdown hooks, "Saving players", kick players after a second `saveLoadedPlayers(true)`, deactivate blocks and objects, `saveMeta()`, then deleting the environment "also deletes and saves the map", then mod storage `endSave()`. `DeleteClient()` (a player leaving) shows no explicit save in that function. [src: [server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp)]
- `ServerMap::save(level)` writes blocks whose modified state ≥ level, opening the transaction (`beginSave()`) lazily on the first dirty block and `endSave()` once at the end: **one transaction per save pass**. `saveBlock` always writes `SER_FMT_VER_HIGHEST_WRITE`, clears the modified flag only if the write succeeded; loading a block whose version is not readable throws "MapBlock format not supported" (rethrown unless `ignore_world_load_errors`). [src: [servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp)]. On unload (`Map::timerUpdate`), a block with `getModified() != MOD_STATE_CLEAN` is saved before deletion, and **not deleted if the save failed** (`if (!saveBlock(block)) continue;`). [src: [map.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/map.cpp)]
- Generated blocks are raised to `MOD_STATE_WRITE_NEEDED` during `finishBlockMake` (via the changed set), so Luanti, like Minecraft, saves generated terrain. [src: servermap.cpp, partially: the flagging goes through `blitBackAll`'s changed set]
- Lessons: dirty levels (`WRITE_AT_UNLOAD` vs `WRITE_NEEDED`), "clear dirty only after a successful write", "never drop a dirty block from memory whose write failed", one batched transaction per pass, newest format written, old formats read.

### 2.2 Vintage Story

- One SQLite file per world, `savename.vcdbs` ("Main game save file, in sqlite3 format") in `Saves/`; `/genbackup` writes copies into `Backups/` with "the same format as the files in the Saves folder" (restore = copy back); `BackupSaves/` holds backups from the Modify World dialog. User data in `%APPDATA%\VintagestoryData` on Windows, `$XDG_CONFIG_HOME/VintagestoryData` on Linux. [src: [VintagestoryData folder](https://wiki.vintagestory.at/VintagestoryData_folder)]
- Tables: `chunk` (one row per 32³: blocks, fluids, block entities, entities, decor), `mapchunk` (per chunk column: 2D data such as rain height map), `mapregion` (per 16×16 chunks: mostly worldgen data), `gamedata` (one row: world settings, global id counters), `playerdata` (one row per player: inventory, game mode, stats; keyed by an autogenerated id and the player UUID). Position packed into one 64-bit `ChunkPos` integer; BLOBs are protobuf. Version fields: `savedCompressionVersion`, `HighestChunkdataVersion`, `WorldGenVersion`, `GameVersionCreated`. [src: [VCDBS format](https://wiki.vintagestory.at/Modding:VCDBS_format)]
- Autosave default 300 s, configurable 30–3600 s, `/autosavenow` [secondary: hosting guide, via search]. The `-wal`/`-shm` files "don't need to be copied" per a forum reply [secondary; contradicts SQLite's own advice for a live database, see §5.4].
- This is the closest existing design to ours (32³ chunks, one SQLite file per world, player rows in the same file, a `WorldGenVersion` recorded in the world).

### 2.3 Veloren

- Characters: one rusqlite connection on a background thread; character updates batched in one transaction (`DropBehavior::Rollback`); `add_pending_logout_update` queues a leaving character "persisted in the next batch update"; `has_pending_database_action(character_id)` guards double actions; a failed batch sets `disconnect_all_clients_requested` and skips further persistence until everyone is disconnected; `Drop for CharacterUpdater` drops the sender and joins the worker, which drains queued messages. [src: [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs)]. Batch every 10 s [src via Item system notes, Q3]. Caveat seen in the code: after a failed batch, the completion still clears those entries from the pending queue, i.e. the updates are dropped [src, same file].
- Terrain (`terrain_persistence.rs`): stores **only changed blocks** per chunk (`HashMap<Vec3<i32>, Block>`), applied over freshly generated terrain on load ("Apply persistence changes to a newly generated chunk"), blocks equal to the generated value dropped. One file per chunk column `terrain/chunk_<x>_<y>.dat`, written through `atomicwrites::AtomicFile`; formats `V1`..`V3`, "backwards-compatible when loading" but "not required to be backwards-compatible when saving", loaders tried newest first, an unreadable file renamed to a `dat_backup_N` name instead of deleted. Written **on unload** and on `Drop` (`unload_all`); `maintain` does nothing, with the comment that write-on-unload "is not a particularly reliable mechanism (it doesn't survive power loss, say)". [src: [terrain_persistence.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/terrain_persistence.rs)]. Described as experimental and "not meant to be extensive or player-facing" in a dev update [secondary: search snippet of [This Week In Veloren](https://veloren.net/devblog-56) context].
- Lesson: Veloren is the one game that, like us, regenerates unmodified terrain from the seed. Its diff format makes saved edits depend on the generator: if generation changes, the diff applies to different terrain. We store **whole** modified chunks (ADR 0006), which is safer for the edited chunk itself but leaves the *neighbours* exposed (§3.3).

### 2.4 Valheim (minor)

Worlds are a `.db` + `.fwl` (metadata) pair in `worlds_local` (older `worlds`), with `.db.old`/`.fwl.old` previous copies and timestamped `_backup_auto-…` files. [secondary: Steam forum posts and a Docker backup script, via search]. Autosave interval not confirmed. Useful pattern only: **keep the previous save next to the current one**, plus rotated automatic backups. Terraria was not researched [gap].

---

## 3. Chunks: dirty tracking, write-behind, regeneration risk, versioning

### 3.1 Dirty tracking that cannot lose an edit [inference]

Today `modified` is a "has ever been edited" set. Persistence needs **saved revision per chunk**:

- `ChunkResidency` (or a new `ChunkSaves` resource) keeps, per modified chunk, `saved: Option<ChunkRevision>` (the last revision the writer **confirmed committed**). Dirty ⇔ `saved != current revision`. Use `wrapping_sub`/equality, never `Ord`, since `ChunkRevision` wraps (ADR 0005 note).
- The writer reports `(ChunkPos, ChunkRevision)` after commit through a channel; the tick drains confirmations (bounded per tick) and updates `saved`. A chunk is **unloadable only if not dirty** (Luanti: a block whose save failed is not deleted). This removes the "modified chunks stay in memory for good" cap of `unload.rs` and lets the quota follow `PlayerId`.
- The snapshot sent to the writer is the `ChunkMessages` payload at that revision (already encoded once per revision): an `Arc`/clone of bytes, no encode in the tick. Compression (zstd, codec chosen by S4) runs on the writer thread (INV-09: "heavy compression" off the tick).
- Mark dirty **before** applying the edit, as `mark_modified` does now, so no later failure can let an edited chunk unload unsaved.

### 3.2 When to write a chunk [inference, from MC/Luanti/VS above]

| Trigger | Policy |
|---|---|
| Periodic flush | Every `chunk_save_interval` (Luanti 5.3 s, MC/VS 5 min). Recommend a short interval (5–30 s) with a **per-tick byte/chunk budget** and round-robin over dirty chunks (`round_robin` already exists), like Paper's incremental saving. |
| Unload | A dirty chunk that is otherwise idle is queued for save; it leaves memory only after the writer confirms its revision. |
| Pause (solo menu), autosave command, shutdown | Flush all dirty chunks (one or a few transactions), wait for confirmation off the tick. |
| Item-granting edit | Not a chunk save: the `chunk_edits` row goes in the **same tick transaction** as the `ItemOp` (INV-24, ADR 0024). |

**Key coupling to resolve in an ADR**: ADR 0024 journals `chunk_edits` rows (tick, chunk, local, old, new) for edits that grant/consume items, while chunk blobs are written later. On load the server must therefore rebuild a chunk as **blob at `saved_tick` + replay of `chunk_edits` with `tick > saved_tick`**, otherwise a crash between the item commit and the next blob checkpoint loses the block change while keeping the item (a dupe). Two coherent options:

- **A. Journal every block edit** (not only item-granting ones) in the tick transaction; blobs are checkpoints; `chunk_edits` rows ≤ checkpoint tick are pruned after the blob commits. The database is then a consistent prefix for terrain too, edits survive any crash up to the last committed tick, and the log doubles as a rollback/grief audit (Luanti's optional rollback recording is the same idea: [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt) `enable_rollback_recording`). Cost: one small row per edited block per tick; bulk edits (explosions, mod fills) need a "chunk replaced" record holding a blob instead of N rows. **Recommended**.
- B. Journal only item-related edits, replay them on top of older blobs. Correct but two code paths for terrain, and non-item edits lose up to the checkpoint interval.

### 3.3 Generated-but-unmodified chunks: the regeneration risk

We save only modified chunks (ADR 0006) and regenerate the rest from the seed and the `world.ron` snapshot. Minecraft, Luanti and Vintage Story all save generated terrain; Veloren regenerates but only for an experimental feature. The risks [inference]:

1. **Generator code changes** (new pass, noise library, spline fix). `world.ron` locks seed, worldgen snapshot + hash and an *algorithm version*; opening a world with a different hash is an error (ADR 0020). But the algorithm version is only useful if the build **still contains the old algorithm** or refuses the world. Without that, every unmodified chunk silently changes next to saved modified ones: cliffs at chunk borders, builds floating or buried (Minecraft needed `blending_data` for exactly this).
2. **Float drift across platforms or Rust versions.** `game_worldgen` uses floats (`+ − × ÷`, `sqrt`, `floor`… and `fastnoise-lite`), and its AGENTS.md says the library "does not promise identical output everywhere: the golden hashes are the safeguard". A world created on Windows and opened on Linux (dedicated server, or a moved save) could regenerate unmodified chunks differently even with the same algorithm version.
3. **Content changes** that alter generation (a pack changing `worldgen.ron`) are already blocked by the snapshot hash.

Mitigations, cheapest first:

- **Refuse, never drift**: a build supports a set of `worldgen_algorithm` versions; opening a world whose version is not supported is an error naming both versions (same spirit as ADR 0020's world locking). Keep old generator versions behind a version switch only if a release must change generation while players have worlds.
- **Generation fingerprint (detection)**: store, for each chunk that was ever **sent to a player** (explored), a 64-bit hash of its generated encoding (FNV-1a already used by the goldens). On regeneration, compare; a mismatch means drift: log loudly, count, and (policy to decide) either keep going or stop the world. Cost ≈ 8–16 bytes per explored chunk [inference; no game found doing this].
- **Freeze on contact (prevention)**: when a chunk is first modified, also save its 26 neighbours' generated content (or the whole column), so the seams of edited areas can never move. Cost: ~27× the modified-chunk count, still far less than saving everything.
- **Save everything explored** (Minecraft/Luanti/VS model): most robust against generator changes, allows later generator evolution with blending, costs disk proportional to exploration. Uniform chunks cost a few bytes; paletted chunk compressed size is [unverified] (measure with the S4 bench data).

Recommendation [inference]: stage 1 = "refuse, never drift" + goldens on CI for each supported OS + fingerprint table for explored chunks (cheap, gives data); decide on "freeze on contact" vs "save explored" with real numbers before the first release that changes generation.

### 3.4 Per-chunk versioning and upgrades

- The codec already starts with `u8 CHUNK_FORMAT_VERSION` (ADR 0005), and the save format must have "its own save format version". Store per row: `format_version` (codec), `compression` byte, `revision`, `saved_tick`, and the blob. Keep the world-level `data_version` in the database (and `PRAGMA user_version` for the schema if not using sqlx's `_sqlx_migrations` table).
- Read old, write newest (Luanti `SER_FMT_VER_HIGHEST_WRITE`; Veloren "backwards-compatible when loading, not when saving"; MC per-chunk `DataVersion` + DFU). Upgrade **lazily on load** (a chunk rewritten in the current format the next time it is saved), with an optional offline "upgrade whole world" command later.
- A chunk that fails to decode is **quarantined** (moved to a `chunk_quarantine` table with the error), never deleted and never a panic (Veloren renames unreadable files to `dat_backup_N`; Luanti throws unless `ignore_world_load_errors`). Policy for the server: refuse to load the world (default) or regenerate that chunk with a loud warning (operator flag) [inference].
- Block ids: the world's name→id table (`block_names`, ADR 0009) lives in the same database; chunk blobs store world ids. A newer build never renumbers (INV-16).
- **Never open a world newer than the build** (MC warns of corruption): compare the stored `data_version` with the build's and refuse with a clear message.
- Migration tests need **fixtures**: commit small world files created by each released data version under `tests/data/worlds/vN/` and test open → upgrade → reopen [inference].

---

## 4. Player data

### 4.1 What to save [inference, from MC player.dat and VS playerdata]

| Data | Where | Notes |
|---|---|---|
| `PlayerId` (primary key), display name, created/last-seen ticks | `player` row | Identity never `Entity` (INV-10). |
| Position (`SubBlockPos`, i32 in 1/4096 block), dimension later | `player` row | Validate on load: inside the world (`is_in_world`), not inside a solid block (push up / move to spawn); a saved position is server state, never client-supplied. |
| Look (yaw/pitch, quantized as on the wire) | `player` row | Cosmetic, cheap. |
| Abilities: flight **granted** (ADR 0026) and currently flying | `player` row | Save the grant separately from the state: MC stores `mayfly` and `flying` separately. Re-validate grants against server rules on load. |
| Health, hunger, effects, spawn point (later) | `player` row / child tables | When they exist. |
| Inventory, equipped items, cursor/held item | **item tables only** (ADR 0024) | Never in the player row (INV-26). A "carried item" must be a real slot, not transient state (dupe class 5). |
| Per-player data version | `player.data_version` | Lazy upgrade like chunks. |

### 4.2 When

- **On logout**: mark the entity `Leaving` immediately (INV-27), enqueue its final snapshot in the tick stream (after that tick's item journal), then despawn. A reconnect of the same `PlayerId` **waits** until that snapshot is committed (Veloren `has_pending_database_action`; MU Online "server saves the account data after a connection closes" dupe).
- **Write-behind**: every `player_save_interval` (ADR 0006: 30–120 s, 60 s target), batched for all players in one transaction.
- **Pause / autosave / shutdown**: all players.
- Position never travels in the item transaction unless an item operation depends on it; losing 60 s of movement is acceptable (ADR 0006).

### 4.3 Identity in single player

- MC moved from a special `Player` tag in `level.dat` to a `singleplayer_uuid` pointing to an ordinary player file (§1.1); Bedrock stores the host as `~local_player` in the same database (§1.8). Recommend: the host is an ordinary `player` row; the world records `host_player_id` (mutable world state, not `world.ron`). The integrated server identifies the host by its in-memory link (ADR 0018 open point), never by a client-chosen id, so opening to LAN cannot let a LAN player claim the host's data [inference].
- Where the host's `PlayerId` comes from before accounts exist: a local profile id created once in the user data directory and handed to the integrated server through the in-process call (not the network) [inference; decide with the account work].

---

## 5. World lifecycle in single player

### 5.1 Recommended layout [inference]

```text
<user data dir>/VoxelMMO/                      # dirs::data_dir() or directories::ProjectDirs (C5 decides)
  settings.ron                                 # client settings (ADR 0020, may live in config dir instead)
  worlds/
    <folder>/                                  # sanitized, unique folder name; display name lives in world.ron
      session.lock                             # OS lock held for the whole session (File::try_lock)
      world.ron                                # written once at creation (C2): version, display name, seed,
                                               #   radius, worldgen snapshot + hash, worldgen algorithm version,
                                               #   pack list + content hash, spawn point, created-by build
      world.ron.bak                            # only around a world.ron format migration
      world.sqlite (+ -wal, -shm)              # ALL mutable state, one transactional store:
                                               #   block_names, chunks, chunk_edits, generation fingerprints,
                                               #   players, items, item_events, id_blocks, world_state
                                               #   (tick, time of day, host_player_id, data_version,
                                               #   last played, opened-by history)
      cache/                                   # derived data, deletable (e.g. global map of ADR 0016 if cached)
      backups/
        <utc timestamp>-<reason>.sqlite        # VACUUM INTO snapshots; world.ron copied alongside
  worlds-trash/<folder>-<timestamp>/           # "deleted" worlds, purged later or by the user
```

Dedicated server: the same `<folder>/` structure under the server's `worlds/` directory (C2: name from `server.ron`, `VOXEL_WORLD` override).

Why one SQLite file rather than region files: INV-24 requires chunk edits and item operations in **one transaction**, which is only possible if both live in the same database (ADR 0006 left "region files or SQL table" open; this settles it for SQL). Vintage Story (`chunk` table in `.vcdbs`), Luanti (`map.sqlite` `blocks` table) and Bedrock (LevelDB) show chunk-per-row stores work at game scale.

**`world.ron` is write-once.** ADR 0020/C2 lists "history of versions that opened it" inside `world.ron`; that makes the locked file mutable on every open. Recommend moving last-played and opened-by history to `world_state` in the database so `world.ron` changes only through an explicit, backed-up migration [inference; flag to the owner].

### 5.2 Create

1. Validate name and settings (seed random if empty; worldgen preset from packs).
2. Build in a temporary sibling folder (`worlds/.creating-<random>/`): write `world.ron` (temp + rename), create `world.sqlite`, run migrations, insert `block_names`, `world_state`.
3. Rename the folder to its final sanitized name (fail if it exists). A crash mid-creation leaves only a `.creating-*` folder, ignored by the list and cleaned at start.

Folder-name sanitization: Windows reserved device names and characters must be avoided [unverified here; standard Win32 naming rules]. Minecraft keeps the display name in `level.dat` separate from the folder name [src: level.dat holds the level name, not re-verified in this pass].

### 5.3 List, load, delete

- **List**: scan `worlds/*/world.ron` (cheap, no SQLite open); show display name, last played (read-only open of `world_state`, or file mtime as fallback), build that created it, and a lock badge if `try_lock` fails. A folder with an unreadable `world.ron` is listed as damaged, never hidden or deleted.
- **Load**: take `session.lock` → read and validate `world.ron` (version, refuse newer data version) → open SQLite (WAL, `busy_timeout`, `foreign_keys`) → run pending migrations **after** an automatic backup (MC prompts for a backup when upgrading) → `PRAGMA quick_check` optionally → load `block_names`, `world_state`, spawn area chunks.
- **Delete**: refuse while locked; move to `worlds-trash/` (undo possible) rather than recursive delete [inference].
- **Rename**: change only the display name (in `world_state` or `world.ron` via migration-like rewrite), never the folder while open.

### 5.4 Backups

- Never copy a live database file: "the backup copy then might contain some old and some new content, and thus be corrupt"; and the `-wal` must travel with the database. [src: [How To Corrupt An SQLite Database File](https://www.sqlite.org/howtocorrupt.html)]
- `VACUUM INTO 'file'` "will make a vacuumed copy of a live SQLite database into a separate file", "a consistent snapshot of the original"; target must not exist; synced if `synchronous` is NORMAL or FULL; an interrupted output "might be incomplete and corrupt" (discard it). [src: [VACUUM](https://www.sqlite.org/lang_vacuum.html), [Backup API](https://www.sqlite.org/backup.html)]. The online backup API is the incremental alternative but restarts when another connection writes [src: backup.html].
- Policy [inference]: automatic backup before every migration and on world open (rotating N, a server setting), manual "Back up now" in the world menu, run by the persistence thread (it is I/O, INV-09). Write to `backups/<ts>.sqlite.partial` then rename. Copy `world.ron` with it. Vintage Story's "same format as Saves, restore by copying" is the user-facing model to copy.

### 5.5 Locking against two processes

- `std::fs::File::try_lock` (stable since **1.89**, toolchain is 1.100): exclusive lock, `flock(LOCK_EX|LOCK_NB)` on Unix, `LockFileEx(LOCKFILE_EXCLUSIVE_LOCK|LOCKFILE_FAIL_IMMEDIATELY)` on Windows, "released when this file … is closed", `Err(TryLockError::WouldBlock)` if held; "may be advisory or mandatory". [src: [std File docs](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock), read 2026-12-09]. No new dependency needed (`fs4` 1.1.1 exists but is unnecessary).
- Hold the `File` for the whole session (in the persistence thread's state); the OS releases it on crash, so no stale lock (unlike "file exists" schemes). Write pid/build into it for the error message only.
- SQLite's own locks do not stop a second **server** from opening the world: each transaction locks, not the session. `PRAGMA locking_mode=EXCLUSIVE` "never releases file-locks" and serves "to prevent other processes from accessing the database file" [src: [PRAGMA](https://www.sqlite.org/pragma.html)], but it would also block our own read connections; prefer `session.lock`.
- Same-process concurrency hazard: SQLite's **WAL-reset bug** can corrupt a WAL database when two connections (threads or processes) write or checkpoint at the same time; it "existed in all versions of SQLite from 3.7.0 through 3.51.2". [src: howtocorrupt.html §8.1]. The single-writer design avoids concurrent writes, but readers can checkpoint; **ensure the bundled SQLite is newer than 3.51.2**. `libsqlite3-sys` 0.40.0 (2026-11-11) bundles SQLite 3.54.1 [src: [docs.rs libsqlite3-sys](https://docs.rs/crate/libsqlite3-sys/latest)]; which `libsqlite3-sys` sqlx 0.9.1 pulls is [unverified]: check `Cargo.lock` when adding sqlx.
- Do not put worlds on network or cloud-synced folders: WAL "does not work over a network filesystem" [src via Item system notes Q3, [sqlite.org/wal.html](https://sqlite.org/wal.html)]. Whether the chosen data dir on Windows (Roaming AppData) is synced by enterprise roaming profiles or OneDrive is [unverified]; Vintage Story uses `%APPDATA%` [src].

---

## 6. Shutdown, crash, and what may be lost

### 6.1 Flush order at shutdown / pause [inference, from Luanti `~Server` and ADR 0018/0024]

1. Stop accepting connections and client intents (solo: the stop flag; dedicated: signal handler).
2. Mark every player `Leaving` (INV-27): no item operation can start.
3. Finish the current tick; its item journal + chunk edits go to the writer as usual.
4. Enqueue player snapshots (logout records) for everyone.
5. Enqueue every dirty chunk checkpoint, then `world_state` (tick counter, time of day, next id block).
6. Send a `Shutdown` barrier; the writer commits everything in order, optionally `PRAGMA wal_checkpoint(TRUNCATE)`, closes connections, then replies.
7. Release `session.lock` (drop the file), exit the server thread; the client thread `join()`s (ADR 0018: never join from the server thread).

Pause in solo = steps 3–6 without 1–2, and without closing.

A timeout on the barrier must **not** silently drop data: log, keep waiting in a visible "Saving world…" state, and let the user force quit knowing the last batch may be lost (it will still be a consistent prefix).

### 6.2 Loss budget

| Data | Max loss on process crash | On power loss | Must never happen |
|---|---|---|---|
| Items, currency, item-granting edits | Ticks not yet committed (≤ a few ticks) | Recent commits under `synchronous=NORMAL` "might roll back" ([PRAGMA](https://www.sqlite.org/pragma.html)), still a prefix [to verify by test, ADR 0024] | Duplication, item without its block change or vice versa, reused `ItemId` (INV-23..27) |
| Other block edits | Option A: same as items. Option B: up to the chunk save interval | Same as above | A chunk unloaded before its save was confirmed |
| Player position, look, flight state | Up to `player_save_interval` | Same | A position inside the world bounds check failing at load (validate) |
| World metadata (`world.ron`) | Nothing (written once, atomically) | Nothing | A half-written `world.ron` (temp + rename) |
| Generated, unmodified chunks | Nothing to lose (regenerated) | Nothing | Regenerating them differently (§3.3) |

The SQLite page notes a failed sync in WAL mode can only corrupt during a checkpoint, and "most consumer-grade mass storage devices lie about syncing" [src: howtocorrupt.html]: keep `FULL` available as a setting (ADR 0024 already does).

### 6.3 Tests

- **Kill tests** [inference]: a test binary runs the server with a scripted workload (bots editing blocks, picking up and dropping items, logging out/in), in a child process; the harness kills it (`Child::kill`: SIGKILL on Unix, TerminateProcess on Windows [unverified mapping]) at random times, reopens the world, and checks: `PRAGMA integrity_check` ok; item conservation (`SUM(item_events delta) == SUM(item.quantity)` per type, Item system notes Q2); every committed `chunk_edits` row is reflected in the rebuilt chunk; `ItemId`s after reopen never collide with earlier ones; no player both logged-out-saved and with a later in-memory state. Repeat with seeds; nextest retries disabled for it (no flaky reruns).
- **Fault injection**: the writer talks to storage through a trait so tests can fail the Nth statement, return `SQLITE_FULL`/`SQLITE_BUSY`, delay commits beyond the tick budget, and corrupt a chunk blob (expect quarantine, no panic: INV-03).
- **Lifecycle tests**: create → reopen → identical chunks (C2); second process `try_lock` fails; crash during creation leaves only `.creating-*`; migration from each committed fixture version; refusal of a newer data version and of a different seed/worldgen hash.
- **Power-cut test** before release (ADR 0024): VM hard reset during a write workload, then the same checks [method unverified].
- **Unload safety**: property test that a chunk is never unloaded while `saved != revision`, with random writer confirmation delays and failures.

---

## 7. Save policy table (recommended) [inference]

| What | Store | When | How |
|---|---|---|---|
| World identity and generation (seed, radius, worldgen snapshot + hash, algorithm version, packs + hash, spawn, created-by build) | `world.ron` | Once at creation; rewritten only by an explicit format migration with `.bak` | temp file + rename; validated on every open |
| Mutable world state (tick, time of day, host id, data version, last played, opened-by, next `ItemId` block) | `world_state` table | Each save pass; shutdown | In the writer's batch |
| Block name→id table | `block_names` | When a new name is assigned (before any chunk uses it) | Same transaction as the first use, or earlier |
| Item operations + item-granting block edits | `item`, `item_events`, `chunk_edits` | Every tick that has some | One `BEGIN IMMEDIATE` transaction per tick, single writer (ADR 0024) |
| Other block edits | `chunk_edits` (option A) | Every tick | Same tick transaction |
| Modified chunk checkpoints | `chunk` (blob + format, compression, revision, saved_tick) | Interval with budget; on unload; pause; shutdown | Payload from `ChunkMessages`, compressed on the writer; prune `chunk_edits` ≤ saved_tick after commit |
| Explored-chunk fingerprints | `chunk_fingerprint` | When a generated chunk is first sent | Batched |
| Player state (position, look, abilities) | `player` | Logout (before reconnect allowed), interval (60 s), pause, shutdown | Batched; validated on load |
| Inventories | item tables | Via the journal only | Never a snapshot write |
| Backups | `backups/*.sqlite` | Before migration, on open (rotated), on demand | `VACUUM INTO` from the persistence thread |
| Session lock | `session.lock` | Whole session | `File::try_lock` |

All intervals and budgets are `server.ron` settings with code ceilings (INV-22), not constants.

---

## 8. Staged plan [inference]

Each step is one focused PR; order respects "foundations before gameplay".

- **P0 — ADR "World storage and save policy"** (amends ADR 0006, links 0024, 0020, 0018): one SQLite file per world containing chunks (settles the region-file open point), world folder layout and data dir, write-once `world.ron` with mutable state in the DB, `session.lock`, journal-all-edits (option A) vs item-only, regeneration policy (refuse + fingerprint), data versions and lazy upgrade, save triggers and settings, shutdown order, loss budget. New invariants to propose: "a chunk is never unloaded while its current revision is unsaved"; "a world is opened by at most one process (OS lock)"; "a build never writes a world whose data version is newer than its own".
- **P1 — Storage foundation** (`game_persistence`): sqlx 0.9.1 (`sqlite`), migration 1 (`world_state`, `block_names`, `chunk`, `chunk_edits`), writer thread with one connection and a bounded channel, read connection(s), pragmas, typed errors, fault-injection trait. Check the bundled SQLite version (> 3.51.2).
- **P2 — World folder** (`game_server/src/world/` = spec C2): create/open with `session.lock`, `world.ron` write-once, `.creating-*` atomic creation, refusal of newer data version / different worldgen hash, spawn point from `world.ron`.
- **P3 — Chunk persistence**: dirty revisions, writer confirmations, budgeted periodic flush, unload-after-confirm, load = blob + `chunk_edits` replay, quarantine; lift the "modified chunks never unload" cap; move the modified-chunk quota to `PlayerId` (INV-20 prerequisite).
- **P4 — Player persistence**: `player` table, logout barrier (reconnect waits), interval, load validation; host identity via the in-memory link.
- **P5 — Shutdown/pause flush and crash harness**: barrier protocol with the integrated server's stop flag; kill tests and lifecycle tests in CI (Windows + Linux).
- **P6 — World menu in `game`**: list/create/delete-to-trash/backup now/open folder; backups before migration.
- **P7 — Items journal** (ADR 0024 steps I1–I2) plugs into the same writer and tick transaction.
- **P8 — Upgrade machinery**: data version fixtures, lazy upgrade tests, explored-chunk fingerprints, drift alert; decide "freeze on contact" vs "save explored" with measured sizes.

---

## 9. Anti-patterns

- Saving chunks and inventories (or two players) at different times; any second writer to item or chunk tables (the main dupe class; MC Alt+F4, OSRS crash glitch).
- Dropping a dirty chunk from memory before its write is confirmed, or clearing the dirty flag before commit (Luanti does neither).
- Writing chunks from a tick system, compressing in the tick, or awaiting the DB in the tick (INV-09).
- Copying `world.sqlite` while the world is open, or without its `-wal`; deleting `-wal`/`-shm` "to clean up" (howtocorrupt.html).
- A lock that is "the file exists" (stale after crash); two processes on one world; worlds on network drives.
- Regenerating unmodified terrain with a different algorithm or on a drifting platform without detection; silently creating a new world when the seed differs (ADR 0020 forbids it).
- Silent fallback on load errors (Veloren's settings fallback, Luanti's `ignore_world_load_errors`): quarantine and report instead.
- Downgrading: opening a newer world with an older build.
- Storing the host player as a special case in world metadata (Minecraft moved away from it), or trusting a client-chosen id for the host.
- Rewriting the locked `world.ron` on every open.
- Fixed save intervals in code; unbounded save bursts at autosave (spread with a budget).

---

## 10. Gaps

- Minecraft vanilla behaviour on chunk unload and at shutdown, and the exact vanilla autosave interval (6000 ticks per the wiki vs a 900-tick claim), not confirmed from source.
- Luanti: whether a leaving player is saved immediately (not visible in `DeleteClient`); `saveLoadedPlayers` internals not read.
- Vintage Story autosave numbers and backup command details come from hosting guides only.
- Valheim autosave interval unknown; Terraria not researched.
- Compressed size of a typical paletted 32³ chunk (needed to cost "save explored") not measured.
- `std::fs::rename` replace/atomicity semantics on Windows not re-verified (doc fetch blocked); the `.creating-*` and temp+rename schemes depend on it; verify in std docs before P2.
- Which `libsqlite3-sys`/SQLite version sqlx 0.9.1 bundles.
- WAL `synchronous=NORMAL` prefix property after power loss (carried over from ADR 0024).
- Folder-name sanitization rules on Windows.
- `dirs` 7.0.0 (2026-09-05), `directories` 6.0.0 (2025-01-12), `etcetera` 0.11.0 (2025-10-28) on crates.io (queried 2026-12-09); the choice belongs to step C5.
