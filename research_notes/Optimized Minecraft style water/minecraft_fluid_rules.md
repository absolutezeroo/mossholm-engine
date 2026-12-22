# Fluid rules in Minecraft, Luanti and Vintage Story: a catalogue for a data-driven fluid component

Scope note on versions: as of December 2026, Minecraft Java Edition uses year-based version numbers. The Azalea client library (a Rust port of the Java client physics) states "Currently supported Minecraft version: `26.4.1`" ([Azalea README](https://raw.githubusercontent.com/azalea-rs/azalea/main/README.md)), and the minecraft.wiki history for bubble columns cites a "Java 26.4 (snap 9)" change ([Bubble Column](https://minecraft.wiki/w/Bubble_Column)). So "1.21.x" in the brief is one generation old; the fluid rules below have not changed in substance since 1.13 (2018) unless noted. Each number gives its source. The decompiled vanilla `FlowingFluid.java`, `WaterFluid.java` and `LavaFluid.java` could not be fetched: no public mirror was reachable and the GitHub code search needs authentication. Vanilla constants therefore come from (a) minecraft.wiki, (b) NeoForge's `BaseFlowingFluid.java`, whose defaults copy water, and (c) Azalea's `fluids.rs`, a line-by-line port of the vanilla entity-push code. Anything recalled from memory without a source is marked **[unverified]**.

---

## 1. Minecraft Java: source and flowing states, levels, falling

### Takeaway
A Minecraft fluid cell has a fluid type (water or lava) and either a source state or a flowing state. A flowing cell stores an amount of 1 to 7 (water steps down 1 per block, Overworld lava 2) and a falling flag. Surface height is amount/9, so a source is 8/9 ≈ 0.889 block high unless the same fluid sits above it, in which case it is a full 1.0.

### Cited Findings
- Java block state `level` 0 is a source. Levels 1-7 run in reverse of the fluid-state level, and level 8 matches the fluid state. Values above 8 can only be set with commands. — [Water, minecraft.wiki](https://minecraft.wiki/w/Water)
- Fluid height = fluid-state level / 9. A cell with the same fluid above it is full height (1.0). Level 0 (source) is 0.889 blocks; level 7 is 0.111. — [Water](https://minecraft.wiki/w/Water)
- Azalea's port of the vanilla entity-push code uses height 1.0 when the cell above holds the same fluid, otherwise `fluid.height()`. It uses the constant `0.8888889` (= 8/9) when comparing with fluid one block lower. — [Azalea fluids.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-physics/src/fluids.rs)
- Java: a flowing fluid with a source or flowing block of the same fluid directly above it gets level 8. Bedrock: level = 8 + the level of the fluid above, wrapping back to 8 above 15. A flowing fluid never has level 0. — [Fluid](https://minecraft.wiki/w/Fluid)
- Water and Nether lava gain +1 level per flowing block, up to 7, where the flow stops. Overworld and End lava gain +2 per block, up to 6, so only levels 2, 4 and 6 occur there. — [Fluid](https://minecraft.wiki/w/Fluid); [Lava](https://minecraft.wiki/w/Lava)
- Falling flag: Azalea's port of `FlowingFluid.getFlow` reads `fluid.falling` and adds a (0, −6, 0) downward component when a falling cell touches a solid face. — [Azalea fluids.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-physics/src/fluids.rs). The Water wiki page says instead that Java's `falling` fluid state "is always false, except for waterlogged copper grates" (likely a bug) — [Water](https://minecraft.wiki/w/Water). **Conflict.** The code port is the stronger source. The wiki sentence probably describes how a falling column is stored as block-state level 8 rather than a separate property.

### Inferences
- The minimum fluid state per cell is: fluid type id, source bit, amount 1..7 (3 bits), falling bit. That fits in one byte next to the fluid type, the same layout Luanti uses for `param2` (see §11).
- "Height = amount/9, full if same fluid above" is a cheap rule for rendering and for the entity "eyes in fluid" test, and needs no stored float.

### Gaps
- The exact vanilla `FluidState` property names for 26.x were not verified from source.

---

## 2. Minecraft Java: spread rules (down first, slope search, drop-off, tick delay)

### Takeaway
Each scheduled fluid tick, a cell first tries to flow straight down. If it cannot, it spreads sideways, but only toward the direction(s) whose drop is nearest within the slope-find distance (water 4). With no reachable drop it spreads in all four directions. The level falls by the drop-off per block (water 1, Overworld lava 2), and each step waits the tick delay (water 5 ticks, lava 30, lava 10 in the Nether).

### Cited Findings
- NeoForge's `BaseFlowingFluid.Properties` defaults copy vanilla water: `slopeFindDistance = 4`, `levelDecreasePerBlock = 1`, `explosionResistance = 1`, `tickRate = 5`. `getSlopeFindDistance`, `getDropOff` and `getTickDelay` return these. — [NeoForge BaseFlowingFluid.java (1.21.x branch)](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/BaseFlowingFluid.java)
- Water spreads 1 block per 5 game ticks (≈4 blocks/s). It falls without limit until stopped, and reaches 7 blocks horizontally from a source on flat ground. — [Water](https://minecraft.wiki/w/Water)
- Horizontal flow weighs each direction at 1000, then lowers that weight when a drop is reachable within 4 or fewer blocks. Water flows toward the lowest weight(s). — [Water](https://minecraft.wiki/w/Water)
- "Fluids consider the shortest distance to the edge of a cliff, and prioritize flowing in that direction." A source placed within reach of an edge flows one block wide to the edge, then falls as a one-block-wide stream. — [Fluid](https://minecraft.wiki/w/Fluid)
- **Conflict on the search range:** the Fluid page says "up to 5 blocks for water and Nether lava, up to 3 blocks for Overworld/End lava" — [Fluid](https://minecraft.wiki/w/Fluid). The Water and Lava pages both say "within four or fewer blocks" — [Water](https://minecraft.wiki/w/Water), [Lava](https://minecraft.wiki/w/Lava). NeoForge's water-copying default is 4 — [BaseFlowingFluid.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/BaseFlowingFluid.java). The "5/3" figures probably count the cell itself. The commonly cited vanilla values, water 4 and lava 2 (4 when the dimension has fast lava), are **[unverified from source]** for lava.
- Lava in the Overworld and End: 3 blocks horizontally from a source, 1 block per 30 game ticks (1.5 s). The infobox's "4 blocks" counts the source. Nether: 7 blocks, 1 block per 10 ticks. Drop-off is 1 per block in the Nether, 2 elsewhere. Nether lava has run at 10 ticks per block since 1.5 (13w02a). — [Lava](https://minecraft.wiki/w/Lava)
- Speed table: water 5 ticks per block (Overworld, End); lava 10 (Nether); lava 30 (Overworld, End). A source floating in mid-air flows down first, then 5 ticks later out to its four sides. — [Fluid](https://minecraft.wiki/w/Fluid)
- What a flowing cell checks below it: air → flowing fluid at "depth 0" (falling), continue; solid → spread to the open sides; a breakable non-solid → drop it as an item and flow in; a waterlogged block exposing liquid on top → stop (it has its own spread); another fluid → mixing rules; a source of the same fluid → stop. — [Fluid](https://minecraft.wiki/w/Fluid)
- In 26.x the Nether behaviour is a dimension attribute, not a hard-coded check: Azalea reads `EnvironmentAttribute::GameplayFastLava` from the dimension type to choose the lava push factor. — [Azalea fluids.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-physics/src/fluids.rs). Presumably the same attribute drives lava speed, range and drop-off **[unverified]**.
- Fluid self-update: `getNewLiquid` recomputes a flowing cell from its neighbours; `spreadToSides` spreads horizontally. Both exist in `FlowingFluid` in 1.16.5 through 1.21.x (signatures only). — [NeoForge Javadoc FlowingFluid 1.21.x](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.21.x-neoforge/net/minecraft/world/level/material/FlowingFluid.html)

### Inferences
- The per-fluid spread parameters Minecraft exposes (and NeoForge makes data) are exactly four: `tick_delay`, `slope_find_distance`, `drop_off` (level loss per block), and implicitly `max_amount` = 8 (range ≈ 7/drop_off). A dimension or biome may override them (the Nether lava case).
- The slope search is a bounded BFS of radius 4 around the cell, run on every spread tick. That is the expensive part. Its cost is bounded (≤ ~4 directions × 4 steps), but it runs on every horizontal step.

### Gaps
- The exact vanilla slope-search algorithm (cache keys, whether it excludes the direction it came from, `isHole` conditions) could not be read from source.

---

## 3. Minecraft Java: infinite sources, receding, game rules

### Takeaway
A flowing water cell becomes a source when two or more horizontal neighbours are sources and the cell below is solid or a source. Lava does this only when the `lava_source_conversion` game rule is on (off by default). With its source gone, flowing fluid recedes one step per tick delay, because each cell's level is recomputed from its neighbours.

### Cited Findings
- Java: a cell a fluid can enter (or a waterloggable block) becomes a water source if at least two horizontally adjacent cells are water sources and the block below does not let fluid pass. Bedrock also creates sources from two diagonally stacked sources, via a flowing block that converts 5 ticks later. — [Fluid](https://minecraft.wiki/w/Fluid)
- Once created, a source needs no support: remove its neighbours and it floats. — [Water](https://minecraft.wiki/w/Water)
- Game rules `waterSourceConversion` (default true) and `lavaSourceConversion` (default false) were added in 1.19.3 (22w44a). — [Fluid](https://minecraft.wiki/w/Fluid); [Lava](https://minecraft.wiki/w/Lava). The current Water page spells the rule `water_source_conversion`, which suggests a later rename of game rules to snake_case **[rename version unverified]**. — [Water](https://minecraft.wiki/w/Water)
- NeoForge: `FluidType.Properties.canConvertToSource` defaults to `false`. `BaseFlowingFluid.canConvertToSource(FluidState, ServerLevel, BlockPos)` delegates to the `FluidType`, so infinite sources are a per-fluid data flag. — [NeoForge FluidType.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/FluidType.java); [BaseFlowingFluid.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/BaseFlowingFluid.java)
- Receding: the wiki pages fetched do not describe it ([Water](https://minecraft.wiki/w/Water)). Mechanism **[unverified, from memory of vanilla]**: on its scheduled tick each flowing cell recomputes its level as (max neighbour amount − drop_off), or "falling full" if the same fluid is above. If the result is lower, it sets that level and schedules neighbours, so the flow drains outward one block per tick delay. Luanti's source (§11) does exactly this and is verified.

### Inferences
- Renewability is a per-fluid flag plus two numbers (minimum adjacent sources, support required). The game rule is a server or world override of the pack's value.
- "Hard to remove flowing water" is a consequence of the renew rule and the waterlogging rules (§5). A pack-level `renewable = false` fluid (Luanti's river water, §11) is a lever for map design.

### Gaps
- No primary-source confirmation of the receding cadence (one level per tick delay versus an instant cascade).

---

## 4. Minecraft Java: what fluids break or replace; fluid mixing

### Takeaway
Fluids treat "replaceable" blocks like air. Spreading water washes away plants, torches, redstone dust, carpets, snow layers and similar, and drops them as items. Lava destroys the same set without drops. Mixing: lava source + water → obsidian; flowing lava + water → cobblestone; lava falling onto water → stone; lava over soul soil next to blue ice → basalt.

### Cited Findings
- Spreading water washes away plants (not trees), snow, torches, carpets, redstone dust and some components, cobwebs, end rods, heads and flower pots, which drop as items. — [Water](https://minecraft.wiki/w/Water)
- Flowing lava destroys similar non-solid blocks but they drop no loot. Sugar cane holds lava back. Items in lava burn, except netherite items. Flowing lava breaks placed string and triggers a tripwire once. — [Lava](https://minecraft.wiki/w/Lava)
- Fluids are replaceable "in the same way that air is"; placing a block into a lava source destroys the source. — [Fluid](https://minecraft.wiki/w/Fluid)
- NeoForge `BaseFlowingFluid.beforeDestroyingBlock` calls `Block.dropResources(state, ...)`, so a modded fluid drops loot by default. `canBeReplacedWith` returns `direction == DOWN && !isSame(fluidIn)`. — [BaseFlowingFluid.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/BaseFlowingFluid.java)
- Mixing rules: (1) flowing lava touching water from any side but below → cobblestone; (2) lava flowing into water from above → stone; (3) water touching a lava source on top or sides → obsidian; (4) lava touching soul soil below and blue ice on any side → basalt; (5) water touching blue ice → brittle ice. — [Fluid](https://minecraft.wiki/w/Fluid). Basalt since 1.16 (20w13a) — [Lava](https://minecraft.wiki/w/Lava).
- Glass stops flow; ladders do not. — [Fluid](https://minecraft.wiki/w/Fluid)
- Lava turns air above it into fire only next to flammable blocks, within a 3×1×3 area directly above or a 5×1×5 area 2 blocks up. — [Lava](https://minecraft.wiki/w/Lava)

### Inferences
- In data terms this is (a) a block-side property, "floodable: drops | destroyed | blocks", which Luanti calls `floodable` + `on_flood` (§10), and (b) a fluid-pair interaction table: (this fluid state, other fluid tag or block tag, contact direction) → result block. Vintage Story already writes (b) as data (`collidesWith`, `sourceReplacementCode`, `flowingReplacementCode`, §12).

### Gaps
- No complete list of every vanilla "replaceable by fluid" block. It is a block tag/material property in code that was not fetched.

---

## 5. Minecraft Java: waterlogging

### Takeaway
A `waterlogged` boolean block state lets a non-cube block (stairs, slabs, fences, leaves, ladders, chains...) share its cell with a water source. Water flows out only through faces that are not full. Kelp, seagrass and bubble columns are always water. Lava never waterlogs.

### Cited Findings
- Waterlogging lets non-cube blocks share their space with a water source; the water stays if the block is broken. Java uses a `waterlogged` true/false state. Bedrock uses a layer system, so any block can be waterlogged through editing. — [Waterlogging](https://minecraft.wiki/w/Waterlogging)
- Java examples: chests, stairs, slabs, fences, walls, iron bars, glass panes, ladders, signs, trapdoors, campfires, candles, lanterns, chains, rails, sculk sensors, dripleaves, leaves. Not waterloggable: glass, ice, slime, honey, farmland, dirt paths. Most plants pop off rather than waterlog. — [Waterlogging](https://minecraft.wiki/w/Waterlogging)
- Waterlogged blocks are immune to freezing. Since 18w16a, water can spread onto waterloggable blocks, creating an infinite source. — [Waterlogging](https://minecraft.wiki/w/Waterlogging)
- Water flows out only from non-full faces: stairs and trapdoors give no flow from their solid face. Full waterloggable blocks (leaves, mangrove roots, copper grates) let no water flow out. — [Waterlogging](https://minecraft.wiki/w/Waterlogging); [Fluid](https://minecraft.wiki/w/Fluid)
- Kelp, kelp plant, seagrass, tall seagrass and bubble columns are "inherently" waterlogged. Kelp and seagrass exist only in water sources. — [Waterlogging](https://minecraft.wiki/w/Waterlogging); [Water](https://minecraft.wiki/w/Water)
- Since 1.19.3 (22w45a) water buckets can be emptied into waterlogged blocks. Since 1.21.9 (25w33a), sneak-clicking places water beside the block instead. — [Waterlogging](https://minecraft.wiki/w/Waterlogging)
- Bedrock 1.21.50 added a `liquid_detection` component so custom blocks can be waterlogged; it became stable in 1.21.60. — [Waterlogging](https://minecraft.wiki/w/Waterlogging)
- A sponge does not absorb waterlogged blocks. — [Water](https://minecraft.wiki/w/Water)

### Inferences
- Java's model (a boolean, water only, source only) is the source of many quirks: only water, never flowing, never other fluids. The Bedrock and Vintage Story model is better for a moddable engine: a separate fluid layer per cell, so any fluid in any state can coexist with a solid block, plus a per-face "liquid barrier height" on the solid (§12).
- Mossholm already has two-material cells (half-cell decision). A fluid layer is a third, independent slot per cell; storing it as a sparse or paletted fluid layer per chunk keeps dry chunks at zero cost.

### Gaps
- Whether flowing (non-source) water waterlogs a block in Java is not stated by the wiki.

---

## 6. Minecraft: bubble columns, kelp, ice, cauldrons, sponges

### Takeaway
Most of these "water" features are block updates or random ticks, not fluid flow. Bubble columns appear 20 ticks after soul sand or magma is placed under water sources. Water freezes on random ticks (snowy biome, sky-exposed, block light < 10). Ice melts when block light next to it is above 11. Cauldrons fill in rain on random ticks. A sponge absorbs up to 65 water blocks within taxicab distance 7.

### Cited Findings
- Bubble columns: soul sand → upward, magma block → downward. Only in water sources. A column appears 20 game ticks after placement and disappears 5 ticks after the base is broken, all at once. It stops at flowing water or waterlogged blocks. Speeds: up ≈ 11 blocks/s (Java), down ≈ 4.9 blocks/s (Java). Air refills inside the column as if out of water. 1.21.5 (25w02a) changed some entity interactions. — [Bubble Column](https://minecraft.wiki/w/Bubble_Column)
- Freezing: a water source in a snowy biome freezes if exposed to the sky directly above, block light < 10, and at least one horizontal neighbour is not water (waterlogged blocks do not count). It happens during chunk ticking (player nearby), at any time or weather, and is governed by `randomTickSpeed` since 1.20.2 (23w31a). Excluded: Cold, Deep Cold and Deep Frozen Ocean. No per-tick chance is published. — [Ice](https://minecraft.wiki/w/Ice)
- Melting: ice melts if block light next to it on any side is above 11; sky light is ignored. Meltwater flows since 1.9 (15w51a). Breaking ice makes a water source only if a movement-blocking block or fluid is below it. In the Nether no water results. — [Ice](https://minecraft.wiki/w/Ice); [Water](https://minecraft.wiki/w/Water)
- Cauldrons fill slowly in rain, "at 5% of the rate in which snow accumulates", governed by `randomTickSpeed` since 1.20.2. Powder snow fills in snowfall (3 layers on Java). Pointed dripstone under a water source fills a cauldron up to 10 blocks below. Water levels 1-3; a bottle adds or removes 1 level. — [Cauldron](https://minecraft.wiki/w/Cauldron)
- A lava source above pointed dripstone has a 15/256 (≈5.9%) chance per random tick to fill a cauldron within 10 blocks below. — [Lava](https://minecraft.wiki/w/Lava)
- Sponge: absorbs water within taxicab distance 7, up to 65 blocks, closest first. Absorption does not cross non-water blocks. — [Water](https://minecraft.wiki/w/Water)
- Nether: water placed with a bucket disappears immediately. — [Water](https://minecraft.wiki/w/Water). NeoForge models this as `FluidType.isVaporizedOnPlacement`, true when the level's water-evaporation attribute is active and the fluid is water or water-tagged. — [FluidType.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/FluidType.java)

### Inferences
- Freezing and cauldron filling are random-tick sweeps over loaded blocks, which ADR 0029 forbids. In Mossholm they must become catch-up rules computed when a chunk is observed or loaded, or event-driven (light change → melt check on that cell).
- Evaporation on placement is a per-dimension or per-biome rule ("fluids with tag X vaporize here"), not a fluid property.

### Gaps
- The freeze and melt chances per random tick, and whether melting uses random ticks, are not given by the wiki.

---

## 7. Minecraft: effects on entities (currents, swimming, drowning, fall damage, lava)

### Takeaway
Each tick, every fluid cell overlapping the entity's box contributes its flow vector. The average is scaled by a push factor (water 0.014, lava 0.0023333 or 0.007 with fast lava) and added to velocity, with a minimum push of 0.0045. Players have 300 air ticks (15 s) and then take 2 damage per second. Landing in water of any depth cancels fall damage. Lava does 4 damage per tick and sets fire for 15 s.

### Cited Findings
- Push factors: water `0.014`; lava `0.0023333333333333335`, or `0.007` when the dimension has `GameplayFastLava`. — [Azalea fluids.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-physics/src/fluids.rs). NeoForge `FluidType.Properties.motionScale` defaults to `0.014D` ("scalar applied to the fluid's velocity when it acts on an entity"); `canPushEntity` defaults to `true`. — [FluidType.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/FluidType.java)
- Push algorithm (Azalea port of vanilla `updateFluidHeightAndDoFluidPushing`):
  - Shrink the entity box by 0.001 and visit every cell it overlaps.
  - For each cell of the fluid, take height 1.0 if the same fluid is above, otherwise amount/9. Skip the cell if its top is below the box bottom.
  - Add `getFlow(cell)` to a sum, scaled by the immersion depth if that depth is < 0.4.
  - Divide by the number of cells, multiply by the push factor.
  - If the entity's |vx| and |vz| are both < 0.003 and the push is shorter than 0.0045, normalize the push to length 0.0045.
  - Record the immersion depth ("fluid height") for the swim, drown and eye logic.
  - In vanilla, non-players normalize the summed push (a commented line in the port). — [Azalea fluids.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-physics/src/fluids.rs)
- Flow vector (`FlowingFluid.getFlow` port): for each of the 4 horizontal neighbours that `affects_flow` (same fluid or empty):
  - If the neighbour has fluid, diff = own height − neighbour height.
  - If it is empty and does not block motion, look one cell lower: diff = own height − (lower height − 0.8888889).
  - Accumulate direction × diff, then normalize.
  - If the cell is falling and any horizontal neighbour (or the one above it) has a solid face, the flow becomes normalize(flow) + (0, −6, 0), normalized. — [Azalea fluids.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-physics/src/fluids.rs)
- The current pushes players and mobs at about 1.39 m/s (25 blocks per 18 s). Creative-flying players are not pushed. Depth Strider raises water movement efficiency by ⅓. Submerged mining takes 5× longer on the ground, 25× off it (Aqua Affinity removes this). — [Water](https://minecraft.wiki/w/Water)
- Items are carried until caught in an eddy or the flow ends. Mobs that float do not drown but cannot swim upstream; fish and axolotls can. Lava has pushed entities since 1.16 (20w09a). — [Fluid](https://minecraft.wiki/w/Fluid)
- Breath: 15 s for players and most mobs, then 2 HP of drowning damage per second. Respiration I/II/III give 30/45/60 s. — [Water](https://minecraft.wiki/w/Water). The 300-tick air maximum is confirmed by Mojang bug MC-265807 ("Air time is not clamped at 300 ticks") as quoted in search results — [MC-265807](https://bugs-legacy.mojang.com/browse/MC-265807) (page not opened). The air refill rate out of water was **not found** (commonly +4/tick **[unverified]**). Drowning damage is reduced by Protection and Resistance but not by armor. — [Damage (Drowning redirect)](https://minecraft.wiki/w/Drowning)
- Fall damage: water of any depth prevents it since Java 1.4.3 (earlier, 3 blocks of depth). — [Water](https://minecraft.wiki/w/Water). Each tick in lava halves the fall distance. — [Lava](https://minecraft.wiki/w/Lava). NeoForge: `fallDistanceModifier` default `0.5F`. — [FluidType.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/FluidType.java)
- Lava: 4 HP per tick, limited to once per half-second by damage immunity. Sets `remainingFireTicks` to 300 (15 s), reset each tick in lava. Horizontal speed −50%, vertical −20%. No sprint-swimming. Light level 15. — [Lava](https://minecraft.wiki/w/Lava)
- Water damages endermen, snow golems, striders and blazes (1 HP per half second); bees after 20 ticks in water. — [Water](https://minecraft.wiki/w/Water)

### Inferences
- The flow vector is a pure function of the 4 neighbours' amounts, so the client can compute it from replicated fluid state with no extra network data. Pushing can live in the deterministic `game_sim` if the amounts are integers. The 0.014 factor converts to fixed point (Mossholm uses 1/4096-block positions).
- The per-fluid entity parameters a pack needs: `push_strength`, `can_swim`, `can_drown` (or `breathable_by` tags), `drowning_damage`, `contact_damage_per_second`, `sets_on_fire_ticks`, `extinguishes`, `fall_damage_multiplier`, `movement_resistance` (horizontal and vertical), `buoyancy`.

### Gaps
- Exact swim and sprint-swim physics are out of scope (another researcher).
- The air-regain rate and Respiration's exact formula were not confirmed from primary sources.

---

## 8. Minecraft 1.18+ (and 26.x) world generation: oceans, rivers, lakes, aquifers; flowing water at generation

### Takeaway
Oceans and rivers come from a global rule: water up to sea level, and lava below Y=−54. Underground, aquifers split the world into 16×12×16 cells, each with its own fluid level (or dry). Barrier stone is added where neighbouring cells differ. Generated fluid is static, except cells near a boundary between differing aquifers: those get a scheduled tick right after generation, which makes generated waterfalls and lavafalls flow.

### Cited Findings
- Global fluid rule: below min(−54, sea level), lava with its surface at Y=−54; otherwise the dimension's default fluid up to sea level. Oceans and rivers come from this rule, not from aquifers. — [Aquifer](https://minecraft.wiki/w/Aquifer)
- Cells are 16×12×16, offset by 5 blocks on X/Z and 1 on Y from chunk boundaries. Each cell has one seeded random centre. A block checks the 12 surrounding cells and takes the four nearest centres. If the nearest is clearly closer (squared distance difference ≥ 25), the block takes its status: a Voronoi-like pattern. — [Aquifer](https://minecraft.wiki/w/Aquifer)
- Cell status, decided by `fluid_level_floodedness`: sea (sea level), fully flooded, partially flooded (level = 40·floor(Y/40) + 20 + spread, spread −10..10 in steps of 3, capped at the lowest sampled surface, can be above sea level: mountain-cave lakes) or dry. A cell is lava if its level ≤ −10 and |`lava` noise| > 0.3. No aquifers where erosion < −0.225 and depth > 0.9 (the Deep Dark is dry). — [Aquifer](https://minecraft.wiki/w/Aquifer)
- Barriers: when the two or three nearest centres are nearly equidistant and their statuses differ, a pressure term is added to terrain density, turning blocks into stone. Lids are up to ~5 blocks thick, floors and walls up to ~23. Water next to lava always gets a strong fixed pressure. — [Aquifer](https://minecraft.wiki/w/Aquifer)
- Scheduled ticks at generation: "Fluid blocks generated near a boundary between cells with different statuses receive a scheduled tick after the chunk is generated. If such a block touches air, it flows." Water directly above the Y=−54 lava layer is always scheduled. Fluid inside one cell or between identical cells is never scheduled and stays still. — [Aquifer](https://minecraft.wiki/w/Aquifer)
- Generated structures do not make adjacent fluids flow when they generate. Fluids placed as part of a structure flow immediately unless fully enclosed. — [Fluid](https://minecraft.wiki/w/Fluid)
- Caves and canyons fill with lava between Y=−55 and −63. Lava lakes appear above Y=0. Nether lava sea level is Y=32. — [Lava](https://minecraft.wiki/w/Lava)
- Configuration: an optional `aquifers` object with density functions `barrier`, `fluid_level_floodedness`, `fluid_level_spread`, `lava`, `exclusion`, `surface_level`. Omitting it disables aquifers. The global rule uses `sea_level` and `default_fluid`. — [Aquifer](https://minecraft.wiki/w/Aquifer)
- Chunk borders: the cell grid is deliberately offset from chunk boundaries, and surface sampling reaches neighbouring chunks (3 west, 1 east, 1 north and south). — [Aquifer](https://minecraft.wiki/w/Aquifer). Pending fluid ticks are saved per chunk (the `fluid_ticks` list in the chunk NBT) and resume on load **[unverified]**.

### Inferences
- The key optimisation lesson: worldgen produces fluid that is already at rest. Only cells where generation knows the fluid is unstable (a boundary with air or another level) are queued. Mossholm's worldgen can emit a "pending fluid updates" list per chunk alongside the blocks, and the server enqueues them when the chunk is first loaded. That matches the ADR 0029 rule of a budgeted event queue, never a sweep.
- A cell on a chunk border whose neighbour is not loaded must be treated as "unknown, do not drain" (Luanti's `CONTENT_IGNORE` rule, §11). Otherwise lakes drain at the view-distance edge.

### Gaps
- The exact vanilla rule for a pending fluid tick whose neighbour chunk is not loaded was not found.

---

## 9. Minecraft: player complaints and known quirks

### Takeaway
The recurring complaints are server lag from large water changes (a confirmed open bug since 1.13), flowing water that is tedious to remove, and the renew rule plus waterlogging creating sources unexpectedly. Draining ocean monuments needs sponges or mass block-filling. Mods exist only to put stable fluid to sleep.

### Cited Findings
- MC-135289 "Water updates extremely slow (server lag)": open, Confirmed, Performance. Affects 1.13 through 21w44a. Reporter's measurements (mspt, create/remove): 1.12: 4/8; 1.13: 34/81; 1.13.1-pre2: 14/18; 1.15.1: 19/31; 20w27a: 10/16; survival peaks > 150 mspt. Flushing mob farms is the typical trigger. — [MC-135289 on mojira.dev](https://mojira.dev/MC-135289)
- FluidCore, a Fabric mod, puts distant or stable fluid blocks to sleep and reports ~13% less fluid-tick CPU in one flat-world test by its author. — [FluidCore, Modrinth](https://modrinth.com/mod/fluidcore). A hosting guide lists large moving lava or water among common lag causes — [Shockbyte](https://shockbyte.com/help/knowledgebase/articles/minecraft-server-can-t-keep-up). That guide's claim that vanilla ticks every fluid block even when nothing changes is dubious: vanilla fluids use scheduled ticks triggered by changes ([Aquifer](https://minecraft.wiki/w/Aquifer) describes generated still fluid as never scheduled).
- Sponge limits (65 blocks, taxicab 7, absorption stops at non-water blocks and skips waterlogged blocks) are why draining an ocean monument is a large project. — [Water](https://minecraft.wiki/w/Water)
- Source-creation quirk: since 18w16a, water spreading onto waterloggable blocks can create an infinite source. — [Waterlogging](https://minecraft.wiki/w/Waterlogging)
- Silk Touch ice was removed in Beta 1.9 because of a water duplication loophole, then restored in 1.3.1. — [Ice](https://minecraft.wiki/w/Ice)

### Inferences
- The lag comes from bursts: one change cascades into thousands of scheduled cell updates, each doing a slope search plus block updates, neighbour notifications, light and mesh changes. A budgeted queue (Luanti's `liquid_loop_max`) with per-chunk batching of light and remesh keeps the tick bounded. It spreads a flood over more ticks instead of stalling the server, which fits ADR 0029.
- Removal tedium could be reduced by a data rule: a flowing cell with no feed drains at once instead of step by step. That is a design choice, not a Minecraft behaviour.

### Gaps
- No primary-source survey of player complaints (Reddit or forum threads were not fetched); the quirk list is drawn from the wiki and bug tracker.

---

## 10. Luanti (Minetest): liquid node definition fields

### Takeaway
Luanti declares a liquid as two node definitions (source and flowing) that point at each other. Each carries `liquid_range` (0-8, default 8), `liquid_viscosity` (0-7), `liquid_renewable` (default true), `liquid_move_physics`, `move_resistance`, `drowning` and `damage_per_second`. Other nodes opt in to being flooded with `floodable` + `on_flood`.

### Cited Findings (all from [Luanti lua_api.md, master](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md))
- `liquidtype = "none" | "source" | "flowing"`. A source "spawns flowing liquid nodes at all 4 sides and below". A flowing node is "spawned from source, spawns more flowing liquid nodes around it until `liquid_range` is reached; will drain out without a source".
- `liquid_alternative_flowing` / `liquid_alternative_source` are required when `liquidtype ~= "none"`. A standalone source that cannot flow needs `liquid_alternative_source` and `liquid_range = 0`.
- `liquid_viscosity = 0`: "Controls speed at which the liquid spreads/flows. Integer with range [0, 7]. 0 is fastest, 7 is slowest." By default it also slows players inside (overridable by `move_resistance`).
- `liquid_renewable = true`: "a new liquid source can be created by placing two or more sources nearby".
- `liquid_move_physics = nil`: true enables swim up and down, slow sinking and smooth speed change, and the `movement_liquid_*` settings apply. nil means true if `liquidtype ~= "none"`.
- `move_resistance = 0`: integer 0-7; if nil it equals `liquid_viscosity`.
- `liquid_range = 8`: "Maximum distance that flowing liquid nodes can spread around source on flat land. Integer with range [0, 8]. Set to 0 to disable liquid flow."
- `drowning = 0`: damage taken when no breath bubbles are left. `damage_per_second = 0`: damage while inside the node.
- `floodable = false`: "If true, liquids flow into and replace this node. Warning: making a liquid node 'floodable' will cause problems." `on_flood(pos, oldnode, newnode)`: returning true prevents flooding, but it "will most likely be called over and over again every liquid update interval". It is not called for schematics, VoxelManip or air.
- `paramtype2 = "flowingliquid"`: "Bits 0-2: Liquid level (0-7)... Bit 3: If set, liquid is flowing downwards (no graphical effect)".
- Mapgen aliases: `mapgen_river_water_source` is needed for sloping rivers, which require "a river liquid node with a short `liquid_range` and `liquid_renewable = false` to avoid flooding".
- `core.register_on_liquid_transformed(function(pos_list, node_list))` is called after the engine's liquid transformation modifies nodes.
- Per-player physics overrides `liquid_fluidity`, `liquid_fluidity_smooth`, `liquid_sink`.
- Drawtypes `liquid` (source) and `flowingliquid` (sloped heights, textures from `special_tiles`).

### Inferences
- Luanti's schema is the closest existing model to "a pack declares a fluid as data": a small integer for range, one for viscosity, a renew flag, and per-node damage and drowning. Its known weaknesses: two node ids per fluid, and no Minecraft-style slope search (it spreads evenly).
- River water with a short range and no renewal is a useful pattern: one fluid family, several "variants" with different range.

### Gaps
- No `liquid_finite` setting exists in current settingtypes.txt (it was removed from the engine years ago **[date unverified]**).

---

## 11. Luanti: the engine's liquid transform queue

### Takeaway
Luanti runs fluids as a global FIFO of positions (`UniqueQueue<v3s16>`) processed every `liquid_update` = 1.0 s, at most `liquid_loop_max` = 100000 per step and never more than the queue length at the start of the step. If the queue keeps growing for `liquid_queue_purge_time` seconds (default 0 = off), the oldest entries are dropped. Freshly generated map blocks run their own liquid queue once, inside `finishBlockMake`, before being sent.

### Cited Findings
- Settings: `liquid_loop_max` int, default 100000, "Max liquids processed per step". `liquid_queue_purge_time` int, default 0 (disabled), seconds the queue may keep growing before old items are dumped. `liquid_update` float, default 1.0, "Liquid update interval in seconds". `movement_liquid_fluidity` 1.0, `movement_liquid_fluidity_smooth` 0.5, `movement_liquid_sink` 10.0. — [Luanti settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
- `ServerMap::transformLiquids` limits a step to `min(queue.size(), liquid_loop_max)`, "process the whole queue at most once, to rate-limit". It then purges: if the queue has grown for longer than the purge time and holds more than `liquid_loop_max` items, "dump the oldest blocks from the queue". — [Luanti src/servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp)
- `finishBlockMake` calls `transformLiquidsLocal(..., data->transforming_liquid, ...)` on a newly generated chunk: "Process the chunk's liquid queue now. This avoids sending many duplicate block updates." What is left is copied into the global queue. — [servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp)
- Per-node algorithm (`transformLiquidsLocal`, verified from source):
  - Classify the 6 neighbours into sources, flows, "airs" (floodable) and neutrals.
  - A source never counts its bottom neighbour.
  - The node becomes a source if it already is one, or if `num_sources >= 2 && liquid_renewable`. Note this counts sources on the same level and above, with no "solid below" requirement.
  - Otherwise a side or top source gives level 7 (`LIQUID_LEVEL_MAX`).
  - Otherwise the level is the max over flowing neighbours: same level gives neighbour − 1 (falling neighbours on the same level are ignored); above gives neighbour + `WATER_DROP_BOOST` (= 4), capped at 7.
  - The node keeps its liquid only if the level ≥ 8 − `liquid_range`, otherwise it becomes `floodable_node` (air or the original node).
  - With viscosity > 1 the level moves toward the target by at most |diff|/viscosity per update (at least 1), and the node is pushed to `must_reflow` to continue next step.
  - On change it sets `param2` (level bits plus the flowing-down bit), calls `on_flood` for a floodable non-air node, records rollback, and marks the map block modified.
  - It then enqueues neighbours: for a liquid, all non-upper flows and airs; for a node that became air, all flows, so draining cascades.
  - Finally it runs one batched light update (`voxalgo::update_lighting_nodes`) for all changed nodes, `check_for_falling`, and `on_liquid_transformed`. — [servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp)
- Unloaded neighbours: a neighbour of `CONTENT_IGNORE` (not loaded) below sets `flowing_down`; on a side or above it sets `ignored_sources`. A flowing node then keeps its current level instead of draining: "Maybe there are neighboring sources that aren't loaded yet so prevent flowing away." — [servermap.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp)
- Constants: `LIQUID_LEVEL_MASK 0x07`, `LIQUID_FLOW_DOWN_MASK 0x08`, `LIQUID_LEVEL_MAX = 7`, `LIQUID_LEVEL_SOURCE = 8`. — [Luanti src/mapnode.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapnode.h)

### Inferences
- This is the reference design for Mossholm's ADR 0029 constraint. A dedup queue of cells, a hard per-step budget, batched light and remesh per step, a hook for mods, and "unknown neighbour = do not drain" at chunk borders. Its weaknesses to avoid:
  - A single global 1 s cadence for all liquids. Viscosity is emulated by partial level steps.
  - Purging drops work silently, which loses correctness.
  - Queue order is FIFO over the whole map, not per chunk, so the work has poor locality.
  - The renew rule ignores what is below the node.
- Per-chunk queues sorted by due tick (Minecraft's scheduled ticks with a per-fluid delay) plus a global budget (Luanti) combine both strengths.

### Gaps
- None material; the algorithm was read from current master source.

---

## 12. Vintage Story: liquids as a block behaviour with a separate fluid layer

### Takeaway
Vintage Story liquids are blocks with the `FiniteSpreadingLiquid` behaviour, configured in JSON:
- `spreadDelay` (ms, recommended 150) sets the speed;
- `collidesWith`, `sourceReplacementCode` and `flowingReplacementCode` are a data interaction table;
- `multiplySpread` controls whether the liquid spreads in several directions at once.

Levels are 1..7 with 7 = source. The chunk has a separate fluid layer (`BlockLayersAccess.Fluid`), so any solid block can hold a liquid, with per-face "liquid barrier heights". Despite the class name, water is effectively infinite: a bucket copies a source.

### Cited Findings
- JSON example in the class doc: `"spreadDelay": 125, "liquidCollisionSound": "sizzle", "sourceReplacementCode": "rock-obsidian", "flowingReplacementCode": "rock-basalt", "collidesWith": "lava"`. Fields: `spreadDelay` (default 150, "Controls how fast the liquid spreads"), `collidesWith`, `sourceReplacementCode`, `flowingReplacementCode`, `multiplySpread` (default true, "can spread in multiple directions at once"), `carver` (default false, rivulet carving). `MAXLEVEL = 7`; a source is `LiquidLevel == 7`. — [vssurvivalmod BehaviorFiniteSpreadingLiquid.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- Updates are delayed callbacks, not a global loop: `world.RegisterCallbackUnique(OnDelayedWaterUpdateCheck, pos, spreadDelay)` on placement and on neighbour change. — [BehaviorFiniteSpreadingLiquid.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- Spread order in `SpreadAndUpdateLiquidLevels`:
  1. If the liquid is not fed, lower its level (`TryLoweringLiquidLevel`).
  2. Otherwise try downward, unless on solid ground (barrier height 1.0).
  3. If the level > 1, look for downward paths. `downPaths` are the square points within Manhattan radius 3, searched by BFS that respects barrier heights scaled by the remaining level. Flow toward the shortest one(s).
  4. If there are no paths, spread horizontally.
  5. Then become a source if ≥ 3 horizontal neighbour sources, or 2 plus ≥ 3 diagonal sources. — [BehaviorFiniteSpreadingLiquid.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- Barrier model: a solid block's `GetLiquidBarrierHeightOnSide(face, pos)` is compared with `LiquidLevel / 7`, so a half-height barrier stops low flows but not high ones. This supports chiselled blocks ("nasty slow check, but supports chiselled blocks for good physics"). — [BehaviorFiniteSpreadingLiquid.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- The liquid is read and written through `BlockLayersAccess.Fluid` and the solid through `BlockLayersAccess.SolidBlocks`: two layers per cell, which is VS's waterlogging equivalent. — [BehaviorFiniteSpreadingLiquid.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- Hard-coded exception: "rapidwater" will not path through standard "water" ("Hard-coding crime..."). — [BehaviorFiniteSpreadingLiquid.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- Gameplay:
  - Water spreads 6 blocks from a source (7 with it).
  - A new source forms over a solid block with ≥ 3 neighbouring sources.
  - Water is effectively infinite: a bucket from a source places new water.
  - Fresh and salt water (salt since 1.18.0, propagates only from salt), plus "rapidly flowing water" (a flowing source used for water wheels, pushes at double speed).
  - Currents push entities depending on their buoyancy. — [Water, VS wiki](https://wiki.vintagestory.at/Water)
- A July 2025 forum report says placed sources seem to have a 4-block range and some natural sources 8 (version not stated, not verified). — search result summary of [VS forum "wierd water mechanics"](https://www.vintagestory.at/forums/topic/19782-wierd-water-mechanics)

### Inferences
- VS shows two ideas worth copying: the fluid as a separate per-cell layer with per-face barrier heights (better than Java's waterlogged boolean, and it matches Mossholm's half-cell shapes), and fluid interactions as pack data. Its per-block timers (`RegisterCallbackUnique`) have no global budget, so they are worse for a 1000-player server than a budgeted queue.

### Gaps
- The JSON of the vanilla VS water block (actual `spreadDelay` for water and lava) is in the game assets, not the public GitHub repos, so it was not read.
- No "finite water" mode exists in current vanilla VS according to the wiki. The class name is historical **[inference]**.

---

## 13. Modding APIs that expose fluids as data, and what a good schema carries

### Takeaway
NeoForge splits a fluid into `FluidType` (physical and entity properties: density, viscosity, temperature, light, motionScale, canSwim, canDrown, canPushEntity, canExtinguish, canHydrate, supportsBoating, fallDistanceModifier, canConvertToSource, pathfinding types, sounds) and `BaseFlowingFluid.Properties` (spread: slopeFindDistance, levelDecreasePerBlock, tickRate, explosionResistance). Vanilla groups fluids with tags (`#minecraft:water`, `#minecraft:lava`) that drive behaviour such as evaporation.

### Cited Findings
- `FluidType.Properties` defaults: `motionScale 0.014`, `canPushEntity true`, `canSwim true`, `canDrown true`, `fallDistanceModifier 0.5`, `canExtinguish false`, `canConvertToSource false`, `supportsBoating false`, `pathType WATER`, `adjacentPathType WATER_BORDER`, `canHydrate false`, `lightLevel 0` (0-15, else exception), `density 1000` (≤ 0 = lighter than air), `temperature 300`, `viscosity 1000` (higher = slower; negative throws), `rarity COMMON`, `dripInfo null` (dripstone filling), `isWaterLike false` (splash, swim sounds, conduits), `sounds` per `SoundAction`. Methods: `move(...)` (custom entity movement, false = water default), `isVaporizedOnPlacement`, `onVaporize`, `getBucket`, `isLighterThanAir`. — [NeoForge FluidType.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/FluidType.java)
- `BaseFlowingFluid.Properties` defaults: `slopeFindDistance 4`, `levelDecreasePerBlock 1`, `explosionResistance 1`, `tickRate 5`. Destroyed blocks drop their resources. — [NeoForge BaseFlowingFluid.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/BaseFlowingFluid.java)
- `isVaporizedOnPlacement` is true only when the level's water-evaporation attribute is active and the fluid is water or water-tagged, so the tag drives behaviour. — [FluidType.java](https://raw.githubusercontent.com/neoforged/NeoForge/1.21.x/src/main/java/net/neoforged/neoforge/fluids/FluidType.java)
- Luanti and VS equivalents: §10 and §12.

### Inferences — candidate data schema for a Mossholm `fluid` component (mechanism names only)
- **Identity and grouping:** fluid id; `tags` (e.g. a pack tag that interactions and evaporation rules match on, the role of `#minecraft:water`).
- **Spread (server, event-driven):**
  - `tick_delay` (game ticks per step; water 5, lava 30 or 10);
  - `max_amount` / `range` (1..8; Minecraft 8 with drop-off 1 gives 7 cells, Luanti `liquid_range`);
  - `drop_off` (1 or 2);
  - `slope_search` (0..N; 0 = Luanti-style even spread, 4 = Minecraft);
  - `renewable` { `min_adjacent_sources` (2 Minecraft and Luanti, 3 VS), `needs_support_below` (Minecraft yes, Luanti no) };
  - `viscosity` (optional partial-level steps, Luanti).
  - Dimension or biome overrides may replace these (Nether lava).
- **What it does to blocks:** a block-side `floodable` mode {`blocks`, `replaced_drops`, `replaced_destroyed`, `holds_fluid` (fluid layer) with per-face barrier heights}. A fluid-side `destroys_drops: bool`. Optional `ignites_neighbours` (lava fire rule) as a separate, bounded mechanism.
- **Interactions table:** (this fluid state source|flowing, contact side, other fluid tag or block tag) → result block (+ sound). Covers obsidian, cobblestone, stone, basalt and brittle ice, and any mod pair.
- **Entities:** `push_strength` (0.014 water), `movement_resistance` (h, v), `buoyancy` / `density`, `can_swim`, `drowns` (+ `drowning_damage`), `contact_damage` (+ interval), `ignite_ticks`, `extinguishes`, `fall_damage_multiplier` (0 water; 0.5 per tick lava), `light_emission`, `fog_colour` / `view_distance`.
- **Phase changes (no random ticks, per ADR 0029):** `freezes_to` {block, conditions: biome temperature, sky exposure, light < N} and `melts_from` {light > N}. Evaluated as a catch-up when a chunk is observed, or on a light-change event.
- **World generation:** `generated_at_rest` (only boundary cells queued, Minecraft aquifer rule).
- **Inference on what to drop:**
  - Minecraft's two-id model (Luanti source + flowing nodes) is unnecessary; a state byte suffices.
  - The waterlogged boolean is too narrow; a fluid layer per cell is better.
  - NeoForge's "arbitrary" density, viscosity and temperature numbers without defined units are weak data. Mossholm should define units or use small integer scales as Luanti does.

### Gaps
- The vanilla fluid tag list for 26.x (`#minecraft:water`, `#minecraft:lava`) was not fetched from the data pack; only indirect evidence (NeoForge "water-tagged") was found.
- Fabric's Transfer API `FluidVariant` and its attribute handlers were not researched within the call budget.
