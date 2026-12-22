# Movement surfaces (friction, speed/jump factor, bounce, climbable) and interact-to-toggle block properties

Scope: (A) movement surfaces and (B) toggling or cycling a block state property on interaction, for Mossholm (authoritative server, client prediction, integer-only `game_sim` at 30 Hz, positions in 1/4096 block, factors in Q16).

Project facts read from the repository (not web sources), needed to interpret the findings:
- `crates/game_sim/src/physics/player.rs`: the tick is 30 Hz. Minecraft's 20 Hz constants were converted as follows: a per-tick factor `d` becomes `d^(20/30)`, and an acceleration in blocks/tick² is multiplied by `(20/30)²`. `GROUND_MOMENTUM` = `(0.6 × 0.91)^(2/3)` = 0.6680 → Q16 43 780. `AIR_MOMENTUM` = `0.91^(2/3)`. Accelerations are expressed as `top × (1 − momentum)`. `VELOCITY_EPSILON` = 8 units. Ground friction 0.6 is hard-coded into `GROUND_MOMENTUM`.
- `crates/game_sim/AGENTS.md`: `VoxelWorld::block()` returns `None` for an unloaded chunk ("unknown", never air). A move that touches an unknown cell freezes the player. Block properties come from the `Blocks` registry. Edits go through the pure `edit::try_edit`, which client prediction and the server call identically. An aim whose hit lies off the aimed state's selection gives `EditError::TargetChanged`.

---

## A1. How Minecraft Java applies block friction (slipperiness) to horizontal velocity, and which block it samples

### Takeaway
Each tick, Minecraft adds an acceleration `0.1 × M × 0.216 / S³` (ground) or 0.02 (air) to the horizontal velocity, moves, then multiplies the velocity by `S × 0.91` on the ground or by 0.91 in the air. `S` is the slipperiness of the block at `floor(y − 0.5)` under the player's position (default 0.6, slime 0.8, ice/packed/frosted 0.98, blue ice 0.989). The `1/S³` term keeps the top speed roughly constant across surfaces: what changes is how long it takes to reach that speed and to stop.

### Cited Findings
- Tick order: "acceleration is added to velocity, the player moves (position + velocity), and velocity is reduced to simulate drag". Ground momentum = previous velocity × S(t−1) × 0.91. Ground acceleration = 0.1 × M × E × (0.6/S)³. Air momentum = previous × S(t−1) × 0.91, with S = 1.0 airborne. Air acceleration = 0.02 × M. — [MCPK wiki, Horizontal Movement Formulas](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- Movement multiplier M: sprint 1.3, walk 1.0, sneak 0.3, stop 0. A separate factor of 0.98 applies by default (1.0 at a 45° strafe). Effects: E = (1 + 0.2 × Speed) × (1 − 0.15 × Slowness). — [MCPK wiki](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- Negligible speed: a momentum below 0.005 (1.8) is cancelled; "In 1.9+, they are compared to 0.003 instead." — [MCPK wiki](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- Slipperiness values: default 0.6, slime 0.8, ice 0.98, airborne 1.0 — [MCPK wiki](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas). Code table: slime 0.8, ice 0.98, packed_ice 0.98, frosted_ice 0.98, blue_ice 0.989 — [prismarine-physics index.js](https://raw.githubusercontent.com/PrismarineJS/prismarine-physics/master/index.js)
- Blue ice was changed "from 0.999 to 0.989" in snapshot 18w16a, which makes blue ice the lowest-friction block — [Minecraft Wiki (fandom), Blue Ice](https://minecraft.fandom.com/wiki/Blue_Ice), reported through search snippets (page not fetched in full).
- Sampled block, from azalea-physics 0.17.0+mc26.4, a Rust reimplementation of Minecraft physics: `get_block_pos_below_that_affects_movement` uses `(position.y - 0.5f64).floor() as i32`. `travel_in_air` reads `block_below.behavior().friction` at that position and computes `let inertia = if on_ground { block_friction * 0.91 } else { 0.91 };`. After the move, `velocity = { x: movement.x * inertia, y: movement.y * 0.98, z: movement.z * inertia }`. Gravity of 0.08 is subtracted before the y drag. — [azalea travel.rs](https://azalea.rs/src/azalea_physics/travel.rs.html), [azalea-physics lib.rs on docs.rs](https://docs.rs/azalea-physics/latest/src/azalea_physics/lib.rs.html)
- Acceleration term in azalea: `speed * (0.21600002f32 / (friction * friction * friction))`. In the air: `if sprinting { 0.025999999 } else { 0.02 }`. — [azalea lib.rs](https://docs.rs/azalea-physics/latest/src/azalea_physics/lib.rs.html)
- prismarine-physics folds the 0.91 into the same expression: `inertia = slipperiness * 0.91; acceleration = attributeSpeed * (0.1627714 / (inertia * inertia * inertia))`. 0.1627714 = 0.216 × 0.91³, so this is the same formula. It also samples `entity.pos.floored().offset(0, -0.5, 0)`. — [prismarine-physics](https://raw.githubusercontent.com/PrismarineJS/prismarine-physics/master/index.js)
- A non-full block of half-block height or less placed on packed ice "inherits the same slipperiness as the ice below it". This follows from sampling at y − 0.5. — [Minecraft Wiki, Packed Ice](https://minecraft.wiki/w/Packed_ice), via search snippet.
- Bedrock models friction the other way round: `minecraft:friction` ranges from 0.0 to 0.9, "Higher values result in more friction (less sliding). The default value is 0.4 … Ice uses 0.02." — [Microsoft Learn, minecraft:friction](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_friction) (doc updated 2026-04-21)

### Inferences
- Bedrock's `friction` is `1 − Java slipperiness` (0.4 = 1 − 0.6, 0.02 = 1 − 0.98). The two editions express the same quantity.
- Worked numbers at 20 Hz, walking forward (`a = 0.1 × 0.98 × 0.216/S³`; top speed `a/(1 − 0.91S)`; ticks to reach 90 % = `ln 0.1 / ln(0.91S)`). These are my arithmetic, not a source:
  - default S = 0.6: a = 0.098, inertia 0.546, top 0.2159 b/t = 4.317 m/s (this matches the known walk speed), 90 % in about 3.8 ticks.
  - ice S = 0.98: a = 0.0225, inertia 0.8918, top 0.208 b/t, 90 % in about 20 ticks.
  - blue ice S = 0.989: inertia 0.900, top 0.219 b/t, 90 % in about 22 ticks.
  - slime S = 0.8: inertia 0.728, top ≈ 0.152 b/t before slime's extra slowdown (see A3).
  So the `1/S³` term keeps the top speed within about 5 % of normal. Slipperiness mainly lengthens acceleration and stopping: about 5 times longer on ice.
- The momentum multiplier uses the friction of the block below at the end of tick t, so it applies to the velocity that tick t+1 starts with. MCPK's notation S(t−1) for momentum and S(t) for acceleration is the same rule. This matters for prediction: the friction is a pure function of the position and the world at that tick.
- For Mossholm at 30 Hz, the existing conversion generalises to each slipperiness S:
  - `momentum_30(S) = (0.91 S)^(2/3)`;
  - `top_ratio(S) = [0.216/S³ / (1 − 0.91S)] / [1/(1 − 0.546)]` (top speed relative to the default surface);
  - `accel_30(S, mode) = TOP_mode × top_ratio(S) × (1 − momentum_30(S))`.
  Air stays as it is now (`AIR_MOMENTUM`, `AIR_ACCEL`), since airborne S = 1.
- Fixed point without `powf`. Options, from most to least restrictive:
  1. **Discrete levels** (Luanti-style): the engine has a small table, for example 8 to 16 slipperiness levels, holding precomputed Q16 `momentum` and `accel` per level and per movement mode. The table is generated offline by a script or a unit test in f64 and committed as integer literals, with a test that recomputes them and checks the rounding. Packs pick a level. Determinism is trivial and the cost is one indexed load.
  2. **Rational per-mille slipperiness in data** (`slipperiness: 980`), with the Q16 factors derived at content load by **integer** math only. `(0.91S)²` is computed in u64 fixed point, then an integer cube root (binary search or Newton on u64/u128, which is exact and deterministic) gives `(0.91S)^(2/3)`. `1/S³` is a u128 division. Client and server derive the same integers from the same content hash. The content load path is not tick code, but it must still avoid libm transcendental functions so that both sides get bit-identical tables. Basic f64 `+ − × ÷ sqrt` are correctly rounded under IEEE, but integers are simpler to audit.
  3. Recommended: option 2 for authoring, with option 1's guard. Clamp the per-mille value to a validated range, for example [0, 999], and reject S ≥ 1.0 (zero ground drag gives unbounded sliding; Minecraft's air has S = 1 but also its own acceleration).
- Sample the same cell as Minecraft: the cell containing `(feet_y − 2048 units)` (y − 0.5 block) under the player's **centre** X/Z, not under each corner of the AABB. Minecraft uses `position`, which is the centre of the bottom face. For two-part cells (half-cells), define which half provides the friction. Minecraft's rule follows naturally: the part whose top surface is the one stood on. A thin layer of at most half a block on ice inheriting the ice's friction is the Minecraft behaviour and is a design choice.

### Gaps
- I did not fetch Mojang's decompiled `LivingEntity.travel` directly. The formulas come from azalea (a careful port, version-tagged mc26.4), prismarine-physics and the MCPK wiki, which agree with each other.
- The current Java code may add a small epsilon to the 0.5 offset (the "0.500001" in the question). azalea uses exactly 0.5, so this is unverified.

---

## A2. speedFactor (soul sand, honey) and jumpFactor (honey)

### Takeaway
`speedFactor` multiplies the horizontal velocity once per tick inside `move()`, after the displacement and before the friction inertia. Its effect is "extra momentum loss", not a cap. `jumpFactor` multiplies the 0.42 jump impulse. Both come from the block at the feet if that block's factor is not 1, otherwise from the block at y − 0.5.

### Cited Findings
- Jump: `0.42 * block_jump_factor(world, position)` plus the jump-boost term `0.1 * (level + 1)`. Then `velocity.y = max(jump_power, old_velocity.y)`. `block_jump_factor` reads the block at `position` (feet), and "uses the feet block's jump factor unless it equals 1, then falls back to the block below" at `get_block_pos_below_that_affects_movement`. — [azalea lib.rs](https://docs.rs/azalea-physics/latest/src/azalea_physics/lib.rs.html)
- prismarine-physics constants: `soulsandSpeed: 0.4`, `honeyblockSpeed: 0.4`, `honeyblockJumpSpeed: 0.4`, applied as `vel.x *= …; vel.z *= …`. Jump: `vel.y = 0.42 * (blockBelow is honey ? honeyblockJumpSpeed : 1)`. — [prismarine-physics](https://raw.githubusercontent.com/PrismarineJS/prismarine-physics/master/index.js)
- Players on honey move at "2.508 m/s, about a 60% reduction from the normal walking speed". Jump height drops from about 1¼ blocks to "about 3⁄16 blocks, an 85% reduction". The effect passes through carpets, bottom slabs and daylight detectors (half-height blocks) on honey. MC-1133: honey's effect is "calculated based on the block under the center of the player". — [Minecraft Wiki, Honey Block](https://minecraft.wiki/w/Honey_Block)
- Honey also gives an 80 % fall damage reduction, slow sliding down its sides (Java keeps horizontal momentum, which decays gradually; Bedrock resets it), and 23w18a made edge-touching entities sticky. — [Minecraft Wiki, Honey Block](https://minecraft.wiki/w/Honey_Block)

### Inferences
- The wiki's 2.508 m/s pins down where speedFactor sits in the tick. With `u(t+1) = sf × inertia × u(t) + a` (move with u, then × sf, then × inertia, then the next tick adds a), honey gives `u* = 0.098 / (1 − 0.4 × 0.546) = 0.1254 b/t = 2.508 m/s`, an exact match. Applying sf to the whole velocity, acceleration included, would give about 1.0 m/s. So the order is: add acceleration, move, multiply by speedFactor, multiply by friction inertia. (My derivation; it uses the honey constant 0.4 that all sources agree on.)
- **Conflict on honey's jumpFactor**: prismarine-physics uses 0.4. My recollection of Mojang's `Blocks.java` is `speedFactor(0.4F).jumpFactor(0.5F)`, which is **unverified**: the exact-string search found no copy. Simulating the 20 Hz jump (y += v; v = (v − 0.08) × 0.98) gives about 1.252 blocks for 0.42 (this matches the wiki's 1¼), about 0.384 for 0.21 (factor 0.5) and about 0.26 for 0.168 (factor 0.4). Neither reproduces the wiki's 3⁄16 (0.1875). Treat the wiki's "85%" as approximate and choose by feel.
- For Mossholm, a speedFactor in data converts to 30 Hz as `sf^(2/3)` (for example 0.4 → 0.543), and the ground recurrence becomes `v = (v × sf_30 × momentum_30) + accel` with the displacement taken before the multiply, as in Minecraft. Store `sf_30` as Q16, either precomputed (table) or derived with the same integer cube root as A1. jumpFactor multiplies `JUMP_VELOCITY` directly in Q16. Since the project's jump is derived from target height and time, a jumpFactor `j` gives an apex of about `j² × 1.29` blocks (ignoring drag).
- The "feet block first, else block below" rule lets thin blocks such as a pressure plate or carpet carry their own factor, while a full block's factor applies when the player stands on it. Keep that rule. It is two cell reads per tick per player, so cheap and activity-driven.

### Gaps
- Mojang's exact Java source for `Entity.getBlockSpeedFactor` was not fetched. The "feet unless 1, else below" rule for speed is inferred from azalea's verified jump-factor rule and the soul sand/honey behaviour, and is unverified for speed specifically. Water and bubble column exclusions are unverified.

---

## A3. Slime bounce and slime's walking slowdown

### Takeaway
On landing on a slime block without sneaking, the vertical velocity is reversed (`vy = −vy`) for living entities. Air drag and gravity make each bounce lower. Sneaking suppresses the bounce and still cancels fall damage (since 1.21.2). Slime also slows walking well beyond what its 0.8 slipperiness explains.

### Cited Findings
- Bounce "to a height proportional to the falling velocity": 255-block fall → about 50 blocks, 50 → 22, maximum bounce 57.625 blocks. No bounce from the side unless the block is moved by a piston. Half-blocks on top (cake, slab) stop the bounce. — [Minecraft Wiki, Slime Block](https://minecraft.wiki/w/Slime_Block)
- "A player holding sneak does not bounce at all and still takes no fall damage". 1.21.2-pre2: "Slime blocks now cancel fall damage when sneaking". 24w33a: "jumping can no longer cancel the bounce". 23w18a: entities landing on the edge bounce. — [Minecraft Wiki, Slime Block](https://minecraft.wiki/w/Slime_Block); MC-275834 (jump key cancelling the bounce, fixed in 24w33a) — [Mojira MC-275834](https://bugs.mojang.com/browse/MC-275834)
- Walking on slime: "1.359 m/s, a speed reduction of around 70%". — [Minecraft Wiki, Slime Block](https://minecraft.wiki/w/Slime_Block)
- prismarine-physics: when vertical movement was blocked, it samples `pos.offset(0, -0.2, 0)`; if that block is slime and the player is not sneaking, `vel.y = -vel.y`. There is no damping factor. — [prismarine-physics](https://raw.githubusercontent.com/PrismarineJS/prismarine-physics/master/index.js)
- Luanti `bouncy` group: "value is bounce speed in percent". A positive value lets jumping or sneaking on impact raise or lower the bounce; a negative value bounces the same but cannot be controlled. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

### Inferences
- Mojang's `SlimeBlock` (methods `updateEntityAfterFallOn`, `bounceUp`, `stepOn` exist per the Yarn/Forge javadoc listings) probably uses `vy = −vy × (living ? 1.0 : 0.8)` and, in `stepOn`, multiplies x/z by `0.4 + |vy| × 0.2` when `|vy| < 0.1`. This is my recollection, **unverified**. With those values I compute about 1.17 m/s on slime, not the wiki's 1.359, so at least one constant or the ordering is off. Do not port the constants blindly.
- A data design closer to Luanti's is cleaner: `bounce: percent` (Q16 restitution, 0 to 100 %), applied on the tick a downward move is stopped by the top face of a bouncy cell. Sneak suppresses it (Minecraft); fall damage is controlled separately (`fall_damage_percent`, as in Luanti's `fall_damage_add_percent`). An optional "controllable" flag would follow Luanti's sign convention.
- Fixed point: `vy_new = −(vy × restitution_q16) >> 16`, computed on the absolute value as the crate rule requires ("`>> 16` on a negative value stays stuck at −1"). Bounded: `|vy| ≤ TERMINAL_FALL_SPEED`, so the bounce cannot exceed what `move_aabb` already sweeps.
- Determinism and prediction: the bounce depends on the impact velocity, so a 1-unit difference in the predicted fall gives a different apex. Since client and server run the same integer code, they agree as long as the inputs match. Bounces amplify input timing errors less than ice does, but a mid-air correction near a slime block is visible.

### Gaps
- I did not fetch the Java `SlimeBlock` source. The damping for non-living entities and the `stepOn` formula are unverified.

---

## A4. Climbable blocks (ladder, vines, scaffolding)

### Takeaway
While the player is inside a climbable block, Minecraft clamps horizontal velocity to ±0.15 b/t and downward velocity to −0.15 b/t (0 while sneaking, except on scaffolding). If the player collides horizontally or holds jump, it sets `vy = 0.2` before gravity and drag, which nets about 2.35 m/s upward. Climbing also resets the fall distance.

### Cited Findings
- azalea: `const CLIMBING_SPEED: f64 = 0.15_f32 as f64;`. In `handle_on_climbable`, while crouching and descending, `y = 0` unless the block is scaffolding. In `handle_relative_friction_and_calculate_movement`: `if horizontal_collision || jumping { if on_climbable || block_at_feet == PowderSnow { velocity.y = 0.2 } }`. — [azalea lib.rs](https://docs.rs/azalea-physics/latest/src/azalea_physics/lib.rs.html)
- prismarine-physics: `vel.x = clamp(-0.15, vel.x, 0.15)`, the same for z, `vel.y = max(vel.y, sneak ? 0 : -0.15)`, then `vel.y = ladderClimbSpeed (0.2)` when climbing. `isOnLadder` is true for ladder or vine. — [prismarine-physics](https://raw.githubusercontent.com/PrismarineJS/prismarine-physics/master/index.js)
- Ladder wiki: the player "moves upward at about 2.35 blocks per second" when pushing against a wall. In a 1×1 shaft, holding jump also climbs (Java 18w45a, Bedrock 1.11.0). Descent is "about 3 blocks per second". Sneaking holds the player in place. Entering a ladder means "no damage is taken". An open trapdoor directly above a ladder, facing the same way, is also climbable (Java). Bedrock: "waterlogged ladders cannot be climbed". — [Minecraft Wiki, Ladder](https://minecraft.wiki/w/Ladder)
- Luanti: `climbable = false` — "If true, can be climbed on like a ladder". `disable_descend` group: the player cannot actively descend with Sneak/Aux1, only in liquids and climbable nodes. `disable_jump`: the player cannot jump from the node, including when its feet are inside the node. `move_resistance`: an integer in [0, 7] that "Slows down movement of players through this node"; if nil, it equals `liquid_viscosity`. — [Luanti definition tables](https://api.luanti.org/definition-tables/), [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

### Inferences
- The numbers check out: (0.2 − 0.08) × 0.98 = 0.1176 b/t = 2.35 m/s, which matches the wiki's climb speed, and 0.15 b/t = 3 m/s matches the descent. This confirms the order of the azalea code (set vy = 0.2, move, then gravity and drag).
- For Mossholm at 30 Hz, do not copy "set 0.2, then subtract gravity". Define climb behaviour from target speeds in m/s, converted to units/tick at 30 Hz:
  - climb up ≈ 2.35 m/s = 0.0783 b/t = 321 units/tick;
  - maximum descent 3 m/s = 0.1 b/t = 410 units/tick;
  - horizontal clamp 0.15 b/t at 20 Hz = 3 m/s = 410 units/tick.
  Put these in a data-driven `climbable` component with optional per-block overrides (`climb_speed`, `descend_speed`, `sneak_holds: bool`; scaffolding has `sneak_holds = false` and descends when sneaking).
- "Climbing when pushing into a wall" relies on `horizontal_collision` from the previous move. That is state that must live in `MoveState` (the AGENTS.md rule: anything that affects the next tick lives in `MoveState`, never in a `Local`), so the prediction replays it identically.
- Which cell counts as "on climbable": Minecraft uses the block at the entity's feet position (the `blockPosition`), not any cell the AABB overlaps (inference from azalea using `position`; unverified for the trapdoor special case). Use one well-defined cell (feet centre) so that client and server cannot disagree on overlap edge cases.
- Fall damage, when it exists: reset the fall distance while on a climbable.

### Gaps
- The full list of Minecraft's `#climbable` tag members (vines, twisting/weeping vines, cave vines, scaffolding) was not confirmed from a fetched source. The Ladder page only lists the ladder.

---

## A5. Prediction, chunk borders, surface changes and anti-cheat

### Takeaway
Surface rules are safe to predict only if they are a pure function of (position, the world cells read, `MoveState`, input), computed by the same integer code on both sides. The risks are reading an unknown cell, a surface block changing between the client's prediction and the server's tick, and speed checks that assume default friction.

### Cited Findings
- Client prediction requires determinism: "given a game state and a set of inputs, the result is completely predictable". Inputs carry sequence numbers. On an authoritative update, the client adopts the server state, drops acknowledged inputs and "applies all the input still not seen by the server". Without reconciliation, the player sees snapping. — [Gabriel Gambetta, Client-Side Prediction and Server Reconciliation](https://www.gabrielgambetta.com/client-side-prediction-server-reconciliation.html)
- Honey's slowdown is computed "based on the block under the center of the player" (MC-1133, fixed). 23w18a fixed edge-touching entities not being affected. This is an example of sample-point bugs in a mature engine. — [Minecraft Wiki, Honey Block](https://minecraft.wiki/w/Honey_Block)

### Inferences
- **Same sample point**: both sides call one shared function `surface_at(world, pos) -> SurfaceParams`, which returns the friction level, speedFactor, jumpFactor, bounce and climbable flags. It must not be reimplemented on the client.
- **Unknown cells**: `VoxelWorld::block()` returns `None` for unloaded chunks, and a move touching an unknown cell already freezes the player. The surface lookup at y − 0.5 or at the feet must follow the same rule: if unknown, freeze, never "default friction". Otherwise a client whose chunk under it has not yet arrived predicts default friction while the server applies ice, which gives a guaranteed correction.
- **Surface changes under a player**: when a block under a player changes (someone breaks the ice, or a lamp-style permutation changes friction), the client learns of it one round-trip late. Reconciliation then replays the stored inputs against the **current** world, not the world at that tick, so the replay may still differ from the server's. lightyear rolls back the predicted entity, not the voxel world, and the voxel world is not rolled back in this project (inference). Accept a small correction. This is the same class of error as an edit under the player today. Mitigations: keep the surface lookup per tick (no caching across ticks), and rely on the existing correction smoothing.
- **Friction amplifies timing errors**: on ice (inertia ≈ 0.89 per 20 Hz tick, ≈ 0.93 at 30 Hz), a one-tick input misalignment persists in velocity about 5 times longer than on the default surface. Mispredictions on ice are therefore larger and longer. Correction smoothing must not hide a real desync: test with the `snapshot_determinism`-style tests on an ice surface.
- **Anti-cheat**: movement is already authoritative (the server simulates from inputs), so ice and boosts are not a cheat vector as such. Any separate speed sanity check (for example a maximum displacement per tick or per window) must use the maximum over all surfaces in the loaded content: top speed with the largest speedFactor and the smallest friction, plus bounce velocity, plus knockback. Derive that bound from the content tables at load time rather than hard-coding it. A content pack with a speedFactor above 1 must raise the bound, or be rejected by validation.
- **Bounds**: validate surface parameters at content load (slipperiness < 1.0, speedFactor in (0, max], jumpFactor in [0, max], bounce ≤ 100 %) so that the per-tick displacement stays within `move_aabb`'s bounds. AGENTS.md requires updating the bounds proptest when the maximum speed changes.

### Gaps
- No source was found on how lightyear 0.31 interacts with a non-rolled-back voxel world during replay. This is a project-specific behaviour to verify in tests.
- No public source was found with exact numbers for Minecraft anti-cheat speed checks on ice. Paper and other server software have movement checks, but none were fetched.

---

## B1. How engines implement toggle/cycle on interaction

### Takeaway
All engines model a toggle as "on use: read the current state, compute the next value of one property, write the new state, notify neighbours". The timed revert of a button is a one-shot scheduled block tick (Java) or a node timer (Luanti), never a random tick. Bedrock moved from data-only event responses to script custom components that call `block.setPermutation(permutation.withState(...))`.

### Cited Findings
- Java `ButtonBlock` has the field `ticksToStayPressed` (constructor `ButtonBlock(BlockSetType, int ticksToStayPressed, Properties)`), the methods `press(state, level, pos, player)`, `useWithoutItem(...)` (the interaction), `tick(state, ServerLevel, pos, random)` (overrides `BlockBehaviour.tick`, the scheduled tick), `entityInside` and `checkPressed` (arrows) and `onExplosionHit`, and a `POWERED` BooleanProperty. — [NeoForge 1.21.x javadoc, ButtonBlock](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/world/level/block/ButtonBlock.html)
- Press duration: "A stone button stays on for 20 ticks (1 second), while a wooden button stays on for 30 ticks (1.5 seconds)". The button is "a monostable power source". States: `face` (wall/ceiling/floor), `facing`, `powered`. "When a button changes state it provides a redstone update to all redstone components adjacent to itself." — [Minecraft Wiki, Button](https://minecraft.wiki/w/Button)
- Bedrock custom components: `registerCustomComponent(name, component)` inside `system.beforeEvents.startup`. Events are "stateless", with the block passed in the event. Example: `e.block.setPermutation(BlockPermutation.resolve(...))`. Version 2 adds per-component JSON parameters, and a component on a permutation overrides the base component. — [Microsoft Learn, Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components) (updated 2025-10-22)
- Luanti: `on_rightclick = function(pos, node, clicker, itemstack, pointed_thing)` — "Called when clicker used the 'place/build' key"; "Shall return the leftover itemstack". `on_timer = function(pos, elapsed, node, timeout)`, called by NodeTimers (`core.get_node_timer`, `NodeTimerRef`); "return true to run the timer for another cycle". — [Luanti definition tables](https://api.luanti.org/definition-tables/)

### Inferences
- The Java structure separates three concerns that Mossholm should keep separate:
  1. the **interaction** (`useWithoutItem`), which validates and changes state;
  2. the **state change** itself (a new `BlockState` written, neighbours updated);
  3. the **scheduled consequence** (`tick` after `ticksToStayPressed`).
- Recollection, **unverified** (I did not fetch Mojang's source):
  - `ButtonBlock.useWithoutItem` returns early (consumes the click, no change) if already `POWERED`, so re-pressing a pressed button does not extend the timer;
  - `press` sets `POWERED = true` and calls `level.scheduleTick(pos, this, ticksToStayPressed)`;
  - `tick` sets `POWERED = false`, unless a wooden button still has an arrow inside, in which case it reschedules.
  - `LeverBlock.pull` cycles `POWERED`.
  - `TrapDoorBlock` toggles `OPEN`; iron trapdoors are not openable by hand (`BlockSetType.canOpenByHand`).
- Bedrock's older data-only path was the `minecraft:on_interact` trigger with `set_block_property`/`set_block_state` event responses (Holiday Creator Features). It was removed in favour of custom components. The removal version was not verified.
- Luanti's `swap_node` (change a node without triggering `on_destruct`/`on_construct`) is the idiomatic toggle there (from memory; the fetch of lua_api.md was cut before that section).

### Gaps
- The bodies of Mojang's `ButtonBlock`, `LeverBlock` and `TrapDoorBlock` methods were not fetched.
- The Bedrock `on_interact` removal version is unverified.
- The Luanti `swap_node` text was not fetched (the page was truncated).

---

## B2. A generic data design for "interact → set/cycle a property", timed reverts and permutations

### Takeaway
Generalise the existing `swing(property)` into one interaction component with a small, closed set of actions: `toggle(bool prop)`, `cycle(enum prop, order)`, and `set(prop, value)`. Each action has optional conditions and an optional `revert_after: ticks`. The revert is a one-shot entry in a persisted, budgeted scheduled-update queue keyed by due tick, with catch-up on load. Effects such as light emission come from the existing per-state permutations, not from the interaction.

### Cited Findings
- Button reverts after a fixed duration (20 or 30 ticks) — [Minecraft Wiki, Button](https://minecraft.wiki/w/Button). It uses the scheduled `tick` method, distinct from random ticks — [NeoForge javadoc, ButtonBlock](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/world/level/block/ButtonBlock.html).
- Luanti uses per-node timers with an explicit timeout; `on_timer` returning true repeats — [Luanti definition tables](https://api.luanti.org/definition-tables/).
- Bedrock: a component on a permutation overrides the base, so behaviour can depend on state ("permutation components") — [Microsoft Learn, Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components).

### Inferences (design proposal)
- Example data (RON-ish, neutral names):
  ```
  interact: [
    ( action: Toggle("powered"), revert_after: Some(30) ),  // a momentary switch
  ]
  interact: [ ( action: Cycle("mode", order: ["a","b","c"]) ) ]
  interact: [ ( action: Toggle("open"), when: [ Not(Is("locked", true)) ], hand: true ) ]
  ```
  Validation at content load:
  - the property exists and has the right kind;
  - each `Cycle` order lists only declared values;
  - `revert_after` is within bounds (for example 1 to 1200 ticks);
  - every resulting state is a valid state of the same block.
  This mirrors the rule "`placement_state` output is always a state of the requested block".
- **Pure resolver**: `interact_result(registry, state, action, ctx) -> Result<new_state, Error>` lives in `game_sim`, next to `try_edit`, and the client and the server call it identically. It is the same pattern as `swing`.
- **Effects through permutations**: the lamp's `lit = true` state carries `emits_light: 14` (or similar) in its permutation. The toggle only changes the state id. Light, mesh and neighbour updates follow from the ordinary "block state changed" path. The interaction never names light. This keeps the engine generic (INV-16: name the mechanism).
- **Timed revert without random ticks (ADR 0029)**:
  - On a successful toggle with `revert_after = n`, push `(due_tick = now + n, pos, expected_state_after_toggle, generation)` into a per-chunk scheduled-update set, indexed globally by due tick (for example a `BTreeMap<(Tick, BlockPos), …>` on the server; deterministic order by key).
  - Each tick, pop at most a budget K of due entries.
  - When an entry fires, re-check that the block is still exactly `expected_state`. If it was broken, replaced or re-toggled, drop the entry: a stale event must never toggle a different block.
  - Persist pending entries with the chunk. On chunk load, apply every entry whose due tick has passed at once (catch-up). This matches "a lasting process is caught up, bounded, when observed or loaded".
  - Re-press while pressed: either no-op (Minecraft-like, as recalled above) or re-arm. Pick one and test it. No-op is simpler and idempotent.
- **Cost**: a toggle is O(1) plus the existing state-change path (light update bounded by the light engine's budget, remesh of one chunk plus its neighbours). The scheduled queue is driven only by player activity. Nothing scans.

### Gaps
- No external source covers persistence of scheduled block updates across chunk unloads in a 1000-player server. Minecraft stores block ticks per chunk (a commonly known `block_ticks` chunk NBT list, unverified here).

---

## B3. Network/authority: validation, rate limits, prediction, conflicts, idempotence

### Takeaway
Treat a toggle exactly like the existing `Edit::Interact`:
- the server re-checks reach, line of sight, that the block is interactive by hand and the action's conditions;
- the client predicts the new state with the same pure function;
- the intent should carry the state the client saw, so that a duplicate or concurrent toggle becomes a no-op (compare-and-set), not a double flip.

Rate-limit per player, because every toggle triggers light, mesh and neighbour work.

### Cited Findings
- Authoritative state with prediction and reconciliation; some state "shouldn't be changed locally until the server confirms it" — [Gambetta](https://www.gabrielgambetta.com/client-side-prediction-server-reconciliation.html).
- Every button state change sends an update to all adjacent components — [Minecraft Wiki, Button](https://minecraft.wiki/w/Button). This is the per-toggle fan-out to budget.

### Inferences
- **Toggle is not idempotent**. Two players flipping the same lever in the same tick, or one retransmitted intent, would cancel out or flip twice. Fix: the intent includes `expected: StateId` (or the value of the property the client saw). The server applies the action only if the current state equals `expected`, otherwise it returns `TargetChanged`, which the project already uses for an aim off the selection. Order within a tick: the server processes intents in a deterministic order (by arrival or by PlayerId); the first wins and the second gets `TargetChanged`, so its client prediction rolls back. This is idempotent under replays.
- **Prediction**:
  - The client predicts the toggled state immediately (the same `interact_result`), and also predicts its visual effects locally (light and mesh), as for block edits.
  - It does **not** predict the timed revert, or predicts it purely cosmetically. The server's revert arrives as an ordinary block change. A predicted revert that disagrees with the server's (because the server dropped the event: block changed) would cause flicker.
  - If the server rejects, the client restores the authoritative state when it arrives. Reuse the existing rejection path of `swing`.
- **Validation checklist** (server-authority-review):
  - `block`, `face` and `hit` bounded (already the case for `Interact`);
  - reach from the server-side eye (`EDIT_REACH`);
  - the chunk is loaded on the server (otherwise reject, never load on demand from an intent);
  - the block has an `interact` component whose `hand: true`;
  - the conditions are satisfied;
  - `expected` matches;
  - the per-player rate limit passes.
- **Rate limit**: a token bucket per player for interactions, separate from or shared with edits. Without it, a hostile client can spam toggles of a lamp and force a light recomputation and a remesh per message ("lever spam" lag machines are a known Minecraft server problem, but I found no source to cite: **unverified**). Also cap the scheduled-revert queue per chunk, or per player, so that one player cannot fill it.
- **Conflicts with movement**: a toggle that changes collision (trapdoor or door opening onto a player) must use the existing "an edit never leaves a player inside a shape" rule (`ObstructedByPlayer`). The scheduled revert must apply the same rule: if a closing would trap a player, either delay it (reschedule, bounded) or skip it. Pick one and document it.
- **A toggle that changes a surface property** (for example a block whose `powered` permutation changes friction) feeds into A5: movement mispredictions near it are expected for one RTT.

### Gaps
- No public source was found on lightyear 0.31 specifics for predicting non-entity (voxel) state. The project already does this for `swing`, so reuse that path.
- No authoritative numbers were found for interaction rate limits in Minecraft server software.
