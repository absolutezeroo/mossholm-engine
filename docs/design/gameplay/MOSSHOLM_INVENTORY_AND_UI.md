# MOSSHOLM — INVENTORY AND UI

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

The schema supports `Player`, `Block` and `Grid`. The server opens each session and validates requests. Packs declare slots, values and actions. Layouts use `visible_if` and `enabled_if`. Hiding a widget still leaves its data on the client. Keep private values on the server.

## Existing work and plans

The U stages and S6 cover layouts, bindings and server actions. Quick stacking, favorites and reservations were already proposed. Keep personal crafting grids tied to their sessions. Shared machines draw stacks from block storage.

## Design proposals

### U1 · Check layouts across languages and window sizes

Capture screens with 40-character labels, large text, small windows and keyboard input. Flag clipped rectangles, inaccessible controls and overlapping values. Reserve hover text for secondary details.

**Acceptance test.** Open a shop at 1280 × 720 and 1920 × 1080 across supported scales. Keep price, quantity, total and action visible. Reach every active control by keyboard and restore focus after closing a dialog.

### U2 · Keep selections stable during list updates

Bind each row to a stable offer and revision. Preserve reading position when products or prices change and require a new confirmation. The server should compare the active offer before committing.

**Acceptance test.** Two players inspect the last three offers. One buys while the other confirms. The second player must never buy a replacement row by accident. Reject stale sessions.

## Test a shared shop

Create a shop with three products and a buy button. Close and reopen it with 200 ms of simulated latency. Count debits and deliveries. Disconnect before the reply and check the restored state. Display the server’s decision.

- Take the last stack from a shared chest on the same tick from two clients. Exactly one transfer should succeed.
- Request a grid fill with a full inventory and occupied grid. Compare identifiers before and after refusal.
- Sort a worn tool, a stack carrying metadata and a full bag. Compare contents, wear and ownership.
- Deliver a delayed click after reopening. The previous session must have no effect.
- Check keyboard navigation, help and output readability at several scales.

## Sources

- [docs/pack-reference/screens.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/screens.md)
- [docs/pack-reference/screen-looks.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/screen-looks.md)
- [crates/game_server/src/screens.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/screens.rs)
- [docs/specs/inventory.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/inventory.md)
- [docs/specs/screens.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/screens.md)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
