# Block behaviours, orientation, combined states and connected blocks (roadmap step B1)

Research date: 2026-12-11. Scope: how block behaviours are composed and declared (data vs code), which behaviour data
lives in `game_sim` (predicted) versus the server only, and how orientation, waterlogging-like combined states and
connected blocks are modelled. Implementation-ready recommendations for B1, feeding B3 (shapes), B4 (light), G4 (plants)
and B5 (block entities).

Read first and **not redone here** (already decided or sourced):
- ADR 0021 (Accepted 2026-12-08): one `BlockId` per state, state key `core:furnace[facing=north,lit=false]` persisted
  in the world table, at most 64 states per block, states derivable from neighbours never stored, a closed RON enum of
  engine behaviours plus server-only `script(..)`, per-consumer flat tables, snapshot = what the client renders or
  predicts.
- `research_notes/Block system/block_data_model.md` (states, behaviour composition sources, field catalogue),
  `block_light_shapes.md` (1/16 box shapes, `move_aabb` per box, full-face masks, light opacity),
  `block_entities.md` (sparse per-chunk block entities, items in SQL, doors/lit furnaces as states).
- `reports/Grass as plant blocks.md`: `replaceable` as a compiled flag, `requires_support` as a bounded,
  non-recursive check inside the shared `try_edit`, "place into a replaceable cell" is a semantic protocol change.
- ADR 0013 (Proposed): Wasm server-only, "events in, validated commands out"; mods influence prediction only through
  declarative data. ADR 0017 (static water, `LIQUID` flag; option 4 "separate fluid layer per voxel" was set aside
  because it changes the chunk format).

Repository facts checked for this note (2026-12-11, branch `voxel/foundation`):
- `game_protocol::edit::Edit::Place { against: BlockPos, face: Face, block: BlockId }` is both the wire intent and the
  input of the shared `game_sim::try_edit` (`crates/game_protocol/src/edit.rs`). With one id per state, a client could
  name **any state id** in `block` (for example `core:furnace[lit=true]`): that is a state claim (INV-01) unless the
  server constrains it.
- `try_edit` replaces only `AIR` and requires `against` to be `SOLID` (`crates/game_sim/src/edit.rs`).
- `MoveInput.yaw: u16` (one turn = 65,536 units, 0 faces −Z, counter-clockwise seen from above); there is no pitch in
  the input (`crates/game_protocol/src/input.rs`). Edits travel on the reliable ordered intent channel, inputs on the
  input channel, so the server's yaw at the tick it applies an edit is not guaranteed to be the yaw the client used.
- `RayHit { block, face: Option<Face>, distance: f32 }` has no hit point (`crates/game_voxel/src/spatial/raycast.rs`).

Legend: **[primary]** official docs, engine source, or the protocol/format wiki; **[community]** unofficial;
**UNVERIFIED** = not confirmed in a primary source; **[inference]** = my reasoning.

---

## Q1. How do shipped engines compose and declare block behaviours?

### Takeaway
All four references keep the behaviour *logic* in engine code and let data select and parameterise it; they differ in
how placement writes state. Vintage Story couples each behaviour to a variant-group **name convention**
(`horizontalorientation`/`side`, `rot`, `v`); Bedrock exposes engine **traits** that own reserved `minecraft:` states
set at placement, then `permutations` map state values to components (geometry rotation, boxes); Minecraft Java
writes `getStateForPlacement`/`updateShape` per Java subclass (stairs, fences); Luanti uses node fields + Lua
callbacks + `paramtype2` interpretation of a per-voxel byte. Hytale's equivalent (`VariantRotation`) is known only from
conflicting community pages.

### Cited Findings
- **Vintage Story behaviour list** (page marked "outdated", "as of 1.18.14", last edited 21 Nov 2024), with properties:
  `HorizontalOrientable` (`dropBlockFace` default North, `drop`), `OmniRotatable` (`rotateH`, `rotateV`, `rotateV4`,
  `rotateSides`, `facing` = "block" or "player" default "player", `dropChance`), `NWOrientable`, `Pillar`
  (`invertedPlacement` default false; used by log, planks, hay, quartzpillar), `Slab`, `Unstable` (`attachedToFaces`
  default "down"), `UnstableFalling` (`fallSideways`, `fallSidewaysChance` 0.3, `impactDamageMul`…; used by sand,
  gravel, anvil), `BreakIfFloating`, `HorizontalAttachable`, `OmniAttachable` (`facingCode` default "orientation"),
  `CanAttach` (`sides`; used by fences), `Ladder`, `Door`, `Multiblock` (`sizex/y/z`, `cposition`), `Decor`,
  `FiniteSpreadingLiquid` (`spreadDelay`, `sourceReplacementCode`, `flowingReplacementCode`). The page states no
  ordering rule and does not explain how a behaviour picks a variant. — [VS wiki, Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors) [primary, stale]
- VS `HorizontalOrientable` "automatically turns a block to one of the four horizontal directions" at placement and
  requires a variant group with code `horizontalorientation` (or `side` per the wiki). — [VS API json-docs, BlockBehaviorHorizontalOrientable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.BlockBehaviorHorizontalOrientable.html), [VS wiki, HorizontalOrientable behavior](https://wiki.vintagestory.at/index.php/Modding:HorizontalOrientable_behavior) [primary, read via search snippets only]
- VS `OmniRotatable` needs a `rot` group (`north…down` for `rotateSides`; cardinal for `rotateH`; `up/down` for
  `rotateV`) and a `v` group for `rotateH`+`rotateV`; `facing` "Tells the block what it should orient to", and the page
  notes "block" is typically used since players build against an existing block. Revision of 24 Nov 2023, no game
  version stated. — [VS wiki, OmniRotatable](https://wiki.vintagestory.at/index.php/Json_block_behaviors_OmniRotatable) [primary]
- VS orientation groups (revision of 4 Nov 2023): Horizontal Pillar (`ns`, `we`), Pillar (`ud`, `ns`, `we`),
  Horizontals (4), All faces (6), Verticals (2), Horizontal Up Down (8), 2 Axis (16); "some block behaviors are added to
  select the appropriate orientation when the block is placed"; "it is more efficient to rotate the shape than to
  rotate the texture"; `WrenchOrientable` "can be added to any of the orientation groups" to change orientation after
  placement. — [VS wiki, Block Orientation](https://wiki.vintagestory.at/index.php/Modding:Block_Orientation) [primary]
- **Bedrock traits** (page updated 2026-06-11): `minecraft:placement_direction` (states `cardinal_direction`,
  `facing_direction`), `minecraft:placement_position` (`block_face`, `vertical_half`), `minecraft:connection`
  (`cardinal_connections`), `minecraft:multi_block` (`multi_block_part`, beds/doors). A trait must list its
  `enabled_states`; "Setting `minecraft:multi_block` on your block means you cannot add any other trait to it except
  … `placement_direction`". Rotation is then applied by permutations, for example
  `"condition": "query.block_state('minecraft:cardinal_direction') == 'south'"` → `minecraft:transformation
  { rotation: [0, 180, 0] }`. — [Microsoft Learn, Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits) [primary]
- Bedrock `minecraft:transformation` (added 1.19.80): "The block's rotation in increments of 90 degrees", plus
  translation, scale, and pivots (1.21.0). The page does not say whether it also rotates collision/selection boxes. —
  [Microsoft Learn, minecraft:transformation](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_transformation) [primary]
- Bedrock permutations: Molang `condition` limited to `query.block_state()`, 65,536-permutation cap per world; Custom
  Components V2 register before block JSON loads. — already cited in `block_data_model.md` ([States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations)).
- **Minecraft Java** block updates: "post placement" (PP, i.e. `updateShape`) updates go to the six neighbours "when a
  block is placed, destroyed, replaced, or its blockstate changes"; "Connective blocks (fences, stairs, redstone wire…)
  check whether they should change shape", "Support-requiring blocks (torches, snow…) check whether they should break";
  water/waterlogged blocks "request a scheduled tick for flowing". Updates run depth-first. PP updates date from 1.11
  (16w44a); many blocks moved from NC to PP in 1.13 (18w47a). — [Minecraft Wiki, Block update](https://minecraft.wiki/w/Block_update) [primary wiki]
- NeoForge docs (target 26.1): `getStateForPlacement(BlockPlaceContext ctx)` decides the placed state; "if you have a
  finite amount of states, use a blockstate … if you need more than 8-9 bits of data … use a block entity". The page
  does not show the context's methods. — [NeoForge, Block states](https://docs.neoforged.net/docs/blocks/states) [primary]
- **Luanti** node fields: `on_place` (default `core.item_place`), `after_place_node`, `on_construct` ("not called for
  bulk placement such as schematics and VoxelManip"), `buildable_to` ("If true, placed nodes can replace this node"),
  `floodable`, `walkable`, `climbable`, `liquidtype` (`none`/`source`/`flowing`), `place_param2`, `connects_to`,
  `connect_sides`; item fields `node_placement_prediction` ("If nil and item is node, prediction is made
  automatically"; `""` disables) and `node_dig_prediction` (default `"air"`). — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/) [primary]
- **Hytale** [community, UNVERIFIED]: a block's `BlockType` carries `VariantRotation` with values reported as None,
  Wall, UpDown, Pipe, (DoublePipe), NESW, UpDownNESW, All, plus `RandomRotation` (`YawStep90`…) and
  `RotationYawPlacementOffset`; sources disagree on the enum and none is official. — [ijaco25 Hytale JSON guide](https://ijaco25.github.io/guides/hytale_json_systems_review/), [nevesb tutorial](https://nevesb.github.io/hytale-modding-docs/tutorials/beginner/create-a-block), [isaacguru test page](https://hytale.isaacguru.com/wiki/hytale/Test_All_Rotation)

### Inferences
- Two declaration styles exist for orientation: (a) the behaviour **owns** a reserved property and its value set
  (Bedrock traits, Luanti `paramtype2`), or (b) the behaviour **writes into** a property the author declared, found by a
  naming convention (VS). (a) is less error-prone; (b) lets authors choose names. For us: the behaviour declares which
  property it writes (`orientable(..)` defaults to `facing`), and validation checks the property exists with exactly
  the value set the behaviour needs (collected error otherwise). This is VS's flexibility with Bedrock's checking.
- Bedrock's split "trait sets state at placement → permutation maps state to components" is the cleanest separation
  for us: B1 behaviours only choose a **state**; B3 shapes and ADR 0022 appearance are then pure functions of the
  state id (and, for connected blocks, of a derived neighbour mask, Q4). No behaviour touches meshes or boxes directly.
- No reference documents behaviour **ordering** (VS page silent; Bedrock traits are fixed engine code). We should not
  make list order meaningful: engine behaviours run in a fixed engine-defined phase order, and two behaviours may not
  write the same property (load error).

### Gaps
- VS behaviour ordering and the exact `TryPlaceBlock` logic were not read in source (GitHub source not surfaced).
- Bedrock: whether `minecraft:transformation` rotates collision/selection boxes is not stated on its page.
- Hytale official documentation on block types was not found.

---

## Q2. Which closed set of data-declared behaviours, and how do mods add or override them?

### Takeaway
A behaviour belongs in the closed engine set when the client must predict it (placement state, replaceability,
support breaks, derived shapes): ADR 0013/INV-17 forbid mod code in prediction, so anything predicted must be Rust
reading data. B1 needs **five** behaviours (`orientable`, `half`, `replaceable`, `requires_support`, `connects`) plus
the fixed phase order that runs them; `slab` stacking, `multi_cell` (doors, double plants), `falls` and fluid containment
are later. Scalar physics (climbable, friction) are **fields**, not behaviours. Wasm mods add server-only hooks that may
**veto** or **react**, never re-choose a predicted state.

### Cited Findings
- ADR 0013: "Mod code stays out of client prediction: a mod influences prediction only through declarative data
  (flags, later fixed-point properties) read by Rust systems of `game_sim`. An unpredicted scripted effect is corrected
  by replication after a round trip." Predicted mod code requires its own ADR (exception to INV-17). — `docs/adr/0013-wasmtime-script-runtime-and-component-model.md` [project]
- Luanti's client predicts placement and digging from item data (`node_placement_prediction`, `node_dig_prediction`),
  and "the server later sends the actual result"; a mod disables prediction with `""`. — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/) [primary]
- Bedrock Custom Components V2 register at `startup`, "before block JSON files are loaded, to provide better error
  messages". — cited in `block_data_model.md` ([Scripting V2](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview)).
- VS fences use `CanAttach` with `sides`; sand/gravel use `UnstableFalling`; logs use `Pillar`; slabs and trapdoors use
  `OmniRotatable`. — [VS wiki, Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors) [primary, stale]
- Bedrock `placement_position.vertical_half`: "If a player clicks the bottom face of the block, or the side face of a
  block in the upper half (click position y-value > 0.5), the `minecraft:vertical_half` state will be 'top'"; the
  sample notes "Slab blocks will not combine into a double slab". — [Microsoft Learn, placement_position](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/placement_position) [primary]
- Luanti groups such as `falling_node`, `attached_node` (1-4 = which neighbour), `slippery`, `disable_jump` drive
  engine behaviour from data. — cited in `block_data_model.md` ([Groups](https://api.luanti.org/groups/)).
- The grass report already sets `replaceable` (compiled flag) and `requires_support(side: down, on: [...])` (bounded,
  non-recursive, inside `try_edit`, predicted). — `reports/Grass as plant blocks.md` [project]

### Inferences
**Distinguish behaviours from fields** [inference]. A *field* is per-state data read by a consumer (`climbable`,
`friction`, `light_emission`, collision boxes): ADR 0021 already places those by concern. A *behaviour* is engine
logic run at a defined **hook point** of a shared function. Hook points in B1 (all inside `game_sim`, integer-only):
1. `select_state(ctx) -> state` at placement (orientation, half),
2. `can_place(ctx)` / `target_cell(ctx)` (replaceable, support of the new block),
3. `after_edit(world, pos)` bounded consequences (support loss of the cell above/attached),
4. `derived_mask(world, pos) -> u8` (connections), read by collision, selection and the mesher.

**Minimal B1 set** (closed RON enum, `deny_unknown_fields` on each variant):

| Behaviour | Parameters (illustrative RON) | Writes / reads | Hook | Needed by |
|---|---|---|---|---|
| `orientable` | `(mode: horizontal \| axis \| facing \| horizontal_up_down, from: player \| face, property: "facing", offset: 0)` | writes `facing` (4 or 6 values) or `axis` (3) | 1 | logs (axis), furnace, stairs, chests (B5) |
| `half` | `(property: "half")` | writes `half: [bottom, top]` from clicked face + hit `v` | 1 | stairs, slabs, trapdoors |
| `replaceable` | `()` | compiled flag `REPLACEABLE` | 2 | G4 plants, later snow layers, water |
| `requires_support` | `(side: down \| attached, on: ["core:dirt", ...] or tags later)` | reads neighbour | 2, 3 | G4 plants, torches |
| `connects` | `(group: "core:fence", to: ["core:fence", "core:fence_gate"], sides: horizontal, full_faces: true)` | derived 4- or 6-bit mask, never stored | 4 | fences, walls, panes (B3 shapes) |
| (fixed phase order) | — | — | — | determinism |

Deferred, each with its first block: `slab` stacking into `type: double` (needs "place into an occupied same-block
cell", the same protocol semantics as placing into a replaceable cell); `multi_cell(vertical: 2)` for doors, beds and
two-block plants (Bedrock `multi_block` trait, Minecraft `half=upper/lower`; B5 or G4 if tall grass is two blocks);
`falls` (needs a falling-block entity: server-simulated, client interpolated, not B1); `contains_fluid` (with the fluid
ADR, Q5); random/scheduled ticks (server scheduler, `block_entities.md`).

**Mod extension rules** [inference, consistent with ADR 0013/INV-17]:
- A mod **composes** engine behaviours in data (predicted, free).
- `script("ns:name", params)` hooks are server-only: `allow-place(ctx) -> bool` (veto; the client's predicted
  placement is rolled back by the existing `EditAck`/`BlockChanged` path), `on-placed`, `on-broken`,
  `on-neighbour-changed` (return commands, budgeted).
- A script may **not** choose or override the state chosen by a predicted engine behaviour, nor compute derived
  connections: the client could not reproduce it and would mispredict every placement. A mod needing new predicted
  logic asks for a new engine behaviour (a code change with tests), the same answer the Modular content report gives.
- Validation at load: unknown behaviour or parameter, a behaviour writing a property the block lacks or with the wrong
  value set, two behaviours writing one property, `orientable` + state count over 64, `connects` naming an unknown group
  → collected errors with file and line (ADR 0021 confirmation tests).
- Snapshot: every predicted behaviour and its parameters go into the client snapshot and the content hash (ADR 0012);
  adding them changes the hashed bytes, so `CONTENT_HASH_VERSION` + 1 (the grass report notes the same for flags).

### Gaps
- No primary source measures the cost of rollback for vetoed predicted placements in any engine; Luanti's
  prediction-then-correct is the only documented precedent.
- Whether G4's "tall grass" is one cell (taller model, selection box up to 1 block) or two cells decides whether
  `multi_cell` must enter B1; the grass report leaves it open.

---

## Q3. Placement-time state selection as a pure, shared, deterministic function

### Takeaway
Minecraft's placement packet carries block position, clicked face and a float cursor position (0..1 per axis), and the
server uses its own knowledge of the player's rotation; Bedrock derives `vertical_half` from the click height (> 0.5)
and `cardinal_direction` from the player's facing. For us, the clean form is a pure `game_sim` function
`placement_state(registry, world, &PlaceContext) -> Result<(BlockPos, BlockId), EditError>` over **integers only**,
where the intent carries the clicked cell, face, the base block (not a state), a quantized hit point (1/16 grid, one
byte) and the look direction (`yaw: u16`, `pitch: i16` in the `MoveInput` unit). The server re-runs the same function;
it need not trust any *derived* state, and it needs no plausibility check on yaw/hit because every value is a choice a
legitimate player could make by aiming.

### Cited Findings
- Minecraft Java protocol 777 (26.3), serverbound `use_item_on`: `Hand` (VarInt), `Location` (Position, "Block
  position"), `Face` (VarInt enum), `Cursor Position X/Y/Z` (Float, "The position of the crosshair on the block, from 0
  to 1 increasing from west to east" / "bottom to top" / "north to south"), `Inside block` (Boolean), `World Border Hit`
  (Boolean), `Sequence` (VarInt, "Block change sequence number"); "the Cursor Position fields are calculated using
  raytracing". The packet carries no rotation. — [Minecraft Wiki, Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets) [primary wiki]
- The sequence is "The action number counter for local block changes", used so the client ignores outdated block
  changes and reverts ghost blocks (clientbound `block_changed_ack`). — [same page](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Stairs (Java): "When placed, a stair orients itself with the half-block side closest to the player"; `facing`
  "matches the direction the player faces"; "Pointing at a block's top, or the bottom half of a block's side, places
  the stairs right side up. Pointing at a block's bottom, or the top half of a block's side, places them upside-down." —
  [Minecraft Wiki, Stairs](https://minecraft.wiki/w/Stairs) [primary wiki]
- Bedrock `placement_direction`: `cardinal_direction` (4 values), `facing_direction` (6 values),
  `corner_and_cardinal_direction` (adds `minecraft:corner`: `inner_left`, `inner_right`, `outer_left`, `outer_right`,
  `none`, with `blocks_to_corner_with`, beta). `y_rotation_offset` ∈ {0, 90, 180, 270} "rotate[s] the stored cardinal
  direction counter-clockwise from the direction the player had been facing". Page updated 2026-04-30. —
  [Microsoft Learn, placement_direction](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/placement_direction) [primary]
- Bedrock `placement_position.block_face` = "the face of *another* block on which this block was placed" (6 values);
  `vertical_half` from click height (quoted in Q2). — [Microsoft Learn, placement_position](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/placement_position) [primary]
- Luanti: facedir "By default, on placement the param2 is automatically set to the horizontal direction the player was
  looking at (values 0-3)"; wallmounted "is automatically set to the appropriate rotation (0 to 5)"; helpers
  `core.dir_to_facedir()`, `core.dir_to_fourdir()`, `core.dir_to_wallmounted()`. — [Luanti API, Nodes](https://api.luanti.org/nodes/) [primary]
- VS `OmniRotatable.facing` "player" (look direction) vs "block" (clicked face). — [VS wiki](https://wiki.vintagestory.at/index.php/Json_block_behaviors_OmniRotatable) [primary]

### Inferences
**Why the intent must carry the look direction** [inference]: Minecraft can use the server's own rotation because
movement and `use_item_on` share one ordered TCP stream. Ours do not (input channel vs reliable intent channel), so the
server's yaw when it applies the edit can differ from the yaw the client predicted with, and a stair would visibly
rotate after the round trip. Carrying `yaw` in the intent makes client and server compute the same state from the same
integers.

**Is a client-supplied yaw/hit a state claim?** [inference] No. Orientation and half are free player choices (turn,
aim higher); the server still decides *legality* (block placeable, reach, cell free or replaceable, support,
cooldown, player not obstructed by a colliding shape). Minecraft likewise accepts the client's cursor floats. What must
change is `block: BlockId`: today any state id is accepted, so a client could place `furnace[lit=true]` or a
derived-only state. Rule: the intent names the **base block** (its default state, or after I0 an inventory slot whose
item `places` a block); the server rejects any other state id (`EditError::NotDefaultState`) and computes the state
itself.

**Proposed context and wire shape** (all fixed size, no float, every bit pattern either valid or rejected by a typed
error, INV-02):
```rust
// game_protocol (wire) — appended as a new Edit variant or replacing Place in the B1 protocol bump.
Place {
    against: BlockPos,   // the clicked cell (reach is measured to it, as today)
    face: Face,          // clicked face
    block: BlockId,      // must be a block's default state (server checks); later an item slot
    hit: u8,             // clicked point on the face plane: (u << 4) | v, each 0..=15 on the 1/16 grid
    yaw: u16,            // look heading, MoveInput unit (2π/65536, 0 = −Z, CCW from above)
    pitch: i16,          // look pitch, same unit, server rejects |pitch| > 16384 (90°)
}
// game_sim (shared, pure)
pub struct PlaceContext { against, face, hit_u: u8, hit_v: u8, yaw: u16, pitch: i16, block: BlockId }
pub fn placement_state(reg: &BlockRegistry, world: &VoxelWorld, ctx: &PlaceContext)
    -> Result<(BlockPos /*target cell*/, BlockId /*state*/), EditError>;
```
- `hit` (u, v) axes per face are fixed by a table (u = the face's texture-right axis, v = up for side faces), tested
  once; the client computes the hit point from `RayHit` (`origin + dir × distance`, f32) and quantizes with a floor
  clamped to 0..=15. The f32 step happens only on the client; the shared function sees integers, so determinism holds.
  `RayHit` needs to expose the entry point (or the client recomputes it).
- Horizontal direction from yaw in integers: `dir4 = ((yaw as u32 + 0x2000) >> 14) & 3` → 0 = −Z (north), 1 = −X
  (west), 2 = +Z (south), 3 = +X (east) given the `MoveInput` convention (verify with a table test; ties at exact 45°
  go to the next sector, deterministic either way). Six-way facing uses `pitch` beyond ±45° (16384/2) for up/down.
- `half`: side face → `top` iff `hit_v >= 8`; clicked bottom face → `top`; top face → `bottom` (Bedrock/Java rule).
- `axis` (logs, `Pillar`): from the clicked face's axis (VS `Pillar`, Minecraft logs; `from: face`).
- `target_cell`: `face.neighbor(against)`, or `against` itself if the clicked block is `REPLACEABLE` (Minecraft grass
  behaviour; the grass report's decision 3, a semantic change requiring the ADR and a `PROTOCOL_VERSION` bump, which B1
  takes anyway).
- Behaviours run in a fixed phase order: (1) target cell, (2) each state-selecting behaviour sets its own property on
  the block's default state through `with_property`, (3) legality checks (`requires_support` on the final state,
  `Occupied`, `ObstructedByPlayer` against the **collision shape** of the final state once B3 lands, not the full cell).
- Server validation additions: `block` is a default state of a placeable block; `pitch` in range; `hit` any value;
  then the unchanged reach, cooldown, loaded-chunk and quota checks. Rejection tests per rule (INV-02).

### Gaps
- The Minecraft Java internals of `BlockPlaceContext` (which rotation the server uses, tie-breaking) were not read in
  source.
- Whether a server-side yaw plausibility check (compare with the recent input yaw history) is worth having was not
  researched; no source shows a server doing it for placement.

---

## Q4. Connected blocks: stored state, computed at use, or hybrid?

### Takeaway
Minecraft Java **stores** connections (fence `north/east/south/west` booleans, stair `shape`) and keeps them correct
with post-placement neighbour updates, a depth-first cascade; Bedrock adds a `connection` trait whose states "change
when the block or neighboring blocks change" (experimental, 1.21.130+). Luanti **computes** them every time from
neighbours, for drawing, selection **and collision**, with no caching. For us, compute-at-use is the right default: it
keeps one edit = one `BlockChanged` + one journal row + one revision, costs no ids, and our collision, raycast and
mesher already read neighbouring cells.

### Cited Findings
- Java fence block states: `east`, `north`, `south`, `west`, `waterlogged` (all default `false`), i.e. 2^5 = 32 states
  per fence type; Bedrock lists `minecraft:connection_east/north/south/west`. Fences "automatically connect to any solid
  block that is placed next to it"; wooden fences do not connect to nether brick fences. Collision is 1.5 blocks tall.
  Bedrock history: "Fence connection changes now trigger neighbor block updates for parity with Java Edition." —
  [Minecraft Wiki, Fence](https://minecraft.wiki/w/Fence) [primary wiki]
- Java stairs `shape`: `straight`, `inner_left`, `inner_right`, `outer_left`, `outer_right`, chosen from adjacent
  stairs; with `facing` (4), `half` (2) and `waterlogged` (2) that is 4×2×5×2 = 80 states per stair type [computed from
  the listed states]. Bedrock stairs: `weirdo_direction` (0-3), `upside_down_bit`, and `minecraft:corner` ("Not
  Supported" as metadata), added, removed and re-added across previews 26.40 and 26.50. — [Minecraft Wiki, Stairs](https://minecraft.wiki/w/Stairs) [primary wiki]
- PP updates: connective blocks re-check their shape on neighbour change; updates are depth-first. — [Minecraft Wiki, Block update](https://minecraft.wiki/w/Block_update) [primary wiki]
- Bedrock `minecraft:connection` trait: only `minecraft:cardinal_connections`; "The values of the states will change
  when the block or neighboring blocks change or move"; requires 1.21.130 and the "Upcoming Creator Features"
  experiment. — [Microsoft Learn, connection trait](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/connection) [primary]
- Luanti `nodebox type = "connected"`: `fixed` + `connect_top/bottom/front/left/back/right` + matching
  `disconnected_*`, `disconnected` ("when there is *no* neighbor") and `disconnected_sides`. — [Luanti API, Nodes](https://api.luanti.org/nodes/) [primary]
- Luanti source: `MapNode::getNeighbors()` builds a 6-bit mask (1 top, 2 bottom, 4 front −Z, 8 left −X, 16 back +Z,
  32 right +X); `getNodeBoxes`, `getCollisionBoxes` and `getSelectionBoxes` all pass it to `transformNodeBox`, which
  inserts `connect_*` or `disconnected_*` per bit. — [luanti `src/mapnode.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.cpp) [primary, source]
- Luanti collision: `add_area_node_boxes()` calls `u8 neighbors = n.getNeighbors(p, map); n.getCollisionBoxes(nodedef,
  &nodeboxes, neighbors);` for every walkable node in the scanned area, without caching the mask. — [luanti `src/collision.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/collision.cpp) [primary, source]
- Luanti `connects_to` and `connect_sides` ("connect only to these sides of this node"). — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/) [primary]
- Minecraft redstone wire stores per-side connection and power in its state. UNVERIFIED in this session (not fetched):
  properties `north/east/south/west` ∈ {none, side, up} and `power` 0-15 would give 3^4 × 16 = 1,296 states.

### Inferences
- **Cost of storing** [inference]: in our design every stored state change is a real edit: a `BlockChanged` broadcast,
  a `ChunkRevision` bump and a `chunk_edits` journal row in the tick transaction (ADR 0006 amendments, S4b-4). Placing
  one fence between four others would write up to 5 rows and send 5 messages, possibly across chunk borders (two
  chunks' revisions, quotas, load gates). It also needs a neighbour-update system we do not have (the grass report
  avoids one on purpose), and multiplies ids (32 per fence type in Java).
- **Cost of computing** [inference]: one connection mask = 4 (horizontal) or 6 neighbour reads plus a per-id table
  test, done only for blocks with the `CONNECTS` flag (fast path untouched). Consumers:
  - `game_sim` collision (`move_aabb`) and the selection raycast: the neighbours are within one cell of a cell already
    read; the existing "unknown cell freezes" rule extends to them (an unloaded neighbour is treated as *not
    connected*, identically on client and server, and the player is frozen near unloaded cells anyway).
  - mesher: the 34³ padded chunk already contains every neighbour.
  - B4 light: fences/panes have opacity 0, so the mask never matters for light.
- **Connection predicate**, compiled at load into per-id bitsets (no string compare in the hot path): block A connects
  towards side s iff A has `connects` on s and the neighbour B either (i) shares a group in A's `to` list
  (`connect_groups: u8` bitmask per id, up to 8 groups per world at first, widen later) or (ii) has a full, solid face
  towards A (`full_faces: true`, the B3 per-side support mask). Luanti's `connects_to` + `connect_sides` is the model.
- **Shapes**: a `connects` block declares in B3 a `fixed` box list plus per-side `connect` (and optional
  `disconnected`) boxes. At load, precompute all 2^4 = 16 (or 2^6 = 64) unions per block into the deduplicated shape
  table: `connected_shapes: [ShapeId; 16]` per block; collision does `shape = table[mask]`. Selection uses the same mask;
  appearance uses a Minecraft `multipart`-like model where parts have `when: (north: true)` conditions on the derived
  sides (client-only, ADR 0022).
- **Stair corners** are derived too [inference]: compute `shape` (straight/inner/outer) from the two side neighbours'
  `facing`/`half` at use, exactly like connections (a 3-bit derived value instead of a mask). This saves ×5 ids per
  stair type and the cascade; stair collision boxes for each derived shape are precomputed like connected shapes.
- **Hybrid** worth keeping in mind: a *stored* state is required only when the value is not a function of the current
  neighbours (redstone power, which depends on distant sources; a "persistent" leaves flag). Such propagated values are
  server-simulated (scheduler), never predicted, and out of B1 scope.
- **Bandwidth**: compute-at-use sends nothing extra; the client derives connections from the chunks it already has.

### Gaps
- No measurement exists of `move_aabb` with per-cell neighbour reads for connected blocks; add a bench case (player in
  a field of fences) when B3 lands (the `block_light_shapes.md` measurement list already has a fence/stairs case).
- Redstone-like state counts are UNVERIFIED here.

---

## Q5. Waterlogging-like combined states

### Takeaway
Minecraft Java doubles the states of each waterloggable block with a `waterlogged` boolean (since 1.13); Bedrock stores
the water in a **second block storage layer** per sub-chunk (since 1.4.0 / format "version 8", Update Aquatic), so
almost any block can be waterlogged; Vintage Story moved fluids into a separate **fluid layer** in 1.17 (July 2022),
which also holds lake ice; Luanti has no waterlogging (liquids are ordinary nodes). For us, with fluids undesigned and
water static (ADR 0017), **B1 adds no `waterlogged` property**; when fluids are designed, the recommended model is a
separate per-chunk fluid layer, which our paletted `Uniform` storage makes nearly free where there is no fluid.

### Cited Findings
- Java: "certain blocks have a `waterlogged` block state that can be `true`, or `false`" (chests, stairs, slabs,
  fences, walls, iron bars, glass panes, ladders, trapdoors, signs, campfires, lanterns, rails, leaves…); added in 1.13
  (18w10c). Water can spread onto waterloggable blocks, creating an infinite source (18w16a); "Water flows from a
  non-full face, so waterlogged stairs and trapdoors do not leak from their solid face." No lava-logging. —
  [Minecraft Wiki, Waterlogging](https://minecraft.wiki/w/Waterlogging) [primary wiki]
- Bedrock: "waterlogging is handled by the game's layers system"; through editing "any block can be waterlogged"; many
  blocks not waterloggable in Java are in Bedrock (anvils, beds, doors, pistons, hoppers); introduced in 1.4.0 (beta
  1.2.14.2); "Flowing water can displace non-cube blocks, while source water cannot." — [Minecraft Wiki, Waterlogging](https://minecraft.wiki/w/Waterlogging) [primary wiki]
- Bedrock SubChunk version 8: "the final Update Aquatic format, added to allow for several block storages. The
  additional block storage is used only for water for now, but we made the format generic." Layout
  `[version:byte][num_storages:byte][block storage1]...[blockStorageN]`, each storage with its own palette. — [Tomcc
  (Mojang), Bedrock storage gist](https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37) [primary-ish: Mojang developer's gist, comments dated 2018]
- Community format docs agree that a second storage marks waterlogged blocks and is air elsewhere; subchunks have one or
  two layers in practice. — [rbedrock SubChunkBlocks](https://reedacartwright.github.io/rbedrock/reference/SubChunkBlocks.html), [Lodestone Subchunk Format](https://team-lodestone.github.io/Documentation/Bedrock/LevelDB_Output_Array_Formats/Subchunk_Format) [community]
- Bedrock custom blocks opt in through `minecraft:liquid_detection` (format ≥ 1.21.60): `can_contain_liquid` (default
  false; "this means the block can be waterlogged"), `liquid_type` (only `water`), `on_liquid_touches` ∈ {`blocking`
  (default), `broken`, `popped`, `no_reaction`}, `stops_liquid_flowing_from_direction`, `use_liquid_clipping`. Page
  updated 2026-08-25. — [Microsoft Learn, minecraft:liquid_detection](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_liquid_detection) [primary]
- Vintage Story 1.17: "the liquids layer is now 'fluids'" (1.17.0-pre.5, 18 July 2022); "Doors, slabs etc now provide
  directional blocking of water flow"; `liquidBarrierOnSides` "allows blocks (e.g. slabs) to prevent liquid flow below a
  certain height"; water buckets can place water "onto any non-solid block". — [VS 1.17 changelog](https://info.vintagestory.at/v1dot17) [primary]
- VS `BlockLayersAccess`: "a solid blocks layer (e.g. terrain, loose stones, plants, reeds)" and "a fluid layer (e.g.
  still water, flowing water, lava, lake ice)"; `Default` returns the solid layer, else the fluid layer; a block with
  `ForFluidsLayer` is placed in the fluid layer "and the solid block layer will be cleared"; `MostSolid` (ice, then the
  solid layer) is "Useful for block collision checks, side solid checks … and similar physics". — [VS API, BlockLayersAccess](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockLayersAccess.html) [primary]
- Luanti liquids are nodes with `liquidtype = "source" | "flowing"`, `liquid_alternative_flowing/source`,
  `liquid_range`; plants opt into being flooded with `floodable` (+ `on_flood`); no waterlogged state exists in the API
  pages read. — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/), [Nodes](https://api.luanti.org/nodes/) [primary]
- ADR 0017 option 4, "Separate fluid layer per voxel (level, 'waterlogging'): changes the chunk format (ADR 0005)",
  was not chosen; water is placed only by generation, so no player can create a waterlogged block in v1. —
  `docs/adr/0017-static-water.md` [project]

### Inferences
- **State doubling (Java)**: ×2 ids per waterloggable block (stairs 8 → 16 under our derived-shape model), water only,
  sources only; every other fluid would multiply again (no lava-logging exists in Java). It also couples fluid identity
  to every block definition. Cheap now, a dead end once fluids flow.
- **Separate layer (Bedrock, VS)**: generic (any block, any fluid, any level), and what both engines converged on after
  outgrowing simpler models. Cost for us: a second `ChunkStorage` per chunk, which is `Uniform(AIR)` (a few bytes) in
  every chunk without fluid, a chunk codec and protocol version bump, and a rule for which layer each consumer reads
  (collision reads the solid layer, swimming reads the fluid layer; VS's `MostSolid` shows the corner cases such as
  ice). This is the decision the future fluids ADR should make, not B1.
- **What B1 must do so the later choice stays open** [inference]: (1) do not add a `waterlogged` property to any core
  block; (2) keep `LIQUID` blocks out of `orientable`/`connects` targets; (3) reserve the behaviour name
  `contains_fluid(fluids: [...], on_flow: blocking | broken | popped | passes)` (Bedrock `liquid_detection` vocabulary)
  for the fluids ADR; (4) in G4, underwater plants (seagrass, reeds) are blocked on that ADR, while land plants are not.
- Placing a block into a static water cell (water as `REPLACEABLE` in a later step) **replaces** the water; with a
  fluid layer the water would instead stay in the fluid layer. This is the gameplay-visible difference the fluids ADR
  must decide.

### Gaps
- How VS stores the fluid layer inside chunk data (one palette or two) was not found.
- Whether Bedrock's second storage is also sent on the network as a separate layer was not verified (only the disk
  format).

---

## Q6. Rotation models and precomputing rotated shapes per state

### Takeaway
Engines use four rotation families: horizontal 4 (furnace, stairs), axis 3 (logs), facing 6 (pistons, observers),
and full 24 (Luanti `facedir` = 6 axes × 4 spins), plus wall-mounted variants. Rotations are always 90° steps of one
canonical model and box list, applied at load or render. For us: support `horizontal` (4), `axis` (3), `facing` (6)
and `horizontal_up_down` (8) in B1; leave 24-orientation `facedir` out until a block needs it (24 ids per block is a
third of the 64-state cap). Rotate the 1/16 integer box lists at load into the shared shape table, one `ShapeId` per
state; appearance rotates the model by the same table.

### Cited Findings
- Luanti `facedir` ∈ [0, 23]: "facedir / 4 = axis direction: 0 = y+, 1 = z+, 2 = z-, 3 = x+, 4 = x-, 5 = y-",
  "facedir modulo 4 = left-handed rotation around the specified axis, in 90° steps"; `4dir` ∈ [0, 3] (chests,
  furnaces: rotated "but not flipped"); `wallmounted` ∈ [0, 7]; `degrotate` ∈ [0, 239] × 1.5°; `colorfacedir` packs 3
  colour bits + 5 facedir bits. — [Luanti API, Nodes](https://api.luanti.org/nodes/) [primary]
- Luanti applies facedir to node/collision/selection boxes in `transformNodeBox` (`rotateXZBy(-90)` etc.); the
  connected branch is not rotated. — [luanti `src/mapnode.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.cpp) [primary, source]
- VS groups: Pillar (3), Horizontals (4), All faces (6), Horizontal Up Down (8), 2 Axis (16); "it is more efficient to
  rotate the shape than to rotate the texture". — [VS wiki, Block Orientation](https://wiki.vintagestory.at/index.php/Modding:Block_Orientation) [primary]
- Bedrock rotates geometry by `minecraft:transformation` in 90° increments per permutation; `y_rotation_offset` ∈ {0,
  90, 180, 270}. — [transformation](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_transformation), [placement_direction](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/placement_direction) [primary]
- Java blockstate `variants` map a state to a model with `x`/`y` rotations in 90° steps and `uvlock`; `multipart`
  `when`/`apply` serves fences and redstone. — cited in `block_data_model.md` ([Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)).
- Minecraft `VoxelShapes.transform(shape, DirectionTransformation)` rotates collision shapes. — cited in
  `block_light_shapes.md` ([Yarn 1.21.7 VoxelShapes](https://maven.fabricmc.net/docs/yarn-1.21.7+build.1/net/minecraft/util/shape/VoxelShapes.html)).
- Hytale `VariantRotation` values (NESW, UpDownNESW, All, Wall, Pipe…) [community, UNVERIFIED]. — [ijaco25 guide](https://ijaco25.github.io/guides/hytale_json_systems_review/)

### Inferences
- **Per-state precomputation** [inference]: authors write boxes and models for the canonical orientation (north,
  bottom half, axis y). At load, for every state, `game_content` composes the rotation implied by the orientation
  properties (a closed table: `facing` → Y quarter turns; `axis` → X or Z quarter turn; `half=top` → flip Y), applies it
  to each `Box16` with integer maps on the 0..16 grid (Y90: `(x, z) → (16 − z, x)` with min/max re-sorted), dedups into
  the shape table, and stores `shape_id[state]`. The client's appearance table does the same for model elements and
  face directions (cull faces and the 6-bit full-face mask rotate with them). No runtime rotation in `game_sim` or the
  mesher; it is all table lookups.
- `uvlock` (keep textures world-aligned when the model turns) is an appearance-file option, client-only.
- **Budget**: logs 3, furnace 4 × `lit` 2 = 8, stairs 4 × 2 = 8 (shape derived), slabs 3 (bottom, top, double if
  stacking lands), trapdoor 4 × 2 × `open` 2 = 16, door 4 × `half` 2 × `open` 2 × `hinge` 2 = 32 (B5), a 24-way block
  24. All under ADR 0021's 64 cap.
- Facing semantics need one written convention [inference]: `facing` = the direction the block's **front** points;
  `orientable(from: player)` sets it to point toward the player (front faces the player, furnace style), and `offset`
  turns it (Bedrock `y_rotation_offset`), so stairs (Java: `facing` matches the player's facing) are `offset: 180`.

### Gaps
- No source compares runtime-rotated versus precomputed per-state shapes for cost; precomputation is the design
  default because our shape table is already per id.

---

## Q7. Boundary between block states and block entities

### Takeaway
State = small, finite, visible or predicted (collision, appearance, light, placement), changed by edits and broadcast
as a `BlockChanged`; block entity = unbounded, text, inventories, timers and progress, server-owned, sparse per chunk.
The NeoForge rule ("more than 8-9 bits … use a block entity") and our 64-state cap agree; doors and lit furnaces are
states, sign text and chest contents are not.

### Cited Findings
- "if you have a finite amount of states, use a blockstate … infinite or near-infinite … use a block entity", "more
  than 8-9 bits of data (i.e. more than a few hundred states)". — [NeoForge, Block states](https://docs.neoforged.net/docs/blocks/states) [primary]
- Doors are not block entities in Minecraft; the VS firepit's lit/extinct is a block variant; Luanti keeps inventories
  in node metadata (and leaks them to clients). — cited in `block_entities.md` ([Block entity](https://minecraft.wiki/w/Block_entity), [BEFirepit.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/Firepit/BEFirepit.cs)).
- Bedrock `multi_block` trait for beds and doors (two parts as one block). — [Microsoft Learn, Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits) [primary]

### Inferences
Decision table for B1 authors [inference]:

| Data | Where | Why |
|---|---|---|
| Orientation, half, axis, open/closed, lit, crop age 0..7, slab type | **State** (stored id) | finite, changes collision/appearance/light, predicted or rendered from chunk data |
| Fence/pane/wall connections, stair corner shape | **Derived** (computed at use, never stored) | a function of current neighbours (Q4) |
| Fluid in the same cell | **Fluid layer** (future ADR) | generic across blocks and fluids (Q5) |
| Random visual variety (rotation, offset, model pick) | **Hash of the position** (ADR 0022) | costs nothing, no id |
| Sign text, furnace progress, cooldowns, owner, mod data | **Block entity** (B5) | unbounded or server-only |
| Container items | **SQL item tables** via a block entity's `ContainerId` | INV-23/26 |
| Redstone-like propagated power | **Stored state, server-simulated** (if ever) | not derivable from immediate neighbours |

Validation guard: a property with more than 16 values, or a block whose state count exceeds the cap, is refused
with a hint to use a block entity.

### Gaps
- None beyond `block_entities.md`'s.

---

## Q8. Consolidated recommendation for B1 (what lives where, what to implement)

### Takeaway
Implement B1 as: state expansion (ADR 0021) + five engine behaviours in a fixed phase order inside `game_sim` +
derived connection masks + a new placement intent carrying `hit`, `yaw` and `pitch` + the "default state only" rule.
Everything predicted is compiled data in the snapshot; scripts, ticks, falling, fluids and drops stay server-side or
later.

### Cited Findings
- Sources as in Q1 to Q7; project constraints from ADR 0013, 0017, 0021, INVARIANTS (INV-01, 02, 05, 06, 16, 17, 22).

### Inferences
**Split by consumer** [inference]:

| Data / logic | Crate | Client gets it? | Predicted? |
|---|---|---|---|
| State expansion, `state_of`, `with_property`, default state | `game_content` → `game_voxel::BlockRegistry` | yes (snapshot) | — |
| `orientable`, `half` (state selection), `replaceable`, `requires_support` (bounded, non-recursive), target-cell rule | `game_sim::edit` (`placement_state`, `try_edit`) | yes | **yes** |
| `connects` predicate (per-id group bitsets), derived masks, stair corner shape | `game_voxel` (pure fn over a neighbour accessor) used by `game_sim` collision/raycast and the mesher | yes | **yes** (collision) |
| Rotated shapes per state, connected-shape tables | `game_content` at load → `game_voxel` shape table (B3) | yes | **yes** |
| Rotated models, multipart-by-mask appearance, `uvlock` | client appearance tables (ADR 0022) | client-only | no |
| Physics fields (climbable, friction) | fields, B3/S5 | yes | yes |
| `script(..)` hooks (veto, react), random/scheduled ticks, `falls`, drops/loot, block-entity logic, fluid flow | `game_server` | no | no |

**Implementation order inside B1** [inference]:
1. `game_content`: `properties` + `default`, state expansion (cartesian, declared order, canonical key with
   properties sorted by name), the 64-state cap, the `behaviors` enum with the five variants and their validation
   (property existence and value sets, one writer per property).
2. `game_voxel::BlockRegistry`: `block_of(id)`, `state_of(id)`, `with_property(id, prop, value)` via a per-block
   lookup vector (state ids of one block may be non-contiguous after pack updates, ADR 0021), `default_state(block)`,
   flags `REPLACEABLE`, `CONNECTS`, a support-rule table, `connect_groups`/`connects_to` bitsets.
3. `game_sim`: `PlaceContext`, `placement_state`, the phase order; `try_edit` uses it; support consequences (cell
   above) as in the grass report. Unit tests per behaviour; a proptest "client and server compute the same state for
   any (yaw, pitch, hit, face)" is trivial because it is one function, so instead test **table** cases (every 45°
   boundary, every face, hit_v 7/8) and an exhaustive sweep that every output is a legal state of the block.
4. `game_protocol`: the new `Place` payload, `EditError::NotDefaultState`/`BadPitch`, `PROTOCOL_VERSION` + 1, changelog,
   golden bytes; `CONTENT_HASH_VERSION` + 1 for the snapshot change.
5. `game_server`: validation and rejection tests (non-default state id, out-of-range pitch), `server-authority-review`.
6. Derived connections can land with B3 (they only matter once non-cube shapes exist), but the `connects` behaviour,
   its validation and the predicate belong in B1 so G4 and B3 build on a fixed vocabulary.
7. ADR: an amendment to ADR 0021 (or a new ADR "block behaviours and placement") recording the behaviour set, phase
   order, derived-state rule, the intent change, and "no waterlogged property until the fluids ADR".

**Determinism checklist** (INV-05) [inference]: integer yaw→direction, 1/16 integer hit, `BTreeMap`/`Vec` only, no
float in `game_sim`, behaviour order fixed by the engine (not by file order), unloaded neighbour = not connected on both
sides.

### Gaps
- Whether two-cell blocks (doors, two-tall plants) enter B1 depends on the G4 tall-grass decision.
- `slab` stacking (double slabs) needs the same "place into an occupied cell" semantics as replaceable targets; decide
  in the same ADR to avoid a second protocol bump.
- No measurements yet: derived-mask cost in `move_aabb`, mesher cost of connected models, snapshot size growth from
  behaviour data.
