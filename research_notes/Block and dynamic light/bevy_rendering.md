# Rendering voxel block light, sky light and a held dynamic light in Bevy 0.20

Scope: a Bevy 0.20 voxel client with a custom terrain material (`ExtendedMaterial` on `StandardMaterial`, WESL shader, compact 24-byte vertex with per-vertex AO, toon-quantized bands, greedy meshing of 32³ chunks off-thread). Primary sources: Bevy source at the `v0.20.0` git tag (fetched raw from GitHub and read; described, not copied), docs.rs pages of `bevy_light` 0.20.1, the Bevy 0.20 release notes, the WebGPU limits (MDN / W3C), 0fps.net, minecraft.wiki, crates.io API.

Source file links used below (all at tag v0.20.0):
- CL = [bevy_light/src/cluster/mod.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/cluster/mod.rs)
- PC = [bevy_pbr/src/cluster/mod.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/cluster/mod.rs)
- GPU = [bevy_pbr/src/cluster/gpu.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/cluster/gpu.rs)
- PL = [bevy_light/src/point_light.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/point_light.rs)
- RL = [bevy_pbr/src/render/light.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/render/light.rs)
- PF = [bevy_pbr/src/render/pbr_functions.wesl](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/render/pbr_functions.wesl)
- IV = [bevy_pbr/src/light_probe/irradiance_volume.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/light_probe/irradiance_volume.rs)
- LP = [bevy_pbr/src/light_probe/mod.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/light_probe/mod.rs)
- SOL = [bevy_solari/src/lib.rs](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_solari/src/lib.rs)

## Q1. Bevy 0.20 point lights: clustered forward, limits, per-fragment cost, shadows, ClusterConfig, light probes, Solari

### Takeaway
Bevy 0.20 point lights are clustered (now with GPU clustering on capable devices); on native/WebGPU (storage buffers) there is no fixed cap on point lights, on WebGL 2 the cap is 204 clusterable objects per view. Hundreds of *unshadowed* torch point lights are technically possible but each fragment pays a full PBR evaluation for every light in its cluster, and shadowed point lights cost 6 cube-face depth passes each, capped at `max_texture_array_layers / 6` (42 at WebGPU default limits). Point lights are therefore a fit for the one held torch, not for hundreds of placed torches. Solari (ray traced) is explicitly experimental, needs ray-query hardware features, and does not yet support `PointLight`.

### Cited Findings
**Clustering and limits**
- `ClusterConfig` (bevy_light 0.20.1) has variants `None`, `Single` ("optimal for low-light complexity scenes or scenes where most lights affect the entire scene"), `XYZ { dimensions, z_config, dynamic_resizing }` and `FixedZ { total, z_slices, z_config, dynamic_resizing }`; `dynamic_resizing` makes clusters "automatically resize in X/Y if there is a risk of exceeding the available cluster-object index limit". `FixedZ` doc suggests 1 or few Z slices for top-down games — [docs.rs bevy_light 0.20.1 ClusterConfig](https://docs.rs/bevy_light/latest/bevy_light/cluster/enum.ClusterConfig.html)
- Default `ClusterConfig` is `FixedZ { total: 4096, z_slices: 24, dynamic_resizing: true }` (comment: 24 depth slices, square clusters, at most 4096 clusters, first slice extends to 5.0) — [CL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/cluster/mod.rs)
- Clusterable objects are point lights, spot lights, rect lights, reflection probes, irradiance volumes and decals; probes/irradiance volumes "won't be clustered if fewer than 3 SSBOs are available, which usually means on WebGL 2" — [CL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/cluster/mod.rs)
- `MAX_UNIFORM_BUFFER_CLUSTERABLE_OBJECTS = 204`, with a compile-time check that the light array stays within 16384 bytes, "the maximum size of a UBO on WebGL 2"; clustered forward needs 3 storage buffer bindings (`CLUSTERED_FORWARD_STORAGE_BUFFER_COUNT = 3`), otherwise the uniform path is used — [PC](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/cluster/mod.rs)
- On the uniform (WebGL 2) path, per-cluster offset+counts are packed in one u32: 14-bit offset into an index list of at most 16384 entries (`ViewClusterBindings::MAX_INDICES = 16384`), 9-bit point-light count, 9-bit spot-light count; extra lights beyond 204 are dropped. On the storage path the light buffer is runtime-sized with no fixed cap — [PC](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/cluster/mod.rs); search summary of the same file at [docs.rs](https://docs.rs/bevy_pbr/latest/src/bevy_pbr/cluster.rs.html)
- Bevy 0.20 has GPU light clustering: the hardware rasterizer is used for compute (Z slicing, count rasterization with atomics, Hillis-Steele prefix sum per 256 clusters, global allocation, populate rasterization). Enabled only with compute shaders and storage buffers; disabled on Android and iOS simulator (falls back to CPU clustering). Initial index-list capacity 65536 and Z-slice list 1024; if exceeded, Bevy resizes but "you might see a few incorrect frames" — [GPU](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/cluster/gpu.rs), [PC](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/cluster/mod.rs), [CL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/cluster/mod.rs)
- Other limits: `MAX_DIRECTIONAL_LIGHTS` 10 (1 on WebGL), `MAX_CASCADES_PER_LIGHT` 4 (1 on WebGL); rect lights are clustered only with storage buffers, else capped by `MAX_RECT_LIGHTS` — [RL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/render/light.rs)
- WebGPU default limits: `maxUniformBufferBindingSize` 65536 B, `maxStorageBufferBindingSize` 128 MiB, `maxStorageBuffersPerShaderStage` 8, `maxUniformBuffersPerShaderStage` 12, `maxTextureDimension3D` 2048, `maxTextureArrayLayers` 256, `maxSampledTexturesPerShaderStage` 16, `maxBindGroups` 4 — [MDN GPUSupportedLimits](https://developer.mozilla.org/en-US/docs/Web/API/GPUSupportedLimits), [W3C WebGPU](https://www.w3.org/TR/webgpu/)
- Safari's WebGL 2 max uniform block size is 16384 vs 65536 in Chrome/Firefox (explains Bevy's 16384 budget) — [WebKit bug 234926](https://bugs.webkit.org/show_bug.cgi?id=234926) (via search snippet, not fetched)

**Per-fragment cost**
- The PBR fragment path loops over the point-light index range of the fragment's cluster; for each light it optionally fetches the point shadow (only if the mesh is a shadow receiver and the light has shadows), optionally runs contact shadows (needs depth prepass), then evaluates `lighting::point_light` (full BRDF) and accumulates. Spot lights, directional lights and rect lights have their own loops — [PF](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/render/pbr_functions.wesl)
- `PointLight` fields (0.20.1): `color`, `intensity` (lumens), `range`, `radius`, `shadow_maps_enabled`, `contact_shadows_enabled`, `soft_shadows_enabled`, `affects_lightmapped_mesh_diffuse`, biases, `shadow_map_near_z`. "`range`: cut-off for the light's area of effect … tune with intensity to avoid hard cut-offs". Soft shadows are "significantly more expensive" and noisy without TAA — [docs.rs PointLight](https://docs.rs/bevy_light/latest/bevy_light/struct.PointLight.html)
- Defaults: `range: 20.0`, `radius: 0.0`, `shadow_maps_enabled: false`, intensity `VERY_LARGE_CINEMA_LIGHT` — [PL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/point_light.rs)

**Shadows**
- `PointLightShadowMap.size` = width/height of each of the 6 cubemap faces, default 1024 — [PL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_light/src/point_light.rs)
- A shadowed point light builds visible-entity lists per cube face (6 views). The number of shadowed point lights is clamped to `max_texture_cubes = max_texture_array_layers / 6` (forced to 1 on WebGL); lights are sorted shadowed-first then by entity so a stable subset gets shadows when the limit is exceeded — [RL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/render/light.rs)

**Light probes / irradiance volumes**
- Irradiance volumes = "voxel global illumination": a 3D grid of precomputed diffuse indirect light, Half-Life 2 ambient cubes (6 colors per sample, blended by normal), packed as a 3D texture of size (Rx, 2Ry, 3Rz); Bevy has no baker ("Bevy doesn't currently come with a way to do this", Blender + `bevy-baked-gi` suggested). Without binding arrays (e.g. WebGPU, WebGL 2) only the closest volume to the view is used — [IV](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/light_probe/irradiance_volume.rs)
- `IRRADIANCE_VOLUMES_ARE_USABLE` is false on wasm32 (texture-binding overflow, issue #11885) — [IV](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/light_probe/irradiance_volume.rs); `MAX_VIEW_LIGHT_PROBES = 8` — [LP](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/light_probe/mod.rs)

**Solari**
- `SolariPlugins` doc: "An experimental set of plugins for raytraced lighting"; requires `EXPERIMENTAL_RAY_QUERY`, `BUFFER_BINDING_ARRAY`, `TEXTURE_BINDING_ARRAY`, non-uniform indexing and partially bound binding arrays; entities need `RaytracingMesh3d` + `MeshMaterial3d<StandardMaterial>` — [SOL](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_solari/src/lib.rs)
- 0.20 release notes: "mostly unbiased" rendering, ReSTIR now off by default (expect reduced/missing shadows in motion with many lights), lights supported: `Atmosphere`, `EnvironmentMapLight`, `DirectionalLight` and emissive meshes; "We're hoping to add support for the remaining PointLight, SpotLight, and RectLight types"; runs on macOS but without a built-in denoiser; DLSS-RR 4.5 for denoising — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- Release notes also: Bevy shaders are now WESL; old Bevy WGSL dialect removed (`#import` → `import`, `#ifdef` → `@if(...)`); mesh shaders not on web; 2D `ExtendedMaterial2d` added — [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)

### Inferences
- Hundreds of torches as `PointLight`s: the default 20 m range means a fragment in a lit cave could sit in the cluster of dozens of lights, each a full BRDF + (if shadowed) cube-shadow fetch; shading cost scales with light overlap, not light count. Reducing `range` to the torch's reach (~14-15 blocks) lowers overlap but the hard cut-off then needs intensity tuning. Without shadows, light passes through walls (no occlusion at all), which voxel flood-fill light handles for free. Conclusion: not viable as the primary block-light mechanism; viable for 1-8 nearby dynamic lights.
- Shadowed torches: each one re-renders the terrain meshes in range 6 times; at WebGPU default limits at most 42 shadowed point lights exist at all, on WebGL 1. Not viable for placed torches; even a shadowed held torch costs 6 extra depth passes per frame (the player moves, so the cube map changes every frame).
- For a held torch, a single unshadowed Bevy `PointLight` on the player is the cheapest "zero code" option, and it is consistent with the CPU/GPU clustering path on every backend (1 light ≪ 204). Its lack of occlusion is the main visual defect (lights the other side of a 1-block wall).
- Irradiance volumes could in principle be fed a runtime-generated 3D texture in the ambient-cube layout from flood-fill data, but: max 8 per view, only the nearest one without binding arrays, disabled on wasm — a poor match for a chunked infinite world. Not recommended.
- Solari: hardware-ray-tracing-only, experimental, no point lights — out of scope for a game targeting broad hardware.

### Gaps
- No measured per-light fragment cost (ns/fragment/light) for Bevy 0.20 was found; would need a local benchmark.
- Whether GPU clustering is new in 0.20 or existed in 0.19 was not verified (it is present at the 0.20 tag).
- The exact `GpuClusteredLight` struct size (hence bytes per light on the storage path) was not extracted.
- Native `max_texture_array_layers` varies per GPU/backend (not sourced here); the 42-light figure uses the WebGPU default of 256.

## Q2. Baked per-vertex light (Minecraft style)

### Takeaway
Storing light per vertex (corner-averaged from the cells touching the face's front side, exactly like AO) is the cheapest per-fragment option (one interpolated attribute, no texture fetch) and composes naturally with existing AO and greedy meshing, but every light change forces a remesh of every chunk within the light's reach (a torch of level 15 touches up to 8 chunks of 32³), and greedy merging degrades because faces merge only when all corner light values match.

### Cited Findings
- Minecraft: 16 light levels (0-15); block light drops by 1 per block of taxicab distance (diamond shape); sky light is 15 when exposed, stays 15 going straight down through transparent blocks, costs 1 sideways/upwards; client light = max(sky, block) — [minecraft.wiki Light](https://minecraft.wiki/w/Light)
- Minecraft smooth lighting blends light across block faces and darkens corners with AO; corner values are blurred across the face; darkening is capped so faces never go fully black — [minecraft.wiki Light](https://minecraft.wiki/w/Light). The comments under 0fps's AO post note Minecraft's smooth lighting averages light at vertices, unlike pure AO — [0fps AO](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)
- Per-vertex AO: 3 neighbours (side1, side2, corner), 4 levels; anisotropy of the triangle split fixed by flipping the quad diagonal according to the corner sums; greedy meshing only merges faces whose vertex AO values match, "a modest increase in mesh construction time" — [0fps AO, 2013](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)
- 0fps 2018 stores light per voxel in 4 bytes: 4 bits each R, G, B block light plus 5 × 4 bits of directional sky light; flood fill over the 6 faces; packed channels updated with word-level bit tricks (component-wise max, decrement-and-saturate); separating daylight from block light means "a change in day color doesn't require large terrain updates" — [0fps Voxel lighting, 2018](https://0fps.net/2018/02/21/voxel-lighting/)
- Sky light does not dim at night in Minecraft: an *internal* sky light is derived from stored sky light, time and weather (15 at noon, 4 at midnight; subtract (15 − sky) for lower values) — [minecraft.wiki Light](https://minecraft.wiki/w/Light)

### Inferences
- Bit budget per vertex: 4 bits block + 4 bits sky = 1 byte (monochrome block light); 3 × 4 bits RGB block + 4 bits sky = 2 bytes; 3 × 5 or 3 × 8 bits if finer colour is wanted. Smooth lighting needs no extra bits beyond this if the averaged value is quantized back to 4 bits per channel (or carried as 8 bits to keep the averaging precision, i.e. 2-4 bytes). Whether this fits in the existing 24-byte vertex without growing it depends on the current layout's slack (check `game_voxel` mesher).
- Corner averaging is the same neighbourhood as AO: for a face corner, average the light of the up to 4 cells in front of the face touching that corner (the face cell, the two side cells, the diagonal), skipping opaque ones (otherwise light bleeds dark into corners). The mesher already reads the 34³ bordered neighbourhood for AO, so light can ride the same border read (light of the 1-cell border comes from neighbour chunks, which therefore must be lit before this chunk is meshed).
- Greedy meshing: merge key grows from (block/material, 4 AO) to (block/material, 4 AO, 4 corner lights). Inside lit areas light varies every block (decrement by 1 per block), so lit surfaces stop merging almost entirely; in fully dark or uniformly sky-lit areas (most of the surface world at sky 15 with flat terrain) merging is unaffected. The quad-flip rule should use combined brightness (AO × light) per corner, not AO alone, or the anisotropy artifact returns on light gradients.
- Remesh cost: a level-15 torch reaches 14 cells; its affected box (29 wide, plus 1 for corner averaging) spans up to 2 chunks per axis = up to 8 chunk remeshes per torch placement/removal, plus the flood-fill update itself. Sky-light changes (digging a shaft, removing a roof) can cascade further down a column. These remeshes go through the existing off-thread mesher but add latency (light visibly lags the block edit by the remesh time).
- Day/night: if sky and block light are kept as separate vertex channels, day/night is a uniform (sky factor) multiplied on the sky channel in the shader — no remesh, matching 0fps's observation. Final brightness ≈ max(block_light × block_tint, sky_light × sky_factor(t) × sky_tint), then AO, then toon bands.

### Gaps
- Minecraft's actual corner-averaging rule and its light→brightness curve (the "lightmap" 16×16 lookup) were not confirmed from a primary source in this pass; the wiki gives charts but no formula.
- No measured greedy-mesh vertex increase from adding light to the merge key was found.

## Q3. 3D light texture per chunk/region, sampled in the fragment shader; held light as a shader uniform

### Takeaway
A per-chunk or per-region 3D light texture (R8/RG8/RGBA8) decouples light from meshes: light edits re-upload ~39-157 KB per affected chunk instead of remeshing, greedy meshing keeps its full merge rate, and trilinear sampling gives smooth lighting for free; the costs are one texture fetch per fragment, GPU memory (tens to ~150 MB at typical view distances), light leaking through thin walls with naive trilinear sampling, and a binding problem (one texture per chunk means one material per chunk, which breaks batching unless a shared region atlas or array is used). A held torch fits best as a small uniform array of moving lights evaluated per fragment in the terrain shader (no remesh, no texture update).

### Cited Findings
- WebGPU defaults allow 3D textures up to 2048 per side and 16 sampled textures per shader stage, 4 bind groups — [MDN GPUSupportedLimits](https://developer.mozilla.org/en-US/docs/Web/API/GPUSupportedLimits), [W3C WebGPU](https://www.w3.org/TR/webgpu/)
- Bevy's own irradiance volumes demonstrate the pattern: a 3D texture sampled per fragment "with linear interpolation" across a world-space box — [IV](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/light_probe/irradiance_volume.rs)
- 0fps stores light per voxel (not per vertex), 4 bytes/voxel for RGB + directional sky — [0fps Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- `bevy_pbr` provides `ExtendedMaterial` (source file exists at the tag, `extended_material.rs`) — [bevy repo v0.20.0](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/extended_material.rs)

### Inferences
- Memory per chunk (computed): 32³ = 32,768 texels; 34³ (1-cell border, needed so trilinear sampling at chunk edges is seamless without sampling a neighbour texture) = 39,304 texels. R8 = 32 / 39 KB; RG8 (block + sky) = 64 / 79 KB; RGBA8 (RGB block + sky) = 128 / 157 KB. 1,000 resident chunks → 39-157 MB of VRAM; 4,000 → 157-629 MB. Packing 4-bit channels (RGBA4-like, 2 bytes for RGB+sky) halves RGBA8 but `Rgba4` formats are not in the WebGPU core set (unverified), so R16Uint with manual unpack would lose hardware filtering.
- Light only on air cells matters for shading (the fragment on a face samples the cell in front of it). Sampling at `world_pos + normal × 0.5` hits the front cell's centre; trilinear filtering then blends with neighbouring cells, including cells behind a 1-block wall → light leaks around/through thin walls and into corners. Mitigations: offset along the normal and clamp the sample within the face's front cell slab, or do manual 4-tap corner averaging in the shader (replicating vertex smooth lighting) with nearest sampling, or zero out opaque cells and renormalise (extra fetches).
- Upload cost: re-uploading a 79 KB RG8 34³ volume per affected chunk on a torch edit (≤ 8 chunks ≈ 630 KB) is small compared with remeshing 8 chunks; but if updated through Bevy's `Image` asset path, the whole image is re-prepared and re-uploaded (unverified for 0.20; a custom render-world `queue.write_texture` of a sub-box would be cheaper).
- Binding: one 3D texture per chunk forces one material (bind group) per chunk; Bevy batches/instances by material, so 1,000+ chunk materials cost draw-call and bind-group switches. Alternatives: (a) a single region/clipmap 3D texture centred on the camera (e.g. 384×256×384 RG8 ≈ 75 MB, toroidally addressed by world position, under the 2048 limit), shader indexes it by world position, one material for all chunks; (b) a 2D texture array of chunk slices with a per-chunk layer index passed as a vertex attribute or instance data. Option (a) is the common choice for this reason (inference; not sourced to a specific engine here).
- Held/dynamic light as a uniform: a small fixed array (e.g. 4-8 entries of position, radius, colour) in the material uniform or a dedicated bind group, evaluated per fragment as a simple voxel-style falloff (e.g. linear in distance, matching block-light falloff) quantized into the same toon bands. Cost: a few ALU ops per light per fragment, no shadows (light passes through walls). A cheap occlusion approximation is to multiply by the baked/texture sky+block "openness" or to fade when the light is in a different flood-fill region — inference, unproven. Alternatively, Bevy's own clustered `PointLight` gives the same effect with zero custom code, but its PBR falloff (inverse square with range window) will not match the voxel linear falloff and must still be quantized by the toon pass.
- A hybrid used by many voxel games (inference): baked/flood-filled light for placed sources (per-vertex or texture), plus 1-N analytic dynamic lights for held items, both feeding a single max/add before toon quantization.

### Gaps
- No Bevy 0.20 example or crate implementing a per-chunk/region 3D light texture with an `ExtendedMaterial` was found.
- Exact filterability and 3D support for r8unorm/rg8unorm/rgba8unorm in the WebGPU format capability table was not extracted (believed filterable float formats; unverified in this pass).
- Bevy 0.20 partial-update API for 3D `Image` uploads not verified.

## Q4. Combining with toon-quantized bands, AO, and day/night sky light

### Takeaway
All three options produce a scalar (or RGB) "voxel light" that should be combined with AO and the day/night sky factor *before* the toon quantization, so bands stay stable; keeping block and sky light in separate channels makes day/night a single uniform with no remesh or re-upload. Bevy point lights, by contrast, arrive inside Bevy's PBR accumulation and need the extension to quantize the summed result.

### Cited Findings
- Separate day and block light channels avoid large terrain updates when the day colour changes — [0fps Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- Minecraft derives an internal sky light from stored sky light, time and weather (15 noon, 12 rain, 10 thunder, 4 midnight) instead of relighting; block light is tinted orange, sky light white in daytime; Overworld brightness at minimum setting ≈ 98% day, 17% night, 5% darkness — [minecraft.wiki Light](https://minecraft.wiki/w/Light)
- Minecraft caps AO darkening so faces never reach full black — [minecraft.wiki Light](https://minecraft.wiki/w/Light)
- Bevy's PBR fragment path sums the direct contributions of all clustered point lights (`direct_light += light_contrib * shadow`) before the material's output — [PF](https://github.com/bevyengine/bevy/blob/v0.20.0/crates/bevy_pbr/src/render/pbr_functions.wesl)

### Inferences
- Suggested order in the terrain fragment shader: `voxel = max(block × block_tint, sky × sky_factor(t) × sky_tint)` → add dynamic held light → apply a perceptual curve (light levels are linear steps; a gamma-ish curve keeps level 1-3 visible) → multiply by AO (with a floor) → quantize to toon bands → multiply albedo. Quantizing after AO keeps AO from creating extra band steps on flat walls; quantizing before AO (AO as a separate soft multiplier) keeps the original "softened AO" look. Either is a style choice.
- With 4-bit light levels and per-block decrement, the light field is already stepped; with smooth lighting (vertex or trilinear) it becomes continuous, and toon bands re-introduce contours at fixed thresholds. Band thresholds that align with integer light levels avoid shimmering contours that move with the camera (inference).
- Day/night with the sun as a Bevy `DirectionalLight`: in caves, the directional light must still be masked by sky light (the sun lights underground faces otherwise, since terrain shadows from a cascaded map may not cover all depth). Multiplying the directional term by the sky channel (or `sky > 0`) is a standard cheap fix (inference).
- Per-vertex vs texture interact with AO identically: vertex light shares AO's corner-quad-flip issue; texture light is sampled per fragment and is independent of the triangle split.

### Gaps
- No primary-source formula for Minecraft's brightness curve (charts only).
- No reference implementation of voxel light + toon bands in Bevy found.

## Q5. Bevy community crates / examples for voxel lighting (Bevy 0.20 compatibility)

### Takeaway
`bevy_voxel_world` 0.20.0 (published 2026-12-04) depends on `bevy ^0.20` and has an opt-in `light_propagation` feature (sky light + emissive voxel light computed in chunk tasks); it is the only verified Bevy-0.20-compatible voxel crate with lighting found. Other lighting crates are engine-agnostic (`voxel-light`) or target old Bevy versions.

### Cited Findings
- crates.io API: `bevy_voxel_world` max version 0.20.0, updated 2026-12-04, dependency `bevy ^0.20` — [crates.io bevy_voxel_world](https://crates.io/crates/bevy_voxel_world)
- `bevy_voxel_world` README: opt-in `light_propagation()` returning `Some(LightPropagation::default())`; "Sky light falls straight down from open sky and then spreads sideways under overhangs"; "Voxel light spreads out from emissive voxels"; computed in chunk tasks ("slightly slower" chunk computation); custom material via `.with_material(...)`; meshes generated on multiple threads; no mention of `ExtendedMaterial` or how light reaches the mesh (per-vertex not stated) — [bevy_voxel_world README on docs.rs](https://docs.rs/crate/bevy_voxel_world/latest/source/README.md). **Conflict**: the README's compatibility table maps Bevy 0.20 to `^0.18.0`, while crates.io shows 0.20.0 depending on `bevy ^0.20`; the table may be stale — verify before use.
- `voxel-light` 0.1.0 (2026-05-05): engine-agnostic BFS flood fill, two-phase removal then re-propagation from surviving sources, sky light from the top at 15 downward without decay, horizontal decay 1/block; works over any storage implementing one trait; no Bevy dependency — [docs.rs voxel-light](https://docs.rs/crate/voxel-light/0.1.0), [crates.io API](https://crates.io/crates/voxel-light)
- `bevy_meshem` 0.4.0 depends on `bevy ^0.13` (incompatible with 0.20); `block-mesh` 0.2.0 last updated 2022 (no Bevy dependency, meshing only) — [crates.io API](https://crates.io/crates/bevy_meshem)
- Independent algorithm references: the lighting algorithm spec (block and sky light independent, can be computed in parallel) — [dktapps/lighting-algorithm-spec](https://github.com/dktapps/lighting-algorithm-spec) (search snippet only, not fetched)

### Inferences
- Given the project's own mesher, AO and engine/content boundary, these crates are reference material for the propagation algorithm (removal BFS, sky column handling) rather than dependencies; `voxel-light`'s licence and code quality were not reviewed.

### Gaps
- `bevy_voxel_world`'s light shading path (vertex attribute vs texture) and licence were not inspected.
- Whether an official Bevy example for voxel-style lighting exists at the 0.20 tag was not checked exhaustively (the file-tree filter used only matched irradiance volume assets/shaders).
