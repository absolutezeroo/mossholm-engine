---
status: Accepted (2026-12-25)
date: 2026-12-23
decision-makers: absolutezeroo
consulted: Claude Code (block components plan, step K20)
---

# ADR-0056: Blocks of several cells are one state per part, held together by the support rule

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25".

## Context and problem statement

A door, a bed, a tall plant or a statue fills several cells and is one thing: placed, opened and broken as a whole. Today a block is one cell, so a pack cannot write any of them. The question is what a cell of such a block stores, who keeps the parts together, and what happens to them at a chunk's edge or when something other than a player takes one of them.

## Decision drivers

- Nothing in a pack but data: how many cells, where, and nothing else (the owner's rule of 2026-12-22: a component comes with all its useful parameters).
- Never half a thing left for good, whatever took the other half (an edit, a fluid, a fall, a collapse, a command, a chunk that was not loaded, a changed pack).
- A player's placement, press and break are predicted whole: no half shown for a round trip.
- The server's cost follows activity (INV-30): no sweep, no record per object.
- No new wire message nor chunk format.

## Considered options

1. **One state per part, no owner**: each cell holds the block with a reserved `part` property; the parts' places are per-type data; a part whose neighbour part is missing goes, by the rule that already breaks a block without its support.
2. **A controller and fillers** (Vintage Story's `Multiblock`): one cell holds the block, the others an engine filler that names the offset to it; events are forwarded.
3. **A server-side record per object** (an entity or a block entity listing its cells), the cells being its picture.
4. Change nothing: packs wait for scripts.

## Decision

Chosen option: **1**, because the parts need no record, no filler type and no new format, and because the support rule (ADR 0033, ADR 0034, ADR 0038) already does the hard half: judged on events, bounded by a budget, waiting at chunks that are not loaded, caught up when one loads.

- **The component.** `multi_cell(cells: [(0, 1, 0)])` is a trait: it generates the reserved property `part` (0 for the cell the block is placed in, then one per entry of `cells`, in order). A cell is written in the block's local frame (+X right, +Y up, −Z front), from part 0, and turns with the state (`orientable`, `half`). Two to 16 parts, each within 8 cells of part 0, each touching another by a face; the 64-state cap of a block holds as for any property. `anchors: [0]` lists the parts that may take the aimed cell, in the order they are tried (a block that also fits downwards: `[0, 1]`). `replaces: true` says whether the other parts take the place of `replaceable` blocks as the first does. Shapes, looks, light and any per-state component are written per part with the usual permutations (`when: { "part": 1 }`).
- **Shared data.** The place of each state's part, turned, the anchors and `replaces` are in the registry, its snapshot and its hash: the client predicts with them.
- **One edit, several cells.** A placement writes every part or none (each cell free, supported and clear of players); an interact writes the same change on every part; a break clears every part. `game_sim::Applied` carries the other cells beside the first; the server checks the bounds of modified chunks for all of them, records each as a change of the frame, and answers one ack. The client keeps one prediction over its cells and undoes them together. The refusal still names one cell: the client restores the others from what it remembers, as it does today.
- **Kept together by the support rule.** Each part needs, across each face where the object has another part, exactly that part (same block, same properties, its `part`). `support_of`, `dependents` and the scan at load read that need beside `requires_support`; a part that lost one breaks like a block without its support, and its neighbours after it. Parts touch by faces, so losing any of them takes the whole, in the same tick within the budget, and a chunk that was not loaded is caught up when it loads. A fluid, a fall, a collapse, a command and a changed pack need no code of their own.
- **Supports.** A part whose `requires_support` side is another part of the object is held by it; the others each need theirs (a bed needs a floor under both its cells, a door under its lower one). `supported_parts` gives the need to some parts only (a table on one leg: `[0]`), since `requires_support` is per type.
- **What a loss leaves** (`becomes`): each cell leaves its own. A block of several cells is left by a player's break alone, which takes every part at once, and in the place of one of the same cells, turned alike (`keeps` keeps `part`). A wash and a lost support take one part at a time, a fall ends in one cell and a fluid's reaction makes one: a pack may not name a block of several cells there.
- **Never with** `half_cell`, `corners`, `connected`, `tapered`, `branching`, `collapse`, `falls`, `fluid`, nor an `orientable` finer than a quarter turn: their cell has a shape or a fate of its own. Pushing (K22) takes whole objects or none, decided there.
- **Drawn as one.** Each part has its own look (ADR 0022, amendment of 2026-12-23: `states`, `when: { "part": 1 }`), and the outline goes around every part that stands. A look set beside its place (`offset`) is refused unless a column stands alike (`column: true`, the default), and the parts lie in one column: elsewhere they would come apart.
- **Never generated.** World generation writes each cell alone, so `worldgen.ron` may name no part of such a block, wherever it names a block. Structures (a later step) will write whole ones.

> Summary: in the context of data-only packs, facing things larger than a cell, we choose one block state per part with the parts' places as shared per-type data and the support rule as the only keeper, to achieve whole objects without a record, a filler or a new format, accepting that each part spends block states and that a loss may take one more budgeted check per part.

### Amendment: As built, checked on 2026-12-25

The decision is what the code does. To add, from the components that came after it:

- **Never with** `pushes` (a mover is of one cell, ADR 0057) nor `spreads`, on either side (ADR 0060). It can be pushed, always whole.
- **No other block becomes one**: `turn_into` (ADR 0058), the end of a `timed` and a `spreads` never name a block of several cells, nor turn one into something else. They would write one cell.
- **Time and events are those of its first part**: `timed` keeps one record and changes every part in one tick, once they are all loaded; `responds` hears one event for the whole block.

### Consequences

- Positive: chunks, journal, wire and mesher unchanged; an interrupted server or a chunk that comes back late ends with no half object; everything per state (looks, light, collision, climbing) works per part from the first day.
- Negative: parts multiply states (16 parts and 4 facings reach the cap of 64); `Applied` is no longer one cell; a break at the edge of the loaded world takes the parts known and leaves the others to the load of their chunk.
- A placement may read a cell up to 15 blocks past the editor's reach (parts are at most 8 cells from the first, on either side, and touch each other), and its refusal then says one thing about it: that the block does not fit. The editor's client holds that chunk already, or the server answers as for any unloaded chunk (`NotLoaded`), so nothing is told that was not sent.
- A part placed where another block of several cells may be replaced takes that whole block away, with nothing left in its place.
- A pack that changes `cells` breaks the objects placed before when their chunk loads: the content report marks it as a risk.
- What changes for agents and the code: `BlockRegistry::held_by` is the one question "is this block held on that side", for a support and for a part (`held_faces`: on which sides); never compare parts elsewhere.

### Confirmation

- Tests: a placement whole or not at all (each part in turn taken, unsupported, unloaded, over a player); a press moves every part; a break of each part clears all; twice in a frame; across a chunk border with one side unloaded, then loaded; a wash, a lost floor and a write behind the frame's back take the whole; a client following the messages holds the same cells; a refused edit restores every cell.
- Proptest: any order of edits of parts leaves only whole objects once calm.
- Called into question if packs need objects past 16 cells or past the state cap: option 2's fillers are then the way, in a new ADR.

## Pros and cons of the options

### One state per part, no owner
- Pro: Bedrock's `minecraft:multi_block` works this way (2 to 4 parts in a line, a part index in the state, every other state equal on all parts or the block breaks), so packs' authors know it.
- Con: states per part; the outline is per part unless the client joins them.

### A controller and fillers
- Pro: no state per part, up to 5×6×5 cells in Vintage Story.
- Con: a filler has no look, light or shape of its own without forwarding interfaces; every reader of a block must follow the filler to its controller, across chunks that may not be loaded; only cuboids there.

### A server-side record per object
- Pro: any size, any data.
- Con: a record to save, migrate and repair, and cells that may disagree with it; the client cannot predict from it.

### Change nothing
- Con: doors and beds are among the first things a pack writes.

## Open points and references

- One item given back for the whole object, with items (I1). Recommendation of 2026-12-25: what the first part leaves, once for the edit, whichever part was broken. A break is one edit over every part, so an item for each part would double it.
- A door has one hinge: the side it opens to is not chosen from the blocks beside it. A second property set at placement would do it (`placement_state`), once a pack asks for double doors.
  - Recommendation of 2026-12-25, not built: a generic input of placement that says on which side the same type already stands beside the block, never a rule for doors. Beside such a block Minecraft Java puts the hinge on the far side, else on the side with the most solid faces, else on the side aimed at ([Door](https://minecraft.wiki/w/Door)); Luanti's game looks only for a door on one side ([doors](https://github.com/luanti-org/minetest_game/blob/master/mods/doors/init.lua)).
  - Its price is states: `oak_door` has 32 (two parts, four ways, `open`, `powered`), and a hinge takes it to the cap of 64.
- The first in the packs: `mossholm_survival:oak_door`, two cells, an `interact`, four looks.
- Research of 2026-12-23: Bedrock Wiki [multi-blocks](https://wiki.bedrock.dev/blocks/multi-blocks) and [block traits](https://wiki.bedrock.dev/blocks/block-traits); Vintage Story Wiki [Multiblock behaviour](https://wiki.vintagestory.at/index.php/Json_block_behaviors_Multiblock) (its page says it may be out of date); Mojang's tracker on halves left alone ([MC-159349](https://bugs-legacy.mojang.com/browse/MC-159349), [MC-74211](https://bugs-legacy.mojang.com/browse/MC-74211)). `reports/Modular block components.md` had already set this trait apart from the machines' `multiblock` structures, which stay a later ADR.
