# MOSSHOLM — LUAU

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

API 0.13.0 provides `transactions.open` and `transactions.on_ended`. Open an explicit transaction, check `done` before announcing success and inspect `why` on failure. One call can group items, containers, fluids, blocks and their data. Storage writes, timers and intermod messages follow the outcome. Ordinary commands outside a transaction have different refusal semantics.

## Existing work and plans

Stages 3 and 4 of the mod data plan cover `mods.send`, `mods.read`, networks, exchanges, profiling, migrations and examples. Use `/scripts profile`, `storage.on_upgrade` and `cargo xtask mod-test examples`. The simulator applies only some effects. Keep a real server test. Creature events belong to V8.

### Documented modules

`blocks`, `players`, `items`, `containers`, `fluids`, `recipes`, `ground`, `storage`, `particles`, `sounds`, `time`, `weather`, `timers`, `areas`, `screens`, `gauges`, `statuses`, `harms`, `commands`, `server`, `networks`, `transactions`, `mods`, `modes`, `emotes`

### Server transaction example

Use a valid player, registered item IDs and a server-validated price. Allow one outstanding purchase per player with this tag.

```lua
transactions.open("purchase", player)
items.take(player, currency, price)
items.give(player, product, 1)
```

Match completion to player and tag. Distinguish simultaneous requests with separate identifiers.

## Design proposals

### L1 · Negotiate a contract between mods

Declare the capability’s major version, message schema, response and units. Start with a convention over `mods.send`. Explain mismatches when disabling an integration. `mods.has` checks presence alone.

**Acceptance test.** Connect a version-one bank and shop, then upgrade the bank to a different currency unit. Reject implicit conversion. When the bank is absent, disable only bank payments. Test a late reply.

### L2 · Trace message cascades across packs

In a test environment, associate each message with its root event and count indirect replies by pack over multiple ticks. Identify the cycle before setting quotas. Distinguish periodic events from an unchanged message that keeps circulating.

**Acceptance test.** A counter sends its value to a display that echoes every update. Show the route and volume. Suppress unchanged replies and verify that the counter settles and queues drain.

## Test a purchase under contention

Have two players buy the same item. Repeat a request after losing its reply. Atomic execution of one call cannot deduplicate separate calls. Use the original guide’s receipt design keyed by buyer, request and payload. Reopen after saving and distinguish business refusals from script overload.

| Case | Expected outcome |
|---|---|
| Insufficient funds | No reward |
| Inventory full after payment calculation | No debit if the full reward cannot fit |
| Two buyers for one unit | Exactly one confirmed purchase |
| Screen closed mid-purchase | The outcome remains available after reconnecting |
| Delayed or stopped script | Success appears only after confirmation |

## Sources

- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/script-api/README.md)
- [docs/specs/mod-data.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/mod-data.md)
- [docs/specs/scripting.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/scripting.md)
- [crates/game_server/src/scripts/run.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/scripts/run.rs)
- [crates/game_server/tests/connection/scripts.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/tests/connection/scripts.rs)
- [crates/game_server/examples/mod_test.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/examples/mod_test.rs)
- [crates/game_content/src/blocks/packs.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_content/src/blocks/packs.rs)
- [docs/pack-reference/pack.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/pack.md)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
