---
name: persistence-change
description: Describes step by step any change to the MMO's persistence, including new sqlx migrations (never modify a committed migration), compile-time checked queries and the .sqlx offline cache, transactional anti-duplication item and currency operations (row locks, item_events audit, idempotency key), write-behind of positions and stats, saving modified chunks, the async bridge between the Bevy tick and the database, and concurrency tests. Use when touching crates/game_persistence, the SQL schema, a table, a query, the inventory in the database, a trade, the auction house, character or world saving or loading, or when investigating item duplication or loss.
---

# Changing persistence

Reference decision: `docs/adr/0006-persistence.md` (PostgreSQL via sqlx proposed, SQLite possible: **check which one was accepted** before writing engine-specific SQL). Local rules: `crates/game_persistence/AGENTS.md`.

## 1. Classify the data

| Data type | When to write it | How |
|---|---|---|
| Item or currency transfer (trade, sale, consuming craft, mail, pickup) | **immediately** | one transaction, locks, audit |
| Position, stats, non-transactional inventory snapshot | write-behind: every 30 to 120 s, plus on disconnect or zone change | async batch |
| Modified chunk | marked dirty, written periodically and on unload | zstd blob (ADR 0005 format) |
| NPCs, mobs, regenerable simulation state | never | regenerated |

Items on the ground are SQL rows, **not** data in a chunk blob. Otherwise, a crash between saving the chunk and saving the player duplicates or loses the item.

## 2. Adding a migration

1. `cd crates/game_persistence && sqlx migrate add -r <verb_object>`. This creates `migrations/<timestamp>_<name>.up.sql` and `.down.sql`.
2. **Never modify an already committed migration**, even for a typo: write a new one. The Claude `protect-files` hook blocks it. Other agents must follow the same rule.
3. The `up` is idempotent when reasonable (`IF NOT EXISTS`). The `down` exactly undoes the `up`.
4. Destructive change (dropping or renaming a column) in two steps: add and migrate the data first, drop in a later migration, once the code is deployed.
5. Constraints in the database rather than only in code: `NOT NULL`, `CHECK (quantity > 0)`, foreign keys, `UNIQUE (item_id)`.
6. Apply locally (command subject to confirmation): `sqlx migrate run`, then `sqlx migrate revert` and `run` again, to test the `down`.

## 3. Queries

- `sqlx::query!` / `query_as!` check the SQL at compile time against a database. CI compiles with `SQLX_OFFLINE=true`: after each query addition or change, run
  ```sh
  cargo sqlx prepare --workspace     # updates .sqlx/ (to be committed)
  ```
  Otherwise CI fails with a query-not-found-in-cache error.
- Always bound parameters (`$1`, `?`). Never `format!` to build SQL.
- Pagination and `LIMIT` on every query driven by a player action.

## 4. Transactional item operation (template)

Example: transfer `item_id` from `from` to `to`. Postgres syntax; under SQLite, `BEGIN IMMEDIATE` and no `FOR UPDATE`.

```rust
pub async fn transfer_item(
    pool: &PgPool, op: OperationId, item: ItemId, from: CharacterId, to: CharacterId,
) -> Result<TransferOutcome, PersistenceError> {
    let mut tx = pool.begin().await?;

    // 1. Idempotency: if this operation was already applied, do nothing again.
    if sqlx::query_scalar!("SELECT 1 FROM applied_operations WHERE op_id = $1", op.0)
        .fetch_optional(&mut *tx).await?.is_some()
    {
        return Ok(TransferOutcome::AlreadyApplied);
    }
    // 2. Lock + ownership check in the SAME transaction.
    let owner = sqlx::query_scalar!("SELECT owner_id FROM items WHERE item_id = $1 FOR UPDATE", item.0)
        .fetch_optional(&mut *tx).await?
        .ok_or(PersistenceError::UnknownItem)?;
    if owner != from.0 { return Err(PersistenceError::NotOwner); }
    // 3. Write + audit + idempotency marker.
    sqlx::query!("UPDATE items SET owner_id = $1 WHERE item_id = $2", to.0, item.0).execute(&mut *tx).await?;
    sqlx::query!("INSERT INTO item_events (op_id, item_id, from_id, to_id, kind) VALUES ($1,$2,$3,$4,'transfer')",
                 op.0, item.0, from.0, to.0).execute(&mut *tx).await?;
    sqlx::query!("INSERT INTO applied_operations (op_id) VALUES ($1)", op.0).execute(&mut *tx).await?;

    tx.commit().await?;            // a drop without commit = automatic rollback
    Ok(TransferOutcome::Done)
}
```

Rules:
- **One** transaction covers the check **and** the write. A check done outside the transaction (or in the ECS state) followed later by a write is a race condition, hence a dupe.
- Always lock rows in the same order (for example by ascending `item_id`) to avoid deadlocks during multi-item trades.
- Currency: integer (`BIGINT`, smallest unit), `CHECK (balance >= 0)`.
- The server's ECS state is updated **only after** the successful commit (the result comes back through a channel).

## 5. Bridge between the tick and the database

- `game_server` sends a command (`PersistenceCommand::TransferItem { op, … , reply }`) over a bounded channel (flume) to a tokio task. It **never** calls `block_on` in a Bevy system.
- The response comes back through another channel, drained once per tick, which applies the effect to the ECS or notifies the client.
- Full channel: refuse the action ("server busy") rather than block or accumulate without limit.
- Write-behind: a system periodically collects dirty entities and sends a batch. The task writes in one transaction per batch.

## 6. Tests (mandatory)

- `#[sqlx::test]` provides an isolated test database per test, with migrations applied (check the configuration for the chosen engine).
- For each item operation:
  - nominal case;
  - not the owner, unknown item, invalid quantity;
  - **replay** of the same `OperationId`, which must produce no double effect;
  - **concurrency**: two simultaneous transfers of the same item to two recipients (`tokio::join!`), exactly one success, and the audit contains a single row;
  - **atomicity**: an error injected between two writes leaves no partial change.
- Migrations: `up`, then `down`, then `up` on an empty database, in CI if possible.

```sh
cargo nextest run -p game_persistence
cargo sqlx prepare --workspace --check     # the .sqlx cache is up to date
```

## Pitfalls

- Fixing a committed migration "because it is only in dev": already migrated databases diverge.
- Forgetting `cargo sqlx prepare`: CI breaks in offline mode.
- Two separate saves (removal from A, then addition to B): a crash between the two creates a dupe or a loss.
- Checking ownership in the ECS then writing to the database without re-checking: race condition.
- Currency as `f64`: exploitable rounding errors.
- Calling the database from a tick system: a frozen tick for the whole server.
- Logging a password hash or a token at `info` level.
