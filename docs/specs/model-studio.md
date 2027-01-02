# The model studio

How a 3D model is made of sections, curves and landmarks instead of boxes; asked by the owner on 2027-01-02, in a brief of ten phases. This page is its audit, its plan, and what
each phase gave. What is looked at, measured and let into a pack stays as it is (`docs/specs/art-pipeline.md`); how an animal moves is in the skill `creature-animation`.

Everything runs here: Python, Pillow and NumPy, without a network nor a graphics card. Nothing approved is changed without the owner: a new body is a study beside the old one.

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
with square sections**, and facets. The owner chose the second. The world, its blocks and the player are square: an animal has flat flanks, sharp edges, and its anatomy in its outline.

## What was decided

- **A model is sections along a line** (a loft), and a section of a body has **four corners**. What makes it alive is how the sections grow, shrink and lean, never a cut corner.
- **Each side is a strip of the picture, unfolded as paper is**: texels keep their size and their shape, 32 a block, where the body tapers or bends. What covers it is laid on the body and not on
  the strip (`anatomy.Surface`, as before), so a strip's edge does not show.
- **Parts go into each other**; no solid is cut. What is inside another is found and not painted, as for boxes.
- **The bones are those there are**: names, parents, clips and `tools/animation/` are not changed. A body says where its joints are, and how much each bone holds each section; the trunk, the
  neck and the hips are one skin.
- **The ground library knows no animal** (`tools/modelling/`). What an animal is made of is above it (`bodies.py`), and the animals above that (`sculpted.py`).
- **Eyes stay boxes** let into the skin where a line meets it: a few texels that must be right, and the lids that close over them work as they are.
- **Boxes stay** for what is a box, and for the 88 animals there are, whose files have not changed by a byte.
- **A study has no way into a pack**: `gallery.py install` refuses it. Once chosen, its function takes the place of the old one, under its name.

## What it costs

| | Triangles, before and after | Meshes | File |
|---|---|---|---|
| Wolf | 268, 520 | 17, 9 | 266, 297 KB |
| Stag | 328, 600 | 22, 9 | 314, 350 KB |
| Bear | 268, 524 | 17, 9 | 330, 362 KB |

The heaviest of today has 604 triangles. Fewer meshes should cost the game less, more of it skinned should cost it more: **neither was measured**, nor was anything seen in the game.

## The plan

| Phase | What | State |
|---|---|---|
| 1 | This audit | done |
| 2 | `tools/modelling/`: sections, curves, lofts, tubes that fork, outlines given a thickness | done, tested. `block`, `prism` and `slab` wait for phase 9 |
| 3 | A trunk with its neck, limbs, heads, ears, tails, antlers | done for a dog's build, a deer's and a bear's. Birds, fish, reptiles: when one is asked for |
| 4 | Strips, their place in the picture, the coats laid on them | done: the coats of `pelts.py` as they are, in every colour |
| 5 | Skin held by several bones; poses pushed to their ends | done: every clip of the three, no fault measured |
| 6 | The sheet of a model | done: `gallery.py shape NAME...`. Left: a turn of 360 degrees |
| 7 | What is measured of a mesh | done: `modelling/checks.py`, and a test that makes each fault on purpose |
| 8 | Wolf, stag, bear, as studies | drawn and looked at; **the owner has not chosen yet** |
| 9 | A weapon, a piece of furniture, a block | not begun |
| 10 | The skill, this page, what is no longer used | not begun |
