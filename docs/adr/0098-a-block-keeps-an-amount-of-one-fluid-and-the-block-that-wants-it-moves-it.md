---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0098: A block keeps an amount of one fluid, and the block that wants it moves it

## Context and problem statement

Fluids lie in the world by whole cells and flow (ADR 0047). A tank, a pump or a machine that burns or mixes a fluid
needs another thing: so much of it, kept in a block, that passes from one to the next (`docs/specs/block-mechanisms.md`,
K32). What is kept, where, in which unit, and who moves it?

## Decision drivers

- No fluid appears or goes, whatever stops in the middle, the world's own sources included.
- A thousand tanks and pipes with nothing to do cost nothing (INV-30).
- A pack says which fluid, how much, by which side and how fast; the engine names no block.
- The amounts can be exact: a recipe asks for a third of a source.

## Considered options

1. **An amount beside the block, moved by the block that wants it, which sleeps while it cannot.**
2. The amount in the block's state.
3. A network of pipes that holds one amount for all of it.
4. What a mod keeps on a block (`keeps_data`), moved by its script.

## Decision

Chosen: **an amount beside the block**, moved as stacks are (ADR 0095). `reservoir` says what a block keeps; `draws` and
`drains`, by state, what it does of it by itself.

- **Unit**: a thousandth of a source, a whole number. A source of the world is 1,000, taken or made whole.
- **Kept** with the cell and by the block's type: a row of `block_fluid`, written in the tick's batch with the blocks. A
  change of state keeps it, a change of type loses it.
- **One fluid at a time**, by its name: one the content lost stays there, and moves no more.
- **Moved in the frame**, before the fluids flow: the source taken from the world and the amount it becomes are one
  change of one tick.
- **Awake or asleep**, as the blocks that move stacks: woken by a change against it or of what it holds.
- **Shown** by a property, 0 when empty and the last when full. The client is told of the block, never of the amount.
- **Areas**: no block outside a closed area gives to one inside or takes from it; and none outside an area, open or
  closed, takes a source from it or makes one there. A block inside gives and takes outside, as whoever built it chose.
- **Where**: in every loaded chunk, as the stacks that blocks move, and not only where a client is (INV-33 is about the
  fluid that lies in cells). A source made where nobody is lies still until somebody comes.
- **Bounds**: `fluid_moves_per_tick` for the whole server, the earliest first; 4,096 blocks a chunk.

> Summary: in the context of blocks that hold fluids, facing worlds that hold thousands of them, we choose an amount kept
> beside each block and moved by the block that wants it over a network with one amount, to have what each holds exact,
> saved and shown at once, accepting that a long line of pipes is a move for each of them.

### Consequences

- Positive: tanks, pumps, pipes and taps are pack data, and a mod makes its own without a script.
- Positive: what a block holds is there for scripts, for a bucket and for machines, by the same amounts.
- Negative: a pipe holds some of the fluid, and a line of them takes its time.
- Negative: a block shows how much, not of which fluid; a tank for each fluid draws its own.
- Negative: two that fill one another never sleep.
- What changes: the world's schema (a migration); neither the protocol nor the content hash.

### Confirmation

A row of blocks holds as much after each tick as before (`a_row_of_blocks_carries_a_fluid_and_loses_none`), a source is
taken once, and nothing is counted when it could not be written. What waits is nothing once nothing can move. Called into
question if `reservoirs_idle` grows where nothing moves, or if lines of hundreds of pipes are what players build.

## Pros and cons of the options

### The amount in the block's state
- Pro: nothing more to save, and the client knows it.
- Con: 16 steps, not thousandths; each step of each fluid is one more block id.

### A network with one amount
- Pro: a long line costs as much as a short one.
- Con: which part of it a broken pipe takes away, and what two networks of two fluids do when joined, have to be
  settled at each change. It may come over this one: networks (step 3 of `docs/specs/mod-data.md`) would move between
  reservoirs.

### What a mod keeps on a block
- Pro: nothing in the engine.
- Con: two mods' tanks would never meet, and each pipe would be a script that wakes.

## Open questions

- Should a broken tank keep what it held, in its item? It waits for what items carry (`docs/specs/item-components.md`).
- Should a client be told which fluid a block holds, to draw it?
