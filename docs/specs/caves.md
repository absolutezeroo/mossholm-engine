# Caves: plan

The cave system of the roadmap's Caves row, delegated by the owner on 2026-12-20 ("de belles grottes propres avec des grandes cavités, des spaghetti, des stalagmites et stalactites, des biomes de grottes, un vrai système de grotte entièrement modulable avec de la configuration"). The reasoning, sources and alternatives are in `reports/Cave biomes and speleothems.md` (building on `reports/Voxel cave generation.md`); the format and its rules are ADR 0015's caves amendment (Proposed). This file is the plan the steps follow.

## Decisions

Taken by default (the report's A1 to A14), each revisable by the owner:

- Noise kinds on the generator's 4×8×4 lattice: `tunnels` and `noodles` (two ridged noises combined per voxel, `max(|a|, |b|) < width`), `chambers` and `pillars` (one interpolated noise each, compared per voxel), a 2D region mask. No worms, no carvers; canyons later as a pulled graph.
- A closed set of engine kinds with bounded parameters in an optional `caves` section of `worldgen.ron`; validation lists every error.
- Carve after stratification; caves sealed from above (below each column's own density band minus a clearance of 8); bottom −256 by default; cliff-side openings accepted.
- A per-chunk cave lattice with a one-node ring; uniform-stone exits become proofs (band, region mask, corner hull of the stored nodes).
- `GENERATOR_VERSION` unchanged; a third frozen settings file with cave goldens.
- Decorations read only the carved field: per-cell covers and scatters, vertical columns (speleothems) inside one block column, lateral formations through the trees' pull; features write only into terrain air.
- Cave biomes: nearest point over (depth below `Column::height`, temperature, humidity) among the biomes whose hard depth window holds the cell, else the plain cave; hashed dithering of borders.
- Speleothems: one block type per material with `half`, four tapering parts on the 1/16 grid, a centred 4×4 support need; no growth, no tip damage.
- Bounds: `MAX_CAVE_TERMS` 8, `MAX_CAVE_BIOMES` 16, 16 decorations per biome, vertical reach 16 (hard cap 32), a work budget per chunk column, an emitter budget per chunk.

Taken on the owner's behalf with the report's recommendation (the report's O-list; the owner may overturn them):

- Speleothem thickness **derived** from the ±Y neighbours (a vertical connection component, ADR 0034 amendment drafted at C7), never stored (audit D04-2).
- First cave biomes: mossy, dripstone, crystal. Speleothems in dripstone in the dripstone biome, host rock elsewhere.
- Provisional soft textures and glow colours until the owner paints them.
- The shipped pack enables caves after C6 (shapes and biomes together); existing worlds are refused, as with trees (owner, 2026-12-20: unpublished).
- No speleothem growth; vertical entrances sparse and sited (C10); canyons rare, after entrances; glowing plants wait for G4.

Left to the owner: the density budget once C0 measures the baseline, the look (slices and a flight at C4 and C6), the darkness floor and underground fog.

Since 2027-01-02 (`docs/specs/geography-3-regional-underground.md`, ADR 0110), what is in the caves is told where: `where` on each term and each family of pools, a field above 0; `also` on
the region, a field that opens caves where its noise does not; `within` and `provinces` on a cave biome, those that say so before the others. The fields are read at the corners of squares of 16 blocks as the rocks are, so a block column
has one answer whoever asks: at the edge of their place pools stay held by rock. A term that is nowhere in a chunk costs nothing in it.

## Steps

Each step: failure modes written as tests first, mutation checks on new rules, measurements before and after, docs (ADR, GLOSSARY, crate AGENTS, ROADMAP).

| Step | Content | Done when |
|---|---|---|
| C0 | `cave_census` example: uniform and paletted chunks per layer over an area, compressed sizes (histogram, p95), with the settings of a file; a `slice` layer in `worldmap` (a horizontal cut at a given y) | baseline numbers recorded in the ROADMAP |
| C1 | `CaveSettings` in `game_content`: band, region, terms, validation, canonical blocks, salts; frozen `worldgen_caves.ron` | one test per rule and path; old settings parse to no caves |
| C2 | the carving pass: generic lattice per salted noise, per-chunk cave lattice, carve after stratification, sealed band, `tunnels`; deep exits narrowed to the band | `GOLDEN` and `TREE_GOLDEN` unchanged; exits agree with the full fill over the band; tops unchanged; order and cache independence |
| C3 | proofs: corner-hull proof per kind, region mask | no chunk proved uniform holds cave air (proptest); every exit kind occurs; mutation checks |
| C4 | `chambers` (layer term, taper, floor), `noodles`, `pillars` | border triplets against a no-shortcut reference; slices and a flight shown to the owner |
| C5 | cave culling (P8): per-chunk face connectivity, client BFS | proptest against a flood fill; `fly-bench` above and below ground |
| C6 | cave biomes, covers, rock bands, `scatter`; the shipped pack enables caves | proof dilated by covers; supports over the cave band; generated glowing chunk bench |
| C7 | speleothems: derived thickness component, the speleothem family, `column` decorations with gap rules | vertical pull across chunk borders; a stalactite meets a stalagmite; breaking a segment drops the rest |
| C8 | lateral formations: stepped cones, crystal clusters | commutative merge; neighbour anchors bit-identical |
| C9 | glowing plants | after G4 |
| C10 | controlled entrances: sited sloped tubes, `breached` columns (done 2026-12-20) | sky prediction in the cave band; spawn never breached |
| C11 | canyons; flooded caves (done 2026-12-22 as water step W10a, `docs/specs/water.md`); ores (I1); graph caves (ADR 0016) | per feature |

## Targets (proposals; the owner confirms after C0)

| Metric | Target |
|---|---|
| Chunk outside the band or masked | unchanged (tens of ns) |
| Chunk in the band proved cave-free | ≤ 50 µs |
| Mixed cave chunk, warm | ≤ 0.5 ms |
| Cold chunk with caves and decorations | ≤ 6 ms |
| p95 compressed cave chunk | < 4,062 B (SQLite overflow) |
| Generated glowing chunk arrival (client) | ≤ 1.1 ms typical |
| Underground geometry culled | ≥ 50 % |
