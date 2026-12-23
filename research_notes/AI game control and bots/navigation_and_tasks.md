# Navigation and task execution for an automated player

Research date: 2026-12-22, on branch `tools/ai-control` (commit 92808d2a). Nothing was compiled or run: everything about this repository was read in its sources. Numbers marked **(hand)** were computed by hand from the constants of `player.rs`; confirm them with a `step_player` test before relying on them. External sources were read through a summarising fetch tool, so constants quoted from them should be re-checked at the link before being copied into an ADR. Baritone is LGPL: only its ideas are described here.

Local paths are relative to `D:/Developpment/voxel-mmo/.claude/worktrees/ai-control/`.

**Overall recommendation**

1. A new pure crate (working name `game_agent`: no rendering, no networking, no I/O), used by `game_client` now and by `game_bots` later. Output each tick: a `MoveInput`, a look (yaw, pitch) and at most one `Edit`.
2. Hybrid planner: a hand-written, budgeted, resumable A* over **stands** (cell column + exact floor height). It only *proposes* edges; every edge that is not plain flat ground is *proved* by rolling the real `game_sim::step_player` forward with the real follower.
3. The follower re-proves the next few edges as it goes, so changed blocks are noticed without a change feed.
4. One body-owning task at a time, a tick-driven state machine that always ends in exactly one typed outcome.

## Movement capabilities to model

### Takeaway
The body is 0.6 × 1.8 blocks, walks up 9/16 block without jumping, jumps about 1.29 blocks, and is affected by per-block data (slip, speed, jump, bounce, climb, drag, carry, lift, fluids). The data-driven part is large enough that a second, hand-written move model would drift from the simulation.

### Cited Findings

**Units and body**
- 30 ticks per second; positions in 1/4096 block, velocities in 1/4096 block per tick — [lib.rs:51](crates/game_sim/src/lib.rs), [player.rs:4](crates/game_sim/src/physics/player.rs)
- Half width 1229 units (0.6 block wide), height 7373 units (1.8 blocks) — [player.rs:43-45](crates/game_sim/src/physics/player.rs). The box is the same whatever the buttons: `player_aabb` takes only the feet — [player.rs:235](crates/game_sim/src/physics/player.rs)
- Eye 6636 units (1.62 blocks) above the feet — [edit.rs:25](crates/game_sim/src/edit.rs)

**Walking**

| Mode | Top speed (doc comments) | Ticks per block **(hand)** | Source |
|---|---|---|---|
| Walk | 588 units/tick, 4.31 m/s | 7.0 | [player.rs:53-55](crates/game_sim/src/physics/player.rs) |
| Sprint | 763 units/tick, 5.59 m/s | 5.4 | [player.rs:56-57](crates/game_sim/src/physics/player.rs) |
| Sneak | 175 units/tick, 1.28 m/s | 23 | [player.rs:58-59](crates/game_sim/src/physics/player.rs) |

- Ground momentum kept per tick 0.668, air 0.939; air acceleration 36 units/tick² — [player.rs:48-62](crates/game_sim/src/physics/player.rs)
- SNEAK wins over SPRINT; diagonal input is not faster — [player.rs:242](crates/game_sim/src/physics/player.rs), [player.rs:704](crates/game_sim/src/physics/player.rs)
- `step_player` has no "sneaking stops at an edge" rule: sneaking only changes acceleration, bounce, climb, drag, carry and lift behaviour — [player.rs:281-548](crates/game_sim/src/physics/player.rs)

**Step up and ground snap**
- `STEP_HEIGHT` = 9/16 block, "never a full block"; needs: on the ground at the start of the tick, not jumping, not flying, not climbing — [player.rs:83-86](crates/game_sim/src/physics/player.rs), [player.rs:451-466](crates/game_sim/src/physics/player.rs)
- Candidates are the tops of collision boxes, lowest first; refused under a ceiling, without support at the end, over a **connected or branching** block, or when a cell it reads is unloaded — [collision.rs:171-290](crates/game_sim/src/physics/collision.rs)
- Going down, the walker follows the ground by up to the same height instead of falling — [player.rs:467-496](crates/game_sim/src/physics/player.rs)

**Jumping**
- Jump velocity 1138, gravity 126, vertical drag 0.9866; real apex about 1.29 blocks — [player.rs:63-68](crates/game_sim/src/physics/player.rs); a test pins it between 1.1 and 2 blocks — [player/tests.rs:177](crates/game_sim/src/physics/player/tests.rs)
- A jump fires on the press edge only: holding JUMP never jumps again — [player.rs:249-251](crates/game_sim/src/physics/player.rs). Coyote time 3 ticks, jump buffer 4 ticks — [player.rs:79-82](crates/game_sim/src/physics/player.rs)
- A walker stopped by a full-block step can jump from contact and land on it — test `jump_clears_a_one_block_step`, [player/tests.rs](crates/game_sim/src/physics/player/tests.rs)
- Connected blocks may collide up to 24/16, half a block into the cell above — [collision.rs:359-361](crates/game_sim/src/physics/collision.rs)

**Falling**
- Terminal speed 2 blocks per tick; `move_aabb` sweeps the whole move, no tunnelling — [player.rs:69-71](crates/game_sim/src/physics/player.rs), [collision.rs:39-41](crates/game_sim/src/physics/collision.rs)
- No fall damage exists today ("there is none yet") — comment in [slime_block.ron:4](content/mossholm_survival/blocks/slime_block.ron); fluid damage is authored but "acts once health and fire exist" — [lava.ron](content/mossholm_survival/blocks/lava.ron)

**Surfaces (ADR 0051)**
- Per state: slip 600-990, speed 0-2000 and jump 0-2000 (thousandths), bounce 0-100 %, sprint allowed or not — [surface.rs:6-44](crates/game_voxel/src/surface.rs)
- Read under the middle of the body, in the feet cell then half a block lower — [physics/surface.rs:38-66](crates/game_sim/src/physics/surface.rs)
- Drag (speed, fall, rise, jump, sprint), carry (moving floor), lift (push, reach up to 16 cells) — [motion.rs:19-96](crates/game_voxel/src/motion.rs)

**Climbing**
- With the feet in a climbable cell: up with JUMP or by walking into something (each if the block allows it), down at the block's speed, SNEAK uses `sneak_down` (0 holds). Default 2.35 blocks/s up, 3 down, 3 sideways — [player.rs:264-268](crates/game_sim/src/physics/player.rs), [surface.rs:104-113](crates/game_voxel/src/surface.rs)
- Climbing wins over swimming; no step-up, snap or coyote time while climbing — [player.rs:365-374](crates/game_sim/src/physics/player.rs), [DESIGN.md, Climbing](crates/game_sim/DESIGN.md)

**Swimming (ADR 0047)**
- In fluid no deeper than 0.4 block on the ground, JUMP is the ordinary jump; deeper, JUMP rises and SNEAK sinks; sprinting sideways keeps the depth — [swim.rs:20-28 and 179-186](crates/game_sim/src/physics/swim.rs)
- Shipped water: swim 2, sprint 4, rise 3.5, sink 0.5, current 1.4 blocks/s — [water.ron](content/mossholm_survival/blocks/water.ron)
- Pushing against a ledge throws the swimmer up; the test climbs a ledge flush with the top of the surface cell and fails one block higher — `a_swimmer_climbs_out_on_a_ledge`, [swim/tests.rs](crates/game_sim/src/physics/swim/tests.rs)

**Flying**
- Only with `MoveInput::FLY` held **and** the server-granted ability; collisions stay on, landing does not leave flight; base 10.9 m/s, sprint 21.8 m/s, vertical 7.5 m/s — [player.rs:93-104](crates/game_sim/src/physics/player.rs), [ADR 0026](docs/adr/0026-server-granted-fly-mode.md)

**Unknown cells**
- A move touching an unloaded cell freezes the body: position kept, velocity zeroed. Outside the world is a solid wall, never unknown — [player.rs:259-261](crates/game_sim/src/physics/player.rs), [collision.rs:128-135](crates/game_sim/src/physics/collision.rs)

**Heading**
- Yaw 0 faces −Z, forward is `(-sin, -cos)` — [player.rs:693-708](crates/game_sim/src/physics/player.rs). The table uses `yaw >> 4`, 4096 headings, 0.088° each — [trig.rs:10-42](crates/game_sim/src/physics/trig.rs)

### Inferences

Hand-integrated jump, full sprint or full walk before take-off, ordinary ground **(hand)**:

| Quantity | Value |
|---|---|
| Apex | 5,295 units, 1.293 blocks, at tick 9 |
| Ticks above a floor one block higher | ticks 5 to 13; lands on tick 14 |
| Lands on the same level | tick 19 |
| Travel available before landing, sprint | 12,485 units, 3.05 blocks |
| Travel available before landing, walk | 10,584 units, 2.58 blocks |
| Travel needed to clear a 3-block gap, same level | 9,832 units |
| Margin on a 3-block gap | sprint about 0.65 block; walk about 0.18 block (about one tick) |

- Allow gaps of 1 to 3 blocks sprinting and 1 to 2 walking. A 4-block gap is out of reach without coyote time (it needs about 13,930 units). With one block of rise, plan at most a 2-block gap.
- Highest top a jump can reach is about 20/16 block above the feet, so a 24/16 connected block is a wall from the floor but not from a half-height block beside it.
- A jump needs about 3.09 blocks free above the floor to reach its full apex. Three free cells are still enough to rise one block (the head bumps, the feet reach 1.2).
- Stopping distance after releasing the keys: about 0.29 block walking, 0.37 sprinting, about 2 blocks on the slipperiest legal floor. Slow down before a drop, a placement or a precise stop.
- The heading step costs under 0.01 block of sideways error over 10 blocks: ignore it.
- Never plan "sneak over the edge to place a block": nothing holds the body.
- `AIR_ACCEL`'s comment gives a top air speed of about 535 units/tick; the constants give about 575 to 590 **(hand)**. Minor doc point for the caller to check.

### Gaps
- No test pins the horizontal reach of a jump. The table above needs one.
- `motion_at` (drag, carry, lift) is not re-exported by `game_sim` ([lib.rs:35-49](crates/game_sim/src/lib.rs)); the planner does not need it if edges are proved by `step_player`.

## Algorithms: planning, following, replanning

### Takeaway
Use A* over stands with a node budget and a partial result, sliced across ticks. Known voxel bots agree on this shape; their reported failures come from two places: a move model that disagrees with the physics, and states where nothing is moving but no failure is raised.

### Cited Findings

**Baritone (LGPL, ideas only)**
- Modified A*. Stops at the goal, on time-out, or when the best node has hit the edge of loaded chunks more than 50 times; an unfinished search returns a segment ending at least 5 blocks from the start, picked among best nodes for increasing cost coefficients — [FEATURES.md](https://raw.githubusercontent.com/cabaletta/baritone/master/FEATURES.md)
- Ignores improvements under 0.01 tick; makes backtracking over the current segment cheaper while computing the next — [FEATURES.md](https://raw.githubusercontent.com/cabaletta/baritone/master/FEATURES.md)
- Default fall limit 3 blocks onto solid ground; gaps of 1 to 3 blocks sprint-jumped — [FEATURES.md](https://raw.githubusercontent.com/cabaletta/baritone/master/FEATURES.md)
- The executor cancels when more than 2 blocks off the path for 200 ticks or more than 3 blocks at once; when a move takes longer than its **original** estimate plus a time-out; when a cost in the lookahead becomes infinite. It pauses, not cancels, when the next cell is unloaded — [PathExecutor.java](https://raw.githubusercontent.com/cabaletta/baritone/master/src/main/java/baritone/pathing/path/PathExecutor.java)

**mineflayer-pathfinder**
- Budgets: 5000 ms in total, 40 ms per tick; statuses `success`, `partial`, `timeout`, `noPath` — [readme](https://raw.githubusercontent.com/PrismarineJS/mineflayer-pathfinder/master/readme.md)
- Resets the path when a block near it changes, when a chunk next to a visited one loads, on dig or place errors, and when no node is reached for 3500 ms (`stuck`). Arrival tolerance 0.35 block — [index.js](https://raw.githubusercontent.com/PrismarineJS/mineflayer-pathfinder/master/index.js)
- The follower picks walk, sprint or jump by **simulating the physics**: up to 200 ticks for a straight line, 20 for a jump — [physics.js](https://raw.githubusercontent.com/PrismarineJS/mineflayer-pathfinder/master/lib/physics.js)
- Cannot use climbable blocks; gate opening is "Unreliable and known to be buggy"; an immediate stop can leave the bot in mid-air — [readme](https://raw.githubusercontent.com/PrismarineJS/mineflayer-pathfinder/master/readme.md)
- Reported failure, open since 2021: blocked by an unbreakable block, it hangs with no error, no event and no time-out — [issue 222](https://github.com/PrismarineJS/mineflayer-pathfinder/issues/222)

**Azalea (Rust, MIT, 0.17.0 of 2026-12-13)** — [crates.io](https://crates.io/api/v1/crates/azalea)
- Baritone-style coefficients `[1.5, 2, 2.5, 3, 4, 5, 15]`; a path carries `is_partial`; the budget is a time **or a node count**, the latter documented as useful in tests — [astar/mod.rs](https://docs.rs/crate/azalea/latest/source/src/pathfinder/astar/mod.rs)
- Searches on Bevy's compute pool, polled each frame; a goto counter drops results that arrive after a newer request; a new path is joined only if it continues the old one — [pathfinder/mod.rs](https://azalea.rs/src/azalea/pathfinder/mod.rs.html)
- Time-out of 40 ticks per node (100 in simulated mode), counted in ticks "to make our timeouts more consistent"; patches the next 20 nodes at most; recalculates a partial path at 50 and under 5 remaining nodes — [execute/mod.rs](https://docs.rs/crate/azalea/latest/source/src/pathfinder/execute/mod.rs)
- An optional executor simulates up to 20 nodes ahead to smooth paths and sprint-jump "without failing jumps", at a cost: "more expensive and potentially less stable" — [execute/simulation.rs](https://docs.rs/crate/azalea/latest/source/src/pathfinder/execute/simulation.rs)
- A headless simulation world exists to test that moves are possible — [simulation.rs](https://azalea.rs/src/azalea/pathfinder/simulation.rs.html)

**Luanti**
- `core.find_path(pos1, pos2, searchdistance, max_jump, max_drop, algorithm)`: A* or Dijkstra inside a cuboid, `nil` on any failure, whole-block jump and drop limits — [core reference](https://api.luanti.org/core-namespace-reference/)

**Recast**
- Rasterises triangles into voxels, removes unwalkable ones, builds a polygon mesh; the agent is a radius, a height, a maximum slope and a maximum step; tiled meshes can be re-baked; zlib licence — [introduction](https://recastnav.com/md_Docs_2__1__Introduction.html), [README](https://raw.githubusercontent.com/recastnavigation/recastnavigation/main/README.md)

**Rust crates**

| Crate | Version | Licence | Fit |
|---|---|---|---|
| `pathfinding` | 4.17.0, 2026-11-30 | Apache-2.0/MIT | `astar` returns `Option<(Vec<N>, C)>`; no documented node limit, partial result or resume — [crates.io](https://crates.io/api/v1/crates/pathfinding), [docs](https://docs.rs/pathfinding/latest/pathfinding/directed/astar/fn.astar.html) |
| `bevy_northstar` | 0.8.0, 2026-10-29 | MIT | Hierarchical grid plugin tied to a Bevy version (0.5.0 targeted Bevy 0.17) — [crates.io](https://crates.io/api/v1/crates/bevy_northstar), [docs](https://docs.rs/crate/bevy_northstar/0.5.0) |

**This repository**
- Chunks are `Arc`s in a `BTreeMap`; cloning a `VoxelWorld` shares them until an edit — [world.rs:17-45](crates/game_sim/src/world.rs)
- Nothing may block the client's frame — [game_client/AGENTS.md, The frame](crates/game_client/AGENTS.md)
- Movement input must be written in the `WriteMoveInput` set, in `FixedPreUpdate`, and not during a rollback — [game_net/input.rs:46-50](crates/game_net/src/input.rs), [control.rs:259-270](crates/game_client/src/player/control.rs)

### Inferences

**Node.** `Stand { x, z, feet_y }`, the body centred on a cell column with its feet exactly on a collision top, plus a mode (`Ground`, `Climb`, `Swim`; `Fly` later). A cell alone is not enough: half-height blocks, thin covers and 24/16 tops give several floors per cell. Build it with the shared functions only: `collision_in` and `rising_cells` for the tops, `overlaps_solid(player_aabb(feet))` for free room, `climbs_at`, `fluid_contact`. Limitation to accept: a place where the body fits only off-centre is not a node.

**Edges: propose, then prove.**
- Propose from geometry: 4 straight and 4 diagonal neighbours; rise up to about 20/16; drop up to a configured limit; straight gap jumps up to 3 cells; climb up and down; swim; leave the fluid.
- *Plain* edges (equal heights, ordinary surface at both ends, a clear `move_aabb` sweep) are accepted at once with a table cost.
- Every other edge is proved by a rollout: `step_player` driven by the follower itself, from a body at rest on the start stand, until it stands within tolerance of the end stand or runs out of ticks. Its cost is the measured tick count.
- Why this matters here: a stepped block one block high has its centre stand 16/16 up, yet it is walked without a jump from its low side (two 8/16 steps) and needs a jump from its high side. A height-difference rule gets one of the two wrong; the rollout gets both right.

**Cost.** In ticks. Heuristic: octile distance at sprint speed plus climb or fall ticks. It is not strictly admissible, since a floor may double the speed or carry the body; accept slightly longer paths. Add configurable penalties for fluids, long drops and slippery floors beside drops.

**Search result.** Four distinct outcomes:

| Result | Meaning | Reaction |
|---|---|---|
| `Found` | Goal reached | Follow |
| `Partial(UnknownEdge)` | Best route leaves the loaded area | Follow the segment, search again near its end |
| `Partial(Budget)` | Budget spent | Follow only if it gains at least 5 blocks, else fail |
| `NoPath` | Everything reachable explored, no unknown cell met | Fail at once |

**Budget and slicing.** Write the A* by hand (binary heap plus map, small): neither crate offers a budget with a partial result, or resumption. `Search::advance(&world, &registry, budget)` counts work in expanded nodes and rollout ticks, not milliseconds, so the same inputs give the same path. Slice it on the main thread first: no `'static` snapshot, no stale task, and bots need no thread pool. Move it to the compute pool (a cloned `VoxelWorld` and an `Arc` of the registry) only if measured too slow.

**Following.** Each tick: face a point slightly ahead on the path, hold FORWARD, sprint only when the next edges are straight and plain, release early before a precise stop. JUMP must be released for a tick between two jumps (press edge). Come to rest before an edge proved from rest when arriving fast could overshoot.

**Replanning.** Re-prove the next 3 to 5 edges on each arrival, and the current one every few ticks. This also catches a refused prediction and moving fluids, without subscribing to block changes. A failed edge is banned for this task, then the search restarts from the current stand.

**Stuck detection**, in ticks, first match wins:
1. The next move would touch an unknown cell: `waiting for terrain`, its own longer time-out. Not stuck.
2. Current edge past its planned ticks × 2 + 20: ban it and replan.
3. More than 1.5 blocks from the path while on the ground: replan.
4. More than N replans (say 5) without the remaining cost falling: fail with `Stuck`.

The numbers are proposals to tune, exposed in the config layer (INV-22).

**Why not a navmesh.** The world is already voxels, changes at every edit, and moves depend on per-block data. A polygon mesh would need re-baking per edit and still would not describe jumps, climbs or currents. Reconsider hierarchical search only for journeys well beyond the loaded area.

### Gaps
- Minecraft's own mob navigation: no primary source found for node limits or recomputation. Bug reports point to a link between follow range and search distance, unconfirmed. Not relied on.
- `bevy_northstar` 0.8.0's Bevy version was not verified.
- No specific Baritone issue about partial blocks or climbing was confirmed.

## Alternative: search by running the real simulation forward

### Takeaway
Exact and feasible as a **proof of one edge** and for short lookahead; not as the main search. It is the best use of this project's architecture, because the simulation is already a pure deterministic function.

### Cited Findings
- `step_player(&mut PlayerState, MoveInput, &VoxelWorld, &BlockRegistry)` is pure and public; the ECS system only copies components in and out, and a test checks that both agree over 300 ticks — [player.rs:281](crates/game_sim/src/physics/player.rs), [movement.rs:74-92 and 152-158](crates/game_sim/src/physics/movement.rs)
- `PlayerState` is small and `Copy`: position, velocity, `MoveState`, abilities. Everything that influences the next tick is in it — [player.rs:185-232](crates/game_sim/src/physics/player.rs)
- Players do not push each other yet, so no other entity affects the result — [movement.rs:72-73](crates/game_sim/src/physics/movement.rs)
- Each `move_aabb` call allocates a `Vec` of boxes, and one tick may call it several times (climb probe, move, snap, ledge) — [collision.rs:79](crates/game_sim/src/physics/collision.rs), [player.rs:425-507](crates/game_sim/src/physics/player.rs)
- Precedents: the winner of the 2009 Mario AI competition searched with A* over a physics simulation — [Maastricht thesis](https://project.dke.maastrichtuniversity.nl/games/files/bsc/Claessens_Bsc-paper.pdf), [source mirror](https://www.github.com/jumoel/mario-astar-robinbaumgarten) (read through search summaries only); mineflayer and Azalea simulate ahead while following (links above)

### Inferences
- **Accuracy.** Identical to the client's prediction for the same world and state. It can still differ from the server when a chunk or a block change has not arrived, or a prediction is refused: hence the re-proof while following.
- **Why not the whole search.** The state would be position, velocity and timers, and each tick offers many headings and button sets. A 30-block walk is about 200 ticks deep. Stands and edges cut this to a small graph while keeping the exact physics on each edge.
- **Work per edge (hand).** About 7 ticks for a walk, about 19 for a jump.
- **Entry speed.** A rollout from rest does not prove the same edge at full sprint. Prove from rest while planning, then re-prove from the **real** current state just before executing.
- **Abilities.** Copy the player's real `MoveAbilities` into the rollout, and carry the FLY bit: dropping it would make a flying player fall.

### Gaps
- `step_player`'s cost per call has never been measured: `game_sim` has no `benches/` folder and `perf/budgets.json` lists none. Add a bench before fixing budgets.

## Aiming: choosing a face, a yaw and a pitch

### Takeaway
Sample points on the target's selection boxes, quantise the angles first, then re-cast the ray with the quantised angles from the eye. Build the edit from that hit with the client's existing functions, and dry-run placements through `resolve_place`.

### Cited Findings

**Reach**
- Client: closest point of the block's cell within 5 blocks of the eye — [aim.rs:196-201](crates/game_client/src/player/aim.rs), [edit.rs:27-29](crates/game_sim/src/edit.rs). The server allows one block more, from its own position — [game_server/edit.rs:108-110 and 328](crates/game_server/src/edit.rs)
- The server does **not** check line of sight — [game_server/edit.rs:29-37](crates/game_server/src/edit.rs)

**What each edit carries**

| Edit | Needs | Refused when |
|---|---|---|
| `Break` | the cell | unbreakable, air, or a two-part cell (use `BreakPart`) |
| `BreakPart` | cell, face, hit | the hit is not on that face |
| `Place` | aimed cell, face, block, aim (hit, yaw, pitch, sneak) | hit off the face, occupied, no support, a player in the way |
| `Interact` | cell, face, hit, **expected state** | state changed (`Stale`), no transition, a player in the way |

Source: [edit.rs:62-242](crates/game_sim/src/edit.rs), [DESIGN.md, Edits](crates/game_sim/DESIGN.md)

- The hit is in 1/256 of the cell, tolerance 4/256 — [resolve.rs:49-52](crates/game_sim/src/edit/resolve.rs)
- Yaw and pitch only matter to `Place`: the heading quarter gives `facing`, a pitch past 45° gives up or down — [placement.rs:39-50](crates/game_sim/src/placement.rs), [DESIGN.md, Placed state](crates/game_sim/DESIGN.md)
- One accepted edit per 6 ticks (200 ms) per player — [edit.rs:31-32](crates/game_sim/src/edit.rs). A break is a single edit: no mining time exists — [edit.rs:169-194](crates/game_sim/src/edit.rs)

**Reusable code**
- `raycast_cells` (in `game_voxel`) uses only `f32` basic operations and `sqrt`; an unknown cell stops the ray — [raycast.rs:129-195](crates/game_voxel/src/spatial/raycast.rs)
- `break_edit`, `interact_edit` and `place_edit` build an `Edit` from a `RayHit` — [aim.rs:148-194](crates/game_client/src/player/aim.rs)
- `ray_cell` (what a ray meets in a cell) is in the client's terrain module but reads only the world and the registry — [chunks.rs:490-517](crates/game_client/src/terrain/chunks.rs)
- The crosshair ray starts from the **camera**, which in third person is not at the eye — [aim.rs:104-120](crates/game_client/src/player/aim.rs). Pitch range −80° to 60° in orbit view, ±89° in first person — [camera.rs:36-39](crates/game_client/src/player/camera.rs)

### Inferences

**Procedure**, from the eye of the current predicted position:
1. List the target's selection boxes (`selection_in`) and keep the faces turned towards the eye, or the one face asked for.
2. On each, try the centre, then a small grid kept away from the edges.
3. Compute `yaw = atan2(-dx, -dz)` and the pitch, clamp to the first-person range, quantise (yaw to `u16`, pitch to `i16`).
4. Rebuild the direction **from the quantised values** and cast the ray. Accept only if the block, and the face when it matters, are the wanted ones.
5. For `Place`, call `resolve_place` and require the wanted cell and, if asked, the wanted state.
6. Prefer the candidate needing the smallest turn.

- Use the eye ray, not `TargetedBlock`: the camera ray differs in third person. Turn the camera too, so the picture matches what the agent does.
- Keep line of sight mandatory in the agent although the server does not check it. The AI should play as a player can, and the server's comment says a check may come.
- Read `expected` for `Interact` in the tick it is sent.
- "Go and act" must use "a valid aim exists from this stand" as the A* goal test, after a cheap distance test. Walking to "the nearest cell" and then finding the target hidden is a likely cause of silent hangs.
- Plan within 5 blocks, never the server's sixth: that slack is for latency.
- Move `ray_cell` and the three edit builders into the shared crate; the client then calls them there. Small and mechanical.

### Gaps
- No inventory yet: any placeable block can be placed ([control.rs:476-481](crates/game_client/src/player/control.rs)). Item selection must be added to the task when inventories arrive.

## Task model

### Takeaway
One task owns the body. It advances once per simulation tick and ends in exactly one of `Done`, `Failed(reason)`, `TimedOut`, `Cancelled`. The caller polls its state; it never waits on a callback that may not come.

### Cited Findings
- ROS 2 actions separate feedback during execution from one final result, with three terminal states: succeeded, aborted (ended by the server itself), cancelled (on request), and a cancelling state for clean-up — [ROS 2 design](https://design.ros2.org/articles/actions.html)
- mineflayer's hang (issue 222 above) is a run with no terminal event at all.
- An edit's local refusal has a typed reason (`EditError`) — [edit.rs:62-100](crates/game_sim/src/edit.rs). The **server's** refusal does not: `EditResult::Rejected` gives the cell, never why — [protocol edit.rs:176-199](crates/game_protocol/src/edit.rs), [edit_trace.rs:1-8](crates/game_client/src/net/edit_trace.rs)
- An edit may also never be answered (dropped by the per-frame cap; a later ack settles it), or its chunk may be sent again first — [edit_trace.rs:23-43](crates/game_client/src/net/edit_trace.rs)
- `EditTrace` already records these outcomes, but a capacity of 0 turns it off — [edit_trace.rs:83-96](crates/game_client/src/net/edit_trace.rs)
- `predict_edit` returns nothing: a refusal goes only to the trace — [control.rs:533-616](crates/game_client/src/player/control.rs)
- While the pause menu, the console, a text field or the free camera is active, the input sent has no movement button — [input_gate.rs:1-18](crates/game_client/src/player/input_gate.rs), [control.rs:380-416](crates/game_client/src/player/control.rs)
- `game_bots` already has the same shape: `Behaviour::next(feet) -> (MoveInput, Option<(u32, Edit)>)` — [behaviour.rs](crates/game_bots/src/behaviour.rs)

### Inferences

**Interface sketch**

```rust
pub struct Observation<'a> {
    pub tick: Tick,
    pub body: PlayerState,
    pub world: &'a VoxelWorld,
    pub registry: &'a BlockRegistry,
    pub players: &'a [Aabb],
    pub edits: &'a [EditOutcome], // settled since the last tick
}
pub struct Act { pub movement: MoveInput, pub look: Look, pub edit: Option<Edit> }
pub enum Status { Running(Progress), Ended(Outcome) }
pub enum Outcome { Done(Report), Failed(Failure), TimedOut(Progress), Cancelled(Cancel) }
```

**Tasks for the first version**: `GoTo { goal, tolerance }`, `LookAt`, `Break { cell }`, `Place { cell, block, state? }`, `Interact { cell }`, `Stop`. The last three are "go to a stand with a valid aim, aim, act, confirm".

**Failure reasons**

| Reason | When |
|---|---|
| `NoPath` | Reachable area exhausted |
| `SearchBudget` | Budget spent without useful progress |
| `Stuck { at, replans }` | Replan limit without progress |
| `TerrainNotLoaded` | Waited too long on an unknown cell |
| `NoAim` | Reachable, but no face can be hit |
| `Refused(EditError)` | The local rules refuse the edit |
| `RefusedByServer { cell, actual }` | Server refusal, reason unknown |
| `Unanswered` | No answer to the edit |
| `TargetChanged` | The target is no longer what was asked |
| `BodyLost` | No player: disconnected, or not spawned |

**Rules**
- **One task at a time.** Two tasks would fight for one heading and one edit cooldown. A new task while one runs is refused as `Busy`, unless the caller asks to replace it; the old one then ends `Cancelled(Replaced)`. Sequences belong to the AI above.
- **Every task has a deadline in ticks**, by default from the planned cost plus a margin. Paused controls suspend it, with their own limit.
- **An edit is done only when the server accepted it** and the world shows the wanted cell. Prediction alone is not success.
- **Retry only transient causes**: `Cooldown`, `Stale`, a player in the way. At most 3 times.
- **Cancel releases every key on the same tick.** If the body is in the air or a fluid, the report says so. FLY stays set, as today.
- **Already satisfied is `Done`**: breaking a cell that is already air succeeds with `changed: false`. This makes a repeated request harmless.
- The client needs one new event, `EditSettled { seq, outcome }`, sent where acks are applied ([world_sync.rs:753](crates/game_client/src/net/world_sync.rs)); do not build on the debug trace.

**Failure modes to test first** (`docs/PITFALLS.md`): two starts in one frame; cancel in mid-jump; cancel with an edit unanswered; target broken by someone else on the way; own prediction refused; disconnection mid-task; a rollback during a task; pause during a task; floor removed under the body; goal inside a wall.

### Gaps
- How the AI sends tasks and reads results (debug channel, MCP or other) is outside this scope.

## Where the code should live

### Takeaway
A new crate, because there are two announced users and no existing crate can serve both cleanly. Keep it small: only what `GoTo`, `Break`, `Place` and `Interact` need.

### Cited Findings
- `game_bots` may not depend on `game_client`; both may depend on `game_voxel`, `game_protocol`, `game_content`, `game_sim`, `game_net` — [xtask main.rs:179-242](crates/xtask/src/main.rs)
- `game_sim` holds the predicted simulation: logic that must not be predicted goes elsewhere. Its lints forbid float trigonometry and the wall clock — [game_sim/AGENTS.md](crates/game_sim/AGENTS.md), [clippy.toml](crates/game_sim/clippy.toml)
- `ALLOWED_DEPS` and the table in `AGENTS.md` must agree; a dev-dependency may also use what its allowed crates are built on — [AGENTS.md, Workspace map](AGENTS.md)
- Earlier crates came with an ADR (0010, 0015, 0030) — [docs/adr](docs/adr)
- Each new `-p` and feature combination can cost one more full Bevy build — [AGENTS.md, Working trees](AGENTS.md)
- A bot has no world: it acknowledges chunks without decoding them — [game_bots/AGENTS.md](crates/game_bots/AGENTS.md)

### Inferences

| Option | For | Against |
|---|---|---|
| Module of `game_client` | Fastest start, no ADR | Bots can never use it; a later move is certain; tests build the renderer |
| Module of `game_sim` | No dependency change; next to the physics | Not simulation; compiled into the server; every reader of the predicted core meets it; `atan2` forbidden |
| **New crate `game_agent`** | Both users; pure; own rules and tests; `game_sim` unchanged | One ADR, one row in the table, one crate to maintain |

- Dependencies: `game_voxel`, `game_protocol`, `game_sim`; dev: `game_content` (`test-support`) and `proptest`. Add the crate to the rows of `game_client`, `game_bots` (when it uses it) and `game`.
- Modules: `stand` (nodes), `edge` (propose, prove), `search` (A*), `follow` (controller), `aim`, `task`.
- No Bevy systems inside: the client adapter reads components, calls `task.tick(observation)`, writes `MoveActionState` and turns the camera. The bot adapter fills `BotInput`.
- Client adapter: write inside `WriteMoveInput`, after or instead of `write_move_input`, never during a rollback. Player input should win: any movement key cancels the task with `Cancelled(PlayerTookOver)`.
- Do not build now: flight planning, breaking or bridging as part of a path, hierarchical search, a thread pool, bots with a decoded world.
- Navigating bots later need the client's chunk decoding, and memory for a world each. That cost belongs to a separate profile, so that load tests keep measuring the server.

### Gaps
- Whether `-p game_agent` resolves the same Bevy features as `-p game_sim` was not checked (`cargo tree`, see `AGENTS.md`).

## Testing

### Takeaway
The central property: **every path the planner returns is walked by the real simulation**. It is cheap to state here because the world, the physics and the edit rules are pure functions.

### Cited Findings
- `game_sim`'s tests already build small worlds by hand, use the shipped registry, and run proptests over random cells and inputs — [step.rs:315-360](crates/game_sim/src/physics/player/tests/step.rs), [swim/tests.rs](crates/game_sim/src/physics/swim/tests.rs), [test_support.rs:459](crates/game_content/src/test_support.rs)
- `sim_app` and `test_registry` are private to `game_sim`'s own tests — [lib.rs:15-16](crates/game_sim/src/lib.rs), [test_app.rs](crates/game_sim/src/test_app.rs)
- `game_client` and `game_bots` may run the real server in the same process for end-to-end tests — [xtask main.rs, `DEV_DEP_EXCEPTIONS`](crates/xtask/src/main.rs)
- Azalea tests moves in a simulated world with a node budget instead of a time limit (links above)

### Inferences

**Property tests** (random small worlds: full, half-height, stepped, connected, thin, slippery, climbable, fluid):
1. *Walkable*: following a `Found` path with `step_player` ends within tolerance of the goal, within the planned ticks plus a margin.
2. *Honest nodes*: a body placed on any generated stand does not overlap a solid and stays put with no input.
3. *Same inputs, same path*: also when the budget is cut into different slices.
4. *Always ends*: any task on any world, with random block changes each tick, ends before its deadline.
5. *Aim*: every returned aim, re-cast from its quantised angles, hits the wanted block and face; the edit then passes `try_edit`.
6. *Completeness, small worlds only*: when an exhaustive search over stands with every edge proved finds a path, the planner does not answer `NoPath`. This catches proposals that are too strict.

**Fixed scenarios**: each edge type from both sides (a stepped block above all); gaps of 1 to 4; a three-high ceiling; a connected block from the floor and from a half-height block; a 90° turn on a slippery floor beside a drop; leaving a fluid at both ledge heights; the edge of the loaded area, then the chunk arriving; a goal enclosed by unbreakable blocks (must be `NoPath`, quickly).

**End to end**: the in-process server and one client: go to, break, place, interact, then a refused edit. One real run through the debug channel afterwards, as the owner prefers proof on the real game.

**Bench**: `step_player` on flat ground and in clutter; one search of 30 blocks in rough terrain. Set the node budget from the result.

**Suggested order**: (1) crate, stands, plain edges, search, follower, `GoTo` with property tests 1 to 4; (2) proved edges: steps, jumps, drops, gaps; (3) aim, `Break`, `Place`, `Interact`, `EditSettled`; (4) climbing and swimming; (5) bots, when a navigating profile is wanted.

### Gaps
- Test helpers must be duplicated or exposed behind a `test-support` feature of `game_sim`; not decided here.
- All tolerances, time-outs and budgets above are starting proposals, not measured values.
