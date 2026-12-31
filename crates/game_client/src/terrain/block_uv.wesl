// The block cell and turn of a terrain face's texture (ADR 0022 and its amendments), imported
// by the terrain's main pass (`terrain.wesl`); a module of its own so a later pass (a shader
// pack's shadows, ADR 0044) turns a cutout texture the same way.

// `game_voxel::FaceFlags` (values checked by `game_client`'s `terrain::material` tests).
const FLAG_TINTED: u32 = 1u;
const FLAG_RANDOM_ROTATION: u32 = 2u;
// The same bit in the far view, which turns nothing at random (ADR 0046): a look drawn blended
// near.
const FLAG_SEEN_THROUGH: u32 = 2u;
// The layer is an overlaid layer (ADR 0022 stage B): alpha is the overlay's mask, not
// coverage. Only the overlay's texels take the tint; the face is opaque.
const FLAG_OVERLAY: u32 = 4u;
// Bits 3 and 4: fixed quarter turns of an oriented block's face (ADR 0033), added
// to the random ones.
const FLAG_TURNS_SHIFT: u32 = 3u;
// The texture runs along a flow (ADR 0047): its fixed quarter turns plus the sixteenths
// of a turn in bits 6 and 7 (never sent there: `vertex.wesl` sets them), over the whole chunk.
const FLAG_FLOWING: u32 = 32u;
const FLAG_FLOW_FINE_SHIFT: u32 = 6u;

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
    // The top two bits: 0..=3.
    return block_hash(block) >> 30u;
}

// The hash of a block's position: 32 well mixed bits. A use beside the quarter turns takes other
// bits than the top two.
fn block_hash(block: vec3<i32>) -> u32 {
    let p = bitcast<vec3<u32>>(block);
    var h = (p.x * 0x9e3779b1u) ^ (p.y * 0x85ebca77u) ^ (p.z * 0xc2b2ae3du);
    h ^= h >> 16u;
    h *= 0x85ebca6bu;
    h ^= h >> 13u;
    h *= 0xc2b2ae35u;
    h ^= h >> 16u;
    return h;
}

// World direction of image right (`tex_u` of `FACES` in `game_voxel/src/appearance/axes.rs`) on the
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
// Along the normal: a face of a block drawn as boxes may lie inside its
// cell (a half cell's top), so the plane is rounded to a sixteenth, and the face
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

// Turns `p` by the sixteenths of a turn a flow adds to its quarter turns, the way `turn` does
// (`p` itself for a texture that does not flow). `FaceFlags::with_flow`'s direction then runs
// along the texture's downward axis.
fn flow_turn(p: vec2<f32>, flags: u32) -> vec2<f32> {
    // Sixteenths of a turn: their cosines and sines.
    let steps = array(
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.9238795, 0.3826834),
        vec2<f32>(0.7071068, 0.7071068),
        vec2<f32>(0.3826834, 0.9238795),
    );
    let step = steps[(flags >> FLAG_FLOW_FINE_SHIFT) & 3u];
    return vec2<f32>(p.x * step.x + p.y * step.y, p.y * step.x - p.x * step.y);
}

// The quarter turns of a face's texture inside its block cell: the face's fixed ones (an
// oriented block, `FLAG_TURNS_SHIFT`) plus, with `FLAG_RANDOM_ROTATION`, the block's random
// ones. `world` the fragment's world position, `normal` the face's outward normal, `in_block`
// its position on the face in texture axes (`fract` of the tiling UV).
fn face_turns(world: vec3<f32>, normal: vec3<f32>, in_block: vec2<f32>, flags: u32) -> u32 {
    let block = face_block(world, vec3<i32>(round(normal)), in_block);
    let random = select(0u, random_quarter_turns(block), (flags & FLAG_RANDOM_ROTATION) != 0u);
    return (random + (flags >> FLAG_TURNS_SHIFT)) & 3u;
}
