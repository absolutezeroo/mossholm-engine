---
name: toon-rendering
description: Covers setting up and modifying the cartoon rendering of the Bevy 0.20 client. Includes the toon material as an ExtendedMaterial on StandardMaterial (quantized light bands, tinted shadow, rim light, softened AO), the block texture array and terrain vertex layout, outlines (depth/normal post-process for terrain, bevy_mod_outline for characters and objects), colored fog, the single shared terrain material for GPU batching, and visual verification. Use when touching WGSL/WESL shaders, materials, colors, outlines, the sky, fog, lighting or the visual style, or when rendering performance drops because of materials.
---

# Cartoon (toon) rendering

The code lives in `game_client`. The dedicated toon crates are all outdated (bevy_toon_shader: 2023; bevy_toon_material: Bevy 0.15). We write our own material based on Bevy's official **Extended Material** example, **at version 0.20**.

Bevy 0.20 replaced its custom WGSL dialect with **WESL**: shader imports from older tutorials no longer compile. Copy the imports from the `shaders/extended_material` example of the Bevy repository at tag `v0.20.x`, never from memory.

## 1. Art direction (target)

1. Blocks are **32×32 textures** (one texel = 1/32 block, the characters' grid) painted from a **limited palette** of hue-shifted ramps, large readable clusters, low internal contrast (the toon bands add the shading). Tintable textures (grass top, leaves, water) are light neutral greys coloured by the tint.
2. Light in **2 or 3 bands** (quantized N·L with edges softened by `smoothstep`). Shadow is tinted cool (blue/purple), never black.
3. Voxel **AO** kept but remapped to a soft curve (see the AO section of the `voxel-chunk-work` skill).
4. **Outlines**:
   - terrain: edge-detection post-process on the depth and normal prepasses. Vertex extrusion renders badly on greedy quads with hard normals;
   - characters, objects and selection highlight: `bevy_mod_outline` 0.14 (vertex extrusion or jump flood).
5. Colored **fog** (`DistanceFog`) and gradient sky: they serve the style and hide the view-distance and LOD limit.

## 2. The terrain material today (ADR 0022 and its amendment)

- `TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>` (`crates/game_client/src/terrain/material.rs`): binding 100 = the block `texture_2d_array`, 101 = its sampler. One instance for all chunks (`ChunkMaterial`). The future `ToonExt` work goes **into this extension and its shader**, not into a second terrain material.
- Shader `crates/game_client/src/terrain/terrain.wesl`, embedded with `embedded_asset!` (path `embedded://game_client/terrain/terrain.wesl`): the asset server's default source is the content folder, so a shader path without `embedded://` would be looked up in the packs.
- Vertex layout (no custom vertex shader): `UV_0` tiling UVs in blocks, never rotated (faces flagged `RANDOM_ROTATION` are turned per block cell in `terrain.wesl` from the world position, sampled with `textureSampleGrad` and turned derivatives: ADR 0022, amendment of 2026-12-09); `UV_1` = (texture layer, `FaceFlags`) as floats, `round()` before `u32()` because `uv_b` is interpolated; `COLOR` is `Unorm8x4` (P6, 24-byte vertices): `COLOR.rgb` = tint as sRGB bytes, converted to linear in `terrain.wesl` (`srgb_to_linear`: 8-bit linear would band dark tints) and applied only where `FLAG_TINTED` is set; `COLOR.a` = `ao / 3`, turned into the light factor `0.55 + 0.45 × a` in the shader, multiplied into the albedo. Positions and UVs are `Float16` (exact: integers up to 2048), normals `Snorm8x4`; every chunk uses this one layout (mixed layouts break batching). Never put tint × AO together in `COLOR` again (ADR 0019 amendment): the overlay (grass side) needs them apart.
- Texture array (`terrain/textures.rs`): layers = the textures blocks use, sorted, layer 0 = missing texture; mips built on the CPU in linear light (Bevy's GPU mip generator refuses `Rgba8UnormSrgb`); explicit `D2Array` view (a single layer would otherwise be a plain 2D view). Sampler: nearest mag/min, linear mipmap, `Repeat`. Anisotropy requires all filters linear (wgpu): if distant ground shimmers or blurs, the next step is linear + anisotropy + an `fwidth` texel-snap in the shader, as a client setting.
- Only the forward path is written (`fragment_shader`); the client does not use the deferred renderer. Using it would need `deferred_fragment_shader` and the `PREPASS_PIPELINE` branch of the Bevy example.
- Shadows and prepasses use Bevy's default prepass shader: fine while terrain is opaque. Cutout leaves (stage D) need a prepass fragment that samples the array and discards.

## 3. Procedure: create or modify the toon material

1. Define the extension:
   ```rust
   #[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
   #[bindless] // required to benefit from GPU-driven rendering (check the syntax in 0.20)
   pub struct ToonExt {
       #[uniform(100)] pub bands: u32,          // 2 or 3
       #[uniform(100)] pub shadow_tint: LinearRgba,
       #[uniform(100)] pub rim_strength: f32,
   }
   impl MaterialExtension for ToonExt {
       fn fragment_shader() -> ShaderRef { "shaders/toon.wesl".into() } // extension as in the 0.20 example
   }
   pub type ToonMaterial = ExtendedMaterial<StandardMaterial, ToonExt>;
   ```
   The binding numbers (`100`) and the exact shape of the attributes come from the 0.20 example.
2. Fragment shader: take the skeleton of the example, which computes the PBR input, then:
   - compute `ndl = dot(N, L)` for the main light;
   - quantize with `floor(ndl * bands) / bands`, softened by `smoothstep` over a narrow band;
   - blend toward `shadow_tint` in the dark bands;
   - add the rim: `pow(1 - dot(N, V), k) * rim_strength`, on the lit side only;
   - multiply by the remapped AO factor (vertex attribute).
   - A sketch is in `references/toon-shader-sketch.md`.
3. Register the plugin: `MaterialPlugin::<ToonMaterial>::default()`.
4. Use **a single** material handle for all chunks (shared resource): for terrain, extend `TerrainExtension` (section 2). The albedo comes from the texture array and the vertex tint. No per-chunk material.
5. For MagicaVoxel characters or objects: `bevy_vox_scene` 0.24. Replace their materials with the toon one, or apply the same palette to them.

## 4. Outlines

- **Terrain**: enable `DepthPrepass` and `NormalPrepass` on the camera. The post-process (render node or full-screen effect, following the 0.20 `post_processing` example) compares depth and normal with neighboring pixels and draws a dark tinted line.
  - Parameters: thickness in pixels, depth thresholds (relative to distance) and normal thresholds.
  - Fade the outline into the fog in the distance.
- **Entities**: `bevy_mod_outline`, with precomputed outline normals for meshes with hard edges (see its examples).
- Check whether Bevy 0.20 now has a built-in outline post-process (not confirmed by the research) before writing your own.

## 5. Performance

- Bindless matters when many material **instances** share a pipeline (characters, props). Terrain has one non-bindless instance, so its draws already share one bind group. Unverified older claim, re-check in the 0.20 sources before relying on it: GPU-driven rendering (multi-draw indirect, GPU culling) needs a `#[bindless]` material. The 0.20 `AsBindGroup` macro does allow texture-only bindless materials on Metal (`research_notes/Block system/block_textures_models.md`, Q1). Always also test the non-GPU-driven path (Metal, WebGPU).
- An `ExtendedMaterial` is bindless only if base **and** extension are (`bevy_render` `combined_bind_group.rs`); a bindless extension must index its textures through the bindless arrays in the shader.
- One material per chunk, or different `Handle`s, prevents batching: you need a shared handle.
- Two-phase occlusion culling (`DepthPrepass` + `OcclusionCulling`) is experimental. Measure before enabling it (`performance-profiling` skill).
- Prepasses cost a little. Measure the cost of the outline post-process at 1080p and 1440p.

## 6. Verification

1. `cargo run -p game_client --features dev`, then load the showcase scene (for example a command or a `ToonShowcase` state) that shows terrain, water, character, shadow and fog.
2. Before/after screenshot in the PR, same camera position and same time of day.
3. Check at least: a face in shadow (cool tint, not black), a chunk edge (no AO seam or doubled outline), the distance (the outline fades into the fog), an object selection (`bevy_mod_outline` outline).
4. Shader compilation errors show up **at runtime** in the client logs: run it and read the logs, `cargo check` does not see them.
5. `cargo clippy -p game_client --all-targets -- -D warnings`.

## Pitfalls

- Pre-WESL shader imports copied from a tutorial: error when the shader loads.
- Black shadow and strong AO: the rendering tips toward "realistic".
- Extrusion outline on greedy terrain: holes and artifacts at corners.
- Color passed per material rather than per vertex or palette: explosion in the number of draw calls.
- Forgetting macOS: no MDI or GPU culling, which gives a different performance profile.
- Band or threshold values hard-coded in the shader: pass them as uniforms so they can be tuned in game.
