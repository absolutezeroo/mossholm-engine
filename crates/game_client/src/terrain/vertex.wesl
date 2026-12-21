// The packed terrain vertex (ADR 0022 amendment of 2026-12-21), unpacked for both terrain
// vertex shaders (`terrain.wesl`'s main pass, `terrain_prepass.wesl`'s prepass and shadow
// pass). Mirrors `game_client::terrain::vertex` (`TerrainVertex::pack`), checked by its tests:
//
// - word 0: x, y, z in sixteenths of a block (10 bits each), then the ambient occlusion (2 bits);
// - word 1: the face (3 bits, `Face`'s index), the face flags (5 bits), the texture layer
//   (8 bits), the block (16 bits: its tint in `tints`);
// - word 2: red, green, blue block light and sky light, a byte each.

// `game_client::terrain::vertex`'s bits (checked by a test).
const POSITION_BITS: u32 = 10u;
const AO_SHIFT: u32 = 30u;
const FLAGS_SHIFT: u32 = 3u;
const LAYER_SHIFT: u32 = 8u;
const BLOCK_SHIFT: u32 = 16u;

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
    block: u32,
    // 0 (fully occluded) to 1 (open).
    ao: f32,
    // Red, green, blue block light and sky light, 0 to 1.
    light: vec4<f32>,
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
    out.ao = f32(packed.x >> AO_SHIFT) / 3.0;
    let axes = face_axes(packed.y & 7u);
    out.normal = axes[0];
    out.uv = vec2<f32>(dot(out.position, axes[1]), dot(out.position, axes[2]));
    out.flags = (packed.y >> FLAGS_SHIFT) & 31u;
    out.layer = (packed.y >> LAYER_SHIFT) & 255u;
    out.block = packed.y >> BLOCK_SHIFT;
    out.light = unpack4x8unorm(packed.z);
    return out;
}

// A block's tint as sRGB, 0 to 1, from the table's low three bytes.
fn tint_srgb(packed: u32) -> vec3<f32> {
    return unpack4x8unorm(packed).rgb;
}
