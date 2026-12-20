// Terrain fragment shader (ADR 0022): the block texture array, lit by the toon lighting
// shared with the characters (`game_client::toon::lighting`, step P7) and Bevy's fog. Skeleton:
// Bevy 0.20.1 `assets/shaders/extended_material.wesl` (forward path only: the client does not
// use the deferred renderer).
//
// Vertex data (`game_client::terrain::chunks::to_bevy_mesh`, 24 bytes per vertex since step
// P6, 28 with ADR 0042's light; the vertex shader below widens every attribute to f32, so this
// shader sees plain floats):
// - `uv`: tiling coordinates in blocks (UV_0), wrapped by the `Repeat` sampler, never rotated
//   by the mesher (image right x image down, `FACES` in `game_voxel/src/mesher.rs`);
// - `uv_b`: (texture layer, face flags) as floats (UV_1), constant over a quad; interpolated,
//   so rounded before use; an overlaid layer (flag `OVERLAY`) carries its overlay's mask in
//   alpha;
// - `color`: rgb = tint as sRGB (Unorm8, converted to linear light here), a = ambient
//   occlusion level, 0 (fully occluded) to 1 (open), turned into light by `toon_shade`'s AO
//   curve (`ToonSettings::ao_min`, `ao_exponent`).

import bevy_pbr::render::{
    mesh_functions,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
};
import bevy_render::color_operations::srgb_to_linear;
import game_client::toon::lighting::{HeldLight, ToonLook, toon_shade_lit};
import game_client::terrain::block_uv::{FLAG_OVERLAY, FLAG_TINTED, face_turns, turn};

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var block_sampler: sampler;
// `game_client::toon::lighting::ToonLook`, at `TOON_LOOK_BINDING` (checked by a test there).
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> toon_look: ToonLook;

// `game_client::toon::held_light::HeldLight`, at `HELD_LIGHT_BINDING` (checked by a test).
@group(constants::MATERIAL_BIND_GROUP) @binding(111)
var<storage, read> held_light: HeldLight;

// The terrain's vertex input (ADR 0042): Bevy's locations (`forward_io::Vertex`) for what a
// chunk mesh carries (`game_client::terrain::chunks`: no tangents, no skinning, no morphs),
// and the light past them at `chunks::LIGHT_LOCATION` (8, checked by a test).
struct TerrainVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) uv_b: vec2<f32>,
    @location(5) color: vec4<f32>,
    @location(8) light: vec4<f32>,
};

// What the fragment receives: the `VertexOutput` fields a chunk uses, at Bevy's locations, and
// the light, interpolated (smooth light).
struct TerrainVaryings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) uv_b: vec2<f32>,
    @location(5) color: vec4<f32>,
    @location(6) @interpolate(flat) instance_index: u32,
    @location(8) light: vec4<f32>,
};

// Bevy 0.20.1's mesh vertex shader (`bevy_pbr` `render/mesh.wesl`) for a chunk mesh, plus the
// light.
@vertex
fn vertex(vertex: TerrainVertex) -> TerrainVaryings {
    var out: TerrainVaryings;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex.instance_index,
    );
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    out.position = position_world_to_clip(out.world_position.xyz);
    out.uv = vertex.uv;
    out.uv_b = vertex.uv_b;
    out.color = vertex.color;
    out.instance_index = vertex.instance_index;
    out.light = vertex.light;
    return out;
}

// Bevy's `VertexOutput` from the terrain's, for `pbr_input_from_standard_material`: each
// field the pipeline's shader defs give it.
fn bevy_varyings(varyings: TerrainVaryings) -> VertexOutput {
    var out: VertexOutput;
    out.position = varyings.position;
    out.world_position = varyings.world_position;
    out.world_normal = varyings.world_normal;
    @if(VERTEX_UVS_A)
    out.uv = varyings.uv;
    @if(VERTEX_UVS_B)
    out.uv_b = varyings.uv_b;
    @if(VERTEX_COLORS)
    out.color = varyings.color;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = varyings.instance_index;
    return out;
}

@fragment
fn fragment(
    varyings: TerrainVaryings,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let in = bevy_varyings(varyings);
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let layer = u32(round(in.uv_b.x));
    let flags = u32(round(in.uv_b.y));

    // Derivatives of the continuous tiling UV, in uniform control flow as `dpdx` requires.
    // The turned UV below jumps at block edges (and in the helper lanes past a quad's edge),
    // so implicit derivatives would pick a far too coarse mip there: sample with these
    // instead, turned like the UV, which selects the same mip as the unturned texture.
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);

    // Rotation: turn the texture inside its block cell by the face's fixed quarter turns (an
    // oriented block, `FLAG_TURNS_SHIFT`) plus, with `FLAG_RANDOM_ROTATION`, the block's
    // random ones. A face with no turn keeps its UV (`turns` = 0 turns nothing).
    let in_block = fract(in.uv);
    let turns = face_turns(in.world_position.xyz, in.world_normal, in_block, flags);
    let rotating = turns != 0u;
    let uv = select(in.uv, turn(in_block - 0.5, turns) + 0.5, rotating);

    var albedo = textureSampleGrad(
        block_textures,
        block_sampler,
        uv,
        layer,
        turn(ddx, turns),
        turn(ddy, turns),
    );
    // The tint arrives as its exact sRGB bytes: Bevy's conversion, the formula of
    // `Color::to_linear` that the client applied on the CPU before P6.
    let tint = srgb_to_linear(in.color.rgb);
    if (flags & FLAG_OVERLAY) != 0u {
        // Mask 1 on the overlay (tinted), 0 on the base (untinted), fractional in the mips.
        albedo = vec4(albedo.rgb * mix(vec3(1.0), tint, albedo.a), 1.0);
    } else if (flags & FLAG_TINTED) != 0u {
        albedo = vec4(albedo.rgb * tint, albedo.a);
    }
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        albedo,
    );

    var out: FragmentOutput;
    // The AO level (`color.a`) darkens the albedo inside `toon_shade`, with the preset's curve;
    // the voxel light (ADR 0042) decides how much of the sun and ambient, and of the blocks'
    // own light, reaches the surface.
    out.color = toon_shade_lit(pbr_input, in.color.a, varyings.light, toon_look, held_light);
    // Fog, and tonemapping when the camera is not HDR.
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
