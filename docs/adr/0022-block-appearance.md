---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-08
decision-makers: project owner
consulted: research agents (reports/Block system.md, research_notes/Block system/block_textures_models.md)
---

# ADR-0022: Block appearance: 32×32 texture array, client-side appearance files, three render buckets, box models

## Context and problem statement

Blocks are drawn with a flat vertex colour (`BlockRegistry::color`). Textures, per-face textures (grass top and side), random variants, animated textures (water, fire), transparency (leaves, glass, water), emissive faces and non-cube blocks (slabs, torches, crafting tables) all need a data format, a GPU storage and a meshing path. ADR 0019 (biome tint) blends a tint per vertex. Packs must stay data, texture packs must not change rules, and the terrain must keep one shared material per render phase for batching.

## Decision drivers

- Visual quality for a cartoon voxel style, consistent with the characters' 1/32-block grid.
- Batching: the number of materials must not grow with the number of blocks.
- Greedy meshing compatibility (textures repeat across merged faces).
- Separation of gameplay (server, hashed) and appearance (client, overridable).
- Portability (Vulkan, DX12, Metal; WebGPU limits as a guard).

## Considered options

1. **Texture array** (`texture_2d_array`), one layer per texture or animation frame.
2. **2D atlas** with padding: bleeding at mips, no `Repeat` wrapping, so greedy quads need shader tricks.
3. **One material per block type**: breaks batching.

## Decision

Chosen option: **1**.

> Summary: in the context of a moddable cartoon voxel client, facing per-face, animated, transparent and non-cube blocks, we decided for a 32×32 sRGB texture array with CPU-built mipmaps, client-side appearance files separate from gameplay data, up to three meshes per chunk (opaque, cutout, translucent) and RON box models baked into chunk meshes, to keep batching and greedy meshing, accepting a layer-count limit and a translucent sort per chunk.

**Textures.** PNG, **32×32**, sRGB, in `content/<pack>/assets/textures/blocks/` (everything client-only of a pack lives under `assets/`, like Minecraft resource packs); animated textures are vertical strips of 32×32 frames. All layers go into one `texture_2d_array` loaded through Bevy 0.20's array layout; the loader refuses a pack set exceeding the device's `max_texture_array_layers` (guard: 256, the WebGPU minimum) with a clear error. Mipmaps are built on the CPU at load, per layer (Bevy's GPU mip generator rejects `Rgba8UnormSrgb`). Filtering (nearest magnification versus linear + anisotropy with a texel-sharpening shader) is chosen by a prototype.

**Appearance files.** Gameplay stays in `blocks/<name>.ron` (ADR 0021, synced and hashed). Appearance lives in `assets/blocks/<name>.ron`, client-side: per-face textures with shorthands (`all`, `top`/`bottom`/`side`, per face), an overlay layer (grass side), the faces the biome tint applies to, weighted random variants chosen by a position hash, animation frame time, emissive layer, optional model. A client texture pack overrides files by path; it never changes rules. Because a texture pack can make stone transparent (x-ray), the server must never send hidden ores once ores exist (Paper anti-xray model); that rule is added to `INVARIANTS.md` with the ores step.

**Vertex data.** `UV_0` = tiling coordinates in block units (greedy quads repeat), `UV_1` = texture layer + flags (rounded in the shader), `COLOR.rgb` = biome tint, `COLOR.a` = AO; the shader applies the tint only where the flags say (overlay, tinted faces). This **amends ADR 0019** (tint and AO were to be multiplied together into `COLOR`). No custom vertex shader at first; Bevy's mesh compression and a packed vertex format are measured later.

**Render buckets.** Each block declares `render: opaque | cutout | translucent` (gameplay file, because culling depends on it). A chunk gets up to three meshes sharing three material handles (`Opaque`, `Mask(0.5)`, `Blend`): batching holds in each phase. Translucent faces are sorted per chunk when needed (a mostly planar water surface needs none); order-independent transparency is an option to measure.

**Non-cube blocks.** A model is a RON list of **element boxes** (`from`/`to` on the 1/16 grid, per-face texture and UV, `cullface`, 90° rotations from the block state), the Minecraft/Luanti concept, baked into the chunk mesh by the async mesher; authored in Blockbench ("Java Block/Item" format) and converted by an import tool. Each block exposes a 6-bit "this face fully hides its neighbour" mask for culling. glTF models are reserved for animated block entities (chest lid), outside chunk meshes.

**Stages:** A textured cubes; B tint and overlay; C random variants and animated textures (our own wrapped time, Bevy's `globals.time` wraps hourly); D cutout and translucent buckets; E greedy meshing and mesh compression; F box models and the Blockbench importer; G only if measured (emissive masks, connected textures, packed vertex, client override packs).

**Amendment (2026-12-08, implementation of stage A and the default tint of stage B):** decisions the ADR left open, taken with the first textured cubes.

- **Appearance file syntax** (`AppearanceEntry`, `game_content`): `textures: all("stone")`, `top_bottom_side(top: .., bottom: .., side: ..)` or `faces(north: .., south: .., east: .., west: .., up: .., down: ..)`, compass names as in Minecraft (north = -Z, east = +X); `tint: (faces: [up], color: "#9aa82e")` is optional. A texture name is a file stem of the pack's `assets/textures/blocks/` (`[a-z0-9_]+.png`). Every block but `core:air` needs an appearance file; all errors are collected, unknown names point at their file and line.
- **Layers:** only the textures some block uses become layers, sorted by name, from layer 1; **layer 0 is an engine-made missing texture** (magenta and black checks) for any id without appearance. The cap is a fixed 256 layers (`MAX_TEXTURE_LAYERS`, the minimum of every wgpu limit tier) checked at validation, so a pack that loads on one machine loads on all; the device's real limit is only logged.
- **Filtering:** nearest magnification and minification, **linear between mip levels** (`NEAREST_MIPMAP_LINEAR`), `Repeat` addressing. Mips are averaged in linear light and weighted by alpha (transparent texels never bleed). Anisotropy needs all-linear filters (wgpu), so linear + anisotropy + a texel-snap shader stays a measured option, to be exposed as a client setting with the client configuration (step C5).
- **Tint before biomes:** the appearance file's colour is the block's default tint, written in `COLOR.rgb` and applied by the shader to the faces flagged `TINTED`; biome tint (ADR 0019) will replace the colour, not the flags. Overlays (grass side) wait for stage B proper.
- **Shader:** `ExtendedMaterial<StandardMaterial, TerrainExtension>`, not bindless (one shared instance batches anyway), forward path only, WESL source embedded in the binary (`embedded://`), since the asset server is rooted at the content folder. `COLOR.a` (AO) multiplies the albedo, as the flat colours did.
- **`color` stays in block definitions as the map colour** (`worldmap` example, future minimap); terrain rendering no longer reads it.
- Water, leaves and short grass have textures but no block yet: they need the cutout and translucent buckets (stage D) and cross models (stage F).

**Amendment (2026-12-08, first slice of stage C: random rotation):** large flat surfaces showed the texture grid.

- **Syntax:** `random_rotation: [up, down]` in an appearance file lists the faces whose texture turns by a random multiple of 90° (validated face names, an empty list is an error, default none). Rotations only, no mirroring: Minecraft's random `y` rotations, and a mirror would flip the light baked into textures.
- **Choice:** the mesher turns the face's UVs (never the AO, which stays on its geometric corner) by `game_voxel::random_quarter_turns(BlockPos)`, a fixed integer hash of the world position (murmur3 finalizer): the same per block whatever the chunk, session or platform, pinned by a test. No world seed: the look is purely visual, and the client must not learn the seed (it would predict ores). *Since the amendment of 2026-12-09 the fragment shader does the turning, with the same hash.*
- **Core pack:** dirt, sand and gravel turn on every face (no up direction); stone, cobblestone, ores and bedrock only on top and bottom (stones shaded from above, walls keep one light direction); grass top and bottom (sides wait for the overlay); oak log never.
- **Greedy meshing (stage E):** a randomly rotated face may merge only with faces of the same quarter turns, and must rotate inside each block cell; random rotation therefore cuts merging on those faces, unless the rotation moves to the shader (world-position hash). Decided with stage E. *Superseded by the amendment of 2026-12-09 below.*
- Still to do in stage C: weighted texture variants (animated textures: amendment of 2026-12-22).

**Amendment (2026-12-09, accepted by the owner on 2026-12-09: random rotation moves to the fragment shader):** with the quarter turns in the merge key, a randomly rotated face matches its neighbour one time in four, so grass, stone and dirt would barely merge (`research_notes/Rendering performance/meshing.md`, section 2.3; step P4 of `reports/Rendering performance.md`).

- **Mesh:** the mesher no longer turns UVs. A face listed in `random_rotation` gets the `FaceFlags::RANDOM_ROTATION` bit (in `UV_1` with the other flags) and the same unrotated tiling UVs as any face (image right × image down). Faces whose only difference was their quarter turns now have identical vertex data, so the greedy mesher merges them on (layer, flags, tint, AO) alone, with UVs running `0..w`.
- **Shader:** `terrain.wesl` computes the fragment's block from the world position minus its exact offset inside the block (the face plane along the normal, `fract(uv)` along the face's texture axes, the `FACES` table of `mesher.rs`), ports `random_quarter_turns` bit for bit (u32 wrapping arithmetic, `bitcast<u32>` for negative coordinates), turns `fract(uv)` about the face centre as the mesher did, and samples with `textureSampleGrad` and the derivatives of the continuous UV turned the same way, so block edges show no mip seam. Every face is sampled with explicit gradients, rotated or not.
- **Reference:** `game_voxel::random_quarter_turns` stays the reference and is pinned on a table of positions (negatives and `i32` extremes included); the shader carries the same table in comments, and `game_client` tests check it, the hash constants and the flag values against the Rust code. No WGSL validator is a dependency: shader errors show when the client starts.
- **Same look:** the rendering is meant to stay identical to the pixel; checked with before/after screenshots from the same camera (debug channel). The only known difference is a fragment centred exactly on a block edge, which may take the neighbouring block's turn (a texel of the same texture's edge).
- The CPU no longer hashes each block while meshing; the GPU pays about 20 integer operations per terrain fragment.

**Amendment (2026-12-09, step P6 of `reports/Rendering performance.md`: compact vertex layout, stage E's "mesh compression"):** the vertex data keeps its meaning and Bevy's attribute ids, in smaller formats: 24 bytes per vertex instead of 56, still without a custom vertex shader (Bevy's mesh, prepass and shadow vertex shaders widen every attribute to `f32`; wgpu only checks that a float input gets a float or normalized format).

- `POSITION` `Float16x4`: chunk-local integer corners (0..=32), exact in a half float, identical on both sides of a chunk border. `NORMAL` `Snorm8x4` (±1 exact). `UV_0` and `UV_1` `Float16x2`: tiling UVs and (layer, flags), integers up to 255, exact.
- `COLOR` `Unorm8x4`: rgb = the tint's **sRGB** bytes, converted to linear light in `terrain.wesl` with Bevy's `srgb_to_linear` (the formula of `Color::to_linear`, which the client used on the CPU), because a linear tint in 8 bits would band dark tints; a = the AO level `ao / 3`, mapped to the light factor (0.55 to 1) in the shader. The biome tint (ADR 0019) will also be written as sRGB bytes; across a quad the tint is then interpolated in sRGB, not in linear light.
- Bevy's built-in compression (`Mesh::compress_mesh`) is not used: `COMPRESS_POSITION` scales positions by each mesh's own bounds, so the two sides of a chunk border would decode differently (cracks), and in Bevy 0.20.1 extraction of a `RENDER_WORLD` mesh resets `final_aabb`, which its decompression reads. Since Bevy computes bounds only from `Float32x3` positions, the client sets `Mesh::final_aabb` itself.
- Every chunk mesh uses this one layout and `u32` indices, so all chunks still share one pipeline, one vertex slab family and one batch. Checked by a test that decodes real greedy meshes to the previous values (geometry and UVs bit for bit, shaded tint and AO within 1e-6); the image is meant to stay identical (before/after screenshots).
- A later step may pack a vertex into 8 bytes (`Uint32x2`, our own vertex, prepass and shadow shaders), only if measured worth it. Box models with sub-block positions need a new layout either way.

**Amendment (2026-12-12, stage B's overlay, asked by the owner: "grass_side is an overlay, not a block of its own; the dirt underneath, the overlay on top"):** an overlay is not a second layer per vertex but an **overlaid layer** composed once at load.

- Why: a second layer index per vertex does not reach the fragment shader without our own vertex shader (Bevy's mesh vertex shader passes `UV_1` as a `vec2`, and both components are taken), and a texture baked with the grass already on the dirt could not follow the biome tint.
- Appearance file: `overlay: (texture: "grass_side_overlay", faces: [north, south, east, west])`, a PNG with transparency drawn over those faces' own texture. Its opaque texels are multiplied by the block's tint colour (white without a `tint`); the face's own texture shows through, untinted. A face may not be both in `tint.faces` and `overlay.faces` (one tint rule per face). Checked like the rest of the file: unknown texture, empty face list, tinted face, all reported with their line.
- Layers (`game_content`): each distinct (face texture, overlay) pair is one layer, after the plain textures (`PackAppearances::overlaid`, sorted), counted in the 256-layer cap. An overlay texture used only as an overlay gets no layer of its own.
- Texture array (`game_client::block_textures`): the overlaid layer's mip 0 is the overlay's texel where its alpha is at least one half (the pack's pixel-art cutout), else the base's; its alpha is the **mask** (255 overlay, 0 base). Its mips average colour and mask without alpha weighting (the coverage rule would erase the base where the mask is 0), so the tint fades in proportion at distance.
- Face flag `FaceFlags::OVERLAY` (bit 2, `FLAG_OVERLAY` in `terrain.wesl`, checked by the material test): the shader multiplies the albedo by `mix(1, tint, mask)` and draws the face opaque. The vertex layout, the batch and greedy merging (the flag is in the merge key) are unchanged.
- Limits: an overlaid face of a cutout or translucent block (stage D) would need the alpha for coverage; none exists, to be decided with stage D. Content: `grass.ron` uses it for the grass sides; `grass_side_overlay.png` is the fringe in grey for the tint.
- Random rotation in the core pack (owner, same day, with the soft repaint of grass, dirt and sand by `tools/terrain_textures/build.py`): grass and sand no longer turn (their new textures tile with themselves and carry a direction: grass tufts, sand ripples; turned, they made a patchwork); dirt still turns on every face (its edge profile is the same under every quarter turn), and so does gravel, not repainted yet. This replaces the core pack line of the amendment of 2026-12-08 for grass and sand.

### Consequences

- Positive: textures and models are data; texture packs are possible; batching and greedy meshing are preserved.
- Negative: an import tool for Blockbench models; a layer limit; translucent sorting work.
- For code and agents: the `toon-rendering` skill gains the texture array, buckets and vertex layout (and loses its outdated bindless note); the `voxel-chunk-work` skill gains box models and the face mask; ADR 0019 gets the amendment above; `voxel-character-art` and a new texture authoring section share the palette discipline.

### Confirmation

- Tests: appearance validation (missing texture, wrong size, non-power-of-two, layer overflow) with file names; mip generation; mesher output per bucket; box model culling.
- A visual before/after per stage (screenshots in the PR, human review).
- Prototype measurements before stage E: frame time and memory at 1,800 chunks, compressed versus plain vertices (cracks between chunks).

**Amendment (2026-12-20, step W5, accepted by the owner on 2026-12-20): stage D starts with the cutout bucket only (leaves).** The owner chose see-through leaves for the first trees.
- `render: opaque | cutout` in the block's gameplay file (default `opaque`; part of the content preimage, so `CONTENT_HASH_VERSION` moves). A `cutout` block occludes none of its faces (light and culling treat it as glass: every face against it is drawn), and its faces go to a **second mesh** per chunk; `translucent` waits for water.
- A second shared terrain material, `AlphaMode::Mask(0.5)`, for every chunk's cutout mesh: one batch per material, as the ADR planned. Its own fragment for the prepass and the shadow pass samples the texture array and discards (Bevy's stock prepass reads `StandardMaterial`'s base colour texture, not our array); the opaque material keeps its depth-only fast paths.
- Outlines: the cutout prepass writes normal alpha 0, so the outline pass draws no line inside leaves (every alpha hole would be an edge); the canopy's silhouette against the sky keeps its line where the opaque terrain behind it draws one. Checked on screenshots with the owner.
- Mipmaps of a cutout layer keep their alpha coverage (scaled per level so the share of texels past the cutoff matches mip 0), so a canopy does not thin out at distance. *A layer drawn blended (a translucent fluid, ADR 0047) keeps its opacity instead (2026-12-23).*
- Faces between two cutout blocks of one type are drawn ("fancy"); culling them is a measured follow-up. *Done by the amendment of 2026-12-21 on leaf culling below.*

**Amendment (2026-12-21, step "Perf" of `docs/ROADMAP.md`, proposed, not yet accepted by the owner): the packed vertex.** At view distance 32 a world keeps 25 to 50 million terrain vertices on the GPU (`reports/Performance baseline.md`); at 28 bytes each (the 24-byte layout of 2026-12-09 plus ADR 0042's light) that is 0.7 to 1.4 GB of video memory, the client's largest cost. The amendment of 2026-12-09 planned "8 bytes, our own vertex, prepass and shadow shaders, only if measured worth it": measured, and box models already fit, so it is done, in **12 bytes**.
- **One attribute**, `TERRAIN_VERTEX` (`Uint32x3`, `game_client::terrain::vertex`), at location 0; the chunk mesh carries nothing else. Word 0: x, y, z in sixteenths of a block (10 bits each, 0..=512: chunk corners and box models' 1/16 grid, exact), AO level (2 bits). Word 1: face (3 bits, `Face`'s index), face flags (5 bits), texture layer (8 bits, the 256-layer cap), block id (16 bits). Since ADR 0047's step W8 the face value 6 is a top whose texture runs along a flow, its AO bits holding the flow's sixteenths of a turn (a fluid takes no AO). Word 2: the light's four bytes (ADR 0042), unpacked with `unpack4x8unorm`.
- **Derived, not stored:** the normal is the face's axis; the tiling UV is the position along the face's texture axes (`texture_axes`, the mesher's `FACES` table), which differs from the mesher's UV by one whole number per quad, the same at its four corners, so the `Repeat` sampler draws the same texels with the same derivatives (tested on real greedy meshes, slabs included); the tint is read in the vertex shader from a **tint table** indexed by block id (`BlockTints`, a storage buffer of 65,536 `u32`, sRGB bytes, at binding 112, written in place when the appearances change, never resized). A tint per block, not per vertex: a biome tint (ADR 0019) will need its own channel (a per-column texture or a free bit range), decided with biome colours.
- **Shaders:** the terrain's vertex shader (`terrain.wesl`) and its own prepass and shadow vertex stage (`terrain_prepass.wesl`, replicating Bevy 0.20.1's prepass vertex for a static mesh: world and clip position, the orthographic depth clamp under `UNCLIPPED_DEPTH_ORTHO_EMULATION`, world normal) unpack through one module, `vertex.wesl`, whose constants and face table tests check against the Rust side. `TerrainExtension::specialize` replaces the vertex layout of the three pipelines with the one attribute. The cutout shadow pass now turns leaf textures as the main pass does (the packed vertex always carries its face; before, the shadow pass had no normal and left them unturned).
- **Same image:** before/after screenshots from four fixed cameras differ only on leaves (their shadow texels, the point above) and the animated player; the terrain is identical to the pixel or within 4/255.
- **Measured** (view distance 32, two flights per build alternated, `cargo xtask fly-bench`): frame times are unchanged within the spread (the frame is CPU-bound, as the baseline found) and the main opaque pass's GPU time too; vertex memory falls by 57 % (12/28), about 0.5 GB at 32 million resident vertices. Indices stay `u32`; `u16` indices (vertices per mesh under 65,536) are a possible next 4 to 2 bytes per index, to measure separately.

**Amendment (2026-12-21, asked by the owner, proposed, not yet accepted): a speleothem's parts each have their own textures.** A speleothem (`tapered`, ADR 0034 amendment of caves step C7) is drawn as the boxes of the part its stack gives each segment (base, middle, tip), but one appearance per block gave the three parts the same texture, a full-block texture on thin boxes; the owner wanted them redone with Faithful 32x's pointed dripstone, whose side textures differ per part.
- **Data:** an appearance file may write `parts: (base: <textures>, middle: <textures>, tip: <textures>)`, each written as `textures` is (`all`, `top_bottom_side`, `faces`). `textures` stays the block's look wherever no part is known (an item, a reader without the stack). The tint and the random rotations apply to every part; `parts` never goes with an `overlay`. Refused at its line on a block whose stack does not connect vertically (only a speleothem's stack names its part); a client resolving a server registry without that speleothem ignores the file's parts.
- **Which part:** the rule of the shapes, one function (`game_content`'s `tapered_part`) for both, so a segment's look and its boxes never disagree.
- **Mesher data:** `BlockAppearances` keeps, per state that has them, one appearance per connected variant (16, by the vertical mask), and `push_boxes` draws a box face with `get_variant(block, variant)`, the variant it already reads for the shape. Per state, not per vertex: nothing in the vertex changes (layer, flags, block id), and the tint stays the block's (the tint table is indexed by block id).
- **A hanging part turns its side images half a turn.** A flip turns no image elsewhere (step B3-5c, ADR 0034 decision 4, as Minecraft's `uvlock`), but a part's image belongs to its shape: a tip painted pointing up must point down when it hangs. Half a turn is a rotation (bits 3 and 4 of the face flags), never a mirror; the caps (top and bottom) keep their image.
- **The shipped pack:** `dripstone_spike` and `stone_spike` taper all the way (a flared foot of two boxes, a column, a tip in four steps to a 2 × 2 point, which their `requires_support` now needs, so a stack still stands on itself) and draw their parts with textures built by `tools/speleothem_textures/build.py` from Faithful 32x's `pointed_dripstone_up_*` (each row's opaque span stretched over the box at that height, so every face shows the whole rounded column; the stone spike's recoloured with `stone.png`'s values); credited in the pack's `CREDITS.md` with Faithful's licence.
- **Confirmation:** `game_content`'s `appearance/parts_tests.rs` (the part per mask and state, the half turn, the caps, the tolerant path equal to the strict one, both meshers drawing a stack of three with its three parts, each refusal).

**Amendment (2026-12-21, forests step F1c, the owner's choice of 2026-12-21, proposed, not yet accepted): a canopy keeps its hull and one inner layer.** Every face between two touching leaves was drawn: a closed 32 × 32 × 8 canopy made 49,152 faces against its hull's 3,072 (`reports/Forest biomes and tree shapes.md`), the forests' worst case. The owner chose to cull between leaves of the same block while keeping one inner layer, so the canopy still reads as foliage through its holes and from below.
- **Rule:** a face of a cutout block is not drawn when the cell in front holds the same block and so does the cell behind that one (`game_voxel`'s `culled_by_its_kind`, asked by both meshers of every face they would draw, so greedy still equals naive). The outer faces and the faces of the layer just inside stay; deeper ones go. Two different leaves (oak against birch) and a leaf beside glass keep their faces. The second cell beyond a chunk border lies past the padded sample: never known to hold the block, so that face is drawn (a few extra faces along chunk borders, no seam).
- **Measured:** the closed canopy draws 6,144 unit faces (hull plus one layer, 1/8 of before), merged by the greedy mesher into 12 quads; the three pinned mesh sizes (no leaves) do not move. Test `a_canopy_draws_its_hull_and_one_inner_layer`; leaves joined the random terrains the greedy proof runs on.

**Amendment (2026-12-21, forests stage B0, research `reports/Dynamic trees and felling.md`; status Proposed): bark follows each box's axis.** A branching block (ADR 0034 amendment of the same day: the survival pack's trees) is drawn as its variant's boxes; with today's rule a horizontal arm shows the side texture with the grain running across the limb. Each box of a branching variant takes its wood's look turned to the box's long axis (the core and vertical arms upright, an arm along x or z as a log lying along that axis: the same quarter turns `oriented` gives a log's `axis` states), per box: branching variants are computed on read (ADR 0034 amendment, option M), so the mesher, drawing a box of such a variant, adds to each face the fixed quarter turns that lay the state's bark along the box's long axis (the turns `oriented` computes for a log's `axis` states, looked up per axis, never stored per variant). The packed vertex does not change (layer and turns already travel per face). Off-trunk limbs stop at radius 7, so no full cube ever needs a sideways grain. As built at stage B3: content resolves each branching state's looks lying along x and z once (`BlockAppearances::with_lying`, the turns `oriented` gives `axis=x` and `axis=z`), and the mesher picks one per box (`get_along`): an arm by the axis it reaches along, the core by its thickest arm (`branch_core_axis`, upright on a tie or alone), so a horizontal limb's cores lie along it too. Faces inside a branch are not drawn: a core face an arm as wide as the core covers, an arm's face against the core, an arm's end against the same type's matching part in the next cell; a straight segment is one box through its cell (ADR 0034 amendment), four faces instead of twelve.

## Pros and cons of the options

### 1. Texture array (chosen)
- Pro: no bleeding, `Repeat` works, one binding.
- Con: same size for every layer, layer limit.

### 2. Atlas
- Pro: any texture size.
- Con: bleeding at mips, no wrapping for greedy quads.

### 3. Material per block
- Con: one bind group per block type, batching lost.

## Open points and references

- Nearest versus linear + anisotropy, compression cracks, translucent cost: prototype.
- Sources: `reports/Block system.md`; 0fps on atlases and AO; Bevy 0.20.1 `image_loader.rs`, `mip_generation`, `alpha.rs`, `mesh.rs`; Minecraft and Luanti block models; Faithful 32x guidelines; Paper anti-xray.

**Amendment (2026-12-22, stage C: animated textures; the owner's request, as OptiFine draws them):**

- **File:** `<texture>.mossmeta` beside `<texture>.png` (RON, `TextureMeta` in `game_content/src/texture_meta.rs`), our own name and format; the image is then a vertical strip of 1 to 256 frames of 32×32. `frame_ms`, `order` (`forward`, `backward`, `ping_pong`, `list`, `steps` with a time each), `interpolate`, `start` (`together`, or `scattered` by the block's position). `cargo xtask mossmeta` rewrites Minecraft's `.mcmeta` files; the game never reads them.
- **By block and state:** the appearance file's `animation: (speed: .., states: [(when: .., speed: ..)])` plays its textures at another speed, backwards (negative) or stopped (0).
- **A vertex's layer is a number, not an image.** The fragment shader looks it up in one storage buffer (`game_client::block_textures::animation`): the image now, the next one, their fade. Frames other than the first come after every layer in the array, so an animation takes one of the 256 numbers a vertex can carry, and a texture at another speed one more; no image is stored twice. No chunk is meshed again: a few numbers per playing layer are written each frame.
- **Cap:** the 256 numbers stay the content's cap. The images may exceed the 256 array layers every GPU guarantees (desktop GPUs usually give 2048); where they do not fit, the animated textures stay on their first frame, then the glows go, then every tile but each texture's first, as little of it as the GPU asks, with a warning naming what went (amended 2026-12-23: all three went at once, and the survival pack alone holds 257 images). An image takes 5.3 KB with its mips.
- **Clock:** `f64` on the CPU, sent as a position in each animation: no hourly wrap. `client.ron`'s `video.animated_textures` stops it.
- **Not animated:** an overlay and the texture under it (refused at load). Client-side only: neither the content hash nor the wire change.

**Amendment (2026-12-22, stage C: connected textures; the owner's request, as OptiFine draws them):**

- **Tiles:** `<texture>.mossmeta` may say `tiles` instead of `animation`: the image is then a vertical strip of 32×32 tiles. `full` (47 tiles), `compact` (5, from whose quarters the client makes the 47), `horizontal`, `vertical` (4 each) and `top` (2) follow the neighbours; `repeat(width, height)` (one picture over several blocks) and `random(weights)` follow the block's position alone. The order is the one resource packs already use (`game_voxel::FULL_TILES`), so their images are used as they are.
- **Who joins:** the appearance file's `connect: (with: .., inner_faces: .., under_covers: ..)`; `with` is `same_block` (the default of a block with such a texture), `same_state`, `blocks([..])` or `tag(..)`, a block tag whose members the client reads from its own packs' files (`game_content::block_tags`; the server's registry holds only the tags its rules read). `inner_faces: false` draws nothing between two joined whole blocks; `under_covers: false` stops a join at a neighbour whose face another block covers. Client side only: neither the content hash nor the wire change.
- **Where it is decided:** the mesher picks the tile of a neighbour-following texture, from the padded sample it already reads for the ambient occlusion: an edit meshes no more chunks again than before. Faces of different tiles do not merge (the middle of a wall still does). The two position-following ones are picked in the fragment shader and merge as any texture.
- **Vertex:** still 12 bytes. The 16 bits of the block, which only served its tint, become the number of its tint (12 bits, each different tint once), and the layer number grows from 8 to 12 bits. Each neighbour-following texture takes one number a tile. Rejected: 47 of the 256 numbers a texture (five of them fill the table); a second vertex attribute (4 bytes a vertex, a fifth of the terrain's video memory more); the neighbours' mask in the vertex and the tile in the shader (no gain on the merging, and it leaves no bit free).
- **Caps:** 4,096 layer numbers (a texture past them is refused at load), 4,096 different tints, white included (packs past them are refused at load since 2026-12-23; a server's blocks past them, by the map colours of those without a local file, are drawn untinted and the client's log says how many). A pack's textures stay under 256 as before; the tiles, like the animations' frames, are images past them, and where the graphics card cannot hold them each such texture stays on its first tile, with the same warning.
- **Not joined:** a fluid, an overlay and the texture under it, a face with a random rotation, an animated texture (all refused at load). A far view shows the tile joined on every side.

**Amendment (2026-12-22, step K5e: glows):**

- **File:** `<name>_glow.png` beside `<name>.png` holds what of the texture gives its own light: its colour, and in alpha how much of it covers. It is no texture of its own (no layer, and no block draws it alone). `<name>_glow.mossmeta` may give `glow: (strength, tinted)` and, over a still texture, an `animation`; the glow of a texture with frames or tiles has as many images as it (or one for every frame).
- **Drawing:** after the shade, the voxel light and the occlusion, before the fog: `lit * (1 - alpha) + glow * alpha`. A look only: what a block lights around it stays its `light` component.
- **By state:** the appearance file's `glow: (on: .., states: [(when: .., on: ..)])`; a state that does not glow takes a layer number, as one played at another speed (`Replay`).
- **Cost:** nothing in the vertex, the mesh or the wire. The glow's image number travels in the high bits of its image's word in the table the shader already reads; a texel is sampled once more only where there is a glow. The glows are images after the tiles; where the graphics card cannot hold them nothing glows, with the same warning.
- **Not taken:** a glow under or in an overlay, a glow turned off on a texture with tiles (both refused at load), bloom (a shader pack's work).
**Amendment (2026-12-23, step K6: a look beside its place; status Proposed):**

- **File:** the appearance file's `offset: (sideways, down, up, step, rotate, column)`: how far each block of it may be drawn from its place, in sixteenths of a block (at most 8), `step` apart, and whether it also turns about the vertical by quarter turns, boxes and textures together. Chosen by the hash of the position that turns the faces of `random_rotation`: the same on every client, nothing stored nor sent. `column` (the default) has a column stand alike, what a stack needs to stay in one piece.
- **A look only.** The collision, the selection and the ray stay in place: moving them would make the server and the prediction read a visual file. The outline of the aimed block follows the look.
- **For what:** a block drawn as boxes that hides none of its neighbours' faces, and no branch; refused at load elsewhere (a hole would show beside it), and ignored where a server's block of that name fills its cell. In a cell of two parts both stay in place.
- **Vertex:** still 12 bytes. The UVs come from the position, so a displaced position would slide the texture under the block: the vertex keeps the position in place and says how far it is drawn. Face value 7, free until now, marks it; a box takes no occlusion and one light a cell, so two occlusion bits and the low half of the light word give the 16 bits the face, the three distances (5 bits each) need. Rejected: a second attribute (4 bytes for every vertex of the terrain); the hash in the vertex shader (a corner does not say which cell it is of).
- **Cost:** nothing for a chunk without one (a list left empty); a face drawn away from its place merges with none (boxes did not merge at all then).
- **Turned finely too** (step K6, the `eight_way` and `sixteen_way` families of `orientable`, ADR 0034 amendment of 2026-12-23): the shapes of such a state make the nearest quarter turn, and its look the one to two sixteenths of a turn left. The vertex says it with the same face value: a first distance of 0, which no `offset` gives, then the turn and on which side of its cell the corner is, so the shader knows the cell whose middle it turns about. The normal turns with it, for the light; the texture turns and the block's hash are found from the position in place, now a value of the vertex. No `offset` on such a block: the bits hold one or the other. What falls with a structure keeps its look (`PaddedChunk::standing_at`).

**Amendment (2026-12-23, step K20: a look by state; status Proposed):**

- **File:** the appearance file's `states: [(when: .., textures: .., parts: .., tint: .., overlay: .., random_rotation: .., without: [..])]`: another look for the states that `when` names, with the conditions a block file's permutations use. The first entry a state meets draws it, whole: entries never add up, so what a state shows is read in one place.
- **Inherited:** what an entry leaves out is the block's own. `without: [parts, tint, overlay, random_rotation]` takes one of them away instead, which leaving it out cannot say; naming a field and taking it away is an error.
- **Checked as the block's own look is**, each state's look on its own: its textures known and counted in the layers, its fields that may not go together refused at `states[i].field`. A pack's strict load checks `when` against the block's properties; a client's tolerant one ignores a condition its server's block cannot meet, as it does for `animation`.
- **Turned like the rest:** the look is written in the block's own frame and turned with the state, so a look by state never lists the facings.
- **For what:** the parts of a block of several cells (ADR 0056), which are states, and any property that changes a face (open, lit, grown). Before, one block had one look, and only its animation and its glow followed its state.
- **Not taken:** a list that adds up (Minecraft's `multipart`): two entries giving one field need an order nobody sees; one file a state: a block of 16 states is 16 files that say nearly the same.
- **Cost:** none on the wire nor in the vertex; the table of looks already holds one entry a state.

**Amendment (2026-12-23, step K4b: blocks drawn blended; status Proposed):**

- **File:** the appearance file's `translucent: true`, for the block or in an entry of `states`: each texel is as opaque as its alpha says. Here and not in the block's own file, where the decision above put the three buckets: what the game needs to know, that the block hides no face and lets light pass, is already its `opaque: false`; how it is blended is a look, and a client knows a server's blocks by their registry, whose eight flags are all taken. Neither the content hash nor the wire changes.
- **For what:** a block that is `opaque: false` and not `render: cutout`; refused at load elsewhere, and ignored where a server's block of that name is opaque (the world would show through it). A fluid keeps its own `fluid: (translucent: ..)`. No `overlay` on such a look: their alpha says which of the two images is seen.
- **Between two of them** nothing is drawn: a translucent look joins its own kind with `inner_faces: false` unless its file has a `connect`. `inner_faces: false` now also holds for blocks drawn as boxes, where the block in front touches all of the face. A block translucent in some states only joins its own state: a state seen whole keeps its face beside one seen through, whatever its file's `connect` says.
- **One bucket with the fluids**, so that a block under water and water behind a block are ordered together (bottoms, sides, tops, each way by distance along it). Bevy sorts the chunks, nobody sorts the faces for the eye's place: a wrong order can be seen where the side of a block covers the top of a lower one behind it. Sorting them as the eye moves waits for a case that is seen.
- **Fronts alone.** The fluids' material drew both sides of each face; a cube drawn so shows its far sides through its near ones, in the wrong order from half the directions. The material now draws fronts, and the mesher gives a fluid's face a second time, wound the other way, over the same vertices: 24 bytes a face of indices, no change to the shader, and a surface seen from below now comes in its own place in the order.
- **Moving copies** (ADR 0045, ADR 0057) have the bucket too. The far view draws such a block opaque.
- **Not taken:** a second translucent mesh a chunk (two meshes are drawn one wholly over the other), a discard by side in the fragment shader (no bit left in the vertex to tell a fluid), an opacity number in the file (the image has it).

**Parts that move** (2026-12-23, step K5f): the appearance file's `moving` and `body` are [ADR 0059](0059-the-moving-parts-of-a-block-stay-in-its-chunks-mesh-and-the-.md)'s, Proposed.

**Amendment (2026-12-24: indices in 2 bytes):** a chunk mesh of at most 65,535 vertices, nearly every one, has its indices in 2 bytes each instead of 4; a larger one keeps 4. This replaces "`u32` indices" of the amendment of 2026-12-09.

- Why: at 12 bytes a vertex the indices had become a third of the terrain's video memory, which filled an 8 GB card at view distance 32.
- Cost: the two sizes live in different GPU buffers, so a pass draws the terrain in two batches at most. The image is the same.
- Rejected: splitting the few larger meshes to keep one size (more entities for no memory).

**Amendment (2026-12-26: holes closed from afar; status Proposed):** a look file may say `filled_afar: true`, on a whole cube with `render: cutout`. In the chunks 8 or more away from the player (`meshing.fill_holes_from` in `client.ron`, 0 for never), such a block is drawn as an opaque cube, its holes closed.

- Why: at view distance 32 over the generated land, 93 % of the triangles left after culling were beyond 8 chunks, and half of all were leaves: every face seen through a hole, for texels under a pixel.
- Measured on 2026-12-26, one build, two flights over the scene `land`, `fill_holes_from` 0 then 8 (RTX 3060 Ti). First 15 s, both at view distance 32: triangles drawn 26.9 to 21.5 million (-20 %), opaque pass 7.8 to 6.2 ms, frame 10.5 to 8.6 ms, frames over 12 ms 86 to 6. From 28 to 57 s, both at 26 (the memory limit had lowered it): frame 9.7 to 8.3 ms, p99 14.0 to 11.5 ms. About a tenth less video memory at the same distance. The hulls of small canopies, and their faces on the chunks' borders, are what is left.
- The pack says it, block by block: glass is a cutout too and has to stay open.
- A closed hole is drawn at 0.41 of the brightness around it (`ShadingSettings::hole_light`), what the shade inside a canopy gives near. The far view's opaque leaves get the same.
- What closed blocks hold inside, on every side, is not drawn, nor the faces that look at it (`game_voxel`'s `mesher/buried.rs`: a flood from the sample's border over the cells that do not hide all their faces). Counted on 2026-12-26 over the scene `land` at view distance 32: of 18.5 million triangles in view, thin branches were 7.2 and leaves 8.0, before this. The picture stays the same.
- The player may close them at every distance (`meshing.open_holes: false`, "See-through blocks" in the options), for a small graphics card: no chunk is then meshed again for the distance, none of these faces takes the slower path of a texture with holes, and the blocks past a border are closed as well. A closed place two cells high keeps its walls then: a player could stand in it.
- A chunk's mesh never depends on how its neighbours are drawn: the blocks past its border keep their holes. A chunk that holds no such block is never meshed again for the distance.
- Rejected: closing every cutout block (glass); a second mesh kept ready for each chunk (video memory); closing in the shader alone (the triangles, which are the cost, stay).

**Amendment (2026-12-26: the faces of boxes merge; status Proposed):** the greedy mesher joins the faces of blocks drawn as boxes (branches, halves, stairs, fences) that lie in one plane, look the same, have the same light and share a whole edge, whichever cells they are of (`game_voxel`'s `mesher/greedy/boxes.rs`).

- Why: at view distance 32 over the generated land, 6.7 of 17.5 million triangles in view were branches', none merged: each cell drew its own.
- The picture stays the same: such a face has no occlusion and its cell's one light, and the shader lays the texture by position. The proof compares what is painted, sixteenth by sixteenth, with the naive mesher's.
- Counted on the shapes of the pack's trees, before any flight: 27 % fewer branch faces if the light changed at every cell, 63 % if it never did.
- Cost: about 0.08 ms for 1,000 faces of boxes while meshing (a table finds the face each one runs on into, in one pass each way; sorting them took twice as long), on the threads that mesh.
- A face drawn away from its place (`offset`, a fine turn) stays alone: its vertices hold the way, not the light's four bytes.

**Amendment (2027-01-02: 2,048 texture layers instead of 256; decided by the owner):** `MAX_TEXTURE_LAYERS` is 2048. This replaces the cap of the
amendment of 2026-12-08 and what those of 2026-12-22 repeat of it.

- Why: 256 was the least that every wgpu backend promises (WebGPU, WebGL2, old cards), chosen when the pack had thirty blocks. The game runs on Vulkan and
  Direct3D 12, on a desktop. Its own pack reached 245 with the dressed rocks, for every pack of the content folder together: eleven pictures were left to
  all the mods, and one more stopped the client at its start.
- 2048 is what Direct3D 12 requires (`D3D12_REQ_TEXTURE2D_ARRAY_AXIS_DIMENSION`, read in wgpu-hal 30.0.2), and what the owner's card gives through Vulkan. Vulkan itself only promises 256: that its
  desktop cards give 2048 is the rule and not verified on each. Bevy asks the card for all it has (read in bevy_render 0.20.1).
- Cost: an image takes 5.3 KB with its mips, so about 11 MB if all are used. Nothing in the vertex: a layer number has 12 bits since 2026-12-22. Not measured.
- A card that takes fewer than the packs hold is told in the log, and nothing is done to draw there: such cards are not aimed at.
- The images past the layers (frames, glows, tiles) share the card's 2048 with them, and are given up as before when they do not fit.
- Rejected: one atlas, as Minecraft's: the greedy mesher lays a texture over many blocks, which the card repeats by itself in a layer and not in an atlas.
- Later, if packs reach it: several arrays, or layers that hold several textures. The next limit is the 4,096 layer numbers of a vertex.
