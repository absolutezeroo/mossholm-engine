# Block textures and block models (rendering side), Bevy 0.20 voxel MMO client

Scope: how a block looks (textures, per-face rules, variants, animation, transparency, non-cube models) and how it stays data-driven and moddable. Repo context checked on 2026-12-08: `crates/game_voxel/src/mesher.rs` is a naive face-culling mesher. It outputs `positions`, `normals`, `ao: u8` and `blocks`. `crates/game_client/src/terrain/chunks.rs` builds a Bevy `Mesh` with `ATTRIBUTE_POSITION`, `ATTRIBUTE_NORMAL` and `ATTRIBUTE_COLOR`, using one shared `Handle<StandardMaterial>` (`ChunkMaterial`). `game_content::blocks` has `color: [u8; 3]`. ADR 0019 multiplies a biome tint into `ATTRIBUTE_COLOR`. Characters use 1/32-block voxels with one texel per voxel face (`.agents/skills/voxel-character-art/SKILL.md`), so character texel density is 32 px per block.

Bevy facts below were read in the local registry sources (`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/<crate>-0.20.1/`). They are linked through their docs.rs mirror. wgpu is 30.0.2.

---

## Q1. Texture storage: 2D atlas vs `texture_2d_array`, mipmaps, bleeding, filtering, resolution, portability, bindless

### Takeaway
Use **one `texture_2d_array`** for all block textures: one layer per texture (and per animation frame), every layer the same size (recommend 32×32, which matches the character texel density), and a full mip chain built per layer on the CPU at pack load. An array removes atlas bleeding, gives free `Repeat` wrapping for greedy quads, and Bevy 0.20 loads it natively. The hard portability constraint is **256 layers guaranteed on WebGPU**. On native, Bevy requests the adapter's own limits by default. Bindless does not matter for terrain: it is one material with one array texture.

### Cited Findings
- Bevy 0.20 `Image::reinterpret_stacked_2d_as_array(layers)` turns a vertically stacked 2D image into a 2D array. It errors if the image is not 2D, already has layers, or if the height is not divisible by `layers`. It is "primarily for use with the `texture2DArray` shader uniform type." — [bevy_image 0.20.1 image.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/image.rs) (local `bevy_image-0.20.1/src/image.rs:1408-1442`)
- The loader can produce an array directly: `ImageLoaderSettings::array_layout: Option<ImageArrayLayout>` with `RowCount { rows }`, `RowHeight { pixels }`, `GridCount { columns, rows }` and `GridSize`. — [bevy_image 0.20.1 image_loader.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/image_loader.rs) (local `image_loader.rs:105-159`)
- The official 0.20.1 example uses `settings.array_layout = Some(ImageArrayLayout::RowCount { .. })`, a material field `#[texture(0, dimension = "2d_array")] #[sampler(1)] array_texture: Handle<Image>`, and the shader `shaders/array_texture.wesl`. — [examples/shader/array_texture.rs @v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/shader/array_texture.rs)
- wgpu `Limits::defaults()` ("guaranteed to be supported by WebGPU") gives `max_texture_array_layers: 256`, `max_texture_dimension_2d: 8192`, `max_sampled_textures_per_shader_stage: 16` and `max_binding_array_elements_per_shader_stage: 0` (no binding arrays). The downlevel and WebGL2 defaults also keep 256 layers but cap 2D at 2048. — [wgpu-types 30.0.2 limits.rs](https://docs.rs/crate/wgpu-types/30.0.2/source/src/limits.rs)
- Bevy's default `WgpuSettingsPriority` is `Functionality` ("The maximum supported features and limits of the adapter and backend"). With it, the renderer uses `adapter.limits()`, so a native build gets the GPU's real layer limit, not 256. — [bevy_render 0.20.1 settings.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/settings.rs), [renderer/mod.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/renderer/mod.rs)
- Loaded images have one mip level. Bevy 0.20 offers two mip paths. (a) `CompressedImageSaver` (asset processing, KTX2): "Both backends generate a full mip chain automatically", controlled by `generate_mipmaps`. (b) A GPU single-pass downsampler (`MipGenerationJobs`, AMD FidelityFX SPD). It runs only when you add a `generate_mips_for_phase` system yourself, and it supports only formats such as `Rgba8Unorm` and `Rgba16Float`. **`Rgba8UnormSrgb` is not in its list.** — [bevy_image compressed_image_saver/mod.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/compressed_image_saver/mod.rs), [bevy_core_pipeline mip_generation/mod.rs](https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/src/mip_generation/mod.rs)
- `MipGenerationPipeline` has an `array_texture` key ("True if the texture is a 2D array texture, such as a cubemap"), so array textures are supported by the GPU path. — same file
- Atlas bleeding: standard mipmap generation "will cause blurring across texture atlas boundaries". With `fract()` wrapping, "At the edge of a looped texture the LOD calculation will be off". The fixes are per-tile mips with periodic boundaries plus 4-tap sampling, but texture arrays "completely remove all of the additional fragment shader costs". — [0fps, Texture atlases, wrapping and mip mapping](https://0fps.net/2013/07/09/texture-atlases-wrapping-and-mip-mapping/)
- Bevy's `TextureAtlasBuilder::padding` adds **empty** space along the right and bottom edges. It does not extrude edge texels and builds no mips. — [bevy_image texture_atlas_builder.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/texture_atlas_builder.rs)
- The community recipe against atlas bleeding is extruded margins and UVs inset by half a texel. It was already recorded for characters in `reports/Optimized modular voxel characters.md` ([WebGL2 fundamentals](https://webgl2fundamentals.org/webgl/lessons/webgl-qna-how-to-prevent-texture-bleeding-with-a-texture-atlas.html)).
- Anisotropic filtering: the wgpu `SamplerDescriptor::anisotropy_clamp` doc reads "Must be at least 1. If this is not 1, all filter modes must be linear." wgpu-core rejects any other case with `CreateSamplerError::InvalidAnisotropy`. Bevy exposes `ImageSamplerDescriptor::set_anisotropic_filter`. — [wgpu-types texture.rs](https://docs.rs/crate/wgpu-types/30.0.2/source/src/texture.rs), [bevy_image image.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/image.rs)
- Crisp texels with linear or anisotropic sampling: shader filters keep a bilinear sampler and remap UVs so texel interiors stay sharp and only edges blend. Inigo Quilez's variant: `p = uv*res; s = floor(p+0.5); d = fwidth(p); p' = s + clamp((p-s)/d, -0.5, 0.5)`. "the usage of fwidth is crucial to work with resolution independent filtering." The article does not discuss mipmaps. — [Gabriel Sassone, Pixel art filtering](https://jorenjoestar.github.io/post/pixel_art_filtering)
- Resolution references: Hytale community docs give 32 px per block face for cube blocks and 64 px for player-scale models. This is unofficial and not confirmed by Hypixel. — [nevesb Hytale modding docs, block textures](https://nevesb.github.io/hytale-modding-docs/reference/models-and-visuals/block-textures). Minecraft vanilla is 16×16. Faithful 32x is the canonical 2× upscale and has its own guidelines. — [Faithful f32 guidelines](https://docs.faithfulpack.net/pages/textures/f32-texturing-guidelines)
- Bindless: the 0.20 `AsBindGroup` macro requires only `TEXTURE_BINDING_ARRAY` for a bindless material that has no buffer binding arrays. The source comments: "Materials using only textures, samplers, and data buffers can use bindless without it (e.g. on Metal)." The default bindless slab limit is 64 resources on macOS/iOS and 2048 elsewhere. — [bevy_render_macros as_bind_group.rs](https://docs.rs/crate/bevy_render_macros/0.20.1/source/src/as_bind_group.rs), [bevy_render bindless.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bindless.rs). `BindlessResourceType::Texture2dArray` exists, so an array texture can sit in a bindless material — same file.

### Inferences
- **An array beats an atlas on every axis that matters here.** There is no bleeding and no padding or extrusion step. Mips are clean per layer. The sampler's `Repeat` mode wraps inside a layer, which greedy meshing needs (Q2). An atlas only wins on WebGL2/ES, which is not a target (lightyear and Bevy GPU-driven rendering already assume WebGPU at minimum).
- **Layer budget.** 256 layers on WebGPU cover the core pack easily: about 100 static textures plus animation frames. A modded server can exceed that. The loader must count layers, compare them with `RenderDevice::limits().max_texture_array_layers`, and either fail loudly with a clear error or spill into a second array (a second binding, with layer id high bits selecting the array). Start with "fail loudly". Add spill when a real pack needs it.
- **Mips: generate them ourselves on the CPU, per layer, at load.** The GPU downsampler does not take sRGB formats. `CompressedImageSaver` needs the asset processor and a C++ toolchain (ctt), or the universal backend. A 2×2 box filter in linear space over 32→16→8→4→2→1 is a few dozen lines, cheap (≈5.5 KB per layer), and testable. Cutout textures (leaves) need an alpha-coverage-preserving mip rule (see Q3/Q4), so a custom CPU step is needed anyway.
- **Filtering choice for a cartoon voxel style: nearest magnification.** Mipmaps with a linear mip filter remove distant shimmering. No anisotropy is needed at first: wgpu forbids anisotropy with nearest filtering. If oblique ground looks blurry or shimmery at distance, switch to the linear sampler + anisotropy (8 or 16) + IQ-style `fwidth` UV snap in the fragment shader. That gives crisp texels close by and filtered texels far away. This is a prototype decision (see Q9).
- **Resolution: 32×32 per block face.** It matches the 1/32-block character voxel grid, so one texel on a block equals one voxel on a character. It also matches Hytale's reported density for a similar cartoon-voxel look. It is coarse enough to keep the low-poly read: big shapes and clusters, not noise. 16 px looks too "Minecraft" next to 1/32 characters. 64 px drifts toward painterly detail and quadruples memory. One resolution per array is mandatory (all layers share a size), so enforce it in pack validation.
- **The toon skill is partly outdated on bindless:** it says GPU-driven rendering only works with bindless and "not on Metal". The 0.20 macro allows texture-only bindless materials on Metal. This is irrelevant for terrain (one material), but `.agents/skills/toon-rendering/SKILL.md` §4 should be re-verified.

### Gaps
- Typical `max_texture_array_layers` on desktop D3D12, Vulkan and Metal adapters was not fetched from a primary spec. Read it at runtime from `RenderDevice::limits()` and log it.
- Bevy has no CPU mip generator for plain `Image`s in 0.20 (none found in `bevy_image`). It has to be written, or the `image` crate's resize used (not checked).
- No source quantifies the cost of the `fwidth` pixel-art filter on terrain. One source says only that `fwidth()` "is somewhat expensive" (itch.io demo snippet, not fetched).

---

## Q2. Greedy meshing with textures, AO and tint; vertex format and packing

### Takeaway
With an array texture, a greedy quad simply carries UVs in **block units** (0..w, 0..h) and a **layer index**. The `Repeat` sampler tiles inside the layer, with no `fract()` and no seams. Merge rule: two faces merge only if block texture layer, face rotation, tint and the four AO values are equal (0fps rule, already in ADR 0019). The cheapest path that needs **no custom vertex shader** in Bevy 0.20 is: `UV_0` = tiling coordinates, `UV_1` = (layer, flags) as floats, `COLOR` = tint × AO, and Bevy's built-in mesh compression for about 20 B per vertex. A packed 8-byte custom vertex (Sodium/stb style) needs a custom vertex shader **and** prepass vertex shader (used by shadows). It is a later, measured optimization.

### Cited Findings
- stb_voxel_render: per-face "texture #1 id (8-bit index into array texture)". Texture coordinates "are projections along one of the major axes, with the per-texture scaling". Each face has a "2-bit texture matrix rotation". Per-face color is a "6-bit palette index, 2 bits of per-texture boolean enable". The 20-byte-quad mode packs x:7 y:7 z:9 ao:6 tex_lerp:3 per vertex. — [stb_voxel_render.h](https://raw.githubusercontent.com/nothings/stb/master/stb_voxel_render.h)
- Sodium `CompactChunkVertex`: `STRIDE = 20`. Position is RG32_UINT (20 bits per axis split hi/lo), color RGBA8 with AO pre-multiplied (`ColorARGB.mulRGB(vertex.color, vertex.ao)`), texcoord RG16 (15 bits plus a bias sign bit), and light+data RGBA8 (block/sky light, 8 material bits, 8 section bits). — [Sodium CompactChunkVertex.java](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/vertex/format/impl/CompactChunkVertex.java)
- `binary-greedy-meshing` (Rust): each quad is a `u64` `(v_type << 32) | (h << 24) | (w << 18) | (z << 12) | (y << 6) | x`, rendered by vertex pulling. "fast_mesh" with opaque voxels only takes about 65 µs per chunk, in line with the C original's 50 to 200 µs. — [binary-greedy-meshing README](https://docs.rs/crate/binary-greedy-meshing/0.5.2/source/README.md), [cgerikj/binary-greedy-meshing](https://github.com/cgerikj/binary-greedy-meshing)
- Bevy 0.20 built-in mesh compression (`MeshCompressionArgs` / `Mesh::compress_mesh`): "Position will be Snorm16x4 relative to the mesh's AABB", "Normal and tangent will be Snorm16x2 with octahedral encoding", "UV0 and UV1 will be Unorm16x2. UVs are remapped based on their min/max values", colors can be quantized to `Unorm8`, and indices go to `U16` "when possible". "Quantize Float32 to smaller types for some attributes. No change is needed in shaders." — [bevy_mesh 0.20.1 mesh.rs](https://docs.rs/crate/bevy_mesh/0.20.1/source/src/mesh.rs) (local `mesh.rs:270-332`). The built-in forward and prepass shaders decode the compressed variants through `VERTEX_UVS_A_COMPRESSED` and `VERTEX_UVS_B_COMPRESSED` shader defs and `decompress_vertex`. — [bevy_pbr forward_io.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/forward_io.wesl), [bevy_pbr prepass/mod.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/prepass/mod.rs)
- Bevy's `VertexOutput` carries `uv` (location 2), `uv_b` (location 3), `color` (location 5) and `@interpolate(flat) instance_index`. The prepass also forwards `uv_b` when `ATTRIBUTE_UV_1` is present. — [forward_io.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/forward_io.wesl), [prepass/io.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/prepass/io.wesl)
- `Material` and `MaterialExtension` both expose `vertex_shader()`, `prepass_vertex_shader()` and `deferred_vertex_shader()`. Shadow-map rendering goes through `PrepassPipeline` (`render/light.rs`). A custom vertex format therefore has to be decoded in the main **and** prepass vertex shaders. — [bevy_pbr material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/material.rs), [extended_material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/extended_material.rs), [render/light.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/light.rs)
- Per-vertex AO prevents merging when values differ ([0fps, Ambient occlusion for Minecraft-like worlds](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/), already used in `mesher.rs`). ADR 0019 already states "two faces only merge if all their vertex attributes are equal".

### Inferences
- **Today's vertex cost:** position f32×3 (12 B) + normal f32×3 (12 B) + color f32×4 (16 B) = 40 B per vertex, 160 B per quad plus 24 B of u32 indices. Adding `UV_0` and `UV_1` as f32×2 brings it to 56 B per vertex. Built-in compression (pos 8 + normal 4 + uv0 4 + uv1 4 + color 4) gives **24 B per vertex**, and u16 indices give 12 B per quad, about 2.5× smaller than today with zero shader work. A custom 8 B vertex reaches 32 B + 12 B per quad, or about 8 B per quad with vertex pulling.
- **Recommended stage-1 attribute layout (no custom vertex shader):**
  - `ATTRIBUTE_POSITION`, `ATTRIBUTE_NORMAL`: unchanged.
  - `ATTRIBUTE_UV_0`: face-local tiling coordinates in block units, 0..w and 0..h for a greedy quad of w×h blocks, with the per-face rotation already applied. The sampler uses `AddressMode::Repeat`.
  - `ATTRIBUTE_UV_1`: `(layer as f32, flags as f32)`. Flags hold: overlay present, emissive, animated, tint-on-overlay-only. f32 represents integers exactly up to 2^24. In the fragment shader, `round()` the value before `u32()`, because `uv_b` is interpolated, not flat. Do **not** compress UV1: the Unorm16 min/max remap would change the integers.
  - `ATTRIBUTE_COLOR`: tint × AO (ADR 0019), unchanged.
- **Compressed UV0 is probably safe but must be checked.** The remap of 0..32 into Unorm16 has an error of about 32/65535 ≈ 0.0005 block, or about 0.016 texel at 32 px. That should be invisible with nearest sampling, but check seams at integer boundaries (prototype item).
- **Stage-2 packed vertex (only if measurements show vertex memory or upload is the bottleneck):** two u32 per vertex.
  - word0: x, y, z (6 bits each, 0..32), normal index (3 bits), AO (2 bits), corner id (2 bits) and a spare bit.
  - word1: texture layer (12 to 16 bits), tint lattice index or packed tint, and flags.
  - Positions of non-cube models need finer precision, so models would keep a second, unpacked vertex stream (Q5).
  - Cost: custom `vertex_shader` + `prepass_vertex_shader` + manual `Aabb` (Bevy computes AABBs from `ATTRIBUTE_POSITION`) + losing Bevy's standard attribute plumbing.
  - Defer it: the same stage-1 data can be packed later without changing content formats.
- **Greedy merge key:** (texture layer, overlay layer, face rotation, tint value, AO ×4, flags). Random variants chosen per block in the mesher add the variant to the key, so they reduce merging. Variants chosen in the fragment shader from the world block coordinate keep merging intact. That needs the chunk origin (the mesh transform, or `world_position` minus `fract`) and an f32 precision check far from the origin (Q3).
- **Async meshing:** the per-face texture lookup is a registry table read: `BlockId` → 6 face entries of (layer, overlay, rotation, flags). It is O(1) and stays in `game_voxel`, which knows no Bevy and no images: layer ids are plain `u16`/`u32` resolved by the client at load.

### Gaps
- No primary source on how Bevy's frustum culling and the GPU preprocessing behave with a mesh lacking `ATTRIBUTE_POSITION` (stage 2). Verify by prototype.
- Precision of Bevy's `Snorm16x4` position relative to the AABB for 32-block chunks: computed as about 32/65535 block, not measured for seams between adjacent chunks with different AABBs. **This can create T-junction cracks between chunks.** Prototype item.

---

## Q3. Per-face textures, overlays, random variants, animated, connected and emissive textures

### Takeaway
Every reference engine converges on the same data model. A block declares **per-face textures**, with shorthands (`all`, `top`/`bottom`/`side`, `end`/`side` for pillars). An optional **overlay** layer is drawn on top and is the only part tinted (grass side). **Random variants** are chosen by a deterministic hash of the block position. **Animation** is a frame strip plus timing metadata. Connected textures are an optional client feature. Emission is a per-texture flag or mask. All of these fit in one array texture plus a few per-face flags.

### Cited Findings
- Luanti tiles order: "+Y, -Y, +X, -X, +Z, -Z", and "List can be shortened to needed length". `overlay_tiles`: "these textures are drawn on top of the base tiles. You can use this to colorize only specific parts of your texture." "Since such tiles are drawn twice, it is not recommended to use overlays on very common nodes." — [Luanti API, definition tables](https://api.luanti.org/definition-tables/)
- Luanti tile fields:
  - `align_style` ("node", "world", "user"): "whether the texture will be rotated with the node or kept aligned with its surroundings".
  - `scale`: makes a texture "span several (exactly `scale`) nodes" (world-aligned only).
  - `color`: multiplies the texture.
  - Animation `vertical_frames {aspect_w, aspect_h, length}` and `sheet_2d {frames_w, frames_h, frame_length}`.
  — [Luanti API, definition tables](https://api.luanti.org/definition-tables/)
- Minecraft model faces have `tintindex` (default -1, no tint), `cullface`, `rotation` (0/90/180/270) and `uv`. — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model). Blockstate arrays: "If set to an array, the model is chosen randomly from the options given". — [Blockstates definition](https://minecraft.wiki/w/Blockstates_definition). Weight math: a model's probability = its weight / sum of weights (default weight 1). — [Minecraft Wiki, Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models), via search snippet. A Forge forum reply says the choice is seeded by the block position, so it is stable per position. This is a forum source, not official. — [Forge forum 53850](https://forums.minecraftforge.net/topic/53850-question-about-blockstate-and-variant)
- Minecraft animated textures: `<texture>.png.mcmeta` with `animation { interpolate, width, height, frametime (ticks), frames: [index | {index, time}] }`. Frames are stacked vertically (or in a grid) and are all the same size. The `.mcmeta` `texture` object also has `mipmap_strategy` (`auto`, `mean`, `cutout`, `strict_cutout`, `dark_cutout`) and `alpha_cutoff_bias`. — [Minecraft Wiki, Resource pack](https://minecraft.wiki/w/Resource_pack)
- Bevy `Globals.time` is "The time since startup in seconds" and "Wraps to 0 after 1 hour". `frame_count` is also available. — [bevy_render globals.wesl](https://docs.rs/crate/bevy_render/0.20.1/source/src/globals.wesl)
- Hytale (2019 post, marked outdated): "transition textures" are "an extra quad with a specific texture that can appear at the boundary between different blocks", "defined on a per-block basis, with a set of valid blocks that it can target". Leaf blocks are rotated randomly when placed. Grass and leaves sway through shader vertex displacement. "Hytale's creative tools can be used to change the RGB tint of any block." — [Hytale, Exploring Hytale's block tech](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)
- Vintage Story blocks use `"textures": { "all": {...} }` or per-face `up/down/north/south/east/west`. Shapes reference textures by `#code`, mapped in the block JSON. Variant placeholders such as `texture-{variant}` exist. — [VS wiki, Modding:Textures](https://wiki.vintagestory.at/Modding:Textures)
- Luanti `glasslike_framed_optional` "switches between the above 2 drawtypes according to the menu setting 'Connected Glass'", so connected glass is a client-side option. — [Luanti API, nodes](https://api.luanti.org/nodes/)
- stb_voxel_render: a 2-texture blend per face (alpha composite, or modulate ×2 so mid-grey detail maps stay neutral), and "If alpha exceeds 1.0, the face is fullbright" (emissive via the palette). — [stb_voxel_render.h](https://raw.githubusercontent.com/nothings/stb/master/stb_voxel_render.h)

### Inferences
- **Per-face model (data):** `textures: (all: "core:stone")`, `(top: .., bottom: .., side: ..)`, `(end: .., side: ..)`, or the six explicit faces. Validation expands these to six resolved layer ids. A face may add `rotation` (0/90/180/270) and `align: block | world` ("world" keeps the pattern continuous across rotated blocks).
- **Grass side with tint only on the overlay.** ADR 0019's `tint_faces` (top) handles the grass top. The grass side needs base dirt (untinted) plus a grass-fringe overlay (tinted).
  - Two-layer sampling in a single pass: the fragment samples `base` and `overlay` (overlay layer in `UV_1` or a per-texture table) and composites `mix(base, overlay * tint, overlay.a)`.
  - The tint then can no longer just be multiplied into `ATTRIBUTE_COLOR` for those faces. Either AO goes alone into `COLOR` and the tint into another channel, or the overlay flag tells the shader to apply `COLOR.rgb` only to the overlay.
  - Simplest: `COLOR.rgb` = tint, `COLOR.a` = AO factor. The shader applies the tint to the whole face or to the overlay only depending on a flag. **This is a change to ADR 0019's "tint × AO in COLOR" rule and must be amended there.**
  - Alternative (Luanti): draw the overlay as a second coplanar quad. It doubles the faces and needs depth bias, so it is rejected.
- **Random variants:** `variants: [("core:stone_0", weight: 3), ("core:stone_1", weight: 1)]` plus `random_rotation: true` (grass top, leaves). The variant is chosen by a deterministic integer hash of `BlockPos` (no world seed, no network). It is computed in the mesher, which is pure and testable, unless greedy merging matters more. In that case a world-space shader hash picks `layer + hash(floor(world_pos - normal*0.5)) % n` per block cell. For the shader variant, f32 precision of `world_position` limits correctness far from the origin: 32 px texels need a 1/32 block resolution, which f32 keeps up to about 2^18 = 262 144 blocks. That is a prototype check.
- **Animated textures:** frames become consecutive array layers. A per-texture table `(base_layer, frame_count, frame_ticks)` lives in a small `Image` read with `textureLoad` (portable, no storage-buffer binding arrays), or the frame duration lives in the flags. The shader computes `layer = base + (u32(time * fps) % frames)`. The one-hour `time` wrap causes one visible frame jump per hour. Avoid it by feeding our own wrapped `u32` tick (frame counter modulo the LCM of the loops) as a uniform in the material extension. Animation needs no remeshing and costs no CPU per frame.
- **Connected textures (glass):** postpone. When needed, the client-only "same-block neighbour" mask (6 to 8 bits) is computed in the mesher and selects one of 47 layers (the standard CTM set) or a frame-plus-centre pair (Luanti style). It is an optional client setting, like Luanti's.
- **Emissive (furnace front, campfire, lava):** a per-texture `emissive` flag, or an optional emission mask layer `emissive: "core:furnace_front_glow"`. The toon shader adds `albedo * mask * strength` after lighting (fullbright where the mask is set), the stb idea. Real light emission (lighting the surroundings) is a separate gameplay and lighting feature (Minecraft `light_emission`), not a texture property.

### Gaps
- Minecraft's exact position hash for variant selection, and whether it involves the world seed, is not confirmed from an official source.
- The canonical "47-tile" CTM layout is cited from community memory only: no primary source was fetched. Verify before implementing connected textures.
- Coverage-preserving mip algorithms for cutout textures (`mipmap_strategy: cutout` in Minecraft) are not described by the wiki page. Find the algorithm (alpha-test coverage preservation, e.g. Castaño's) before stage 3.

---

## Q4. Transparency: opaque, cutout, translucent in Bevy 0.20, and single-material batching

### Takeaway
In Bevy 0.20, the **alpha mode is a property of the material instance and decides the render phase**: Opaque and AlphaToCoverage go to `Opaque3d`, `Mask` to `AlphaMask3d`, Blend/Premultiplied/Add/Multiply to `Transparent3d`. Transparent items are **sorted per mesh**, by the mesh's world AABB centre, not per face. So a chunk needs **up to three meshes and three shared material handles** (opaque, cutout, translucent). Each phase still batches across all chunks, so draw calls grow by at most 3× per visible chunk, not per block. Translucent faces inside a chunk need a CPU sort order. Water (mostly coplanar) and glass need different care. Bevy 0.20's built-in OIT is an alternative to evaluate.

### Cited Findings
- `AlphaMode` variants: `Opaque`, `Mask(f32)`, `Blend`, `Premultiplied`, `AlphaToCoverage` ("requires multisample antialiasing; if MSAA isn't on, this is identical to `AlphaMode::Mask` with a value of 0.5", "especially useful for complex transparent objects like foliage"), `Add` and `Multiply`. — [bevy_material 0.20.1 alpha.rs](https://docs.rs/crate/bevy_material/0.20.1/source/src/alpha.rs)
- Phase routing in `bevy_pbr::material`:
  - `Blend | Premultiplied | Add | Multiply => RenderPhaseType::Transparent`;
  - `Opaque | AlphaToCoverage => RenderPhaseType::Opaque`;
  - `Mask(_) => RenderPhaseType::AlphaMask`.
  - `Mask` adds `MeshPipelineKey::MAY_DISCARD`.
  — [bevy_pbr 0.20.1 material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/material.rs) (local `material.rs:689-697, 1304-1309`)
- Transparent items are added as `Transparent3d { sorting_info: TransparentSortingInfo3d::Sorted { mesh_center: <world_from_local>.transform_point3(mesh.aabb_center), depth_bias, .. } }`, so the sort is per mesh entity. — same file (local `material.rs:1431-1445`)
- Bevy 0.20 OIT: enable `OrderIndependentTransparencySettings` on the camera and `Material::enable_oit`. "Currently the supported alpha modes are `AlphaMode::Blend`, `AlphaMode::Premultiplied` and `AlphaMode::Add`". It uses 2 passes: a per-pixel linked list "in a big buffer", then a fullscreen sort and blend. A custom material must call `oit_draw(position, color)` and output no color. — [bevy_core_pipeline 0.20.1 oit/mod.rs](https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/src/oit/mod.rs)
- Luanti `use_texture_alpha`: `"opaque"`; `"clip"` ("either fully see-through or opaque depending on the alpha channel being below/above 50%"); `"blend"` ("comes at a performance cost"). — [Luanti API, definition tables](https://api.luanti.org/definition-tables/). The `liquid` drawtype "Hides faces shared with the same node". `glasslike`: "Only external sides of textures are visible". `allfaces` (leaves): "External sides of other nodes remain visible from inside". — [Luanti API, nodes](https://api.luanti.org/nodes/)
- Sodium translucency sorting (GFNI write-up, self-declared "somewhat outdated"):
  - single-plane or only coplanar quads "cannot overlap and thus sorting them is irrelevant";
  - two opposing normals with one plane each need nothing ("This covers many bodies of water");
  - with two opposing normals and several planes, "A static sort that orders faces by their normal distance is correct for any view direction";
  - otherwise, "the sort order of faces can only change when the camera crosses the face plane of one of the involved faces", which triggers re-sorts.
  - The newer approach generates "dynamic sort orders 60 percent faster than sorting quads by distance".
  — [douira, Sodium GFNI](https://hackmd.io/@douira100/sodium-sl-gfni). Sodium 0.7 added sorting "with quad splitting" for intersecting geometry, per Modrinth release notes (via search snippet, not opened): [Sodium versions on Modrinth](https://modrinth.com/mod/sodium/version/AQpu5aS1)

### Inferences
- **Three buckets per block (data: `render: opaque | cutout | translucent`).** The mesher outputs up to three index/vertex sets per chunk, and the client spawns up to three mesh entities, each with one of three global material handles (same shader, different `alpha_mode`). Batching holds: every chunk shares the material of its phase. This replaces the "glass is non-opaque" ponytail in `mesher.rs` with explicit culling rules:
  - opaque faces are culled by opaque neighbours;
  - cutout `allfaces` (leaves) keep faces between leaves, or cull them with an optional "fast leaves" setting;
  - translucent faces are culled against the **same block** (water–water, glass–glass), like Luanti's liquid and glasslike.
- **Cutout uses `Mask(0.5)`, not discard inside the opaque material.** `AlphaMask3d` gets matching prepass and shadow pipelines (`AlphaMask3dPrepass`), so leaves have holes in the depth/normal prepass. The outline post-process reads that prepass, and shadows need the holes too. `AlphaToCoverage` is nicer for foliage but needs MSAA. The outline post-process relies on prepasses, and MSAA with prepasses has a cost, so it is a prototype choice.
- **Translucent:** water is mostly one plane per chunk at sea level (ADR 0017 static water), so the "coplanar, no sort" case applies. Glass walls and water mixed with other translucent blocks need a CPU sort of the translucent index buffer per chunk, re-run when the camera crosses chunk-face planes (GFNI-like) or simply when the camera moves to another block. Start with "sort back to front from the chunk-local camera position on remesh, and again when the camera changes block cell, for near chunks only". Measure, and evaluate Bevy OIT as the alternative (no CPU sort, but memory per pixel and no WebGL2).
- **Mixed translucent blocks of different kinds in one chunk** (water + stained glass) are still one mesh sorted per face. That is correct if the per-face sort is correct. Bevy's per-mesh sort only orders chunks against each other, which is fine since chunks do not overlap.
- **Toon shader interaction:** all three materials use the same `ToonExt` fragment code. Only `alpha_mode` (and `enable_oit`, if chosen) differs. Keep the extension uniforms in one place so the three instances cannot diverge.

### Gaps
- Whether `ExtendedMaterial<StandardMaterial, ToonExt>` with `alpha_mode: Mask` correctly runs the extension's alpha logic in the prepass was not verified (`prepass_fragment_shader` of the extension). Prototype.
- OIT cost on our target GPUs and its interaction with the outline post-process (outlines read depth, and translucent surfaces do not write it) are unknown.
- Bevy has no built-in per-face transparency sorting. Nothing in 0.20 sources suggests one.

---

## Q5. Non-cube block models: formats, baked vs entity, culling, LOD

### Takeaway
Adopt the **Minecraft/Luanti "element boxes" model** as our own RON format. A model is a list of axis-aligned boxes (`from`/`to` in 1/16 or 1/32 block units, optional single-axis rotation), each with per-face texture refs, UVs, an optional `cullface` and an optional tint. Models are **baked into the chunk mesh** by the async mesher. Rotation and state come from block state, as rotation in 90° steps (Luanti `facedir`/`4dir`, Minecraft blockstate `x/y`). Author in **Blockbench "Java Block/Item"** (per-face UV, multiple textures, the exact same element concept) and convert with an import tool. Animated or interactive objects (opening chest, campfire flames, item frames) become **separate entities** with glTF, like characters. LOD: far chunks replace models with nothing or a cube approximation.

### Cited Findings
- Minecraft block models (Java):
  - elements "can have only cubic forms";
  - `from`/`to` "Values must be between -16 and 32";
  - `rotation {origin, axis, angle, rescale}`; since 25w16a block rotations are "no longer limited to multiples of 22.5", and 1.21.11 removed the [-45, 45] limit for block elements and allowed multiple axes;
  - faces `down/up/north/south/west/east` with `uv [x1,y1,x2,y2]` ("inconsistent if UV extends below 0 or above 16"), `texture "#var"`, `cullface`, `rotation` 0/90/180/270 and `tintindex`; "A missing face does not render";
  - `parent` inheritance; `textures` variables with `#`; `ambientocclusion` (default true); `light_emission` 0..15.
  — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- Blockstates: `variants` keyed by `"prop=value,..."` (or `""`), one model or an array chosen randomly; `multipart` with `when`/`apply`, `OR`/`AND` and `|` lists. — [Minecraft Wiki, Blockstates definition](https://minecraft.wiki/w/Blockstates_definition)
- Blockbench format table:
  - Java Block/Item has per-face UV yes, multiple textures yes, "Size limit 3x3x3 blocks", 1 cube rotation axis, no bone rotations, no model animations, texture animations yes;
  - rotation is "Limited to multiples of 22.5° before 1.21.6";
  - every format exports `.obj`, `.gltf` and `.bbmodel`.
  — [Blockbench wiki, Format features](https://www.blockbench.net/wiki/blockbench/formats)
- Luanti drawtypes: `normal`, `glasslike`, `glasslike_framed`, `allfaces`, `liquid`, `flowingliquid`, `torchlike`, `signlike`, `plantlike` ("Two crossed vertical textures"), `firelike`, `fencelike`, `raillike`, `nodebox` ("A node made of arbitrary boxes, used for stairs and slabs"), `mesh` ("Only static meshes are implemented") and `plantlike_rooted`. Nodebox types are `regular`, `fixed`, `leveled`, `wallmounted` and `connected` (with `connect_*`/`disconnected_*` boxes). Box format `{x1,y1,z1,x2,y2,z2}` in node units (cube `-0.5..0.5`). "To avoid collision issues, keep each value within the range of [-1.45, 1.45]." `paramtype2` `facedir` gives 24 rotations, `4dir` 4, `wallmounted` 6 directions; color variants pack palette indices with rotation bits. — [Luanti API, nodes](https://api.luanti.org/nodes/)
- Luanti mesh formats are glTF, OBJ, B3D and X. "For glTF models: 10 units = 1 node", "For obj models: 1 unit = 1 node". "Using static glTF or obj models is recommended." — [Luanti API, definition tables](https://api.luanti.org/definition-tables/)
- Vintage Story shapes are JSON element trees in `shapes/block|item|entity`, authored with the VS Model Creator. Faces reference `#texture` codes mapped by the block JSON. — [VS wiki, Asset Type - Shapes](https://wiki.vintagestory.at/Modding:Asset_Type_-_Shapes), [Modding:Textures](https://wiki.vintagestory.at/Modding:Textures)
- Hytale blocks can be "a plain cube with a texture on each face, a model and textures made in Hytale Model Maker, or a hybrid of both". Doors, chests and levers switch state by swapping the block and "playing an animation on its model". — [Hytale block tech (2019, outdated)](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)

### Inferences
- **One format, two authoring paths.**
  - Canonical: `models/<name>.ron` with `elements: [(from: (0,0,0), to: (32,16,32), faces: { up: (tex: "#top", cull: Up), .. })]` in 1/32-block units, matching the character grid.
  - Importer (`xtask` or a pack tool): Blockbench `.bbmodel` (or the exported Java JSON, units 1/16) → RON.
  - Do **not** load glTF into the chunk mesher: glTF has arbitrary triangles, no `cullface` semantics, and is overkill for boxes. glTF stays for entities (block entities, characters).
- **Model categories mapped to rendering paths:**
  - full cube (default, fast path);
  - box model baked into the chunk mesh (slab, stairs, fence posts, torch, crafting table, campfire logs);
  - cross/plant (two diagonal quads, cutout, no cullface);
  - block entity, separate glTF entity (chest lid animation, campfire fire particles and animated flames, signs with text).
  - A campfire is then a baked box model (logs) plus an emissive animated cross texture (flames), with optional particles. That needs no entity at all.
- **Culling rules for partial faces:**
  - each model face may name a `cullface` direction, and the face is dropped only if the neighbour in that direction **fully occludes** its opposite face;
  - each block gets a 6-bit "occludes face" mask computed at load from its model: a full cube occludes all 6, a bottom slab only `Down`, stairs `Down` plus one side;
  - faces without `cullface` are always emitted;
  - full cubes keep today's fast path;
  - AO for model faces: either none (Minecraft `ambientocclusion: false` for torches and plants) or computed from the same 0fps neighbours at the face's corners (approximate for inset faces).
  - `occludes` replaces today's binary `OPAQUE` flag for culling, but `OPAQUE` stays for AO and light.
- **Rotation and state.** Model rotation by block state should be restricted to 90° steps around Y (plus X for logs and pillars): 4dir/24-facedir in Luanti terms. Free element rotation (22.5°, Minecraft) exists only *inside* a model. Block state itself is gameplay data (server, wire) and is out of this note's scope: it decides which model variant is shown.
- **Greedy meshing does not apply to model faces.** They go to a "model faces" list appended to the chunk mesh, with UVs from the model, not tiled. With the stage-1 attribute layout (Q2) they share the same vertex format: UV_0 = model UVs in texel/32 units, UV_1 = layer. So no second material is needed.
- **LOD.** Distant-terrain LOD for voxels is outside this note. For models, the simple rule is: beyond N chunks, emit full-cube models only and drop small models such as torches and plants. Decorative props are invisible at distance anyway, and fog hides the cut (toon skill §1.5).

### Gaps
- The exact Blockbench Java Block/Item coordinate range in 1.21.6+ mode was not confirmed beyond the "3x3x3 blocks" size limit (consistent with -16..32).
- No source was fetched on how Vintage Story or Hytale compute AO and culling for partial-face models. The rules above are inferred from Minecraft's `cullface` and Luanti's drawtypes.
- Licensing of reusing Minecraft's JSON *schema* (not assets) was not checked. A format is generally not copyrightable, but this is not verified.

---

## Q6. Resource packs: layout, override packs, separating gameplay data (server) from appearance (client)

### Takeaway
Minecraft splits **data packs** (server: behaviour, worldgen) from **resource packs** (client: `assets/<ns>/textures|models|blockstates|...`), and resource packs stack by priority with whole-file override. For us: keep the block's **gameplay definition** (`blocks/<name>.ron`: solid, breakable, render bucket, `occludes` mask, collision/selection shape) in the content pack, synced and hashed per ADR 0012. Put its **appearance** (`assets/blocks/<name>.ron`: textures per face, model, variants, overlay, animation, emissive) plus PNGs in an `assets/` subtree that only the client reads and that a **client override pack** may replace by path. Anything that changes what is *hidden* (transparency, the model's occluded faces) is gameplay-relevant: x-ray risk.

### Cited Findings
- A resource pack needs only `pack.mcmeta`. Assets live in `assets/<namespace>/{textures,models,blockstates,atlases,lang,font,sounds,shaders}`. "The bottom-most pack loads first, then each pack above it replaces or merges loaded assets with ones it contains". Per-texture `.mcmeta` does not fall back to a lower pack's. Language files merge. — [Minecraft Wiki, Resource pack](https://minecraft.wiki/w/Resource_pack)
- Since 1.21.4 `models/block` and `models/item` are "purely for organization". — [Minecraft Wiki, Model](https://minecraft.wiki/w/Model)
- The `atlases` folder holds JSON controlling which textures enter which atlas. Animation only applies to textures stitched into an atlas. — [Minecraft Wiki, Resource pack](https://minecraft.wiki/w/Resource_pack)
- Data pack registry files are `data/<ns>/<registry>/<path>.json`, and the id comes from the path (from this project's earlier notes `research_notes/Content file layout/content_file_layout.md`, citing [Minecraft Wiki, Data pack](https://minecraft.wiki/w/Data_pack)).
- Server-side anti-xray exists because client textures can reveal ores: Paper's anti-xray replaces hidden ores. Mode 1 only hides ores fully enclosed by solid blocks. Docs: [PaperMC, Anti-Xray](https://docs.papermc.io/paper/anti-xray/) (via search snippet).
- Luanti `*_optional` drawtypes switch on a client menu setting, so appearance choices can be client-local. — [Luanti API, nodes](https://api.luanti.org/nodes/)

### Inferences
- **Layout proposal (one file per block, per the "Content file layout" notes):**
  ```
  content/core/
    pack.ron
    blocks/stone.ron                 # gameplay: synced, hashed (ADR 0012), server+client
    assets/
      blocks/stone.ron               # appearance: textures/model/variants/overlay/anim (client only)
      models/slab.ron                # box models (client only)
      textures/block/stone.png       # 32x32, sRGB
      textures/block/water.png       # frame strip 32x(32*n)
      textures/block/water.ron       # animation metadata (frametime, frames, interpolate)
  ```
  `assets/blocks/<name>.ron` is keyed by the same stable `namespace:name`. A missing appearance file falls back to a "missing texture" checker plus the block's legacy `color`, with a warning in dev builds and a collected validation error in pack CI.
- **What must stay in gameplay data, server side:** the collision/selection shape (a slab is half-height for physics), `render` bucket and `occludes` mask, and light emission level. Physics, AO and line of sight depend on them, and client override packs must not change them. The appearance model must be *consistent* with them, which validation checks: a model whose boxes exceed the collision shape is fine, but a full-cube appearance on a block declared `occludes: none` is a warning.
- **Client override packs (resource packs):** allow replacing `assets/**` files by path, in a user-ordered list, later wins. The server cannot see them (it never sends code or appearance, ADR 0009-0013). x-ray via a transparent stone texture is possible whatever we do. The mitigation is server-side: do not send hidden ore blocks (Paper-style obfuscation, or AOI that sends only exposed surfaces). That belongs to chunk streaming, not rendering. Record it as a known risk in `docs/INVARIANTS.md` or the server-authority skill.
- **Content hash:** gameplay files enter the ADR 0012 hash. Appearance files should not: server-pushed textures are not planned, and override packs must not break the handshake. If the server later wants to ship its own textures (custom server art), it would be a separate downloadable asset bundle, like a Minecraft server resource pack, which is a later ADR.
- **Texture ids:** textures referenced by name (`core:block/stone`) and resolved to array layers by the client at load, in deterministic order (pack load order, then name), so the mesher's layer ids are stable within one client session. Layer ids never go on the wire.

### Gaps
- How Minecraft resolves a missing model or texture inside an override chain (partial overrides referencing lower packs' textures) was not detailed beyond "replaces or merges".
- No primary source was found for Hytale's client/server asset split (its asset packs are reported server-distributed by community sites, not verified).

---

## Q7. Art pipeline and tooling for cartoon low-poly voxel block textures

### Takeaway
Treat block textures like the characters: **a single project palette of hue-shifted ramps**. Each texture draws from a few ramps (≤ ~10 colours per texture, the Faithful guideline). Use **large readable clusters** at 32 px, no lone pixels and limited dithering. Tintable textures are **neutral light greys**, coloured by the biome tint. Author in Aseprite, Krita or Blockbench's paint tools. Model in Blockbench (Java Block/Item). Automate checks in an `xtask` command: size, power of two, single resolution, palette membership, tileability, alpha rules per render bucket, animation strip shape.

### Cited Findings
- Hue-shifted ramps: "9 swatches per ramp with a positive hue shift of 20 degrees between each", "20 is about as high as I go". Saturation peaks mid-ramp and never reaches 0 or 100%. "The biggest mistake is combining high saturation and brightness". Ramps without a hue shift "lack interest and be difficult to harmonize". Use one big project palette and pull sub-palettes, which "will ensure everything in your game has consistent colors". — [Slynyrd, Pixelblog 1: Color Palettes](https://www.slynyrd.com/blog/2018/1/10/pixelblog-1-color-palettes)
- Faithful 32× rules:
  - "the rougher a material is, the more dithering you should use";
  - "try to avoid lone pixels";
  - lines "should almost always be 1 pixel wide";
  - "keep the palette limited to more or less than 10 colours";
  - "darkest colours never directly border the lightest ones";
  - "there should never be large single-colour areas in your texture";
  - "Try to eliminate colour banding";
  - animated procedural textures (water, lava, fire) are exempt from the palette rule.
  — [Faithful f32 texturing guidelines](https://docs.faithfulpack.net/pages/textures/f32-texturing-guidelines)
- Tool support: PalettePainter (CLI ramp generator, Slynyrd-based) — [chickensoft-games/PalettePainter](https://github.com/chickensoft-games/PalettePainter). Lospec hosts a "hue shift" palette tag — [Lospec](https://lospec.com/palette-list/tag/hue%20shift).
- Blockbench Java Block/Item supports texture animations and per-face UV, and exports `.bbmodel`/`.gltf`/`.obj`. — [Blockbench formats](https://www.blockbench.net/wiki/blockbench/formats)
- The character pipeline already uses key colours and palettes with NEAREST 128×128 textures (`reports/Optimized modular voxel characters.md`). ADR 0019 asks for "neutral light bases", grayscale value checks and adjacent-biome palette pairing.

### Inferences
- **Style rules for blocks (proposed for the `toon-rendering` skill, or a new `block-texture-art` skill):**
  1. 32×32, one texel = 1/32 block.
  2. Every pixel comes from the project palette file (`content/core/palette.ron` or a `.gpl`). Animated fluids and fire are exempt, as in Faithful.
  3. At most about 8 to 10 colours per texture. Clusters of at least 2×2 px dominate. No lone pixels except deliberate highlights.
  4. Value structure first: check the texture in greyscale. Neighbouring materials (grass, dirt, stone) must stay distinct in value, not only in hue, so they read at distance and under quantized toon bands.
  5. Low internal contrast. The toon shader adds banding and outlines, so textures must not paint their own heavy shadows or outlines. Light "bevel" edges (1 px lighter top-left, darker bottom-right) are optional and must follow one global light convention.
  6. Tileable on all four edges. Check by rendering a 3×3 tiling.
  7. Tinted textures (grass top, leaves, water) are light neutral greys. The tint brings colour (ADR 0019). Overlays carry alpha only where tinted.
  8. Avoid high-frequency noise: it aliases under nearest sampling and fights the toon look. Prefer shapes (cracks, stones, planks) over grain.
- **Automated checks (`cargo xtask content-check` or the pack validator, all pure Rust over PNG + RON):**
  - PNG is sRGB RGBA8;
  - width = height = the pack's declared resolution (32), and for animations height = n × width;
  - power of two, needed for clean mips;
  - opaque bucket textures have alpha = 255 everywhere;
  - cutout textures have only alpha 0 or 255;
  - translucent textures are free;
  - every pixel is in the palette, unless the texture is marked `palette_exempt`;
  - colours-per-texture count ≤ N;
  - seam score: the difference between opposite edges against the interior's average neighbour difference, flagged above a threshold;
  - no unused or missing textures (all referenced names resolve, unreferenced files warn);
  - layer count vs 256 (WebGPU floor).
- **Preview tools:**
  - an `xtask texture-sheet` writes a contact sheet PNG: each texture tiled 3×3, its greyscale version and its mip levels. That catches seams, value problems and mip mush. It can also be reviewed in PRs;
  - in-game, a dev "block showcase" scene (toon skill §5) with a grid of all blocks under day, dusk and shadow, plus a hot-reload watcher on `assets/` (Bevy asset hot reload).
- **Blockbench workflow for models:** model in "Java Block/Item" at 16 units per block, or set the grid to 32 for 1/32. One texture per face reference, named `#top`/`#side` to match our RON variables. Export JSON, run the importer, review in the showcase. Keep `.bbmodel` sources in the repo next to the generated RON, the same convention as characters.

### Gaps
- No official Mojang or Hytale art-direction document on block texture readability was found. The original Jappa texture-update blog post was not located.
- No source measured "readability at distance" for 16/32/64 px. The 32 px choice is inferred from grid consistency with characters and Hytale's reported density.

---

## Q8. Performance: texture memory, draw calls, async meshing

### Takeaway
Texture memory is negligible: 256 layers of 32×32 RGBA8 with mips ≈ 1.3 MiB. Draw calls are bounded by phases × visible chunks, and batched per phase because handles are shared: at most 3 per chunk, often 1. The real costs are vertex memory and upload (fixed by compression, then packing), per-chunk translucent re-sorts, and two texture samples per fragment for overlay faces. Meshing cost grows modestly with per-face table lookups and the merge key.

### Cited Findings
- Bevy batches by pipeline, material and mesh. The shared-handle rule is in `.agents/skills/toon-rendering/SKILL.md` §4, and `reports/Optimized modular voxel characters.md` cites `material_bind_groups.rs`.
- Sodium stores 20 B per vertex with AO pre-multiplied into the colour ([CompactChunkVertex](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/vertex/format/impl/CompactChunkVertex.java)). stb_voxel_render's smallest implemented mode uses 20 B per quad ([stb_voxel_render.h](https://raw.githubusercontent.com/nothings/stb/master/stb_voxel_render.h)).
- Binary greedy meshing runs at about 65 µs per chunk, opaque only ([binary-greedy-meshing](https://docs.rs/crate/binary-greedy-meshing/0.5.2/source/README.md)).
- Luanti: overlays are "drawn twice" and are "not recommended ... on very common nodes"; `blend` "comes at a performance cost" ([Luanti definition tables](https://api.luanti.org/definition-tables/)).
- Bevy OIT stores fragments in "a big buffer" sized by `fragments_per_pixel_average` ([oit/mod.rs](https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/src/oit/mod.rs)).

### Inferences
- **Memory (computed):** 32×32×4 B = 4 KiB per layer, about 5.3 KiB with mips.
  - 256 layers ≈ 1.33 MiB;
  - 2048 layers ≈ 10.7 MiB;
  - at 64 px, ×4;
  - at 16 px, ÷4.
  Texture memory will not be the constraint. Chunk vertex buffers will: about 1,773 chunks in the default view (ADR 0019 figure) × a few thousand quads.
- **Overlay cost:** sampling two layers only on faces flagged "overlay" (grass sides) is a branch on a per-quad-uniform flag: coherent and cheap. A single-pass two-sample shader beats Luanti's second quad.
- **Draw calls:** the opaque phase batches all chunks (MDI on Vulkan and DX12; plain per-mesh draws on Metal and WebGPU, per the toon skill). Cutout and translucent add one more mesh per chunk *that has such blocks* (forests, lakes). Translucent is sorted per chunk entity, so it does not batch as well. Keep the translucent bucket rare (water, glass, ice).
- **Async meshing:** the extra work per face is a table lookup (6 resolved faces per `BlockId`), an optional position hash for variants, and model face emission for non-cube blocks. All of it is pure `game_voxel` code with no Bevy, so it stays in the existing async task. Model data must be shared read-only (an `Arc` of the resolved appearance table) with mesh tasks. The translucent sort can run in the same task on remesh, and again as a small separate task on camera-cell change.
- **Remesh triggers added by appearance:** none for animation (shader time). Variants chosen in the mesher change nothing at runtime. Connected textures add a neighbour dependency that is already covered by the 34³ padded sample.

### Gaps
- No Bevy 0.20 benchmark of chunk rendering with compressed vs uncompressed attributes was found. Measure with the `performance-profiling` skill.
- No measurement of Bevy's per-mesh `Transparent3d` sort cost at about 1,800 chunks was found.

---

## Q9. Recommended architecture and staged plan

### Takeaway
**Data:** gameplay `blocks/<name>.ron` (adds `render: opaque|cutout|translucent`, `occludes` mask and shape) plus client-only `assets/blocks/<name>.ron` (per-face textures, overlay, variants, animation, emissive, optional `model`) plus 32×32 sRGB PNGs plus box models in RON. **Storage:** one `texture_2d_array`, CPU-built mips, nearest magnification. **Mesh:** `UV_0` = tiling coords, `UV_1` = (layer, flags), `COLOR` = tint and AO, then Bevy attribute compression. **Shader:** the toon extension samples the array (and overlay), applies tint, animation and emission. **Transparency:** three buckets, three shared handles, a per-chunk translucent sort. **Non-cube:** box models baked by the mesher, glTF entities only for animated or interactive block entities.

### Cited Findings
- All supporting facts are cited in Q1 to Q8 above (Bevy 0.20 sources: `image.rs`, `image_loader.rs`, `mesh.rs`, `material.rs`, `alpha.rs`, `oit/mod.rs`, `forward_io.wesl`, `prepass/io.wesl`, `mip_generation/mod.rs`, `bindless.rs`, `as_bind_group.rs`, `globals.wesl`; wgpu-types `limits.rs`, `texture.rs`; Minecraft Wiki Model, Blockstates definition and Resource pack pages; Luanti nodes and definition tables; Blockbench formats; Sodium `CompactChunkVertex` and GFNI; stb_voxel_render; 0fps; Slynyrd; Faithful).

### Inferences

**Staged plan.**

- **Stage A (now, smallest useful slice, after the foundations gate): textured cubes.**
  1. `game_content`: appearance RON with `textures: (all | top/bottom/side | end/side | 6 faces)` and `rotation`; PNG validation (size 32, sRGB RGBA8, opaque alpha); deterministic texture ordering; the missing-texture fallback.
  2. `game_voxel` registry: per `BlockId`, 6 resolved `u16` layer ids plus a per-face flags byte.
  3. Mesher: emit per-face layer, face-local UVs (the naive mesher has 1×1 quads), and the layer in an output field.
  4. Client: build the array (`Image` with `depth_or_array_layers = n`), generate mips on the CPU, sampler nearest-mag + linear-mip + `Repeat`, set the `UV_0`/`UV_1` attributes, and the toon extension samples `texture_2d_array` with `round(uv_b.x)`.
  5. Tests: registry resolution, mesher UV/layer snapshot, PNG validation errors.
  6. Keep `color` as the fallback albedo for blocks without textures.
- **Stage B: tint and overlay.** Amend ADR 0019 to `COLOR.rgb` = tint and `COLOR.a` = AO. Add an overlay layer and a "tint overlay only" flag. Grass side gets dirt plus a tinted fringe.
- **Stage C: random variants** (mesher hash on `BlockPos`, weights, optional random rotation) and **animated textures** (frame strip → layers, a timing table texture, a custom wrapped tick uniform).
- **Stage D: cutout and translucent buckets.** Three meshes per chunk, `Mask(0.5)` foliage, translucent sort, same-block culling for water and glass. ADR 0017 water moves into the translucent mesh. Coverage-preserving mips for cutout.
- **Stage E: greedy meshing** with the merge key from Q2, and **Bevy attribute compression** (check seams at chunk edges).
- **Stage F: box models.** RON element format, `occludes` mask culling, cross/plant shape, 90° state rotations, the Blockbench importer in `xtask`, AO rules for inset faces.
- **Stage G (optional, measured):** emissive masks, connected glass, the `fwidth` pixel-art filter with anisotropy, the 8 B packed vertex with a custom vertex and prepass shader, block entities with glTF (chest, sign), and client override packs (`assets/**` replaced by path, user-ordered).
- **ADRs needed:**
  - "Block appearance: client-only appearance data and texture arrays", covering the split from gameplay, the array texture and the layer limit policy;
  - an amendment of ADR 0019 (`COLOR` channel use);
  - "Render buckets and translucency sorting", once stage D starts;
  - and, if it lands, "Client override (resource) packs", which must note the x-ray risk and the server-side mitigation.

**What a prototype must verify (before committing ADRs):**
1. `ExtendedMaterial<StandardMaterial, ToonExt>` with a `texture_2d_array` binding at 100+: it compiles in WESL, stays bindless or falls back cleanly on WebGPU, and works on Metal.
2. The `UV_1` layer passthrough in both the forward and prepass paths (shadows, depth/normal prepass for outlines), and `round()` vs interpolation error.
3. Nearest magnification + CPU mips: shimmer at 64+ blocks, compared side by side with linear + anisotropy ×8 + the IQ `fwidth` snap. Screenshots under the toon bands and outline post-process.
4. Bevy mesh compression on chunk meshes: no cracks between chunks with different AABBs (Snorm16 rounding), UV0 seams with `Repeat`, and the vertex memory saved.
5. `AlphaMode::Mask` foliage: holes visible in shadows and in the outline prepass; MSAA + `AlphaToCoverage` cost vs `Mask`.
6. Translucent: the per-chunk sort cost on camera-cell change at about 1,800 chunks vs Bevy OIT (memory, outline interaction).
7. The layer count limit reported by `RenderDevice::limits()` on the dev machines (Windows/DX12 or Vulkan, macOS/Metal), logged at startup.
8. Async meshing time per chunk with per-face lookups and model faces vs today (Tracy span).

### Gaps
- No team decision yet on 32 px vs 16 px: it is an art-direction call. Do a quick visual A/B in the showcase scene with the same three blocks at both resolutions.
- Whether the server should ever ship textures (custom server art) is a product decision, outside this research.
