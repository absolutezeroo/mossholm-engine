# Free block models: formats, meshing, light, far view, validation, tools

State as of 2026-12-25. Source code was read at these heads: Sodium `aa9d23a023` (2026-12-18), Fabric API `005c6718f5` (2026-12-22), Luanti `15baa4508b` (2026-12-22), vsapi `d0919cfa0a` (2026-12-14), Voxy `1db539c05e` (2026-12-09), Blockbench `a9603c8f14` (2026-11-30), blockbench-plugins `50064fd48c` (2026-12-19). Links go to the branch, so line contents may move. Latest Minecraft Java release seen: 26.4.1 (2026-12-17, resource pack version 104) — [misode/mcmeta version.json](https://raw.githubusercontent.com/misode/mcmeta/assets/version.json).

"Cited Findings" are sourced. "Inferences" are the researcher's own, including every byte total that is computed.

## Formats and limits: what can a pack declare?

### Takeaway
Every engine studied except Luanti and Vintage Story restricts block models to cuboids (plus zero-thickness planes) with a rotation. A slope is a rotated cuboid, never a free triangle. All keep a hard spatial bound around the cell. Java dropped its rotation limits in two steps (1.21.6, then 1.21.11).

### Cited Findings

**Minecraft Java (block model JSON)**
- `elements` is a list of cuboids with `from`/`to` between -16 and 32 (3 blocks per axis, in 1/16 units, floats allowed); a face left out is not drawn — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- Rotation history: one axis in 22.5° steps from 14w07a; multiples of 22.5° no longer required from 25w16a (1.21.6); several axes at once and no ±45° limit from 25w46a (1.21.11) — [Minecraft Wiki, Model, history](https://minecraft.wiki/w/Model)
- New form since 25w46a: float `x`, `y`, `z` in degrees, applied X then Y then Z. The old `axis`/`angle` still works and wins if both are present. Rotation does not change face names, so culling still uses the original direction — [Minecraft Wiki, 25w46a](https://minecraft.wiki/w/Java_Edition_25w46a)
- `rescale` stretches the faces by `1/cos(angle)` so that a rotated plane still spans the block — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- Per face: `uv` (derived from the position if absent; inconsistent outside 0–16), `texture`, `cullface` (hides the face when that side is covered, and also chooses the side the light is read from), `rotation` in quarter turns, `tintindex` — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- Per model: `ambientocclusion`. Per element: `light_emission` 0–15 (since 1.21.2) — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- `shade` was removed in 26.3 snapshot 3 and replaced by `shade_direction_override` (one of six directions) — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model). Confirmed by two independent files: the vanilla `cross` model had `"shade": false` [in 1.21.4](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-assets/assets/minecraft/models/block/cross.json) and has `"shade_direction_override": "up"` [now](https://raw.githubusercontent.com/misode/mcmeta/assets/assets/minecraft/models/block/cross.json); Blockbench converts `shade: false` to `up` for projects at 26.3 or later — [java_block.ts](https://github.com/JannisX11/blockbench/blob/master/js/formats/java/java_block.ts)
- Since 26.1 snapshot 7 any block model may use cutout or translucent textures; a texture entry may carry `force_translucent` — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- The vanilla `cross` model is two zero-thickness elements (from 0.8 to 15.2), each turned 45° about Y with `rescale`, each with **two** opposite faces, no `cullface`, `ambientocclusion: false` — [cross.json](https://raw.githubusercontent.com/misode/mcmeta/assets/assets/minecraft/models/block/cross.json)

**Minecraft Bedrock (`minecraft:geometry`)**
- A custom block is limited to 30×30×30 pixels, placed within 30 pixels of the origin on each side, with at least 1 pixel inside the base 16×16×16 cell on every axis — [Microsoft Learn, Advanced Block Visuals](https://learn.microsoft.com/en-us/minecraft/creator/documents/customblockoversized)
- Reserved shapes: `minecraft:geometry.full_block` and `minecraft:geometry.cross`. The page also names `minecraft:geometry.full_cube` as the most efficient path for 1×1×1 blocks (the page uses both names; not resolved) — [Microsoft Learn, geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry)
- `bone_visibility` (Molang allowed), `uv_lock` (1.21.100; the boolean form is recommended for performance), `culling` (1.20.60), `culling_shape` (1.26.30) — [same page](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry)
- Material instances: at most 64 per block. Render methods `opaque`, `double_sided`, `blend`, `alpha_test` (culling of back faces off), `alpha_test_single_sided`, and `*_to_opaque` variants that turn opaque in the far render. `face_dimming` toggles direction shading. `ambient_occlusion` is a float 0–10 (an exponent) since format 1.26.20 — [Microsoft Learn, material_instances](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_material_instances)
- `random_offset` (1.21.100+): a range and a step count per axis, by position; it moves the collision box, the selection box and the geometry together. `embedded_visual` gives the look inside a flower pot — [Bedrock Wiki, block components](https://wiki.bedrock.dev/blocks/block-components) (community)

**Vintage Story (shape JSON)**
- An element has `From`, `To`, `RotationOrigin`, `RotationX/Y/Z` (free doubles), `ScaleX/Y/Z`, `Shade`, `GradientShade`, `RenderPass`, `ZOffset`, `ClimateColorMap`, `SeasonColorMap`, `DisableRandomDrawOffset`, and nested `Children` — [ShapeElement.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Model/Shape/ShapeElement.cs)
- A block's shape may also be OBJ or embedded glTF (`EnumShapeFormat`: VintageStory (recommended), Obj, GltfEmbedded), with random `Alternates`, `Overlays`, `Scale`, `SelectiveElements` — [CompositeShape.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Model/Shape/CompositeShape.cs)
- Draw types include `JSON` ("most likely" the one for custom shapes), `Cube`, `Cross`, `CrossAndSnowlayer`, `SurfaceLayer` — [EnumDrawType.cs](https://github.com/anegostudios/vsapi/blob/master/Client/Render/EnumDrawType.cs)
- `RandomDrawOffset` shifts by a hash of the block's X and Z in 12 steps; when set, the selection box shifts with it — [Block.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs)
- Wind is per vertex: 4 bits of mode (weak, normal, leaves, bend, tall bend, water, fruit...) and 3 bits of data — [VertexFlags.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/VertexFlags.cs)

**Luanti**
- `mesh` draw type: static models only; glTF or OBJ recommended; the node's centre is the origin; `visual_scale` applies — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- At most 6 textures per mesh node (extra material slots reuse the sixth) — [content_mapblock.cpp, drawMeshNode](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp)
- `plantlike` with `paramtype2 = "meshoptions"`: five closed layouts (x, +, * with 3 planes, # with 4, # leaning outwards) plus flags for horizontal variation, 1.4× size, random drop of up to 1/8. `firelike` draws up to 6 planes. `plantlike_rooted` is a cube with a plant above it — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- `nodebox` coordinates should stay in ±1.45 "to avoid collision issues" (a soft limit) — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)

**Hytale (`.blockymodel`)**
- Two primitives only: cubes and quads. No triangles, no spheres. 32 px per unit for blocks and props, 64 for characters. Texture sides are multiples of 32 px. Stretch kept between 0.7× and 1.3× — [Hytale, An introduction to making models](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale) (official)
- At most 255 nodes. A group is a node; its first unrotated cube is free; every other cube or quad is one. UV size is tied to the face size — [Blockbench Hytale plugin](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/about.md)
- A node carries a quaternion `orientation` and a shape (`box` or `quad`) with `stretch`, `visible`, `doubleSided`, `shadingMode` (`standard`, `flat`...) — [hytale_plugin.js](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/hytale_plugin.js)

**Blockbench `.bbmodel`**
- Its own documentation says it is mainly an internal project format, has no complete specification, may break in the future, and advises loader authors to write a separate custom format through a plugin — [Blockbench, The .bbmodel format](https://www.blockbench.net/wiki/docs/bbmodel)

### Inferences
- "Cuboid + rotation + optional zero thickness" is the common subset. It covers crossed planes, tilted panels and sloped roofs, and gives a natural bound: 6 quads per element.
- A true wedge (triangular sides) cannot be expressed as one cuboid. Creators approximate it with a rotated thin box. An engine that wants clean slopes needs its own primitive.
- Java's face names staying unrotated is a trap to avoid: with free rotation a `cullface` no longer says where the face really lies. An engine should derive it from the final geometry.

### Gaps
- No official Hytale schema found. Community pages disagree on the plant draw type's name (`Cross` or `Plant`) and on the meaning of `HitboxType`; not used here.
- The Mojang changelog for 26.3 snapshot 3 could not be opened (timeout). The `shade` change rests on the wiki, the vanilla file and Blockbench.
- Whether Java rejects or clamps elements outside -16..32 was not verified in code.

## Meshing: how models enter the chunk mesh, and what it costs

### Takeaway
Everyone bakes the model once per state, then copies its quads into the chunk mesh with an offset, a light and a tint. Models are never greedy-merged. Culling is by whole face against a neighbour's covered side. The cost is linear in quads: crossed plants are the worst case because every one of them is unmergeable and never hidden.

### Cited Findings

**Baking and culling**
- Sodium goes quad by quad: cull test, tint, light, then a push to the chunk's buffer; a position-seeded offset is added to the vertices — [BlockRenderer.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/compile/pipeline/BlockRenderer.java)
- Quads are grouped by facing in 7 groups: six axis directions and `UNASSIGNED` — [ModelQuadFacing.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/model/quad/properties/ModelQuadFacing.java). At draw time whole groups facing away are skipped, but the unassigned group is always drawn, "since we can't check it" — [DefaultChunkRenderer.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/DefaultChunkRenderer.java)
- Fabric's helper sets the cull face automatically when a square lies on the block's side (depth about 0, within an epsilon) and clears it otherwise — [MutableQuadView.java](https://github.com/FabricMC/fabric/blob/HEAD/fabric-renderer-api-v1/src/client/java/net/fabricmc/fabric/api/client/renderer/v1/mesh/MutableQuadView.java)
- Bedrock culls by data: a rule names a bone, optionally a cube and a face, a direction and a condition (`default` = full opaque neighbour, `same_block`, `same_block_permutation`, `same_culling_layer`) — [Microsoft Learn, block culling](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockcullingreference/examples/blockcullingrules/block_culling). What the block hides of its neighbours is separate (`culling_shape`, default empty) — [geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry)
- Vintage Story declares it per side: `sideopaque` (hides the neighbour's face), `sideao`, `sidesolid`, and a `faceCullMode` — [VS Wiki, Block JSON properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties) (page marked outdated)
- Luanti's `drawMeshNode` clones the mesh, rotates it, lights each vertex and appends everything: there is no test against the neighbours — [content_mapblock.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp)

**Double-sided planes**
- Java stores two opposite quads per plane, 4 quads for a cross — [cross.json](https://raw.githubusercontent.com/misode/mcmeta/assets/assets/minecraft/models/block/cross.json)
- Luanti emits one quad per plane, 2 for a cross — [content_mapblock.cpp, drawPlantlike](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp). Bedrock's `alpha_test` turns back-face culling off — [material_instances](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_material_instances)

**Vertex formats**
- Sodium: 20 bytes. Position 3×20 bits over a range of 32 blocks starting at -8; colour with the shade and AO multiplied in; UV 2×15 bits plus a bias sign; light, material and section bytes. There is no normal — [CompactChunkVertex.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/vertex/format/impl/CompactChunkVertex.java)
- Sodium once went back to this 20-byte format from a smaller one to fix lighting bugs, accepting a slight slowdown — [Modrinth, Sodium version notes](https://modrinth.com/project/AANobbMI/version/rUXIwGKA) (read through a search extract)
- Vintage Story: 34 bytes per vertex counting its share of indices (5 floats, colour, flags, about 6 of indices) — [MeshData.cs](https://github.com/anegostudios/vsapi/blob/master/Client/Model/Mesh/MeshData.cs). The normal is 12 bits, 4 per axis (sign and 3 bits), with one unused code meaning "unshaded" — [VertexFlags.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/VertexFlags.cs)
- Indigo (intermediate, not GPU): 8 words, 32 bytes per vertex, float positions, one packed normal — [EncodingFormat.java](https://github.com/FabricMC/fabric/blob/HEAD/fabric-renderer-indigo/src/client/java/net/fabricmc/fabric/impl/client/indigo/renderer/mesh/EncodingFormat.java)

**Transparency**
- Sodium classifies each section: no sorting, static order, static topological order, or dynamic re-sorting — [SortType.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/translucent_sorting/SortType.java). Only the translucent pass goes through the sorter — [BlockRenderer.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/compile/pipeline/BlockRenderer.java)
- Luanti puts transparent triangles in a BSP tree per map block, walked from the camera — [mapblock_mesh.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/mapblock_mesh.cpp). It documents `blend` as having a performance cost and `clip` as the choice for all-or-nothing alpha — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)

**Creator-facing cost advice**
- Hytale: as simple as possible, geometry only for the silhouette; scenes can reach several million triangles a frame, and triangle count is a major cause of lost FPS — [Hytale, modelling article](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Vintage Story warns that many blocks with `randomizeRotations` in a chunk slow its updates — [VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

**This repository, for comparison** (read in the working tree)
- The terrain vertex is 12 bytes: position in sixteenths, 10 bits per axis (0..=512); face 3 bits, normal and UV derived from the face. Face values 0–5 are the directions, 6 a flowing top, 7 a displaced or finely turned vertex: all 8 values are taken — `crates/game_client/src/terrain/vertex.rs`, `docs/adr/0022-block-appearance.md`
- A view distance of 32 keeps 25 to 50 million terrain vertices on the GPU — `docs/adr/0022-block-appearance.md`

### Inferences
- **Computed cost of a cross here**, at 12 bytes a vertex and `u32` indices (72 bytes a quad): 288 bytes with Java's 4 quads, 144 with 2 quads and culling off. A 32×32 surface fully planted: about 295 KB or 147 KB, against one 72-byte quad for a flat greedy top.
- **Computed worst case**: at view distance 32 (65×65 columns, 4.3 million surface cells), 25 % planted with 4-quad crosses is about 17 million vertices and 311 MB. That is a third to two thirds of the vertices the client already keeps. Two quads per cross plus a distance cut matter more than the vertex layout.
- **Crossed planes already fit the 1/16 position grid.** A diagonal with ends at 1 and 15 sixteenths is within 0.2/16 of Java's (0.8 and 15.2). So does any slope whose corners sit on the grid. What does not fit is the normal and the UV, both derived from a face index that has no free value.
- **Free angles do not fit.** A 22.5° corner is off the grid; rounding it to 1/16 opens cracks and bends planes. Options: (a) limit models to corners on the 1/16 grid, (b) a second mesh and pipeline for model quads with a wider vertex, for example 20 bytes: finer position, 12 to 16-bit normal, explicit UV, light. Option (b) leaves the cube path untouched and pays only where models are used. Recommended.
- Models that leave their cell need negative chunk coordinates and coordinates over 512. The present 0..=512 range cannot hold them; Sodium keeps an 8-block margin for this.
- Group model quads by facing, or accept that oblique ones are always drawn, as Sodium does.
- Cutout, not blending, should be the default for plants: it needs no sorting.

### Gaps
- **No reliable published measurement of dense vegetation in a voxel engine was found** (frame time or memory per plant). Search results were anecdotes from other engines. The figures above are computed and need a bench here.
- Vanilla Java's current chunk vertex size was not verified.

## Light and ambient occlusion on shapes that are not cubes

### Takeaway
Three levels exist: one light value per block ("flat"), interpolation of the block's eight corners, and a blend weighted by the normal. Plants are deliberately lit as if they faced up, or not shaded by direction at all, so that both planes look alike and match the ground.

### Cited Findings
- Sodium, flat: a quad with a cull face, or lying on the cell's side, reads the light of the cell in front; any other quad reads the light of its own cell — [FlatLightPipeline.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/model/light/flat/FlatLightPipeline.java)
- Sodium, smooth: a fast path for full aligned faces; corner weights for partial ones; for inset faces a blend of the inner and outer light by depth; a separate path for irregular quads. Face data is cached per block so several quads share it — [SmoothLightPipeline.java](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/model/light/smooth/SmoothLightPipeline.java)
- Indigo, irregular quads: for each vertex, sample the face data on each axis the normal points to, weight by the squared normal component, then average the result with the maximum — [AoCalculator.java](https://github.com/FabricMC/fabric/blob/HEAD/fabric-renderer-indigo/src/client/java/net/fabricmc/fabric/impl/client/indigo/renderer/aocalc/AoCalculator.java)
- Fabric exposes the choice as a hint: `ENHANCED` (consistent on shapes vanilla cannot make) or `VANILLA` — [ShadeMode.java](https://github.com/FabricMC/fabric/blob/HEAD/fabric-renderer-api-v1/src/client/java/net/fabricmc/fabric/api/client/renderer/v1/mesh/ShadeMode.java)
- Luanti, smooth: light at the cell's 8 corners, then trilinear interpolation at each vertex, whatever the shape; the direct-sun boost uses the upward part of the normal — [content_mapblock.cpp, blendLight](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp)
- Luanti's plants pass a zero normal, which turns face shading off — [content_mapblock.cpp, drawPlantlikeQuad and drawQuad](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp)
- Java's cross: no AO, and shading direction `up` since 26.3 (`shade: false` before). The wiki says vanilla uses `up` for saplings and torches — [cross.json](https://raw.githubusercontent.com/misode/mcmeta/assets/assets/minecraft/models/block/cross.json), [Minecraft Wiki](https://minecraft.wiki/w/Model)
- GPU Gems ch. 7: grass normals parallel to the quads' vertical edges, so that lighting stays consistent with the ground on slopes; three crossed quads so it looks dense from any side; back-face culling off — [NVIDIA](https://developer.nvidia.com/gpugems/gpugems/part-i-natural-effects/chapter-7-rendering-countless-blades-waving-grass)
- Bedrock exposes both as data: `face_dimming` and the `ambient_occlusion` exponent — [material_instances](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_material_instances)

### Inferences
- Trilinear interpolation of 8 corner lights is the best fit here: one rule for every shape, no special case per orientation, 8 samples per cell, and it is continuous with neighbouring blocks. Indigo's blend is better on inset faces but heavier.
- A model that fills its cell with opaque parts gets dark corner samples if blocked cells count as zero. Luanti's corner function skips obstructed cells; the same care is needed.
- Declare the shading per element, as an override direction ("shade as up"), rather than a boolean. Java moved from the boolean to the direction, which suggests the boolean was not enough.
- Slopes should use their real normal. A 45° roof lit as "up" or "side" jumps in brightness next to its neighbours.

### Gaps
- Why Mojang replaced `shade` was not found stated.
- No timing of Indigo's enhanced path against the vanilla one was found.

## Far view and LOD

### Takeaway
Near the player: the real model. Further away: a simpler shape, or nothing with the plant's colour blended into the ground. Distant Horizons added real models to its nearest LODs only this month.

### Cited Findings
- Distant Horizons 3.4.0 (2026-12-03): "Add block model rendering" — [Modrinth API, versions](https://api.modrinth.com/v2/project/distanthorizons/version). In its config, `enableBlockModels` (default true) applies only to the highest-detail LODs, and `enableNonCollidingBlockModels` (default true) extends it to plants — [Config.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/blob/main/core/src/main/java/com/seibel/distanthorizons/core/config/Config.java)
- Beyond that, blocks without collision are skipped (`NON_COLLIDING` by default) and `tintWithAvoidedBlocks` (default true) gives their colour to the block below — [Config.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/blob/main/core/src/main/java/com/seibel/distanthorizons/core/config/Config.java)
- 3.5.0 (2026-12-24) announces a new vertex format cutting LOD video memory by about 66 % — [Modrinth, changelog](https://modrinth.com/mod/distanthorizons/changelog)
- Voxy rasterises each block state from six sides into 16×16 colour and depth images, then draws faces from them. Identical results share one model. A face hides its neighbour if it covers over 90 % and is nearly flush. A comment in the code notes that plants need double-sided quads — [ModelFactory.java](https://github.com/MCRcortex/voxy/blob/HEAD/src/main/java/me/cortex/voxy/client/core/model/ModelFactory.java), [SoftwareModelTextureBakery.java](https://github.com/MCRcortex/voxy/blob/HEAD/src/main/java/me/cortex/voxy/client/core/model/bakery/SoftwareModelTextureBakery.java)
- Vintage Story lets the author decide: `Lod0Shape` (extra detail close by, e.g. leaves), `Lod2Shape` (simplified, far, e.g. flowers), `DoNotRenderAtLod2` — [Block.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs). Three bands (short, medium, long), no distances given — [VS Wiki, Level of detail](https://wiki.vintagestory.at/index.php/Modding:Level_of_detail)
- Bedrock's `*_to_opaque` render methods turn cutout or blended textures opaque in the far render — [material_instances](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_material_instances)

### Inferences
- For a far view made of surface tiles, a model block needs only two derived facts: an average colour, and whether it counts as ground or only tints it. Both can be computed at load from the texture's opaque texels and the collision shape. No author work.
- Put model quads that hide nothing in their own mesh per chunk. They can then be dropped by distance without remeshing the cubes.

### Gaps
- Hytale: nothing found on what it does with block models at distance.

## Drawn model apart from collision and selection; untrusted models

### Takeaway
Bedrock, Luanti and Vintage Story all declare collision and selection as boxes apart from the drawn model (Java and Hytale were not checked). No engine studied publishes a full validation list for hostile models; the bounds below are assembled from their individual limits.

### Cited Findings
- Bedrock: `collision_box` up to 32 boxes, 0–16 on X and Z, up to 24 high; `selection_box` one box inside the cell; both independent of the geometry — [Bedrock Wiki](https://wiki.bedrock.dev/blocks/block-components) (community; the array form is listed for 1.26.70+)
- Luanti: `collision_box` and `selection_box` are box lists of their own; only `nodebox` nodes reuse the drawn boxes by default — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- Vintage Story: separate `collisionbox` and `selectionbox` — [VS Wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Luanti is the closest precedent for "a server sends the models": the client downloads media named by the server and checks a 20-byte SHA-1 — [clientmedia.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/clientmedia.cpp)
- Its glTF loader refuses 65,535 vertices or more per primitive, out-of-range indices, index counts not divisible by 3, unknown extensions and morph targets. A search of the file finds no check for NaN or infinite positions — [CGLTFMeshFileLoader.cpp](https://github.com/luanti-org/luanti/blob/master/irr/src/CGLTFMeshFileLoader.cpp)
- Published caps: 255 nodes ([Hytale plugin](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/about.md)); 64 materials ([Bedrock](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_material_instances)); -16..32 ([Java](https://minecraft.wiki/w/Model)); 30 px ([Bedrock](https://learn.microsoft.com/en-us/minecraft/creator/documents/customblockoversized))
- Blockbench stops following Java `parent` chains at 32 — [java_block.ts](https://github.com/JannisX11/blockbench/blob/master/js/formats/java/java_block.ts)

### Inferences
Checks to make once, at load, before any baking:
- **Size**: file bytes capped before parsing; elements per model; quads per state after baking; total distinct baked quads per content set.
- **Amplification**: the danger is per cell, not per model. A 255-element model has up to 1,530 quads; 32,768 of them in one chunk is 50 million quads. A cap **per chunk mesh** is needed too, with a fallback (draw the block's boxes or a plain cube).
- **Numbers**: integers in the data (positions in fixed fractions of 1/16, angles in steps) remove NaN and infinity by construction. If floats are accepted, test `is_finite` first, then the range.
- **Bounds after rotation**, not only `from`/`to`: a rotation about a distant origin throws the element out of the box.
- **Degenerate quads** (zero area) refused, or the normal becomes NaN. Zero thickness on one axis is legal; on two it is not.
- **UV** inside the texture; texture references resolved to a known layer; no paths.
- **Structure**: no unbounded `parent` or `children` nesting. Flat lists are simplest.
- **Gameplay honesty**: a model far larger or smaller than its selection box misleads players. Refuse or warn above a margin, and never let the model decide what the server collides with.
- A model that does not fill its cell must not hide neighbour faces. Compute coverage from the geometry; a pack's claim of opacity would let it open holes to see through terrain.

### Gaps
- No public report of an exploited malicious block model was looked for or found.

## What is better for creators: own data or import?

### Takeaway
Recommendation: the engine's own element list as the only runtime format, plus an offline importer from Java block JSON. Do not load `.bbmodel` at run time.

### Cited Findings
- Blockbench lists Java Block/Item (3×3×3 blocks, per-face UV, several textures, parents, rotation free since 1.21.6), Bedrock (bones, 3-axis rotation, one texture) and Generic formats — [Blockbench, formats](https://www.blockbench.net/wiki/blockbench/formats/). The page still says 1 rotation axis for Java cubes; the source code lifts that limit from 1.21.11 — [java_block.ts](https://github.com/JannisX11/blockbench/blob/master/js/formats/java/java_block.ts)
- Blockbench advises against depending on `.bbmodel` and for a plugin with its own format — [bbmodel docs](https://www.blockbench.net/wiki/docs/bbmodel)
- Hytale did exactly that: its own file format, edited through a Blockbench plugin with validation (node count, UV sizes), used by its own team — [Hytale plugin](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/about.md)
- Microsoft's Bedrock tutorials have creators export from Blockbench — [Advanced Block Visuals](https://learn.microsoft.com/en-us/minecraft/creator/documents/customblockoversized)
- Vintage Story recommends its own JSON over OBJ or glTF — [CompositeShape.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Model/Shape/CompositeShape.cs)

### Inferences
- Blockbench is the shared habit; the Java block format is its best-documented cuboid output and nearly the same model as an element list. An importer maps `from`, `to`, `rotation`, faces, `uv`, `cullface`, `tintindex` and `shade_direction_override` (or old `shade: false` → up).
- The importer can refuse or round what the engine does not take, with a message, once, on the author's machine. The runtime then parses one strict format. The repository already works this way for `.png.mcmeta` (`cargo xtask mossmeta`).
- Name common plants instead of making authors write them: a `cross` shorthand with a few closed options (planes, size, lean), as Luanti and Bedrock do. It is the cheapest to mesh and to validate, and most packs need nothing else.
- Suggested order: (1) `cross` and slopes with corners on the 1/16 grid; (2) general rotated elements in a separate model mesh; (3) the importer; (4) a Blockbench plugin only if creators ask.

### Gaps
- No survey of creators' tools was found; "habit" rests on the vendors' own documentation.
