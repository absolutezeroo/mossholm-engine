# Rigging and animating low-poly / voxel characters and accessories with rigid bones (Blockbench -> glTF -> Bevy AnimationGraph)

Scope note: the target pipeline is rigid bones (root, body, head, arm_r/l, forearm_r/l, leg_r/l, shin_r/l), keyframes in degrees in Blockbench, glTF export, playback in Bevy 0.20 with AnimationGraph and masks. Clips: idle, walk, run, jump, break (right-arm mining swing layered over locomotion). Future accessories: capes, wings, ponytails, weapons. Unit conversions (rad to deg) below are my arithmetic, marked "(calc)".

## 1. Pivot placement for joints on blocky characters (shoulder, elbow, hip, knee, neck, wrist); overlap at joints

### Takeaway
The one rule every source states is to put the pivot at the center of the anatomical joint, never at the geometric center of the cube. Parent bones from the body center outward (proximal to distal), and animate in the same order. No source I found gives a numeric recipe for blocky elbows and knees. The overlap and inset rules below are inferences from how rigid cubes rotate, not sourced practice.

### Cited Findings
- Blockbench's official tips say pivot points should sit at the center of the joint, not at a random position or at the geometric center of the cube, to avoid animation and editing problems. Bones should be parented from proximal (near the body center) to distal (away from it), and posing and animating can follow the same order. Use a consistent bone naming convention. The Pivot Tool is in the main toolbar, or you can type values in the Element panel. — [Blockbench Wiki: Overview & Tips](https://blockbench.net/wiki/guides/blockbench-overview-tips/)
- Select a bone and press P to activate the Pivot tool. It also works on cubes. — [Blockbench Wiki: Bedrock Modeling and Animation](https://blockbench.net/wiki/guides/bedrock-modeling/) (via search summary)
- Classic rigging guidance: precisely placed pivot points are what make joints rotate correctly, and each child joint should lie along one of the parent joint's rotation axes so that a single-axis hinge rotates cleanly. — [Peachpit, Maya Character Skeleton Setup](https://www.peachpit.com/articles/article.aspx?p=102022); [UW CSE460 Basic Character Rigging](https://courses.cs.washington.edu/courses/cse460/04sp/links/Rigging/basic_character.html)
- Rigify (Blender) advises giving knees and elbows a slight bend in the rest pose so the rig can tell which way the joint bends. This matters for IK and auto-rigging. — [Blender Rigify docs](https://docs.blender.org/manual/en/2.81/addons/rigging/rigify.html)
- Example pivots from a Blockbench MCP animation skill: `arm_left` pivot at `[4, 22, 0]`, `spine` at `[0, 12, 0]`, `head` at `[0, 24, 0]` parented to spine. Build the bone hierarchy before keyframing, and run `list_outline` first to confirm bone names. — [blockbench-mcp-project SKILL.md](https://github.com/jasonjgardner/blockbench-mcp-project/blob/main/.claude/skills/blockbench-animation/SKILL.md)
- Veloren is a production voxel game whose humanoid rig has no elbow or knee bones. It uses head, chest, belt, back, shorts, hand_l/r, foot_l/r, shoulder_l/r, plus hold, glider and lantern attachment bones. Feet carry the leg motion and shoulders are separate pads scaled 1.1. So a two-segment limb is optional in voxel styles. — [Veloren run.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/run.rs); [idle.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/idle.rs)
- Minecraft-style humanoids use one-segment limbs, with the arm pivot at the top of the arm (shoulder) and the leg pivot at the top of the leg (hip). The formulas rotate the whole limb around that pivot, which is the reference "blocky" look. — [Forge forum, ModelBiped arm swing](https://forums.minecraftforge.net/topic/36177-confirmation-clarification-of-arm-swing-parameters-used-for-model-animation)

### Inferences
- Practical pivot rules for a cube rig (inference from rigid-body geometry and the "center of the joint" rule; no source states them numerically):
  - **Shoulder (arm_r/l):** put the pivot at the arm's top-center in X and Z, about half the arm width below the top face. That way the top of the arm stays inside the torso silhouette when it swings forward or back, and the torso hides the corner that sweeps out. If the pivot sits at the very top face, the arm's top corners swing out of the shoulder on large rotations.
  - **Elbow and knee (forearm/shin):** put the pivot on the joint line between upper and lower segment, centered in the limb's depth. Let the lower cube extend about 1 px (one voxel) past the joint into the upper segment, or bevel it with a hidden "joint cap" cube, so a bend of up to about 90° shows no gap. A hinge pivot on the back face (knee) or front face (elbow) avoids interpenetration on one side but opens a gap on the other. For blocky style, the usual compromise is a center pivot plus overlap.
  - **Hip (leg_r/l):** put the pivot at the leg's top-center, slightly inside the pelvis/body cube, so the top of the leg stays hidden under the body at ±60–80° swing.
  - **Neck (head):** put the pivot at the bottom-center of the head, at the top of the body. It can sit slightly forward of center for a nodding feel.
  - **Wrist / held items:** add a "hand" or "item" locator bone at the grip point inside the fist, so weapons and tools rotate around the grip.
- One-axis hinge discipline: elbows and knees should mostly rotate on X only (pitch). Allow Y/Z only on shoulders, hips, neck, body. This keeps rigid cubes from showing their corners.
- Keep rest-pose rotations at zero in Blockbench and bake any intended rest bend into keyframes. The exporter adds `fix_rotation` to values (see section 6), and engine masks and blends assume a clean rest pose.

### Gaps
- I found no authoritative source (GDC, Blockbench docs, Hytale docs) that gives numeric pivot offsets or overlap sizes for blocky elbows and knees. The rules above are inference.
- I did not check Hytale's 2025–2026 modding docs on its character rig.

## 2. Locomotion cycles: walk/run key poses, timing, stride vs speed, bob, counter-rotation, arm swing

### Takeaway
Use 4–8 key poses per cycle: contact, down, passing and up for each foot. A natural walk is about 12 frames per step at 24 fps (about 1 s per full cycle). A run uses roughly 6–10 frames per step. The body bobs at twice the stride frequency, hips and shoulders counter-rotate, and the head counter-rotates to stabilize. Avoid foot sliding by matching the cycle rate to distance travelled, as Veloren does by driving its phase from accumulated distance. Speeding up playback alone causes sliding.

### Cited Findings
- **Key poses:** a walk cycle has contact, down, passing and up poses. One vendor counts 8 poses per cycle: 2 contact (heel strike), 2 down (weight load), 2 passing (legs cross), 2 up (push-off). A minimal version uses 4: forward contact, passing, back contact, passing. — [MoCap Online walk cycle guide](https://mocaponline.com/blogs/mocap-news/walk-cycle-animation) (vendor); [Wikipedia: Walk cycle](https://en.wikipedia.org/wiki/Walk_cycle)
- **Walk timing:** "Most people walk on 12s", meaning one step every 12 frames, or about 2 steps per second at 24 fps. — [IdeaRocket, animate a walk cycle](https://idearocketanimation.com/27285-animate-a-walk-cycle/)
- **Williams-style timing:** a Monmouth University course following Richard Williams puts contacts at frames 1, 13 and 25 (a 24-frame cycle, 12 frames per step) for a brisk natural walk. A 12-frame cycle reads as a run or very fast walk. — [Monmouth Univ. walk cycle](https://animation.monmouth.edu/instruct/?p=351). Note: the same page says "3 steps per second" for 12 frames per step, which contradicts its own 24 fps arithmetic (that gives 2 steps per second).
- **Old-man walk:** Williams uses 16 frames per step, against the more common 12 or 8. — [acmepunched blog on Survival Kit](https://acmepunched.blogspot.com/2019/07/no-191-old-man-walks.html)
- **Run timing:** about 12–14 frames per step for a realistic adult run, about 10 for a fast run, 8–10 for a child, and as low as 6 frames per step for cartoony "little" characters, all at 24 fps. — [AWN forum](https://www.awn.com/comment/1008092) (practitioner forum, opinion)
- In a run, the back foot leaves the ground before the front foot lands (flight phase). A run cycle should have at least 8 frames. — [Adobe: run cycle](https://www.adobe.com/uk/creativecloud/animation/discover/animation-run-cycle.html)
- At 30 fps, a standard walk cycle is 30–40 frames (1–1.3 s). — [MoCap Online](https://mocaponline.com/blogs/mocap-news/walk-cycle-animation) (single vendor source)
- An 8-frame loop is fine for a small or low-framerate display, but "running in a 60fps game it looks pretty choppy" when shown large. — [UCLA Games: Walk Cycles](https://games.ucla.edu/?p=985)
- **Overgrowth (David Rosen, GDC 2014, "An Indie Approach to Procedural Animation"):** fluid interactive animation from very few keyframes plus procedural interpolation. A student reimplementation reports walk and run built from 4 keyframes each (pass and reach, left and right) plus a single idle and a single crouch keyframe. — [GDC Vault listing](https://gdcvault.com/play/1020049/contactUs); [TAMU student reproduction](https://people.engr.tamu.edu/sueda/courses/CSC474/2016W/demos/ismithgr/index.html). A forum claim of "13 keyframes in total" is unverified ([Unity discussions](https://discussions.unity.com/t/an-indie-approach-to-procedural-animation-gdc-video-talk/538228)).
- **Minecraft biped (reference blocky walk):** right arm X = `cos(limbSwing * 0.6662F + PI) * 2.0F * limbSwingAmount * 0.5F` (rad). `limbSwing` is a phase that advances with the entity's velocity, and `limbSwingAmount` scales the amplitude. — [Forge forum](https://forums.minecraftforge.net/topic/36177-confirmation-clarification-of-arm-swing-parameters-used-for-model-animation). Per a community port's docs, legs use the same `time * 0.6662` phase with a 1.4 multiplier (arms 0.5×2 = 1.0), and one side gets +PI so limbs alternate. — [LCE docs: custom animations](https://coah80.github.io/lce-docs/modding/custom-animations) (search-result summary; the page returned 404 when fetched). With amount = 1, that is arms about ±57° and legs about ±80° (calc).
- **Veloren run (voxel, rigid bones, all procedural):**
  - Phase is driven by `acc_vel` (accumulated distance), with `lab = 0.6 / scaler^0.75`. Larger bodies get a longer gait period.
  - Intensity is `speednorm = speed^0.5 * 0.3`.
  - Feet: `foothoril = sin(acc_vel*1.6*lab + PI*1.45)`; right foot +PI offset.
  - Chest bob: `shortalt = sin(acc_vel*lab*3.2 + PI)`, at **twice** the stride frequency (3.2 vs 1.6), applied as `chest.z += shortalt * 1.1`.
  - Chest yaw twist: `rotation_z(short * 0.4 * speednorm)`, about ±21° at speednorm 0.9 (calc).
  - Hips counter-rotate: `shorts rotation_z(short * -0.9 * speednorm)`; belt `short * -0.2`.
  - Head counter-yaw: `short * -0.3 * speednorm`.
  - Forward lean grows with speed: chest `rotation_x(speednorm * -0.5)` (about -26° at 0.9, calc), head pitch `+0.45 * speednorm`.
  - Turning lean: `tilt` = clamped orientation delta (`.min(0.2) * 1.3`), fed into head (×-2.5), chest and shorts roll.
  - Backward walking uses a faster phase multiplier (`back_speed = 2.6` vs 1.6).
  - — [Veloren run.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/run.rs)
- **Foot sliding:** changing playback speed alone tends to cause sliding, and a walk authored near 3 m/s still slid at 1.38 m/s after play-rate tweaks. Common fixes: blend walk and run in a blend space and raise play rate above a threshold; use root motion; use distance matching or foot locking. — [Unreal forum thread 1](https://forums.unrealengine.com/t/the-mismatch-between-animation-speed-and-character-speed/155482); [Unreal forum thread 2](https://forums.unrealengine.com/t/walking-animation-creates-tiny-steps-at-low-speeds-at-normal-speeds-works-fine/415728) (anecdotal forums)
- Stride scaling, meaning shorter strides at low speed with a matching foot-height scale, "generally gives better-looking results" than playing an animation very slowly. — [Autodesk Softimage Crowd Stride Control](https://download.autodesk.com/global/docs/softimage2014/en_us/files/iceref_Crowd_Stride_Control.htm)
- Blockbench MCP example walk: length 1.0 s, loop, leg keys at 0 / 0.5 / 1.0 s, swinging between +30° and -30° on X, opposite leg in opposite phase. — [blockbench-mcp-project SKILL.md](https://github.com/jasonjgardner/blockbench-mcp-project/blob/main/.claude/skills/blockbench-animation/SKILL.md) (example, not best practice)

### Inferences
- **Recommended starting values for this project.** These combine the sources above and are opinion, to be tuned in engine:
  - **Walk:** 1.0 s cycle (24 frames at 24 fps), contacts at 0, 0.5 and 1.0 s. Leg swing ±25–35° at the hip. Shin bends 0° at contact, about 30–45° at passing on the swing leg, and about 10° at down on the support leg. Arm swing opposite to legs, about ±20–30°; forearm trails 5–15° behind the upper arm (overlap). Body bob 0.5–1 px down at "down" and up at "up", twice per cycle. Body yaw ±3–5° with the head counter-yawed.
  - **Run:** 0.5–0.67 s cycle (12–16 frames at 24 fps). Hip swing ±45–60°, shin bend up to 90° on the recovery leg, forearms held at about 70–90° flexion, arm swing ±40–60°. Forward lean 5–15° on body, which grows with speed as in Veloren. Bob amplitude 1–2 px, twice per cycle.
- **Stride sync:** measure the stride length S of the authored clip (distance the foot travels per cycle while planted) and the authored ground speed v0 = S / cycle_length. In Bevy, set `speed = v / v0`, clamp it to about [0.7, 1.4], and crossfade walk to run outside that band. This is the standard blend-space approach from the Unreal threads; the clamp values are opinion. An alternative that cannot slide: drive the clip's `seek_time` from accumulated distance, as Veloren's `acc_vel` does.
- Stylized and low-poly characters with few bones read better with exaggerated amplitude and fewer, held poses (Overgrowth's 4-key approach). Interpolation smoothness (catmullrom) matters more than key count.

### Gaps
- No primary-source numbers for stylized hip/shoulder counter-rotation in degrees beyond Veloren's radians. I found no authoritative Naughty Dog or Ubisoft locomotion talk text within this budget.
- Jonathan Cooper's *Game Anim* chapter on locomotion was not accessible beyond the 12-principles excerpt.

## 3. Idle, jump, attack/mining swings, hit reactions; the 12 principles in game animation

### Takeaway
In games, anticipation trades against responsiveness: keep player-action wind-ups short and put the weight in follow-through, with control returned at a designer-set frame. Split jump into start / loop (airborne) / end clips (Model Engine's convention). Attacks follow anticipation → active → recovery, with heavier tools getting slower anticipation and recovery. Idle is a slow, low-amplitude breathing loop.

### Cited Findings
- **12 principles in games** (Jonathan Cooper, *Game Anim*, excerpt on Game Developer, 2019):
  - *Anticipation:* "Too long and the move will feel unresponsive." Enemy telegraphs warrant longer anticipation, and bigger attacks get longer wind-ups (risk vs reward).
  - *Follow-through and overlapping action:* "has fewer gameplay restrictions than anticipation". Let designers set the frame where player control returns, so follow-through can finish unless new input interrupts.
  - *Slow in / slow out:* not everything eases. "Objects that burst into full speed immediately can look weightless." A sword swing uses a fast in and a slow out.
  - *Timing:* a punch over 2 frames reads faster than over 5 frames, and "the faster a move, the less weight".
  - *Pose to pose* is preferable for most game animation.
  - *Secondary action* via additive and partial animation layers.
  - *Exaggeration:* e.g. a held apex on a jump.
  - *Arcs:* deviations from arcs are noticed.
  - *Squash and stretch:* engines often skip bone scale for memory, so express it through pose extension.
  - — [Game Developer: The 12 principles of animation in video games](https://www.gamedeveloper.com/production/the-12-principles-of-animation-in-video-games)
- **Jump clip split (Minecraft-plugin practice):** default states `jump_start` (Once, Override yes), `jump` (Loop, Override yes), `jump_end` (Once, Override yes), `idle` and `walk` (Loop, Override no), `death` (Hold on last frame). — [Model Engine wiki: Animating a Model](https://wiki.mythiccraft.io/modelengine/Modeling/Animating-a-Model)
- **Veloren jump (single procedural airborne pose):**
  - One arm raised `rotation_x(1.9 + slow*0.4)` (about 109°, calc), the other low `rotation_x(-0.5 ...)` (about -29°). Which side is raised alternates via a `switch` sign.
  - Feet split `±0.8` rad (about ±46°) and forward/back offsets of ±5 units.
  - Head pitch 0.25 rad (about 14°).
  - `falling = clamp(vel.z*0.1, -1, 1)` shifts foot height.
  - Small `slow = sin(anim_time*7)` flutter.
  - No separate rise and fall clips.
  - — [Veloren jump.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/jump.rs)
- **Veloren idle:**
  - Breathing is `slow = sin(anim_time * 1.0)`, a period of about 6.3 s (calc).
  - Head and chest bob ±0.3 units. Hands bob ±0.5 vertically and rotate ±0.06 rad (about 3.4°).
  - Head "look" is a stepped pseudo-random yaw ±0.1 rad / pitch ±0.05 rad, changing every 12 s of `anim_time` (`floor(global_time + anim_time/12)`).
  - Chest follows the head look at ×0.6, belt ×-0.1, shorts ×-0.2. Feet are static.
  - — [Veloren idle.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/idle.rs)
- **Minecraft idle arm sway:** `rightArm.xRot += sin(ageInTicks * 0.067F) * 0.05F` (about ±2.9°, period about 94 ticks ≈ 4.7 s at 20 tps, calc). — [Forge forum](https://forums.minecraftforge.net/topic/36177-confirmation-clarification-of-arm-swing-parameters-used-for-model-animation)
- **Attack phases:** anticipation → attack (active) → recovery; in fighting-game terms, startup / active / recovery. — [Capcom SFV frame data column](https://game.capcom.com/cfn/sfv/column/131432?lang=ja); [Prima SFV frame data](https://primagames.com/eguides/street-fighter-v-eguide/primer/reading-frame-data)
- "Too much anticipation will give a nasty feeling of input lag, and too much recovery will make your character feel sticky." Heavy weapons get slower anticipation and recovery. Use a single smear frame, hold the follow-through "a slight moment longer", use subtle freeze frames at impact, and increase overshoot with speed. — [Slynyrd Pixelblog 9: Melee Attacks](https://www.slynyrd.com/blog/2018/9/8/pixelblog-9-melee-attacks)
- Impact slowdown: "2–4 frames of reduced animation velocity" at the contact frame. Animation recovery and mechanical (gameplay) recovery should match exactly. — [MoCap Online sword melee guide](https://mocaponline.com/blogs/mocap-news/sword-melee-animation-guide) (vendor)
- An unattributed frame-table template gives a 25-frame horizontal attack: startup 1–4, active 6–8, recovery 13–25. — [Google Doc (unattributed)](https://docs.google.com/document/d/1i2zTU-0btjdDaTJMucGcmAPAEwuJm_siPdPVMY1zgGY/export?format=pdf) (low confidence)
- **Minecraft-plugin practice:** states blend automatically (walking plus attacking gives a mixed result) unless the attack is marked Override, e.g. "a special attack animation shouldn't combine with idle or walk". — [Model Engine wiki](https://wiki.mythiccraft.io/modelengine/Modeling/Animating-a-Model)

### Inferences
- **Proposed `break` (mining) clip:** right arm only (arm_r, forearm_r, optional item bone), loopable while the button is held.
  - About 0.25–0.4 s per swing at 24 fps (6–10 frames).
  - Key poses: raise/anticipation (arm_r X about -100° to -120°, i.e. up and back; forearm bent about 30°) at roughly 30% of the clip; strike/contact (arm_r X about +10° to +20°, forearm nearly straight) at about 55–60%; overshoot/recovery back to about -30° by the end.
  - Ease: fast-in toward contact (linear or a sharp curve), slow-out after contact (catmullrom).
  - Align the contact key with the server's break tick, or emit an event at the contact time.
  - These values are opinion, derived from Cooper's "fast in, slow out" and the Minecraft-style overhead swing.
- **Jump:** make three clips: `jump_start` (0.1–0.15 s crouch anticipation, kept short because it is player input; many games skip it and go straight to takeoff), `jump_loop`/`fall` (looping airborne pose, optionally rise vs fall chosen by vertical velocity as in Veloren's `falling` term), and `land` (0.15–0.25 s, Once, squash on body then recover). Overlapping action: arms and accessories lag by 1–2 frames.
- **Idle:** 2–4 s loop. Body bob 0.25–0.5 px, arm sway ±2–4°, head micro-look ±3–6° with a stepped or slow change. These are consistent with Veloren and Minecraft amplitudes.
- **Hit reactions:** best authored as a short additive clip (0.2–0.35 s) on body, head and arms, layered over locomotion rather than replacing it, so control is not lost. This is opinion based on Cooper's additive-layer note and on responsiveness.

### Gaps
- No primary source found with numeric hit-reaction timings for stylized characters.
- Cooper's specific blend-frame or control-return numbers were not found in accessible text.

## 4. Secondary motion for accessories (capes, hair/ponytails, wings, tails, dangling items): baked vs procedural springs

### Takeaway
Shipping voxel/blocky games mostly drive capes procedurally from movement: Minecraft Java computes cape angles each tick from velocity, clamped to avoid clipping, and Bedrock drives a cape-flap query. Spring or second-order dynamics (t3ssel8r's f/ζ/r model) is the go-to engine-side technique for rigid-bone tails, ponytails and dangling items. Wings for flight are best baked as flap-cycle clips: downstroke broad and longer, upstroke tight, wrist/tip lagging the root.

### Cited Findings
- **Minecraft Java cape:** recalculated every tick in `LayerCape.doRenderLayer()` from movement, using a vertical and a horizontal angle. Clamping those angles keeps the cape from clipping into the body. — [Mojira MC-75279](https://bugs.mojang.com/browse/MC-75279)
- **Minecraft Bedrock cape:** driven by `query.cape_flap_amount` plus a sine of movement distance. The sideways swing scales with the body–head yaw difference, and the query is nonzero only when moving forward relative to facing. Reported less responsive than Java. — [Mojang bug MCPE-116961](https://bugs-legacy.mojang.com/browse/MCPE-116961) (via search summary)
- Popular mods (Wavey Capes, Palladium Capes) replace the single rigid cape plane with a segmented chain driven by player movement. — [Wavey Capes (GitHub)](https://github.com/PerspectiveMCCodder/Wavey-Capes); [CurseForge: Palladium Capes](https://www.curseforge.com/minecraft/mc-mods/palladium-capes)
- Generic cape and chain physics: a Verlet point chain, where each point keeps its previous position and gravity is applied each step. — [Roblox devforum: cape simulation](https://devforum.roblox.com/t/help-with-cape-simulation-physics/336803)
- **Second-order dynamics (t3ssel8r, "Giving Personality to Procedural Animations using Math"):**
  - f = natural frequency (ωn = 2πf), ζ = damping, r = initial-response factor (zero location).
  - ζ = 1, r = 1 reduces to exponential smoothing. r > 1 overshoots (anticipation-like). Negative r gives an anticipation dip.
  - Solved with semi-implicit Euler.
  - The rotational version on unnormalized quaternions is "not particularly physically correct".
  - — [t3ssel8r Patreon notes](https://www.patreon.com/posts/procedural-video-82487305); [Godot port gist](https://gist.github.com/Andicraft/ab605dda924a0321e755abf8f573ebd7); [VRC docs on second-order dynamics](https://chemicalcrux.github.io/vrc-docs/docs/code/best.crux.animator-dynamics/sources/second-order-dynamics)
- Cooper: procedural physics can handle drag on hair, cloth and similar follow-through elements. — [Game Developer, 12 principles excerpt](https://www.gamedeveloper.com/production/the-12-principles-of-animation-in-video-games)
- **Wing flap cycle:** classic layout with keys at frames 1 and 9 (8 unique frames looping), 3 in-betweens on the upstroke and 5 on the downstroke, so the downstroke is longer. Keep the upstroke tight and non-resistant and the downstroke powerful and broad. The upsweep starts at the wrists and the rest of the wing follows. Offset head and chest so the body bobs against the wings. — [Animation Mentor: birds in flight](https://www.animationmentor.com/blog/tutorial-how-to-animate-birds-in-flight/); [Tuts+ flying bird](https://design.tutsplus.com/tutorials/animation-for-beginners-how-to-animate-a-flying-bird--cms-25209); [UAF physics of flapping](https://ffden-2.phys.uaf.edu/645fall2007_web.dir/debasmita_phys645/flap.html)

### Inferences
- **Recommended split for this project (opinion):**
  - Bake the base poses and cycles: wing flap loop, wing folded idle, cape rest angle.
  - Add procedural spring offsets in Bevy, client-side and cosmetic only, never in `game_sim`. Inputs are body velocity, angular velocity and vertical speed. Apply to cape segments, ponytail segments, tail segments and dangling items.
  - Apply the offset after AnimationGraph evaluation (a system ordered after animation, before transform propagation) so it adds on top of the clip pose.
- **Cape on rigid bones:** use 2–3 segment bones (cape_1, cape_2, …). Target angle = base + k·forward_speed + k2·vertical_speed. Clamp to [rest, rest+~80°] to prevent body clipping, as Minecraft does. Pass each segment through a second-order filter, lower segments with lower f or more lag. Starting points such as f ≈ 2–3 Hz, ζ ≈ 0.4–0.6, r ≈ 0–1 are guesses to tune.
- **Ponytail / tail:** a chain of 2–4 rigid bones, each following its parent's world rotation with a damped spring. Overlapping action comes from each segment lagging the previous one by a phase.
- **Wings (flight):** baked flap loop of about 0.4–0.6 s, downstroke about 60% of the cycle. Wing tip bone lags the root by 1–2 frames (overlap). Body bobs opposite the wing (up on downstroke).
- Spring state is frame-rate dependent: integrate with a fixed substep or semi-implicit Euler using the real dt, and reset on teleport or respawn.

### Gaps
- I didn't find exact Minecraft Java cape equations or Wavey Capes constants in primary source.
- No source compared baked vs procedural cost or quality for MMOs specifically.

## 5. Game animation conventions: looping, root motion vs in-place, additive/layered clips and bone masks, blend times, speed scaling (Bevy specifics)

### Takeaway
Locomotion and idle clips loop and are authored in place, with the character controller (server-authoritative here) moving the entity and playback rate or phase matched to speed. One-shot clips (jump_start, land, hit, death) play once or hold. Layer upper-body actions such as `break` with masks. In Bevy 0.20, mask bit = 1 disables a group, Add nodes do not normalize weights, and AnimationTransitions provides crossfades. Responsive actions get short blends.

### Cited Findings
- **Loop conventions (Minecraft-plugin practice):** idle and walk loop; jump_start, jump_end and spawn play once; jump (airborne) loops; death holds the last frame. — [Model Engine wiki](https://wiki.mythiccraft.io/modelengine/Modeling/Animating-a-Model)
- **Root motion vs in-place:** with root motion, the feet stay planted and speed scales through the root motion. With in-place clips, you must match play rate and blend clips to avoid sliding. — [Unreal forum](https://forums.unrealengine.com/t/the-mismatch-between-animation-speed-and-character-speed/155482) (anecdotal)
- **Bevy 0.20 AnimationGraph:**
  - A DAG of clip, blend and add nodes; weights compound down the tree.
  - API: `add_clip`, `add_clip_with_mask`, `add_blend`, `add_additive_blend`, and `_with_mask` variants.
  - `mask_groups: HashMap<AnimationTargetId, u64>`; bit N means the target is in group N.
  - "Setting a mask bit to 1 disables the animation targets in that group." A target in several groups is masked if any of its groups is masked.
  - Graphs save as RON.
  - — [docs.rs bevy AnimationGraph 0.20.1](https://docs.rs/bevy/latest/bevy/animation/graph/struct.AnimationGraph.html)
- **Bevy node semantics:** Blend nodes normalize child weights to 1.0. Add nodes do not normalize: "each child is multiplied by its respective weight and added in sequence". They are "primarily useful for superimposing an animation for a portion of a rig on top of the main animation." — [docs.rs AnimationNodeType](https://docs.rs/bevy/latest/bevy/animation/graph/enum.AnimationNodeType.html)
- **Bevy `animation_masks` example:**
  - Builds mask groups with `AnimationTargetId::from_names(prefix.chain(suffix))` for every bone along each chain path, then calls `add_target_to_mask_group(id, group)`.
  - Puts all clips under one additive blend node: clip 0 with mask 0 (all groups), the others with `0x3f` (all excluded).
  - Toggles bits per body part: `mask &= !(1 << group)` to enable, `|= 1 << group` to disable.
  - Starts each clip with `player.play(node).repeat()`.
  - Removes `AnimationTargetId`/`AnimatedBy` from bones not assigned to any group, so they don't play every clip at once.
  - — [Bevy examples/animation/animation_masks.rs](https://raw.githubusercontent.com/bevyengine/bevy/main/examples/animation/animation_masks.rs)
- **Bevy `AnimationTransitions`:** `play(&mut player, node, transition_duration) -> &mut ActiveAnimation` fades out existing animations over the duration; `Duration::ZERO` switches instantly. Don't call `AnimationPlayer::play` directly while using it, or it gets "confused". `ActiveAnimation` supports `.repeat()`, `set_repeat(RepeatAnimation::Count(n) | Forever)`, `set_speed()`, `seek_to()`, `pause()`, `replay()`. — [docs.rs AnimationTransitions](https://docs.rs/bevy/latest/bevy/animation/transition/struct.AnimationTransitions.html)
- **Blend length:** blend slightly longer between moves for smoothness, but too long a crossfade hides the anticipation and looks wrong. Faster transitions suit responsive gameplay such as aiming. — [Game Developer: common mistakes in game animation](https://www.gamedeveloper.com/programming/common-mistakes-in-game-animation); [Game Developer: designing animation for speed](https://gamedeveloper.com/art/opinion-designing-animation-for-speed)
- Cooper: letting the animator or designer set the frame where control returns, instead of truncating the clip, keeps follow-through while staying responsive. — [Game Developer, 12 principles excerpt](https://www.gamedeveloper.com/production/the-12-principles-of-animation-in-video-games)

### Inferences
- **Graph layout for this project (design proposal, inferred from the Bevy docs and example):**
  - Root (blend) → `locomotion` blend {idle, walk, run}, with weights from speed and a crossfade via `AnimationTransitions` or manual weights.
  - Root → `actions` subtree holding `break` (masked to exclude everything except arm_r, forearm_r and the item bone).
  - While `break` is active, set the bit of the `right_arm` group on the locomotion clips, so the arm isn't double-animated, and clear it when `break` ends.
  - Because Add sums contributions, disjoint masks are mandatory: arm_r must be animated by exactly one active clip, or the rotations add up. Alternatively, put locomotion and `break` under the same Add node with complementary masks, which is exactly the masks example pattern.
- **Mask groups:** group 0 = head, 1 = body, 2 = right arm (arm_r, forearm_r, hand/item), 3 = left arm, 4 = legs, 5 = accessories (cape/wings/hair).
- `AnimationTargetId::from_names` hashes the **path of `Name`s from the animation root**. Renaming or re-parenting a bone in Blockbench silently breaks clips and masks, so bone names and hierarchy are a contract.
- **Blend times (opinion, common practice):** about 0.15–0.25 s for idle↔walk↔run, 0.05–0.1 s into player-triggered actions (jump, break), 0.1–0.2 s out of actions, 0 s for death or teleport.
- **Speed scaling:** `walk.set_speed(v / v_walk_authored)` within about [0.75, 1.3]. Above the band, crossfade to run. Below about 0.3 m/s, blend toward idle instead of very slow playback (Autodesk stride-control finding).
- **In-place for an MMO:** the server is authoritative over position (AGENTS.md invariant 1), so clips must be in place, with no root translation on the `root` bone in X/Z. Vertical bob goes on `body`, not `root`, so the collider and replication are unaffected.

### Gaps
- No numeric blend-time recommendations from a primary authority (Cooper's book text was not accessible).
- I did not verify how Bevy 0.20 additive nodes treat a clip's rest pose (whether additive clips must be authored as deltas). The docs say only that children are "added in sequence". Test before relying on true additive deltas (e.g. hit reactions).

## 6. Blockbench animation workflow: interpolation, snapping/FPS, loop modes, glTF export (baking), pitfalls

### Takeaway
Blockbench keys are linear (default), catmullrom, bezier or step. Its glTF exporter densely samples any channel containing catmullrom, bezier or Molang keys at the "animation sample rate" setting (default 24/s) and writes LINEAR quaternion tracks. Rotation steps over 180° are auto-subdivided. Loop mode is **not** stored in glTF, so the engine decides looping. For seamless catmullrom loops, duplicate the first key at the end.

### Cited Findings
- **Interpolation enum:** `linear` (default), `catmullrom`, `bezier`, `step`. Bezier keys carry `bezier_left/right_time` (default ±0.1 s) and values. — [Blockbench source keyframe.js](https://raw.githubusercontent.com/JannisX11/blockbench/master/js/animations/keyframe.js). In the UI, diamonds mean linear and circles mean smooth keyframes; the Graph Editor edits curves per channel. — [Blockbench Wiki tips](https://blockbench.net/wiki/guides/blockbench-overview-tips/)
- **Animation properties:**
  - `loop` ∈ {`once`, `loop`, `hold`}; `override` (bool, default false).
  - `snapping` (clamped 10–500, default = setting `animation_snap`, **default 24**).
  - Molang `anim_time_update`, `blend_weight`, `start_delay`, `loop_delay`; loop delay is shown only in loop mode.
  - "Change animation speed" can rescale snapping along with it.
  - — [Blockbench source animation.js](https://raw.githubusercontent.com/JannisX11/blockbench/master/js/animations/animation.js); [setup_settings.js](https://raw.githubusercontent.com/JannisX11/blockbench/master/js/interface/setup_settings.js)
- The playhead snaps to valid frame times by default; hold Ctrl to scrub smoothly. — [Blockbench Wiki tips](https://blockbench.net/wiki/guides/blockbench-overview-tips/). Snapping is per animation since 3.7.0. — [Blockbench 3.7.0 release](https://github.com/JannisX11/blockbench/releases/tag/v3.7.0)
- **Catmullrom loop wrapping:** for a `loop` animation with at least 3 keys, the spline's missing neighbor before the first key is taken as `sorted.at(-2)`, and the one after the last as `sorted[1]`. This assumes the last key duplicates the first. — [Blockbench source timeline_animators.js](https://raw.githubusercontent.com/JannisX11/blockbench/master/js/animations/timeline_animators.js)
- **glTF exporter** (`js/formats/standards/gltf.js`):
  - Export options: encoding (glTF/glb), scale (default `model_export_scale` = 16), embed textures, `armature` (skinned mesh from groups, default **off**), `animations` (default on).
  - If any key in a channel is catmullrom or bezier, or has a non-numeric (Molang) value, the whole channel is sampled every `1/animation_sample_rate` s (setting default **24**, range 1–640), and the original keys are kept.
  - For rotation channels without sampling, consecutive keys differing by more than 180° on any axis are subdivided into `floor(diff/180)+1` steps, so quaternion slerp doesn't take the short way round.
  - Keys with separate pre/post values get an extra key at +0.004 s.
  - Rotations export as quaternion tracks.
  - Position values are divided by the export scale (16 px = 1 unit).
  - Track interpolation is set to three.js `InterpolateSmooth` if any key is catmullrom, or `InterpolateDiscrete` if step.
  - Before export, `Animator.showDefaultPose()` is called.
  - IK chains are sampled per frame at the sample rate.
  - — [Blockbench source gltf.js](https://raw.githubusercontent.com/JannisX11/blockbench/master/js/formats/standards/gltf.js)
- three.js GLTFExporter writes `CUBICSPLINE` only for its own GLTFCubicSpline interpolant and `STEP` for `InterpolateDiscrete`; everything else becomes `LINEAR`. So Blockbench's smooth tracks reach glTF as densely sampled LINEAR. — [three.js GLTFExporter.js](https://raw.githubusercontent.com/mrdoob/three.js/dev/examples/jsm/exporters/GLTFExporter.js). Caveat: Blockbench bundles its own three.js version, which I didn't check line by line.
- Common 3D formats such as glTF and FBX do not support animation expressions, only keyframes. Expressions generally don't work in smooth or bezier keyframes. — [Blockbench Wiki: Animation Expressions](https://www.blockbench.net/wiki/guides/animation-expressions) (via search summary)
- **Other consumers differ:** Model Engine supports linear, smooth and step, but "Bezier keyframes are read … but not yet interpolated, so they currently fall back to linear". It runs at 20 fps internally (set Animation Snap to 20 for 0.05 s steps). — [Model Engine wiki](https://wiki.mythiccraft.io/modelengine/Modeling/Animating-a-Model). Figura does not support Molang keyframes. — [Figura docs](https://docs.figuramc.org/start_here/BlockBench)
- **Known issues:**
  - Flip Animation places mirrored keys using the snapping value, so they can land off-center (doubling snapping fixed it). — [Blockbench issue #2151](https://github.com/JannisX11/blockbench/issues/2151)
  - Keys very close together merge on export. — [Issue #1043](https://github.com/JannisX11/blockbench/issues/1043)
  - A Godot user reported wrong Blockbench glTF animations ("arms go there and legs there"), unresolved; advice was to cross-check in another glTF viewer or Blender. — [Godot forum](https://forum.godotengine.org/t/godot-animation-error-when-exported-as-gltf-from-blockbech-the-animation-is-wrong/110755)

### Inferences
- **Workflow rules for the agent (derived from the source code above):**
  1. Set the animation's snapping, and the global `animation_sample_rate` in Settings → Export, to the same rate: 24, or 30/60 for smoother engine playback. The sampling grid then matches the key grid, and smooth curves are reproduced faithfully.
  2. Every loop clip must have identical keys at t = 0 and t = length on every animated channel. This is needed for seamless glTF looping (glTF has no loop flag) and for Blockbench's catmullrom wrap. Set loop mode in Blockbench for preview only, and set `.repeat()` in Bevy.
  3. Prefer catmullrom for organic motion and linear for snappy impacts. Use step only for deliberate pops, since it exports as glTF STEP. Avoid Molang expressions in clips meant for glTF: they get sampled or lost.
  4. Keep per-key rotation deltas under 180°, or rely on the exporter's subdivision. Avoid authored full spins on one key pair.
  5. Avoid keys closer together than 1/sample_rate (issue #1043).
  6. Keep the armature export option **off** for rigid cube characters, so groups export as a node hierarchy and Bevy animates node transforms directly. Turn it on only if mesh skinning is needed.
  7. After export, verify in a second viewer (Blender or gltf.report) and with a Bevy headless test that clip names, durations and target names match the expected bone list.
- Degrees in Blockbench become quaternions in glTF. Engine-side math (springs, procedural offsets) should work in quaternions or radians; never re-derive Euler angles from the exported glTF.
- Blockbench `override`, `blend_weight`, `anim_time_update` and `start_delay`/`loop_delay` are Bedrock/Molang concepts that the glTF export does not carry. Recreate them in the Bevy graph: blend weights, masks, `set_speed`, delays in game logic.

### Gaps
- I didn't confirm from source whether the glTF exporter writes the animation's `length` when the last key sits before `length`. A three.js AnimationClip gets `animation.length` as its duration, but glTF stores only sampler times, so the clip duration in Bevy is probably the last key time. That is another reason to always key t = length.
- Hytale's 2025–2026 Blockbench/animation documentation and GeckoLib docs were not reviewed within the tool budget.
