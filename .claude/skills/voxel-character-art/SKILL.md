---
name: voxel-character-art
description: Use when adding or changing a hairstyle, outfit, face, colour palette, body shape, animation clip or held item, or reviewing how a character looks. Covers the ADR 0043 blocky humanoid: the tools/character_models generator, skin layout and layers, texel encoding, tint channels, overlays, pivots, clips, .bbmodel/.glb, review sheets.
---

# Player character and looks

**Art direction** (the owner's choice of 2026-12-20, ADR 0043; how it was reached: `reports/Modular low poly pixel character.md` and the lineups in `target/study/`):
- **Our own blocky humanoid** ("M1, comme Minecraft"): boxes only, a pixel skin at **16 texels per block** (1 texel = 1 Blockbench unit), about 29 texels tall (head 8, torso 10, legs 11, slim arms 3 wide). Never Minecraft's or Luanti's art, files or skin layout (Luanti's `character.b3d` is CC BY-SA).
- **Face "V2, anime doux"**: 2 x 2 eyes (iris inside, white outside), a lash line over them with a flick, brows in the hair colour, a 2-texel mouth, a touch of blush. The owner rejected bigger eyes (too anime) and smaller ones with a modelled nose (too realistic).
- **Soft, clean painting**: wide flat areas, shading in bands (lighter tops, darker undersides and lower rows), never random per-texel noise (it reads as stains); hair strands by column (and a faint jitter in them) are the only noise.
- **Modularity is data**: a look is a body shape, at most 8 skin layers (one per category) and a palette entry per tint channel. A new hairstyle or outfit is a layer painter in the generator, never new code in the game.

## Where things are

| What | Where |
|---|---|
| Generator (source of truth) | `tools/character_models/blocky.py` (boxes, layout, painters, `player.ron`, `.bbmodel`, `.glb`, review sheets) |
| Animation clips | `tools/character_models/clips.py` (the fitted motions, and clips keyed in degrees per bone) |
| Motions of real people, fitted to our body | `tools/character_models/mocap.py`, kept in `motions/` |
| Clips drawn for review, still or moving | `tools/character_models/play.py` |
| glb writer | `tools/character_models/gltf.py` (no Blockbench needed) |
| The sneak, solved from the feet | `tools/character_models/gait.py` |
| Software renderer for reviews | `tools/character_models/render.py` |
| Character file (generated) | `content/mossholm_survival/player/characters/player.ron` |
| Skin layers (generated) | `content/mossholm_survival/assets/skins/slim/<category>/<name>.png` |
| Body model (generated) | `content/mossholm_survival/assets/models/player/slim.{bbmodel,glb}` |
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
- Inner boxes: `face` (the head box, named apart from its bone), `torso`, `upper_arm_*`, `lower_arm_*`, `thigh_*`, `calf_*`. Each has an overlay box (`*_overlay`) inflated by 0.25 to 0.5 texel for volume (hair, collars, skirts, boot cuffs); an overlay texel that no layer covers is cut out.
- **Box names never equal bone names** (a glb node name is used once: `face` not `head`, `calf` not `shin`).
- The layout is **fixed**: every box unfolds as top and bottom above east, north, west and south, packed in a deterministic order into 128 x 64. Changing a box's size moves the layout and **every layer is regenerated**; a pack's own layers would break, so treat it as a format change.
- Lower arms and calves have one row of texels in common with the box above; the joint is in the middle of it, and the generator paints it as the upper box's last row (`encode`). In the `.glb` each limb is one mesh that bends (`arm_limb_*`, `leg_limb_*`), held by its two bones and `<below>_mid`, which the game turns by half: never a box or a cube added in a joint (the owner refused it, 2026-12-25).

**Texels and colour**
- A layer texel is RGBA8: R the shade, G the channel code (the player channels in `CHANNELS` order, then the fixed ramps in name order), B 0, A 255 (covered) or 0. Shade 0.5 lands on the ramp's base colour (index 4 of 8).
- **Player channels**: `skin`, `hair`, `eyes`, `cloth_a`, `cloth_b`, `leather`, `accent`. **Fixed ramps**: `blush`, `eye_white`, `lash`, `metal`, `mouth`, `sole`. A colour the player should choose goes on a channel; a colour that defines the item stays fixed.
- Ramps are generated from one base colour: shadows cooler and a little more saturated, lights warmer and a little desaturated. Palettes hold base colours; dark materials (hair, trousers, leather) get a wider value range.
- Categories in draw order: `base` (skin, underwear) < `face` < `legs` (trousers, belt) < `feet` (boots) < `torso` (shirt, tunic) < `hair`. A later category covers an earlier one where it paints.
- The body (`BODY` in `blocky.py`, written as the shape's `body` in `player.ron`): `base` is the player's body, as a Minecraft skin's model, worn by every look whatever it declares; no look changes or removes it and no part may hide it (the owner, 2026-12-21; ADR 0043 amendment). Paint the base so the character is whole with it alone: every other category is optional.
- One saturated accent on 2 or 3 spots (boot strap, buckle); calm areas elsewhere.

**Held items**
- These are items, not appearance options. They will go in `content/mossholm_survival/assets/models/items/<name>.{bbmodel,glb}` (`*.glb` there is git-ignored: a model of ours needs an exception), outside the `parts`. `content/<pack>/assets/items/<name>.ron` names the model, or a square picture given thickness (what the shipped wooden tools use), and how the hand holds it; the client hangs it from `item_r` (`game_client`'s `character/held.rs`). See `docs/specs/animations.md`, "What an item looks like in the hand".
- They are modeled **upright, in their own space** (ADR 0023), not posed in the hand: Generic format, 1 unit = 1 voxel, head or blade toward +Y, striking edge toward −Z, origin at the center of the grip. The hand turns them by −90° around X unless their file says otherwise (`back`, `ground` and `icon` transforms are not written yet); keep them usable from either hand. The handle is 2 to 3 voxels thick.
- The runtime `.glb` is in blocks, like the player glb (1 glb unit = 1 block), so a held item needs no scale under `item_r` / `item_l`.
- Sources made elsewhere are brought to the convention by a script, then checked by eye on its contact sheet (`--preview <png>`: front, side, 3/4, red ring at the grip origin):
  - `.glb` sources: the purchased PrimitiveTools pack (a local, git-ignored copy in `content/mossholm_survival/assets/models/items/primitive_tools/source/`; never commit it nor its outputs, its licence forbids it) is split by `python -I tools/item_models/split_glb.py` into one self-contained `<material>_<type>.glb` per tool (76, and 38 of the derived tiers), with the transform baked into the vertices; `--check` verifies grip, head, edge and triangle count. Orientation and grip per tool type are in its `TYPES` table.
  - `.bbmodel` sources (upright but each facing its own way) go through `python -I tools/item_models/normalize.py <dir>`: one translation (grip to the origin) and one rotated root group `item`, nothing else changed. Add each new source to its `ITEMS` table.
- Same density as the character, never scaled, and no empty volume around the item (the PrimitiveTools pack keeps its native size, 1 pack unit = 1 block, 16 texels per block, the character's density). **Style and sizes: follow `references/tool-style.md`** (the developer's reference set): one-hand tools 1.1 to 1.4 blocks, two-hand 1.5 to 1.8, polearms up to 2.3; shafts about 2 x 2 voxels at the pack's scale with small kinks, bindings as raised rings, chunky heads with stepped edges, at most one leaf; up to about 260 triangles per tool; material tiers by texture swap on one mesh, painted from a palette strip.
- **Colors**: equipment colors are fixed, because a different look is a different item. The shades of a fixed color are computed with `ramp()` of `blocky.py`, never by eye.

**Rig and animation**
- First-person clips (`*_fp`, `FIRST_PERSON` in `clips.py`): the player's own arm, drawn from the eyes of the standing character (1.62 blocks up, looking at -Z). As long as the clip the others see, touching at the same time, the shoulder kept out of view.
- Bones, a humanoid's: `root` (the ground between the feet), `hips`, `body`, `chest`, `head`, `shoulder_*`, `arm_*`, `forearm_*`, `hand_*`, `leg_*`, `shin_*`, `foot_*` (clips), `hair_tail` (for a client spring, not written yet), anchors `head_slot`, `back_slot`, `item_r`, `item_l`. Never rename one: clips and the client address them by name.
- Pivots at the joint centres (`BONES` in `blocky.py`); the rest pose is at zero.
- Clips (`clips.py`): `idle`, `walk`, `run`, `jump_start`, `jump_loop`, `land`, `swim`, `tread`, `dance` and `break` come from motions (below); `sneak`, `sneak_idle`, `fly`, `climb`, `place`, `hold` and the other emotes (`EMOTES`) are keyed. A rotation (x, y, z) in degrees becomes `qz * qy * qx`; a position is in texels added to the rest translation; the glb is in blocks. Signs: +X swings a hanging limb forward (-Z), -X leans `body` forward, +Z lifts `arm_r` outward. Clips with few keys are resampled with Catmull-Rom at 24 frames per second, the others stay linear.
- **Motions** (`mocap.py`): any `.glb` whose bones have the names of Mixamo's, Unreal's or Rigify's, resting in a T. The trunk and the arms take its turns, the legs the path of its ankles. `--gait` plants the feet (what touches goes back at the ground's speed) and starts where the right foot lands. The shipped ones are CC0 (`CREDITS.md`); **never put a Mixamo file, fitted or not, in the repository**: its terms forbid giving the files out. Look at every one with `play.py`.
- The sneak (`gait.py`, run it to see each stride): never keyed by hand. A foot on the ground goes back at the ground's speed, the leg and the ankle are solved from it, and `check` refuses a cycle that slides, sinks or jumps. `blocky.py` writes the strides in `assets/animations/player.ron`, with the clip of each slot (ADR 0074).
- Clips play in place; every full-body clip keys every bone (`complete`); a looping clip ends on its first key; `break` is an action laid over the others (ADR 0074): it takes the right arm over, from the shoulder to the hand, and its `body`, `chest` and `head` are turned from where the clip below holds them (contact at 0.24 s, `SWING_CONTACT`, written in the same file).

## Review checklist

**Automatic** (generator asserts, `game_content` tests)
- [ ] `player.ron` loads; every layer validates (layout size, alpha 0 or 255, blue 0, channel codes in range).
- [ ] The glb: unique node names, each box under its bone, every clip of `clips.py`, looping clips closed, NEAREST sampler, 12 triangles per box.

**Visual** (`looks.png`, pose sheet, then the game)
- [ ] Every look: front, 3/4 and back read; skin, hair, top, bottom and boots distinct in greyscale.
- [ ] No stains: no random dots on cloth or skin.
- [ ] In walk, run, jump and break: no skin at a knee or elbow core, no gap at the hip, no layer poking through.
- [ ] Each new layer tried with the others of the other categories and with at least two palettes.

## Mistakes already made on this project

| Symptom | Cause | Rule |
|---|---|---|
| Stained cloth ("chocolate chips") | Per-texel noise quantized on an 8-step ramp | No random noise; shade in bands |
| Refused: a cube in the elbow or knee, "ça ressort trop", "pas propre" | A box as thick as the limb, turned by half | A limb bends in one piece, its halves sharing an edge |
| glb with two nodes `head` | A box named like its bone | Boxes named apart from bones (`face`, `calf`) |
| Rejected: boxes and tubes "partout, pas naturel" | Chamfered tubes, a box torso, stiff pose (faceted prototype) | The owner chose blocky M1 knowingly afterwards: keep it blocky and clean |
| Rejected: eyes too big / realistic face "horrible" | V1 anime 3 x 3 eyes; V3, V4 small eyes and a modelled nose | Face V2 |
| Retro Diffusion models "nul" | Noisy textures, near-black outlines, no rig | Do it in our generator |
