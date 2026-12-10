# Block targeting and editing (break/place) for a third-person voxel MMO in Rust/Bevy 0.20

Scope: voxel raycast (DDA), third-person targeting, placement and break rules, server validation of edit intents with client prediction, remesh latency, block highlight in Bevy 0.20. Character physics and camera control are out of scope.
Research date: 2026-12-07. Tool budget: about 20 calls. The Amanatides & Woo PDF could not be fetched (TLS error on yorku.ca; a Chalmers mirror returned an unparsed binary), so the paper's algorithm is cited through implementations that reference it.

## 1. Voxel raycast (Amanatides & Woo DDA): implementation details, pitfalls, and how known engines do it

### Takeaway
Use the incremental Amanatides & Woo traversal: keep `tMax` and `tDelta` per axis, and always step the axis with the smallest `tMax`. Record which axis was stepped last. The face normal is `-step` on that axis, and the distance is the `t` at entry. fenomas/fast-voxel-raycast is a clean reference implementation of all of this. Zero direction components are handled by IEEE infinities, without special cases. Veloren's `ray.rs` uses a different approach (a "march to the next boundary" sampling loop) that returns no normal and looks wrong for negative coordinates, so do not copy it.

### Cited Findings
- **fenomas/fast-voxel-raycast** (JS, cites Amanatides–Woo). This is the reference shape of the algorithm. [Source](https://github.com/fenomas/fast-voxel-raycast/blob/master/index.js)
  - Setup: it normalizes the direction and throws on a zero vector. The default `max_d` is 64. The start cell is `floor(origin)`.
  - `tDelta = |1/d|` per axis, and `step = d > 0 ? 1 : -1`.
  - Distance to the first boundary: `xdist = step > 0 ? (ix + 1 - px) : (px - ix)`.
  - `tMax = tDelta < ∞ ? tDelta * xdist : ∞`.
  - **Zero component:** `1/0 = ∞`, so `tDelta` and `tMax` are `∞`. That axis is never chosen and needs no special case.
  - **Negative direction:** the step is -1 and the distance is measured to the lower face of the cell (`px - ix`).
  - **Origin exactly on a boundary with a negative direction:** `xdist = 0` and `tMax = 0`. The origin cell is tested at t = 0, then the traversal immediately steps to the lower cell.
  - Loop: `while (t <= max_d)`. It tests `getVoxel(ix,iy,iz)`, then advances the axis with the smallest `tMax` and records `steppedIndex`.
  - **Normal:** `hit_norm[steppedIndex] = -step[steppedIndex]`, so it points back toward the ray origin. If the origin voxel itself is solid, no axis was stepped and the normal is the zero vector. On a miss, the normal is zeroed and the function returns 0.
  - **Hit position:** `origin + t * dir`, where t is the entry distance into the voxel.
- **Veloren `common/src/ray.rs`** (Rust). [Source](https://raw.githubusercontent.com/veloren/veloren/master/common/src/ray.rs)
  - Builder API: `Ray::new(vol, from, to, until)`. Defaults are `max_iter` 100 and `ignore_error` off. Also `.until(f)`, `.while_(f)`, `.for_each(g)`, `.max_iter(n)`, `.ignore_error()`, then `.cast()`.
  - `cast()` returns `(f32 distance, Result<Option<&Vox>, Error>)`. It does **not** return a face normal.
  - Stepping: each iteration computes `pos = from + dir*dist` and `ipos = pos.floor()`. It advances by `deltas = (dir.map(|e| if e<0 {0} else {1}) - pos.map(|e| e.abs().fract())) / dir` and `dist += deltas.min().max(PLANCK)`, with `PLANCK = 0.001`.
  - For zero components, `f32::min` ignores the `±inf`/`NaN` values. If `from == to`, the result is NaN and distance 0.
  - The source carries a `// TODO: Fully test this!` comment.
- **bevy_voxel_world** (Bevy plugin) exposes `voxel_world.raycast(ray, &|(pos, vox)| filter) -> Option<VoxelRaycastResult>`. Here `ray` comes from `camera.viewport_to_world(cam_gtf, cursor_pos)`.
  - `result.position` is the hit voxel. The empty cell for placement is `result.position + result.normal`.
  - `set_voxel(IVec3, WorldVoxel::Solid(n))` queues the chunk for remeshing.
  - The README's version table only lists rows up to Bevy 0.13 → ^0.4.0. Later crate versions track later Bevy releases ([docs.rs 0.15.1 exports `VoxelRaycastResult`](https://docs.rs/bevy_voxel_world/0.15.1/src/bevy_voxel_world/lib.rs.html)).
  - [Source](https://github.com/dtaralla/bevy_voxel_world), [lib.rs](https://lib.rs/crates/bevy_voxel_world)
- **Luanti** `Raycast(from_pos, to_pos, include_objects, include_liquids)` returns a pointed_thing with these fields [Source](https://docs.luanti.org/for-creators/api/classes/raycast/):
  - `under`: the pointed node.
  - `above`: the placement position, which is `under` plus the face normal.
  - `intersection_point`.
  - `intersection_normal`: "Normal vector pointing out of the face … the ray first hit".
  - `box_id`.
  - This `under`/`above` pair is exactly the result shape a break/place pair needs.
- Luanti node fields relevant to picking [Source](https://api.luanti.org/definition-tables/):
  - `pointable`: `true`, `false` (point through it), or `"blocking"` (pointable but not selectable, 5.9.0+).
  - `liquids_pointable` on items: default false.
- Other Rust references found but not read in detail:
  - parry3d has a `ray_voxels.rs` query ([docs.rs](https://docs.rs/parry3d/latest/src/parry3d/query/ray/ray_voxels.rs.html)).
  - azalea (a Rust Minecraft client) has a `hit_result.rs` (BlockHitResult with direction) ([docs.rs](https://docs.rs/crate/azalea-core/latest/source/src/hit_result.rs)).

### Inferences
- Recommended Rust signature for `game_voxel`, which must stay Bevy-free:
  ```rust
  fn raycast(origin: Vec3f, dir: Vec3f, max_dist: f32, is_solid: impl Fn(BlockPos) -> bool) -> Option<RayHit>
  ```
  - `RayHit { block: BlockPos, face: Face /* ±X±Y±Z enum */, distance: f32 }`.
  - Return `Face` as an enum (6 variants), not as a float normal. Then `place_pos = block + face.offset()` is exact integer math.
  - Origin-inside-solid case: return a hit with `face = None`, or skip the origin cell. Decide explicitly (fenomas returns a zero normal).
- Pitfalls to encode as tests:
  1. Negative coordinates. Use `floor`, not `as i32` truncation: `-0.3 as i32 == 0`, but `floor` gives -1.
  2. Negative direction when the origin sits exactly on an integer coordinate.
  3. Zero direction components. Check that `1.0/0.0 == inf` gives `tMax = inf`, and that `0.0 * inf = NaN` cannot occur. fenomas guards with `tDelta < ∞ ? … : ∞` for exactly this reason (`xdist` can be 0).
  4. Rays crossing chunk borders. Query through a world accessor, not a single chunk.
  5. A `max_dist` check on the entry `t` (`t <= max`).
  6. An unloaded chunk counts as "stop / no hit", not "empty".
  7. Exact edge/corner hits where two `tMax` values tie. Pick a deterministic tie-break, e.g. X then Y then Z.
- Veloren's formula has a bug for negative coordinates. This is my own arithmetic, not a confirmed upstream bug report.
  - Take `pos.x = -0.3` with `dir.x > 0`.
  - The formula gives `(1 - 0.3)/dir = 0.7/dir`, but the true distance to the boundary at x=0 is `0.3/dir`.
  - The ray therefore overshoots and can skip a voxel.
  - Combined with the missing normal, this is a reason to prefer the fenomas/Amanatides–Woo structure.
- Since `game_sim` must be deterministic and the server re-validates the edit, the raycast should live in `game_voxel` (pure, no Bevy) so client and server share it. Floating-point DDA is deterministic on the same inputs. The server, however, should validate the *intent's target block* rather than re-run the exact client ray (see section 4).

### Gaps
- The original Amanatides & Woo (Eurographics 1987) PDF could not be fetched. The pseudocode is cited via fenomas, which implements and references it.
- I did not read the bevy_voxel_world raycast source, so the internal algorithm and the `normal` type are unknown. I also could not confirm which bevy_voxel_world release targets Bevy 0.20.
- I did not verify Minecraft's client picking code (`BlockGetter.clip` / `BlockHitResult`) from a primary source.

## 2. Third-person targeting: camera ray versus eye ray, and reach distances

### Takeaway
Common practice: take the aim *direction* from the camera through the screen centre, and measure reach (and ideally the start point) from the character's eye position. Minecraft Java uses 4.5 blocks in survival and 5 in creative. Bedrock uses 5.2 with keyboard/controller and 6.2 with touch. Luanti's default item range is 4.0.

### Cited Findings
- Minecraft block interaction range [Source](https://minecraft.wiki/w/Reach):
  - Java: 4.5 blocks in survival, 5 in creative.
  - Bedrock (mouse/controller): 5.2.
  - Bedrock (touch): 6.2 in survival, 11.5 in creative.
  - Entity reach: Java 3 (survival) / 5 (creative).
  - Java exposes these as the attributes `block_interaction_range` and `entity_interaction_range`. The page does not date their introduction.
- Luanti: the item `range` field defaults to 4.0 ("Range of node and object pointing that is possible with this item held"). It can be overridden per item stack. [Source](https://api.luanti.org/definition-tables/)
- Luanti's raycast example builds the eye position this way, and warns when the first- and third-person eye offsets differ, because third person can shift the effective eye. [Source](https://docs.luanti.org/for-creators/api/classes/raycast/)
  1. Start from the player position.
  2. Add `eye_height` on Y.
  3. Add `get_eye_offset()` divided by 10, because the offsets are in a 10× block space.
- Minecraft-style implementations start the pick ray at eye height (about 1.62 above the feet) and march a fixed distance. [Minecraft Forge forum](https://forums.minecraftforge.net/topic/31506-18-collisionraytrace-help-needed/)
- Hytale's block raycast uses the model's eye height plus head yaw/pitch as origin and direction, with a DDA block iterator. This comes from a secondary, community explainer. [Source](https://www.player.games/learn/hytale/hytale-raycasting-hit-detection-combat-math)
- In third person a camera ray does not line up with the character's pointing direction. Developers fix the drift by rotating the character toward the aim ray, or by treating the camera as the "eye". [Godot Q&A](https://godotengine.org/qa/86785/alternative-look_at-raycast-get_collisionpoint-projectiles?show=86817), [Godot forum](https://forum.godotengine.org/t/3d-raycast-on-cursor-not-lining-up-with-cursor/94660)
- Paper's (Minecraft server) interaction check uses the player's **eye location** against survival/creative limits. [Paper commit "Improve interact distance check"](https://ayakael.net/mirrors/papermc/commit/325ba14ca5f9fd53da37c536c099c91c21025a19)

### Inferences
Recommended two-step approach for a third-person MMO (my synthesis of the sources above):
1. **Pick on the client from the camera.** Cast from the camera position through the screen centre (`Camera::viewport_to_world` at the viewport centre, or the camera's `GlobalTransform::forward()`). The cast length is `camera_to_eye_distance + reach`.
2. **Reject behind-the-character hits.** Start the DDA at the point where the camera ray passes nearest the character, or simply at the camera and ignore hits whose `t` is less than the camera-to-character distance. This stops the player from targeting blocks between the camera and the avatar. Camera collision/zoom is out of scope, but it affects this offset.
3. **Validate reach from the eye.** Accept the hit only if the distance from the eye position to the nearest point of the hit block's AABB is at most `REACH`. Use the same check on the server. Measure to the nearest point of the block, not its centre, so that grazing hits count.
4. **Optional line-of-sight check.** Re-cast from the eye to the hit point and require it to reach the same block (or not be blocked earlier). This prevents building "around corners" that the camera sees but the character doesn't.
- A reasonable prototype value is `REACH ≈ 5.0` blocks. It sits between Minecraft Java (4.5) and Bedrock (5.2), which suits a cartoon game with a slightly larger avatar. The server should allow a small slack (about +1 block, see section 4) for latency and position interpolation.

### Gaps
- I found no authoritative write-up of how a shipped third-person voxel game (Hytale, Cube World, Veloren) reconciles the camera ray with eye reach. The two-step pattern above is an inference.
- I did not verify Minecraft's own third-person behaviour (whether it picks from the eye along the look vector, and whether the crosshair is hidden in F5 mode).

## 3. Placement and break rules

### Takeaway
- Place into `hit.block + face`, only if that cell is empty or "replaceable", and only if the new block's collision box does not intersect any player's or entity's AABB.
- Breaking is refused for "undiggable" blocks such as bedrock and world-boundary blocks.
- For a first prototype, instant break (creative-style) with a short server-side cooldown is enough. Hold-to-break adds a client/server state machine.

### Cited Findings
- Luanti node definition fields [Source](https://api.luanti.org/definition-tables/):
  - `buildable_to = true`: placed nodes can replace this node (grass, air, liquids). Default false.
  - `diggable = false`: the node "can never be dug".
  - `walkable`: objects collide with it.
  - `on_place`: called when place is pressed while pointing at a node. The default is `core.item_place`.
  - `node_placement_prediction`: the client "immediately places" the predicted node, then the server updates with the actual result. `""` disables prediction.
- Luanti's placement target is `pointed_thing.above`, defined as the pointed node plus the face normal. [Source](https://docs.luanti.org/for-creators/api/classes/raycast/)
- Minecraft's entity-obstruction rule:
  - Placement checks whether the block's collision box (from its default state) intersects the collision boxes of entities at the target position. Known bugs come from using the default state instead of the placed state ([MC-221256](https://bugs.mojang.com/browse/MC-221256)).
  - Falling-block entities are inconsistently treated as obstructions ([MC-196243](https://bugs-legacy.mojang.com/browse/MC-196243)).
  - A mob overlapping at placement time can cause a desync ([MC-261474](https://bugs.mojang.com/browse/MC-261474)).
- bevy_voxel_world's placement idiom is `result.position + result.normal`. [Source](https://github.com/dtaralla/bevy_voxel_world)

### Inferences
Prototype rule set, expressed as a pure, deterministic function in `game_sim` shared by client prediction and server:

**`Place { target: BlockPos, face: Face, block: BlockId }`**
1. `cell = target + face.offset()`.
2. `world[target]` must be solid and pointable (you place *against* something). Without this check a client could place in mid-air.
3. `world[cell]` must be air or replaceable. Model this as a property of the block type, e.g. `BlockProps::replaceable`, the analogue of Luanti's `buildable_to`.
4. `cell` must be within world bounds (Y range) and its chunk must be loaded.
5. `Aabb(cell, cell+1)` must not intersect **any** player/NPC collider. This includes the placer's own, so a player cannot "pillar-glitch" into a block, and other players', so nobody can be encased. Use a tiny epsilon, so that standing exactly on top of the cell (feet at `y = cell.y + 1`) is allowed.
6. `block` must be placeable (not air, not an admin-only block) and, later, present in the inventory. Inventory is out of scope for the prototype.

**`Break { target: BlockPos }`**
1. `world[target]` must not be air.
2. `world[target]` must be breakable, i.e. not bedrock or a world-floor or protected block. Model this as a `BlockProps::hardness: Option<…>` or `breakable: bool`.
3. The chunk must be loaded and `target` within bounds.

Other choices:
- **Hold-to-break vs instant.** Instant break plus a per-player cooldown (e.g. about 150–250 ms) gives a playable prototype with one message. Hold-to-break later needs either "start/abort/finish digging" messages with a server timer (Minecraft's model) or a client-reported duration that the server checks against `hardness × tool factor`.
- **Payload.** Send the *target block + face* in the intent, not a ray. The server re-validates against its own state, so the client never sends a world position it "claims".

### Gaps
- I found no primary source for Minecraft's exact `isUnobstructed` / `canSurvive` code path, only the bug-tracker descriptions above.
- I did not research hardness or break-time formulas, since instant break is enough for the prototype.

## 4. Server validation checklist for edit intents, and client prediction with reconciliation

### Takeaway
The server re-checks everything against its own state:
- session and rate limit,
- chunk loaded and within bounds,
- reach measured from the server-side eye position, with a small slack,
- optional line of sight,
- the same placement/break rules as section 3.

The client predicts the edit immediately and tags it with a sequence number. The server acknowledges each sequence, and on rejection the client reverts to the authoritative block. Minecraft 1.19+ uses exactly this model (per-player sequence plus `ClientboundBlockChangedAck`). Luanti uses `node_placement_prediction` followed by a server correction.

### Cited Findings
- Paper (Minecraft server) reach validation:
  - It used squared limits of 6 blocks (survival) and 7 (creative) from the player's eye location. That is about 1.5 blocks of slack over the 4.5/5 client reach.
  - Later vanilla-based code calls `player.canInteractWithBlock(pos, 1.0D)` (a 1-block slack) before accepting a placement.
  - [Paper patch "Move range check for block placing up"](https://ayakael.net/mirrors/papermc/src/commit/14a48cda408dc49db65b345b2e02cd71d9a7aae9/patches/server/0534-Move-range-check-for-block-placing-up.patch), [Paper commit](https://ayakael.net/mirrors/papermc/commit/325ba14ca5f9fd53da37c536c099c91c21025a19)
  - These are partial diffs from older versions. I did not verify the current Mojang method body.
- GeyserMC's Bedrock translator uses squared distances of 36 (survival, 6 blocks) and 49 (creative, 7). [Source](https://gitdab.com/GeyserMC/Geyser/commit/7d5c4a38f)
- Modded clients exist specifically to bypass server reach checks (via a mixin on the play network handler). This confirms that reach must be enforced server-side. [Source](https://github.com/TechnoBro03/BeyondReach)
- Minecraft 1.19+ block prediction:
  - `ClientboundBlockChangedAckPacket` has a single `int sequence` field ([NeoForge javadoc 1.21.x](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/network/protocol/game/ClientboundBlockChangedAckPacket.html)).
  - The client increments a sequence before each predicted change. Azalea's code is `start_predicting(&mut self) -> u32 { self.seq += 1; self.seq }`. It keeps the server-known state so it can roll back if the server acknowledges a sequence without sending a block update ([Azalea commit](https://git.matdoes.dev/mat/azalea/commit/1b348ceeffc61e49b19f2982e7a9de479c1678de)).
  - After the ack, the client shows the server's block state instead of its prediction ([mcpy docs](https://mcpy.readthedocs.io/en/client/api/packets/play.html)).
  - Geyser tracks server-verified block states keyed by position and sequence, and discards entries with sequence ≤ the acknowledged one ([Geyser commit](https://gitdab.com/GeyserMC/Geyser/commit/2ce7ff850ae96327e7a1fdd23f1457ac5b104789)).
- Luanti: the client "immediately places" the predicted node, then "the server then updates with the actual result". [Source](https://api.luanti.org/definition-tables/)

### Inferences
**Server checklist** for `BreakBlock` / `PlaceBlock` intents, mapped to this repo's invariants (INVARIANTS 1–3, 8, 9):
1. Authenticated session, and the player entity exists and is alive.
2. Bounds: `BlockPos` within the world Y range and |x|,|z| limits. `BlockId` is a valid, placeable ID. `Face` is a 6-variant enum, so postcard rejects out-of-range indices at decode.
3. Rate limit with a per-player token bucket (e.g. 10 edits/s burst, about 5/s sustained) plus a per-action cooldown. Drop or kick on abuse.
4. The chunk is loaded on the server. Never trigger a load or generation from a client edit (DoS).
5. Reach: the distance from the **server-side** eye position (feet + eye height) to the nearest point of the target block's AABB is at most `REACH + slack`, with slack ≈ 1.0 for latency (Minecraft precedent).
6. Line of sight (optional for the prototype): a DDA from the server eye to the block centre must not hit another solid block first. Allow some tolerance, or check against any of the target's visible faces, to avoid false rejects on grazing angles.
7. Game rules (section 3): solid support for placement, target cell replaceable, no player AABB overlap (using **server** positions of all players), block breakable.
8. Apply the edit in `game_sim` (deterministic), bump the chunk revision, broadcast the delta to clients with that chunk in AOI, and ack the client's sequence.

**Client prediction:**
- Each edit intent carries `seq: u32` (per player, monotonic).
- The client applies the edit locally right away, remeshes, and stores `pending[seq] = (pos, old_block)`.
- The server replies `EditAck { seq, accepted }`. It can also be implicit: an ack after the authoritative `BlockChanged`.
- On rejection, or on an ack without a matching change, the client restores the server's block. The server can include the authoritative block for that position, which is simpler than rolling back.
- A **per-chunk revision** (u32 incremented on each authoritative edit) lets the client detect missed deltas and request a full chunk resend. It also lets the client ignore stale deltas.
- The two mechanisms are complementary:
  - `seq` reconciles *your own* predictions (Minecraft model).
  - The chunk revision orders *everyone's* edits.
- With lightyear 0.31, block edits are not per-tick predicted components. They suit a reliable ordered message channel plus this lightweight seq/ack scheme better than lightyear's input-rollback prediction. Confirm this against the `netcode-prediction` skill and any ADR before implementing.
- Per AGENTS.md invariant 6, a new message requires `PROTOCOL_VERSION` + 1, a changelog entry and a golden test. A new channel also requires an ADR.

### Gaps
- I did not obtain wiki.vg's full protocol text for "Player Action / Use Item On" sequence semantics, or Mojang's exact server-side handling of out-of-order sequences.
- I found no public source for Veloren's server-side block-edit validation.

## 5. Remesh latency after an edit

### Takeaway
To make an edit feel instant, remesh the edited chunk, plus each neighbour whose border the edited block touches, at **highest priority** in the same frame or the next. Do not queue them behind streaming work. Neighbours must be rebuilt in the same batch as the edited chunk, or border holes appear.

### Cited Findings
- Minecraft's client has a video setting enum `PrioritizeChunkUpdates { NONE, PLAYER_AFFECTED, NEARBY }`, present in 1.18.2 and 1.21.x. It is the in-game "Chunk Builder" option. Player-affected section rebuilds can be done on the main thread, so edits show immediately. The javadoc only lists the constants; their behaviour is not described there. [1.21.x javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/client/PrioritizeChunkUpdates.html), [1.18.2 javadoc](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.18.2/net/minecraft/client/PrioritizeChunkUpdates.html)
- If face culling spans chunk borders, the neighbouring chunk must be rebuilt whenever a block next to its edge changes. [r/VoxelGameDev](https://redlib.hbubli.cc/r/VoxelGameDev/comments/1ct8hos/my_voxel_development_journey_somebody_help_me/l4b59in)
- A developer saw holes after breaking a border block. Marking the neighbour dirty did not fully fix it while updates ran on different threads, so the edited chunk and its neighbours must be swapped in together. [jMonkeyEngine forum](https://hub.jmonkeyengine.org/t/mesh-vertex-optimization-problem/32882)
- Godot Voxel Tools spreads main-thread work under a per-frame time budget. [Source](https://voxel-tools.readthedocs.io/en/latest/performance/)
- Every thread handoff in a meshing pipeline adds latency. [r/VoxelGameDev](https://nyc1.lr.ggtyler.dev/r/VoxelGameDev/comments/1g4k6zb/meshing_chunks_when_neighbour_voxels_arent_known)
- bevy_voxel_world `set_voxel` queues the affected chunk for remeshing on its multithreaded mesher. [Source](https://github.com/dtaralla/bevy_voxel_world)

### Inferences
**Which chunks to remesh.** Mark the edited chunk dirty, plus the neighbour chunk for each local axis where the edited block's local coordinate is 0 or 31 (for 32³ chunks):
- A face-adjacent edit dirties up to 3 neighbours (at a corner).
- AO is per-vertex and samples diagonal neighbours, so this repo's mesher (34³ padded border with AO) needs up to 7 neighbours at a corner: edge and corner-diagonal chunks too.
- The `voxel-chunk-work` skill in this repo already covers remeshing the neighbours.

**Two-lane queue:**
- Lane 1, "edit" chunks: highest priority. Mesh them synchronously on the main thread if a 32³ greedy mesh fits in about 1–2 ms (measure with a bench), or dispatch them first to the async task pool and poll every frame.
- Lane 2, streaming chunks: budgeted per frame.
- **Swap the meshes of the edited chunk and its neighbours in the same frame**, so you never show a hole for a frame.

**Prediction makes it instant.** Because the client predicts the edit (section 4), the remesh happens before the server round-trip. Perceived latency is meshing time only.

**Dedupe.** Dirty flags absorb multiple edits to the same chunk in one tick into one remesh.

### Gaps
- I found no primary source for Veloren's edit-remesh priority or for Minecraft's exact `PLAYER_AFFECTED` semantics. The descriptions above come from the enum names and common knowledge, not verified code.
- I found no benchmark numbers for 32³ greedy meshing time in Rust. Measure locally (`performance-profiling` skill).

## 6. Block highlight rendering in Bevy 0.20

### Takeaway
Bevy 0.20 has no `Gizmos::cuboid` method. The wireframe-cube method is `gizmos.cube(transform, color)`, and `gizmos.aabb_3d(aabb, transform, color)` also exists. An immediate-mode gizmo drawn each frame at `block + 0.5`, scaled slightly above 1, is the cheapest and cleanest highlight for a prototype. A dedicated wireframe mesh entity or an outline pass is only worth it for stylised looks.

### Cited Findings
- docs.rs for **Bevy 0.20.1** (`bevy_gizmos` 0.20.1) [Source](https://docs.rs/bevy/latest/bevy/gizmos/prelude/struct.Gizmos.html):
  - `pub fn cube(&mut self, transform: impl TransformPoint, color: impl Into<Color>)`, "Draw a wireframe cube in 3D".
  - `pub fn aabb_3d(&mut self, aabb: impl Into<Aabb3d>, transform: impl TransformPoint, color: impl Into<Color>)`, "Draw a wireframe aabb in 3D".
  - No `cuboid` method appeared in the portion read. There is `rounded_cuboid` with `.edge_radius()` and `.arc_resolution()`.
  - Gizmos are immediate-mode: they render only for the frames or ticks in which they are drawn.
- The official 3D gizmos example uses `gizmos.cube(Transform::from_translation(Vec3::Y * 0.5).with_scale(Vec3::splat(1.25)), BLACK)`. Older versions used `gizmos.cuboid(...)` with the same arguments, so `cuboid` was renamed to `cube`. [bevy.org example](https://bevy.org/examples/gizmos/3d-gizmos/), [older example](https://docs.rs/bevy/0.14.0-rc.2/src/3d_gizmos/3d_gizmos.rs.html)
- An earlier Bevy PR changed `Gizmos::cuboid` to take `impl TransformPoint` instead of separate translation, rotation and scale. [PR #8468](https://github.com/bevyengine/bevy/pull/8468)

### Inferences
Prototype system on the client:
```rust
fn draw_target(mut gizmos: Gizmos, target: Res<TargetedBlock>) {
    if let Some(hit) = target.0 {
        let c = hit.block.as_vec3() + Vec3::splat(0.5);
        gizmos.cube(Transform::from_translation(c).with_scale(Vec3::splat(1.004)), Color::BLACK);
    }
}
```
- Scale slightly above 1 (e.g. 1.002–1.01) to avoid z-fighting with the terrain faces.
- Optionally draw the targeted face as a thin `rect` (using the face normal) to show where a block will be placed.
- Gizmos need the `bevy_gizmos` feature (and its render integration) on the **client only**. The server must not enable rendering features (AGENTS.md).
- A gizmo draws thin lines with a configurable width. To match the toon style with thick black outlines, consider either:
  - a dedicated cube-edge mesh entity (12 thin boxes) using the toon or unlit material, which can then be shown, hidden and moved; or
  - reusing the post-process outline from the `toon-rendering` skill.
  Both cost one entity and a transform update per frame, which is negligible.
- Raycast cadence: run the targeting raycast once per frame in `Update` on the client (cheap: at most about 3×reach/1 cells, i.e. ~20 voxel lookups). Store it in a `TargetedBlock` resource used by both the highlight and the input-to-intent systems.

### Gaps
- I did not verify the exact `GizmoConfig` fields in 0.20 (`line.width`, `depth_bias`, line joints) or the retained `GizmoAsset` API. Only part of the docs page was read.
- I found no measured cost comparison between gizmos, a wireframe mesh and an outline pass. For a single cube, all three are negligible.
