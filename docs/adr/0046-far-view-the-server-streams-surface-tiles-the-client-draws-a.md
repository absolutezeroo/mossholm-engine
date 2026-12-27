---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-21
decision-makers: the owner (delegated the far view on 2026-12-21: "je te laisse entièrement finir le LOD")
consulted: research `reports/Far field terrain LOD.md` (four notes in `research_notes/Far field terrain LOD/`), prototype P0 (`p0_measurements.md`)
---

# ADR-0046: Far view: the server streams surface tiles the client draws as scaled chunk meshes

## Context and problem statement

At view distance 32 the client holds 25 to 50 M vertices and the server streams and generates every chunk of a 32-chunk cylinder: the frame is CPU-bound and the near field alone fills a 4 GB card (`reports/Performance baseline.md`). The owner wants terrain visible to 2 to 4 km (64 to 128 chunks) with full chunks only within about 12, and **player builds and digging visible far away** (2026-12-21). ROADMAP P8 and ADR 0016 (step L1) planned "server heightfield tiles" for it. The questions: what the server sends, how it produces and updates it at a cost that follows players (ADR 0029, INV-30), and how the client draws it without a second rendering system.

## Decision drivers

- Authority and privacy: what is sent is what a modified client reads (INV-18); no x-ray of caves or buried bases.
- Server cost follows activity (ADR 0029): no generation of far chunks, no sweep over the world.
- Bytes per player and a global cap: 100 players with ease, 1,000 as the goal.
- One rendering path: the terrain's batching rules (one material, one vertex layout, the mesh slabs) stay.
- Measured, not estimated: prototype P0 gave the costs below.

## Considered options

1. **2.5D surface tiles** (heights and top blocks) from the generator, corrected by stored edited columns; drawn as scaled chunk meshes.
2. **Downsampled 3D voxel grids** (Voxy, Distant Horizons columns), meshed by the greedy mesher.
3. **The client keeps old chunks** (Bobby) or **builds its own LOD** from full chunks only.

## Decision

Chosen option: **1, surface tiles**, because only the surface is sent (no caves, no buried bases), untouched land costs one 2D noise sample per cell (P0: 320 ns, 0.32 ms a tile at every level), and a tile is meshed into the same 12-byte vertices at a 2^level scale, so the far view joins the terrain's batches.

- **Tiles.** A tile is 32 × 32 **samples** of a level L (1 to 4): a sample every 2^L blocks, so a tile spans 32 · 2^L blocks (2 × 2 chunk columns at level 1, 16 × 16 at level 4), keyed `(level, tile x, tile z)`, aligned on its span. A sample holds its top height and its top block id (the highest generated block, features included). The encoded tile is heights then a palette of blocks and one index per sample, zstd level 1 (P0: 0.65 to 1.3 KB). Engine words only: tile, sample, level, surface, top.
- **Rings.** Level 1 out to 24 chunks, level 2 to 48, level 3 to 96, level 4 to 128 (each ring from radius 0: the nearest level also covers the full chunks' disc, so streaming holes show land). The player's far view (chunks) cuts the rings; a server cap (`server.ron`) bounds it: 64 on a dedicated server until load-tested, 128 for the integrated server (the owner's defaults).
- **Production (the server, from the player's position only).** Untouched land: the generator, **exact at level 1** (`feature_tops` and the top block: trees near; P0 3.5 ms a tile), **estimated beyond** (2D surface and the biome's top block, no chunk column sampled, no cache touched: bare ground, within a block of the exact top on average). Edited land: a sample's column whose top an edit changed reads the **stored surface row** of that block column (a new `column_surface` table: sparse rows only where an edit made the top differ from the generator, written in the tick's batch like the open sky's `chunk_sky`, INV-31) or the loaded chunk. A coarser sample is its point's column, raised to the highest edited top inside its cell, so builds stay visible at every level and digs at the sample point show. Tiles are built off the tick on a pool of their own (one thread by default, `far_build_threads`; implementation note of L4: on the chunk generation pool, whose executor is one FIFO, queued tiles made the chunks around the players wait behind them) within a per-tick budget, kept in a bounded memory cache, never stored whole.
- **Updates.** An edit that changes a column's top marks the tiles containing it at every level dirty; dirty tiles are rebuilt after a coalescing delay (1 to 5 s) and pushed with a new revision to the players whose rings hold them. Bases built in the open are therefore visible to every player within 4 km within seconds; interiors and anything underground never are (accepted for v1; per-claim hiding later).
- **Protocol** (a format change: folded into the unreleased v14, as the project does until a release; `PROTOCOL_CHANGELOG.md`). A new reliable ordered `FarChannel`, lower priority than `World`, with `FarToClient { Tile { key, revision, payload }, TileUnload { key } }`; `ClientIntent` gains, at its end, `SetFarView { chunks }` (clamped and rate-limited like `SetViewDistance`) and `TileAck { count }`. The server alone chooses tiles (never a client-chosen key); tiles share the link's byte budget after full chunks, with their own window and a global cap. A client that never asks gets none (bots unchanged).
- **Client.** Tiles never enter `VoxelWorld` (no collision, no aiming, no light thread). A heightfield mesher in `game_voxel` turns a tile into quads in the 12-byte packed vertex, positions in sixteenths of a sample (exact heights up to level 4), one entity per vertical slice of 32 samples, the 2^L scale in its `Transform`; sky light 15, no block light, no AO, no random rotation. The far shader is a variant of the terrain shader with the same layout: it discards fragments inside chunks the client draws (a per-chunk drawn mask), and colours far samples by the block's average colour. The camera's far plane and the fog follow the far view.

> Summary: in the context of a voxel MMO that must show 2 to 4 km of terrain at a cost following its players, facing a near field that already fills the frame and the card, we choose server-chosen 2.5D surface tiles from the generator corrected by stored edited columns, drawn as scaled chunk meshes in the terrain's own vertex format, to show builds far away without leaking caves or generating far chunks, accepting no overhangs, arches or cave mouths in cliffs beyond the full chunks, bare ground beyond level 1, and bases visible from afar.

### Consequences

- Positive: full chunks drop from radius 32 to 12 (about a seventh of the chunks, bytes and vertices); sight extends 4 to 10 times; untouched far land costs about 0.45 core-seconds per fresh ring (P0); no x-ray.
- Negative: a second stream and channel to secure and test; a new table; a far shader variant (one more multi-draw); overhangs and canopy depth lost beyond the full chunks; P0 measured 1.9 to 2.8 quads a cell, so a full ring is near 250 MB of vertices before the levers of stage L7 (two-dimensional merging, no tile under full chunks).
- Code and agents: amendments to ADR 0014 (a second ring), ADR 0016 (the far view no longer waits for the global map), ADR 0022 (the far variant, scaled meshes); INV-18 names tiles; INV-31 names surface rows; new tunables in `server.ron` and `client.ron` (INV-22); stages in `docs/specs/far-view.md`.

### Confirmation

Tests per stage (`docs/specs/far-view.md`): tile codec round trip and arbitrary bytes, the mesher watertight and its quads within the slice, the exact path equal to a scan of generated chunks, the estimated path's error bounded, an edit updating a distant player's tile at every level, an idle world building nothing, the server choosing every tile (a hostile client's requests ignored), window and cap tests. Measured with `fly-bench` (radius 32 against 12 plus far 64 and 128) and the load test with tile-acking bots. Called into question if a ring costs more than 300 MB of video memory after L7's levers, more than 1 core-second per fresh join, or more than 50 KiB/s per flying player.

### Amendment (2026-12-25, with ADR 0076): what one walks through is no top

A sample's top is its highest block with a collision box, or a fluid (`game_voxel::is_seen_from_afar`), for the generator's tiles and for the edited columns alike. A plant or a web was a full cube of its colour from afar. The rows of `column_surface` written before keep their top until the column changes again.

## Pros and cons of the options

### 1. Surface tiles
- Pro: sends only what the sky sees; untouched land from 2D noise; edits stored sparsely; meshes in the terrain's format.
- Con: no overhangs or cave mouths far away; bare ground beyond level 1; a coarse sample can miss a thin build except where it raises the cell.

### 2. Downsampled 3D grids
- Pro: the better picture (overhangs, canopies with ground beneath).
- Con: a map of every cave and buried base within 4 km; needs every far chunk generated (about 55 s of CPU per new location, estimated); 3 to 5 times the bytes.

### 3. Client-kept or client-built LOD
- Pro: no server work.
- Con: shows only where the player has been, stale without the server (Bobby); breaks INV-18's "the client sees what the server streams" for anything it did not stream.

## Amendment (2026-12-25): features at every level, and fluids as they look near

The owner found the distance wrong in two ways: everything that stands on the ground stopped at 24 chunks, where level 1 ends, and fluids changed colour where the full chunks end.

- **Features beyond level 1.** The estimated path now shows them: for each sample it reads the features' grids around its block column (the hashes and choices of the generated ones) and looks the column up in what each program shows from above. "Bare ground beyond level 1" no longer holds, and the "per-biome cover proxy" of the open points is not needed. A tile stays a pure function of the seed; no chunk column is sampled and no cache filled. A sample is still one block column, never an average of its cell: the share of the ground covered is right at every level, and a level replaces another without anything moving.
- **Accepted differences.** A feature may stand a few blocks too high or too low on a slope, and one that the world refuses on a steep place may show.
- **Fluids.** What is drawn blended near is drawn opaque far away, over the block a tile tells under it (the amendment of 2026-12-26), else over one grey (`ShadingSettings::far_bottom`). At level 1 the surface lies where a source's does.

## Amendment (2026-12-26): what lies under a tile's tops

The owner asked for the second layer the open points kept: a shallow fluid lost its bottom where the full chunks end, and whatever hangs over the ground was drawn as a full column down to it.

- **The data** (`TILE_FORMAT_VERSION` 2, `PROTOCOL_VERSION` 29): each sample may name a block under its top (`game_voxel::Under`): the one seen through a fluid, or the ground under a top that hangs, with how many cells high the top is and how much air lies below it. Nothing told: a full column, as before. A sample still tells nothing of a cave: only what the sky's light or an eye above the ground reaches.
- **Fluids.** Every level tells the block of the bottom, not its depth: near, the sky's light under a fluid is the same at any depth (`sky_cap`), so the depth would change nothing. The far mesher writes the bottom's texture, tint and light where a fluid's top keeps its own light, always the open sky's: no vertex, no pass and no sorting more. What stands on the bottom is not shown.
- **What hangs.** Level 1 alone tells it, from the generated chunks. Past 24 chunks a full column is not told from what it stands for, and the ground under it would cost vertices.
- **Edits.** A sample whose top an edit changed tells nothing under it: a stored surface row holds the top alone. A build is a full column, a changed fluid lies over the grey. An edit lower than the top (a sea bottom dug, the space under a crown filled) changes no row: the tile goes on telling the ground as generated.
- **Accepted differences.** What stands between a crown and the ground (a lower crown) is not shown at level 1. A thin stem that an edit leaves as the top of its column is shown as a full block of itself, not as its cover.

## Amendment (2026-12-27, Proposed): no level under full chunks that hide it, exact tiles in parts

Measured in a flight at 32 chunks: 992 exact tiles took 12 s of the 14 s of the far view's thread, up to 33 ms each, for tiles no one saw. Level 1 ends at 24 chunks, under the full chunks.

- **A level whose whole ring lies under the drawn chunks is left out**, the next one covering its place. That is level 1 from a view distance of 31. What is seen past the chunks does not change; "streaming holes show land" still holds, one level coarser. This is a part of the lever kept for stage L7, "no tile under full chunks".
- **An exact tile is made in parts**, its thread and its place among the work behind the frame (ADR 0089) given back in between. One tile a thread is begun at a time.
- Rejected: leaving out the level 1 tiles one by one as the chunks reach them. With a small view they are already built and sent by then, and a coarser one would be built and sent again.

## Open points and references

- What an edited column holds under its top, if builds that hang look wrong; far lights at night (dark in v1).
- Underground: hide the far view below a margin if measured cheaper.
- `reports/Far field terrain LOD.md`; `research_notes/Far field terrain LOD/p0_measurements.md`; Distant Horizons and Voxy (ideas only, LGPL and all rights reserved), Veloren's LOD.
