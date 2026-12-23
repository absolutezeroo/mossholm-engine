# Codebase map: removing missing content on world open

Scope: everything in the Mossholm repository (branch `voxel/foundation`, HEAD `fedcc7f`) that a
"remove missing content on world open" feature touches: detect placeholder blocks at world
open, ask (single-player screen; dedicated server explicit option), back the world up, then
rewrite every saved chunk and journal row so those blocks become air (ids stay reserved, never
reused; a mixed cell keeps its other half). Sources are repository paths with line numbers
read on 2026-12-19; no code was compiled or run.

## 1. Block ids and placeholders: what exists, and which rules the feature collides with

### Takeaway
A world's ids come from its append-only `block_names` table, resolved at every open by the pure
`game_content::assign_block_ids`; a row whose block no pack defines becomes a named placeholder
(`BlockFlags::UNKNOWN_BLOCK`: solid, opaque, unbreakable, unplaceable, magenta) and its list is
already computed (`WorldBlocks::placeholders`). Today's whole design (ADR 0009, INV-16, audit
D05, audit V4-1) promises the opposite of the feature: placeholders keep the original blocks
"untouched" so that putting the pack back is lossless, and V4 asks for "no replacement write".
The feature therefore needs an ADR amendment, not only code.

### Cited Findings
- `assign_block_ids(content, table) -> Result<WorldBlocks, BlockTableError>` (pure) checks ids
  are dense from 0 and row 0 is air, then for each stored row: block name -> content type, else a
  block alias, else **placeholder** (`placeholders.push(row.name)`, `defs.push(placeholder(..))`,
  `rows.push(None)`); states no row reaches get new rows appended in content order —
  [ids.rs L97-216](crates/game_content/src/blocks/ids.rs)
- `WorldBlocks { registry, new_rows, placeholders: Vec<String>, resolutions }`; doc of
  `placeholders`: "kept as placeholders ... so their blocks stay in the world untouched and come
  back when the pack does" — [ids.rs L24-39](crates/game_content/src/blocks/ids.rs)
- `placeholder(name)` = `BlockDef { name, flags: BlockFlags::UNKNOWN_BLOCK, color:
  UNKNOWN_BLOCK_COLOR ([255,0,255]) }`; the untyped path `assign_untyped` does the same —
  [ids.rs L21-22, L275-323](crates/game_content/src/blocks/ids.rs)
- `placeholders` holds **names** (`String`), not ids; the id of each is
  `registry.id_of(name)` (test: `world.registry.id_of("mossholm:aaa") == Some(new_id)` with
  `flags == UNKNOWN_BLOCK`) — [world/database/tests.rs L78-93](crates/game_server/src/world/database/tests.rs)
- A placeholder may be a state key (`mossholm:x[slab=top]`): every row of a removed type becomes
  its own placeholder (one per state id) — [ids.rs L139-153](crates/game_content/src/blocks/ids.rs)
- Unit tests: `a_removed_block_keeps_its_id_as_a_named_placeholder` (and the pack back restores
  it), `a_rename_is_a_removal_and_an_addition`, proptest `ids_are_stable_across_content_changes`
  (`world.placeholders` never contains a current name) —
  [ids.rs L418-450, L494-525](crates/game_content/src/blocks/ids.rs); resolution tests in
  [ids/resolution_tests.rs L235-240](crates/game_content/src/blocks/ids/resolution_tests.rs)
- Flags: `UNKNOWN = 1<<4`; `UNKNOWN_BLOCK = SOLID | OPAQUE | UNKNOWN` ("never breakable nor
  placeable so the original block survives untouched") —
  [registry.rs L64-95](crates/game_voxel/src/registry.rs)
- `BlockRegistry::flags(id)` returns `UNKNOWN_BLOCK` for an id past the end;
  `collision(id)` is the full cube for an unknown id —
  [registry.rs L655-665, L983-989](crates/game_voxel/src/registry.rs)
- A placeholder belongs to no type (`rows.push(None)`, `with_states` refuses a typed row on a
  placeholder) — [registry.rs L318-385](crates/game_voxel/src/registry.rs)
- Mixed cells: `normalize_cell(first, second)` requires both parts to have a `slab_side` and a
  `block_type`; a placeholder has neither, so any mixed cell with a placeholder half is "no
  cell" (`is_normal_cell` false). `normalize_cell(AIR, x)` is `Cell::single(x)` (the remaining
  half becomes the first layer) — [cell.rs L112-143](crates/game_voxel/src/cell.rs)
- Simulation: `try_edit` — "Ids missing from the registry behave as UNKNOWN_BLOCK: solid,
  never broken"; only `BREAKABLE` blocks break —
  [game_sim edit.rs L85-96](crates/game_sim/src/edit.rs)
- Client: appearance resolution gives a placeholder (`UNKNOWN`) and air the plain missing
  texture; the strict pack check skips placeholders —
  [appearance.rs L215-242, L338-350](crates/game_content/src/appearance.rs); the client
  installs the server's registry (placeholders included) from the snapshot (game_client
  AGENTS.md, "Pre-game"); content report `describe.rs` names the flag `UNKNOWN` —
  [describe.rs L18](crates/game_content/src/describe.rs)
- Support rules: `stands_on` counts a placeholder or unknown id below as one of the named
  blocks ("removing a pack never drops what stood on its blocks", audit D05); fences treat a
  placeholder as offering full faces (game_voxel AGENTS.md, Shapes). Test
  `a_missing_packs_block_still_holds_what_stands_on_it`: an id past the registry under a flower;
  the flower stays after the cell below is checked —
  [edit/updates/tests.rs L455-473](crates/game_server/src/edit/updates/tests.rs)
- ROADMAP audit row D05 "Removing a pack never cascades destructively": Done 2026-12-17, citing
  that test — [ROADMAP.md L126](docs/ROADMAP.md)
- ADR 0009: "A name in the table whose pack has disappeared keeps its id; ... The player does not
  fall through, the original block is neither broken nor duplicated, and putting the pack back
  restores the content without a migration (Luanti's `CONTENT_UNKNOWN` model)"; consequence
  "removing then putting back a pack is lossless"; open question: client colour of the
  substitute — [0009-data-driven-content.md L43, L55, L94](docs/adr/0009-data-driven-content.md)
- ADR 0033 decision 3: "The world table is a record, resolved at every open, never rewritten
  ... putting an old pack back restores the exact original states" —
  [0033-block-states-and-components.md L45](docs/adr/0033-block-states-and-components.md)
- INV-16: "Ids in the world's name->id table are never changed or reused, nor their rows
  rewritten ... a name without a definition becomes an unknown block that keeps its name and
  id"; checks: `assign_block_ids` tests, append-only `block_names` test, reopened world keeping
  ids — [INVARIANTS.md L23](docs/INVARIANTS.md)
- INV-22: a world's generation settings are locked in `world.ron`; "a world is opened by one
  process at a time (`world.lock`)" — [INVARIANTS.md L29](docs/INVARIANTS.md)
- GLOSSARY "Unknown block (placeholder)": "solid, opaque, neither breakable nor placeable,
  magenta, same name and same id. Restoring the pack restores the block" —
  [GLOSSARY.md L134](docs/GLOSSARY.md)
- Audit V4-1 (ROADMAP, planned after the seam defects): "A mixed cell whose material left the
  pack makes its chunk unreadable (`InvalidCell`, quarantine; at the spawn, a world that does not
  start): a read-only compatibility check naming the cell and both keys, before opening a world
  with a changed pack; strict validation kept"; "until then, no slab block is removed or renamed
  from the pack" — [ROADMAP.md L185](docs/ROADMAP.md). The audit's table: "A+B still present, B
  removed -> localised incompatibility, **no replacement write**"; and "only record a
  substitute's historical orientation if the project wants these worlds playable while the pack
  is absent; avoid deducing a shape from an old key's text" —
  [MOSSHOLM_V4/V4_SEULE.md L57-79](docs/MOSSHOLM_V4/V4_SEULE.md)
- ROADMAP D09 (waits): "`VACUUM INTO` backup with `world.ron` and pack references; physical
  signatures on pack change"; F09 "Backup and restore, crash points" waits "before any
  persistence migration"; D12 O04 "World Inspector ... explicit backup and restore" waits for
  F09 — [ROADMAP.md L133, L140, L170](docs/ROADMAP.md)

### Inferences
- Detection is free: `DatabaseReport::placeholders` already lists the names at open. But it is
  per **row**, not per presence in chunks: after a purge the rows stay (INV-16), so every later
  open lists the same placeholders again. The feature needs its own memory (a new `MetaKey`, e.g.
  the set of purged names or the content hash at the last purge) or it will ask forever; and if
  the pack comes back after a purge, the ids simply resolve again with nothing in the chunks.
- A purge is the deliberate breach of "lossless pack round trip" (ADR 0009) and of V4's "no
  replacement write": an ADR amendment of 0009 (and a note in 0036 for mixed cells) and the D05 /
  V4-1 rows of the ROADMAP must be updated; INV-16 itself survives (rows and ids untouched).
- Placeholders of several states of one removed type are separate ids: the purge maps a set of
  ids (`registry.is(id, UNKNOWN)` over the whole registry is the simplest, exact source), not
  names.

### Gaps
- No ADR or report discusses purging placeholders; the owner's intent versus V4's "no
  replacement write" is not recorded anywhere.
- Whether the purge should also cover "pairs that became invalid while both ids still exist"
  (V4's other case: a slab type changed so two halves no longer pair) is not decided; the
  placeholder list does not reveal those.

## 2. World opening: server start-up, single-player flow, dedicated configuration

### Takeaway
Both binaries open a world with the same three library calls, in order: `open_world` (lock +
`world.ron`), `open_world_database` (writer thread, migrations, block table resolved, new rows
**committed**, content hash **stored**), then `generate_world` (spawn area loaded or generated,
blocking). A purge must sit between the second and the third: after the registry exists, before
any chunk is loaded. The single player opens worlds on the integrated server thread and reports
failure only as a string (`Progress::Failed` -> `MenuNotice`): there is no channel today for a
question back to the menu. The dedicated server takes no command-line flag except
`--print-config-template`.

### Cited Findings
- `open_world_database(config, OpenedWorld, content)`: `WorldDb::open` (PRAGMAs, quick_check,
  migrations), `client.block_names_blocking()`, `assign_block_ids`, then
  `record_block_names_blocking(new_rows)` if any, `content_hash` compared with
  `MetaKey::ContentHash` and stored when it changed, `meta_blocking(CheatsUsed)`; returns
  `OpenedStore { world: LoadedWorld, closer: WorldCloser }`; "Blocking, start-up only. On an
  error the writer is joined and the lock released" —
  [world/database.rs L189-278](crates/game_server/src/world/database.rs)
- `LoadedWorld { dir, meta, worldgen, created, registry, database, loads, player_loads,
  player_ids, report: DatabaseReport }`; `DatabaseReport { created, sqlite_version, new_blocks,
  placeholders, resolutions, content_hash, content: ContentChange, cheats_used }` —
  [world/database.rs L54-102](crates/game_server/src/world/database.rs)
- `WorldCloser { writer, lock }` (field order = drop order: writer joined before lock released);
  `close()` = `writer.shutdown()` then drop lock —
  [world/database.rs L139-162](crates/game_server/src/world/database.rs)
- `log_database` warns: "blocks of this world that no content pack defines anymore: kept as
  placeholders (solid, unbreakable), their ids reserved; they come back with their pack" —
  [world/database.rs L280-341](crates/game_server/src/world/database.rs)
- `WorldDatabaseError::{Open, Request, Table}`; `Table` text: "The world's block table is damaged:
  restore a backup of the world" (no backup exists to restore) —
  [world/database.rs L171-187](crates/game_server/src/world/database.rs)
- Dedicated `main`: `load_dedicated` -> `add_server_plugins` -> `load_core_pack` -> `open_world`
  -> `open_world_database` -> `log_world` -> `insert_world_rules`/`insert_initial_admins` ->
  `generate_world` -> `insert_world_registry` -> insert `database`, `loads`, `player_loads`,
  `player_ids` -> `start_netcode` -> console -> `run` -> `closer.close()` —
  [game_server/src/main.rs L104-175](crates/game_server/src/main.rs)
- Dedicated CLI: `match std::env::args().nth(1)`: none, or `--print-config-template`; any other
  argument bails "unknown argument ... (only --print-config-template)" —
  [game_server/src/main.rs L25-33](crates/game_server/src/main.rs)
- `generate_world`: builds `WorldGenerator::new(seed, &world.worldgen, &world.registry)`,
  `SavedBlocks::Of(Arc::new(world.registry.clone()))`, `ServerWorld::open(generator, radius,
  &world.loads.0, &saved)` (blocking loads of the spawn area) —
  [startup.rs L203-231](crates/game_server/src/startup.rs)
- A saved spawn chunk that cannot be restored stops the start:
  `SpawnAreaError::Unreadable` "saved spawn chunk {pos} is unreadable ({error}): restore a backup
  of the world" — [world/spawn.rs L73-86](crates/game_server/src/world/spawn.rs)
- `insert_world_registry(app, registry)` inserts `ContentSnapshot` (from `build_snapshot`),
  `WorldBlocks(SavedBlocks::Of(Arc<registry>))` (what acquire tasks check saved chunks against)
  and `Blocks(registry)` — [session/pre_game.rs L77-99](crates/game_server/src/session/pre_game.rs);
  `WorldBlocks` defined [world/generation.rs L689](crates/game_server/src/world/generation.rs),
  read by `spawn_generation` [generation.rs L429-446](crates/game_server/src/world/generation.rs)
- `open_world(config, registry, pack)` / `open_existing_world` -> `open_or_create`: name check,
  lock (`world.lock`, `File::try_lock`, no wait), read or create `world.ron` —
  [world/folder.rs L195-240, L352](crates/game_server/src/world/folder.rs)
- `WorldMeta::check` validates the world's worldgen snapshot with
  `game_content::load_worldgen(&self.worldgen, registry)` where `registry` is the **content**
  registry, and compares it with the pack's settings through `with_canonical_blocks` — a block
  named by the world's `worldgen.ron` snapshot that the pack removed is `Mismatch::SnapshotInvalid`
  (the world refuses to open before the database) —
  [world/folder/meta.rs L285-350](crates/game_server/src/world/folder/meta.rs)
- `WorldGenerator::new` resolves worldgen block names with `registry.id_of(name)`
  (`WorldGenError::MissingBlock`) — [game_worldgen/src/lib.rs L69-73, L134-160](crates/game_worldgen/src/lib.rs)
- Single player: `solo::run_store` (exclusive, on the title) pops `SoloRequest::Play(id)` and
  calls `integrated::play(world, config.choose_world(id), content)`; other requests run as
  `IoTaskPool` tasks one at a time, each refilling `WorldList` —
  [game/src/solo.rs L87-164](crates/game/src/solo.rs)
- `integrated::play`: only on the title and when no server thread runs; builds `WorldSettings
  { config, content, existing_only: true, lan_ip: None }`, `start(..)`; Ok -> `AppState::Session`;
  Err before the thread -> `MenuNotice(format!("{error:#}"))` and `MenuScreen::Main` —
  [game/src/integrated.rs L226-263](crates/game/src/integrated.rs)
- `start` spawns the `server` thread (`run_server`), inserts `PendingConnection { started:
  Receiver<Progress> }`, `LocalWorld`, the LAN channels; `Progress::{Started, Failed(String)}`
  is the only thread -> client message before play; `connect_when_started` turns `Failed` into a
  notice and `AppState::Leaving` — [integrated.rs L299-440](crates/game/src/integrated.rs)
- `open_and_run`: `open_existing_world` -> `open_world_database` -> `log_world` -> `run_world`
  (which calls `generate_world` first) -> `closer.close()` —
  [integrated.rs L514-570](crates/game/src/integrated.rs)
- Configuration: layers code default < RON file < allowlisted `VOXEL_*` < command line
  (`ConfigOrigin::{Default, File, Env, Cli { flag }}`) —
  [game_content/src/config.rs L1-19](crates/game_content/src/config.rs),
  [config/origin.rs L16-29](crates/game_content/src/config/origin.rs). `ConfigOrigin::Cli` is used
  only by `game_bots` (`config.rs` L190) and tests; the server has none. File-only settings are
  rows of the `server_settings!` table (e.g. `db_quick_check: bool = true, none, "..."`) —
  [config/settings.rs L935-950](crates/game_server/src/config/settings.rs); env names in
  [config.rs L30-55](crates/game_server/src/config.rs); `load_dedicated` / `load_integrated` in
  [config/disk.rs L32, L60](crates/game_server/src/config/disk.rs)
- game_server AGENTS.md: "a new file-only setting is one row of the `server_settings!` table";
  `allow_cheats` is a creation-only setting "described in the template's header but never
  written"; `ServerConfig::choose_world(name)` drops a configured seed (crate rules).

### Inferences
- The natural hook is a new step inside or right after `open_world_database` (it already has the
  writer, the registry and `placeholders`), before `generate_world`; both binaries already call
  it, so one library function serves both (game AGENTS.md: "If the integrated server needs
  something the dedicated one does not have, add it to `game_server` behind a function both can
  call").
- `open_world_database` already **writes** before anything could ask (appends new rows, stores
  the content hash). A "detect, ask, then write" flow that must stay read-only until confirmed
  needs either a read-only pre-check (a `peek`-style read of `block_names` + pure
  `assign_block_ids`, see section 3) or acceptance that these two writes happen first (they are
  harmless: rows appended, hash).
- Single player needs a round trip that does not exist: either (a) the check runs on the title
  side before `Play` (e.g. in the store's `list`, as a `WorldStatus`/`WorldEntry` field, or as a
  new `SoloRequest`), then Play carries a "purge confirmed" flag in `WorldSettings`; or (b) the
  server thread pauses and asks over a new `Progress` variant. (a) fits the existing patterns
  (store calls on the `IoTaskPool`, one at a time, locks tried and released).
- Dedicated: either a file-only setting (`server_settings!` row) or the first real server CLI
  flag (`ConfigOrigin::Cli`); a one-shot destructive action fits a flag better than a persistent
  file setting (a setting left on would purge again after every pack change). game_bots'
  `config.rs` is the in-repo CLI pattern.
- A world whose worldgen snapshot names a removed block never reaches the database step
  (`Mismatch::SnapshotInvalid`); purge cannot fix that case.

### Gaps
- No existing UI or protocol for the server thread to ask the menu a question; whether the owner
  prefers the check on the list (before Play) or at Play is undecided.

## 3. Persistence: schema, journal, restore, writer, backup, meta keys, blocking helpers

### Takeaway
A chunk on disk is one `chunk` row (checkpoint: `format`, `codec`, `revision`, `data`, and since
M5 `parts_codec`/`parts`) plus `chunk_edits` journal rows (`block` and `second` ids). Loads read
both in one read transaction; `restore` (server) decodes, replays, compacts and validates against
the world registry, failing on a mixed cell with a placeholder half (`InvalidCell` ->
quarantine). Writes only go through `Request::CommitTick(TickBatch)` (one `BEGIN IMMEDIATE`
transaction; a checkpoint upserts the row and deletes the chunk's whole journal). There is no
request that enumerates saved chunks, no backup code (`VACUUM INTO` is "planned"), and only two
`MetaKey`s.

### Cited Findings
- Schema (`migrations/`, never edited once committed): `world_meta(key TEXT PK, value TEXT)`;
  `block_names(id 0..65535 PK, name UNIQUE, id 0 air)` "Append only: a row is never updated nor
  deleted, an id never reused" — `20261210120000_world.up.sql`; `chunk(key PK >= 0, format
  0..255, codec IN (0,1,2), dict_id, revision u32, data BLOB 1..65825)`, `chunk_edits(chunk,
  seq, revision, local 0..32767, block 0..65535, PK (chunk, seq)) WITHOUT ROWID` —
  `20261210180000_chunks.up.sql`; air may be `mossholm:air` or `core:air` —
  `20261213200000_air_name.up.sql`; `chunk.parts_codec IN (0,1)`, `chunk.parts BLOB` (NULL
  together; 1..65825), `chunk_edits.second INTEGER NOT NULL DEFAULT 0` —
  `20261218120000_mixed_cells.up.sql` ([migrations/](crates/game_persistence/migrations))
- The mixed-cells migration's `down` refuses while any second part is stored (test
  `the_mixed_cells_migration_never_goes_down_over_a_second_part`) — game_persistence AGENTS.md,
  [database/tests.rs L115](crates/game_persistence/src/database/tests.rs)
- `MetaKey::{ContentHash ("content_hash"), CheatsUsed ("cheats_used")}`; "Never change one:
  worlds already store it" — [request.rs L14-34](crates/game_persistence/src/request.rs)
- `Request::{BlockNames, RecordBlockNames(Vec<BlockNameRow>), GetMeta, SetMeta, Flush,
  CommitTick(TickBatch)}`; `Outcome::{BlockNames, Recorded, Meta, MetaSet, Flushed,
  TickCommitted(Vec<SavedChunk>)}` — [request.rs L36-83](crates/game_persistence/src/request.rs);
  served by `Database::handle` [database.rs L127-144](crates/game_persistence/src/database.rs)
- Blocking start-up helpers: `DbClient::call_blocking(request)` ("Start-up only, before the app
  runs ... only with no request pending", else `DbError::Busy`), `block_names_blocking`,
  `record_block_names_blocking`, `meta_blocking`, `set_meta_blocking` —
  [writer.rs L185-240](crates/game_persistence/src/writer.rs); `ChunkLoads::load_blocking(key)`
  "start-up only (the spawn area, before the app runs), and tests" —
  [writer/load.rs L94-129](crates/game_persistence/src/writer/load.rs)
- `WorldDb { client, loads, player_loads, writer, info }`; `WorldDb::open` starts the `world-db`
  thread and waits for open — [writer.rs L46-117](crates/game_persistence/src/writer.rs)
- One writer connection, every write `BEGIN IMMEDIATE`, explicit rollback; PRAGMAs (WAL,
  `page_size` 4096, no auto-vacuum, `mmap_size=0`); `close()` = `wal_checkpoint(TRUNCATE)` +
  `PRAGMA optimize` — [database.rs L1-225, L343-377](crates/game_persistence/src/database.rs)
- `append_block_names`: `INSERT ... WHERE ?1 = (SELECT COALESCE(MAX(id)+1, 0) ...)`,
  `NotAppended` otherwise — [database.rs L310-333](crates/game_persistence/src/database.rs)
- `JournalEdit { chunk, revision, local, block, second }`, `Checkpoint { chunk, revision, blob,
  parts: Option<ChunkBlob> }`, `SavedChunk` — [chunk/batch.rs L8-39](crates/game_persistence/src/chunk/batch.rs)
- Tick commit: `check(batch)` refuses two checkpoints of one chunk or a checkpoint at another
  revision than that tick's last edit of the chunk (`InvalidBatch`); `write_edits` numbers rows
  from `next_seq`; `write_checkpoints` upserts with `ON CONFLICT (key) DO UPDATE` (never
  `REPLACE`) then `DELETE FROM chunk_edits WHERE chunk = ?1` —
  [database/chunks.rs L17-124](crates/game_persistence/src/database/chunks.rs). Any failure rolls
  the tick back **and halts the journal** (`DbError::JournalHalted` for later `CommitTick`s);
  order in a tick: new players, joins, journal rows, checkpoints, player saves, permissions
  (game_persistence AGENTS.md; kill points in `database/tick.rs`).
- `ChunkBlob` (`codec: Raw | Zstd`, `bytes: Arc<[u8]>`): `from_payload(&ChunkPayload)` keeps the
  wire's bytes (`Uniform` -> raw `encode()`, `Encoded` -> zstd bytes), `None` for bytes the table
  would refuse; `from_db` refuses another `format`, codec, dictionary or length (`Corrupt`);
  `decode()` bounded — [chunk/blob.rs L14-146](crates/game_persistence/src/chunk/blob.rs)
- Load: one deferred read transaction per chunk (blob length checked in SQL first: `SELECT ...
  FROM chunk WHERE key = ?1`, then `SELECT revision, local, block, second FROM chunk_edits WHERE
  chunk = ?1 ORDER BY seq LIMIT MAX_JOURNAL_ROWS+1`); journal without checkpoint, out of revision
  sequence or past `MAX_JOURNAL_ROWS` (65,536) is `Corrupt`; `StoredChunk { revision, blob,
  parts, edits }`; `StoredChunk::check` public — [writer/load.rs L37-69, L240-341](crates/game_persistence/src/writer/load.rs)
- The only SQL touching `chunk`/`chunk_edits` outside tests: the per-key load, the checkpoint
  upsert/delete, `SELECT MAX(seq)`; **no query lists chunk keys** (grep of `FROM chunk` over
  `crates/**/*.rs`).
- Server restore: `restore(pos, StoredChunk, &SavedBlocks)` decodes blob and parts, replays every
  journal row into both layers (`chunk.set(local, block)`; the second layer created when a row has
  a non-air second), compacts both, drops an all-air layer, refuses an id the registry lacks
  (`UnknownBlock`; placeholders are "contained", so they pass) via `unknown_block` (palette, or
  32,768 reads for a direct chunk), then refuses any mixed cell that is not `is_normal_cell`
  (`InvalidCell`), then builds `ChunkData` at the last revision —
  [world/acquire.rs L205-276](crates/game_server/src/world/acquire.rs)
- `SavedBlocks::{Any, Of(Arc<BlockRegistry>)}`; `known` = `registry.contains`, `is_cell` =
  `is_normal_cell` — [acquire.rs L73-95](crates/game_server/src/world/acquire.rs)
- `decide`: `Ok(None)` -> generate; `Ok(Some)` -> decode; `Corrupt` -> quarantine (never loaded
  this run, never generated over); other errors -> retry — [acquire.rs L22-43](crates/game_server/src/world/acquire.rs)
- From a restored chunk to a checkpoint: `chunk_data_at(pos, &chunk, parts, revision)` ->
  `WorldToClient::ChunkData` (`chunk_payload`: `Uniform` or zstd `encode_compressed`), then
  `save::checkpoint_from(&message) -> Option<Checkpoint>` —
  [world.rs L235-284](crates/game_server/src/world.rs), [world/save.rs L549-569](crates/game_server/src/world/save.rs)
- Start-up write pattern without an app: `prefill_world` (a bench fixture) commits
  checkpoint-only ticks of `BATCH = 64` chunks through `call_blocking(Request::CommitTick(..))`,
  looking every chunk up first and never overwriting a saved one —
  [world/prefill.rs L1-60](crates/game_server/src/world/prefill.rs)
- Backup: game_persistence AGENTS.md: "never a file copy of a live database (backups: `VACUUM
  INTO`, planned)"; nothing in the code implements one (no `VACUUM` in `crates/`).
- `peek_meta(path, key)`: blocking, one read-only connection, no migration, never creates the
  file, `immutable` when no `-wal`, 200 ms busy timeout, refused inside a runtime; used by the
  world list for `cheats_used` — [peek.rs L1-80](crates/game_persistence/src/peek.rs),
  [world/store.rs L412-415](crates/game_server/src/world/store.rs)
- Server side of loads at run time: acquire tasks on the generation pool, `WorldLoads`; the spawn
  area through `acquire_blocking` — [acquire.rs L146-203](crates/game_server/src/world/acquire.rs)

### Inferences
- A purge = for every saved chunk: load (`StoredChunk`), replay as `restore` does but **map
  placeholder ids to air before the cell check**, normalize every mixed cell, compact, then write
  a checkpoint (it deletes the journal rows in the same transaction). Reusing `restore` as is
  fails: it rejects exactly the cells to fix (`InvalidCell`). A `restore_with(map)` or a
  pre-validation hook is the smallest change.
- No new journal format is needed: the checkpoint path already collapses journals; but there is
  no key enumeration — a new read request (paged `SELECT key FROM chunk ORDER BY key LIMIT ?
  OFFSET/after ?`, plus orphan journal chunks `SELECT DISTINCT chunk FROM chunk_edits` which are
  corruption) or a dedicated writer-side `Request::Purge { ids }` streaming inside the writer.
- `InvalidBatch` only constrains a checkpoint when the same batch has edits of that chunk, so a
  checkpoint-only batch may carry any revision; writing `revision + 1` keeps the revision moving
  forward (no client holds the chunk at start-up, so either works).
- Atomicity: per batch only; a crash mid-purge leaves part of the world purged. Re-running is
  idempotent (placeholders stay placeholders), so a `world_meta` "purge in progress" marker plus
  resume at next open, or a single transaction over the whole world (large WAL), are the two
  options; the backup is what makes the partial state recoverable.
- `VACUUM INTO 'file'` must run on the writer's connection (the only writer) outside a
  transaction: a new `Request` variant (e.g. `Backup(PathBuf)`); `world.ron` (written once) can be
  copied as a plain file under the lock.
- A purge running in `open_world_database`'s step happens under `world.lock` and before
  `generate_world`, so the spawn area (which would otherwise stop the start on an `InvalidCell`)
  loads the purged chunks.

### Gaps
- No measured cost for scanning all chunks of a large world (the S4b benches measure single
  loads and commits: `research_notes/Chunk persistence S4b/s4b10_measurements.md`, not read here).
- Disk space for a `VACUUM INTO` copy and where backups live (world folder? a `backups/`
  sibling?) are undecided; `world_store::delete` and `refuse_foreign_files` treat unknown files in
  a world folder strictly (see game_server AGENTS.md, world store), so a backup inside the world
  folder would interact with them.

## 4. Chunk codec, palettes and the second layer

### Takeaway
`ChunkStorage` is `Uniform | Paletted (<=256, sorted when compacted) | Direct`; the codec is
versioned (`CHUNK_FORMAT_VERSION` 1) and shared by disk and wire. There is no public API to remap
ids: the palette is `pub(crate)`, and a naive "replace in palette" can create a duplicate entry
(air already present), which the storage forbids. A remap must rebuild (`from_fn`, or a new
palette-level remap that merges duplicates like `compacted` does). The second layer is a full
`ChunkStorage` of second parts, air where single.

### Cited Findings
- Storage enum, `Paletted { palette: Vec<BlockId> (pub(crate)), bits, data }`, `palette()`
  (public, read-only: one block for uniform, the palette for paletted, `None` for direct), `get`,
  `set` (only grows), `compact()` (canonical form: depends only on the blocks), `from_fn` (builds
  the canonical form directly) — [chunk/storage.rs L29-190](crates/game_voxel/src/chunk/storage.rs)
- `Paletted::compacted`: counts used slots, filters, sorts, builds a remap table; comment "The
  palette never holds a block twice (`set` searches it, `decode` refuses duplicates)" —
  [storage.rs L218-250](crates/game_voxel/src/chunk/storage.rs)
- Codec layout: version byte, tag (0 uniform, 1 paletted, 2 direct), palette length 2..=256,
  `u16` ids, packed indices; `decode` refuses duplicate palette entries
  (`DuplicatePaletteEntry`), validates without panicking; "Block ids are not checked against the
  block registry" — [chunk/codec.rs L1-130](crates/game_voxel/src/chunk/codec.rs)
- `MAX_ENCODED_CHUNK_LEN` = 2 + 32768*2 (65,538); `MAX_COMPRESSED_CHUNK_LEN` = zstd bound (65,825,
  the `CHECK` on `chunk.data`); zstd level 1 — [codec.rs L25-30](crates/game_voxel/src/chunk/codec.rs),
  [chunk/compression.rs L19-49](crates/game_voxel/src/chunk/compression.rs)
- Second layer in the simulation: `VoxelWorld::second_layer`, `insert_chunk_with_parts`,
  `set_cell`/`set_block` (game_sim AGENTS.md); server `ChunkCells { blocks, parts }` and
  `insert_into` — [acquire.rs L97-112](crates/game_server/src/world/acquire.rs);
  `parts_payload` compacts and sends `None` for an all-air layer —
  [world.rs L257-275](crates/game_server/src/world.rs)
- game_voxel AGENTS.md: `compact` "counts palette slots for a paletted chunk and marks ids in a
  bit set for a direct one, never a sort"; changing bytes bumps `CHUNK_FORMAT_VERSION`; storage
  optimizations come with a bench (`benches/compact.rs`).
- Audit V4-6 (waits for a measurement): "A second layer left all air after its last part is
  broken" — [ROADMAP.md L190](docs/ROADMAP.md)

### Inferences
- First layer: for a uniform or paletted chunk, the placeholder ids are visible in `palette()`
  (<= 256 reads), so chunks without any placeholder are skipped cheaply; a direct chunk needs
  32,768 reads (as `unknown_block` already does). Rewriting only the palette is the cheap path,
  but it needs a new `game_voxel` function (e.g. `ChunkStorage::map_ids(&self, f) -> Self`, which
  replaces palette entries then merges duplicates through a remap table, then compacts), with the
  usual proptest against a model array and a bench.
- Mixed cells cannot be handled per layer independently: where the **first** part is a
  placeholder and the second a real half, the real half must move to the first layer
  (`normalize_cell(AIR, second)` = `single(second)`) and the second become air; where the second
  is a placeholder, it just becomes air. That needs a per-cell pass over cells whose second is not
  air (only chunks that have a second layer).
- The chunk format and codec do not change: no `CHUNK_FORMAT_VERSION` bump, no migration for
  the data itself (a new `MetaKey` needs none either; a new `Request` variant is in-process only).

### Gaps
- Whether a remaining single half (a slab half whose partner was purged) should stay a half or
  become something else is a design choice; the request says "mixed cells keep their other half".

## 5. Menu UI patterns for a confirmation screen, and how the binary answers

### Takeaway
The title's screens are a `MenuScreen` sub-state; the Solo screen already has an inline
confirmation (Delete: "This cannot be undone." with Delete/Cancel buttons) driven by a screen
resource, every action is a `SoloRequest` event answered by the `game` binary, and errors come
back as `WorldList::error` or a `MenuNotice` on the main screen. Buttons are named (`UiButton`)
so `game/menu` and `cargo xtask menu-check` can drive them.

### Cited Findings
- `MenuScreen { Main, Solo, CreateWorld, Multiplayer }` (`SubStates` of `AppState::Title`), one
  plugin per screen, each spawned on entering with `DespawnOnExit` —
  [game_client/src/menu.rs L1-52](crates/game_client/src/menu.rs)
- Solo screen: `WorldEntry { id, name, last_played, status, allow_cheats, cheats_used }`,
  `WorldStatus { Ready, Locked, Unreadable(String), PartlyDeleted }`, `WorldList { worlds, loaded,
  busy, error }`, `SoloRequest { Refresh, Play(String), Delete(String), Create {..} }` (an
  `Event`, triggered) — [menu/solo.rs L18-72](crates/game_client/src/menu/solo.rs)
- Delete confirmation pattern: `SoloAction::{Play, Delete(id, name), ConfirmDelete,
  CancelDelete, NewWorld, Back}`; `SoloScreen { confirm: Option<(String, String)>, played }`;
  `show_worlds` renders `Delete "{name}"? This cannot be undone.` with `confirm-delete` /
  `cancel-delete` compact buttons and returns early; `on_activate` sets/clears `confirm` and
  triggers `SoloRequest::Delete` — [menu/solo.rs L88-107, L183-226, L303-334](crates/game_client/src/menu/solo.rs)
- Row details join `last_played_text`, `cheats_text` ("Cheats used"/"Cheats allowed") and
  `status_text`; Play enabled only for `WorldStatus::Ready` and when idle —
  [menu/solo.rs L170-177, L242-281](crates/game_client/src/menu/solo.rs)
- `MenuNotice(pub String)` and `notify` (first reason wins) —
  [game_client/src/session.rs L26-36](crates/game_client/src/session.rs); `UiButton` in
  [ui/button.rs L15](crates/game_client/src/ui/button.rs)
- The binary answers in `solo.rs`: `queue_request` observer marks the list busy; `run_store`
  runs one store call at a time on `IoTaskPool`, Play only when none runs; `listed` maps
  `world_store::WorldStatus` to the client's — [game/src/solo.rs L54-196](crates/game/src/solo.rs)
- `world_store::list` (statuses, cheats from `peek_meta`), `create`, `delete` —
  [world/store.rs L72, L205, L296, L365, L412](crates/game_server/src/world/store.rs)
- game_client AGENTS.md: the client never touches world files and may not depend on
  `game_server`; "Activation observers ignore disabled buttons"; tests `menu/solo/tests.rs`;
  `game/menu {fill?, activate?, leave?}` lists the buttons on screen by `UiButton` name.
- game AGENTS.md: tests `playing_a_deleted_world_creates_nothing_and_shows_why`,
  `a_play_failing_before_its_thread_shows_why_on_the_main_screen`,
  `the_solo_adapter_lists_plays_twice_and_deletes_a_world`.

### Inferences
- The cheapest UI is a list-level status (a new `WorldEntry` field or `WorldStatus` variant such
  as "missing content: N blocks") computed by `world_store::list` through a read-only peek of
  `block_names` + `assign_block_ids` (pure) against the loaded content, plus a Play that first
  shows an inline confirmation (same pattern as Delete: "Remove N missing blocks? A backup is made
  first." with `confirm-purge` / `cancel-purge` / maybe "Play without removing") and then sends
  `SoloRequest::Play` with an option (a new field or variant, which `integrated::play` passes in
  `WorldSettings`).
- `world_store::list` today receives only `worlds_dir`; it would need the content registry (the
  `SoloWorld` resource holds it).
- Every new button name must be driveable by `game/menu` for `cargo xtask menu-check` and the
  "prove it on the real binary" rule.

### Gaps
- The exact list of placeholders to show (names can be up to 96 bytes each; many rows) and how
  to bound the text on screen are not specified.

## 6. Items and other places that may keep a block id

### Takeaway
Today block ids live only in chunk data (`chunk.data`, `chunk.parts`) and journal rows
(`chunk_edits.block`, `chunk_edits.second`), plus the `block_names` table itself. Items,
inventories and block entities do not exist yet (phase 5). Block **names** (not ids) also appear
in the world's frozen worldgen snapshot inside `world.ron` and in packs.

### Cited Findings
- No `ItemId`, `ItemDef` or `item_events` in any `crates/**/*.rs` (grep); ROADMAP phase 5 lists
  I0 to I2 as future steps — [ROADMAP.md L196-201](docs/ROADMAP.md)
- INV-26: "No item data in chunk blobs or mod data blobs: items live only in the item tables";
  INV-16: "In the SQL database, an item type is stored by name" —
  [INVARIANTS.md L23, L34](docs/INVARIANTS.md); game_persistence AGENTS.md "Items ... are stored
  by type name, never in chunk blobs".
- Player tables hold position, yaw, modes, roles, grants: no block id —
  [20261211120000_players.up.sql, 20261213120000_permissions.up.sql](crates/game_persistence/migrations)
- `world.ron` stores the worldgen settings text (block names) and is "written once"; the snapshot
  is checked against the content at open (`Mismatch::SnapshotInvalid` / `Worldgen`) —
  [world/folder/meta.rs L285-350](crates/game_server/src/world/folder/meta.rs)
- In memory only: the client's selected block, predicted edits, the server's `ChunkMessages`
  cache and block-update queue (game_client and game_server AGENTS.md) — none persisted.
- Block types' `support_on` lists name blocks of the same pack (game_content AGENTS.md).

### Inferences
- Today the purge has exactly two stores to rewrite (checkpoints with both layers, journal rows),
  which collapse into one operation (rewrite checkpoints). When items arrive (I0-I2), "block
  items" will reference block **types by name**, so a missing block's item would be a separate
  question (ADR 0023 is the place); the purge design should say so.

### Gaps
- ADR 0023 (item definition model) was not read here; whether block items will be stored by type
  name or by state key is not verified.

## 7. Tests to extend

### Takeaway
There is a test for every layer the feature crosses: pure id assignment, the reopened world with
placeholders, the restore of a mixed cell whose material left the pack (a characterisation test
meant to be replaced when compatibility gets its own handling), the D05 support test, the
database append-only tests, the kill tests for whole-tick crashes, the integrated server's
open/close/notice tests, and the Solo screen tests.

### Cited Findings
- `restored_mixed_cell_when_one_material_is_missing`: builds a table with
  `cobblestone_slab[slab=bottom]` + `test_oak_slab[slab=top]`, reopens with the core pack only
  (oak slab becomes a placeholder), asserts a single placeholder restores fine, the mixed cell is
  `Err(RestoreError::InvalidCell)`, a later journal row breaking it restores fine, and with the
  pack back the cell restores both halves; doc: "Characterize the current refusal. Replace this
  assertion when compatibility gains its own diagnostic. Never silently discard an unresolved
  half." — [world/acquire/tests.rs L223-256](crates/game_server/src/world/acquire/tests.rs)
- Other acquire tests: `only_a_never_saved_chunk_is_generated`,
  `a_saved_chunk_comes_back_with_its_journal_replayed_at_its_last_revision`,
  `a_saved_chunk_with_an_id_the_world_does_not_have_is_refused`,
  `a_saved_chunk_comes_back_with_its_mixed_cells`,
  `a_saved_chunk_is_loaded_an_unreadable_one_quarantined_and_neither_is_generated`; helpers
  `two_slabs()`, `id(registry, key)`, `edit(..)`, `stored(..)`, `counting()` —
  [acquire/tests.rs L20-300](crates/game_server/src/world/acquire/tests.rs)
- `a_reopened_world_keeps_its_block_ids_whatever_the_content` (added, removed -> placeholders
  with names and ids, pack back -> same ids), `the_lock_is_held_until_the_database_is_closed`,
  `resolutions_are_reported_in_words_and_bounded` —
  [world/database/tests.rs L39-193](crates/game_server/src/world/database/tests.rs)
- `a_missing_packs_block_still_holds_what_stands_on_it` —
  [edit/updates/tests.rs L455-473](crates/game_server/src/edit/updates/tests.rs)
- Persistence: `block_names_are_only_appended`, `id_zero_is_air_only`,
  `meta_values_are_set_and_replaced`, `the_migrations_go_down_and_up_again`,
  `the_mixed_cells_migration_never_goes_down_over_a_second_part` —
  [game_persistence database/tests.rs L85-337](crates/game_persistence/src/database/tests.rs)
- Kill tests: `kills_at_seeded_moments_never_lose_an_acknowledged_tick`,
  `kills_at_each_kill_point_leave_whole_ticks`, `kills_at_many_seeded_moments` (ignored); the
  child `kill_child`; kill points `TICK_EDITS_WRITTEN`, `TICK_CHUNKS_WRITTEN`,
  `TICK_BEFORE_COMMIT`, `TICK_COMMITTED` (`failpoints::point`, feature `failpoints`) —
  [tests/kill.rs L461-1050](crates/game_persistence/tests/kill.rs),
  [failpoints.rs](crates/game_persistence/src/failpoints.rs)
- Server persistence: `explored_chunks_are_saved_and_load_back_without_the_generator`,
  `a_failed_load_is_retried_after_its_back_off_and_never_generated_over` —
  [world/tests/persistence.rs L16-154](crates/game_server/src/world/tests/persistence.rs);
  end-to-end `edits_survive_restarts_in_the_spawn_area_and_beyond` (three sessions on one file,
  `tests/connection.rs`, per game_server AGENTS.md)
- World folder and store: `a_locked_world_does_not_open_twice`, `every_mismatch_is_listed` —
  [world/folder/tests.rs L122, L236](crates/game_server/src/world/folder/tests.rs);
  `the_list_shows_names_and_status_most_recently_played_first`,
  `the_list_says_whether_a_cheat_was_used` —
  [world/store/tests.rs L145, L329](crates/game_server/src/world/store/tests.rs); peek tests
  [peek/tests.rs L19-89](crates/game_persistence/src/peek/tests.rs)
- Integrated server: `the_world_is_locked_while_the_server_runs_and_reopens_after`,
  `a_damaged_world_database_brings_the_client_back_and_unlocks_the_world`,
  `the_solo_adapter_lists_plays_twice_and_deletes_a_world`,
  `playing_a_deleted_world_creates_nothing_and_shows_why`,
  `a_play_failing_before_its_thread_shows_why_on_the_main_screen` —
  [game/src/integrated/tests.rs L236-790](crates/game/src/integrated/tests.rs)
- Client menu tests: `menu/solo/tests.rs` (game_client AGENTS.md).
- The V4 audit's reproduction command for the characterisation test:
  `cargo nextest run -p game_server restored_mixed_cell_when_one_material_is_missing` —
  [MOSSHOLM_V4/README.md L46](docs/MOSSHOLM_V4/README.md)

### Inferences
- Failure modes to write as tests first (AGENTS.md "Before writing a step"): purge twice in a row
  (idempotent, second finds nothing); purge interrupted between batches (kill test with a new kill
  point, resume or backup restore); a chunk with journal rows on top of its checkpoint (purge
  collapses them and keeps every non-placeholder edit); mixed cells in both orders (placeholder
  first or second) in checkpoint and journal; a direct chunk; a quarantined (corrupt) chunk left
  untouched and reported; a pack put back after the purge (ids resolve, nothing in chunks);
  placeholder rows still in `block_names` (append-only test unchanged); the spawn area that
  previously failed with `SpawnAreaError::Unreadable` now starts; refusal path (user declines:
  nothing written, world opens as today); dedicated server without the option (unchanged).
- `restored_mixed_cell_when_one_material_is_missing` is the test to turn into the purge's
  acceptance test (its doc already asks to be replaced when compatibility handling exists; keep
  "never silently discard": the discard is explicit and confirmed).
- `a_reopened_world_keeps_its_block_ids_whatever_the_content` is the natural place for "purge,
  then pack back, ids unchanged".

### Gaps
- No existing kill point covers a multi-transaction maintenance operation; the kill harness is
  built around tick batches.
