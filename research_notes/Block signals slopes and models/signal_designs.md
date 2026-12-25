# Signals carried between blocks: how voxel and factory games do it

Read on 2026-12-25. "Cited Findings" are sourced; "Inferences" are the researcher's own.

Versions read: Minecraft Wiki live pages (Java/Bedrock 26.x era); MicrosoftDocs/minecraft-creator `main`; Bedrock Wiki (format 1.26.70); Mesecons `master` of 2026-11-26; Digilines `master` of 2026-07-06; vssurvivalmod `master` of 2026-12-14; Create `mc1.21.1/dev` of 2026-12-18; Terasology Signalling `develop` (last push 2023-07-08); Veloren `master`; Factorio prototype docs 2.1.28.

## Q1. Minecraft Java: exact rules of redstone, known mistakes, what is valued or regretted

### Takeaway
One integer 0-15 on dust, minus 1 per dust, with two kinds of "powered block" (strong and weak). The rules players can state are few. The trouble comes from the implementation: wires that recompute one by one, update order that depends on position, and readers that look at places which do not notify them (quasi-connectivity).

### Cited Findings

**Power levels and carriers**
- Dust carries 0-15 and drops by 1 per dust, so 15 blocks at most. There is no loss from dust into a block or component — [Redstone Dust](https://minecraft.wiki/w/Redstone_Dust), [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)
- Mechanisms ignore the strength: a piston or lamp acts the same at 1 or 15 — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)
- Dust links to dust one block higher or lower, unless a conductive block sits above the lower dust ("cuts" it). In Java a non-conductive block passes power up but not down — [Redstone Dust](https://minecraft.wiki/w/Redstone_Dust)
- Dust points at sources and transmitters, not at mechanisms. Isolated dust is a cross (powers 4 sides), toggled by hand to a dot (powers only the block below) in Java — [Redstone Dust](https://minecraft.wiki/w/Redstone_Dust)

**Power through solid blocks**
- *Strongly powered* block (by a source, repeater or comparator): powers adjacent dust, mechanisms, repeaters and comparators. *Weakly powered* block (by dust only): the same except it cannot power dust — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)
- Whether a block can be powered is a block property, "conductivity", not opacity or shape. Exceptions abound: blocks of redstone, observers and pistons are full solid blocks but not conductive; soul sand and mud are not full but are conductive — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)
- Solid blocks do not know they are powered. Nothing is stored: components send updates far enough for others to re-read — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)

**Directional components**
- Repeater: any input gives 15 in front; delay 2, 4, 6 or 8 game ticks; one-way; lengthens shorter pulses to its delay; locked by a powered repeater or comparator at its side — [Redstone Repeater](https://minecraft.wiki/w/Redstone_Repeater)
- Comparator: 2-tick delay. Compare mode outputs rear if no side is greater, else 0. Subtract mode outputs `max(rear - max(left, right), 0)`. Also reads a container's fullness as `floor(1 + 14 x average slot fullness)`, 0 when empty — [Redstone Comparator](https://minecraft.wiki/w/Redstone_Comparator)
- Observer: when the block it faces changes, emits strong power 15 for 2 game ticks from its back. Two facing observers make a clock — [Observer](https://minecraft.wiki/w/Observer)

**Time, loops, limits**
- Dust is instantaneous within a tick; delay comes from components through scheduled ticks. Java runs at most 65,536 scheduled ticks per game tick; Bedrock 100 per chunk per tick. Order is by priority (-3 to 3), then scheduling order; only repeaters and comparators use a non-zero priority — [Tick](https://minecraft.wiki/w/Tick)
- Redstone torch burn-out: more than 8 turn-offs in 60 game ticks disables the torch for a while — [Redstone Torch](https://minecraft.wiki/w/Redstone_Torch)
- Java 1.19 (22w11a) added `max-chained-neighbor-updates` (default 1,000,000): further updates are skipped. The same snapshot fixed a server crash by `StackOverflowError` "while updating neighbours" (MC-231185) — [22w11a](https://minecraft.wiki/w/Java_Edition_22w11a), [server.properties](https://minecraft.wiki/w/Server.properties)
- Updates do not enter unloaded chunks — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)

**Mistake 1: quasi-connectivity**
- Pistons, droppers and dispensers also activate when the space *above* them would be activated, even if it is air. The source can be 3 blocks away while updates reach only 2, so the piston may stay in the wrong state until an unrelated update — [Quasi-connectivity](https://minecraft.wiki/w/Tutorial:Quasi-connectivity)
- Reported as MC-108, closed "Works As Intended" — [MC-108](https://bugs.mojang.com/browse/MC-108)
- The newer crafter block does *not* have it, also declared intended (MC-265943). Quasi-connectivity is Java (and old console) only — [Quasi-connectivity](https://minecraft.wiki/w/Tutorial:Quasi-connectivity)

**Mistake 2: dust recomputes wire by wire**
- Each wire only lowers itself to what its neighbours give. Depowering 15 wires makes 64 strength changes (15 suffice) and 2,688 block updates; a good implementation does about 360, an optimal one 191. Each change emits 42 updates of which 18 are useless — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545) (author of a redstone optimisation mod; numbers are theirs)
- Mojang's ticket "Redstone dust updates cause lag" is still Reopened — [MC-81098](https://bugs.mojang.com/browse/MC-81098)

**Mistake 3: order depends on position**
- Update order around a wire depends on its world position, so the same circuit can work in one place and not in another — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545); ticket still Open — [MC-11193](https://bugs.mojang.com/browse/MC-11193)

**Mojang's own redesign, still an opt-in experiment**
- 24w33a (2024-08-15) "Redstone Experiments": computes the new strength of *all* connected wires first, then sends updates; only to blocks that may receive power; nearest to the source first; ties picked at random, once for the whole line — [Minecraft.net 24w33a](https://www.minecraft.net/en-us/article/minecraft-snapshot-24w33a)
- Mojang gave the reason for randomness: no "hidden state (like location-based hashes!)" making machines differ by coordinates. It also said the experiment was "not aimed at any future release at this time" — [Minecraft.net 24w33a](https://www.minecraft.net/en-us/article/minecraft-snapshot-24w33a)
- 24w34a replaced left/right randomness by left first. Randomness remains when no direction is known (e.g. powered from above) — [Redstone Experiments](https://minecraft.wiki/w/Redstone_Experiments)
- The wiki still lists it among current experiments — [Experiments](https://minecraft.wiki/w/Experiments)
- Algorithm: two first-in-first-out queues, "turn off" then "turn on"; a wire below its old value drops to 0 and is re-raised from remaining sources; then write all; then notify — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)
- What players object to: builds relying on quasi-connectivity and on the old extra updates break; randomness kills reproducible quirks. "Part of what makes people love redstone is its quirks", as long as they are consistent (one expert's view) — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)
- Paper servers ship an alternative wire implementation, Alternate Current, with a configurable update order — [Paper world configuration](https://docs.papermc.io/paper/reference/world-configuration)

**Beyond one number (Java mods)**
- CC: Tweaked exposes three views: binary, analogue 0-15, and "bundled" cables (16 on/off channels by colour, from mods such as Project Red) — [CC: Tweaked redstone](https://tweaked.cc/module/redstone.html)

### Inferences
- The expensive part is not the decaying strength; it is decay evaluated locally with immediate neighbour updates. Whole-network evaluation keeps the same player rules at a cost linear in wires touched.
- Rule to copy: **a reader may only read positions whose changes notify it.** Quasi-connectivity is what happens when read set and notify set differ.
- Once players have machines, evaluation order becomes a public contract. Mojang has been unable to ship its fix since 2024. The order should be specified and tested before the first release.
- Strong versus weak power is needed only because solid blocks carry signals and dust could otherwise leak through them. An engine whose solid blocks do not conduct needs neither notion.
- 0-15 serves two purposes: a range limit (forces repeaters) and a small analogue value (comparators, containers). They can be separated.

### Gaps
- Mojira pages for MC-108/MC-265943 give the status, not a developer's long explanation. No Mojang statement found regretting strong/weak power.
- No dated 2026 statement on the future of Redstone Experiments.

## Q2. Minecraft Bedrock: data components for custom blocks

### Takeaway
The best precedent for "a signal declared in data": three small components (conductor, producer, consumer). The engine owns propagation; the block declares a role. The reaction still needs a script, and a door-like block was still documented as impossible to make correctly.

### Cited Findings

**`minecraft:redstone_conductivity`** (format 1.21.40+)
- `redstone_conductor`: bool, default false. `allows_wire_to_step_down`: bool, default true — [Microsoft Learn source](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/Reference/Content/BlockReference/Examples/BlockComponents/minecraftBlock_redstone_conductivity.md)
- So a custom block is an insulator by default — [Bedrock Wiki](https://wiki.bedrock.dev/blocks/redstone-components)

**`minecraft:redstone_producer`** (format 1.21.120+)
- `power`: integer 0-15. `connected_faces`: list, default all six. `strongly_powered_face`: one face, default none. `transform_relative`: bool, default false (faces follow the block's `minecraft:transformation`) — [Microsoft Learn source](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/Reference/Content/BlockReference/Examples/BlockComponents/minecraftBlock_redstone_producer.md)
- Since 1.26.20 it may be in permutations only if also in the root components — [Bedrock Wiki, format history](https://wiki.bedrock.dev/blocks/block-format-history)
- `strongly_powered_face` was wrongly mandatory at first; fixed — [MCPE-234635](https://bugs.mojang.com/browse/MCPE-234635)

**`minecraft:redstone_consumer`** (format 1.21.130+ behind an experiment, stable from 1.26.0)
- `min_power`: integer up to 15, default 0. `propagates_power`: bool, default false; spelled `propogates_power` before 1.26.0. Not available in permutations — [Microsoft Learn source](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/Reference/Content/BlockReference/Examples/BlockComponents/minecraftBlock_redstone_consumer.md)
- `propagates_power` overrides `redstone_conductor`: a consumer that is a conductor cuts wires but does not conduct unless told to. Reported as a design fault, closed "Works As Intended" — [MCPE-232715](https://bugs.mojang.com/browse/MCPE-232715), [format history](https://wiki.bedrock.dev/blocks/block-format-history)

**Script side**
- `onRedstoneUpdate` fires only with the consumer component and strength >= `min_power` — [BlockCustomComponent](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/ScriptAPI/minecraft/server/BlockCustomComponent.md)
- The event gives `powerLevel` and `previousPowerLevel`, both guaranteed >= `min_power`; `firstUpdate` is pre-release only — [BlockComponentRedstoneUpdateEvent](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/ScriptAPI/minecraft/server/BlockComponentRedstoneUpdateEvent.md)
- A producer's `power` is read-only from script — [BlockRedstoneProducerComponent](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/ScriptAPI/minecraft/server/BlockRedstoneProducerComponent.md); `Block.getRedstonePower()` returns the net power or undefined — [Block](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/ScriptAPI/minecraft/server/Block.md)

**What custom blocks still cannot do**
- The update also fires on placement and on chunk load, so "it is currently impossible to create a block that functions like doors" — [Bedrock Wiki](https://wiki.bedrock.dev/blocks/redstone-components)

**Engine model**
- Bedrock redstone is separate from block updates and runs on its own threads. One redstone tick = 2 game ticks: a *produce* phase (outputs sent), then a *consume* phase (inputs read). Dust is updated every game tick — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)

### Inferences
- With `min_power` > 0 the script is never told that power fell below the threshold (both values are guaranteed >= `min_power`). A lamp must use 0. A better contract reports *crossings* of the threshold in both directions.
- The door problem is a missing "why": change, placement and load arrive as the same event. An event should say it is a change, or not fire on load; `firstUpdate` is Mojang's belated patch.
- Nothing in the three components declares a wire that decays, a delay, a logic function or a second channel. A mod's wire must be script.
- Power is fixed per permutation, so 16 output levels cost 16 block states.
- Two fields in two components for one idea (conducting) produced a bug report. Keep one field per idea.

### Gaps
- Learn says `min_power` is optional (0); an earlier note of this repository (`Modular block components/bedrock_components.md`) records the wiki calling it required. Not re-checked. The order between consumers in one phase was not found documented.

## Q3. Luanti: Mesecons and Digilines

### Takeaway
Mesecons is a boolean network of three declared roles plus "rules" (offset lists). A connection exists only if both ends agree. Digilines adds messages on named channels over a separate wire. Speed is limited by a queue and by overheating.

### Cited Findings

**Roles** (in the node definition)
- `receptor` {state, rules} is a source. `effector` {action_on, action_off, action_change, rules} is a reader. `conductor` {state, onstate/offstate, rules} is a wire whose on and off forms are two node types — [mesecons/init.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/init.lua)
- `rules` are offset lists, or a function of the node (rotation). Defaults cover 12 offsets: the 4 sides, each also one up and one down. Button-like rules reach 2 blocks, through the wall — [presets.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/presets.lua)
- A link needs the output rule of one and the matching input rule of the other — [internal.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/internal.lua)
- State is only on or off; there is no strength or decay — [presets.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/presets.lua), [internal.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/internal.lua)

**Propagation**
- Turn-on: breadth-first over conductors, switching nodes and calling effectors. Turn-off: the same walk, but if any active receptor is met, everything is discarded; effectors are called only at the end — [internal.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/internal.lua)
- Changes go into a voxel buffer, committed or aborted as a whole — [init.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/init.lua)

**Queue, delays, restart**
- An action = position, function name, parameters, time, optional overwrite key, priority. Order is priority, then insertion. A same-key action at the same position replaces the old one — [actionqueue.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/actionqueue.lua)
- The queue is saved at shutdown and resumed 4 s after start (setting) — [actionqueue.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/actionqueue.lua)

**Loops**
- Overheating: each change adds 1 heat to that position; at 20 the device fails; full cooling in 2 s — [services.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/services.lua), [settingtypes.txt](https://github.com/minetest-mods/mesecons/blob/master/settingtypes.txt)
- An overheated gate is removed and dropped as an item — [mesecons_gates](https://github.com/minetest-mods/mesecons/blob/master/mesecons_gates/init.lua)
- Piston clocks still load servers: one admin estimated about 50 small ones for a full core; issue open — [mesecons #499](https://github.com/minetest-mods/mesecons/issues/499)

**Unloaded areas**
- If a node is not in memory, the walk loads its map block; only never-existing areas stop it — [util.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/util.lua), [internal.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/internal.lua)
- Behaviour is inconsistent between devices: some work in active blocks only, others in merely loaded ones; users had to guess (closed issue, maintainers' discussion) — [mesecons #411](https://github.com/minetest-mods/mesecons/issues/411)

**Digilines**
- `receptor_send(pos, rules, channel, msg)`: breadth-first over `wire` nodes; every `effector` receives `(pos, node, channel, msg)` and filters the channel itself. Each position visited once — [internal.lua](https://github.com/minetest-mods/digilines/blob/master/internal.lua), [init.lua](https://github.com/minetest-mods/digilines/blob/master/init.lua)
- Described as the counterpart of buses such as I2C or RS232 — [README](https://github.com/minetest-mods/digilines/blob/master/README.md)
- Mesecons caps a Luacontroller's digiline message at 50,000 bytes by default — [settingtypes.txt](https://github.com/minetest-mods/mesecons/blob/master/settingtypes.txt)

### Inferences
- "Both ends must agree" is the cleanest cross-mod rule found: neither mod names the other, and a block cannot be forced to listen.
- Turning off one of many sources walks the network until another source is met, then throws the work away. A stored count of active sources per network avoids that.
- Loading map to carry a signal breaks a cost model based on player activity; one long wire could load a whole region.
- Digilines holds no state: a device placed after a message never learns it. Messages suit commands, levels suit states.
- Swapping node types for on/off doubles block types, and rewrites (saves, sends, remeshes) each wire at each change.

### Gaps
- A comment in actionqueue.lua says actions on unloaded positions are not run, but the `execute` function read contains no such check. Conflict noted, not tested.

## Q4. Networks as one object: Factorio, Vintage Story, Create, Terasology

### Takeaway
All four keep an explicit network object instead of values passed from cell to cell. A change costs one recomputation of the network; joining and splitting become the hard part.

### Cited Findings

**Factorio (circuit network)**
- A network has one channel per item and fluid, plus virtual signals. Values are signed 32-bit and wrap on overflow; unused channels are 0. All senders on a channel are *summed* — [Circuit network](https://wiki.factorio.com/Circuit_network)
- Same-colour wires joined together form one network. Two colours exist; a reader sums both — [Circuit network](https://wiki.factorio.com/Circuit_network)
- Combinators add exactly 1 tick (1/60 s) — [Decider combinator](https://wiki.factorio.com/Decider_combinator)
- Devices offer *pulse* (1 tick) or *hold* outputs — [Circuit network](https://wiki.factorio.com/Circuit_network)
- Until 0.15 everything was sent and summed each tick, so an idle network cost as much as a busy one. Recomputing only on change gave up to 12x UPS in circuit-only saves; replacing a tree map by a flat sorted map doubled UPS in one — [FFF-155](https://www.factorio.com/blog/post/fff-155)
- 2.0: combinators could be multithreaded because each only reads inputs and writes its own output. A test of 77k combinators on 6k networks ran 14.9x faster — [FFF-421](https://www.factorio.com/blog/post/fff-421)
- Design regret: single-condition deciders, once praised as simple, were "too simple" and made basic setups complicated; 2.0 allows several conditions with AND/OR — [FFF-384](https://www.factorio.com/blog/post/fff-384)
- 2.0 radars carry signals wirelessly: one channel per surface and wire colour, nothing to configure — [FFF-402](https://www.factorio.com/blog/post/fff-402)
- Mods add channels as data: `virtual-signal` prototypes — [Prototype docs 2.1.28](https://lua-api.factorio.com/latest/prototypes/VirtualSignalPrototype.html)

**Vintage Story (mechanical power)**
- Not a logic signal: a network has one speed, torque and resistance. Each node returns torque and resistance for a speed, and has a gear ratio — [IMechanicalPowerNode.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/Network/IMechanicalPowerNode.cs)
- Every 5th server tick each network loops over all nodes, sums torque and resistance, moves the speed gradually; broadcast at least every 40 ticks — [MechanicalNetwork.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/Network/MechanicalNetwork.cs)
- Connection is asked of each block, per face (`HasMechPowerConnectorAt`), and spreads along declared exits — [IMechanicalPowerBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/Network/IMechanicalPowerBlock.cs)
- Unloaded: the network records its chunks; it stops ticking unless all are loaded, and is rebuilt when they are — [MechanicalPowerMod.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/MechanicalPowerMod.cs)
- Removing a node rebuilds the network by rediscovery. A loop with contradictory ratios is flagged and gets a resistance of 1,000,000 (it jams) — [MechanicalPowerMod.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/MechanicalPowerMod.cs), [BEBehaviorMPBase.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/BlockEntityBehavior/BEBehaviorMPBase.cs)
- A consumer reads `resistance` (default 0.1) and `passThrough` from JSON properties — [BEBehaviorMPConsumer.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/BlockEntityBehavior/BEBehaviorMPConsumer.cs)

**Create (Minecraft mod)**
- Rotation: each block has a speed and one source; faster overpowers slower. Opposite directions, speed above 256 rpm, a self-accelerating loop, or a speed changing too often (flicker score > 128) **break the block** — [RotationPropagator.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/content/kinetics/RotationPropagator.java), [CKinetics.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/infrastructure/config/CKinetics.java)
- Load: capacity and stress are summed, each scaled by speed; the network is overstressed when capacity < stress. Contributions of unloaded members are remembered as totals — [KineticNetwork.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/content/kinetics/KineticNetwork.java), [KineticBlockEntity.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/content/kinetics/base/KineticBlockEntity.java)
- Sources are re-checked every 60 ticks by polling — [CKinetics.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/infrastructure/config/CKinetics.java)
- Other mods register a block's stress impact and capacity in a public registry — [BlockStressValues.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/api/stress/BlockStressValues.java)
- Redstone links (wireless): the channel key is a *pair of items*. A receiver gets the *maximum* strength (0-15) of transmitters on that key within 256 blocks (default) — [RedstoneLinkNetworkHandler.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/content/redstone/link/RedstoneLinkNetworkHandler.java), [CLogistics.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/infrastructure/config/CLogistics.java)

**Terasology (Signalling module)**
- Three data components in prefabs: `SignalProducer` {connectionSides bitmask, signalStrength}, `SignalConductor` {connectionGroups of inputSides/outputSides}, `SignalConsumer` {connectionSides, mode} with modes `AT_LEAST_ONE`, `ALL_CONNECTED`, `EXACTLY_ONE`, `SPECIAL` — [components](https://github.com/Terasology/Signalling/tree/develop/src/main/java/org/terasology/signalling/components), [prefabs](https://github.com/Terasology/Signalling/tree/develop/assets/prefabs)
- Several connection groups let one block hold separate, crossing wires — [SignalConductorComponent.java](https://github.com/Terasology/Signalling/blob/develop/src/main/java/org/terasology/signalling/components/SignalConductorComponent.java) (the separation is read from the structure)
- Strength 1-10, or infinite (-1). A consumer side gets `max(strength - distance + 1)` over producers, computed from graph distance; an infinite producer powers the whole network — [README](https://github.com/Terasology/Signalling/blob/develop/README.md), [SignalSystem.java](https://github.com/Terasology/Signalling/blob/develop/src/main/java/org/terasology/signalling/componentSystem/SignalSystem.java)
- Only changed networks and consumers are recomputed; results go to a separate status component. By default a block cannot power itself — [SignalSystem.java](https://github.com/Terasology/Signalling/blob/develop/src/main/java/org/terasology/signalling/componentSystem/SignalSystem.java)
- Gates may change at most every 500 ms — [SignalSwitchBehaviourSystem.java](https://github.com/Terasology/Signalling/blob/develop/src/main/java/org/terasology/signalling/componentSystem/SignalSwitchBehaviourSystem.java)

### Inferences
- Terasology is the closest match to "declared in data, engine propagates": roles, sides, groups and a combine rule, no script for simple blocks.
- `max` and `sum` are both independent of order, so evaluation order cannot leak into the result. "Last write wins" would.
- Max forbids nothing and never overflows; sum enables counting but needs wrap or saturation rules.
- Three policies for partly loaded networks: stop (Vintage Story), remember totals (Create), load the map (Mesecons). Only the first two fit a cost that follows players. Stopping is the simplest correct one, but lets one far chunk freeze a machine.
- Breaking the player's block on a conflict (Create) is punishing but visible; jamming (Vintage Story) keeps the build.

### Gaps
- Factorio's algorithm for splitting a network when a wire is cut was not found in a primary source.
- Vintage Story's creative or logic-like blocks were not examined. No redstone-like boolean system was seen in the mechanical power code.

## Q5. Hytale and Veloren

### Takeaway
Neither offers a player-facing block signal to copy. Hytale has none officially documented that this pass could find; Veloren has a small server-side wiring system with named float inputs and unfinished parts.

### Cited Findings
- Hytale's game director called for "automation & tinkering devs/designers" for gears, shafts, belts, power transmission and logic, optional at small scale — [FinalBoss, updated 2026-03-16](https://finalboss.io/hold-the-redstone-phone-hytale-is-hiring-automation) (secondary; the original X post was not read)
- Community mods fill the gap. GlymeraBlueStone (for 0.8): strength 0-15, wire to 15 blocks, event-driven on a 100 ms tick, machines sleep when no player is within about 6 chunks — [CurseForge](https://www.curseforge.com/hytale/mods/glymerabluestone) (author's claims)
- Veloren: a `WiringElement` has inputs (name to f32), outputs (name to formula) and actions (formula, threshold, effects). Formulas: constant, input, min/max/sub/sum/mul, on-collide, on-death — [wiring.rs](https://gitlab.com/veloren/veloren/-/blob/master/server/src/wiring.rs)
- Sine wave and on-interact are marked unimplemented — [wiring.rs](https://gitlab.com/veloren/veloren/-/blob/master/server/src/wiring.rs)
- Each tick, all outputs are computed from current inputs, then copied over the wires as next tick's inputs — [sys/wiring.rs](https://gitlab.com/veloren/veloren/-/blob/master/server/src/sys/wiring.rs)

### Inferences
- Veloren's two-phase tick makes any loop safe and order-free: a loop is a clock, never a recursion. Its cost is a full pass every tick, even when idle (the mistake Factorio fixed in 0.15).

### Gaps
- No official Hytale documentation of a signal, for or against, was found. Do not write "Hytale has no signal" as a fact.

## Q6. Across designs: value carried, mods together, pulses, delays, loops

### Takeaway
Two families: a *level* that readers may query at any time (all but Digilines) and a *message* (Digilines). Mods cooperate when the engine owns the vocabulary, and stop cooperating when each mod ships its own wire.

### Cited Findings

| Design | Value | Combine | Decay | Reaches | Delay | Loop guard |
|---|---|---|---|---|---|---|
| Java redstone | 0-15 | max ([source](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)) | 1 per dust | through solid blocks | components, 2 to 8 ticks | torch burn-out, update cap |
| Bedrock | 0-15 | not documented | 1 per dust | declared conductors | two-phase tick | two-phase tick |
| Mesecons | on/off | any | none | offset rules | action queue | overheating |
| Digilines | channel + message | none | none | offset rules | none | visited set |
| Factorio | many 32-bit channels | sum | none | whole network | 1 tick per combinator | 1-tick delay |
| Create links | 0-15 per item pair | max | none, 256-block range | wireless | not checked | not checked |
| Terasology | 1-10 or infinite | max | 1 per step | faces, groups | delay gates | 500 ms per gate |
| Veloren | named f32 | one wire per input | none | explicit wires | 1 tick | 1-tick delay |

Sources: the pages cited in Q1 to Q5 for each row. Two-phase and 1-tick entries under "Loop guard" are the researcher's reading of the tick models described there.

- Java's convention that several mods share is the 0-15 redstone level; richer cables need a separate convention that each mod must support (bundled cables) — [CC: Tweaked redstone](https://tweaked.cc/module/redstone.html)
- Edge or level: most Java mechanisms react to rising and falling edges and keep a "powered" memory. A door opened by hand stays open when powered, and closes when power stops — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics)

### Inferences

**How two mods meet**
- What works: roles defined by the engine (producer, conductor, consumer), one shared default channel, both ends agreeing on a face.
- What fails: per-mod wires, integer channel ids, special cases by block name (quasi-connectivity's three blocks).
- Open channel names (`ns:name`, as Factorio's prototypes) let a mod isolate its wires; an adapter block joins two channels.

**A data model these sources support**
- Producer: channel (default shared), level per block state, faces.
- Conductor: channel, groups of faces (so wires can cross), loss per step (0 or 1).
- Consumer: channel, faces, combine rule (any, all, exactly one), threshold, and the property to set *in data*. That last part is what Bedrock lacks.
- Gate or delay: a consumer plus a producer with a delay of at least one tick.
- Faces follow the block's rotation (Bedrock's `transform_relative`), ideally by default.

**Rules worth fixing from the start**
1. Compute the whole network's new values first, then write, then notify (Mojang's experiment, Mesecons' commit).
2. Combine with max: order-free. Fix the notification order (distance, then a fixed face order); no randomness, no position hash.
3. Within a tick the signal only crosses conductors. Any block that computes something outputs on a later tick. This rules out recursion and makes loops into clocks.
4. Bound the work: a cap on network size and a budgeted queue. When exceeded, *defer* rather than skip: skipped updates (Java's cap) leave wrong states.
5. Rate-limit each device (Mesecons' heat, Terasology's 500 ms) with a visible effect.
6. React to a change of the "powered" memory, not to the level at load. This solves Bedrock's door problem and the hand-opened door.
7. Read only from places that notify.
8. Never load map to carry a signal; keep the last value at the border and recompute when the neighbour loads.

**Strength or boolean**
- Boolean is the cheapest: no re-evaluation of distance, and per-network count of active sources is enough. It gives no range limit or analogue reading.
- 0-15 costs a distance computation and up to 16 states if shown on the wire. Declaring the level as an integer from the start, with loss 0 by default, leaves both open: a boolean is a level of 0 or 15.
- Typed channels (Factorio) add the most power and the most interface; no voxel game studied offers them to players in its base game.

### Gaps
- No measured comparison of stored networks against a walk at each change in a voxel engine was found. Splitting a network needs a walk in either case.
- Bedrock's rule for combining several inputs is presumed to be the maximum; not found stated.
