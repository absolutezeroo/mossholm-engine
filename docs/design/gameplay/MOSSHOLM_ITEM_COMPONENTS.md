# MOSSHOLM — ITEM COMPONENTS

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

`durability.mends` generates repairs that preserve mod data. `at_end` governs the last use, `cooldown` controls the wait after use and `holds` describes internal storage. Machines use `fuel`. Buckets use `pours`. Check the block’s `worked` component when a tool changes terrain.

## Existing work and plans

C1–C3 cover tool use, descriptions and buckets. C4–C8 already plan equipment, specialized bags, strikes, projectiles and upgrades. Treat the corresponding checks as future acceptance tests. Keep repairable tools under `durability`.

**Top-level fields** — `stack`, `durability`, `places`, `tool`, `consumed`, `cooldown`, `holds`, `lies`, `fuel`, `pours`, `spares_blocks`, `tags`

## Design proposals

### I1 · Forecast stack overflow before an upgrade

Calculate additional slots required in each inventory, bag and chest under the incoming pack. Respect slot restrictions. Let the world owner review overflow without discarding anything.

**Acceptance test.** Lower a limit from 64 to 16 in a full inventory containing 33 units in one slot. Report two extra slots and preserve all data. Repeat with stacks that carry different metadata.

### I2 · Explain why stacks stay separate

Reuse the server’s merge decision to give a public reason on demand. Distinguish capacity, wear, contained items and incompatible data. Keep private details with the owning mod.

**Acceptance test.** Two identical-looking items carry different private keys. Show a meaningful refusal without exposing either key in client text or logs. Compatible stacks should still merge as before.

## Follow a tool through its lifetime

Repair a worn pickaxe carrying mod data, transfer it to a chest and reopen the world. Compare wear, name and stored data. Test a pristine tool and an invalid ingredient. Every refusal should leave quantities unchanged.

- Load legacy pickaxes and apples and compare their values, behavior and presentation.
- Switch slots during a charged attack. The newly selected item must pay no cost.
- Refuse a protected edit without wear. Have two players target one transformation and verify a single charge.
- Remove boots during a potion effect and retain the potion’s contribution.
- Partially transfer a full quiver, reconnect and reconcile quantities and data.
- Exercise the last use with a full inventory. Resolve returns before charging.
- Remove support under 10,000 resting stacks and measure wake-ups, tick time and recovery.

## Sources

- [docs/pack-reference/items.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/items.md)
- [docs/specs/item-components.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/item-components.md)
- [docs/pack-reference/recipes.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/recipes.md)
- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/script-api/README.md)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
