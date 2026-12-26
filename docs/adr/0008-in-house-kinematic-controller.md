---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Local playable voxel loop.md`)
---

# ADR-0008: In-house kinematic character controller, without a physics engine

> Direction approved by the owner on 2026-12-07. Accepted on 2026-12-23.

## Context and problem statement

The player must walk, jump and slide along the walls of a world of cubes, with logic predicted by the client and replayed by the server (ADR 0002, INV-05). Before writing the movement, we must decide whether it relies on a physics engine from the Bevy ecosystem or on a hand-written controller in `game_sim`.

## Decision drivers

- Determinism and rollback cost: the state to replay must be small and exact.
- Cost of a world edit: a broken cell must count from the next tick.
- Compatibility with the fixed point of ADR 0007.
- Independence from Bevy version upgrades.
- Simplicity for a solo developer.

## Considered options

1. **In-house kinematic controller in `game_sim`, axis-by-axis AABB sweep (Minecraft method).**
2. avian 0.8 (kinematic `move_and_slide`, feature `enhanced-determinism`).
3. bevy-tnua 0.33 on avian or bevy_rapier (floating, dynamic controller).
4. bevy_ahoy (built on avian's `move_and_slide`).

Versions noted on 2026-12-07 in the report, not re-checked on crates.io.

## Decision

Chosen option: **1, in-house kinematic controller**.

- The player is an AABB (0.6 × 1.8 × 0.6 block) in fixed point (ADR 0007). On each tick: `delta = vel`, collect the solid blocks in the AABB extended by the delta (loops over integer ranges, never a `HashMap`), reduce the delta on Y, then on the dominant horizontal axis, then on the other. Each axis is tested over the whole distance: no tunnelling, no sub-steps.
- Only the blocked component of the velocity is zeroed (natural sliding). Overlap on the other axes is **strict** (`a.min < b.max && a.max > b.min`).
- Gravity applies even on the ground; `on_ground = hit_y && dy_original < 0`.
- **Entity in an unloaded chunk = frozen**: the simulation's world accessor returns `Option<BlockId>` (`None` = unknown, never air). If a cell of the collected area is unknown, the tick does not move the entity. *(Precision of 2026-12-09, ADR 0026 amendment: the frozen tick also zeroes the velocity, position and movement state unchanged, so the next input can move away at once; and a cell outside the world is solid, a border wall, never unknown.)*
- **No physics engine** in the predicted or authoritative state. avian remains possible later **on the client side only**, for cosmetics (debris), never in the predicted state.
- Input semantics (`MoveInput` from `game_protocol`, `yaw: u16`, `buttons: u8`): jump is sent **held**, and the simulation derives the edge by comparing with the `prev_buttons` stored in the state. Coyote time and jump buffer are counters of the replayed state, never timers or `Local<T>`.

> Summary: in the context of a world of cubes with predicted and replayed movement, facing the cost of per-chunk colliders and of rolling back a whole physics world, we choose an in-house kinematic controller with a per-axis sweep to get a minimal (`SimPos`, `SimVel`, `MoveState`) and exact state to replay, accepting that we write entity pushing, moving platforms and mounts by hand.

### Consequences

- Positive: the controller reads the chunks' palette directly; an edit counts from the next tick; nothing to rebuild.
- Positive: no physics dependency to track during a Bevy upgrade.
- Negative: entity pushing, moving platforms, mounts and auto-step will be written by hand. No step-up for now (dead code with full cubes); to be decided after playing.
- Negative: the client freezes while a chunk arrives, then receives a correction.
- Code: `move_aabb` and `step_player` are pure functions of `game_sim`, testable without Bevy; the simulation world is a `BTreeMap<ChunkPos, ChunkStorage>` (deterministic order).

### Confirmation

- Pure tests of `move_aabb`: exact fall onto the ground, sliding along a wall, corner, ceiling, no tunnelling at terminal velocity, chunk boundary in negative coordinates, `(max − 1) >> 12` bound, freezing in a missing chunk.
- `cargo xtask deps-check` and review: no avian, rapier or tnua in `game_sim`, `game_server` or the predicted state.
- To be called into question if the game needs many non-cubic shapes (slopes, half blocks) or entity-to-entity physics that the controller cannot cover simply.

## Pros and cons of the options

### 1. In-house controller
- Pro: proven method of voxel games (Minecraft, Luanti), exact in fixed point, minimal rollback state.
- Con: advanced physics features to write ourselves.

### 2. avian
- Pro: ready-to-use `move_and_slide`, Bevy ecosystem.
- Con: per-chunk colliders to rebuild on every edit; rollback of the whole physics world (solver, contact caches); its README still files "true cross-platform determinism" under future work; waiting for a compatible version at every Bevy upgrade.

### 3. bevy-tnua
- Pro: rich controller (jump, slopes, crouch).
- Con: floating, dynamic controller; its README mentions neither networking, nor rollback, nor determinism; same costs as avian underneath.

### 4. bevy_ahoy
- Pro: kinematic controller on top of avian.
- Con: no published compatibility line for Bevy 0.20; inherits avian's costs.

## Amendment (2026-12-19): step-up and ground snap

Decided by the owner on 2026-12-19, after playing slabs and stairs (B3) and the research
`reports/Automatic step up.md` (Minecraft 1.21 and earlier, Luanti, Vintage Story,
Source, Quake 3, Rapier, Jolt). Replaces the open point "auto-step of a whole block or nothing".

- **Step-up**, a pure pass of `step_player` after the plain move, run only when the player
  walks (not flying, not noclipping), was on the ground at the start of the tick, did not jump
  this tick, and the plain move was stopped on X or Z. Sneaking steps as usual.
- **Candidates are the tops of the collision boxes** near the move, between the feet
  (excluded) and `STEP_HEIGHT` above them, **9/16 block** (2,304 units; the owner's choice:
  slabs and stairs, plus a thin layer on a slab, never a full block), tried lowest first with
  the same Y-then-horizontal sweep: the first whose horizontal distance (squared, integer)
  is strictly greater than the plain move's is kept, its feet exactly on that top (no epsilon,
  no step-down pass). A candidate is refused when a ceiling shortens its rise, when nothing
  supports its feet at the end, or when it would pass over a **connected block** (fences and
  walls are never a step, the owner's choice: from a slab beside one, as from the ground, one
  jumps), and when a cell it reads is not loaded (the plain move stands: unknown is never air,
  and a non-stepping tick is unchanged). After a step the player is on the ground, its
  vertical velocity zero.
- **Ground snap going down** (a separate step, the owner's choice): walking off a slab or a
  stair, a player who was on the ground and did not jump follows the ground down by at most
  `STEP_HEIGHT` instead of falling (at 30 Hz half a block takes about six ticks, longer than
  coyote time).
- **The eye** is smoothed on the client only (a lag that catches up, its parameters in
  `client.ron`); the simulation and the server's reach checks use the unsmoothed position.
- **Network**: no byte changes and no field is added (`MoveState` unchanged); the simulation's
  meaning does, so it is a protocol change, folded into the unreleased v14 (changelog entry).
  The step is inside the shared simulation: prediction, rollback and the server run it alike.
- **Cost** (ADR 0029): only on ticks where a grounded walker is blocked, one more row of cells
  and a few sweeps; nothing grows with the loaded world.

## Amendment (2026-12-22): swimming

Water step W6 (ADR 0047). A third branch of `step_player`, beside fly and walk
(`physics/swim.rs`), for a body that neither flies nor climbs and whose box is in a fluid.

- **Contact**: `fluid_contact` reads the fluid layer of the cells the box overlaps and keeps the
  highest surface (the cell's own shape is ignored, as in Minecraft); the current is the levels'
  slope at the body's middle column. The simulation reads levels, it never computes a flow. A
  fluid in an unloaded chunk freezes the body, as an unknown solid does. So does one under an
  unloaded chunk (2026-12-23): the cell above decides how high it stands.
- **Speeds are data** (`FluidMotion`): terminal speeds and half-lives, in units free of the tick
  rate. Each tick keeps `2^(-1000 / (30 x half_life))` of the difference to the aimed speed,
  rounded towards it. It is Minecraft's acceleration under drag, but the authored speed is
  reached exactly: accelerations of 9 units would have been off by 5%, so no finer velocity unit
  is needed.
- **Input**: JUMP rises, SNEAK sinks (the same effort plus the weight), sprinting sideways keeps
  the depth. Standing in at most 0.4 block of fluid, JUMP is the ordinary jump.
- **Leaving**: pushing against something that would be free, and dry, 0.6 block higher throws the
  body up at 819 units per tick (Minecraft's 0.3 block per tick), which lands it on a full block
  beside a source.
- **Network**: no field added (`MoveState` unchanged): the state is derived from the world each
  tick. Folded into the unreleased v14 with the fluids. A fluid change a client applies late
  costs one correction, like a block's.
- Not here: breath, damage and the fall reset (server data until health exists), the horizontal
  pose and its smaller box (W10).

## Amendment (2026-12-24): the box, the step and the speeds are a body's

ADR 0055 (Proposed), bodies steps 2 and 3. The dimensions and speeds of this ADR are no longer
constants every caller reads: they are the values of the engine's own body
(`game_sim::BodyMotion::DEFAULT`), which the movement functions take as a parameter and every other
reader asks of the `Bodies` resource. Their values, and how the ordinary player moves, are
unchanged (`tests/golden_trajectory.rs`, `tests/golden_movement_rules.rs`).

## Amendment (2026-12-25): ramps; status Proposed

Asked by the owner on 2026-12-25 (audit 2, COMPOSANTS-13), after `reports/Block signals slopes and
models.md`. The shape itself is in ADR 0034's amendment of the same day.

- **A ramp is a height, not a plane with a normal.** A box rests on it at the height under its
  highest contact corner, `low + ceil(t * rise / 4096)`, `t` being how far along the rise that corner
  is; a move up it stops at `floor((y - low) * 4096 / rise)`. The two agree exactly, in integers, so a
  body resting on a ramp is never found inside it (proptest). The per-axis sweep is unchanged: a ramp
  is one more thing that shortens a move along an axis.
- **Climbing** (`climb`, beside `step_up`): a move stopped sideways beside a ramp is made again from
  the height of each ramp on its way, as much higher as it goes up that ramp (the steepest rises a
  block in a block), and from each top of a box or a ramp a step may reach; the farthest is kept, the lowest of
  equals, then set down on what is under it. A body walks up a ramp as fast as on the flat, counted
  along the floor, whatever its step height. A ceiling shortens the climb where it refuses a step. With nothing under it once
  past a ramp, the body falls on from where its fall had brought it; the edge guard refuses that.
- **From the air** a ramp also takes the body that comes to it, else each jump up a slope would end
  against it. What still rises goes on rising, and what falls on a bouncy ramp bounces; never on the
  tick it jumps, nor while climbing, swimming, flying or without collisions.
- **Going down**, the ground snap reaches as far as the body went sideways, on the same tick.
- **Nothing slides.** A body at rest on a ramp stays there: its friction is its block's surface.
- **What does not change:** with no ramp in the swept region the old path runs, `step_up` included:
  the recorded trajectories are the same.
- **Cost** (ADR 0029): a list that stays empty without ramps; near one, a few sweeps on the ticks a
  body is stopped by it.

Rejected: small steps in the place of a ramp (one shape of 16 boxes a cell, and a view that shakes);
a general convex collider (normals and rounding, hard to keep equal on every machine).

## Open points and references

- Contradictory `MoveInput` combinations (FORWARD + BACK, LEFT + RIGHT, SPRINT + CROUCH): rule to set and test in `step_player`. Proposal: opposite axes cancel out, CROUCH takes precedence over SPRINT. Bit 7 is masked (`MoveInput::ALL_BUTTONS`) before any edge computation.
- Integer dimensions of the AABB: 0.6 block is 2,457.6 units, not representable. Proposal: half-width 1,229 u (width 2,458 u), height 1.8 block ≈ 7,373 u, fixed as `game_sim` constants.
- lightyear 0.31 input API (missing tick, redundancy): **not verified**, may change the shape of `MoveInput`.
- Report `reports/Local playable voxel loop.md`; mcpk.wiki *Collisions* and *Vertical Movement Formulas*; TrueCraft wiki *Entity Movement And Physics*; Luanti `collision.cpp`; Veloren `phys/mod.rs`; READMEs of bevy-tnua and avian.
