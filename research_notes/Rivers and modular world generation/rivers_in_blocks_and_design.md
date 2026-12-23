# Rivers in block fluids: at-rest construction, and what makes rivers good

Research of 2026-12-22, repository at `ef253618`. Nothing was compiled.

**How to read the marks**

- *(code)*: read in our source, `file:line` given. `flow.rs` = `crates/game_server/src/edit/flow.rs`, `swim.rs` = `crates/game_sim/src/physics/swim.rs`.
- *(sim)*: checked with a Python port of `FlowRules::step`, written for this note. The port covers `implied`, `spread`, `way_down`, renewal and a due-time queue. It models full cubes, one fluid, every chunk loaded and no reactions. **It is not the Rust code**: the same cases must become Rust tests.
- *(inference)*: my reasoning. *(target)*: a number I propose, with no source giving it.
- *(unverified)*: read only through a search summary, or not checked.

---

## A. Technical: descending while at rest

### A1. The answer in short

1. A river is a chain of **flat reaches of sources**, each at its own integer level.
2. Between two reaches, the generator writes the **already settled flow**: one outflow cell of level `drop_off` beside each upper source, then falling cells down to the lower reach's sources.
3. A one-block step can be stretched into a **ramp**: levels 1, 2 … 7 lying on the lower reach's sources. It is at rest, it slopes visibly, and it carries a current over its whole length.
4. Any outflow cell that renewal would turn into a source is replaced by **rock** (a "plug").
5. Every other neighbour of a source, at its height or under it, is solid or the same fluid.

With these rules, 1,000 random meandering rivers out of 1,000 were at rest (sim: 250 seeds, for water and lava, with two ways of cutting the reaches). No engine change is needed.

### A2. The exact rules that matter

| Rule | Consequence for generation | Where |
|---|---|---|
| A source is always implied to be a source | A reach never drains, whatever happens to it | flow.rs:638-643 |
| A flowing cell's level is its fullest side neighbour's + `drop_off`; a falling neighbour counts as 0 | A fall resets the level: from a fall, 7 more cells | flow.rs:649-661, 678-682 |
| Under the same fluid, a cell is implied falling | The column of a fall is `F` all the way down | flow.rs:675-676 |
| Renewal comes **before** falling: at least `sources` source sides, and (with `needs_support`) a source or a full top face below | A notch in a lip over a lower reach becomes a source | flow.rs:663-674 |
| A non-source over the same fluid spreads nowhere | **Flow lying on a reach of sources never spreads sideways**: ramps and falls need no banks | flow.rs:712-714 |
| A source does spread sideways, even over the same fluid | Every upper source needs rock, a source or an outflow cell on each side | flow.rs:712 (excludes sources), 721-746 |
| A cell holding any fluid is never entered | Writing the outflow cell in advance is what stops the source | flow.rs:563-565 |
| Fluid does not look at how a level came to be, only whether it equals the implied one | A ramp longer than natural flow would make is still at rest | flow.rs:384-395 |
| A generated chunk is **never** scanned for owed flow | A mistake is silent: it stays frozen until someone edits beside it. Only tests find it | `crates/game_server/src/world/acquire.rs:232-233` |

### A3. Configurations

Side views, flow to the right. `S` source, digits = level, `F` falling, `#` solid, `.` air. "Rest" means `step` returns nothing for every fluid cell. All checked in the sim with the shipped water: `drop_off` 1, `slope_search` 4, renewal by 2 sources with support (`content/mossholm_survival/blocks/water.ron:16-17`).

**1. Flat reach. REST** if every side cell at the surface level is solid. One bank block missing at that level: not at rest.

**2. Source beside a lower reach, nothing between. NOT AT REST.** Each edge source writes a level-1 cell.

```
Y    S S S S . . .        the 4th S writes 1 to its right
Y-1  S S S S S S S
```

**3. One-block step, straight edge. REST.** No solid lip needed.

```
Y    S S S S 1 . . .
Y-1  S S S S S S S S
Y-2  # # # # S S S S
```
The `1` has one source neighbour, so it does not renew. It lies on a source, so it does not spread.

**4. Ramp: one block over up to 7 cells. REST.** The most useful form.

```
Y    S S S S 1 2 3 4 5 6 7 . . . . . . .
Y-1  S S S S S S S S S S S S 1 2 3 4 5 6 7 .
Y-2  # # # # S S S S S S S S S S S S S S S S
```
Natural flow would stop at the `1`. The rest is stable only because the generator writes it. Minimum period 8 cells, so a continuous slope of **1:8** with a current everywhere. Flat sources between ramps give any gentler slope.

**5. Cascade: one block per cell. REST.** Slope 1:1; each tread is one source under one level-1 cell.

```
Y    S S 1 . . .
Y-1  S S S 1 . .
Y-2  # # S S 1 .
Y-3  # # # S S 1
```

**6. Fall of 2 blocks or more. REST**, with or without the rock lip when the edge is straight.

```
Y    S S S S 1 . . . .
Y-1  S S S # F . . . .      # = lip under the last source
Y-2  # # # # F . . . .
Y-3  # # # # S S S S S      the pool: the lower reach itself
Y-4  # # # # S S S S S
```
**The base must be a source** (the lower reach or a pool at least one source deep).

**7. Fall onto bare rock. NOT AT REST.** The base spreads a fan 7 cells out (sim: a 3-wide fall wets 75 more cells). It could be generated as a settled fan, but a pool is simpler.

**8. Diagonal or ragged edge, one-block step. NOT AT REST.** This is the trap.

```
Top view at Y (lower reach under every dot)
S S S S a .       a and b each touch two sources and stand on a source:
S S S b . .       they become sources, and so do their neighbours in turn
S S S . . .
```
Growth stops at the bounding rectangle of the upper water. In the sim an 8-wide channel gained 28 sources. Luanti met exactly this: its `river_water_source` is "not renewable to avoid horizontal spread of water sources in sloping rivers that can cause water to overflow riverbanks and cause floods", with a range of 2 ([minetest_game nodes.lua](https://github.com/minetest/minetest_game/blob/master/mods/default/nodes.lua), [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)).

Two cures, both REST:
- **Plugs**: make every such cell rock. One pass is enough, since rock is no source.
- **Straight cuts**: put the edge on an x or z line across the channel. It works in a diagonal channel too, because the banks do the shearing.

**9. Diagonal edge, fall of 2 or more, with rock lips. REST, no plug.** The outflow cell stands on falling fluid, which is no support. **Without** the rock lip it is NOT at rest: at the lowest falling cell, two submerged upper sources over the pool renew it, then the cells above.

**10. River mouth. REST.** The sea is simply the lowest reach. A ramp may fan out over open sea with no banks.

**11. Two parallel channels one block apart in level.** No bank between: NOT at rest. A bank, or a row of level-1 cells on the lower one: REST.

**12. Fade-out into a dry bed. REST.** `S S 1 2 3 4 5 6 7 .` on solid rock between solid banks. A river can end in a desert this way.

**13. Cave under the bed.** Touching the water: NOT at rest. One solid block between: REST.

**14. Frozen surface.** Turning the upper sources into solid ice while keeping the ramp or fall wet: NOT at rest, since the outflow has lost its feeder. Freeze or drop the outflow cells of the same step too: REST.

**15. A boulder or stem generated on a source that feeds a ramp.** NOT at rest unless the levels are computed afterwards.

### A4. The construction rule, per chunk

Inputs, from the global map: for each river column its reach level `L(x, z)`, its bed, and whether it is in the channel. Everything below reads a margin of 9 columns at most (7 for ramps, 2 for plugs), so a chunk stays independent of the others.

1. **Channel.** Sources from the bed to `L`. Bed and one block under it solid.
2. **Banks.** Each non-channel column beside a channel column is solid up to the highest `L` beside it. The 3D density must be off there, or an overhang opens a bank.
3. **Plugs.** For each channel column `c` with a higher neighbour, for each height `y` of a higher neighbour's surface: count the side neighbours whose surface is exactly `y`. If the count reaches `renewable.sources` and either `needs_support` is false or `y = L(c) + 1`, column `c` becomes rock up to its highest neighbour's level.
4. **Lips.** An upper column beside a lower one keeps only its top cell wet where it stands above the lower surface; the cells below that are rock.
5. **Outflow.** For each remaining channel column with a higher neighbour at `H`: the cell at `H` gets level `drop_off`; cells from `H - 1` down to `L(c) + 1` are falling.
6. **Ramps.** From each one-block outflow, extend over sources up to `floor(7 / drop_off)` cells. Compute levels as the fixed point of "fullest neighbour + `drop_off`", **with sources and falling cells both as seeds**. My first version forgot the falling cells and failed 1 seed in 120.
7. **Features last**, and only where they cannot remove a wet cell (see A8).

Results of the property run (sim), before the fix in step 6:

| Fluid parameters | Ramp 1 | Ramp up to 7 |
|---|---|---|
| Water (1, renew 2, support) | 240/240 | 239/240 |
| Lava (2, not renewable) | 240/240 | 239/240 |
| Renew 2, no support needed | 240/240 | 239/240 |
| Renew 3, support | 240/240 | 239/240 |
| `drop_off` 3, not renewable | 240/240 | 239/240 |
| `slope_search` 0 | 240/240 | 239/240 |

After the fix, water and lava: 1,000/1,000 with ramps. Plugs took 13 % of the outflow columns with cuts wherever the nearest segment changes, 8 % with straight cuts.

**Precedent.** delvr's Streams reached the same geometry before us. It counts surface levels in "7 fractions per block, to account for flow decay" and keeps rivers "flat wherever they curve" ([RiverComponent.scala](https://github.com/delvr/Streams/blob/HEAD/src/main/scala/streams/world/gen/structure/RiverComponent.scala), lines 57, 204, 471-473). It needed custom non-decaying blocks to hold it; our rule about flow over sources holds it with ordinary water.

### A5. After generation: what players do to it

Sources are infinite, so nothing upstream ever drains. The question is only how far water goes.

| Action | Result (sim) |
|---|---|
| Bank breached, flat land one lower | 37 cells wet, at most 7 out, settled in under 2 s |
| Bank breached, land 5 lower | 69 cells |
| Whole straight levee removed (41 long) | 287 cells, a strip 7 wide, no new source |
| **Whole diagonal levee removed over flat ground** | **The sources fill the bounding rectangle: 328 to 748, permanently** |
| Breach on a hillside with treads of 6 cells or fewer | Runs to the bottom of the slope and widens: about 2,150 writes over 16 steps down (the test box was 25 wide, so more in the open) |
| Same, treads of 7 or more | Dies on the first tread |
| Rock lip under a fall dug out | 1 to 5 cells change; the fall moves back one block |
| Plug removed | It fills and stays; growth is bounded by the upper water's rectangle |
| Bed holed over a cave | A column and a puddle 7 out per floor level; the river stays full |
| Source taken from a water reach | Refills at once |
| Source taken from a lava reach | Becomes level 2 for good: a permanent dent |
| **Block placed in a ramp, then removed** | **The ramp does not heal**: that cell stays dry, and in a 1-wide stream (or behind a full row) only the cells above the block remain |
| Source put on a ramp cell | A small hump, bounded |

What follows:

- **Never perch a river.** Ground at the surface level or higher for at least 3 blocks each side removes the bad cases: a single dug block then opens onto solid ground.
- **A dam does nothing downstream**: the lower reach is made of sources. Vintage Story players hit the same wall: Watersheds' rivers "cannot be redirected with a dam as they are made of source blocks" ([Realistic Water](https://mods.vintagestory.at/show/mod/47649), via search summary). Real dams need another fluid model; I would not promise them.
- **Cost.** All of this stays inside the existing budgets (256 cells a tick, 32 per chunk, `flow/frame.rs:25-29`) and ends at zero.
- **Healing ramps** would need one engine rule: a fluid allowed to run over its own sources. Streams Reflowing adds just that ("vanilla water stops at source blocks", [Modrinth](https://modrinth.com/mod/streams-reflowing)). Optional, and it would change how every poured bucket behaves over a lake.

### A6. Current

- The push comes only from level differences (`swim.rs:99-160`), so **a flat reach of sources has no current**; ramps, steps and falls do.
- The direction is normalised, so any difference gives the full 1.4 blocks/s (`water.ron:19`). There is no gentle current today.
- Against it: swimming 2.0 leaves 0.6, sprint-swimming 4.0 leaves 2.6 blocks/s. Walking the bank gives 4.3.

If the owner wants a current on flat reaches, others store a direction in the block: TerraFirmaCraft has a separate `river_water` fluid with a `FLOW` property, always a source and "same" as water ([RiverWaterFluid.java](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/1.21.x/src/main/java/net/dries007/tfc/common/fluids/RiverWaterFluid.java)); Streams has one block per direction. For us that is a second fluid type, "same family" rules in flow, meshing and swimming, and a wider state count: a later ADR, not a condition for rivers.

### A7. What should be pack data

Per river kind in `worldgen.ron`, engine-neutral names (INV-16: say `channel`, `reach`, `step`, not "river"):

| Setting | Meaning | Proposed default *(target)* |
|---|---|---|
| `fluid` | Which fluid, or none (a dry bed) | the pack's water |
| `ramp` | Longest ramp in cells, cut to `7 / drop_off` | 7 |
| `min_reach` | Flat sources between two steps | 0 in mountains, 16 or more in lowland |
| `fall_from` | Total drop over a short distance that is gathered into one fall | 4 |
| `max_fall` | Highest single fall | 24 |
| `width`, `depth` | By drained area | B3 |
| `lip`, `bed`, `bank` blocks | Must be full, not `floodable`, not in the fluid's reactions | default rock, gravel, sand |
| `freeboard`, `shoulder` | Bank height over the water; width of ground kept at that height | 1; 3 |
| `seal` | Solid blocks kept under the bed | 4 |
| `frozen_below`, `dry_below` | Climate thresholds | by biome |

**Taken from the fluid itself, never written twice**: outflow level, ramp length, plug count. The generator needs `drop_off` and `renewable`, which today reach only the server's `FluidRule`.

**Other fluids**

- **`drop_off` 2, not renewable (molten river)**: ramps are `2 4 6`, no plugs, any edge shape. Ramps of water levels read as lava are not at rest, so levels must come from the rule.
- **`drop_off` 4 to 7**: a ramp of one cell. The loader allows 1 to 7, so an outflow cell always exists (`crates/game_content/src/blocks/components.rs:672`).
- **Not renewable**: digging or bucketing leaves permanent holes. Fine for lava.
- **Two fluids must not touch.** A molten river needs its own basin, never the sea; where rivers cross, one goes under or ends. The loader or the map must refuse the rest, since reactions would wait for the first edit beside them (ADR 0047, "as built" W11).

### A8. Everything around the river

- **Caves.** `sea::seal` already does the job if `sea_level` becomes the column's own water level and the carved bed becomes its band bottom (`crates/game_worldgen/src/sea.rs:183-188`). It leaves one solid block, which is at rest but one pickaxe hit from a leak: keep `seal` 4. Entrances and cave pools must test the same level.
- **Order.** The carve has to happen in the column's shape, before caves, features and tiles read it. A sibling note names `ColumnSampler::sample` as the choke point (`our_generator_audit.md`).
- **Features.** Today a feature block standing in fluid shares the cell or displaces it (`sea.rs:13-14`). In a channel, displacing a source that feeds an outflow breaks stillness. Rule: no anchor in the channel, and any feature cell reaching into it must hold fluid or be dropped.
- **Frozen.** Whole reaches freeze, never part of one; at each step the outflow cells freeze or vanish with it (case 14). Ice over sources is otherwise safe.
- **Dry.** Same carve, no fluid, gravel bed. The end of the water is case 12 or a last flat reach behind solid ground. RiverGen ships dry beds and a player singles them out: "Especially the dry riverbeds, I was flabberghasted when the river I was following ended at the desert" ([RiverGen](https://mods.vintagestory.at/rivergen)).
- **Underground.** Where a ridge would need a trench deeper than about 30 blocks, tunnel. It is the same reach with a roof: rock banks, no cave carving within `seal`. Tectonic does this under mountains too tall for surface rivers ([CurseForge](https://curseforge.com/minecraft/mc-mods/tectonic), via search summary); TerraFirmaCraft keeps the roof "always tall enough to boat through" ([RiverNoise.java](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/1.21.x/src/main/java/net/dries007/tfc/world/river/RiverNoise.java)); Streams uses 8 blocks. Take 6 blocks of air over the water *(target)*.
- **Far view.** `sea_over` compares with one level (`far.rs:75`); it needs the column's. A level `L` tile reads one column every `2^L` blocks, up to 16 at level 4 (`crates/game_voxel/src/far.rs:80-108`), so a narrow river turns into dashes. A sample should be water when a channel at least 6 wide passes within half a sample of it, at the nearest reach's level; smaller streams vanish beyond level 1. Widening only in tiles keeps great rivers readable from a summit.

### A9. Tests to write first

1. The Rust `step` returns nothing on every configuration of A3 marked REST, and something on the others.
2. A proptest: random channels, levels and **fluid parameters**; every fluid cell at rest. This is the A4 run, ported.
3. The shipped pack swept along rivers, mouths, falls, confluences and frozen reaches, across chunk borders, as `a_generated_coast_never_flows` does for the sea.
4. A chunk generated alone equals the same chunk after its neighbours.
5. A breached bank settles, and the settled world owes nothing on reload.

---

## B. Design: rivers players like

### B1. What players say

| Finding | Evidence |
|---|---|
| **Flat, sea-level, still rivers are the main complaint** | "Improvements to Rivers", **721 votes**, asks for rivers starting in mountains with waterfalls on the way down ([feedback.minecraft.net](https://feedback.minecraft.net/hc/en-us/community/posts/360011230391)). A 2026 post: "mostly just flat, static pools" ([post](https://feedback.minecraft.net/hc/en-us/community/posts/47126745657101), 1 vote, by the author of Dynamic Waters) |
| **The look of flow is wanted even without real flow** | The same 721-vote post asks for an animation "without actually being a flowing water block"; the top comment (51 votes) wants a current direction |
| **Rivers as trenches spoil travel** | "making traversal a nightmare, especially with a mount… every single one of them is a fjord… you can end up having to cross them more often than is reasonable" (21 votes, same thread) |
| **Too narrow, broken into pieces** | "very few rivers, if any, to be little more than a creek"; "a lot of rivers… simply aren't rivers but long lakes" (11 votes); "most rivers are chunks that are broken up by land" (17 votes) |
| **Too strong a current ruins boats** | Vintage Story's Rivers: "it's so strong I can't travel upstream"; boats drift at anchor. Answers: lower `riverSpeed`, or `disableFlow` ([Rivers](https://mods.vintagestory.at/rivers)) |
| **Some prefer still rivers with variety** | "i actually prefer this mod even if the rivers dont flow for the more diverse rivers, clay deposits and dry rivers" ([RiverGen](https://mods.vintagestory.at/rivergen)) |
| **Straight courses and steep banks are disliked** | "they all tend to be rather straight"; banks "too steep"; "sheer cliffs lines that cut through the terrain" (Rivers, same page) |
| **Streams that stop short are disliked** | "the streams dry up before reaching the river 75% of the time" ([Watersheds](https://mods.vintagestory.at/show/mod/42299)) |
| **Full-block falls look poor** | A fall "remains a full block of blue liquid, which looks nothing like a real waterfall" ([Vintage Story forum](https://www.vintagestory.at/forums/topic/20345-brainstorming-river-worldgen/)) |

These are self-selected voices: votes and comments, not a survey. Players who are content do not post.

### B2. How other games do it

| Game or mod | Descends? | How the water holds | Numbers |
|---|---|---|---|
| Minecraft 1.18+ | No, sea level; can end abruptly or run dry inland ([wiki](https://minecraft.wiki/w/River)) | Still water | none given |
| Streams | Yes | Own fixed-flow blocks, 7 levels a block | 2 to 12 wide, depth up to 6, one river per 256 × 256 (source above) |
| Dynamic Waters (2026) | Yes: rain routed by D8, pits filled; steep streams step through pools, very steep ones fall 20 to 50 | Own current, faster at the middle | up to 30 wide at the mouth; about 1.5× generation time in mountains ([CurseForge](https://www.curseforge.com/minecraft/mc-mods/dynamic-waters)) |
| TerraFirmaCraft | No, sea level, with a current | Own fluid | 8 to 24 wide; 10 valley shapes from floodplain to canyon and cave ([RiverEdge](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/1.21.x/src/main/java/net/dries007/tfc/world/region/RiverEdge.java), [RiverBlendType](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/1.21.x/src/main/java/net/dries007/tfc/world/river/RiverBlendType.java)) |
| ReTerraForged | No, the bed is cut to the water line | Still water | valley about 275 ([RiverPopulator](https://github.com/racoonman2/ReTerraForged/blob/1.20.2/common/src/main/java/raccoonman/reterraforged/world/worldgen/terrain/populator/RiverPopulator.java)) |
| Luanti `mapgen_rivers` | Yes | Non-renewable river water, then a liquid update **at generation**, which we refuse ([mapgen.lua](https://gitlab.com/gaelysam/mapgen_rivers/-/blob/master/mapgen.lua), line 259) | by drained area |
| Veloren | Yes | The surface height is interpolated along the river; about 1 steep section in 10 becomes a fall, plus drops into lakes ([column.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/column.rs), lines 434-462) | width : depth about 8 |
| Vintage Story mods | Rivers: from inland to the sea; Watersheds: down the real slope | Flow data stored per chunk; source blocks | RiverGen 8 to 50 wide |
| Dwarf Fortress | Yes, with falls at cliffs | Volumetric | brook 3-4, stream 4-6, minor 7-10, river over 10, major over 40; **brooks are crossed without swimming** ([wiki](https://dwarffortresswiki.org/index.php/River)) |
| Valheim | No, one water level | Rivers join "lakes" | rivers 60 to 100 m, streams 20 m ([Expand World Rivers](https://github.com/JereKuusela/valheim-expand_world_rivers)) |
| Hytale | River biomes; bridges placed by finding two shores; "procedural rivers and paths guiding players and connecting places" is a long-term aim ([post, January 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)) | not described | not described |

Not found: Terralith's river design, and any measured player data on river width or spacing.

### B3. Design rules, by player impact

Speeds behind the numbers: walk 4.3 and sprint 5.6 blocks/s (`player.rs:53-57`), swim 2.0, sprint-swim 4.0. Minecraft's boat does 8.0 ([wiki](https://minecraft.wiki/w/Boat)). All numbers are *(target)*: tune them on the map tool and in game.

1. **It goes somewhere.** Every river runs from a visible origin (spring, lake, snow) to the sea or a lake, never uphill, never interrupted. Following one must always pay off.
2. **It descends, and shows it.** Ramps for gentle slopes, a fall where the ground really drops. One fall of 8 blocks or more on most mountain rivers, at most one per 300 blocks, so each stays a landmark.
3. **It fits the ground.** Water 1 block under its banks; a shoulder of 3 or more level blocks on at least one side over 60 % of the course; trenches deeper than 12 only as a named canyon.
4. **Size says rank.**

   | Rank | Width | Depth | Crossed by | Slope |
   |---|---|---|---|---|
   | Brook | 2-3 | 1 | a jump | up to 1:1 |
   | Stream | 4-7 | 2 | a short swim, stones | up to 1:4, falls |
   | River | 8-16 | 3-4 | 2 to 4 s of sprint-swimming, a ford or bridge | 1:8 at most, falls rare |
   | Great river | 20-32 | 4-6 | a bridge or boat | 1:32 at most, no fall |

   Width grows at each confluence, with the square root of the drained area.
5. **Crossable without cursing.** On rivers 8 wide or more, a ford, stones, narrows or bridge site every 150 to 250 blocks. **The plugs of A4 are natural stepping stones**: put steps where a crossing is wanted.
6. **Navigable where it is large.** The lowest 500 to 1,000 blocks of a great river: 8 wide or more, 3 deep, no step but ramps, 5 blocks clear overhead. Boats, when they come, must climb a ramp and beat 1.4 blocks/s: at least 4 net upstream. Minecraft Java's boats sink in flowing water (wiki above); ours must not, or ramps would sink them.
7. **Not too many.** Some water within 200 to 300 blocks of most places outside deserts (about a minute's walk), but 600 to 1,000 blocks between rivers 8 wide or more.
8. **Curves.** Meanders of about 10 to 14 widths in lowland, straighter in mountains; no straight run over 6 widths in lowland.
9. **Variety from few pieces.** Four valley shapes first (floodplain, V valley, canyon, tunnel), chosen by relief; frozen, dry and muddy as climate variants.
10. **Reasons to stop.** Bank materials (clay, gravel), reeds and bank trees, fertile strips; a flat terrace at confluences, fords and mouths as settlement sites; sometimes a cave behind a fall.
11. **Lakes.** The map's filled basins: 40 to 300 across, one level, 4 to 12 deep, an outlet river. Skip basins under about 30 across.
12. **Look.** Foam at the lip and base, spray and sound growing with height, a small drift texture on flat reaches. The last is drawing only: no server state, if the client can be told the direction.

### B4. Fit with our terrain

The base height goes from 4 to 48 blocks above the sea as continentalness rises, with a first period of 1,024 blocks (`content/mossholm_survival/worldgen.ron`). A river from hills to coast then drops about 30 to 45 blocks over 300 to 500: about 1:10 (inference, unmeasured). That is close to the 1:8 of continuous ramps, so lowland courses need either long valleys cut back into the hills or a fall at the hill front. Mountain relief (roughness 48 to 72, period 128) is far steeper: cascades and falls. **Measure real slopes along routed rivers before fixing any default.**

---

## C. Open questions for the owner

1. **Still or moving water on flat reaches?** Still costs nothing. A drawn drift needs a direction sent to the client. A real current needs a second fluid type and an ADR.
2. **Stepped or sloped look?** Ramps wherever possible (soft, always moving), or mostly flat reaches with crisp steps (more "blocky", more stones)?
3. **How dramatic are falls?** Rare and tall (20+), or frequent and small (3 to 6)?
4. **Are great rivers obstacles?** 20 to 32 wide makes borders and bridges matter; a cap of 16 makes travel smoother.
5. **May a damaged ramp stay damaged?** The alternative is an engine rule that also changes how poured water behaves.
6. **Molten and dry rivers**: in the first version, or later?

## D. Not checked

- The Rust code was not run on these configurations. Partial blocks, blocks that hold fluid, unloaded neighbours and reactions are not in the port.
- Generation cost of the channel pass, and real slopes on our map.
- Minecraft's own source on aquifers; Terralith; the full comment threads of the Vintage Story mods (only the first part of each page was read).
- Quotes marked as coming from a page were extracted by a fetch tool; the feedback.minecraft.net and source-code ones were read directly.
