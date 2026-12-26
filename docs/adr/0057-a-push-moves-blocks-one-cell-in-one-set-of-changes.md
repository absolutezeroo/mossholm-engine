---
status: Accepted (2026-12-25)
date: 2026-12-23
decision-makers: absolutezeroo
consulted: Claude Code (block components plan, step K22)
---

# ADR-0057: A push moves blocks one cell in one set of changes, drawn by the clients

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25".

## Context and problem statement

Packs want blocks that move other blocks: a wall that opens, a drawbridge, a press, a lift for goods. Nothing in the engine moves a block sideways yet; a fall (ADR 0045) moves one down. The question is who owns a block while it moves, what a mover may take with it, what stops it, and how it stays bounded on a server of 1000 players.

## Decision drivers

- No block is ever lost or doubled, whatever happens in between: a stop, a chunk that unloads, two movers on one block, a player in the way.
- The server's cost follows activity (INV-30): a mover at rest, or stopped, costs nothing.
- Data only, with every useful parameter from the first version (the owner's rule of 2026-12-22), in mechanisms' names.
- What is there already is used: journaled changes, supports, parts (ADR 0056), falls, the clients' picture of a fall.

## Considered options

1. **One set of changes, as a fall**: a mover's push of one cell writes every cell at once, in one tick, or nothing; clients draw the blocks sliding. The mover's own state says how far it is out.
2. **Moving blocks**: during the move each cell holds a "moving" block that remembers what it carries (Minecraft's `moving_piston` and its block entity), or an entity carries them.
3. **Predicted by the client** in the shared rules, as an edit is.
4. Change nothing: packs wait for scripts.

## Decision

Chosen option: **1**, because a block that is always in exactly one cell cannot be lost between two, and because falls already proved the machinery.

- **Who pushes.** `pushes(when: { "on": true }, ..)` is a trait: it generates the reserved property `extended` (0, at rest, to `reach`). The states `when` names want to be out, the others want to be back; the server moves the mover one step at a time towards what it wants. What writes `on` is another component's (an `interact` today; a signal or a rule later), so pushing needs no trigger of its own. Parameters, all optional but `when`: `direction` (a side of the block's own frame, `front`), `reach` (1 to 8 cells, 1), `strength` (the weight it moves at once, 1 to 64, 12), `pulls` (going back, it takes along the block beyond its head; `false`), `head` and `shaft` (the blocks it holds out before it, by name: the last cell and those between; none: the cells stay empty; a pack makes them go with a mover that is broken by giving them `requires_support(side: behind, on: [mover, shaft])`), `delay_ms` (before the first step, each way) and `step_ms` (between two steps, and how long clients take to draw one).
- **How far, in practice.** `extended` has `reach + 1` values, and a block has at most 64 states (ADR 0033), so what else it remembers shortens its reach. The furthest reach, with one property of two values (`on`) and with two (`on` and a `powered`):

  | Turned to | one | two |
  |---|---|---|
  | six directions | 4 | 1 |
  | four directions | 7 | 3 |
  | none | 8 | 8 |

  A file past it is refused with the count of each property. The cap stays at 64 (audit COMPOSANTS-09): no block of the game needs more, six directions with two such properties and a reach of 8 would take 216 ids of the 65,536, and the snapshot's decoder holds the cap too, so raising it (to 256, which one byte a value and the `u16` strides still hold) changes what a client accepts: a protocol version and an amendment of ADR 0033, for the first pack that asks.
  Since the amendment of ADR 0033 of 2026-12-26 a block may have 256 states: every mover of this table reaches 8.
- **What is pushed.** The block before the head, those before it in line, and what comes with each: the other parts of its block (ADR 0056, always), and its neighbours when it `sticks`. Each says how it takes it with `push(reaction, weight, sticks)`, per state: `reaction` is `moves` (the default), `pushed` (never pulled nor stuck to), `breaks` (it goes, and leaves nothing) or `stays` (it stops the push); `weight` 1 to 64; `sticks` is `none`, `all`, `same`, `only([..])` or `but([..])` (names or tags): what comes along when it moves. Two blocks that both stick hold together only if each accepts the other.
- **Without a `push`** a block moves, weight 1, but: a `replaceable` one breaks, one that is `breakable: false` stays, a member of a structure (`collapse`) stays, as does a mover that is out, and its head and shaft. A block that needs a support moves like another, and is judged where it arrives. A fluid is no block: what arrives displaces it by the pair rule (ADR 0047), and it flows into what was left.
- **All or nothing.** The blocks to move are gathered from the first, each once, in a fixed order; the push is not made if one stays, if their weight passes `strength`, if one would leave the world, if the mover is among them, or if a shape written would hold a player. A cell that is not loaded is unknown, never free: the push waits for its chunk. When it is made, every cell written is one journaled set of changes of the frame, with the mover's state and its head.
- **When it is judged.** By events only: its state changed, its chunk loads (a scan finds the movers that want what they are not), its turn came (`delay_ms`, `step_ms`, a player in the way), or one of the cells that stopped it changed: a mover that is stopped is remembered by those cells, so it costs nothing until then. Through the block updates' queue and budget, each push paying for the cells it moves. Room among the modified chunks is the server's share, as a flow's or a fall's.
- **Going back** never fails for what it cannot pull: the head comes back, and the block stays where it is.
- **Players.** One in the way stops the push, tried again every `push_retry_ticks`. Blocks carry nobody.
- **On the wire.** The cells are ordinary changes. `WorldToClient::BlocksPushed` says before them how to draw them: the mover, the cells the blocks left (each so many cells from it), the side they went to, for how many ticks, and what comes out of the mover's own cell the first time its head does. Going back in, the head's last cell is one of those left, and the copy ends in the mover's. A client that ignores it holds the same world.
- **Not with** `half_cell`, `corners`, `connected`, `tapered`, `branching`, `fluid`, `multi_cell`, `collapse`, `falls`: a mover is a whole block of one cell that stays where it is.

> Summary: in the context of data-only packs, facing movers whose blocks must never be lost, we choose to move blocks one cell in one journaled set of changes that clients draw sliding, to achieve no in-between state on the server, accepting that a player in the way stops a push instead of being moved.

### Amendment: As built, checked on 2026-12-25

The decision is what the code does, but for one promise it cannot keep, `reach`; the rest is said more exactly.

- **`reach` goes to 8 only for a block with few states.** `extended` counts among the 64 states a block may have, with its orientation and its other properties. The farthest: turned six ways, 4 with one `bool` and 1 with two; turned four ways, 7 and 3; not turned, 8 with either. A pack that asks for more is refused when it loads, for its number of states.
- **What stops a push** (a block that `stays`, the mover, a cell another mover holds out, the edge of the world) stops it when it is before what moves. Beside something that sticks it is left where it is, as is one that `breaks`.
- **A cell of two halves** goes as one: their weights are added, and it sticks to nothing.
- **Pulled** is only what `moves`. `delay_ms` is before the first step from either end, `step_ms` between the others.
- **What stops the movers is remembered up to 131,072 cells in all** (`MAX_WATCHED_CELLS`). Past it a mover is forgotten, counted and told to the operator; it is judged again when it changes or its chunk loads. One refused for want of room is judged again when a modified chunk unloads.
- **The budget**: pushes take at most half of the checks the falls left in a tick, one at least.

### Consequences

- Positive: a stop, an unload or a full budget finds every block in one cell; a push, a fall and an edit are judged by the same updates; sliding is a picture, cut short without harm.
- Negative: the world changes at the start of the picture, so a player may walk where a block still looks to be, for `step_ms`; a push is not predicted, it shows after a round trip, as a fall does.
- A mover that is stopped remembers the cells that stopped it in memory: after a restart, the scan of its chunk judges it once more.
- A change a block owes (a timed revert, ADR 0052) starts again where the block arrives.

### Confirmation

- Tests: a line, a sticky shape, a door pushed by one half, each reaction; one block too heavy, then one removed; the edge of the world; a chunk not loaded, then loaded; a player in the way, then gone; two movers on one block in a tick; the full budget of modified chunks; a mover broken while out; a stop between two steps; a mover pushing a falling block over a hole.
- Proptest: whatever the movers do, the blocks of a closed world are the same ones, each once (what breaks counted).
- Called into question if players must ride pushed blocks (a lift for players): their movement would have to be predicted, which is another decision.

## Pros and cons of the options

### One set of changes
- Pro: Luanti's mesecons moves its stacks this way (gathered first, refused whole when one node stops it or is not loaded, then removed and written).
- Con: no collision with the blocks while they are drawn moving.

### Moving blocks
- Pro: entities can be pushed along during the move.
- Con: the block is held by its carrier for the time of the move, which is where the known losses and doubles come from: chunks unloaded in the middle of a move ([MC-164238](https://bugs-legacy.mojang.com/browse/MC-164238), [MC-117930](https://bugs-legacy.mojang.com/browse/MC-117930), [MC-101407](https://bugs-legacy.mojang.com/browse/MC-101407)).

### Predicted by the client
- Pro: no round trip.
- Con: a push reads up to hundreds of cells, some maybe not loaded there, and depends on every player's place; what is mispredicted is a whole wall. A press is predicted already, and its light, sound and state show at once.

### Change nothing
- Con: doors of more than a few cells, gates and bridges are among the first things players build.

## Open points and references

- Moving players and carrying them. Recommendation of 2026-12-25: keep what is built, a player stops the push.
  - Minecraft pushes them along, into the block when they cannot move ([Piston](https://minecraft.wiki/w/Piston)), and mesecons moves them too ([movable stacks](https://github.com/minetest-mods/mesecons/blob/master/mesecons_mvps/init.lua)). Here a player's place is predicted from their inputs: a server that moves them alone would be a correction at each step, the fault told of Bedrock's pistons ([MCPE-96035](https://mojira.dev/MCPE-96035)).
  - If a lift for players is wanted, it is a motion both sides simulate, as `carries` is, begun at a tick the message names: an ADR of its own, with ADR 0059's collision of a part.
- What a broken block leaves (`becomes`) when pushed: nothing. Recommendation of 2026-12-25: keep it so until items (I1), then give what a break without a player gives. Minecraft Java drops the item where there is one, Bedrock's `popped` says only that the block is destroyed ([movable](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_movable)); no pack asks for a block left there.
- Research of 2026-12-23: Minecraft Wiki [Piston](https://minecraft.wiki/w/Piston) (12 blocks at once; blocks that cannot be moved or that break never stick; slime and honey never stick to each other; a push that cannot be made is not made) and [its technical components](https://minecraft.wiki/w/Piston/Technical_components) (the moving block); Bedrock Wiki [block components](https://wiki.bedrock.dev/blocks/block-components) (`minecraft:movable`: `push_pull`, `push`, `popped`, `immovable`, and `sticky: same`); mesecons' [movable stacks](https://github.com/minetest-mods/mesecons/blob/master/mesecons_mvps/init.lua) and [pistons](https://github.com/minetest-mods/mesecons/blob/master/mesecons_pistons/init.lua). The tracker's reports are players', their causes mostly guesses.
