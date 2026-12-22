# Swimming and in-fluid movement physics for a deterministic, client-predicted voxel controller

Scope: exact Minecraft Java numbers and rules for movement in fluids, how other voxel games do it,
the prediction risks, and how to carry 20 Hz floating-point constants into Mossholm's 30 Hz
fixed-point controller (`crates/game_sim/src/physics/player.rs`: positions and velocities in
1/4096 block (per tick), factors in Q16, `TICK_HZ = 30`).

Source quality legend used below:
- **[azalea]**: verified in this session in azalea, an open-source Rust reimplementation of the
  current Minecraft Java client physics whose comments name the Java methods it ports
  (`updateFluidHeightAndDoFluidPushing`, `FlowingFluid.getFlow`, `BlockBehavior.entityInside`).
  It is a port, not Mojang's code, but it must match vanilla to avoid anticheat kicks, so it is
  the best citable stand-in for decompiled 1.21.x source.
- **[wiki]**: minecraft.wiki, fetched in this session.
- **[memory, unverified]**: recalled from decompiled Mojang-mapped source (1.20 to 1.21 era); no
  page fetched in this session confirmed it. Treat as a lead to check in a decompiled jar
  (e.g. with a mojmap decompile of 1.21.x) before relying on it.

## Q1. Minecraft Java 1.21.x movement in fluids: the exact rules and numbers

### Takeaway
Water is not "0.02 gravity": in Minecraft Java the player in water gets 0.02 block/tick² of
*input acceleration* (`moveRelative(0.02)`), a per-tick drag of 0.8 on every axis (0.9
horizontally when sprinting), and gravity reduced to gravity/16 = 0.005 block/tick², applied after
the drag; jump held adds 0.04 per tick, sneak removes 0.04; the current adds 0.014 per tick (lava
0.0023333, or 0.007 in "fast lava" dimensions). Lava is 0.5 drag (0.8 vertically when shallow)
plus gravity/4. A horizontal collision while in fluid gives a 0.3 upward kick if the box lifted
0.6 would be free. All of these are per tick at 20 Hz.

### Cited Findings

**Per-tick order** (one game tick of a player):
- azalea's physics plugin chains, each tick: `update_in_water_state_and_do_fluid_pushing` (fluid
  height + current push), `update_old_position`, `update_swimming`, `ai_step` (jump/sneak in
  fluid), `travel` (input acceleration, move, drag, gravity), then `apply_effects_from_blocks`
  (bubble columns, via `BlockBehavior.entityInside`) "immediately after travel" — [azalea lib.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/lib.rs). In Java, fluid
  pushing lives in `Entity.baseTick` → `updateInWaterStateAndDoFluidPushing`, before
  `LivingEntity.aiStep` → `travel` [memory, unverified for exact call site; consistent with azalea's order].

**Water branch of `LivingEntity.travel`** (1.21.x splits it out; azalea calls it
`travel_in_fluid`, which suggests the recent Java refactor into `travelInFluid` [name unverified]):
- Horizontal drag ("water slowdown"): `0.8`, or `0.9` while sprinting:
  `let mut water_movement_speed = if *ctx.sprinting { 0.9 } else { 0.8 };` — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs)
- Input acceleration: `let mut speed = 0.02;` passed to `moveRelative` — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs)
- Depth Strider: in current versions it is the `water_movement_efficiency` attribute
  (`ctx.attributes.water_movement_efficiency.calculate()`), which interpolates the drag towards
  the land value and the acceleration towards the walking speed — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs).
  The wiki: Depth Strider "raises water movement efficiency by ⅓" per level, also reducing the
  push of flowing water when standing still — [wiki Water](https://minecraft.wiki/w/Water).
  Exact formula [memory, unverified]: `drag += (0.54600006 - drag) * eff; accel += (getSpeed() - accel) * eff`, `eff` halved when not on ground.
- Dolphin's Grace sets the horizontal drag to `0.96` (only commented out in azalea:
  `// waterMovementSpeed = 0.96F;`) — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs)
- After the move, vertical drag `new_velocity.y *= 0.8;` (horizontal × the drag above) — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs)
- Underwater ladder: on horizontal collision while on a climbable, `new_velocity.y = 0.2;` — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs)
- Gravity in water = `getFluidFallingAdjustedMovement`: unless sprinting (or no gravity),
  `vy = vy - gravity / 16.0`, with a special case `-0.003` when falling and
  `|vy - 0.005| >= 0.003` — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs).
  With gravity 0.08 this is 0.005 block/tick². Note: **no gravity is applied while sprinting
  in water** (that is what lets sprint-swimming hold depth).
- Step-out-of-water boost: `if horizontal_collision && is_free(velocity.up(0.6).down(position.y).up(y_before_move))` then
  `velocity.y = 0.3;` i.e. Java `if (horizontalCollision && isFree(v.x, v.y + 0.6 - getY() + yBefore, v.z)) setDeltaMovement(v.x, 0.3, v.z)` — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs).
  This is what makes "swim into a 1-block ledge and pop out" work; the same rule exists in lava.

**Lava branch**:
- Input acceleration `move_relative(..., 0.02, ...)`; if `lava_fluid_height <= fluid_jump_threshold()` (0.4): horizontal × 0.5, vertical × 0.8 and the same gravity/16 adjustment; otherwise all axes × 0.5; then always `velocity.y -= gravity / 4.0` (0.02 block/tick²) — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs)
- `fluid_jump_threshold()` returns `0.4` — [azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs). In Java it is `getEyeHeight() < 0.4 ? 0.0 : 0.4` [memory, unverified].

**Jumping, sinking (`LivingEntity.aiStep`)**:
- Jump held in fluid: `jump_in_liquid` adds `physics.velocity.y += 0.04f32 as f64;` every tick; the
  choice between a liquid "swim up" and a normal ground jump compares the fluid height with
  `fluid_jump_threshold()`; a ground jump sets `no_jump_delay = 10` — [azalea lib.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/lib.rs).
  Rule [memory, consistent with azalea]: swim up if in water with fluid height > 0 and (not on
  ground or height > 0.4); a normal jump if on ground and height ≤ 0.4.
- Wiki: "In 1.13-pre7, jumping in flowing water at levels 1–3 became a normal jump instead of a swim-up" — [wiki Water](https://minecraft.wiki/w/Water). (Possible inconsistency: with the 0.4 threshold only heights ≤ 0.4, i.e. state levels 5–7, should give a normal jump; the wiki may count levels differently.)
- Sneak in water: `go_down_in_water` does `physics.velocity.y -= 0.04f32 as f64;` when trying to crouch and in water — [azalea lib.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/lib.rs)
- Wiki: "Jump doubles as swim-up… the crouch button sinks them faster. Non-swimmers sink slowly." — [wiki Water](https://minecraft.wiki/w/Water)

**Sprint-swimming (Player.travel / updateSwimming)**:
- Wiki: "Sprinting while fully submerged enters swim mode: 'When in swim mode, the player is horizontal and one block high.'" — [wiki Water](https://minecraft.wiki/w/Water). Official 1.13 notes: press sprint underwater to swim — [Minecraft feedback, 1.13 notes](https://feedback.minecraft.net/hc/en-us/articles/360007323492-Minecraft-Java-Edition-1-13-Update-Aquatic)
- [memory, unverified] Swimming pose dimensions `EntityDimensions.scalable(0.6, 0.6)` with eye
  height 0.4; it fits a 1-block gap ("one block high" in the wiki is about the gap, the hitbox is 0.6).
- [memory, unverified] `updateSwimming`: start when `isSprinting() && isUnderWater() && !isPassenger() && fluid at blockPosition is water`; keep while `isSprinting() && isInWater()`.
- [memory, unverified] `Player.travel` while swimming: `ly = lookAngle.y; k = ly < -0.2 ? 0.085 : 0.06; if (ly <= 0 || jumping || water one block above the feet) vy += (ly - vy) * k;` — the look pitch steers vertical speed.
  Azalea's travel/lib code fetched in this session did not include this part.

**Fluid height and current (`Entity.updateFluidHeightAndDoFluidPushing(TagKey<Fluid>, double motionScale)`)**:
- Water calls it with `0.014`; lava with `0.007` if the dimension has the fast-lava flag
  (azalea reads a `GameplayFastLava` dimension attribute, historically `DimensionType.ultraWarm`, i.e. the Nether) else `0.0023333333333333335` — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)
- It scans the cells overlapping the entity box deflated by 0.001, takes each matching fluid's
  surface height (1.0 if the cell above holds the same fluid), keeps the **maximum** of
  `cellY + height - box.minY` as the stored fluid height, sums the flow vectors (each scaled by
  that height while it is < 0.4), averages them, applies `MIN_PUSH = 0.003` /
  `MIN_PUSH * 1.5 = 0.0045` (when the entity is almost still, the push is lengthened to 0.0045),
  and stores the height in `water_fluid_height` / `lava_fluid_height` — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)
- [memory, unverified] Non-player entities get the averaged flow normalized; players do not.
- The method takes a fluid tag and a motion scale (modders call it for custom fluids) — [Forge forum 1.18.1](https://forums.minecraftforge.net/topic/109051-1181-entity-pushed-by-custom-fluid/); NeoForge discussed averaging the push over all fluid types instead of per type (proposal only) — [NeoForged fluid refactor notes](https://hackmd.io/@neoforged/BkyGkyJGA)
- Flow vector (`FlowingFluid.getFlow`): sum of height differences with the 4 horizontal neighbours, `0.8888889` used when the neighbour's fluid sits one block lower, and a `-6` vertical component for falling fluid next to a solid face; azalea's `is_face_sturdy` is a stub ("TODO for waterlogged shape checks") — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)
- Fluid height table by state level: 0 = 0.889, 1 = 0.778, 2 = 0.667, 3 = 0.556, 4 = 0.444, 5 = 0.333, 6 = 0.222, 7 = 0.111; a fluid block with fluid above is 1.0 tall — [wiki Water](https://minecraft.wiki/w/Water). That is `amount / 9` with `amount = 8 - level` (source amount 8 → 8/9).
- Currents push "about 1.39 m/s, or 25 blocks every 18 seconds"; creative fliers are not pushed — [wiki Water](https://minecraft.wiki/w/Water)
- Water spreads 1 block per 5 ticks (4 blocks/s), 7 blocks on flat ground — [wiki Water](https://minecraft.wiki/w/Water)

**Contact side effects**:
- Touching water resets fall distance, sets `was_touching_water`, clears fire — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html). Wiki: "Water of any depth prevents any entity, including the player, from sustaining falling damage" — [wiki Water](https://minecraft.wiki/w/Water) (the wiki's own history is inconsistent about 1.4.3 vs 1.6.3).
- [memory, unverified] Lava halves fall distance each tick (`fallDistance *= 0.5` in `baseTick`).

**Eye in fluid (fog, drowning, mining)**:
- [memory, unverified] `Entity.updateFluidOnEyes`: sample the cell at `eyeY - 0.11111111`; the eye is "in" the fluid if `cellY + fluidHeight > eyeY - 0.11111111`. Azalea's fluids.rs fetched here has no eye check.
- Underwater fog starts very dense and relaxes to a static distance over 30 s; colour per biome, default `#050533` — [wiki Water](https://minecraft.wiki/w/Water)
- Head submerged: mining 5× slower on ground, 25× off ground — [wiki Water](https://minecraft.wiki/w/Water)

**Air supply / drowning**:
- Breath lasts 15 s (300 ticks), then 2 HP of drowning damage per second until surfacing or entering a bubble column; Respiration adds 15 s per level — [wiki Water](https://minecraft.wiki/w/Water)
- 300 ticks max (10 bubbles × 30 ticks) — [Forge forum, oxygen](https://forums.minecraftforge.net/topic/125158-how-to-cancel-the-oxygen-consumption-event)
- Regain rate: MC-125647 reports that air was not clamped at 300 when breathing in and could reach **303** (an 11th bubble), fixed since — [MC-125647](https://bugs-legacy.mojang.com/browse/MC-125647) (seen as a search snippet; the page fetch failed). 303 = 299 + 4 supports a **+4 per tick** refill. Contradicted by a forum post claiming +1 per tick — [Forge forum](https://forums.minecraftforge.net/topic/125158-how-to-cancel-the-oxygen-consumption-event). [memory] `increaseAirSupply` returns `min(air + 4, max)`; drowning triggers when air reaches -20 (then air reset to 0, 2 damage) — consistent with "2 HP per second". MC-265807 quotes 1.20.2 `WaterAnimal` code with the -20 check — [MC-265807](https://bugs-legacy.mojang.com/browse/MC-265807)
- Inside a bubble column air refills "at the same speed that they would when they leave the water entirely" — [wiki Bubble Column](https://minecraft.wiki/w/Bubble_Column)

**Bubble columns (`BubbleColumnBlock.entityInside` → `Entity.onInsideBubbleColumn` / `onAboveBubbleCol`)**:
- Drag down: `max(-0.9, vy - 0.03)` when the block above is empty (surface), `max(-0.3, vy - 0.03)` when not (inside). Push up: `min(1.8, vy + 0.1)` at the surface, `min(0.7, vy + 0.06)` inside; inside also resets fall distance — [azalea lib.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/lib.rs)
- Upward ≈ 11 blocks/s, downward 4.9 blocks/s; surface bounces ~1 block; spreads only through source water; forms 20 ticks after placement; 1.21.5 (25w02a) "slightly changed" entity acceleration (no numbers) — [wiki Bubble Column](https://minecraft.wiki/w/Bubble_Column)

**Boats** (brief): a boat above a downward column shakes and sinks — [wiki Bubble Column](https://minecraft.wiki/w/Bubble_Column). No boat physics numbers were researched.

### Inferences
- **Derived steady states at 20 Hz** (from the formulas above; displacement per tick = `a / (1 − d)` when the acceleration is added before the move and the drag after):
  - swim/walk in water: 0.02/0.2 = 0.10 block/tick = **2.0 block/s** (× 0.98 input scaling in `LocalPlayer` [memory] ≈ 1.96);
  - sprint in water (drag 0.9): 0.02/0.1 = 0.20 block/tick = **4.0 block/s** before the look-pitch steering;
  - sinking: stored `vy` settles at −0.005/0.2 = −0.025 block/tick = **0.5 block/s**;
  - current: 0.014/0.2 = 0.07 block/tick = **1.4 block/s** — this matches the wiki's measured 1.39 m/s, which independently confirms the order "push, move, then ×0.8".
  - swim up (jump held): `v = 0.8(v + 0.04) − 0.005` → displacement ≈ 0.175 block/tick ≈ 3.5 block/s (computed, not measured; treat as an estimate).
- Lava deep: horizontal displacement 0.02/0.5 = 0.04 block/tick = 0.8 block/s; sinking ≈ 0.02/0.5 = 0.04 block/tick.
- The water feel is "heavy drag, weak gravity": the time constant of the 0.8 drag is ~4.5 ticks (0.22 s), so water response is snappy, unlike air (0.91).

### Gaps
- Exact 1.21.x Java bodies of `Player.travel` (swimming look steering), `updateSwimming`, `updateFluidOnEyes`, `getFluidJumpThreshold`, `increaseAirSupply` were not fetched; listed values are from memory and must be checked against a decompiled 1.21.x jar.
- The 1.21.5 bubble-column change ("slightly changed") has no published numbers.
- Sprint-swim pose hitbox 0.6 × 0.6 is from memory; the wiki only says "one block high".
- Boat physics not researched.

## Q2. Fluid contact with partial cells (waterlogged stairs and slabs) and per-cell sampling

### Takeaway
Minecraft samples fluid **per cell from the fluid state alone**: the solid shape of a waterlogged
block is ignored for swimming; only the fluid height (`amount/9`, or 1.0 with the same fluid above)
and the cell's y matter, and the entity takes the maximum surface height over all cells its box
overlaps. Block shapes only matter for collision and for where water may flow.

### Cited Findings
- The pushing scan reads each overlapped cell's fluid state and height (1.0 when the cell above has the same fluid) and keeps the maximum surface above the box bottom — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)
- Flow between cells depends on face sturdiness (`is_face_sturdy`), which azalea marks as a TODO "for waterlogged shape checks" — i.e. shapes affect flow, not contact — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)
- Waterlogging (water inside stairs, slabs, chests…) was added in 18w10c; water on waterloggable blocks can create infinite sources since 18w16a; sponges do not absorb water from waterlogged blocks — [wiki Water](https://minecraft.wiki/w/Water)
- Bubble columns do not pass through waterlogged blocks or flowing water — [wiki Bubble Column](https://minecraft.wiki/w/Bubble_Column)
- [memory, unverified] A waterlogged block's `getFluidState()` returns the still water source (`Fluids.WATER.getSource(false)`), so it is a full-height (8/9) water cell for swimming whatever the slab or stair shape.

### Inferences
- For Mossholm: keep fluid as its own per-cell layer (fluid id + level 0..7, falling bit), separate from the solid parts (the two-part cell layer already exists in `VoxelWorld`). The swimming test then only needs, per overlapped cell, `fluid_top = cell_y*4096 + HEIGHT[level]` (or 4096 when the same fluid is above), compared with the box's min y. No shape intersection, cheap, and identical on both sides.
- Heights in 1/4096 block: `amount * 4096 / 9` is not an integer (455.1). Use a const table shared by sim and mesher: amount 8..1 → 3641, 3186, 2731, 2276, 1820, 1365, 910, 455 (rounded), or pick an 8-step scale (multiples of 512) and accept a different look; the mesher's visual surface and the sim's table must be the same constants, or players will "swim" above the drawn surface.
- A waterlogged-slab-like mixed cell (solid half + fluid) counts as a full source cell for swimming, as in Minecraft; collision still comes from the solid part. This is the behaviour players expect from Minecraft and avoids clipping fluid volumes against shapes.
- The per-fluid parameters (drag, accel, gravity factor, push, breathable, fall-damage reset, fog colour, damage) should be pack data on the fluid definition (ADR 0009–0013 "content as data"), with the engine naming mechanisms (`fluid`, `drag`, `buoyancy`) not "water"/"lava" (INV engine-names).

### Gaps
- No source fetched for how Minecraft samples the eye cell inside a waterlogged block (expected: the same fluid-state height rule).

## Q3. Other games: Luanti, Vintage Story, Terraria; what players like and dislike

### Takeaway
Luanti treats liquids as "climbable-like" viscous nodes driven by a few multipliers (fluidity,
smoothing, sink) and a per-node resistance; Vintage Story uses one drag factor per medium, gravity
divided by 3 in water, a swim threshold by submersion and 30 Hz physics (the same tick rate as
Mossholm). Player complaints about Minecraft focus on surface swimming and the 1.13 sprint-swim
mode; Vintage Story players find swimming "weighty".

### Cited Findings
- Luanti: `liquid_move_physics` is an optional boolean node field; when nil it is true for liquid nodes and false otherwise; when liquid movement physics apply, movement speed is affected by the `movement_liquid_*` settings — [Luanti LSP API stubs (search snippet)](https://notabug.org/rr/luanti_lsp_api/src/master/api/definitions/node.lua)
- Luanti liquid levels: `paramtype2 = "flowingliquid"`, "Bits 0-2: Liquid level (0-7). The higher, the more liquid is in this node"; bit 3 = flowing downwards; groups `disable_jump` and `disable_descend` ("cannot actively descend in node using Sneak or Aux1 key (for liquids and climbable nodes only)") — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Luanti: movement speed in a liquid is determined by its viscosity — [docs.luanti.org Liquid](https://docs.luanti.org/for-players/liquid/); physics overrides are per-player multipliers set with `set_physics_override` — [Luanti player physics](https://docs.luanti.org/for-creators/player-physics/), [Modding book](https://rubenwardy.com/minetest_modding_book/en/players/player_physics.html)
- [memory, unverified] Luanti fields: node `move_resistance` (0–7, generalizing `liquid_viscosity`, also usable on non-liquids), physics-override `liquid_fluidity`, `liquid_fluidity_smooth`, `liquid_sink`, `acceleration_fluid` (multipliers of the settings `movement_liquid_fluidity` 1, `movement_liquid_fluidity_smooth` 0.5, `movement_liquid_sink` 10). In liquids, holding jump climbs at a set speed like a ladder rather than impulses.
- Vintage Story `controlledphysics`: `PModuleInLiquid` "Applies the flowing water vector onto the entity" and applies the control force only "when the entity is swimming"; `waterDragFactor` (default 1, "Big values cause it to slow down faster"); "The gravity is divided by 3 if the entity is in water"; `PModuleOnGround` reduces control when "the entity feet are in liquid (but not swimming)"; "The physics system runs at 30 ticks per second"; `stepHeight` default 0.6 — [VS wiki controlledphysics](https://wiki.vintagestory.at/Modding:Entity_Behavior_controlledphysics)
- Vintage Story (secondhand): swimming when ~2/3 submerged (`SwimmingOffsetY`), water drag 0.92 and air drag 0.983 applied per tick as a power of a time-scaled factor — [DeepWiki vsapi physics](https://deepwiki.com/anegostudios/vsapi/6.3-physics-and-collision-detection) (third-party summary, unverified)
- Vintage Story players: swimming feels "weighty", with periodic bursts rather than constant speed; currents are hard to swim against — [VS forum "swimming feels weird"](https://www.vintagestory.at/forums/topic/22264-swimming-feels-weird/); getting out of water onto blocks is a recurring complaint — [VS forum "blocking the exit from the water"](https://www.vintagestory.at/forums/topic/4425-blocking-the-exit-from-the-water/)
- Minecraft: a feedback post says the 1.13 swimming changes added underwater manoeuvrability but "did little for swimming on the surface" — [Minecraft feedback comment](https://feedback.minecraft.net/hc/en-us/community/posts/360043228251/comments/24835404915341); players asked for a toggle for the new swimming — [feedback: toggle new swimming](https://feedback.minecraft.net/hc/en-us/community/posts/360062359811-Add-a-way-to-toggle-new-swimming-mechanics); 1.13 pre-release bugs left players stuck in swim mode or unable to sprint-swim on the surface — [MC-133969](https://bugs.mojang.com/browse/MC-133969), [MC-134808](https://bugs-legacy.mojang.com/browse/MC-134808)
- Bubble-column "water elevators" move ~11 blocks/s up and 4.9 down and launch players out of the water at speed — [wiki Bubble Column](https://minecraft.wiki/w/Bubble_Column)

### Inferences
- The Minecraft step-out boost (Q1) directly addresses the "cannot get out of the water" complaint seen in Vintage Story; keep it.
- Surface swimming deserves explicit design: in Minecraft a floating player bobs (jump held, 0.04/tick against gravity/16) and cannot sprint-swim on the surface; this is the most criticised part.
- Luanti's few-multiplier model maps well onto pack data (a fluid definition with a resistance level) but gives less control over feel than Minecraft's explicit per-tick numbers; a hybrid (pack gives per-second drag, accel, sink speed, swim-up speed) is mod-friendly and exact.

### Gaps
- Terraria water physics: no source found in this session; no numbers given.
- Luanti's exact liquid movement code (clientenvironment / localplayer) and the version adding `move_resistance` and `liquid_move_physics` were not fetched.
- Vintage Story's actual source for the swim control force was not found.

## Q4. Prediction issues: fluid levels changing under a moving player

### Takeaway
The controller's fluid contact reads world data, and lightyear's rollback replays inputs over
predicted *components*, not over the world: if the client receives a fluid change at a different
tick than the server applied it, the replayed movement differs and a correction follows. The
fix is to make fluid state replicated world data with the same tick semantics as block edits,
keep fluid forces small and smooth, and never let the client or server compute fluid flow on
their own for movement.

### Cited Findings
- Water spreads only 1 block per 5 ticks at 20 Hz (4 blocks/s) — [wiki Water](https://minecraft.wiki/w/Water): fluid changes near a player are infrequent and local.
- The current push is small (0.014 block/tick², steady 1.4 block/s) — [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html), [wiki Water](https://minecraft.wiki/w/Water)
- Project facts: `game_sim` reads the world through `VoxelWorld`; an unloaded cell is "unknown" and freezes a move; the client predicts with the registry from the server's snapshot, proven by `tests/snapshot_determinism.rs` — `crates/game_sim/AGENTS.md` (local).
- [memory, unverified] Minecraft Java's player movement is client-simulated: the client sends positions and the server only checks plausibility ("moved too quickly" / "moved wrongly"), so a fluid desync rarely rubber-bands in vanilla; Bedrock moved to server-authoritative movement later. No page fetched here confirms either.

### Inferences
- Mossholm is server-authoritative with input replay, so the Minecraft approach (trust the client) is not available; desync must be avoided by construction:
  1. **Same data on both sides**: fluid id and level per cell are replicated chunk data, applied by the client through the same `set_cell`-like path as block edits. The simulation never runs fluid *flow* to decide contact; it only reads levels. Flow simulation (spreading) stays server-side (INV-30: event-driven, budgeted queue), and its results are streamed.
  2. **Tick stamping**: a fluid change sent with the server tick it took effect lets the client apply it at the right tick during replay (or at least know it lagged). Cheaper alternative: accept the mismatch and rely on smoothing, since forces are small.
  3. **Bounded error**: a fluid cell appearing or vanishing one tick late changes velocity by at most the difference between in-water and in-air physics for that tick (≈ the 0.02–0.04 accelerations and a drag change), i.e. centimetres over a round trip; lightyear correction smoothing should hide it. The bad cases are binary state changes: entering/leaving swim pose (hitbox height 1.8 ↔ 0.6), step-out boost (0.3 kick), bubble column launch. Those must derive only from shared data and the input bits, and be tested in the determinism suite.
  4. **Hysteresis** on swim-pose entry/exit (Minecraft already uses different start and keep conditions, see `updateSwimming`) reduces flapping when a level oscillates at the threshold.
  5. **Unknown fluid** (chunk not yet received) must behave like the unknown solid rule (freeze), never "no water", or the client falls through water it has not received.
- Air supply, drowning damage, fire extinguishing and fall-damage reset are server-decided consequences (damage is not predicted per `game_sim` rules); only the movement-affecting parts (in-fluid flag, fluid height, eye-in-fluid for visuals) belong in the predicted step.

### Gaps
- No lightyear 0.31 documentation was fetched on rolling back non-component world state; the statement that rollback covers predicted components only is from the project's architecture and general knowledge.
- No source found on how other server-authoritative voxel games (e.g. Hytale) reconcile flowing fluids.

## Q5. Turning 20 Hz floating-point constants into 30 Hz fixed point without `powf`

### Takeaway
Use the same rules the project already uses (`player.rs`: per-tick factor `d → d^(2/3)`,
accelerations re-derived so the terminal speed is kept), compute them offline or with integer
roots, and store per-tick constants in 1/4096 block and Q16. Water's small gravity (0.005 at
20 Hz → 9.4 units/tick² at 30 Hz) is near the quantization floor of the current velocity unit.

### Cited Findings
- Project convention: "a per-tick factor `d` becomes `d^(20/30)`, an acceleration in blocks/tick² is multiplied by `(20/30)²`", constants are per tick at `TICK_HZ = 30`, factors in Q16, velocities in 1/4096 block per tick; ground accelerations are derived as `top × (1 − momentum)`; `VELOCITY_EPSILON = 8` is Minecraft's 0.003 × 20/30 × 4096 — `crates/game_sim/src/physics/player.rs` (local).
- Water drag 0.8/0.9, accel 0.02, gravity/16, push 0.014, swim-up 0.04, lava 0.5 — see Q1 ([azalea travel.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/travel.rs), [azalea lib.rs](https://github.com/azalea-rs/azalea/blob/main/azalea-physics/src/lib.rs), [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)).
- Vintage Story applies drag "per tick as a power of a time-scaled factor" at 30 Hz — [DeepWiki vsapi](https://deepwiki.com/anegostudios/vsapi/6.3-physics-and-collision-detection) (secondhand).

### Inferences
- **Drag**: `d30 = d20^(2/3)` keeps the decay per second exact. Values (computed here):
  | 20 Hz | 30 Hz | Q16 |
  |---|---|---|
  | 0.8 (water, all axes) | 0.861774 | 56 477 |
  | 0.9 (sprint, horizontal) | 0.932170 | 61 091 |
  | 0.96 (Dolphin's Grace-like) | 0.973152 | 63 777 |
  | 0.5 (lava) | 0.629961 | 41 285 |
  | 0.546 (land-like, Depth Strider target) | 0.668047 | 43 781 (the project's `GROUND_MOMENTUM` is 43 780) |
- **Accelerations under drag**: to keep the terminal speed in block/s, `a30 = a20 × (20/30) × (1 − d30)/(1 − d20)`. For water (d = 0.8) the factor is `(2/3) × 0.69113 = 0.46075` (the `(2/3)² = 0.444` rule is 3.7 % lower; it keeps a drag-free trajectory, not a drag-limited speed). Results in 1/4096 block/tick²:
  - swim accel 0.02 → 0.0092151 → **38** (terminal 38/0.138226 = 274.9 units/tick = 2.01 block/s vs Minecraft 2.0);
  - swim-up 0.04 → 0.018430 → **75**; sneak-down the same;
  - current push 0.014 → 0.0064505 → **26** (terminal 26/0.138226 ≈ 188 units/tick = 1.38 block/s vs wiki 1.39);
  - water gravity 0.005 → 0.0023038 → **9.44 ≈ 9** (sink 9/0.138226 ≈ 65 units/tick = 0.477 block/s vs 0.5: −4.6 %);
  - lava accel 0.02 (d = 0.5): `(2/3)(0.740078/0.5)×0.02` = 0.0098677 → **40**; lava extra gravity 0.02 → also 40;
  - velocity thresholds/caps (0.003, 0.0045 min push, bubble caps 0.3/0.7/0.9/1.8) are speeds: multiply by 20/30 then 4096 (0.003 → 8, 0.0045 → 12, 0.7 → 1911).
  - The exact steady state also depends on the project's order (accel before or after the drag, move with the damped or undamped velocity); match `a/(1−d)` or `d·a/(1−d)` to Minecraft's per-second terminal speed for the order actually used, and pin each with a test asserting the terminal speed within a tolerance.
- **Quantization**: with velocity in 1/4096 block/tick, water gravity (9.4) and the minimum push (≈ 8) are small integers, so rounding is 4–6 %. Options: keep a sub-unit velocity accumulator (velocity in 1/65 536 block/tick, i.e. 16× finer, `i32` still holds ±32 768 blocks/tick), or accept and tune by feel. The damp must use the absolute value (`>> 16` on negatives sticks at −1, already a project rule).
- **No `powf` at runtime**: (a) bake constants offline (as `player.rs` does) with a unit test in a non-sim crate or `#[cfg(test)]` that recomputes them in `f64` and asserts the rounding; or (b) if packs supply fluid drag, convert at load time with integer arithmetic: `d30_q16 = icbrt(d20_q16² × 2^16)` (exact identity `(q/2^16)^(2/3)·2^16 = ∛(q²·2^16)`, fits `u64`), using a deterministic integer cube root (binary search or Newton on `u64`). For an arbitrary tick rate, have packs give the **per-second** retention `r` and compute the per-tick `r^(1/TICK_HZ)` by integer binary search on `x^TICK_HZ` (Q32 repeated squaring): deterministic, no libm, done once at content load.
- **Discrete effects** (step-out boost 0.3, bubble kicks): convert by intent, not by formula. The 0.3 kick must lift the box over a 0.6-block check under Mossholm's own gravity (126 units/tick², not Minecraft's): `v = √(2·g·h)` with h ≈ 0.7 block gives ≈ 850 units/tick (0.3 × 2/3 × 4096 = 819 by plain conversion; close). Verify with a test "from water, swimming into a 1-block ledge lands on it".
- **Tick counts**: 300 ticks of air at 20 Hz = 15 s = **450 ticks at 30 Hz**; regain +4/tick at 20 Hz (80/s, full in 3.75 s) → +4/tick on a 450 scale keeps 3.75 s exactly; drowning at −20 ticks (1 s) → −30. These are tunables: put them in the fluid/pack or server config (INV-22), not as engine `const`s.
- **Swim pose**: 0.6 block = 2458 units (same as `2 × PLAYER_HALF_WIDTH`), eye 0.4 block = 1638 units [memory values].

### Gaps
- No external source was consulted for the fixed-point methods; they are derivations, to be confirmed by tests.

## Q6. Creatures and items in water (later, brief)

### Takeaway
Minecraft applies the same pushing method to all entities (normalized push for non-players) and the
same gravity/16 rule to living entities; item buoyancy was not researched.

### Cited Findings
- The fluid push is a generic `Entity` method parameterized by fluid tag and scale, used for every entity — [Forge forum](https://forums.minecraftforge.net/topic/109051-1181-entity-pushed-by-custom-fluid/), [azalea fluids.rs](https://azalea.rs/src/azalea_physics/fluids.rs.html)
- Soul-sand bubble columns move mobs and items vertically — [wiki Water](https://minecraft.wiki/w/Water); Vintage Story exempts fish from gravity in water by habitat — [VS wiki controlledphysics](https://wiki.vintagestory.at/Modding:Entity_Behavior_controlledphysics)

### Inferences
- A single pure `fluid_contact(world, registry, aabb) -> FluidContact { height, eye_in, flow, fluid }` function in `game_sim` can serve players now and creatures/items later; the per-entity response (buoyancy, normalization) is a parameter, not a separate sampler.

### Gaps
- Item entity buoyancy numbers (Minecraft `ItemEntity.setUnderwaterMovement`) not researched.
