// The vertex stage of what characters are, wear and hold (`character.wesl`, `skin.wesl`): Bevy
// 0.20.1's (`bevy_pbr` `render/mesh.wesl`: skinning, morph targets), but for the body a player sees
// from its own eyes. Its arm is drawn a quarter of a block away: placed from the world's origin, it
// would tremble by whole pixels a few thousand blocks from there, where a number of 32 bits steps by a
// thousandth of a block. That body's meshes and bones are placed from the eyes instead
// (`game_client::character::from_eyes`), and so is what is computed here of them.

import bevy_pbr::render::{
    forward_io::{UncompressedVertex, Vertex, VertexOutput, decompress_vertex},
    mesh_bindings::mesh,
    mesh_functions,
    mesh_types::MESH_FLAGS_NO_FRUSTUM_CULLING_BIT,
    mesh_view_bindings as view_bindings,
    morph::{morph_normal, morph_position, morph_tangent},
    skinning,
    view_transformations::position_world_to_clip,
};

// Of the meshes drawn here, those placed from the eyes, and they alone, are never culled by their
// box: `from_eyes` gives them `NoFrustumCulling`.
fn placed_from_eyes(instance_index: u32) -> bool {
    return (mesh[instance_index].flags & MESH_FLAGS_NO_FRUSTUM_CULLING_BIT) != 0u;
}

// Where `from_eyes`, along the world's axes, is on the screen: the matrix without its last column,
// which holds how far the eyes are from the world's origin.
fn eyes_to_clip(from_eyes: vec3<f32>) -> vec4<f32> {
    let clip_from_world = view_bindings::view.clip_from_world;
    return clip_from_world[0] * from_eyes.x
        + clip_from_world[1] * from_eyes.y
        + clip_from_world[2] * from_eyes.z
        + view_bindings::view.clip_from_view[3];
}

@if(MORPH_TARGETS)
fn morph_vertex(vertex_in: UncompressedVertex, instance_index: u32) -> UncompressedVertex {
    var vertex = vertex_in;
    let first_vertex = mesh[instance_index].first_vertex_index;
    let vertex_index = vertex.index - first_vertex;
    let morph_descriptor_index = mesh[instance_index].morph_descriptor_index;

    let weight_count = bevy_pbr::render::morph::layer_count(morph_descriptor_index);
    for (var i: u32 = 0u; i < weight_count; i ++) {
        let weight = bevy_pbr::render::morph::weight_at(i, morph_descriptor_index);
        if weight == 0.0 {
            continue;
        }
        vertex.position += weight * morph_position(vertex_index, i, morph_descriptor_index);
        @if(VERTEX_NORMALS)
        vertex.normal += weight * morph_normal(vertex_index, i, morph_descriptor_index);
        @if(VERTEX_TANGENTS)
        vertex.tangent += vec4(weight * morph_tangent(vertex_index, i, morph_descriptor_index), 0.0);
    }
    return vertex;
}

@vertex
fn vertex(vertex_no_morph: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let uncompressed_vertex_no_morph = decompress_vertex(vertex_no_morph, vertex_no_morph.instance_index);
@if(MORPH_TARGETS)
    var vertex = morph_vertex(uncompressed_vertex_no_morph, vertex_no_morph.instance_index);
@else
    var vertex = uncompressed_vertex_no_morph;

    let mesh_world_from_local = mesh_functions::get_world_from_local(vertex_no_morph.instance_index);

@if(SKINNED)
    var world_from_local = skinning::skin_model(
        vertex.joint_indices,
        vertex.joint_weights,
        vertex_no_morph.instance_index
    );
@else
    var world_from_local = mesh_world_from_local;

@if(VERTEX_NORMALS && SKINNED)
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
@if(VERTEX_NORMALS && !SKINNED)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex_no_morph.instance_index
    );

@if(VERTEX_POSITIONS) {
    let place = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    if (placed_from_eyes(vertex_no_morph.instance_index)) {
        out.position = eyes_to_clip(place.xyz);
        // Its light and its fog are those of its place in the world.
        out.world_position = vec4<f32>(place.xyz + view_bindings::view.world_position, 1.0);
    } else {
        out.position = position_world_to_clip(place.xyz);
        out.world_position = place;
    }
}

@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;

@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        vertex_no_morph.instance_index
    );

@if(VERTEX_COLORS)
    out.color = vertex.color;

@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_no_morph.instance_index;

@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_no_morph.instance_index, mesh_world_from_local[3]);

    return out;
}
