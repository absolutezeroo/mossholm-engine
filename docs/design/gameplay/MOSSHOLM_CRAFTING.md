# MOSSHOLM — CRAFTING

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

Use `pattern` with `keys` for shaped recipes and `takes` for unordered ingredients. Match the station category in `at` with the slot group’s `makes`. Grids craft immediately. A block with `works` uses block slots and may specify `fuel` and `takes_s`. The first output is guaranteed. Other outputs can use `chance` in thousandths.

## Existing work and plans

L3 and L4 cover recipes and machines. `replaces` removes or replaces recipes. `wears` consumes tool uses. `keeps_data` transfers one ingredient’s data to the first result. `mends` supports repairs. Keep conflicting recipes in regression coverage.

## Design proposals

### C1 · Find profitable conversion loops

Build an offline graph by station category. Check short cycles with guaranteed outputs first. Account for fuel, mold wear and by-products. Separate probabilistic cycles, allow intentional profits and mark unresolved external costs as uncertain.

**Acceptance test.** One ingot yields nine nuggets and eight nuggets yield an ingot. Report both recipes and the one-nugget gain. Requiring nine should clear the warning.

### C2 · Compare reachable production chains

Start with pack-defined initial resources and available stations. Compare which products are reachable before and after an update. Identify the first missing dependency. Mark unknown Luau supplies as unresolved.

**Acceptance test.** Replace the only plank recipe. Identify the break and affected downstream products. Add another wood species accepted by the tag and verify that the products become reachable again.

## Check a crafting station

Verify these pack identifiers before using this example from the original guide.

```ron
(
    at: ["mossholm_survival:crafting"],
    pattern: ["PPP", " S ", " S "],
    keys: {
        "P": (item: "#mossholm_survival:planks"),
        "S": (item: "mossholm_survival:stick"),
    },
    gives: [(item: "mossholm_survival:wooden_pickaxe")],
    group: "tools",
)
```

For a shapeless variant, replace both `pattern` and `keys` with `takes`. When a broad tag overlaps a specific species, test both placement orders.

- Request eight crafts with room for three. Reconcile ingredients, returned containers and outputs.
- Change a dependency that supplies overlapping tags. Compare client previews with server results.
- Close a populated grid, die and reconnect. Every stack should have one owner.
- Try the last tool use with a full output slot. A failed craft should consume nothing.
- Compare identical furnaces over equal intervals with one unloaded. Record fuel, outputs and remaining time. Fill the output just before completion.

## Sources

- [docs/pack-reference/recipes.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/recipes.md)
- [docs/pack-reference/recipe_kinds.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/recipe_kinds.md)
- [docs/specs/items-in-the-world.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/items-in-the-world.md)
- [crates/game_content/src/recipes/fits.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_content/src/recipes/fits.rs)
- [crates/game_server/src/inventory/actions/crafting.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/inventory/actions/crafting.rs)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
