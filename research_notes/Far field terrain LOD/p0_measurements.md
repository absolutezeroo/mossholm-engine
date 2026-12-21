# Far view prototype P0: measurements

Run on 2026-12-21, release, the shipped `worldgen.ron`, seed 42, four tiles per level along +x from (0, 0), the owner's machine (`cargo run --release -p game_worldgen --example far_tiles -- --tiles 4 --levels 1,4`). A tile is 32 × 32 samples, a sample every 2^level blocks; "raw" is heights as `u16`, a palette of top blocks and one byte per sample.

| Level | Cell (blocks) | Path | Build ms per tile | Raw B | zstd 1 B | zstd 3 B | Quads per cell | Estimate vs exact height: mean, p95, max (blocks) |
|---|---|---|---|---|---|---|---|---|
| 1 | 2 | exact | 3.46 | 3,076 | 652 | 644 | 1.88 | |
| 1 | 2 | estimated | 0.31 | 3,076 | 634 | 615 | 1.84 | 0.7, 3, 6 |
| 2 | 4 | exact | 17.68 | 3,076 | 724 | 715 | 2.10 | |
| 2 | 4 | estimated | 0.32 | 3,076 | 727 | 718 | 2.08 | 0.4, 2, 6 |
| 3 | 8 | exact | 58.88 | 3,077 | 969 | 970 | 2.50 | |
| 3 | 8 | estimated | 0.31 | 3,078 | 1,015 | 1,007 | 2.50 | 1.0, 6, 20 |
| 4 | 16 | exact | 265.35 | 3,081 | 1,276 | 1,266 | 2.76 | |
| 4 | 16 | estimated | 0.32 | 3,079 | 1,260 | 1,241 | 2.76 | 1.0, 6, 18 |

`estimate`: 320 ns per sample on a fresh generator.

## What it decides

- **The estimated path is cheap at every level** (about 0.32 ms a tile, 1,024 samples, no cache touched) and lies within a block of the exact top on average (p95 2 to 6 blocks): it serves every level for untouched land. A full ring of about 1,400 tiles costs about 0.45 core-seconds, once per fresh area.
- **The exact path (`feature_tops` plus the generated chunk at each top) is affordable only at level 1** (3.5 ms a tile, 4 chunk columns): it is what shows trees. Its cost grows with the chunk columns a tile covers (265 ms at level 4). Decision: exact at level 1 (trees near, the report's "exact level 1"), estimated beyond (bare ground: no per-biome cover proxy in v1).
- **Bytes**: about 0.65 KB compressed near and 1.3 KB at level 4; zstd 3 gains under 3 % over level 1, so level 1. About 1.2 to 1.5 MB for a full join (1,200 to 1,400 tiles).
- **Quads**: 1.9 to 2.8 per cell with rows merged only in one direction (the side quads dominate as cells grow): about 2,000 to 2,800 quads a tile, so a full ring is about 3.5 M quads, 14 M vertices, near 250 MB with 12-byte vertices and `u32` indices; above the report's 110 to 135 MB estimate. Levers measured in L7: two-dimensional merging of the tops, sides merged along rows, and no tile under the full chunks.

## With the far view's mesher (stage L1, 2026-12-21)

`game_voxel::mesh_surface_tile` (tops merged in two dimensions, sides along rows, skirts at the tile's border), same tiles: 1.51 / 1.45 quads a cell at level 1 (exact / estimated), 1.77 / 1.73 at level 2, 2.35 at level 3, 2.81 / 2.80 at level 4 (the side quads dominate once samples are 8 to 16 blocks apart). For the rings of ADR 0046 (about 450 level 1 tiles, 340 level 2, 340 level 3, 90 level 4: about 1,220) that is about 2.4 M quads, 9.4 M vertices: about 113 MB of 12-byte vertices and 57 MB of `u32` indices, 170 MB, before leaving out the tiles under the full chunks. Within ADR 0046's 300 MB.
