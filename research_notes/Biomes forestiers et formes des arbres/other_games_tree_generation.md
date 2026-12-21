# Tree generation in voxel games other than Minecraft, and a data-driven set of shape kinds

Scope note: the earlier report `reports/Trees as world generation features.md` already covers the *write model* of each engine (push vs pull, order independence, the 3x3 reach bound, commutative merge, anchoring on `Column::height`). These notes avoid repeating it and concentrate on the *shape model*: what each engine lets data describe, what the parameters are, and which shape kinds a Mossholm pack could combine. All Luanti/Veloren/Terasology code is GPL/LGPL/Apache-family and was read for ideas only; nothing below is copied code, only field names, documented parameter values and paraphrased algorithms.

## Luanti/Minetest: L-system tree API and schematics

### Takeaway
Luanti offers two data paths: an L-system turtle (`treedef`) with one trunk node type, one or two leaf types and fruit, and schematics (`.mts` or Lua tables) with per-node and per-Y-slice probability, rotation and node replacement. In practice the base game (Minetest Game) and the big content mod Ethereal define every worldgen tree as a schematic; the L-system is used by moretrees, whose "rules" are hand-drawn strings with `iterations = 2` and `random_level = 0`, i.e. almost fixed drawings written in a turtle language.

### Cited Findings
- `treedef` fields: `axiom`, `rules_a`..`rules_d` (rule sets), `trunk`, `leaves`, `leaves2` + `leaves2_chance` (0–100, replaces leaves with a secondary leaf), `angle` (integer degrees), `iterations` ("[2, 32767], but usually [2, 5]"), `random_level` ("subtracts a random integer in range [0, random_level] from iterations, but iterations will never go below 2", usually 0–3), `trunk_type` ("single/double/crossed ... 1 node, 2x2 nodes or 3x3 in cross shape"), `thin_branches` (1-node branches), `fruit` + `fruit_chance` (0–100, replaces leaves), `seed` ("if no seed is provided, the engine will create one") — [lua_api.md, L-system trees](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Turtle symbols: `G` move pen up, `F` draw trunk and branches, `f` draw leaves, `T` draw trunk only, `R` place fruit, `A`..`D` expand rule set, `a`..`d` expand with chance 90/80/70/60 %, `+ - & ^ / *` yaw/pitch/roll by `angle`, `[ ]` push/pop state — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- The documented example apple tree: axiom `FFFFFAFFBF`, two rule sets of three bracketed branches each, `angle = 30`, `iterations = 2`, `random_level = 0`, `trunk_type = "single"`, `thin_branches = true`, `fruit_chance = 10` — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- `core.spawn_tree(pos, treedef)` and `core.spawn_tree_on_vmanip(vmanip, pos, treedef)`; a decoration of `deco_type = "lsystem"` "uses the same L-system as `core.spawn_tree`, but is faster than using it manually" with the `treedef` field — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Schematic specifier: `size`, `data` (flat `[z [y [x]]]` array of nodes with `name`, `prob` 0–255, `param2`, `force_place`), optional `yslice_prob` = list of `{ypos, prob}` "sets the probability of a particular horizontal slice of the schematic being placed"; probability p > 1 means `p/256` chance — [lua_api.md, Schematics](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Schematic decoration fields: `replacements = {["oldname"] = "convert_to"}`, `flags` `place_center_x/y/z`, `force_placement`, `all_floors`, `all_ceilings`, `liquid_surface`; `rotation` "0", "90", "180", "270" or "random"; `place_offset_y` (Y offset of the base layer relative to the `place_on` node, inverted for ceilings) — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Minetest Game registers its apple, jungle, pine, small pine, acacia and aspen trees, and fallen logs, as `deco_type = "schematic"` decorations of `.mts` files (e.g. `apple_tree.mts`, `jungle_tree.mts` with `place_center_x, place_center_z` and `rotation = "random"`, `pine_log.mts`), with noise-driven density (`noise_params.scale` 0.0007–0.048) or `fill_ratio` — [minetest_game default/mapgen.lua](https://github.com/luanti-org/minetest_game/blob/master/mods/default/mapgen.lua)
- Saplings in Minetest Game place the same schematics (`default.grow_new_apple_tree` places at `pos - 3`, i.e. a 7-wide footprint; acacia at `pos - 4`, 9 wide; the emergent jungle tree at `y - 5`, so part of it, its roots, sits below the anchor). The older Lua VoxelManip builders (`default.grow_tree`, height `random(4, 5)`) carry the comment "Tree-placing code is currently duplicated in the engine and in games that have saplings; both are deprecated but not replaced yet" — [minetest_game default/trees.lua](https://github.com/luanti-org/minetest_game/blob/master/mods/default/trees.lua)
- Ethereal defines its species (orange, banana, bamboo, birch, frost trees, palm, pine, yellow tree, mangrove ×2, sakura, redwood, redwood small, poplar...) as Lua schematic tables loaded from `schematics/*.lua`, registered through a helper that sets `deco_type = "schematic"` and defaults `rotation` to `"random"` — [ethereal schems.lua](https://codeberg.org/tenplus1/ethereal/src/branch/master/schems.lua)
- moretrees defines species as `treedef` tables. Examples: beech (`FFFFFBFB`, angle 30, iterations 2, random_level 0, single trunk); oak (`FFFFFFA`, rule A `[&FFBFA]////[&BFFFA]////[&FBFFA]`, angle 30, iterations 5, random_level 2, `trunk_type = "crossed"`, thick branches); sequoia (very long axiom, `crossed`); two birch models; palm and date palm with `f` leaf strokes for fronds; poplar with `iterations = 0` (the axiom alone is the tree); spruce whose rule sets A, B, C, D are the same six-way whorl with branch lengths 6, 5, 4, 3 placed successively up the trunk (a layered cone written by hand) — [moretrees tree_models.lua](https://github.com/mt-mods/moretrees/blob/master/tree_models.lua)

### Inferences
- Pros of the L-system path: a single compact string makes a species; branching trees with arbitrary angles; fruit and secondary leaves as percentages; 2x2 and crossed 3x3 trunks out of the box. Cons: opaque to non-programmer authors (the moretrees spruce is four nearly identical 150-character strings), angles are arbitrary degrees so the turtle needs trigonometry (forbidden in `game_worldgen`, see the prior report), reach is not declared and must be inferred by running the system, and without `seed` the result is not reproducible.
- Pros of schematics: exact artistic control, trivially bounded (the `size` is the box), cheap to place, and per-node / per-slice probabilities plus 4 rotations give variety from one file (a `yslice_prob` on trunk slices makes height vary). Cons: each variant is hand-made, so "many species, many sizes" means many files; no growth parameterisation. The fact that both the base game and the largest biome mod chose schematics for worldgen is a signal that authors prefer them to L-systems.
- The moretrees spruce shows that a "layered cone" is the natural shape for conifers even in a general-purpose L-system, which supports giving the cone its own crown kind rather than expecting authors to encode it.
- Luanti's `trunk_type` single/double/crossed is a good precedent for a `width` enum on a trunk kind.

### Gaps
- I did not find documentation on how Luanti computes the L-system's bounding box or how much a tree may overrun the VoxelManip (the prior report covers the 16-node shell for schematics).
- I did not open the `.mts` binaries, so the exact sizes of Minetest Game trees are inferred from the `place_schematic` offsets only.

## Veloren: procedural trees (`TreeConfig`), species, determinism, density

### Takeaway
Veloren's procedural trees are a recursive branch tree (segment + radius per branch, a fixed number of child branches spiralling around the parent by the golden angle, depth 1–7) with leaf ellipsoids only around the deepest branches, evaluated per voxel as "distance to a segment"; 13 named species are parameter sets of one `TreeConfig`, palms and swamp trees are `.vox` manifests, and every tree is seeded from its world position.

### Cited Findings
- `TreeConfig` fields: `trunk_len`, `trunk_radius`, `branch_child_len` and `branch_child_radius` (fractions of the parent), `branch_child_radius_lerp`, `leaf_radius` (range, sampled only at the deepest layer), `leaf_radius_scaled` (extra radius scaled by attachment height; negative for jungle), `straightness` (how much children follow the parent direction; negative splays outward), `max_depth`, `splits` (range of children per branch), `split_range` (where along the parent children attach), `branch_len_bias`, `leaf_vertical_scale` (squash of the leaf ellipsoid), `proportionality` (even vs random child spacing), `inhabited`, `hanging_sprites` ((chance, sprite) pairs under filled blocks), `trunk_block` — [Veloren world/src/layer/tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Species and parameters (s = per-tree scale): Oak (also used for maple and autumn trees) trunk 11s, radius 1.5s, depth 4, splits 4.25–6.25, leaf radius 2.0–2.5; Acacia trunk 7.5s, depth 5, splits 1.75–2.25, leaf radius 4.5–5.5, `leaf_vertical_scale` 0.2 (flat crowns), proportionality 1.0; Baobab trunk 24s, radius 7s, leaf vertical scale 0.2; Pine trunk 32s, depth 1, splits 34s–35s, straightness −0.25 (branches splay outward), leaf vertical scale 0.3; Redwood trunk 80s, radius 2.75s, depth 2, splits 45s–50s, straightness −0.3; Birch trunk 24s, radius 1.2s, straightness 0.6, leaf vertical scale 0.5; Cedar trunk 45s, splits 16–18; Frostpine; Dead (leaf radius 0–0.1); Chestnut; Mangrove (the jungle config: trunk 44s, depth 2, splits 7.5–8.5, leaf radius 10–11.5 minus a scaled term, lianas as hanging sprites 0.015); Giant (radius 6s, depth 7+); Cherry (trunk 7s, depth 4, splits 2–3, leaf radius 2.5–3.0, vertical scale 1.0) — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Palm and Swamp trees are `.vox` structure groups (`trees.palms`, `trees.swamp_trees`), and oak has a 1/16 chance of a `.vox` stump; an "apple oak" variant is 1/20 of oaks — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Per-tree scale is `base + r^k · range` with r uniform in [0, 1): oak/birch/cherry `0.8 + r²·0.5`, acacia `0.9 + r⁴·0.75`, baobab `0.5 + r⁴·1.0`, pine/redwood `1.0 + r⁴·0.5`, mangrove linear; leaf sizes grow with `1 + max(log2(s), 0)` — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Branch recursion: the trunk starts a few blocks above the anchor (≈ `trunk_radius·0.25 + 3`) so roots show, with a mostly-upward random direction; each branch below `max_depth` spawns `splits` children; each child's angle around the parent advances by τ·0.618 (golden-angle spiral); attachment point along the parent comes from `split_range` blended between even and random by `proportionality`; child direction blends the outward target and the parent direction by `straightness`; child length = parent × `branch_child_len` (biased by attachment height), radius = parent × `branch_child_radius` — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Voxel classification: `is_branch_or_leaves_at` walks only branches whose AABB (segment + wood and leaf reach, parents enclosing children) contains the voxel; wood if distance to the segment ≤ radius (optionally lerped along it); leaves if the offset from the nearest segment point, divided by `(1, 1, leaf_vertical_scale)`, is inside `leaf_radius`. Every procedural tree also gets four roots running downward from the trunk origin with random horizontal spread and length 0.75 × `trunk_len`, counted as wood — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Determinism: a seed per tree from the structure cache keyed by world position; `RandomPerm::new(seed)` drives config scale and shape; separate salted hashes pick model variant, mirroring, stump/apple rolls and the forest-kind lottery; only hanging sprites/lanterns use a non-seeded `dynamic_rng` — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Placement: jittered grid `StructureGen2d` (trees: cell 24, spread 10), nine candidates per query, rejected on water, paths, caves and density — summarised in [the prior report](../../reports/Trees%20as%20world%20generation%20features.md) from [structure.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/util/structure.rs)

### Inferences
- Veloren's leaves-only-at-terminal-branches model gives clustered "cloud" crowns; with depth 1 and many splits (pine, redwood, frostpine) the same engine produces conifers as a trunk with many short outward branches each wearing a small flat ellipsoid, i.e. a layered cone emerges from parameters.
- Its per-voxel query ("is this voxel inside any branch capsule or leaf ellipsoid?") is a pure function of the tree description, which is exactly what a pulled 3x3 chunk draw needs; the AABB tree keeps it cheap.
- It relies on float directions, normalisation and a golden-angle rotation (trigonometry); Mossholm would have to replace angles with direction tables to keep within `game_worldgen`'s allowed operations.
- Veloren's scale is 1 block ≈ 1/11 m-ish relative to its characters, so its trunk lengths (11–80) and radii (1.2–7) are not directly transferable to Mossholm's 1 m blocks; the *ratios* and the skewed `r^k` size law are.
- "Mangrove = jungle config + generic roots" means Veloren has no special prop-root shape; mangroves in Ethereal are hand schematics. A data-driven mangrove root kind would be new work.

### Gaps
- I did not verify the exact maximum reach of Veloren trees in blocks or its LOD representation of trees (the question's "LOD" part); the distant-terrain LOD was not researched here.
- "This Week In Veloren" posts on trees were not consulted.

## Vintage Story: treegen JSON

### Takeaway
Vintage Story's trees are a single recursive "grow a branch by steps while its width shrinks" algorithm driven by JSON: a list of trunks (offset, probability, segment), a list of branch levels (width loss, angles, gravity drag, child spacing/quantity/angles, each value a distribution), and a block set; foliage is not a separate shape but the blocks placed where a branch has become thin, so the crown is an emergent property of width loss.

### Cited Findings
- `TreeGenConfig`: `yOffset`, `sizeMultiplier`, `sizeVar` (a `NatFloat` distribution), `heightMultiplier`, `trunks[]`, `branches[]`, `treeBlocks`, `GenMode`, `Treetype`; trunk and branch entries can `inherit` from an earlier entry (`from` index, `skip` list of fields), validated so `from` must point backwards — [TreeGenConfig.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGenConfig.cs), [TreegenBranch.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreegenBranch.cs)
- `TreeGenTrunk` adds `dx = 0.5`, `dz = 0.5` (offset of the trunk inside the base), `probability = 1`, `segment = 0` — [TreeGenTrunk.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGenTrunk.cs)
- `TreeGenBranch` fields and defaults: `widthMultiplier = 1`; `widthloss = 0.05` ("Thickness loss per sequence"); `randomWidthLoss` ("leads to taller/shorter, fatter/narrower variety"); `widthlossCurve = 1` (<1 "leads to a taller more spindly tree"); `dieAt` (stop below this width); `gravityDrag = 0`; `angleVert`, `angleHori` (default uniform 0..π); `angleVertEvolve`, `angleHoriEvolve` ("Modification of ... angle over distance"); `branchWidthLossMul`; `NoLogs`; `branchStart` (default 0.7), `branchSpacing` (0.3), `branchVerticalAngle`, `branchHorizontalAngle`, `branchWidthMultiplier` (+ `Evolve`), `branchQuantity` (+ `Evolve`, "Amount of sub branches over distance") — [TreegenBranch.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreegenBranch.cs)
- Block set `treeBlocks`: `logBlockCode`, `otherLogBlockCode` + `otherLogChance` (default 0.01, e.g. resin logs), `topLeavesBlockCode`, `leavesBlockCode`, `leavesBranchyBlockCode`, `vinesBlockCode`, `vinesEndBlockCode`, `mossDecorCode`, `trunkSegmentBase`, `trunkSegmentVariants`, `leavesLevels` — [TreeGenBlocks.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGenBlocks.cs)
- Material by width: a step places leaves if `width < 0.3` or the branch is `NoLogs`, otherwise a log (or the "other" log by chance); which leaf variant depends on width through `leavesLevels` (branchy leaves near wood, plain leaves at tips); a leaf at or above the rain-map height becomes `topLeaves` — [TreegenBranch.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreegenBranch.cs), [TreeGen.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGen.cs)
- Growth loop: each step subtracts `widthloss` from the current width (reduced by `widthlossCurve` when thin), stops below `dieAt`, moves one unit in the direction given by the (evolving) vertical and horizontal angles with `gravityDrag` pulling horizontal branches down, and caps at 5000 iterations; nominal length ≈ start width / widthloss; once past `branchStart` (relative distance), it spawns `branchQuantity` children every `branchSpacing`, with a minimum horizontal angle separation between siblings — [TreeGen.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGen.cs)
- Moss decor is placed on wood faces with a preference for the north face in the northern hemisphere ("the shady spot"); vines hang below — [TreeGen.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGen.cs)
- Wiki: configs live in `worldgen/treegen`; "adjusted size = suggested size * sizeMultiplier + sizeVar"; angles in radians, vertical measured from +Y; the `branches` array's first entry controls the first child level, the last entry repeats for deeper levels; a 2x2 trunk (redwood) is four trunk entries with `dx`/`dz` 0.5 or 1.5 and `segment` 1–4 so bark variants go on outer faces; an acacia-like "vertically branching trunk" leaves `angleHori` random and sets `angleVert` and `angleVertEvolve`; testing with `/we tool TreeGen`, `/wgen` reload — [Modding:Trees](https://wiki.vintagestory.at/index.php/Modding:Trees)

### Inferences
- Vintage Story's strongest data idea is *inheritance between entries* (`inherit: {from, skip}`), which lets a pack define a species by overriding a few fields of another; a RON equivalent ("species B = species A with crown.radius changed") would cut duplication.
- "Leaves where the branch is thin" is elegant but makes the crown hard to predict and impossible to bound without running the growth; for a pull generator that must state a reach at load time, explicit crown kinds are easier to validate. The reach can still be bounded analytically: length ≤ width/widthloss per branch.
- The 2x2 trunk as "four trunks with offsets" and the `segment` index for outer-face bark are reusable ideas for a `width: 2` trunk kind (bark orientation per quadrant).

### Gaps
- The vanilla treegen JSON files are game assets not published on GitHub; I did not read a real species file, so concrete per-species values (oak, pine, acacia) are missing. The wiki page has no JSON samples.
- How a modder registers a new species for worldgen (the `treengenproperties` / tree supplier files per climate) is not described on the wiki page I read; `TreeSupplier.cs` exists in the source but was not read.
- `NatFloat` distribution kinds (uniform, gaussian, ...) are named in the API but I did not read their source here.

## Hytale, Terasology, Cube World, Teardown

### Takeaway
Terasology is the only other one with readable tree code: stochastic L-systems with per-rule probability and a fixed small leaf cluster stamped along branches; Hytale's trees are hand-built prefabs (covered in the prior report); I found no technical documentation for Cube World or Teardown trees.

### Cited Findings
- Terasology's oak is an L-system with axiom `FFFFFFA`, rule A `[&FFBFA]////[&BFFFA]////[&FBFFA]` (probability 1.0), rule B `[&FFFA]////[&FFFA]////[&FFFA]` (0.8), depth 4, angle 30°; pine, birch and a red tree are other rule sets with their own leaf and bark blocks; cactus has its own generator class — [Terasology CoreWorlds Trees.java](https://github.com/Terasology/CoreWorlds/blob/develop/src/main/java/org/terasology/core/world/generator/trees/Trees.java)
- The moretrees oak model uses exactly the same rule-A string and angle 30 — [moretrees tree_models.lua](https://github.com/mt-mods/moretrees/blob/master/tree_models.lua)
- Terasology's recursive interpreter: an `F`/`G` step places a disc of bark of radius `floor(thickness/2)`, and when depth > 1 stamps a small leaf cluster (a 3x3x3 block minus its corners, offset one block in each horizontal direction); a rule fires unless a random draw is below `(1 − p)^(maxDepth − depth)`, so low-probability rules are more likely to be skipped near the root and the tree gets sparser towards the top — [RecursiveTreeGeneratorLSystem.java](https://github.com/Terasology/CoreWorlds/blob/develop/src/main/java/org/terasology/core/world/generator/trees/RecursiveTreeGeneratorLSystem.java)
- Hytale: trees are hand-built prefabs ("thousands of prefabs" by technical artists), placed on a procedural point grid with a tree location mask; leaf blocks are rotated randomly — summarised with sources in [the prior report](../../reports/Trees%20as%20world%20generation%20features.md) ([Hytale 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale), [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation))

### Inferences
- Terasology confirms the L-system pattern seen in Luanti mods: species are short hand-written rule strings, and the visual "foliage" is a fixed stamp along branches rather than a parametrised crown.
- The identical oak rule in Terasology and moretrees suggests code or data lineage between the two L-system ecosystems, but I found no source stating it.

### Gaps
- Cube World: no primary technical source found; its trees are widely described as hand-modelled voxel objects, but I have no citation, so treat as unknown.
- Teardown: no documentation of procedural trees found (its levels are hand-built voxel scenes as far as I know; unverified).
- Hytale's 2026 worldgen post does not say whether trees are parametric or prefab-only after the reported update adding branches/roots (unverified in the prior report).

## Techniques: space colonization, L-systems, recursive growth, blobs, cone layering

### Takeaway
At 1 block per metre, the techniques that read well are coarse: a trunk line, a few explicit branches, and simple volumetric crowns (blob, ellipsoid, layered cone, clusters at branch tips). Space colonization and full L-systems produce fine branching that collapses into noise at this resolution and cost much more per tree; they are worth using only offline to author schematics.

### Cited Findings
- Space colonization (Runions, Lane, Prusinkiewicz 2007) extends their leaf-venation model to 3D and treats competition for space as the key factor; the authors say it "generates surprisingly realistic tree structures" and that "model parameters correspond to visually relevant tree characteristics identified in landscaping" — [algorithmicbotany.org](https://algorithmicbotany.org/papers/colonization.egwnp2007.html)
- The algorithm "deduce[s] the branching structure from a set of attraction points" inside a crown envelope; each iteration, nodes within `influence_radius` of points grow one `step_size` towards them, reached points are removed; radii come from the pipe model; a naive implementation compares the two point sets every iteration and needs an octree to be tractable; it "takes more time than the two previous methods [L-system, Weber-Penn] but has the advantage to match the envelope it was given" — [tcyla internship report](https://tcyla.github.io/internship-report-2023/Report/1/tg_spacecolonization.html)
- Voxel implementations exist that rasterise space-colonization skeletons with Bresenham lines into a binary 3D grid ([binary-root-generation](https://github.com/tresnjo/binary-root-generation)) and a Rust project, Shrubbery, that builds a tree and voxelises it ([TanTanDev/shrubbery](https://github.com/TanTanDev/shrubbery))
- Veloren (recursive branches with leaf ellipsoids at tips) and Vintage Story (width-loss growth with leaves at thin ends) are both recursive growers; Luanti/Terasology use turtle L-systems; Minetest Game, Ethereal and Hytale use hand-made schematics/prefabs — see the sections above.

### Inferences
- Cost comparison (inference from the algorithms): a blob/ellipsoid/cone crown is O(volume of its box), a few hundred cells; a recursive grower with depth d and s splits visits ~s^d segments (Veloren oak: 5^4 ≈ 600 terminal branches before pruning) plus a per-voxel AABB walk; space colonization is O(iterations × nodes × attraction points) without spatial indexing. In a pulled 3x3 draw each tree is regenerated by every chunk it touches, so per-tree cost is multiplied by the number of chunks it overlaps (often 2–4 vertical × horizontal), which favours the cheap kinds.
- Chunky 1 m voxels quantise any branch thinner than one block into a single-block line or nothing; fine branching (space colonization, deep L-systems) becomes jagged single-block lines that read as noise. Clear silhouettes (cone, blob, flat disc, umbrella, drooping skirt) carry species identity better at this scale, consistent with Minecraft's placer design already analysed in the prior report.
- Branches that do matter visually at this scale are few and thick: acacia forks, giant-tree side limbs, mangrove prop roots. These can be expressed as a handful of straight or two-segment integer lines (Bresenham) with a direction table, needing no trigonometry.

### Gaps
- I did not read the full Runions paper PDF (only the abstract page), so its parameter names (kill distance, perception angle) are reported from a secondary source.
- I found no measured per-tree generation timings for any of these engines.

## Bounded and deterministic trees for a 3x3 pull

### Takeaway
Every recommended shape kind must have a reach computable from its parameter *maxima* at load time, and every random choice must come from a hash of (world seed, species salt, anchor position, choice index), so that any chunk recomputing the tree gets the identical tree; the prior report's rules (reach ≤ 32 with cells dividing 32, commutative per-cell merge, write only into air/replaceable) then make the 3x3 draw exact.

### Cited Findings
- Veloren seeds each tree from its world position and keeps a per-branch AABB hierarchy whose root box is the tree's reach — [tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)
- Luanti L-system trees are random unless `seed` is set ("if no seed is provided, the engine will create one") — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Vintage Story's growth loop has no declared reach, only a 5000-step safety cap; length follows from width/widthloss — [TreeGen.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGen.cs)
- Schematics are bounded by their declared `size` — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- The 3x3 exactness bound (reach ≤ 32 horizontally when grid cells divide 32), commutative merge and anchoring rules — [prior report](../../reports/Trees%20as%20world%20generation%20features.md)

### Inferences
- Use counter-based hashing (`hash(seed, salt, anchor, k)` for the k-th choice) rather than a sequential RNG stream where possible: adding a parameter to one shape kind then does not shift every other random draw of the tree, which keeps old trees stable across content edits that do not touch them. A sequential stream seeded per anchor is still deterministic, just more fragile to edits.
- Generate a tree as a small local voxel list (or evaluate it per voxel inside its AABB, Veloren-style), then clip to the chunk; never read neighbouring chunk output. Root kinds that go below the anchor must write only into replaceable terrain (dirt, air, water) of the current chunk, which is a per-cell decision and stays order-independent.
- Reach per kind is a closed-form sum: trunk lean offset max + branch length max + crown radius max (+ root spread max); `validate_worldgen` can compute and reject it, as the prior report proposed.

### Gaps
- None beyond the prior report's open points (feature tops for sky light and spawn).

## Recommendation: shape kinds a content pack can combine

### Takeaway
Adopt a placer-style closed set of integer shape kinds (Minecraft-like split, enriched by Veloren's skewed scale and tip clusters, Vintage Story's inheritance and block roles, and Luanti's trunk widths, fruit/secondary-leaf chances and schematic fallback): a species = one trunk kind + zero or one branch kind + one crown kind + one root kind + decorations, each with integer ranges, all reach-checked at load.

### Cited Findings
- Precedents for each element: trunk widths single/2x2/crossed ([lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)); flat acacia crowns via a vertical scale of 0.2 and a forking trunk ([tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs), [Modding:Trees](https://wiki.vintagestory.at/index.php/Modding:Trees)); conifer as whorls of decreasing length ([moretrees](https://github.com/mt-mods/moretrees/blob/master/tree_models.lua)); skewed size `base + r^k·range` ([tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)); hanging sprites/lianas and vines ([tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs), [TreeGenBlocks.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGenBlocks.cs)); fruit and secondary leaf chances ([lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)); inheritance with a skip list ([TreeGenConfig.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Systems/WorldGen/Standard/ChunkGen/8.GenVegetationAndPatches/Treegen/TreeGenConfig.cs)); schematic with rotation, per-node and per-slice probability ([lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)); four generic downward roots ([tree.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/layer/tree.rs)).

### Inferences
Proposed kinds (all integers or integer ranges `(min, max)`, optional skew exponent `k` for "most average, few large"; directions from a fixed 8-way compass table plus an integer rise, no angles):

**Trunk kinds**
- `straight { height, width: 1 | 2 | cross3 }` — birch, oak, spruce; `width: 2` for giants (Luanti `double`, VS four trunks at 0.5/1.5 offsets).
- `leaning { height, lean_start, lean_steps, lean_rise }` — walks up, then from `lean_start` shifts one block sideways every `lean_rise` blocks in one hashed compass direction (acacia's bent trunk; VS `angleVertEvolve` equivalent without trig).
- `forked { height, fork_at, forks: (2,3), fork_length, fork_rise }` — trunk splits into 2–3 limbs each ending in its own crown (acacia, baobab-like; Veloren acacia: splits ≈ 2, depth up to 5).
- `segmented_bend` is optional later (S-shaped trunks).

**Branch kinds (attached to the trunk, optional)**
- `side_limbs { from, to, count, length, rise, crown }` — straight Bresenham limbs at hashed compass directions with a min-separation rule (VS sibling angle separation), each ending in a sub-crown (giant 2x2 trees, old oaks).
- `whorls { from, spacing, length_bottom, length_top }` — rings of 4–8 short limbs shrinking with height (spruce/pine done as branches; alternative to the cone crown when bare-limb look is wanted).

**Crown kinds**
- `blob { radius, height, corner_skip_chance }` — oak, generic broadleaf.
- `ellipsoid { radius_h, radius_v }` — birch (tall-narrow), acacia/umbrella (`radius_v` 1–2, wide flat disc; Veloren `leaf_vertical_scale` 0.2).
- `cone { base_radius, top_radius, layer_height, gap_every }` — spruce/fir; alternating full and inset layers give the jagged conifer edge.
- `tip_clusters { radius, vertical_scale }` — a small ellipsoid at each limb/fork end (Veloren's only leaf model; jungle and giant trees).
- `drooping { radius, height, hang_chance, hang_length }` — dome plus leaf strands hanging from the rim (cherry, willow).
- `palm_fronds { count, length, droop }` — later.
- `none` — dead trees, snags.

**Root kinds**
- `none`.
- `flare { height, spread }` — buttress: logs on the 4/8 neighbours of the base for `height` blocks (giant trees; Minecraft-like "mega" bases).
- `prop_roots { count, start_height, spread, arch }` — mangrove: arcs from the trunk at `start_height` down to the ground `spread` blocks away, written only into air/water/replaceable; implies the anchor may stand in shallow water (a placement predicate, not a shape).
- `buried { count, length }` — Veloren-style roots into dirt only, mostly for erosion/caves later.

**Decorations and block roles**
- Block roles per species: `log`, `log_alt` + chance (VS resin log, Luanti `leaves2`), `leaves`, `leaves_alt` + chance, `fruit` + chance on leaves (Luanti `fruit_chance`), `hanging` (vines/lianas: chance, max length), `trunk_face` (moss/bark variants on outer faces, VS segments).
- `size_skew { k }` and `scale` applied to all ranges before reach check (Veloren).
- `inherits: "species_id"` with field overrides (VS `inherit`).

**Fallback** — `schematic { file, rotations: random4, slice_probability }` for hand-shaped trees (Luanti/Hytale practice), bounded by its size.

**Species as combinations** (inference, to tune): spruce = straight(w1) + cone; birch = straight(w1, tall) + ellipsoid(narrow, tall); oak = straight(w1) + blob, rare big oak = straight + side_limbs + tip_clusters; acacia = leaning or forked + ellipsoid(flat) per fork; giant = straight(w2) + flare + side_limbs + tip_clusters; mangrove = straight(w1) + prop_roots + blob + hanging lianas; cherry = leaning(short) + drooping; jungle = straight(w2) + flare + tip_clusters + hanging vines + fruit.

### Gaps
- No per-species numeric targets for Mossholm's 1 m scale were found in sources; the values must be tuned on the map tool. The Minecraft proportions in the prior report are the only cited 1 m baseline.
