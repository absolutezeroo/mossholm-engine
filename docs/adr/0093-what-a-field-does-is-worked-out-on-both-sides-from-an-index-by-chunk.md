---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0093: What a field does is worked out on both sides, from an index of the fields by chunk

## Context and problem statement

A block may now draw the stacks lying around it, or push them away (the `field` component,
`docs/specs/block-mechanisms.md`, K27). `lift` (ADR 0051) reaches a body by a line of cells it can walk back; a
field reaches it from any side, 16 blocks away. How does a body learn which fields act on it, on both sides, and
how does one at rest learn that a field came or went?

## Decision drivers

- A world full of fields and of stacks at rest costs nothing per tick (INV-30).
- The client draws the way of a stack as the server steps it, with no message for it (ADR 0091).
- Integers, and no order that counts (INV-05).
- Every stack comes to rest: one that never does is stepped for ever.

## Considered options

1. **An index of the fields by chunk, kept by `VoxelWorld` with each write, asked by the step of a stack.**
2. Look at the cells around the stack, as `lift` does.
3. The server alone moves what is drawn, and tells clients where it is.

## Decision

Chosen: **the index**. `VoxelWorld::follow_fields` learns from the registry which states have a field; from then on
each write of a block, each chunk that comes and each that goes keeps the index. `step_lying` asks the chunks a
field may reach it from, 8 at most. 64 fields act in a chunk, the lowest cells', and all of those that reach a stack
(amended on 2026-12-27: only the 8 nearest did. The force changed at once where a field became one of them, and
stacks went round such places for ever: 57 of 5,000 random worlds, none once all act).

- **Waking**: the server keeps what each chunk's fields were when their stacks last felt them, and compares when a cell
  of the chunk changed, or it came or went. What the difference reaches is stepped again.
- **Rest**: what is drawn weighs nothing, and is held within half a block of the middle; what is pushed away is weaker
  with the distance, always. A tick that moves a drawn stack by a unit at most leaves it where it was.
- **Both sides**: the field is in the registry's snapshot. A client missing the chunk of a field draws another way
  until the server says where the stack rests.

> Summary: in the context of blocks that act from a distance on what lies around, facing 900 cells in a ball of 6
> blocks, we choose an index by chunk kept with each write over a search around the body, to pay for the fields
> there are and only while something moves, accepting an index to keep in every world.

### Consequences

- Positive: at rest, no work; a world whose content has no field pays one test for each write.
- Negative: `VoxelWorld` holds something worked out, that whoever makes a world has to ask for.
- What changes: protocol 54, content hash 29. Players are not drawn: their predicted movement would read the same
  index, which is a step of its own.

### Confirmation

The index against a reading of every cell over random writes; stacks thrown among random fields and walls that all
come to rest, twice the same way; what wakes as a field comes, goes, and goes with its chunk. Called into question if
the step of a stack near fields costs more than twice that of another (to be measured, not known today).

## Pros and cons of the options

### Look at the cells around
- Pro: nothing to keep.
- Con: 900 cells for each stack that moves with a reach of 6, 17,000 with 16; and one at rest would still not know.

### The server alone
- Pro: nothing in the snapshot.
- Con: a message a tick for each stack that is drawn, where one is enough today for its whole way.

## Open questions

- Should players be drawn too? The step is written so that it can be asked for them.
