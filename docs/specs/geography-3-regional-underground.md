# Geography 3: the regional underground. Implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** what is under one's feet depends on where one is: a country of granite, one of white limestone full of caves, one of ash and
lava. A cliff shows its layers, each country has an ore it is good for, and things to find that no other has.

**Architecture:** two fields of the place choose a province, as the climate chooses a biome, and a province is a pile of rocks by height,
lifted by a slow fold. It is known for each chunk column from nine points, once, and only says which block stands where the one
`default_block` did. Ores take the look of the rock they are in; caves may ask where they are. All the rest is the game pack's data.

**Tech stack:** Rust (`game_content`, `game_worldgen`), RON packs, `cargo xtask world-report`, `worldmap --census`.

**Spec:** [`geography.md`](geography.md), "Geology (delivery 3)" and "Delivery 3".

**Status:** approved by the owner on 2027-01-02.

## Global constraints

- **Agents do not compile.** A step "Owner runs" gives the command and what must be seen; until then a commit says "not
  compiled". Tests are written before the code all the same.
- Everything in the repository is in English. Engine code names no game thing (`cargo xtask engine-names`): it says `province`,
  `layer`, `fold`, `shell`, never granite, karst nor geode.
- Every new setting may be left out, and the land is then today's, byte for byte: no golden moves, `GENERATOR_VERSION` stays 3, the five
  frozen files are not touched. Worlds already made keep their land.
- `worldgen.ron`: `version` 30 becomes 31 in task 4, and one more in each of tasks 5, 6, 7 and 8. No salt, block or biome is renamed.
- Nothing flows when it is generated (INV-33). A chunk never reads another one.
- **Cost**: `worldgen-surface-cold`, `far-tile-estimated` and `far-tile-exact` stay under their debts (2.7, 1.6 and 11.5 ms; 2.49, 1.41
  and 9.73 today), `worldgen-caves` under its budget (2 ms; 0.85 today).
- **The stop rule**: the compressed bytes of a census rise by a quarter at most (gate A). Past it, layers are taken out before any
  other task is begun.
- No new dependency. One commit a task, then a fast-forward merge into `mossholm/foundation`, no push.

## What changes since the design

- **The rocks are drawn already.** Andesite, diorite, granite, calcite and tuff are in the pack as pictures the owner accepted on 2027-01-02, and
  so are their ores (`tools/pixel_art/art/lodes.py`; the five of coal in the pack, the others ready). No block wears them. This delivery gives
  them one, and **draws nothing new**: with stone and the two sandstones, that is eight rocks.
- **Cobbled, polished, bricks** of each rock belong to the art workshop, whose 42 studies wait for the owner. Here a rock drops itself.
- **A rock says what each ore becomes in it**, and not each vein by rock: a pack that adds a rock brings its ores with it, and the veins
  of the other packs follow without being written again.
- **Provinces meet along an upright face**, as at a fault. Slanted, every chunk near a border would be mixed from top to bottom.

## Review focus

What the design implies and could be forgotten; each has its test in the task named.

1. **A player who begins in a country without stone** must have their first pickaxe and furnace: every recipe of cobblestone that a start
   needs takes any rock (task 4).
2. **No province without coal nor iron within reach of a stone pickaxe** (task 5).
3. **The far view and the chunk must show one rock** on a cliff, also across a border of provinces and under a fold (task 3).
4. **A plant, a boulder, a glow worm that asks for stone** is at home on any rock (task 4).
5. **A hollow geode beside the water of a cave** would let it run: it does not stand there (task 7).
6. **A deep chunk proved to be one rock must be so**, with a fold and a border that cross it (task 2).

## Files

| File | What it is for |
|---|---|
| `game_content/src/worldgen/geology.rs` (new) | `GeologySettings`, its rules, the order of its parts |
| `game_content/src/worldgen/fields.rs`, `fields/graph.rs`, `graph/builder.rs` | The node `province` |
| `game_content/src/worldgen/fragments.rs`, `fragments/land.rs` | What a pack adds, replaces, takes away |
| `game_content/src/worldgen/veins.rs`, `caves.rs`, `caves/biomes.rs`, `caves/pools.rs` | `shells`; `where`, `within`, `provinces` |
| `game_worldgen/src/rocks.rs` (new) | `Rocks`, `RockColumn`: which rock stands where |
| `game_worldgen/src/chunk.rs`, `ground.rs`, `lib.rs`, `far.rs` | The rock in the place of the one block |
| `game_worldgen/src/veins.rs`, `caves/` | Ores by rock, shells, conditions |
| `game_worldgen/examples/worldmap/`, `support/world_report.rs` | Provinces drawn and counted, mouths and caves that can be walked |
| `content/mossholm_survival/` | Five rocks, their ores, provinces, caves, springs |

---

### Task 0: what is there is counted first

Before any change, so that the baseline has the lines that judge the delivery. This takes in ticket WG-03.

**Interfaces:** produces `examples/worldmap/caves.rs` with `mouths(generator, center, radius) -> Vec<Mouth>` and
`walk(generator, mouth: &Mouth, budget: usize) -> Walk`; `struct Mouth { at: (i32, i32, i32), cells: usize, censored: bool }`,
`struct Walk { deepest: i32, cells: usize, returns: bool, ended: bool, seen: BTreeMap<BlockId, usize> }`.

- [ ] **Step 1: Write the failing tests** on land drawn by hand: `a_mouth_split_by_a_chunk_is_one`, `two_mouths_in_a_chunk_are_two`,
  `corners_do_not_join`, `the_middle_of_a_ring_is_a_cell_of_it`, `a_mouth_on_the_edge_is_told_apart` (`censored`),
  `a_shaft_lets_no_one_back` (`returns` false), `a_spent_budget_is_not_a_closed_cave` (`ended` false).
- [ ] **Step 2: Implement.** A mouth is the breached cells that touch by a side. The walk goes from cell to cell where a body of 2 blocks
  stands, up one block and down three at most; `returns` is the same walk from the deepest cell to the mouth, up one block at most.
  `seen` counts the blocks that touch the air walked through.
- [ ] **Step 3: `--entrances R`** keeps its lines and gains after them: mouths, those that can be walked 20 blocks down, those one comes back
  from, ores seen for each 100 cells. `--census` keeps its lines.
- [ ] **Step 4: Commit**: "Count the mouths of the caves and the caves one can walk".

### Task 1: the baseline (the owner)

- [ ] **Owner runs**, the machine idle, and keeps the folder:

```sh
mkdir -p target/geography && cp content/mossholm_survival/world/worldgen.ron target/geography/before3.ron
for s in 42 7; do for c in 0,0 6000,-9000 -14000,4000; do
  cargo run --release -p game_worldgen --example worldmap -- --seed $s --center $c --census 12 --layers -12,8 >> target/geography/census3-before.txt
  cargo run --release -p game_worldgen --example worldmap -- --seed $s --center $c --entrances 24 >> target/geography/caves3-before.txt
done; done
```

### Task 2: provinces and their rocks

**Interfaces** (`game_content::worldgen`), all of it left out today:

```ron
geology: Some((
    // Two fields of the place alone; a province is chosen by them as a biome is by its climate.
    axes: ("ns:crust", "ns:age"),
    // A field, in blocks: how far the layers are lifted there. Left out, they lie level.
    fold: Some("ns:fold"),
    // The rocks that are more than a block: what each ore becomes in them (task 5).
    rocks: [(block: "ns:pale", veins: {"ns:seam": "ns:pale_seam"})],
    provinces: [
        (
            name: "ns:old_land",
            at: (0.4, -0.2),
            spread: (0.2, 0.2),          // half widths, (0, 0) where left out
            // From the top down: each from that height up, the last one all that is under.
            layers: [(block: "ns:pale", from: Some(60)), (block: "ns:base", from: Some(-20)), (block: "ns:dark")],
        ),
    ],
))
```

- `GeologySettings { axes: (String, String), fold: Option<String>, rocks: Vec<RockSettings>, provinces: Vec<ProvinceSettings> }`;
  `RockLayer { block: String, from: Option<i32> }`.
- `FieldNode::Province(String)`, written `province("ns:old_land")`: how far inside it a place is, in the units of the axes: the distance to the
  nearest of the others less the distance to this one. Above 0 in it, 0 on its border, under 0 outside. Rank 0.
- `Rocks::new(seed, settings, graph, registry) -> Result<Option<Rocks>, WorldGenError>`;
  `Rocks::column(&self, cx: i32, cz: i32) -> RockColumn`; `RockColumn::at(&self, i: usize, y: i32) -> BlockId`;
  `RockColumn::only(&self, y_min: i32, y_max: i32) -> Option<BlockId>`; `Rocks::alone(&self, x: i32, y: i32, z: i32) -> BlockId`, bit for bit
  the same as the column's.
- `WorldGenerator::province(&self, x: i32, z: i32) -> Option<&str>`.

| Rule refused at load | Bound |
|---|---|
| provinces | 1 to 16, names unique |
| layers of one | 1 to 8, `from` going down, the last without one, and no other |
| `fold` | its bounds within ±64 blocks |
| `axes`, `fold`, and a field that `province` reads | rank 0 behind them; 16 noise octaves in all |
| a block | `check_land_block`: a full solid cube |

- [ ] **Step 1: Write the failing tests of the settings** in `geology/tests.rs`: `every_mistake_is_refused_at_its_path` (each line above),
  `left_out_it_changes_nothing`, `a_province_is_refused_behind_itself` (an axis that reads `province`), `a_pack_adds_replaces_and_takes_away`
  (a fragment's `geology: (rocks: [..], provinces: [..])` by name, `disable`, `without: [geology]`).
- [ ] **Step 2: Write the failing tests of the rocks** in `rocks/tests.rs`: `the_nearest_province_is_there` (against each one measured, 2,000
  places), `a_field_says_the_province_it_is_in` (`province(..)` above 0 where the column is that one's, but within 16 blocks of a border),
  `layers_follow_the_fold`, `a_column_is_the_same_alone` (`alone` against `column`, across chunk borders, below 0 too), `only_one_rock_is_only_one`
  (`only` against every cell, on 500 chunks with a border or a fold in them).
- [ ] **Step 3: Implement the rocks.** The three fields are run at the corners of squares of 16 blocks (nine for a chunk column, aligned
  on the world: `Program::over`), straight between, as the caves' region is. Each block column then has its province (`u8`) and its fold (whole
  blocks, `i16`). `RockColumn` keeps them with, for each province there, the least and the most fold: `only` asks those alone. One
  `ColumnCache<RockColumn>` beside the others.
- [ ] **Step 4: Write the failing tests of the chunks** in `tests/generate/rocks.rs`: `a_chunk_is_its_columns_and_their_rocks` (every solid cell
  that is neither ground, vein nor cave cover is `Rocks::alone`'s), `a_deep_chunk_of_one_rock_stays_uniform`, `the_five_frozen_files_do_not_move`
  (their tests, unchanged).
- [ ] **Step 5: Implement.** `chunk::deep` asks `only`, and fills by columns where there are two; `fill_chunk` asks the rock where it
  wrote `default_block`. Without `geology` no line is run that was not before. `Veins::new`: an `into` left out is every rock of the geology,
  the `default_block` included.
- [ ] **Step 6: Commit**: "Lay the rocks by provinces and layers".

### Task 3: the rock shows, near and far

**Interfaces:** the word `"rock"` in the place of a block's name, in `top`, `filler` and `layers` of a biome and of a surface rule, and in a list of `ground`:
the rock of the place, any of them in a list. `enum Matter { Block(BlockId), Rock }` in `ground.rs`; `Ground::at(depth) -> Option<BlockId>` where
`None`, as today, is the rock: a top or a filler of rock gives it too.

- [ ] **Step 1: Write the failing tests**: `a_cliff_shows_its_layers` (a rule of slope with `top: "rock"`: each top is the rock at its own height),
  `near_and_far_show_one_rock` (tops of 200 tiles of each path against the chunks, half of them over a border of provinces),
  `without_geology_rock_is_the_default_block`, `a_list_that_names_the_rock_takes_them_all`.
- [ ] **Step 2: Implement.** `top_block_at` and the estimated tile ask `Rocks::alone` for a top of rock, and for no other column.
- [ ] **Step 3: Commit**: "Let the ground be the rock of the place".

### Task 4: five countries

Settings version 31.

**Blocks.** `granite`, `diorite`, `andesite`, `calcite` and `tuff` came with the work on textures, each dropping its cobbles as stone does.
Here they only get their hardness: `ticks` 90 for granite and diorite, 80 andesite, 50 calcite, 40 tuff, the cobbles too.

**Recipes.** A new tag of blocks, `mossholm_survival:tool_rock`: cobblestone and the five cobbles (an item is in the tags of the block it places). The
five stone tools, what mends them, and the furnace take `"#mossholm_survival:tool_rock"`. The others keep cobblestone: stone lies under every
province.

**Provinces**, by `crust` (how much of the earth's crust is raised: a noise of 7,000 blocks, 2 octaves, and half of `massif`) and `age` (a noise of
5,000 blocks, 2 octaves). `fold`: a noise of 700 blocks, 2 octaves, ±28. The middle, where every world begins, is the basin. Both axes are 0 there and
grow to what they are over 1,500 blocks. Boxes, measured on the noise itself for four seeds: the basin has 30 % of the land, the others 14 to 21 %
each; about 1,000 blocks across; half of the massifs are granite.

| Province | Where | Layers, from the top down (`from`) |
|---|---|---|
| `old_basin` | the lowlands, and the start | stone 46, sandstone 34, stone 4, calcite -18, stone -150, granite |
| `granite_massif` | high crust | granite 120, diorite 96, granite -60, diorite -90, granite |
| `white_karst` | low crust, old | calcite 72, stone 62, calcite -46, stone -150, diorite |
| `ash_lands` | young crust | tuff 84, andesite 66, tuff 48, andesite -12, stone -150, diorite |
| `grey_shield` | old, middling | andesite 70, stone 30, diorite -30, stone -150, granite |

- [ ] **Step 1: The words of the rock**: the five rules and biomes of `worldgen.ron` that write stone on purpose (`sea_stone` and the boulders keep it)
  say `"rock"`: bare slopes, summits, scree under gravel. The boulders' stem stays stone. Lists of `ground` and the glow worm that name stone name
  the rock.
- [ ] **Step 2: The report** gains, from `WorldGenerator::province`: the share of each province, the mean size of one (blocks across), the biomes
  over each, the provinces under each biome. A map `--layer provinces`, and `section` shows the rocks by their colours.
- [ ] **Step 3: Write the failing tests** (`shipped.rs` beside those there): `every_start_finds_tool_rock` (ten seeds, in the 30 blocks under the spawn),
  `a_province_lies_under_three_biomes`, `every_recipe_of_a_start_takes_any_rock`.
- [ ] **Step 4: Commit**: "Lay five countries of rock under the land".
- [ ] **Gate A: owner runs** what task 1 ran, into `census3-after.txt`, then `cargo xtask all` and `cargo xtask perf gate --only worldgen`, then `--only far`.
  **Stop** if the bytes of the census rise by more than a quarter. Then a look, in a new world: a cliff shows level bands, folded, the same from
  300 blocks away; the five rocks side by side.
  **Measured on 2027-01-02**, two seeds at three places each: the chunks weigh 5.8 % more in all (4.1 to 9.7 by place), as many are uniform but for 0.2 %,
  generating one takes as long, and the caves are the same to the cell. Still to run: `cargo xtask all`, the perf gate, the look.

### Task 5: each ore in its rock

**Blocks.** An ore in another rock is a block of its own, that drops and is mined like the first, tag `ores`. Pictures: `art/lodes.py`, those
accepted on 2027-01-02, put in the pack by its `install`; none is drawn here. Fourteen pairs, not twenty: a rock that lacks an ore is a country that
lacks it. (Twelve at first: the massif, all granite and diorite, would have had no coal.)

| | granite | diorite | andesite | calcite | tuff |
|---|---|---|---|---|---|
| coal | x | x | x | x | x |
| iron | x | x | x | x | |
| copper | | x | x | | x |
| gold | x | | | | x |

Sandstone has none: a vein goes round it.

**Interfaces:** `RockSettings.veins: BTreeMap<String, String>` (task 2 reads it, nothing uses it before). A vein that takes a cell of a rock writes what
that rock makes of its block; a rock that says nothing of it is left as it is, the vein goes round it. The `default_block` and a rock not in `rocks` take the
block itself. `VeinSettings.mask: Option<String>`, written `where`: a field of rank 0 or 1, above 0 at the middle of the vein, asked after its region.

- [ ] **Step 1: Write the failing tests**: `a_vein_across_two_rocks_wears_both`, `a_rock_that_refuses_an_ore_keeps_its_place`,
  `veins_without_geology_do_not_move`, `each_province_has_coal_and_iron` (shipped settings: both within 60 blocks under the ground, 200 places of each
  province), `each_province_is_best_at_something` (by the count of ores over the same places: one of the four, or the stones of task 7, is
  there at least half again as common as in the middle of the others).
- [ ] **Step 2: Implement** in `Veins::new`: for each kind, what it writes for each block of `into`.
- [ ] **Step 3: The veins** of the pack: coal best in the basin (seams in its sandstone and stone), iron in the shield, copper in the ash lands,
  gold in the massif. Each keeps a share everywhere. By `into`, and by a `where` that reads `province(..)`. Lodes keep their salts.
- [ ] **Step 4: Commit**: "Give each ore the look of its rock, and each country an ore".

### Task 6: caves that know where they are

**Interfaces:** `where: Option<String>` on each term and each pool of `caves`; `within: Vec<String>` (biomes of the land above, by name or tag) and
`provinces: Vec<String>` on a cave biome, both empty for everywhere. A term's field is read on the nodes the region is, straight between.

- [ ] **Step 1: Write the failing tests**: `a_term_stays_where_it_is_told` (no cell it opened where its field is 0 or less),
  `a_proof_holds_with_conditions` (the proofs of `caves/tests.rs`, on settings with a `where` on each kind), `a_pool_told_where_stays_still` (the
  tests of `caves/pools` with one; the four sides and the bed of every cell are asked of the same field),
  `a_cave_biome_asks_what_is_above`, `caves_without_conditions_do_not_move`.
- [ ] **Step 2: Implement.** A term whose field is 0 or less on every node of the chunk column costs no lattice. A pool asks the field at each
  column it asks its noise at. A cave biome that is not allowed is passed over, before the nearest climate is taken.
- [ ] **Step 3: The pack**: in the karst, a term of wide chambers from the surface's seal down to -60, and more tunnels; its cave biome, pale, with
  stalactites; pools of water from 20 down to -40, where its caves are flooded. In the ash lands, lava from -120 rather than -178. Under
  `mossholm_survival:glacier`, ice caves: a floor and a ceiling of packed ice, spikes of blue ice where the pack has them, else none.
- [ ] **Step 4: Commit**: "Open the limestone, flood some of it, and put ice under the glacier".

### Task 7: geodes

**Interfaces:** `VeinSettings.shells: Vec<VeinShell>`, `VeinShell { block: String, thick: f32 }`, from the outside in; `hollow: bool`; `bud:
Option<(String, f32)>`, a block and its chance, in the cells of air that lie on a floor of the last shell. What is inside the last shell is the vein's
`block`, or air. `fill` is the block's alone; the shells are whole.

- [ ] **Step 1: Write the failing tests**: `shells_lie_one_in_the_other`, `a_hollow_is_closed` (every cell of air touches air or a shell, before the caves
  are carved), `a_hollow_stays_under_the_seal` (no cell above its column's limit nor its seal), `no_hollow_touches_a_pool` (10,000 tries against every
  bowl), `two_chunks_agree_on_a_geode`, `a_geode_opened_by_a_cave_lets_nothing_run`.
- [ ] **Step 2: Implement.** A hollow kind stands only where no bowl of `caves.pools` meets its box, a block wider: pure of the seed, so every chunk
  agrees. A cell of air is written only under the limit and the seal of its column, and the lining's block elsewhere.
- [ ] **Step 3: The pack**: geodes of amethyst in the ash lands and the shield: a crust of calcite, a lining of `amethyst_block`, hollow, `crystal_bud` inside. Radius 3 to 5, one for about 120 by 120 blocks there.
- [ ] **Step 4: Commit**: "Hide geodes in two of the countries".

### Task 8: hot springs

Files of the pack alone: if one needs engine work, that is a hole of the mechanisms and is written down here.

- [ ] **Step 1**: a kind of `courses.pools`, `mossholm_survival:hot_spring`, `where` a field above 0 in the ash lands on calm ground; radius 4 to 9, a basin in
  steps; a local place of the same name around it: a ground of tuff and calcite, no tree. A surface rule lays `magma_block` in patches on its bed, the
  rest tuff.
- [ ] **Step 2**: steam over it (the pack's particles), its sound; the biome in the lists that name wet places. The water stays ordinary water: one that
  heals is a block of its own, and waits for a reason in the game.
  **As written**: no basin in steps. The shape of a bed and of its banks is one for all the courses (`courses.bed`, `banks`), and a pool has none of
  its own: that is the hole this task found.
- [ ] **Step 3: Write the tests**: `hot_springs_lie_in_the_ash_lands`, `a_hot_spring_is_still`.
- [ ] **Step 4: Commit**: "Let hot springs rise in the ash lands".

### Task 9: another pack's, and the pages

- [ ] **Step 1: `content/examples_land`** gains a rock with its coal, a province that uses it, and a cave term `where` that province is, with its test.
- [ ] **Step 2: The pages.** ADR 0110, Proposed: geology apart from the surface, and its cost in chunks. `MODDING_SURFACE.md`, "The land"; `GLOSSARY.md`
  (province, fold, shell); `DESIGN.md` of `game_worldgen` and of `game_content`; `caves.md`, `veins.md`; `ROADMAP.md`; `CREDITS.md`; `OWNER_CHECKS.md`.
- [ ] **Step 3: A sixth frozen file**, `worldgen_rocks.ron`: a border of provinces, a fold, a vein across two rocks, a term and a pool told where, a
  geode; two chunks of each. The owner's to accept (INV-15).
- [ ] **Step 4**: `cargo xtask codemap`, `pack-reference`, `engine-names`, `modding-surface`, `deps-check`. **Commit**: "Show the rock of another pack, and
  write down the geology".
- [ ] **Step 5: Review.** The `reviewer` agent on the whole branch, then the `maintainer` one.
- [ ] **Gate B: owner runs** `cargo xtask all`, the perf gate, the census and the caves of task 1 again, then walks the underground.

## Packs and scripts

- **Data**: axes, fold, provinces and their layers, what ores become, where veins, caves and pools are, shells. In the code: the squares of 16 blocks
  and the bounds above, which protect the server.
- **Other packs**: add, replace and disable a province by name, and add to what a rock says of veins; a new province takes the land nearest to it from the others;
  replace
  the axes or the fold by writing their fields over; the ground takes any
  rock by the word `"rock"`; a vein takes them all when `into` is left out, and some by a tag not yet (`MS-44`).
- **Scripts**: none decides the land (ADR 0015). Which province a place is in is not told to them yet: a line `MS-` in the roadmap.
- **Shown**: five rocks and twelve ores, drawn; names in two languages; the ambience of the springs.
- **Kept**: a world made before keeps its land and its one rock; the new blocks can be placed in it.
- **Server**: nothing in the tick, no new setting of `server.ron`.

## Done when

- A cliff shows its layers near and far, one province lies under three regions, and the stop rule holds.
- Every start can make its stone tools, whatever is under it.
- The CI, or the owner, says every test passes; no golden moved.
- The owner has walked a limestone cave, opened a geode and found a hot spring, their coordinates given by the report.

## Decided here, to correct if wrong

1. Stone stays the commonest rock, and lies under every province.
2. Provinces are larger than biomes: 2 to 4 km across.
3. Any rock makes the first tools and the furnace. What is built of stone still asks for cobblestone.
4. No country is needed to progress: each has coal and iron, and is only better at something.
5. Twelve ores in other rocks, not twenty: coal is not in granite, nor gold in limestone.
6. Nothing new is drawn. Basalt, marble and slate may come with the regions of delivery 4.

## Gate B, 2027-01-02

On `308431113`, the map tool's census (`--census 12`, chunk layers -12 to 8) before and after, seeds 42 and 7, by center:

| Seed, center | Bytes before | After | Change |
|---|---|---|---|
| 42, 0,0 | 3,600,634 | 3,723,545 | +3.4 % |
| 42, 6000,-9000 | 3,520,747 | 3,721,259 | +5.7 % |
| 42, -14000,4000 | 4,374,996 | 4,704,199 | +7.5 % |
| 7, 0,0 | 3,702,702 | 3,846,702 | +3.9 % |
| 7, 6000,-9000 | 2,263,261 | 2,323,174 | +2.6 % |
| 7, -14000,4000 | 3,204,130 | 3,341,238 | +4.3 % |

Time a chunk: +13 % in all (-6 to +22 % by place), one pass each. Mouths of caves: 302 before, 301 after; cave air the same to 0.1 %. `perf gate` PASS, the machine at a load of 6 to 10: cold 2,679 µs (+6.6 % over
its baseline), warm 364 (+21.3 %), caves 889 (+9.8 %), far tiles 1,545 (+8.9 %) and 10,190 (+6.5 %). `cargo xtask all` on `e36b028a4`: all but two
tests of 7,771, one of them this delivery's, mended since.
