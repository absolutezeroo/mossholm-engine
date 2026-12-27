---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0094: A structure built block by block is looked for around its core, which remembers how far it is right

## Context and problem statement

A pack may now draw a structure that players build block by block (`structures/<name>.ron`), and give a block the
part of its core (the `matches` component, `docs/specs/block-mechanisms.md`, K30). Such a structure has up to 4,096
cells and may stand eight ways. How does the core learn that it is there, or no more, without looking at thousands
of cells whenever something changes near it?

## Decision drivers

- A world full of structures, whole or half built, costs nothing at rest (INV-30).
- What stands is never said to be gone because a chunk is not loaded.
- One place says whether it is there, that every other mechanism already reads.
- Whoever builds one can be told what is missing.

## What others do

- [Patchouli](https://vazkiimods.github.io/Patchouli/docs/patchouli-basics/multiblocks) and
  [Modonomicon](https://klikli-dev.github.io/modonomicon/docs/multiblocks/defining-multiblocks) draw a structure as
  layers of letters with a mapping and one centre: the form taken here, since mod makers know it.
- A core that looks as its chunk loads finds its neighbours missing:
  [a mod maker's thread](https://forums.minecraftforge.net/topic/62703-1122-solved-multiblock-chunk-load/) shows the
  trap.
- [A mod](https://www.curseforge.com/minecraft/mc-mods/mbdebugger) exists only to show players which block is wrong.

## Considered options

1. **The core keeps, for each way the structure may stand, how many of its first cells are right.**
2. The core looks at all its cells every so often.
3. The core counts its right cells, one more or one less with each change.
4. Whoever builds uses an item on the core, which looks once.

## Decision

Chosen: **the first cells that are right**. The pack's drawing is worked out once into its forms, each a list of cells
from the core. A core is found by the chunks its box reaches into. A change past the first wrong cell of a form is not
looked at; one on it makes the core go on from there; one before it, that is wrong now, becomes the first wrong cell.

- **What it shows**: a `bool` of the core, changed as any block is, saved and sent with it. Nothing else is stored.
- **Not loaded**: such a cell is neither right nor wrong. A form with one is not decided, and the core keeps what it
  shows, unless every form has a cell that is known to be wrong.
- **Loading**: a chunk that comes makes every core whose box reaches into it start again.
- **Bounds**: `structure_cells_per_tick` cells a tick for the whole server; 256 cores reach into a chunk at most.
- **Shared blocks**: allowed, but between two that are `alone`, where the one that stands keeps them.

> Summary: in the context of structures of up to 4,096 cells that may stand eight ways, facing changes all around
> them, we choose to remember how far each form is right over looking at them again, to pay for the cells that
> matter alone, accepting that the core is what is looked for and that the wall knows nothing of it.

### Consequences

- Positive: at rest, nothing; one block of a half-built structure costs a test, most often none.
- Negative: a block of the wall cannot say what it is part of. A press on it does not open the core's screen.
- Negative: two structures that are `alone`, one of which is away with its chunk, may both take a block; it is put right
  as the chunk comes back.
- What changes: neither the protocol nor the content hash. The structures are the server's alone: showing one to who
  builds it would need them sent, which is a step of its own.

### Confirmation

The core against a look at every cell, over random writes with chunks that come and go and a few cells a tick; what
stands beside a lamp that blinks, counted. Called into question if `matches_looked` grows where nobody builds.

## Pros and cons of the options

### Every so often
- Pro: a few lines.
- Con: the cost follows the loaded world, and what is gone is seen late.

### Counting
- Pro: one test for each change, wherever it is.
- Con: every cell of every form has to be looked at first, 32,768 for the largest, also for what nobody builds; one
  count wrong stays wrong.

### An item on the core
- Pro: no index.
- Con: a wall that is taken down has to be noticed all the same.

## Open questions

- Should the missing blocks be shown as ghosts to who holds an item? The drawing would have to be sent.
