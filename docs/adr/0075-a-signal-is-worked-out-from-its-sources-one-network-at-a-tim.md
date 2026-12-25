---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-25
decision-makers: owner (a visible strength from 0 to 15 and wires that climb one block, chosen on 2026-12-25; the rest is proposed)
consulted: Claude (report `reports/Block signals slopes and models.md`, notes in `research_notes/Block signals slopes and models/`)
---

# ADR-0075: A signal is worked out from its sources, one network at a time

## Context and problem statement

Since ADR 0058 a block answers the one beside it. A lever opens a door it touches, by two rules copied in each block that answers, and nothing goes any farther: a line told from block to block takes a tick for each block, and a chain ends at 256. The second audit found that this is a convention between files, not a mechanism. How does a block give a signal that others carry over some distance and that any block may read, without a machine that costs a server its tick?

## Decision drivers

- The server's cost follows activity (INV-30): blocks at rest cost nothing, and what a player builds is bounded.
- The result never depends on the order of the changes, nor on what was lit before.
- A pack's author writes what a block does, never how the signal goes.
- No format change where none is needed.

## Considered options

1. **A component of its own, the network worked out at once** from the blocks that give, by the server.
2. **Rules of `responds`** that tell the next block (what exists).
3. **Each carrier updated from its neighbours, one after the other**, as Minecraft's first wire.
4. **Networks kept in memory**, joined and split as blocks change, as Factorio's circuits or Mesecons' cache.

## Decision

Chosen option: **1**. Option 2 is what the audit found wanting. Option 3 changes the same carrier several times (turning off a line of 15 took Minecraft's 64 changes where 15 do), and what it does depends on where the wire was laid. Option 4 costs memory and a repair at each load, for a gain nobody measured a need for.

> Summary: in the context of machines players build, facing wires whose cost and result depend on the order of updates, we choose to work out a whole network from its sources in one step to get one result at a bounded cost, accepting that a network that reaches a chunk not loaded waits for it.

1. **`signal` has three parts.** `gives`: a strength from 1 to 15, in some states, by some sides. `carries`: the block takes the strongest of what is given to it and of what the carriers beside it show, less its `loss`, and shows it in an `int(0, 15)` of its own. `reads`: when enough comes and when it goes, the block remembers it in a `bool` and makes its changes, at once or `after_ms`. A carrier does nothing else.
2. **Two blocks meet when each has the side between them.** Whole blocks let nothing through. A carrier that `climbs` also meets one that climbs a block higher or lower, over the edge between them, when nothing fills the cell above the lower one.
3. **A carrier is judged by its neighbours, a network only when one is wrong.** Each step takes at least 1, so no ring feeds itself: carriers that all agree with what is around them are all right. A change looks at the carriers beside it. Where one disagrees, the carriers within twice a signal's reach (28 steps) are worked out from what gives, the strongest first, and those within its reach are written, all or none.
4. **One tick.** What changed, the whole network and its messages leave in the same tick, once every other change is made. What reads the signal answers at the next tick, in the queue and within the bounds of ADR 0058 (`max_response_chain` counts what answers itself at once; a delay starts anew: a clock, at its own pace). With `after_ms`, a signal that did not last that long is not answered.
5. **Bounds.** `signal_cells_per_tick` (8,192) carriers looked at in all, a written one counting for 17, so about 480 written a tick, past which a network begun is still finished; `signal_network_max_cells` (4,096) for one change, past which it is left as it was, counted, and the operator told once. Only the chunks some client holds are served, in turn.
6. **Nothing is stored but the blocks.** A chunk that comes has its readers and the carriers that may be wrong looked at. A network that reaches a chunk not loaded waits for it, or for a change in its reach that would free it: exact or unchanged, never a guess.

### Consequences

- Good: one result, whatever the order; one message a chunk for a whole line; the door and the pistons of the game pack lose their copied rules.
- Good: no change of the wire, of the saves nor of the content hash: the component is the server's alone.
- Bad: a wire takes 16 of the 64 states a block may have. One that also faces four ways has them all.
- Bad: each change of strength is a block to save, to send and to draw again. A clock on a long line costs that at each beat, within the budgets.
- Bad: what a press lights comes a round trip later: clients predict the press alone.
- Bad: near land not loaded a machine stops, at most 28 blocks from it.
- For later, each an addition that changes nothing here: named channels, wires that cross, comparing two signals, a strength read from a property, prediction by the client.

### Confirmation

- A property test sets, removes and switches blocks in worlds of two chunks, with little budget or much and one chunk away for a while, and compares every carrier with an oracle written apart; a client that applies the messages has the same world.
- Tests of each way it could fail: a ring whose source goes, two sources, undone in its tick, a network too large, a spent budget, no room to write, no client, a chunk not loaded, a stop half way, a block that answers itself, a press that moves its own wire.
- INV-30: a floor of a thousand carriers at rest costs nothing (test).
- Measured with `switching_measured` (`edit/signals/tests.rs`, the tests' build, 2026-12-25), everything switching at every tick: a floor, one network, 714 carriers written a tick in 2.1 ms (3.0 at worst); separate lines, 480 written a tick in 1.1 ms (1.7 at worst). The cost for the clients that draw it again is not measured.

## Pros and cons of the options

### 1. The network worked out at once
- Pro: exact, bounded, the same whatever the order.
- Con: the carriers around a change are read again at each change.

### 2. Rules that tell the next block
- Pro: exists.
- Con: a tick a block, no strength, no way to know that no source is left.

### 3. Each carrier from its neighbours
- Pro: simple.
- Con: many changes for one, and results that depend on places and order.

### 4. Networks kept in memory
- Pro: a change that switches nothing costs least.
- Con: joining is cheap and splitting is not; to build again at each load; a second truth beside the blocks.

## More information

- ADR 0058 (what answers), ADR 0053 and 0060 (work found again as chunks come), ADR 0029 (cost).
- Compared: Minecraft Java and its experimental wire, Alternate Current, Bedrock's `redstone_*` components, Mesecons, Vintage Story, Factorio, Create, Hytale: in the report, with their sources.
