# The art workshop

What the tools of `docs/specs/art-pipeline.md` (looked at, measured, let in) and `docs/specs/drawing-engine.md` (drawn by parts) still lack before a session works as a pixel artist does; asked by
the owner on 2027-01-02 in a brief of ten phases. This page is its audit, its plan, and what each phase gave.

Nothing leaves this machine, nothing is paid for, nothing approved is changed without the owner. Python gives the tools; who draws decides, by looking.

## What was found (2027-01-02)

`tools/pixel_art/` and what the animals take from it: 10 500 lines, 218 textures of blocks, 89 items, 88 animals, all ours.

| Asked for | There already | What is missing |
|---|---|---|
| Materials (2) | `forge.HEADS`, `workshop.TONES`, `drawing/matter.py`, `palette.ramp`, `timber`, `coat` | **one place**: about 150 ramps are written out by hand in 23 files. An iron tool, an iron block and an iron rivet are three irons |
| Primitives (3) | polygon, oval, curves, arcs, limbs that fork, widths, edges by side, distance (`far_from`, `deep`), growth, cuts, layers, volume (`inflated`, `rounded`, `sloped`) | `Shape` **stops at the edge of its sheet**, where a block's face goes round. Marks laid along a grain are written again in each picture |
| Clusters (4) | `relief.lumps`, `lenses`, `cracks`; `tidy.swept`, `gathered`; `craft.crumbs` | the **three levels**: a face is one field cut in tones, so its large masses, its breaks and its marks all weigh the same. Four functions gather lone pixels, each for its own kind of picture |
| Light (5) | four lights, one a destination, on purpose: items (upper left), blocks (soft, from above), machines (each step of height), animals (from above, both sides alike) | shade where two things meet, on a block's face |
| Blocks (6) | a library for each matter (`relief`, `soil`, `wood`, `ore`, `workshop`, `foliage`, `growth`); mosaic 8 x 8, a room, 8 to 64 blocks away | breaks that lead to smaller breaks; dressed masonry (the pack has no brick); an end of a log that answers its bark |
| Animals (7) | the body as one surface (`anatomy`), markings in the animal's space, locks, wool, feathers, scales; seams, combing and light measured | the hair's way is **one vector for a whole trunk**, and a lock is a flat patch: from near a coat reads as camouflage, not hair. No view of its seams |
| Variants (8) | every generator has a seed | nothing draws several, says what changed, or holds what was good |
| Measures (9) | 31 rules, blocking or warning, by matter for blocks, by family for the shape of items | a row or a column that runs on from block to block; a grid in the marks |
| The loop (10) | the skill's, and a code that proves the sheet was opened | several proposals before one is mended |
| Previews (11) | nearly all: see the two other pages | the four sizes, the palette, what is wrong shown on the picture, a cube, an item in a hand, onion skins |
| Libraries (12) | decided in `drawing-engine.md`, by measure: Pillow and NumPy | colour-science (BSD-3, brings SciPy): no, `palette.to_oklch` is the one conversion used. The others stay refused |
| For agents (13, 14) | the skill, this folder | a catalogue in pictures of what the library can do |

**What the engine allows a block** (`docs/pack-reference/block-looks.md`): a picture for each face, a tint, an overlay, quarter turns by place (`random_rotation`), offsets, animations, glows, joined
tiles. **It does not choose among several pictures of one block by its place.** That would do more against repetition than any drawing, and is a change of the engine: for the owner to ask for.

**Dead code**: `Shape.upside_down` was called by nothing, and is gone. `bezier` and `spun` by tests alone; they are of the brief, and stay. `stone`, `crystal` and `organic` serve studies only.

**Not to be unified**: `relief.toned`, `soil.gathered` and `tidy.swept` do nearly the same, but each holds the pixels of pictures the owner accepted. A new picture uses `tidy`.

## The plan

Smallest first, each tried on a picture of the brief's list before the next is begun. Ten pictures prove it: stone, copper ore, a log, grass, a mossy brick, a steel sword, a copper axe, a stag, a
fox, a wolf. The sword and the axe were done by the drawing engine, and are in the pack.

| Phase | What | State |
|---|---|---|
| 1 | This audit | done |
| 2 | `drawing/face.py`: a face that goes round, in three levels: masses, breaks, marks | done: `Face.masses`, `courses`, `ridges`, `beds`, `breaks`; `strokes`, `merged` |
| 3 | `materials.py`: the one place for a matter's tones and manners; items, blocks and coats take theirs from it | nine matters; `forge.HEADS` takes its five from it, not a pixel moved. The ramps of pictures already accepted stay where they are |
| 4 | Shade where things meet, on a face | done: `face.shaded`, one or two tones under and to the right, for the game lights the block too |
| 5 | Stone, ore, log, grass, mossy brick, as studies beside the pack's | the oak's log (`wood.plated`, `sawn`) and the turf (`soil.fringe`) are in the pack since 2027-01-02. Studies still: stone (the pack's stays calmer over a hill), earth (`art/boulders.py`). The four ores of stone are in the pack since then too (`art/lodes.py`), composed by hand: a vein left to chance is a stripe on a wall. Those of the five other rocks are drawn the same way; their metals wait for blocks. What masons make of the six rocks (`art/masonry.py`: cobbled, polished, bricks, cracked, mossy, chiseled) is in the pack, on blocks with their recipes |
| 6 | Hair that shows its way: a flow for each region, strands over an undercoat; stag, fox, wolf | `fur.pelt`, in the pack on twenty animals since 2027-01-02 (`pelts.PELTS`; `pelts.py` also says which were left, and why) |
| 7 | `studio.py variants`: several of one picture, what changed, what is held; the two new measures | done: `Picture.varies`, `--hold`, `--quiet`. `counted` and `running` are numbers on a sheet and no rule: an ore is meant to be counted |
| 8 | The previews that are missing | done: `studio.py views`, `gallery.py seams`. All are simulations; a capture of the game is ART-09 |
| 9 | The catalogue in pictures, the skill | done: `studio.py catalogue`, drawn from the code each time and kept in no commit |
| 10 | What is no longer used goes | `Shape.upside_down`; the first mossy brick, since `art/masonry.py` draws it. Once the owner chose: the studies left aside, and `fur.fur` if every coat takes the new one |
