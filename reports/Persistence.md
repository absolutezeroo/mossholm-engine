# Persistence: worlds, chunks, players

Nothing survives a server restart today: `game_persistence` is an empty crate, modified chunks live only in memory, players have no stable identity. This report gathers three research notes in `research_notes/Persistence/` (`storage_technology.md`, `save_design.md`, `codebase_map.md`; claims tagged there as primary, secondary, inference or unverified) into decisions and a staged plan. It confirms ADR 0006 (SQLite, one file per world) and ADR 0024 (one ordered journal, single writer, one transaction per tick) and proposes amendments.

## Confirmed choices

- **One SQLite file per world holds everything**: chunks, edits, players, items. Region files or a second store (redb, fjall) would break INV-24 (a chunk edit that grants or consumes items commits in the same transaction as the item operation). SQLite reads 10 KB blobs about five times faster than separate files on Windows 10 (SQLite's own measurement). Vintage Story (32³ chunks, packed 64-bit keys, zstd) and Luanti (`map.sqlite`) use comparable layouts.
- **sqlx 0.9.1** (2026-11-18, MIT/Apache, MSRV 1.94) with the `sqlite-bundled` feature (not the `sqlite` umbrella, which enables extension loading). The workspace still pins 0.8: to be bumped. A writer pool with `max_connections(1)` and `BEGIN IMMEDIATE`, a separate read-only pool, both on one dedicated thread with a current-thread tokio runtime; the tick talks to it through bounded channels with `try_send` / `try_recv` (INV-09). Fallback: rusqlite on a synchronous thread.
- **PRAGMAs**: WAL, `synchronous=NORMAL` by default (`FULL` as a server setting), `foreign_keys=ON`, `busy_timeout` 5 s, page size 4096, no auto-vacuum, a `journal_size_limit`, no mmap; a passive WAL checkpoint every ~10 s (the default checkpoint waits for 1000 pages, so a quiet world could lose minutes on a power cut). The bundled SQLite must be newer than 3.51.2 (WAL-reset bug).
- **Chunk rows**: key = packed `ChunkPos` as `INTEGER PRIMARY KEY`; columns `format` (chunk codec version), `codec` (compression), `raw_len`, `revision`, blob = the existing `encode()` bytes compressed with zstd level 1 to 3 (final choice after a bench), decompression bounded before `decode`.
- **World folder**: `world.ron` written once at creation (seed, worldgen settings and hash, algorithm version; step C2), `world.sqlite`, `world.lock` taken with `File::try_lock` (stable since Rust 1.89, released by the OS on a crash) so two processes never open the same world, `backups/` filled with `VACUUM INTO` (never a copy of the live file) on a timer, before every migration and on exit in single player. `quick_check` on open; a corrupt chunk is quarantined, never silently regenerated.

## Amendments to ADR 0024

- **Journal every block edit**, not only those that grant items: one `chunk_edits` row per edit, with its revision, in the tick's transaction. Chunk blobs become **checkpoints** that compact the journal; loading = latest blob + newer edits. After any crash the whole world, not just the items, is a consistent prefix of history. As written, ADR 0024 commits `chunk_edits` before the blob is saved, so loads must replay them anyway.
- **A chunk unloads only after the writer confirms its revision is saved**, and a chunk loaded while its save is pending is read from a pending-save map first (otherwise a stale reload could duplicate mined blocks). The bytes to save already exist (`ChunkMessages`): no second encode.
- The tick restarts at 0 on every start: journals are ordered by an autoincrement, not by tick.

## Blocking issues found in our code

1. **Block ids are not stable.** They are assigned densely by sorted name (`game_content` `blocks.rs`), so adding a block renumbers the following ones and every saved chunk would decode wrongly. Required first: the world's own name→id table (ADR 0009) stored in the database, ids never reused, removed blocks kept as named placeholders, and the content hash. In single player the client app is built from the registry before the world exists: the world must be opened first.
2. **No player identity.** Only lightyear's client id exists (1 in single player, random for the dev client). A `PlayerId` and an identity table are needed before anything about players is saved.
3. **Chunk revisions** live only in the cached chunk messages and restart at 0 after a load: they must be persisted with the chunk.
4. **Shutdown**: `App::run` consumes the app, so the final save is gathered by a system reacting to `AppExit` and the writer thread is joined after `run()` returns; the dedicated server has no Ctrl+C handling yet.
5. The `persistence-change` skill still describes Postgres (`FOR UPDATE`, "update the ECS only after commit"): to be rewritten for SQLite and ADR 0024.

## Decision needed: which terrain is saved

Every game studied (Minecraft, Luanti, Vintage Story, Bedrock) saves generated terrain once it has been explored; only Veloren regenerates (experimental per-chunk diffs). Our generator uses floats and a noise library, so an unmodified chunk could regenerate slightly differently after a code change or on another OS, and seams would appear next to saved chunks.

| Option | Disk | Risk |
|---|---|---|
| A. Only modified chunks, plus a refusal to open a world whose generator version the build does not support and a fingerprint of each chunk sent to detect drift | smallest | seams after any generator change; worlds locked to one generator version |
| B. Modified chunks and their neighbours | small | the same, pushed one chunk away |
| C. **Every chunk once explored (sent to a player)**, compressed | larger (to measure) | none from generator drift; generator updates only change new land |

Recommendation: **C**, like the other games: it makes worlds independent of future generator changes, at a disk cost to measure in the first step.

## Plan

| Step | Content |
|---|---|
| S4a-1 | World folder, `world.ron` written once (C2), `world.lock`, generator algorithm version; worlds in the user data folder. **Done** (2026-12-10): `game_server/src/world/folder.rs`, settings `world_name` / `worlds_dir`; the `game` binary still uses `worlds/` in the working directory until the client settings (C5) give the user data folder (`ServerConfig::default_worlds_dir`) |
| S4a-2 | sqlx 0.9.1 + SQLite on a writer thread, migrations, the world's block id table and content hash, skill rewritten. **Implemented** (2026-12-10, to merge after the owner's build and tests): `game_persistence` (`WorldDb`, `DbClient`, `WriterThread`, migration `20261210120000_world`: `world_meta`, `block_names`), `game_content::assign_block_ids` and `content_hash`, `game_server/src/world/database.rs` (`open_world_database`, `WorldCloser`), settings `db_*` in `server.ron`; single player opens the world and its database before building the client. Not yet: backups (`VACUUM INTO`, before migrations), the `world_packs` table of ADR 0009 (one pack today) |
| S4b | Chunks: `chunk_edits` journal + compressed checkpoints, load before generating, unload after a confirmed save, final save on exit, kill tests |
| S4c | `PlayerId`, identity table, player position / look / abilities loaded without blocking the tick, saved on leave and on an interval |
| then | Items I0 to I3 (ADR 0023 to 0025) on the same writer and journal |
