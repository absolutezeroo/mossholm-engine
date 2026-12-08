# Block data model: how mature moddable voxel engines define a block as data, and what we should do

Research date: 2026-12-08. Repository state checked first: `game_voxel::BlockDef { name, flags: BlockFlags(u8), color }` with flat
per-id `Vec`s (`crates/game_voxel/src/registry.rs`); `BlockEntry` in RON with `solid/opaque/breakable/placeable` bools
defaulting to `true` plus required `color` (`crates/game_content/src/blocks.rs`); ids = persisted, append-only world name
table, never reused, air = 0, unknown id = `UNKNOWN_BLOCK` substitute (ADR 0009); client gets a BLAKE3-hashed registry
snapshot, never code (ADR 0012); mod code = server-side Wasm components, "events in, validated commands out" (ADR 0013);
`tint`/`tint_faces` planned per block (ADR 0019); `LIQUID` flag planned (ADR 0017, not in code yet); one file per block
planned (`research_notes/Content file layout/content_file_layout.md`). Sources below are primary docs, engine source, or
official wikis unless flagged. Nothing here is from memory without a citation; uncited reasoning is in "Inferences".

## 1. Block states / properties, and how they meet storage and the network

### Takeaway
Every mature engine separates "block type" from "per-voxel variant", but stores the variant in one of two ways: **one
numeric id per state** (Minecraft Java runtime/global palette, Bedrock permutations) or **block id + spare state bits
per voxel** (Luanti `param2`, Veloren's 3 data bytes). Because our chunks are paletted and our ids come from a persisted
table, "one `BlockId` per state" costs us no format change and keeps the hot path a single array lookup; its price is the
65 536 lifetime id budget, which is manageable if derived states (connections) are never stored.

### Cited Findings
- Minecraft block states are "extra pieces of data that further define a block, such as how it appears or behaves"; property types are boolean (`waterlogged`, `powered`, `open`), bounded integer (`age`, `layers` 1-8, `note` 0-24) and enum (`facing`, `half`, `axis`). Block states were engine-only in 1.8, usable in commands in 1.11, and reworked by "The Flattening" in 1.13. Bedrock's older aux values are "binary flags, which basically match the block states one-to-one" and are intended to be deprecated. — [Block states, Minecraft Wiki](https://minecraft.wiki/w/Block_states)
- Java on disk: each 16³ section has a palette that is a "Set of different block states used in this particular section", each entry being the block id plus `properties` (omitted for the default state); `data` holds 4096 palette indices packed in longs, minimum 4 bits; a single-entry palette needs no data. Biomes use a separate palette with no minimum width. Palette entries are names + properties, not numeric ids. — [Chunk format, Minecraft Wiki](https://minecraft.wiki/w/Chunk_format)
- Java on the wire: paletted containers are single-valued (0 bits), indirect (blocks 4-8 bits, palette of VarInt **global state ids**) or direct (15 bits): "encoding any of the IDs in the global block state palette as of vanilla 1.20.2 requires 15 bits", up to 31 with mods. The global palette is "generated based on the `minecraft:block` registry"; each block's states get consecutive ids. — [Java Edition protocol/Chunk format, Minecraft Wiki](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- So Java persists **names + properties** and uses **runtime numeric state ids** only in memory and on the wire (inference from the two pages above, consistent with both).
- NeoForge guidance: "every `BlockState` exists exactly once in memory" (so `==` works); "if it has a different name, it should be a separate block" (each wood chair is its own block, direction is a property); "if you have a finite amount of states, use a blockstate"; "if you have an infinite or near-infinite amount of states, use a block entity", which is slower; the state count is the product of property sizes, and "if you need more than 8-9 bits of data" use a block entity instead. — [Block states, NeoForge docs](https://docs.neoforged.net/docs/blocks/states)
- Bedrock data-driven blocks declare `states` in `description` (namespaced keys, value arrays of bools/numbers/strings or `{min,max}` ranges) and `permutations`, each a Molang `condition` (limited to `query.block_state()`) plus a `components` override. "A cap of 65,536 permutations that all blocks on a map can generate has been placed due to performance concerns"; exceeding it warns "Worlds with over 65536 block permutations may degrade performance" and blocks marketplace ingestion; the debug log lists blocks sorted by permutation count. — [Block States and Permutations, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations)
- Bedrock "traits" are engine-provided states set automatically on placement: `placement_direction` (`cardinal_direction`, `facing_direction`, `y_rotation_offset`), `placement_position` (`block_face`, `vertical_half`: slabs/trapdoors), `connection` (`cardinal_connections`: fences), `multi_block` (beds/doors). Each trait lists `enabled_states`; permutations then map state values to e.g. a `transformation` rotation. — [Using Block Traits, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits)
- Java state-to-model mapping is a separate client resource: `variants` (key = `facing=east,half=top`-style state assignment → model + `x`/`y` rotation in 90° steps + `uvlock`, or a weighted random list) or `multipart` (`when`/`apply`, with `OR`/`AND` and `side|up` alternatives, used for fences and redstone). — [Tutorial:Models, Minecraft Wiki](https://minecraft.wiki/w/Tutorial:Models)
- Luanti: a mapblock stores three parallel arrays, `u16[4096]` `param0` (content id), `u8[4096]` `param1`, `u8[4096]` `param2`, and each mapblock carries its own id→name mapping. "The purpose of `param1` and `param2` depend on the definition of the node." — [world_format.md, Luanti](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)
- Luanti `paramtype2` interprets `param2`: `facedir` 0-23 (axis ×4 rotations), `4dir` 0-3, `wallmounted` 0-7, `color` (256-entry palette image), `colorfacedir` (3 high bits colour from 8, 5 low bits facedir), `color4dir` (6 bits colour, 2 bits dir), `colorwallmounted`, `leveled`, `degrotate`, `meshoptions`. — [Nodes, Luanti API](https://api.luanti.org/nodes/); enum `ContentParamType2` in [nodedef.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.h)
- Veloren: `Block` is 4 bytes, `kind: BlockKind` (`#[repr(u8)]`) + `data: [u8; 3]`; filled kinds store an RGB colour in `data`, unfilled kinds store a sprite id plus sprite attributes (orientation etc.). Kind values are "2^n aligned to allow bitwise checking of common conditions" (`is_fluid` = high nibble 0). — [veloren block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- Vintage Story takes a third path: each variant-group combination is its own block **code** (and so its own id): states "create a new object, the state ID being added onto the end of the item's code", default combine mode is the cartesian product. — [Modding:Variants, VS Wiki](https://wiki.vintagestory.at/Modding:Variants) (already cited in the content layout note)

### Inferences
- Three models exist: (A) flattened, one id per state (MC runtime ids, Bedrock permutations, VS variant codes); (B) id + fixed side bits per voxel (Luanti, Veloren); (C) palette of (id, state) pairs (what MC persists on disk). For a **paletted** chunk, (A) and (C) cost the same bits: the palette grows with distinct (block, state) pairs either way. (B) with a separate unpaletted `param2` array would add 32 KiB per 32³ chunk regardless of content, which dwarfs our usually 0-4 bit paletted ids.
- (A) changes nothing in ADR 0005's codec, the mesher, `game_sim` or the network: a state is just another `BlockId`, and every per-state property (an open door is not solid, a lit furnace emits light) is an array lookup. (C) would need a chunk format and protocol bump and a two-level lookup.
- (A)'s real cost for us is specific to ADR 0009: ids are persisted, append-only and never reused, so states burn a 65 536 **lifetime** budget, and changing a block's property set later (a mod update adding `lit`) creates new state keys. Bedrock's identical 65 536 cap shows the budget is practical for a whole game's content; MC Java needed 15 bits for all vanilla states in 1.20.2 (i.e. between 16 385 and 32 768 states), so even Minecraft-scale content fits.
- The budget is protected by two rules: never store **derived** states (fence/pane connections, stair corner shape): compute them in the mesher from neighbours like Luanti's `connected` node boxes (see Q3) instead of MC's stored `north/east/...` booleans; and put high-cardinality or open-ended data (sign text, inventories, per-voxel colour from a 256 palette) in per-block entity data, per NeoForge's ">8-9 bits" rule.
- Property-set changes under (A): a persisted key like `core:door[facing=north]` whose block now also has `open` can be **renamed in place** to its canonical key (missing property → default), keeping the id with no palette remap. Only a property **removal** collapses two old ids into one state; that needs an alias id (same definition, canonicalised on write) or a palette rewrite on chunk load, which ADR 0009 currently forbids. That case is rare and can wait for an ADR amendment.
- The `[`, `=`, `,` characters are already illegal in our names (`is_valid_name` = `[a-z0-9_]`), so `core:furnace[facing=north,lit=false]` cannot collide with any existing block name.

### Gaps
- No primary source gives Java's exact total block-state count; a craftdex.net figure (>25 000, 1 159 block ids) is unverified. The 15-bit statement bounds it.
- I did not verify how Java handles a datapack/mod changing a block's properties across saves (DataFixerUpper); not fetched.

## 2. Composition of behaviour: how data declares behaviour whose code lives elsewhere

### Takeaway
The convergent pattern is **a closed set of engine-provided behaviours/components, referenced by name from data and
parameterised by data, plus an escape hatch to script-registered components that also take data parameters**. Bedrock's
Custom Components V2 is almost exactly our ADR 0013 shape (data names a scripted component + JSON params, the script
registers it before content loads to get better errors).

### Cited Findings
- Vintage Story: `behaviors: [{name: "behavior1", properties: {...}}, {name: "behavior2"}]` at top level, `entityBehaviors` for block-entity behaviours. The list (as of 1.18.14) includes `HorizontalOrientable`, `OmniRotatable`, `Pillar`, `Slab`, `Unstable`, `UnstableFalling` (with `fallSideways`, `fallSound`, `impactDamageMul`...), `BreakIfFloating`, `CanAttach`, `HorizontalAttachable`, `OmniAttachable`, `Ladder`, `Lockable`, `Container`, `Door`, `Harvestable`, `ExchangeOnInteract`, `FiniteSpreadingLiquid`, `Multiblock`, `HeatSource`, `RightClickPickup`, `Unplaceable`, `PushEventOnBlockBroken`. The page is marked outdated; it does not say whether order matters. — [Modding:Json Block Behaviors, VS Wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- VS also has `class` (C# block class "that adds special functionality or GUIs", default `Block`), `entityClass` (block entity that "can tick and store extra data"), and `attributes` ("custom values read by block classes"). — [Modding:Block Json Properties, VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties) (page itself flagged outdated, points to [JSON reference](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.BlockType.html))
- Bedrock: a block is `description` (identifier, states, traits, menu category) + `components` (≈40 built-ins: `collision_box`, `selection_box`, `destructible_by_mining`, `destructible_by_explosion`, `flammable`, `friction`, `geometry`, `material_instances`, `light_emission`, `light_dampening`, `loot`, `map_color`, `placement_filter`, `replaceable`, `support`, `tick`, `movable`, `display_name`, `item_visual`, `redstone_*`, `transformation`, `random_offset`, ...) + `permutations`. — [Block Components list, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist); [Block JSON File Structure](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockjsonfilestructure)
- Bedrock Custom Components V2: `minecraft:custom_components: [names]` is deprecated in favour of flattened components written like built-ins (`"my_custom_component:name": {}`) that "now support parameters"; the script receives them as `CustomComponentParameters`. Registration (`blockComponentRegistry.registerCustomComponent`) happens at `startup`, "before block JSON files are loaded, to provide better error messages when errors are found in block JSON files". Example event: `onStepOn`. — [Scripting V2 Overview, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview); [custom_components (deprecated)](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_custom_components)
- Minecraft Java/NeoForge: behaviour lives in the `Block` class ("there is only ever one of each block"), `BlockState` is final, and properties come from `BlockBehaviour.Properties` (`destroyTime`, `explosionResistance`, `sound(SoundType)` default STONE, `lightLevel` as a function of state, `friction` default 0.6, `randomTicks()`); random ticks pick `randomTickSpeed` (default 3) random blocks per section per tick; scheduled ticks via `Level#scheduleTick(pos, block, delay)` call `BlockBehaviour#tick`. — [Blocks, NeoForge docs](https://docs.neoforged.net/docs/blocks/)
- Luanti: node definitions are Lua tables with data fields plus callbacks `on_construct`, `on_destruct`, `after_place_node`, `on_dig`, `on_punch`, `on_rightclick`, `on_timer`, `can_dig`. — [Definition tables, Luanti API](https://api.luanti.org/definition-tables/). The engine caches `has_on_construct`, `has_on_destruct`, `has_after_destruct` per content id "for fast skipping". — [nodedef.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.h)
- Luanti groups are name→integer ratings (range [-32767, 32767], missing = 0) that drive engine behaviour: `falling_node`, `attached_node` (1-4 = which neighbour), `float`, `disable_jump`, `slippery`, `bouncy`, `dig_immediate`, `fall_damage_add_percent`, and dig groups `cracky/crumbly/choppy/snappy` 1-3 plus `level`. — [Groups, Luanti API](https://api.luanti.org/groups/)
- Terasology: `.block` files hold limited properties; "Everything which can not be defined in the `.block` file should be defined" in a `.prefab` (ECS components and initial values), linked by `entity: {prefab: ...}`. — [Block Definition](https://metaterasology.github.io/docs/developing/blocks/blockDefinition.html); [Block Attributes](https://metaterasology.github.io/docs/developing/blocks/blockAttributes.html). Block **families** generate several block instances (e.g. 4 rotations of a wall torch, "all referenced by different BlockUri") that collect into one inventory stack. — [Block Families](https://metaterasology.github.io/docs/developing/blocks/blockFamilies.html). Families are Java classes registered by annotation (`@RegisterBlockFamily("attachedToSurface")`) and named from JSON `family` — [community gist](https://gist.github.com/pollend/6f106889f199d1a30736c3beddaa9e26) (unverified, older docs say `rotation`).

### Inferences
- Every engine keeps the *set of behaviour kinds* in engine code and lets data only *select and parameterise* them; content packs never define new physics. That matches ADR 0009/0013: engine behaviours = Rust, typed and predictable by `game_sim`; anything else = Wasm hook on the server.
- A behaviour that the client must predict (orientation on place, falling, support) must be engine-provided, because ADR 0012/INV-17 forbid code on the client. Wasm hooks are therefore limited to server-only consequences (drops, explosions, spreading, custom interactions), and the client shows the engine's generic result until the server corrects it (Luanti's `node_dig_prediction` is the data-declared version of this, see Q3).
- Bedrock's "register components before loading JSON" maps to: load Wasm modules and ask each for the components it exports (name + parameter schema) **before** validating block files, so a misspelt `mymod:explode` or a bad parameter is a collected `ContentError` with file and line, not a runtime trap.
- Luanti's cached `has_on_*` flags are the pattern for us: a per-id `HOOKS` bitset so the server never calls into Wasm for blocks without the hook.

### Gaps
- No VS primary source on behaviour ordering semantics; Terasology family list could not be confirmed from official docs.

## 3. Gameplay properties a "good block" needs

### Takeaway
Across engines the recurring fields are: break time + tool class/tier, drops, sound set, material/category, light
emission/opacity, collision vs selection shape, replaceability, support/attachment, gravity, random/scheduled ticks,
map colour, flammability, friction, and the item form. Most engines express shared bundles (sounds, tool class) through a
"material" or "set" reference rather than per-block fields.

### Cited Findings
- **Break time.** Java: base seconds = hardness × 1.5 if the tool is correct, × 5 otherwise; per tick `damage = speed / hardness / 30` (or `/100` without the right tool), instant if `damage >= 1`. — [Breaking, Minecraft Wiki](https://minecraft.wiki/w/Breaking). VS `resistance`: "Seconds to break the block at mining speed 1" (default 6, leaves 0.5, meteoric iron 60) and `requiredMiningTier` (minimum tier for drops). — [Block Json Properties, VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties). Bedrock `destructible_by_mining: { seconds_to_destroy, item_specific_speeds: [{item | tags query, destroy_speed}] }`, `false` = indestructible. — [destructible_by_mining, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_destructible_by_mining). Luanti: dig groups + `level` against tool capabilities. — [Groups, Luanti API](https://api.luanti.org/groups/)
- **Tool requirements live on the tool, keyed by block tags (Java).** `minecraft:tool { default_mining_speed, damage_per_block, rules: [{ blocks: id | #tag | list, speed?, correct_for_drops? }] }`, first matching rule wins. — [Data component format/tool, Minecraft Wiki](https://minecraft.wiki/w/Data_component_format/tool). Vanilla tags include `mineable/{axe,hoe,pickaxe,shovel}`, `needs_{stone,iron,diamond}_tool`, `incorrect_for_<tier>_tool`, `replaceable`, `climbable`, `logs`, `leaves`, `sword_efficient`; the page lists ~319 block tags. — [Block tag (Java Edition), Minecraft Wiki](https://minecraft.wiki/w/Block_tag_(Java_Edition))
- **Drops.** Java loot tables (`blocks/` folder): pools with `rolls`, `bonus_rolls`, `conditions`, `functions`, entries `item`/`tag`/`alternatives`/`group`/`sequence`/`loot_table`/`empty`, `weight`/`quality`; Silk Touch and shears are predicates referenced from block tables. — [Loot table, Minecraft Wiki](https://minecraft.wiki/w/Loot_table). VS `drops`: defaults to itself, `[]` = nothing. — [VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties). Luanti `drop` = string or `{max_items, items = {{rarity, items, tools | tool_groups}}}`. — [Definition tables](https://api.luanti.org/definition-tables/). Bedrock `minecraft:loot` = path to a loot table. — [components list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist)
- **Sounds.** Java `SoundType` set per block (punched/broken/placed), default stone. — [NeoForge](https://docs.neoforged.net/docs/blocks/). VS `sounds`: `place`, `break`, `hit`, `walk`, `inside`, `ambient`, `byTool`. Luanti `sounds`: `footstep`, `dig`, `dug`, `place`. Hytale `BlockSoundSetId: "Stone"`, `BlockParticleSetId`, `BlockBreakingDecalId` (community guide, see Q4).
- **Material / category.** VS `blockmaterial` (Stone, Wood, Soil, Sand, Metal, Glass..., "used for mining speed only"), `matterstate` (solid/liquid/gas), `fertility`, `creativeinventory`. — [VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties). Terasology `categories` ("used by other systems, e.g. `soil`"). — [Block Attributes](https://metaterasology.github.io/docs/developing/blocks/blockAttributes.html)
- **Light.** Java per-state `lightEmission`, `lightBlock`, `propagatesSkylightDown`, `canOcclude`, `solidRender`, `useShapeForLightOcclusion` are fields of `BlockStateBase`. — [mappings.dev 1.21.4 BlockStateBase](https://mappings.dev/1.21.4/net/minecraft/world/level/block/state/BlockBehaviour$BlockStateBase.html). Bedrock `light_emission` 0-15, `light_dampening` 0-15. VS `lightAbsorption` (>32 blocks all light; page has conflicting defaults) and `lightHsv`. Luanti `light_source`, `sunlight_propagates`, `light_propagates`.
- **Per-face rendering/culling.** VS `sideSolid` (attachment per side), `sideOpaque` (cull neighbour face), `sideAo`, `sideEmitAo`, `faceCullMode`, `renderpass`, `drawtype` (`cube` / `json`), `randomDrawOffset`, `rainPermeable`, `snowCoverage`. — [VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties). Luanti drawtypes `normal`, `airlike`, `liquid`, `glasslike`, `allfaces`, `plantlike`, `nodebox`, `mesh`, `torchlike`... and `alpha` (blend/clip/opaque). — [Nodes](https://api.luanti.org/nodes/), [nodedef.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.h)
- **Shapes.** VS `collisionbox`/`selectionbox` (default unit cube, arrays for multiple boxes, `null` = no collision). Luanti `node_box`, `collision_box`, `selection_box`, types `fixed` / `wallmounted` / `connected` (`connect_*` and `disconnected_*` boxes chosen from neighbours at runtime) / `leveled`; values kept within [-1.45, 1.45]. — [Nodes](https://api.luanti.org/nodes/). Bedrock `collision_box`/`selection_box` (origin + size in 1/16). — [Block Traits example](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits). Java model elements `from`/`to` in 1/16 (−16..32). — [Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)
- **Placement rules.** Bedrock `placement_filter: { conditions: [{ allowed_faces, block_filter: [name | {name, states, tags}] }] }`; "If the block is already placed and the conditions become invalid ... the block will pop off and drop as an item." — [placement_filter, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_placement_filter). `replaceable` component. VS `replaceable` integer threshold (0 normal, 6000 replaced when the player places, 9500 water, 9999 air). Terasology `replacementAllowed` (requires `targetable: false`), `supportRequired` ("Only works for vertically adjacent blocks"), `attachmentAllowed`, `penetrable`, `targetable`, `rotation: none|horizontal|alignToSurface`. Luanti `buildable_to`, `floodable`, `attached_node`, `falling_node`.
- **Ticks.** Java `randomTicks()` + scheduled ticks (above). Bedrock `minecraft:tick` (interval range). VS behaviours like `Harvestable`, `FiniteSpreadingLiquid`; Luanti `on_timer` (node timers).
- **Client-side dig prediction.** Luanti `node_dig_prediction` "sets which node the client shows immediately when digging". — [Definition tables](https://api.luanti.org/definition-tables/)
- **Other recurring fields.** `map_color` (Bedrock, Java `mapColor`), `friction` (Bedrock 0.0-0.9, Java 0.6 default), `flammable`, `destructible_by_explosion`, `movable` (pistons), `display_name` (translation key), `item_visual`, Luanti `damage_per_second`, `climbable`, `drowning`, `move_resistance`, `is_ground_content`; VS `combustibleProps`.
- **Item form.** Terasology families make all rotations one stack. Hytale nests `BlockType` inside the **item** definition (`Id`, `MaxStack`, `Icon`, `Categories`, `BlockType: {...}`), community guide. Bedrock has `item_visual` and `display_name` on the block. Luanti's node definition extends the item definition. — sources above.

### Inferences
- A "material" reference (VS `blockmaterial`, Hytale `BlockSoundSetId`/`Group`/`GatherType`, Java `SoundType`) is the cheapest anti-copy-paste device: sounds, particles, break decal, tool class and default hardness come from `core:stone`'s material, and 200 stone-like blocks override nothing.
- Java puts tool rules on tools and block membership in tags; VS/Luanti put the requirement on the block (`requiredMiningTier`, `cracky=1 + level`). For a data-first MMO with few tools at first, **block-side `tool: (class, min_tier)`** is easier to read and validate per file; tool-side rules can be added later via tags.
- Separating collision from selection from render shape is universal; plants need `collision: none` with a non-empty selection; fences need collision taller than the render shape. Our collision must be integer (ADR 0007), so boxes in integer sub-units (1/16 or our 1/32 art grid) convert exactly to the 1/4096 `SubBlockPos` grid by a shift.

### Gaps
- No single primary page for Java `SoundType` constants or loot conditions (`match_tool`, `table_bonus`, `apply_bonus` fortune formulas): the fetched loot-table page only links to them.
- Luanti tool-capability dig-time formula not fetched (separate page).

## 4. Inheritance / templates and cross-pack tags

### Takeaway
Three mechanisms recur: field-level parent inheritance (Terasology `basedOn` + `template: true`, Java model `parent`,
Hytale `Parent` per community docs), generative variants (VS variant groups + `byType`), and additive tags/groups that merge
across packs (Java tags with `replace`, Luanti groups on the definition).

### Cited Findings
- Terasology: `basedOn` ("Block definitions can extend from other block definitions, specifying just the features by which they differ") and `template: true` ("this block cannot be created and exists only to be based on"). — [Block Attributes](https://metaterasology.github.io/docs/developing/blocks/blockAttributes.html)
- Java models: `parent` inherits; child `elements` replace the parent's; texture variables `#name` are filled by children. — [Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)
- VS: `variantgroups` cartesian product, `*ByType` wildcard keys resolved top-down, `skipVariants`/`allowedVariants`; JSON patches for cross-mod edits. — [Modding:Variants](https://wiki.vintagestory.at/Modding:Variants), [JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching) (detailed in the content layout note)
- Hytale (community, unofficial): block definition fields `Material` ("Solid"), `DrawType` ("Cube"), `Group`, `Flags`, `Gathering.Breaking {GatherType, ItemId}`, `BlockParticleSetId`, `Textures [{All}]`, `ParticleColor`, `BlockSoundSetId`, `BlockBreakingDecalId`, nested in an item file with `Set: "Rock_Stone"`. — [hytalemodding.dev, Creating a block](https://hytalemodding.dev/en/docs/guides/plugin/creating-block) (author "Flo_12344", not marked official). `Parent` inheritance: only community sources, see content layout note.
- Java tags merge additively across packs by default, `replace: true` opts out, entries may be `{id, required: false}`; cycles fail loading. — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition)) (in the content layout note). Luanti groups live on the definition itself. — [Groups](https://api.luanti.org/groups/)

### Inferences
- `parent` + `abstract` templates keep path = id (one file per concrete block) and are simpler to validate than VS wildcards; variants are better expressed for us as **states** (Q1) for orientation-like data, and as separate files with a shared parent for "different name" data (oak vs birch planks), per NeoForge's naming rule.
- Merge rule for `parent`: shallow, per top-level field (a child's `behaviors` list replaces the parent's), like Java `elements`. Deep merge is where copy-paste bugs hide; avoid.
- Tags: declare membership on the block (`tags: [...]`, Luanti-style) first; add Java-style `tags/<name>.ron` files when another pack needs to add someone else's block to a tag.

### Gaps
- Hytale `Parent` semantics remain unverified by any official source.

## 5. Keeping the per-voxel hot path cheap while definitions are rich

### Takeaway
All engines flatten rich definitions into per-id (or per-state) arrays or cached fields at load: Java caches ~30 fields on
each interned `BlockState`, Luanti keeps a `std::vector<ContentFeatures>` indexed by content id plus a lighting-flag cache,
Veloren packs category bits into the kind value. We already do this (`Vec<BlockFlags>`); the rule is to keep tables split
by consumer so the mesher and `game_sim` touch only small dense arrays.

### Cited Findings
- Java `BlockStateBase` holds per-state fields: `lightEmission`, `isAir`, `liquid`, `legacySolid`, `pushReaction`, `mapColor`, `destroySpeed`, `requiresCorrectToolForDrops`, `canOcclude`, `replaceable`, `isRandomlyTicking`, `solidRender`, `occlusionShape`, `occlusionShapesByFace`, `propagatesSkylightDown`, `lightBlock`, plus a `cache` object. — [mappings.dev 1.21.4](https://mappings.dev/1.21.4/net/minecraft/world/level/block/state/BlockBehaviour$BlockStateBase.html). The page shows declarations only, not when they are computed.
- Luanti `NodeDefManager`: `m_content_features` vector indexed by content id; reserved `CONTENT_AIR`, `CONTENT_UNKNOWN`, `CONTENT_IGNORE`; `m_name_id_mapping` (+ aliases); `m_group_to_items`; `m_content_lighting_flag_cache` sized `CONTENT_MAX + 1`; cached `has_on_*` callback flags; client-only `visuals`. — [nodedef.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/nodedef.h)
- Veloren: kind byte ranges are "2^n aligned to allow bitwise checking of common conditions". — [block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)

### Inferences
- Split the registry by consumer (struct of arrays, all indexed by `BlockId`):
  - **sim/mesh core** (`game_voxel`, both sides): `flags: Vec<BlockFlags>` (widen to `u16`/`u32` when the 8 bits run out; today 5 used + `LIQUID` planned) and `shape: Vec<ShapeId>` into a deduplicated shape table (full cube = 0 fast path).
  - **render** (client): colour, tint channel/faces, model/texture keys, render layer, sounds, particles.
  - **gameplay** (server): break time, tool, drops, behaviours, hook bitset, tick rules.
- Derived booleans worth caching as flags: `FULL_OPAQUE_CUBE` (mesher fast path), `HAS_HOOKS`, `RANDOM_TICKS`, `REPLACEABLE`, `CLIMBABLE`, `EMITS_LIGHT`.

### Gaps
- No measured numbers on per-state table size or cache behaviour in any engine.

## 6. Validation and tooling for modders

### Takeaway
The tools that matter are: load-time errors with file and position, schema/reference listing of every field, a dump
of the generated registry (ids, states, counts), budget warnings sorted by offender, and an in-game "what am I looking
at" view.

### Cited Findings
- Bedrock registers script components before JSON loading "to provide better error messages"; warns on >65 536 permutations and its debug log lists blocks "sorted with the largest amount at the top". — [Scripting V2](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview), [States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations). Bedrock component pages list defaults, types and caps (`placement_filter` conditions "at most 64 items"). — [placement_filter](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_placement_filter)
- Java's data generator creates "JSON reports of all block states, all registries, and the full vanilla command tree" (`java -DbundlerMainClass="net.minecraft.data.Main" -jar server.jar`). — [Running the data generator, Minecraft Wiki](https://minecraft.wiki/w/Tutorial:Running_the_data_generator). Java has a debug stick (1.13) for cycling states. — [Block states](https://minecraft.wiki/w/Block_states)
- VS: "A new system is being worked on to view JSON properties"; generated API JSON reference exists. — [Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)

### Inferences
- We already have the right base (serde position errors, `validate` collecting all errors). Add: file path in every error (already planned in the layout note), a `content-report` command (xtask or `game_server --dump-registry`) listing id, full state key, flags and per-block state counts sorted descending, state budget warnings (e.g. warn > 64 states per block, error > 256, warn when the world table passes 50 % of 65 536), and a debug overlay on the client showing the targeted block's name, state, id and flags.
- A generated reference (doc comments on the RON types rendered to a Markdown page by xtask) beats a hand-maintained wiki that goes stale like VS's. A JSON Schema via `schemars` would serve editors only if packs were JSON; for RON I found no editor-schema tooling (not researched, flag).

### Gaps
- RON editor/schema tooling not researched.

## 7. Recommended data model for us

### Takeaway
Keep one `BlockId` per **state** (flattened, Minecraft-runtime/Bedrock-permutation style) with the world table persisting
full state keys; keep the hot path as flat per-id tables split by consumer; compose behaviour from a closed RON enum of
engine behaviours plus `script("ns:name", params)` entries resolved against Wasm-exported components at load; send the
client only what it renders or predicts; build it in stages, adding each field when the first block needs it.

### Cited Findings
- See Q1-Q6; each element below is justified there.

### Inferences

**Fields by concern** (target model; every field optional with a default unless marked, one file per block, id = `<pack>:<stem>`):

| Concern | Fields | Sent to client? |
|---|---|---|
| Identity / templates | `parent: "core:stone_base"`, `abstract: bool` (template, gets no id), `tags: ["core:mineable_pickaxe", ...]` | name and tags yes, `abstract` resolved away |
| Physics (sim, predicted) | `solid`, `collision: Cube \| None \| Boxes([...])`, `selection` (default = collision, or cube if collision is None), `liquid`, `climbable`, `friction` | yes (needed by `game_sim` prediction) |
| Render | `color` (required until textures), `tint` + `tint_faces` (ADR 0019), `opaque` (culls neighbours), `render: Opaque \| Cutout \| Translucent`, `shape: Cube \| Cross \| Model("core:...")`, later `textures`, `light_emission`, `light_opacity`, `map_color` (default `color`) | yes |
| Audio / feedback | `material: "core:stone"` (sound set, particles, break decal, default tool class) | yes (client plays sounds) |
| Breaking | `breakable` (today's flag), `break_time` (seconds at base speed), `tool: (class: "core:pickaxe", min_tier: 1)` | break time + tool yes (client progress bar/prediction); outcome is server's |
| Drops | default = own item; `drops: None`, `drops: Item("core:cobble")`, later `drops: Loot("core:loot/ore")` | no |
| Placement | `placeable`, `replaceable` (tall grass), `orient: None \| Horizontal \| Axis \| Facing` (engine fills `facing`/`axis` state on place, like Bedrock traits), `support: None \| Below \| AnyFace` (pops off when lost), `falls` | yes (client predicts placement) |
| States | `properties: { "facing": Enum([north, east, south, west]), "lit": Bool, "age": Int(0, 7) }`, `default: { ... }`, `by_state: [ (when: {"lit": true}, set: (light_emission: 12)) ]` | yes |
| Behaviours | `behaviors: [ Falling(...), Spreads(...), Script("mymod:explode", (power: 4)) ]` | engine ones that affect prediction yes; script entries and params no |
| Ticks | `random_tick: bool` (implies a hook or engine behaviour), scheduled ticks only via behaviours/hooks | no |
| Item form | `item: Auto \| None` (Auto = `core:stone` item placing the default state; all states share one stack, Terasology family) | yes (icon, name) |
| Per-block data | `entity: "core:chest"` (inventory, sign text: anything > ~8 bits per NeoForge) | later |

**State / variant approach: flattened states, one `BlockId` per state.**
- Generation: `properties` × values (cartesian, declared order) → state keys `core:furnace[facing=north,lit=false]`, properties sorted by name in the key so it is canonical; a block without properties keeps its bare name (all current blocks unchanged).
- Ids: each state key is a row of the persisted world table (ADR 0009), appended in deterministic order; the registry exposes `block_of(id)`, `state_of(id)`, `with(id, "lit", true) -> BlockId` via a per-block `(first_state_index, strides)` table built at load. Note the world-table ids of one block's states may not be contiguous (states added by an update are appended), so `with` uses a small per-block lookup vector, not arithmetic on the id.
- Why: zero change to the chunk codec (ADR 0005), the mesher, `game_sim` or the wire; every per-state property stays one array read; paletted storage absorbs the extra distinct values at the same cost as (id, state) pairs would (Q1 inference).
- Budget discipline: never store derived states (connections, stair corners: computed by the mesher from neighbours, Luanti `connected` style); cap states per block (warn 64, error 256); high-cardinality data goes to `entity`. Bedrock's identical 65 536 cap and Java vanilla fitting in 15 bits show the budget suffices.
- Schema changes: an added property renames old keys in place (missing → default, same id). A removed property that collapses states needs an alias or palette canonicalisation: amend ADR 0009 when the first real case appears.
- Snapshot size: send block-level definitions + property declarations + the list of world ids for each block's states in canonical order; the client expands states with the same `game_content` code. The content hash covers the canonical definitions (ADR 0012), so it is independent of the expansion.

**Behaviour composition.**
- `behaviors` is a RON enum (closed set, `deny_unknown_fields` on each variant), so typos fail at parse with line/column: `Falling`, `Orientable`, `Supported`, `Spreads`, `Ticking`, `Container`... each implemented once in Rust (`game_sim` if predicted, `game_server` if not).
- `Script(name, params)`: `name` must be a component exported by a loaded Wasm module of a pack this pack depends on; the module declares its parameter schema in WIT (e.g. a `describe-components` export) and the loader validates `params` against it before content validation finishes (Bedrock's registration-before-load). Params cross the WIT boundary as typed records, integer-only per ADR 0013.
- Hooks (WIT exports, server only): `on-place`, `on-break`, `on-interact`, `on-neighbor-changed`, `on-random-tick`, `on-scheduled-tick`, `on-step`. A per-id `HOOKS` bitset (Luanti `has_on_*`) skips the Wasm call entirely for blocks without hooks. Hooks return commands validated like client intents (ADR 0013).

**Client vs server split.** Rule: the snapshot carries everything the client renders or predicts (physics, shape, render, material/sounds, placement and orientation rules, break time and tool for the progress bar, item name/icon, tags used by client-side prediction), and nothing else. Server-only: drops/loot, script entries and their params, tick rules, worldgen tags. Nothing in a block definition is secret, so the split is about snapshot size and hash churn, not anti-cheat; server-only changes do not invalidate client caches but must enter the world's `world_packs` hash (ADR 0009).

**Staged plan (YAGNI).**
1. **Now (with the one-file-per-block PR):** keep the current fields (`solid`, `opaque`, `breakable`, `placeable`, `color`), add `tint`/`tint_faces` (ADR 0019) and `liquid` (ADR 0017) when those land. Reserve the state-key syntax by documenting it (names already cannot contain `[`). No nesting, no templates, no states yet. Widen `BlockFlags` to `u16` only when the 9th flag is needed.
2. **First non-cube or oriented block** (log with `axis`, slab, plant): `properties`/`default`/`by_state`, `orient`, `collision`/`selection` boxes in integer sub-units, `render` layer, `shape: Cross`; `parent` + `abstract` when the second copy-pasted file appears; `replaceable` for tall grass; `support`/`falls` with the first plant or sand that needs it. Write an ADR (state flattening in the world table, ADR 0009 amendment) at this step.
3. **When mining and items exist:** `break_time`, `tool`, `material` sound sets, `drops` (Item/None), `item: Auto`. Loot tables only when a block needs random or conditional drops.
4. **When the Wasm runtime exists (ADR 0013):** `Script(...)` behaviours with schema-validated params, hook bitset, `random_tick`, scheduled ticks.
5. **Later:** lighting fields (with the lighting engine), `map_color` (with a map), cross-pack tag files, overrides, `entity` data, `content-report` budget warnings growing with content.

### Gaps
- The exact WIT shape for component parameter schemas is a design choice, not researched here (ADR 0013 follow-up).
- Whether 1/16 or 1/32 sub-units suit collision boxes depends on the art grid decision (characters use 1/32); not decided by sources.
