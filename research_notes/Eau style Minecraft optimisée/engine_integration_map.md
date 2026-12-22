# Flowing water: engine integration map

Read-only survey of the repository on 2026-12-22 (branch `voxel/foundation`, HEAD f58d919), done
before planning Minecraft-style flowing water as a generic, pack-declared fluid component. Nothing
was compiled or run. Line numbers are those of that HEAD.

Vocabulary: the engine must say `fluid` (or `liquid`), never `water`, `lava`, `ice`, `ocean`,
`river` (section 13). "Fluid" below means the generic mechanism; "water" means the game pack's
first fluid.

---

## 0. Summary: what exists today

- **No water block exists.** `content/mossholm/blocks/` holds only `air.ron`; the 92 files of
  `content/mossholm_survival/blocks/` hold no water, lava or ice. A texture
  `content/mossholm_survival/assets/textures/blocks/water.png` (32 x 32 RGBA) ships unused: see
  `crates/game_content/src/appearance.rs:1103` ("Water waits for the translucent bucket", a test
  asserting it is not loaded), `crates/game_client/src/content.rs:303` (test comment, "clay and
  water, which no block uses yet"), `crates/game_content/src/test_support.rs:306` (listed in
  `GAME_TEXTURE_FILES`).
- **`LIQUID` was never implemented.** `crates/game_voxel/src/registry.rs:77-80`: bit 5 stays
  reserved for `LIQUID` (ADR 0017, ADR 0033 decision 7). `BlockFlags::KNOWN` (`:91-99`) does not
  include it. `docs/ARCHITECTURE.md:67` and `docs/GLOSSARY.md:150` say "`LIQUID` (planned, ADR
  0017)"; `docs/GLOSSARY.md:118` defines "Static water" as if decided.
- **ADR 0017 (`docs/adr/0017-static-water.md`) is Proposed, never implemented, and partly
  obsolete**: it names `core:water` in `content/core/` (the engine pack is now `mossholm`, and the
  engine may not name game content: ADR 0039, INV-16); it chose static water, no flow, no swimming,
  no building in water. Flowing water reverses its central choice (option 2 there, rejected):
  **a new ADR superseding 0017** is needed (skill `write-adr`).
- **Under the sea level there is air.** `content/mossholm_survival/worldgen.ron:9` `sea_level: 0`;
  its only use is the shore rule: columns whose top block is at most `sea_level + 1` get
  `shore_block` (sand) as top and filler (`crates/game_worldgen/src/lib.rs:589-598`
  `layers`). The `base_height` spline goes down to y -48 (deep ocean, `worldgen.ron` lines ~40-47),
  so today's oceans are dry sand basins up to 48 blocks deep. The `worldmap` example paints them
  blue (`crates/game_worldgen/examples/worldmap.rs:271-352`, `WATER` colour `:608`), the game does
  not.
- **Every "water" mention in code** is a test (`crates/game_sim/src/edit.rs:726-790`: a synthetic
  `mossholm:water` block with `replaceable`, proving "the liquids' rule": replacing needs no
  `BREAKABLE`), a comment (`crates/game_voxel/src/mesher.rs:877-879` `ponytail:` "add a rule for
  transparent and fluid blocks when they arrive"), the map example, or docs.

### Decisions already recorded that constrain the design

| Where | What it says |
|---|---|
| ADR 0033 decision 4 (`docs/adr/0033-block-states-and-components.md:46`) | **No `waterlogged` property.** The name `contains_fluid` is reserved; "the fluids ADR decides a separate layer". |
| ADR 0033 decision 7 (`:49`) | Bit 5 reserved for `LIQUID`; flags widen to `u16` when another is needed, a hash version bump each time. (It also says `CONNECTS` bit 7, but the code put `CUTOUT` on bit 7: `registry.rs:83`. Bit 5 is the **only** free bit.) |
| ADR 0036 consequences and open point 8 (`docs/adr/0036-...md:95`, `:120`) | "The second layer is the fluid layer's mechanism with a separate storage": a fluid must **not** compete with a mixed slab for the second layer (`reports/Cases à deux matériaux.md:124`: "a lone half plus water must not compete for one slot"). Bedrock and Vintage Story 1.17 keep fluids in their own layer (same report `:35`). |
| ADR 0034 `:240` | "Liquids sharing a cell with a block (ADR 0017): not in B3." |
| ADR 0022 `:41`, amendment `:104` | Buckets `opaque | cutout | translucent`, the third with `AlphaMode::Blend`, sorted per chunk; "`translucent` waits for water". Stage C (animated textures, "our own wrapped time") never done. |
| ADR 0042 `:42`, `:92` | `attenuation(...)` for leaves and water "later"; open: "whether sky light loses a level through leaves and water (Minecraft Java does), decided when those blocks exist". `:155`: "trees and water must keep [every generated solid a blocker] true or be counted". |
| ADR 0029 `:47-49`, INV-30 | No random ticks, no sweep over loaded blocks; block updates from events through a budgeted queue; lasting processes caught up when loaded. Flow must be event driven and budgeted. |
| ADR 0044 `:47` | Shader packs (water effects among them) come after Options **and water**: base water is plain shading. |
| Report `reports/Block states B1.md:243`, `:309` | Waterlogging gets no property (`waterlogged=true` alone is 10,488 vanilla states); a fluid layer later. |
| Report `reports/Grass as plant blocks.md:72` | Replaceable: one flag now; "graded integer (Vintage Story) once water flows" (`buildable_to` vs `floodable`, Luanti). |
| Roadmap | No "Water" row exists. Waiting on water: Caves **C11** "then water" (`docs/ROADMAP.md:96`, `docs/specs/caves.md:46` "flooded caves (ADR 0017)"), Forests **F5** mangroves (`:97`, `docs/specs/forests.md:10,57`), **Shader packs** "after Options and water" (`:101`), **G4** "ocean algae need an underwater state" (`:103`), **D04-1** "Liquids in a partial cell: ADR 0017's follow-up" (`:121`), **D06** "aiming through water: a test before water content" (`:136`), **V5** swim animations still to design (`:215`). |

---

## 1. Block data model (`game_voxel` registry, `game_content` blocks and components)

### What exists

- `BlockFlags(u8)` (`crates/game_voxel/src/registry.rs:63-107`): `SOLID` 0, `OPAQUE` 1,
  `BREAKABLE` 2, `PLACEABLE` 3, `UNKNOWN` 4, (5 reserved `LIQUID`), `REPLACEABLE` 6, `CUTOUT` 7.
  `KNOWN` at `:91`; `BlockRegistry::new` refuses unknown bits (`RegistryError::UnknownFlags`).
  A new flag joins `KNOWN` and bumps `CONTENT_HASH_VERSION`.
- Per-type, per-state compiled columns in `BlockTypeDef` (`crates/game_voxel/src/registry/state.rs:43-93`):
  properties, shapes per state, corners, connections, `swing`, `joins`, `light` per state,
  `sky_cap` per type, `branching`. `MAX_STATES_PER_BLOCK = 64` (`state.rs:19`).
  Registry accessors: `sky_cap` (`registry.rs:1127`), `emission` (`:1139`), `occluded_faces`
  (`:1069`), `flags`/`is` (`:1305`, `:1312`), `collision`/`selection` and their `_at` variants
  (`:760-855`, `:1045`), `branch`, `variant_at` (`:917`).
- `game_content` block file (`crates/game_content/src/blocks.rs:59-93` `BlockEntry`): `solid`,
  `opaque`, `breakable`, `placeable`, `render: opaque | cutout` (`Render`, `:34-43`; cutout and
  opaque refused together `:239-241`), `color`, `properties`, `default`, aliases, `tags`,
  `components`, `permutations`. `state_defs` (`:107-140`) compiles flags per state.
- Components (`crates/game_content/src/blocks/components.rs`): closed enum `Component` (`:71-216`:
  `orientable`, `half`, `half_cell`, `replaceable`, `requires_support`, `connects`, `shape`,
  `support`, `corners`, `swing`, `joins`, `connected`, `tapered`, `light`, `sky_cap`,
  `branching`, `collapse`, `placed`, `script`), each classified by the exhaustive `scope`
  (`:311-332`: `Trait`, `Shared`, `Server`), `per_type` (root only), `generated` (the property a
  trait generates). Reserved property names `RESERVED` (`:50-57`: `facing`, `axis`, `half`,
  `half_cell`, `radius`, `placed`). Integer properties already exist (`PropertyKind::Int(lo, hi)`,
  used by `branching`'s `radius`).
- Snapshot and hash: `crates/game_content/src/content_hash.rs:24` `CONTENT_HASH_VERSION = 4`; each
  type's per-type data is appended in a fixed order (sky cap then branching: `content_hash.rs:144-155`,
  `snapshot.rs:69`, `:122-125`, decoder `:529-565`). The preimage layout is pinned
  (`snapshot/tests.rs:153-184`) and watched by `cargo xtask protocol-check` (a layout change is a
  protocol bump).
- Report (`src/report.rs`) attributes every preimage byte (`every_preimage_byte_is_attributed`).

### What a fluid component needs

- **A component, not a block name.** E.g. `fluid(spread: 7, ...)` (a mechanism; the survival
  pack's `water.ron` declares it). Engine-side questions: which fields are per type (the fluid's
  identity/group, horizontal reach, tick delay, whether two sources make a source, its
  `sky_cap`/attenuation) and which per state (the level).
- **Level 0 to 7 per state**: a trait generating a reserved integer property (e.g. `level`,
  `int(0, 7)`, plus a `falling`/vertical bool as Minecraft's levels 8-15) fits easily under 64
  states (16 states). Add the name to `RESERVED`, give the trait its `generated` arm, a `scope`
  arm (Shared: the client must read it to mesh and to predict swimming), a `kind`, the
  `per_type` rule, a compiled column in `BlockTypeDef` (like `branching`), the snapshot and hash
  layout after branching (`CONTENT_HASH_VERSION` 5), the report's bytes and lines, and the
  compare's change kinds (`report/compare.rs`).
- **Flags**: `LIQUID` on bit 5 (the reservation) is the last free bit. A translucent render
  bucket needs either a `render: translucent` that is not a flag (a per-type byte in the
  snapshot), or flags widened to `u16` (ADR 0033 decision 7: snapshot layout, hash version, golden,
  protocol bump). Recommendation to evaluate: `LIQUID` = bit 5, render bucket as a two-bit field
  (opaque/cutout/translucent) rather than one flag per bucket.
- **Coexistence ("waterlogged")**: three representations are possible; the ADRs already lean
  toward the third.
  1. Fluid as an ordinary block in layer 0 (Minecraft Java without waterlogging). Simplest:
     every existing reader sees it; but a fence, slab, stair or plant can never be under water,
     and a waterloggable property would multiply states (ADR 0033 refused it).
  2. Fluid in the existing second layer (ADR 0036). Refused by the ADR: it would compete with a
     mixed slab pair; `normalize_cell` (`crates/game_voxel/src/cell.rs:113`) only admits two
     `half_cell` halves; `Cell { first, second }` (`cell.rs:24-27`) has no room for a third part.
  3. **A third, fluid layer per chunk** (Bedrock, Vintage Story 1.17; ADR 0036's "separate
     storage"): an `Option<ChunkStorage>` of fluid-state ids, absent where no fluid, uniform for
     a sea chunk (cheap: `ChunkStorage::Uniform`). Layer 0 then holds air or a block, and a block
     declares whether it may share its cell with a fluid (the reserved `contains_fluid`
     component name, ADR 0033 decision 4). Every consumer that reads `Cell` must learn the fluid
     part: this is the "about thirty files" kind of change ADR 0036 made for slabs (storage,
     codec boundary, persistence, wire, `VoxelWorld`, padded sample, client pending edits).
- `Cell` becomes `{ first, second, fluid }` or a parallel `fluid(pos)` read; decide whether
  `VoxelWorld::cell` returns the fluid (one normalized value, one rule, as ADR 0036 insisted) or a
  separate accessor. One rule should say which (block, fluid) pairs exist (a solid full cube never
  holds a fluid; a `contains_fluid` block may; air may).

### Risks

- Option 1 is cheap now but contradicts ADR 0033 and 0036; option 3 is a wide change (every
  layer path) and costs a migration and a protocol bump. The planner must pick before stage 1.
- The 64-state cap is fine for a fluid alone; it is the reason a waterlogged property on other
  blocks is excluded (stairs already use `facing` x `half` x corners variants derived, not stored).
- `ADR 0033` text vs code drift on bit 7 (`CONNECTS` vs `CUTOUT`): fix the ADR while amending.

---

## 2. Chunk storage and layers (`game_voxel`)

### What exists

- `ChunkStorage { Uniform, Paletted, Direct }`, compacted forms, `from_fn` for whole writes
  (`crates/game_voxel/src/chunk/storage.rs`). Codec `crates/game_voxel/src/chunk/codec.rs`,
  `CHUNK_FORMAT_VERSION = 1` (`:25`), shared by wire and disk; zstd in `compression.rs`.
- The second layer: `VoxelWorld` keeps `second_layer` per chunk (`crates/game_sim/src/world.rs:41-150`:
  `block`, `second`, `cell`, `set_cell`, `set_block` clearing the second part, `second_layer`,
  `insert_chunk_with_parts`). Mixed cells are read whole by collision, occlusion, support, sight,
  light (`cell.rs:148` `cell_collision`, `:176` `cell_occluded_faces`; `light/world.rs:207-225`
  `light_cell`; `chunk/connectivity.rs:75`; `chunk/supports.rs`; `light/sky.rs`).
- `chunk/removal.rs` (ADR 0037) removes missing content from both layers;
  `chunk/columns.rs:138` `differing_columns` compares layers for column consumers.

### What must change (option 3)

- A fluid layer beside `second_layer` in `VoxelWorld`, with the same `Arc` sharing rules (mesh
  tasks and the light thread take snapshots; `Arc::make_mut` only on real writes).
- `PaddedChunk` (`mesher.rs:98`, `with_seconds` `:201`) gains the fluid layers of the 27 chunks;
  `Neighbourhood` sampling as for seconds.
- `remove_blocks` (ADR 0037) must clear a removed fluid; `world-check` counts fluid cells of
  missing ids.
- `differing_columns` (`ColumnLayers`) for the far view and sky consumers.

### Risks

- Memory: an ocean chunk is `Uniform(fluid)` in its fluid layer and `Uniform(AIR)` in layer 0:
  negligible. A coast chunk is two paletted layers.
- Every "one id per cell" path must be found; ADR 0036 listed them (storage, codec boundary,
  persistence, wire, `VoxelWorld`, padded sample, client pending edits).

---

## 3. World generation (`game_worldgen`, `worldgen.ron`)

### What exists

- `sea_level` in `WorldgenSettings` (`crates/game_content/src/worldgen.rs:86-91`, validated
  `:364`), stored by the generator (`crates/game_worldgen/src/lib.rs:93-95`, `:202`), used only
  for the shore layers (`:589-598`) and cave entrances (`crates/game_worldgen/src/caves/entrances.rs:206-234`:
  a mouth must be at least `above_sea` over the sea).
- Pass order in `fill_chunk` (`lib.rs:502-567`): terrain column by column (layers from the air
  above), then features pasted "only into terrain air" (`:553-556`), then caves carved (`:557-565`).
  Early exits in `generate_chunk` (`lib.rs:404-482`): a chunk above every column's top (plus
  features' reach) is `Uniform(AIR)`, below is `Uniform(default_block)`.
- Caves are sealed from above (`clearance` below each column's band), entrances only above the
  sea; trees anchor on `ground` keys, never in breached columns.
- Tops: `column_tops` (highest sky blockers), `feature_tops` (highest generated block),
  `breached_tops` (`lib.rs:270-396`), read by the server's sky prediction and spawn.
- Goldens on frozen copies (`tests/data/worldgen*.ron`), `generation_work_is_pinned`,
  `tests/supports.rs` (nothing generated stands unsupported), `GENERATOR_VERSION = 1` (`lib.rs:55`).
  `worldgen.ron` `version: 11` (`:7`); a changed shipped file bumps it and existing worlds are
  refused (the owner's policy while unpublished).

### Where a fluid goes

- **Sea (global rule)**: fill air at or below `sea_level` with the pack's sea fluid, in columns
  whose terrain top is below the sea (no flooded pits inland; ADR 0017's rule), as a pass after
  terrain and features, before or after caves (caves are sealed, so they never meet the sea;
  keep it a proven property). New setting e.g. `sea: Some((fluid: "ns:fluid", level: 0))`
  (the block by name, the engine never names water).
- **Early exits** must widen: a chunk above every column top but below sea level is no longer
  `Uniform(AIR)`. In option 3 it is `Uniform(AIR)` plus a `Uniform(fluid)` fluid layer: the
  generator returns two storages (today `generate_chunk -> ChunkStorage`). `early_exits_agree_with_the_full_fill`
  must cover it.
- **Lakes, rivers, aquifers**: research notes
  `research_notes/Voxel procedural generation design/water_caves_erosion.md` section 1 (Minecraft
  aquifers: a 16x12x16 cell grid, floodedness thresholds, barriers; "flowing fluids at a
  boundary get a scheduled tick after generation", all other generated fluid still) and section 2
  (rivers need a global coarse precompute: ADR 0016, not implemented). C11 "flooded caves" and
  aquifers are later stages.
- **Generated fluid must be still**: no generated fluid next to generated air at the same level,
  otherwise every chunk load owes flow checks (section 5). Equivalent of `tests/supports.rs`:
  "no generated fluid can flow".
- **Shore and features**: trees anchor on grass/podzol keys; with water, a feature never anchors
  under the sea (ground below sea level is sand today, so no kind uses it, but a pack might);
  mangroves (F5) want roots into shallow water.
- Spawn (`crates/game_server/src/world/spawn.rs:73` `spawn_feet`, `:107` `nearest_clear`): the
  column nearest the origin; it can now be under the sea. Needs a "dry ground" rule.

### Risks

- Golden churn: every frozen file's chunks below y 0 change if the frozen settings gain a sea;
  keep the sea optional (`None` = as before) so the terrain goldens hold, as caves did.
- Census (`worldmap --census`): sea chunks become non-uniform in layer 0 only if the fluid lives
  in layer 0 (option 1): a sea chunk mixed with terrain is a palette of 3-4 ids, small.
- Cave entrances near the coast: `above_sea` already keeps mouths above the sea, but aquifers
  later must not breach into caves (Minecraft 1.18's problem, `reports/Voxel cave generation.md:45`).

---

## 4. Far view (ADR 0046)

### What exists

- `game_voxel::far` (`crates/game_voxel/src/far.rs`, `Top` `:114`): a tile sample is one top
  height and one top block; `mesher/surface.rs` draws it opaque, sky 15.
- `crates/game_worldgen/src/far.rs`: exact path from `feature_tops` and the generated chunk's
  block; estimated path from `estimate` and the biome's top block. Server stages L4 to L8 are not
  built yet (`docs/specs/far-view.md`); L3 stored `column_surface` rows
  (`crates/game_persistence/migrations/20261221120000_column_surface.up.sql`).

### What must change

- The top of a sea column is the fluid surface: `feature_tops` / the estimated path take
  `max(top, sea_level)` and the fluid block where the sea covers it; option 3's fluid layer must be
  read by the exact path and by the stored edited columns (`column_surface`: an edit draining or
  filling a column changes its top).
- L7's far shader: a fluid top drawn opaque (simplest) or in a translucent far bucket; the sea
  floor under it is not in the tile (one top per sample).

### Risks

- If water flows on the server, every flow change near the surface is a surface change for the
  far view (L4's dirty queue with coalescing must absorb flow cascades).

---

## 5. Server block updates, flow simulation and catch-up (`game_server`)

### What exists

- **Event-driven support queue** `crates/game_server/src/edit/updates.rs` (whole file, 329 lines):
  `BlockUpdates` (`:47-62`: FIFO `VecDeque` + `BTreeSet` dedup, `MAX_QUEUED_BLOCK_UPDATES`
  65,536, overflow handed to the catch-up), `dependents` (`:286-297`, the cells whose needed face
  touches a change), `support_of` (`:303-319`: `Nothing`, `Stands`, `Lost`, `Unknown(chunk)`).
  Defaults `block_updates_per_tick` 256 / ceiling 4,096 (`:31-34`), `support_catch_up_per_tick`
  256 / 4,096 (`:40-44`).
- **Catch-up (ADR 0038)**: `SupportCatchUp` (`updates.rs:81-233`): candidates by chunk, cells
  parked against an unloaded chunk (`park`), held by the modified-chunk cap (`hold`,
  `release_held`), forgotten at unload, rebuilt from `game_voxel::scan_supports`
  (`chunk/supports.rs`) at every acquire, off the tick.
- **Frame settlement** `crates/game_server/src/edit.rs`: `FrameEdits` (`:418-439`), `record`
  (`:671-691`: revision bump, `EditRecord { pos, revision, block, second }`), `settle`
  (`:706-759`: direct consequences of the players' edits whatever the budget, then the queue under
  `budget`, then the catch-up under its own budget), `break_if_unsupported` (`:770-815`: the
  template of a server-made change: modified-chunk cap and `hold`, cached message checked before
  writing, `set_block`, `mark_modified_by(chunk, None)`, `record`), `encode` (`:820`: each touched
  chunk re-encoded once per frame), `journal` (`:835`), `update_sky` (`:844`), `changes_for`
  (`:871-899`), `collapse_messages` (`:935`), `block_changed` (`:1012`: `BlockChanged` or
  `CellChanged`).
- **Collapse (ADR 0045)** `crates/game_server/src/edit/collapse.rs`: one bounded server event
  sent as `StructureCollapsed` then `BlocksChanged` batches; INV-32 all-or-nothing.
- Config rows in `crates/game_server/src/config/settings.rs` (`server_settings!` table `:316`;
  `block_updates_per_tick` `:647`, `support_catch_up_per_tick` `:658`, `collapse_max_cells`
  `:668`; read into `WorldLimits` `:1555-1557`).

### What flow needs

- **A fluid update queue with delays.** `BlockUpdates` is a FIFO without time; Minecraft water
  ticks every 5 game ticks (lava 30), so flow needs a **scheduled** queue keyed by due tick
  (`BTreeMap<Tick, BTreeSet<BlockPos>>`, deterministic order), its own budget
  (`fluid_updates_per_tick`, a `server_settings!` row with a ceiling), a bound on queued cells
  with overflow to a catch-up, never dropped.
- **Triggers**: every change recorded in `FrameEdits::record` (players' edits, support breaks,
  collapses, flow itself) queues the fluid cells next to it (a `dependents`-like neighbour scan,
  at most six lookups). A hook beside `update_sky` (`edit.rs:844`) and `updates.changed`.
- **Flow rule** (pure, in `game_voxel` or `game_sim` so tests and possibly the client can share
  it): down first, then sideways toward the nearest drop within reach (Minecraft's 4-block search),
  level decreases by one per block, two sources make a source (a per-type setting), a fluid cell
  with no feeding neighbour recedes. Writes go through the same path as `break_if_unsupported`
  (cap, cached message, record, journal).
- **Unknown neighbours**: flow into or from an unloaded chunk must park like `Support::Unknown`
  (`updates.rs:75`); never flow into a chunk not known.
- **Catch-up on load (ADR 0038 pattern)**: a loaded chunk owes the flow checks of fluid cells
  that can move (next to air or a lower level), interior and borders, computed off the tick at
  acquire (a `scan_fluids` beside `scan_supports`), integrated by `SupportCatchUp::integrated`'s
  pattern. Generated chunks owe nothing if generation only writes still fluid (section 3).
- **INV-30**: the cost per tick is the budget, never the loaded world; a large flood (a broken
  dam, a source poured into a cave) is spread over ticks. A spread cap per event may be needed.
- **Cascades into the modified-chunk caps**: every flowed cell marks its chunk modified
  (`max_modified_chunks` default 4,096, ceiling 16,384, `crates/game_server/src/world/unload.rs:57-59`);
  flow past the cap must be held (`hold`) as support breaks are.
- **Collapses**: a fluid component would be server scope for its timing data but shared for its
  states (the client meshes levels).

### Risks

- Journal growth: each flowed cell is a `chunk_edits` row; `DEFAULT_CHECKPOINT_EDITS = 256`
  (`crates/game_server/src/world/save.rs:74`) means a flooded chunk checkpoints quickly (fine, but
  measure); per-cell rows in a big flood may dominate the tick's batch.
- Revisions: each cell change bumps the chunk revision by one; clients check `revision + 1`
  (`BlockChanged`) or `revision - (len - 1 - i)` (`BlocksChanged`). A flow tick changing many cells
  of one chunk should go as one batch message (section 7).
- Determinism is not required on the server (it is authoritative), but a fixed order keeps tests
  exact (`BTreeMap`, never `HashMap` iteration).
- Load test (ADR 0030): bots never cause floods; a flood scenario needs its own measurement.

---

## 6. Persistence (`game_persistence`)

### What exists

- Migrations `crates/game_persistence/migrations/`: `20261218120000_mixed_cells.up.sql` added
  `chunk.parts` + `parts_codec` (CHECK length 1 to 65,825) and `chunk_edits.second` (0..65,535);
  its down migration refuses a world holding a second part. Later: `chunk_sky`
  (`20261220120000`), `column_surface` (`20261221120000`).
- `JournalEdit { chunk, revision, local, block, second }` (`crates/game_persistence/src/chunk/batch.rs:10-19`),
  `TickBatch` (`src/batch.rs:18-33`: players, edits, checkpoints, sky, surface, saves,
  permissions), all in one transaction per tick.
- Server side: `restore`/`replay` (`crates/game_server/src/world/acquire.rs:378`, `:430`) replay
  both layers and check every id and mixed cell; `checkpoint_from` (`world/save.rs:580`) takes the
  cached `ChunkData`.

### What must change (option 3)

- A new migration (never edit a committed one): `chunk.fluids BLOB NULL` + codec column with its
  CHECK, `chunk_edits.fluid INTEGER NOT NULL DEFAULT 0`; down migration refusing a world holding
  fluid (as mixed cells did).
- `JournalEdit.fluid`; `restore`/`replay` replay three layers and check fluid ids against the
  world's registry (a fluid id must be a fluid state; a block holding a fluid must allow it).
- The catch-up of flow (section 5) is rebuilt from the chunk at load: nothing new to persist for
  pending flow if generated fluid is still and every flow change is journaled (ADR 0038's
  argument). Minecraft persists `fluid_ticks`; ADR 0038 chose rebuild over persist.

### Risks

- Option 1 (fluid in layer 0) needs no migration at all: the tradeoff to weigh.

---

## 7. Protocol and wire (`game_protocol`, `game_net`)

### What exists

- `PROTOCOL_VERSION = 14` (`crates/game_protocol/src/lib.rs:58`), v14 still **unreleased** with
  many changes folded in (`crates/game_protocol/PROTOCOL_CHANGELOG.md` top entry): a fluid change
  could be folded into v14 too if it lands before a release, or be v15.
- `WorldToClient` (`crates/game_protocol/src/world.rs:29-122`): `ChunkData { pos, revision,
  payload, parts: Option<ChunkPayload>, sky }`, `BlockChanged`, `CellChanged { first, second }`,
  `SkyChanged`, `StructureCollapsed`, `BlocksChanged { chunk, revision, cells:
  BoundedList<ChangedCell, 128> }` with `ChangedCell { index: u16, block: BlockId }` (single
  block per cell, `MAX_CHANGED_CELLS = 128` to stay under 1,200 bytes, `:126-134`). Variants
  appended only (INV-06). Registered once (`crates/game_net/src/protocol.rs:95`).
- `MoveInput` buttons (`crates/game_protocol/src/input.rs:46-68`): all 8 bits used (`FLY` is bit
  7); swimming can use `JUMP` (up) and `SNEAK` (down) as flight does.
- Bots match some variants (`crates/game_bots/src/bot.rs:246-248`) with a catch-all.

### What must change

- `ChunkData` gains the fluid layer (`fluids: Option<ChunkPayload>`, appended) in option 3.
- Cell changes with a fluid: either a new `FluidChanged`/`CellChanged` with fluid, or a
  `FluidsChanged { chunk, revision, cells }` batch (flow changes many cells of one chunk per
  tick: the `BlocksChanged` shape, but carrying fluid ids; a new `ChangedFluid { index, fluid }`
  keeps 6 bytes a cell). The collapse batch carries single blocks only: it cannot carry flow.
- `EditAck` refusal's `actual` cell (`actual`, `actual_second`) gains the fluid part.
- Registry snapshot: the fluid component's column (section 1) and the `LIQUID` bit (a flag joining
  `KNOWN` changes the snapshot's meaning: protocol entry, as `REPLACEABLE` did).
- `MoveState`/`MoveAbilities` (replicated, postcard field order is wire format,
  `crates/game_sim/src/physics/player.rs:160-191`): a swim state that affects the next tick
  must live in `MoveState` (a new field at the end = protocol bump) or be derived from the world
  each tick (no wire change).
- Goldens (`crates/game_protocol/tests/snapshots/`, `game_net`'s
  `wire_format__golden_registration_order.snap`), changelog entry, `cargo xtask protocol-check`.
  No new channel needed (`WorldChannel` carries cell changes in order with chunks); a new channel
  would need an ADR (INV-06).

### Risks

- Bandwidth: a flood broadcast to every holder of the chunk; flow at 6 Hz on many cells could
  exceed the link's budget (`streaming_bytes_per_tick`). Batch per chunk per tick, and consider
  coalescing.

---

## 8. Shared simulation (`game_sim`): movement, swimming, edits

### What exists

- `step_player` (`crates/game_sim/src/physics/player.rs:249-403`): fly or walk, `move_aabb`
  against collision boxes, step-up (`:339-353`), ground snap (`:354-382`), freeze on unknown
  cells. `walk` (`:407-447`): ground/air momentum and acceleration, jump with buffer and coyote
  time, then `vel.y = (damp(vel.y, VERTICAL_DRAG) - GRAVITY).max(-TERMINAL_FALL_SPEED)` (`:444`).
  Constants per tick at 30 Hz (`:34-98`), Q16 factors, no transcendental functions (ADR 0007).
- Collision `crates/game_sim/src/physics/collision.rs`: `move_aabb` (`:56`), `step_up` (`:181`),
  `overlaps_solid` (`:295`), `block_collides` (`:312`), `collision_in` (`:340`). A non-`SOLID`
  block with empty collision is passed through like air.
- Edits: `try_edit` (`crates/game_sim/src/edit.rs:110`), `try_edit_by` (`:123`), `edit_cell`
  (`:248`); resolver `crates/game_sim/src/edit/resolve.rs:127-175`: a `REPLACEABLE` aimed cell is
  replaced; otherwise the aimed block must be `SOLID` (`:150-154`, `NoSupport`), and the neighbour
  must be air or `REPLACEABLE` (`:161`), else `Occupied`. Test of "the liquids' rule"
  (`edit.rs:726-790`).
- `placement_state` (`crates/game_sim/src/placement.rs`) knows traits by their reserved names.

### Swimming: where it hooks

- `step_player_with` chooses fly or walk at `:305-328`: a third branch, "in fluid", decided from
  the world (fluid at the feet or the eyes: a cell query on `VoxelWorld`, the same on client and
  server, so prediction holds), with buoyancy/drag constants (`SWIM_*` beside `FLY_*`, sim
  constants, never server settings), `JUMP` up and `SNEAK` down. On ground or not, step-up and
  ground snap rules need a decision in fluid (Minecraft: no step-up in water; climbing out at an
  edge is a jump).
- `MoveState::on_ground`, `coyote_ticks`, `jump_buffer_ticks` interact with leaving the water at a
  shore; a proptest that a tick in fluid never ends inside a collision box, as the step tests do.
- `docs/adr/0008` gets an amendment (swimming changes the predicted controller; tested in replay,
  ADR 0017 already said so).
- Client prediction never simulates flow: a cell the server fills a few ticks later arrives as a
  change; the local player's swim state follows the world it holds (a flood arriving mid-jump is a
  small misprediction, accepted like other server changes).

### Edits with fluids

- Placing into a fluid cell: today `REPLACEABLE` replaces whatever is there. With a fluid layer,
  placing a block writes layer 0 and either keeps the fluid (`contains_fluid` block) or clears it.
  Breaking a block that held a fluid leaves the fluid.
- Placing **against** a fluid: the resolver requires a `SOLID` aimed block (`:150`); the aim
  passes through fluids (section 10), so the aimed block is the one behind: unchanged.
- Buckets (taking or pouring a source) need items (phase 5, `I0`+): out of the first stages; a
  creative/test path (a command, or a placeable source block) is needed to test flow.
- `neighbours_obstruct` and `ObstructedByPlayer`: a fluid never obstructs a placement (no collision).

### Risks

- Determinism: swim constants must be integer Q16 like the rest; no `exp` drag.
- If the fluid is read from a separate layer, `VoxelWorld` must expose it to the simulation with
  the same unknown-chunk semantics (`None` = unknown, never "dry").

---

## 9. Client meshing and rendering (`game_voxel` mesher, `game_client/src/terrain`)

### What exists

- Meshers: `mesh_naive` (`crates/game_voxel/src/mesher.rs:881`), `mesh_greedy`
  (`mesher/greedy.rs:67`), proved equal by `unit_faces`. Face hiding by `hidden_faces`
  (`mesher.rs:646`), AO only by cells occluding all faces (`occludes_all` `:640`), boxes for
  non-full selections (`drawn_as_boxes` `:606`, `push_boxes` `:667`). Same-kind culling only for
  cutout blocks, keeping one inner layer (`culled_by_its_kind` `:619-635`). The `ponytail:` at
  `:877-879`: two touching non-opaque blocks keep their shared faces.
- Buckets: `ChunkMesh` (`mesher.rs:235-263`), `split_cutout` (`:274`) splits by the quad's first
  block flag; greedy `FaceKey` bit 56 = cutout (`greedy.rs:210-236`), bits 57-63 free.
  `mesh_known_empty` (`mesher.rs:845`) must stay conservative and tested against `mesh_greedy`.
- Client: `Bucket { Opaque, Cutout }` (`crates/game_client/src/terrain/chunks.rs:67-72`), entities
  keyed `(ChunkPos, Bucket)` (`:80`), `CutoutMaterial` (`:192`), `apply` (`:307-310`),
  `build_mesh` (`:361-385`, calls `split_cutout` at `:372`), `fall.rs:158` too.
  `create_material` (`crates/game_client/src/terrain/material.rs:170-215`): one
  `TerrainMaterial` opaque, a clone with `AlphaMode::Mask` (`:211-214`); no prepass, no shadows
  (ADR 0044). Shader `crates/game_client/src/terrain/terrain.wesl` (`alpha_discard` `:146`),
  `vertex.wesl`, `block_uv.wesl`; shading `crates/game_client/src/shading/lighting.wesl`
  (`shade_lit`).
- Packed vertex (`crates/game_client/src/terrain/vertex.rs:1-20`): 12 bytes, word 0 position in
  sixteenths (10 bits each, 0..=512) + AO; word 1 face (3), flags (5, all used:
  `FLAG_BITS` `:45`), layer (8), block id (16); word 2 light bytes. Tints per block id from the
  65,536-entry `BlockTints` buffer (binding 112), held light at 111, shading look at 110.
- No animated textures (ADR 0022 stage C not done); textures 32 x 32 each.

### What must change

- **Translucent bucket**: `ChunkMesh::split_cutout` → a split by bucket (opaque, cutout,
  translucent); `FaceKey` bit 57 (a translucent face never merges with another bucket); client
  `Bucket::Translucent`, a third shared material (`AlphaMode::Blend`), `BuiltMesh` gains a field,
  `ChunkEntities` and `MeshSize` counters, `fall.rs`.
- **Same-fluid culling**: faces between two cells of the same fluid are never drawn (all inner
  faces, unlike leaves); a fluid face against an opaque face is hidden; an opaque face against a
  fluid is drawn (seen through). Both meshers, the `unit_faces` oracle, `MESH_SIZE_GOLDEN`.
  `mesh_known_empty`: a uniform fluid chunk under uniform same-fluid or opaque neighbours is empty
  (an ocean's deep chunks), keep it conservative.
- **Surface height by level**: Minecraft draws a source's top at 14/16 and a flowing cell's top
  from its corners' averaged levels (sloped). Sixteenths fit the packed vertex exactly; a sloped
  top is a non-planar quad per cell, so fluid tops go through a dedicated path (never greedy-merged
  unless equal heights), like `push_boxes`.
- **Flow direction and animation**: no free vertex bits (flags full, layer 8 bits). The block id is
  in the vertex: per-block data (is fluid, animation frames, flow) can come from a storage buffer
  indexed by block id, as `BlockTints` does; a time uniform for scrolling. A flowing face's direction
  per cell could be derived in the shader from neighbours only with extra data: decide
  "still texture first" vs flow animation.
- **Water inside a fluid layer** (option 3): the mesher draws the fluid part of each cell after
  the block part, sharing culling rules with layer 0 (a slab under water shows its top through the
  fluid).
- Underwater view: camera eye in a fluid cell → fog colour and range change (`shading/fog.rs`
  `fit_fog` `:57`, `FogSettings` `:23-40`, camera `DistanceFog` in `crates/game_client/src/lib.rs:198`),
  inner surface faces visible from below (draw the top face both ways or a back face).

### Risks

- **Sorting**: Bevy sorts transparent entities per entity (per chunk); a chunk's own overlapping
  water faces are not sorted. ADR 0017 marked this **not verified** for Bevy 0.20; check the
  current Bevy docs (context7) before choosing Blend vs order-independent transparency.
- Batching: a third material is a third batch (`reports/Rendering performance.md:34`: what breaks
  batching); a per-chunk material must never appear.
- `face_block` in the shader finds a face's cell from its plane rounded to a sixteenth: a sloped
  fluid top is off-plane; the provenance rule must still pick the right cell (mirror test
  `a_face_inside_its_cell_belongs_to_that_cell`, `material.rs:342`).
- Shader errors only show at runtime (PITFALLS 2: "a shader compiles only when the game builds its
  pipeline"): prove on the real binary (`cargo xtask menu-check`, `debug-running-game`).

---

## 10. Aim ray and camera

### What exists

- `raycast_cells` (`crates/game_voxel/src/spatial/raycast.rs:134`, `RayCell` `:92`).
- Aim: `chunks::ray_cell` (`crates/game_client/src/terrain/chunks.rs:437-466`) returns `Empty`
  only for air; every other block is selected by its selection shape (`update_target`,
  `crates/game_client/src/player/aim.rs:42-56`). ADR 0017's `is_targetable` does not exist.
- Camera: `chunks::collision_cell` (`:397-420`) stops at collision shapes.

### What must change

- `ray_cell` returns `Empty` for a fluid (by the `LIQUID` flag, or because the fluid layer is not
  read by it in option 3); the roadmap's D06 asks "a test before water content".
- The camera passes through fluids already (no collision).
- Edit decision and inspector (`crates/game_client/src/debug/inspector.rs`,
  `game_content::describe_state`): show the fluid part of the aimed cell and the cell the eye is in.

---

## 11. Light (ADR 0042)

### What exists

- Rule in `crates/game_voxel/src/light/region.rs`: `LightCell { occludes, emission, sky_cap }`
  (`:25-47`), `sent` (`:181-205`): light crosses a face unless either side occludes it; one level
  less per cell; sky light falls at 15 without loss; a `sky_cap` cell caps the sky entering it,
  and the sky falls without loss from capped cell to capped cell (an even shade under a canopy).
  Engine `light/world.rs` (`light_cell` `:207-225`, `most_sent` `:407`, `arrive` `:618`,
  `arrive_sky` `:782` with column-fill fast paths), window (`light/world/window.rs`), oracle
  proptests. Client thread `crates/game_client/src/terrain/light/worker.rs` (every world write:
  `store_chunk` `:84`, `write_cell` `:120`, `cell_written` `:127`).
- Server sky mask: blockers are cells hiding their top or bottom face
  (`crates/game_voxel/src/light/sky.rs:19-21` `is_sky_blocker`), integrated and updated by
  `crates/game_server/src/world/sky.rs` (`integrate` `:164`, `cell_changed` `:238`).

### What water should do

- A fluid occludes nothing (light, sight and culling see through it) and is no sky blocker, so the
  server's masks are unchanged by the sea.
- Minecraft Java dims sky light by one level per water block (`reports/Lumière des blocs et
  dynamique.md:11`), so the deep sea gets dark. Today's engine has no per-cell attenuation:
  `sky_cap` gives a flat cap (an ocean floor 40 blocks down as bright as the surface minus the
  cap). Options: `sky_cap` on the fluid type (works today, flat), or a new `attenuation`
  component (ADR 0042 `:42`) changing `sent`, the engine's fast paths (`arrive_sky`'s column fill,
  "falls at 15 without loss") and both oracles.
- Block light through water: Minecraft also attenuates block light in water; decide with the ADR
  amendment.
- Option 3: `light_cell` reads the fluid layer (the darker cap, as a mixed cell takes the darker
  part's, `:220-223`).

### Risks

- Performance: an ocean of attenuating cells defeats the uniform-chunk and column-fill fast paths
  (`canopy_arrive` was 0.70 ms vs `surface_arrive` 0.31 ms because the sky floods instead of
  filling columns; a sea is a canopy 48 blocks thick). Bench `benches/light.rs` with an ocean
  scenario before choosing attenuation; `perf gate` budgets.

---

## 12. Configuration (INV-22)

- Server file-only settings: one row of `server_settings!`
  (`crates/game_server/src/config/settings.rs:316`, e.g. `block_updates_per_tick` `:647`):
  `fluid_updates_per_tick` (default, ceiling), a fluid queue bound, a fluid catch-up budget,
  perhaps a per-event spread cap. The template (`config/server.ron.example`) regenerates
  (`cargo xtask config-template`).
- World/pack settings: the sea fluid and level in `worldgen.ron` (validated in
  `crates/game_content/src/worldgen.rs`, snapshotted in `world.ron`, `version` bump); a fluid's
  reach and tick delay in its block file (content, part of the hash if shared).
- Client: `client.ron` sections in `crates/game_client/src/settings/sections.rs` (`section!`
  blocks `:27-204`, table in `settings/layer.rs:121`): underwater fog (`fog` section), maybe
  water render options; ADR 0044's `ShadingSettings` has no `client.ron` section (art values).
- Simulation constants (swim speeds) are code constants in `game_sim` like `FLY_*`, not settings.

---

## 13. Engine names (`cargo xtask engine-names`, ADR 0039)

- `crates/xtask/src/engine_names/game_words.txt`: `water` (`:49`), `lava` (`:50`), `ice` (`:51`),
  `snow`, `ocean` (`:101`), `river` (`:103`), `beach`, `swamp` are game words (a plural matches
  too). `sea` and `lake` are **not** listed (`sea_level` is engine vocabulary). `fluid`, `liquid`,
  `flow`, `level`, `source`, `swim` are free.
- The scan covers every non-test `.rs` file under `crates/` (identifiers, strings **and
  comments**: `crates/xtask/src/engine_names.rs:1-16`); tests, examples and benches are exempt
  (the `worldmap` example's `WATER` is fine). `.wesl` shaders are **not** scanned: keep the rule
  there by hand.
- So: `LIQUID` flag, `fluid` component, `fluid` layer, `FluidUpdates`, `swim` constants; the pack
  file is `content/mossholm_survival/blocks/water.ron`.

---

## 14. Suggested stage boundaries (for the planner)

Each a commit with its failure modes as tests first (AGENTS.md "Before writing a step"):

1. ADR superseding 0017 (representation: layer 0 vs fluid layer; flow rule; light; render bucket;
   swimming), plus the owner's choices; ROADMAP row.
2. Content: `fluid` trait/component, `LIQUID` bit, level property, snapshot/hash/report; the
   survival pack's `water.ron` and appearance (still, no generation yet).
3. Storage and `VoxelWorld` (if fluid layer), codec boundary, removal, world-check.
4. Meshing: same-fluid culling, translucent bucket in both meshers and the oracle; client third
   material; aim through fluids (D06's test); underwater fog.
5. Generation: the sea (optional setting), early exits, "generated fluid is still" test, spawn on
   dry ground, far tiles' top.
6. Persistence and protocol (fluid layer payload, journal column, change batches, v14 fold or v15).
7. Server flow: scheduled queue, budget, triggers in `FrameEdits::record`, unknown-chunk parking,
   catch-up at acquire, caps; metrics counters; reviewer + `server-authority-review`.
8. Swimming in `game_sim` (ADR 0008 amendment), prediction tests in replay, client toggles.
9. Light through water (cap vs attenuation, measured).
10. Visual polish (animation, sloped tops), then lakes/aquifers (C11), mangroves (F5), algae (G4).

## 15. Open questions for the owner

- Fluid layer (ADR 0033/0036 direction) or fluid as a block in layer 0 first?
- Infinite sources (two sources make a third) on or off; flow reach 7 like Minecraft?
- Sky light: flat cap or one level less per block (cost measured first)?
- Flowing texture animation in base shading, or a still texture with a scrolling UV only?
- Does the first stage need buckets (items do not exist yet), or a debug/admin command to pour?
- Sea in existing test worlds: refused (the current policy) when `worldgen.ron` gains a sea.
