# MOSSHOLM — BLOCK COMPONENTS

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

A temple door needs consistent collision across its cells. A crystal needs the right force for its target. Use `lift` for a body inside a cell and `field` for dropped stacks at a distance. Fields reach through walls, while stacks still collide with them. Test two opposing crystals before tuning strength.

## Existing work and plans

K27–K32 cover fields, load, sensors, structures, transfers and tanks. Reuse `senses`, `matches`, `gathers`, `throws`, `reservoir`, `draws` and `drains`. Server scripts can query `blocks.origin` and `blocks.properties`. K33–K36 already address shafts, a lock, construction assistance and extended sensing. The lock has an example pack.

### All 56 documented components

- **Placement and assembly** — `orientable`, `half`, `mount`, `half_cell`, `replaceable`, `requires_support`, `connects`, `shape`, `support`, `corners`, `swing`, `interact`, `joins`.
- **State and environment** — `connected`, `tapered`, `light`, `sky_cap`, `dampens`, `branching`, `collapse`, `placed`, `fluid`, `holds_fluid`, `falls`, `floodable`, `becomes`, `multi_cell`.
- **Forces and movement** — `pushes`, `push`, `surface`, `climbable`, `drag`, `carries`, `lift`, `field`.
- **Reactions and sensing** — `responds`, `timed`, `spreads`, `signal`, `senses`, `matches`, `network`, `hurts`, `cushions`, `destroys_items`, `leads_to`.
- **Scripts, storage and processing** — `script`, `container`, `opens`, `keeps_data`, `works`, `gathers`, `throws`, `reservoir`, `draws`, `drains`, `worked`.

## Design proposals

### B1 · Compare block definitions across releases

Extend `content-report` with an offline comparison that maps old states by property name and alias. Distinguish equivalent states, changed collision, reduced capacity and missing states. Ignore purely visual changes in this report.

**Acceptance test.** Rename a door property with an alias and shrink a full tank from 8,000 to 4,000 units. The door should resolve and the report should flag 4,000 units at risk without writing to the world.

### B2 · Find circuits with no usable destination

On request, follow permitted faces through loaded cells. Report loops without an outlet, mark unloaded boundaries as unknown and disclose when the traversal limit stops the analysis.

**Acceptance test.** Close an eight-pipe loop, attach a tank, then block its inlet. Distinguish a loop, a reachable outlet and a blocked outlet. Sleeping pipes should stay asleep during inspection.

## Exercise a working circuit

Run 1,000 then 10,000 pipes at rest and under load. Stop the pump and reload a chunk containing the junction. Compare total volume in a closed circuit with no renewable source. Account for world sources at conversion. Record transfers, wake-ups and p99 tick time.

| Build | Components | Check |
|---|---|---|
| Temple door | `multi_cell`, `orientable`, `interact`, `signal`, `shape` permutations | Open from either half and check both collisions |
| Pulse counter | `signal`, integer 0–15, two flags | A sustained input counts once. A side input resets it |
| Lamp | `signal`, boolean, `light` permutation | Cutting power restores the initial light level |
| Crystal | `lift`, `light`, state switches | Check bodies separately from stacks affected by `field` |
| Conveyor | `orientable`, `carries` | Rotate it at a chunk boundary |
| Growing plant | `requires_support`, `timed`, `shape` permutations | Reload mid-growth |

## Sources

- [docs/pack-reference/blocks.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/blocks.md)
- [docs/specs/block-mechanisms.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/block-mechanisms.md)
- [crates/game_server/src/edit/frame/reservoirs/tests.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/edit/frame/reservoirs/tests.rs)
- [docs/pack-reference/structures.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/structures.md)
- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/script-api/README.md)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
