# Block entities ("tile entities") for an authoritative-server Rust/Bevy 0.20 voxel MMO

Research date: 2026-12-08. Scope: chests, furnaces, crafting tables, campfires, signs, stateful doors, multiblocks.
Project context read first: `docs/INVARIANTS.md`, `docs/adr/0006-persistence.md` (SQLite amendment of 2026-12-08),
`docs/adr/0013-runtime-de-script-wasmtime-et-component-model.md`, `docs/adr/0014-chunks-pousses-par-le-serveur.md`,
`.agents/skills/persistence-change/SKILL.md`, `crates/game_protocol/src/{world,edit}.rs`. Invariant numbers below are the
`docs/INVARIANTS.md` IDs: INV-08 = item transactions, INV-09 = nothing blocking in the tick, INV-10 = newtypes rather than
`Entity`. The task brief used the AGENTS.md short list numbering, where items are 7 and the tick rule is 8.
Sibling note `block_data_model.md` (same folder) recommends one `BlockId` per block *state* (flattened). This note
assumes that, so cheap visible states such as "door open" or "furnace lit" can be plain block ids.

Source quality legend: **[primary]** = engine source code, official docs, or the protocol wiki maintained from
decompiled code. **[community]** = unofficial docs or forums. **[inference]** = my reasoning, not stated by a source.

---

## Q1. How engines store block entities

### Takeaway
Every engine studied keeps block entities **sparse and outside the voxel array**, keyed by position within the chunk:
- Minecraft: NBT per block entity, inside the chunk.
- Valence (a Bevy-ECS Minecraft server): a `BTreeMap<u32, Compound>` inside the chunk.
- Luanti: per-node metadata (a key-value store plus an inventory) inside the mapblock.
- Vintage Story: a C# `BlockEntity` with composable `BlockEntityBehavior`s declared in block JSON, serialized as a tree
  attribute with the chunk.
- Hytale (community docs only): components in a `ChunkStore`, with per-block entity references.

Every one of them persists container **contents inside the chunk save**. That is the exact pattern our ADR 0006 forbids
for items, so we must diverge from it.

### Cited Findings
- Minecraft definition: a block entity is "an additional object associated with certain blocks". It stores data beyond
  block states, and "Block entities can also tick, running code regularly while loaded, even when not interacted with
  directly." The list of ticking types includes furnaces, campfires, hoppers, beacons and brewing stands. Doors are **not**
  in the block-entity list, so door state is a block state. — [Minecraft Wiki: Block entity](https://minecraft.wiki/w/Block_entity) [primary]
- The Minecraft chunk packet carries block entities as an array of (packed XZ, Y, type, NBT "without the X, Y, and Z
  values"). "It is not strictly necessary to send all block entities in this packet; it is still legal to send them with
  Block Entity Data later." — [Java Edition protocol/Packets, Chunk Data and Update Light](https://minecraft.wiki/w/Java_Edition_protocol/Packets) [primary]
- Furnace block-entity fields include `lit_time_remaining`, `cooking_time_spent`, `cooking_total_time`, `lit_total_time`,
  `RecipesUsed`, and `Items` ("List of items in this container. Represents the `minecraft:container` component"). Contents
  are part of the block-entity NBT. — [Minecraft Wiki: Furnace](https://minecraft.wiki/w/Furnace) [primary]
- NeoForge 26.1 docs on modded Minecraft block entities:
  - "The singleton is expressed through the `BlockEntityType<?>` class"; the block implements `EntityBlock#newBlockEntity`.
  - Save and load go through `saveAdditional`/`loadAdditional`, which "are called when the block entity is synced to disk
    or over the network".
  - "if you want the game to save those changes, you must call `#setChanged()` afterward".
  — [NeoForge docs: Block Entities](https://docs.neoforged.net/docs/blockentities/) [primary]
- Valence (Rust, "built on top of Bevy ECS") does not store block entities as ECS entities:
  - The chunk holds `block_entities: BTreeMap<u32, Compound>` and `changed_block_entities: BTreeSet<u32>`.
  - `block_entity_mut` marks the index as changed.
  - Setting a block replaces its block entity (`set_block` calls `set_block_entity(x, y, z, block.nbt)`).
  - Changed entries are flushed as `BlockEntityUpdateS2c` packets.
  — [valence `layer/chunk/loaded.rs`](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/loaded.rs), [`chunk.rs`](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/chunk.rs) [primary, source code]
- Luanti: "Node metadata contains two things: A key-value store; An inventory." Special keys `formspec` (the menu opened with
  place/use) and `infotext`. `mark_as_private(name)` "will prevent them from being sent to the client". — [Luanti lua_api.md, Node Metadata / NodeMetaRef](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) [primary]
- Vintage Story:
  - JSON blocks set `entityClass` and an `entityBehaviors` array ("added to the **entityBehaviors** array of the block json
    file"; "Some behaviors accept a properties dictionary"). If the block sets behaviors without `entityclass` it defaults
    to "generic".
  - The wiki page is marked "outdated".
  — [VS wiki: Block Entity Behaviors](https://wiki.vintagestory.at/Modding:Block_Entity_Behaviors), [Block Entity Classes](https://wiki.vintagestory.at/Modding:Block_Entity_Classes) [primary but stale]
- Vintage Story API:
  - `BlockEntity.ToTreeAttributes`: "Called when saving the world or when sending the block entity data to the client."
  - `FromTreeAttributes` "is always called before Initialize()".
  - Lifecycle hooks: `OnBlockPlaced` ("not called when it was previously placed and the chunk is loaded"),
    `OnBlockRemoved`, `OnBlockBroken`, `OnBlockUnloaded`.
  - `OnLoadCollectibleMappings` remaps "blockid/itemid mappings against the mapping of the savegame".
  - `BlockEntityBehavior` has the same lifecycle plus `Initialize(ICoreAPI, JsonObject properties)` and
    `OnReceivedClientPacket`.
  — [VS API BlockEntity](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockEntity.html), [BlockEntityBehavior](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockEntityBehavior.html) [primary]
- VS container interactions mark the whole chunk modified ("Tell server to save this chunk to disk again":
  `GetChunkAtBlockPos(Pos).MarkModified()`), so contents are saved with the chunk. — [vssurvivalmod `BEOpenableContainer.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/BEOpenableContainer.cs) [primary, source]
- Visible state as a block variant: the VS firepit reads `Block.Variant["burnstate"] == "extinct"`, so lit/extinct is a
  block variant, not block-entity data. — [vssurvivalmod `BEFirepit.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/Firepit/BEFirepit.cs) [primary]
- Veloren: chests and notice boards use a per-chunk `sprite_cfgs` map (position → `SpriteCfg { unlock, content,
  loot_table }`) in `TerrainChunkMeta`. On `loot_table`: "NOTE: this is sent to the clients, we may potentionally strip this
  info on sending." — [docs.veloren.net SpriteCfg](https://docs.veloren.net/veloren_common/terrain/sprite/struct.SpriteCfg.html), [TerrainChunkMeta](https://docs.veloren.net/veloren_common/terrain/struct.TerrainChunkMeta.html) [primary]
- Hytale (community guide, not official):
  - A block component implements `Component<ChunkStore>` and is registered with
    `getChunkStoreRegistry().registerComponent(..., CODEC)`.
  - Per-block entity references come through `BlockComponentChunk.getEntityReference(...)`.
  - Blocks don't tick by default: `worldChunk.setTicking(x, y, z, true)` opts in, and an `EntityTickingSystem` iterates
    `forEachTicking`, returning `BlockTickStrategy.CONTINUE`/`IGNORED`.
  — [hytalemodding.dev: Block Components](https://hytalemodding.dev/en/docs/guides/ecs/block-components) [community]
- Terasology (forum, old): blocks normally have no entity. "When they need to be interacted with, a temporary entity is
  brought into existence based on the block's prefab", removed at the end of the frame unless the block is kept active
  (`@ForceBlockActive` / `"keepActive": true`). — [Terasology forum: Block Entity Behavior](https://forum.terasology.org/threads/block-entity-behavior.792/page-2) [community, possibly outdated]

### Inferences
- Convergent design [inference]: (a) sparse per-chunk map keyed by local position; (b) the block id decides whether a
  block entity exists and which kind; (c) cheap, collision-relevant visual state (door open, furnace lit) lives in the
  **block id/state**, not in the block entity; (d) behaviours are composed from engine components referenced by name in
  data (VS).
- No studied engine keeps container items in a separate transactional store. Their duplication history (Q4) shows why
  we should.

### Gaps
- Hytale official docs on block state and containers: none found. The community API dump notes that most types are
  internal, and a mod used reflection on internal `BlockState`/`ItemContainer` classes
  ([CurseForge Shulker Chest](https://www.curseforge.com/hytale/mods/shulker-chest/files/7548025)). Treat Hytale as unverified.
- Exact vanilla Minecraft `getUpdateTag` contents per block entity (for example whether chest items are ever in chunk
  packets) were not verified from code.

---

## Q2. Ticking: always-on, scheduled, timers; unloaded chunks; budgets; order

### Takeaway
There are three models:
- **Always tick while loaded**: Minecraft `BlockEntityTicker`, the VS `RegisterGameTickListener`.
- **Persistent per-node timers**: Luanti `NodeTimerRef`.
- **Opt-in ticking**: Hytale `setTicking` (community docs).

Behaviour while unloaded differs:
- Minecraft freezes the block entity (no ticking outside the simulation distance, no catch-up).
- Luanti fires expired node timers once on block activation, with `elapsed` covering the downtime (game time).
- VS uses per-block-entity catch-up loops over in-game hours for crops.

Large counts are dominated by "touch every active thing every tick". Event-driven sleeping wins: Factorio roboports went
from 1 ms to 0.025 ms per tick.

### Cited Findings
- NeoForge: return a `BlockEntityTicker` from `EntityBlock#getTicker`; tickers can differ per side. "Be aware that the
  `#tick` method is actually called every tick", so avoid heavy work or spread it out. — [NeoForge: Block Entities](https://docs.neoforged.net/docs/blockentities/) [primary]
- Minecraft Java ticks block entities only in entity-ticking chunks. The player ticket "defines the area around a player
  where entity and block entity updates are actually processed", sized by simulation distance. Idle dimensions (300 ticks
  without players) stop "entity and block entity ticking". — [Minecraft Wiki: Chunk](https://minecraft.wiki/w/Chunk) [primary]
- I found no catch-up statement for vanilla furnaces (the Furnace page does not mention unloaded chunks). This is
  consistent with the ticket rules above, but not explicitly sourced (see Gaps).
- Luanti `NodeTimerRef` is "a high resolution persistent per-node timer":
  - `set(timeout, elapsed)`, `start(timeout)`, `stop()`, `get_timeout()`, `get_elapsed()`, `is_started()`.
  - `on_timer(pos, elapsed, node, timeout)`: "return true to run the timer for another cycle with the same timeout value".
  — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) [primary]
- Luanti catch-up on activation:
  - `activateBlock` computes `dtime_s = m_game_time - stamp` from the block's last-active timestamp, runs LBMs with
    `dtime_s`, then "Run node timers": `block->step((float)dtime_s, ...)`.
    — [Luanti `serverenvironment.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary]
  - `NodeTimerList::step` fires each expired timer **once** with `t.elapsed = t.timeout + (m_time - trigger_time)`.
    — [Luanti `nodetimer.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodetimer.cpp) [primary]
  - Active blocks run node timers every `nodetimer_interval` (clamped to 0.1 to 1 s).
    — [`serverenvironment.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp) [primary]
- Luanti ABMs have `interval`, `chance`, and `catch_up = true` ("The `chance` value is temporarily reduced when returning to
  an area to simulate time lost"). LBMs run when a mapblock is **activated**. `action(pos, node, dtime_s)` receives "the
  in-game time (in seconds) elapsed since the mapblock was last active". — [lua_api.md, ABM/LBM definitions](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) [primary]
- Vintage Story:
  - The firepit registers `RegisterGameTickListener(On100msTick, 100)` and syncs to clients every 500 ms only while burning
    or when the temperature changed ("Sync to client every 500ms" → `MarkDirty()`).
    — [`BEFirepit.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/Firepit/BEFirepit.cs) [primary]
  - Farmland uses an "intervalled update" that walks hour intervals up to the current calendar time (`totalHoursLastUpdate`
    vs `totalHoursForNextStage`), which is catch-up by game time.
    — [`BEFarmland.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/BEFarmland.cs) [primary]
- Hytale (community): opt-in per-block ticking via `setTicking`; `BlockTickStrategy.CONTINUE`/`IGNORED`. — [hytalemodding.dev](https://hytalemodding.dev/en/docs/guides/ecs/block-components) [community]
- Factorio:
  - "all active entities are read at every tick of the game. In large factories, this is too much data for caches". The
    update loop walks a linked list, and next-entity prefetching gave 5 to 13 %.
    — [FFF #204](https://factorio.com/blog/post/fff-204) [primary]
  - Turning off roboports that had nothing to do: "The time spent on Roboports ... dropped from an average of 1ms to
    0.025ms per tick." — [FFF #421](https://factorio.com/blog/post/fff-421) [primary]

### Inferences
- For an MMO with a persistent world, "freeze when unloaded" (Minecraft) feels wrong for passive processes. A furnace left
  smelting should be done when you come back. "Run every tick while loaded" wastes CPU [inference].
- Best fit [inference]: an **event-driven scheduler** keyed by `(due WorldTick, BlockPos)`, plus **closed-form catch-up**
  on load computed from the persisted `last_tick`:
  - closed-form means items smelted = min(inputs, fuel-limited, elapsed / cook_time), in integer arithmetic, O(1);
  - Luanti's single delayed call with a large `elapsed` works but pushes the loop onto every mod author;
  - for us the furnace is engine code, so the closed form is ours to write once.
- Neighbour-interacting automation (hoppers, pipes) should **not** catch up across unloaded borders. It would need the
  neighbour chunk. Freeze it, as Minecraft lazy chunks do [inference].

### Gaps
- No primary statement found that vanilla Minecraft furnaces do not progress while unloaded. It follows from the ticket
  rules, but it is not quoted.
- Luanti `m_game_time` behaviour while the server is offline was not checked. It is presumably not advanced; unverified.

---

## Q3. ECS mapping in Bevy

### Takeaway
There are two viable layouts:
- **(A) data in a per-chunk sparse map** (Valence's choice on Bevy ECS: `BTreeMap<u32, Compound>` + changed set);
- **(B) one ECS entity per block entity**, parented to the chunk entity, with a chunk-local position → `Entity` index.

Bevy 0.20 gives (B) automatic despawn with the chunk (`ChildOf`) and lifecycle hooks. (A) gives deterministic ordered
iteration (`BTreeMap`), trivial serialization, and no `Entity` leakage. For the server I recommend (A) with a scheduler.
On the client, (B) is natural for block entities that have a **visual** (campfire items, chest lid).

### Cited Findings
- bevy_ecs 0.20.1 storage: "By default, components are added to the Table storage, which is optimized for query
  iteration. Alternatively, components can be added to the SparseSet storage, which is optimized for component insertion
  and removal." Hooks: `on_add`, `on_insert`, `on_discard`, `on_remove`, `on_despawn`. Immutable components via
  `#[component(immutable)]`. — [docs.rs bevy_ecs 0.20.1 `Component`](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/component/trait.Component.html) [primary]
- bevy_ecs 0.20.1 `ChildOf`: "When a parent is despawned, all children (and their descendants) will also be despawned."
  `ChildOf` is a `Relationship`; `Children` is kept in sync by hooks. — [docs.rs `ChildOf`](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/hierarchy/struct.ChildOf.html), [relationship module](https://docs.rs/bevy_ecs/latest/bevy_ecs/relationship/index.html) [primary]
- Valence (Bevy ECS server) keeps block entities as chunk data, not entities (see Q1). — [valence `loaded.rs`](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/loaded.rs) [primary]
- Hytale's ECS (community docs) uses per-block entity references stored per chunk (`BlockComponentChunk`). — [hytalemodding.dev](https://hytalemodding.dev/en/docs/guides/ecs/block-components) [community]
- Forum consensus (not benchmarked): one entity per block is fine for modest counts but bad for millions. A sparse per-chunk
  map (one voxel engine uses a high-bit flag in the voxel + 15-bit key into a hashmap) costs far less than a dense array.
  — [r/VoxelGameDev thread](https://www.reddit.com/r/VoxelGameDev/comments/1cjm5uk/how_do_you_guys_implement_storing_block_data_in), [Unity forum](https://discussions.unity.com/t/why-entity-per-tile-block-is-bad-idea/799649) [community]
- Minecraft pitfalls with a global list of block entities:
  - MC-117075: "Several fields in `World.java` use `List` methods with very bad time complexity" (`loadedTileEntityList`,
    `tickableTileEntities`). Unloading many block entities lagged. The proposal was to index by chunk so "an unloaded chunk
    can just drop its ticking list", and the commenter says it was fixed in 1.18 via `iterator.remove()`.
    — [mojira MC-117075](https://mojira.dev/MC-117075) [primary bug tracker]
  - MC-272673: the level's ticker list is not cleaned when chunks that never ticked are unloaded, because a ticker must
    tick once to mark itself removed. Reproduced up to 1.21.3 per a comment, as reported by the search summary.
    — [MC-272673](https://bugs.mojang.com/browse/MC-272673) [primary, read via search snippet only]

### Inferences
- Server (A) [inference]: `BlockEntityStore` per loaded chunk = `BTreeMap<LocalIdx(u16), BlockEntity>`.
  - It is deterministic to iterate (INV-05 spirit, even though this lives in `game_server`), serializes directly with the
    chunk, and unloads in O(1) by dropping the map (avoiding MC-117075).
  - Behaviour systems do not iterate all block entities. They pop due events from a global `BTreeMap<(WorldTick,
    BlockPos), Due>` scheduler, so the per-tick cost is proportional to the work actually due.
  - The `BlockEntity` value is a Rust enum or struct of engine behaviours (`Container`, `Cooker`, `SignText`, `Timer`, …)
    plus an optional size-capped mod blob.
- When (B) is worth it [inference]: if many Bevy systems need `Query`-style access, or if mods are ever given ECS
  components. Then keep a per-chunk `LocalIdx → Entity` index (server-only, never serialized: INV-10), use `ChildOf(chunk)`
  for despawn, and persist **before** despawn (hooks cannot do async I/O, INV-09).
- Client: spawn an entity per block entity that has a model (campfire food, chest lid, sign text mesh), as a child of the
  chunk render entity, so it disappears with `ChunkUnload` [inference].
- Never put block-entity logic in `game_sim`: clients do not predict furnaces. The exception is anything that affects
  movement collision (doors), which must be a block-id state so the existing chunk and `BlockChanged` path and the
  collision flags handle it [inference].

### Gaps
- No Bevy-specific benchmark found comparing entity-per-block-entity and a map at 10k to 100k block entities. Measure
  with a divan bench if (B) is chosen.

---

## Q4. Persistence: with the chunk or in SQL tables; versioning; orphans

### Takeaway
Every engine studied stores contents **in the chunk save**, and Minecraft's dupe history shows the danger: when the chunk
and the player are saved at different times (or the chunk save fails), a crash or reload duplicates items.

Our ADR 0006 already says items are SQL rows, not chunk-blob data. So:
- container slots go in SQL tables keyed by a `ContainerId` newtype;
- the chunk blob keeps only non-item block-entity state (furnace progress, sign text, mod blob) plus the `ContainerId`
  reference;
- every place or break of a block entity that creates, destroys or drops items is a single SQLite transaction (possible
  because the world is one SQLite file);
- orphans are reconciled on chunk load;
- schema versioning is a per-kind `data_version` with Rust migrations;
- item and block references inside block-entity data are stored by name (INV-16).

### Cited Findings
- Minecraft "Chunk memory overflow (Patched in 1.15)": "When you overflow chunk memory, you will be able to freeze the
  chunk. What this means is that changes on this chunk will not be saved and after loading it again it will return to the
  previous state." The steps take items out of a chest in that chunk and move them to another chunk or the inventory, then
  reload. — [Minecraft Wiki: Block and item duplication / Outdated methods](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods) [primary wiki]
- Same page: "Alt + F4 Method (Patched in 1.15)" relies on the dropped items' state and the player state being saved
  inconsistently across save-and-quit and reload; "Same Player Twice" logs in one player twice. — [same](https://minecraft.wiki/w/Tutorial:Block_and_item_duplication/Outdated_methods)
- A player feedback post asks Mojang to keep chests and their contents fully in region files, so that chest duplication
  exploits stop recurring. — [Minecraft Feedback](https://feedback.minecraft.net/hc/en-us/community/posts/360077310532-Have-chests-and-chest-contents-stored-fully-in-region-files) [community]
- VS marks the chunk modified after every container packet, so contents are saved with the chunk. — [`BEOpenableContainer.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/BEOpenableContainer.cs) [primary]
- Minecraft data versioning: each chunk carries an `Int` `DataVersion`, and `level.dat` and `.dat/.nbt` files store it
  too. Upgrade is done by DataFixerUpper (the page links to it but does not detail it). — [Minecraft Wiki: Data version](https://minecraft.wiki/w/Data_version) [primary]
- VS `OnLoadCollectibleMappings` remaps block and item ids stored inside block entities against the savegame's mapping. — [VS API BlockEntity](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockEntity.html) [primary]
- NeoForge: removal logic belongs in `preRemoveSideEffects`, but "Blocks that are removed with the
  `Block.UPDATE_SKIP_BLOCK_ENTITY_SIDEEFFECTS` flag set will not call this method". So a bypass path loses the drop. — [NeoForge](https://docs.neoforged.net/docs/blockentities/) [primary]
- Project rules (ADR 0006 and the SQLite amendment, persistence skill):
  - "Items on the ground are SQL rows, **not** data in a chunk blob. Otherwise, a crash between saving the chunk and
    saving the player duplicates or loses the item."
  - Chunks are written behind; a proposal puts the chunk container in a SQL table at first.
  - SQLite has a single writer (`BEGIN IMMEDIATE` or one writer connection); ECS state is updated only after the commit.
  — `docs/adr/0006-persistence.md`, `.agents/skills/persistence-change/SKILL.md` [project]

### Inferences
- Split [inference]:
  - Table `containers(container_id PK, kind TEXT, world_x/y/z NULL, created_tick)`.
  - Slot rows (`container_slots(container_id, slot, item…)`, or item rows with `location = container`, depending on the
    future items ADR).
  - Non-item block-entity state stays in the chunk blob, versioned by `data_version: u16` per kind.
- Place a container block = one transaction: insert the container row (plus remove the placed item from the player).
  Break = one transaction: move every slot's items to ground-item rows at the position (or to the breaker), delete the
  container. The block change is applied to the ECS and broadcast **after** the commit.
- **Cross-cutting dupe in ADR 0006** [inference, important]: any block break that grants an item while the chunk is
  written behind is the "Alt+F4" class of dupe. A crash restores the block while the item stays in the inventory. This
  hits every block, not only block entities.
  - Fix: an append-only `chunk_edits(chunk, revision, local_idx, block_name)` journal row written **in the same
    transaction** as the item grant or consumption. Chunk blobs become periodic snapshots, and the journal is truncated up
    to the snapshot revision.
  - This needs an ADR 0006 amendment. It is cheap with a single SQLite file.
- Orphan reconciliation on chunk load (deterministic, one transaction) [inference]:
  - (a) a container row inside this chunk that no block entity references → its items become ground items at its
    position, and the row is deleted;
  - (b) a block entity whose `ContainerId` has no row → it gets an empty container (log a warning).
  - With the journal above, both should be impossible; the reconciliation is a safety net that also covers mod bugs.
- Mod blobs must never contain items [inference]: items only live in container slots. Otherwise a mod reintroduces chunk-
  blob dupes. This is a candidate invariant.

### Gaps
- The future items/inventory ADR (stack rows vs unique `ItemId` per stack) decides the exact slot schema. Not designed yet
  in the repo (`crates/game_persistence` has no migrations).
- The latency of a small SQLite WAL commit (setting `synchronous`) is not measured. It bounds click latency (Q5).

---

## Q5. Networking: what the client gets, sessions, validation, dupes, races

### Takeaway
Send three tiers:
1. **Visible state as block ids** (lit furnace, open door) through the existing `BlockChanged`.
2. **Public block-entity data** (sign text, campfire item ids, lid viewer count), allowlisted, in `ChunkData` plus a
   `BlockEntityChanged` message.
3. **Container contents only inside a server-owned session** opened by an intent, revalidated continuously, closed on
   break, distance or death.

Minecraft's session protocol (window id, server-managed `stateId`, full resync on mismatch) is the reference. Luanti shows
two anti-patterns: inventories ride along with every mapblock sent to clients, and inventory actions are checked by
distance only, with no "is this menu open" session.

### Cited Findings
- Minecraft protocol:
  - **Block Entity Data** sets the block entity at a position (location, type, NBT).
  - **Block Action** is "used for a number of actions and animations performed by blocks, usually non-persistent".
    — [Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets) [primary]
  - Chest Block Action 1 = "the number of players who are looking in the chest", sent "whenever a player opens or closes
    the chest, and every 5 ticks (0.25 seconds) while at least one player has the chest open".
    — [Block actions](https://minecraft.wiki/w/Java_Edition_protocol/Block_actions) [primary]
  - **Open Screen**: the window id is "a counter, starting at 1. There can only be one window at a time; this is only used
    to ignore outdated packets targeting already-closed windows" (wraps after 100).
  - **Set Container Content** is sent on open "and in response to state ID mismatches"; the State ID is "a server-managed
    sequence number used to avoid desynchronization".
  - **Click Container** (serverbound): window id, state id, slot, button, mode, an array (max 128) of changed slots "in
    the client's opinion", and the carried item. "After performing the action, the server compares the results to the slot
    change information included in the packet ... For any slots that do not match, it sends Set Container Slot ... If
    State ID does not match the last ID sent by the server, it will instead send a full Set Container Content to
    resynchronize the client." The server "ignores any packets targeting a Window ID other than the current one".
  - **Set Container Property** carries furnace fire, max fuel, progress, and max progress as shorts.
  - **Close Container** (clientbound) is sent "when a window is forcibly closed, such as when a chest is destroyed while
    it's open".
  — [Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets) [primary]
- Menus (NeoForge): "Menus can be opened by calling `IPlayerExtension#openMenu` on the logical server". Data syncs
  "whenever the current data does not match the data last synced to the client", checked every tick, through `Slot`s and
  `DataSlot`/`ContainerData`. `stillValid` "checks whether the player is within eight blocks"; "The client menu must
  always return `true`". — [NeoForge: Menus](https://docs.neoforged.net/docs/inventories/menus/) [primary]
- NeoForge on custom packets: the `BlockEntity` "might already be destroyed/replaced when the message arrives at the
  player"; also check `Level#hasChunkAt`. — [NeoForge: Block Entities](https://docs.neoforged.net/docs/blockentities/) [primary]
- **Luanti leaks inventories to clients**:
  - `NodeMetadata::serialize(os, version, disk)` skips only private string vars when `!disk`, then always calls
    `m_inventory->serialize(os)`. — [`nodemetadata.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodemetadata.cpp) [primary]
  - `MapBlock::serialize(..., disk, ...)` writes `m_node_metadata.serialize(os, version, disk)` for network blocks too.
    — [`mapblock.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp) [primary]
  - Inference from reading this code: every chest's contents reach every client that receives the mapblock. A modified
    client can see the contents of every chest it has loaded.
- **Luanti inventory actions have no session**: `handleCommand_InventoryAction` allows `NODEMETA` locations if the player
  has `interact` and passes `checkInteractDistance` (tool range + 2.6 nodes; else `on_cheat(..., "interacted_too_far")`).
  It refuses moves out of `craftpreview` and into `craftresult`/`craftpreview`, and always marks the player's lists dirty
  "to repair cases where the client made a bad prediction". No check that a formspec for that node is open was found in
  that handler. — [`serverpackethandler.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp) [primary]
- Luanti callbacks: `allow_metadata_inventory_move/put/take` "return how many items can be moved" (-1 = allow without
  modifying source or destination). `on_metadata_inventory_*` are "called after the actual action has happened". On a
  swap, "all callbacks will be called twice". — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) [primary]
- VS container open/close:
  - The server checks `perms.TryAccessingBlockAtPos(EnumBlockAccessFlags.Use, ...)` on every slot packet and on open; on
    failure it sends `SendInventoryRollback`.
  - Close needs no check ("closing is always allowed").
  - Open and close broadcast an `OpenLidOthers` packet to the other players.
  — [`BEOpenableContainer.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/BEOpenableContainer.cs) [primary]
- Dupe history: see Q4 (chunk-save split, disconnect timing, same player twice). Hopper and minecart dupes are numerous
  on Mojira. I did not open them individually.

### Inferences
Proposed messages. Names are illustrative; postcard enums with variants appended at the end, `PROTOCOL_VERSION` + 1 each
time (INV-06).

- `ClientIntent::Interact { seq, pos: BlockPos, face }`: the generic "use" intent. The server decides what it means
  (open, toggle door, light campfire).
- Server → client on the `World` channel:
  - `ChunkData` gains `block_entities: Vec<(LocalIdx, PublicBlockEntity)>`, bounded by count and bytes;
  - `BlockEntityChanged { pos, revision, data: PublicBlockEntity }`.
  - Public changes **bump `ChunkRevision`**, so the `(ChunkPos, ChunkRevision)` byte cache and the revision-gap check
    stay correct.
  - `BlockEvent { pos, kind: u8, param: u8 }` for transient animations (chest lid viewer count), sent on change only.
- Container session on a **new** ordered reliable channel. A new channel needs an ADR per INV-06, so the UI does not wait
  behind chunk streaming (ADR 0014 head-of-line blocking).
  - Server → client:
    - `ContainerOpened { session: SessionId, ui: UiKindId, slots, rev }`;
    - `ContainerSlots { session, rev, changes }`;
    - `ContainerProperty { session, prop: u8, value: i32 }`;
    - `ContainerClosed { session, reason }`.
  - Client → server:
    - `ContainerAction { session, rev, action: SlotAction }`, where `SlotAction` is a closed enum (`Move { from, to, count
      }`, `QuickMove { slot }`, `Split`, …) with **no "resulting slots" field** (INV-01);
    - `ContainerClose { session }`.
- Validation:
  - **Open**: rate-limited; `is_in_world`; chunk in the client's `sent` set; reach from the **server** eye (same rule as
    edits) plus line of sight later; the block id has an openable block-entity kind; permission (owner or claim, later);
    one session per player.
  - **Each tick and each action**: the session is still valid (distance ≤ reach + margin, as Minecraft's 8 blocks); the
    `ContainerId` still exists and is unchanged. `ContainerId` is never reused, which removes the "destroyed and replaced
    at the same position" ABA that NeoForge warns about.
  - **Action**: session id matches; `rev` matches, otherwise reject and send a full resync. This is stricter than
    Minecraft, which applies then resyncs; it never acts on a stale view. Slot indices via `.get()` (INV-03); counts
    within stack bounds; per-kind slot rules (furnace output: take only, like Luanti's `craftresult`); per-session token
    bucket.
- Two players on one chest [inference]:
  - Tick systems process intents sequentially, in a deterministic order.
  - Keep **at most one in-flight persistence operation per container**: queue or reject other actions on it until the
    commit returns.
  - The SQL transaction re-checks slot contents anyway.
  - On commit, every viewer gets `ContainerSlots`.
- Break while open [inference]: mark the block entity `Closing` (no new open or action), send the break transaction (Q4),
  and on commit send `ContainerClosed` to every viewer, then `BlockChanged` and ground items.
- Information rule [inference]: container contents never appear in `ChunkData` (avoid Luanti's leak). Public data is
  opt-in **public**, the inverse of Luanti's opt-in private `mark_as_private`. Veloren's own note about stripping
  `loot_table` shows the same concern.
- Client prediction of clicks [inference]: not needed at first (LAN, ADR 0018). A Minecraft-style optimistic view with
  `rev` can be added later; the server's verdict wins.

### Gaps
- Minecraft hopper and container dupe tickets were not individually analysed (time budget). A follow-up could mine Mojira
  for "dupe" + "container" root causes.
- Whether lightyear 0.31 channel priorities shield a UI channel from chunk-streaming bandwidth was not checked here
  (see ADR 0003/0014 notes).

---

## Q6. Interaction model: crafting table vs furnace vs campfire; UI as data

### Takeaway
One `Interact` intent goes through the server's validation, then dispatches to the kind's behaviour:
- **Stateless UI** (crafting table): a per-player virtual container that exists only for the session. Its items go back
  to the player on close.
- **Stateful ticking** (furnace): a persistent container plus a cooker state machine, with progress streamed as
  container properties only to viewers.
- **Public-visual** (campfire): its few slots are public data, rendered for everyone, and use timers.

The UI is declared by data (slot grids, progress bars bound to property ids), never by code sent to the client (INV-17).

### Cited Findings
- Luanti: node `formspec` metadata "Defines an inventory menu that is opened with the 'place/use' key", with lists such as
  `list[context;main;...]` and `list[current_player;main;...]`. `on_receive_fields(pos, formname, fields, sender)` handles
  returns. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) [primary]
- Luanti crafting uses per-player `craft`/`craftpreview`/`craftresult` lists, and the server refuses moving items into
  `craftresult` or out of `craftpreview`. — [`serverpackethandler.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp) [primary]
- Minecraft: furnace progress travels as Set Container Property values (fuel, max fuel, progress, max progress); menu
  types come from the `minecraft:menu` registry, which is data on the client. Container Button Click covers non-slot
  buttons (enchanting choice, stonecutter recipe index). — [Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets) [primary]
- VS firepit: client-side `toggleInventoryDialogClient` sends `Open` and `Close` block-entity packets; the server stays
  authoritative over the open state (Q5). — [`BEFirepit.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/Firepit/BEFirepit.cs), [`BEOpenableContainer.cs`](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/BEOpenableContainer.cs) [primary]

### Inferences
- `UiKind` lives in content packs (RON):
  - slot groups (name, count, grid position, filter tag, `take_only`);
  - player inventory placement;
  - progress widgets bound to `prop` ids;
  - buttons with ids, sent as `ContainerAction::Button { id }`, validated against the UI kind.
  The client renders it generically and the server validates against the same definition (registry hash, ADR 0012).
- Crafting table: the session owns a temporary grid. The craft result is computed by the server from recipes (data).
  Taking the result is an item-consuming craft, so it is one SQL transaction (persistence skill table). On close or
  disconnect, the remaining grid items return to the player (in the same transaction model).
- Campfire: 4 public slots (item names), one cooking timer per slot in the scheduler. Placing food is a transfer
  (transaction); cooking transforms the contents of one container (single owner, see Q8 on write-behind).

### Gaps
- That vanilla Minecraft returns crafting-grid items to the player on close was not verified from a primary source.

---

## Q7. Modding: declaring block entities in data, Wasm logic, schema evolution

### Takeaway
Use VS-style composition:
- The block definition names a block-entity kind and a list of **engine behaviours with data parameters** (container
  slots, cooker recipe type, timer, public fields, UI kind).
- Custom logic goes in server-side Wasm hooks (ADR 0013), shaped like Luanti's callbacks: pure `allow-*` queries that
  return counts, and `on-timer`/`on-interact` that return **commands**.
- Mod state is a size-capped opaque blob, versioned by the mod, and never holds items.

### Cited Findings
- VS: `entityBehaviors` array with an optional `properties` dictionary per behaviour (example: `AttractsLightning` with
  `artificialElevation`). `BlockEntityBehavior.Initialize(ICoreAPI api, JsonObject properties)` receives those properties.
  — [VS wiki](https://wiki.vintagestory.at/Modding:Block_Entity_Behaviors), [VS API](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockEntityBehavior.html) [primary]
- Luanti callbacks: `allow_metadata_inventory_*` return the allowed count; `on_metadata_inventory_*` run after the move;
  `on_timer` returns true to repeat; `can_dig(pos, player)`; `on_receive_fields`. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md) [primary]
- Hytale (community): block components registered with a codec; ticking via systems. — [hytalemodding.dev](https://hytalemodding.dev/en/docs/guides/ecs/block-components) [community]
- ADR 0013 (project): events in, validated commands out; fuel per call; total budget per tick (overflow calls deferred);
  integers only in WIT; items go through the transactional path. — `docs/adr/0013-...md` [project]
- Schema evolution: Minecraft per-chunk `DataVersion`; VS `OnLoadCollectibleMappings` remaps ids inside block-entity data.
  — [Data version](https://minecraft.wiki/w/Data_version), [VS API](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockEntity.html) [primary]

### Inferences
- Pack RON sketch [inference]:
  `block_entity: (kind: "core:furnace", behaviours: [Container(slots: [("in",1),("fuel",1),("out",1, take_only: true)]),
  Cooker(recipe_type: "core:smelting"), Ui("core:furnace_ui")], public: [])`.
  Validated at load (unknown behaviour, slot count caps, UI reference) with every error reported (INV-22 style).
- WIT additions to the ADR 0013 world:
  - `allow-container-action(ctx, action) -> u16` (pure, fuel-bounded);
  - `on-block-entity-timer(pos, elapsed-ticks: u64, state: list<u8>) -> (list<u8>, list<command>)`;
  - `on-interact(pos, player) -> list<command>`.
  - Commands: `set-public-field`, `schedule(ticks)`, `open-ui(kind)`, `set-block`. Item commands go through the
    transactional queue.
- Mod blob: ≤ N bytes (config), tagged `(mod_id, schema_version)`. On load, if the version differs, call the mod's
  `migrate-block-entity(old_version, bytes)` hook; on failure, keep the blob untouched and disable the block entity's mod
  behaviour, never delete (the INV-16 spirit of keeping unknown data).
- Unknown kind on load (mod removed): keep the raw blob and the `ContainerId`; the block becomes inert but its items
  remain in SQL. This mirrors the "unknown block keeps its name" rule of INV-16.

### Gaps
- Fuel cost per hook call is still unmeasured (ADR 0013 says so). It decides whether per-click `allow-*` hooks are
  affordable.

---

## Q8. Multiblocks and large counts (10k hoppers)

### Takeaway
Multiblocks: one controller block entity plus member blocks that point to it. Validate the formed structure **on
neighbour change events**, never by scanning every tick. Large counts fail through:
- per-tick iteration of idle things (Factorio roboports);
- O(n) global-list removal on unload (MC-117075);
- tickers leaked for never-ticked chunks (MC-272673);
- expensive neighbour scans (hopper item pickup, MC-95535);
- cross-owner persistence per transfer.

The fixes: sleep/wake scheduling, per-chunk ownership of the schedule, cooldowns when blocked, and budgets.

### Cited Findings
- Paper world config:
  - `hopper.cooldown-when-full` (default `true`) "apply a short cooldown when the hopper is full, instead of constantly
    trying to pull new items";
  - `hopper.disable-move-event` "greatly" improves hopper performance;
  - `hopper.ignore-occluding-blocks`;
  - `tick-rates.container-update` (default 1; higher values cause desync or ghosting);
  - `chunks.max-auto-save-chunks-per-tick` (default 24).
  — [Paper world configuration](https://docs.papermc.io/paper/reference/world-configuration/) [primary]
- MC-95535 (search summary): hopper pickup does needless work when a full solid block sits above it; a mod page says
  Mojang integrated that optimisation in 1.20.5. — [MC-95535](https://mojira.dev/MC-95535), [EasyHopper](https://www.curseforge.com/minecraft/mc-mods/easyhopper) [primary tracker + community, read via search snippet]
- Factorio: active-entity lists, cache pressure, idle roboports turned off (1 ms → 0.025 ms per tick). — [FFF #204](https://factorio.com/blog/post/fff-204), [FFF #421](https://factorio.com/blog/post/fff-421) [primary]
- MC-117075 and MC-272673: see Q3.

### Inferences
- Scheduler budget: pop at most `max_block_entity_events_per_tick` (config, INV-22). Overflow stays in the `BTreeMap` and
  runs next tick. Order is deterministic `(due_tick, BlockPos)`; mod hooks are also capped by the ADR 0013 per-tick budget.
- The scheduler is indexed per chunk: chunk unload removes the chunk's entries by range or by a per-chunk set. Never scan
  a global list (MC-117075). Entries never outlive their chunk (MC-272673).
- Automation transfers between two containers are cross-owner moves. A transaction per transfer for 10k hoppers is
  untenable. Options (needs a decision):
  - (a) treat inter-container automation as part of a **consistent-cut write-behind**: all dirty containers flushed in
    one transaction per save interval, which gives a consistent snapshot, so no dupe across containers, only bounded
    rollback;
  - (b) keep strict per-transfer transactions and cap automation throughput.
  Any player ↔ container move stays an immediate transaction. Option (a) needs an INV-08 clarification ADR.
- Multiblock: a controller block entity at a canonical position (min corner). Members' block ids carry a "part of
  multiblock" flag. The controller re-validates when a `BlockChanged` inside its bounding box is applied (an event hook
  from the edit path). A structure that crosses chunks is "unformed" while any of its chunks is unloaded [inference].

### Gaps
- No primary source on VS `BlockMultiblock` / Minecraft-mod multiblock patterns was read. The multiblock design above is
  inference only.
- No numbers for "N block entities per chunk" limits in other engines (Paper limits entities per chunk for saving, not
  block entities).

---

## Q9. Recommended architecture for voxel-mmo, staged plan, invariants and ADRs

### Takeaway
- Server: block entities are chunk-local data (`BTreeMap<LocalIdx, BlockEntity>`, Valence-style).
- Ticking: a deterministic scheduler keyed by `(WorldTick, BlockPos)`, with closed-form catch-up on load.
- Visible state: block ids (doors, lit furnaces) plus allowlisted public data in `ChunkData`/`BlockEntityChanged`.
- Containers: SQL rows under a never-reused `ContainerId`, reached only through server-validated sessions on a new
  channel.
- Persistence: every item-touching world edit is one SQLite transaction together with a chunk-edit journal row.
- Modding: data-declared behaviours plus Wasm hooks that return commands.
- Build order: items and persistence first, then signs, chests, furnace, campfire and crafting table, then mods, then
  automation.

### Cited Findings
- Project constraints: INV-01/02 (intents, validation), INV-05 (determinism), INV-06 (protocol versioning, new channel ⇒
  ADR), INV-08 (one transaction per transfer), INV-09 (no blocking in the tick), INV-10 (newtypes), INV-16 (names, unknown
  content kept), INV-17 (no code to the client, mod commands validated), INV-18 (client never names a chunk), INV-22
  (config layer). — `docs/INVARIANTS.md` [project]
- ADR 0014: a single ordered `World` channel with `ChunkData`/`BlockChanged`/`EditAck`, the `(ChunkPos, ChunkRevision)`
  compressed cache, and revision gap = bug. — `docs/adr/0014-chunks-pousses-par-le-serveur.md` [project]
- Engine evidence: Q1 to Q8 above.

### Inferences (the recommendation)

**Identity**
- `BlockPos` locates a block entity.
- `ContainerId(u64)` (SQL sequence, never reused) identifies an inventory.
- `SessionId(u32)` (per player, wrapping) identifies an open UI.
- `BlockEntityKindId` comes from the registry, persisted by name.
- No `Entity` ever crosses the process boundary (INV-10).

**Storage (server)**
- `ChunkBlockEntities = BTreeMap<LocalIdx, BlockEntity>` next to `ChunkStorage`.
- `BlockEntity { kind, data_version, container: Option<ContainerId>, state: EngineState, public: PublicState,
  last_tick: WorldTick, mod_blob: Option<ModBlob> }`.
- The block id decides existence: placing a block whose definition has `block_entity` creates one; any edit that changes
  the block removes it through the break path (as Valence's `set_block`).

**ECS**
- Server: no entity per block entity at first. The scheduler resource is `BTreeMap<(WorldTick, BlockPos), DueKind>`
  plus a per-chunk index for O(chunk) removal.
- Client: an entity per **visual** block entity, `ChildOf(chunk entity)`.

**Ticking**
- Event-driven only: `schedule(pos, due_tick)`.
- Passive processes (cooker, campfire, crop-like) catch up on load in closed form from `last_tick` (world game ticks;
  server-offline time not counted).
- Neighbour-interacting automation freezes when any needed chunk is unloaded.
- Per-tick event budget from config; overflow deferred deterministically.
- Pure state-machine functions (furnace step, catch-up) are unit- and proptest-tested.

**Persistence**
- Non-item state goes in the chunk blob, with `data_version` per kind and names for item and block references.
- Container slots go in SQL.
- Place, break, transfer, craft = one transaction (items + container rows + `chunk_edits` journal row for the block
  change). The ECS is updated after the commit.
- Intra-container transformations (smelting) and inter-container automation use a consistent-cut write-behind (pending
  ADR decision).
- Orphan reconciliation on chunk load.

**Networking**
- Visible state = block ids through `BlockChanged`.
- Public data in `ChunkData.block_entities` + `BlockEntityChanged` (bumps `ChunkRevision`).
- Transient `BlockEvent`.
- Container session messages on a new `Ui` ordered reliable channel (ADR).
- Contents never broadcast.

**Security rules (the server-authority-review checklist additions)**
- Open: reach from the server eye, chunk in the `sent` set, kind openable, permission, one session per player, rate
  limit.
- Per tick: still valid (distance, `ContainerId` unchanged, player alive, chunk loaded).
- Action: session and `rev` match, closed enum, `.get()` slot access, count bounds, per-kind slot rules, Wasm `allow-*`
  verdict, at most one in-flight transaction per container, token bucket.
- Break while open closes every session before or with the commit.
- Mod commands are validated identically.
- Rejection tests for each rule (INV-02).

**Modding**
- Pack-declared kinds compose engine behaviours: `Container`, `Cooker`, `Timer`, `PublicFields`, `Ui`, `Lock`.
- Wasm hooks: `allow-container-action`, `on-interact`, `on-block-entity-timer`, `migrate-block-entity`.
- Mod blob ≤ cap, versioned, never holds items.

**Staged plan**
- **BE0 – prerequisites:**
  - items and inventory ADR (stack model, `ItemId`);
  - first `game_persistence` migrations (items, containers, ground items);
  - persisted `WorldTick`;
  - ADR 0006 amendment: `chunk_edits` journal in the same transaction as item grants (fixes the general block-break dupe
    too).
- **BE1 – visible state without block entities:** doors and other toggles as block-id states through `Interact` →
  `BlockChanged` (depends on the block-state work in `block_data_model.md`). Collision stays predictable.
- **BE2 – block-entity core plus signs:**
  - `ChunkBlockEntities`, lifecycle (place, break, load, unload), `data_version`, chunk-blob persistence, orphan
    reconciliation;
  - public data in `ChunkData`, `BlockEntityChanged`, and a sign-text edit intent (bounded UTF-8, rate-limited);
  - `PROTOCOL_VERSION` bump, golden tests, fuzz target.
- **BE3 – chests:** `ContainerId`, SQL tables, `Ui` channel ADR, sessions, `ContainerAction`, lid `BlockEvent`,
  concurrency tests (two players, break while open, replayed operation), `reviewer` + `server-authority-review`.
- **BE4 – furnace:** scheduler, cooker state machine, closed-form catch-up, `ContainerProperty`, lit/unlit block ids.
- **BE5 – campfire and crafting table:** public visual slots with per-slot timers; a stateless crafting session whose
  items return to the player on close.
- **BE6 – modding:** pack-declared block-entity kinds and behaviours (validated), WIT hooks, mod blob plus migration.
- **BE7 – automation and multiblocks:** only with measurements; sleep/wake, cooldown when blocked, budgets, the
  consistent-cut decision.

**ADRs needed**
1. Block entity model: chunk-local storage, identity, lifecycle, ticking and catch-up semantics, public/private split.
2. Container sessions and the new `Ui` channel (INV-06 requires an ADR for a new channel).
3. ADR 0006 amendment: container tables, `chunk_edits` journal, orphan reconciliation, and possibly the consistent-cut
   write-behind (an INV-08 clarification).
4. ADR 0013 extension: block-entity WIT hooks and the mod-blob contract.
5. Items/inventory ADR (prerequisite; may already be planned elsewhere).

**Candidate invariants**
- INV-23: items live only in SQL container, inventory or ground rows. Never in chunk blobs, block-entity state or mod
  blobs.
- INV-24: container contents reach a client only through an open, server-validated session; block-entity data sent with
  chunks is allowlisted public data (opt-in public).
- INV-25: every container action is bound to a session revalidated each tick (distance, `ContainerId` unchanged,
  permission). `ContainerId`s are never reused.
- INV-26: block-entity events run in deterministic `(due_tick, BlockPos)` order under a configured per-tick budget, and no
  block-entity work iterates all loaded block entities each tick.

### Gaps
- Depends on unmade decisions: items model, whether chunks live in a SQL table (ADR 0006 proposal) or region files, and
  automation's persistence model.
- No measurement yet of SQLite commit latency, Wasm hook cost, or scheduler throughput. Each stage above should add a
  benchmark (`performance-profiling` skill) before the numbers become config defaults.
