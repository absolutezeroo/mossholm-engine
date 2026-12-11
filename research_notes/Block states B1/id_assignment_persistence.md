# Block states (B1): property declaration, deterministic expansion to ids, stability across pack edits, persistence and protocol consequences

Research date: 2026-12-11. Scope: roadmap step B1 ("Block states as ids, behaviour composition (ADR)"), the id/persistence/protocol half only. Builds on, and does not redo: `reports/Block system.md`, `research_notes/Block system/block_data_model.md`, `reports/Modular content and voxel mods.md`, ADR 0009 (per-world append-only name -> id table), ADR 0012 (registry snapshot), **ADR 0021 (Accepted: one `BlockId` per state, the world table persists the full key `core:furnace[facing=north,lit=false]`, properties sorted by name, at most 64 states per block, "added property renames ids in place", "removed property needs an ADR 0009 amendment")**. Repository facts were read in the code (paths given); nothing was compiled or run. External facts come from primary sources fetched today; anything not verified is marked UNVERIFIED.

The central proposal of these notes, refining ADR 0021's "rename in place": **the world table records what was placed, never rewritten; the registry is a per-open interpretation of every stored key by the current content** (missing property -> default, unknown property -> dropped, removed value -> declared value alias or default, renamed block -> alias, missing block -> named placeholder). Several rows may resolve to one state: the smallest id is canonical, the others are aliases with identical tables. This handles every pack edit without a SQL migration, without touching chunks, without burning ids for states that already have a row, and it is reversible (putting the old pack back restores the exact original states).

## Q1. Current code map: definitions, id assignment, content hash, `block_names`, client id table, chunk format

### Takeaway
Block definitions are one RON file per block (`content/<pack>/blocks/<stem>.ron`, id `<pack>:<stem>`), parsed into `BlockEntry` (four bools + map colour, no properties); `assign_block_ids` resolves the world's `block_names` rows against a content registry by exact name; the content hash is BLAKE3 over `(name, flags, colour)` per id in world id order. The `block_names.name` column has no character CHECK, so it can already store state keys: **B1 needs no SQL migration**. Two code points block state keys today: `BlockRegistry::new` rejects any name failing `is_valid_name` (`[` is illegal), and id assignment is O(n^2). No registry or content hash travels on the wire yet (protocol v8; N8 not done): network clients read their own `core` pack.

### Cited Findings
- **Pack files and parsing.** `content/core/pack.ron` (`id`, `version`, `api_version`, `depends`); `content/core/blocks/*.ron`, 13 files today (`air`, `bedrock`, `coal_ore`, `cobblestone`, `copper_ore`, `dirt`, `gold_ore`, `grass`, `gravel`, `iron_ore`, `oak_log`, `sand`, `stone`), e.g. `oak_log.ron` = `(color: (158, 117, 69))`. — [content/core/blocks](content/core/blocks), [content/core/pack.ron](content/core/pack.ron)
- `BlockEntry { #[serde(skip)] name, solid, opaque, breakable, placeable (all default true), color: [u8; 3] }` with `#[serde(deny_unknown_fields)]`; the name is derived from the path (`<pack id>:<file stem>`), a `name` field is an error. `parse_block_files` -> `validate` (namespace = pack id, `is_valid_name`, duplicates, all errors collected) -> `build_core_registry_after` (air first, then **sorted by name**) -> `BlockRegistry::new`. Entry point `load_core_pack(pack_dir, manifest, block_files)` (I/O-free; the binary lists files). Only the `core` pack is loadable today (`ContentError::NotCore`). — [crates/game_content/src/blocks.rs](crates/game_content/src/blocks.rs); server wrapper `game_server::load_core_pack` in [crates/game_server/src/startup.rs](crates/game_server/src/startup.rs)
- **Runtime registry.** `game_voxel::BlockRegistry { names: Vec<String>, flags: Vec<BlockFlags>, colors: Vec<[u8; 3]> }`, `BlockFlags(u8)` (`SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`; `UNKNOWN_BLOCK` = solid + opaque + unknown). `new(defs)` assigns `BlockId(i)` to `defs[i]`, requires `core:air` first, at most 65,536 defs, and **rejects any def whose name fails `is_valid_name`** (`namespace:path`, `[a-z0-9_]`). `id_of(name)` is a linear scan (comment: "names are looked up at load time only"). `BlockNameRow { id: BlockId, name: String }` is defined here. — [crates/game_voxel/src/registry.rs](crates/game_voxel/src/registry.rs)
- **Id assignment.** `game_content::assign_block_ids(content: &BlockRegistry, table: &[BlockNameRow]) -> Result<WorldBlocks, BlockTableError>`; `WorldBlocks { registry, new_rows, placeholders }`. Checks: rows dense from 0 (`Gap`), id 0 = `core:air` (`FirstNotAir`), `Full` past 65,536. Known name keeps its id (`content.id_of(&row.name)`), unknown name -> placeholder (`UNKNOWN_BLOCK`, `UNKNOWN_BLOCK_COLOR` magenta, same name), new names appended in content order; "a rename is a removal plus an addition". New names are found with `table.iter().any(|row| row.name == name)` inside a loop over content: O(rows x content), plus the linear `id_of`. A proptest `ids_are_stable_across_content_changes` covers stability. — [crates/game_content/src/blocks/ids.rs](crates/game_content/src/blocks/ids.rs)
- **Content hash.** `CONTENT_HASH_VERSION: u8 = 1`; `content_hash(registry)` = BLAKE3 of the version byte then the postcard encoding of `Vec<(String, u8, [u8; 3])>` (name, flags byte, colour) in **id order** (hand-written, tested against postcard). Appearances never enter it; the doc says ADR 0019 tint fields join "with the registry snapshot (step N8), as a new CONTENT_HASH_VERSION". — [crates/game_content/src/content_hash.rs](crates/game_content/src/content_hash.rs)
- **`block_names` schema** (migration `20261210120000_world.up.sql`, committed, never to be edited): `CREATE TABLE block_names (id INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 65535), name TEXT NOT NULL UNIQUE, CHECK (id <> 0 OR name = 'core:air')) STRICT;` with the comment "Append only: a row is never updated nor deleted, an id never reused". No CHECK on the name's characters. Also `world_meta(key TEXT PRIMARY KEY, value TEXT) STRICT`. The `.down.sql` drops both. — [crates/game_persistence/migrations/20261210120000_world.up.sql](crates/game_persistence/migrations/20261210120000_world.up.sql)
- **Loading and extending the table.** `Request::BlockNames` -> `SELECT id, name FROM block_names ORDER BY id` (an id outside u16 is `DbError::Corrupt`); `Request::RecordBlockNames(rows)` -> one `BEGIN IMMEDIATE` transaction of `INSERT INTO block_names (id, name) SELECT ?1, ?2 WHERE ?1 = (SELECT COALESCE(MAX(id) + 1, 0) FROM block_names)`, each checked with `rows_affected() == 1` else `DbError::NotAppended`. Start-up helpers `block_names_blocking`, `record_block_names_blocking`. — [crates/game_persistence/src/database.rs](crates/game_persistence/src/database.rs), [crates/game_persistence/src/writer.rs](crates/game_persistence/src/writer.rs), [crates/game_persistence/src/request.rs](crates/game_persistence/src/request.rs)
- **Server open sequence.** `game_server::open_world_database(config, world, content)`: read table -> `assign_block_ids` (error = `WorldDatabaseError::Table`, "restore a backup") -> record new rows -> `content_hash(&blocks.registry)` compared with `MetaKey::ContentHash` in `world_meta` (`ContentChange::{First, Same, Changed}`) and stored. — [crates/game_server/src/world/database.rs](crates/game_server/src/world/database.rs)
- **How the client gets ids today.** Integrated game: the client is built with `store.world.registry` (the world's ids). Dedicated server: `game_server/src/main.rs` warns when `world.registry != content` that "network clients will show and predict wrong blocks until the registry snapshot (ADR 0012, step N8)"; `game_client/src/content.rs` `load_core_registry` reads the local `core` pack ("ponytail ... until the server sends its registry snapshot"). — [crates/game/src/main.rs](crates/game/src/main.rs), [crates/game_server/src/main.rs](crates/game_server/src/main.rs), [crates/game_client/src/content.rs](crates/game_client/src/content.rs)
- **Protocol.** `PROTOCOL_VERSION: u32 = 8` ([crates/game_protocol/src/lib.rs](crates/game_protocol/src/lib.rs)). Messages carrying `BlockId` (u16 varint): `Edit::Place { against, face, block: BlockId }`, `EditResult::Rejected { pos, actual: BlockId }`, `WorldToClient::BlockChanged { pos, block, revision }`, `ChunkPayload::Uniform(BlockId)`, `ChunkPayload::Encoded` (zstd of the chunk codec bytes). No content hash, registry or snapshot message exists in `game_protocol` or `game_net` (grep for `content_hash`/`ContentHash` finds only `game_content`, `game_persistence` and `game_server/src/world/database*`). Goldens: `crates/game_protocol/tests/snapshots/{edit_messages,move_input,world_to_client}__golden_wire_format.snap` plus `game_net` goldens. — [crates/game_protocol/src/edit.rs](crates/game_protocol/src/edit.rs), [crates/game_protocol/src/world.rs](crates/game_protocol/src/world.rs), [crates/game_protocol/PROTOCOL_CHANGELOG.md](crates/game_protocol/PROTOCOL_CHANGELOG.md)
- **Chunk format.** `CHUNK_FORMAT_VERSION: u8 = 1`, shared by disk and wire: `u8 version, u8 tag (0 Uniform, 1 Paletted, 2 Direct)`; Uniform `u16`; Paletted `u16 n (2..=256)`, `n x u16 BlockId`, packed indices; Direct `u16` per voxel; `MAX_PALETTE = 256`. On disk: `chunk(key, format, codec 0/1/2, dict_id, revision, data)` and the journal `chunk_edits(chunk, seq, revision, local, block INTEGER CHECK 0..65535)` (migration `20261210180000_chunks`). Palettes store world `BlockId`s, never names. — [crates/game_voxel/src/chunk/codec.rs](crates/game_voxel/src/chunk/codec.rs), [crates/game_persistence/migrations/20261210180000_chunks.up.sql](crates/game_persistence/migrations/20261210180000_chunks.up.sql)
- **Placement in the simulation.** `game_sim::try_edit` refuses a `Place` whose `block` lacks `PLACEABLE`; only air is replaceable (ponytail comment). — [crates/game_sim/src/edit.rs](crates/game_sim/src/edit.rs)

### Inferences
- The id space, chunk codec, journal and wire all key on `u16` world ids, so ADR 0021's "one id per state" lands without touching `CHUNK_FORMAT_VERSION`, `chunk_edits`, or any message layout.
- The `block_names.name` column can hold `core:oak_log[axis=y]` as is (no character CHECK, `UNIQUE` still meaningful). A migration is not needed; adding a key-syntax CHECK would require a table rebuild in SQLite and is not worth it (validation lives in Rust, like today's name rule).
- Must change in B1: (1) `BlockRegistry::new`'s name validation (accept state keys through a `StateKey` parser); (2) `assign_block_ids` complexity: at the 65,536-row cap, `iter().any` x content is ~4.3e9 string compares at start-up; replace with a `BTreeMap<&str, ...>` (deterministic) index; (3) `id_of` linear scan, same reason.
- `BlockNameRow.name` semantically becomes a "state key"; renaming the Rust type (e.g. `BlockKeyRow`) is optional and touches only Rust (the SQL table name stays `block_names`: renaming a table is a destructive two-step migration for no gain).

### Gaps
- The roadmap lists "content hash N0 to N7" as done, but no hash message is on the wire in protocol v8; the N7 handshake part may live elsewhere or not be implemented. I did not search `game_server`'s session code beyond the grep above.

## Q2. How Minecraft Java, Bedrock, Luanti and Vintage Story persist and stabilise ids across content changes

### Takeaway
None of them persists a global runtime state id across content versions in chunks. Java and Bedrock persist **name + properties** in each section palette and use numeric state ids only in memory and on the wire, upgrading old names/states through versioned fixers (Java data version + DataFixerUpper; Bedrock upgrade schemas). Luanti persists a **per-mapblock** name->id mapping, renumbered on save and resolved on load, allocating a fresh id for unknown names while keeping the name. Vintage Story persists a **per-savegame code->id table**, never deleting ids, and remaps renamed codes one-to-one only. Our ADR 0009 table is closest to Vintage Story's, and Bedrock's upgrade-schema categories are the most complete catalogue of the edits a state system must survive.

### Cited Findings
- **Java, on disk.** Section palette entries are a block id plus a "List of block state properties"; "The block properties may be elided if it is the default block state", and a palette "may be a list of compounds, or a list of strings if every block represents the default block state"; fields `Name`/`Properties` were renamed `id`/`properties` (26.3 Snapshot 7). Each chunk has `DataVersion: Version of the chunk NBT structure`. — [Chunk format, Minecraft Wiki](https://minecraft.wiki/w/Chunk_format); [Block states, Minecraft Wiki](https://minecraft.wiki/w/Block_states) ("The default block state of a block can now be referred to in a compact form directly by the block ID", 26.3 Snapshot 7)
- **Java, global state ids.** The global palette is "generated based on the `minecraft:block` registry"; "One block state ID is allocated for each unique block state of a block"; "the number of allocated states is the product of the number of values for each property"; "The block state IDs belonging to a given block are always consecutive"; the order is "hardcoded, and somewhat arbitrary"; vanilla 1.20.2 "requires 15 bits". — [Java Edition protocol/Chunk format, Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- **Java, data version.** A data version "is a positive integer used in a world saved data to denote a specific version"; stored in `level.dat`, in each chunk, and in "All .dat and .nbt files"; used to warn when a world is newer. The page does not describe the fixers themselves. — [Data version, Minecraft Wiki](https://minecraft.wiki/w/Data_version)
- **Java state ids are unstable by design**: a client library's docs warn that ids may change every version and must not be stored. — reported by search over [azalea-block docs](https://docs.rs/azalea-block/latest/src/azalea_block/block_state.rs.html) (not opened; UNVERIFIED wording).
- **Bedrock, on disk.** Sub-chunk versions 8 and 9 use block storage layers with palettes ("Version 9 adds a Y-Index byte"); each layer's first byte holds bits per index, and "Bit 0 distinguishes persistent palettes from runtime palettes"; the palette is "a four-byte little-endian palette count and the palette's NBT compounds"; "Disk block palettes use little-endian NBT rather than network runtime IDs." — [Bedrock Edition level format, Minecraft Wiki](https://minecraft.wiki/w/Bedrock_Edition_level_format); palette type "0 = Persistence, 1 = Runtime" — [Subchunk Format, Team Lodestone](https://team-lodestone.github.io/Documentation/Bedrock/LevelDB_Output_Array_Formats/Subchunk_Format.html). Each compound has a `name` string and a `states` compound; on the network the palette is varints into the global block palette — wiki.vg mirror, via search snippet only ([wikivg.booky.dev](https://wikivg.booky.dev/Bedrock_Edition_level_format)); a `version` int in each compound is UNVERIFIED (not found in the fetched pages).
- **Bedrock, upgrades.** pmmp's BedrockBlockUpgradeSchema provides "JSON schemas and other data needed for upgrading blockstates found in older Minecraft: Bedrock worlds"; rule types `renamedIds`, `addedProperties`, `renamedProperties`, `removedProperties`, `remappedPropertyValues`, `flattenedProperties`, `remappedStates`; `remappedStates` has the highest priority and its `oldState` is a filter, rules sorted most specific first; other modifications "can be applied in any order"; files named `<schemaID>_<oldPaletteVersion>_to_<newPaletteVersion>.json`; data "generated from information created by BDS", "amended manually where Mojang themselves made mistakes"; needed because Bedrock does not upgrade terrain unless a session loads it. — [BedrockBlockUpgradeSchema README](https://raw.githubusercontent.com/pmmp/BedrockBlockUpgradeSchema/master/README.md)
- **Bedrock cap**: 65,536 permutations per world (already cited in `block_data_model.md` from [Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations)).
- **Luanti, on disk.** Map format >= 29: per mapblock, `u8 name_id_mapping_version` (0), `u16 num_name_id_mappings`, then `u16 id, u16 name_len, u8[name_len] name`; "The mapping maps node content IDs to node names"; `param0` is the content id (`u16[4096]` when `content_width` is 2), `param1`/`param2` `u8[4096]` whose "purpose ... depend[s] on the definition of the node". No per-world mapping outside mapblocks is described. — [world_format.md, Luanti](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- **Luanti, resolution.** `MapBlock::correctBlockNodeIds()` maps each block-local id through the saved mapping to the running `NodeDefManager`; an id with no name throws `"Block contains id ... with no name mapping"`; an unregistered name gets `gamedef->allocateUnknownNodeId(name)` ("Unknown ones are added to nodedef"): it keeps its name and receives a new global id. `getBlockNodeIdMapping()` renumbers ids from 0 on save, only ids present in the block, on a copy; network serialisation writes no mapping. — [mapblock.cpp, Luanti](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp)
- **Luanti, renames and migrations.** `core.register_alias(alias, original_name)` "can be used for maintaining backwards compatibility"; if an item named `alias` exists, `register_alias` does nothing while `register_alias_force` unregisters it. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md). LBMs (`name`, `nodenames`, `run_at_every_load`, `action`/`bulk_action`) run on mapblock activation; with `run_at_every_load = false` "The LBM only runs on mapblocks the first time they are activated after the LBM was introduced", tracked by a per-mapblock timestamp against the LBM's introduction timestamp; example name "modname:replace_legacy_door"; blocks from 5.11.0 or older may lack timestamps so some LBMs never run on them. — [Definition tables, Luanti API](https://api.luanti.org/definition-tables/)
- **Vintage Story.** The engine "stores a table that maps codes to ids into the save game"; ids are "never deleted from the mapping"; removed mod blocks "get replaced with something else", renamed items "become unknown items"; `/bir` and `/iir` edit the table (`/iir remap hyperbasket uberbasket force`); mods add entries to `assets/game/config/remaps.json` via a JSON patch; "You may not remap two blocks or items to a single block or item"; verified for 1.19.8. — [Modding:The Remapper, VS Wiki](https://wiki.vintagestory.at/index.php/Modding:The_Remapper). Each variant-group combination is its own block code (already cited in `block_data_model.md`).

### Inferences
- Two families: **name-in-chunk** (Java, Bedrock, Luanti: chunks self-describe, ids are session-local, any content edit is a palette remap or an upgrade pass) and **per-world table** (Vintage Story, our ADR 0009: chunks hold ids, the table is the dictionary). The table family cannot "upgrade" a chunk without rewriting it, so it must express every content edit as a change in how a table row is *interpreted*. That is the design below.
- Bedrock's seven rule types are the checklist of edits to support. Mapped onto our model: `renamedIds` = block alias; `addedProperties` = default fill; `removedProperties` = drop unknown property; `remappedPropertyValues` = value alias; `renamedProperties` = property alias (later); `flattenedProperties` and `remappedStates` = explicit state remap (later, YAGNI).
- Vintage Story's "no two-to-one remap" comes from rewriting the table's id; we avoid it by never rewriting rows and letting several rows resolve to one state (aliases).
- Java eliding default properties ties a stored entry's meaning to the current default; Mojang can do it because fixers run on every data-version change. Our packs change defaults without fixers, so **stored keys must always be complete** (every property written), never elided.
- Luanti's LBM "run once per block after introduction" is the model for a future, optional, lazy chunk canonicalisation pass (see Q5), not needed for B1.

### Gaps
- DataFixerUpper internals (how Java converts a renamed block/property in a palette) were not fetched; the Data version page does not describe them.
- How NeoForge/Fabric handle missing registry entries of a removed mod (air? placeholder?) was not found in the fetched NeoForge registries page.
- The Bedrock palette compound's `version` field and Bedrock's default-state rule (first value of a `states` array?) are UNVERIFIED.

## Q3. Design options for the world id table with states

### Takeaway
Keep ADR 0021's option (1), one row per full state key, and refine its pack-edit rule from "rename in place" to "**resolve in place, never rewrite**". Option (2), contiguous per-block ranges, buys stride arithmetic on raw ids at the price of re-allocating a whole range at every property-set change and still needing a remap table: worse on every axis that matters here. Option (3), names in chunk palettes, is the industry standard for unbounded mod churn but was already rejected by ADR 0009 (chunk format change, remap on every load, journal rows by id); it stays the escape hatch if the 65,536 lifetime budget ever passes half.

### Cited Findings
- Java: per-block consecutive state ids, count = product of value counts, ids not persisted. — [Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Valence (a Rust Minecraft server) generates per-block `min_state_id`/`max_state_id`, `to_kind` as range arms `#min..=#max => BlockKind::#name`, and property get/set by stride arithmetic on the raw id. — [valence build/block.rs (0.1.0+mc1.19.2)](https://docs.rs/crate/valence/latest/source/build/block.rs)
- Vintage Story table never deletes ids; remap is one-to-one only. — [The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- Luanti and Bedrock persist names per mapblock/sub-chunk. — [world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md), [Bedrock Edition level format](https://minecraft.wiki/w/Bedrock_Edition_level_format)
- ADR 0009 rejected "names in each chunk's palette" ("changes the chunk format ... bigger chunks, name resolution on every load") and "ephemeral ids + remapping on load". — [docs/adr/0009-data-driven-content.md](docs/adr/0009-data-driven-content.md)

### Inferences

Comparison (B = blocks, S = states, n = table rows):

| | (1) row per state key, resolve on open (recommended) | (2) base id + contiguous range per block | (3) names in chunk palettes, session ids |
|---|---|---|---|
| Schema / format change | none (`block_names` holds keys as is) | new columns (`base`, `len`) or a second table, migration | `CHUNK_FORMAT_VERSION` 2, codec + goldens + journal column by name or per-world table anyway |
| Per-voxel hot path (flags by id) | one array read | one array read | one array read after a palette remap on load |
| `with_property(id, p, v)` | `state_of[id]` -> block/state index -> stride arithmetic on the **state index** -> `state_ids[block][index]` (two extra loads; not hot: placement/interaction only) | arithmetic on the raw id | arithmetic on the session id |
| Value added (end or middle) | append rows for the new states only; every old key keeps its id | the range no longer fits: allocate a new full range, old range becomes a remapped alias range | none |
| Property added | the old row resolves to `default` of the new property: becomes the canonical id of that state; rows appended only for the other states | new full range, old range remapped | none on disk; palette entries resolved with a default |
| Value / property removed | rows kept; they resolve to the fallback state (alias, same tables); reversible | new range, remap many-to-one | palette remap, lossy unless the name stays in the palette |
| Budget burned per edit | only genuinely new states | the whole new product per edit (64 max per block per edit) | none |
| Reversibility (pack rolled back) | exact: rows were never rewritten | depends on keeping old ranges | yes if palette keeps original names |
| Fit with "never reuse ids" | native | native but wasteful | not applicable (ids are not persisted) |
| Client table | id -> (block, state) list | ranges + remap list | session table (same size) |

- Option (2)'s only gain, stride arithmetic on raw ids, applies to `with_property`, which is not on the per-voxel path (mesher and `game_sim` read flags by id). It does not justify the range reallocation, the remap table and the faster budget burn.
- Option (3) would also need its own answer for `chunk_edits.block` (an integer column) and for `Direct` chunks (no palette): a per-chunk name table, i.e. Luanti's format. The cost is a full format change; the benefit (no lifetime budget) is not needed while Minecraft-scale content fits in 15 bits.

### Gaps
- No measurement of per-world table resolution time at 65,536 rows (expected milliseconds with a `BTreeMap`; to measure in B1's tests or a bench).

## Q4. Deterministic expansion and the runtime mapping

### Takeaway
Declare `properties` in the block file as typed (`bool`, bounded `int`, `enum`), canonicalise by sorting properties by name, keep each property's values in their canonical order (bool `false, true`; int ascending; enum as declared), number states in mixed radix with the last property (by name) varying fastest, take the default from an optional `default` map else the first value of each property, check the product with `checked_mul` against 64 before allocating, and build two dense runtime tables: `state_of: Vec<StateRef>` (world id -> block type + state index) and per-block `state_ids` (state index -> canonical world id).

### Cited Findings
- Valence's formulas: get = `(id - min) / stride % count`, set = `id - ((id - min) / stride % count) * stride + val_idx * stride`, where stride = product of the value counts of the properties **after** this one (`take_while(|&other| p.name != other.name)` over the reversed list, product of `values.len()`); default state from the data's `default_state_id`. — [valence build/block.rs](https://docs.rs/crate/valence/latest/source/build/block.rs)
- Java: states per block = product of value counts, consecutive. — [Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Java property kinds: boolean, bounded integer, enum (cited in `block_data_model.md` from [Block states](https://minecraft.wiki/w/Block_states)); Bedrock declares states as value arrays or `{min, max}` ranges ([Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations), cited there).
- ADR 0021: properties sorted by name in the key; at most 64 states per block; `[` illegal in names so keys cannot collide. — [docs/adr/0021-block-definition-model.md](docs/adr/0021-block-definition-model.md)

### Inferences

**Data format** (RON, `deny_unknown_fields`, every field optional; a block without `properties` is unchanged and keeps its bare key):
```ron
// content/core/blocks/oak_log.ron
(
    color: (158, 117, 69),
    properties: { "axis": enum([y, x, z]) },   // declared order = canonical value order
    default: { "axis": "y" },                   // optional; else the first value of each property
)
// content/core/blocks/furnace.ron (illustrative)
(
    color: (90, 90, 90),
    properties: { "facing": enum([north, east, south, west]), "lit": bool },
    // a later pack version that drops `south_west` from an enum can declare:
    // value_aliases: { "facing": { "south_west": "south" } },
    // and a renamed block declares the old names it replaces:
    // aliases: ["core:old_furnace"],
)
```
- `properties` deserialises into a `BTreeMap<String, PropertyDecl>` (sorted by construction; serde from RON maps). `PropertyDecl = bool | int(min, max) | enum([v, ...])`.
- Validation (collect every error, with the file): property and value names `[a-z0-9_]+`, 1 to 16 properties (cap to pick), enum 2 to 64 distinct values, `int` with `0 <= min < max` and `max - min < 64`, `default` keys exist and values valid, `core:air` declares none, product of counts computed with `checked_mul` and refused above 64 **before** expanding (a hostile pack with 20 properties x 64 values must not allocate), `value_aliases` targets valid and sources not current values, `aliases` not a defined block name nor claimed twice.

**Canonical key**: `<ns>:<path>` when the block has no properties; else `<ns>:<path>[p1=v1,p2=v2,...]` with every property present (never elided), sorted by property name, values in canonical text (`true`/`false`, decimal ints without sign or leading zeros, enum text). A `StateKey` parser/formatter in `game_voxel` (pure, no Bevy) with a round-trip proptest; it replaces `is_valid_name` inside `BlockRegistry::new`. Parsing a stored key is lenient in exactly one way: it accepts unsorted or unknown properties so that resolution (Q5) can drop or reorder them; it rejects malformed syntax (`DbError`/`BlockTableError::BadKey`: damaged database, refuse to open as today).

**State numbering** (per block type, independent of world ids): with properties `p_0 < p_1 < ... < p_{k-1}` by name and counts `c_i`, `stride_i = c_{i+1} * ... * c_{k-1}` (`stride_{k-1} = 1`), `index = sum(value_index_i * stride_i)`, `value_index_i = (index / stride_i) % c_i`, `with(index, i, v) = index - value_index_i * stride_i + v * stride_i`. Exactly Valence's formulas, but on the **state index** (0..product), not on the world id, so world ids need not be contiguous.

**Expansion order for new rows** (only matters for rows appended to a world): blocks in content order (today: air, then sorted by name; with several packs: pack load order then name, ADR 0009), and for each block its states by increasing state index. Same content + same table = same rows (no `HashMap`).

**Runtime tables** (`game_voxel`, built once, immutable, split by consumer as ADR 0021 says):
- `blocks: Vec<BlockType { key_name, properties: Vec<Property { name, values }>, strides, default_index: u16, first: u32 }>` (block type index fits `u16`).
- `state_of: Vec<StateRef { block: u16, state: u16 }>` indexed by world id (4 bytes x 65,536 = 256 KiB at the cap); placeholders get a `StateRef` pointing at a per-placeholder type with one state, or a reserved marker.
- `state_ids: Vec<BlockId>` flat, block `b`'s states at `first..first+product`: the canonical world id of each state.
- Existing `flags`, `colors` stay indexed by world id; an alias id copies its canonical state's entries, so the mesher and `game_sim` are unchanged.
- API: `block_of(id)`, `state_index(id)`, `property(id, name) -> Option<&str>`, `with_property(id, name, value) -> Option<BlockId>` (returns canonical ids), `canonical(id)`, `default_state(block)`, `key(id)` (stored key) and `canonical_key(id)`.
- Engine rule to document in the `voxel-chunk-work` skill: never compare two `BlockId`s to ask "same block type" or "same state"; compare `block_of` or `canonical`. An alias id and its canonical id are different numbers in chunks.
- Bounds: `product <= 64` per block (ADR 0021); total rows `<= 65,536` (`BlockTableError::Full`); a start-up log line "ids used N / 65536" and a warning past 32,768 (ADR 0021's reconsider trigger).

### Gaps
- Minecraft's own value order for booleans and its default-state rule for data packs were not verified; our order (`false, true`; first value default) is our choice, not copied.
- Caps of 16 properties and 64 enum values are proposals, not sourced.

## Q5. Pack edits: what existing voxels become, ids, content hash, what the client must know

### Takeaway
One resolution rule, applied on every world open to each stored key in id order, covers every edit: resolve the block name (definition, else block alias, else **named placeholder**), then each property of the current definition (value from the key, mapped through `value_aliases`, else the property's default), dropping key properties the block no longer has. The first row (smallest id) reaching a state is its canonical id; later rows reaching the same state are **aliases** (same tables, never written by new edits); states no row reaches get new rows appended. Nothing is rewritten, so rolling the pack back restores the exact original states. The content hash changes whenever the resolution changes; the client needs the per-id resolution, not the stored keys.

### Cited Findings
- Bedrock's upgrade rule types and the priority of explicit state remaps. — [BedrockBlockUpgradeSchema README](https://raw.githubusercontent.com/pmmp/BedrockBlockUpgradeSchema/master/README.md)
- Luanti keeps an unknown node's name with a freshly allocated id; aliases for backwards compatibility; conflicting alias vs existing item: `register_alias` does nothing, `register_alias_force` unregisters. — [mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp), [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Vintage Story: remaps are one-to-one; removed blocks are replaced; ids never deleted. — [The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- Current repo behaviour: missing name -> placeholder (`UNKNOWN_BLOCK` flags, magenta, same name), rename = removal + addition, "aliases later (step B2)". — [crates/game_content/src/blocks/ids.rs](crates/game_content/src/blocks/ids.rs), [docs/adr/0009-data-driven-content.md](docs/adr/0009-data-driven-content.md)
- ADR 0021: "A property added by a pack update renames the existing ids in place (old key = new key with the default value); removing a property, which merges ids, needs an ADR 0009 amendment first." — [docs/adr/0021-block-definition-model.md](docs/adr/0021-block-definition-model.md)

### Inferences

**Resolution algorithm** (`game_content::assign_block_ids` v2, pure, O(n log n)):
```text
input: content (block types with properties, defaults, value_aliases, block aliases), table rows in id order
checks as today: dense ids, id 0 = core:air, then each key parses (else BadKey)
canonical: BTreeMap<(block, state), BlockId>   // or a Vec per block, filled with None
for row in table:
    name, props = parse(row.key)
    block = content.block(name) or content.alias(name) or -> Placeholder(row.key); continue
    for p in block.properties (sorted):
        v = props.get(p) mapped through block.value_aliases[p]
        index_p = position of v in p.values, else block.default[p]        // missing or removed value
    (unknown props in the key are ignored)                                 // removed property
    state = mixed-radix index
    if canonical[(block, state)] is None: canonical[...] = row.id         // canonical holder
    else: alias(row.id -> canonical[...])                                  // reason recorded
for block in content order, for state in 0..product:
    if canonical[(block, state)] is None: append row (next id, canonical_key)
output: registry tables, new_rows, placeholders, aliases (with reasons), budget used
```

**Each edit under that rule** (worked on `core:oak_log`, which W5 trees will likely be first to orient):

| Pack edit | Stored rows before | Result | New rows |
|---|---|---|---|
| B1 itself: `oak_log` gains `axis` (default `y`) | `5 core:oak_log` | row 5 is canonical for `[axis=y]`; existing logs read as vertical | `[axis=x]`, `[axis=z]` |
| Value appended (`axis` gains `w`) or inserted in the middle | rows for x, y, z | ids unchanged (keys are by value text, not index) | `[axis=w]` only |
| Value removed (`z` dropped), no alias | `... [axis=z]` | that row resolves to `default` (`y`): alias of 5, rendered and simulated as `[axis=y]` | none |
| Value removed with `value_aliases: {"axis": {"z": "x"}}` | same | alias of `[axis=x]` | none |
| Property removed (`axis` dropped) | rows for x, y, z | 5 canonical for the single state; x, z rows aliases of 5 | none |
| Property re-added later | rows unchanged since never rewritten | each row resolves exactly to its original state again | none |
| Default changed (`x` default) | full keys stored | stored states unchanged; only new placements and keys lacking the property differ | none |
| Block renamed to `core:log_oak` with `aliases: ["core:oak_log"]` | `core:oak_log[...]` rows | old rows resolve through the alias and stay canonical; no new ids | only states with no old row |
| Block renamed, no alias | same | old rows become placeholders (magenta, unbreakable, name kept); new name gets new rows | all states |
| Block removed | rows | named placeholders per row (each keeps its own id and key) | none |
| Block re-added | rows | resolve normally again | none |
| Property type changed (bool -> enum) | `[lit=true]` | `true` not a value: alias via `value_aliases` or default | new states |

- **What existing voxels become**: never air, never silently another block type. Within a block type they fall back to a declared value alias, else the default; across types only through an explicit block alias. Whole-block loss is a placeholder that preserves the key, as ADR 0009 already does for names.
- **Why no row rewrite**: the SQL comment and `append_block_names` already enforce "a row is never updated"; keeping it makes every edit reversible and keeps the persistence change at zero. It supersedes ADR 0021's "renames the existing ids in place" wording (same ids, no rename) and settles its "removing a property needs an ADR 0009 amendment" with aliases. The B1 ADR should amend ADR 0009 ("several rows may resolve to one state; aliases") and ADR 0021 ("resolve in place").
- **Alias cost**: an alias is one id that stays forever (budget), and the identity pitfall (Q4). New edits always write canonical ids (`with_property` and placement return canonical ids), so aliases only shrink in practice as chunks are edited.
- **Optional later**: a lazy canonicalisation pass (Luanti LBM style) that, when a server loads a chunk containing alias ids, rewrites its palette to canonical ids and marks it for a checkpoint. Not needed for correctness; only useful if aliases ever bloat palettes. Requires care with `ChunkRevision` and the journal; out of scope for B1.
- **Report**: the start-up log lists placeholders (as today) and aliases grouped by reason (block alias, default fill, value fallback, dropped property) so a modder sees a lossy update immediately; a value fallback without a declared `value_aliases` could be a warning.
- **Content hash** (`CONTENT_HASH_VERSION` 2): hash the canonical form the client must reproduce: per block type (canonical name, properties with values in canonical order, default index, existing client fields), then per world id in id order a tag + `(block, state)` or a placeholder key, plus flags and colour (or let flags be derived and hashed once per state). Stored keys of non-placeholder rows are not needed by the client and need not be hashed (the resolution is). Consequences: adding a value changes the hash (new rows); reordering properties in the file does not (sorted); reordering enum values does (state indexes move) but changes no world id. A world reopened with a changed pack logs `ContentChange::Changed` as today.
- **What the client must know**: block types with their properties and defaults (to run `with_property`, the debug overlay and appearance variants by state) and the id -> (block, state) | placeholder list. Not: `value_aliases`, block `aliases` (server resolution inputs only), stored keys of resolved rows.

### Gaps
- Whether a value fallback without a declared alias should be an error (strict) or a warning (lenient) is a policy choice for the owner, not sourced.
- Explicit state remaps (Bedrock `remappedStates`, `flattenedProperties`: `log[wood=oak]` -> `oak_log`) are not covered by the rule; a later `state_aliases: [("old:key[...]", "new:key[...]")]` list would be, with highest priority like Bedrock. Not designed in detail.

## Q6. Network and persistence consequences of B1 (protocol version, changelog, goldens, migrations, save compatibility)

### Takeaway
B1 changes **no wire layout** (all messages carry `u16` ids) and **no SQL schema** (state keys fit `block_names.name`). It does change: the content hash encoding (`CONTENT_HASH_VERSION` 2), the registry snapshot of N8 (which should carry properties from day one), and probably the semantics of `Edit::Place` (place a block type's default/"item" state, the engine computes the oriented state). Existing saved worlds need neither migration nor refusal: their plain-name rows resolve to default states.

### Cited Findings
- INV-06: any wire format change bumps `PROTOCOL_VERSION`, adds a `PROTOCOL_CHANGELOG.md` entry and updates goldens; "A new channel or changed semantics requires an ADR". — [docs/INVARIANTS.md](docs/INVARIANTS.md). The changelog already records a semantics-only bump with unchanged bytes (v5, `MoveInput.buttons` bit 7). — [PROTOCOL_CHANGELOG.md](crates/game_protocol/PROTOCOL_CHANGELOG.md)
- ADR 0012: `RegistrySnapshot` = definitions in id order, postcard + zstd, declared compressed and decompressed sizes checked before allocating, entries <= 65,536, client rebuilds and recomputes the hash before use or caching; new messages imply `PROTOCOL_VERSION` + 1, changelog, goldens, round-trip proptest, fuzz target; "To be called into question if the snapshot exceeds a few MiB". — [docs/adr/0012-content-synchronisation.md](docs/adr/0012-content-synchronisation.md)
- Roadmap order: N8 (snapshot) is Phase 3, B1 is Phase 4; G4 (plants) and B3 (shapes) depend on B1. — [docs/ROADMAP.md](docs/ROADMAP.md)
- Luanti sends no name mapping with network mapblocks (global ids, definitions sent separately); Java and Bedrock send global runtime ids on the wire. — [mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp), [Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format), [Bedrock Edition level format](https://minecraft.wiki/w/Bedrock_Edition_level_format)
- Migrations: never modify a committed one (INV-12); reversible `up`/`down` pairs tested by `the_migrations_go_down_and_up_again`; a world from a newer build is refused (`OpenError::NewerSchema`). — [crates/game_persistence/AGENTS.md](crates/game_persistence/AGENTS.md), [.agents/skills/persistence-change/SKILL.md](.agents/skills/persistence-change/SKILL.md)
- Save compatibility statements found in the docs: worlds saved during S4b-4 "are throwaway" (ROADMAP, S4b row); `world.ron` with another format version or a mismatching worldgen snapshot is refused at start (ADR 0020). No general "no save compatibility before release" policy was found. — [docs/ROADMAP.md](docs/ROADMAP.md), [docs/adr/0020-layered-configuration.md](docs/adr/0020-layered-configuration.md)

### Inferences

**Network.**
- The client receives the structured table (block types + per-id resolution) once per content hash, cached per ADR 0012, not a list of key strings: smaller, and the client never parses untrusted key syntax. Proposed postcard shape for N8 (fields appended at the end only):
  ```text
  RegistrySnapshot {
      blocks: Vec<BlockTypeSnapshot { name, properties: Vec<(String, Vec<String>)>, default_state: u16, <client fields: flags per state or per block, tint, ...> }>,
      ids: Vec<IdEntry>,   // index = BlockId
  }
  IdEntry = State { block: u16, state: u16 } | Placeholder { key: String }
  ```
  The client derives `state_ids` (smallest id per state = canonical) exactly as the server does, then recomputes the content hash.
- Size estimate (UNVERIFIED arithmetic, to measure): per id about 4 bytes (tag + block varint + state byte); per block type about 40 bytes (name ~20, flags/colour, properties ~12 bytes on average). 1,000 block types and 4,000 ids: about 40 KB + 16 KB = 56 KB before zstd. The same content as one key string per id (~38 bytes + 4 bytes of flags/colour) is about 170 KB. Both are far below ADR 0012's "few MiB" trigger; today's 13 blocks are a few hundred bytes.
- Caps for the decoder (INV-02/INV-19): ids <= 65,536; blocks <= ids; properties per block <= 16; values per property <= 64; product <= 64 (recomputed with `checked_mul`, the server is untrusted too); `state < product`; name/key lengths bounded (e.g. 64 / 192 bytes); every `(block, state)` reached at least once (else the client has a state without an id).
- **If B1 lands after N8** (roadmap order): B1 changes the snapshot layout unless N8 already carries `properties` and `IdEntry::State { block, state }`. Recommendation: put both in N8's first version (empty `properties` cost one byte per block), so B1 needs no second snapshot bump; then B1 only bumps `CONTENT_HASH_VERSION`.
- **`Edit::Place { block: BlockId }`**: with states, a client could request any state id (e.g. a lit furnace, an open door at a chosen facing). Recommended semantics: `block` must be a block type's default state (its placeable "item" state); the server rejects any other id (counted, INV-02), and `game_sim` computes the placed state from data-declared engine behaviours (`orientable` from the face and the player's server-known yaw), so the client predicts the same state. Bytes unchanged, meaning narrowed: `PROTOCOL_VERSION` 9, changelog entry "bytes unchanged, semantics changed" (v5 precedent), `edit_messages` golden unchanged or one case added. Whether the yaw comes from the server's tick input or a new `Place` field is a B1 design choice (UNVERIFIED which avoids mispredictions best; not researched).
- `BlockChanged`, `EditResult::Rejected.actual`, chunk payloads: unchanged; they may carry alias ids, which the client's tables resolve.

**Persistence.**
- No migration for B1: `block_names(name TEXT UNIQUE)` stores keys, `append_block_names` unchanged, `chunk`/`chunk_edits` unchanged. If a reviewer wants the table name or column to read "state key", the cost is a destructive two-step migration (INV-12): not worth it; document the meaning in a new migration-free comment in Rust (`BlockNameRow` docs) and ADR text.
- Tests to add in `game_persistence`: a state key with `[`, `=`, `,` round-trips through `RecordBlockNames`/`BlockNames`; append-only check still refuses a gap.
- **Existing worlds**: every stored row is a bare name; when a block gains properties, its bare key resolves to its default state (Q5 table row 1). So existing worlds open unchanged with the same ids, satisfying ADR 0021's confirmation "adding a property keeps old worlds loading with the same ids". Refusing old worlds is unnecessary.
- `world_meta.content_hash` changes once on the first B1 open (encoding version 2): logged as `ContentChange::Changed`, expected.

**Implementation order (one topic per PR, ADR first):**
1. ADR (B1): states as properties resolved per open; aliases; amend ADR 0009 (several rows per state, block and value aliases, no rewrite) and ADR 0021 ("resolve in place", removal handled); content hash v2; `Place` semantics; snapshot fields for N8. Glossary: *state key*, *state index*, *canonical id*, *alias id*.
2. `game_voxel`: `StateKey` parse/format (+ proptest round-trip, adversarial inputs), `BlockType`/`StateRef` tables, `with_property`, `canonical`; `BlockRegistry::new` validates keys; `BTreeMap` name index. `registry.rs` becomes `registry.rs` + `registry/state.rs` (module-folder rule).
3. `game_content`: `properties`/`default`/`value_aliases`/`aliases` in `BlockEntry` with validation; `assign_block_ids` v2 (resolution, O(n log n)), its proptest extended: random content edits (add/remove values and properties, rename with and without alias, remove/re-add blocks) over successive opens: an id keeps its stored key forever; ids dense, never reused, air 0; every current state has exactly one canonical id; every row resolves to a state of its block, an alias, or a placeholder; same inputs same output; **remove then restore an edit = the original resolution exactly**; budget error at 65,536. `CONTENT_HASH_VERSION` 2 with the postcard equivalence test updated.
4. `game_server`: report aliases and the id budget at open; `Place` validation; behaviour `orientable` in `game_sim`.
5. Client: registry from the snapshot (N8) including states; appearance variants by state (B2 files) later.

### Gaps
- No repository statement says whether pre-release worlds may be refused; moot for B1 since none needs refusing, but worth an owner decision before releases.
- The snapshot size figures are estimates; ADR 0012 already lists measuring the real size as open.
- Whether `Place` should carry a yaw/facing hint or use the server's tick yaw needs the netcode/prediction analysis of B1 (out of scope here).
