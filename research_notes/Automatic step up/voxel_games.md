# Automatic step-up in block/voxel games: algorithms, parameters, conditions

Scope: how Minecraft Java, Luanti, Vintage Story, Hytale and a few readable engines (Azalea, Veloren) let a walking player climb a half block or stair without jumping. All algorithms are described in my own words from source read on 2026-12-19; no code is copied. "Decompiled MC" = the unofficial decompiled Mojang-mapped client source mirrored in `extremeheat/extracted_minecraft_data` (class and method names are Mojang's, local variable names are obfuscated `varN`). Read it as a community decompilation, not official documentation.

## Q1. Minecraft Java Edition: `Entity.collide` step logic, parameters, conditions, sneaking, fences, ceilings, camera

### Takeaway
Minecraft first resolves the full move against the collision shapes. It tries a step only when that resolved move was clipped on X or Z and the entity is on the ground, or is landing during this move. The step attempt is a short list of alternative moves, and an alternative is kept only if it covers strictly more horizontal distance (squared) than the plain move. In 1.21 and later, the alternatives are the tops of the nearby collision shapes that lie within `maxUpStep`, tried from lowest to highest. Up to 1.20.6 there were two alternatives (raise then move, or move at the highest free height), followed by a step back down. Step height is 0.6 for players and became the `generic.step_height` attribute in 1.20.5, renamed `step_height` in 1.21.2. The game has no special camera smoothing for steps.

### Cited Findings
**Where it sits in the move.** In 1.21.11, `Entity.move` first calls `maybeBackOffFromEdge(movement, moverType)`, then `collide(movement)`. Sneak edge-guarding therefore trims the requested move before collision and stepping see it. — [Entity.java 1.21.11 (decompiled)](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/entity/Entity.java)

**Base collision.** `collideWithShapes` sweeps one axis at a time.
- Y goes first.
- The horizontal axis with the larger absolute movement goes next. Z goes before X only when |z| > |x|.
- The other horizontal axis goes last.
- After each axis, the box moves by the clipped amount.

Azalea's port of this function has a comment saying vanilla does the same thing. — [Azalea collision_impl/mod.rs @fcf94f4 (2026-11-29)](https://github.com/azalea-rs/azalea/blob/fcf94f4e0edc086b6369526d654126f3a2118ad3/azalea-physics/src/collision_impl/mod.rs)

**Trigger, 1.21+ (checked in 1.21.11).** Let `resolved` be the plain collided movement. The flags `xHit`, `yHit` and `zHit` are true where `resolved` differs from the request on that axis. "Landing" means `yHit` while the requested y was below 0. A step is tried only if all three hold:
- `maxUpStep() > 0`;
- `landing || onGround()`, where `onGround` is the flag from the previous tick;
- `xHit || zHit`.

— [Entity.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/entity/Entity.java)

**Candidate generation, 1.21+.**
1. Pick the base box. When landing, it is the start box moved down by `resolved.y`, which is the landing point. Otherwise it is the start box.
2. Build a query box by stretching the base box towards (movement.x, maxUpStep, movement.z). When not landing, also stretch it downward by about 1e-5.
3. Gather the colliders in the query box: block shapes, entity shapes, and the world border.
4. `collectCandidateStepUpHeights` walks the Y boundary coordinates of every collider shape. Each boundary becomes a height relative to the base box's minY. A height is kept when it is ≥ 0, ≤ maxUpStep, and different from `resolved.y`. Each shape's walk stops at the first height above maxUpStep, because the coordinates are ascending.
5. The kept heights are deduplicated in a small float set and sorted ascending.
6. For each candidate height h, the code re-runs the per-axis sweep with the movement (movement.x, h, movement.z) from the base box. The first result whose horizontal distance squared is strictly greater than that of `resolved` is returned. It is first corrected by the difference between the start minY and the base minY. Otherwise the code returns `resolved`.

There is no separate step-down pass any more. Each candidate is an exact shape top, so the entity lands exactly on it. — [Entity.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/entity/Entity.java)

**When the algorithm changed.** `collectCandidateStepUpHeights` is absent from the 1.20.6 decompiled `Entity.java` and present in the 1.21 one. The candidate-height algorithm was therefore introduced in 1.21. (I checked by grepping the client1.20.6 and client1.21 branches of the same mirror.) — [Entity.java 1.21](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21/client/net/minecraft/world/entity/Entity.java); [Entity.java 1.20.6](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.6/client/net/minecraft/world/entity/Entity.java)

**Legacy algorithm (1.20.4, and every version up to 1.20.6).**
- **Trigger.** `onGround() || (yHit && movement.y < 0)`, with maxUpStep > 0 and an X or Z hit.
- **Candidate A.** Sweep (movement.x, maxUpStep, movement.z) from the start box. Y goes first, so this means "rise up to maxUpStep, then move horizontally".
- **Candidate B.**
  1. Sweep (0, maxUpStep, 0) from the start box stretched horizontally towards the movement. This gives "how high can I rise here", and a low ceiling over the path clips it.
  2. Only if that rise is below maxUpStep, sweep (movement.x, 0, movement.z) from the raised box and add the rise.
  3. If B's horizontal distance squared beats A's, B replaces A.
- **Decision.** If the winner's horizontal distance squared beats `resolved`, the code returns the winner plus a downward sweep of (−winner.y + movement.y). That step-down puts the entity back on the surface it reached. Otherwise it returns `resolved`.

— [Entity.java 1.20.4 (decompiled)](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.4/client/net/minecraft/world/entity/Entity.java)

Azalea (Rust) still ports this legacy two-candidate form, with a hard-coded `max_up_step = 0.6`, as of commit fcf94f4 (2026-11-29). — [Azalea collision_impl/mod.rs](https://github.com/azalea-rs/azalea/blob/fcf94f4e0edc086b6369526d654126f3a2118ad3/azalea-physics/src/collision_impl/mod.rs)

**Parameter history.**
- **1.20.4 and earlier.** `Entity.maxUpStep` is a plain field with `setMaxUpStep`. The `LivingEntity` constructor calls `setMaxUpStep(0.6F)`. — [Entity.java 1.20.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.4/client/net/minecraft/world/entity/Entity.java); [LivingEntity.java 1.20.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.4/client/net/minecraft/world/entity/LivingEntity.java)
- **1.20.5.** Registers the attribute `generic.step_height` with default 0.6, min 0.0, max 10.0, and marks it syncable. — [Attributes.java 1.20.5](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.5/client/net/minecraft/world/entity/ai/attributes/Attributes.java)
- **1.21.1** still uses `generic.step_height`. **1.21.2** registers it as `step_height`. — [Attributes.java 1.21.1](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.1/client/net/minecraft/world/entity/ai/attributes/Attributes.java); [Attributes.java 1.21.2](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.2/client/net/minecraft/world/entity/ai/attributes/Attributes.java)
- **1.21.11.** `Entity.maxUpStep()` returns 0 by default. `LivingEntity.maxUpStep()` returns the attribute value. When a Player controls the entity (riding), the value is raised to at least 1.0. — [LivingEntity.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/entity/LivingEntity.java)

**Wiki.** It describes step_height as "the maximum number of blocks that an entity can step up without jumping", with default 0.6, minimum 0 and maximum 10. It says sneaking prevents drops higher than this value. Listed base values include camel 1.5, creaking 1.0625, armor stand 0, and horses, llamas and iron golems at 1. — [Minecraft Wiki: Attribute](https://minecraft.wiki/w/Attribute)

**Sneaking (`Player.maybeBackOffFromEdge`, 1.21.11).** The guard applies only if all of these hold:
- the player is not flying;
- the requested y ≤ 0;
- the mover type is SELF or PLAYER;
- `isStayingOnGroundSurface()`, which is the sneak key;
- `isAboveGround(maxUpStep)`. This means on ground, or (fall distance < maxUpStep and the player cannot fall a further (maxUpStep − fallDistance)).

When the guard applies, the move is trimmed:
1. X shrinks towards 0 in 0.05 steps while a thin slab is free of collisions. The slab is the box footprint shifted by the X move, shrunk by 1e-7, reaching from minY down to minY − maxUpStep. The meaning is "I could fall at least maxUpStep there".
2. Z is trimmed the same way.
3. Then the diagonal is trimmed, both axes together.

Consequences:
- A sneaking player can still step down by up to maxUpStep (0.6). This is why the wiki says sneaking prevents drops higher than the step height.
- Stepping up is unaffected, because the guard only trims horizontal movement before `collide`.

— [Player.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/entity/player/Player.java)

In 1.20.4 the same trimming tested the whole bounding box shifted by (dx, −maxUpStep, dz) with `noCollision`, instead of a thin slab under the feet. — [Player.java 1.20.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.4/client/net/minecraft/world/entity/player/Player.java)

**Fences and walls.** These are not refused explicitly. Their collision shapes are simply taller than any candidate.
- `FenceBlock` builds its collision shapes with height 24 (in 1/16 units), which is 1.5 blocks.
- `WallBlock` builds its collision shapes with heights 24/24, while the outline shape is 16/14.

A 1.5 top lies above maxUpStep, so `collectCandidateStepUpHeights` never offers it, and stepping onto a fence or wall with 0.6 is impossible. — [FenceBlock.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/level/block/FenceBlock.java); [WallBlock.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/level/block/WallBlock.java)

**Ceilings.**
- In 1.21+, a candidate sweep with y = h clips at a ceiling, because Y goes first. If the box then cannot clear the obstacle, the horizontal distance does not improve and the candidate is rejected. A low ceiling silently prevents the step.
- In the legacy version, candidate B ("rise as far as the ceiling allows, then move") exists for low ceilings.

— [Entity.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/entity/Entity.java); [Entity.java 1.20.4](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.20.4/client/net/minecraft/world/entity/Entity.java)

**Camera.** `Camera.setup` places the camera at lerp(yo, y, partialTick) + lerp(eyeHeightOld, eyeHeight, partialTick). `eyeHeight` eases towards the entity's eye height by a factor of 0.5 per tick, which only matters when the pose changes (sneak, swim). No step-specific smoothing exists: a step shows up as the usual one-tick (50 ms) interpolation between the previous and current position. — [Camera.java 1.21.11](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/client/Camera.java)

### Inferences
- The robust core is "resolve normally, then test a few alternative raises and keep one only if it is strictly better horizontally". It reuses the existing per-axis sweep unchanged, which suits a deterministic integer controller: candidates are evaluated in a fixed ascending order, and the comparison uses integer squared distances.
- On a 1/16 grid, the 1.21 candidate set is small and exact: the distinct box tops in the swept region that lie within (0, step], so at most step×16 values. Each candidate needs no step-down pass, and the result lands exactly on a box top, with no float drift.
- Minecraft refuses fences through geometry, not a flag: collision 1.5 > step 0.6. If our fence collision height is 1 block, as in the project's 2026-12-19 fences decision, a step of 0.6 refuses it the same way. That holds as long as step < 1.
- Vanilla accepts a one-tick snap and relies on render interpolation. A game with a 60 Hz or faster tick would see the snap even more briefly, but a 0.5-block snap in first person is still visible.

### Gaps
- There is no official Mojang source; decompiled mirrors are the only primary-ish source. Parchment/yarn parameter names were not checked.
- I did not verify the exact snapshot that introduced the candidate-height algorithm (somewhere between 1.20.6 and 1.21) or the `generic.` prefix removal (between 1.21.1 and 1.21.2), nor the changelogs that state it.
- Bug reports MC-267441 (step heights above 2 fail with blocks above) and MC-272808 ("steps too high when there's a gap") appeared only as search snippets. Their pages could not be fetched, so they are unverified.

## Q2. Luanti (Minetest): `collisionMoveSimple` step-up, stepheight, touching ground, sneak, camera smoothing

### Takeaway
Luanti uses a swept time-of-impact loop over all nearby boxes rather than a fixed axis order. When the nearest hit is horizontal, it is a stair if the box top lies strictly between the mover's feet and feet + stepheight and nothing blocks the rise above the advanced box. Such a box is marked `is_step_up` and ignored for the rest of the move, so horizontal motion continues through it. After the loop, the position Y is snapped instantly onto every marked box that the mover still overlaps in XZ. The player's stepheight is 0.6 on the ground and 0.2 in the air. The client camera then eases the snap with an exponential filter.

### Cited Findings
**Default stepheight.** The player default is `PLAYER_DEFAULT_STEPHEIGHT` = 0.6, multiplied by BS (BS = 10 internal units per node). — [constants.h 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/constants.h); [player_sao.cpp 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/server/player_sao.cpp)

The documented object property is `stepheight` (default 0): "object will climb upwards when it moves horizontally against a walkable node, if the height difference is within stepheight and if the object current max Y in the world is greater or equal than the node min Y". — [lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)

**Ground versus air (client `LocalPlayer::move`).** The stepheight passed in is the object's stepheight when `touching_ground` (from the previous move), else 0.2·BS. Players can therefore still step 0.2 node while airborne. This is the same in 5.10.0 and 5.18.1. — [localplayer.cpp 5.10.0](https://github.com/luanti-org/luanti/blob/5.10.0/src/client/localplayer.cpp); [localplayer.cpp 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/client/localplayer.cpp)

**Loop structure.** Inside each iteration:
1. Find the box with the smallest entry time.
2. `axisAlignedCollision` decides which axis is hit. It tests Y, then X, then Z.
3. Advance to the contact, then zero (or bounce) the hit axis.
4. Continue with the remaining dtime.

— [collision.cpp 5.10.0](https://github.com/luanti-org/luanti/blob/5.10.0/src/collision.cpp)

**Step test (5.10.0).** `step_up` is true when all four of these hold:
- the hit axis is not Y;
- feet (`movingbox.MinEdge.Y`) < box top;
- feet + stepheight > box top (a strict inequality);
- `wouldCollideWithCeiling(cinfo, stepbox, top − feet)` is false. Here `stepbox` is the moving box advanced horizontally by speed × remaining dtime. The ceiling check looks for any static box whose bottom lies between the mover's top and top + rise and that overlaps in XZ.

When `step_up` is true:
- the box is flagged `is_step_up`;
- the speed is not zeroed and no collision is reported;
- flagged boxes are skipped on later iterations.

— [collision.cpp 5.10.0](https://github.com/luanti-org/luanti/blob/5.10.0/src/collision.cpp)

**The actual raise.** In the "final touches" pass after the loop, for each flagged box whose XZ overlaps the final mover box, Y is set so that feet = box top. In 5.18.1, this happens only if the box top is still above the feet ("only allow stepping up, not down"). The ground test then marks `touching_ground` when |box top − feet| < 0.05. A source comment says players rely on this to climb stairs faster (PR #10587). — [collision.cpp 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/collision.cpp)

**5.18.1 refinements (latest tag; master was identical when checked).**
- **Shorter look-ahead.** The step box looks only slightly ahead, by nearest_dtime + 0.1 × the remaining time instead of the full remaining time. The source comment says this ensures "we also check above the node we collided with", to avoid glitches such as a stack of stairs.
- **`step_up_mode` object property.** It is `legacy` by default for players and entities, and the doc says it is supported by clients ≥ 5.16.0:
  - `legacy` always allows the step ("objects always jolt up on the edge of a node, which increases climbing speed");
  - `floaty` allows it only when speed.Y ≤ 0 ("allows walking over 1 node gaps");
  - `rigid` allows it only when speed.Y == 0 ("you cannot parkour clutch edges of nodes").

— [collision.cpp 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/collision.cpp); [lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)

**Sneak (client-side, `LocalPlayer::move`, not in collision.cpp).** Sneaking is possible when `could_sneak` holds: sneak pressed, not free-move, not in liquid, not climbing, and physics_override.sneak. In that case:
- **Clamp.** The player is kept above the last "sneak node". If the node top is less than 0.6·BS above the feet, X and Z are clamped to the node's top box widened by 0.49 × the collision box extent. Clamped speed components are zeroed.
- **Pull-up.** If the top is above the feet and the player is not rising, the player is eased up at y_diff·dtime·22 + 0.01·BS per step, capped at the top. This applies when y_diff < 0.6·BS. With `sneak_glitch` enabled, it also applies to higher tops if no intersection results; this is the old "sneak ladder/elevator" behaviour, and the node two above must be non-walkable unless sneak_glitch is on.

— [localplayer.cpp 5.10.0](https://github.com/luanti-org/luanti/blob/5.10.0/src/client/localplayer.cpp)

**Camera smoothing (`Camera::update`).** The upward delta is the new player Y minus the previous player-node Y.
- If the delta is between 0.01 and the stepheight, and the player is touching ground, smoothing turns on.
- While smoothing is on, the displayed Y = old·t + new·(1 − t), with t = exp(−23·frametime). This is a framerate-independent exponential approach with a time constant of about 43 ms.
- Smoothing turns off when the delta drops below 0.01 or exceeds the stepheight.

The source comment calls it smoothing "after the player instantly moves upward due to stepheight". Present in 5.10.0 and 5.18.1. — [camera.cpp 5.10.0](https://github.com/luanti-org/luanti/blob/5.10.0/src/client/camera.cpp); [camera.cpp 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/client/camera.cpp)

### Inferences
- Luanti's design separates three concerns: detect the step during the sweep, ignore that box, and snap Y at the end. It is simple, but it allows "jolting" up edges mid-jump (hence `step_up_mode`) and depends on a look-ahead heuristic for the ceiling test. For a server-authoritative fixed-point controller, the `rigid` semantics (step only when vertical speed is exactly 0 and on ground) is the least exploitable.
- A visual-only smoothing on the client (exponential, ~40 ms) on top of an instant physics snap is the common answer. Physics stays exact; only the rendered eye height lags.

### Gaps
- I did not check which drawtypes or collision boxes Minetest Game fences use (`enable_fence_tall` 1.5 vs 1.0). It is not in the engine.
- The server-side SAO for players does not run this client move (players are client-moved and checked by anticheat). How the server's movement anticheat tolerates step-ups was not researched.

## Q3. Vintage Story: `EntityBehaviorControlledPhysics` / `EntityBehaviorPlayerPhysics` stepping

### Takeaway
Vintage Story does not snap. While the entity tries to walk and is on the ground (or swimming), the game looks for collision boxes ahead whose top is within `StepHeight` (0.6) of the feet. It checks that the entity fits at the step position, then raises it a little each tick: `stepUpSpeed` 0.07 per 60 Hz tick for generic entities; for the client player 0.05 walking, 0.10 sprinting, 0.025 sneaking. Blocks can opt out with `CanStep=false`, which fences use. While stepping, the entity counts as on ground.

### Cited Findings
**Parameters.** `StepHeight` defaults to 0.6 ("1.0 equals a full block"), `stepUpSpeed` to 0.07, and `climbAnywhereStepThreshold` to 0.375. All three can be overridden from entity JSON (`stepHeight`, `stepUpSpeed`, `climbAnywhereStepThreshold`). — [BehaviorControlledPhysics.cs @81c063a (master, 1.23.0-pre era, 2026-12-14)](https://github.com/anegostudios/vsessentialsmod/blob/81c063ad7237bf743cd816451a5473061cbc09d8/Entity/Behavior/BehaviorControlledPhysics.cs); [VS API JSON docs](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.EntityBehaviorControlledPhysics.html); [VS modding wiki](https://wiki.vintagestory.at/Modding:Entity_Behavior_controlledphysics)

**Order inside the motion step.** The step runs after `ApplyTerrainCollision` has computed `newPos`, then `HandleSteppingOnBlocks` runs, then `HandleSneaking`.
- If the entity still collided horizontally and is not stepping, a small anti-stick nudge of 0.0025 is applied on the minor axis.
- `OnGround` is set to (vertical collision while falling and not climbing) OR `IsStepping`.

— [BehaviorControlledPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/81c063ad7237bf743cd816451a5473061cbc09d8/Entity/Behavior/BehaviorControlledPhysics.cs)

**Generic entity step (`HandleSteppingOnBlocks`).** The step is refused when:
- the entity slides on a steep collider;
- it has no walk input;
- it is neither on ground nor swimming;
- it is underwater.

Otherwise:
1. The search box is the collision box with Y2 raised to at least Y1 + StepHeight.
2. `FindSteppableCollisionBox` scans the cached collision boxes against this box with the walk vector:
   - It skips blocks with `CanStep == false`, unless the block is very low relative to the entity (entity height < 5 × block box height is skipped, so a small trough remains steppable). The same check applies to the block below a non-solid block, for example a lantern on a fence.
   - It returns no box at all if the entity is already stuck (unless `AllowStepWhenStuck`) or if it would hit a ceiling while moving up.
   - It keeps the highest box with 0 < top − feet ≤ StepHeight.
3. `TryStep` tests whether the entity fits at newPos + (move.x, top − feet + 0.03, move.z). If it fits, Y increases by `stepUpSpeed × dtFac`, where dtFac = dt × 60, and terrain collision is re-applied.
4. If the full diagonal fails, the X-only and Z-only variants are tried.

— [BehaviorControlledPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/81c063ad7237bf743cd816451a5473061cbc09d8/Entity/Behavior/BehaviorControlledPhysics.cs)

**Player "smooth stepping" (`EntityBehaviorPlayerPhysics`, client side).**
- **Sensor box.** It extends ahead along the normalized walk direction by 0.5 + 0.25 when sprinting, + 0.05 when sneaking, or + 0.2 otherwise, plus the half-width. It reaches up to max(feet + StepHeight, top), and 0.05 below the feet when airborne and not jumping.
- **`TryStepSmooth`.** For each steppable top, the game checks clearance with a thin box (±0.3 across the walk direction) placed at the box clamped into the step box, at top + `stepClearance` 0.03. If clear, the target Y is the current Y + `getStepUpSpeed`·dtFac, capped at the step top + 0.03 when the box does not yet touch the entity. `canStepUp` checks the headroom before Y is applied.
- **Speeds.** Walk 0.05, sprint 0.10, sneak 0.025 per 60 Hz tick.
- **Fallbacks.** Separate X/Z attempts and a collider-based path for moving entities and boats (`tryStepOnColliders`, slope tolerance 1/1024).

— [BehaviorPlayerPhysics.cs @81c063a](https://github.com/anegostudios/vsessentialsmod/blob/81c063ad7237bf743cd816451a5473061cbc09d8/Entity/Behavior/BehaviorPlayerPhysics.cs)

**Ground probe and fences.**
- A comment notes that smooth stepping leaves a small clearance above the deck, so a downward collision is not guaranteed each tick; a `probeStandingCollider` keeps `OnGround` true.
- The collision-box gather loop starts one block lower "for the extra high collision box of fences": VS fences are taller than one block, and they are excluded through `CanStep`.

— [BehaviorControlledPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/81c063ad7237bf743cd816451a5473061cbc09d8/Entity/Behavior/BehaviorControlledPhysics.cs)

**Sneak (`HandleSneaking`).** It applies while sneaking and on ground with no upward motion.
- If the current spot has support (a box shrunk by 0.1 horizontally, half height, probed `gravity·dt` below) but the resolved destination does not, X and then Z are reverted to the old value. On a climbable block they are reduced to 1/10 instead.
- The combined diagonal is re-tested so that a corner cannot be passed.
- Terrain collision is then re-applied.

— [BehaviorControlledPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/81c063ad7237bf743cd816451a5473061cbc09d8/Entity/Behavior/BehaviorControlledPhysics.cs)

**Community mods.** They raise the player StepHeight at spawn (for example to 1.2), which shows the field is runtime-mutable. — [StepUp (continued) mod page](https://mods.vintagestory.at/stepupcontinued)

### Inferences
- VS shows the alternative to snap-plus-camera-smoothing: physical gradual rise, about 3 to 6 blocks/s at 60 Hz. It costs complexity: sensor boxes, clearance epsilons, a ground probe to keep `OnGround` true mid-rise, and a slower climb while sneaking. A gradual rise is also part of the simulated state, so for a predicted, server-authoritative controller it must be deterministic and reproduced on both sides.
- A per-block "not steppable" flag (`CanStep`) complements geometric limits. It is useful when a block's collision top is within step range but stepping should be refused (for example a lantern on a fence, low troughs).

### Gaps
- I read master (1.23.0-pre era, commit 81c063a), not a release tag. Older stable releases (1.20/1.21) may differ, especially the smooth-stepping player code.
- How the server validates client-driven player physics during steps was not researched.

## Q4. Hytale

### Takeaway
Nothing primary is public about Hytale's stepping algorithm. One secondary guide says there is a client setting "Auto Step-Up" that climbs one-block rises without pressing jump. That sounds like an auto-jump, not a sub-block step, but this is unverified.

### Cited Findings
- A guide updated 2026-01-15 says a Gameplay setting called "Auto Step-Up" exists, which the guide calls Hytale's version of auto-jump. It "allows you to automatically walk up blocks with a max height of 1 unit". When it is off, "your character will now only move up blocks when you manually press the jump key". — [NerdsChalk: How to disable auto jump in Hytale](https://nerdschalk.com/?p=445030)
- Unofficial community documentation mentions a server-side `MovementSettings` class with physics multipliers, but no step-height field could be verified. A CurseForge plugin ("Better Movement") claims control over every native MovementSettings parameter. — [Unofficial Hytale docs: movement states](https://almanax-21.github.io/Hytale-documentation.github.io/systems/movement_states.html); [CurseForge: Better Movement](https://www.curseforge.com/hytale/mods/better-movement)

### Inferences
- If accurate, Hytale offers a one-block auto-climb as a player option. That is a gameplay choice distinct from the always-on sub-block step of 0.6 used by Minecraft, Luanti and VS.

### Gaps
- Unverified (secondary source only): the step height for half blocks, whether the climb is a jump impulse or a smooth step, whether the server is authoritative over it, and the exact MovementSettings field names.

## Q5. Other readable engines (Rust Minecraft reimplementations, Veloren)

### Takeaway
Azalea (a Rust Minecraft client/bot library) ports vanilla's legacy two-candidate step with a hard-coded 0.6, and the 1.21 sneak edge guard with the attribute value. Veloren has no step-height parameter: its "block-hop" lifts the character onto the top of any solid block it pushes into horizontally, if there is free space one level up and ground close below. Together with a snap-to-ground on descent, this makes one-block terrain walkable.

### Cited Findings
**Azalea `collide`** (commit fcf94f4, 2026-11-29):
- Trigger: on_ground, or (Y was clipped while moving down), with an X or Z hit.
- `max_up_step` is the literal 0.6; the comment marks the function as a port of `Entity.collide`.
- Candidates are "rise then move" and "rise in the stretched box, then move", followed by a step-down of (−step.y + movement.y). Strictly greater horizontal distance squared wins.

— [Azalea collision_impl/mod.rs](https://github.com/azalea-rs/azalea/blob/fcf94f4e0edc086b6369526d654126f3a2118ad3/azalea-physics/src/collision_impl/mod.rs)

**Azalea `maybe_back_off_from_edge`.**
- It uses the `step_height` attribute, `is_above_ground` (on ground, fall distance < step, and cannot fall step − fallDistance), and a 0.05 trimming loop per axis, then diagonally.
- `collide_with_shapes` does Y first, then the larger horizontal axis.

— [Azalea collision_impl/mod.rs](https://github.com/azalea-rs/azalea/blob/fcf94f4e0edc086b6369526d654126f3a2118ad3/azalea-physics/src/collision_impl/mod.rs)

**Veloren `phys/collision.rs`** (master @3c8b90d2, 2026-12-18).

Terrain collision:
1. Movement is split into increments of at most `min_step` = clamp(min(radius/2, height), 0.01, 0.3), with at most 100 increments.
2. In each increment, the code repeatedly finds the "most colliding" solid block (block AABBs have height `solid_height`, which allows partial blocks) and pushes out along the minimum-penetration axis, with up to 16 attempts.

Block-hop: when the push-out is horizontal, all three of these are required:
- the vertical penetration exceeds 0.1;
- the space at z = ceil(z + 0.1) is free;
- a collision exists 1.25 below the resolved position.

When these hold, z becomes max(z, block top), vertical velocity is clamped to ≥ 0, and the character is nudged 0.05 into the block when slow, to avoid jitter.

Step-down: after the loop, if the character is not grounded, vz ≤ 0, it was on ground, `block_snap` is on, it is not in liquid, and ground exists within 1.1 below, z snaps to floor(z − 0.1) + that block's solid height.

— [Veloren collision.rs](https://gitlab.com/veloren/veloren/-/blob/3c8b90d2/common/systems/src/phys/collision.rs)

### Inferences
- Veloren's approach (a penetration-based push-out with an implicit one-block hop) fits a free-form RPG with smooth terrain. Its implicit step height is about one block, gated by "next integer level free", which differs from the half-block step this project needs. Its "snap down to ground when walking off a small ledge" is a useful complement to step-up: without it, walking down stairs produces small falls with `on_ground` flicker.
- Azalea is a readable Rust reference for vanilla-compatible collision (per-axis sweep against voxel shapes), close to the target design: per-axis sweep with Y first, then the dominant horizontal axis.

### Gaps
- Valence (a Rust Minecraft server framework) has no built-in player physics to port; this is from my prior knowledge and was not re-verified. Terasology and other clones were not researched within the tool budget.
- I did not establish whether Veloren smooths the camera on block-hop. Client-side interpolation was not read.
