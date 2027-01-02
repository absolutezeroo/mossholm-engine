# Items in the world, what blocks give, recipes, blocks that work

Plan, written 2026-12-27. L1 is written, not tested yet: thrown, moved, picked up, saved,
told, drawn, destroyed, and left by who dies. L2 is written, neither built nor tested yet: item tags, `drops`,
tables, every way a block goes, containers that spill; left of it, `with_data` and the scripts' hook, which wait for
the scripts. L3 is written, neither built nor
tested yet. Roadmap I5, and what is left of B5's furnaces.
It takes steps 4 and 5 of [`mod-data.md`](mod-data.md); stack data (its step 1) stays there.

Before it, a broken block gave nothing, `/give` was the only source of items, `SlotAction::Drop` and
`SlotAction::Craft` were refused by name, and nobody read the `harvest` that
`game_sim::mining_outcome` computes.

## The steps

| Step | What | Alone, it gives |
|---|---|---|
| L1 | Stacks lying in the world: thrown, falling, picked up, saved, drawn | throwing and giving to another player |
| L2 | Item tags, and what a block gives when it goes | mining has a purpose; chests spill |
| L3 | Recipes in a grid, in the inventory and at a workbench; the recipe book | crafting |
| L4 | Blocks that work: input, fuel, output, time | furnaces, and the machines of mods |
| L5 | The survival pack's own tables, recipes and blocks | a first loop: wood, tools, stone, ore, metal |

Each builds and is tested alone. The engine knows none of the words "furnace", "ore" or "wood":
L5 is pack files only, and a mod can do all it does.

## What others do, and what is taken

- Minecraft: a loot table per block, made of pools, weights, conditions and functions. Very free,
  hard to write. Taken: conditions, chances, tables shared by name. Left: weights by luck, functions.
- Vintage Story: the drops are a short list in the block's own file (`quantity: { avg, var }`, a
  `tool`, `lastDrop`). Taken: the list in the block's file, and "the first that fits stops".
- Create: a machine's recipe is a kind, ingredients, results with a chance, a time. Taken as such: a
  recipe names a kind, never a block, so that a mod adds a machine for the recipes of another.
- Minecraft's dropped items are entities, moved and compared with each other at every tick in every
  loaded chunk: known to weigh on servers. Not taken: here one that rests costs nothing.

Sources: `reports/Item system.md`, <https://minecraft.wiki/w/Loot_table>,
<https://minecraft.wiki/w/Recipe_(Java_Edition)>, <https://minecraft.wiki/w/Item_(entity)>,
<https://minecraft.wiki/w/Smelting>, <https://wiki.vintagestory.at/index.php/Block_Json_Properties>.

## L1: stacks lying in the world

**It is a real stack**, with its id, wear and data. It belongs to the chunk it lies in:
`ItemOwner::Lying(ChunkPos)`, `owner_kind` 3, the slot being its place among that chunk's. Throwing,
picking up and spilling are the `Move` and `Split` that exist, in the tick's one transaction. So a
stack is in a hand or on the ground, never both nor neither, whatever crashes when (INV-23 to 27).
Where it lies (position, time left) is a row of its own beside it.

**It moves like a body**, in `game_sim`, integers only, with the collision of players: a box a quarter
of a block wide, gravity, the slip of the floor, currents, belts (`carries`), lifts. It never blocks
a player nor a placement. The server sends how it left and where it came to rest; the client draws
the way between by the same function.

**Its cost** (ADR 0029):

- At rest it is in no list that is walked. It wakes when a cell it touches changes.
- One that moves is stepped only in chunks some client holds, within a budget per tick; past the
  budget it waits its turn.
- A player looks for stacks only in the cells around them, through an index by cell.
- Its end is a date in a queue, not a count at every tick.
- The chunks that hold some are known from the opening of the world: loading any other asks nothing
  of the database.

Not replicated entities but messages of the `World` channel, for the chunks near the player
(`lying_told_radius`): a list when the chunk comes, then *came*, *rests*, *count*, *taken by*, *gone*.
Each names a number of this run, never the `ItemId`.

### Every case

| Case | What happens |
|---|---|
| Key to throw (G) | one of the stack in hand; while sneaking, all of it |
| Picked in a screen, then a click around its window | what was picked is thrown, one at a time with the other button |
| Which way it goes | the server's own position and view of the player, never the message's |
| Thrown against a wall | it starts inside the thrower's own body, so never in a block |
| A whole holder (a full bag) | thrown and picked up like any stack, with what is inside |
| Picking up | by walking over it, after half a second; two seconds for whoever threw it, unless its item's `lies` says otherwise |
| Inventory full | it stays; what fits is taken, the rest stays with its time |
| Room comes back while standing on it | taken then: a change of the inventory asks again |
| Where it goes | stacks that may take it first (`stacks_with`), then the hand's slot if empty, then the first empty one |
| Two players in the same tick | the nearest; at equal distance the lowest `PlayerId`. One `Move`, so one winner |
| Dead, spectator, noclip | picks up nothing |
| A player leaving in that tick | leaves first or takes first, in the order of the tick; the stack follows (INV-27's planned scenario becomes its test) |
| Two alike side by side at rest | become one, if the sum fits one stack; the longer time left is kept, and the later wait before it is picked up. Not while two players both wait for what they threw |
| It falls in water | floats, carried by the current |
| Lava, fire | a block says `destroys_items(harm: "ns:harm")`; an item says `lies: (survives: ["ns:harm"])`. Gone, with its sound |
| A full holder in lava | its stacks go with it, each noted in the ledger |
| A block placed or falling on it | pushed out by the nearest free side, else up |
| Its floor is mined | it falls |
| A piston | pushed as a player is |
| The world's floor | it lies on it, like a player: nothing falls out of the world |
| The chunk below or beside is not loaded | it waits at the edge |
| It crosses into another chunk | the owner changes, one `Move` |
| Nobody near | it stops where it is; its time stops too once its chunk leaves the memory (the spawn area's never do: there it goes on) |
| Time | 5 minutes, then gone. A stack type may say another, or never: `lies: (lasts: S(600))`, `lasts: Forever` |
| Server stops or crashes while it flies | it is found where it was last written: at the start of its way, or its last chunk |
| Too many in a chunk (`lying_per_chunk`, 256) | alike ones become one wherever they lie in the chunk; still too many, a throw is refused (the stack stays in hand) and what a block gives replaces the one with the least time left, logged once |
| A player who throws at every tick | the same rate limit as other slot actions |
| Saves stopped | nothing is thrown, picked up nor given, as for edits |
| The item type is gone from the content | it lies there, drawn as the unknown item, and can be picked up |
| Death | see "Death" below |

### Death

The inventory is kept today. A world says which at its creation, `on_death: Keep | Drop`. With `Drop`
everything lies where the player died, stays 30 minutes, and is written in the same transaction as
the death. In what destroys items (lava), it lies at the last
floor the player stood on. In worlds that exist: `Keep`, nothing changes. For new ones the game pack proposes
one (`on_death` in `pack.ron`; the survival pack: `Drop`), and the form of a new world, or `server.ron`, may choose the other.
What finds no place (the chunk being read, a death above the world, no floor stood on) stays with the player.

### What is seen and heard

- The item turns and bobs, drawn as in the hand; 1 to 5 copies by the size of the stack; lit by its cell.
- Taken, it flies to the body of who takes it, whoever looks.
- All of it in `.ron`: height, speed of turn, copies, size (`assets/ui/lying.ron` of the engine's pack, each
  item able to say its own with `ground`), sounds and particles for thrown, landed, taken, burnt.
- `client.ron`: how far they are drawn, how many at most, the nearest first.

## L2: what a block gives

In the block's file. Left out, **a block gives itself**, so the 178 blocks need nothing.

```ron
drops: itself                                       // the default
drops: nothing
drops: table("mossholm_survival:leaves")            // crafting/loot/leaves.ron, shared
drops: [
    (item: "mossholm_survival:coal", count: (1, 3)),
    (item: "mossholm_survival:apple", chance: 5),   // in a thousand
]
```

An entry: `item` (or `table`, or `itself: true`, the item of the block that goes), `count` (a number or a range), `chance`, and `when`, all optional but the
first:

```ron
(item: "mymod:oak_leaves", when: (tool: "#mymod:shears"), last: true),
(item: "mymod:wheat", count: (1, 2), when: (state: { "age": "7" })),
```

- `when`: `tool` (an item, a `#tag` or a class with its tier), `state`, `by` (how the block went, a list, below),
  `biomes`, `not`. All of them must hold.
- `last: true`: if it gives, the entries after it are not read.
- `name`, in a table: what another pack calls the entry by. A file of `crafting/loot/` may change the tables of packs its
  own depends on directly (`changes`, with `entries` to add, `instead` and `without`) or take their place (`replaces`): 64 files
  a table at most, and 256 entries in it once changed; see the amendment of 2026-12-31 of ADR 0092.
- `one_of: [...]` in place of the `item`: exactly one of several, where entries each give or not by themselves (three
  of one time in three may give nothing, or all three). Each choice is an `item`, a `table` or `itself` with a `count`,
  a `weight` (1 to 1000, 1 when left out) and a `when`; one that its `when` keeps out leaves its place to the
  others. It is drawn anew for each of the entry's `count`, and the entry's `chance` and `when` hold for all of it:

  ```ron
  (one_of: [
      (item: "mymod:seed", weight: 3),              // three times in four
      (item: "mymod:gem", count: (1, 2)),
  ])
  ```
- **Each way a block goes may give something of its own** (the owner's wish, 2026-12-27): broken it gives itself,
  broken by its fall it gives shards, crushed it gives dust, washed away it gives nothing:

  ```ron
  drops: [
      (itself: true, when: (by: [broken, unsupported])),
      (item: "mymod:shard", count: (2, 4), when: (by: [landed])),
      (item: "mymod:dust", when: (by: [crushed])),
  ]
  ```
- A table naming tables: at most 4 deep, never in a circle, checked at load. At most 64 entries, and
  1,024 items given at once.
- `requires_tool` of `mining` stands before the list: the wrong tool gives nothing.
- `cargo xtask loot <block>` shows how a list is read for a tool, a way, a biome and a seed, entry by entry, and over
  many blocks how often each item comes. It says each chance in thousandths and in percent: a status that an item gives
  counts its own in percent.

**Item tags**: `tags/items/<name>.ron`, joined with `tags: [...]` in the item's file, as for blocks. The item
that places a block is also in the tags of that block, so `"#mossholm_survival:planks"` works in a recipe
with nothing more to write.

### Every way a block goes

| How | Gives | `by` |
|---|---|---|
| A player breaks it | yes, with the tool the server saw at work | `broken` |
| Its support is gone, a tree falls | yes, without a tool; `requires_tool` is not asked | `unsupported` |
| A fluid washes it away | yes | `washed` |
| It falls and cannot land | yes | `landed` |
| A piston crushes it, a block falls on it (a plant under sand) | yes | `crushed` |
| Time, a rule or a script turns it into another | no, unless it says so: `becomes(.., gives: true)` for time, the action `drops()` or `drops(table: ..)` for a rule | `changed` |
| Another is placed over it (`replaceable`) | no | |
| A command, a removed mod, the generator | no | |
| Building is free (cheats) | no: placing costs nothing | |

- One of several cells (a door, a bed) gives once, for the whole. A cell with two parts: each gives its own; one
  that two halves of the same block fill gives itself twice, as it was placed.
- **A tree of a thousand blocks**: what falls is added up first by item and by area of 4 blocks, then made
  into stacks. A thousand logs are about ten stacks, in one transaction.
- **A container that is not empty spills** its stacks (`Move`, not made anew), then goes. The refusal of
  today (ADR 0088) ends for it. Its screens close. More than 64 stacks on one spot are spread around.
- A block that keeps data (`keeps_data`): an entry says `with_data: true` and the item has it. Written once
  `mod-data.md` 1c and 1d are in.
- Draws are made by the server, from a seed of its own, new at each start, and the tick: a client can neither
  guess nor retry them.
- If the journal refuses the tick, neither the break nor what it gives happens.
- They appear inside the cell that emptied and leave it slowly.
- A mod may hear `items.on_block_gives` and change the list, before anything is made (`scripting.md`, "What a block
  gives"; written 2026-12-30).

## L3: recipes

**A grid, as in Minecraft** (the owner's choice, 2026-12-27): 2 by 2 in the inventory, 3 by 3 at a workbench.
The sizes are the screens' own, up to 9 by 9, so a mod may have a larger one.

`crafting/recipes/<name>.ron`, with a shape:

```ron
(
    at: ["mossholm_survival:crafting"],    // kinds of place
    pattern: ["PPP", " S ", " S "],
    keys: {
        "P": (item: "#mossholm_survival:planks"),
        "S": (item: "mossholm_survival:stick"),
    },
    gives: [(item: "mossholm_survival:wooden_pickaxe")],
    group: "tools",
)
```

or without one, in any order: `takes: [(item: "ns:a"), (item: "#ns:b", count: 2)]` in place of `pattern` and
`keys`.

- A shape fits anywhere in a grid at least as large, and mirrored unless `mirrored: false`. So a 2 by 2 recipe
  is made in the inventory, a 3 by 3 one asks for the workbench, with nothing to write.
- `at` names a **kind** (`crafting/recipe_kinds/<name>.ron`: its name and icon), never a block. A screen says which
  kinds its grid makes; several blocks may, of any mod.
- An ingredient with `wears: 1` is used, not taken. One with `leaves: "ns:bottle"` leaves that in its place.
  `keeps_data: true` hands what mods keep on its stack, and its wear, to the first thing given.
- `replaces: ["mymod:recipe"]` in the pack's own file takes the place of a recipe of its pack or of one it
  depends on. A file with nothing else takes it away.
- Checked at load: unknown items, empty tags, a letter of `pattern` with no key, a grid whose kind no pack has. A
  recipe that no grid makes, for want of its kind or of room, is a warning at the server's start and in
  `cargo xtask content-report`: a mod may bring the place.

**The grid's slots are real slots of the player**, far after those of the inventory (`FIRST_GRID_SLOT`), saved
with them. A group of the screen says `from: Grid, count: 9, columns: 3, makes: ["ns:kind"]`, and the look shows
what is made with the element `Made()`; one grid a screen. A block opens such a screen with `opens(screen:
"ns:name")`, which needs `interact(action: use)` and no `container`. Dragging, splitting and spreading over it are the slot actions that
exist. The result is no stack: the client works it out from the recipes it holds and shows it, and taking it
sends `Craft { recipe, times, to }`. The server matches its own grid again and does the whole in one transaction.
Later: a group `from: Block` that is a grid too, so that what is laid there stays in the block, for all to see.

| Case | What happens |
|---|---|
| The message | a recipe's number, how many times, the slot aimed at if any; the server looks up all the rest |
| The grid is not what the client thought | refused, nothing is taken, the slots are sent again |
| Not at the right place | refused: the block of the open screen is what counts, still there and in reach |
| Click on the result | made once; dragged to a slot, it goes there |
| Click with the modifier | as many times as the grid and the room allow, in one transaction |
| No room for the result, or for what an ingredient leaves | made fewer times; not even once, refused, and nothing is taken |
| Screen closed, walked away, block broken | what is in the grid goes back to the inventory, what does not fit is thrown at the feet |
| Left the game or crash with a full grid | the stacks are saved where they are, and go back the same way at the next join |
| Death | the grid follows the inventory: kept, or dropped with it |
| Two players at one workbench | each has their own grid |
| An ingredient that leaves something | in its place in the grid if that is empty now, else in the inventory |
| A tool that `wears` and is at its last use | it serves, then breaks |
| A stack with data | taken, since the player laid it there; `keeps_data` on an ingredient hands its data and its wear to the result, one at a time |
| A full holder | refused: nothing destroys a stack that holds stacks |
| Several recipes fit | one that may be made of the very stacks there first (an improvement may be refused), then the one with a shape, then the one that accepts the fewest items, then by name |
| Quick move from the inventory | never into the grid, as today between hotbar and storage |
| Sort, quick stack | never touch the grid |
| Double click, delay | each request is judged on what the grid holds then |
| A recipe the content no longer has | the number is of this content, which client and server compared at the start |

**The recipe book** is three elements that a look places where it wants, or leaves out: `Recipes`, `RecipeSearch`
and `RecipeTabs` (the `group` of each recipe). The survival pack puts them in a panel that a button shows. What the
player can pay for comes first, what is lacking is veiled, and the grid shows how the recipe under the pointer is
laid. A click lays the ingredients in the grid (`FillGrid { recipe, times }`): moves only, the
smallest stacks first, never one with data; what lay there goes back first.

## L4: blocks that work

```ron
components: [
    interact(action: use),
    container(screen: "mossholm_survival:furnace"),
    works(
        input: "input", output: "output",      // groups of slots of its screen
        fuel: "fuel",                          // left out: it needs none
        speed: 100,                            // in percent
        takes_s: 10,                           // what a recipe that says no time takes
        state: { "lit": true },                // while it works
        done: "done", burning: "burning",      // values of its screen
    ),
]
```

The kinds of place it is are what its input group `makes`, as a grid's. An item says `fuel: (burns_s: 80)`, with
`leaves` for what held it. A recipe may say `takes_s: 10`, and `chance` (in a thousand) on what it gives after the
first. The screen's file says what a group accepts: `accepts: Fuel`, `accepts: Items(["ns:item", "#ns:tag"])`,
`accepts: Nothing` (the output); a group that `makes` takes only what its recipes take. That holds for a click, a
swap, a shift-click and a script's insertion, on the server; what was there before stays and may be taken out.

**It is not a loop.** What is kept is: which recipe, since when, until when the fuel burns. The next moment
something happens is one date in a queue. A chunk that comes back is caught up to now in one computation,
as `timed` does (ADR 0053), and the stacks change in one transaction with that state.

| Case | What happens |
|---|---|
| Input taken away or changed for another | the work starts again from zero |
| Input added to | goes on |
| Fuel runs out half way | what is done goes back at twice the speed |
| Fuel is lit | only when there is something to make and room for it beside what the fuel leaves |
| Fuel left when there is nothing more to make | burns on, lost |
| Output full, or another item in it | waits, the work kept even once the fire is out, no fuel lit |
| Fuel that `leaves` (a bucket) | the bucket stays in the fuel slot, or goes in the output if there are others |
| A result by chance | drawn when it is finished |
| Two players with it open | both see it, as for chests |
| Nobody near, chunk unloaded | goes on: found further when someone comes back, as one that was watched |
| Many due at once, or away for long | so many events a tick, all blocks together; the rest at the next, each at its own date |
| Server stopped | time stops with it, the clock being the world's |
| Broken | spills all it holds; the fuel that burns is lost |
| Moved by a piston | no (`stays`), as chests |
| The recipe changed in an update | judged again: goes on if it is still the same recipe, else from zero |
| The screen's bars | two values, `done` and `burning`, sent when they change course; the client draws the way between |
| A thousand of them working | a thousand dates in a queue: about a hundred changes a second, budgeted per tick |

**For mods**: a script reads the recipes of any kind, starts a craft (`recipes.craft`), and sets the speed of
a block that works (`works.set_speed(at, percent)`, 0 stops it). A mixer turned by a shaft, a machine
that eats mana or an automatic crafter are then a pack file and a rule, not an engine change. A block that picks
up or puts down lying stacks (`gathers`, `throws`) is a component too: written 2026-12-27 with the sides of containers
(ADR 0095, K31 of [`block-mechanisms.md`](block-mechanisms.md)), neither built nor tested yet.

**Written 2026-12-27**, neither built nor tested yet: all of the table above, the slots' `accepts`, `chance`, and the
furnace of the survival pack with four recipes. **Left for later**: `away: Stops`; a signal that reads how full a
container is; the scripts' `recipes.craft` and `works.set_speed`, with the session that owns the
script API; the recipe book on a screen without a grid, and time, chance and fuel in what the pointer tells.

**Right after**, from the owner's crafting guide (`docs/design/gameplay/MOSSHOLM_CRAFTING.md`), written 2026-12-27: the book says
why a recipe cannot be made (another place, a thing missing, a worn tool, another recipe made of the same things); the
content report names recipes that compete for one grid; the server answers each craft with how often it was made and
what stopped it (`RecipeMade`, protocol 52), told under the pointer. Next: a thing that a recipe needs and neither takes
nor wears.

## L5: the survival pack

Written 2026-12-27, pack files only, neither built nor tested yet:

- **Wood.** The wood of a standing tree is a block that nobody places, so it had no item and gave nothing. It gives
  logs by how thick it is: each thick piece cut by hand, and of what falls about as many as there is wood; the thin
  ones, and leaves, a stick now and then.
- **Ores** give coal, or raw iron, copper and gold, smelted into ingots. Iron and copper ask for a pickaxe of stone or
  copper (tier 2), gold and obsidian for one of iron (tier 3).
- **Tools** of stone, copper, iron and gold: pickaxe, axe, shovel, hoe, sword. Gold is fast and soon worn. No hammer:
  the wooden one did nothing, and went on 2027-01-02.
- **Torches**, coal and metal blocks and back, bottles, the golden apple, the amber lamp, sandstone, and all that works
  by signals, whose wire is made of copper.

**The land holds the four ores** since 2026-12-27 (`docs/specs/veins.md`), so all of this is reached from the first tree
without `/give`. Only in worlds made after it: a world keeps the land settings it was created with.

Still given by `/give` alone, waiting for what would make them:

| What | Waits for |
|---|---|
| Bread, mushroom stew, honey | crops, mushrooms, bees |
| Potions | a place that brews |
| Slime, and so the sticky piston, which has its recipe | creatures |
| Bookshelf | paper and leather |
| Red sandstone, amethyst, crying obsidian | a place in the land |
| Saplings, which do not exist | trees that grow |

## Bounds (INV-22, INV-30)

`server.ron`: `lying_per_chunk` 256, `lying_moved_per_tick` 512, `lying_told_radius` 4 chunks, `lying_lifetime_s`
300, `death_drop_lifetime_s` 1800, `works_changes_per_tick` 64. In code, for the content: 8,192 recipes, grids of 9 by 9, 8 results,
1,024 tables, 256 kinds.

## What it changes for good

- Protocol 50, and with L2 content hash 28 (`destroys_items` and `lies` are the server's alone, not hashed): messages of lying stacks, the grid's
  slots, `Craft` with the slot aimed at, `FillGrid`,
  tables that stay on the server, recipes and kinds in the snapshot. Protocol 52: how a value of a screen moves
  (`ScreenCourse`). What L4 adds to the content is the server's alone, and not hashed.
- Three migrations: where stacks lie, the grid's slots, and the state of blocks that work. An older build refuses the world.
- Two decision records: ADR 0091, *stacks lying in the world belong to their chunk and are told by messages*,
  which amends ADR 0088, and, with L2, *drops and recipes are pack data, recipes name a kind*.
- New invariant: a stack at rest and a block that waits cost nothing per tick.

## Tests

Written before the code, one per row of the tables above. Beyond them: conservation over random sequences of
throws, pick-ups, breaks, crafts and deaths, ledger against world (INV-23); the process killed between any two
commits; two players and one stack in one tick; the same way of a stack on server and client; a caught-up
furnace equal to one watched; each refusal of `Drop` and `Craft`; a tree of the largest size within
the tick's budget. Bots throw, pick up and craft (`game_bots`).

## Not in it

Learning recipes, experience, quality, enchantments, items moved by hoppers through pipes (networks, `mod-data.md`
step 3), the hands' animation of crafting, crafting from chests around, creatures' drops (their step; the
tables are the same files).
