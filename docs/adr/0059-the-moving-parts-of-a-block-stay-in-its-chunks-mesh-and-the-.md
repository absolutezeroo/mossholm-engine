---
status: Accepted (2026-12-25)
date: 2026-12-23
decision-makers: absolutezeroo
consulted: Claude Code (block components plan, step K5f)
---

# ADR-0059: The moving parts of a block stay in its chunk's mesh, and the vertex shader puts them in place

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25".

## Context and problem statement

A block's look is still: its textures play (ADR 0022, step K5c), its shape does not. A door is in one place then in the other, a fan turns only because its image does, nothing hovers, swings or presses in. The owner asked for animated blocks as OptiFine's resource packs have them (2026-12-22), and for components that come with all their parameters.

What does a pack write to have parts of a block turn, slide and grow, by the block's state and as time goes, and how is it drawn so that a hall of a thousand fans costs what a hall of a thousand stones does?

## Decision drivers

- A frame's cost follows how many *different* motions there are, not how many blocks show them, nor how many are loaded (the client's side of ADR 0029).
- Everything from data, in the pack's own format, with bounds checked when it loads.
- No part of it in the simulation, the wire or the content hash: a look, as the rest of ADR 0022.
- A mesh is not made again while a part moves, and the terrain keeps its three buckets with one material each.
- A part interrupted on its way goes on from where it is: a door pressed twice never jumps.

## Considered options

1. **The parts' faces in the chunk's mesh, each naming its box; the vertex shader puts them in place from a table of poses** written once a frame.
2. An entity for each moving block, drawn by Bevy's automatic instancing (one mesh and material for all, a `MeshTag` for each one's phase).
3. A skinned glTF model for each block, its clips played by Bevy.
4. The chunk meshed again at each frame of a part on its way, with nothing that moves for ever.

## Decision

Chosen option: **1**. Option 2 is sound for some hundreds of blocks, but costs an entity, a transform and a visibility check for each, spawned and removed with the chunks and at each edit, and the light, the tints, the glows and the moving textures of the terrain again in a second material. Option 3 adds an animation player for each block, and a format a text editor cannot write. Option 4 is one mesh a frame for each door, and no fan.

**What a pack writes**: `moving` in the appearance file, up to 8 parts. A part has a `name`; up to 8 `boxes` (`from`, `to`, `textures`, `faces`, `painted_from`, `tint`), which may leave the cell and be flat; `textures` and `render` (`opaque`, `cutout`, `translucent`), else the block's own in that state; `when`, the states that have it; how it is held (`pivot`, `turn`, `slide`, `scale`) and `poses`, how in some states; `ease` (`ms`, `curve`), how it goes from one state's to the next one's; up to 4 `motions` without an end, each with its states, a start (`ahead_ms`) and `scattered`, each block at its own time: `turn`, `swing`, `slide`, `grow`, or `keys` written one by one; `on`, the part that carries it; `oriented: false`, not to turn with its block. `body: false` leaves the block's own shape out: the parts are all there is to see. The curves are `linear`, `ease_in`, `ease_out`, `ease_in_out`, `step`, `overshoot`, `bounce`.

**What is drawn.** Both meshers list the cells that have such parts, and nothing else of them. The client adds their faces to the bucket their `render` names, in the terrain's 12-byte vertex: the cell, the box' number, the corner and *how it is held*, in place of the position and of what a box does not need. Two tables of a fixed size do the rest: the boxes, written when a session's looks are, and the poses, a matrix each, written once a frame when something moves. A scattered pose has 16 rows, one for each share of the blocks (from the hash of their position, as `random_rotation`).

**From a state to the next.** The block is in its new state at once, for everyone: collision, aim and edits read the state, never the look. A client that sees a block go from a state to another of its type gives each part that eases a row of its own (a *slot*), which starts from where the part is, whatever it was doing. When all are there, the chunk is meshed again without the slots; a slot is given to another only once no mesh drawn names it. At most 1,008 parts are on their way at once; those past them are at once where they go. A spin stops by the shortest turn, never unwinding what it turned.

**Bounds**: 4,096 different boxes and 1,024 different poses for all the packs together. The check of the packs refuses more; a client whose server has more draws the states past them by their shapes, and its log says so. A part stays within 8 blocks of its cell, which the chunk's bounds count, so that it is not culled while seen.

**Not with it**: textures that follow their neighbours or lie at random on a part's boxes, an `offset` on the block (both refused when the pack loads), a cell of two parts, whose halves are drawn by their shapes. The far view draws no part. A block all of whose sides are hidden draws none that stay inside. What a push or a fall carries keeps its parts, moving.

> Summary: for looks that move, facing worlds full of them, we leave their faces in the chunk's mesh and move them in the vertex shader from a table of poses, to have a cost by motion and not by block, accepting two storage buffers in the vertex stage and a table sent again each frame while anything plays.

**Amendment (2026-12-24, asked by the owner: plants and switches drawn as Minecraft's):** a part need not move. A block drawn by flat sheets (a plant's, crossed from corner to corner or leaning outwards), or thinner than the sixteenth of a block a shape is written in, is `body: false` with still parts: flat boxes turned and stretched. Such a block costs four faces for two sheets, where the two thin boxes of its shape cost twelve. `shaded: false` on a part makes each of its faces as bright as one that looks up: a sheet seen from one side was darker than from another. It goes to the vertex shader in the box table's last free number, so neither the vertex nor the tables grow.

**Amendment: As built, checked on 2026-12-25.** The decision is what the code does. Said more exactly:

- **Which mistakes stop a pack.** The client reads the looks before it knows any block, and refuses what is wrong whatever the blocks are: the numbers, the names, tiles on a part, an `offset` beside `moving`. What is wrong for the block itself (a condition on a property it has not, parts on a fluid, `body: false` on a block that hides its neighbours' faces) is a warning in its log, and the line is ignored, since a server's blocks may be anything (ADR 0012). The strict check (`cargo xtask content-report`, and the tests for the shipped packs) refuses both, and the two caps.
- **`scattered` gives way.** The table has 2,048 rows for the looks. When the 16 rows of each scattered pose do not fit, the poses past them play as one; a part and what carries it always keep together.
- **A part sets off when it is seen.** What the server changes is meshed off the frame: its time starts with the first mesh that names its slot, or after a second without one.
- **Another type is no passage.** Only a change of state within a type eases; another block, or a cell of two blocks, is there at once.
- **A player may turn it all off** (`animated_blocks`): each part then stays as it is held, and gets where its state holds it at once.

### Consequences

- Good: no entity, no draw call and no mesh for a part that moves; a moving block costs the vertices of its boxes. Lit, tinted, glowing and animated as any face, with the same shader.
- Good: neither the protocol, the content hash nor a stored format changes; a server without the pack's looks is played as before.
- Bad: while one pose of the packs in use plays, the whole pose table (about 143 KiB) goes to the graphics card each frame, whether such a block is in view or not. To send only the rows that play is left for when a measure asks for it.
- Bad: two storage buffers more, read by the vertex stage: a graphics card without them could not run the terrain (none that Bevy's own mesh pipeline accepts on the desktop).
- Bad: a part is lit by its block's cell alone, and does not take a neighbour's light as it leaves it; it has no ambient occlusion.
- Bad: what a player bumps into is where the door will be, not where it is seen for its quarter of a second.
- For the code: the two tables are written in place, never through a material nor resized (`game_client`'s `AGENTS.md`); every write of the client's world tells what it changed (`LightWorker::written`), which the parts follow.

### Confirmation

- Tests: the file's mistakes at their line, a part's turn with its block, both meshers' lists equal, the slots (a door pressed twice, a chunk unloaded, more than there are, a mesh made before the change), the shader's constants against the Rust ones, the packed vertex there and back. The survival pack's door is checked to swing from its closed collision to its open one.
- By eye, on the real game: the owner's review of the door, the slime's core and the lever.
- To look at again: a frame of a hall of moving blocks above that of the same hall still by more than its boxes' vertices (`fly-bench`); a pack that fills the 1,024 poses.

## Pros and cons of the options

### 1. In the chunk's mesh, placed by the vertex shader
- Good: the drivers above; culled, sorted and freed with the chunk.
- Bad: a vertex format with one more meaning; parts are boxes only.

### 2. An entity a block, instanced
- Good: any mesh; Bevy's own path, `MeshTag` made for it.
- Bad: tens of thousands of entities in a built-up view; a second material to keep like the terrain's; the translucent ones sorted apart from the chunk's.

### 3. A glTF model a block
- Good: any animation an artist can make in a modelling tool.
- Bad: the most costly by block, bones and players; no text file to override or check by field.

### 4. Meshing again
- Good: no shader work.
- Bad: a mesh a frame for each chunk with a door on its way; nothing may move for ever.

## Open points and references

- Sounds and particles at a motion's moment: with their systems, neither of which exists.
- The whole pose table sent at each frame, and a pack that fills the 1,024 poses: open until `fly-bench` compares a hall of moving blocks with the same hall still.
- Collision that follows a part (a drawbridge, a platform): another decision, in the simulation.
  - Recommendation of 2026-12-25: never by this table, which only clients have. A collision comes from the state, at once, as built. Minecraft does as much for its doors, and moves what it touches in few cases (a shulker box that opens pushes who is before it, [Shulker Box](https://minecraft.wiki/w/Shulker_Box)).
  - A platform is a body moved in the shared simulation and predicted: the same ADR as players carried by a push (ADR 0057).
- What others do: Hytale's blocks have a model and a clip by state ([block animations](https://support.curseforge.com/support/solutions/articles/9000273182-block-animations), [state changing](https://support.curseforge.com/support/solutions/articles/9000273181-block-state-changing)); OptiFine moves the parts of entity models by expressions ([CEM animation](https://optifine.readthedocs.io/cem_animation.html)); Bevy's [automatic instancing](https://bevy.org/examples/shaders/automatic-instancing/) is option 2. Expressions are left out: a closed list of motions has a known cost, as ADR 0058's actions do.
