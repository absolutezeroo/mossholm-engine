# Engine support for variable-thickness, 6-way connected branch blocks (Dynamic Trees style) in Mossholm

Scope: an engineering assessment of what Mossholm's voxel engine (`game_voxel`, `game_content`, `game_worldgen`, `game_server`, `game_protocol`, client mesher) would need for Dynamic Trees-like branch blocks, and a recommended design that fits the engine's existing rules (ADR 0029 cost model, ADR 0033 decision 4 "connections derived, never stored", ADR 0034 shapes, ADR 0022 appearance, ADR 0024 journal, ADR 0038 supports). Repository sources are cited by path relative to `D:/Developpment/voxel-mmo`; Dynamic Trees (DT) sources are its GitHub repository, branch `release/1.20.1` (`develop/1.20.1` for the two branch-block files). DT was read for ideas only, never as code to copy. Nothing was compiled. Numbers marked **(estimate)** are back-of-the-envelope calculations, not measurements.

## Q1. Thickness: block property or derived from neighbours; state counts; how it maps onto `ShapeVariant`; tabulated or computed variants

### Takeaway
Thickness has to be **stored**: a radius property of 7 values per wood (1..7 sixteenths of half-width), with radius 8 being the existing full `<wood>_log`. That is 7 states per wood and 56 ids for the 8 shipped woods, far inside the caps of 64 states and 16 properties per type. **Connections stay derived** through `variant_at`. Under DT's exact rule (arm radius = min(own, neighbour)), r = 1..7 has 446,963 distinct shapes. That cannot be tabulated: the shape tables use `u16` indexes (65,536 at most), and `CONNECTION_VARIANTS` is 16. Two designs fit:
- **(D) Recommended for phase 1:** 6-bit masks, with arms at the block's *own* radius. That gives 64 tabulated variants per radius, 448 shapes shared by every wood, and a reuse of the existing variant machinery with `CONNECTION_VARIANTS` generalised from 16 to 64.
- **(M) DT's min rule:** variants computed on read rather than tabulated. This is a new engine path.

### Cited Findings
- **DT stores the radius in the block state.** `IntegerProperty.create("radius", 1, MAX_RADIUS)`, with `MAX_RADIUS = 8`. Radius 8 is a full block: `getShape` returns `Shapes.block()` for it, and the shape cache "does not include radius == 8". — [DT BranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BranchBlock.java); [DT BasicBranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BasicBranchBlock.java)
- **DT derives connections when read and never stores them.** `getShape` builds `byte[7] radii`: the core is `radii[6] = radius`, and each side is `Math.min(getSideConnectionRadius(level, pos, radius, dir), radius)`. The comment reads "If adjacent block is not loaded assume there is no connection." — [DT BranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BranchBlock.java)
- **DT's shape is a core plus arms.** The core cube spans `0.5 ± r/16`. Each connected side gets a cube of the side radius, extended toward that face (`expandTowards`) and OR-merged into the shape. — [DT BranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BranchBlock.java)
- **DT's shape cache has `TOTAL_STATES = 446,963`**, the sum over core = 1..7 of (core+1)^6, indexed in mixed radix "each side radius is capped by the core radius (side <= core)". — [DT BranchShapeState.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/api/treedata/BranchShapeState.java)
- **Minecraft's comparable blocks store their connections.** Walls have `north/east/south/west` ∈ {none, low, tall}, plus `up` and `waterlogged`: 3^4 × 2 × 2 = 324 states (Java). Pointed dripstone stores `thickness` (5 values: tip_merge, tip, frustum, middle, base) and `vertical_direction`. — [Minecraft Wiki: Wall](https://minecraft.wiki/w/Wall); [Minecraft Wiki: Pointed Dripstone](https://minecraft.wiki/w/Pointed_Dripstone)
- **Mossholm caps types at 16 properties and 64 states**, counted with `checked_mul` before expansion. A property needs at least two values. — [crates/game_content/AGENTS.md](crates/game_content/AGENTS.md) ("Block properties")
- **Mossholm's rule for connections is "derived, never stored" (ADR 0033 decision 4).** A connected type has no connection property. Its shape is chosen when read from a mask, by one pure function that every consumer reads. — [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) (amendment of 2026-12-19); ADR 0034 decision 6 already anticipates "a 4- or 6-bit neighbour mask selects one of the precomputed unioned shapes".
- **Today `ShapeVariant` has two variants:** `Corner(Corner)` and `Connected(u8)`. `CONNECTION_FACES` holds the 4 horizontal faces, and `CONNECTION_VARIANTS = 16`. `connection_mask` reads 4 sides, or bit 0 below and bit 1 above for `connects_vertically` speleothems. — [crates/game_voxel/src/shape.rs](crates/game_voxel/src/shape.rs) lines 287-306; [crates/game_voxel/src/registry.rs](crates/game_voxel/src/registry.rs) `connection_mask` (lines 861-895)
- **Variants are tabulated per state** as `[[u16; 2]; CONNECTION_VARIANTS]` (collision and selection indexes), interned into `ShapeTables` after the type's corners. `collision_at` and `selection_at` return `&Shape` borrowed from the tables. — [crates/game_voxel/src/registry.rs](crates/game_voxel/src/registry.rs) lines 284-296, 806-821
- **Shape tables address at most 65,536 shapes** (`u16`, `TooManyShapes`). — [crates/game_voxel/src/registry/shapes.rs](crates/game_voxel/src/registry/shapes.rs) lines 54-57, 171-183
- **`MAX_BOXES_PER_SHAPE = 8`.** Boxes live on a 1/16 grid. A collision box may rise to 24 sixteenths; a selection box stays inside the cell. — [crates/game_voxel/src/shape.rs](crates/game_voxel/src/shape.rs) lines 20-25, 100-117
- **The snapshot's shape-table bound is computed from what the entries reference** ("every set's two, every corner and connected variant's two"), not from a fixed "ten per id plus two". A connected type therefore does not hit the old bound. — [crates/game_content/src/snapshot.rs](crates/game_content/src/snapshot.rs) lines 707-722; [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) "Snapshot" bullet
- **The packed vertex stores positions in sixteenths** (10 bits each, 0..=512). A finer grid than 1/16 would change the vertex format. — [docs/adr/0022-block-appearance.md](docs/adr/0022-block-appearance.md) packed-vertex amendment of 2026-12-21

### Inferences
- **Why 7 radius states, not 8 or 16.** On the 1/16 grid a box centred on the cell has even widths only: half-width r gives the box 8−r..8+r, so r = 1..8 means widths of 2, 4, ..., 16 sixteenths. Odd widths cannot be centred, so "radius 1..16 in sixteenths of width" is not representable without a 1/32 grid. That grid would change ADR 0034 (Box16), the collision conversion (exact at 128 units per 1/32) and the packed vertex (11 bits per axis). r = 8 is a full cube, which the shipped `<wood>_log` (with `axis`) already is: so **7 branch states per wood** (r = 1..7). The state budget leaves room for later properties:
  - a 2-value `natural` or `persistent` flag gives 14 states;
  - a 4-value "tree colour" (see Q2) gives 28;
  - colour plus `natural` gives 56, which still fits under 64.
  - For 8 woods, the 7-state design is 56 ids. The registry holds 65,536 ids.
- **Fully derived thickness (no property) cannot taper realistically.** A neighbour-only rule sees one cell away (the speleothems' reason for 3 parts: "a fourth part would need a cell two away, which no shape rule reads", ADR 0034 C7 amendment). Derived thickness could give at most ~3 classes, e.g. "next to a log or a stack below" = thick, middle, tip. That costs 1 state per wood but cannot taper over a limb of 5+ cells. Keep it only as a fallback, if the owner wants no stored radius.
- **Stored connections (Minecraft fence and wall style) do not fit.** 6 booleans × 7 radii = 448 states per wood, which exceeds the 64-state cap. It would also break ADR 0033 decision 4, and it would write neighbours on every edit (an extra `BlockChanged` per neighbour). Rejected.
- **The mapping onto `ShapeVariant` has two options:**
  - **(D) Tabulated, own-radius arms.** Use a 6-bit mask (bit order `Face::ALL`, or a fixed order of six faces). Every connected side gets an arm with the cell's own radius.
    - Each radius state has 64 variants. Geometry is identical across woods, so after deduplication by `ShapeTables` all woods share 7 × 64 = 448 shapes, collision equal to selection. That is well under 65,536.
    - This requires `CONNECTION_VARIANTS` to stop being a single constant 16. Make it a per-type count of 16 or 64, or always 64 with fences filling the first 16. That change touches `BlockTypeDef::connections`, `VariantAppearances = [BlockAppearance; 16]`, the snapshot layout and the content hash.
    - Box count: core + 6 arms = 7 ≤ 8 unmerged. Because every arm has the core's radius, arms along one axis fuse with the core into one through-box. Made disjoint with `Shape::union`, the result is at most 5 boxes (X box, Y box minus it in ≤2 pieces, Z box minus both in ≤2 pieces). **(estimate from the geometry)**
  - **(M) DT's min rule, computed.** Add `ShapeVariant::Branch { core: u8, arms: [u8; 6] }`, packed in 3 + 6×3 = 21 bits. The shape is computed by a pure function `branch_boxes(core, arms) -> ArrayVec<Box16, 7>`.
    - It cannot be tabulated: 446,963 combinations exceed the `u16` tables, and the snapshot would carry them all.
    - `collision_at` and `selection_at` return `&Shape` today. They would need an owned small shape (or an enum `ShapeRef { Table(&Shape), Inline([Box16; 7], u8) }`), and `Shape` itself is `Vec`-backed. Those are the main code costs.
    - Snapshot growth is just the per-state radius bytes, because nothing is tabulated.
- **Recommendation: D first, M as an upgrade only if the owner dislikes the look.**
  - D's visual difference: where a thinner child joins, the parent's arm toward it keeps the parent's radius for 8−r_p sixteenths, then the child starts. The parent's arm end shows a ring, like a real branch collar.
  - DT's min rule instead narrows at the parent's core.
  - D reuses everything that exists: tables, snapshot bound, `variant_at`, borrowed `&Shape` in game_sim collision, `RayCell::Boxes`, `push_boxes`.

### Gaps
- No primary source says how DT draws the arm-to-arm step visually beyond the baked model code, and no in-game screenshots were compared. The visual judgement between D and M is for the owner on side-by-side renders.
- The exact current number of ids in the shipped registry was not counted, because nothing was compiled. Headroom is obvious either way: 56 of 65,536.

## Q2. Connection thickness rule, distinct box sets, and the per-consumer shapes (collision, selection, support, light occlusion, cave culling)

### Takeaway
- **Connection rule.** A side connects when the neighbour is a branch of the same `connects` group (the wood's class), a full log of that group, or, for the downward face of a trunk-base branch only, a full face (soil).
- **Arm radius.** Under D it is the own radius: 448 box sets for all woods together. Under M it is min(own, neighbour): 446,963 box sets, computed.
- **Collision and selection:** the variant's boxes.
- **Support:** what every variant shares, i.e. the core's square on top and bottom, nothing on the sides.
- **Occlusion:** none for r < 8, so light, sky, AO and cave culling all see through branches. That is what fences do today, and it is acceptable.
- **No `requires_support`:** a tree's hold is non-local, so the felling event (Q6) handles detachment, not ADR 0038.

### Cited Findings
- **Mossholm's mask rule.** A side connects when the neighbour is known and either is a connected type of the same group, or offers a full face while the type accepts full faces. An unknown neighbour never connects. A placeholder offers full faces. — [crates/game_voxel/src/registry.rs](crates/game_voxel/src/registry.rs) lines 855-895; [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) amendment of 2026-12-19
- **A group names a material class, never a species.** Every wooden fence is in one group. — [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) amendment of 2026-12-19
- **DT's side radius is the neighbour's `getRadiusForConnection`,** which is `getRadius(state)` when `isSameTree(state)` and 0 otherwise, then clamped to the core radius. — [DT BasicBranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BasicBranchBlock.java); [DT BranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BranchBlock.java)
- **A connected state offers what every variant shares and occludes nothing:** a fence offers its post, a smooth wall nothing on its top. Corners and connected variants likewise "offer what every variant shares" (ADR 0038 relies on it). — [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md); [docs/adr/0038-...md](docs/adr/0038-lost-support-checks-are-rebuilt-when-chunks-load.md) "Why it suffices"
- **Occlusion is full faces only;** partial-face occlusion masks are deferred. — [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) "Open points"
- **Light rule.** Light crosses a shared face unless either cell occludes it. A sky blocker is a cell hiding its top or bottom face. Leaves use `sky_cap`. — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) ("Light", "Light through leaves"); `crates/game_voxel/src/light/sky.rs` `is_sky_blocker`
- **Cave culling:** a cell blocks sight only when it hides all six faces. — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) ("Face connectivity")
- **Step-up** (ADR 0008 amendment of 2026-12-19): 9/16 of a block, and never over a connected block. — `docs/adr/0008-*.md` lines 78-93
- **ADR 0038's guarantee rests on "a break only writes air, air supports nothing, a cell's offered support depends on that cell alone",** and its rebuild is break-only. — [docs/adr/0038-...md](docs/adr/0038-lost-support-checks-are-rebuilt-when-chunks-load.md)
- **DT trees span separate trees with `isSameTree`** (by family), so two trees of the same family can touch. — [DT BasicBranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BasicBranchBlock.java)

### Inferences
- **Distinct box sets:**
  - Under D: 7 radii × 64 masks = 448 for all woods. Many fold: mask 0 is just the core, and opposite pairs merge into one through-box.
  - Under M: Σ_{r=1..7} (r+1)^6 = 446,963. That figure matches DT's own `TOTAL_STATES` exactly, because DT's r = 1..7 is the same range.
  - A middle option, arms with 2 levels per side ({own, the neighbour's if thinner}), still needs the neighbour's radius and does not reduce to a 64-entry table. Not worth it.
- **Group for branches.** Connecting to *any* wood of the class (the fence rule) would join an oak limb to a birch limb that touches it, so a wood's branches should use a per-wood group. Even with a per-wood group, **two trees of one species whose limbs touch become one connected component.** Three ways out:
  1. Accept it. Felling (Q6) then leaves a cut tree standing when it is entangled with a neighbour's grounded wood: realistic, but surprising.
  2. Make the generator keep limbs of different trees at least one cell apart. This conflicts with the commutative-max paste (`features.rs` writes per cell with no cross-tree test).
  3. Add a 2-bit "tree colour" property chosen by the anchor's grid cell parity in x and z (4 colours: neighbours on the 8-cell grid, diagonals included, then never share one), and connect only on the same colour. That makes 28 states per wood.

  This is an **owner decision.** Option 1 is the cheapest.
- **Connection to logs.** A branch connects to a full `<wood>_log` of its wood like a fence to a full face, but restricted to the wood's group. Logs need no change: they stay full cubes, and only the branch side reads them.
- **Base of a trunk branch.** Allow a downward arm into any full face (soil), so a thin sapling-like trunk does not float with its core 8−r above the ground. Use a per-type flag, like `connects_full_faces` but for the down face only.
- **Leaves:** no connection. DT keeps radius-1 sleeves toward leaves uncull'd because leaves are transparent, which is a mesh detail, not a connection.
- **Collision.** The variant's boxes, so players can stand and walk on limbs: a r = 2 limb is 4/16 wide and supports the player AABB, since the collision sweep is exact integers.
  - Step-up already excludes "connected blocks". Whether branches count as connected for step-up is an owner decision: climbable trees, or not.
  - **Owner decision:** do twigs (r ≤ 2) collide? Non-colliding twigs make walking through a canopy edge smooth and cost nothing.
- **Selection:** the same boxes. The aiming ray already handles `RayCell::Boxes` with several boxes per cell.
- **Support offered:** the core's r-square footprint on ±Y (common to all variants, because the core is in every variant), none on the sides.
  - A torch "needing a full face" cannot go on a limb. A snow layer needing `area` could, if its needed area fits.
  - r = 8 is a log and offers everything.
- **Support needed: none.** `requires_support` names one face, but a horizontal limb is held sideways by its parent. A real hold is the connectivity to the ground, which is non-local and must not be judged per cell (ADR 0038's per-cell closure would cascade one tick at a time through `block_updates_per_tick = 256`, each cell a separate `BlockChanged`; `crates/game_server/src/edit/updates.rs` line 31).
  - Leaves needing a branch is leaf decay. The forests plan (F8) already puts it on felling events through the budgeted update queue, with decay radius N = 6 (`docs/specs/forests.md`).
- **Light, sky, AO.** With `occludes = 0`, a branch cell passes block light and sky light like air. The sky falls through a r = 7 limb, so there is no shadow under thick limbs. AO is only darkened by cells occluding all six faces, so branches never darken the ground's AO.
  - If shadows under thick limbs matter, the existing `sky_cap` per type is the knob: an 11-14 cap for the thick radii only. That needs `sky_cap` per state rather than per type, a small extension. **Owner decision; defer.**
- **Cave culling:** branches are see-through, which is correct and costs nothing.

### Gaps
- Whether DT's twigs collide was not checked: no `getCollisionShape` override is in `BranchBlock.java`, so the shape is probably shared, but this is unverified.
- How players experience walking on 2/16-4/16 wide limbs with Mossholm's movement (prediction, ground snap) is not measured. It needs a headless movement test once shapes exist.

## Q3. Trunks thicker than one block

### Takeaway
Do not port DT's trunk shell. In Mossholm a shell cell would need a radius of 9..24 and 8 directions (128 states, over the 64 cap). Its diagonal cells would have to read a cell two away, which no shape rule does. Thick trunks should be **multi-block full logs** (1×1, the 2×2 already planned for dark oak and jungle giants, later 3×3 or plus-shaped), with branch blocks starting from them. Worldgen bounds are unchanged; a 2×2 trunk is already in F2's scope.

### Cited Findings
- **DT's thick branches** go up to `MAX_RADIUS_THICK = 24` through a second "radius" property 1..24. For radius > 8, `updateTrunkShells` places up to 8 `TrunkShellBlock`s in the 8 horizontal and diagonal surrounding positions. If one is blocked, the radius is clamped. — [DT ThickBranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/ThickBranchBlock.java)
- **For radius above `MAX_RADIUS` (24),** DT's thick shape is one centred box of full height, `0.5 ± r/16`, so it extends beyond the cell. — [DT ThickBranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/ThickBranchBlock.java)
- **DT's shell block:**
  - It holds a `CORE_DIR` (`Surround` enum) and `WATERLOGGED`.
  - Its shape delegates to the core's bounds, offset.
  - It renders `INVISIBLE` with `noOcclusion()`.
  - When the core is invalid (radius ≤ 8 or missing), a scheduled tick removes it, or turns it to water when it was waterlogged.
  - Neighbour changes schedule that check.
  — [DT TrunkShellBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/TrunkShellBlock.java)
- **On the falling-tree client, DT removes shell blocks** around branches of radius > 8 (`cleanupShellBlocks`). — [DT FallingTreeEntity.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/entity/FallingTreeEntity.java)
- **Mossholm's forests plan already decides 2×2 trunks.** "Giants with a 2×2 trunk: dark oak and the jungle giant now". F2 lists `straight` width 2 with "a 2×2 trunk across x = 31/32" as a test. — [docs/specs/forests.md](docs/specs/forests.md)
- **A Mossholm selection box stays inside its cell,** and a collision box may rise only upward, to 24. — [crates/game_voxel/src/shape.rs](crates/game_voxel/src/shape.rs) lines 100-117
- **Mossholm rule:** "a fourth part would need a cell two away, which no shape rule reads". — [docs/adr/0034-...md](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) C7 amendment
- **Feature bounds:** reach ≤ `MAX_FEATURE_REACH` (32), highest offset < `MAX_FEATURE_HEIGHT` (32), per-biome work ≤ `MAX_FEATURE_CELLS` (65,536). The 3×3 chunk-column view is exact for a 32-block reach. — [crates/game_content/AGENTS.md](crates/game_content/AGENTS.md) ("Features"); [crates/game_worldgen/AGENTS.md](crates/game_worldgen/AGENTS.md) ("Features"); [crates/game_worldgen/src/features.rs](crates/game_worldgen/src/features.rs) module doc

### Inferences
- **Option A (recommended): multi-block log trunks plus branch limbs.**
  - The trunk cells are full `<wood>_log` (axis y). They greedy-mesh, occlude, cast sky shadows (`is_sky_blocker`), support anything and darken AO.
  - Limbs leave the trunk as branch blocks connecting to the log's full face.
  - No new block kind, and no shell.
  - Felling floods logs and branches alike (same wood group).
  - Visual: a square 2×2 trunk, consistent with the voxel style.
- **Option B: a Mossholm shell.** Each shell cell stores the in-cell part of a thick core box.
  - A core of radius R in 9..24 seen from a face-adjacent cell is one box of width 2R−16 in the direction of the core. A diagonal cell is one corner box.
  - The shell can only derive R from a face neighbour. For diagonal cells the core is 2 faces away, so R must be stored: 8 directions × 16 radii = 128 states, which needs splitting over types.
  - The core itself would be a full cube for R ≥ 8, since it fills its cell.
  - Cost: two new kinds, a stored redundant radius that must stay in sync with the core on edits, and removal rules. Not recommended before an owner request for round giant trunks.
- **Option C: a beveled full block** (log with corner notches as a connected variant): rounded-looking 1×1 trunks. Possible later with the D machinery (a variant by horizontal mask), but out of scope.
- **Worldgen.** Logs and branches go through the same `Features::cells` → `paste` path (writing block ids per cell). Connections are derived, so the generator writes only radius-state ids.
  - The merge key needs a class order: log > branch > leaves. Inside the branch class, use radius, then the tree hash, so a commutative max keeps the thicker limb.
  - Bounds: a 2×2 or 3×3 trunk plus limbs stays within 32 reach and 32 height. `cells_bound` must count branch cells.
  - `tests/supports.rs` is unaffected, because branches need no support.

### Gaps
- No source compared the play-feel of DT's round thick trunks with square multi-log trunks. This is an art-direction decision for the owner.

## Q4. Meshing cost: boxes per cell, faces per tree, greedy interaction, bark mapping, GPU cost of a forest

### Takeaway
- **Quads per wood cell:** a branch cell costs about 4-9 quads after two small culling rules (straight run 4, tip 5, junction ~9). A log column costs ~4 quads for the whole column after greedy merging.
- **Per tree:** branch trees roughly double a tree's quads, because leaves still dominate **(estimate)**.
- **Forest worst case:** a forest of such trees everywhere at view distance 32 could approach the whole current terrain vertex budget **(estimate)**. Limit twig counts in species data and gate on `fly-bench` and `MESH_SIZE_GOLDEN`.
- **Bark:** horizontal limbs need a per-box axis look (an ADR 0022 amendment), or the bark grain runs across them.

### Cited Findings
- **`push_boxes`** draws each selection box with 6 faces.
  - A box face on the cell boundary is hidden only when the neighbour occludes the face it touches (`hidden_faces`, full faces only).
  - Faces inside the cell are always drawn.
  - Faces between two boxes of one shape are not culled (overdraw).
  - No AO, and flat light from its own cell.
  - UVs come from where each texture axis enters the cell.
  — [crates/game_voxel/src/mesher.rs](crates/game_voxel/src/mesher.rs) lines 497-642
- **`drawn_as_boxes`:** any block whose selection is not the full cell, and "the greedy mesher never merges them". — [crates/game_voxel/src/mesher.rs](crates/game_voxel/src/mesher.rs) lines 497-502
- **`covers_from_behind`** already hides a face inside a mixed cell when the partner's box covers it exactly from the other side. — [crates/game_voxel/src/mesher.rs](crates/game_voxel/src/mesher.rs) lines 644-656
- **DT's baked model:**
  - It prebakes cores (per axis, radius 1-8), sleeves (6 directions × radius 1-7) and ring caps.
  - Sleeves omit the face toward the core.
  - A core face is skipped where the neighbour has the same radius.
  - The ring texture goes on the free end of a terminating branch.
  - Sleeve sides take bark UVs across the diameter.
  - There is about 6 core quads + 4 per sleeve.
  — [DT BasicBranchBlockBakedModel.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/models/baked/BasicBranchBlockBakedModel.java)
- **The packed vertex is 12 bytes** (`Uint32x3`), and indices stay `u32`. At view distance 32 a world keeps 25-50 million terrain vertices. — [docs/adr/0022-block-appearance.md](docs/adr/0022-block-appearance.md) packed-vertex amendment
- **Leaf culling:** a closed 32 × 32 × 8 canopy draws 6,144 faces, down from 49,152. — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) ("Leaves cull their own kind"); [docs/ROADMAP.md](docs/ROADMAP.md) Forests row
- **Per-variant appearances exist (16 by the vertical mask, per state)** for speleothem parts, chosen with the variant in `push_boxes`. — [docs/adr/0022-block-appearance.md](docs/adr/0022-block-appearance.md) amendment "a speleothem's parts each have their own textures"
- **Mesh sizes are pinned** (`MESH_SIZE_GOLDEN`): "a change of the GPU's load per chunk is intended … or a regression". The perf gate is run by hand after touching meshing. — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) ("Greedy meshing"); [AGENTS.md](AGENTS.md) commands table
- **The shipped oak placement:** one candidate per 8-block cell, chance 0.6 under a grove noise. — [docs/ROADMAP.md](docs/ROADMAP.md) W5 row (T7)

### Inferences
- **Two culling rules a branch path should add.** Both are cheap and generalise ADR 0034's deferred partial occlusion:
  1. Inside the cell, do not draw an arm's face that lies against the core, and draw the core face fully only where the arm is thinner. Under D, same-radius arms fuse with the core, so this is mostly automatic.
  2. On the cell boundary, hide a box face when the neighbour cell's variant has a box face on the same plane covering it. This is `covers_from_behind` across cells, reading the neighbour's variant from the padded sample. It costs ≤ 6 extra `variant_at` per branch cell. It also helps fences: rails meeting rails.
- **Quads per branch cell under D, with both rules (estimate from the geometry):**
  - Straight run (one through-box, both ends hidden against same-radius neighbours): **4**.
  - Tip (one connection; core and arm fuse into one box; the boundary end hidden; the free end drawn): **5**.
  - Junction of a through-run with one thinner child: through-box 4 + child stub 4 sides + the stub's end ring 1 = **9**.
  - Without rule 2, every boundary end between branch cells is drawn twice, about +2 quads per cell.
  - DT: about 6 core + 4 per sleeve, so ~10 for a straight run without its same-radius culling.
- **Log comparison.** A 1×1 log column of height h is 4 side quads merged by greedy when light and AO agree along it; often more, because light corners must be equal to merge. Branch cells never merge, which is inherent to `drawn_as_boxes`.
- **Per tree (estimate).**
  - A DT-like medium oak with 6 trunk logs and ~40 branch cells averages ~6 quads per branch cell, so ~240 wood quads, against ~4-20 for today's straight-trunk oak.
  - A crown of ~150 leaves after hull-plus-one-layer culling is roughly 300-600 faces.
  - So branches add ~40-80 % to a tree's quads.
  - At 72 bytes per quad (4 × 12 B vertices + 6 × 4 B indices), ~240 quads is ~17 KB of GPU memory per tree.
- **Forest worst case (estimate).**
  - The shipped grove density is up to 16 candidates per chunk column × 0.6, about 10 trees.
  - That is ~2,400 extra quads ≈ 170 KB per forest chunk column.
  - At view distance 32 (65 × 65 = 4,225 columns), if *every* column were forest, that is ~10 M extra quads ≈ 40 M vertices. That equals today's entire 25-50 M terrain vertices, so it is a real risk.
  - Mitigations, as data first:
    - a per-species cap on branch cells;
    - no twigs (r = 1) inside the leaf volume, where they are hidden by cutout leaves anyway, so draw them only where they emerge;
    - `u16` indices (already listed as a possible next step);
    - a future distance LOD that draws far branch cells as their core box only.
  - Measure with `fly-bench` over a forest, plus `MESH_SIZE_GOLDEN` on a forest fixture, before shipping.
- **Mesher CPU.** Each branch cell adds one `variant_at` (6 neighbour reads, plus 6 more for rule 2) and ≤ 5 boxes. That is negligible next to the 0.36-1.76 ms per mesh job quoted in `game_voxel/AGENTS.md`, though unmeasured for branch-dense chunks.
- **Bark mapping.**
  - With today's UV rule a thin box shows the centre strip of each face's texture. On side faces that is the centre of the bark, which is fine. On end faces it is the centre of the log top, i.e. the rings, which DT also uses on terminating ends.
  - Problem: horizontal arms. A box along X shows the log *side* texture with its grain vertical, across the limb.
  - Fix: an appearance per box axis. Each box takes the wood's log look turned for its long axis (the look of `<wood>_log[axis=x|y|z]`). The core takes the axis of its through-run, or y.
  - That is one new rule in `push_boxes` ("a branch box's look by its axis") and an ADR 0022 amendment. It is per state and per box, not per vertex, so the packed vertex is unchanged.
  - With 32 px textures, a r = 1 limb (2/16 wide) shows 4 texels across, which is legible.
- **Greedy and the unit-face proof.** Branch cells take the existing boxed path, so the `unit_faces` proof (greedy equals naive) is unaffected as long as both meshers call the same branch emitter, which `push_boxes` is.

### Gaps
- No measurement exists. All face counts above are geometric estimates.
- DT's real distribution of branch cells per tree (mean, p95) was not found in a source. A census of a DT-like generator in `worldmap` would settle it.
- The GPU cost of cutout overdraw from branches inside canopies is unmeasured.

## Q5. Network and storage cost: palettes, compressed chunk size, registry snapshot, content hash

### Takeaway
- **Chunk wire bytes: unchanged.** Connections are derived, so chunks carry only radius-state ids, nothing per connection.
- **Palette width.** A single-species forest chunk adds ~7 palette entries, which can push a chunk past 16 distinct ids, from 4- to 8-bit indices in memory (+16 KiB per such chunk) **(estimate)**. Compressed size should grow modestly **(estimate; measure with `worldmap --census`)**.
- **Snapshot:** D adds ~25 KB uncompressed for 8 woods **(estimate)**, a few KB compressed. M adds a few dozen bytes per wood.
- **Content hash:** either needs a `CONTENT_HASH_VERSION` bump and a protocol bump (snapshot layout).

### Cited Findings
- **Storage:** Uniform → Paletted with 1/2/4/8-bit indices → Direct above 256 distinct blocks (`MAX_PALETTE = 256`). `compact()` picks the minimal width. — [crates/game_voxel/src/chunk/storage.rs](crates/game_voxel/src/chunk/storage.rs) lines 3, 29-39
- **Wire and disk chunks are zstd level 1 over `encode`;** `MAX_ENCODED_CHUNK_LEN` is 65,538. — [crates/game_voxel/src/chunk/codec.rs](crates/game_voxel/src/chunk/codec.rs) line 30; [crates/game_voxel/src/chunk/compression.rs](crates/game_voxel/src/chunk/compression.rs) line 19
- **Census reference points:** 69 compressed bytes per chunk without caves; 214-246 with caves; mixed-chunk p95 about 1-1.3 KB. — [docs/ROADMAP.md](docs/ROADMAP.md) Caves row; [crates/game_worldgen/AGENTS.md](crates/game_worldgen/AGENTS.md)
- **For comparison, Minecraft's block paletted container** uses indirect palettes of 4-8 bits per entry and direct at 15 bits for vanilla (more when mods add states, up to 31). — [Minecraft Wiki: Chunk format (protocol)](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- **The snapshot payload is the hashed preimage, zstd-compressed.**
  - Types carry per-state shape sets.
  - Connected variants are carried "after the corners, with the full-faces byte".
  - The shape-table bound is computed from referenced shapes.
  - The caps are 4 MiB uncompressed and 4 MiB compressed.
  - A layout change is a protocol bump (`cargo xtask protocol-check`).
  — [crates/game_content/AGENTS.md](crates/game_content/AGENTS.md) ("Registry snapshot", "Content hash"); [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md) (`MAX_SNAPSHOT_LEN`)
- **Each connected state stores `[[u16; 2]; CONNECTION_VARIANTS]` indexes.** — [crates/game_voxel/src/registry.rs](crates/game_voxel/src/registry.rs) lines 284-296; [crates/game_content/src/snapshot.rs](crates/game_content/src/snapshot.rs) lines 463-480
- **`BlockChanged { pos, block, revision }` carries only an id.** The client resolves it against its registry. — [crates/game_protocol/src/world.rs](crates/game_protocol/src/world.rs) lines 47-55

### Inferences
- **Palette arithmetic (estimate).**
  - A temperate forest surface chunk today holds roughly air, grass block, dirt, stone, a log (mostly `axis=y`, sometimes x and z: 1-3 ids), leaves, and maybe flowers or coarse dirt: ~6-10 distinct ids, so 4-bit indices.
  - Adding 7 radius states of one wood gives 13-17. Two species give ~20-24, which crosses 16 and makes the in-memory index array 8 bits.
  - The 4-colour option multiplies the branch ids by 4, to 28 per wood, and almost certainly forces 8 bits. The `natural` flag doubles them again. This is a reason to avoid colours unless needed.
- **Memory.** A 32³ chunk's index array is 16 KiB at 4 bits and 32 KiB at 8 bits (32,768 entries). That is +16 KiB per crossing chunk on the server and client (estimate). It only matters at scale: at 4,225 forest columns × ~1-2 crossing chunks per column, it is tens of MB.
- **Compressed size.** zstd sees the radius ids as extra symbols along limb paths. Limbs are sparse (≪ 1 % of a chunk's cells), so the expected growth is tens to low hundreds of bytes per forest chunk **(estimate; to be measured with `worldmap --census` on a branch-tree preview, as was done for caves)**.
- **Snapshot under D (estimate).**
  - 448 shapes × ~3-5 boxes × 6 bytes ≈ 8-13 KB, shared by all woods.
  - Per state, 64 masks × 2 indexes × 2 bytes = 256 B; 7 states × 8 woods = 14.3 KB.
  - Plus types and radius bytes, so ~25 KB uncompressed, a few KB compressed.
  - The 4 MiB cap is far away.
- **Snapshot under M:** one radius byte per state, a group and the component's flags. About 10 bytes per state, ~0.6 KB for 8 woods.
- **Content hash.** Either way the type gains new hashed data: the branch component, the per-state radius, and under D the 64-variant table. So `CONTENT_HASH_VERSION` goes up by one and the preimage golden moves, which `protocol-check` flags as a protocol bump.
  - `ShapeVariant` itself never goes on the wire, because it is derived.
- **Client prediction:** the divergence window is the same as for fences. A neighbour chunk not yet received makes a missing arm until it arrives (ADR 0034 "Known divergence window").

### Gaps
- No census of branch-tree chunks exists. The compressed-size numbers are unmeasured.
- Today's exact palette composition of a forest chunk was not sampled; that needs a `worldmap --census` run, which requires a build.

## Q6. Felling as an event: finding the tree, one journaled edit, what the server sends, ADR 0029 fit, client animation

### Takeaway
Felling should be **one server event per player action**, bounded and fitting ADR 0029 (no polling, no random ticks):
1. Remove the cut cell.
2. Flood through connected wood (same wood group, at most ~4,096 cells inside a 65 × 65 × 64 box) from each of its neighbours. Every component that reaches no grounded cell falls; an unknown or unloaded cell counts as grounded.
3. Remove leaves orphaned within N = 6 in the same tick, or hand them to F8's budgeted decay.
4. Write everything as one tick's journal entries, together with the drops' item operations (INV-24).
5. Send one new `TreeFelled` message followed by per-chunk bulk block changes; the client animates a transient copy.

The protocol and persistence changes need an ADR, a `PROTOCOL_VERSION` bump and a `reviewer` pass.

### Cited Findings
- **DT's `destroyBranchFromNode` runs several analyses from the cut:** species and root direction, a connection map (`StateNode`), volume, and `DestroyerNode` removing branches. Leaves are removed by `destroyLeaves` within the endpoints and leaf bounds. It returns `BranchDestructionData`. — [DT BranchBlock.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/develop/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/block/branch/BranchBlock.java)
- **`BranchDestructionData` packing:**
  - Per branch: one int with radius (5 bits) and a relative position (8 bits per axis, +64 offset).
  - One int of 6 × 5-bit connection radii.
  - One block-index int.
  - Leaves and end points are packed positions.
  - Bounds are ±64 per axis; positions outside are skipped.
  - Written as NBT int arrays.
  — [DT BranchDestructionData.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/util/BranchDestructionData.java)
- **DT's `FallingTreeEntity`** syncs one `CompoundTag` (the destruction data plus species, volume and flags) through entity data. Its comment gives the client "20 ticks to receive it's data from the server". There is no explicit size limit. Wood drops spawn at the cut and leaf drops at their positions when the entity dies. — [DT FallingTreeEntity.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/entity/FallingTreeEntity.java)
- **DT's fall-over animation:**
  - The pivot is at the cut, offset by the base radius toward the fall.
  - Angular speed grows by `0.2 / height` per tick while grounded.
  - The trunk is sampled as ≤ 24 segment cubes for collision after tick 10.
  - It bounces with elasticity and ends at ≥ 160°, when landed (|speed| < 0.02), or after `120 + trunkHeight` ticks.
  - Entity damage = volume × |fallSpeed| × 3, only before the first bounce.
  — [DT FalloverAnimationHandler.java](https://raw.githubusercontent.com/DynamicTreesTeam/DynamicTrees/release/1.20.1/src/main/java/com/ferreusveritas/dynamictrees/entity/animation/FalloverAnimationHandler.java)
- **ADR 0029 cost model:** cost follows player activity; no sweeps or random ticks; block updates come from events; bandwidth per player is budgeted. — [docs/adr/0029-...md](docs/adr/0029-realistic-survival-sandbox-on-large-servers.md)
- **ADR 0024 journal:**
  - Each tick's journal is committed by a single writer in one `BEGIN IMMEDIATE` transaction.
  - Chunk edits that grant or consume items travel in the same transaction as the item operation (INV-24).
  - Rows are `chunk_edits(world_tick, chunk, local, old_block, new_block)`.
  - An expectation failure halts item operations.
  — [docs/adr/0024-inventory-persistence-ordered-journal.md](docs/adr/0024-inventory-persistence-ordered-journal.md)
- **Server caps:** `DEFAULT_BLOCK_UPDATES_PER_TICK = 256`; `DEFAULT_MAX_MODIFIED_CHUNKS = 4096` (ceiling 16,384); `DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT = 1024`. — `crates/game_server/src/edit/updates.rs` line 31; `crates/game_server/src/world/unload.rs` lines 57-63
- **Wire:**
  - One reliable ordered `World` channel carries chunk data, unloads, `BlockChanged` (each bumping its chunk's revision by exactly 1, "a gap is a bug"), `CellChanged` and `SkyChanged`.
  - Variants are appended at the end only, with a `PROTOCOL_VERSION` bump (now 14).
  — [crates/game_protocol/src/world.rs](crates/game_protocol/src/world.rs); `crates/game_protocol/src/lib.rs` line 52; [AGENTS.md](AGENTS.md) invariant 6
- **The forests plan's F8** already plans "decay by felling events on the update queue", with a headless test that "a felled tree's leaves go within budget, a neighbour's and player-placed leaves stay, an unloaded neighbour parks the growth". — [docs/specs/forests.md](docs/specs/forests.md); [docs/ROADMAP.md](docs/ROADMAP.md) Forests row
- **ADR 0038 "Three answers":** unknown never breaks; a cell waits for its neighbour. — [docs/adr/0038-...md](docs/adr/0038-lost-support-checks-are-rebuilt-when-chunks-load.md)

### Inferences
- **Finding what falls (server, in the tick, bounded).**
  1. Remove the cut cell.
  2. For each of its ≤ 6 wood neighbours, BFS through cells that `connection_mask` says connect (same wood group: branch-branch, branch-log, log-log of one wood), stopping at a cap.
  3. A component is **grounded** when it contains a wood cell whose downward neighbour is a non-wood full face (soil or rock), or when it touches an unknown or unloaded cell. The latter is conservative and mirrors ADR 0038's "unknown never breaks".
  4. Ungrounded components fall.
  - Bounds: species validation already bounds a natural tree (reach 32, height < 32, `cells_bound`). A server cap of e.g. 4,096 wood cells, inside a 65 × 65 × 64 box around the cut, keeps a pathological player-built "tree" from costing more. Over the cap, refuse the fall: the cut cell alone breaks.
  - Cost (estimate): ≤ a few hundred cells × 6 lookups, so tens of µs. A tree's box spans ≤ 3 × 3 chunk columns × 2-3 layers, i.e. ≤ 27 chunks, all normally loaded around the player.
- **Ground rule versus ADR 0038.** Felling is break-only, so it keeps ADR 0038's closure argument intact. Branches declare no `requires_support`, so the support scan never sees them.
- **Leaves.**
  - Option A, same event: remove leaves inside the fallen tree's crown box whose distance to the remaining wood exceeds N = 6. Computing that distance means a BFS from remaining wood capped at N steps. A crown is ~100-2,000 leaves, so < 1 ms **(estimate)**.
  - Option B: F8's budgeted decay queue (`block_updates_per_tick`).
  - Choice: A makes the animation carry its leaves in one message; B spreads cost but leaves a floating crown for a few ticks. **Owner decision.** A is closer to DT, where leaves go with the tree.
- **Persistence (ADR 0024).** One tick's journal holds a `chunk_edits` row per removed cell, e.g. ~50 wood + ~300 leaves ≈ 350 rows, plus the `ItemOp`s granting logs and sticks (drops to inventory, or dropped-item entities when those exist). All of it goes in the same transaction (INV-24), committed by the writer off the tick.
  - **Atomicity rule: all or nothing.** If the modified-chunk cap (global or per client) cannot admit every chunk the tree spans (≤ ~8), refuse the whole felling up front, so a half-removed tree never exists.
  - A writer at ~µs per insert makes this a few ms off the tick **(estimate)**.
- **What the server sends.** Today it would be ~350 `BlockChanged` messages, each with a variant tag, a `BlockPos` as 3 zigzag varints, an id varint and a revision varint: ~10-15 B each, so ~4-5 KB per client in view **(estimate)**. With 100 players nearby that is a ~0.5 MB burst.
  - Recommended new `World` variants, appended at the end:
    1. `TreeFelled { cut: BlockPos, toward: Face (or a heading byte), seed: u32 }`, ~10-15 B. It is sent **before** the edits on the same ordered channel, so the client snapshots the cells first.
    2. `BlocksChanged { pos: ChunkPos, revision, cells: Vec<(u16 local index, BlockId)> }`, one per chunk with the revision bumped once per message: ~3-4 B per cell, about 1.2-1.4 KB for 350 cells before any transport compression **(estimate)**. It is useful beyond trees: explosions, removals.
  - The client derives the falling set from the cells the following `BlocksChanged` turn to air, marked with the felling. No geometry travels: the client already holds the blocks, their radii and, being derived, their connections.
  - Decoding must bound `cells` (≤ 32,768 per chunk, the decoder's cap) and validate local indices: no `[i]` on network data (INV, `game_protocol` rules). The server must rate-limit felling as any break intent.
  - All of this is a semantic change on a channel: **an ADR**, a `PROTOCOL_VERSION` bump, a changelog entry, goldens, and a `reviewer` pass.
- **Client animation (purely cosmetic; the server state is final at once).**
  1. Before applying the edits, copy the falling cells into a small padded sample, with non-tree cells as air.
  2. Mesh it with the same mesher: one sample of ≤ 65 × 64 × 65 bounded by the tree box, a cost comparable to one chunk mesh job (0.36-1.76 ms, `game_voxel/AGENTS.md`).
  3. Spawn a transient entity rotating about the cut pivot, offset by the base radius toward `toward` as DT does. Use angular acceleration ∝ 1 / height, end at ~90° or on hitting terrain (a few ray checks against the client's chunks), then fade or despawn.
  - No server simulation of the fall, so it costs zero per tick (ADR 0029).
  - Drops are granted at once by the journal, not at the landing.
  - Light: the transient mesh takes the cut cell's light, flat.
  - If falling trees ever damage players, the server can compute the arc once at the event (a swept line segment over the known rotation) instead of ticking an entity. That is a later gameplay decision.

### Gaps
- No source was read for Minecraft's "update section blocks" multi-block packet. The bulk-message comparison is an inference.
- The real transport overhead of lightyear for a ~1.4 KB ordered message, and whether lightyear compresses messages, was not checked.
- DT's `AnimationConstants` (gravity, elasticity values) were not read.

## Q7. Recommended design, phases, and the decisions the owner must make

### Takeaway
Store a 7-value radius per wood and keep logs as radius 8. Derive a 6-bit connection mask (D: arms at own radius, 64 tabulated variants per radius), with per-box axis bark looks and cross-cell box-face culling. Build thick trunks from multi-block logs, with no shells. Give branches no support rule, and make felling one bounded server event with new `TreeFelled` and `BlocksChanged` messages. Ship it in phases, each with its measurement.

### Cited Findings
- **Large undertakings** start with research, then a plan in a `SPEC.md` or PR, then crate-by-crate work. A new channel or semantics change requires an ADR. — [CLAUDE.md](CLAUDE.md); [AGENTS.md](AGENTS.md)
- **"Decided means no choice":** once the owner picks a look, the other options are removed. Tooling and measurements ship with each feature. — `C:/Users/Ctuto/.claude/projects/D--Developpment-voxel-mmo/memory/MEMORY.md` index (owner memory)
- **Forests stages F2 (shape kinds incl. `limbs`, `stubs`) and F8 (decay, saplings after items) already exist.** — [docs/specs/forests.md](docs/specs/forests.md)
- **Every meshing change keeps the greedy = naive proof and pins `MESH_SIZE_GOLDEN`;** `cargo xtask perf gate` after touching meshing. — [crates/game_voxel/AGENTS.md](crates/game_voxel/AGENTS.md); [AGENTS.md](AGENTS.md)

### Inferences
**Phases** (each one PR-sized where possible):
1. **P0. Decisions and ADRs.**
   - ADR 0034 amendment: 6-face connection masks, 64 variants, `branch` component, branch connection rules, no support needed.
   - ADR 0022 amendment: per-box axis looks for branches.
   - A new ADR for felling: event, bulk message, ordering, atomicity.
2. **P1. `game_voxel`.**
   - Generalise `CONNECTION_VARIANTS` to a per-type count (16 or 64), with six-face masks in `connection_mask`, which already has the per-type faces switch used for speleothems.
   - Add branch radius per state in `BlockTypeDef`, and the connection rules (same group; full face below only; logs of the group).
   - Tests:
     - proptest that each variant's boxes equal the brute-force union of core plus arms on the 16³ grid;
     - two touching cells' arms meet exactly on their shared face;
     - ≤ 5 boxes;
     - unknown neighbours never connect.
3. **P2. `game_content`.**
   - Add a `branch(radius: "radius", group: "ns:wood_x", ...)` component: compile the 64 variants per state, carry them in the snapshot and hash, add them to the content report.
   - Add generated branch blocks per wood, through block families or hand-written files.
   - `CONTENT_HASH_VERSION` + 1, protocol bump.
4. **P3. Mesher.**
   - The branch draw path: cross-cell face culling (rule 2) and per-box axis looks.
   - Pin `MESH_SIZE_GOLDEN` on a forest fixture, add a bench, run `perf gate`.
5. **P4. Simulation.**
   - Collision and aim already read `variant_at`. Decide twig collision and the step-up exclusion.
   - Add a headless movement test of walking along a r = 2 limb.
6. **P5. Worldgen.**
   - A `limbs` shape kind (F2) writing radius states.
   - A merge key with class order log > branch > leaves, then radius, then hash.
   - `cells_bound` counting limbs.
   - Tree goldens on a frozen file, and a census (palette width, compressed bytes) against today's oak.
7. **P6. Felling (server).**
   - Bounded flood, ground rule, leaf removal option, one-tick journal with item ops, all-or-nothing against the modified-chunk caps.
   - `TreeFelled` plus `BlocksChanged` (protocol bump, golden, fuzz target).
   - `reviewer` pass, and a bot load test of 100 clients watching fellings.
8. **P7. Client animation.** A transient mesh and rotation, checked on the real binary through `debug_remote` screenshots.
9. **P8. Lifecycle (F8).** Saplings growing by catch-up stages, never random ticks; decay hookup.

**Owner decisions:**
1. **Look of thinning.** D (own-radius arms: a collar step at a thinner child, tabulated, the simplest) or M (DT's min rule: smooth narrowing at the parent's core, computed shapes, more engine code). Decide on side-by-side renders.
2. **Radius range.** 1..7 plus the log as 8 on the 1/16 grid, or a finer grid (a 1/32 grid changes ADR 0034 and the vertex; not recommended).
3. **Thick trunks.** Multi-block logs (recommended) or a shell kind for round giant trunks later.
4. **Entangled trees.** Accept them (cheapest; a cut tree may stay up if its limbs touch a neighbour's), keep trees apart in generation, or add a 4-value colour property (28 states per wood, likely 8-bit palettes).
5. **Collision.** Do twigs (r ≤ 2) collide, and may players step up onto limbs?
6. **Leaves on felling.** Removed in the same event, or through the F8 decay queue.
7. **Drops.** Straight to the inventory or as world items; whether falling trees harm players (and how that is judged server-side).
8. **Shade.** Do thick limbs shade? That needs a per-state `sky_cap`; it can be deferred.
9. **Placement.** Are branch blocks placeable by players, or natural only? Natural only (not `PLACEABLE`) is simplest; drops are logs and sticks.
10. **Growth.** Trees growing over time must follow ADR 0029 catch-up (stage by due time, when loaded or observed), never DT-style per-tick growth.

### Gaps
- DT's growth algorithm (the signal-based radius computation `sqrt(areaAccum) + tapering`, seen in `BasicBranchBlock`) was not analysed for an ADR 0029-compatible catch-up version. That belongs to another research topic (growth and saplings).
- No measurement backs any of the GPU, palette or snapshot figures. They are estimates to be confirmed by the P3 and P5 censuses and benches.
