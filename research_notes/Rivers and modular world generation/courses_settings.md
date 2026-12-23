# Watercourses on the maps (step R1, 2026-12-23)

`worldmap --layer courses` and `--report` on the real generator, seed 42, the whole world (`courses_whole_world.png`, 64 blocks a pixel) and 8.4 km around (5000, -7000) (`courses_close.png`, 6 blocks a pixel). The setting shipped is the third.

| `max_cut`, `catchment` | Length in all | Longest | Mouths, of 10 km² or more | Hollows | Largest hollow | Hollows' share of the land |
|---|---|---|---|---|---|---|
| 8 blocks, 0.5 km² | 1,290 km | 17.9 km | 320, 25 | 134 | 5.6 km² | 1.9 % |
| 12, 0.5 | 1,290 km | 17.9 km | 320, 25 | 26 | 3.7 km² | 0.8 % |
| **12, 0.25** | 1,879 km | 18.5 km | 488, 25 | 26 | 3.7 km² | 0.8 % |
| 16, 0.25 | 1,879 km | 18.5 km | 488, 25 | 13 | 1.7 km² | 0.4 % |

- The pass takes 0.5 to 0.6 s on one core (1,048,576 nodes, 64 blocks apart), nearly all of it reading the fields.
- 46 % of the reaches (64 to 90 blocks) step down by a block or more, 6.5 % by four or more, at most 11 in one reach.
- The land's 2D height is from 8 blocks under the level (1 % of the nodes) to 12 over it (99 %), 1 over it in the middle: courses need the land raised as well as cut.
- The world now ends in the sea (`continentalness` falls from 22,000 blocks from the middle): 63 % of the world is under the sea level, against 56 % with a sharper edge that cut the coasts straight.
