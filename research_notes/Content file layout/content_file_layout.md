# Content file layout: one `blocks.ron` list vs one file per block

Context checked in the repo (2026-12-08): `content/core/` holds `pack.ron`, `blocks.ron` (6 entries,
`name: "core:stone"` etc.), `worldgen.ron`, `characters/humanoid.ron` and per-file models under
`models/humanoid/<slot>/<name>.glb`. `game_voxel::is_valid_name` accepts `namespace:path` with only
`[a-z0-9_]` in both parts (no `/`). `game_content::build_core_registry` sorts ids as air first, then by
name, so file order never decides ids. A block whose namespace differs from its pack id is rejected
(`ContentError::WrongNamespace`).

## Minecraft Java data packs and resource packs

### Takeaway
Minecraft uses one JSON file per registry entry. The id is derived entirely from the path
(`data/<ns>/<registry>/<path>.json` gives `<ns>:<path>`), and subfolders become part of the id. Ids
must be lowercase ASCII. A whole file is overridden when a later pack has the same path. Tags are the
one merge exception: they merge by default, and `replace: true` opts out.

### Cited Findings
- Registry files follow `data/<namespace>/<registry name>/<path>.json` and load with id `<namespace>:<path>`. "Both `<registry name>` and `<path>` can contain slashes (`/`), which results in extra sub-folders." — [Data pack, Minecraft Wiki](https://minecraft.wiki/w/Data_pack)
- Resource locations map to files as `pack_type/namespace/object_type/name.suffix`. Example: `rocket_pack:industry/start_of_story` maps to `data/rocket_pack/advancements/industry/start_of_story.json`, and `block/torch` maps to `assets/minecraft/models/block/torch.json`. — [Resource location, Minecraft Wiki](https://minecraft.wiki/w/Resource_location)
- Java allowed characters: digits, lowercase letters, `_`, `-` and `.`. `/` is allowed only in the path, and snake_case is recommended. Uppercase was disallowed in resource locations from 1.11. If the namespace is omitted it defaults to `minecraft`. — [Resource location, Minecraft Wiki](https://minecraft.wiki/w/Resource_location)
- Override: "Data packs load their data based on the load order." "If a file exists in multiple data packs only the file in the last data pack is used." The user sets the order on the Data Packs screen or with `/datapack`. "The `minecraft` namespace is used for vanilla files and can be used to override them." — [Data pack, Minecraft Wiki](https://minecraft.wiki/w/Data_pack)
- Tags: `replace` (default `false`) controls "Whether or not the contents of this tag should completely replace tag contents from different lower priority data packs". Without it, values from different packs are appended in load order. Entries may be `{id, required: false}` so a missing optional entry does not fail loading (added in 1.16.2). A circular tag reference causes a loading failure. — [Tag (Java Edition), Minecraft Wiki](https://minecraft.wiki/w/Tag_(Java_Edition))
- Folder names were made singular to match the registry names, for example `recipes` to `recipe`, `loot_tables` to `loot_table` and `tags/items` to `tags/item` (24w19a/24w21a, pack format 48, 1.21). — [Data pack, Minecraft Wiki](https://minecraft.wiki/w/Data_pack)

### Inferences
- Path-as-id removes the risk that a `name` field and the file name disagree. The cost is that moving or renaming a file renames the id, which matters for us because worlds persist block names.
- Whole-file override by path only works because the id is the path. A higher-priority pack writes `data/minecraft/...` to replace vanilla content. Our current `WrongNamespace` rule forbids this, which is a deliberate difference.
- Minecraft needs the `replace` and `required` mechanics only for things that are naturally merged across packs (tags). Single definitions never merge.
- The move to singular folder names suggests one rule: folder name = registry name. Our tree already uses plural (`characters/`, `models/`), so consistency within our own tree matters more than copying Minecraft.

### Gaps
- I could not confirm from the fetched pages whether Java treats ids case-sensitively on case-insensitive filesystems. The lowercase-only rule sidesteps the question.
- Resource pack `blockstates` details were not fetched separately. The resource-location page only confirms the general `assets/<ns>/models/block/...` mapping.

## Vintage Story: blocktypes, variant groups, JSON patches

### Takeaway
Vintage Story uses one JSON file per block *type*. A `variantgroups` cartesian product turns one file into many block codes (`seashell-{type}-{color}` gives 42 codes). Per-variant fields use `*ByType` with wildcards. A mod changes another mod's assets either by shipping a file at the same path in that domain or with JSON-patch-style files in `assets/<domain>/patches/`.

### Cited Findings
- Each variant group state "creates a new object, the state ID being added onto the end of the item's code". The default combine mode, "Multiply", "produces the full cartesian product across all groups". `SelectiveMultiply` with `onVariant` also exists. — [Modding:Variants, VS Wiki](https://wiki.vintagestory.at/Modding:Variants)
- `byType` properties use wildcard keys. "ByType keys are analysed from top to bottom - If an object's code satisfies more than one key in byType, it will always use the topmost entry." `skipVariants` and `allowedVariants` filter which variants are generated, and "skipVariants takes precedence over allowedVariants". The page contradicts itself on whether these lists accept wildcards. — [Modding:Variants, VS Wiki](https://wiki.vintagestory.at/Modding:Variants)
- A domain is "a prefix for any given code ... or path". Vanilla uses `game`. "The name of your domain directory will be the 'current domain' for all assets inside it." A code without a domain resolves to the current domain. — [Modding:Asset System, VS Wiki](https://wiki.vintagestory.at/Modding:Asset_System)
- Same-path override: a mod can ship `assets/game/blocktypes/wood/bed.json`, and "Vintage Story will load your JSON file instead of the original one". Theme packs may only override assets that do not affect mechanics. — [Modding:Asset System, VS Wiki](https://wiki.vintagestory.at/Modding:Asset_System)
- Patches: "Patches go in assets/domain/patches." Each patch has `file`, `op`, `path` and `value`. The ops are add, addmerge, addeach, remove, replace, move and copy, and `addmerge` is recommended over `add`. A `side` field restricts a patch to server or client. Mods often patch the same assets, "Patching the patches does not work", and the page points to a Compatibility Library for conflicts. Errors identify a patch by its index in the file. — [Modding:JSON Patching, VS Wiki](https://wiki.vintagestory.at/Modding:JSON_Patching)

### Inferences
- In VS the block code comes from a `code` field plus the variant states, not from the file name: one file produces many codes, so a path-derived id cannot work there. Variants and path-as-id pull in opposite directions. If we ever add variants, the file stem can serve as the base code (`planks.ron` with `variants: [oak, birch]` gives `core:planks_oak`, `core:planks_birch`). That keeps the path rule while allowing generation.
- Patch files are powerful but fragile: they are path- and index-based, they conflict when several mods patch the same asset, and patches cannot be patched. That complexity is unwarranted until there are third-party packs.
- Same-path override is the cheap mechanism. Patches are the precise one.

### Gaps
- The fetched pages do not describe mod load order or how same-path collisions between two non-vanilla mods resolve.
- The pages also do not say whether subfolders under `blocktypes/` (such as `wood/`) carry any meaning. The bed example suggests they are only organisational, because codes come from the `code` field, but this is not confirmed.

## Hytale

### Takeaway
I found no official Hypixel documentation. Community docs (some built from the server code) describe one JSON file per asset under `Server/Item/Items/<Category>/<Id>.json`, a `Parent` field for inheritance, and overriding a base asset by reusing its id. The CurseForge editor guide sets ids through a "Unique Asset ID" field and offers "Copy Asset" cloning. Treat all of this as unverified.

### Cited Findings
- Community guides place items at `Server/Item/Items/<Category>/<ItemId>.json` and describe packs as a folder with `manifest.json`, `Common/` and `Server/`. One guide uses a different path (`Server/Content/Items/*.item`), so the sources conflict. — search results summarising [nevesb hytale-modding-docs](https://nevesb.github.io/hytale-modding-docs/reference/item-system/item-definitions), [asset overview](https://nevesb.github.io/hytale-modding-docs/getting-started/asset-overview) and [hytale-custom-items skill](https://skills.sh/mnkyarts/hytale-skills/hytale-custom-items) (not fetched directly; unofficial)
- A `Parent` string field inherits fields from another asset, for example a child with `"Parent": "Hytale:Stone"` that overrides some fields. Packs can override base-game assets by reusing the asset id. — search results summarising [Inheritance and Templates (community)](https://nevesb.github.io/hytale-modding-docs/reference/concepts/inheritance-and-templates) and [Asset Architecture (community)](https://hytale-docs-mcp.craftserve.com/assets/architecture) (fetch failed; unofficial)
- CurseForge's guide for the in-game Asset Editor says to name an asset by "filling in the 'Unique Asset ID' field". It describes "Copy Asset" cloning rather than a `Parent` field, and says a packaged mod overrides changes made in the test world. — [CurseForge Blog: Hytale item IDs](https://blog.curseforge.com/hytale-item-ids/)

### Inferences
- If the community docs are right, Hytale combines one file per asset with field-level inheritance (`Parent`). That is a lighter alternative to VS cartesian variants: each concrete block keeps its own file and its own id, and inherits shared fields.

### Gaps
- Whether the Hytale id comes from the file name or from a field could not be confirmed from a primary source, and the sources disagree on paths. The community "Asset Architecture" page could not be fetched (redirect, then connection reset).

## Luanti (formerly Minetest)

### Takeaway
Luanti definitions are Lua calls (`core.register_node("modname:name", def)`) made while the mods' `init.lua` files run, not data files. The name follows `modname:<name>`, which the loader enforces. Another mod's definition is overridden by re-registering with a leading `:` (the overriding mod must depend on the original), and renames are handled with aliases.

### Cited Findings
- Registered names "should generally follow" `modname:<whatever>` with `[a-zA-Z0-9_]`, which is "enforced by the mod loader". A mod can redefine `experimental:tnt` by registering `:experimental:tnt`, but it must depend on `experimental`. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `core.register_alias(alias, original)` makes an alias for an existing item. It does nothing if an item with the alias name already exists. `core.register_alias_force` unregisters that item first. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Mods load at startup by running `init.lua` in a shared environment. `mod.conf` `depends` lists "mods that must be loaded before this mod", `optional_depends` is the same without an error if the mod is missing, and `game.conf` has `first_mod` and `last_mod`. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `core.get_content_id(name)` "Gets the internal content ID of `name`", and `core.get_name_from_content_id` does the reverse. Names are the stable key and content ids are internal. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

### Inferences
- Code-as-definition gives loops (generating 16 colours is a `for` loop), conditionals and cross-mod edits for free, so Luanti needs no variant or patch system. The price is that content cannot be validated without running code, and the format is not data. Our ADRs 0009 to 0013 (content as data, mod code server-side) already rule this out for blocks.
- Aliases are the rename story when ids are names. We will need the same thing (a `renamed_from`/alias table) once the persisted world name table exists. With path-derived ids, a file move is a rename.

### Gaps
- The lua_api.md fetch was truncated (568 KB), so I could not quote `core.override_item`, the unknown-node behaviour, or how the name to content-id map is persisted per world. I found no primary source explaining *why* Luanti chose Lua over data files.

## Veloren

### Takeaway
Veloren stores one RON file per item. The asset id is the dotted path from the asset root (`common.items.weapons.sword.x` is `assets/common/items/weapons/sword/x.ron`), resolved by the `assets_manager` crate, which also provides hot reloading and recursive directory loading. Plugins add asset sources, and RON tables are combined across sources.

### Cited Findings
- `assets_manager`: loading `"common.position"` "will load the file `./assets/common/position.ron`". The `hot-reloading` feature updates "the values of all assets that depend on this file ... automatically and transparently". `RecursiveDirectory` "Stores ids in a recursive directory containing assets". Embedded, zip and tar sources are available. — [assets_manager docs](https://docs.rs/assets_manager/latest/assets_manager/)
- Veloren's `common/assets` uses dotted specifiers (`Image::load("core.ui.backgrounds.city")`) and `load_rec_dir` ("Loads directory and all files in it"). With the `plugins` feature, a `CombinedCache` is used ("Extension to AssetCache to combine Ron files from filesystem and plugins"), merged with `Concatenate`, where for `HashMap`s later entries overwrite matching keys. — [veloren common/assets/src/lib.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/assets/src/lib.rs)
- Contributor guide: new weapons go in `assets/common/items/weapons/<weapon type>/`, and are given in game with `/give_item common.items.weapons.<type>.<Kind>`. Copying an existing file of the same type is suggested. Voxel models and the held-offset manifest live elsewhere (`assets/voxygen/voxel/...`, `humanoid_main_weapon_manifest.ron`). — search summary of [Adding Weapons guide](https://book.veloren.net/contributors/guides/adding-weapons/guide.html) (book.veloren.net could not be fetched; may be outdated)

### Inferences
- This is the closest analogue to us (Rust, RON, one file per definition, id = path, subfolders are part of the id). It shows that "id = path" plus subfolders works at scale for items. It also shows the cost: deep ids like `common.items.weapons.sword.starter` end up in commands and saves, so a reorganisation is a rename.
- `assets_manager` does I/O itself, so it does not fit our I/O-free `game_content`. Only the pattern is reusable, not the crate.

### Gaps
- I did not confirm how Veloren handles renaming item ids in saved character inventories (whether it has a migration or alias table).

## Factorio

### Takeaway
Factorio prototypes are Lua tables added during the data stage, keyed by `data.raw[type][name]`. Later mods edit or replace earlier prototypes by mutating `data.raw` directly. The ordering and multi-pass details (data, data-updates, data-final-fixes) could not be verified, because the official API site was unreachable.

### Cited Findings
- `data.raw` lists prototypes "under their prototype types", accessed as `data.raw["prototype-type"]["internal-name"]`. Mods modify existing ones in place, for example `data.raw["capsule"]["raw-fish"].stack_size = 200`. New prototype *types* cannot be added by mods because they are handled in the closed-source C++ core. — [Data.raw, Factorio Wiki](https://wiki.factorio.com/Data.raw)
- The mod-structure documentation has moved to lua-api.factorio.com (`auxiliary/mod-structure.html`). — [Tutorial:Mod structure, Factorio Wiki](https://wiki.factorio.com/Tutorial:Mod_structure)

### Inferences
- Name-keyed maps where the last writer wins are the simplest override model. The multi-pass stages exist so that "patch after everyone has defined" is possible without a patch DSL. That is the code-based equivalent of VS patches.

### Gaps
- lua-api.factorio.com (data lifecycle, `data:extend`, mod load order) could not be fetched ("Unable to verify if domain ... is safe"). Claims about the three data-stage files and dependency-then-name ordering remain unverified here.

## Pros, cons, pitfalls, and recommendation for our layout

### Takeaway
Move to one file per block now, while there are 6 blocks and no persisted worlds: `content/<pack>/blocks/<name>.ron`, with id `<pack>:<file stem>`, no `name` field, a flat folder, stems restricted to `[a-z0-9_]`, and every other file in `blocks/` treated as an error. The disk walk sorts paths. Ids stay "air first, then sorted by name", which is independent of file order. Variants, subfolder ids, and cross-pack overrides or patches are deferred, and each can be added later without breaking this layout.

### Cited Findings
- `std::fs::read_dir`: "The order in which `read_dir` returns entries can change between calls. If reproducible ordering is required, the entries should be explicitly sorted." "The order in which this iterator returns entries is platform and filesystem dependent." — [Rust std::fs::read_dir](https://doc.rust-lang.org/std/fs/fn.read_dir.html)
- Minecraft disallows uppercase in ids (since 1.11) and restricts them to `[a-z0-9_.-]` plus `/` in paths. — [Resource location, Minecraft Wiki](https://minecraft.wiki/w/Resource_location)
- Path-derived ids in Minecraft ([Data pack](https://minecraft.wiki/w/Data_pack)) and Veloren ([assets_manager](https://docs.rs/assets_manager/latest/assets_manager/)). Field-derived codes in Vintage Story, needed by variants ([Variants](https://wiki.vintagestory.at/Modding:Variants)). Name passed in code in Luanti ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)).
- Override models seen: whole file replaced by the last pack in a user-chosen order (Minecraft, [Data pack](https://minecraft.wiki/w/Data_pack)); same-path replacement plus JSON patches (VS, [Asset System](https://wiki.vintagestory.at/Modding:Asset_System), [JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)); re-registration with `:` that requires a dependency (Luanti, [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)); in-place mutation of `data.raw` (Factorio, [Data.raw](https://wiki.factorio.com/Data.raw)); additive merge for collections only (Minecraft tags `replace`, [Tag](https://minecraft.wiki/w/Tag_(Java_Edition))).

### Inferences
Pros and cons, synthesised from the findings above. These are reasoning, not sourced measurements.
- **Id from path vs a `name` field.** Path-only removes redundancy and a whole class of "file says X, name says Y" errors, and the id is visible in the file tree. The downside is that a rename is a file move, which is easy to do by accident. Our persisted name table and a future alias table (as in Luanti `register_alias`) cover renames either way. A redundant `name` checked against the path adds an error type and protects nothing.
- **Deterministic order.** `read_dir` order is unspecified, so the binary must sort relative paths (byte order of the UTF-8 string) before handing them to `game_content`. Ids do not depend on this because ids are sorted by name, but error-report order and any future "last wins" rule do.
- **Case and Unicode.** Restricting stems to `[a-z0-9_]` plus a lowercase `.ron` extension removes three problems: `Stone.ron` vs `stone.ron` colliding on Windows/macOS but not Linux, NFC/NFD Unicode normalisation differences (macOS), and ids that are hard to type. This is also exactly the current `is_valid_name` rule, so nothing changes there. Reject rather than lowercase-normalise: silent normalisation hides a collision. (No primary source was fetched on NFC/NFD filesystem behaviour; see Gaps.)
- **Unknown files.** Error on any regular file in `blocks/` that is not `<[a-z0-9_]+>.ron`, including `Stone.RON`, `stone.json` and `stone.ron.bak`. Ignore only dotfiles (editor swap files). Silently skipping is how a typo'd extension becomes a missing block.
- **Many small files.** For tens to hundreds of blocks, load time is negligible. This is an inference, and no benchmark was found. The real gains are git merges (two people adding blocks never touch the same file), hot reload granularity (one file = one entry), and validation errors that name the file. Error format: `content/core/blocks/stone.ron:3:5: ...`. That requires `ParseError`/`ContentError` to carry the relative path, which they do not today.
- **Subfolders.** Minecraft and Veloren make them part of the id. VS (apparently) treats them as organisation only. Recommend *flat now*: a subdirectory in `blocks/` is an error. Later, adopting the Minecraft rule (`blocks/wood/oak.ron` gives `core:wood/oak`, allowing `/` in the path part) is purely additive: existing flat names stay valid. Choosing "organisation only" instead would make two files in different folders collide on the same stem, and it would make the id invisible from the path. Avoid it.
- **Variants and templates.** Defer. When copy-paste appears (wood types, coloured wool), there are two options. VS-style cartesian `variants` keep a single file and generate `<stem>_<state>` ids. Hytale-style `parent: "core:planks"` field inheritance keeps one file per id. Generated ids enter the same sorted name pool, so id assignment does not change. Inheritance is the simpler of the two and keeps path = id strictly. Pick when the first real case exists.
- **Overrides.** Keep the current rule: a pack only defines ids in its own namespace (`WrongNamespace`). When cross-pack edits are needed, the cheapest sound rule is a whole-entry replacement keyed by id, allowed only when the overriding pack depends (transitively) on the owner, as in Luanti's `:` plus dependency rule. Order follows the dependency graph, and two unrelated packs overriding the same id is a load error, not "last wins". JSON-patch-style partial edits (VS) only come after that, and only if whole-entry replacement proves too coarse.
- **I/O boundary.** `game_content` receives `&[(relative_path, contents)]` (or a `BTreeMap<String, String>`, which gives sorted iteration for free). It validates stems, derives names as `format!("{pack_id}:{stem}")`, parses, and reports errors with the path. The binaries only list the directory and read files. Air stays `content/core/blocks/air.ron`, validated like today.
- **Folder name.** Use `blocks/`, plural, to match the existing `characters/` and `models/`. Minecraft moved to singular to match its registry names, but consistency inside our own tree is worth more. Future kinds get sibling folders: `items/`, `recipes/`, `mobs/`, `biomes/`.
- **Do it now?** Yes. With 6 blocks and no persisted worlds it is about one PR. Items, recipes and mobs will copy whatever blocks do, so fixing the pattern before they exist avoids migrating several kinds later. Out of scope (YAGNI): variants, inheritance, subfolder ids, overrides, patches and hot reload.

### Gaps
- No primary source fetched on macOS NFD filename normalisation or Windows case-insensitivity. Those claims rest on general knowledge and are flagged as unverified. The `[a-z0-9_]` restriction makes them moot.
- No measured data on load time for many small content files in any of these games.
- Factorio load-order specifics and Hytale id derivation remain unverified (see the sections above).
