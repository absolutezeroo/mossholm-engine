# The craft of smooth, readable player animation for a blocky humanoid

How to read these notes.

- **[M]** measured or documented fact (study, vendor documentation, source or changelog of the thing itself). **[C]** craft consensus. **[O]** one person's opinion or tuning. **[S]** seen only through a search-engine summary: the page was not opened, so check it before quoting it.
- **[Repo]** read or computed here from the worktree. The computations are forward kinematics on `clips.py` and the pivots of `blocky.py`: hip y = 11, knee y = 5.5, so the leg L = 11 texels in two halves of 5.5; feet 4 texels deep.
- **[START]** a starting value proposed by this researcher, inferred from the findings. It is a number to tune in game, not a sourced one. All of these are in the "Inferences" parts.
- Units: 16 texels = 1 block, taken as 1 m. Angles in degrees.
- Already covered by `reports/Professional voxel character craft.md` and not repeated: pivots, key poses of a cycle, Veloren's and Minecraft's amplitudes, t3ssel8r springs, Cooper's twelve principles, Blockbench/glTF traps, Bevy masks. That report itself says its crossfade durations are unsourced; sources are added below.

## What should be done first for the largest visible gain?

### Takeaway
Three things dominate: stop playing one clip on the whole body (legs keep walking while the arms and head act), make head and chest follow the look, and make the feet really hold the ground. The current rig can already do the first two without a new bone, and the third is mostly a correction of the present `walk` and `run` curves.

### Cited Findings
- [M] The features the three reference projects put forward are the same short list: feet that move at the real speed so they do not slide; head and upper body that follow the look; leaning when starting, stopping and turning; animations that flow into each other; cape and lantern physics; per-item holds and swings — [Smooth Player Animations page](https://modrinth.com/mod/smoothplayeranimations). Fresh Animations: Player Extension lists custom head yaw and pitch, a separate walk for slower speeds, backward and strafing versions of walk, run and sneak, tilting/leaning, jump/fall/landing, climbing, wading, treading — [FA Player Extension page](https://modrinth.com/resourcepack/fa-player-extension).
- [M] The absence of layering is an explicit complaint about Better Combat: "it looks too goofy even for minecraft to not use a walk/run animation while attacking and moving at once" — [issue 282](https://github.com/ZsoltMolnarrr/BetterCombat/issues/282). A third-party add-on exists largely to repair this: body and legs keep their own animation during attacks and only the arms switch — [EMF Compat: Better Combat](https://modrinth.com/mod/emf-compat-better-combat).
- [M] Lyra (Epic's sample) separates upper and lower body for the same reason, and ramps the blend weight up the spine instead of cutting at one bone — [Lyra breakdown](https://www.jaydengames.com/posts/ue5-black-magic-game-core-animation/).
- [M][S] Viewers notice very small foot slides: under 21 mm in most conditions (Pražák, Hoyet, O'Sullivan 2011, realistic characters) — [Perceptual evaluation of footskate cleanup](https://diglib.eg.org/items/74844741-a900-4f91-886f-b89bf331cf98/full). That is a third of a texel at our scale.
- [Repo] Defects of the present clips, by order of visibility:
  - **The foot in contact does not move at ground speed.** In `walk` the backswing carries the foot 13.5 texels in 0.225 s, 3.76 blocks/s on average for 4.31 needed, but as a sine: 0 at both ends, 6.2 blocks/s in the middle. In `run`: 4.73 on average for 5.59, peak 8.5. Matching the average speed cannot cure this; the shape of the curve must change.
  - **The body does not come down at contact.** With hips at ±38°, straight legs shorten the reach by 11 × (1 − cos 38°) = 2.3 texels, but `root` drops only 0.5. The lowest corner of the feet is then 0.6 texel above the ground at contact, the sole's centre 1.8. In `run` no corner ever touches the ground (gap 0.45 to 1.23 texels over the whole cycle).
  - **In `walk` the swinging foot is not lifted clear**: near mid-swing it is as low as the supporting one (−0.24 and −0.22 texel), so no leg reads as carrying the body.
  - **Sneaking slides.** There is no sneak clip; `walk` is used with `playback_min` = 0.5 (`crates/game_client/src/character/animation.rs`), so at 1.28 blocks/s the legs play for 2.15.
  - `walk` and `run` have the same period (0.45 s), so they are easy to phase-match, but their cadence is the same too: sprinting does not look faster by its rhythm.

### Inferences
- **Order proposed**, by gain per effort:
  1. **Layers and look.** Legs from locomotion; `body`, `head` and arms composed on top; hips following the movement, chest and head following the look. On the current rig the legs hang from `root` and the head and arms from `body` ([Repo], `blocky.py`), so the `body` box can already turn and lean against the legs. **No new bone is needed.**
  2. **Mining and using, visible on remote players.** The `break` clip exists and is never played.
  3. **Rebuilt gait**: constant foot speed in stance, body bounce taken from the leg geometry, phase driven by distance; then sneak, backward and sideways.
  4. **Lean, start/stop, landing by fall speed** (all procedural, no clip but the landing one).
  5. **Springs**: hair, cape, lantern.
  6. **Holds per item type, idle variety.**
  7. **Attack sequences**, once there is combat.
  8. **Spine bend, feet on uneven ground, hand reaching for the used block**: polish. The leading mod itself added the last two after its rewrite, in version 2.1.0 — [changelog](https://modrinth.com/mod/smoothplayeranimations/versions).
- One automated test follows from the measurements: for each locomotion clip, during stance, |foot speed − ground speed| below 10 % and lowest foot corner within ±0.3 texel of the ground [START].

### Gaps
- No study was found that ranks animation features by visible gain on a blocky character. The order above is a judgment.
- The 21 mm threshold comes from realistic characters seen close; at voxel scale and 5 to 15 blocks away the tolerance is surely larger, by an unknown amount.

## Locomotion: how should the legs, the blending, the starts, the stops and the landings work?

### Takeaway
At 4.31 blocks/s on 11-texel legs the "walk" is physically a jog, so it needs a short flight phase and a fast cadence (about 4 steps/s). Drive the phase by distance travelled, keep the foot at constant speed while it carries, derive the bounce from the leg geometry, and blend gaits only at equal phase.

### Cited Findings
**Gait physics**
- [M][S] Humans change from walking to running near a Froude number v²/(g·leg) of 0.5; duty factor (share of the cycle a foot is on the ground) is above 0.5 in walking, below 0.5 in running — [Transition from walking to running](https://en.wikipedia.org/wiki/Transition_from_walking_to_running), [PMC6224478](https://pmc.ncbi.nlm.nih.gov/articles/PMC6224478).
- [M] Definitions used here: relative stride length = distance of a full cycle / leg length; equal Froude numbers predict similar movements, imperfectly — [Alexander, PMC1571302](https://pmc.ncbi.nlm.nih.gov/articles/PMC1571302).
- [Repo] Leg 0.69 block, real gravity: Froude 0.25 at sneak, 2.75 at walk, 4.6 at sprint. Even with the game's 27.8 blocks/s² the walk is near 1. **Only sneaking is a true walk.**
- [M][S] Self-selected trunk lean in running varies from about −2° to beyond 25° — [EurekAlert, CU Denver](https://www.eurekalert.org/news-releases/771446). Early acceleration goes with more forward lean — [Western Sydney](https://researchers.westernsydney.edu.au/en/publications/transition-from-upright-to-greater-forward-lean-posture-predicts-/).

**Phase matching**
- [M] Unreal's Sync Groups: one leader, the others follow at the same normalised time; with named markers ("left foot down", "right foot down") the clips align on the markers they share, otherwise on scaled length — [Animation Sync Groups](https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-sync-groups-in-unreal-engine) [S].
- [C] Without it, feet land out of step half way through the blend (same page). [O] Mismatched starting feet between directional clips show as a hop at the 50 % blend point — [forum thread](https://forums.unrealengine.com/t/weird-blendspace-animation-when-strafing/1272004/3) [S].
- [M][S] Cooper, *Game Anim*: a front foot slides backward in an idle-to-run blend when the run starts on the wrong foot; start the run with the opposite foot raised. An instant change pops; dedicated start and stop transitions are better — publisher's excerpt seen through a search summary; book page: [Game Anim](https://books.google.com/books/about/Game_Anim.html?id=ZMIZEAAAQBAJ).

**Stride against speed**
- [M] Lyra adjusts the stride length ("Stride Warping") for speed, uses play rate ("Distance Matching") for starts and stops, and blends from the second to the first as the jog is reached — [Animation in Lyra](https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-in-lyra-sample-game-in-unreal-engine).
- [M] Overgrowth: full locomotion from about 13 key poses with cubic or spring interpolation, responsiveness coming from the physics and animation laid on top — [talk page](https://www.gamedeveloper.com/design/video-an-indie-approach-to-procedural-animation), [discussion](https://polycount.com/discussion/136679/procedural-animation).

**Blend durations**
- [M] The only controlled study found: optimal blend length depends on the pair of motions, 5 to 35 frames at 30 fps (0.17 to 1.17 s); viewers preferred it to a fixed 10-frame (0.33 s) blend in 96 % of cases with the phase-based method, 66 % with the velocity-based one; a difference of 7 to 8 frames was the detection threshold (2 to 3 in the later, finer study); and long blends turn a quick punch into a slow one — [Wang & Bodenheimer 2004](https://eecs.vuse.vanderbilt.edu/People/bobbyb/pubs/sca2004wb.pdf), [2005 poster](https://eecs.vuse.vanderbilt.edu/People/bobbyb/pubs/sigposter2005.pdf). Offline motion capture, no player input: an upper bound for a game.
- [O] Tutorials: 0.2 s between locomotion states — [Uhiyama Lab](https://uhiyama-lab.com/en/notes/ue/animbp-state-machine-blend-space-basic/); 0.2 to 0.4 s into idle, shorter from faster states — [MoCap Online, idle](https://mocaponline.com/blogs/mocap-news/idle-animation-game-dev-guide).
- [C] The outgoing clip must still have frames left for the whole blend, and no important pose should come before the incoming clip has real weight — [Common mistakes in game animation](https://www.gamedeveloper.com/programming/common-mistakes-in-game-animation).
- [M] Inertialization: switch the clip at once and let the pose *difference* decay as a post-process; one clip evaluated during a transition instead of two — [Gears of War, GDC 2018](https://gdcvault.com/play/1025165/Inertialization-High-Performance-Animation-Transitions) [S].

**Lean, starts, stops**
- [O] A worked procedural example: lean axis = up × acceleration, angle proportional to acceleration, smoothed over 0.25 s by a critically damped spring, clamped; acceleration over 0.5 s, stop over 0.25 s, yaw over 0.1 s; hips move as a sine whose phase follows speed, with roll at half the bounce frequency. The author calls these amplitudes exaggerated for demonstration — [Little Polygon](https://blog.littlepolygon.com/posts/loco1/).
- [M] Lyra derives its additive lean from the yaw rate — [Lyra breakdown](https://www.jaydengames.com/posts/ue5-black-magic-game-core-animation/).
- [M] Both reference projects have it: "leans forward and back when you start and stop, leans into sharp turns" — [SPA changelog 2.0](https://modrinth.com/mod/smoothplayeranimations/versions); "tilting/leaning" — [FA Player Extension](https://modrinth.com/resourcepack/fa-player-extension).

**Landing**
- [M] Fresh Animations had to fix its landing "to reset when falling down blocks quickly" — [changelog 1.1.0](https://modrinth.com/resourcepack/fa-player-extension/versions). Going down stairs is the test case.
- [O] About 0.1 s into the landing for weight — UE tutorial [S].

### Inferences
**The formula that stops sliding.** With hip amplitude A, stance travel is E = 2·L·sin A; the stride (full cycle) is E / duty; the period is stride / speed. So for a given speed, choose A and duty, and the period follows. Table for L = 11 texels, straight-leg approximation [computed]:

| Gait | Speed (blocks/s) | Hip amplitude A | Duty | Stride (blocks) | Period (s) | Steps/s | Body drop at contact, straight legs |
|---|---|---|---|---|---|---|---|
| Sneak | 1.3 | 25° | 0.62 | 0.94 | 0.72 | 2.8 | 1.0 texel |
| Slow walk | 2.2 | 30° | 0.55 | 1.25 | 0.57 | 3.5 | 1.5 |
| Walk (jog) | 4.31 | 40° | 0.42 | 2.10 | 0.49 | 4.1 | 2.6 |
| Sprint | 5.59 | 48–52° | 0.36–0.38 | 2.7–3.0 | 0.48–0.54 | 3.7–4.2 | 3.6–4.2 |
| Backward | 4.31 | 32° | 0.45 | 1.62 | 0.38 | 5.3 | 1.7 |
| Sideways | 4.31 | 30° | 0.50 | 1.37 | 0.32 | 6.3 | 1.5 |

Backward and sideways at full speed need a frantic cadence on short legs. Either the simulation slows them, or the hips turn towards the movement (next section) so that the forward gait does most of the work; the second needs no gameplay change.

**Rules for the clips** [START]
- *Stance*: the foot travels back at constant speed, so the hip angle is asin of a straight line, close to linear, not a sine. The sine belongs to the swing.
- *Swing*: knee bend peaks early (about 35 to 40 % of the swing), leg almost straight again at 90 %; clearance of 1.5 texels (walk), 3 (sprint), 0.7 (sneak). Knee peak 50–60° walk, 90–100° sprint, 30° sneak.
- *Stance knee*: 10–15° at contact, 20–25° just after, 10° at push-off. It hides part of the body drop: the body then moves 1 to 1.5 texels in walk, 2 to 2.5 in sprint, twice per cycle, low just after contact, high in flight or at passing.
- *Bounce derived, not keyed*: root height = whatever puts the supporting foot's lowest corner on the ground. The generator can compute it.
- *Counter-motion*: the present choices (`body` yaw ±5° walk, ±8° sprint, countered by the head) are sound. Arms lag the opposite leg by 5 to 8 % of the cycle, forearms by 5 % more: the cheapest overlap there is.
- *Sprint against walk*: tell them apart by lean (−4° against −14°), elbows (20–30° against 80°) and stride, not by cadence.
- *Sneak*: knees bent all along (hip +25°, knee −45° added), body −20 to −25°, head raised by as much so the look stays right, arms ±12°, no flight.
- *Backward*: not the forward clip reversed only. Shorter stride, body −2 to +3° (upright), arms ±15–20°, knee lift lower. A reversed clip is an acceptable first version.
- *Sideways*: hips turned up to 45° towards the movement plus legs swinging in the movement's plane; no crossed-leg clip needed.

**Playback** [START]
- phase += distance travelled / stride(speed). Never time. Teleports and corrections above 1 block add no phase.
- stride(speed) is interpolated from the table; amplitude scales with it. Clip playback speed stays free only within about ±20 %; beyond that change the amplitude. Below 0.5 block/s fade to idle.
- Walk to sprint: weight = smoothstep over 4.4–5.4 blocks/s, both clips sampled at the same phase (0 = right foot contact everywhere), weight itself smoothed with a 0.08 s half-life.

**Blend durations** [START]

| Transition | Duration |
|---|---|
| Idle → walk, walk ↔ sprint, ↔ sneak | 0.15 s |
| Any → idle | 0.20–0.25 s |
| Any → jump, attack, use | 0.05–0.08 s |
| Any → fall | 0.20 s |
| Fall → land | 0.04–0.06 s |
| Upper action layer: in / out | 0.06–0.10 s / 0.15–0.25 s |
| Into swim, climb, fly | 0.25–0.30 s |
| Teleport, respawn, death | 0 |

**Start, stop, turn-in-place**
- Start: no separate clip at first. Set the phase so the first step is a passing pose (one foot already leaving), plus the acceleration lean.
- Stop: finish on the nearest contact or passing pose, blend to idle in 0.2 s, let the lean overshoot backward and settle. This is the visible "weight".
- Turn-in-place: see the orientation section.

**Lean** [START]
- Pitch from forward acceleration, roll from yaw rate × speed. The physical angle atan(a/g) gives 38° for a start over 0.2 s, far too much: use about a quarter, clamped to ±8° pitch and ±10° roll. Smooth the acceleration with a 0.06–0.08 s half-life, then a spring of 2 to 2.5 Hz, ζ 0.6–0.7, for a single small overshoot.
- Apply to `body` first; the hips take a third at most, otherwise the feet leave the ground.
- Compute it from the smoothed displayed velocity. Remote velocities arrive in steps, and their raw derivative would shake.

**Landing by impact speed** (game gravity 27.8; v = √(2gh)) [START]

| Fall | Impact speed | Response |
|---|---|---|
| ≤ 0.6 block (step, slab) | < 6 blocks/s | nothing, or 0.5 texel of dip |
| 1.25 (a jump) | 8.3 | root −1.5 texel, knees 35°, 0.20 s, additive, legs keep walking if moving |
| 3 | 13 | root −3, knees 70°, body −15°, 0.30 s |
| 5 | 17 | root −4, knees 95°, body −25°, arms out and down, 0.45 s |
| ≥ 10 | ≥ 24 | same pose as 5 with a hand down, 0.6 s, only if standing still |

Make it an **additive layer whose weight follows impact speed**, not a state: today `land` only plays when the character stops. Lowest point at 25–30 % of the duration, overshoot of +0.4 texel, then rest. Must never lock movement.

### Gaps
- No source gives stride or cadence for a stylised 0.7 m-legged character; the table is geometry, not observation.
- The *Animator's Survival Kit* and the full text of *Game Anim* were not accessible; the numbers of the Overgrowth talk were not obtained (video only).
- Whether the replicated velocity is smooth enough to feed the lean without extra filtering was not measured.

## Body orientation: how should the head, chest and hips share the look and the movement?

### Takeaway
Head first, chest second, hips last. Hips follow the movement, chest and head share the look, and standing still the feet stay planted until the difference passes a threshold (about 50 to 60°), after which the body steps round. Every system seen follows this scheme; the exact angles vary.

### Cited Findings
- [M] Minecraft (modding documentation, 2015): when moving, the body points to the movement at once; when standing, after a short delay it slowly turns to the head's direction. Head held within ±90° of the body, or ±75° under the look controller — [Entity rotations and animation](https://greyminecraftcoder.blogspot.com/2015/07/entity-rotations-and-animation.html). Documentation of Minecraft's mob code gives 75° as the default maximum head-to-body angle — [Yarn docs](https://maven.fabricmc.net/docs/yarn-1.21+build.7/net/minecraft/entity/mob/RavagerEntity.html) [S].
- [M, secondhand] For the **player**, sources disagree: 75° in 1.8.9 according to [ferrocraft issue 937](https://github.com/i098/ferrocraft/issues/937), which adds that the body does not move inside that range; 50° for recent versions according to a reviewer's note in a [Horizon pull request](https://github.com/horizon-rust/horizon/pull/22794) [S]. Neither is Mojang's own statement. Not verified in the game.
- [M] A dragon mod that reproduces the rule documents its values: still for 20 ticks (1 s), the allowed angle shrinks from 90° to 0; a head movement above 15° restarts the wait — [TheGreyGhost gist](https://gist.github.com/TheGreyGhost/b5ea2acd1c651a2d6350).
- [O] A Luanti player-animation patch clamps head to body at 54° and comments that anything under 81° "looks good" — [playeranim PR 5](https://github.com/minetest-mods/playeranim/pull/5).
- [M] Lyra: at rest, the actor's rotation is fully cancelled by a "root yaw offset" so the feet stay planted; held during a start; blended out in the run cycle. The turn-in-place clip depends on the angle *and on how long the player waited* — [Animation in Lyra](https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-in-lyra-sample-game-in-unreal-engine). The offset is clamped because a large one over-twists the spine, at the price of sliding feet when the camera turns too fast [S]. A write-up of a derived project gives a 50° trigger — [Lyra ALS](https://banming.github.io/GameEngine/Unreal/animation/LyraALS.html) [S]; another breakdown shows 60° as the limit that ends a start — [Lyra breakdown](https://www.jaydengames.com/posts/ue5-black-magic-game-core-animation/).
- [M] "Orientation Warping" bends the lower body to the movement angle while the upper body keeps its aim; it exists to cover missing directional clips (Epic page above).
- [M] Human walking: the head turns into a turn before the trunk, about 1.1 m before the obstacle for turns up to 135°, and stays more turned than the trunk throughout — [Sreenivasa 2008](https://doi.org/10.1007/s00221-008-1525-3). At 90° corners gaze and head lead by about 1 s — [Grasso 1998](https://doi.org/10.1016/s0304-3940(98)00625-9). Head before trunk by 0.2 to 0.6 s [S].
- [M] What goes wrong when it is done badly: head stuck to the side after an item animation — [SPA issue 40](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/40); all body parts tilting when attacking while looking straight up or down, "painfully noticeable" in multiplayer — [Better Combat issue 138](https://github.com/ZsoltMolnarrr/BetterCombat/issues/138); arms aiming away from the arrow's real path — [SPA issue 2](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/2); equipment animations breaking when the camera turns fast — [FA changelog](https://modrinth.com/resourcepack/fa-player-extension/versions).
- [O] Backward diagonals are the classic trouble spot of strafing; eight directions or turning the body are the usual cures — [forum](https://answers.unrealengine.com/questions/108813/view.html), [forum](https://forums.unrealengine.com/t/blend-space-backward-strafe-oddities/379595/2) [S].

### Inferences
Rules proposed [START]. Look yaw ψ, movement yaw μ, hips h, all wrapped to ±180°.

- **Moving**: δ = μ − ψ. If |δ| ≤ 90° the legs go forward and the hips aim at ψ + clamp(δ, ±50°). Above, they go backward and the hips aim at ψ + clamp(δ ∓ 180°, ±50°). Hysteresis: switch at 100° going up, 80° coming down, otherwise a sideways walker flickers. The angle the hips do not cover is given to the *plane* of the leg swing.
- **Standing**: hips locked in the world. When |ψ − h| > 55°, or after 1 s without look movement if |ψ − h| > 15°, turn to face ψ in 0.30–0.40 s with two small steps (feet lifted 1 texel, one after the other). If the look runs away beyond 90°, drag the hips to stay at 90°.
- **Share of the look**: chest takes 40 % of ψ − h, clamped to ±35°; head takes the rest, clamped to ±60° from the chest. Pitch: chest 20–25 % (clamp ±15°), head the rest (clamp ±70°).
- **Lag** (half-lives, critically damped): head 0.03–0.05 s, chest 0.09–0.12 s, hips 0.10–0.15 s. Same order as in humans. The head must stay close to the truth: other players read where someone looks. The present `turn_rate` of 12/s is a half-life of 0.058 s on the whole model.
- **Aiming and mining override the sharing**: the arm that acts is oriented by look pitch and yaw after the layers, so that hand, tool and target agree. Only arms and head take the full pitch; the legs none.
- Sprinting: chest share drops to 20 % and hip clamp to 35°, as sprint is mostly forward.
- Swimming, climbing: hips fixed by the posture; head only, clamp ±45°.
- Limits are per body and belong in data: another body may have no neck.

### Gaps
- The player's exact rule in current Minecraft (angle, easing per tick) needs an observation in the game. The often-quoted 0.3 per tick easing was not confirmed in a citable source.
- No published head/chest/hip split was found for third-person games; 40/60 is a guess.

## Secondary motion: which parameters for hair, cape and lantern, and what keeps an idle alive?

### Takeaway
Use half-lives and frequencies, not stiffness constants; hang things as damped pendulums driven by the acceleration of their attachment, clamp them, and integrate at a fixed step. Breathing at 3 to 4 s per cycle and rare small events do more for an idle than a longer loop.

### Cited Findings
- [M] A damper written `lerp(x, target, damping·dt)` depends on frame rate; the exact form uses a half-life: `lerp(x, target, 1 − 2^(−dt/halflife))`. Springs can be driven by half-life plus frequency or damping ratio, with exact, stable integration — [Spring-It-On](https://theorangeduck.com/page/spring-roll-call).
- [M] Frame-rate dependence is a real defect in this very field: FA fixed "some animations being affected by fps" — [changelog](https://modrinth.com/resourcepack/fa-player-extension/versions).
- [M] SPA's rewritten cape: complaints it fixes are shaking in the air, tearing in fast falls, twitching on jumps, not settling after a stop, clipping the body; the cape file gained `damping`, `stiffness` and `steps_per_second` (a fixed step) — [changelog 2.1.0](https://modrinth.com/mod/smoothplayeranimations/versions).
- [O] Values published elsewhere are not portable between tools: Dynamic Bone settings by one user, damping 0.41 and elasticity 0.1 for plaits, 0.14 / 0.015 / stiffness 0.75 for a mohawk — [DAZ forum](https://www.daz3d.com/forums/discussion/comment/6439176/) [S]; VgoSpringBone defaults drag 0.2, stiffness 1.0 — [readme](https://github.com/izayoijiichan/vgospringbone) [S].
- [M][S] Resting adults breathe 12 to 20 times a minute, so 3 to 5 s per breath — [American Lung Association](https://www.lung.org/blog/respiratory-rate-vital-signs).
- [O] Vendor guide for idles: 15–20 breaths/min relaxed, 20–25 alert; 1–2 cm of chest travel; weight shift over 4–8 s; loop 2–4 s simple, 8–12 s with weight shift; a one-shot fidget every 30–60 s at random — [MoCap Online](https://mocaponline.com/blogs/mocap-news/idle-animation-game-dev-guide).
- [O] Breathing and standing firmly are the two things that make a still character look alive; compares Lara 1996 (no breathing) with Link 1998 — [Game Developer](https://www.gamedeveloper.com/design/stand-firmly-breathe-deeply-the-two-secrets-that-make-your-game-character-looks-alive).

### Inferences
**What a pendulum should do** (f = √(g/ℓ)/2π) [computed]: lantern on a 0.35-block handle 0.84 Hz under real gravity, 1.4 Hz under the game's 27.8; cape of 1 block (as a rod) 0.6 / 1.0 Hz; hair tail of 0.5 block 0.7 Hz before its own stiffness.

| Part | Frequency | ζ | 95 % settled in | Driven by | Clamp |
|---|---|---|---|---|---|
| Hair tail | 2.5 Hz | 0.5 | 0.38 s | head's angular and linear acceleration | −10° (into the back) to +60°, ±25° sideways |
| Cape (first segment) | 1.5 Hz | 0.4–0.5 | 0.8 s | velocity (drag) + acceleration | +4° to +80°, ±20° |
| Cape, each lower segment | same | same | | previous segment | ±25° from it |
| Lantern, in hand | 1.2–1.4 Hz | 0.2–0.25 | 1.6 s | hand acceleration, two axes | ±50° |
| Belt items | 3 Hz | 0.6 | 0.27 s | `body` acceleration | ±15° |

All [START]. A quicker, better damped part reads as light; a slow, badly damped one as heavy.

- Rest angle of cape and hair = k × forward speed: +8° at walk, +35° at sprint, +50–60° in fast fall or flight, reached through the spring.
- Fixed inner step of 1/60 s or finer, at most 4 steps per frame, then snap. Reset on teleport, respawn, body change and when the character comes back into view.
- Beyond about 24 blocks drop the springs and keep the rest angle; beyond 48 drop idle layers too [START].

**Idle** [START]
- Breath layer always on, additive, over every state: period 3.6 s ± 10 % per player, inhale 40 %, exhale 45 %, pause 15 %. Chest pitch 1.2°, arms out 1–1.5°, root 0.25 texel (1.5 cm). After sprinting: period 1.8 s and amplitude ×2, returning over 6 to 8 s.
- Phase offset from the player id: a crowd must not breathe together.
- Weight shift every 5 to 9 s: root 0.4 texel sideways, `body` roll 1.5°, over 0.8 s.
- Small gaze changes only when the look has not moved for 3 s, at most ±6°, and never on a player who is aiming: false gaze is misinformation in multiplayer.
- One fidget per 25–60 s, 3 to 5 variants, at once cancelled by any input. Items may bring their own.

### Gaps
- No measured data on preferred spring values for game capes or hair; the frequencies are derived from pendulums, then adjusted.
- "Making Characters more Alive", a study of idle animation, exists but was not accessible.

## Upper-body layers: how should mining, placing, using, eating and holding be built?

### Takeaway
One arm-and-chest action layer over the locomotion legs, one persistent hold pose under it, and a swing whose period stretches slightly so that a strike always lands on the server's break tick. On a remote player the swing is read from the chest and the pause at the top, not from the hand.

### Cited Findings
- [M] Vanilla's hand swing lasts 6 ticks (0.3 s); a mod exists only to make it 5 because it "feels too slow" — [Five Duration Swing](https://modrinth.com/datapack/five-duration-swing). Swing speed ignores mining fatigue when haste is present, so swing and break time disagree — [MC-118859](https://bugs.mojang.com/browse/MC-118859) [S]; above haste 3 the swing no longer plays — [MC-269291](https://bugs.mojang.com/browse/MC-269291) [S].
- [M] SPA gives pickaxes, axes and shovels their own swings, dedicated holds for torches, lanterns and spears, and lets the player pick the animation of any item, modded ones included; animation packs key only some bones, "everything else keeps playing as before" — [page](https://modrinth.com/mod/smoothplayeranimations), [creator guide](https://smooth.n7k2mrelay.xyz/).
- [M] Players ask for: a speed setting per tool animation — [issue 19](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/19); switching off eating and drinking alone — [issue 4](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/4); a hand-swap animation — [issue 12](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/12).
- [M] SPA 2.1.0: the hand goes out to the door, lever or chest that was touched, "rests there a moment and comes back; the elbow bends, the forearm never twists" — [changelog](https://modrinth.com/mod/smoothplayeranimations/versions).
- [M] Holding hides the view if done carelessly: two-handed idle poses block half the screen with a first-person body — [Better Combat issue 515](https://github.com/ZsoltMolnarrr/BetterCombat/issues/515).
- [M] Better Combat turns off its weapon idle poses while swimming and while using an item — [changelog](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.20.4/CHANGELOG.md).
- [Repo] The current `break` clip: 0.45 s, right arm only, held at the top from 0.08 to 0.16 s, contact at 0.24 s (53 %), then 0.21 s of recovery. Good proportions, but neither the chest nor the head takes part.

### Inferences
**Layer order** (later ones win on the bones they key; additive ones add) [START]
1. Locomotion: all bones.
2. Orientation: hips, chest and head sharing.
3. Hold pose of each hand: arm and forearm, replacing the locomotion arm with a weight of 0.6 (light one-handed tool: some swing remains), 0.9 (torch, lantern), 1.0 (two hands, bow).
4. Action: mining, placing, using, eating, attacking. Arms at weight 1, `body` additive, legs never, except for committed heavy attacks while standing.
5. Reactions, additive: hurt, landing, breath, lean.
6. Aim correction of the acting arm. 7. Springs.

**Keeping the swing on time.** Nominal period P (0.45 s), contact at φ = 0.53, break time T. Choose the number of swings N that brings P′ = T / (N − 1 + φ) nearest to P, and play at P′. The last contact then falls exactly on the break. For T ≥ 0.55 s, P′ stays within about ±20 % of P [computed]. For shorter T:
- T < 0.15 s: no wind-up; start at the contact pose and play the recovery only.
- 0.15 s ≤ T < 0.55 s: a single swing whose *wind-up* is fitted to T (compressed below 0.24 s, held longer at the top above); strike and recovery keep their speed. Two swings do not fit: the period would fall to 0.6 × P.
- Several instant blocks in a row: loop at no less than 0.25 s and let blocks break between swings. A blur reads as nothing.
- T changes during mining (tool, status): recompute from the present phase and spread the correction over the rest; never jump.
- The server cancels or refuses: finish the current recovery, blend out in 0.15 s. Do not rewind.

**Remote mining that reads at 10 blocks**
- Chest: yaw 8–12° back in the wind-up, 10–12° forward at the strike, pitch −6°; head stays on the block. It enlarges the silhouette change with no larger arm arc.
- Hold the top for 15–20 % of the period; strike in 0.06–0.08 s (two frames at 30 fps, so that a slow machine still shows it).
- Bounce of 5–8° at contact with stone-like blocks, none in soft ones: the tool "bites".
- Fire particles and sound from the contact marker, not from a separate timer.
- Alternate two swings differing by ±6° of yaw and 5 % of time.
- By tool: pickaxe overhead in the vertical plane; axe diagonal, more chest yaw (±18°); shovel low push then lift, forearm-led, 0.55 s; empty hand short jab, 0.35 s.

**Other actions** [START]

| Action | Total | Shape |
|---|---|---|
| Place a block | 0.22–0.25 s | forward push, contact at 35–40 %, chest yaw 5°; repeats without returning fully |
| Use (door, lever) | 0.35 s | reach in 0.12, rest 0.06, back in 0.17 |
| Eat | whole duration | raise in 0.20 s, bites every 0.25–0.30 s of ±8° at the forearm with a 3° head nod, lower in 0.20 s |
| Draw a bow | server's draw time | both arms at look pitch, chest turned 35–45° sideways; pose driven by draw *fraction*, tremor of 0.5° once full; release 0.05 s then 0.2 s |
| Switch item | 0.25–0.30 s | lower 0.10, swap out of sight, raise 0.17 |

**Holds** [START] (degrees, + is forward): light tool, arm +15, forearm +25. Torch, arm +55, forearm +35, tilted 10° outwards, 30 % of the walk swing. Lantern, arm +35, forearm +20, the lantern itself on its spring and hanging straight down whatever the arm does. Two hands, main arm +40, other arm +45 brought in 25°, no walk swing, bounce moved to the chest (1.5°). Block in hand, arm +25, forearm +45.

- Everything here can be data: per clip a mask, an `in`/`out` time, markers (`contact`, `cancel_from`), and a `fit` rule: fixed, loop on contacts, or scrub by progress.

### Gaps
- No source measures how readable a mining swing is at distance; amplitudes come from general silhouette advice.
- How much of the break time the client knows at the start of mining in this project was not examined.

## Attack sequences: which proportions, windows and effects, and how to stay honest with a server that decides?

### Takeaway
Short wind-up, very short strike, long recovery that can be cancelled late; play the wind-up at once on input and reserve every proof of a hit (freeze, reaction, sound of impact) for the server's answer. A 0.15 to 0.2 s wind-up is long enough to hide a normal round trip.

### Cited Findings
**Proportions**
- [M] Better Combat: the wind-up went from 50 % to 25 % of the weapon's cooldown so that "attacks are faster to initiate"; 50 % is still offered as "realistic" — [changelog 1.5.1](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.20.4/CHANGELOG.md), [server config](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/common/src/main/java/net/bettercombat/config/ServerConfig.java). Walking speed is halved during an attack, applied smoothly. A combo resets after 3 × the weapon's cooldown.
- [M] Changing that ratio without re-timing the clip makes picture and hit disagree — [issue 588](https://github.com/ZsoltMolnarrr/BetterCombat/issues/588).
- [O] Vendor guide at 30 fps: light attack 20–35 frames in all (0.67–1.17 s) with a 6–12 frame swing; heavy 45–80 frames (1.5–2.7 s) with a 12–24 frame swing; light anticipation 0.1–0.2 s; trail starts with the strike, not in the wind-up; hit reaction 0.3–0.5 s — [MoCap Online, sword](https://mocaponline.com/blogs/mocap-news/sword-melee-animation-guide). Slow for our cadence: a survival sandbox attack is nearer 0.5–0.6 s.

**Cancels and combos**
- [M] Two methods: *buffered* (input stored, executed when the window opens) and *instant* (accepted only inside the window). Example of a 60-frame attack with hits on frames 15–20: next attack buffered from 0 to 21, instant from 21 to 60, block allowed throughout. God of War cancels most basic attacks before the hit, specials only after — [Combat Canceled](https://www.gamedeveloper.com/pc/combat-canceled-i-god-of-war-i-action-game-design).
- [O] Open the combo window at about 70 % of the recovery (MoCap Online, sword).
- [M] SPA 2.1.0: "the next strike can start as soon as the big motion of the last one is done, without waiting out its tail" — [changelog](https://modrinth.com/mod/smoothplayeranimations/versions).
- [M][S] Input buffers: 10 frames (0.17 s) at the end of most moves in Smash — [SmashWiki](https://www.ssbwiki.com/Buffering).

**Hit-stop**
- [M] Values in shipped games: Guilty Gear Xrd 7 frames light, about 10 heavy (0.12 / 0.17 s) — [Lin et al. 2022](https://arxiv.org/abs/2208.06155). A usual scale of 8/12/16 frames — [Impact Freeze](https://sonichurricane.com/?p=1043) [S]. Vendor guide: 1–5 frames.
- [M] The same paper, from a language model over Steam reviews and not an experiment: hit-stop, coherent sound and camera control weigh most in how impact is felt.
- [M] One experiment: 15 or 16 participants, best-liked mean 0.37–0.39 s, unpleasant boundary 0.54–0.55 s — [Tomizawa & Ishikawa 2024](https://scitepress.org/publishedPapers/2024/124614/pdf/index.html). It prolonged the *enemy's vanishing* in a solo game: not comparable to a freeze of the attacker, and **not to be used as a target**.
- [M] Sakurai: both sides freeze for the same time; the victim shakes, sideways on the ground, vertically in the air, decreasing; hit boxes do not follow the shaking; a maximum is needed; projectiles get less; **in a free-for-all long freezes expose the frozen pair to a third player**, and games with many enemies use little — [column translation](https://sourcegaming.info/2015/11/11/thoughts-on-hitstop-sakurais-famitsu-column-vol-490-1/).

**Latency**
- [M] Halo: Reach grenades: waiting for the host before playing the throw felt unresponsive; the final version plays the throw at once and shows the grenade only when the host agrees, and players did not perceive the lag there. The rule: "Where am I hiding the lag? Can players perceive it there?" — [Wolfire's session summary](http://blog.wolfire.com/2011/03/GDC-Session-Summary-Halo-networking).
- [O] For remote viewers, the wind-up can be cut short on arrival to make up the delay — [gamedev.net](https://gamedev.net/forums/topic/634003-alternate-solution-to-valve39s-lag-compensation-for-melee-combat/4998138/) [S].

### Inferences
**Timing** [START]

| | Wind-up | Strike | Recovery | Total |
|---|---|---|---|---|
| Light (one hand) | 0.12–0.15 s (25 %) | 0.07–0.10 s (15 %) | 0.30–0.35 s (60 %) | 0.55 s |
| Heavy (two hands) | 0.30–0.35 s (32 %) | 0.10–0.12 s (12 %) | 0.50–0.60 s (56 %) | 1.0 s |
| Last of a combo | × 1.4 | same | × 1.4 | |

- Contact marker at 60 % of the strike. Ease-out into the wind-up, a hold of 0.03–0.05 s, strike almost linear, long ease-out.
- Chest leads: chest yaw starts 0.02–0.04 s before the arm, the head stays on the target. Chest ±25–35°, the arm crosses the body's midline.
- Each strike ends where the next begins (right-to-left, then left-to-right): no return to rest inside a combo.
- Input buffer 0.15–0.20 s. Combo window from the end of the follow-through (about 35–40 % of the recovery) to the end + 0.4 s. Movement and jump never locked in light attacks; walk 0.5–0.7 × as a *simulation* rule if wanted, never as an animation effect.
- Hit-stop in multiplayer: **visual only**, on the attacker's arm and weapon and on the victim's shake, 0.05–0.08 s light, 0.10 s heavy, capped at 0.12 s. Position, legs, camera and simulation go on. Catch the clip up during recovery so its end stays on schedule. No global time slowdown.
- Trail: from strike start to contact + 0.05 s, fading in 0.12 s; swept from sampled poses at a fixed step, or a fast strike draws a polygon.

**Who shows what, when** [START]
- *Attacker*, on input: wind-up, strike, trail, whoosh, all predicted. On the server's answer: hit-stop, impact sound, particles, victim's flash. Answer early (round trip shorter than wind-up): keep it until the contact marker. Answer late by up to 0.15 s: play the effects at once, without freeze. Later than that: only the victim's reaction. No answer: it was a miss, and the clip already looks like one.
- Never predict the impact on another player: a taken-back hit is worse than a late one.
- *Remote viewer*: the message carries the attack's start tick. On arrival with an age e, start with the wind-up shortened by e, down to a minimum of 0.06 s; the strike and the contact marker are never skipped. Beyond that, start at the strike.
- *Victim*: reaction at the server's message, additive 0.25–0.30 s, chest and head away from the hit's direction, 12–15°, legs free.
- The clip never decides a hit (INV-01). The server owns the contact tick; the clip is stretched to it, and a test compares both.

### Gaps
- No controlled study of attacker freeze in multiplayer melee was found.
- The primary Halo recording was not watched; the summary is by another developer who attended.
- For Honor's and Chivalry's published timings were not pursued.

## First person: what should players see of it themselves, and how to avoid sickness?

### Takeaway
Show the player their arms and items only, driven by the same action clips but posed for the camera; never move the camera with the body animation; give bob, sway and shake sliders that go to zero. Reduced motion must not change what others see.

### Cited Findings
- [M] Xbox Accessibility Guideline 117: avoid camera shake, camera bob and motion blur or give an option to switch them off; avoid repetitive side-to-side or up-and-down movement such as weapon sway or bob unless it is core to the game; adjustable field of view; no forced automatic camera. Examples of sliders from 0 to 100 % (Halo Infinite) and head-bob sliders (Elder Scrolls Online) — [XAG 117](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/117) (archived page; Microsoft points to [docs.xbox.com](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-117-visual-distractions-motion) for the current one).
- [M][S] Evidence on bob is mixed, and from VR headsets, not monitors: a study found bobbing alone did not significantly reduce sickness, and that bob with step sounds raised presence — [Simulated bobbing](https://www.sciencedirect.com/science/article/abs/pii/S014193822400307X); a 41-participant study found *more* sickness with a head-bobbing navigation — [Springer](https://link.springer.com/chapter/10.1007/978-3-030-23560-4_47).
- [M] Vertical oscillation strengthens the illusion of moving, more so with larger amplitude and frequency (7 subjects, treadmill) — [Wang 2021](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC8145014/). In fore-and-aft oscillation, velocity rather than frequency or amplitude drove sickness — [Chen 2016](https://www.ieda.ust.hk/dfaculty/so/pdf/Ergo-Chen-et-al-2016-vol59-no4.pdf) [S].
- [M] Failures reported when third-person clips are shown in first person: the player's own head seen from behind during a swing — [559](https://github.com/ZsoltMolnarrr/BetterCombat/issues/559), [409](https://github.com/ZsoltMolnarrr/BetterCombat/issues/409); arms floating at FOV 90 — [354](https://github.com/ZsoltMolnarrr/BetterCombat/issues/354); the weapon not pointing where the hit is — [259](https://github.com/ZsoltMolnarrr/BetterCombat/issues/259); shield in the way — [70](https://github.com/ZsoltMolnarrr/BetterCombat/issues/70).
- [M] FA added its own first-person hand animations in 1.1.0 rather than reusing the third-person ones — [changelog](https://modrinth.com/resourcepack/fa-player-extension/versions).

### Inferences
[START]
- First person draws arms and held items, with a separate fixed field of view (about 70°) so the player's FOV setting does not stretch them. Head, hair, cape hidden; full body kept for shadows and mirrors-like views.
- Same clip timing and markers in both views; separate first-person poses for holds. One contact instant, two pictures.
- Shown in first person: mining, placing, using, eating, attack, item switch, landing dip of the *hands*. Not shown: breath, chest twist, lean, hit-stop on the camera.
- Camera: no roll, no bone attachment. Eye height changes (sneak, step up) smoothed over 0.10–0.15 s: a comfort measure, not an effect.
- Bob, if any: hands by default, camera off by default. If the camera bobs: vertical 0.02–0.03 block at most, no roll, frequency = steps/s of the gait, faded in over 0.3 s. At 4 steps/s a larger amplitude means high velocities, which is what the studies blame.
- Settings: camera bob 0–100 % (default 0), hand bob and sway 0–100 % (default 50), shake 0–100 %, FOV change when sprinting 0–100 %, and one "reduced motion" switch setting them all to 0 and cutting trails' brightness and fidgets.
- Another setting that players of these mods ask for: animations of *other* players off or simplified, for performance — [SPA issue 29](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/29).

### Gaps
- No monitor-based study of first-person walking bob with amplitudes was found.
- The two VR papers were read through summaries only.

## Bending torso or not: what does a spine bend add, and how are joints closed without skinning?

### Takeaway
Not first. Twisting and leaning the single `body` box against the legs gives most of the effect. A mid-torso bend mainly serves sneaking, landing, bow and heavy swings. Whatever is chosen, elbows and knees need closing before that: the present overlap only hides bends up to about 28°.

### Cited Findings
- [M] SPA's bending model bends elbows, knees and spine; "the skin and its outer layer stretch with them, with no gaps at the joints"; armor, cape and accessories follow — [changelog 2.0](https://modrinth.com/mod/smoothplayeranimations/versions). So its joints are closed by deforming geometry, not by rigid boxes alone. The method is not published.
- [M] The bendy-lib library replaces a rigid cuboid with one "designed to … swap and bend cuboids", "like in Mo'Bends" — [bendy-lib](https://github.com/KosmX/bendy-lib). It bends in the middle of the part [S].
- [M] The cost of deformation is recurrent compatibility work: GeckoLib armor only bends with the body since 2.1.0 — [changelog](https://modrinth.com/mod/smoothplayeranimations/versions); armor trims drawn as raw texture — [SPA issue 44](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/44); and heavy lag with two-handed weapons attributed to BendyLib, the most commented performance report of Better Combat — [issue 258](https://github.com/ZsoltMolnarrr/BetterCombat/issues/258).
- [M] SPA keeps a second mode with straight limbs for those who prefer the classic model — [page](https://modrinth.com/mod/smoothplayeranimations).
- [O] The aim stated by a similar mod: the player should feel "like a single moving body rather than a collection of rigid cubes" — [Lively Bends](https://modrinth.com/mod/lively_bends).

### Inferences
- **Geometry.** Two boxes of half-depth h hinged at their centre line leave a notch on the outside unless they overlap by h·tan(θ/2). With h = 2 texels: 0.5 texel covers 28°, 1 texel 53°, 1.68 texels 80°, 2 texels 90° [computed]. The present overlap is 0.5 texel on each side of the pivot ([Repo], `blocky.py`), while `run` bends elbows by 80° and knees by up to 90°: the notch shows.
- **Ways to close it without skinning**, cheapest first:
  1. Overlap of 1 texel on both segments: hides up to about 53°. Limit: the inner corner shows inside the fold, and equal faces flicker unless one is inset (already done, −0.02).
  2. **A joint cube turning by half the angle.** Each side then sees θ/2: at 90°, only 0.83 texel of overlap is needed. One extra small bone per joint, rotation computed, never keyed. Recommended for elbows and knees.
  3. A mitred ring: the four vertices at the joint moved to the bisecting plane. Closes everything and stretches the texture as the mods do. It is two-bone skinning restricted to four vertices, with the consequences for overlays, armor and parts.
- **Torso.** The chest twist about the vertical opens no gap (the two faces stay in the same plane); but the turned corners stick out by about 1.9 texels in depth at 35° and 1.2 at 20° (8 × 4 section), which reads as twist and argues for keeping the chest clamp at 35°. A forward bend of 20° at mid-height needs 0.35 texel of overlap, of 30° 0.54: an ordinary 1-texel overlap is enough. So a spine bend is *geometrically easy*; its cost is elsewhere: torso texture cut in two, clothing cut in two, a `chest` bone that becomes the parent of head, arms and `back_slot`, and every clip and mask to migrate.
- **If a bend is ever wanted, reserve the bone name now** (`chest`, child of `body`, at rest) so that packs' clips stay valid.
- What it would add [START]: sneak 10–15° at the chest instead of a plank tilted 25°; landing 15–20°; breathing in the chest alone; lean shared 40/60; twist spread over two boxes.

### Gaps
- The mods' source was not read (SPA has none published; the licences forbid reuse). How they map textures over the bend is unknown.
- No player test comparing bend and no bend was found.

## What do players praise and criticise in the three reference projects?

### Takeaway
Praise is measured by downloads and by requests to combine these projects; it goes to fluid whole-body motion and to attack animations. Criticism is concrete and consistent: conflicts between animation systems, legs frozen during attacks, first-person views broken by body clips, timing that does not match the hit, and no way to switch off or slow a single animation.

### Cited Findings
- [M] Reach on 2026-12-25, from the Modrinth API: Better Combat 18.2 million downloads, 4,842 followers; FA Player Extension 5.9 million, 2,257; Smooth Player Animations 150,000, 248 (first version June 2026) — [Better Combat](https://modrinth.com/mod/better-combat), [FA PE](https://modrinth.com/resourcepack/fa-player-extension), [SPA](https://modrinth.com/mod/smoothplayeranimations).
- **Praise**
  - "This mod really improves the combat significantly" — [BC issue 354](https://github.com/ZsoltMolnarrr/BetterCombat/issues/354); "Great mod, I really love it" — [BC issue 445](https://github.com/ZsoltMolnarrr/BetterCombat/issues/445).
  - "the animations are good" (then asks to switch one off) — [SPA issue 4](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/4); "the mod is really good" — [SPA issue 8](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/8); "The rest work great, I love the horse riding animation" — [SPA issue 17](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/17).
  - [O][S] A blog review calls FA PE's style bouncy and expressive (anvilpacks.com, page not reachable).
- **Criticism of Better Combat**
  - Legs do not walk during an attack — [282](https://github.com/ZsoltMolnarrr/BetterCombat/issues/282); attacking while moving looks "a bit wonky" from outside — [45](https://github.com/ZsoltMolnarrr/BetterCombat/issues/45). The answer was to halve the walking speed (configurable), which treats the symptom.
  - Whole body tilts when looking up or down — [138](https://github.com/ZsoltMolnarrr/BetterCombat/issues/138).
  - Clip and hit out of step — [588](https://github.com/ZsoltMolnarrr/BetterCombat/issues/588); critical hits by jumping harder to time — [70](https://github.com/ZsoltMolnarrr/BetterCombat/issues/70), [391](https://github.com/ZsoltMolnarrr/BetterCombat/issues/391).
  - First person: see the previous section.
  - Requests: different speed per strike of a combo — [400](https://github.com/ZsoltMolnarrr/BetterCombat/issues/400).
- **Criticism of FA Player Extension**: mainly its incompatibility with Better Combat's animation library — [564](https://github.com/ZsoltMolnarrr/BetterCombat/issues/564), [565](https://github.com/ZsoltMolnarrr/BetterCombat/issues/565), [448](https://github.com/ZsoltMolnarrr/BetterCombat/issues/448); its own fixes list landing down stairs, flying animations missing on *other* players, frame-rate dependence, fast camera turns — [changelog](https://modrinth.com/resourcepack/fa-player-extension/versions).
- **Criticism of SPA**: more than half of the 49 issues are conflicts with other mods or packs; then stuck head — [40](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/40); aim — [2](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/2); a disabled layer leaving a glitch after swimming or crawling — [16](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/16); frame rate with many players on screen — [29](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/29); speed per animation — [19](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/19). Since 2.0 every animation can be switched off separately.

### Inferences
- The first complaint, conflicts, comes from several systems each writing whole poses. **One engine-owned layer stack, with packs contributing clips to named layers**, is the structural answer: a pack must not be able to replace the composition itself.
- "A layer switched off leaves the last pose" (SPA 16 and 40) is the same trap as Bevy keeping the last value of an unanimated bone. Rule: every frame starts from the rest pose, then layers write. This also removes the need for `complete()` in `clips.py`.
- Players want control per animation: an on/off and a speed per *category* (locomotion, tools, eating, idle, secondary motion), on the client.
- Worth writing as tests, since each is a bug one of these projects shipped: descending stairs, looking straight up and down during each action, fast camera turns, 20 against 240 fps giving the same pose, the local player against a remote one, switching off each layer while it plays, 100 animated players on screen.

### Gaps
- Issue trackers over-represent bugs. Reddit, CurseForge and video comments did not come up in searches, so aesthetic criticism ("too bouncy", "not Minecraft any more") is **neither confirmed nor excluded**.
- "More than half" of SPA's issues is a count by title made by this researcher, not a classification by its authors.
