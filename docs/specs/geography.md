# Geography: overall design

**Status: approved by the owner on 2027-01-01. Delivery 1 is merged, its tests pass and the owner likes it in game.** The owner chose the approach (2) and the seven deliveries the same
day. Each delivery gets its own detailed plan, and its ADRs, when its turn comes: delivery 1 is
[`geography-1-climate-and-mountains.md`](geography-1-climate-and-mountains.md), delivery 2, merged, its tests and its gates
passed, the owner's walk to come, [`geography-2-journey-of-the-river.md`](geography-2-journey-of-the-river.md), and delivery 3, planned and waiting for
the owner's yes, [`geography-3-regional-underground.md`](geography-3-regional-underground.md).

Evidence was read in the code and in the shipped settings (`worldgen.ron` version 22, generator version 3). Nothing was
compiled or measured for this page: a number is marked *budget* (`perf/budgets.json`), *earlier measure* or *to measure*.

## What it is for

The owner's words: follow a river from a glacier, cross an alpine forest, reach a fertile valley, then find a delta by the
sea. World generation should become a strength of Mossholm, and its strength is that places follow from one another.

**Goals**

- Where a place is has a reason a player can read: height makes cold, the sea makes mild, water makes valleys.
- A region is recognised by its relief, its ground, its plants and its animals, not by its name.
- Going somewhere gives something. Nothing needed to progress is in one biome alone.
- Everything is data of the packs; a second pack adds, replaces and removes.
- The road to whole-world fields (winds, rain, erosion) is open, and costs nothing until it is taken.

**Not goals**: simulating a climate over time, seasons, moving water courses, a general 3D graph in the packs, a world
without bounds.

**It has failed if** the world is coherent on the map and looks the same on foot; if regions become small; if exploring
stutters; or if a pack must know the whole chain to add one biome.

## What is there today

| Subject | Today | What is missing |
|---|---|---|
| Climate | Two noises 8,192 blocks wide, and the erosion | Height and sea play no part: a river may rise in a desert |
| Rivers | One pass over the whole world at the first chunk, from source to sea, under a second | Biomes know nothing of them |
| Relief | One formula. Packs can already shape the land by biome (the field `biome(name, fade)`) | The game pack never uses it |
| Mountains | A quarter of the land (earlier measure), one biome of bare stone, whatever the climate | Everything |
| Ground | 7 of the 11 biomes of the land are grass over dirt | Soil of its own, its depth |
| Rock | One block, `default_block` | Any geology |
| What stands on the land | Trees, plants, corals, icebergs; 32 blocks of reach | Anything built |
| Creatures, sky, sounds | Files name biomes one by one, about 50 creatures placed | Aiming at a group of biomes |

## Approaches

| | For | Against |
|---|---|---|
| 1. Settings alone: height and sea make the climate | Little engine work | Biomes still do not know where water is: no delta, oasis nor flood plain |
| **2. Two stages: regions first, then places that water makes** (chosen) | The journey is a rule, rivers stay as they are, chunks stay independent | Two kinds of biomes for packs to learn; what water places cannot move the river |
| 3. A map of the world first, everything obeys it | The strongest coherence | The relief is written again, packs lose freedom, nothing playable for long |

Approach 2 is built so that 3 is reached by adding, not by rewriting: see "Towards whole-world fields".

## The chain

Each step reads only those above it. This is the whole answer to circular dependencies.

```
1  general relief   continents, heights, ranges             pure functions of the place
        |
2  climate          temperature, humidity                   reads 1
        |
3  regions          the biome of a climate                  reads 2
   local relief     dunes, terraces, crags                  reads 1, 2, and how near a region is
        |
4  water            courses, lakes, lone pools              reads 1 to 3, one pass over the world
        |
5  local places     flood plain, bog, oasis, delta,         reads 1 to 4
   banks' relief    glacier, clearing, edge of a wood
        |
6  sites            rocks, ruins, camps, villages           reads 1 to 5, estimates only

G  geology          provinces, layers, folds                reads 1 alone; 3, 5, 6, caves and veins read it
```

### General relief and local relief

| | General relief | Local relief |
|---|---|---|
| What | Where land is, how high, where the ranges and the lowlands are | Dunes, mesas, ridges, hummocks, crags |
| Size | 1 to 20 km | 20 to 500 blocks |
| Reads | The place alone | The general relief, the climate, the weight of regions |
| Read by | Climate, courses (`order`, `level`), geology | The final height; the courses, only to know what lies under the sea |
| In the pack today | `continentalness`, `erosion`, `base_height`, `roughness` | `detail`, `sea_relief`; the regions' own to come |

Climate reads the general height, never the final one: a dune does not make the air colder. Snow on a summit is a matter of
the real height, and a surface rule already knows it (`height` with an `offset` field, so that the line wavers and rises in
warm lands).

### How it is kept

A field that reads a biome is refused behind the climate today, because of the order in which `FieldGraph` resolves them.
That rule grows by one number, no more: each field has a **rank**, the highest of what it reads.

| Rank | Reads | May be used by |
|---|---|---|
| 0 | place, noises | everything |
| 1 | a biome's weight | the shape, the courses, local places, surface rules |
| 2 | what water is near | local places, banks' relief, surface rules, what stands on the land |

The climate and the geology take rank 0; the courses and the shape they read, rank 1 at most, the `where` of heads, pools
and mouths too. A field too high for its use is refused at load, naming the field and what it reads. This is also what keeps
the water pass from waiting for itself: it runs once behind a lock, and a field of rank 2 inside it would ask for it again.

## The mechanisms

Seven additions. Each has a use in a delivery; none is made ahead of it.

### 1. Climate from the land (delivery 1, no engine work)

The pack's `temperature` and `humidity` become sums that read the general relief: colder with height, milder and wetter near
the sea, drier far inland. `continentalness` stands for the distance to the sea. A dry land also feeds fewer rivers: the
courses' `supply` exists, unused by the pack, and can read the humidity.

- **Cost**: what asks only for a biome (each candidate tree) evaluates 6 octaves today, 14 with the general relief and its ranges.
  `worldgen-surface-cold` is over its budget already (1.5 ms, debt accepted at 2.7). To measure first. If it rises by more
  than a tenth, the candidates of one chunk column are evaluated in one batch, as columns are.
- **No latitude**: the pack could write one with `z`, but the far climates would be an hour's walk from the start.

### 2. Relief by region (delivery 1, no engine work at first)

`biome(name, fade)` gives a weight from 1 inside a region to 0 at a distance: relief multiplied by it has no seam. Most
regions are points of climate, whose weight alone goes well over their borders; its difference with the largest weight among the
neighbours is 0 exactly on the border. Regions
**share** a few noises (ridges, terraces, hummocks) and draw them differently with splines, since every noise is paid in every
column, in the whole world: the cap is 48 octaves and the pack uses 23.

If that is not enough, the evaluator may skip a product whose weight is 0 over a whole row of columns: same bits, less work.
Only if the measure asks for it.

### 3. Soil of its own (delivery 1)

A biome has one `filler`, and `surface_depth` is 4 everywhere. It gains `layers`: a short list of blocks with their thickness,
32 blocks in all at most. It gives deep fertile soil, peat, thin soil on rock, and the ice of a glacier. The early exits use
the deepest layers of the settings instead of `surface_depth`. A surface rule gains the same list.

### 4. Groups of biomes (delivery 1)

A biome says its `tags`, as blocks, items and creatures do. Every list of the server that names biomes takes `"#ns:cold"`: placements,
scatters, veins, surface rules, spawns, loot. Ambiences, particles and skies are the client's: their tags would travel in the
content snapshot, later. Without tags, twenty biomes more means editing each of fifty
spawn files, and a pack's biome stays empty of the game's animals. Tags are copied into a world with its land. In a world
made before them, spawns, skies, loot and sounds take the tags that the packs give today to the biomes of the same name; the
land itself never does. The game pack could already cut its own land
in several files of `world/worldgen/`, one a region. It does not: what such a file adds counts as written by a pack, so another
pack could no longer replace it, and comparing with an older land would merge new files into it. Both to mend before doing it.

### 5. What water is near (delivery 2)

The water pass keeps what it found on its own grid (a node each 64 blocks) as plain numbers, and a new field node reads them,
interpolated:

| `course(...)` | Value |
|---|---|
| `distance` | blocks to the nearest course, lake or pool, up to a bound the pack gives (`courses.near`) |
| `level` | the height it stands at |
| `width` | how wide that course is there, in blocks; 0 for a lake or a pool |
| `mouth` | blocks along that course to where it ends |

- **Two precisions**: this grid is for shapes of 64 to 1,000 blocks. Within 24 blocks of a bank, the exact distance exists
  already (`course` in surface rules).
- **Numbers of the nearest course jump** halfway between two rivers. `distance` never does. So a mask by distance comes to
  0 before the others are read; a test walks across watersheds and looks for a step in the height.
- **Cost**: 2 MB for each value read, none for the others; one more sweep of a million nodes at the first chunk. To measure:
  the pass must stay under a second in all.
- **This is the store of global fields**: one number a node, interpolated, computed once, pure of the seed and the settings,
  shared by the two generators of a server as courses are. Another producer adds a node, not another store.

### 6. Local places (delivery 2)

A third table of biomes, beside those of the land and of the sea. A local place takes over a region where a field says so:

```ron
(
    name: "ns:flood_plain",
    within: ["#ns:temperate"],      // the regions it may take the place of
    where: "ns:flood_plain_mask",   // a field: there where it is above 0
    priority: 2,
    tags: ["ns:wet", "ns:fertile"],
    layers: [(block: "ns:silt", thick: 6)],
)
```

Highest priority first, then by name; never by load order. It has all that a biome has: plants, animals, sky, sounds. One
mechanism gives four things that were asked for:

| Asked for | The field that says where |
|---|---|
| What water makes: flood plain, bog, marsh, oasis, mangrove, delta, glacier | `course(...)` and the climate |
| Variants inside a large region: clearing, old wood, rocky rise, flowers | one slow noise that all variants share, in bands |
| Natural transitions: edge of a wood, foothills | the weights of two regions, both high: it exists today |
| Microclimates: a mild valley, a cold hollow, a damp bank | `course(distance)`, the general relief, a noise |

Its relief follows the field (the mask), never the choice itself, so no wall rises at its border. Changes that read rank 2
are a list apart (`course_relief`, same form as today's `ShapeChange`), applied after the height the pass has read.

### 7. More beginnings and more ends of rivers (delivery 2)

- **Beginnings**: `courses.heads` has lakes, tarns and springs. A head gains `where`, a field: a glacier's tongue in the
  cold, a marsh in flat wet land, a karst spring over limestone later. Kinds are tried by priority as today, so several
  origins stay possible everywhere.
- **Lone pools**: `courses.pools`, the same shapes strewn on a grid with a `where`, without a course: oases, bog pools, later
  sinkholes, craters and hot springs. They count in `course(distance)`.
- **Ends**: `courses.mouths`, the counterpart of `heads`. A kind has a reach, a smallest area, a number of arms.
  - **Why it stays at rest**: the arms and the sea stand at one level. Arms that cross or meet are then one water, and
    nothing can flow. The rule that two courses never cross concerns levels that differ.
  - **The fan and its arms are one thing.** Land raised in the sea without arms would shut the river in: the same kind gives
    both, and a test follows every arm to the open sea.
  - **Later**: an arm splits again, arms join, and the same inside a flat reach inland (braided rivers). It is a longer list
    of bends given by the same producer: nothing that reads courses changes.

### Geology (delivery 3)

```
province  = nearest point among the provinces, on two fields of its own (rank 0)
rock      = the layer of the province at height (y - fold(x, z))
```

- **Independent of the surface**: provinces have their own fields and never read climate or biome. The surface may read them:
  hard rock makes cliffs, limestone makes plateaus.
- **Layers follow heights of the world**, lifted by a slow fold, not the depth under the ground. They then run through
  mountains and valleys, show in cliffs, and go on under several regions.
- **What is written over stays**: soil, caves, veins and floor go on top, as over `default_block` today. Settings without
  `geology` give the same bytes.
- **Rock of the place**: surface rules and soils may say `rock`, so a cliff shows what is under it, also from afar.
- **Veins need nothing new**: `into` already names the blocks a vein may replace, so a vein in granite alone follows the
  granite. Each ore has few host rocks (about ten pairs, not every pair), drawn as an overlay on the rock's texture.
- **What is ready, and what stands in the way** (2027-01-02): andesite, diorite, granite, calcite and tuff are blocks of the
  pack, with their dressed forms and recipes; nothing places them. Two things come before they are met underground. The
  recipes that take `cobblestone` (tools, furnace, signals) must take a tag of every rock's cobbles, or who lives on granite
  has no pickaxe. And the looks use 245 of the 256 texture layers (`MAX_TEXTURE_LAYERS`, ADR 0022): the twenty ores of these
  five rocks do not fit. `MS-41` in the roadmap says what may be done.
- **Caves**: cave terms and pools gain a `where`, cave biomes a `provinces` and a `within`. That gives limestone its
  cavities, flooded caves where a field says water is, ice caves under a glacier. The proofs keep working because a field's
  bounds are known.
- **Cost, the largest of all**: 57 % of chunks are one single block (earlier measure); a chunk that a layer's border
  crosses is not. About 4 KB each in memory, little once compressed, since layers are flat. So: thin layers near the surface
  only, thick ones below, eight at most. Measured with `worldmap --census` before any texture is drawn. **Stop** if the
  bytes sent for a fresh view rise by more than a quarter.

### Sites (deliveries 5 and 7)

A generic system, in two files. What is placed is a **piece**; where and how is a **site**.

| File | Says |
|---|---|
| `world/pieces/<name>.ron` | A drawing: layers of letters, and what each writes (a block and its state, air, "leave what is there", a loot table, a creature). The form of `world/structures/`, which mod makers know, and its turning of states. |
| `world/sites/<name>.ron` | Spacing and chance, `within`, `where`, provinces, heights, slope, distance to water, distance to other sites, weights of pieces, what the ground does under it |

`world/structures/` keeps its meaning (what players build around a core); a site may place such a structure, whole or broken.

- **Who decides**: a grid, as for trees. Each cell has at most one candidate; it stands only if its draw beats those of all
  the candidates near enough to be in its way. No chain of "if that one fell, this one stands".
- **Chunks stay independent**: a site is laid out from estimates of the ground, never from generated neighbours, once, in a
  bounded cache. A chunk asks the grids for the sites that may reach it and writes its own cells.
- **The ground**: under a piece it is raised and cut back to its level over some blocks, as along rivers; or foundations go
  down to the rock; or the piece follows the ground column by column. Steep, wet or cave-opened places are refused, unless
  the site asks for water.
- **Trees** ask whether a site is there and stay out. The far view reads each site's roof as it reads the trees' crowns.
- **Chests and creatures**: a generated chunk carries marks (this cell, this table, this seed). The server draws the loot
  when the chest is first opened, in one transaction that also records that it was. To settle in delivery 5, with the
  `persistence-change` and `server-authority-review` checklists.
- **Delivery 5** has one piece a site, 32 blocks of reach. **Delivery 7** adds connectors between pieces, a depth and a reach
  of 128 blocks. A site of delivery 5 is then a site with one piece: no file is written again.
- **Roads and bridges** join sites on the grid of the water pass: the cheapest way between two neighbours, then drawn as dry
  courses are, and a bridge piece where it meets a river. They are decided for the whole world at once, like rivers.

## The seven deliveries

Each can be played, lands on its own, and leaves the world whole if the next never comes. Sizes: S, M, L, for the engine
work and for the content.

| | Delivery | Engine | Content | Needs |
|---|---|---|---|---|
| 1 | Climate and mountains | M | L | nothing |
| 2 | The journey of the river | L | L | 1 |
| 3 | Regional underground | L | M | 1 |
| 4 | New regions | S | L | 1, 3 |
| 5 | Small sites | L | M | 1; better after 3 |
| 6 | Rare regions | S | L | 2, 3; better after 5 |
| 7 | Assembled sites | L | L | 5; roads need 2 |

**Every delivery** starts by a baseline and ends by the same report on seeds 42 and 7: world maps before and after, the share
of each biome, which touch which, the cost, and the places to look at in game. The commands are the owner's to run.

### Delivery 1: climate and mountains

- **Regions**: snowy peaks, alpine forest (conifers, steep, snow more and more), flowered alpine meadow, dry rocky slopes,
  in place of the one mountain biome; foothills between them and the lowlands. Ranges instead of round hills (a ridged noise,
  which exists), higher peaks.
- **Existing biomes**: dunes in the desert, plateaus in the savanna, a ground of its own for each forest, boulders on
  slopes (the icebergs' and corals' mechanism, with rock).
- **Engine**: `layers`, tags of biomes.
- **Reasons to go**: alpine flowers and herbs, ibex and marmots, snow, the first bare rock with ore in it.
- **Done when** no cold region is at the bottom of a hot one in the "which touch which" table, each region differs from its
  neighbours by two things seen from afar (colour, outline, trees), and the spawn of ten seeds is on dry, walkable land.

### Delivery 2: the journey of the river

- **Places**: glacier with crevasses at cold sources, flood plain, marsh, bog, oasis, mangrove channels, delta with arms,
  damp banks. Wider valleys: this takes in step R4b of `worldgen.md` (meanders, valley profiles), which is not done apart.
- **Engine**: mechanisms 5, 6 and 7, and the field ranks.
- **Reasons to go**: fertile soil (useful once crops exist), peat as fuel, clay, reeds, ice, fish, otters, herons, beavers.
- **The measure that judges it**: a new line of the world report follows every river longer than 4 km and lists the regions
  it crosses. First baseline, then these proposed targets: half of them cross three regions or more; one in four begins in
  the cold; none begins in a desert unless a lone pool feeds it.
- **Done when** the owner walks one such river from ice to sea, its coordinates given by the report.

### Delivery 3: regional underground

- **Content**: about six rocks beside those there are, four to six provinces, veins tied to them, limestone caves, flooded
  caves, geodes, hot springs in volcanic land.
- **Engine**: geology, `where` for caves and pools. Geodes: a vein in shells (crust, lining), hollow only under the caves' own
  seal.
- **Also**: count cave mouths and the caves one can walk (ticket WG-03 of the world generation brief), before and after.
- **Reasons to go**: building stones, crystals, an ore that is easier to find here than there.
- **Done when** a cliff shows its layers near and far, one province lies under three regions, and the stop rule holds.

### Delivery 4: new regions

Tundra, steppe, badlands (layers bare to the eye, from 3), rocky desert with canyons, redwood forest, bamboo grove, heath,
ancient forest, limestone plateau with sinkholes (lone pools and shafts). Mostly files: if one needs engine work, that work
is a hole of mechanisms 1 to 6 and is mended there. Each brings its plants, its animals, a material, and a local variant.

### Delivery 5: small sites

Rock formations and arches, fallen trunks and stumps, small ruins, camps, sanctuaries. First spacing to try: something to see
each 130 to 215 blocks, from the 30 to 50 seconds of walk of `reports/Voxel procedural generation design.md`.
**Done when** a second pack adds a site, moves one of the game and removes another, and no chest gives twice.

### Delivery 6: rare regions

Volcanic field, mushroom forest, crystal valley (crystals break the surface), tropical archipelago with reefs. Rare by a
narrow mask, never by a hidden rule. What they give is beautiful or convenient, never required.

### Delivery 7: assembled sites

Abandoned mines along real veins, modular dungeons, underwater and underground sites, roads, bridges, then villages.
Villages are abandoned until the game has people to live in them; that is a project of its own.

### Where each biome asked for goes

| Biome | Kind | Delivery |
|---|---|---|
| Alpine conifers | region | 1 |
| Glacier, flood plain, marsh, bog, oasis, mangrove | local place | 2 |
| Tundra, steppe, badlands, rocky desert, redwoods, bamboo, heath, limestone plateau | region | 4 |
| Ancient forest | local place in forests | 4 |
| Volcanic field, mushroom forest | local place, rare | 6 |
| Crystal valley | local place over one province | 6 |
| Tropical archipelago | general relief of warm seas, and local places | 6 |

## Towards whole-world fields

What approach 3 would add, and where it plugs in. None is built now. What makes each possible is only this: climate, rain
(`supply`) and provinces are **named fields** that everything reads by name, ranks are checked, and the store of mechanism 5
takes another producer. Replacing a field by a computed one then changes the pack's file, not its readers.

| Extension | Gives | Needs | Where it goes | Cost |
|---|---|---|---|---|
| Distance to the sea | True maritime climate, bays and straits included | Mechanism 5 | A producer that reads general relief, before the climate | One sweep, 2 MB. Small |
| Winds and rain | A wet side and a dry side of each range | Distance to the sea | The same; feeds humidity and `supply` | One sweep along the wind, 2 to 4 MB. Small, to measure |
| Slopes facing the sun, sheltered hollows | Microclimates by exposure | Mechanism 5 | The same | 2 MB each |
| Erosion | Valleys and ridges cut by water, true watersheds | A faster start, or a file in the world's folder | Between general relief and climate: gives the height that the rest reads | 5 to 20 s by ADR 0016's estimate: too long at each start, so it must be stored |
| Geological provinces from plates | Ranges, volcanoes and rocks that agree | Delivery 3 | A producer that the provinces' two fields read | 2 to 4 MB, one sweep |
| Network of arms | Deltas that divide and join, braided rivers | Delivery 2 | `courses.mouths` | Small; more bends in the index |
| A start that changes with the seed | Worlds that do not all begin in the same wood: every noise is 0 at the origin, whatever the seed | Nothing | The search of the spawn, or an offset of the noises for new worlds | Small; the offset is a new generator version |
| Named places, a player's map | "The valley of ..." | Deliveries 2 and 5 | Reads the finished world; the client is told the names alone | Protocol |

**The only one that changes the order of things is erosion**: it gives a new general relief, so every world changes, and a
start must read a file. The others replace one named field.

**What is refused now**: a general "producer" trait, an enum with empty cases, a settings section that nothing reads, a graph
engine with its own scheduler. Two producers will say what they have in common; one does not.

## Packs and scripts

Answers to `docs/MODDING_SURFACE.md`, for the whole; each delivery brings its section up to date.

- **Data**: every value above. In the code: the grid of 64 blocks' default, the bounds that protect the server (reach of a
  site, octaves, soil, layers), and the way a river is laid at rest.
- **Other packs**: add, replace and `disable` by name for local places, provinces, pieces, sites, pools, heads and mouths, in
  fragments as today. Tags of biomes are joined from a biome's own file. A province is added without moving the others, by a
  box as biomes have.
- **Scripts**: none decides the land, as today (ADR 0015). Later, in delivery 5: a script reads which site a place is in and
  hears that a player entered one. It gets its `MS-` line then.
- **Shown**: tints, skies, ambiences and words of each biome by packs; names of regions are text keys.
- **Kept**: see below.
- **Server**: no new work in the tick. `generation_threads` and the column cache stay the two settings.
- **Example**: `content/examples*` has no piece of land (`MS-11`). Delivery 1 fills that hole with a region, delivery 2 adds a
  local place, delivery 5 a site, each played by a test.

## Worlds already made

- **They do not move.** A world keeps the settings it was created with, fragments included, and generates with them. New
  regions are for new worlds.
- **Every new setting may be left out, and the result is then today's, byte for byte.** The frozen goldens prove it at each
  delivery, without being changed. So `GENERATOR_VERSION` does not move; only the pack's `version` does.
- **If a correction must change the code's output**, the version rises and worlds open after a person agrees to a seam, as
  ADR 0020 has it.
- **Names**: no block and no biome is renamed or removed. `core:mountains` stays, as the dry rocky slopes. What names a biome
  outside the land (spawns, skies, loot) keeps naming those that old worlds have.
- **Later, if asked**: give an old world the new land where nobody went. The consent and the backup exist for a new generator
  version, not for new settings. Coasts would mostly agree, since continents do not change; the rest would show a seam.

## Determinism, threads and the far view

- Passes over the world work in whole numbers with a total order, as the courses do; only the sampling of fields uses
  floats, by the crate's rules. The same bytes on Windows and Linux are checked by the goldens.
- A pass runs once, behind the lock the courses have; afterwards every thread only reads. Nothing depends on which chunk
  came first. Each mechanism has the test "a column is the same alone, in its chunk and across a border".
- **Far view**: an estimate must give the same region, place, rock and site as the chunk. Each mechanism adds its part to
  `estimates` in the same commit, with a test. Budgets: `far-tile-estimated` 1 ms, `far-tile-exact` 6 ms with a debt at 11.5.
- **Simulation**: nothing ticks. Springs, lava and arms are at rest when generated (INV-33). A hot spring that harms or heals
  does it by the block's own rules.

## Budgets

| What | Today | Limit for the whole work |
|---|---|---|
| A cold surface chunk | budget 1.5 ms, accepted 2.7 | never above 2.7; each delivery says what it added, and above a tenth pays it back first |
| A chunk with caves | budget 2 ms | 2 ms |
| An estimated far tile | budget 1 ms | 1 ms |
| The pass over the world | under 1 s (0.6 s when written) | 1 s on the owner's machine until something is stored |
| Memory of the pass's numbers | 0 | 16 MB |
| Bytes of a fresh view | to measure | a quarter more at most, delivery 3 included |

## Risks

| Risk | What is done |
|---|---|
| The platform grows and the land stays dull | Each mechanism lands with the places that use it; the owner looks at each delivery before the next |
| The cost of a column creeps up with each region | Shared noises, the octave cap, the limit above |
| Cold at the sources freezes the start of the game: spawn on ice, no wood | Spawn measured on ten seeds in delivery 1; the rule of the spawn changes only if it fails |
| Everything is a local place, and regions dissolve | At most a third of a region may be taken by its variants; the report gives the share |
| Textures and models take longer than the code | Each delivery lists its pictures first and reuses what exists: sandstones, coarse dirt, mosses and ices are already blocks; the plants' generator already draws 75 species |
| A biome exists on paper alone | The report fails when one that is declared covers nothing |
| The fan of a delta shuts its river | Fan and arms are one kind; test on every mouth |

## ADRs to write, each Proposed, with its delivery

| Delivery | Decision |
|---|---|
| 1 | Amend 0015: layers under the top block, tags of biomes, a climate that reads the land (written) |
| 2 | Amend 0015 and 0016: local places; ranks of fields; what the pass keeps and who reads it; arms at one level |
| 3 | New: geology apart from the surface, and its cost in chunks |
| 5 | New: pieces and sites; marks of a generated chunk, and loot drawn at the first opening |
| 7 | Amend the last one: connectors, reach, roads in the pass |

## Decided here, to correct if wrong

1. No cold north nor warm south: climates are large patches, bent by height and sea.
2. Layers of rock follow heights, not the depth under the ground.
3. At most eight layers a province, about six new rocks.
4. What water places never moves the river.
5. Variants take a third of a region at most.
6. The general relief changes once, in delivery 1 (ranges, higher peaks), then no more until erosion. Continents keep the
   size chosen on 2026-12-23.
7. Step R4b moves into delivery 2.
8. Villages start abandoned; fertile soil waits for crops.

## Sources

- In the repository: ADR 0015, 0016, 0020, 0046, 0047, 0094; `docs/specs/worldgen.md`, `caves.md`, `forests.md`, `veins.md`;
  `reports/Voxel procedural generation design.md`; the world generation brief of `docs/design/gameplay/`.
- [Veloren](https://blog.jsbarretto.com/post/veloren): a coarse map of the whole world, kept and read afterwards.
- [Vintage Story](https://wiki.vintagestory.at/index.php/Modding:WorldGen_Concept): geologic provinces as a map apart from the
  climate, one of the inputs that choose the layers.
- [TerraFirmaCraft](https://terrafirmacraft.github.io/Documentation/1.20.x/worldgen/world-preset/): layers of rock as data, each
  naming what may lie under it.
- [Custom structures of Minecraft](https://datapack.wiki/guide/worldgen/custom-structures): pieces, pools and connectors.
- [Cube World's new generator](https://wollay.com/blog/new-world-generation/): a logical map of a region that links roads, rivers,
  bridges and villages before any block.
- [WorldEngine](https://github.com/Mindwerks/worldengine): rain shadow as a step of its own.
