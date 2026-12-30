# MOSSHOLM — LOOT

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

A block or a nested table may reference `crafting/loot/`. Independent entries can succeed together. `chance` ranges from 1 to 1,000 in thousandths. Use `one_of` for an exclusive weighted choice. `count` can repeat draws. Cause, tool, biome and state may filter entries.

## Existing work and plans

L2 covers causes and tables. `LootEntry` already supports the weighted choice requested earlier. Keep single-payout and recovery tests. Creature deaths depend on V6. Count a chest’s contents separately from the block reward.

### Weighted entry

```ron
(one_of: [
    (item: "mymod:seed", weight: 3),
    (item: "mymod:gem", count: (1, 2)),
]),
```

The entry selects a seed or a gem. The gem quantity is drawn separately.

## Design proposals

### D1 · Calculate the probability of an empty reward

For a fixed context, compute expected counts per item and the probability of no reward offline. Respect `last`, nested tables and exclusive groups. State assumptions and stop exact evaluation at a declared complexity limit.

**Acceptance test.** Two independent entries at 500 per thousand yield 25% empty and 25% double outcomes. A guaranteed exclusive choice between two guaranteed items with weights 3 and 1 yields 75% and 25%, with no empty result.

### D2 · Compare reward yields between pack versions

Report expected changes by cause and item per 1,000 identical blocks. Trace shared changes back to the common table. Keep test draws outside the live world.

**Acceptance test.** Raise a shared single-item chance from 50 to 100 per thousand. Each eligible block type should show a change from 50 to 100 expected units per thousand blocks. Include an excluded tool.

## Reconcile drops around a save

Break a full chest near a save, reopen the world and reconcile the block reward, stored contents, pickups and documented population-limit losses. Test below the limit before reaching it. Investigate every unexplained difference.

| Cause | Test | Expected decision |
|---|---|---|
| `broken` | Mine with and without the required tool | Use the tool observed by the server |
| `unsupported` | Remove plant support | Apply the indirect-removal rule |
| `washed` | Flood a plant | Do not also pay mining loot |
| `landed` | Obstruct a falling block | Resolve the landing once |
| `crushed` | Crush a block with a piston | Avoid a second replacement payout |
| Scheduled change | Change state and replace the block | Require an explicit reward trigger where applicable |

## Sources

- [docs/pack-reference/loot.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/loot.md)
- [docs/pack-reference/blocks.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/blocks.md)
- [docs/specs/items-in-the-world.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/items-in-the-world.md)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
