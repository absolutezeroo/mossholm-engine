# Crowd rendering and LOD for hundreds of animated, customised low-poly voxel characters (Bevy 0.20)

Context assumed: ~1000-triangle voxel characters, rigid-bone animation, per-player colours, swappable hair/clothes, hundreds visible at once. docs.rs "latest" for `bevy` resolved to **0.20.1** at research time (2026-12-07).

## 1. Character LOD (lower-res voxel meshes, merged meshes, impostors) and Bevy's built-in LOD support

### Takeaway
Bevy has built-in distance-based LOD switching via the `VisibilityRange` component (HLOD, since 0.14), with dithered crossfades, and since 0.19 the range test runs on the GPU. It switches between *separate entities* you author yourself (Bevy does not generate LOD meshes); for voxel characters the natural LODs are a merged single-mesh version, a downsampled voxel version, and possibly an impostor at the far end.

### Cited Findings
- `VisibilityRange` "specifies the range of distances that this entity must be from the camera in order to be rendered", also known as hierarchical level of detail (HLOD). Path in 0.20.1: `bevy::camera::visibility::VisibilityRange` — [docs.rs bevy 0.20.1 VisibilityRange](https://docs.rs/bevy/latest/bevy/camera/visibility/struct.VisibilityRange.html)
- Fields (0.20.1): `start_margin: Range<f32>` (distance band where the entity fades in), `end_margin: Range<f32>` (band where it fades out), `use_aabb: bool` (use AABB centre instead of mesh origin as position). Empty range = abrupt switch, "no crossfading". The `end_margin` of a higher LOD should be identical to the `start_margin` of the next lower LOD. Transition uses "a dithering effect". Helpers: `VisibilityRange::abrupt(start, end)`, `is_abrupt()`, `is_visible_at_all(d)`, `is_culled(d)` — [docs.rs bevy 0.20.1](https://docs.rs/bevy/latest/bevy/camera/visibility/struct.VisibilityRange.html)
- Important caveats (0.20.1 docs): the component must be placed on **each** entity of the LOD group; it "isn't automatically propagated down to children"; smooth crossfades require all LODs to be at *precisely* the same position, so keep `use_aabb: false` for crossfading — [docs.rs bevy 0.20.1](https://docs.rs/bevy/latest/bevy/camera/visibility/struct.VisibilityRange.html)
- `use_aabb` did not exist in 0.14 (0.14.2 example only has `start_margin`/`end_margin`); it was added later and the type moved to the `bevy_camera` crate (0.17/0.18) — [docs.rs bevy 0.14.2 example](https://docs.rs/crate/bevy/0.14.2/source/examples/3d/visibility_range.rs), [bevy_camera 0.18.1 source](https://docs.rs/crate/bevy_camera/0.18.1/source/src/visibility/range.rs)
- Official example (`examples/3d/visibility_range.rs`, current): high-poly `start_margin: 0.0..0.0, end_margin: 3.0..4.0`; low-poly `start_margin: 3.0..4.0, end_margin: 8.0..9.0`; "invisible" `0.0..0.0 / 0.0..0.0`. glTF can't carry visibility ranges, so a system inserts them on each newly spawned mesh by walking up to the model root. The example can also add `NoCpuCulling` — [Bevy example: Visibility range](https://bevy.org/examples/3d-rendering/visibility-range/)
- Bevy 0.19: "Visibility ranges (LOD-style distance checks) are now evaluated on the GPU"; meshes with `NoCpuCulling` are skipped entirely by CPU visibility systems — [Bevy 0.19 release notes, "Render Big Scenes Faster!"](https://bevy.org/news/bevy-0-19/)
- Godot has an equivalent feature also named "Visibility ranges (HLOD)" — [Godot 4.4 docs](https://docs.godotengine.org/en/4.4/tutorials/3d/visibility_ranges.html)
- Impostors: a 2025 perceptual study of crowd LOD compares geometric meshes, image-based impostors and neural representations across distance bands, with geometry replaced by impostors beyond a distance and restored when the camera approaches; it notes impostors have a large memory footprint/bandwidth cost limiting scalability — [arXiv 2510.20558 "From Far and Near"](https://arxiv.org/html/2510.20558)
- Octahedral impostors (Ryan Brucks 2018, shaderbits) are the reference technique for multi-view impostors; the billboard must be piecewise-static rather than continuously facing the camera — [cinevva blog 2026, open world part 19 imposters](https://app.cinevva.com/blog/2026-05-04-open-world-browser-part-19-imposters), [three.js forum "A forest of octahedral impostors"](https://discourse.threejs.org/t/a-forest-of-octahedral-impostors/85735)
- Planar impostors "have been widely used in crowd rendering" — [Kavan et al., I3D 2008](https://dcgi.fel.cvut.cz/home/zara/papers/KavanEtAll-I3D08.pdf); a survey describes impostors as the alternative to skinned instancing for limiting polygon counts — [MDPI Computers 2022](https://mdpi.com/2073-431X/11/2/21)
- Sources give no single standard mesh-to-impostor switch distance — [search synthesis over impostor sources, e.g. arXiv 2510.20558](https://arxiv.org/html/2510.20558)

### Inferences
- With ~1000 tris per character, triangle count is not the bottleneck for "hundreds" (500 chars x 1000 tris = 0.5 M tris, trivial for a modern GPU). The real costs are draw calls / per-entity CPU work (many part entities per character) and animation. So the most valuable "LOD" is **reducing entity/draw count**: LOD0 = modular parts (body + hair + clothes, each a separate mesh on a bone), LOD1 = one merged mesh per character (parts baked together, colours baked in vertex colours or palette index), LOD2 = 2x2x2-downsampled voxel mesh (~1/4 the faces), LOD3 (optional) = impostor/billboard or simply cull.
- A 2x2x2 downsample of a voxel model is a cheap, artifact-tolerant LOD for a cartoon/voxel style: pick the majority (or most-saturated) colour per 2x2x2 cell and re-mesh with the existing greedy mesher from `game_voxel`.
- Because `VisibilityRange` does not propagate to children, an LOD0 character made of several part entities needs the component on every part mesh entity (same pattern as the official example's "walk up to root then insert" system).
- Impostors are probably not worth it at 1000 tris/character for hundreds of players; they become interesting only for thousands, and they conflict with per-player customisation (would need per-player bakes or palette-indexed impostor atlases).
- Dithered crossfade needs both LODs rendered during the band, temporarily doubling cost for characters in transition; keep bands narrow.

### Gaps
- No source found giving typical character LOD distances/triangle budgets for MMOs; values must come from profiling.
- Whether `VisibilityRange` dithering also applies to shadow passes in 0.20 was not confirmed (docs page truncated, not covered in release notes found).
- No Bevy-native impostor crate for 0.20 was found.

## 2. Animation LOD, update throttling, VAT

### Takeaway
Other engines throttle animation by distance/visibility (Unity `AnimatorCullingMode`, Unreal Update Rate Optimization). Bevy 0.20 has no built-in animation LOD; it must be done in game code (e.g. tick `AnimationPlayer`/custom rigid-bone animator at reduced rate or pause when not visible). VAT exists for Bevy only as a third-party crate targeting Bevy 0.18 and soft-body VAT; for rigid voxel parts, a custom "bone matrix texture" instancing shader (GPU Gems 3 approach) is the relevant technique but is custom work.

### Cited Findings
- Unity `AnimatorCullingMode`: `AlwaysAnimate` (animate even offscreen), `CullUpdateTransforms` (skip retarget, IK and transform writes when renderers invisible), `CullCompletely` (animation fully off when invisible); Unity's example switches between AlwaysAnimate and CullCompletely by distance to the camera — [Unity Scripting API AnimatorCullingMode](https://docs.unity3d.com/ScriptReference/AnimatorCullingMode.html), [Unity 6.5 docs](https://docs.unity.com/en-us/engine/6000.5/script-reference/unityengine/animatorcullingmode.md)
- Unreal: "Enable Update Rate Optimization" (URO) on the Skeletal Mesh Component, driven by LOD level or screen size; configurable via `AnimUpdateRateParams` from C++; Animation Budget Allocator as an alternative; option to tick only when rendered. (Sources are UE4-era community forum posts, not current Epic docs) — [UE forum: How to use AnimUpdateRateTick()](https://forums.unrealengine.com/t/how-to-use-animupdateratetick/381159), [UE forum: disable animation based on distance](https://forums.unrealengine.com/t/disable-animation-based-on-distance/1979087)
- GPU Gems 3 ch.2 "Animated Crowd Rendering": bone matrices of every frame of every animation stored in a texture; the vertex shader uses the instance ID to pick animation and frame, then does palette skinning; ~10,000 independently animated characters at 30 fps (2007 hardware); main win is CPU overhead (fewer draw calls/state changes) — [NVIDIA GPU Gems 3 ch.2](https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch02.html)
- Skinned instancing is described as the main technique for crowd characters because it sharply lowers draw calls — [MDPI Computers 2022](https://mdpi.com/2073-431X/11/2/21)
- Bevy VAT crate `saddle-animation-vertex-animation-texture`: targets **Bevy 0.18** (not 0.20), "fixed-topology soft-body VAT first"; rigid-body rotation textures and bone animation textures are deferred; uses `ExtendedMaterial<StandardMaterial, …>`; crowd example = 54 instances sharing one material, no fps given; per-entity state in a `VatPlayback` component; bounds can be unreliable so frustum culling may need disabling — [saddle VAT crate page](https://julien-blanchon.github.io/saddle-animation-vertex-animation-texture/)
- OpenVAT (Blender add-on) exports a VAT texture, a mesh with an extra UV set, and JSON remap data — [Blender extensions: OpenVAT](https://extensions.blender.org/approval-queue/openvat)
- Bevy 0.19 "Improved Skinned Mesh Culling": skinned meshes compute bounds from animated joint positions each frame (fixes disappearing meshes, issue #4971); automatic for glTF; hand-built meshes need `Mesh::generate_skinned_mesh_bounds` + `DynamicSkinnedMeshBounds` — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- Bevy 0.20 per-column change ticks (`#[component(summary_tick)]`) let queries skip whole unchanged columns; "132x speedup in our GPU mesh extraction code" — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)

### Inferences
- Rigid-bone voxel characters do not need skinning at all: each body part can be a separate mesh entity whose `Transform` is driven by the animation (Bevy's transform propagation is already parallel and was 11x faster in 0.16). This avoids skinned-mesh costs entirely, at the cost of more entities. Alternative: a single skinned mesh where every vertex has weight 1.0 on one joint (rigid skinning) gives one draw per character instead of one per part.
- Animation LOD in Bevy = game-side system: compute camera distance per character, then (a) full rate near, (b) update every N frames mid-range (accumulate dt), (c) freeze or play a cheap idle when far or not visible (`ViewVisibility` is available after visibility systems run). Change-detection-friendly design matters: frozen characters should not write `Transform`, so the 0.19 "previous-frame transform copies only when mutated" and 0.20 per-column change ticks pay off.
- VAT is overkill for hundreds of characters with ~10-20 rigid parts; it becomes attractive for thousands (or for NPC crowds), and would need a custom rigid-body/bone-texture shader since the only Bevy crate found is 0.18 + soft-body only.

### Gaps
- No Bevy 0.20 built-in animation LOD/culling API found (none mentioned in 0.19/0.20 release notes).
- Current official Unreal docs on URO / Animation Budget Allocator were not retrieved.
- No measured cost per animated character in Bevy 0.20 found.

## 3. GPU instancing with per-instance colour/pose data

### Takeaway
Bevy batches/instances automatically when entities share the same mesh handle **and** the same material handle; per-instance custom data goes through `MeshTag` (a `u32` readable in WGSL via `mesh_functions::get_tag(instance_index)`), typically used as an index into a storage buffer or texture holding colours/palette. This is Bevy's equivalent of Godot `MultiMesh` instance colour/custom data and Unity instanced `MaterialPropertyBlock` properties.

### Cited Findings
- Bevy automatic instancing: "For automatic instancing to take effect you need to use the same mesh handle and material handle for each instance"; works with any `Material` including `StandardMaterial`; `MeshTag::new(index)` "can be used to help tie external data to a mesh instance"; WGSL reads it with `mesh_functions::get_tag(vertex.instance_index)` — [Bevy example: automatic instancing](https://bevy.org/examples/shaders/automatic-instancing/)
- Other official patterns: `MeshTag` used to pick a layer of a `texture_2d_array`, and as an index into one storage buffer of per-instance data ("GPU Component Array Buffer" example) — [Bevy example: Array Texture](https://bevy.org/examples/shaders/array-texture/), [Bevy example: GPU Component Array Buffer](https://bevy.org/examples/shaders/gpu-component-array-buffer/)
- `MeshTag` exists since 0.16 ("A component that stores an arbitrary index used to identify the mesh instance when rendering"); motivated by the fact that the instance index is otherwise "random" from a custom shader's view — [bevy_render 0.16.0 source](https://docs.rs/crate/bevy_render/0.16.0/source/src/mesh/components.rs), [Bevy issue #13373](https://redirect.github.com/bevyengine/bevy/issues/13373)
- Bevy 0.16 GPU-driven rendering covers most standard 3D meshes **including skinned meshes**, enabled automatically on supported platforms; "frequently results in a reduction in CPU rendering overhead of 3x or more"; custom WGSL materials stay CPU-driven unless `#[bindless]` is used on `AsBindGroup`. Bindless: ✅ Vulkan (Win/Linux), ❌ D3D12, OpenGL, WebGPU, WebGL2; ➖ Metal. Multi-draw indirect + GPU culling: ✅ Vulkan, ❌ Metal and D3D12 — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)
- Bevy 0.19 "Partial Bindless / Reduced Bind Group Overhead": Bistro (698 materials) +15% (M2 Max/Metal), +46% (RTX 5060 Ti), +14% (Intel); `#[uniform(..., binding_array(...))]` may degrade on Metal — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- Godot `MultiMesh`: `use_colors` / `use_custom_data` must be set while `instance_count` is 0; `set_instance_color` tints vertex colours (needs `vertex_color_use_as_albedo`); `set_instance_custom_data` takes a `Color` (4 floats; 32-bit in Forward+/Mobile, 16-bit in Compatibility) read manually as `INSTANCE_CUSTOM` in the shader — [Godot 4.5 MultiMesh docs](https://docs.godotengine.org/en/4.5/classes/class_multimesh.html), [Godot 4.0 MultiMesh docs](https://docs.godotengine.org/en/4.0/classes/class_multimesh.html)
- Unity (Built-in RP): instanced properties set via `MaterialPropertyBlock` are gathered into a single draw call; non-instanced properties in the block disable instancing; MaterialPropertyBlocks break SRP Batcher compatibility; in URP/HDRP GPU instancing only works with the SRP Batcher disabled; Built-in RP is deprecated in Unity 6.6 — [Unity 6 manual: per-instance properties](https://docs.unity.com/en-us/engine/current/manual/analysis/graphics-performance-profiling/birp/gpu-instancing-shader/per-instance-properties), [Unity manual: change per-instance data](https://docs.unity3d.com/Manual/gpu-instancing-change-data.html)

### Inferences
- Do **not** create one material asset per player colour: that breaks batching (different material handle). Instead: one shared toon material per part type (consistent with the project's "single bindless material" toon-rendering guidance), mesh vertex data carries a *palette slot index* (e.g. skin/hair/cloth1/cloth2), and `MeshTag` carries a per-player index into a storage buffer of palettes (e.g. 8 RGBA colours per player). The shader resolves `palette[tag][slot]`. Colour changes then cost a buffer write, not a material/bind-group change.
- Swappable hair/clothes: each variant is a distinct mesh asset; all players wearing the same hairstyle share the mesh handle and instance together. Cost scales with the number of distinct *variants visible*, not with players.
- Storage buffers in custom materials are unavailable on WebGL2; this project targets desktop, so fine, but note D3D12/Metal lack MDI/GPU culling per 0.16 notes — Vulkan on Windows is the fast path.
- Pose data per instance (GPU Gems style) would require a custom pipeline; with rigid parts on separate entities, the pose is already "per-instance data" via each part's `GlobalTransform`, which Bevy uploads in its mesh uniform — no custom work needed.

### Gaps
- Whether `MeshTag` is exposed to an `ExtendedMaterial<StandardMaterial, _>` fragment shader in 0.20 with the same helper name (`get_tag`) was confirmed only for the current example's vertex shader, not specifically against 0.20 WGSL sources.
- Unity DOTS/Entities Graphics and Unreal per-instance custom data were not covered by retrieved sources.

## 4. Visibility culling: frustum, occlusion, interest management

### Takeaway
Frustum culling is automatic in Bevy (now GPU-assisted on Vulkan); occlusion culling exists as an opt-in `OcclusionCulling` + `DepthPrepass` camera feature, which in 0.20.1 lives at `bevy::render::occlusion_culling` (no longer under `experimental`), still off by default and only worth enabling after measurement. The biggest lever for an MMO is server AOI: never replicate (and thus never spawn) players outside interest range.

### Cited Findings
- Bevy 0.16 added two-phase GPU occlusion culling: add `DepthPrepass` and `OcclusionCulling` to the camera; experimental due to precision issues that can wrongly cull; not faster on all scenes — small scenes or simple non-PBR rendering may be slower — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)
- In 0.18.1 it lived at `bevy::render::experimental::occlusion_culling` and was marked experimental; incompatible with deferred shading (`DeferredPrepass` + `OcclusionCulling` = unspecified behaviour) — [docs.rs bevy 0.18.1 experimental](https://docs.rs/bevy/0.18.1/bevy/render/experimental/)
- In 0.20.1 the struct is at `bevy::render::occlusion_culling::OcclusionCulling` (the `experimental` path 404s); docs still say it requires a `DepthPrepass` (otherwise ignored), is incompatible with deferred, has overhead, is disabled by default and should only be enabled after measuring a speedup; the page does not call it experimental anymore — [docs.rs bevy 0.20.1 OcclusionCulling](https://docs.rs/bevy/latest/bevy/render/occlusion_culling/struct.OcclusionCulling.html)
- Bevy 0.19: `many_cubes` with 1.6 M cube entities (~116 k in view, culling on) went from 49.47 ms (0.18) to 18.77 ms (0.19); `bevy_city` (~55 k rendered entities) 19.3 → 11.8 ms static, 22.1 → 16.2 ms moving; skinned meshes now get correct animated bounds for culling — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- FFXIV exposes player-facing limits: "Character Display Range" and "Character and Object Quantity" (with an "Automatic" option) under System Configuration > Other Settings > Display Limits; increasing range "may increase system load" — [FFXIV UI guide: display range](https://na.finalfantasyxiv.com/uiguide/faq/faq-other/setting_ch_displayrange.html), [FFXIV UI guide: quantity](https://na.finalfantasyxiv.com/uiguide/faq/faq-other/setting_ch_quantity.html)

### Inferences
- In a voxel world, terrain chunks are good occluders (towns, caves), so occlusion culling could help, but characters are small and cheap; measure first, as the docs insist. If the client uses a deferred pipeline it cannot be used at all.
- Combine three layers: server AOI (replication radius, priority by distance) bounds the number of spawned player entities; client-side "max displayed characters" setting (FFXIV-style, nearest N + party/guild always) caps rendered ones; `VisibilityRange` end margin as hard render cut-off for the rest.
- For rigid-part characters, give each part a reasonable `Aabb` (not the whole-character box) or put culling on the character root and skip per-part culling with `NoCpuCulling` where part bounds are trivially inside the root's.

### Gaps
- No 0.20 release note statement on whether occlusion culling was formally stabilised; inferred only from the module move in docs.rs.
- FFXIV/WoW exact numeric display caps not confirmed by official sources (a "48 characters" figure on Steam forums is unverified).

## 5. Typical budgets and measured Bevy numbers

### Takeaway
Hard published budgets for MMO player crowds (WoW, FFXIV, Albion) were not found; MMOs instead expose user-tunable display caps. Bevy has relevant stress tests (`many_foxes` for skinned animation, `many_cubes`, `bevy_city`) but `many_foxes` has no published fps figures; the user should run it in release on target hardware.

### Cited Findings
- `many_foxes` stress test: spawns many animated skinned glTF foxes, default 1000 foxes, option to run them in sync; uses `PresentMode::AutoNoVsync` at 1920x1080 and logs FPS diagnostics; no published fps numbers found — [docs.rs many_foxes 0.17.3 source](https://docs.rs/bevy/0.17.3/src/many_foxes/many_foxes.rs.html), [Bevy example page](https://bevy.org/examples/stress-tests/many-foxes/)
- Bevy 0.16: transform propagation on the 127,515-object Caldera Hotel 1.1 ms → 0.1 ms (M4 Max); `many_foxes` transform propagation "substantially faster" (no number); Caldera heavy section 33.55 ms → 10.16 ms (mobile RTX 4090, Vulkan/Linux) — [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/)
- Bevy 0.19: `many_cubes` 1.6 M entities 49.47 → 18.77 ms; `bevymark_3d` parallel mesh collection saved ~4 ms with 200,000 moving meshes; batched morph targets ~2x in `many_morph_targets`; `DiagnosticsOverlay::fps()` and `DiagnosticsOverlay::mesh_and_standard_material()` for in-game stats — [Bevy 0.19 release notes](https://bevy.org/news/bevy-0-19/)
- Bevy 0.20: `despawn_all` 1.30x–1.70x faster than individual despawns (useful when AOI drops many players); mesh shaders added at low level, no `StandardMaterial` integration yet, not on web — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- GPU Gems 3 instanced skinning: ~10,000 animated characters at 30 fps on 2007-era hardware — [GPU Gems 3 ch.2](https://developer.nvidia.com/gpugems/GPUGems3/gpugems3_ch02.html)

### Inferences
- Order of magnitude: Bevy 0.19+ renders ~55 k–116 k visible entities in 12–19 ms on desktop hardware. 500 players x ~15 rigid part entities = ~7,500 mesh entities, comfortably within that envelope, *if* parts share meshes/materials so they batch. The bigger risk is CPU animation + transform writes for 7,500 entities per frame, hence animation LOD (section 2) and merged-mesh LOD1.
- Suggested starting budget (to validate by profiling, not sourced): full-rate animation for the nearest ~50 characters, half/quarter rate up to ~150, frozen/merged beyond; a client "max displayed players" default around 100–200.
- Benchmark plan: write a `many_voxel_players` stress example mirroring `many_foxes` (N characters, random palettes/variants, LOD on/off) and measure with the 0.19 diagnostics overlay and Tracy.

### Gaps
- No published per-frame draw call / triangle / animation budgets from WoW, FFXIV, Albion or indie MMO postmortems were found.
- No published `many_foxes` fps numbers for any Bevy version.
- Bevy skinned-mesh joint limits and per-joint costs in 0.20 were not researched.
