---
name: voxel-shading
description: Use when touching WGSL/WESL shaders, materials, colours, lighting, the sky, fog or the visual style, or when rendering performance drops because of materials. Covers the ADR 0044 base shading: shade_lit, ShadingLook and ShadingSettings, the terrain ExtendedMaterial and texture array, character materials, fog, no cast shadows (shader packs later).
---

# Voxel shading (the base rendering)

The code lives in `game_client`: `src/shading/` (the shared function, its settings, the held light, the fog), `src/terrain/material.rs` and `terrain.wesl`, `src/character/material.rs`, `skin_material.rs` and their shaders.

Bevy 0.20 replaced its WGSL dialect with **WESL**: copy imports from the `shaders/extended_material` example of the Bevy repository at tag `v0.20.x`, never from memory or an older tutorial.

## 1. The look (ADR 0044)

- **Plain voxel shading, Minecraft's**: `colour = albedo × face × AO × light`. The owner rejected the toon look as a whole on 2026-12-21, and Minecraft has no cast shadows: the base game has **no** cast shadow, light bands, outline, shadow tint, rim light, exposure or tonemapping. Those come back only as player-installed **shader packs** (ROADMAP row "Shader packs"; the removed toon code and `terrain_prepass.wesl` are in git history before ADR 0044's commit). Never add such an effect to the base game: propose it as shader pack content.
- **Face brightness**: top 1.0, north/south 0.8, east/west 0.6, bottom 0.5 (Minecraft's, community-documented). A slanted normal (characters) blends them by its squared components.
- **Light** (ADR 0042): coloured block light (red, green, blue), the sky light and the local held light, smooth per corner, each through Minecraft's level curve `x / (4 − 3x)`, the brighter of sky and blocks per channel, never under `darkness`; the sky's is then multiplied by what the hour makes of it (`SkyNow`). This **is** the game's dynamic light: keep it.
- Blocks are **32×32 textures** painted from a limited palette (skill `voxel-character-art` and the texture rules: soft, clean, Hytale-like painting); tintable textures are light neutral greys coloured by the tint.
- Distance **fog** (`DistanceFog`, `shading/fog.rs`) fitted to the granted view distance: it hides the drawn world's end. Its colour is the sky's in the same direction (`sky_colour`, ADR 0080): the camera's `DistanceFog` gives only the range.
- The **sky** (`shading/sky.rs`, `shading/sky/triangle.rs`): one triangle, a gradient, no texture; the same function as the fog, or far land shows against it.

## 2. The shared function

- `shading/lighting.wesl`, embedded and kept loaded by a resource handle (`ShadingShaderLibrary`; Bevy's `load_shader_library!` forgets the handle, which the `mem_forget` lint refuses). Import it by its embedded path: `import game_client::shading::lighting::{ShadingLook, shade_lit, with_fog};` (a relative import is not registered as a dependency).
- `shade_lit(pbr_input, ao, light, look, frame)`: the albedo (`pbr_input.material.base_color`) times `face_brightness(N)`, `ao_light(ao)` and the light; `light` is the terrain's interpolated vertex light or a character's `MeshTag` light (`character/light.rs`); `frame` what the whole frame shares (`FrameLight`, `shading/frame_light.rs` and `frame_light.wesl`, ADR 0080: the held light, the level and tint of the sky's light, the sky's colours), one storage buffer at binding 111, written in place, its size fixed: a per-frame value goes there, never in a material (a material write re-specializes its entities). The material's emissive adds on top. Each shader ends with `with_fog(pbr_input, color, frame)`, never with Bevy's `main_pass_post_lighting_processing` (tested): Bevy's fog has one colour, and `with_fog` calls it for the rest.
- **Uniform**: `ShadingLook` (`shading/lighting.rs`, `ShaderType` + `Reflect`) at **binding 110** of every lit material (`TerrainExtension::shading`, `CharacterExtension::shading`, `SkinExtension::shading`). Same fields, same order, same size in WGSL and Rust, the binding, the import and the face rule are checked by tests: change both sides together. `ShadingLook::new` clamps every value (no NaN). `sync_materials` (`scene_light/materials.rs`, the step `WritesLook`) writes it when it differs (compare through `Deref`, then `get_mut`: no rebuild, one batch kept).
- A new value: a field in `ShadingSettings` (documented, its default the owner's) and in `ShadingLook` on both sides plus the mirror test, clamped in `ShadingLook::new`. The values are art values, not a `client.ron` section.
- Every lit material returns `false` from `MaterialExtension::enable_prepass` and `enable_shadows` (tested): nothing in the base game reads a prepass, and no light casts shadows.

## 3. The terrain material (ADR 0022 and its amendments)

- `TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>` (`terrain/material.rs`): 100 = the block `texture_2d_array`, 101 = its sampler, 110 = `ShadingLook`, 111 = the frame light, 112 = the tint table, 113 = the far view's drawn mask, 114 = the layers' current images. One instance for every chunk's opaque faces (`ChunkMaterial`), one `AlphaMode::Mask` clone for the cutout faces (`CutoutMaterial`, leaves), one `AlphaMode::Blend` (`TranslucentMaterial`), one for the far view (`FarMaterial`): never a material per chunk.
- Shader `terrain.wesl`, embedded with `embedded_asset!` (`embedded://game_client/terrain/terrain.wesl`): the asset server's default source is the content folder.
- Vertex layout (the packed vertex, `terrain/vertex.rs`, `vertex.wesl`): one `Uint32x3` attribute, 12 bytes: position in sixteenths, AO level, face, `FaceFlags`, texture layer, tint number, light. The normal and the tiling UV are derived from the face (UVs never rotated: faces flagged `RANDOM_ROTATION` are turned per block cell from the world position, sampled with `textureSampleGrad` and turned derivatives); the tint is read by its number from the `BlockTints` table as sRGB bytes, converted with `srgb_to_linear`, applied where `FLAG_TINTED` is set. A new vertex field goes into `TerrainVertex::pack`, `vertex.wesl` and their mirror tests together. A mesh no lamp reaches has 8-byte vertices that lead to the same three words (`terrain/vertex/looks.rs`, `LIGHT_VERTEX`, ADR 0090): a field in word 1 follows by itself, one in word 0 too, one in word 2 has to be carried by it or keep the mesh in full vertices. Never put tint × AO together (the overlay needs them apart).
- Texture array (`block_textures.rs`): layer 0 = missing texture; mips on the CPU in linear light; cutout layers keep mip 0's coverage. Sampler: nearest mag/min, linear mipmap, `Repeat`.
- Forward path only (`fragment_shader`); no deferred renderer.

## 4. Characters

- `CharacterMaterial = ExtendedMaterial<StandardMaterial, CharacterExtension>` (glTF items, equipment) and the players' `SkinMaterial` (ADR 0043): the glTF's `StandardMaterial` plus `ShadingLook` at 110 and the frame light at 111 (the skin also binds its layers, ramps, looks and numbers, 112 to 115, one material per body shape), lit by `shade_lit` with no voxel AO (level 1). Only the forward fragment is ours. **One material per source material, never per player** (`LitMaterials::lit_of`, `CharacterMaterials`, used once held items exist); per-player data goes through the `MeshTag`, never a material per player.

## 5. Performance

- One material per chunk, or different `Handle`s, prevents batching: share the handle.
- Bindless matters when many instances share a pipeline; the terrain has one instance per bucket. An `ExtendedMaterial` is bindless only if base and extension are.
- No prepass, no shadow pass, no outline pass: keep it so in the base game (ADR 0044); measure any new pass with `cargo xtask fly-bench --profile` (skill `debug-running-game`) and give it a budget in `perf/budgets.json`.

## 6. Verification

1. `cargo run -p game --features debug_remote`, then `game/screenshot` from fixed `game/camera` positions (skill `debug-running-game`): terrain, a character, a torch-lit cave or wall, fog.
2. Before/after screenshots, same cameras; the owner judges the look.
3. `cargo nextest run --workspace -E 'test(shader_tests)'` compiles every shader with the game's own pipelines on wgpu's noop device, without a graphics card (`cargo check` does not see them). What a driver makes of it shows in the client logs: `cargo xtask long-tests gpu`, or the game.
4. `cargo clippy -p game_client --all-targets -- -D warnings` (and with `debug_remote`).

## Pitfalls

- Pre-WESL imports copied from a tutorial: error when the shader loads.
- Calling `apply_pbr_lighting` or sampling a shadow map in a lit shader: the terrain and characters drift apart, and it brings back what ADR 0044 removed (tested).
- A shared WESL module imported by a relative path, or never loaded: "unresolved import" at runtime.
- Colour passed per material rather than per vertex, table or palette: draw calls explode.
- Tonemapping or exposure on the camera: the albedo no longer reaches the screen as painted.
