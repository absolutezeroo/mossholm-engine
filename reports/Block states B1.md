# Block states become ids, resolved, never rewritten

B1 should keep ADR 0021's choice of **one `BlockId` per state** and make it safe across pack edits in one rule. **The world table records what was placed and is never rewritten.** At every open, the current content interprets each stored key: a missing property takes its default, an unknown property is dropped, a removed value goes to a declared alias or the default, and a renamed block goes through a block alias. Several rows may resolve to one state; the smallest id is the canonical one and the others are aliases. With this rule, B1 needs **no SQL migration, no chunk-format change and no change to any message that carries ids**. Existing worlds open with the same ids. Putting an old pack back restores the exact original states. Placement is the one place where B1 must change the wire. Today `Edit::Place` names a `BlockId`, so once states exist the client would be naming a state. The recommended fix sends inputs instead: the intent names the block's default state plus a quantized hit point, yaw and pitch, and a pure `game_sim` function computes the oriented state. The client runs it to predict and the server runs it to decide. This costs one `PROTOCOL_VERSION` bump and at most 7 bytes per placement (calculated, not measured). It removes the need for later bumps for slab halves, block items and replaceable targets. The paletted chunks barely notice states: any chunk with 17 to 256 distinct ids costs 8 bits per voxel whatever the state model. The real cost is the lifetime budget of 65,536 ids. B1 protects it by never storing derived states (connections, stair corners, waterlogging, random rotation) and by capping each block at 64 states. B3 shapes, B4 light and G4 plants then become extra per-state columns filled at load, with no rework of B1.

## Why one id per state costs almost nothing at 32³ paletted chunks

There are three models, and every engine that started with a small fixed side field later outgrew it. Minecraft Java packed a 12-bit id with 4 bits of "metadata", which Forge's docs call "confusing and limited" because "no one could know what they represent unless they had access to the source code" ([Forge docs](https://docs.minecraftforge.net/en/1.14.x/blocks/states/)). The 1.13 Flattening then removed numeric ids ([Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_1.13/Flattening)). Bedrock went from an "8-bit ID and 4-bit data" to block states after "we ran out of IDs in Update Aquatic" ([Tomcc gist](https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37)). Luanti's `MapNode` is `u16 param0; u8 param1; u8 param2`, and each block definition fixes what `param2` means. Colour and rotation then have to share 8 bits: `colorfacedir` allows only 8 colours, so a later `color4dir` mode had to be added ([Luanti nodes](https://api.luanti.org/nodes/), [mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)). Before map format 24, Luanti even borrowed param2's high nibble for id bits ([world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)).

Vintage Story's "variants as separate blocks" is the same storage model as Minecraft's state ids. "Each *state* will result in a new object", and the world stores "a big 3d dimensional array of integers (each integer is a block id)" ([Variants](https://wiki.vintagestory.at/Modding:Variants), [Block Cardinality](https://wiki.vintagestory.at/index.php/Modding:Block_Cardinality)). The difference is that nothing links the variants structurally: behaviours find their variant group by a naming convention (`horizontalorientation`, `rot`) ([OmniRotatable](https://wiki.vintagestory.at/index.php/Json_block_behaviors_OmniRotatable)). So the real choice for us is **model A with structure** (Minecraft: typed properties, `with_property`) against **model B, per-voxel side bits**. A variant of B keeps the side data in its own palette: Bedrock's second "water" storage, and Hytale's rotation palettes (community-reported, UNVERIFIED) ([hytale-formats-wiki](https://bjtmastermind.github.io/hytale-formats-wiki/wiki/Chunk_format)).

Our chunk format decides the costs. The ADR 0005 encoding formula gives, for one 32³ chunk: Uniform for one id (4 B); 4,104 B for 2 ids (1 bit); 8.2 KB for 3–4 ids (2 bits); 16.4 KB for 5–16 ids (4 bits); 32.8–33.3 KB for 17–256 ids (8 bits); 65,538 B in `Direct` above 256. The measured average for a generated surface chunk is 8,344 B raw and 430 B after zstd-1 (`docs/adr/0005-chunk-format.md`, figures quoted in the engine-model note). The table compares the models on that base. Every figure is **calculated** from the formula or the cited layouts, not measured on our codec.

| Cost at our 32³ `u16` paletted chunks | A: id per state (recommended) | B: id + dense `u8` side array (Luanti, Veloren) | B′: id + separately paletted side channel |
|---|---|---|---|
| Memory per loaded chunk | unchanged; a decorated house of ≈96 Minecraft-like states (or ≈72 with derived states excluded) is 8 bits either way, ≈32.96 vs ≈32.92 KB, a ~50 B palette difference (illustrative inventory) | +32,768 B always; +32 MB for 1,000 chunks against ADR 0005's ~16 MB voxel estimate | ~4 B extra when all default |
| Palette thresholds | the 16 → 17 jump (4 → 8 bits, 16.4 → 32.8 KB raw) is the risk: gratuitous worldgen states (leaf distance, decorative age, stored random rotation) can push forest chunks over it | none in the id palette | none |
| Mesher hot path | one `BlockId` → per-state record read, as today | id read + param2 decode + rotation table, and merge keys include the rotation | two lookups per voxel |
| Wire | unchanged messages and codec | about +20 B per chunk when all zero (it compresses like zeros), real cost when not | codec and protocol change |
| Persistence | chunk blob unchanged; one `block_names` row per state key, ~400 KB for 10,000 states, written once | codec and `chunk_edits` change | codec change |
| Global budget | the 65,536 ids are the limit | none | none |

Sources for the table: ADR 0005 formula and measurements; Luanti's 4 B per node ([world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)); Veloren's `size_of::<Block>() == 4` ([block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)). Minecraft's indirect width is any integer from 4 to 8 and Bedrock offers 1, 2, 3, 4, 5, 6, 8 and 16 bits, so neither has our 4 → 8 jump ([protocol chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)). The engine note therefore recommends **a "decorated house" and an oriented-forest fixture in the codec bench before freezing B1**. Compressed sizes of state-rich chunks are unmeasured anywhere.

**The budget is where the state model really costs.** Computed from the PrismarineJS `minecraft-data` dataset, which is community data cross-checked against the wiki's "15 bits" statement:

- Vanilla 1.21.11 has **29,671 states for 1,166 blocks** (45 % of `u16`), with a median of 4 states per block.
- Walls alone are 28 % of those states and stairs 16 %; the 30 blocks above 256 states are walls, fire, the note block and redstone wire.
- If neighbour-derived `north/south/east/west/up/down` and `shape` were not stored, the total falls to **13,622**, and to **9,989** with `waterlogged` also dropped. These are lower bounds, ± a few hundred.

([PrismarineJS minecraft-data](https://github.com/PrismarineJS/minecraft-data).) A reported 26.3 release reaches 35,723 states ([SteelMC #658](https://github.com/Steel-Foundation/SteelMC/issues/658), UNVERIFIED against Mojang). 42 mods of ATM10 reach 193,762 states (18 bits) ([horizon PR #674](https://github.com/ludovic111/horizon/pull/674), UNVERIFIED third party). Our rule is stricter than Minecraft's, because Minecraft renumbers every version and we never reuse an id. `u16` is therefore enough for a curated MMO **only** with derived states excluded and per-block caps. The ADR should name names-in-palette or a `u32` id as the escape hatch past half the budget, rather than assume it never comes. ADR 0021 already sets "reconsider if the id budget passes half its size".

## Typed properties expand to ids in one canonical order

Minecraft's ordering rule is the canonical order to copy:

- A block's state ids "are always consecutive", and their number is "the product of the number of values for each property" ([protocol chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)).
- Checked by arithmetic on 1.21.11 data, properties are sorted **alphabetically by name**, the last one varies fastest, and values keep their declared order.
- `redstone_wire`'s default sits at offset 1160, which matches alphabetical order; declaration order would give 1280.
- The default state need not be first: `oak_stairs` defaults at offset 11 of 80 (computed from [PrismarineJS](https://github.com/PrismarineJS/minecraft-data)).

Valence, a Rust Minecraft server, does property get and set by stride arithmetic:

- get: `(id − min) / stride % count`
- set: `id − ((id − min) / stride % count) · stride + v · stride`
- `stride` is the product of the value counts of the later properties.

([valence build/block.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_generated/build/block.rs).) Azalea keeps per-state physics in flat arrays indexed by state id, with a one-byte class table for the empty and full fast paths ([azalea shapes.py](https://raw.githubusercontent.com/azalea-rs/azalea/main/codegen/lib/code/shapes.py)).

Both generate their tables at build time from a closed data set. A moddable engine must build them at load. And because our world ids are append-only (ADR 0009), **a block's states are not contiguous once a pack update adds values**: stride arithmetic has to run on a dense **local state index**, not on the world id.

The recommended file format adds four optional fields to `content/<pack>/blocks/<stem>.ron`: `properties`, `default`, `behaviors`, and the pack-edit fields `value_aliases` and `aliases`. They are parsed under the existing `deny_unknown_fields`, and a block without them keeps its bare key and behaves exactly as today (`crates/game_content/src/blocks.rs`). Property kinds are `bool`, a bounded `int(min, max)` and `enum([...])`, Minecraft's three kinds and Bedrock's value arrays and ranges (cited in the earlier block notes). The syntax below is illustrative and has not been checked against the RON parser:

```ron
// content/core/blocks/furnace.ron
(
    color: (90, 90, 90),
    properties: {
        "facing": enum(["north", "east", "south", "west"]),  // declared order = value order
        "lit": bool,                                         // canonical order: false, true
    },
    default: { "facing": "north" },  // optional; each missing entry takes the property's first value
    behaviors: [
        orientable(mode: horizontal, from: player, property: "facing"),
    ],
)

// content/core/blocks/oak_log.ron
(
    color: (158, 117, 69),
    properties: { "axis": enum(["y", "x", "z"]) },  // first value = default, matching today's vertical logs
    behaviors: [ orientable(mode: axis, from: face, property: "axis") ],
)

// content/core/blocks/short_grass.ron (G4; flag fields as today)
(
    solid: false, opaque: false,
    properties: { "age": int(0, 3) },
    behaviors: [ replaceable(), requires_support(side: down, on: ["core:dirt", "core:grass"]) ],
)

// A later pack version that edits the furnace may add:
//   value_aliases: { "facing": { "north_east": "north" } },  // a removed value and where it goes
//   aliases: ["core:old_furnace"],                           // block names this block replaces
```

**Expansion** (id-assignment note, Q4):

1. `properties` deserialises into a `BTreeMap`, so it is sorted by name by construction.
2. Values follow canonical order: `false, true` for booleans, ascending for ints, declared order for enums. Minecraft lists `true` before `false`; ours is a deliberate choice, and it affects only state indexes and the hash, never existing ids.
3. With properties `p_0 < … < p_{k−1}` and value counts `c_i`, `stride_i = c_{i+1}·…·c_{k−1}`, and `index = Σ value_i · stride_i`. These are Valence's formulas applied to the state index.
4. The product of counts is computed with `checked_mul` and **refused above 64 before anything is allocated**, so a hostile pack with 20 properties of 64 values never expands.
5. The canonical key is `ns:path[p1=v1,p2=v2]` with **every property always written** and sorted by name. Keys are never elided: Java elides default properties only because its data fixers run on every version change ([Chunk format](https://minecraft.wiki/w/Chunk_format)).
6. A `StateKey` parser and formatter in `game_voxel` replaces `is_valid_name` inside `BlockRegistry::new`, which today rejects `[` (`crates/game_voxel/src/registry.rs`). Parsing a stored key is lenient in exactly one way: it accepts unknown or unsorted properties, so that resolution can drop them. Malformed syntax still refuses to open the world as a damaged database.

**Runtime tables** stay struct-of-arrays, built once and immutable. `BlockId` stays the stored state id: renaming it would touch every crate for no runtime gain, so it is documented as "block state id" (Rust note, Q4). The model adds:

- an in-memory `BlockType(u16)` in content order, never persisted (the counterpart of Valence's `BlockKind` and our `ItemTypeId`);
- per type: name, properties (interned `PropertyId` plus value names), strides, the default index, and the canonical world id of each state;
- per world id: `state_of: Vec<StateRef { block: u16, state: u16 }>`, 256 KiB at the 65,536 cap (calculated).

`with_property(id, p, v)` is then two array loads with no string comparison: decode the state index, change one digit, look up the type's id vector. `flags`, `colors` and every later per-state table stay indexed by world id, so the mesher and `game_sim` read exactly what they read today.

One engine rule goes into the `voxel-chunk-work` skill. **Never compare two `BlockId`s to ask "same block" or "same state"; compare `block_of` or `canonical`.** An alias and its canonical id are different numbers in chunks.

Today's loader is O(n²): `assign_block_ids` runs `table.iter().any(...)` per content entry plus a linear `id_of` (`crates/game_content/src/blocks/ids.rs`). That is about 4.3 × 10⁹ string comparisons at 65,536 rows (calculated), so B1 replaces it with `BTreeMap` indexes, which are deterministic and allowed in `game_sim`.

## The world table resolves keys at every open and is never rewritten

None of the reference engines persists a global runtime state id across content versions:

- Java and Bedrock store **name + properties** in each section palette and upgrade old states through fixers or upgrade schemas.
- Luanti stores a per-mapblock name → id map and gives an unknown name a fresh id while keeping the name ([mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp)).
- Vintage Story keeps a per-save code → id table whose ids are "never deleted". Its remaps are one-to-one only: "You may not remap two blocks or items to a single block" ([The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)).

ADR 0009's table belongs to the Vintage Story family: chunks hold ids and the table is the dictionary. A table cannot upgrade a chunk without rewriting it, so **every content edit has to become a change in how a row is interpreted.** Bedrock's upgrade schemas catalogue the edits a state system must survive: `renamedIds`, `addedProperties`, `renamedProperties`, `removedProperties`, `remappedPropertyValues`, `flattenedProperties`, and `remappedStates` with the highest priority ([BedrockBlockUpgradeSchema](https://raw.githubusercontent.com/pmmp/BedrockBlockUpgradeSchema/master/README.md)).

Three table designs were compared (id-assignment note, Q3). One row per full state key, resolved on open, needs no schema change, because `block_names.name` is `TEXT NOT NULL UNIQUE` with no character CHECK (`crates/game_persistence/migrations/20261210120000_world.up.sql`). It also burns ids only for genuinely new states. Contiguous per-block ranges would buy stride arithmetic on raw ids, but only `with_property` benefits and it is not a per-voxel path. In exchange, every property-set change would need a new range, a remap table and faster budget burn. Names in chunk palettes is the industry standard for unbounded mod churn, but ADR 0009 rejected it: it changes the chunk format, needs name resolution on every load, and leaves `chunk_edits.block` as an integer column. It stays the escape hatch.

**The resolution algorithm** (`assign_block_ids` v2, pure, O(n log n)) runs on every row in id order:

1. Resolve the name to a definition, else to a block alias, else to a **named placeholder** that keeps the key, as ADR 0009 already does.
2. For each current property, take the key's value, mapped through `value_aliases`; if the value is missing or removed, use the default. Properties the key has but the block no longer has are ignored.
3. The first row (smallest id) to reach a state is its canonical id. Later rows that reach the same state are aliases: they share the same tables and are never written by new edits.
4. Every state that no row reaches gets a new row appended, in content order and then by state index.

Here is each pack edit, worked on `oak_log`, which W5 trees will probably orient first (id-assignment note, Q5):

| Pack edit | Stored rows | What existing voxels become | New rows |
|---|---|---|---|
| B1 itself: `oak_log` gains `axis` (default `y`) | bare `core:oak_log` | the bare row is canonical for `[axis=y]`; logs read as vertical | `[axis=x]`, `[axis=z]` |
| A value is appended or inserted | `[axis=x/y/z]` | unchanged: keys hold value text, not indexes | only the new value |
| A value is removed, without an alias | `[axis=z]` | alias of the default `[axis=y]` | none |
| A value is removed, with `value_aliases: {"axis": {"z": "x"}}` | `[axis=z]` | alias of `[axis=x]` | none |
| The property is removed | three rows | the first row is canonical, the others are aliases | none |
| The property is added back | rows never rewritten | each row resolves to its original state exactly | none |
| The block is renamed, with `aliases` | old-name rows | resolve through the alias and stay canonical | only states with no old row |
| The block is renamed or removed, without an alias | old-name rows | named placeholders: magenta, unbreakable, key kept | (renamed) all states of the new name |

### Reconciling ADR 0021's "rename in place" with "resolve in place"

ADR 0021 says an added property "renames the existing ids in place (old key = new key with the default value)", and that removing a property "needs an ADR 0009 amendment first" (`docs/adr/0021-block-definition-model.md`). Read literally, that means updating the row's text. The rest of the repository forbids exactly that:

- The schema comment says "a row is never updated nor deleted".
- The writer appends only, through `INSERT … WHERE ?1 = (SELECT COALESCE(MAX(id) + 1, 0) …)` with `rows_affected() == 1` (`crates/game_persistence/src/database.rs`).
- INV-16 says ids in the table "are never changed or reused" (`docs/INVARIANTS.md`).

The Rust note flagged this conflict. Both notes reach the same answer: **resolve the bare key to the default state in memory and write nothing**. The id stays the same and the row text stays the same. ADR 0021's intent is preserved, and the update it would have needed never happens. Rolling a pack back is exact only because no row was ever rewritten.

**Recommendation:** the B1 ADR replaces "renames in place" with "resolves in place, never rewrites". It settles removal with aliases, which is the ADR 0009 amendment ADR 0021 asked for: several rows may resolve to one state, block aliases arrive now rather than "later", and value aliases are new.

### Reconciling the rule on defaults

The notes disagree only on which guard protects old keys:

- **Rust note:** a property's default must never change, "otherwise every old id silently changes meaning".
- **Id-assignment note:** stored keys always list every property, so a changed default touches only "new placements and keys lacking the property".

These rules are not alternatives. Complete keys pin every row written after a property exists. Only rows written before the property existed (bare `core:oak_log`) depend on the default at resolution time. A frozen-default rule cannot be enforced by a stateless validator, because the world table does not record which default was used.

**Recommendation:**

1. Adopt complete keys as the hard rule. It is mechanical: the formatter writes every property.
2. Document "a published default is frozen" as a content-authoring rule.
3. Make violations visible rather than silent. The start-up report lists aliases and default-fill resolutions grouped by reason, a design the id note proposes. The content hash changes whenever a resolution changes, and the server logs `ContentChange::Changed` (`crates/game_server/src/world/database.rs`).
4. Defer a world-pinned "fill value" until a real case appears. It would record, per added property, the value used for keys lacking it in the existing key/value `world_meta` table, so it needs no migration. This last option is an inference, the analogue of Bedrock's `addedProperties` rule carrying its own value.

The notes leave one policy open: whether a value fallback without a declared `value_aliases` should be an error or a warning. Recommendation: a warning, because a world must still open after a mod update, and the start-up report makes the warning visible.

Aliases have two costs. Each alias keeps its id forever, and the identity pitfall above applies. Because new edits always write canonical ids, aliases shrink as chunks are edited. A lazy canonicalisation pass, in the style of Luanti's run-once LBMs ([Definition tables](https://api.luanti.org/definition-tables/)), stays optional and out of B1.

**Persistence impact: none in schema.** `block_names` holds keys as is; `chunk`, the `chunk_edits` journal and `CHUNK_FORMAT_VERSION` are unchanged because they carry world ids (`crates/game_voxel/src/chunk/codec.rs`). Existing worlds' bare rows resolve to default states, which satisfies ADR 0021's confirmation test "adding a property keeps old worlds loading with the same ids". No migration is written. Renaming the table or column to "state key" would cost a destructive two-step migration (INV-12) for nothing, so the Rust type `BlockNameRow` gets a doc comment instead. `world_meta.content_hash` changes once, on the first B1 open.

## Placement sends inputs, and the shared simulation picks the state

Every reference engine keeps behaviour logic in engine code and lets data select it:

- Vintage Story `HorizontalOrientable`, `Pillar`, `OmniRotatable`, `CanAttach` ([Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors), marked stale).
- Bedrock traits own reserved states set at placement (`placement_direction`, `placement_position`, `connection`, `multi_block`), and permutations then map state values to components such as a 90° `minecraft:transformation` ([Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits)).
- Minecraft Java decides the placed state in `getStateForPlacement` ([NeoForge](https://docs.neoforged.net/docs/blocks/states)).
- Luanti uses node fields and callbacks, and its client predicts placement from item data (`node_placement_prediction`) before "the server later sends the actual result" ([Definition tables](https://api.luanti.org/definition-tables/)).

ADR 0013 already fixes our boundary: "Mod code stays out of client prediction: a mod influences prediction only through declarative data". So **anything predicted must be Rust reading data**, and Wasm hooks may only veto or react on the server.

**The B1 behaviour set** (behaviours note, Q2) is a closed RON enum with five members:

- `orientable(mode: horizontal | axis | facing | horizontal_up_down, from: player | face, property, offset)`
- `half(property)`
- `replaceable()`
- `requires_support(side, on)`
- `connects(group, to, sides, full_faces)`

They run in a **fixed engine-defined phase order** (target cell, then state selection, then legality), never in file order. Two behaviours writing the same property is a load error. Scalar physics such as `climbable` and `friction` are fields, not behaviours. `slab` stacking, `multi_cell` (doors, two-tall plants), `falls` and `contains_fluid` come later, each with its first block. Server-only `script(..)` hooks (`allow-place` veto, `on-placed`, `on-broken`, `on-neighbour-changed`) may not re-choose a predicted state. The client could not reproduce it and would mispredict every placement; a vetoed prediction is rolled back by the existing `EditAck`/`BlockChanged` path.

### Reconciling the placement intent

The notes propose three answers to "which state does a placement write". The deciding facts come from the code:

- `Edit::Place { against, face, block: BlockId }` is both the wire intent and the input of the shared `try_edit` (`crates/game_protocol/src/edit.rs`).
- `try_edit` accepts any registered `PLACEABLE` id (`crates/game_sim/src/edit.rs`).
- `MoveInput` carries `yaw: u16` but no pitch (`crates/game_protocol/src/input.rs`).
- Edits travel on the reliable intent channel and inputs on the input channel, so the server's yaw at the tick it applies an edit is not guaranteed to be the client's.
- `RayHit` has no hit point (`crates/game_voxel/src/spatial/raycast.rs`).

| | (a) Client picks the state; `PLACEABLE` only on states whose non-placement properties are default (Rust note) | (b) Intent names the default state; server uses its own tick yaw; bump with "bytes unchanged" (id note) | (c) Intent names the default state plus `hit`, `yaw`, `pitch`; shared pure `placement_state` (behaviours note) |
|---|---|---|---|
| INV-01 (intents, not states) | the message carries the resulting oriented state, which contradicts INV-01's "intents do not contain resulting state" check | complies | complies: the message carries aim inputs, the state is computed |
| Cheating surface | orientation is a free player choice, so harmless; lit, open or grown states are blocked by the per-state flag | none | none: any yaw, pitch or hit is something a real player can produce by aiming; the server still checks legality, reach, support and cooldown |
| Prediction | exact (the client sends what it predicted) | **mispredicts**: input and intent channels are not ordered together, so a stair can visibly turn after the round trip | exact: both sides run one function on the same integers |
| Protocol cost now | none | bump, 0 bytes | bump, at most +7 bytes per `Place` (calculated: `u8` hit, `u16` and `i16` varints); `ClientIntent` grows from at most 26 to about 33 bytes, far under the 1,200 B rule |
| Future cost | a bump anyway for `half` from the hit point (stairs, slabs: [Minecraft Wiki, Stairs](https://minecraft.wiki/w/Stairs), [Bedrock `vertical_half`](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/placement_position)), for placing *into* a replaceable cell (grass report, decision 3), and for block items, whose generated item `places` a block type, not a state (ADR 0023) | a second bump for `hit` | none of those: block items later replace `block` with a slot and keep `hit`, `yaw`, `pitch` |

Minecraft's own placement packet also carries the clicked face and a cursor position (0–1 floats per axis), but no rotation, because its movement and `use_item_on` share one ordered TCP stream ([Java protocol packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)). We lack that ordering, which rules out (b).

**Recommendation: (c), using (a)'s mechanism to enforce it.** At load, `game_content` sets `PLACEABLE` only on the **default state** of a placeable block type. The existing check `registry.is(block, PLACEABLE)` then rejects any other state id with the existing `NotPlaceable` error, so the server needs no new state-id check. The validated intent becomes:

```rust
// game_protocol, the existing Place variant redefined in the B1 bump
Place { against: BlockPos, face: Face, block: BlockId /* a default state */, hit: u8 /* (u<<4)|v on the 1/16 grid */,
        yaw: u16 /* MoveInput unit */, pitch: i16 /* |pitch| <= 16384, else rejected */ }
// game_sim, shared and pure
pub fn placement_state(reg: &BlockRegistry, world: &VoxelWorld, ctx: &PlaceContext)
    -> Result<(BlockPos, BlockId), EditError>;
```

The client takes the hit point from the ray (`origin + dir × distance`, `f32`) and floors it to 0..=15. That `f32` step happens only on the client; the shared function sees integers only, so INV-05 holds.

The integer rules (behaviours note, Q3):

- **Horizontal direction:** `dir4 = ((yaw as u32 + 0x2000) >> 14) & 3`, under the `MoveInput` convention (0 = −Z, counter-clockwise from above). A table test pins every 45° boundary.
- **Six-way facing:** uses `pitch` beyond ±45°.
- **`half`:** `top` iff `hit_v >= 8` on a side face; `top` when the clicked face is a bottom face.
- **`axis`:** from the clicked face's axis.
- **Facing convention:** `facing` is where the block's front points. `from: player` makes the front face the player, and `offset: 180` gives Minecraft's stair orientation.

The server adds a `pitch` range check and rejection tests (INV-02). Whether to also check yaw plausibility against the movement history was not researched; no source shows a server doing it for placement. One side benefit (inference): the server currently does not check line of sight because "the client does not send a look direction" (`crates/game_server/src/edit.rs`); after the change it receives one.

### Orientation, combined states and connected blocks

**Rotation families** for B1 are horizontal 4, axis 3, facing 6 and horizontal-up-down 8. These are Vintage Story's groups and Luanti's `4dir` and `wallmounted` ([Block Orientation](https://wiki.vintagestory.at/index.php/Modding:Block_Orientation), [Luanti nodes](https://api.luanti.org/nodes/)). Luanti's 24-way `facedir` stays out until a block needs it, because 24 ids is a third of the 64-state cap. Rotations are 90° steps of one canonical model and box list, **precomputed per state at load**, so no hot path rotates anything. Luanti rotates boxes in `transformNodeBox` ([mapnode.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.cpp)), and Minecraft uses `VoxelShapes.transform`.

The Rust note found one real mesher gap. Greedy merging keys on `FaceKey` (layer, flags, tint, AO), never on the id (`crates/game_voxel/src/mesher/greedy.rs`). An `axis=x` log and an `axis=z` log would therefore show the same layer and merge with wrong UVs. A 2-bit "fixed quarter turn" in the free bits 2–3 of `FaceFlags` fixes it without changing the 24-byte vertex layout (`crates/game_client/src/terrain/chunks.rs`).

**Waterlogging gets no property.** Java doubles each waterloggable block's states, and `waterlogged=true` alone is 10,488 vanilla states (computed). Bedrock moved water to a second storage layer ([Tomcc gist](https://gist.github.com/Tomcc/a96af509e275b1af483b25c543cfbf37), [Waterlogging](https://minecraft.wiki/w/Waterlogging)), and Vintage Story 1.17 moved fluids to a "fluids" layer ([VS 1.17](https://info.vintagestory.at/v1dot17), [BlockLayersAccess](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.BlockLayersAccess.html)). Both converged on the separate layer after outgrowing simpler models. B1 adds no `waterlogged` property, reserves the behaviour name `contains_fluid` (Bedrock's `liquid_detection` vocabulary, [Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_liquid_detection)), and leaves the layer to the fluids ADR. ADR 0017 had set that option aside only because it changes the chunk format.

**Connections are derived at use, never stored.** Minecraft stores fence booleans and stair `shape` and repairs them with depth-first neighbour updates ([Block update](https://minecraft.wiki/w/Block_update)). Luanti computes a 6-bit neighbour mask for drawing, selection **and collision** every time, with no cache (`getNeighbors` in [mapnode.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.cpp), [collision.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/collision.cpp)). For us, every stored change is a `BlockChanged`, a revision bump and a journal row. Placing one fence among four would write up to 5 rows across chunk borders and need a neighbour-update system we do not have. Computing a mask costs 4–6 neighbour reads, only for blocks with a `CONNECTS` flag. An unloaded neighbour counts as "not connected" identically on both sides. Stair corners are derived the same way. Only values that are not functions of the current neighbours, such as redstone-like power, would ever be stored states, and those are server-simulated.

**State against block entity.** State is finite, visible or predicted data: orientation, half, open, lit, crop age. Block entities hold unbounded or server-only data, following NeoForge's rule "more than 8-9 bits … use a block entity" ([NeoForge](https://docs.neoforged.net/docs/blocks/states)). Random visual variety is a hash of the position, never an id.

## B3, B4 and G4 become per-state columns read where a flag is read today

All three steps plug into B1 as new flat, per-world-id `Vec`s filled at load from data and the state's rotation, as ADR 0021's "per-consumer flat tables" requires (Rust note, Q5). None of them changes `BlockId`, the chunk format, or any protocol message other than B4's sky light.

**B3 (shapes on the 1/16 grid)** adds three per-state columns:

- `shape_class: u8` (empty, full or boxes), following Azalea's class byte;
- a deduplicated `shape: u16` index;
- a 6-bit `full_faces` mask.

`move_aabb` then replaces `registry.is(block, SOLID)` with a three-way match, and full cubes keep today's cost. The mesher builds per-direction "hides" columns from `full_faces`. `connects` blocks precompute 16 or 64 unioned shapes per block, so collision does `table[mask]`. The B1 commitments B3 needs are load-time rotation, the derived-mask predicate and the behaviour vocabulary.

**B4 (light)** adds a `light: u8` per state (emission and opacity nibbles) and a `SKY_PASSES` flag. A lit furnace glows because `lit=true` is its own state with its own emission, with no special code. Veloren keeps glow and a sunlight filter per block as well ([block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)). B4 needs nothing from B1 beyond per-state `Vec`s.

**G4 (plants)** adds three things:

- `replaceable` compiles to a `REPLACEABLE` flag, and `try_edit`'s "target must be air" becomes "air or replaceable";
- `requires_support` compiles to a per-state support-rule index, checked on place and, through a bounded non-recursive rule, on break of the block below; its rules reference `BlockType`s, so "any state of `core:dirt`" costs nothing;
- `age` is an ordinary property, stepped by a server-only random tick through `with_property`; the step is persisted as a normal edit.

Because only default states are `PLACEABLE`, "players place seedlings, never grown plants" holds automatically.

**One flag-bit conflict must be settled in the ADR.** The code's `BlockFlags` uses bits 0–4 and the notes call bits 5–7 free (`crates/game_voxel/src/registry.rs`). But ADR 0009's supplement reserves **bit 5 for `LIQUID`** (ADR 0017), and the grass report proposes bit 5 for `REPLACEABLE`. Recommendation: honour the reservation, put `REPLACEABLE` on bit 6 and `CONNECTS` on bit 7, and widen the flags to `u16` when another bit is needed. Each flag-layout change is a `CONTENT_HASH_VERSION` bump.

The shared hot core for all of this is about 8–10 B per state: about 100 KB at 10k states and 600 KB at 60k (calculated, unmeasured; a `divan` bench with a 60k-entry registry would settle it).

## What B1 changes on disk, on the wire and in the hash

| Surface | B1 impact |
|---|---|
| SQL schema | **No migration.** Tests: a key with `[`, `=` and `,` round-trips through `RecordBlockNames`/`BlockNames`, and the append-only check still refuses a gap. |
| Chunk codec, journal | **Unchanged.** `CHUNK_FORMAT_VERSION` 1; codec goldens must stay byte-identical, and any diff means a mistake. |
| `PROTOCOL_VERSION` | **+1, once**, for the redefined `Edit::Place`. It is 8 today (`crates/game_protocol/src/lib.rs`); N8 comes first in roadmap order and bumps it too, so B1's bump is "current + 1". The same bump carries placing into a clicked replaceable cell (grass report, decision 3), so G4 needs no second bump. |
| Changelog, goldens | A `PROTOCOL_CHANGELOG.md` entry; `edit_messages__golden_wire_format.snap` changes and **must be reviewed by a human** (INV-15). The `move_input`, `world_to_client` and `game_net` goldens stay unchanged. |
| Other messages | `BlockChanged`, `EditResult::Rejected.actual` and chunk payloads are unchanged; they may carry alias ids, which the client's tables resolve. |
| Content hash | `CONTENT_HASH_VERSION` 1 → **2** (`crates/game_content/src/content_hash.rs`). It hashes, per block type: canonical name, properties with values in canonical order, default index, predicted behaviours with their parameters, and client fields. Then, per world id in id order: `(block, state)` or a placeholder key, plus flags and colour. Reordering properties in a file does not change the hash; reordering enum values does, but moves no world id. |
| N8 snapshot | Add to N8's first version: `blocks: Vec<BlockTypeSnapshot { name, properties, default_state, … }>` and `ids: Vec<IdEntry>`, where `IdEntry = State { block, state } \| Placeholder { key }`. The client derives canonical ids (smallest per state) the same way the server does and recomputes the hash. The Rust note's alternative, a per-type id list in state order, cannot express aliases, so the per-id entry is required. Decoder caps (INV-02/19): ids ≤ 65,536, properties ≤ 16, product ≤ 64 recomputed with `checked_mul`, `state < product`, bounded name lengths, and every state reached at least once. |

The size estimates are calculations, not measurements:

- Snapshot: about 56 KB before zstd for 1,000 types and 4,000 ids, against about 170 KB as one key string per id.
- At 60k states: about 120 KB structured, against 2.4 MB of strings.

Both are far below ADR 0012's "few MiB" trigger ([ADR 0012](docs/adr/0012-content-synchronisation.md)).

If B1 lands before N8, nothing on the wire changes for B1's tables. Dedicated-server clients keep the existing warning that they read their own `core` pack until N8 (`crates/game_server/src/main.rs`).

## Decisions for the B1 ADR (amends ADR 0009 and ADR 0021)

The next free ADR number is 0028 (inferred from `docs/adr/`). The ADR amends ADR 0021 (Accepted) and ADR 0009 (Proposed), adds the snapshot fields to ADR 0012, and touches the wording of INV-16 ("never changed" stays; add "several rows may resolve to one state").

| # | Decision | Options | Recommendation |
|---|---|---|---|
| 1 | State storage | A one id per state; B id + dense side bits; B′ id + paletted side channel; Vintage Story-style unlinked variants | **A with typed properties** (confirms ADR 0021): no chunk, mesher or protocol change, same chunk width for built-up chunks; the budget is guarded by decisions 7 and 15 |
| 2 | Property kinds and caps | free-form strings; typed `bool` / `int` / `enum` | **Typed.** Names and values `[a-z0-9_]+`; ≤ 64 states per block, refused before allocation; ≤ 16 properties; above 16 values per property, a warning that suggests a block entity. The caps are proposals, not sourced; vanilla Minecraft has 1,071 of 1,166 blocks at ≤ 64 states (computed) |
| 3 | Canonical key and order | declaration order; Minecraft order | **Minecraft order**: properties sorted by name, values in canonical order, last property fastest. Every property is always written in a key; an explicit `default` map, else first values |
| 4 | World table form | (1) row per key, resolve on open; (2) contiguous ranges; (3) names in chunk palettes | **(1).** (3) is the named escape hatch past half the budget |
| 5 | Rows after a property is added | rename the row in place (ADR 0021 text); resolve in place, missing = default | **Resolve in place, never rewrite** (INV-16, append-only writer). Complete keys are a hard rule; a published default is frozen by authoring rule, and changes are surfaced through alias and default-fill reports and the content hash; a world-pinned fill value in `world_meta` is deferred |
| 6 | Removals and renames | placeholders only; one-to-one remap (Vintage Story); aliases | **Aliases**: block `aliases` and `value_aliases`, several rows per state, canonical = smallest id. A value fallback without an alias is a warning. Bedrock-style explicit state remaps come later |
| 7 | Never-stored properties | store all (Minecraft); derive | **Derive**: connections, stair corner shape, fire faces, leaf-distance bookkeeping, random visual rotation; listed in the ADR |
| 8 | Waterlogging | `waterlogged` property; separate fluid layer later | **No property**; reserve `contains_fluid`; the fluids ADR decides the layer |
| 9 | Behaviour composition | per-block code; scripts; closed enum + scripts | **Closed enum** (`orientable`, `half`, `replaceable`, `requires_support`, `connects`) in a fixed phase order, one writer per property; `script(..)` server-only, veto or react, never choosing a predicted state |
| 10 | Placement intent | (a) client-chosen state; (b) default state + server yaw; (c) default state + `hit`/`yaw`/`pitch` | **(c)**, with `PLACEABLE` only on default states; one protocol bump that also carries "place into a replaceable cell" |
| 11 | Orientation | runtime rotation; precomputed per state | **Precomputed at load**; families 4/3/6/8; `facing` = front direction, with `offset`; `FaceFlags` fixed quarter-turn bits |
| 12 | Connected blocks | stored + neighbour updates; derived at use; hybrid | **Derived at use** (Luanti); vocabulary and predicate in B1, masks and shapes in B3 |
| 13 | Runtime API | rename to `BlockStateId`; keep `BlockId` | **Keep `BlockId`** as the state id; add in-memory `BlockType` and `PropertyId`; struct-of-arrays tables; `BTreeMap` indexes; compare `block_of`/`canonical`, never raw ids |
| 14 | Hash and snapshot | per-row key strings; types + per-id entries | **`CONTENT_HASH_VERSION` 2**; N8 carries `properties` and `IdEntry` from its first version |
| 15 | Budget guard rails | none; caps + reports | per-block cap; start-up log "ids used N / 65536"; warning past 32,768; content report sorted by state count |
| 16 | Flag bits | `REPLACEABLE` on bit 5; respect ADR 0017 | **Bit 5 stays `LIQUID`**; `REPLACEABLE` bit 6, `CONNECTS` bit 7; `u16` flags when needed |

## Ten focused branches, one protocol bump

The Rust note estimates B1 at **1,200–1,800 lines including tests**, most of it in `game_content` and `game_voxel`. That is an estimate from comparable files, not a prototype, and so is the split below. Branches 1–6 change no wire byte. Branch 7 holds the only protocol bump.

| Branch | Content | Est. lines | Tests |
|---|---|---|---|
| B1-0 ADR | ADR 0028, amendments to 0009, 0012 and 0021, INV-16 wording; glossary (*block state*, *state key*, *state index*, *canonical id*, *alias id*, *behaviour*); `voxel-chunk-work` and `add-gameplay-system` skill notes | docs | — |
| B1-1 `game_voxel` keys | `StateKey` parse/format; `BlockRegistry::new` validates keys; `BTreeMap` name index replacing the linear `id_of` | ~250–350 | round-trip proptest; adversarial keys (unsorted, duplicate, empty, `[[`, oversize); existing `rejects_invalid_registries`, `caps_at_65536_blocks` |
| B1-2 `game_voxel` state tables | `BlockType`, `PropertyId`, `state_of`, per-type state ids, `with_property`, `default_state`, `canonical`; `registry.rs` + `registry/state.rs` | ~350 | proptest: `property(with_property(id,p,v),p)==v` with other properties unchanged; non-contiguous id layouts; alias → canonical |
| B1-3 `game_content` properties | `properties`/`default` parsing, validation (all errors collected, with file), expansion | ~350 | product > 64 refused without allocating; invalid or duplicate values; unknown fields; deterministic expansion order; Minecraft-order fixtures (`redstone_wire`-style offset) |
| B1-4 `game_content` resolution | `assign_block_ids` v2: aliases, `value_aliases`, placeholders per row, append order, O(n log n) | ~400 | extended proptest over successive random edits: ids dense, never reused, air 0; every row resolves to a state, an alias or a placeholder; one canonical id per state; **edit then revert = original resolution exactly**; `Full` at 65,536; a bare `core:oak_log` keeps its id after gaining `axis` |
| B1-5 hash, report, persistence | `CONTENT_HASH_VERSION` 2; server start-up report (ids used, aliases by reason); key round-trip in `game_persistence`; registry-load bench at 10k/60k | ~250 | hash equivalence test against the postcard encoding; reopened world keeps ids (`game_server` world database tests); persistence append and gap tests |
| B1-6 behaviours + `placement_state` | closed `behaviors` enum, validation (one writer per property, value sets), compiled per-state flags (`PLACEABLE` on default states only, `REPLACEABLE`); pure `placement_state` in `game_sim`; `test_registry` gains a stateful block | ~400 (split at the crate boundary if over) | tables for every 45° yaw boundary, every face, `hit_v` 7/8, pitch ±45°; exhaustive sweep: every output is a legal state of the block; INV-05 lint passes |
| B1-7 protocol + server | `Place { …, hit, yaw, pitch }`; `try_edit` uses `placement_state` and the replaceable target; `PROTOCOL_VERSION` + 1, changelog, golden (**human review**); server pitch check | ~300–350 | proptest round trip, max encoded size, golden; rejection tests: non-default state id, `|pitch| > 16384`, `pos` replaceable vs occupied; `server-authority-review`, `reviewer` subagent |
| B1-8 client | hit point from the ray, quantized; hotbar lists block types (default states); `edit_from_mouse` sends `hit`/`yaw`/`pitch`; prediction runs `placement_state` | ~200 | prediction matches the server for an oriented block (headless client + server); hotbar shows no orientation duplicates |
| B1-9 oriented logs | `core:oak_log` gains `axis`; appearance rotation per state; `FaceFlags` fixed quarter turn; shader `(fixed + random) & 3` | ~250 | greedy: two axes of a log do not merge, equal states do; `unit_faces` compares effective turns; `face_keys_round_trip`; greedy/mesher/columns benches before and after; codec bench "decorated house" and "oriented forest" fixtures |
| B1-10 support + connects vocabulary | `requires_support` on place and the bounded dependent break; `connects` validation, group bitsets and a pure mask function (consumers land in B3) | ~300 | support refused/accepted per rule; breaking the support removes only the dependent cell; mask table tests, unloaded neighbour = not connected |

After the steps, the docs follow the definition of done: `ARCHITECTURE.md` gets the registry layer, `ROADMAP.md` gets the B1 row, and the `persistence-change` skill gets the "state keys in `block_names`" note.

## Conclusion

The hard part of B1 turns out to be keeping id meaning stable without ever writing to the table, not the state model itself. Treating the append-only table as a *record* and the content as an *interpretation* turns every pack edit Bedrock's upgrade schemas list into a row-resolution case, and makes rollback exact. It also dissolves ADR 0021's open question about removing properties. The one thing it cannot do is change what a key that lacks a property meant, which is why complete keys and a frozen-default authoring rule matter more than any migration.

On the wire, the cheap option (no bump) is the expensive one. A client-chosen state id breaks INV-01's message-shape rule, and it would force further bumps for slab halves, replaceable targets and block items. Sending aim inputs to one shared integer function pays a single bump of a few bytes, keeps prediction exact over two unordered channels, and gives the server a look direction it lacks today. The remaining risks are measurable rather than conceptual: unmeasured compressed sizes of state-rich chunks, the 4 → 8 bit jump in decorated or forested chunks, and alias growth. The codec and registry-load benches in B1-5 and B1-9 should measure them before the ADR leaves "Proposed".
