# The drawing engine

How a picture is made of parts, curves, matters and layers instead of a grid of letters; asked by the owner on 2027-01-02. What is looked at, measured and let into a
pack stays as it is (`docs/specs/art-pipeline.md`); how to draw is in the skill `pixel-art`.

The end that all of it serves: a session that knows nothing of ours is asked "a steel axe with a slightly bent handle of dark wood, a leather grip, two rivets and a
polished edge", and makes it without writing a grid of a thousand letters, changes the blade without drawing the handle again, and shows several.

Everything runs here: Python, Pillow and NumPy, on Windows and Linux, without a network, a graphics card, or anything the game's players would need.

## What was found (2027-01-02)

| What | Found |
|---|---|
| Measuring and looking | far ahead of drawing: rules with names, sheets, codes, reviews, ranges by matter. Kept as they are |
| Items | 89, nearly all grids of letters, 32 by 32, several hundred letters each. A longer handle or another blade is the whole grid again |
| What draws limbs already | `growth.Growth`: round limbs that taper, for weeds and corals. Supersampled then averaged, which suits a plant seen small; it knows neither which pixel is where on a limb, nor an outline, nor a fork |
| What puts matters together | `workshop.Work`: height, matter and tone of each pixel of a block's face. Always 32 by 32 and full: nothing clear, no silhouette |
| Light | `relief.lit` for rock, each time a whole face |
| The rule that forced grids | the skill: "Shape by hand, in a grid of letters. Code may [...] never [make] a whole silhouette". It came from pictures shaded by formula that nobody had looked at. What was wrong was not looking |

So the new part is small: shapes as sets of pixels, curves with a width that fork, where each pixel is on its limb, tones instead of colours, layers. `growth`, `workshop` and
`relief` keep what they do; nothing of theirs was moved.

## Libraries

Read from PyPI on 2027-01-02. Wheels exist for Windows and Linux for all but CairoSVG, which needs the system's cairo.

| Library | Licence | Weight (Linux) | Verdict |
|---|---|---|---|
| Pillow 13.0, NumPy 2.6 | MIT-CMU, BSD-3 | 6.5 and 16 MB | **kept**, already there, and enough: a 32 by 32 mask is an array of 1024 |
| SciPy 1.18 | BSD | 34 MB | no: distances and growth of a mask of this size are ten lines, and take under a millisecond |
| OpenCV headless 5.1 | Apache 2.0 | 36 MB | no: made for photographs; its lines are not pixel lines |
| Shapely 2.2 | BSD-3 | 2 MB | no: exact geometry, lost as soon as it is pixels. `Shape` cuts and joins what is seen |
| scikit-image 0.26 | BSD and others | 13 MB, brings SciPy and five more | no |
| Numba 0.68 | BSD | 4 MB and LLVM | no: asks for NumPy under 2.6, and an item is drawn in 10 ms |
| OpenSimplex 0.4 | MIT | 0.3 MB | no: `relief.rough` is seeded, and wraps |
| svgpathtools 1.8 | MIT | brings SciPy | no: when a silhouette comes as SVG, its path is a few lines to read into `paths.bezier` |
| aggdraw 1.5, CairoSVG 2.9 | MIT-CMU, LGPL-3 | 1 MB, system cairo | no: what they draw is smoothed, which is what an item must not be |
| ImageIO 2.39 | BSD-2 | 0.3 MB | no: Pillow reads and writes all we use |

## BlockPixel Artist, studied

<https://github.com/yzxr123/blockpixel-artist> (Apache 2.0), commit `603d885`, read whole on 2027-01-02. No line of it is used here, so its licence asks nothing of us; should one be, it is
named in `THIRD_PARTY_NOTICES.md` with its licence.

| Theirs | What it does | Here |
|---|---|---|
| `render_pixel_spec.py` | JSON to pixels: pixel, line, rectangle, polygon, grid; whole places only | ours draws more (curves, widths, forks, matters, layers). What is good is that a picture be **data**: DRAW-10, over our own parts |
| `validate_art_plan.py` | a plan before the drawing: what it is known by, its parts, no ornament without a reason | **taken as an idea**: the brief of a picture, short, kept beside it (DRAW-11). Not its forty fields, most of them about spell icons |
| `template-definitions.json`, `find_template.py` | families of objects with their points and rules | **taken as an idea**: our families, with what must touch what (DRAW-08) |
| `create_canonical_canvas.py`, `validate_vanilla_silhouette.py` | locks an object to Minecraft's own silhouette, imported from the user's copy | **refused**: our silhouettes are ours. The comparison itself (`overlap`) serves the other way: to tell that two of ours are one drawing |
| `learn_corpus.py`, `subfamily-priors.json` | numbers of many packs: how full, where its middle, how dark its edge | **done, on ours alone** (`profiles.py`): what the owner accepted, named in `approved.json` with its version, no study among them |
| `validate_pixel_art.py` | size, clear pixels, enlarged pictures, palette, pieces | ours had nearly all; **its test of enlarged pictures is the rule `enlarged`**, written anew |
| "Do not design a smooth curve first and rasterize it later" | its advice | not followed: a curve whose pixels are laid by a rule of pixels (`traced`, a width that counts whole ones) gives a cleaner limb than a hand does, see below |

## How it is made

`tools/pixel_art/drawing/`, seven short files:

- **`shape`**: a `Sheet` makes `Shape`s: polygon, oval, box, line, a question asked of each pixel, a grid. `|` `-` `&` `^`, `grown`, `shrunk`, `opened`, `closed`, `rim`, `halo`, `edge`, `holes`, `parts`,
  `ends`, `deep`, `moved`, `mirrored`, `turned` by quarters alone. A shape never changes.
- **`paths`**: `smooth` (through points), `bezier`, `arc`, `straight`; `traced`, a line of one pixel that doubles no corner; `Limb`, a curve with widths, that `fork`s; and its `Grain`: how far along
  and across its limb each pixel is, and which way it goes. `spun` gives a grain to a shape drawn another way.
- **`light`**: `rounded`, `bevelled`, `sloped`, from the upper left; `banded` cuts it into few tones.
- **`matter`**: horn, wood, wound leather, forged metal. Each is laid by the grain, so its fibres, turns and wear follow the part, whatever its shape.
- **`canvas`**: layers of one ramp each; `paint`, `shift` along the ramp, `hold`, `letters` (a grid, over what was computed), `outlined`; `veil`, shade over all that is under it; `steps`.
- **`tidy`**: lone pixels, doubled corners, uneven steps, told; `gathered` mends the lone ones when asked, and gives those it changed.

Decided, and why:

- **Tones, not colours.** A layer has a ramp, and shade moves a pixel along it. Multiply, screen, overlay and the rest would make colours of their own, and a palette of hundreds. There is no opacity.
- **Places are the middles of pixels**, whole numbers: (4, 29) is a pixel one can name. A width of 3 is three pixels, tested for 1 to 6, both ways.
- **Under a pixel and a half a limb is a line**, traced: by its width alone it would break, or double its corners.
- **No free turning of pixels.** What leans is drawn leaning: its points are turned, not its picture.
- **No class for each kind of thing.** An axe is a function with six arguments in `art/drawn.py`. A part moves to a library when a second picture needs it.
- **Python is the language of the drawing.** A session reads and writes it better than a format of ours, and a function can be asked for its kin. A file of data comes with the variants (DRAW-10), if they show a need.

## Steps

State: *written*, *tested*, *seen* (its pictures were opened), *by the owner*.

| Step | What | State |
|---|---|---|
| DRAW-01 | Audit, libraries, BlockPixel Artist, this page | written |
| DRAW-02 | Shapes, lines, canvas | tested |
| DRAW-03 | Curves, widths, forks; **five antlers** against the one in the pack | done: the owner chose the royal stag's (2027-01-02), it is in the pack; the four others stay studies |
| DRAW-04 | Layers, masks, held pixels, grids over what is computed; `studio.py layers NAME` | tested, seen. Left: groups, when a picture has more than five layers |
| DRAW-05 | Outlines, light, bevels | begun: round, bevelled, relief. Left: glow, glass, shade of one part on another |
| DRAW-06 | Brushes: marks laid along a grain (cracks, scratches, rust, moss, stitches, fur), and the correction of one place | not begun |
| DRAW-07 | Matters: bronze, gold, bone, cloth, rope, glass, crystal; those of `art/` that serve twice | begun: horn, wood, leather, steel |
| DRAW-08 | Weapons and tools: **four axes** (`study_axe_*`), then a sword, the bow in its four states; families, what must touch what | the owner accepted the manner on three pieces of iron; now in it, drawn: the 25 tools and swords, the hammer (`art/forge.py`), the arrow and both bows in four states (`art/archery.py`), each matter built its own way; **in the pack since 2027-01-02**, in the place of three scripts of grids; not seen in the game yet |
| DRAW-09 | A plant, an ore in several rocks, the gravity crystal with its glow | not begun |
| DRAW-10 | Variants of one thing (what changes, what does not), the sheet to choose from; the catalogue of the tools in pictures | not begun |
| DRAW-11 | The brief of a picture, families on the sheets, parts that must touch | begun: `profiles.py`, the rule `enlarged` |
| DRAW-12 | The skill whole, recipes, SVG and palettes in and out if they serve | begun: the skill no longer asks for grids |

No picture of the pack is changed by any of this: a study goes in when the owner chose it, and then the old one's script goes.

## What people who draw this way do, and what we took

Searched on 2027-01-02, so that the quality does not rest on the eye of who draws.

| Source | What it says | What it became |
|---|---|---|
| [Pedro Medeiros (saint11)](https://github.com/saint11/Saint11Tutorials), CC BY 4.0: metals, outlines, wood, shading | metal: base, light, shadow, back light, then reflections, several lines of light and dark; its lights colder, its shadows warmer. Faces mostly of one tone. Edges removed where the light falls. Wood: no strong highlight | the ramps and planes of `art/forge.py`; `Canvas.shaded_by` for the shadow thrown |
| [Kuo, Chu and Yang, 2016](https://doi.org/10.1111/cgf.13038) | a line is jagged where the slopes of three steps in a row go up and down | `craft.jagged`, rule `stuttering_curve` |
| [Pixel Fixer, TU Delft](https://repository.tudelft.nl/file/File_65d43acd-9779-4eab-999b-9bcd4f0a96a9) | banding: two runs of two tones, side by side, that begin and end together | `craft.stacked`, rule `stacked_tones` |
| [Blockbench's style guide](https://blockbench.net/wiki/guides/minecraft-style-guide/) | silhouette, then outline, then one shadow and one light, then the rest; no pillow, no highlight on one side and shadow on the other whatever the shape | the order of the skill |
| [Faithful's guidelines](https://docs.faithfulpack.net/pages/textures/f32-texturing-guidelines) | smooth metal: few tones, far apart; an outline of one pixel | the same |

Measured on 829 items of Faithful, each of the three rules tells of one in ten. **What set our drawings apart was the crumbs**: patches of one or two pixels are 5 % of a tool of Faithful's (median),
were 10 % of our first family and 13 % of our bows. Curves and banding were already as theirs. Their tones were not copied, nor any pixel: only how they are made was measured.

## The other items (2027-01-02, the owner asked for all of them before the crystal)

42 pictures, in the pack: what is eaten and the fish (`art/larder.py`), buckets, flasks and what is gathered (`art/stores.py`), bars (`art/smelter.py`). Bodies are blown up inside their outline
(`light.inflated`), so that a lobe swells by itself. Each potion has a flask of its own shape, known without its colour.

**Eleven stay in grids**: the raw ores, coal and leather, because what we drew was worse (eggs, pebbles, a sheet of metal); the apples, the bread, the bowls and charcoal because the owner likes
their forms better. Ours were slimmer and more exact: a familiar thing is wanted round and full.

## What the first ones taught

- The antlers have a volume the grid had not, because a tone is worked out from where the pixel is on its limb. Their silhouettes took minutes; what took the time were the ends: points two
  pixels wide are nails, and a limb that leaves the end of another makes that end no point.
- Five numbers changed give another axe. The first heads were too small and lay to the left: **the profile said it before the eye did**. It also said that their edge is paler than our tools',
  which is meant: they have a polished edge.
- A profile measured once for each silhouette lost the tones of four metals out of five: shape is counted once for each drawing, tones once for each picture. A test found it.
- A family set beside the one it would replace tells what no sheet of one picture does: a golden shovel that was an arrow, iron that had lost its shine, an arrow whose head had shrunk.
- A bow is said by how far its string is held, and nothing else: limbs, string and arrow keep their length, and the bend is found from them. A test holds the three to it, and the grip to its place.
- A limb thin at both its ends was joined tip to tip by a line: each thin stretch is traced by itself now.
- Left to see: palms and crowns where many limbs meet are still a little muddy, and no one has judged any of it in the game.
