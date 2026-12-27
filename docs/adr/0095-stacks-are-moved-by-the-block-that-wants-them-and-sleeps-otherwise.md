---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0095: Stacks are moved by the block that wants them, which sleeps while it cannot

## Context and problem statement

Containers give and take by a player's hand or by a script alone. Machines that feed one another need stacks to go from
one container to the next, into the world and out of it, without anybody (`docs/specs/block-mechanisms.md`, K31). In the
games known for it, the block that does so looks around several times a second for ever, and large servers forbid or
slow it for that. Who moves a stack here, by what right, and when does it look?

## Decision drivers

- A thousand of them with nothing to do cost nothing (INV-30).
- No item appears or goes, whatever stops in the middle (INV-23).
- A pack says what goes in and out of its block, by which side; the engine names no block.
- What a pack makes of it must not depend on the order blocks are gone through.

## Considered options

1. **The block that moves does it in its turn, is woken by what it depends on, and asks the sides of the other.**
2. The same block looks every so often.
3. A network: containers joined by blocks that carry, worked out as a whole.
4. Scripts only: `containers.move` in a timer.

## Decision

Chosen: **woken, then asleep**. `gathers` and `throws` are two components of a block that has a container; the other
container only says what may pass by each side (`sides`), and nothing passes where it says nothing.

- **Awake**: it moves one stack, or a part of one, every `every_s`. When it could not, it sleeps until a container it
  touches changes, a block beside it does, something stirs in its box, a chunk or a container it waited for is there.
- **One move is one operation** of the tick's batch, `Move`, `Split` or `Merge`, recorded before it is made. No new kind
  of operation, no new table: what is awake is found again when a chunk comes.
- **One block a move**: what a move brought to a slot leaves it in no other move of that tick, and one that was asleep
  waits its whole time. So a row carries at its pace whatever the order.
- **By state**: a signal stops one by changing its state. `times` makes a state throw so many times as it comes, not again
  when its chunk is loaded.
- **Areas**: no block outside a closed area gives to a container inside or takes from it. A block inside gives and takes
  outside, as whoever built it chose.
- **Bounds**: `moves_per_tick` for the whole server, the earliest first; 1,024 in reach of a chunk.

> Summary: in the context of blocks that move stacks by themselves, facing worlds that hold thousands of them, we choose
> to wake them by what changes over looking every so often, to pay for what moves alone, accepting that everything that
> changes a container has to say so.

### Consequences

- Positive: a full or empty line of them costs nothing, however long.
- Positive: filters, pace, sides and pulses are pack data; a mod makes its own without a script.
- Negative: whatever may change a container goes through `Containers`, which notes it; a way round it would leave a block
  asleep beside its work.
- Negative: two that fill one another never sleep.
- What changes: neither the protocol nor the content hash: this is the server's alone.

### Confirmation

Random columns of such blocks with random stacks: as many items after each tick as before, and an operation for each move.
What waits is counted, and is nothing once nothing can move. Called into question if `movers_idle` grows where nothing is
moved.

## Pros and cons of the options

### Every so often
- Pro: nothing to wake, nothing to forget.
- Con: the cost follows how many were built, not what they do.

### A network
- Pro: long lines cost little, and a whole can choose where things go.
- Con: needs joining and parting to be right at each change; it is step 3 of `docs/specs/mod-data.md`, and will ask the
  same `sides`.

### Scripts only
- Pro: nothing in the engine.
- Con: the dearest way to do the commonest thing.

## Open questions

- Should a block share out between its sides in turn? Today the first side that takes is always the one.
