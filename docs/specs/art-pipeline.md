# The art pipeline

How a picture, a coat or a motion is made, looked at, and let into a pack; asked by the owner on 2027-01-01. How to draw is in
the skills `pixel-art` and `creature-animation`; this page says what the tools are, what is missing, and in which order it comes.

The end that all of it serves: a session that knows nothing of ours is asked "make a new volcanic rock for Mossholm", and makes one that
is ours, looks at it where it will be, mends it, and shows it.

## What was found (2027-01-01)

Measured on the repository by `studio.py report --pack`, `alike.py` and by reading the code.

| What | Found |
|---|---|
| Where the block textures come from | of 218, **138 are Faithful 32x's to the pixel** (its licence and credits are in the pack), most others are made from them or by seven scripts of their own (`terrain_textures`, `plants`, `obsidian_texture`, `speleothem_textures`, `glow_textures`, `piston_textures`, `connected_textures`) |
| What was looked at | 38 pictures by `studio.py` (items and slots, no block), 88 animals by `gallery.py` and `stage.py`. No block texture went through a review |
| One drawing in other tones | before the woods were drawn again, **the 8 planks were one plank** (0.93 to 1.00 alike), 5 log ends one end, 4 barks one bark, the coal ore of 5 stones one ore: what tells two woods apart is their colour alone |
| Worn by nothing | 26 textures: five stones, clay, and the twenty ores of the stones |
| The rules | the same numbers for every face: 85 of 218 told to have a stain, nearly all of them machines, plants and leaves. Excuses were pieces of sentences, without an end; `studio.py check` did not measure again |
| The sheet of a block | a mosaic without the turns the game gives, the tint, what is laid over, neighbours, light, nor distance |
| The engine | has nearly all that scenes need: a scene of blocks read from a file (`Scene`, `perf/scenes/*.ron`), the game without a window (ADR 0054), a camera placed to the decimal (`game/camera`), a sky held still (`game/sky`), captures (`game/screenshot`), a runner that waits for the meshes (`fly-bench`). Missing: one thing that holds these together, without the interface, with what moves held still |

What stays apart, and why: an item is a silhouette, a block a surface, an animal a body, a motion a time. They share the
rules' names, the excuses, the reviews' file, the code on the sheet, and nothing of how they are measured.

## What was decided

- **A fault knows its rule** (`rules.py`: name, gravity, reason). What blocks keeps a picture out; what warns lets it in once the notes answer it by its
  name. An excuse names one rule, says why, and how far it goes; one that nothing needs any more is told.
- **Limits belong to a matter** (`matters.py`, `ranges.json`): numbers measured on the faces of 11 matters, a drawing counted once whatever its colours: the fourteen planks
  that were measured first were one plank, and accused any other. A matter with fewer than six drawings has no limits. No picture of theirs is kept. Out of the range is
  a warning, never a fault: our plain stone is quieter than most rocks, and it is meant.
- **States are worked out, not written**: `draft`, `technical_failed`, `review_required`, `regression_detected`, `installed`. So are colours, sizes, faults and
  paths: `report --json` says them all. `reviews.json` holds what nothing else knows: which picture was seen, what was seen in it, under which rules, after how many
  rounds. Who and when is in git. The brief asked for twenty fields a picture: written, most of them would be wrong within a week.
- **The rounds** (`target/pixel_art/rounds/`) are the before and after of a work going on; git is that of a work done.
- **The code of a sheet** depends on the picture and on how it is shown: the block that wears it, its tint, its turns. It proves that the sheet is that of this picture,
  not that it is good.
- **Python shows, the game decides.** `voxels.py` has the game's numbers (faces, corners, mips, turns), and tests that read them in the game's own sources. The sheet
  says that it is not the game.
- **No cache** yet: `studio.py check` takes one second. `gallery.py check` and `stage.py check` take minutes, and are where one is worth it (ART-12).
- **No command `art`** beside the three: each name asked for is one of theirs (`sheet`, `report`, `rules`, `rounds`, `install`, `check`).

## Steps

State: *written* (the code is there), *tested* (its tests pass), *seen* (its pictures were opened), *in the game*, *by the owner*.

| Step | What | State |
|---|---|---|
| ART-01 | This audit, this page | written |
| ART-02 | Rules, excuses, states, reviews of format 2, measured again by `check` | tested |
| ART-03 | Rounds: `studio.py rounds`, a new picture drawn twice at least | tested; for coats and motions: later, with ART-06 |
| ART-04 | Matters and their ranges, one drawing found under other tones, the same matter shown on the sheet | tested, seen |
| ART-05 | The sheet of a block: as its block wears it, turned as in the game, a small place with its neighbours, 8 to 64 blocks away | tested, seen. Left: box models, connected and animated textures, glows, light of a cave |
| ART-06 | Coats: notes of one animal inside a group, one coat looked at alone, adults beside their young, a coat in the poses of its motions | not begun |
| ART-07 | Our own textures in the place of Faithful's, a matter at a time, compared on one sheet (`studio.py together`) before they go in. Not in a pack of their own: no pack may change a block of another (`MS-07`) | the eight woods (24 textures), the six rocks and their ores (30, drawn again as reliefs after the owner found the first ones less good than Faithful's), earth, coarse earth, podzol, grass, sand and gravel (8; the earths, built as Faithful's are, were chosen by the owner among several): tested, seen in Python, in the pack; neither in the game nor by the owner yet. The items, a family at a time: the tools and the swords (25), the raw ores, coals and ingots (8), the food (19), the buckets, potions and the rest (19), all chosen by the owner, in the pack: no item is Faithful's any more. Snow, clay, mud and the three ices (6), chosen by the owner, in the pack. The leaves of the eight trees and moss (9), chosen by the owner on the trees the game grows, drawn in Python (`trees.py`). Cobblestone, polished stone, the furnace, the pistons and all that carries or answers a signal (39, `workshop.py`): copper that glows, as the wire does, in the place of red; chosen by the owner, in the pack. What stands in a house (16: bench, chest, books, door, ladder, torch, glass, wool, cobweb), chosen by the owner in a room drawn in Python, in the pack. What is quarried and what minerals are kept in (24: sandstones, obsidian, bedrock, magma, dripstone and spikes, metals, coal, amethyst, slime), chosen by the owner, in the pack. The sea and the fluids (24: five corals, the weeds, water and lava, which move in loops without an end), chosen by the owner, in the pack. What moves by itself (7, `movers.py`: the belt and its bend, of leather, the fan, the lamp of resin), chosen by the owner, in the pack. **Done on 2027-01-02: no picture of the repository is Faithful's any more.** Each of its 584 was compared with the 17140 tiles of the two packs, as it is, turned, mirrored and by its greys alone: none is the same. Its credit and its licence are out |
| ART-08 | Scenes: `art/scenes/*.ron`, read by the `Scene` there is; matters, woods, ores, steps, a house, a cave, a shore | not begun; compiled by the owner |
| ART-09 | Captures: `cargo xtask art-shots GAME [SCENE]`, on what `fly-bench` is made of; the interface hidden, textures, creatures and sky held still | not begun; compiled by the owner |
| ART-10 | Two sets of captures compared: where, how much (OKLab), silhouettes; Python, in `target/` | not begun |
| ART-11 | The same wall from 1 to 64 blocks in the game, against what Python says | with ART-09 |
| ART-12 | `gallery.py check` and `stage.py check` only of what changed; the one page that leads through all of it | not begun |

In order of what the eye gains for what it costs: ART-07 (after its choice), 09 with 08, 06, 10, 12. ART-02 to 05 came first because the others stand on them.

The whole way was tried on 2027-01-01 with the sentence at the top of this page: `study_volcanic_rock` (`art/studies.py`), four rounds. The first had no fault measured and was a comic's
pavement, black all round each plate; the second a rock, with a dark lump counted from block to block; the third a grid that showed at 32 blocks; the fourth holds as a wall, with a
faint level line from near. It is a study, in no pack, not seen in the game.

## For the owner to choose

1. **Faithful's textures**: replaced one matter at a time by ours (the owner, 2027-01-01), beginning with what shows most that it is borrowed or repeated: the woods, then ores, then
   stone and soil. The credits lose a line with each.
2. **Running the game already built.** Captures need no compiling once the owner has built `game` with `debug_remote`. May an agent start it, without a window, to look at its own work?
   Proposed: yes, one at a time, for a few minutes, never while another session measures.
3. **Where references live.** Captures differ from one graphics card to another. Proposed: none in git; two builds or two packs are captured on the same machine and compared,
   as `fly-bench` does for speed.
4. **The five stones and their ores that no block wears**: kept (the owner, 2027-01-01), and drawn with the others. Their blocks are to come.

## A matter of ours, from nothing

1. `studio.py report --pack`: what the pack has of this matter. `studio.py sheet --file PNG --kind block` on two or three of them.
2. Say in the docstring of its function what it is to be known by, in one sentence, before drawing.
3. A function in `tools/pixel_art/art/`, from a library of shapes (`stone`, `crystal`, `organic`) or a new one; its `Picture`, `kind="block"`, two neighbours in `beside`. The name of the
   texture holds its matter (`matters.MATTERS`), or a line is added there.
4. `sheet`, open it, write what is wrong, mend, again. `rounds` to see whether it got better.
5. `install` with the code and the notes; each warning answered by its name. `check`.
6. Its block: `blocks/` and `assets/blocks/` of the pack; the sheet then shows it as that block wears it, and its code changes: look again.

**A new rule**: a line in `rules.RULES`, its measure in `validation.py` (or `creature_validation.py`, `animation/validation.py`), a picture that is wrong and one that only looks so in
`test_rules.py`, and `rules.VERSION` + 1. Run `report --pack`: a rule that accuses what the owner likes is a wrong rule.
