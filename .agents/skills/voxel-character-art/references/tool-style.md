# Tool and weapon style guide

Reference set chosen by the developer as "to my taste": the purchased **PrimitiveTools** pack (76 models =
19 tool types x 4 material variants). Its licence allows use and modification in our games but forbids
redistribution and public repositories: never copy its files into a skill, a report or anything shareable.
This guide records what makes its style, so we can build our own tools the same way.

Measured with a one-off glTF study (sizes in blocks, 1 model unit = 1 block):

| Tool | Size (x, y, z) | Triangles |
|---|---|---|
| Bone knife / knife | 0.16 x 0.09 x 0.44 / 0.16 x 0.13 x 0.56 | 36 / 60 |
| Club | 0.14 x 0.14 x 1.0 | 44 |
| Axe / hammer / pickaxe | 0.55 x 0.26 x 1.19 / 0.44 x 0.34 x 1.19 / 1.03 x 0.28 x 1.19 | 204 / 168 / 264 |
| Sword | 0.5 x 0.36 x 1.38 | 168 |
| Shovel / sickle | 0.41 x 0.27 x 1.47 / 1.05 x 0.31 x 1.16 | 196 / 216 |
| Bow | 0.51 x 0.31 x 1.5 | 200 |
| Heavy axe / heavy pickaxe | 0.94 x 0.28 x 1.69 / 1.29 x 0.38 x 1.31 | 204 / 228 |
| Spear / trident / skull club | 0.33 x 0.28 x 2.34 / 0.28 x 0.34 x 1.84 / 0.40 x 0.46 x 1.88 | 192 / 192 / 112 |

Overall: 36 to 264 triangles (median 168), 16 texels per block, one 256 x 256 atlas per material variant
(about 60 colours each, value range 0.04 to 0.95).

## What makes the style

1. **Primitive, hand-made materials**: wooden shafts, knapped stone, bone, obsidian, bound with rope or vine.
   Every tool reads as "assembled by hand": a head lashed onto a shaft.
2. **Shafts**: about 2 x 2 voxels, slightly irregular (small one-voxel kinks along the length), never a
   perfect rod. Wood grain runs along the shaft.
3. **Bindings are geometry**: rings one voxel thicker than the shaft, at the head (lashing, often crossed) and
   at the ends of the grip (a ring above the hand, a pommel ring at the butt). They break the silhouette of
   the shaft and frame the grip.
4. **Heads are chunky with stepped, chipped edges**: a knapped-stone or bone head has notches cut in steps
   along its edge; blades are flat (1 to 2 voxels thick) with a stepped cutting edge. The head is the
   biggest, brightest mass: the focal point.
5. **A touch of life**: a small leaf or two (flat green planes) tucked into a binding. One per tool at most.
6. **Oversized for readability**: one-handed tools are about 1.2 blocks long, a sword 1.4, long weapons up to
   2.3 (a spear is taller than the character). Thin parts stay at least 1 voxel, heads are generous.
7. **Material variants by texture swap**: Birch, Rope and Vine share exactly the same meshes and UVs; only
   the texture changes (Obsidian has its own, sparser geometry). A tier is a texture, not a new model.
8. **A palette strip inside the atlas**: each texture keeps a small swatch block of its ramps (about 5
   shades per material) in a corner; every face is painted from those ramps. Changing the strip and
   repainting gives a new variant that stays consistent.
9. **Colour**: warm wood ramp with about +19 degrees hue shift towards the lights, cool blue-grey stone and
   metal, one accent colour per variant for the bindings (green vine, pale rope, ...). High value contrast;
   no painted light direction beyond darker crevices and lighter edges.

## How we apply it

- **Our density stays 1/32 block** (twice the pack's 1/16): keep the pack's proportions and shapes, with
  twice as many voxels per side, so tools match our characters. Using pack files directly in game is
  allowed by the licence but mixes two densities: decide it explicitly per asset.
- **Sizes**: follow the pack's lengths rather than a strict ratio: one-hand tools 1.1 to 1.4 blocks, two-hand
  1.5 to 1.8, polearms up to 2.3. The grip convention of `SKILL.md` does not change (origin at the grip
  centre on `item_r`, long axis -Z when the arm hangs, head/edge -Y).
- **Budget**: up to about 260 triangles for a held tool is acceptable (the pack's range); a character with a
  tool stays under about 1,250 triangles in total.
- **Build order**: shaft with kinks -> head (biggest mass, stepped edges) -> bindings as rings -> one leaf ->
  paint from a palette strip (wood, head material, binding accent) -> material variants by swapping the
  strip, never by remodelling.
- **Tiers** (wood, stone, bone, obsidian, later metals): one mesh per tool type, one texture per tier. The
  item data names the mesh and the texture separately, so adding a tier is a data change.
- **Never generate tool geometry box by box from a script.** A first iron series built that way (straight
  boxes, 7 flat greys, one bevel step) was rejected as far below the reference set: the pack's quality
  comes from hand-shaped silhouettes and about 60 painted colours per material (gradients across each
  face, edge highlights, chips), which scripted flat fills cannot reach. New tiers start from the pack.
- **Pick the base geometry by character**: the Obsidian meshes are the sleekest (thin blades, a guarded
  sword, fewer knots), so forged metals derive from them; the Vine meshes are the most rustic (knapped
  heads, green bindings), so stone tiers derive from them.
- **Deriving a new tier from an existing texture** (Flint from Vine, Iron from Obsidian;
  `tools/item_models/derive_textures.py`, recipes in `RECIPES`, outputs registered in `DERIVED` of
  `split_glb.py`): classify each opaque texel by
  hue family (head material, binding, wood, bone), sort each family's colours by value and remap them onto
  the new material's ramp by value rank, so the painted structure (facets, chips, grain) is kept. Start
  from the variant whose families are cleanly separated (Vine: brown wood, blue-grey stone, green
  bindings, neutral bone; not Birch, whose white bark collides with stone). For a material darker than its
  source (flint, obsidian), push the values down with a gamma (2.2 for flint) so the mass is dark and only
  the brightest chips keep the light edge tone. Barely tinted highlights belong to their tinted family,
  not to the neutral one. For a metal lighter than its source (iron from obsidian), lighten with a gamma
  below 1 (0.6) and turn the saturated accent (copper lashings) into dark leather; keep a family whole
  rather than splitting it by value (splitting the obsidian shaft's brown into "bands" and "wood" mixed
  them, since the shading of one overlaps the other). Check the result on the meshes, never on the flat
  atlas alone: `split_glb.py --preview <png> <filter>`.
