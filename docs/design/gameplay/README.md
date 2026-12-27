# MOSSHOLM — GAMEPLAY SYSTEMS

27 December 2026 · [Revision 51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Luau API 0.13.0

## Start with a world upgrade

Use a copy of a world with a multi-state door, a full tank, a full chest, a worn pickaxe and a recipe supplied by another pack. Keep the seed and both sets of pack versions.

| Order | Proposals | Decision |
|---|---|---|
| 1 | B1, I1, C2 | Compare block states, stacks and reachable recipes offline. Hold automatic migration while potential losses remain unexplained |
| 2 | C1, D1, D2 | Compare crafting gains and loot yields. Ask the pack author to classify intentional gains |
| 3 | L1, L2, U2 | Link a bank to a shop, change an offer and interrupt payment. Charge only for the confirmed offer |
| 4 | A1, A2 | Test crowded herds and crossing prey. Require reproducible evidence before changing decisions |
| 5 | I2, U1, V1, V2, S1, S2, P1, P2 | Check feedback under load and retain measurable improvements |

## Guides

The two proposals per guide are design options. Their IDs match the French edition. The examples, budgets and load targets are for testing. This review used the linked sources, plans and pack schemas at the pinned revision. No engine build or gameplay tests were run. Private branches and external plans were outside scope.

Keep Luau on the server. Use RON and native client capabilities for presentation. Send only the results needed by the client. Extend existing diagnostics before adding a new command.

| Guide | First proposal | Second proposal |
|---|---|---|
| [BLOCK COMPONENTS](MOSSHOLM_BLOCK_COMPONENTS.md) | B1 · Compare block definitions across releases | B2 · Find circuits with no usable destination |
| [ITEM COMPONENTS](MOSSHOLM_ITEM_COMPONENTS.md) | I1 · Forecast stack overflow before an upgrade | I2 · Explain why stacks stay separate |
| [CRAFTING](MOSSHOLM_CRAFTING.md) | C1 · Find profitable conversion loops | C2 · Compare reachable production chains |
| [LOOT](MOSSHOLM_LOOT.md) | D1 · Calculate the probability of an empty reward | D2 · Compare reward yields between pack versions |
| [INVENTORY AND UI](MOSSHOLM_INVENTORY_AND_UI.md) | U1 · Check layouts across languages and window sizes | U2 · Keep selections stable during list updates |
| [LUAU](MOSSHOLM_LUAU.md) | L1 · Negotiate a contract between mods | L2 · Trace message cascades across packs |
| [AUDIO](MOSSHOLM_AUDIO.md) | S1 · Check subtitle coverage after pack resolution | S2 · Mix continuous machinery by local activity |
| [PARTICLES](MOSSHOLM_PARTICLES.md) | P1 · Compare replacement effects automatically | P2 · Share capacity among sources in the same class |
| [SURVIVAL](MOSSHOLM_SURVIVAL.md) | V1 · Detect oscillation between gauges and statuses | V2 · Explain a death from recent effective changes |
| [ANIMAL AI](MOSSHOLM_ANIMAL_AI.md) | A1 · Measure who receives alerts in dense groups | A2 · Keep a prey target throughout a sequence |

## Measurement protocol

Record commit, pack versions, seed, hardware and settings. Warm up before three equal runs with and without the change. Report individual results, median and relevant p95 and p99 timings. Count completed actions and time to return to idle. A growing queue prevents a claim of improved throughput.
