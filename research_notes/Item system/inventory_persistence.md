# Inventory storage, persistence and anti-duplication for an authoritative-server voxel MMO (Rust, Bevy 0.20, lightyear 0.31, SQLite via sqlx)

Research date: 2026-12-08. Scope: item and inventory schema, dupe root causes and mitigations, SQLite specifics and the tick
bridge, the inventory network protocol, the item lifecycle, and a recommended architecture for voxel-mmo. Project context
read first: `docs/INVARIANTS.md` (INV-01, 02, 08, 09, 10, 16, 22), `docs/adr/0006-persistence.md` (SQLite amendment of
2026-12-08), `.agents/skills/persistence-change/SKILL.md`, `crates/game_persistence/AGENTS.md`,
`research_notes/Block system/block_entities.md` (Q4, Q5), `reports/Block system.md`, ADR 0002 (30 Hz tick), ADR 0003
(channel map), ADR 0018 (integrated server). Downloaded primary sources (Veloren, Valence, Minestom, TrinityCore, Minecraft
wiki sources) were read in full where cited. Tags: [primary] = source code or official docs, [wiki] = community wiki,
[secondary] = blog or news, [inference] = my reasoning, not a sourced fact.

---

## Q1. Schema designs for inventories in MMOs (instances vs slots, stacks, containers, ownership chains)

### Takeaway
The open-source servers studied converge on **one row per stack with a unique id** (`item_instance.guid` + `count` in
AzerothCore/TrinityCore, `item.item_id` + `stack_size` in Veloren), plus a **location** made of a parent container and a
slot. Containers are either a separate table (AzerothCore `character_inventory(bag, slot)`) or themselves item rows
(Veloren "pseudo-containers"). Luanti is the counter-example: slot rows holding a serialized item string, with no item
identity, rewritten wholesale on every save. Unique ids per stack are what makes audit, dupe tracing and atomic moves
possible; Luanti-style "slots with strings" cannot trace anything.

### Cited Findings
**AzerothCore / TrinityCore (WoW 3.3.5 emulators)**
- `item_instance`: `guid` INT UNSIGNED PK, "unique for each item instance"; `itemEntry` (template); `owner_guid`; `creatorGuid`;
  `giftCreatorGuid`; `count` "Current number of item copies in the stack"; `duration`; `charges`; `flags` (soulbound,
  wrapped, refundable…); `enchantments` TEXT; `randomPropertyId`; `durability` SMALLINT; `playedTime`; `text`. Stacks are
  one row with a `count`, not one row per unit. — [AzerothCore wiki: item_instance](https://www.azerothcore.org/wiki/item_instance) [wiki, maintained by the project]
- `character_inventory`: `guid` (character), `bag`, `slot`, `item` (PK, the item guid). "If it isn't 0, then it is the bag's
  item GUID"; if `bag` is 0, slot 0–130 maps to fixed locations (equipment, bag slots, backpack, bank, bank bags, keyring,
  currencies). So a bag is itself an item, and the location chain is character → bag item → slot. — [AzerothCore wiki: character_inventory](https://www.azerothcore.org/wiki/character_inventory)
- TrinityCore keeps a per-item in-memory update state `ITEM_UNCHANGED = 0, ITEM_CHANGED = 1, ITEM_NEW = 2, ITEM_REMOVED = 3`;
  `Item::SaveToDB` switches on it (REPLACE for new, UPDATE for changed, DELETE for removed). I.e. memory is authoritative and
  the DB is a dirty-tracked mirror. — [TrinityCore Item.h](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/game/Entities/Item/Item.h), [Item.cpp](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/game/Entities/Item/Item.cpp) [primary]
- TrinityCore periodic save: `PlayerSaveInterval` "Time (in milliseconds) for player save interval. Default: 90000 - (90 seconds)". — [worldserver.conf.dist](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/worldserver/worldserver.conf.dist) [primary]

**Veloren (Rust, SQLite via rusqlite)**
- Item model: `item_id: i64`, `parent_container_item_id: i64`, `item_definition_id: String`, `stack_size: i64` ("`u32::MAX`
  must fit inside this type"), `position: String`, `properties: String` (JSON). — [models.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/models.rs) [primary]
- Every character owns **pseudo-container items** (character root, inventory, loadout, overflow, recipe book); real items
  point at them through `parent_container_item_id`, and nested containers (bags) are items whose children point at them.
  Deleting a character deletes "all items, recursively walking all containers starting from the 'character'
  pseudo-container that is the root for all items owned by a character". — [character/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/mod.rs) [primary]
- Ids: `get_new_entity_ids` reads `sqlite_sequence` "to avoid reusing entity IDs for deleted entities", then inserts the
  reserved range into an `entity` table; the doc comment warns "This relies heavily on serializability to work correctly".
  — [character/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/mod.rs) [primary]
- Item instance data: `DatabaseItemProperties { durability: Option<NonZeroU32> }` serialized as JSON into `properties`;
  "Renaming or removing old fields will require a migration". — [json_models.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/json_models.rs) [primary]
- Save = **snapshot diff**: `update()` computes upserts for the whole inventory, `DELETE … WHERE parent_container_item_id IN
  rarray(?1) AND item_id NOT IN rarray(?2)`, then `REPLACE INTO item …`; it sets `PRAGMA defer_foreign_keys = ON` because
  "When moving inventory items around, foreign key constraints on `parent_container_item_id` can be temporarily violated by
  one upsert, but restored by another upsert". — [character/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/mod.rs) [primary]

**Luanti (`players.sqlite`)**
- Tables: `player(name PK, pitch, yaw, posX/Y/Z, hp, breath, …)`, `player_inventories(player, inv_id, inv_width, inv_name,
  inv_size, PK(player, inv_id))`, `player_inventory_items(player, inv_id, slot_id, item TEXT, PK(player, inv_id, slot_id))`.
  The item is a serialized string; there is no item id. — [database-sqlite3.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary]
- `savePlayer` deletes all inventory rows of the player and re-inserts them, between `BEGIN;` and `COMMIT;` (one
  transaction per player save); `PRAGMA synchronous` comes from the `sqlite_synchronous` setting; `PRAGMA foreign_keys = ON`.
  — [same](https://raw.githubusercontent.com/luanti-org/luanti/master/src/database/database-sqlite3.cpp) [primary]

**EVE Online**
- Community sources describe the `invItems` table with `itemID, typeID, ownerID, locationID, flagID, quantity`: each item
  has a parent location, an owner and a flag (its position within the location); itemID is unique per item while typeID is
  shared. I found **no official CCP schema** (only forum posts and the Static Data Export listing). — [EVE University: Static Data Export](https://wiki.eveuniversity.org/Static_Data_Export) [wiki]; [EVE API dev blog (type id widened to 32 bit, flagID to 16 bit)](https://www.eveonline.com/article/the-api-dev-blog-trilogy-volume-two-the-types-they-are-a-changing-tyrannis-1.2) [primary, old]

**OpenMU (open-source MU Online server, C#)**
- The original MU server stored items in binary fields whose "serial numbers" were "not automatically indexed or checked for
  uniqueness by the database". OpenMU's fix: "saving items in an own table, where each item has its own row which is
  identifiable by a GUID as primary key". — [MUnique: On item duplication exploits](https://munique.net/item-duplication-exploits/) [primary, project blog, 2018]

**Project context**
- ADR 0006: item type stored **by name** (`core:stone`), unique `ItemId`, items not in chunk blobs, ground items are SQL rows.
  `research_notes/Block system/block_entities.md` Q4 leaves "stack rows vs unique `ItemId` per stack" to the items ADR.
  — `docs/adr/0006-persistence.md`, `research_notes/Block system/block_entities.md` [project]

### Inferences
- [inference] Use **stack rows with a unique `ItemId`** (AzerothCore/Veloren model), not per-unit rows (row explosion for
  64-stacks of dirt) and not id-less slot strings (Luanti, untraceable). Splitting a stack creates a new `ItemId`;
  merging destroys one (ledger rows record both).
- [inference] Model **containers as their own table** with a `kind` (player main, hotbar, equipment, block container,
  ground, bank, mail, escrow), not as items. AzerothCore and Veloren make bags items because WoW/Veloren bags are equippable
  items; we can add "container item" later as `containers.holder_item_id`. A uniform `(container_id, slot)` location makes
  every move the same SQL shape: one `UPDATE items SET container_id, slot`.
- [inference] Hotbar is just slots of the player's main container (Minecraft's hotbar is slots 36–44 of the player
  window per the protocol page), not a separate copy: no item is ever in two places.
- [inference] Bank, mail and auction are containers with other ownership rules: mail = container owned by recipient,
  auction = escrow container owned by the server; moving into them is the same move op plus a currency op.

### Gaps
- No official EVE, Albion or OSRS schema was found. Albion's CTO talk (Quo Vadis 2016) says the world uses Cassandra
  plus SQL and that server handoff goes through the database, but nothing on item tables. — [SlideShare: Albion Online software architecture](https://es.slideshare.net/davidsalz54/albion-online-software-architecture-of-an-mmo-talk-at-quo-vadis-2016-berlin) [secondary, slides not read in full]
- RuneScape private servers, Pumpkin and Minestom persistence were not examined (Minestom has no built-in persistence by
  design; not verified).

---

## Q2. Duplication exploits: root causes and mitigations

### Takeaway
Nearly every documented dupe is one of five root causes: (1) **two durable stores saved at different times** (chunk vs
player, two players saved separately, crash rollback to per-player snapshots); (2) **acting on an entity that is already
leaving** (dead, despawning, disconnecting); (3) **the same identity loaded twice** (same player twice, inventory views
surviving disconnect); (4) **trusting client-computed results or client-supplied item data**; (5) **non-atomic multi-step
UI operations** (anvil, crafting, trade/restock). Mitigations that address the causes, not symptoms: one atomic write per
ownership change with all owners in it, one session per identity with load blocked until the previous save commits,
server-computed results from closed-enum intents, unique item ids plus an append-only ledger to detect and trace.

### Cited Findings
**Minecraft (wiki "Outdated methods" page; root-cause grouping is the fetcher's and mine)**
- "Alt + F4 Method" (patched 1.15): items dropped before save-and-quit are duplicated on reload; "Chunk memory overflow"
  (patched 1.15): an overloaded chunk is frozen, "changes on this chunk will not be saved"; "Dropped Items" (patched 1.13):
  relogging at the instant items drop duplicates them; "Dirt Chest": quitting during a timed block break duplicates or
  deletes items. → save-timing between two stores. — [Minecraft Wiki: Outdated methods](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods) [wiki]
- Same page: "Deadly Method" (mob killed while crossing a portal is "alive on one end of the portal" and dead on the other),
  dolphins and leads through portals, falling block entering an end portal on the landing tick, zombie→drowned conversion
  during death keeping "a duplicate of the item", baby piglin killed during pickup. → entity in transition acted upon twice.
- Same page: "Same Player Twice" (two clients logged in as one player, "patched in virtually every server"); "Donkey
  Inventory Oversight": the inventory view persists after the rider disconnects, so the inventory is loaded twice. → identity
  loaded twice.
- Same page: Bundle (items taken from bundles during crafting kept in the result), Crafting Dupe, anvil "Take Half" leaving
  the original stack, "Completing trades for free" (a restock while the trade screen is open finishes the trade without
  consuming emeralds), Bedrock "Piston Chest" ("the contents are backed up a split second before it is moved"). →
  non-atomic UI or move operations.
- MC-267145 (open, confirmed, 1.20.2–1.21.2-pre2): on closing a container the client "immediately assumes the close to have
  completed" and discards a player-inventory update that arrives before the server processes the close; the reporter
  proposes adding the container state id to the serverbound Close Container packet. → client view desync (an item "vanishes"
  client side). — [Mojira MC-267145](https://mojira.dev/MC-267145) [primary bug tracker mirror]

**PocketMine-MP (Bedrock server) advisory, 2026-04-04, fixed in 5.39.2**
- "When an entity dies, the entity is flagged for despawn, but remains in the `World`'s entity table … The same is true of a
  player when quitting the server. When a network packet arrives from a client to attack an entity, the handler fetches the
  entity … without any checks if the entity is already marked for despawning … the death handler for the entity might be run
  multiple times, causing loot and XP to be dropped multiple times." Repro: player A starts disconnecting, player B kills A
  in that window, B picks up the drops, A logs back in with the original items. Fix: checks for flagged-for-despawn entities
  in several places; "a cleaner fix would be to have `World`'s various entity accessing methods exclude flagged-for-despawn
  entities". — [GHSA-f9jp-856v-8642](https://github.com/pmmp/PocketMine-MP/security/advisories/GHSA-f9jp-856v-8642) [primary]

**RuneScape**
- OSRS "Server crash glitch" (26–27 Nov 2019): after a crash players revert to their save from "15 minutes ago, or their last
  logout"; a player traded coins to another account, logged out the giver, and forced a crash: the giver reverted (coins
  back) while the receiver kept them. → per-player snapshots saved at different times. — [OSRS Wiki: Server crash glitch](https://oldschool.runescape.wiki/w/Server_crash_glitch) [wiki]
- OSRS potion storage glitch (1 Oct 2024): potions duplicated via potion storage + chugging barrel; Jagex took worlds down,
  rolled back to 9:45 GMT and patched. — [OSRS Wiki: Glitch](https://oldschool.runescape.wiki/w/Glitch) [wiki]
- RuneScape Classic "Great Party Hat Dupe" (Nov 2003): a third-party client entered the numeric id of a non-stackable item
  in a trade; "the creator's trade screen showed a quantity of 0, while the receiver's showed 1"; the bug "actually allowed
  spawning of arbitrary tradable non-stackable items"; Jagex "could not trace the spawned items" and did not roll back. →
  trusting client-supplied item data, no traceable ids. — [RSC Wiki: Great Party Hat Dupe](https://classic.runescape.wiki/w/Great_Party_Hat_Dupe) [wiki]

**MU Online (OpenMU analysis)**
- "every item duplication trick which I know depends on the timing of saving (item) data"; forced server changes let the
  stale session overwrite newer data "because the server saves the account data after a connection closes"; an account
  could be logged in twice; NPC functions worked without the NPC dialog open. Fixes: item table with GUID PK, "One account
  can only be connected to one server at the same time", player state machine, planned per-item history log. — [MUnique](https://munique.net/item-duplication-exploits/) [primary, project blog]

**New World (2021)**
- Amazon disabled all wealth transfers (trade, trading post, currency sending, guild treasury) during gold/item dupes in
  Nov 2021; coverage attributes the dupes to lag/connection abuse, without an official mechanism. — [NME](https://www.nme.com/news/new-world-disables-all-forms-of-wealth-transfers-to-combat-gold-exploit-3085160), [Kotaku](https://kotaku.com/amazons-new-world-pauses-economy-again-to-stop-cheaters-1848057910) [secondary; Amazon forum posts not retrieved]

**Trades done right (TrinityCore)**
- After a trade, TrinityCore saves **both** players' inventory and gold in one DB transaction: `CharacterDatabaseTransaction
  trans = CharacterDatabase.BeginTransaction(); _player->SaveInventoryAndGoldToDB(trans); trader->SaveInventoryAndGoldToDB(trans);
  CharacterDatabase.CommitTransaction(trans);`, with the comment "desynchronized with the other saves here". `CommitTransaction`
  "Enqueues a collection of one-way SQL operations" (asynchronous). The trade status `COMPLETE` is sent right after
  enqueueing, not after the commit. — [TradeHandler.cpp](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/game/Handlers/TradeHandler.cpp), [DatabaseWorkerPool.h](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/database/Database/DatabaseWorkerPool.h) [primary]

**Identity loaded twice, done right (Veloren)**
- `CharacterUpdater::has_pending_database_action(character_id)` exists so a character with a pending save/delete is not
  reloaded; logouts are queued as `add_pending_logout_update` and persisted in the next batch; on a batch transaction
  failure Veloren sets `disconnect_all_clients_requested` ("Error during character batch update, disconnecting all
  clients") and skips further persistence until all clients are disconnected. — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs) [primary]

**Idempotency and ledgers**
- Stripe: the client sends a unique key per operation; on retry "the server simply replies with a cached result of the
  successful operation", and "if the previous operation was successfully rolled back by way of an ACID database, it'll be
  safe to retry it wholesale". — [Stripe: Designing robust and predictable APIs with idempotency](https://stripe.com/blog/idempotency) [primary]
- Ledger practice (secondary sources, consistent): entries are immutable, corrections are new reversal entries, idempotency
  is enforced by a unique index, balances are derived from the log or cached with periodic snapshots. — [Modern Treasury: How to scale a ledger](https://www.moderntreasury.com/journal/how-to-scale-a-ledger-part-v), [dev.to: payment ledger](https://dev.to/gabrielanhaia/design-a-payment-ledger-idempotent-audit-compliant-reconciles-to-the-cent-59p7) [secondary]

### Inferences
- [inference] Root cause (1) is the one our architecture must make **impossible by construction**: every durable effect of
  an item operation (both owners, ground items, the chunk edit that grants or consumes the item, the ledger row) must land in
  the same SQLite transaction, and transactions must be applied in the server's order. TrinityCore applies that to trades
  only; the OSRS crash glitch is exactly what happens without it.
- [inference] Root cause (2) maps directly onto Bevy: `commands.entity(e).despawn()` is deferred to the next sync point, so
  a later system in the same tick can still query the entity, as in PocketMine. Use an explicit `Leaving`/`Dead` marker
  component inserted immediately (or a state field), and every item-producing system filters `Without<Leaving>`.
- [inference] Root cause (3): one session per character; a second login kicks the first and **waits for its final save to
  commit** before loading (Veloren's `has_pending_database_action`).
- [inference] Root cause (4): never accept a client's resulting slots, carried item or item data (Valence and Minecraft
  accept a "client opinion" and validate it; see Q4). Intents carry slot references and counts only.
- [inference] Root cause (5): each UI operation is a single server-side atomic op; no server-side "carried item" or
  half-finished trade state that persists across ticks without an explicit state machine.
- [inference] Detection: unique ids + append-only `item_events` with signed quantity deltas give a cheap conservation check
  per item type: `SUM(delta) over item_events == SUM(quantity) over live items`. The RSC party hat case shows why: without
  traceable ids Jagex could only ban by "suspicious amounts". OpenMU's "reproducible ids for generated items" idea is not
  needed if every creation row records its origin (loot table, craft, admin).

### Gaps
- No official Jagex or Amazon post-mortem with a technical root cause was found; EVE dupe history is only player forum
  claims. Mojira was not mined systematically (search found few dupe tickets with clear root causes).

---

## Q3. SQLite specifics: transactions, WAL, durability, single writer, sqlx, keeping it off the tick

### Takeaway
SQLite gives one writer at a time; in WAL mode readers never block the writer. A deferred transaction that reads then writes
can fail with `SQLITE_BUSY` without the busy handler being invoked, so write transactions use `BEGIN IMMEDIATE` or, better,
a **single writer connection** owned by one task (measured ~20× better under contention than a shared pool). In WAL,
`synchronous=FULL` is fully durable; `NORMAL` cannot corrupt but "might roll back" recent commits after power loss or OS
crash (not after an application crash), and is reported 2× to ~90× cheaper per commit. sqlx is now **0.9.1** (2026-11-18),
supports `begin_with("BEGIN IMMEDIATE")`, WAL/synchronous/busy_timeout options, and `#[sqlx::test]` with SQLite files.

### Cited Findings
**Transactions and locking**
- DEFERRED: "the transaction does not actually start until the database is first accessed". IMMEDIATE: "start a new write
  immediately, without waiting for a write statement"; it "might fail with SQLITE_BUSY if another write transaction is
  already active". "EXCLUSIVE and IMMEDIATE are the same in WAL mode." Upgrading a read transaction: if another connection
  has modified the database, "upgrading to a write transaction is not possible and the write statement will fail with
  SQLITE_BUSY". — [SQLite: Transaction](https://sqlite.org/lang_transaction.html) [primary]
- Busy handler: "If SQLite determines that invoking the busy handler could result in a deadlock, it will go ahead and return
  SQLITE_BUSY to the application instead of invoking the busy handler." — [sqlite3_busy_handler](https://sqlite.org/c3ref/busy_handler.html) [primary]

**WAL**
- "readers do not block writers and a writer does not block readers"; one writer at a time. With `synchronous=FULL` the WAL
  is synced on every commit; with `NORMAL` only checkpoints sync. Checkpoint runs at ~1000 pages by default. **Checkpoint
  starvation**: if a read transaction is always open, no checkpoint completes and "the WAL grows without bound". WAL "does
  not work over a network filesystem". — [SQLite: WAL](https://sqlite.org/wal.html) [primary]
- `PRAGMA synchronous`: "FULL is atomic, consistent, isolated, and durable (ACID) in WAL mode"; "WAL mode is safe from
  corruption with synchronous=NORMAL"; "A transaction committed in WAL mode with synchronous=NORMAL might roll back following
  a power loss or system crash." `PRAGMA foreign_keys`: default OFF, per connection, "a no-op within a transaction".
  `wal_autocheckpoint` default 1000. — [SQLite: PRAGMA](https://sqlite.org/pragma.html) [primary]
- WAL file format: "Transactions commit when a frame is written that contains a commit marker"; a frame is valid only if
  salts and the checksum "computed consecutively" match; "After a crash, the wal-index is reconstructed from the original WAL
  file." The doc does not literally state that recovery yields a prefix of commits. — [SQLite file format §4](https://sqlite.org/fileformat2.html) [primary]

**Commit cost (no rigorous benchmark exists; all single-machine)**
- 1.79 ms/commit FULL vs 0.02 ms NORMAL on ext4, unreviewed micro-benchmark. — [openclaw issue #159020](https://github.com/openclaw/openclaw/issues/159020) [secondary]
- ~442 inserts/s WAL+FULL vs ~33,135 WAL+NORMAL (autocommit inserts). — [Travis Horn](https://travishorn.com/a-hands-on-exploration-of-sqlite-for-production/) [secondary, via search snippet]
- Academic warning: changing FULL→NORMAL improved one benchmark by 54% (6× on F2FS in WAL); SQLite benchmarks are easy to
  skew. — [Purohith et al., APSys 2017](https://www.cs.utexas.edu/~vijay/papers/apsys17-sqlite.pdf) [primary paper, via snippet]

**Single writer pattern**
- Evan Schwartz (17–18 Feb 2026): awaiting inside a write transaction holds SQLite's lock, and "All other writers must wait";
  `BEGIN IMMEDIATE` "will also cause this problem". Benchmark: single pool of 50 connections 1.93 s, 2,586 rows/s, P99 182 s;
  **single writer connection** 83 ms, 60,061 rows/s, P99 82 ms ("~20x faster"); a Mutex-wrapped writer 95 ms. Recommended:
  one writer connection (`max_connections(1)`) plus a read-only pool. The author retracted the claim that this is specific to
  sqlx. — [PSA: Your SQLite Connection Pool Might Be Ruining Your Write Performance](https://emschwartz.me/psa-write-transactions-are-a-footgun-with-sqlx-and-sqlite/) [secondary, with measurements]
- Veloren: one rusqlite connection on a background thread; `foreign_keys ON`, `journal_mode WAL`, `busy_timeout 250`; the
  persistence system runs `every(Duration::from_secs(10))` and all character updates of a batch go in **one** transaction
  with `DropBehavior::Rollback`. — [persistence/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/mod.rs), [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs), [server lib.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/lib.rs) [primary]

**sqlx (verified on crates.io and docs.rs)**
- Latest stable **0.9.1**, published 2026-11-18 (0.9.0: 2026-05-21; 0.8.6: 2025-05-19); MSRV `rust_version` 1.94.0. The
  workspace `Cargo.toml` comment still says `sqlx = "0.8"` "VERIFY". — [crates.io API: sqlx](https://crates.io/api/v1/crates/sqlx) [primary]
- 0.9.1 features: `sqlite` = `sqlite-bundled` + `sqlite-deserialize` + `sqlite-load-extension` + `sqlite-unlock-notify`;
  `sqlite-bundled` compiles SQLite (via `sqlx-sqlite/bundled`); `sqlite-unbundled` links the system library; `default` =
  `any, macros, migrate, json`. — [crates.io API: sqlx 0.9.1](https://crates.io/api/v1/crates/sqlx/0.9.1) [primary]
- `SqliteConnectOptions`: `journal_mode` ("SQLx does not set a journal mode by default"), `synchronous` (default FULL),
  `busy_timeout` ("The default busy timeout is 5 seconds"), `foreign_keys` (enabled by default by SQLx), `locking_mode`,
  `pragma`, `create_if_missing` (off by default), `statement_cache_capacity` (100), `optimize_on_close`. — [docs.rs SqliteConnectOptions](https://docs.rs/sqlx/latest/sqlx/sqlite/struct.SqliteConnectOptions.html) [primary]
- `Pool::begin_with(statement)`: "Retrieves a connection and immediately begins a new transaction using `statement`". —
  [docs.rs Pool](https://docs.rs/sqlx/latest/sqlx/struct.Pool.html) [primary]. Third-party crates use it as
  `begin_with("BEGIN IMMEDIATE")` for SQLite. — [zeph-db transaction.rs](https://docs.rs/crate/zeph-db/0.21.4/source/src/transaction.rs) [secondary]
- `#[sqlx::test]` supports SQLite with a file per test, "SQLite defaults to `target/sqlx/test-dbs/<path>.sqlite`",
  migrations applied automatically from `migrations/`, fixtures supported, `DATABASE_URL` not required for SQLite; needs the
  `migrate` feature. — [docs.rs sqlx::test](https://docs.rs/sqlx/latest/sqlx/attr.test.html) [primary]

**Schema helpers**
- AUTOINCREMENT: ids "guaranteed to have ROWIDs that have never been used before by the same table" and "monotonically
  increasing"; without it "ROWIDs from previously deleted rows might be reused"; it "imposes extra CPU, memory, disk space,
  and disk I/O overhead"; at the max, inserts fail with `SQLITE_FULL`. — [SQLite: AUTOINCREMENT](https://sqlite.org/autoinc.html) [primary]
- STRICT tables (SQLite ≥ 3.37.0, 2021-11-27): every column typed (INT, INTEGER, REAL, TEXT, BLOB, ANY), lossless type
  check or `SQLITE_CONSTRAINT_DATATYPE`; CHECK constraints work the same. — [SQLite: STRICT tables](https://sqlite.org/stricttables.html) [primary]

**Project**
- ADR 0006 amendment: single write connection or `BEGIN IMMEDIATE`, WAL, explicit `busy_timeout`, `foreign_keys`, the
  `synchronous` level "to choose knowingly", nothing blocking in the tick, persistence task reached by channel;
  `crossbeam-channel = "0.5"` is already a workspace dependency, `tokio`/`flume`/`sqlx` are commented out. — `docs/adr/0006-persistence.md`, `Cargo.toml` [project]

### Inferences
- [inference] **One writer connection, owned by one persistence thread**, executing `BEGIN IMMEDIATE` batches; a separate
  small read pool for loads (character login, chunk loads). With a single writer, `SQLITE_BUSY` only comes from outside
  processes (a DB browser, a backup); keep sqlx's 5 s busy timeout on the writer since it never runs in the tick.
- [inference] **Group commit per tick**: at 30 Hz (ADR 0002) one transaction per tick is ≤ 30 commits/s, two orders of
  magnitude under even the FULL figures above, so the writer is not a throughput problem for a small server; the cost is
  latency (one fsync per batch under FULL).
- [inference] `synchronous`: with the "ordered journal" design below the DB is always a consistent prefix of server history,
  so losing the last commits on **power loss** rolls the whole world back consistently (no dupe), exactly like losing
  in-memory state. That makes `NORMAL` acceptable as the default, with `FULL` a validated config option (INV-22) for
  dedicated servers that announce trades as durable. This relies on WAL recovery restoring a prefix of commits, which the
  frame-checksum design implies but the docs do not state literally: **verify with a power-cut test** before relying on it.
- [inference] Keep read transactions short (chunk streaming reads, backups): a reader that never ends starves checkpoints.
  Online backup: `VACUUM INTO` or the backup API from the read side (not verified here).
- [inference] Use STRICT tables and `CHECK (quantity > 0)`, `UNIQUE (container_id, slot)`, FKs: the DB becomes a second
  validator. Prefer an application-side hi/lo id allocator (below) over AUTOINCREMENT, because the server must know the id
  before the commit; the allocator row gives the same "never reused" guarantee.
- [inference] sqlx vs rusqlite: a single synchronous writer thread is exactly Veloren's rusqlite design and needs no async
  runtime; sqlx keeps the tooling ADR 0006 wants (migrations, `query!` checked against the schema, `#[sqlx::test]`). Either
  works; with sqlx, run a `current_thread` tokio runtime inside the persistence thread. Update the workspace pin to 0.9.

### Gaps
- No rigorous, reproducible SQLite commit-latency benchmark on Windows/NTFS (`FlushFileBuffers`) was found; measure on the
  dev machine (Windows 11) and a Linux host.
- Whether sqlx 0.9's `Transaction` Drop issues a rollback synchronously or deferred for SQLite, and its worker-thread model
  per connection, were not verified.
- WAL recovery "prefix of commits" property: inferred, not documented verbatim.

---

## Q4. Network protocol for inventories

### Takeaway
Minecraft's protocol is the reference shape (window id, server-managed state id, full resync on mismatch), but it sends the
client's **predicted result** ("changed slots in the client's opinion" + carried item) and Valence applies those client
slots after a conservation check. Minestom instead converts raw clicks into a closed `Click` union and lets the server
compute the result. For us: closed-enum intents with no resulting state (INV-01), a per-slot expectation (the `ItemId` the
client saw), server-computed deltas, full resync on any mismatch, no server-side "carried item".

### Cited Findings
- Click Container (serverbound): Window ID ("The server ignores any packets targeting a Window ID other than the current one,
  including ignoring 0 when any other window is open"), State ID ("The last received State ID"), Slot, Button, Mode, "Array
  of changed slots" (max 128) of Hashed Slot "New data for this slot, in the client's opinion", Carried item (Hashed Slot).
  "After performing the action, the server compares the results to the slot change information … For any slots that do not
  match, it sends Set Container Slot … If State ID does not match the last ID sent by the server, it will instead send a full
  Set Container Content to resynchronize the client." — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets) [wiki, de-facto protocol reference]
- Modes: 0 click (−999 outside = drop cursor), 1 shift-click, 2 number-key swap (40 = offhand), 3 middle (creative), 4 drop
  key (Q / Ctrl+Q), 5 drag ("painting": start packet, one packet per slot, end packet; out-of-order packets reset painting
  status), 6 double-click (pickup all). Right-click splits: "If the stack is an odd number, the half left in the slot will
  be the smaller". — [same](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Set Container Content: sent on open "and in response to state ID mismatches", carries all slots plus "Carried Item". Set
  Container Slot: one slot with state id; armor/offhand updates while another window is open "must be deferred by the server
  until the window's closure". — [same](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Valence (Rust/Bevy Minecraft server): `validate_click_slot_packet` checks window, slot ranges, counts, button per mode and
  "Check that items aren't being duplicated, i.e. conservation of mass" (`calculate_net_item_delta`), with TODOs "make sure
  NBT is the same" because "the client will add nbt data to an item if it's missing". On failure it resyncs the whole
  inventory; on success it **applies `pkt.slot_changes`** (the client's slots) to the server inventory; on state id mismatch
  it increments the state id and resyncs. — [valence_inventory validate.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_inventory/src/validate.rs), [lib.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_inventory/src/lib.rs) [primary]
- Minestom: `sealed interface Click` with records `Left(slot)`, `Right(slot)`, `LeftShift`, `RightShift`, `Double`,
  `LeftDrag(List<Integer> slots)`, `RightDrag`, `MiddleDrag`, `LeftDropCursor`, `RightDropCursor`, `DropSlot(slot, all)`,
  `HotbarSwap(hotbarSlot, slot)`, `OffhandSwap(slot)`; `ClickPreprocessor` turns raw packets into a `Click` and returns
  "nothing if the click takes place over multiple packets and this is not the final one (e.g. a drag)". — [Click.java](https://raw.githubusercontent.com/Minestom/Minestom/master/src/main/java/net/minestom/server/inventory/click/Click.java), [ClickPreprocessor.java](https://raw.githubusercontent.com/Minestom/Minestom/master/src/main/java/net/minestom/server/inventory/click/ClickPreprocessor.java) [primary]
- MC-267145: close-container race; proposed fix = state id in Close Container. — [Mojira](https://mojira.dev/MC-267145) [primary]
- Luanti checks inventory actions by distance without verifying an open menu; VS rolls back on permission failure
  (`SendInventoryRollback`). — `research_notes/Block system/block_entities.md` Q5 (sources cited there) [project notes]
- Project channel map: "Intentions client" is `OrderedReliable` client→server; `World` is server→client low priority (chunk
  streaming); a new channel or semantics needs an ADR (INV-06). — `docs/adr/0003-networking-stack.md` [project]

### Inferences
- [inference] Messages (postcard enums, variants appended at the end, `PROTOCOL_VERSION` + 1):
  - Client → server, on the intents channel: `InventoryAction { seq: u32, action: InvAction }` with
    `InvAction` = `Move { from: SlotRef, to: SlotRef, count: u16, expect: ItemId }` (covers pick-up/put-down, split, merge;
    the "carried" stack is client UI only), `Swap { a, b, expect_a, expect_b }`, `QuickMove { from, expect }`,
    `Distribute { from, expect, to: BoundedVec<SlotRef, MAX_DISTRIBUTE>, mode: Even | One }` (a whole drag in **one**
    message, unlike Minecraft's 3+ packets), `Drop { from, count, expect }`, `Close { session, last_rev }` (MC-267145).
    `SlotRef = { container: ContainerRef, slot: u16 }`, `ContainerRef = Own(OwnKind) | Session(SessionId)`: the client
    never names a raw `ContainerId`, so "is this container open for me" is checked by construction.
  - Server → client on a new `Ui` channel (ordered reliable, normal priority so inventory does not queue behind chunk
    streaming): `InventorySnapshot { container_ref, rev, slots }` on open/login/resync, `SlotsChanged { container_ref, rev,
    changes: BoundedVec<(u16, Option<ItemView>)> }`, `ActionResult { seq, outcome: Applied | Rejected(reason) }`,
    `ContainerOpened/Closed` (from block_entities notes). `ItemView = { item_id, type: runtime ItemTypeId, count,
    durability: Option<u16>, flags }`; type ids are runtime registry ids on the wire, names only in SQL (INV-16).
- [inference] Validation per action: session/`ContainerRef` valid and open; `slot` via `.get()`; `expect` equals the
  `ItemId` currently in `from` (else reject + resync those slots: this replaces Minecraft's container-wide state id and
  lets two players work on one chest without rejecting each other's unrelated clicks); `1 ≤ count ≤ quantity`; destination
  accepts the type (equipment rules, output-only slots); stack cap from the registry; `Distribute` list non-empty,
  no duplicates, bounded by container size; owner not `Leaving`/`Dead`; token bucket per session (e.g. 20 actions/s, burst
  40, tunable).
- [inference] Bandwidth: deltas only (`SlotsChanged`), snapshots only on open/resync; a typical action changes 1–2 slots
  (~20–40 bytes). No need for hashing (Minecraft's Hashed Slot exists because the client sends slot data back).
- [inference] Client prediction policy: **phase 1 none** (solo integrated server and LAN: ~1 tick of latency, invisible in a
  menu). Phase 2, if WAN latency demands it: the client keeps the confirmed state plus an overlay of pending actions keyed
  by `seq`, re-applies the overlay on every server delta, drops an entry on `ActionResult`, and shows rejected actions
  snapping back. The overlay is pure UI; nothing predicted is ever sent back as state.
- [inference] Sending `ItemId`s to clients leaks only a global creation counter (a rough economy rate). If that matters,
  send per-session slot versions instead; low priority.

### Gaps
- lightyear 0.31 channel priority behaviour for a new `Ui` channel versus `World` streaming was not measured.
- Exact Minecraft client prediction rules for drags and their desync bugs were not mined from Mojira.

---

## Q5. Item lifecycle: ground drops, pickup races, death drops, crafting, durability

### Takeaway
Ground items need: a short pickup delay, a deterministic winner when several players overlap, a despawn timer counted only
while loaded, and a marker so an item being picked up or despawned cannot be acted on again in the same tick. Death drops and
crafting are single atomic ops. Durability is the one high-frequency mutation: keep it in memory, persist it with the
periodic snapshot (Veloren stores it in a JSON properties column saved every 10 s), and turn only "tool broke" into a
journaled op.

### Cited Findings
- Minecraft item entities: pickup delay "10 ticks (half a second) … or 40 ticks (2 seconds) if thrown by a player";
  "Items despawn after 6000 game ticks (5 minutes) of being in a loaded, entity-ticking chunk … The 5-minute timer is paused
  when the chunk is unloaded"; stacks merge when close ("The item with the greater stack gets its item count increased while
  the smaller … is despawned"), merge attempts every 40 ticks; simultaneous overlap: "the player who joined first
  automatically gets the item. If the item is tossed by one of said players, the other player is prioritized"; NBT `Owner`:
  "only the player with this UUID can pick up the item"; `PickupDelay` 32767 = never. — [Minecraft Wiki: Item (entity)](https://minecraft.wiki/w/Item_(entity)) [wiki]
- PocketMine: death during disconnect duplicates drops (Q2). — [GHSA-f9jp-856v-8642](https://github.com/pmmp/PocketMine-MP/security/advisories/GHSA-f9jp-856v-8642) [primary]
- Minecraft dupes on death/conversion/portal transitions and on crafting/anvil (Q2). — [Minecraft Wiki: Outdated methods](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods) [wiki]
- Veloren durability: `DatabaseItemProperties { durability: Option<NonZeroU32> }` saved in `item.properties` by the 10 s
  batch snapshot; AzerothCore stores `durability` as a column of `item_instance`, saved by the 90 s player save. — [Veloren json_models.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/json_models.rs), [AzerothCore item_instance](https://www.azerothcore.org/wiki/item_instance), [TrinityCore conf](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/worldserver/worldserver.conf.dist) [primary/wiki]
- Project: ground items are SQL rows (ADR 0006); block break that grants an item while chunks are written behind is the
  "Alt+F4" dupe; fix = `chunk_edits` journal row in the same transaction. — `research_notes/Block system/block_entities.md` Q4 [project]

### Inferences
- [inference] Ground item = an item row in a `ground` container (one container per dropped stack, with position and
  `despawn_at_tick` counted in loaded ticks) and a replicated entity carrying `ItemId` (never `Entity` on the wire, INV-10).
  Pickup: a server system iterates overlaps in a deterministic order (by `ItemId`, then by player join order or distance),
  inserts a `Claimed` marker immediately, emits one `Pickup` op; despawn emits a `Despawn` op (ledger kind `despawn`) so
  conservation still balances. Merge of nearby ground stacks = merge op. Death drops get an owner-only window (Minecraft
  `Owner` idea) to limit kill-stealing grief; tunable.
- [inference] Death = one op moving every item of the dead player's containers to ground (or a corpse container) in the
  same transaction as the death state. Disconnect = insert `Leaving` at once; item-producing systems ignore `Leaving`;
  the final save is the last op of that character; login waits for it.
- [inference] Crafting = one op: consume inputs (by `ItemId` and count, re-checked), create outputs (new ids, origin =
  recipe), ledger rows. Smelting/furnace output follows the block-entity container rules (take-only slot).
- [inference] Durability: in-memory `Durability` component per item; dirty set flushed in the periodic snapshot (30–60 s,
  ADR 0006 write-behind) as plain `UPDATE items SET durability`, not ledger rows. Any op that moves or destroys the item writes
  its current durability in the same transaction. A crash loses at most the snapshot window of wear (in the player's
  favour, no item created). "Tool broke" (reached 0) and "repaired" are journaled ops because they destroy or create value.

### Gaps
- Mining-speed and durability rules for our tools are not designed yet (content data, items ADR).
- Corpse/grave container vs scattered ground items is a design decision for the user.

---

## Q6. Recommended architecture for voxel-mmo, invariants, ADRs, tests, staged plan

### Takeaway
Recommend **ECS-authoritative inventories with an ordered, write-ahead item journal to SQLite**: one server system validates
and applies every item operation in tick order, emits a typed `ItemOp` (with `ItemId`s already allocated) into one ordered
queue, and a single writer thread commits each tick's ops in one `BEGIN IMMEDIATE` transaction, with compare-and-set SQL
re-asserting every precondition and an append-only `item_events` ledger. Because all item-affecting durable state (both
owners, ground items, chunk edits that grant/consume items, death, crafting) goes through that one ordered stream, the
database is always a consistent prefix of server history: a crash rolls everyone back together, which removes the
"saved at different times" dupe class by construction. This is TrinityCore's trade rule ("save both owners in one
transaction") generalized to every item effect, and Veloren's single-writer batch design with per-op granularity instead
of 10 s snapshots.

### Cited Findings
- TrinityCore saves both traders' inventories in one transaction after the in-memory trade. — [TradeHandler.cpp](https://raw.githubusercontent.com/TrinityCore/TrinityCore/master/src/server/game/Handlers/TradeHandler.cpp) [primary]
- Veloren batches all character updates in one transaction on one connection and disconnects everyone on batch failure. — [character_updater.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character_updater.rs) [primary]
- Single writer connection measured ~20× better than a contended pool. — [Evan Schwartz](https://emschwartz.me/psa-write-transactions-are-a-footgun-with-sqlx-and-sqlite/) [secondary]
- OSRS crash glitch = separate per-player save times. — [OSRS Wiki](https://oldschool.runescape.wiki/w/Server_crash_glitch) [wiki]
- The current skill text says "The server's ECS state is updated **only after** the successful commit". — `.agents/skills/persistence-change/SKILL.md` §4 [project]

### Inferences (the recommendation)

#### A. Two options, one recommended
| | Option 1: commit-then-apply (current skill text) | Option 2: apply-then-journal, ordered single writer (recommended) |
|---|---|---|
| Who validates | Rust and again SQL (two copies of the rules) | Rust once; SQL re-asserts with compare-and-set as a safety net |
| Latency to the player | channel + commit + next tick (≥ 1–2 ticks per click) | zero in gameplay; durability lag ≤ 1 tick + fsync |
| Concurrency | needs "one in-flight op per container", pending states, retries | none: ops are applied sequentially in the tick |
| Crash | each committed op durable; uncommitted ones never visible | world rolls back to the last committed tick, consistently |
| Writer failure (disk full) | that op fails, player told | ECS ahead of DB: stop item ops, save-less disconnect of all (Veloren) |
| Scales to several processes | yes (with PostgreSQL row locks) | no, one process per world file, which ADR 0006 already accepts |

Option 2 keeps INV-08's substance (one transaction per transfer, audit row, unique ids, idempotency) but changes *where*
the checks run and drops "ECS only after commit"; it needs the ADR 0006 amendment and skill update listed below. Operations
that the player must see as durable (trade completion, later auction/mail) send their success message **after** the
commit ack ("durable ack"), which costs one tick for rare actions only. If the user prefers Option 1, the schema, ledger,
ids, protocol and tests below are unchanged; only the bridge differs.

#### B. Schema sketch (SQLite, STRICT, migration 1 of the items work)
```sql
CREATE TABLE id_allocator (name TEXT PRIMARY KEY, next_free INTEGER NOT NULL) STRICT;  -- hi/lo blocks: 'item','container','op'

CREATE TABLE containers (
  container_id INTEGER PRIMARY KEY,               -- ContainerId, never reused
  kind         TEXT    NOT NULL,                  -- 'player_main','equipment','block','ground','bank','mail','escrow'
  owner_char   INTEGER NULL REFERENCES characters(character_id),
  x INTEGER NULL, y INTEGER NULL, z INTEGER NULL, -- block containers and ground stacks
  capacity     INTEGER NOT NULL CHECK (capacity BETWEEN 1 AND 1024),
  despawn_tick INTEGER NULL                       -- ground only, counted in loaded ticks
) STRICT;

CREATE TABLE items (
  item_id      INTEGER PRIMARY KEY,               -- ItemId, never reused
  type_name    TEXT    NOT NULL,                  -- 'core:stone' (INV-16)
  quantity     INTEGER NOT NULL CHECK (quantity > 0),
  container_id INTEGER NOT NULL REFERENCES containers(container_id),
  slot         INTEGER NOT NULL CHECK (slot >= 0),
  durability   INTEGER NULL CHECK (durability >= 0),
  data         BLOB    NULL CHECK (data IS NULL OR length(data) <= 4096),  -- versioned instance data, never items
  origin_op    INTEGER NOT NULL,
  UNIQUE (container_id, slot)
) STRICT;

CREATE TABLE ops (                                  -- one row per applied op: idempotency and ordering
  op_id      INTEGER PRIMARY KEY,                   -- allocated by the server, monotonic
  tick       INTEGER NOT NULL,
  kind       TEXT    NOT NULL,
  actor_char INTEGER NULL,
  ext_key    BLOB    NULL UNIQUE                    -- idempotency key for externally retried ops (later: mail, purchases)
) STRICT;

CREATE TABLE item_events (                          -- append-only ledger, never UPDATE/DELETE
  event_id  INTEGER PRIMARY KEY,
  op_id     INTEGER NOT NULL REFERENCES ops(op_id),
  item_id   INTEGER NOT NULL,
  type_name TEXT    NOT NULL,
  delta     INTEGER NOT NULL,                       -- +created, -destroyed, 0 for a pure move
  kind      TEXT    NOT NULL,                       -- create, destroy, move, split, merge, consume, despawn, break
  from_container INTEGER NULL, to_container INTEGER NULL,
  reason    TEXT    NULL                            -- loot table, recipe, admin command…
) STRICT;
-- chunk_edits(chunk_x, chunk_y, chunk_z, revision, local_idx, block_name, op_id) as in the block-entities notes.
```
Every move is `UPDATE items SET container_id=?, slot=? WHERE item_id=? AND container_id=? AND slot=? AND quantity=?` and
the writer checks `rows_affected == 1` (compare-and-set). Currency, mail and auction tables are deferred until a feature
needs them (currency as integer `CHECK (balance >= 0)` plus ledger, as the skill already says).

#### C. Ids
Server-side hi/lo allocator: at startup (outside the tick) reserve a block of N ids per kind by bumping
`id_allocator.next_free` in a committed transaction; when a block is 75% used, enqueue the next reservation so a committed
block is always ready. Ids are thus known before the op commits, never reused even after a crash (a crashed block is
skipped, holes are harmless). Newtypes `ItemId(i64)`, `ContainerId(i64)`, `OpId(i64)` in `game_protocol` (INV-10).

#### D. Tick bridge
- One `ItemAuthority` set of systems in `game_server` (FixedUpdate, explicit order): drain intents and world events (pickup,
  death, craft, break), validate, mutate `Inventory` components, maintain an `ItemId → location` index (BTreeMap, debug
  assertion on duplicates), push `ItemOp`s to a per-tick `Vec`.
- End of tick: send `Batch { tick, ops }` over a bounded `crossbeam-channel` (already a workspace dependency) to the
  persistence thread. Never drop a batch: if the queue is above a high-water mark, refuse new item intents ("server busy")
  until it drains.
- Writer thread: one connection (WAL, `synchronous` from config, `foreign_keys` on, busy timeout 5 s),
  `BEGIN IMMEDIATE`, for each op `SAVEPOINT`, apply CAS statements + ledger rows + `ops` row, `RELEASE`; commit; reply
  `Committed { tick, last_op }`. An op whose CAS fails is a divergence bug: roll back its savepoint, mark its owners
  poisoned (skip their later ops in the batch), reply `Diverged { owners }`; the server kicks those players and reloads them
  from the DB. A failed commit (I/O error, disk full) = Veloren's policy: stop item ops, disconnect all without further item
  writes, alert.
- Durable acks: ops flagged `durable` (trade, later mail/auction) report success to clients when `Committed` arrives.
- Write-behind stays for non-item state (position, stats, durability snapshot) on its own 30–60 s schedule; it never
  creates or destroys items, so it cannot dupe.
- Login/logout: `Leaving` marker at once; final ops enqueued; character load blocked until the writer has committed past
  that character's last op (Veloren's `has_pending_database_action`). One session per character.
- Integrated server (ADR 0018): identical code; on pause/exit, flush and wait for `Committed` outside the tick.

#### E. Protocol and client policy
As in Q4: closed-enum intents with `expect: ItemId`, no carried item on the server, `SlotsChanged` deltas, full resync on
mismatch, new `Ui` channel (ADR), no client prediction in phase 1, overlay prediction later if WAN needs it.

#### F. Invariants to add (proposals)
- **INV-23 Single ordered item journal**: every durable effect that creates, destroys or moves an item or currency (item and
  container rows, ground items, the chunk edit of a block break/place that grants or consumes an item, death, crafting) is
  written through the one ordered item-op stream, in server application order, one SQL transaction per batch with each op
  atomic; nothing else writes those tables. Chunk blobs and mod blobs never contain items. Checked by: crash tests, review,
  `game_persistence` exposing no other write API for items.
- **INV-24 Ids never reused**: `ItemId`, `ContainerId`, `OpId`, `SessionId` come from committed hi/lo blocks; never
  `Entity`, never a recycled value.
- **INV-25 Inventory intents carry no result**: no client-sent slot contents, carried item, item type or item data; slots
  are addressed through the player's own containers or an open session; a mismatch rejects and resyncs.
- **INV-26 Conservation**: per item type, `SUM(item_events.delta) == SUM(items.quantity)`; checked at server start (refuse
  to open the world, or open read-only, on mismatch), periodically in a read transaction, and in tests.
- **INV-27 One live identity**: one session per character; a character cannot be loaded while an op or save for it is
  pending; entities marked `Leaving`/`Dead` are excluded from every item-producing system.
- Amend **INV-08** wording for SQLite: "single writer, compare-and-set statements" instead of "locks".

#### G. ADRs needed
1. **Items and inventory model** (new): stack rows with `ItemId`, containers table and kinds, type by name, instance data
   blob with version, durability policy, ground items, stack caps from content packs, split/merge semantics.
2. **ADR 0006 amendment**: ordered item journal + group commit + compare-and-set + savepoints, Option 2 vs Option 1,
   `synchronous` default and config, sqlx 0.9 (`sqlite` feature, bundled), single writer + read pool, hi/lo ids, `chunk_edits`
   in the journal, failure policy (disconnect all), conservation check at startup.
3. **Inventory protocol and `Ui` channel** (new, INV-06): messages above, session model shared with container block
   entities (B5 of the block report), rate limits.
4. Skill `persistence-change` and `crates/game_persistence/AGENTS.md` update (Postgres `FOR UPDATE` example → SQLite single
   writer CAS; "ECS after commit" → per the chosen option).

#### H. Test strategy
- **Model-based property test** (proptest): random sequences of `InvAction`s from several players on shared containers
  applied to the `ItemAuthority` in a headless App; assert after each step: unique `ItemId`s, `(container, slot)` unique,
  per-type conservation against created/destroyed counters, no item owned by a `Leaving` player gains items.
- **Differential test**: replay the generated ops through the real writer into a `#[sqlx::test]` SQLite file; the DB state
  must equal the ECS state, and `SUM(delta)` must match.
- **Crash-in-the-middle**: (a) inject a failure inside a batch (fault hook between two ops) → nothing of the batch visible;
  (b) child-process test: run the writer on a file, `kill` the process at random points, reopen, check INV-26 and that the
  DB equals the model state after some op prefix; (c) power-cut variant for `synchronous=NORMAL` only on a VM (manual).
- **Concurrency/races** (headless App, deterministic): two players take the same chest item in one tick → exactly one
  succeeds; pickup overlap → deterministic winner; death during logout (PocketMine repro) → drops once; break chest while
  open → contents dropped once, sessions closed; close-while-update (MC-267145) → client resynced; relog while the final
  save is pending → load waits.
- **Replay/idempotency**: the same `OpId` applied twice → second is a no-op (UNIQUE), same intent `seq` twice → ignored.
- **Rejection tests** per handler (INV-02): bad slot, count 0 or > quantity, wrong `expect`, closed session, rate limit,
  oversized `Distribute`.
- **Migrations**: up/down/up on an empty DB; `cargo sqlx prepare --check`.
- **Fuzz** (when `fuzz/` exists): postcard decoding of `InventoryAction`.

#### I. Staged plan (foundations first, gameplay later)
| Stage | Content | Depends on |
|---|---|---|
| I0 | ADRs: items model, ADR 0006 amendment, inventory protocol; invariant proposals; skill/AGENTS updates | user decisions (Option 1/2, `synchronous`, corpse vs ground drops) |
| I1 | `game_persistence`: sqlx 0.9 + migrations (`id_allocator`, `containers`, `items`, `ops`, `item_events`, minimal `characters`), writer thread, CAS ops, savepoints, conservation query; property, differential and crash tests | I0 |
| I2 | `game_server` `ItemAuthority`: components, op emission, id index, batch flush, `Committed/Diverged` handling, login load and logout flush, `Leaving` marker; headless tests | I1 |
| I3 | Protocol + client UI (no prediction): own inventory, hotbar, `Move/Swap/QuickMove/Distribute/Drop`, rejection tests, rate limits | I2, protocol ADR |
| I4 | Ground items: drop, pickup, merge, despawn; block break/place through `chunk_edits` in the journal | I3, chunk persistence |
| I5 | Crafting consumption; durability (snapshot + break op) | I4, content (recipes, tools) |
| I6 | Containers with sessions (chests, furnace) = block report B5 | I5 |
| I7 | Trade with durable ack, death drops, optional client prediction overlay; later currency, mail, auction, admin audit tools | I6 |

### Gaps
- The choice between Option 1 and Option 2 is a user decision; Option 2's safety rests on "everything item-related goes
  through one stream", which review must protect (one forgotten path, e.g. a mod writing items into a blob, reopens the dupe
  class).
- No measured SQLite commit latency on the target machines; no measured cost of the CAS + ledger rows per op (expected
  small: a few indexed statements).
- WAL recovery as a commit prefix is inferred from the file-format docs, not stated by SQLite.
- Hytale, Albion and EVE internals were not found in primary sources.
