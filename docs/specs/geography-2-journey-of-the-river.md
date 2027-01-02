# Geography 2: the journey of the river. Implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a river is walked from the ice it springs from, down a valley of its own, through its flood plain and its marshes, to a
delta of several arms; and water makes places away from rivers too: bogs, oases.

**Architecture:** the pass over the world leaves one more thing behind, a grid that says what water is near. Fields read it
(`course(distance)`), and with them a third kind of biome, the local place, and a second list of changes of the relief, asked
after the water. Springs gain a condition, and lone pools and mouths join them. All the rest is the game pack's data.

**Tech stack:** Rust (`game_content`, `game_worldgen`), RON packs, `cargo xtask world-report`, `tools/pixel_art`.

**Spec:** [`geography.md`](geography.md), mechanisms 5, 6 and 7, and "Delivery 2".

**Status:** approved by the owner on 2027-01-01, and written the same day, all ten tasks. Gates A and B, the owner's, are judged
together: see "As built".

## Global constraints

- **Agents do not compile.** A step "Owner runs" gives the command and what must be seen; until then a commit says "not
  compiled". Tests are written before the code all the same.
- Everything in the repository is in English. Engine code names no game thing (`cargo xtask engine-names`): it says `place`,
  `pool`, `mouth`, `arm`, never marsh, glacier nor delta.
- Every new setting may be left out, and the land is then today's, byte for byte: no golden moves, `GENERATOR_VERSION` stays 3,
  `tests/data/` is not touched. Worlds already made keep their land.
- `worldgen.ron`: `version` 24 becomes 25 in task 6, 26 in task 7, 27 in task 9. No salt, block or biome is renamed.
- Nothing flows when it is generated (INV-33). A chunk never reads another one.
- **Cost**: the pass (`bench courses`) stays under 1.5 times its baseline; `worldgen-surface-cold`, `far-tile-estimated` and
  `far-tile-exact` stay under their debts (2.7, 1.6 and 11.5 ms). The new grid takes 8 MB at most, once for the two generators.
- No new dependency. One commit a task, then a fast-forward merge into `mossholm/foundation`, no push.

## What this plan settles otherwise than the design

- `course(...)` gives **four** values, not five: `distance`, `level`, `width`, `mouth`. `above` is `level` taken from a height, and a
  valley needs the level itself; `width` is what a pack writes its rivers in, where an area has to be looked up; `way` had no use.
- **Fertile soil waits for crops.** A block that does nothing yet is not a reason to go anywhere.
- **Nothing grows in a river**: what stands in a course is skipped today, since its cells are exact. Reeds stand on the bank; water
  lilies wait for a rule of still water.
- Meanders come last (task 9) and can be left out: the journey holds without them.

## Review focus

What the design implies and could be forgotten; each has its test in the task named.

1. **Halfway between two rivers**, `level`, `width` and `mouth` jump: no step in the land there (task 3 says so of `distance`,
   task 6 of the height).
2. **A field that reads the water inside the water pass** would wait for itself for ever: refused at load, by name (task 2).
3. **A delta that shuts its river in**: every arm is followed to the open sea (task 8).
4. **A tree of the region standing in a place of another kind**: what a candidate takes for its biome is what the ground says
   (task 3).
5. **A pool on a slope, or cut by a river**: it does not stand there, rather than leak (task 7).
6. **Within a cell of the grid (64 blocks) a distance is only about right**: right over a brook it may read 32. No place nor relief of
   the pack is drawn finer than 40 blocks by it; nearer, surface rules have the exact `course` (tasks 2 and 6).

## Files

| File | What it is for |
|---|---|
| `game_content/src/worldgen/fields.rs`, `fields/graph.rs`, `graph/builder.rs` | The node `course`, the rank of a field |
| `game_content/src/worldgen.rs`, `validate.rs` | `BiomeSettings.place`, `climate` optional, `waterside` |
| `game_content/src/worldgen/courses.rs`, `fragments/land.rs` | `where` of heads, `pools`, `mouths`, `meander`, `near` |
| `game_worldgen/src/courses/near.rs` (new) | The grid: what water is near each node |
| `game_worldgen/src/courses/mouths.rs` (new) | The fans and their arms |
| `game_worldgen/src/courses/heads.rs`, `channel.rs` | Conditions, lone pools, meanders |
| `game_worldgen/src/places.rs` (new) | Which place takes a column |
| `game_worldgen/src/fields.rs`, `column.rs`, `surface.rs`, `biome.rs` | Reading the grid, the relief after the water |
| `game_worldgen/examples/support/journeys.rs` (new) | The rivers followed, in the world report |
| `content/mossholm_survival/` | Places, blocks, plants, animals |

---

### Task 0: rivers followed in the world report

First, so that the baseline has the line that judges the delivery.

**Interfaces:** produces `journeys(generator: &WorldGenerator, courses: &Courses) -> Vec<Journey>` in
`examples/support/journeys.rs`, with `struct Journey { stops: Vec<(i32, i32)>, length: f64, regions: Vec<u8> }`, from the spring to
the mouth, regions in the order they are met, each once in a row.

- [ ] **Step 1: Write the failing tests** beside those of the report, on courses drawn by hand: `a_journey_takes_the_largest_branch`
  (at a fork it goes up the side with the larger `catchment`), `a_region_met_twice_is_said_twice`, `a_short_river_is_no_journey`
  (under 4 km).
- [ ] **Step 2: Implement.** From each reach whose `to.outlet` holds, up by the largest `catchment`. The regions are
  `generator.estimate(x, z).biome` at each stop; one of a single stop (64 blocks) is not counted.
- [ ] **Step 3: The lines** of the report: `journeys of 4 km or more` (number); `journeys through 3 regions or more` (%);
  `journeys that begin in the cold` (%, temperature under -0.4); `journeys that begin in a desert` (the biomes of more than 0.55 and a
  humidity under -0.3, number). Then `a river to walk`: the three that cross the most regions, each with its length, its regions, and
  the coordinates of its spring, its middle and its mouth.
- [ ] **Step 4: Commit**: "Follow the rivers from their spring in the world report".

### Task 1: the baseline (the owner)

- [ ] **Owner runs**, the machine idle, and keeps the folder:

```sh
mkdir -p target/geography && cp content/mossholm_survival/world/worldgen.ron target/geography/before2.ron
cargo xtask world-report --seeds 42,7 --out target/geography/c
cargo bench -p game_worldgen --bench generate -- courses
cargo xtask perf gate --only worldgen
```

### Task 2: fields know what they read, and may read the water

**Interfaces:**
- `FieldNode::Course(CourseValue)`, written `course(distance)`; `enum CourseValue { Distance, Level, Width, Mouth }`.
- `GraphNode::Course(CourseValue)`; `FieldGraph::rank(node: usize) -> u8`: 0 the place alone, 1 a biome, 2 the water.
- `CourseSettings.near: u32`, blocks as far as the water is felt, 64 to 1024, 512 where left out.
- `Near::new(courses: &Courses, near: u32, side: usize) -> Near` and `Near::at(&self, x: i32, z: i32) -> [f32; 4]`, in the order of
  `CourseValue`. `CourseLand::near(&self, x, z)` makes it once, when first asked, and never when no field reads it.
- `Program::run_near(xs, zs, near: &[[f32; N]; 4])`; `Program::needs_water() -> bool`. `run` stays for the others.

| Value | In blocks | Bounds |
|---|---|---|
| `distance` | to the nearest edge of a course, a hollow or a pool; 0 over it, give or take 32 | 0 to `near` |
| `level` | where that water stands | those of `courses.level`, widened by `max_cut` |
| `width` | of that course, 0 for a hollow or a pool | 0 to 64 |
| `mouth` | along that course to the sea; 65,535 for what does not reach it | 0 to 65,535 |

- [ ] **Step 1: Write the failing tests of the settings**: `the_water_is_refused_behind_itself` (a field of rank 2 named by
  `climate`, `shape`, `courses.order`, `level` or `supply` is refused with its path, one of rank 1 is accepted but by the climate);
  `a_rank_is_the_highest_it_reads` (through `field`, `warp` and `mix`); `course` without `courses` is refused.
- [ ] **Step 2: Write the failing tests of the grid** in `courses/near/tests.rs`: `the_nearest_is_the_nearest` (against every reach
  measured one by one, on 300 places of the frozen land: exact at the corners, within 35 blocks between them); `distance_has_no_step` (along 200 lines from one river to
  another, it changes by less than 1.5 a block); `who_asks_does_not_matter` (a column alone and in a batch, the two generators).
- [ ] **Step 3: Implement the grid.** One node each 64 blocks, at the corners of the grid, without the nodes' scatter. Each corner
  takes the nearest reach, hollow or pool in two sweeps over the grid, from its eight neighbours' (the distance is exact, only the choice
  goes from neighbour to neighbour). Kept as `u16`, in quarters of a block for `distance` and `level` (from -8,192) and `width`, whole
  for `mouth`. Read between four corners by straight lines.
- [ ] **Step 4: Implement the node** as `Operation::Given(usize)`: it copies what it is given. A surface rule's `where` and `offset`, and
  no one else yet, run with the water when they need it.
- [ ] **Step 5: Commit**: "Let fields read what water is near".

### Task 3: local places

**Interfaces:**
- `BiomeSettings.place: Option<BiomePlace>` with `struct BiomePlace { within: Vec<String>, mask: String, priority: i32 }` (`mask` is written `where`, as in surface rules),
  and `BiomeSettings.climate: Option<BiomeClimate>`: needed, but by a place, which has none.
- `Places::new(seed, settings, graph) -> Option<Places>`; `Places::over<const N: usize>(&self, land: &mut [Biome; N], xs, zs, near)`.
- At most 32 places; `priority` -1000 to 1000, 0 where left out. `within` takes names and `#tags` of biomes of the land; a place is never `within` another.

```ron
(
    name: "ns:low_ground",
    tags: ["ns:wet"],
    place: Some((within: ["#ns:open"], where: "ns:low_ground", priority: 2)),
    top: "ns:top", filler: "ns:filler",
)
```

- [ ] **Step 1: Write the failing tests of the settings**: a place with a `climate`, a land biome without one, `within` unknown, of the
  sea or a place, `depth` beside `place`, a `biome(name: ..)` of a place, all refused at their path; a fragment adds, replaces and
  disables one.
- [ ] **Step 2: Write the failing tests of the generator**: `a_place_stands_where_its_field_says` (and only `within`);
  `the_highest_priority_wins_then_the_name` (two orders of the list, one world); `a_place_has_all_that_a_biome_has` (layers, shore, a
  tree, a scatter, its name in `biome_name`); `a_tree_stands_in_its_own_place` (none of the region's in a place that it is not listed
  for); chunk, lone column, estimate and far tile agree along a place's border.
- [ ] **Step 3: Implement.** The place is asked right after the biome of the land, before the sea: in `chunk_column`, `estimates`,
  `exact_column` and `land_biome`. A place's field is read only on a row that holds a biome it is `within`.
- [ ] **Step 4: Mend the literals** of `climate` (tests of both crates, `biome.rs`, `caves.rs` keeps its own type).
- [ ] **Step 5: Commit**: "Let a place take over a region where a field says so".

### Task 4: the relief after the water

**Interfaces:** `WorldgenSettings.waterside: Vec<ShapeChange>`, the form and the order of a fragment's `shape`, and a fragment's
`waterside` adds to it. `ColumnSampler` applies it between the land's height and what the courses carve.

- [ ] **Step 1: Write the failing tests**: `a_valley_follows_its_river` (a `lower` by `course(level)` and `course(distance)` on the frozen
  land: 40 blocks from a course no land stands over level + 3, past `near` every column is today's); `nothing_flows_in_a_valley`
  (the property of `tests/support/still.rs`); `the_pass_does_not_see_it` (the same `Courses` with and without);
  `land_heights` holds with it.
- [ ] **Step 2: Implement.** One function gives the land's height to all (`chunk_column`, `margin`, `estimates`, `sample`,
  `exact_height`, `climate_and_top`, the slope of a lone column). Without `waterside` it is today's program and nothing else.
- [ ] **Step 3: Commit**: "Shape the land once more where the water is".

### Task 5: three blocks of the water's edge

Drawn with the skill `pixel-art`, the sheet looked at before `install`, then shown to the owner: `peat` and `reeds` (a foot, and a top
with its plumes). `clay.png` is in the pack already, and no block uses it. `CREDITS.md` has a line for each.

| Block | Is | Gives |
|---|---|---|
| `clay` | tag `soil`, shovel, 16 ticks | itself |
| `peat` | tag `soil`, shovel, 14 ticks | itself, which burns in a furnace as long as half a coal |
| `reeds` | a cutout that one walks through, stands on `#soil`, `#sand` or itself, up to 3 high | itself |

- [ ] **Step 1**: the files, the item's `fuel` for `peat`, and a test of the pack (`content/mossholm_survival/tests/`) that burns it.
- [ ] **Step 2: Commit**: "Bring clay, peat and reeds".

### Task 6: valleys, flood plains, marshes and bogs

`version: 25`. All in `worldgen.ron` and `world/spawns/`. Numbers to start from, judged at gate A.

- [ ] **Step 1: Write the failing tests** in `tests/journey.rs`, shipped pack, seed 42: `a_valley_has_no_step` (along 200 lines
  across watersheds: no rise over 4 blocks in one that was not there without `waterside`); `each_place_of_the_water_is_on_the_map`;
  `a_marsh_is_low_and_near_water`; `nothing_flows_by_the_water`.
- [ ] **Step 2: The valley.** `valley_ceiling` = `course(level)` + a spline of `course(distance)` times a factor of `course(width)`:
  `[(50, 2), (110, 5), (240, 45), (300, 400)]`, the factor 1.6 at 9 wide, 1 at 16, 0.6 at 44. Under 8 wide, 400 more: a brook has none.
  One `waterside` change: `(slot: height, how: lower, by: "mossholm_survival:valley_ceiling")`. A range is so crossed by a valley, no
  longer by a cut.
- [ ] **Step 3: The places.** New tags: `wet` for all of these, `lowlands` for the plains, the savanna, the forest, the birch
  forest and the dark forest. Priorities of all the places of the delivery: deltas 5, glacier and oasis 4, marsh 3, bog 2, flood plain 1.

| Place | `within` | Where | Ground |
|---|---|---|---|
| `flood_plain` | `lowlands` | less than 130 blocks from a course 9 wide or more, give or take 30 by `ground_patches`, under level + 6 | grass; dirt 3, clay 2 |
| `marsh` | `lowlands`, but for the savanna | humidity over 0.15, less than 220 from water, in half of a slow noise (period 600), under level + 4 | grass, mud in patches; mud 3, clay 3 |
| `bog` | taiga, snowy taiga, dark forest | humidity over 0.05, a slow noise over 0.35, flat land (`roughness` under 8) | moss, podzol in patches; peat 5 |

- [ ] **Step 4: What grows there.** Surface rule `wet_bank`, priority 7: `course` 0 to 3 in `wet` biomes, mud. `reeds`, a scatter whose
  ground is mud alone, so along the water and in the marsh's patches, 1 to 3 high; a few birches and oaks far apart in the plain, none in the marsh, low spruces in the bog; irises are left for delivery 4. Grass and
  flowers of `open` and `conifers` take `wet` where they fit.
- [ ] **Step 5: What lives there.** `#mossholm_survival:wet` joins `otter`, `beaver`, `heron`, `frog`, `duck` and `moose`; no biome passes 0.60
  groups a chunk in all (the sum of `with_land`).
- [ ] **Step 6: Commit**: "Give rivers their valleys, their plains and their marshes".

### Gate A (the owner)

```sh
cargo nextest run --workspace --locked
cargo xtask world-report --seeds 42,7 --against target/geography/before2.ron --out target/geography/d
cargo xtask perf gate --only worldgen && cargo xtask perf gate --only far
```

| What | Good when | Else |
|---|---|---|
| `flood_plain`, `marsh`, `bog`: share of the land | 2 to 6 %, 1 to 4 %, 1 to 4 % | the distances, the noises' thresholds |
| `journeys through 3 regions or more` | half or more | the widths of the places first |
| The pass and the three measures of cost | the constraints above | fewer corners (128 blocks); then the places asked by batch for trees |
| In game, a river followed for 1 km | the owner likes its valley | the spline of step 2 |

### Task 7: where rivers begin, and lone pools

**Interfaces:** `CourseHead.mask: Option<String>`, written `where` (a field of rank 1 at most, tried where it is over 0);
`CourseSettings.pools: Vec<CoursePool>`, what a head says of its shape (`radius`, `depth`, `uneven`, `lobes`...) and `salt`,
`cell` (128 to 1024, a power of two), `chance` and `where`. At most 16 kinds. `Courses::lone_pools() -> &[Pool]`.

- [ ] **Step 1: Write the failing tests**: `a_head_asks_where` (none elsewhere, the next kind takes its turn);
  `a_lone_pool_stands_alone` (away from courses, hollows and each other by `blend`); `a_lone_pool_lies_level` (the land within `uneven`,
  none under the sea level, none on a slope); `a_pool_does_not_move_the_others` (a kind added by a pack); they count in `course(distance)`.
- [ ] **Step 2: Implement** with what heads have (`is_clear`, `lobes`, `pool_bends` without a neck). The level is the lowest of the places
  read, less one. A fragment adds, replaces and disables by name.
- [ ] **Step 3: The ice.** `version: 26` from here to task 8. Place `glacier`, within `snowy_peaks` and `alpine_forest`: less than 150
  blocks from a course or a pool, its level over 75, temperature under -0.45. Snow; packed ice 14, blue ice 6. `waterside`: raised by
  8 over level + 2 in its middle, then cut by crevasses (a ridged noise, period 60, 1 octave, over 0.75: 12 deep). Its river runs on
  blue ice: rule `glacier_bed`, priority 11. Head `ice_mouth`, `where` the same cold, tried first: a pool 8 to 14 across.
- [ ] **Step 4: The oasis.** Pool `oasis`, `cell: 1024`, `chance: 0.5`, where `desert_heart` is over 0.8, radius 9 to 18, depth 3. Place
  `oasis`, within `core:desert`, less than 50 blocks from any water: grass, acacias and savanna oaks close together, reeds. So a river
  that crosses a desert has green banks too.
- [ ] **Step 5: The bog's pools.** `cell: 128`, `chance: 0.6`, where the bog's noise and humidity hold, radius 4 to 9, depth 2.
- [ ] **Step 6: Commits**: the engine "Say where springs may be, and strew pools without a river", the content "Let rivers begin in the
  ice, and put water in the desert".

### Task 8: mouths

**Interfaces:** `CourseSettings.mouths: Vec<CourseMouth>`, at most 8 kinds: `name`, `priority`, `chance`, `where` (rank 1 at most), `width_from`,
`reach: (f32, f32)` (64 to 512 blocks), `arms: (u32, u32)` (2 to 7), `arm_width` (0.2 to 1 of the river's), `depth`, `rise` (how high the land
between them stands over the sea, 0 to 4). `Mouths::fans(..) -> Vec<Fan>`, a `Fan` being its apex, its arms (bends at the sea level) and
its land.

- [ ] **Step 1: Write the failing tests**: `every_arm_reaches_the_sea` (from the river, over fluid columns alone, to open sea past the
  fan, for every fan of seeds 1 to 5); `nothing_flows_in_a_fan`; `a_fan_leaves_other_rivers_alone`; `a_fan_needs_room` (under 2 arms in the
  sea, no fan at all, and the mouth is today's); `a_river_too_small_has_none`; chunk, estimate and far tile agree; `land_heights` holds.
- [ ] **Step 2: Implement.** The apex is where the last reach meets the coast. Arms leave it within 55 degrees of the reach's way, each way taken
  between two of the eight of `heads.rs` (no sine, no cosine), each two bends with a draw of its own, and end 24 blocks past the
  land. The land of the fan is raised **before** anything is carved (`Local::land`), from `rise` down to nothing over 48 blocks; arms
  then dig it at the sea level, where nothing is ever raised beside. An arm whose end is not in the natural sea is left out.
- [ ] **Step 3: The places.** Mouth `delta`: `width_from` 12, `reach` (160, 380), `arms` (3, 5), `arm_width` 0.45, depth 2, `rise` 1.5. Place
  `delta`, within `lowlands`: `course(mouth)` under 500, less than 110 blocks from a course 9 wide: grass and mud, clay 4, reeds in
  plenty, few trees. Place `mangrove_delta`, the same within `core:jungle`: mud, and the mangroves' placement takes it too.
- [ ] **Step 4: What lives there**: `heron`, `duck`, `crab` and `trout` by the tag `wet` or by name.
- [ ] **Step 5: Commits**: the engine "Let a river end in several arms", the content "End the large rivers in deltas".

### Task 9: meanders

`version: 27`. **Interfaces:** `CourseSettings.meander: Option<CourseMeander>`, `(reach: 0 to 24 blocks, width_from: 1 to 64)`.

- [ ] **Step 1: Write the failing tests**: `a_meander_keeps_its_level`; `a_meander_keeps_to_its_reach` (never farther than `reach` from the
  straight line, at 0 near its two nodes); nothing flows; without it every bend is today's.
- [ ] **Step 2: Implement** in `channel::bends`: a reach that goes down by nothing between its two nodes becomes three bends, drawn to one
  side then the other. Reaches with a step stay straight: a step is cut across their axis.
- [ ] **Step 3**: the pack takes `(reach: 18, width_from: 9)`. **Commit**: "Let slow rivers wind".

### Gate B (the owner)

The commands of gate A, into `target/geography/e`, and `cargo xtask long-tests long` (ten starts).

| What | Good when | Else |
|---|---|---|
| `journeys through 3 regions or more` | half or more | the places' widths |
| `journeys that begin in the cold` | a quarter or more | `glacier`'s level and temperature, then `rain` in the heights |
| `journeys that begin in a desert` | 0 | `rain` in the desert |
| Deltas on the map of each seed | 5 or more | `width_from`, `reach` |
| Cost | the constraints above | take `meander` out, then as at gate A |
| **The walk**: a river of the report, from its ice to its delta | the owner says so | |

### Task 10: the example, and the pages

- [ ] **Step 1: `content/examples_land`** gains a place (`within` a region of the game), a lone pool and a mouth of its own, and its test.
- [ ] **Step 2: The pages.** `MODDING_SURFACE.md`, "The land"; ADR 0015 and ADR 0016, amendments dated the day of the work, Proposed;
  `GLOSSARY.md` (place, rank, fan); `DESIGN.md` of `game_worldgen`, "Fields" and "Watercourses"; `worldgen.md`, R4b closed here;
  `geography.md`, the table of `course(...)`; `ROADMAP.md`; `OWNER_CHECKS.md`, the walk.
- [ ] **Step 3**: `cargo xtask codemap`, `pack-reference`, `engine-names`, `modding-surface`, `deps-check`. **Commit**: "Show the places of
  another pack, and write down what water makes".
- [ ] **Step 4: Review.** The `reviewer` agent on the whole branch.

## Packs and scripts

- **Data**: places, their conditions, the relief by the water, springs, lone pools, mouths, meanders, how far water is felt. In the
  code: the grid's 64 blocks and the limits above, which protect the server.
- **Other packs**: add, replace and disable each by name; aim at the game's places by `#mossholm_survival:wet`; be `within` a tag of
  another pack.
- **Scripts**: none, as for the land (ADR 0015).
- **Not covered**: ambiences and skies still name places one by one (`MS-37`).

## Done when

- The CI, or the owner, says every test passes; no golden moved.
- Gate B holds, and the owner has walked one river from ice to sea.
- A world made before opens with its land as it was.

## As built

Where the code went otherwise than the tasks above, and why.

- **`course_relief`**, not `waterside`: the engine names mechanisms (INV-16).
- **`course(..)` without courses is not refused**: it reads what there is far from all water. A pack may take the courses away, and the
  game's own fields read them.
- **A brook has a narrow valley**, where the plan gave it none: a spur of high land would have crossed the valley of its river. Sides
  climb at most about 2 blocks for one, or a range was cut by a wall.
- **Flood plains and marshes are judged by the ceiling of the valley**, not by the land's height, which a field cannot read.
- **No bog in the snowy taiga**: rain would fall there in the midst of snow.
- **It rains more on the heights** (`rain`, 3 times the massif more). Without it no river of the world began on one: water leaves
  a massif on every side before enough of it has met. Found by the first run of the tests, then counted by a model of the pass: 16
  to 28 rivers a world now begin in the ice, 0 to 2 before. A glacier is where the massif and the cold say, not over a height.
- **The pools of a bog ask for its climates** (`is_deep_bog`): by the noise alone three in four lay in plains and jungles. Not by
  `biome(..)`: a field that names every region makes the land refused to a pack that takes one away. And a bog goes before a marsh,
  which its own pools would else call.
- **Reeds are two blocks**, a stem and a head, as kelp is.
- **A lone pool is never where `course_relief` changed the land**: it would be felt by the fields and move its own ground.
- **The land of a delta is a tongue along each arm** (`spread`), not a sector: the sea comes in between, and no arm is shut in.
- **The last reach before the sea does not wind**: its arms leave from its straight line.
- **The way to the mouth grows by 1,024 blocks a corner at most**, or a delta would end along a side of the grid beside a pool.
- **Lone pools have a cap in all** (524,288 squares that try): their work comes before the first chunk, and a pack decides of it.
- **A shipped place is taken away by its field**, not by `disable`: the game's rules and plants name it.
- **Names are the salts** of pools and mouths: one thing less to keep unique.
- **`meander` has a default** (no bend) and is written over whole by a pack, as `shore` is.

## What the gates said (2027-01-01)

- **Tests**: all 7,612 pass at `5d764fa94`.
- **Map**, seeds 42 and 7: flood plain 3.8 and 4.1 % of the land, marsh 3.6 and 3.1, bog 2.7 and 2.2, glacier 0.3; 59 and 67 deltas.
  Of the journeys of 4 km or more, 99 % and more cross 3 regions (90 and 87 before) and 19 and 24 % begin in the cold; 3 and 2 begin in a
  desert, where none was wanted. 19 and 14 rivers begin without a pool (0 and 1 before), on the heights, where none has room.
- **Cost**: a cold chunk went from 2.5 to 4.05 ms. Each of the 1,800 places where a tree might stand around it asked the fields of the
  marsh, of the flood plain and of the delta, for a tree of another region; the region is asked first since: 3.5 ms, on a machine some 16 % slower that time (the caves, untouched,
  say so). A far tile said the rest, 1.35 to 2.2 ms with no tree at all: each place worked out again what the land had just been
  given. They share its registers now (`Program::run_asking`).
  Then a profile of the bench, where three guesses had failed: 3.2 to 2.5 ms for the cold chunk, 1.85 to 1.39 for the far tile, under their
  debts (2.7 and 1.6). Two thirds of a cold chunk were its trees: each list of trees asks the climate of its
  candidates everywhere, so each biome added cost something in all the others. The climate of a chunk column is bounded first
  now, and the lists of trees it leaves no room for are not asked (`fields/bounds.rs`): 300 climates read instead of 1,800. The far tile looked for hollows
  4,600 times in a tree of tiles, measured every arm of a delta it was far from, and looked up the courses of a square eight times over.
  The world is the same to the bit: 5,600 chunks and 11,000 far tiles of two seeds compared with the code before, along the rivers, the deltas and the pools too.
  The gate passes since (2027-01-02, `6a5b0bf00` merged): cold chunk 2,487 µs, warm 298, caves 846; far tile 1,408 estimated, 9,725 exact.
  The two cold measures are within their debts, not yet within their budgets (1,500 and 1,000).
- **The walk**: the owner's, to come.

## Before delivery 3

What a reading for upkeep found, in the order to do it, once the tests of this delivery pass. None of it changes a block.

1. **Pin the new water.** The frozen files hold no lone pool, mouth, meander, `course_relief` nor place, so nothing says when their land
   moves. A second frozen file with one of each, its own hash of the pass and two chunks of each kind; those there stay as they are.
   The new values are the owner's to accept (INV-15). First, for it protects all the rest.
2. **One function runs a program over a list of places.** That one which reads the fluid is never run without it is done: `Program::run`
   says so itself (`debug_assert`).
3. **One `where`.** "There where a field is above 0" is written six times in the generator and three in the validation, and an unknown
   field does not mean the same in all. One `Mask`, one `check_field`: deliveries 3 and 5 add more of them.
4. **What each kind of water does to the bounds of the land** goes beside the kinds (`CourseSettings`), taken apart field by field so that
   a new kind does not compile until it is counted. It was forgotten twice here.
5. **`Taken::of` counts lone pools too.** Harmless today, since they are laid last.
6. **The order of the changes of a shape, and "the highest priority, then the first name"**, are each written once.
7. **The rules of the biomes leave `validate_worldgen`**, before geology adds its own; the distance to a segment has one place.

## Left for later

- Arms that divide again and join, rivers in braids: "Network of arms" in `geography.md`.
- Ice caves under the glacier and hot springs: delivery 3.
- Clearings, old woods and edges of woods: local places too, with the regions of delivery 4.
