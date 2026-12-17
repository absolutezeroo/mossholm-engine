# How games other than Minecraft put several shapes or materials in one grid cell

Scope: references for a voxel game that wants two half-blocks of different materials in one cell, each breakable on its own, and a full block placed on a bottom slab to fill the empty upper half as a half-block of its own material. Genre references only: designs are described, no code or assets are copied. Research date: 2026-12-17. Source code facts for Vintage Story were read from the public `anegostudios/vssurvivalmod` repository, `master` branch (last push 2026-12-14), not from a tagged release.

## Vintage Story: slabs, chiseling / microblocks, per-material variants

### Takeaway
Vintage Story has no "two slabs in one cell" rule: a slab is an ordinary block variant (`up`/`down`) that occupies the whole cell, one material per cell. Mixed materials in one cell exist only through chiseling: the cell becomes a block entity (`BlockEntityMicroBlock`) holding a 16x16x16 voxel grid compressed into a list of material-tagged cuboids plus a small per-cell material table (`BlockIds`), where any number of materials (8-bit index in the cuboid encoding) can coexist. The cost is a block entity per cell, per-cell meshing, per-cuboid collision boxes, and a drop model where the whole chiseled block drops as one item, not per material.

### Cited Findings
**Slabs (plain blocks)**
- `BlockSlab` and `BlockBehaviorSlab` only pick the `down` or `up` variant of the same block code at placement (by the clicked face / hit position) and always drop or pick the `down` variant; there is no merging of two slabs and no second material in the cell. Flipping swaps `rot` `up`/`down`. — [BehaviorSlab.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockBehavior/BehaviorSlab.cs); [BlockSlab.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Block/BlockSlab.cs)
- Slab/stair shapes per material are defined as JSON variant groups in the game's asset files (for example a `rock` variant group times a `rot` group); the collision box is chosen per variant (`collisionboxByType` with keys like `*-down`). — [Modding:Block Json Properties](https://wiki.vintagestory.at/index.php/Block_Json_Properties) (seen through the search result summary only; the asset JSON files themselves are not in the GitHub repository, so exact per-material slab counts were not verified)
- Numeric block ids are assigned at world load from string codes (e.g. `game:stone-granite`) and kept stable per world; the world save stores the code-to-id mapping under a `BlockIDs` key. So every generated variant (each material x each shape x each orientation) consumes a numeric block id. — [vsapi Block docs](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html); [Modding:VCDBS format](https://wiki.vintagestory.at/index.php/Modding:VCDBS_format)

**Chiseling (player-facing, wiki verified for 1.20.11)**
- Chiseling divides a block into "16x16x16 voxel subgrids"; chisel in main hand, hammer in off hand; F opens the tool menu; left click removes voxels, right click adds. — [Chisel (VS wiki)](https://wiki.vintagestory.at/Chisel)
- World setting `microblockChiseling` = `off` / `stonewood` / `all` (`/worldconfig microblockChiseling ...`). Functional blocks (firepits, clay ovens) and tilled ground cannot be chiseled. — [Chisel (VS wiki)](https://wiki.vintagestory.at/Chisel)
- Adding a material: drop a block from the inventory on the "+" slot ("Drop blocks here to add a material") in the chisel menu. Already chiseled blocks cannot be added that way; instead combine two chiseled blocks in the crafting grid (the lower block's materials are added to the upper one, the lower's shape is lost). The wiki shows a 4-material example and states no maximum. — [Chisel (VS wiki)](https://wiki.vintagestory.at/Chisel)
- Material budget: with partial blocks like slabs, you cannot place more voxels of a material than the block contains ("Out of material"). — [Chisel (VS wiki)](https://wiki.vintagestory.at/Chisel); implemented as `AvailMaterialQuantities` (a `ushort` voxel count per material, a full block = 16*16*16 = 4096) checked in `SetVoxel`, error code `outofmaterial`. — [BEChisel.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEChisel.cs)
- Chiseled blocks always drop themselves when broken (one item, attributes preserved), stack when identical, cannot be copied in survival, cannot be used in crafting; rotation is horizontal only; "added materials can only use their default rotation". — [Chisel (VS wiki)](https://wiki.vintagestory.at/Chisel)
- Liquid flows through a chiseled channel only if each layer between two faces has 33+ voxels removed. — [Chisel (VS wiki)](https://wiki.vintagestory.at/Chisel)

**Chiseling (data model, source code)**
- Per cell: `BlockEntityMicroBlock` with `int[] BlockIds` (the cell's material table, real block ids) and `List<uint> VoxelCuboids`. Each `uint` encodes one axis-aligned cuboid: min x/y/z (4 bits each), max-1 x/y/z (4 bits each) and a material index (bits 24..31, i.e. up to 256 materials per cell). (The in-file comment lists the bit order differently from the actual `ToUint` code; the code is authoritative.) — [BEMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEMicroBlock.cs)
- `AddMaterial` simply appends a new block id to `BlockIds` if absent (no explicit cap found besides the 8-bit index). — [BEChisel.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEChisel.cs)
- Editing: the cuboid list is expanded to a 16^3 bool array + 16^3 byte material array (`ConvertToVoxels` / `BeginEdit`), edited, then re-compressed by a greedy grow-in-X/Y/Z pass (`RebuildCuboidList`, `TryGrowX/Y/Z`) back into cuboids. — [BEMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEMicroBlock.cs)
- Persistence and sync: tree attributes `cuboids` (int array) and `materials` (block ids), plus `decorIds`, `emitSideAo`, `sideAlmostSolid`; on schematic import, material ids are remapped through the old block-id-to-code mapping. Block entity tree attributes are the standard VS server-to-client block entity sync path. — [BEMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEMicroBlock.cs)
- Converting a non-full block: when a non-cubic block is first chiseled, its collision boxes are turned into voxel cuboids (box * 16), so a slab becomes a half-filled microblock with one material. — [BEMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEMicroBlock.cs)
- What is chiselable: a block attribute `canChisel` overrides everything; otherwise non-cubic draw types are refused, decor blocks are refused, liquids refused outside creative, and `stonewood` mode allows only Wood/Stone/Ore/Ceramic materials (plus mudbrick). — [ItemChisel.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Item/ItemChisel.cs)
- Rendering/collision: one mesh per microblock entity (`GenMesh`, `MicroBlockModelCache`); selection and collision boxes are one box per cuboid (`RegenSelectionBoxes`); a face counts as "almost solid" for culling/attachment when 32 or fewer of its 256 edge voxels are missing; side AO emission is tracked per face. — [BEMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEMicroBlock.cs)
- Drops in code: blocks with attribute `dropSelf` drop the pick-block stack (the chiseled block with its data); the other microblock type (world-generated ruins) drops a few loose stones of the majority rock type, proportional to filled volume (`VolumeRel * 4`). — [BlockMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BlockMicroBlock.cs)
- Chisel tool modes exist as 1x, 2x, 4x, 8x brushes plus rotate, flip, rename (file names `OneByChiselMode` ... `EightByChiselMode`). — [Microblock folder](https://github.com/anegostudios/vssurvivalmod/tree/master/Systems/Microblock)
- Community view on half-height terrain blocks: players argue each top-layer material (rocks, ores, sand, gravel, dirt with its grass variants) would need its own half-block, drops are ambiguous, plants only spawn on full blocks; no developer replied. — [VS forum thread 11609](https://www.vintagestory.at/forums/topic/11609-half-height-terrain-blocks-gradual-elevation-changes) (community posts, 2023-2025)

### Inferences
- VS's answer to "two materials in one cell" is the general microblock, not a two-slot cell. For our design (exactly two half-blocks, each breakable separately, each dropping its own material) VS is the opposite trade-off: maximal freedom, heavy per-cell cost (a block entity, a private mesh, a material table, many collision boxes), and a whole-cell drop.
- The VS cuboid encoding (one `u32` per box with a material index into a tiny per-cell palette) is a compact idea worth noting: a two-half cell is the degenerate case "2 cuboids, 2 materials".
- "Break one material" does not exist in VS: you chisel voxels away (no drop of the removed material in survival is documented on the wiki; the material quantity is tracked but the wiki does not say removed voxels are refunded). Marked as an inference.

### Gaps
- Exact number of slab/stair variants per material in the shipped JSON assets (assets are not in the GitHub repo; not checked).
- Whether removed voxels refund material to the player in survival: not documented on the wiki page; not traced in code.
- Network packet format for microblock edits (client sends voxel edits to the server through `BEChisel` packets; details not read).

## Hytale (Early Access, 2026): block shapes, half blocks, mixed-material cells

### Takeaway
Everything found points to Hytale treating half blocks ("slabs") as separate block types per material (names ending in `_Half`), produced from a base material at a Builder's Workbench, placeable horizontally or vertically via a rotation mode; no source shows two materials in one cell, and a third-party guide states explicitly that different slabs cannot be mixed in one voxel. All of this is UNVERIFIED against official Hypixel Studios documentation.

### Cited Findings
- Official 2019 tech blog: block states are separate blocks (an opened door is "the 'opened door' block"), custom-model blocks come from Hytale Model Maker, transition textures are extra quads between different blocks; no mention of half blocks or multiple materials per block. The post is marked outdated. — [Exploring Hytale's block tech (2019-02-08)](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)
- "You can't currently mix different slabs within a single voxel"; Hytale's toolkit "cannot mix multiple slab types in the same block or chisel meshes down to sub-voxel detail". — [All Things How, updated 2026-01-21](https://allthings.how/?p=3041) (third-party guide, UNVERIFIED)
- Builder's Workbench converts a base material into shapes (full blocks, slabs, stairs, walls, roofs, fences) instead of separate recipes per variant. — [All Things How](https://allthings.how/?p=3041); [hostedgg building guide](https://hostedgg.com/wiki/hytale/building) (third-party, UNVERIFIED)
- Vertical half-slab placement is allowed in vanilla, but many slab textures appear rotated 90 degrees relative to the full block; a mod ships corrected slab versions. — [Better Half Slabs (CurseForge)](https://www.curseforge.com/hytale/mods/better-half-slabs) (mod page)
- Per-material half-block item ids exist, e.g. `Rock_Runic_Blue_Brick_Half`. — [hytale.isaacguru.com item wiki](https://hytale.isaacguru.com/wiki/hytale/Rock_Runic_Blue_Brick_Half) (fan wiki)
- An "Update 4" was reported to add about 500 blocks, including slabs/stairs/beams for rock types and gravel half blocks. — [G-Portal news](https://www.g-portal.com/en/news/hytale-update-4-en); [The Spike](https://www.thespike.gg/hytale/beginner-guides/hytale-update-4-part-5) (sources differ on scope; UNVERIFIED)
- Unofficial protocol/API listings show `BlockType` fields `variantRotation` (modes such as Wall, UpDown, Pipe, NESW), `randomRotation`, and a hitbox index referring to hitbox definitions under `Block/Hitboxes/`. — [hydex BlockType listing](https://hydex-pre.pages.dev/packages/com-hypixel-hytale-protocol/blocktype); [community modding docs](https://nevesb.github.io/hytale-modding-docs/reference/item-system/block-definitions) (unofficial, UNVERIFIED)
- Mods add quarter/three-quarter height blocks and extra slab materials (cloth, clay), confirming shapes are added as new per-material block types. — [Fractional Finishes](https://www.curseforge.com/hytale/mods/fractional-finishes); [ClothSlabs](https://www.curseforge.com/hytale/mods/clothslabs)

### Inferences
- Hytale appears to follow the "one block type per (material, shape), rotation as block state" model, the same family as Minecraft slabs, with a crafting station to keep recipes manageable; the ~500-block jump from adding shapes to rock types illustrates the id growth.

### Gaps
- No official Hytale documentation of block storage, rotation encoding, or whether slabs can stack into a double slab was found.
- Release/version of the observed behaviour (Early Access build numbers) not established from primary sources.

## Luanti (Minetest): nodeboxes, `paramtype2`, stairsplus microblocks

### Takeaway
A Luanti map position holds exactly one node (name -> content id, plus two 8-bit params); shapes are nodeboxes, orientation goes in `param2` (`facedir` = 24 rotations). Stairsplus (moreblocks) registers 49 shape nodes per material (7 micro, 7 panel, 10 slab, 16 slope, 9 stair), all `facedir`, which pushes servers toward the engine's registered-node limit; a fork exists specifically to register fewer nodes. No mixed-material node exists in the engine or in stairsplus.

### Cited Findings
- Node at a position = `{name=..., param1=..., param2=...}`; "param1 and param2 are 8-bit integers ranging from 0 to 255". — [Luanti API: Nodes](https://api.luanti.org/nodes/)
- `paramtype2`: `facedir` 0..23 (facedir/4 = axis direction, %4 = 90-degree step), `4dir` 0..3, `wallmounted` 0..7, `leveled` (nodebox top height = param2/64), `degrotate`, `color` (256-entry palette), `colorfacedir` (3-bit color + 5-bit facedir), `color4dir` (6-bit color + 2-bit 4dir), `colorwallmounted`, `none` (free use). — [Luanti API: Nodes](https://api.luanti.org/nodes/)
- Nodebox types: `regular`, `fixed` (list of boxes, rotated by facedir), `leveled` (height from param2), `wallmounted`, `connected` (per-side boxes chosen from neighbours). Box coordinates should stay within [-1.45, 1.45]. — [Luanti API: Nodes](https://api.luanti.org/nodes/)
- Stairsplus `register_all(modname, subname, recipeitem, fields)` registers stair, slab, panel, micro and slope nodes named `<modname>:{stair,slab,panel,micro,slope}_<subname><suffix>` and hooks them into the circular saw; `register_custom_subset` lets a mod register only some shapes. — [stairsplus API.md](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/API.md); [stairsplus init.lua](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/init.lua)
- Shape table: micro `"", _1, _2, _4, _12, _14, _15` (7); panel same 7; slab `"", _quarter, _three_quarter, _1, _2, _14, _15, _two_sides, _three_sides, _three_sides_u` (10); slope 16 variants (`""`, `_half`, `_half_raised`, `_inner`/`_inner_half`/`_inner_half_raised`, `_inner_cut`/`_inner_cut_half`/`_inner_cut_half_raised`, the same six for `_outer`, `_cut`); stair 9 (`""`, `_half`, `_right_half`, `_inner`, `_outer`, `_alt`, `_alt_1`, `_alt_2`, `_alt_4`). Counted 49 entries in `defs.lua` = 49 node registrations per material. Suffix numbers appear to be thickness in 1/16 of a block (inferred from the names; box sizes not read, UNVERIFIED). — [stairsplus defs.lua](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/defs.lua)
- All stairsplus nodes use `drawtype = "nodebox"` and default `paramtype2 = "facedir"`; groups like `wood`/`stone` are stripped and the nodes are hidden from the creative inventory unless configured. — [stairsplus common.lua](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/common.lua); [init.lua](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/init.lua)
- The repository README says it is primarily tested with Luanti 5.3.0 (repo last pushed 2026-07-21). — [moreblocks README](https://github.com/minetest-mods/moreblocks)
- A moreblocks fork on ContentDB is designed to reduce the number of registered nodes to avoid the node id limit, with a "legacy" mode added 2023-02-01. — [ContentDB rheo/moreblocks](https://content.luanti.org/packages/rheo/moreblocks/)

### Inferences
- Stairsplus is the clearest case of per-material shape explosion: N materials x 49 nodes. With ~100 cut materials that is ~4,900 content ids, a significant fraction of the engine's id space.
- Luanti's `param2` gives per-node orientation cheaply (24 rotations in 5 bits), so orientation does not multiply ids; shapes and materials do.

### Gaps
- Exact engine limit on registered nodes: commonly cited as 32768 (16-bit content id with the top range reserved, `MAX_REGISTERED_CONTENT`), but not confirmed from a primary source in this session; UNVERIFIED.
- Whether recent Luanti versions (5.10+) raised the limit: an IRC log mentions it as a possible solution, not confirmed. — [IRC 2025-03-25](https://irc.luanti.org/luanti/2025-03-25/text)

## Other games: Terraria, Space Engineers, Teardown, Dual Universe, Valheim, 7 Days to Die, Enshrouded

### Takeaway
None of these games lets two independently breakable materials share one grid cell in the way our design proposes. Terraria stores a shape (half block / slope) as a few bits on the tile, separate from its single block type, plus a separate wall layer; 7 Days to Die combines material "shape blocks" with a shared shape catalogue at runtime; Space Engineers registers each armor shape x weight x grid size as its own block; Teardown and Dual Universe are true multi-material voxel engines (sub-block voxels, not cells with parts); Valheim is free-placed prefabs with snap points.

### Cited Findings
**Terraria (Desktop 1.4.x)**
- Hammer cycles a block through six shapes: full, half-block, two floor slopes, two ceiling slopes; order may depend on neighbours. "Each tile can still only accommodate one block": no tile can hold two materials, even opposite slopes of stone and dirt. Half blocks/slopes since Desktop 1.2. — [Hammer (Terraria wiki)](https://terraria.wiki.gg/wiki/Hammer)
- Per tile: `TileType`, `HasTile`, `Slope`, `IsHalfBlock`, `BlockType` ("The Slope and IsHalfBlock of this tile combined, which can be changed by hammering"), `WallType` (separate wall layer), `TileColor`/`WallColor` paint, `LiquidAmount` (0..255) and `LiquidType`. — [tModLoader Tile struct docs](https://docs.tmodloader.net/docs/stable/struct_tile.html)

**7 Days to Die (V1.x)**
- Shape is chosen by holding Reload with the block in hand and picking in a radial shape menu. — [Sportskeeda](https://www.sportskeeda.com/esports/7-days-die-how-change-block-shapes) (secondary)
- A `blocks.xml` comment (quoted on the modding forum) says material "shape" blocks contain the material properties and "are then combined at run time with the shapes.xml shapes to produce all of the various block shape and material combinations"; `shapes.xml` has `ShapeCategories` (e.g. "Basic,Square") to restrict which shapes a material offers; a `SortOrder2` assigned in code keeps shapes in the same order for each material. — [TFP forums, "Extending an existing shape block"](https://community.7daystodie.com/topic/32942-extending-an-existing-shapeblock) (page returned 404 on fetch; quote taken from the search result, UNVERIFIED)
- 1.0 reportedly added 162 new shapes. — [DigiStatement](https://digistatement.com/7-days-to-die-how-to-change-block-shape/) (low-quality secondary, UNVERIFIED)

**Space Engineers**
- Armor exists as separate blocks per shape and per Light/Heavy and Large/Small grid, e.g. Half Light Armor Block vs Half Heavy Armor Block with different mass and integrity; a 2019 update added "10 shapes, 40 blocks total" (S + L grid, Light + Heavy). — [Space Engineers wiki: Armor block](https://spaceengineerswiki.com/Light_Armor) and Steam changelogs, seen through search summaries only (direct fetch failed; UNVERIFIED in detail)

**Teardown**
- Each object is its own voxel volume with an 8-bit palette: up to 255 materials per volume, one byte per voxel; the engine fills unused palette slots with precomputed shade variants, so a material with 2 shades x 4 steps uses 8 slots, "most objects in teardown actually only use a handful of materials". — [Voxagon blog, "Spraycan" (2020-12-03, developer Dennis Gustafsson)](https://blog.voxagon.se/2020/12/03/spraycan.html)

**Dual Universe**
- Voxel shapes are "regular geometric figures made out of a given Material"; no primary technical source on per-cell multi-material storage was retrievable (wiki returned HTTP 402). — [Dual Universe wiki: Voxel Technology](https://dualuniverse.fandom.com/wiki/Voxel_Technology?oldid=970) (search summary only)

**Valheim**
- Building pieces are free-placed prefabs that snap via per-piece snap points; holding Shift places without snapping (documented by mods describing vanilla behaviour). There is no block grid, hence no "cell". — [OCDheim mod](https://github.com/java-devil/OCDheim); [SnapPoints (Thunderstore)](https://thunderstore.io/c/valheim/p/Kriona/SnapPoints/) (mod pages)

**Enshrouded**
- Voxel-based building with material blocks on a grid; players request half blocks, 45-degree and triangle shapes, and note some material combinations behave inconsistently on the square voxel grid. — [Enshrouded feature upvote: more shapes](https://enshrouded.featureupvote.com/suggestions/524025/more-building-blocks-of-different-shapes-and-angles) (player requests; no official technical source)

### Inferences
- Terraria's model (one block type + a few shape bits per tile, plus an orthogonal wall layer) is the closest analogue to "shape as cell state, not as block id": shapes cost zero ids. It still allows one material per tile.
- The orthogonal "layer" idea (Terraria's wall layer, Luanti's param2) is the pattern behind a two-slot cell: a second independent slot per cell rather than a combined id.
- Teardown/Dual Universe show the opposite end (true multi-material voxels), which our design avoids on purpose.

### Gaps
- No primary source found for Dual Universe's per-voxel material storage or Enshrouded's voxel size and shape list.
- 7 Days to Die: no official `shapes.xml` documentation; exact number of shape x material combinations and block id limits not found.
- Space Engineers: current vanilla armor definition count not verified from Keen sources.

## Which games generate shape variants for every material, and the impact on id budgets

### Takeaway
Three patterns exist. (1) Register one id per (material, shape) and put orientation in a state field: Luanti stairsplus (49 nodes per material, explicit id-limit pressure), Vintage Story JSON variant groups (material x shape x orientation all become ids), Hytale (`*_Half` block types per material, ~500 blocks from one shapes update), Space Engineers (shape x weight x grid size). (2) Combine material and shape at runtime from two catalogues: 7 Days to Die (`blocks.xml` material shape-blocks x `shapes.xml`). (3) Keep shape out of the id entirely: Terraria (shape bits on the tile), Vintage Story chiseled blocks (geometry + per-cell material table in a block entity). No surveyed game stores two independently breakable half-block materials in one cell.

### Cited Findings
- Stairsplus: 49 registrations per cut material via `register_all`; a fork exists to register fewer nodes because of the node id limit. — [defs.lua](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/defs.lua); [ContentDB fork](https://content.luanti.org/packages/rheo/moreblocks/)
- Vintage Story: every variant is a block code mapped to a numeric id assigned at world load and stored per world. — [vsapi Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html); [VCDBS format](https://wiki.vintagestory.at/index.php/Modding:VCDBS_format)
- Vintage Story chiseled cells reference any number of existing block ids in a per-cell table and need no new ids. — [BEMicroBlock.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/Microblock/BEMicroBlock.cs)
- 7 Days to Die combines material and shapes "at run time". — [TFP forums](https://community.7daystodie.com/topic/32942-extending-an-existing-shapeblock) (UNVERIFIED, see above)
- Terraria shape lives in tile bits (`Slope`, `IsHalfBlock`), independent of `TileType`. — [tModLoader Tile](https://docs.tmodloader.net/docs/stable/struct_tile.html)
- Hytale shapes updates add many blocks per material set (~500 reported for Update 4). — [G-Portal](https://www.g-portal.com/en/news/hytale-update-4-en) (UNVERIFIED)

Comparison summary (facts from the findings above; "?" = not verified):

| Game | Cell holds | Second material/part | Targeting a part | Drop | Save / sync | Render / collision | Main cost |
|---|---|---|---|---|---|---|---|
| Vintage Story slab | 1 block id (`up`/`down` variant) | impossible | n/a | slab (`down` variant) | block id in chunk | variant shape + per-variant collision box | ids per material x shape x rot |
| Vintage Story chiseled | block entity: material table + cuboid list (16^3) | add via chisel menu / crafting combine | per voxel with chisel brush (1-8) | whole block as one item | BE tree attributes `cuboids`, `materials` | private mesh per cell, 1 box per cuboid | BE + mesh + boxes per cell |
| Luanti + stairsplus | 1 content id + param1 + param2 | impossible | n/a | the node | content id + params in mapblock | nodebox, facedir rotation | 49 ids per material |
| Hytale | 1 block type (half = own type) ? | impossible per third-party guide | n/a | ? | ? | rotation mode + hitbox index ? | ids per material x shape |
| Terraria | 1 tile type + shape bits + wall layer | wall layer only | hammer cycles shape | ? | per-tile fields | 6 shapes | none in ids |
| 7 Days to Die | 1 block (material x shape) | impossible | shape radial menu at placement | ? | ? | ? | runtime-combined variants |
| Space Engineers | 1 block per grid cell | impossible | n/a | ? | ? | per-definition model | definitions per shape x weight x grid |
| Teardown | voxel volume per object, 8-bit material per voxel | any voxel | per voxel (destruction) | n/a | ? | per-volume | 255-material palette |

### Inferences
- For our two-slot cell design, the evidence suggests storing shape/half as cell state (Terraria-style bits) rather than as per-material ids (stairsplus/VS/Hytale style) avoids id explosion; the second material then lives in a second slot, which no surveyed game does for plain blocks. Vintage Story's per-cell material table is the closest precedent for "two block ids in one cell".
- Per-part breaking with per-material drops has no direct precedent here: VS drops the whole chiseled block; Terraria and Luanti have only one material per cell.

### Gaps
- No surveyed game documents a "full block placed on a bottom slab becomes the top half of its own material" rule; this appears novel among the games checked (absence of evidence, not proof).
- Hytale and Enshrouded storage models remain unverified from primary sources.
