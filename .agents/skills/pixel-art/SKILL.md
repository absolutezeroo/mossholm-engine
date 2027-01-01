---
name: pixel-art
description: Use when drawing or changing a texture or picture of a pack: an item icon, a tool, food, a block face, an ore, a GUI icon, or when a picture looks bad, noisy or out of place. Covers tools/pixel_art: shapes placed by hand in letter grids, shared ramps, materials, the review sheet, and the loop draw, look, mend that is required before install.
---

# Drawing a picture

Ours sit beside Faithful 32x's: they must not be told from them. The owner rejected pictures shaded by formula: every
pixel was computed, and nobody had looked at the result.

## The loop, never skipped

1. Draw it in a module of `tools/pixel_art/art/` and list it in its `PICTURES`, with 4 or 5 neighbours (`beside`).
2. `python tools/pixel_art/studio.py sheet NAME`, then **open `target/pixel_art/NAME.png` with Read**.
   - A block: 512 x 512, the 8 x 8 mosaic, the cube. An item: 512 x 512, its silhouette, without colour, in a slot
     beside its neighbours.
3. Write down what is wrong, at least one thing on the first sheet. Nothing measured means clean, not beautiful.
4. Mend the script and go back to 2. Two rounds at the least; none of the first drawings was good enough so far.
5. `studio.py install NAME --seen CODE --notes "..."`: the code is drawn on the sheet only, and changes with any pixel.
   The notes say what you saw and mended. Never read the code another way than by opening the sheet.
6. `studio.py check`, then show the owner a before and after: the last word is theirs.

## What to ask of the sheet

- **Silhouette**: is it known filled with white? If not, no shading will save it.
- **Small**: does it read in the slot of 36 pixels? Does it jump out beside its neighbours (too light, too large, too vivid)?
- **Without colour**: do the parts still come apart?
- **Mosaic**: squint. What does one count: a stain, a line, a bright pixel?

## Rules (measured on Faithful's pictures, and its guidelines)

- **Shape by hand**, in a grid of letters. Code may make a round bar or a line (`wood.shaft`, `metal.shaft`,
  `items.line`), never a whole silhouette, nor the tone of a pixel from its place.
- **Light from the upper left.** The outline is a dark tone of the material, never pure black: lighter towards the light
  (second tone), nearly black at the lower right (first tone).
- **4 to 16 colours**, 4 or 5 tones a material. Take `WOOD` and `IRON` as they are for what is of the same wood or iron;
  else `palette.ramp` (shadows turn to blue, lights to yellow).
- **Clusters, not pixels.** A lone pixel is a glint; more than 8 % are dirt. No texture by random noise, no regular dots.
- **Lines**: runs of one length, or that change by one (45 degrees, 1:2, 1:4). No doubled corner.
- **Not pillow shading** (light in the middle, dark all round), nor bands that follow the outline.
- **A block**: nothing stands out alone; what runs off one side comes back on the other.

## What each matter looks like (studied on 969 items and 923 blocks of Faithful and of its pack for mods)

Two tones that touch differ by about 0.12 of OKLCH lightness in an item, 0.05 in a block: a face as contrasted as an
item tires the eye once it covers a wall. Gems and ores alone go to 0.1.

- **Handle**: `wood.shaft`, the tones of the pack's own. A thin limb (a bow) is 3 pixels: lit edge, light in touches of
  2 or 3, dark edge. **String**: dark grey, never cream, or it is lost on a pale ground.
- **Metal item**: two planes, pale and dark, and a white ridge between them; the outline is its own grey.
- **Round thing** (fruit, ball): one patch of light of 3 to 6 pixels up on the left, never on the edge; 4 or 5 tones that
  bend with the form; at times a faint light low on the right.
- **Leather, cloth**: large plain masses of 4 tones, dark folds, next to no texture.
- **Gem**: flat facets, pale edges between them, white at the upper left, a small light back at the lower right.
- **Fish, meat**: fish have a dark back and a pale belly, an eye of 2 x 2 black with no white, scales as short strokes
  close to the flank, fins of another tone with rays. Cooked is the same drawing in browns, with marks of the grill.
- **Raw stone** (`stone.strata`): 4 tones, level strokes of 3 to 9 pixels. **Cobbles** (`stone.cobbles`): the shade runs
  into the joint (a joint drawn as a line makes marbles), shoulders, pits two pixels long; never a chequer.
- **Crystal block** (`crystal.bed`): points seen from above, large ones then small ones, four facets and two pale ridges.
- **Moss, litter** (`organic.clumps`): no bare ground, 2 to 6 pixels a clump, tones that alternate a warm and a cold hue.
- **Planks, logs**: strokes along the grain, twice as long as high; a joint is broken and has a pale line under it.

When in doubt, look before drawing: `studio.py sheet --file` on two or three of Faithful's pictures of the same matter
(the game pack holds many; the owner has the whole packs). Learn how they are made, then draw ours from nothing.

## The library

`palette` (ramps), `items` (grids, rods, lines), `wood`, `metal`, `stone`, `crystal`, `organic`, `clusters` and
`validation` (faults measured), `tiling` (a face that wraps, mosaic, seam), `preview` (the sheet), `studio` (the command).
`art/studies.py` holds one face of each block material to start from. A draft made by code may propose an outline; what
is kept is the grid, gone over by hand. A fault meant in one picture goes in its `excused`, with the reason beside it.
Any picture can be looked at: `studio.py sheet --file PNG --kind block --top PNG`.

Tests: `python -m unittest discover tools/pixel_art`. What each picture was seen to have is in `reviews.json`.
Never copy another pack's pixels; the credits of the pack name the script of each picture that is ours.
