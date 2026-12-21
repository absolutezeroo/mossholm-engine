# Tree felling and organic voxel trees (outside the Minecraft "Dynamic Trees" mod)

Scope: how block/voxel and survival games make a whole tree come down when it is cut (detection, what falls, animation, drops, damage, multiplayer authority, server cost) and how variable-thickness or organic trees are modelled. Written for Mossholm (Rust, authoritative server, 100 to 1000 players, ADR 0029 cost model: no random ticks, events through a budgeted queue; drops wait for the item system; ideas only, no GPL/LGPL code copied).

Research budget note: about 20 tool calls. Valheim's Fandom wiki returned HTTP 402 and GitHub code search needed authentication, so Valheim and TerraFirmaCraft rely on secondary sources (flagged below).

## Q1. Felling mechanics per game: how the tree is identified, bounds, timing, fall animation, drops, damage, leaves

### Takeaway
Two families exist. (a) "Block flood" felling (Vintage Story, TerraFirmaCraft, Hytale, Minecraft FallingTree and similar): breaking one log with an axe triggers a bounded flood fill through connected logs then leaves, and all found blocks are removed at once, with the dig time scaled up by tree size; there is no physical fall in vanilla. (b) "Physical body" felling (Valheim, Rust, mods such as Salty's Falling Trees): the tree becomes one entity that rotates about its base and collides, hurting things it lands on. Vintage Story is the best-documented model of (a) and its source shows concrete, reusable ideas: a per-block felling group code, a spread index that only lets logs reach leaves (never the reverse), an upward cone, a 2500-block cap and a sqrt-of-size dig-time multiplier.

### Cited Findings

**Vintage Story (vanilla axe)**
- Breaking a tree with an axe breaks many blocks at once, but durability is still charged per block, "the same amount of damage to the axe as if each block was broken individually" — [VS wiki, Axe](https://wiki.vintagestory.at/index.php/Axe/en)
- Breaking all leaves first makes felling "much faster" and drops many more seeds and sticks; felling with an axe drops "very few sticks or seeds"; a saw cuts individual logs instead — [VS wiki, Axe](https://wiki.vintagestory.at/index.php/Axe/en); [VS wiki, Tree](https://wiki.vintagestory.at/index.php/Tree/en)
- Hardwoods take 30% longer to fell, tropical hardwoods longer; purpleheart needs at least a copper/scrap axe, ebony at least bronze — [VS wiki, Axe](https://wiki.vintagestory.at/index.php/Axe/en)
- Redwood: logs only come from branches; chopping the trunk yields "quarter logs" with bark on one face (the giant trunk is built from quarter-log blocks) — [VS wiki, Tree](https://wiki.vintagestory.at/index.php/Tree/en)
- Source (`ItemAxe.cs`, paraphrased, ideas only): a block can start a felling only if it carries a `treeFellingGroupCode` attribute and a `treeFellingGroupSpreadIndex` of at least 2 (log-type blocks). Logs are blocks with the same group code; leaves have a group code made of one digit 1-7 prefixed to the tree's code — [anegostudios/vssurvivalmod ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- Search is a BFS on (position, spread index). A block only spreads to neighbours whose spread index is not higher than its own, so logs reach leaves but leaves never pull in logs (this is what stops a flood from jumping into the next tree through touching canopies). Neighbours are only accepted inside a cone widening upward from the cut height; blocks at or below the cut are excluded. The search stops at 2500 blocks — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- Leaf ownership: during the log pass the axe counts adjacent leaves per leading digit (1-7) and picks the most common group, then a second BFS (same cone and 2500 cap) follows only leaves of that group, so it does not take a neighbouring tree's leaves — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- Per-block hook `ICustomTreeFellingBehavior` can return "NoChop" or "ChopSpreadVertical" (spread only upward), i.e. content can opt blocks out — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- Timing: the total "resistance" is the sum of (spread index + 1) over found blocks; `treeResistance = max(1, sqrt(base / 1.45))`, and the block's dig progress is scaled by this factor so the felling dig depends on the square root of tree size (trees with base resistance 1.45 or less are unaffected). The result is cached per target block and recomputed when the target changes or every 30 ticks of the dig counter. A tool tier below `woodTier - 3` makes no progress — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs) (note: the fetch summary phrased it as "dig time divided by"; the wiki states bigger/harder trees take longer, so the factor slows breaking. Verify in source before reuse.)
- Breaking order: found blocks are pushed on a stack and popped, so leaves (found last) break first, then logs in reverse discovery order (top first). Leaf drop chance multiplier starts at 1 and is multiplied by 0.85 per leaf (stops below 0.03); "branchy" blocks start at 0.8 × 0.7 per block (stops below 0.015) — this is why felling yields few sticks/seeds. One durability point per log, leaves free; if the axe breaks, remaining logs are skipped but leaves still break — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- Presentation in vanilla: no falling body; each block spawns client particles (light wind-blown leaf particles, heavier cube particles for logs); a tree-fall sound plays when at least 35 blocks broke, volume = blocks/100 clamped 0.25-1 — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)

**Vintage Story mod: Salty's Falling Trees (adds a physical fall)**
- Side "Server"; trees "resist a little before falling"; higher blocks "travel farther than blocks near the ground"; v0.5.0 "Rewrite of the tree falling system with new tree pivot system"; leaves use a separate, lighter motion curve — [Salty's Falling Trees](https://mods.vintagestory.at/fallingtrees)
- `/ftplace` (default on): logs and leaves are placed as blocks where they land (and the vanilla weight-based axe damage is disabled); off: everything drops as items on impact. `/ftdamage` falling-log damage default 4. `/ftdomino` (default on): falling trees affect other trees and the environment; they destroy glass, cloth, leaves, plants, ice, snow, "stumble" ceramic/brick/wood, leave soil/stone/sand/gravel alone. `/ftfall forward|backwards|random` — [Salty's Falling Trees](https://mods.vintagestory.at/fallingtrees)
- Known problems: "Red woods can and will fry your pc"; users report particle lag with big trees and that it needs the server's "Allow falling blocks" — [Salty's Falling Trees](https://mods.vintagestory.at/fallingtrees) (user reports, not documented behaviour)

**TerraFirmaCraft**
- "Axes can be used to cut down entire trees, logs and leaves included"; saplings and sticks are only (or more reliably) obtained if leaves are broken individually before felling — [Gravitas² guide (built on TFC)](https://allthemods.github.io/alltheguides/gravitas2/beginings); [TFC Field Guide](https://terrafirmacraft.github.io/Field-Guide/en_us)
- No primary source found for TFC's detection algorithm, bounds or config keys (see Gaps).

**Hytale (early access since 13 Jan 2026, per press)**
- "Chopping the bottom log of a tree causes the entire tree to collapse, yielding all its logs instantly"; the physics "break apart, raining down logs"; extra logs "frequently hidden in the stump" — [Nerdschalk guide](https://nerdschalk.com/how-to-get-wood-in-bulk-quickly-in-hytale/) (third-party guide, not official)
- Axe chopping also yields sap and sticks; standard harvesting gives no saplings; trees do not respawn naturally — [search summary of Nerdschalk/Allthings.how guides](https://nerdschalk.com/how-to-grow-and-regrow-trees-in-hytale/)
- A Minecraft mod (ChopChop) describes its "break blocks one at a time" option as "similar to Hytale" — [ChopChop](https://www.curseforge.com/minecraft/mc-mods/chopchop) (third-party; conflicts with the "collapse" wording above, see Gaps)

**Minecraft Java mods: FallingTree (Rakambda, formerly RakSrinaNa)**
- Detection modes: WHOLE_TREE (scan all 6 directions), ABOVE_CUT (all directions except at the cut, where it only looks up), ABOVE_Y (only logs above the cut) — [FallingTree wiki, Trees](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- Break modes: INSTANTANEOUS (whole tree at once), FALL_ITEM (same, but blocks "look like falling"), FALL_BLOCK / FALL_ALL_BLOCK (blocks fall as falling-block entities, not all broken), SHIFT_DOWN ("the furthest log will be broken": each chop removes the top log, so time scales with size and the tree visually shortens) — [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- Bounds: "Max scan size" (blocks scanned; above it the tree is not cut), min/max break size, max-size action ABORT or CUT (cut partially, order FURTHEST_FIRST / CLOSEST_FIRST / LOWEST_FIRST), search area radius, adjacent-block allowlist with "stop all"/"stop branch" — [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- Natural-tree test: "Minimum leaves around required" around the top log; leaves with the persistent flag ("player placed or sheared") only count if enabled. Leaves: optional faster decay, or a forced radius break (warned: "This will break leaves placed by a player") — [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- Drops: "Trunk loot percentage" (percentage of logs dropped as items), "Spawn items at break point" — [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- Other mods: connected-log caps of 256 logs, sneak to break one block, one durability per extra block and a broken axe stops felling — [search summary over CurseForge/Modrinth listings, e.g. Tree Felling](https://www.curseforge.com/minecraft/mc-mods/tree-felling-made-lightweight-and-with-mod); "Felled" works out what still holds the tree up and "anything left hanging falls in one piece" — [Felled](https://www.curseforge.com/minecraft/mc-mods/felled); HT's TreeChop needs many chops proportional to the tree (no axe = slow) — [TreeChop](https://www.curseforge.com/minecraft/mc-mods/treechop)

**Valheim (physics body, secondary sources)**
- A destroyed grown tree becomes "a giant log that falls and collides with objects in its path"; logs and segments must then be chopped further before drops (e.g. Finewood) spawn — [Valheim Wiki, Trees (via search snippet; page returned 402)](https://valheim.fandom.com/wiki/Trees); [Gaming How-To](https://allthings.how/?p=170113)
- Falling trees topple other trees ("a messy domino effect") and kill players — [PC Gamer](https://www.pcgamer.com/in-valheim-the-trees-punch-back/); a forum estimate of about 40 damage on average from a falling tree, logs rolling a few points — [Steam discussion](https://steamcommunity.com/app/892970/discussions/0/3775742015032082320) (player estimate, not official)
- Stone/flint axes cannot damage birch or oak — [Gaming How-To](https://allthings.how/?p=170113)

**Rust (Facepunch)**
- Trees now fall over when harvested; a spray-painted mark shows where to hit next and hitting it raises the gather multiplier; "This is a clientside effect and has no impact on the server" — [Rust devblog 186](https://rust.facepunch.com/blog/devblog-186)

### Inferences
- The VS design maps cleanly onto Mossholm's content-as-data rule: a block property (felling group, spread index / role log|branch|leaf, optional "no chop"/"vertical only") in the pack, never hard-coded block names in the engine.
- "Logs reach leaves, leaves never reach logs" plus a leaf group picked by majority is a cheap, data-only way to stop floods from crossing touching canopies, without per-tree ownership storage.
- The upward cone from the cut height protects things beside and below the cut (roots, nearby builds) at no cost.
- Two timing models are viable: VS (one long dig whose time grows with sqrt(size), then instant removal) and FallingTree SHIFT_DOWN / TreeChop (one chop per block). VS's model keeps the per-tree work a single event; per-chop models generate more messages but no burst.
- A physical fall with damage (Valheim, Salty's) is where server cost and authority get hard; Rust's choice to make the fall purely client cosmetic is the cheap end of the spectrum.

### Gaps
- TerraFirmaCraft's actual felling algorithm, limits and config keys: no primary source reached (GitHub code search needed auth; wiki pages thin).
- Hytale: no official source; guides conflict ("collapse instantly" vs. a mod comparing Hytale to "one block at a time"). Whether Hytale uses entities, placed blocks or item drops is unconfirmed.
- Valheim exact HP per stage and fall damage: wiki inaccessible (402); figures are player estimates.
- The Forest / Sons of the Forest, Terraria, Minecraft Bedrock add-ons, TreeCapitator, Lumberjack, Veinminer: not researched within the budget. (Terraria's whole-tree-at-once break from the base is common knowledge but no source was fetched.)
- Exact direction of VS's sqrt factor (divides vs multiplies the break speed) should be rechecked in source; the wiki says bigger and harder trees take longer.
- License of `vssurvivalmod` was not checked; treat as ideas only.

## Q2. Server cost, anti-abuse, protecting player builds, what the server sends

### Takeaway
Every felling system found bounds the flood by a hard block count (VS 2500 per pass; FallingTree "max scan size" with ABORT or partial CUT; other mods 256 logs) and usually by geometry (cone or radius). Player builds are protected either by a "natural" flag on leaves (Minecraft's persistent leaves) or by requiring nearby natural leaves. Physical falls are either client-only cosmetics (Rust) or server-simulated entities that cost real CPU (Salty's warns big trees "fry your pc").

### Cited Findings
- VS: 2500-block cap per BFS pass, cone restriction above the cut, per-block durability (a broken axe stops the log removal), resistance cached per target and recomputed only on target change or every 30 counter steps — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- FallingTree: max scan size (refuse if exceeded), max break size with ABORT or CUT and an ordering, search radius, adjacent-block allowlist to stop at foreign blocks ("stop all" / "stop branch") — [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- FallingTree player-build protection: minimum natural leaves around the top log; persistent (player-placed) leaves excluded by default; forced leaf-radius break warned as unsafe for player leaves — [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)
- Rust: tree fall is a client effect with "no impact on the server" — [Rust devblog 186](https://rust.facepunch.com/blog/devblog-186)
- Salty's Falling Trees (server-side mod) simulates falling blocks; "Red woods can and will fry your pc"; users report particle lag on big trees — [Salty's Falling Trees](https://mods.vintagestory.at/fallingtrees)
- VS vanilla client presentation is local particles + one sound gated on blocks broken ≥ 35 — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)

### Inferences
- For Mossholm: the flood is a server-only event (a player chop completes), so it fits ADR 0029: cost follows activity. It should be bounded by a config value (block cap, cone, radius) and, if large, spread over ticks through the existing budgeted block-update queue.
- One "tree felled" event (root position, fall direction, the list or a compact description of removed cells, a seed) lets every client animate the fall locally (rotate the captured block set about the base, Rust-style cosmetic), instead of N per-block updates plus N entity updates. The authoritative state change is still the batch of block removals (needed for persistence and for late joiners, who just see the blocks gone).
- Protecting builds: mark worldgen trees (a "natural" bit or a distinct log/leaf state) rather than trying to guess from shape; placed logs never start or join a flood. Minecraft's persistent-leaves flag is the precedent.
- Server-simulated falling bodies with damage (Valheim, Salty's) are the costly and exploitable option (griefing with domino falls, damage disputes under latency). If damage is wanted, a deterministic, server-computed swept volume of the fall (known at the cut) is cheaper than physics.
- Drops "by volume" (FallingTree's trunk loot percentage, VS's decaying leaf multipliers) suggest computing the drop table once from counts, which suits Mossholm's future SQL item transaction (one transaction per felling event).

### Gaps
- No source found on how any shipped multiplayer game encodes the felling event on the wire (one event vs. per-block); the recommendation above is inference.
- No published numbers on server CPU cost of felling in large servers.

## Q3. Organic and variable-thickness trees in voxel/block games

### Takeaway
Shipped block games mostly keep 1-block trunks and fake thickness with multi-block trunks built from special shaped blocks (VS redwood quarter logs) or with prefab variants; Vintage Story's own community calls the blocky pillar trunk "the tree problem" and suggests fruit-tree-style branch shapes. Fully voxel engines (Veloren) generate trees procedurally from a branch tree of segments with radii and rasterize them into voxels.

### Cited Findings
- Vintage Story redwood trunks are made of "quarter logs" with bark on only one face (a 2x2 trunk of oriented quarter blocks); logs come from branches — [VS wiki, Tree](https://wiki.vintagestory.at/index.php/Tree/en)
- VS community thread "The tree problem" (Jan 2024): trunks "stuck in the basic blocky pillar shape from stump to top", diagonal trees with unconnected blocks, floating leaves; proposals: thinner saplings and branching cores, trunk first then prefab branches and canopies, 1x1/2x2/3x3 prefab variants; concerns about log yield, stacking and log cabin building if logs had variable diameter; no developer reply — [VS forum](https://www.vintagestory.at/forums/topic/11786-the-tree-problem)
- VS uses "branchy" leaf blocks (leaves with branch wood) in its trees; felling treats them with their own decaying drop multiplier — [ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)
- Veloren `TreeConfig`: `trunk_len`, `trunk_radius` (both "also scales other branches"), `branch_child_len`, `branch_child_radius`, `branch_child_radius_lerp`, `leaf_radius` range, `straightness` (0 chaotic, 1 straight), `max_depth` (branch layers), `splits`, `split_range`, `branch_len_bias`, `leaf_vertical_scale`, `proportionality`; presets oak, pine, redwood, baobab, giant, etc. — [Veloren docs, TreeConfig](https://docs.veloren.net/veloren_world/layer/tree/struct.TreeConfig.html) (Veloren is GPL-3: ideas only)
- A general technique: give each branch node a thickness and rasterize density fields around the line segments into voxels, then mesh — [gamedev.net, Trees procedurally generated and voxelized](https://gamedev.net/blogs/entry/2250171-trees-procedurally-generated-and-voxelized)

### Inferences
- For a block grid with 1 m cells, two practical routes: (1) multi-cell trunks (2x2, 3x3) made of ordinary oriented log blocks or quarter/edge shapes (VS redwood), which mesh and collide like any block; (2) sub-block thickness via shaped blocks (thin log "post" shapes of several radii, like Mossholm's existing fence/multi-part shapes) for upper trunk and branches. Both stay compatible with block-based felling (each shape just carries a felling role).
- Veloren's parameter set (trunk radius/length, child ratios, straightness, split count/range, depth) is a good checklist for a data-driven tree generator, rasterized to cells and then to shaped blocks by thickness.
- Thick trunks multiply the block count of a tree, which feeds straight into the flood cap: the cap must be sized for the largest worldgen tree (VS needed 2500).

### Gaps
- Hytale tree representation (blocks vs models), Cube World, Teardown and TFC thick trunks: no sources fetched within budget.
- Veloren's actual rasterization (`tree.rs`) not read; only the config docs.
- How other games collide with thin branch shapes was not found.
