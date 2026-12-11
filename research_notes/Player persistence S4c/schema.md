# Player persistence S4c: tables, columns, keys, constraints and the migration

Scope: the SQL schema and migration for step S4c ("`PlayerId`, identity table, position / look / abilities loaded without blocking the tick, saved on leave and on an interval"), built on what `game_persistence` already does. The login/load flow, the save scheduling and the host identity are only touched where they constrain the schema. Repository facts cite files (paths relative to the repository root); external facts cite primary sources. Read-only research: nothing compiled or run.

## 1. Which player state S4c must persist, and which it must not

### Takeaway
The server holds exactly one piece of durable player state today: the feet position `SimPos` (three `i32` in 1/4096 block). The look is only the heading `yaw: u16` of the last input (the pitch never reaches the server). Flight is either derived from server policy at spawn (`MoveAbilities`) or a client-side toggle (`FLY` bit), so neither can be restored from a row without new code or a protocol change. Persist position and yaw. Do not persist velocity, movement state, the `FLY` bit or the effective abilities in S4c.

### Cited Findings
- `SimPos(pub SubBlockPos)`: "Simulated feet position (center of the bottom face of the box), in 1/4096 of a block. Replicated and predicted". `PrevSimPos` must be "set equal to `SimPos`" on a teleport or respawn. `SimVel(pub SubBlockPos)` is "in 1/4096 of a block per tick". `PlayerInput(pub MoveInput)` is "kept as-is when nothing new arrives". `player_bundle(feet)` spawns "at rest, with no ability" — [crates/game_sim/src/physics/movement.rs](crates/game_sim/src/physics/movement.rs)
- `SubBlockPos { x: i32, y: i32, z: i32 }`, one block = `1 << 12` = 4096 units; "An `i32` covers ±2^19 blocks, 16 times the world bounds" — [crates/game_voxel/src/spatial/fixed.rs](crates/game_voxel/src/spatial/fixed.rs)
- World bounds in blocks: X and Z in `-32_768..32_768` (`WORLD_HALF_EXTENT`), Y in `-512..512` (`WORLD_MIN_Y` inclusive, `WORLD_MAX_Y` exclusive). `BlockPos::is_in_world` and `ChunkPos::is_in_world` check them — [crates/game_voxel/src/spatial/coords.rs](crates/game_voxel/src/spatial/coords.rs). In sub-block units the feet must lie in X/Z `[-134_217_728, 134_217_727]` and Y `[-2_097_152, 2_097_151]` (an inference: bounds × 4096).
- `MoveState { on_ground: bool, coyote_ticks: u8, jump_buffer_ticks: u8, prev_buttons: u8 }`. Its doc says "Everything that influences the next tick lives here … so a rollback restores it". `flying()` is read from `prev_buttons & MoveInput::FLY` — [crates/game_sim/src/physics/player.rs](crates/game_sim/src/physics/player.rs)
- `MoveAbilities { fly: bool, max_fly_speed: i8 }` is "Granted by the server only (never from a client message), replicated". `FLY_SPEED_MIN = -4`, `FLY_SPEED_MAX = 6` — [crates/game_sim/src/physics/player.rs](crates/game_sim/src/physics/player.rs)
- At spawn, `FlightPolicy::abilities(remote.0)` derives the abilities from `server.ron` (`allow_flight`, `max_fly_speed`) and the integrated host's peer id. The code says: "ponytail: granted once at spawn, until server commands and roles can change abilities live" — [crates/game_server/src/session.rs](crates/game_server/src/session.rs); also [crates/game_server/AGENTS.md](crates/game_server/AGENTS.md) "Fly (ADR 0026)".
- `MoveInput::yaw: u16` is the "Camera heading sampled for this tick (not the pitch). The full `u16` range maps to one turn". `FLY` is "a **held mode**, not a key. The client keeps a local toggle and sends this bit at every tick while it is on" — [crates/game_protocol/src/input.rs](crates/game_protocol/src/input.rs)
- The client's `FlyToggle { wanted, last_tap }` is a client resource set by a Space double tap. `FlySpeed` is "kept in memory only (the client `client.ron` may persist it later)" — [crates/game_client/src/player/control.rs](crates/game_client/src/player/control.rs)
- The server has no pitch or look component. Restoring the look after login "would need a server→client message (protocol change, INV-06)" — [research_notes/Persistence/codebase_map.md](research_notes/Persistence/codebase_map.md) §1.4. Grep check: no `pitch` in `game_sim`, `game_server` or `game_protocol` outside the `yaw` doc comment.
- `Tick(pub u32)` — [crates/game_sim/src/lib.rs](crates/game_sim/src/lib.rs). It counts this run's simulation, so it is no durable timestamp (an inference).
- Minecraft stores `Pos` (3 doubles), `Motion` (3 doubles, "Only allows between 10.0 and -10.0 (inclusive), else resets to 0"), `Rotation` (2 floats: yaw, then pitch from -90 to +90) and `OnGround` per entity — [Entity format](https://minecraft.wiki/w/Entity_format). Player files add `abilities{flying, mayfly, instabuild, invulnerable, mayBuild, flySpeed, walkSpeed}`, `playerGameType`, `Dimension` and `DataVersion` — [Player.dat format](https://minecraft.wiki/w/Player.dat_format)
- Luanti's `player` row holds `pitch, yaw, posX, posY, posZ, hp, breath`. It stores no velocity and no flight state — [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp). Flight in Luanti is a privilege kept in the auth database (`user_privileges`, see §2).
- Veloren's `character` holds `character_id, player_uuid, alias, waypoint (Option<String>), hardcore`. It stores a waypoint and map marker, not the exact position: `CharacterPosition { waypoint, map_marker }` serialized as JSON — [models.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/models.rs), [conversions.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/conversions.rs), [V19__move_waypoint_to_stats.sql](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V19__move_waypoint_to_stats.sql)
- The project's earlier plan listed "Position, Look (yaw/pitch, quantized as on the wire), Abilities: flight **granted** and currently flying" and said to "Save the grant separately from the state: MC stores `mayfly` and `flying` separately. Re-validate grants against server rules on load" — [research_notes/Persistence/save_design.md](research_notes/Persistence/save_design.md) §4.1. ADR 0006 accepts losing up to the write-behind window (60 s targeted) of position — [docs/adr/0006-persistence.md](docs/adr/0006-persistence.md)

### Inferences
- **Persist in S4c:** `x, y, z` (the `SimPos` feet) and `yaw` (the last `PlayerInput.0.yaw`, a `u16`). The yaw costs nothing. The server already uses it as the streaming heading (`streaming/order.rs`), so a reconnecting player's first chunks are sent view-aware before its first input arrives. The client cannot yet be told to face it, so it is server-side state only until a protocol change.
- **Do not persist:**
  - `SimVel`: a login is a respawn. Velocity starts at 0, and `PrevSimPos` = `SimPos` per its doc. Minecraft persists `Motion` but clamps it, so even there it is low-value.
  - `MoveState`: coyote and jump-buffer timers, and `prev_buttons`, which is input history.
  - `PlayerInput`: transient input.
  - The `FLY` bit / "currently flying": the next client input overwrites it, and the client's `FlyToggle` starts off. A stored `flying` could not be applied without a server→client message (INV-06).
  - `MoveAbilities`: derived from `FlightPolicy` at every spawn. Persisting the effective value would make a stored copy outlive an operator turning `allow_flight` off.
- **Later columns are cheap to add.** SQLite's `ADD COLUMN` takes a constant default and a `CHECK` that is tested against existing rows (§3). So `pitch` (when the input or a look message carries it) and `flying` (when the server can tell the client to fly) can each come with the change that uses them. Reserving them now would add "columns for later", which goes against the project's rule of no empty structure for later.
- **Roadmap mismatch for the owner:** the S4c line says "abilities". Today nothing per-player can grant or revoke an ability, so there is nothing to save. When commands or roles arrive, store **grants** (privileges) in their own table (§2), never the effective `MoveAbilities`.

### Gaps
- Whether the owner wants the look restored on the client at login (protocol bump plus a server→client message) is a design decision, not a research result.
- The pitch is not on the wire, so it cannot be persisted without a protocol change. Not researched: whether adding it to `MoveInput` is worth a byte per input.

## 2. Schema: tables, columns, types, keys, constraints

### Takeaway
Use three STRICT tables:
1. `player`: a minimal append-only identity anchor. `id INTEGER PRIMARY KEY AUTOINCREMENT` (the rowid alias) is `PlayerId`. Items and grants will reference this table, and it never needs a rebuild.
2. `player_login`: the (provider, subject) → `PlayerId` map. Composite key, `WITHOUT ROWID`, foreign key to `player`.
3. `player_state`: one rowid row per player. Typed integer columns (no JSON or postcard blob) with `CHECK`s matching the Rust types, a `session` number for compare-and-set saves, and unix-ms timestamps bound from Rust.

### Cited Findings
- STRICT allows only "INT, INTEGER, REAL, TEXT, BLOB, ANY". A value that "cannot be losslessly converted" raises `SQLITE_CONSTRAINT_DATATYPE`. STRICT is recognized from 3.37.0, and older SQLite "will report an error" — [STRICT tables](https://www.sqlite.org/stricttables.html). The project requires a bundled SQLite newer than 3.51.2 (`MIN_SQLITE_VERSION = (3, 51, 3)`) — [crates/game_persistence/src/database.rs](crates/game_persistence/src/database.rs)
- In a STRICT table, "when a NULL value is inserted into an INTEGER PRIMARY KEY column, the NULL is automatically converted into a unique integer". "An INTEGER PRIMARY KEY column is an alias for the rowid, but an INT PRIMARY KEY column is not" — [STRICT tables](https://www.sqlite.org/stricttables.html). Only the exact type name `INTEGER` makes a rowid alias. "The parent key of a foreign key constraint is not allowed to use the rowid. The parent key must use named columns only" — [CREATE TABLE](https://www.sqlite.org/lang_createtable.html)
- Without AUTOINCREMENT, "ROWIDs from previously deleted rows might be reused". With it, ROWIDs are "guaranteed to have ROWIDs that have never been used before by the same table" and are monotonically increasing, tracked in `sqlite_sequence`. AUTOINCREMENT "imposes extra CPU, memory, disk space, and disk I/O overhead and should be avoided if not strictly needed" — [AUTOINCREMENT](https://www.sqlite.org/autoinc.html)
- WITHOUT ROWID "is likely to be helpful for tables that have non-integer or composite (multi-column) PRIMARY KEYs and that do not store large strings or BLOBs". Rows should be under about 1/20th of a page (about 200 bytes at 4 KiB). Tables with a single INTEGER primary key run faster as rowid tables. AUTOINCREMENT is an error on WITHOUT ROWID tables — [WITHOUT ROWID](https://www.sqlite.org/withoutrowid.html). The world file's page size is 4,096 (`PAGE_SIZE`) — [crates/game_persistence/src/database.rs](crates/game_persistence/src/database.rs)
- CHECK: a NULL result "is not a constraint violation". "CHECK constraints are only verified when the table is written, not when it is read". `PRAGMA ignore_check_constraints=ON` disables them. In STRICT and WITHOUT ROWID tables, PRIMARY KEY implies NOT NULL — [CREATE TABLE](https://www.sqlite.org/lang_createtable.html)
- Foreign keys "must be enabled separately for each database connection". The parent key must be the PK or UNIQUE. "An index should be created on the child key columns". Actions are `RESTRICT` and `CASCADE`. `defer_foreign_keys` exists. Enabling or disabling FKs inside a transaction "simply has no effect" — [Foreign keys](https://www.sqlite.org/foreignkeys.html)
- The project sets `.foreign_keys(true)` in `common_options`, used by both the writer and the reader connections, and `the_pragmas_are_applied` tests it — [crates/game_persistence/src/database.rs](crates/game_persistence/src/database.rs), [crates/game_persistence/AGENTS.md](crates/game_persistence/AGENTS.md). Existing precedent:
  - `CHECK`s encode Rust type ranges (`revision BETWEEN 0 AND 4294967295`, `block BETWEEN 0 AND 65535`, `id BETWEEN 0 AND 65535`) and closed enumerations (`codec IN (0, 1, 2)`).
  - A rowid table is used for one-integer keys, `WITHOUT ROWID` for composite small rows.
  - `chunk_edits` has no FK, deliberately ("edits without a checkpoint are corruption the loader reports").
  - Upserts use `ON CONFLICT DO UPDATE`, "never `REPLACE`".
  - "A write that expects a state checks it in SQL and fails if `rows_affected` differs".
  - Sources: [migrations/20261210180000_chunks.up.sql](crates/game_persistence/migrations/20261210180000_chunks.up.sql), [migrations/20261210120000_world.up.sql](crates/game_persistence/migrations/20261210120000_world.up.sql), [AGENTS.md](crates/game_persistence/AGENTS.md)
- sqlx 0.9.1 SQLite mapping: `i8`..`i64` and `u8`..`u32` map to INTEGER. `u64` is "decode only" ("encoding is not supported for this type"; decoding "performs a checked conversion"). `bool` maps to `BOOLEAN`. `uuid::Uuid` maps to BLOB or TEXT behind the `uuid` feature — [sqlx::sqlite::types](https://docs.rs/sqlx/0.9.1/sqlx/sqlite/types/index.html). The crate reads rows as tuples (`query_as::<_, (i64, String)>`) with `&'static str` SQL and `?1` binds — [database.rs](crates/game_persistence/src/database.rs), [AGENTS.md](crates/game_persistence/AGENTS.md). The `macros` feature (enabled) implies `derive` — [sqlx 0.9.1 features](https://docs.rs/crate/sqlx/0.9.1/features)
- Date functions: the "subsec" modifier "increases the resolution from seconds to milliseconds". "'now' … returns exactly the same value for multiple invocations within the same sqlite3_step() call" (not per transaction) — [Date and time functions](https://www.sqlite.org/lang_datefunc.html)
- **Luanti** splits identity from state across files:
  - `auth(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE NOT NULL, password TEXT NOT NULL, last_login INTEGER NOT NULL DEFAULT 0)` and `user_privileges(id INTEGER, privilege TEXT, PRIMARY KEY (id, privilege), FOREIGN KEY (id) REFERENCES auth(id) ON DELETE CASCADE)`.
  - In `players.sqlite`: `player(name TEXT NOT NULL PK, pitch/yaw/posX/posY/posZ NUMERIC NOT NULL, hp/breath INT NOT NULL, creation_date/modification_date DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP)`, plus `player_metadata(player, metadata, value)` and `player_inventories`/`player_inventory_items` with `ON DELETE CASCADE` FKs to `player(name)`.
  - `savePlayer` inserts without dates (defaults apply) and updates with `modification_date = CURRENT_TIMESTAMP`.
  - Source: [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp)
- **Minecraft** keys player files by the account UUID ("Server files are named by UUID since 1.7.6-pre1"). It keeps `mayfly` (may fly) apart from `flying` (is flying), and stamps a `DataVersion` per player file — [Player.dat format](https://minecraft.wiki/w/Player.dat_format), [Data version](https://minecraft.wiki/w/Data_version) (via [save_design.md](research_notes/Persistence/save_design.md) §1.1)
- **Veloren:**
  - An `entity(entity_id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT)` table is the shared id source. `body`, `stats`, `character` and `item` take their primary key from it by FK ([V16__item_persistence.sql](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V16__item_persistence.sql)).
  - `character.player_uuid TEXT` got an index in V56 ([V56](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V56__character_player_uuid_index.sql)).
  - Body, waypoint, skills and ability sets are JSON `String` columns with hand-written conversions. On load, a waypoint or body parse failure is an error, while skills fall back to a respec. No per-blob version field was found, only a `hash_val` per skill group ([models.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/models.rs), [conversions.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/conversions.rs)).
  - Its migration list has 71 files, many of them data fixes of item and asset names inside stored data (V10–V15, V17, V18, V21, V24–V31…) — [GitLab tree](https://gitlab.com/api/v4/projects/veloren%2Fveloren/repository/tree?path=server/src/migrations&per_page=100).
- Earlier project sketches:
  - A single `players(player_id INTEGER PRIMARY KEY, auth_kind TEXT, auth_subject TEXT, UNIQUE(auth_kind, auth_subject), created_at, last_seen)` with kinds `local_host`, `dev_client_id` and later `account` ([codebase_map.md](research_notes/Persistence/codebase_map.md) §3).
  - "The host is an ordinary `player` row; the world records `host_player_id`" ([save_design.md](research_notes/Persistence/save_design.md) §4.3).
  - ADR 0003: connect-token user data "will later carry the account identity, converted to a `PlayerId`" ([docs/adr/0003-networking-stack.md](docs/adr/0003-networking-stack.md)).
  - ADR 0018: LAN tokens get host-chosen client ids, and the host must not be identified by id 1 alone before LAN opens ([docs/adr/0018-integrated-server-solo-and-lan.md](docs/adr/0018-integrated-server-solo-and-lan.md)).

### Inferences
**Recommended DDL** (one migration, §3). Every numeric `CHECK` mirrors the Rust type that decodes the column, as the chunk tables do:

```sql
-- Players (step S4c). A PlayerId is this world's own id for a person: allocated here, never
-- reused (AUTOINCREMENT), never deleted. Logins map an outside identity to it; the state is
-- what the server restores at spawn. Items (I2) and grants will reference player(id), which
-- is why player holds nothing that could need a table rebuild.

-- One row per PlayerId, append only (never UPDATE of id, never DELETE).
CREATE TABLE player (
    -- game_protocol::PlayerId (u32). AUTOINCREMENT: an id is never handed out twice, even if
    -- a row were deleted by hand (sqlite.org/autoinc.html); inserts are rare, so its cost
    -- does not matter.
    id         INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id BETWEEN 1 AND 4294967295),
    -- Unix milliseconds (UTC) when the writer created the row.
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0)
) STRICT;

-- Outside identity -> PlayerId. Composite key, small rows: WITHOUT ROWID.
CREATE TABLE player_login (
    -- game_persistence::LoginProvider as_str(); append a value with a migration.
    provider      TEXT    NOT NULL CHECK (provider IN ('local_host', 'dev_client', 'lan_token', 'account')),
    -- Provider-specific bytes, compared exactly: a local profile UUID (16 bytes), a netcode
    -- client id (u64 big-endian, 8 bytes), later an account id.
    subject       BLOB    NOT NULL CHECK (length(subject) BETWEEN 1 AND 64),
    player        INTEGER NOT NULL REFERENCES player (id) ON DELETE RESTRICT,
    created_ms    INTEGER NOT NULL CHECK (created_ms >= 0),
    last_login_ms INTEGER NOT NULL CHECK (last_login_ms >= created_ms),
    PRIMARY KEY (provider, subject)
) STRICT, WITHOUT ROWID;
-- FK child index (sqlite.org/foreignkeys.html), also "every login of a player".
CREATE INDEX player_login_by_player ON player_login (player);

-- What the server restores at spawn. One row per player once it has been saved; no row =
-- never saved (spawn at SpawnPoint). A rowid table keyed by the PlayerId (the same integer).
CREATE TABLE player_state (
    player   INTEGER PRIMARY KEY REFERENCES player (id) ON DELETE RESTRICT,
    -- Incremented by each login of this player (in the login transaction); a save carries the
    -- session it was taken in and is refused for any other (rows_affected 0).
    session  INTEGER NOT NULL CHECK (session >= 1),
    -- game_sim::SimPos feet, i32 in 1/4096 block (ADR 0007). Only the i32 range here: world
    -- bounds are checked by the loader, so a bounds change never needs a table rebuild.
    x        INTEGER NOT NULL CHECK (x BETWEEN -2147483648 AND 2147483647),
    y        INTEGER NOT NULL CHECK (y BETWEEN -2147483648 AND 2147483647),
    z        INTEGER NOT NULL CHECK (z BETWEEN -2147483648 AND 2147483647),
    -- game_protocol::MoveInput::yaw (u16, one turn).
    yaw      INTEGER NOT NULL CHECK (yaw BETWEEN 0 AND 65535),
    -- Unix milliseconds (UTC) of the save that wrote this row.
    saved_ms INTEGER NOT NULL CHECK (saved_ms >= 0)
) STRICT;
```

Down (children first: with `foreign_keys` on, dropping a parent that still has child rows fails):
```sql
-- Undoes <timestamp>_players.up.sql.
DROP TABLE player_state;
DROP INDEX player_login_by_player;
DROP TABLE player_login;
DROP TABLE player;
```

**Why each choice:**
- **Identity anchor separate from state.**
  - FK parents must be stable. SQLite cannot alter a `CHECK` or a column type in place, and the 12-step rebuild needs `foreign_keys=OFF`. That pragma is a no-op inside a transaction, and sqlx runs each migration in one, on a writer connection opened with `foreign_keys(true)`. So keep everything that will evolve (`player_state`, `player_login`) out of the table that I2's containers and future grants point at.
  - "No state row" naturally means "never saved, spawn at `SpawnPoint`".
  - Resetting a player's position means deleting one state row, and nothing references it.
  - This mirrors Luanti's `auth` (identity, integer id) versus `player` (state), and Veloren's `entity` id table.
- **`INTEGER PRIMARY KEY` (rowid alias) for `PlayerId`, not a UUID BLOB.** `PlayerId` is per world (each `world.sqlite` is self-contained, ADR 0006). The cross-world identity is the login `subject`, which may itself be a UUID. A rowid key is 1–8 bytes as a varint, and keeps the FK indexes and item rows (I2) small. Minecraft keys files by account UUID because one player directory is shared by every world on a server. Here a world is the unit, so a local integer is enough.
- **AUTOINCREMENT on `player` despite SQLite's overhead warning.** Never reusing an id is the project's rule for every persisted id (block ids, `ItemId`, INV-25), and player inserts happen once per new person. Also forbid `DELETE FROM player` in code (append only, like `block_names`). Unverified detail: AUTOINCREMENT creates the internal `sqlite_sequence` table. Check that `the_migrations_go_down_and_up_again` still passes, since `DROP TABLE` should remove the table's `sqlite_sequence` row but `sqlite_sequence` itself stays.
- **`PlayerId` as `u32` with `CHECK (id BETWEEN 1 AND 4294967295)`.** Zero stays free as a niche (`NonZeroU32` if wanted). It is small as a postcard varint on the wire later, and decoding is `u32::try_from(i64)`, where a failure is `DbError::Corrupt`. sqlx cannot encode `u64`, so a `u64` id would need `i64` casts anyway. An exhausted id space would fail on the `CHECK`, cleanly.
- **`player_login` keyed by `(provider, subject)`, not a `UNIQUE` pair on `player`.**
  - One person can later link several identities (local profile and account) to one `PlayerId` without a migration.
  - A provider can be added by rebuilding `player_login` alone (nothing references it).
  - `subject` is a BLOB because the netcode client id is a `u64`, which is not encodable as INTEGER by sqlx and exceeds `i64` above 2^63. A profile UUID is 16 bytes.
  - `provider` is TEXT like `MetaKey::as_str` (readable in a DB browser), closed by `CHECK IN`. The project's codec precedent uses integer codes, which is equally valid.
  - Dev ids (`dev_client`) are insecure by design (a client picks its own under `Authentication::Manual`). Document that, and never accept them once X1 is lifted (INV-20).
- **Typed columns, no JSON or postcard blob.**
  - `CHECK`s can bound each value, rows stay queryable ("players near X") and are readable in a DB browser.
  - The schema version lives in `_sqlx_migrations`, so no per-row format field is needed.
  - Veloren's JSON columns needed hand-written conversions, error paths and a long tail of data-fix migrations. Postcard field order is protocol-like and brittle across versions.
  - The chunk table needs `format` and `codec` only because its payload is opaque. Plain columns are versioned by migrations, and a semantic change (units, yaw convention) is a data migration in SQL (`UPDATE … SET`).
  - Recommendation: **no per-row `format`/`data_version` column** in `player_state`. This departs from `save_design.md` §4.1 "per-player data version", which assumed a blob.
- **Abilities: neither a bitflags INTEGER nor bool columns in S4c.** When per-player grants exist, use a privilege table in Luanti's `user_privileges` style, which is data-driven (mods can add privileges) and queryable: `player_grant(player INTEGER NOT NULL REFERENCES player(id), grant TEXT NOT NULL, value INTEGER, granted_ms INTEGER NOT NULL, PRIMARY KEY (player, grant)) STRICT, WITHOUT ROWID`. The effective `MoveAbilities` would be `f(FlightPolicy, grants)`, computed at spawn.
  - A bitflags INTEGER hides meaning, needs a `CHECK (abilities & ~known = 0)` that must be rebuilt for every new bit, and cannot hold a value such as `max_fly_speed`.
  - Bool columns each need a migration.
- **Timestamps as unix-ms INTEGER, bound from Rust on the writer thread** (`SystemTime::now()` in `game_persistence`, never in `game_sim`).
  - Binding makes them testable with a fake clock.
  - It also avoids `unixepoch('subsec') * 1000`, which yields a REAL. A STRICT INTEGER column refuses a REAL that is not losslessly integral (`SQLITE_CONSTRAINT_DATATYPE`), so that expression would need a `CAST`.
  - It avoids `DEFAULT CURRENT_TIMESTAMP` (TEXT, and forbidden in `ADD COLUMN`).
  - `Tick` (`u32`) is per run, so it is no durable clock.
- **`session` instead of a save sequence.** The writer is FIFO, so saves of one session cannot reorder. The real risk is a snapshot from an *older* session (a reconnect while the leave save is queued, "Same Player Twice") overwriting newer state. The login transaction increments `session`. Each save is `INSERT … ON CONFLICT (player) DO UPDATE SET … WHERE player_state.session = excluded.session`, and `rows_affected != 1` becomes a typed error, following the crate's compare-and-set rule.
  - The first save of a player (no row yet) inserts with the login's session.
  - Alternative: keep the session counter in `player_login` or `player`. That adds a mutable column to the anchor, so `player_state` is the better home. But then the login must upsert a state row even before the first save, or the counter must live in the identity row. Decide with the flow design; another option is a nullable-position design where the row exists from the first login.
- **No `last_save`/`last_login` on `player`.** `last_login_ms` is per identity in `player_login` (which identity logged in when), and `saved_ms` is in `player_state`. `player` stays append-only.
- **Host identity:** the host is an ordinary `player`/`player_login` row (provider `local_host`, subject = a local profile UUID created once in the user data directory and passed in process). This matches Minecraft's move from a `Player` tag in `level.dat` to `singleplayer_uuid` ([save_design.md](research_notes/Persistence/save_design.md) §1.1, §4.3). A `MetaKey::HostPlayer` in `world_meta` is optional (only to show "the host's" data in tools), since lookups go through `player_login`.

### Gaps
- Whether sqlx 0.9.1 decodes a Rust `bool` from a STRICT `INTEGER` column was not verified. Its type table lists `bool` ↔ `BOOLEAN`. Recommendation: read `i64` and convert, as the crate already does for every integer.
- `sqlite_sequence` behaviour on `DROP TABLE` (row removed, table kept) was not verified on sqlite.org in this session.
- The exact semantics of `ON CONFLICT … DO UPDATE … WHERE` with `rows_affected` (0 when the WHERE is false) were not re-verified on sqlite.org's UPSERT page in this session. Test it on a real file before relying on it.
- Where the session counter lives (state row versus identity row) depends on the login/load flow, which is outside this note.

## 3. Migrations: sqlx 0.9.1, file naming, up/down content, constraints on future changes

### Takeaway
Add one new reversible pair, `migrations/<YYYYMMDDHHMMSS>_players.up.sql` / `.down.sql`, with a timestamp later than `20261210180000`. Use `sqlx migrate add -r players` or write it by hand. It is embedded by the existing `sqlx::migrate!("./migrations")` and rebuilt via `build.rs`. Never edit the two committed migrations. Future player-state changes should be `ADD COLUMN`s with constant defaults. Anything else is a table rebuild, which is why nothing should reference `player_state`.

### Cited Findings
- `migrate!` "Embeds migrations into the binary by expanding to a static instance of" `Migrator`. The default path is `./migrations`, relative to the crate's `Cargo.toml`. Changing migrations without Rust source may not trigger a rebuild, so on stable Rust a build script prints `cargo:rerun-if-changed=migrations` — [sqlx::migrate!](https://docs.rs/sqlx/0.9.1/sqlx/macro.migrate.html). The crate already has `static MIGRATOR: Migrator = sqlx::migrate!("./migrations")` and a `build.rs` printing `cargo::rerun-if-changed=migrations` — [database.rs](crates/game_persistence/src/database.rs), [build.rs](crates/game_persistence/build.rs)
- `Migrator::run` runs pending migrations. `undo(migrator, target)` runs "down migrations … until a specific version". `set_ignore_missing` controls "whether applied migrations that are missing from the resolved migrations should be ignored". `version_exists(i64)` — [Migrator](https://docs.rs/sqlx/0.9.1/sqlx/migrate/struct.Migrator.html). The project maps `MigrateError::VersionMissing` to `OpenError::NewerSchema` (a world from a newer build is never touched) — [database.rs](crates/game_persistence/src/database.rs)
- Project rules:
  - Migrations are reversible, named `<YYYYMMDDHHMMSS>_<name>.up.sql` and `.down.sql`.
  - "a committed migration is considered applied: never modify it, not even a comment (its checksum is stored in every world)".
  - `STRICT`, `NOT NULL`, `CHECK`s and keys go in the schema.
  - "every migration's `down` is tested (`the_migrations_go_down_and_up_again`)".
  - Tests run on real files in a temp folder, never `#[sqlx::test]`.
  - "A new `format` or `codec` value ships with a migration (even an empty one), so an older build refuses the file at open".
  - Source: [crates/game_persistence/AGENTS.md](crates/game_persistence/AGENTS.md)
- Existing migrations: `20261210120000_world` (`world_meta`, `block_names`) and `20261210180000_chunks` (`chunk`, `chunk_edits`). Their down files drop the tables in reverse order — [migrations/](crates/game_persistence/migrations/)
- `ALTER TABLE ADD COLUMN`:
  - It allows no PRIMARY KEY or UNIQUE, and no default of `CURRENT_*` or "an expression in parentheses".
  - NOT NULL needs a non-NULL default.
  - With FKs enabled, a `REFERENCES` column "must have a default value of NULL".
  - An added `CHECK` is "tested against all preexisting rows" (since 3.37.0).
  - `DROP COLUMN` fails for a PK, UNIQUE, indexed or CHECK-referenced column, among others.
  - Other changes use the 12-step rebuild, whose step 1 is `PRAGMA foreign_keys=OFF`.
  - Source: [ALTER TABLE](https://www.sqlite.org/lang_altertable.html)
- "It is not possible to enable or disable foreign key constraints in the middle of a multi-statement transaction … it simply has no effect". `defer_foreign_keys` defers checks to COMMIT — [Foreign keys](https://www.sqlite.org/foreignkeys.html)
- Veloren accumulated 71 migrations, most of them data rewrites of names inside stored data — [GitLab tree](https://gitlab.com/api/v4/projects/veloren%2Fveloren/repository/tree?path=server/src/migrations&per_page=100)

### Inferences
- **File pair:** e.g. `crates/game_persistence/migrations/20261212090000_players.up.sql` and `.down.sql` (use the real creation time). Contents are the DDL and down script of §2, with a header comment citing the S4c report, in the style of the two existing files. The `down` drops `player_state`, then the index, then `player_login`, then `player`. With `foreign_keys` on, `DROP TABLE player` first would run an implicit delete that the child FKs refuse.
- **A world opened by an older build after S4c:** `VersionMissing` → `NewerSchema`, refused. That is the desired behaviour, and it needs no work.
- **Future changes, planned now:**
  - `pitch`, `flying` and later health are `ADD COLUMN … INTEGER NOT NULL DEFAULT 0 CHECK (…)` (cheap, in-transaction).
  - A per-player modified-chunk quota counter (INV-20) is another `ADD COLUMN` on `player_state`. It could also go in its own table if it changes per edit, to avoid rewriting the position row.
  - A changed `CHECK` or type on `player_state`/`player_login` means a rebuild. It works inside sqlx's migration transaction only because nothing references those two tables.
  - A rebuild of `player` itself (referenced by items in I2) would need FKs off outside a transaction. Unverified: sqlx's per-migration "no transaction" option in 0.9.1. Hence the minimal, append-only `player`.
- **Tests:**
  - Extend `the_migrations_go_down_and_up_again`. No change is needed if it iterates `MIGRATOR` already; just check that `sqlite_sequence` does not break its comparison.
  - In `src/database/…/tests.rs`, add a schema `CHECK` test per column on a real file (out-of-range `yaw`, `x` past `i32`, `id` 0, unknown provider, oversize subject, orphan `player_state.player` refused by the FK), mirroring `src/chunk/tests.rs` "the schema's `CHECK`s on a real file".
  - Add a proptest round trip: random `SimPos`/yaw → save → load equal.

### Gaps
- sqlx 0.9.1's support for a per-migration "no transaction" directive was not verified on docs.rs in this session.
- `MigrateError::VersionMissing` semantics are as the project uses them (tested there), not re-read on docs.rs (the `Migrator` page does not describe it).

## 4. Validation on load: corrupt or out-of-range rows

### Takeaway
`CHECK`s guard writes only, so every value read back is untrusted (crate rule). Treat **identity** faults (a `player_login`/`player` row that cannot be decoded) as `DbError::Corrupt`: refuse that login with a typed error, and never silently create a new `PlayerId`, which would orphan the player's items in I2. Treat **state** faults (a position outside the world, or a position inside blocks once the chunk is loaded) as recoverable: log a `warn`, spawn at `SpawnPoint` (or nudge to the nearest free space), and overwrite on the next save. Never clamp a position silently to the border.

### Cited Findings
- "CHECK constraints are only verified when the table is written, not when it is read", and can be disabled by `PRAGMA ignore_check_constraints=ON` — [CREATE TABLE](https://www.sqlite.org/lang_createtable.html). STRICT typing is not enforced by SQLite older than 3.37 opening the file with `writable_schema=ON`, and "PRAGMA quick_check" detects it afterwards — [STRICT tables](https://www.sqlite.org/stricttables.html)
- Crate rule: "a value read from the database is untrusted (a bad id is `DbError::Corrupt`)". Chunks that cannot be read are quarantined, "never regenerated over", and `quick_check` runs at open (a setting) — [crates/game_persistence/AGENTS.md](crates/game_persistence/AGENTS.md)
- Luanti's `loadPlayer` clamps `hp` and `breath` only from above (`MYMIN(..., U16_MAX)`), with no lower bound and no position check in that function — [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp)
- Minecraft resets out-of-range `Motion` to 0 on load ([Entity format](https://minecraft.wiki/w/Entity_format)). Its bug tracker documents the cost of unvalidated stored floats:
  - A player whose spawn angle was infinite crashed every rejoin with "Entity has invalid rotation" ([MC-198414](https://bugs-legacy.mojang.com/browse/MC-198414)).
  - A NaN position from a teleport "corrupted the world save", and the player was kicked on every rejoin ([MC-147152](https://bugs.mojang.com/browse/MC-147152)).
  - A community mod (NaNFix) removes entities with NaN positions ([NaNFix](https://modrinth.com/mod/nanfix)).
  - Respawn data is "Removed when the player attempts to respawn with no valid bed or respawn anchor" ([Player.dat format](https://minecraft.wiki/w/Player.dat_format)).
- Veloren returns an error for an unparsable waypoint or body, but forces a respec when skills do not match ([conversions.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/conversions.rs))
- The project's plans:
  - Earlier notes say: "Validate on load: inside the world (`is_in_world`), not inside a solid block (push up / move to spawn); a saved position is server state, never client-supplied", and "never trust a stale position inside a block that was since filled: nudge up or fall back to spawn" ([save_design.md](research_notes/Persistence/save_design.md) §4.1; [codebase_map.md](research_notes/Persistence/codebase_map.md) S4c).
  - `step_player` freezes a player whose move touches an unloaded chunk, and "the world's border is a wall" ([player.rs](crates/game_sim/src/physics/player.rs)).

### Inferences
- **Decode layer** (`game_persistence`, pure and unit tested): `i64` → `u32`/`i32`/`u16` with `try_from`, where any failure is `DbError::Corrupt { table, detail }`. This is impossible while the `CHECK`s held at write, so a failure means a damaged or hand-edited file. Integers rule out NaN and infinity entirely, which is the Minecraft class above.
- **Policy layer** (`game_server`, at spawn), distinguishing three cases:
  1. **Corrupt identity:** refuse the login (disconnect with a reason, `error` log). Do not create a second player for the same subject.
  2. **Corrupt or invalid state:** the feet block is outside `is_in_world`, the box (`player_aabb`, height 7,373 units) crosses `WORLD_MAX_Y`, or a decode failed. Spawn at `SpawnPoint` with one `warn` naming the `PlayerId`, and let the next save overwrite the row. Losing a position is cheap (ADR 0006 accepts 60 s of loss), and keeping the player out of the game is not.
  3. **Valid but obstructed:** the box intersects solid blocks once the chunk is loaded. Nudge up within a small bounded search, else spawn. This needs the chunk loaded, so it belongs to the load flow; the player stays frozen in an unloaded chunk by `step_player` meanwhile.
- **Clamp vs reset:** clamping an out-of-world `x` to the border would place the player at an arbitrary, possibly enclosed spot, and hides corruption. Resetting to spawn is predictable and logged. Clamping is acceptable only for cosmetic values with no safety meaning (none in S4c; `yaw` is already the full `u16` range).
- **Unknown ability bits** do not arise with the recommended schema (no ability column). With a future `player_grant` table, an unknown grant name should be kept, ignored and logged, never deleted: it may belong to a pack that is temporarily missing, mirroring `block_names` placeholders (ADR 0009).

### Gaps
- No primary source found for exactly how vanilla Minecraft relocates a player whose saved position is inside blocks or outside the world border on login (decompiled code is not an official public source). The bug reports above show the NaN failure modes only.
- Luanti's position handling on load beyond `database-sqlite3.cpp` (e.g. in `PlayerSAO`) was not read.

## 5. Forward compatibility: items (I2) and accounts

### Takeaway
Make `player(id)` the single FK target for everything owned by a person: item containers, grants, quotas. Keep it append-only and never reuse ids, so `item_events` history stays attributable after any change. Accounts slot in as a new `player_login.provider` value mapping to existing `PlayerId`s, without touching `player`.

### Cited Findings
- INV-23 to INV-27: one item system journaling `ItemOp`s; a chunk edit that moves items in the same transaction as the item op; `ItemId`s never reused (hi/lo); no item data in chunk or mod blobs; no item op on a despawning or disconnecting entity — [docs/INVARIANTS.md](docs/INVARIANTS.md). INV-20 requires "keying the per-player quotas that are per connection today on `PlayerId`" before X1 — [docs/INVARIANTS.md](docs/INVARIANTS.md)
- ADR 0024 schema sketch: `item(item_id, type_name, quantity, owner_kind, owner_id, slot, data_json)`, `item_events(…)`, `id_blocks(next_hi)`; "Player position and other non-item state keep ADR 0006's write-behind" — [docs/adr/0024-inventory-persistence-ordered-journal.md](docs/adr/0024-inventory-persistence-ordered-journal.md). The item notes' sketch instead has `containers(container_id, kind, owner_char INTEGER NULL REFERENCES characters(character_id), …)`, `items(… container_id REFERENCES containers …)` and `ops(… actor_char …)` — [research_notes/Item system/inventory_persistence.md](research_notes/Item%20system/inventory_persistence.md)
- Veloren uses one `entity` id table as the FK parent of `character`, `body`, `stats` and `item` ([V16](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V16__item_persistence.sql)). It sets `PRAGMA defer_foreign_keys = ON` while moving items, because one upsert can violate the container FK before another restores it ([character/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/mod.rs), via [inventory_persistence.md](research_notes/Item%20system/inventory_persistence.md)). Luanti cascades inventory rows on player delete (`ON DELETE CASCADE`) — [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp)
- A foreign key needs a named-column parent (PK or UNIQUE) and an index on the child column. `RESTRICT` forbids deleting a referenced parent — [Foreign keys](https://www.sqlite.org/foreignkeys.html)

### Inferences
- **I2 owner column:** ADR 0024's polymorphic `owner_kind, owner_id` cannot carry a foreign key. Prefer the item notes' `containers.owner_player INTEGER NULL REFERENCES player(id) ON DELETE RESTRICT`, with an index on it. The FK then guarantees that no container points at a nonexistent player, and `RESTRICT` (not Luanti's `CASCADE`) ensures items are never destroyed outside the journal by a player deletion (INV-23). This is a decision for I2, but S4c's `player(id)` should be designed for it: named PK column (a rowid alias works as an FK parent because it is the named column `id`), never deleted, never reused.
- **`ops.actor` and `item_events`** should reference `player(id)` too, or at least store the `PlayerId` integer. Never-reuse keeps the audit unambiguous even if an FK is omitted on the append-only ledger.
- **Accounts later:** add provider `'account'` (already in the `CHECK` list, so no rebuild is needed if kept) with `subject` = the account id from the connect-token user data (ADR 0003). The first account login of a person who played locally can link to the same `PlayerId` with one extra `player_login` row. Several characters per account would be a new `character` layer later, not a change to `player`. Display names are out of scope until accounts (codebase_map §3).
- **Quota (INV-20):** a per-`PlayerId` modified-chunk counter belongs in a small table keyed by `player` (or a column on `player_state`). It is written with the tick's journal if it must survive crashes exactly, or with the write-behind save if approximate is fine. Not needed for S4c's schema.
- **Same-transaction option:** since `player_state` saves go through the same single writer, a save can ride in the tick's `CommitTick` transaction (a `players` list in `TickBatch`), giving the same consistent prefix as chunks and items after I2. Whether to batch saves there or as a separate request per interval is a flow decision. The schema supports both.

### Gaps
- Whether I2 keeps ADR 0024's `owner_kind/owner_id` or switches to the item notes' container FK is undecided in the repository. ADR 0024 says "Exact DDL with the first migration".
- How a local single-player profile id migrates to an account (merge versus link) is an account-design question; no sources were sought.
