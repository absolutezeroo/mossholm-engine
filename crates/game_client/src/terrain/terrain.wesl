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

// `game_voxel::FaceFlags` (values checked by `game_client`'s `terrain::material` tests).
const FLAG_TINTED: u32 = 1u;
const FLAG_RANDOM_ROTATION: u32 = 2u;
// The layer is an overlaid layer (ADR 0022 stage B): alpha is the overlay's mask, not
// coverage. Only the overlay's texels take the tint; the face is opaque.
const FLAG_OVERLAY: u32 = 4u;
// Bits 3 and 4: fixed quarter turns of an oriented block's face (step B1-9, ADR 0033), added
// to the random ones.
const FLAG_TURNS_SHIFT: u32 = 3u;

// Port of `game_voxel::random_quarter_turns`, bit for bit (ADR 0022, amendment of
// 2026-12-09): WGSL `*` on u32 wraps modulo 2^32 like `wrapping_mul`, `>>` on u32 is a
// logical shift like Rust's on u32, and `bitcast<u32>` keeps the bits of a negative i32 like
// `cast_unsigned`. It must give the same values as the Rust function on this table, which is
// `PINNED_QUARTER_TURNS` in `game_voxel/src/appearance.rs` (each `pinned:` line is checked
// against the Rust function by a `game_client` test):
// pinned: (0, 0, 0) -> 0
// pinned: (1, 0, 0) -> 0
// pinned: (0, 1, 0) -> 2
// pinned: (0, 0, 1) -> 2
// pinned: (-1, 64, -1) -> 2
// pinned: (1000000, -64, -1000000) -> 1
// pinned: (-1, -1, -1) -> 3
// pinned: (-2, 5, 3) -> 2
// pinned: (7, -3, -9) -> 2
// pinned: (-32768, -64, 32767) -> 3
// pinned: (32767, 319, -32768) -> 1
// pinned: (-17, 70, -250) -> 0
// pinned: (123, -45, 678) -> 0
// pinned: (-2147483648, 0, 2147483647) -> 1
fn random_quarter_turns(block: vec3<i32>) -> u32 {
    let p = bitcast<vec3<u32>>(block);
    var h = (p.x * 0x9e3779b1u) ^ (p.y * 0x85ebca77u) ^ (p.z * 0xc2b2ae3du);
    h ^= h >> 16u;
    h *= 0x85ebca6bu;
    h ^= h >> 13u;
    h *= 0xc2b2ae35u;
    h ^= h >> 16u;
    // The top two bits: 0..=3.
    return h >> 30u;
}

// World direction of image right (`tex_u` of `FACES` in `game_voxel/src/mesher.rs`) on the
// face of outward normal `n`: -Z on +X, +Z on -X, +X on the top and bottom, +X on +Z, -X on -Z.
// `select` rather than `if`: no branch, so no question of uniform control flow.
fn texture_right(n: vec3<i32>) -> vec3<i32> {
    let z_or_y = select(vec3<i32>(n.z, 0, 0), vec3<i32>(1, 0, 0), n.y != 0);
    return select(z_or_y, vec3<i32>(0, 0, -n.x), n.x != 0);
}

// World direction of image down (`tex_v` of `FACES`): world down on side faces (upright
// textures), +Z on the top (image up = north), -Z on the bottom.
fn texture_down(n: vec3<i32>) -> vec3<i32> {
    return select(vec3<i32>(0, -1, 0), vec3<i32>(0, 0, n.y), n.y != 0);
}

// The block whose face of outward normal `n` contains the fragment at `world`, `in_block`
// being its position on the face in texture axes (`fract` of the tiling UV, so the right cell
// of a future greedy quad too). The fragment's offset from the block's minimum corner is known
// exactly (the face plane along `n`, `in_block` along the texture axes, a negative axis
// entering the block at its far side), so `world` only has to be within half a block of the
// truth: exact at the world border (f32 spacing 1/256 block at 32768), and the block always
// agrees with `in_block`, even on a block edge. A `floor` of the world position nudged along
// the normal would leave the two in-plane axes to rounding there.
// Along the normal (step B3-4, audit D06): a face of a block drawn as boxes may lie inside its
// cell (a slab's top at half height), so the plane is rounded to a sixteenth, and the face
// belongs to the block it bounds from inside: a face looking +axis to the block below its
// plane (`ceil - 1`), one looking -axis to the block above it (`floor`). On a cell's boundary
// that is the block the old `max(n, 0)` offset gave. Mirrored in `material.rs`'s tests.
fn face_block(world: vec3<f32>, n: vec3<i32>, in_block: vec2<f32>) -> vec3<i32> {
    let right = texture_right(n);
    let down = texture_down(n);
    let zero = vec3<i32>(0);
    let offset = vec3<f32>(max(n, zero) + max(-right, zero) + max(-down, zero))
        + vec3<f32>(right) * in_block.x
        + vec3<f32>(down) * in_block.y;
    let in_plane = vec3<i32>(round(world - offset));
    let plane = round(world * 16.0) / 16.0;
    let along = select(floor(plane), ceil(plane) - vec3<f32>(1.0), n > zero);
    return select(in_plane, vec3<i32>(along), n != zero);
}

// Turns `p` (relative to the face centre, or a gradient) by `quarter_turns` x 90 degrees:
// (s, t) -> (t, -s) per turn. About the centre this is the mesher's former CPU rotation,
// (s, t) -> (t, 1 - s): a rotation, never a mirror.
fn turn(p: vec2<f32>, quarter_turns: u32) -> vec2<f32> {
    let once = select(p, vec2<f32>(p.y, -p.x), (quarter_turns & 1u) != 0u);
    return select(once, -once, quarter_turns >= 2u);
}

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
    let block = face_block(in.world_position.xyz, vec3<i32>(round(in.world_normal)), in_block);
    let random = select(0u, random_quarter_turns(block), (flags & FLAG_RANDOM_ROTATION) != 0u);
    let turns = (random + (flags >> FLAG_TURNS_SHIFT)) & 3u;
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
