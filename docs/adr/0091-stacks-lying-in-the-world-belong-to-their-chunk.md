---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0091: Stacks lying in the world belong to their chunk, and are told by messages

## Context and problem statement

Stacks of items now lie in the world: thrown by players, and later given by blocks, spilled by
containers, dropped by the dead (`docs/specs/items-in-the-world.md`). Who owns one that nobody holds,
how does it move, and how do clients learn of it, on a server of 100 players where thousands may lie?

## Decision drivers

- No stack is ever lost or duplicated, whatever crashes when (INV-23 to INV-27).
- One at rest costs nothing per tick: the cost follows the players, not the loaded world (INV-30).
- What moves players moves them too, belts and currents included, with nothing to write twice.

## Considered options

1. **The chunk owns them, plain data in the server, messages of the `World` channel.**
2. Bevy entities replicated by lightyear, as players are.
3. Blobs in the chunk's row.

## Decision

Chosen: **the chunk owns them**. `ItemOwner::Lying(ChunkPos)` is `item.owner_kind` 3 and the slot a place among
that chunk's. Throwing, picking up and spilling are the `Move`, `Split` and `Merge` that exist, in the tick's
batch. Where one lies and how long it still may is a row of a table of its own, written in the same
transaction.

- **Motion** is `game_sim::step_lying`: a pure function of the world and the body. A body it leaves as it was
  rests, and is not stepped again until a cell near it changes.
- **Clients** hold those of the chunks near them: a list when the chunk comes, then what happens to each. A
  message gives a body as it leaves; the client draws the way with the same function, and the server says where
  it came to rest. Each is named by a number of this run, never by its `ItemId`.
- **Death**: a world says at its creation whether who dies leaves their stacks where they died (`on_death` in `world.ron`,
  `Drop` or `Keep`; its game pack proposes, a world made before has `Keep`). They stay with a player when they cannot lie.
- **Loading**: the chunks that hold some are known when the world opens, so any other asks the database nothing.

> Summary: in the context of items on the ground on a large server, facing engines whose cost grows with
> every one lying in a loaded chunk, we choose chunk-owned stacks and messages over replicated entities to pay
> only for those that move or are told, accepting our own messages and index to maintain.

### Consequences

- Positive: at rest, no work and no bytes; a pick-up is one `Move`, so one player gets it; belts and water work.
- Negative: a client missing a chunk of terrain may draw a way that differs until the server says where it rests.
- What changes: a migration (an older build refuses the world), protocol 50, `docs/ARCHITECTURE.md`,
  `docs/GLOSSARY.md`. It amends ADR 0088: a third kind of owner.

### Confirmation

Tests of the motion (`game_sim`), conservation over random throws, pick-ups and crashes, a test that a world full of
stacks at rest steps none, two players on one stack in one tick. Called into question if the messages of a crowd's
stacks pass a tenth of the bytes of its players' positions.

## Pros and cons of the options

### Replicated entities
- Pro: spawn, despawn and visibility are the library's.
- Con: replicon visits every (entity, client) pair whose archetype changed, and an entity costs its place in each
  client's table while it lies still; ADR 0032 already works around that cost for players alone.

### Blobs in the chunk
- Pro: one read brings all.
- Con: two stores for one stack (INV-26): the largest class of duplication there is.

## Open questions

None for the owner: how long they lie, and how far they are told, are settings.

### Amendment (2026-12-31, pending the owner's approval): a stack moves as its item says

An item's `lies` has a `motion` (weight, how much of it is out of a fluid or that it sinks, bounce, how it slides) and a `joins_within`. The motion is a
parameter of `step_lying`, so it is hashed and sent with the item's type (content hash 42); the rest of the section stays the server's. Each value is bounded
so that a stack still comes to rest, which is what keeps one at rest free: no more than 80 percent of it out of a fluid, no more than 90 of its speed kept at
a bounce, and no bounce for what is only held against a block.

### Amendment (2027-01-01, pending the owner's approval): a stack may be left alone by blocks

Scripts are asked before a player picks a stack up, not before a block does: a block gathers with nobody near, for as long as
something lies in its box, and a question each time would be paid by a server with no player about (ADR 0029). So the blocks are
told instead of the scripts asked: `lies: (gathered: false)` says it of every stack of an item, `ground.set_gathered` of one. The
second is a column of `lying` (migration `20270101120000_lying_gathered`), since a stack kept for somebody must stay so after a
restart; it is not on the stack itself, where it would keep apart in an inventory two stacks that are alike. An older build
refuses the world, as after any migration.
