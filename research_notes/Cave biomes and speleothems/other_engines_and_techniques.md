# Cave biomes, decorations and speleothems in voxel engines other than Minecraft, and techniques for clean caves

Scope note (research done 2026-12-20). These notes complement `research_notes/Voxel cave generation/` (noodle/spaghetti maths, Luanti caverns, Veloren's tunnel graph basics, cave cost), which already covers Veloren's node graph (`CELL_SIZE = 1536`, 5 levels, radii 8..64, tunnel curve shape, entrance siting). Here the focus is what that work lacks: cave biomes, floor and ceiling decoration, speleothems, big chambers, cleanup, walkable floors and entrances.

Sources read directly: Veloren `world/src/layer/cave.rs` at tag **v0.18.0** (commit `1d12f35edd6c`, 2026-01-23; the newest tags `nightly`/`weekly` point at `3c8b90d2bed5`, 2026-12-18) — [GitLab tags API](https://gitlab.com/api/v4/projects/veloren%2Fveloren/repository/tags); Luanti `doc/lua_api.md` at tag **5.18.1**; the Subterrane and caverealms_lite mod sources on GitHub; the Vintage Story survival mod source on GitHub; the official Hytale blog; Hypixel's worldgen V2 documentation as mirrored by hytalemodding.dev; a third-party Hytale docs site and a third-party Hytale item database (both marked). Line numbers refer to the files at those tags. Veloren is GPL-3.0 and Luanti engine code LGPL: everything below is a summary of behaviour and parameters, not code. "Inference" lines are my reasoning, not a source statement.

## Veloren: cave biomes, floor/ceiling filling, speleothems, structures (v0.18.0)

### Takeaway
Veloren's caves are a column-wise carve: each tunnel gives, per (x, y) column, a vertical air range; biomes are nine continuous weights computed per column from depth plus three 2D noises (humidity, temperature, mineral), sharpened by "divide by the max, then cube"; and every decoration (stalactites/stalagmites, ceiling cover, basalt, lava pools, floor bumps, hanging glowing drips) is a per-column height offset of the floor or ceiling, so there are no floating fragments by construction. Large features (giant mushrooms, crystal clusters, giant flowers, roots) are analytic "structures" on a 24-block jittered 2D point grid, and small ones are sprites placed on the exact floor/ceiling voxel with per-biome weighted tables.

### Cited Findings
**How a biome is chosen**
- The biome is evaluated per column at the tunnel floor height (`tunnel.biome_at(wpos2d.with_z(z_range.start))`), not once per tunnel or node; so it varies continuously along a tunnel and between columns — [cave.rs v0.18.0 L597](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Inputs (L192-245): `below` = depth / 240 blocks (2 × `AVG_LEVEL_DEPTH` 120) clamped 0..1; `depth` = depth / 600 (120 × 5 layers); `underground` = depth/80 − 1 clamped 0..1 (0 in the first 80 blocks, 1 from 160 blocks down). Humidity lerps from the surface column's humidity to a 2D noise of wavelength 768 blocks as `below` grows; temperature lerps from the surface temperature to a 2D noise of wavelength 2048 plus a depth term (deeper = hotter); `mineral` = 2D noise of wavelength 256 plus the same depth term — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Nine biomes (L247-285), each a product of bump functions `close(value, target, width, exponent)` on humidity/temperature/depth(/mineral), most multiplied by `underground` so they never reach the surface: **barren** (constant 0.01, the default), **mushroom** (humid, moderate temperature, deep ~0.9), **fire** (dry, hot, deepest), **leafy** (humid, moderate, shallow ~0.1), **dusty** (dry, cool, mid depth), **icy** (cold, humid, deep ~0.8), **snowy** (cold, near the surface), **crystal** (dry, cold, deep, high mineral), **sandy** (dry, warm, shallow). The source comments give the intent, e.g. "Crystals grow deep underground in areas rich with minerals" and "Rocky cold cave that appear near the surface" — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Sharpening: all nine weights are divided by the largest and raised to the power 3 (L287-295), so the dominant biome is exactly 1.0 and the others shrink fast; colours and probabilities are then blended by these weights (e.g. speleothem colour is a chain of lerps by `mushroom`, `fire`, `sandy`, `leafy`, `icy`, `crystal`, L1206-1255) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Veloren's devblog (TWiV 124, aggregator copy, read only as a search snippet) said artists "added different layers which use mushroom, crystal, or orb sprites as you go deeper", made sprite spawns "width dependent so that they mostly spawn closer to the walls", added ceiling sprites, made the glow colour "less fire-like and more neutral", and that "caves are very lit up now"; dripping particles from the ceiling were added — [planet.freegamedev.net TWiV aggregation (search snippet)](https://planet.freegamedev.net/category/rpg/page/42)

**Speleothems as column heights**
- Stalactite length per column (L612-625): a 2D noise of wavelength 8 blocks, keep only the part above 0.5 (×2, so isolated blobs), squared in icy caves (sharper); multiplied by 0 → 1 over the first 32 blocks below the surface ("No stalactites near entrances"), by `(cave_width + max_height)/40` clamped ("Prevent stalactites from blocking cave"), and scaled by `8 + cavern_height × (0.4 + bonus)` where sandy and icy caves get a bonus ("sandy and icy biomes have bigger stalactites") — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Stalagmites reuse the same column value: the floor is raised by `stalactite × 0.4` (or × 1.0 where only stalagmites exist), the ceiling lowered by the full value (L736-745). In icy caves a marble noise decides per area whether only stalagmites or only stalactites exist (L722-732) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Speleothem blocks are coloured per biome: default blue-grey `(80,100,150)`, mushroom deep blue `(23,44,88)`, fire reds, sandy `(238,198,139)`→`(111,99,64)`, leafy greens, icy `(100,150,255)`, crystal purple `(105,25,131)`→ near-white `(251,238,255)`; a small fraction become glowing rock (chance `mushroom×0.01`, `icy×0.1`, `crystal×0.005` per voxel), sandy ones are sand, leafy ones "ArtLeaves" (L1196-1278) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)

**Other floor/ceiling shaping (all per column)**
- Ceiling cover (L627-656), in leafy/mushroom/icy/sandy/fire/crystal caves: the ceiling is lowered by `max_height × (dist_to_centre / width)^3.33`, i.e. thicker towards the walls (rounder vault), zero near entrances, and holes cut where a marble noise exceeds the biome weight — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Fire caves: basalt plateaus from a 2D noise (wavelength 16) whose heights are quantised to steps of 6 and 4 blocks with a jittered random field (stepped, column-like look) coloured `(50,35,75)`; lava pools from a 2D noise (wavelength 32) that lowers the bed up to 32 blocks, with lava filling everything more than 4 blocks below the tunnel floor (L658-685, L1193-1210) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Floor "bump" (L687-716) in sandy/dusty/leafy/barren caves: a 2D noise of wavelength 4, height `cavern_height × 0.2` clamped to at most 4 blocks, faded near entrances — gentle dunes/rubble, never a wall — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Surface layer: 1 dirt-like block plus 1 if not ice plus 1 if snow; ice and snow floors where a marble noise is high in icy/snowy caves; floor material is grass in mushroom/leafy caves, snow in icy, rock in fire/snowy/crystal (2% glowing rock in crystal), sand otherwise (L719-736, L1360-1390) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Hanging glowing drips (L747-787) in strongly mushroom or icy caves: thin strands up to 7 (mushroom) or 9 (icy) blocks long from a skewed 11 × 32 lattice, made of glowing rock or glowing mushroom blocks; suppressed where the column has void/sky above or overlaps another tunnel — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)

**Structures (large features)**
- Candidates come from `StructureGen2d::new(34537, 24, 8)` — a jittered 2D point grid, spacing 24 blocks, jitter 8 — and are cached per point (`SmallCache`), each seeded by its own position-derived `RandomPerm` (L493, L790-935) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Kinds: giant mushroom (mushroom > 0.7, cave taller than 16, stalk 8 + up to 75 % of the cave height, cap colour randomised blue/purple), crystal cluster (crystal > 0.5; 60 % on the floor, 40 % hanging; one main crystal 8..48 long with radius 2..4.5 plus four shorter side crystals; colours pale pink to blue by icy weight), giant flower (leafy > 0.8, cave at least 16 wide and high, petal radius 8..16), giant root (leafy > 0.7 or under a giant tree site). Every structure is cancelled where another tunnel intersects its base (`tunnel_intersection`) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)

**Sprites (small decoration)**
- Floor sprites are placed only on `z == floor` with solid below and no sky above; ceiling sprites only on `z == ceiling − 1` with solid above (L1391, L1595) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Per-biome weighted tables: mushroom floors (glow mushrooms, blue grasses, spore reeds, rare Moonbell/sapphire), leafy floors (grasses, ferns, lantern plants/flowers, rare emerald), dusty/sandy (bones, stones, dead plants, webs, rare topaz) at `0.01 × weight`, barren at 0.003, crystal "CrystalLow" at 0.005, fire (Pyrebloom, bloodstone, gold, ruby) at 0.0006, icy (ice crystals, glowing ice crystals, rare diamond) at 0.005; ores by depth band (copper/tin shallow, cobalt/silver middle); chests at 0.0002. Ceilings: mycelium/mould (mushroom), lianas and ceiling lantern plants (leafy), roots (barren, 0.015), "CrystalHigh" (crystal, 0.005). Creatures are spawned per biome weight (L1647+) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)

**Cost-related structure**
- A chunk first collects only tunnels whose curve passes within the chunk diagonal of its four corners, returns at once when none do, computes structure candidates once per column, and caches structures (L434-512) — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)

### Inferences
- Speleothems from a thresholded smooth 2D noise give tapered cones for free: the noise peaks at a blob centre and falls to 0 at its rim, so the column height decreases outwards, forming a stepped cone whose footprint is a few blocks across (wavelength 8). Aligning stalagmite and stalactite on the same noise makes pairs that look like they "drip onto each other". This is cheap (one 2D noise per column), order-independent and needs no per-block shape model; for our cartoon look we would add thin tip models on top of the last block of each cone.
- "Divide by the max then cube" is a cheap way to get mostly-one-biome areas with soft blends, without Voronoi; it needs no trigonometry, only a `powi(3)`. Veloren's `powf(3.33)` and `powf(0.3)` must be replaced under our float rule (e.g. integer powers or a `sqrt` chain).
- Because every decoration is a column offset clamped inside the tunnel's own air range and filtered by `void_above`/`void_below`/`overlap`, Veloren never creates 1-block floating slivers inside tunnels; the price is that caves cannot have overhangs within one tunnel (only where tunnels overlap).
- Evaluating the biome at the floor of each column means a tunnel that dips or rises changes biome continuously; for a 3D-noise cave (ours) the same function can be evaluated at the 4×8×4 lattice and interpolated.

### Gaps
- No Veloren devblog post specifically on the cave biome rewrite was found as a primary page; the TWiV quote is from an aggregator snippet.
- Measured generation cost of `write_column` was not found.

## Hytale: cave generation (V1 and V2), cave decoration, speleothem blocks

### Takeaway
Hytale's shipped (V1) cave system, as documented only by a third-party site that reads like decompiled code, is a tree of typed nodes (pipe, cylinder, ellipsoid, distorted shapes, prefab rooms) with floor/ceiling "covers" and prefab containers. The official V2 generator places all props through Positions + Scanner + Pattern, with explicit Floor, Ceiling, Wall, Surface and Gap patterns. Hytale's speleothems are small decorative blocks: one model per size, flipped up/down for stalactite/stalagmite, textured with the parent rock's own block texture.

### Cited Findings
**V1 caves (third-party, unverified)**
- Classes `Cave`, `CaveType`, `CaveNodeType`, `CaveNode`; nodes form a tree; `CaveType` has `entryNodeType`, yaw/pitch/depth ranges, `biomeMask`, `blockMask`, `heightFactors`, `fluidLevel`, `surfaceLimited`, `submerge`, `maximumSize`; `CaveNodeType` has `prefabContainer`, `fillings`, `shapeGenerator`, `covers`, `priority` ("higher is carved later"), `children`, `childrenCountBounds` — [hytale-docs.pages.dev (unofficial)](https://hytale-docs.pages.dev/modding/worldgen/caves)
- Shapes: `PIPE`, `CYLINDER`, `ELLIPSOID`, `DISTORTED`, `PREFAB`, `EMPTY_LINE` (a connection without geometry), plus tetrahedron and distorted ellipsoid/cylinder/pipe with a `ShapeDistortion` (noise deformation) — [hytale-docs.pages.dev (unofficial)](https://hytale-docs.pages.dev/modding/worldgen/caves)
- Covers are the floor/ceiling decoration: `CaveNodeCoverType` `FLOOR(-1)` / `CEILING(1)`, each entry a block plus a vertical offset, with height, map, density and parent conditions; prefabs are placed by `CavePrefabContainer` entries with iteration counts and biome/block/height/noise-density matching; fluids by `FluidLevel` and per-node fillings (air, water, lava) — [hytale-docs.pages.dev (unofficial)](https://hytale-docs.pages.dev/modding/worldgen/caves)
- The page does not say where its information comes from; its signatures look like decompiled Java — [hytale-docs.pages.dev (unofficial)](https://hytale-docs.pages.dev/modding/worldgen/caves)
- The 2020 official worldgen post deferred caves ("particularly cave systems, dungeons, and the ways that zones intersect with one another" to be covered later), says moss "might occur on rocky surfaces underground", and that large prefabs are restricted to Voronoi-like cells covering "about 20% of the generated space" — [Hytale blog, June 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)

**V2 (official)**
- "A tree with dark leaves and large roots only spawns above caves" — ash trees "sample for empty blocks beneath the ground when placed", so players can find deeproot caves (which hold special resources) from the plains; a caption shows underwater caves with bracket coral and a shipwreck; the world is meant to be "curated and procedural"; props are "distributed on a custom procedural point grid"; the default pattern looks for a floor (empty block over a solid one) — [Hytale blog, "The Future of World Generation", 5 Jan 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- Pattern types: `BlockType`, `BlockSet`, `Offset`, `Rotator`, `Floor` (Floor + Origin), `Ceiling` (Ceiling + Origin), `Wall` (Wall + Origin + Directions + RequireAllDirections), `Surface` (radii, gaps, facings), `Gap` (GapSize, AnchorSize, AnchorRoughness, DepthDown/Up, Angles), `Cuboid`, `And`/`Or`/`Not`, `FieldFunction` (noise with min/max delimiters), `Imported`. The page states it was "Written by Hypixel Studios Canada Inc." and is presented "without any substantial changes" — [hytalemodding.dev mirror of official docs](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/patterns)
- Props = Positions ("the locations to scan in") + Scanner ("an area or column around each position to scan") + Pattern ("what are valid positions based on the contents of the world") — [hytalemodding.dev, prop generation concepts](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/prop-generation-concepts); a search summary of the same docs adds that cluster props must keep their scanner and pattern inside the origin column and that "the horizontal size of the largest Prop in a Runtime largely determines that Runtime's performance" — [hytalemodding.dev props (search snippet)](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/props)
- Press: Early Access (13 Jan 2026) shipped Exploration on the V1 generator, with V2 reachable through in-game gateways — [Massively OP, Aug 2026 (search snippet)](https://massivelyop.com/2026/08/06/hytale-shows-off-worldgen-v2-worldbuilding-and-explains-how-the-game-will-shift-from-v1-to-v2-at-launch/)

**Speleothem blocks (third-party item database, JSON dumps; unverified)**
- Items follow `Rock_<Rock>_Stalactite_<Small|Large>` (slate, shale, quartzite, marble, stone; also `Soil_Clay_Ocean_Stalactite_Small`); `Rock_Slate_Stalactite_Large` has `"Parent": "Rock_Stone_Stalactite_Large"`, texture `BlockTextures/Rock_Slate.png`, `"RandomRotation": "YawStep90"`, `"Support": {"Down": [{"FaceType": "Full"}]}`, and breaking gives `Rock_Slate_Cobble` — [hytale.isaacguru.com](https://hytale.isaacguru.com/wiki/hytale/Rock_Slate_Stalactite_Large)
- `Soil_Clay_Ocean_Stalactite_Small` uses model `Blocks/Stone/Stalactite_Small.blockymodel` with texture `BlockTextures/Soil_Clay_Ocean.png`, `"HitboxType": "Stalactite_Small"`, `"Material": "Solid"`, and `"VariantRotation": "UpDown"` — [hytale.isaacguru.com](https://hytale.isaacguru.com/wiki/hytale/Soil_Clay_Ocean_Stalactite_Small)

### Inferences
- Hytale's speleothem pattern is very cheap in content terms: two models (small, large) × every rock type, each reusing the rock's ordinary block texture, one block id per (rock, size) and an up/down variant for floor vs ceiling. This keeps them visually tied to the surrounding stone (reads well) and maps directly onto our data-driven blocks (a "speleothem" shape + per-rock texture, generated like our block families).
- The V2 Floor/Ceiling/Wall patterns are the same idea as Luanti's `all_floors`/`all_ceilings` and Veloren's `z == floor`/`z == ceiling − 1`: decoration is a scan for an air/solid boundary, not part of the carving function.
- Ash trees above caves are a design device for entrances and landmarks that costs only a downward probe at the tree's position.

### Gaps
- No official Hytale page on V1 caves or cave biomes was found; the class list is third-party and its provenance unstated.
- Hytale speleothem model geometry (taper, number of steps, size in pixels) was not found; screenshots were not examined.
- Whether the "Large" stalactite is the floor or ceiling form is unclear (`Support Down` plus `VariantRotation UpDown` suggests one asset placed both ways).

## Vintage Story: caves and their decoration

### Takeaway
Little primary information is public: the vanilla cave generator is not in the open-source survival mod, the wiki's "Caves" section is empty, and only block classes (crystals, hanging lichen, unstable rock) are readable. Speleothems take the parent rock in vanilla (stated by a mod that changes this).

### Cited Findings
- The wiki's terrain generation page lists caves as a pass ("caves, chunks are populated with caves"), its "Caves" section is empty, and structures include "vugs (crystal-bearing rock cavities)" and halite "underground domes of substantial size" — [VS wiki, Terrain Generation](https://wiki.vintagestory.at/index.php/Terrain_Generation)
- The public `vssurvivalmod` repository's world generation folder contains dungeons, story structures, devastation layer and tree generation, but no cave generator (file tree, master, pushed 2026-12-14) — [anegostudios/vssurvivalmod](https://github.com/anegostudios/vssurvivalmod/tree/master/Systems/WorldGen/Standard/ChunkGen)
- Crystals are blocks with variants `cluster1`, `cluster2`, `large1`, `large2` and a `position` variant (`up` and others) — [BlockCrystal.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Block/BlockCrystal.cs)
- Hanging lichen has its own worldgen placement (`TryPlaceBlockForWorldGen`), chains below an existing lichen or attaches anywhere, and disables wind sway when sunlight is low — [BlockHangingLichen.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Block/BlockHangingLichen.cs)
- Cave-ins: `BlockBehaviorUnstableRock` makes rock fall unless held by support beams, only when the "caveIns" world config is on — [BlockBehaviorUnstableRock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BlockBehaviorUnstableRock.cs)
- The "Limestone Speleothems" mod "changes all newly generated stalagmites and stalactites (speleothems) to be made of limestone/calcite" instead of the parent rock and "adds worldgen entries that make more groups of speleothems in cave systems" — [VS mod DB](https://mods.vintagestory.at/limestonespeleothems)
- A forum thread asked to rename stalactites/stalagmites to "speleothems" because joined ones are neither ("a stalagnate") — [VS forum (search snippet)](https://www.vintagestory.at/forums/topic/3134-rename-stalactitesgmites-to-speleothems)

### Inferences
- Speleothems in the parent rock (VS, Hytale) are the consistent choice across both stylised survival games; a calcite/limestone override is a mod-level realism option.

### Gaps
- VS vanilla cave shapes, speleothem placement parameters and cave lighting rules were not found in a primary source.

## Luanti (Minetest): cave liquids, cave decorations, and cave mods with speleothems

### Takeaway
Luanti handles cave decoration with the ordinary decoration API: `flags = "all_floors, all_ceilings"` places a decoration on every floor/ceiling surface in the mapchunk (aligned vertically when both are set), `place_offset_y` is inverted on ceilings, `y_min`/`y_max` and 3D biome limits give depth bands, and `spawn_by` filters by neighbours. Cave mods build speleothems either from 4 nodebox thicknesses (Subterrane: 2/16, 4/16, 8/16, 12/16 of a block) or as stepped full-block cones (radius 3 → 2 → 1 → single column).

### Cited Findings
**Engine API (lua_api.md at 5.18.1)**
- Biome field `node_cave_liquid`: "Nodes placed inside 50% of the medium size caves"; a list means each cave picks one; nil falls back to lava and water distributed by 3D noise; `"air"` for none — [lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)
- Biomes can be limited by `y_min`/`y_max` or an xyz cuboid (`min_pos`/`max_pos`) and blend upward with `vertical_blend` — so underground biomes are ordinary biomes with a depth range — [lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)
- Decoration flags: "all_floors", "all_ceilings": "Instead of placement on the highest surface in a mapchunk the decoration is placed on all floor and/or ceiling surfaces, for example in caves and dungeons. Ceiling decorations act as an inversion of floor decorations so the effect of 'place_offset_y' is inverted ... If a single decoration registration has both flags the floor and ceiling decorations will be aligned vertically." — [lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)
- `spawn_by` (node or list) checks the 8 neighbours at the same height and at `check_offset` (−1, 0 or 1); `num_spawn_by` is the required count; `y_min`/`y_max` and `spawn_by` always refer to the `place_on` node, ignoring `place_offset_y`; simple decorations take `height`/`height_max` (random height column) and `param2`/`param2_max`; density is `fill_ratio` or a 2D `noise_params` per surface node — [lua_api.md 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/doc/lua_api.md)

**Subterrane (MIT; utility for huge caverns)**
- Cavern layers registered with `y_max`/`y_min` and thresholds, "warrens" (spongy passage regions around caverns, `warren_threshold` "lower numbers make tighter, less-connected warren passages"), `solidify_lava` (lava at cavern edges becomes obsidian), and `columns` for "truly enormous dripstone formations": radius 4..10 (default min 4; "going lower that this can increase the likelihood of 'intermittent' columns with floating sections"), `weight` controls taper ("Lower values create a more variable, tapered stalactite/stalagmite combination whereas a value of 1 produces a roughly cylindrical column"), up to 50 per region of 4 × 4 mapchunks. `on_decorate` receives lists of cavern floor and ceiling node indices — [Subterrane README](https://github.com/minetest-mods/subterrane/blob/master/README.md)
- `register_stalagmite_nodes` registers four nodes `_1` (thinnest) to `_4`; small stalactites/stalagmites are "generally no more than 5 nodes tall"; `big_stalagmite`/`big_stalactite` are "three nodes in diameter (with a five-node-diameter 'root')" — [Subterrane README](https://github.com/minetest-mods/subterrane/blob/master/README.md)
- The four nodeboxes are full-height square posts of half-width 1/16, 2/16, 4/16 and 6/16 of a block (widths 2, 4, 8, 12 sixteenths); the thinnest adds 100 % fall damage and the next 50 % (`fall_damage_add_percent`); nodes get a random 90° rotation (`param2`), are only written into air ("we don't want these poking into water"), and stalagmites start one size blunter at the tip than stalactites ("stalagmites are blunter than stalactites") — [Subterrane features.lua](https://github.com/minetest-mods/subterrane/blob/master/features.lua)
- The big stalagmite is a stepped cone: a radius-3 disc foundation (r² ≤ 9) sunk 2 nodes into the floor, radius-2 up to 1/5 of the height, radius-1 (a plus shape) up to 3/5, then a 1-node shaft to the top — [Subterrane features.lua](https://github.com/minetest-mods/subterrane/blob/master/features.lua)

**caverealms_lite (BSD-style licence)**
- Biome chosen by a single 2D noise (spread 200) with thresholds: moss, fungal, algae, glaciated, and "deep realms" below a depth (`DEEP_CAVE`, default noted −7000): deep glaciated, salt crystal, glow obsidian, coal, and a rare "Dungeon Master's Lair"; each biome has its floor node (e.g. `stone_with_moss`, `stone_with_lichen`) — [caverealms_lite biomes doc](https://github.com/Ezhh/caverealms_lite/blob/master/docs/caverealms_lite_biomes.txt), [init.lua](https://github.com/Ezhh/caverealms_lite/blob/master/init.lua)
- Per floor/ceiling node chances: stalagmites 0.002, stalactites 0.003, glow crystal formations 0.007, glow gems 0.03, mushrooms 0.04, glow worms 0.03, giant mushrooms 0.001, icicles 0.035; heights: stalagmites 6..15, stalactites 6..20, glow crystals 5..9, crystal stalactites 6..13; the stalagmite uses the same stepped-cone profile (radius 3 base, 2 to 1/5, 1 to 3/5, then a single column) — [caverealms_lite init.lua](https://github.com/Ezhh/caverealms_lite/blob/master/init.lua), [functions.lua](https://github.com/Ezhh/caverealms_lite/blob/master/functions.lua)
- caverealms uses `math.random` for these decisions (not a position hash) — [functions.lua](https://github.com/Ezhh/caverealms_lite/blob/master/functions.lua)

**dfcaverns (MIT)**
- Seven layered cavern levels (fungal forests of Tower-Caps and Fungiwood at the top, then Goblin Caps/Spore Trees, Black Caps/Nethercaps with "enormous glowing crystals" in caves too dry for life, the Sunless Sea, oil and magma below (magma sea default about −2800), then "Slade" foundation and a Primordial layer); stalactites/stalagmites range "from single-node spikes to 'mountainous behemoths'" tens of metres across and hundreds tall; light comes from cave moss, hanging glow worms, Torchspines and glowing crystals — [ContentDB dfcaverns](https://content.luanti.org/packages/FaceDeer/dfcaverns/)

### Inferences
- Both Luanti cave mods converge on the same speleothem profile: a wide root that sinks into the floor (hides the joint), a step down at about 1/5 and 3/5 of the height, and a 1-block (or thinner nodebox) tip. Subterrane's 4 nodebox widths (12/16 → 2/16) are a direct template for a cartoon "base / middle / frustum / tip" set within one block column.
- caverealms' `math.random` makes output depend on generation order; our pure, order-independent rule requires a position hash per decoration (as Veloren's `RandomField`/`RandomPerm` do).
- Luanti's "aligned floor and ceiling" flag is the same trick as Veloren's shared stalactite/stalagmite column noise: pairs read as one formation.

### Gaps
- Luanti's v7/valleys/carpathian C++ for cave liquids beyond `node_cave_liquid` was not re-read (the earlier report covers caverns and tunnels).

## Terasology, Cube World, Teardown and others (short)

### Takeaway
Nothing substantial and primary was found on caves in these games within this pass.

### Cited Findings
- Terasology has a "Caves" module adding configurable caves; a forum post mentions ridged noise used so caves continue across chunk boundaries, and wishes for smaller cave tendrils and performance work — [Terasology forum (search snippet)](https://forum.terasology.org/threads/caves.1103/)
- A small Rust crate, `roxlap-cavegen` 0.1.1, classifies voxels as air or solid by comparing the distance to the nearest "air" seed and nearest "solid" seed (a two-class Voronoi), with a vertical anisotropy factor (> 1 gives caves wider than tall) and an optional Perlin offset of about ±1.2 voxels; seeds are scattered over the whole volume with SplitMix64, and naive cost is O(area × height × seeds) ("minutes on one core" at 256² with 128 seeds) — [docs.rs roxlap-cavegen worley.rs](https://docs.rs/roxlap-cavegen/0.1.1/src/roxlap_cavegen/worley.rs.html)

### Inferences
- The two-class Voronoi idea becomes chunk-independent if seeds are hashed per coarse cell (jittered point per cell, 3×3×3 neighbourhood search), like Veloren's jittered node grid; vertical anisotropy is a direct "flat floors, wide chambers" lever.

### Gaps
- Cube World and Teardown cave generation: no primary source found (not searched in depth; low priority).

## Techniques beyond threshold noise: organic shapes, cleanup, walkable floors, entrances

### Takeaway
The engines that produce the cleanest caves avoid cleanup passes by construction: decorations are column offsets clamped inside the air range (Veloren), floors are biased flat by asymmetric profiles and capped bumps, and entrances are deliberately faded (no stalactites or ceiling cover within 32 blocks of the surface) and marked by surface landmarks (Hytale ash trees). Domain warping gives organic shapes at the cost of 2-4 extra noise evaluations per sample.

### Cited Findings
- Domain warping: evaluate `f(p + h(p))` where `h` is itself noise; one level uses two extra fbm calls for the offset vector, two levels four, each scaled by 4.0 in the examples; it gives "a pretty organic quality"; the intermediate warp vectors can drive colouring — [Inigo Quilez, Domain Warping](https://iquilezles.org/articles/warp/)
- Sliver warning from practice: Subterrane notes that column radii below 4 nodes increase "intermittent" columns "with floating sections" — [Subterrane README](https://github.com/minetest-mods/subterrane/blob/master/README.md)
- Flat floors / rounded vaults in Veloren: floor bumps capped at 4 blocks and 20 % of the cavern height; ceiling cover thickening towards the walls with exponent 3.33; stalactites scaled down in narrow tunnels so they never block them; structures cancelled where tunnels intersect — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Entrances: Veloren fades stalactites, ceiling cover and bumps to 0 within 32 (16 for bumps) blocks below the surface and places no floor sprites where the sky is above — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs); Hytale marks caves with trees that probe for empty space below — [Hytale blog, Jan 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- Cellular-automata caves (Johnson, Yannakakis, Togelius, 2010) produce "playable and well-designed tunnel-based maps" for an infinite cave game — [paper PDF](https://www.um.edu.mt/library/oar/bitstream/123456789/22895/1/Cellular_automata_for_real-time_generation_of.pdf) (summary from a search snippet; the PDF text could not be extracted here)

### Inferences
- For a pure 3D density field on a 4×8×4 lattice, a "cleanup" that stays order-independent must itself be a pure function of position: e.g. evaluate the density at the 6 neighbours (cheap from the interpolated lattice, also across chunk borders) and fill air cells with fewer than k air neighbours / carve solid cells with fewer than k solid neighbours. This removes 1-block slivers and pinholes without a flood fill. Removing whole floating fragments needs a connectivity search, which is not chunk-local; avoid creating them instead (minimum feature size above the lattice cell, as in the earlier report).
- Walkable floors in a 3D-noise cave: add a vertical bias that increases density near the bottom of each cavity (Veloren's −0.3h/+1.35h asymmetric profile, roxlap's vertical anisotropy, Minecraft's floor levels in the earlier report), cap floor noise amplitude (Veloren: ≤ 4 blocks), and place decoration only on detected floors (air above solid), as all four engines do.
- Big chambers read better with a rounded vault (ceiling cover thicker near walls) and few, large speleothems scaled by chamber height (Veloren: length 8 + 0.4 × height), rather than many small spikes.
- Domain warping is affordable if applied to the coarse lattice (each warp level adds 2-3 noise samples per lattice point, not per voxel).

### Gaps
- No primary PCG paper specifically on 3D voxel cave cleanup or floor flattening was found; the CA paper's parameters could not be read here.
- Red Blob Games has no cave-specific article that was found in this pass.

## Speleothem block design in stylised voxel art

### Takeaway
Shipped stylised games build speleothems in two scales: small one-block decorative pieces (Hytale's Small/Large models, Subterrane's 4 thicknesses, Minecraft's 5 thickness states as an external reference) that taper to a point over 1-4 blocks, and large formations built from full blocks as stepped cones scaled to the chamber (Veloren's noise cones, Luanti mods' radius 3→2→1→column). Both are textured from the surrounding rock so they read as part of the cave, with biome tints and sparse glow for colour.

### Cited Findings
- Hytale: one model per size, rock texture reused, up/down variant, random 90° yaw, dedicated hitbox, needs a full supporting face — [hytale.isaacguru.com Slate Large](https://hytale.isaacguru.com/wiki/hytale/Rock_Slate_Stalactite_Large), [Ocean Clay Small](https://hytale.isaacguru.com/wiki/hytale/Soil_Clay_Ocean_Stalactite_Small)
- Subterrane: four square posts 12/16, 8/16, 4/16, 2/16 wide, full height, random rotation, sharper tips deal fall damage — [Subterrane features.lua](https://github.com/minetest-mods/subterrane/blob/master/features.lua)
- Minecraft (external reference for the state model only): pointed dripstone has `thickness` states `tip_merge`, `tip`, `frustum`, `middle`, `base` and `vertical_direction` `up`/`down`; collision boxes differ per piece — [Minecraft Wiki, Pointed Dripstone](https://minecraft.wiki/w/Pointed_Dripstone)
- Veloren: large cones of ordinary voxels, stalactite length 8 + 0.4 × cavern height (more in sandy/icy caves), stalagmites 0.4 × that, coloured per biome with occasional glowing voxels; crystal clusters 8-48 long, radius 2-4.5, five crystals, pale pink to blue — [cave.rs v0.18.0](https://gitlab.com/veloren/veloren/-/blob/v0.18.0/world/src/layer/cave.rs)
- Luanti cave mods: large formations 6-20 nodes with a radius-3 root; glowing crystals as separate formations 5-13 nodes; light in caves from moss, glow worms, crystals — [caverealms_lite](https://github.com/Ezhh/caverealms_lite/blob/master/init.lua), [dfcaverns](https://content.luanti.org/packages/FaceDeer/dfcaverns/)

### Inferences
- Against a 1.8-block player: a 1-block small piece reads as "decor" (ankle to waist), a 2-3 block tip/middle/base stack reaches head height and starts to read as an obstacle, and anything taller than ~4 blocks should be a full-block stepped cone (generated as terrain, like Veloren) with a thin tip model on top so the silhouette still ends in a point.
- For the Hytale-soft cartoon look: reuse the parent rock texture (soft, low-contrast), taper in 3-4 clear steps rather than a smooth cone (matches faceted low-poly), keep a 90° random yaw for variety, add a slight lighter tint at tips (wet calcite) instead of high-contrast detail, and reserve saturated colour and emission for biome-specific variants (crystal, ice, mushroom glow) used sparingly, as Veloren's 0.5-10 % glow chances do.
- A data-driven way that fits our block families: a `speleothem` shape family with 4 thickness pieces (base, middle, frustum, tip) × up/down × per-rock texture, plus a worldgen feature that stacks them from a per-column hashed height; thickness chosen from the position in the stack (like Subterrane), not from neighbour updates.

### Gaps
- No primary art-direction text from Hypixel or other studios on how they make speleothems "read" was found; the design inferences above are mine.
- Exact pixel dimensions of Hytale's or Minecraft's speleothem models were not obtained.
