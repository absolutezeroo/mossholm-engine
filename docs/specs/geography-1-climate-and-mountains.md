# Geography 1: climate and mountains. Implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** height makes cold, mountains become five regions with real ranges, and each existing region of the land gets a relief
or a ground of its own.

**Architecture:** almost all of it is data: the climate and the shape of the game pack read new fields made of nodes that
exist. The engine gains two things, tags of biomes and a soil by biome; the world report gains three lines.

**Tech stack:** Rust (`game_content`, `game_worldgen`, `game_server`), RON packs, `cargo xtask world-report`.

**Spec:** [`geography.md`](geography.md), delivery 1, approved by the owner on 2027-01-01.

**Status:** waiting for the owner's approval. No code.

## Global constraints

- **Agents do not compile.** No `cargo` but by the owner. A step "Owner runs" gives the command and what must be seen; until
  then the commit message says "not compiled". Tests are written before the code all the same.
- Everything in the repository is in English. Engine code, its comments and messages name no game thing (`cargo xtask
  engine-names`).
- Every new setting may be left out, and the result is then today's, byte for byte: no golden of
  `crates/game_worldgen/tests/` moves, `GENERATOR_VERSION` stays 3, the files of `tests/data/` are not touched.
- `content/mossholm_survival/world/worldgen.ron`: `version` 22 becomes 23 in task 5 and 24 in task 6. No salt, block or biome
  is renamed.
- No `unwrap`, `expect` or indexing of untrusted data outside tests. No `HashMap` iteration. Floats by the rules of
  `crates/game_worldgen/AGENTS.md`.
- No new dependency, no new block, no new texture: all blocks named here exist.
- One commit a task, then a fast-forward merge into `mossholm/foundation`, no push.

## Review focus

What the design implies and could be forgotten; each has its test in the task named.

1. **A world made before**: its land must not change and its mountain animals must still come, though its biomes have no tags
   (task 2).
2. **A tag nobody has** (`"#ns:hights"`): refused at load with its place in the file, never an empty list in silence (tasks 1
   and 2).
3. **A soil 32 blocks deep across a chunk border**: the same blocks from both chunks, and no chunk wrongly proved uniform
   (task 3).
4. **Rivers on lifted land**: they now run up to 100 blocks higher and drop at the foot of the ranges; nothing may flow when
   generated (task 5).
5. **Dunes and terraces at their region's border**: no step in the land where the biome changes (task 6).

## Where the numbers come from

The fields were tried on a statistical model of the noises (numpy, the same construction as the generator's, other seeds,
seeds 42 and 7). It gives back the shares measured on the real generator within 3 points (mountains 27 to 28 % against 25 %),
so its numbers are fit to start from. They are judged again on the real maps at the gates.

| Share of the land, in % | Today | After |
|---|---|---|
| Bare mountains | 28 | 6 |
| Snowy peaks | 0 | 6 |
| Alpine forest | 0 | 7 |
| Alpine meadow | 0 | 3 |
| Foothills | 0 | 6 |
| Cherry grove | 2 | 2 |
| The nine lowland regions | 70 | 70 |
| Highest land, blocks | about 110 | about 265 |
| Height passed by 1 % of the land | 70 | 155 |

**What the model ruled out**: foothills as a wide band of erosion would take 27 % of the land, since a box wins over far
points well outside itself. A thin box gives 6 %.

## Files

| File | Change |
|---|---|
| `crates/game_content/src/worldgen.rs` | `BiomeSettings.tags`, `.soil`, `SoilLayer`, `is_named`, `with_tags_of`, `deepest_soil`, `biomes_of` |
| `crates/game_content/src/worldgen/{validate,surface,veins}.rs`, `features/{validate,scatter}.rs` | judge tags and soils |
| `crates/game_worldgen/src/{features,surface,veins,biome,build,chunk,lib}.rs`, `features/{anchors,crowns,scatter}.rs` | follow them |
| `crates/game_server/src/{loot,startup}.rs`, `opening/database.rs` | tags for spawns and loot |
| `crates/game_worldgen/examples/worldmap.rs`, `worldmap/content.rs`, `support/world_report.rs`, `crates/xtask/src/world_report.rs` | three lines, `--with` |
| `content/mossholm_survival/world/{worldgen.ron,spawns/,skies/day.ron}`, `assets/ambiences/crickets.ron` | the land |
| `content/examples_land/` | the example |
| `docs/` | ADR 0015 amendment, `MODDING_SURFACE.md`, `GLOSSARY.md`, `OWNER_CHECKS.md`, `ROADMAP.md`, `DESIGN.md` of the two crates |

---

### Task 0: the baseline (the owner)

- [ ] **Step 1: Owner runs**, the machine idle, and keeps the folder:

```sh
cargo xtask world-report --seeds 42,7 --out target/geography/before
cargo run --release -p game_worldgen --example worldmap -- --seed 42 --climate 400 --scale 64 > target/geography/before/climate.txt
cargo run --release -p game_worldgen --example worldmap -- --seed 42 --census 12 > target/geography/before/census.txt
cargo xtask perf gate
```

Nothing to commit. `perf gate` writes its run in `perf/history/`, which later gates are compared with.

### Task 1: tags of biomes in the land

**Files:** modify `crates/game_content/src/worldgen.rs`, `worldgen/validate.rs`, `worldgen/surface.rs`, `worldgen/veins.rs`,
`worldgen/features.rs`, `worldgen/features/validate.rs`, `worldgen/features/scatter.rs`; `crates/game_worldgen/src/features.rs`,
`features/anchors.rs`, `features/crowns.rs`, `features/scatter.rs`, `surface.rs`, `veins.rs`. Tests beside each.

**Interfaces, produced:**

```rust
pub const MAX_BIOME_TAGS: usize = 16;
// BiomeSettings: #[serde(default)] pub tags: Vec<String>   ("ns:name", no `#`)
impl BiomeSettings {
    /// Whether `wanted`, a name or `#` and a tag, is this biome or one of its tags.
    pub fn is_named(&self, wanted: &str) -> bool;
}
```

- [ ] **Step 1: Write the failing tests** in `crates/game_content/src/worldgen/tests.rs`. `core()` is the shipped land.

```rust
#[test]
fn a_list_of_biomes_takes_a_tag() {
    let mut s = core();
    s.biomes[0].tags = vec!["ns:open".into()];
    s.surface[1].biomes = vec!["#ns:open".into()];
    s.veins[0].biomes = vec!["#ns:open".into()];
    s.features.scatters[5].biomes = vec!["#ns:open".into()];
    s.features.placements[0].biome = "#ns:open".into();
    assert_eq!(validate_worldgen(&s, &registry()), []);
    // None has this one: refused where it is written, each time.
    s.biomes[0].tags.clear();
    let errors = validate_worldgen(&s, &registry());
    for at in [
        "surface[1].biomes[0]", "veins[0].biomes[0]",
        "features.scatters[5].biomes[0]", "features.placements[0].biome",
    ] {
        let unknown = ContentError::UnknownName { at: at.into(), kind: "biome", name: "#ns:open".into() };
        assert!(errors.contains(&unknown), "{at}: {errors:?}");
    }
}

#[test]
fn the_tags_of_a_biome_are_bounded() {
    for (tags, at) in [
        (vec!["#ns:open".to_owned()], "biomes[0].tags[0]"),                   // written with its `#`
        (vec!["ns:a".to_owned(), "ns:a".to_owned()], "biomes[0].tags[1]"),    // twice
        ((0..17).map(|i| format!("ns:t{i}")).collect(), "biomes[0].tags"),     // "at most 16 tags"
    ] { /* set, validate, assert one error at `at` */ }
}

#[test]
fn a_placement_by_tag_is_on_land_or_under_the_sea_not_both() {
    // tag one biome of the land and one with a `depth`: OutOfRange at "features.placements[0].biome",
    // "biomes all of the land, or all of the sea"
}
```

- [ ] **Step 2: Implement.** `is_named`: `wanted.strip_prefix('#')` looks in `tags`, else compares `name`. Every
  `biome.name == *name` of the validators becomes `biome.is_named(name)` (`surface.rs`, `veins.rs`, `features/scatter.rs`,
  `features/validate.rs` twice, the work bound of a biome included). `FieldNode::Biome` keeps taking a name alone: it is the
  weight of one box. Doc comments of the fields say "by name, or `\"#ns:tag\"`".
- [ ] **Step 3: The generator.** `Placement.biome: Biome` becomes `biomes: Box<[bool]>` by biome index, read by `candidate`
  (`anchors.rs`) and `shown` (`crowns.rs`). `SurfaceRules::new`, `Veins::new` (which now takes `&[BiomeSettings]`, no more the
  names) and `Scatters::new` fill theirs with `is_named`.
- [ ] **Step 4: Write the test of the generator** in `features/tests/placement.rs`, `a_tag_plants_what_its_names_plant`: the
  trees' frozen settings with the plains' placement (a) by name, (b) by a tag the plains alone have: the anchors of chunk columns
  `(-4..4, -4..4)` are equal. Then the tag on a second biome: some anchor stands in each.
- [ ] **Step 5: Mend the struct literals** of `BiomeSettings` in `crates/game_worldgen/src/biome.rs`, `features/tests/placement.rs`,
  `sea/tests/biomes.rs`: `tags: Vec::new()`.
- [ ] **Step 6: Commit**: "Let a land's lists of biomes aim at tags".

Owner runs: `cargo nextest run --workspace --locked -E 'package(game_content) | package(game_worldgen)'`. Expected: all pass,
no golden moved.

### Task 2: tags for creatures and loot, old worlds included

**Files:** modify `crates/game_content/src/worldgen.rs` (`biomes_of`), `crates/game_server/src/loot.rs` (`Places::of`),
`crates/game_server/src/opening/database.rs`, `crates/game_server/src/startup.rs`. Docs of `SpawnPlace.biomes`
(`creatures/spawns.rs`) and of `When.biomes` (`blocks/drops.rs`).

**Interfaces:** consumes `BiomeSettings::is_named`. Produces:

```rust
impl WorldgenSettings {
    /// This land, its biomes having also the tags that the biomes of the same names have in `today`. For what
    /// names biomes outside the land (creatures, loot): a generator never reads it.
    pub fn with_tags_of(&self, today: &Self) -> Self;
}
// LoadedWorld: pub biomes_today: WorldgenSettings   (with_tags_of applied once, when the world is opened)
```

- [ ] **Step 1: Write the failing tests.**
  - `crates/game_server/src/loot/tests.rs`, `places_are_found_by_tag`: `Places::of(&["#ns:high".into()], &land)` has the numbers
    of the two biomes tagged and no other; a cave biome is found by its name alone.
  - `crates/game_server/src/creatures/spawns/tests.rs`, `animals_come_back_to_the_heights_of_a_world_made_before_tags`: a land
    whose `core:mountains` has no tags, `with_tags_of` the shipped one, a spawn on `"#mossholm_survival:heights"`: its place
    holds the number that `core:mountains` has in the **old** land.
  - `crates/game_content/src/worldgen/tests.rs`, `tags_of_today_change_nothing_else`: `with_tags_of` differs from `self` by
    `tags` alone, and a biome that today's packs no longer have keeps its own.
  - `crates/game_content/src/creatures/tests.rs`, beside the test of an unknown biome: `"#ns:nowhere"` is refused,
    `spawn ...: biome "#ns:nowhere": the land has none of this name`.
- [ ] **Step 2: Implement.** `biomes_of` gives a `BTreeSet<String>` of the names and of `#tag` for each tag. `Places::of` uses
  `is_named` for the land. In `startup.rs`, `insert_spawns` and `insert_loot` are given `&world.biomes_today`; `biome_numbers` and
  the generators keep `world.worldgen`. `biomes_today` comes from the merged land of the packs when they merge, else from the game
  pack's own.
- [ ] **Step 3: Say what is not covered**: ambiences, particles and skies are read by the client, which has no tags. In
  `docs/MODDING_SURFACE.md` a hole (the next free `MS-` number), and its line in `docs/ROADMAP.md`: "Ambiences, particles and skies name biomes one by
  one: their tags would travel in the content snapshot (protocol)".
- [ ] **Step 4: Commit**: "Let creatures and loot aim at tags of biomes, in worlds made before them too".

Owner runs: `cargo nextest run --workspace --locked -E 'package(game_content) | package(game_server)'`.

### Task 3: a soil by biome

> **As built**: `soil` is a word of the game (INV-16), so the engine says `layers` (`GroundLayer`, `MAX_GROUND_LAYERS`,
> `deepest_layers`, `check_layers`; in the generator `src/ground.rs`). Where a task below writes `soil: [..]`, a pack writes
> `layers: [..]`.

**Files:** modify `crates/game_content/src/worldgen.rs`, `worldgen/validate.rs`, `worldgen/surface.rs`;
`crates/game_worldgen/src/biome.rs`, `build.rs`, `lib.rs`, `chunk.rs`. Tests in `worldgen/tests.rs`, `surface/tests.rs` and
`crates/game_worldgen/src/tests.rs`.

**Interfaces, produced:**

```rust
pub const MAX_SOIL_LAYERS: usize = 8;
#[serde(deny_unknown_fields)]
pub struct SoilLayer { /** By name. */ pub block: String, /** In blocks, 1 to 31. */ pub thick: i32 }
// BiomeSettings and SurfaceRule: #[serde(default)] pub soil: Vec<SoilLayer>
//   "What lies under the top block, from the top down, in place of the filler and of its depth; the
//    default block follows. Left out: the filler, as deep as the file's `surface_depth`."
impl WorldgenSettings { /** The most blocks a column's surface takes, the top one included. */ pub fn deepest_soil(&self) -> i32; }

// game_worldgen, crate-private
pub(crate) struct Ground<'a> { top: BlockId, filler: BlockId, soil: &'a [(BlockId, i32)], depth: i32 }
impl Ground<'_> {
    /** The block that is `depth`th under air, 1 the top; `None` past the soil: rock. */
    fn at(&self, depth: i32) -> Option<BlockId>;
}
impl WorldGenerator { fn ground(&self, column: &Column) -> Ground<'_>; }  // `layers` stays: (top, what is under it)
```

- [ ] **Step 1: Write the failing tests of the settings**: a soil of 31 blocks passes; 32, a `thick` of 0, nine layers, an
  unknown block and a block that is no ground are each refused at `biomes[0].soil` or `biomes[0].soil[i].block` / `.thick`; a
  surface rule with `filler` and `soil` is refused at `surface[0].soil`, "one of `filler` and `soil`". The same bounds hold for
  a rule's soil. `deepest_soil` is `surface_depth` without soils, else the largest of it and of each soil plus 1.
- [ ] **Step 2: Write the failing tests of the generator**, on the frozen settings:
  - `a_soil_lies_under_its_top`: as `layers_follow_the_air_above_each_block`, with biome 0 given
    `soil: [(block: "mossholm_survival:sand", thick: 2), (block: "mossholm_survival:dirt", thick: 29)]`: over the same five
    chunks, a solid block with its nearest air `d` above is the top (1), sand (2, 3), dirt (4 to 32), rock beyond; a column of
    another biome is as before.
  - `early_exits_agree_with_a_deep_soil`: the check of `early_exits_agree_with_the_full_fill`, with those settings.
  - `the_shore_keeps_its_own_block_over_a_soil`: a column at most one block over the sea has the shore's block, `surface_depth`
    deep.
- [ ] **Step 3: Implement.** In `fill_chunk`, `y_top` and the count under air use the column's own `ground.depth`, so that a deep
  soil costs its own columns alone; the early exits use `deepest_soil`. Soils are resolved once in `build.rs` as `(block, last
  depth)`. A rule's soil wins over the biome's; a rule with a `filler` keeps today's depth.
- [ ] **Step 4: Mend the struct literals** (`soil: Vec::new()`, those of task 1 and `surface/tests.rs`).
- [ ] **Step 5: Commit**: "Give a biome a soil of its own, in layers".

Owner runs: `cargo nextest run --workspace --locked -E 'package(game_content) | package(game_worldgen)'`. Expected: all pass,
no golden and no `WORK_GOLDEN` moved.

### Task 4: what the world report says of regions

**Files:** modify `crates/game_worldgen/examples/support/world_report.rs`, `examples/worldmap.rs`, `examples/worldmap/content.rs`,
`crates/xtask/src/world_report.rs`.

**Interfaces, produced:** `measure(label, generator, settings: &WorldgenSettings, octaves)` (the sea level is in the settings).
Three lines, over the 1,024 × 1,024 samples:

| Line | Value |
|---|---|
| `regions that touch most` | the ten pairs of land biomes with the longest border, each with its share of all borders |
| `borders between far climates` | share of the borders whose two biomes' boxes are 0.9 apart or more on the temperature axis |
| `regions that cover nothing` | the names of the land's biomes with no sample, or `none` |

- [ ] **Step 1: Write the failing tests** beside the three there: `borders_are_counted_by_pair` on a 3 × 2 grid `aab / abb`
  (borders by the sides of the cells: a-b 3 of 3; with sea cells left out), and `the_gap_of_two_boxes`: `gap(-1.0, 0.5, 0.65,
  0.0)` is 1.15, two boxes that overlap give 0.
- [ ] **Step 2: Implement** `borders(samples, side) -> BTreeMap<(u8, u8), usize>` and `fn gap(a: f32, spread_a: f32, b: f32,
  spread_b: f32) -> f32`, then the lines.
- [ ] **Step 3: `--with ID`** (repeatable, in `worldmap` and forwarded by `world-report`): the fragments of add-on packs are
  merged only for the packs named. Today every pack of the folder is, so an example pack would change every map. Every pack's
  blocks are still loaded. Test: `the_repository_content_folder_loads_every_pack` also asserts that no fragment is merged without
  `--with`.
- [ ] **Step 4: Commit**: "Say in the world report which regions touch and which cover nothing".

Owner runs: `cargo nextest run --workspace --locked -E 'package(game_worldgen) | package(xtask)'` (the example's tests are among
them).

### Task 5: the climate follows the land, and five regions in the heights

**Files:** modify `content/mossholm_survival/world/worldgen.ron`, `world/skies/day.ron`, `world/spawns/*.ron`,
`assets/ambiences/crickets.ron`; `crates/game_worldgen/tests/supports.rs`, `tests/seas.rs`; create
`crates/game_worldgen/tests/heights.rs`.

**Interfaces:** consumes `tags`, `soil`, `"#tag"`. Produces the tags `mossholm_survival:` `heights`, `cold`, `hot`, `wood`, `open`,
`conifers`.

- [ ] **Step 1: Write the failing tests** in `tests/heights.rs`, on the shipped pack, seed 42, the map of `supports.rs` (a column
  every 400 blocks, 20,000 each way):
  - `every_region_of_the_land_is_on_the_map`: each land biome of the settings has at least one sample.
  - `height_makes_cold`: over the samples with erosion under -0.5, the mean temperature of the highest quarter is lower than the
    one of the lowest quarter by 0.15 at least.
  - `far_climates_hardly_touch`: of the neighbours in that map with two biomes, at most 1 in 100 joins one of
    `#mossholm_survival:cold` and one of `:hot` (the model gives 0.3 at 400 blocks, and none at 64).
  - `rivers_of_the_heights_stand_still`: the twelve highest reaches (`Courses::reaches` by `from.level`, one in each 2,000 blocks)
    and the twelve that drop most: in the chunks around each `from`, no source beside or over a cell it would flow into. Take the
    check out of `every_sea_has_its_life_and_it_stands_still` into `tests/support/still.rs` and use it in both.
  - In `supports.rs`, `strewn` gains `mossholm_survival:snowy_peaks`, `mossholm_survival:alpine_forest`,
    `mossholm_survival:alpine_meadow`, `mossholm_survival:foothills`.
- [ ] **Step 2: The general relief.** `version: 23`. New fields, before `detail`:

```ron
// Where the land is raised as a whole: low erosion, away from the coast.
"mossholm_survival:massif": product([
    spline(of: field("mossholm_survival:erosion"), points: [(x: -0.7, y: 1.0), (x: -0.4, y: 0.0)]),
    spline(of: field("mossholm_survival:continentalness"), points: [(x: 0.02, y: 0.0), (x: 0.25, y: 1.0)]),
]),
"mossholm_survival:uplift": product([const(40.0), field("mossholm_survival:massif")]),
// Crests: lines, where a hill noise gives blobs.
"mossholm_survival:ranges": product([
    field("mossholm_survival:massif"),
    spline(
        of: noise(salt: Some("mossholm_survival:ranges"), period: 900.0, octaves: 3, fractal: ridged),
        points: [(x: -0.3, y: 0.0), (x: 0.7, y: 1.0)],
    ),
]),
```

  `course_order` gains `field("mossholm_survival:uplift")` and `product([const(65.0), field("mossholm_survival:ranges")])`: rivers
  go around the crests. `course_level` gains `field("mossholm_survival:uplift")`: they run on the raised land, not in a trench.
  `shape.height.value` gains `field("mossholm_survival:uplift")` and `product([const(130.0), field("mossholm_survival:ranges")])`;
  its `range` becomes `(-160, 330)`.
- [ ] **Step 3: The climate.** `temperature` and `humidity` stay as they are: the sea floor reads them. The climate's slots read
  two new fields, and the courses are fed by the rain:

```ron
"mossholm_survival:chill": spline(
    of: field("mossholm_survival:course_order"),
    points: [(x: 55.0, y: 0.0), (x: 90.0, y: -0.15), (x: 170.0, y: -0.6)],
),
// Milder by the sea, and wetter; drier far from it.
"mossholm_survival:air_temperature": sum([
    product([
        field("mossholm_survival:temperature"),
        spline(
            of: field("mossholm_survival:continentalness"),
            points: [(x: -0.1, y: 1.0), (x: 0.0, y: 0.8), (x: 0.12, y: 0.8), (x: 0.35, y: 1.0)],
        ),
    ]),
    field("mossholm_survival:chill"),
]),
"mossholm_survival:air_humidity": sum([
    field("mossholm_survival:humidity"),
    spline(
        of: field("mossholm_survival:continentalness"),
        points: [(x: -0.1, y: 0.0), (x: 0.0, y: 0.12), (x: 0.15, y: 0.08), (x: 0.5, y: -0.1)],
    ),
]),
// What each place gives the courses.
"mossholm_survival:rain": spline(
    of: field("mossholm_survival:air_humidity"),
    points: [(x: -0.8, y: 0.25), (x: 0.0, y: 1.0), (x: 0.8, y: 1.6)],
),
```

  `climate.temperature: field("mossholm_survival:air_temperature")`, `climate.humidity: field("mossholm_survival:air_humidity")`,
  `courses.supply: Some("mossholm_survival:rain")`.
- [ ] **Step 4: The regions.** `core:mountains` keeps its name, its stone and its place in the list; its climate becomes
  `(temperature: 0.6, humidity: 0.0, erosion: -0.75, spread: Some((temperature: 0.5, humidity: 2.0, erosion: 0.25)))`. After it:

| Name `mossholm_survival:` | Temperature | Humidity | Erosion | Top | Soil |
|---|---|---|---|---|---|
| `snowy_peaks` | -1.0 ± 0.5 | 0 ± 2 | -0.75 ± 0.25 | `snow_block` | `snow_block` 2 |
| `alpine_forest` | -0.325 ± 0.175 | 0 ± 2 | -0.75 ± 0.25 | `podzol` | `dirt` 2 |
| `alpine_meadow` | -0.025 ± 0.125 | 0 ± 2 | -0.75 ± 0.25 | `grass_block` | `dirt` 2 |
| `foothills` | -0.1 ± 0.25 | 0 ± 0.4 | -0.5 ± 0.02 | `grass_block` | `dirt` 3 |

  Their `filler` is the first block of their soil. Tags:

| Tag | Biomes |
|---|---|
| `heights` | `core:mountains`, `core:cherry_grove`, the four new ones |
| `cold` | `core:taiga`, `core:snowy_taiga`, `snowy_peaks`, `alpine_forest` |
| `hot` | `core:desert`, `core:savanna`, `core:jungle` |
| `wood` | `core:forest`, `core:birch_forest`, `core:dark_forest`, `core:taiga`, `core:snowy_taiga`, `core:jungle`, `alpine_forest` |
| `open` | `core:plains`, `core:savanna`, `alpine_meadow`, `foothills` |
| `conifers` | `core:taiga`, `alpine_forest` |

- [ ] **Step 5: Snow and cliffs.** Fields `ground_patches` (noise, salt `mossholm_survival:ground_patches`, period 24, 2 octaves)
  and `snow_offset`, `sum([product([const(-80.0), field("mossholm_survival:temperature")]), product([const(10.0),
  field("mossholm_survival:ground_patches")])])`: the line is at 115 blocks in a temperate land, 75 in a cold one, 155 in a hot
  one. Surface rules, all on `biomes: ["#mossholm_survival:heights"]`:

| Name `mossholm_survival:` | Priority | When | Top, filler |
|---|---|---|---|
| `bare_cliffs` | 6 | `slope: (1.2, 1000.0)` | `stone`, `stone` |
| `snow_line` | 5 | `height: (115, 511)`, `offset: snow_offset` | `snow_block`, the biome's own |
| `snow_patches` | 4 | `height: (97, 511)`, the same offset, `where: ground_patches` | `snow_block`, the biome's own |

  Octaves behind the rules: 32 of 48.
- [ ] **Step 6: What grows there.** Placements: `alpine_spruces` (`alpine_forest`, cell 4, spread 1, chance 0.25, groves as the
  taiga's with a salt of its own, `max_slope` 6, ground `podzol` and `snow_block`, `spruce` 50 and `tall_spruce` 50, dither 6);
  `foothill_trees` (`foothills`, cell 16, spread 5, chance 0.6, `max_slope` 4, ground `grass_block`, `spruce` 50, `oak` 30,
  `birch` 20, dither 6). Scatters: `alpine_flowers` (`alpine_meadow`, ground `grass_block`, chance 0.4, groves period 40 low 0.0
  high 0.5: `gentian` 4, `edelweiss` 3, `bellflower` 2, `mountain_avens` 2, `purple_saxifrage` 2, `heather` 1); `alpine_meadow` and
  `foothills` join `short_grass` and `tall_grass`, `alpine_forest` joins `ferns`, `foothills` joins `stray_flowers`,
  `snowy_peaks` joins `snow_flowers`. Every salt is `mossholm_survival:` and the name here. The vein `heights_iron` (`iron_ore`,
  cell 32, chance 0.35, `heights: depth([(at: 3, share: 0.7), (at: 30, share: 1.0), (at: 70, share: 0.0)])`, length 4 to 10,
  radius 1.0 to 1.8, `rise: 2.0`, `fill: 0.8`, `biomes: ["#mossholm_survival:heights"]`): ore near the surface is the reason to
  climb, and iron stays everywhere below.
- [ ] **Step 7: What lives there.** In `world/spawns/`: `core:mountains` becomes `#mossholm_survival:heights` in `bear`, `eagle`,
  `goat`, `ibex`, `lynx`, `marmot`, `sheep`, `trout`, `wolf` (and `core:cherry_grove` goes from those that had both);
  `core:taiga` becomes `#mossholm_survival:conifers` in `crow`, `doe`, `elder`, `fox`, `owl`, `rabbit`, `squirrel`, `stag`,
  `woodpecker`; `mossholm_survival:snowy_peaks` is added to `arctic_fox` and `snowy_owl`. In `world/skies/day.ron`: `snowy_peaks`
  `(precipitation: cold)`, `alpine_forest` `(cold_above: 75)`, `alpine_meadow` `(cold_above: 115)`, `foothills`
  `(cold_above: 115)`, `core:mountains` `(cold_above: 155)`. `crickets.ron`: `snowy_peaks` joins `not_biomes`.
- [ ] **Step 8: Commit**: "Let height make the cold, and give the mountains five regions".

**Gate A, the owner.** A new world is needed to see it in game.

```sh
cargo nextest run --workspace --locked
git show <commit before task 5>:content/mossholm_survival/world/worldgen.ron > target/geography/before.ron
cargo xtask world-report --seeds 42,7 --against target/geography/before.ron --out target/geography/a
cargo run --release -p game_worldgen --example worldmap -- --seed 42 --census 12 > target/geography/a-census.txt
cargo xtask perf gate
```

| Look at | Go on if | Else |
|---|---|---|
| Shares of the five regions | each from 2 to 10 % of the land | move the temperature boxes, 0.05 at a time |
| `borders between far climates` | 0.5 % or less | widen `chill`'s first step |
| `regions that cover nothing` | `none` | the box is inside another: see its size |
| `worldgen-surface-cold`, `far-tile-estimated` | within a tenth of task 0's | see below |
| A mountain seen in game from 300 blocks | the owner likes its outline | `ranges`' period and height first |

**If it costs more than a tenth**: a biome asked alone now reads 14 octaves, not 6 (continents 5, ranges 3). In this order:
take `ranges` out of the climate (`chill` then reads a copy of `course_order` without it, 11 octaves; snow still follows the real
height); then evaluate the candidates of a chunk column in one batch, as its columns are, with its own commit and numbers.

**First measure of the gate (2027-01-01, `5aac401c1`): over.** `worldgen-surface-cold` 4.09 ms, `far-tile-estimated` 1.95,
`far-tile-exact` 13.19. The last before it, 2.66, 0.96 and 10.52, is of 2026-12-25 and of an older far view, without its trees.
Neither step above was taken, the first would have moved the land: what only multiplies a 0 is not computed any more, and a
feature's candidate asks its chance before its biome. Measured again on `f31fec5a1`: 2.51, 1.35 and 8.90 ms. The estimated tile keeps a
debt of 1.6 ms, accepted by the owner the same day (`perf/budgets.json`).

### Task 6: a relief and a ground for the regions there are

**Files:** modify `content/mossholm_survival/world/worldgen.ron`; `crates/game_worldgen/tests/heights.rs`.

- [ ] **Step 1: Write the failing tests** in `tests/heights.rs`:
  - `a_regions_relief_ends_at_its_border`: for the fields `desert_heart` and `savanna_heart` below, over the map, more than 0.05
    outside their biome in less than 1 % of the land; and along 200 border crossings found by halving the distance between two
    neighbouring samples of two biomes, the height of the two columns on each side differs by 3 blocks at most once the same pair is
    subtracted in the settings without the two reliefs.
  - `trees_keep_their_ground`: anchors over 64 chunk columns in each of `core:birch_forest` and `core:dark_forest`, with and
    without the new surface rules: nine in ten are still there.
- [ ] **Step 2: Where a region is at home.** Lowland biomes are points of climate, so `biome(name, fade)` alone goes well over
  their borders. The difference with the nearest of its neighbours is 0 exactly on the border:

```ron
"mossholm_survival:desert_heart": spline(
    of: sum([
        biome(name: "core:desert", fade: 1.0),
        product([const(-1.0), max([
            biome(name: "core:savanna", fade: 1.0), biome(name: "core:plains", fade: 1.0),
            biome(name: "core:jungle", fade: 1.0), biome(name: "core:mountains", fade: 1.0),
            biome(name: "mossholm_survival:foothills", fade: 1.0),
        ])]),
    ]),
    points: [(x: 0.0, y: 0.0), (x: 0.1, y: 1.0)],
),
```

  `savanna_heart`: the same, with `core:savanna` first and `core:desert` among the others.
- [ ] **Step 3: Dunes and terraces.** `sand_waves`: `desert_heart` times a spline `[(-0.2, 0.0), (0.5, 7.0), (0.8, 9.0)]` of a
  noise (its own salt, period 72, 1 octave) warped as `furrows` is, `x: product([x, const(-0.55)])`, `z: product([const(18.0),
  field("mossholm_survival:detail")])`. `terraces`: `savanna_heart` times a spline `[(0.05, 0.0), (0.12, 9.0), (0.4, 10.0),
  (0.47, 19.0)]` of a noise (its own salt, period 260, 1 octave). Both are added to `shape.height.value` and read by nothing else.
  Octaves of the land: 28 of 48.
- [ ] **Step 4: Grounds.** `bare_patches`: `sum([field("mossholm_survival:ground_patches"), const(-0.45)])`. Rules at priority 1,
  `where: bare_patches`, no `filler`: `coarse_ground` (`core:forest`, `core:savanna`, `mossholm_survival:foothills`:
  `coarse_dirt`), `birch_gravel` (`core:birch_forest`, `height: (30, 511)`: `gravel`), `needle_floor` (`core:dark_forest`: `podzol`;
  both dark forest placements and `wood_flowers` take `podzol` in their `ground`). Octaves behind the rules: 38 of 48. Soils:
  `core:desert` `sand` 6; `core:plains` `dirt` 5; `core:jungle` `dirt` 4, `mud` 2.
- [ ] **Step 5: Boulders**, by the mechanism of the corals' mounds. Kinds `boulder` (programs `mossholm_survival:coral_mound`, stem
  `stone`, taper 1, limb_radius 7, cover `stone` around 8 radius 2 height 1 skip 0.3) and `mossy_boulder` (the same, cover
  `mossy_cobblestone`). Placements `boulders` (`#mossholm_survival:heights`, cell 16, spread 5, chance 0.12, `max_slope` 6, ground
  `grass_block`, `podzol`, `stone`, `snow_block`, `coarse_dirt`) and `wood_boulders` (`#mossholm_survival:wood`, cell 16, spread 5,
  chance 0.03, `max_slope` 3, ground `grass_block`, `podzol`, kind `mossy_boulder`).
- [ ] **Step 6:** `version: 24`. **Commit**: "Give the desert its dunes, the savanna its terraces and each wood its floor".

**Gate B, the owner**: the commands of gate A with `--against` the file of task 5 and `--out target/geography/b`, the same limit
of a tenth over task 0. Then the walk of `docs/OWNER_CHECKS.md` (task 8).

### Task 7: where a new world begins

Every noise is 0 at the origin, whatever the seed: every new world begins in the same temperate wood, some 8 blocks over the sea.
No start is on ice, then, and this delivery only makes sure of it.

**Files:** modify `crates/game_server/src/world/spawn/tests.rs`.

- [ ] **Step 1: Write the test** `ten_worlds_begin_on_land_one_can_walk`, `#[ignore = "long: ten worlds"]`: seeds 1 to 10 of the
  shipped pack; `spawn_feet` is over the sea and in no course; from there, by steps of one block up or down over
  `WorldGenerator::column(..).height`, not entering a fluid, at least 400 columns are reached within 32 blocks; and a tree stands
  within 64 blocks (`feature_tops` over the ground). Each failure names its seed and its feet.
- [ ] **Step 2: Commit**: "Hold ten new worlds to a start one can walk from".

Owner runs: `cargo xtask long-tests long`.

### Task 8: the example, and the pages

**Files:** create `content/examples_land/{pack.ron,CREDITS.md,world/worldgen/region.ron}`; modify
`crates/game_content/src/worldgen/fragments/tests.rs`, `docs/adr/0015-crate-game-worldgen.md`, `docs/MODDING_SURFACE.md`,
`docs/GLOSSARY.md`, `docs/OWNER_CHECKS.md`, `docs/ROADMAP.md`, `docs/specs/geography.md`, `DESIGN.md` of `game_content` and
`game_worldgen`, `crates/game_worldgen/AGENTS.md`.

- [ ] **Step 1: The pack** `examples_land`, which depends on `mossholm` and `mossholm_survival` as `examples_creatures` does. Its one
  fragment shows one of each: a biome `examples_land:red_hills` (`temperature: 0.3, humidity: -0.6, erosion: 0.25`, spread 0.1, 0.1
  and 0.5, tags `mossholm_survival:open` and `mossholm_survival:hot`, top `coarse_dirt`, soil `coarse_dirt` 2 then
  `red_sandstone` 12); a field of its own weight times a noise and a `shape` change that adds it; a scatter of `agave` by its name; a
  surface rule on `"#mossholm_survival:hot"` over 80 blocks, top `red_sandstone`.
- [ ] **Step 2: Its test** `the_example_land_joins_the_game`: the file (`include_str!`) merges with the shipped land without error;
  the merged biome is found by `#mossholm_survival:hot`; the land's other biomes are unchanged; the same with the fragment of the
  test `mymod` merged before and after it.
- [ ] **Step 3: The pages.** ADR 0015 gains an amendment dated the day of the work, Proposed: a climate that reads the land, tags
  (why no tag files: a world keeps its land's settings, and a tag exists when a biome says it), soils, and what was ruled out
  (foothills as a wide band; the game's land cut in several files, which closes it to packs, see `geography.md`).
  `MODDING_SURFACE.md`, "The land": tags, soils, the example, `MS-11` without the land. `GLOSSARY.md`: **tag of a biome**, **soil**,
  **general relief**, **local relief**. `OWNER_CHECKS.md`, under "A new world": walk from a lowland up to a snowy peak; the
  outline of a range from 300 blocks; dunes; terraces; the floor of three woods with the eyes down; far view against near.
  `AGENTS.md` of `game_worldgen`: "The biome chooses the surface layers and the features, never the shape" gains "but for a field
  that weighs it, 0 at its border". Rows of the roadmap: Geography, delivery 1 written.
- [ ] **Step 4: Commit**: "Show a region of another pack, and write down tags and soils".

Owner runs: `cargo xtask pack-reference`, `cargo xtask codemap`, `cargo xtask modding-surface`, `cargo xtask content-report`,
`cargo xtask dist --check`, then commits what the first two wrote (or asks for it).

- [ ] **Step 5: Review.** The `reviewer` agent on the whole branch, as `CLAUDE.md` asks for a new rule of the game.

## Done when

- The CI, or the owner, says every test passes; no golden moved.
- Gate B holds, and the owner has walked the list of `OWNER_CHECKS.md`.
- A world made before opens, with its land as it was and ibex in its mountains.

## As built

What was decided while writing, where the plan said otherwise or nothing:

- `soil` is `layers` (see task 3): the engine may not say a word of the game.
- The bed of a river is asked before the other surface rules (`priority: 10`), or snow and bare rock would have covered the beds of the
  high rivers.
- The land has 139 nodes with the relief of two regions; the limit was 128. It is 256, and a program of fields runs on 40, 128 or 256
  registers, so that the climate alone, 34 operations now, stays on the small file.
- Dunes and terraces are 0 along the coast (`inland`), or they would have made islets; the patches of ground start at height 3, or
  they would have covered the beaches.
- `savanna_heart` looks at the birch forest too, which the savanna touches.
- Form of names: `where.biomes` of `world/spawns/` refused `#`; it takes a tag now.
- The example's red rock starts at 80 blocks, which the hot lowlands hardly reach: it shows the rule, seldom the rock.

## Left for later

- Foothills and edges of woods drawn by what is near on the ground: local places, delivery 2.
- Wide valleys through the ranges: delivery 2. Until then a river crosses a range in a cut 24 blocks wide each side.
- A start that changes with the seed: see "Later" in `geography.md`.
