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

## Done before the plan

- Step F-1 (2026-12-21): the seven woods as blocks: `<wood>_log` (`orientable(family: axis)`), `<wood>_leaves` (cutout, `sky_cap(level: 11)`, a default tint per species, cherry painted), `<wood>_planks`, and from `families/stone_and_wood.ron` each wood's log slab and planks slab, stairs and fence. Textures from Faithful 32x (credited in the pack's `CREDITS.md`). No gate for the new woods yet (gates are hand-written until families can declare properties).

## Steps

| Step | Content | Gate |
|---|---|---|
| F0 | ADR 0015 forests amendment, this plan, the roadmap row | the owner accepts the amendment |
| F1a | Climate census in `worldmap`: quantiles of temperature, humidity and erosion, each biome's area share, which biomes touch | done 2026-12-21: `worldmap --climate N`; values nearly uniform over -0.8 to 0.8, Minecraft-like points usable as written (`research_notes/Biomes forestiers et formes des arbres/f1a_climate_census.md`) |
| F1b | Cheaper cold generation: the trees' 3×3 view built from heights, biomes and tops only, never the neighbours' full terrain | done 2026-12-21: anchors read a candidate's biome from the 2D noises, then its block column and four neighbours alone (bit-identical); entrance draws read terrain lazily; goldens unchanged; `surface_cold` (0, 0, 0) 2.5 → 0.58 ms, `forest_cold` 3.2-4.1 → 0.87-1.6 ms |
| F1c | Same-leaf culling keeping one interior layer, in both meshers; a dense-canopy mesher fixture | done 2026-12-21: `culled_by_its_kind`; a closed 32 × 32 × 8 canopy 49,152 → 6,144 faces (12 greedy quads); mesh-size goldens unchanged (no leaves); leaves in the greedy proof's random terrains |
| F2 | Shape kinds: `straight` width 2, `leaning`, `limbs`, `stubs`, `ellipsoid`, `cone`, `hang`, `buttress` (`prop` with F5); size skew; limb log axes; counter seeding; per-kind bounds; the leaf-to-log rule | proptest: every drawn cell inside the declared box; order independence across chunk borders per kind; a 2×2 trunk across x = 31/32; goldens on a frozen file using every kind, reviewed by a human |
| F3 | Temperate and cold biomes: forest, birch forest, dark forest, taiga; species oak, large oak, birch, spruce, tall spruce, dark oak; podzol, snow and coarse dirt blocks; plains moved drier; noise periods from F1a | `worldmap` previews; density per biome within its band; `fly-bench` over a dark forest; the owner's look on the real binary |
| F4 | Warm biomes: savanna, jungle (giants, trees, bushes), cherry grove (uplands); desert moved hotter; acacia, jungle, jungle bush, jungle giant, cherry | as F3, plus `fly-bench` over jungle (the mesh's worst case) |
| F5 | Mangroves, after water and mud: `prop` roots, an anchor test on height above sea level | roots never replace terrain; no mangrove away from the sea band |
| F6 | Blending: per-species climate weights, density by climate, biome climate intervals, tree dithering at borders | order and golden tests; area shares within F1a's bands |
| F7 | Mod contributions: `worldgen/` fragments merged in dependency order, `replace`/`disable` by salt, `like` resolved at load, the merged settings as the world's snapshot | a test mod adds a species and a biome; a conflicting pair is refused naming both; an old world ignores a newly installed mod |
| F8 | Lifecycle, after items exist: leaves' `persistent` property, decay by felling events on the update queue, saplings by due time | headless App: a felled tree's leaves go within budget, a neighbour's and player-placed leaves stay, an unloaded neighbour parks the growth |

Each step that changes generated chunks moves the shipped `worldgen.ron` and refuses existing worlds (the owner's policy while the game is unpublished).
