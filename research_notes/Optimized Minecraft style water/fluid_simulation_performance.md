# Fluid simulation performance in voxel games: scheduling, budgets, persistence, borders, network, griefing

Research date: 2026-12-22. Sources were fetched on that date. "Master" means the source file as it stood on GitHub that day. Anything not verified in a primary source is marked **[unverified]** or listed under Gaps.

## 1. Minecraft (Java): how flow is scheduled, and its known lag sources

### Takeaway
Minecraft has no "fluid sweep". A fluid cell acts only when it holds a scheduled tick. That tick is created by a neighbour change or by the cell's own previous flow step. Still water costs nothing. The ticks sit in per-chunk containers (`LevelChunkTicks`) under a world scheduler (`LevelTicks`), with a safety cap of 65,536 fluid ticks per game tick. The lag comes from bursts: a large body that starts or stops flowing reschedules thousands of cells at once. Each cell's tick also runs a path search and sends neighbour updates. Mojang's own tracker shows water removal reaching 81 mspt in 1.13, and the bug is still open.

### Cited Findings
- Scheduled ticks are requested by blocks "for predictable behavior", for example "water schedules a tick when it needs to flow". During the scheduled-tick phase, each position that requested a tick for that game tick is processed. — [minecraft.wiki, Tick](https://minecraft.wiki/w/Tick)
- Java Edition caps scheduled ticks at **65,536 per game tick**. Bedrock caps them at **100 per chunk per game tick**. Block ticks are processed before fluid ticks. Priorities run from -3 to 3, and all fluid ticks use priority 0; ties are broken by scheduling order. — [minecraft.wiki, Tick](https://minecraft.wiki/w/Tick)
- Mojang bug MC-123728 (as quoted in search results, because the tracker page did not render): at most 65,536 scheduled block updates (TileTicks) or liquid updates (LiquidTicks) run per tick since 1.13. Ticks over the cap carry into the next tick. — [MC-123728](https://bugs.mojang.com/browse/MC-123728) (summary from search, page not read directly)
- Paper exposes the same caps as config: `environment.max-block-ticks` (default `65536`) and `environment.max-fluid-ticks` (default `65536`). The docs call them a "safety limit". — [PaperMC world configuration](https://docs.papermc.io/paper/reference/world-configuration/)
- The classes `LevelTicks<T>`, `LevelChunkTicks<T>`, `ProtoChunkTicks`, `ScheduledTick` and `TickPriority` exist in `net.minecraft.world.ticks` (1.18.2 Forge javadoc). The 1.18 Yarn names were `WorldTickScheduler` and `ChunkTickScheduler`. — [Forge javadoc 1.18.2](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.18.2/net/minecraft/world/ticks/LevelTicks.html); [mappings.dev history](https://mappings.dev/history/181248d052.html)
- Water flow rate is 5 game ticks per block ("1 block every 5 game ticks, or 4 blocks per second"). Horizontal spread is 7 blocks from a source on flat ground. Downward spread is unlimited. Direction choice: each horizontal direction starts at weight 1000, and for each enterable neighbour the game searches for a way down "reachable in four or fewer blocks". Water spreads only in the lowest-weight direction(s). — [minecraft.wiki, Water](https://minecraft.wiki/w/Water)
- Source creation: a flowing cell becomes a source when it touches ≥2 horizontal sources and sits on a solid block or a source. The game rule `water_source_conversion=false` disables this (Java). Since 18w10c (1.13), "Water can now schedule a tick before a previous scheduled tick has finished." — [minecraft.wiki, Water](https://minecraft.wiki/w/Water); [minecraft.wiki, Tick](https://minecraft.wiki/w/Tick)
- MC-135289, "Water updates extremely slow (server lag)", is open and confirmed (Performance, labels flowing_water/lag/water-updates). It affects 1.13 through 21w44a, with no fix version. The reporter's flat-world fill-then-remove test (mspt create / remove): 1.12 = 4/8, 1.13 = 34/81, 18w33a = 20/24, 1.13.1-pre2 = 14/18, 1.15.1 = 19/31, 20w27a = 10/16. A 20w27a cycle averaged 11 mspt with a peak of 124 mspt. Mob-farm flushes gave "peaks > 150 mspt". The reporter said 1.18 snapshots were worse than 1.17.1. — [mojira.dev MC-135289](https://mojira.dev/MC-135289)
- The Minecraft tick budget is 50 ms (20 TPS). Spark's guidance is to watch MSPT, not TPS, and to profile only ticks over a threshold so spikes stand out. — [spark docs, The tick loop](https://spark.lucko.me/docs/guides/The-tick-loop); [GameServerKings](https://www.gameserverkings.com/knowledge-base/minecraft/diagnosing-lag-and-low-tps/)

### Inferences
- The cost of Minecraft fluids is spiky, not steady. The 65,536 cap is a last-resort guard: at 30 Hz with a few µs per cell it would still blow a tick. The real lever is per-cell cost multiplied by burst size.
- Per-cell cost is high because every flowing tick does a short path search (≤4 blocks per horizontal direction), state comparisons and neighbour notifications. Removal costs more than creation (81 vs 34 mspt in 1.13), consistent with drain waves re-evaluating every cell as levels fall.
- Mossholm should copy the scheduling model (ticks only on change, per-chunk containers, deterministic ordering). It should replace the global safety cap with a budget sized for 30 Hz and fair across players.

### Gaps
- I could not read the vanilla source to confirm the predicate `LevelTicks` uses to decide which chunks' ticks run, or the exact lava delays (commonly 30 ticks in the Overworld and 10 in the Nether **[unverified]**; the Water page did not cover lava).
- No primary measurement found of "drained ocean" or "generation-time water scheduled on load" lag in current versions. The MC-135289 numbers are the best public data.

## 2. What Paper, Purpur, Lithium and fluid mods change

### Takeaway
No mainstream server fork offers a real "flowing-water limiter". Paper only exposes the vanilla 65,536 cap (`max-fluid-ticks`) and a water-over-lava speed. Lithium's changelog only shows a fluid-flow correctness fix. The fluid-specific optimisations live in small Fabric/Forge mods: distance sleeping, stability sleeping, adaptive per-tick limits. Their published gains are modest (FluidCore: 2.63% → 2.29% CPU on one test).

### Cited Findings
- Paper's fluid options: `environment.max-fluid-ticks` (default `65536`), `environment.max-block-ticks` (default `65536`) and `environment.water-over-lava-flow-speed` (default `5`). There is no option to disable or limit flowing water or lava. — [PaperMC world configuration](https://docs.papermc.io/paper/reference/world-configuration/)
- Related Paper chunk options: `chunks.max-auto-save-chunks-per-tick` (default 24), `chunks.min-chunk-unload-count` (50), `chunks.min-chunk-unload-fraction` (0.05). The unsupported `unsupported-settings.disable-world-ticking-when-empty` (default false) stops ticking when no players or force-loaded chunks exist. — [PaperMC world configuration](https://docs.papermc.io/paper/reference/world-configuration/)
- Lithium 0.16.3 (for MC 1.21.5) lists a fix to a fluid flow calculation that caused mod compatibility problems. No dedicated fluid-tick optimisation was found in the search results. — [Modrinth, Lithium version](https://modrinth.com/mod/lithium/version/xcELvp6R) (via search summary)
- FluidCore (Fabric, MC 1.20.1 only, server-side) puts fluid blocks **more than 96 blocks from any player** to sleep. Fluids **unchanged for 60 ticks** are gradually put to sleep even near players, and sleeping fluids wake when a nearby block changes. Sleep data is cleaned up on chunk unload. Spark benchmark on a flat world with a large water area: fluid-tick CPU **2.63% vanilla vs 2.29%** (~13%). No run counts or hardware are given. — [Modrinth, FluidCore](https://modrinth.com/mod/fluidcore)
- FluidCore's page claims vanilla "ticks every single water and lava block every few game ticks, even when no player is nearby" (as summarised in search results). This contradicts the vanilla model, where only cells with a scheduled tick act. — [CurseForge FluidCore](https://www.curseforge.com/minecraft/mc-mods/fluidcore) vs [minecraft.wiki, Tick](https://minecraft.wiki/w/Tick). Treat the mod's description as marketing.
- Fluidium (server-side) delays the ticking of fluid far from players, with a configurable distance and skip chance. FFTick (Forge) patches the "Flowing Fluids" mod to limit expensive fluid work per tick and adapt to server load. Flowing Fluids (finite-water mod) changed its algorithm in a Fabric 1.21.1 release so fluids "settle faster" and removed "excessive roaming stray water levels". It exposes tick-delay settings for water and lava. — [CurseForge Fluidium](https://www.curseforge.com/minecraft/mc-mods/fluidium); [CurseForge FFTick](https://www.curseforge.com/minecraft/mc-mods/fftick); [Modrinth Flowing Fluids](https://modrinth.com/mod/flowing-fluids) (all via search summary)

### Inferences
- The modding ecosystem converges on three levers: (a) do not tick what is not observed (distance), (b) stop re-ticking what has not changed (stability), (c) a per-tick work cap that adapts to load. Mossholm can build all three in from the start instead of patching them on.
- Finite-water mods (Flowing Fluids) show the classic CA problem of "roaming stray levels" (1-level puddles that never settle). Any finite or volumetric design needs an explicit settle or evaporation rule.

### Gaps
- Purpur's fluid options were not checked (no source fetched). The Lithium source was not inspected for fluid mixins.
- No server-wide "flow cap per region" plugin was found with documentation.

## 3. Minecraft: pending fluid ticks across chunk unload and reload, and flow at the simulation edge

### Takeaway
Pending fluid ticks are persisted per chunk in the chunk save (`fluid_ticks`), with a delay that may be negative when overdue, so flow resumes exactly where it stopped. Generated water is handled by a separate `PostProcessing` list, so liquids such as cave springs flow once after generation. At the edge of the ticking area, flow enters the first block of a non-ticking chunk and is "suspended there" until that chunk ticks.

### Cited Findings
- Chunk NBT holds `block_ticks` and `fluid_ticks`: lists of "active" blocks or liquids waiting for an update. Entry fields: `i` (block id), `p` (priority), `t` ("number of ticks until processing should occur. May be negative when processing is overdue"), `x, y, z`. "Tile Ticks represent block updates that need to happen because they could not happen before the chunk was saved." In 21w43a (1.18), `Level.LiquidTicks` and `Level.LiquidsToBeTicked` moved to `fluid_ticks`. — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- `PostProcessing` (proto-chunks) holds 24 lists, one per section, of packed positions that "need to receive an update when a proto-chunk turns into a full chunk". Its purpose is to "make liquids flow after generating a source block, such as springs in caves". In proto-chunks, "tick updates stored in block_ticks, and fluid_ticks are ignored" (marked [verify] on the wiki). — [minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
- Load levels: Entity Ticking (≤31) has everything. Block Ticking (32) has no entity processing and no chunk (random) ticks. Border (33): a block "can request a scheduled tick, but it does not get processed until the chunk gets a load level of 32 or below". Flowing water or lava "can spread to the first adjacent block outside a block ticking chunk, but the flow becomes suspended there until the border chunk has a greater load level." Block entities, scheduled ticks and chunk ticks run in the simulation square plus a one-chunk frame (`l = min(2s+3, 65)`, s = simulation distance), while entity ticking uses `l = min(2s+1, 63)`. Simulation distance was added in 21w38a (1.18). Bedrock has the same suspension at the edge. — [minecraft.wiki, Chunk](https://minecraft.wiki/w/Chunk) (revision of 19 Dec 2026)
- Since 25w06a (1.21.5), fully loaded chunks receive random ticks regardless of player distance. — [minecraft.wiki, Tick](https://minecraft.wiki/w/Tick)

### Inferences
- "Persist the pending ticks with a relative delay" is the proven way to make flow survive unload and reload deterministically. It maps directly onto Mossholm's per-tick journal: a per-chunk pending-flow list saved with the chunk.
- "Suspend at the border cell" is the proven answer for flow into unloaded or non-simulated chunks. The flow writes at most one cell into the neighbour (or none), leaves the tick pending, and resumes when that chunk becomes active. No cross-chunk load is ever forced by water.

### Gaps
- No source on how many pending fluid ticks a large unloaded flow typically leaves, or on the load-time cost of re-arming them.

## 4. Luanti (Minetest): the liquid transform queue

### Takeaway
Luanti runs one global, de-duplicated FIFO (`UniqueQueue<v3s16>`) of liquid positions. The queue is processed once per `liquid_update` interval (default **1.0 s**), at most `min(queue size, liquid_loop_max)` items per step (default **100,000**). Optionally, the oldest entries are dropped when the queue keeps growing (`liquid_queue_purge_time`, default 0 = off). The queue is not saved. Instead, a `ReflowScan` re-derives pending flow whenever a block is loaded into memory, and freshly generated chunks have their liquid queue drained locally before being sent, to avoid duplicate block updates.

### Cited Findings
- Settings: `liquid_loop_max` "Max liquids processed per step", int, default 100000, range 1–4294967295. `liquid_queue_purge_time` "The time (in seconds) that the liquids queue may grow beyond processing capacity until an attempt is made to decrease its size by dumping old queue items. A value of 0 disables the functionality", default 0. `liquid_update` "Liquid update interval in seconds", default 1.0, min 0.001. — [luanti builtin/settingtypes.txt (master)](https://github.com/luanti-org/luanti/blob/master/builtin/settingtypes.txt)
- `ServerMap::transformLiquids` comment: "process the whole queue at most once, to rate-limit". It sets `liquid_loop_max = min(m_transforming_liquid.size(), setting)`. If the queue grew for longer than the purge time and is still larger than `liquid_loop_max`, it pops the oldest entries until `liquid_loop_max` remain ("DUMPING N blocks from the queue"). — [luanti src/servermap.cpp (master)](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp)
- In `transformLiquidsLocal`, each processed node re-queues affected neighbours: flows, airs not above, and neighbouring flows when a flow turns to air. Nodes that have not reached their level "due to viscosity" go to `must_reflow` and are re-queued at the end. Changed nodes are batched for one lighting update and one `on_liquid_transformed` script callback per step. — [servermap.cpp](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp)
- After map generation (`finishBlockMake`): "Process the chunk's liquid queue now. This avoids sending many duplicate block updates." The remainder is copied into the global queue. — [servermap.cpp](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp)
- `ServerMap::loadBlock`: when a block is newly inserted into memory (`created_new`), `ReflowScan::scan(block, &m_transforming_liquid)` runs. It scans every column of the 16³ block plus the neighbouring columns of adjacent blocks, "as they might contain liquid nodes that weren't allowed to flow to prevent gaps". It uses a 3×3×3 cached block lookup to avoid costly map fetches. — [servermap.cpp](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp); [src/reflowscan.cpp (master)](https://github.com/luanti-org/luanti/blob/master/src/reflowscan.cpp)

### Inferences
- Luanti trades persistence for a load-time rescan. That costs CPU on every block load (a column scan of each 16³ block) but needs no pending-flow storage. Mossholm already loads chunks asynchronously, so a bounded reflow scan could run off-tick, but persisted pending ticks (Minecraft style) are cheaper at load.
- The purge feature shows a real failure mode: a queue that cannot keep up grows without bound. Dropping old entries keeps the server alive but leaves water frozen mid-flow. That is acceptable only because the reflow scan re-arms it on the next load.
- A global FIFO has no fairness: one player's flood starves everyone else's flow. Mossholm's queue should be partitioned (per chunk or per player region) with round-robin.

### Gaps
- No GitHub issue on Luanti liquid slowness was fetched, so recent changes such as liquid-performance PRs are not covered. The defaults above are as of master on 2026-12-22.

## 5. Other engines and games

### Takeaway
Every engine found uses an event- or callback-driven local rule with integer levels (7 or 8 levels): Vintage Story (per-position unique callbacks, 150 ms default delay), Hytale (per-section ticking bitset, a nibble level, 8 levels max). Terraria and Dwarf Fortress use volumetric levels (0–255, 1–7) and pay for it with settle passes, duplication bugs and pressure "teleport" searches. Hytale's network batching thresholds (1 / 2–1023 / ≥1024 changes per section) are a directly reusable pattern.

### Cited Findings
- **Vintage Story** (`vssurvivalmod`, `BlockBehavior/BehaviorFiniteSpreadingLiquid.cs`, master): `MAXLEVEL = 7`, `spreadDelay` default 150 ms (the JSON example uses 125), configurable per block in JSON (`"FiniteSpreadingLiquid"` behaviour with `spreadDelay`, `collidesWith`, `sourceReplacementCode`, `flowingReplacementCode`). Updates are scheduled only on placement and in `OnNeighbourBlockChange`, through `world.RegisterCallbackUnique(OnDelayedWaterUpdateCheck, pos, spreadDelay)`, server side only. — [BehaviorFiniteSpreadingLiquid.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)
- The API doc of `RegisterCallbackUnique`: "Ignores any subsequent registers for the same blockpos while a callback is still in the queue. Used e.g. for liquid physics to prevent unnecessary multiple updates." — [vsapi IWorldAccessor.cs](https://github.com/anegostudios/vsapi/blob/master/Common/API/IWorldAccessor.cs)
- **Hytale** (unofficial docs from decompiled server code, undated): `FluidSection` per chunk section, holding a palette of fluid ids (`ISectionPalette`) plus a packed nibble level array (`levelData`, 16384 bytes). `Fluid.MaxFluidLevel` defaults to 8. The empty state is always (id 0, level 0). Ticking runs only for sections whose `BlockSection` ticking-block count is non-zero, iterating `forEachTicking`. `FluidTicker.FlowRate` is in seconds, converted with world TPS. `process()` may spread, demote (`CanDemote`), or "wait for an adjacent chunk to load". Replication: 1 change → `ServerSetFluid`; **2–1023** changes → `ServerSetFluids(section, SetFluidCmd[])`; **≥1024** → a cached full-section packet. Recipients are only players whose `ChunkTracker` has the chunk loaded. Any change invalidates the section's lighting. Setting a fluid marks the chunk for saving and sets the block's ticking flag. — [hytale-docs.pages.dev, Fluid System](https://hytale-docs.pages.dev/modding/content/fluid) (unofficial; no per-tick budget is documented)
- Hytale community mods add infinite-source conversion (BetterWater, Infinite Fluids) and flow that continues after the source is removed (Interactive Fluids), which suggests vanilla Hytale fluids drain when unsourced. — [CurseForge BetterWater](https://www.curseforge.com/hytale/mods/betterwater); [CurseForge Interactive Fluids](https://www.curseforge.com/hytale/mods/interactive-fluids) (via search summary)
- **Terraria** (wiki; code references from 1.4.4.9–1.4.6.1): liquid amount per tile on a 0–255 scale. On world load "all flowing liquids are explicitly settled" (a "Settling liquids" phase), trapped liquid is specially processed, and remaining trapped liquid is deleted. Liquids spread over a large flat space "can spread so thinly that they dissipate entirely". "As liquids flow, their volume tends to increase", which causes duplication glitches. Water occasionally has "difficulty leveling out large volumes", and reloading can remedy it. — [terraria.wiki.gg, Liquids](https://terraria.wiki.gg/wiki/Liquids); [terraria.wiki.gg, Water](https://terraria.wiki.gg/wiki/Water) (via search summary)
- **Dwarf Fortress** (40d-era wiki): fluid depth 1–7. Every fluid tile deeper than 1/7 is checked each frame; it tries down, then sideways, then up under pressure, and water may "teleport" to a distant tile. Pressure lets water climb if the source is higher. — [DF wiki 40d:Water flow](https://dwarffortresswiki.org/index.php/40d:Water_flow); [DF wiki Pressure](https://dwarffortresswiki.org/Pressure) (via search summary; the page itself returned 429)
- **DwarfCorp**: one "Water Cell" per voxel (level byte 0–255, flow vector, type). Per iteration: evaporate if below a threshold, move down, then spread to 4 neighbours ordered by the flow vector in random amounts. Only cells with water are processed. No pressure model ("water never flows upward"). No numbers are given. — [Game Developer, How water works in DwarfCorp](https://gamedeveloper.com/programming/how-water-works-in-dwarfcorp)

### Inferences
- The 7–8 integer level model (Minecraft, VS, Hytale) is the cheap, deterministic, network-friendly choice. Volumetric 0–255 models (Terraria, DwarfCorp, DF) bring settle passes, rounding duplication and evaporation hacks. That is a poor fit for an authoritative server with exploit-sensitive economics (duplication = an exploit).
- VS's `RegisterCallbackUnique` and Luanti's `UniqueQueue` are the same idea: de-duplicate pending updates per position. That alone collapses N neighbour notifications into one evaluation.

### Gaps
- Veloren, Cube World, Teardown and 7 Days to Die were not researched within the tool budget. No sources were found for them.
- Whether Vintage Story persists pending liquid callbacks across unload was not verified. `RegisterCallbackUnique` looks in-memory **[unverified]**.
- No official Hytale fluid documentation (2025–2026) was found; the docs above are community reverse-engineering.
- Terraria's internal identifiers (`Liquid.maxLiquid`, `LiquidBuffer`, `panicMode`/quick-settle) could not be confirmed from any source. I recall them from memory: a capped active-liquid list with a "panic" full-world settle when it overflows **[unverified]**.

## 6. Research and blog techniques: CA fluids, dirty regions, sleeping cells

### Takeaway
The general-purpose speedups are: process only active (dirty) regions, use chunk-sized dirty rectangles that grow from changes, put cells to sleep after N stable steps, and update in a checkerboard of chunks so threads never touch the same cells (Noita). For voxels, cellular automata remain "the most commonly used method".

### Cited Findings
- **Noita** (Petri Purho, GDC 2019): the world is split into **64×64 chunks**, each with a dirty rect of "which pixels need to be updated". Only dirty pixels are iterated ("a huge benefit"). Updates go bottom-up. Multithreading uses a checker pattern of four passes: in each pass every other 64×64 chunk is updated, and pixels may move up to 32 pixels into neighbours, so no locks or atomics are needed. — [80.lv, Noita: a game based on falling sand simulation](https://80.lv/articles/noita-a-game-based-on-falling-sand-simulation/); talk: [GDC Vault, Exploring the Tech and Design of Noita](https://gdcvault.com/play/1025695/Exploring-the-Tech-and-Design)
- w-shadow (2009): cellular automata are "a faster but less accurate way" to simulate water. For fluids it can be better to store a continuous mass per cell than discrete states. — [w-shadow.com, Simple Fluid Simulation With Cellular Automata](https://w-shadow.com/blog/2009/09/01/simple-fluid-simulation)
- A voxel-fluid paper says the most commonly used method in voxel engines is cellular automata on a regular grid. A Utrecht MSc thesis (2022), "Cellular Automata Fluid Physics For Voxel Engines", adds momentum advection and compression constraints to simple CA. — [Springer, s40869-016-0020-5](https://rd.springer.com/article/10.1007/s40869-016-0020-5); [Utrecht student theses](https://studenttheses.uu.nl/handle/20.500.12932/42762) (abstract via search summary; the page returned 403)
- FluidCore stability sleeping: 60 unchanged ticks → sleep, wake on nearby block change. — [Modrinth FluidCore](https://modrinth.com/mod/fluidcore)

### Inferences
- With Minecraft-style rules (source → levels 7..1), cells are naturally "asleep" once their level matches the rule. There is no need for a stability counter, because a cell only runs when a neighbour changed. Stability sleeping matters for volumetric or finite CAs that oscillate.
- Noita's checkerboard is relevant if Mossholm ever parallelises flow within a tick. With 32³ chunks and a max reach of 1 cell per step, a 2×2×2 colouring (8 passes) keeps writes disjoint and the result deterministic regardless of thread count.

### Gaps
- No GPU CA fluid source fit an authoritative CPU server; not pursued.

## 7. Design patterns that fit Mossholm's constraints (ADR 0029: cost follows activity)

### Takeaway
The evidence supports this architecture. Event-driven integer-level flow (Minecraft rules) with de-duplicated per-position scheduled ticks in per-chunk containers. A per-tick budget split fairly across chunk queues. Pending ticks persisted with the chunk, using relative delays. Flow suspended at the edge of loaded or active chunks. Generation-time water settled at generation (post-processing) so loaded oceans start still. Per-section batched network deltas with a full-section fallback. Clients receive flow; they do not predict it.

### Cited Findings
- Event-only scheduling: Minecraft schedules a tick when water "needs to flow" ([Tick](https://minecraft.wiki/w/Tick)). VS schedules only on placement or neighbour change ([BehaviorFiniteSpreadingLiquid.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BehaviorFiniteSpreadingLiquid.cs)). Hytale ticks only sections with a non-zero ticking count ([Hytale Fluid docs](https://hytale-docs.pages.dev/modding/content/fluid)).
- De-duplication: `RegisterCallbackUnique` ([vsapi](https://github.com/anegostudios/vsapi/blob/master/Common/API/IWorldAccessor.cs)); `UniqueQueue<v3s16>` ([Luanti servermap.cpp](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp)).
- Budgets: Java 65,536 per tick globally; Bedrock **100 per chunk per tick** ([Tick](https://minecraft.wiki/w/Tick)); Luanti 100,000 per 1 s step ([settingtypes.txt](https://github.com/luanti-org/luanti/blob/master/builtin/settingtypes.txt)).
- Bounded spread: 7 blocks horizontal from a source, a path search ≤4 blocks ([Water](https://minecraft.wiki/w/Water)). VS `MAXLEVEL = 7`; Hytale `MaxFluidLevel = 8`.
- Persistence of pending flow: `fluid_ticks` with possibly negative `t` ([Chunk format](https://minecraft.wiki/w/Chunk_format)); Luanti `ReflowScan` on load instead ([reflowscan.cpp](https://github.com/luanti-org/luanti/blob/master/src/reflowscan.cpp)).
- Generation-time water: Minecraft `PostProcessing` lists ([Chunk format](https://minecraft.wiki/w/Chunk_format)); Luanti drains a generated chunk's queue before sending it ([servermap.cpp](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp)); Terraria settles all flowing liquid on world load ([Liquids](https://terraria.wiki.gg/wiki/Liquids)).
- Edge of simulation: suspend at the first outside cell ([Chunk](https://minecraft.wiki/w/Chunk)); Hytale "wait for an adjacent chunk to load" ([Hytale Fluid docs](https://hytale-docs.pages.dev/modding/content/fluid)).
- Distance and stability sleeping: FluidCore 96 blocks / 60 ticks ([Modrinth](https://modrinth.com/mod/fluidcore)).

### Inferences (proposed for Mossholm; design judgement, not sourced fact)
- **Scheduling**: a per-chunk `PendingFlow` container (position → due tick, insertion sequence), de-duplicated per position, plus a world-level index of chunks with due work. A cell is scheduled only by (a) a block edit next to fluid, (b) a fluid cell's own state change notifying its 6 neighbours, (c) a load-time re-arm. Static water is never in any container. Order by (due tick, chunk position, insertion sequence) for determinism (no HashMap iteration, INV for `game_sim`).
- **Budget and fairness**: one per-tick fluid budget in cells (config, e.g. a few thousand at 30 Hz; must be measured). It is distributed round-robin over chunks with due work, each chunk capped per tick, in the spirit of Bedrock's 100 per chunk. Overflow stays pending (Minecraft carries over, Luanti drops; carry over). A single flood then slows only its own chunks. Each chunk's backlog is attributed to the player whose edit seeded it, for rate-limiting and griefing telemetry.
- **Bounded spread per event**: keep Minecraft's hard bounds (7 levels horizontal, a ≤4-cell downhill search). Falls are unbounded vertically in MC; Mossholm could cap a single cascade (e.g. a column fall resolved as one event, similar to the falling-tree precedent: one bounded server event, one message).
- **Unobserved regions**: chunks loaded but not inside any player's simulation radius keep their pending ticks frozen (Minecraft's border behaviour). When a player comes near, the backlog is replayed under the normal budget. Optionally an "instant settle" off the tick thread: compute the steady state of a closed basin in an async task and apply it as one batched change. That fits "caught up, bounded, when observed or loaded".
- **Flow into unloaded chunks**: never forces a load. The flow writes nothing across the border, keeps the tick pending in the source chunk, and the neighbour's load re-arms it (persisted ticks or a border-only reflow scan, Luanti style, limited to the faces).
- **Generation**: worldgen emits settled water only (oceans and lakes as sources, no flowing cells). Springs or overhangs that would flow are listed per chunk (Minecraft `PostProcessing`) and either settled inside the async generation task or queued once when the chunk first becomes active.
- **Persistence**: save `PendingFlow` with the chunk (position, relative delay, sequence) in the same journal transaction as the cell changes, so a crash never leaves water half-applied without its pending ticks.
- **Client**: receive only (no prediction). Flow is server-paced at 4 blocks/s in MC terms, so a round-trip of latency is not noticeable, and predicting flow would duplicate the CA on the client with misprediction risk. The client can interpolate surface heights visually.

### Gaps
- No source measured the per-cell cost of a Minecraft-style flow step in a modern implementation. Mossholm must benchmark its own (divan bench) before fixing budget numbers.

## 8. Network: how fluid changes are sent and what a big flow costs

### Takeaway
Minecraft sends single changes as `Block Update` and 2+ changes in one section per tick as `Update Section Blocks`. That is one varlong per cell (state id << 12 | local xyz), so roughly 2–4 bytes per changed cell before compression. Hytale uses three tiers: single, list (2–1023), full section (≥1024). Batching per section per tick is the established pattern.

### Cited Findings
- `section_blocks_update` (clientbound play 0x56): a section position `Long` (x and z 22 bits each, y 20 bits) plus a prefixed array of `VarLong`, each `blockStateId << 12 | (localX << 8 | localZ << 4 | localY)`. It is fired "whenever 2 or more blocks are changed within the same chunk section on the same tick". `block_update` is 0x08. `chunk_batch_start` / `chunk_batch_finished` exist; the serverbound Chunk Batch Received reports the client's desired "chunks per tick" and the server waits for it before sending more. The wiki notes some inconsistency in its own description of the entry format. — [minecraft.wiki, Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Hytale: 1 change → `ServerSetFluid`; 2–1023 → `ServerSetFluids`; ≥1024 → a cached full-section packet. Sent only to players tracking the chunk. — [Hytale Fluid docs](https://hytale-docs.pages.dev/modding/content/fluid)
- Luanti batches all nodes changed in one liquid step into `modified_blocks` (MapBlocks), and drains generation-time liquid before sending to avoid "many duplicate block updates". — [servermap.cpp](https://github.com/luanti-org/luanti/blob/master/src/servermap.cpp)

### Inferences
- Bandwidth estimate (inference): a flood front advancing at 4 blocks/s across a 30-wide valley changes roughly 30–60 cells per second per level layer. At about 3 bytes per entry that is well under 1 KB/s per watcher. Draining an ocean section (32³ = 32,768 cells) at once would favour a full-section resend (Hytale's ≥1024 threshold, about 3% of a 32³ section).
- For Mossholm (32³ chunks, 15-bit local index): a per-chunk per-tick message `{chunk, [(local_index u16, fluid_state u8/varint)]}` with a full-chunk fallback above a threshold, and only to clients whose AOI holds the chunk. Delta-encoding sorted indices plus run-length on equal states would compress flood fronts well (inference, not measured).
- Fluid flow is not latency-critical, so sending only every Nth tick (coalescing several flow steps into one message per chunk) is a cheap bandwidth cap.

### Gaps
- No measured bandwidth figures for a large Minecraft flow were found.

## 9. Exploits and griefing: water lag machines, flooding, mitigations

### Takeaway
Fluid griefing on Minecraft servers is mostly about lag: mass placing or removing water triggers 100+ mspt spikes (MC-135289), and "lag machines" combine redstone clocks and flowing water. Vanilla and Paper offer only the global 65,536 cap. Operators rely on profiling (spark) and third-party limiters. There is no documented per-region fluid cap in mainstream forks.

### Cited Findings
- MC-135289: mob-farm flushing produced "peaks > 150 mspt"; a removal test reached 81 mspt (1.13) and a 124 mspt peak (20w27a). — [mojira.dev MC-135289](https://mojira.dev/MC-135289)
- Lag machines are described as "the machine of choice for many Minecraft griefers" to slow or crash multiplayer servers. — [Sportskeeda](https://www.sportskeeda.com/minecraft/how-make-lag-machine-minecraft-server) (low-quality source; build instructions omitted)
- SPIGOT-6321: redstone machines producing many signals, water flow updates and entity generation caused abnormal water behaviour on Spigot but not on vanilla (unresolved in the results). — [SPIGOT-6321](https://hub.spigotmc.org/jira/browse/SPIGOT-6321) (via search summary)
- FTB forum thread: "server crashes after 10 sec because massive amounts of running water". — [FTB forum](https://forum.feed-the-beast.com/threads/server-crashes-after-10-sec-because-massive-amounts-of-running-water.304392/) (title only, not read)
- Paper mitigation surface: `max-fluid-ticks` (default 65,536) and an alternative redstone implementation (`misc.redstone-implementation`: `VANILLA` / `EIGENCRAFT` / `ALTERNATE_CURRENT`). — [PaperMC world configuration](https://docs.papermc.io/paper/reference/world-configuration/)

### Inferences
- In Mossholm, flood griefing should be contained by the design, not by plugins. Per-chunk caps plus round-robin mean one player's flood cannot starve others. Seeded backlog attributed to the editing player allows per-player rate limits on fluid placement and removal (buckets, source-block edits) under the existing intent validation (INV for client intents). A per-region backlog ceiling triggers telemetry or admin alerts rather than silent drops.
- Repeated toggling (a "water clock" via pistons or doors, later) is bounded by the per-position de-duplication plus the per-chunk budget. A machine can at most saturate its own chunk's share.
- Infinite-source creation (2 adjacent sources) is an economy question, not a performance one. Finite-volume designs bring duplication bugs (Terraria), which on an authoritative server become item and resource exploits.

### Gaps
- No primary source documents a big public server's fluid policy (for example Hypixel, 2b2t, or large Paper networks). Not found within the budget.
- Purpur and other forks' anti-lag fluid options were not verified.
