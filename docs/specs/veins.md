# Veins: how to write them

What is mined lies in the rock in veins. The owner asked for them on 2026-12-27, so that a player goes from the first
tree to gold and signals without `/give`. Everything about them is in a file: `veins` in the game pack's `worldgen.ron`,
and in the fragments of other packs. The engine knows no ore: a vein is a block laid in others.

## One kind of vein

```ron
veins: [
    (
        salt: "ns:metal_veins",      // its name: changing it moves every vein
        block: "ns:metal_in_rock",   // what it is made of
        into: ["ns:rock"],           // what it takes the place of; left out, any rock that has it
        cell: 32,                    // each cube of 32 blocks a side tries one: 16, 32, 64 or 128
        chance: 0.6,                 // how often, where the share below is 1
        heights: level([(at: -240, share: 0.0), (at: -60, share: 1.0), (at: 40, share: 0.0)]),
        length: (min: 6, max: 14),   // from end to end; 0 for a lump
        radius: (min: 1.0, max: 2.5),
        taper: 0.6,                  // ends: 0 as thick as the middle, 1 a point
        rise: 1.0,                   // the steepest slope, blocks up for each block across
        y_scale: 1.0,                // 2: half as thick up and down, a flat seam; below 1: a tall one
        fill: 1.0,                   // the share of its blocks that are there; less leaves rock in it
        region: Some((noise: (...), threshold: 0.25)), // only in some regions, as large as its `period`
        biomes: ["ns:dry"],          // only under these
        where: Some("ns:field"),     // only where a field is above 0: a country of rock, `province(..)`
        shells: [(block: "ns:crust", thick: 1.0)], // around `block`, from the outside in, at most 4
        hollow: Some((               // air in the middle, `block` being a wall around it
            lining: 1.2,             // how thick that wall is
            floor: Some((block: "ns:sprout", chance: 0.3)), // what stands on the floor inside
        )),
    ),
],
```

`salt`, `block`, `cell`, `chance`, `heights`, `length` and `radius` are asked for; the others may be left out.

- **`level`** counts heights of the world, **`depth`** blocks under the ground above: the same in a mountain and a plain.
  The share goes in a straight line between two points; beyond the ends, it is theirs.
- **Order**: kinds are laid in the order of the file. To lie inside another, a later one names that one's block in
  `into`: a rare heart in a common lode.
- **Shells** take their part of `radius`, and are whole whatever `fill` is. They are the same block in every rock.
- **Hollow**: the air opens nothing. Across chunks its wall closes it, whatever its shape. The cells where air would be wrong
  stay wall: under the ground of their block column (its sand would fall, its water would run in), over the air of a cave, and under it
  or under what lies on its floor (one or the other would fall). A cliff may cut one open from its side. A cave so cuts one open from its sides alone. None is where a pool of the caves may be, if that pool is told to be there (`where`). Lay them first: what was laid before
  stays in the middle of the air.
- **Another rock**: a list in `into` takes them all with the same block. What an ore looks like in a rock is said by the rock,
  once for every kind (`geology.rocks`, ADR 0110). Left out, `into` is every rock; some of them by a tag is not said yet (`MS-44`).

## From another pack

A `world/worldgen/*.ron` fragment has its own `veins`: new ones are added after those already there, one with the salt of a kind
already there replaces it, and `disable: ["ns:metal_veins"]` removes it.

## What is refused at load

An unknown block or biome; a block that is not a full solid cube or needs a support; a salt used twice; numbers out of
bounds; a vein that reaches more than 32 blocks from its middle; shells and a lining that leave nothing of its radius; a hollow one with a `fill`; more than 64 kinds, or more than 1,000,000 blocks looked at
in a chunk on average for all of them (the survival pack: about 45,000).

## What was thought of

| Question | Answer |
|---|---|
| A vein across two chunks | Each chunk draws it whole and writes its own cells: no seam, whatever the order |
| Caves | Laid after them: a vein shows in a wall, and never fills a cave or a tunnel |
| Pools and the sea | A full cube takes the place of a full cube: what holds the fluid still does. A hollow is under the seal of its column, and away from every pool |
| Trees, plants, the far view, the sky | The top block of a column always stays, so the land from above is the same |
| The floor of the world | Its block is not in `into`: it stays whole |
| Worlds already made | They keep the settings they were created with, so they have none: only new worlds do |
| `GENERATOR_VERSION` | Not raised: settings without `veins` give the same chunks |
| Cost | A chunk no vein reaches stays uniform; one with some in plain rock reads no noise |

## The survival pack's

| Kind | Where | For |
|---|---|---|
| Coal | from y -160 up, most from -50 to 70, still in the hills | torches, the furnace |
| Copper | -200 to 100, most from -80 to 10 | signals, tools |
| Iron | everywhere, most around -140, some again in the mountains | tools, buckets, pistons |
| Gold | below -70, most around -260, by the lava | fine signals, fast tools |
| Desert gold | 4 to 110 blocks under a desert | a reason to go there |
| Great lodes of iron, of copper | some regions a thousand blocks wide | a camp and a long mine |

The amounts were set with a Python copy of the generator (`veins` only, no caves), seed 42, for a chunk column of 32 × 32
blocks from floor to sky, the parts above the ground included: 8 veins of coal, 6 of copper, 10 of iron, 4 or 5 of gold,
about 85, 73, 59 and 22 blocks each in the middle of the range. The owner judges them in play
(`docs/OWNER_CHECKS.md`).

## Later

- Signs at the surface of what lies under it.
