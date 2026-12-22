# Water: plan

Fluids for the roadmap's Water row. The owner asked for them on 2026-12-22 ("on va attaquer l'eau, moi je veux le même style que Minecraft mais avec de meilleures optimisations"). The reasoning, sources and numbers are in `reports/Optimized Minecraft style water.md`, with its notes in `research_notes/Optimized Minecraft style water/`. The format and its rules are in ADR 0047 (Proposed), which supersedes ADR 0017. This file is the plan the steps follow.

## Decisions

The owner's, on 2026-12-22:

- **A separate fluid layer per chunk**, so any block can stand in fluid: a fence, slab, plant or mangrove root.
- **Light under fluid**: the fluid type's flat `sky_cap` first. Minecraft's per-cell attenuation is decided only after an ocean scenario in the light benches.
- **Lava ships with water**, as a second pack fluid: opaque, slow, losing two levels per cell, not renewable, and emitting light. Its damage and ignition are declared now and act once health and fire exist.
- **Fast draining**: unfed flowing fluid drains after its own `drain_delay_ms`, shorter than its spread delay. It is judged in game.

Taken with the report's recommendations (the owner may overturn them):

- Minecraft's rules as data:
  - water: 7 cells of reach, 250 ms a step, a slope search of 4, renewable from 2 adjacent sources over support;
  - lava: reach 3, 1,500 ms a step, losing 2 levels per cell.
- Flow is frozen outside the chunks players observe. It never loads a chunk and never drains toward an unknown one.
- Pending flow is never persisted: a scan at load rebuilds it (ADR 0038's pattern).
- Clients never predict flow.
- Still and time-animated textures first; flow-direction textures with the flowing visuals.
- An admin command to pour and remove fluid until items bring buckets.
- Existing worlds are refused when `worldgen.ron` gains a sea (the unpublished-worlds policy).
- Engine names: `fluid`, `liquid`, `flow`, `level`, `source` and `swim`. Water, lava, ocean, river and ice stay in the pack's files and tests (`cargo xtask engine-names`).

## Steps

Each step lists its failure modes as tests before the code (AGENTS.md) and ships with its measurement. Steps 1 to 5 give the first playable result: a still sea you see, cross and aim through. Step 6 can start once step 2 lands.

| Step | Content | Gate |
|---|---|---|
| W0 | ADR 0047, this plan, the ROADMAP row, ADR 0033 decision 7's bit text corrected, ADR 0017 marked superseded | Done 2026-12-22 |
| W1 | Content: the `fluid` trait (reserved `fluid_level` 0–7 and `fluid_falling`; the spread and contact groups to the server's `LoadedPacks::fluids`, the motion group as `game_voxel::FluidMotion` in tick-free units, converted to per-tick constants by the simulation at W6), `LIQUID` in `KNOWN` and its rule in the registry, snapshot, hash (`CONTENT_HASH_VERSION` 5) and the content report; the survival pack's `water` and `lava` with Faithful 32x's still textures (first frames). Moved: `holds_fluid` to W2 (the pair rule), `floodable` and the interaction table to W7 (their only reader) | Done 2026-12-22: validation errors collected per field at the component's line; preimage bytes attributed; the preimage golden moved by the version byte and one `00` per type (the owner's review); `engine-names` |
| W2 | Storage: the fluid layer in `game_voxel` and `VoxelWorld`, `holds_fluid` and the pair rule, the codec boundary, ADR 0037's removal, `world-check`, the light engine reading fluid emitters and `sky_cap` from the layer | Done 2026-12-22: `VoxelWorld`'s fluid layer (`fluid`, `set_fluid`, `fluid_layer`, `insert_fluid_layer`); the `holds_fluid` component and its `RULES` row, `BlockRegistry::holds_fluid` and `fits_fluid` (`CONTENT_HASH_VERSION` 6, `REPORT_FORMAT` 9, the preimage golden moved by the version byte and one `00` per type: the owner's review); the pure boundary check `check_fluid_layers` and `remove_fluids`; light reads the layer (a chunk at a time equals cell by cell); a sea chunk's two layers hold nothing on the heap. Moved: the boundary check's, the removal's and `world-check`'s call sites to W5 (the layer first crosses disk and wire there); a block placed into a fluid displacing it (`fits_fluid`) to W4 (fluid first exists there) |
| W3 | Rendering: the translucent bucket and material, fluid meshing in both meshers (same-fluid culling, greedy still tops, the surface seen from below, index order by facing and plane), opaque fluids in the opaque bucket, the aim ray through fluid (audit D06's test), the fog when the eye is in fluid | Mesher oracle; a 2×2×2 block of fluid gives 24 faces; Done 2026-12-22: `ChunkMesh::split_buckets` gives the opaque, cutout and translucent buckets; the fluid layer in both meshers, the greedy one equal to the naive one face for face on random fluids; an even still top is one quad a chunk; a fluid's look in its appearance file (`fluid`: translucent or not, the fog's colour and distance), the aim ray and the fog tested; the mesh time budget `mesh-greedy-sea`. Moved: the look on the real binary to W5, the first step where a world holds fluid |
| W4 | Generation: the optional `sea` setting, the edit path displacing a fluid by a block that cannot hold it (`fits_fluid`, the server and the prediction alike), two storages from `generate_chunk`, the early exits widened, a dry spawn, the far view's tops on the fluid surface, `worldgen.ron` version bump | Goldens unchanged with `sea: None`; the "no generated fluid can flow" sweep; `perf gate` on cold generation |
| W5 | Persistence and wire: the migration (fluid layer blob, `chunk_edits` fluid column), restore of three layers, `check_fluid_layers` where a layer is decoded (restore, `ChunkData` on the client), `remove_fluids` in ADR 0037's removal, `world-check` counting missing fluids, `ChunkData.fluids`, `FluidsChanged`, `EditAck`'s fluid part; folded into protocol v14 if still unreleased | Golden wire format (human review); migration up and down; kill tests carry fluid rows |
| W6 | Swimming: `fluid_contact`, the controller's fluid branch, the ledge kick, the freeze on unknown fluid, a finer velocity sub-unit if the rounding shows; ADR 0008 amendment; the server's breath and fall-damage reset as data until health exists | Terminal speeds (2.0, 4.0, 1.39 blocks/s); ledge exit; replay determinism; the owner's feel in game |
| W7 | Server flow: `floodable` and the interaction table (content), pending flow as the `flow` kind of ADR 0052's scheduler (built by the block components' K8 with a stub, or here first in its shape; amendment in ADR 0047), the rules, fast draining, renewal, the interaction table, `floodable` washing through the server's own change path, triggers, observation, parking at unknown chunks, `scan_fluids` catch-up at acquire, `fluid_updates_per_tick` as `flow`'s sub-cap of `scheduled_events_per_tick`, one server function for every fluid-layer write (it schedules the cell and its neighbours), per-player attribution, the admin pour command | Divan bench of a broken dam and a poured cave (sets the defaults); a flood load-test scenario; idle seas cost zero; an interrupted flood settles like an uninterrupted one; `server-authority-review` and the `reviewer` agent |
| W8 | Flowing visuals: sloped tops from corner heights, flow-direction texture, animation frames | Sloped-top provenance test; `fly-bench` before and after |
| W9 | Light under fluid: the ocean scenario in `benches/light.rs`, then the attenuation decision | `perf gate` numbers to the owner |
| W10 | Later, each its own step: aquifers and flooded caves (C11), rivers (ADR 0016), mangroves (forests F5), underwater plants (G4), buckets with items, freezing and melting as catch-up rules, a swimming pose | Per step |
