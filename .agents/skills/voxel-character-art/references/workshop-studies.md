# Blockbench Workshop model studies

Study sheets of the best-rated free models on the Blockbench Workshop. They are used to learn techniques: we never reuse these models or their textures, and several are fan art of other games.

The measurements come from `python -I tools/character_models/study.py <files> --compare content/mossholm_survival/assets/models/player`. The observations come from Blockbench screenshots and texture sheets. Rules that recur across several sheets are then promoted into `SKILL.md`.

Each sheet follows the same template:

- **Model**: author, licence.
- **Measurements**: the key figures from `study.py`.
- **Observations**: what the screenshots show.
- **Takeaway**: the rule that transfers to our project.

---

## Dreaded Blade (weapon)

- **Model**: `capellastudio/weapon-dreaded-blade-animated`, CC BY licence. `java_block` format.
- **Measurements**:
  - 12 cubes, 17 % of them rotated.
  - 32 × 32 texture per frame, animated over 10 frames, with a second texture for the glow.
  - Density of 1.2 texels per pixel.
  - 16 colours, 7 of which cover 90 % of the pixels; value contrast of 0.95.
  - 8-shade steel ramp (`#0a0c0d` → `#76818b`), with a hue shift of +8.6° towards blue in the lights.
  - 6-shade green accent ramp, more saturated in the lights (0.16 → 0.37).
- **Observations**:
  - The blade gets lighter from the guard to the tip: a value gradient along the object leads the eye to its end.
  - A dark central fuller runs the whole length of the blade. The two facets of the edge have clearly different values, so the volume reads even without lighting.
  - The tip is a bevel made of cubes rotated by 45°, the only rotation in the model. The near-black, stepped grip gives a readable silhouette.
  - Pure white is reserved for the effect's sparks.
- **Takeaway**:
  - A long object carries a value gradient towards its end of interest.
  - Each facet of an edge gets its own value (dark/light), rather than the same colour everywhere.
  - A metal ramp has 6 to 8 high-contrast shades, slightly bluish in the lights.
  - Emissive accents go in a separate texture or material.

---

## Batch 1: characters (11 models, 5 of them rated at least 4.5)

Corpus measurements, as median and interquartile range. For comparison, our first-version pieces gave 0.21 contrast, 4 colours, 0° hue shift and 6 % noise.

| Measurement | Well rated | Observed range |
|---|---|---|
| Value contrast p95 − p5 | 0.48 | 0.48 to 0.81 |
| Colours for 90 % of pixels | 13 | 12 to 14 (excluding hand-painted textures) |
| Shades per ramp | 6 to 17 | — |
| Value step within a ramp | 0.04 to 0.09 | — |
| Hue shift, warm ramps | +9 to +21° (skin, brown, red) | other ramps are close to 0° |
| Bottom − sides | −0.02 to −0.10 | — |
| Top − bottom of a side face | +0.02 to +0.11 | — |
| Edge − interior | −0.03 to +0.02 | — |
| Noise (isolated pixels) | 9 to 27 % | — |
| Rotated cubes | 10 to 33 % (95 % for an organic creature) | — |
| Inflated cubes (inflate, clothing layers) | 17 to 58 % | — |
| Interpolation | catmullrom for idle, walk and attacks; linear for static poses | — |
| Clip length | idle 2.5 to 3 s; walk about 1 s; strike 0.66 to 1 s | — |

### The Omen (red), `polyjo/the-omen-red`, CC BY: pixel-art golem armour

- Each plate is bordered by a 1 px dark rim, its top edge is lighter, and a recessed panel fills the interior.
- The material is a structured pattern of 2 × 1 dashes (scales or bricks), never random noise.
- An accent colour (gold) highlights the plate edges. The joints are dark grey and recessed, which gives a clear value hierarchy: dark recess, mid-value plate, highlights.
- The pauldrons are rotated cubes, which makes the silhouette dynamic.

### Dead Traveler, `polyjo/dead-traveler-skeleton`, CC BY: Minecraft Dungeons style

- Transparency cut-outs (rib cage, tattered loincloth, notched blade) give an organic silhouette for almost no triangles.
- Painted lighting in an ambient-occlusion style: the sides go from light at the top to dark at the bottom (+0.11), and the top is lighter (+0.08).
- The shield, made of planks with a contrasting metal rim, reads instantly. The weapon is deliberately oversized.
- The bone ramp has 17 shades and shifts +17° in hue towards warm in the lights.

### Skeleton Lord, `anim/skeleton-lord`, CC BY: 286 cubes, the most liked

- The base is desaturated (median saturation of 0.20), with **a single saturated accent hue** (magenta), placed on three focal points: the head, the chest emblem and the tip of the staff.
- Maximum contrast is at the face: light skull against a dark collar.
- The robe lining, in a different colour, shows under the outer layer. The edges are tattered.
- Face edges are slightly darkened (−0.03), like a painted outline.

### Lily the Adventurer and Monika, CC BY: low poly with meshes, outside the voxel style

- The facial expression comes from slanted eyebrows, eyelashes, large eyes with visible whites, the smile and pink cheeks.
- The complementary colours are bold (pink hair against a green tunic), and the dark accessories (gloves, belt, boots) unify the outfit.

### Takeaway (batch 1)

1. **Contrast**: at least 0.5 of value range per character. Each material has a wide ramp, with truly dark recesses and truly light highlights.
2. **Hue-shifted ramps**: shadows lean cool, lights lean warm, by +10 to +20° on warm materials. Pure white and pure black are reserved for effects.
3. **Painted ambient occlusion, no directional light**:
   - undersides are darker by about 0.05;
   - the bottom of side faces and contact areas (under the belt, under the chin, at the joints) are darker;
   - the top of shapes is slightly lighter.
4. **Structured micro-detail, between 10 and 20 % of pixels**: material pattern (fabric weave, hair strands, leather scratches), edge rim, recessed panels.
5. **A single saturated accent colour** on a calmer base, placed on 2 or 3 focal points (face, torso, held object).
6. **Layering**: show a lining or an underlayer, and highlight the hems with a separating colour.
7. **Silhouette**: rotation is accepted for accessories and organic shapes (pauldrons, horns, hair strands), never for the body. Tattered edges are made with voxels (or with alpha cut-outs on planes).
8. **Animation**: catmullrom keys for living clips, to be resampled at 24 frames per second on export.

### Batch 1 animations (keys read from the files)

- **Dead Traveler idle** (2.5 s, catmullrom):
  - A pose with attitude: head lowered by 12.5° and turned by −12.5°, legs splayed at ±17.5° (one forward), arms slightly apart.
  - Breathing goes through a body position of −1 and rotations of 2.5 to 5°.
  - Keys fall at irregular times (0.75, 1.25, 1.75 s), and **held values** (the same key twice) break the metronome effect.
- **Dead Traveler walk** (1 s):
  - Legs at ±20°; arms at ±20 to 29° that swing in towards the body (yaw of ±9 to 17°, roll of ±3 to 14°).
  - Torso yaw of ±5 to 10° and roll of ±2.5°; pelvis bouncing by −0.5 twice per cycle.
  - Foot raised on the passing pose (position +1 in y, −1 in z); arms **held** for a quarter cycle before moving again.
- **Skeleton Lord idle** (3 s): beard, hair, cape and chains are animated as chains, each segment with its own key times (0.5 / 1.0 / 2.0 s), which gives follow-through and overlap. Eyebrows, jaw and eyes also move.
- **Diablo-like strike** (1 s, once):
  1. wind-up in 0.083 s;
  2. **hold** until 0.25 s;
  3. hit at 0.5 s;
  4. slow recovery until 1 s.

  The whole body takes part: torso twist from −28 to +56°, leg rotation of ±40 to 60°, head counter-rotating, striking arm at 163°.

**Takeaway (animation)**:
1. The idle is a **pose with attitude** (asymmetry, tilted head, weight on one leg) that breathes, with irregular keys and holds.
2. When walking, an arm that swings forward **comes in in front of the body**, and the torso rolls over the supporting leg.
3. A strike breaks down as: very short wind-up, **hold**, sharp hit, slow recovery. The contact frame sits at one third or one half of the clip.
4. Hanging accessories are animated as chains, with offset phases. In our project, this is the client-side spring.

---

## Batch 2: creatures and weapons (9 models; corpus of 20, 12 of them rated at least 4.5)

Batch 2 confirms the batch 1 ranges across all well-rated models:

| Measurement | Well rated |
|---|---|
| Contrast | 0.62 (from 0.48 to 0.79) |
| Colours for 90 % of pixels | 16 (from 13 to 75) |
| Bottom − sides | −0.04 (from −0.09 to −0.02) |
| Top − bottom gradient of faces | +0.02 (up to +0.09) |
| Noise | 0.15 |
| Hue shift | +3° median |
| Rotated cubes | 25 % |
| Interpolation | 3,910 catmullrom keys versus 1,622 linear |

- **Metal weapons** (`9greenworks/iron-sword`, `conczin/monkey-sword`, `capellastudio/weapon-starter-sword`, CC BY): painted lighting is stronger than on clothing:
  - top of +0.06 to +0.16, gradient of +0.09 to +0.10;
  - edges **lightened** by +0.06 to +0.08 (bevels), whereas fabrics have neutral or dark edges;
  - the blade has a light central bevel and dark edges;
  - the outline takes the darkest colour of the material (midnight blue, brown), never black;
  - the leather grip has regular ribs.
- **Wildfire** (`polyjo/wildfire-boss`, CC BY), fire and metal:
  - The fire is a vertical gradient, from light yellow at the top to dark red at the bottom, with **stair-stepped band boundaries**: offset dashes, never a straight line.
  - The metal panels are **bevelled**: light rim at the top left, dark rim at the bottom right, recessed frame and rivets.
  - The texture is animated over 5 frames.
- **Redstone Golem** (`polyjo/redstone-golem-minecraft-dungeons`, CC BY):
  - It has **two textures**, the base and an emissive map: black background, only the glowing parts (cracks, core, eyes) are painted.
  - The stone is made of clusters of cobbles with cracks that let the red glow through.
  - The undersides are very dark (−0.13).
- **Organic creatures** (Purple Bat, T-rex): 93 % rotated cubes for the bat (membranes, wings), 10 % for the T-rex. A 22-shade ramp for the T-rex skin. Undersides of −0.06 to −0.13.

**Takeaway (batch 2)**:
1. A value transition is made with **bands with stair-stepped edges** (offset dashes), never with a straight line or a smooth gradient.
2. A plate or panel is made **bevelled**: light at the top left, dark at the bottom right, with a recessed frame.
3. **Metal gets more painted lighting than fabric**: lighter top and lightened edges. Fabric keeps soft occlusion and neutral edges.
4. **Glowing parts go in a separate emissive map** (in Bevy, the material's `emissive_texture`), never in the base colour alone.
5. **The outline** is the darkest colour of the material's ramp, never black.

### Visual pass on batch 2 (Blockbench)

- **Tyrannosaurus Rex** (`octopuslab/tyrannosaurus-rex`, CC BY), a skeleton: the spine and tail are a chain of
  small repeated cubes that shrink and rotate a little more at each step, so the curve tapers without any curved
  mesh. The ribs are thin planes whose curve comes from alpha-cut pixels. The claws are near-black: a dark value
  at the extremities reads the contact points against the pale bone. The skull carries the painted detail
  density (teeth, sockets).
- **Fallen Angel** (`blookyroad/fallen-angel`, CC BY), a deliberately "glitch" style (pure saturated blue, red
  and black: an intentional exception to the no-pure-black rule, not a model to follow for colour). Its wings
  are two large planes per side (upper and lower), mirrored and tilted out from the back, with a jagged
  silhouette made by alpha cut-outs.

**Takeaways (visual pass, batch 2)**:
1. A curved organic form (tail, spine, tentacle, ponytail) is a chain of small segments that taper and rotate
   step by step; each segment is a bone if it must move.
2. Thin curved shapes (ribs, feathers, membranes, wing edges) are planes with alpha cut-outs, not voxel stairs.
3. Wings: two planes per side mirrored on the back anchor, tilted out, with a jagged cut-out edge; the
   bigger the wing, the more it must stay within the character's readable silhouette.
4. Put a dark value at the extremities (claws, boots, gloves) to read the contact points.

### Animations of batch 2 (keys read from the files)

- **Purple Bat, fly** (1 s, catmullrom):
  - the wing root sweeps about 115 degrees (z from -47 to +67);
  - the wing tip (`wing2`) lags with offset, extra keys (0.25, 0.33, 0.375 s), so it bends the other way: follow-through;
  - the body rises (+4) and pitches -10 on the downstroke, with a 1.2 stretch on the wing at the start of the stroke;
  - the ears flop with the beat.
- **Tyrannosaurus Rex**:
  - walk 2 s, run 1.33 s: the foot peels (rotation up to 102 degrees, lifted +4.5) so it never slides flat; the second leg is the same keys shifted by half a cycle.
  - neck and tail are procedural sines (Molang).
  - attack 1.75 s: dip (torso -2.3 at 0.5 s), neck rears 45 degrees and **holds** (0.92 to 1.17 s), strike at 1.42 s, jaw opens 45 degrees just before; the tail counters with a chain delay (`tail1` peaks at 0.5 s, `tail2` at 0.75 s).
  - death (hold): overshoot then settle (back 2.5 degrees then forward again) before the final pose.
  - sit / sitUP are one-shot transition clips around a sitting loop.

**Takeaways (animation, batch 2)**:
1. **Wings**: a big root arc (about 110 degrees), the tip segment lagging and over-bending, the body bobbing up on the downstroke.
2. **Chains** (tail, hair_tail, cape segments): each segment repeats the previous one's motion about 0.25 s later. For us the client spring does it, but baked clips follow the same rule.
3. **End of a motion** (landing, death, stopping): overshoot slightly, then settle, then hold.
4. **State changes** (sit, stand up, draw weapon) are short one-shot clips around a loop, never a jump between two loops.
5. **Feet peel** when they lift, so a planted foot never slides flat.

### Visual pass on batch 1, second part (Blockbench)

- **Brambleback** (`monkus/brambleback`, CC BY-SA, rated 5.0), a bark creature:
  - the silhouette is hunched with one dominant shape: huge forearms ending in red claw fingers;
  - three stacked materials: bark with vertical grain and dark crevices, green moss laid in patches on the back,
    and red magma cracks running through the bark;
  - branches and bark shards are cubes set at angles (95% rotated): that breaks the grid and reads organic;
  - the red glow (the accent) sits on the back core, the face and the limb extremities.
- **Diablo-like Fallen** (`eanncrod/diablolike-fallen`, CC BY), a demon in Minecraft proportions:
  - its red skin carries random light and dark speckles across the whole body: a counter-example, it reads noisy
    rather than detailed;
  - the face is simple but readable: yellow eyes with a black pupil, a mouth with teeth;
  - a brown and white loincloth and bone necklace contrast with the skin; the held mace sits diagonally and has
    purple spikes, the complementary accent to the red body.

**Takeaways (visual pass, batch 1 part 2)**:
1. **Creature design**: one dominant shape (arms, jaw, horns) carries the silhouette; the rest stays smaller.
2. **Material stacking** (bark + moss + glow; skin + cloth + bone) gives detail by contrast between materials,
   not by noise inside one material.
3. **Organic irregularity** comes from a few elements set at angles on top of a grid-aligned body, never from
   rotating the body itself.
4. **Random speckle over a whole surface reads as noise**: keep micro-detail structured (grain, strands,
   seams) and leave calm areas.
5. **A held object can carry the complementary accent** of the character's main colour.
