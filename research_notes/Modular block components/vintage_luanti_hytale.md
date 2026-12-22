# Block definition models in Vintage Story, Luanti and Hytale (data plus composable behaviour)

Scope: how each engine defines blocks as data, composes behaviour onto them, represents per-state differences, lets mods extend blocks, handles unknown or renamed content, and keeps hot paths fast. Status as of December 2026. All three were checked against primary sources where they exist (VS wiki and apidocs, Luanti API docs and engine source on `master`, Hytale official news). Hytale block internals come almost entirely from community sites, and each such claim is marked. No code or assets were copied.

## Vintage Story: block JSON, variants, behaviours, patches, remapping

### Takeaway
A Vintage Story block is one JSON asset that expands at load into one block (one numeric id) per variant combination. That is the cartesian product of `variantgroups`, trimmed by `skipVariants`/`allowedVariants`. Behaviour is layered in three ways: a single C# `class`, a list of reusable `behaviors` (name + properties) with an explicit chain-of-responsibility protocol (`EnumHandling`), and a block-entity `entityClass` plus `entityBehaviors` for per-position data and ticking. Composition is authoring-friendly. The variant product is the scaling weak point: modders report tens of thousands of ids, gigabytes of RAM and multi-minute loads, and the common advice is to move dynamic data out of variants into block entities or attributes.

### Cited Findings
**Definition model (JSON properties)**
- A block JSON has `code` ("A unique identifier for the block", domain prefixed automatically) and `enabled` (default true, "Can be used to temporarily remove the block"). — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `class` (default `"Block"`): "The block class can add special functionalities for the block". `entityClass`: "The block entity class is able to tick and to store extra data". `behaviors`: "A behavior adds custom abilities such as falling block". `entityBehaviors`: "An entity behavior adds custom abilities to an entity assigned to a block". — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `attributes` hold free-form custom data that code reads: "Custom Attributes associated with this item… Values placed here are final and cannot be modified." — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Rendering and physics are flat fields on the block: `drawtype` (default `cube`, `json` for custom models), `renderpass`, per-side `sideSolid`/`sideOpaque`/`sideAo`/`sideEmitAo`, `lightAbsorption`, `lightHsv` (3-byte array), `randomDrawOffset`, `randomizeRotations`, `replaceable` (0–9999), `resistance` (seconds to break), `drops` (absent means it drops itself). `blockmaterial`: "Materials are hardcoded and currently only used to determine mining speed". — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties) (the page is flagged "outdated" and points to the newer JSON Reference)

**Behaviours (composition)**
- Behaviours are declared in a top-level `behaviors` array. Each entry has a `name` and optional `properties`. Block-entity behaviours go in a separate `entityBehaviors` field, "used less often". — [VS wiki, Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- The behaviour catalogue as of 1.18.14 (page marked outdated, last edited 21 Nov 2024), with their property names:
  - placement and orientation: `HorizontalOrientable`, `HorizontalUpDownOrientable`, `NWOrientable`, `OmniRotatable` (rotateH, rotateV, rotateV4, rotateSides, facing, dropChance), `Pillar` (invertedPlacement), `WrenchOrientable`, `SneakPlacing`, `Slab`;
  - attachment and stability: `HorizontalAttachable`, `OmniAttachable`, `CanAttach`, `Unstable` (attachedToFaces, attachmentAreas), `UnstableFalling` (attachableFaces, fallSideways, fallSidewaysChance, impactDamageMul…), `BreakIfFloating`, `Decor` (sides, sidedVariants, thickness…), `Ladder`;
  - interaction: `Door`, `Lockable`, `Container`, `ExchangeOnInteract` (exchangeStates), `Harvestable` (harvestTime, harvestedStack, harvestedBlockCode), `RightClickPickup`, `CollectFrom`, `BlockEntityInteract`;
  - fire and heat: `CanIgnite`, `Ignitable`, `HeatSource` (heatStrength), `Steaming`;
  - world processes: `FiniteSpreadingLiquid` (spreadDelay, collidesWith…), `Pumpkin` (vine growth), `MyceliumHost`, `RainDrip`;
  - other: `Multiblock` (sizex/y/z, cposition), `Reinforcable`, `RopeTieable`, `PushEventOnBlockBroken`, `Unplaceable`, `NoParticles`, `DropNotSnowCovered`, `BreakSnowFirst`.

  — [VS wiki, Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- HorizontalOrientable picks one orientation *variant* of the block at placement: orientation is a variant group (e.g. `side`/`horizontalorientation`; OmniRotatable requires `rot`), not a runtime field. — [VS wiki, HorizontalOrientable behavior](https://wiki.vintagestory.at/index.php/Modding:HorizontalOrientable_behavior); [apidocs JSON docs, BlockBehaviorHorizontalOrientable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.BlockBehaviorHorizontalOrientable.html)
- `Unstable` "only allows a block to exist if it is attached to another block", default attachedToFaces = down. `UnstableFalling` spawns an `EntityBlockFalling` when the block has air below. — [apidocs, BlockBehaviorUnstable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.BlockBehaviorUnstable.html); [apidocs, BlockBehaviorUnstableFalling](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.BlockBehaviorUnstableFalling.html)
- Behaviour chaining protocol (`EnumHandling`):
  - `PassThrough` (0): "run default and subsequent behaviors… ignore return values";
  - `Handled` (1): "run default and subsequent… use return values";
  - `PreventDefault` (2): "Do not execute the default behavior, but let subsequent behaviors… still execute";
  - `PreventSubsequent` (3): "Do not execute default behavior and do not let subsequent behaviors… execute".

  — [apidocs, EnumHandling](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.EnumHandling.html)

**Variants become separate blocks**
- "Each state will result in a new object, with the state ID being added onto the end of the item's code." Seashells give 7 types × 6 colours = 42 objects, each with the code `seashell-{type}-{color}`. — [VS wiki, Variants](https://wiki.vintagestory.at/Modding:Variants)
- Combine modes:
  - `Multiply` (default, full cartesian product, "the mode used by every variant group in vanilla");
  - `SelectiveMultiply` with `onVariant`;
  - `Add`, which creates separate variants.

  — [VS wiki, Variants](https://wiki.vintagestory.at/Modding:Variants); [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing)
- `loadFromProperties` pulls states from shared world-property files (e.g. `block/rock`), so one list of rock or wood types feeds many blocks. — [VS wiki, Variants](https://wiki.vintagestory.at/Modding:Variants)
- `skipVariants` is applied before `allowedVariants` and wins on conflict. Patterns support `*` or regex prefixed with `@` and must match the whole resolved code. — [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing). The Variants page contradicts itself on whether wildcards are allowed in these lists. — [VS wiki, Variants](https://wiki.vintagestory.at/Modding:Variants)
- How per-variant values are written:
  - any property suffixed `ByType` becomes a dictionary keyed by code patterns; "only the first matching one will be used" (`RegistryObjectType.solveByType`);
  - `{group}` placeholders are substituted per variant (`RegistryObject.FillPlaceHolder`), but not inside dictionary keys.

  — [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing)
- The wiki warns that game updates can silently expand wildcards in recipes, patches or ByType lists to new vanilla states. — [VS wiki, Variants](https://wiki.vintagestory.at/Modding:Variants)

**Scale problems from variants (community evidence)**
- 2022 forum: a modder's two complex blocks (each >200 lines of shapes and boxes) pushed savegame load to ~5 minutes, then stopped the save from loading at all. A community member called using variantgroups for dynamic data "very bad practice": "avalanche-like growth of id, an increase loading a world and a constant consumption of memory for each combination". His advice: "Use C# and BlockEntity for this". No developer replied. — [VS forum thread 6495](https://www.vintagestory.at/forums/topic/6495-custom-block-with-many-shapes-and-collision-boxes-causes-game-not-to-load)
- Primitive Survival's "Better Stairs" at one point contributed "over 20,000 blocks just for the stairs", and "this effect cascades out of control when in larger modpacks" because each new wood or stone type adds stair variants. A user test of the removal mod measured 5571 MB → 4695 MB ("a reduction of 876MB"). Mod for 1.20.4, Feb 2025; user-reported, not official. — [VS ModDB, Removes Ram-Intensive 'Better Stairs'](https://mods.vintagestory.at/show/mod/20052)
- The Attribute Rendering Library (supports 1.22.0–1.22.7) claims:
  - vanilla variant groups create "thousands of item IDs (1 item ID per variant)";
  - each ID "creates new instance which affects RAM a lot";
  - loading can "take up to 20-30 minutes";
  - the library can "cut thousands of item IDs down into just 1-4 IDs per item" through an attribute-based variant system, partly via Harmony patches.

  These are unbenchmarked author claims. — [VS ModDB, Attribute Rendering Library](https://mods.vintagestory.at/attributerenderinglibrary)

**Mod extension: JSON patching**
- Patches live in `assets/<domain>/patches`. The syntax is "based on rfc6902", with `add`, `addmerge` (1.19.4+, merges into existing objects and appends to arrays; "safer and should generally be used instead of add"), `addeach`, `remove`, `replace`, `move` and `copy`. Targets use `domain:path`. An optional `"side": "server"` makes clients skip server-only patches. A block can be disabled by patching `/enabled` to false. Verified for 1.21.6. — [VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- Pain points, from the same page:
  - mods patching the same asset can overwrite each other;
  - "Patching the patches does not work";
  - the page recommends a third-party Compatibility Library for conflicts;
  - for patches that apply but have no effect, "official debugging or logging tools for this sort of problem currently do not exist".

  — [VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)

**Unknown or renamed content**
- The engine gives each block and item a "per-world unique number" and stores the code↔id table in the savegame. Numbers are assigned at load and never removed from the table. A removed or renamed mod object becomes an "unknown" item or block because the old mapping is still stored. Verified for 1.19.8. — [VS wiki, The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- Repair tools, from the same page:
  - `/bir` and `/iir` remap commands, e.g. pointing an old code at a new one, which takes effect after a world reload;
  - modders can ship an entry in `assets/game/config/remaps.json` via a patch, and players then get a "remapping required" dialog.

  — [VS wiki, The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- Two old codes cannot be merged into one: "all ids must be unique", and the game "was not designed to handle multiple ids for the same block or item". — [VS wiki, The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- Forum reports (community) say blocks of a removed mod show as white "?" blocks that players can break. — [search summary of VS forum topics 21857 / 6239](https://www.vintagestory.at/forums/topic/21857-missing-block-ids-one-day/)

### Inferences
- VS shows both sides of "one id per state". Every behaviour and renderer can read static per-variant data with no runtime lookup, which favours precomputation. The cost is that the id count is the product of every axis, so axes that carry dynamic or high-cardinality data (growth stage × wood type × orientation × snow cover…) blow up RAM and load time. Our design should cap the per-block state product at validation time and push high-cardinality or dynamic data into per-position components (our equivalent of block entities).
- `EnumHandling` is a clean precedent for ordered, composable behaviour hooks with explicit short-circuiting. In a Rust model, typed components could be resolved at load into a small, fixed dispatch order per hook rather than a dynamic chain, keeping VS's semantics without virtual calls per behaviour.
- VS ties orientation to variant codes: behaviours read and write a named variant group. That forces naming conventions (`side`, `rot`). A typed "facing" component on the state is the safer equivalent.
- Patch fragility (silent no-op patches, no patch-of-patch, wildcard expansion on update) argues for typed overrides validated against a schema, with load-time errors when an override targets nothing.
- The VS remap model (persisted code↔id table, explicit `remaps.json`, ids unique, no merge) is close to our "world id never reused" rule. VS has no merge path; we could deliberately allow many-old → one-new remaps, since the old ids simply stop being produced.

### Gaps
- The exact vanilla code of placed logs (e.g. `log-placed-oak-ud`) could not be confirmed. The wiki Oak log page lists no codes. Only the general pattern `base-state1-state2` is verified.
- No official figure for the total vanilla block-id count or any hard block-id ceiling.
- No primary source found on VS chunk storage (palette and id width) or on how blocks are looked up per id at runtime (array vs dictionary). The vsapi source at a release tag was not read.
- Server vs client split of behaviours (which hooks run where) is not documented on the fetched pages.
- Developer statements (as opposed to community ones) on variant scaling were not found.

## Luanti (formerly Minetest): register_node, param2, groups, callbacks, ABM/LBM

### Takeaway
A Luanti node is a Lua table registered under a string name at load time. The engine stores each map node as 4 bytes: a 16-bit content id plus two 8-bit params. Per-state variation is squeezed into `param2`, interpreted through `paramtype2` (facedir, 4dir, wallmounted, colour palettes, levels…). Larger state changes are expressed as separate node names that callbacks swap between. Behaviour is composed three ways: Lua callbacks on the definition, numeric "groups" that both the engine and mods query (a lightweight tag/component system), and global ABMs (random sampling) and LBMs (on block activation). The model is very flexible but stringly typed. ABMs cost scales with loaded world, not activity, which our ADR 0029 forbids.

### Cited Findings
**Node data and param budget**
- The engine `MapNode` is `{ u16 param0; u8 param1; u8 param2 }` aligned to u32 (4 bytes; the size is inferred from the fields), with `typedef u16 content_t`. — [luanti master, src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)
- `MAX_REGISTERED_CONTENT = CONTENT_MAX - CONTENT_MAX / 10` (≈58,982 on current master), "somewhat lower than the maximum content_t value, so that there is enough room for dummy node IDs… created when a MapBlock containing unknown node names is loaded from disk". Fixed ids: `CONTENT_UNKNOWN` 125, `CONTENT_AIR` 126, `CONTENT_IGNORE` 127. Older snapshots used 0x7fff and earlier 0xfff, so the limit has grown over time. — [luanti master, src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h); [older mapnode.h snapshot](https://gogs.librecmc.org/OWEALs/minetest/raw/d4ccc8de7924091e004109abd92fa0f6e7124f0c/src/mapnode.h)
- `param1`/`param2` are 8-bit. When a paramtype is not `"none"` the engine reserves the field. `paramtype = "light"` stores light with and without sun in 4-bit halves. — [Luanti API, Nodes](https://api.luanti.org/nodes/)
- `paramtype2` values and their bit budgets:
  - flowingliquid: level in bits 0–2, bit 3 means flowing down;
  - wallmounted: 0–7;
  - facedir: 0–23, i.e. 24 rotations, axis = facedir/4, rotation = facedir%4;
  - 4dir: 0–3;
  - leveled: 0–127;
  - degrotate: 0–239, ×1.5°;
  - meshoptions: shape bits 0–2 plus modifier bits;
  - color: 8-bit palette index into 256 pixels;
  - colorfacedir: 3 colour bits + 5 facedir bits;
  - color4dir: 6 + 2;
  - colorwallmounted: 5 + 3;
  - colordegrotate: 3 + 5;
  - glasslikeliquidlevel: 6 level bits + 2 connection flags;
  - none: free for mods.

  — [Luanti API, Nodes](https://api.luanti.org/nodes/)
- There are 18 drawtypes (normal, liquid, flowingliquid, glasslike, allfaces, plantlike, nodebox, mesh, plantlike_rooted, `*_optional` variants switched by client settings…). There are 5 node_box types (regular, fixed, leveled, wallmounted, connected with per-side `connect_*`/`disconnected_*` boxes). — [Luanti API, Nodes](https://api.luanti.org/nodes/)
- On disk, a MapBlock stores `content_width` (1 or 2 bytes per id) and a per-block `NameIdMapping nimap; // node ids in this block`. Persisted ids are therefore block-local and translated through names on load. — [Luanti docs, Basic data structures](https://docs.luanti.org/for-engine-devs/basic-data-structures/)
- In the engine, "the node's type is stored in the node itself", param1 holds lighting and param2 holds rotation/colour. Extra data goes into node metadata. — [Luanti docs, Basic data structures](https://docs.luanti.org/for-engine-devs/basic-data-structures/)

**Callbacks (behaviour on the definition)**
- Node definition callbacks:
  - `on_construct` / `on_destruct` / `after_destruct`, none of them called for bulk placement (schematics, VoxelManip);
  - `on_flood`, `preserve_metadata`, `after_place_node`, `after_dig_node`, `can_dig`, `on_punch`, `on_rightclick`, `on_dig`;
  - `on_timer` (return true to repeat), `on_receive_fields`, `on_blast`;
  - metadata inventory `allow_*` and `on_*` hooks.

  `on_place` and `on_use` live on the item definition. — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)
- `set_node` deletes existing metadata. `swap_node` "keeps the metadata intact and will not run con-/destructor callbacks". This is the standard way to change state by swapping node names, e.g. open and closed doors. `bulk_set_node` calls node callbacks; VoxelManip writes do not. — [Luanti API, core namespace](https://api.luanti.org/core-namespace-reference/)
- Flat physical and gameplay fields include `walkable`, `buildable_to`, `floodable`, `liquidtype` + `liquid_alternative_source/flowing`, `liquid_viscosity/range/renewable`, `light_source`, `drop` (rarity/tool filters), `node_box`/`selection_box`/`collision_box`, `connects_to`, `place_param2`, `palette`, and the legacy fields `legacy_wallmounted`/`legacy_facedir_simple` for maps from before January 2012. — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)

**Groups as a lightweight component system**
- Groups map names to integer ratings in [-32767, 32767], missing = 0. They let "the engine and mods" interact with items without knowing what they are. Recipes accept `group:<name>`, and comma lists mean all of the groups. — [Luanti lua_api.md (master)](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Groups carry behaviour in three ways:
  - dig groups (`crumbly`, `cracky`, `snappy`, `choppy`, `fleshy`, `explody`, `oddly_breakable_by_hand`, ratings 1–3) drive tool and dig times;
  - special groups give engine behaviour: `falling_node` (falls without support), `attached_node` (1–4 select the attachment direction), `level`, `disable_jump`, `slippery`, `bouncy`, `connect_to_raillike`;
  - `not_in_creative_inventory` has no engine meaning.

  Queried with `core.get_item_group`. — [Luanti lua_api.md (master)](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)

**Global modifiers: ABM, LBM, timers**
- ABMs "run randomly on matching nodes in active mapblocks". Fields:
  - `nodenames` (group: allowed), `neighbors`, `without_neighbors`;
  - `interval` (default 10 s) and `chance` (default 50, probability 1/chance per node per interval);
  - `min_y`/`max_y` ("Can reduce CPU usage");
  - `catch_up` (default true; reduces chance on revisit to simulate unattended time).

  — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)
- LBMs run when a mapblock is activated (not just loaded):
  - `run_at_every_load = false` runs only on blocks activated after the LBM's introduction timestamp, which is stored in world data;
  - `action` receives `dtime_s` = in-game seconds since the block was last active (5.7.0+);
  - `bulk_action` receives all positions at once (5.10.0+);
  - maps from 5.11.0 or older may lack timestamps, so a late LBM may never run.

  — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)
- Node timers run only in active mapblocks. `on_timer` received extra `node`/`timeout` args in 5.14.0. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md); [Luanti API, core namespace](https://api.luanti.org/core-namespace-reference/)

**Mod extension and content changes**
- `core.override_item(name, redefinition, del_fields)` "Overrides fields of an item registered with register_node/tool/craftitem". The item must already be defined, and the call is made at load time only. `del_fields` arrived in 5.9.0. — [Luanti API, core namespace](https://api.luanti.org/core-namespace-reference/)
- Aliases:
  - `register_alias` "Does nothing if an item named `alias` is already registered";
  - `register_alias_force` unregisters the existing item first;
  - aliases are "very useful for keeping compatibility when refactoring";
  - LBMs are the recommended tool for migrations that aliases can't express.

  — [Luanti API, core namespace](https://api.luanti.org/core-namespace-reference/); [Luanti docs, Keeping world compatibility](https://docs.luanti.org/for-creators/keeping-world-compatibility/)
- Unknown nodes:
  - an unknown node takes the place of any world node no longer registered (rendered with `unknown_node.png`, solid);
  - LBMs can target unregistered names.

  — [luanti master, src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h); [Luanti docs, nodes (search excerpt)](https://docs.luanti.org/for-players/nodes/); [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)

**Server vs client**
- Mods run only on the server, and definitions and media are sent to clients automatically. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- The client predicts some results from data: `node_placement_prediction` and `node_dig_prediction`. Defining `on_use` stops client-side punching and digging and forwards the interaction to the server. — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)

### Inferences
- Luanti's param2 is a fixed 8-bit "state budget" shared by rotation, colour and level. It is cheap (4-byte nodes, no id explosion) but forces bit-packing conventions, and combined modes trade palette size against rotations (colorfacedir has only 8 colours). Our "one id per state" moves this budget into the id space. Like VS, it then needs a validation cap rather than a bit cap.
- Groups are the closest analogue to marker components. They are untyped integers, so behaviour reads `group > 0` by convention and typos fail silently. Typed components in RON give the same composability with schema validation.
- ABMs (random sampling of every matching node in active blocks) are exactly the "cost follows loaded world" pattern that ADR 0029/INV-30 forbids. LBMs with `dtime_s` match our "catch up when loaded or observed" rule and are the better precedent. `catch_up` on ABMs is an approximation of the same idea.
- Per-mapblock name↔id tables make world files robust to registration-order changes, at the cost of a translation pass on load. Luanti also reserves dummy ids so unknown names round-trip without data loss. That is a useful property for mod removal: keep the name, show a placeholder, and write it back unchanged.

### Gaps
- Not verified from current source: whether ContentFeatures (per-id definition data) is a dense vector indexed by content id. The only evidence is an old commit titled "Change ContentFeatures array to a vector". — [commit](https://code.moparisthebest.com/moparisthebest/minetest/commit/112dbba7c4d38bf780e4e2f05bdff106b52ce2f9)
- Whether unknown nodes keep their original name and write it back unchanged on save was not confirmed in docs. The dummy-id comment suggests so.
- No primary source quantifying ABM CPU cost at scale on public servers; only the doc's `min_y`/`max_y` "Can reduce CPU usage" note.
- Client-side modding (CSM) scope was not researched.

## Hytale: BlockType assets, states, components, server-side modding

### Takeaway
Officially, Hytale (early access since January 2026, made by Hypixel Studios) is server-first. Blocks are "data assets" edited as JSON in the in-game Asset Editor. Logic comes from Java server plugins, with visual scripting planned. Clients get assets from the server and run no mod code. Everything finer-grained (BlockType fields, `State.Definitions`, block components on `ChunkStore`) comes from community docs, apparently derived from the server jar and assets. Those sources disagree in places and should be treated as unverified.

### Cited Findings
**Official**
- "All modding in Hytale is based on the host of the server or host of the game". Players should not need client mods ("we don't intend to support any client mods"). Data assets "Drive gameplay behaviour and define core content", and "Blocks, Items, NPCs, World Generation, UIs, systems, and behaviours are all driven by data and code". — [Hytale news, "Hytale Modding Strategy and Status", 20 Nov 2025, Slikey](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- The Asset Editor "Supports most asset types" with "notable limitations around NPCs, world generation, and interactions". Java server plugins are "Extremely powerful"; "Instead of text-based scripting, we will add visual scripting"; "we cannot guarantee data integrity" (back up saves). — [Hytale news, 20 Nov 2025](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- Developer Q&A (on the CurseForge blog, 26 Nov 2025, attributed to Simon and Slikey but not per answer): "The server uses and ECS which allows strong modularity already"; "When a player joins a server, they will automatically receive any missing assets"; "Only the server code will be shared, while the client will remain closed". — [CurseForge blog, Hytale FAQ](https://blog.curseforge.com/hytale-faq-answered-by-simon-and-slikey-from-hypixel-studios/)
- A Shared Source programme gives licence holders, invited to a GitHub organisation (big server creators first), access to the full server source, network protocol and all assets. The source jar is published to Maven, and branches are pushed per release with commits and author data stripped. Secondary press, page last updated 23 Jun 2026. — [The Escapist](https://www.escapistmagazine.com/news-hytale-releases-server-source-code-assets-shared-source-programme/)

**Community (unofficial, likely from server code and assets; not verified)**
- A `BlockType` asset (Java `com.hypixel.hytale.server.core.asset.type.blocktype.config.BlockType`) is a single flat schema. Its fields group as follows:
  - identity: `Id`, `Group`;
  - rendering: `DrawType` (Empty/GizmoCube/Cube/Model/CubeWithModel), `Textures`, `CustomModel`, `Opacity`, `Light`, `Tint`, `BiomeTint`;
  - physics and sound: `Material`, `HitboxType`, `MovementSettings`, sound-set ids;
  - rotation: `RandomRotation`, `VariantRotation`, `FlipType`, `RotationYawPlacementOffset`;
  - support: `Support`, `Supporting`, `MaxSupportDistance` 0–14, `SupportDropType`;
  - behaviour: `Flags.IsUsable`, `Interactions` (keys such as Primary/Secondary → interaction ids), `Bench`, `Gathering`, `PlacementSettings`, `Seats`, `Beds`, deprecated `IsDoor`;
  - state and ticking: `State`, `BlockEntity` (a holder of ECS components), `TickProcedure`, `ConnectedBlockRuleSet`.

  The runtime has numeric block ids (`world.getBlock`), lookup by string id (`BlockType.getAssetMap().get(id)`), and special `BlockType.EMPTY`/`BlockType.UNKNOWN`. — [doctale.dev, Block Types](https://doctale.dev/plugin-development/blocks/block-types/) (community site; the footer links to the ItsRiprod/doctale GitHub project)
- "The `BlockState` system was fully removed". Per-block instance data now uses `Component<ChunkStore>`, registered via `getChunkStoreRegistry().registerComponent("ns:id", …)` with codec-keyed persisted fields, looked up by position, with `BlockReplaceEvent` to carry data across replacement. The site's v3→v4 migration table maps old `chunk.getState(...)` to `BlockModule.getComponent(...)`. — [doctale.dev, Blocks overview](https://doctale.dev/plugin-development/blocks/overview/); [doctale.dev, Block components](https://doctale.dev/plugin-development/blocks/block-states/)
- Visual and interaction states are declared inside the block JSON as `State.Definitions` (e.g. "On"/"Off"), each overriding `CustomModel`, `CustomModelTexture`, `InteractionHint`, sounds, animation or particles. A `Use` interaction with `ChangeState` and a `Changes` map (with `default`) switches between them. — [Britakee Studios GitBook, Block State Changing (community, modified 9 Jan 2026)](https://britakee-studios.gitbook.io/hytale-modding-documentation/packs-content-creation/04-block-state-changing)
- Door assets list state definitions such as `OpenDoorIn`/`OpenDoorOut`/`CloseDoorIn`/`CloseDoorOut` that point at `.blockyanim` animations, and use a `"Use": "Door"` interaction. — [search summary of hytale.isaacguru.com door pages and hytale.guide](https://hytale.guide/interaction-types-schema)
- Sources disagree on file layout (BlockType inside item JSON under `Server/Item/Items` vs a `blocktype/` directory) and on state key names (`State.Definitions` vs `States`/`StateData`). — [hytalemodding.dev, Creating custom blocks](https://hytalemodding.dev/en/docs/guides/plugin/creating-block); [doctale.dev, Block Types](https://doctale.dev/plugin-development/blocks/block-types/); [skills.lc hytale-custom-blocks](https://skills.lc/MnkyArts/hytale-skills/mnkyarts-hytale-skills-skills-hytale-custom-blocks-skill-md)

### Inferences
- Hytale's apparent design splits block identity three ways: a flat, typed BlockType schema (static data), named state definitions as partial overrides of that schema (static per-state data, likely each with its own runtime type and id), and ECS components on a chunk store for dynamic per-position data. Behaviour lives in named "interactions" (data) backed by server code. This maps well onto "RON components + one id per state + per-position components".
- Removing the old object-style `BlockState` in favour of ECS components (per the community migration table) suggests the developers hit the same problem as VS block entities: per-position objects with their own lifecycle. Components with automatic save marking were the fix.
- Server-only logic with assets streamed to the client matches our ADR 0009–0013 stance (no code to the client).

### Gaps
- Unverified: whether each `State.Definitions` entry becomes its own BlockType with a derived id (a naming scheme like `*<Block>_State_Definitions_<Name>` is remembered from community reverse-engineering, but no source was found), and how rotation (`VariantRotation`) is stored, whether in the id or in a separate per-block rotation field in chunks.
- No official Hytale documentation on block ids, unknown-block handling, or remapping when an asset pack is removed. `BlockType.UNKNOWN` exists per community docs, but its persistence behaviour is unknown.
- Official modding docs (GitBook) reportedly exist but were not located or fetched. All schema details above come from community sites.
- No data on Hytale hot-path layout (palette, id width) or performance at scale.

## Cross-cutting: per-state differences, unknown or renamed content, hot paths

### Takeaway
There are three strategies for per-state data. VS gives every combination its own id and code (precomputed, but combinatorial). Luanti keeps one id per name plus an 8-bit `param2` read through a per-node interpretation, with big state changes done by swapping names. Hytale apparently uses named partial-override states plus ECS components for dynamic data. On content changes, VS (savegame code↔id table, explicit remaps, no merging) and Luanti (per-mapblock name↔id tables, aliases, dummy ids for unknown names, LBM migrations) both persist names, not raw ids. Both show a visible placeholder for unknown content.

### Cited Findings
- VS: one object and code per variant combination; ByType and placeholders are resolved per variant at load. — [VS wiki, Variants](https://wiki.vintagestory.at/Modding:Variants); [VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing)
- VS: a per-world code↔id table in the savegame, ids never removed, remaps via commands or `remaps.json`, unique ids, no merging. — [VS wiki, The Remapper](https://wiki.vintagestory.at/index.php/Modding:The_Remapper)
- Luanti: 4-byte nodes (u16 id + 2×u8 params), per-mapblock `NameIdMapping` on disk, dummy ids for unknown names on load, `CONTENT_UNKNOWN` placeholder. — [luanti master, src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h); [Luanti docs, Basic data structures](https://docs.luanti.org/for-engine-devs/basic-data-structures/)
- Luanti: aliases for renames, LBMs for migrations (including on unregistered names), `swap_node` for state changes that keep metadata. — [Luanti docs, Keeping world compatibility](https://docs.luanti.org/for-creators/keeping-world-compatibility/); [Luanti API, Definition tables](https://api.luanti.org/definition-tables/); [Luanti API, core namespace](https://api.luanti.org/core-namespace-reference/)
- Hytale: numeric runtime ids plus string asset ids and an `UNKNOWN` block type (community). — [doctale.dev, Block Types](https://doctale.dev/plugin-development/blocks/block-types/)

### Inferences
- For a Rust engine with "one id per block state": precompute a dense `Vec<StateInfo>` indexed by state id at load. VS does the equivalent per variant object. Luanti keeps per-node definitions plus param2 decoding on the hot path. Then add the guard VS lacks: a validation-time cap on states per block and per pack, with a clear error that suggests moving high-cardinality data to per-position components.
- Persist names, not ids: a world-level `name+state ↔ id` table (VS style) or per-chunk palettes keyed by name (Luanti style). Unknown names should load into a placeholder state that keeps the original name, so removing and re-adding a mod is lossless (Luanti dummy-id idea). Remaps should be explicit data shipped by the mod (VS `remaps.json`, Luanti aliases). Load-time migration hooks (LBM style, with elapsed time) can cover state-shape changes and satisfy ADR 0029's catch-up rule.
- Composition lessons:
  - VS behaviours plus `EnumHandling` show ordered hooks with short-circuiting;
  - Luanti groups show that a cheap tag/rating layer is valuable for recipes, tools and engine flags, but needs typing;
  - Hytale's interactions-as-data plus server code fits server authority.

  All three keep render and physics data as flat static fields. Our components could be split the same way: static per-state (precomputed tables) vs dynamic per-position (sparse storage).

### Gaps
- No measured comparison of hot-path costs across the three engines was found.
- The vsapi and luanti C++ sources were not read at release tags for per-id lookup structures. Only Luanti's `mapnode.h` on `master` was checked.
