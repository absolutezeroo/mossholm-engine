---
status: Accepted
date: 2026-12-27
decision-makers: the owner (asked for lighter faces and accepted this, 2026-12-27)
consulted: Claude
---

# ADR-0090: A whole block's face takes eight bytes a corner, and every index two

## Context and problem statement

At a view distance of 32 chunks the terrain takes 3.4 GiB of the graphics card, more than twice its
budget (`terrain-mesh-memory-vd32`, 1.5 GB). A card of 4 GB cannot hold it, and the game then lowers the
view distance by itself. Every one of these bytes is also sent to the card while flying.

Measured without a window (`game/memory` at the end of a flight over the scene `land`, 2026-12-27, the
build of 2026-12-26 23:02), for 174.6 million vertices, 43.7 million faces:

| | Needed by the chunks | Taken |
|---|---|---|
| Vertices, 12 bytes each | 1,998 MiB | 2,471 MiB |
| Indices, 6 a face, half as many again for the faces named twice (ADR 0087) | about 750 MiB at 2 bytes | 960 MiB |
| The whole game | | 3,697 MiB, in 4,224 reserved |

What is taken also holds the far view (about 165 MiB of vertices) and the free room of the slabs. 70 % of
the vertices are in the one layer of chunks the forest stands in: 34,000 a mesh on average, so that some
pass 65,535 and take indices of 4 bytes. How many was not counted.

## Decision drivers

- Not one pixel changes: no detail, light or distance taken away.
- Works on every card the game runs on, through Bevy's own way of drawing meshes.
- What is sent to the card while flying goes down too.

## Considered options

1. Whole blocks' faces in vertices of 8 bytes, the others as today, and no mesh over 65,535 vertices.
2. One record a face, which the shader reads by itself (vertex pulling).
3. Light rounded to 6 bits.
4. Smaller slabs, to leave less free room.

## Decision

Option 1.

**The 8-byte vertex**, for a face whose corners are block corners, drawn in its place and without a flow:

| Bits | What | Why it is enough |
|---|---|---|
| 18 | the corner, 0 to 32 on each axis | sixteenths only serve boxes and models |
| 2 | the ambient occlusion | as today |
| 28 | the light: 4 channels, 7 bits each | the average of 1 to 4 cells of 16 levels has 91 values; the number of the value is kept, a table gives it back exactly |
| 16 | the look: face, texture, flags and tint | a table of the looks the content really has, 65,536 at most |

A look past the 65,536th, a box, a model, a fluid or a moving part keeps the 12-byte vertex. A bucket of a
chunk that has both gets two meshes. The material stays the same one; Bevy picks the shader's variant by
the vertex layout and already keeps each layout in its own slabs.

**Indices of 2 bytes everywhere**: a mesh over 65,535 vertices is cut in two or more, each with its own
runs of indices by side (ADR 0087).

### Consequences

- Positive: for the flight above, about 670 MiB less of vertices if nearly all faces are whole blocks',
  and 70 to 220 MiB less of indices: from 3.4 GiB to about 2.6. A third less is sent to the card for
  vertices. (First written as up to 400 MiB for the indices, the faces ADR 0087 names twice having been
  forgotten; corrected on the day.)
- Negative: still over the budget of 1.5 GB. The format alone does not reach it.
- Negative: more mesh entities, where a chunk has both kinds or was cut. To be counted before the rest is
  written: if boxes are in most chunks, the frame may lose what the memory wins.
- Negative: two layouts to keep in step with their shader, each with its mirror test.
- **Estimated, not measured**: the share of whole blocks' faces, and the meshes over 65,535 vertices.

### Order

1. Every flight counts both (`client/mesh/on_the_grid`, `mixed`, `indices`, `wide_indices`). If fewer
   than 80 % of the faces are whole blocks', stop and come back here.
2. Indices of 2 bytes everywhere, if `wide_indices` says that it is worth cutting meshes for: it saves
   2 bytes for each of them.
3. The 8-byte vertex.

### Confirmation

- Tests: the 91 light values each come back exact; any whole block's face unpacks to what 12 bytes give
  (proptest); no index of 4 bytes in a chunk's mesh; the shaders compile (`shader_tests`).
- Same screenshots before and after, pixel for pixel, at the same cameras.
- Two flights at 32 chunks: `mesh_slab_bytes`, the slowest frames, `game/memory`.

## Pros and cons of the options

- 2: 24 bytes a face with the light exact, where option 1 takes 32: 330 MiB less again. But Bevy binds a
  slab as a vertex buffer, never as one a shader may read: the terrain would need a drawing path of its
  own, to keep in step with each Bevy version. May come after option 1, whose tables it would use.
- 3: up to 2 levels of 255 lost, a step that can be seen in a dark cave, and nothing won: 7 bits fit.
- 4: tried on 2026-12-26 (`terrain::slabs`): more slabs, and a slower mean frame.

## Amendment (2026-12-27, accepted by the owner that day): the lighter vertex is a mesh's without lamp light, not a face's on the grid

The first step stopped the plan, as it was written to. Counted at the end of a flight at 32 chunks over
the scene `land`:

| | Expected | Counted |
|---|---|---|
| Vertices on the grid of the blocks | 80 % at least | 71.7 % |
| Meshes with others too, each to be drawn as two | few | 10,275 of 13,341 |
| Saved by indices of 2 bytes everywhere | 70 to 220 MiB | 10 MiB |

So indices stay as they are, and the 8 bytes are found elsewhere: in the block light, three of the light's
four bytes, all zero in a mesh no lamp reaches.

- **Word 0 as today**: the corner in sixteenths and the occlusion, so boxes and leaning tops fit too.
- **Word 1**: the look's number (16 bits), the sky light (8 bits, as it is), 8 bits free. The look's number
  leads to today's word 1 in a table: 65,536 entries of 4 bytes.
- **A mesh is of one kind, whole**: 12 bytes for all of it if a lamp reaches it, if one of its faces is
  moved by the shader, or once the table is full. No mesh is added.

Saved: a third of the vertices of the meshes that qualify, 640 MiB if all did. How many do is not
counted; the surface has nearly all the vertices and few lamps, the caves have glowing blocks.

As written (`game_client::terrain::vertex::looks`):

- **The looks are numbered as meshes show them**, by the threads that mesh, and written in place in the
  buffer of the tints, after them: a vertex stage may read eight buffers on the least card, and seven
  were taken. A look's word says all of itself, so a number stays good from one world to the next.
- **Blended meshes and the far view's keep 12 bytes**: the first are few and drawn one after the other
  from the farthest, where two formats would change pipeline at each turn; the second say in the light's
  bytes what is seen under water.
- **Both pipelines are ready from the start** (`terrain::ready`): a chunk where a first lamp is lit goes
  from one to the other, and would be gone until the card's driver had made it.
- A flight counts what is in the light format, `client/mesh/light_vertices`, in place of `on_the_grid`
  and `mixed`, which decide nothing any more.
