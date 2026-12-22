# Catalog of generic, data-expressible block behaviours in Vintage Story, Luanti and Hytale (2025-2026)

Scope note: primary sources were read directly where possible (Luanti `lua_api.md` and C++ source on `master`, Vintage Story `vssurvivalmod`/`vsapi` C# source on `master` as of 2026-12, the official Hytale modding post). Hytale has **no official modding reference**; every Hytale schema detail below comes from community sites built from decompiled code or shipped assets and is marked "community". Line references are to the files as downloaded on 2026-12-22.

## Q1. Vintage Story: block JSON fields, the `behaviors` list, block entity behaviours, and elapsed-time growth

### Takeaway
Vintage Story composes a block from four layers: one C# `class` (code), a JSON-configured list of `behaviors` (reusable, engine/mod-owned C# components with JSON `properties`, run in order with an `EnumHandling` short-circuit), an `entityClass` (block entity = per-position state + tick listeners) and `entityBehaviors` (components on that block entity). Plain JSON fields carry the physical constants (resistance, tiers, drag, walk speed, light, replaceability, fertility, sounds, drops). Timed growth is **not** simulated per tick while unloaded: block entities store "last updated at total game hours" and **fast-forward** in 3-4 game-hour steps (capped at one game year) the next time they tick, replaying historical climate; this is the closest match to Mossholm's catch-up constraint. VS does still have random server block ticks (`ShouldReceiveServerGameTicks`, default every 50 ms) for things like snow melting.

### Cited Findings

**Composition model**
- Block JSON has `class` (C# block class, default "Block"), `entityClass` (block entity class "for ticking and storing data"), `behaviors` (object[]), `entityBehaviors` (object[], "mainly for mechanical power blocks"). — [VS wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties) (page itself flagged outdated; points to the [JSON reference](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.ServerMods.NoObf.BlockType.html))
- Behaviour syntax: `behaviors: [{name: "behavior1", properties: {myProperty1: "myValue1"}}, {name: "behavior2"}]`. — [VS wiki: Json Block Behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors) (flagged outdated; table "as of 1.18.14", last edited 2024-11-21)
- Every block hook iterates its behaviours with `EnumHandling handled = EnumHandling.PassThrough`; a behaviour returning `PreventSubsequent` stops the chain, any non-PassThrough result overrides the default result (e.g. `CanAttachBlockAt`, `OnBlockBroken`, `CanPlaceBlock`, `IsReplacableBy`, `OnBlockPlaced`, `OnNeighbourBlockChange`). — [vsapi Block.cs lines ~772-805, 945-975, 1156-1163, 1445-1481, 1971-1979](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs)
- Hooks available to block classes/behaviours include `OnGettingBroken` (returns remaining break seconds), `OnBlockBroken`, `OnBlockRemoved`, `OnBlockPlaced`, `OnNeighbourBlockChange`, `OnBlockInteractStart`, `OnEntityInside`, `OnEntityCollide(..., facing, collideSpeed, isImpact)`, `OnFallOnto`/`CanAcceptFallOnto` (since 1.20.4), `ShouldReceiveClientParticleTicks`/`OnAsyncClientParticleTick`, `ShouldReceiveServerGameTicks`/`OnServerGameTick`, `IsReplacableBy`, `CanAttachBlockAt`, `CanPlaceBlock`, `DoPlaceBlock`. — [vsapi Block.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs)
- `ShouldReceiveServerGameTicks` is "called every interval specified in Server.Config.RandomTickInterval. Defaults to 50ms", off the main thread; returning true schedules `OnServerGameTick` on the main thread (the base Block uses it to melt snow-covered variants when temperature > 4). — [vsapi Block.cs ~1826-1860](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs)

**Block behaviour classes present in the current source** (`vssurvivalmod/BlockBehavior/`, master pushed 2026-12-14): BreakIfFloating, BreakSnowFirst, CanAttach, CanIgnite, Chimney, Container, CreatureContainer, Door, DropNotSnowCovered, ElevatorControl, ExchangeOnInteract, FiniteSpreadingLiquid, Harvestable, HeatSource, HorUDOrientable, HorizontalAttachable, HorizontalOrientable, Ignitable, JonasBoiler, Ladder, Lockable, LongRangeParticleEmitter, MilkingContainer, MyceliumHost, NWOrientable, OmniAttachable, OmniRotatable, Pillar, PushEventOnBlockBroken, Reinforcable, Reparable, RightClickPickup, Slab, SneakPlacing, Unplaceable, Unstable, UnstableFalling, WrenchOrientable, BounceOnImpact, CabinetDoors, Coverable, CuttableTallGrass, DamageOnTouch, Display, RainDrip, RotateablePlaceable, TrapDoor, UnstableRock, plus crop behaviours (PumpkinCropBehavior). — [GitHub: vssurvivalmod/BlockBehavior](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockBehavior)

**Behaviour parameters and semantics (by family)**

Gravity / support / physics
- `UnstableFalling`: falls when unsupported. Fields: `attachableFaces` (string[]), `attachmentAreas` (face -> RotatableCube), `attachmentArea` (Cuboidi), `exceptions` (block codes it can always attach to), `fallSideways` (bool, false), `fallSidewaysChance` (0.3), `dustIntensity` (0), `fallSound`, `impactDamageMul` (1, damage to entities hit scales with fall height), `variantAfterFalling` (block it becomes on landing), `AllowUnstablePlacement` (false; replaces obsolete `ignorePlaceTest`). Used by sand, gravel, anvils, barrels, tables, snow layers... — [apidocs: BlockBehaviorUnstableFalling](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.BlockBehaviorUnstableFalling.html); usage list from [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- `UnstableRock` (cave-in): `dustIntensity` (1), `collapseChance` (0.25), `maxSupportDistance` (2), `fallSound`, `impactDamageMul` (1), `collapsedBlock`; neighbouring blocks may stabilise via attribute `unstableRockStabilization`. — [BlockBehaviorUnstableRock.cs l.153-168, 450](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BlockBehaviorUnstableRock.cs)
- `BreakIfFloating`: drops as item when surrounded by air; overrides normal drops; no properties. — [apidocs: BlockBehaviorBreakIfFloating](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.BlockBehaviorBreakIfFloating.html)
- `Unstable`: `attachedToFaces` (default "down"), `attachmentAreas`; pops off when support missing (crops, candles, torches-cactus, rails). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- `Multiblock`: `sizex`, `sizey`, `sizez`, `type`, `cposition` (multi-cell blocks: banners, trunks, paintings). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- Block field `materialDensity` (int, 9999): floats on a liquid if at/below its density (water 1000, lava 5000). — [wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

Orientation / attachment / placement
- `HorizontalOrientable` (`dropBlockFace`, `drop`), `NWOrientable` (2 states), `HorUDOrientable`, `OmniRotatable` (`rotateH`, `rotateV`, `rotateV4`, `rotateSides`, `facing` = "block"|"player", `dropChance`), `Pillar` (`invertedPlacement`; axis logs), `WrenchOrientable` (`baseCode`, `hideInteractionHelpInSurvival`), `Slab`, `HorizontalAttachable` (`handleDrops`, `dropBlockFace`, `dropBlock`, `attachmentAreas`, `attachmentArea`), `OmniAttachable` (`facingCode` default "orientation", `attachmentAreas`), `CanAttach` (`sides`: which sides other blocks may attach to), `Unplaceable` (item-only, cannot be placed), `SneakPlacing` (placement only while sneaking), `RotateablePlaceable` (+ BE `RotatablePlaceable`). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors); [source list](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockBehavior)
- `Decor`: `sides`, `sidedVariants`, `nwOrientable`, `drawIfCulled`, `alternateZOffset`, `notFullFace`, `removable`, `thickness` (face overlays: carpets, wallpaper, cave art, fallen leaves, oxidation). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- Block field `replaceable` (int): 0 ordinary, 5000 washed away by water, 6000 replaced on placement, 9000 lava, 9500 water, 9999 air. — [wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `BreakSnowFirst` (snow removed before block), `DropNotSnowCovered`. — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- Field `snowCoverage` (snow may rest on top), `rainPermeable`. — [wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

Interaction
- `ExchangeOnInteract`: `exchangeStates` (string[] of block states cycled), `sounds`, `actionLangCode` (generic "toggle between variants on use": trapdoors). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)
- `Door`, `TrapDoor`, `CabinetDoors` (+ BE `Door`, `TrapDoor`, `CabinetDoors`, `DoorBarLock`, `ToggleCollisionBox`). — [source](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockBehavior), [BE source](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockEntityBehavior)
- `Ladder`: `dropBlockFace`, `isFlexible`; block field `climbable` (bool). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors), [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `Harvestable`: `harvestTime` (s), `harvestedStack`/`harvestedStacks` (drop specs), `tool` (required tool type), `exchangeBlock` (bool), `harvestingSound`, `harvestedBlockCode` (state after harvest), `interactionHelpCode` (berry bushes, resin logs). — [BehaviorHarvestable.cs l.97-118](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BehaviorHarvestable.cs)
- `RightClickPickup` (`dropsPickupMode`, `sound`, `placeSound`), `CollectFrom` (henbox), `MilkingContainer`, `Lockable`, `Reinforcable`, `Reparable` (repair with glue items; `reparability`, `repairGain`), `RopeTieable`, `Coverable`, `Display`, `CanIgnite` (block is a fire source for igniting), `Ignitable` (block can be lit). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors); [BehaviorReparable.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BehaviorReparable.cs)
- Field `sleepEfficiency` (beds), attribute `sitHeight` (seats). — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

Damage / contact / movement
- `DamageOnTouch`: `sprintIntoDamage`, `fallIntoDamageMul` (multiplied by collision speed), `immuneCreatures`, `immuneTags`, `damageType` (default PiercingAttack), `damageTier`, `collisionSpeedThreshold`, `onEntityInsideDamageProbability`. — [BlockBehaviorDamageOnTouch.cs l.15-83](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BlockBehaviorDamageOnTouch.cs)
- `BounceOnImpact`: `sound`, `soundSpeed` (0.2), `speedMultiplier` (0.8), `maxSpeed` (0.5), `bounceFaces` (default [UP]). — [BlockBehaviorBounceOnImpact.cs l.14-52](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BlockBehaviorBounceOnImpact.cs)
- Fields `walkSpeedMultiplier` (1.0), `dragMultiplier` (1.0, "slipperiness"), `pushVector` (slope push, liquids), `collisionBox(es)`, `selectionBox(es)`, `collisionSelectionBoxes` (with `rotateY`), all with `...ByType` variants. — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `HeatSource`: `heatStrength` (warms nearby players). — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)

Mining / breaking / drops
- Fields `resistance` (seconds at mining speed 1, default 6), `requiredMiningTier` (min tier for drops), `blockMaterial` (Brick, Ceramic, Cloth, Fire, Glass, Gravel, Ice, Lava, Leaves, Liquid, Mantle, Metal, Other, Plant, Sand, Snow, Soil, Stone, Wood: selects tool mining speed), `drops` (each: `type`, `code`, `quantity {avg,var}`, `tool`, `lastDrop`, `attributes`; absent = drops itself, empty = nothing). — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `PushEventOnBlockBroken` (`eventName`: broadcast a named event when broken, used by logs/leaves for tree felling). `CuttableTallGrass`. — [wiki](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)

Fluids
- `FiniteSpreadingLiquid`: `liquidCollisionSound`, `sourceReplacementCode`, `flowingReplacementCode`, `collidesWith`, `spreadDelay`. Fields `liquidLevel` (0-7), `liquidCode`, `matterState`, `temperature`, `tempLossPerMeter`. `Steaming`. — [wiki behaviours](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors); [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

Sound / particles / rendering
- `sounds`: `walk`, `inside`, `break`, `place`, `hit`, `ambient`, `ambientBlockCount`, `byTool` (per-tool hit/break). `particleProperties`. `NoParticles`, `RainDrip`, `LongRangeParticleEmitter`, `Chimney`. — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties); [source](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockBehavior)
- Light/render fields: `lightHsv` (byte[3] hue/sat/brightness), `lightAbsorption`, `glowLevel`, `drawtype`, `renderpass`, `facecullmode` (default, nevercull, merge, collapse, mergematerial, collapsematerial, liquid), `sideopaque`, `sideao`, `sideEmitAo`, `sidesolid` (per-face), `ambientocclusion`, `tintindex` (climate tint), `randomdrawoffset`, `randomizeRotations`, `vertexFlags`, `grassWindwave`, `leavesWindwave`, `waterWave`, `reflective`, `lod0shape`/`lod2shape`, `doNotRenderAtLod2`. — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

Containers / block entity behaviours
- `Container` block behaviour + BE behaviours `Container`, `ContainedBagInventory`, `Display`, `Mannequin`; container config is in free-form `attributes` (`quantitySlots`, `inventoryClassName`, `capacityLitres`, `openSound`/`closeSound`, `retrieveOnly`, `storageType`, `spoilSpeedMulByFoodCat`, `input-face`/`output-face`, `item-flowrate`...). — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties); [BE behaviours](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockEntityBehavior)
- Current BE behaviours: AttractsLightning, Burning (fire spread on a block), CabinetDoors, ContainedBagInventory, Container, CropProp, Display, Door, DoorBarLock, Durability, ElevatorControl, FirepitAmbient, Mannequin, MaterialFromAttributes, RockRubbleFromAttributes, RotatablePlaceable, ShapeFromAttributes, ShapeMaterialFromAttributes, TemperatureSensitive, ToggleCollisionBox, TrapDoor, Coverable. — [GitHub: vssurvivalmod/BlockEntityBehavior](https://github.com/anegostudios/vssurvivalmod/tree/master/BlockEntityBehavior)

Fire / heat / items-as-blocks
- `combustibleProps` (`burnTemperature`, `burnDuration`, `meltingPoint`, `meltingDuration`, `smokeLevel`, `smeltedRatio`, `smeltedStack`, `requiresContainer`), `nutritionProps`, `transitionableProps` (`type` Cure/Perish, `freshHours`, `transitionHours`, `transitionedStack`, `transitionRatio`). — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

Growth / soil
- Fields `fertility` (0 none, 10 some grass/small trees, 100 all), `spreadGrass`, `tallGrassGrowChance`, `tickGrowthProbability`, `cropProps` (`requiredNutrient` N/P/K, `nutrientConsumption`, `growthStages`, `totalGrowthDays`, crop `behaviors` e.g. Pumpkin with `vineGrowthStage`, `vineGrowthQuantity`). Attributes `delayGrowthBelowSunlight`, `lossPerLevel`, `growthLightLevel`, `treeGen` (sapling). `MyceliumHost`. — [props](https://wiki.vintagestory.at/Modding:Block_Json_Properties); [wiki behaviours](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors)

**Elapsed-time growth (catch-up)**
- `BlockEntityFastForwardGrowth` ("Base class for farmland crops that fast forward growth"): server-only tick listener every 4500 ms (random phase), skipped unless the chunk is fully loaded; stores `totalHoursLastUpdate` (persisted as `totalHoursFertilityCheck`). On update, if elapsed game hours < 3-4 it does a cheap `ShortUpdate`; if negative (schematic imported from the future) it calls `onRollback`. Otherwise it **caps catch-up at one game year** ("Don't fast-forward for more than the past year"), computes light factor and room/greenhouse status once, then loops in 3-4 h steps, re-reading the climate **for the historical date** each step, applying a temperature-based pause roll, and calling the per-crop interval callback. World config `processCrops` disables it. — [BlockEntityFastForwardGrowth.cs l.11-160](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BlockEntityFastForwardGrowth.cs)
- Farmland, berry-bush farmland and wild fruiting bushes derive from it (`BlockEntityFarmland : BlockEntitySoilNutrition`, `BlockEntityWildFruitingBush : BlockEntityFastForwardGrowth`, `BlockEntityBerryBushFarmland`). — [BEFarmland.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BEFarmland.cs), [BEBerryBushFarmland.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BEBerryBushFarmland.cs)
- Saplings use a simpler deadline: `totalHoursTillGrowth = TotalHours + rnd * 24 * GrowthRateMod`; a 2 s tick listener checks `TotalHours >= totalHoursTillGrowth`, requires temperature >= 5 at the current date, and waits if neighbouring chunks (32 blocks away) are not loaded before running the tree generator from attribute `treeGen`. It does not replay intermediate stages: one stage per check. — [BESapling.cs l.22-140](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BESapling.cs)

### Inferences
- VS's split maps well onto Mossholm: "behaviours with JSON properties" ≈ closed set of engine components with RON parameters; "block entity" ≈ per-cell state component; the FastForwardGrowth pattern (stored last-update time + bounded catch-up loop with historical environment) is a proven design for "caught up when observed".
- Candidate gaps for Mossholm from VS: falling with sideways slide + damage on impact + variant after landing; cave-in with support distance; attach-to-face rules with attachment areas and exceptions; decor face overlays; walk-speed and drag per block; bounce; damage on touch with immunity tags; harvestable-without-breaking (state swap + drops + time); exchange-on-interact (generic state cycling); right-click pickup; lockable/reinforceable; heat source; combustion/smelt/perish properties on the block item; fertility/spreading; per-tool sounds; liquid density/floating; climate tint; replaceability priority; snow coverage/rain permeability; event broadcast on break.
- VS still pays per-tick costs for block entities (tick listeners on every loaded farmland, 4.5 s) and random game ticks; Mossholm's no-sweep rule would require these to be driven by observation/load events or a budgeted queue instead.

### Gaps
- The apidocs JSON reference navigation (full current BlockType field list, 1.21/1.22) is JS-rendered and could not be read; the wiki pages used are marked outdated (1.18.14 baseline). Newer behaviours (DamageOnTouch, BounceOnImpact, UnstableRock, CabinetDoors, Coverable, Display) were confirmed only from source, not docs.
- Exact semantics of `RainDrip`, `Chimney`, `ElevatorControl`, `Coverable`, `Reinforcable` properties not read.
- Berry bush legacy (`Legacy/BlockEntity/BEBerryBush.cs`) catch-up logic not read.

## Q2. Luanti: node definition fields, engine-interpreted groups, timers, ABM vs LBM, data vs Lua

### Takeaway
A Luanti node is one Lua table: a set of engine-interpreted **data fields** (collision, pointing, climbing, liquids, light, damage, drowning, sounds, drops, draw/param types) plus **groups** (integer ratings; some engine-interpreted like `falling_node`, `attached_node`, `bouncy`, `slippery`, `disable_jump`, `fall_damage_add_percent`, `level`, `dig_immediate`, others game-defined like dig groups) plus **Lua callbacks** for everything else. Time is handled by persistent per-node **node timers** (which, when a mapblock is re-activated, fire **once** with `elapsed` including the unloaded time), **ABMs** (random sweeps over active blocks with a `catch_up` chance reduction; exactly what Mossholm forbids) and **LBMs** (run on mapblock activation with `dtime_s`, the in-game time since last active, since 5.7.0).

### Cited Findings (all from [lua_api.md on master](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md) unless noted; also published at [api.luanti.org](https://api.luanti.org))

**Movement / surface / collision (data)**
- `walkable` (true: objects collide), `pointable` (true / false / `"blocking"` = pointable but not selectable, since 5.9.0; client-side only), `diggable` (false = never dug), `climbable` (ladder), `move_resistance` (0-7, slows players; defaults to `liquid_viscosity`), `liquid_move_physics` (swim/sink physics; nil = true for liquids), `buildable_to` (placing replaces this node), `floodable` (liquids flow into and replace it, triggers `on_flood`), `node_box`/`collision_box`/`selection_box` (multiple boxes; types regular/fixed/leveled/wallmounted/connected), `connects_to` + `connect_sides` (connected nodeboxes toward named nodes or `group:`), `leveled`/`leveled_max` (variable height / 64), `post_effect_color` (+ `_shaded`, screen tint when inside), `is_ground_content` (false = caves/dungeons won't carve it).
- Groups: `slippery` (players and items slide; more with higher value), `bouncy` (bounce speed in %; positive lets jump/sneak modulate, negative fixed), `disable_jump`, `disable_descend` (no active descend in liquids/climbables), `fall_damage_add_percent` (damage = speed × (node+100)/100 × (armor+100)/100 − 14).

**Damage / environment (data)**
- `damage_per_second` (player inside node takes this), `drowning` (damage when out of breath inside node).

**Gravity / attachment (data via groups)**
- `falling_node`: falls if no walkable node below or the node below is `buildable_to`. `float`: does not fall through liquids. `attached_node`: 1 = wallmounted direction (or below), 2 = facedir/4dir back face, 3 = always below, 4 = always above; drops as item when the support is not walkable. Sound `fall` plays when a node starts falling or detaches; `place` plays after landing.

**Interaction / placement / lifecycle (Lua callbacks)**
- `on_construct`, `on_destruct`, `after_destruct`, `on_flood` (return true to resist), `preserve_metadata` (copy meta into drops), `after_place_node`, `after_dig_node`, `can_dig`, `on_punch`, `on_rightclick` (the "place/build" key on the node), `on_dig`, `on_timer(pos, elapsed, node, timeout)` (return true to repeat), `on_receive_fields` (formspec), `allow_metadata_inventory_move/put/take`, `on_metadata_inventory_move/put/take`, `on_blast(pos, intensity)` (replaces default removal by explosions). Item-level: `on_place`, `on_secondary_use`, `on_use`, `on_drop`, `node_placement_prediction`, `node_dig_prediction` (client prediction of place/dig result; server corrects).
- `place_param2`, `wallmounted_rotate_vertical`.

**Orientation and per-node state (data: `paramtype2`)**
- `param1` = light when `paramtype = "light"`; `param2` interpreted by `paramtype2`: `flowingliquid` (level 0-7 + falling bit), `wallmounted` (6 directions + 2 rotated), `facedir` (24 rotations), `4dir`, `leveled` (nodebox height /64 or rooted plant height /16), `degrotate` (1.5° steps), `meshoptions` (plant shape + random offset/scale bits), `color` (256 palette), `colorfacedir`, `color4dir`, `colorwallmounted`, `colordegrotate`, `glasslikeliquidlevel` (64 fill levels + connect flags), `none` (free for mods). Node metadata (key/value + inventories) is separate.

**Fluids (data)**
- `liquidtype` (none/source/flowing), `liquid_alternative_flowing`/`_source`, `liquid_viscosity` (0-7), `liquid_renewable` (two sources create a new one), `liquid_range` (0-8; 0 disables flow).

**Light / rendering (data)**
- `light_source` (0-14, `core.LIGHT_MAX`), `sunlight_propagates` (sunlight passes infinitely), `drawtype`, `use_texture_alpha` (opaque/clip/blend), `tiles`/`overlay_tiles`/`special_tiles`, `color`, `palette`, `visual_scale`, `waving` (0-3: plant top, leaves, liquid), `mesh`.

**Sound (data)**
- `sounds`: `footstep` (walk on, or move through if climbable/liquid), `dig` (or `"__group"` = `default_dig_<group>`), `dug`, `place`, `place_failed`, `fall`.

**Mining / drops (data)**
- `drop`: string or `{max_items, items = {{rarity, items, tools, tool_groups, inherit_color}}}`, processed in order until `max_items`.
- Dig groups (`crumbly`, `cracky`, `snappy`, `choppy`, `fleshy`, `explody`, `oddly_breakable_by_hand`) matched against tool `groupcaps` (`times`, `uses`, `maxlevel`); node group `level` vs tool `maxlevel`: `leveldiff < 0` = cannot dig, wear scales by `3^leveldiff`. `max_drop_level` is **not** used by the engine (game must implement). `dig_immediate` = 2 (0.5 s) / 3 (instant).
- `connect_to_raillike`: raillike nodes with the same value connect.
- Groups marked `(*)` in the doc have no engine function (e.g. `not_in_creative_inventory`).

**Time: node timers, ABM, LBM**
- Node timer methods: `set(timeout, elapsed)`, `start(timeout)`, `stop()`, `get_timeout()`, `get_elapsed()`, `is_started()`; persistent per node.
- On mapblock activation the server computes `dtime_s = game_time - block timestamp`, runs LBMs with it, then steps node timers by `dtime_s`; each due timer fires **once** with `elapsed = timeout + overshoot` (not once per missed period). — [serverenvironment.cpp `activateBlock` l.545-585](https://github.com/luanti-org/luanti/blob/master/src/serverenvironment.cpp); [nodetimer.cpp `NodeTimerList::step` l.112-133](https://github.com/luanti-org/luanti/blob/master/src/nodetimer.cpp)
- ABM: "continuously and randomly called for specific nodes ... in active mapblocks"; fields `nodenames`, `neighbors`, `without_neighbors`, `interval` (10 s), `chance` (50), `min_y`/`max_y`, `catch_up` (default true: "chance value is temporarily reduced when returning to an area to simulate time lost"), `action(pos, node, active_object_count, active_object_count_wider)`.
- LBM: called when a mapblock is **activated** (not merely loaded) for matching nodes; `name`, `nodenames`, `run_at_every_load` (false = once per mapblock after the LBM's introduction, via stored timestamps), `action(pos, node, dtime_s)` (dtime_s since 5.7.0), `bulk_action(pos_list, dtime_s)` (5.10.0). Caveats: snapshot of positions; maps from 5.11.0 or older may lack timestamps; LBMs are not a reliable mapgen hook.

### Inferences
- Luanti's engine-interpreted data surface is small and physical (collision, climb, slip, bounce, jump/descend lock, fall damage, damage/drowning inside, liquids, light, fall/attach, drops/dig levels); everything behavioural (doors, crops, furnaces, fire, mesecons) is Lua. For Mossholm that list is a minimum baseline of "movement/surface" components.
- LBM `dtime_s` + node timer "fire once with total elapsed" is the catch-up-on-load pattern Mossholm wants; ABMs (random sweeps of active blocks) are the pattern to avoid. Note a single firing with total `elapsed` puts the burden of computing multiple missed stages on the callback.
- `pointable = "blocking"`, `buildable_to`, `floodable`, `is_ground_content`, `post_effect_color`, `move_resistance`, `disable_descend` are cheap per-block flags Mossholm may lack.

### Gaps
- `api.luanti.org` was not fetched separately (same source file). Exact Luanti version of `master` at fetch time not recorded (doc mentions features up to 5.14).
- ABM `catch_up` algorithm details (how much `chance` is reduced) were not read from source.
- Signals/power: Luanti has none in-engine (mesecons is a mod); not researched.

## Q3. Hytale: block types, Interactions, states, ticking/growth, gathering; data vs Java

### Takeaway
Officially, Hytale (early access since 13 January 2026 per search results citing [Wikipedia](https://en.wikipedia.org/wiki/Hytale)) is server-side-only modding with four categories: Java server plugins, JSON data assets (blocks, items, NPCs, worldgen, drop tables), art assets, save files; no client mods, no text scripting (visual scripting planned). Everything below about schema comes from **community** documentation derived from shipped assets/decompiled code: block types are JSON `BlockType` objects with physical fields (`Material`, `DrawType`, `Opacity`, `Light`, `Support`/`Supporting`, `MovementSettings`, `DamageToEntities`, `Gathering`, `BlockSoundSetId`, `ConnectedBlockRuleSet`, `State`, `TickProcedure`, `Bench`, `Seats`/`Beds`), behaviour is expressed by **Interaction chains** (JSON graphs of typed steps with `Next`/`Failed`, conditions, cooldowns), ticking by `TickProcedure` types and (since Update 3) Minecraft-style random ticks, and farming by an engine-owned `FarmingBlock` component that stores `lastTickGameTime`.

### Cited Findings

**Official**
- "Hytale Modding Strategy and Status" (2025-11-20, Slikey, Technical Director): categories = server plugins (Java .jar), data assets (JSON: blocks, items, NPCs, world generation, drop tables, loot), art assets (Blockbench), save files/prefabs; NPCs, interactions and world generation are "painful to configure in raw JSON" and limited in the Asset Editor, node editors planned; text scripting such as Lua rejected in favour of future visual scripting ("sandboxed, safe environment for sharing logic", nodes for levers, doors, spawners, triggers); "we don't intend to support any client mods". — [hytale.com](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)

**Community: BlockType fields** (doctale.dev, references "Update 3"; not stated official)
- Rendering: `DrawType` (Empty, GizmoCube, Cube, Model, CubeWithModel), `Textures`, `CustomModel*`, `Opacity` (Solid, Transparent, SemiTransparent), `RequiresAlphaBlending`, `CubeShadingMode`, `Effect`, `Tint`/`TintUp`.../`BiomeTint`, `Light` (ColorLight: colour + intensity), `Particles`, `BlockParticleSetId`, `ParticleColor`.
- Physics: `Material` (Empty, Solid), `HitboxType`, `InteractionHitboxType`, `MovementSettings` (movement modifiers), `DamageToEntities` (contact damage).
- Sound: `BlockSoundSetId`, `AmbientSoundEventId`, `InteractionSoundEventId`, `Looping`.
- Rotation: `RandomRotation`, `VariantRotation`, `FlipType`, `RotationYawPlacementOffset`.
- Support: `Support` (required support per face), `Supporting` (support given to neighbours), `SupportDropType` (BREAK drops / DESTROY no drops), `MaxSupportDistance` (0-14), `SupportsRequiredFor`, `IgnoreSupportWhenPlaced`.
- Behaviour: `Flags.IsUsable`, `Flags.IsStackable`, `Interactions` (map keyed by interaction type, e.g. Primary/Secondary), `Bench`, `Gathering`, `PlacementSettings` (Update 3 added `allowBreakReplace`), `Seats`, `Beds`, `IsDoor` (deprecated), `ConnectedBlockRuleSet` (`Rules` with `Condition` e.g. `Type: SameBlock`, `Connect`), `State` (StateData), `BlockEntity` (ECS component holder), `TickProcedure`.
- — [doctale.dev: Block Types](https://doctale.dev/plugin-development/blocks/block-types/)
- Example block: `BlockType` { `Material`, `DrawType`, `Group`, `Flags`, `Gathering.Breaking.{GatherType, ItemId}`, `BlockParticleSetId`, `ParticleColor`, `Textures`, `BlockSoundSetId`, `BlockBreakingDecalId` }; `GatherType` selects which tool breaks it fast. — [Britakee Studios GitBook (community, 2026-01-09)](https://britakee-studios.gitbook.io/hytale-modding-documentation/packs-content-creation/03-adding-a-block)
- State changes via a `ChangeState` interaction bound to Use. — [Britakee GitBook: Block State Changing](https://britakee-studios.gitbook.io/hytale-modding-documentation/packs-content-creation/04-block-state-changing)

**Community: Interactions** (inkthorne handbook, "verified against Hytale 0.7.2 (build-34)", from decompiled source)
- Root interactions (`Server/Item/RootInteractions/`) are input-triggered entry points with `Interactions`, `Cooldown` (`Id`, duration, `ClickBypass`, `Charges`, `SkipCooldownReset`, `InterruptRecharge`), `RequireNewClick`, `ClickQueuingTimeout`, `Rules` (`BlockedBy`, `Blocking`, `InterruptedBy`, `Interrupting`), per-GameMode `Settings`. Nested interactions (`Server/Item/Interactions/`) chain via `Next` and `Failed`; a step ends `Finished`/`Failed`/`Skip`.
- InteractionType triggers: Primary, Secondary, Ability1-4, Use, Pick, Pickup, CollisionEnter, CollisionLeave, Collision, Dodge, Held, Equipped, Death, Wielding, ProjectileSpawn/Hit/Miss/Bounce, OnBreak, OnBreakImpact.
- 135 registered `Type`s (77 core): flow `Serial`, `Parallel`, `Condition`, `Repeat`, `Replace`, `Chaining`, `FirstClick`, `Charging`; `Simple`; combat `DamageEntity`, `ApplyEffect`, `ApplyForce`, `ChangeStat`...; world `BreakBlock`, `PlaceBlock`, `ChangeBlock`, `ChangeState`, `SpawnPrefab`, `RemoveEntity`, `LaunchProjectile`, `Door`, `Explode`; conditions `StatsCondition`, `EffectCondition`, `BlockCondition`, `CooldownCondition`, `MovementCondition`, `GroundedCondition`.
- Custom types are Java (`SimpleInstantInteraction` / `SimpleBlockInteraction`, `BuilderCodec`, registered into `Interaction.CODEC`); the framework drives ticking (`Interaction.tick` is final).
- — [inkthorne/hytale-modding-handbook: interactions.md](https://github.com/inkthorne/hytale-modding-handbook/blob/main/docs/interactions.md)

**Community: ticking and growth**
- `TickProcedure` built-in types `BasicChance` (`NextId`, `ChanceMin`, `Chance`, `NextTicking`) and `SplitChance` (`NextIds` weighted, `ChanceMin`, `Data`, `NextTicking`); blocks flagged at chunk discovery are processed by `ChunkBlockTickSystem`; return `CONTINUE`/`IGNORED`/`SLEEP`/`WAIT_FOR_ADJACENT_CHUNK_LOAD`. Update 3 `RandomTickPlugin` adds `ChangeIntoBlock` and `SpreadTo` (`SpreadDirections`, `MinY`, `MaxY`, `AllowedTag`, `RequireEmptyAboveTarget`, `RequiredLightLevel` default 6, `RevertBlock`), with `blocksPerSectionPerTickStable` = 1 / `Unstable` = 3; per-world toggle `WorldConfig.isBlockTicking()`. — [doctale.dev: Block Ticking](https://doctale.dev/plugin-development/blocks/block-ticking/)
- Decompiled `FarmingBlock` ECS component fields: `currentStageSet`, `growthProgress`, `lastTickGameTime` (Instant), `generation`, `previousBlockType`, `spreadRate`, `executions`. — [chrommob HytaleDoc (community javadoc)](https://chrommob.github.io/HytaleDoc/com/hypixel/hytale/builtin/adventure/farming/states/FarmingBlock.html)
- Community guides describe `FarmingData` with `Stages` (model, `GrowthTime`, `LightRequired`) and sapling stages that place `.prefab.json` trees; **unverified**, AI-skill/third-party pages, names conflict with `currentStageSet`. — search results summarising [playbooks.com hytale-custom-blocks](https://playbooks.com/skills/mnkyarts/hytale-skills/hytale-custom-blocks)
- A Hytale chunk-loader mod exists to keep crops growing without players nearby, suggesting growth does not fully run while unloaded. — [CurseForge: GlymeraChunkLoader](https://www.curseforge.com/hytale/mods/glymerachunkloader)

### Inferences
- Hytale's strongest idea for Mossholm is the **Interaction graph as data**: a closed library of typed steps (break/place/change block, change state, damage, effect, spawn, conditions, cooldowns) composed in JSON, with new step types only via server code. This matches "closed set of engine-owned components + bounded mod logic" and could cover "gate swing on interact" generically (ChangeState on Use).
- `Support`/`Supporting` per face + `MaxSupportDistance` + `SupportDropType` is a data-driven generalisation of support/collapse (compare Mossholm's structure collapse).
- `lastTickGameTime` on `FarmingBlock` suggests elapsed-time-based growth when ticked, but this is inference; random ticks (Update 3) are the anti-pattern for Mossholm.

### Gaps
- No official Hytale schema reference exists (as of the sources found); all field names are community-derived and may change between updates (sources reference 0.7.2 build-34 and "Update 3").
- `MovementSettings` sub-fields (friction, speed, climb), `Gathering` sub-objects (Breaking/Harvest/Soft, drop lists), `State` definitions schema and exact farming JSON could not be verified.
- Whether Hytale growth catches up after unload: no reliable source found.

## Cross-engine summary by mechanism family (for the gap analysis)

### Takeaway
Across the three engines, the data-expressible block surface clusters into ~12 families; Mossholm already covers orientation, half/stairs shapes, connections, tapered, branching, collapse, light, sky cap, gate swing, fluid. The largest data-only gaps are movement surface modifiers, contact damage/bounce, gravity variants, attachment/support rules, harvest/state-exchange interactions, sounds per event/tool, drop tables with tool filters and tiers, replaceability/flooding, containers, and timed processes via catch-up.

### Cited Findings
- Movement/surface: VS `walkSpeedMultiplier`, `dragMultiplier`, `climbable`, `pushVector` ([VS props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)); Luanti `climbable`, `move_resistance`, `liquid_move_physics`, groups `slippery`, `bouncy`, `disable_jump`, `disable_descend`, `fall_damage_add_percent` ([lua_api](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)); VS `BounceOnImpact` ([source](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BlockBehaviorBounceOnImpact.cs)); Hytale `MovementSettings` (community, [doctale](https://doctale.dev/plugin-development/blocks/block-types/)).
- Damage/contact: Luanti `damage_per_second`, `drowning`, `post_effect_color`; VS `DamageOnTouch`, `HeatSource`; Hytale `DamageToEntities` (community). Sources above.
- Gravity/support: Luanti `falling_node`, `float`, `attached_node` 1-4; VS `UnstableFalling`, `UnstableRock`, `Unstable`, `BreakIfFloating`, `materialDensity`; Hytale `Support`/`Supporting`/`MaxSupportDistance`/`SupportDropType` (community). Sources above.
- Placement: Luanti `buildable_to`, `floodable`, `paramtype2` modes, `place_param2`, `node_placement_prediction`; VS `replaceable`, `Unplaceable`, `SneakPlacing`, attachables, orientables, `Decor`, `Multiblock`; Hytale `PlacementSettings`, `RandomRotation`, `VariantRotation`, `FlipType` (community).
- Interaction: Luanti callbacks only (Lua); VS `ExchangeOnInteract`, `Door`, `TrapDoor`, `Harvestable`, `RightClickPickup`, `Lockable`, `Ladder`, `Container`; Hytale Interaction chains (community).
- Mining/drops: Luanti dig groups + `level` + `drop` table with `rarity`/`tools`/`tool_groups`/`max_items`, `dig_immediate`, `node_dig_prediction`; VS `resistance`, `requiredMiningTier`, `blockMaterial`, `drops` with `quantity {avg,var}` and `tool`, `PushEventOnBlockBroken`; Hytale `Gathering.Breaking.GatherType/ItemId` (community).
- Sound: Luanti `footstep`, `dig`, `dug`, `place`, `place_failed`, `fall`; VS `walk`, `inside`, `break`, `place`, `hit`, `ambient`, `ambientBlockCount`, `byTool`; Hytale `BlockSoundSetId`, `AmbientSoundEventId`, `InteractionSoundEventId` (community).
- Light/render hints: Luanti `light_source`, `sunlight_propagates`, `use_texture_alpha`, `waving`, `paramtype2 = color*` palettes; VS `lightHsv`, `lightAbsorption`, `sideopaque`/`sideao`/`sideEmitAo`/`sidesolid`, `facecullmode`, `tintindex`, wind-wave flags, LOD shapes; Hytale `Light` (ColorLight), `Opacity`, `Tint`/`BiomeTint` (community).
- Time: Luanti node timers / LBM `dtime_s` / ABM `catch_up`; VS `BlockEntityFastForwardGrowth` (bounded 1-year catch-up, 3-4 h steps, historical climate), sapling deadlines, random server game ticks; Hytale `TickProcedure` + random ticks + `FarmingBlock.lastTickGameTime` (community).
- Fire/heat: VS `combustibleProps`, `CanIgnite`, `Ignitable`, BE `Burning`, `HeatSource`; Luanti has no engine fire (game Lua). Sources above.
- Signals/power: VS mechanical power via `entityBehaviors` (wiki says entity behaviours are "mainly for mechanical power blocks") ([VS props](https://wiki.vintagestory.at/Modding:Block_Json_Properties)); Luanti none in engine; Hytale official post mentions planned in-world visual scripting linking levers/doors/spawners ([hytale.com](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)).

### Inferences
- A Mossholm design that mirrors VS (named components with typed parameters, ordered, with a defined override rule) and Hytale (interaction steps as data) while keeping Luanti's flat physical flags would cover essentially everything these engines express in data; logic beyond that is code in all three (C#, Lua, Java).
- For the no-random-tick rule: adopt VS's "last update time + bounded fast-forward loop with historical environment" and Luanti's "on activation, pass dtime since last active"; reject Luanti ABMs, VS random server game ticks and Hytale random ticks.

### Gaps
- Signals/redstone-like power in data form: none of the three expose a general data-only signal system (VS mechanical power details not researched).
- Per-engine performance numbers for tick listeners vs catch-up were not found.
