# Block grouping (tag-like) mechanisms in voxel engines other than Minecraft Java

Scope: Luanti (formerly Minetest), Vintage Story, Terasology, Veloren, Hytale. Research done 2026-12-20. Behaviour is described in my own words; no code copied. Where a claim comes from my own knowledge of the source and was not re-fetched in this session, it is marked "(not re-verified this session)".

## Luanti groups: declaration, ratings, engine and game use, cross-mod changes, client

### Takeaway
Luanti groups are a per-item/per-node map from group name to a signed integer rating, where 0 (or absent) means "not a member". One mechanism serves both boolean membership and graded values (dig speed tiers, attachment direction, bounce percent). Selectors of the form `group:name` work in crafting, ABMs, LBMs and area searches. Groups are serialized in node definitions sent to the client.

### Cited Findings
- Groups are a table on the item/node definition, keyed by group name, each with an integer rating. Example form: `{crumbly=3, soil=1}`. Ratings are integers in [-32767, 32767]. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md); [api.luanti.org Groups](https://api.luanti.org/groups/)
- A missing group has rating 0, so readers must treat `nil` and `0` alike. A group with no meaningful rating should use 1, so boolean membership is just "rating ≠ 0". `core.get_item_group(name, group)` returns the rating, and the doc says "`0` means: not in group". — [api.luanti.org Groups](https://api.luanti.org/groups/); [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Groups have different meanings by context. For items they name kinds (e.g. wool). For nodes they decide whether a node can be destroyed and how long digging takes. For entities they are armor groups, where the rating is a damage percentage. For tool capabilities they say which node and entity groups a tool works against. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Engine-interpreted ("special") node groups use the rating as a parameter:
  - `attached_node`: values 1 to 4 choose the attachment direction.
  - `bouncy`: bounce percent.
  - `connect_to_raillike`: raillike nodes with the same value connect.
  - `dig_immediate`: 2 means 0.5 s, 3 means instant.
  - `disable_jump`, `disable_descend`.
  - `fall_damage_add_percent`.
  - `falling_node`.
  - `float`.
  - `level`: toughness tier that limits which tools can dig.
  - `slippery`.

  `not_in_creative_inventory` is listed as having no engine behaviour; it is a convention. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md); [api.luanti.org Groups](https://api.luanti.org/groups/)
- The documented dig groups are `crumbly` (dirt, sand), `cracky` (stone), `snappy`, `choppy` (wood), `fleshy`, `explody` and `oddly_breakable_by_hand`. They are rated 1 to 3, and a higher rating means faster digging. Tools "cannot dig other groups; thus it is important to use a standard bunch of groups". Mods are therefore pushed toward shared group names. — [api.luanti.org Groups](https://api.luanti.org/groups/)
- Tool capabilities pair groups with dig parameters. A groupcap such as `choppy` carries a `times` table indexed by the node's rating, plus `uses` and `maxlevel`. The dig time is looked up from the node's rating in that group, gated by `level` against `maxlevel`. — [api.luanti.org definition tables](https://api.luanti.org/definition-tables/); [api.luanti.org Groups](https://api.luanti.org/groups/)
- The doc lists custom (game-defined, no engine meaning) examples: `meat`, `eatable`, `flammable`, `wool`, `metal`, `weapon`, `heavy`. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Crafting recipes accept `group:<name>`. A comma list `group:a,b` requires membership in all the listed groups (AND). The doc's example is an item in both `dye` and `basecolor_red`. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- ABM fields that accept `group:groupname`:
  - `nodenames`: the nodes the ABM acts on.
  - `neighbors`: at least one listed neighbor must be present.
  - `without_neighbors`: none of the listed neighbors may be present.

  LBM `nodenames` also accept groups, and "names of non-registered nodes and groups … will work as well". So an unknown name or group in an LBM is not an error. — [api.luanti.org definition tables](https://api.luanti.org/definition-tables/)
- Area queries (`core.find_nodes_in_area`, `core.find_node_near`) accept group selectors, e.g. `{"ignore", "group:tree"}`. — [api.luanti.org core namespace](https://api.luanti.org/core-namespace-reference/); [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Cross-mod modification uses `core.override_item(name, redefinition, del_fields)`. It "overrides fields of an item registered with register_node/tool/craftitem". The item "must already be defined", and registration functions may only be called at load time. `core.register_on_mods_loaded` runs "after all mods have finished loading and before the media is cached or aliases are handled". — [api.luanti.org core namespace](https://api.luanti.org/core-namespace-reference/)
- Client side: `ContentFeatures::serialize` writes the node's groups (a u16 count, then name and i16 rating pairs) right after the node name. This is the node definition stream sent to clients. For protocol < 41, `bouncy` is sent as its absolute value for older clients. The client's node definition manager reads the `float` group to set a flag. `NodeDefManager` keeps a group → node-id index (`m_group_to_items`), which `getIds` uses to resolve `group:` names. — [luanti src/nodedef.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.cpp)
- Uncertain: the fetch summary said the client-side `deSerialize` path does not populate the group index. I could not confirm this and treat it as unverified. — [luanti src/nodedef.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.cpp)

### Inferences
- Override semantics (not re-verified this session):
  - `override_item` replaces the whole `groups` field. To add one group, a mod copies the existing table, adds the key and passes the new table.
  - To remove a group, set its rating to 0 or drop the key from the copied table.
  - Conflicts resolve by load order (last override wins). Load order is decided by `depends` / `optional_depends` in `mod.conf`, so a mod that wants to modify another mod's node must depend on it.
- Missing references:
  - An override of an unregistered item raises an error at load (the doc says the item "must already be defined").
  - `group:` selectors never error: an empty group matches nothing, silently.
- Lookup cost: on the server, the C++ node definition manager keeps a group → content-id index, and ABMs/LBMs resolve their `nodenames`/`neighbors` to content-id sets once at startup (the resolver uses `getIds`). Per-block checks are then set lookups, not string compares (not re-verified this session).
- Why the client receives groups: the client predicts dig time locally from the wielded tool's groupcaps and the node's groups, and applies movement physics such as `disable_jump`, `slippery`, `bouncy` and `float`. These are client-predicted, so the client needs the ratings (not re-verified this session; the `float` use on the client is confirmed in nodedef.cpp).
- Shared conventions such as Minetest Game's `soil`, `flammable`, `tree`, `wood`, `leaves`, `sand` and `stone` are pure social contracts. The engine does not namespace group names, so two mods using the same name with different meanings collide silently.

### Gaps
- I did not fetch the Minetest Game source (`mods/default`) to list its group conventions verbatim. `soil`, `flammable`, `tree`, `wood` and `leaves` come from my knowledge, not this session's sources.
- The exact text on `mod.conf` `depends`/`optional_depends` and load order was not reached in the fetched excerpts (the lua_api.md file is about 568k characters).
- The exact client-side dig prediction code path (client game loop calling the dig-params function with node groups) was not re-fetched.

## Vintage Story: variants, wildcard codes, attributes, JSON patching, and the tag system (1.21/1.22)

### Takeaway
Until recently, Vintage Story grouped blocks by code patterns: variant codes plus wildcards such as `game:log-*`, `allowedVariants` and `skipVariants`. It also used typed numeric properties such as `fertility` and free-form `attributes`, all edited cross-mod through RFC 6902 JSON patches. Since the 1.21/1.22 line it also has a real tag system: string tags on block, item and entity types, interned into fixed-size registries, synced to the client, with `allOf`/`anyOf`/`noneOf` conditions.

### Cited Findings
- JSON patching edits an existing asset file without replacing it, so several mods can change the same file. It follows RFC 6902 plus `addmerge` and `addeach`. Valid operations: `add`, `addmerge`, `addeach`, `remove`, `replace`, `move`, `copy`. — [VS wiki: JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- A patch targets a file by domain and path, e.g. `game:entities/...`. All three vanilla folders use the domain `game`, and another mod's assets are targeted by changing the domain. — [VS wiki: JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- `add` replaces an existing array or object, while `addmerge` appends to arrays and merges objects (the wiki calls it safer). A path ending in `-` appends to an array. A `side` condition limits a patch to server or client. "Patching the patches does not work." — [VS wiki: JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- When a patch fails, the log names the patch, its index in the file and the last path segment that could be reached. Errors appear in the Story log and `server-main` log. The wiki also warns that patches can succeed silently and still have no effect in game. — [VS wiki: JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
- The block `Fertility` field is a number from 0 to 100:
  - 0: nothing grows.
  - 10: some tallgrass and small trees.
  - 100: all grass and trees.

  This is a graded property that worldgen and plant code read, not a set membership. — [VS API docs: Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html) (via search snippet; the page itself was not fully read)
- Tags were announced in the 1.21.0-rc.1 notes as "a Tags system for entities/blocks/items useful for modders", described there as a work in progress. — [VS blog v1.21.0-rc.1](https://www.vintagestory.at/blog.html/news/v1210-rc1-story-chapter-2-redux-r414/) (via search snippet)
- A VS Team post says the collectible and entity tag system dates "from 1.22.0". Tags are "a small piece of text … attached to an itemtype, blocktype, or entity type". They now satisfy recipe ingredients and AI-task targets. Example: a new axe tagged `tool-axe` works in existing axe recipes "without extra recipes or domain changes", and mods may define their own tags for others to use. — [VS forum: Collectible & Entity Tags (from 1.22.0)](https://www.vintagestory.at/forums/topic/20897-collectible-entity-tags-from-1220/). This conflicts on the version with the 1.21 RC note above; a likely reading is that 1.21 introduced tags and 1.22 reworked them, but that is unverified.
- Declaring tags in content: a `tags` string array goes in a blocktype, itemtype or entity type JSON. Variant-specific tags go through `TagsByType`, so membership can differ per variant.

  Naming rules:
  - lowercase letters, digits and hyphens only;
  - must start with a letter;
  - no consecutive dashes;
  - at least 3 characters.

  Conventions use hyphenated prefixes such as `tool-knife` and `habitat-land`. — [VS wiki: Using Tags (Content)](https://wiki.vintagestory.at/Modding:Using_Tags_(Content))
- Recipe ingredients take a `tags` condition with `allOf`, `anyOf` and `noneOf`, which can be nested. An ingredient matches only if all of these hold:
  1. the item type matches;
  2. the code matches (wildcards and `allowedVariants`);
  3. the variant is not in `skipVariants`;
  4. the tag condition is satisfied. — [VS wiki: Using Tags (Content)](https://wiki.vintagestory.at/Modding:Using_Tags_(Content))
- Limits: at most 255 entity tags and 65,535 collectible tags. — [VS wiki: Using Tags (Content)](https://wiki.vintagestory.at/Modding:Using_Tags_(Content)); [VS wiki: Using Tags (Code)](https://wiki.vintagestory.at/Modding:Using_Tags_(Code))
- Registries and timing:
  - There are two registries: collectibles (`ConcurrentTagRegistry`, `TagSet`) and entities (`ConcurrentTagRegistryFast`, `TagSetFast`, which uses 256-bit SIMD vectors and hence the 255-tag cap).
  - Tags can be preloaded through a mod's `config/preloaded-tags.json`. Game-required tags live in `survival/config/preloaded-tags.json` and "should not be modified".
  - "Tags must be registered and added in or before RunPhase.AssetsReady"; adding later is an error. — [VS wiki: Using Tags (Code)](https://wiki.vintagestory.at/Modding:Using_Tags_(Code)); [VS forum post](https://www.vintagestory.at/forums/topic/20897-collectible-entity-tags-from-1220/)
- Client sync: "Tags must exist on both server and client" and "Tags are sent from the server to the client as part of the server assets packet." — [VS wiki: Using Tags (Code)](https://wiki.vintagestory.at/Modding:Using_Tags_(Code))
- Performance rationale: capping the tag count lets tag comparisons be "much faster than matching codes and variants". — [VS forum post](https://www.vintagestory.at/forums/topic/20897-collectible-entity-tags-from-1220/)

### Inferences
- Membership level:
  - Tags are per collectible type, and since each variant is its own block type after expansion, `TagsByType` gives per-variant membership.
  - Wildcard codes are also per variant, but they are string patterns matched at use sites.
- Cross-mod edits:
  - Adding a tag to another mod's block is done with a JSON patch (`addmerge`/`add` on `/tags`). Removing one needs a `remove` at an array index, which is brittle when another mod already changed the array.
  - There is no declarative "remove tag X" and no tag-file merge layer like Minecraft's tag JSONs. Tags live on the block definition, so the patch system is the only cross-mod channel.
- Missing references and conflicts:
  - A patch targeting a missing file or path logs an error but does not stop loading.
  - A recipe referencing a tag no block carries simply matches nothing, and I found no documented error for unknown tags.
  - Conflicts resolve by patch application order; the order rule was not documented on the fetched page.
- Before tags, "which blocks are soil" was answered by properties and code rather than sets: numeric `fertility`, block material, and C# checks on block class or behaviours. Recipes used wildcard codes (`game:log-*`) that break as soon as another mod picks a different code pattern, which is the problem tags were introduced to fix.

### Gaps
- The exact JSON shape of `TagsByType` keys, the version history (1.21 vs 1.22), and whether worldgen and plant placement (soil) now use tags were not confirmed.
- The `dependsOn` condition of patches and the mod load order rules were not on the fetched patching page. From my knowledge (not re-verified this session), patches can carry a `dependsOn` mod list so they apply only when that mod is present.
- The Block JSON properties page was not fully read (variantgroups combine modes, `allowedVariants`/`skipVariants` syntax).

## Terasology and Veloren

### Takeaway
Terasology attaches free-form string "categories" to a block family: every shape and rotation variant shares them, lookups are case-insensitive, and inheritance comes through `basedOn`/`template`. Veloren has no data-driven tag or group mechanism. Block kinds are a hard-coded `u8` enum laid out in hex ranges so that category tests are bit masks, and every other predicate is a Rust `match`.

### Cited Findings
- Terasology categories:
  - "Blocks may be marked with different categories, which can then be used by other systems. For example, a shovel may be more efficient when digging in `soil` blocks. Categories are simple strings."
  - Declared as a `categories` list in the `.block` JSON, e.g. `["soil"]`. — [Terasology docs: Block Attributes](https://metaterasology.github.io/docs/developing/blocks/blockAttributes.html)
- Terasology inheritance: "Block definitions can extend from other block definitions, specifying just the features by which they differ". `basedOn` takes a block URI such as `engine:plant`, and `template: true` marks a definition that only serves as a base. — [Terasology docs: Block Attributes](https://metaterasology.github.io/docs/developing/blocks/blockAttributes.html)
- Terasology `BlockFamily`:
  - groups variants (shapes, orientations) under one URI with an archetype block, mainly so they stack as one item;
  - exposes `getCategories()` and a case-insensitive `hasCategory`. Categories therefore belong to the family, not to individual blocks. — [Terasology BlockFamily.java](https://raw.githubusercontent.com/MovingBlocks/Terasology/develop/engine/src/main/java/org/terasology/engine/world/block/family/BlockFamily.java); [Terasology docs: Block Families](https://metaterasology.github.io/docs/developing/blocks/blockFamilies.html)
- Terasology's own issue tracker notes the category system was poorly documented. — [Terasology issue #2435](https://github.com/MovingBlocks/Terasology/issues/2435)
- Veloren `BlockKind` layout:
  - a one-byte `repr(u8)` enum with ranges: fluids 0x00–0x0F (Air, Water), rocks 0x10–0x1F, grasses and snows 0x20–0x2F, earths 0x30–0x3F, tree parts 0x40–0x4F, misc 0xFE;
  - `is_fluid` tests the upper nibble, and `is_air`, `is_liquid` and `is_filled` derive from it;
  - `is_terrain` is an explicit `matches!` list. — [Veloren common/src/terrain/block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)
- A Veloren `Block` packs a kind and 3 data bytes (4 bytes in total): RGB for filled blocks, or a sprite (`SpriteKind`) plus attributes for unfilled ones. Many predicates check the kind and then fall back to the sprite:
  - `is_solid`, `is_opaque`, `get_glow`, `mine_tool`, `explode_power`;
  - `is_collectible`, `is_mountable`, `is_bonkable`;
  - `get_rtsim_resource`.

  No tag or group mechanism exists; grouping is hex-range layout, `match` arms and explicit sprite lists. — [Veloren block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)

### Inferences
- Terasology: membership is boolean (presence of a string), at family level, with no ratings and no namespace.
  - Adding a category to another module's block would require overriding its `.block` definition, since no patch or merge layer was documented.
  - An unknown category simply matches nothing.
- Veloren is the extreme of fast but closed: lookups are O(1) bit tests or jump tables, but mods (Veloren has no content-mod API for blocks) cannot extend a set without recompiling. This is useful as a contrast. A precomputed per-block-id bitset in a data-driven engine can reach the same lookup cost while staying open.

### Gaps
- Whether Terasology categories are still read by current gameplay modules (e.g. damage multipliers per category) was not verified in module source.
- Whether any Veloren sprite properties are asset-driven (RON manifests) rather than hard-coded was not confirmed. The fetched file hints at an external sprite config, but I could not verify it.

## Hytale: block tags or groups

### Takeaway
Unverified. No official Hypixel Studios source I could reach documents a block tag or group format. Community docs and third-party guides claim block assets carry a `Tags` field (variously a flat string list or a category-keyed object), but they disagree. The one official modding post covers strategy only.

### Cited Findings
- The official post "Hytale Modding Strategy and Status" (Slikey, Technical Director, 2025-11-20):
  - JSON data assets define blocks, items, NPCs, worldgen and drop tables;
  - modding is "server-side first", so players "join any modded Hytale server without downloading external mods or juggling client packs";
  - there are no client mods;
  - packaging and dependency management between plugins, asset packs and worlds are rough, and a "top modding priority".

  It does not mention tags, groups, categories or inheritance. — [hytale.com: Hytale Modding Strategy and Status](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)
- UNVERIFIED (community, not official): block JSON with a `Tags` object such as `{"Category": [...]}` used for filtering. — [skills.sh hytale-custom-blocks](https://skills.sh/mnkyarts/hytale-skills/hytale-custom-blocks); [hytalemodding.dev data assets](https://hytalemodding.dev/en/docs/established-information/server/content-categories/data-assets)
- UNVERIFIED (community): another doc describes `Tags` as a flat list, e.g. `["Decorative", "Light_Source"]`, and claims a BlockType "can only be defined within an Item". Other guides contradict the file layout. — [ijaco25 Item and Block System](https://ijaco25.github.io/api/items_blocks/); [nevesb Block Definitions](https://nevesb.github.io/hytale-modding-docs/reference/item-system/block-definitions)
- A third-party CurseForge plugin, "TagCore", adds its own namespaced tag files under `tags/` with type-checked references. This suggests the built-in tagging was not sufficient for cross-mod sets, but it is a mod, not the engine. — [CurseForge: TagCore](https://www.curseforge.com/hytale/mods/tagcore)

### Inferences
- Since Hytale is server-authoritative and assets reach the client from the server (implied by "no client packs"), any tags would travel with the asset data. This is inference, not documented.

### Gaps
- No primary source on Hytale block tags: semantics, numeric vs boolean, conflict rules, client use. Everything beyond the strategy post is community reverse-engineering of an Early Access build.

## Cross-engine comparison for a shared-tag design (membership level, value type, conflicts, missing refs, client, lookup cost, modder ergonomics)

### Takeaway
Luanti shows that one integer-rated map can cover both membership and graded parameters. The price is unnamespaced names colliding silently and "override the whole table" edits. Vintage Story's evolution shows the failure mode of pattern/code-based grouping (`log-*` misses other mods' logs) and its fix: interned string tags with bounded registries, per-variant membership, boolean conditions, and server-to-client sync. Neither engine has a first-class "remove from set" or a namespaced, file-merged tag layer like Minecraft's tag JSONs.

### Cited Findings
- Membership level:
  - Luanti: per registered node name. A node "variant" in Luanti is either a separate node with its own groups or encoded in param2, which has no groups. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
  - Vintage Story: per type, with `TagsByType` for variants. — [VS wiki: Using Tags (Content)](https://wiki.vintagestory.at/Modding:Using_Tags_(Content))
  - Terasology: per family. — [BlockFamily.java](https://raw.githubusercontent.com/MovingBlocks/Terasology/develop/engine/src/main/java/org/terasology/engine/world/block/family/BlockFamily.java)
  - Veloren: per `BlockKind` / `SpriteKind`, in code. — [block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)
- Value type:
  - Luanti: an i16 rating, where 0 means absent. — [api.luanti.org Groups](https://api.luanti.org/groups/)
  - Vintage Story tags: boolean strings, but numeric graded data such as `fertility` stays a separate typed property. — [VS wiki](https://wiki.vintagestory.at/Modding:Using_Tags_(Content)); [VS API Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html)
  - Terasology categories: boolean strings. — [Terasology docs](https://metaterasology.github.io/docs/developing/blocks/blockAttributes.html)
- Query expressiveness:
  - Luanti: AND through `group:a,b` in recipes, OR through listing several entries in ABM `nodenames`/`neighbors`, and NOT through `without_neighbors`. — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md); [api.luanti.org definition tables](https://api.luanti.org/definition-tables/)
  - Vintage Story: nestable `allOf`/`anyOf`/`noneOf`. — [VS wiki](https://wiki.vintagestory.at/Modding:Using_Tags_(Content))
- Client:
  - Luanti sends groups in the node definition stream. — [nodedef.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.cpp)
  - Vintage Story sends tags in the server assets packet, and they must exist on both sides. — [VS wiki: Using Tags (Code)](https://wiki.vintagestory.at/Modding:Using_Tags_(Code))
  - Hytale: unknown.
- Registration cut-off: Vintage Story requires tags to be registered by `RunPhase.AssetsReady`, so the set universe is frozen before gameplay. — [VS wiki: Using Tags (Code)](https://wiki.vintagestory.at/Modding:Using_Tags_(Code)) Luanti forbids registration and override after load time. — [api.luanti.org core namespace](https://api.luanti.org/core-namespace-reference/)
- Lookup cost:
  - Vintage Story caps tag counts (255 / 65,535) to make tag-set comparisons fast, using SIMD for entities. — [VS wiki: Using Tags (Code)](https://wiki.vintagestory.at/Modding:Using_Tags_(Code)); [VS forum](https://www.vintagestory.at/forums/topic/20897-collectible-entity-tags-from-1220/)
  - Luanti keeps a group → content-id index in the node definition manager. — [nodedef.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.cpp)
  - Veloren uses bit masks on the kind byte. — [block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)
- Missing references:
  - Luanti LBMs explicitly accept unregistered names and groups without error. — [api.luanti.org definition tables](https://api.luanti.org/definition-tables/)
  - Vintage Story patches against missing paths log a located error but loading continues, and some succeed silently with no effect. — [VS wiki: JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching)
  - Luanti `override_item` on an undefined item is not allowed ("Item must already be defined"). — [api.luanti.org core namespace](https://api.luanti.org/core-namespace-reference/)

### Inferences
- Modder ergonomics:

  | Task | Luanti | Vintage Story (tags) | Terasology / Veloren |
  |---|---|---|---|
  | Put your own block in an existing set | Easy: add the group name to your node | Easy: add the tag to your block | Terasology: add a category string. Veloren: impossible without code |
  | Add another mod's block to a set | Possible: `override_item` with a copied groups table, plus `depends` on that mod | Possible: JSON patch on `/tags`, but brittle | Terasology: override the definition |
  | Remove a block from a set | Clumsy (set rating 0 via override) | Clumsy (patch remove by index) | — |
  | Create a cross-mod convention | Pure social contract with no namespace; tools "cannot dig other groups", so de-facto standard names emerge, e.g. `cracky`, `soil`, `flammable` | Same, but tags are explicitly pitched for this (`tool-axe` makes new axes work in old recipes); still unnamespaced, with `-` prefixes by convention | — |
  | Detect a typo | None: the misspelled set is silently empty | None | None |
- Takeaways for a RON pack design (engine pack, game pack, mods in dependency order). Each observed engine is missing one of these:
  1. Membership declared from both sides: the block's own file, and a set-side file in another pack that appends or removes members. Luanti and VS force the second case through whole-definition overrides or index-based patches.
  2. Namespaced tag ids (`pack:tag`), to avoid Luanti-style silent collisions.
  3. Explicit removal semantics, applied in dependency order.
  4. Resolution to a dense per-block-id bitset or sorted id list at load, then frozen, as VS does by `AssetsReady` and Luanti does at end of load. This gives an O(1) test in hot paths such as tick-driven block updates.
  5. A validated warning or error when a referenced tag is defined by no pack, or a referenced block is missing. Optional references, like Minecraft's `required: false`, have no equivalent in Luanti or VS.
  6. A decision on whether numeric ratings belong in tags (Luanti) or in typed properties next to boolean tags (VS: `fertility` is a property, `tool-axe` is a tag). The VS split keeps tag queries boolean and fast while graded values stay typed and validated.
- Client sync: both engines that expose groups or tags to mods also send them to the client. Luanti needs them for client-side prediction (digging, movement physics); VS needs them because tag ids must match on both sides. A server-authoritative engine with client prediction will likely need at least the prediction-relevant tags replicated, or the resolved bitsets sent with the content hash.

### Gaps
- Minecraft Bedrock and Java were deliberately out of scope here. Their tag-file merging (`replace`, `required`) is the main point of comparison for item 1 above, but it is not covered in these notes.
- No benchmark numbers were found for any engine's group or tag lookup.
