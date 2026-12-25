---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-08
decision-makers: project owner
consulted: research agents (reports/Item system.md, research_notes/Item system/inventory_persistence.md)
---

# ADR-0024: Inventories authoritative in the ECS, persisted through one ordered item journal (amends ADR 0006)

## Context and problem statement

ADR 0006 (amended to SQLite) requires every item or currency transfer to be one SQL transaction and nothing blocking in the tick, and the `persistence-change` skill says "update the ECS only after commit". Research on documented duplication bugs (Minecraft, OSRS, PocketMine, OpenMU, TrinityCore) shows five root causes, the most frequent being **two durable stores saved at different times** (a chunk saved without the item, or the reverse). A block broken into an item touches the chunk and the inventory at once. SQLite has a single writer, and `BEGIN DEFERRED` transactions that read then write can fail with `SQLITE_BUSY` without retry. We need a persistence model that makes that class impossible by construction, without adding database latency to every player action.

## Decision drivers

- Duplication impossible by construction, not by care.
- No database round trip in the player's feedback loop; nothing blocking in the tick (INV-09).
- Works with one SQLite writer per world (ADR 0006 amendment) and the integrated server (ADR 0018).
- Auditable: every item movement leaves a trace.

## Considered options

1. **Ordered item journal**: the ECS is authoritative; every item operation is validated and applied in tick order, and the operations of a tick are committed together, in order, by one writer.
2. **Commit then apply**: each operation waits for its SQL commit before changing the ECS (current skill rule).
3. **Periodic snapshot only** (TrinityCore-style dirty state saved every N seconds): simple, but inventory and chunk saves can diverge, the exact dupe class to avoid.

## Decision

Chosen option: **1**, decided by the project owner on 2026-12-08.

> Summary: in the context of an authoritative server persisting items and chunks in one SQLite file per world, facing duplication bugs caused by stores saved at different times, we decided for ECS-authoritative inventories persisted through one ordered journal committed per tick by a single writer, together with chunk edits, to make the database always a consistent prefix of the game's history, accepting that a power cut can lose the last committed-but-unsynced ticks (never duplicate).

**Operations.** Every change to items (move, split, merge, pick up, drop, craft, break-a-block-into-an-item, trade, tool broken) is an `ItemOp` produced by **one server system** that validates it against the ECS, applies it, and appends it to the tick's journal. `ItemId`s are allocated in memory from blocks reserved by a committed transaction (hi/lo), so ids never repeat after a crash.

**Writer.** A single writer thread (off the tick, INV-09) receives each tick's journal through a channel and commits it in **one `BEGIN IMMEDIATE` transaction**, one savepoint per operation. Each statement re-checks what the operation expects (`WHERE item_id = ? AND location = ? AND quantity = ?`, then `rows_affected == 1`) and appends rows to an append-only `item_events` ledger. **Chunk edits that grant or consume items** (`chunk_edits` journal rows, `reports/Block system.md`) travel in the **same stream and the same transaction** as the item operation. The database is therefore always a consistent prefix of server history.

**Failure policy.** A statement whose expectation fails means the ECS and the database diverged, a bug: the writer stops committing, the server stops accepting item operations and logs the operation; it never repairs silently. A crash loses at most the ticks not yet committed, for items and chunks alike. `synchronous=NORMAL` in WAL mode is acceptable because it can only shorten the durable prefix after a power cut (to confirm with a power-cut test before release); `FULL` stays available as a setting.

**High-frequency state.** Tool durability lives in the ECS and is saved with the periodic snapshot; only "tool broke" goes through the journal. Player position and other non-item state keep ADR 0006's write-behind.

**Schema (sketch, STRICT tables).** `item(item_id, type_name, quantity, owner_kind, owner_id, slot, data_json)`, `item_events(event_id, tick, op, item_id, from, to, quantity)`, `chunk_edits(world_tick, chunk, local, old_block, new_block)`, `id_blocks(next_hi)`. Exact DDL with the first migration.

**Library.** sqlx **0.9.1** (verified on crates.io, 2026-11-18) with the `sqlite` feature, one writer connection, `begin_with("BEGIN IMMEDIATE")`, `#[sqlx::test]` per test database; the workspace pin (0.8) is updated by the first persistence step.

### Consequences

- Positive: the most common duplication class is impossible; no database latency in gameplay; a complete audit trail; one durability model for items and chunks.
- Negative: the ECS must be the single source of truth for items while running (no second writer anywhere); divergence stops item operations until fixed; a power cut can lose recent progress (never create items).
- For code and agents: new invariants **INV-23** (every item change is one `ItemOp` produced by the single item system and journaled; nothing else writes item tables), **INV-24** (chunk edits that grant or consume items are journaled in the same transaction as the item operation), **INV-25** (item ids are never reused: hi/lo blocks reserved by a committed transaction), **INV-26** (no item data in chunk blobs or mod data), **INV-27** (an entity that is despawning or disconnecting accepts no item operation). INV-08 is reworded for the journal. The `persistence-change` skill is rewritten for SQLite and this model (its Postgres `FOR UPDATE` examples are removed). ADR 0006 gets a pointer to this record.

### Confirmation

- Tests: model-based property tests on conservation of items over random operation sequences; a differential test comparing the ECS with the database after each tick; kill-the-process crash tests at every step of a commit; scenarios for the five duplication classes (stores at different times, leaving entity, double load, client-computed data, non-atomic UI).
- Measure commit latency per tick on Windows and Linux; reconsider if a tick's journal cannot be committed within the tick budget under load.

## Pros and cons of the options

### 1. Ordered journal (chosen)
- Pro: consistent prefix by construction; no latency for players; full audit.
- Con: a single item system and writer to keep strict; divergence is fatal for item operations.

### 2. Commit then apply
- Pro: the database is always ahead of the game.
- Con: a database round trip in every item action; chunk and item coordination still done by hand.

### 3. Periodic snapshot
- Con: inventory and chunks saved at different times: the main duplication class.

## Open points and references

- Power-cut behaviour of WAL with `synchronous=NORMAL` (prefix property) to confirm by test.
- Sources: `reports/Item system.md`, `research_notes/Item system/inventory_persistence.md` (SQLite documentation, sqlx 0.9 docs, Veloren and AzerothCore persistence, OSRS and PocketMine dupe reports).

## Amendment (2026-12-10): every block edit journaled, chunk blobs as checkpoints

Accepted by the owner on 2026-12-10, from `reports/Persistence.md` (`research_notes/Persistence/save_design.md`, `storage_technology.md`, `codebase_map.md`).

- **Every block edit is a `chunk_edits` row** (position, new block, the chunk's revision), written in the tick's transaction with the item operations of that tick, not only the edits that grant or consume items. As first written, `chunk_edits` rows committed before the chunk blob was saved, so a load had to replay them anyway; making it general means that after any crash the whole world, blocks and items, is a consistent prefix of history.
- **Chunk blobs are checkpoints** that compact the journal: loading a chunk = its latest blob + the newer `chunk_edits` rows; a checkpoint write deletes the rows it covers in the same transaction.
- **A chunk unloads only after the writer has confirmed its latest revision**, and a chunk requested while its save is pending is served from the pending-save map, never reloaded from an older row (a stale reload would duplicate mined blocks). The bytes saved are the ones already encoded for the network: no second encode in the tick.
- Journals are ordered by an autoincrement, never by the tick (the tick restarts at 0 on every start).

## Amendment (2026-12-11): players in the same transaction (step S4c)

From step S4c (`reports/Player persistence S4c.md`), players' rows (new players, joins, saves of position and movement mode) ride the same `CommitTick` transaction as the tick's chunk edits, so the item rows of I2 join a transaction that already orders chunks and players. A player row holds no transferable value (INV-29): items stay in the item tables.

## Amendment (2026-12-23): a commit the disk refused is tried again before the journal stops

Proposed, from the audit of 2026-12-23. The failure policy above stops the journal at the first failed commit, whatever failed. It is meant for a divergence, which no second attempt can repair; but a full disk, a lock held by another program (an antivirus, a backup) or a refused write also stopped the saves of a healthy world for the rest of the run.

- **The same batch is tried again** for `db_commit_retry_ms` (default 10 s) when SQLite answered `BUSY`, `IOERR` or `FULL`, never after a failed sync. Nothing overtakes it: the writer serves one request at a time. The database stays a prefix of the game's history.
- **Any other failure, or one that lasts, stops the journal as before.** The ticks queued during the attempts are lost with the failed one, hence the short default.
- **The players are told** (`WorldToClient::SavesStopped`, protocol v15): their edits were refused without a reason, and they went on playing for nothing.

## Amendment (2026-12-25): the item tables, without savepoints

Proposed, from step I2.

- **No savepoint per operation.** A tick that fails is rolled back whole (the rule every other part of the tick follows), so a savepoint would have nothing to keep.
- **Seven operations**: create, destroy, move, split, merge, swap, add (new items into a stack that exists). A swap parks one stack at slot -1 inside its transaction, since a slot never holds two.
- **The ledger** also records the type on the rows that make a stack, and a stack's deltas add up to what it holds.
- **Ids** are reserved by their own request, `ReserveItemIds`, in `id_blocks`.

