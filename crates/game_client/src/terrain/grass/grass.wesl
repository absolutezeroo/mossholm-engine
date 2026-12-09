// Grass card shader (look-dev spike G0, `game_client::terrain::grass`): sprite cards on grass
// blocks, drawn with `GrassMaterial` (Bevy's StandardMaterial extended with the block texture
// array and `GrassLook`), alpha cutout, both faces.
//
// One file holds the main pass and the prepass entry points, chosen by Bevy's
// `PREPASS_PIPELINE` shader def (the pattern of bevy_pbr 0.20.1 `render/pbr.wesl`), so both
// vertex stages place the cards with the same `card_world_position`: the depth prepass sees
// the cards the main pass draws. Step G2 adds the wind there, once for both.
//
// Vertex data (`game_client::terrain::grass::cards::Cards::into_mesh`):
// - `position`: card corner, relative to the chunk (the entity's transform places the chunk);
// - `normal`: up (0, 1, 0): cards are lit like the ground they stand on, whatever their yaw;
// - `uv`: sprite coordinates, spanning only the sprite's opaque texels;
// - `uv_b`: (height on the card: 0 at the root, 1 at the tip; layer of the texture array);
// - `color`: rgb = tint of the block under the card (linear), a = 1.

import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io as prepass_io,
    render::{pbr_bindings, pbr_prepass_functions},
};
@else
import bevy_pbr::render::{
    forward_io,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var block_sampler: sampler;

// `game_client::terrain::grass::material::GrassLook` (same fields, same order: checked by a
// test there).
struct GrassLook {
    // Brightness factor of the sprite at the root and at the tip.
    root_value: f32,
    tip_value: f32,
    // Warm shift of the tip (more red, less blue).
    tip_warmth: f32,
    // Relative strength and cell size (blocks) of the colour noise.
    noise_strength: f32,
    noise_scale: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var<uniform> grass_look: GrassLook;

// World position of a card corner. Shared by the main pass and the prepass, so their depths
// always agree.
fn card_world_position(world_from_local: mat4x4<f32>, position: vec3<f32>) -> vec4<f32> {
    return mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(position, 1.0));
}

// The sprite texel at `uv`, layer `uv_b.y` (a float, constant over a card, so rounded).
fn sprite_texel(uv: vec2<f32>, uv_b: vec2<f32>) -> vec4<f32> {
    return textureSample(block_textures, block_sampler, uv, u32(round(uv_b.y)));
}

// A value in [0, 1) per integer noise cell: a hash of the cell only (world position, never
// the world seed, so the client learns nothing about the world from it).
fn cell_value(cell: vec2<i32>) -> f32 {
    let p = bitcast<vec2<u32>>(cell);
    var h = (p.x * 0x8da6b343u) ^ (p.y * 0xd8163841u);
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    return f32(h >> 8u) / 16777216.0;
}

// Smooth value noise in [0, 1): cell values blended with a smoothstep curve.
fn value_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let s = f * f * (3.0 - 2.0 * f);
    let c = vec2<i32>(cell);
    let a = cell_value(c);
    let b = cell_value(c + vec2<i32>(1, 0));
    let d = cell_value(c + vec2<i32>(0, 1));
    let e = cell_value(c + vec2<i32>(1, 1));
    return mix(mix(a, b, s.x), mix(d, e, s.x), s.y);
}

@if(!PREPASS_PIPELINE)
@vertex
fn vertex(vertex_in: forward_io::Vertex) -> forward_io::VertexOutput {
    let vertex = forward_io::decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var out: forward_io::VertexOutput;
    out.world_position = card_world_position(world_from_local, vertex.position);
    out.position = position_world_to_clip(out.world_position.xyz);
@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);
    return out;
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(
    in: forward_io::VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> forward_io::FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let texel = sprite_texel(in.uv, in.uv_b);
    let tip = clamp(in.uv_b.x, 0.0, 1.0);
    // Base to tip: the root at the value of the grass top it grows from, lighter and warmer
    // toward the tip.
    let value = mix(grass_look.root_value, grass_look.tip_value, tip);
    let warmth = grass_look.tip_warmth;
    let warm = mix(vec3<f32>(1.0), vec3<f32>(1.0 + warmth, 1.0 + 0.5 * warmth, 1.0 - warmth), tip);
    // Clumps of lighter and darker grass, a few blocks wide.
    let noise = value_noise(in.world_position.xz / grass_look.noise_scale) * 2.0 - 1.0;
    let shade = value * (1.0 + grass_look.noise_strength * noise);
    let albedo = vec4<f32>(texel.rgb * in.color.rgb * warm * shade, texel.a);
    // Cutout: below the material's alpha cutoff the fragment is discarded.
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        albedo,
    );

    var out: forward_io::FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    // Fog, and tonemapping when the camera is not HDR.
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

// Prepass (depth, and normals or motion vectors when a camera asks for them): the same card
// positions, the same cutout.

@if(PREPASS_PIPELINE)
@vertex
fn vertex(vertex_in: prepass_io::Vertex) -> prepass_io::VertexOutput {
    let vertex = prepass_io::decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var out: prepass_io::VertexOutput;
    out.world_position = card_world_position(world_from_local, vertex.position);
    out.position = position_world_to_clip(out.world_position.xyz);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = card_world_position(
        mesh_functions::get_previous_world_from_local(vertex_in.instance_index),
        vertex.position,
    );
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);
    return out;
}

// Discards the fragments the main pass discards (same sprite, same cutoff).
@if(PREPASS_PIPELINE)
fn prepass_cutout(in: prepass_io::VertexOutput) {
    pbr_prepass_functions::prepass_alpha_discard(
        pbr_bindings::material.flags,
        pbr_bindings::material.alpha_cutoff,
        sprite_texel(in.uv, in.uv_b),
    );
}

// With prepass targets (normals, motion vectors).
@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: prepass_io::VertexOutput) -> prepass_io::FragmentOutput {
    prepass_cutout(in);
    var out: prepass_io::FragmentOutput;
@if(NORMAL_PREPASS)
    out.normal = vec4<f32>(in.world_normal * 0.5 + vec3<f32>(0.5), 1.0);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(MOTION_VECTOR_PREPASS)
    out.motion_vector = pbr_prepass_functions::calculate_motion_vector(
        in.world_position,
        in.previous_world_position,
    );
    return out;
}

// Depth only: the fragment stage just discards.
@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: prepass_io::VertexOutput) {
    prepass_cutout(in);
}
