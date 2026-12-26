---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: owner (a visible strength from 0 to 15 and wires that climb one block, chosen on 2026-12-25; that signals look and behave roughly like Minecraft's, asked on 2026-12-26; the rest is proposed)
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
2. **Two blocks meet when each has the side between them.** What goes through a whole block: the amendment below. A carrier that `climbs` also meets one that climbs a block higher or lower, over the edge between them, when nothing fills the cell above the lower one.
3. **A carrier is judged by its neighbours, a network only when one is wrong.** Each step takes at least 1, so no ring feeds itself: carriers that all agree with what is around them are all right. A change looks at the carriers beside it. Where one disagrees, the carriers within twice a signal's reach (28 steps) are worked out from what gives, the strongest first, and those within its reach are written, all or none.
4. **One tick.** What changed, the whole network and its messages leave in the same tick, once every other change is made. What reads the signal answers at the next tick, in the queue and within the bounds of ADR 0058 (`max_response_chain` counts what answers itself at once; a delay starts anew: a clock, at its own pace). With `after_ms`, a signal that did not last that long is not answered.
5. **Bounds.** `signal_cells_per_tick` (8,192) carriers looked at in all, a written one counting for 17, so about 480 written a tick, past which a network begun is still finished; `signal_network_max_cells` (4,096) for one change, past which it is left as it was, counted, and the operator told once. Only the chunks some client holds are served, in turn.
6. **Nothing is stored but the blocks.** A chunk that comes has its readers and the carriers that may be wrong looked at. A network that reaches a chunk not loaded waits for it, or for a change in its reach that would free it: exact or unchanged, never a guess.

### Consequences

- Good: one result, whatever the order; one message a chunk for a whole line; the door and the pistons of the game pack lose their copied rules.
- Good: no change of the saves; the strengths and the rules stay the server's alone (what clients get since the amendment: where a wire is drawn).
- Bad: a wire takes 16 of the 64 states a block may have. One that also faces four ways has them all.
- Bad: each change of strength is a block to save, to send and to draw again. A clock on a long line costs that at each beat, within the budgets.
- Bad: what a press lights comes a round trip later: clients predict the press alone.
- Bad: near land not loaded a machine stops, at most 28 blocks from it.
- For later, each an addition that changes nothing here: named channels, wires that cross, prediction by the client.

### Confirmation

- A property test sets, removes and switches blocks in worlds of two chunks, with little budget or much and one chunk away for a while, and compares every carrier with an oracle written apart; a client that applies the messages has the same world.
- Tests of each way it could fail: what gives, the block between and what hears it in three chunks, the middle one away; a ring whose source goes, two sources, undone in its tick, a network too large, a spent budget, no room to write, no client, a chunk not loaded, a stop half way, a block that answers itself, a press that moves its own wire.
- INV-30: a floor of a thousand carriers at rest costs nothing (test).
- Measured with `switching_measured` (`mechanisms/signals/tests.rs`, the tests' build, 2026-12-25), everything switching at every tick: a floor, one network, 714 carriers written a tick in 2.1 ms (3.0 at worst); separate lines, 480 written a tick in 1.1 ms (1.7 at worst). Again after the amendment of 2026-12-26: 2.5 ms (5.5 at worst), 1.3 ms (2.6), and for 16 lines of pointing wires on whole blocks, with 192 blocks that wait beside them and 16 that compare, 192 written a tick in 0.9 ms (1.8). The cost for the clients that draw it again is not measured.

## Amendment of 2026-12-26: through blocks, wires that point, delays and comparing

The owner did not like the first version: the wire did not join what it met as Minecraft's does, and nothing went through a block. They asked for roughly Minecraft's behaviour. The way a network is worked out stays; what blocks may say of a signal grows.

1. **A block conducts.** A whole opaque block without a part in signals does, and one with a part when it says so (`conducts`). What is given into it by a `through` side of a block beside it reaches all six of its neighbours, once: never from one such block into the next. A carrier hears there what gives, never another carrier, or a network would go through walls.
2. **A wire points** (`points`). It goes to the blocks that join it by the side between them (those that give, compare or carry there, each state by its own sides), up the wall beside it and down over the edge to one that climbs, on to both ends of a line, and everywhere when alone. It gives its signal, through too, to where it goes and to the block under it, never above. What conducts over it cuts its climb.
3. **One rule for the look and the signal**: `BlockRegistry::wire_links` (`game_voxel`), read by the client's mesher and by the server. The elements of a look say where the wire must go for them to be drawn (`linked`). So the registry snapshot tells each type's sides, by state (protocol 34), and nothing else of its signals.
4. **`reads` is a list**, each answer in its own `bool`, in some states (`when`), after a time of its state's (`delays`), of any signal or only of what is given through (`hears`). `stretches`: a signal shorter than the delay is answered all the same.
5. **`compares`** shows the strongest signal of some sides, whole or less the strongest of others, or none when that one is stronger; `gives` may then give what the block `shows`.
6. A block that compares takes the 64 states a type may have (four ways, sixteen strengths): its two ways to compare are two blocks, chosen when it is placed (one block since the second amendment).

Left out on purpose: a lone wire turned to a dot by hand, a torch that burns out when it flickers (`max_response_chain` and the delays bound it), what a container holds as a strength, a press told of a signal it does not touch, a block that watches another.

Cost: a carrier reads up to 36 cells more where blocks beside it conduct; a change is told two blocks away instead of one, only in chunks that hold a carrier or a reader. An answer that takes its time is judged once a tick, after the strengths are written; judging a signal takes one event of the tick's budget a side it hears.

## Second amendment of 2026-12-26: walls and ceilings, and what blocks of logic need

The owner asked for more than Minecraft has: logic gates as blocks, as some of its mods give them, and wires that go upright, with the same behaviour and none of its cost. No gate is known to the engine: each is a file of the game pack. What it lacked for them:

1. **A carrier says which side it lies on** (`carries`' `lies`, turned with its state). All that was said of the ground is said of that side: a wire goes four ways along it, climbs what stands on it, gives to the block it lies on. Two that lie on different sides join round the edge of the block both lie on, unless what is before that edge conducts, and in the corner between a block and the wall beside.
2. **Still one rule** (`SignalTable::joined`, `game_voxel`): which two carriers join is asked once, the same from either, by the client's mesher, by the server's networks and by what wakes them. A table by block id holds what it reads, made with the registry.
3. **`compares`' `subtracts` is asked by state**: one block weighs or takes away, as a press sets it.
4. **`signal_beside`**, an event of `responds`: how strong a signal is changed there. `beside` does not tell it, or each beat of a long line would wake all that lies along it; only blocks that ask are told, and nothing is looked at when none of a world does.
5. **A block type may have 256 states** (ADR 0033): a wire that lies six ways with sixteen strengths has 96, a comparator set by a press 128, a counter 256.

A gate reads its two sides with `reads`, each remembered in a `bool`, a tenth of a second later (`stretches`), and gives by its state: a table of truth written in `gives`. What answers itself is bounded as before, by those delays.

Left for later: wires of several colours that do not join, bundles of them, channels without a wire.

Cost: a change near a carrier looks at the twelve cells over its edges instead of eight, only in a world whose blocks may lie on a side; each wire takes 96 block ids of 65,536.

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
