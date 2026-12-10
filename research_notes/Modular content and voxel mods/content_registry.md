# Data-driven content registry (blocks, items, recipes, mobs) for a Rust/Bevy 0.20 voxel MMO

Research notes, 2026-12-07. The quotes are in English (source text), as is the rest.
Project context verified in the repository: `BlockId(pub u16)` in `crates/game_voxel/src/storage.rs` (with `BlockId::AIR = 0`); `game_sim/src/edit.rs` contains `BEDROCK = BlockId(u16::MAX)` and `is_breakable`/`is_placeable` marked "Temporary: replace with a `diggable` flag once a block registry exists"; `game_sim/src/collision.rs::is_solid` = "Every non-air block is a full cube for now". These are the points the registry must replace.

## Q1. How Minecraft (Java) does it: registries, namespaced ids, data packs, synchronisation at login

### Takeaway
Minecraft has two families of registries: the **built-in** registries (blocks, items, entities), hard-coded, whose numeric ids are implicitly shared by client and server of the same version, and the **synchronised** registries (biomes, dimension_type, damage_type, enchantment, mob variants…), driven by data packs and sent to the client during the configuration phase, where **the order of the entries in the packet sets the session's numeric id**. On disk, chunks store **names** (palette per section), not numeric ids.

### Cited Findings
- Namespaced identifiers are the keys of the registries; "At the root of all registries is a registry with the identifier of `minecraft:root`" — [minecraft.wiki, Registry](https://minecraft.wiki/w/Registry)
- Registries extensible by data pack (marked * on the wiki): `damage_type`, `dimension`, `dimension_type`, `enchantment`, `enchantment_provider`, `jukebox_song`, `painting_variant`, `trim_material`, `trim_pattern`, `villager_trade`, `world_clock`, and under `worldgen/`: `biome`, `noise`, `noise_settings`, `placed_feature`, `structure`, `template_pool`, `world_preset`… The others are "intended only for use internally by the game and by extension by mods" — [minecraft.wiki, Registry](https://minecraft.wiki/w/Registry)
- History: in 1.8 (14w02a) numeric item ids (e.g. TNT = 46) are replaced by namespaced ids; since 1.13 ("flattening", 17w47a) "resource locations are the only accepted form of identifiers"; in 1.21.11 `ResourceLocation` is renamed `Identifier` in the code — [minecraft.wiki, Registry](https://minecraft.wiki/w/Registry)
- Synchronised registries sent to the client during configuration (one Registry Data packet per registry): `banner_pattern`, `chat_type`, `damage_type`, `dialog`, `dimension_type`, `enchantment`, `instrument`, `jukebox_song`, `painting_variant`, `trim_material`, `trim_pattern`, `worldgen/biome`, mob variants (`cat_variant`, `wolf_variant`, `pig_variant`, `frog_variant`…), etc. Some are optional, others must be non-empty — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- **Session numeric ids**: "The ordering of the entries in the Entries array defines the numeric IDs", numbered from 0; "It is essential to maintain consistency between server and client"; the client disconnects if it receives a reference to a non-existent entry; "If an entry is not mentioned in a Registry Data packet, it will not exist in the game session" — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data); [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Registry Data packet (configuration, id 7): `Registry ID` (Identifier) + array of entries {`Entry ID` (Identifier), `Data` (optional NBT)}; if `Data` is omitted, it is "sourced from the selected known packs" — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Known Packs**: the server announces its packs (namespace, id, version), the client answers with the subset it has (max 64); "the server may omit its contained NBT data" but not the list of entries. In 1.21.8 only `minecraft:core` is recognised, so the data of custom packs is always sent; tags never come from known packs — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets); [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Update Tags: for each registry, named tags → lists of numeric ids (VarInt) — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Blocks and items not synchronised**: built-in registries, "The client and server implicitly agree on which numeric IDs correspond to which entries"; these ids "can and often do change between versions"; since 1.14 the table can be exported by the data generators. "The global block state palette assigns a numeric identifier to every block state of every block" — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data); [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Saving**: each chunk section has a `block_states` = `palette` + `data` (indices bit-packed into longs, minimum 4 bits, no overlap between longs, `data` omitted if the palette has 1 entry). The palette stores block state **names** (compound `id` + `properties`, or a plain string for the default state; renamed from `Name`/`Properties` in 26.3 snapshot 7). Root `DataVersion` = "Version of the chunk NBT structure" — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- Item components (Java, format introduced in 1.20.5, the old NBT format being documented "before 1.20.5"): "Every item type (item ID) has a set of default data components"; a stack only stores its differences: "Default components are not saved on individual item stacks"; "not all characteristics of items are covered by data components", some remain tied to the item id — [minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)

### Inferences
- The model to copy for an MMO: **namespaced name = stable identity** (disk, content files), **numeric id = session detail** (network), set by a table sent at login. Minecraft only does this for dynamic registries because its blocks are hard-coded; a game whose blocks are data must apply it to blocks too.
- The "Known Packs" mechanism (send only the names + a pack/version identifier, the client already having the data) corresponds to a **registry hash** in the handshake: if the client has the same content (same hash), the server only sends the name→id table, or even nothing.
- The "default components per type + differences per stack" model is a good pattern for items: the item definition in data gives the default values, the instance in the database only stores the differences.

### Gaps
- I did not find on the wiki the exact versions in which each registry (damage_type 1.19.4, enchantment 1.21, etc.) became data-driven: the Registry page does not give these dates. Not to be cited without a source.
- The role of DataFixerUpper in migrating saves is not described on the Chunk format page.
- Bedrock (data-driven custom blocks via add-ons) not verified.

## Q2. Luanti (formerly Minetest): `register_node`, per-world id↔name mapping, aliases, unknown nodes

### Takeaway
Luanti assigns content ids (`u16`) at runtime, as registration goes; they are only guaranteed stable during execution. On disk, **each mapblock (16³) embeds its own id→name table**; on load, local ids are rewritten into global ids, and an unknown name receives a "dummy" id that keeps the name, so nothing is lost in the rewrite. On the network, blocks go out as global ids, and the server sends all node definitions to the client (`TOCLIENT_NODEDEF`).

### Cited Findings
- "A Content ID is a unique integer identifier for a specific node type… After registration of a node, its Content ID will remain the same throughout execution of the mod." Built-in constants: `CONTENT_UNKNOWN`, `CONTENT_AIR`, `CONTENT_IGNORE` — [Luanti lua_api.md, Content IDs](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `core.get_content_id(name)` / `core.get_name_from_content_id(id)` do the conversion — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Aliases: "`core.register_alias(alias, original_name)`… From now on, you can use `alias` to refer to the item `original_name`"; `register_alias_force` unregisters an existing item with the same name; "This can be used for maintaining backwards compatibility." Mapgens also use aliases (`mapgen_stone` → `default:stone`) — [Luanti lua_api.md, Aliases](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Special item `"unknown"`: "An item that represents every item which has not been registered"; `"ignore"` represents unloaded mapblocks — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Node definition fields (close to our sim/rendering needs): `drawtype = "normal"`, `tiles = {…6 faces}`, `use_texture_alpha`, `paramtype`, `sunlight_propagates = false`, `walkable = true -- If true, objects collide with node`, `pointable = true`, `diggable = true -- If false, can never be dug`, `liquidtype`, `groups = {crumbly=3, soil=1}` — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Loading: mods are loaded at server startup via `init.lua`; "Running this script should register everything it wants to register"; order via `depends` in `mod.conf` — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Disk format: name-id table **per mapblock** (version 29+: after the timestamp, `u8 name_id_mapping_version` = 0, `u16` number of entries, then `u16 id`, `u16` length, name bytes; the whole zstd-compressed); "The mapping maps node content IDs to node names"; `content_width` = 2 bytes since format 24 (`u16[4096]`). No global per-world table is documented (`map.sqlite` only contains a `blocks` table) — [Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Source code: `MapBlock::correctBlockNodeIds` ("Unknown ones are added to nodedef") rewrites each local id via the block's table; if the name is not defined, `allocateUnknownNodeId(name)` → `m_nodedef->allocateDummy(name)`; an id without a name in the table raises `SerializationError`. `MapBlock::serialize` only writes the name-id table if `disk`; for the network, the data goes out as global ids without a table — [luanti src/mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp); [luanti src/server.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp)
- Protocol: `TOCLIENT_NODEDEF = 0x3a`, "serialized NodeDefManager (zstd-compressed)" — [luanti src/network/networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h)

### Inferences
- The Luanti scheme adapts almost as is to our paletted chunks: on disk, the **chunk's local palette stores names** (or ids from a per-world table); on load we remap **only the palette**, not the 32,768 bit-packed indices. Cost O(palette size) instead of O(blocks), an advantage over Luanti's per-node remap (16³ raw ids).
- "Unknown node preserved" is the behaviour to copy: removing a content pack must not erase the blocks of a world; they become an `unknown` block (solid, unbreakable? to be decided) that keeps its name and reappears if the pack comes back.
- Aliases are the renaming mechanism: `alias "old:name" -> "new:name"` in the data, applied when resolving names (chunk loading, inventories, recipes).

### Gaps
- I did not verify how the Luanti client displays an unknown node ("unknown node" texture): not documented in the pages read.

## Q3. Veloren, Vintage Story, Hytale, Terasology

### Takeaway
Veloren loads its data in RON via the `assets_manager` crate (cache, hot reload, plugin merging), but its **block types remain a Rust enum** (`BlockKind`, `#[repr(u8)]`). Vintage Story is the most complete model of JSON content: namespaced codes, variant groups with wildcard `…ByType` properties, and **JSON patches (extended RFC 6902)** so that several mods can modify the same asset. Hytale (2025) pushes "server-side first": content in JSON on the server side, no client mods, the client receives everything from the server.

### Cited Findings
- Veloren: `veloren_common_assets` relies on `assets_manager`; `AssetExt` trait with `load` (`&'static` handle, dotted specifiers such as `"core.ui.backgrounds.city"`), `load_cloned`, `load_expect` (panics: "Failed loading essential asset"), `load_or_insert_with`; RON via `assets_manager`'s `Ron` wrapper; `load_rec_dir` loads a directory recursively; `plugins` feature: `register_tar`, `Concatenate`/`MultiRon` merge RON data from the file system and from plugins; the cache handles hot reload ("the passed cache registers with hot reloading"); assets root via `VELOREN_ASSETS` or next to the executable — [veloren common/assets/src/lib.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/assets/src/lib.rs)
- Veloren `BlockKind` is a `#[repr(u8)]` Rust enum (`Air = 0x00`, `Water = 0x01`, `Rock = 0x10`…), with ranges aligned for bitwise tests: "`is_fluid` is just `block_kind & 0x0F == 0` (this is a very common operation used in meshing that could do with being *very* fast)" — [veloren common/src/terrain/block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)
- `assets_manager` 0.13.10 (2026-08-01): independent of Bevy; optional features `ron ^0.12`, `serde_json`, `toml ^1.0`, `serde_yaml ^0.9`, `notify ^8.0` (hot reload), `tar`, `gltf`, `image` — [crates.io API, assets_manager](https://crates.io/crates/assets_manager)
- Vintage Story, variants: `variantgroups` (code + list of states, e.g. `type: raw, burned` → `bowl-raw`, `bowl-burned`); "Most properties can have …ByType added to the end"; ByType keys accept wildcards, "A wildcard of "*" will simply satisfy every object", evaluated "from top to bottom"; then the `{variant}` placeholders in braces are substituted — [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing); [VS wiki, Variants](https://wiki.vintagestory.at/index.php/Modding:Variants); [VS wiki, Block Variants tutorial](https://wiki.vintagestory.at/Modding:Content_Tutorial_Block_Variants) (tutorials verified for version 1.20.4)
- Vintage Story, patches: files in `assets/<domain>/patches`, fields `file` (e.g. `game:entities/animal/mammal/wolf-adult`), `op`, `path`, `value`; RFC 6902 operations `add/remove/replace/move/copy` + `addmerge` (1.19.4, recommended) and `addeach`; `"side": "server"|"client"`; path `/drops/-` to append at the end of an array without overwriting other mods' additions; "Patching the patches does not work" — [VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Hytale (Slikey, technical director, Nov. 2025): 4 categories of mods including "Data Assets - JSON files" that "Drive gameplay behaviour and define core content" (blocks, items, NPCs, world generation, loot tables); Java `.jar` for server plugins; "we don't intend to support any client mods"; "Server-side first", players join a modded server "without downloading external mods or juggling client packs"; an Asset Editor covers most asset types (limits: NPCs, worldgen, interactions); dependency management between plugins, packs and worlds is cited as a pain point and a priority — [hytale.com, Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Hytale: the exact tree of packs (`Server/Item/Items/` vs `Server/Blocks/`…) differs between unofficial guides — [CurseForge support, Adding a block](https://support.curseforge.com/support/solutions/articles/9000273180-adding-a-block); [hytalemodding.dev](https://hytalemodding.dev/en/docs/guides/plugin/creating-block)

### Inferences
- Veloren shows that a reference Rust project keeps the **properties critical for performance/determinism in code** (enum) and puts the rest in data. For us, a possible compromise: the data registry produces **flat tables indexed by `BlockId`** (`Vec<BlockFlags>`), which gives the same speed as a bitwise test while staying data-driven.
- The Hytale model ("server-side first", no client mods, the server pushes the content) is the one that fits an authoritative MMO: the client must never be the source of a gameplay definition.
- Vintage Story patches are only worth their cost with third-party mods; for a solo developer, useless at the start (YAGNI).

### Gaps
- Terasology: not studied for lack of research budget; I have no source.
- Exact transfer format of Hytale server→client assets: not described in the official post.
- I did not find where Veloren loads its block sprite/colour definitions in RON (exact file not verified).

## Q4. Stable numeric ids: name→id table persisted per world vs compiled global ids; adding/removing a mod; migration; local palettes

### Takeaway
The two serious references **never persist bare numeric ids**: Minecraft writes names into the palette of each section, Luanti writes a name-id table into each mapblock. Numeric ids are runtime indices (Luanti) or network session indices (Minecraft synchronised registries). With local palettes, the remap is cheap (only the palette changes).

### Cited Findings
- Minecraft: section palette = block state names, `data` = indices into the palette — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- Minecraft: the numeric ids of built-in registries "can and often do change between versions"; those of synchronised registries are set by the order of the session's packet — [minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)
- Luanti: name-id table per mapblock on disk, remapped on load (`correctBlockNodeIds`), unknown names → dummy id that keeps the name (`allocateDummy`); network in global ids — [luanti src/mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp); [Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Luanti: the content id is only guaranteed identical "throughout execution of the mod" — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

### Inferences (recommendation for the project)
- Three distinct id spaces, not to be confused:
  1. **Name** (`"core:stone"`): stable identity, in content files, aliases, recipes, and on disk.
  2. **Runtime `BlockId(u16)`**: dense index into the registry tables, assigned at server startup in a **deterministic order** (e.g. sorted by name, or pack load order then sorted by name; never the iteration order of a `HashMap`, cf. invariant 5).
  3. **Network id**: the simplest is to **send the ordered table of names at login** (like Registry Data); network id = the server's `BlockId`. The client builds its registry from this list + its visual files, and rejects the connection if a name is missing (or displays an "unknown" block). A hash of the content in the handshake makes it possible to detect a desynchronised client.
- **Disk**: two defensible options. (a) Chunk's local palette serialised as names (Minecraft): simple, robust, a bit larger (offset by zstd/lz4). (b) Name→id table persisted **per world** (in the database, append-only, never any id reuse) + palette in ids of this table: more compact, a single table to maintain. With (b), at startup we build `world_id → runtime BlockId` and remap each chunk's palette on load. In both cases, never persist a raw runtime `BlockId`.
- **Mod removed**: the name no longer resolves → reserved "unknown" `BlockId` that keeps the original name in a side table, to write it back as is (Luanti approach). **Mod added**: new names appended at the end of the table, nothing to migrate. **Rename**: alias in the data. **Structural change**: chunk format version number (like `DataVersion`) and explicit migration.
- `BEDROCK = BlockId(u16::MAX)` in `game_sim/src/edit.rs` would become a `breakable = false` property of a named block; keep `AIR = 0` as the only reserved id (Luanti also has fixed constants `CONTENT_AIR/UNKNOWN/IGNORE`), plus possibly `UNKNOWN`.

### Gaps
- No public source found on the id strategy of Vintage Story or Hytale for saved worlds.
- No public measurement found on the cost of storing names vs ids in compressed palettes.

## Q5. File formats in Rust (late 2026): RON, TOML, JSON, KDL, YAML

### Takeaway
For a Rust content author, **RON** (native enums and structs, comments, errors with line/column) or **TOML** (very readable, errors with span, but nested enums and arrays of tables are verbose) are the safe choices. JSON has no comments but it is the only one with a real schema ecosystem (schemars + validation in the editor). YAML is to be avoided on the classic serde side (`serde_yaml` and `serde_yml` deprecated). KDL is mature as a parser but its serde/derive integration is less standard.

### Cited Findings (crates.io versions as of 2026-12-07)
- `ron` 0.12.3 (2026-10-28) — [crates.io API](https://crates.io/crates/ron). `ron::error::SpannedError { pub code: Error, pub span: Span }`, `Span { start: Position, end: Position }` — [docs.rs ron SpannedError](https://docs.rs/ron/latest/ron/error/struct.SpannedError.html), [docs.rs ron Span](https://docs.rs/ron/latest/ron/error/struct.Span.html); `Position { pub line: usize, pub col: usize }` — [ron src/error.rs](https://raw.githubusercontent.com/ron-rs/ron/master/src/error.rs)
- `toml` 1.2.3+spec-1.1.0 (2026-11-25), `toml_edit` 0.25.21, `serde_spanned` 1.1.3 — [crates.io](https://crates.io/crates/toml). `toml::de::Error` exposes `message()` and `span() -> Option<Range<usize>>` (byte offsets) — [toml src/de/error.rs](https://raw.githubusercontent.com/toml-rs/toml/main/crates/toml/src/de/error.rs)
- `serde_json` 1.0.157 (2026-12-07); `serde_json::Error::line()` / `column()` — [crates.io](https://crates.io/crates/serde_json); [serde_json src/error.rs](https://raw.githubusercontent.com/serde-rs/json/master/src/error.rs)
- `json5` 1.3.8 (JSON with comments) — [crates.io](https://crates.io/crates/json5)
- `schemars` 1.2.3: "Any generated schema _should_ match how serde_json would serialize/deserialize", and honours the `#[serde(...)]` attributes (`rename_all`, `deny_unknown_fields`, `default`, `untagged`…) — [crates.io](https://crates.io/crates/schemars); [schemars README](https://raw.githubusercontent.com/GREsau/schemars/master/README.md)
- `jsonschema` 0.65.0 (validation of a document against a schema) — [crates.io](https://crates.io/crates/jsonschema)
- `serde_path_to_error` 0.1.20: path (e.g. `blocks[3].color`) of the element that failed — [crates.io](https://crates.io/crates/serde_path_to_error)
- `kdl` 6.7.1 ("formatting/whitespace/comment-preserving"), `knus` 3.4.1 (derive), `facet-kdl` 0.42.0 — [crates.io kdl](https://crates.io/crates/kdl), [knus](https://crates.io/crates/knus), [facet-kdl](https://crates.io/crates/facet-kdl)
- YAML: `serde_yaml` 0.9.34+deprecated (2024-03-25); `serde_yml` 0.0.13: "DEPRECATED — `serde_yml` is unmaintained"; `serde-saphyr` 3.0.0 (2026-12-06) "emphasizing panic-free parsing" — [crates.io serde_yaml](https://crates.io/crates/serde_yaml), [serde_yml](https://crates.io/crates/serde_yml), [serde-saphyr](https://crates.io/crates/serde-saphyr)
- Business rule validation: `garde` 0.23.0, `validator` 0.21.0; error reporting: `miette` 7.6.0 (last release 2025-04-27) — [crates.io garde](https://crates.io/crates/garde), [validator](https://crates.io/crates/validator), [miette](https://crates.io/crates/miette)

### Inferences
- For this project, RON is the most natural choice (already used by Veloren and Bevy; maps `enum Shape { Cube, Cross }` directly; line/col errors). TOML if we want the most readable format for a non-developer and flat files (one block = one `[[block]]` table). JSON + `schemars` only if we want autocompletion/validation in VS Code via a generated schema (`cargo xtask` can generate the schema).
- Always `#[serde(deny_unknown_fields)]` on content structs: a typo in a field must be an error, not a silent default.
- Two-step validation: serde (syntax and types, with position) then a hand-written Rust pass (cross-references: a recipe cites a non-existent item, duplicate names, > 65,535 blocks) that returns a typed `thiserror` error listing all errors. `garde`/`validator` are superfluous for a few rules.

### Gaps
- I did not verify the quality of the error messages of `knus`/`facet-kdl` nor the stability of the `facet` API (0.x).
- No sourced comparison of readability between formats for content authors: engineering judgement only.

## Q6. Loading design: Bevy asset system vs simple serde loader; validation; deterministic order

### Takeaway
Gameplay data (block properties for `game_sim`, headless server) must be loaded by a **synchronous serde loader without Bevy**, at startup, before the first tick; the Bevy asset system (asynchronous, `file_watcher` for hot reload) suits **visual** content on the client side, possibly via `bevy_common_assets` 0.18 (compatible with Bevy 0.20).

### Cited Findings
- Bevy 0.20.1: an `AssetLoader` is implemented on a separate loader type, registered with `App::register_asset_loader`; asynchronous loading in background tasks, state via `LoadState` / `AssetServer::is_loaded_with_dependencies`; hot reload: "To enable asset hot reloading on desktop platforms, enable `bevy`'s `file_watcher` cargo feature", toggleable via `AssetPlugin::watch_for_changes_override`; "While it has limited uses in published games, it is very useful when developing" — [docs.rs bevy::asset](https://docs.rs/bevy/latest/bevy/asset/index.html)
- `bevy_common_assets` 0.18.0 (2026-10-09) ↔ Bevy 0.20 (README compatibility table); depends on `bevy_app`, `bevy_asset`, `bevy_reflect` ^0.20; optional features `ron ^0.12`, `toml ^1.1.2`, `serde_json`, `serde_yaml ^0.9` (deprecated), `postcard`, `csv`… — [bevy_common_assets README](https://raw.githubusercontent.com/NiklasEi/bevy_common_assets/main/README.md); [crates.io](https://crates.io/crates/bevy_common_assets)
- `bevy_asset_loader` 0.28.1 (2026-10-13) — [crates.io](https://crates.io/crates/bevy_asset_loader) (Bevy 0.20 compatibility not verified)
- Veloren uses an out-of-engine asset cache (`assets_manager`) shared between client and server, with hot reload — [veloren common/assets/src/lib.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/assets/src/lib.rs)

### Inferences
- Repository rules (AGENTS.md): `game_voxel` and `game_protocol` forbid Bevy; `game_sim` forbids I/O and the clock. Therefore: the registry **types** (`BlockDef`, `BlockRegistry`, `Vec<…>` tables indexed by `BlockId`) live in a crate without Bevy (`game_voxel`, or a new `game_content` crate that would require an ADR and an entry in `cargo xtask deps-check`); **file reading** happens in `game_server` / `game_client` (or a pure `parse(&str)` function in the content crate, the I/O staying in the binaries); `game_sim` receives the built registry, as a `Resource`, and only does reads.
- Deterministic order: load the files sorted by path, sort the definitions by namespaced name, then assign the `BlockId`s; store in `Vec`/`BTreeMap`. Same content ⇒ same table ⇒ same hash, which makes the hash usable in the handshake and in determinism tests.
- Hot reload: do not offer it for gameplay data in online play (the `BlockId`s and prediction would change under the client's feet); at most, in dev, for colours/textures via `file_watcher` on the client side.
- Minecraft-style "data pack / resource pack" separation: `content/blocks/*.ron` (gameplay, authoritative server, properties shared with prediction) vs client visuals (toon palette colour, texture, model) in a separate file or a `visual` section ignored by the server. The server only sends the names (and possibly the gameplay properties useful to prediction); the visuals ship with the client.

### Gaps
- Exact behaviour of `bevy_common_assets` with `deny_unknown_fields` and error reporting: not verified.

## Q7. Inheritance, templates, variants: keep it simple

### Takeaway
Vintage Story shows the high end (variant groups, wildcard `…ByType`, `{variant}` substitution, JSON patches); Minecraft gets by with default values per type + differences (components). For a solo developer, `#[serde(default)]` on well-chosen structs covers the essentials; we add variants (Cartesian product of groups) only when a family (wools in 16 colours, planks per wood species) justifies it.

### Cited Findings
- VS variants: `variantgroups` → generated codes (`bowl-raw`, `bowl-burned`), `…ByType` properties with wildcards evaluated from top to bottom, then `{group}` substitution — [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing); [VS wiki, Variants](https://wiki.vintagestory.at/index.php/Modding:Variants)
- VS patches RFC 6902 + `addmerge`/`addeach` — [VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Minecraft: default components per item type, only non-default values are saved on the stack — [minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)
- Luanti: `groups = {crumbly=3, soil=1}` as a categorisation mechanism (equivalent of Minecraft tags) — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md); Minecraft tags sent to the client via Update Tags — [minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

### Inferences
- Step 1 (sufficient for the current project): one RON file per pack, a list of `BlockDef { name, solid, breakable, placeable, transparent, color }` with `#[serde(default)]` giving the values of a standard full block; tags/groups as `Vec<String>` for recipes and tools.
- Step 2 (when a family appears): a `variants: { color: [red, blue, …] }` field expanded by a pure, tested function (proptest: number of generated blocks = product of the cardinalities, unique names).
- Avoid multi-level inheritance (`parent: "..."`) and patches as long as there are no third-party mods: they make the resolution order and the error messages difficult ("Patching the patches does not work" at VS).

### Gaps
- No primary source on a `parent`/inheritance mechanism in Minecraft models (resource packs, `parent` of block models) consulted here: not verified.
