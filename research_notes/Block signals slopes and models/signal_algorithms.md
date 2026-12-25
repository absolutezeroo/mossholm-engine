# Block signal networks: algorithms, cost, and safety on a large server

State as of 2026-12-25. Versions looked at: Minecraft Java 26.4.1 (2026-12-17), Paper main (26.4.1), Alternate Current 1.9.0 (mc26.4 build, 2026-12-08), Lithium mc26.4-0.27.1 (2026-12-17), Mesecons, Vintage Story `vssurvivalmod` (commit 7870ec0f, 2026-12-14) and Starlight sources at HEAD.

How claims are marked: "Cited Findings" were read in the linked source. "Inferences" are this researcher's reasoning. **[measured]** is a count from a small Python model written for these notes (wire grids, strength 15, minus 1 per wire; four neighbours unless slopes are mentioned). It counts operations, not time, and is not a benchmark of any product.

## 1. Minecraft's default wire and the experimental evaluator

### Takeaway
The default wire is slow because each wire recomputes alone, so turning a line off steps down through false intermediate values: 64 strength changes and 2,688 block updates for 15 wires, where 15 changes suffice. Mojang's experimental evaluator computes the whole network first and writes once, but on 26.4.1 it is still an opt-in experiment.

### Cited Findings
**Default evaluator**
- Each wire reads its surroundings, sets itself, and notifies its neighbours. Turning off a line of 15 takes 64 strength changes. At 42 block updates each, that is 2,688 updates; "a good implementation" would need 360 and an optimal one 191 — [SpaceWalkerRS, analysis of 24w33a](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)
- Of the 42 updates per change, 6 go to the wire itself and 12 are duplicates; only 24 distinct blocks lie within distance 2. Up to 22 shape updates are also sent, of which 6 are needed — [Alternate Current README](https://github.com/SpaceWalkerRS/alternate-current/blob/main/README.md)
- In a grid, one wire can change more than half a dozen times before settling. Up to 1.13 it was worse: a wire went down by only 1 at a time — [Alternate Current README](https://github.com/SpaceWalkerRS/alternate-current/blob/main/README.md)
- The original bug report counted about 2,500 updates in one tick for a line of 15 — [MC-81098](https://mojira.dev/MC-81098)
- The order of updates depends on the wire's position in the world, so the same circuit can behave differently elsewhere (MC-11193) — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545); theosib attributes it to `HashSet`/`HashMap` ordering — [MC-81098 comments](https://mojira.dev/MC-81098)

**Experimental evaluator (`redstone_experiments`, `ExperimentalRedstoneWireEvaluator`)**
- Algorithm: two FIFO queues, `wiresToTurnOff` then `wiresToTurnOn`, and an insertion-ordered map of new strengths. A wire that receives less than it holds is set to 0 and, if a non-wire block powers it, queued to turn on. Only when both queues are empty are the strengths written to the world, then the block updates sent — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)
- Wires no longer react to updates from other wires. Updates go out in rings from the starting wire. Ordering is relative (front, left, right) — [Minecraft Wiki, Redstone Experiments](https://minecraft.wiki/w/Redstone_Experiments)
- Ambiguous orientation is resolved at random, once per line. Mojang's reason: no hidden state such as location hashes — [Mojang, 24w33a](https://www.minecraft.net/en-us/article/minecraft-snapshot-24w33a). 24w34a made left win over right — [Minecraft Wiki](https://minecraft.wiki/w/Redstone_Experiments)
- It notifies only blocks that can receive power. This breaks builds relying on quasi-connectivity, which the analysis calls the main source of breakage — [SpaceWalkerRS analysis](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)
- **Status**: at launch Mojang said the features were "not aimed at any future release at this time" — [Mojang, 24w33a](https://www.minecraft.net/en-us/article/minecraft-snapshot-24w33a). The 26.4.1 data still ships it as a separate built-in pack enabling the flag `minecraft:redstone_experiments`, so it is not the default — [misode/mcmeta, 26.4.1 pack.mcmeta](https://github.com/misode/mcmeta/blob/data/data/minecraft/datapacks/redstone_experiments/pack.mcmeta)

### Inferences
- **[measured]** The model reproduces the published figure, which supports the other counts below:

| Case | Wires whose strength differs | Changes, wire by wire | Visits, removal then bucket re-add (section 3) |
|---|---|---|---|
| Line of 15, on | 15 | 15 | 15 |
| Line of 15, off | 15 | **64** | 15 |
| Line of 15, off, second source at the far end | 7 | 28 | 17 |
| Ring of 28, off | 28 | 119 | 28 |
| Plane 31x31, on | 421 | 432 | 421 |
| Plane 31x31, off | 421 | 1,240 | 421 |
| Plane 100x100, off | 421 | 1,240 | 421 |

- The default is only bad when turning off; turning on is nearly optimal in the model. A test that only turns wires on will not show the problem.
- Randomness is not acceptable in a deterministic simulation. A fixed order (section 2) solves the same problem.
- Do not implement from the gist's numbered steps: as worded, steps 6 and 8 are ambiguous about which wire is re-queued. Use section 3.

### Gaps
- No Mojang statement from 2026 on whether the experiment will become default or be dropped. A forum user's claim that it was "scrapped" is unconfirmed and does not match the 26.4.1 data.
- No official timing of the experimental evaluator was found.

## 2. Alternate Current, Eigencraft, Paper, Lithium

### Takeaway
Alternate Current is the best documented model: search only the wires that must change, find power entering from outside, then spread it from the highest strength down, writing each wire once. Its limits for us: no size cap, and neighbours react during propagation.

### Cited Findings
**Alternate Current** (from [`WireHandler.java`](https://github.com/SpaceWalkerRS/alternate-current/blob/main/src/main/java/alternate/current/wire/WireHandler.java) unless noted)
1. *Roots.* Check the updated wire and, if it is wrong, the wires around the block that notified it, so one lever feeding four wires is handled once.
2. *Search.* Breadth-first from the roots. A neighbour joins only if its own strength would change, so the search stops at the edge of the affected region and does not walk the whole component.
3. *Power from outside.* Non-wire power is computed at most once per wire, and only when power from wires has dropped.
4. *Depower.* Each found wire is recomputed ignoring the other found wires. Roots and wires still powered go into the queue.
5. *Power.* A priority queue ordered from highest strength to lowest, FIFO at equal strength ([`PriorityQueue.java`](https://github.com/SpaceWalkerRS/alternate-current/blob/main/src/main/java/alternate/current/wire/PriorityQueue.java)). Each wire is written once, offers strength minus 1 to its neighbours, then queues updates of non-wire neighbours in the same queue.
- *Flow direction.* A 4-bit mask of incoming directions indexes a 16-entry table giving the outgoing direction. Ambiguous cases fall back to the wire's connections, then to the direction it was discovered from. No randomness.
- *Re-entrance.* If a block update changes the network during propagation, all cached nodes are invalidated and the new changes join the running queue.
- *Published gains.* Redstone dust's MSPT contribution "up to 20 times lower"; skipping updates to the network's own wires saves up to 20% of updates — [README](https://github.com/SpaceWalkerRS/alternate-current/blob/main/README.md)
- *Maintained*: builds for 26.4/26.4.1 published in December 2026 — [Modrinth](https://modrinth.com/mod/alternate-current/versions)

**Eigencraft (`RedstoneWireTurbo`, theosib)**
- Breadth-first in layers: layer N holds the neighbours of layer N-1. Updates to the same block are merged if its layer has not run yet. Order is left to right relative to the flow; random only when direction is ambiguous. Unlike Alternate Current, states are written as soon as computed — [RedstoneWireTurbo.java](https://github.com/gnembon/fabric-carpet/blob/master/src/main/java/carpet/helpers/RedstoneWireTurbo.java)
- Author's figures: up to 95% fewer block updates when turning off, speedup "better than 10x" — [same file](https://github.com/gnembon/fabric-carpet/blob/master/src/main/java/carpet/helpers/RedstoneWireTurbo.java)

**Paper**
- `redstone-implementation`: `VANILLA` (default), `EIGENCRAFT` or `ALTERNATE_CURRENT`; `alternate-current-update-order` offers four fixed orders — [Paper docs source](https://github.com/PaperMC/docs/blob/main/src/config/paper/paper-world-defaults.yml)
- Paper's patch says Alternate Current "even exceeds Eigencraft" in speed, without figures — [Paper patch 0013](https://github.com/PaperMC/Paper/blob/main/paper-server/patches/features/0013-Add-Alternate-Current-redstone-implementation.patch)

**Lithium**
- It keeps the vanilla algorithm and order on purpose, because removing redundant updates or recursion is detectable in game. It only merges the reads of neighbouring blocks: up to 20% less MSPT on top of its other optimisations — [RedstoneWirePowerCalculations.java](https://github.com/CaffeineMC/lithium/blob/develop/common/src/main/java/net/caffeinemc/mods/lithium/common/block/redstone/RedstoneWirePowerCalculations.java)

### Inferences
- Lithium marks the ceiling without changing the algorithm (about 1.2x); Eigencraft and Alternate Current claim 10x to 20x. The gain is in the algorithm, not in faster block reads.
- All three wire projects carry the weight of compatibility (24 neighbours, quasi-connectivity, zero-tick tricks). A new engine need not: notify only the blocks a wire points at, once, after all strengths are final.
- "Compute everything, write once, then notify" fits a server that applies one validated set of changes per tick. Alternate Current's interleaving exists for old contraptions and forces its invalidation machinery.

### Gaps
- All gains are the authors' own. No independent comparison of the three implementations on recent versions was found.
- Sources disagree on updates per change (36 in Eigencraft's comments, 42 in Alternate Current's); they appear to count different call sites and versions.

## 3. Turning off with several sources: which algorithm to use

### Takeaway
Use removal then re-add, driven by a bucket queue indexed by strength. It is exact with several sources and with loops, costs time proportional to the region that changes and never to the network, and needs no stored network. General dynamic-connectivity structures are not worth it while the signal weakens with distance.

### Cited Findings
**From light engines**
- Removal pass: set the cell to 0 and visit neighbours. A dimmer non-zero neighbour is removed and queued; one as bright or brighter has another source, so it goes to the re-add queue. The re-add pass starts when the removal queue is empty — [Ben Arnold, Seed of Andromeda (archive)](https://web.archive.org/web/20210622035752/https://www.seedofandromeda.com/blogs/29-fast-flood-fill-lighting-in-a-blocky-voxel-game-pt-1); this is the model 0fps builds on — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- Starlight adds a safeguard: a re-add entry must check that the cell still holds the level it was queued with, since a later removal may have cleared it — [Starlight technical details](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Pushing a level to neighbours beats each cell re-reading all its neighbours. For one light source (4,089 cells) in the simplified comparison: 24,535 level reads against 171,739. Measured removal in game: 20,447 against 152,079 reads, and 4,089 against 181,452 block reads — [Starlight technical details](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)

**From graph theory**
- The problem is single-source shortest paths under mixed insertions and deletions. Ramalingam and Reps solve it in O(‖δ‖ log ‖δ‖), where ‖δ‖ counts the vertices whose value changes plus their edges. A correct vertex is never touched; a wrong one is changed once, or twice (to infinity, then to its final value) — [Ramalingam & Reps 1996](https://research.cs.wisc.edu/wpis/papers/jalg96.pdf)
- Plain connectivity (on/off, no distance) with fast deletions needs a dedicated structure: O(log² n) amortised per operation — [Holm, de Lichtenberg, Thorup 2001](https://www.cs.princeton.edu/courses/archive/fall09/cos521/Handouts/polylogarithmic.pdf)
- Even-Shiloach trees support deletions only, in O(mn) total — [arXiv 1905.11512](https://arxiv.org/pdf/1905.11512)

**On/off without strength: Mesecons**
- `turnoff` floods the conductors, turning them off in a transaction. If it meets a receptor that is on, it returns false and every change is discarded — [mesecons/internal.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/internal.lua)

### Inferences
**Recommended evaluator** (bucket version of the above; `L` = maximum strength):

```
evaluate(roots):                      # all wires touched this tick, sorted by position
  for each root: s = power from non-wires
     held > s  -> old[root]=held, set 0, remove[held].push(root)
     held < s  -> set s, add[s].push(root)
  for each root, each neighbour q: value(q) - 1 > value(root) -> add[value(q)].push(q)
  for l = L..1, each w in remove[l]:
     s = power from non-wires; if s > value(w): set s, add[s].push(w)
     each neighbour q:  value(q) == l-1 and not already removed -> old[q]=l-1, set 0, remove[l-1].push(q)
                        value(q) >= l                           -> add[value(q)].push(q)
  for l = L..1, each w in add[l] still holding l:      # stale entries skipped
     each neighbour q with value(q) < l-1 -> set l-1, add[l-1].push(q)
  changes = cells where final != old;  apply as one set, then notify non-wire neighbours once
```

- **Correctness [measured].** Compared with a full recomputation on 4,000 random 12x12 graphs (70% wires, 1 to 5 sources, one removed or changed): no mismatch. A second run of 6,000 larger cases (up to 20x20, 2 to 12 sources, strongest removed): no mismatch. A third run of 6,000 cases with several sources changed at once, half of them on layouts with slope steps: no mismatch.
- **A trap found by testing**: the line in the pseudocode that queues a root's stronger neighbours is needed. Without it, 62 of the 6,000 chunk-border cases (section 5) ended wrong, because a border wire that must rise thanks to a neighbour was never queued.
- **Why loops are safe.** Each wire loses at least 1, so any powered wire has a stronger neighbour or a source, and following that chain must end at a source. A loop cannot power itself. Two consequences:
  - *Local consistency implies global correctness*: if every wire equals max(its sources, neighbours minus 1), the whole state is right, and it is the only solution. This is what makes chunk borders cheap (section 5).
  - *The result does not depend on processing order*, so determinism only requires fixing the order of notifications, for example by distance from the root, then by position.
- **On/off networks lose both properties.** A ring can keep itself lit, so turning off requires walking the whole component. Mesecons does exactly that. Keep a strength internally even if players only ever see on/off.
- **Worst case.** One source of strength 15 reaches at most 421 wires on a flat plane, whatever the network's size: the 100x100 plane costs the same as the 31x31 one **[measured]**. With strength `L` the flat bound is 2L(L-1)+1, so L = 255 allows about 129,000. If a wire can also climb or descend one block per step (redstone-style slopes), the theoretical ceiling is 11,817 cells **[measured]**, on an impossible layout where every cell is a wire. Real layouts need supporting blocks and stay well below; how far below was not computed. The maximum strength is therefore the main cost control.
- **Queue choice.** Bucket against plain FIFO **[measured]**: only 7% fewer visits on average with many sources, but a better worst case (3.5 against 4.2 visits per touched wire). In the 4,000-case run the bucket version's worst was 6.0, on very small regions. It also gives a natural deterministic order. Buckets replace the heap of Ramalingam-Reps, removing the log factor.
- **Slope steps** only change the neighbour function (tested). **One-way links** (diodes) were not tested: the removal test must follow outgoing links and the re-add incoming ones, so a one-way link needs both directions enumerable.

### Gaps
- Not measured in Rust, in 3D, or on real chunk storage. Block reads across chunk borders will likely dominate and need a benchmark.
- 0fps's page covers bit-parallel light propagation, not removal; its links to the original flood-fill articles are dead (archive used).

## 4. Bounds, lag machines and protections

### Takeaway
Nobody surveyed caps the size of a wire network; protections act on the length of update chains or on frequency. The threat is a clock, not a big network: bound each evaluation, share a budget per tick, and limit how often one source may switch.

### Cited Findings
- `max-chained-neighbor-updates`, default 1,000,000: past it, further consecutive updates are **skipped**; a negative value removes the limit — [Paper docs source](https://github.com/PaperMC/docs/blob/main/src/config/paper/server-properties.yml); added in 1.19 — [Minecraft Wiki](https://minecraft.wiki/w/Server.properties)
- Paper's `max-block-ticks` caps scheduled block ticks at 65,536 per tick, described as a safety measure against hangs — [Paper docs source](https://github.com/PaperMC/docs/blob/main/src/config/paper/paper-world-defaults.yml)
- Paper catches `StackOverflowError` in neighbour updates and records the position — [NeighborUpdater patch](https://github.com/PaperMC/Paper/blob/main/paper-server/patches/sources/net/minecraft/world/level/redstone/NeighborUpdater.java.patch)
- Alternate Current has no size limit in its search or its queues; node storage doubles as needed — [WireHandler.java](https://github.com/SpaceWalkerRS/alternate-current/blob/main/src/main/java/alternate/current/wire/WireHandler.java)
- Plugins fill the gap (vendor descriptions, not tested):
  - AntiRedstoneClock-Remastered detects clocks, warns staff, can disable or remove them; it says it is not a general performance booster — [Modrinth](https://modrinth.com/plugin/antiredstoneclock-remastered)
  - FrozenRedstone freezes components firing above a threshold (default 20 per second), caps updates per chunk per second and per tick, and exempts buttons, levers and plates — [Modrinth](https://modrinth.com/plugin/frozenredstone)
- Mesecons overheat: each use adds 1 heat at a position; at 20 the component overheats; heat falls by 20 per 2 s — [services.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/services.lua), [settingtypes.txt](https://github.com/minetest-mods/mesecons/blob/master/settingtypes.txt)

**Factorio**
- Before 0.15, every connected entity sent, summed and read signals every tick, so an idle network cost as much as a busy one. Recomputing only when a signal changes gave 12x UPS in some circuit-only saves. Replacing `std::map` with a flat map doubled it again. Triggering case: 40,000 lamps and 6,000 combinators — [FFF-155](https://www.factorio.com/blog/post/fff-155)
- 2.0 reads in parallel, since readers do not affect each other within a tick. A synthetic save with 77,000 combinators on 6,000 networks went from 131 s to 8.2 s (stated as 14.9x) — [FFF-421](https://www.factorio.com/blog/post/fff-421)
- Combinators read inputs first, then write outputs, in each tick — [Factorio Wiki](https://wiki.factorio.com/Tutorial:Combinator_tutorial)

### Inferences
- **Skipping work past a limit corrupts the state**, since some wires keep a false strength. Prefer, in order:
  1. *Defer*: leave the root in a deduplicated queue and evaluate next tick. Several changes to one source then cost one evaluation. An evaluation is never split: all of it, or none.
  2. *Refuse*: if one evaluation exceeds its cap, apply nothing, count it, tell the operator, and mark the source as stalled until something near it changes.
- **Suggested starting values, to be measured**: maximum strength 15; cap of 4,096 cells per evaluation, the order of the existing `collapse_max_cells`. On flat ground one source cannot reach it (421 at most); a dense build on slopes, or many sources switched in one tick, might. Add a cell budget per tick, shared fairly between chunks so one machine cannot starve the others.
- **Clocks.** At 30 ticks per second, one source switching each tick over a full plane touches about 12,600 wires per second. A hundred such clocks make 1.26 million. Bound frequency with one mandatory tick of delay in anything that turns a signal output back into an input (no zero-delay loops), plus a Mesecons-style heat counter per source. Slowing the source is kinder than breaking it, and a player's own press should be exempt.
- **Fit with ADR 0058**: `max_response_chain` (256) counts rules. A whole line evaluated as one event uses one step of the chain, in line with that ADR's own recommendation.
- Factorio's lesson: an unchanged network costs zero. Its caching of summed values suits networks where every wire holds the same value; it does not carry over to a strength that falls per block.

### Gaps
- No measured account of a wire-based lag machine against Paper with Alternate Current was found; the Minecraft Wiki has no "Lag machine" page.
- No official Mojang guidance on lowering `max-chained-neighbor-updates` was found.

## 5. Networks that cross chunks not loaded

### Takeaway
Four policies exist: stop at the edge, load the chunk, freeze the whole network, or never unload. For cost that follows players, stop at the edge, remember the last strength seen across it, and re-check only the border wires when the chunk returns.

### Cited Findings
- **Minecraft: sources conflict.** One wiki page says block updates do not propagate into unloaded chunks — [Redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics). Another says updates can go block by block past the border chunks, creating a ticket that lets them continue — [Chunk](https://minecraft.wiki/w/Chunk). In Paper's Alternate Current, writing a wire fetches its chunk with the load flag set to true — [Paper patch 0013](https://github.com/PaperMC/Paper/blob/main/paper-server/patches/features/0013-Add-Alternate-Current-redstone-implementation.patch)
- **Mesecons loads.** `get_node_force` pulls an unloaded map block into memory, so a signal follows its wire through unloaded land — [util.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/util.lua). Pistons refuse to push into unloaded blocks — [mesecons_mvps](https://github.com/minetest-mods/mesecons/blob/master/mesecons_mvps/init.lua). Pending actions are saved at shutdown and wait 4 s after start — [actionqueue.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/actionqueue.lua)
- **Vintage Story freezes** (mechanical power). A network records the chunks it occupies and ticks only when all are loaded. One unloading suspends it; the last one returning rebuilds it by discovery. Removing a part deletes the network and rediscovers it from the remaining parts. The code notes that networks "restart" on reload — [MechanicalPowerMod.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/MechanicalPowerMod.cs), [MechanicalNetwork.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/Network/MechanicalNetwork.cs)
- Vintage Story also walks every network on every server tick — [MechanicalPowerMod.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/MechanicalPowerMod.cs)

### Inferences
- **Loading** lets one lever pull in a chain of chunks: cost follows wire length, not players. Against ADR 0029.
- **Freezing** lets a remote chunk stop a machine in front of the player, and requires storing the network. It suits machines sharing one speed, not strength.
- **Stopping at the edge** means the near side works with the far wires' last known strengths, which must be kept with the near chunk's data. Whether a far wire is still really powered cannot be known until its chunk returns. So **the near side can be temporarily wrong in both directions** when a source is removed meanwhile **[measured]**: in 6,000 random cases, too low in 411 (a far source really did support it) and too high in 749 (the far wire was itself fed by the removed source). Nothing oscillates or grows; the state just waits.
- **When a chunk loads**, check the wires on both sides of each shared face and use those that are inconsistent as roots. Interiors are consistent, so by section 3 nothing else needs checking. **[measured]** This restored the exact full-recomputation state in all 6,000 cases, half of them with slope steps. Cost: border wires, plus what really changes, within the per-tick budget.
- Consequence to accept and document: a machine whose wire crosses an unloaded chunk may hold a stale signal until that chunk returns. If a pack cannot accept this, the alternative is a capped right to keep a chunk loaded, already mentioned in ADR 0058.
- **What to store:**

| Choice | For | Against |
|---|---|---|
| Strength in the block state (Minecraft) | Survives reload; locally checkable; simple | 16 states per wire shape; every strength change is a block change to journal and send |
| Strength derived at load | Nothing to save | Needs the source, which may be in another chunk; a flood on every load |
| **On/off in the state, strength in server-side chunk data** | Few states and messages; border check still works | Two representations to keep in step; the chunk format must carry the strength |
| Stored network objects (Vintage Story, Factorio) | Instant reads of a shared value | Merging, splitting and persistence to maintain; little gain when strength varies per wire |

- Recommendation: the third row, and no stored network. The evaluator finds the affected region from the roots each time, at the cost of what changes.

### Gaps
- Which Minecraft statement holds on 26.4.1 was not settled; it needs a test in game.
- Factorio: no primary source found on circuit networks in inactive chunks, or on how network identity is kept when a wire is cut.

## 6. Network traffic

### Takeaway
A pulse on a line is small if sent as one batch per chunk per tick, and clocks are what multiply it. Sending on/off instead of strength removes most messages when several sources overlap, but nothing for a single source switching fully on or off.

### Cited Findings
- Minecraft sends "Update Section Blocks" when 2 or more blocks change in a 16x16x16 section in one tick: one 8-byte section position, then one VarLong per block (state id shifted by 12 bits, plus the position) — [Minecraft Wiki, protocol](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Vintage Story sends no per-block changes for a turning network: one packet per network (speed, angle, torque), every 40 ticks or sooner while coasting, and the client animates — [MechanicalNetwork.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/Network/MechanicalNetwork.cs)

### Inferences
- **Size estimate, Minecraft format**: about 4 bytes per block (state ids under 2^15), so about 70 bytes per section for a line of 15 switching. On then off: about 140 bytes per watching client. A clock at 10 changes per second: about 0.7 KB/s per client. A full plane (421 wires) every tick at 30 Hz: about 50 KB/s per client, which 100 watchers turn into 5 MB/s.
- **On/off against strength [measured]**, wires whose visible state changes:

| Case | Strength changes | On/off changes |
|---|---|---|
| Line of 15 off, no other source | 15 | 15 |
| Line of 15 off, second source at the far end | 7 | **0** |
| Plane, one of two nearby sources off | 225 | **56** |
| Plane, single source off | 421 | 421 |

- **Ways to reduce traffic, best first:**
  1. Compute the final state, then send only cells whose visible state differs between start and end of the tick. A pulse within one tick sends nothing.
  2. One batch per chunk per tick, inside the same message as other block changes (this project's `BlocksChanged`, ADR 0045).
  3. Show on/off, or a few brightness levels, rather than 16.
  4. Limit how often a source may switch (section 4): the only measure that bounds a clock.
  5. Later, if measured to matter: send the source's change and let the client run the same evaluator. It must know the strengths and handle chunks it does not hold, so not a first step.
- The mesh may cost clients more than bytes: each change can trigger a remesh of a chunk, or two at a border. Drawing the lit state without remeshing deserves its own study.

### Gaps
- No published measurement of redstone's share of a server's bandwidth was found.
- Byte figures are computed from the format, not captured.
