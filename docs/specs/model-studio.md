# The model studio

How a 3D model is made of sections, curves and landmarks instead of boxes; asked by the owner on 2027-01-02, in a brief of ten phases. This page is its audit, its plan, and what
each phase gave. What is looked at, measured and let into a pack stays as it is (`docs/specs/art-pipeline.md`); how an animal moves is in the skill `creature-animation`.

Everything runs here: Python, Pillow and NumPy, without a network nor a graphics card. Nothing approved is changed without the owner.

## What was found (2027-01-02)

Measured on the 90 `.glb` of `content/`, and read in the code.

| What | Found |
|---|---|
| How models are made | `beasts.Box` and nothing else: a box, turned, on one bone. 88 animals in nine files, the player (`character_models/blocky.py`), a hat and wings. A leg is one box cut in four rings, so it bends |
| Who is tied to boxes | the **tools alone**: unfolding (`creatures.unfolded`), light (`anatomy.roundness` rounds a box in paint), what is buried (`covering`), lids, clearance from the ground |
| Who is not | the file (`gltf.py` writes any four corners) and **the game**: it loads a plain `.glb`, Bevy's vertex stage skins it with four bones a vertex, flat or smooth as its normals say |
| What a model costs today | triangles: 256 in the middle, 604 at most (`thornback`); the player 288. **Meshes: 15 in the middle, 45 at most**, one for each box. Bones moved: 32 at most, in the code |
| Done by hand | each box's six numbers, and the texel where an eye is; each horn a stack of boxes (`wilds.arc`, the tines of `deer`) |
| Written twice | the head of a hoofed animal, in five painters that say nearly the same; horns, three ways. They hold pictures the owner accepted, and stay |
| No longer of use | nothing in the sources: `tools/item_models/` and `tools/voxel_models/` hold only old caches, which git ignores |
| What is wrong to the eye | a trunk of two boxes with a step between them; a neck that is a board; legs as thick at the hock as at the hip, without a shoulder; a head that is a cube, its muzzle a smaller cube; square ears; a bear and a cow are the same animal but for their size |
| What bends badly | the two boxes of a neck turn apart, and a notch opens; a leg gets thinner at its one ring |

### What the game can draw, and what we ask of it

| Wanted | The file | The game | Our tools before | Verdict |
|---|---|---|---|---|
| Any facet, three or four corners | yes | yes | boxes | tools only |
| A skin held by several bones at a point | yes, 4 | yes, 4 (Bevy) | one bone a corner | tools only: writer, preview, measures |
| A mesh across the trunk, the neck and the hips | yes | yes, by bone names | a mesh a box | tools only; fewer meshes an animal |
| More triangles | 65,535 corners a mesh (16 bits) | no bound for a creature, 20,000 for the picture of an item | 604 | our own care: see "What a model may cost" |
| More bones | yes | **32 moved** in a creature | 25 in the middle | kept: no bone is added |
| Flat facets, or smooth | normals | as written | flat | flat stays: it is the style |
| A face that changes shape | morph targets | its skinning allows them, nothing of ours plays them | none | no: lids are bones, and serve |
| Levels of detail | none of ours | none for creatures | none | not now: nothing measured asks for it |
| A blade, a hammer | `.glb` (`model` of an item's look), in the hand and in its slot | yes | pictures given thickness | tools only |
| A block of any shape | no: `elements`, **32 turned boxes or sheets** (ADR 0076) | rectangles only | boxes by hand | the format stays; a shape of rectangles is written into it |
| **The player** | any | its skin is a layout of boxes, 256 x 128, which every layer shares | boxes | **not touched**: boxes are the owner's own choice after seeing a faceted one (ADR 0043) |

**So nothing of the Rust code changes.**

## Libraries

Read from PyPI on 2027-01-02. Python here is 3.14.

| Library | Licence | Weight (Linux) | Verdict |
|---|---|---|---|
| NumPy, Pillow | BSD-3, MIT-CMU | there | **kept**, and enough: an animal is under a thousand triangles |
| trimesh 5.2 (2026-12) | MIT | 0.8 MB | no: what we would take (closed, volume, normals) is a few lines on meshes this small; its cuts need `manifold3d` |
| manifold3d 4.0 (2026-12) | Apache 2.0 | 1.6 MB | no, the first to come back to: cutting solids leaves slivers, and no bone nor texel knows where it is. Parts go into each other, and what is inside is not painted |
| xatlas 0.0.11 (2025-07) | MIT | 1.3 MB | no: it packs charts turned at any angle, which slants every texel; no wheel for Python 3.14. Our strips unfold by construction |
| pygltflib 1.16 | MIT | small | no: `gltf.py` writes and reads all we use |
| SciPy 1.18 | BSD | 37 MB | no |
| Shapely 2.2 | BSD-3 | 3 MB | no: a profile is a dozen points |
| mapbox-earcut 2.1 | ISC | 0.2 MB | no: clipping ears is twenty lines, and our outlines have no holes |
| Open3D 0.20 | MIT | 401 MB, brings Dash and Flask | no: made for scans |
| PyMeshLab 2025.7 | GPL-3 | 107 MB | no: made for meshes of millions |
| Blender as `bpy` 5.3 (2026-12) | GPL-3 | 428 MB | no: wheel for Python 3.13 alone. Anyone may open our `.glb` in Blender to look; nothing here needs it |

## The manner: square (the owner, 2027-01-02)

The first wolf, stag and bear had eight-cornered sections, all facets: "tu fais du low poly la, ça change du style". Three manners were drawn side by side: the boxes there are, **bodies sculpted
with square sections**, and facets. The owner chose the second, then asked for it on every animal at once, "sans perte de la peinture surtout". The world, its blocks and the player are square: an animal has flat flanks, sharp edges, and its anatomy in its outline.

## How: the boxes are carved (`tools/creature_models/sculpt.py`)

The first three bodies were new meshes with their coats laid on again: good, but each coat already looked at and chosen would have been another picture. So the boxes stay, and are **carved**:

- **A box keeps its six faces and their picture.** It is cut across, and each cut is made wider, narrower, or moved (`Rings`). Only corners move, so a coat is the same picture to the pixel.
- **A trunk of several boxes is one line** (`Line`, `TRUNKS`): no step between chest and rump, a withers, a waist, a rump. What lies on a back (a hump, a saddle, spines) goes up and down with it.
- **A leg goes from a wide thigh to a narrow shank, over a hock** (`legs_of`, `LEGS`); one about twice as long as wide, or less, has no hock. Its sole never moves: the clips put it on the ground. What a
  thigh has more than its box it has before it, for it lies on the other side.
- **A haunch goes over the flank** (`creatures.haunch`) and wears the picture of the flank behind it, each colour at its height; under the belly it wears the leg's.
- **What an animal does is worked out from its boxes**, before they are carved: the clips are the same to the byte.
- **What a part is, is known by its name** (`sculpt.part`), what an animal is built like by its family (`BUILDS`, `FAMILY`). A new animal takes a line in `FAMILY`, and a test says so.
- **The player stays boxes** (ADR 0043).

To carve a part otherwise: change its rings, `gallery.py sheet NAME...` (the pack's is beside it), then `install`. The code of a sheet is that of its coats: it does not change with a shape, so draw the
sheet again after each change and look.

## The workshop: an animal out of a description (`modeller.py`, `coats.py`, `atelier.py`)

Asked by the owner on 2027-01-02: one real workshop, "le modélisateur, l'animateur et le peintre", in that order, that Claude pilots and without an interface. The modeller is there:

```python
Creature("hyena", "dog", 16, trunk=but("dog", "trunk", rump=0.82, wide=0.42), neck=Neck(0.06, 0.14, 0.5, 0.95), ears=Ears("round", 0.2, 0.17), ...)     # bodies.py
"hyena": dict(strikes=("bite",))                                                         # ways.py
"hyena": dict(coat=Coat("#a58c68", back="#5d4a38", marks=(Spots("#5b4535"),)))           # worn.py
```

- **It starts from a build** (`LIKE`: dog, cat, deer, horse, ox, boar, bear, elephant) and says only what differs. Seven were measured on the animals of the pack that the owner approved; the elephant is
  drawn by eye. Lengths are shares of the height at the withers, so another `tall` is the same animal, larger.
- **A neck is said by where the head is carried** (`up`, `ahead`), not by a length and an angle: that is what one sees of an animal from afar, and the first ones, said by their angle, were all dogs.
- **What it may carry**: a mane, horns, antlers (`Horns(tines=...)`), tusks, a trunk of a nose, humps, spines, a beard, cheeks, five tails.
- **Out of it comes a whole animal**: boxes with the names that `sculpt.py` carves, `tools/animation/` moves (as the build does, or as `ways.py` says) and `covering.py` covers. All its clips are there at once.
- **Three trades, three files** (the owner, 2027-01-02): `bodies.py` is shape alone, without a colour, a hair or a gait, and `creations.py`, which joins the three, refuses a body that says one;
  `ways.py` is how each goes; `worn.py` what it wears. Each has its agent (`.claude/agents/`: `modeller`, then `animator`, then `painter`), its sheet, and may not touch the files of the two others.
- **The loop**: `atelier.py model NAME` (clay: all its sides, its shadow, as it goes and lies), then `stage.py sheet NAME` (its motion), then `atelier.py sheet NAME` (its coat); open the picture, say what is
  wrong, mend.
- **A creation is a study**: it is in no pack. What is left to take one there is by hand: its `.ron` files, its speeds, and the sheets of `stage.py` and `gallery.py`.

Left: birds, fish and what has no legs are not described yet; the mammoth alone went through the three trades, the nine others go as an animal of the pack does and
wear the plain coats of their first day. A nose that hangs is stiff on its head, for it has no bone.

## What is checked

`test_sculpt.py`: every face shows its whole picture once; a haunch wears the flank and the leg, nothing else; no part that touched another comes off (`modelling.checks.apart`); left is as right; soles are
where they were. `test_modeller.py`: every creation, every build at two heights, and every build with all it may carry at once, is of one piece, moves and is covered without a fault. `stage.py check` reads every clip on the carved model: nothing goes into the ground.

## What it costs

| | Before | After |
|---|---|---|
| Triangles of the 92 models | 24,828 | 40,200 |
| The heaviest (`thornback`) | 604 | 1,032 |
| A wolf, a cow, a hen | 268, 316, 188 | about 510, 600, 320 |
| Files | 21.4 MB | 22.8 MB |
| Meshes, bones, pictures | | the same |

A skinned leg is held by one bone more, its hip's. **The cost in the game was not measured**, nor was anything seen in the game: `docs/OWNER_CHECKS.md`, 11zzzzzzzzzz.

## The plan

| Phase | What | State |
|---|---|---|
| 1 | This audit | done |
| 2 | `tools/modelling/`: sections, curves, lofts, tubes that fork, outlines given a thickness | done, tested; waits for phase 9, animals use its `checks` alone |
| 3 to 5 | Bodies, coats, skins | done by carving, for the 88 animals and the 4 insects |
| 6, 7 | Sheets, measures | done: `gallery.py sheet`, `stage.py`, `test_sculpt.py`. Left: a turn of 360 degrees |
| 8 | Every animal in the pack | **done 2027-01-02**; the game itself is still to be looked at |
| 9 | A weapon, a piece of furniture, a block, out of `tools/modelling/` | weapon: an iron sword in volume, wearing its picture, was shown on 2027-01-02 and **refused**: weapons and tools stay drawn, as thick as the game makes them. Furniture, block: not begun |
| 10 | The skill, what is no longer used | the three studies are gone (git keeps them: 977b976a3); the skill when phase 9 is done |
