# Block states (B1): Rust prior art, and how "states are ids" plugs into the code, B3, B4 and G4

Research date: 2026-12-11. Repository state: branch `voxel/foundation` at 62bd7b6 (S4b-6c), read without compiling.
Already established and not redone here: ADR 0021 (accepted: one `BlockId` per state, at most 64 states per block,
persisted keys such as `core:furnace[facing=north,lit=false]` with properties sorted by name, a closed set of engine
behaviours, per-consumer flat tables), ADR 0022 (appearance files, render buckets, box models on the 1/16 grid with
90° rotations taken from the state, a 6-bit face mask), `reports/Block system.md`, and
`research_notes/Block system/block_data_model.md` (the Minecraft, Bedrock, Luanti, Vintage Story and Veloren data
models). This note adds the code-level detail of Rust implementations and the file-by-file integration map.

External sources were fetched on 2026-12-11. GitHub sources come from the default branch (`main`/`master`) on that
date; no commit hash was visible in the fetched pages, so "main as of 2026-12-11" is the version. Anything not read in
a primary source is marked UNVERIFIED. Repository facts are cited by file path (relative to the repository root).

## Q1. How do Rust projects model block states (code-level prior art)?

### Takeaway
Every Rust Minecraft-compatible project (Valence, Azalea) uses a dense `u16` state id newtype as the stored value,
generated at build time from extracted vanilla data, with a separate kind enum for the base block, property get/set
as **mixed-radix arithmetic over a block's contiguous state range**, and per-state data either as generated `match`
arms (Valence) or as **flat static arrays indexed by state id with a one-byte fast-path class** (Azalea's collision
shapes). Veloren and the generic meshing crates take the opposite route (kind byte plus per-voxel attribute bits, or
no state concept at all). None of them is data-driven at runtime: a moddable engine must build the same tables at
load time instead of at compile time, and, because our world ids are append-only (ADR 0009), cannot rely on a
block's states being contiguous.

### Cited Findings

**Valence (valence-rs/valence, `main` as of 2026-12-11; README: "still early in development", "Targets the most recent
stable version of Minecraft", "the crates.io version is likely outdated"; no releases listed)** — [repo](https://github.com/valence-rs/valence)
- The build script reads `extracted/blocks.json` with `include_str!`, deserializes `TopLevel { blocks, shapes,
  block_entity_types }` with `serde_json` and emits a `TokenStream`. — [valence_generated/build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- `pub struct BlockState(u16);` (`Copy`), with `from_raw(id: u16) -> Option<Self>` (`Some` when `id <= max_state_id`),
  `to_raw`, `max_raw`, `from_kind(kind) -> Self` (the kind's default state) and `to_kind(self) -> BlockKind`, which is
  a `match self.0` with one or-pattern of state ids per block (`5 | 6 | 7 => BlockKind::X`, `_ => unreachable!()`).
  Each block also gets a `pub const SCREAMING_NAME: BlockState` for its default state. — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- `pub enum BlockKind` has one variant per block, `to_raw` is `self as u16`, `Default` is `Air`; it has `from_str`,
  `to_str`, `to_state`, `props`, `translation_key`, `to_item_kind`, `from_item_kind`, `ALL`. — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- `PropName` and `PropValue` are two global enums whose variants are the sorted `BTreeSet` of every property name and
  every property value across all blocks (so `PropValue::North`, `PropValue::True`, numeric values via
  `from_u16`/`to_u16`). — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- **Get/set are stride arithmetic.** For property `p`, `product` = product of the value counts of the properties
  declared after `p`; `get` is `match (self.0 - min_state_id) / product % values_count { … }` mapped to a
  `PropValue`; `set` is `Self(self.0 - (self.0 - min_state_id) / product % values_count * product + val_idx *
  product)`; a property or value the block lacks returns `None` / `self` unchanged; `set` is `#[must_use]`. — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- **Per-state data is generated `match` code, not tables**: `luminance() -> u8` (arms only for non-zero states),
  `is_opaque()` (arms for non-opaque states, `_ => true`), `is_replaceable()`, `blocks_motion()`,
  `block_entity_kind()`. `is_solid` is left as `// TODO`. `is_air` matches `AIR`, `CAVE_AIR`, `VOID_AIR`;
  `is_liquid` matches the kind. — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- **Collision shapes are deduplicated**: `const SHAPES: [Aabb; shape_count]` (f64 `DVec3` corners) and
  `collision_shapes(self)` matches the state id to a `&[u16]` slice of shape indices, returned as an
  `ExactSizeIterator<Item = Aabb>`. — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)

**Azalea (azalea-rs/azalea; `azalea-block` 0.16.0+mc26.1 on docs.rs)**
- `pub struct BlockState { id: BlockStateIntegerRepr }` with `pub type BlockStateIntegerRepr = u16;` (doc: "should be
  either `u16` or `u32`"), `pub const AIR: BlockState = BlockState { id: 0 }`, `is_air` compares to `AIR` only ("not
  other types like cave air"), `TryFrom<u32>` "Safely converts a u32 state ID", validity `state_id <= Self::MAX_STATE`.
  — [block_state.rs](https://docs.rs/azalea-block/latest/src/azalea_block/block_state.rs.html)
- Three representations convertible with `.into()`: `BlockState` ("the numerical protocol ID of a block state", how
  blocks are stored in the world), one struct per block implementing `BlockTrait` whose fields are its properties
  (`CobblestoneWall { east: WallEast::Low, … }`), and `BlockKind` (one variant per block, no state; converting it
  gives the default state). `Box::<dyn BlockTrait>::from(block_state)` then `downcast_ref` reads typed properties. —
  [azalea_block docs](https://docs.rs/azalea-block/latest/azalea_block/)
- `pub trait BlockTrait: Debug + Any { fn behavior(&self) -> BlockBehavior; fn id(&self) -> &'static str; fn
  as_block_state(&self) -> BlockState; fn property_map(&self) -> HashMap<&'static str, &'static str>; }` and `pub
  trait Property: FromStr { fn try_from_block_state(state: BlockState) -> Option<Self::Value>; fn to_static_str(&self)
  -> &'static str; }`: typed per-property access straight from a state id. — [lib.rs](https://docs.rs/azalea-block/latest/src/azalea_block/lib.rs.html)
- **Flat per-state arrays for physics**: the code generator emits `static COLLISION_SHAPES_MAP: [&LazyLock<VoxelShape>;
  N]` and `static OUTLINE_SHAPES_MAP: [...; N]` indexed by state id, a one-byte **class table** `static
  BASIC_COLLISION_SHAPES_MAP: &[u8; N]` used by `is_collision_shape_empty()` (`== 0`) and `is_collision_shape_full()`
  (`== 1`), deduplicated shapes `SHAPE{id}` built with `shape::box_shape(..)` and `Shapes::or`, a fallback to the full
  shape (`.get(id).unwrap_or(&&SHAPE1)`), and a `RANDOM_SHAPE_OFFSETS_MAP: &[u8; N]` (per-position jitter of plants,
  applied by `apply_shape_offset(*self, pos, ..)`). — [codegen shapes.py](https://raw.githubusercontent.com/azalea-rs/azalea/main/codegen/lib/code/shapes.py)
- The runtime trait is `BlockWithShape` with `collision_shape()`, `outline_shape()`, `is_collision_shape_empty()`
  (docs seen for azalea-physics 0.11.0 / MC 1.21.5 via a search snippet only, page not fetched: UNVERIFIED for the
  current version). — [BlockWithShape](https://azalea.matdoes.dev/azalea_physics/collision/trait.BlockWithShape.html)
- The block-generation macro (`make_block_states!` in `azalea-block-macros`) is not mentioned in the fetched docs
  pages: UNVERIFIED. `BlockBehavior` fields (friction, destroy time…) live in a `behavior` module not fetched:
  UNVERIFIED.

**Pumpkin (Pumpkin-MC/Pumpkin)**: both guessed raw paths (`pumpkin-data/build/block.rs`,
`pumpkin-data/src/block_state.rs`) returned 404 and a search found nothing primary. Its block-state layout is
UNVERIFIED and not used below.

**Veloren (`master` as of 2026-12-11)** — [common/src/terrain/block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- `pub struct Block { kind: BlockKind, data: [u8; 3] }` with `const _: () = assert!(size_of::<BlockKind>() == 1)`
  and `assert!(size_of::<Block>() == 4)`; `#[repr(u8)] pub enum BlockKind` (`Air = 0x00`, `Water = 0x01`, `Rock =
  0x10`, `Grass = 0x20`, `Earth = 0x30`, `Wood = 0x40`, `Leaves = 0x41`, `Misc = 0xFE`), "2^n aligned to allow bitwise
  checking of common conditions" (`is_fluid` = `kind as u8 & 0xF0 == 0`).
- Bit layout comment `BBBBBBBB CCCCCCCC AAAAAIII IIIIIIII`: kind, sprite category, attributes, sprite id ("Why is the
  sprite ID at the end? Simply put, it makes masking faster and easier"). Orientation is the attribute
  `sprite::Ori`, read with `get_attr::<sprite::Ori>()` (used by `rotation_mat`, `sprite_z_rot`) and written with
  `with_ori` = `self.with_attr(sprite::Ori(ori)).ok()`; `get_attr` dispatches on the sprite category and returns
  `AttributeError::NotPresent` when the category has no such attribute.
- Per-block properties are `match` code, not tables: `is_opaque` (per sprite, else `kind().is_filled()`),
  `is_solid`, `solid_height` (a float height per sprite, 1.0 for filled), `get_glow` (`Lava => 24`, glowing rocks 10,
  mushrooms 20…), `get_max_sunlight -> (u8, f32)` ("minimum block, attenuation": `Water => (0, 0.4)`, `Leaves => (9,
  255.0)`…).
- Note: Veloren's model is the "id + per-voxel state bits" option that ADR 0021 rejected; it is cited for its
  orientation-as-typed-attribute API and its glow/sunlight-filter per block, which B4 needs.

**all-is-cubes (kpreid; 0.10.0 on docs.rs)**
- A `Block` "occupies one unit cube of simulated physical space"; it is a `Primitive` (`Indirect` to a `BlockDef`,
  `Atom` colour, `Air`, `Recur` into a voxel `Space`…) plus a list of `Modifier`s; `evaluate()` "Converts this Block
  into a 'flattened' and snapshotted form which contains all information needed for rendering and physics";
  `evaluate_and_listen()` installs change listeners. — [Block](https://docs.rs/all-is-cubes/latest/all_is_cubes/block/struct.Block.html)
- `Modifier` (`#[non_exhaustive]`): `Attributes`, `Tag`, `Quote`, `Rotate(GridRotation)` ("normally used through
  `Block::rotate()`"), `Composite`, `Zoom`, `Move`, `Inventory`. — [Modifier](https://docs.rs/all-is-cubes/latest/all_is_cubes/block/enum.Modifier.html)
- A `Space` keeps `SpaceBlockData`, "Information about the interpretation of a block index", with `block()` and a
  cached-looking `evaluated()` ("TODO: Describe when this may be stale"). That a `Space` stores a per-cube `u16`
  index into a palette of distinct blocks, each with its cached evaluation, is the natural reading but was not
  confirmed in the fetched page: UNVERIFIED. — [SpaceBlockData](https://docs.rs/all-is-cubes/latest/all_is_cubes/space/struct.SpaceBlockData.html)

**block-mesh-rs (`block-mesh` 0.2.0)** and **bevy_voxel_world (0.20.0)**
- `pub trait Voxel { fn get_visibility(&self) -> VoxelVisibility; }` with `VoxelVisibility::{Empty, Translucent,
  Opaque}` ("Translucent: Should produce geometry, and also light can pass through"). — [block_mesh lib.rs](https://docs.rs/block-mesh/latest/src/block_mesh/lib.rs.html)
- `pub trait MergeVoxel: Voxel { type MergeValue: Eq; fn merge_value(&self) -> Self::MergeValue; }` documented as
  "The value used to determine if this voxel can join a given quad in the mesh … Often this is some material
  identifier"; `greedy_quads`: "All quads created will have the same 'merge value'". — [block_mesh greedy.rs](https://docs.rs/block-mesh/latest/src/block_mesh/greedy.rs.html)
- bevy_voxel_world: a voxel is `Unset`, `Air` or `Solid(material)`, the material type being the
  `VoxelWorldConfig::MaterialIndex` associated type (examples use `u8`), with `texture_index_mapper` returning
  `Arc<dyn Fn(u8) -> [u32; 3]>` (top, sides, bottom). No block-state or per-voxel orientation concept is documented.
  The docs' compatibility table maps Bevy 0.20 to `^0.18.0`, inconsistent with the 0.20.0 crate version; not
  checked further. — [bevy_voxel_world docs](https://docs.rs/bevy_voxel_world/latest/bevy_voxel_world/)

### Inferences
- The three Rust patterns worth copying are: (1) a `u16` state newtype that is what chunks store (Valence, Azalea);
  (2) a separate base-block handle for "what block is this" questions (`BlockKind`); (3) per-state physics as a flat
  array with a **one-byte class** for the common empty/full cases (Azalea's `BASIC_COLLISION_SHAPES_MAP`) plus a
  deduplicated shape table (both Valence and Azalea dedupe shapes).
- What cannot be copied: their tables are generated by `build.rs` from a closed vanilla data set, so `PropName` /
  `PropValue` can be Rust enums and state ranges are contiguous. Our blocks come from packs at runtime (ADR 0009 to
  0011), so property names and values must be **interned at load** (`PropertyId`, value index) and every table is a
  `Vec` built by `game_content`.
- **Contiguity trap**: Valence's `get`/`set` formula needs each block's states at `min_state_id ..
  min_state_id + count`. Our world ids are append-only and never reused (ADR 0009), and ADR 0021 says a property
  *added* by a pack update keeps the old ids for the default value and therefore appends the new states at the end
  of the id space. A block's states are contiguous in a fresh world but not after such an update. The stride
  arithmetic must therefore run on a **local state index** (dense, `0..count`, recomputed at each load from the
  keys), with two small tables mapping world id → (block type, local index) and (block type, local index) → world
  id. That is two array reads instead of Valence's pure arithmetic, still O(1) and branch-free.
- block-mesh's `MergeValue` and our `FaceKey` are the same idea: merge on what the vertices carry, never on the id.
  Our greedy mesher already does this (see Q3), which is why states-as-ids does not break merging as long as each
  state's appearance carries every visual difference.
- Veloren's `get_attr::<sprite::Ori>()` and Azalea's `Property::try_from_block_state` show the ergonomic target for
  typed access: `state.get::<Facing>()`; for us the typed layer sits on top of interned ids resolved once at load.

### Gaps
- Pumpkin's generated `BlockState` (rumoured flat per-state structs with flags, luminance, opacity, shape indices) is
  UNVERIFIED: the paths 404'd and no primary page was found.
- Whether Valence's generated `match` arms compile into lookup tables or bitset tests was not measured; no source.
- No Rust project found that builds per-state tables from **runtime** pack data with mods (the closest is
  all-is-cubes' per-`Space` evaluated-block cache, UNVERIFIED in detail).

## Q2. Where does the code stand today, and what changes where for "states are ids"?

### Takeaway
Everything per-voxel already goes through `BlockId` → flat `Vec` lookups (`BlockRegistry::flags`, `BlockAppearances::get`),
and the greedy mesher merges on appearance, not on id. So "states are ids" needs **no change to chunks, codec,
protocol bytes, persistence schema, collision or the mesher's algorithm**. The real work is at load time
(`game_content`: properties, state expansion, per-state flags and appearances, key canonicalisation, indexes instead
of linear scans), one new face-flag pair for texture quarter turns fixed by the state (log axis), and placement
(which state the client may send). Estimated B1 size: roughly 1,200 to 1,800 lines including tests, most of it in
`game_content` and `game_voxel`.

### Cited Findings (repository, read 2026-12-11)
- **Registry today**: `BlockRegistry { names: Vec<String>, flags: Vec<BlockFlags>, colors: Vec<[u8; 3]> }`, built
  from `Vec<BlockDef { name, flags, color }>` in id order; `BlockFlags(u8)` with `SOLID` (bit 0, collision and
  support), `OPAQUE` (bit 1, hides faces and darkens AO), `BREAKABLE` (2), `PLACEABLE` (3), `UNKNOWN` (4), bits 5 to 7
  free; `flags(id)` returns `UNKNOWN_BLOCK` (solid, opaque, untouchable) past the end; `id_of(name)` is a linear scan
  ("names are looked up at load time only"); `new` rejects any name failing `is_valid_name` (`namespace:path`,
  `[a-z0-9_]` only) and more than 65,536 entries. No textures, render kind or shape: those are client-side
  appearance data. — `crates/game_voxel/src/registry.rs`
- **Appearance today**: `BlockAppearances(Vec<BlockAppearance>)` indexed by id; `BlockAppearance { faces:
  [FaceTexture; 6], tint: [u8; 3], random_rotation: [bool; 6] }`, `FaceTexture { layer: u16, flags: FaceFlags(u8) }`,
  `FaceFlags::TINTED` (bit 0) and `RANDOM_ROTATION` (bit 1); `MISSING` past the end. — `crates/game_voxel/src/appearance.rs`
- **Greedy mesher lookups**: `Columns::new` does one `registry.is(block, OPAQUE)` per *run* of equal ids over the
  34³ padded sample ("Runs of the same block are the rule"), `is_filled = block != BlockId::AIR`; faces are visible
  where `filled & !(opaque >> 1)`; each visible face reads `appearances.get(block)` once and builds a `FaceKey(u64)` =
  layer (bits 0..16) | flags (16..24) | tint (24..48) | 4-corner AO (48..56); merging compares keys only, so "blocks
  that look alike merge even if their ids differ" (test `merge_follows_the_look_not_the_id`). AO reads the same
  opaque bit columns. — `crates/game_voxel/src/mesher/greedy.rs`
- `mesh_naive` uses the same rules (`registry.is(padded.get(p), OPAQUE)`), `mesh_known_empty` decides from uniform
  storages and `OPAQUE`, `ChunkMesh::blocks` keeps the first cell's id for the tint lookup, `PaddedChunk { blocks:
  Vec<BlockId> }`. — `crates/game_voxel/src/mesher.rs`
- **Vertex layout** (24 bytes): `POSITION` `Float16x4`, `NORMAL` `Snorm8x4`, `UV_0` `Float16x2` tiling coordinates
  "never rotated (the shader turns the faces flagged `RANDOM_ROTATION`)", `UV_1` `Float16x2` = (texture layer, face
  flags) "integers in 0..=255, exact", plus a `Unorm8x4` tint/AO colour; one layout for every chunk mesh "or a second
  layout would split the one batch". — `crates/game_client/src/terrain/chunks.rs`
- **Collision**: `move_aabb(world, registry, aabb, delta)` collects, for each cell of the swept box in a fixed order,
  `Aabb::block(cell)` when `registry.is(block, SOLID)` (cells outside the world are solid; an unknown cell freezes
  the move), then clamps Y, then the dominant horizontal axis. — `crates/game_sim/src/physics/collision.rs`
- **Edits**: `try_edit(world, registry, edit, players, cooldown, now)`: break requires non-air and `BREAKABLE`;
  place requires a registered (`name(block).is_some()`) and `PLACEABLE` block, a `SOLID` `against` cell, an **air**
  target cell, and no overlapping player box; shared by client prediction and server. — `crates/game_sim/src/edit.rs`
- **Wire intent**: `enum Edit { Break { block: BlockPos }, Place { against: BlockPos, face: Face, block: BlockId } }`
  ("Append variants at the end only"); `PROTOCOL_VERSION = 8`. — `crates/game_protocol/src/edit.rs`,
  `crates/game_protocol/src/lib.rs`
- **Server validation**: `check_and_apply` checks session, bounds, rate limit (token bucket), reach of the closest
  point of the targeted block (`within_reach`, `EDIT_REACH + REACH_SLACK`) from the server-side eye, then calls
  `try_edit`; "Line of sight is not checked: the client does not send a look direction". — `crates/game_server/src/edit.rs`
- **Client choice of block**: `placeable_blocks(registry)` iterates **every id** with `PLACEABLE` in registry order
  as the hotbar ("until there is an inventory"), and `edit_from_mouse` sends `Edit::Place { against, face, block:
  placeable_blocks(..).nth(selected) }`. Targeting: `is_targetable` = any non-air; `is_solid` reads `SOLID`. —
  `crates/game_client/src/player/control.rs`, `crates/game_client/src/terrain/chunks.rs`
- **World generation** resolves names once: `block_id(registry, name)` → `registry.id_of(name)`, stored as
  `BlockId` fields (`stone`, `sand`, biome `top`/`filler`), and fills `ChunkStorage` with those ids. —
  `crates/game_worldgen/src/lib.rs`, `crates/game_worldgen/src/biome.rs`
- **Content**: `BlockEntry { solid, opaque, breakable, placeable (default true), color }`, `deny_unknown_fields`;
  `validate` collects every error; `assign_block_ids(content, table)` keeps persisted ids, appends new names in
  content order, makes removed names placeholders, uses `content.id_of(&row.name)` per row and
  `table.iter().any(|row| row.name == name)` per content id (both linear). — `crates/game_content/src/blocks.rs`,
  `crates/game_content/src/blocks/ids.rs`
- **Content hash**: BLAKE3 over `CONTENT_HASH_VERSION = 1` and `(name, flags byte, colour)` per id. —
  `crates/game_content/src/content_hash.rs`
- **Persistence**: `block_names (id INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535), name TEXT NOT NULL UNIQUE)`,
  commented "Append only: a row is never updated nor deleted, an id never reused"; rows appended with `INSERT …
  WHERE ?1 = (SELECT COALESCE(MAX(id) + 1, 0) …)`. — `crates/game_persistence/migrations/20261210120000_world.up.sql`,
  `crates/game_persistence/src/database.rs`
- **Content files**: `content/core/blocks/` holds 13 blocks; `oak_log`'s appearance says "Vertical only until block
  states (ADR 0021) bring orientation" and "the end rings will turn with the log's axis once block states exist". —
  `content/core/assets/blocks/oak_log.ron`
- **Block items** (accepted design, no code yet): every placeable block gets a generated item of the same name with
  `places` = the block; an item id is in-memory only (`ItemTypeId(u16)`). — `docs/adr/0023-item-definition-model.md`,
  `reports/Item system.md`

### Inferences

**What changes where (B1 only).**

| Crate | Change | Est. lines (code + tests) |
|---|---|---|
| `game_voxel` | `BlockRegistry` gains a block-type layer: `BlockType(u16)` (in-memory, content order, never persisted), per-type `{ name, properties: Vec<PropertyDef { name, values, stride }>, states: Vec<BlockId> /* local index → world id */, default: BlockId }`, per-state `state_info: Vec<(BlockType, u16 /* local index */)>`; `type_of(id)`, `default_state(type)`, `property(id, PropertyId) -> Option<u8>`, `with_property(id, PropertyId, u8) -> Option<BlockId>`, key formatting/parsing `ns:path[k=v,…]`, `is_valid_key`; a `BTreeMap<String, BlockId>` (or sorted `Vec`) name index replacing the linear `id_of`; `FaceFlags` gains a 2-bit fixed quarter turn (see below). `flags` stays a per-state `Vec<BlockFlags>`: `PLACEABLE` becomes per state. | 400–600 |
| `game_content` | `BlockEntry` gains `properties` (sorted, ≤ 64 states, values `[a-z0-9_]+`, bool and integer-range shorthands) and `behaviors` (closed enum: `orientable(..)`, `axis`, `replaceable`, `requires_support(..)` as data only in B1); deterministic expansion (properties sorted by name, last property varies fastest, Minecraft/Valence order); per-state flags (e.g. `PLACEABLE` only on states reachable by placement); per-state appearance derived from the block appearance plus the state's rotation (face permutation and fixed quarter turns), or per-state overrides in the appearance file (`variants` keyed by partial state, Minecraft blockstate files); `assign_block_ids` matches canonical keys through maps (not scans), canonicalises legacy keys (`core:oak_log` ⇒ `core:oak_log[axis=y]` as the default state) **in memory**; `CONTENT_HASH_VERSION` 2 hashing the per-state rows (or the type definitions plus the id table). | 600–900 |
| `game_sim` | `try_edit` unchanged if `PLACEABLE` is per state; a shared pure `placement_state(registry, type, face, yaw_q16) -> BlockId` (orientable: facing from the yaw quadrant or the clicked face; axis: from the face) so that the client predicts exactly the state it sends; `test_app::test_registry` gains a stateful block. | 120–200 |
| `game_client` | Hotbar lists block **types** (default states), not every state id (`placeable_blocks` would otherwise list each orientation); `edit_from_mouse` maps type + look to `placement_state`; terrain shader applies the fixed quarter turns (`(fixed + random) & 3`, same code path as `random_quarter_turns`). | 80–150 (+ ~20 WGSL) |
| `game_server` | None for validation (`try_edit` checks per-state `PLACEABLE`); a load-time log line of ids used versus 65,536 (ADR 0021 confirmation). Later, with I0, check that the held item's block type equals `type_of(block)`. | 10–40 |
| `game_protocol` | None: `Edit::Place { block: BlockId }` keeps its bytes and its meaning ("place this id"). The golden snapshot stays. | 0 |
| `game_persistence` | No schema change: keys are `TEXT`. Tests that a key with `[`, `=`, `,` round-trips. | 0–40 |
| `game_worldgen` | `block_id(registry, name)` resolves a plain type name to its default state (and accepts a full key); goldens unchanged because tests build their own registry. | 10–30 |

**Why the mesher needs almost nothing.** Greedy merging is keyed on `FaceKey` (layer, flags, tint, AO), never on
the id, and `ChunkMesh::blocks` is only used for the tint. So two orientations of a furnace merge only if their
faces really show the same layer, which is correct. The **one real gap** is a texture turned within a face by the
state: an `axis=x` log shows the bark with its grain horizontal on four faces, i.e. the same layer with a fixed
quarter turn. Today `FaceTexture` cannot express that, and an `axis=x` and `axis=z` log side would carry identical
keys and merge with wrong UVs. Adding a 2-bit "fixed quarter turns" field to `FaceFlags` (bits 2–3 are free) puts the
turn in `FaceKey` (bits 16..24), in `UV_1` (still an integer ≤ 255, exact in `Float16`), and in the shader's existing
per-cell rotation path, so the merge stays exact and the vertex layout stays 24 bytes. `unit_faces.rs` must then
compare the effective turn (it already compares "UV orientation in the cell").

**Placement without a protocol change.** Because the client sends a `BlockId`, i.e. a state, it could ask for a lit
furnace, an open door or a fully grown crop. The orientation is not a cheat vector (a real player can turn to get any
facing), so the rule can be: **only states whose non-placement properties equal their defaults are `PLACEABLE`**,
computed per state at load. `try_edit` already checks `registry.is(block, PLACEABLE)`, so the server needs no new
check, prediction stays exact, and `Edit` keeps its bytes. A server-side cross-check of the facing against the
server's view of the player's yaw would be stricter but needs yaw in the edit path (it is not there today) and gains
nothing for orientation; it matters only if a placement property becomes gameplay-relevant (slab half from the hit
point: then the hit position joins the message, which is a protocol bump; out of B1).

**Persistence conflict to settle in the ADR.** ADR 0021 says an added property "renames the existing ids in place",
but the `block_names` schema comment says a row is "never updated nor deleted". Canonicalising at load (a stored
`core:oak_log` is read as `core:oak_log[axis=y]`, the default) satisfies both without any write, provided a
property's **default value never changes** (otherwise every old id silently changes meaning). That needs a validation
rule or a pinned default per property, and a test "adding `axis` to `oak_log` keeps old worlds' ids".

**Load-time complexity.** `id_of` and `assign_block_ids` are O(n) per lookup, O(n²) per load: at 60,000 states that is
about 3.6 × 10⁹ string comparisons. A `BTreeMap<&str, BlockId>` (deterministic, allowed in `game_sim`'s rules) makes it
O(n log n).

**Registry snapshot (N8).** Sending one row per state (~40 B name + flags + colour) is about 2.4 MB at 60k states.
Sending the block-type definitions plus, per type, the list of world ids of its states in local-index order (mostly
runs, ~2 bytes per state before compression) lets the client expand states with the same deterministic function and
cuts that to roughly 120 KB at 60k states (inference, not measured).

### Gaps
- The exact line counts are estimates from the size of the comparable existing code (`registry.rs` 268 lines,
  `blocks.rs` 468, `ids.rs` 301, `appearance.rs` in `game_content` 792); not measured against a prototype.
- Whether the client hotbar should list types or a curated list is a UX decision for the owner, and becomes moot with
  I4 (inventory hotbar).

## Q3. Which per-state properties must be flat tables for the hot paths, and what do they cost at 10k to 60k states?

### Takeaway
Keep a **small shared core** of about 8 to 10 bytes per state, read by the mesher, `game_sim` and the light pass:
flags (1–2 B), a shape-class byte with a shape index (3 B, Azalea's empty/full fast path), a packed light byte (1 B),
a 6-bit full-face mask (1 B), and the state decode pair (4 B). That is about 100 KB at 10k states and 600 KB at 60k,
L2-resident. Client appearance (34 B per state today) and names (~60 B per state) are cold or per-visible-face data:
about 2 MB and 3.6 MB at 60k, acceptable, and appearances can be deduplicated behind a `u16` index.

### Cited Findings
- Java caches about 30 fields per `BlockState` (`lightEmission`, `canOcclude`, `replaceable`, `isRandomlyTicking`,
  `occlusionShapesByFace`, `propagatesSkylightDown`, `lightBlock`…). — [BlockStateBase, mappings.dev 1.21.4](https://mappings.dev/1.21.4/net/minecraft/world/level/block/state/BlockBehaviour$BlockStateBase.html) (via `research_notes/Block system/block_data_model.md`)
- Azalea: per-state `u8` class table for empty/full collision and per-state shape references, plus a per-state `u8`
  random-offset table. — [codegen shapes.py](https://raw.githubusercontent.com/azalea-rs/azalea/main/codegen/lib/code/shapes.py)
- Valence: per-state luminance, opacity, replaceable and blocks-motion as generated matches, shapes deduplicated into
  `SHAPES` with per-state index slices. — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- Veloren: glow level and `(minimum sunlight, attenuation)` per block, i.e. emission plus a filter, not a single
  opaque bit. — [block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- Minecraft Java vanilla needs 15 bits for its global state palette (between 16,385 and 32,768 states); Bedrock caps a
  world at 65,536 permutations. — `research_notes/Block system/block_data_model.md` (Minecraft Wiki, Microsoft Learn)
- Our mesher does one flag lookup per run of equal ids over the 39,304-cell padded sample, and one appearance lookup
  per visible face. — `crates/game_voxel/src/mesher/greedy.rs`
- `BlockAppearance` is `[FaceTexture; 6]` (`u16` + `u8`, 4 bytes each with padding) + `[u8; 3]` + `[bool; 6]`. —
  `crates/game_voxel/src/appearance.rs`

### Inferences
Per-state tables (sizes computed from the field types; Rust layout of `BlockAppearance` ≈ 24 + 3 + 6 = 33 → 34 B):

| Table | Consumers | Per state | 10k states | 60k states | When |
|---|---|---|---|---|---|
| `flags: Vec<BlockFlags>` (u8 → u16 when bits run out: `SOLID`→`COLLIDES`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, `REPLACEABLE`, `DRAWS_CUBE`, `RANDOM_TICKS`…) | sim, mesher, server | 1–2 B | 10–20 KB | 60–120 KB | B1 |
| `state_info: Vec<(BlockType, u16)>` | property get/set, items, debug | 4 B | 40 KB | 240 KB | B1 |
| per type `states: Vec<BlockId>` | `with_property`, expansion | 2 B | 20 KB | 120 KB | B1 |
| `shape_class: Vec<u8>` (0 empty, 1 full cube, 2 boxes) + `shape: Vec<u16>` into a deduplicated `Vec<ShapeBoxes>` (≤ 8 boxes on the 1/16 grid, 6 B per box as `u8` corners) | collision, selection, mesher | 3 B | 30 KB | 180 KB | B3 |
| `full_faces: Vec<u8>` (6-bit "this face fully hides its neighbour") | mesher culling, light | 1 B | 10 KB | 60 KB | B3 |
| `light: Vec<u8>` (emission nibble ⏐ opacity nibble) + flag `SKY_PASSES` | light BFS (client), sky light (server) | 1 B | 10 KB | 60 KB | B4 |
| `appearance: Vec<u16>` index into deduplicated `Vec<BlockAppearance>` (or the 34 B struct per state) | mesher (per visible face) | 2 B (34 B) | 20 KB (340 KB) | 120 KB (2.0 MB) | B1 |
| `render_kind: Vec<u8>` (cube, cross, tuft, box model, none) and bucket | client mesher / plant renderer | 1 B | 10 KB | 60 KB | G4 / ADR 0022 stage D–F |
| `support: Vec<u8>` index into a small table of support rules (0 = none) | `try_edit` | 1 B | 10 KB | 60 KB | G4 |
| `names: Vec<String>` + `BTreeMap` index | load, debug, persistence | ~60–100 B | ~1 MB | ~4–6 MB | B1 (cold) |

- The hot core (flags, shape class/index, full-face mask, light) is 6–7 B per state, ~60–70 KB at 10k and ~400 KB at
  60k: it fits in L2, and the per-run caching in `Columns::new` already removes most lookups for uniform runs. Total
  shared core with the decode tables: about 100 KB at 10k, 600 KB at 60k.
- Struct-of-arrays, not a `Vec<StateRow>`: each consumer touches only its own arrays (the mesher never reads light
  in B1/B3; collision never reads appearance), and the server never builds client tables.
- Shapes, appearances and support rules should be deduplicated: rotations multiply states but not distinct shapes
  much (a 4-facing stair has 4 shapes, not 4 × its other properties).
- Rotation is applied **at load**: each state's boxes, face masks and face textures are precomputed rotated, so no
  hot path ever rotates anything (Valence/Azalea precompute per-state shapes the same way).
- Everything is `Vec` indexed by id, iterated in id order: deterministic for `game_sim` (no `HashMap`, INV-05).

### Gaps
- No measured cache behaviour of per-state tables in any engine (also a gap in `block_data_model.md`); the 60k
  figure is a budget ceiling, not a forecast. A `divan` bench of `mesh_greedy` with a 60k-entry registry would settle
  it.
- Whether to widen `BlockFlags` to `u16` now or when bit 8 is needed: changes the content-hash bytes either way
  (`CONTENT_HASH_VERSION` bump).

## Q4. What is the cleanest Rust API?

### Takeaway
Keep `BlockId(u16)` as the stored **state** id (ADR 0021 "the hot path stays keyed by a `BlockId`"; renaming it
touches every crate for no behavioural gain), document it as "block state id", and add an in-memory `BlockType(u16)`
for the base block (Valence `BlockKind`, Azalea `BlockKind`, our `ItemTypeId`). Property names and values are
interned at load into `PropertyId(u16)` and a value index `u8`; engine behaviours resolve the properties they need
once at load (`Orientable { facing: PropertyId }`), and a thin typed layer (`Facing`, `Axis`, growth `age: u8`) sits
on top, so no hot path compares strings and `game_sim` stays deterministic.

### Cited Findings
- Valence keeps `BlockState(u16)` and `BlockKind` apart and exposes `get(PropName) -> Option<PropValue>` /
  `set(PropName, PropValue) -> Self` (`#[must_use]`, unchanged when the property is absent). — [build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs)
- Azalea keeps `BlockState { id: u16 }`, `BlockKind`, and typed per-block structs with property fields, converting by
  `.into()`; `Property::try_from_block_state(state) -> Option<Value>`. — [azalea_block docs](https://docs.rs/azalea-block/latest/azalea_block/), [lib.rs](https://docs.rs/azalea-block/latest/src/azalea_block/lib.rs.html)
- Veloren: typed attributes with `get_attr::<sprite::Ori>()` returning `Result<_, AttributeError::NotPresent>`. —
  [block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- ADR 0021 already names `state_of(id)` and `with_property(id, name, value)` on `BlockRegistry`. — `docs/adr/0021-block-definition-model.md`
- `game_sim` forbids std `HashMap`/`HashSet` via `clippy.toml` and requires stable iteration order. — `crates/game_sim/AGENTS.md`
- The item model already uses an in-memory type id reassigned at each start (`ItemTypeId(u16)`). — `reports/Item system.md`

### Inferences
- Sketch (names indicative):
  ```rust
  pub struct BlockId(pub u16);          // unchanged: a block *state*, what chunks, wire and sim carry
  pub struct BlockType(pub u16);        // in-memory, content order, never persisted nor sent as such
  pub struct PropertyId(pub u16);       // interned property name, registry-wide
  impl BlockRegistry {
      pub fn type_of(&self, id: BlockId) -> Option<BlockType>;
      pub fn default_state(&self, t: BlockType) -> BlockId;
      pub fn property(&self, id: BlockId, p: PropertyId) -> Option<u8>;              // value index
      #[must_use] pub fn with_property(&self, id: BlockId, p: PropertyId, v: u8) -> Option<BlockId>;
      pub fn property_id(&self, name: &str) -> Option<PropertyId>;                 // load time only
      pub fn key(&self, id: BlockId) -> Option<String>;                           // "core:oak_log[axis=x]"
  }
  ```
  `with_property`: `(t, i) = state_info[id]`; `d = i / stride % count`; `i' = i - d*stride + v*stride`;
  `types[t].states[i']`. Two loads, no branch on strings.
- Typed access for engine code: `Facing::from_value(registry.property(id, behaviour.facing)?)`, where
  `game_content` validated at load that the property's values are a subset of the enum's names and stored the
  value→variant mapping. This avoids Valence's global `PropValue` enum, which a mod could not extend.
- `BlockId` stays the wire and chunk type, so the protocol, codec and persistence need no rename; a doc comment and
  a glossary entry ("block state id") are enough. A `BlockStateId` rename was considered and rejected: ~every crate
  touches `BlockId`, it changes nothing at runtime, and ADR 0021 already fixed the semantics.
- Avoid string keys at runtime: string `get("facing")` is fine for tools and tests, never in `try_edit`, the mesher
  or a tick system.

### Gaps
- Whether `BlockType` should be part of the N8 snapshot as such or recomputed by the client from the keys is open.

## Q5. How do B3 (shapes), B4 (light) and G4 (plants) plug into per-state tables without rework?

### Takeaway
All three are new per-state columns filled at load from data plus the state's rotation, read where a flag is read
today. B3 replaces the `SOLID` test in `move_aabb` and the `OPAQUE` bit columns of the mesher with the shape class /
boxes and a 6-bit face mask; B4 adds a nibble-packed light byte per state; G4 needs `REPLACEABLE` (free flag bit 5),
a per-state support-rule index, a client render kind per state, and `age` as an ordinary property stepped by
`with_property` from a server-only random tick. None of them changes `BlockId`, the chunk format or (except B4's sky
light) the protocol, provided B1 lands per-state tables, interned properties and load-time rotation.

### Cited Findings
- B3 per `reports/Block system.md`: boxes on a 1/16 grid (256 of our 1/4096 units, exact integers), `move_aabb`
  pushes each box (fast path for full cubes, at most 8 boxes, one extra row below), step-up 9/16, selection = DDA
  cell then per-box slab test, mesher culls only against a full opaque neighbour side (6-bit mask), `SOLID` splits
  into "has collision" and a per-side support mask. — `reports/Block system.md`
- ADR 0022: element boxes with per-face texture and `cullface`, "90° rotations from the block state", "Box models with
  sub-block positions need a new layout either way". — `docs/adr/0022-block-appearance.md`
- Azalea precomputes per-state collision **and** outline (selection) shapes, plus an empty/full class byte. —
  [codegen shapes.py](https://raw.githubusercontent.com/azalea-rs/azalea/main/codegen/lib/code/shapes.py)
- B4: client block light, server sky light, 0–15 levels, stored per vertex. — `reports/Block system.md`;
  Veloren's per-block glow and `(min sunlight, attenuation)`. — [block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- G4 needs: `REPLACEABLE` ("bit 5 of `BlockFlags` is free"), `requires_support` checked inside the shared `try_edit`
  (bounded, non-recursive), a render kind in the appearance file, `is_filled = block != AIR` replaced by a "no cube"
  draw kind, behaviours as compiled data (never scripts, ADR 0013), a `CONTENT_HASH_VERSION` bump for anything
  stored outside the `u8` flags, regrowth via a server scheduler. — `reports/Grass as plant blocks.md`
- `try_edit` today: target must be air; `against` must be `SOLID`. — `crates/game_sim/src/edit.rs`

### Inferences
**B3 (shapes).**
- Tables: `shape_class[id]`, `shape[id]` → deduplicated collision boxes; `selection[id]` (often equal to collision;
  a flower has none for collision but a selection box); `full_faces[id]` (6 bits) for culling and per-side support.
  All computed at load by rotating the block's box list by the state's orientation (quarter turns around Y, or the
  `axis` permutation), so `move_aabb` stays a pure function reading `(class, boxes)` with integer arithmetic.
- `move_aabb`: replace `registry.is(block, SOLID)` → `match shape_class { 0 => skip, 1 => push(Aabb::block(cell)),
  _ => for b in boxes { push(b.at(cell)) } }`. Full cubes keep today's cost.
- Mesher: today one `opaque` bit-column set per axis is used for both "hides my neighbour" and AO. With partial
  faces, a cell hides the face of its `-x` neighbour only if its own `-x` face is full: build per-direction columns
  (`hides[face]`, 6 sets instead of 1; the `Columns` struct grows from 2×3 to 7×3 vectors of 1,156 `u64`) from
  `full_faces[id]`, and keep AO on "full opaque cube" only. Cells with `shape_class == 2` are excluded from `filled`
  (the cube path) and meshed by a second, non-greedy box path appending to the same `ChunkMesh`. Positions on the
  1/16 grid fit `Float16` exactly (multiples of 1/16 up to 32 need 9 bits of mantissa), so the 24-byte layout could
  survive; ADR 0022 expects a new layout anyway for UVs on sub-faces. Greedy equality is unaffected for full cubes.
- Because rotation and per-face masks are per state, an `axis=x` log or a rotated stair needs no code beyond the
  load-time rotation of its boxes and face textures.

**B4 (light).**
- Tables: `light[id] = emission << 4 | opacity` and a flag `SKY_PASSES` (leaves and glass pass sky light, attenuated
  or not). Emission per state is how a lit furnace (`lit=true`) glows and an unlit one does not: no special code.
  Opacity per face for slabs can reuse `full_faces` (Minecraft's `useShapeForLightOcclusion`, cited in the shapes
  note) instead of a new table.
- The client light flood fill runs on the same `Neighbourhood` snapshots as the mesher and reads only `light[]` and
  `full_faces[]`; the server sky-light pass reads `light[]` and `SKY_PASSES`. Both are integer, deterministic and
  keyed by state id; nothing in B1 needs to anticipate them except "per-state tables are `Vec`s built at load".

**G4 (plants).**
- `replaceable` behaviour → per-state `REPLACEABLE` flag (bit 5); `try_edit`'s "target must be air" becomes "air or
  `REPLACEABLE`", and `ObstructedByPlayer` skips non-colliding states (`shape_class == 0`).
- `requires_support(side: down, on: [...])` → per-state `support[id]` index into a small rule table (side + sorted
  `Vec<BlockType>` or a bitset over types); `try_edit` checks it on place, and the bounded dependent-break rule reads
  `support[world.block(pos.up())]` on break. Using `BlockType` rather than state ids in the rule makes "on any state
  of `core:dirt`" free.
- Render kind (cube / cross / tuft / box model / none) lives in the **client** appearance per state (ADR 0022 split):
  `render_kind[id]`; the shared mesher only needs a per-state `DRAWS_CUBE` flag (or the B3 `shape_class`) to replace
  `is_filled = block != BlockId::AIR`, and `mesh_known_empty` stays conservative.
- Growth stage: `properties: (age: (0, 3))` gives 4 states per plant; per-state `RANDOM_TICKS` flag (server-only
  table, not in the client snapshot) selects the states a server-side random tick visits, and the tick's effect is
  `with_property(id, age, age + 1)`: O(1), deterministic, persisted as an ordinary edit with its journal row. A mature
  state (`age=3`) simply lacks `RANDOM_TICKS`.
- With states as ids, `PLACEABLE` per state also makes "a player places a seedling, never a grown plant" automatic
  (only `age=0` is placeable), matching the placement rule in Q2.
- Budget: plants with `age` (4) × a few kinds are a few dozen ids; the risk to the 65,536 budget comes from
  multiplying orientation × several booleans, which ADR 0021's 64-state cap already bounds.

### Gaps
- The cost of 7 sets of face columns in the greedy mesher versus today's 2 is unmeasured (needs the `greedy` bench).
- Whether `Float16` positions on the 1/16 grid avoid cracks between box faces and cube faces in practice is an
  inference, not tested.
- The selection shape for non-colliding blocks (flowers) and how `ObstructedByPlayer` treats tall plants are design
  choices for the B3/G4 ADRs.

## Q6. Which existing tests, benches and snapshots would be affected?

### Takeaway
No golden snapshot should change in B1 (chunk codec, protocol and `game_net` goldens are keyed by ids and bytes that
B1 does not alter); unit tests and proptests around the registry, id assignment, content hash, appearance loading,
greedy/naive mesher equality and the client hotbar need additions or updates, and the mesher benches must be rerun
because `FaceFlags` gains bits.

### Cited Findings (repository)
- Snapshots present: `game_voxel` codec goldens (`golden_uniform`, `golden_paletted`, `golden_direct`),
  `game_protocol` (`edit_messages__golden_wire_format`, `move_input__golden_wire_format`,
  `world_to_client__golden_wire_format`), `game_net` (`golden_component_bytes`, `golden_registration_order`). —
  `crates/*/…/snapshots/*.snap`
- Registry tests: `rejects_invalid_registries` (asserts names with characters outside `[a-z0-9_]` fail),
  `caps_at_65536_blocks`, `name_and_id_round_trip` proptest. — `crates/game_voxel/src/registry.rs`
- Greedy tests: `merge_follows_the_look_not_the_id`, `glass_and_unknown_blocks`, `face_keys_round_trip`, proptests
  `random_boxes_draw_the_naive_surface` and `random_terrain_draws_the_naive_surface` over `unit_faces`. —
  `crates/game_voxel/src/mesher/greedy.rs`
- `mesh_known_empty` tests in `crates/game_voxel/src/mesher.rs`; benches `crates/game_voxel/benches/greedy.rs`,
  `mesher.rs`, `columns.rs`.
- `assign_block_ids` unit tests and proptest over changing content, pinning ids by name (`core:dirt` = 1…). —
  `crates/game_content/src/blocks/ids.rs`
- Content hash tests compare against a hand postcard encoding of `(name, flags, colour)`. — `crates/game_content/src/content_hash.rs`
- Appearance tests look up `core:oak_log` and `core:grass` by `id_of`. — `crates/game_content/src/appearance.rs`
- `test_support` lists every core block and appearance file by hand. — `crates/game_content/AGENTS.md`
- Worldgen golden hashes use their own registry ("adding a block to the [core pack] never moves them"). —
  `crates/game_content/src/test_support.rs`, `crates/game_worldgen/src/lib.rs`
- `game_sim` `test_app::test_registry` (ids `STONE` 1, `BEDROCK` 2, `FLOWER` 3, `UNKNOWN` 99) and the `try_edit`
  tests. — `crates/game_sim/src/test_app.rs`, `crates/game_sim/src/edit.rs`
- Client tests resolving `core:stone` by `id_of`, `placeable_blocks`. — `crates/game_client/src/net/world_sync.rs`,
  `crates/game_client/src/terrain/meshing.rs`, `crates/game_client/src/player/control.rs`
- Persistence `block_names` tests. — `crates/game_persistence/src/database/tests.rs`, `crates/game_persistence/src/writer/tests.rs`

### Inferences
- **Unchanged (must stay byte-identical; a diff would signal a mistake)**: all codec, protocol and `game_net`
  goldens; worldgen golden hashes (unless the test registry adopts states, which it should not).
- **Changed or extended**:
  - `game_voxel`: key validation separate from `is_valid_name`; new tests for expansion order, `with_property`
    round trips (proptest: for every state and property value, `property(with_property(id, p, v), p) == v` and other
    properties unchanged), non-contiguous id layouts; greedy test "two axes of a log do not merge, two equal states
    do"; `unit_faces` compares effective quarter turns; `face_keys_round_trip` with the new bits.
  - `game_content`: block entry parsing of `properties`/`behaviors` (unknown fields, > 64 states, invalid values,
    duplicate values), `assign_block_ids` with legacy keys and a property added between loads (ids kept), the existing
    proptest extended with property changes; `content_hash` test and constant updated with `CONTENT_HASH_VERSION`
    2; appearance tests for per-state faces; `test_support` file lists if `oak_log` gains `axis`.
  - `game_sim`: `test_registry` gains a stateful block; `try_edit` tests for a non-placeable state (e.g. `lit=true`)
    and for the shared `placement_state`.
  - `game_client`: hotbar lists types; prediction test placing an oriented block matches the server.
  - `game_persistence`: a key with `[`, `=`, `,` round-trips through `block_names`.
- **Benches**: `greedy`, `mesher`, `columns` before/after (game_voxel AGENTS: "Every meshing or storage
  optimization comes with a before/after bench"); a new registry-load bench at 10k/60k states to catch O(n²) id
  assignment.
- **No insta snapshot needs human acceptance in B1** if the design above holds; B3 (vertex layout) and B4 (sky light
  message) will change goldens and need review.

### Gaps
- The exact list of test functions in `game_persistence` and `game_client` touching `block_names`/`id_of` was found by
  grep, not read in full; minor additional updates are possible.
