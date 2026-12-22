# Block families without per-block copies: Luanti mods, prototype formats, voxel engine plugins

Scope: how Luanti (Minetest Game `stairs`, moreblocks/stairsplus), Factorio prototypes, Starbound JSON patches and Zylann's Godot Voxel Tools describe "one material x many shapes" and "one shape x many materials". The goal is a comparison with a Rust game whose RON packs hold one file per block type. Accessed 2026-12-19. Mechanisms are described, not copied.

## Q1. Minetest Game `stairs` mod: API, generated names, textures, param2, aliases, extension by other mods

### Takeaway
`stairs` is load-time template expansion in imperative Lua. One call per material (`register_stair_and_slab`) registers 4 separate nodes: stair, slab, inner corner and outer corner. Names follow the fixed pattern `stairs:<shape>_<subname>`, all under the `stairs:` namespace whichever mod calls it. Orientation and upside-down placement do not create extra nodes: they live in `param2` (`facedir`, 24 states). Textures are the material's own tiles, reused as they are (optionally world-aligned). Only a few hand-tuned materials (glass) pass six explicit tiles with transform modifiers.

### Cited Findings
- Public functions:
  - `stairs.register_stair(subname, recipeitem, groups, images, description, sounds, worldaligntex)`;
  - `register_slab`, with the same arguments;
  - `register_stair_inner` / `register_stair_outer`, which add `full_description`;
  - `register_stair_and_slab(subname, recipeitem, groups, images, desc_stair, desc_slab, sounds, worldaligntex, desc_stair_inner, desc_stair_outer)`, which calls all four.
  - There is no `register_all`.
  — [minetest_game game_api.txt, Stairs API](https://raw.githubusercontent.com/luanti-org/minetest_game/master/game_api.txt); [mods/stairs/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- Documented node name patterns: `"stairs:stair_subname"`, `"stairs:slab_subname"`, `"stairs:stair_inner_subname"`, `"stairs:stair_outer_subname"`. `recipeitem` is the craft ingredient (e.g. `"default:cobble"`) and may be nil. `worldaligntex` is a boolean, default false, that makes every texture world-aligned. — [game_api.txt](https://raw.githubusercontent.com/luanti-org/minetest_game/master/game_api.txt)
- The code registers names with a leading `:` (`":stairs:slab_" .. subname`). This lets a call from any mod place the node in the `stairs:` namespace. The engine documents the `:` prefix as the way to register or override a name outside one's own mod, and the overriding mod must depend on the owner. — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua); [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Every shape uses `drawtype = "nodebox"`, `paramtype = "light"` and `paramtype2 = "facedir"`. The geometry is fixed `node_box` boxes in node units: slab = bottom half; stair = bottom half plus back upper quarter; inner = stair plus a corner block; outer = bottom half plus one upper eighth. — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- Orientation, including "upside down", is encoded in `param2`:
  - `on_place` (`rotate_and_place`) computes facedir from the placer, and adds 20 to `param2` for an upside-down placement.
  - A slab placed on a slab copies its `param2` and adds or removes 20.
  - So one slab node id covers every orientation. Top and bottom slabs are the same node with different `param2`.
  — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- `facedir` is `param2` 0-23 (axis = value / 4, rotation = value mod 4). `colorfacedir` packs an 8-colour palette index into the 3 high bits next to the 5 facedir bits. `color4dir` packs a 64-colour palette index next to the 2-bit 4dir. `color` uses all 8 bits as an index into a 256-entry palette. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Textures:
  - `images` follows the standard tile definition. A string becomes `{name=...}`, `backface_culling` defaults to true, and `worldaligntex` sets `align_style = "world"`.
  - Most materials pass one image for all faces.
  - Glass and obsidian glass pass 6 tiles with `^[transformFX` / `^[transformR90`/`R270` modifiers so split faces line up. These are hand-tuned exceptions.
  — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- Inherited from `recipeitem`: `use_texture_alpha`, `sunlight_propagates` and `light_source`. If the recipe item is a fuel, each shape is registered as fuel with a proportional burn time: stair 0.75, slab 0.5, inner 0.875, outer 0.625. — [game_api.txt](https://raw.githubusercontent.com/luanti-org/minetest_game/master/game_api.txt); [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- The supplied groups are copied, plus `stair = 1` (stair, inner, outer) or `slab = 1`. Recipes are generated when `recipeitem` is set:
  - stair: 8 from the step pattern;
  - stair back to blocks: 4 stairs give 3 blocks;
  - slab: 6 from 3 blocks;
  - slab back to a block: 2 slabs give 1 block;
  - inner: 7; outer: 6.
  — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- Descriptions: inner and outer get "Inner "/"Outer " prepended, unless `full_description` is given. The docs say this override exists to avoid string concatenation for translation. — [game_api.txt](https://raw.githubusercontent.com/luanti-org/minetest_game/master/game_api.txt)
- 34 materials are registered by default (wood, stone, cobble, the sandstone and desert families, metal blocks, ice, snowblock…), 4 nodes each, plus glass and obsidian_glass registered separately. — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- Renames: the only aliases are `stairs:stair_pinewood` → `stairs:stair_pine_wood` and `stairs:slab_pinewood` → `stairs:slab_pine_wood` (a subname rename). — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- Legacy migration: an optional ABM (setting `enable_stairs_replace_abm`, off by default) registers a hidden `..._upside_down` node per shape in group `slabs_replace`. The ABM converts these old nodes to the base node with `param2 + 20`. This shows that "upside-down" was once a separate node per material and was later folded into `param2`. — [init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua)
- `register_alias(alias, original)` does nothing if an item named `alias` already exists. `register_alias_force` unregisters the existing item first. — [api.luanti.org core namespace](https://api.luanti.org/core-namespace-reference/)
- `core.override_item(name, redefinition, del_fields)` overwrites or adds fields in an existing definition. `del_fields` lists fields to set to nil. The item must already be defined. It is a registration function, "Call these functions only at load time!". — [api.luanti.org core namespace](https://api.luanti.org/core-namespace-reference/)
- Load order: `mod.conf` `depends` (hard) and `optional_depends`, plus `first_mod` / `last_mod` in `game.conf`. `core.register_on_mods_loaded` runs after all mods load and before aliases are handled. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md); [core namespace](https://api.luanti.org/core-namespace-reference/)

### Inferences
- How another mod adds a material: it declares `depends = stairs` (or optional) and calls `stairs.register_stair_and_slab("mymat", "mymod:mymat", ...)`. The result is `stairs:slab_mymat` and the other three shapes. Subnames from different mods share one flat namespace, so two mods choosing the same subname collide. The `:` prefix lets the second registration silently redefine the first, since registration overwrites.
- How to change one generated member: call `override_item("stairs:slab_wood", {...})` after the `stairs` mod has loaded, through `depends`. Nothing in the template supports a per-member override.
- Name stability: names depend only on (shape keyword, subname). Adding a material or a shape never renames an existing member. Renaming a subname needs an explicit alias, as the pinewood case shows.
- Mapping to the target game: Luanti's equivalent of "one node per shape per material" is a stable string name, and the id is allocated per world. Rotation and top/bottom cost no ids because they sit in the 8-bit `param2`. A Rust game that also keeps orientation and half-slot state outside the block id gets the same economy.

### Gaps
- The exact git tag/commit read was `master` at the access date. I did not pin a release tag (the most recent minetest_game release is 5.8.x as far as I know; unverified).
- Whether the `stairs` docs warn about subname collisions between mods: none found.

## Q2. moreblocks / stairsplus (circular saw): shapes per material, node-count explosion, redesign

### Takeaway
Classic stairsplus expands each material into about 49 shapes: 7 micro, 7 panel, 10 slab, 16 slope and 9 stair variants. That multiplied node ids until servers hit Luanti's 32768-id cap. The cap was raised in the engine on 2026-01-04 to about 58982.

fluxionary's rewrite (the ContentDB package `rheo/moreblocks`) changes the model in four ways:
- it registers shapes per named shape and per shape group, instead of `register_all`;
- it names shaped nodes in the base node's own namespace;
- it adds an alias API to migrate old names;
- it moves the per-mod registrations into `stairsplus_legacy`.
Its docs say plainly that registering all shapes is not recommended "due to the 32767 node limit".

### Cited Findings
- Classic API (minetest-mods): `stairsplus:register_all(modname, subname, recipeitem, fields)` registers stair, slab, panel, microblock "and any other types of nodes to be added in the future", plus the circular saw entry. `register_stair/slab/panel/micro/slope` register one family, and the docs say "you will probably never want to use them directly". `register_custom_subset(subset, ...)` takes a table of `{type, suffix}` pairs. — [minetest-mods/moreblocks stairsplus/API.md](https://raw.githubusercontent.com/minetest-mods/moreblocks/master/stairsplus/API.md)
- The documented subset table lists 49 `{type, suffix}` entries:
  - micro: `""`, `_1`, `_2`, `_4`, `_12`, `_14`, `_15`;
  - panel: the same 7 suffixes;
  - slab: `""`, `_quarter`, `_three_quarter`, `_1`, `_2`, `_14`, `_15`, `_two_sides`, `_three_sides`, `_three_sides_u`;
  - slope: 16, including `_half`, `_half_raised`, `_inner*`, `_outer*`, `_cut*`;
  - stair: `""`, `_half`, `_right_half`, `_inner`, `_outer`, `_alt`, `_alt_1`, `_alt_2`, `_alt_4`.
  — [minetest-mods stairsplus/API.md](https://raw.githubusercontent.com/minetest-mods/moreblocks/master/stairsplus/API.md). The fork's ContentDB page confirms "the creation of 49 new shapes for registered nodes" — [ContentDB rheo/moreblocks](https://content.luanti.org/packages/rheo/moreblocks/)
- Numeric suffixes (`_1`, `_2`, `_4`, `_12`, `_14`, `_15`) encode thickness in sixteenths of a node. That is my reading of the naming, unverified in the docs. The rewrite's slab name `"slab_%s_8"` (half = 8/16) is consistent with it — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Fork rationale: "designed to reduce the number of registered nodes, to avoid the node ID limit". Its components:
  - `stairsplus_legacy`: "stairsplus registrations for various mods which were formerly done automatically as part of moreblocks";
  - a replacement `stairs` mod that "overrides minetest_game's stairs mod to use stairsplus behind the scenes";
  - `invsaw`, which "needed to be fully rewritten to be compatible w/ their modifications to the stairsplus API";
  - a 2023-02-01 release that introduced a "legacy" mode, on by default.
  Fork added to ContentDB 2023-02-02, latest release 2025-01-26, source github.com/fluxionary/minetest-moreblocks. — [ContentDB rheo/moreblocks](https://content.luanti.org/packages/rheo/moreblocks/)
- Rewrite API (fluxionary), shapes as data:
  - `stairsplus.api.register_shape(name, def)` takes these fields:
    - `name_format` (e.g. `"slab_%s_8"`) and `aliases` (e.g. `{"slab_%s"}`);
    - `description` with an `@1` placeholder (e.g. `"@1 1/2 Slab"`);
    - `shape_groups` (e.g. `{slab = 1, legacy = 1}`);
    - `eighths`, the material volume in 1..8. Complementary shapes should sum to the combined form;
    - `drawtype`, plus `node_box` or `mesh`, with optional `collision_box`/`selection_box`.
  - `register_shape_group(group, shapes)` declares named groups. `shapes_by_group` and `registered_shapes` are read-only lookup tables.
  — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Rewrite API, per-material registration:
  - `register_single(node, shape, [overrides], [meta])`. Registering an existing shape "will not override anything". It defines `micro_8` first if missing.
  - `register_all(node, …)`, with the warning "we do not recommend using this, due to the 32767 node limit".
  - `register_shapes`, `register_group`, `register_groups`.
  - Lookups: `format_name(node, shape)`, `get_shapes(node)`, `get_node_of_shaped_node`, `get_shape_of_shaped_node`.
  - Example: `get_schema_recipe_item("default:stone", "slope 3")` returns `"default:slope_stone 3"`. Shaped nodes therefore live in the base node's mod namespace.
  — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Overrides are gated:
  - `overrides` may change inherited properties.
  - Changing groups, drawtype or paramtype2 needs the matching `meta` flag: `allow_override_groups`, `allow_override_drawtype`, `allow_override_paramtype2`. Without the flag, those overrides are ignored.
  - `ignore_type`, `ignore_drawtype` and `ignore_paramtype2` skip the base-node compatibility checks.
  - `align_style` is `node`/`user`/`world`, default from the `stairsplus.default_align_style` setting (`"user"`).
  — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Groups are transformed by default, like names: `wood` becomes `micro_wood_8`. This keeps shaped nodes out of `group:wood` recipes. Exceptions are registered per group:
  - `register_passthrough_group` copies the group unchanged (e.g. `cracky`);
  - `register_scaling_group` scales the value by eighths (e.g. `slippery`);
  - `register_ignore_group` drops it (e.g. `attached_node`).
  — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Crafts are also templated:
  - `register_craft_schema` takes recipes written over bare shapes (`"panel_8 6"`), expanded per material "once all mods have loaded". Only shaped and shapeless recipes are supported.
  - `register_crafts_for_shapes` scales cooking and fuel times. The docs call it "an error to try to register a cooking recipe for nodes with mis-matched shapes".
  — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Migration: `register_alias_*` (`_single`/`_all`/`_shapes`/`_group`/`_groups`) maps an old node's shapes to a new node. `register_alias_force_*` handles old shapes that already exist and removes them "from internal data structures". The legacy `stairsplus:register_*` functions (modname, subname, recipeitem, fields) are kept. `stairsplus.compat.override_stairs` replaces `stairs`-mod nodes. — [fluxionary stairsplus/API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md)
- Engine limit:
  - `content_t` is `u16`.
  - `MAX_REGISTERED_CONTENT = CONTENT_MAX - CONTENT_MAX / 10`, with `CONTENT_MAX = UINT16_MAX`, which gives 58982 on current master. The headroom is for "dummy node IDs… created when a MapBlock containing unknown node names is loaded from disk".
  - When ids run out, `NodeDefManager` logs "Absolute limit reached" and returns `CONTENT_IGNORE`. The node is not registered.
  — [luanti src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h); nodedef.cpp `allocateId`, read at master via raw.githubusercontent.com
- The limit was raised by PR #16804 "Raise MAX_REGISTERED_CONTENT", merged 2026-01-04. It fixes issue #6101 "Allow registering more than 32768 nodes", so the old cap was 32768. Its test registered 34210 dummy nodes. The author notes "the creative inventory will be kinda laggy and you also can't take items from the last few pages". — [luanti PR #16804](https://github.com/luanti-org/luanti/pull/16804)
- Historical context: an early Minetest commit set `MAX_REGISTERED_CONTENT 0xfff` (4095) with the same dummy-id rationale. — [old commit mirror](https://code.moparisthebest.com/moparisthebest/minetest/commit/112dbba7c4d38bf780e4e2f05bdff106b52ce2f9) (mirror, not the canonical repository)

### Inferences
- Order of magnitude: 49 shapes per material means 100 materials cost about 4,900 ids. Several mods calling `register_all` on many materials (technic, wool, farming…) can plausibly approach 32k. That is why `stairsplus_legacy` and opt-in shape groups appear. The redesign trades "everything for every material" for "named shape groups that a server or mod picks".
- The rewrite is the closest analogue to "named shape profiles":
  - shapes are first-class data (`register_shape`, with geometry, volume and a name pattern);
  - materials opt in per shape or per group;
  - inheritance from the base node is automatic, with explicit per-field override gates and explicit group-propagation rules.
- Lessons for a RON pack:
  - make shape profiles first-class;
  - make the material × shape product opt-in, never "all";
  - define which component or group propagates from material to shaped member, and how (copy, scale by volume, drop, rename);
  - keep a reverse lookup from shaped member to (material, shape).

### Gaps
- The exact list of shape groups the fork registers by default per material, and its settings for limiting node count, are in `settingtypes.txt` and the code. I did not read them.
- Whether an edit to the base node's definition after `register_single` propagates to existing shapes is not documented on the API page.
- Which Luanti release first ships the raised limit: the PR page does not name one.
- I found no primary-source complaint thread with numbers on servers hitting the limit. The ContentDB statement is the documented rationale. Forum threads were not consulted.

## Q3. Luanti nodeboxes, facedir, override_item and load order as shape-sharing tools

### Takeaway
Luanti has no shape registry and no inheritance. A "shape" is just a `node_box` table copied into each node definition, usually by a Lua helper. Rotation is shared through `paramtype2`, and post-hoc changes go through `override_item` at load time, ordered by `depends`.

### Cited Findings
- Node box types are `regular` (the default cube), `fixed`, `leveled`, `wallmounted` and `connected`. Collision and selection boxes are defined using node boxes and should stay within [-1.45, 1.45]. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `leveled` derives the top-face height from `param2` (height = param2/64, range 0..127). `connected` boxes depend on neighbours. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `override_item` (with `del_fields`), `register_alias`/`register_alias_force`, `unregister_item`, `depends`/`optional_depends` and `register_on_mods_loaded`: see Q1 citations. — [core namespace](https://api.luanti.org/core-namespace-reference/); [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- The `palette` field and the colour `paramtype2` variants let one node id carry up to 256 colours in `param2` (fewer when combined with rotation). — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

### Inferences
- Luanti offers two orthogonal ways to avoid ids:
  - per-instance state in `param2` (rotation, top/bottom, level, colour);
  - code-side templating for the "material x shape" product, one id per product member.
- "One shape x many materials" is never one node with a material parameter. Every pair is its own node.
- `override_item` is the only single-member override path. It is only safe through `depends`, so overriding a generated member requires knowing the generating mod's name pattern.

### Gaps
- No official guidance found on sharing nodebox tables across mods, beyond mods exposing helper functions.

## Q4. Prototype and inheritance data formats: Factorio and Starbound

### Takeaway
Neither Factorio nor Starbound has data-level inheritance with an abstract parent.
- Factorio's "inheritance" is a schema hierarchy, with abstract C++ types like `EntityWithHealthPrototype`. Variants are made by Lua code at load time: deep-copy a concrete prototype, rename it, `data:extend` it. Generated families come from loops in later data rounds, such as the base mod's barrel recipes in `data-updates.lua`, gated per fluid by `auto_barrel`.
- Starbound replaced its early `__merge` in-file merge with RFC 6902-style `.patch` files. These change a single asset in place, and nothing generates families.

### Cited Findings
- Factorio load order: dependency-chain depth first (shorter chains load first), ties broken by the natural sort of mod names. Data stage: `data.lua`, then `data-updates.lua`, then `data-final-fixes.lua`, each run for every mod as a separate "round", so later rounds can change earlier prototypes.
  - "Missing properties will either fall back to a default value or give an error"; "Extra properties that the game isn't looking for are ignored".
  - "The game records which mod changed which prototype".
  - Migrations (JSON for prototype renames, then Lua) run once per save.
  — [Factorio Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html)
- Copy-then-extend idiom:
  - `table.deepcopy(data.raw["armor"]["heavy-armor"])`, then set a new `name`, change fields, and `data:extend{...}`.
  - `data.raw` is indexed `[type][name]` and "only exists during the data loading stage".
  - Create prototypes early in `data.lua`, because later ones "may miss steps", e.g. barrel recipes generated in `data-updates.lua`.
  - Edit others' prototypes in `data-final-fixes.lua`.
  — [Factorio wiki, Modding tutorial](https://wiki.factorio.com/Tutorial:Modding_tutorial/Gangsir)
- `FluidPrototype.auto_barrel` (default true): "Whether the fluid should be included in the barrel recipes automatically generated by the base mod… not read by the game engine itself, but the base mod's data-updates.lua file". Docs version 2.1.28. — [FluidPrototype](https://lua-api.factorio.com/latest/prototypes/FluidPrototype.html)
- The schema hierarchy is documentation and type-level only: `EntityWithHealthPrototype` is marked "abstract", described as "Abstract base of all entities with health in the game", and inherits from `EntityPrototype` « `Prototype` « `PrototypeBase`. — [EntityWithHealthPrototype](https://lua-api.factorio.com/latest/prototypes/EntityWithHealthPrototype.html)
- Starbound patches: a file with the same name as the asset plus `.patch`, in a mirrored directory. It holds a list of `{op, path, value|from}` objects with ops add/remove/replace/test/move/copy. Paths look like `/groups/2`, and `/groups/-` appends. `test` "Aborts the patch if the specified path does not match the given value". — [Starbounder, Basic Property Modification](https://starbounder.org/Modding:Basic_Property_Modification)
- Starbound extensions beyond RFC 6902, from community sources and unverified against the game code:
  - an `"inverse": true` flag on `test`;
  - nested arrays (batches), so a failed test aborts only its own batch.
  — [Kawa's JSON Lab](https://helmet.kafuka.org/sbmods/json/) (community)
- `__merge` was an earlier Starbound in-file merge (beta "Angry Koala") and no longer works; `.patch` replaced it. Modders complained that `__merge` "performs silent overwrite if omitted accidentally". — [Starbounder Modding:Merge](https://starbounder.org/Modding:Merge); [Playstarbound blog thread "Changing JSON Merging"](https://community.playstarbound.com/threads/june-25-changing-json-merging.81014/) (community discussion of a developer post)

### Inferences
- Factorio's flags such as `auto_barrel` are a useful pattern: the generator lives in one place (base `data-updates.lua`), and each input member carries an opt-out flag. In RON terms this is a component on the material that controls whether a family member is generated.
- Factorio's three rounds solve "mod B adds a material after mod A's generator ran". Generators run in a later round over everything registered so far. For a pack loader, template expansion must therefore run after all packs' base definitions are merged, not per pack in load order.
- Starbound's history shows that implicit merge semantics (`__merge`) were replaced by explicit, testable operations. That argues for explicit override operations, or full-file replacement keyed by stable id, rather than implicit deep-merge.
- The pitfalls are deep-copy-based and order-based in both ecosystems:
  - Factorio: a prototype created in a later round misses earlier generators; Lua references are aliased unless deep-copied.
  - Starbound: path errors and failed tests only show up in the log.

### Gaps
- I did not verify that Factorio has no built-in data-level "parent" or abstract-instance mechanism beyond the doc's "abstract" types. None appeared in the pages read, so the absence is likely but not proven.
- Starbound inverse test and batch syntax: not verified on an official or wiki page, community only.

## Q5. Voxel engine plugins: Zylann's Godot Voxel Tools

### Takeaway
Voxel Tools' experimental `VoxelBlockyTypeLibrary` is a typed "block type + attributes" system:
- a `VoxelBlockyType` declares attributes (`Axis`, `Direction`, `Rotation`, values 0-255);
- the library bakes one model id per combination of attribute values;
- each variant is named `type[attr=value,…]`.
Rotations are generated from a single authored model. Numerical ids are per-world, and names are the stable identity.

### Cited Findings
- `VoxelBlockyLibrary` is "a simple list of models, where the index in the list corresponds to the ID to use in voxel data". `VoxelBlockyTypeLibrary` is experimental and "closer to what you would call a 'block type' in a game". — [Voxel Tools docs, Blocky terrain](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/)
- Attributes include `VoxelBlockyAttributeAxis`, `VoxelBlockyAttributeDirection` and `VoxelBlockyAttributeRotation`, with values limited to 0-255. The inspector lists "a list of models for every combination of states". Rotation variants "are generated automatically" from the model authored in the default rotation, and are not shown in the inspector. Rotation has the highest variant count. — [Blocky terrain](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/)
- Variant identity is `<type_name>[attribute1=value,...]`, e.g. `button[direction=up,pressed=yes]`. Ids are "automatically generated based on all the combinations of all attributes". "Numerical IDs are only unique within a specific world" and are "not portable". Renaming a type or attribute makes "effectively… a different voxel". Lookups: `get_model_index_with_attributes()`, `get_model_index_single_attribute()`, `get_model_index_default()`. — [Blocky terrain](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/)
- With 16-bit voxel data, a library can hold up to 65,536 models. The type library "may have bugs, missing parts and may change over time". — [Blocky terrain](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/)

### Inferences
- Voxel Tools solves "one type x many states" (Minecraft blockstate style), not "material x shape". Each material-shape pair would still be its own type.
- Its naming scheme, a canonical string built from type plus sorted attribute=value pairs, is a stable key format for generated members. Ids are then mapped per world, which matches the target game's rule that a world id is never reused.

### Gaps
- The `VoxelBlockyAttributeCustom` class and the exact rule for adding types to an existing world's id map are not documented on the page read.
- Unity voxel assets: not researched within the call budget. Nothing verified.

## Q6. Across all: name stability, single-member overrides, failure modes

### Takeaway
Every system surveyed keys generated members by a deterministic string built from (shape keyword, material subname) or (type, attributes), and maps ids per world. Overrides of one member happen after generation, by name: `override_item`, editing `data.raw` in `data-final-fixes`, a `.patch` file, or gated `overrides`/`meta` in the stairsplus rewrite.

The documented failure modes are:
- id-space exhaustion from Cartesian products (Luanti 32768, Voxel Tools 65,536);
- renames that need aliases or migrations;
- order-dependence, where a generator misses later materials;
- groups or tags leaking from material to shape (stairsplus renames groups by default to stop `group:wood` recipes accepting slabs);
- silent merge semantics (Starbound `__merge`).

### Cited Findings
- Name stability through fixed patterns plus explicit aliases on rename: `stairs:*_<subname>` with the pinewood aliases — [MTG init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua). The stairsplus `name_format` and `aliases` per shape, and the `register_alias_*`/`register_alias_force_*` family — [fluxionary API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md). Voxel Tools `type[attr=value]` naming — [Blocky terrain](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/). Factorio JSON migrations for prototype renames — [Data Lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html).
- Single-member override paths:
  - Luanti `override_item` at load time — [core namespace](https://api.luanti.org/core-namespace-reference/);
  - stairsplus `overrides` plus `allow_override_*` flags — [fluxionary API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md);
  - Factorio `data-final-fixes.lua` edits of `data.raw` — [Factorio wiki tutorial](https://wiki.factorio.com/Tutorial:Modding_tutorial/Gangsir);
  - Starbound `.patch` — [Starbounder](https://starbounder.org/Modding:Basic_Property_Modification).
- Id exhaustion: Luanti's "Absolute limit reached" returns `CONTENT_IGNORE` — [mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h), [PR #16804](https://github.com/luanti-org/luanti/pull/16804); the stairsplus warning about `register_all` — [fluxionary API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md); Voxel Tools' variant explosion warning — [Blocky terrain](https://voxel-tools.readthedocs.io/en/latest/blocky_terrain/).
- Group or tag leakage: stairsplus renames groups by default, with passthrough, scaling and ignore lists — [fluxionary API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md). MTG stairs instead copies groups verbatim and adds `stair`/`slab` — [MTG init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua).
- Order-dependence: Factorio's advice to create prototypes early so later generators (barrels) see them — [Factorio wiki tutorial](https://wiki.factorio.com/Tutorial:Modding_tutorial/Gangsir). Stairsplus craft schemas expand "once all mods have loaded" — [fluxionary API.md](https://github.com/fluxionary/minetest-moreblocks/blob/master/stairsplus/API.md).
- Representation migration: MTG's hidden `_upside_down` nodes and a replace ABM, used when upside-down moved from separate nodes into `param2` — [MTG init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/stairs/init.lua).

### Inferences (mapping to the four options for the RON packs)
- **Load-time template expansion** is what all Luanti mods and Factorio's barrels do. It is compact, but the expanded members exist only in memory. It needs:
  - a stable naming rule;
  - a reverse lookup;
  - an explicit post-expansion override hook;
  - expansion after all packs are merged.
  Content-hash and id-assignment tooling must see the expanded set.
- **An offline generator with checked-in files** is not used by any surveyed system. It would make each member reviewable and individually overridable (ordinary per-file override), at the cost of drift between the template and the generated files. A `--check` mode would be needed, as the repo already does for codemap and config templates.
- **Inheritance (`parent:`)** exists as data only in Factorio's schema docs, where abstract means a type and not an instance. Ecosystems that let mods copy and modify (Factorio deepcopy, Starbound `__merge`) moved toward explicit copy or explicit patch ops. `__merge`'s silent-overwrite complaint is the documented pitfall of implicit merge.
- **Named shape profiles** match the stairsplus rewrite's `register_shape` / shape groups:
  - shape geometry and volume (`eighths`) defined once;
  - materials opt in per profile or group;
  - explicit propagation rules for groups/components;
  - aliases per profile.
  This is the most battle-tested design among the sources, and it was adopted specifically because "all shapes for all materials" exhausted the id space.
- Keeping orientation and top/bottom placement in per-cell state, as Luanti does with `param2` and Voxel Tools with its attributes, rather than in separate ids, is what keeps the product size tolerable. MTG uses 4 ids per material, not 4 x 24.

### Gaps
- No primary source found that quantifies real-world server id usage from moreblocks before the fork.
- Luanti forum complaint threads were not consulted (community material, outside the budget).
