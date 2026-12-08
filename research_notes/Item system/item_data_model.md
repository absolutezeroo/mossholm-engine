# Item system: a data-driven, moddable item definition and instance model for the voxel MMO

Scope: how mature moddable voxel/sandbox games and MMOs model items as data (definitions, stacks vs instances, per-instance
data, block items, tools and mining, tags/recipes/loot, behaviours, migration), and what that means for our Rust/Bevy 0.20
MMO with content packs (ADR 0009 to 0013, ADR 0021/0022), SQLite persistence (ADR 0006 amended) and INV-08/INV-16.
Research date 2026-12-08. Every web claim is sourced. Project-internal facts cite repository files. "[inference]" marks
my own reasoning.

Project context read: `docs/adr/0009`, `0011` (with the one-file-per-definition amendment), `0012`, `0013`, `0021`,
`0006`, `0002` (30 Hz tick); `reports/Block system.md`; `research_notes/Block system/block_data_model.md` (Q3 fields,
"Item form" row) and `block_entities.md` (Q4 items in SQL, `chunk_edits` journal); `docs/INVARIANTS.md` (INV-08, INV-16,
INV-17, INV-22); `docs/GLOSSARY.md`; the six `content/core/assets/models/items/wooden_*.bbmodel` files (Blockbench 5.0,
`model_format: bedrock`, box UV, 64×64 texture, 5 to 7 elements, no `display` transforms); the humanoid rig's `item_r` /
`item_l` anchors (`content/core/models/humanoid/body.bbmodel`, `voxel-character-art` skill: grip origin at the centre of
the grip, long axis −Z).

---

## Q1. How do mature engines define items as data?

### Takeaway
Every engine separates an immutable **item definition** (template/type/prototype) from the **stack or instance** that
players hold. Definitions converge on the same concerns: identity and presentation, stack size, durability, tool/mining
capability, combat stats, consumable/food, equippable slot, placement (block or entity), fuel/smelting, repair, rarity,
tags, and script hooks. Modern data formats (Minecraft Java 1.20.5+ components, Bedrock item components, Vintage Story
collectibles) express these as **optional, independently present components** with validated fields and defaults, plus
named script components for custom logic.

### Cited Findings

**Minecraft Java (1.20.5+ data components)**
- Each item type has default components; "Default components are not saved on individual item stacks"; a stack stores
  only "additional (non-default) data components"; a default can be removed with `item_id[!component]`. — [Data component format, Minecraft Wiki](https://minecraft.wiki/w/Data_component_format)
- Saved stack = `id` (not `minecraft:air`), `count` (1 to 99), optional `components`. — [Item format, Minecraft Wiki](https://minecraft.wiki/w/Item_format)
- "Behavior tied to an item ID can't be removed from that item or given to another item" (some properties are not
  components). — [Data component, Minecraft Wiki](https://minecraft.wiki/w/Data_component)
- `max_stack_size`: int 1 to 99; "If it has a value greater than 1 (if the item can be stacked), cannot be combined with
  `max_damage`"; removed = behaves as 1. `max_damage`: positive int; absent = cannot take damage. `damage`: counts uses
  **consumed**, default 0. `unbreakable`: no durability loss, bar hidden. — [Data component format](https://minecraft.wiki/w/Data_component_format) (offset 100000 section)
- `tool`: `default_mining_speed` (float, 1.0), `damage_per_block` (int, 1), `can_destroy_blocks_in_creative` (true),
  `rules: [{ blocks: id | #tag | list, speed?, correct_for_drops? }]`; "If a field is overridden by multiple matched rules,
  the one that comes first in the list is chosen." — [Data component format/tool](https://minecraft.wiki/w/Data_component_format/tool)
- `weapon`: `item_damage_per_attack` (1), `disable_blocking_for_seconds` (0); attack damage itself comes from
  `attribute_modifiers`. `use_cooldown`: `seconds`, optional `cooldown_group`. `use_remainder`: an item stack that replaces
  the used item (bowl after stew). `repairable`: `items` (item, list or `#tag`). `repair_cost`, `rarity`
  (`common|uncommon|rare|epic`), `item_name` (default name, present on all items) vs `custom_name` (player-set), `lore`
  (max 256 lines). — [Data component format](https://minecraft.wiki/w/Data_component_format)
- `food` (`nutrition`, `saturation`, `can_always_eat`); `consumable` (`consume_seconds` 1.6, `animation` eat/drink/…,
  `on_consume_effects`); `equippable` (`slot` head/chest/legs/feet/body/mainhand/offhand/saddle, `asset_id`,
  `allowed_entities`, `dispensable`, `swappable`, `damage_on_hurt`, `equip_on_interact`); `attribute_modifiers` (`id`,
  `type`, `slot`, `operation` add_value/add_multiplied_base/add_multiplied_total, `amount`); `enchantments`;
  `custom_data` ("key-value pairs of any custom data not used by the game"); `item_model`; `damage_resistant`;
  `blocks_attacks`. — [Data component format](https://minecraft.wiki/w/Data_component_format)
- Tool materials are a code-side bundle: `ToolMaterial(incorrectBlocksForDrops tag, durability, speed, attackDamageBonus,
  enchantmentValue, repairItems tag)`; `new Item.Properties().sword(MATERIAL, attackDamage, attackSpeed)`. — [Fabric docs, Custom Tools](https://docs.fabricmc.net/develop/items/custom-tools)
- Item appearance lives in a separate client file: item model definitions in `assets/<ns>/items/<id>.json` (since
  1.21.4), pointed to by the `item_model` component, with model types `model`, `composite`, `condition`, `select`,
  `range_dispatch`, `special`. — [Items model definition, Minecraft Wiki](https://minecraft.wiki/w/Items_model_definition)

**Minecraft Bedrock (item JSON components)**
- Item file = `minecraft:item` with `description` and `components`; ~50 components including `max_stack_size`,
  `durability`, `digger`, `damage`, `food`, `fuel`, `wearable`, `block_placer`, `entity_placer`, `repairable`,
  `enchantable`, `cooldown`, `use_modifiers`, `use_animation`, `hand_equipped`, `allow_off_hand`, `icon`,
  `display_name`, `rarity`, `glint`, `tags`, `throwable`, `projectile`, `shooter`, `should_despawn`, `storage_item`,
  `stacked_by_data`; `custom_components` is deprecated in favour of the V2 syntax. — [Item Components list, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponentlist)
- `minecraft:durability`: `max_durability` (required, ≥ 0), `damage_chance` {min,max} percent (default 100). — [minecraft:durability](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponents/minecraft_durability)
- `minecraft:digger`: `destroy_speeds: [{ block: name | {name, states, tags query}, speed (integer) }]`, `use_efficiency`
  (default false). — [minecraft:digger](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponents/minecraft_digger)
- Script item components: `onUse`, `onUseOn`, `onMineBlock`, `onHitEntity`, `onConsume`, `onCompleteUse`,
  `onBeforeDurabilityDamage` (and pre-release `onReleaseUse`); each handler receives the event plus
  `CustomComponentParameters` from the item JSON; the component "must be bound using the ItemComponentRegistry". — [ItemCustomComponent, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/itemcustomcomponent)
- Registration happens in `system.beforeEvents.startup`, then the component id is referenced from item JSON; requires
  format version ≥ 1.21.90 (secondary mirror of the official API docs). — [jaylydev Script API mirror, ItemComponentRegistry](https://jaylydev.github.io/scriptapi-docs/1.26.50/classes/_minecraft_server.ItemComponentRegistry.html)

**Vintage Story (itemtypes / CollectibleType)**
- "Any json file inside the "assets/itemtypes" folder will be loaded as an itemtype"; all item properties come from
  `CollectibleType` and `RegistryObjectType`. — [ItemType JSON docs](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.ItemType.html)
- `Tool` ("this item will be classified as given tool"), `ToolTier` (default 0: "can mine any blocks with the same or
  lower tier than this. If this object is a weapon, this also determines the object's damage tier"), `MiningSpeed`
  ("Modifies how fast the player can break a block when holding this item"), `Durability` (0; "Item disappears at
  durability 0"), `DamagedBy`, `MaxStackSize` (default **1**), `Attributes` ("Custom Attributes that're always associated
  with this collectible"), `Behaviors`, `StorageFlags`, `TransitionableProps` (turns into another item over time),
  `NutritionProps`, `CombustibleProps`, `AttackPower` (0.5), `HeldTpHitAnimation`, `CreativeInventory`, `MatterState`,
  `HeldSounds`, `GuiTransform`. — [CollectibleType JSON docs](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.CollectibleType.html)
- The older wiki page (marked outdated) gives `maxstacksize` default **64**, `miningspeed` as a map "for each block
  material" (materials "hard-coded into blocks"), tool enum Knife 0, Pickaxe 1, Axe 2, Sword 3, Shovel 4, Hammer 5, …
  Hoe 10, Saw 11, and `attributes` values "are final and cannot be modified". — [Item Json Properties, VS Wiki](https://wiki.vintagestory.at/Modding:Item_Json_Properties). **Conflict**: default stack 64 (wiki) vs 1 (current API docs); the API docs are newer.

**Luanti**
- Three item kinds: nodes ("the placeable item form of a node"), craftitems, tools (have wear, cannot stack); special
  `"unknown"` represents unregistered items, `""` is the empty hand. Amount 0 to 65535; tool wear 0 to 65535. Itemstring
  `<identifier>[ <amount>[ <wear>[ <metadata>]]]`. — [Items, Luanti API](https://api.luanti.org/items/)
- Item definition: `stack_max` default 99, range [1, 65535]; `range` 4.0; `tool_capabilities`; `node_placement_prediction`;
  `node_dig_prediction` (default `"air"`); `groups`; `sound.breaks`/`eat`; callbacks `on_place`, `on_secondary_use`,
  `on_drop`, `on_pickup`, `on_use` ("Defining it stops normal client-side punching and digging"), `after_use` (replaces
  default wear handling); `inventory_image`/`wield_image` (empty = 3D render of the node). — [Definition tables, Luanti API](https://api.luanti.org/definition-tables/)

**Veloren (Rust, RON items)**
- `ItemDef { item_definition_id (asset path), legacy_name, kind: ItemKind, quality: Quality, tags, slots, ability_spec }`;
  `ItemKind = Tool | ModularComponent | Lantern | Armor | Glider | Consumable{kind, effects, container} | Utility |
  Ingredient (deprecated) | TagExamples | RecipeGroup | Quest`; `Quality` Low…Artifact, Debug (ordered); stackable =
  Consumable/Quest/Ingredient/Utility/throwables, `max_amount` = `u32::MAX` if stackable else 1; network sends only the
  definition id string. — [veloren common/src/comp/inventory/item/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/inventory/item/mod.rs)
- Example RON: `ItemDef(legacy_name: "Stone Pickaxe", kind: Tool((kind: Pick, hands: Two, stats: (equip_time_secs: 0.3,
  power: 1.0, effect_power: 1.0, speed: 1.0, range: 1.0, energy_efficiency: 1.0, buff_strength: 1.0))), quality: Low,
  tags: [CraftingTool], ability_spec: None)`. — [pickaxe_stone.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/common/items/tool/pickaxe_stone.ron)

**Factorio (data-driven prototypes)**
- `ItemPrototype`: `stack_size` (required; must be 1 with the `not-stackable` flag), `place_result` (entity it builds),
  `place_as_tile`, `fuel_value`/`fuel_categories`, `burnt_result`, `spoil_ticks`/`spoil_result`, `weight` (computed from
  recipes), `flags`, `subgroup`/`order`, `icons`. — [ItemPrototype, Factorio API](https://lua-api.factorio.com/latest/prototypes/ItemPrototype.html)

**Hytale** (community sources only, flag as uncertain)
- Items are created in the asset editor by cloning a base asset, with a "Unique Asset ID" (e.g. `Ore_Bloomsteel`),
  translation keys derived from it, a "Tool" section with durability loss and per-gather-type "Power", and blocks are
  also "Item" assets with drops under "Behavior → Gathering → Breaking"; the article warns Hytale is Early Access and
  labels may change. — [CurseForge blog, Hytale item IDs](https://blog.curseforge.com/hytale-item-ids/)
- Community references disagree on field names (`MaxStack` vs `maxStack`, `MaxDurability` vs `durability`) and paths
  (`Server/Item/Items/<Category>/<Id>.json`). — [search summary: nevesb Hytale modding docs](https://nevesb.github.io/hytale-modding-docs), [ijaco25 guide](https://ijaco25.github.io/guides/hytale_json_systems_review/) (not fetched directly; nevesb item page returned 404)

**MMOs (templates vs instances)**
- WoW/AzerothCore `item_template`: `entry`, class/subclass, `Quality`, `Flags`, buy/sell price, `InventoryType`,
  requirements, `maxcount` ("Maximum number of copies of this item which a player can have"), `stackable` ("The number of
  copies of this item that can be stacked in the same slot"), stats ×10, damage, `spellid_1..5` with trigger
  (use/on equip/chance on hit), charges, cooldowns, `bonding`, `MaxDurability`, `RandomProperty`/`RandomSuffix`,
  `ScriptName` ("The name of the script that the item should use"). — [AzerothCore item_template](https://www.azerothcore.org/wiki/item_template)
- Terraria modifiers: one prefix per item, categories by item type (universal, common, melee, ranged, magic, summon,
  accessories); up to 75% chance of a random modifier when crafted/dropped/found; reforge "will never leave an item
  without a modifier"; modifiers change value and can shift rarity by up to two tiers. — [Modifiers, Terraria Wiki](https://terraria.wiki.gg/wiki/Modifiers)

### Inferences
- Component-style optional fields (each concern present or absent, validated, with defaults) are the shared modern
  shape; it maps directly onto RON structs with `Option` fields and `#[serde(deny_unknown_fields)]` (ADR 0009 rule).
  [inference]
- Bundles such as Minecraft's `ToolMaterial` show the copy-paste problem a "wooden/stone/iron × 6 tools" matrix creates;
  in data it is solved by templates (`parent`) or variants (VS `variantgroups`), both deferred by ADR 0011's amendment.
  With six wooden tools only, copy-paste is acceptable at first. [inference]
- Appearance and gameplay split (Minecraft 1.21.4 item model definitions, Bedrock `icon`) matches our ADR 0022 block
  split: item gameplay files in `items/`, item appearance (icon, held model) in `assets/items/` on the client. [inference]

### Gaps
- No official Hytale item schema could be fetched; all Hytale details are community-sourced.
- Bedrock `wearable`, `food`, `max_stack_size` component pages were not opened individually (only the list descriptions).

---

## Q2. Item stack vs item instance: how is per-instance data stored, and when do stacks merge?

### Takeaway
All engines store **a reference to the definition + a count + an optional per-instance delta**. Minecraft stores only
non-default components (a patch over the type's defaults); Vintage Story a per-stack attribute tree; Luanti a wear value
and a string metadata map; Veloren an SQL row per item (stack or single) with a JSON `properties` column; WoW an
`item_instance` row per stack with a `count` and instance columns (creator, enchantments, random property, durability).
Stacks merge only when they are **identical** (same type, same instance data) and the sum fits the max stack; items with
durability never stack (Minecraft forbids `max_stack_size > 1` with `max_damage`; Luanti tools cannot stack).

### Cited Findings
- Minecraft: per-stack `components` hold only non-default values; defaults are not saved per stack. — [Data component, Minecraft Wiki](https://minecraft.wiki/w/Data_component)
- Minecraft wire format: a slot is `count`, `item id` (registry VarInt), number of components to add, number to remove,
  then `(component type, data)` and removed types — i.e. the patch itself crosses the network. A "Hashed Slot" variant
  replaces component data with CRC32C hashes and "is currently only used in the click container packet". — [Java Edition protocol/Slot data](https://minecraft.wiki/w/Java_Edition_protocol/Slot_data)
- Minecraft Click Container: `State ID` = "The last received State ID"; changed slots are "New data for this slot, in the
  client's opinion"; the server resends mismatched slots, and if the State ID does not match "it will instead send a full
  Set Container Content". — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- The reason for hashed slots (since 1.21.5) is not documented; Azalea notes component hashing needs registry context. — [Azalea s_container_click.rs](https://azalea.matdoes.dev/src/azalea_protocol/packets/game/s_container_click.rs.html) (search result only)
- Minecraft stack sizes: "Most items stack up to 64, while some items stack to 16 … or do not stack at all, like items
  with durability"; "All items can stack up to 99 [JE only] or 127 [BE only] using components or commands"; 24w09a
  "Stack size is now limited to the maximum stack size of the item"; 24w12a "Added `max_stack_size` component";
  drag-placing works "only with slots that are empty or contain identical items". — [Stack, Minecraft Wiki](https://minecraft.wiki/w/Stack)
- Minecraft item entities merge when two stackable items "of the same type" are within a `0.5×0.25×0.5` box and the sum
  ≤ max stack; checked every 40 ticks (2 ticks across block boundaries); despawn after 6000 ticks. — [Item (entity), Minecraft Wiki](https://minecraft.wiki/w/Item_(entity))
- Spigot maintainers: two items that do not stack in Minecraft are not equal ("These two items will not stack with each
  other, therefore the behaviour seems correct"). — [SPIGOT-7995 / search summary](https://hub.spigotmc.org/jira/browse/SPIGOT-7995) (secondary; vanilla `isSameItemSameComponents` source not fetched)
- RuneScape: "Items only share a stack if they are exactly identical" (potions with different doses stay separate);
  banknotes are stackable stand-ins for non-stackable items, up to 2,147,483,647 per stack. — [Banknote, RuneScape Wiki](https://runescape.wiki/w/Banknote)
- Vintage Story `ItemStack.Attributes`: "Attributes assigned to this particular itemstack which are saved and
  synchronized"; `TempAttributes`: "not synchronized, not saved"; `Equals` ("both stacks exactly match", with an
  `ignoreAttributeSubTrees` parameter) and `Satisfies` ("ignores additional attributes of the sourceStack"). — [VS API ItemStack](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.ItemStack.html)
- Luanti: tools cannot have amount > 1; wear 0 to 65535; per-stack metadata serialized at the end of the itemstring. — [Items, Luanti API](https://api.luanti.org/items/)
- Veloren `Item { item_id (DB identity, assigned when first saved), item_base, components (modular parts), amount:
  NonZeroU32, slots (items inside a bag), item_config, hash, durability_lost: Option<u32> }`; `put_in_world` resets the id
  so a dropped item gets a new record when picked up. — [veloren item/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/inventory/item/mod.rs)
- Veloren SQLite schema (migration V16): `item(item_id INTEGER PK REFERENCES entity, parent_container_item_id INTEGER NOT
  NULL REFERENCES item, item_definition_id TEXT NOT NULL, stack_size INTEGER NOT NULL, position TEXT NOT NULL)`, unique
  index on `(parent_container_item_id, position)`, index on `item_definition_id`. — [V16__item_persistence.sql](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V16__item_persistence.sql)
- Veloren V51: `ALTER TABLE item ADD properties TEXT NOT NULL DEFAULT '{}'`; `DatabaseItemProperties { durability:
  Option<NonZeroU32> }` with the comment "Adding new fields is generally safe as long as they are optional. Renaming or
  removing old fields will require a migration." and a test that `"{}"` always loads. — [V51__item_durability.sql](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V51__item_durability.sql), [json_models.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/json_models.rs)
- Veloren save/load: `stack_size` saved as the amount only if stackable, else 1; on load an out-of-range value errors
  ("Invalid item stack size…"); a FIXME notes a failed `set_amount` aborts instead of returning the overflow; two rows for
  one slot error "Inserted an item into the same slot twice"; overflow goes to overflow slots. — [conversions.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/conversions.rs)
- Veloren MR 1342 moved items into their own table, "Items are now stored individually as records", with a parent
  container reference. — [Veloren MR 1342 (search summary)](https://gitlab.com/veloren/veloren/-/merge_requests/1342)
- WoW/AzerothCore `item_instance`: `guid` ("unique for each item instance"), `itemEntry` → `item_template.entry`,
  `owner_guid`, `creatorGuid`, `giftCreatorGuid`, `count` ("Current number of item copies in the stack"), `duration`,
  `charges`, `flags` (soulbound, wrapped, refundable…), `enchantments`, `randomPropertyId`, `durability`, `playedTime`,
  `text`; covers bags, bank, auction house, guild bank and mail. — [AzerothCore item_instance](https://www.azerothcore.org/wiki/item_instance)
- EVE Online: `typeID` is the kind of item; the assets API's `itemID` is unique per instance (three identical
  afterburners share a typeID, have three itemIDs). — [EVE forums via search summary](https://forums-archive.eveonline.com/topic/430110) (secondary; ESI `is_singleton` not verified)

### Inferences
- **"Every item has a unique `ItemId`" (INV-08) is satisfiable with one row per stack**, as WoW (`guid` + `count`) and
  Veloren (`item_id` + `stack_size`) do: the identity is the stack row; splitting a stack creates a new row/id, merging
  deletes one, both in one transaction with `item_events` rows. One row per individual unit would make 64 stone = 64 rows
  with no gain. [inference]
- **Per-instance data = a patch over the definition**, never a copy of definition values (Minecraft's rule). Consequence:
  a pack that rebalances `durability` or `tool.speed` changes every existing item at once, with no migration. Store
  "durability used" (Minecraft `damage` counts consumed uses; Veloren `durability_lost`) rather than "remaining".
  [inference]
- Storage format for the patch: Veloren's `properties TEXT NOT NULL DEFAULT '{}'` (JSON, all fields optional) is the
  closest precedent for us (Rust + SQLite + serde) and keeps patches inspectable and migratable in SQL (`json_extract`).
  [inference]
- Merging rule for us: same type name ∧ equal patch ∧ sum ≤ `max_stack`; durability ⇒ `max_stack = 1` enforced by
  validation (Minecraft constraint). [inference]
- The Minecraft "state id + client's opinion + full resync on mismatch" container protocol is the reference for our
  inventory intents, matching the "revision, reject and resync" design already in `block_entities.md` Q5. [inference]

### Gaps
- Vanilla Minecraft's exact stack-equality method (`ItemStack.isSameItemSameComponents`) was not read in source; the
  "identical components" rule is supported by the Stack page's "identical items" wording and Spigot maintainers only.
- Why Mojang switched container clicks to hashed slots is undocumented.

---

## Q3. Block ↔ item relationship, tool tiers, mining speed vs hardness

### Takeaway
A placeable block has an **item form** with the same name (Minecraft block items; Bedrock `block_placer` with
`replace_block_item` requires the item id to match the block id; Luanti node items; Factorio `place_result`). Mining time
is always **block resistance ÷ tool speed**, with a "correct tool" gate deciding both speed and drops: Minecraft
(hardness × 1.5 correct / × 5 otherwise, per-tick damage `speed / hardness / 30` or `/100`), Vintage Story (block
`resistance` = seconds at mining speed 1, item `MiningSpeed` per material, `ToolTier` ≥ block's required tier), Luanti
(group ratings × tool `groupcaps.times`, `maxlevel` vs node `level`, uses × 3^leveldiff). Clients compute mining progress
locally and the server re-checks elapsed time.

### Cited Findings
- Bedrock `minecraft:block_placer`: `block`, `use_on` (≤ 256 block descriptors), `replace_block_item` ("the item will be
  registered as the item for this block. This item will be returned by default when the block is broken/picked. Note: the
  identifier for this item must match the block's identifier"). It can replace `minecraft:icon` by rendering the placed
  block. — [minecraft:block_placer, Microsoft Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponents/minecraft_block_placer)
- Luanti nodes are an item kind ("the placeable item form of a node"); `inventory_image` empty → 3D render of the node. — [Items](https://api.luanti.org/items/), [Definition tables](https://api.luanti.org/definition-tables/)
- Minecraft placing a block from an item saves the stack's non-default components into the block entity (e.g.
  `minecraft:container` → `Items`). — [Data component, Minecraft Wiki](https://minecraft.wiki/w/Data_component)
- Minecraft breaking: base time = hardness × 1.5 if the tool can harvest, × 5 otherwise; per tick `damage =
  speedMultiplier / blockHardness`, ÷ 30 if `canHarvest` else ÷ 100; instant if `damage >= 1`; Efficiency adds level²+1;
  Haste +20 %/level; underwater ×5, not on ground ×5; "a 6 tick (3⁄10 second) delay occurs before the next block begins to
  break". — [Breaking, Minecraft Wiki](https://minecraft.wiki/w/Breaking)
- Minecraft tool rules live on the tool, keyed by block tags, with `correct_for_drops`; tool materials carry an
  `incorrectBlocksForDrops` tag. — [Data component format/tool](https://minecraft.wiki/w/Data_component_format/tool), [Fabric Custom Tools](https://docs.fabricmc.net/develop/items/custom-tools)
- Bedrock tool speed lives on the item (`digger.destroy_speeds` per block or tag query) — [minecraft:digger](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponents/minecraft_digger); block side has
  `destructible_by_mining { seconds_to_destroy, item_specific_speeds }` (cited in `research_notes/Block system/block_data_model.md` Q3).
- Vintage Story: `ToolTier` "can mine any blocks with the same or lower tier"; `MiningSpeed` "Modifies how fast the player
  can break a block" — [CollectibleType](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.CollectibleType.html); `miningspeed` keyed by block material — [VS Wiki (outdated)](https://wiki.vintagestory.at/Modding:Item_Json_Properties); block
  `resistance` "Seconds to break the block at mining speed 1" and `requiredMiningTier` (cited in `block_data_model.md` Q3).
- Luanti tool capabilities: `full_punch_interval`, `max_drop_level`, `groupcaps = { group = { times = {[rating]=s},
  uses, maxlevel } }`, `damage_groups`, `punch_attack_uses`; times are "for nodes of the maximum level"; uses ×
  `3^leveldiff`; "The node cannot be dug if `leveldiff` is less than zero"; missing capabilities "default to the player's
  hand"; a digging time of 0 adds a 0.15 s delay between digs. — [Tool Capabilities, Luanti API](https://api.luanti.org/tool-capabilities/)
- Luanti: the digging-time formula is hardcoded, only its parameters change. — [List of hardcoded features, Luanti docs](https://docs.luanti.org/for-creators/list-of-hardcoded-features/) (search summary)
- Luanti digging flow: "the client sends the digging start event to the server … when the digging time elapsed, the client
  sends a digging completion event … The server uses this information for anticheat measurements"; "`dug_too_fast` cheat
  is passed to mods, see `register_on_cheat`, and digging aborts"; lag can cause false positives. — [Player-World Interaction, Luanti docs](https://docs.luanti.org/for-creators/player-world-interaction/)
- Luanti `node_dig_prediction` (default `"air"`: the client shows the node removed immediately) and
  `node_placement_prediction` (automatic for node items). — [Definition tables](https://api.luanti.org/definition-tables/)
- Minecraft Player Action: "Finished digging" is "Sent when the client thinks it is finished"; for instamine/creative the
  client does not send it, so the server must "calculate the block destruction speed server-side"; `Sequence` = "Block
  change sequence number (see Acknowledge Block Change)"; the glossary: the counter "handles latency to avoid applying
  outdated block changes to the local world" and reverts ghost blocks. Use Item On also carries a sequence. — [Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Veloren pickaxe: `Tool(kind: Pick, stats: (power, speed, …))` — mining tier is not a field of the pick in this file. — [pickaxe_stone.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/common/items/tool/pickaxe_stone.ron)
- Hytale (community): tool `Specs` with per-`GatherType` `Power`, block drops under Gathering/Breaking. — [CurseForge blog](https://blog.curseforge.com/hytale-item-ids/) (uncertain)

### Inferences
- ADR 0021 already put the requirement on the block ("Mining: break time, tool tier, material", sent to the client), as
  VS and Luanti do. The item side then needs only `tool: (class, tier, speed)`. Minecraft-style per-tool rule lists are
  not needed until a tool must be fast on an arbitrary block set; tags can add that later without breaking files.
  [inference]
- Make the formula **integer and tick-based** so `game_sim` computes the same progress on client (progress bar,
  prediction) and server (validation): block `mining.ticks` at hand speed (VS "seconds at speed 1", converted to ticks at
  30 Hz), tool `speed` in percent, `effective = ceil(ticks × 100 / speed)` when correct, else `ticks × penalty`; no
  floats, per INV-05/ADR 0007. [inference]
- Server validation: accept "finished" only if server-observed elapsed ticks since a validated "start" ≥ effective −
  tolerance (Luanti `dug_too_fast`, Minecraft's server-side speed calculation); the tolerance is a config tunable
  (INV-22). Block changes are predicted with a sequence number and acked/reverted (Minecraft `block_changed_ack`,
  Luanti `node_dig_prediction`). [inference]
- Block items: synthesise an item per placeable block with the **same name**, placing the block's default state; all
  states share one item (Terasology families; ADR 0021 states are ids, but the item names the block). An explicit
  `items/<stem>.ron` with the block's name replaces the synthesised one (Bedrock `replace_block_item` rule). Item and block
  names live in separate registries, so `core:stone` the item and `core:stone` the block do not collide. [inference]

### Gaps
- Luanti's exact level-difference speed divider and `dug_too_fast` tolerance were not found in docs.
- Minecraft's `block_changed_ack` packet text was not reached (page truncation); only the glossary entry was read.

---

## Q4. Tags, recipes, loot tables

### Takeaway
Tags are data-defined sets that merge across packs (`replace: false` by default); recipes and loot tables are separate
data files that reference items and tags by name. Recipes are typed (shaped, shapeless, cooking, cutting, smithing);
loot tables are pools of weighted entries with conditions and functions. All three are server data; Minecraft sends
recipes to the client for the recipe book.

### Cited Findings
- Tag JSON: `values` (ids, `#tag` references, or `{id, required}`), `replace` (default false: "the tag's values are
  appended to lower-priority data packs' versions"; true replaces); files in `data/<ns>/tags/<registry>/`. — [Tag (Java Edition), Minecraft Wiki](https://minecraft.wiki/w/Tag_(Java_Edition))
- Item tags such as `axes` (7 values) feed `enchantable/*`, `breaks_decorated_pots`; `*_tool_materials` tags list repair
  items ("Items in this tag can be used to repair copper tools in an anvil"). — [Item tag (Java Edition)](https://minecraft.wiki/w/Item_tag_(Java_Edition))
- Recipes: one JSON per recipe in `data/<ns>/recipe/` with a `type`: `crafting_shaped` (`pattern` ≤ 3 rows, `key`),
  `crafting_shapeless` (1 to 9 `ingredients`), `smelting`/`blasting`/`smoking`/`campfire_cooking` (`ingredient`,
  `cookingtime`, `result`, `experience`), `stonecutting`, `smithing_transform`/`smithing_trim`, special types with built-in
  logic; ingredients are an item id, `#tag` or a list; result `id`, `count`, optional `components`; later packs replace a
  same-id recipe; recipes unlock into the recipe book. — [Recipe (Java Edition), Minecraft Wiki](https://minecraft.wiki/w/Recipe_(Java_Edition))
- Vintage Story grid recipes: `ingredientPattern` (rows separated by commas, `_` empty) with `width`/`height`,
  `ingredients` keyed by letter (`type` item|block, `code`), `*` wildcard matching any variant, `name` capture reused as
  `{wood}` in the output, `isTool` + `toolDurabilityCost` for tools that lose durability, `output`, `shapeless`. — [Grid Recipes Guide, VS Wiki](https://wiki.vintagestory.at/Modding:Grid_Recipes_Guide)
- Loot tables: root `type`, `pools` (`rolls`, `bonus_rolls`, `entries`, conditions, functions); entries `item`,
  `loot_table`, `dynamic`, `empty`, `tag`, composites `group`/`alternatives` ("Extracts only the first successful
  entry")/`sequence`, with `weight` and `quality`; a `blocks` folder for block drops. — [Loot table, Minecraft Wiki](https://minecraft.wiki/w/Loot_table)
- Luanti item `groups` map group names to integer ratings. — [Definition tables](https://api.luanti.org/definition-tables/)
- ADR 0011 (project): mergeable collections such as tags "will merge by default, with an explicit `replace: true`". — `docs/adr/0011-packs-et-manifeste.md`

### Inferences
- Tags are needed as soon as recipes say "any plank" or a tool class covers a block family; until then the block-side
  `tool` class suffices. Use the Minecraft tag shape in RON (`tags/items/<stem>.ron`, `tags/blocks/<stem>.ron`, `values`,
  `replace`), which ADR 0011 already anticipates. [inference]
- Recipes and loot tables are their own folders and ADR; the first block drops need only `drops: Item | None` (ADR 0021
  "Drops" row, block note Q3). [inference]

### Gaps
- Exact Minecraft loot condition and function lists (match_tool, survives_explosion, set_count…) were not fetched
  (separate wiki pages).

---

## Q5. Behaviour composition (use, attack, consume, place, equip), script hooks, client prediction

### Takeaway
Engines keep a closed set of built-in item behaviours selected by data (Minecraft components, Bedrock components, VS
`Behaviors`, Luanti default callbacks such as `core.item_place`) and add script hooks for custom logic: Bedrock item custom
components (`onUse`, `onUseOn`, `onMineBlock`, `onHitEntity`, `onConsume`, `onCompleteUse`,
`onBeforeDurabilityDamage`), Luanti callbacks (`on_use`, `on_place`, `on_secondary_use`, `on_drop`, `on_pickup`,
`after_use`), WoW `ScriptName` and spell triggers. Client prediction covers mining progress, placement and removal of
blocks (with sequence numbers and rollback), and inventory clicks (client opinion + server state id).

### Cited Findings
- Bedrock item script hooks and parameters passing — [ItemCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/itemcustomcomponent).
- Luanti callbacks and defaults; `on_use` "stops normal client-side punching and digging"; `after_use` "replaces the
  default tool wear handling". — [Definition tables](https://api.luanti.org/definition-tables/)
- VS `Behaviors`: "Modifiers that can alter the behavior of the item or block, mostly for held interactions". — [CollectibleType](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.CollectibleType.html)
- WoW spell triggers (Use, On Equip, Chance on Hit), charges (negative = destroy at 0), per-spell and category cooldowns,
  `ScriptName`. — [AzerothCore item_template](https://www.azerothcore.org/wiki/item_template)
- Minecraft `use_cooldown` with `cooldown_group` (shared cooldowns). — [Data component format](https://minecraft.wiki/w/Data_component_format)
- Prediction: Luanti `node_dig_prediction`/`node_placement_prediction` — [Definition tables](https://api.luanti.org/definition-tables/); Minecraft dig/place sequence numbers — [Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets).
- Project: ADR 0013 hooks run server-side only and return commands validated like client intents; items go through the
  transactional path (INV-08); ADR 0021 uses a closed RON enum of behaviours plus `script("ns:name", params)` validated
  against a schema exported by the Wasm module, and a per-id "has hook" bitset. — `docs/adr/0013-…md`, `docs/adr/0021-block-definition-model.md`

### Inferences
- Mirror ADR 0021 for items: engine behaviours are **typed optional fields** (each concern at most once: `tool`,
  `durability`, `places`, later `consumable`, `equippable`, `weapon`), and mod logic is `scripts: [script("ns:name",
  (..))]` with server-only hooks `on-use`, `on-use-on`, `on-mine-block`, `on-hit-entity`, `on-consume` (Bedrock's set,
  renamed to WIT kebab-case). [inference]
- What the client must predict, hence what the snapshot must carry: `max_stack` (client-side stacking display, inventory
  click prediction), `durability` max (wear bar), `tool` (mining progress), `places` (placement prediction), later
  `use_cooldown` and consume time (animations). Never scripts, loot or recipes' server-only conditions. [inference]
- A scripted `on-use` is unpredicted: the client plays the swing and waits for replication (ADR 0013 "corrected by
  replication after a round trip"). [inference]

### Gaps
- No primary source found on how Bedrock predicts script-driven item use client-side.

---

## Q6. Versioning and migration of item definitions and persisted item data

### Takeaway
Engines handle pack changes with three tools: (1) **aliases** (old name → new name, resolved at load: Luanti
`register_alias`, Forge missing-mapping "remap" stored in `level.dat`); (2) **explicit data migrations** (Minecraft
DataFixerUpper schemas + fixes keyed by `DataVersion`; Veloren SQL migrations such as `UPDATE item SET
item_definition_id = … WHERE …`); (3) **unknown placeholders** that keep the name so re-adding the pack restores content
(Luanti `"unknown"` item; VS keeps leftover codes; our ADR 0009 unknown block). Deleting unknown content (Forge default)
is the lossy alternative.

### Cited Findings
- DataFixerUpper: "A set of utilities designed for incremental building, merging, and optimization of data
  transformations", "Created for converting the game data for Minecraft: Java Edition between different versions";
  Schema = "set of type definitions", DataFix = "a rewrite rule between types", DataFixerBuilder builds an optimized
  converter. — [Mojang/DataFixerUpper](https://github.com/Mojang/DataFixerUpper)
- `DataVersion`: an "ever-increasing positive integer" stored in chunks, player data, `level.dat` and other files; the game
  warns a world "may become corrupted" when opened by an older client. — [Data version, Minecraft Wiki](https://minecraft.wiki/w/Data_version)
- Luanti aliases: `register_alias(alias, original_name)` "can be used for maintaining backwards compatibility";
  `register_alias_force` unregisters an existing item with the alias name. — [Aliases, Luanti API](https://api.luanti.org/aliases/)
- Luanti `"unknown"` special item represents unregistered items. — [Items, Luanti API](https://api.luanti.org/items/)
- Forge missing mappings: per entry ignore / warn / remap / fail; remap stores an alias in `level.dat`; without remap
  the default deletes missing content after a backup (forum sources, possibly dated). — [Forge forums (search summary)](https://forums.minecraftforge.net/topic/119698-intentionally-remapping-blocks-removing-entities-as-part-of-uninstalled-mod-cleanup)
- Third-party remappers rewrite "recipes, loot tables, tags, NBT data in inventories and containers" (RemapIDs). — [RemapIDs, Modrinth](https://modrinth.com/mod/remap-ids)
- Vintage Story keeps leftover ids of uninstalled mods (community poster's assumption: so content returns if the mod
  returns; no developer statement). — [VS forum](https://www.vintagestory.at/forums/topic/21024-leftover-item-codes-from-uninstalled-mods/) (weak source)
- Veloren: 71 SQL migrations, many item renames/fixes (`V17__move_sceptres`, `V21__shinygem_to_diamond`,
  `V26__weapon_replacements`, `V35__rename_craftsman_hammer`, `V65__rename_helmet_to_head`, `V23__purge_duplicate_items`,
  `V36__deduplicate_items`); V35 is a single `UPDATE item SET item_definition_id = 'common.items.tool.craftsman_hammer'
  WHERE item_definition_id = 'common.items.crafting_tools.craftsman_hammer'`. — [Veloren migrations folder (GitLab API listing)](https://gitlab.com/veloren/veloren/-/tree/master/server/src/migrations), [V35](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V35__rename_craftsman_hammer.sql)
- Veloren load path: a missing definition makes `get_item_from_asset` return "Error loading item asset" and the
  conversion fails (no placeholder). — [conversions.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/persistence/character/conversions.rs)
- Project: ADR 0009 stores item types by name in SQL, plans aliases "old:name -> new:name" in data, and keeps unknown
  blocks with their name; INV-16 says "In the SQL database, an item type is stored by name". — `docs/adr/0009-…md`, `docs/INVARIANTS.md`

### Inferences
- Because items are stored by **name** in SQL and never in chunk blobs (ADR 0006/0009, `block_entities.md` Q4), item
  numeric ids never touch disk: the runtime `ItemTypeId` can be assigned fresh at every server start (sorted by name, in
  pack order) and shipped in the snapshot. **No append-only world table and no 65,536 lifetime budget are needed for
  items**, unlike blocks. [inference]
- A stored name without a definition loads as an **unknown item** that keeps its name, count and patch, cannot be used,
  placed or crafted, can be moved, stored and destroyed by the owner, and is restored when the pack returns. Never delete
  on load (Forge's default loses items; Veloren fails the whole load). [inference]
- Renames: `aliases` in pack data resolve at load (cheap, reversible); a later SQL migration can rewrite rows for good
  (Veloren V35 style). Definition field changes need nothing (patch model). Patch schema changes: optional fields only,
  `{}` always loads (Veloren test); a breaking patch change = a numbered migration. If `durability` shrinks below a
  stored "used" value, clamp on load to `max − 1` rather than destroying the item. Mod-owned patch entries of a missing
  pack are kept verbatim. [inference]

### Gaps
- No primary source on how Minecraft handles an item stack whose id is unknown on load (vanilla, no mods).

---

## Q7. Recommendation for our project: item data model, snapshot split, staged plan, ADRs

### Takeaway
Adopt **definitions as RON component-style files** (`content/<pack>/items/<stem>.ron`, id `<pack>:<stem>`), **block
items synthesised** from placeable blocks, **one SQL row per stack** carrying `ItemId`, type name, count and an optional
JSON **patch** of per-instance data, a **block-side mining requirement + item-side tool capability** integer formula shared
by client prediction and server validation, a runtime-only `ItemTypeId`, an unknown-item placeholder plus aliases for
migration, and ship it in stages behind 3 ADRs (item definitions, inventory persistence, inventory protocol) plus
amendments of ADR 0021, 0022, 0012 and 0006.

### Cited Findings
(Recommendations below rest on the findings of Q1 to Q6; project facts from `docs/adr/*` and `docs/INVARIANTS.md`.)
- Minecraft components / patch model — [Data component](https://minecraft.wiki/w/Data_component); Veloren SQLite item
  rows and JSON properties — [V16](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V16__item_persistence.sql), [V51](https://gitlab.com/veloren/veloren/-/raw/master/server/src/migrations/V51__item_durability.sql); WoW stack rows — [item_instance](https://www.azerothcore.org/wiki/item_instance); VS tier + speed — [CollectibleType](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.CollectibleType.html); Minecraft breaking formula — [Breaking](https://minecraft.wiki/w/Breaking); Bedrock block item naming — [block_placer](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponents/minecraft_block_placer); Bedrock item hooks — [ItemCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/itemcustomcomponent); Luanti aliases/unknown — [Aliases](https://api.luanti.org/aliases/), [Items](https://api.luanti.org/items/).

### Inferences

**1. Identities (three, like blocks, but one is not persisted).**

| Identity | Type | Where | Notes |
|---|---|---|---|
| Item type name | `core:wooden_pickaxe` | files, SQL `items.type_name`, `item_events` | stable; INV-16 |
| Item type runtime id | `ItemTypeId(u16)` newtype | memory, network, snapshot | assigned at startup (pack order, then name); **not persisted** |
| Item (stack) instance id | `ItemId(i64)` newtype | SQL PK, network, `item_events` | unique, never reused (INV-08); split = new id |

Naming warning: ADR 0006 and the glossary already use `ItemId` for the **instance**; the type id must be named
`ItemTypeId` (or `ItemKindId`), never `ItemId`, to avoid a silent mix-up.

**2. Definition file, fields grouped by concern** (`content/<pack>/items/<stem>.ron`, `deny_unknown_fields`, every field
optional unless marked; fields arrive with their feature, ADR 0021 rule):

| Concern | Fields | Consumer | Snapshot? | Stage |
|---|---|---|---|---|
| Identity | id from path; `tags` (later) | all | yes | I0 |
| Stacking | `max_stack: u16` (default 64, range 1..=999 [inference, to decide]; must be 1 if `durability`) | sim, server, client | yes | I0 |
| Placement | `places: "core:stone"` (block name; default state; `orientable` from the block's behaviours fills the state) | sim (prediction), server | yes | I0 |
| Tool | `tool: (class: "core:pickaxe", tier: 1, speed: 200)` (speed in percent of hand) | sim (progress), server | yes | I1 |
| Durability | `durability: (max: 59, per_block: 1, per_hit: 2)` | server; client for the wear bar | max yes | I3 |
| Weapon | `weapon: (damage, cooldown_ticks)` | server, client (animation) | yes | combat |
| Consumable | `consumable: (ticks, effects, remainder)` | server, client (animation) | partial | food |
| Equippable | `equip: (slot: "core:head")` | server, client | yes | armour |
| Fuel | `fuel_ticks` | server | no | furnace |
| Economy | `value`, `rarity` | server; rarity client (colour) | rarity only | later |
| Scripts | `scripts: [script("ns:name", (..))]` hooks `on-use`, `on-use-on`, `on-mine-block`, `on-hit-entity`, `on-consume` | server only | **no** | ADR 0013 runtime |

Presentation is a **client appearance file** (ADR 0022 analogue): `content/<pack>/assets/items/<stem>.ron` with
`icon` (texture or "render the block") and `held: "items/wooden_pickaxe"` (model asset) and later a display name key.
A block item with no appearance file renders its block (Bedrock `block_placer` icon rule, Luanti 3D node render).
The six Blockbench tools need: export to glTF/RON boxes, a `held` reference, and alignment to the `item_r` grip origin
(the `.bbmodel` files carry no `display` transforms; whether they are authored in character space at the `item_r` pivot
must be checked against the `voxel-character-art` convention).

**3. Block items.** Every block whose definition is placeable gets a synthesised item with the **same name** (`item:
Auto` default from `block_data_model.md`; `item: None` opts out, e.g. `core:air`, `core:bedrock`, liquids). All states of
a block share that item; placement chooses the state through the block's behaviours. An explicit `items/<stem>.ron` with
the block's name replaces the synthesised item and must `places` that block (validation error otherwise).

**4. Mining (consistent with ADR 0021 "Mining" row).**
- Block side: `mining: (ticks: 45, tool: "core:pickaxe", tier: 1, requires_tool: true)`; `ticks` = time at hand speed
  (VS "seconds at speed 1", in 30 Hz ticks); `requires_tool` = Minecraft "correct tool for drops".
- Item side: `tool: (class, tier, speed)`.
- `correct = item.tool.class == block.tool && item.tool.tier >= block.tier`; `effective_ticks = correct ?
  ceil(ticks × 100 / speed) : ticks × WRONG_TOOL_PENALTY` (Minecraft ratio 5/1.5 ≈ 10/3, as a pack/config tunable);
  drops only if `correct || !requires_tool`; `effective_ticks == 0` = instant. Pure integers in `game_sim` (INV-05),
  same function on client (progress bar, crack overlay, predicted removal with a sequence number) and server
  (validation: `elapsed ≥ effective − tolerance`, tolerance and the inter-break delay of Minecraft's 6 ticks are config,
  INV-22). Tool classes are names; validation warns when a block names a class no item provides.
- Durability loss (`per_block`) and the break → item grant are one SQL transaction with the `chunk_edits` journal row
  (`block_entities.md` Q4, ADR 0006 amendment).

**5. Stack vs instance, persisted.** One row per stack (WoW/Veloren):
`items(item_id INTEGER PRIMARY KEY, type_name TEXT NOT NULL, count INTEGER NOT NULL CHECK (count >= 1), location_kind,
location_id, slot, data TEXT NOT NULL DEFAULT '{}', UNIQUE(location_kind, location_id, slot))` plus `item_events`
(exact location model = inventory ADR). `data` is the **patch**: JSON of a typed struct with optional engine fields
(`durability_used`, `custom_name`, `crafted_by`, later `affixes`) and `mods: { "pack:key": value }` for mod data (capped
size, kept verbatim when the pack is missing). Stacks merge iff same `type_name` ∧ equal `data` ∧ sum ≤ `max_stack`;
merge and split are transactions with audit rows. Wire format: `(ItemId, ItemTypeId, count, Option<patch>)`, bounded
(count ≤ `max_stack`, patch size capped, INV-02/INV-19).

**6. Snapshot (ADR 0012 amendment).** Items in `ItemTypeId` order: name, `max_stack`, `places`, `tool`, `durability.max`,
`equip`, `weapon`/`consumable` timing, client-used tags; never scripts, loot, recipes' server-only data, fuel or economy
rules. They enter the content hash. Server-only fields go into `world_packs`' hash (as for blocks).

**7. Migration.** Unknown item placeholder (keeps name, count, data; inert); `aliases` in pack data (ADR 0009 "Alias,
later"); SQL migrations for permanent renames; patch fields optional only; clamp `durability_used` on load; no deletion.

**8. Staged plan (YAGNI).**

| Stage | Content | Needs |
|---|---|---|
| I0 | `items/` folder, `ItemEntry` + validation (errors collected with file and line), synthesised block items, `ItemTypeRegistry` in `game_content`/`game_voxel`-free crate placement to decide, snapshot + hash extension, client appearance files, the six wooden tools as data + held models | ADR "Item definition model"; ADR 0012 + 0022 amendments |
| I1 | Block `mining` fields + item `tool`; integer break formula in `game_sim`; client progress prediction; server validation; hotbar selection intent | ADR 0021 amendment (Mining row made concrete); protocol bump |
| I2 | Inventory persistence: `items` table, `ItemId`, `item_events`, unknown placeholder, break-grants-item transaction with `chunk_edits`, drops `Item | None` | ADR "Inventory and item persistence" (+ ADR 0006 amendment); `persistence-change` skill |
| I3 | Inventory protocol: intents with revision, full resync on mismatch, new `Ui` channel; durability + wear + tool breaking | ADR "Inventory protocol" (new channel requires an ADR, INV-06); `server-authority-review` |
| I4 | Tags files, recipes (shaped/shapeless grid, tag ingredients, tool durability cost), crafting table session | ADR "Recipes and tags" |
| I5 | Loot tables (pools, weights, conditions: tool class, tier), ground items as SQL rows | ADR "Loot tables" or fold into I4 |
| I6 | Item script hooks (Wasm, ADR 0013 runtime) | ADR 0013 WIT extension |
| Later | consumables/food, armour/equippable, weapons, rarity, random affixes (Terraria/WoW), templates/`parent` or variants for tool tiers, items inside items (bags, Veloren `parent_container_item_id`), stack sizes > 999 or banknote-style storage | each with its feature |

**9. ADRs to write.**
1. **Item definition model** (new): files, fields by concern, block items, `ItemTypeId` runtime-only, tool/mining
   model, snapshot split, unknown placeholder + aliases.
2. **Inventory and item persistence** (new, amends ADR 0006): stack rows, patch JSON, merge/split rules, location model,
   `item_events`, `chunk_edits` journal.
3. **Inventory protocol** (new, new `Ui` channel): intents, revision, resync, bounds.
4. Amendments: ADR 0021 (mining fields concrete, `item: Auto|None`), ADR 0022 (item appearance files), ADR 0012
   (items in snapshot and hash), later ADR 0013 (item hooks in WIT).
5. Later: recipes and tags; loot tables.

### Gaps
- `max_stack` default and upper bound are a design choice; sources range from 1 (VS API default) to 64 (Minecraft
  common, VS wiki), 99 (Minecraft cap, Luanti default), 65535 (Luanti max) and `u32::MAX` (Veloren stackables).
- Whether the item registry lives in `game_content` (data) with a thin runtime table in `game_voxel` or a new module
  must follow the crate rules (`game_sim` and `game_protocol` need `ItemTypeId`; `game_voxel` is the lowest crate) — a
  codebase decision, not researched here.
- Wrong-tool penalty, tier semantics ("cannot break" as Luanti/VS vs "slow and no drop" as Minecraft) are game-design
  choices; the plan above follows Minecraft for drops and keeps both values in data.
- No benchmark of JSON patch parsing cost per load; expected negligible at MMO inventory sizes (unmeasured).
