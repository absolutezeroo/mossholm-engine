---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0092: Drops and recipes are pack data, and recipes name a kind of place

## Context and problem statement

A broken block gives nothing yet, and nothing can be made of what a player holds
(`docs/specs/items-in-the-world.md`, L2 to L4). Packs must say both, for their own blocks and items and for those
of others, and a mod must be able to make machines of its own out of them. In what form, who works them out, and
when, so that no item appears or is lost on the way?

## Decision drivers

- One line for the ordinary block, and nothing at all for a block that gives itself.
- A new machine is a pack file: the engine names no workbench and no furnace (INV-16).
- A client can neither guess nor retry what is drawn, nor learn what is under a block (INV-02).
- What a block gives is written with its change, or not at all (INV-23, INV-24).

## Considered options

1. **A list in the block's own file, tables shared by name; recipes that name a kind of place.**
2. A loot table for each block in a file of its own, of pools and functions, as Minecraft has.
3. Scripts alone: a mod's code says what each block gives and what each grid makes.

## Decision

Chosen: **a list in the block's file, tables shared by name, recipes that name a kind of place**.

- **Drops**: `drops` in the block's file is `itself` (also what a block without it does), `nothing`,
  `table("ns:x")` or a list. An entry gives an item, a table or the block's own item, so many, so often, when the
  tool, the state, the way the block went and the biome are as it asks. `loot/<name>.ron` is a table that blocks,
  rules and later creatures share.
- **Every way a block goes** gives alike: broken, unsupported, washed away, broken by its fall, crushed
  by a push or by what falls on it; only a placement takes the place of a block without it giving. One that
  time or a rule turns into another gives only if that says so. The edits note what went and how
  (`edit::gone`); the item system draws and makes the stacks, once the frame is journaled, in the same batch.
- **The server alone** knows the tables. It draws with a seed of its own, new at each start, and looks at the
  tool the player really holds.
- **Item tags** (`item_tags/<name>.ron`) are the tags of blocks for items; the item that places a block has
  those of the block.
- **Recipes** (`recipes/<name>.ron`; L3, L4) name in `at` the kinds of place they are made in, `pack:name`. A block or a screen says which
  kinds it is, so a mod adds a machine for recipes that exist, or recipes for a machine that exists. A recipe has a
  shape on a grid, or takes its items in any order; one for a block that works also says its time.
- **The client knows the recipes** (they are hashed and in the registry snapshot, tags resolved into items): it
  shows what its grid makes, and names the recipe by its number. The server matches its own grid again.
- **A grid is slots of the player**, not of the place: `SlotAction::Craft` and `FillGrid` are item operations in
  the tick's one transaction like any other, and what is left in a grid goes back when its screen does. A block opens
  such a screen with the component `opens`, which holds nothing.
- **A block that works** (`works`; L4) makes such recipes by itself out of the slots of its container. What is kept is
  the recipe, how much of it was done, what burns and for how long, and the date on the world's clock at which that was
  so; the next event is one date in a queue. So a block at work costs nothing between two events, and one whose chunk was
  away goes through the events it missed, in order, a bounded number a tick for all blocks together: it ends as one that
  stayed. Its stacks change by the operations of the grids, in the transaction that holds its state. The client is told
  how a value of its screen moves until when, and draws the way.
- **What a slot takes** (`accepts`) is a rule of the screen's file that the server alone knows, asked of every way in.
- Where building is free, no block gives anything. A container's stacks come out all the same (ADR 0088, amended).

> Summary: in the context of what blocks give and what items make, facing packs that must extend one another and an
> engine that names no game thing, we choose lists in the block's file, shared tables and recipes that name a kind
> of place to make a machine a matter of data, accepting that what no list can say waits for a script's hook.

### Consequences

- Positive: a block needs no line to give itself; a table is written once for every tree; a machine is a file.
- Negative: no function on what is given (its wear, its data) and no weights between entries, but by `last` and
  `chance`.
- Negative: a client learns that a slot does not take a stack from the server's refusal only.
- What blocks are to leave and is no stack yet is saved (amended 2026-12-27, below).
- What changes: `docs/GLOSSARY.md`, the crates' `DESIGN.md`, ADR 0088. Nothing of the drops is sent nor hashed; the
  recipes are (protocol 51, content hash 28), but for their time and their chances. Protocol 52 has `ScreenCourse` and `RecipeMade`; the
  world database has the table `block_work`, then `owed`.

### Amendment (2026-12-27): what is owed is saved

A stop of the server while a pile waited (for its chunk's stacks to be read, for the next tick's share, for ids) lost
it, and left the stacks of a container that went without a way out of their cell. Both are now a list by chunk in the
world database (`owed`), written in the transaction of the change of the block and written again, shorter, in the one
that makes the stacks. So a stop loses nothing, gives nothing twice, and what was drawn is never drawn again. Nothing
is written for what is made in its own tick, which is nearly all of it. A chunk that leaves memory keeps what it is
owed until it is back, where it used to forget it. A pile waits as long as it takes. What stays given up is what
comes past 4,096 piles owed at once (1,024 in one chunk), and what no chunk has a place for; the log says it once.

### Confirmation

Tests of each way a block goes, of each condition, of a claimed tool, of a chunk not read or full, and that a
container's stacks come out the very same. Of recipes: every one the packs ship is made by a grid they ship, and by
no other recipe before it; each refusal of a craft takes nothing. Of blocks that work: two alike, one of which is away
for any time, hold the same and are at the same. Called into question if packs keep writing scripts for what a list
nearly says.

## Pros and cons of the options

### A file of pools and functions for each block
- Pro: says anything, and known to those who made packs for Minecraft.
- Con: a file for each block to say that it gives itself; pools and functions are hard to write and to read.

### Scripts alone
- Pro: nothing to design.
- Con: every ordinary block costs a call of a script; no tool can list what gives what, nor a recipe book show it.

## Open points and references

- Settled 2026-12-30: the hook `items.on_block_gives`. Scripts add to the list and take away from it, each in its turn,
  and one that fails changes nothing (`docs/specs/scripting.md`, "What a block gives").
- Settled since: a block's data follows its item without a word in the list (`with_data` is not needed). One item of
  the block itself, among what it gives, takes the data; when it gives none, the data goes with the block
  (`docs/specs/mod-data.md`, "Blocks: every case").
- ADR 0011 and 0040 (packs, tags), ADR 0024 (items and the journal), ADR 0088, ADR 0091.

### Amendment (2026-12-27): an entry may give exactly one of several

`one_of` holds choices that weigh more or less, of which one is drawn. It is a kind of entry, not a property of the
table: a list may give one of several beside what it always gives, in a block's own file too. A choice has no
`chance` nor `last`, which would let nothing come out of it; what its `when` keeps out is not drawn. Nothing changes for lists
that exist, and the client still knows none of it.

### Amendment (2026-12-27): a recipe may mend

An ingredient that `keeps_data` may say `mends: N`: the wear it hands on is less by N in a hundred of its uses, and it is
taken only once it is worn, so that nothing is paid for a tool that has all its uses. An item's own
`durability.mends` (ADR 0023) makes such recipes. Protocol v56, content hash 30: both sides work out the same wear with
the same function, `Ingredient::hands_on`.

### Amendment (2026-12-31): a pack changes the tables of another

On the owner's word, as ADR 0097 has it for creatures and with its rules, but for what is said below. A file of `crafting/loot/`
that `changes` tables of packs its own depends on directly adds its `entries` to them, puts those of `instead` in the place of the
ones of the same `name`, and takes away those that `without` names; one that `replaces` tables gives them its entries in place of
theirs, or none. Such a file is no table itself.

- Two packs that add to one table both hold. Two that say one thing of it otherwise (an entry of one name, or the whole table for
  one of them) are refused, both files named, unless the pack of one depends on the other's, directly or not: it then has the
  last word. The order in which packs load never decides.
- To add and to take a place are two fields, where a file of `creature_changes/` has one, in which a name that is not there is a
  new deed. A deed too many is seen, and one among many; an entry whose name was misspelt, or that the table's pack renamed,
  gives its item twice, for as long as nobody counts. So `entries` refuses a name that a table has, and `instead` one that none has.
- Two packs that both add an entry with a `last` are refused as well: which one is read would hang on how they are named.
- The pack of a table is one that the file's own depends on directly, as for every name of a list and for recipes; ADR 0097 takes
  one that it depends on through another too.
- An entry has a `name` only if its pack gives it one: a number would change with each entry put before it, and what an entry
  gives does not tell two of the same item apart. One without is only taken away with the whole table.
- What is added is read before the table's own entries, as the rules of `takes` of a creature are, or a `last` would hide it. Of
  several files that add, one with a `last` comes after those without.
- A field of this folder, not a folder of changes: `replaces` is there for recipes, and a table is one list, where a creature
  has twenty fields to name.
- Depth, circles and the most items are judged of the tables once changed, by 64 files each at most and to 256 entries. The
  `drops` of a block stay its own file's; what several packs are to add to goes in a table.

### Amendment (2027-01-01): groups of tables, and scripts that read and draw

On the owner's word, as part of finishing what packs cannot do with items.

- `tags/loot/<name>.ron` declares a group, which tables join from their own file (`tags`) or by a file that changes them. `changes`
  and `replaces` take `"#pack:group"`: each table in it, those that come later too.
- A group reaches every table in it, of packs that the file's own knows nothing of too, where ADR 0097 keeps a change of creatures to
  the packs depended on. A deed or a gauge put on a strange creature may break what its author relied on; one more entry of a table
  breaks nothing, and "a tooth now and then of any animal" is meant for animals nobody has heard of. To leave one table out, a
  pack names the others one by one; to be left out, a table does not join.
- What a name that such a stranger's table has already would refuse is added without its name: neither pack could have known. A table
  that the pack does depend on, named or reached by a group, refuses it as before.
- A script reads the tables as they are once changed, and draws from one (`loot.all`, `in_group`, `entries`, `draw`; script API
  0.37.0). A draw makes nothing and tells nobody: what comes out is given by the commands that there are, whole or in a
  transaction, so that no second way makes items. It is the server's own chance, as for a creature that dies; a block's own list,
  which is in no table, is not read.
