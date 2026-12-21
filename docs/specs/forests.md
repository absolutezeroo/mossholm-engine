# Forests: plan

The forest biomes and tree species of the roadmap's Forests row, asked by the owner on 2026-12-21 once the textures of seven new woods were in the pack ("les biomes tu peux en rajouter maintenant que j'ai rajouté les autres types de bois", scope: every stage). The reasoning, sources, parameter ranges and the biome table are in `reports/Biomes forestiers et formes des arbres.md` (building on `reports/Trees as world generation features.md`); the format and its rules are ADR 0015's forests amendment (Proposed). This file is the plan the steps follow.

## Decisions

The owner's, on 2026-12-21:

- Giants with a 2×2 trunk: dark oak and the jungle giant now; the giant spruce later, with podzol.
- Mangrove swamp waits for water and mud: no dry-land mangroves.
- Leaves: faces between two leaves of the same block are culled, keeping one interior layer; measured before and after.
- New soil blocks: podzol (taiga), snow and coarse dirt (savanna). No mud yet.

Taken with the report's recommendations (the owner may overturn them):

- Minecraft-like proportions, sizes skewed (most trees ordinary, a few large); the tallest at most 28 blocks.
- Variants as data entries: large oak, tall spruce, jungle bush.
- Hard surface borders, trees dithered and climate-weighted (F6).
- Climate points and noise periods set from F1's census, aiming at taiga never touching jungle.
- Cherry grove on uplands (by erosion); mountains stay bare until they have a soil.
- Mods add species and biomes through merged `worldgen/` fragments (F7), biome climate intervals first.
- Leaf decay radius N = 6, every species checked at load.

The owner's, on 2026-12-21, after `reports/Arbres dynamiques et abattage.md` (Dynamic-Trees-like trees replace F2's fixed shape kinds):

- A separate tree block per wood, `<wood>_branch` (the engine's generic `branching` component, radius 1 to 8), distinct from the building `<wood>_log`: felling never reaches builds. The engine never names trees: the mechanism is `branching`, trees are the survival pack's use of it.
- Engine names (the owner's rule of 2026-12-21, AGENTS.md invariant 10): every engine identifier, field of the worldgen format, string and comment of these stages names the mechanism (feature, program, stem, branching cells, cover, ground, size class), never tree, trunk, crown, log, leaves, soil or species; only the survival pack's files say tree. The stage that replaces the W5 schema removes its debt lines from `crates/xtask/src/engine_names/allowed_words.txt` (`cargo xtask engine-names` checks it).
- Twigs (radius 1 to 2) have no collision; thicker branches collide.
- Felling comes after the biomes (F3, F4), not right after generation.
- Touching trees of one wood: the lower-priority tree prunes its branches.
- Junctions: option M, an arm at the thinner of the two radii (chosen on the B0 renders, `tools/tree_branches/render_options.py`): variants computed on read. The report's other decisions are taken with its recommendations unless the owner overturns them (radius 1 to 8, 2×2 giants of full cells, leaves removed in the felling event, everything beyond a cut falls, instant felling until tools exist, the fall cosmetic, drops by volume after items, generated trees static and saplings by stage snapshots, 8 codes per size class to start).

## Done before the plan

- Step F-1 (2026-12-21): the seven woods as blocks: `<wood>_log` (`orientable(family: axis)`), `<wood>_leaves` (cutout, `sky_cap(level: 11)`, a default tint per species, cherry painted), `<wood>_planks`, and from `families/stone_and_wood.ron` each wood's log slab and planks slab, stairs and fence. Textures from Faithful 32x (credited in the pack's `CREDITS.md`). No gate for the new woods yet (gates are hand-written until families can declare properties).

## Steps

| Step | Content | Gate |
|---|---|---|
| F0 | ADR 0015 forests amendment, this plan, the roadmap row | the owner accepts the amendment |
| F1a | Climate census in `worldmap`: quantiles of temperature, humidity and erosion, each biome's area share, which biomes touch | done 2026-12-21: `worldmap --climate N`; values nearly uniform over -0.8 to 0.8, Minecraft-like points usable as written (`research_notes/Biomes forestiers et formes des arbres/f1a_climate_census.md`) |
| F1b | Cheaper cold generation: the trees' 3×3 view built from heights, biomes and tops only, never the neighbours' full terrain | done 2026-12-21: anchors read a candidate's biome from the 2D noises, then its block column and four neighbours alone (bit-identical); entrance draws read terrain lazily; goldens unchanged; `surface_cold` (0, 0, 0) 2.5 → 0.58 ms, `forest_cold` 3.2-4.1 → 0.87-1.6 ms |
| F1c | Same-leaf culling keeping one interior layer, in both meshers; a dense-canopy mesher fixture | done 2026-12-21: `culled_by_its_kind`; a closed 32 × 32 × 8 canopy 49,152 → 6,144 faces (12 greedy quads); mesh-size goldens unchanged (no leaves); leaves in the greedy proof's random terrains |
| ~~F2~~ | ~~Fixed shape kinds (cone, ellipsoid, 2×2 trunk, limbs...)~~ | replaced on 2026-12-21: the owner chose Dynamic-Trees-like branch trees (`reports/Arbres dynamiques et abattage.md`); the stages below follow that report's plan, felling moved after the biomes |
| B0 | ADRs: ADR 0034 amendment (6-face masks, the `branching` component, connection rules, no support rule), ADR 0022 amendment (bark per box axis), the ADR 0015 forests amendment rewritten for programs, a felling ADR; side-by-side renders of option D (own-radius arms) and M (min rule) | the owner picks D or M and accepts the ADRs |
| B1 | `game_voxel`: radius per state, six-face connections, `ShapeVariant::Branch` computed on read (arms at the thinner radius), connection rules (same wood, full face below, unknown never) | done 2026-12-21: `Branching` (named `TreeWood` at first, renamed at B2: the engine names the mechanism), `branch_arms`, `branch_boxes`, `collision_at`/`selection_at` and `RayCell::Boxes` borrowed or owned; proptest against a voxel definition, connections both ways, twigs passable, refusals |
| B2 | `game_content`: the `branching` component, one `<wood>_branch` block per wood (radius 1 to 8, separate from the building log, not placeable), snapshot, hash, content report | done 2026-12-21: the trait `branching(solid_from)` (generic: the engine never names trees), each state its core, `OPAQUE` at radius 8 only; eight `<wood>_branch` blocks; `CONTENT_HASH_VERSION` 4, folded into the unreleased protocol v14 like its other changes; the preimage golden pending the owner's review; `REPORT_FORMAT` 7 |
| B3 | Mesher: the branch path, in-cell and cross-cell face culling, bark per box axis | done 2026-12-21: each box's look along its axis (the core by its thickest arm), faces inside a branch skipped, a straight segment one box through its cell; greedy equals naive with branching types in the proptests; `MESH_SIZE_GOLDEN` row `branches` (3,152 / 2,129); bench `Branches` 0.96 ms, 4,136 quads (6,536 before straight segments merged), budget `mesh-greedy-branches`; `perf gate` by the owner |
| B4 | Simulation: collision and aim through variants; twigs (radius 1 to 2) pass through, thicker branches collide | done 2026-12-21: collision and aim already read the variant (B1); a branching block is never a step (the step-up's exclusion, mutation-checked); headless tests: a radius-3 limb carries a walker along it, radius 1 and 2 are walked through and never carry anyone, the aim selects a thin branch with its arms |
| G1 | The offline grower (signal growth with seeded hashes, integer pipe model, logic kits as tool data) writing code libraries into pack data | done 2026-12-21: the program format (`game_content` `decode_program`, `decode_program_turned`, `encode_program`: six steps, forks, returns; revisits, touching cells, unbalanced forks and the caps refused at their byte; one canonical text), the grower (`grow_program`: signal growth, seeded counter hashes, integers only; a growth kit per size class: signals, energy, up, side, follow, fork, lowest side, reach, height; dead ends never followed again), `cargo xtask grow [--check]` (the `grow_programs` example; `--check` in `cargo xtask ci`) growing `tools/grower/oak.ron` into `content/mossholm_survival/programs/oak.ron` (three size classes of 8: about 30, 50 and 80 cells); tests: one seed one text byte for byte, a proptest that every grown program decodes to the same cells within its kit's bounds, decoding never panics and its canonical text is a fixed point; the pipe model's radii come with G2 |
| G2 | Generation: codes, rotation, inflator, 2×2 widening, leaf stamps; touching trees of one wood: the lower-priority tree prunes; exact per-code bounds; the oak migrated to `oak_branch` | done 2026-12-21: the `features` schema in mechanism words (`programs`, `kinds` with a branching `stem`, `taper`, `limb_radius` and a `cover`, `placements` with `ground` and `kinds`); the libraries inside `worldgen.ron` between `cargo xtask grow`'s markers (a world keeps its programs); a candidate draws its size class, program and quarter turn; features yield by priority against raw stems (any stem, not only one wood); the pipe model; covers around thin cells; exact bounds from the programs (stem reach 10); every chunk equals a slow oracle pruning against the 7×7 chunk columns, no two features touch, order and caches never change a byte; `TREE_GOLDEN` moved (to review); the oak on `oak_branch`, `worldgen.ron` version 7; the 14 tree-schema word debts gone. The 2×2 widening moves to F3 with the kinds that need it |
| F3 | Temperate and cold biomes: forest, birch forest, dark forest, taiga; oak, large oak, birch, spruce, tall spruce, dark oak as code libraries; the 2×2 widening for the dark oak (moved from G2); podzol, snow, coarse dirt; plains moved drier | done 2026-12-21: the grower's cones (`narrow`); a kind's `widen` (2×2 stems, the yielding kept exact by a raw superset); libraries `large_oak`, `birch`, `spruce`, `tall_spruce`, `dark_oak`; biomes `core:forest`, `core:birch_forest`, `core:dark_forest`, `core:taiga`, `core:snowy_taiga` at the report's climate points, plains moved drier; blocks podzol, coarse dirt, snow block; `worldgen.ron` version 8. Census (`worldmap --climate 200 --scale 16`, seed 42): mountains 21.8 %, desert 15.8 %, forest 15.1 %, plains 12.0 %, taiga 12.0 %, birch forest 10.6 %, dark forest 9.2 %, snowy taiga 3.6 % of the land; the trees layer shows a closed dark canopy, taiga spruces and plains groves. Coarse dirt waits for F4's savanna. Not done: `fly-bench` over a dark forest and the owner's look on the real binary (they open the game window: asked for) |
| F4 | Warm biomes: savanna, jungle (giants, trees, bushes), cherry grove (uplands); desert moved hotter | as F3, plus `fly-bench` over jungle |
| X1 | Felling on the server (after the biomes, the owner's choice): bounded flood from the cut, ground rule, leaves by ownership stamps in the same event, one-tick journal, all or nothing against the chunk caps; `TreeFelled` then `BlocksChanged` | protocol golden, fuzz target, `reviewer` pass; headless tests (cut limb, cut base, cap reached, unloaded neighbour counts as grounded); bot load test with clients watching fellings |
| X2 | The client's fall animation (transient mesh rotating about the cut) | checked on the real binary through `debug_remote` screenshots |
| F5 | Mangroves, after water and mud: root programs | roots never replace terrain; no mangrove away from the sea band |
| F6 | Blending: per-species climate weights, density by climate, biome climate intervals, tree dithering at borders | order and golden tests; area shares within F1a's bands |
| F7 | Mod contributions: `worldgen/` fragments carrying code libraries, merged in dependency order, `replace`/`disable` by salt; the grower documented for modders | a test mod adds a species with its own codes; a conflicting pair is refused naming both; an old world ignores a newly installed mod |
| L1 | After items: drops by volume in the felling transaction; leaves' `persistent` state; sapling items | no duplication across a crash mid-felling; `reviewer` pass |
| L2 | Saplings: stage snapshots by due time, evaluated when observed, pasted through the budgeted queue | headless: catch-up O(1) after a long unload; a blocked cell or unloaded neighbour parks growth |

Each step that changes generated chunks moves the shipped `worldgen.ron` and refuses existing worlds (the owner's policy while the game is unpublished).
