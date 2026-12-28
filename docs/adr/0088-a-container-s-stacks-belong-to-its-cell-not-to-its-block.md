---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: the owner
consulted: none
---

# ADR-0088: A container's stacks belong to its cell, not to its block

## Context and problem statement

Blocks of packs now hold stacks of items (`docs/specs/containers.md`). A block changes or goes
in many ways: a player, a piston, a collapse, a fluid, a timed change, a script's `blocks.set`,
an area filled by a command. Who owns the stacks, so that none of these ever destroys or
duplicates one, and where are they kept?

## Decision drivers

- No stack is ever lost or duplicated, whatever changes a block (INV-23, INV-26).
- The cost follows player activity, not the loaded world (INV-30).
- A new way of changing blocks needs no new item code.

## Considered options

1. The cell owns them: `item.owner_kind` 1, `owner_id` the packed position, no other table.
2. A block entity with an id of its own, created with the block and destroyed with it.
3. Stacks inside the chunk's blob.

## Decision

Chosen: **the cell owns them**. A change of block leaves the rows where they are; the next
container placed there shows them. The player's own break of a non-empty container is refused,
and a container may not be moved by a rule of the content (`push(reaction: stays)`, no `falls`).
Each cell is read on demand, not with its chunk.

> Summary: in the context of containers, facing many ways a block can vanish, we choose to key
> stacks by the cell to make loss and duplication impossible by construction, accepting that
> stacks can wait unseen under a cell that holds no container.

### Amendment (2026-12-27, pending the owner's approval)

Stacks may now lie in the world (ADR 0091), so a container that goes **spills** them: the cell still owns them
until then, and each is moved to the ground of its cell, never made anew.

- A player may break a container that holds something, once its stacks are read; one not read yet, or that cannot
  be read, still refuses.
- Whatever else takes one away (a rule, time, a script) spills it too, once its stacks are read. They stay with
  the cell, as before, when the server stops or the chunk leaves before that, when a container stands there
  again, and when they cannot be read.
- It may still not be moved by a rule of the content.

### Amendment (2026-12-28, pending the owner's approval)

A stack that holds stacks is opened as a container is, on a screen with slots `from: Held`, when its player uses it in
hand.

- What is inside belongs to the holder (`item.owner_kind` 2), and nothing of it moves to a cell or to the player by
  opening it.
- **Who is told what it has**: its player alone, while the screen is open, through the messages of a container, at the
  revision of the player's inventory. Another player never opens it, and is told nothing.
- The screen closes when the holder is no longer in the slot where it was used.

### Consequences

- Positive: no mechanism, script or command needs to know of items; no id to reconcile.
- Negative: what a collapse or a script removes looks lost until a container stands there
  again; dropped items (roadmap I5) should spill it instead.
- What changes: owner kind 1 comes with a migration, so an older build refuses the world.

### Confirmation

Persistence test of a cell's stacks, server tests of the refused break, the content
validation test.

## Pros and cons of the options

### A block entity with its own id
- Pro: could move with its block.
- Con: every way of changing a block must create, move or destroy it, and each miss is a dupe
  or a loss. INV-26 forbids items in blobs for the same reason.

### Stacks in the chunk's blob
- Con: forbidden by INV-26 (two stores of one item).

## Open points and references

- Spilling on removal: done, see the amendment.
- ADR 0024 (items and the journal), ADR 0071 (screens).
