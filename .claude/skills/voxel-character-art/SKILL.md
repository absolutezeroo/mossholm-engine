---
name: voxel-character-art
description: Covers the creation and review of the MMO's player character and its looks, the blocky humanoid of ADR 0043 (boxes, a pixel skin at 16 texels per block, looks made of skin layers composited on the GPU), and of held items. Includes the generator in tools/character_models (boxes, fixed skin layout, layer painters, characters/player.ron, the .bbmodel and the .glb with its clips), the texel encoding (shade, tint channel, coverage), categories and tint channels, overlay boxes, faces, pivots and animation clips, the review sheets and the checks. Use when adding or changing a hairstyle, an outfit, a face, a colour palette, a body shape, an animation clip or a held item, or when reviewing how a character looks.
---

# Player character and looks

**Art direction** (the owner's choice of 2026-12-20, ADR 0043; how it was reached: `reports/Personnage modulaire low poly pixel.md` and the lineups in `target/study/`):
- **Our own blocky humanoid** ("M1, comme Minecraft"): boxes only, a pixel skin at **16 texels per block** (1 texel = 1 Blockbench unit), about 29 texels tall (head 8, torso 10, legs 11, slim arms 3 wide). Never Minecraft's or Luanti's art, files or skin layout (Luanti's `character.b3d` is CC BY-SA).
- **Face "V2, anime doux"**: 2 x 2 eyes (iris inside, white outside), a lash line over them with a flick, brows in the hair colour, a 2-texel mouth, a touch of blush. The owner rejected bigger eyes (too anime) and smaller ones with a modelled nose (too realistic).
- **Soft, clean painting**: wide flat areas, shading in bands (lighter tops, darker undersides and lower rows), never random per-texel noise (it reads as stains); hair strands by column are the only noise.
- **Modularity is data**: a look is a body shape, at most 8 skin layers (one per category) and a palette entry per tint channel. A new hairstyle or outfit is a layer painter in the generator, never new code in the game.

## Where things are

| What | Where |
|---|---|
| Generator (source of truth) | `tools/character_models/blocky.py` (boxes, layout, painters, `player.ron`, `.bbmodel`, `.glb`, review sheets) |
| Animation clips | `tools/character_models/clips.py` (degrees per bone, ported from the voxel humanoid) |
| glb writer | `tools/character_models/gltf.py` (no Blockbench needed) |
| Software renderer for reviews | `tools/character_models/render.py` |
| Character file (generated) | `content/mossholm_survival/characters/player.ron` |
| Skin layers (generated) | `content/mossholm_survival/skins/slim/<category>/<name>.png` |
| Body model (generated) | `content/mossholm_survival/models/player/slim.{bbmodel,glb}` |
| Format, rules, reference compositing | `game_content::skins` (`docs/specs/characters.md`) |
| Review output (git-ignored) | `target/character_models/looks.png`, `looks/*.bbmodel`, `default_skin_x4.png` |
| Study of Blockbench models (measurements, sheets) | `tools/character_models/study.py`, notes in `references/workshop-studies.md` (made in the voxel era: the techniques transfer, the voxel sizes do not) |

## Workflow

1. **Brief**: one line and 2 or 3 real-world references for the garment or hairstyle. Never another game's asset.
2. **Write the painter** in `blocky.py`: a function `Texel -> (channel, shade) | None`, added to `LAYERS` with its category. `None` leaves the texel to the layers below. A `Texel` gives the box and face, the column distance from the face's centre line `ci` (symmetric features are written once), the row from the bottom `r`, the world point `p`.
3. **Run** `python tools/character_models/blocky.py`. It asserts the glb (node names unique, boxes under their bones, clip names, looping clips closed, NEAREST sampler, triangle count, the rotation convention).
4. **Look**: add the layer to a look in `LOOKS` with at least one non-default palette, open `target/character_models/looks.png` (front, 3/4, back per look) and a pose sheet (render the glb at clip times: walk, run, jump, break). Two passes before showing anything to the owner.
5. **Test**: `cargo nextest run -p game_content skins::` (`the_shipped_player_and_its_layers_validate` decodes every layer and checks it against `player.ron`).
6. **Show the owner a lineup** of concrete variants side by side: they choose by pointing, not from descriptions.

## Rules

**Boxes and layout**
- Inner boxes: `face` (the head box, named apart from its bone), `torso`, `upper_arm_*`, `lower_arm_*`, `thigh_*`, `calf_*`. Each has an overlay box (`*_overlay`) inflated by 0.22 to 0.5 texel for volume (hair, collars, skirts, boot cuffs); an overlay texel that no layer covers is cut out.
- **Box names never equal bone names** (a glb node name is used once: `face` not `head`, `calf` not `shin`).
- The layout is **fixed**: every box unfolds as top and bottom above east, north, west and south, packed in a deterministic order into 128 x 64. Changing a box's size moves the layout and **every layer is regenerated**; a pack's own layers would break, so treat it as a format change.
- Lower arms and calves overlap their parent by one texel (elbow and knee cores), inset by 0.02 so faces never coincide. Their top faces show when the joint bends: paint them with the garment (trousers on the calf's top, skin on a bare forearm).

**Texels and colour**
- A layer texel is RGBA8: R the shade, G the channel code (the player channels in `CHANNELS` order, then the fixed ramps in name order), B 0, A 255 (covered) or 0. Shade 0.5 lands on the ramp's base colour (index 4 of 8).
- **Player channels**: `skin`, `hair`, `eyes`, `cloth_a`, `cloth_b`, `leather`, `accent`. **Fixed ramps**: `blush`, `eye_white`, `lash`, `metal`, `mouth`, `sole`. A colour the player should choose goes on a channel; a colour that defines the item stays fixed.
- Ramps are generated from one base colour: shadows cooler and a little more saturated, lights warmer and a little desaturated. Palettes hold base colours; dark materials (hair, trousers, leather) get a wider value range.
- Categories in draw order: `base` (skin, underwear) < `face` < `legs` (trousers, belt) < `feet` (boots) < `torso` (shirt, tunic) < `hair`. A later category covers an earlier one where it paints.
- The body (`BODY` in `blocky.py`, written as the shape's `body` in `player.ron`): `base` is the player's body, as a Minecraft skin's model, worn by every look whatever it declares; no look changes or removes it and no part may hide it (the owner, 2026-12-21; ADR 0043 amendment). Paint the base so the character is whole with it alone: every other category is optional.
- One saturated accent on 2 or 3 spots (boot strap, buckle); calm areas elsewhere.

**Held items**
- These are items, not appearance options. They go in `content/mossholm_survival/models/items/<name>.{bbmodel,glb}`, outside the `parts`, and equipment attaches them.
- They are modeled **upright, in their own space** (ADR 0023), not posed in the hand: Generic format, 1 unit = 1 voxel, head or blade toward +Y, striking edge toward −Z, origin at the center of the grip. The client poses them with per-hold-class display transforms (`hand`, `back`, `ground`, `icon`; the default hand transform is −90° around X) and attaches the same mesh to `item_r` or `item_l`, so keep it usable from either hand. The handle is 2 to 3 voxels thick.
- The runtime `.glb` is in blocks, like the player glb (1 glb unit = 1 block), so a held item needs no scale under `item_r` / `item_l`.
- Sources made elsewhere are brought to the convention by a script, then checked by eye on its contact sheet (`--preview <png>`: front, side, 3/4, red ring at the grip origin):
  - `.glb` sources: the purchased PrimitiveTools pack (`content/mossholm_survival/models/items/primitive_tools/source/`, licensed, see its `README.md`) is split by `python -I tools/item_models/split_glb.py` into one self-contained `<material>_<type>.glb` per tool (76), with the transform baked into the vertices; `--check` verifies grip, head, edge and triangle count. Orientation and grip per tool type are in its `TYPES` table.
  - `.bbmodel` sources (upright but each facing its own way) go through `python -I tools/item_models/normalize.py <dir>`: one translation (grip to the origin) and one rotated root group `item`, nothing else changed. Add each new source to its `ITEMS` table.
- Same density as the character, never scaled, and no empty volume around the item (the PrimitiveTools pack keeps its native size, 1 pack unit = 1 block, so its 1/16 grid lands on every second voxel: 16 texels per block instead of 32). **Style and sizes: follow `references/tool-style.md`** (the developer's reference set): one-hand tools 1.1 to 1.4 blocks, two-hand 1.5 to 1.8, polearms up to 2.3; shafts about 2 x 2 voxels at the pack's scale with small kinks, bindings as raised rings, chunky heads with stepped edges, at most one leaf; up to about 260 triangles per tool; material tiers by texture swap on one mesh, painted from a palette strip.
- **Colors**: equipment colors are fixed, because a different look is a different item. The shades of a fixed color are computed with `shade(color, DARK)` (same roles 0.72, 0.85 and 1.16), never by eye.

**Rig and animation**
- Bones: `root`, `body`, `head`, `arm_*`, `forearm_*`, `leg_*`, `shin_*` (clips), `hair_tail` (client spring), anchors `head_slot`, `back_slot`, `item_r`, `item_l`. Never rename one: clips and the client address them by name.
- Pivots at the joint centres (`BONES` in `blocky.py`); the rest pose is at zero.
- Clips (`clips.py`): `idle`, `walk`, `run`, `jump_start`, `jump_loop`, `land`, `break`. A rotation (x, y, z) in degrees becomes `qz * qy * qx`; a position is in texels added to the rest translation; the glb is in blocks. Signs: +X swings a hanging limb forward (-Z), -X leans `body` forward, +Z lifts `arm_r` outward. Clips with few keys are resampled with Catmull-Rom at 24 frames per second, sampled ones stay linear.
- Clips play in place (no X/Z on `root`); a looping clip ends on its first key; `break` touches only `arm_r` and `forearm_r` (contact at 0.24 s = the server's break tick); idle is a pose with attitude that breathes at irregular times, never a sine.

## Review checklist

**Automatic** (generator asserts, `game_content` tests)
- [ ] `player.ron` loads; every layer validates (layout size, alpha 0 or 255, blue 0, channel codes in range).
- [ ] The glb: unique node names, each box under its bone, the seven clips, looping clips closed, NEAREST sampler, 12 triangles per box.

**Visual** (`looks.png`, pose sheet, then the game)
- [ ] Every look: front, 3/4 and back read; skin, hair, top, bottom and boots distinct in greyscale.
- [ ] No stains: no random dots on cloth or skin.
- [ ] In walk, run, jump and break: no skin at a knee or elbow core, no gap at the hip, no layer poking through.
- [ ] Each new layer tried with the others of the other categories and with at least two palettes.

## Mistakes already made on this project

| Symptom | Cause | Rule |
|---|---|---|
| Stained cloth ("chocolate chips") | Per-texel noise quantized on an 8-step ramp | No random noise; shade in bands |
| Skin square at the knee when it bends | The calf's top face left to the base layer | Paint a core's top with the garment |
| glb with two nodes `head` | A box named like its bone | Boxes named apart from bones (`face`, `calf`) |
| Rejected: boxes and tubes "partout, pas naturel" | Chamfered tubes, a box torso, stiff pose (faceted prototype) | The owner chose blocky M1 knowingly afterwards: keep it blocky and clean |
| Rejected: eyes too big / realistic face "horrible" | V1 anime 3 x 3 eyes; V3, V4 small eyes and a modelled nose | Face V2 |
| Retro Diffusion models "nul" | Noisy textures, near-black outlines, no rig | Do it in our generator |
