// The packed terrain vertex (ADR 0022 amendment of 2026-12-21), unpacked for the terrain's
// vertex shader (`terrain.wesl`; a shader pack's own passes, ADR 0044, would import it too). Mirrors `game_client::terrain::vertex` (`TerrainVertex::pack`), checked by its tests:
//
// - word 0: x, y, z in sixteenths of a block (10 bits each), then the ambient occlusion (2 bits);
// - word 1: the face (3 bits, `Face`'s index), the face flags (5 bits), the texture's
//   layer number (12 bits), the tint's number (12 bits, in `tints`). Face 6 is a top whose texture runs
//   along a flow: its occlusion bits are the flow's sixteenths of a turn;
// - word 2: red, green, blue block light and sky light, a byte each.
//
// Face 7 is a box drawn away from its position (a look with an `offset`): its occlusion bits are
// its face's low two bits, and word 2 holds four light levels (4 bits each), the distances along
// x, y and z in sixteenths of a block (5 bits each, 16 added), then its face's third bit.

import game_client::terrain::block_uv::{FLAG_FLOWING, FLAG_FLOW_FINE_SHIFT};

// `game_client::terrain::vertex`'s bits (checked by a test).
const POSITION_BITS: u32 = 10u;
const AO_SHIFT: u32 = 30u;
const FLAGS_SHIFT: u32 = 3u;
const LAYER_SHIFT: u32 = 8u;
const TINT_SHIFT: u32 = 20u;
const NUMBER_BITS: u32 = 12u;
const FLOWING_TOP: u32 = 6u;
const MOVED: u32 = 7u;
const MOVED_BITS: u32 = 5u;
const MOVED_BIAS: f32 = 16.0;
const MOVED_SHIFT: u32 = 16u;
const MOVED_FACE_SHIFT: u32 = 31u;

// Everything a terrain vertex carries, as the shaders use it.
struct TerrainVertexData {
    // Chunk-local position, in blocks.
    position: vec3<f32>,
    normal: vec3<f32>,
    // Tiling coordinates in blocks: the position along the face's texture axes (the mesher's
    // UVs plus a whole number, which the `Repeat` sampler draws the same).
    uv: vec2<f32>,
    layer: u32,
    flags: u32,
    tint: u32,
    // 0 (fully occluded) to 1 (open).
    ao: f32,
    // Red, green, blue block light and sky light, 0 to 1.
    light: vec4<f32>,
    // How far it is drawn from `position`, in blocks: `position` and `uv` are its look's in its
    // place.
    moved: vec3<f32>,
};

// A face's outward normal and its texture's right and down axes, by `Face`'s index (NegX,
// PosX, NegY, PosY, NegZ, PosZ: `game_voxel::texture_axes`, checked by a test).
fn face_axes(face: u32) -> array<vec3<f32>, 3> {
    switch face {
        // face 0: n (-1, 0, 0), u (0, 0, 1), v (0, -1, 0)
        case 0u: { return array(vec3(-1.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(0.0, -1.0, 0.0)); }
        // face 1: n (1, 0, 0), u (0, 0, -1), v (0, -1, 0)
        case 1u: { return array(vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, -1.0), vec3(0.0, -1.0, 0.0)); }
        // face 2: n (0, -1, 0), u (1, 0, 0), v (0, 0, -1)
        case 2u: { return array(vec3(0.0, -1.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, -1.0)); }
        // face 3: n (0, 1, 0), u (1, 0, 0), v (0, 0, 1)
        case 3u: { return array(vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0)); }
        // face 4: n (0, 0, -1), u (-1, 0, 0), v (0, -1, 0)
        case 4u: { return array(vec3(0.0, 0.0, -1.0), vec3(-1.0, 0.0, 0.0), vec3(0.0, -1.0, 0.0)); }
        // face 5: n (0, 0, 1), u (1, 0, 0), v (0, -1, 0)
        default: { return array(vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 0.0), vec3(0.0, -1.0, 0.0)); }
    }
}

fn unpack_vertex(packed: vec3<u32>) -> TerrainVertexData {
    var out: TerrainVertexData;
    let mask = (1u << POSITION_BITS) - 1u;
    out.position = vec3<f32>(
        f32(packed.x & mask),
        f32((packed.x >> POSITION_BITS) & mask),
        f32((packed.x >> (2u * POSITION_BITS)) & mask),
    ) / 16.0;
    let packed_face = packed.y & 7u;
    let flows = packed_face == FLOWING_TOP;
    let moves = packed_face == MOVED;
    let ao_bits = packed.x >> AO_SHIFT;
    let still_face = select(packed_face, 3u, flows);
    let moved_face = ao_bits | ((packed.z >> MOVED_FACE_SHIFT) << 2u);
    let face = select(still_face, moved_face, moves);
    // Neither a fluid nor a box takes any occlusion.
    out.ao = select(f32(ao_bits) / 3.0, 1.0, flows || moves);
    let axes = face_axes(face);
    out.normal = axes[0];
    out.uv = vec2<f32>(dot(out.position, axes[1]), dot(out.position, axes[2]));
    out.flags = (packed.y >> FLAGS_SHIFT) & 31u;
    out.flags |= select(0u, FLAG_FLOWING | (ao_bits << FLAG_FLOW_FINE_SHIFT), flows);
    out.layer = (packed.y >> LAYER_SHIFT) & ((1u << NUMBER_BITS) - 1u);
    out.tint = packed.y >> TINT_SHIFT;
    out.light = unpack4x8unorm(packed.z);
    out.moved = vec3<f32>(0.0);
    if (moves) {
        let levels = (vec4<u32>(packed.z) >> vec4<u32>(0u, 4u, 8u, 12u)) & vec4<u32>(15u);
        out.light = vec4<f32>(levels) / 15.0;
        let distances = vec3<u32>(packed.z)
            >> vec3<u32>(MOVED_SHIFT, MOVED_SHIFT + MOVED_BITS, MOVED_SHIFT + 2u * MOVED_BITS);
        let biased = vec3<f32>(distances & vec3<u32>((1u << MOVED_BITS) - 1u));
        out.moved = (biased - MOVED_BIAS) / 16.0;
    }
    return out;
}

// A tint as sRGB, 0 to 1, from the table's low three bytes.
fn tint_srgb(packed: u32) -> vec3<f32> {
    return unpack4x8unorm(packed).rgb;
}
