# Keep Dynamic Trees' shapes, drop its clock

Mossholm can have both things the owner loves in Dynamic Trees, the tapering branches and the whole tree coming down at once, without the mod's server cost. In the mod, the look and the cost come from separate parts. The look comes from a data structure. A branch block stores only a radius. Its connections to its six neighbours are worked out when the block is read. Thickness follows the pipe model (the square root of the summed squared child radii, plus a taper), computed from the tips down. World generation places pre-grown trees recorded as short path programs. The cost comes from timing. Every rooty soil and leaf block takes random ticks, every growth pulse walks the whole tree, and the placement discs depend on the order chunks were generated in. ADR 0029 and pure 32³ generation forbid exactly those three.

The recommended design has six parts:

- **Tree wood.** Each wood gets a natural tree-wood block with a radius of 1 to 8 (8 states). Radius 8 is a full cube, and it also builds the 2×2 giant trunks, so no trunk shells are needed.
- **Connections.** Masks grow from 4 faces to 6, with each arm at its own cell's radius: 64 tabulated variants per state, 448 distinct shapes shared by all woods.
- **Generation.** Trees come from a library of path programs grown offline, then thickened and given leaves by pure integer functions.
- **A generator rule** that keeps trees of one wood from touching, so the derived connections are exactly each tree's branching structure.
- **Felling** as one bounded server event. The server floods from the cut, drops everything no longer grounded, removes the leaves the removed tips owned, and journals it all in one transaction. It then sends one `TreeFelled` message and per-chunk bulk changes, and the client alone animates the fall.
- **Growth** as stage snapshots of the same programs, reached at due times and paid for only by player-planted saplings when someone observes them.

The bill has three parts. The chunk wire format does not change. The content hash and the protocol take one bump each, behind an ADR. And meshing is a real risk: branch cells never merge, so they add an estimated 40 to 80% to each tree's faces, and the culling rules and a `fly-bench` gate must ship with them. In the forest plan, F2's eleven parametric shape kinds give way to three runtime primitives (program, inflate, stamp) and an offline grower. The branch engine and felling come in before the biome content. The owner has about fifteen decisions to make. The first is how a thick branch meets a thin one (an own-radius step or Dynamic Trees' narrowing), judged on side-by-side renders.

## Dynamic Trees' beauty is a data structure, its cost is a timing model

### How the mod draws its trees

A Dynamic Trees branch block stores **only its radius** (1 to 8) and a waterlogged flag. The radius is a half-width in sixteenths of a block, so radius 8 is a full cube ([BranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/BranchBlock.java), [BasicBranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/BasicBranchBlock.java)). Connections are never stored. When a shape is needed, the block asks each of its six neighbours for a connection radius and clamps it to its own, so **an arm is `min(own, neighbour)` thick**. The shape is a centred core cube plus one box per connected side, stretched to the face. Because each shape query reads six neighbours, the mod added a lazy cache keyed by the seven radii in version 1.5.1, which the changelog says "greatly improves rendering performance" ([Modrinth changelog](https://modrinth.com/mod/dynamictrees/changelog)). That cache has **446,963 entries**, the sum over cores 1 to 7 of (core+1)⁶ ([BranchShapeState.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/api/treedata/BranchShapeState.java)).

Trunks thicker than a block use a second block type with radius 1 to 24. Above radius 8 it fills the eight surrounding cells with `TrunkShellBlock`s whose `coredir` points back at the core. The shells delegate hardness and breaking to the core, and they remove themselves on a scheduled tick when the core is gone ([ThickBranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/ThickBranchBlock.java), [TrunkShellBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/TrunkShellBlock.java)). Three separate releases of the changelog fix TrunkShellBlock crashes ([Modrinth changelog](https://modrinth.com/mod/dynamictrees/changelog)).

### How it grows them

Growth is a pulse. A random tick on the tree's rooty soil sends a signal with an energy budget up the trunk. At each block the signal picks a direction from a weighted table and recurses until it reaches air or leaves, where it adds a twig. On the way back, every branch block takes the radius **`sqrt(Σ r² of its children) + tapering`**, clamped so that it never shrinks ([BasicBranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/BasicBranchBlock.java), [GrowSignal.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/GrowSignal.java)). That is the da Vinci pipe model, and it is the reason trunks taper so convincingly. The species is the direction table. The default kit weighs "Air: 1, Leaves: 2, Branches: 2 + radius". The conifer kit forbids moving down and divides the energy by 3 when the signal leaves the trunk, which makes short whorls. The dark oak kit zig-zags its limbs and widens them with height ([GrowthLogicKit.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/growthlogic/GrowthLogicKit.java), [ConiferLogic.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/growthlogic/ConiferLogic.java), [DarkOakLogic.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/growthlogic/DarkOakLogic.java)).

Leaves keep their shape with a small cellular automaton. They reuse the vanilla `distance` value (1 to 7) as a "hydration", and a twig is the water source. Each kit also ships a leaf-cluster stamp: 5×4×5 for deciduous trees, 5×2×5 for conifers, 7×2×7 for acacia ([CellKits.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/cell/CellKits.java), [LeafClusters.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/cell/LeafClusters.java)).

### How world generation places them

World generation does not simulate growth. It stamps **JoCodes**: base64 strings in which each character holds two 3-bit instructions. Values 0 to 5 are steps in the six directions, 6 is a fork and 7 a return. The codes were recorded from trees grown in cylindrical "growth chambers", one chamber per radius from 2 to 8. Oak ships 16 codes for each radius, and the longest codes are about 150 steps. Each code is drawn in one of four rotations. An "inflator" pass then applies the pipe model from the tips down, and the leaf clusters are stamped around every twig ([JoCode.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/worldgen/JoCode.java), [InflatorNode.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/nodemapper/InflatorNode.java), [oak.txt](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/resources/trees/dynamictrees/jo_codes/oak.txt), [Wiki: JoCodes](https://github.com/DynamicTreesTeam/DynamicTrees/wiki/JoCodes)). Generated trees get rooty soil at **fertility 0**, so they never grow again ([JoCode.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/worldgen/JoCode.java)).

### How felling works

Breaking any branch removes everything beyond the cut, measured away from the root. The removed geometry is packed into integer arrays and sent once to clients inside a `FallingTreeEntity`, which plays the topple. Wood drops come from the volume: each block counts **r² × 64 voxels out of 4,096 per log**, whole logs are dropped, and the remainder becomes sticks at eight per log ([BranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/BranchBlock.java), [NetVolumeNode.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/nodemapper/NetVolumeNode.java), [FallingTreeEntity.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/entity/FallingTreeEntity.java)).

### What does not port

The timing model conflicts with Mossholm in three places:

- **Random ticks everywhere.** Rooty soil and every non-persistent leaves block take random ticks, gated by `treeGrowthMultiplier` (default 0.5) ([SoilBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/soil/SoilBlock.java), [DynamicLeavesBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/leaves/DynamicLeavesBlock.java)).
- **Whole-tree walks.** Each growth pulse first walks the whole tree to collect its tips, so a pulse costs more as the tree grows ([Species.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/tree/species/Species.java)).
- **Order-dependent placement.** The Poisson discs that place trees are built from whichever neighbouring chunks are already in memory, are dropped when a chunk unloads, and take their density from `level.getRandom()` ([LevelPoissonDiscProvider.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/systems/poissondisc/LevelPoissonDiscProvider.java), [BiomeRadiusCoordinator.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/worldgen/BiomeRadiusCoordinator.java)). So the same seed can give different forests depending on the order players explored. That is an inference from the code; no bug report confirms it.

Players notice the cost. A third-party optimisation mod claims to cut average server tick time from 11.21 to 6.41 ms on one leaf-heavy server, though that is an unverified promotional figure ([CurseForge: DTT](https://www.curseforge.com/minecraft/mc-mods/dtt-dynamic-trees-tweaks)). The mod is MIT-licensed, so studying it is unrestricted ([LICENSE](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/LICENSE)). Mossholm still writes its own code.

The split is clean. The radius-only state, derived connections, the pipe model, pre-grown programs and a single hand-off of geometry at felling all carry over almost unchanged. The random ticks, the whole-tree pulse walks and the disc placement must be redesigned. ADR 0029 requires the server's cost to follow player activity with no random ticks or sweeps ([ADR 0029](../docs/adr/0029-realistic-survival-sandbox-on-large-servers.md)).

## Eight radius states per wood carry the whole look

### Thickness must be stored, connections must not

The radius has to be a block property. A rule that guessed thickness from the neighbours could only see one cell away, and Mossholm's shape rules already stop there: "a fourth part would need a cell two away, which no shape rule reads" ([ADR 0034](../docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md)). One cell of view gives at most three thickness classes, not a taper along a five-cell limb.

Connections have to stay derived. ADR 0033's decision 4 already says so, and the alternative does not fit the budget: six stored booleans times seven radii is 448 states per wood, against the cap of **64 states and 16 properties per type** ([game_content AGENTS.md](../crates/game_content/AGENTS.md)). Storing connections would also make every edit rewrite its neighbours.

The 1/16 grid fixes the radius range. A box centred in the cell has an even width, so radii 1 to 8 give widths of 2, 4, … 16 sixteenths. Finer steps would need a 1/32 grid, which changes ADR 0034's boxes and the packed vertex, whose positions are stored in sixteenths ([ADR 0022](../docs/adr/0022-block-appearance.md)).

### One natural tree-wood block per wood

The recommended block is a per-wood **tree-wood type with `radius` 1 to 8**: 8 states per wood, 64 ids for the eight shipped woods, out of 65,536. Radius 8 is a full cube that greedy-meshes, occludes and blocks the sky like a log.

This departs from the engine note, which kept the shipped `<wood>_log` as radius 8 and gave branches 7 states. Separating natural tree wood from the building log solves three problems:

- **Felling never floods a player's log cabin.** Vintage Story and the FallingTree mod both protect builds by marking natural wood or requiring natural leaves ([VS ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs), [FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)).
- **Branches never sprout arms into placed logs.**
- **No `natural` flag doubles every log state.**

Tree wood is not placeable, and it drops logs. A full radius-8 cell shows the vertical bark look. Off-trunk limbs are capped at radius 7, as Dynamic Trees caps them at 8 ([BasicBranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/BasicBranchBlock.java)). The cap means no full cube ever needs a sideways grain.

### Arms at the cell's own radius

Today `ShapeVariant` has `Corner` and `Connected(u8)`, with `CONNECTION_VARIANTS = 16` over four horizontal faces. Speleothems already switch to a vertical mask ([shape.rs](../crates/game_voxel/src/shape.rs), [registry.rs](../crates/game_voxel/src/registry.rs)). Variants are tabulated as `u16` indexes into shared shape tables, which hold at most 65,536 shapes ([registry/shapes.rs](../crates/game_voxel/src/registry/shapes.rs)). That leaves two ways to build branch shapes:

| | **D: own-radius arms (recommended)** | **M: Dynamic Trees' min rule** |
|---|---|---|
| Arm thickness | the cell's own radius | `min(own, neighbour)` |
| Variants | 6-bit mask, 64 per state, tabulated | core + 6 arm radii, computed on read |
| Distinct shapes | 7 × 64 = 448 for all woods (plus the full cube) | 446,963, too many for the `u16` tables |
| Boxes per shape | ≤ 5 after merging (estimate), under `MAX_BOXES_PER_SHAPE = 8` | ≤ 7 |
| Engine work | widen `CONNECTION_VARIANTS` to 16 or 64 per type; everything else reused | a new `ShapeVariant::Branch`, and `collision_at`/`selection_at` returning owned shapes instead of `&Shape` |
| Where a thick cell meets a thin one | a "collar" step at the cell boundary | narrowing at the thick cell's core |

In both designs the step happens within one cell. Along a vertical taper they look almost the same. At a thin limb leaving a thick trunk, D shows a short square collar 1 to 2 sixteenths deep, which reads like a real branch collar. D reuses every piece that exists: the tables, the snapshot bound, `variant_at`, the borrowed `&Shape` in `game_sim` collision, `RayCell::Boxes` and `push_boxes`. D first, with M as an upgrade only if the owner dislikes the renders.

### Connection rules, and the invariant that makes them true

A side connects when the neighbour is tree wood of the same wood. Fences use a material-class group ([ADR 0034](../docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md)), but branches need a group per wood, or an oak limb would join a birch limb that touches it. A trunk's bottom face also connects to any full face, so a thin young trunk does not float above the soil. An unknown neighbour never connects, as today ([registry.rs](../crates/game_voxel/src/registry.rs)). Leaves never connect.

Derived connections have one trap. They show every adjacency, not the tree's actual branching. Two sibling twigs that happen to touch, or limbs of two oaks that meet, draw an arm into each other. In felling, a cut oak then stays up, hung on its neighbour.

Dynamic Trees avoids this at growth time. A leaves block becomes a twig only if "it does not touch another branch", and the "careful" JoCode mode refuses cells that touch other branches ([DynamicLeavesBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/leaves/DynamicLeavesBlock.java), [JoCode.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/worldgen/JoCode.java)). Mossholm should make this an invariant: **a tree-wood cell touches no wood of its own wood except its parent and its children.** Three places enforce it:

- the offline grower;
- code validation at load;
- a generation rule between trees (next section).

With the invariant, the derived connections equal the tree's real branching structure. The meshes, the collision, felling and leaf ownership are then all correct without storing any tree identity. That one rule buys a great deal.

### Collision, support, light and bark

Collision and selection use the variant's boxes. The collision sweep is exact in integers, so a radius-2 limb (4/16 wide) can carry a player. Step-up already never climbs onto a connected block. Whether twigs collide is the owner's call. For support, a branch offers only what all its variants share, which is the core's square on top and bottom ([ADR 0038](../docs/adr/0038-lost-support-checks-are-rebuilt-when-chunks-load.md)). A branch needs no support rule of its own, because what holds a tree up is its connection to the ground, which no single cell can judge. Felling handles that.

Branches below radius 8 occlude nothing, so light, sky, ambient occlusion and cave culling see through them, as with fences today ([game_voxel AGENTS.md](../crates/game_voxel/AGENTS.md)). Thick limbs cast no sky shadow unless `sky_cap` becomes a per-state value, which can be deferred.

Bark needs one rule. With today's UV rule, a horizontal arm shows the log's side texture with the grain running across the limb. The fix is a look per box axis: each box takes its wood's look turned to its long axis. That is an amendment to ADR 0022, per state and per box, and it leaves the 12-byte vertex unchanged ([ADR 0022](../docs/adr/0022-block-appearance.md)).

### Thick trunks without shells

Dynamic Trees' trunk shell does not port. A Mossholm shell would need radius 9 to 24 and eight directions, which is 128 states and over the cap. Its diagonal cells would also have to read a cell two away. Giant trunks should be **2×2 columns of radius-8 tree wood**, as the forests plan already decided for dark oak and the jungle giant ([forests.md](../docs/specs/forests.md)). The taper then reads naturally: 2×2 full cells, one full cell, then radius 7 down to 1. Vintage Story's redwoods take the same multi-block route with quarter logs ([VS wiki, Tree](https://wiki.vintagestory.at/index.php/Tree/en)). Round giant trunks stay a later option, through a shell kind of Mossholm's own.

## Pre-grown programs make pure generation exact

### Grow the trees offline, stamp them in the world

The JoCode idea fits Mossholm's generator better than it fits Minecraft. A code is a short, deterministic program with a finite and exactly computable bounding box. Mossholm should ship **a library of path programs per species in pack data**, produced by an **offline grower tool**. The tool is the equivalent of the mod's growth chambers, which grew trees until their fertility ran out and saved about 20 variations per radius ([Wiki: JoCodes](https://github.com/DynamicTreesTeam/DynamicTrees/wiki/JoCodes)).

The grower runs a Dynamic-Trees-style signal simulation, with seeded hashes for randomness and integer arithmetic. Its logic kits (default, conifer, dark oak, jungle, an acacia-like flat crown) and their parameters live in the tool's data, not in the game. Per species, those parameters are the tapering, signal energy, up probability and lowest branch height ([species data](https://github.com/DynamicTreesTeam/DynamicTrees/tree/release/1.21.1/common/src/main/resources/trees/dynamictrees/species)).

At generation time a candidate draws, from counter-based hashes of its anchor:

- a size class;
- a code within that class;
- one of four rotations.

The generator then decodes the code into a small buffer and thickens it bottom-up with an integer square root (radii in sixteenths, tapering as a fixed-point integer). Wherever the computed trunk radius exceeds a species threshold, it widens the trunk to 2×2. It stamps the leaf cluster of the leaves block around every twig. Finally it pastes through the existing commutative-maximum merge, with class order tree wood > leaves, then radius, then the tree's hash ([features.rs](../crates/game_worldgen/src/features.rs)).

Every step is a pure function of (seed, anchor). The pull model therefore holds: every chunk that sees a candidate rebuilds the identical tree.

### Keep the jittered grid, not the discs

Placement stays Mossholm's jittered grid, the pure replacement for the order-dependent discs. Dynamic Trees' mapping from density to site radius (`size = (1 − density) × 9`, clamped to 2 to 8) can choose the size class per placement ([BiomeRadiusCoordinator.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/worldgen/BiomeRadiusCoordinator.java)). The size skew from the earlier research picks among classes.

Bounds become exact instead of formula-based. The validator decodes every code at load, takes its box in all four rotations plus the cluster stamp, and refuses anything beyond `MAX_FEATURE_REACH = 32`, `MAX_FEATURE_HEIGHT = 32` or the `MAX_FEATURE_CELLS = 65,536` budget ([game_content features.rs](../crates/game_content/src/worldgen/features.rs)). The same pass checks the no-foreign-touch invariant inside each tree and the rule that every leaf lies within reach of wood. Chamber radii of 2 to 8 plus a cluster of ±3 stay far inside a reach of 32.

### Trees of one wood yield to each other by priority

Dynamic Trees deletes merged "Frankentrees" and retries ([JoCode.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/worldgen/JoCode.java)). That repair depends on the order chunks are generated in. Mossholm can settle contact by construction instead:

1. Each tree gets a priority from its anchor hash.
2. A tree drops the subtree beyond any of its wood cells that would touch a higher-priority tree's *unpruned* wood of the same wood.
3. The pruned tree is then thickened and given leaves again.

Deciding against unpruned neighbours avoids chains of decisions, so every chunk decides identically.

The rule is exact when every chunk that pastes a tree's cell can see every tree that could touch it. Neighbouring wood lies within 2R + 1 of the tree's anchor, where R is the species' wood reach. The 3×3 view covers at least 32 blocks around any cell of the central column. So the condition is **3R + 1 ≤ 32, that is a wood reach of at most 10 blocks**. Chamber radius 8 meets it. The rule and its bound are this report's own derivation, not something any shipped game does, and a proptest across chunk borders should check them first.

The alternatives are cruder. Accepting entangled trees is cheapest but surprising. A 2-bit "tree colour" property costs 32 states per wood and most likely forces 8-bit palettes.

## Felling is one event: flood, detach, journal, animate

### The server algorithm

Felling fits ADR 0029 as one server event per validated break: the cost follows the player who swings. The other games bound their search the same way. Vintage Story caps each pass at **2,500 blocks**, searches only a cone widening upward from the cut, and lets logs reach leaves but never leaves reach logs ([ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)). FallingTree refuses a tree above a "max scan size" ([FallingTree wiki](https://github.com/RakambdaOrg/FallingTree/wiki/Settings---Trees)).

The Mossholm event goes like this:

1. The server removes the cut cell.
2. From each of its tree-wood neighbours, it runs a breadth-first search through derived connections, capped at a `server.ron` value (about 4,096 cells within a 65 × 65 × 64 box).
3. A component is **grounded** if some cell connects down into a full face that is not tree wood, or if it touches an unknown or unloaded cell. The second case mirrors ADR 0038's "unknown never breaks" ([ADR 0038](../docs/adr/0038-lost-support-checks-are-rebuilt-when-chunks-load.md)).
4. Every ungrounded component falls. Over the cap, only the cut cell breaks.

Thanks to the topology invariant, cutting any cell detaches exactly what lies beyond it, as in Dynamic Trees. A stump stays behind. A 2×2 giant needs its four cells cut at one level, which makes big trees cost more work, much as Vintage Story scales dig time with the square root of tree size ([ItemAxe.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Item/ItemAxe.cs)). Blocks resting on the felled wood go through the existing lost-support path, because felling only ever writes air.

### Leaves go with their tips

Leaves are removed in the same event by Dynamic Trees' ownership rule. The server marks every cluster cell around each removed twig, unmarks the cluster cells around every surviving twig of that wood inside the grown bounds, and removes what stays marked ([BranchBlock.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/block/branch/BranchBlock.java)). The work is bounded by tips × cluster size. It stores no hydration and needs no tick. Because the stamps are the ones generation used, a neighbour's crown survives exactly. Once players can place leaves, they get a `persistent` state so the rule never takes them.

### Journal, messages and the fall itself

The removal is one tick's journal: one `chunk_edits` row per cell, committed off the tick by the single writer in one `BEGIN IMMEDIATE` transaction. The drops' item operations will join that same transaction once items exist ([ADR 0024](../docs/adr/0024-inventory-persistence-ordered-journal.md)). The event is all or nothing. If the modified-chunk caps (`DEFAULT_MAX_MODIFIED_CHUNKS = 4096` globally, 1,024 per client) cannot admit every chunk the tree spans, the server refuses the whole felling, and no half-removed tree ever exists.

On the wire, a tree of about 50 wood and 300 leaf cells as individual `BlockChanged` messages would cost about 4 to 5 KB per client in view, half a megabyte for 100 watching players (estimate). Two variants appended to the `World` channel do better:

- `TreeFelled { cut, toward, seed }`, sent first on the ordered channel.
- `BlocksChanged { chunk, revision, cells }`, one per chunk, about 1.2 to 1.4 KB in total (estimate).

The client already holds the blocks and their radii, and the connections are derived, so no geometry travels at all. Dynamic Trees, by contrast, ships packed position and radius arrays ([BranchDestructionData.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/util/BranchDestructionData.java)). These changes need an ADR, a `PROTOCOL_VERSION` bump from 14, decoding that bounds every list and index, a fuzz target and a `reviewer` pass ([world.rs](../crates/game_protocol/src/world.rs)).

The fall is client-only. Rust's devblog calls its own tree fall "a clientside effect [with] no impact on the server" ([Rust devblog 186](https://rust.facepunch.com/blog/devblog-186)). Before applying the edits, the client copies the falling cells into a padded sample and meshes them with the same mesher, at about the cost of one chunk mesh job. It then rotates the mesh about the cut, offset by the base radius toward `toward`. Dynamic Trees' motion is a good model: angular speed grows by 0.2 / (2 × centre-of-mass height) per tick, it bounces on contact, and it stops at 160° or at rest ([FalloverAnimationHandler.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/entity/animation/FalloverAnimationHandler.java)).

Damage stays out at first. Valheim's colliding falls make "a messy domino effect" that kills players ([PC Gamer](https://www.pcgamer.com/in-valheim-the-trees-punch-back/)), and a server-simulated Vintage Story mod warns that redwoods "can and will fry your pc" ([Salty's Falling Trees](https://mods.vintagestory.at/fallingtrees)). If damage comes later, the server can compute the swept arc once, at the moment of the cut.

### Drops, once items exist

Drops wait for the item system and then use Dynamic Trees' integer volume: Σ r² × 64 out of 4,096 per log, whole logs, then sticks for the remainder.

## Growth becomes due-time snapshots, paid only by saplings

Dynamic Trees' pulse growth cannot be made ADR 0029-compatible at a sensible cost. Every pulse walks the whole tree. The expected lifetime budget is about 120 pulses for a default species, by the note's arithmetic from `soilLongevity` 8 and fertility 15 ([Species.java](https://github.com/DynamicTreesTeam/DynamicTrees/blob/release/1.21.1/common/src/main/java/com/dtteam/dynamictrees/tree/species/Species.java)). And catching up a sleeping chunk would mean replaying them all. Two facts remove the need:

- **Generated trees are mature and static.** Dynamic Trees itself gives them fertility 0.
- **Vintage Story proves the lazy model.** A sapling stores an absolute due time and advances one stage when someone looks after that time, and it waits until every neighbouring chunk the tree could touch is loaded ([BESapling.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntity/BESapling.cs)).

The proposal for Mossholm is to grow a sapling through **stage snapshots of its own program**. A sapling's record holds (species, code, rotation, planted tick). The code and rotation can come from the position hash, so the only state that must be stored is the planted tick, in a small per-chunk table. Stage s draws every program node within depth d_s of the root and thickens that subset. Adding descendants only raises Σ r², so radii never shrink between stages and each stage contains the previous one: growth only adds cells.

The server evaluates a sapling only when its chunk is loaded or observed, when an edit touches it, or when a player interacts with it. It then jumps straight to the latest due stage in one paste, so catch-up costs O(1) however long the chunk slept. The paste writes only into air, replaceable cells or the tree's own cells; a blocked cell leaves the stage pending, Dynamic Trees' "choked". A tree whose wood a player has cut stops growing. Light is checked at evaluation time, as Vintage Story checks temperature. Untouched forests cost nothing.

The comparison with random ticks shows why this matters. A Minecraft player with a 10-chunk simulation radius drives about 31,750 random picks per tick whether anything grows or not ([Minecraft Wiki: Tick](https://minecraft.wiki/w/Tick); the arithmetic is the earlier research's).

## The bill: no chunk-format change, one protocol bump, a real mesh risk

| Choice | States and ids | Shapes and snapshot | Meshing and GPU | Network | Storage and persistence |
|---|---|---|---|---|---|
| Tree wood, radius 1 to 8 per wood | 8 per wood, 64 ids for 8 woods | tabulated D: 448 shapes plus the full cube; snapshot +~25 KB raw, a few KB compressed (estimate); `CONTENT_HASH_VERSION` + 1 | a box path, never greedy: ~4 quads for a straight run, 5 for a tip, ~9 for a junction with two culling rules (estimate) | chunk bytes carry radius ids only; protocol bump for the snapshot layout | chunk format unchanged; forest palettes may cross 16 ids, 4-bit to 8-bit indices, +16 KiB per such chunk in memory (estimate) |
| 6-face masks | — | `CONNECTION_VARIANTS` 16 → 64 per type, `VariantAppearances` widened | 6 extra neighbour reads per branch cell for cross-cell culling | — | — |
| Bark per box axis | — | ADR 0022 amendment | one rule in `push_boxes`; vertex unchanged | — | — |
| 2×2 trunks of full cells | none extra | none | greedy-meshes like logs | — | — |
| Program library | — | codes in pack data, hashed; exact bounds at load | per tree ~40 to 80% more quads than today's oak (estimate) | — | compressed chunk growth of tens to hundreds of bytes (estimate, to measure with `worldmap --census`) |
| Felling | — | — | client transient mesh, ≈ one chunk mesh job | `TreeFelled` + `BlocksChanged`; ADR, `PROTOCOL_VERSION` 14 → 15 | one tick's `chunk_edits` (~350 rows, estimate) in one transaction with future item operations |
| Sapling growth | — | — | — | ordinary edits | a migration for sapling records |

The mesh is the risk to watch. At view distance 32, a map that was all forest would add roughly 10 million quads, as much as today's entire 25 to 50 million terrain vertices (estimate) ([ADR 0022](../docs/adr/0022-block-appearance.md), [mesher.rs](../crates/game_voxel/src/mesher.rs)). Three mitigations can be data:

- a cap on branch cells per species;
- no radius-1 twigs drawn inside a closed leaf volume;
- a later distance level of detail that draws far branches as their core box.

The measurements ship in the same steps: `MESH_SIZE_GOLDEN` on a forest fixture, `cargo xtask perf gate`, and `fly-bench` over dark forest and jungle.

## Conclusion

The research moves the forest plan's centre of gravity. F2 assumed variety would come from runtime shape vocabulary: eleven integer kinds, each with its own reach formula. Dynamic Trees shows that variety can come from data grown offline, with the runtime reduced to three pure primitives: decode a program, thicken it, stamp leaves. That is cheaper to validate, because bounds are exact per code. It is friendlier to mods, which ship codes and use the same tool. And it produces the look the owner wants, which parametric logs never would.

The deepest rule is not about shapes. It is the topology invariant: a tree-wood cell touches only its parent and children. With it, derived connections are the tree. Felling, leaf ownership, rendering and growth then need no stored tree identity, and Mossholm keeps the engine's existing principle that connections are read, never written. The rule costs a validator pass and a priority-pruning rule at generation. Without it, every later stage inherits Frankentrees.

## Recommended staged plan replacing F2 onwards

F-1, F0 and F1 (a to c) stay done as written. The ADR 0015 forests amendment is rewritten for programs. Each stage is one PR-sized step where possible. Every stage that changes generated chunks bumps the shipped `worldgen.ron` and refuses old worlds, per the owner's current policy.

| Stage | Content | Crates | Gate |
|---|---|---|---|
| **B0** | Decisions and ADRs: an ADR 0034 amendment (6-face masks, the tree-wood component, connection rules, no support rule); an ADR 0022 amendment (bark per box axis); the ADR 0015 forests amendment rewritten (programs, inflator, stamps, priority pruning, topology invariant); a new felling ADR (event, bulk message, ordering, all-or-nothing). Side-by-side renders of D and M for the owner. | docs | the owner picks D or M and accepts the ADRs |
| **B1** | `game_voxel`: radius per state, 6-face masks, `CONNECTION_VARIANTS` per type (16 or 64), connection rules (same wood, full face below, unknown never) | `game_voxel` | proptest: each variant equals the brute-force union of core and arms; touching arms meet exactly on the shared face; ≤ 5 boxes; unknown never connects |
| **B2** | `game_content`: the tree-wood component, one tree-wood block per wood (its name for the owner to pick) through the families generator, snapshot and hash, content report | `game_content`, content | `CONTENT_HASH_VERSION` + 1, protocol bump, snapshot golden |
| **B3** | Mesher: the branch path with in-cell and cross-cell face culling and bark per box axis | `game_voxel`, client | greedy = naive; `MESH_SIZE_GOLDEN` on a branch-forest fixture; a mesher bench; `perf gate` |
| **B4** | Simulation: collision and aim through variants; twig collision per the owner's choice | `game_sim` | headless test of walking along a radius-2 limb |
| **G1** | The offline grower (an xtask or a `game_worldgen` example): signal growth with seeded hashes, integer pipe model, logic kits as tool data, chambers by size class; writes code libraries into pack data | tools | the same seed gives byte-identical codes; every code passes the validator |
| **G2** | Generation: codes + rotation + inflator + 2×2 widening + leaf stamps; priority pruning; exact per-code bounds; the oak migrated to tree wood | `game_content`, `game_worldgen` | order independence across chunk borders; a 2×2 trunk across x = 31/32; no two trees of one wood touch; goldens on a frozen file reviewed by a human; census of palette width and compressed bytes; `surface_cold` and `forest_cold` in `perf gate` |
| **X1** | Felling on the server: bounded flood, ground rule, leaf ownership, one-tick journal, all-or-nothing against the chunk caps; `TreeFelled` + `BlocksChanged` | `game_protocol`, `game_net`, `game_server` | protocol golden, fuzz target, `reviewer` pass; headless tests (cut limb, cut base, entangled refusal, cap reached, unloaded neighbour = grounded); a bot load test with 100 clients watching fellings |
| **X2** | The client fall animation (transient mesh, rotation, terrain stop) | `game_client` | checked on the real binary through `debug_remote` screenshots |
| **F3** | Temperate and cold biomes with oak, large oak, birch, spruce, tall spruce and dark oak as code libraries; podzol, snow, coarse dirt | content | `worldmap` previews, density bands, `fly-bench` over dark forest, the owner's look |
| **F4** | Warm biomes: acacia, jungle, jungle bush, jungle giant, cherry | content | as F3, plus `fly-bench` over jungle |
| **F5** | Mangroves after water and mud: root programs (the mod's `RootsJoCode` idea) | `game_worldgen`, content | roots never replace terrain |
| **F6** | Blending (unchanged) | `game_content`, `game_worldgen` | as planned |
| **F7** | Mod worldgen fragments, now carrying code libraries; the grower documented for modders | `game_content`, `game_server` | a test mod adds a species with its own codes |
| **L1** | After items: drops by volume inside the felling transaction; leaves' `persistent` state; sapling items | `game_persistence`, `game_server`, content | no duplication across a crash mid-felling; `reviewer` pass |
| **L2** | Saplings: stage snapshots by due time, evaluated when observed, pastes through the budgeted queue | `game_persistence`, `game_server` | headless: catch-up is O(1) after a long unload; a blocked cell parks the stage; an unloaded neighbour parks growth |

## Decisions for the owner

| # | Decision | Options | Recommendation |
|---|---|---|---|
| 1 | Adopt branch trees | F2's parametric logs; Dynamic-Trees-style tree wood | Tree wood, replacing F2's kinds |
| 2 | Where a thick cell meets a thin one | D, own-radius arms (a collar step, tabulated); M, the min rule (narrowing, computed) | D, decided on side-by-side renders |
| 3 | Radius range | 1 to 8 on the 1/16 grid; a 1/32 grid | 1 to 8; no new grid |
| 4 | Tree wood versus building logs | radius 8 = the existing `<wood>_log`; a separate natural tree-wood block | A separate block per wood, not placeable, dropping logs |
| 5 | Giant trunks | 2×2 full cells; round shells later | 2×2 now |
| 6 | Trees of one wood touching | priority pruning at generation; accept entanglement; a 4-value colour property | Priority pruning, wood reach ≤ 10 |
| 7 | Collision | all branches collide; twigs (r ≤ 2) pass through; stepping up onto limbs | Radius 1 to 2 pass through, 3 and up collide, no step-up |
| 8 | Leaves on felling | same event by ownership stamps; budgeted decay queue | Same event |
| 9 | What one cut fells | everything beyond any cut (Dynamic Trees); only cuts at the base | Everything beyond any cut; 2×2 giants need four cuts |
| 10 | Felling time | instant; dig time by radius and tool | Instant until tools exist, then by radius |
| 11 | The fall | client cosmetic only; server damage | Cosmetic; damage later as a server-computed swept arc |
| 12 | Drops | Dynamic Trees' volume formula; per-block drops | Volume formula, in the felling transaction, when items exist |
| 13 | Growth | static trees only; stage snapshots of saplings; pulse simulation | Generated trees static; saplings by stage snapshots |
| 14 | Shade under thick limbs | none; per-state `sky_cap` | Defer |
| 15 | Order | felling after biomes; felling right after the oak migrates | Right after G2, before F3, to prove the invariant before twelve species are tuned |
| 16 | Library size | DT's 16 codes per size class × 7 classes × 4 rotations; fewer | Start at 8 per class and grow on the `worldmap` previews |
