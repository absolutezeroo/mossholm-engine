---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-22
decision-makers: the owner
consulted: Claude agent (research `reports/Generic block components and behaviours.md`, section "Surfaces and climbing: one shared integer lookup, authored in outcomes"; notes `research_notes/Generic block components and behaviours/surfaces_and_toggles.md`, A1 to A5); plan `docs/specs/block-components.md` (step K1-A)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0051: Movement surfaces and climbing are predicted block data in fixed point

## Context and problem statement

The owner chose on 2026-12-22 to enrich the engine's block components, `surface` and `climbable` first (`docs/specs/block-components.md`). Today the ground's grip is baked into `game_sim/src/physics/player.rs`: `GROUND_MOMENTUM` (Q16 43,780, `(0.6 × 0.91)^(2/3)`), `WALK_ACCEL` 196, `SPRINT_ACCEL` 254, `SNEAK_ACCEL` 59 and `JUMP_VELOCITY` 1138 hold for every block, so a pack cannot make a slippery, slowing, bouncy or climbable block. Movement is predicted and replayed (ADR 0007, 0008), so whatever a block changes in movement must be read identically by the client and the server, from data both hold (ADR 0012), and must stay inside the bounds `move_aabb`'s sweep assumes. The question: how a pack declares these effects, in which units, and how they become the per-tick integers the simulation reads.

## Decision drivers

- Bit-identical prediction: no libm transcendental on either side (ADR 0007); a one-bit difference on a slippery floor is a lasting misprediction.
- Data that means what it says at our 30 Hz tick, without the author knowing the tick rate.
- No hidden speed boost: every pack value keeps the per-tick displacement inside the sweep bound, and the server's bound follows the loaded content.
- Generic mechanisms (ADR 0039): the engine names `surface` and `climbable`, never a game block; the cost follows players (two or three cell reads per player per tick, ADR 0029, INV-30).
- Numbers a pack author can take from existing games and documentation.

## Considered options

1. **Two shared components, slip in per-mille slipperiness, speed and jump authored as outcomes, per-tick Q16 tables derived at load with integer math.**
2. Minecraft's per-tick multipliers ported literally (speed factor `sf^(2/3)`, jump factor × `JUMP_VELOCITY`).
3. Slip as a stopping half-life in milliseconds, like the fluid's `half_life_ms` (ADR 0047).
4. A small engine table of discrete slip levels (Luanti style), committed as literals.
5. Change nothing: keep the baked constants; such blocks wait for server scripts (ADR 0050).

## Decision

Chosen option: **1**, because it is exact at 30 Hz, deterministic by construction, keeps Minecraft's well-documented slipperiness scale, and bounds every value at load.

> Summary: in the context of predicted, replayed integer movement, facing packs that want slippery, slowing, bouncy and climbable blocks, we choose two shared components authored in per-mille slipperiness and outcome fractions, derived at load into Q16 tables with integer-only math, read by one `surface_at` in `game_sim`, to get identical prediction on both sides and content-derived bounds, accepting a content hash and protocol bump, a new `MoveState` field, and our own fixed-point derivation code.

### What a pack declares

- **`surface(slip, speed, jump, bounce)`**, every field optional, the default being ordinary ground:
  - `slip`: per-mille slipperiness `S`, **600 to 990** (600 = ordinary ground, Minecraft's scale; the notes' reference points are 800, 980 and 989). Nothing below 600: the acceleration's `1/S³` term would make a "grippy" floor a hidden speed boost (`S` = 0.4 gives about 2.4 × top speed, the report's arithmetic). Slowing down is `speed`'s job. 990 caps the slide (`S` → 1 means no ground drag).
  - `speed`: per-mille of the normal top speed (1000 = unchanged), up to a validated ceiling (proposed 2000). The engine scales the ground acceleration by it, so top speed scales exactly at any tick rate.
  - `jump`: per-mille of the normal jump height (0 = no jump), up to a validated ceiling (proposed 2000). At load the engine finds the `JUMP_VELOCITY` multiplier reaching that apex by simulating the integer jump with `VERTICAL_DRAG` and binary-searching the impulse: exact, unlike the `apex ∝ j²` approximation.
  - `bounce`: restitution in per cent, 0 to 100. On the tick a downward move is stopped by a bouncing top face, `vy' = (|vy| × r) >> 16` upward, `r` the restitution in Q16 (computed on the magnitude: `>> 16` on a negative value sticks at −1). Sneaking suppresses it (Minecraft since 1.21.2). Below a minimum rebound speed, a simulation constant like the fly speeds (never a server setting, INV-22), the body lands instead of micro-bouncing. `|vy|` stays within `TERMINAL_FALL_SPEED`.
- **`climbable`**: a movement mode, not a coefficient. While the cell at the feet holds a climbable state (and the player does not fly): horizontal velocity clamped to ±410 units/tick, descent to at most 410 (0 while sneaking), and `vy` = 321 while holding jump or pushing into a wall. These are Minecraft's measured 2.35 m/s up and 3 m/s down and sideways, converted to target speeds at 30 Hz (notes A4), not its "set 0.2, then gravity" code. "Pushing into a wall" is the previous tick's horizontal collision, a new `MoveState` field so replay sees it. Climbing resets the fall distance once one exists (there is no fall distance or fall damage yet).
- Both are **Shared** (predicted, in the snapshot and the hash) and **per state**: a permutation may set them, as `light` does, so a state change can make a block slippery or climbable.
- `RULES` rows: `surface` needs nothing and excludes `fluid`: a fluid is never stood on, and its `motion` (ADR 0047) already governs a body in it; two sources of movement data for one cell would have no defined order. `climbable` needs nothing and excludes `fluid` for the same reason. `surface` with `climbable` is allowed (the block's top is a floor, its inside a climb). A solid full cube marked `climbable` is legal but inert (the feet never enter it); `content-report` lists it.

### Derivation: integers only, at load

Per distinct authored tuple, `game_content` derives at pack load (notes A1, A2):

- `momentum_30(S) = (0.91·S)^(2/3)`: `(0.91·S)²` in u64 fixed point, then an exact integer cube root by binary search.
- `accel_30(S, mode) = TOP_mode × top_ratio(S) × speed × (1 − momentum_30(S))`, with `top_ratio(S) = [0.216/S³ / (1 − 0.91·S)] × (1 − 0.546)` (top speed relative to ordinary ground), `1/S³` as a u128 division; one value each for walk, sprint and sneak.
- the jump impulse by the integer search above; the bounce restitution in Q16.

At `S` = 600 with `speed` and `jump` at 1000 the derivation must give today's constants bit for bit (a test), so blocks without `surface` move exactly as now. For reference (the report's arithmetic, not a source): `S` = 980 gives momentum Q16 60,719, `top_ratio` 0.963, a walk acceleration of about 42, and 90 % of top speed in about 1.0 s instead of 0.19 s. f64 appears only in tests, as the reference. The registry snapshot and the content hash carry the authored integers per state, appended to the preimage (`CONTENT_HASH_VERSION` + 1, `PROTOCOL_VERSION` + 1); the client validates them with the same ranges and derives the same tables with the same integer code, which is why libm is excluded. A change of the derivation is a simulation change and bumps `PROTOCOL_VERSION`.

### Reading: one `surface_at`

`game_sim` gets one pure `surface_at(world, registry, pos) -> SurfaceParams` (momentum, the three accelerations, jump impulse, bounce, climbable), called by prediction and by the server, never reimplemented. It samples under the body's centre at the start of the tick (the position the previous tick ended at, Minecraft's `S(t−1)`):

- slip and bounce: the cell containing `feet_y − 2048` units (y − 0.5 block), which lets a cover of half a block or less inherit the slip of the block under it (notes A1; Minecraft's possible `0.500001` offset is not verified, a test pins the half-block boundary);
- speed and jump: the feet cell if its value is not the default, else the y − 0.5 cell (azalea's verified rule for jump; for speed inferred, not verified);
- climbable: the feet cell (inferred from azalea, not verified for edge cases).

Slip applies on the ground only; the air keeps `AIR_MOMENTUM` and `AIR_ACCEL`. Flying ignores surfaces. **An unknown cell (unloaded chunk) at any sample point freezes the body for the tick**, as a move touching an unknown cell already does: a default fallback would mispredict every time a chunk reaches the client late.

### Bounds

At load the registry also derives the content's worst case: the largest horizontal top speed (sprint × largest `top_ratio × speed`), the largest jump impulse and the largest rebound. The ceilings guarantee it stays inside `move_aabb`'s sweep bound. The bounds proptest and any server-side movement sanity check read this derived bound, never a hard-coded one. There is no separate speed check today: the server simulates every input itself (ADR 0008), so a surface is not a cheat vector as such.

### Consequences

- Positive: packs get slippery, slowing, bouncy and climbable blocks with no code, predicted without corrections; Minecraft and Bedrock slipperiness values port directly (Bedrock's `friction` is `1 − S`); a future tick-rate change re-runs the derivation instead of retuning data.
- Negative: a content hash and protocol bump; a new replicated `MoveState` field (protocol changelog and golden test); fixed-point derivation code to own and test. Friction amplifies timing errors: a one-tick misalignment persists about five times longer on `S` = 980. A surface changing under a player mispredicts for one round trip, since the voxel world is not rolled back on replay (inference, no lightyear source).
- Minecraft's speed factor also brakes incoming velocity; ours does not (ordinary ground momentum already stops a sprint in about 0.19 s). The difference shows only on combinations of slip and slowdown.
- For agents and code: a variant of `Component` each, their `scope` (Shared) and `RULES` rows; `game_voxel` registry tables; `surface_at` in `game_sim/src/physics/`; the baked ground constants become the derivation's default; `crates/game_content/DESIGN.md` and `AGENTS.md`, `crates/game_sim/AGENTS.md` (surface lookup and unknown-cell rule), `docs/GLOSSARY.md` (slipperiness, surface, climbable), `cargo xtask engine-names` clean.

### Confirmation

- Derivation: every `S` in 600..=990 against an f64 reference within one Q16 unit; the default tuple equal to today's constants; the jump search against the f64 apex.
- Validation: hostile values (slip 599 or 991, speed or jump above the ceiling, bounce 101) refused at their file line; a snapshot with out-of-range values refused by the client.
- Determinism: a `snapshot_determinism`-style replay on a slippery floor and on a bouncing floor gives identical states; bounds proptest over random in-range content and inputs stays under the derived bound; an unknown sample cell freezes the body.
- Behaviour: climb 321 up, 410 down, 410 sideways; sneak holds; each rebound apex lower than the last, none above the drop height; sneaking cancels the bounce.
- Revisit if, in the latency tests, corrections on a slippery floor are more than twice as frequent or large as on ordinary ground, if a pack needs grip below 600 that `speed` cannot express, or if the derivation ever differs from the f64 reference by more than one unit.

## Pros and cons of the options

### 1. Per-mille slip, outcome fractions, integer derivation (chosen)
- Pro: exact at 30 Hz; deterministic; documented scale; bounded at load. Con: derivation code to own; authors think in outcomes rather than Minecraft's internal factors.

### 2. Minecraft's per-tick multipliers ported literally
- Pro: values copy straight from Minecraft's code. Con: wrong at 30 Hz: the speed factor 0.4 ported as `0.4^(2/3)` gives 2.25 m/s instead of the wiki's 2.508 (Minecraft's honey block), about 10 % off, because the acceleration's discretisation changes too; the jump factor gives an approximate apex; the sources conflict on the jump value itself (0.4 in prismarine-physics, 0.5 recalled from Mojang's code, not verified, neither matching the wiki's 3/16 block), and the bounce constants are recollection only (not verified).

### 3. Stopping half-life in milliseconds
- Pro: tick-rate free and consistent with the fluid's `half_life_ms`. Con: the `1/S³` top-speed compensation is defined in slipperiness, not in a half-life, so it needs a hidden mapping; a per-tick factor `2^(−Δt/h)` needs an integer exponential approximation instead of an exact cube root; values below ordinary ground's (about 57 ms, this ADR's arithmetic) reopen the hidden-boost problem; no external numbers to port.

### 4. Discrete slip levels
- Pro: trivially deterministic, one indexed load. Con: coarse (cannot express 980 and 989 both without many levels); still needs the derivation to generate the table; a new level is an engine change.

### 5. Change nothing
- Pro: no work, no bump. Con: no such blocks in data; scripts (ADR 0050) run on the server only and are never predicted, so every slippery or climbable block would mispredict on every tick.

## Open points and references

- Open questions for the owner:
  1. Ceilings for `speed` and `jump` (proposed 2000 per-mille each, ×2), and whether `speed` may go above 1000 at all.
  2. A climbable block whose cell also holds a fluid (ADR 0047's separate layer): climb (Minecraft Java) or swim (Bedrock)? Recommendation: climb.
  3. Per-block climb overrides (`up`, `down`, `sneak_holds: false` for a block one descends while sneaking): in v1 or later? Recommendation: later, by amendment.
  4. Bounce modulated by jump and sneak (Luanti's sign convention): later, as a flag?
- References: `reports/Generic block components and behaviours.md`; `research_notes/Generic block components and behaviours/surfaces_and_toggles.md` (A1 to A5, with its sources: MCPK wiki, prismarine-physics, azalea, Minecraft Wiki, Luanti `lua_api.md`, Bedrock `minecraft:friction`); ADR 0007, 0008, 0012, 0021, 0033, 0039, 0047; `crates/game_sim/src/physics/player.rs`; `crates/game_content/src/blocks/components.rs` and `components/rules.rs`.

## Amendment (2026-12-22, block components K3; status Proposed): what the implementation settled

- **Computed on read, by `game_sim`**, not tabulated at pack load by `game_content`: the constants it starts from are the simulation's, a derivation costs a cube root and a few divisions, and only a player off ordinary ground pays it. Nothing derived is stored, so nothing can differ between the two sides.
- **One reading rule for every value**: the cell at the feet when it sets the value, else the cell half a block lower. The decision gave it to `speed` and `jump` only; `slip` follows it too, so a thin slippery cover works.
- **Exactly half a block** is the block's own surface: only a thinner cover lets the floor's slip through. The other choice would make a slippery half-height block never slip.
- **`jump: 0`** fires no jump; the press stays in the jump buffer (133 ms) as in the air, so stepping off such a floor right after it can still jump.
- **Bounce (K4)** is computed directly in hundredths (`|vy| × bounce / 100`), exact without a Q16 factor, and read where the body lands, not where its tick began. Only a fall bounces, never a step. The minimum rebound is twice the gravity of a tick (about 3 cm). A jump may fire on the tick after a rebound and never lowers it.
- **`surface` has three more values** (the owner's rule of 2026-12-22: every useful parameter): `sneak_bounce`, the bounce of a sneaking body (0 by default: it lands, as decided); `bounce_max`, the highest a rebound rises, in blocks, found by the same integer search as a jump's height; `sprint`, whether one may sprint on it. Content hash version 10.
- **Climbing (K5) adds no `MoveState` field**: whether the body pushes against something is asked of the current tick's own sideways move, one more sweep only while climbing, instead of remembering the previous tick's collision. It answers a tick sooner and changes nothing on the wire.
- **Climbing wins over swimming** when a climbable cell also holds a fluid (open question 2).
- **`climbable` has parameters from the start** (open question 3, the owner's choice of 2026-12-22): `up`, `down`, `sideways` and `sneak_down` in blocks per second (0 to 20), `push` and `jump`; all optional, the decision's speeds as defaults.
- **Blocks may slow, carry and blow a body** (the owner's request of 2026-12-22): `drag`, `carries` and `lift`, per state, by the same rules as surfaces: predicted, in the content hash, a body frozen when one of its own cells or its floor is unknown. A lift reaches at most 16 cells, looked for from the body only and only in the directions the content's lifts blow, so the cost follows the players (INV-30); it is not looked for past an unloaded cell, so a client missing that chunk is corrected until it comes. That is more reads than the two or three of the decision's driver, paid only by content that has such blocks. A push acts on what the body does not do itself, its walk and jump add to it, and opposite pushes subtract.

## Amendment (2026-12-24): what a surface scales is a body's

ADR 0055 (Proposed), bodies step 2. The walk, the jump, the gravity and the sprint speed that a
surface scales are those of the body on it (`BodyMotion`), the engine's own keeping its values bit for
bit. Ordinary ground's momentum and the vertical drag stay the engine's constants: no body's own.
