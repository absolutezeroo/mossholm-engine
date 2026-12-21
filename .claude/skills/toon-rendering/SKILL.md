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

- `TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>` (`crates/game_client/src/terrain/material.rs`): binding 100 = the block `texture_2d_array`, 101 = its sampler, 110 = `ToonLook` (section 3). One instance for all chunks (`ChunkMaterial`). Toon work goes **into this extension, its shader and the shared lighting module**, never into a second terrain material.
- Shader `crates/game_client/src/terrain/terrain.wesl`, embedded with `embedded_asset!` (path `embedded://game_client/terrain/terrain.wesl`): the asset server's default source is the content folder, so a shader path without `embedded://` would be looked up in the packs.
- Vertex layout (the packed vertex, ADR 0022 amendment of 2026-12-21, `terrain/vertex.rs` and `vertex.wesl`): one `Uint32x3` attribute, 12 bytes, unpacked by the terrain's own vertex shaders (main pass in `terrain.wesl`, prepass and shadow in `terrain_prepass.wesl`): position in sixteenths, AO level, face, `FaceFlags`, texture layer, block id, light. The normal and the tiling UV are derived from the face (UVs never rotated: faces flagged `RANDOM_ROTATION` are turned per block cell in `terrain.wesl` from the world position, sampled with `textureSampleGrad` and turned derivatives, ADR 0022 amendment of 2026-12-09); layer and flags reach the fragment as flat `u32`s; the tint is read by block id from the `BlockTints` table (binding 112) as sRGB bytes, converted to linear in `terrain.wesl` (`srgb_to_linear`: 8-bit linear would band dark tints) and applied only where `FLAG_TINTED` is set; the AO level `ao / 3` is turned into a light factor by `toon_shade`'s AO curve (`mix(ao_min, 1, a^ao_exponent)`), multiplied into the albedo. Every chunk uses this one layout (mixed layouts break batching); a new vertex field goes into `TerrainVertex::pack`, `vertex.wesl` and their mirror tests together. Never put tint × AO together again (ADR 0019 amendment): the overlay (grass side) needs them apart.
- Texture array (`terrain/textures.rs`): layers = the textures blocks use, sorted, layer 0 = missing texture; mips built on the CPU in linear light (Bevy's GPU mip generator refuses `Rgba8UnormSrgb`); explicit `D2Array` view (a single layer would otherwise be a plain 2D view). Sampler: nearest mag/min, linear mipmap, `Repeat`. Anisotropy requires all filters linear (wgpu): if distant ground shimmers or blurs, the next step is linear + anisotropy + an `fwidth` texel-snap in the shader, as a client setting.
- Only the forward path is written (`fragment_shader`); the client does not use the deferred renderer. Using it would need `deferred_fragment_shader` and the `PREPASS_PIPELINE` branch of the Bevy example.
- Shadows and prepasses use Bevy's default prepass shader: fine while terrain is opaque. Cutout leaves (stage D) need a prepass fragment that samples the array and discards.

## 3. The toon lighting today (step P7)

The code is in `crates/game_client/src/toon/` (`toon.rs`: `ToonSettings`, whose `Default` is the owner's look, and `OutlineSettings`).

- **One lighting function for every lit material** (terrain, characters): `toon/lighting.wesl`, embedded and kept loaded by a resource handle (`ToonShaderLibrary`; Bevy's `load_shader_library!` forgets the handle, which the `mem_forget` lint refuses). Its import path is the embedded path: `import game_client::toon::lighting::{ToonLook, toon_shade};` (bevy_shader 0.20.1 `Shader::from_wesl`; a relative `super::` import would not be registered as a dependency). Forward fragments only (it reads the view's lights and shadow maps, not bound in the prepass): in a shader with a prepass branch, guard the import and the binding with `@if(!PREPASS_PIPELINE)` (as the removed `grass.wesl` did, git history up to 81627d3).
- `toon_shade(pbr_input, ao, look)`: AO curve on the albedo, then the toon model: per directional light, `max(N·L, 0) × shadow` (Bevy's `shadows::fetch_directional_shadow`, cascades included) quantized by `toon_band` into `bands` levels between `shadow_threshold` and `light_threshold`, edges blended over `band_softness`; shadow band = ambient × `shadow_tint` on an albedo resaturated by `shadow_saturation`; each band up adds the sun (`light.color / π` × `light_tint`, exposure applied: Bevy's units, so the brightness matches PBR); rim `smoothstep(1 - rim_width, 1, 1 - N·V) × rim_strength` on the lit side; no specular, no environment light. Fog and tonemapping stay `main_pass_post_lighting_processing`, called by each shader with its own `pbr_input`.
- `toon_shade_lit(pbr_input, ao, light, look, held)` (ADR 0042), what every material calls: `toon_shade` scaled by the sky light's curve (never below `darkness`), the albedo lit in each block light channel's colour (`block_light`), the brighter per channel; `light` is the terrain's interpolated vertex light, or a character's `MeshTag` (`character/light.rs`, low 16 bits); `held` is the local held light (`toon/held_light.rs`, a 32-byte storage buffer at binding 111 written in place: never put a per-frame value in a material, writing a material re-specializes its entities).
- **Uniform**: `ToonLook` (`toon/lighting.rs`, `ShaderType` + `Reflect`) at **binding 110** of every material that calls `toon_shade` (`TerrainExtension::toon`, `CharacterExtension::toon`). Same fields, same order, same size in WGSL and Rust, the binding and the import are checked by tests: change both sides together. `ToonLook::new` clamps every value (no NaN, no zero divisor). `lighting::sync_materials` writes it when it differs (compare through `Deref`, then `get_mut`: no material rebuild, one batch kept).
- **One look, no presets**: the owner picked `soft_bands` with outlines on (2026-12-09); on 2026-12-20 the other look-dev presets (`pbr`, `cel_hard`, `painterly`), F3+T, `client.ron`'s `toon.preset` and the shader's PBR mode were removed, so there is one look to keep right. Its values are `ToonSettings::default` (`toon.rs`); only the outlines stay switchable (F3+O, `client.ron`'s `toon.outlines`, `game/toon {outlines?}` with `debug_remote`). Never bring back a choice of look without the owner asking. Brightness reference in the module doc: a `light_tint` of about 0.8 keeps a lit top face as bright as PBR.
- A new tunable: field in `ToonSettings` (documented) with its value in `ToonSettings::default`, `ToonLook` field on both sides plus the mirror test, clamped in `ToonLook::new`.
- **Characters** (`character/material.rs`, `character/character.wesl`): `CharacterMaterial = ExtendedMaterial<StandardMaterial, CharacterExtension>`, the glTF loader's `StandardMaterial` (base colour texture with its NEAREST sampler, alpha mode, culling) plus `ToonLook` at binding 110, lit by `toon_shade`. Only the forward fragment is replaced: the vertex stage (skinning) and the prepass stay `StandardMaterial`'s, whose normal prepass writes alpha 1, so characters keep their outline. **One material per source material, never per player**: `ToonMaterials::toon_of` builds it once and caches it in `CharacterMaterials` by the source's `AssetId` (the count follows the part catalogue; draws batch). Anything attached to a bone later (held items, equipment) goes through `toon_of` too; per-player colour will come through a `MeshTag` and a palette row, never a material per player. `lighting::sync_materials` writes their `ToonLook` with the terrain's.

## 4. Outlines

- **Terrain and characters**: a full-screen post-process (`toon/outline.rs`, `toon/outline/render.rs`, `toon/outline.wesl`), patterned on Bevy 0.20.1's `bevy_post_process` motion blur (prepass textures, multisampled or not) and the `custom_post_processing` example: a render system in `Core3d`, `Core3dSystems::PostProcess`, `.before(tonemapping)`, using `ViewTarget::post_process_write` (call it only once the pass will run: it flips the main texture). Bevy 0.20's `FullscreenMaterial` binds only the screen and a uniform, not the prepass textures, hence our own pipeline. There is no built-in outline post-process in Bevy 0.20.1.
- `sync_outline` inserts `OutlineUniform` + `DepthPrepass` + `NormalPrepass` on the `ToonView` camera (the player's) only while `ToonSettings::outline.enabled`, and removes the three otherwise (the prepass costs a second vertex pass of every opaque and cutout mesh). The prepass textures have the camera's MSAA sample count: the pipeline is specialized on it (`MULTISAMPLED`, sample 0 read) and on the target format; depth binds as an unfilterable float texture.
- Detection: silhouettes from the **second difference of the reverse-Z depth** (Bevy's infinite reverse-Z depth `near / z` is affine across a plane, so a ground seen at a grazing angle gives no false line), relative to the pixel's depth (`depth_threshold` = how much farther the background must be); creases from the normal prepass (`normal_threshold`, a cosine); lines on the near pixel only; faded by view depth (`near / depth`) between `fade_start` and `fade_end`, inside the fog.
- Exclusion: the sky (depth 0) and any pixel whose **normal prepass alpha is 0**. A cutout or decoration shader that should not be outlined (dense foliage: every blade would get a dark rim) writes alpha 0 in its prepass.
- A cutout material needs its own prepass entry points (`PREPASS_PIPELINE` in its shader; the removed grass had them, git history up to 81627d3), otherwise the depth and normal prepasses see solid quads.
- Later: `bevy_mod_outline` for a selection highlight (vertex extrusion or jump flood) if the post-process lines are not enough.

## 5. Performance

- Bindless matters when many material **instances** share a pipeline (characters, props). Terrain has one non-bindless instance, so its draws already share one bind group. Unverified older claim, re-check in the 0.20 sources before relying on it: GPU-driven rendering (multi-draw indirect, GPU culling) needs a `#[bindless]` material. The 0.20 `AsBindGroup` macro does allow texture-only bindless materials on Metal (`research_notes/Block system/block_textures_models.md`, Q1). Always also test the non-GPU-driven path (Metal, WebGPU).
- An `ExtendedMaterial` is bindless only if base **and** extension are (`bevy_render` `combined_bind_group.rs`); a bindless extension must index its textures through the bindless arrays in the shader.
- One material per chunk, or different `Handle`s, prevents batching: you need a shared handle.
- Two-phase occlusion culling (`DepthPrepass` + `OcclusionCulling`) is experimental. Measure before enabling it (`performance-profiling` skill).
- Prepasses cost a little. Measure the cost of the outline post-process at 1080p and 1440p.

## 6. Verification

1. `cargo run -p game --features debug_remote`, then (with outlines on and off through `game/toon {"outlines": …}` if they matter) wait two frames, `game/screenshot` from the same `game/camera` positions (skill `debug-running-game`). The scene must show terrain, a character, cast shadow and fog.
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
- Calling `apply_pbr_lighting` directly in a terrain, plant or character shader: they drift apart; always `toon_shade` (tested).
- A shared WESL module imported with a relative path, or never loaded: "unresolved import" at runtime.
- Outlines on dense foliage: every blade gets a dark rim. Mark it with alpha 0 in its prepass.
