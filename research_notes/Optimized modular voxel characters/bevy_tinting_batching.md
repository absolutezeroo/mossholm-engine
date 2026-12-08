# Tinting customizable voxel characters efficiently in Bevy 0.20 (batching, bindless, per-instance data, textures)

Method note: most API facts below were checked directly in the **Bevy 0.20.1 crate sources** (`bevy_pbr`, `bevy_render`, `bevy_render_macros`, `bevy_mesh`, `bevy_image`, `bevy_gltf`, `bevy_core_pipeline`, all 0.20.1, read from the local cargo registry) and in the **v0.20.0 tag examples** (`examples/shader/gpu_component_array_buffer.rs`, `assets/shaders/gpu_component_array_buffer.wesl`, `examples/shader/extended_material_bindless.rs` + `.wesl`, fetched from raw.githubusercontent.com at tag `v0.20.0`). Links point at docs.rs crate sources for 0.20.1 or the GitHub v0.20.0 tag. Facts confirmed only for older versions are marked as such.

## Q1. Comparing tint methods (a) material per colour, (b) index texture + palette, (c) baked vertex colours, (d) per-instance data

### Takeaway
How Bevy 0.20 batches draws: entities are grouped first by **pipeline + draw function + material bind group + mesh slab**, then by **mesh asset**. So the cheapest design is **one shared material for every character, plus a per-instance palette index** (method (d), optionally combined with (b)'s index texture). With that design the number of characters never multiplies draws or bind-group switches, and the result does not depend on bindless support. Method (a) is cheap only where bindless works (Vulkan, plus Metal with limits). Without bindless (WebGPU, WebGL2, DX12 as of the 0.16 table), every material becomes its own bind group and its own batch. Method (c) gives every player a unique mesh. That breaks instancing and costs VRAM, although multi-draw indirect partly hides it on Vulkan.

### Cited Findings

**How batching keys work in 0.20 (the basis for every comparison)**
- The opaque batch-set key is `Opaque3dBatchSetKey { pipeline, draw_function, material_bind_group_index: Option<u32>, slabs: MeshSlabs, lightmap_slab }`. Its doc says `material_bind_group_index` is "The ID of a bind group specific to the material instance. In the case of PBR, this is the `MaterialBindGroupIndex`." The bin key inside a batch set is `Opaque3dBinKey { asset_id }`, "Normally, this is the ID of the mesh". — [bevy_core_pipeline 0.20.1 core_3d/mod.rs](https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/src/core_3d/mod.rs)
- `bevy_pbr` queues materials generically. The same `queue_material_meshes` code builds these keys for any `Material`, `ExtendedMaterial` included, with `material_bind_group_index: Some(material.binding.group.0)` and `bin_key.asset_id = mesh_instance.mesh_asset_id()`. — [bevy_pbr 0.20.1 material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/material.rs)
- "In non-bindless mode, each bind group contains only one material", and the slot is always 0. In bindless mode "Bevy's renderer groups materials into bind groups" (slabs). — [bevy_render 0.20.1 material_bind_groups.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/material_bind_groups.rs)
- Only the `NoAutomaticBatching` component turns off a mesh's eligibility for automatic batching. `RenderMeshInstanceFlags::AUTOMATIC_BATCHING` is set to `!no_automatic_batching`. — [bevy_pbr 0.20.1 render/mesh.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/mesh.rs); [bevy_render 0.20.1 batching/mod.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/batching/mod.rs)
- Bevy 0.16 release notes: "Bevy supports automatic instancing for entities that share the same mesh and material". Per-instance differences "previously required custom rendering code or extra materials", which gave up automatic instancing, and `MeshTag` was introduced to avoid that trade-off. — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)

**(a) One `StandardMaterial` per slot per player**
- In bindless mode, a slab's capacity counts only *new* textures, samplers and buffers. Resources already in the slab are de-duplicated (`pre_existing_slot.is_none()`), and `UnpreparedBindingResource::Data` (the material's plain-data uniform) does **not** increment `allocated_resource_count`. A slab holds at most 0xFFFF material slots ("The material bind group slot is packed into 16 bits on the GPU"). — [bevy_render 0.20.1 material_bind_groups.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/material_bind_groups.rs)
- The default slab resource limit is `AUTO_BINDLESS_SLAB_RESOURCE_LIMIT = 64` on macOS/iOS and `2048` elsewhere. The documented reason: "work around `wgpu` performance problems involving large numbers of bindless resources. Also, some platforms, such as Metal, currently enforce limits". — [bevy_render 0.20.1 render_resource/bindless.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bindless.rs)
- `StandardMaterial` is declared `#[bindless(index_table(range(0..31)))]` in 0.20. — [bevy_pbr 0.20.1 pbr_material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/pbr_material.rs)
- AsBindGroup doc: "The purpose of bindless mode is to improve performance by reducing state changes. By grouping resources together into binding arrays, Bevy doesn't have to modify GPU state as often". — [bevy_render 0.20.1 render_resource/bind_group.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bind_group.rs)

**(b) Greyscale/index texture + small per-character palette, read by a material extension**
- `ImageLoaderSettings` in 0.20 has `is_srgb: bool`, `sampler: ImageSampler`, `texture_format: Option<TextureFormat>` and `format`. An index or mask texture can therefore be loaded as linear (non-sRGB) with a nearest sampler. — [bevy_image 0.20.1 image_loader.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/image_loader.rs)
- In bindless mode, `#[storage(N, read_only, binding_array(M))]` on a `Handle<ShaderBuffer>` field makes the material require `WgpuFeatures::BUFFER_BINDING_ARRAY | TEXTURE_BINDING_ARRAY`. Materials that use only textures, samplers and `data` buffers need only `TEXTURE_BINDING_ARRAY`. The macro comment reads: "Materials using only textures, samplers, and data buffers can use bindless without it (e.g. on Metal)." — [bevy_render_macros 0.20.1 as_bind_group.rs](https://docs.rs/crate/bevy_render_macros/0.20.1/source/src/as_bind_group.rs)
- `bindless_supported()` also requires `max_storage_buffers_per_shader_stage > 0` and enough `max_binding_array_sampler_elements_per_shader_stage`. — [bevy_render_macros 0.20.1 as_bind_group.rs](https://docs.rs/crate/bevy_render_macros/0.20.1/source/src/as_bind_group.rs)
- AsBindGroup doc: "Bevy doesn't currently support bindless buffers, except for those created with the `uniform(BINDLESS_INDEX, ConvertedShaderType, binding_array(BINDING_INDEX))` attribute. If you need to include a buffer in your object, and you can't create the data in that buffer with the `uniform` attribute, consider a non-bindless object instead." **This conflicts** with the v0.20.0 `gpu_component_array_buffer` example, which does use `#[storage(1, read_only, binding_array(4))] data: Handle<ShaderBuffer>` in a `#[bindless(index_table(range(0..4)))]` material. Storage buffers do seem to work in bindless mode when the platform has `BUFFER_BINDING_ARRAY`, and the doc comment appears stale. — [bind_group.rs 0.20.1](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bind_group.rs); [example v0.20.0](https://github.com/bevyengine/bevy/blob/v0.20.0/examples/shader/gpu_component_array_buffer.rs)

**(c) Vertex colours baked per character mesh at spawn**
- In 0.20's `pbr_fragment.wesl`, with `@if(VERTEX_COLORS)` set, `pbr_input.material.base_color = in.color;`. It is then multiplied by the material `base_color` (`pbr_input.material.base_color *= base_color;`) and by the base colour texture sample. Vertex colours therefore tint multiplicatively with the material colour and texture. — [bevy_pbr 0.20.1 render/pbr_fragment.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/pbr_fragment.wesl)
- `Vertex` input layout in 0.20: `@location(5) color: vec4<f32>` when `VERTEX_COLORS` is set. A per-vertex RGBA f32 colour costs 16 bytes per vertex. — [bevy_pbr 0.20.1 render/forward_io.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/forward_io.wesl)
- The bin key is the mesh asset id (see above). A unique mesh per player therefore gives each player its own bin, so no instancing across players. Under GPU-driven rendering, bins inside the same batch set are drawn with multi-draw indirect: "issues a single drawcall per list of object IDs". — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)

**(d) Per-instance data (`MeshTag`, `GpuComponentArrayBuffer`)**: details in Q3.
- `MeshTag` lives in the per-instance `Mesh` struct (`tag: u32`). Two entities that share mesh and material but have different tags stay in the same bin and the same instanced draw. — [bevy_pbr 0.20.1 render/mesh_types.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/mesh_types.wesl)
- The v0.20.0 `gpu_component_array_buffer` example spawns randomly coloured cubes. Its description says bindless is used when the platform supports it, "so all cubes can be drawn in a single draw call". — [Bevy example page](https://bevy.org/examples/shaders/gpu-component-array-buffer/)

### Inferences
- **Draw-call and bind-group scaling by method** (N = visible players, P = mesh primitives per character):
  - **(a) Without bindless** (WebGPU, WebGL2, DX12 per the 0.16 table): each per-player material is its own bind group, so its own batch set. That means about N×P draws, each with a bind-group switch.
  - **(a) With bindless** (Vulkan; Metal within its 64-resource slab, fine because players share textures and only plain data differs): every material lands in the same slab or bind group. You get about P bins, multi-drawn in about one call on Vulkan. The costs are about N×P material assets to manage, prepare and upload on change, and a CPU-side `Assets<StandardMaterial>` churn when outfits change.
  - **(b) and (d) with one shared material**: about P bins and one bind group, on **every** platform, bindless or not. Bindless becomes irrelevant to the character path because only one material instance exists. This is the most robust choice.
  - **(c)**: about N×P bins, since each mesh is unique. That is one multi-draw on Vulkan or DX12 MDI-capable paths, but N×P separate draw commands on Metal or WebGPU (no MDI there per the 0.16 table). No instancing.
- **Memory, rough order of magnitude with assumed vertex counts:**
  - (a): N×P small material entries. Data does not count toward the slab limit.
  - (b): one index texture shared by all players, plus N×slots×4 bytes of palette (1,000 players × 8 slots × RGBA8 = 32 KB).
  - (c): a full vertex buffer per player. A 1,000-triangle voxel model has roughly 2–3k unshared vertices. At about 40–56 bytes per vertex that is about 100–170 KB per player, so tens of MB for hundreds of players, plus mesh-allocator slab churn when meshes respawn.
  - (d): the same as (b), without the index texture if the colour slot is encoded per vertex or per primitive.
- **Recommended combination**: one `ExtendedMaterial<StandardMaterial, CharacterToonExt>` shared by all characters, a per-character `MeshTag` holding the palette row, and a palette lookup. The colour slot comes from one of: (i) an R8 index texture sampled with nearest and no mips, (ii) vertex colour used as a slot id, or (iii) one material per slot type rather than per player (P materials total, shared by everyone, the slot known from a material uniform).
  - Option (iii) is the simplest. It keeps standard UV textures for fixed-colour details: a "skin" material with `slot = 0`, a "hair" material with `slot = 1`, and so on. Each Blockbench part or primitive using that material reads `palette[tag][slot]`. Material count stays constant, around 8.
  - Fixed-colour details can use `slot = NONE` and keep the texture colour.
- **Complexity**: (a) and (c) need no shader work. (b) and (d) need a custom WESL fragment shader, but the toon `ExtendedMaterial` is planned anyway, so the extra cost is small.

### Gaps
- No benchmark numbers were found for 0.20 comparing "hundreds of material instances under bindless" against "one material + MeshTag". The scaling above is inferred from the batching keys, not measured.
- I did not confirm whether 0.17–0.20 changed the 0.16 platform table (e.g. DX12 multi-draw or bindless support). The 0.20 release notes do not discuss it.

## Q2. Automatic batching, GPU-driven rendering (MDI, GPU culling) and bindless with a shared mesh and different material instances; platform limits; `#[bindless]` on ExtendedMaterial

### Takeaway
Many entities that share a mesh but have **different non-bindless materials** are split into separate batch sets, one per material bind group. Under **bindless**, materials in the same slab share one bind group, so they batch and instance together; the per-instance `material_and_lightmap_bind_group_slot` selects the material. Bindless therefore does make "one material per player" cheap on Vulkan and, within limits, on Metal. It is **off on WebGPU, WebGL2 and DX12** (per the 0.16 table), so it cannot be relied on cross-platform. `#[bindless]` works on `ExtendedMaterial` in 0.20, but only when **both** the base and the extension are bindless, and the extension must move its index table off binding 0.

### Cited Findings
- GPU-driven rendering (0.16+): "The CPU supplies one buffer of transforms for all objects, then issues a single drawcall per list of object IDs (typically no more than 15 lists)". It is built on multi-draw indirect (MDI), MDIC, GPU transform and cull, a retained render world, and cached pipeline specialization. It is enabled by default on supported platforms for 3D meshes, skinned meshes included. — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)
- The 0.16 platform table, which may have changed since:
  - Windows Vulkan and Linux Vulkan: GPU transform, MDI and GPU cull, and bindless all supported.
  - DX12 and OpenGL: GPU transform yes, MDI no, bindless no.
  - macOS/iOS Metal: GPU transform yes, MDI no, bindless "Limited (lower limits, possibly more drawcalls)".
  - Web WebGPU: GPU transform yes, MDI no, bindless no.
  - WebGL2: none of the three.
  - Android: CPU fallback on denylisted drivers.
  - Source: [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)
- The 0.16 notes also said "Materials with custom WGSL shaders default to CPU-driven rendering" and that morph-target meshes are CPU-driven. — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/). **Possibly outdated in 0.20**: the 0.20 `material.rs` queues every `Material` (custom ones included) through the same `BinnedRenderPhaseType::mesh(mesh_instance.should_batch(), &gpu_preprocessing_support)` path. — [bevy_pbr 0.20.1 material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/material.rs)
- 0.20 GPU preprocessing modes: `GpuPreprocessingMode::None` when compute is unavailable, the backend is `Gl`, or the device is a non-supported Android model. `PreprocessingOnly` when `INDIRECT_FIRST_INSTANCE | IMMEDIATES` features are missing, or when there are fewer than 12 storage textures or fewer than 10 storage buffers per stage. `Culling` otherwise. — [bevy_render 0.20.1 batching/gpu_preprocessing.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/batching/gpu_preprocessing.rs)
- Bindless needs `TEXTURE_BINDING_ARRAY` (plus `BUFFER_BINDING_ARRAY` if buffer binding arrays are used), `max_storage_buffers_per_shader_stage > 0`, and enough sampler binding-array elements. A material is bindless only if `bindless_slot_count.resolve() > 1` as well (`material_uses_bindless_resources`). — [bevy_render_macros 0.20.1 as_bind_group.rs](https://docs.rs/crate/bevy_render_macros/0.20.1/source/src/as_bind_group.rs); [material_bind_groups.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/material_bind_groups.rs)
- `ExtendedMaterial` in 0.20 combines its bind groups through `bevy_render::combined_bind_group`: "We only enable bindless if both the base material and its extension are bindless. If we do enable bindless, we choose the smaller of the two slab size limits." `ExtendedMaterial::bindless_supported = B::bindless_supported(..) && E::bindless_supported(..)`. — [bevy_render 0.20.1 combined_bind_group.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/combined_bind_group.rs); [bevy_pbr 0.20.1 extended_material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/extended_material.rs)
- Bindless `ExtendedMaterial` recipe (v0.20.0 `extended_material_bindless` example):
  - Rust side: `#[derive(Asset, Clone, Reflect, AsBindGroup)] #[data(50, ExampleBindlessExtensionUniform, binding_array(101))] #[bindless(index_table(range(50..53), binding(100)))]`, with `#[texture(51)] #[sampler(52)] modulate_texture: Option<Handle<Image>>`. Because StandardMaterial's index table already occupies binding 0, the extension needs `index_table(..., binding(100))`.
  - WESL side: `@if(BINDLESS)` blocks import `bevy_pbr::render::pbr_bindings::{material_array, material_indices}`, and `@else` imports `material`.
  - Source: [example rs v0.20.0](https://github.com/bevyengine/bevy/blob/v0.20.0/examples/shader/extended_material_bindless.rs); [shader v0.20.0](https://github.com/bevyengine/bevy/blob/v0.20.0/assets/shaders/extended_material_bindless.wesl)
- In bindless mode the material slot for the current mesh is `mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu`. That per-instance slot is what lets different material instances share one instanced draw. — [bind_group.rs 0.20.1 AsBindGroup docs](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bind_group.rs); [mesh_types.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/mesh_types.wesl)
- `data(...)` vs `uniform(...)`: in bindless mode `data` produces a single `array<T>` storage buffer rather than a `binding_array` of buffers, and "For efficiency reasons, `data` is generally preferred over `uniform`". — [bind_group.rs 0.20.1](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bind_group.rs)
- Shader code must handle both modes: "Because not all platforms support bindless resources, you should check for the presence of this definition via `@if` and fall back to standard bindings". — [bind_group.rs 0.20.1](https://docs.rs/crate/bevy_render/0.20.1/source/src/render_resource/bind_group.rs)
- WebGPU in browsers: Chrome's "New in WebGPU 155–156" says bindless "is now available for early experimentation on Android, Linux, and Windows", linking to a write-up at toji.dev (2026-10-06). It is not shipping by default. — [Chrome WebGPU 155–156 notes](https://developer.chrome.com/blog/new-in-webgpu-155-156.md.txt)

### Inferences
- On Vulkan desktop, approach (a) with bindless gives roughly the same draw count as one shared material. The only remaining per-player cost is CPU and asset bookkeeping: about N×P material assets, extraction and preparation on each change, and more data in the slab's `array<StandardMaterial>`.
- On Metal, the 64-resource slab limit hardly matters for (a) because every player shares the same texture and sampler and plain data is not counted. The 0.16 notes still warn of "possibly more drawcalls".
- On WebGPU (no bindless, no MDI per 0.16), approach (a) degrades to about N×P draws with bind-group switches. One shared material with MeshTag stays at about P instanced draws.
- If the toon `ExtendedMaterial` must be bindless (the project's toon-rendering skill aims for a single bindless material for terrain batching), adding a `#[storage(..., binding_array(..))]` palette buffer forces `BUFFER_BINDING_ARRAY`. That disables bindless for that material type on Metal. A small palette texture (Image) or `data` avoids this. Characters could also use a separate, non-bindless character material type: only one instance exists, so bindless gains nothing there.
- Blockbench glTF exports usually produce several mesh entities per character (one per part or primitive). Draw count per character is then driven by part count P, so keeping P low (one primitive per bone group, not one per slot) matters more than the tint method once instancing works.

### Gaps
- I found no 0.17–0.20 release-note confirmation of DX12 bindless or MDI status. The 0.20 release notes and the 0.19→0.20 migration guide say nothing on bindless or batching changes ([0.20 notes](https://bevy.org/news/bevy-0-20/); [migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/)).
- I could not verify whether Bevy 0.20 on WebGPU can use Chrome's experimental bindless. It probably cannot without a wgpu feature mapping.

## Q3. Per-instance data APIs in 0.20 (`MeshTag`, instance index, `GpuComponentArrayBuffer`) and reading a per-entity palette from a storage buffer

### Takeaway
Yes. `MeshTag` (introduced in 0.16; constructor changed in 0.20 to `MeshTag::new(x)` / `.value`) is a `u32` per mesh instance, readable in any stage via `mesh[instance_index].tag` or `mesh_functions::get_tag(instance_index)`. 0.20 also ships `GpuComponentArrayBuffer`/`GpuComponentArrayBufferPlugin`: a component on an entity is packed into one shared `ShaderBuffer`, and Bevy manages the `MeshTag` for it automatically. It works per *mesh entity*, though. For a multi-part glTF character, hand-managing a palette-row `MeshTag` on every part is simpler.

### Cited Findings
- 0.20 `MeshTag` doc: "A component that stores an arbitrary index used to identify the mesh instance when rendering. You can fetch the value of the tag in the shader using the `tag` field on `bevy_pbr::mesh_bindings::mesh`." Constructors are `MeshTag::new(value: u32)`, `MeshTag::with_type::<T>(value)` and `with_type_id`. The field is `pub value: u32` and it implements `Deref`. — [bevy_mesh 0.20.1 components.rs](https://docs.rs/crate/bevy_mesh/0.20.1/source/src/components.rs)
- Migration 0.19→0.20: "`MeshTag(x)` becomes `MeshTag::new(x)`. Reading the value changes from `tag.0` to `tag.value`, and `Deref` still works." — [0.19→0.20 migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/)
- 0.16 introduction: `MeshTag(1234)`, read with `mesh_functions::get_tag(vertex.instance_index)`, meant to be combined "with storage textures or the `ShaderStorageBuffer` asset" (0.16 naming). — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)
- WESL in 0.20:
  - `struct Mesh { ... material_and_lightmap_bind_group_slot: u32, /// User supplied index to identify the mesh instance  tag: u32, ... }`
  - `fn get_tag(instance_index: u32) -> u32 { return mesh[instance_index].tag; }` in `bevy_pbr::render::mesh_functions`, guarded by `@if(!MESHLET_MESH_MATERIAL_PASS)`.
  - `VertexOutput` carries `@location(6) @interpolate(flat) instance_index: u32`, so the fragment stage can read the tag.
  - Sources: [mesh_types.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/mesh_types.wesl); [mesh_functions.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/mesh_functions.wesl); [forward_io.wesl](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/forward_io.wesl)
- `GpuComponentArrayBuffer` (0.20, `bevy_render::gpu_component_array_buffer`): "A lightweight mechanism to expose component data that may differ between mesh instances to the GPU in the form of a [`ShaderBuffer`]."
  - Trait items: `type QueryData`, `type QueryFilter`, `type Out: NoUninit + AnyBitPattern`, `fn extract_component(item) -> Option<Self::Out>` (returning `None` removes the entry), plus optional `label()` and `buffer_usage()`.
  - The plugin `GpuComponentArrayBufferPlugin::<C>` inserts the resource `GpuComponentArray<C> { pub buffer: Handle<ShaderBuffer>, .. }` and runs `update_components::<C>` in `PostUpdate`.
  - On removal it swap-removes and re-tags the displaced entity.
  - In debug builds it warns if it overwrites an existing app-owned `MeshTag`. Multiple `GpuComponentArrayBuffer` components on the same mesh are "not presently supported".
  - The buffer grows by a factor of 1.5.
  - Source: [bevy_render 0.20.1 gpu_component_array_buffer.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/gpu_component_array_buffer.rs)
- MeshTag doc: "When using a `GpuComponentArrayBuffer`, the tag represents the index of the mesh instance data in the buffer... Bevy automatically manages the tag". — [bevy_mesh 0.20.1 components.rs](https://docs.rs/crate/bevy_mesh/0.20.1/source/src/components.rs)
- Example wiring (v0.20.0 `gpu_component_array_buffer`):
  - Component and output: `CustomMaterialData { color: Vec3 }` maps to `#[repr(C)] GpuCustomMaterialData { color, pad: u32 }` (Pod; "copied byte-by-byte", padded manually to 16 bytes). Its `QueryFilter = Changed<CustomMaterialData>`.
  - Material: `#[bindless(index_table(range(0..4)))]` with `#[storage(1, read_only, binding_array(4))] data: Handle<ShaderBuffer>`. It is set from `Res<GpuComponentArray<CustomMaterialData>>.buffer.clone()`.
  - Shader, fragment stage: `let tag = mesh[in.instance_index].tag;`. Bindless reads `material_data[material_indices[slot].data].data_array[tag].color`; non-bindless reads `material_data.data_array[tag].color`.
  - The data struct must be wrapped (`struct CustomMaterialDataArray { data_array: array<CustomMaterialData> }`) because "`binding_array<array<CustomMaterialData>>` isn't currently accepted by Naga".
  - Sources: [example rs](https://github.com/bevyengine/bevy/blob/v0.20.0/examples/shader/gpu_component_array_buffer.rs); [example wesl](https://github.com/bevyengine/bevy/blob/v0.20.0/assets/shaders/gpu_component_array_buffer.wesl); [example page](https://bevy.org/examples/shaders/gpu-component-array-buffer/)
- `ShaderBuffer` API changes in 0.20:
  - `ShaderBuffer::new` takes a `Vec<T>`.
  - `From<Vec<T>>` replaces `From<T>`.
  - `set_data` and `resize_in_place` are removed (use `extend`/`extend_from_slice`, or `resize_buffer` and `resize`).
  - `data` is now `ShaderBufferData`.
  - `buffer_description` is replaced by `label` and `buffer_usage`.
  - `cast_slice` and `cast_slice_mut` are added.
  - Source: [0.19→0.20 migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/). The asset type is `bevy_render::storage::ShaderBuffer` ([storage.rs 0.20.1](https://docs.rs/crate/bevy_render/0.20.1/source/src/storage.rs)).
- Storage buffers do not exist on some platforms. `bevy_render::storage_buffers_are_unsupported(limits)` returns `limits.max_storage_buffers_per_shader_stage == 0` (e.g. WebGL2). — [bevy_render 0.20.1 lib.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/lib.rs)
- Feature request background: issue #13373 "User provided mesh binding / per-instance mesh data". — [GitHub #13373](https://github.com/bevyengine/bevy/issues/13373)

### Inferences
- **For multi-part glTF characters**, `GpuComponentArrayBuffer` gives each mesh entity its own array entry. A character with P parts would need the palette component duplicated on every part, using P×N entries. A lighter alternative:
  - Allocate one palette row per character yourself.
  - After the scene spawns (e.g. on `SceneInstanceReady`), insert `MeshTag::new(row)` on every descendant that has `Mesh3d`.
  - Store the rows in one `ShaderBuffer` (read-only storage) or in one small `Image` (width = slots, height = max players, RGBA8 or `Rgba8UnormSrgb`, read with `textureLoad(palette, vec2(slot, tag), 0)`; no sampler needed).
  - Do not mix with `GpuComponentArrayBuffer` on the same entities: it overwrites `MeshTag`.
- The palette-texture variant works on WebGL2 (no storage buffers) and keeps a toon `ExtendedMaterial` bindless-eligible on Metal (textures only). The storage-buffer variant is simpler to update in place (`ShaderBuffer` with `cast_slice_mut`).
- The tag is in the per-instance `Mesh` struct, so it is available in the prepass and shadow passes too. That only matters if outline or shadow passes need the tint.

### Gaps
- I did not find the PR number or the version where `GpuComponentArrayBuffer` first landed. It exists in 0.20.1. A search hit references `bevy_render` 0.15 having a file of the same name, but that is probably an older, unrelated `GpuComponentArrayBuffer` (old `GpuArrayBuffer`-based design), so I did not verify it.
- I did not verify how cheap it is to update a palette `Image` asset every frame. Mutating an `Image` re-uploads the whole texture, which is negligible at 32 KB but unmeasured.

## Q4. Texture settings for voxel textures (nearest filtering, glTF sampler import, mipmaps, atlas bleeding, atlas vs per-slot)

### Takeaway
- **Sampler**: use `ImagePlugin::default_nearest()`, or per asset `ImageLoaderSettings { sampler: ImageSampler::nearest(), .. }`, or per glTF `GltfLoaderSettings { default_sampler: Some(ImageSamplerDescriptor::nearest()), override_sampler: true, .. }`. Bevy's glTF loader honours a file's NEAREST `magFilter`/`minFilter`, and Blockbench glTF exports reportedly already set nearest. Note that `GltfPlugin::default_sampler` defaults to **linear**.
- **Mipmaps**: images get only 1 mip level unless they are processed or compressed (0.20 `CompressedImageSaver` generates mips) or `MipGenerationJobs` is used. Index or mask textures must **not** be mipmapped or linearly filtered.
- **Atlas**: pad the atlas (edge-extruded gutters) if it is mipmapped.

### Cited Findings
- `ImagePlugin::default_nearest()` = `ImagePlugin::default().with_default_sampler(ImageSamplerDescriptor::nearest())`. `ImageSamplerDescriptor::nearest()` sets `mag_filter`, `min_filter` and `mipmap_filter` to `ImageFilterMode::Nearest`. `ImageSampler::nearest()` = `ImageSampler::Descriptor(ImageSamplerDescriptor::nearest())`. — [bevy_image 0.20.1 image.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/image.rs)
- `GltfPlugin { default_sampler: ImageSamplerDescriptor::linear(), .. }` is the default, held in the resource `DefaultGltfImageSampler`. `GltfLoaderSettings` has:
  - `default_sampler: Option<ImageSamplerDescriptor>`: "Overrides the default sampler. Data from sampler node is added on top of that."
  - `override_sampler: bool`: "If true, the loader will ignore sampler data from gltf and use the default sampler."
  - Source: [bevy_gltf 0.20.1 lib.rs](https://docs.rs/crate/bevy_gltf/0.20.1/source/src/lib.rs); [loader/mod.rs](https://docs.rs/crate/bevy_gltf/0.20.1/source/src/loader/mod.rs)
- glTF sampler import in 0.20 (`texture_sampler()`):
  - Wrap S/T maps to `ImageAddressMode`.
  - Mag and min filters (NEAREST / LINEAR and the mipmap variants) are mapped only when `anisotropy_clamp == 1`, with the comment "Shouldn't parse filters when anisotropic filtering is on, because trilinear is then required by wgpu".
  - The mipmap filter comes from the min filter.
  - Source: [bevy_gltf 0.20.1 loader/gltf_ext/texture.rs](https://docs.rs/crate/bevy_gltf/0.20.1/source/src/loader/gltf_ext/texture.rs)
- Blockbench glTF: a Godot user noted that OBJ export from Blockbench samples linearly "while glTF exports already had their filtering set to nearest". A Defold user fixed blurry Blockbench glTF models by setting min and mag filters to Nearest in the engine. The two reports differ: whether NEAREST is written depends on the exporter or engine combination. — [Godot forum](https://forum.godotengine.org/t/importing-obj-file-causes-blurry-material/77924); [Defold forum](https://forum.defold.com/t/experience-sharing-how-to-solve-the-problem-of-blockbench-exported-gltf-models-appearing-blurry-in-defold/82454)
- In glTF, `magFilter` 9728 = NEAREST and 9729 = LINEAR (WebGL enums). — [Godot GLTFTextureSampler docs](https://docs.godotengine.org/en/4.5/classes/class_gltftexturesampler.html)
- Mip generation in 0.20:
  - `Image` construction paths use `mip_level_count: 1`.
  - `bevy_core_pipeline::mip_generation` provides `MipGenerationJobs` (`add(phase, image)`), a GPU downsampler based on AMD FidelityFX SPD, "used for generating mipmaps for textures".
  - The 0.20 `CompressedImageSaver` (feature `compressed_image_saver`, `ctt` backend, BCn/ASTC) generates mipmaps automatically during compression.
  - Sources: [bevy_image 0.20.1 image.rs](https://docs.rs/crate/bevy_image/0.20.1/source/src/image.rs); [bevy_core_pipeline 0.20.1 mip_generation/mod.rs](https://docs.rs/crate/bevy_core_pipeline/0.20.1/source/src/mip_generation/mod.rs); [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/); [migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/)
- Atlas bleeding:
  - Padding with a border or repeated edge colour is the standard fix.
  - With mipmaps, cap the max mip level so sub-images never shrink below a texel.
  - Nearest filtering is not a complete cure: a UV that lands between texels can pick a neighbouring pixel. Inset UVs by half a texel.
  - Compression can create seams inside the atlas.
  - These come from forum rules of thumb, not authoritative documentation: [Khronos forum](https://community.khronos.org/t/texture-atlas-bleeding-issue-on-3d-sprites-w-gl-nearest/105414); [three.js forum](https://discourse.threejs.org/t/texture-atlas-custom-uv-mapping-causing-artifacts-bleed-at-edges/16961); [WebGL2 fundamentals](https://webgl2fundamentals.org/webgl/lessons/webgl-qna-how-to-prevent-texture-bleeding-with-a-texture-atlas.html); [Citrus texture bleeding](https://game-forest.github.io/Citrus/articles/assets/texture_bleeding.html)
- Bevy's own `texture_atlas` example compares linear and nearest sampling with and without padding. — [Bevy texture_atlas example source](https://docs.rs/crate/bevy/latest/source/examples/2d/texture_atlas.rs)
- In bindless mode, Bevy de-duplicates textures and samplers per slab, so characters sharing one texture or atlas cost one slab resource. — [material_bind_groups.rs 0.20.1](https://docs.rs/crate/bevy_render/0.20.1/source/src/material_bind_groups.rs)

### Inferences
- **Small voxel characters seen at MMO distances**: nearest mag filter is the point of the style. Nearest min filter with no mips shimmers (aliasing) at distance. For base-colour textures:
  - Either accept that, or generate mips (via `CompressedImageSaver` or `MipGenerationJobs`) with `mipmap_filter: Nearest`/`Linear` and a padded atlas (2+ px edge-extruded gutters per island, more if many mip levels).
  - Or keep per-part UV islands on a single 64–128 px texture and limit the mip count.
- **Index and mask textures (method (b))**:
  - Must be loaded with `is_srgb: false` and an all-`Nearest` sampler, or read with `textureLoad`.
  - Must have no mips (or nearest-mip only): averaging palette indices produces wrong slots.
- **Atlas vs per-slot textures**: one texture (or atlas) shared by every character keeps bins unified and bindless-slab usage at one texture. Per-slot or per-player textures would split materials and bind groups in non-bindless mode. That favours one shared character atlas plus palette tinting over per-colour textures.

### Gaps
- No primary source confirms which glTF sampler values current Blockbench versions write. Inspect an exported `.gltf` JSON (`samplers[].magFilter`) to settle it.
- I found no Bevy-specific guidance on atlas padding sizes for 3D models; the numbers come from community rules of thumb.

## Q5. WESL / shader changes in Bevy 0.20 relevant to writing the material

### Takeaway
Bevy 0.20 dropped its custom WGSL preprocessor (naga_oil) in favour of **WESL**. Custom shaders are written as `.wesl` files:
- `import a::b::c;` statements at the top replace `#import`.
- Module paths gained a `render` segment, e.g. `bevy_pbr::render::forward_io`.
- `@if(DEF)`, `@elif` and `@else` replace `#ifdef`, `#else` and `#endif`.
- `constants::MATERIAL_BIND_GROUP` replaces `#{MATERIAL_BIND_GROUP}`.

Plain directive-free WGSL still works.

### Cited Findings
- "Bevy's shaders are now written in WESL and the old 'Custom Bevy Extended WGSL' language support has been removed." Custom shaders "need to be translated to WESL and renamed from `.wgsl` to `.wesl`". "Plain WGSL files with no preprocessor directives will keep working." Examples:
  - `#import bevy_pbr::forward_io::VertexOutput` becomes `import bevy_pbr::render::forward_io::VertexOutput;`
  - `#import "shaders/util.wgsl"::hsv_to_rgb` becomes `import super::util::hsv_to_rgb;`
  - `#ifdef VERTEX_COLORS` becomes `@if(VERTEX_COLORS)`
  - Source: [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- Migration guide:
  - The naga_oil preprocessor is removed. `import` lines are semicolon-terminated and placed at the top of the file. `bevy_pbr::mesh_view_bindings` becomes `bevy_pbr::render::mesh_view_bindings`.
  - `#ifdef` becomes `@if`/`@elif`/`@else`. `Int`/`UInt` shader defs are read as `constants::NAME`. `#define_import_path` is removed. `#{MATERIAL_BIND_GROUP}` becomes `constants::MATERIAL_BIND_GROUP`.
  - The `shader_format_wesl` feature is removed (always on). GLSL support is removed; SPIR-V passthrough is unchanged.
  - Octahedral helpers move from `bevy_pbr::utils` to `bevy_render::utils`.
  - `AsBindGroup::unprepared_bind_group` becomes `build_bind_group`, and `UnpreparedBindGroup` becomes `BindGroupBuilder`. Derive users need no changes.
  - `MaterialExtension` gained `enable_oit()`, which uses the `MATERIAL_OIT_ENABLED` shader def.
  - Source: [0.19→0.20 migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/)
- Concrete 0.20 WESL idioms from the shipped examples:
  - Imports: `import bevy_pbr::render::{forward_io::{FragmentOutput, VertexOutput}, mesh_bindings::mesh, pbr_fragment::pbr_input_from_standard_material, pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing}};` and `import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_2d};`
  - Conditional blocks and imports: `@if(BINDLESS) { ... } @else { ... }`, and `@if(BINDLESS) import ...; @else import ...;`.
  - Bindings: `@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> ...`.
  - Sources: [extended_material_bindless.wesl v0.20.0](https://github.com/bevyengine/bevy/blob/v0.20.0/assets/shaders/extended_material_bindless.wesl); [gpu_component_array_buffer.wesl v0.20.0](https://github.com/bevyengine/bevy/blob/v0.20.0/assets/shaders/gpu_component_array_buffer.wesl)
- Bevy's own 0.20 shaders are all `.wesl` (e.g. `bevy_pbr/src/render/pbr_fragment.wesl`, `mesh_functions.wesl`). They use `import package::render::...` internally and `@if(...)` on struct fields and functions. — [bevy_pbr 0.20.1 render/](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/render/)
- `MaterialExtension` hooks in 0.20: `vertex_shader`, `fragment_shader`, `prepass_*`, `deferred_*`, `alpha_mode() -> Option<AlphaMode>`, `enable_prepass`, `enable_shadows`, `enable_oit`, and `specialize`. — [bevy_pbr 0.20.1 extended_material.rs](https://docs.rs/crate/bevy_pbr/0.20.1/source/src/extended_material.rs)
- Secondary coverage of the 0.20 WESL switch: [byteiota](https://byteiota.com/bevy-0-20-solari-macos-wesl-shaders/); [gamineai upgrade notes](https://gamineai.com/blog/what-bevy-0-20-changed-before-you-upgrade-a-0-19-project-2026)

### Inferences
- Pre-0.20 tutorials for tinted or palette materials (with `#import bevy_pbr::mesh_functions`, `#ifdef BINDLESS`, `#{MATERIAL_BIND_GROUP}`) need translating to WESL. The 0.20 examples above are the safest templates.
- To read the tag in the fragment shader, import `bevy_pbr::render::mesh_bindings::mesh` and use `mesh[in.instance_index].tag`, as the 0.20 example does. Or import `bevy_pbr::render::mesh_functions::get_tag`.
- A toon character extension that is meant to be bindless-capable must write both `@if(BINDLESS)` and `@else` binding paths and use a non-zero `index_table(..., binding(B))`.

### Gaps
- The 0.20 notes do not say whether `.wgsl` files that use WESL `import` syntax are accepted, or whether the `.wesl` extension is mandatory for anything with imports. I did not test this.
