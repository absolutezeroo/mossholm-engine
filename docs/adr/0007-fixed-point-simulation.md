---
status: Proposed
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Local playable voxel loop.md`)
---

# ADR-0007: Fixed-point simulation at 1/4096 of a block, without transcendental functions

> Direction approved by the owner on 2026-12-07. Status left at "Proposed": to be moved to "Accepted" after review.

## Context and problem statement

The first playable loop (movement, collisions, jumping) will write the predicted and replayed state of `game_sim` (INV-05). The representation of positions and velocities must be chosen before the first line of code, because it shapes collision, the wire format and determinism across platforms (Windows x64 server, ARM client). ADR 0004 already requires quantised positions that the server simulates as they are, but its example ("1/256 of a block") is too coarse for a 30 Hz simulation. This ADR **refines ADR 0004** and **qualifies ADR 0005**.

## Decision drivers

- Bit-for-bit determinism between the client prediction and the server, whatever the platform.
- Exact collision against whole block faces, without epsilon.
- Equality between the simulated state and the sent state: no false prediction error caused by quantisation.
- Enough precision for per-tick constants (gravity, drag) at 30 Hz (ADR 0002).
- Simplicity for a solo developer.

## Considered options

1. `f32` everywhere in `game_sim`, quantised only when sent.
2. `f32` with the Box2D discipline (no fast-math, no FMA, in-house approximations of `sin`/`cos`/`atan2`).
3. **Fixed-point integers: `i32` in 1/4096 of a block.**
4. Coarser fixed point, 1/256 of a block (the example of ADR 0004).

## Decision

Chosen option: **3, `i32` in 1/4096 of a block**.

- Positions (`SubBlockPos`, in `game_voxel` next to `BlockPos`) and velocities in `game_sim` are `i32` in 1/4096 of a block (velocity: units per tick). `SUB_BLOCK_SHIFT = 12`; conversion to a block is `>> 12`, which rounds towards −∞ like the `>> 5` from `BlockPos` to `ChunkPos`.
- Range: an `i32` covers ±524,288 blocks, 16 times the world bound of ADR 0005.
- On the wire, these `i32` are sent **as they are** (postcard varint, lossless): the sent state is the simulated state.
- Factors (drag, momentum, diagonal 1/√2) are Q16 integers (×65,536). Products are computed in `i64` before the shift.
- **No transcendental** `f32`/`f64` **function** in `game_sim`: `sin`, `cos`, `tan`, `atan2`, `powf`, `powi`, `exp`, `ln`, `mul_add`, etc. The `u16` yaw is converted to a direction through an **integer sine table** (generated at compile time or committed, tested against `f64::sin`).
- `f32` stays reserved for **rendering** on the client side (conversion `as f32 / 4096.0` for interpolation and `Transform`s).

> Summary: in the context of a shared simulation, predicted on the client side and replayed by the server, facing the non-determinism of libm math functions and the collision epsilons of floats, we choose `i32` integers in 1/4096 of a block and an integer sine table to get exact determinism and collision effortlessly, accepting that we write the fixed-point arithmetic and its rounding pitfalls ourselves.

### Consequences

- Positive: exact collision (the box snaps back onto the whole face), bit-for-bit prediction/server comparison, no drift far from the origin in the simulation.
- Positive: `>> 12` and the existing `>> 5` share the same convention for negatives.
- Negative: two integer arithmetic pitfalls to test. (1) Asymmetric drag: `(v * f) >> 16` rounds towards −∞, so a negative velocity never returns to zero; drag is applied to the absolute value (or with `/`) and a cancellation threshold is added. (2) Overflow: products in `i64`, velocity bounded by a terminal velocity.
- Negative: the bound of a box is exclusive; the last cell covered by a max `m` is `(m - 1) >> 12`, not `m >> 12`.
- ADR 0004: the precision of quantised positions is 1/4096 of a block, not 1/256, and positions are not relative to the chunk.
- ADR 0005: the `f32` justification of the world bound (±32,768 blocks) now holds only for **rendering**. The simulation no longer depends on it; the bound stays (rendering, `is_in_world`).
- Code and agents: `INV-05` forbids transcendental functions in `game_sim`. The matching `disallowed-methods` are in `crates/game_sim/clippy.toml`. Never enable `clippy::suboptimal_flops`, which pushes towards `mul_add`.

### Confirmation

- proptest: `SubBlockPos::block()` is an exact `floor`, including for negatives, consistent with `BlockPos::split`.
- Test of the sine table against `f64::sin` to within 1 LSB.
- Golden of the hashes of 600-tick trajectories, one per way a body moves (determinism, `crates/game_sim/tests/golden_trajectory.rs`, run by CI on Windows and Linux).
- `crates/game_sim/clippy.toml` rejects transcendental functions (`cargo clippy -D warnings` in CI), and since 2026-12-23 (audit A57) so do those of `game_voxel` and `game_worldgen`.
- To be called into question if a mechanic needs a precision below 1/4096 of a block or a range beyond ±524,288 blocks (origin recentring).

## Pros and cons of the options

### 1. `f32` everywhere
- Pro: natural with Bevy, no conversion.
- Con: `sin`, `powf`, `exp`, `atan2` depend on the platform's libm; an unquantised prediction never exactly matches the quantised server state; precision degrades near the edges of the world (≈ 0.004 block at 32,768).

### 2. `f32` with the Box2D discipline
- Pro: cross-platform determinism demonstrated by Box2D v3.
- Con: costly and fragile disciplines (FMA contraction, in-house approximations), and the quantisation problem remains in full.

### 4. 1/256 of a block
- Pro: smaller values on the wire.
- Con: too coarse at 30 Hz; gravity would be about 7.9 units/tick², and rounding it to 7 or 8 skews it by about 12%.

## Open points and references

- Sine table: `const fn` evaluated at compile time (floating-point arithmetic stable in `const fn`: **from memory, not verified**) or committed table with a test.
- Actual size of positions on the wire (varint of large `i32`): to be measured when replication arrives.
- Report `reports/Local playable voxel loop.md`; Box2D, *Determinism* (2024); Gaffer on Games, *Floating Point Determinism*; users.rust-lang.org, *On getting floating points deterministic*.
