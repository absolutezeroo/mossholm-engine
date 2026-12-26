---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (amended 2026-12-20, three times)
date: 2026-12-20
decision-makers: owner
consulted: Claude (research `reports/Block and dynamic light.md`, notes in `research_notes/Block and dynamic light/`)
---

# ADR-0042: Light is computed by the client from blocks, the server sends only the open sky

## Context and problem statement

Roadmap step B4 adds light: blocks that glow (torches, lanterns, a lit furnace), sky light (caves dark, a day cycle later) and a light the player holds. ADR 0033 already names light among the block components, and ADR 0021 puts emission under rendering and opacity under physics; nothing computes, stores or draws light today. Light is the classic source of voxel engine bugs (leaks at chunk borders, removal cascades, chunks drawn dark while their light is pending, relight storms), and at this project's scale a wrong owner costs either bandwidth for every player or server work against ADR 0029's cost model. The question is who computes light, from what, where it lives and how it is drawn.

The owner chose on 2026-12-20: **colored light** from the start, **smooth** light, a held light that is **purely visual** (the local player first, remote players with the held items of I3/I4), and a lit edit's **neighbour chunks may relight a frame or two late**.

## Decision drivers

- ADR 0029: the server's cost follows player activity; no server rule reads light today.
- Exactness: no leak at a chunk border, no dependence on the order chunks arrive in, nothing to undo when a light goes out (the hard part of colored light).
- The client's view (about ±128 blocks of a world 1,024 high) cannot see whether a column is open to the sky.
- Frame time: the frame of an edit stays bounded; meshes keep merging where light is even.
- One testable rule, shared by the client now and by the server when a rule first needs light.

## Considered options

1. **Client computes light statelessly in the mesh task; the server sends an open-sky mask per chunk.**
2. **Server computes and stores light per chunk and sends it** (Minecraft, Luanti).
3. **Client stores light per chunk and propagates it incrementally** (Starlight's design on the client).
4. **Bevy point lights per emitter.**

## Decision

Chosen option: **1**, because a light of level 15 reaches at most 14 cells, less than half a 32-block chunk, and the mesher already waits for a chunk's 26 neighbours: the exact light of a chunk is a pure function of blocks the client already holds, computed from scratch, so leaks, removal and arrival order cannot go wrong. The server pays nothing for block light and sends only what the client cannot see.

> Summary: in the context of block, sky and held light for a server of up to 1,000 players, facing the classic light engine bugs and a client that sees only part of each column, we choose a pure light function run by the client in its mesh task, with the open sky sent by the server, to get exact light at no server cost, accepting a light computation repeated by neighbouring mesh jobs, a fifth vertex attribute, and a protocol and content hash change.

### The rule

- **Channels**: block light in three channels (red, green, blue), each a level 0 to 15, and sky light, a level 0 to 15, kept apart. Each channel spreads on its own: a cell takes the largest of its neighbours' level minus one minus its own attenuation, a source its emission. Combined per channel by maximum, so a red and a blue torch make magenta where both reach. Sky light falls straight down without loss through cells that let it pass, then spreads like block light.
- **Passing a face**: light crosses from a cell to its neighbour unless one of them occludes the shared face (the per-face `occludes` bits the meshers use, mixed cells as their parts together), never the `OPAQUE` flag: a bottom slab passes light sideways and up, a stair through its open quarter, fences and walls fully.
- **Content** (engine vocabulary, ADR 0039; which block glows is game data): `light(level: 0..=15, color: (r, g, b))` per state (a lit furnace through its permutation, the color optional, white by default), compiled into each channel's emission; `attenuation(...)` for leaves, water, tinted glass, later. An unknown id or a placeholder emits nothing and blocks all light. A glowing face (a flame) is an appearance flag, drawn unshaded. Compiled per state into the type (`BlockTypeDef::light`, read per id by `BlockRegistry::emission`), carried by the snapshot and the content hash (folded into the unreleased layout as ADR 0041's bytes were, `CONTENT_HASH_VERSION` unchanged while unreleased; implementation note of step L2).
- **One function**: pure, integer, without Bevy, in `game_voxel`: the light of a region from its blocks, an "unknown" cell distinct from air (a missing neighbour is never air for light), below the world dark, above it open sky. It is the test oracle, the client's computation, and the server's when a rule first needs light (computed on demand around the cell, never stored, ADR 0029 and ADR 0038's "chunk loaded" trigger).

### Who and where

- **Client**: the mesh task computes the light of the region around the chunk (the chunk and 16 cells beyond each face, all inside the 27 chunks it holds) and bakes it into the vertices. Nothing is stored beyond what a display cache near the player needs (characters lit at their cell), sparse. Light is never persisted.
- **Server**: computes no light. It sends, with each `ChunkData`, an **open-sky mask** (32 × 32 bits: sky reaches this chunk's top face at this column; one byte when uniform), and a sky update to the clients holding a column whose top changed above their view. The column tops come from the generator's column heights plus a per-chunk summary of edited columns kept with the chunk (the exact storage is decided at step L5, with the persistence review). Folded into the unreleased protocol version 14 if it is still unreleased then, else version + 1, with changelog and golden.
- **Held light**: not in the light grid. A small uniform array of lights (at most 8: position, color, radius) evaluated per fragment by `toon_shade`; the local player's from the emission of what it holds (the selected block until items exist). Remote players' with the replicated held item (I3/I4). Never an input of a server rule.

### Drawing

- **Smooth**: each vertex carries the average of the light of the cells in front of its corner, as AO does, per channel. The quad's diagonal follows the combined brightness times AO.
- **Vertex**: a fifth attribute, `Unorm8x4` (red, green, blue, sky), so 28 bytes per vertex (+16.7 %, superseding the 24-byte layout of ADR 0022's amendment of 2026-12-09). Bevy's mesh vertex shader forwards no such attribute: the terrain gets its own vertex shader (`MaterialExtension::vertex_shader`) and adds the attribute to the main pass's layout in `specialize`, leaving Bevy's prepass and shadow shaders unchanged (both verified in the Bevy 0.20.1 sources, `bevy_pbr` `extended_material.rs` and `prepass/mod.rs`; to be proved on the running client at step L4).
- **Greedy meshing**: faces merge only when their four corners' light are equal too; the greedy-equals-naive proof extends to light.
- **Shading**: `toon_shade` combines block light (color) and sky light through a ramp in `ToonLook`, before the toon bands; sky light also scales the ambient and sun terms (a cave is dark), and the day cycle is later one uniform on the sky channel (no relight, no traffic).
- **Edits**: the edited chunk is remeshed in its frame, its light computed in the same job; the neighbour chunks whose light changed are queued on the asynchronous meshing queue, keeping their old mesh meanwhile (a `client.ron` tunable may make them synchronous).

### Consequences

- Positive: no server cost for block light; no light state to keep consistent, persist, migrate or repair after a content removal (ADR 0037); colored light without a removal algorithm; one oracle for every test.
- Negative: a chunk's light is computed again by each neighbouring mesh job that reaches it; 4 more bytes per vertex; meshes merge less where light varies; a lit edit can change up to 8 chunks' meshes instead of 1; a light-blocking edit at a column top costs the server a sky update to the clients holding the column below.
- What changes for agents or the code: `game_voxel` (the light function, the column, the meshers' light), `game_content` (components, snapshot, hash, report), `game_client` (mesh task, vertex layout and shader, toon ramp, held light), `game_protocol` / `game_server` (open-sky mask and update). INV to add: "light is derived, never stored on disk or sent except the open sky".

### Confirmation

- A proptest: the light the mesh task bakes equals the oracle over the same region, on random neighbourhoods with negative coordinates; greedy equals naive with random emitters; arrival order never changes a mesh.
- **Measurement that revisits the decision**: at step L3, the region light on the bench fixtures plus a torch-dense one. If it more than doubles the median mesh job (today 0.36 to 1.76 ms in release on the `greedy` bench, the checkerboard 15 ms aside), the client keeps per-chunk sparse light instead (option 3), proven equal to the oracle, before L4.
- `fly-bench` p95/p99 frame time and vertex memory with light on and off before L4 is merged.

## Pros and cons of the options

### 1. Client, stateless, open-sky mask from the server
- Pro: exact by construction; nothing stored; no server cost; colored light costs computation only.
- Con: repeated computation; sky needs the server's mask and its edit summary.

### 2. Server computes, stores and sends
- Pro: one authority, light ready for server rules.
- Con: server work and memory per loaded chunk (against ADR 0029), 32 KiB of light per chunk for two channels, about 900 MiB for a radius-32 view on the client and bandwidth to every player, a format to persist and migrate (Minecraft relit every world on its 1.14.2 change).

### 3. Client stores and propagates incrementally
- Pro: each chunk computed once; the fastest relight (Starlight: 12 to 37 times faster edits than the old engine).
- Con: state to keep consistent across borders, unloads and removals, the source of the classic bugs; colored removal is hard. Kept as the fallback the measurement may require, proven against the oracle.

### 4. Bevy point lights per emitter
- Pro: no meshing change.
- Con: cost per fragment grows with overlapping lights, unshadowed lights shine through walls, 204 lights per view on WebGL 2; no sky light. Kept only for the held light's idea (a uniform array instead).

## Open points and references

- Steps: L0 (done: Bevy hooks verified, mesher baseline), L1 this ADR, L2 content, L3 light function and its measurement, L4 client block light, L5 open sky (server and protocol), L6 the local held light, L7 later (remote held light, day cycle, server light on demand).
- Open: whether sky light loses a level through leaves and water (Minecraft Java does), decided when those blocks exist; the per-chunk edited-columns summary (L5).
- Research: `reports/Block and dynamic light.md`; ADR 0021, 0022, 0029, 0033, 0034, 0038, 0039.

## Amendment (2026-12-20): the client keeps light per chunk

Accepted by the owner on 2026-12-20, after step L3's measurement, the case this ADR's Confirmation names. `flood_light` over
the 64³ region a mesh job would light (`benches/light.rs`, release): 2.6 ms in sealed caves,
11.4 ms on a surface with 20 torches, 19.5 ms in open air with 100, 21 ms under an open sky,
against 0.36 to 1.76 ms for the mesh job itself (`benches/greedy.rs`): far past "more than
doubles". The cause is structural, not a slow loop: each job lights 8 times its chunk's volume,
and each chunk is lit again by each neighbour's job. So the client keeps option 3: light computed
once per chunk and kept, changed only where blocks change. Everything else stands: the rule, the
channels and colours, the content, the open-sky mask from the server, the held light, the drawing.

- **One engine, on the client**: a `LightWorld` (pure, in `game_voxel`, beside `flood_light`)
  holds the light of every loaded chunk and changes it on three events: a chunk **arrives** (its
  emitters flood out, and its neighbours' border light floods in), a cell **changes** (an edit,
  a `BlockChanged`, a prediction or its rollback: the light that came through the old cell is
  removed and the region refilled from what still lights it, then the new cell's own light
  floods out: Starlight's decrease then increase), a chunk **leaves** (its light is dropped; a
  neighbour keeps the light it received, as a chunk keeps blocks it saw). A chunk not loaded is
  `LightCell::BLOCKING`: light never comes from the unknown, and it flows in when the chunk
  arrives.
- **Exact by proof, not by hope**: after any sequence of arrivals, changes and departures, the
  stored light of every chunk whose 26 neighbours are loaded equals `flood_light` over the loaded
  chunks around it (a proptest over random sequences, the oracle unchanged, plus the audit's
  F06 scenes: two overlapping lights, one removed exactly on a chunk border). Light depends only
  on the blocks loaded, never on the order of the events.
- **Storage, sparse**: per chunk and channel, either one level for the whole chunk (a chunk all
  dark, or all at 15 under an open sky) or 32³ nibbles (16 KiB). A chunk deep underground with no
  lamp costs a few bytes; a surface chunk 16 KiB of sky; a lit room 64 KiB. Never persisted,
  never sent. Shared with the mesh tasks as the blocks are (`Arc`, copied on write while a task
  holds it).
- **Who runs it**: the client's main thread, in its own system after the world messages are
  applied, within a per-frame time budget (a `client.ron` tunable beside the meshing budgets);
  an arrival's flood that does not fit waits for the next frame. A chunk is meshed only once its
  light is current; the edited chunk's light is updated in the frame of the edit (it is
  remeshed then), and the other chunks whose light changed are queued for an asynchronous
  remesh keeping their old mesh (the owner's choice of 2026-12-20). A light change from a chunk
  two chunks away (a path around a wall) remeshes the chunks it reaches the same way.
- **Sky** needs step L5's open-sky mask; until then the engine runs the block channels only,
  and the shading keeps today's ambient.
- **Measured before L4 is merged**: the arrival flood per chunk (budget: a chunk's arrival
  light within its mesh job's time, on the `greedy` fixtures), an edit's update near a lamp and
  under an open sky, and the light memory at view distance 32 (`fly-bench`).

Considered and set aside: a faster stateless flood (column shortcuts, skipping dark channels)
would cut the constant, not the eightfold volume or the repetition by every neighbour; the
server's light (option 2) stays refused for the reasons above.

## Amendment (2026-12-20): the open sky, step L5

Accepted by the owner on 2026-12-20. What the server knows of the sky and how it reaches the client (the storage this ADR
left to L5).

- **A blocker** is a cell that hides its top or its bottom face (`occluded_faces`, mixed cells
  as their parts together): sky light cannot fall through it (a bottom slab stops it, a fence
  or glass does not). A chunk's **sky columns** are the 32 × 32 bits "this column holds a
  blocker in this chunk", computed from its blocks (a uniform chunk at once).
- **The open mask** of chunk C: the columns with no blocker in any chunk above C, up to the
  world's top. The server answers it from, for each chunk above: a loaded chunk's sky columns;
  a chunk never saved, the generator's column heights (`Column::height`, the top solid block,
  overhangs included: exact for generated terrain, every generated solid being a blocker
  today; trees and water, W5, must keep this true or be counted); a chunk saved but not
  loaded, its **stored sky columns**, kept only when they differ from the generator's.
- **Storage**: a table of stored sky columns per chunk (128 bytes), written in the tick's batch
  with the edit that changed them (one transaction, as the edits), deleted when a chunk's
  columns are the generator's again. Read off the tick by the acquire task, which computes the
  mask of the chunk it loads or generates from the stored rows above it (one indexed query of
  its chunk column), so the cached `ChunkData` carries it. Never a sweep: the cost follows
  edits and loads (ADR 0029).
- **Updates**: an edit that changes a chunk's sky columns changes the open mask of the loaded
  chunks below it in that chunk column (contiguous on the server for any held chunk); their
  cached message is updated and `WorldToClient::SkyChanged { pos, mask }` goes to the clients
  holding each (at most the layers below, per edit). Folded into protocol v14 while it is
  unreleased: `ChunkData` gains its mask (all open, all closed, or 128 bytes).
- **Client**: the sky channel's sources are the top cells of a held chunk whose chunk above is
  not held, in its open columns (a cell hiding its top face takes none); light at 15 falls
  without loss through the stack it holds, so its own predictions (a roof placed) darken at
  once, and a mask change or the chunk above arriving or leaving re-seeds that chunk (the
  engine's decrease then increase). The oracle floods from the same sources. The sky's light
  then dims the sun and ambient in the shader (caves dark); the day cycle is a uniform later.

## Amendment (2026-12-20): light through leaves, step W5

Accepted by the owner on 2026-12-20. The ADR left open "whether sky light loses a level through leaves"; the owner chose a fixed cap (2026-12-20, research `reports/Trees as world generation features.md`).

- A block type may declare **`sky_cap(level)`** (1 to 14, for all its states, root component list only; a component of the content preimage, so `CONTENT_HASH_VERSION` moves; wording made precise on 2026-12-20 after the T1 review: the code is per type, and the cap is independent of what the cell occludes, cutout leaves occluding nothing): sky light **entering** it is at most `level`, and sky light falling from one such cell into another below keeps its level (an even shade inside a canopy, whatever its depth, as Veloren's floor). Out of the canopy the usual rules apply (only 15 falls without loss; elsewhere one level less per step). Block light crosses it as it crosses air: a torch loses nothing more.
- The rule stays local to a pair of cells (`sent`), so the oracle (`flood_light`) and the per-chunk engine share it; the engine's column fill stops at a capped cell as at a blocker, and its upper bound for a downward step in the sky becomes the level itself.
- **Blockers** for the server's open sky stay "a cell that hides its top or bottom face": a capped cell hides none, so leaves are not blockers. The server predicts and stores only trunks and terrain; the client applies the cap inside the chunks it holds. A canopy above the client's held stack does not shade a column far below (a player about 128 blocks under a forest): accepted.
- The generator's `column_tops` returns the highest generated sky blocker per column (ADR 0015 amendment of 2026-12-20), so the prediction stays exact with trunks above the terrain.

## Amendment (2026-12-21, Proposed): the client's light runs on its own thread

**Why.** The per-chunk engine runs on the main thread (amendment of 2026-12-20, "Who runs it"). A chunk full of lamps costs 19 to 26 ms on one frame (bench `lamp_chunk_arrive`), 100 torches about 3 ms, and arrivals take most of the 2 ms arrival budget while streaming (`reports/Performance baseline.md`). A hostile server could send such chunks on purpose. The owner chose (2026-12-21) a dedicated thread over faster paths: no light work on the frame; the light of a placed block may land a frame or two after the block. Research: `research_notes/Light off the main thread/` (Minecraft's light executor, Starlight's single writer publishing immutable copies, Sodium and Veloren meshing only with current light and dropping stale results; our design note).

**Decision.**
- **One thread per session owns the light**: the `LightWorld`, a replica of the blocks (the main world's chunk `Arc`s, shared) and its own copy of the registry. Single writer, no lock; `game_voxel` is unchanged.
- **One ordered stream of events**, sent right after each write of the main world by one helper that writes and sends together: a chunk stored (`Arrive`, with its blocks, second layer and open mask), a mask changed (`SetSky`), a cell written (`Cell`: a server change, a prediction, a rollback), a chunk removed (`Leave`). The worker reads the old cell from its replica, so the rule "a chunk leaves the light before its blocks go" lives in the worker. Each event is numbered; the order is the main world's, never changed.
- **Results**: after each batch the worker publishes, for every chunk whose light changed, its new light as a shared immutable copy (or its removal), the meshes whose light changed, and the arrivals it processed, tagged with the last event number covered. The main thread keeps a read-only **mirror** of the published chunks, read by the meshes, the edits' remeshes and the characters' light, and applies results without ever waiting.
- **Meshing rule**: a chunk is queued for its first mesh only once its arrival's light is published (it was at its block insertion: a neighbour whose light was still in flight would have read dark), so a mesh is never built from light older than its blocks' arrival.
- **Edits**: the block shows in its own frame with the light the mirror holds; the edited chunks are marked urgent with the edit's event number, and when the result covering it arrives the urgent chunks whose light changed are remeshed together in that frame (no seam), the others asynchronously as before.
- **Bounds**: the main thread never blocks on the channel and no event is ever dropped (a lost event would leave light wrong for the session); while the backlog of events not yet covered exceeds a `client.ron` bound, the arrival inbox pauses, so the server's acknowledgement window slows its sending.
- **Lifecycle**: the thread starts when the session's registry is installed and stops on leaving it (a stop flag: it does not finish a dead session's backlog), never joined while the frame waits; a panic on the thread ends the session with a notice.
- **Tests stay deterministic**: the engine is a pure step (`apply` an event, `finish` a batch); headless tests run it inline in the frame, the game on its thread.

**Consequences.** The frame keeps only shared-pointer clones, one send per write and the mirror's updates; a lamp chunk no longer costs a frame. The price: a placed light shows a frame or two late, one more busy core beside the integrated server and the mesh pool (measured by a `fly-bench` comparison), and every future write of the client's world must go through the writing helper (the event per write is tested).

## Amendment (2026-12-23, Proposed): blocks that dampen block light, step K14

The rule above already has a cell lose "its own attenuation"; nothing gave it one, so a pane, a canopy or deep water let a lamp through as air does.

- A block state may declare **`dampens(level, red, green, blue)`**, each optional, 0 to 15: what it takes from the block light **entering** it, on top of the one level light loses from any cell to the next. `level` is for the three channels, a channel's own value takes its place, so a pane may let one colour through. Per state, so what closes may take more.
- **Not its own light, nor the sky's.** What a state emits leaves it whole; the sky keeps `sky_cap`, whose even shade was the owner's choice for canopies. Two ways for one channel would have to be ordered.
- **Only on entering**, so a cell counts once whichever way light crosses it, and two cells in a row take twice. In a cell of two parts, or holding a fluid, the most any of them takes in each channel.
- **One place**: the subtraction is in `sent`, the rule the flood, its oracle and the per-chunk engine share. The engine's shortcuts for block light only assume that a neighbour receives at most one level less, which stays true.
- **On the wire**: three bytes a state at the end of the type, or none (`CONTENT_HASH_VERSION` 13). `LightCell` grows from 5 to 8 bytes, read once per arriving chunk: `perf gate` before the merge.
- **First user**: the survival pack's water, which takes 2 from red and 1 from green.

## Amendment (2026-12-27, Proposed): the player may have a flat light, and a brighter dark

The owner asked for the options Minecraft has, smooth lighting off among them.

- **`meshing.smooth_light`**, on by default: the light of this ADR, unchanged. Off, each face has the light of the cell it looks into and no corner is darkened. The mesher does it, not the shader: faces whose corners alone differed merge, so a small graphics card has fewer triangles to draw and less to keep. Every chunk drawn is meshed again when it changes, in the background.
- **`video.brightness`**, 0 by default: the light of a surface is lifted, the darkest most and full light not at all, once the brighter of the sky and the blocks is taken. A night or a cave is then as bright as the player wants, which this ADR never forbade: the client has the light of every block it was sent, and a server that wants a secret kept does not send it.
- Rejected: a flat light in the shader (the triangles stay); a level between the two, as Minecraft once had (one more look to keep right, for no gain in triangles).
