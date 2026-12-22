---
status: Superseded by ADR-0047 (2026-12-22)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Voxel procedural generation design.md`, notes `research_notes/Voxel procedural generation design/water_caves_erosion.md`)
---

# ADR-0017: Static water, non-solid `core:water` block placed by generation, `LIQUID` flag

> Owner's decision on 2026-12-07: **static water** rather than a flow simulated by the server. Status left at "Proposed": to move to "Accepted" after review. Completes the list of flags of ADR 0009.

## Context and problem statement

The `core` pack has no water block, whereas the generation plan needs one: sea below sea level (step E1), lakes and rivers of the global map (ADR 0016, step R2). Water does not only touch the generator. The controller (`game_sim`) must not collide with it. The mesher must not draw its internal faces. The client must render it translucent, and targeting must go through it. A semantics must also be chosen: static water, or flow simulated by the server. The engine only reads a block's flags (INV-16, ADR 0009), and today's flags (`SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, in `crates/game_voxel/src/registry.rs`) do not distinguish water from glass.

## Decision drivers

- Cost: no fluid simulation in the tick, no cascading `BlockChanged` traffic.
- Prediction: the client and the server must keep agreeing on collision (ADR 0008, 0012).
- No hard-coded block (INV-16): everything the engine knows about water goes through flags.
- Chunk format and protocol unchanged if possible (ADR 0005, INV-06).
- Open to swimming and flow later, without redoing everything.

## Considered options

Semantics:
1. **Static water**: an ordinary block placed by generation, which never flows.
2. Flow simulated by the server (cellular, Minecraft style: scheduled and broadcast updates).
3. No block: a visual water plane at sea level, on the client side.
4. Separate fluid layer per voxel (level, "waterlogging"): changes the chunk format (ADR 0005).

Representation in the registry:
- a. `OPAQUE` turned off, with no new flag.
- b. **New `LIQUID` flag.**
- c. New render-only flag, `TRANSLUCENT`.
- d. "Render layer" field (opaque, cutout, translucent) in `BlockDef`.

## Decision

Chosen options: **1 and b**.

**The block.** `core:water` in `content/core/blocks/water.ron` (ADR 0011 amendment: one file per block): `solid: false`, `opaque: false`, `breakable: false`, `placeable: false`, `liquid: true`, blue colour. It is placed **only by generation** and never flows. No player creates or destroys it in v1.

**The `LIQUID` flag** (`BlockFlags`, bit 5, `1 << 5`; bits 5 to 7 are free).
- Why not `OPAQUE` turned off alone (a): that is already the case for glass (the `test:glass` block of the mesher tests). Turning off `OPAQUE` only says "does not hide its neighbours and does not darken the AO". It says neither "translucent render pass", nor "targeting goes through", nor, later, "you swim in it" or "a placed block replaces it". The engine could only answer by testing the name or the id `core:water`, which INV-16 forbids.
- Why not `TRANSLUCENT` (c): it answers the rendering question, but not the gameplay ones (targeting, swimming, replacement). A second flag would be needed as soon as swimming arrives. A single `LIQUID` bit answers everything today. If a non-liquid translucent block arrives (stained glass, ice), `TRANSLUCENT` will be added at that point.
- Why not a render layer field (d): more general, but it changes `BlockDef`, the RON and the registry snapshot for a single block. We will get there if the cases multiply.
- Combinations: `game_content` refuses `liquid` with `solid` or `opaque` (collected error, like the other validations of ADR 0009).

**What each crate does with it.**
- `game_voxel`:
  - new `LIQUID` flag;
  - mesher: new general rule, **a face between two identical non-opaque blocks is not drawn** (water-water, glass-glass; it replaces the `ponytail:` of `mesh_naive`). A water face against an opaque block is already hidden (current rule). An opaque face against water stays drawn, because it is seen through it;
  - the faces of `LIQUID` blocks come out **separately** (second index list or second mesh, at the implementation's choice), so that the client renders them in another pass;
  - mesher snapshots modified: human review (INV-15).
- `game_content`: `liquid` field (default `false`) in the block entry, the validation of combinations, and `core:water` in the `core` pack.
- `game_worldgen`: places water in the air below a water level. In v1, this is `SEA_LEVEL` in columns whose preliminary surface is below the sea, to avoid flooded pits inland (step E1). Then come lakes and rivers, from the per-column water level of the global map (ADR 0016). Block resolved by name, like the others.
- `game_sim`: no new code in v1. Water is not `SOLID`, so the controller goes through it like air: the player sinks to the bottom, with no swimming or drowning. Current edit rules of `try_edit`: breaking water is refused (`Unbreakable`), placing **into** a water cell is refused (`Occupied`, the cell is not air) and placing **against** water too (`NoSupport`). So there is no building in water in v1.
- `game_client`:
  - targeting goes through `LIQUID` blocks (`is_targetable`), so that the bottom of a lake can be broken. The camera and collision already read `SOLID`;
  - liquid faces use a second shared material, with `AlphaMode::Blend` on the current `StandardMaterial`;
  - the future `ToonMaterial` will need a translucent variant (note for the `toon-rendering` skill).
- `game_protocol` and chunk format: **unchanged**. Water is only a `BlockId` in the palette (ADR 0005). The content hash (ADR 0012) changes by itself, since a block is added. If the registry snapshot is already on the wire when this flag arrives, a new bit changes the semantics of the transmitted flags: `PROTOCOL_VERSION` + 1 and a changelog entry (INV-06).

> Summary: in the context of a generated world that needs seas, lakes and rivers, facing the cost of a fluid simulation and the ban on recognising a block by its id, we choose static water, `core:water`, placed by generation alone and described by a new `LIQUID` flag, to get water that is visible, passable and free of tick cost, with an unchanged chunk format and protocol, accepting water that does not flow, and neither swimming nor building in water in v1.

### Consequences

- Positive: no cost in the tick, no cascading network message, no possible prediction divergence (water never changes).
- Positive: the rule "two identical non-opaque blocks do not show their shared face" also fixes glass.
- Negative: breaking a block at the water's edge leaves a motionless "water wall" against air. This is an artefact accepted in v1.
- Negative: no swimming or building in water as long as `game_sim` does not take it into account. Swimming changes the predicted controller (ADR 0008): it will require its own change, tested in replay. Making a liquid cell "replaceable" on placement changes `try_edit`, shared by the client and the server.
- Negative: in v1, translucent faces are sorted per entity (per chunk) and not per face. Sorting artefacts are possible where water surfaces overlap on screen (not verified, to be judged in game).
- **ADR 0009**: the list of flags becomes `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, `LIQUID`. A note is added to ADR 0009. `UNKNOWN_BLOCK` does not change: an unknown block is never liquid.
- Code and agents (PR of step E1, not this ADR): `crates/game_voxel/AGENTS.md` (flag and culling rule); `docs/GLOSSARY.md` (updated with this ADR). No invariant changes: INV-16 already covers "the engine only reads flags".
- Flow (option 2) remains possible later, with a new ADR (server simulation, per-tick budget, broadcasting changes).

### Confirmation

- Mesher test: a 2×2×2 water cube in air produces only its 24 outer faces. Water on stone: the top face of the stone is drawn, the bottom face of the water is not. Liquid faces come out in the separate list.
- `game_content` test: `liquid` with `solid` or `opaque` is refused; `core:water` has the expected flags.
- `game_sim` test (headless App or `move_aabb`): a player above water falls through it to the bottom; `try_edit` refuses to break water or to place into it.
- `game_worldgen` sweep: no water block above an air block (no floating water), no water in a column whose preliminary surface is above the sea (no flooded pit). Goldens updated, human review.
- To be called into question if the game requires water to react to edits (dams, buckets), or if the water wall becomes a real gameplay problem.

## Pros and cons of the options

### 2. Flow simulated by the server
- Pro: water reacts to edits (waterfalls, floods), as in Minecraft.
- Con: simulation in the tick with a budget, cascades of `BlockChanged` on the `World` channel, modified chunks to persist. The client cannot predict a flow it does not simulate.

### 3. Visual water plane on the client side
- Pro: nothing to change in the registry, the mesher or the simulation.
- Con: no lakes or rivers above sea level, or else the client must know the water levels, which changes the protocol. The plane goes through caves below sea level.

### 4. Fluid layer per voxel
- Pro: water and block in the same cell (seaweed, submerged fences), partial levels.
- Con: changes the chunk format, the codec and its goldens (ADR 0005), for a need that does not exist yet.

### a. `OPAQUE` turned off alone / c. `TRANSLUCENT` / d. render layer
- See the decision: (a) does not distinguish water from glass without recognising the block by its id; (c) only covers rendering; (d) is more general than needed.

## Open points and references

- Colour and opacity of the water (alpha value), and a lowered top face (for example at 7/8 of a block) for style: to be judged in game.
- Swimming, buoyancy and drowning: outside this ADR. To be handled with the controller (ADR 0008).
- Edges of rivers and lakes when the water level changes from one column to the next (generated water walls): to be handled at step R2 (ADR 0016).
- Sorting of translucent faces by Bevy 0.20 (per entity or finer): **not verified**.
- References: report `reports/Voxel procedural generation design.md` (section "Water"); minecraft.wiki *Aquifer*, *Noise caves*, *River* (via the notes `water_caves_erosion.md`); current code: `crates/game_voxel/src/registry.rs`, `crates/game_voxel/src/mesher.rs`, `crates/game_sim/src/edit.rs`, `crates/game_client/src/terrain/chunks.rs`.
