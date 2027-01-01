# What an item can do: the components of items

Plan, written 2026-12-27, asked by the owner the same day from a list of seventeen components, then from five
improvements of the sections that exist. Written so far, 2026-12-27: the first part of C1 (`costs` with `mine` and
`use`, `at_end`, `mends` in a grid, `/repair`, `cooldown`, the words and the colour of a name) and C3, built and
tested; then the first two parts of C4 (`held.gives`, `hands` of a status, `worn` and its slots), then, 2026-12-28, the looks of what is worn and what a status
allows (`fly`, `glide`), and the first two parts of C5 (what goes into a holder, what collects, its screen), not built yet. It follows ADR 0023 (one file per item,
optional sections) and starts once L2 of [`items-in-the-world.md`](items-in-the-world.md) is merged, both changing
the same files.

An item can today stack, wear, place a block, mine, be consumed, hold stacks, and lie in the world. Everything else
is a script's (`items.on_used`). A sword is an item that wears, and nothing wears it.

## The owner's list, and where each one goes

| Asked | Written | State |
|---|---|---|
| durable | `durability` | exists; costs by use and its end: C1 |
| tool | `tool` | done, of several classes too (C2) |
| consumable | `consumed` | exists |
| placeable | `places` | done, with the item's own rules (C2) |
| storage | `holds` | exists; what goes in, collecting, supplying, its screen: C5 |
| fuel | `fuel` | L4 of `items-in-the-world.md` |
| animation | the character's `assets/animations/` | exists for mining, use, hold and consuming; each step below adds its own entry |
| cooldown | `cooldown` | C1 |
| repairable | `durability.mends` | C1; in a grid with L3 |
| fluid_container | `pours` | C3 |
| equipable | `worn` | C4 |
| attributes | `gives` a status, while held or worn | C4 |
| weapon | `strikes` | C6 |
| projectile | `throws`, and files `projectiles/` | C7 |
| chargeable | `drawn` | C7 |
| enchantable | files `improvements/` | C8 |
| script | events added by each step | C1 to C8 |

The owner also asked that `lies` say how a stack falls, floats and bounces, and how it is picked up (C2).

Added: a block that is worked by a tool (C3), a description and a colour for the name (C1), one fixed order for the
use button (below).

Names are those of the files that exist: what the item does, in plain words, never a word of a game.

## What others do, and what is taken

- **Minecraft (Java)**: an item type has default components, and a stack may override each of them. Taken: the
  sections. Left: the override of anything by any stack; here a stack carries its wear, what mods keep, and its
  improvements, so that what a type does is read in one file.
- Its cooldown has a time and a group, the item's own name without one. Taken as such.
- Its enchantments are files: the items they go on, those they exclude, effects from a closed list, values by
  level. Taken: the file, the closed list, the exclusions. Left: places and weights in its own enchanting table; how
  an improvement is had is a recipe's or a mod's business.
- **Hytale**, as its community documents it: an item maps the primary and the secondary button to chains of
  interactions that branch and follow one another. Left: such a chain is a small language in data, what ADR 0058
  refused for blocks. Sections for the common cases, Luau for the rest.
- **Hits**: engines that rewind the others to what the attacker saw cap it, about 250 to 500 ms. Taken, with the
  low end (C6).

Sources, known on 2026-12-27 by the extracts a search gave, not read whole: the Java protocol's slot data
(<https://wiki.ronlab.site/content/minecraftwiki_en_all_maxi_2025-11/Java_Edition_protocol/Slot_Data>), Paper's data
components (<https://docs.papermc.io/paper/dev/data-component-api/>), NeoForge's enchantments
(<https://docs.neoforged.net/docs/resources/server/enchantments/>), Hytale's interactions
(<https://nevesb.github.io/hytale-modding-docs/reference/item-system/item-interactions>), Unity's server rewind
(<https://docs.unity3d.com/Packages/com.unity.netcode@1.8/manual/server-rewind.html>). C6 and C8 each read their
sources whole before their decision record.

## Rules that hold for all of them

1. **The side that is extended is the one that says it.** A pack that adds a block must not have to change the tools
   of another pack, nor the reverse. So a block says which class of tool works it, as `mining` does; a full bucket
   names its empty one; a projectile names nobody.
2. **What changes the body or the hands is a status** (ADR 0086). No second system of bonuses: one place adds them
   up, predicts them and shows them.
3. **A use is judged by the server on the stack in the selected slot**, never on what the message claims. In a
   mode with `free_items` (ADR 0099) it is that stack too, and nothing is worn, taken nor waited for.
4. **What goes and what it does are one commit** (INV-23, INV-24). If the journal refuses, nothing happens.
5. **Nothing at rest costs anything** (INV-30): a cooldown is a date, a status is computed when what is held or worn
   changes, never at each tick.
6. **A script is told, and may ask; it is never needed.**

### The use button

One press does one thing, the first of this list that applies. The client and the server follow the same function,
in `game_sim`.

| | What | Unless |
|---|---|---|
| 1 | The block aimed at answers (`interact`) | sneaking, as today |
| 2 | The block aimed at is worked by what is in hand (`worked`) | sneaking |
| 3 | `pours`: takes or pours a fluid | |
| 4 | `places` | no room, no block aimed at |
| 5 | A use that is held: `consumed` or `drawn`; or at once: `throws`, `worn` | its cooldown |
| 6 | `items.on_used`: the scripts | its cooldown |

- `consumed`, `drawn`, `throws` without `drawn`, and `worn` with `by_use` exclude one another in one file: refused
  at load, both sections named. An item that places a block may have one of them, as today.
- **A press refused does not fall to the next line.** Working a block that an area protects does not throw the axe.
- A press that finds nothing to do says nothing.

The break button strikes (C6) when a target is nearer than the block aimed at, else it mines. A press that struck
does not start mining until it is let go.

## Steps

| Step | What | Alone, it gives | Waits for |
|---|---|---|---|
| C1 | Costs by use, the end of wear, mending by script and command, `cooldown`, descriptions | tools that are never lost, magic items by script | L2 merged |
| C2 | `tool` with several classes, `places` with its own rules, `lies` with a motion | a drill, seeds, feathers and driftwood | L2 merged |
| C3 | Blocks worked by a tool, `pours` | hoe, axe on a trunk, shovel, buckets | C1 |
| C4 | Statuses given while held or worn, statuses of the hands, `worn` and its slots | armour, rings, boots, wings that carry | C1 |
| C5 | `holds`: what goes in, collecting, supplying, a screen | quivers, belts, seed bags, backpacks | C1 |
| C6 | `strikes` (its own decision record first) | weapons, between players until creatures exist | C4 |
| C7 | `throws`, `projectiles/`, `drawn`, and `supplies` of `holds` | bows, spears, bombs, shields, charged spells | C6 |
| C8 | `improvements/` | enchantments, gems, runes | C4; the strike ones, C6 |

Mending in a grid comes with L3 and `fuel` with L4, wherever this plan then is. Each step builds and is tested alone;
its numbers (protocol, content hash, migrations) are the next free ones when it lands. The survival pack's own items
come with each step, so that it can be tried.

## C1: the end of wear, cooldown, description

```ron
// items/wooden_pickaxe.ron
(
    durability: (max: 60, mends: [(with: "#mossholm_survival:planks", percent: 25, at: ["mossholm_survival:crafting"])]),
    tool: (class: "mossholm_survival:pickaxe", tier: 1, speed: 200),
)
// items/iron_sword.ron: mining is not what it is for
(
    durability: (
        max: 750,
        costs: (mine: 2, strike: 1, guard: 1, use: 3),
        at_end: becomes("mossholm_survival:broken_iron_sword"),
    ),
)
// items/horn.ron, heard by a mod's script
(stack: (max: 1), cooldown: (lasts_s: 30, group: "mymod:horns"))
```

### What a use costs

`costs`: how many uses each thing done takes, 0 to 1000; what is left out takes 1, unless the table says otherwise.

| Name | When | From |
|---|---|---|
| `mine` | a block that takes time is broken; without a `tool`, an item loses nothing unless it says so | C1 |
| `use` | a use was told to a script; 0 when left out, as today | C1 |
| `work` | a block was worked | C3 |
| `harmed` | worn, a harm took something from its player: by harm, `{"ns:blow": 1}`, its kinds included; nothing when left out | C4 |
| `strike` | someone was struck, however many at once | C6 |
| `throw` | it threw, or was let go | C7 |
| `guard` | drawn, the status it gives resisted a harm | C7 |

- One place for all of it: no other section has a cost of its own. A script takes what it wants:
  `items.wear(player, slot, uses)`.
- A use that costs more than what is left is done, then the item is at its end: never a use refused for a part.
- `ItemOp::Wear` takes one use at a time today; it gains how many.

### The end of wear

ADR 0023 says it, the owner's choice of 2026-12-08: at zero a tool is **broken and repairable, never destroyed**.
The code destroys it (`inventory/system.rs`, `wear`). C1 puts it right.

- `at_end`: `broken`; `gone`, for what is made to be used up; or `becomes("ns:item")`, another item. Without it,
  **`broken` for an item that something `mends`**, or that `holds` stacks (nothing destroys them: `gone` is refused
  there), and that is not `consumed`; `gone` for any other: the item guide
  asks that the short form keep its behaviour, and one that nothing mends would only fill a slot. The owner
  (2026-12-27): wait for the features, then `broken`.
- `broken` is enough for an item to be kept and mended. `becomes` is for one that turns into something else: other
  uses, another place in recipes, a look and a name of its own.
- `becomes` is one operation, `ItemOp::Turn`: the same stack, with its id, what mods keep on it and its improvements,
  so that a recipe that mends it can hand them back (`keeps_data`, L3). It starts with no wear. The new type must
  stack to 1, and hold at least as much if the old one `holds`: checked at load.
- Broken is no new state to save: it is a wear that has reached `max`. No migration, and the client already has the
  wear of each slot.
- `mends`, at most 8: what repairs it (an item or a `#tag`), how much of `max` one gives back, 1 to 100 percent, and the
  kinds of place it is done `at`. Each entry **is a recipe**, `<item>_mended`, then `<item>_mended_2`...: the worn item
  and one of what mends it, in any order. So the book shows it, blocks that work may do it, and another pack
  `replaces` it. Two of the same kind are joined by naming the item itself: the first worn one is mended, the other
  is used up. A recipe may also say it by hand: `(item: "ns:pick", keeps_data: true, mends: 25)`.
- `/repair [percent]`, a cheat, mends what is in the hand; `items.mend(player, slot, uses)` and `containers.mend(at, slot, uses)`
  are the scripts' (written 2027-01-01), made with what the same handler takes for it, or not at all.
- A new operation, `ItemOp::Mend { from, wear, to }`, checked against the wear it expects as `Wear` is.

| Case | What happens |
|---|---|
| A broken tool mines | as a hand: its class, tier and speed count for nothing, `requires_tool` gives nothing |
| It breaks in the middle of a block | the block being broken goes with the tool it was started with; the next is a hand's |
| Another of the same type is in the bag | it is not worn in its place: only the stack that worked is |
| Broken, and `consumed` | a consumed item that wears goes at its last use, as today; an `at_end` that says otherwise is refused at load |
| `becomes` an item that becomes the first again | allowed: each turn needs its own uses |
| `becomes` while worn or drawn | what is drawn is let go; the new one stays in the slot if it names it, else goes to the inventory, else is thrown at the feet |
| `becomes` an item the content lost | refused at load; a stack never turns into nothing |
| Broken, and worn or held | gives no status, resists nothing, strikes as a hand |
| Broken, and `places` or `holds` | still places, still opens: neither is wear |
| Broken in a recipe | a plain ingredient; refused where the recipe `wears` it |
| Broken as fuel | burns as any |
| A pack lowers `max` below a stack's wear | it is broken, not gone; raised again, it is whole |
| A pack takes `durability` away | the wear stays saved and means nothing |
| `mends` past a full repair | full; the ingredient is taken whole; an item with all its uses fits no such recipe |
| A stack with data or improvements | same data; same id by `/repair`, a new one in a grid, as all that is made there |
| The recipe's name has a file already | refused at load, the item's file named |
| Its last use | a sound and particles (`assets/items/`: `breaks`, else what `assets/ui/items.ron` says of every item), told to those near, and the slot drawn broken; not told of one that ends in a grid |
| Two uses in one tick at the last one | the second finds it broken: nothing is taken |
| A mode with `free_items` | nothing wears in the hand; a grid takes what its recipe takes, uses included |

### Cooldown

`cooldown: (lasts_s, group)`: from 0.05 to 3600 s; the group is the item's own name without one, and several items may
share it.

- It starts when a use **succeeded**: consumed, thrown, released, worked, or told to a script. Not when it was refused.
- It is the player's, not the stack's: throwing the item away and picking it up changes nothing.
- An item whose use puts a block down and is not consumed has none: refused at load, since nothing would wait.
- Its end is a tick, sent to its own player only. The client starts its own at once and takes the server's when it
  comes; without a word of the server for two seconds, it forgets it: this is what `interact`'s own missing cooldown lacked (ADR 0041), a refusal only the server knew.
- Saved with the player as a time left, like a status, so that leaving is no way round it.
- `cooldown_left(player, group)` and `start_cooldown(player, group, seconds)` for the scripts; 0 ends it.

| Case | What happens |
|---|---|
| Pressed during it | nothing is sent; sent all the same, refused and counted |
| The button is held through it | the next use starts when it ends, for `consumed`; not for the others |
| 64 groups under way | the one with the least left gives its place |
| Death | it goes on |
| The two sides disagree by a tick | the tolerance that consuming has; what was left is added to the next one, so that nothing is gained |
| `/scripts reload`, a pack that changes the time | what is under way keeps its end |
| Shown | a veil over every slot of the group that goes down with time: `cooldown_color` (all transparent: none) and `cooldown_edge` in `slot` of the `.ron` screens and of the bar |
| Whoever does not pay for items | it waits all the same: a cooldown is a rule of use, not a price |
| Its item leaves the content | what is left is kept and saved, unused, until it is over |

### Description

`assets/items/<name>.ron` gains `words` (a text key, ADR 0073: one or several lines under the name on hover),
`name_color`, `breaks` (sounds, particles) and `light` (the held light of an item that places no block). The hover box
adds by itself, as the slot's look says (`tip_facts: [Uses, Mends, Cooldown]`, a list that hides and orders): uses left, what mends
it, cooldown; with the steps that bring them, what it gives and resists, strike, improvements. `words`, `name_color`
and these lines are written, `breaks` and `light` too. A client's own look: neither hashed nor sent. A script may add lines to one stack later,
with the names of items.

## C2: `tool`, `places` and `lies` say more

**Written 2026-12-31** (protocol 79, content hash 42, `content/examples_hands`). As written, it says this, which the plan left open or had otherwise:

- The arm plays the clip of the first of the item's classes that has one, whatever is mined: nobody is told what another player mines.
- An item that asks anything to place its block places it **from the hand alone**. The others of its player are not looked at, nor does another item that
  places the same block pay for it. It is the server's `AskingHand`, beside what is counted for every other placement.
- Not enough in the hand, or not on that block: the press does nothing, and nothing is sent. Asked all the same, it is refused after the reach is checked.
- `floats` goes to 80, not 100: a heavy one lying higher would come out of the fluid and fall back for ever. `sinks: true` is a field of its own.
- A bounce counts only for one that came at a certain speed, not for what a tick alone pushes against the block: one that a fan or a field holds there
  stays. So everything comes to rest, whatever it says (a property test, over floors, blocks and water).
- `joins_within: 0` keeps apart those that come to rest; a part of the world with too many stacks still joins those alike.
- No warning about `consumes` and the block's `drops`: the page of the reference says it.

What is written today stays right, word for word: each keeps its short form, and a value left out is today's.

### A tool of several classes

```ron
tool: [
    (class: "mossholm_survival:pickaxe", tier: 3, speed: 600),
    (class: "mossholm_survival:shovel", tier: 2, speed: 400),
]
```

One or a list, as the `count` of a drop is a number or a range: no `classes` field around it. At most 8, each class
once. A block names one class, so one entry at most answers it, and the formula of `game_sim` does not change: it is
given that entry, or a hand.

| Case | What happens |
|---|---|
| None of its classes is the block's | as a hand, as today |
| The arm's clip | that of the first with a clip, at work as while held |
| `drops` that ask for a class and a tier | any entry that has both |
| `worked` (C3) by a class | the same |
| Two classes for one block | cannot be: `mining` names one |
| Costs | one `mine`, whatever the class |

### `places` with rules of the item

```ron
places: "mossholm_survival:oak_sapling"
places: (block: "mossholm_survival:oak_sapling", consumes: 1, range: 5, on: ["#mossholm_survival:soil"])
```

- `consumes`: how many of the item one placement takes, 1 to 999, all from one stack as today: the one in hand, else
  the first that has enough.
- `range`: how far it places, in blocks, 1 to 8, in place of the player's 5. The aim, the prediction and the server's
  check read the same number.
- `on`: the blocks and `#tags` it may be placed against, in the form `requires_support` has. **It is judged once, as
  it is placed.** What a block needs to stay is the block's: a sapling that must stand on soil says so with
  `requires_support(on: ...)`, or it would stay there once the soil is gone. For that, its `on` takes `#tags` too,
  which it does not today.

| Case | What happens |
|---|---|
| Two items place the same block with other rules | allowed: seeds from a bag, or a sapling |
| Not enough in one stack | refused, drawn as a placement that cannot be |
| Broken again | gives what the block's `drops` say, by itself one: `consumes: 4` says its `drops` too, or the pack is warned |
| `on`, aimed at a `replaceable` block | the block the new one would stand against is looked at, not the one replaced |
| Free builders | nothing taken; `range` and `on` hold |
| A script, a command, the generator | not bound by the item's rules, only by the block's |
| `range` with the `reach` of a status (C4) | added, within the engine's bound |

### `lies`: how it moves and is picked up

```ron
lies: (
    lasts: S(600),
    motion: (gravity: 100, floats: 80, bounce: 15, slides: 60),
    taken_after_s: 0.5,
    joins_within: 1.5,
)
```

Whole numbers in percent, as the `body` of a status: `game_sim` holds no fraction (INV-05).

| Field | What it does | Without it |
|---|---|---|
| `gravity` | 0 to 400; under 100 its fastest fall lowers with it, so a feather drifts | 100 |
| `floats` | how much of it is out of what it floats in, 0 to 80; or `sinks: true` for a stone | 25 |
| `bounce` | the part of its speed it keeps as it meets a floor or a wall, 0 to 90 | 0; the floor's own `surface` is added |
| `slides` | how much it keeps sliding, 0 to 400 of what the floor gives | 100 |
| `taken_after_s` | before it can be picked up, 0 to 60 | 0.5 |
| `thrower_waits_s` | how much longer who threw it waits, 0 to 60 | 1.5 |
| `taken_within` | how far around a player it is picked up, 0 to 4 blocks; half as far above and below; past the default, with nothing solid on the way | 1 |
| `joins_within` | how near one alike is, both at rest, to become one with it, 0 (never) to 2 blocks | 0.5 |

- **The motion is told to the clients**, with the item's type: they draw the way with the server's function. `lasts`,
  `survives`, `taken_after_s`, `thrower_waits_s`, `taken_within` and `joins_within` stay the server's.
- **Whatever it is, it comes to rest**: a rebound under a small speed is none, `bounce` stays under 100, a gravity of 0
  still ends in the air's drag. One at rest costs nothing (ADR 0091), and the budget per tick bounds the others.
- `joins_within` is looked at once, as a stack comes to rest, in the cells around it; never again and again.

| Case | What happens |
|---|---|
| Gravity 0 | rests where the air stopped it; pushed by a fan or a piston, moves again |
| `floats` in lava, in a mod's fluid | as in any fluid, if it survives it |
| A bounce off a block that has a `bounce` | the two add up, 90 at most |
| Two alike with other `joins_within` | cannot be: alike is of one type |
| A pack changes the motion | what lies moves so at its next wake |
| Thrown by C7 | the projectile's motion until it stays, then this one |

## C3: a block worked by a tool, fluids carried

### `worked`, a component of the block

```ron
// blocks/oak_log.ron
components: [
    worked(rules: [
        (by: (class: "mossholm_survival:axe"), into: "mossholm_survival:stripped_oak_log"),
    ]),
]
// blocks/dirt.ron
worked(rules: [
    (by: (class: "mossholm_survival:hoe"), into: "mossholm_survival:farmland", faces: [up], above: clear),
])
```

A rule: `by` (an item, a `#tag`, or a class with its least tier), then `into` (another block, the properties both have
kept) or `set` (a property and its value), and if wanted `faces`, `when` (states), `above: clear`,
`gives` (a table, a file of `crafting/loot/`), `takes` (how many of the item in hand go) and with it `leaves` (the item given for
them). The first that fits is the one. At most 16. `set` is written `{"stage": 2}`, as `when`. **Built 2026-12-27**, but
for what is marked so below.

So bone meal, a key, wax, a dye or shears are the same line as a hoe.

- It rides `Edit::Interact`: expected state, reach, rate limit, areas, prediction and rollback are those of a press
  (ADR 0041). The server reads the selected slot; slot changes travel on the same ordered channel.
- `into` follows the rules of any change of block: nobody trapped, a block of several cells whole, supports judged
  again, falls and fluids woken.
- Looks, to come: `worked` in `assets/blocks/` for sounds and particles. The arm plays `use`, by class.
- It takes the right to build, as well as the one to interact, and an area whose blocks may be used keeps them from being
  worked.
- A cooldown of the item holds it back and starts with it.

| Case | What happens |
|---|---|
| Two players, one block, one tick | the first; the second's expected state is wrong, refused |
| The tool breaks by it | the block is worked, the tool is broken after |
| `gives` | lies in the world where the block is, as drops |
| `leaves` with a full bag | the same |
| `into` a block that is not there | refused at load, file and line |
| `worked` and `interact` on one block | `interact` first; sneaking skips both |
| A mixed cell | nothing, for now (to come: the half aimed at, if the result may share the cell) |
| What it becomes would not stand there | refused |
| The item holds stacks | works, unless the rule takes it: nothing destroys what is inside |
| Placed and worked in one tick with one item | the first of the two: the stack is counted once |
| A script | `blocks.on_using` before and `blocks.on_used` after, as any press; to come: `blocks.on_working` before (may refuse), `blocks.on_worked` |
| Free builders | works, nothing worn nor taken; `gives` nothing |

### `pours`: a bucket, a flask

```ron
// items/water_bucket.ron
(stack: (max: 1), pours: (fluid: "mossholm_survival:water", empty: "mossholm_survival:bucket",
    taken_sound: "mossholm:splash_small", poured_sound: "mossholm:splash_small"))
```

The full one says it all. The empty one says nothing: an item that some `pours` names as `empty` takes that fluid. So a
mod's new fluid goes in the game's bucket with one file. Two full items for the same pair of empty and fluid are
refused at load, both files named. No amount on a stack: a tank is `keeps_data` or a mod's.

- Two edits, appended to `Edit`: `Scoop { cell, expected }` and `Pour { against, face, fluid }`, predicted as
  the others. The commit holds the fluid's change and the exchange of items.
- To take, the ray also stops at a source of that fluid. Only a source is taken, never a flow.

| Case | What happens |
|---|---|
| Several empty ones in the stack | one becomes full, in a stack that takes it or the first free slot; without room, refused. The last keeps its slot, so a full bag is no obstacle to it |
| Poured where it already is a source | in the cell beside, across the face aimed at; refused if it is one too, and the item stays full |
| Poured in a flow of the same fluid | becomes a source |
| Poured in another fluid | takes its place, as in Minecraft; what is around reacts by its own rules (ADR 0047) |
| In a block that `holds_fluid` | fills it; taken from it in the same way |
| On a `floodable` or `replaceable` block | washes it away, which gives as `washed` |
| In a chunk not loaded, an area, out of reach | refused as an edit |
| A source that is part of a `renewable` pool | fills again by its own rule |
| Poured on oneself, on another player | allowed: a fluid blocks nobody |
| Consumed and poured (a flask one drinks) | `consumed` when no block is aimed at, as with `places` |
| Free builders | the item in hand does not change |

## C4: what is held or worn

### Given while held or worn

```ron
// items/miner_ring.ron
(stack: (max: 1), worn: (slot: "mossholm_survival:finger", gives: ["mossholm_survival:swift_hands"]))
// items/torch_of_calm.ron
(held: (gives: ["mymod:calm"]))
// rules/statuses/swift_hands.ron
(hands: (mine: 30, reach: 1))
```

- `held.gives` and `worn.gives` name statuses without `lasts_s`. As for a gauge's (`gives`), **what is held or worn
  alone decides of them**: given otherwise they go, taken off they come back, and they are not saved. A status given
  by a gauge and by an item, or by an item and for a time, is refused at load, both files named: a potion and a ring
  have each their own.
- Several items may give one status: it counts as many times as there are, up to its `stack(most)`.
- Recomputed when the selected slot, a worn slot, or the end of wear changes; never at each tick.

**What a status gains**, each in the status's file and so open to food, gauges and scripts too:

| Section | Fields |
|---|---|
| `hands` | `mine`, `strike`, `recover` in percent; `reach` in blocks, -4 to 8 |
| `gauges` | `max`: moves the upper bound (gauges.md left it for later) |
| `allows` | `fly`, `glide`: what the body may do as long as it lasts |

`mine` and `reach` enter the shared functions of mining and reach, so both sides know the same number; they travel
with the player's statuses, as `body` does. The bounds are the engine's: reach never passes what the server streams
and the edits accept. Attributes of a mod's own (luck, mana cost) are read with `statuses.has`.

`allows: [fly]` changes a decision of gauges.md, "a flight is a right": it stays one, given by the server for as long
as the item is worn. A step of C4 of its own, with an amendment of ADR 0086, since `glide` is a new movement in
`game_sim`.

### Worn

```ron
// player/worn_slots/head.ron: the slot `mossholm_survival:head`
(order: 10)
// items/iron_helmet.ron
(
    durability: (max: 165, costs: (harmed: {"mossholm_survival:blow": 1})),
    worn: (slot: "mossholm_survival:head", gives: ["mossholm_survival:iron_head"], by_use: true),
)
// assets/items/iron_helmet.ron
(worn: (parts: ["iron_helmet"], layers: ["iron_neck"], hides: ["head_overlay"]))
```

- **Slots belong to packs.** The engine knows none; a mod adds `mymod:back` for its wings, in its own file. An
  item names its slot; a slot does not say what it takes. `count` makes several of one. At most 32 slots in all.
- **Real slots**, saved: those of the player's inventory from 8192 on (ADR 0100). Their numbers follow the content and
  are never kept: what a change of packs moved is put back where its item says.
- A group of a screen says `from: Worn`, with `slots: [...]` for some, or none for all of them in `order`: the
  game's inventory then shows the slot of a mod it has never heard of. An empty slot shows the picture its pack gives
  (`assets/ui/worn_slots.ron`), and says its name.
- **Looks**: the parts and skin layers of the wardrobe files (ADR 0082), named by the item's look. What is worn is
  replicated to who sees the player, as item types; the client does the rest. A `hides_worn` of the player's own
  settings of appearance is left for later.
- **Resistance** is the `resists` of the status given. Every worn item whose `costs.harmed` names the harm is worn by it.

| Case | What happens |
|---|---|
| Put on | dragged, moved quickly (Shift: to its slot if it is empty), or used in hand with `by_use`: exchanged with what is there |
| A stack of several | one is put on, the rest stays |
| Its slot is not the one aimed at | refused |
| Moved quickly out of a worn slot | to the inventory; without room, refused |
| Sort, quick stack, `items.take`, payment for a block | never touch what is worn |
| `items.count`, `items.all` | do not count it: `items.worn(player)` lists it |
| Broken while worn | stays there, gives nothing, is still seen |
| Death | follows the inventory: kept or dropped with it, the owner's `on_death` |
| Dropped on the ground | a real stack like any other |
| The pack of the slot is gone | the stack goes back to the inventory at the next join; without room, it waits there, kept |
| The item no longer names that slot | the same |
| 32 statuses held already | what is worn comes before what a script gives; past that, waits for room |
| A flying player takes off what let them fly | falls, with the harm of a fall |
| Upper bound of a gauge lowered by taking off | the value comes down to it: no harm, nobody dies of it |
| Taken off and put on again to heal | putting on moves the bound, never the value |
| A character without the bone or the layer | nothing drawn, the rules are the same |
| First person | the body's own rule: what it covers of the arms is seen |
| Two in one tick on one slot | in order; the second's `expect` is wrong, refused and sent again |
| A script | `items.on_wearing`, `on_taking_off` before (may refuse); `on_worn`, `on_taken_off` after |

### In what order

| Part | What | State |
|---|---|---|
| C4a | `held.gives`; `hands` with `mine` and `reach` | written 2026-12-27 |
| C4b | `worn` and its slots, saved, on a screen, in the scripts; `costs.harmed` | written 2026-12-27 |
| C4c | the looks of what is worn, told to who sees the player | written 2026-12-28 |
| C4d | `allows`: `fly`, `glide` | written 2026-12-28 |

As written, C4b differs from the first plan in this: no owner `Worn(player)`, no table of the world and no `accepts`
(ADR 0100 says why); an item that `becomes` another while worn goes to its new slot or to the inventory, and with no
room waits in its slot, giving nothing, where the plan threw it at the feet; `by_use` tells no script of a use.

As written, C4c says this, which the plan left open:

- An item's `worn` names layers and parts of the character, `pack:name` for those a pack brings in `player/wardrobes/`; each
  takes the place of the look's own in its category or slot. A thing to wear over the clothes has a category of its own
  (`categories: {"gloves": (over: "torso")}`).
- Two worn things that take one place: the first in the order of the slots is seen. What one `hides`, it hides of the
  others too.
- A layer is laid out for one body: an item for several names one for each, and the one that fits is drawn.
- Its colours are its layers': a player's own colours (`cloth_a`...) tint it only if its image is painted with them.
- `content/examples_worn` wears a straw hat (a part) and gloves (a layer) on the game's character. The survival game
  still has no slot of its own.

As written, C4d says this, which the plan left open:

- **Glide**: JUMP held off the ground, on the way down; SNEAK or letting go folds it. About 8 blocks a second across for
  1.5 down, said by the body (`glide: (speed, fall, half_life_ms)`, `can: (glide: false)`), in percent by the status
  (`body: (glide, glide_fall)`). Climbing, swimming and flying come first. What lifts a body lifts a glider too, that
  goes on gliding.
- Opened in a fast fall, it slows over some 8 blocks at the worst; what was fallen is forgotten only then.
- **Fly**: the jump key twice, as ever; the base speed at most, no noclip, no mark of a cheat. Saved in flight, its
  player comes back in flight if what it wears or has still lets it.
- Where a status keeps from it (`cannot: [glide]`, `[fly]`), it wins; both in one file are refused.
- Seen: the movement `glide` of `assets/animations/` and of a part's `plays` (without a clip, `fly`'s); a gauge may ask
  `gliding`. `content/examples_worn` has wings that open, and a feather that has who holds it fly.

`strike` and `recover` of `hands` come with C6, where something reads them. As written, C4a differs in this:

- What is in hand gives no status that moves a gauge's `max`: scrolling the bar past it would cost life at each
  turn. What is worn may (C4b), its status given before the player's gauges are brought within their bounds.
- Nor one that acts at `once`: put away and taken out again, it would do it again. The same for what is worn.
- A block's time counts the hands tick by tick, on both sides, and a tool only while it is in hand: judged at the
  start or at the end alone, an item taken out for the last instant would serve for the whole block, and a tool named
  from the bag would work beside what another item gives. The client learns of a change a little after the server: half a
  second of the best speed is left to it, once for each block.

## C5: bags, quivers, belts

`holds` exists: real stacks inside a stack, moved by scripts alone (`mod-data.md`, step 1b). This makes it useful
with no script.

```ron
// items/quiver.ron
(
    holds: (
        slots: 12, per_slot: 64,
        accepts: ["#mossholm_survival:arrows"], rejects: ["#mossholm_survival:explosive"],
        collects: true, supplies: true,
        screen: "mossholm_survival:quiver",
    ),
)
```

- `accepts`, `rejects`: items and `#tags`; `rejects` wins, and everything is accepted without `accepts`. They hold for
  every way in, scripts included.
- `collects`: what is picked up goes in it first, if it accepts it.
- `supplies`: what a throw, a placement or a `worked` rule takes may come from it. The hand's own stack pays first,
  then the inventory, then the bags, in the order of their slots.
- `screen`: used in hand, it opens on what it holds (`from: Held`), moved as a chest's stacks are. Without it, only
  scripts, collecting and supplying reach the inside.
- **Where it collects and supplies**: from the inventory or worn (C4: a belt, a back). In a chest it only holds.
- **What the client must know.** It is told nothing of the inside today. For each kind of item a `supplies` bag holds,
  its own player gets one number, how many, sent when it changes: enough to know that there is something to draw, to
  place, and to show it beside the hand. The stacks themselves are sent to who has its screen open.

Cut in three:

| Part | What | State |
|---|---|---|
| C5a | `accepts`, `rejects`, `collects` | written 2026-12-28 |
| C5b | `screen`: a holder opened from the hand | written 2026-12-28 |
| C5c | `supplies`, and the counts its player is told | with C7 (the owner, 2026-12-28) |

`supplies` waits for C7: a placement and a `worked` rule ask for the item in hand, whose stack pays first, so that a
holder would never pay for them. What `throws` takes is the first thing it has to give.

As written, C5a says this, which the plan left open:

- The lists hold 1 to 64 names, each once; their tags are looked up when the server starts. Hashed nowhere, sent to
  nobody.
- What collects does so while carried or worn, not from the grid of a screen. Several stacks of one kind inside count
  as "some of it" only if they would be one stack (same wear, same data).
- A holder that lies on the ground goes into another that accepts it only if it is empty, as when a script puts it there.
- What goes straight from the ground into a holder names no player in its operation: the player waits for the write all
  the same (INV-28), recorded beside it (`ChunkSaves::record_inside`).

As written, C5b says this, which the plan left open:

- The screen is an ordinary one with a group `from: Held`, of no more slots than the item has; it has no group
  `from: Block`. Its slots show the first ones, and what lies past them is kept.
- Whatever is asked of it is judged as for a chest, and by what the holder says besides: `accepts`, `per_slot`, one level
  deep, `inner_stacks`. A stack that is too large for a slot goes in as many as fit, and comes out in stacks of its usual
  size. The holder itself does not move into its own slots.
- The scripts are told of no `items.on_used` for that use, as for `by_use`. `cooldown` holds.
- It closes as soon as the stack is not where it was used; choosing another hotbar slot does not close it.
- What it shows is told at the revision of the player's inventory, the holder being part of it.
- `content/examples_worn` has a satchel: worn on the back or carried, it takes in the ground and the rock its player
  digs.

| Case | What happens |
|---|---|
| Collecting, two bags accept it | those that already hold some of it first, then the order of the slots |
| Collecting, the bag is full | the inventory, as today |
| Items given by a script, a recipe, a chest | not collected: only what is picked up from the ground |
| `supplies` and `sort`, `items.take`, `items.count` | what is inside is not counted nor taken, as today |
| Stacks inside with data | supply nothing by name, the rule of `mod-data.md`; ammunition with data is taken by its slot |
| The type accepts less after an update | what is inside stays, may go out, none comes in |
| `accepts` a holder | one that is empty may go in; a holder that holds something never does |
| Its screen is open and the bag is moved, thrown or worn | the screen closes |
| Another player opens it | cannot be: it is opened from the hand |
| Used in hand with a block aimed at that answers | the block first, as any use |
| `screen` with `consumed`, `drawn`, `throws` or `by_use` | refused at load, one use for one press |
| A stack of bags | none: a holder stacks to 1 |
| Death | goes with all it holds, or stays with it |
| Too many stacks in all the bags of a player | the bound that exists: refused, nothing half done |

## C6: striking

**ADR 0101, accepted 2026-12-28.** Where it differs from what follows, it wins: the time a blow
lands is the item's (`lands_s`), not the clip's; the client says how late it saw the others; `arc` and `lands_s` are sent too; creatures, which
exist by now, are struck from the start; a weapon is a chain of blows. Steps: **C6a** who is struck, and the item's section; **C6b** the message and
creatures struck, that flee, die and give; **C6c** the client's button, swing and what is seen; **C6d** the push; **C6e** between players.

As written, C6c (protocol 71, content hash 38): the button, the pace, the swings of oneself and of others, creatures seen and heard as they are struck
(`crates/game_client/DESIGN.md`, "Striking"); a mode's rule `strikes`, apart from `interacts`; `hand.ron`, a game pack's
alone, for a bare hand and all that does not strike by itself; `strike` in `assets/animations/`, a clip for each blow of the swords.
Open until the land has plants one walks through (only the sea has some today): a blow aimed at one that stands before a creature cuts the
plant, since the nearest thing aimed at wins. To ask the owner then: should a blow go through what stops nobody?

As written, C6d: a blow pushes the creature it strikes away and a little up (`game_sim::push_away`), less what its file `resists_push`, in percent; the speeds
of several blows add up to 20 blocks a second at most. Players are pushed by the same function once they are struck (C6e).

As written, C6e, first part (protocol 73): players strike one another where the world lets them, among those their client receives and where it draws
them; harm, resistances, what is worn and death as for any harm; the push. `players_harm_players` is in the world's database, not in `world.ron`,
which is written once: off, and changed by `/pvp`. A blow goes through a player whose mode spares it.

As written, C6e, second part (protocol 74): a status changes the blows of who has it, `hands: (strike, recover)`, in percent: how much they take, how fast they land and
follow one another; and `resists_push`, the part of a push it takes away. `recover` alone is told to the clients, which predict the pace; the rest is the server's.
A blow that takes nothing pushes nobody and wears nothing. Scripts hear it (script API 0.15.0): `harms.on_dealt` has `by`, the player, and `item`, what they held (not `with`,
a word of WIT); `harms.on_died` has `by`. Of a status that the blow gave and that kills later, nobody is named. What is done to creatures is told to no script yet:
their module is step V8 of `creatures.md`.

As written, C6b (protocol 70): `ClientIntent::Strike`, `striking.rs`, `creatures/harmed.rs`. A creature dies of a gauge of its file with
`at_min: die`, by the name the harm `takes_from`; it `gives` from a table; `striker` and `harmed_within(s)` say who and when. The game's animals leave meat, leather and feathers
(`crafting/loot/` of the game pack), but the crab, nothing.


```ron
// items/wooden_sword.ron
(
    durability: (max: 60),
    strikes: (harm: "mossholm_survival:blow", amount: 4, every_s: 0.6, reach: 3, arc: 40, push: 0.4),
)
```

- **The client says when, never whom**: `ClientIntent::Strike { tick }`. The server has the inputs of that tick, hence
  the view and the item in hand. It finds who is in reach and in the arc, nearest first, at most `most` (1), with
  no block between.
- **Rewound, and bounded**: the others are where the attacker saw them, from the ticks kept for each player, 250 ms
  back at the most (`strike_rewind_ms` in `server.ron`). Only cells around the attacker are looked at (ADR 0032).
- **When it lands**: at the clip's `contact`, on the server's tick (step 15 of `animations.md`).
- The harm goes through the one place of ADR 0086: kinds, resistances, safe places, gauge, death. `push` is a speed
  given to the body, predicted by its own player once told; bounded.
- The bare hand strikes as the pack says, in a file of its own (`hand.ron`), or not at all without one.
- `players_harm_players`, kept by the world, off by default: weapons then only do for creatures.

| Case | What happens |
|---|---|
| Pressed faster than `every_s` | the next waits, one at most; `recover` of a status shortens it |
| The slot is changed during the strike | it is lost |
| Two kill each other in one tick | both die: strikes of a tick are all judged, then done |
| The target left, died, or is being placed | nothing |
| Behind a corner on its own screen | may be struck within the rewind, never past it |
| A client that says old ticks | brought back within the bound; counted |
| Into a harmless place or a closed area | the target's place decides, at the tick of the blow |
| Out of one, at a player | nothing: what the other could not give back is not done; creatures are struck |
| Struck again at once by several | each attacker has their own time; no shared shield of time |
| Nobody there | the arm swings, nothing is worn |
| A block nearer than the target | mined, not struck |
| Scripts | `harms.on_dealt` says who did it and with what, `harms.on_died` who |

## C7: thrown and drawn

**Written 2026-12-31, ADR 0106** (protocol 82, content hash 43, script API 0.32.0; `content/examples_hands`, the quiver of `content/examples_worn`, the bow
of the game). As written, it says this, which the plan left open or had otherwise:

- What cannot throw for want of ammunition is refused by the server, which tells the client nothing: its own player sees it drawn for a second
  at most, then lowered. The others never do. The client knows what its player carries, not what is in the bags that supply.
- What the first bow finds beside the hand comes first, then the other slots in their order, then the worn holders that say `supplies`.
- `goes_through` of blocks is `through`, a list of names and tags of the projectile, whatever `on_block` says. A block goes nowhere by data: a script puts one
  where a flight met something (`projectiles.on_met`, `examples_hands/scripts/snare.luau`).
- "Struck by a harm that says so" lets go of nothing yet: no harm says it.
- A harm that takes something while an item is drawn wears it by `costs.guard`, 0 without it. Let go, an item without `throws` costs
  `costs.throw`, as one that throws.
- What only `throws` goes once for each press of the button, held or not.
- A player is asked of no script before it draws or throws, nor before a flight strikes (`MS-27`).
- Two flights do not meet, and one does not meet what lies.

```ron
// items/bow.ron
(
    durability: (max: 380),
    drawn: (least_s: 0.2, full_s: 1, gives: ["mossholm_survival:aiming"]),
    throws: (takes: "#mossholm_survival:arrows", speed: 50, spread: 1),
)
// items/arrow.ron, and what it is in the air
(projectile: "mossholm_survival:arrow")
// projectiles/arrow.ron
(
    gravity: 100, drag: 1, size: 0.1, lasts_s: 60,
    strikes: (harm: "mossholm_survival:blow", amount: 6, push: 0.3),
    on_block: stays, on_body: gone,
)
```

- **What flies is not an entity.** The server moves it with a pure function of `game_sim`, in integers, and says how it
  left; the client draws the way with the same function, as it does for stacks that lie (ADR 0091). Then one
  message: what it met, where. So projectiles need not wait for creatures.
- `throws` without `takes` throws the item itself. **What can be picked up again is the real stack**, moved or split to
  the world in the shot's commit (INV-23): a spear is never copied nor lost by a crash. A projectile that is `gone` at
  its end is destroyed at the shot.
- `on_block`: `stays`, `falls`, `gone`, `bounces(percent, times)`, or `goes_through` a tag of blocks. `on_body`: `gone`,
  `falls`, `goes_through(most)`. Both may start particles, sounds, give a status, act as a block's rule does within a
  radius (ADR 0058's `harm`, `give`), or place a block.
- `drawn`: the use is held, as for `consumed`, with the same message. Let go before `least_s`, nothing. From there to
  `full_s`, the power goes from 0 to 100 percent and scales speed and harm. Its statuses last as long as it is held.
- **`drawn` without `throws`** is also useful: with a status that `resists`, a shield; alone, a spell, whose release a
  script hears with its power (`items.on_released`), and may refuse before (`items.on_drawing`, `items.on_releasing`).
- Looks by power in `assets/items/`: `drawn: [(from: 40, picture: ...)]`; a `draw` entry in the character's clips.

| Case | What happens |
|---|---|
| Nothing to throw | does not draw; a script hears nothing |
| Several kinds of ammunition | the first in the order of the slots, the hand's neighbours first |
| Slot changed, death, a screen opened, struck by a harm that says so | let go for nothing, nothing taken |
| Held for ever | full, and stays so |
| The client says it let go late or early | the server's own times; the tolerance mining has |
| Shot against a wall, from within a block | starts at the eye, never past the first block |
| Chunk not loaded on its way | waits at the edge if it is a real stack, else gone |
| Its thrower | not struck for the first 200 ms |
| Its thrower left or died | goes on; the harm says its name if still known |
| Fast enough to pass a body in one tick | the whole way of the tick is looked at, not its end |
| In a fluid | the fluid's own drag and current |
| The block it stays in goes | falls, as a stack that lies |
| Too many in the air (`projectiles_per_player` 32, `projectiles_moved_per_tick` 1024) | a throw is refused, nothing taken |
| Seen by who comes near later | told with the chunk, as stacks that lie |
| The two sides differ | the server's message of the end wins; the client moves it there |
| Areas, safe places | a projectile changes no block there and harms nobody |

## C8: improvements

**Written 2027-01-01, ADR 0107** (protocol 83, content hash 44, script API 0.33.0; `content/examples_hands`). As written, it says this, which the
plan left open or had otherwise:

- The files are in `rules/improvements/`. What is never beside another names it, or both name one `group`: a tag of improvements would be a
  second kind of tag for one use.
- **`mine`, `reach` and `recover` are left out.** They are fields of a status (rule 2), which both sides already count for every player seen: an
  improvement `gives` a status, once more for each level. What a struck player is given is `gives_struck`, a change of its own.
- `amount_given` counts only for the entries of `drops` that say `improved: true`, never for the block's own item: placed and broken again, it
  would come out of nothing. The ores of the game say it.
- What `throws_more` sends beside the first is made of nothing and gone where it ends, whatever it flies as: no stack is copied.
- A level is never lowered by improving: a lower one asked is refused, and 0 takes the improvement away.
- A recipe that would be refused gives way to another that the same things fit, in a grid and in a block that works alone. Where there is none,
  the grid shows what it would make under a veil (`refused_color` of the look of a slot), and the tooltip says why; the block waits. The book says
  what a recipe improves.
- Wherever it is seen, an improved stack has the picture `improved`, and on a body what `worn_improved` says (protocol 84): one raw byte says that it is improved,
  nothing says by what. What is improved by an improvement that no pack has looks as any other.
- What a creature gives to who shears, milks or kills it is as much more as the tool says, for the entries of its table that say `improved: true`; what it
  lays or leaves by itself, and what another creature kills, is not. A creature holds nothing, so its blows know no improvement.

```ron
// rules/improvements/sharpness.ron
(
    on: ["#mossholm_survival:swords"],
    levels: 5,
    group: "mossholm_survival:edge",
    changes: [strike(first: 1, each: 0.5), gives("mossholm_survival:quick_hands")],
)
```

- `changes`, a closed list, each with a value for the first level and one for each more: `strike`, `wear` (percent of uses spared),
  `amount_given` (drops), `throws_more`, `gives` (a status while held or worn) and `gives_struck` (one to who is struck). What the list cannot
  say, a script does: it reads the level.
- **On the stack**: names and levels, at most 16, in the compartment of the engine's own pack. Splitting, merging
  and saving are those of data, with no migration.
- **Sent to its client** with the label of its data, for the hover box and for what a grid makes. To the others, only that there is some,
  for a look (`improved` in `assets/items/`).
- **How it is had is not the engine's**: a recipe `improves` its ingredient (L3), a script does
  (`items.improve(player, slot, name, level)`), `/improve` for admins. A table with books, levels and chances is a screen
  and a script of a mod. The survival pack's own is decided then.

| Case | What happens |
|---|---|
| On an item that is not in `on`, or excluded by another | refused; an admin's command too |
| Level over `levels` | refused |
| The pack lowers `levels` | the stack keeps its number, the highest allowed counts |
| The improvement is of no pack any more | kept on the stack, does nothing, listed as unknown |
| `wear` that would spare every use | at most 95 percent |
| Two of the same | one alone is kept; a recipe or a script that names no level adds one |
| Broken | none of its improvements act |
| In a pile | an improved stack merges only with one improved alike |

## What the client is told

| | Hashed and sent | The server's alone |
|---|---|---|
| `durability` | `max` | `costs`, `at_end`; `mends` until recipes are sent (L3) |
| `tool`, `places` | all | |
| `lies` | `motion` | the rest |
| `holds` | `screen`, `supplies`, and how many of each kind to its player | the rest |
| `cooldown` | all | |
| `worked` | all: it is predicted | `gives` |
| `pours` | the fluid, what it washes away, the two items | the sounds |
| `held`, `worn` | the slot; the slots' files | what they give: it comes as statuses |
| `strikes` | `every_s`, `reach` | the rest |
| `drawn`, `projectiles` | what the way and the clip need | what it does at its end |
| `improvements` | name, `levels`, `on`, `excludes` | `changes`: what they do to a body comes as statuses |

## Hostile clients

Each of the new messages (`Scoop`, `Pour`, `Strike`, a use held or let go, slot actions on worn slots and in bags)
goes through the `server-authority-review` list when designed. For all: bounded at decode; the item, the target and the power are never
in them; at most one waiting for each player and kind; refusals counted, not logged one by one; a player who is dead,
leaving or being placed does nothing (INV-27).

## Decision records to write

| Step | Record |
|---|---|
| C1, C2 | an amendment of ADR 0023: costs, the three ends, `mends`, cooldown, several classes, rules of `places` |
| C2 | an amendment of ADR 0091: the motion of a stack is its item's, so sent and hashed |
| C3 | an amendment of ADR 0041: a press that depends on what is in hand; of ADR 0047: fluids carried |
| C4 | a new one: slots of what is worn belong to packs; an amendment of ADR 0086: `hands`, `max`, `allows` |
| C5 | an amendment of ADR 0088: who is told what a holder has |
| C6 | a new one: who is struck is found by the server, rewound within a bound |
| C7 | a new one: what flies is a function both sides know |
| C8 | a new one: improvements are files, carried by the stack |

## Tests

Before the code, one for each row of the tables above. Beyond them:

- conservation (INV-23) over random sequences of uses, mends, pours, wearing, throws and deaths, and the process
  killed between any two commits;
- the use button: every pair of sections, on a block and on none, client and server choosing the same;
- a cooldown, a power and a strike under delay and loss, without a lasting difference;
- the way of a projectile, and of a stack that lies with any `motion`, equal on both sides over random land, and the
  stack at rest in the end;
- every item file of today read as the same item, with the same content but for the hash's version;
- 1,000 players who hold and wear ten items each and do nothing: no work in the tick, counted and not timed.

## Decided here, for the owner to change

1. Broken by default, not destroyed: the choice of 2026-12-08. `becomes` for who wants another item.
2. Players do not harm one another unless the world says so.
3. A bucket is two items, one empty and one full, as in Minecraft; not one item with an amount.
4. A bonus of an item is a status, so its icon may show on the screen; a look can hide it (`hidden`).
5. No enchanting table by the engine: the survival pack will have its own.
6. What an item costs to use is said in `durability.costs` alone, as the owner proposed, not in each section.
7. Names follow the files that exist: `mine`, `strike`, `guard`, `use` for mining, attack, blocking and secondary
   use; `at_end: becomes(..)` for `on_break`; `on` for `requires`; percent in place of 0.15.

## From the guide of 2026-12-27

`docs/design/gameplay/MOSSHOLM_ITEM_COMPONENTS.md`, revision `51aab77`, keeps C4 to C8 as they are here. Its checks are
tests of the steps: boots taken off during a potion's effect leave the potion's (C4b), a slot switched during a
drawn attack costs the new item nothing (C7), a quiver moved in part and a player who leaves and comes back (C5).
Its two proposals, **written 2027-01-01**, neither built nor tested yet:

- **I1, what an update makes overflow** (`opening/check/stacks.rs`, read by `WorldProbe::largest_stacks` and
  `stacks_past`): `cargo xtask world-check` says, for each inventory, bag and chest, how many more slots the stacks need
  under the incoming packs, and writes nothing. Stacks alike in wear and in data are counted together, as they would be
  joined; the others each by themselves. Whether those slots are free is not said, nor is what lies on the ground
  counted, which needs none. A player is named by their number.
- **I2, why two stacks stay apart** (`HeldStack::apart_from`, which `stacks_with` asks; `commands/apart.rs`): `/apart`
  compares what is in hand with another slot, or with the first stack of the same item that stays apart, and says which
  it is of another item, what is inside, wear, data or a full stack, the first that holds. Never which data, nor whose.
  Everyone may ask, of their own stacks.

## Not in it

A second hand and what goes in it, items with two uses at a time, sets of armour that give more together (a script
reads `items.worn`), names given to a stack, weight, qualities drawn at random, combos of strikes, creatures.
