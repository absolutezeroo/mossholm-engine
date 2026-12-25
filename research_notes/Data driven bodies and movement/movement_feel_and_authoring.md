# Movement feel and authoring: which body parameters to expose, how to author and tune them

Scope: design, player experience and tooling for a data-defined "body" (players now, creatures later). Networking is out of scope. Researched 2026-12-22.

How to read the evidence:
- **[measured]** = read in source code or a config file, or measured in a study or by a community.
- **[opinion]** = a designer's or a guideline author's advice.
- **[derived]** = our arithmetic on cited numbers. Nothing was simulated.
- "m" and "block" are used as the same length. "Today" = the constants of `crates/game_sim/src/physics/player.rs`, `swim.rs` and `edit.rs` on this branch.
- Some pages were read through a summarising fetch tool. Entries marked *(via search summary)* were seen only as a search excerpt, not opened: check them before relying on them.

## 1. Ground movement: walk, sprint, sneak, crawl, slide

### Takeaway
Three numbers describe ground feel: top speed, time to reach it, time to stop. A fourth, turning, matters when the body has visible inertia. Block games keep both times very short (about 0.2 s), and vary speed per mode by a multiplier. Ledge protection is a rule tied to step height, not a separate distance.

### Cited Findings

**Speeds, blocks/s [measured]**

| Mode | Minecraft | Luanti (engine default) | Vintage Story |
|---|---|---|---|
| Walk | 4.317 | 4.0 | about 3.4 (forum, "without guarantee") |
| Sprint | 5.612 (×1.3) | 20 ("fast mode", a privilege, not a sprint) | about 6.8 (forum); code multiplier ×2.0 |
| Sneak | 1.3; 1.83 diagonal | 1.35 | ×0.35 |
| Sprint-jump | 7.127 | n/a | not found |
| Climb up / down | 2.35 / 3.0 | 3.0 | not found |

- Minecraft figures — [Transportation](https://minecraft.wiki/w/Transportation), [Sprinting](https://minecraft.wiki/w/Sprinting)
- Luanti figures, all commented in nodes per second — [settingtypes.txt](https://github.com/luanti-org/luanti/blob/master/builtin/settingtypes.txt), [defaultsettings.cpp](https://github.com/luanti-org/luanti/blob/master/src/defaultsettings.cpp)
- Vintage Story multipliers: `SneakSpeedMultiplier = 0.35`, `SprintSpeedMultiplier = 2.0`, `BaseMoveSpeed = 1.5` (a coefficient, not m/s) — [GlobalConstants.cs](https://github.com/anegostudios/vsapi/blob/master/Config/GlobalConstants.cs). Speeds: 204 and 408 blocks per minute *(via search summary)* — [forum thread](https://www.vintagestory.at/forums/topic/7378-walking-speed-and-how-long-is-a-day)

**Acceleration and stopping [measured]**
- Minecraft: per 20 Hz tick, velocity keeps `slipperiness × 0.91` (default slipperiness 0.6), then adds `0.1 × mode × effects × (0.6/slipperiness)³`. In the air it adds only `0.02 × mode`. Modes: sprint 1.3, walk 1.0, sneak 0.3 — [Parkour wiki](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- Three 2D platformers measured frame by frame: time to top speed 0.516 s (Super Meat Boy), 0.457 s (Mario), 0.06-0.2 s (Limbo); time to stop 0.016 s, 0.457 s, 0.06-0.2 s. Turn acceleration is about twice the normal one in the first two (70 vs 35; 30 vs 13.1 u/s²) — [Fasterholdt et al. 2016, table 4](https://dl.digra.org/index.php/dl/article/view/771)
- Celeste: `MaxRun` 90, `RunAccel` 1000, `RunReduce` 400 px/s², air multiplier 0.65 — [Player.cs](https://github.com/NoelFB/Celeste/blob/master/Source/Player/Player.cs). [derived] 0.09 s to top speed.
- GMTK's toolkit exposes max speed, acceleration, deceleration and turn speed, with separate air acceleration — [Behind the Code](https://gmtk.itch.io/platformer-toolkit/devlog/395523/behind-the-code)

**Direction**
- Source engine: `sv_backspeed` 0.6, "How much to slow down backwards motion" [measured] — [movevars_shared.cpp](https://github.com/ValveSoftware/source-sdk-2013/blob/master/src/game/shared/movevars_shared.cpp)
- Vintage Story uses the same speed in all four directions and normalises diagonals by 1/√2 [measured] — [EntityControls.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityControls.cs)
- Minecraft gives a small bonus to a 45° strafe (factor 1.0 instead of 0.98), and a large one to a diagonal sneak (0.98√2) [measured] — [Parkour wiki](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)

**Crouch and ledges**
- Minecraft: standing 1.8, sneaking 1.5 high; the eye drops 0.35. Java sneaking blocks walking off an edge when the drop exceeds the `step_height` attribute (0.6) — [Sneaking](https://minecraft.wiki/w/Sneaking)
- Luanti uses the same 0.6-node value for its sneak step — [localplayer.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/localplayer.cpp)
- Unreal separates `can_walk_off_ledges` from `can_walk_off_ledges_when_crouching`, and has a crouched half-height and crouched max speed — [CharacterMovementComponent](https://dev.epicgames.com/documentation/en-us/unreal-engine/python-api/class/CharacterMovementComponent)
- Hytale has distinct states for crouching, *forced* crouching (no room to stand), sliding, rolling and mantling. A slide starts from crouching at high speed (community documentation) — [hytale-docs](https://hytale-docs.pages.dev/modding/systems/movement)

### Inferences
- Today: walk 4.31, sprint 5.59, sneak 1.28 m/s. [derived] With 0.668 of the velocity kept per tick at 30 Hz, 90 % of top speed takes about 0.19 s, and a walker coasts about 0.29 block after release (sprint about 0.37). In the air 90 % takes about 1.2 s.
- Author **time to 90 % of top speed**, not "time to top speed": under drag, top speed is only approached.
- Surface friction must multiply the body's times, not replace them. Otherwise ice feels the same for every body.
- Crawl, slide and roll need a second or third posture (height, eye, speed). Make **postures a named list** rather than hard-coded fields: `standing`, `crouched`, `crawling`.

### Gaps
- No measured Hytale speeds. A page naming the fields gives no values ([movement states](https://almanax-21.github.io/Hytale-documentation.github.io/systems/movement_states.html)).
- Unreal's numeric defaults were not confirmed from an official page.
- No study found on how much slower backward movement should be in games.

## 2. Jumps: body parameters versus abilities

### Takeaway
Height plus time to apex fully define a basic jump: `g = 2h/t²`, `v0 = 2h/t`. Coyote time and jump buffer are cheap and widely used. Phased gravity, multiple jumps, wall jump, glide and charge are optional and should be separate abilities.

### Cited Findings
- The GDC 2016 talk aims to "avoid hardcoding, guessing games": design the trajectory on paper, then derive constants. It gives the formulas above, and a second form from foot speed and lateral distance to the peak (`v0 = 2h·vx/xh`, `g = 2h·vx²/xh²`). It assumes **no drag** — [Pittman slides](http://www.mathforgameprogrammers.com/gdc2016/GDC2016_Pittman_Kyle_BuildingABetterJump.pdf)
- It builds fast falling, variable height and double jumps by switching gravity between parabolic arcs (same source).
- GMTK's toolkit uses jump height, time to apex, a downward gravity multiplier, a cutoff multiplier on early release, coyote time ("usually something like 0.2") and jump buffer — [Behind the Code](https://gmtk.itch.io/platformer-toolkit/devlog/395523/behind-the-code)
- Minecraft: initial velocity 0.42 block/tick, gravity 0.08, drag 0.98, peak about 1.25 blocks (1.249 old, 1.252 since 1.9); a flat jump lasts 12 ticks (0.6 s) — [Vertical formulas](https://www.mcpk.wiki/wiki/Vertical_Movement_Formulas). A sprint jump adds 0.2 block/tick forward — [Horizontal formulas](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- Psychonauts 2 shipped four phases (launch, float A, float B, fall), with gravity ×1.45, ×0.26, ×0.26 and ×1.50. The aim was a quick launch, a floaty peak for aiming, then a sharp drop. Early release shortens the first two phases, each with a minimum duration — [Double Fine](https://www.doublefine.com/news/devin-article-raz-jump)
- That game shipped about 80 jump assets, each separately tuned: ground, pole, trampoline, wall-climb, enemy bounce... (same source).

**Forgiveness windows [measured]**

| Window | Value | Source |
|---|---|---|
| Coyote | 0.1 s | [Celeste](https://github.com/NoelFB/Celeste/blob/master/Source/Player/Player.cs) |
| Coyote | 0.08 s | [Limbo, Fasterholdt](https://dl.digra.org/index.php/dl/article/view/771) |
| Coyote | 0.15 s | [bevy-tnua walk](https://github.com/idanarye/bevy-tnua/blob/main/src/builtins/walk.rs) |
| Buffer | 1-2 frames (Mario), 0.23 s (Braid) | [Fasterholdt](https://dl.digra.org/index.php/dl/article/view/771) |
| Buffer | 0.2 s | [bevy-tnua jump](https://github.com/idanarye/bevy-tnua/blob/main/src/builtins/jump.rs) |

- Celeste also halves gravity at the peak while jump is held, and nudges the player around corners hit with the head — [Celeste & Forgiveness](https://www.maddymakesgames.com/articles/celeste_and_forgiveness/index.html)
- A sprint jump crosses up to four blocks, a normal jump two — [Sprinting](https://minecraft.wiki/w/Sprinting)

### Inferences

**Body parameter or ability?** Test: does every jumping body need a value?

| Generic body | Ability (separate, optional component) |
|---|---|
| height, time to apex | multiple jumps (count, height of each) |
| fall gravity multiplier (default 1) | wall jump (push, height, lockout) |
| short-hop height on early release (default = full height) | charge jump (max height, charge time) |
| air control, sprint-jump boost | glide (sink rate, forward speed) |
| coyote time, jump buffer | dash, roll, mantle |

- Coyote and buffer are about the *player's hands*, not anatomy. Give them a default at game level and let a body override them. AI-driven creatures ignore them.
- [derived] Today's `GRAVITY` and `JUMP_VELOCITY` are exactly Pittman's formulas for 1.25 blocks in 0.3 s. The file notes the real apex is about 1.29, because of drag and discrete steps. So closed formulas are only a first guess: **solve against the real integrator at load** (integers, deterministic) and report the achieved height.
- At 30 Hz one tick is 33 ms: 0.1 s = 3 ticks. Round times to ticks and show the rounded value.
- [derived] Widest flat gap ≈ `speed × air time + body width`. Minecraft sprint jump: 7.127 × 0.6 + 0.6 ≈ 4.9, consistent with 4 whole blocks. This is an estimate; the report should come from the simulated trajectory.
- Variable height is a real choice for a block game. The main obstacle is exactly one block, so an accidental short hop fails the most common action. Default it off.

### Gaps
- No controlled study found comparing player preference across jump values. Fasterholdt describes three games and does not test preference.

## 3. Falling, landing, step-up, swimming, climbing, flying

### Takeaway
Each medium needs few numbers: a speed per direction, a response time and an exit rule. Shipped games mostly expose fluid and air behaviour as opaque coefficients, which is where outcome authoring helps most.

### Cited Findings
- **Fall damage**: `floor((fall distance − safe_fall_distance) × fall_damage_multiplier)`, safe distance 3 for most mobs, based on height and not speed — [Damage](https://minecraft.wiki/w/Damage)
- **Terminal speed**: 78.4 m/s in Minecraft — [Transportation](https://minecraft.wiki/w/Transportation)
- **Step height**: Minecraft 0.6, range 0-10 — [Attribute](https://minecraft.wiki/w/Attribute). Vintage Story `stepHeight` 0.6 *(via search summary)* — [API docs](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.EntityBehaviorControlledPhysics.html). Vintage Story raises the body at a different rate when walking, sprinting and sneaking (0.05, 0.10, 0.025) — [BehaviorPlayerPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Entity/Behavior/BehaviorPlayerPhysics.cs)
- **Swimming**: Minecraft surface 2.20, underwater 1.97, sprint-swim 3.918 m/s — [Transportation](https://minecraft.wiki/w/Transportation)
- **Swimming in Unreal**: max swim speed, braking, `buoyancy` (1.0 = neutral), `max_out_of_water_step_height`, `outof_water_z` — [CharacterMovementComponent](https://dev.epicgames.com/documentation/en-us/unreal-engine/python-api/class/CharacterMovementComponent)
- **Swimming in Luanti**: `liquid_fluidity`, `liquid_fluidity_smooth`, `liquid_sink` (10.0; a negative value makes the player rise) — [settingtypes.txt](https://github.com/luanti-org/luanti/blob/master/builtin/settingtypes.txt)
- **Creatures in Minecraft Bedrock** *(via search summary)*: movement is a set of components, including `movement.hover` (`max_turn` 30° per tick), `movement.jump` and `jump.static` (`jump_power` 0.42) — [Entity components guide](https://learn.microsoft.com/en-us/minecraft/creator/documents/entitycomponentsguide)
- **Celeste climbing**: up 45, down 80, slip 30 px/s, with a stamina pool of 110 — [Player.cs](https://github.com/NoelFB/Celeste/blob/master/Source/Player/Player.cs)

### Inferences

**Catalogue.** Ranges are our proposals for bodies 0.5-3 blocks tall. They are anchored on the values cited in these notes, not taken from a standard.

| Group | Parameter (unit) | Default today | Useful range | Notes |
|---|---|---|---|---|
| Shape | width, height (blocks) | 0.6, 1.8 | 0.2-3, 0.3-3 | per posture for height |
| Shape | eye height (blocks) | 1.62 | 0.5-1.0 × height | per posture |
| Ground | walk speed (blocks/s) | 4.3 | 0.5-8 | the reference speed |
| Ground | sprint, sneak (× walk) | 1.3, 0.3 | 1-2.5, 0.1-0.8 | multipliers follow a change of walk speed |
| Ground | backward, sideways (× walk) | 1, 1 | 0.4-1 | |
| Ground | time to 90 %, time to stop (s) | about 0.19 | 0.05-0.8 | higher = heavier |
| Ground | step height (blocks) | 9/16 | 0-1.25 | |
| Ground | ledge guard while sneaking | none found in the code | on/off | drop limit = step height |
| Jump | height (blocks) | 1.25 authored, 1.29 real | 0-4 | 0 = cannot jump |
| Jump | time to apex (s) | 0.3 | 0.2-0.8 | shorter = snappier |
| Jump | fall gravity (×) | 1 | 1-2.5 | |
| Jump | coyote, buffer (s) | 0.1, 0.13 | 0-0.2 | |
| Air | air control (0-1 of ground) | low | 0-1 | |
| Fall | terminal speed (blocks/s) | 60 | 3-60 | low = feather |
| Fall | safe fall (blocks), damage × | none found in the code | 0-20, 0-5 | belongs to health, displayed with the body |
| Swim | speed, sprint-swim (blocks/s) | set by fluid | 0.5-6 | fluid scales it |
| Swim | buoyancy (sinks / neutral / floats) | set by fluid | −1 to 1 | |
| Swim | bank exit height (blocks) | 0.6 reach | 0.3-1.25 | |
| Climb | up, down speed (blocks/s) | set by surface | 0.5-5 | surface scales it |
| Fly | horizontal, vertical speed (blocks/s) | 10.9, 7.5 | 1-20 | |
| Fly | response time (s), can hover | 0.34 to 90 % | 0.1-1.5 | no hover = needs a minimum speed |
| Turn | max turn rate (°/s) | none | 90-720 | creatures only |
| Reach | reach (blocks) | 5 | 1-8 | from the eye |

**Interactions to document next to the fields**
- Time to apex drives gravity: halving it quadruples gravity, and also makes every fall faster unless jump gravity is separate.
- Higher speed widens every gap without touching the jump.
- Step height at or above 1 block makes jumping pointless on ordinary terrain, and widens the drop that ledge guard accepts.
- Jump height must exceed 1 by a margin to climb a full block: 1.0 exactly is fragile after rounding.
- Longer stop times make ledges and narrow bridges dangerous.
- Fluids and climbable surfaces already own speeds here. Bodies should **scale** them, so a new fluid works with every body.

### Gaps
- No source found with player-tested ranges for creature flight or buoyancy.
- `buoyancy` semantics differ between engines (ratio in Unreal, sink speed in Luanti). Ours needs its own definition.

## 4. Authoring by outcome versus raw coefficients

### Takeaway
No controlled study was found on which is easier for modders. The practical evidence favours outcomes: a GDC talk, two controller libraries and an AAA team work from height and distance, and coefficient-based games need conversion factors or carry hidden ones.

### Cited Findings

**For outcomes**
- bevy-tnua: the only jump field that must be set is `height`; extra gravities have defaults and are compensated so the character still reaches the height — [jump.rs](https://github.com/idanarye/bevy-tnua/blob/main/src/builtins/jump.rs)
- Psychonauts 2 wanted "a specific height that corresponds to the obstacles", and codified jump metrics for level designers. Changing them later had to be done "very carefully" — [Double Fine](https://www.doublefine.com/news/devin-article-raz-jump)

**Coefficients that mislead**
- Luanti documents `movement_gravity` 9.81 as nodes/s², but the client doubles it: "HACK the factor 2 for gravity is arbitrary and should be removed eventually" — [clientenvironment.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/clientenvironment.cpp). [derived] The default jump (6.5) reaches about 1.08 nodes, not the 2.15 the documented numbers imply.
- Minecraft's `movement_speed` is a multiplier; actual blocks per second are "approximately 43 times this value" — [Attribute](https://minecraft.wiki/w/Attribute)
- Vintage Story: `BaseMoveSpeed = 1.5` and `GravityPerSecond = 0.37`, whose comment says "per tick" — [GlobalConstants.cs](https://github.com/anegostudios/vsapi/blob/master/Config/GlobalConstants.cs)

**For keeping advanced control**
- Psychonauts 2 tuned launch velocity, gravity and duration per phase, because one height with one gravity did not feel right (same Double Fine source).

**Inheritance**
- RimWorld: `ParentName` copies the parent, `Abstract="True"` marks a template that is not loaded. Child tags overwrite but **lists append**, unless `Inherit="False"`. Since A15 parents can come from other mods, and redefining a core parent is a "common cause for mod compatibility issues" — [XML file structure](https://rimworldwiki.com/wiki/Modding_Tutorials/XML_file_structure)
- Luanti: overrides multiply a base value — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md). When several mods set them, the last one wins *(via search summary)* — [Player physics](https://docs.luanti.org/for-creators/player-physics/)

**Error messages**
- Experiments found that length, jargon, sentence structure and vocabulary affect the readability of programming error messages (Denny et al., CHI 2021) *(via search summary)* — [summary](https://neverworkintheory.org/2021/09/02/compiler-error-messages-considered-unhelpful.html)
- Developers preferred messages with a proper argument structure, but accept a weaker one if it gives a fix (68 professionals) *(via search summary)* — [Microsoft Research](https://www.microsoft.com/en-us/research/publication/how-should-compilers-explain-problems-to-developers/)

### Inferences
- **Recommendation: outcomes only in the file**, in blocks, seconds, blocks/s and multipliers. The loader derives integers. Never accept both a height and a velocity for one jump: two sources of truth.
- Advanced shaping stays in outcome form: `fall_gravity: 1.5`, `short_hop: 0.6`.
- **Inheritance**: one parent (`based_on`), field-by-field override, no list appending, cycles refused, depth capped. The content report prints each resolved value with its origin. A pack that wants a variant creates a new body; it does not redefine the parent.
- Only the shape and walk speed should be required without a parent. Everything else has a default or means "cannot" (no `swim` = sinks or cannot swim, to be decided explicitly).

Illustration (names neutral, syntax to be decided):

```ron
(
    based_on: "ns:walker",
    size: (width: 0.6, height: 1.8),
    walk: (speed: 4.3, sprint: 1.3, sneak: 0.3),
    jump: (height: 1.25, time_to_apex: 0.3),
)
```

**Error, warning or note?** Refuse only what cannot work. Many odd combinations are legitimate creatures.

| Case | Level | Message (file, field, values, why, fix) |
|---|---|---|
| Negative size, NaN, over a cap | error | `ns:giant: size.height is 9.0, the maximum is 3.0 blocks.` |
| Eye above the head | error | `ns:walker: crouched eye height 1.62 is above the crouched height 1.5. Lower it to 1.5 or less.` |
| Apex not reachable in whole ticks | error | `ns:frog: a jump of 4 blocks in 0.05 s needs 160 blocks/s, the maximum is 60. Use 0.14 s or more.` |
| Step ≥ jump | warning | `ns:strider: step height 1.0 is not below jump height 0.8: jumping never helps it climb. Ignore this if intended.` |
| Jump just under a whole block | warning | `ns:walker: the jump reaches 0.98 block, so it cannot climb a full block. Use 1.1 or more.` |
| Taller than a 2-block opening | note | `ns:giant: 2.6 blocks tall, cannot pass a 2-block opening in any posture.` |
| Sprint slower than walk | warning | `ns:walker: sprint 0.8 is slower than walking.` |

[derived] For the third row, `2 × 4 / 0.05 = 160` and `2 × 4 / 60 ≈ 0.134 s`.

- Report every problem of a file at once, and always give both compared values.

### Gaps
- No direct evidence from modders comparing the two styles. A small test (ask two people to make "a body that jumps 2 blocks" both ways) would be cheap.

## 5. Realism, scale and animation speed

### Takeaway
Block games keep human *timing* but roughly triple walking speed, jump height and gravity. For size, speed following the square root of leg length is a sound suggestion, while jump height should stay independent of size. Neither should be automatic.

### Cited Findings

| Quantity | Human | Game | Ratio [derived] |
|---|---|---|---|
| Walk | 0.94-1.43 m/s by age and sex, 23,111 subjects *(via search summary)* — [Bohannon & Andrews](https://pubmed.ncbi.nlm.nih.gov/21820535/) | 4.3 | about ×3 |
| Top running speed | 6.2-11.1 m/s, 33 subjects of differing ability *(via search summary)* — [Weyand 2000](https://pubmed.ncbi.nlm.nih.gov/11053354/) | 5.6 sprint | ×0.5-0.9, but sustained |
| Vertical jump | 41-50 cm men, 31-40 cm women, informal norms *(via search summary)* — [Topend Sports](https://www.topendsports.com/testing/norms/vertical-jump.htm) | 1.25 m | about ×3 |
| Freestyle | about 1.9 and 1.7 m/s, *competitive* men and women *(via search summary)* — [table](https://bmcsportsscimedrehabil.biomedcentral.com/articles/10.1186/2052-1847-6-18/tables/7) | 2.2 surface | above competitive swimmers |

- Limbo is the most realistic of the three measured platformers: with a 1.5 m boy, 3.15 m/s, a 0.914 m jump and gravity near 9 m/s². It is also the slowest and suits the game's mood — [Fasterholdt](https://dl.digra.org/index.php/dl/article/view/771)

**Size**
- Walk-to-run transition is about 2.0 m/s in humans, and near Froude number `v²/(gL)` = 0.5 across leg lengths *(via search summary)* — [Wikipedia](https://en.wikipedia.org/wiki/Transition_from_walking_to_running)
- Maximum speed against body mass is hump-shaped: the largest animals are not the fastest (474 species) *(via search summary)* — [Hirt et al. 2017](https://www.nature.com/articles/s41559-017-0241-4)
- Borelli's law predicts jump height independent of size, but a human model shrunk to mouse-lemur mass falls from about 40 cm to 6 cm because of muscle limits *(via search summary)* — [Bobbert 2013](https://pmc.ncbi.nlm.nih.gov/articles/PMC3731318/)
- Minecraft's `scale` (0.0625-16) multiplies size and hitbox. The wiki lists no effect on speed, jump, step or reach; only the third-person camera distance is multiplied too — [Attribute](https://minecraft.wiki/w/Attribute)

**Foot sliding**
- Epic: Lyra mixes play rate and stride warping. The usual adjustment is 15-20 % at most; beyond that quality drops and some sliding is preferable *(via search summary)* — [Adapting Lyra animation](https://www.unrealengine.com/tech-blog/adapting-lyra-animation-to-your-ue5-game)
- Unreal's distance-matching helper clamps play rate to 0.75-1.25 by default *(via search summary)* — [AnimDistanceMatchingLibrary](https://docs.unrealengine.com/PythonAPI/class/AnimDistanceMatchingLibrary.html)

### Inferences
- [derived] A real 0.45 m jump at 9.81 m/s² peaks after 0.30 s, the same as 1.25 blocks at 27.8 m/s². The jump feels natural in time although it is about 2.8 times too high. Realism is better spent on stamina, load and terrain than on lower jumps, since a block is 1 m and must be climbed.
- [derived] Froude suggestion: speed × √(height ratio). Against a 1.8-block body: 0.5 block → ×0.53, 3 blocks → ×1.29.
- Do not scale silently. Keep each value explicit, and let the report say "suggested for this size: 2.3 blocks/s". If a runtime `scale` arrives later, state which fields it touches.
- Step height and reach should follow size loosely: a 0.5-block body with a 9/16 step climbs more than its own height.
- **Animation**: each gait clip declares the distance covered per cycle at scale 1. Play rate = speed ÷ (distance × scale). Choose the gait by speed, clamp to about 0.8-1.2 inside a gait, then vary leg swing amplitude. Blocky limb swings are simple enough to vary amplitude, which stride warping does for realistic rigs.
- The report should warn when a body's walk or sprint speed falls outside its clips' range.

### Gaps
- No reliable figure for recreational swimming speed or untrained sprint speed.
- Backward and sideways running: a study confirms backward top speed is "substantially slower" *(via search summary)* — [Weyand 2010](https://pubmed.ncbi.nlm.nih.gov/20093666/), but no percentage was obtained.
- Fall injury heights for humans were not researched.

## 6. Accessibility and comfort

### Takeaway
Comfort options belong to the **player's settings**, never to the body: a pack must not be able to force head bob or FOV change. The body supplies eye heights and speeds; the client decides how to show them.

### Cited Findings
- Xbox guideline 117: avoid camera shake, camera bobbing and motion blur, or let players turn them off; provide adjustable FOV, the ability to disable automatic camera movement, and a choice of first or third person [opinion, industry guideline] — [XAG 117](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/117)
- Xbox guideline 107: avoid long holds and simultaneous presses, or provide an alternative; suggests toggles for sprinting, and cites Minecraft's auto-jump — [XAG 107](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/107)
- Holding a button through most of the game "to run or crouch" can be painful; offer a toggle — [Game Accessibility Guidelines](http://gameaccessibilityguidelines.com/avoid-provide-alternatives-to-requiring-buttons-to-be-held-down/)
- Minecraft Java has hold or toggle sneaking in Accessibility Options since 1.15 — [Sneaking](https://minecraft.wiki/w/Sneaking), and an "FOV Effects" slider from 0 to 100 % *(via search summary)* — [FOV Effects Backport](https://www.curseforge.com/minecraft/mc-mods/fov-effects-backport)
- With a head-mounted display and 96 participants, nausea and vection rose with speed from 3 to 10 m/s, then stabilised up to 59 m/s [measured] — [So, Lo & Ho 2001](https://www.ieda.ust.hk/dfaculty/so/pdf/So-et-al-2001a-HumanFactors.pdf)
- *Changing* perceived speed or direction is reported as worse than steady motion *(via search summary)* — [arXiv 1710.02599](https://arxiv.org/abs/1710.02599)
- Quake III smooths stair climbs in the view over 200 ms, and uses 100 ms for the duck transition — [cg_local.h](https://github.com/id-Software/Quake-III-Arena/blob/master/code/cgame/cg_local.h), taken from the earlier notes in `research_notes/Automatic step up/character_controllers.md`, which cover camera smoothing in detail

### Inferences
- Proposed split:

| Body (data, simulation) | Client setting (per player) |
|---|---|
| eye height per posture | eye smoothing time (about 0.1-0.2 s, can be 0) |
| speeds | FOV effect strength 0-100 % |
| what sneak and sprint do | hold or toggle, per action |
| step height | head bob and landing dip strength, auto-jump |

- Eye smoothing is visual only. Aim and reach must use the simulated eye, or the crosshair lies during the transition.
- FOV change must be relative to the *body's own* walk speed. Otherwise a naturally fast body permanently distorts the view.
- The 3-10 m/s zone contains walking, sprinting and sprint-jumping. The study used a headset, so on a monitor treat it as a reason to offer options, not as a threshold.

### Gaps
- No study found on eye-height smoothing or stair smoothing duration on a monitor.
- Minecraft's exact FOV formula was not confirmed.

## 7. Tooling: tune while playing

### Takeaway
Most useful: hot reload, a trajectory drawn before jumping, a metrics course and a derived-figures report. All can share one function: "simulate this body", run with the real movement code.

### Cited Findings
- **Psychonauts 2** — [Double Fine](https://www.doublefine.com/news/devin-article-raz-jump):
  - trail of the last jump, coloured per phase, with apex height and distance written on it;
  - a preview of the arc *before* pressing jump, updated while tuning;
  - an editor tool running the real jump simulation without the game;
  - a metrics test level;
  - MIDI knobs, to change launch velocity and gravity together.
- **Fasterholdt**: a Unity prototype draws jump curves that react in real time to parameters. It was not formally evaluated — [paper](https://dl.digra.org/index.php/dl/article/view/771)
- **Level Design Book** [opinion]: build a "metrics zoo", walk it again after every metrics change; prototype maximum jump height and distance, running jump, fall thresholds, step height — [Metrics](https://book.leveldesignbook.com/process/blockout/metrics)
- **GMTK Platformer Toolkit**: separate panels for running, jumping and assists — [Behind the Code](https://gmtk.itch.io/platformer-toolkit/devlog/395523/behind-the-code)
- **Godot**: the Remote scene view edits a running game, but values copied at startup do not update *(via search summary)* — [debugging tools](https://docs.godotengine.org/en/latest/tutorials/scripting/debug/overview_of_debugging_tools.html), [forum](https://forum.godotengine.org/t/exporting-normal-variables-works-but-anything-in-a-category-or-group-will-not-update/127523)
- **Unreal**: "Keep Simulation Changes" copies runtime edits back, with reports of lost properties *(via search summary)* — [documentation](https://docs.unrealengine.com/4.27/BuildingWorlds/LevelEditor/InEditorTesting/KeepSimulationChanges), [UE-79872](https://issues.unrealengine.com/issue/UE-79872)
- **Hytale mod "Better Movement"**: over 65 native settings through commands, with player > group > server priority, `/cm info` and `/cm speedtest`. This shows server owners want live movement tuning — [CurseForge](https://www.curseforge.com/hytale/mods/better-movement)

### Inferences

**Order of value for effort**
1. **Body report** (offline, no window), beside the existing content report. One block per body: resolved values with origin, then derived figures.
2. **Hot reload** of body files in single player. Re-derive everything on reload (the Godot trap), and keep the old body when the new file has an error.
3. **Trajectory preview and last-jump trail** as a debug overlay.
4. **Movement course**: a generated flat world with gaps of 1-6 blocks, ledges of 0.25-3, corridors 1-3 high, a pool with banks, a ladder, a drop tower. The same course can run headless as a test.
5. **Tuning panel** with sliders, and "save as a new body" writing the outcome-form file. Last, because hot reload already covers most of the need.

**Report content (format illustration, today's body)**

```text
ns:walker (based on nothing)
  walk 4.31 blocks/s, sprint 5.59, sneak 1.28
  90 % of walk speed in 0.19 s, stops in about 0.29 block
  jump: asked 1.25, reaches 1.29 blocks
  climbs a full block: yes; steps up 0.56 block without jumping
  widest flat gap: walking N, sprinting N          (from the simulation)
  fits under: 2 blocks standing
  warnings: none
```

**Presets for the course and documentation** (starting points to be play-tested, not measured values)

| Preset | Walk | To 90 % | Jump / apex | Step | Character |
|---|---|---|---|---|---|
| Standard | 4.3 | 0.19 s | 1.25 / 0.30 s | 9/16 | today's feel |
| Grounded | 3.2 | 0.30 s | 1.15 / 0.28 s | 9/16 | heavier, realistic |
| Agile | 5.0 | 0.12 s | 2.2 / 0.38 s | 9/16 | platformer |
| Small | 2.5 | 0.10 s | 1.2 / 0.26 s | 0.25 | 0.6 block tall |
| Giant | 5.5 | 0.60 s | 1.3 / 0.40 s | 1.0 | 3 blocks tall |
| Floaty | 3.5 | 0.40 s | 2.5 / 0.70 s | 9/16 | low gravity |

- Snapshot the report in tests: a change to the movement code then shows which bodies changed, in readable figures.
- Treat the default player's jump height, step and gap as a **contract** once worlds and packs exist: Psychonauts 2's experience is that changing metrics late invalidates layouts.

### Gaps
- No evidence comparing sliders with text files for modders.
- The course and presets need play-testing by the owner.
