---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-25
decision-makers: owner (free models before slopes, and a block one walks through left out of the far view, chosen on 2026-12-25; the rest is proposed)
consulted: Claude (report `reports/Block signals slopes and models.md`, notes in `research_notes/Block signals slopes and models/`)
---

# ADR-0076: A block may be drawn from a free model of turned quads

## Context and problem statement

A block's look is its `shape`: whole cubes or upright boxes. What no box can show, a plant's crossed sheets first, was drawn with moving parts that never move (ADR 0059): twelve triangles where two are seen, an entry of the poses' table for nothing, no choice of which part of an image a face shows, and drawn as far as the land. The second audit found that a pack cannot give a block a free model. How does a pack describe one, and how is it drawn at the cost of the rest of the terrain?

## Decision drivers

- A pack writes data, checked and bounded (ADR 0011); it cannot open a hole through the ground.
- A block with a model costs no entity, no draw call of its own, and no larger vertex.
- What a body meets and what is aimed at stay the `shape`: the server knows nothing of a look.
- Plants are many and thin: they must be able to stop being drawn before the land does.

## Considered options

1. **Elements in the appearance file, their quads in one table, a vertex naming a corner of it.**
2. **Vertices that hold their position and image coordinates**, in a format and a pipeline of their own.
3. **A model file of a modelling tool** (glTF, Blockbench), an entity or an instance a block.
4. **Moving parts that never move** (what exists).

## Decision

Chosen option: **1**. Option 2 doubles the vertex and adds a pipeline to keep in step. Option 3 costs an entity a plant and brings a format whose every feature must be refused or drawn. Option 4 is what the audit found wanting.

> Summary: in the context of blocks no box can show, facing a packed vertex without room for a free position, we choose to keep every different corner of every model in one table that vertices name, to draw any quad at the size of a cube's vertex, accepting a bounded number of different quads and faces that are never merged.

1. **`model` in the appearance file.** `cross(planes, width, height)`: upright sheets through the middle of the cell. `elements([...])`: up to 32 boxes, or sheets flat along one axis, each `from`, `to`, `turn` (three angles, any value) and `about`, with its faces, their texture and `uv`, `both_sides`, `shaded`, `tinted` and `when` (the states that have it). Corners stay within half a block of the cell. `body: false` leaves the shape out, as for `moving`. It turns with its block's states and takes its `offset`.
2. **Holes, never blended.** A model is drawn with the cutout material. No `translucent`, no texture with tiles (a tile follows neighbours a free face has not), none on a fluid.
3. **What a neighbour hides is found, not told.** A face that lies whole on a side of its cell and looks out of it goes with that side; a model in its cell with six covered sides is not drawn. No field asks a pack which face hides which: a wrong one would show through the ground. A model never hides its neighbours' faces: that stays the `shape`'s.
4. **A table of corners.** Each different quad has a number, once for every block and state (at most 8,192; past it a state shows its shape, told in the log). A vertex is 12 bytes as the others: its cell, the corner's number, the layer, the tint, the light, how the look is moved. The table (512 KB) is written when the content changes, never by frame.
5. **A mesh of their own in each chunk**, drawn up to `until` chunks from the camera (the farthest of its models'; without it, as far as the land). It is beside the chunk's other meshes, so nothing is meshed again when it goes, and it does not count as the chunk's land for the far view. At most 16,383 quads a chunk: past it a cell shows its boxes, told once.
6. **The far view leaves out what one walks through.** A column's top is its highest block with a collision box, or a fluid (`game_voxel::is_seen_from_afar`), in the generator's tiles as in the edited columns: a plant one block high was a full cube there. The rows stored before keep what they say until their column changes again.

### Consequences

- Good: the survival pack's plants cost 8 vertices for 2 sheets, where they cost 48, and stop at 8 chunks.
- Good: no change of the wire, of the saves nor of the content hash: looks are the client's alone.
- Bad: faces of models are never merged, and have no occlusion at their corners: a floor of detailed models costs its number of quads.
- Bad: a chunk of models is one more draw in the batch.
- Bad: from afar, a hill covered with plants is bare; thin branches without a collision box go too.
- For later, each an addition: a converter from Blockbench's block format, a choice among models by position, models that hide their neighbours, the collision of a slope (its own decision).

### Amendment of 2027-01-02: what a block that carries is drawn by

An element's `linked` (ADR 0075: where a wire goes) also serves a block that `carries` (ADR 0051): there it says from which of its four sides another block carries into it, `level` or `none`. The pack's
belt lays a bend, or a top open to a side, over its box that way. It is read from the cells around when a chunk is meshed (`BlockRegistry::drawn_links`), as hidden faces are: no state, no message, no work of
the server. States written by the server (as the corners of stairs, `shape`) were the other way: they would change the collision, which a bend does not, and cost a block update for each belt laid.
A bend is a look alone: a body on it is still carried the way its block says.

### Confirmation

- Both meshers list the same cells (test), the vertex goes to and from its three words, and the shader's constants and layout are compared with the code's (tests).
- Each mistake a file can hold is refused at its field (`appearance/model_tests.rs`).
- Pictures drawn without a window: `plants_and_switches`, `plants_stand_by_their_position` (`terrain/parts_gpu_tests.rs`).
- A tile of land strewn with blocks one walks through equals the bare land's, by both paths (`far_tiles_leave_out_what_one_walks_through`).

## Pros and cons of the options

### 1. A table of corners
- Pro: same vertex, same pipeline, same draw batches.
- Con: a bound on the different quads of a game.

### 2. Vertices that hold everything
- Pro: no bound but the memory.
- Con: twice the bytes; a second vertex shader, prepass and far variant.

### 3. A modelling tool's file
- Pro: authors know the tool.
- Con: an entity a block, or an importer that refuses most of the format.

### 4. Moving parts that never move
- Pro: exists.
- Con: six faces for a sheet, no image coordinates, no distance.

## More information

- ADR 0022 (looks), ADR 0046 (far view, amended by point 6), ADR 0059 (moving parts, whose vertex trick this reuses), ADR 0034 (states that turn).
- Compared: Minecraft's block models, Bedrock's geometry, Luanti's `mesh` and `plantlike`, Vintage Story's shapes, Hytale: in the report, with their sources.
