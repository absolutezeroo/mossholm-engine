---
name: pixel-art
description: Use when drawing or changing a texture of a pack: an item, a tool, food, a block face, an ore, a GUI icon, an animal's or monster's coat (fur, wool, feathers, scales, markings), or when one looks bad or noisy. Covers tools/pixel_art and tools/creature_models: drawing by parts and curves, grids, shared ramps, materials, review sheets, the loop draw, look, mend required before install.
---

# Drawing a picture

Ours sit beside Faithful 32x's: they must not be told from them. The owner rejected pictures shaded by formula: every
pixel was computed, and nobody had looked at the result.

## The loop, never skipped

1. Draw it in a module of `tools/pixel_art/art/` and list it in its `PICTURES`, with 4 or 5 neighbours (`beside`).
2. `python tools/pixel_art/studio.py sheet NAME`, then **open `target/pixel_art/NAME.png` with Read**.
   - A block: the 8 x 8 mosaic turned and tinted as its block wears it, a small place (floor, wall, ceiling, corners, steps) with its
     neighbours, the same wall at 8 to 64 blocks, what is of its matter in the pack. Python draws it, not the game: say so.
     An item: 512 x 512, its silhouette, without colour, in a slot beside its neighbours.
3. Write down what is wrong, at least one thing on the first sheet. Nothing measured means clean, not beautiful.
   Write what you see ("three cracks make a diagonal on the mosaic"), never "clean and good". Never make up a fault either.
4. Mend the script and go back to 2. Two rounds at the least for a new picture (`--once "why"` for the rare first one that is right);
   `studio.py rounds NAME` shows them side by side: is the last one better?
5. `studio.py install NAME --seen CODE --notes "..."`: the code is drawn on the sheet only, and changes with any pixel.
   The notes say what you saw and mended, and answer each warning by its name. Never read the code another way than by opening the sheet.
   A family is looked at together: `studio.py together NAME...` has one code for all, and shows what the pack had; `install NAME...` takes it.
   A block texture is named in the pack's `CREDITS.md` by its whole file name, one by one: the CI looks for it (`dist --check`).
6. `studio.py check`, then show the owner a before and after: the last word is theirs.

## What to ask of the sheet

- **Silhouette**: is it known filled with white? If not, no shading will save it.
- **Small**: does it read in the slot of 36 pixels? Does it jump out beside its neighbours (too light, too large, too vivid)?
- **Without colour**: do the parts still come apart?
- **Mosaic**: squint. What does one count: a stain, a line, a bright pixel?
- **Beside what it takes the place of**, at the same size, ten times and not the mosaic alone: which would the owner keep? If it is the old one, say why in a
  sentence (volume? softness? contrast?) and begin again from that. Another drawing is not a better one.

## Rules (measured on Faithful's pictures, and its guidelines)

- **Choose how to draw** (next section): parts and curves for what has a structure or grows, a grid for what is a few pixels that must be right (an eye, a rune, a glint, a
  correction). A computed shape is not right because it was computed, nor a hand-drawn one because a hand did it: look.
- **Light from the upper left.** The outline is a dark tone of the material, never pure black: lighter towards the light
  (second tone), nearly black at the lower right (first tone).
- **4 to 16 colours**, 4 or 5 tones a material. Take `WOOD` and `IRON` as they are for what is of the same wood or iron;
  else `palette.ramp` (shadows turn to blue, lights to yellow).
- **Clusters, not pixels.** A lone pixel is a glint; more than 8 % are dirt. No texture by random noise, no regular dots.
- **Lines**: runs of one length, or that change by one (45 degrees, 1:2, 1:4). No doubled corner.
- **Not pillow shading** (light in the middle, dark all round), nor bands that follow the outline.
- **A block**: nothing stands out alone; what runs off one side comes back on the other.

## Drawing by parts (`tools/pixel_art/drawing/`)

Say what the thing is made of; draw each part on its layer; change one without the others. `art/drawn.py` holds an antler (a limb that forks) and an axe (handle, head, rivets, grip) to start from.

```python
canvas = Canvas(32)
handle = Limb([(4.5, 29), (15, 18), (26, 7.5)], [4.6, 4, 4.6], sawn=True)        # points it goes through, widths
matter.wood(canvas.layer("handle", matter.DARK_WOOD), handle.drawn(canvas))      # fibres follow the limb
head = canvas.polygon((10, 4), (16, 1), (25, 10), (20, 16), (15, 12), (7, 13))
cut = canvas.where(far_from(canvas.line((15, 1), (9, 6), (7, 13))) < 1.3)        # the line that cuts
matter.forged(canvas.layer("head", matter.STEEL), head, edge=cut & head.rim())
canvas["head"].letters("ab\nbc", dict(a=7, b=5, c=0), (19, 10))                  # a rivet, by hand
PICTURES = {"study_axe": of_parts(lambda: canvas, beside=among("iron_axe"))}     # no path: a study, in no pack
```

- Places are pixels, y down; a width of 3 is three pixels; a tone is a place in the layer's ramp, 0 the darkest. Shade is `shift`, never a mixed colour.
- `studio.py layers NAME`: each layer alone, then laid, and what looks careless. `sheet` and `together` as for any picture; `sheet` also says what sets it apart from the items accepted so far
  (`profiles.py`): smaller, farther left, a paler edge. It is right more often than one thinks; answer it or mend it.
- Draw the **silhouette** first, several that differ by their build and not by three pixels; then the matter; then the ends, joints and glints, which take the time. A point ends on one pixel.
- A matter lacking? Write it in `matter.py`, laid by the `Grain` (along, across), with what tells it from another of the same colour.
- A new drawing of something the pack has is a study beside it until the owner chose. Design, and what comes next: `docs/specs/drawing-engine.md`.

## What each matter looks like (studied on 969 items and 923 blocks of Faithful and of its pack for mods)

Two tones that touch differ by about 0.12 of OKLCH lightness in an item, 0.05 in a block: a face as contrasted as an
item tires the eye once it covers a wall. Gems and ores alone go to 0.1.

- **Handle**: `Piece.handle` (`art/forge.py`): three long tones and a dark edge. A bow (`art/archery.py`) is said by how far its string is held, nothing else.
- **Tool** (`art/forge.py`): each matter its own build and shape, never one shape in five colours: wood carved and tied with cord, stone in large facets under crossed cord, copper
  cast and bound in leather, iron ground and riveted, gold thin, curled and ringed. The foot of the handle stays at one place, for the hand. Show the family before it goes in.
- **Lump** (raw ore, coal; `art/metals.py`): several broken pieces one against the other, the shade in their joints near the outline's tone, a glint near white on two of
  them. One round body is a ball, a smooth one a potato, flat facets a gem. Too little contrast is what the owner sees first in an item.
- **Food** (`art/larder.py`, `light.inflated` for its volume): a cut of its own for each meat, known in white (chop, drumstick, roast in string), never one slice in other tones; fat pale and in a rim; cooked, the
  same cut in browns with the marks of the grill. Ask what else it looks like: a ball with its laces, trousers, a bean were all drawn here.
- **Vessel** (`art/stores.py`): one drawing for the bucket whatever is in it, a flask of its own shape for each potion; the hue of what fills it far from that of the vessel and of the others; glass is its outline and two glints,
  empty inside.
- **Metal item**: two planes, pale and dark, and a white ridge between them; the outline is its own grey.
- **Round thing** (fruit, ball): one patch of light of 3 to 6 pixels up on the left, never on the edge; 4 or 5 tones that
  bend with the form; at times a faint light low on the right.
- **Leather, cloth**: large plain masses of 4 tones, dark folds, next to no texture.
- **Gem**: flat facets, pale edges between them, white at the upper left, a small light back at the lower right.
- **Fish, meat**: fish have a dark back and a pale belly, an eye of 2 x 2 black with no white, scales as short strokes
  close to the flank, fins of another tone with rays. Cooked is the same drawing in browns, with marks of the grill.
- **Raw stone** (`stone.strata`): 4 tones, level strokes of 3 to 9 pixels. **Cobbles** (`stone.cobbles`): the shade runs
  into the joint (a joint drawn as a line makes marbles), shoulders, pits two pixels long; never a chequer.
  **Broken rock, lava** (`stone.plates`): plates a tone apart, next to no open crack (one all round each plate makes a pavement), strokes that break their edges.
- **A natural rock is a relief that light falls on** (`relief.py`): build its height from what made it (`lenses` for beds and ash, `lumps` for crystals
  and swellings, `cracks`), light it (`lit`), then put it in a few tones (`toned`). Between a light and a dark there is a tone; hollows are in the shade. Flat patches laid
  side by side are paper cut out: no measure said so, and the owner saw it at once. Look for streaks (wood), dark joints all round (a paved floor), a stain counted.
- **Ore** (`ore.set_in`, `ore.vein`): its form by hand, its light from a relief: facets, never the one shade of a ball; the rock is in its shadow at the lower right. Coal in
  seams, iron in slipped bands (whole round lumps are potatoes), copper in veins that run on through the next block, gold in torn leaves and wires (arms all round are
  stars). Places differ in each rock, half of them mirrored (`~`). In a rock of its own hue a mineral gets tones of its own.
- **The ground** (`soil.py`), seen more than all the rest: **earth** (`soil.strewn`) is a plain ground with marks drawn by hand on
  it: clods of 5 to 7 pixels lit at the upper left, flecks of shade of 2 to 4, crumbs, five pebbles, four browns. Six others were refused by the owner (reliefs, strokes, clods
  like paving): show them any new one before it goes in. **Coarse earth** adds hollows, darker ground round them and larger stones (`soil.hollowed`); a **covered top** hangs over
  the earth of its side, its own pixels, uneven, with a shade under it (`soil.hung`); **litter** leaves no bare ground. **Grass** is blades one before the
  other, dark at the foot, strokes of two pixels at least, tones close (its tint is the biome's); **sand** is grain, its ridges hardly seen; **gravel** is pebbles of three greys
  close to one another. Draw sixty seeds, keep the evenest by what is left of it once blurred, then choose by eye among three.
- **Snow, clay, mud, ice** (`art/cold.py`): they cover whole lands, so they are calm: tones half as far apart as those of a rock, long soft marks, no joints (packed ice was
  a paved floor), no light one counts. What is seen through keeps its alpha: look at that of the picture it takes the place of.
- **Leaves** (`foliage.py`): a leaf of its own for each tree, turned freely (by quarters they make a tartan), those behind dark and plain, those before with two sides and a rib,
  a dark line between; grey tones closer than they look right flat, or the crown glitters. Judge them on a tree: `python tools/pixel_art/trees.py KIND...`, and show the owner that.
- **What people make** (`workshop.py`, `art/machines.py`): plates of a height laid one over the other, `Work.image` lays the light last, so a turned side keeps it from
  the upper left. First ask what the block is crafted from: our signals are copper that glows, not red dust. A casing frames the matter, its way and its state are read
  at ten blocks (an arrow, a mouth, what glows). Draw it standing, in and out, on and off, beside Faithful's. A **lamp** is glass with light behind it, brightest in the
  middle of each pane, and one plain tone when off; a **block of one matter** is one quiet matter: a gem in a cage and hanks of wire were both refused.
- **What runs** (`art/movers.py`): a belt bends and joins, so draw the bend with the straight, from one function of places (along, across), or the joints
  show; what is thin on it (a seam, a stitch) keeps its thickness on the inner side of the bend. Hide is calm, one laced seam a block and a hem of long
  stitches: dots of thread are rivets, and make it copper. The owner knows the matter of a block: keep it (leather was wanted back). Rails of grey iron with a
  rivet every half block were refused ("it looks like an AI made it"): what frames a worn matter is as plain and as old as it, two pixels of wood without a nail.
  The pack's block images, tiles and glows (not the other frames) must fit 256, the least a GPU has, and 255 are taken (`the_shipped_block_textures_load`): before a
  new one, look for what a piece of another, turned (`model`, `uv`), or one image for six faces can do.
- **Furniture** (`art/home.py`): what the block is called comes before what Faithful drew (a chest is no barrel); legs, a lid, a lock, in the oak of our planks. Straps of
  pale iron are prison bars: dark iron. A tool on wood needs a dark handle and its shade (`Work.hung`). Books are worn leather, never pure hues. Show it in a room.
- **What sells or counts** (`art/stalls.py`): say what it does (an awning, a window with a grille, a coin slot, tally marks), never one plate in other tints. A block that faces no way has one picture for
  its four sides: what reaches a corner is the same at both, and the top goes on from each side.
- **Quarried blocks, metals** (`art/quarry.py`): a bedded stone is flat worn slabs; long level strokes alone are planks, in a warm hue above all. Metals differ by how they are
  worked (brushed, polished, hammered), not by hue alone. Crystals stand, two sides and a ridge each; facets strewn anyhow are a zebra. Pick the evenest of sixty seeds.
- **What grows** (`growth.py`, `art/sea.py`): round limbs that taper, the near ones laid last, each rim darker than what is behind. A block whose look has `random_rotation`
  is drawn with no way up: tongues that all stood made a parquet, which only the sheet's 8 x 8 shows. **Water** is waves with whole numbers of crests, level; **lava** is
  lumps that swell and drift: waves make a lattice of it. A loop leads from its last picture to its first; look at three frames side by side, not one.
- **What shines or moves** (`ore.Gleam`, `Picture.meta`): a strip of frames and its `.mossmeta`, the first frame as it is at rest. Metal shines now and then: a light that
  goes over it, a few sparks, seconds of rest, `start: scattered`. Look at the frames on the sheet, then at `studio.py film NAME...`. Drawn so, it takes the light of the
  place; a `_glow` shines in the dark too, and would tell of an ore from afar.
- **Crystal block** (`crystal.bed`): points seen from above, large ones then small ones, four facets and two pale ridges.
- **Moss, litter** (`organic.clumps`): no bare ground, 2 to 6 pixels a clump, tones that alternate a warm and a cold hue.
- **Planks** (`wood.planks`): a wood is known by the width of its boards, how its grain bends, its knots and where boards end, before its colour. The end of a board is
  thinner than a joint (else it is a wall of bricks), lines step one after the other (else a chequer), no board is paler than the others (else a stripe a block).
- **Bark** (`wood.furrows`, `wood.bands`), **the end of a log** (`wood.rings`): few dark marks, none twice as large as the others. Tones of `palette.timber`: a brown made by
  `ramp` has grey lights.

When in doubt, look before drawing: `studio.py sheet --file` on two or three of Faithful's pictures of the same matter
(the game pack holds many; the owner has the whole packs). Learn how they are made, then draw ours from nothing.

## Finishing an item (`art/forge.py` shows it on every tool, `art/archery.py` on the bows)

What tells a practised hand from a formula, and where it is in the engine. Sources and measures: `docs/specs/drawing-engine.md`.

- **Silhouette first**, in one tone: the part that names the thing (head, blade) is large, what holds it is thin. Details come last.
- **Planes, not fades**: a face is mostly one tone. Metal: 3 or 4 planes, its glint right against a dark tone, warm shadows and cold lights. Wood: long grain, no glint. Leather: clean turns.
- **Parts lie on one another**: `canvas.shaded_by(NAME)` once all is drawn, or they look glued.
- **Edge**: dark away from the light, of the matter's own colour towards it, none at all on a ground edge.
- **No crumbs**: `tidy.swept(layer, but=the glints)`. Nine in ten of Faithful's tools have under 7 % of their pixels in patches of one or two.
- `crumbled`, `stuttering_curve` and `stacked_tones` warn on the sheet: mend, or answer in the notes. When a curve stutters, try a few numbers near
  those of the limb and keep the set that measures clean in every state, then look at it.

## A block's face in three levels (`drawing/face.py`, `art/boulders.py` to start from)

```python
face = Face(seed).masses(across=3, down=6, flat=2.4, turn=-4).breaks(main=3, way=-4).rough()     # bodies, then cracks that leave their joints, then skin
at = strokes(face.toned((6, 18, 34, 29, 13)), seed, 8, (2, 4), way=-4)                           # shares of five tones; a few marks that keep off each other
image = picture(at, materials.STONE.calm(2, 2))                                                  # the matter's tones, close together as a block wants them
```

- Other bodies: `courses` (dressed stones), `ridges` (bark), `beds`. A vein, a heap or a leaf of mineral is composed by hand (`art/lodes.py`): left to chance it is a stripe on a
  wall. `shaded`, `cut`, `over` set something in a face, with its shade: one or two
  tones, no more, the game lights the block too.
- **A matter's tones come from `materials.py`**, for a tool, a block and a rivet alike. One lacking goes there.
- Say several before mending one: give the picture `varies=(make, {argument: values})`, then `studio.py variants NAME --many 8`, `--hold moss=0.3` for what is right already, `--quiet` to take
  of a dozen seeds the one with the least to count. The number only sorts: a quiet face may say nothing. Look, choose, then write the chosen words in the picture.
- `studio.py views NAME` shows every size, the tones, the doubtful pixels, a hand or cubes, and for a strip what moves. `studio.py catalogue [MODULE]` shows what exists: look there first.

## Animals are judged otherwise

An item is a silhouette, a block is a surface without end, an animal is a body seen from every side. It has no outline and
is laid beside nothing: never pass its picture to `studio.py`. Its command is `tools/creature_models/gallery.py`, the
same loop, once its motion was looked at (skill `creature-animation`): `sheet NAME`, open `target/creature_models/seen_NAME.png` with Read, mend, `install NAME --seen CODE --notes`,
`check`. Several names make one sheet, two animals a line with what the pack holds as `before`: for a change that touches
many. That one does not show the other coats: `creatures.py` without a name draws them all in `coats.png`.

What is asked of each, by the eye and by `validation.py` or `creature_validation.py`:

| | Item | Block | Animal |
|---|---|---|---|
| First question | is it known in white? | what does one count, 8 x 8? | is it hair, or bark? |
| Edge | dark outline, never cut | goes on at the other side | a marking goes on over the edge of a box |
| Light | from the upper left | none | from above: back pale, belly dark, left and right alike |
| Contrast | 0.12 a tone | 0.05 | 0.05, the game lights it too |
| Colours | 16 | 16 | 8 tones a colour, 76 in all |
| Lone pixels | 8 % | 8 % | 10 %, on the body, not on the picture |
| Its own fault | pillow shading, doubled corners | stain, seam | combed in columns, flat, cut at the boxes |

How a coat is made (`covering.py`): the painter in `beasts.py` and its neighbours says only which colour a place is. The
animal is then laid out as one surface (`anatomy`), tufts are spread over it, and a tuft takes the colour and the light
of the place where it grows. So borders fall in locks by themselves:

- **Say a marking in the animal's space** (`markings.patch`, `spots`, `stripes`, `waver`, or `t.x`, `t.y`, `t.z`), never by face nor by
  chance a texel: `side(t)` in a marking is how the mud of the pig stopped short at a corner.
- **Matter**: `fur` (length, strength), `fur.spines`, `wool` (round tufts a tone down, their tops lit; a line round each makes
  stones of them), `feathers` (overlapping on the body, long behind), `scales.fish`, `scales.plates`, `scales.hide`.
- **What stays as drawn**: names in `anatomy.DRAWN` (eyes, horns, hooves, beaks) and `KEPT` (bars, spots), and what is narrow
  (`covering.NARROW`, wider on a head: masks and blazes).
- **Quiet** first: large areas of one or two tones, the contrast at the ruff, the cheeks, the edge of the belly, the feet.
  A dark patch on a dark coat is camouflage: take it off. A dark belly climbs on the flank.
- **Look at the young and at the coats** after any change: a coat must name every colour that would clash.

**Hair that shows its way**: `fur.pelt({part: Lay(long, wide, show, tip, strand, own)}, sway)` lays locks one over the other from the nose to the tail; where a point ends a shade falls, and the hair turns
over the shoulder and the rump. `show` is how many locks part from the coat: high on a ruff, a mane, a brush; near 0 on a face and a leg, where the eye rests. Try it in `pelts.TRIED`:
`gallery.py trial NAME` shows it under the coat the animal has. `gallery.py seams NAME`: where the coat stops at an edge.

## What is measured

`studio.py rules` lists the rules: what *blocks* keeps a picture out, what *warns* is answered in the notes. A warning sets a face against those of its matter
(`matters.py`, known by the name of the texture): it may be right. What is meant is an `Excuse` of the `Picture`: one rule, why, and how far (`most`).
`studio.py report --pack` measures every block texture of the pack, and names those that are one drawing in other tones: the eight planks were one. A new matter
differs by its drawing first, by its colour after. `kind`: `block` goes on from block to block, `face` has a frame or a drawing (a machine, a log's end), `plant` has an outline.
How the tools are made, what is missing and how to add a rule: `docs/specs/art-pipeline.md`.

## The library

`drawing/` (shapes, curves, limbs, light, matters, layers), `palette` (ramps, `coat` for animals), `items` (grids, rods, lines), `workshop` (what people make), `wood`, `metal`, `stone`, `crystal`, `organic`, `clusters` and
`validation` (faults measured), `rules` (their names), `matters` (what each matter measures), `alike` (one drawing in other tones), `catalogue` (what the packs do with a
texture), `tiling` (a face that wraps, mosaic, seam), `preview` and `block_sheet` (the sheets), `voxels` (blocks drawn with the game's numbers), `studio` (the command).
`art/studies.py` holds one face of each block material to start from. A fault meant in one picture goes in its `excused`, with the reason beside it.
Any picture can be looked at: `studio.py sheet --file PNG --kind block --top PNG`.

Tests: `python -m unittest discover tools/pixel_art`, and the same of `tools/creature_models`. What each picture was seen to have is in `reviews.json`.
Never copy another pack's pixels; the credits of the pack name the script of each picture that is ours.
