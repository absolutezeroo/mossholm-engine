# What packs and scripts can do with the game

Mossholm is an engine for others: whatever a player meets should be a file that a pack can write, and an event or a
command that a script can use. A feature made without that thought compiles and passes its tests, and is closed to
mods. This page is where the thought is written: one section for each subject of the game, the same questions for each.

`cargo xtask modding-surface` refuses the page when something has no place in it (also a test, so the CI does): a kind
of file (`docs/pack-reference/`), a module of the script API (`docs/script-api/`), an answer left empty, a name scripts
do not have, an example that is not there, a hole the roadmap does not carry. It cannot tell a good answer from a bad
one: that is for whoever reads the change.

## Before a feature

Answer these before the first line of code, in the plan, the ADR or the message of the commit. Each answer is **yes**
and what, **no** and why, or **later** and the line of the roadmap that holds it. "No" is a good answer when it has a
reason; an answer that nobody gave is the defect.

| Answer | The question |
|---|---|
| **Data** | Which values, and which behaviours, does a pack say in its `.ron` files? What is left in the code, and why? A bound that protects the server stays in the code or in `server.ron`; how far, how long, how much and how often a player notices are the pack's. |
| **Other packs** | Can a second pack add to it, replace it, take it away, and aim at it by a tag and not by names? Files are of their pack: without a `replaces`, an `extends` or a `disable`, the answer is no. |
| **Scripts** | What can Luau read? What does it hear once it is done? Is it asked before, and may it refuse? What may it ask for? Can a mod keep data on it? |
| **Shown** | Do its looks, sounds, particles, screens and words come from packs, the words by keys of the language files? |
| **Kept** | What happens to a saved world when the pack is gone, or when the thing is renamed? |
| **Server** | Which settings of `server.ron` bound its cost? Which modes, roles and commands go with it? |
| **Example** | Which pack of `content/examples*` shows it, played by a test? The game pack is no example: it shows what the engine can do, not what a second pack can. |

Three things stay as they are. A script never runs on the client nor in what the client predicts (INV-17): there, a
script gives a status or a state that the files describe. A script is never called each tick, nor for each block or
creature there is (INV-30): the files say the rule, the script hears what came of it. And an extension point needs a
use somebody can name: a hook for nobody costs its upkeep for ever.

When the feature is written: bring its section below up to date in the same commit, and give each hole a name (`MS-..`)
with a line in `docs/ROADMAP.md`, "What packs and scripts cannot do yet". A hole that is filled leaves this page, and its
line in the roadmap says "Done".

## The subjects

What is written here was read in the two references and in the code on 2026-12-30.

### Blocks and what they do

- **Files**: `blocks`, `block-tags`, `families`, `block-looks`, `textures`, `structures`
- **Data**: shape, components, mining, drops, states, and what a block answers to events (`responds`, `signal`, `works`).
  In the code: how each mechanism is worked out.
- **Other packs**: join a tag from their own block; nothing changes a block of another pack.
- **Scripts**: `blocks`, `fluids`, `networks`, `areas`; asked before with `blocks.on_breaking`, `blocks.on_placing` and
  `blocks.on_using`, a block of their own by the script its file names, data with `blocks.set_data`, up to 4096 cells read
  at once with `blocks.get_box`.
- **Shown**: models, textures and sound sets of packs. A part of a model may be drawn by what is around (`linked`): where a wire goes,
  or from which sides blocks of any pack carry into one that `carries` (a belt that bends). A look alone: a body in a bend is
  carried the way its block says, and no script reads it.
- **Kept**: a block without its pack stays, named, until its removal is accepted (ADR 0037); `aliases` follow a rename.
- **Server**: a budget a tick for each mechanism (`block_updates_per_tick`, `responses_per_tick`...); the roles say who builds.
- **Example**: `content/examples/blocks`, `content/examples/assets/blocks/rollers.ron`, `content/examples/scripts/cables.luau`, `content/examples/tests/cables.ron`
- **Holes**: `MS-07`, a block of another pack cannot be changed; `MS-41`, all packs together have 2,048 pictures of blocks.

### Items

- **Files**: `items`, `item-changes`, `item-tags`, `item-looks`, `every-item`
- **Data**: stack, wear, tools of one class or several, what it asks to place its block (how many, how far, on what), what consuming
  does, cooldown, what it does held, fuel, blows, how it is drawn and what it throws. In the code: the arm plays the clip of the first class that has one; how fast a
  stack sinks (1.9 blocks a second), a look alone. An item that asks something to place its block is placed from the hand as it is when
  the server reads the placement: one who changes slot at once may be refused, as with what works a block.
- **Other packs**: join a tag from their own item; change an item of a pack they depend on, the one a block makes too
  (`item_changes/`: any field of any section, an entry of a list by its name, and `without` for what goes). Two that say one thing
  of an item otherwise are refused, unless one depends on the other. Each item is named: a tag names none there, since what an item
  says, once changed, is what puts it in its tags. An item is not taken away whole: recipes, saves and other packs name it.
- **Scripts**: `items`, `transactions`; heard with `items.on_used`, `items.on_consumed`, `items.on_released` (with its power) and `items.on_crafted`, data with `items.set_data`.
  They mend with `items.mend` and `containers.mend`. What an item's file says is read with
  `items.kind`, `items.goes_on` and `items.shoots`.
- **Shown**: models, tooltips and sounds of packs, a picture for each part of its power as it is drawn (`drawn` of its look); a slot shows the item's picture, else its model or its block turned as `icon` says; a script writes on a tooltip with `items.set_label`.
- **Kept**: a stack without its pack stays, drawn as the unknown item. One whose item or improvement was renamed follows it
  (`former_names` of `pack.ron`; the item of a block by that block's `aliases`).
  Two stacks are one if of one item, as worn, with the same data and nothing inside: a mod that keeps a number of its own on each
  keeps them apart. No script is asked. `/apart` says which of these it is, never whose data nor which.
- **Server**: `inventory_slots`, `stack_data_bytes`, `slot_action_burst`; `/give` is a cheat. A `max` lowered by an update cuts nothing:
  `cargo xtask world-check` says who would need more slots. `cargo xtask qa content <pack>` plays what the files of a pack's items
  promise, and those of the packs it needs that it changes, and lists what nobody checked. What a third pack makes of them is seen by asking for
  that one.
- **Example**: `content/examples/items`, `content/examples/scripts/ledger.luau`, `content/examples_hands`,
  `content/examples_hands/item_changes/hardier_wood.ron`, the former names of `content/examples_hands/pack.ron`
- **Holes**: `MS-36`

### What flies

- **Files**: `projectiles`
- **Data**: the weight, drag and size, how long it flies, which blocks let it through, what it takes and gives where it ends and around, whether
  it is gone, falls, stays or is thrown back; of the item, how fast it leaves, how far astray, how long it is drawn. In the code: the first 200 ms, in
  which a player is not struck by their own; what is told of each, its two ends; 200 ms between two starts of a player, since everyone who sees
  them is told of each; one block a second at the least, so that one hardly drawn leaves its player; speed and harm go evenly with the power.
- **Creatures** throw too (`throws` of a strike of their file, or of a change of one): which projectile, how fast, how far astray, how many at once and how far apart. In the code: from its
  eyes, at where who it is after is, high enough to get there; never at who it has not in sight; no stack flies, so none lies there after, whatever the projectile says.
- **Other packs**: bring an item with a tag that others take (`#mossholm_survival:arrows`), which flies as its own file says; nothing
  changes a projectile of another pack.
- **Scripts**: `projectiles`: what a flight met, heard after (`projectiles.on_met`), and one launched (`projectiles.launch`), somebody's blow or nobody's,
  from eyes or from a cell. None steers one, nor reads which are in the air: its way is known at the start, and both sides compute it.
  Asked before with `items.on_drawing`, `items.on_releasing` (what would leave, and from which slot) and `projectiles.on_striking`, where
  `projectiles.refuse` has it go through whom it comes to; `creatures.on_harming` is asked of a flight that is a player's as of a blow. `projectiles.on_met` says
  which stack lies where it ended, which `ground.data` reads. None is asked about a block that is met, nor about those around where it ends: what harms
  them there is the file's, and areas spare who is in them.
- **Shown**: the item, its head ahead or turning over, how large, what is heard as it leaves (`flies` of `lying.ron` and of `ground` in an item's look); particles and a
  sound where it ends; the clip of who draws (`draw` in `assets/animations/`).
- **Kept**: a stack in the air is saved where it was thrown from until it lands. What stuck falls once its chunk is read again.
- **Server**: `projectiles_per_player`, `projectiles_moved_per_tick`; areas and places where nothing harms spare who is in them.
- **Example**: `content/examples_hands/items/javelin.ron`, `content/examples_hands/items/bouncer.ron`, `content/examples_hands/items/buckler.ron`,
  `content/examples_hands/scripts/snare.luau`, `content/examples_hands/tests/snare.ron`, `content/examples_hands/scripts/truce.luau`,
  `content/examples_hands/tests/truce.ron`, `content/examples_worn/items/quiver.ron`
- **Holes**: `MS-07`, `MS-32`

### What improves a stack

- **Files**: `improvements`
- **Data**: the items it is on, its levels, what it is never beside (`excludes`, `group`), and what it changes: blows, wear, drops, how many are
  thrown, statuses to who holds or wears it and to who is struck. Mining, reach and the pace of blows are the status's. In the code: 16 on one stack, 95
  percent of the uses spared, ten times more of what a block or a creature gives and 8 more thrown, for all a stack carries together; 45 degrees between two thrown;
  a level never goes down by improving; the uses that consuming or a recipe takes are not spared.
- **Other packs**: put their own on the items of another, by name or by tag; join a `group`; have a recipe improve any item (`improves`), or
  one that takes the same things and is made once that can be no more. Nothing
  changes an improvement of another pack, and what the `drops` of a block or the table of a creature do not say is `improved` comes out no more.
- **Scripts**: read with `items.improvements` and `containers.improvements`, asked with `items.improve` and `containers.improve`, made with what the
  same handler takes for it, or not at all. A craft that improves is read with `recipes.get` (what improves it, to which level), asked before with
  `items.on_crafting` and heard with `items.on_crafted`; what a script or the command improves is heard with
  `items.on_improved`, and what they mend with `items.on_mended`. No other script is asked before those: a mod answers for what it does to a stack. What the list of changes cannot say, a
  script does as it hears of a blow or of a use, by the level it reads. Those there are, of every pack, are read with `improvements.all`,
  `improvements.fitting`, `improvements.levels` and `improvements.excludes`.
- **Shown**: its name is `<pack>.improvement.<name>` of the language files; its line on a tooltip is where `tip_facts` says (`Improvements`); the picture
  `improved` of an item's look, in slots, in hands, on the ground and in the air, and `worn_improved` on the body of who wears it. The others are told
  that it is improved, never by what. In a grid whose recipe can improve the thing no more, what it would make is veiled (`refused_color` of the
  look of a slot) and its tooltip says why, in the engine's words (`mossholm.recipes.not_improved.*`). A block that works alone says nothing on its
  screen of what it waits for.
- **Kept**: by name, among the stack's data: one whose pack is gone stays, does nothing and is told as such; one whose `levels` were lowered
  counts as the highest there is. A renamed one is followed (`former_names`).
- **Server**: `stack_data_bytes` bounds what scripts and `/improve` put there, not what a recipe does (16 names at most); `/improve` is a cheat.
- **Example**: `content/examples_hands/rules/improvements/honed.ron`, `content/examples_hands/crafting/recipes/honed_sword.ron`,
  `content/examples_hands/scripts/lasting.luau`, `content/examples_hands/tests/lasting.ron`,
  `content/examples_hands/scripts/fortune.luau`, `content/examples_hands/tests/fortune.ron`,
  `content/examples_worn/rules/improvements/plated.ron`, `content/examples_worn/assets/items/gloves.ron`
- **Holes**: `MS-07`

### What is worn

- **Files**: `worn-slots`, `worn-slot-looks`
- **Data**: the slots, how many of each, what an item does while it is worn.
- **Other packs**: add slots; what a slot shows while empty is said again by a later pack.
- **Scripts**: `items.on_wearing` and `items.on_taking_off` are asked before, `items.on_worn` and `items.on_taken_off` heard after,
  `items.worn` read.
- **Shown**: parts and layers of the wardrobes, pictures of the slots.
- **Kept**: the stack of a slot that is gone goes back to the inventory, or waits there.
- **Server**: nothing of its own: the slots are bounded by the files.
- **Example**: `content/examples_worn`, `content/examples/player/worn_slots/finger.ron`
- **Holes**: none known

### Containers, and stacks lying in the world

- **Files**: `lying`
- **Data**: the `container` component, `holds` and `lies` of an item: whether a worn one supplies what is thrown (`supplies`), how long it stays, what it survives, whether blocks gather it (`gathered`), how long after a throw
  and from how far it is picked up, how it falls, floats, bounces and slides, and how near two alike join. In the code: how many go or
  are read again in a tick.
- **Other packs**: say again how stacks lie, item by item or for all.
- **Scripts**: `containers`, `ground`; asked before with `containers.on_putting` and `containers.on_taking`, and with
  `ground.on_throwing` and `ground.on_picking_up`, where `ground.refuse` leaves the stack where it is; heard after with
  `ground.on_thrown` and `ground.on_picked_up`, whose event says where the stack came from when that is sure;
  `blocks.on_item_rested` for a block of their own. A mode says who may throw and pick up. Not theirs: how soon a stack
  refused is asked about again (2 s), and how many are in a tick (64). No script is asked about the blocks that gather
  stacks, by decision: they do it with nobody near, for as long as something lies there. They are told which to leave, all those
  of an item (in its file, see the data) or one (`ground.set_gathered`). Once in a container a stack is anybody's:
  `containers.on_taking` cannot read what is kept on the one it is about. Nor is anybody asked of what a death leaves.
- **Shown**: the turn, the height and the sounds of what lies, by packs.
- **Kept**: stacks belong to the cell or the chunk, not to the pack. The `source` of one is not saved; that no block gathers it is.
- **Server**: `lying_per_chunk`, `lying_lifetime_s`, `death_drop_lifetime_s`, `moves_per_tick`; a mode says who `picks_up` and `throws`.
- **Example**: `content/examples/blocks/strongbox.ron`, `content/examples/items/coin.ron`, `content/examples/items/charm.ron`, `content/examples_hands/items/stake.ron`, `content/examples/scripts/gatherer.luau`, `content/examples/tests/gatherer.ron`,
  `content/examples/scripts/keeper.luau`, `content/examples/tests/keeper.ron`, `content/examples/scripts/harvest.luau`,
  `content/examples_creatures/scripts/porter.luau`
- **Holes**: `MS-08`

### Drops and recipes

- **Files**: `loot`, `loot-tags`, `recipes`, `recipe_kinds`
- **Data**: every table, recipe and kind of place, with chances, tools and conditions.
- **Other packs**: add recipes, replace or remove one with `replaces`. Of a table of a pack they depend on, add entries, put one
  in the place of another or take it away by its `name` (`changes`, with `instead` and `without`), replace or empty the whole (`replaces`),
  all in a file of `crafting/loot/`. Tables are named there one by one, or by a group, `"#pack:name"`
  (`tags/loot/`), which reaches every table in it, those of packs that the file knows nothing of too. A table joins a group from its own
  file or by one that changes it. Two that say one thing of a table otherwise, or both add a `last`, are refused, unless one
  depends on the other. An entry without a `name`, and one choice of a `one_of`, are only changed with all that is around them. The `drops` of a block are its own file's: no other pack
  changes them (`MS-07`), but for the table they may name, or by a script.
- **Scripts**: `recipes`; `loot` lists the tables and those of a group, tells what one says as packs changed it, and draws from
  one, for what no block nor creature gives: the script gives what is drawn itself. Recipes are made by `items.craft` and
  `containers.craft`; asked before a player makes one with `items.on_crafting`, where `items.refuse` keeps it from being made, and heard with `items.on_crafted` once it is.
  What a block gives is changed with `items.on_block_gives`, what a creature leaves with `items.on_creature_gives`, both by
  `items.give_more`, which may add data and a tooltip, and `items.give_less`. No script changes a
  table, nor reads what the file of a block says it gives or what an entry asks, only that it asks something.
- **Shown**: the screen of a kind of place is the pack's.
- **Kept**: a recipe is read again at each start; what was made of one that is gone stays. No world keeps the name of a recipe, a
  table or a group, so `former_names` has none: after a rename, a file of another pack that names the old one is refused at the
  start, with its line, and a script gets nothing for it.
- **Server**: `works_changes_per_tick`; `cargo xtask loot` explains a draw with its exact odds, and with
  `--against` tells what two versions give otherwise. `cargo xtask content-report` tells recipes that give back
  more than they take, what no file gives, and, `--against` an older report, what an update leaves nobody able to have.
- **Example**: `content/examples_creatures/crafting`, `content/examples/scripts/gatherer.luau`, `content/examples/scripts/plenty.luau`,
  `content/examples/tests/plenty.ron`, `content/examples/scripts/trophy.luau`, `content/examples/tests/trophy.ron`,
  `content/examples/scripts/keeper.luau`, `content/examples/tests/keeper.ron`, `content/examples/scripts/treasure.luau`,
  `content/examples/tests/treasure.ron`
- **Holes**: `MS-07`, `MS-22`

### The player's body and character

- **Files**: `bodies`, `body-changes`, `characters`, `wardrobes`, `animations`, `emotes`, `hand`
- **Data**: size, every movement, reach, postures, how far creatures hear it, a bare hand's blow, clips, parts, layers, emotes.
- **Other packs**: a body `based_on` another, some fields of one there is, the one players have too (`body_changes/`), clips and
  wardrobes for a character they depend on. Two that say one field of a body otherwise are refused, unless one depends on the other.
  Which body players have stays the game's to say, and a change names each body: they are few, and in no group. A field is not
  taken away, only said otherwise: a value that does the same can be written.
- **Scripts**: `players`, `emotes`. Movement is predicted, so a script changes it by a status, never by a value.
- **Shown**: all of it is packs' models, skins and clips.
- **Kept**: a look is resolved to the nearest one there is.
- **Server**: `allow_flight`, `max_fly_speed`, `emote_cooldown_ticks`, `script_experimental` for `emotes`.
- **Example**: `content/examples_worn/player/wardrobes`, `content/examples_creatures/body_changes`
- **Holes**: none known

### Gauges, harms and statuses

- **Files**: `gauges`, `gauge-changes`, `harms`, `statuses`, `status-changes`, `harm-looks`, `status-looks`; its displays are with the screens
- **Data**: bounds, what moves a gauge, its ends, the statuses it gives and what ends each (`until`, which the content report
  asks for where one goes on and off by itself), kinds of harm, how often a block or a fluid harms, what a status changes of the
  body and the hands.
- **Other packs**: add their own; change a gauge of a pack they depend on (`rules/gauge_changes/`: a bound, where it starts, its
  end, a status it gives, and what moves it, by the `name` of the change; a change without a name only goes with all the others).
  Two that say one thing of a gauge otherwise are refused, unless one depends on the other. A gauge is named alone: they are few,
  and in no group. It is not taken away whole, since harms, statuses, items and saved players name it: `without: ["changes", "gives"]`
  and `shown_to: nobody` leave one that neither moves nor shows. Change a status the same way (`rules/status_changes/`: any field,
  what it does to a gauge by the gauge's name, `without` for what goes). Replace the looks of harms and statuses, not yet the
  rules of a harm.
- **Scripts**: `gauges`, `statuses`, `harms`. Nobody is asked before a harm, by decision: a shield is a status that resists it, a safe
  place is an area (`areas.protect`), so that the rule holds when the script fails.
- **Shown**: icons, colours, particles, sounds and the displays over the game, by packs. What a death says: the words of its
  harm, and what led to it, in the look `death` (its list `harms`, left out if a pack wants), each harm by the text `pack.harm.name`.
- **Kept**: a value without its gauge stays saved, unused; one whose gauge or status was renamed follows it (`former_names`).
- **Server**: `creatures_strike_players`, `strike_rewind_ms`, `death_lines_s`; a mode says who is `harmed` and `drained`; `/gauge`, `/harm` and `/status` are
  cheats.
- **Example**: `content/examples/rules/statuses`, `content/examples_worn/rules/statuses`,
  `content/examples_creatures/rules/gauge_changes`, `content/examples_hands/rules/status_changes`
- **Holes**: `MS-07`, `MS-11`, `MS-18`

### Modes

- **Files**: `modes`, `mode-changes`, `catalogue`
- **Data**: each rule of a mode, its inventory and its screen, the tabs of the catalogue.
- **Other packs**: add modes, and items to a tab with `adds_to`; change the rules of a mode of a pack they depend on
  (`rules/mode_changes/`), but for `proposes_cheats`: the form that makes a world reads it before any pack is chosen.
- **Scripts**: `modes`; `modes.rule` rather than a name, since other packs bring their own.
- **Shown**: names by keys, the screen by the pack.
- **Kept**: a player whose mode is gone is in the world's; the name stays saved. A mode and a set of slots that were renamed are
  followed (`former_names`), for the world too.
- **Server**: the world's mode is chosen at its creation; `/mode` asks for a right.
- **Example**: `content/examples_hands/rules/mode_changes`; no example has a mode of its own
- **Holes**: `MS-11`

### How dangerous a world is

- **Files**: `dangers`
- **Data**: how often comes over time what a file of `world/spawns/` says is `dangerous`, what the blows of creatures take from players, which danger is the first, and their order.
- **Other packs**: add dangers; make a spawn dangerous, or no more, by a file that `replaces` it. None changes another pack's danger.
- **Scripts**: none reads it, hears that it changed or sets it (`MS-31`).
- **Shown**: nothing; its name is the file's.
- **Kept**: the world keeps the name; one that no pack has is as none chosen, until its pack is back. A renamed one is followed
  (`former_names`).
- **Server**: `/danger` asks for a right and is no cheat; `creatures_strike_players` spares everybody whatever the danger. Not chosen at the creation of a world yet (`MS-31`).
- **Example**: none yet: it comes with the first creature of an example that hunts players
- **Holes**: `MS-31`

### Creatures

- **Files**: `creatures`, `creature-changes`, `creature-tags`, `creature-looks`, `creature-look-changes`, `spawns`
- **Data**: body, gauges, deeds, calls, blows, what it throws in place of one (`throws` of `strikes`, see "What flies"), what it does back to who strikes it from near (`back` of `struck`), the statuses it has for as long as something is so (`statuses`: burning by day, stronger by night), whether who it knows stands in the light (`lit` of `knows`), which blocks it breaks and opens (`breaks`, which fells nothing of what stood on them, `opens`), whom it has come around it, how many and from how far (`brings`), ages, what it takes, what it gives while it lives (a table, for what a player uses on it or by a deed), what is left in
  hand, what it becomes, with whom it has young, when, how many and among how many (`breeds`), what differs from one to another, is handed on and strays (`traits`), what it eats of what lies on the ground, from how far and how it goes there (the step `eat_item`), how much of each harm does nothing to it (`resists`: falls, blocks, fluids and blows harm it by the same files as a player), what may be seen of it (`shows`, and `shown` of its look), where it comes from, how many live in a region and how they come back (`population`); what it senses, how long it remembers,
  and what sneaking, sleep, a wall and the dark take from it. How far a step, a run and work are heard is the body's (`noise`,
  a player's too), the light of the night the sky's (`daylight`). In the code: how work in one place is heard less and less, and
  bounds of the server's cost (eight known, no noise past 72 blocks, those that others `brings` counted within 36 blocks, eight that bring some a tick, a mate looked for within 24 blocks), what "beside" is (3 blocks from a mate, half a block before what is eaten), and that an empty region is filled when half of them live in one beside, or do again from three regions farther at most.
- **Other packs**: make their own `based_on` another, change one there is, or those of a group (`creature_changes/`), replace
  where one comes from or take it away (`replaces` of `world/spawns/`), join a tag, change a look an entry at a time (`assets/creature_changes/`: the clip of a new act or of a new fidget, from the
  look's model or from one of their own with the same bones, the sound of a new call, a coat...) or replace it whole. Two that say one thing of
  a creature or of its look otherwise are refused, unless one depends on the other. A change of looks names each creature, no group: who is in one is said by the files of
  creatures, which the client does not read. Nor can it change an entry whose clip is in another pack's `.glb` without a copy of that file.
- **Scripts**: `creatures`; asked before with `creatures.on_using` and `creatures.on_harming` (a player's blow alone: what a fall, a block, a fluid or a status does is heard with `creatures.on_harmed`, and spared by what its file resists or by a place where nothing harms), a deed with `creatures.request_deed`, data with
  `creatures.set_data`; what one leaves as it dies is changed with `items.on_creature_gives`. What one gives alive is
  not told, nor changed by a script (`MS-21`); that it became another is, with `creatures.on_came`, and that it was born, but not of whom, and no script refuses a birth, nor reads or sets a trait (`MS-23`). That one eats what lies is heard of its deed,
  and not refused before (`MS-24`). How many live in a region is not told (`MS-26`); one that a script made counts there as any other when it dies, and one that becomes a kind that no file of the world's spawns names is not missed.
- **Shown**: model, clips, sounds, coats and particles, by packs; how far it goes in a turn of its legs (`stride`), and what it does by itself now and then, how often and
  over what (`fidgets` of its look: a clip of its model or of another with the same bones). In the code: the first comes anywhen within its longest wait, those
  that are not `moving` come one at a time, one that is cut short (it sets off, or is told to do something) is gone in a fifth of a second whatever its `fade_ms`,
  each stands from a point of its own of its `idle`, so that a herd never breathes as one, and a larger one goes farther in a step. An act is
  reached by the shortest way from `idle`: in a pack's own model, a joint of an act a half turn from how it stands jumps from side to side, so keep it under 166 degrees. A fidget has no sound nor particle of its own, and no script hears of
  one or asks for it (`MS-38`).
  `plays` takes `jump_start` and `land`, played once, and `fall`, as for players: without them one that goes up a step of the land does so as it stands. Its head goes first in a
  turn, as far and as fast as `head` says (`side`, `rate`); a look without `head` turns in one piece.
- **Kept**: one without its pack sleeps in the save, and comes back with it. One whose kind was renamed is of the kind of today, what it
  has of a renamed gauge of its own stays (`creature_gauges`), and
  a renamed file of `world/spawns/` does not give the land its creatures again (`former_names`).
- **Server**: `creatures_most`, `creatures_moved_per_tick`, `creatures_alive_radius`, `creatures_change_blocks`; no setting turns off what the world does to them; `/creature`, `/creature_region` and `/why`, which ends with the light that they go by there; `cargo xtask creature-lab`.
- **Example**: the game's own boss (`content/mossholm_survival/creatures/elder.ron`: phases by what it has left, others that it brings, its life shown by `content/mossholm_survival/scripts/elder.luau`), `content/examples_creatures` (its changes of creatures: a deed, a trait, what throws, a status by the light, what digs up, what opens doors, what has others come; `content/examples_creatures/assets/creature_changes/curious.ron`: a fidget more for the game's donkeys), `content/examples/scripts/trophy.luau`, `content/examples/tests/trophy.ron`
- **Holes**: `MS-17`, `MS-21`, `MS-22`, `MS-23`, `MS-24`, `MS-25`, `MS-26`, `MS-32`, `MS-33`, `MS-34`, `MS-35`, `MS-38`, `MS-40`

### Small life

- **Files**: `critters`
- **Data**: where it appears, how many, how it goes about.
- **Other packs**: replace one with `replaces`, or take it away with `most: 0`; change its look as a creature's (`assets/creature_changes/`).
- **Scripts**: none, by decision (ADR 0103): it is each client's own, and the server knows nothing of it. One that matters is a
  creature.
- **Shown**: it is nothing but a look.
- **Kept**: nothing is saved.
- **Server**: none: it costs the server nothing.
- **Example**: none: no example has one
- **Holes**: `MS-11`

### Sky, hours and weather

- **Files**: `skies`, `sky-looks`
- **Data**: the length and the parts of the day, the weathers, colours and light by hour, biome and weather; the light that
  creatures go by, hour by hour (`daylight`), which is not what is drawn.
- **Other packs**: add to a sky, or write over its entries, with `extends`.
- **Scripts**: `time`, `weather`
- **Shown**: sun, moon, stars, clouds and fog, by packs.
- **Kept**: the hour is a saved anchor (ADR 0080).
- **Server**: `/time` and `/weather`; `world_clock_runs_when_empty`.
- **Example**: none: no example has a sky or a weather
- **Holes**: `MS-11`

### Sounds and particles

- **Files**: `sounds`, `sound-sets`, `ambiences`, `particles`
- **Data**: recordings, how they are heard, where a sound or an effect comes by itself.
- **Other packs**: each kind has `replaces`.
- **Scripts**: `sounds.play`, `particles.emit`
- **Shown**: it is nothing but a look.
- **Kept**: nothing is saved.
- **Server**: only what is near a player is told to it. `cargo xtask content-report` checks them as the client does, and tells a sound
  without its words and what warns less than what it replaces.
- **Example**: none: the examples use those of the game pack
- **Holes**: `MS-11`

### The land

- **Files**: `worldgen`, `worldgen-fragments`
- **Data**: fields, shape, biomes, surface, caves, courses, veins, what stands on it. A biome and a surface rule say what is under their
  top block, one filler or `layers` (8 of them, 31 blocks in all).
  A biome with a `place` has no climate: it takes over the part of the regions it is `within` where a field is above 0. What water is near
  is a field too (`course(distance)`, `level`, `width`, `mouth`), and `course_relief` is what it makes of the land. The courses say what they
  begin with (`heads`, each with its `where`), the pools that no river feeds (`pools`), the mouths in several arms (`mouths`) and how
  slow rivers wind (`meander`).
  Under it lie countries of rock (`geology`, ADR 0110): their two axes, their fold, their layers, and what a vein's block becomes in each rock.
  Each kind of cave and of pool is where a field says (`where`), a region opens where another does (`also`), and a biome of the caves is
  under some biomes (`within`) or in some `provinces`. A vein has `shells`, and may be `hollow` with what stands on its floor.
  A pack that takes away a province or a biome that the caves name takes away the cave biome too (`caves: disable`), and writes
  over the field that reads the province: the land is refused otherwise, by name.
- **Other packs**: a fragment adds, replaces and disables by name or by salt. A biome says the groups it is in (`tags`), and whatever
  lists biomes on the server takes `"#ns:tag"`: surface rules, veins, scatters, placements, where creatures come from, the `when` of what
  is given. A biome of another pack so gets what was made for its kind. Ambiences, particles and skies name theirs one by one, and a biome of
  the caves has no groups: what lives or is found in caves names each of them (`MS-37`).
  A relief or a noise multiplied by a field that says where costs nothing where that field is 0, if the field is the first factor of
  the `product`. A biome that a field weighs (`biome(name: ..)`: the dunes of the desert, the terraces of the savanna and their neighbours) is taken away with
  that field written over, or the land is refused.
  Places, pools, heads and mouths are added and replaced by their names too; pools, heads and mouths are disabled by them (`courses:
  disable`). A place of the game is named by its rules and its plants, so it is taken away by its field:
  `"mossholm_survival:is_marsh": const(0)`, and its region has the ground back. Of two places that want one column the higher
  `priority` has it, then the first by name; so it is of pools and of mouths: a pack that only wants what the game leaves says `priority: -1`.
  What the courses are found with (the height before `course_relief`, `where` of a head, a pool or a mouth) may not read
  `course(..)`: refused at load, by name.
- **Scripts**: none, by decision: the land is a pure function of the seed, made outside of the tick (ADR 0015). A script changes a
  loaded chunk with `blocks.set`.
- **Shown**: tints of the biomes, by packs.
- **Kept**: a world keeps the settings it was made with; its biomes are in the groups of today for creatures and for what is given.
- **Server**: `generation_threads`, `generation_tasks_per_tick`, `far_view_radius`; `cargo xtask world-report`.
- **Example**: `content/examples_land`: a country of rock with its coal, its halls and its geodes; a region with its relief; its pools, the place around them and a mouth of its own
- **Holes**: `MS-37`, `MS-42`, `MS-43`, `MS-44`

### Realms, the lands beside the main one

- **Files**: `realms`, `realm-plans`
- **Data**: what makes the land (one as the game's own, flat layers, rooms drawn block by block and laid side by side, nothing), how far it goes (`extent`, a wall), the cell one comes in, the
  sky and a fixed hour, the danger, whether players harm one another, what death takes and where the dead come back (`comes_back`). What
  a file does not say is the world's, then and later. And the packs that guard it (`guards`): nobody goes there while a script of one is
  stopped, and each says in its `pack.ron` that it knows of realms (`realms: true`), as any whose scripts are to hear of them. Who is there stays.
  With `kept: false`, the file is of as many realms as its pack's scripts ask for, each by a key of theirs, with who may enter
  it. Such a realm goes `ends_after_s` seconds after the last player left it, and the file must say what becomes then of what
  players brought there and left (`on_end`): `destroy`, `hold(days: n)`, kept for each until they take it, or `way_back(days: n)`, which
  comes back by itself as they have room. Each has what they brought, in proportion when less is left; what nobody brought goes with the realm. One that lends slots says `destroy`: nothing
  there is from outside. `/held` says what waits and
  `/held take` takes it, whatever becomes of the pack.
  A block leads there: its `leads_to` names a realm of any pack, `"main"` or `"back"`, for who is in its cell or on it, after `after_ms`; it is of a state, so that a signal
  or a hand puts it out of use. In the realm it names, it leads back. To a realm made on demand, a block of its own pack alone, `for: player` or `for: everyone`. Players alone go, who walked into it and not who it was laid on, and where one comes in the
  realm: a block leads to no place of it, nor to the block of the same kind that is nearest, and nothing is shown while one waits in it (`MS-45`).
- **What it lends** to whoever is in it, and takes back as they leave: a `mode`, which they may not change there, a set of slots
  (`inventory`), and `statuses`, by which it gives a flight, another weight, another speed. Never a command nor a role.
- **Other packs**: each may add realms, with the blocks, skies and dangers of the packs it depends on, and have creatures come in those
  of another (`realms` of `world/spawns/`; without it, in the main land alone), or change what its land is made of (`realms` of
  `world/worldgen/`, for the worlds where it was never opened). None takes one away: people may be in it. Nor does one change the sky, the
  hour, the danger, the rules, what it lends, the arrival or the guards of a realm of another pack: there is no file of changes for them yet
  (`MS-45`). A server names packs that guard every realm (`realm_guards`), whoever wrote it.
- **Scripts**: a pack that says it knows of realms (as **Data** says) hears of what happens in every realm, is asked before it there, and
  reads and changes it: a place says its realm by a number, left out in the main one, that no other realm ever has. The module `realms` says
  which there are, which are open, their names and who is in one; `time` and `weather` take a realm, last. `players.send` has a player go to one or
  back, `players.teleport` to a place of one, and `players.on_realm_changed` and `players.on_realm_refused` say what became of it, whoever asked. `players.on_going` is asked before a player goes to another realm than
  the main one, and `players.refuse` keeps them where they are; nobody is kept in one, nor asked about for the dead who come back. `realms.open` and `realms.close` make and end
  a realm made on demand, for the scripts of its own pack; `realms.find` and `realms.key` go from a key to its number and back, and `realms.on_opened`, `realms.on_refused`, `realms.on_emptied`
  and `realms.on_ended` tell of each. The module `held` is every pack's: `held.list` says what waits for a player and `held.give` gives it, heard by `held.on_added`, `held.on_taken` and
  `held.on_expired`, so that a pack shows it on a screen of its own. For
  the other packs there is the main realm alone: nothing of another is told to them, read nor changed by them, and a block that names one of their
  scripts is placed in no other, for it would do nothing there. What is made together in one call is in one realm. Of `time` and
  `weather`, the events are of the main realm alone. Nobody builds in a realm before a player is there: its file says what it is made of, and may draw its rooms (what a chest has in it is
  a script's to put there, as the first player comes). Who a block sends is asked about and told of as the others; that a block did is not said (`MS-45`).
- **Shown**: the sky of packs; the loading screen, with the name of the realm in the player's language: the key `<pack>.realm.<name>` of any pack's
  language file. Who asked for a realm that does not take them is told so, in words of the engine's language file.
- **Kept**: a realm keeps the land it was made with and how far it goes, as the world does; without its pack it is kept, and does not open:
  who was there is found where they came from. A renamed file is followed (`former_names`). What `/time`, `/weather`, `/danger` and `/pvp`
  change in a realm is that realm's alone and stays, whatever its file says since, until the word `follow` of the same command undoes it there. What a player held in a realm waits there for them. How a realm made on demand ends is
  kept with it as it was made, so that a file that changes, or goes, takes nothing from anybody.
- **Server**: `realms_open_most`, `realms_opening_at_once`, `realm_memory_mib`, `realm_idle_secs`, `realm_guards`, `realm_passage_cooldown_ms`
  (between two passages of a player that scripts or blocks ask for), `realms_made_per_hour`, `pack_realms_made_per_hour` and `player_realms_made_per_hour`, `realm_may_destroy_items` (without it a realm whose file says
  `destroy` never opens), and `realm_modes_never`, the rules that no realm
  may lend (`fly`, `free_items`...): one that does never opens. What a status does by degrees is not one of them. `/realm <name>` (`mossholm.realm`, a cheat) goes to one, `/realm main` and
  `/realm back` lead out, whatever packs do; `/realms` (`mossholm.realms`) says which are open and why one does not open.
- **Example**: `content/examples_realms`: a quarry with a land of its own, what grows and lives in it, and a flat arena at night, with a wall
  around it, slots of its own and a status; its script, `content/examples_realms/scripts/arena.luau`, which guards it, and that script played,
  `content/examples_realms/tests/arena.ron`. A lock that locks in every realm: `content/examples/scripts/lock.luau`, `content/examples/tests/lock.ron`.
  A land made for each who asks, and ended: `content/examples_realms/world/realms/trial.ron`, its rooms
  `content/examples_realms/world/realm_plans/trial.ron`, its script `content/examples_realms/scripts/trial.luau`, that script played
  `content/examples_realms/tests/trial.ron`. What leads there: `content/examples_realms/blocks/quarry_gate.ron`, `content/examples_realms/blocks/trial_gate.ron`, put out by hand
- **Holes**: `MS-45`

### Screens and menus

- **Files**: `screens`, `screen-looks`, `styles`, `ui-components`, `displays`
- **Data**: slots, values, actions, inputs and lists of a screen; its layout, styles and motion. A screen of values alone may be shown over
  the game, by a display that `shows` it; the picture of an item there is a text value put in `<item:{0}>`, not a value `Item`, which
  no look draws yet, but in the rows of a list. A sentence takes several values, `with`. A look has larger words, contrast and the opacity
  of the displays from the player's options with nothing to write; `contrast` of `theme.ron` says what the game would not make of a theme by itself.
  A screen lays itself out by its window (`responsive`), and one of its elements `gives_way_to` another where there is no room for both.
- **Other packs**: replace a menu, a style, a colour and a component by its whole name. Displays of several packs share the
  room over the game: each says a region and a line (`place`), what it says in less (`short`) and who gives way first; the player has the last word. A display takes the place
  of another pack's with `replaces`.
- **Scripts**: `screens`, `lists`, and `displays` for what is written over the game (a quest, a score). What is shown there is not read back: it
  is what scripts said.
- **Shown**: it is nothing but a look; the words are keys.
- **Kept**: nothing is saved: a mod keeps what its screens show in its storage.
- **Server**: `screen_list_bytes_per_player`, `screen_list_bytes_per_tick`; every choice of a player is judged there.
- **Example**: `content/examples/screens`, `content/examples/scripts/market.luau`, `content/examples/tests/market.ron`,
  `content/examples/assets/ui/hud`, `content/examples/scripts/errand.luau`, `content/examples/tests/errand.ron`
- **Holes**: `MS-11`

### The player's options and keys

- **Files**: `client-settings`, `client-actions`
- **Data**: settings and actions that a pack adds to the options, each action with its keys and its buttons of a controller (`pads`).
- **Other packs**: names are of their pack, and nobody takes another's.
- **Scripts**: none yet: neither a key nor a setting of a pack reaches one.
- **Shown**: on the pages of the options, the words by keys.
- **Kept**: in the player's own `client.ron`, whatever the world.
- **Server**: none yet: it is told nothing of them.
- **Example**: none: no example has a key of its own
- **What F3 shows** is the player's choice, kept in `client.ron`; its page is laid out by the look `options` of a pack, in the words of the language files.
- **Holes**: `MS-09`, `MS-11`, `MS-39` (F3)

### Words

- **Files**: `languages`
- **Data**: every text, by key, with the plurals of the language; in it, words of a role (`<warning>..</>`), the picture (`<item:..>`) and
  the name (`<name:..>`) of an item. The colours of the roles are the theme's, and a pack adds its own.
- **Other packs**: give the texts that a pack leaves out in a language; its own pack has the last word (ADR 0073).
- **Scripts**: `players.tell`, `commands`: what a script writes itself is sent as it is, and has no role nor picture: a player's name could pass
  for a warning. A line it writes on an item, when it is a key, has those of its text.
- **Shown**: it is nothing but words.
- **Kept**: a text that is missing is shown in English, then as its key.
- **Server**: none: the words are the client's.
- **Example**: `content/examples/assets/lang`
- **Holes**: none known

### A pack and its scripts

- **Files**: `pack`
- **Data**: name, version, what it depends on, `former_ids`, `former_names`, `data_version`. Beside what the game reads, its own checks:
  scenarios of its scripts in `tests/` (`cargo xtask mod-test`), and in `tests/lab/` what `cargo xtask qa content` is not to check, and
  which scenario is about what it cannot play.
- **Other packs**: depend on it, read what it publishes, send it messages.
- **Scripts**: `storage`, `timers`, `mods`, `server`
- **Shown**: its name, in the list of packs of a new world.
- **Kept**: its data stays in the save and comes back with it; `storage.on_upgrade` brings old data to the new version.
  What it brings follows a pack whose id changes, not yet what its scripts keep (`MS-36`).
- **Server**: a bound on each thing a script takes (`script_event_steps`, `script_storage_kib`...), on how often it may fail
  before it is stopped (`script_failures`), and on what a pack asks in a tick, past which it waits
  (`script_pack_commands_per_tick`); the list `packs`.
- **Example**: `content/examples/scripts/visits.luau`, `content/examples_bank/scripts/bank.luau`, `content/examples_bank/tests/bank.ron`,
  `content/examples_hands/tests/lab/wand.ron`
- **Holes**: `MS-36`
