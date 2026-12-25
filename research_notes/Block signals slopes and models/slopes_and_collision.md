# Walkable sloped blocks: which games have them, and how to collide with them in exact integers

Sources fetched on 2026-12-25. Code was read in the public repositories (default branch on that date) and is described in my own words. Marks used below:

- **[S]** sourced: the linked page or file says it.
- **[I]** my inference.
- **[T]** tested by me in a throwaway 2D integer prototype (Python, x and y only, not in the repository, not the game's code). It covers floors only: no Z axis, no ceilings, no 3D corners in motion.

Step-up algorithms (Source, Quake, Rapier, Jolt, Minecraft, Luanti, Vintage Story) and camera smoothing are already in `research_notes/Automatic step up/`; they are only recalled here where slopes change something.

## 1. Which voxel games have real sloped collision, and which only draw a slope over boxes?

### Takeaway
In the block games whose code or data I could read (Luanti, the Minecraft mods, Hytale, stable Vintage Story), a "slope" is a drawn model over 2 to 8 stair-like boxes, climbed by the automatic step-up. Real inclined collision was found in Terraria (2D tiles, an axis-aligned box resolved against a triangle), in Roblox (polygon physics), and in the pre-release Vintage Story 1.23 (rotated boxes, for moving things and boats, not terrain blocks). I found no block game with source available that does an exact integer wedge under a 3D box.

### Cited Findings

**Drawn slope, box collision**

| Game or mod | Collision of a full 45° slope | Evidence |
|---|---|---|
| Luanti + More Blocks | 4 boxes, each 1/4 high; half slopes: 4 boxes, each 1/8 high; inner corner: 7 boxes; outer corner: 4 boxes. The same boxes are the selection boxes | [S] [moreblocks `stairsplus/defs.lua`](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/defs.lua) |
| FramedBlocks (Minecraft) | 4 boxes, each 4/16 high. A separate, finer **occlusion** shape has 6 boxes, with 0.5/16 slivers at both ends | [S] [`SlopeShapes.java`](https://github.com/XFactHD/FramedBlocks/blob/26.1/src/main/java/io/github/xfacthd/framedblocks/common/data/shapes/slope/SlopeShapes.java) |
| Create: Copycats+ (Minecraft) | 8 boxes (`SLOPE_SUBDIVISIONS = 8`), plus a separate list of lines that draws the true wedge as the outline | [S] [`CCShapes.java`](https://github.com/copycats-plus/copycats/blob/HEAD/common/src/main/java/com/copycatsplus/copycats/CCShapes.java) |
| RampBlocks (Minecraft, file of 2026-12-12) | "micro-stepped" shapes plus an uphill movement assist; the number of steps is not stated | [S] [CurseForge page](https://www.curseforge.com/minecraft/mc-mods/rampblocks) |
| Repose (Minecraft) | Dirt, sand and the like stay drawn as cubes; collision is 4 quarter-cell columns, each full height or half a block lower depending on the three neighbours at that corner. Sneaking can turn it off | [S] [`SlopingBlockExtensions.scala`](https://github.com/delvr/Repose/blob/HEAD/src/main/scala/repose/block/SlopingBlockExtensions.scala) |
| Hytale | Roof blocks are drawn with a model named `Roofs/Slope.blockymodel` but use the hitbox type `Stairs`. Corners use `Roof_Corner_Left/Right`, inner corners `Stairs_Inverted_Corner_*`, the top piece `Block_Three_Quarter`, shallow roofs `Stairs_Shallow`, thin roofs `Stairs_Thin` | [S] community dump of the game's block data: [Rock_Stone_Cobble_Roof](https://hytale.isaacguru.com/wiki/hytale/Rock_Stone_Cobble_Roof), [Rock_Stone_Cobble_Roof_Shallow](https://hytale.isaacguru.com/wiki/hytale/Rock_Stone_Cobble_Roof_Shallow) |

- Luanti's node definition only offers "node boxes" for `collision_box` and `selection_box`; the `mesh` drawtype is a drawing choice only — [S] [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Hytale's collision module, as described by an unofficial documentation site, is box against box throughout (`Box` collider, `BoxBlockIntersectionEvaluator`, a `detailBoxIndex` saying which box of a block was hit). It has a "slide" result for walkable surfaces "used for slopes and stairs", with no documented slope angle or step height. The site gives no build number — [S, unofficial] [doctale.dev, Collision](https://doctale.dev/plugin-development/physics/collision/); a block may have one box or an array of boxes, turned by 0/90/180/270° — [S, unofficial] [doctale.dev, Hitboxes](https://doctale.dev/plugin-development/physics/hitboxes/)
- Veloren's terrain collision builds one box per block, full width, with a height of 1.0 or the sprite's `solid_height`; nothing inclined. Climbing is a "block hop" onto the box top, and walking down snaps to the ground if something lies within 1.1 blocks — [S] [`phys/collision.rs`](https://gitlab.com/veloren/veloren/-/blob/master/common/systems/src/phys/collision.rs), [`block.rs`](https://gitlab.com/veloren/veloren/-/blob/master/common/src/terrain/block.rs)

**How the stepped version feels: evidence**

- FramedBlocks 9.3.1 split its sloped blocks into "main" and occlusion shapes to make collision simpler, and cut slope slabs and panels from four steps to two — [S] [changelog 9.3.1](https://modrinth.com/mod/framedblocks/version/9.3.1). So the author accepted coarser steps to save cost.
- A Vintage Story player reports that small height changes always give a momentary stall that feels jittery, that micro-chiselled blocks are worse than stairs, and worse again in a pre-release — [S, one player's opinion] [forum topic 23073](https://www.vintagestory.at/forums/topic/23073-jittery-movement-over-stairs-microchiseled-blocks/)
- With Repose, a client and server configured with different sloping blocks make players get stuck in blocks — [S, seen in search results only] [Repose on Modrinth](https://modrinth.com/mod/repose)

**Real inclined collision**

- **Terraria** has half bricks and four slopes per tile. Movement is two passes: an ordinary box sweep that ignores a slope tile approached from its open side, then `SlopeCollision`, which puts the box on the incline. The contact point is the box's **bottom corner on the high side** (left edge for one direction, right edge for the other), not its centre; past the high end the box sits on the tile's top. Ceiling slopes are handled the same way, pushing down — [S, community Rust port of the decompiled game, not an official source] [Terrustaria `collision.rs`](https://github.com/DreadLord025/Terrustaria/blob/HEAD/crates/tr-app/src/collision.rs)
- In the same file, a tile whose neighbour is a slope is not treated as a side wall in some cases (the `hoik` flag), and a separate `WalkDownSlope` adds |horizontal speed| to the downward speed so that walkers stay on the ramp — [S, same port](https://github.com/DreadLord025/Terrustaria/blob/HEAD/crates/tr-app/src/collision.rs)
- **Vintage Story 1.23 (pre-release, pre.1 on 2026-11-18, pre.5 on 2026-12-24)** adds a collision API for static, moving and rotating colliders with raycasts and sweeps; boats and support beams use it — [S] [official news](https://www.vintagestory.at/blog.html/news/v1230-pre1-the-combat-nature-and-fancy-physics-update-r450/), [version page](https://info.vintagestory.at/v1dot23)
  - A surface is walkable when (nx² + nz²) ≤ ny² × grade², with `MaxWalkableSlopeGrade` = 1 by default, so 45°. No angle, no trigonometry — [S] [`CollisionTester.cs`](https://github.com/anegostudios/vsapi/blob/master/Math/CollisionTester.cs)
  - The player's step code first tests whether the body stays on the same inclined box. If so it allows a lift of at most horizontal distance × grade, applied at once; otherwise it treats the obstacle as a step and lifts gradually. The lift is found by 12 halvings of the step height — [S] [`BehaviorPlayerPhysics.cs`](https://github.com/anegostudios/vsessentialsmod/blob/master/Entity/Behavior/BehaviorPlayerPhysics.cs)
  - Terrain blocks still give a list of boxes (`GetCollisionBoxes` returns `Cuboidf[]`) — [S] [`BehaviorControlledPhysics.cs`](https://github.com/anegostudios/vsessentialsmod/blob/master/Entity/Behavior/BehaviorControlledPhysics.cs)
- **Roblox** smooth terrain collides with the polygons made by its mesher, because the surface cannot be predicted from the voxels — [S] [Voxel Terrain: Physics (2018)](https://about.roblox.com/newsroom/2018/01/voxel-terrain-physics). `WedgePart` is a primitive part — [S] [WedgePart](https://create.roblox.com/docs/reference/engine/classes/WedgePart)
- **Space Engineers**: players still report that small-grid slopes do not slide against each other properly, over several years — [S, user reports] [support topic 50219](https://support.keenswh.com/spaceengineers/pc/topic/50219-1-208-2-0-small-block-slopes-still-do-not-have-proper-collision-boxes). This is about grids against grids, not walking.

### Inferences
- [I] Hytale is the strongest precedent for "draw a slope, collide with stairs": it is the closest game to Mossholm's goals, and it ships roofs that way.
- [T] At Mossholm's walk speed (588 units per tick, 30 ticks per second, 4.3 blocks/s), here is how far the feet rise each tick on a 45° climb:

| Collision | Rise per tick, min to max (units) | Ticks with no rise |
|---|---|---|
| 2 boxes per cell | 0 to 2048 | 25 of 35 |
| 4 boxes per cell | 0 to 1024 | 14 of 35 |
| 8 boxes per cell | 512 to 1024 | 0 of 35 |
| 16 boxes per cell | 512 to 768 | 0 of 35 |
| True ramp | 588 always | 0 of 35 |

  So 2 or 4 boxes need visible smoothing of the camera **and** of other players' bodies; a true ramp needs none.
- [I] The current cap of 8 boxes per shape (`MAX_BOXES_PER_SHAPE`, `crates/game_voxel/src/shape.rs`) allows 8 steps for a straight slope, but an inner corner built as in More Blocks takes 2n − 1 boxes, so 4 steps (7 boxes) at most.

### Gaps
- **Hytale**: I did not see the boxes inside the `Stairs` hitbox, nor an official text on it. The step count is unknown.
- **Trove, Creativerse, Cube World, Dual Universe, Teardown, Valheim, 7 Days to Die**: no reliable source found on player collision with slopes. **Eco** has ramp block classes in its [server API docs](https://docs.play.eco/api/server/eco.world/Eco.World.Blocks.Ramp.html), but nothing found on their collision.
- **Space Engineers**: no source found stating how its character collides with armour slopes.

## 2. Techniques: how to walk on a slope with an axis-aligned box

### Takeaway
For a box that never rotates, a wedge is best treated as a **height function**: the floor under the box is the height at its highest contact corner. This keeps the existing per-axis sweep, adds no normals and no square roots, and removes the main known defect of slope code (needing exceptions for the full block next to the ramp). Going down needs the ground snap, which the controller already has.

### Cited Findings

**The two ways to choose the contact point**
- *Centre of the feet* (Monteiro's guide to 2D platformers): the tile stores its floor height at both sides and interpolates at the character's centre. Consequences listed by the author — [S] [The guide to implementing 2D platformers](http://higherorderfun.com/blog/2012/05/20/the-guide-to-implementing-2d-platformers/):
  - move X before Y;
  - a slope blocks sideways only from its tall side;
  - a full tile that touches the slope must be ignored as a wall, or the character gets stuck, because the feet are still below its top;
  - when several tiles are under the feet, the one under the centre wins even if another is higher, so the body visibly sinks into the neighbour;
  - he advises forbidding slopes that stop half way through a tile, as Mega Man X does.
- *Highest corner* (Terraria): see section 1.

**Going down**
- If gravity alone holds the body, its drop per frame must be at least the slope × horizontal speed, otherwise the character leaves the ramp and bounces down it — [S] [same guide](http://higherorderfun.com/blog/2012/05/20/the-guide-to-implementing-2d-platformers/)
- Engines snap instead. Godot: `floor_snap_length` 0.1, off while the body moves up — [S] [CharacterBody3D](https://docs.godotengine.org/en/stable/classes/class_characterbody3d.html). Rapier: snap when the body was on the ground, moves slightly down, and ends within the snap distance — [S] [Rapier guide](https://rapier.rs/docs/user_guides/rust/character_controller/). Jolt: step down 0.5 m — [S] [`CharacterVirtual.h`](https://github.com/jrouwe/JoltPhysics/blob/master/Jolt/Physics/Character/CharacterVirtual.h)

**Speed on a slope**
- Quake III projects the wished direction onto the ground plane, then restores the full speed ("don't decrease velocity when going up or down a slope"). The speed is constant **along the slope**, so the horizontal speed falls on steep ground — [S] [`bg_pmove.c`](https://github.com/id-Software/Quake-III-Arena/blob/master/code/game/bg_pmove.c)
- Godot is faster downhill and slower uphill by default; `floor_constant_speed` makes it the same everywhere — [S] [CharacterBody3D](https://docs.godotengine.org/en/stable/classes/class_characterbody3d.html)

**Steepest walkable slope** (all sourced)

| Engine | Default limit | Beyond it |
|---|---|---|
| Quake III | normal.z ≥ 0.7, about 45.6° | Not on the ground: slides ([`bg_local.h`](https://github.com/id-Software/Quake-III-Arena/blob/master/code/game/bg_local.h)) |
| Rapier | climb 45°, slide 45° | Blocked or slides ([source](https://github.com/dimforge/rapier/blob/master/src/control/character_controller.rs)) |
| Godot | 45° | Counts as a wall ([docs](https://docs.godotengine.org/en/stable/classes/class_characterbody3d.html)) |
| Jolt | 50° | "On steep ground"; upward push cancelled ([`CharacterBase.h`](https://github.com/jrouwe/JoltPhysics/blob/master/Jolt/Physics/Character/CharacterBase.h)) |
| Vintage Story 1.23 pre | grade 1 (45°) | Slides ([source](https://github.com/anegostudios/vsapi/blob/master/Math/CollisionTester.cs)) |
| Roblox | 89° | Slides ([Humanoid](https://create.roblox.com/docs/reference/engine/classes/Humanoid)) |
| PhysX | set by the game, as a cosine | Only blocked, or blocked and forced to slide ([docs](https://nvidia-omniverse.github.io/PhysX/physx/5.6.1/docs/CharacterControllers.html)) |

**Seams**
- Physics engines hit "ghost collisions" on the inner edges between two flat shapes. Jolt marks edges active or inactive, and its extra runtime check only works when edges are shared exactly and belong to the same body — [S] [Jolt architecture](https://jrouwe.github.io/JoltPhysics/). Parry's voxel shape keeps neighbour information per voxel for the same reason — [S] [parry `Voxels`](https://docs.rs/parry3d-f64/latest/parry3d_f64/shape/struct.Voxels.html)
- Quake III nudges the velocity along a plane already hit, "which fixes some epsilon issues with non-axial planes" — [S] [`bg_slidemove.c`](https://github.com/id-Software/Quake-III-Arena/blob/master/code/game/bg_slidemove.c)
- PhysX says a box controller without auto-step gets stuck on slight rises of the ground — [S] [PhysX docs](https://nvidia-omniverse.github.io/PhysX/physx/5.6.1/docs/CharacterControllers.html)

### Inferences

**Comparison for this project** [I]

| Technique | Exact in integers | Fits the current sweep | Feel | Main cost |
|---|---|---|---|---|
| Height function, highest corner | Yes, one division per ramp | Yes: one more kind of solid | Smooth, no smoothing needed | New branch in every reader of a shape |
| Box against wedge with plane tests and sliding | Yes for the tests; sliding along a plane needs normals and rounding rules | No: it replaces the axis-by-axis order | Smooth | Largest change, most seam cases |
| 4 to 8 boxes + step-up | Yes, already works | No change | Steps in the feet, hidden by smoothing | Many boxes; other bodies and items also step |
| Height at the centre | Yes | Needs neighbour exceptions | Smooth, but the box sinks 0.3 block into a 45° slope (half width 1229 units) | Breaks "the box never enters a solid" |

**How each case behaves with the highest corner**
- **Slope to full block**: when the leading edge reaches the ramp's high end, the feet are already at the block's top, so the block is never a wall. No neighbour exception. [T] 588 units per tick, ramp then full block: full speed on all 35 ticks, no stall.
- **Two ramps in a row, a ridge, a valley**: [T] full speed throughout at 763 units per tick, up and down, at 1:1, 1:2 and 2:1.
- **Two ramps side by side at different heights**: the floor is the maximum of the two, so the body stands on the higher one, and falls to the lower one only when its box has fully left the first. Same behaviour as standing on a block's edge today.
- **The vertical sides of a wedge** (its tall back, its triangular flanks): walls wherever the feet are below the height at the highest corner; the ordinary step rule decides whether it can be climbed. Entering a flank near the thin end is a small step, near the tall end a wall.
- **Going down**: gravity is 126 units per tick from rest, while a 45° slope at sprint drops 763 per tick. [T] Without the snap the body was in the air for 53 of 65 ticks; with it, never. The controller's existing snap (`step_down`) covers this.
- **Sneaking at an edge**: `kept_on_ground` already accepts a floor up to `step_down` lower, so a downhill slope is not an edge. The check must use the ramp's height, not its bounding box.
- **Jumping**: the climb changes the position, not the vertical speed, so a jump from a slope has its usual height, and the body is not thrown up at a crest (Quake III needs a "kickoff" test because its velocity follows the plane).
- **Speed**: keep the horizontal speed unchanged on walkable slopes. It is the simplest integer rule and matches what step-up already gives on stairs. Quake's constant speed along the slope needs a square root.
- **Sliding on steep slopes**: a slope steeper than the limit can simply be not climbable (a wall sideways, a floor from above). Sliding down can wait; it needs a horizontal push per tick, which is easy in integers (rise and run are small whole numbers).
- **Sloped ceilings**: the mirror image, using the ceiling's lowest point over the box and rounding down. A walker under a falling ceiling is stopped sideways.

**Two traps found by the prototype** [T]
1. *Lowest candidate first is wrong for ramps.* The present `step_up` tries tops from the lowest and keeps the first that goes farther. At the seam between two ramps this picks the first ramp's end and cuts the move short: 7 of 70 ticks lost speed on an 8-cell climb. Keeping the candidate that goes **farthest** (lowest on a tie), with the ramp's height at the target among the candidates, gave full speed on all 65 ticks.
2. *A ramp turns into a wall at high speed.* The rise per tick is slope × speed. Once it passes the step height, the body stops dead (397 of 400 ticks), and going down it flies off. With `STEP_HEIGHT` = 2304 units (9/16 block) the limit at 45° is 2304 units per tick, about 17 blocks/s, three times the sprint. Steep 2:1 slopes halve that. The cure is to cut the horizontal move into parts, or to let a ramp's own rise exceed the step height.

### Gaps
- The prototype does not cover the Z axis, ceilings, diagonal entry into 3D corners, moving bodies, or a wedge placed onto a standing player. These are the cases to write as tests first.
- No GDC talk or detailed post on 3D voxel wedges with a box controller was found.

## 3. Exact integer arithmetic for a wedge on a 1/16 grid, positions in 1/4096 of a block

### Takeaway
All corners are multiples of 256 units, so every height is one multiplication and one division that fit in `i32` when computed relative to the cell. Round floors **up**, ceilings **down**, and sideways limits **towards the body**: the body then never enters the solid and floats less than one unit (1/4096 block) above it. Taking a maximum over cells makes the result independent of their order.

### Cited Findings
- The current controller already relies on this property: clamping takes a minimum, which does not depend on the order of the solids — [S] `crates/game_sim/src/physics/collision.rs` (doc of `collect`)
- One sixteenth is 256 simulation units, so box corners convert exactly — [S] `crates/game_voxel/src/shape.rs` (module doc)
- Vintage Story, in floating point, needs a collision epsilon of 0.0001, a contact tolerance and a slope tolerance; its comment says a smaller epsilon still clips through blocks for unknown reasons — [S] [`CollisionTester.cs`](https://github.com/anegostudios/vsapi/blob/master/Math/CollisionTester.cs). Jolt recommends a padding and a non-zero contact distance to avoid getting stuck — [S] [`CharacterVirtual.h`](https://github.com/jrouwe/JoltPhysics/blob/master/Jolt/Physics/Character/CharacterVirtual.h)

### Inferences

**The rules** [I, checked by T where stated]. A ramp goes from (x0, h0) to (x1, h1), all multiples of 256, relative to its cell:

```text
floor under the box, moving down:
  x  = clamp(high-side edge of the box, x0, x1)
  y  = h0 + ceil((x - x0) * (h1 - h0) / (x1 - x0))

farthest the leading edge may go at height `feet` (ramp rising along +x, h0 <= feet < h1):
  x  = x0 + floor((feet - h0) * (x1 - x0) / (h1 - h0))

ceiling: same as the floor with the low-side edge, and floor() instead of ceil()
```

- **The two roundings agree**: the true height is ≤ `feet` exactly when `ceil(height)` ≤ `feet`, and exactly when x ≤ the floor above. So "standing on it" and "stopped by it" never contradict each other, which is what causes jitter.
- **Signs**: Rust's `/` truncates towards zero. Use `div_euclid` (rounds down for a positive divisor) and `-((-a).div_euclid(b))` to round up, never a plain `/`, because h1 − h0 may be negative.
- **Size**: the largest product found was 15,937,536 over 300,000 random ramps and points, bounded by 4096 × 4096 = 16.8 million. It fits `i32` only relative to the cell; with world coordinates it would overflow. [T]
- **Error**: over the same 300,000 cases the rounded height was never below the exact one and always less than one unit above. [T]
- **Shared edges**: both cells of a 1:2 ramp gave the same height, 2048, on their common edge, because a corner is on the 1/16 grid and divides exactly. No seam. [T]
- **Order**: 24,000 random walks over random mixes of ramps, flats and walls gave the same result with the cells shuffled at every tick, and no penetration of the exact (unrounded) solid. [T]

**Corners need no new mathematics** [I]
- Outer corner = **minimum** of two ramps; inner corner = **maximum**. FramedBlocks builds its corner shapes the same way, with AND and OR of two slopes — [S] [`CornerSlopeShapes.java`](https://github.com/XFactHD/FramedBlocks/blob/26.1/src/main/java/io/github/xfacthd/framedblocks/common/data/shapes/slope/CornerSlopeShapes.java)
- Both are monotone in x and in z, so the highest point under the box is still at one corner of the box (20,000 random boxes agreed). [T]
- A "cut" corner is one plane: add the two terms over a common divisor and round **once**. Rounding each term would add up errors.
- A pyramid or ridge inside one cell is not monotone. Its highest point under the box is the apex clamped into the box, on each axis.

**What keeps it deterministic**: `i32`, one division per ramp, fixed axis order, maximum or minimum over cells, no early exit that depends on which cell came first. The step candidates must be compared by (distance, then height), never by discovery order.

**A block placed onto a body**: today a box already overlapping a solid ignores it and can walk out. The ramp needs the same rule, stated on the wedge itself (feet below its height at the highest corner at the **start** of the move), not on its bounding box.

### Gaps
- No published example of an integer wedge sweep in a voxel engine was found, so the rules above rest on arithmetic and on the 2D prototype.

## 4. What else reads a block's collision or shape

### Takeaway
A slope touches every consumer of shapes, not only the player. The safe path is to give each consumer its own answer: exact for bodies and aiming, conservative for support, light and face hiding.

### Cited Findings
- **Aiming**: in Luanti, rays hit boxes, and the returned normal is always along an axis — [S] [`raycast.cpp`](https://github.com/luanti-org/luanti/blob/master/src/raycast.cpp). Copycats+ and FramedBlocks keep stepped shapes but draw the true wedge as the outline — [S] [`CCShapes.java`](https://github.com/copycats-plus/copycats/blob/HEAD/common/src/main/java/com/copycatsplus/copycats/CCShapes.java), [FramedBlocks page (`fancyHitboxes`)](https://www.curseforge.com/minecraft/mc-mods/framedblocks)
- **Support**: Minecraft asks the support shape's face three ways: full, centre (2/16 wide), or rigid (the rim) — [S, decompiled] [`SupportType.java`](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/level/block/SupportType.java)
- **Light**: Minecraft lets a block opt in to light occlusion by shape, then compares the two touching faces' shapes — [S, decompiled] [`LightEngine.java`](https://github.com/extremeheat/extracted_minecraft_data/blob/client1.21.11/client/net/minecraft/world/level/lighting/LightEngine.java)
- **Hiding neighbour faces**: FramedBlocks has one hand-written rule class per shape family (slopes, corners, inner corners, pyramids, prisms...) to decide when two sloped sides match — [S] [`skippreds/slope`](https://github.com/XFactHD/FramedBlocks/tree/26.1/src/main/java/io/github/xfacthd/framedblocks/common/data/skippreds/slope)
- **Fluids**: FramedBlocks refuses to let a full-cube shape hold water; its slopes may — [S] [`BlockType.java`](https://github.com/XFactHD/FramedBlocks/blob/26.1/src/main/java/io/github/xfacthd/framedblocks/common/data/BlockType.java)
- **Terraria** had to teach slopes to items, projectiles, minions, the drowning check, single-point tests, and the tilt of mounts — [S, community port] [Terrustaria `collision.rs`](https://github.com/DreadLord025/Terrustaria/blob/HEAD/crates/tr-app/src/collision.rs)
- **Mossholm today**: a state has four shapes (collision, selection, support, occlusion), all built from boxes; a face's support is none, full, or a 16×16 footprint; the ray returns one of the six faces — [S] `crates/game_voxel/src/shape.rs`, `crates/game_voxel/src/spatial/raycast.rs`

### Inferences

| Consumer | Suggested rule for a wedge [I] |
|---|---|
| Player collision | Height function (sections 2 and 3) |
| Step candidates | The ramp's height at the target position, not its top |
| "Is this box free?" (`overlaps_solid`, `block_collides`) | Exact test: feet below the height at the highest corner. A bounding box would refuse free space above the thin end |
| Ray | Client-side `f32`: clip the ray by the cell box and the inclined plane. Report the inclined hit as `PosY` for a floor slope (`NegY` for a ceiling one), so that the wire format and the placing rule keep six faces |
| Placing on the slope | The clicked face `PosY` gives the cell above |
| Support offered | Bottom and tall back: full. Triangular flanks: a footprint (a staircase inside the triangle, so never too generous). Inclined face: none, unless the block says otherwise |
| Falling items, other bodies | The same height function as the player. If they used stepped boxes, they would rest at other heights than the drawn surface |
| Projectiles | The exact plane test; no smoothing hides an error there |
| Fluids | Keep the flow rule per cell (does this face let fluid pass?). A triangular flank is partly open, so treat it as open |
| Light | Per face: bottom and tall back block, everything else lets light through. Triangles as opaque would draw black wedges |
| Hiding neighbour faces | Only the full square faces hide a neighbour. First version: triangles hide nothing and are hidden by full faces; two identical flanks may hide each other later (a drawing saving, not a correctness need) |
| Ground effects (steps' sound, slip) | Reads the cell under the feet. On the thin end the feet are inside the ramp's own cell, so it must look in that cell first |

### Gaps
- I did not check how Hytale or Vintage Story light or cull their sloped models.

## 5. Shape vocabularies, angle limits, and how packs declare them

### Takeaway
A small set covers the core that most of the surveyed games share (FramedBlocks goes far beyond): a straight slope at 1:1 and 1:2 (the second as low and high halves), with an outer and an inner corner of each, turned four ways and flipped. That is 9 shapes before turning. Declare them as named parameters, not free polygons.

### Cited Findings
- **More Blocks (Luanti)**: `slope`, with `_half`, `_half_raised`, `_inner`, `_outer`, `_cut`, `_inner_cut`, `_outer_cut`, each corner also in half and half-raised versions. So only 1:1 and 1:2. A mod calls one function for a material and gets them all — [S] [`defs.lua`](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/defs.lua), [`slopes.lua`](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/slopes.lua)
- **FramedBlocks**: well over a hundred sloped, cornered or prism types in code (138 enum names match, doubled and rail versions included): slope, half slope, corner, inner corner, three-way corner, prism, sloped prism, pyramid, slope slab (1:2), slope panel (2:1), slope edge, stacked and doubled versions — [S] [`BlockType.java`](https://github.com/XFactHD/FramedBlocks/blob/26.1/src/main/java/io/github/xfacthd/framedblocks/common/data/BlockType.java)
- **Copycats+**: slope, vertical slope, and a slope layer in 8 thicknesses (the first four steepen to 45°, the last four raise the low end) — [S] [`CCShapes.java`](https://github.com/copycats-plus/copycats/blob/HEAD/common/src/main/java/com/copycatsplus/copycats/CCShapes.java)
- **RampBlocks**: standard (45°), gentle (26.5°, as a low and a high half), vertical, half vertical, pyramid cap, ridge cap, wall spike — [S] [CurseForge](https://www.curseforge.com/minecraft/mc-mods/rampblocks)
- **Hytale**: roofs in a normal and a shallow slope, each with left and right corners and inverted corners, plus a top piece. A block names its hitbox by id (`HitboxType`), and the connected state swaps model and hitbox together — [S, community dump] [cobble roof](https://hytale.isaacguru.com/wiki/hytale/Rock_Stone_Cobble_Roof), [shallow roof](https://hytale.isaacguru.com/wiki/hytale/Rock_Stone_Cobble_Roof_Shallow)
- **Terraria**: half brick plus four slopes, all 45° — [S, community port] [Terrustaria](https://github.com/DreadLord025/Terrustaria/blob/HEAD/crates/tr-app/src/collision.rs)
- **Monteiro**: two inclines (over one tile and over several) give 12 tiles, the usual set — [S] [guide](http://higherorderfun.com/blog/2012/05/20/the-guide-to-implementing-2d-platformers/)
- **Space Engineers**: slope, corner (1/6 of a block), inverted corner (5/6), 2x1x1 slopes in base and tip; players keep asking for the missing transition pieces — [S, wiki and forum, seen in search results only] [Armor block](https://www.spaceengineerswiki.com/Armor_block), [Steam thread](https://steamcommunity.com/app/244850/discussions/6/600767526707708545)

### Inferences
- [I] **One primitive is enough**: "a solid under a ramp from height a to height b along one axis", a and b from 0 to 16 sixteenths. 1:1 is (0, 16), the low half of 1:2 is (0, 8), the high half is (8, 16). Corners combine two of them with minimum or maximum. The same primitive upside down gives ceilings.
- [I] **Walkable limit**: 1:1 fits every engine's default. A cell-high rise over half a cell (2:1) should not be walkable by default.
- [I] **Slopes ending mid-cell**: Monteiro advises against them for the centre method. With the highest corner they are harmless: the end is an ordinary step.
- [I] **Declaration**: a named shape with whole numbers (for example a `ramp` with `from: 0, to: 8`, and a `corner` of inner or outer) can be validated, turned exactly and hashed. A free mesh cannot be a collision shape under the integer rules. This matches the split seen in Luanti and Hytale: any model for drawing, a closed vocabulary for collision.
- [I] Corner choice from neighbours can reuse the mechanism that already forms stair corners (`collision_in` derives the shape from the neighbours when read).

### Gaps
- No official Hytale schema for hitbox files was found; the unofficial guides disagree on field names.

## 6. What this means for the existing controller

### Takeaway
[I] The exact ramp is feasible inside the present design, without a physics library: one new kind of solid in the sweep, one change in how step candidates are chosen, and one rule per consumer. If a first version must stay small, 8 boxes per slope work today with no engine change, but bodies then rise by uneven steps.

### Cited Findings
- ADR 0008 says the in-house controller should be questioned again if the game needs many non-cubic shapes such as slopes — [S] `docs/adr/0008-in-house-kinematic-controller.md`. An ADR amendment is therefore expected.
- The sweep goes Y, then the larger horizontal axis, then the other; solids are gathered as a list of boxes; the step-up reads box tops; the snap reuses the same sweep downwards — [S] `crates/game_sim/src/physics/collision.rs`, `crates/game_sim/src/physics/player.rs`
- `STEP_HEIGHT` = 9/16 block = 2304 units; `TICK_HZ` = 30 — [S] `crates/game_sim/src/physics/player.rs`, `crates/game_sim/src/lib.rs`

### Inferences
Places that would change [I]:
1. The list of solids: boxes **and** ramps. A ramp answers three questions: height under a box, sideways limit at a height, overlap with a box.
2. `clamp_axis`: a ramp branch for down, up and sideways.
3. `step_up`: add the ramp's height at the target to the candidates, and keep the farthest result instead of the first better one. This also changes today's behaviour on boxes, so the golden trajectories must be checked. Its final "supported" test compares box tops and must accept a ramp.
4. `block_collides`, `overlaps_solid`, support footprints, ray, mesher and light: section 4.
5. Client and server run the same functions, so prediction needs nothing new. The shape data must be part of the content hash, or a mismatch gives Repose's "stuck in blocks" defect.

Tests to write first [I]: seams between ramps in both directions; ramp to block; ridge and valley; entering by the flank; diagonal entry into inner and outer corners; low flat ceiling above a ramp; ceiling ramp; a ramp placed onto a body; an unloaded chunk at the top of a ramp; speed above the step limit; negative coordinates; shuffled cells; never inside the exact solid (property test).

### Gaps
- Cost was not measured. [I] It should be close to one box per ramp, against 4 to 8 boxes for the stepped version.
