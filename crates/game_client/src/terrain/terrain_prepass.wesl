// Terrain prepass (ADR 0022 stage D, amendment of 2026-12-20; the vertex stage since the packed
// vertex, amendment of 2026-12-21): the depth and normal prepass and the shadow pass of both
// terrain materials, in place of Bevy's (`bevy_pbr` 0.20.1 `prepass/prepass.wesl`, which reads
// Bevy's own attributes, and `render/pbr_prepass.wesl`, which samples `StandardMaterial`'s base
// colour texture, not the block texture array). The vertex stage unpacks the terrain vertex
// (`vertex.wesl`) and does what Bevy's does for a static mesh: the world and clip positions,
// the depth clamp of orthographic shadow views, the world normal.
//
// - Opaque terrain (no `MAY_DISCARD`): Bevy runs a fragment only for the normal prepass (the
//   toon outlines); it writes the face's normal, alpha 1, as Bevy's does.
// - Cutout terrain (`AlphaMode::Mask`, `MAY_DISCARD`: leaves): a texel past the cutoff is a
//   hole, discarded here as the main pass discards it, so the depth holds only the leaves'
//   solid texels; the texture is turned as the main pass turns it (`block_uv.wesl`), in the
//   shadow pass too (the packed vertex always carries its face). The normal it writes has
//   alpha 0: the outline pass draws no line inside the leaves (every hole would be an edge).

import bevy_pbr::prepass::io::FragmentOutput;
import bevy_pbr::render::{mesh_functions, view_transformations::position_world_to_clip};
import game_client::terrain::block_uv::{face_turns, turn};
import game_client::terrain::vertex::unpack_vertex;

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var block_sampler: sampler;

// `material::CUTOUT_ALPHA_CUTOFF`, the cutout material's `AlphaMode::Mask` (checked by a test).
const ALPHA_CUTOFF: f32 = 0.5;

// The packed vertex at `vertex::TERRAIN_VERTEX_LOCATION` (0).
struct PrepassVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) packed: vec3<u32>,
};

// What the prepass fragment receives.
struct PrepassVaryings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) layer_flags: vec2<u32>,
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    @location(4) unclipped_depth: f32,
};

@vertex
fn vertex(vertex: PrepassVertex) -> PrepassVaryings {
    var out: PrepassVaryings;
    let data = unpack_vertex(vertex.packed);
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(data.position, 1.0),
    );
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        // Clamp depth to avoid clipping (Bevy's prepass vertex).
        out.position.z = min(out.position.z, 1.0);
    }
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        data.normal,
        vertex.instance_index,
    );
    out.uv = data.uv;
    out.layer_flags = vec2<u32>(data.layer, data.flags);
    return out;
}

// Discards the fragment where the cutout texture has a hole.
fn discard_holes(in: PrepassVaryings) {
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    let layer = in.layer_flags.x;
    let flags = in.layer_flags.y;
    let in_block = fract(in.uv);
    let turns = face_turns(in.world_position.xyz, in.world_normal, in_block, flags);
    let uv = select(in.uv, turn(in_block - 0.5, turns) + 0.5, turns != 0u);
    let alpha = textureSampleGrad(
        block_textures,
        block_sampler,
        uv,
        layer,
        turn(ddx, turns),
        turn(ddy, turns),
    ).a;
    if alpha < ALPHA_CUTOFF {
        discard;
    }
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: PrepassVaryings) -> FragmentOutput {
    @if(MAY_DISCARD)
    discard_holes(in);
    var out: FragmentOutput;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    // Alpha 0 on cutout faces: no outline inside the leaves.
    var outlined = 1.0;
    @if(MAY_DISCARD)
    outlined = 0.0;
    @if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), outlined);
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: PrepassVaryings) {
    @if(MAY_DISCARD)
    discard_holes(in);
}
