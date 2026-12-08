// Terrain fragment shader (ADR 0022): the block texture array on top of Bevy's
// StandardMaterial lighting and fog. Skeleton: Bevy 0.20.1 `assets/shaders/extended_material.wesl`
// (forward path only: the client does not use the deferred renderer).
//
// Vertex data (`game_client::terrain::chunks::to_bevy_mesh`):
// - `uv`: tiling coordinates in blocks (UV_0), wrapped by the `Repeat` sampler;
// - `uv_b`: (texture layer, face flags) as floats (UV_1), constant over a quad; interpolated,
//   so rounded before use;
// - `color`: rgb = tint (linear), a = ambient occlusion light factor.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var block_sampler: sampler;

// `game_voxel::FaceFlags::TINTED`.
const FLAG_TINTED: u32 = 1u;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let layer = u32(round(in.uv_b.x));
    let flags = u32(round(in.uv_b.y));
    var albedo = textureSample(block_textures, block_sampler, in.uv, layer);
    if (flags & FLAG_TINTED) != 0u {
        albedo = vec4(albedo.rgb * in.color.rgb, albedo.a);
    }
    // Ambient occlusion darkens the albedo, as the flat vertex colours did before textures.
    albedo = vec4(albedo.rgb * in.color.a, albedo.a);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        albedo,
    );

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    // Fog, and tonemapping when the camera is not HDR.
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
