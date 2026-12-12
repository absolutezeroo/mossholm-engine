# Vegetation cards catalogue

Inventory of the plants of the QzForge resource packs (Cave, Desert, Forest, Jungle, Savanna,
"Complete" editions) kept for step G4 (plants as blocks), and how each one is prepared for the
biome tint (ADR 0019). Trees, rocks, props, buildings and mushrooms are out of scope: only plants.

Written 2026-12-12. Nothing from the packs is in the repository: this report holds names,
measurements and decisions only.

## Source and status

- The packs live outside the repository, on the owner's machine (`Desktop\Vegetations`, one
  folder per biome, three palettes each, `.glb`/`.gltf`/`.fbx`, PNG textures, `.blend` sources).
- Licence: QzForge standard asset licence. Clause 2d allows the assets only "as an integrated,
  non-extractable part of a finished Project (for example inside a compiled game build)"; clause
  3b forbids any form end users can extract (loose files, modding kits). Hence step **A6** of the
  roadmap (`core` embedded in the executable) comes before any of these cards ships; the files are
  never committed loose under `content/core/`, never sent over the network.

## What a card is

- 3 crossed vertical quads (6 triangles), alpha cutout (threshold 0.5), double sided, nearest
  filtering, no mipmaps (the packs' own import settings).
- The texture is a strip of **3 sprites side by side, one per quad** (for example
  `grass_tall`: 68 × 20 px, about 22 px per sprite).
- Density: about 13 to 15 px per block, close to the block textures. Sizes go up to about 1.5
  blocks wide and tall: whether a card is scaled into its block cell or may overhang is a G4
  decision.
- The pack's "Super Low Poly" cards have the same layout with a shared atlas; the standard ones
  are the reference here.

## Preparing for the biome tint ("grey" textures)

ADR 0019: a tinted block carries a **light neutral base** that the biome colour multiplies; the
channels are `grass`, `foliage`, `water`, `dry_foliage`. For the cards:

- **Tinted pixels** (stems, leaves, blades, dry grass) become grey: their linear luminance,
  normalised so the brightest tinted pixel sits at about 92 % white, so the value contrast of the
  original drawing is kept while the hue comes from the biome.
- **Kept pixels** (petals, wheat ears, reed heads, pampas plumes) keep their colour and are not
  tinted. ADR 0022 already tells the shader where the tint applies (a flag per face, an overlay
  layer); a card with kept pixels therefore needs either two layers (grey tinted base plus an
  untinted overlay) or a per-texel tint mask. To decide in G4's ADR.
- Classification used for this report (HSV on opaque pixels): hue 55° to 175° with saturation
  ≥ 0.15 is plant green; for dry grasses, hue 15° to 55° is tinted too; everything else (other
  hues, near-white) is kept. Checked by eye on a sample (original, grey, three biome tints): grass,
  ferns and dry grass take every tint cleanly; flowers keep their petals over tinted stems.
- Checked in 3D too (the real 6-triangle card meshes, rasterised with nearest sampling and alpha
  cutout, over a one-block ground, two yaw angles): the crossed quads read as a volume from every
  angle. The 3D check showed the band must reach **hue 200°**: the stems' blue-green shading
  (175° to 200°) otherwise stays untinted and shows as blue specks. The percentages below use the
  175° bound, so some "outside the band" shares (ferns) are that shading.
- **Modes** in the tables: *full* (the whole card is tinted), *split* (tinted plant parts, kept
  coloured parts, named in the notes).
- **Reference palette** per biome, for the kept colours and the value structure: Forest
  **Sunset** (Mesa has cyan wheat ears), Jungle **Rainforest**, Savanna **Golden**, Desert
  **Dune**, Cave **Amethyst**. The other palettes (Mesa, Pastel, Misty, Glow, Ember, Twilight,
  Canyon, Emerald, Magma) become unnecessary for tinted parts; the stylised ones (Glow, Ember,
  Twilight, Magma) could later serve special biomes.
- Percentages below: share of opaque pixels classified green / dry / other / near-white in the
  reference palette.

Proposed ids are provisional (`core:` namespace; a biome prefix only where two packs share a
name).

## Forest (26 cards, Sunset)

| Card | Size (px) | Proposed id | Channel | Mode | Notes |
|---|---|---|---|---|---|
| grass_tall | 68 × 20 | `core:grass_tall` | grass | full | 97 % green |
| grass_tuft | 40 × 11 | `core:grass_tuft` | grass | full | 100 % green |
| fern | 109 × 8 | `core:fern` | grass | full | 19 % outside the green band: check by eye |
| fern_bracken_a | 80 × 12 | `core:fern_bracken_a` | grass | full | |
| fern_bracken_b | 100 × 14 | `core:fern_bracken_b` | grass | full | |
| fern_bracken_c | 122 × 18 | `core:fern_bracken_c` | grass | full | |
| fern_maiden_a | 48 × 7 | `core:fern_maiden_a` | grass | full | |
| fern_maiden_b | 48 × 9 | `core:fern_maiden_b` | grass | full | |
| fern_maiden_c | 48 × 11 | `core:fern_maiden_c` | grass | full | 12 % outside the band: check |
| fern_sword_a | 78 × 7 | `core:fern_sword_a` | grass | full | about 16 % outside the band: check |
| fern_sword_b | 97 × 8 | `core:fern_sword_b` | grass | full | same |
| fern_sword_c | 126 × 9 | `core:fern_sword_c` | grass | full | same |
| flowers_blue | 44 × 10 | `core:flowers_blue` | grass | split | petals kept (47 %) |
| flowers_red | 44 × 10 | `core:flowers_red` | grass | split | petals kept (47 %) |
| flowers_violet | 44 × 10 | `core:flowers_violet` | grass | split | petals kept (47 %) |
| flowers_white | 44 × 10 | `core:flowers_white` | grass | split | white petals kept (47 %) |
| flowers_yellow | 44 × 10 | `core:flowers_yellow` | grass | split | petals kept (46 %) |
| grass_pampas_a | 55 × 14 | `core:grass_pampas_a` | grass | split | pale plumes kept (about 20 %) |
| grass_pampas_b | 68 × 20 | `core:grass_pampas_b` | grass | split | same |
| grass_pampas_c | 88 × 27 | `core:grass_pampas_c` | grass | split | same |
| grass_reed_a | 50 × 16 | `core:grass_reed_a` | grass | split | brown heads kept (about 18 %) |
| grass_reed_b | 50 × 22 | `core:grass_reed_b` | grass | split | same |
| grass_reed_c | 50 × 27 | `core:grass_reed_c` | grass | split | same |
| grass_wheat_a | 37 × 11 | `core:grass_wheat_a` | grass | split | ears kept (about 29 %) |
| grass_wheat_b | 47 × 14 | `core:grass_wheat_b` | grass | split | same |
| grass_wheat_c | 54 × 17 | `core:grass_wheat_c` | grass | split | same |

## Jungle (13 cards, Rainforest)

| Card | Size (px) | Proposed id | Channel | Mode | Notes |
|---|---|---|---|---|---|
| grass_jungle_a | 34 × 8 | `core:grass_jungle_a` | grass | full | 96 % green |
| grass_jungle_b | 51 × 13 | `core:grass_jungle_b` | grass | full | |
| grass_jungle_c | 82 × 19 | `core:grass_jungle_c` | grass | full | |
| fern_bracken_a | 85 × 12 | `core:jungle_fern_bracken_a` | grass | full | wider than the Forest one; with the tint, possibly a duplicate |
| fern_bracken_b | 108 × 15 | `core:jungle_fern_bracken_b` | grass | full | same |
| fern_bracken_c | 133 × 21 | `core:jungle_fern_bracken_c` | grass | full | same |
| fern_sword_a | 70 × 7 | `core:jungle_fern_sword_a` | grass | full | same |
| fern_sword_b | 97 × 8 | `core:jungle_fern_sword_b` | grass | full | same |
| fern_sword_c | 137 × 9 | `core:jungle_fern_sword_c` | grass | full | same |
| flowers_orchid | 44 × 10 | `core:flowers_orchid` | grass | split | petals kept |
| flowers_orchid_white | 44 × 10 | `core:flowers_orchid_white` | grass | split | petals kept |
| flowers_orchid_yellow | 44 × 10 | `core:flowers_orchid_yellow` | grass | split | yellow petals kept (fall in the dry band: mask by hand) |
| flowers_red | 44 × 10 | `core:jungle_flowers_red` | grass | split | petals kept |

## Savanna (15 cards, Golden)

| Card | Size (px) | Proposed id | Channel | Mode | Notes |
|---|---|---|---|---|---|
| grass_green_a | 31 × 7 | `core:grass_green_a` | grass | full | yellowish tips (18 %) tinted too |
| grass_green_b | 48 × 12 | `core:grass_green_b` | grass | full | same |
| grass_savanna_a | 34 × 8 | `core:grass_savanna_a` | dry_foliage | full | |
| grass_savanna_b | 51 × 13 | `core:grass_savanna_b` | dry_foliage | full | |
| grass_savanna_c | 79 × 18 | `core:grass_savanna_c` | dry_foliage | full | |
| grass_seed_a | 41 × 13 | `core:grass_seed_a` | dry_foliage | full | seed heads could become kept pixels: check |
| grass_seed_b | 53 × 17 | `core:grass_seed_b` | dry_foliage | full | same |
| grass_tall_a | 62 × 17 | `core:grass_tall_dry_a` | dry_foliage | full | renamed: `grass_tall` is the Forest card |
| grass_tall_b | 84 × 27 | `core:grass_tall_dry_b` | dry_foliage | full | |
| grass_tall_c | 111 × 34 | `core:grass_tall_dry_c` | dry_foliage | full | tallest card (about 2 blocks) |
| grass_reed | 50 × 19 | `core:grass_reed_dry` | dry_foliage | full | |
| flowers_orange | 44 × 10 | `core:flowers_orange` | grass | split | petals kept |
| flowers_purple | 44 × 10 | `core:flowers_purple` | grass | split | petals kept |
| flowers_white | 44 × 10 | `core:savanna_flowers_white` | grass | split | petals kept; duplicate of the Forest one? |
| flowers_yellow | 44 × 10 | `core:savanna_flowers_yellow` | grass | split | same |

## Desert (6 cards, Dune)

| Card | Size (px) | Proposed id | Channel | Mode | Notes |
|---|---|---|---|---|---|
| grass_desert_a | 34 × 8 | `core:grass_desert_a` | dry_foliage | full | 96 % dry |
| grass_desert_b | 51 × 13 | `core:grass_desert_b` | dry_foliage | full | |
| grass_desert_c | 57 × 15 | `core:grass_desert_c` | dry_foliage | full | 20 % near-white tips: tint or keep, by eye |
| flowers_desert | 44 × 10 | `core:flowers_desert` | grass | split | petals kept |
| flowers_desert_yellow | 44 × 10 | `core:flowers_desert_yellow` | grass | split | petals kept |
| flowers_poppy | 44 × 10 | `core:flowers_poppy` | grass | split | petals kept |

## Cave (5 cards, Amethyst)

| Card | Size (px) | Proposed id | Channel | Mode | Notes |
|---|---|---|---|---|---|
| grass_cave_a | 29 × 7 | `core:grass_cave_a` | grass | full | |
| grass_cave_b | 45 × 11 | `core:grass_cave_b` | grass | full | |
| fern_cave_a | 70 × 7 | `core:fern_cave_a` | grass | full | 15 % accent pixels: glowing tips? check |
| fern_cave_b | 97 × 8 | `core:fern_cave_b` | grass | full | same |
| flowers_glow | 44 × 10 | `core:flowers_glow` | grass | split | petals kept; emissive candidate (ADR 0022 stage G) |

Cave plants need underground biomes (or a fixed cave tint), which do not exist yet: they wait
for the Caves step.

## Totals

65 cards: 39 *full* (27 `grass`, 12 `dry_foliage`), 26 *split* (all `grass`). Possible duplicates once
tinted: the 6 Jungle ferns, Savanna `flowers_white` and `flowers_yellow`.

## Plants without a card (3D models only)

These exist only as smooth low-poly models, which do not match the voxel art direction. Options
per plant, decided later: remake as our own cards, remake as voxel models (after B3 shapes or a
model render kind), or drop.

- Forest (17): bush_a, bush_a_blossom, bush_a_crimson, bush_a_gold, bush_autumn, bush_berries,
  bush_boxwood_a to c, bush_hazel_a to c, bush_juniper_a to c, bush_tall, bush_tall_frost.
- Jungle (15): banana_a to c, bromeliad_a to c, elephant_ear_a to c, heliconia_a to c,
  monstera_a to c.
- Savanna (11): aloe_a to c, bush_a, bush_a_dry, bush_b, bush_c, bush_thorn_a and b,
  shrub_dry_a and b.
- Desert (18 plants + 20 cacti): agave_a to c, agave_b_blue, agave_c_blue, agave_bloom,
  ocotillo_a to c, sagebrush_a to c, tumbleweed_a to c, yucca_a to c; cactus_barrel_a to c and
  2 blooms, cactus_cholla_a to c, cactus_organ_a to c, cactus_pear_a to c and pear_b_blue,
  cactus_saguaro_a to c and 2 blooms.
- Cave (2): moss_a, moss_b.

## Open points for G4

1. Tint of split cards: two layers (grey base + untinted overlay) or a per-texel mask (ADR 0022).
2. Card size: scale into the block cell, or allow overhang up to about 2 blocks.
3. Ferns and pale tips flagged "check" above: masks validated by eye on the real texture, not by
   the hue rule alone.
4. Duplicates once tinted (Jungle ferns, Savanna flowers): keep or merge.
5. Producing the grey textures: a one-off conversion checked by eye, or an import step; either
   way the output is embedded with `core` (A6), never committed as loose files.
6. Final ids and names (provisional here).
