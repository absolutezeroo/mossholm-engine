# Modular land, rivers and lakes: plan

**Status: the owner found the plan good on 2026-12-22. G0 is done. G1 is done: size C, chosen on 2026-12-23 (`continent_sizes.md` in the notes). M1 is done: no block changed, cold chunks 3 to 5 % slower and estimated far tiles 6 % (limit 10 %). M2 is done, with the shipped coasts calmed by a field: 10,200 ponds become 630 and 11,100 islets 500 over the whole world (seed 42, one column in 64). M3 is done; the shipped pack writes no rule yet. R1 is done, drawn on the maps only: `courses_settings.md` in the notes, the owner's look awaited. R2 is done, no block changed. R3 is done (its section below): the owner's look in game awaited. A map preview when creating a world is an idea of the owner's kept for later (see Later).**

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
| G0 | Biome-only path for feature candidates, with its work counter; the whole world drawn from estimates by the generator itself (`overview`), used by `worldmap` (65,536 exact columns take 77 s today); `cargo xtask world-report` (before and after sheets, cross-sections, metrics, cost) | goldens unchanged; cold chunk measured before and after |
| G1 **look** | Continents and a true sea: settings only, several sizes on one sheet | the owner picks a size |
| M1 | Fields and slots; the shipped land rewritten with them | same bytes as before; at most 1.10 × today's time. **If either fails, stop**: keep the pipeline and add parameters instead |
| M2 | Mod fragments: fields, contributions, replacement, biome shapes; defects below fixed | two test mods give the same world in any load order; conflicts named |
| M3 | Surface rules as data | shipped surface unchanged; one test pack with slope and height rules |
| R1 **look** | The global pass, drawn on maps only | no cycle, no dead end, levels never rise downstream; same bytes on two runs; start cost measured |
| R2 | A water level per column in place of the single sea level: caves' seals, features, spawn, far tiles, pools | goldens unchanged with no course |
| R3 **look** | Courses in the world: land blend, reaches, ramps, falls, mouths | Rust proptest: no generated cell can flow, across chunk borders; caves never open a bed; no tree in the water; nobody spawns in it |
| R4a **look** | What courses come from: springs and lakes at their beginnings, fluid over the hollows (the owner's request of 2026-12-23), wider courses | every course begins in a pool or a hollow; nothing generated can flow |
| R4b **look** | Meanders, valley profiles, banks: done in [`geography-2-journey-of-the-river.md`](geography-2-journey-of-the-river.md) (tasks 4, 6 and 9) | its gate B, the owner's |
| R5 **look** | Sea biomes (the owner's requests of 2026-12-23 and 2026-12-24): a biome says how deep it lies; warm, temperate, cold, frozen and deep seas with their own floors, relief and life | the land's biomes unchanged; a mod adds a sea biome without engine code; the owner's look |
| M4 | Every shape of the courses and the caves in `worldgen.ron` (the owner's rule of 2026-12-23: everything goes through the `.ron` files); courses, sea and caves open to mod fragments; dry and molten courses | same bytes as before without the new settings; a mod changes them without engine code |
| E | `perf gate`, start time in solo, far view; docs closed | owner's flight in game |

G1 comes early because it is the largest visible change and rivers need it. M1 to M3 come before the courses so that courses are data from their first version.

## M3: surface rules

Today a column's two surface blocks come from its biome, or from the shore block near the sea. A list of rules is asked first; the biome and the shore stay the answer when no rule applies, so a pack without rules generates as before.

- **A rule** has a name in its pack's namespace, a `priority`, conditions that must all hold, and the blocks it writes: `top`, and `filler` (the biome's when left out).
- **Conditions**, each optional: `biomes` (a list of names), `height` (lowest and highest top of the column), `offset` (a field added to that height, so that a line drawn at an altitude wavers instead of following it exactly), `slope` (lowest and highest rise of the land over one block), `where` (a field above 0).
- **Order**: highest priority first, then by name. The packs' load order has no part in it. A fragment adds rules; one with the name of a rule already there replaces it, two packs replacing one rule are refused.
- **Slope** is read on the 2D height alone (a central difference on both axes, the larger), so a chunk needs a margin of one column on each side and nothing from its neighbours. It is computed only when a rule reads it.
- **One function** answers for chunks, tops, far tiles and features, as today (`layers`), so the far view shows the same snow line.

Failure modes to write as tests first: a rule across a chunk border gives the same block from both sides; a single column equals its chunk's; two load orders give the same world; a rule naming an unknown biome, field or block is refused at its path; the frozen files' goldens hold without rules.

## R3: courses in the world

What the pass found is a tree of straight reaches between nodes; a chunk needs, for each of its columns, a level, a depth and the land around. Three parts, each blind to the others:

- **Shape** (`courses/channel.rs`): the line of a course bends around its nodes. Its width and depth grow from one reach to the next. The land comes to its banks over `blend` blocks, cut or raised; at the sea level it is only cut, or a mouth would build a pier.
- **Levels**: a reach goes down in whole blocks where the land does. `fall_from` blocks or more over 8 make one fall; less makes steps of one block. Around a node everything stands at one level.
- **Rest** (`courses/settle.rs`): from the levels alone, what must be written so that nothing flows. The rule asks how the fluid spreads, so the generator is given the packs' fluid rules.

Settings added to `courses`: `depth`, `bank`, `blend`, `ramp`, `fall_from`. A surface rule may ask the distance to a course (`course`), for its bed and its banks.

Failure modes, each a test: a step cut askew leaves a line of rocks; two chunks disagree along their border; a cave or a feature opens a bed; a feature stands in the fluid; a chunk above the ground but under a course's level is taken for air; a spawn in a course; a course that a far tile shows one sample in three; two courses side by side at two levels.

Seen on the shipped land (seed 42): 22,775 reaches, 63 % of them level, and none goes down by more than 11 blocks over its 64. The courses follow a height without the small relief, so there are ramps nearly everywhere and hardly any fall. More falls is a matter of settings (`fall_from`, or a `course_level` that keeps more of the relief), left to the owner's look.

Cost, measured before and after in turn: the pass and the shape of the courses about 0.5 s, once, at start-up (both of the server's generators share it); a cold chunk away from any course 4 to 8 % slower, one beside a course about 50 % (2 ms); an estimated far tile from about 0.36 to 0.78 ms, under its budget of 1 ms.

Put off to step E: a fingerprint of the courses in `world.ron`. The chunks come from the same floats as the courses and have none either. Every intended change is covered: the algorithm version is checked, and `world.ron` keeps the settings and how the packs' fluids spread when the world was made (`fluid_spread`), which its generator reads whatever the packs became.

## R4a: what courses come from

The owner's look at R3: the courses are good, some too narrow, and they come from nowhere. In nature one springs from the ground or leaves a lake.

- **Heads** (`courses/heads.rs`): a pool right upstream of each beginning. The settings list kinds of them (`courses.heads`: `chance`, `radius`, `depth`, `uneven`), and each beginning takes the first that its chance gives it and that has room: land near the level all around (`uneven`), no other course, pool or hollow within `blend`. A pool too wide for its place is tried smaller and to both sides first. The shipped pack lists lakes, tarns, then springs that fit any slope. A kind is data: a pack may give hot pools or none.
- **Hollows** (`courses/basins.rs`): the nodes the pass leaves flooded become still fluid whose shore follows the land, read every 8 blocks around them. The land the pass reads is smooth, so the bed strays from it by up to a block (`shore.uneven`): bays and islets instead of shores drawn with a ruler. Until now a course crossed them on a dam. `max_cut` still says how many there are.
- **Width**: 4 blocks at the beginning, 11 for 4 km² drained, about 40 for the largest.

Measured on seeds 42 and 7: of 1003 and 989 beginnings, 1 and 2 have neither a pool nor a hollow (no room for any kind); about 0.7 s for the whole pass; four blocks behind a lake's shore the land is at most one block under its level in 99 % of the places.

Failure modes, each a test: a pool over another course, or beside a lower one; a wide pool on a slope, on a dam on one side and in a pit on the other; a gap in the rim of a hollow that the pass is too coarse to see; a jump between two tiles of a shore, or between two places where its land is read (straight lines in the ground around); two hollows at two levels; fluid that flows at an outlet.

## M4: everything in the `.ron` files

The owner's rule of 2026-12-23: whatever shapes the world is written in pack data, shapes included, not only sizes. Each number that was still in the code became a setting whose default is that number, so no world changes and no version moves (compared byte for byte on two seeds: 15 chunks high along courses, pools and hollows and anywhere, caves included).

| Was in the code | Now |
|---|---|
| Round bed, smooth banks | `courses.bed`, `courses.banks`: curves, left out for the same shapes |
| How far nodes stray from their grid | `courses.scatter` |
| The least width shown wider from afar | `courses.shown_from` |
| Shores of the hollows: how uneven, where a gap closes, the rim | `courses.shore` |
| Pools: three lobes, their sizes and depths, the round middle | `courses.heads`: `lobes`, `lobe_radius`, `lobe_depth`, `core`; `name` and `priority` for the packs that add some |
| Courses hold the sea's fluid | `courses.fluid`: `sea`, `dry` or `block("ns:fluid")` |
| Outline and foundation of cave formations | `tiers`, `sunk` |
| Shortest leg of a cave entrance | `caves.entrances.min_run` |

**What stays in the code** is no shape: the sizes of chunks, lattices and caches, how many tries a pool gets, the caps that bound the work of a chunk, and the rules that keep fluid at rest.

**A course of its own fluid** (`courses.fluid`) stands by itself: it ends one column before a sea of another fluid, against a bank, so the two never touch. Dry courses only shape the land. Both hold in a world without a sea.

**What a pack's fragment may do** beyond M2 and M3: write over the values the land has once (`sea_level`, `sea`, `default_block`, `shore_block`, `surface_depth`, `floor`, `overhang`), any field of the courses, the `band`, `region` and `entrances` of the caves; add, replace or disable by name the kinds of pools, the caves' terms, biomes and pools; take whole parts away (`without`); replace or disable by name a biome, a kind of feature or a surface rule. Each value is written by one pack, else refused naming both files; the load order has no part in the land.

Failure modes, each a test: two packs in both orders; a value written twice; a part changed and taken away; courses given to a world without any, incomplete; two fluids side by side at a mouth; a molten course in a world without a sea; a dry bed under the sea level; an estimate showing fluid over a dry bed.

## R5: biomes of the seas

A column under the sea kept the biome of the land's climate there and one floor, the shore block, whatever its depth. The owner asked for real biomes of the seas (2026-12-23 and 2026-12-24): deep oceans, warm ones with corals, a gentle floor with narrow rifts and unique places, all written in the `.ron` files.

**What others do.** Minecraft chooses an ocean by temperature and depth alone, never by humidity: warm, lukewarm, temperate, cold and frozen, each shallow or deep, with floors of sand where it is warm and of gravel where it is cold ([Ocean](https://minecraft.wiki/w/Ocean)). Luanti bounds a biome by height (`y_min`, `y_max`), so that a sea is one more biome. In nature the floor changes with depth and warmth: what rivers bring near the land, pale ooze where the sea is warm and not too deep, clay in the deepest parts ([pelagic sediment](https://en.wikipedia.org/wiki/Pelagic_sediment)). Packs that rework oceans add trenches and ridges ([Tectonic](https://modrinth.com/datapack/tectonic)).

**The biomes.**

- **A biome says how deep it lies**: `depth: Some((min: 1, max: 24))`, in blocks of fluid over the ground. Left out, it is a biome of the land, chosen as before.
- **The land keeps its own**: a column under the sea takes the nearest climate among the biomes whose depth holds it; where there is none, and down to the depth of its land biome's own `shore` (the mud where mangroves root), it stays what it was. Courses keep the biome they cross. So the land and its trees do not move.
- **The far view and F3 follow**: both read the same estimate as before.
- **Fragments** add sea biomes as they add any other; nothing new to learn.

**The relief is made of fields** (step M1), not of biomes, so that no height depends on a biome that depends on it. `sea_relief` is added to the height; `open_sea` makes it nothing on the land and along its coasts, and it stays 3 blocks under the sea: no new land.

| Where | Relief |
|---|---|
| Everywhere | Gentle hills, falling to the abyss far from the land |
| Between the places | Narrow rifts, with magma and obsidian at the bottom |
| Warm seas | Atolls: a ring near the surface around a blue hole |
| Temperate seas | Needles of rock |
| Cold seas | Tablelands in two steps |
| Frozen seas | Furrows ploughed by icebergs |
| Any deep ocean | Volcanoes with their crater, embers in it |

**What lives there** needs a mechanism lighter than a feature: a **scatter** (`features.scatters`) puts at most one short stack of blocks on a column, each column deciding alone from the seed, its biome, its ground, its depth and an optional noise. On the ground (sea grass, kelp, corals) or on the sea (the ice that closes it, with its leads). What branches stays a feature: the coral colonies and the icebergs, whose keel is a feature's roots.

**Shipped** (`worldgen.ron` version 20): eight seas, warm, temperate, cold and frozen, each with its deep part; five corals (block, branch and fan), sea grass short and tall, kelp, ice, packed ice, blue ice and magma. Existing worlds keep the land they were made with.

Failure modes, each a test: a pack without sea biomes generates the same bytes; the land's biomes and features do not move; a column gives the same biome alone, in its chunk and across a border; a far tile and its chunks agree on the floor; a mangrove still roots in the shallows; a depth that no biome holds; a sea biome in a world without a sea; a `biome` field naming a sea biome is refused; a stack crossing chunk borders, cut by a feature, or with no room; a stack that would dry the sea or let it flow; the shipped seas each hold their blocks and nothing there floats (`tests/seas.rs`).

## Later

- **A map of the future world on the New world screen** (the owner's idea of 2026-12-22, put off the same evening: not part of this plan's steps). `Overview` already draws the picture. Solo only: the `game` binary would draw it and hand the screen pixels, so the client still never generates (INV-21); an empty seed field would need its random seed drawn before the map, so that the world shown is the world created.

## Defects to fix on the way

| Defect | Step |
|---|---|
| A mod's biome inside a shipped climate box never appears (ties go to the first listed) | M2 |
| Extreme spline values may pass the bounds check in release builds | M1 |
| A land out of the world's height is refused only after `world.ron` is written, leaving a world that cannot open | M1 |
| `content-report` and `worldmap` never merge mods' fragments | G0 |
| Any change of the game pack's `worldgen.ron` refuses every existing world, though each keeps its own copy | M2, with the format change |

## Taken by default, revisable

- The world's edge is sea (done with R1, in the pack's `continentalness`).
- Flat reaches are still water; a drawn drift can come later on the client.
- A ramp damaged by a player does not heal by itself.
- Existing worlds are refused when the format or the land changes (the game is unreleased).
- Two mods replacing the whole land do not combine yet.
- No floating islands in this plan; the format leaves room for them.

## Risks

- The platform could grow before the land is good: hence the stop rule of M1 and the early G1.
- `worldgen-surface-cold` is already over its budget (1.5 ms, debt accepted at 2.1). G0 is expected to help; nothing proves yet that it is enough.
- Not prototyped: meanders, valley profiles.
- Generated chunks are never scanned for owed flow, so a mistake would stay silent until an edit: the proptest of R3 comes before the content.
- Breaking a bank wets at most 7 cells on flat ground but follows a steep slope to its foot, and a reach never drains.
