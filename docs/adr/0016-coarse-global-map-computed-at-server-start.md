---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Voxel procedural generation design.md`, notes `research_notes/Voxel procedural generation design/rivers_trees_kniberg.md` and `water_caves_erosion.md`)
---

# ADR-0016: Coarse global map computed at server start, read-only input to chunk generation

> Owner's decision on 2026-12-07: **yes** to the global pass (step R0 of the report's plan). Accepted on 2026-12-23. Amends ADR 0015.

## Context and problem statement

Rivers that always flow down to the sea and join each other are a **global** phenomenon: the flow at a point depends on rain that fell far upstream. Noise alone does not give it (Red Blob Games; Veloren, *This Week In Veloren 43*). ADR 0015 ruled out any global pre-pass, because it "would contradict one chunk = one pure function". But the world is **bounded**: X, Z ∈ [−32 768, 32 768), i.e. 65,536 blocks per axis (ADR 0005). A coarse grid over the whole world therefore becomes affordable. The same grid would also carry the major places (towns, dungeon entrances, landmarks) and the far view. Its contract must be fixed: inputs, algorithm, determinism, persistence, consumers, and what it changes in ADR 0015.

## Decision drivers

- Rivers that flow downstream, with guaranteed confluences, and high-altitude lakes.
- Chunk generation stays parallel, independent of the order, and testable without a Bevy App.
- Acceptable cost at server start (time, memory) for a solo developer who restarts often.
- Determinism under Windows and Linux, and stability of an existing world across a binary update.
- A single structure that serves rivers, major places and the far view.

## Considered options

1. **Add nothing: noise valleys only** (PV fold of step C2, like Minecraft and Tectonic).
2. **Vector river graph per region, without heights** (TerraFirmaCraft, ReTerraForged), cached per region.
3. **Coarse global map computed at server start**, with depression filling and routing (Luanti `mapgen_rivers` model), persisted on disk.
4. Full Veloren-style erosion (100 implicit iterations), precomputed offline and shipped as an asset.

## Decision

Chosen option: **3**. It is the only one that guarantees downstream flow on our bounded world, for a start-up cost estimated at a few seconds.

**Contract.**
- The map is a **pure function** of (seed, generation settings, algorithm version): `GlobalMap::compute` *(planned)*, in `game_worldgen`, without I/O or clock.
- A chunk becomes a pure function of **(seed, position, content, global map)**, instead of (seed, position, content). The generator receives the map through `Arc<GlobalMap>` *(planned)* and only reads it **read-only**. Each chunk stays independent of the others: generation order and parallelism are unchanged.
- The map is computed **at server start**, before the socket is opened, never in a tick system (INV-09). It is **never** recomputed under an existing world (see Persistence).

**Grid.**
- One node per 64 blocks: 1,024 × 1,024 = 1.05 M nodes over the whole world. Move to one node per 32 blocks (2,048², 4.2 M nodes) later, if the bench allows it and if the rivers call for it.
- The resolution is part of the settings, hence of the map's key. Tests use a reduced extent, so as not to compute 1 M nodes per test.

**Algorithm, deterministic end to end.**
1. **Integer heights**: at each node, the preliminary surface height (climate splines, without 3D density), rounded to the block. This is the only place where floats are involved, with the rules of ADR 0015. Everything that follows is in integers.
2. **Depression filling by priority-flood**. The queue is seeded with the nodes below sea level and with the world's edge. Its key is the pair (height, node index): it is unique, so the output order is total, even with a `BinaryHeap`, which is not stable. A node filled above its height belongs to a **lake**, whose water level is the filled height.
3. **D8 receivers**: each node drains to the **strictly lower** neighbour (among 8) of steepest slope on the filled surface, ties being broken by index. A node with no lower neighbour (flat of a filled lake) takes as receiver the node from which the priority-flood reached it: it points towards the outlet.
4. **Flow accumulation**: drained area as a number of nodes (`u32`), accumulated in the reverse order of the priority-flood's output. Filled heights leave the queue in increasing order and each receiver leaves before its donors: this reverse order therefore goes from upstream to downstream.
5. **Rivers**: node → receiver edges whose accumulation exceeds a minimum catchment (setting, like the `min_catchment` of `mapgen_rivers`). Width `W = a·√A`, capped (`mapgen_rivers`: `p = 0.5`), computed with an integer square root.
- No `HashMap` iteration, no stateful RNG. Randomness (meanders) comes from the crate's splitmix64, salted by name.
- No simulated erosion in v1. A few `mapgen_rivers`-style iterations (diffusion, erosion) may be added later, as a new algorithm version, if the bench allows it.

**Per-chunk use (read-only).**
- **Rivers** (step R2): the edges become polylines, subdivided TerraFirmaCraft style (4 midpoint bisections, displacement of ±5 to 20 %, offset drawn by hash) and indexed by 384-block partitions. Each column measures its distance to nearby segments and applies a **ReTerraForged-style carving profile**: concentric valley, banks and bed, with alpha `1 − d²/w²`. This profile **only lowers** the terrain.
- **Water level per column**, derived from lakes and rivers: it gives high-altitude lakes. Water itself is the subject of ADR 0017.
- **Major places** (step P2): placed once on the map (local height maximum, distance to the others), stored with it, indexed by the server.
- **Far view** (step L1): low-resolution tiles derived from the map. Sending them to the client is a **separate ADR**, with `PROTOCOL_VERSION` + 1 (INV-06).

**Server only.** `game_worldgen` computes the map, `game_server` runs it, persists it and loads it. The client **never** receives the whole map: it would reveal the places and is of no use to it, since it regenerates nothing (ADR 0015). It will receive at most derived, bounded tiles (ADR to come).

**Persistence.**
- File in the world's data folder, written and read by `game_server` outside the tick. Header: magic, `GLOBAL_MAP_FORMAT_VERSION` *(planned)*, then the **key**: seed, version and hash of the generation settings (`worldgen.ron`, step W4), algorithm version, resolution. Compressed payload (zstd, already in `[workspace.dependencies]`), little-endian integers.
- Reading bounds the declared size before allocating (same discipline as INV-19) and validates everything, with a typed error.
- At start-up: no file and new world → compute then write. File with the same key → load, without recomputation. File with another key → **refuse to start**, with an explicit message, because the chunks already saved were carved with the old map. Before the public launch, we delete the world and start over.
- The persisted map is the reference: a future floating-point drift (new binary, other OS) therefore does not move the rivers of an existing world.

**Estimated costs, all extrapolated and not measured** (report, notes `rivers_trees_kniberg.md`):
- At 1/64: ≈ 21 MB of working memory (≈ 20 bytes per node) and 7 to 10 MB stored before compression. At 1/32: ≈ 84 MB and 30 to 42 MB.
- Time: on the order of one second in Rust for filling, routing and accumulation, and 5 to 20 s with about ten erosion iterations. Sampling the climate at each node (≈ 1 M column evaluations) has not been estimated.
- Published reference points: `mapgen_rivers` takes "a few seconds" in Lua for 1,000² nodes with 10 iterations (GitLab README). Veloren counts about 10 min for 100 iterations on 1,024² nodes (Veloren Book).

> Summary: in the context of a bounded world of 65,536² blocks generated by a server alone, facing rivers that per-chunk noise cannot make flow, we choose a coarse global map (1/64, then 1/32), computed in integers at start-up from the seed and the settings, persisted and read read-only by each chunk, to get rivers that flow downhill, high-altitude lakes, stable major places and a basis for the far view, accepting a computation at start-up, one more versioned file and an amendment to the contract of ADR 0015.

**Amendment (2026-12-23, `docs/specs/worldgen.md` step R1; status Proposed, the owner found the plan good): the pass as built.** Measured on a prototype first (`research_notes/Rivers and modular world generation/river_algorithms.md`), it changes the algorithm above and drops the file.
- **The sea is a body, not a height.** Nodes under the sea level are sea where they join over at least `outlet_area` or meet the world's edge; the others are ponds, and no course ends there. The land must have a continental scale first (step G1) and the shipped land now ends in the sea on every side; a land without any sea drains over the world's edge.
- **A flood that cuts instead of filling** (Barnes, Lehman and Mulla 2014, algorithm 4) in place of steps 2 and 3: the lowest waiting node is taken and claims its neighbours. Ties go to the first to wait, not to the smallest index. No filled surface, no steepest neighbour, and no two courses can cross.
- **Two fields, not one**: `order` decides where fluid goes, `level` the height it runs at. Both are pack data and leave the small relief out. A hash of up to `wander` blocks in the order keeps courses from running straight over smooth land.
- **Bounded cutting**: a level is as low as lets everything above drain, but at most `max_cut` under the field; what is deeper stays a hollow, a lake to be. It never rises on the way down, by construction. Heights are whole sixteenths of a block.
- **The land is raised as well as cut** near a course (step R3), where this ADR says "only lowers".
- **Recomputed at each start, never stored**: the pass takes about 0.6 s on one core, and the chunks come from the same floats as the map, so a stored map would protect half of the result. A fingerprint in `world.ron`, to notice a drift, is put off to step E: the algorithm version is checked and `world.ron` keeps the settings, so no intended change reaches an existing world.
- **Names**: engine code says `course`, `reach`, `hollow` (INV-16). `Courses` is what this ADR calls `GlobalMap`.

**Amendment (2026-12-23, `docs/specs/worldgen.md` step R3; status Proposed): how chunks read it.**
- **Bends instead of subdivided polylines**: the nodes are the corners of a smooth line, so branches join without a corner. Meanders are step R4's.
- **Whole levels.** Fluid stands at whole blocks, so a reach is flat pools joined by steps, placed where the land goes down. Each cut is straight across the reach's longer axis: a ragged one needs rocks all along to stay at rest.
- **At rest by a local rule** (`courses/settle.rs`), whatever the shape of the channel: from the levels alone, at most 9 columns away, so chunks stay independent. It depends on how the fluid spreads, which the generator is now given: `world.ron` records it at creation (`fluid_spread`), so a pack that changes it never sets two chunks of one world at odds.
- **Computed when the first chunk needs it**, not before the socket opens: a world that is only validated never pays for it.

**Amendment (2026-12-23, `docs/specs/worldgen.md` step R4a; status Proposed): what courses come from.**
- **A course begins in a pool.** The pass starts one where enough land drains, on open ground. A pool is now dug right upstream, of the first kind the pack lists that fits there (`courses.heads`).
- **Lakes come from the pass and their shores from the land.** A node every 64 blocks is too coarse for an outline, so the field `level` is read again every 8 blocks around the flooded nodes, once, with the pass. The rim is closed where the land has a gap that the nodes did not see.

**Amendment (2026-12-24, `docs/specs/worldgen.md` step M4; status Proposed): the shapes are pack data.**
- **Nothing of a course's shape is in the code**: bed, banks, shores, pools and how far nodes stray are settings of `courses`. Left out, they are what the code did, so no world moves.
- **A course says what it holds** (`courses.fluid`): the sea's fluid, nothing, or a fluid of its own. That last one ends one column before a sea of another fluid: two fluids side by side would react, and generated fluid is still (INV-33).
- **Packs change the courses** field by field in their fragments, each value by one pack.

**Amendment (2027-01-01, `docs/specs/geography.md`, delivery 2; status Proposed): the pass says what fluid is near, and a course has more beginnings and more ends.**
- **A second map is kept**: at each corner of a grid of 64 blocks, the distance to the nearest fluid, its level, its width and how far its mouth is. Four numbers a corner, straight between. Nothing of it is computed where no field reads `course(..)`. It is right to about half a square: nearer, the surface rules have the exact `course`.
- **Pools that no course springs from** (`courses.pools`) are laid after the courses, on the land they leave, one at most in a square of a grid. Never where `course_relief` changed the land: the pool would be felt by the fields and move the ground under itself.
- **A mouth may part in several arms** (`courses.mouths`). "Courses merge but never split" holds for levels that differ: a fan is all at the sea level, where fluid has nowhere to run. Each arm lies on a tongue of low land raised first, then is dug, so the land can never shut it in; one that does not reach the open sea is left out.
- **A slow course winds** (`courses.meander`): two more bends in a reach that does not go down. A reach with steps stays straight, its steps being cut across it.
- **Order**: courses, hollows and heads, mouths, then lone pools; each keeps away from all that came before. What is near a fan or a lone pool is not fed back into where they may lie.
- **Ruled out**: a whole sector of land at a mouth, which shut arms in; arms that divide and join again, left for later with the same bends.

### Consequences

- Positive: rivers that flow downhill and join, high-altitude lakes, designatable major places (quests, map, names), basis for the far view. Three problems solved by a single structure.
- Positive: chunks stay pulled, parallel and free of order dependency. The persisted map protects the rivers of an existing world from floating-point drift.
- Negative: time and memory at start-up, to be measured. One more file format to version.
- Negative: the coarse resolution does not see the 3D density. The carving profile must force the terrain down along rivers so that the water is continuous, and meanders below the grid cell come from the subdivision, not from the terrain.
- Negative: changing the generation settings of an existing world is no longer possible without starting from scratch (this was already the case for persisted chunks).
- **ADR 0015**: "same seed + same content = same bytes" becomes "same seed + same content + same map = same bytes", and the sentence "a global pre-pass would contradict one chunk = one pure function" is lifted by this ADR. A note is added to ADR 0015.
- Code and agents (to be done by PRs R1, R2 and P2, not by this ADR):
  - `crates/game_worldgen/AGENTS.md`: the map (integer heights, sort key (height, index), no I/O) and the new chunk contract;
  - `game_server`: load or compute at start-up, refusal on a different key;
  - `docs/ARCHITECTURE.md` and `docs/GLOSSARY.md`: updated with this ADR.
- No invariant of `docs/INVARIANTS.md` changes: INV-09 (nothing blocking in the tick) and INV-19 (bounded reading) apply as they are.

### Confirmation

- **Golden of the map hash** (insta, human review, INV-15) on a fixed seed and a reduced extent, run under Linux **and** Windows. The Windows job touches `.github/workflows/` and requires the owner's agreement (point already opened by ADR 0015).
- Proptest on small random maps: each node reaches the sea or the edge by following its receivers, without cycles; the filled height never rises downstream; a node's accumulation is greater than that of each of its donors.
- Test: compute, write, read back, then same hash; a different key gives a typed refusal.
- Chunk order-independence test unchanged, with a map provided.
- divan bench at 1,024² and 2,048² nodes: time and memory.
- To be called into question if the computation exceeds about 30 s or 200 MB at 1/64 on the development machine (proposed threshold, to be confirmed), or if rivers at the 64-block grid cell remain unreadable despite the subdivision.

## Pros and cons of the options

### 1. Noise valleys only
- Pro: no cost, purely per column, already planned at step C2.
- Con: water stays at sea level and does not flow. Rivers stop abruptly inland or loop (minecraft.wiki, *River*). No high-altitude lakes, and nothing for major places or the far view.

### 2. Vector graph per region
- Pro: no global pass, cache per region, also works in an infinite world.
- Con: ignores heights (the distance to the ocean serves as slope). The terrain has to be carved to match, with no guarantee of downstream flow on a terrain with 3D density. Major places and the far view would still have to be done separately.

### 3. Coarse global map at start-up
- Pro: downstream flow and confluences guaranteed, a single structure for three needs, bounded world already settled.
- Con: computation at start-up, versioned file, contract of ADR 0015 amended.

### 4. Full Veloren-style erosion
- Pro: the most realistic relief.
- Con: about 10 min for 1 M nodes according to the Veloren Book (≈ 40 min at 4 M nodes, extrapolated). Out of reach at start-up, and a precomputed asset would tie the world to a data binary.

## Open points and references

- **Measurements**: actual time and memory (bench R1); cost of sampling the climate at each node; compressed size of the file.
- Seeding of the priority-flood: nodes below sea level **and** world edge. An inland depression below sea level then becomes a sea, which is consistent with the water rule of step E1. To be validated on the map tool.
- Shape of the world's edges (ocean imposed on a margin, like the 2,000-node margin of `mapgen_rivers`, or not): to be decided with the map tool.
- File or database (ADR 0006) for the map: file first. Moving to the database does not change the contract.
- Erosion iterations: not planned in v1, to be reconsidered after the bench.
- TerraFirmaCraft's width units are assumed to be in blocks (not verified, notes `rivers_trees_kniberg.md`).
- Sources (read by the notes on 2026-12-07): `mapgen_rivers` (GitLab: README, `settingtypes.txt`, `pregenerate.lua`, `polygons.lua`; ContentDB); Veloren (`erosion.rs`, `sim/mod.rs`, Veloren Book); TerraFirmaCraft (`River.java`, `MidpointFractal.java`, `RiverEdge.java`, `AddRiversAndLakes.java`, `Units.java`); ReTerraForged (`RiverPopulator.java`, `BaseRiverGenerator.java`); Red Blob Games, *rivers*; Cordonnier, Bovy and Braun (2019), cited by the `mapgen_rivers` README, not read directly.
