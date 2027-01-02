---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2027-01-02
decision-makers: the owner
consulted: none
---

# ADR-0110: Rock lies in provinces apart from the surface, in flat layers between upright borders

## Context and problem statement

Under the whole land there was one block, `default_block`: a cliff was grey everywhere, and one dug the same hole in a desert and under a forest. The owner asked for a regional underground that is no copy of the
biomes above it (`docs/specs/geography.md`, delivery 3). How is the rock of a place told, when a chunk of a single block is what keeps memory, saves and the network small?

## Decision drivers

- A chunk of one rock stays uniform: 57 % of them were, and each that is no longer so costs about 4 KB in memory.
- A column alone (a far tile, what stands on the ground) and its chunk give the same rock, whoever asks first.
- Packs write it: how many countries, of which rocks, how thick, what an ore is in each (INV-16).
- Worlds already made keep their land to the byte.

## Considered options

1. **Provinces on two fields of their own, each a pile of layers by height lifted by a fold.**
2. Rocks chosen by the biome above.
3. Strata as 3D noise, or provinces whose borders lean.
4. One block as before, and more blocks strewn by features.

## Decision

Chosen: **1**.

> Summary: in the context of a land that is the same under every region, facing chunks that are cheap only while they are one block, we choose provinces read from two fields of the place alone, with layers of a
> given height and upright borders, accepting that two countries meet along a straight wall.

1. `geology` names two fields (`axes`), which read the place alone: no biome, no course. A province has a box on them, and the land nearest to it. So no province is the business of one biome, and the surface may read it
   (`province(..)`, above 0 inside) without going round.
2. A province is a pile of layers by height of the world, all lifted by one slow `fold`. Two provinces meet along an upright face.
3. The fields are read at the corners of squares of 16 blocks, aligned on the world, and straight between: nine places for a chunk column. Whatever else asks where it is under the ground (`where` of a kind of cave, of a
   pool) is read the same way.
4. The word `"rock"`, where a ground is named, is the rock of the place.
5. What a vein's block is in a rock is said by the rock (`rocks: [(block, veins)]`), once for every kind of vein.
6. A vein may be hollow. Its air is closed by its own shape alone, and stays wall near the ground, near a fluid, over and under the air of a cave: no chunk asks another what is there.
7. Without `geology`, nothing of it runs and every byte is as it was.

### Consequences

- Positive: +4.8 % of compressed bytes for a fresh view (2.6 to 7.5 % by place, for a stop rule at 25 %), caves, geodes and springs included (2027-01-02).
- Negative: a chunk takes longer, 7 to 21 % by the benches, 13 % over the census, measured on a busy machine: an upper bound more than a figure. All are within `perf gate`.
- Positive: limestone caves, veins that are at home in one country, geodes and hot springs all ask the same two fields.
- Negative: borders are upright walls one sees in a cliff. A slanted one would cross many more chunks.
- Negative: a chunk that holds several rocks is no longer uniform, wherever a layer ends: layers must be few and thick under the ground.
- Negative: where a field changes within 16 blocks, it is blurred.
- In the code: `game_worldgen::rocks` says the rock; nothing else writes `default_block` in the land. A mechanism that opens air under the ground answers what `veins::Over` answers.

### What packs and scripts can do with it

- `.ron`: the axes, the fold, the provinces and their layers, what each vein becomes in each rock, where a vein, a kind of cave, a pool, a cave biome is; shells, and what stands in a hollow.
- Other packs: add a province, which takes its land from its neighbours, replace one or take it away by name, and add to what a rock says of veins. What the game names by a province must be taken away or written over with it: the land is
  refused otherwise, by name. Example: `content/examples_land/world/worldgen/red_rock.ron`.
- Luau: nothing; the land is a pure function of the seed (ADR 0015). Which province a place is in is not told to scripts (`MS-42`).

### Confirmation

`src/rocks/tests.rs` (each province and layer against its definition, a column alone against its chunk, uniform chunks proved), `tests/rocks.rs` (the shipped countries), the sixth frozen world
(`tests/data/worldgen_rocks.ron`). To look at again if a fresh view costs a quarter more than before the geology (`worldmap --census`).

## Pros and cons of the options

### Rocks by the biome above
- Pro: nothing new to read.
- Con: the underground says nothing the surface did not; every border of a biome, which wanders at the scale of blocks, cuts chunks from top to bottom.

### 3D strata, leaning borders
- Pro: closer to a real section of the ground.
- Con: almost no chunk stays uniform, and 3D noise for all the rock there is, most of it never seen.

### One block, others strewn
- Pro: the cheapest.
- Con: patches, not countries: a cliff shows no layer, and nothing else can ask where it is.

## Open points and references

- Provinces from plates (`docs/specs/geography.md`, "Later"): a producer of the two fields, nothing here changes.
- To confirm by the owner: the look of an upright border in a cliff (`docs/OWNER_CHECKS.md`, 3h).
- Amends nothing of ADR 0015: fields, determinism and frozen settings are its own.
