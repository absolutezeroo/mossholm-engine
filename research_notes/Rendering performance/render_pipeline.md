# Render pipeline: GPU side and per-chunk entity costs (Bevy 0.20.1)

Scope: what Bevy 0.20.1 already does for many static chunk meshes sharing one material, what breaks it, voxel-specific visibility, far-terrain LOD, overdraw and shading, and GPU measurement. No cargo command, build or run was done for this note: everything comes from reading the code and sources.

Markers:
- **[V-src]**: verified in the Bevy / wgpu sources of the local cargo registry (`~/.cargo/registry/src/index.crates.io-*/bevy_*-0.20.1`, `wgpu-hal-30.0.2`, `wgpu-types-30.0.2`), file named inline.
- **[V-web]**: verified on the cited web page or repository.
- **[U]**: unverified, an estimate or my reasoning; it needs a measurement.

## 0. Our current setup (read from the code)

- `crates/game_client/src/terrain/chunks.rs`: one entity per non-empty chunk, `(Mesh3d, Transform, MeshMaterial3d<TerrainMaterial>)`. One shared `Handle<TerrainMaterial>`. A remesh replaces the asset in place (`Assets::insert` on the same id). `RenderAssetUsages::RENDER_WORLD`.
- Vertex layout: `POSITION` f32x3 (12 B) + `NORMAL` f32x3 (12 B) + `UV_0` f32x2 (8 B) + `UV_1` f32x2 (8 B) + `COLOR` f32x4 (16 B) = **56 bytes per vertex**, `u32` indices. `mesh_naive` is a face-culling mesher (no greedy merge yet), 4 vertices + 6 indices per face, so about **248 bytes per visible face**.
- `material.rs`: `ExtendedMaterial<StandardMaterial, TerrainExtension>`, not bindless, only `fragment_shader()` overridden (Bevy's default mesh vertex shader, default prepass and shadow shaders).
- `terrain.wesl`: full `apply_pbr_lighting` + `main_pass_post_lighting_processing` (fog).
- `lib.rs`: `Camera3d::default()` (so `Msaa::Sample4`, the default in `bevy_render/src/view/mod.rs` [V-src]; perspective `far: 1000.0` in `bevy_camera/src/projection.rs` [V-src]), `DistanceFog` linear 90 to 250 blocks, one `DirectionalLight` with `shadow_maps_enabled: true` and default cascades (4 cascades, `maximum_distance: 150.0`, `first_cascade_far_bound: 10.0`, map size 2048: `bevy_light/src/cascade.rs`, `directional_light.rs` [V-src]). No `DepthPrepass`, no `OcclusionCulling`.
- Server streaming: `server.ron` sets `streaming_radius: 8`, `streaming_half_height: 4` (a cylinder of radius 256 blocks and height 9 chunks: about 1,800 chunks, 2,200 when flying), so the fog end (250) roughly matches the streamed radius.

## 1. What Bevy 0.20 already does for many static meshes with one material

### 1.1 GPU-driven rendering, batching, multi-draw indirect

- **GPU preprocessing mode** is detected per device in `bevy_render/src/batching/gpu_preprocessing.rs` (`impl FromWorld for GpuPreprocessingSupport`) [V-src]:
  - `None` on the GL backend, without compute, or on denylisted Android drivers;
  - `PreprocessingOnly` without `INDIRECT_FIRST_INSTANCE | IMMEDIATES`, or with fewer than 12 storage textures / 10 storage buffers per stage;
  - `Culling` otherwise (the default on a desktop GPU). The log line is `GPU preprocessing is fully supported on this device.` (`info_once!`).
  - The doc comment of that type still says GPU culling is not supported on DX12, but the code no longer checks the backend, and `wgpu-hal-30.0.2/src/dx12/adapter.rs` always exposes `INDIRECT_FIRST_INSTANCE` and `IMMEDIATES` [V-src]. So **DX12 should get `Culling` mode too** [V-src, confirm with the log line].
- **Bins and batch sets** (`bevy_core_pipeline/src/core_3d/mod.rs`) [V-src]: an opaque item's *batch set key* is `(pipeline, draw_function, material_bind_group_index, MeshSlabs{vertex, index, metadata}, lightmap_slab)`; its *bin key* is the mesh asset id. One batch set = **one `multi_draw_indexed_indirect(_count)` call**; each bin (each chunk mesh) is one indirect sub-draw. `bevy_pbr/src/material.rs::queue_material_meshes` fills `material_bind_group_index` with `material.binding.group` [V-src], so with our single material instance every opaque chunk shares one batch set per slab.
- **Multi-draw-indirect-count** is disabled on DX12 on purpose (`render_phase/mod.rs`, `!matches!(backend, Dx12)`, wgpu issue 7974) [V-src]: DX12 falls back to `multi_draw_indexed_indirect` with a CPU-known count, still one call per batch set. Vulkan uses the count variant.
- The Bevy 0.16 release notes say custom WGSL materials "continue to use CPU-driven rendering by default" unless `#[bindless]` ([bevy.org/news/bevy-0-16](https://bevy.org/news/bevy-0-16/)) [V-web]. In 0.20 the binning code above shows that the constraint is really "one bind group per batch set": a non-bindless material with **one shared instance** batches exactly like a bindless one [V-src]. Our "not bindless" choice in `material.rs` is therefore fine as long as there is one terrain material instance per render bucket (ADR 0022). Adding a second instance (for example a per-biome or per-season material) would split the batch set; use uniforms/globals instead.
- Bevy 0.19 "Render Big Scenes Faster" moved bin unpacking, light clustering and visibility ranges to the GPU and batched depth-only prepasses; `many_cubes` went from 49.47 ms to 18.77 ms, `bevy_city` (about 55,000 rendered entities) from 19.3 ms to 11.8 ms static ([bevy.org/news/bevy-0-19](https://bevy.org/news/bevy-0-19/)) [V-web]. Bevy 0.20 adds per-column change ticks, with a reported 132x speedup of GPU mesh extraction ([bevy.org/news/bevy-0-20](https://bevy.org/news/bevy-0-20/)) [V-web]. With 300 to a few thousand chunk entities we are far below the entity counts these benchmarks handle.

### 1.2 The mesh allocator (slabs)

- `bevy_render/src/mesh/allocator.rs` + `slab_allocator.rs` [V-src]: vertex and index data of many meshes are packed into shared GPU buffers ("slabs"). Defaults: `min_slab_size` 1 MiB, `max_slab_size` 512 MiB, `large_threshold` 256 MiB, `growth_factor` 1.5 (`SlabAllocatorSettings::default`). A slab only holds elements of the same layout (vertex stride/attributes, index format), and a slab id is part of the batch set key, so:
  - all our chunk meshes share one vertex layout, so they share slabs and multi-draw together;
  - mixing `u16` and `u32` indices (for example by calling `Mesh::compress_indices` only on small meshes) would create two index slab families, hence two batch sets [U: inferred from `ElementLayout` carrying the element size];
  - growing a slab costs a GPU buffer copy (the growth factor exists to amortize it); a frame where many chunks upload can trigger one.
- `MeshAllocatorDiagnosticPlugin` exposes `mesh_allocator_slabs`, `mesh_allocator_slabs_size` (bytes) and `mesh_allocator_allocations` (meshes) as diagnostics (`bevy_render/src/diagnostic/mesh_allocator_diagnostic_plugin.rs`) [V-src]. This is the cheapest way to measure our real vertex memory.

### 1.3 Frustum culling: CPU, GPU, `NoFrustumCulling`, `NoCpuCulling`

- CPU frustum culling: `check_visibility_cpu_culling` in `bevy_camera/src/visibility/mod.rs` [V-src] runs every frame over **every** entity with a visibility class, per view (`par_iter_mut`), sphere test then OBB test against the `Aabb`. Directional-light cascades have their own CPU visibility in `bevy_light/src/lib.rs` [V-src].
- GPU frustum culling: `bevy_pbr/src/render/mesh_preprocess.wesl` does an OBB test per instance in the preprocessing compute shader when the mode is `Culling` [V-src]. With CPU culling still on, it re-tests what the CPU already accepted.
- `NoFrustumCulling` (entity): skips the frustum test, but the entity still goes through the CPU loop; it also stops `calculate_bounds` from inserting an `Aabb` [V-src]. Not useful for us.
- `NoCpuCulling` (new in 0.19, `bevy_camera/src/visibility/mod.rs`) [V-src]: on an **entity**, the CPU visibility systems (camera and lights) ignore it entirely; its `ViewVisibility` simply mirrors `InheritedVisibility` and is only re-evaluated when that changes (`check_visibility_gpu_culling`); the render world keeps it in `RenderGpuCulledEntities` and the GPU does all frustum culling (`bevy_pbr/src/render/mesh.rs`) [V-src]. On a **camera**, it disables CPU frustum tests for that view only. The 0.19 notes: "Meshes with `NoCpuCulling` are now ignored by the CPU visibility systems entirely" [V-web].
  - Why it matters for chunks: with CPU culling, turning the camera flips `ViewVisibility` of many chunks, and `Changed<ViewVisibility>` is one of the triggers of `extract_meshes_for_gpu_building` (`bevy_pbr/src/render/mesh.rs`) [V-src], so rotating re-extracts every chunk that enters or leaves the frustum. With `NoCpuCulling` on chunk entities, a chunk is extracted once (spawn, remesh) and then left alone.
  - Caveat: only worth it when the mode is `Culling`; on `PreprocessingOnly`/`None` nothing culls those entities. Gate it on `GpuPreprocessingSupport::is_culling_supported()` [V-src: method exists].
- `Aabb` with `RenderAssetUsages::RENDER_WORLD`: `Mesh::take_gpu_data` stores `final_aabb` before the CPU copy goes to the render world (`bevy_mesh/src/mesh.rs`, "store the aabb extents as they cannot be computed after extraction") [V-src], and `calculate_bounds` runs in `PostUpdate` before extraction. So freeing CPU copies does not break culling. If we ever drop `ATTRIBUTE_POSITION` (packed custom vertex, section 4.4), `calculate_bounds` can no longer compute an `Aabb` (it reads positions only): we must then insert the chunk `Aabb` ourselves (it is known: the chunk cube) plus `NoAutoAabb` [V-src].

### 1.4 Occlusion culling (two-phase HZB)

- `bevy_render/src/occlusion_culling/mod.rs` [V-src]: add `OcclusionCulling` to the camera; it **requires `DepthPrepass`** (ignored otherwise), is incompatible with `DeferredPrepass`, and needs the `Culling` GPU preprocessing mode. It splits the prepass into an early pass (meshes visible last frame), builds a depth pyramid, tests every mesh AABB against it, then a late pass draws the newly visible ones. "Disabled by default. Only enable it if you measure it to be a speedup."
- Directional light shadows can use it too: `DirectionalLight { occlusion_culling: true, .. }` makes Bevy add `OcclusionCulling` + `OcclusionCullingSubview` on each cascade view (`bevy_pbr/src/render/light.rs`) [V-src].
- 0.16 release notes: experimental, "known precision issues that can mark meshes as occluded even when they're not", and "won't be faster on all scenes", especially small scenes or simple non-PBR shading [V-web]. The 0.20 source still documents it as opt-in.
- Fit for voxels [U]: the test unit is a whole chunk AABB (32³ blocks). Underground chunks below a continuous surface are the clear win (caves under the player's feet when walking on the surface). Surface chunks at the horizon are rarely fully occluded by a 32-block box. It is complementary to the voxel portal culling of section 2 (which works on connectivity, not depth). Its main cost is the depth prepass, which a toon outline post-process needs anyway (section 4.2).

### 1.5 Retained render world: per-entity costs

- Extraction is change-driven: `extract_meshes_for_gpu_building` only visits entities with a changed `ViewVisibility`, `GlobalTransform`, `Aabb`, `Mesh3d`, `MeshTag`, `NoCpuCulling`, ... plus removals (`bevy_pbr/src/render/mesh.rs`) [V-src]. A static chunk costs nothing per frame in extraction once it stays visible.
- Specialization and binning are retained: `specialize_material_meshes` keeps a per-view pipeline cache and `BinnedRenderPhase` keeps `cached_entity_bin_keys`, with `add_retained` / `iter_to_dequeue` (`bevy_pbr/src/material.rs`, `bevy_render/src/render_phase/mod.rs`) [V-src]. A static chunk is not re-queued every frame.
- What remains per frame and per view: the CPU visibility loop (unless `NoCpuCulling`), the GPU preprocess of each instance (one `MeshInputUniform` → `MeshUniform` + cull), and one indirect sub-draw per visible chunk. Views = main camera + its prepass + one per shadow cascade (4 by default), so each chunk can be processed up to 6 times per frame [V-src for the views, U for the cost].
- Main-world components per chunk: `Mesh3d`, `MeshMaterial3d`, `Transform` and its required `GlobalTransform`, `Visibility` / `InheritedVisibility` / `ViewVisibility`, `VisibilityClass`, `Aabb`, and the render-world sync marker. A few hundred bytes per chunk [U]. At our scale (hundreds to low thousands) the entity count is not the bottleneck; vertex count and shading are.
- Remesh in place: `Assets<Mesh>::insert` on the same id marks the asset modified, so the render world re-uploads the whole mesh into the slab (free + allocate) and `calculate_bounds` updates the `Aabb` through `AssetChanged<Mesh3d>` [V-src]. Fine for edits; with `UPLOAD_BUDGET = 8` per frame, upload bandwidth is bounded.

### 1.6 What does and does not break batching for our `ExtendedMaterial` with a custom layout

Keeps batching [V-src unless noted]:
- custom vertex attributes and a custom fragment (or vertex) shader, as long as **every chunk mesh has the same layout** (the layout is part of the pipeline key and of the slab layout);
- one material instance per bucket (opaque, cutout, translucent: three batch sets, as ADR 0022 planned);
- `RENDER_WORLD`-only meshes; `NoCpuCulling`; `VisibilityRange` (checked on the GPU since 0.19 [V-web]).

Breaks or degrades:
- a second instance of `TerrainMaterial` (another bind group, so another batch set and another multi-draw); per-chunk material = one draw per chunk;
- meshes with different layouts (for example only some chunks compressed with `Mesh::compress_mesh`, or some with an extra attribute): different pipelines and slabs [V-src: compression flags are in the pipeline key, `bevy_pbr/src/render/mesh.rs` around line 3407];
- `NoAutomaticBatching` on the entities, `NoIndirectDrawing` on the camera ("generally reduces rendering performance", `bevy_render/src/view/mod.rs`) [V-src];
- the transparent phase: `Transparent3d` is a sorted phase (distance of the mesh centre), so each translucent chunk is its own draw, and faces inside a chunk mesh are not sorted [V-src: `core_3d/mod.rs` `sort_key`];
- morph targets (not used).

## 2. Voxel-specific visibility

### 2.1 Advanced cave culling (Tommaso Checchi, Minecraft PE 0.9 then PC)

- Source: [tomcc.github.io/2014/08/31/visibility-1.html](https://tomcc.github.io/2014/08/31/visibility-1.html) and [visibility-2.html](https://tomcc.github.io/2014/08/31/visibility-2.html) [V-web].
- Per chunk, 15 bits: one per pair of the 6 faces. Built by flood fill over non-opaque cells: each fill collects the set of chunk faces it touches, then every pair in that set is connected. Rebuilt when an opaque block changes; 0.1 to 0.2 ms per 16³ chunk on the tested devices, done off the main thread.
- Per frame: BFS over chunks starting at the camera chunk; each queue entry remembers the face it entered through. A neighbour is accepted only if (a) the step goes away from the camera (face normal · view vector < 0), (b) the current chunk's graph connects the entry face to the exit face, (c) optional heuristics (step budget below sea level, dark chunks), and (d) the frustum test last.
- Reported effect: 50% to 99% of geometry culled depending on the scene; worst case ravines (the walk can go far and down) [V-web].

### 2.2 Sodium's section occlusion graph and region draws

- Source: [CaffeineMC/sodium `render/chunk/occlusion/`](https://github.com/CaffeineMC/sodium/tree/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/occlusion) [V-web, read `OcclusionCuller.java`, `DirectionalVisGraph.java`, `RayOcclusionSectionTree.java`]. Same face-to-face graph idea, refined:
  - "outward directions" only (never walks back towards the camera's section), with angle masks that drop up/down, north/south, east/west traversal when the section is far off that axis;
  - a newer `DirectionalVisGraph` computes visibility for a few base view directions, so a section can be transparent from one side and opaque from another;
  - `RayOcclusionSectionTree`: an extra test that steps a ray from the section centre to the camera (at most 12 steps) through a tree of already-traversed sections; if the ray leaves traversed space, the section is considered hidden;
  - recent versions run the culler asynchronously (release notes of 0.9.x, [newreleases.io](https://newreleases.io/project/github/CaffeineMC/sodium/release/mc26.1.2-0.9.1-beta.4)) [V-web].
- Region draws: `RenderRegion` groups 8×4×8 sections into one buffer and issues multi-draws per region (`REGION_WIDTH = 8`, `REGION_HEIGHT = 4`, `REGION_LENGTH = 8`) [V-web]. `DefaultChunkRenderer` also splits each section's geometry by face direction (`ModelQuadFacing`) and skips the directions that face away from the camera (`useBlockFaceCulling`, `getVisibleFaces`) [V-web]. Sodium's compact vertex is 20 bytes (`CompactChunkVertex.STRIDE = 20`) [V-web].

### 2.3 Feasibility on top of Bevy [U, design reasoning]

- Region draws: **already provided** by the mesh allocator + multi-draw (one call per slab for all chunks). No need to merge chunk meshes into region meshes (which would make edits re-upload a whole region).
- Cave culling: feasible without touching the renderer:
  1. compute the 15-bit (or Sodium's directional) connectivity in the mesh task (`AsyncComputeTaskPool`, our 32³ chunk = 32,768 cells, one flood fill; it already has the padded chunk) and keep it next to the mesh in `ChunkEntities`;
  2. a `PostUpdate` system, before `VisibilitySystems`, runs the BFS when the camera changes chunk or rotates past a threshold, and sets `Visibility::Hidden` / `Inherited` on chunk entities;
  3. combine with `NoCpuCulling`: hidden chunks never reach the GPU, the GPU frustum-culls the rest; only chunks whose visibility flips are re-extracted.
  - Unloaded neighbours (the server's streaming edge, chunks not yet received) count as open: never cull on missing data.
  - Empty chunks (no entity) still need a graph node (all faces connected) for the BFS; air-only chunks are the common case above ground.
- Per-direction face culling (Sodium style) in Bevy would need one entity (mesh) per face direction per chunk, six times the entities and draws, plus visibility toggles; the GPU rasterizer already rejects back faces after the vertex stage, so the gain is vertex work only. Low priority; measure vertex cost first [U].
- Server side (INV-18): the same connectivity data could later let the server deprioritize sending sealed cave chunks, but that is a streaming design change, not a render one, and it does not hide anything from a cheater who reads the stream (anti-xray stays the rule from ADR 0022).

## 3. Level of detail for far terrain

### 3.1 How others do it

- **Distant Horizons** (Minecraft): LOD data is a quadtree of sections of 64×64 *columns* at each detail level; each column is a list of vertical runs ("data points", packed `long`s: block/biome id, height, depth, light) sorted top to bottom; parents are built by downsampling children (`applyToParent`), stored in SQLite (`FullDataSourceV2.java`, [gitlab distant-horizons-core](https://gitlab.com/distant-horizons-team/distant-horizons-core)) [V-web]. Since 2.3 a DH-enabled server generates LODs and sends them to clients that have the mod ([CurseForge page](https://www.curseforge.com/minecraft/mc-mods/distant-horizons), [2.3 changelog](https://www.curseforge.com/minecraft/mc-mods/distant-horizons/files/6251729)) [V-web].
- **Voxy** (Minecraft): five LOD levels with GPU traversal, HiZ occlusion and indirect draws, OpenGL 4.6 ([modrinth.com/mod/voxy](https://modrinth.com/mod/voxy), [github MCRcortex/voxy](https://github.com/MCRcortex/voxy)); details only from a generated wiki, so [U].
- **Aokana** (arXiv 2505.02017, [html](https://arxiv.org/html/2505.02017v1)) [V-web]: SVDAG ray-marched voxels, 256³ chunks, an LOD level merges 8 chunks into one of the same resolution, streaming by an implicit CPU octree, HiZ per 8×8 tile; about 5% of the scene in VRAM; but no transparent voxels and no runtime editing. It criticizes DH-style meshes for their vertex/index/UV storage. Not a fit for an editable MMO now, but a reference if far terrain ever becomes the bottleneck.
- **Veloren**: the client receives low-resolution world layers at connection (`WorldData` with `lod_base` colours, `lod_alt` altitudes, `lod_horizon`), used for the far landscape and the map ([docs.veloren.net WorldData](https://docs.veloren.net/veloren_client/struct.WorldData.html)) [V-web for the fields, U for how voxygen meshes them].
- Clipmaps: `bevy-clipmap` exists but targets Bevy 0.18 (`bevy = "^0.18.0"`, crates.io, last update 2026-01) [V-web]: not usable on 0.20 (AGENTS.md forbids crates targeting another Bevy version); the technique (nested rings of a heightfield grid recentred on the camera) is easy to write ourselves.
- Impostors (billboards or a horizon panorama) are the cheapest far representation, but a cartoon MMO with towns and landmarks would want real silhouettes [U].

### 3.2 What our server/streaming side needs (INV-18, INV-21, ADR 0016)

- The client never names a chunk and never sees the seed or the global map (INV-18, INV-21). Any LOD must therefore be **pushed** by the server, chosen from the player's validated position, like chunks: a second ring outside the full-chunk cylinder.
- ADR 0016 already plans "far view, step L1: low-resolution tiles derived from the global map, sent through a separate ADR with `PROTOCOL_VERSION` + 1". The global map is 1 node per 64 blocks: enough for a horizon silhouette and colour, too coarse for the ring right after the streamed radius (256 blocks) [U].
- Options, cheapest first [U]:
  1. **Heightfield tiles** (Veloren / DH-like columns reduced to the top run): per tile, height + top block id (or map colour) per column at 1/2, 1/4, 1/8 ... resolution. Server-side they can be computed from already generated chunks (exact) or from the worldgen surface function evaluated at stride (cheap, but misses caves, structures and edits). Client: one mesh per tile with skirts to hide cracks, a cheap toon material, `NotShadowCaster`, its own batch set. Edits must dirty the covering tiles (server side).
  2. **Downsampled voxel chunks** (octree LOD, 2× per level, each level a 32³ grid covering 64, 128, ... blocks): closer to DH quality, works with caves and overhangs, but needs a server cache of downsampled levels kept in sync with edits and more bandwidth.
  3. Client-side simplification of chunks it already has (greedy meshing, decimated far chunks inside radius 8): reduces triangles but **does not extend view distance**, since the server sends nothing beyond the cylinder.
- Protocol side: a new message and probably a new channel, so an ADR, `PROTOCOL_VERSION` + 1, changelog, golden test (INV-06), bounded decoding (INV-19), and a byte budget shared with the chunk window.
- Rendering side: `VisibilityRange` (crossfade between ranges, GPU-checked since 0.19 [V-web]) can blend a near chunk and its far tile while the chunk streams in.

## 4. Overdraw and shading cost

### 4.1 Opaque order and overdraw

- `Opaque3d` is a **binned** phase: items are grouped by batch set and mesh id, not sorted by distance ("the ordering is less critical: for example, `Opaque3d`", `bevy_render/src/render_phase/mod.rs`) [V-src]. There is no front-to-back ordering of chunks, so early-Z rejection depends on the slab/asset order.
- Remedy: `DepthPrepass` on the camera. The main pass then runs with `depth_compare: GreaterEqual` against a complete depth buffer and `DEPTH_PREPASS` defined (`bevy_pbr/src/render/mesh.rs`) [V-src]: every hidden fragment is rejected before shading. Cost: a second vertex pass (depth-only prepasses are batched since 0.19 [V-web]). Worth it when the fragment shader is expensive and overdraw is high (caves, mountains, forests) [U: measure with fragment_shader_invocations, section 5].
- MSAA 4x is on by default: with nearest-filtered textures it only smooths geometry edges, and it multiplies depth/colour bandwidth and the prepass cost. A toon look with outlines often uses FXAA/SMAA or MSAA 2x instead [U: visual call].

### 4.2 StandardMaterial PBR vs a toon material

- Today `terrain.wesl` runs the full `apply_pbr_lighting`: clustered light loop, GGX specular, ambient/environment, 4-cascade shadow sampling, then fog. For a cartoon look most of that is wasted [U: no GPU measurement yet].
- A toon fragment keeps: one `N·L` quantized into bands, the directional shadow lookup (the `bevy_pbr::shadows` functions, called directly), ambient, AO from `COLOR.a`, tint, fog. Without specular/IBL/clustered loop it should be markedly cheaper per fragment [U]. The `toon-rendering` skill already plans an `ExtendedMaterial` toon pass; keep one instance per bucket.
- Outlines in post-process (planned) need `DepthPrepass` + `NormalPrepass`: once paid for outlines, the prepass also gives zero-overdraw shading and makes `OcclusionCulling` almost free to try [U].
- An option that fits the voxel cartoon style: Minecraft-style baked light (sky light / block light per vertex) instead of shadow maps for terrain; keep the shadow map only for characters and near terrain. A later design decision, noted here because shadows are the biggest render cost lever after vertex count [U].

### 4.3 Shadows of thousands of chunk meshes

- Defaults: 4 cascades up to 150 blocks, 2048² maps [V-src]. Each cascade is a view with its own (CPU or GPU) culling and a batched prepass-pipeline draw of every caster it contains, so terrain near the player is drawn up to 1 (main) + 1 (prepass if enabled) + 4 (cascades) times [V-src for the views, U for the actual overlap].
- Levers, cheapest first [U]: fewer cascades (2 or 3) and a `maximum_distance` tuned to the fog; greedy meshing (fewer vertices in every pass); `NotShadowCaster` on far chunks or LOD tiles; `DirectionalLight::occlusion_culling` (experimental, HZB per cascade) [V-src for the field].
- Translucent water: `AlphaMode::Blend` is excluded from the depth prepass but **still casts shadows** (shadow queue adds `MAY_DISCARD` for Blend; `bevy_pbr/src/render/light.rs`, `prepass/mod.rs`) [V-src]. Put `NotShadowCaster` on the translucent bucket entity unless water shadows are wanted.

### 4.4 Cutout and translucent buckets (ADR 0022 stage D) and vertex size

- Cutout (leaves, grass): the default prepass/shadow fragment (`pbr_prepass_functions.wesl::prepass_sample_color_and_alpha_discard`) only reads `StandardMaterial` `base_color` / `base_color_texture` [V-src]. Our alpha lives in the texture array, so **the cutout bucket needs its own `prepass_fragment_shader()`** (the `MaterialExtension` hook exists, `bevy_pbr/src/extended_material.rs`) [V-src], otherwise leaves cast solid square shadows and write solid depth. `AlphaMode::AlphaToCoverage` (opaque phase, works with MSAA) is an alternative to `Mask` for softer foliage edges [V-src: it is routed to the opaque phase in `queue_material_meshes`].
- Translucent: sorted per chunk entity by centre distance; faces inside a chunk unsorted (fine for a flat water surface, ADR 0022 already says so). Bevy also ships `OrderIndependentTransparencySettings` (`bevy_core_pipeline/src/oit/mod.rs`) [V-src] as a measured option.
- Vertex size, the other big lever (memory, upload, vertex fetch in every pass):
  - Bevy built-in compression (`Mesh::compress_mesh` with `MeshCompressionArgs`) [V-src]: position Snorm16x4 relative to the mesh AABB (8 B), normal octahedral Snorm16x2 (4 B), UV0/UV1 Unorm16x2 remapped to their min/max (4 B each), `COLOR` quantized to Unorm8x4 (4 B): **24 B instead of 56 B**, plus `u16` indices when a mesh has at most 65,535 vertices. Bevy's default mesh vertex shader decompresses (`decompress_vertex` in `mesh.wesl`), so our fragment shader is unchanged. Risks: positions quantized against each chunk's own AABB may not land on exactly the same value on both sides of a chunk border (the "cracks" ADR 0022 asked to measure) [U]; a linear tint in Unorm8 bands in dark colours (store sRGB tint and convert in the shader) [U]; every chunk must use the same flags or the batch splits.
  - A custom packed vertex (Sodium uses 20 B; 8 to 12 B is achievable for axis-aligned voxel quads: 6-bit local position per axis, face direction, texture layer, flags, AO, greedy UV extents, tint index) [U] needs custom `vertex_shader()` **and** `prepass_vertex_shader()` (shadows and prepass), our own `Aabb` + `NoAutoAabb`, and box models (stage F) need finer positions. Integer positions cannot crack.

## 5. GPU-side measurement in Bevy 0.20

- `RenderDiagnosticsPlugin` (`bevy_render/src/diagnostic/mod.rs`, `internal.rs`) [V-src]: per render pass `render/<pass>/elapsed_cpu` and `render/<pass>/elapsed_gpu` (timestamp queries), and, where pipeline statistics exist, `vertex_shader_invocations`, `clipper_invocations`, `clipper_primitives_out`, `fragment_shader_invocations`. Pass names in 0.20 include `main_opaque_pass_3d`, `main_transparent_pass_3d`, `opaque_prepass`, `per_view_shadow_pass`, `early_mesh_preprocessing`, `late_mesh_preprocessing`, `bin_unpacking`, `tonemapping` [V-src, grep of `pass_span` / `time_span`]. Requirements:
  - Bevy requests all adapter features by default (`WgpuSettingsPriority::Functionality`, `bevy_render/src/settings.rs`, `renderer/mod.rs`) [V-src], so no setting is needed;
  - timestamps: Vulkan and DX12 (`TIMESTAMP_QUERY*` in both wgpu-hal backends) [V-src];
  - pipeline statistics: **Vulkan only** in wgpu 30: the DX12 adapter has `PIPELINE_STATISTICS_QUERY` commented out (`wgpu-hal-30.0.2/src/dx12/adapter.rs`) [V-src], although Bevy's doc says "Vulkan and DX12". Force Vulkan with `WGPU_BACKEND=vulkan` (read by `wgpu-types-30.0.2/src/backend.rs`) [V-src]; the chosen adapter and backend are logged at `info` (`bevy_render/src/renderer/mod.rs`, `info!("{:?}", adapter_info)`) [V-src].
  - `fragment_shader_invocations / (width × height × MSAA samples)` of `main_opaque_pass_3d` is a direct overdraw ratio; `clipper_primitives_out` is the triangle count that survived clipping [U: interpretation].
- `MeshAllocatorDiagnosticPlugin` (slab bytes, mesh count) and `RenderAssetDiagnosticPlugin::<RenderMesh>` (`render_asset/<type>`) [V-src]; `bevy_dev_tools` 0.20 has a `DiagnosticsOverlay::mesh_and_standard_material()` preset [V-src].
- No draw-call counter exists in Bevy or wgpu: wgpu's `Device::get_internal_counters` only counts resources and memory (buffers, bind groups, pipelines, ...; `wgpu-types-30.0.2/src/counters.rs`) [V-src]. With multi-draw, draw calls are roughly the number of batch sets; the meaningful numbers are visible chunks and submitted triangles, which we can compute ourselves.
- Tracy GPU zones: `bevy/trace_tracy` creates a `RenderQueue` GPU context on Vulkan/DX12/GL (`bevy_render/src/diagnostic/tracy_gpu.rs`) [V-src]; Bevy's [profiling.md](https://github.com/bevyengine/bevy/blob/release-0.20.1/docs/profiling.md) warns that GPU clocks vary, so read medians [V-web]. INV-20 / `reports/Debug tooling.md`: Tracy only with `only-localhost`.
- Graphics tools on Windows: RenderDoc captures Vulkan and D3D, PIX captures D3D12 ([wgpu wiki "Debugging wgpu Applications"](https://github.com/gfx-rs/wgpu/wiki/Debugging-wgpu-Applications)) [V-web]; Bevy's profiling doc points to Nsight Graphics (NVIDIA), Radeon GPU Profiler (AMD), Intel GPA for profiling and says RenderDoc "is *not* a profiler" [V-web]. Debug label names come from Bevy's pass labels [U].

What to add to our telemetry (`client/...` diagnostics, `game/telemetry` JSONL, F3+4 graph) [U, proposals]:
1. `RenderDiagnosticsPlugin` + `MeshAllocatorDiagnosticPlugin` behind the dev/`debug_remote` feature: GPU ms of opaque, shadow, prepass, preprocessing; slab bytes.
2. Our own gauges: `client/render/chunks_visible` (chunk entities with a visible `ViewVisibility`, or the BFS result later), `client/render/triangles_visible` (sum of stored index counts / 3), `client/render/vertex_bytes` (from the meshes we upload).
3. Startup log/status line: backend, adapter, `GpuPreprocessingSupport` mode (so a report says whether multi-draw + GPU culling were active).
4. A fixed benchmark path (the existing "fly north with Shift for a minute" recipe) captured before/after each change below.

## 6. Prioritized recommendation for our code

Measure first, then change one thing at a time (each with a before/after telemetry capture and screenshots).

1. **Instrument** (small, dev-only): item 5 list above (render diagnostics, allocator bytes, visible chunks/triangles, backend + preprocessing mode). Run once on DX12 and once with `WGPU_BACKEND=vulkan` to get pipeline statistics (overdraw ratio). Without this every later step is a guess.
2. **Cheap configuration wins** (client settings, C5): shadow cascades and `maximum_distance` matched to the fog; MSAA level as a setting. Confirm the `GpuPreprocessingSupport` mode is `Culling`.
3. **Vertex size and count**: ADR 0022 stage E (greedy meshing) and Bevy's `compress_mesh` (56 → 24 B/vertex, `u16` indices) on every chunk uniformly; test the chunk-border crack risk with a screenshot pass. This lowers memory, uploads and the cost of every pass, including shadows.
4. **`NoCpuCulling` on chunk entities** when GPU culling is supported, so camera rotation stops re-extracting chunks and lights stop CPU-culling them; keep Bevy's GPU frustum culling.
5. **Toon material + `DepthPrepass` (+ `NormalPrepass` for outlines)**: drop the PBR path in `terrain.wesl`; the prepass removes shading overdraw. Then try `OcclusionCulling` (camera, and `occlusion_culling` on the sun) and keep it only if the GPU timings improve.
6. **Stage D buckets done right**: cutout bucket with its own `prepass_fragment_shader` (texture-array alpha), translucent bucket with `NotShadowCaster`, one material instance per bucket.
7. **Cave culling** (Checchi / Sodium graph computed in the mesh task, BFS driving `Visibility`) once underground play or caves make overdraw or vertex counts measurable.
8. **Far terrain**: an ADR for server-pushed heightfield LOD tiles (ADR 0016 step L1, INV-18), rendered with a separate cheap material and `VisibilityRange` crossfade. Only if the view distance (256 blocks today) becomes a design goal.
9. Last resort, only with numbers that justify it: a custom phase item / render node with our own vertex pulling and culling compute (Bevy's `custom_phase_item` and `specialized_mesh_pipeline` examples), bypassing `Mesh3d`.

## Sources

- Bevy 0.20.1 sources (local registry): `bevy_render` (`batching/gpu_preprocessing.rs`, `render_phase/mod.rs`, `mesh/allocator.rs`, `slab_allocator.rs`, `occlusion_culling/mod.rs`, `diagnostic/*`, `view/mod.rs`, `settings.rs`, `renderer/mod.rs`), `bevy_pbr` (`render/mesh.rs`, `material.rs`, `extended_material.rs`, `render/light.rs`, `prepass/mod.rs`, `render/pbr_prepass*.wesl`, `render/mesh_preprocess.wesl`), `bevy_camera` (`visibility/mod.rs`, `projection.rs`), `bevy_core_pipeline` (`core_3d/mod.rs`, `oit/mod.rs`, `prepass/mod.rs`), `bevy_mesh/src/mesh.rs`, `bevy_light` (`cascade.rs`, `directional_light.rs`, `lib.rs`), `bevy_dev_tools/src/diagnostics_overlay.rs`; `wgpu-hal-30.0.2` (`dx12/adapter.rs`, `vulkan/adapter.rs`), `wgpu-types-30.0.2` (`counters.rs`, `backend.rs`).
- Bevy release notes: [0.16](https://bevy.org/news/bevy-0-16/), [0.19](https://bevy.org/news/bevy-0-19/), [0.20](https://bevy.org/news/bevy-0-20/); [profiling.md at 0.20.1](https://github.com/bevyengine/bevy/blob/release-0.20.1/docs/profiling.md); [migration guide 0.19 → 0.20](https://bevy.org/learn/migration-guides/0-19-to-0-20/) (breaking-changes section still "TODO" when checked).
- Two-phase occlusion culling reference cited by Bevy: [medium.com/@mil_kru/two-pass-occlusion-culling](https://medium.com/@mil_kru/two-pass-occlusion-culling-4100edcad501).
- T. Checchi, Advanced Cave Culling: [part 1](https://tomcc.github.io/2014/08/31/visibility-1.html), [part 2](https://tomcc.github.io/2014/08/31/visibility-2.html).
- Sodium sources: [occlusion package](https://github.com/CaffeineMC/sodium/tree/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/occlusion), `region/RenderRegion.java`, `DefaultChunkRenderer.java`, `vertex/format/impl/CompactChunkVertex.java` (branch `dev`).
- Distant Horizons core: [gitlab](https://gitlab.com/distant-horizons-team/distant-horizons-core) `FullDataSourceV2.java`; [CurseForge](https://www.curseforge.com/minecraft/mc-mods/distant-horizons).
- Aokana: [arXiv 2505.02017](https://arxiv.org/html/2505.02017v1). Voxy: [modrinth](https://modrinth.com/mod/voxy). Veloren: [WorldData docs](https://docs.veloren.net/veloren_client/struct.WorldData.html). bevy-clipmap: crates.io (Bevy 0.18 only).
- Greedy meshing: M. Lysenko, [Meshing in a Minecraft Game](https://0fps.net/2012/06/30/meshing-in-a-minecraft-game/).
- wgpu: [Debugging wgpu Applications](https://github.com/gfx-rs/wgpu/wiki/Debugging-wgpu-Applications).
