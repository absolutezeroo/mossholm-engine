# Deterministic kinematic character controller for a 32^3-chunked voxel world (Rust / Bevy 0.20, late 2026)

Scope: player movement (walk, run, jump, gravity, AABB vs block collision, step-up, ground detection) inside `game_sim` (FixedUpdate, deterministic), shared by the authoritative server and lightyear 0.31 client prediction/rollback. Camera and block raycasting/editing are out of scope.

Research budget note: about 20 tool calls. Primary sources were fetched where possible (mcpk.wiki, minecraft.wiki, Luanti `collision.cpp`, Veloren `phys/mod.rs`, bevy-tnua README, Box2D blog, Gaffer on Games, Rust users forum). Some Minecraft step-up and sneak internals and all Vintage Story/Roblox internals could not be fetched. Those points are marked **[unverified, from memory]** or listed under Gaps.

---

## 1. How existing voxel games resolve AABB vs voxel grid (Minecraft, Veloren, Luanti, Vintage Story, Roblox)

### Takeaway
Voxel games at Minecraft and Luanti scale do not use a general physics engine for players. They clip the player AABB against the boxes of the blocks inside the swept region, one axis at a time, Y first. Step-up is a retry of the same clip with the box raised. This design is simple, cheap, has no tunneling (the whole swept range is tested) and is easy to make deterministic. Veloren is the outlier: it uses a vertical cylinder and its own resolver.

### Cited Findings
**Minecraft (Java)**
- Physics runs at 20 ticks per second. Collision is sequential, not ray-traced: "the game simply moves the player sequentially along each axis." The player is one AABB of 0.6 x 1.8 x 0.6 with its reference point at the bottom center. — [mcpk.wiki Collisions](https://www.mcpk.wiki/wiki/Collisions)
- Axis order before 1.14: Y, then X, then Z. From 1.14 on, Y comes first, then the horizontal axis with the larger |speed| (if |Z| > |X| the order is Y-X-Z, otherwise Y-Z-X). — [mcpk.wiki Collisions](https://www.mcpk.wiki/wiki/Collisions)
- A downward vertical collision means the player is on the ground. A floor or ceiling hit resets vertical speed to 0. — [mcpk.wiki Collisions](https://www.mcpk.wiki/wiki/Collisions); [mcpk.wiki Vertical Movement Formulas](https://www.mcpk.wiki/wiki/Vertical_Movement_Formulas)
- `moveEntity` algorithm (Beta 1.7.3, still the core idea): (1) extend the AABB by the proposed delta (positive delta grows the max side, negative grows the min side); (2) collect the block boxes intersecting that extended box; (3) for each box, clamp the delta with `calculateYOffset`, then X, then Z. Boxes that don't overlap on the other two axes don't clamp. A downward move is clamped to the gap above the box. — [TrueCraft wiki, Entity Movement And Physics](https://github.com/ddevault/TrueCraft/wiki/Entity-Movement-And-Physics)
- Per-tick order for living entities: input, then acceleration (`applyHeading`), then move/collide, then drag and gravity after the move. — [TrueCraft wiki](https://github.com/ddevault/TrueCraft/wiki/Entity-Movement-And-Physics). The Minecraft wiki gives the player order as "Position, Acceleration, Drag". — [minecraft.wiki Entity](https://minecraft.wiki/w/Entity)
- Step-up: if the player is on the ground and hits a wall less than 0.6 m tall, it steps over it. The game tries a stepped movement and keeps the candidate with the longest horizontal distance. Step-up also triggers at the start and end of vertical motion, which enables the "blip" and "jump-cancel" exploits. — [mcpk.wiki Stepping](https://www.mcpk.wiki/wiki/Stepping)
- Historical step-up bugs: before 1.8, players could not step onto blocks with a ceiling above them (MC-3337). Before 1.8.1, step-assist lowered the box by the full 0.6 without checking the floor, so players could clip below floor level. — [mcpk.wiki Stepping](https://www.mcpk.wiki/wiki/Stepping)
- Sneaking ("don't fall off edges") lives in `Player#maybeBackOffFromEdge` and `Player#isAboveGround`, which use `maxUpStep()`, so the edge check scales with step height. — [MC-268917](https://bugs.mojang.com/browse/MC-268917). A float rounding bug lets players fall off while sneaking when facing within 0.1 degree of an axis. — [MC-279357](https://bugs.mojang.com/browse/MC-279357)
- **[unverified, from memory of decompiled 1.20 code]** `Entity.collide(movement)`: first `collideBoundingBox(movement)`. If step height > 0, the entity is on the ground (or moved down and hit vertically), and a horizontal collision happened, it tries (a) `(dx, stepHeight, dz)` and (b) `(0, stepHeight, 0)` followed by `(dx, 0, dz)` from the raised box. It keeps the candidate with the larger horizontal distance, then collides back down by the unused height. The result is used only if it moves farther horizontally than the unstepped move. `maybeBackOffFromEdge` shrinks dx and dz in steps of 0.05 until a box moved down by the step height still overlaps a block.

**Luanti (ex-Minetest), `collisionMoveSimple`**
- Gathers the walkable node boxes in the bounding box of the start and end positions, expanded by the object box, with a Y bias of `0.01*BS` ("bias rounding, player often at +/-n.5"). — [Luanti collision.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/collision.cpp)
- Swept test: `axisAlignedCollision` computes the time of impact per axis (`distance / |speed|`), checking Y, then X, then Z. The loop picks the nearest collision, advances to it, snaps the position exactly onto the box face ("removes floating-point drift"), zeroes that axis of speed (or bounces), and repeats with the remaining dtime. It stops after at most 100 iterations, or when the remaining dtime < `BS*1e-10`. — [Luanti collision.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/collision.cpp)
- Anti-blowup: dtime is clamped to `DTIME_LIMIT`, and speed is clamped to ±5000 and truncated. An inner overlap margin `max(-0.5*height, -2.0)` lets objects recover from small penetrations. — same source
- **Unloaded / `CONTENT_IGNORE` nodes are added as solid boxes** (`is_unloaded = true`). If no position in the area is valid (world not loaded), speed is zeroed. — same source
- Step-up is only considered for X/Z collisions: the box bottom must be below the obstacle top, `MinEdge.Y + stepheight > cbox.MaxEdge.Y`, and there must be no ceiling (look-ahead of 0.1 of the remaining time). Modes: LEGACY, FLOATY (`speed.Y <= 0`) and RIGID (`speed.Y == 0`). — same source
- Ground detection: touching ground when `|sbox.MaxEdge.Y - mbox.MinEdge.Y| < 0.05`. — same source

**Veloren (`common/systems/src/phys/mod.rs`)**
- Characters (`CapsulePrism`) collide with terrain as a **vertical cylinder**: `radius = bounding_radius().min(0.45) * scale`, `z_max = clamp(z_max, 1.2, 1.95) * scale`. The voxel resolver is `box_voxel_collision` in a separate `collision` module (not fetched). — [Veloren phys/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/systems/src/phys/mod.rs)
- `block_snap` (auto step-up) is on for everything except `Object` and `Ship`. Climbing is a separate character state. — same source
- **Unloaded chunks: the entity is frozen.** If the entity is not `in_loaded_chunk`, the velocity update is skipped and `pos_delta = 0`. — same source
- dt is clamped to `min(0.1)` ("an effective 10 TPS"). Entity-vs-entity pushback is sub-stepped with `MIN_COLLISION_DIST = 0.3` (increments = relative displacement / 0.3). — same source

**Vintage Story, Roblox**: no primary source fetched (see Gaps).

### Inferences
- The proven pattern for our case is Minecraft's: gather block boxes in the swept AABB, clip Y, then the dominant horizontal axis, then the other. Step-up is a second attempt with the box raised by `step_height`. Each axis clip covers the full swept range, so tunneling cannot happen at any speed, as long as the gather region covers start to end. No sub-stepping is needed for players. A cap on terminal velocity (78.4 m/s in Minecraft, about 1.3 blocks per tick at 60 Hz) bounds the number of blocks gathered.
- Luanti's swept time-of-impact loop is more general (moving objects, bounce) but needs an iteration cap and epsilons. For full and partial axis-aligned blocks, MC-style per-axis clipping is simpler and exact.
- Snapping exactly onto the face (Luanti) or clamping the delta (MC) avoids accumulating penetration. With integer/fixed-point positions (section 3) this becomes exact.
- For unloaded chunks there are two precedents: Luanti treats them as solid, Veloren freezes the entity. Both keep the player from falling through at chunk borders.

### Gaps
- Veloren's `box_voxel_collision` internals (penetration direction, step height constant) were not fetched: the module lives in another file.
- Vintage Story (closed source, decompilable C#) and Roblox (proprietary; its 2024+ character controllers are physics-based) were not researched. I found no primary source.
- The exact current Minecraft step-up and back-off code is from memory, not from a fetched source.

---

## 2. Swept vs discrete resolution, AABB size, epsilons, failure modes

### Takeaway
Use clamp-the-delta per axis (a sweep, not discrete push-out after overlap) with a 0.6 x 1.8 box. Most classic bugs (wall sticking, ground jitter, falling through at chunk borders, edge falls) come from discrete push-out, float drift at large coordinates, treating unloaded chunks as air, or on-ground flicker.

### Cited Findings
- Standard player box: 0.6 wide x 1.8 tall (X = Z = 0.6), eye height 1.62. — [TrueCraft wiki](https://github.com/ddevault/TrueCraft/wiki/Entity-Movement-And-Physics); [mcpk.wiki Collisions](https://www.mcpk.wiki/wiki/Collisions)
- Veloren uses a cylinder with radius ≤ 0.45 and height clamped to 1.2–1.95. — [Veloren phys/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/systems/src/phys/mod.rs)
- Epsilons in a shipped engine (Luanti): 0.01*BS Y rounding bias, 0.05 ground tolerance, 1e-10*BS loop termination, 0.1 step look-ahead. — [Luanti collision.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/collision.cpp)
- MC vertical momentum below 0.003 (0.005 before 1.9) is zeroed each tick. — [mcpk.wiki Vertical Movement Formulas](https://www.mcpk.wiki/wiki/Vertical_Movement_Formulas); same cutoff horizontally — [mcpk.wiki Horizontal Movement Formulas](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- mcpk warns that its formulas are "not exact, due to how floats are computed"; only 4–6 decimals are reliable. — [mcpk.wiki Movement Formulas](https://www.mcpk.wiki/wiki/Movement_Formulas)
- The sneak edge float bug (falling off when facing within 0.1 degree of an axis) is a concrete example of float edge cases in edge back-off. — [MC-279357](https://bugs.mojang.com/browse/MC-279357)
- Gather region example: MC collects boxes in the extended AABB, plus 0.25 in every direction. — [TrueCraft wiki](https://github.com/ddevault/TrueCraft/wiki/Entity-Movement-And-Physics)

### Inferences
**Recommended algorithm (per tick, for one player):**
1. `delta = velocity * dt`.
2. Gather the solid block AABBs in `aabb.expand_towards(delta).inflate(small)`. Block lookups cross chunk borders through a world accessor (`BlockPos` to `ChunkPos` plus local index using `div_euclid`/`rem_euclid`, the negative-coordinate pitfall in `game_voxel`). Iterate in a fixed order (x, then y, then z loops), not a `HashMap`.
3. Clip `dy` against all boxes, move. Then clip the dominant horizontal axis and move, then the other one. Record `hit_x/hit_y/hit_z`. Zero the velocity component on any axis whose delta was clipped.
4. `on_ground = hit_y && original_dy < 0`.
5. Step-up if `(on_ground_before || on_ground) && (hit_x || hit_z) && step_height > 0`: redo from the original box with `(dx, step, dz)`, then clip down by `-step`. Keep it if its horizontal distance is larger. Also test the "raise first, then move horizontally" variant to avoid the MC-3337 ceiling bug, and always clip the downward re-settle against the floor to avoid the pre-1.8.1 under-floor bug.
6. Sneak back-off (optional): while sneaking and on the ground, reduce |dx| and |dz| in small steps until "box moved down by step_height" still hits something.

**Failure modes and their fixes:**
- *Sticking to walls*: comes from push-out along a contact normal, or from zeroing the whole velocity on a hit. Per-axis clipping zeroes only the blocked axis, so sliding along walls is automatic.
- *Ground jitter / on-ground flicker*: if gravity is not applied while grounded, `hit_y` doesn't fire every tick, so `on_ground` alternates. Always apply gravity (or a small constant downward probe) so the Y clip fires every tick. MC does this: velocity accumulates -0.08, gets clipped, and is reset to 0.
- *Falling through at chunk borders*: comes from querying only the player's current chunk, or treating a missing neighbor chunk as air. Always go through a world-level `get_block(BlockPos)`. Treat missing chunks as solid (Luanti) or freeze the entity (Veloren). Freezing is better for prediction: the client freezes until data arrives, and the server always has chunks loaded around players.
- *Large-coordinate precision*: f32 has a 24-bit significand, so the spacing between floats in [65,536, 131,072) is 2^-7 ≈ 7.8 mm, and about 6 cm around 1,000,000 (arithmetic from the IEEE 754 binary32 format, not from a fetched source). Comparisons like "standing exactly on y = 64.0" degrade far from the origin. This argues for fixed-point or f64 positions (section 3).
- *Standing on edges*: with AABBs the player stands as long as any overlap remains, even one unit. That matches Minecraft behavior and is fine for a cartoon game.
- *Epsilons*: with exact clamping against integer block faces in fixed point, no epsilon is needed. With f32, keep a tiny skin (about 1e-4 to 1e-3 blocks) or snap to the face (Luanti) so the next tick doesn't start inside the block.

### Gaps
- I found no sourced comparison measuring box vs cylinder colliders for voxel games. The choice of box is by convention (Minecraft, Luanti).

---

## 3. Determinism: f32 vs fixed-point, cross-platform, quantization

### Takeaway
Basic IEEE ops (+, -, *, /, sqrt) are bit-reproducible in Rust on x86_64 and aarch64, because Rust does not contract to FMA implicitly. Transcendentals (sin, cos, atan2, exp, powf) from the platform libm are not. With the same binary on the same platform, f32 is effectively deterministic. Across platforms (Windows x64 server vs ARM Mac client) it is deterministic only if you avoid platform libm and value-changing optimizations. For a voxel game, **fixed-point integer positions** (e.g. i32 or i64 in 1/1024 or 1/4096 block units) remove the whole class of problems: exact grid collision, exact rollback comparison, lossless snapshot quantization, unlimited world size with i64. They cost a little ergonomics at the Bevy `Transform` boundary.

### Cited Findings
- Rust users forum (Sept 2026): IEEE 754 basic operations (add, sub, mul, div, sqrt, fused multiply-add when explicit, comparisons, int conversions) are reproducible on compliant systems. Rust treats reproducible as the default and only behavior for these. The "algebraic" float methods are an explicit per-call-site opt-in that allows reassociation and contraction. Non-reproducibility is mostly a 32-bit x86 (x87) issue. Transcendentals (pow, log, trig) are not guaranteed reproducible. A consistent custom implementation built from basic ops is acceptable for games. One poster cites open LLVM miscompilation bugs involving compile-time float evaluation. — [users.rust-lang.org, "On getting floating points deterministic"](https://users.rust-lang.org/t/on-getting-floating-points-deterministic/142232)
- Rust's std delegates `sin`/`exp`/etc. to the platform libm, which can differ in the last bit across glibc, MSVC, macOS and wasm. Using the pure-Rust `libm` crate is suggested as the fix (an opinion, not a guarantee). The `libm` crate may select an assembly `fma` at runtime when the CPU supports it, so verify results. — [search summary of Rust forum and libm sources](https://users.rust-lang.org/t/floating-point-does-same-formula-with-same-inputs-give-same-result/100398); [libm fma.rs](https://docs.rs/crate/libm/latest/source/src/math/fma.rs)
- Box2D v3 reached cross-platform determinism (tested on x64 and ARM with MSVC, GCC, Clang) with plain floats by: never using fast-math, disabling FMA contraction (`-ffp-contract=off`), replacing `sinf/cosf/atan2f` with custom approximations that give the same result everywhere ("atan2f gives different answers on different platforms"), and using deterministic ordering for multithreaded work. `sqrtf` is deterministic. — [Box2D, Determinism (Aug 2024)](https://box2d.org/posts/2024/08/determinism/)
- Glenn Fiedler (2010): "It is incredibly naive to write arbitrary floating point code in C or C++ and expect it to give exactly the same result." Same binary, compiler and architecture works. Avoid FMA and wrap transcendentals. Cross-machine exactness takes deliberate effort. — [Gaffer on Games, Floating Point Determinism](https://gafferongames.com/post/floating_point_determinism/)
- avian3d has an `enhanced-determinism` feature that switches avian, parry and bevy_heavy math to `libm` for cross-platform determinism, at a small performance cost. Avian runs a cross-platform 2D determinism hash test in CI. Its README roadmap still lists "proper cross-platform determinism" as future work. — [lib.rs avian3d features](https://lib.rs/crates/avian3d/features); [avian README](https://raw.githubusercontent.com/avianphysics/avian/main/README.md)
- lightyear supports "deterministic replication" (inputs only) for lockstep or rollback, which requires a deterministic simulation. Its normal mode is state replication plus prediction with rollback ("Full" mode). — [lightyear book, Advanced systems](https://cbournhonesque.github.io/lightyear/book/tutorial/advanced_systems.html) (via search summary)
- Many rollback games use fixed-point math to avoid float drift entirely. — [Rollback netcode explained (supercraft blog)](https://crux.supercraft.host/blog/rollback-netcode-explained/) (secondary source)

### Inferences
- **Our model is state replication plus prediction, not lockstep.** The server is authoritative and sends confirmed state. The client re-simulates from it. Determinism therefore only needs to be good enough to avoid constant mispredictions, not bit-exact forever. Small float divergence becomes a small correction instead of a desync. This lowers the stakes compared with lockstep RTS games.
- Even so, positions that compare exactly between predicted and confirmed state (no spurious rollbacks) and that survive snapshot quantization losslessly are very valuable. If the server snapshot quantizes an f32 position (say to 1/256 block), the client's unquantized prediction never matches exactly. Every update then looks like a misprediction unless a tolerance is used. **[unverified]** lightyear lets you register a custom rollback-comparison function per predicted component. Check the 0.31 API (`add_should_rollback` or equivalent).
- Recommended for `game_sim`:
  - Position as fixed point, e.g. `struct SimPos { x: i64, y: i64, z: i64 }` in 1/4096 block units, or i32 for about ±524k blocks of range. Velocity as fixed point too (units per tick). Collision against integer block faces then has no epsilon and no large-coordinate degradation. Snapshot encoding equals simulation state, so quantization is lossless.
  - Or, if f32 is kept: no `sin/cos/atan2/powf/exp` from std in `game_sim`. Use lookup tables or the `libm` crate. Never use the `algebraic_*` or `mul_add` methods. Clippy's `suboptimal_flops` lint suggests `mul_add`, so keep it off in this crate. Test the hash of a simulated trajectory in CI on both x86_64 and aarch64, as Avian and Box2D do.
  - Rendering converts `SimPos` to `Transform` (f32, ideally relative to a floating origin) only on the client. `Transform` must not be the simulated state.
- Avoid `HashMap` iteration in block gathering (already a project invariant). Iterate integer ranges.

### Gaps
- I found no lightyear-specific written guidance on float vs fixed point. The lightyear book page was seen only through a search summary.
- I found no measured data on how often f32 player prediction actually diverges between x86_64 Windows and aarch64 macOS builds of the same Rust code.

---

## 4. Physics engine (avian3d / rapier + tnua) vs custom kinematic controller

### Takeaway
For an authoritative voxel MMO with many players and rollback, write a **custom kinematic controller in `game_sim`** (about 300–500 lines). Physics engines bring a world/broadphase to roll back, voxel-collider generation per chunk, floating-point solver iteration, and a dependency on Bevy-version lockstep. Their character controllers (tnua's floating dynamic body, avian's move-and-slide) target general geometry the voxel grid doesn't need. If you later need rigid-body props, avian 0.8 can coexist on the client for cosmetic physics.

### Cited Findings
- bevy-tnua **0.33** targets **Bevy 0.20** (integration layer 0.14). Integrations: **bevy-tnua-avian 0.13 → avian 0.8**, and **bevy-tnua-rapier 0.19 → bevy_rapier 0.37**. The integration layer version must match across crates. Tnua is a *floating* controller: the character "floats above" the ground. The README doesn't mention networking, rollback or determinism. — [bevy-tnua README](https://raw.githubusercontent.com/idanarye/bevy-tnua/main/README.md)
- The bevy_ahoy README calls Tnua a "floating dynamic controller", recommended "if you want more cartoony physics". — [bevy_ahoy readme](https://raw.githubusercontent.com/janhohenheim/bevy_ahoy/main/readme.md) (via search summary)
- bevy_ahoy: "A fun 3D Kinematic Character Controller for Bevy + Avian + BEI", built on Avian's move-and-slide. Stated non-goals: dynamic controller, every collider shape. Last compatibility rows seen: Bevy 0.18 → bevy_ahoy 0.1 → avian3d 0.6. The search snippet also says it does not integrate with fixed-update workflows **[ambiguous snippet, verify]**. No Bevy 0.20 row was found. — [bevy_ahoy readme](https://raw.githubusercontent.com/janhohenheim/bevy_ahoy/main/readme.md); [docs.rs bevy_ahoy](https://docs.rs/crate/bevy_ahoy/0.2.0)
- avian3d ships a `character_controller::move_and_slide` SystemParam ("collide and slide" / "step slide") with `move_and_slide`, `cast_move`, `project_velocity` and a configurable number of slide iterations. — [avian3d move_and_slide.rs (mirror)](https://idanarye.github.io/bevy-tnua/src/avian3d/character_controller/move_and_slide.rs.html)
- Other kinematic crates exist (`happy_feet` for avian3d, `bevy-ichun`). Their Bevy 0.20 status was not verified. — [lib.rs happy_feet](https://lib.rs/crates/happy_feet); [docs.rs bevy-ichun](https://docs.rs/crate/bevy-ichun/0.6.0)
- Third-party physics solvers can break determinism, e.g. iteration counts that depend on CPU speed. — [Gaffer on Games](https://gafferongames.com/post/floating_point_determinism/)
- Avian's cross-platform determinism is still on its roadmap. The `enhanced-determinism` feature exists. — [avian README](https://raw.githubusercontent.com/avianphysics/avian/main/README.md); [lib.rs avian3d features](https://lib.rs/crates/avian3d/features)
- Minecraft, Luanti and Veloren all use bespoke voxel collision rather than a general engine for characters. — sources in section 1

### Inferences
Pros of custom kinematic:
- Collision cost is O(blocks in the swept box), about 2x3x2 to 3x4x3 lookups per player per tick, straight from the chunk palette. No collider meshes, no broadphase, no physics world to keep in sync with block edits. Thousands of players on a server are cheap. A block edit is visible to collision on the next tick with no collider rebuild.
- Rollback state is just `(SimPos, Velocity, MoveState{on_ground, coyote, jump_buffer,...})` per entity. lightyear only needs to snapshot those components. A physics engine's rollback has to restore solver and contact caches, or accept divergence.
- Full control of determinism (fixed point, no libm) and of game feel (Quake/MC-style rules instead of forces).
- No Bevy-version lockstep on avian/tnua releases (the `bevy-upgrade` skill gets easier). tnua usually lags Bevy by weeks, though it already supports 0.20.

Cons:
- Entity-vs-entity pushing, moving platforms, and later boats or mounts must be hand-written.
- Slopes and non-box shapes (stairs, slabs) need per-block collision boxes. A small `Vec<Aabb>` per `BlockId` is enough.

Recommendation: custom controller in `game_sim`. Optionally use avian 0.8 on the client only, for cosmetic debris and ragdolls, never in predicted state. Skip tnua: a floating dynamic body needs the physics engine in the predicted and authoritative loop.

### Gaps
- No public benchmark of avian or rapier with thousands of character controllers on a voxel world was found.
- avian 0.8's exact Bevy 0.20 pairing is known only through the tnua README table, not avian's own changelog.
- I found no sourced status for parry's voxel collider shape (I recall a `Voxels` shape in parry around 0.21 in 2025, **unverified**).

---

## 5. Movement feel parameters and conversion to our tick rate; prediction-safe feel features

### Takeaway
Minecraft constants are per tick at 20 TPS. Convert them to per-second continuous quantities, then to per-tick values at our rate: forces scale with dt, and multiplicative drag becomes `d^(20/Hz)`. Better: design from target feel (jump height, apex time, top speed, time to top speed) and derive g, v0 and accel. Coyote time, jump buffering, variable jump height and Quake-style accel are all prediction-safe if their counters are simulated state driven only by tick inputs, never wall-clock timers.

### Cited Findings
- Player gravity -0.08 blocks/tick², vertical drag 0.98, horizontal air drag 0.91. Order: "Position, Acceleration, Drag". Terminal velocity 3.92 blocks/tick (78.4 m/s). — [minecraft.wiki Entity](https://minecraft.wiki/w/Entity)
- Vertical: `v_t = (v_{t-1} - 0.08) * 0.98`. Jump initial velocity 0.42 (+0.1 per Jump Boost level). Jump height ≈ 1.252 blocks (1.9+). A flat jump lasts 12 ticks (0.6 s). Terminal velocity -3.92 blocks/tick. — [mcpk.wiki Vertical Movement Formulas](https://www.mcpk.wiki/wiki/Vertical_Movement_Formulas)
- Horizontal: ground acceleration `0.1 * M * E * (0.6/S)^3`. Momentum `v_{t-1} * S * 0.91`, with slipperiness S = 0.6 default, 0.8 slime, 0.98 ice, 1.0 airborne. Movement multiplier 0.98 (walk) or 1.3*0.98 = 1.274 (sprint), sneak 0.3. Air acceleration `0.02 * M`. Sprint-jump boost +0.2 blocks/tick. — [mcpk.wiki Horizontal Movement Formulas](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas)
- Derived steady states (from the formula above): walk ≈ 0.216 blocks/tick ≈ 4.32 m/s, sprint ≈ 0.281 blocks/tick ≈ 5.61 m/s. — derived by fetch tool from [mcpk.wiki Horizontal Movement Formulas](https://www.mcpk.wiki/wiki/Horizontal_Movement_Formulas) (matches the commonly cited 4.317 m/s walking speed)
- Water/lava use 0.02 heading multiplier, gravity -0.02, drag 0.8 or 0.5. Jump in liquid adds 0.04. — [TrueCraft wiki](https://github.com/ddevault/TrueCraft/wiki/Entity-Movement-And-Physics)
- Veloren clamps dt to 0.1 s (10 TPS minimum). — [Veloren phys/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/systems/src/phys/mod.rs)

### Inferences (computed here; check numerically in a unit test)
**Converting MC per-tick constants (20 TPS) to tick rate H:**

| Quantity | MC (per tick @20) | Continuous | @30 Hz per tick | @60 Hz per tick |
|---|---|---|---|---|
| Gravity | 0.08 b/t² | ≈ 32 m/s² | 0.0356 b/t² | 0.00889 b/t² |
| Vertical drag | ×0.98 | k = -ln(0.98)·20 ≈ 0.404 /s | ×0.98662 | ×0.99329 |
| Ground momentum factor (0.6·0.91) | ×0.546 | k ≈ 12.1 /s | ×0.6680 | ×0.8173 |
| Air momentum factor | ×0.91 | k ≈ 1.886 /s | ×0.9391 | ×0.9691 |
| Jump v0 | 0.42 b/t | 8.4 m/s | 0.28 b/t | 0.14 b/t |
| Walk top speed | 0.216 b/t | 4.317 m/s | 0.1439 b/t | 0.0720 b/t |
| Sprint top speed | 0.281 b/t | 5.612 m/s | 0.1871 b/t | 0.0935 b/t |

Rule: multiplicative per-tick factor `d_H = d_20^(20/H)`. Acceleration per tick `a_H = a_20 · (20/H)²` for positions in blocks/tick², or keep everything in m/s and multiply by dt. Ground acceleration must be re-derived so that the top speed `a/(1-d)` stays at 4.317 m/s. Exact MC trajectories won't reproduce at another rate (the integration order differs), but the feel will be close.

**Design-from-feel (recommended for a cartoon MMO):** choose jump height h and time to apex t. Then `g = 2h/t²` and `v0 = 2h/t`. With MC-like h = 1.25 blocks and t = 0.30 s: g ≈ 27.8 m/s², v0 ≈ 8.33 m/s. A "floatier" cartoon jump (h = 1.3, t = 0.38 s): g ≈ 18 m/s², v0 ≈ 6.8 m/s. A slightly higher fall gravity (×1.5–2 when v.y < 0) gives snappy cartoon arcs. Pick a jump height above 1.0 (clears one block) and below 2.0.

**Accel/friction model:** Quake-style "accelerate toward wish velocity, capped along the wish direction" plus exponential ground friction gives responsive starts and stops. MC's "momentum × slipperiness + accel" is an exponential approach to top speed with time constant ≈ 1/12 s on ground. Both are fine. Use high ground accel and friction (top speed in about 0.1–0.15 s) and low air control (MC: 0.02 vs 0.1) for a readable cartoon feel.

**Tick rate:** prediction requires the client to run `game_sim` at the same fixed rate as the server. 30 Hz halves server CPU compared with 60 Hz. At 60 Hz the terminal velocity of 78 m/s is 1.3 blocks/tick (still fine for per-axis clipping). Rendering interpolates between sim ticks anyway.

**Prediction-safe feel features** (all are "state + per-tick input to new state", rolled back with the entity):
- Coyote time: `coyote_ticks: u8` reset when `on_ground`, decremented otherwise. A jump is allowed while it is > 0. Safe.
- Jump buffering: `jump_buffer_ticks: u8` set when the jump input appears, decremented each tick, consumed on landing. Safe. Derive "pressed" from `jump_held` this tick vs last tick's stored input (keep `prev_jump_held` in state), not from an event. Lost or repeated inputs then don't create phantom edges.
- Variable jump height (release early to cut v.y): safe, a function of `jump_held`.
- Auto-jump or step-up 1.0: safe if simulated. Any *visual* smoothing of a step (camera or mesh offset easing) must be client render-only, never in `SimPos`.
- Not prediction-safe: anything using `Time<Real>`, frame delta, Bevy `Time` in Update, unseeded randomness (footstep jitter belongs in rendering), or reading other players' interpolated (non-predicted) positions in the local player's sim.

### Gaps
- No sourced recommendation for a specific server tick rate for lightyear 0.31 MMOs was found. That decision belongs in an ADR.
- No source for Minecraft's exact step-height rationale (0.6) beyond slabs, carpets and beds.

---

## 6. Input representation for prediction

### Takeaway
Send a small, fully-valid-by-construction per-tick intent: movement as key bits (or a quantized direction), yaw as u16, and action flags. No floats on the wire means no NaN/inf validation, an exact match between what the client predicted with and what the server simulates, and about 4 bytes per tick.

### Cited Findings
- The Minecraft model: per tick, input yields `moveForward` and `moveStrafe` ∈ {-1, 0, 1}, sneak multiplies both by 0.3, and jump is a flag. Velocity comes from heading (yaw) in `applyHeading`. — [TrueCraft wiki](https://github.com/ddevault/TrueCraft/wiki/Entity-Movement-And-Physics)
- lightyear's deterministic/prediction modes are built on inputs tagged per tick and replayed after rollback. The simulation must be deterministic for the inputs to reproduce state. — [lightyear book](https://cbournhonesque.github.io/lightyear/book/tutorial/advanced_systems.html) (via search summary)
- Project invariant (AGENTS.md): clients send *intentions* only, every incoming message is bounded (size, range, NaN) and rate-limited.

### Inferences
Proposed struct (lives in `game_protocol`; appending fields means a `PROTOCOL_VERSION` bump, a changelog entry and a golden test):

```rust
/// One tick of player intent. Every bit pattern is valid, so server validation is trivial.
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MoveInput {
    pub yaw: u16,       // 0..=65535 maps to [0, 2π). Body facing, not camera pitch.
    pub buttons: u8,    // bit 0 FORWARD, 1 BACK, 2 LEFT, 3 RIGHT, 4 JUMP, 5 SPRINT, 6 SNEAK
}
```

- Wish direction = rotate the key-bit vector (normalized with a constant 1/√2 for diagonals, precomputed in fixed point) by `yaw`. Sin and cos come from a 4096- or 65536-entry lookup table indexed by `yaw >> k`, built at compile time or by deterministic code, not std `sin`. This is exactly reproducible on every platform.
- If analog (gamepad) movement is wanted later, add `move_x: i8, move_z: i8` (-127..=127), clamp the magnitude to 127 in the sim, and keep normalization in integer or fixed-point math.
- Jump: send `JUMP` as *held*. The sim derives the edge (section 5), which is robust to packet loss and duplicated input.
- Server-side checks stay simple: every value is in range by type. What remains is rate limits (one input per tick, a bound on how far ahead input ticks may run) and sprint/sneak legality (e.g. hunger or stamina) as simulated state.
- The server never accepts a client position. Corrections flow server to client as confirmed `SimPos` (fixed-point integers, encoded losslessly, e.g. postcard varint deltas from the chunk origin) that lightyear compares against the predicted history.

### Gaps
- lightyear 0.31's exact input API (the `InputPlugin` / `ActionState` generic, input redundancy count, what the server does with a missing input tick, e.g. repeat last vs default) was not verified in this research. Check it against the lightyear 0.31 docs before implementation. The `netcode-prediction` skill in this repo should be the reference.
