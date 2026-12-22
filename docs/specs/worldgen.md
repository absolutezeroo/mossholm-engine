# Modular land, rivers and lakes: plan

**Status: the owner found the plan good on 2026-12-22 and asked for a map preview when creating a world (step G2). G0 is under way. Continents' size is chosen on pictures at G1.**

The owner asked for rivers, and for world generation to be entirely modular. Today biomes, trees, caves and fluids are pack data, but the land's shape is engine code, and a mod can add only biomes and features. Rivers added now would be one more fixed step, so both are planned together.

Sources, in `research_notes/Rivers and modular world generation/`: `modular_architectures.md`, `river_algorithms.md`, `rivers_in_blocks_and_design.md`, `evaluation_and_tools.md`, `our_generator_audit.md`. Earlier report: `reports/Voxel procedural generation design.md`.

## What the research found

- **The shipped land cannot carry rivers.** Half the land is within 77 blocks of sea-level water, in about 39,000 separate ponds (prototype, two seeds); the longest possible river is about 1 km. With `continentalness.period` at 16,384 instead of 1,024, basins reach 65 to 75 km² and rivers 19 to 24 km. `worldmap` on the real generator shows the same: `continents_now_and_16384.png` in the notes, 16 km wide, seed 42, today on the left.
- **Descending water can be generated at rest** with the flow rules as they are: 1,000 of 1,000 generated rivers had nothing left to flow in a Python port of `FlowRules::step`. The Rust rules have not been run on them yet.
- **All of the land's shape goes through one function** (`ColumnSampler::sample`). A carve applied there reaches tops, caves, features, light and far tiles. Water has no such point: about ten places assume the single sea level.
- **A fixed list of 2D building blocks is enough and stays fast** (estimated +2 to 7 % on the 2D stage when evaluated in batches). A free 3D graph would lose the proofs that skip uniform chunks, and Minecraft's own format broke in its last three versions.
- **The generator already wastes work**: each of about 280 feature candidates per chunk column computes the whole land shape (13 noise octaves) to read a biome that needs 6.

## Decisions proposed

### Land as data

1. **Fields.** A pack names 2D fields built from a closed list of nodes: noise, constant, sum, product, min, max, abs, clamp, spline, mix. No scripts, no 3D graph.
2. **Slots.** The engine reads `height`, `amplitude` and `overhang` (one 3D noise), and the climate. Each slot declares a range, clamped by the engine, so every chunk proof holds whatever a pack writes.
3. **Biomes may shape the land**: an offset whose weight fades with climate distance. No seam and no neighbouring column read. The surface border stays sharp.
4. **Mods add, they do not overwrite**: contributions `Scale`, `Add`, `Raise`, `Lower`, each with a mask, applied in fixed phases and sorted by name. Load order never changes a world. Replacing a field needs a declared dependency on its owner; two unrelated replacements are refused, naming both, as placements are today.
5. **Everything else opens to mods too**: surface rules (height, slope, depth, shore), caves, the sea, and water courses.
6. **Cost is known at load**: noise octaves per column, with a warning then a refusal. The limits come from the benchmark of step M1.
7. **Biomes are named**, and a per-column query gives biome, climate, estimated height and water without generating a chunk (needed by the sky and weather work).

### Rivers and lakes

8. **One global pass at start** (ADR 0016 stands in principle): a node every 64 blocks, true sea told apart from ponds, a flood that carves its way out of hollows, then accumulation. Expected about 1 s; Rust is unmeasured. Recomputed at each start, with only a fingerprint stored.
9. **The land is blended to the river, raised as well as cut.** Cutting only leaves water above the ground on about 27 % of the course.
10. **Flat reaches joined by ramps and falls**, written already settled. A ramp is one block down over up to 8 blocks. INV-33 (generated fluid is still) is unchanged.
11. **Size follows the catchment**: brook 2-3 wide, stream 4-7, river 8-16, great river 20-32. Curves, valley profiles, spacing, fluid, bed and bank blocks are data, so a dry or molten course is a pack's choice.
12. **Lakes are the hollows that are not carved out**, bounded by a cut depth and an area.
13. **Engine names**: `course`, `basin`, `reach`; game words stay in packs.

Both need ADR amendments (0015: public fields; 0016: points 8 to 10; 0047: a water level per column), written as Proposed with the step that needs them.

## Steps

Each step: failure modes as tests first, checks scoped to the crates touched, docs, one landing. Pictures go to the owner at the steps marked **look**.

| Step | Content | Done when |
|---|---|---|
| G0 | Biome-only path for feature candidates, with its work counter; the whole world drawn from estimates by the generator itself (`overview`), used by `worldmap` (65,536 exact columns take 77 s today) and by G2; `cargo xtask world-report` (before and after sheets, cross-sections, metrics, cost) | goldens unchanged; cold chunk measured before and after |
| G1 **look** | Continents and a true sea: settings only, several sizes on one sheet | the owner picks a size |
| G2 **look** | A map of the future world on the New world screen (asked by the owner): the same picture as `worldmap`'s height layer, redrawn when the seed changes, a button for another world, two zooms | the world created is the world shown; drawn off the frame loop; the client still never generates (INV-21): the `game` binary draws and hands the screen pixels |
| M1 | Fields and slots; the shipped land rewritten with them | same bytes as before; at most 1.10 × today's time. **If either fails, stop**: keep the pipeline and add parameters instead |
| M2 | Mod fragments: fields, contributions, replacement, biome shapes; defects below fixed | two test mods give the same world in any load order; conflicts named |
| M3 | Surface rules as data | shipped surface unchanged; one test pack with slope and height rules |
| R1 **look** | The global pass, drawn on maps only | no cycle, no dead end, levels never rise downstream; same bytes on two runs; start cost measured |
| R2 | A water level per column in place of the single sea level: caves' seals, features, spawn, far tiles, pools | goldens unchanged with no course |
| R3 **look** | Courses in the world: land blend, reaches, ramps, falls, mouths | Rust proptest: no generated cell can flow, across chunk borders; caves never open a bed; no tree in the water; nobody spawns in it |
| R4 **look** | Lakes, meanders, valley profiles, banks | world-report bands accepted by the owner |
| M4 | Courses, sea and caves open to mod fragments; dry and molten courses in a test pack | a mod changes them without engine code |
| E | `perf gate`, start time in solo, far view; docs closed | owner's flight in game |

G2's empty seed field: the binary draws a random seed and shows its map, and that seed is the one created. The preview shows land, sea and later the courses and lakes; never caves or anything a player should discover. Multiplayer has no preview: the seed stays on the server.

G1 comes early because it is the largest visible change and rivers need it. M1 to M3 come before the courses so that courses are data from their first version.

## Defects to fix on the way

| Defect | Step |
|---|---|
| A mod's biome inside a shipped climate box never appears (ties go to the first listed) | M2 |
| Extreme spline values may pass the bounds check in release builds | M1 |
| A land out of the world's height is refused only after `world.ron` is written, leaving a world that cannot open | M1 |
| `content-report` and `worldmap` never merge mods' fragments | G0 |
| Any change of the game pack's `worldgen.ron` refuses every existing world, though each keeps its own copy | M2, with the format change |

## Taken by default, revisable

- The world's edge is sea.
- Flat reaches are still water; a drawn drift can come later on the client.
- A ramp damaged by a player does not heal by itself.
- Existing worlds are refused when the format or the land changes (the game is unreleased).
- Two mods replacing the whole land do not combine yet.
- No floating islands in this plan; the format leaves room for them.

## Risks

- The platform could grow before the land is good: hence the stop rule of M1 and the early G1.
- `worldgen-surface-cold` is already over its budget (1.5 ms, debt accepted at 2.1). G0 is expected to help; nothing proves yet that it is enough.
- Not prototyped: valley blending, meanders, lake outlines, cost per chunk.
- Generated chunks are never scanned for owed flow, so a mistake would stay silent until an edit: the proptest of R3 comes before the content.
- Breaking a bank wets at most 7 cells on flat ground but follows a steep slope to its foot, and a reach never drains.
