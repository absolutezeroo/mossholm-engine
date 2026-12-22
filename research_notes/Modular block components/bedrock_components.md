# Minecraft Bedrock Edition: the data-driven block model (components, traits, states, permutations, custom components, schema versioning)

Research date: 2026-12-13. Primary sources are Microsoft Learn (Minecraft Creator docs, pages dated in their front matter) and, as secondary source, the community Bedrock Wiki (wiki.bedrock.dev, which tracks format versions up to 1.26.70 at the time of reading). Each claim carries its source; anything inferred or not verified is marked. Designs are described, no code or assets copied.

## 1. The full current list of block components, their parameters, and client vs server side

### Takeaway
A Bedrock custom block is one JSON file: a `description` (identifier, `states`, `traits`, menu category) plus a root `components` object plus an optional `permutations` array; about 40 components are usable in 2026, each a small typed record with a "simple form" (bool, number or string) and an object form, plus a handful of legacy (pre-1.19.40) names and internal components creators cannot use. Microsoft does not publish a client/server split; it has to be inferred from what each component drives.

### Cited Findings

**The current public list** (Microsoft Learn components list, page updated 2026-08-25) — [MS Learn: Block Components list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist):
- `block_entity` — "Adds per-instance metadata for this block."
- `minecraft:chest_obstruction` — how the block reacts to a chest opening under it.
- `minecraft:collision_box` — area that collides with entities.
- `minecraft:connection_rule` — whether fences, walls, bars, glass panes may connect to this block.
- `minecraft:crafting_table` — turns the block into a crafting table (UI + recipes).
- `minecraft:destructible_by_explosion`, `minecraft:destructible_by_mining`.
- Destruction Particles — particles used when the block is destroyed.
- `minecraft:display_name` — localization key shown in inventory/hotbar.
- `minecraft:embedded_visual` — geometry + material used when embedded in another block (flower in a pot).
- `minecraft:entity_fall_on` — fall distance that triggers the `onEntityFallOn` script event.
- `minecraft:flammable`, `minecraft:flower_pottable`, `minecraft:friction` (0.0–0.9).
- `minecraft:geometry`, `minecraft:material_instances`, Item Visual (geometry + material for the item form).
- `minecraft:instrument_sound` — marked "currently experimental".
- `minecraft:light_dampening` (0–15), `minecraft:light_emission` (0–15).
- Liquid Detection, `minecraft:loot`, `minecraft:map_color`, `minecraft:movable` (pistons), Placement Filter, `minecraft:precipitation_interactions`, `minecraft:random_offset`.
- Redstone Conductivity, `minecraft:redstone_consumer`, `minecraft:redstone_producer`.
- `minecraft:replaceable` — "can be replaced when another block is placed in the same block position"; needed the Upcoming Creator Features toggle before format 1.21.60.
- `minecraft:selection_box`, `minecraft:support` (support shape), `minecraft:tick`, Transformation (translation/rotation/scale about the block centre).
- Legacy names still listed "(format_version < 1.19.40)": `block_light_absorption`, `block_light_emission`, `destroy_time`, `explosion_resistance`.
- **Internal/deprecated, "not usable in custom content"**: `bone_visibility` (as a standalone component), `breathability`, `custom_components`, `queued_ticking`, `random_ticking`, `unit_cube`.

**Parameters and rules per component** (Bedrock Wiki component reference, format 1.26.x) — [Bedrock Wiki: Block Components](https://wiki.bedrock.dev/blocks/block-components):
- General rule: "Only one instance of each component can be active at once"; a duplicate is overridden by the latest matching `permutations` entry.
- `collision_box` (1.26.70+): `true` (default full 16×16×16), `false` (no entity collision), or an array of 1–32 boxes, each `min`/`max` in 1/16 block; `min` within [0,0,0]–[16,16,16], `max` within [0,0,0]–[16,24,16] (so up to 1.5 blocks tall, like a fence).
- `selection_box` (1.19.60+): `true`/`false` or one box via `origin` (range [-8,0,-8]–[8,16,8]) and `size`, the sum staying within that range.
- `destructible_by_mining`: `true` (default), `false` (unmineable) or object with `base_time_to_destroy` (the wiki notes this is a hardness, not seconds).
- `movable` (1.21.100+): `movement_type` required: `immovable`, `popped`, `push`, `push_pull` (default); optional `sticky: "same"` (slime/honey-like).
- `flammable` (1.26.20+ form): `false` or object `catch_chance_modifier` (int, default 5 like planks), `destroy_chance_modifier` (int; 0 with catch > 0 = burns forever), `lava_flammable` `always`/`never`.
- `friction`: float 0.0–0.9, lower = slipperier, "cannot slow entities down".
- `light_dampening`: integer 0–15. `map_color`: omitted = invisible on maps; `#RRGGBB`, `[R,G,B]`, or object with `color` + optional `tint_method`.
- `material_instances` (1.26.20+): named instances; `*` is the default for all faces; built-in face keys `up`, `down`, `north`, `east`, `south`, `west`; per instance `texture` (required, atlas short name), `render_method` (default `opaque`; **all instances of a block must use the same method**), `tint_method`, `alpha_masked_tint`, `ambient_occlusion` (0.0–10.0, default 0 for light emitters else 1), `face_dimming`, `isotropic`.
- `random_offset` (1.21.100+): per axis `range` and `steps` (0 = continuous), seeded from block position (the MS Learn list says "seeded based on the block's position") — [MS Learn list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist).
- `embedded_visual`: root `components` only; needs `flower_pottable` (also root only).
- `placement_filter` (1.26.20+): `conditions` (required, max 64), each with optional `allowed_faces` and optional `block_filter` (max 64 block descriptors); "If conditions aren't met, the block pops off as an item."
- `connection_rule` (1.26.0+): `accepts_connections_from` = `all` (default), `only_fences`, `none`; optional `enabled_directions`.
- `support` (1.26.0+): `shape` required, `fence` or `stair`.
- `tick` (1.21.10+): `interval_range` [min,max] in ticks (random delay chosen in range), optional `looping`; "Max 100 queued ticks per chunk per tick."
- `block_entity` (1.26.20+): `dynamic_properties` bool.
- `loot`: path to a loot table; omitted = drops itself; ignored under Silk Touch.
- `redstone_conductivity` (1.21.40+): `redstone_conductor`, `allows_wire_to_step_down`.
- `redstone_producer`: `power` 0–15, `strongly_powered_face` (required in object form), optional `connected_faces` (default all), `transform_relative` (default false).
- `redstone_consumer` (root only): `min_power` 0–15 required (threshold for `onRedstoneUpdate`), `propagates_power` (default false) overrides `redstone_conductor`.
- `liquid_detection` (1.26.0+): `detection_rules`, each with `liquid_type` (only `water`), `can_contain_liquid` (waterlogging), `on_liquid_touches` (`blocking` default, `broken`, `no_reaction`, `popped`), `stops_liquid_flowing_from_direction`, `use_liquid_clipping` (default off).
- `precipitation_interactions` (1.21.120+): `obstruct_rain_accumulate_snow` (default), `obstruct_rain`, `snowlogging`, `none`.
- `display_name` (1.19.60+): language key; raw string shown if untranslated.

**Mining detail** (MS Learn, updated 2026-11-06) — [MS Learn: destructible_by_mining](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_destructible_by_mining):
- Requires format ≥ 1.21.50. `base_time_to_destroy` "Sets the number of server simulation ticks it takes to mine the block with base equipment… A negative number means the block can't be mined." Older `seconds_to_destroy` still documented.
- `item_specific_speeds`: array of `{ item: ItemDescriptor (id or Molang tag query such as q.all_tags('minecraft:is_pickaxe','minecraft:iron_tier')), destroy_speed }`; "This array currently requires UpcomingFeatures experiment to be enabled." Sample shows one speed per tool tier via tags.
- Conflict: the wiki calls `base_time_to_destroy` a hardness; MS Learn calls it server ticks — [Bedrock Wiki](https://wiki.bedrock.dev/blocks/block-components) vs [MS Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_destructible_by_mining). Not resolved.

**Geometry detail** (MS Learn, updated 2026-11-06) — [MS Learn: geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry):
- Identifier must name a resource-pack geometry or a built-in: `minecraft:geometry.full_block`, `minecraft:geometry.cross`; `minecraft:geometry.full_cube` (1.20.60) is "the most efficient rendering path for 1x1x1 blocks".
- "From 1.21.80 onward, when using a minecraft:geometry component or minecraft:material_instances component, you must include both."
- `bone_visibility`: per-bone booleans; Molang expressions allowed since 1.20.10 (replacement of the experimental `part_visibility`, 1.19.80).
- `culling` (1.20.60): id of a data-driven culling rule file; `culling_layer` (experimental) groups blocks for culling (e.g. leaves); `culling_shape` (1.26.30): voxel shape used to occlude neighbours, only works with a culling rule.
- `n_way_visual_rotation` (1.26.30): "The name of a block state that drives visual-only rotation… without changing collision or interaction" (cardinal_direction, sixteen_way_rotation, any custom integer state).
- `uv_lock` (1.21.100): lets "a single geometry… be reused for multiple texture rotations".
- 1.26.0: `full_block` renders its DOWN face rotated 180°; the old behaviour is kept under `full_block_v1`, and files with older `format_version` keep rendering unchanged.

**Block entity / container** (MS Learn, updated 2026-11-06) — [MS Learn: block_entity](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_block_entity):
- `container`: `slot_count` 1–54, `title` (lang key or raw, ≤256 chars), `show_ui_on_interaction` (default true; "When false, normal block interaction events can run instead").
- `dynamic_properties` (default false): per-block variables readable/writable from script.

### Inferences
- Client vs server (inferred from what each drives, no official split found): **render-only** = `geometry`, `material_instances`, `item_visual`, `embedded_visual`, `transformation` (also affects shape), `random_offset`, `map_color`, destruction particles, `display_name`, `culling*`; **shared (physics/prediction must agree)** = `collision_box`, `selection_box`, `friction`, `light_emission`, `light_dampening`, `support`, `connection_rule`; **server simulation** = `destructible_by_*`, `flammable`, `loot`, `movable`, `placement_filter`, `replaceable`, `tick`, `entity_fall_on`, redstone, `liquid_detection`, `precipitation_interactions`, `block_entity`, `crafting_table`. Bedrock packs split behaviour pack (server) and resource pack (client assets), but the block JSON with `geometry`/`material_instances` lives in the behaviour pack and is sent to clients, so the split is per component, not per file.
- Design idea worth copying: each component has a "simple form" (true/false/number) and a full object form; `true` means "engine default", `false` means "disabled". This keeps most block files short.
- Design idea: limits are explicit and validated at load (32 collision boxes, 64 placement conditions, 64 block filters, 54 container slots, 0–15 light, 100 queued ticks per chunk per tick). The 100-per-chunk tick cap is a direct analogue of a budgeted block-update queue.
- Design idea: "one render method per block" and "geometry and material_instances must come together" are consistency rules enforced at load, cheap to copy as validation.

### Gaps
- No primary source gives a definitive client/server classification per component.
- Full parameter tables for `transformation` limits, `chest_obstruction`, `instrument_sound`, `crafting_table` (`crafting_tags`, `table_name`), destruction particles and liquid clipping were not fetched in detail.
- The wiki lists a `sound` component with required `sound` field, not in the MS Learn list page I read: not verified.
- `minecraft:tags` (tags as a component since 1.26.20) is mentioned only in the format history; its parameters were not verified.

## 2. Block states and traits: generated states, limits, how the placed state is chosen

### Takeaway
States are declared in `description.states` as namespaced keys with bool, int (list or `{min,max}` range) or string values, the first value being the default, up to 16 values per state; traits are engine-owned generators of reserved `minecraft:` states whose values the engine sets at placement (player facing, clicked face/half, neighbour connections, multi-block part), with no visible effect until permutations read them.

### Cited Findings
- States are "variables that can be set to different values", declared in `description`; "State values can be Booleans, numbers, or strings"; integer ranges `{"min":0,"max":3}` equal `[0,1,2,3]` — [MS Learn: Block States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations). That page (dated 2025-03-05) still says custom states need the Holiday Creator Features experiment, which is stale (see section 5).
- "The first item in the values array is used as the default." "Each state may have up to 16 valid values defined." For integer ranges "the `max` value cannot be more than 15 higher than the `min` value." Integer ranges need format 1.19.70+; states need `min_engine_version` ≥ 1.20.20 — [Bedrock Wiki: Block States](https://wiki.bedrock.dev/blocks/block-states).
- Read paths: Molang `q.block_state()`, the state argument of `execute`/`testforblock`, `BlockPermutation.getState()`; write paths: `setblock`/`fill` state arguments and `BlockPermutation.withState()` + `Block.setPermutation()` — [Bedrock Wiki: Block States](https://wiki.bedrock.dev/blocks/block-states); command form `/setblock ~ ~ ~ custom:lamp_block ["custom:is_lit": true]` — [MS Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations).
- Traits "let your custom blocks share certain Vanilla block states, so they can use the same functionality"; declared under `description.traits`, each with a required `enabled_states` array (at least one) and trait-specific options — [MS Learn: Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits) (updated 2026-06-11). The page says "three block traits" then lists four (internal inconsistency).
- **placement_direction** — states `minecraft:cardinal_direction` (south default, west, north, east: player's horizontal facing), `minecraft:facing_direction` (down default, up, south, north, west, east), `minecraft:sixteen_way_rotation` (0–15, 0 = south), `minecraft:corner` (none, inner_left, inner_right, outer_left, outer_right; enabled only through the combined value `minecraft:corner_and_cardinal_direction`, stair-like). Options: `y_rotation_offset` (axis-aligned angles only, horizontal values only), `blocks_to_corner_with` (block descriptors, only with corners). Value chosen "Based on the player's rotation when the block is placed" — [Bedrock Wiki: Block Traits](https://wiki.bedrock.dev/blocks/block-traits).
- **placement_position** — `minecraft:block_face` (face clicked: down default, up, south, north, west, east) and `minecraft:vertical_half` (bottom default, top: which half of the target was hit). "Enabling the state alone has no visible effect"; permutations must query it — [Bedrock Wiki: Block Traits](https://wiki.bedrock.dev/blocks/block-traits). MS Learn: used for "blocks that behave like slabs or trapdoors" — [MS Learn: Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits).
- **connection** — only `enabled_states: ["minecraft:cardinal_connections"]`, generating four booleans `minecraft:connection_north/south/west/east`, updated from adjacent blocks (exact rules not documented) — [Bedrock Wiki: Block Traits](https://wiki.bedrock.dev/blocks/block-traits). Works with the `connection_rule` component of the neighbour (`all`, `only_fences`, `none`) — [Bedrock Wiki: Block Components](https://wiki.bedrock.dev/blocks/block-components).
- **multi_block** — `minecraft:multi_block_part` integer 0..parts-1, `parts` 2–4, `direction` (down/up/N/S/W/E) for where parts are placed — [Bedrock Wiki: Block Traits](https://wiki.bedrock.dev/blocks/block-traits). Used for "blocks that are composed of multiple block parts but act as a single block, like beds or doors"; a multi-block "cannot add any other trait to it except the `minecraft:placement_direction` trait to set the `minecraft:cardinal_direction` state" — [MS Learn: Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits).
- Version requirements conflict: MS Learn says `connection` "requires Bedrock Edition 1.21.130 or higher, and currently requires that the 'Upcoming Creator Features' experimental toggle" — [MS Learn](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits); the wiki (format 1.26.70) lists placement_direction and connection as needing format 1.26.0+, placement_position 1.20.20+, and mentions no experiment — [Bedrock Wiki](https://wiki.bedrock.dev/blocks/block-traits). Likely the trait left experimental in 1.26.0 (inference, not verified).
- `n_way_visual_rotation` (1.26.30) lets a state rotate only the visual, without permutations — [MS Learn: geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry).

### Inferences
- Bedrock's split is clean and directly transferable: **traits = engine-computed placement inputs written into reserved, namespaced states**; **custom states = pack-owned variables only written by commands/scripts**. The engine never guesses: a trait declares which states it owns. ADR 0033's `orientable(family)` / `half` traits map onto `placement_direction` / `placement_position`.
- Bedrock stores connections (`connection_*`) as real states, multiplying permutations by 16 for a fence-like block; ADR 0033 derives them instead. Bedrock also added `n_way_visual_rotation` and `random_offset` precisely to avoid storing visual-only variation as states, which supports deriving such things.
- Defaults are "first value"; renaming/removing a value in a published pack has no documented migration in Bedrock (see Gaps).

### Gaps
- No source found for a maximum number of states per block other than the indirect 65,536-permutation (16-bit) cap.
- Exact placement algorithm for `vertical_half` (hit point y within the clicked face?) and for `connection` updates is not documented.
- What happens to placed blocks in a world when a pack removes a state or value (fallback to default? air?) was not found in a primary source.

## 3. Permutations: conditions, override order, limits, reported problems

### Takeaway
A permutation is `{condition: Molang over q.block_state only, components: {...}}`; every matching permutation applies its components on top of the base components, later entries winning per component (whole-component replacement, not field merge); the number of permutations is the Cartesian product of state values and is capped at 65,536 per block (16 bits) and, softly, per world.

### Cited Findings
- Permutation parameters: `condition` "A Molang expression that evaluates to true or false… For permutation conditions you are limited to using one Molang query: `query.block_state()`", and `components` — [MS Learn: Block States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations).
- "Components within the `permutations` array can override the block's base components, as well as those of other component lists." Later entries take precedence; "Only one instance of each component can be active at once" — [Bedrock Wiki: Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations).
- Conditions must be side-effect free: no `math.random`, `math.die_roll`, no variable assignment (including `temp`) — [Bedrock Wiki: Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations).
- Limits: a block "_cannot_ have more than 65,536 permutations" ("the equivalent of 4 states with 16 values each") because a permutation must fit in 16 bits; above that, "some states are dropped so the count fits" with a content log error; a world "_shouldn't_ have more than" 65,536 custom permutations registered; the count is the product of each state's value count, independent of the length of the `permutations` array — [Bedrock Wiki: Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations).
- Official wording: "A cap of 65,536 permutations that all blocks on a map can generate has been placed due to performance concerns"; warning "Worlds with over 65536 block permutations may degrade performance"; "This warning will block marketplace ingestion"; the debug log lists blocks sorted by permutation count — [MS Learn: Block States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations).
- Since 1.19.70 "Invalid Molang permutation conditions cause blocks to fail to load" — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history).
- Root-only components: `redstone_consumer`, `embedded_visual`, `flower_pottable` — [Bedrock Wiki: Block Components](https://wiki.bedrock.dev/blocks/block-components); `redstone_producer` must be in root `components` since 1.26.20; in 1.26.20 `geometry`/`material_instances` could no longer be set per permutation, "reverted in 1.26.30 (MCPE-238086)" — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history).
- Verbosity example from the official docs: an observer-like block using `cardinal_direction` × `facing_direction` needs 12 hand-written permutations, each one only setting a `transformation` rotation — [MS Learn: Using Block Traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits).
- Custom component parameters can also vary per permutation ("a component on a permutation overrides the component on the base block") — [MS Learn: Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components).

### Inferences
- The model is "base record + ordered conditional patches", resolved per state at load. Since conditions can only read the block's own states and have no side effects, the engine can precompute the full component set for every permutation once (a table indexed by state id). This is exactly ADR 0033's "components compile into per-state columns".
- Problems visible in the sources: (a) permutation explosion is multiplicative and the only guard is a global 16-bit budget shared by all packs (marketplace rejection); (b) rotation needs N hand-written patches, which Mojang later answered with `uv_lock`, `n_way_visual_rotation` and `transformation` rather than with more states; (c) Molang string conditions are only validated at load since 1.19.70 and silently mismatched before; (d) whole-component override means changing one field of `material_instances` in a permutation repeats the whole component (inference from "only one instance active", not stated explicitly).
- Copyable improvements: typed conditions (a state pattern such as `{facing: [north, south], lit: true}`) instead of string expressions; per-field merge or explicit "patch" semantics declared per component; a per-block budget refused at load (ADR 0033's 64) rather than Bedrock's silent state dropping.

### Gaps
- No primary source on whether matching permutations merge fields within a component (assumed whole replacement).
- I found no first-hand creator posts quantifying load-time or memory cost of large permutation counts; only Mojang's warning text.

## 4. Custom components (V2) and the Script API: events, server vs client, combination with data components

### Takeaway
Custom components are script-registered, namespaced components placed in a block's `components` (or a permutation's) next to native ones, optionally with JSON parameters; the engine calls their event hooks (place, break, interact, tick, random tick, step on/off, fall on, redstone update, neighbour change, state change…) in listed order; they are stateless handlers that act through the world API, and they need matching data components for some events (`tick`, `entity_fall_on`, `redstone_consumer`).

### Cited Findings
- Purpose: "Custom components combine JSON-driven configuration of blocks and items with the power of targeted scripting… ensuring your scripts only run for the specific blocks and items they're intended to control." Registration in `system.beforeEvents.startup` via `blockComponentRegistry.registerCustomComponent(name, impl)`; names must be namespaced; "all the event notifications are stateless, and the event parameters will inform you which specific block they pertain to" — [MS Learn: Introducing Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components).
- Ordering and reuse: "If multiple custom components were registered, then for each type of event, the event is sent to the custom components in the order they are listed." A component "can be registered in one behavior pack, and then used from another." JSON changes or new registrations need leaving and re-entering the world; script bodies hot-reload — [MS Learn: Introducing Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components).
- V1 vs V2: "in version 1, custom components were added by listing them in a `minecraft:custom_components` array; in version 2, they're registered the way any native Minecraft component is"; V2 adds parameters passed as a second `CustomComponentParameters` argument — [MS Learn: Introducing Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components); [MS Learn: Scripting V2 Overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview).
- V2 load order: "Custom Components v2 are now registered from scripts before block JSON files are loaded, to provide better error messages when errors are found in block JSON files"; early execution forbids touching world state; `worldInitialize` before-event replaced by `system.beforeEvents.startup` — [MS Learn: Scripting V2 Overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview).
- Event hooks of `BlockCustomComponent` (page updated 2026-12-09) — [MS Learn: BlockCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent):
  - `beforeOnPlayerPlace` — "called before a player places the block" (a before-event; the event type is `BlockComponentPlayerPlaceBeforeEvent`, cancellation not verified on this page).
  - `onPlace` — when the block is placed.
  - `onBreak` — "when a specific block is destroyed. Changes in block permutations will not trigger this event"; fill/setblock trigger it only in destroy mode; replaced `minecraft:replaceable` blocks do not trigger it.
  - `onPlayerBreak` (no description on the page; the earlier name `onPlayerDestroy` is not on the current page).
  - `onPlayerInteract` — "when a player sucessfully interacts with the block".
  - `onTick` — "when a block ticks"; `onRandomTick` — "when a block randomly ticks".
  - `onStepOn`, `onStepOff` — entity steps onto / off the block.
  - `onEntityFallOn` — entity falls onto the block (distance threshold from `minecraft:entity_fall_on`, per the [components list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist)).
  - `onRedstoneUpdate` — only "if the block has a `minecraft:redstone_consumer` component and the redstone signal strength is >= to the components `min_power` field".
  - `onNeighborChanged`, `onBlockStateChange`, `onNamedTick`, `onEntity` ("when an entity fires an event to this block") — listed without (or with minimal) descriptions; probably newer/beta.
- `minecraft:tick` "Causes the block to tick based on a regular interval equal to a number of ticks randomly chosen from the interval_range" — [MS Learn list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist); i.e. `onTick` is driven by a data component that schedules it.
- Example of data/script cooperation from the docs: a crop component calls a growth function in `onTick`; a "turn_to" component takes its target block as a JSON parameter and a permutation overrides that parameter — [MS Learn: Introducing Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components).
- Scripts ship as a `script` module of a behaviour pack depending on `@minecraft/server` — [MS Learn: Introduction to Scripting](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/introduction).

### Inferences
- Server vs client: all block custom-component events are in the `@minecraft/server` module and are delivered by the world simulation; I found no client-side block scripting. So custom components are server logic, and the client only sees their effects (state changes replicated as permutation changes). Not explicitly verified in a primary sentence.
- Division of labour worth copying: **data components declare capabilities and schedules** (tick interval, fall threshold, redstone threshold, container size) and **script components react**; the engine only calls a script hook if the data component that produces the event exists. This keeps the engine in control of costs (e.g. the 100-queued-ticks-per-chunk cap) while scripts stay event-driven.
- "Stateless handlers + state lives in block states or `block_entity.dynamic_properties`" is a clean rule: no hidden per-block script memory.
- Bedrock's `onRandomTick` is a sweep-style mechanic, which this project's ADR 0029 forbids; the equivalent should be catch-up on observation.

### Gaps
- Whether `onRandomTick` needs any JSON component, and its rate (random tick speed gamerule) for custom blocks, was not verified.
- Cancellation semantics and fields of `beforeOnPlayerPlace` (e.g. `cancel`, `permutationToPlace`) were not fetched.
- Which of `onNeighborChanged`, `onBlockStateChange`, `onNamedTick`, `onEntity` are stable vs beta in late 2026 was not verified.

## 5. Schema versioning: format_version, upgrades, deprecations, experimental toggles, what broke

### Takeaway
Every block file carries a `format_version`; the engine keeps parsing old versions with their old semantics (even old rendering quirks), and a versioned change only applies once the file's `format_version` is raised. Components were renamed in batches (1.19.x), experimental Holiday Creator Features (events/triggers) were removed in favour of script custom components (2024), and in 2026 several stricter parsing rules landed in 1.26.x.

### Cited Findings
- "The file's `format_version` field must be updated for versioned changes to take effect." Experimental changes need the matching experiment enabled in the world — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history).
- Old behaviour preserved by version: `full_block` keeps its old DOWN-face rotation for files below 1.26.0, with `full_block_v1` as explicit opt-in to the old look — [MS Learn: geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry); liquid clipping defaulted on before 1.26.0 — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history).
- Renames (all [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history)): 1.19.10 `block_light_filter`→`light_dampening`, `block_collision`→`collision_box`, `ticking`→`queued_ticking`, flammable `flame_odds`/`burn_odds`→`catch_chance_modifier`/`destroy_chance_modifier`; 1.19.20 `block_light_emission`→`light_emission` (now 0–15 integer), `destroy_time`→`destructible_by_mining`, `explosion_resistance`→`destructible_by_explosion`; 1.20.10 `properties`→`states`; 1.20.80 `queued_ticking`→`tick`; 1.26.0 `propogates_power`→`propagates_power` (typo introduced 1.21.130); 1.26.70 `seconds_to_destroy`→`base_time_to_destroy`.
- The MS Learn list still documents the pre-1.19.40 names as "Legacy component (format_version < 1.19.40)" — [MS Learn list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist).
- Holiday Creator Features removals: 1.18.30 `breakonpush`, `immovable`, `onlypistonpush`, `preventsjumping`; 1.19.20 `unwalkable`; 1.19.30 `creative_category`; 1.19.50 `breathability`; 1.19.80 `part_visibility`; 1.20.60 `unit_cube`; 1.20.80 all triggers (`on_interact`, `on_placed`, `random_ticking`…) and event responses (`damage`, `teleport`…) and the `events` object — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history).
- Announcement: "Mojang is removing the Holiday Creator Features toggle. The current plan is to remove the toggle in 1.21.10. The replacement for block and item events are custom components." — [Bedrock Add-Ons on X (2024)](https://x.com/Bedrock_AddOns/status/1792952276979527827?lang=en); then removed in a Preview — [Bedrock Add-Ons on X](https://x.com/Bedrock_AddOns/status/1813618531881406682?lang=en); search snippets indicate the removal shipped in the 1.21.20 release notes — [Minecraft 1.21.20 (Bedrock) changelog](https://feedback.minecraft.net/hc/en-us/articles/29110275666957-Minecraft-1-21-20-Bedrock) (page not fetched; not verified first-hand).
- Custom components timeline: introduced 1.20.80 under Beta APIs with `entity_fall_on`; `custom_components`, `entity_fall_on` and `tick` stable in 1.21.10; 1.21.80/1.21.90 the `custom_components` wrapper removed in the versioned schema, components flattened into `components` — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history). In 1.21.80 retail, "Custom Components V2" was its own experiment: "Enables custom components V2 for scripting (V2.0.0-beta and higher) and JSON (V1.21.80 and higher) APIs" — [MS Learn: Experimental Features](https://learn.microsoft.com/en-us/minecraft/creator/documents/experimentalfeaturestoggle).
- Custom geometry left experiment in 1.19.40: creators can make blocks "with their own custom geometry and textures WITHOUT turning on the Holiday Creator Features experimental toggle" (search snippet) — [minecraft.net: Custom Block Geometry is Here](https://www.minecraft.net/en-us/creator/article/custom-block-geometry-release).
- Stricter rules in 2026 (1.26.x): `tag:*` components removed for `minecraft:tags`; `ambient_occlusion` no longer accepts booleans; `allowed_faces` no longer accepts `"all"`/`"side"`; `redstone_producer` root only; per-permutation geometry/material ban (reverted in 1.26.30, MCPE-238086); 1.26.60 `collision_box` no longer accepts a single box object; 1.26.70 `collision_box` `origin`/`size` removed (only `min`/`max` boxes) — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history).
- Experiments are sticky: "Worlds that use experimental features cannot be restored to a non-experimental state", and enabling one on an existing world makes a copy first — [MS Learn: Experimental Features](https://learn.microsoft.com/en-us/minecraft/creator/documents/experimentalfeaturestoggle).
- Script API versioning follows semver per module; "Any time there is a change to versions that breaks backwards compatibility, you should increment the major version"; v1 scripts "will continue to be supported in Minecraft for many years to come" — [MS Learn: Scripting V2 Overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview).

### Inferences
- Bedrock's approach is "versioned parsers, not file migration": the engine keeps N readers alive and maps old names/semantics internally; pack files are never rewritten. Cost: the engine accumulates legacy branches (e.g. `full_block_v1`), and docs drift (the MS Learn states page still requires HCF).
- The two-axis versioning (data schema `format_version` per file, script module semver per pack) is worth copying: a RON block file could carry a schema version, with the loader upgrading old shapes in memory and warning.
- The HCF story is the cautionary tale: a large experimental data-only event system (triggers + event responses in JSON) was built, used widely, then removed in favour of script hooks, breaking many add-ons. Lesson: keep the data component set small and closed, and put open-ended behaviour in a server-side scripting/event layer from the start (as ADR 0033 does).

### Gaps
- Whether Bedrock prints a deprecation warning for old component names in old `format_version`s, and at which version old formats stop loading, was not found.
- The exact release version of HCF removal (1.21.10 planned vs 1.21.20 shipped) is only from secondary sources.

## 6. Block entities, containers and redstone for custom blocks

### Takeaway
As of 2026 data-driven blocks can have a block entity with an inventory container (1–54 slots, optional UI) and script dynamic properties, can produce, consume and conduct redstone through three components, but anything else stateful (furnace-like processing, custom block-entity rendering, ticking machines) is left to scripts.

### Cited Findings
- `block_entity` with `container` (`slot_count` 1–54, `title`, `show_ui_on_interaction`) and `dynamic_properties` — [MS Learn: block_entity](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_block_entity); available from 1.26.20 per [Bedrock Wiki: Block Components](https://wiki.bedrock.dev/blocks/block-components).
- `crafting_table` "Makes your block into a custom crafting table which enables the crafting table UI" — [MS Learn list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist).
- Redstone: `redstone_conductivity` (conductor flag, wire step-down), `redstone_producer` (`power` 0–15, `strongly_powered_face`, `connected_faces`, `transform_relative` to follow block rotation), `redstone_consumer` (`min_power`, `propagates_power`) — [Bedrock Wiki: Block Components](https://wiki.bedrock.dev/blocks/block-components); `onRedstoneUpdate` fires only with a consumer above `min_power` — [MS Learn: BlockCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent).
- `chest_obstruction`, `movable` (piston behaviour incl. sticky), `support`, `liquid_detection` (waterlogging) exist as data components — [MS Learn list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist).
- Earlier community requests for custom block states and data-driven blocks show these were long missing (Java-side and Bedrock threads) — [Feedback: Custom Block States](https://feedback.minecraft.net/hc/en-us/community/posts/360032440532-Custom-Block-States); [Feedback: Data Defined Blocks](https://feedback.minecraft.net/hc/en-us/community/posts/40743057596429-Data-Defined-Blocks) (threads not read in full).

### Inferences
- Bedrock's split: **engine-owned, typed, bounded state** for common needs (inventory, signal level, fluid containment), **script-owned free-form state** (dynamic properties) for the rest. A producer's `transform_relative` shows how a trait's rotation state is reused by another component without permutations, a good pattern ("components may read trait states").
- Power strength is not a block state in the custom-block API; it lives in the redstone system, keeping permutations small. Same idea fits electricity/machines: network state outside the block id.

### Gaps
- Whether custom block entities can tick by themselves, have custom renderers, hoppers interaction rules, or comparator output was not verified.
- Container experimental status in late 2026 was not verified (the MS Learn page shows no experimental note).

## 7. What creators praise and complain about

### Takeaway
Direct, citable creator opinion was sparse in what I could retrieve; the clearest evidence of pain is structural (documented limits, repeated renames, the HCF removal, per-version breakages and reverts), not quoted complaints.

### Cited Findings
- The HCF toggle removal was announced as breaking: "If you haven't started updating your add-on to not depend on this toggle, now is the time to start." — [Bedrock Add-Ons on X](https://x.com/Bedrock_AddOns/status/1813618531881406682?lang=en).
- Mojang's own wording on permutations ("may degrade performance", blocks marketplace ingestion) — [MS Learn: Block States and Permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations).
- A 1.26.20 restriction (no geometry/material per permutation) was reverted one version later after a bug report (MCPE-238086) — [Bedrock Wiki: Format History](https://wiki.bedrock.dev/blocks/block-format-history), a sign creators relied on per-permutation visuals.
- Praise in official framing: reusable, composable script behaviour "across blocks and items", parameters per permutation, better error messages because V2 components are registered before JSON loads — [MS Learn: Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components); [MS Learn: Scripting V2](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview).
- A feedback comment (search snippet, not read) claims custom block "properties" were removed/blocked in behaviour packs "since 1.21.100" — [Minecraft Feedback search result](https://feedback.minecraft.net/hc/en-us/community/posts/21770157682061/comments/25538145671949). Not verified; likely refers to the old `properties` key renamed to `states` in 1.20.10.

### Inferences
- Likely recurring pain points (consistent with sources, but not backed by quoted complaints): verbosity of rotation permutations; string Molang conditions; one-file-for-everything JSON mixing server behaviour and client visuals; migrations forced by renames in almost every minor version; features stuck behind experiments that make worlds permanently experimental.

### Gaps
- No first-hand Reddit/Discord/forum threads were read; creator sentiment beyond the above is not verified.
- No numbers on load time or memory per permutation.

## 8. Numeric runtime ids for states (relevant to "one id per state")

### Takeaway
Bedrock gives every permutation of every block a runtime id; clients and third-party servers either use sequential palette-order ids or hashed "network ids", the latter to avoid depending on a version-specific palette order. Only secondary sources were found.

### Cited Findings
- A GeyserMC pull request (open, unmerged) moves from sequential palette-order runtime ids to hashed network ids computed as FNV-1a over canonicalized block-state NBT, and adds a collision check because "two distinct block states" could hash to the same id (search snippet) — [GeyserMC PR #6253](https://github.com/GeyserMC/Geyser/pull/6253).
- A PocketMine-derived doc describes generating one entry per Cartesian product of property values, sorted by a 32-bit FNV-1a hash so ordering is stable across restarts (search snippet, secondary) — [DeepWiki: Nexly block state management](https://deepwiki.com/PrismStudioMC/Nexly/2.2-block-state-management).
- Per-block 16-bit permutation index ("a permutation must fit in 16 bits") — [Bedrock Wiki: Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations).

### Inferences
- Bedrock's two problems map onto this project's ADR 0033 choices: stable ids across content changes (Bedrock: hashing of canonical state strings; ADR 0033: a persistent per-world table resolved at open) and a bounded id space (Bedrock: 16-bit per block and a soft 65,536 world budget; ADR 0033: 65,536 ids per world, 64 states per block). The canonical-key idea (sorted properties, every property written) is shared.

### Gaps
- No official Mojang specification of the hash input or of how saved worlds store states (by name+states NBT vs id) was retrieved; not verified.
