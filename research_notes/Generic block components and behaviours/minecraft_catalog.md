# Generic, data-expressible block behaviours in Minecraft Java and Bedrock (2025-2026)

Scope: what Minecraft lets content describe about a block, by mechanism family, in Java Edition (Mojang-mapped `BlockBehaviour.Properties`, block tags, item `tool` component, code hooks) and Bedrock Edition (block JSON components, traits, Script API custom-component events), with versions, defaults and stability. Written for Mossholm (data-only blocks from a closed set of engine components; no random ticks, no sweeps over loaded blocks).

Source-quality note: Microsoft Learn (official) and wiki.bedrock.dev (community, but tracks format versions closely) disagree in a few places; the conflicts are marked inline. Java facts come from mappings.dev (Mojang mappings), Fabric Yarn javadoc, NeoForge docs (target 26.1) and minecraft.wiki. The minecraft.wiki tag page already lists 26.x content (sulfur, poplar, geysers), so it reflects 2026 snapshots.

## Q1. Minecraft Java: every field of BlockBehaviour.Properties, the behaviour-driving block tags, and what stays in code

### Takeaway
Java block behaviour is ~34 fields on `BlockBehaviour.Properties` (set in Java code at registration, not from data), plus ~200 block tags (data-pack editable) that switch on hard-coded behaviours, plus loot tables and the item-side `minecraft:tool` component. Everything else (interaction, ticking, contact damage, gravity, redstone output, shapes, survival rules) is overridden methods in `Block` subclasses; Java data packs still cannot register a new block type in 2026.

### Cited Findings

**BlockBehaviour.Properties: complete field list (Mojang names, 1.21.5)** — [mappings.dev 1.21.5 Properties](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour$Properties.html)
- `mapColor: Function<BlockState, MapColor>` (setters `mapColor(DyeColor | MapColor | Function)`): per-state map colour.
- `hasCollision: boolean` (`noCollision()`): no collision shape. Yarn javadoc: `noCollision` "also marks the block as non-opaque" — [Yarn 1.21.10 AbstractBlock.Settings](https://maven.fabricmc.net/docs/yarn-1.21.10+build.2/net/minecraft/block/AbstractBlock.Settings.html)
- `soundType: SoundType` (`sound(SoundType)`): default `SoundType.STONE`; used when punched, broken, placed — [NeoForge docs, Blocks (26.1)](https://docs.neoforged.net/docs/blocks/)
- `lightEmission: ToIntFunction<BlockState>` (`lightLevel(...)`): 0-15 per state; glowstone `state -> 15`, torches `state -> 14` — [NeoForge docs](https://docs.neoforged.net/docs/blocks/)
- `explosionResistance: float`, `destroyTime: float` (`strength(hardness, resistance)`, `strength(f)`, `destroyTime(f)`, `explosionResistance(f)`, `instabreak()`): stone 1.5/6.0, dirt 0.5/0.5, obsidian 50/1200, bedrock -1 (unbreakable)/3,600,000 — [NeoForge docs](https://docs.neoforged.net/docs/blocks/)
- `requiresCorrectToolForDrops: boolean` (`requiresCorrectToolForDrops()`).
- `isRandomlyTicking: boolean` (`randomTicks()`): opts the block into random ticks — [NeoForge docs](https://docs.neoforged.net/docs/blocks/)
- `friction: float` (default 0.6; ice 0.98) — [NeoForge docs](https://docs.neoforged.net/docs/blocks/); default 0.6 also in the Azalea Rust port — [azalea-block behavior.rs](https://docs.rs/azalea-block/latest/src/azalea_block/behavior.rs.html)
- `speedFactor: float`, `jumpFactor: float` (`speedFactor(f)`, `jumpFactor(f)`); Azalea default `jump_factor: 1.0`, `destroy_time: 0`, `explosion_resistance: 0`, `requires_correct_tool_for_drops: false` — [azalea-block behavior.rs](https://docs.rs/azalea-block/latest/src/azalea_block/behavior.rs.html)
- `canOcclude: boolean` (`noOcclusion()`): Yarn: "non-opaque and lets light pass through" — [Yarn javadoc](https://maven.fabricmc.net/docs/yarn-1.21.10+build.2/net/minecraft/block/AbstractBlock.Settings.html)
- `isAir` (`air()`), `ignitedByLava` (`ignitedByLava()`), `liquid` (`liquid()`, deprecated in Yarn), `forceSolidOn` / `forceSolidOff` (`forceSolidOn()`, `forceSolidOff()`; Yarn: `solid()`, deprecated `notSolid()`).
- `pushReaction: PushReaction` (`pushReaction(...)`).
- `spawnTerrainParticles: boolean` (`noTerrainParticles()`; Yarn `noBlockBreakParticles()`).
- `instrument: NoteBlockInstrument` (`instrument(...)`): note-block sound when this block is under a note block.
- `replaceable: boolean` (`replaceable()`): placement can overwrite it.
- Context predicates (per state, per position): `isValidSpawn: StateArgumentPredicate<EntityType<?>>` (Yarn: "logic that calculates whether an entity can spawn on a block"), `isRedstoneConductor`, `isSuffocating` (Yarn: "whether an entity should suffocate inside a block"), `isViewBlocking`, `hasPostProcess`, `emissiveRendering` (all `StatePredicate`) — [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour$Properties.html), [Yarn javadoc](https://maven.fabricmc.net/docs/yarn-1.21.10+build.2/net/minecraft/block/AbstractBlock.Settings.html)
- `dynamicShape: boolean` (`dynamicShape()`): Yarn: "collision bounds can dynamically resize. Bounds are normally cached; this makes the game calculate them when needed".
- `offsetFunction: OffsetFunction` (`offsetType(OffsetType)`): random per-position model/shape offset (flowers, grass); `getMaxHorizontalOffset()` / `getMaxVerticalOffset()` on `BlockBehaviour` — [mappings.dev BlockBehaviour](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html)
- `requiredFeatures: FeatureFlagSet` (`requiredFeatures(...)`): experimental-feature gating.
- `id`, `drops` (`noLootTable()`, `overrideLootTable(...)`), `descriptionId` (`overrideDescription(...)`); `setId(ResourceKey)` "must be set on every block; otherwise, an exception will be thrown" (26.1) — [NeoForge docs](https://docs.neoforged.net/docs/blocks/)
- Properties has a `CODEC`, and every `Block` subclass has a `MapCodec` (`BlockBehaviour#simpleCodec`, `propertiesCodec`) — [NeoForge docs](https://docs.neoforged.net/docs/blocks/). The codecs exist, but no data-pack registry for blocks uses them (see below).

**What needs a subclass (code), per NeoForge (26.1)**: "for functionality such as player interaction or a different hitbox, a custom class that extends `Block` is required"; plain `Block` "only allows for very basic blocks"; finite variants are blockstates, unbounded data is block entities — [NeoForge docs](https://docs.neoforged.net/docs/blocks/)

**Overridable hooks on `BlockBehaviour` (code-only behaviours)** — [mappings.dev BlockBehaviour 1.21.5](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html)
- Placement/survival: `canSurvive`, `updateShape` (neighbour-driven state change, with `ScheduledTickAccess`), `updateIndirectNeighbourShapes`, `neighborChanged(..., Orientation, ...)`, `onPlace`, `affectNeighborsAfterRemoval`, `canBeReplaced(state, BlockPlaceContext)`, `canBeReplaced(state, Fluid)`, `rotate`, `mirror`, `getCloneItemStack`.
- Interaction: `useWithoutItem`, `useItemOn`, `attack` (left-click start), `onProjectileHit`, `entityInside`, `triggerEvent` (synced block event), `getMenuProvider`.
- Ticking: `tick` (scheduled), `randomTick`, `isRandomlyTicking`.
- Breaking/explosions: `onExplosionHit`, `getDrops`, `spawnAfterBreak`, `getDestroyProgress`.
- Shapes: `getShape` (outline), `getCollisionShape`, `getEntityInsideCollisionShape`, `getVisualShape` (camera), `getInteractionShape` (raycast), `getBlockSupportShape`, `getOcclusionShape`, `isCollisionShapeFullBlock`.
- Redstone: `getSignal` (weak), `getDirectSignal` (strong), `isSignalSource`, `getAnalogOutputSignal`, `hasAnalogOutputSignal` (comparator).
- Pathfinding/light/render: `isPathfindable`, `propagatesSkylightDown`, `getLightBlock` (opacity), `getShadeBrightness`, `useShapeForLightOcclusion`, `skipRendering`, `getRenderShape`, `getFluidState`, `getSoundType`, `getSeed`.
- (`stepOn`, `fallOn`, `playerWillDestroy`, `animateTick` are not on `BlockBehaviour`; on the 1.21.5 page they do not appear, so they sit on `Block` — unverified, see Gaps.)

**Behaviour-driving block tags (data-pack editable)** — all from [minecraft.wiki Block tag (Java Edition)](https://minecraft.wiki/w/Block_tag_(Java_Edition))
- Movement: `climbable` (climb; also dismount placement and fall-damage reset), `fall_damage_resetting`, `can_glide_through` (elytra), `soul_speed_blocks`, `suppresses_bounce` (honey cancels bounciness on landing), `causes_suffocation`, `invalid_spawn_inside`, `portals` (dismount placement), `blocks_wind_charge_explosions`.
- Sound: `inside_step_sound_blocks` (step sound of the block you stand in, not below), `combination_step_sound_blocks` (mix with block below), `crystal_sound_blocks` (repeating fading chime), `camel_sand_step_sound_blocks`, `triggers_ambient_*` (desert sand, dry vegetation, ice, ice crystal, dried ghast).
- Mining: `mineable/*` (listed only in TOC on the fetched part), `needs_stone_tool`, `needs_iron_tool`, `needs_diamond_tool`, `incorrect_for_{wooden,stone,copper,iron,gold,diamond,netherite}_tool` ("take longer to mine and drop nothing" with that tier), `sword_efficient`, `sword_instantly_mines`, `shears_extreme_breaking_speed` (leaves), `shears_major_breaking_speed` (wool), `shears_minor_breaking_speed` (vines, glow lichen), `leaves`, `dragon_immune`, `dragon_transparent`, `wither_immune` (no destruction by moving into; explosions still can), `guarded_by_piglins`.
- Fire: `infiniburn_overworld` / `_nether` / `_end` (burn forever on top), `fire`, `soul_fire_base_blocks`, `campfires`, `candles`, `candle_cakes`, `logs_that_burn`.
- Placement/support: `replaceable` is "informational, and editing it does not change replaceability" (the property does); `supports_*` (azalea, bamboo, big_dripleaf, cactus, cocoa, dry_vegetation, small_dripleaf, crops, sugar_cane, sugar_cane_adjacently, vegetation, ...), `cannot_support_snow_layer`, `support_override_snow_layer`, `support_override_cactus_flower`, `unstable_bottom_center` (lanterns/bells cannot hang), `wall_post_override`, `wall_side_shape_override`, `maintains_farmland`, `grows_crops`, `snow` (makes the block below its snowy variant), `turns_into_dirt_path`, `turns_into_farmland`.
- Growth/replacement: `replaceable_by_trees`, `replaceable_by_mushrooms`, `mangrove_logs_can_grow_through`, `prevents_nearby_leaf_decay` (leaves next to these set distance), `overrides_mushroom_light_requirement`, `bee_growables`, `crops`, `moss_replaceable`, `sculk_replaceable`, `sniffer_egg_hatch_boost` (hatch twice as fast).
- Fluids: `washed_away_by_fluids`, `impermeable` (stops dripping), `enables_bubble_column_drag_down` / `_push_up`, `ice_melts_when_destroyed_above`, `melts_icicle_above`, `convertible_to_mud`, `underwater_bonemeals`.
- Connection: `walls` (walls/panes/bars connect, fence gates get `in_wall`), `wooden_fences` (connect to each other, not to other `fences`), `fences` (leads attach), `fence_gates`, `shulker_boxes` (nothing connects).
- Vibration/enchanting: `dampens_vibrations`, `occludes_vibration_signals`, `vibration_resonators`, `enchantment_power_provider`, `enchantment_power_transmitter`, `beacon_base_blocks`, `conduit_effect_block`, `nether_portal_frame`, `wither_summon_base_blocks`.
- Mobs/AI/spawn: `*_spawnable_on` (animals, armadillo, axolotls, bats, camels, foxes, frogs, goats, mooshrooms, parrots, rabbits, wolves, polar bears...), `prevent_mob_spawning_inside` (rails), `enderman_holdable`, `dangerous_for_teleportation`, `*_does_not_teleport_to`, `hoglin_repellents`, `piglin_repellents`, `happy_ghast_avoids`, `*_immune_to` (powder snow, berry bush), `strider_warm_blocks`, `edible_for_sheep`, `doors` / `mob_interactable_doors` / `trapdoors` (pathfinding), `does_not_block_hoppers`, `cushion_uses_collision_shape`, `rails`, `snaps_goat_horn`, `sniffer_diggable_block`, `smelts_to_glass`.

**Tick model (Java)** — [minecraft.wiki Tick](https://minecraft.wiki/w/Tick)
- Random ticks: `randomTickSpeed` default 3 positions per 16³ subchunk per game tick; subchunks with no random-ticking block skipped; median ~47.30 s / mean ~68.27 s between ticks on one block. Users: crops, mushrooms, vines, ice/snow melt, leaf decay, farmland hydration, sugar cane, cactus, kelp, saplings, grass/mycelium spread, lava ignition, copper oxidation, budding amethyst, turtle eggs. Since 25w06a all fully loaded chunks receive random ticks.
- Scheduled ticks: block ticks then fluid ticks; priorities -3..3 (repeaters -1..-3, comparators -1); max 65,536 per game tick. Fire uses scheduled ticks every 30-40 game ticks, not random ticks.
- Block events (note block, bell, piston, chest viewers, decorated pot wobble) are a separate queue.

**Mining formula (Java)** — [minecraft.wiki Breaking](https://minecraft.wiki/w/Breaking)
- Ticks = ceil(hardness × (30 if correct tool else 100) / speed); speed = (tool speed + Efficiency level²+1) × (1 + 0.2 × Haste) × 0.3^min(Fatigue, 4) × water factor (×5 underwater without Aqua Affinity; ×5 more if not on ground). Instant break if one tick's damage ≥ hardness × 30; otherwise 6-tick delay before the next block. Hardness -1 = never finishes.
- Item side: `minecraft:tool` data component: `default_mining_speed` (float, default 1.0), `damage_per_block` (int ≥0, default 1), `can_destroy_blocks_in_creative` (default true), `rules[]` of `{blocks: id | #tag | [ids], speed?, correct_for_drops?}`, first matching rule wins — [minecraft.wiki tool component](https://minecraft.wiki/w/Data_component_format/tool). So in Java the block declares hardness + "needs correct tool", and the item (data) declares which blocks it is fast/correct for, via tags.

**Fire (Java)** — [minecraft.wiki Fire](https://minecraft.wiki/w/Fire)
- Per-block "ignite odds" / "burn odds": planks 5/20, leaves and wool 30/60, TNT 15/100 (ignites), logs and coal block 5/5, pale moss block 5/100, hay bale 60/20 (not lava-ignitable). Rain on the fire or its 4 neighbours: extinguish chance 20% + 3%/age. Lava ignites air next to flammable blocks within 1-2 blocks. Spread needs a player within 8 chunks / `fire_spread_radius_around_player`.

**Data packs cannot add blocks (2026)**: Mojang feedback posts request data-driven blocks; creators re-skin existing blocks (note blocks, copper) or use `item_display` entities in barriers ("heavy lag") — [Feedback: data-driven template blocks](https://feedback.minecraft.net/hc/en-us/community/posts/45605350622989-Add-Data-Driven-Template-Blocks-for-Java-Edition-Resource-Packs), [Feedback: custom mobs and blocks](https://feedback.minecraft.net/hc/en-us/community/posts/47157345877005-Expand-Datapacks-to-support-native-Custom-Mobs-and-Blocks-in-Java-Edition). 26.1's data-pack changes concern trading, not blocks — [minecraft.wiki 26.1 development versions](https://minecraft.wiki/w/Java_Edition_26.1/Development_versions).

### Inferences
- Java's "data" surface for blocks is three layers: (1) scalar per-type properties fixed at registration (hardness, resistance, friction, speed/jump factor, sound, light, push reaction, instrument, replaceable, offset); (2) tag membership switching on hard-coded engine behaviour (climbable, infiniburn, step-sound modes, supports_*, tool tiers); (3) loot tables. The tag layer is a good model for Mossholm "flag components" (presence = behaviour on), but Java's tags are global and opaque (e.g. `replaceable` tag does nothing), which a typed component set avoids.
- Java expresses most per-state values as functions of `BlockState` (light, map colour, conductor, suffocating, view-blocking, emissive). Mossholm equivalent: component values that can vary per state/variant, not only per block type.
- Java puts tool efficiency on the item (`tool.rules` with block tags) and only hardness + "requires correct tool" on the block; Bedrock does it on the block (`item_specific_speeds`). Mossholm needs to pick one side or support both.

### Gaps
- Java defaults not confirmed from Mojang source in this session (training knowledge, unverified): `speedFactor` 1.0; `pushReaction` NORMAL with enum values NORMAL / DESTROY / BLOCK / IGNORE / PUSH_ONLY; `instrument` default HARP; `isValidSpawn` default = top face sturdy and light emission < 14; `isRedstoneConductor` / `isSuffocating` / `isViewBlocking` default = "blocks motion and collision shape is a full cube"; `OffsetType` values NONE / XZ / XYZ; soul sand / honey `speedFactor` 0.4, honey `jumpFactor` 0.5; `hasPostProcess` / `emissiveRendering` default false. A decompiled `BlockBehaviour.java` for 1.21.x/26.x would settle them.
- Where Java's fire odds are declared (`FireBlock.setFlammable(block, igniteOdds, burnOdds)` in code in my recollection) was not confirmed by the fetched wiki text; treat "fire odds are code, not data" as unverified.
- `stepOn`, `fallOn`, `updateEntityMovementAfterFallOn` (slime bounce), `playerWillDestroy`, `animateTick` are on `Block` (not `BlockBehaviour`) in my recollection; not verified here.
- The `mineable/*` tag descriptions fell in an unfetched part of the wiki page (offset 300000+); their existence is confirmed only through the TOC.
- I did not verify whether the minecraft.wiki 26.x content (sulfur, poplar, geysers) is released or snapshot-only.

## Q2. Minecraft Bedrock: current block components, traits, custom-component events, and stability (as of format 1.26.70, late 2026)

### Takeaway
Bedrock blocks are JSON with ~45 engine components, 5 placement traits, per-state permutations and Molang conditions; behaviour beyond the components goes through Script API "custom components" (V2, with JSON parameters) that receive ~15 events. The old data-only event system (HCF `events`, triggers like `on_step_on`, responses like `damage`/`set_block_state`) was removed in format 1.20.80, so in Bedrock all contact damage, interaction effects and growth logic are now script code.

### Cited Findings

**Official list (Microsoft Learn, page updated 2026-08-25)** — [Learn: Block Components list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist)
- Current: `block_entity`, `minecraft:chest_obstruction`, `minecraft:collision_box`, `minecraft:connection_rule`, `minecraft:crafting_table`, `minecraft:destructible_by_explosion`, `minecraft:destructible_by_mining`, `minecraft:destruction_particles`, `minecraft:display_name`, `minecraft:embedded_visual`, `minecraft:entity_fall_on`, `minecraft:flammable`, `minecraft:flower_pottable`, `minecraft:friction` ("0.0 to 0.9"), `minecraft:geometry`, `minecraft:instrument_sound` (marked experimental on Learn), `minecraft:item_visual`, `minecraft:light_dampening` (0-15), `minecraft:light_emission` (0-15), `minecraft:liquid_detection`, `minecraft:loot`, `minecraft:map_color`, `minecraft:material_instances`, `minecraft:movable`, `minecraft:placement_filter`, `minecraft:precipitation_interactions`, `minecraft:random_offset`, `minecraft:redstone_conductivity`, `minecraft:redstone_consumer`, `minecraft:redstone_producer`, `minecraft:replaceable`, `minecraft:selection_box`, `minecraft:support`, `minecraft:tick`, `minecraft:transformation`.
- Legacy (format < 1.19.40): `block_light_absorption`, `block_light_emission`, `destroy_time`, `explosion_resistance`.
- Internal/deprecated, "not usable in custom content": `bone_visibility`, `breathability`, `custom_components`, `queued_ticking`, `random_ticking`, `unit_cube`.

**Additional components documented by wiki.bedrock.dev (format 1.26.70)** — [wiki.bedrock.dev Block Components](https://wiki.bedrock.dev/blocks/block-components), [Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- `leashable` (exp 1.21.130, released 1.26.0): `offset` vector for the leash knot.
- `neighbor_change` (exp 1.26.60, released 1.26.70): `neighbor_directions` among `all, down, up, north, south, west, east` (default all).
- `vibration_properties` (released 1.26.70): `dampen_vibrations` (default false), `occlude_vibrations` (default true).
- `enchantment_power_transmitter` (released 1.26.70): empty object.
- `sound` (exp 1.26.40, released 1.26.50): sound-type id from `sounds.json`.
- `tags` (1.26.20): array of block tags, replacing the old `tag:*` components (removed).
- `climbable` (added as experimental in 1.26.70).
- `block_entity` (exp 1.26.30, released 1.26.50): `dynamic_properties`; experimental sub-features `container` (1.26.50), `entity_storage`, container `title` (1.26.60), `show_ui_on_interaction` (1.26.70).

**Component parameters, ranges, defaults** — [wiki.bedrock.dev Block Components](https://wiki.bedrock.dev/blocks/block-components) unless noted
- `collision_box`: since 1.26.60 only arrays; 1-32 boxes (32 since 1.26.70, was 16), each `min`/`max` in pixels, X/Z 0-16, Y 0-24 (up to 8 px above the cell, since 1.21.130); `false` = no entity collision; experimental voxel-shape identifier strings (1.26.70) — also [format history](https://wiki.bedrock.dev/blocks/block-format-history).
- `selection_box`: `true` (16³) / `false` (unselectable) / `{origin, size}` within `[-8,0,-8]..[8,16,8]`.
- `geometry`: model ≤ 30×30×30 px; `bone_visibility` (bool or Molang per bone), `culling` rules, `culling_layer` (`minecraft:culling_layer.leaves` / `undefined`), `culling_shape` (`minecraft:unit_cube`), `n_way_visual_rotation` (root only, maps x/y/z to states; released 1.26.40), `uv_lock` (default false).
- `material_instances`: per instance (`*`, `up`, `down`, `north`... or custom names): `texture` (required, supports variations), `render_method` (default `opaque`; also `blend`, `alpha_test`, `double_sided`, `alpha_test_single_sided`, and since 1.21.80 `alpha_test_to_opaque`, `alpha_test_single_sided_to_opaque`, `blend_to_opaque`; all instances must match), `tint_method`, `alpha_masked_tint`, `ambient_occlusion` float 0.0-10.0 (default 1.0, 0.0 for light emitters), `face_dimming` (default true, false for emitters), `isotropic` (random UV rotation, default false) — [Block Components](https://wiki.bedrock.dev/blocks/block-components), render-method additions from [format history](https://wiki.bedrock.dev/blocks/block-format-history).
- `transformation`: `rotation` (multiples of 90), `rotation_pivot`, `scale`, `scale_pivot`, `translation`.
- `random_offset` (released 1.21.100): per axis `{range{min,max}, steps}` (`steps: 0` = continuous); applies to collision, selection and geometry, seeded by position.
- `destruction_particles`: `particle_count` 0-255 (default 100), `texture`, `tint_method`.
- `map_color`: `#RRGGBB`, `[R,G,B]` or `{color, tint_method}`; omitted = invisible on maps.
- `item_visual`, `embedded_visual` (flower-pot look; needs `flower_pottable`), `flower_pottable`.
- `connection_rule`: `accepts_connections_from` = `all` (default) | `only_fences` | `none`; `enabled_directions` (default all cardinals).
- `support`: `shape` = `fence` | `stair` (what attachable blocks see).
- `chest_obstruction`: `obstruction_rule` = `always` | `never` | `shape` (default).
- `destructible_by_mining`: `true` (default; instant), `false` (unminable), or object. Learn (updated 2026-11-06) lists `base_time_to_destroy` ("number of server simulation ticks... A negative number means the block can't be mined", default 0), `seconds_to_destroy` (default 0, seconds with base equipment) and `item_specific_speeds[] {item: id | {tags: Molang}, destroy_speed}`, format ≥ 1.21.50 — [Learn: destructible_by_mining](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_destructible_by_mining). Vanilla samples use tier tags: `q.all_tags('minecraft:is_pickaxe', 'minecraft:iron_tier')` with per-tier speeds (same page).
- `destructible_by_explosion`: `true` (resistance 0), `false` (immune), or `{explosion_resistance}`.
- `loot`: loot-table path; ignored with Silk Touch; omitted = drops itself.
- `movable` (released 1.21.100): `movement_type` = `push_pull` (default) | `push` | `popped` | `immovable`; `sticky` = `same` (slime/honey-like).
- `replaceable` (stable 1.21.70): empty object; placing replaces it (not with the same permutation). Learn notes `onBreak` is not fired when a `replaceable` block is replaced — [Learn BlockCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent).
- `placement_filter`: up to 64 `conditions`, each `allowed_faces` (`down, up, north, south, west, east`; `all`/`side` no longer accepted since 1.26.20) and/or `block_filter` (≤ 64 descriptors, tags allowed); the block is not placed, or pops off if the condition later fails.
- `flammable`: `false` default (can still be ignited directly); object `catch_chance_modifier` (int, default 5 = planks; 0 = fire burns out), `destroy_chance_modifier` (int; 0 = burns forever), `lava_flammable` = `always` | `never` (default; added 1.26.30).
- `friction`: float 0.0-0.9, lower = more slippery, "cannot slow entities" — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components); default 0.4 — [Learn: friction](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_friction) (via search snippet; page not opened). Since 1.19.20 it "represents movement resistance" — [format history](https://wiki.bedrock.dev/blocks/block-format-history).
- `liquid_detection` (released 1.21.60): `detection_rules[] {liquid_type: "water" only, can_contain_liquid (waterlogging), on_liquid_touches: blocking (default) | broken | popped | no_reaction, stops_liquid_flowing_from_direction[], use_liquid_clipping}`.
- `precipitation_interactions` (released 1.21.130): `precipitation_behavior` = `obstruct_rain_accumulate_snow` (default) | `obstruct_rain` | `snowlogging` | `none`.
- `light_emission` int 0-15; `light_dampening` int 0-15 (default not stated on the wiki).
- `redstone_conductivity` (released 1.21.40): `redstone_conductor`, `allows_wire_to_step_down`.
- `redstone_producer` (released 1.21.120): `power` 0-15, `strongly_powered_face`, `connected_faces` (default all), `transform_relative` (default false); must also be in root components since 1.26.20.
- `redstone_consumer` (released 1.26.0; root only): `min_power` 0-15, `propagates_power` (default false); drives the `onRedstoneUpdate` event.
- `tick` (released 1.21.10): `interval_range [min,max]` in ticks, `looping`; "Max 100 queued ticks per chunk per tick".
- `entity_fall_on` (released 1.21.10): `min_fall_distance` (blocks) for `onEntityFallOn`.
- `instrument_sound` (exp 1.26.30, released 1.26.40 per history; Learn still marks it experimental): `up` (default `note.harp`) and `down` (default `note.none`).
- `crafting_table`: `crafting_tags` (≤ 64), `table_name`.
- `display_name`: localisation key.

**Block traits (declared under `description.traits`)** — [wiki.bedrock.dev Block Traits](https://wiki.bedrock.dev/blocks/block-traits)
- `minecraft:placement_direction`: states `minecraft:cardinal_direction` (south default/west/north/east), `minecraft:facing_direction` (6 values), `minecraft:corner` (none, inner_left, inner_right, outer_left, outer_right), `minecraft:sixteen_way_rotation` (0-15); params `enabled_states`, `y_rotation_offset` (multiples of 90), `blocks_to_corner_with` (with `corner_and_cardinal_direction`, i.e. stair corners). Corner/16-way released 1.26.0 / 1.26.40.
- `minecraft:placement_position`: `minecraft:block_face` (6), `minecraft:vertical_half` (bottom/top). Format ≥ 1.20.20.
- `minecraft:connection`: `enabled_states: ["minecraft:cardinal_connections"]` → booleans `connection_north/south/east/west` (fence-like). Format ≥ 1.26.0.
- `minecraft:multi_block`: `direction` (6), `parts` 2-4, state `minecraft:multi_block_part` 0..parts-1 (doors/tall plants); released 1.26.40, horizontal 1.26.50; excludes `connection`, `placement_position`, `n_way_visual_rotation`, `block_entity`, and `random_offset`/`replaceable` in permutations — [format history](https://wiki.bedrock.dev/blocks/block-format-history).
- Traits only set states at placement; visuals/behaviour still come from permutations querying them (`q.block_state(...)`) — [Block Traits](https://wiki.bedrock.dev/blocks/block-traits).

**Custom-component events (Script API `BlockCustomComponent`, Learn page updated 2026-12-09)** — [Learn: BlockCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent)
- `beforeOnPlayerPlace` (before a player places; can cancel/alter), `onPlace`, `onBreak` ("when a specific block is destroyed"; not on permutation changes; `/fill`/`/setblock` only in destroy mode), `onPlayerBreak`, `onPlayerInteract`, `onStepOn`, `onStepOff`, `onEntityFallOn`, `onTick`, `onRandomTick`, `onRedstoneUpdate` (needs `redstone_consumer` and signal ≥ `min_power`), `onNeighborChanged`, `onBlockStateChange`, `onNamedTick`, `onEntity` ("when an entity fires an event to this block").
- 1.21.130 notes: a block-break event for custom blocks, and `/clone`, `/structure`, `/place` fire the `onBreak` beta API event — [Learn: 1.21.130 changelog](https://learn.microsoft.com/en-us/minecraft/creator/documents/update1.21.130) (via search snippet).
- V2 custom components (Scripting 2.0): attach as a normal component key with JSON parameters (`"content:turn_to": {"into": "minecraft:stone"}`), read in script through `CustomComponentParameters.params`; per-permutation parameters override the base; several custom components receive events in listed order; registered in `system.beforeEvents.startup` via `blockComponentRegistry.registerCustomComponent`; "all the event notifications are stateless" — [Learn: Introducing Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components). V1 used a `minecraft:custom_components` array (exp 1.20.80, released 1.21.10, removed 1.21.80/1.21.90) — [format history](https://wiki.bedrock.dev/blocks/block-format-history).

**Removed data-only behaviours (history)** — [wiki.bedrock.dev Block Format History](https://wiki.bedrock.dev/blocks/block-format-history)
- 1.16.100 added triggers `on_fall_on`, `on_interact`, `on_placed`, `on_player_destroyed`, `on_player_placing`, `on_step_off`, `on_step_on`, `random_ticking`, the `events` component and responses (`add_mob_effect`, `damage`, `decrement_stack`, `set_block_property`, `spawn_loot`, ...), plus `breakonpush`, `immovable`, `onlypistonpush`, `preventsjumping`, `unwalkable`, `breathability`, `ticking`.
- 1.18.30 removed `breakonpush`, `immovable`, `onlypistonpush`, `preventsjumping`; 1.19.20 removed `unwalkable`; 1.19.50 removed `breathability`; 1.20.60 removed `unit_cube`.
- 1.20.80 removed `events`, all triggers and all event responses; `queued_ticking` renamed `tick`; custom components introduced as their replacement. (An older localized Learn page still says event responses need the Holiday Creator Features toggle; outdated.)
- 1.21.70 replaced nothing but added `replaceable`; 1.26.70 renamed `seconds_to_destroy` to `base_time_to_destroy` and removed origin/size collision boxes.

**Tick model (Bedrock)** — [minecraft.wiki Tick](https://minecraft.wiki/w/Tick)
- All chunks within simulation distance (or ticking areas) are ticked; `randomTickSpeed` default 1 (relative speed); scheduled ticks capped at 100 per chunk per game tick; fire spread and burnout use random ticks; redstone runs in 2-game-tick produce/consume phases.

### Inferences
- Bedrock's direction since 2024 is: declarative components for physical/visual properties, Script API for anything with logic. Mojang removed a data-only event/response language (`damage`, `add_mob_effect`, `set_block_state`, `spawn_loot`, `decrement_stack`, `run_command`) rather than extend it. For Mossholm (closed engine components + ADR 0050 Luau mods), this argues for keeping logic in scripts and data components for parameters, but a small, bounded set of data "effect" components (contact damage, effect on step, transform on interact) would cover most of what HCF responses did, without code.
- Bedrock's 2025-2026 additions are all "vanilla parity" building blocks (`connection` trait, `connection_rule`, `support`, `multi_block`, `redstone_producer/consumer`, `liquid_detection`, `precipitation_interactions`, `movable`, `random_offset`, `chest_obstruction`, `vibration_properties`, `leashable`, `climbable`, `block_entity`/container). It is a good checklist of what modders asked for most.
- Bedrock still has no data component for: gravity/falling, speed factor or jump factor (friction "cannot slow entities"), bounce, contact damage, suffocation, spawn rules on top, growth stages, spreading, comparator output, light passing as a function of state. Those all need scripts.

### Gaps
- Stability of `onBlockStateChange`, `onEntity`, `onNamedTick`, `onNeighborChanged`: the Learn page lists them without descriptions and with both stable and experimental monikers; whether they are `@minecraft/server` stable or beta was not determined. `onNeighborChanged` likely pairs with the `neighbor_change` component (inference, not stated).
- How `onRandomTick` is enabled without the removed `random_ticking` component (presumably binding a custom component that implements `onRandomTick` opts the block in) was not confirmed.
- Conflicts: Learn says `item_specific_speeds` "currently requires UpcomingFeatures experiment", the format history says it was released in 1.21.50. Learn's list marks `instrument_sound` experimental, the history says released 1.26.40. Learn's list (updated 2026-08-25) lacks `leashable`, `neighbor_change`, `vibration_properties`, `enchantment_power_transmitter`, `sound`, `tags`, `climbable`. `base_time_to_destroy` is "ticks" on Learn but "hardness, not seconds" on wiki.bedrock.dev.
- `light_dampening` default (believed 15 = opaque) and `tick.looping` default are not stated in the fetched sources.
- Vanilla Bedrock block tags that drive behaviour (tool tiers, `minecraft:crop`, `fertilize_area`, etc.): the Learn page URL tried returned 404; not covered.

## Q3. Catalog by mechanism family: what each edition lets content describe, and what is not expressible as data

### Takeaway
Across both editions, data covers static physical parameters (hardness, resistance, friction, light, sound, shape, push reaction, flammability, map colour, redstone conductivity, placement survival, orientation states, connections). Anything time-driven, contact-driven or neighbour-driven with logic (gravity, growth, spreading, contact damage, bounce, slowdown, comparator output, block entities' logic) is code in Java and script in Bedrock.

### Cited Findings

**Movement / surface**
- Java data: `friction` (0.6; ice 0.98), `speedFactor`, `jumpFactor`, `noCollision`, `dynamicShape` — [NeoForge](https://docs.neoforged.net/docs/blocks/), [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour$Properties.html); tags `climbable`, `fall_damage_resetting`, `can_glide_through`, `soul_speed_blocks`, `suppresses_bounce`, `causes_suffocation` — [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)). Code: collision/outline/interaction/camera shapes, `entityInside` — [mappings.dev BlockBehaviour](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html).
- Bedrock data: `friction` 0.0-0.9 (cannot slow), `collision_box` (≤ 32 boxes, up to 1.5 high), `selection_box`, `climbable` (exp 1.26.70), `entity_fall_on` threshold — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components), [history](https://wiki.bedrock.dev/blocks/block-format-history). Removed: `preventsjumping`, `unwalkable` — [history](https://wiki.bedrock.dev/blocks/block-format-history).
- Not data in either: slowdown inside (cobweb, powder snow, berry bush), bounce (slime), wall slide (honey), bubble-column push, conveyor/current push. Java needs `entityInside`/`Block` overrides; Bedrock needs `onStepOn`/script.

**Interaction**
- Java: `useWithoutItem`, `useItemOn`, `attack`, `onProjectileHit`, `getMenuProvider` (code) — [mappings.dev BlockBehaviour](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html).
- Bedrock data: `crafting_table` (`crafting_tags`, `table_name`), `leashable`, `block_entity.show_ui_on_interaction` (exp) — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components), [history](https://wiki.bedrock.dev/blocks/block-format-history). Script: `onPlayerInteract`, `onEntity` — [Learn](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent). Removed: `on_interact` trigger with `set_block_state`/`decrement_stack` responses (1.20.80).
- Not data: toggling a state on use (doors, trapdoors, levers), consuming the held item, cycling states (repeater delay) — code/script in both.

**Gravity / physics / support**
- Java: no property; falling is the `FallingBlock` class family (sand, gravel, concrete powder, anvils — training knowledge, unverified); survival via `canSurvive` + `updateShape` (code) — [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html); support tags `supports_*`, `unstable_bottom_center`, `support_override_*`, `wall_post_override` — [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)).
- Bedrock data: `placement_filter` (place-and-survive conditions: faces + neighbour block filter; pops off when no longer met), `support` (`fence`/`stair` shape offered to others) — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components). No falling component in the Learn list — [Learn list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist).
- Not data: gravity (falling block entity), structural integrity, anvil damage on landing.

**Time / growth / ticking**
- Java: `randomTicks()` flag + `randomTick()` code; scheduled ticks requested from code (`scheduleTick`), max 65,536 per game tick; random tick 3 per subchunk per tick (mean ~68 s per block) — [minecraft.wiki Tick](https://minecraft.wiki/w/Tick).
- Bedrock: `tick` component (`interval_range`, `looping`, 100 per chunk per tick) → `onTick` script; `onRandomTick`; `onNamedTick` — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components), [Learn](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent).
- Not data in either: what happens on a tick (crop stage +1, spread to neighbour, decay, oxidation, melting by light level). Every vanilla growth/spread/decay mechanic is code (Java) or script (Bedrock).

**Damage / contact**
- Java: all code (`entityInside`, step/fall hooks); only tags (`*_immune_to`, `fire`, `strider_warm_blocks`) tune who is affected — [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)).
- Bedrock: script only (`onStepOn`, `onStepOff`, `onEntityFallOn`) since the `damage` and `add_mob_effect` responses were removed in 1.20.80 — [history](https://wiki.bedrock.dev/blocks/block-format-history).

**Sound**
- Java: `sound(SoundType)` (default STONE: break/step/place/hit/fall), `instrument(NoteBlockInstrument)`; tags `inside_step_sound_blocks`, `combination_step_sound_blocks`, `crystal_sound_blocks`, `triggers_ambient_*` — [NeoForge](https://docs.neoforged.net/docs/blocks/), [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)).
- Bedrock: `sound` (sound-type id, 1.26.50), `instrument_sound` `up`/`down` (27 note ids) — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).

**Mining / breaking / drops**
- Java: `destroyTime` (hardness; -1 unbreakable), `explosionResistance`, `requiresCorrectToolForDrops`, `instabreak`, loot table (`noLootTable`, `overrideLootTable`), `noTerrainParticles`; tags `mineable/*`, `needs_*_tool`, `incorrect_for_*_tool`, `sword_efficient`, `sword_instantly_mines`, `shears_*_breaking_speed`, `dragon_immune`, `wither_immune`; item `minecraft:tool` rules; formula ceil(hardness × 30|100 / speed) — [NeoForge](https://docs.neoforged.net/docs/blocks/), [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)), [tool](https://minecraft.wiki/w/Data_component_format/tool), [Breaking](https://minecraft.wiki/w/Breaking).
- Bedrock: `destructible_by_mining` (time + `item_specific_speeds` by item id or item-tag Molang), `destructible_by_explosion`, `loot`, `destruction_particles` — [Learn](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_destructible_by_mining), [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).
- Not data: progressive drops by state that loot tables cannot express (Java loot tables are data and do handle state/tool/enchant conditions); break side effects (silverfish, XP orbs via `spawnAfterBreak`) — code.

**Placement rules**
- Java: `replaceable()`; `getStateForPlacement`, `canSurvive`, `canBeReplaced` (code); `supports_*` tags — [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html), [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)).
- Bedrock: `replaceable`, `placement_filter`, traits `placement_direction` (cardinal / facing / corner with `blocks_to_corner_with` / 16-way), `placement_position` (block_face / vertical_half), `multi_block` (2-4 parts), `connection`; script `beforeOnPlayerPlace`, `onPlace` — [Block Traits](https://wiki.bedrock.dev/blocks/block-traits), [Learn](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent).

**Fire / flammability**
- Java: `ignitedByLava()`; per-block ignite/burn odds (planks 5/20, leaves 30/60, TNT 15/100, hay 60/20); `infiniburn_*`, `soul_fire_base_blocks` tags — [Fire](https://minecraft.wiki/w/Fire), [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)).
- Bedrock: `flammable {catch_chance_modifier (5), destroy_chance_modifier, lava_flammable}` — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).
- Not data: burning transforms a block into another (Bedrock/Java both just destroy it); TNT ignite-on-burn is code.

**Redstone / signals**
- Java: `isRedstoneConductor` predicate (data-ish, set in code); outputs `getSignal`/`getDirectSignal`/`getAnalogOutputSignal` (code) — [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html).
- Bedrock: `redstone_conductivity`, `redstone_producer` (static power per permutation), `redstone_consumer` + `onRedstoneUpdate` — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).
- Not data: comparator output from contents, timing (repeater delay), logic gates — code/script.

**Light / rendering hints**
- Java: `lightLevel(state)`, `noOcclusion`, `emissiveRendering(predicate)`, `isViewBlocking(predicate)`, `hasPostProcess`, `offsetType`, `mapColor(state)`; code `propagatesSkylightDown`, `getLightBlock`, `getShadeBrightness`, `skipRendering`, `getRenderShape`, `useShapeForLightOcclusion` — [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour$Properties.html), [BlockBehaviour](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html).
- Bedrock: `light_emission`, `light_dampening`, `map_color`, `geometry` (culling, culling_layer, bone_visibility, uv_lock, n_way_visual_rotation), `material_instances` (render_method, tint_method, AO strength 0-10, face_dimming, isotropic), `transformation`, `random_offset`, `destruction_particles`, `item_visual`, `embedded_visual` — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).

**Pistons / push reaction**
- Java: `pushReaction(...)` property; stickiness of slime/honey is code — [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour$Properties.html).
- Bedrock: `movable {movement_type: push_pull | push | popped | immovable, sticky: same}` — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).

**Containers / block entities**
- Java: block entities are classes (`getMenuProvider`, BlockEntity subclasses) — [NeoForge](https://docs.neoforged.net/docs/blocks/).
- Bedrock: `block_entity {dynamic_properties}` (1.26.50), `container` (exp), `entity_storage` (exp), `show_ui_on_interaction` (exp), `chest_obstruction` — [history](https://wiki.bedrock.dev/blocks/block-format-history), [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).

**Fluids / weather / misc.**
- Java: `liquid()`, `washed_away_by_fluids`, `impermeable`, bubble-column tags, `cannot_support_snow_layer`, `snow` tag; waterlogging is code (per-class) — [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)).
- Bedrock: `liquid_detection` (waterlog, broken/popped/blocking/no_reaction, directional flow stop, clipping), `precipitation_interactions` (obstruct rain, accumulate snow, snowlogging, none) — [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).
- Spawning/AI: Java `isValidSpawn` predicate, `*_spawnable_on`, `prevent_mob_spawning_inside`, pathfinding tags and `isPathfindable` code — [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)), [mappings.dev](https://mappings.dev/1.21.5/net/minecraft/world/level/block/state/BlockBehaviour.html). Bedrock: none documented as block components (gap).
- Vibrations/enchanting: Java tags `dampens_vibrations`, `occludes_vibration_signals`, `enchantment_power_provider/transmitter`; Bedrock `vibration_properties`, `enchantment_power_transmitter` — [Block tag](https://minecraft.wiki/w/Block_tag_(Java_Edition)), [wiki.bedrock.dev](https://wiki.bedrock.dev/blocks/block-components).
- Connections: Java `walls`, `wooden_fences`, `fences`, `shulker_boxes` tags + code; Bedrock `connection` trait + `connection_rule` (all / only_fences / none, per direction) — same sources.
- Flower pots / leash / names / tags: Bedrock `flower_pottable`, `embedded_visual`, `leashable`, `display_name`, `tags`; Java tag `fences` for leads.

### Inferences (gaps for Mossholm, relative to its current components: orientation traits, half blocks, stair corners, connected fences/walls, tapered stalactites, branching wood, structure collapse, coloured light emission, sky light cap, gate swing, fluid)
- Movement/surface components Mossholm does not list yet: friction (slipperiness), speed factor (slowdown on/in), jump factor, bounce/restitution (slime), fall-damage multiplier/reset, climbable, passable-with-drag ("cobweb"), suffocation flag, step-sound mode (inside / combination). All are cheap: they are evaluated only when an entity moves, so they fit ADR 0029.
- Mining/breaking: hardness, explosion resistance (or "immune"), required tool class + tier, per-tool speed table (Bedrock `item_specific_speeds` style or Java `tool.rules` style), drop table reference, silk-touch semantics, break particles. Unbreakable = negative hardness.
- Placement: replaceable flag (with "not by itself" rule), placement filter (allowed faces + required neighbour/support block set, with "pop off when unsupported" checked on neighbour-change events, not by sweep), support-shape advertisement (Bedrock `support: fence|stair`), multi-cell blocks (Bedrock `multi_block` 2-4 parts: doors, tall plants), 16-way rotation, random visual offset (position-seeded, render only plus optionally collision).
- Fire: flammable {ignite odds, burn odds, lava-ignitable}, "burns forever on top" (infiniburn). Fire spread is inherently ticked; in Mossholm it would need a budgeted event queue started by an ignition event, bounded, never a sweep.
- Pistons/mechanical push: push reaction enum {push_pull, push, popped/destroy, immovable} + sticky group. Even without pistons yet, the same enum serves "what happens when a structure moves or collapses into it".
- Redstone-like signals: conductor flag, producer (constant power per state, faces), consumer (threshold → state change). The data side is small; the propagation engine is the work.
- Fluid interaction: Bedrock `liquid_detection` (contain / blocking / broken / popped / no_reaction, directional flow stopping) maps directly to Mossholm's fluid component as per-block reaction data.
- Weather: precipitation interaction (obstruct rain, accumulate snow, snowlogging) is per-block data; snow accumulation itself must be catch-up on observe, not random ticks.
- Rendering hints Mossholm may lack: render method (opaque, cutout, blend, double-sided), AO strength, face dimming, isotropic (random UV rotation), map colour, emissive rendering (full-bright faces independent of light emission), culling layer (same-leaf culling already decided), item/embedded visuals.
- Containers/block entities: a generic "inventory slots N" component and "UI on interact" are Bedrock's newest (still experimental) direction.
- Vibration/sound occlusion, enchant power, leash point, pot-able: niche, but each is a single flag in Bedrock.
- Time-driven mechanics: both editions rely on random ticks (Java 3 per subchunk per tick on every loaded chunk since 25w06a; Bedrock relative speed 1) or scheduled ticks for growth, spread, decay, melting, oxidation and fire. None of this is data in either edition. Mossholm's constraint means its equivalents must be expressed as "elapsed-time processes" (rate, stages, conditions) evaluated lazily from a stored timestamp on observe/load, plus bounded event-driven updates; this is a place where Mossholm can be more data-driven than Minecraft, not less.
- Contact effects (damage on step/inside, status effect, transform on step, fall-on reaction): Bedrock removed its data responses in favour of scripts; Mossholm can offer a bounded data component (damage per second, effect id, filter by entity tag) and leave anything more to Luau mods.

### Gaps
- Bedrock: no source found for a data-driven falling/gravity block component, speed factor, or bounce; I treat their absence from the Learn and wiki.bedrock.dev component lists as evidence they do not exist as of format 1.26.70 (not an explicit statement).
- Bedrock block tags with engine meaning (tool-tier tags, `minecraft:crop`, `text_sign`, etc.) and Bedrock vanilla spawn rules per block were not covered.
- Java `FallingBlock`, `CropBlock`, `LeverBlock`, `SlimeBlock`, `HoneyBlock`, `PowderSnowBlock`, `WebBlock`, `MagmaBlock` class roles are stated from training knowledge only; a Java class listing (e.g. mappings.dev package index for `net.minecraft.world.level.block`) was not fetched.
- Experimental Bedrock items (`climbable`, `block_entity.container`, `entity_storage`, `show_ui_on_interaction`, voxel-shape collision ids) may change; their parameters were not documented on the fetched pages.
