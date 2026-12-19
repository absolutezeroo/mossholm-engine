---
name: voxel-character-art
description: Covers the creation and review of the MMO's low poly voxel characters and accessories. Includes the modular humanoid body, the face, hairstyles, clothing, headwear, capes, wings, bags, weapons and tools. Deals with the 1/32-block grid, the silhouette, tintable key colors, parts that hide body regions, anchors and the grip convention, pivots and animation clips, the Blockbench to glTF export, and the quality checklist. Use when creating or modifying a character model, an NPC, a piece of equipment or a held item, when adding a hairstyle or an outfit, when tuning a character animation, or when reviewing the quality of a voxel model.
---

# Voxel characters and accessories

**Art direction**:
- **Model style**: low poly voxel. Toon is the shader's job, not the model's.
- **Target level of detail**: that of a "pro" voxel character. The silhouette is sculpted in voxels (hair, nose, ears, fists, shoes). Folds and seams are carried by color. Count about 1,000 triangles per dressed character.
- **Base character**: wears only the essentials. Equipment goes through parts and anchors.

Details and sources are in two reports:
- `reports/Professional voxel character craft.md`: the craft, with the [D]/[I]/[P] rules.
- `reports/Optimized modular voxel characters.md`: tinting, batching, LOD and animation in Bevy 0.20.
- `references/tool-style.md`: style guide for tools and weapons, from the developer's reference set (PrimitiveTools).
- `references/workshop-studies.md`: study sheets of Blockbench Workshop models (measurements, observations, rules), fed by `tools/voxel_models/study.py`.

## Where things are

| What | Where |
|---|---|
| Generator (source of truth for voxels) | `tools/voxel_models/humanoid.py` |
| Held tools (pack split, derived Iron and Flint tiers) | `tools/item_models/split_glb.py`, `tools/item_models/derive_textures.py` -> `content/mossholm_survival/models/items/<material>_<type>.glb` |
| Shared voxel-to-Blockbench code (greedy meshing, atlas, `.bbmodel`) | `tools/voxel_models/voxlib.py` |
| Checks of every exported `.glb` | `tools/voxel_models/check_glb.py` |
| Skeleton, bare body, clips | `content/mossholm_survival/models/humanoid/body.{bbmodel,glb}` |
| Parts | `content/mossholm_survival/models/humanoid/<category>/<name>.{bbmodel,glb}` |
| Data (slots, key colors, palettes, parts, `hides`) | `content/mossholm_survival/characters/humanoid.ron` (generated, do not edit by hand) |
| Assembled and recolored preview | `target/voxel_models/humanoid_preview.bbmodel` (ignored by git) |

## Workflow

1. **Brief**: a one-line concept and 2 or 3 real-world references. Never another game's asset.
2. **Read the skeleton.** There are 11 bones: `root`, `body`, `head`, `arm_r`, `forearm_r`, `arm_l`, `forearm_l`, `leg_r`, `shin_r`, `leg_l` and `shin_l`. On top of these come the secondary bone `hair_tail` and 4 anchors: `head_slot`, `back_slot`, `item_r` and `item_l`. Never rename or reparent a bone, because the names are an API contract: Bevy clips and masks address them by name path.
3. **Write the part in the generator.** It needs a `build_<name>()` function with `Model(name, category, hides=[...])`. Block out the large boxes first (silhouette), then the colors, then the details.
4. **Run the generator** with `python tools/voxel_models/humanoid.py`. The asserts check for key color collisions and palettes ≤ 219.
5. **Add the part to `LOOKS`** in the preview, with at least one non-default palette.
6. **Look.** Open the preview in Blockbench (MCP `blockbench`: `risky_eval` + `loadModelFile`, then `set_camera_angle`) and take front, back, 3/4 and profile captures. Also check the `walk`, `run` and `break` poses on `body.bbmodel`. Critique with the checklist, fix, then start again: at least two passes before showing anything.
7. **Export each modified `.bbmodel` to `.glb`** (`gltf` codec, binary, embedded textures). Animations are exported only for `body`, and the `armature` option stays unchecked.
   - After `loadModelFile`, wait until every texture is decoded (`t.img.complete && t.img.naturalWidth === t.width`) before `Codecs.gltf.compile`. Otherwise the glTF embeds an empty 16 × 16 texture, without any error.
   - Hidden Blockbench window: compilation can hang. In that case, export with the MCP tool `export_model`, file by file, and never run two export loops in parallel.
8. **Check each `.glb`** with `python -I tools/voxel_models/check_glb.py`. The script checks:
   - the texture, identical to the `.bbmodel` on every opaque texel;
   - the name of each mesh (its region) and its parent (the region's bone);
   - the NEAREST sampler;
   - the clips, present only in `body.glb`;
   - the triangle count;
   - the clip names and lengths (same as the `.bbmodel`);
   - freshness: a `.glb` older than its `.bbmodel` is a stale export. The builder rewrites a file only when its content changes, so this check is reliable.
9. **Measure** the preview with `python -I tools/voxel_models/study.py target/voxel_models/humanoid_preview.bbmodel --out target/study/preview`. Compare against the ranges in the study sheets (`references/workshop-studies.md`), then compare by eye with a reference model open in Blockbench.

## Rules

**Grid and silhouette**
- 1 voxel = 1/32 of a block = 0.5 Blockbench unit, with one texel per voxel face. No stretching, no inflate, no element rotation, no cube per voxel: the generator does a greedy mesh per region.
- Symmetry is around the x = 0 plane: symmetric parts have an **even** width, and the left side is the mirror `x → -1 - x` of the right (`mirror(s)`). The character's front is −Z and its right side is +X.
- The character is about 58 voxels tall, i.e. 4.5 to 5 heads (12-voxel head). Body types are differentiated by the major proportions, never by details smaller than 2 voxels.
- Keep at least 1 voxel of empty space between arm and torso, and between the legs or boots, in the rest pose. The solid black silhouette must read from the front, in profile and at 3/4.

**Face and color**
- The face is the most detailed area (`face/*` part). The eyes sit a little above mid-height, with a white, an iris and an eyelid; the eyebrows are thick; the nose is raised; the ears have volume.
- **No painted directional light, but ambient occlusion.** The generator applies it per face (`occlude`):
  - underside one step darker;
  - bottom row of each region on the side faces slightly darker;
  - top row slightly lighter.

  Contact shadows by hand: under the belt, at hems, at cuffs.
- **Shades as hue-shifted RGB multipliers** (`SHADES`). A player tint thus keeps cool shadows and warm highlights:

  | Shade | RGB multiplier | Role |
  |---|---|---|
  | `DEEP` | ≈ 0.56 / 0.58 / 0.70 | hollows (mouth, pupil, eyebrows) |
  | `DARK` | ≈ 0.75 / 0.77 / 0.86 | folds, seams, hems |
  | `JLO`, `JHI` | ≈ 0.95 / 1.04 | structured micro-variation |
  | `LIGHT` | ≈ 1.15 / 1.11 / 1.00 | upper fold edges |
- **Measured targets** on the well-rated Workshop models, to check with `study.py` on the preview:
  - value contrast (p95 − p5) ≥ 0.5 per character;
  - undersides darker by 0.02 to 0.10;
  - micro-detail on 10 to 20 % of pixels.
- **Structured micro-detail, never random**: diagonal weave for cloth (`cloth()`), strands following the hair direction, edge trims. Skin stays smooth, with 4 % variation at most: beyond that, it looks blotchy.
- **A single saturated accent color** on a calmer base, placed on 2 or 3 focal points (face, chest, held item).
- **Per material**: cloth keeps soft occlusion and neutral edges. **Metal** gets more painted light: lighter top, lightened edges and bevels, outline in the darkest color of its ramp (never black). A plate or panel is beveled, light at the top left and dark at the bottom right, with a recessed frame.
- **Value transitions** in bands with stepped edges (offset dashes), never with a straight line.
- **Glowing parts** (runes, embers, magic eyes): in a separate emissive map (`emissive_texture` on the Bevy side), with a black background and only the glowing pixels painted.
- Neither `#000000` nor `#FFFFFF`. Each channel of a palette color stays ≤ 219, otherwise the `LIGHT` shade saturates. A darkened fixed color must never land on a key color. The generator checks both points.
- Everything that is a player choice is tintable: `skin`, `hair` (eyebrows included), `eyes`, `shirt`, `pants`, `boots`. The rest is fixed: eye whites, laces, buckles, soles, belt and bracer leather. Between two tintable areas, place a contrasting fixed separator (belt, collar, cuff).
- Concentrate detail on the face, chest, belt and hands, and leave calm areas elsewhere.

**Parts and layers**
- A part = a `Model` where each voxel belongs to a **region**. The region decides the bone, and a mesh never spans two bones.
- **Hide rather than stack.** The part lists in `hides` the body regions it replaces, and takes over their volume at +0 or +1 voxel.
- **No z-fighting.** Two parts must never have coplanar faces with the same orientation. A volume can:
  - contain another with a 1-voxel inset;
  - pass right through it, like a handle in the fist;
  - touch it through opposite faces.

  To check, intersect the voxel sets of the parts of the same outfit: only the intended overlaps must remain (joint cores, handle).
- Hair never penetrates the head volume: it wraps around it, at most 3 voxels out on the sides and back, and at most 2 on top. Below the neck pivot (y = 43), nothing is attached to `head`. Whatever hangs (ponytail, long hair, braids) goes in the `hair_tail` region, which the client animates with a spring.
- **Headwear.** `hat` region on the `head_slot` bone (y = 55, the skull surface). A helmet sticks out at most 3 voxels around the head, a hat brim at most 4. The headwear declares `hair_state`, the hair state it imposes:
  - `covered_half` (hat): `hair` voxels at y ≥ 54 (`HAT_LINE`) are removed;
  - `covered_full` (closed helmet): the whole `hair` region is removed.

  In both cases, `hair_tail` stays. Each hairstyle produces its variants `hair/<name>@<state>` (function `hair_variant`), listed in `states` of its part in the RON. `covered_full` is only created when the first helmet arrives.
- **Capes, wings and bags.** They pivot on `back_slot`, at the surface of the thickest torso layer. A cape is made of 2 or 3 segments and stops above the knee; wings are made of mirrored sub-bones. A bag stays within the body's width and below the top of the head.
- **Skirts and dresses**: a hip piece plus one flap per leg, otherwise the thighs poke through.
- **Triangle budget** (hidden regions deducted, heaviest outfit ≤ 1,000):

  | Part | Triangles |
  |---|---|
  | Face | ≈ 100 |
  | Hair | ≈ 150 to 230 |
  | Top | ≈ 250 |
  | Bottom | ≈ 80 to 130 |
  | Boots | ≈ 80 |
  | Headwear | ≈ 120 |
  | Held item | ≈ 120 |
  | Back | ≈ 100 |

  Held items count toward the budget. The greedy mesh merges quads regardless of color: color details are therefore free, and only geometry steps cost. An isolated voxel costs about ten triangles; prefer clusters of 2 × 2 or more.

**Held items**
- These are items, not appearance options. They go in `content/mossholm_survival/models/items/<name>.{bbmodel,glb}`, outside the `parts`, and equipment attaches them.
- They are modeled **upright, in their own space** (ADR 0023), not posed in the hand: Generic format, 1 unit = 1 voxel, head or blade toward +Y, striking edge toward −Z, origin at the center of the grip. The client poses them with per-hold-class display transforms (`hand`, `back`, `ground`, `icon`; the default hand transform is −90° around X) and attaches the same mesh to `item_r` or `item_l`, so keep it usable from either hand. The handle is 2 to 3 voxels thick.
- The runtime `.glb` is in blocks, like the humanoid glbs (1 glb unit = 1 block = 32 voxels), so a held item needs no scale under `item_r` / `item_l`.
- Sources made elsewhere are brought to the convention by a script, then checked by eye on its contact sheet (`--preview <png>`: front, side, 3/4, red ring at the grip origin):
  - `.glb` sources: the purchased PrimitiveTools pack (`content/mossholm_survival/models/items/primitive_tools/source/`, licensed, see its `README.md`) is split by `python -I tools/item_models/split_glb.py` into one self-contained `<material>_<type>.glb` per tool (76), with the transform baked into the vertices; `--check` verifies grip, head, edge and triangle count. Orientation and grip per tool type are in its `TYPES` table.
  - `.bbmodel` sources (upright but each facing its own way) go through `python -I tools/item_models/normalize.py <dir>`: one translation (grip to the origin) and one rotated root group `item`, nothing else changed. Add each new source to its `ITEMS` table.
- Same density as the character, never scaled, and no empty volume around the item (the PrimitiveTools pack keeps its native size, 1 pack unit = 1 block, so its 1/16 grid lands on every second voxel: 16 texels per block instead of 32). **Style and sizes: follow `references/tool-style.md`** (the developer's reference set): one-hand tools 1.1 to 1.4 blocks, two-hand 1.5 to 1.8, polearms up to 2.3; shafts about 2 x 2 voxels at the pack's scale with small kinks, bindings as raised rings, chunky heads with stepped edges, at most one leaf; up to about 260 triangles per tool; material tiers by texture swap on one mesh, painted from a palette strip.
- **Colors**: equipment colors are fixed, because a different look is a different item. The shades of a fixed color are computed with `shade(color, DARK)` (same roles 0.72, 0.85 and 1.16), never by eye.

**Rig and animation**
- Pivots are at the center of the joints. Elbows and knees rotate only in X, and have an overlap core on the child side: 1-voxel inset per face, hidden inside the parent at rest (see `calf()` and `lower_arm()`). The rest pose is at zero.
- Clips play in place: no X/Z translation on `root`. The vertical bounce goes on `root`, because the legs are its children. It follows twice the stride frequency, the torso and head counter-rotate, and the playback speed matches the actual speed.
- **Rotation signs**: a +X on a hanging limb brings it forward (−Z), and a −X on `body` leans it forward.
- **Idle**: a pose with attitude (head tilted and turned, asymmetric arms, duck feet) that breathes, with keys at irregular times and a near-hold (`IDLE`, `pose()`). Never a symmetric sine wave.
- **Walk**: the forward arm tucks in front of the body (z), the torso rolls over the supporting leg, the head counter-rolls.
- **Hits and `break`**: very short wind-up, hold, sharp strike, slower recovery. The `break` contact frame (0.24 s) must match the server's break tick.
- Clips with few keys (jump, `break`, hits) are interpolated with catmullrom (`SMOOTH_CLIPS`), like most Workshop keys. Already sampled clips (walk, run, idle) stay linear.
- The jump is made of three clips: `jump_start` (once), `jump_loop` (looping) and `land` (once). `break` only touches `arm_r` and `forearm_r`, and layers on top of locomotion through disjoint masks: a bone is animated by only one active clip at a time.
- **Ends of motions and state changes**: a landing, a stop or a death overshoots slightly, settles, then holds. State changes (sit, stand up, draw a weapon) are short one-shot clips around a loop, never a jump between two loops. A lifting foot peels so a planted foot never slides flat.
- **Wings and chains**: a wing root sweeps a big arc (about 110 degrees) while the tip lags and over-bends, and the body bobs up on the downstroke; each segment of a chain (tail, cape, hair) repeats the previous one's motion about 0.25 s later.
- Secondary motion (`hair_tail`, capes, hanging items) is a second-order spring on the client side, applied after the `AnimationGraph`. It never appears in the clips or in `game_sim`.

**Blockbench to glTF export**
- The loop mode is not exported: each channel of a looping clip must have identical keys at t = 0 and t = duration.
- No more than 180° between two keys, no Molang, `snapping` equal to the sample rate. Non-linear keys are resampled at 24 frames per second.
- `armature` option unchecked until measurement has justified switching to skinning (see the optimization report).

## Review checklist

**Automatic** (generator and `.glb` check)
- [ ] The 11 bones, `hair_tail` and the 4 anchors exist, with the right parents, and no unknown group.
- [ ] `hides` only lists regions from `humanoid.ron`, and each mesh is named after a region placed under its bone.
- [ ] Each texel is a key color or a fixed color. Key colors are unique and palettes ≤ 219.
- [ ] Triangles stay within the category budget and the heaviest outfit ≤ 1,000.
- [ ] Nothing below y = 43 on `head`, and `back_slot` is outside the thickest torso.
- [ ] Intersection of the voxels of the parts of the same outfit: nothing other than the intended overlaps (joint cores, handle).
- [ ] Looping clips have equal keys at both ends, no X/Z translation on `root`, and clips exist only in `body.glb`.

**Visual** (Blockbench captures, then in game)
- [ ] In solid black, from the front, in profile and at 3/4: the character is recognizable, with empty space between arms and torso and between the legs.
- [ ] In grayscale, skin, hair, top, bottom and boots are distinguishable, even with the closest palettes.
- [ ] At 5 m, the facial expression reads. At 10 and 20 m, the hands, feet, hairstyle and held item read, without flickering.
- [ ] No polka dots or random noise: variations follow the material (strands, folds, seams).
- [ ] In `walk`, `run`, `jump_*` and `break`: no empty corner at the elbow or knee, no part poking through, no hair inside the body, no sliding feet.
- [ ] Each headwear has been tried with each hairstyle, and each top with and without a cape.
- [ ] The part is consistent with the others: same density, same shade roles, same level of detail.

## Mistakes already made on this project

| Symptom | Cause | Rule |
|---|---|---|
| "Looks like a 2-year-old made it" | Chibi at 2.5 heads, flat colors, 4-pixel face | 4.5 to 5 heads, detailed face |
| "Too simple, lacks detail" | 22 big boxes aligned on a 1/16 grid | 1/32 voxels, sculpted silhouette, greedy mesh |
| Painted version rejected | Painted gradients and highlights, while a shader does the lighting | No painted directional light, shades have a role |
| Flat textures (contrast 0.21) | Shades too close, no occlusion | Wide RGB ramps, per-face occlusion, contrast ≥ 0.5 |
| Blotchy skin | 12 % random variation on the skin | 4 % at most on the skin, relief comes from folds |
| `.glb` without texture (empty 16 × 16) | Export started before the image was decoded | Wait for the texture, then run `check_glb.py` |
| "No armor" | Pauldrons and bracers on the base character | The base character stays basic, equipment goes through parts |
| "Chocolate chip" spots | Pseudo-random pattern of dark voxels | Structured variation in strands |
| Arms and boots stuck together | No empty space in the silhouette | At least 1 voxel of empty space |
| Floating helmet, cape inside the back | Anchors placed in the wrong spot | `head_slot` on the skull, `back_slot` outside the torso |
| Long hair inside the back when the head tilts | Long hair attached to `head` below the neck | `hair_tail` region |
| White highlights on light hair | Palette color > 219 | Channels ≤ 219 |
