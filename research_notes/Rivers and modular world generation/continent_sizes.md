# Continent sizes offered to the owner (step G1, 2026-12-23)

`worldmap --layer land` on the real generator, whole world at 64 blocks a pixel, seeds 42 and 7 (`continent_sizes.png`, seed 42; `continent_altitude.png`: C without and with the raised land). Settings only, nothing shipped changed. A sea is at least 1 km2 of water; the 2D surface is measured, not the exact tops.

| Option | `continentalness` period, octaves | Seas | Water in small ponds, % of the land's area | Distance from land to a sea, median / p90 (km) |
|---|---|---|---|---|
| Today | 1024, 3 | 494 / 512 | 22 / 23 | 0.19 / 0.57 |
| A | 4096, 4 | 77 / 81 | 3.0 | 0.39 / 0.91 |
| B | 8192, 5 | 31 / 35 | 3.3 | 0.72 / 1.70 |
| C | 16384, 5 | 19 / 14 | 3.5 | 1.40 / 3.31 |
| D | 32768, 6 | 9 / 7 | 3.7 | 2.73 / 6.69 |
| C, land not raised | 16384, 5 | 20 / 20 | 9.5 | 1.60 / 3.63 |

A to D use this `base_height`: (-1, -60), (-0.45, -40), (-0.15, -10), (-0.03, 3), (0.05, 14), (0.2, 34), (0.5, 54), (1, 70).

What stays: rough land near a coast still breaks into islets and ponds, because the relief is as strong there as inland. No setting can say "less relief near the sea" today; a field multiplying the relief by the distance inland can (step M1). The added octaves (up to 3) cost time per column, not measured.
