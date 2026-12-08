# game_persistence: local rules

Accounts, characters, items, currency and modified chunks. A mistake here duplicates or loses items, permanently. Database choice: ADR 0006 (status Proposed).

- **Migrations** (`migrations/`):
  - create them with `sqlx migrate add -r <name>`;
  - a committed migration is considered applied: never modify it, add a new one (the Claude hook blocks this, other agents must follow the same rule);
  - every migration has its `down`, tested.
- **Every operation that changes the owner of an item or currency fits in a single transaction**:
  - serialize the write: SQLite has no row lock (ADR 0006, amendment of 2026-12-08), so all writes go through the single write connection, or a `BEGIN IMMEDIATE` transaction;
  - check ownership and quantities;
  - write the move and an audit row in `item_events`;
  - commit.
  - Never write in two steps.
- Each item has a unique, stable `ItemId`. Trades carry an idempotency key, so that a replayed message does not execute the trade twice.
- Called from the server via channels to tokio tasks, **never** from a Bevy system in the tick.
- `sqlx::query!` queries: CI compiles with `SQLX_OFFLINE=true`, so `.sqlx/` must be regenerated with `cargo sqlx prepare --workspace` after every query change.
- No SQL built by string concatenation. Always bound parameters.
- Concurrency tests are mandatory for item operations: two simultaneous trades on the same item yield exactly one success.

Procedure: skill `persistence-change`.
